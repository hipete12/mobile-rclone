package engine

import (
	"context"
	"errors"
	"fmt"
	"sync"

	"github.com/rclone/rclone/fs"
)

// HoldScope says which transfer jobs have to wait.
type HoldScope string

const (
	HoldNone HoldScope = "none"
	// HoldOnline holds only the jobs that send or receive data, for example on mobile data.
	HoldOnline HoldScope = "online"
	HoldAll    HoldScope = "all"
)

type transferHold struct {
	mu      sync.Mutex
	scope   HoldScope
	changed chan struct{} // closed with every change
}

func (h *transferHold) set(scope HoldScope) {
	h.mu.Lock()
	defer h.mu.Unlock()
	if h.scope == scope {
		return
	}
	h.scope = scope
	if h.changed != nil {
		close(h.changed)
		h.changed = nil
	}
}

// state returns whether a job has to wait, and a channel that is closed when that may change.
func (h *transferHold) state(usesData bool) (bool, <-chan struct{}) {
	h.mu.Lock()
	defer h.mu.Unlock()
	if h.changed == nil {
		h.changed = make(chan struct{})
	}
	return h.scope == HoldAll || h.scope == HoldOnline && usesData, h.changed
}

// wait returns once jobs may run, or when ctx ends. onWait runs before waiting.
func (h *transferHold) wait(ctx context.Context, usesData bool, onWait func()) error {
	for first := true; ; first = false {
		held, changed := h.state(usesData)
		if !held {
			return ctx.Err()
		}
		if first {
			onWait()
		}
		select {
		case <-changed:
		case <-ctx.Done():
			return ctx.Err()
		}
	}
}

// watch returns a context that ends when jobs have to wait.
func (h *transferHold) watch(ctx context.Context, usesData bool) (context.Context, context.CancelFunc) {
	ctx, cancel := context.WithCancel(ctx)
	go func() {
		for {
			held, changed := h.state(usesData)
			if held {
				cancel()
				return
			}
			select {
			case <-changed:
			case <-ctx.Done():
				return
			}
		}
	}()
	return ctx, cancel
}

// HoldTransfers makes the jobs of StartTransfer wait. Those that are running stop and go on later:
// a folder with the files that are missing, a file from the start. Tracked uploads and downloads of
// single files are not affected, because their callers wait for them.
func (e *Engine) HoldTransfers(scope HoldScope) error {
	switch scope {
	case HoldNone, HoldOnline, HoldAll:
		e.transfers.hold.set(scope)
		return nil
	}
	return fmt.Errorf("engine: unknown scope %q (expected none, online, or all)", scope)
}

// usesData reports whether the content of the files goes through this device and a network.
func (e *Engine) usesData(ctx context.Context, op, srcRemote, dstRemote string) bool {
	if e.isLocalStorage(srcRemote, nil) && e.isLocalStorage(dstRemote, nil) {
		return false
	}
	if srcRemote != dstRemote {
		return true
	}
	f, err := e.getFs(ctx, srcRemote)
	if err != nil {
		return true
	}
	// The storage does it on its own side.
	features := f.Features()
	return features.Copy == nil && (op != "move" || features.Move == nil)
}

// wasMoved reports whether a move that was interrupted had moved everything already.
func (e *Engine) wasMoved(ctx context.Context, srcRemote, srcPath, dstRemote, dstPath string, isDir bool) bool {
	var err error
	if isDir {
		_, err = e.List(ctx, srcRemote, srcPath)
	} else {
		_, err = e.Stat(ctx, srcRemote, srcPath)
	}
	if !errors.Is(err, fs.ErrorDirNotFound) && !errors.Is(err, fs.ErrorObjectNotFound) {
		return false
	}
	if isDir {
		_, err = e.List(ctx, dstRemote, dstPath)
	} else {
		_, err = e.Stat(ctx, dstRemote, dstPath)
	}
	return err == nil
}
