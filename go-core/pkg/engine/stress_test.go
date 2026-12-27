package engine

import (
	"bytes"
	"context"
	"fmt"
	"io"
	"net/http"
	"path/filepath"
	"sync"
	"testing"

	"github.com/hipete12/mobile-rclone/go-core/pkg/pqvault"
)

func TestConcurrentRangeStreamingAndUnicodeAcrossCustomEndpoints(t *testing.T) {
	ctx := context.Background()
	s3Srv := startFakeS3Server(t, "unicode-bucket")
	davSrv := startFakeWebDAVServer(t, "u-user", "u-pass")

	dir := t.TempDir()
	eng, _, err := NewEngine(filepath.Join(dir, "vault.pq"), nil, filepath.Join(dir, "local"))
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = eng.Close() }()

	if err := eng.CreateOrUpdateRemote("s3-custom", "s3", map[string]string{
		"provider":          "Other",
		"endpoint":          s3Srv.URL,
		"region":            "us-east-1",
		"access_key_id":     "k",
		"secret_access_key": "s",
		"force_path_style":  "true",
	}, nil); err != nil {
		t.Fatal(err)
	}
	if err := eng.CreateOrUpdateRemote("dav-custom", "webdav", map[string]string{
		"url":    davSrv.URL + "/dav/",
		"vendor": "other",
		"user":   "u-user",
		"pass":   "u-pass",
	}, []string{"pass"}); err != nil {
		t.Fatal(err)
	}

	pw, _ := pqvault.GenerateCryptSecret(256)
	if err := eng.SetupCryptRemote(ctx, CryptSetupOptions{
		Name:                    "s3-enc",
		TargetRemote:            "s3-custom:unicode-bucket/enc",
		Password:                pw,
		FilenameEncryption:      "standard",
		DirectoryNameEncryption: true,
	}); err != nil {
		t.Fatal(err)
	}

	// Test Unicode + spaces + special characters in filenames across crypt -> webdav -> local.
	unicodeName := "docs/日本語 & spaces (2026).md"
	unicodeBody := "Hello 世界 — encrypted across custom S3 and WebDAV!"
	if err := eng.WriteFileText(ctx, "s3-enc", unicodeName, unicodeBody); err != nil {
		t.Fatalf("write unicode file: %v", err)
	}
	if err := eng.Copy(ctx, "s3-enc", unicodeName, "dav-custom", unicodeName, false); err != nil {
		t.Fatalf("copy unicode s3-enc -> dav-custom: %v", err)
	}
	gotUnicode, err := eng.ReadFileText(ctx, "dav-custom", unicodeName, 0)
	if err != nil || gotUnicode != unicodeBody {
		t.Fatalf("read unicode from dav-custom: got=%q err=%v", gotUnicode, err)
	}

	// Concurrent 8-way HTTP Byte-Range streaming against encrypted S3 media file.
	media := deterministicPayload(1024 * 1024)
	if err := eng.WriteFileBytes(ctx, "s3-enc", "media/My Movie #1.mp4", media); err != nil {
		t.Fatal(err)
	}
	reg, err := eng.RegisterStream(ctx, "s3-enc", "media/My Movie #1.mp4")
	if err != nil {
		t.Fatal(err)
	}

	var wg sync.WaitGroup
	errCh := make(chan error, 8)
	for i := 0; i < 8; i++ {
		wg.Add(1)
		go func(idx int) {
			defer wg.Done()
			start := int64(idx * 100_000)
			end := start + 65_535
			req, _ := http.NewRequest(http.MethodGet, reg.URL, nil)
			req.Header.Set("Range", fmt.Sprintf("bytes=%d-%d", start, end))
			resp, err := http.DefaultClient.Do(req)
			if err != nil {
				errCh <- fmt.Errorf("worker %d GET: %w", idx, err)
				return
			}
			body, err := io.ReadAll(resp.Body)
			_ = resp.Body.Close()
			if err != nil {
				errCh <- fmt.Errorf("worker %d read: %w", idx, err)
				return
			}
			if resp.StatusCode != http.StatusPartialContent {
				errCh <- fmt.Errorf("worker %d status=%d", idx, resp.StatusCode)
				return
			}
			if !bytes.Equal(body, media[start:end+1]) {
				errCh <- fmt.Errorf("worker %d payload mismatch", idx)
				return
			}
		}(i)
	}
	wg.Wait()
	close(errCh)
	for err := range errCh {
		t.Fatal(err)
	}
}
