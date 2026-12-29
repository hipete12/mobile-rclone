package engine

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"sync"
	"sync/atomic"
	"testing"
	"time"
)

func waitFor(t *testing.T, what string, ok func() bool) {
	t.Helper()
	for deadline := time.Now().Add(5 * time.Second); time.Now().Before(deadline); time.Sleep(2 * time.Millisecond) {
		if ok() {
			return
		}
	}
	t.Fatalf("timed out waiting for %s", what)
}

func (l *fileLimiter) snapshot() (inUse, waiting int) {
	l.mu.Lock()
	defer l.mu.Unlock()
	return l.inUse, len(l.waiters)
}

func TestFileLimiterNeverExceedsLimit(t *testing.T) {
	var l fileLimiter
	l.setLimit(3)
	var active, peak atomic.Int64
	var wg sync.WaitGroup
	for i := range 40 {
		wg.Add(1)
		go func() {
			defer wg.Done()
			n, err := l.acquire(context.Background(), 1+i%4, nil)
			if err != nil {
				t.Error(err)
				return
			}
			now := active.Add(int64(n))
			for p := peak.Load(); now > p && !peak.CompareAndSwap(p, now); p = peak.Load() {
			}
			time.Sleep(time.Millisecond)
			active.Add(-int64(n))
			l.release(n)
		}()
	}
	wg.Wait()
	if got := peak.Load(); got != 3 {
		t.Fatalf("peak = %d, want 3", got)
	}
	if inUse, waiting := l.snapshot(); inUse != 0 || waiting != 0 {
		t.Fatalf("leaked slots: inUse=%d waiting=%d", inUse, waiting)
	}
}

func TestFileLimiterCancelAndResize(t *testing.T) {
	var l fileLimiter
	l.setLimit(1)
	if n, _ := l.acquire(context.Background(), 1, nil); n != 1 {
		t.Fatalf("first grant = %d", n)
	}
	ctx, cancel := context.WithCancel(context.Background())
	errCh := make(chan error, 1)
	go func() { _, err := l.acquire(ctx, 1, nil); errCh <- err }()
	waitFor(t, "the first waiter", func() bool { _, w := l.snapshot(); return w == 1 })
	granted := make(chan int, 1)
	go func() { n, _ := l.acquire(context.Background(), 4, nil); granted <- n }()
	waitFor(t, "the second waiter", func() bool { _, w := l.snapshot(); return w == 2 })

	cancel()
	if err := <-errCh; !errors.Is(err, context.Canceled) {
		t.Fatalf("cancelled wait returned %v", err)
	}
	l.setLimit(3) // room for two more, right away
	if n := <-granted; n != 2 {
		t.Fatalf("folder got %d slots, want the 2 free ones", n)
	}
	l.setLimit(1)
	l.release(2)
	l.release(1)
	if inUse, _ := l.snapshot(); inUse != 0 {
		t.Fatalf("inUse = %d", inUse)
	}
}

// Single files, folders and direct uploads share one limit, wait as "pending", and can be cancelled.
func TestTransferLimitsAreSharedByAllJobs(t *testing.T) {
	dir := t.TempDir()
	root := filepath.Join(dir, "root")
	other := filepath.Join(dir, "other")
	for i := range 6 {
		p := filepath.Join(root, "album", fmt.Sprintf("%d.bin", i))
		if err := os.MkdirAll(filepath.Dir(p), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(p, bytes.Repeat([]byte{byte(i)}, 4096), 0o600); err != nil {
			t.Fatal(err)
		}
	}
	if err := os.MkdirAll(other, 0o755); err != nil {
		t.Fatal(err)
	}
	eng, _, err := NewEngine(filepath.Join(dir, "vault.pq"), nil, root)
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = eng.Close() }()
	if err := eng.CreateOrUpdateRemote("cloud", "alias", map[string]string{"remote": other}, nil); err != nil {
		t.Fatal(err)
	}

	eng.SetTransferLimits(1, 1)
	// Hold the only upload slot, so that everything below has to wait.
	up := &eng.transfers.uploads
	if n, err := up.acquire(context.Background(), 1, nil); n != 1 || err != nil {
		t.Fatal(n, err)
	}
	folder, err := eng.StartTransfer("copy", "local", "album", "cloud", "album", true)
	if err != nil {
		t.Fatal(err)
	}
	waitFor(t, "the folder to queue", func() bool { _, w := up.snapshot(); return w == 1 })
	single, err := eng.StartTransfer("copy", "local", "album/0.bin", "cloud", "one.bin", false)
	if err != nil {
		t.Fatal(err)
	}
	waitFor(t, "the file to queue", func() bool { _, w := up.snapshot(); return w == 2 })
	direct := make(chan error, 1)
	go func() {
		direct <- eng.UploadFromLocalFileTrackedWithOptions(context.Background(),
			filepath.Join(root, "album", "1.bin"), "cloud", "direct.bin", true, "batch#0", true)
	}()
	waitFor(t, "the upload to queue", func() bool { _, w := up.snapshot(); return w == 3 })
	for _, id := range []string{folder.ID, single.ID, "batch#0"} {
		if j, ok := eng.GetTransfer(id); !ok || j.Status != TransferPending {
			t.Fatalf("job %s should be pending: %+v", id, j)
		}
	}

	eng.CancelTransfer(single.ID)
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	if j, err := eng.WaitTransfer(ctx, single.ID); err != nil || j.Status != TransferCancelled {
		t.Fatalf("queued job was not cancelled: %+v %v", j, err)
	}

	// Downloads have their own limit and are not held up.
	if _, err := eng.DownloadToLocalFileTracked(ctx, "local", "album/2.bin", filepath.Join(dir, "d.bin"), true); err != nil {
		t.Fatal(err)
	}

	up.release(1)
	if j, err := eng.WaitTransfer(ctx, folder.ID); err != nil || j.Status != TransferCompleted {
		t.Fatalf("folder: %+v %v", j, err)
	}
	if err := <-direct; err != nil {
		t.Fatal(err)
	}
	if got, _ := os.ReadDir(filepath.Join(other, "album")); len(got) != 6 {
		t.Fatalf("copied %d files, want 6", len(got))
	}
	if _, err := os.Stat(filepath.Join(other, "one.bin")); err == nil {
		t.Fatal("the cancelled copy ran anyway")
	}
	waitFor(t, "all slots to be free", func() bool { n, w := up.snapshot(); return n == 0 && w == 0 })
}
