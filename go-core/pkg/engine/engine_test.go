package engine

import (
	"bytes"
	"context"
	"crypto/sha256"
	"encoding/base64"
	"fmt"
	"io"
	"net/http"
	"net/http/httptest"
	"net/http/httputil"
	"net/url"
	"os"
	"path/filepath"
	"strings"
	"sync/atomic"
	"testing"
	"time"

	"github.com/hipete12/mobile-rclone/go-core/pkg/pqvault"
	"github.com/rclone/gofakes3"
	"github.com/rclone/gofakes3/s3mem"
	"github.com/rclone/rclone/fs"
	"github.com/rclone/rclone/fs/config/obscure"
	"golang.org/x/net/webdav"
)

func deterministicPayload(size int) []byte {
	out := make([]byte, size)
	for i := range out {
		out[i] = byte((i*31 + (i >> 8)*17 + 7) & 0xFF)
	}
	return out
}

func startFakeS3Server(t *testing.T, buckets ...string) *httptest.Server {
	t.Helper()
	backend := s3mem.New()
	for _, b := range buckets {
		if err := backend.CreateBucket(context.Background(), b); err != nil {
			t.Fatalf("CreateBucket(%q): %v", b, err)
		}
	}
	faker := gofakes3.New(backend)
	srv := httptest.NewServer(faker.Server())
	t.Cleanup(srv.Close)
	return srv
}

func startFakeWebDAVServer(t *testing.T, username, password string) *httptest.Server {
	t.Helper()
	davDir := t.TempDir()
	davHandler := &webdav.Handler{
		Prefix:     "/dav",
		FileSystem: webdav.Dir(davDir),
		LockSystem: webdav.NewMemLS(),
	}
	expectedAuth := "Basic " + base64.StdEncoding.EncodeToString([]byte(username+":"+password))
	handler := http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Header.Get("Authorization") != expectedAuth {
			w.Header().Set("WWW-Authenticate", `Basic realm="custom-webdav"`)
			http.Error(w, "unauthorized", http.StatusUnauthorized)
			return
		}
		if r.URL.Path == "/dav" {
			r.URL.Path = "/dav/"
		}
		davHandler.ServeHTTP(w, r)
	})
	srv := httptest.NewServer(handler)
	t.Cleanup(srv.Close)
	return srv
}

func startFakeHTTPDirectoryServer(t *testing.T, files map[string][]byte) *httptest.Server {
	t.Helper()
	root := t.TempDir()
	for name, content := range files {
		full := filepath.Join(root, filepath.FromSlash(name))
		if err := os.MkdirAll(filepath.Dir(full), 0o755); err != nil {
			t.Fatalf("mkdir %s: %v", full, err)
		}
		if err := os.WriteFile(full, content, 0o644); err != nil {
			t.Fatalf("write %s: %v", full, err)
		}
	}
	srv := httptest.NewServer(http.FileServer(http.Dir(root)))
	t.Cleanup(srv.Close)
	return srv
}

func TestPQVaultConfigPersistenceNoPlaintextOnDisk(t *testing.T) {
	dir := t.TempDir()
	vaultPath := filepath.Join(dir, "rclone.pqvault")
	localRoot := filepath.Join(dir, "local-storage")
	if err := os.MkdirAll(localRoot, 0o755); err != nil {
		t.Fatal(err)
	}

	eng, seedJSON, err := NewEngine(vaultPath, nil, localRoot)
	if err != nil {
		t.Fatalf("NewEngine: %v", err)
	}
	defer func() { _ = eng.Close() }()

	if err := eng.CreateOrUpdateRemote("custom-s3", "s3", map[string]string{
		"provider":          "Other",
		"endpoint":          "http://127.0.0.1:19000",
		"access_key_id":     "CUSTOM_KEY_ID_123",
		"secret_access_key": "ULTRA_SECRET_ACCESS_KEY_XYZ",
		"force_path_style":  "true",
	}, nil); err != nil {
		t.Fatalf("CreateOrUpdateRemote: %v", err)
	}

	rawVault, err := os.ReadFile(vaultPath)
	if err != nil {
		t.Fatalf("read vault file: %v", err)
	}
	if !bytes.HasPrefix(rawVault, []byte("MRPQ")) {
		t.Fatalf("expected MRPQ magic prefix on encrypted vault file")
	}
	for _, forbidden := range []string{"custom-s3", "19000", "CUSTOM_KEY_ID_123", "ULTRA_SECRET_ACCESS_KEY_XYZ", localRoot} {
		if bytes.Contains(rawVault, []byte(forbidden)) {
			t.Fatalf("vault file leaked plaintext substring %q on disk!", forbidden)
		}
	}

	// Re-open with the exact same PQ keypair seed.
	eng2, _, err := NewEngine(vaultPath, seedJSON, localRoot)
	if err != nil {
		t.Fatalf("re-open NewEngine: %v", err)
	}
	defer func() { _ = eng2.Close() }()

	remotes := eng2.ListRemotes()
	if len(remotes) != 2 || remotes[0].Name != "local" || remotes[1].Name != "custom-s3" {
		t.Fatalf("unexpected restored remotes: %+v", remotes)
	}
	if remotes[1].Endpoint != "http://127.0.0.1:19000" || !remotes[1].HasCustomEndpoint {
		t.Fatalf("custom endpoint metadata not preserved: %+v", remotes[1])
	}

	// Opening the same vault with a fresh (wrong) keypair must fail.
	otherKP, err := pqvault.GenerateKeyPair()
	if err != nil {
		t.Fatal(err)
	}
	otherSeed, err := otherKP.MarshalJSONSeed()
	if err != nil {
		t.Fatal(err)
	}
	if _, _, err := NewEngine(vaultPath, otherSeed, localRoot); err == nil {
		t.Fatalf("expected decryption failure with mismatched PQ keypair")
	}
}

func TestCustomS3EndpointCryptAndByteRangeStreaming(t *testing.T) {
	ctx := context.Background()
	s3Srv := startFakeS3Server(t, "media-bucket")

	dir := t.TempDir()
	eng, _, err := NewEngine(filepath.Join(dir, "vault.pq"), nil, filepath.Join(dir, "local"))
	if err != nil {
		t.Fatalf("NewEngine: %v", err)
	}
	defer func() { _ = eng.Close() }()

	if err := eng.CreateOrUpdateRemote("custom-s3", "s3", map[string]string{
		"provider":          "Other",
		"endpoint":          s3Srv.URL,
		"region":            "us-east-1",
		"access_key_id":     "test-ak",
		"secret_access_key": "test-sk",
		"force_path_style":  "true",
	}, nil); err != nil {
		t.Fatalf("create s3 remote: %v", err)
	}

	if err := eng.TestRemoteConnection(ctx, "custom-s3"); err != nil {
		t.Fatalf("TestRemoteConnection custom-s3: %v", err)
	}

	// Setup a crypt remote over custom-s3:media-bucket/vault with high-entropy PQ-safe keys.
	pw, err := pqvault.GenerateCryptSecret(512)
	if err != nil {
		t.Fatal(err)
	}
	salt, err := pqvault.GenerateCryptSecret(256)
	if err != nil {
		t.Fatal(err)
	}
	if err := eng.SetupCryptRemote(ctx, CryptSetupOptions{
		Name:                    "s3-crypt",
		TargetRemote:            "custom-s3:media-bucket/vault",
		Password:                pw,
		Salt:                    salt,
		FilenameEncryption:      "standard",
		DirectoryNameEncryption: true,
	}); err != nil {
		t.Fatalf("SetupCryptRemote: %v", err)
	}

	// Create, read, update, and rename a text note inside the encrypted remote.
	if err := eng.WriteFileText(ctx, "s3-crypt", "notes/todo.md", "# Encrypted Note\nPost-quantum safe!"); err != nil {
		t.Fatalf("WriteFileText: %v", err)
	}
	note, err := eng.ReadFileText(ctx, "s3-crypt", "notes/todo.md", 0)
	if err != nil {
		t.Fatalf("ReadFileText: %v", err)
	}
	if note != "# Encrypted Note\nPost-quantum safe!" {
		t.Fatalf("unexpected note content: %q", note)
	}
	if err := eng.Rename(ctx, "s3-crypt", "notes/todo.md", "notes/renamed.md", false); err != nil {
		t.Fatalf("Rename: %v", err)
	}
	if _, err := eng.Stat(ctx, "s3-crypt", "notes/renamed.md"); err != nil {
		t.Fatalf("Stat renamed note: %v", err)
	}

	// Upload a 1.5 MiB pseudo-video file to the encrypted S3 remote.
	videoData := deterministicPayload(1536 * 1024)
	if err := eng.WriteFileBytes(ctx, "s3-crypt", "videos/sample.mp4", videoData); err != nil {
		t.Fatalf("WriteFileBytes video: %v", err)
	}

	// Verify underlying raw S3 storage actually holds encrypted names (neither "videos" nor "sample.mp4" visible).
	rawEntries, err := eng.List(ctx, "custom-s3", "media-bucket/vault")
	if err != nil {
		t.Fatalf("List raw S3 vault: %v", err)
	}
	if len(rawEntries) == 0 {
		t.Fatalf("expected encrypted entries in underlying S3 bucket")
	}
	for _, e := range rawEntries {
		if e.Name == "videos" || e.Name == "notes" || strings.Contains(e.Name, "sample.mp4") {
			t.Fatalf("underlying S3 entry %q is NOT encrypted!", e.Name)
		}
	}

	// Register stream URL and verify HTTP HEAD, Byte-Range seeking (206), suffix range, 416, and token security.
	reg, err := eng.RegisterStream(ctx, "s3-crypt", "videos/sample.mp4")
	if err != nil {
		t.Fatalf("RegisterStream: %v", err)
	}
	if reg.MimeType != "video/mp4" || reg.Size != int64(len(videoData)) {
		t.Fatalf("unexpected StreamRegistration: %+v", reg)
	}

	// 1. HEAD request
	headResp, err := http.Head(reg.URL)
	if err != nil {
		t.Fatalf("HEAD stream: %v", err)
	}
	_ = headResp.Body.Close()
	if headResp.StatusCode != http.StatusOK || headResp.Header.Get("Accept-Ranges") != "bytes" {
		t.Fatalf("unexpected HEAD response: status=%d headers=%v", headResp.StatusCode, headResp.Header)
	}

	// 2. Mid-file range seek (bytes 524288-655359) — simulates scrubbing a video in VLC without full download!
	req, _ := http.NewRequest(http.MethodGet, reg.URL, nil)
	req.Header.Set("Range", "bytes=524288-655359")
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		t.Fatalf("GET range: %v", err)
	}
	body, err := io.ReadAll(resp.Body)
	_ = resp.Body.Close()
	if err != nil {
		t.Fatalf("read range body: %v", err)
	}
	if resp.StatusCode != http.StatusPartialContent {
		t.Fatalf("expected 206 Partial Content, got %d", resp.StatusCode)
	}
	if !bytes.Equal(body, videoData[524288:655360]) {
		t.Fatalf("mid-file byte range content mismatch (len=%d)", len(body))
	}

	// 3. Suffix byte range (last 4096 bytes — MP4 moov atom at end of file!)
	req2, _ := http.NewRequest(http.MethodGet, reg.URL, nil)
	req2.Header.Set("Range", "bytes=-4096")
	resp2, err := http.DefaultClient.Do(req2)
	if err != nil {
		t.Fatalf("GET suffix range: %v", err)
	}
	body2, _ := io.ReadAll(resp2.Body)
	_ = resp2.Body.Close()
	if resp2.StatusCode != http.StatusPartialContent || !bytes.Equal(body2, videoData[len(videoData)-4096:]) {
		t.Fatalf("suffix range mismatch: status=%d len=%d", resp2.StatusCode, len(body2))
	}

	// 4. Out-of-bounds range -> 416
	req3, _ := http.NewRequest(http.MethodGet, reg.URL, nil)
	req3.Header.Set("Range", fmt.Sprintf("bytes=%d-", len(videoData)+100))
	resp3, err := http.DefaultClient.Do(req3)
	if err != nil {
		t.Fatalf("GET invalid range: %v", err)
	}
	_ = resp3.Body.Close()
	if resp3.StatusCode != http.StatusRequestedRangeNotSatisfiable {
		t.Fatalf("expected 416 for invalid range, got %d", resp3.StatusCode)
	}

	// 5. Invalid token -> 403, and RevokeStream invalidates active token.
	badURL := strings.Replace(reg.URL, reg.Token, "deadbeef0000", 1)
	badResp, err := http.Get(badURL)
	if err != nil {
		t.Fatalf("GET bad token: %v", err)
	}
	_ = badResp.Body.Close()
	if badResp.StatusCode != http.StatusForbidden {
		t.Fatalf("expected 403 for invalid token, got %d", badResp.StatusCode)
	}

	eng.RevokeStream(reg.Token)
	revResp, err := http.Get(reg.URL)
	if err != nil {
		t.Fatalf("GET revoked token: %v", err)
	}
	_ = revResp.Body.Close()
	if revResp.StatusCode != http.StatusForbidden {
		t.Fatalf("expected 403 after RevokeStream, got %d", revResp.StatusCode)
	}
}

func TestCustomWebDAVConfigImportAndCrossRemoteTransfers(t *testing.T) {
	ctx := context.Background()
	davSrv := startFakeWebDAVServer(t, "mobileuser", "webdav-secret-99")
	s3Srv := startFakeS3Server(t, "sync-bucket")

	dir := t.TempDir()
	localRoot := filepath.Join(dir, "local")
	if err := os.MkdirAll(localRoot, 0o755); err != nil {
		t.Fatal(err)
	}

	eng, _, err := NewEngine(filepath.Join(dir, "vault.pq"), nil, localRoot)
	if err != nil {
		t.Fatalf("NewEngine: %v", err)
	}
	defer func() { _ = eng.Close() }()

	// Import a realistic user-supplied rclone.conf containing custom WebDAV, custom S3, and a crypt remote.
	obscuredDavPass := obscure.MustObscure("webdav-secret-99")
	obscuredCryptPw := obscure.MustObscure("super-strong-imported-crypt-pass-256bit")
	customConf := fmt.Sprintf(`
# Custom user rclone.conf with self-hosted endpoints
[custom-dav]
type = webdav
url = %s/dav/
vendor = other
user = mobileuser
pass = %s

[custom-s3]
type = s3
provider = Other
endpoint = %s
region = us-east-1
access_key_id = ak1
secret_access_key = sk1
force_path_style = true

[dav-crypt]
type = crypt
remote = custom-dav:encrypted
filename_encryption = obfuscate
directory_name_encryption = true
password = %s
`, davSrv.URL, obscuredDavPass, s3Srv.URL, obscuredCryptPw)

	importedCount, err := eng.ImportRcloneConf(customConf, true)
	if err != nil {
		t.Fatalf("ImportRcloneConf: %v", err)
	}
	if importedCount != 3 {
		t.Fatalf("expected 3 imported remotes, got %d", importedCount)
	}

	// Default "local" remote must still be preserved when merging.
	if !eng.storage.HasSection("local") {
		t.Fatalf("default local remote missing after merge import")
	}

	// Create files and nested directory on local remote.
	if err := eng.Mkdir(ctx, "local", "docs/sub"); err != nil {
		t.Fatalf("mkdir local: %v", err)
	}
	if err := eng.WriteFileText(ctx, "local", "docs/readme.txt", "hello from local storage"); err != nil {
		t.Fatalf("write local file: %v", err)
	}
	if err := eng.WriteFileText(ctx, "local", "docs/sub/nested.md", "nested markdown content"); err != nil {
		t.Fatalf("write nested file: %v", err)
	}

	// Cross-remote directory copy: local -> custom-dav
	if err := eng.Copy(ctx, "local", "docs", "custom-dav", "backup-docs", true); err != nil {
		t.Fatalf("copy dir local -> custom-dav: %v", err)
	}
	davContent, err := eng.ReadFileText(ctx, "custom-dav", "backup-docs/sub/nested.md", 0)
	if err != nil || davContent != "nested markdown content" {
		t.Fatalf("read back from custom-dav: content=%q err=%v", davContent, err)
	}

	// Async background transfer: copy custom-dav -> dav-crypt
	tx, err := eng.StartTransfer("copy", "custom-dav", "backup-docs/readme.txt", "dav-crypt", "secret/readme.txt", false)
	if err != nil {
		t.Fatalf("StartTransfer: %v", err)
	}
	doneTx, err := eng.WaitTransfer(ctx, tx.ID)
	if err != nil {
		t.Fatalf("WaitTransfer: %v", err)
	}
	if doneTx.Status != TransferCompleted {
		t.Fatalf("expected completed transfer, got %+v", doneTx)
	}

	// Cross-remote move: dav-crypt -> custom-s3
	txMove, err := eng.StartTransfer("move", "dav-crypt", "secret/readme.txt", "custom-s3", "sync-bucket/moved.txt", false)
	if err != nil {
		t.Fatalf("StartTransfer move: %v", err)
	}
	doneMove, err := eng.WaitTransfer(ctx, txMove.ID)
	if err != nil || doneMove.Status != TransferCompleted {
		t.Fatalf("move transfer failed: tx=%+v err=%v", doneMove, err)
	}

	// Source should be gone from dav-crypt; destination on custom-s3 should match.
	if _, err := eng.Stat(ctx, "dav-crypt", "secret/readme.txt"); err == nil {
		t.Fatalf("expected source file to be removed after move")
	}
	movedText, err := eng.ReadFileText(ctx, "custom-s3", "sync-bucket/moved.txt", 0)
	if err != nil || movedText != "hello from local storage" {
		t.Fatalf("unexpected moved text on custom-s3: %q err=%v", movedText, err)
	}

	// Test DownloadToLocalFile and UploadFromLocalFile round-trip.
	dlPath := filepath.Join(dir, "downloads", "moved.txt")
	n, err := eng.DownloadToLocalFile(ctx, "custom-s3", "sync-bucket/moved.txt", dlPath)
	if err != nil || n != int64(len("hello from local storage")) {
		t.Fatalf("DownloadToLocalFile: n=%d err=%v", n, err)
	}
	if err := eng.UploadFromLocalFile(ctx, dlPath, "custom-dav", "reuploaded.txt"); err != nil {
		t.Fatalf("UploadFromLocalFile: %v", err)
	}

	// Delete file and purge directory on custom-dav.
	if err := eng.Delete(ctx, "custom-dav", "reuploaded.txt", false); err != nil {
		t.Fatalf("Delete file: %v", err)
	}
	if err := eng.Delete(ctx, "custom-dav", "backup-docs", true); err != nil {
		t.Fatalf("Purge dir: %v", err)
	}

	eng.ClearFinishedTransfers()
	if len(eng.ListTransfers()) != 0 {
		t.Fatalf("expected 0 transfers after ClearFinishedTransfers")
	}
}

func TestCustomHTTPEndpointAndSeekableReadHandles(t *testing.T) {
	ctx := context.Background()
	payload := deterministicPayload(256*1024 + 333)
	httpSrv := startFakeHTTPDirectoryServer(t, map[string][]byte{
		"media/clip.bin": payload,
	})

	dir := t.TempDir()
	eng, _, err := NewEngine(filepath.Join(dir, "vault.pq"), nil, filepath.Join(dir, "local"))
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = eng.Close() }()

	if err := eng.CreateOrUpdateRemote("custom-http", "http", map[string]string{
		"url": httpSrv.URL + "/",
	}, nil); err != nil {
		t.Fatalf("create http remote: %v", err)
	}

	entries, err := eng.List(ctx, "custom-http", "media")
	if err != nil || len(entries) != 1 || entries[0].Name != "clip.bin" {
		t.Fatalf("List custom-http: entries=%+v err=%v", entries, err)
	}

	handle, err := eng.OpenReadHandle(ctx, "custom-http", "media/clip.bin")
	if err != nil {
		t.Fatalf("OpenReadHandle: %v", err)
	}
	defer eng.CloseReadHandle(handle.HandleID)

	if handle.Size != int64(len(payload)) {
		t.Fatalf("handle size mismatch: got %d want %d", handle.Size, len(payload))
	}

	// Read sequentially in 32 KiB chunks (exercises sequential stream reuse) and verify SHA-256.
	var assembled bytes.Buffer
	const chunkSize = 32 * 1024
	for offset := int64(0); offset < handle.Size; offset += chunkSize {
		chunk, err := eng.ReadHandleAt(ctx, handle.HandleID, offset, chunkSize)
		if err != nil {
			t.Fatalf("ReadHandleAt(%d): %v", offset, err)
		}
		assembled.Write(chunk)
	}
	if sha256.Sum256(assembled.Bytes()) != sha256.Sum256(payload) {
		t.Fatalf("sequential handle read SHA-256 mismatch")
	}

	// Random backward & forward seeks (exercises Range reopen + small forward skip).
	for _, tc := range []struct {
		off int64
		len int
	}{
		{200000, 4096},
		{1024, 2048},
		{1024 + 2048 + 512, 1024}, // small forward jump <= 64 KiB
		{int64(len(payload) - 100), 500},
		{int64(len(payload)), 128}, // exact EOF
	} {
		got, err := eng.ReadHandleAt(ctx, handle.HandleID, tc.off, tc.len)
		if err != nil {
			t.Fatalf("ReadHandleAt(%d, %d): %v", tc.off, tc.len, err)
		}
		end := tc.off + int64(tc.len)
		if end > int64(len(payload)) {
			end = int64(len(payload))
		}
		var want []byte
		if tc.off < int64(len(payload)) {
			want = payload[tc.off:end]
		}
		if !bytes.Equal(got, want) {
			t.Fatalf("random seek mismatch at off=%d len=%d (got %d want %d)", tc.off, tc.len, len(got), len(want))
		}
	}
}

func TestPortablePQVaultExportImportAndSecretRedaction(t *testing.T) {
	dir1 := t.TempDir()
	eng1, _, err := NewEngine(filepath.Join(dir1, "v1.pq"), nil, filepath.Join(dir1, "local1"))
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = eng1.Close() }()

	if err := eng1.CreateOrUpdateRemote("my-webdav", "webdav", map[string]string{
		"url":  "https://dav.custom.internal/files",
		"user": "alice",
		"pass": "my-secret-pass",
	}, []string{"pass"}); err != nil {
		t.Fatal(err)
	}

	redacted, err := eng1.GetRemoteConfig("my-webdav", true)
	if err != nil {
		t.Fatal(err)
	}
	if redacted["pass"] != "***" {
		t.Fatalf("expected pass to be redacted, got %q", redacted["pass"])
	}

	// Updating another field while keeping "***" sentinel must preserve the original obscured password.
	origCfg, _ := eng1.GetRemoteConfig("my-webdav", false)
	if err := eng1.CreateOrUpdateRemote("my-webdav", "webdav", map[string]string{
		"url":  "https://dav.custom.internal/files-v2",
		"user": "alice",
		"pass": "***",
	}, []string{"pass"}); err != nil {
		t.Fatal(err)
	}
	updatedCfg, _ := eng1.GetRemoteConfig("my-webdav", false)
	if updatedCfg["pass"] != origCfg["pass"] || updatedCfg["url"] != "https://dav.custom.internal/files-v2" {
		t.Fatalf("sentinel secret preservation failed: %+v", updatedCfg)
	}

	// Export as portable PQ vault with fast Argon2 params for test speed.
	fastParams := &pqvault.Argon2Params{MemoryKiB: 8 * 1024, Iterations: 2, Parallelism: 2}
	exportedB64, err := eng1.ExportPQVault("backup-passphrase-pq!", fastParams)
	if err != nil {
		t.Fatalf("ExportPQVault: %v", err)
	}

	dir2 := t.TempDir()
	eng2, _, err := NewEngine(filepath.Join(dir2, "v2.pq"), nil, filepath.Join(dir2, "local2"))
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = eng2.Close() }()

	if _, err := eng2.ImportPQVault("wrong-pass", exportedB64, false); err == nil {
		t.Fatalf("expected failure importing PQ vault with wrong passphrase")
	}
	count, err := eng2.ImportPQVault("backup-passphrase-pq!", exportedB64, false)
	if err != nil || count < 2 {
		t.Fatalf("ImportPQVault failed: count=%d err=%v", count, err)
	}

	restoredCfg, err := eng2.GetRemoteConfig("my-webdav", false)
	if err != nil || restoredCfg["url"] != "https://dav.custom.internal/files-v2" {
		t.Fatalf("restored config mismatch: %+v err=%v", restoredCfg, err)
	}

	sec := eng2.SecurityInfo()
	if sec.PlaintextOnDisk || !strings.Contains(sec.VaultKEM, "ML-KEM-1024") {
		t.Fatalf("unexpected SecurityInfo: %+v", sec)
	}
	_ = time.Second
}

func TestListRemotesFindsRemotesStoredOnThisDevice(t *testing.T) {
	dir := t.TempDir()
	eng, _, err := NewEngine(filepath.Join(dir, "vault.pq"), nil, dir)
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = eng.Close() }()
	set := func(name string, kv ...string) {
		for i := 0; i < len(kv); i += 2 {
			eng.storage.SetValue(name, kv[i], kv[i+1])
		}
	}
	set("disk", "type", "local")
	set("s3", "type", "s3", "endpoint", "https://s3.example.com")
	set("path-alias", "type", "alias", "remote", "/mnt/photos")
	set("inline-alias", "type", "alias", "remote", ":local:/mnt/photos")
	set("cloud-alias", "type", "alias", "remote", "s3:bucket")
	set("local-crypt", "type", "crypt", "remote", "path-alias:vault")
	set("cloud-crypt", "type", "crypt", "remote", "cloud-alias:vault")
	set("mixed-union", "type", "union", "upstreams", "s3:a disk:b:ro")
	set("cloud-union", "type", "union", "upstreams", "s3:a cloud-crypt:b")
	set("local-combine", "type", "combine", "upstreams", "a=s3:a b=/mnt/b")
	set("cloud-combine", "type", "combine", "upstreams", "a=s3:a b=cloud-alias:b")
	set("loop", "type", "alias", "remote", "loop:x")

	want := map[string]bool{
		"local": true, "disk": true, "path-alias": true, "inline-alias": true, "local-crypt": true,
		"mixed-union": true, "local-combine": true,
		"s3": false, "cloud-alias": false, "cloud-crypt": false, "cloud-union": false,
		"cloud-combine": false, "loop": false,
	}
	remotes := eng.ListRemotes()
	if len(remotes) != len(want) {
		t.Fatalf("got %d remotes, want %d", len(remotes), len(want))
	}
	for _, r := range remotes {
		if r.IsLocalStorage != want[r.Name] {
			t.Errorf("%s: IsLocalStorage = %v, want %v", r.Name, r.IsLocalStorage, want[r.Name])
		}
	}
}

type datedObject struct {
	fs.Object
	modTime time.Time
}

func (o datedObject) ModTime(context.Context) time.Time { return o.modTime }

func TestUnknownFileDatesAreNotReportedAsNow(t *testing.T) {
	ctx := context.Background()
	// Backends return time.Now() when they can't read a date.
	if got := fileModTime(ctx, datedObject{modTime: time.Now()}); got != 0 {
		t.Errorf("unknown date reported as %d", got)
	}
	if got := fileModTime(ctx, datedObject{}); got != 0 {
		t.Errorf("zero date reported as %d", got)
	}
	saved := time.UnixMilli(time.Now().UnixMilli())
	if got := fileModTime(ctx, datedObject{modTime: saved}); got != saved.UnixMilli() {
		t.Errorf("got %d, want %d", got, saved.UnixMilli())
	}
}

func TestListingAsksForManyFileDatesAtOnce(t *testing.T) {
	ctx := context.Background()
	const files, delay = 200, 20 * time.Millisecond
	s3 := startFakeS3Server(t, "photos")
	target, err := url.Parse(s3.URL)
	if err != nil {
		t.Fatal(err)
	}
	proxy := httputil.NewSingleHostReverseProxy(target)
	var heads atomic.Int64
	slow := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Method == http.MethodHead {
			heads.Add(1)
			time.Sleep(delay)
		}
		proxy.ServeHTTP(w, r)
	}))
	defer slow.Close()

	e, _, _ := newVaultEngine(t)
	params := func(endpoint string) map[string]string {
		return map[string]string{
			"provider": "Other", "endpoint": endpoint, "access_key_id": "a", "secret_access_key": "b",
		}
	}
	for name, endpoint := range map[string]string{"direct": s3.URL, "slow": slow.URL} {
		if err := e.CreateOrUpdateRemote(name, "s3", params(endpoint), nil); err != nil {
			t.Fatal(err)
		}
	}
	for i := range files {
		if err := e.WriteFileBytes(ctx, "direct", fmt.Sprintf("photos/a/%03d.jpg", i), []byte("x")); err != nil {
			t.Fatal(err)
		}
	}

	start := time.Now()
	list, err := e.List(ctx, "slow", "photos/a")
	took := time.Since(start)
	if err != nil || len(list) != files {
		t.Fatalf("%d files, %v", len(list), err)
	}
	for i, f := range list {
		if f.Name != fmt.Sprintf("%03d.jpg", i) || f.ModTime == 0 || f.Size != 1 {
			t.Fatalf("file %d: %+v", i, f)
		}
	}
	if heads.Load() < files {
		t.Skip("the server got no request per file")
	}
	if took > files*delay/4 {
		t.Fatalf("took %v for %d files", took, files)
	}
}

func TestPathsStayInsideTheRemoteAndKeepTheirSpaces(t *testing.T) {
	for path, want := range map[string]string{
		"/a/b/": "a/b", ".": "", "a/../..": "", "../../etc/passwd": "etc/passwd", "a/..b/c": "a/..b/c",
		`..\x`: "x", " a / b ": " a / b ", "a//b": "a//b",
	} {
		if got := cleanRelPath(path); got != want {
			t.Errorf("cleanRelPath(%q) = %q, want %q", path, got, want)
		}
	}

	ctx := context.Background()
	e, _, _ := newVaultEngine(t)
	if err := e.WriteFileText(ctx, "local", " Trip /note .txt", "hello"); err != nil {
		t.Fatal(err)
	}
	folders, err := e.List(ctx, "local", "")
	if err != nil || len(folders) != 1 || folders[0].Path != " Trip " {
		t.Fatalf("%+v, %v", folders, err)
	}
	files, err := e.List(ctx, "local", folders[0].Path)
	if err != nil || len(files) != 1 || files[0].Path != " Trip /note .txt" {
		t.Fatalf("%+v, %v", files, err)
	}
	if text, err := e.ReadFileText(ctx, "local", files[0].Path, 0); err != nil || text != "hello" {
		t.Fatalf("%q, %v", text, err)
	}
	if err := e.Delete(ctx, "local", " Trip /..", true); err == nil {
		t.Fatal("deleted the whole remote")
	}
}

// namedEntry is a file with a name that only a hostile server would send.
type namedEntry struct {
	fs.Object
	name string
}

func (n namedEntry) Remote() string                    { return n.name }
func (n namedEntry) Size() int64                       { return 1 }
func (n namedEntry) ModTime(context.Context) time.Time { return time.Unix(1, 0) }

func TestDescribeEntryNames(t *testing.T) {
	for remote, want := range map[string]string{"a/..": "..", "..": "..", "a/b": "b", `a\..\b.txt`: "b.txt", "": ""} {
		if got := describeEntry(context.Background(), namedEntry{name: remote}).Name; got != want {
			t.Errorf("%q: name %q, want %q", remote, got, want)
		}
	}
}

func TestRenameNeverReplacesAnything(t *testing.T) {
	ctx := context.Background()
	e, _, _ := newVaultEngine(t)
	for _, name := range []string{"a.txt", "b.txt", "one/x.txt", "two/y.txt"} {
		if err := e.WriteFileText(ctx, "local", name, name); err != nil {
			t.Fatal(err)
		}
	}
	for _, c := range []struct {
		from, to string
		isDir    bool
	}{{"a.txt", "b.txt", false}, {"a.txt", "one", false}, {"one", "two", true}, {"one", "b.txt", true}} {
		if err := e.Rename(ctx, "local", c.from, c.to, c.isDir); err == nil || !strings.Contains(err.Error(), "already exists") {
			t.Errorf("%s -> %s: %v", c.from, c.to, err)
		}
	}
	for _, name := range []string{"a.txt", "b.txt", "one/x.txt", "two/y.txt"} {
		if text, err := e.ReadFileText(ctx, "local", name, 0); err != nil || text != name {
			t.Errorf("%s: %q, %v", name, text, err)
		}
	}
	for _, c := range [][2]string{{"a.txt", "A.txt"}, {"A.txt", "c.txt"}, {"c.txt", "new/d.txt"}} {
		if err := e.Rename(ctx, "local", c[0], c[1], false); err != nil {
			t.Errorf("%s -> %s: %v", c[0], c[1], err)
		}
	}
	if err := e.Rename(ctx, "local", "one", "three", true); err != nil {
		t.Error(err)
	}
	if text, err := e.ReadFileText(ctx, "local", "three/x.txt", 0); err != nil || text != "one/x.txt" {
		t.Errorf("%q, %v", text, err)
	}
}
