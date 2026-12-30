package engine

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"sync"
	"testing"

	"github.com/rclone/rclone/fs"
	"github.com/rclone/rclone/fs/config"
	"github.com/rclone/rclone/fs/config/obscure"
)

func TestImportConfCryptWrappingSiblingRemoteAllEdgeCases(t *testing.T) {
	ctx := context.Background()
	davSrv := startFakeWebDAVServer(t, "u", "p")
	obscuredPass := obscure.MustObscure("p")
	obscuredCrypt := obscure.MustObscure("super-secret-crypt-pw")

	cases := []struct {
		name string
		conf string
	}{
		{
			name: "standard_A_then_B",
			conf: fmt.Sprintf(`
[gdrive_1]
type = webdav
url = %s/dav/
vendor = other
user = u
pass = %s

[gdrive_crypt]
type = crypt
remote = gdrive_1:rclone
password = %s
`, davSrv.URL, obscuredPass, obscuredCrypt),
		},
		{
			name: "crypt_B_before_A",
			conf: fmt.Sprintf(`
[gdrive_crypt]
type = crypt
remote = gdrive_1:rclone
password = %s

[gdrive_1]
type = webdav
url = %s/dav/
vendor = other
user = u
pass = %s
`, obscuredCrypt, davSrv.URL, obscuredPass),
		},
		{
			name: "bom_and_zero_width_and_inline_comment",
			conf: fmt.Sprintf("\n\uFEFF[gdrive_1\u200B] # primary remote\r\nType = webdav\r\nurl = %s/dav/\r\nvendor = other\r\nuser = u\r\npass = %s\r\n\r\n[gdrive_crypt]\r\ntype = crypt\r\nRemote = \"gdrive_1 :rclone\"\r\npassword = %s\r\n",
				davSrv.URL, obscuredPass, obscuredCrypt),
		},
		{
			name: "case_insensitive_section_match",
			conf: fmt.Sprintf(`
[GDrive_1]
type = webdav
url = %s/dav/
vendor = other
user = u
pass = %s

[gdrive_crypt]
type = crypt
remote = gdrive_1:rclone
password = %s
`, davSrv.URL, obscuredPass, obscuredCrypt),
		},
	}

	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			dir := t.TempDir()
			vaultPath := filepath.Join(dir, "rclone.pqvault")
			localRoot := filepath.Join(dir, "local")
			_ = os.MkdirAll(localRoot, 0o755)

			// Simulate Android starting with empty configPath prior to NewEngine.
			_ = config.SetConfigPath("")

			eng, seed, err := NewEngine(vaultPath, nil, localRoot)
			if err != nil {
				t.Fatalf("NewEngine: %v", err)
			}
			defer func() { _ = eng.Close() }()

			count, err := eng.ImportRcloneConf(tc.conf, true)
			if err != nil {
				t.Fatalf("ImportRcloneConf: %v", err)
			}
			if count != 2 {
				t.Fatalf("expected 2 imported remotes, got %d", count)
			}

			// Ensure underlying folder exists so TestRemoteConnection succeeds completely.
			if err := eng.Mkdir(ctx, "gdrive_1", "rclone"); err != nil {
				t.Fatalf("Mkdir gdrive_1:rclone: %v", err)
			}

			if err := eng.TestRemoteConnection(ctx, "gdrive_crypt"); err != nil {
				t.Fatalf("TestRemoteConnection(gdrive_crypt) failed: %v", err)
			}

			// Reload from encrypted PQ vault and verify again.
			eng2, _, err := NewEngine(vaultPath, seed, localRoot)
			if err != nil {
				t.Fatalf("reload NewEngine: %v", err)
			}
			defer func() { _ = eng2.Close() }()

			if err := eng2.TestRemoteConnection(ctx, "gdrive_crypt"); err != nil {
				t.Fatalf("TestRemoteConnection(gdrive_crypt) after reload failed: %v", err)
			}
		})
	}
}

func TestGoogleDriveCryptResolvesBaseRemoteNotSectionNotFound(t *testing.T) {
	ctx := context.Background()
	dir := t.TempDir()
	vaultPath := filepath.Join(dir, "rclone.pqvault")

	// Simulate empty configPath before NewEngine (Android edge case).
	_ = config.SetConfigPath("")

	eng, _, err := NewEngine(vaultPath, nil, filepath.Join(dir, "local"))
	if err != nil {
		t.Fatalf("NewEngine: %v", err)
	}
	defer func() { _ = eng.Close() }()

	pw := obscure.MustObscure("crypt-pw")
	conf := fmt.Sprintf(`
[gdrive_1]
type = drive
scope = drive
token = {"access_token":"ya29.fake","token_type":"Bearer","refresh_token":"1//fake","expiry":"2026-12-27T01:00:00Z"}
team_drive = 

[gdrive_crypt]
type = crypt
remote = gdrive_1:rclone
password = %s
`, pw)

	if _, err := eng.ImportRcloneConf(conf, true); err != nil {
		t.Fatalf("ImportRcloneConf: %v", err)
	}

	err = eng.TestRemoteConnection(ctx, "gdrive_crypt")
	// With fake OAuth token, Google Drive will fail on token refresh — NEVER with "didn't find section in config file".
	if err != nil && (errors.Is(err, fs.ErrorNotFoundInConfigFile) || strings.Contains(err.Error(), "didn't find section in config file")) {
		t.Fatalf("gdrive_1 should have been found in config! got: %v", err)
	}
}

func TestMissingBaseRemoteErrorIncludesConfiguredRemotes(t *testing.T) {
	ctx := context.Background()
	dir := t.TempDir()
	eng, _, err := NewEngine(filepath.Join(dir, "vault.pq"), nil, filepath.Join(dir, "local"))
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = eng.Close() }()

	pw := obscure.MustObscure("crypt-pw")
	conf := fmt.Sprintf(`
[gdrive_crypt]
type = crypt
remote = missing_remote:rclone
password = %s
`, pw)
	if _, err := eng.ImportRcloneConf(conf, true); err != nil {
		t.Fatal(err)
	}

	err = eng.TestRemoteConnection(ctx, "gdrive_crypt")
	if err == nil || !strings.Contains(err.Error(), "configured remotes:") {
		t.Fatalf("expected diagnostic configured remotes list in error, got: %v", err)
	}
}

func newVaultEngine(t *testing.T) (e *Engine, vaultPath string, seed []byte) {
	t.Helper()
	vaultPath = filepath.Join(t.TempDir(), "config.pqvault")
	e, seed, err := NewEngine(vaultPath, nil, t.TempDir())
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = e.Close() })
	return e, vaultPath, seed
}

func TestValuesPastedOnSeveralLinesSurviveARestart(t *testing.T) {
	e, vaultPath, seed := newVaultEngine(t)
	key := "-----BEGIN OPENSSH PRIVATE KEY-----\r\nb3BlbnNzaC1r\r\n[evil]\ntype = alias\n-----END OPENSSH PRIVATE KEY-----\n"
	err := e.CreateOrUpdateRemote("nas", "sftp", map[string]string{"host": "nas.example", "key_pem": key}, nil)
	if err != nil {
		t.Fatal(err)
	}
	account := "{\n  \"type\": \"service_account\",\n  \"project_id\": \"x\"\n}"
	err = e.CreateOrUpdateRemote("work", "drive", map[string]string{"service_account_credentials": account}, nil)
	if err != nil {
		t.Fatal(err)
	}

	again, _, err := NewEngine(vaultPath, seed, t.TempDir())
	if err != nil {
		t.Fatalf("the configuration can't be read any more: %v", err)
	}
	defer again.Close()
	if names := again.storage.GetSectionList(); !slices.Equal(names, []string{"local", "nas", "work"}) {
		t.Fatalf("remotes after a restart: %v", names)
	}
	want := `-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1r\n[evil]\ntype = alias\n-----END OPENSSH PRIVATE KEY-----`
	if got, _ := again.storage.GetValue("nas", "key_pem"); got != want {
		t.Fatalf("key_pem = %q", got)
	}
	got, _ := again.storage.GetValue("work", "service_account_credentials")
	var parsed map[string]string
	if err := json.Unmarshal([]byte(got), &parsed); err != nil || parsed["project_id"] != "x" {
		t.Fatalf("service_account_credentials = %q: %v", got, err)
	}
}

func TestFailedChangeKeepsTheRemote(t *testing.T) {
	e, vaultPath, _ := newVaultEngine(t)
	if err := e.CreateOrUpdateRemote("nas", "webdav", map[string]string{"url": "http://a.example"}, nil); err != nil {
		t.Fatal(err)
	}
	unchanged := func(what string) {
		t.Helper()
		if url, _ := e.storage.GetValue("nas", "url"); url != "http://a.example" {
			t.Fatalf("%s: url = %q", what, url)
		}
	}

	if err := e.CreateOrUpdateRemote("nas", "webdav", map[string]string{"a\nb": "c"}, nil); err == nil {
		t.Fatal("an option name with a line break was accepted")
	}
	unchanged("invalid option")
	crypt := CryptSetupOptions{Name: "nas", TargetRemote: "nas:", Password: "secret"}
	if err := e.SetupCryptRemote(context.Background(), crypt); err == nil {
		t.Fatal("a crypt remote that wraps itself was accepted")
	}
	unchanged("crypt remote that does not work")

	// A folder in place of the temporary file makes every save fail.
	if err := os.MkdirAll(filepath.Join(vaultPath+".tmp", "x"), 0o700); err != nil {
		t.Fatal(err)
	}
	if err := e.CreateOrUpdateRemote("nas", "webdav", map[string]string{"url": "http://b.example"}, nil); err == nil {
		t.Fatal("no error although nothing was saved")
	}
	unchanged("failed save")
	if err := e.DeleteRemote("nas"); err == nil {
		t.Fatal("no error although nothing was saved")
	}
	unchanged("failed delete")
	if _, err := e.ImportRcloneConf("[other]\ntype = local\n", false); err == nil {
		t.Fatal("no error although nothing was saved")
	}
	unchanged("failed import")
}

func TestSavesAtTheSameTimeDoNotCollide(t *testing.T) {
	e, vaultPath, seed := newVaultEngine(t)
	var group sync.WaitGroup
	for i := range 16 {
		group.Add(1)
		go func() {
			defer group.Done()
			for range 10 {
				e.storage.SetValue(fmt.Sprintf("r%d", i), "type", "local")
				if err := e.storage.Save(); err != nil {
					t.Error(err)
				}
			}
		}()
	}
	group.Wait()
	again, _, err := NewEngine(vaultPath, seed, t.TempDir())
	if err != nil {
		t.Fatal(err)
	}
	defer again.Close()
	if n := len(again.storage.GetSectionList()); n != 17 {
		t.Fatalf("%d remotes after a restart", n)
	}
}
