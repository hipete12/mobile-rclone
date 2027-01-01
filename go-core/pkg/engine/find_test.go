package engine

import (
	"context"
	"path/filepath"
	"slices"
	"testing"
	"time"
)

func TestFindFolders(t *testing.T) {
	dir := t.TempDir()
	eng, _, err := NewEngine(filepath.Join(dir, "vault.pq"), nil, filepath.Join(dir, "local"))
	if err != nil {
		t.Fatal(err)
	}
	defer eng.Close()
	ctx := context.Background()
	for name, params := range map[string]map[string]string{
		"findmem": {}, "findcrypt": {"remote": "findmem:secret", "password": "a long enough one"},
	} {
		kind, hidden := "memory", []string(nil)
		if name == "findcrypt" {
			kind, hidden = "crypt", []string{"password"}
		}
		if err := eng.CreateOrUpdateRemote(name, kind, params, hidden); err != nil {
			t.Fatal(err)
		}
	}
	files := []string{
		"b/.tags.csv", "b/a.jpg", "b/夏日 旅行/deep/.tags.csv", "b/plain/x.jpg", "b/.img/.tags.csv",
		"b/only/folders/in/it.jpg", "bb/.tags.csv", "b/x.tags.csv",
	}
	find := func(remote, path string) FolderSearchStatus {
		t.Helper()
		id, err := eng.FindFolders(ctx, remote, path, ".tags.csv", []string{".img"})
		if err != nil || id == "" {
			t.Fatalf("%s: %q %v", remote, id, err)
		}
		for range 500 {
			status, err := eng.FoundFolders(id)
			if err != nil {
				t.Fatal(err)
			}
			if status.Done {
				if _, err := eng.FoundFolders(id); err == nil {
					t.Fatal("the answer is given once")
				}
				return status
			}
			time.Sleep(10 * time.Millisecond)
		}
		t.Fatal("takes too long")
		return FolderSearchStatus{}
	}
	for _, remote := range []string{"findmem", "findcrypt"} {
		for _, file := range files {
			if err := eng.WriteFileText(ctx, remote, file, "file,x\n"); err != nil {
				t.Fatal(err)
			}
		}
		got := find(remote, "b/")
		if want := []string{"b", "b/夏日 旅行/deep"}; !slices.Equal(got.Folders, want) {
			t.Fatalf("%s: %q", remote, got.Folders)
		}
		// b, 夏日 旅行, deep, plain, only, folders, in
		if got.FoldersSeen != 7 {
			t.Fatalf("%s: %d folders", remote, got.FoldersSeen)
		}
		if got := find(remote, "b/plain"); len(got.Folders) != 0 || got.FoldersSeen != 1 {
			t.Fatalf("%s: %+v", remote, got)
		}
	}
	if got := find("findcrypt", ""); !slices.Equal(got.Folders, []string{"b", "b/夏日 旅行/deep", "bb"}) {
		t.Fatalf("%q", got.Folders)
	}

	// A folder on this device has to be read one by one.
	if id, err := eng.FindFolders(ctx, DefaultLocalRemoteName, "", ".tags.csv", nil); id != "" || err != nil {
		t.Fatalf("%q %v", id, err)
	}
	if _, err := eng.FoundFolders("nothing"); err == nil {
		t.Fatal("unknown search")
	}
}
