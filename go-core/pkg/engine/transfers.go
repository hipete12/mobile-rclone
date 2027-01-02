package engine

import (
	"context"
	"errors"
	"fmt"
	"io"
	"sort"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/rclone/rclone/fs"
	"github.com/rclone/rclone/fs/accounting"
)

type TransferStatus string

const (
	TransferPending   TransferStatus = "pending"
	TransferRunning   TransferStatus = "running"
	TransferCompleted TransferStatus = "completed"
	TransferFailed    TransferStatus = "failed"
	TransferCancelled TransferStatus = "cancelled"
)

// TransferJob represents a background or tracked upload, download, copy, or move operation.
type TransferJob struct {
	ID               string         `json:"id"`
	Operation        string         `json:"operation"` // "copy", "move", "upload", or "download"
	SrcRemote        string         `json:"src_remote"`
	SrcPath          string         `json:"src_path"`
	DstRemote        string         `json:"dst_remote"`
	DstPath          string         `json:"dst_path"`
	IsDir            bool           `json:"is_dir"`
	Status           TransferStatus `json:"status"`
	TotalBytes       int64          `json:"total_bytes"`
	Transferred      int64          `json:"transferred_bytes"`
	SpeedBytesPerSec float64        `json:"speed_bytes_per_sec"`
	StartedAt        int64          `json:"started_at_millis"`
	FinishedAt       int64          `json:"finished_at_millis,omitempty"`
	Error            string         `json:"error,omitempty"`
}

type managedJob struct {
	job             TransferJob
	hidden          bool
	cancel          context.CancelFunc
	done            chan struct{}
	startedTime     time.Time
	lastSampleTime  time.Time
	lastSampleBytes int64
}

func (mj *managedJob) updateProgressLocked(transferred, total int64, rcloneSpeed float64) {
	now := time.Now()
	if total > 0 && total > mj.job.TotalBytes {
		mj.job.TotalBytes = total
	}
	if transferred > mj.job.Transferred {
		mj.job.Transferred = transferred
	}

	if rcloneSpeed > 0 {
		mj.job.SpeedBytesPerSec = rcloneSpeed
		mj.lastSampleTime = now
		mj.lastSampleBytes = mj.job.Transferred
		return
	}

	dt := now.Sub(mj.lastSampleTime).Seconds()
	if dt >= 0.2 {
		deltaBytes := mj.job.Transferred - mj.lastSampleBytes
		instSpeed := float64(deltaBytes) / dt
		if instSpeed < 0 {
			instSpeed = 0
		}
		if mj.job.SpeedBytesPerSec <= 0 {
			mj.job.SpeedBytesPerSec = instSpeed
		} else {
			// Smooth EWMA throughput to prevent jittery UI spikes.
			mj.job.SpeedBytesPerSec = 0.4*instSpeed + 0.6*mj.job.SpeedBytesPerSec
		}
		mj.lastSampleTime = now
		mj.lastSampleBytes = mj.job.Transferred
	} else if mj.job.SpeedBytesPerSec <= 0 && mj.job.Transferred > 0 {
		elapsed := now.Sub(mj.startedTime).Seconds()
		if elapsed > 0.001 {
			mj.job.SpeedBytesPerSec = float64(mj.job.Transferred) / elapsed
		}
	}
}

// markStartedLocked restarts the clock, so that waiting time doesn't lower the reported speed.
func (mj *managedJob) markStartedLocked() {
	now := time.Now()
	mj.job.Status = TransferRunning
	mj.job.StartedAt = now.UnixMilli()
	mj.startedTime = now
	mj.lastSampleTime = now
}

// markWaiting is for a job that is held. What it does later is counted from the start.
func (tm *TransferManager) markWaiting(mj *managedJob, isDir bool) {
	tm.mu.Lock()
	defer tm.mu.Unlock()
	mj.job.Status = TransferPending
	mj.job.SpeedBytesPerSec = 0
	mj.job.Transferred, mj.lastSampleBytes = 0, 0
	if isDir {
		mj.job.TotalBytes = 0
	}
}

func (mj *managedJob) finishLocked(err error, ctxErr error) {
	now := time.Now()
	mj.job.FinishedAt = now.UnixMilli()
	if err != nil {
		if errors.Is(err, context.Canceled) || ctxErr == context.Canceled {
			mj.job.Status = TransferCancelled
			mj.job.Error = "cancelled"
		} else {
			mj.job.Status = TransferFailed
			mj.job.Error = err.Error()
		}
		mj.job.SpeedBytesPerSec = 0
		return
	}
	mj.job.Status = TransferCompleted
	if mj.job.TotalBytes > 0 && mj.job.Transferred < mj.job.TotalBytes {
		mj.job.Transferred = mj.job.TotalBytes
	}
	if mj.job.Transferred > 0 && mj.job.SpeedBytesPerSec <= 0 {
		elapsed := now.Sub(mj.startedTime).Seconds()
		if elapsed < 0.001 {
			elapsed = 0.001
		}
		mj.job.SpeedBytesPerSec = float64(mj.job.Transferred) / elapsed
	}
}

// TransferManager runs asynchronous cross-remote transfers and tracks live upload/download progress.
type TransferManager struct {
	engine *Engine
	seq    atomic.Int64

	mu   sync.RWMutex
	jobs map[string]*managedJob

	uploads   fileLimiter
	downloads fileLimiter
	hold      transferHold
}

func NewTransferManager(eng *Engine) *TransferManager {
	return &TransferManager{
		engine: eng,
		jobs:   make(map[string]*managedJob),
	}
}

// registerTrackedJob registers a live tracked job (for synchronous upload/download calls that want
// real-time progress, speed, and cancellation inside the Transfers queue).
func (tm *TransferManager) registerTrackedJob(
	parentCtx context.Context,
	op, srcRemote, srcPath, dstRemote, dstPath string,
	totalBytes int64,
	isDir bool,
) (context.Context, *managedJob) {
	return tm.registerTrackedJobWithOptions(parentCtx, op, srcRemote, srcPath, dstRemote, dstPath, totalBytes, isDir, "", false)
}

func (tm *TransferManager) registerTrackedJobWithOptions(
	parentCtx context.Context,
	op, srcRemote, srcPath, dstRemote, dstPath string,
	totalBytes int64,
	isDir bool,
	customID string,
	hidden bool,
) (context.Context, *managedJob) {
	id := strings.TrimSpace(customID)
	if id == "" {
		id = fmt.Sprintf("tx-%d-%d", time.Now().UnixMilli(), tm.seq.Add(1))
	}
	ctx, cancel := context.WithCancel(parentCtx)
	now := time.Now()
	mj := &managedJob{
		job: TransferJob{
			ID:         id,
			Operation:  op,
			SrcRemote:  srcRemote,
			SrcPath:    cleanRelPath(srcPath),
			DstRemote:  dstRemote,
			DstPath:    cleanRelPath(dstPath),
			IsDir:      isDir,
			Status:     TransferRunning,
			TotalBytes: totalBytes,
			StartedAt:  now.UnixMilli(),
		},
		hidden:         hidden,
		cancel:         cancel,
		done:           make(chan struct{}),
		startedTime:    now,
		lastSampleTime: now,
	}
	tm.mu.Lock()
	// Prune finished hidden child jobs older than 30s so huge folder uploads do not accumulate map entries.
	cutoffMillis := now.Add(-30 * time.Second).UnixMilli()
	for oldID, oldJob := range tm.jobs {
		if oldJob.hidden &&
			oldJob.job.Status != TransferRunning &&
			oldJob.job.Status != TransferPending &&
			oldJob.job.FinishedAt > 0 &&
			oldJob.job.FinishedAt < cutoffMillis {
			delete(tm.jobs, oldID)
		}
	}
	tm.jobs[id] = mj
	tm.mu.Unlock()
	return ctx, mj
}

func (tm *TransferManager) updateJobProgress(mj *managedJob, transferred, total int64, rcloneSpeed float64) {
	tm.mu.Lock()
	mj.updateProgressLocked(transferred, total, rcloneSpeed)
	tm.mu.Unlock()
}

func (tm *TransferManager) finishTrackedJob(mj *managedJob, err error, ctxErr error) {
	tm.mu.Lock()
	mj.finishLocked(err, ctxErr)
	tm.mu.Unlock()
	close(mj.done)
}

// progressReader wraps an io.Reader to report live bytes transferred and speed to TransferManager.
type progressReader struct {
	r            io.Reader
	tm           *TransferManager
	mj           *managedJob
	totalBytes   int64
	readBytes    int64
	lastReportAt time.Time
}

func newProgressReader(r io.Reader, tm *TransferManager, mj *managedJob, totalBytes int64) *progressReader {
	return &progressReader{
		r:            r,
		tm:           tm,
		mj:           mj,
		totalBytes:   totalBytes,
		lastReportAt: time.Now(),
	}
}

func (p *progressReader) Read(buf []byte) (int, error) {
	n, err := p.r.Read(buf)
	if n > 0 {
		p.readBytes += int64(n)
		now := time.Now()
		if now.Sub(p.lastReportAt) >= 120*time.Millisecond || err == io.EOF {
			p.tm.updateJobProgress(p.mj, p.readBytes, p.totalBytes, 0)
			p.lastReportAt = now
		}
	}
	if err == io.EOF {
		p.tm.updateJobProgress(p.mj, p.readBytes, p.totalBytes, 0)
	}
	return n, err
}

func (p *progressReader) Close() error {
	if c, ok := p.r.(io.Closer); ok {
		return c.Close()
	}
	return nil
}

// StartTransfer schedules a background copy, move, upload, or download between any two remotes
// with live byte progress and transfer speed reported via rclone's per-job accounting group.
func (e *Engine) StartTransfer(op, srcRemote, srcPath, dstRemote, dstPath string, isDir bool) (*TransferJob, error) {
	if op != "copy" && op != "move" && op != "upload" && op != "download" {
		return nil, fmt.Errorf("engine: unsupported transfer op %q (expected copy, move, upload, or download)", op)
	}
	var totalBytes int64
	if !isDir {
		if st, err := e.Stat(context.Background(), srcRemote, srcPath); err == nil && st != nil {
			totalBytes = st.Size
		}
	}

	ctx, mj := e.transfers.registerTrackedJob(
		context.Background(),
		op,
		srcRemote,
		srcPath,
		dstRemote,
		dstPath,
		totalBytes,
		isDir,
	)

	go func() {
		defer mj.cancel()

		usesData := e.usesData(ctx, op, srcRemote, dstRemote)
		for interrupted := false; ; interrupted = true {
			waited := false
			err := e.transfers.hold.wait(ctx, usesData, func() {
				waited = true
				e.transfers.markWaiting(mj, isDir)
			})
			if err != nil {
				e.transfers.finishTrackedJob(mj, err, ctx.Err())
				return
			}
			if interrupted && op == "move" && e.wasMoved(ctx, srcRemote, srcPath, dstRemote, dstPath, isDir) {
				e.transfers.finishTrackedJob(mj, nil, nil)
				return
			}
			if waited || interrupted {
				e.transfers.mu.Lock()
				mj.markStartedLocked()
				e.transfers.mu.Unlock()
			}
			runCtx, stop := e.transfers.hold.watch(ctx, usesData)
			err = e.runTransfer(runCtx, mj, op, srcRemote, srcPath, dstRemote, dstPath, isDir)
			held := runCtx.Err() != nil && ctx.Err() == nil
			stop()
			// A folder can end without an error although files are missing.
			if held && (err != nil || isDir) {
				continue
			}
			e.transfers.finishTrackedJob(mj, err, ctx.Err())
			return
		}
	}()

	e.transfers.mu.RLock()
	cp := mj.job
	e.transfers.mu.RUnlock()
	return &cp, nil
}

// runTransfer does the work of a job, once it gets its slots, and reports the progress.
func (e *Engine) runTransfer(ctx context.Context, mj *managedJob, op, srcRemote, srcPath, dstRemote, dstPath string, isDir bool) error {
	workCtx := ctx
	if limiter := e.transfers.limiterFor(srcRemote, dstRemote); limiter != nil {
		// A folder transfers several files at once, up to rclone's default when nothing is set.
		want := 1
		if isDir {
			if want = limiter.current(); want == 0 {
				want = fs.GetConfig(ctx).Transfers
			}
		}
		slots, err := e.transfers.waitForSlots(ctx, mj, limiter, want)
		if err != nil {
			return err
		}
		defer limiter.release(slots)
		if isDir {
			var ci *fs.ConfigInfo
			workCtx, ci = fs.AddConfig(ctx)
			ci.Transfers = slots
		}
	}

	jobCtx := accounting.WithStatsGroup(workCtx, mj.job.ID)
	stats := accounting.StatsGroup(jobCtx, mj.job.ID)
	stats.ResetCounters()

	stopPoll := make(chan struct{})
	pollDone := make(chan struct{})
	go func() {
		defer close(pollDone)
		ticker := time.NewTicker(200 * time.Millisecond)
		defer ticker.Stop()
		for {
			select {
			case <-ticker.C:
				transferred := stats.GetBytes()
				var rcloneTotal int64
				var rcloneSpeed float64
				if rs, err := stats.RemoteStats(); err == nil {
					if tb, ok := rs["totalBytes"].(int64); ok && tb > 0 {
						rcloneTotal = tb
					}
					if sp, ok := rs["speed"].(float64); ok && sp > 0 {
						rcloneSpeed = sp
					}
				}
				e.transfers.updateJobProgress(mj, transferred, rcloneTotal, rcloneSpeed)
			case <-stopPoll:
				return
			}
		}
	}()

	var err error
	if op == "move" {
		err = e.Move(jobCtx, srcRemote, srcPath, dstRemote, dstPath, isDir)
	} else {
		// "copy", "upload", and "download" perform a copy operation across remotes.
		err = e.Copy(jobCtx, srcRemote, srcPath, dstRemote, dstPath, isDir)
	}

	close(stopPoll)
	<-pollDone

	// Capture final accounted byte count before finishing.
	finalBytes := stats.GetBytes()
	var finalTotal int64
	var finalSpeed float64
	if rs, rErr := stats.RemoteStats(); rErr == nil {
		if tb, ok := rs["totalBytes"].(int64); ok && tb > 0 {
			finalTotal = tb
		}
		if sp, ok := rs["speed"].(float64); ok && sp > 0 {
			finalSpeed = sp
		}
	}
	if finalBytes > 0 || finalTotal > 0 {
		e.transfers.updateJobProgress(mj, finalBytes, finalTotal, finalSpeed)
	}
	return err
}

// GetTransfer returns the latest state of a transfer job.
func (e *Engine) GetTransfer(id string) (*TransferJob, bool) {
	e.transfers.mu.RLock()
	defer e.transfers.mu.RUnlock()
	mj, ok := e.transfers.jobs[id]
	if !ok {
		return nil, false
	}
	cp := mj.job
	return &cp, true
}

// WaitTransfer blocks until a transfer job completes (primarily useful in tests and synchronous callers).
func (e *Engine) WaitTransfer(ctx context.Context, id string) (*TransferJob, error) {
	e.transfers.mu.RLock()
	mj, ok := e.transfers.jobs[id]
	e.transfers.mu.RUnlock()
	if !ok {
		return nil, fmt.Errorf("engine: transfer %q not found", id)
	}
	select {
	case <-mj.done:
		e.transfers.mu.RLock()
		cp := mj.job
		e.transfers.mu.RUnlock()
		return &cp, nil
	case <-ctx.Done():
		return nil, ctx.Err()
	}
}

// CancelTransfer cancels a running transfer job.
func (e *Engine) CancelTransfer(id string) bool {
	e.transfers.mu.RLock()
	mj, ok := e.transfers.jobs[id]
	e.transfers.mu.RUnlock()
	if !ok {
		return false
	}
	mj.cancel()
	return true
}

// ListTransfers returns all non-hidden transfer jobs sorted newest-first.
func (e *Engine) ListTransfers() []TransferJob {
	e.transfers.mu.RLock()
	defer e.transfers.mu.RUnlock()
	out := make([]TransferJob, 0, len(e.transfers.jobs))
	for _, mj := range e.transfers.jobs {
		if mj.hidden {
			continue
		}
		out = append(out, mj.job)
	}
	sort.Slice(out, func(i, j int) bool {
		return out[i].StartedAt > out[j].StartedAt
	})
	return out
}

// ClearFinishedTransfers removes completed, failed, and cancelled jobs from the list.
func (e *Engine) ClearFinishedTransfers() {
	e.transfers.mu.Lock()
	defer e.transfers.mu.Unlock()
	for id, mj := range e.transfers.jobs {
		if mj.job.Status != TransferRunning && mj.job.Status != TransferPending {
			delete(e.transfers.jobs, id)
		}
	}
}

func (tm *TransferManager) CancelAll() {
	tm.mu.RLock()
	cancels := make([]context.CancelFunc, 0, len(tm.jobs))
	for _, mj := range tm.jobs {
		cancels = append(cancels, mj.cancel)
	}
	tm.mu.RUnlock()
	for _, c := range cancels {
		c()
	}
}
