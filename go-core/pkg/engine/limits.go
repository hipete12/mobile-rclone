package engine

import (
	"context"
	"sync"
)

// MaxParallelFiles is the largest accepted number of files transferred at once per direction.
const MaxParallelFiles = 1000

// fileLimiter caps how many files move at once in one direction, across all jobs. Waiting jobs
// start in the order they arrived. A limit of 0 means no cap.
type fileLimiter struct {
	mu      sync.Mutex
	limit   int
	inUse   int
	waiters []*limitWaiter
}

type limitWaiter struct {
	want    int
	granted int
	ready   chan struct{}
}

// setLimit applies to waiting jobs right away. Running files are never interrupted by a lower limit.
func (l *fileLimiter) setLimit(limit int) {
	l.mu.Lock()
	defer l.mu.Unlock()
	l.limit = min(max(limit, 0), MaxParallelFiles)
	l.wakeLocked()
}

func (l *fileLimiter) current() int {
	l.mu.Lock()
	defer l.mu.Unlock()
	return l.limit
}

// tryGrantLocked takes up to want slots: a folder job uses what is free and starts with at least one.
func (l *fileLimiter) tryGrantLocked(want int) int {
	if l.limit == 0 {
		l.inUse += want
		return want
	}
	granted := min(want, l.limit-l.inUse)
	if granted <= 0 {
		return 0
	}
	l.inUse += granted
	return granted
}

func (l *fileLimiter) wakeLocked() {
	for len(l.waiters) > 0 {
		w := l.waiters[0]
		granted := l.tryGrantLocked(w.want)
		if granted == 0 {
			return
		}
		w.granted = granted
		l.waiters = l.waiters[1:]
		close(w.ready)
	}
}

// acquire waits for between 1 and want slots and returns how many it got. onWait runs before waiting.
func (l *fileLimiter) acquire(ctx context.Context, want int, onWait func()) (int, error) {
	if err := ctx.Err(); err != nil {
		return 0, err
	}
	l.mu.Lock()
	if len(l.waiters) == 0 {
		if granted := l.tryGrantLocked(want); granted > 0 {
			l.mu.Unlock()
			return granted, nil
		}
	}
	w := &limitWaiter{want: want, ready: make(chan struct{})}
	l.waiters = append(l.waiters, w)
	l.mu.Unlock()
	if onWait != nil {
		onWait()
	}

	select {
	case <-w.ready:
		return w.granted, nil
	case <-ctx.Done():
		l.mu.Lock()
		defer l.mu.Unlock()
		if w.granted > 0 { // granted at the same moment as the cancellation
			l.releaseLocked(w.granted)
			return 0, ctx.Err()
		}
		for i, other := range l.waiters {
			if other == w {
				l.waiters = append(l.waiters[:i], l.waiters[i+1:]...)
				break
			}
		}
		l.wakeLocked()
		return 0, ctx.Err()
	}
}

func (l *fileLimiter) release(n int) {
	l.mu.Lock()
	defer l.mu.Unlock()
	l.releaseLocked(n)
}

func (l *fileLimiter) releaseLocked(n int) {
	l.inUse -= n
	l.wakeLocked()
}

// SetTransferLimits sets how many files are uploaded and downloaded at once, counted over all
// tracked transfers. 0 removes the cap.
func (e *Engine) SetTransferLimits(uploads, downloads int) {
	e.transfers.uploads.setLimit(uploads)
	e.transfers.downloads.setLimit(downloads)
}

// limiterFor returns the limiter of a transfer between two remotes, or nil when both ends are on
// this device. Copies between two online remotes count as uploads.
func (tm *TransferManager) limiterFor(srcRemote, dstRemote string) *fileLimiter {
	switch {
	case dstRemote != DefaultLocalRemoteName:
		return &tm.uploads
	case srcRemote != DefaultLocalRemoteName:
		return &tm.downloads
	default:
		return nil
	}
}

// waitForSlots reports the job as pending while it waits and as running once it may start.
func (tm *TransferManager) waitForSlots(ctx context.Context, mj *managedJob, l *fileLimiter, want int) (int, error) {
	waited := false
	granted, err := l.acquire(ctx, want, func() {
		waited = true
		tm.mu.Lock()
		mj.job.Status = TransferPending
		tm.mu.Unlock()
	})
	if err == nil && waited {
		tm.mu.Lock()
		mj.markStartedLocked()
		tm.mu.Unlock()
	}
	return granted, err
}
