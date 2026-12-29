package engine

import (
	"context"
	"os"
	"path/filepath"
	"testing"
	"time"
)

func TestDiffersFromRemote(t *testing.T) {
	dir := t.TempDir()
	root := filepath.Join(dir, "root")
	for _, d := range []string{root, filepath.Join(dir, "src")} {
		if err := os.MkdirAll(d, 0o755); err != nil {
			t.Fatal(err)
		}
	}
	eng, _, err := NewEngine(filepath.Join(dir, "vault.pq"), nil, root)
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = eng.Close() }()
	ctx := context.Background()
	if err := eng.SetupCryptRemote(ctx, CryptSetupOptions{
		Name: "vault", TargetRemote: "local:enc", Password: "correct horse battery staple",
	}); err != nil {
		t.Fatal(err)
	}

	src := filepath.Join(dir, "src", "a.txt")
	old := time.Now().Add(-48 * time.Hour).Truncate(time.Second)
	write := func(text string, mod time.Time) {
		t.Helper()
		if err := os.WriteFile(src, []byte(text), 0o600); err != nil {
			t.Fatal(err)
		}
		if err := os.Chtimes(src, mod, mod); err != nil {
			t.Fatal(err)
		}
	}
	check := func(what, remote string, want bool) {
		t.Helper()
		got, err := eng.DiffersFromRemote(ctx, src, remote, "sub/a.txt")
		if err != nil || got != want {
			t.Errorf("%s on %s: differs = %v, %v; want %v", what, remote, got, err, want)
		}
	}

	// "local" has checksums, "vault" (crypt) has none.
	for _, remote := range []string{"local", "vault"} {
		write("one", old)
		check("missing file and folder", remote, true)
		if err := eng.UploadFromLocalFile(ctx, src, remote, "sub/a.txt"); err != nil {
			t.Fatal(err)
		}
		check("just uploaded", remote, false)
		write("longer", old)
		check("other size", remote, true)
		write("two", old.Add(time.Hour))
		check("same size, other content", remote, true)
		write("one", old.Add(time.Hour))
		// Same content with a new date: only a checksum can tell.
		check("same content, other date", remote, remote == "vault")
		if got, err := eng.ReadFileText(ctx, remote, "sub/a.txt", 100); err != nil || got != "one" {
			t.Errorf("comparing changed the remote file: %q %v", got, err)
		}
	}
	if _, err := eng.DiffersFromRemote(ctx, src, "no-such-remote", "a.txt"); err == nil {
		t.Error("an unreachable remote must be an error, not a difference")
	}
}
