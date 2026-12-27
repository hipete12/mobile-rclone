// Package oauth implements a local loopback HTTP callback server used for
// in-app OAuth2 authentication (via Android Chrome Custom Tabs) for rclone
// cloud remotes such as Google Drive, OneDrive, and Dropbox.
package oauth

import (
	"context"
	"crypto/rand"
	"encoding/hex"
	"errors"
	"fmt"
	"html"
	"net"
	"net/http"
	"net/url"
	"sync"
	"time"
)

// Result captures the parameters returned by an OAuth2 authorization server.
type Result struct {
	Code             string `json:"code,omitempty"`
	State            string `json:"state,omitempty"`
	Error            string `json:"error,omitempty"`
	ErrorDescription string `json:"error_description,omitempty"`
}

// LoopbackServer listens on 127.0.0.1:<port> (ephemeral if port == 0) and
// waits for a single OAuth2 redirect matching an expected CSRF state token.
type LoopbackServer struct {
	mu       sync.Mutex
	listener net.Listener
	server   *http.Server
	state    string
	resultCh chan Result
	closed   bool
}

// StartLoopback starts a loopback OAuth2 receiver on 127.0.0.1:<port>.
// Pass port = 0 for an ephemeral port, or 53682 for rclone's default redirect URI.
func StartLoopback(port int) (*LoopbackServer, error) {
	stateBytes := make([]byte, 16)
	if _, err := rand.Read(stateBytes); err != nil {
		return nil, fmt.Errorf("oauth: generate state: %w", err)
	}
	state := hex.EncodeToString(stateBytes)

	ln, err := net.Listen("tcp", fmt.Sprintf("127.0.0.1:%d", port))
	if err != nil {
		return nil, fmt.Errorf("oauth: listen 127.0.0.1:%d: %w", port, err)
	}

	s := &LoopbackServer{
		listener: ln,
		state:    state,
		resultCh: make(chan Result, 1),
	}

	mux := http.NewServeMux()
	mux.HandleFunc("/", s.handleCallback)

	s.server = &http.Server{
		Handler:           mux,
		ReadHeaderTimeout: 10 * time.Second,
	}

	go func() {
		_ = s.server.Serve(ln)
	}()

	return s, nil
}

// RedirectURI returns the callback URL to pass as redirect_uri.
func (s *LoopbackServer) RedirectURI() string {
	return "http://" + s.listener.Addr().String() + "/"
}

// State returns the expected CSRF state token for this session.
func (s *LoopbackServer) State() string {
	return s.state
}

// BuildAuthURL constructs a full OAuth2 authorization URL with custom endpoints and scopes.
func (s *LoopbackServer) BuildAuthURL(authEndpoint, clientID, scope string, extraParams map[string]string) (string, error) {
	u, err := url.Parse(authEndpoint)
	if err != nil || u.Scheme == "" || u.Host == "" {
		return "", fmt.Errorf("oauth: invalid auth endpoint %q", authEndpoint)
	}
	q := u.Query()
	q.Set("response_type", "code")
	q.Set("client_id", clientID)
	q.Set("redirect_uri", s.RedirectURI())
	q.Set("state", s.state)
	if scope != "" {
		q.Set("scope", scope)
	}
	for k, v := range extraParams {
		q.Set(k, v)
	}
	u.RawQuery = q.Encode()
	return u.String(), nil
}

// Wait blocks until an OAuth2 callback arrives or ctx is cancelled.
func (s *LoopbackServer) Wait(ctx context.Context) (Result, error) {
	select {
	case res := <-s.resultCh:
		return res, nil
	case <-ctx.Done():
		return Result{}, ctx.Err()
	}
}

// Close stops the loopback server cleanly.
func (s *LoopbackServer) Close() error {
	s.mu.Lock()
	if s.closed {
		s.mu.Unlock()
		return nil
	}
	s.closed = true
	s.mu.Unlock()

	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	err := s.server.Shutdown(ctx)
	if errors.Is(err, http.ErrServerClosed) {
		return nil
	}
	return err
}

func (s *LoopbackServer) handleCallback(w http.ResponseWriter, r *http.Request) {
	q := r.URL.Query()
	gotState := q.Get("state")
	if gotState != s.state {
		http.Error(w, "Invalid OAuth state parameter.", http.StatusBadRequest)
		return
	}

	res := Result{
		Code:             q.Get("code"),
		State:            gotState,
		Error:            q.Get("error"),
		ErrorDescription: q.Get("error_description"),
	}

	select {
	case s.resultCh <- res:
	default:
	}

	w.Header().Set("Content-Type", "text/html; charset=utf-8")
	if res.Error != "" {
		w.WriteHeader(http.StatusOK)
		_, _ = fmt.Fprintf(w, "<!doctype html><html><body><h2>Authorization failed</h2><p>%s: %s</p><p>You may return to mobile-rclone.</p></body></html>",
			html.EscapeString(res.Error), html.EscapeString(res.ErrorDescription))
		return
	}

	w.WriteHeader(http.StatusOK)
	_, _ = fmt.Fprint(w, "<!doctype html><html><body><h2>Connected to mobile-rclone</h2><p>Authorization complete. You may close this tab and return to the app.</p></body></html>")
}
