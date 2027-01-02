package engine

import (
	"context"
	"errors"
	"fmt"
	"path"
	"slices"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/rclone/rclone/fs"
)

// findAbandonedAfter is how long a search goes on without anybody asking for it.
const findAbandonedAfter = 15 * time.Second

// FolderSearchStatus is how far a search for folders is.
type FolderSearchStatus struct {
	// FoldersSeen counts the folders that the storage has told about so far.
	FoldersSeen int  `json:"folders_seen"`
	Done        bool `json:"done"`
	// Folders are those with the file. Only there when it is done.
	Folders []string `json:"folders"`
}

type folderSearch struct {
	mu     sync.Mutex
	seen   map[string]struct{}
	found  []string
	err    error
	done   bool
	cancel context.CancelFunc
	// Ends the search, unless somebody asks for it.
	abandoned *time.Timer
}

// folderSearches are those that are going on or have an answer that nobody has taken yet.
type folderSearches struct {
	mu  sync.Mutex
	all map[string]*folderSearch
	// last is the newest id.
	last atomic.Int64
}

// FindFolders starts to look for all folders at and below dir that have a file with this name, and
// returns the id for FoundFolders. Folders called like one of skip are left out with everything in
// them. It lists the whole tree in one go, which takes far fewer requests than one per folder. The id
// is empty for a storage that can't do that.
func (e *Engine) FindFolders(ctx context.Context, remote, dir, name string, skip []string) (string, error) {
	f, err := e.getFs(ctx, remote)
	if err != nil {
		return "", err
	}
	listR := f.Features().ListR
	if listR == nil {
		return "", nil
	}
	dir = cleanRelPath(dir)
	id := strconv.FormatInt(e.searches.last.Add(1), 10)
	ctx, cancel := context.WithCancel(context.Background())
	s := &folderSearch{seen: map[string]struct{}{}, cancel: cancel}
	s.abandoned = time.AfterFunc(findAbandonedAfter, func() {
		cancel()
		e.searches.remove(id)
	})
	e.searches.mu.Lock()
	if e.searches.all == nil {
		e.searches.all = map[string]*folderSearch{}
	}
	e.searches.all[id] = s
	e.searches.mu.Unlock()

	go func() {
		defer cancel()
		err := listR(ctx, dir, func(entries fs.DirEntries) error {
			s.take(entries, dir, name, skip)
			return ctx.Err()
		})
		s.mu.Lock()
		defer s.mu.Unlock()
		if err != nil {
			s.err = fmt.Errorf("engine: list everything in %s:%s: %w", remote, dir, err)
		}
		s.done = true
	}()
	return id, nil
}

func (s *folderSearch) take(entries fs.DirEntries, root, name string, skip []string) {
	s.mu.Lock()
	defer s.mu.Unlock()
	for _, entry := range entries {
		folder := entry.Remote()
		_, isDir := entry.(fs.Directory)
		if !isDir {
			folder = cleanRelPath(path.Dir(folder))
		}
		below := strings.Split(strings.TrimPrefix(strings.TrimPrefix(folder, root), "/"), "/")
		if slices.ContainsFunc(below, func(part string) bool { return slices.Contains(skip, part) }) {
			continue
		}
		// Not every storage tells about a folder that only has folders in it.
		for known := false; !known && len(folder) >= len(root); folder = cleanRelPath(path.Dir(folder)) {
			if _, known = s.seen[folder]; !known {
				s.seen[folder] = struct{}{}
			}
			if folder == root {
				break
			}
		}
		if !isDir && path.Base(entry.Remote()) == name {
			s.found = append(s.found, cleanRelPath(path.Dir(entry.Remote())))
		}
	}
}

// FoundFolders returns how far a search is. The answer of a finished one is given once.
func (e *Engine) FoundFolders(id string) (FolderSearchStatus, error) {
	e.searches.mu.Lock()
	s := e.searches.all[id]
	e.searches.mu.Unlock()
	if s == nil {
		return FolderSearchStatus{}, errors.New("engine: this search has ended")
	}
	s.abandoned.Reset(findAbandonedAfter)
	s.mu.Lock()
	defer s.mu.Unlock()
	status := FolderSearchStatus{FoldersSeen: len(s.seen), Done: s.done, Folders: []string{}}
	if !s.done {
		return status, nil
	}
	s.abandoned.Stop()
	e.searches.remove(id)
	if s.err != nil {
		return FolderSearchStatus{}, s.err
	}
	slices.Sort(s.found)
	// Google Drive can have two files with one name in a folder.
	status.Folders = append(status.Folders, slices.Compact(s.found)...)
	return status, nil
}

func (s *folderSearches) remove(id string) {
	s.mu.Lock()
	defer s.mu.Unlock()
	delete(s.all, id)
}
