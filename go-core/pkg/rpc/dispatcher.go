// Package rpc implements the JSON-RPC dispatcher and binary handle reader
// exposed over JNI to the Android Kotlin application.
package rpc

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"sync"
	"time"

	"github.com/hipete12/mobile-rclone/go-core/pkg/engine"
	"github.com/hipete12/mobile-rclone/go-core/pkg/oauth"
	"github.com/hipete12/mobile-rclone/go-core/pkg/pqvault"
)

type Response struct {
	OK    bool            `json:"ok"`
	Data  json.RawMessage `json:"data,omitempty"`
	Error string          `json:"error,omitempty"`
}

// Dispatcher owns the singleton Engine and OAuth loopback session for native bindings.
type Dispatcher struct {
	mu      sync.RWMutex
	eng     *engine.Engine
	oauthMu sync.Mutex
	oauth   *oauth.LoopbackServer
	// Calls made with start_call wait here until finished_call picks up their result.
	finished chan finishedCall
}

type finishedCall struct {
	ID       uint64 `json:"id"`
	Response string `json:"response"`
}

func NewDispatcher() *Dispatcher {
	return &Dispatcher{finished: make(chan finishedCall)}
}

func (d *Dispatcher) getEngine() (*engine.Engine, error) {
	d.mu.RLock()
	defer d.mu.RUnlock()
	if d.eng == nil {
		return nil, errors.New("engine not initialized; call init first")
	}
	return d.eng, nil
}

// ReadHandleBytes reads raw bytes directly from an open seekable handle (used by JNI ByteArray fast-path).
func (d *Dispatcher) ReadHandleBytes(handleID, offset int64, length int) ([]byte, error) {
	eng, err := d.getEngine()
	if err != nil {
		return nil, err
	}
	ctx, cancel := context.WithTimeout(context.Background(), 60*time.Second)
	defer cancel()
	return eng.ReadHandleAt(ctx, handleID, offset, length)
}

// Dispatch executes a named RPC method with JSON input and returns a JSON Response envelope.
func (d *Dispatcher) Dispatch(method, payloadJSON string) (respJSON string) {
	defer func() {
		if r := recover(); r != nil {
			respJSON = marshalErr(fmt.Errorf("panic in %s: %v", method, r))
		}
	}()

	data, err := d.dispatchInner(method, []byte(payloadJSON))
	if err != nil {
		return marshalErr(err)
	}
	raw, err := json.Marshal(data)
	if err != nil {
		return marshalErr(err)
	}
	out, err := json.Marshal(Response{OK: true, Data: raw})
	if err != nil {
		return marshalErr(err)
	}
	return string(out)
}

func marshalErr(err error) string {
	b, _ := json.Marshal(Response{OK: false, Error: err.Error()})
	return string(b)
}

func (d *Dispatcher) dispatchInner(method string, payload []byte) (any, error) {
	ctx := context.Background()

	switch method {
	// start_call returns at once and finished_call waits for the next result of a started call. A
	// thread that waits inside Go is expensive: on Windows, hundreds of them block each other and
	// every other call for seconds to minutes.
	case "start_call":
		var req struct {
			ID      uint64 `json:"id"`
			Method  string `json:"method"`
			Payload string `json:"payload"`
		}
		if err := unmarshalPayload(payload, &req); err != nil {
			return nil, err
		}
		go func() {
			d.finished <- finishedCall{ID: req.ID, Response: d.Dispatch(req.Method, req.Payload)}
		}()
		return map[string]any{"started": true}, nil

	case "finished_call":
		return <-d.finished, nil

	case "init":
		var req struct {
			VaultPath        string `json:"vault_path"`
			KeyPairSeedJSON  string `json:"keypair_seed_json"`
			DefaultLocalRoot string `json:"default_local_root"`
		}
		if err := unmarshalPayload(payload, &req); err != nil {
			return nil, err
		}
		var seedBytes []byte
		if req.KeyPairSeedJSON != "" {
			seedBytes = []byte(req.KeyPairSeedJSON)
		}
		eng, outSeed, err := engine.NewEngine(req.VaultPath, seedBytes, req.DefaultLocalRoot)
		if err != nil {
			return nil, err
		}
		d.mu.Lock()
		old := d.eng
		d.eng = eng
		d.mu.Unlock()
		if old != nil {
			_ = old.Close()
		}
		return map[string]any{
			"keypair_seed_json": string(outSeed),
			"security":          eng.SecurityInfo(),
		}, nil

	case "close":
		d.mu.Lock()
		old := d.eng
		d.eng = nil
		d.mu.Unlock()
		if old != nil {
			return map[string]any{"closed": true}, old.Close()
		}
		return map[string]any{"closed": true}, nil

	case "supported_backends":
		return engine.SupportedBackends(), nil

	case "backend_options":
		var req struct {
			Type     string `json:"type"`
			Provider string `json:"provider"`
		}
		if err := unmarshalPayload(payload, &req); err != nil {
			return nil, err
		}
		return engine.GetBackendSchema(req.Type, req.Provider)

	case "validate_remote":
		var req struct {
			Type   string            `json:"type"`
			Params map[string]string `json:"params"`
		}
		if err := unmarshalPayload(payload, &req); err != nil {
			return nil, err
		}
		return engine.ValidateRemoteParams(req.Type, req.Params)

	case "generate_secret":
		var req struct {
			Bits int `json:"bits"`
		}
		_ = json.Unmarshal(payload, &req)
		if req.Bits == 0 {
			req.Bits = 256
		}
		secret, err := pqvault.GenerateCryptSecret(req.Bits)
		if err != nil {
			return nil, err
		}
		return map[string]any{
			"secret":       secret,
			"bits":         req.Bits,
			"entropy_bits": pqvault.EstimatePasswordEntropyBits(secret),
		}, nil

	case "estimate_entropy":
		var req struct {
			Password string `json:"password"`
		}
		if err := unmarshalPayload(payload, &req); err != nil {
			return nil, err
		}
		bits := pqvault.EstimatePasswordEntropyBits(req.Password)
		return map[string]any{
			"classical_bits": bits,
			"pq_bits":        bits / 2.0,
		}, nil

	case "oauth_start":
		var req struct {
			Port         int               `json:"port"`
			AuthEndpoint string            `json:"auth_endpoint"`
			ClientID     string            `json:"client_id"`
			Scope        string            `json:"scope"`
			ExtraParams  map[string]string `json:"extra_params"`
		}
		if err := unmarshalPayload(payload, &req); err != nil {
			return nil, err
		}
		srv, err := oauth.StartLoopback(req.Port)
		if err != nil {
			return nil, err
		}
		authURL, err := srv.BuildAuthURL(req.AuthEndpoint, req.ClientID, req.Scope, req.ExtraParams)
		if err != nil {
			_ = srv.Close()
			return nil, err
		}
		d.oauthMu.Lock()
		if d.oauth != nil {
			_ = d.oauth.Close()
		}
		d.oauth = srv
		d.oauthMu.Unlock()
		return map[string]any{
			"auth_url":     authURL,
			"redirect_uri": srv.RedirectURI(),
			"state":        srv.State(),
		}, nil

	case "oauth_wait":
		var req struct {
			TimeoutSeconds int `json:"timeout_seconds"`
		}
		_ = json.Unmarshal(payload, &req)
		if req.TimeoutSeconds <= 0 {
			req.TimeoutSeconds = 180
		}
		d.oauthMu.Lock()
		srv := d.oauth
		d.oauthMu.Unlock()
		if srv == nil {
			return nil, errors.New("no active oauth session")
		}
		waitCtx, cancel := context.WithTimeout(ctx, time.Duration(req.TimeoutSeconds)*time.Second)
		defer cancel()
		res, err := srv.Wait(waitCtx)
		_ = srv.Close()
		d.oauthMu.Lock()
		if d.oauth == srv {
			d.oauth = nil
		}
		d.oauthMu.Unlock()
		if err != nil {
			return nil, err
		}
		return res, nil

	case "oauth_close":
		d.oauthMu.Lock()
		srv := d.oauth
		d.oauth = nil
		d.oauthMu.Unlock()
		if srv != nil {
			_ = srv.Close()
		}
		return map[string]any{"closed": true}, nil
	}

	eng, err := d.getEngine()
	if err != nil {
		return nil, err
	}

	switch method {
	case "security_info":
		return eng.SecurityInfo(), nil

	case "list_remotes":
		return eng.ListRemotes(), nil

	case "get_remote_config":
		var req struct {
			Name          string `json:"name"`
			RedactSecrets bool   `json:"redact_secrets"`
		}
		if err := unmarshalPayload(payload, &req); err != nil {
			return nil, err
		}
		return eng.GetRemoteConfig(req.Name, req.RedactSecrets)

	case "save_remote":
		var req struct {
			Name        string            `json:"name"`
			Type        string            `json:"type"`
			Params      map[string]string `json:"params"`
			ObscureKeys []string          `json:"obscure_keys"`
		}
		if err := unmarshalPayload(payload, &req); err != nil {
			return nil, err
		}
		return map[string]any{"saved": true}, eng.CreateOrUpdateRemote(req.Name, req.Type, req.Params, req.ObscureKeys)

	case "setup_crypt":
		var req engine.CryptSetupOptions
		if err := unmarshalPayload(payload, &req); err != nil {
			return nil, err
		}
		return map[string]any{"created": true}, eng.SetupCryptRemote(ctx, req)

	case "delete_remote":
		var req struct {
			Name string `json:"name"`
		}
		if err := unmarshalPayload(payload, &req); err != nil {
			return nil, err
		}
		return map[string]any{"deleted": true}, eng.DeleteRemote(req.Name)

	case "test_remote":
		var req struct {
			Name string `json:"name"`
		}
		if err := unmarshalPayload(payload, &req); err != nil {
			return nil, err
		}
		testCtx, cancel := context.WithTimeout(ctx, 20*time.Second)
		defer cancel()
		return map[string]any{"ok": true}, eng.TestRemoteConnection(testCtx, req.Name)

	case "top_is_buckets":
		var req struct {
			Name string `json:"name"`
		}
		if err := unmarshalPayload(payload, &req); err != nil {
			return nil, err
		}
		buckets, err := eng.TopIsBuckets(ctx, req.Name)
		if err != nil {
			return nil, err
		}
		return map[string]any{"buckets": buckets}, nil

	case "import_conf":
		var req struct {
			Content string `json:"content"`
			Merge   bool   `json:"merge"`
		}
		if err := unmarshalPayload(payload, &req); err != nil {
			return nil, err
		}
		count, err := eng.ImportRcloneConf(req.Content, req.Merge)
		if err != nil {
			return nil, err
		}
		return map[string]any{"imported_count": count}, nil

	case "export_conf":
		content, err := eng.ExportRcloneConf()
		if err != nil {
			return nil, err
		}
		return map[string]any{"content": content}, nil

	case "export_pq_vault":
		var req struct {
			Passphrase string `json:"passphrase"`
		}
		if err := unmarshalPayload(payload, &req); err != nil {
			return nil, err
		}
		vaultB64, err := eng.ExportPQVault(req.Passphrase, nil)
		if err != nil {
			return nil, err
		}
		return map[string]any{"vault_b64": vaultB64}, nil

	case "import_pq_vault":
		var req struct {
			Passphrase string `json:"passphrase"`
			VaultB64   string `json:"vault_b64"`
			Merge      bool   `json:"merge"`
		}
		if err := unmarshalPayload(payload, &req); err != nil {
			return nil, err
		}
		count, err := eng.ImportPQVault(req.Passphrase, req.VaultB64, req.Merge)
		if err != nil {
			return nil, err
		}
		return map[string]any{"imported_count": count}, nil

	case "list":
		var req struct {
			Remote string `json:"remote"`
			Path   string `json:"path"`
		}
		if err := unmarshalPayload(payload, &req); err != nil {
			return nil, err
		}
		return eng.List(ctx, req.Remote, req.Path)

	case "find_folders":
		var req struct {
			Remote string   `json:"remote"`
			Path   string   `json:"path"`
			Name   string   `json:"name"`
			Skip   []string `json:"skip"`
		}
		if err := unmarshalPayload(payload, &req); err != nil {
			return nil, err
		}
		id, err := eng.FindFolders(ctx, req.Remote, req.Path, req.Name, req.Skip)
		return map[string]any{"id": id}, err

	case "found_folders":
		var req struct {
			ID string `json:"id"`
		}
		if err := unmarshalPayload(payload, &req); err != nil {
			return nil, err
		}
		return eng.FoundFolders(req.ID)

	case "stat":
		var req struct {
			Remote string `json:"remote"`
			Path   string `json:"path"`
		}
		if err := unmarshalPayload(payload, &req); err != nil {
			return nil, err
		}
		return eng.Stat(ctx, req.Remote, req.Path)

	case "read_text":
		var req struct {
			Remote   string `json:"remote"`
			Path     string `json:"path"`
			MaxBytes int64  `json:"max_bytes"`
		}
		if err := unmarshalPayload(payload, &req); err != nil {
			return nil, err
		}
		text, err := eng.ReadFileText(ctx, req.Remote, req.Path, req.MaxBytes)
		if err != nil {
			return nil, err
		}
		return map[string]any{"content": text}, nil

	case "write_text":
		var req struct {
			Remote  string `json:"remote"`
			Path    string `json:"path"`
			Content string `json:"content"`
		}
		if err := unmarshalPayload(payload, &req); err != nil {
			return nil, err
		}
		return map[string]any{"written": true}, eng.WriteFileText(ctx, req.Remote, req.Path, req.Content)

	case "mkdir":
		var req struct {
			Remote string `json:"remote"`
			Path   string `json:"path"`
		}
		if err := unmarshalPayload(payload, &req); err != nil {
			return nil, err
		}
		return map[string]any{"created": true}, eng.Mkdir(ctx, req.Remote, req.Path)

	case "delete":
		var req struct {
			Remote string `json:"remote"`
			Path   string `json:"path"`
			IsDir  bool   `json:"is_dir"`
		}
		if err := unmarshalPayload(payload, &req); err != nil {
			return nil, err
		}
		return map[string]any{"deleted": true}, eng.Delete(ctx, req.Remote, req.Path, req.IsDir)

	case "rename":
		var req struct {
			Remote  string `json:"remote"`
			OldPath string `json:"old_path"`
			NewPath string `json:"new_path"`
			IsDir   bool   `json:"is_dir"`
		}
		if err := unmarshalPayload(payload, &req); err != nil {
			return nil, err
		}
		return map[string]any{"renamed": true}, eng.Rename(ctx, req.Remote, req.OldPath, req.NewPath, req.IsDir)

	case "copy":
		var req struct {
			SrcRemote string `json:"src_remote"`
			SrcPath   string `json:"src_path"`
			DstRemote string `json:"dst_remote"`
			DstPath   string `json:"dst_path"`
			IsDir     bool   `json:"is_dir"`
		}
		if err := unmarshalPayload(payload, &req); err != nil {
			return nil, err
		}
		return map[string]any{"copied": true}, eng.Copy(ctx, req.SrcRemote, req.SrcPath, req.DstRemote, req.DstPath, req.IsDir)

	case "move":
		var req struct {
			SrcRemote string `json:"src_remote"`
			SrcPath   string `json:"src_path"`
			DstRemote string `json:"dst_remote"`
			DstPath   string `json:"dst_path"`
			IsDir     bool   `json:"is_dir"`
		}
		if err := unmarshalPayload(payload, &req); err != nil {
			return nil, err
		}
		return map[string]any{"moved": true}, eng.Move(ctx, req.SrcRemote, req.SrcPath, req.DstRemote, req.DstPath, req.IsDir)

	case "download_local":
		var req struct {
			Remote         string `json:"remote"`
			Path           string `json:"path"`
			DestLocalPath  string `json:"dest_local_path"`
			TrackTransfer  bool   `json:"track_transfer"`
			TransferID     string `json:"transfer_id"`
			HiddenFromList bool   `json:"hidden_from_list"`
		}
		if err := unmarshalPayload(payload, &req); err != nil {
			return nil, err
		}
		n, err := eng.DownloadToLocalFileTrackedWithOptions(
			ctx,
			req.Remote,
			req.Path,
			req.DestLocalPath,
			req.TrackTransfer,
			req.TransferID,
			req.HiddenFromList,
		)
		if err != nil {
			return nil, err
		}
		return map[string]any{"bytes": n}, nil

	case "upload_local":
		var req struct {
			LocalPath       string `json:"local_path"`
			Remote          string `json:"remote"`
			Path            string `json:"path"`
			TrackTransfer   bool   `json:"track_transfer"`
			TransferID      string `json:"transfer_id"`
			HiddenFromList  bool   `json:"hidden_from_list"`
			OnlyIfDifferent bool   `json:"only_if_different"`
		}
		if err := unmarshalPayload(payload, &req); err != nil {
			return nil, err
		}
		if req.OnlyIfDifferent {
			differs, err := eng.DiffersFromRemote(ctx, req.LocalPath, req.Remote, req.Path)
			if err != nil {
				return nil, err
			}
			if !differs {
				return map[string]any{"uploaded": false}, nil
			}
		}
		return map[string]any{"uploaded": true}, eng.UploadFromLocalFileTrackedWithOptions(
			ctx,
			req.LocalPath,
			req.Remote,
			req.Path,
			req.TrackTransfer,
			req.TransferID,
			req.HiddenFromList,
		)

	case "register_stream":
		var req struct {
			Remote string `json:"remote"`
			Path   string `json:"path"`
		}
		if err := unmarshalPayload(payload, &req); err != nil {
			return nil, err
		}
		return eng.RegisterStream(ctx, req.Remote, req.Path)

	case "stream_status":
		var req struct {
			Token string `json:"token"`
		}
		if err := unmarshalPayload(payload, &req); err != nil {
			return nil, err
		}
		return eng.StreamStatus(req.Token), nil

	case "revoke_stream":
		var req struct {
			Token string `json:"token"`
		}
		if err := unmarshalPayload(payload, &req); err != nil {
			return nil, err
		}
		eng.RevokeStream(req.Token)
		return map[string]any{"revoked": true}, nil

	case "open_handle":
		var req struct {
			Remote string `json:"remote"`
			Path   string `json:"path"`
		}
		if err := unmarshalPayload(payload, &req); err != nil {
			return nil, err
		}
		return eng.OpenReadHandle(ctx, req.Remote, req.Path)

	case "close_handle":
		var req struct {
			HandleID int64 `json:"handle_id"`
		}
		if err := unmarshalPayload(payload, &req); err != nil {
			return nil, err
		}
		eng.CloseReadHandle(req.HandleID)
		return map[string]any{"closed": true}, nil

	case "start_transfer":
		var req struct {
			Operation string `json:"operation"`
			SrcRemote string `json:"src_remote"`
			SrcPath   string `json:"src_path"`
			DstRemote string `json:"dst_remote"`
			DstPath   string `json:"dst_path"`
			IsDir     bool   `json:"is_dir"`
		}
		if err := unmarshalPayload(payload, &req); err != nil {
			return nil, err
		}
		return eng.StartTransfer(req.Operation, req.SrcRemote, req.SrcPath, req.DstRemote, req.DstPath, req.IsDir)

	case "set_transfer_limits":
		var req struct {
			Uploads   int `json:"uploads"`
			Downloads int `json:"downloads"`
		}
		if err := unmarshalPayload(payload, &req); err != nil {
			return nil, err
		}
		eng.SetTransferLimits(req.Uploads, req.Downloads)
		return map[string]any{"applied": true}, nil

	case "hold_transfers":
		var req struct {
			Scope engine.HoldScope `json:"scope"`
		}
		if err := unmarshalPayload(payload, &req); err != nil {
			return nil, err
		}
		if err := eng.HoldTransfers(req.Scope); err != nil {
			return nil, err
		}
		return map[string]any{"applied": true}, nil

	case "get_transfer":
		var req struct {
			ID string `json:"id"`
		}
		if err := unmarshalPayload(payload, &req); err != nil {
			return nil, err
		}
		job, ok := eng.GetTransfer(req.ID)
		if !ok {
			return nil, fmt.Errorf("transfer %q not found", req.ID)
		}
		return job, nil

	case "list_transfers":
		return eng.ListTransfers(), nil

	case "cancel_transfer":
		var req struct {
			ID string `json:"id"`
		}
		if err := unmarshalPayload(payload, &req); err != nil {
			return nil, err
		}
		return map[string]any{"cancelled": eng.CancelTransfer(req.ID)}, nil

	case "clear_finished_transfers":
		eng.ClearFinishedTransfers()
		return map[string]any{"cleared": true}, nil

	default:
		return nil, fmt.Errorf("unknown rpc method %q", method)
	}
}

func unmarshalPayload(payload []byte, dst any) error {
	if len(payload) == 0 {
		return nil
	}
	if err := json.Unmarshal(payload, dst); err != nil {
		return fmt.Errorf("invalid JSON payload: %w", err)
	}
	return nil
}
