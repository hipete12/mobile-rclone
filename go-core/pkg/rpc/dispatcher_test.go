package rpc

import (
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"path/filepath"
	"strings"
	"testing"

	"github.com/rclone/gofakes3"
	"github.com/rclone/gofakes3/s3mem"
)

func callMustOK[T any](t *testing.T, d *Dispatcher, method string, payload any) T {
	t.Helper()
	var payloadStr string
	if payload != nil {
		b, err := json.Marshal(payload)
		if err != nil {
			t.Fatalf("marshal payload: %v", err)
		}
		payloadStr = string(b)
	}
	raw := d.Dispatch(method, payloadStr)
	var resp Response
	if err := json.Unmarshal([]byte(raw), &resp); err != nil {
		t.Fatalf("unmarshal response for %s: %v (raw=%s)", method, err, raw)
	}
	if !resp.OK {
		t.Fatalf("RPC %s failed: %s", method, resp.Error)
	}
	var out T
	if err := json.Unmarshal(resp.Data, &out); err != nil {
		t.Fatalf("unmarshal data for %s: %v (data=%s)", method, err, string(resp.Data))
	}
	return out
}

func TestRPCFullEndToEndCustomEndpointWorkflow(t *testing.T) {
	backend := s3mem.New()
	if err := backend.CreateBucket(context.Background(), "rpc-bucket"); err != nil {
		t.Fatal(err)
	}
	s3Srv := httptest.NewServer(gofakes3.New(backend).Server())
	defer s3Srv.Close()

	d := NewDispatcher()
	dir := t.TempDir()

	initRes := callMustOK[map[string]any](t, d, "init", map[string]any{
		"vault_path":         filepath.Join(dir, "config.pqvault"),
		"default_local_root": filepath.Join(dir, "local"),
	})
	if initRes["keypair_seed_json"] == "" {
		t.Fatalf("expected generated PQ keypair seed")
	}
	defer func() { _ = d.Dispatch("close", "{}") }()

	// Save custom S3 endpoint remote over RPC.
	callMustOK[map[string]any](t, d, "save_remote", map[string]any{
		"name": "my-minio",
		"type": "s3",
		"params": map[string]string{
			"provider":          "Other",
			"endpoint":          s3Srv.URL,
			"region":            "us-east-1",
			"access_key_id":     "ak",
			"secret_access_key": "sk",
			"force_path_style":  "true",
		},
	})

	// Generate a 256-bit crypt secret over RPC and create a crypt remote wrapping custom S3.
	sec := callMustOK[map[string]any](t, d, "generate_secret", map[string]any{"bits": 256})
	pw := sec["secret"].(string)

	callMustOK[map[string]any](t, d, "setup_crypt", map[string]any{
		"name":                      "encrypted-minio",
		"target_remote":             "my-minio:rpc-bucket/pq-dir",
		"password":                  pw,
		"filename_encryption":       "standard",
		"directory_name_encryption": true,
	})

	// Write text note, read it back, open seekable handle, and register HTTP stream over RPC.
	callMustOK[map[string]any](t, d, "write_text", map[string]any{
		"remote":  "encrypted-minio",
		"path":    "journal.md",
		"content": "Line 1\nLine 2\nHello mobile-rclone!",
	})
	readRes := callMustOK[map[string]string](t, d, "read_text", map[string]any{
		"remote": "encrypted-minio",
		"path":   "journal.md",
	})
	if readRes["content"] != "Line 1\nLine 2\nHello mobile-rclone!" {
		t.Fatalf("unexpected note content: %q", readRes["content"])
	}

	h := callMustOK[map[string]any](t, d, "open_handle", map[string]any{
		"remote": "encrypted-minio",
		"path":   "journal.md",
	})
	handleID := int64(h["handle_id"].(float64))
	chunk, err := d.ReadHandleBytes(handleID, 7, 6)
	if err != nil || string(chunk) != "Line 2" {
		t.Fatalf("ReadHandleBytes: got %q err=%v", string(chunk), err)
	}
	callMustOK[map[string]any](t, d, "close_handle", map[string]any{"handle_id": handleID})

	stream := callMustOK[map[string]any](t, d, "register_stream", map[string]any{
		"remote": "encrypted-minio",
		"path":   "journal.md",
	})
	resp, err := http.Get(stream["url"].(string))
	if err != nil || resp.StatusCode != http.StatusOK {
		t.Fatalf("stream GET failed: resp=%v err=%v", resp, err)
	}
	_ = resp.Body.Close()

	// Query live rclone backend options and validate params over RPC.
	s3Schema := callMustOK[map[string]any](t, d, "backend_options", map[string]any{
		"type":     "s3",
		"provider": "Minio",
	})
	if s3Schema["provider_key"] != "provider" {
		t.Fatalf("expected provider_key=provider for s3, got %v", s3Schema["provider_key"])
	}
	valBad := callMustOK[map[string]any](t, d, "validate_remote", map[string]any{
		"type": "s3",
		"params": map[string]string{
			"provider":         "Minio",
			"force_path_style": "invalid_bool",
			"endpont":          "http://127.0.0.1:9000",
		},
	})
	if valBad["valid"] != false {
		t.Fatalf("expected valid=false for invalid s3 config, got %+v", valBad)
	}

	// Unknown RPC method returns clean JSON error rather than crashing.
	errRaw := d.Dispatch("does_not_exist", "{}")
	var errResp Response
	_ = json.Unmarshal([]byte(errRaw), &errResp)
	if errResp.OK || errResp.Error == "" {
		t.Fatalf("expected error response for unknown method, got %s", errRaw)
	}
}

func TestStartedCallsReturnAtOnceAndReportTheirResults(t *testing.T) {
	d := NewDispatcher()
	const calls = 300
	for i := range calls {
		method := "generate_secret"
		if i%2 == 1 {
			method = "does_not_exist"
		}
		req, _ := json.Marshal(map[string]any{"id": i, "method": method, "payload": `{"bits":128}`})
		if raw := d.Dispatch("start_call", string(req)); !strings.Contains(raw, `"ok":true`) {
			t.Fatal(raw)
		}
	}
	seen := map[uint64]bool{}
	for range calls {
		var env struct {
			OK   bool         `json:"ok"`
			Data finishedCall `json:"data"`
		}
		if err := json.Unmarshal([]byte(d.Dispatch("finished_call", "{}")), &env); err != nil || !env.OK {
			t.Fatal(env, err)
		}
		var res Response
		if err := json.Unmarshal([]byte(env.Data.Response), &res); err != nil {
			t.Fatal(err)
		}
		if res.OK != (env.Data.ID%2 == 0) {
			t.Fatalf("call %d: %s", env.Data.ID, env.Data.Response)
		}
		seen[env.Data.ID] = true
	}
	if len(seen) != calls {
		t.Fatalf("%d of %d results", len(seen), calls)
	}
}
