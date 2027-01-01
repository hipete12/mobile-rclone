package engine

import (
	"context"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"testing"
	"time"
)

func TestStreamStatusTellsWhenThePlayerIsGone(t *testing.T) {
	dir := t.TempDir()
	root := filepath.Join(dir, "root")
	if err := os.MkdirAll(root, 0o755); err != nil {
		t.Fatal(err)
	}
	eng, _, err := NewEngine(filepath.Join(dir, "vault.pq"), nil, root)
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = eng.Close() }()
	if err := os.WriteFile(filepath.Join(root, "clip.mp4"), make([]byte, 32<<20), 0o600); err != nil {
		t.Fatal(err)
	}
	reg, err := eng.RegisterStream(context.Background(), "local", "clip.mp4")
	if err != nil {
		t.Fatal(err)
	}
	usage := func() *streamUsage {
		target, ok := eng.streamSrv.lookupTarget(reg.Token)
		if !ok {
			t.Fatal("stream is gone")
		}
		return target.usage
	}
	in := func(d time.Duration) bool { return usage().status(time.Now().Add(d)).Ended }
	// The server notices a moment after the player that a request is over.
	waitForEnd := func() {
		t.Helper()
		deadline := time.Now().Add(5 * time.Second)
		for eng.StreamStatus(reg.Token).ActiveRequests != 0 {
			if time.Now().After(deadline) {
				t.Fatal("request did not end")
			}
			time.Sleep(10 * time.Millisecond)
		}
	}
	if in(time.Minute) {
		t.Fatal("a stream that was just registered must wait for its player")
	}

	// The player reads a little and holds the connection: still in use, however long.
	resp, err := http.Get(reg.URL)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := io.ReadFull(resp.Body, make([]byte, 1000)); err != nil {
		t.Fatal(err)
	}
	if st := eng.StreamStatus(reg.Token); st.ActiveRequests != 1 || in(time.Hour) {
		t.Fatalf("paused player counts as gone: %+v", st)
	}

	// Closing the player cuts the request off.
	_ = resp.Body.Close()
	waitForEnd()
	if in(time.Minute) || !in(3*time.Minute) {
		t.Fatal("a cut request must end the stream after some wait for the next one")
	}

	// A complete answer leaves time to watch what was loaded.
	resp, err = http.Get(reg.URL)
	if err != nil {
		t.Fatal(err)
	}
	_, _ = io.Copy(io.Discard, resp.Body)
	_ = resp.Body.Close()
	waitForEnd()
	if in(5*time.Minute) || !in(11*time.Minute) {
		t.Fatal("a complete answer must keep the stream for some minutes")
	}

	eng.RevokeStream(reg.Token)
	if st := eng.StreamStatus(reg.Token); st.Known || !st.Ended {
		t.Fatalf("revoked stream: %+v", st)
	}
}
