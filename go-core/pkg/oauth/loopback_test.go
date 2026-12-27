package oauth

import (
	"context"
	"net/http"
	"net/url"
	"strings"
	"testing"
	"time"
)

func TestLoopbackSuccessAndStateValidation(t *testing.T) {
	srv, err := StartLoopback(0)
	if err != nil {
		t.Fatalf("StartLoopback: %v", err)
	}
	defer func() { _ = srv.Close() }()

	authURL, err := srv.BuildAuthURL(
		"https://auth.custom.example/oauth2/authorize",
		"custom-client-123",
		"files.readwrite offline_access",
		map[string]string{"access_type": "offline", "prompt": "consent"},
	)
	if err != nil {
		t.Fatalf("BuildAuthURL: %v", err)
	}
	parsed, err := url.Parse(authURL)
	if err != nil {
		t.Fatalf("parse authURL: %v", err)
	}
	if parsed.Query().Get("state") != srv.State() {
		t.Fatalf("state mismatch in authURL")
	}
	if parsed.Query().Get("redirect_uri") != srv.RedirectURI() {
		t.Fatalf("redirect_uri mismatch in authURL")
	}

	// Wrong state should return 400 and NOT unblock Wait().
	badResp, err := http.Get(srv.RedirectURI() + "?code=abc&state=wrong-state")
	if err != nil {
		t.Fatalf("GET bad state: %v", err)
	}
	_ = badResp.Body.Close()
	if badResp.StatusCode != http.StatusBadRequest {
		t.Fatalf("expected 400 for mismatched state, got %d", badResp.StatusCode)
	}

	// Valid callback unblocks Wait().
	go func() {
		resp, err := http.Get(srv.RedirectURI() + "?code=test-auth-code-99&state=" + srv.State())
		if err == nil {
			_ = resp.Body.Close()
		}
	}()

	ctx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
	defer cancel()
	res, err := srv.Wait(ctx)
	if err != nil {
		t.Fatalf("Wait: %v", err)
	}
	if res.Code != "test-auth-code-99" || res.Error != "" {
		t.Fatalf("unexpected result: %+v", res)
	}
}

func TestLoopbackOAuthErrorResponse(t *testing.T) {
	srv, err := StartLoopback(0)
	if err != nil {
		t.Fatalf("StartLoopback: %v", err)
	}
	defer func() { _ = srv.Close() }()

	go func() {
		resp, err := http.Get(srv.RedirectURI() + "?error=access_denied&error_description=user+cancelled&state=" + srv.State())
		if err == nil {
			_ = resp.Body.Close()
		}
	}()

	ctx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
	defer cancel()
	res, err := srv.Wait(ctx)
	if err != nil {
		t.Fatalf("Wait: %v", err)
	}
	if res.Error != "access_denied" || !strings.Contains(res.ErrorDescription, "cancelled") {
		t.Fatalf("unexpected error result: %+v", res)
	}
}
