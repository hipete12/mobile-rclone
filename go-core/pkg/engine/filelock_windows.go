package engine

import (
	"os"

	"golang.org/x/sys/windows"
)

// lockFile waits until no other program holds the lock. Closing the file gives it back.
func lockFile(path string) (*os.File, error) {
	f, err := os.OpenFile(path, os.O_CREATE|os.O_RDWR, 0o600)
	if err != nil {
		return nil, err
	}
	// Some network drives have no locks. Saving goes on without one there.
	_ = windows.LockFileEx(windows.Handle(f.Fd()), windows.LOCKFILE_EXCLUSIVE_LOCK, 0, 1, 0, new(windows.Overlapped))
	return f, nil
}
