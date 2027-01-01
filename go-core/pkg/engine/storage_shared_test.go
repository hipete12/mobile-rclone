package engine

import (
	"fmt"
	"os"
	"path/filepath"
	"reflect"
	"strings"
	"sync"
	"testing"

	"github.com/hipete12/mobile-rclone/go-core/pkg/pqvault"
	"github.com/rclone/rclone/fs/config"
	"github.com/rclone/rclone/fs/config/obscure"
)

// twoPrograms opens the same vault twice, like the app and the background service.
func twoPrograms(t *testing.T) (app, service *PQEncryptedStorage) {
	t.Helper()
	keys, err := pqvault.GenerateKeyPair()
	if err != nil {
		t.Fatal(err)
	}
	path := filepath.Join(t.TempDir(), "vault")
	open := func() *PQEncryptedStorage {
		s, err := NewPQEncryptedStorage(path, keys)
		if err == nil {
			err = s.Load()
		}
		if err != nil {
			t.Fatal(err)
		}
		return s
	}
	app = open()
	app.SetValue("drive", "type", "drive")
	app.SetValue("drive", "token", "first")
	app.SetValue("old", "type", "memory")
	if err := app.Save(); err != nil {
		t.Fatal(err)
	}
	return app, open()
}

func TestTwoProgramsKeepEachOthersChanges(t *testing.T) {
	app, service := twoPrograms(t)
	save := func(s *PQEncryptedStorage) {
		t.Helper()
		if err := s.Save(); err != nil {
			t.Fatal(err)
		}
	}

	service.SetValue("drive", "token", "newer")
	save(service)
	if app.changedOutside.Load() {
		t.Fatal("nothing was looked at yet")
	}
	// The app doesn't know the newer token and saves something else.
	app.SetValue("photos", "type", "memory")
	app.DeleteSection("old")
	save(app)
	if app.changedOutside.Load() {
		t.Fatal("a newer token is no reason to open the remotes again")
	}
	service.refresh()
	if !service.changedOutside.Load() {
		t.Fatal("a new remote went unnoticed")
	}
	want := sections{
		"drive":  {"type": "drive", "token": "newer"},
		"photos": {"type": "memory"},
	}
	if !reflect.DeepEqual(app.sections, want) || !reflect.DeepEqual(service.sections, want) {
		t.Fatalf("app: %v\nservice: %v", app.sections, service.sections)
	}

	// Some services accept a token only once, so asking for it gives the newest one.
	service.SetValue("drive", "token", "newest")
	save(service)
	if token, _ := app.GetValue("drive", "token"); token != "newest" {
		t.Fatalf("token %q", token)
	}

	// A token of a remote that the other program has removed doesn't bring it back.
	app.DeleteSection("drive")
	save(app)
	service.SetValue("drive", "token", "late")
	save(service)
	if service.HasSection("drive") {
		t.Fatal("the removed remote is back")
	}
}

func TestMergeSections(t *testing.T) {
	one := func(values ...string) sections {
		section := map[string]string{}
		for _, value := range values {
			key, v, _ := strings.Cut(value, "=")
			section[key] = v
		}
		return sections{"r": section}
	}
	none := sections{}
	for name, c := range map[string]struct{ before, ours, theirs, want sections }{
		"both changed different values": {one("a=1", "b=1"), one("a=2", "b=1"), one("a=1", "b=2"), one("a=2", "b=2")},
		"both changed the same value":   {one("a=1"), one("a=2"), one("a=3"), one("a=2")},
		"value removed here":            {one("a=1", "b=1"), one("a=1"), one("a=1", "b=2"), one("a=1")},
		"value removed there":           {one("a=1", "b=1"), one("a=1", "b=1"), one("a=1"), one("a=1")},
		"remote removed here":           {one("a=1"), none, one("a=1", "token=2"), none},
		"remote removed there":          {one("a=1"), one("a=1", "token=2"), none, none},
		"removed there, changed here":   {one("a=1"), one("a=2"), none, one("a=2")},
		"added on both sides":           {none, one("a=1"), one("a=2", "b=1"), one("a=1", "b=1")},
	} {
		if got := mergeSections(c.before, c.ours, c.theirs); !reflect.DeepEqual(got, c.want) {
			t.Errorf("%s: %v", name, got)
		}
	}
}

func TestManySavesOfTwoPrograms(t *testing.T) {
	app, service := twoPrograms(t)
	var wg sync.WaitGroup
	for i, s := range []*PQEncryptedStorage{app, service} {
		for n := range 25 {
			wg.Add(1)
			go func() {
				defer wg.Done()
				s.SetValue(fmt.Sprintf("r%d-%d", i, n), "type", "memory")
				if err := s.Save(); err != nil {
					t.Error(err)
				}
				s.GetValue("drive", "token")
			}()
		}
	}
	wg.Wait()
	app.refresh()
	service.refresh()
	if n := len(app.GetSectionList()); n != 52 || !reflect.DeepEqual(app.sections, service.sections) {
		t.Fatalf("%d and %d remotes instead of 52", n, len(service.sections))
	}
}

func TestVaultWithAnotherKeyIsNotReplaced(t *testing.T) {
	app, _ := twoPrograms(t)
	other, _ := twoPrograms(t)
	foreign, err := os.ReadFile(other.vaultPath)
	if err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(app.vaultPath, foreign, 0o600); err != nil {
		t.Fatal(err)
	}
	app.SetValue("new", "type", "memory")
	if err := app.Save(); err == nil {
		t.Fatal("the vault of somebody else was replaced")
	}
	if now, _ := os.ReadFile(app.vaultPath); string(now) != string(foreign) {
		t.Fatal("the vault has changed")
	}
}

func TestChangedRemotesAreOpenedAgain(t *testing.T) {
	dir, first, second := t.TempDir(), t.TempDir(), t.TempDir()
	if err := os.WriteFile(filepath.Join(second, "new.txt"), []byte("x"), 0o600); err != nil {
		t.Fatal(err)
	}
	vault := filepath.Join(dir, "vault")
	eng, seed, err := NewEngine(vault, nil, dir)
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = eng.Close() }()
	if err := eng.CreateOrUpdateRemote("files", "alias", map[string]string{"remote": first}, nil); err != nil {
		t.Fatal(err)
	}
	if list, err := eng.List(t.Context(), "files", ""); err != nil || len(list) != 0 {
		t.Fatal(list, err)
	}

	keys, err := pqvault.UnmarshalKeyPairSeed(seed)
	if err != nil {
		t.Fatal(err)
	}
	service, err := NewPQEncryptedStorage(vault, keys)
	if err != nil {
		t.Fatal(err)
	}
	if err := service.Load(); err != nil {
		t.Fatal(err)
	}
	service.SetValue("files", "remote", second)
	if err := service.Save(); err != nil {
		t.Fatal(err)
	}
	if list, err := eng.List(t.Context(), "files", ""); err != nil || len(list) != 1 {
		t.Fatal(list, err)
	}
	if config.Data() != config.Storage(eng.storage) {
		t.Fatal("rclone uses another configuration")
	}
}

func TestImportKeepsTheStorageOfThisDevice(t *testing.T) {
	here := t.TempDir()
	eng, _, err := NewEngine(filepath.Join(t.TempDir(), "vault"), nil, here)
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = eng.Close() }()
	backup := "[local]\ntype = alias\nremote = C:\\Users\\somebody\n\n[enc]\ntype = crypt\nremote = mem:x\npassword = " +
		obscure.MustObscure("p") + "\n\n[mem]\ntype = memory\n"
	for _, merge := range []bool{true, false} {
		if _, err := eng.ImportRcloneConf(backup, merge); err != nil {
			t.Fatal(err)
		}
		if root, _ := eng.storage.GetValue("local", "remote"); root != here {
			t.Fatalf("merge %v: local files are at %q", merge, root)
		}
		if !eng.storage.HasSection("enc") {
			t.Fatal("the other remotes are missing")
		}
	}
}

func TestTopIsBuckets(t *testing.T) {
	eng, _, err := NewEngine("", nil, t.TempDir())
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = eng.Close() }()
	password := obscure.MustObscure("p")
	conf := "[mem]\ntype = memory\n[inside]\ntype = alias\nremote = mem:bucket/x\n" +
		"[enc]\ntype = crypt\nremote = mem:\npassword = " + password + "\n" +
		"[encInside]\ntype = crypt\nremote = mem:bucket\npassword = " + password + "\n"
	if _, err := eng.ImportRcloneConf(conf, true); err != nil {
		t.Fatal(err)
	}
	for remote, want := range map[string]bool{"mem": true, "enc": true, "inside": false, "encInside": false, "local": false} {
		if got, err := eng.TopIsBuckets(t.Context(), remote); err != nil || got != want {
			t.Errorf("%s: %v %v", remote, got, err)
		}
	}
}
