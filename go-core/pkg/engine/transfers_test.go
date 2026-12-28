package engine

import (
	"bytes"
	"context"
	"os"
	"path/filepath"
	"testing"
	"time"
)

func TestTrackedUploadDownloadAndCopyReportProgressAndSpeed(t *testing.T) {
	dir := t.TempDir()
	vaultPath := filepath.Join(dir, "vault.pq")
	localRoot := filepath.Join(dir, "local_root")
	if err := os.MkdirAll(localRoot, 0o755); err != nil {
		t.Fatal(err)
	}

	eng, _, err := NewEngine(vaultPath, nil, localRoot)
	if err != nil {
		t.Fatalf("NewEngine: %v", err)
	}
	defer func() { _ = eng.Close() }()

	// Create a 2 MiB local payload outside localRoot to upload.
	payload := bytes.Repeat([]byte("0123456789ABCDEF"), 128*1024) // 2 MiB
	srcFile := filepath.Join(dir, "sample_upload.bin")
	if err := os.WriteFile(srcFile, payload, 0o600); err != nil {
		t.Fatal(err)
	}

	ctx := context.Background()
	// 1. Tracked upload -> appears in ListTransfers with operation="upload", bytes, and speed > 0
	if err := eng.UploadFromLocalFileTracked(ctx, srcFile, "local", "uploaded.bin", true); err != nil {
		t.Fatalf("UploadFromLocalFileTracked: %v", err)
	}

	// 2. Tracked download -> appears in ListTransfers with operation="download", bytes, and speed > 0
	dlDest := filepath.Join(dir, "downloaded.bin")
	n, err := eng.DownloadToLocalFileTracked(ctx, "local", "uploaded.bin", dlDest, true)
	if err != nil {
		t.Fatalf("DownloadToLocalFileTracked: %v", err)
	}
	if n != int64(len(payload)) {
		t.Fatalf("expected %d downloaded bytes, got %d", len(payload), n)
	}

	// 3. Untracked download -> must NOT add a noisy job to ListTransfers
	untrackedDest := filepath.Join(dir, "untracked.bin")
	if _, err := eng.DownloadToLocalFileTracked(ctx, "local", "uploaded.bin", untrackedDest, false); err != nil {
		t.Fatalf("untracked download: %v", err)
	}

	// 4. Async StartTransfer("upload", ...) -> also completes with bytes & speed
	job, err := eng.StartTransfer("upload", "local", "uploaded.bin", "local", "copied.bin", false)
	if err != nil {
		t.Fatalf("StartTransfer(upload): %v", err)
	}
	waitCtx, cancel := context.WithTimeout(ctx, 10*time.Second)
	defer cancel()
	done, err := eng.WaitTransfer(waitCtx, job.ID)
	if err != nil {
		t.Fatalf("WaitTransfer: %v", err)
	}
	if done.Status != TransferCompleted {
		t.Fatalf("expected completed, got %s (%s)", done.Status, done.Error)
	}
	if done.TotalBytes != int64(len(payload)) || done.Transferred != int64(len(payload)) {
		t.Fatalf("expected %d/%d bytes, got %d/%d", len(payload), len(payload), done.Transferred, done.TotalBytes)
	}
	if done.SpeedBytesPerSec <= 0 {
		t.Fatalf("expected positive speed, got %f", done.SpeedBytesPerSec)
	}

	jobs := eng.ListTransfers()
	if len(jobs) != 3 {
		t.Fatalf("expected exactly 3 tracked transfer jobs (upload, download, async upload), got %d", len(jobs))
	}
	ops := map[string]TransferJob{}
	for _, j := range jobs {
		ops[j.Operation+":"+j.DstPath] = j
	}
	upJob, ok := ops["upload:uploaded.bin"]
	if !ok {
		t.Fatalf("missing tracked upload job in %+v", jobs)
	}
	if upJob.Status != TransferCompleted || upJob.Transferred != int64(len(payload)) || upJob.SpeedBytesPerSec <= 0 {
		t.Fatalf("invalid upload job metrics: %+v", upJob)
	}

	dlJob, ok := ops["download:downloaded.bin"]
	if !ok {
		t.Fatalf("missing tracked download job in %+v", jobs)
	}
	if dlJob.Status != TransferCompleted || dlJob.Transferred != int64(len(payload)) || dlJob.SpeedBytesPerSec <= 0 {
		t.Fatalf("invalid download job metrics: %+v", dlJob)
	}

	// 5. Hidden child tracked upload -> GetTransfer(customID) works, ListTransfers() stays clean.
	hiddenID := "batch-test-item-1"
	if err := eng.UploadFromLocalFileTrackedWithOptions(ctx, srcFile, "local", "uploaded_hidden.bin", true, hiddenID, true); err != nil {
		t.Fatalf("UploadFromLocalFileTrackedWithOptions: %v", err)
	}
	hiddenJob, ok := eng.GetTransfer(hiddenID)
	if !ok {
		t.Fatalf("expected hidden job %q via GetTransfer", hiddenID)
	}
	if hiddenJob.Status != TransferCompleted || hiddenJob.Transferred != int64(len(payload)) {
		t.Fatalf("unexpected hidden job state: %+v", hiddenJob)
	}
	if got := len(eng.ListTransfers()); got != 3 {
		t.Fatalf("expected ListTransfers to remain 3 (excluding hidden child), got %d", got)
	}
}
