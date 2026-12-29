package engine

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"math/rand"
	"net/http"
	"net/http/httptest"
	"path/filepath"
	"sync"
	"sync/atomic"
	"testing"
	"time"
)

type fakeRemote struct {
	data  []byte
	opens atomic.Int64
	bytes atomic.Int64
	fail  atomic.Int64 // number of opens that fail
}

func newFakeRemote(size int) *fakeRemote {
	r := &fakeRemote{data: make([]byte, size)}
	rand.New(rand.NewSource(1)).Read(r.data)
	return r
}

func (r *fakeRemote) open(_ context.Context, start int64) (io.ReadCloser, error) {
	r.opens.Add(1)
	if r.fail.Add(-1) >= 0 {
		return nil, errors.New("connection lost")
	}
	return io.NopCloser(io.TeeReader(bytes.NewReader(r.data[start:]), counter{&r.bytes})), nil
}

type counter struct{ n *atomic.Int64 }

func (c counter) Write(p []byte) (int, error) {
	c.n.Add(int64(len(p)))
	return len(p), nil
}

func readRange(t *testing.T, b *streamBuffer, r *fakeRemote, start, end int64) {
	t.Helper()
	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
	defer cancel()
	reader := b.reader(ctx, start, end)
	defer func() { _ = reader.Close() }()
	got, err := io.ReadAll(reader)
	if err != nil {
		t.Fatalf("read %d-%d: %v", start, end, err)
	}
	if !bytes.Equal(got, r.data[start:end]) {
		t.Fatalf("read %d-%d: wrong bytes (%d)", start, end, len(got))
	}
}

func eventually(t *testing.T, what string, check func() bool) {
	t.Helper()
	for deadline := time.Now().Add(5 * time.Second); !check(); time.Sleep(5 * time.Millisecond) {
		if time.Now().After(deadline) {
			t.Fatal("never happened: " + what)
		}
	}
}

func TestStreamBufferLoadsEverythingOnceForPictureAndSound(t *testing.T) {
	remote := newFakeRemote(5<<20 + 77)
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	b := newStreamBuffer(ctx, int64(len(remote.data)), 64, remote.open)

	var wg sync.WaitGroup
	for range 2 {
		wg.Add(1)
		go func() {
			defer wg.Done()
			readRange(t, b, remote, 0, int64(len(remote.data)))
		}()
	}
	wg.Wait()
	readRange(t, b, remote, 1_000_000, 1_000_100) // back a little: already there
	if n := remote.bytes.Load(); n != int64(len(remote.data)) {
		t.Fatalf("loaded %d bytes of a file with %d", n, len(remote.data))
	}
	if got := b.loaded(); len(got) != 1 || got[0] != [2]int64{0, int64(len(remote.data))} {
		t.Fatalf("loaded ranges: %v", got)
	}
	cancel()
	eventually(t, "memory is released", func() bool { return len(b.loaded()) == 0 })
	if _, err := b.reader(context.Background(), 0, 10).Read(make([]byte, 1)); !errors.Is(err, errStreamClosed) {
		t.Fatalf("read after the end of the stream: %v", err)
	}
}

func TestStreamBufferStaysWithinItsMemoryAndReadsAhead(t *testing.T) {
	remote := newFakeRemote(24 << 20)
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	const capacity = 16
	b := newStreamBuffer(ctx, int64(len(remote.data)), capacity, remote.open)

	// A look at the file loads little.
	reader := b.reader(ctx, 0, int64(len(remote.data)))
	if _, err := io.ReadFull(reader, make([]byte, 10)); err != nil {
		t.Fatal(err)
	}
	first := int64(streamFirstAhead * streamBlockSize)
	eventually(t, "a little is read ahead", func() bool {
		l := b.loaded()
		return len(l) == 1 && l[0] == [2]int64{0, first}
	})
	time.Sleep(30 * time.Millisecond)
	if n := remote.bytes.Load(); n != first {
		t.Fatalf("loaded %d bytes for a look at the file", n)
	}

	// A paused player gets the next part loaded, but not the whole file.
	b.mu.Lock()
	reader.opened = reader.opened.Add(-streamPlayerAfter)
	b.mu.Unlock()
	ahead := int64(capacity * 3 / 4 * streamBlockSize)
	eventually(t, "reads ahead", func() bool {
		l := b.loaded()
		return len(l) == 1 && l[0] == [2]int64{0, ahead}
	})
	time.Sleep(30 * time.Millisecond)
	if l := b.loaded(); l[0][1] != ahead {
		t.Fatalf("loaded too much: %v", l)
	}
	_ = reader.Close()

	readRange(t, b, remote, 0, int64(len(remote.data)))
	b.mu.Lock()
	blocks := len(b.blocks) + len(b.spare)
	b.mu.Unlock()
	if blocks > capacity+streamMaxFetchers {
		t.Fatalf("%d blocks in memory", blocks)
	}
	// Seeking to and fro, also to the end where many videos keep their index.
	rnd := rand.New(rand.NewSource(2))
	for range 40 {
		start := rnd.Int63n(int64(len(remote.data)) - 1)
		readRange(t, b, remote, start, min(start+1+rnd.Int63n(3<<20), int64(len(remote.data))))
	}
	eventually(t, "at most the allowed connections", func() bool {
		b.mu.Lock()
		defer b.mu.Unlock()
		return len(b.fetchers) <= streamMaxFetchers
	})
}

func TestStreamBufferSurvivesALostConnection(t *testing.T) {
	remote := newFakeRemote(2 << 20)
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	b := newStreamBuffer(ctx, int64(len(remote.data)), 16, remote.open)
	remote.fail.Store(2)
	readRange(t, b, remote, 0, 1<<20)

	b = newStreamBuffer(ctx, int64(len(remote.data)), 16, remote.open)
	remote.fail.Store(1000)
	if _, err := b.reader(ctx, 0, 100).Read(make([]byte, 100)); err == nil {
		t.Fatal("a remote that is gone must be reported")
	}
	// The player asks again after a while and the remote is back.
	remote.fail.Store(0)
	b.mu.Lock()
	for n, f := range b.failures {
		f.at = f.at.Add(-streamFailureAge)
		b.failures[n] = f
	}
	b.mu.Unlock()
	readRange(t, b, remote, 0, 100)
}

func TestOnlineStreamsAreBufferedAndReportWhatIsLoaded(t *testing.T) {
	remote := newFakeRemote(3 << 20)
	var requests atomic.Int64
	web := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Method == http.MethodGet {
			requests.Add(1)
		}
		http.ServeContent(w, r, "clip.mp4", time.Unix(1_700_000_000, 0), bytes.NewReader(remote.data))
	}))
	defer web.Close()

	dir := t.TempDir()
	eng, _, err := NewEngine(filepath.Join(dir, "vault.pq"), nil, dir)
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = eng.Close() }()
	eng.storage.SetValue("web", "type", "http")
	eng.storage.SetValue("web", "url", web.URL)

	reg, err := eng.RegisterStream(context.Background(), "web", "clip.mp4")
	if err != nil {
		t.Fatal(err)
	}
	get := func(from, to int) {
		t.Helper()
		req, _ := http.NewRequest(http.MethodGet, reg.URL, nil)
		req.Header.Set("Range", fmt.Sprintf("bytes=%d-%d", from, to))
		resp, err := http.DefaultClient.Do(req)
		if err != nil {
			t.Fatal(err)
		}
		defer func() { _ = resp.Body.Close() }()
		got, err := io.ReadAll(resp.Body)
		if err != nil || resp.StatusCode != http.StatusPartialContent || !bytes.Equal(got, remote.data[from:to+1]) {
			t.Fatalf("range %d-%d: status %d, %d bytes, %v", from, to, resp.StatusCode, len(got), err)
		}
	}
	get(0, len(remote.data)-1)
	before := requests.Load()
	get(100, 2_000_000)
	if requests.Load() != before {
		t.Fatal("loaded a part again")
	}
	st := eng.StreamStatus(reg.Token)
	if st.Size != int64(len(remote.data)) || len(st.Loaded) != 1 || st.Loaded[0] != [2]int64{0, st.Size} {
		t.Fatalf("status: %+v", st)
	}
	eng.RevokeStream(reg.Token)
	if st := eng.StreamStatus(reg.Token); st.Known || len(st.Loaded) != 0 {
		t.Fatalf("stopped stream: %+v", st)
	}
	// The apps expect a list or nothing at all.
	if text, _ := json.Marshal(eng.StreamStatus(reg.Token)); bytes.Contains(text, []byte("null")) {
		t.Fatalf("status of a stopped stream: %s", text)
	}
}
