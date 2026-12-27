package engine

import (
	"bytes"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"sync"

	"github.com/hipete12/mobile-rclone/go-core/pkg/pqvault"
	"github.com/rclone/rclone/fs/config"
	"github.com/unknwon/goconfig"
)

const vaultConfigAAD = "mobile-rclone:rclone.conf:v1"

// PQEncryptedStorage implements rclone's config.Storage interface while keeping
// the configuration file encrypted at rest using ML-KEM-1024 + X25519 +
// XChaCha20-Poly1305. Plaintext rclone.conf is never written to disk.
type PQEncryptedStorage struct {
	mu        sync.RWMutex
	vaultPath string
	keyPair   *pqvault.KeyPair
	sections  map[string]map[string]string
}

var _ config.Storage = (*PQEncryptedStorage)(nil)

// NewPQEncryptedStorage creates a new post-quantum encrypted rclone config store.
// If vaultPath is empty, the store operates purely in memory (useful for ephemeral sessions/tests).
func NewPQEncryptedStorage(vaultPath string, kp *pqvault.KeyPair) (*PQEncryptedStorage, error) {
	if vaultPath != "" && kp == nil {
		return nil, errors.New("engine: keyPair is required when vaultPath is set")
	}
	return &PQEncryptedStorage{
		vaultPath: vaultPath,
		keyPair:   kp,
		sections:  make(map[string]map[string]string),
	}, nil
}

func (s *PQEncryptedStorage) GetSectionList() []string {
	s.mu.RLock()
	defer s.mu.RUnlock()
	out := make([]string, 0, len(s.sections))
	for name := range s.sections {
		out = append(out, name)
	}
	sort.Strings(out)
	return out
}

func (s *PQEncryptedStorage) HasSection(section string) bool {
	s.mu.RLock()
	defer s.mu.RUnlock()
	_, ok := s.sections[section]
	return ok
}

func (s *PQEncryptedStorage) DeleteSection(section string) {
	s.mu.Lock()
	defer s.mu.Unlock()
	delete(s.sections, section)
}

func (s *PQEncryptedStorage) GetKeyList(section string) []string {
	s.mu.RLock()
	defer s.mu.RUnlock()
	m, ok := s.sections[section]
	if !ok {
		return nil
	}
	keys := make([]string, 0, len(m))
	for k := range m {
		keys = append(keys, k)
	}
	sort.Strings(keys)
	return keys
}

func (s *PQEncryptedStorage) GetValue(section, key string) (string, bool) {
	s.mu.RLock()
	defer s.mu.RUnlock()
	m, ok := s.sections[section]
	if !ok {
		return "", false
	}
	v, found := m[key]
	return v, found
}

func (s *PQEncryptedStorage) SetValue(section, key, value string) {
	s.mu.Lock()
	defer s.mu.Unlock()
	m, ok := s.sections[section]
	if !ok {
		m = make(map[string]string)
		s.sections[section] = m
	}
	m[key] = value
}

func (s *PQEncryptedStorage) DeleteKey(section, key string) bool {
	s.mu.Lock()
	defer s.mu.Unlock()
	m, ok := s.sections[section]
	if !ok {
		return false
	}
	if _, exists := m[key]; !exists {
		return false
	}
	delete(m, key)
	return true
}

// Load reads and decrypts the post-quantum vault file from disk into memory.
// If the file does not exist yet, it initializes an empty configuration.
func (s *PQEncryptedStorage) Load() error {
	if s.vaultPath == "" {
		return nil
	}
	data, err := os.ReadFile(s.vaultPath)
	if err != nil {
		if errors.Is(err, os.ErrNotExist) {
			return nil
		}
		return fmt.Errorf("engine: read config vault: %w", err)
	}
	if len(data) == 0 {
		return nil
	}
	plain, err := pqvault.OpenHybrid(s.keyPair, data, []byte(vaultConfigAAD))
	if err != nil {
		return fmt.Errorf("engine: decrypt config vault: %w", err)
	}
	defer clear(plain)

	_, err = s.ImportINI(string(plain), false)
	return err
}

// Save encrypts the in-memory INI configuration with ML-KEM-1024 + X25519 + XChaCha20-Poly1305
// and writes it atomically to disk with 0600 permissions.
func (s *PQEncryptedStorage) Save() error {
	if s.vaultPath == "" {
		return nil
	}
	serialized, err := s.Serialize()
	if err != nil {
		return err
	}
	plain := []byte(serialized)
	defer clear(plain)

	sealed, err := pqvault.SealHybrid(s.keyPair.Public(), plain, []byte(vaultConfigAAD))
	if err != nil {
		return fmt.Errorf("engine: seal config vault: %w", err)
	}

	dir := filepath.Dir(s.vaultPath)
	if err := os.MkdirAll(dir, 0o700); err != nil {
		return fmt.Errorf("engine: create vault dir: %w", err)
	}

	tmpPath := s.vaultPath + ".tmp"
	if err := os.WriteFile(tmpPath, sealed, 0o600); err != nil {
		return fmt.Errorf("engine: write temp vault: %w", err)
	}
	if err := os.Rename(tmpPath, s.vaultPath); err != nil {
		_ = os.Remove(tmpPath)
		return fmt.Errorf("engine: rename vault: %w", err)
	}
	return nil
}

// Serialize formats all remotes as a standard rclone.conf INI document.
func (s *PQEncryptedStorage) Serialize() (string, error) {
	s.mu.RLock()
	defer s.mu.RUnlock()

	var buf bytes.Buffer
	names := make([]string, 0, len(s.sections))
	for name := range s.sections {
		names = append(names, name)
	}
	sort.Strings(names)

	for i, name := range names {
		if i > 0 {
			buf.WriteByte('\n')
		}
		buf.WriteByte('[')
		buf.WriteString(name)
		buf.WriteString("]\n")

		kv := s.sections[name]
		keys := make([]string, 0, len(kv))
		for k := range kv {
			keys = append(keys, k)
		}
		sort.Strings(keys)
		// Put "type" first for clean, conventional rclone.conf output.
		if typ, ok := kv["type"]; ok {
			buf.WriteString("type = ")
			buf.WriteString(typ)
			buf.WriteByte('\n')
		}
		for _, k := range keys {
			if k == "type" {
				continue
			}
			buf.WriteString(k)
			buf.WriteString(" = ")
			buf.WriteString(kv[k])
			buf.WriteByte('\n')
		}
	}
	return buf.String(), nil
}

// ImportINI parses a standard rclone.conf INI string into the storage.
// When merge is false, existing sections are replaced; when merge is true,
// imported sections are added or updated while preserving other remotes.
func (s *PQEncryptedStorage) ImportINI(iniText string, merge bool) (int, error) {
	trimmed := strings.TrimSpace(iniText)
	if trimmed == "" {
		if !merge {
			s.mu.Lock()
			s.sections = make(map[string]map[string]string)
			s.mu.Unlock()
		}
		return 0, nil
	}

	gc, err := goconfig.LoadFromReader(strings.NewReader(iniText))
	if err != nil {
		return 0, fmt.Errorf("engine: parse rclone.conf INI: %w", err)
	}

	parsed := make(map[string]map[string]string)
	for _, sec := range gc.GetSectionList() {
		if sec == goconfig.DEFAULT_SECTION {
			continue
		}
		kv, err := gc.GetSection(sec)
		if err != nil {
			return 0, fmt.Errorf("engine: read section %q: %w", sec, err)
		}
		if len(kv) == 0 {
			continue
		}
		cp := make(map[string]string, len(kv))
		for k, v := range kv {
			cp[k] = v
		}
		parsed[sec] = cp
	}

	s.mu.Lock()
	defer s.mu.Unlock()
	if !merge {
		s.sections = parsed
	} else {
		for sec, kv := range parsed {
			s.sections[sec] = kv
		}
	}
	return len(parsed), nil
}
