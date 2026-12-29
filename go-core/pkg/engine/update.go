package engine

import (
	"context"
	"errors"
	"fmt"
	"path/filepath"
	"time"

	"github.com/rclone/rclone/fs"
	"github.com/rclone/rclone/fs/hash"
	"github.com/rclone/rclone/fs/operations"
)

// DiffersFromRemote reports whether a local file has to be uploaded to bring the remote file up to
// date: it is missing there, or its size, modification time and checksum say it changed. In doubt
// the answer is true. It only reads.
//
// This is rclone's own rule, except that rclone's version may change or delete the remote file while
// comparing, and that it only compares sizes on remotes without modification times and checksums.
func (e *Engine) DiffersFromRemote(ctx context.Context, localPath, remote, relPath string) (bool, error) {
	dst, err := e.getObject(ctx, remote, relPath)
	if errors.Is(err, fs.ErrorObjectNotFound) || errors.Is(err, fs.ErrorDirNotFound) {
		return true, nil
	}
	if err != nil {
		return false, err
	}
	localDir, err := fs.NewFs(ctx, filepath.Dir(localPath))
	if err != nil {
		return false, fmt.Errorf("engine: open local folder: %w", err)
	}
	src, err := localDir.NewObject(ctx, filepath.Base(localPath))
	if err != nil {
		return true, nil // for example a symlink; the upload itself reports real problems
	}

	if src.Size() != dst.Size() {
		return true, nil
	}
	window := fs.GetModifyWindow(ctx, src.Fs(), dst.Fs())
	age := dst.ModTime(ctx).Sub(src.ModTime(ctx))
	if window != fs.ModTimeNotSupported && age.Abs() < window {
		return false, nil
	}
	same, kind, err := operations.CheckHashes(ctx, src, dst)
	if err != nil {
		return true, nil
	}
	if kind != hash.None {
		return !same, nil
	}
	if window != fs.ModTimeNotSupported {
		return true, nil
	}
	// The remote only knows when the file was uploaded: anything saved since then may differ. The
	// margin allows for clocks that are slightly apart.
	return age < time.Minute, nil
}
