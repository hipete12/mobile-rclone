package engine

import (
	"bytes"
	"errors"
	"fmt"
	"maps"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"sync"
	"sync/atomic"

	"github.com/hipete12/mobile-rclone/go-core/pkg/pqvault"
	"github.com/rclone/rclone/fs/config"
)

const vaultConfigAAD = "mobile-rclone:rclone.conf:v1"

// PQEncryptedStorage implements rclone's config.Storage interface while keeping
// the configuration file encrypted at rest using ML-KEM-1024 + X25519 +
// XChaCha20-Poly1305. Plaintext rclone.conf is never written to disk.
type PQEncryptedStorage struct {
	mu        sync.RWMutex
	saving    sync.Mutex // one save at a time: rclone saves refreshed tokens from its own goroutines
	vaultPath string
	keyPair   *pqvault.KeyPair
	sections  sections

	// As it is on the disk, to tell changes made here from those of another program.
	saved          sections
	stamp          os.FileInfo
	changedOutside atomic.Bool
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

// resolveSectionLocked returns the canonical section key in s.sections,
// preferring an exact match and falling back to a case-insensitive match.
func (s *PQEncryptedStorage) resolveSectionLocked(section string) (string, map[string]string, bool) {
	if m, ok := s.sections[section]; ok {
		return section, m, true
	}
	cleaned := stripInvisible(strings.TrimSpace(section))
	if cleaned != section {
		if m, ok := s.sections[cleaned]; ok {
			return cleaned, m, true
		}
	}
	for name, m := range s.sections {
		if strings.EqualFold(name, cleaned) {
			return name, m, true
		}
	}
	return "", nil, false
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
	_, _, ok := s.resolveSectionLocked(section)
	return ok
}

// section returns a copy of all values of a remote.
func (s *PQEncryptedStorage) section(name string) (map[string]string, bool) {
	s.mu.RLock()
	defer s.mu.RUnlock()
	_, m, ok := s.resolveSectionLocked(name)
	return maps.Clone(m), ok
}

func (s *PQEncryptedStorage) DeleteSection(section string) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if canonical, _, ok := s.resolveSectionLocked(section); ok {
		delete(s.sections, canonical)
	}
}

func (s *PQEncryptedStorage) GetKeyList(section string) []string {
	s.mu.RLock()
	defer s.mu.RUnlock()
	_, m, ok := s.resolveSectionLocked(section)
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
	if changesWithUse(key) {
		// The other program may have a newer one, and some services accept only the newest.
		s.refresh()
	}
	s.mu.RLock()
	defer s.mu.RUnlock()
	_, m, ok := s.resolveSectionLocked(section)
	if !ok {
		return "", false
	}
	if v, found := m[key]; found {
		return v, true
	}
	for k, v := range m {
		if strings.EqualFold(k, key) {
			return v, true
		}
	}
	return "", false
}

func (s *PQEncryptedStorage) SetValue(section, key, value string) {
	s.mu.Lock()
	defer s.mu.Unlock()
	canonical, m, ok := s.resolveSectionLocked(section)
	if !ok {
		canonical = stripInvisible(strings.TrimSpace(section))
		m = make(map[string]string)
		s.sections[canonical] = m
	}
	m[key] = singleLine(value)
}

// singleLine makes a value fit on one line of the configuration, which has no way to write longer
// ones. A private key gets the "\n" that rclone reads as a line break. Everything else that is
// pasted on several lines is JSON, where a space means the same.
func singleLine(value string) string {
	if !strings.ContainsAny(value, "\r\n") {
		return value
	}
	value = strings.ReplaceAll(strings.TrimSpace(value), "\r\n", "\n")
	lineBreak := " "
	if strings.HasPrefix(value, "-----BEGIN") {
		lineBreak = `\n`
	}
	return strings.NewReplacer("\n", lineBreak, "\r", lineBreak).Replace(value)
}

// change edits the configuration and saves it. When it can't be saved, everything stays as it was.
func (s *PQEncryptedStorage) change(edit func() error) error {
	s.refresh()
	s.mu.RLock()
	before := cloneSections(s.sections)
	s.mu.RUnlock()

	err := edit()
	if err == nil {
		err = s.Save()
	}
	if err != nil {
		s.mu.Lock()
		s.sections = before
		s.mu.Unlock()
	}
	return err
}

func (s *PQEncryptedStorage) DeleteKey(section, key string) bool {
	s.mu.Lock()
	defer s.mu.Unlock()
	_, m, ok := s.resolveSectionLocked(section)
	if !ok {
		return false
	}
	if _, exists := m[key]; exists {
		delete(m, key)
		return true
	}
	for k := range m {
		if strings.EqualFold(k, key) {
			delete(m, k)
			return true
		}
	}
	return false
}

// Load reads and decrypts the post-quantum vault file from disk into memory.
// If the file does not exist yet, it initializes an empty configuration.
func (s *PQEncryptedStorage) Load() error {
	if s.vaultPath == "" {
		return nil
	}
	s.saving.Lock()
	defer s.saving.Unlock()
	found, stamp, err := s.readVault()
	if err != nil || found == nil {
		return err
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	s.sections, s.saved, s.stamp = found, cloneSections(found), stamp
	return nil
}

// Save encrypts the in-memory INI configuration with ML-KEM-1024 + X25519 + XChaCha20-Poly1305
// and writes it atomically to disk with 0600 permissions. Changes of another program are kept.
func (s *PQEncryptedStorage) Save() error {
	if s.vaultPath == "" {
		return nil
	}
	s.saving.Lock()
	defer s.saving.Unlock()
	if err := os.MkdirAll(filepath.Dir(s.vaultPath), 0o700); err != nil {
		return fmt.Errorf("engine: create vault dir: %w", err)
	}
	lock, err := lockFile(s.vaultPath + ".lock")
	if err != nil {
		return fmt.Errorf("engine: lock vault: %w", err)
	}
	defer func() { _ = lock.Close() }()
	if err := s.takeOver(); err != nil {
		return err
	}

	s.mu.RLock()
	written := cloneSections(s.sections)
	s.mu.RUnlock()
	plain := []byte(serializeINI(written))
	defer clear(plain)

	sealed, err := pqvault.SealHybrid(s.keyPair.Public(), plain, []byte(vaultConfigAAD))
	if err != nil {
		return fmt.Errorf("engine: seal config vault: %w", err)
	}
	tmpPath := s.vaultPath + ".tmp"
	if err := writeFileSynced(tmpPath, sealed); err != nil {
		_ = os.Remove(tmpPath)
		return fmt.Errorf("engine: write temp vault: %w", err)
	}
	if err := os.Rename(tmpPath, s.vaultPath); err != nil {
		_ = os.Remove(tmpPath)
		return fmt.Errorf("engine: rename vault: %w", err)
	}
	stamp, _ := os.Stat(s.vaultPath)
	s.mu.Lock()
	s.saved, s.stamp = written, stamp
	s.mu.Unlock()
	return nil
}

// writeFileSynced writes a private file that is complete on the disk when it returns. Without that,
// a power cut right after the rename could leave an empty configuration.
func writeFileSynced(path string, data []byte) error {
	f, err := os.OpenFile(path, os.O_CREATE|os.O_WRONLY|os.O_TRUNC, 0o600)
	if err != nil {
		return err
	}
	_, err = f.Write(data)
	if err == nil {
		err = f.Sync()
	}
	return errors.Join(err, f.Close())
}

// Serialize formats all remotes as a standard rclone.conf INI document.
func (s *PQEncryptedStorage) Serialize() (string, error) {
	s.refresh()
	s.mu.RLock()
	defer s.mu.RUnlock()
	return serializeINI(s.sections), nil
}

func serializeINI(all sections) string {
	var buf bytes.Buffer
	names := make([]string, 0, len(all))
	for name := range all {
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

		kv := all[name]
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
	return buf.String()
}

// ImportINI parses a standard rclone.conf INI string into the storage.
// When merge is false, existing sections are replaced; when merge is true,
// imported sections are added or updated while preserving other remotes.
//
// Unlike goconfig, this parser handles BOMs/zero-width characters anywhere,
// inline comments after [section] headers, CRLF/CR endings, quoted remote targets,
// and JSON values containing ':' or '=' without corrupting keys or dropping sections.
func (s *PQEncryptedStorage) ImportINI(iniText string, merge bool) (int, error) {
	parsed, err := parseINI(iniText)
	if err != nil {
		return 0, err
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	if !merge {
		s.sections = parsed
		return len(parsed), nil
	}
	for sec, kv := range parsed {
		// Replace existing section even if casing differed.
		if existingName, _, ok := s.resolveSectionLocked(sec); ok && existingName != sec {
			delete(s.sections, existingName)
		}
		s.sections[sec] = kv
	}
	return len(parsed), nil
}

func parseINI(iniText string) (sections, error) {
	normalized := strings.ReplaceAll(iniText, "\r\n", "\n")
	normalized = strings.ReplaceAll(normalized, "\r", "\n")

	parsed := make(sections)
	var currentSection string

	for lineNo, rawLine := range strings.Split(normalized, "\n") {
		line := strings.TrimSpace(stripInvisible(rawLine))
		if line == "" || strings.HasPrefix(line, "#") || strings.HasPrefix(line, ";") {
			continue
		}

		// Section header: [name] (optionally followed by an inline # or ; comment)
		if strings.HasPrefix(line, "[") {
			closeIdx := strings.IndexByte(line, ']')
			if closeIdx <= 1 {
				return nil, fmt.Errorf("engine: parse rclone.conf line %d: invalid section header %q", lineNo+1, line)
			}
			trailing := strings.TrimSpace(line[closeIdx+1:])
			if trailing != "" && !strings.HasPrefix(trailing, "#") && !strings.HasPrefix(trailing, ";") {
				return nil, fmt.Errorf("engine: parse rclone.conf line %d: unexpected trailing text in %q", lineNo+1, line)
			}
			secName := strings.TrimSpace(stripInvisible(line[1:closeIdx]))
			if secName == "" {
				return nil, fmt.Errorf("engine: parse rclone.conf line %d: empty section name", lineNo+1)
			}
			currentSection = secName
			if _, exists := parsed[currentSection]; !exists {
				parsed[currentSection] = make(map[string]string)
			}
			continue
		}

		if currentSection == "" {
			return nil, fmt.Errorf("engine: parse rclone.conf line %d: key-value outside section: %q", lineNo+1, line)
		}

		// Split strictly on the first '=' (falling back to ':' only if '=' is absent).
		sep := strings.IndexByte(line, '=')
		if sep <= 0 {
			sep = strings.IndexByte(line, ':')
		}
		if sep <= 0 {
			return nil, fmt.Errorf("engine: parse rclone.conf line %d: expected key = value, got %q", lineNo+1, line)
		}

		key := strings.TrimSpace(stripInvisible(line[:sep]))
		val := strings.TrimSpace(line[sep+1:])
		if key == "" {
			continue
		}

		// Normalize standard rclone option key casing (e.g. "Type" -> "type").
		lowerKey := strings.ToLower(key)
		switch lowerKey {
		case "type", "remote", "password", "password2",
			"filename_encryption", "directory_name_encryption", "filename_encoding",
			"endpoint", "url", "user", "pass", "token", "scope", "client_id", "client_secret":
			key = lowerKey
		}

		if key == "remote" {
			val = sanitizeRemoteTarget(val)
		}

		parsed[currentSection][key] = val
	}

	// Remove empty sections that contained no keys.
	for sec, kv := range parsed {
		if len(kv) == 0 {
			delete(parsed, sec)
		}
	}
	return parsed, nil
}

func stripInvisible(s string) string {
	return strings.Map(func(r rune) rune {
		switch r {
		case '\uFEFF', '\u200B', '\u200C', '\u200D', '\u2060':
			return -1
		default:
			return r
		}
	}, s)
}

func sanitizeRemoteTarget(val string) string {
	val = strings.TrimSpace(stripInvisible(val))
	// Strip matching surrounding quotes if the user quoted the remote path in rclone.conf.
	if len(val) >= 2 && ((val[0] == '"' && val[len(val)-1] == '"') || (val[0] == '\'' && val[len(val)-1] == '\'')) {
		val = strings.TrimSpace(val[1 : len(val)-1])
	}
	// Normalize accidental spaces immediately before ':' in "remote :path".
	if colon := strings.IndexByte(val, ':'); colon > 0 {
		left := strings.TrimSpace(val[:colon])
		right := val[colon+1:]
		val = left + ":" + right
	}
	return val
}
