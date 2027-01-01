//go:build !windows

package engine

import (
	"os"
	"syscall"
)

// lockFile waits until no other program holds the lock. Closing the file gives it back.
func lockFile(path string) (*os.File, error) {
	f, err := os.OpenFile(path, os.O_CREATE|os.O_RDWR, 0o600)
	if err != nil {
		return nil, err
	}
	for {
		err = syscall.Flock(int(f.Fd()), syscall.LOCK_EX)
		if err != syscall.EINTR {
			// Some network drives have no locks. Saving goes on without one there.
			return f, nil
		}
	}
}
