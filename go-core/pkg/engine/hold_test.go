package engine

import (
	"context"
	"fmt"
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"testing"
	"time"
)

// startStuckServer lists two files. The large one stops after its first bytes until free is closed.
func startStuckServer(t *testing.T) (url string, free func(), requests func(name string) int) {
	t.Helper()
	release := make(chan struct{})
	var mu sync.Mutex
	counts := map[string]int{}
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		name := filepath.Base(r.URL.Path)
		if strings.HasSuffix(r.URL.Path, "/") {
			w.Header().Set("Content-Type", "text/html")
			if r.URL.Path == "/" {
				_, _ = io.WriteString(w, `<a href="d/">d/</a>`)
			} else {
				_, _ = io.WriteString(w, `<a href="small.txt">small.txt</a> <a href="large.txt">large.txt</a>`)
			}
			return
		}
		if name == "d" {
			http.Redirect(w, r, "/d/", http.StatusMovedPermanently)
			return
		}
		body := "small"
		if name == "large.txt" {
			body = strings.Repeat("x", 1000)
		}
		w.Header().Set("Content-Length", fmt.Sprint(len(body)))
		if r.Method == http.MethodHead {
			return
		}
		mu.Lock()
		counts[name]++
		mu.Unlock()
		if name == "large.txt" {
			_, _ = io.WriteString(w, body[:10])
			w.(http.Flusher).Flush()
			select {
			case <-release:
			case <-r.Context().Done():
				return
			}
			body = body[10:]
		}
		_, _ = io.WriteString(w, body)
	}))
	t.Cleanup(srv.Close)
	return srv.URL, sync.OnceFunc(func() { close(release) }), func(name string) int {
		mu.Lock()
		defer mu.Unlock()
		return counts[name]
	}
}

func TestHeldTransfersGoOnLater(t *testing.T) {
	url, free, requests := startStuckServer(t)
	defer free()
	dir := t.TempDir()
	root := filepath.Join(dir, "local")
	eng, _, err := NewEngine(filepath.Join(dir, "vault.pq"), nil, root)
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = eng.Close() }()
	for name, config := range map[string]map[string]string{"web": {"type": "http", "url": url}, "mem": {"type": "memory"}} {
		typ := config["type"]
		delete(config, "type")
		if err := eng.CreateOrUpdateRemote(name, typ, config, nil); err != nil {
			t.Fatal(err)
		}
	}
	start := func(op, src, srcPath, dst, dstPath string, isDir bool) string {
		t.Helper()
		job, err := eng.StartTransfer(op, src, srcPath, dst, dstPath, isDir)
		if err != nil {
			t.Fatal(err)
		}
		return job.ID
	}
	status := func(id string) TransferStatus { job, _ := eng.GetTransfer(id); return job.Status }
	finish := func(id string) {
		t.Helper()
		ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
		defer cancel()
		if job, err := eng.WaitTransfer(ctx, id); err != nil || job.Status != TransferCompleted {
			t.Fatalf("job = %+v, %v", job, err)
		}
	}
	ctx := context.Background()
	for _, file := range []string{"one.txt", "two.txt"} {
		if err := eng.WriteFileText(ctx, "mem", "m/"+file, file); err != nil {
			t.Fatal(err)
		}
		if err := eng.WriteFileText(ctx, "local", "here/"+file, file); err != nil {
			t.Fatal(err)
		}
	}

	folder := start("copy", "web", "d", "local", "d", true)
	waitFor(t, "both files", func() bool { return requests("large.txt") == 1 && requests("small.txt") == 1 })
	waitFor(t, "the small file", func() bool { _, err := os.Stat(filepath.Join(root, "d/small.txt")); return err == nil })
	if err := eng.HoldTransfers(HoldOnline); err != nil {
		t.Fatal(err)
	}
	waitFor(t, "the folder to be held", func() bool { return status(folder) == TransferPending })

	// What stays on this device, or on one storage, needs no network.
	finish(start("copy", "local", "here", "local", "there", true))
	finish(start("move", "mem", "m/two.txt", "mem", "m/three.txt", false))
	moved := start("move", "mem", "m", "local", "m", true)
	cancelled := start("copy", "mem", "m/one.txt", "local", "one.txt", false)
	waitFor(t, "the others to be held", func() bool {
		return status(moved) == TransferPending && status(cancelled) == TransferPending
	})
	eng.CancelTransfer(cancelled)
	waitFor(t, "the cancellation", func() bool { return status(cancelled) == TransferCancelled })

	// Now nothing at all may run.
	if err := eng.HoldTransfers(HoldAll); err != nil {
		t.Fatal(err)
	}
	local := start("copy", "local", "here/one.txt", "local", "one.txt", false)
	time.Sleep(50 * time.Millisecond)
	if status(local) != TransferPending || status(moved) != TransferPending || requests("large.txt") != 1 {
		t.Fatal("a job runs although all are held")
	}

	free()
	if err := eng.HoldTransfers(HoldNone); err != nil {
		t.Fatal(err)
	}
	finish(folder)
	finish(local)
	finish(moved)
	if n := requests("small.txt"); n != 1 {
		t.Errorf("the finished file was loaded %d times", n)
	}
	for file, size := range map[string]int64{"d/large.txt": 1000, "d/small.txt": 5, "m/one.txt": 7, "m/three.txt": 7} {
		if st, err := os.Stat(filepath.Join(root, file)); err != nil || st.Size() != size {
			t.Errorf("%s: %v, %v", file, st, err)
		}
	}
	if left, err := eng.List(ctx, "mem", "m"); err == nil && len(left) > 0 {
		t.Errorf("left behind: %v", left)
	}
	if err := eng.HoldTransfers("some"); err == nil {
		t.Error("an unknown scope was accepted")
	}
}

func TestInterruptedMoveThatWasDone(t *testing.T) {
	eng, _, err := NewEngine(filepath.Join(t.TempDir(), "vault.pq"), nil, t.TempDir())
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = eng.Close() }()
	ctx := context.Background()
	for _, file := range []string{"old/a.txt", "new/b.txt"} {
		if err := eng.WriteFileText(ctx, "local", file, "x"); err != nil {
			t.Fatal(err)
		}
	}
	for _, c := range []struct {
		src, dst string
		isDir    bool
		want     bool
	}{
		{"gone", "new", true, true},
		{"old", "new", true, false},
		{"gone", "gone2", true, false},
		{"old/gone.txt", "new/b.txt", false, true},
		{"old/a.txt", "new/b.txt", false, false},
		{"old/gone.txt", "new/gone.txt", false, false},
	} {
		if got := eng.wasMoved(ctx, "local", c.src, "local", c.dst, c.isDir); got != c.want {
			t.Errorf("%s to %s: %v", c.src, c.dst, got)
		}
	}
}
