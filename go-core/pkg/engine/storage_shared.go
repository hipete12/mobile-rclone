package engine

import (
	"errors"
	"fmt"
	"maps"
	"os"

	"github.com/hipete12/mobile-rclone/go-core/pkg/pqvault"
)

// The vault can be open in two programs at once: the app and the background service of `mrc`. Both
// keep it in memory. Before one of them writes, it takes over what the other one has changed.

type sections = map[string]map[string]string

// isSameFile tells whether the vault was not written since then. Each write makes a new file.
func isSameFile(then, now os.FileInfo) bool {
	return then != nil && os.SameFile(then, now) &&
		then.ModTime().Equal(now.ModTime()) && then.Size() == now.Size()
}

func cloneSections(from sections) sections {
	out := make(sections, len(from))
	for name, section := range from {
		out[name] = maps.Clone(section)
	}
	return out
}

// readVault returns what is on the disk now, or nil when there is no vault.
func (s *PQEncryptedStorage) readVault() (sections, os.FileInfo, error) {
	// Before reading: a later change is seen the next time.
	stamp, _ := os.Stat(s.vaultPath)
	data, err := os.ReadFile(s.vaultPath)
	if errors.Is(err, os.ErrNotExist) || err == nil && len(data) == 0 {
		return nil, nil, nil
	}
	if err != nil {
		return nil, nil, fmt.Errorf("engine: read config vault: %w", err)
	}
	plain, err := pqvault.OpenHybrid(s.keyPair, data, []byte(vaultConfigAAD))
	if err != nil {
		return nil, nil, fmt.Errorf("engine: decrypt config vault: %w", err)
	}
	defer clear(plain)
	found, err := parseINI(string(plain))
	return found, stamp, err
}

// takeOver adds what another program has saved since the vault was read or written here. What was
// changed on this side and isn't saved yet wins. Needs the lock `saving`.
func (s *PQEncryptedStorage) takeOver() error {
	if now, err := os.Stat(s.vaultPath); err != nil || isSameFile(s.stamp, now) {
		return nil
	}
	theirs, stamp, err := s.readVault()
	if err != nil || theirs == nil {
		return err
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	if !sameRemotes(s.saved, theirs) {
		s.changedOutside.Store(true)
	}
	s.sections = mergeSections(s.saved, s.sections, theirs)
	s.saved, s.stamp = theirs, stamp
	return nil
}

// refresh looks whether another program has changed the vault. It costs one look at the date of the
// file when nothing has changed.
func (s *PQEncryptedStorage) refresh() {
	// A save takes over the changes itself.
	if s.vaultPath == "" || !s.saving.TryLock() {
		return
	}
	defer s.saving.Unlock()
	_ = s.takeOver()
}

// changesWithUse are the values that rclone replaces on its own while a remote is used.
func changesWithUse(key string) bool {
	return key == "token"
}

func sameSection(a, b map[string]string) bool {
	same := func(a, b map[string]string) bool {
		for key, value := range a {
			if other, ok := b[key]; !changesWithUse(key) && (!ok || other != value) {
				return false
			}
		}
		return true
	}
	return same(a, b) && same(b, a)
}

func sameRemotes(a, b sections) bool {
	if len(a) != len(b) {
		return false
	}
	for name, section := range a {
		if other, ok := b[name]; !ok || !sameSection(section, other) {
			return false
		}
	}
	return true
}

// mergeSections applies the changes between before and ours to theirs.
func mergeSections(before, ours, theirs sections) sections {
	out := make(sections, len(theirs))
	for name, their := range theirs {
		old, wasThere := before[name]
		our, isThere := ours[name]
		switch {
		case !isThere && wasThere: // removed here
		case !isThere:
			out[name] = maps.Clone(their)
		default:
			merged := maps.Clone(their)
			for key := range old {
				if _, ok := our[key]; !ok {
					delete(merged, key)
				}
			}
			for key, value := range our {
				if oldValue, ok := old[key]; !ok || oldValue != value {
					merged[key] = value
				}
			}
			out[name] = merged
		}
	}
	for name, our := range ours {
		if _, ok := theirs[name]; ok {
			continue
		}
		// Removed by the other program, unless it was changed here in the meantime.
		if old, wasThere := before[name]; !wasThere || !sameSection(old, our) {
			out[name] = maps.Clone(our)
		}
	}
	return out
}
