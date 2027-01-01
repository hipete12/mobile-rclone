package engine

import (
	"context"
	"crypto/tls"
	"encoding/base64"
	"errors"
	"fmt"
	"io"
	"mime"
	"net/http"
	"os"
	"path"
	"path/filepath"
	"regexp"
	"slices"
	"sort"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/hipete12/mobile-rclone/go-core/pkg/pqvault"
	"github.com/rclone/rclone/fs"
	"github.com/rclone/rclone/fs/cache"
	"github.com/rclone/rclone/fs/config"
	"github.com/rclone/rclone/fs/fspath"
	"github.com/rclone/rclone/fs/operations"
	rcloneSync "github.com/rclone/rclone/fs/sync"
)

const DefaultLocalRemoteName = "local"

var validRemoteNameRe = regexp.MustCompile(`^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$`)

// validOptionRe matches the names of remote types and of their options.
var validOptionRe = regexp.MustCompile(`^[A-Za-z0-9][A-Za-z0-9._-]*$`)

// RemoteInfo summarizes a configured rclone remote for the UI.
type RemoteInfo struct {
	Name           string `json:"name"`
	Type           string `json:"type"`
	TargetRemote   string `json:"target_remote,omitempty"`
	Endpoint       string `json:"endpoint,omitempty"`
	IsDefaultLocal bool   `json:"is_default_local"`
	// IsLocalStorage is true when the files are on this device, also through an alias, crypt or union.
	IsLocalStorage    bool `json:"is_local_storage"`
	IsCrypt           bool `json:"is_crypt"`
	SupportsOAuth     bool `json:"supports_oauth"`
	HasCustomEndpoint bool `json:"has_custom_endpoint"`
}

// FileEntry represents a file or directory on any rclone remote.
type FileEntry struct {
	Name     string `json:"name"`
	Path     string `json:"path"`
	Size     int64  `json:"size"`
	MimeType string `json:"mime_type"`
	ModTime  int64  `json:"mod_time_millis"`
	IsDir    bool   `json:"is_dir"`
}

// CryptSetupOptions configures creating a new rclone crypt remote wrapping an existing remote.
type CryptSetupOptions struct {
	Name                    string `json:"name"`
	TargetRemote            string `json:"target_remote"`             // e.g. "my-s3:bucket/vault" or "local:Secret"
	Password                string `json:"password"`                  // plaintext; will be obscured automatically
	Salt                    string `json:"salt,omitempty"`            // optional plaintext password2; obscured automatically
	FilenameEncryption      string `json:"filename_encryption"`       // "standard" (default), "obfuscate", or "off"
	DirectoryNameEncryption bool   `json:"directory_name_encryption"` // default true
	FilenameEncoding        string `json:"filename_encoding,omitempty"`
}

// SecuritySummary reports the active post-quantum and classical cryptographic stack.
type SecuritySummary struct {
	VaultKEM          string `json:"vault_kem"`
	VaultAEAD         string `json:"vault_aead"`
	ExportKDF         string `json:"export_kdf"`
	TransportTLS      string `json:"transport_tls"`
	RemoteCryptCipher string `json:"remote_crypt_cipher"`
	PlaintextOnDisk   bool   `json:"plaintext_on_disk"`
}

// Engine coordinates embedded rclone operations, post-quantum encrypted config storage,
// HTTP range media streaming, seekable proxy handles, and background transfers.
type Engine struct {
	mu               sync.RWMutex
	storage          *PQEncryptedStorage
	keyPair          *pqvault.KeyPair
	defaultLocalRoot string

	streamSrv *StreamServer
	handles   *HandleRegistry
	transfers *TransferManager
	searches  folderSearches
}

// NewEngine initializes the embedded rclone engine with post-quantum encrypted config storage.
// If keyPairSeedJSON is empty, a new ML-KEM-1024 + X25519 keypair is generated.
// If defaultLocalRoot is non-empty, a default "local" alias remote pointing to it is ensured.
func NewEngine(vaultPath string, keyPairSeedJSON []byte, defaultLocalRoot string) (*Engine, []byte, error) {
	var kp *pqvault.KeyPair
	var err error
	var outSeed []byte

	if len(keyPairSeedJSON) == 0 {
		kp, err = pqvault.GenerateKeyPair()
		if err != nil {
			return nil, nil, err
		}
		outSeed, err = kp.MarshalJSONSeed()
		if err != nil {
			return nil, nil, err
		}
	} else {
		kp, err = pqvault.UnmarshalKeyPairSeed(keyPairSeedJSON)
		if err != nil {
			return nil, nil, err
		}
		outSeed = append([]byte(nil), keyPairSeedJSON...)
	}

	storage, err := NewPQEncryptedStorage(vaultPath, kp)
	if err != nil {
		return nil, nil, err
	}
	if err := storage.Load(); err != nil {
		return nil, nil, err
	}

	// Ensure rclone's configPath is always non-empty and points to a writable private path
	// (on Android, HOME/XDG_CONFIG_HOME are unset; SetData silently returns if configPath == "").
	cfgPath := vaultPath
	if cfgPath == "" {
		cfgPath = filepath.Join(os.TempDir(), "mobile-rclone-memory.pqvault")
	}
	_ = config.SetConfigPath(cfgPath)

	// Install PQEncryptedStorage as rclone's active config storage and mark it loaded immediately
	// so rclone never reloads stale state over subsequent in-memory imports/edits.
	config.SetData(storage)
	_ = config.LoadedData()
	cache.Clear()

	e := &Engine{
		storage:          storage,
		keyPair:          kp,
		defaultLocalRoot: defaultLocalRoot,
		handles:          NewHandleRegistry(),
	}
	e.transfers = NewTransferManager(e)

	if err := e.ensureDefaultLocalRemote(); err != nil {
		return nil, nil, err
	}

	return e, outSeed, nil
}

// Close shuts down the stream server, open proxy handles, and active transfers cleanly.
func (e *Engine) Close() error {
	e.mu.Lock()
	srv := e.streamSrv
	e.streamSrv = nil
	e.mu.Unlock()

	if e.handles != nil {
		e.handles.CloseAll()
	}
	if e.transfers != nil {
		e.transfers.CancelAll()
	}
	if srv != nil {
		return srv.Close()
	}
	return nil
}

// SecurityInfo describes the active cryptographic configuration.
func (e *Engine) SecurityInfo() SecuritySummary {
	// Verify Go 1.24+ ML-KEM TLS curve support is compiled in.
	tlsDesc := "TLS 1.3 (X25519MLKEM768 hybrid PQ default)"
	_ = tls.X25519MLKEM768
	return SecuritySummary{
		VaultKEM:          "ML-KEM-1024 (NIST FIPS 203) + X25519 + HKDF-SHA-512",
		VaultAEAD:         "XChaCha20-Poly1305 (256-bit key / 128-bit PQ security)",
		ExportKDF:         "Argon2id (64 MiB, 3 iterations, 4 lanes)",
		TransportTLS:      tlsDesc,
		RemoteCryptCipher: "rclone crypt XSalsa20-Poly1305 (256-bit) + EME-AES-256",
		PlaintextOnDisk:   false,
	}
}

func (e *Engine) ensureDefaultLocalRemote() error {
	if e.defaultLocalRoot == "" {
		return nil
	}
	if !e.storage.HasSection(DefaultLocalRemoteName) {
		e.storage.SetValue(DefaultLocalRemoteName, "type", "alias")
		e.storage.SetValue(DefaultLocalRemoteName, "remote", e.defaultLocalRoot)
		if err := e.storage.Save(); err != nil {
			return err
		}
		cache.Clear()
	}
	return nil
}

// isLocalStorage reports whether a remote keeps its files on this device, directly or through
// remotes that wrap others (alias, crypt, union, ...). One local part is enough.
func (e *Engine) isLocalStorage(name string, seen []string) bool {
	if name == DefaultLocalRemoteName || name == ":local" {
		return true
	}
	if slices.Contains(seen, name) {
		return false
	}
	seen = append(seen, name)
	typ, _ := e.storage.GetValue(name, "type")
	if typ == "local" {
		return true
	}
	target, _ := e.storage.GetValue(name, "remote")
	upstreams, _ := e.storage.GetValue(name, "upstreams")
	var targets fs.SpaceSepList
	if err := targets.Set(upstreams); err != nil {
		targets = strings.Fields(upstreams)
	}
	if target != "" {
		targets = append(targets, target)
	}
	for _, t := range targets {
		if _, value, ok := strings.Cut(t, "="); ok && typ == "combine" { // combine: "dir=remote:path"
			t = value
		}
		parsed, err := fspath.Parse(t)
		if err != nil {
			continue
		}
		// No remote name means a plain path on this device.
		if parsed.Name == "" || e.isLocalStorage(parsed.Name, seen) {
			return true
		}
	}
	return false
}

// ListRemotes returns all configured remotes, with the default local remote listed first.
func (e *Engine) ListRemotes() []RemoteInfo {
	e.storage.refresh()
	sections := e.storage.GetSectionList()
	out := make([]RemoteInfo, 0, len(sections))
	for _, name := range sections {
		typ, _ := e.storage.GetValue(name, "type")
		target, _ := e.storage.GetValue(name, "remote")
		endpoint, _ := e.storage.GetValue(name, "endpoint")
		if endpoint == "" {
			endpoint, _ = e.storage.GetValue(name, "url")
		}
		if endpoint == "" {
			if host, ok := e.storage.GetValue(name, "host"); ok && host != "" {
				if port, okP := e.storage.GetValue(name, "port"); okP && port != "" {
					endpoint = host + ":" + port
				} else {
					endpoint = host
				}
			}
		}
		info := RemoteInfo{
			Name:              name,
			Type:              typ,
			TargetRemote:      target,
			Endpoint:          endpoint,
			IsDefaultLocal:    name == DefaultLocalRemoteName,
			IsLocalStorage:    e.isLocalStorage(name, nil),
			IsCrypt:           typ == "crypt",
			SupportsOAuth:     typ == "drive" || typ == "onedrive" || typ == "dropbox" || typ == "box",
			HasCustomEndpoint: endpoint != "",
		}
		out = append(out, info)
	}
	sort.Slice(out, func(i, j int) bool {
		if out[i].IsDefaultLocal != out[j].IsDefaultLocal {
			return out[i].IsDefaultLocal
		}
		return strings.ToLower(out[i].Name) < strings.ToLower(out[j].Name)
	})
	return out
}

// GetRemoteConfig returns a remote's key-value pairs. When redactSecrets is true,
// password/token/secret fields are replaced with "***".
func (e *Engine) GetRemoteConfig(name string, redactSecrets bool) (map[string]string, error) {
	e.storage.refresh()
	if !e.storage.HasSection(name) {
		return nil, fmt.Errorf("engine: remote %q not found", name)
	}
	keys := e.storage.GetKeyList(name)
	res := make(map[string]string, len(keys))
	for _, k := range keys {
		v, _ := e.storage.GetValue(name, k)
		if redactSecrets && isSecretKey(k) && v != "" {
			res[k] = "***"
		} else {
			res[k] = v
		}
	}
	return res, nil
}

// CreateOrUpdateRemote creates or updates a remote section in the PQ-encrypted config store.
// Any key listed in obscureKeys (or standard rclone obscured keys when not already obscured)
// is automatically obscured using rclone's obscure algorithm.
func (e *Engine) CreateOrUpdateRemote(name, remoteType string, params map[string]string, obscureKeys []string) error {
	name = strings.TrimSpace(name)
	remoteType = strings.TrimSpace(remoteType)
	if !validRemoteNameRe.MatchString(name) {
		return fmt.Errorf("engine: invalid remote name %q (use letters, digits, '.', '_', '-')", name)
	}
	if remoteType == "" {
		return errors.New("engine: remote type is required")
	}
	if !validOptionRe.MatchString(remoteType) {
		return fmt.Errorf("engine: invalid remote type %q", remoteType)
	}

	obscureSet := make(map[string]bool, len(obscureKeys))
	for _, k := range obscureKeys {
		obscureSet[k] = true
	}
	for k := range registryPasswordKeys(remoteType) {
		obscureSet[k] = true
	}

	section := map[string]string{"type": remoteType}
	for k, v := range params {
		k = strings.TrimSpace(k)
		if k == "" || k == "type" || v == "" {
			continue
		}
		if !validOptionRe.MatchString(k) {
			return fmt.Errorf("engine: invalid option name %q", k)
		}
		if v == "***" {
			// The caller edits the remote without knowing this secret. It stays as it is.
			if prev, ok := e.storage.GetValue(name, k); ok {
				section[k] = prev
			}
			continue
		}
		if obscureSet[k] {
			obs, err := obscureSecret(v)
			if err != nil {
				return fmt.Errorf("engine: obscure %q: %w", k, err)
			}
			v = obs
		}
		section[k] = v
	}

	err := e.storage.change(func() error {
		e.storage.DeleteSection(name)
		for k, v := range section {
			e.storage.SetValue(name, k, v)
		}
		return nil
	})
	if err != nil {
		return err
	}
	cache.Clear()
	return nil
}

// SetupCryptRemote creates a rclone crypt remote wrapping an existing remote (or remote:subpath).
// Passwords are automatically obscured and the resulting crypt filesystem is verified.
func (e *Engine) SetupCryptRemote(ctx context.Context, opts CryptSetupOptions) error {
	opts.Name = strings.TrimSpace(opts.Name)
	opts.TargetRemote = strings.TrimSpace(opts.TargetRemote)
	if !validRemoteNameRe.MatchString(opts.Name) {
		return fmt.Errorf("engine: invalid crypt remote name %q", opts.Name)
	}
	if opts.TargetRemote == "" {
		return errors.New("engine: target_remote is required")
	}
	if !strings.Contains(opts.TargetRemote, ":") {
		opts.TargetRemote += ":"
	}
	// Verify referenced base remote exists if it is a named remote.
	baseRemote := strings.SplitN(opts.TargetRemote, ":", 2)[0]
	if baseRemote != "" && !e.storage.HasSection(baseRemote) {
		return fmt.Errorf("engine: target base remote %q does not exist", baseRemote)
	}
	if opts.Password == "" {
		return errors.New("engine: crypt password is required")
	}

	fnEnc := strings.TrimSpace(opts.FilenameEncryption)
	if fnEnc == "" {
		fnEnc = "standard"
	}
	switch fnEnc {
	case "standard", "obfuscate", "off":
	default:
		return fmt.Errorf("engine: invalid filename_encryption %q", fnEnc)
	}

	params := map[string]string{
		"remote":                    opts.TargetRemote,
		"filename_encryption":       fnEnc,
		"directory_name_encryption": fmt.Sprintf("%t", opts.DirectoryNameEncryption),
		"password":                  opts.Password,
	}
	obscureKeys := []string{"password"}
	if opts.Salt != "" {
		params["password2"] = opts.Salt
		obscureKeys = append(obscureKeys, "password2")
	}
	if opts.FilenameEncoding != "" {
		params["filename_encoding"] = opts.FilenameEncoding
	}

	err := e.storage.change(func() error {
		if err := e.CreateOrUpdateRemote(opts.Name, "crypt", params, obscureKeys); err != nil {
			return err
		}
		// Verify the crypt remote can be instantiated immediately.
		if _, err := e.getFs(ctx, opts.Name); err != nil {
			return fmt.Errorf("engine: failed to verify crypt remote: %w", err)
		}
		return nil
	})
	if err != nil {
		// The configuration is back to what it was before. So has the file to be.
		_ = e.storage.Save()
		cache.Clear()
	}
	return err
}

// DeleteRemote removes a remote configuration.
func (e *Engine) DeleteRemote(name string) error {
	if !e.storage.HasSection(name) {
		return fmt.Errorf("engine: remote %q not found", name)
	}
	err := e.storage.change(func() error {
		e.storage.DeleteSection(name)
		return nil
	})
	if err != nil {
		return err
	}
	cache.Clear()
	return nil
}

// ImportRcloneConf imports a standard INI rclone.conf text (merging or replacing) and persists to the PQ vault.
func (e *Engine) ImportRcloneConf(confText string, merge bool) (int, error) {
	count := 0
	err := e.storage.change(func() (err error) {
		// A backup of another device has the place of the files there.
		own, _ := e.storage.section(DefaultLocalRemoteName)
		if count, err = e.storage.ImportINI(confText, merge); err != nil {
			return err
		}
		if e.defaultLocalRoot != "" {
			e.storage.DeleteSection(DefaultLocalRemoteName)
			for key, value := range own {
				e.storage.SetValue(DefaultLocalRemoteName, key, value)
			}
		}
		return e.ensureDefaultLocalRemote()
	})
	if err != nil {
		return 0, err
	}
	cache.Clear()
	return count, nil
}

// ExportRcloneConf exports the current configuration as standard rclone.conf INI text.
func (e *Engine) ExportRcloneConf() (string, error) {
	return e.storage.Serialize()
}

// ExportPQVault exports the current configuration as a base64-encoded Argon2id + XChaCha20-Poly1305 vault.
func (e *Engine) ExportPQVault(passphrase string, params *pqvault.Argon2Params) (string, error) {
	iniText, err := e.storage.Serialize()
	if err != nil {
		return "", err
	}
	plain := []byte(iniText)
	defer clear(plain)
	sealed, err := pqvault.SealPassphrase(passphrase, plain, []byte(vaultConfigAAD), params)
	if err != nil {
		return "", err
	}
	return base64.StdEncoding.EncodeToString(sealed), nil
}

// ImportPQVault decrypts a base64-encoded portable PQ vault and imports its remotes.
func (e *Engine) ImportPQVault(passphrase, vaultB64 string, merge bool) (int, error) {
	raw, err := base64.StdEncoding.DecodeString(strings.TrimSpace(vaultB64))
	if err != nil {
		return 0, fmt.Errorf("engine: decode PQ vault base64: %w", err)
	}
	plain, err := pqvault.OpenPassphrase(passphrase, raw, []byte(vaultConfigAAD))
	if err != nil {
		return 0, err
	}
	defer clear(plain)
	return e.ImportRcloneConf(string(plain), merge)
}

// TopIsBuckets reports whether the folders at the top of a remote are buckets, where no file can be.
func (e *Engine) TopIsBuckets(ctx context.Context, remote string) (bool, error) {
	f, err := e.getFs(ctx, remote)
	if err != nil {
		return false, err
	}
	base := fs.UnWrapFs(f)
	return base.Features().BucketBased && strings.Trim(base.Root(), "/") == "", nil
}

// TestRemoteConnection checks if a configured remote can be opened and listed.
func (e *Engine) TestRemoteConnection(ctx context.Context, remote string) error {
	f, err := e.getFs(ctx, remote)
	if err != nil {
		return err
	}
	_, err = f.List(ctx, "")
	return err
}

// fileModTime returns the date of a file, or 0 when it is unknown. Many backends answer time.Now()
// when they can't read a date, which would make a file look changed each time. Only such times carry
// a monotonic clock reading, which Round(0) strips.
func fileModTime(ctx context.Context, o fs.Object) int64 {
	t := o.ModTime(ctx)
	if t != t.Round(0) {
		return 0
	}
	return max(t.UnixMilli(), 0)
}

// metadataRequests is how many files of a folder are looked up at once.
const metadataRequests = 32

// describeEntry answers a file without a name for anything that is neither a file nor a folder.
func describeEntry(ctx context.Context, entry fs.DirEntry) FileEntry {
	remotePath := strings.Trim(strings.ReplaceAll(entry.Remote(), "\\", "/"), "/")
	file := FileEntry{Name: remotePath[strings.LastIndexByte(remotePath, '/')+1:], Path: remotePath, Size: entry.Size()}
	switch x := entry.(type) {
	case fs.Directory:
		file.MimeType = "inode/directory"
		file.ModTime = x.ModTime(ctx).UnixMilli()
		file.IsDir = true
	case fs.Object:
		file.MimeType = detectMimeType(ctx, x, file.Name)
		file.ModTime = fileModTime(ctx, x)
	default:
		return FileEntry{}
	}
	return file
}

// List returns files and directories directly inside `remote:relPath`.
func (e *Engine) List(ctx context.Context, remote, relPath string) ([]FileEntry, error) {
	f, err := e.getFs(ctx, remote)
	if err != nil {
		return nil, err
	}
	dir := cleanRelPath(relPath)
	entries, err := f.List(ctx, dir)
	if err != nil {
		return nil, fmt.Errorf("engine: list %s:%s: %w", remote, dir, err)
	}

	out := make([]FileEntry, len(entries))
	// S3 and others need one request per file for its date. One after the other they take minutes.
	var next atomic.Int64
	var group sync.WaitGroup
	for range min(len(entries), metadataRequests) {
		group.Add(1)
		go func() {
			defer group.Done()
			for {
				i := int(next.Add(1)) - 1
				if i >= len(entries) {
					return
				}
				out[i] = describeEntry(ctx, entries[i])
			}
		}()
	}
	group.Wait()
	if err := ctx.Err(); err != nil {
		return nil, err
	}
	// Such names would lead a program that puts files into folders by their name somewhere else.
	out = slices.DeleteFunc(out, func(f FileEntry) bool {
		return f.Name == "" || f.Name == "." || f.Name == ".."
	})

	sort.Slice(out, func(i, j int) bool {
		if out[i].IsDir != out[j].IsDir {
			return out[i].IsDir
		}
		return strings.ToLower(out[i].Name) < strings.ToLower(out[j].Name)
	})
	return out, nil
}

// Stat retrieves metadata for a single file or directory on a remote.
func (e *Engine) Stat(ctx context.Context, remote, relPath string) (*FileEntry, error) {
	f, err := e.getFs(ctx, remote)
	if err != nil {
		return nil, err
	}
	clean := cleanRelPath(relPath)
	if clean == "" {
		return &FileEntry{
			Name:     remote,
			Path:     "",
			Size:     0,
			MimeType: "inode/directory",
			ModTime:  time.Now().UnixMilli(),
			IsDir:    true,
		}, nil
	}

	obj, err := f.NewObject(ctx, clean)
	if err == nil {
		name := path.Base(clean)
		return &FileEntry{
			Name:     name,
			Path:     clean,
			Size:     obj.Size(),
			MimeType: detectMimeType(ctx, obj, name),
			ModTime:  fileModTime(ctx, obj),
			IsDir:    false,
		}, nil
	}

	// Fallback: inspect parent directory to see if it's a directory entry.
	parent := path.Dir(clean)
	if parent == "." {
		parent = ""
	}
	entries, listErr := f.List(ctx, parent)
	if listErr == nil {
		for _, entry := range entries {
			if cleanRelPath(entry.Remote()) == clean {
				_, isDir := entry.(fs.Directory)
				name := path.Base(clean)
				modTime := entry.ModTime(ctx).UnixMilli()
				if obj, ok := entry.(fs.Object); ok {
					modTime = fileModTime(ctx, obj)
				}
				mimeType := "application/octet-stream"
				if isDir {
					mimeType = "inode/directory"
				}
				return &FileEntry{
					Name:     name,
					Path:     clean,
					Size:     entry.Size(),
					MimeType: mimeType,
					ModTime:  modTime,
					IsDir:    isDir,
				}, nil
			}
		}
	}
	return nil, fmt.Errorf("engine: stat %s:%s: %w", remote, clean, err)
}

// ReadFileText reads a text file (up to maxBytes; defaults to 4 MiB if <= 0) as UTF-8.
func (e *Engine) ReadFileText(ctx context.Context, remote, relPath string, maxBytes int64) (string, error) {
	if maxBytes <= 0 {
		maxBytes = 4 * 1024 * 1024
	}
	obj, err := e.getObject(ctx, remote, relPath)
	if err != nil {
		return "", err
	}
	if obj.Size() > maxBytes {
		return "", fmt.Errorf("engine: file size %d exceeds editor limit %d bytes", obj.Size(), maxBytes)
	}
	rc, err := obj.Open(ctx)
	if err != nil {
		return "", fmt.Errorf("engine: open %s:%s: %w", remote, relPath, err)
	}
	defer func() { _ = rc.Close() }()

	data, err := io.ReadAll(io.LimitReader(rc, maxBytes+1))
	if err != nil {
		return "", fmt.Errorf("engine: read %s:%s: %w", remote, relPath, err)
	}
	if int64(len(data)) > maxBytes {
		return "", fmt.Errorf("engine: file exceeds editor limit %d bytes", maxBytes)
	}
	return string(data), nil
}

// WriteFileText creates or overwrites a text file on any remote.
func (e *Engine) WriteFileText(ctx context.Context, remote, relPath, content string) error {
	f, err := e.getFs(ctx, remote)
	if err != nil {
		return err
	}
	clean := cleanRelPath(relPath)
	if clean == "" {
		return errors.New("engine: file path is required")
	}
	data := []byte(content)
	_, err = operations.RcatSize(ctx, f, clean, io.NopCloser(strings.NewReader(content)), int64(len(data)), time.Now(), nil)
	if err != nil {
		return fmt.Errorf("engine: write %s:%s: %w", remote, clean, err)
	}
	return nil
}

// WriteFileBytes creates or overwrites a binary file on any remote.
func (e *Engine) WriteFileBytes(ctx context.Context, remote, relPath string, data []byte) error {
	f, err := e.getFs(ctx, remote)
	if err != nil {
		return err
	}
	clean := cleanRelPath(relPath)
	if clean == "" {
		return errors.New("engine: file path is required")
	}
	_, err = operations.RcatSize(ctx, f, clean, io.NopCloser(strings.NewReader(string(data))), int64(len(data)), time.Now(), nil)
	if err != nil {
		return fmt.Errorf("engine: write bytes %s:%s: %w", remote, clean, err)
	}
	return nil
}

// Mkdir creates a directory (including parent directories if supported by the backend).
func (e *Engine) Mkdir(ctx context.Context, remote, relPath string) error {
	f, err := e.getFs(ctx, remote)
	if err != nil {
		return err
	}
	clean := cleanRelPath(relPath)
	if clean == "" {
		return errors.New("engine: directory path is required")
	}
	if err := operations.Mkdir(ctx, f, clean); err != nil {
		return fmt.Errorf("engine: mkdir %s:%s: %w", remote, clean, err)
	}
	return nil
}

// Delete removes a file or recursively purges a directory.
func (e *Engine) Delete(ctx context.Context, remote, relPath string, isDir bool) error {
	f, err := e.getFs(ctx, remote)
	if err != nil {
		return err
	}
	clean := cleanRelPath(relPath)
	if clean == "" {
		return errors.New("engine: refusing to delete remote root")
	}
	if isDir {
		if err := operations.Purge(ctx, f, clean); err != nil {
			return fmt.Errorf("engine: purge %s:%s: %w", remote, clean, err)
		}
		return nil
	}
	obj, err := f.NewObject(ctx, clean)
	if err != nil {
		return fmt.Errorf("engine: find object %s:%s: %w", remote, clean, err)
	}
	if err := operations.DeleteFile(ctx, obj); err != nil {
		return fmt.Errorf("engine: delete %s:%s: %w", remote, clean, err)
	}
	return nil
}

// Rename moves a file or directory to a new path within the same remote.
func (e *Engine) Rename(ctx context.Context, remote, oldPath, newPath string, isDir bool) error {
	from, to := cleanRelPath(oldPath), cleanRelPath(newPath)
	// Another file with the new name would be replaced without a word. Where upper and lower case
	// are the same, a file is found under both names when only the case changes.
	if to != "" && !strings.EqualFold(from, to) {
		taken, err := e.exists(ctx, remote, to)
		if err != nil {
			return err
		}
		if taken {
			return fmt.Errorf("engine: %q already exists", path.Base(to))
		}
	}
	return e.Move(ctx, remote, oldPath, remote, newPath, isDir)
}

// exists tells whether there is a file or folder with this path.
func (e *Engine) exists(ctx context.Context, remote, relPath string) (bool, error) {
	f, err := e.getFs(ctx, remote)
	if err != nil {
		return false, err
	}
	if _, err := f.NewObject(ctx, relPath); err == nil || errors.Is(err, fs.ErrorIsDir) {
		return true, nil
	}
	parent := path.Dir(relPath)
	if parent == "." {
		parent = ""
	}
	entries, err := f.List(ctx, parent)
	if errors.Is(err, fs.ErrorDirNotFound) {
		return false, nil
	}
	if err != nil {
		return false, fmt.Errorf("engine: list %s:%s: %w", remote, parent, err)
	}
	for _, entry := range entries {
		if entry.Remote() == relPath {
			return true, nil
		}
	}
	return false, nil
}

// Copy copies a file or directory between any two remotes (including same-remote or cross-remote).
func (e *Engine) Copy(ctx context.Context, srcRemote, srcPath, dstRemote, dstPath string, isDir bool) error {
	srcClean := cleanRelPath(srcPath)
	dstClean := cleanRelPath(dstPath)
	if srcClean == "" || dstClean == "" {
		return errors.New("engine: source and destination paths are required")
	}
	if !isDir {
		fsrc, err := e.getFs(ctx, srcRemote)
		if err != nil {
			return err
		}
		fdst, err := e.getFs(ctx, dstRemote)
		if err != nil {
			return err
		}
		if err := operations.CopyFile(ctx, fdst, fsrc, dstClean, srcClean); err != nil {
			return fmt.Errorf("engine: copy file %s:%s -> %s:%s: %w", srcRemote, srcClean, dstRemote, dstClean, err)
		}
		return nil
	}

	fsrcDir, err := fs.NewFs(ctx, formatFsSpec(srcRemote, srcClean))
	if err != nil {
		return fmt.Errorf("engine: open src dir %s:%s: %w", srcRemote, srcClean, err)
	}
	fdstDir, err := fs.NewFs(ctx, formatFsSpec(dstRemote, dstClean))
	if err != nil {
		return fmt.Errorf("engine: open dst dir %s:%s: %w", dstRemote, dstClean, err)
	}
	if err := rcloneSync.CopyDir(ctx, fdstDir, fsrcDir, true); err != nil {
		return fmt.Errorf("engine: copy dir %s:%s -> %s:%s: %w", srcRemote, srcClean, dstRemote, dstClean, err)
	}
	return nil
}

// Move moves a file or directory between any two remotes (or within the same remote).
func (e *Engine) Move(ctx context.Context, srcRemote, srcPath, dstRemote, dstPath string, isDir bool) error {
	srcClean := cleanRelPath(srcPath)
	dstClean := cleanRelPath(dstPath)
	if srcClean == "" || dstClean == "" {
		return errors.New("engine: source and destination paths are required")
	}
	if !isDir {
		fsrc, err := e.getFs(ctx, srcRemote)
		if err != nil {
			return err
		}
		fdst, err := e.getFs(ctx, dstRemote)
		if err != nil {
			return err
		}
		if err := operations.MoveFile(ctx, fdst, fsrc, dstClean, srcClean); err != nil {
			return fmt.Errorf("engine: move file %s:%s -> %s:%s: %w", srcRemote, srcClean, dstRemote, dstClean, err)
		}
		return nil
	}

	fsrcDir, err := fs.NewFs(ctx, formatFsSpec(srcRemote, srcClean))
	if err != nil {
		return fmt.Errorf("engine: open src dir %s:%s: %w", srcRemote, srcClean, err)
	}
	fdstDir, err := fs.NewFs(ctx, formatFsSpec(dstRemote, dstClean))
	if err != nil {
		return fmt.Errorf("engine: open dst dir %s:%s: %w", dstRemote, dstClean, err)
	}
	if err := rcloneSync.MoveDir(ctx, fdstDir, fsrcDir, true, true); err != nil {
		return fmt.Errorf("engine: move dir %s:%s -> %s:%s: %w", srcRemote, srcClean, dstRemote, dstClean, err)
	}
	return nil
}

// DownloadToLocalFile streams a remote file directly to a local file path (untracked internal helper).
func (e *Engine) DownloadToLocalFile(ctx context.Context, remote, relPath, destLocalPath string) (int64, error) {
	return e.DownloadToLocalFileTracked(ctx, remote, relPath, destLocalPath, false)
}

// DownloadToLocalFileTracked streams a remote file to a local path and optionally registers a live
// "download" job in TransferManager reporting real-time bytes, speed, and cancellation.
func (e *Engine) DownloadToLocalFileTracked(ctx context.Context, remote, relPath, destLocalPath string, trackTransfer bool) (int64, error) {
	return e.DownloadToLocalFileTrackedWithOptions(ctx, remote, relPath, destLocalPath, trackTransfer, "", false)
}

// DownloadToLocalFileTrackedWithOptions streams a remote file to a local path with optional
// caller-supplied transferID and hiddenFromList visibility flag.
func (e *Engine) DownloadToLocalFileTrackedWithOptions(
	ctx context.Context,
	remote, relPath, destLocalPath string,
	trackTransfer bool,
	transferID string,
	hiddenFromList bool,
) (int64, error) {
	obj, err := e.getObject(ctx, remote, relPath)
	if err != nil {
		return 0, err
	}
	if err := os.MkdirAll(filepath.Dir(destLocalPath), 0o700); err != nil {
		return 0, fmt.Errorf("engine: create dest dir: %w", err)
	}

	var mj *managedJob
	workCtx := ctx
	totalBytes := obj.Size()
	if trackTransfer {
		workCtx, mj = e.transfers.registerTrackedJobWithOptions(
			ctx,
			"download",
			remote,
			relPath,
			"local",
			filepath.Base(destLocalPath),
			totalBytes,
			false,
			transferID,
			hiddenFromList,
		)
	}

	finishJob := func(opErr error) {
		if mj != nil {
			e.transfers.finishTrackedJob(mj, opErr, workCtx.Err())
			mj.cancel()
		}
	}

	if mj != nil {
		slots, err := e.transfers.waitForSlots(workCtx, mj, &e.transfers.downloads, 1)
		if err != nil {
			finishJob(err)
			return 0, err
		}
		defer e.transfers.downloads.release(slots)
	}

	rc, err := obj.Open(workCtx)
	if err != nil {
		outErr := fmt.Errorf("engine: open %s:%s: %w", remote, relPath, err)
		finishJob(outErr)
		return 0, outErr
	}
	defer func() { _ = rc.Close() }()

	tmpPath := destLocalPath + ".part"
	outFile, err := os.OpenFile(tmpPath, os.O_CREATE|os.O_WRONLY|os.O_TRUNC, 0o600)
	if err != nil {
		outErr := fmt.Errorf("engine: create local file: %w", err)
		finishJob(outErr)
		return 0, outErr
	}

	var reader io.Reader = rc
	if mj != nil {
		reader = newProgressReader(rc, e.transfers, mj, totalBytes)
	}
	n, copyErr := io.Copy(outFile, reader)
	closeErr := outFile.Close()
	if copyErr != nil {
		_ = os.Remove(tmpPath)
		outErr := fmt.Errorf("engine: download %s:%s: %w", remote, relPath, copyErr)
		finishJob(outErr)
		return n, outErr
	}
	if closeErr != nil {
		_ = os.Remove(tmpPath)
		finishJob(closeErr)
		return n, closeErr
	}
	if err := os.Rename(tmpPath, destLocalPath); err != nil {
		_ = os.Remove(tmpPath)
		finishJob(err)
		return n, err
	}
	if mj != nil {
		e.transfers.updateJobProgress(mj, n, totalBytes, 0)
	}
	finishJob(nil)
	return n, nil
}

// UploadFromLocalFile uploads a local file path to a remote path (untracked internal helper).
func (e *Engine) UploadFromLocalFile(ctx context.Context, localPath, remote, relPath string) error {
	return e.UploadFromLocalFileTracked(ctx, localPath, remote, relPath, false)
}

// UploadFromLocalFileTracked uploads a local file to a remote path and optionally registers a live
// "upload" job in TransferManager reporting real-time bytes, speed, and cancellation.
func (e *Engine) UploadFromLocalFileTracked(ctx context.Context, localPath, remote, relPath string, trackTransfer bool) error {
	return e.UploadFromLocalFileTrackedWithOptions(ctx, localPath, remote, relPath, trackTransfer, "", false)
}

// UploadFromLocalFileTrackedWithOptions uploads a local file with optional caller-supplied transferID
// and optional hidden-from-list flag (for batch upload items polled by GetTransfer without flooding ListTransfers).
func (e *Engine) UploadFromLocalFileTrackedWithOptions(
	ctx context.Context,
	localPath, remote, relPath string,
	trackTransfer bool,
	transferID string,
	hiddenFromList bool,
) error {
	f, err := e.getFs(ctx, remote)
	if err != nil {
		return err
	}
	clean := cleanRelPath(relPath)
	if clean == "" {
		return errors.New("engine: destination path is required")
	}
	in, err := os.Open(localPath)
	if err != nil {
		return fmt.Errorf("engine: open local file: %w", err)
	}
	defer func() { _ = in.Close() }()

	st, err := in.Stat()
	if err != nil {
		return err
	}

	var mj *managedJob
	workCtx := ctx
	totalBytes := st.Size()
	if trackTransfer {
		workCtx, mj = e.transfers.registerTrackedJobWithOptions(
			ctx,
			"upload",
			"local",
			filepath.Base(clean),
			remote,
			clean,
			totalBytes,
			false,
			transferID,
			hiddenFromList,
		)
	}

	var reader io.ReadCloser = in
	if mj != nil {
		slots, err := e.transfers.waitForSlots(workCtx, mj, &e.transfers.uploads, 1)
		if err != nil {
			e.transfers.finishTrackedJob(mj, err, workCtx.Err())
			mj.cancel()
			return err
		}
		defer e.transfers.uploads.release(slots)
		reader = newProgressReader(in, e.transfers, mj, totalBytes)
	}
	_, err = operations.RcatSize(workCtx, f, clean, reader, totalBytes, st.ModTime(), nil)
	if err != nil {
		outErr := fmt.Errorf("engine: upload %s -> %s:%s: %w", localPath, remote, clean, err)
		if mj != nil {
			e.transfers.finishTrackedJob(mj, outErr, workCtx.Err())
			mj.cancel()
		}
		return outErr
	}
	if mj != nil {
		e.transfers.updateJobProgress(mj, totalBytes, totalBytes, 0)
		e.transfers.finishTrackedJob(mj, nil, nil)
		mj.cancel()
	}
	return nil
}

func (e *Engine) getFs(ctx context.Context, remote string) (fs.Fs, error) {
	remote = strings.TrimSuffix(strings.TrimSpace(remote), ":")
	if remote == "" {
		return nil, errors.New("engine: remote name is required")
	}
	e.storage.refresh()
	if e.storage.changedOutside.Swap(false) {
		cache.Clear()
	}
	if !e.storage.HasSection(remote) {
		return nil, fmt.Errorf("engine: remote %q is not configured (available: %v)", remote, e.storage.GetSectionList())
	}
	// Guarantee rclone's global config storage points to this engine's PQEncryptedStorage.
	if config.Data() != e.storage {
		config.SetData(e.storage)
		_ = config.LoadedData()
	}
	f, err := cache.Get(ctx, remote+":")
	if err != nil {
		if errors.Is(err, fs.ErrorNotFoundInConfigFile) {
			return nil, fmt.Errorf("engine: open remote %q: %w (configured remotes: %v)", remote, err, e.storage.GetSectionList())
		}
		return nil, fmt.Errorf("engine: open remote %q: %w", remote, err)
	}
	return f, nil
}

func (e *Engine) getObject(ctx context.Context, remote, relPath string) (fs.Object, error) {
	f, err := e.getFs(ctx, remote)
	if err != nil {
		return nil, err
	}
	clean := cleanRelPath(relPath)
	if clean == "" {
		return nil, errors.New("engine: file path is required")
	}
	obj, err := f.NewObject(ctx, clean)
	if err != nil {
		return nil, fmt.Errorf("engine: open object %s:%s: %w", remote, clean, err)
	}
	return obj, nil
}

// cleanRelPath returns a path inside a remote without slashes around it. ".." never leads out of
// the remote. Spaces at the start or end of a name belong to it.
func cleanRelPath(p string) string {
	p = strings.Trim(strings.ReplaceAll(p, "\\", "/"), "/")
	if slices.Contains(strings.Split(p, "/"), "..") {
		p = strings.Trim(path.Clean("/"+p), "/")
	}
	if p == "." {
		return ""
	}
	return p
}

func formatFsSpec(remote, relPath string) string {
	remote = strings.TrimSuffix(strings.TrimSpace(remote), ":")
	clean := cleanRelPath(relPath)
	if clean == "" {
		return remote + ":"
	}
	return remote + ":" + clean
}

func isSecretKey(k string) bool {
	lk := strings.ToLower(k)
	return strings.Contains(lk, "pass") ||
		strings.Contains(lk, "secret") ||
		strings.Contains(lk, "token") ||
		strings.Contains(lk, "key") && lk != "access_key_id"
}

func detectMimeType(ctx context.Context, obj fs.Object, fileName string) string {
	ext := strings.ToLower(path.Ext(fileName))
	if ext != "" {
		if m := knownExtensionMime(ext); m != "" {
			return m
		}
		if m := mime.TypeByExtension(ext); m != "" {
			if idx := strings.IndexByte(m, ';'); idx > 0 {
				return strings.TrimSpace(m[:idx])
			}
			return m
		}
	}
	if obj != nil {
		if m := fs.MimeType(ctx, obj); m != "" && m != "application/octet-stream" {
			return m
		}
	}
	return "application/octet-stream"
}

func knownExtensionMime(ext string) string {
	switch ext {
	case ".mp4", ".m4v":
		return "video/mp4"
	case ".mkv":
		return "video/x-matroska"
	case ".webm":
		return "video/webm"
	case ".mov":
		return "video/quicktime"
	case ".avi":
		return "video/x-msvideo"
	case ".mp3":
		return "audio/mpeg"
	case ".flac":
		return "audio/flac"
	case ".ogg", ".opus":
		return "audio/ogg"
	case ".m4a", ".aac":
		return "audio/mp4"
	case ".wav":
		return "audio/wav"
	case ".pdf":
		return "application/pdf"
	case ".md", ".markdown":
		return "text/markdown"
	case ".txt", ".log", ".ini", ".conf", ".cfg", ".toml", ".yaml", ".yml":
		return "text/plain"
	case ".json":
		return "application/json"
	case ".jpg", ".jpeg":
		return "image/jpeg"
	case ".png":
		return "image/png"
	case ".webp":
		return "image/webp"
	case ".gif":
		return "image/gif"
	case ".apk":
		return "application/vnd.android.package-archive"
	default:
		return ""
	}
}

// Keep unused http import check satisfied if refactored.
var _ = http.StatusOK
