package engine

import (
	"context"
	"errors"
	"fmt"
	"sort"
	"sync"
	"sync/atomic"
	"time"
)

type TransferStatus string

const (
	TransferPending   TransferStatus = "pending"
	TransferRunning   TransferStatus = "running"
	TransferCompleted TransferStatus = "completed"
	TransferFailed    TransferStatus = "failed"
	TransferCancelled TransferStatus = "cancelled"
)

// TransferJob represents a background copy or move operation between remotes.
type TransferJob struct {
	ID            string         `json:"id"`
	Operation     string         `json:"operation"` // "copy" or "move"
	SrcRemote     string         `json:"src_remote"`
	SrcPath       string         `json:"src_path"`
	DstRemote     string         `json:"dst_remote"`
	DstPath       string         `json:"dst_path"`
	IsDir         bool           `json:"is_dir"`
	Status        TransferStatus `json:"status"`
	TotalBytes    int64          `json:"total_bytes"`
	Transferred   int64          `json:"transferred_bytes"`
	StartedAt     int64          `json:"started_at_millis"`
	FinishedAt    int64          `json:"finished_at_millis,omitempty"`
	Error         string         `json:"error,omitempty"`
}

type managedJob struct {
	job    TransferJob
	cancel context.CancelFunc
	done   chan struct{}
}

// TransferManager runs asynchronous cross-remote transfers with status tracking and cancellation.
type TransferManager struct {
	engine *Engine
	seq    atomic.Int64

	mu   sync.RWMutex
	jobs map[string]*managedJob
}

func NewTransferManager(eng *Engine) *TransferManager {
	return &TransferManager{
		engine: eng,
		jobs:   make(map[string]*managedJob),
	}
}

// StartTransfer schedules a background copy or move between any two remotes.
func (e *Engine) StartTransfer(op, srcRemote, srcPath, dstRemote, dstPath string, isDir bool) (*TransferJob, error) {
	if op != "copy" && op != "move" {
		return nil, fmt.Errorf("engine: unsupported transfer op %q (expected copy or move)", op)
	}
	id := fmt.Sprintf("tx-%d-%d", time.Now().UnixMilli(), e.transfers.seq.Add(1))
	ctx, cancel := context.WithCancel(context.Background())

	var totalBytes int64
	if !isDir {
		if st, err := e.Stat(ctx, srcRemote, srcPath); err == nil && st != nil {
			totalBytes = st.Size
		}
	}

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
			StartedAt:  time.Now().UnixMilli(),
		},
		cancel: cancel,
		done:   make(chan struct{}),
	}

	e.transfers.mu.Lock()
	e.transfers.jobs[id] = mj
	e.transfers.mu.Unlock()

	go func() {
		defer close(mj.done)
		defer cancel()

		var err error
		if op == "copy" {
			err = e.Copy(ctx, srcRemote, srcPath, dstRemote, dstPath, isDir)
		} else {
			err = e.Move(ctx, srcRemote, srcPath, dstRemote, dstPath, isDir)
		}

		e.transfers.mu.Lock()
		defer e.transfers.mu.Unlock()
		mj.job.FinishedAt = time.Now().UnixMilli()
		if err != nil {
			if errors.Is(err, context.Canceled) || ctx.Err() == context.Canceled {
				mj.job.Status = TransferCancelled
				mj.job.Error = "cancelled"
			} else {
				mj.job.Status = TransferFailed
				mj.job.Error = err.Error()
			}
			return
		}
		mj.job.Status = TransferCompleted
		if mj.job.TotalBytes > 0 {
			mj.job.Transferred = mj.job.TotalBytes
		}
	}()

	cp := mj.job
	return &cp, nil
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

// ListTransfers returns all transfer jobs sorted newest-first.
func (e *Engine) ListTransfers() []TransferJob {
	e.transfers.mu.RLock()
	defer e.transfers.mu.RUnlock()
	out := make([]TransferJob, 0, len(e.transfers.jobs))
	for _, mj := range e.transfers.jobs {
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
