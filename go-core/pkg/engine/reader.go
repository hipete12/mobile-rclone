package engine

import (
	"context"
	"errors"
	"fmt"
	"io"
	"path"
	"sync"
	"sync/atomic"

	"github.com/rclone/rclone/fs"
)

// HandleInfo describes an opened seekable remote file handle (used by Android ProxyFileDescriptor & DocumentsProvider).
type HandleInfo struct {
	HandleID int64  `json:"handle_id"`
	Size     int64  `json:"size"`
	MimeType string `json:"mime_type"`
	FileName string `json:"file_name"`
}

type openRemoteHandle struct {
	mu       sync.Mutex
	obj      fs.Object
	size     int64
	rc       io.ReadCloser
	position int64
	closed   bool
}

func (h *openRemoteHandle) readAt(ctx context.Context, offset int64, length int) ([]byte, error) {
	h.mu.Lock()
	defer h.mu.Unlock()

	if h.closed {
		return nil, errors.New("engine: handle is closed")
	}
	if offset < 0 || length < 0 {
		return nil, errors.New("engine: invalid offset or length")
	}
	if offset >= h.size || length == 0 {
		return []byte{}, nil
	}
	if offset+int64(length) > h.size {
		length = int(h.size - offset)
	}

	// Sequential fast-path: reuse the already-open stream if offset matches current cursor.
	// If the caller seeks slightly forward (<= 64 KiB), discard bytes instead of reopening HTTP/S3.
	if h.rc != nil {
		if offset > h.position && offset-h.position <= 64*1024 {
			discarded, err := io.CopyN(io.Discard, h.rc, offset-h.position)
			h.position += discarded
			if err != nil {
				_ = h.rc.Close()
				h.rc = nil
			}
		} else if offset != h.position {
			_ = h.rc.Close()
			h.rc = nil
		}
	}

	if h.rc == nil {
		rc, err := h.obj.Open(ctx, &fs.RangeOption{Start: offset, End: -1})
		if err != nil {
			return nil, fmt.Errorf("engine: seek open at %d: %w", offset, err)
		}
		h.rc = rc
		h.position = offset
	}

	buf := make([]byte, length)
	n, err := io.ReadFull(h.rc, buf)
	h.position += int64(n)
	if err != nil && !errors.Is(err, io.EOF) && !errors.Is(err, io.ErrUnexpectedEOF) {
		_ = h.rc.Close()
		h.rc = nil
		if n == 0 {
			return nil, fmt.Errorf("engine: read at %d: %w", offset, err)
		}
	}
	return buf[:n], nil
}

func (h *openRemoteHandle) close() {
	h.mu.Lock()
	defer h.mu.Unlock()
	if h.closed {
		return
	}
	h.closed = true
	if h.rc != nil {
		_ = h.rc.Close()
		h.rc = nil
	}
}

// HandleRegistry tracks active seekable file handles across JNI calls.
type HandleRegistry struct {
	nextID  atomic.Int64
	mu      sync.RWMutex
	handles map[int64]*openRemoteHandle
}

func NewHandleRegistry() *HandleRegistry {
	return &HandleRegistry{
		handles: make(map[int64]*openRemoteHandle),
	}
}

func (r *HandleRegistry) CloseAll() {
	r.mu.Lock()
	all := r.handles
	r.handles = make(map[int64]*openRemoteHandle)
	r.mu.Unlock()
	for _, h := range all {
		h.close()
	}
}

// OpenReadHandle opens a lazy, seekable read handle for a remote file.
func (e *Engine) OpenReadHandle(ctx context.Context, remote, relPath string) (*HandleInfo, error) {
	obj, err := e.getObject(ctx, remote, relPath)
	if err != nil {
		return nil, err
	}
	clean := cleanRelPath(relPath)
	fileName := path.Base(clean)
	id := e.handles.nextID.Add(1)

	h := &openRemoteHandle{
		obj:  obj,
		size: obj.Size(),
	}
	e.handles.mu.Lock()
	e.handles.handles[id] = h
	e.handles.mu.Unlock()

	return &HandleInfo{
		HandleID: id,
		Size:     obj.Size(),
		MimeType: detectMimeType(ctx, obj, fileName),
		FileName: fileName,
	}, nil
}

// ReadHandleAt reads up to `length` bytes starting at `offset` from an opened handle.
func (e *Engine) ReadHandleAt(ctx context.Context, handleID, offset int64, length int) ([]byte, error) {
	e.handles.mu.RLock()
	h, ok := e.handles.handles[handleID]
	e.handles.mu.RUnlock()
	if !ok {
		return nil, fmt.Errorf("engine: unknown handle %d", handleID)
	}
	return h.readAt(ctx, offset, length)
}

// CloseReadHandle closes and releases a seekable handle.
func (e *Engine) CloseReadHandle(handleID int64) {
	e.handles.mu.Lock()
	h, ok := e.handles.handles[handleID]
	if ok {
		delete(e.handles.handles, handleID)
	}
	e.handles.mu.Unlock()
	if ok {
		h.close()
	}
}
