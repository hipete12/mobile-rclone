package engine

import (
	"context"
	"crypto/rand"
	"crypto/subtle"
	"encoding/hex"
	"errors"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/url"
	"path"
	"runtime/debug"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/rclone/rclone/fs"
)

// StreamRegistration describes an active authenticated localhost streaming URL for a remote file.
type StreamRegistration struct {
	Token    string `json:"token"`
	URL      string `json:"url"`
	MimeType string `json:"mime_type"`
	Size     int64  `json:"size"`
	FileName string `json:"file_name"`
}

type streamTarget struct {
	remote   string
	relPath  string
	fileName string
	mimeType string
	size     int64
	created  time.Time
	ctx      context.Context
	cancel   context.CancelFunc
	usage    *streamUsage
	// Files on this device need no buffer.
	buffer *streamBuffer
}

// A player that seeks closes its request and opens the next one right away, so a request that
// was cut off and not followed by another means that the player was closed. Some players also
// close it while they play what they have loaded, hence the long wait. After a complete answer the
// player may still be showing the end, and may ask again.
const (
	streamEndedAfterCut      = 2 * time.Minute
	streamEndedAfterComplete = 10 * time.Minute
	streamEndedUnused        = 10 * time.Minute
)

// streamUsage tells whether a player still uses a stream.
type streamUsage struct {
	mu       sync.Mutex
	active   int
	requests int
	cut      bool
	last     time.Time
}

func (u *streamUsage) begin() {
	u.mu.Lock()
	defer u.mu.Unlock()
	u.active++
	u.requests++
}

func (u *streamUsage) end(complete bool) {
	u.mu.Lock()
	defer u.mu.Unlock()
	u.active--
	u.cut = !complete
	u.last = time.Now()
}

func (u *streamUsage) status(now time.Time) StreamStatus {
	u.mu.Lock()
	defer u.mu.Unlock()
	limit := streamEndedAfterComplete
	if u.requests == 0 {
		limit = streamEndedUnused
	} else if u.cut {
		limit = streamEndedAfterCut
	}
	idle := now.Sub(u.last)
	return StreamStatus{
		Known:          true,
		ActiveRequests: u.active,
		Ended:          u.active == 0 && idle >= limit,
	}
}

// StreamStatus describes how a registered stream is being used.
type StreamStatus struct {
	// Known is false once the stream was revoked.
	Known          bool `json:"known"`
	ActiveRequests int  `json:"active_requests"`
	// Ended is true when no player seems to use the stream any more.
	Ended bool `json:"ended"`
	// Loaded lists the parts of the file that can be played without waiting, as start and end
	// (exclusive) in bytes.
	Loaded [][2]int64 `json:"loaded,omitempty"`
	Size   int64      `json:"size"`
}

// StreamStatus reports whether a player still uses the stream.
func (e *Engine) StreamStatus(token string) StreamStatus {
	e.mu.RLock()
	srv := e.streamSrv
	e.mu.RUnlock()
	if srv == nil {
		return StreamStatus{Ended: true}
	}
	target, ok := srv.lookupTarget(token)
	if !ok {
		return StreamStatus{Ended: true}
	}
	status := target.usage.status(time.Now())
	status.Size = target.size
	if target.buffer != nil {
		status.Loaded = target.buffer.loaded()
	} else if target.size > 0 && e.isLocalStorage(target.remote, nil) {
		status.Loaded = [][2]int64{{0, target.size}}
	}
	return status
}

// StreamServer serves remote files (including crypt remotes) over 127.0.0.1 with full
// HTTP Byte-Range (206 Partial Content) support so external players like VLC, MPV, and
// MX Player can play and seek media on the fly without downloading the whole file.
type StreamServer struct {
	engine   *Engine
	listener net.Listener
	server   *http.Server

	mu      sync.RWMutex
	targets map[string]streamTarget
	closed  bool
}

// EnsureStreamServer starts the localhost HTTP Range streaming server if not already running.
func (e *Engine) EnsureStreamServer() (int, error) {
	e.mu.Lock()
	defer e.mu.Unlock()
	if e.streamSrv != nil {
		return e.streamSrv.Port(), nil
	}
	srv, err := newStreamServer(e)
	if err != nil {
		return 0, err
	}
	e.streamSrv = srv
	return srv.Port(), nil
}

// RegisterStream creates a per-file authenticated localhost HTTP URL for on-the-fly streaming.
func (e *Engine) RegisterStream(ctx context.Context, remote, relPath string) (*StreamRegistration, error) {
	if _, err := e.EnsureStreamServer(); err != nil {
		return nil, err
	}
	obj, err := e.getObject(ctx, remote, relPath)
	if err != nil {
		return nil, err
	}

	clean := cleanRelPath(relPath)
	fileName := path.Base(clean)
	mimeType := detectMimeType(ctx, obj, fileName)

	tokenBytes := make([]byte, 24)
	if _, err := rand.Read(tokenBytes); err != nil {
		return nil, fmt.Errorf("engine: generate stream token: %w", err)
	}
	token := hex.EncodeToString(tokenBytes)

	e.mu.RLock()
	srv := e.streamSrv
	e.mu.RUnlock()
	if srv == nil {
		return nil, errors.New("engine: stream server not running")
	}

	streamCtx, streamCancel := context.WithCancel(context.Background())

	var buffer *streamBuffer
	if obj.Size() > 0 && !e.isLocalStorage(remote, nil) {
		buffer = newStreamBuffer(streamCtx, obj.Size(), streamBufferBlocks(), e.streamOpener(remote, clean, obj))
	}

	srv.mu.Lock()
	srv.targets[token] = streamTarget{
		remote:   remote,
		relPath:  clean,
		fileName: fileName,
		mimeType: mimeType,
		size:     obj.Size(),
		created:  time.Now(),
		ctx:      streamCtx,
		cancel:   streamCancel,
		usage:    &streamUsage{last: time.Now()},
		buffer:   buffer,
	}
	srv.mu.Unlock()

	streamURL := fmt.Sprintf("http://127.0.0.1:%d/stream/%s/%s", srv.Port(), token, url.PathEscape(fileName))
	return &StreamRegistration{
		Token:    token,
		URL:      streamURL,
		MimeType: mimeType,
		Size:     obj.Size(),
		FileName: fileName,
	}, nil
}

// streamOpener opens the file at any position. An object of rclone must not be opened twice at the
// same time, so another one is looked up when all known ones are busy.
func (e *Engine) streamOpener(
	remote, relPath string, first fs.Object,
) func(ctx context.Context, start int64) (io.ReadCloser, error) {
	size := first.Size()
	var mu sync.Mutex
	idle := []fs.Object{first}
	return func(ctx context.Context, start int64) (io.ReadCloser, error) {
		var obj fs.Object
		mu.Lock()
		if n := len(idle); n > 0 {
			obj, idle = idle[n-1], idle[:n-1]
		}
		mu.Unlock()
		if obj == nil {
			var err error
			if obj, err = e.getObject(ctx, remote, relPath); err != nil {
				return nil, err
			}
		}
		defer func() {
			mu.Lock()
			defer mu.Unlock()
			idle = append(idle, obj)
		}()
		return obj.Open(ctx, &fs.RangeOption{Start: start, End: size - 1})
	}
}

// RevokeStream invalidates a streaming token and cancels any active range read for that stream.
func (e *Engine) RevokeStream(token string) {
	e.mu.RLock()
	srv := e.streamSrv
	e.mu.RUnlock()
	if srv == nil {
		return
	}
	srv.mu.Lock()
	target, exists := srv.targets[token]
	if exists {
		delete(srv.targets, token)
	}
	srv.mu.Unlock()
	if exists && target.cancel != nil {
		target.cancel()
	}
	if exists && target.buffer != nil {
		// Give the memory of the buffer back to the system now, not at some later time.
		time.AfterFunc(time.Second, debug.FreeOSMemory)
	}
}

func newStreamServer(eng *Engine) (*StreamServer, error) {
	ln, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		return nil, fmt.Errorf("engine: start stream listener: %w", err)
	}
	s := &StreamServer{
		engine:   eng,
		listener: ln,
		targets:  make(map[string]streamTarget),
	}
	mux := http.NewServeMux()
	mux.HandleFunc("/stream/", s.handleStream)
	s.server = &http.Server{
		Handler:           mux,
		ReadHeaderTimeout: 15 * time.Second,
	}
	go func() {
		_ = s.server.Serve(ln)
	}()
	return s, nil
}

func (s *StreamServer) Port() int {
	return s.listener.Addr().(*net.TCPAddr).Port
}

func (s *StreamServer) Close() error {
	s.mu.Lock()
	if s.closed {
		s.mu.Unlock()
		return nil
	}
	s.closed = true
	cancels := make([]context.CancelFunc, 0, len(s.targets))
	for _, tgt := range s.targets {
		if tgt.cancel != nil {
			cancels = append(cancels, tgt.cancel)
		}
	}
	s.targets = make(map[string]streamTarget)
	s.mu.Unlock()

	for _, c := range cancels {
		c()
	}

	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	err := s.server.Shutdown(ctx)
	if errors.Is(err, http.ErrServerClosed) {
		return nil
	}
	return err
}

func (s *StreamServer) lookupTarget(token string) (streamTarget, bool) {
	s.mu.RLock()
	defer s.mu.RUnlock()
	for k, v := range s.targets {
		if len(k) == len(token) && subtle.ConstantTimeCompare([]byte(k), []byte(token)) == 1 {
			return v, true
		}
	}
	return streamTarget{}, false
}

func (s *StreamServer) handleStream(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodGet && r.Method != http.MethodHead {
		http.Error(w, "method not allowed", http.StatusMethodNotAllowed)
		return
	}

	// Path: /stream/<token>/<filename>
	trimmed := strings.TrimPrefix(r.URL.Path, "/stream/")
	parts := strings.SplitN(trimmed, "/", 2)
	if len(parts) < 1 || parts[0] == "" {
		http.Error(w, "forbidden", http.StatusForbidden)
		return
	}
	target, ok := s.lookupTarget(parts[0])
	if !ok {
		http.Error(w, "forbidden", http.StatusForbidden)
		return
	}

	complete := false
	target.usage.begin()
	defer func() { target.usage.end(complete) }()

	ctx, cancel := context.WithCancel(r.Context())
	defer cancel()
	if target.ctx != nil {
		stopAfterCancel := context.AfterFunc(target.ctx, cancel)
		defer stopAfterCancel()
		if target.ctx.Err() != nil {
			http.Error(w, "forbidden", http.StatusForbidden)
			return
		}
	}

	totalSize := target.size
	open := func(start, end int64) (io.ReadCloser, error) {
		return target.buffer.reader(ctx, start, end+1), nil
	}
	if target.buffer == nil {
		// Files on this device can change while they are open.
		obj, err := s.engine.getObject(ctx, target.remote, target.relPath)
		if err != nil {
			http.Error(w, fmt.Sprintf("open remote object: %v", err), http.StatusBadGateway)
			return
		}
		totalSize = obj.Size()
		open = func(start, end int64) (io.ReadCloser, error) {
			if totalSize <= 0 {
				return obj.Open(ctx)
			}
			return obj.Open(ctx, &fs.RangeOption{Start: start, End: end})
		}
	}

	w.Header().Set("Content-Type", target.mimeType)
	w.Header().Set("Accept-Ranges", "bytes")
	w.Header().Set("Cache-Control", "no-store")
	w.Header().Set("X-Content-Type-Options", "nosniff")
	w.Header().Set("Content-Disposition", fmt.Sprintf("inline; filename=%q", target.fileName))

	rangeHeader := r.Header.Get("Range")
	if rangeHeader == "" {
		if totalSize >= 0 {
			w.Header().Set("Content-Length", strconv.FormatInt(totalSize, 10))
		}
		if r.Method == http.MethodHead {
			w.WriteHeader(http.StatusOK)
			complete = true
			return
		}
		rc, err := open(0, totalSize-1)
		if err != nil {
			http.Error(w, fmt.Sprintf("stream open failed: %v", err), http.StatusBadGateway)
			return
		}
		defer func() { _ = rc.Close() }()
		w.WriteHeader(http.StatusOK)
		_, err = io.Copy(w, rc)
		complete = err == nil
		return
	}

	start, end, ok := parseSingleByteRange(rangeHeader, totalSize)
	if !ok {
		w.Header().Set("Content-Range", fmt.Sprintf("bytes */%d", totalSize))
		http.Error(w, "range not satisfiable", http.StatusRequestedRangeNotSatisfiable)
		return
	}

	length := end - start + 1
	w.Header().Set("Content-Range", fmt.Sprintf("bytes %d-%d/%d", start, end, totalSize))
	w.Header().Set("Content-Length", strconv.FormatInt(length, 10))
	if r.Method == http.MethodHead {
		w.WriteHeader(http.StatusPartialContent)
		complete = true
		return
	}

	// Open ONLY the requested byte range directly from rclone (works natively with crypt too!).
	rc, err := open(start, end)
	if err != nil {
		http.Error(w, fmt.Sprintf("range open failed: %v", err), http.StatusBadGateway)
		return
	}
	defer func() { _ = rc.Close() }()

	w.WriteHeader(http.StatusPartialContent)
	_, err = io.CopyN(w, rc, length)
	complete = err == nil
}

func parseSingleByteRange(header string, totalSize int64) (int64, int64, bool) {
	if totalSize <= 0 || !strings.HasPrefix(header, "bytes=") {
		return 0, 0, false
	}
	spec := strings.TrimPrefix(header, "bytes=")
	if idx := strings.IndexByte(spec, ','); idx >= 0 {
		spec = spec[:idx]
	}
	spec = strings.TrimSpace(spec)
	dash := strings.IndexByte(spec, '-')
	if dash < 0 {
		return 0, 0, false
	}
	startStr := strings.TrimSpace(spec[:dash])
	endStr := strings.TrimSpace(spec[dash+1:])

	var start, end int64
	var err error
	if startStr == "" {
		// Suffix byte-range: bytes=-500
		suffixLen, err := strconv.ParseInt(endStr, 10, 64)
		if err != nil || suffixLen <= 0 {
			return 0, 0, false
		}
		if suffixLen > totalSize {
			suffixLen = totalSize
		}
		start = totalSize - suffixLen
		end = totalSize - 1
		return start, end, true
	}

	start, err = strconv.ParseInt(startStr, 10, 64)
	if err != nil || start < 0 || start >= totalSize {
		return 0, 0, false
	}
	if endStr == "" {
		end = totalSize - 1
	} else {
		end, err = strconv.ParseInt(endStr, 10, 64)
		if err != nil || end < start {
			return 0, 0, false
		}
		if end >= totalSize {
			end = totalSize - 1
		}
	}
	return start, end, true
}
