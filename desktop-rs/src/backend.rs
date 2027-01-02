use crate::models::{
    BackendSchema, BackendTemplate, CryptSetupRequest, EntropyEstimate, FileEntry, GeneratedSecret,
    HandleInfo, InitResult, OAuthStartResult, OAuthWaitResult, RemoteInfo, SecuritySummary,
    StreamRegistration, StreamStatus, TransferJob, ValidationResult,
};
use crate::helpers::{APP_DIR_NAME, MEDIA_CACHE_DIR_NAME};
use async_trait::async_trait;
#[cfg(not(feature = "static-bridge"))]
use libloading::{Library, Symbol};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::ffi::{c_char, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use thiserror::Error;
use tokio::sync::oneshot;

#[derive(Debug, Error)]
pub enum BackendError {
    #[error("Failed to load rclone bridge library: {0}")]
    LibraryLoad(String),
    #[error("FFI error: {0}")]
    Ffi(String),
    #[error("Serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    Remote(String),
}

pub type BackendResult<T> = Result<T, BackendError>;

#[derive(Debug, Deserialize)]
struct RpcEnvelope {
    ok: bool,
    #[serde(default)]
    data: Option<Value>,
    #[serde(default)]
    error: Option<String>,
}

/// High-level asynchronous interface to the embedded Go rclone core.
/// Abstracted as a trait so all desktop controllers, `.img` media cache sync,
/// thumbnail caching, and UI flows can be tested against both mocks and the real Go FFI bridge.
#[async_trait]
pub trait RcloneBackend: Send + Sync {
    async fn init(
        &self,
        vault_path: &str,
        keypair_seed_json: &str,
        default_local_root: &str,
    ) -> BackendResult<InitResult>;
    async fn security_info(&self) -> BackendResult<SecuritySummary>;
    async fn supported_backends(&self) -> BackendResult<Vec<BackendTemplate>>;
    async fn backend_options(&self, r#type: &str, provider: &str) -> BackendResult<BackendSchema>;
    async fn validate_remote(
        &self,
        r#type: &str,
        params: &BTreeMap<String, String>,
    ) -> BackendResult<ValidationResult>;

    async fn list_remotes(&self) -> BackendResult<Vec<RemoteInfo>>;
    async fn get_remote_config(
        &self,
        name: &str,
        redact_secrets: bool,
    ) -> BackendResult<BTreeMap<String, String>>;
    async fn save_remote(
        &self,
        name: &str,
        r#type: &str,
        params: &BTreeMap<String, String>,
        obscure_keys: &[String],
    ) -> BackendResult<()>;
    async fn setup_crypt(&self, request: &CryptSetupRequest) -> BackendResult<()>;
    async fn delete_remote(&self, name: &str) -> BackendResult<()>;
    async fn test_remote(&self, name: &str) -> BackendResult<()>;
    /// Whether the folders at the top of the remote are buckets, where no file can be.
    async fn top_is_buckets(&self, _name: &str) -> BackendResult<bool> {
        Ok(false)
    }

    async fn import_conf(&self, content: &str, merge: bool) -> BackendResult<usize>;
    async fn export_conf(&self) -> BackendResult<String>;
    async fn export_pq_vault(&self, passphrase: &str) -> BackendResult<String>;
    async fn import_pq_vault(
        &self,
        passphrase: &str,
        vault_b64: &str,
        merge: bool,
    ) -> BackendResult<usize>;

    async fn list(&self, remote: &str, path: &str) -> BackendResult<Vec<FileEntry>>;

    /// All folders at and below `path` that have a file called `name`, found without listing them
    /// one by one. `None` when the storage can't do that. `seen` is how many folders it has told
    /// about so far. Folders of the app itself are left out.
    async fn find_folders(
        &self,
        _remote: &str,
        _path: &str,
        _name: &str,
        _seen: &AtomicUsize,
    ) -> BackendResult<Option<Vec<String>>> {
        Ok(None)
    }
    async fn stat(&self, remote: &str, path: &str) -> BackendResult<FileEntry>;
    async fn read_text(&self, remote: &str, path: &str, max_bytes: i64) -> BackendResult<String>;
    async fn write_text(&self, remote: &str, path: &str, content: &str) -> BackendResult<()>;
    async fn mkdir(&self, remote: &str, path: &str) -> BackendResult<()>;
    async fn delete(&self, remote: &str, path: &str, is_dir: bool) -> BackendResult<()>;
    async fn rename(
        &self,
        remote: &str,
        old_path: &str,
        new_path: &str,
        is_dir: bool,
    ) -> BackendResult<()>;
    async fn copy(
        &self,
        src_remote: &str,
        src_path: &str,
        dst_remote: &str,
        dst_path: &str,
        is_dir: bool,
    ) -> BackendResult<()>;
    async fn move_item(
        &self,
        src_remote: &str,
        src_path: &str,
        dst_remote: &str,
        dst_path: &str,
        is_dir: bool,
    ) -> BackendResult<()>;
    async fn download_local(
        &self,
        remote: &str,
        path: &str,
        dest_local_path: &str,
    ) -> BackendResult<i64>;
    async fn download_local_tracked(
        &self,
        remote: &str,
        path: &str,
        dest_local_path: &str,
    ) -> BackendResult<i64> {
        self.download_local(remote, path, dest_local_path).await
    }
    async fn download_local_tracked_with_id(
        &self,
        remote: &str,
        path: &str,
        dest_local_path: &str,
        _transfer_id: &str,
        _hidden_from_list: bool,
    ) -> BackendResult<i64> {
        self.download_local_tracked(remote, path, dest_local_path).await
    }
    async fn upload_local(&self, local_path: &str, remote: &str, path: &str) -> BackendResult<()>;
    async fn upload_local_tracked(
        &self,
        local_path: &str,
        remote: &str,
        path: &str,
    ) -> BackendResult<()> {
        self.upload_local(local_path, remote, path).await
    }
    async fn upload_local_tracked_with_id(
        &self,
        local_path: &str,
        remote: &str,
        path: &str,
        _transfer_id: &str,
        _hidden_from_list: bool,
    ) -> BackendResult<()> {
        self.upload_local_tracked(local_path, remote, path).await
    }

    async fn register_stream(&self, remote: &str, path: &str) -> BackendResult<StreamRegistration>;
    async fn revoke_stream(&self, token: &str) -> BackendResult<()>;
    /// Whether a player still uses the stream.
    async fn stream_status(&self, _token: &str) -> BackendResult<StreamStatus> {
        Ok(StreamStatus { known: true, ..Default::default() })
    }

    async fn open_handle(&self, remote: &str, path: &str) -> BackendResult<HandleInfo>;
    fn read_handle_bytes_sync(
        &self,
        handle_id: i64,
        offset: i64,
        length: i32,
    ) -> BackendResult<Vec<u8>>;
    async fn close_handle(&self, handle_id: i64) -> BackendResult<()>;

    async fn start_transfer(
        &self,
        operation: &str,
        src_remote: &str,
        src_path: &str,
        dst_remote: &str,
        dst_path: &str,
        is_dir: bool,
    ) -> BackendResult<TransferJob>;
    /// Like `upload_local_tracked_with_id`, but skips a file that is the same on the remote.
    /// Returns whether it was uploaded.
    async fn upload_if_different_with_id(
        &self,
        local_path: &str,
        remote: &str,
        path: &str,
        transfer_id: &str,
        hidden_from_list: bool,
    ) -> BackendResult<bool> {
        self.upload_local_tracked_with_id(local_path, remote, path, transfer_id, hidden_from_list)
            .await
            .map(|_| true)
    }

    /// Caps how many files upload and download at once, counted over all tracked transfers.
    async fn set_transfer_limits(&self, _uploads: usize, _downloads: usize) -> BackendResult<()> {
        Ok(())
    }
    /// Copies and moves of the engine wait until this is called with `false`. Files that are
    /// transferred one by one are not held.
    async fn hold_transfers(&self, _hold: bool) -> BackendResult<()> {
        Ok(())
    }
    async fn get_transfer(&self, id: &str) -> BackendResult<TransferJob>;
    async fn list_transfers(&self) -> BackendResult<Vec<TransferJob>>;
    async fn cancel_transfer(&self, id: &str) -> BackendResult<bool>;
    async fn clear_finished_transfers(&self) -> BackendResult<()>;

    async fn generate_secret(&self, bits: i32) -> BackendResult<GeneratedSecret>;
    async fn estimate_entropy(&self, password: &str) -> BackendResult<EntropyEstimate>;

    async fn oauth_start(
        &self,
        port: i32,
        auth_endpoint: &str,
        client_id: &str,
        scope: &str,
        extra_params: &BTreeMap<String, String>,
    ) -> BackendResult<OAuthStartResult>;
    async fn oauth_wait(&self, timeout_seconds: i32) -> BackendResult<OAuthWaitResult>;
    async fn oauth_close(&self) -> BackendResult<()>;
}

type GoCallJsonFn = unsafe extern "C" fn(*const c_char, *const c_char) -> *mut c_char;
type GoReadHandleBytesFn = unsafe extern "C" fn(i64, i64, i32, *mut i32) -> *mut c_void;
type GoFreeFn = unsafe extern "C" fn(*mut c_void);

/// The Go core when it is a part of this program.
#[cfg(feature = "static-bridge")]
mod built_in {
    use std::ffi::{c_char, c_void};

    extern "C" {
        pub fn GoCallJson(method: *const c_char, payload: *const c_char) -> *mut c_char;
        pub fn GoReadHandleBytes(id: i64, offset: i64, length: i32, read: *mut i32) -> *mut c_void;
        pub fn GoFree(ptr: *mut c_void);
    }
}

struct NativeBridge {
    call_json: GoCallJsonFn,
    read_handle_bytes: GoReadHandleBytesFn,
    free_ptr: GoFreeFn,
    started: StartedCalls,
}

// Safety: The Go c-shared runtime and rpc.Dispatcher are fully thread-safe.
unsafe impl Send for NativeBridge {}
unsafe impl Sync for NativeBridge {}

static LOADED_BRIDGE: std::sync::OnceLock<Arc<NativeBridge>> = std::sync::OnceLock::new();

impl NativeBridge {
    fn load(explicit_path: Option<&Path>) -> BackendResult<Arc<Self>> {
        if let Some(existing) = LOADED_BRIDGE.get() {
            return Ok(Arc::clone(existing));
        }
        #[cfg(feature = "static-bridge")]
        {
            let _ = explicit_path;
            let bridge = Arc::new(Self {
                call_json: built_in::GoCallJson,
                read_handle_bytes: built_in::GoReadHandleBytes,
                free_ptr: built_in::GoFree,
                started: StartedCalls::default(),
            });
            return Ok(Arc::clone(LOADED_BRIDGE.get_or_init(|| bridge)));
        }
        #[cfg(not(feature = "static-bridge"))]
        Self::load_library(explicit_path)
    }

    #[cfg(not(feature = "static-bridge"))]
    fn load_library(explicit_path: Option<&Path>) -> BackendResult<Arc<Self>> {
        let candidates = resolve_library_candidates(explicit_path);
        let mut last_err = String::from("No bridge library candidates found");
        for path in &candidates {
            if !path.exists() {
                continue;
            }
            match unsafe { Library::new(path) } {
                Ok(lib) => {
                    let (call_json, read_handle_bytes, free_ptr) = unsafe {
                        let call_sym: Symbol<GoCallJsonFn> = lib
                            .get(b"GoCallJson\0")
                            .map_err(|e| BackendError::LibraryLoad(e.to_string()))?;
                        let read_sym: Symbol<GoReadHandleBytesFn> = lib
                            .get(b"GoReadHandleBytes\0")
                            .map_err(|e| BackendError::LibraryLoad(e.to_string()))?;
                        let free_sym: Symbol<GoFreeFn> = lib
                            .get(b"GoFree\0")
                            .map_err(|e| BackendError::LibraryLoad(e.to_string()))?;
                        (*call_sym, *read_sym, *free_sym)
                    };
                    // IMPORTANT: A Go c-shared runtime spawns background GC/sysmon/netpoller
                    // OS threads and cannot be safely unloaded via FreeLibrary/dlclose
                    // (which causes STATUS_ACCESS_VIOLATION 0xc0000005 on Windows).
                    // Pin the library handle for the lifetime of the process.
                    std::mem::forget(lib);
                    let bridge = Arc::new(Self {
                        call_json,
                        read_handle_bytes,
                        free_ptr,
                        started: StartedCalls::default(),
                    });
                    let _ = LOADED_BRIDGE.set(Arc::clone(&bridge));
                    return Ok(LOADED_BRIDGE.get().cloned().unwrap_or(bridge));
                }
                Err(e) => {
                    last_err = format!("{}: {}", path.display(), e);
                }
            }
        }
        Err(BackendError::LibraryLoad(format!(
            "{} (searched: {:?})",
            last_err, candidates
        )))
    }

    fn dispatch_raw(&self, method: &str, payload_json: &str) -> BackendResult<String> {
        let c_method = CString::new(method).map_err(|e| BackendError::Ffi(e.to_string()))?;
        let c_payload = CString::new(payload_json).map_err(|e| BackendError::Ffi(e.to_string()))?;
        let ptr = unsafe { (self.call_json)(c_method.as_ptr(), c_payload.as_ptr()) };
        if ptr.is_null() {
            return Err(BackendError::Ffi(format!(
                "null response pointer from {}",
                method
            )));
        }
        let result = unsafe { CStr::from_ptr(ptr).to_string_lossy().into_owned() };
        unsafe { (self.free_ptr)(ptr as *mut c_void) };
        Ok(result)
    }

    fn read_handle_sync(&self, handle_id: i64, offset: i64, length: i32) -> BackendResult<Vec<u8>> {
        let mut out_len: i32 = 0;
        let ptr = unsafe { (self.read_handle_bytes)(handle_id, offset, length, &mut out_len) };
        if out_len < 0 {
            return Err(BackendError::Remote(format!(
                "Failed to read handle {} at offset {}",
                handle_id, offset
            )));
        }
        if out_len == 0 || ptr.is_null() {
            return Ok(Vec::new());
        }
        let slice = unsafe { std::slice::from_raw_parts(ptr as *const u8, out_len as usize) };
        let data = slice.to_vec();
        unsafe { (self.free_ptr)(ptr) };
        Ok(data)
    }
}

pub fn bridge_library_filename() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "rclonebridge.dll"
    }
    #[cfg(target_os = "macos")]
    {
        "librclonebridge.dylib"
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        "librclonebridge.so"
    }
}

pub fn resolve_library_candidates(explicit_path: Option<&Path>) -> Vec<PathBuf> {
    let lib_name = bridge_library_filename();
    let mut paths = Vec::new();
    if let Some(p) = explicit_path {
        paths.push(p.to_path_buf());
    }
    if let Ok(env_path) = std::env::var("MOBILE_RCLONE_BRIDGE_LIB") {
        if !env_path.trim().is_empty() {
            paths.push(PathBuf::from(env_path));
        }
    }
    if let Ok(appdir) = std::env::var("APPDIR") {
        paths.push(PathBuf::from(&appdir).join("usr/lib").join(lib_name));
        paths.push(PathBuf::from(&appdir).join("usr/bin").join(lib_name));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            paths.push(dir.join(lib_name));
            paths.push(dir.join("../lib").join(lib_name));
            paths.push(dir.join("native").join(lib_name));
            paths.push(dir.join("../../native").join(lib_name));
            paths.push(dir.join("../../../native").join(lib_name));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        paths.push(cwd.join("native").join(lib_name));
        paths.push(cwd.join("desktop-rs/native").join(lib_name));
    }
    paths.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("native").join(lib_name));
    paths
}

/// Results of calls that were started and not waited for on a thread of their own.
#[derive(Default)]
struct StartedCalls {
    next_id: AtomicU64,
    waiting: Mutex<HashMap<u64, oneshot::Sender<String>>>,
    collector: std::sync::Once,
}

#[derive(Deserialize)]
struct FinishedCall {
    id: u64,
    response: String,
}

impl NativeBridge {
    /// For calls that last as long as a file transfer. Only one thread waits for all of them, so any
    /// number of transfers leaves the app free to browse and to cancel.
    async fn dispatch_started(self: Arc<Self>, method: &str, payload_json: &str) -> BackendResult<String> {
        let calls = &self.started;
        calls.collector.call_once(|| {
            let bridge = Arc::clone(&self);
            std::thread::spawn(move || bridge.collect_results());
        });
        let id = calls.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        calls.waiting.lock().unwrap().insert(id, tx);
        let request = json!({ "id": id, "method": method, "payload": payload_json });
        let started = self.dispatch_raw("start_call", &request.to_string()).and_then(|raw| open_envelope("start_call", &raw));
        if let Err(err) = started {
            calls.waiting.lock().unwrap().remove(&id);
            return Err(err);
        }
        rx.await.map_err(|_| BackendError::Ffi(format!("{method} stopped unexpectedly")))
    }

    fn collect_results(&self) {
        loop {
            let next = self
                .dispatch_raw("finished_call", "{}")
                .and_then(|raw| open_envelope("finished_call", &raw))
                .and_then(|data| Ok(serde_json::from_value::<FinishedCall>(data)?));
            match next {
                Ok(done) => {
                    let waiting = self.started.waiting.lock().unwrap().remove(&done.id);
                    if let Some(tx) = waiting {
                        let _ = tx.send(done.response);
                    }
                }
                Err(err) => {
                    eprintln!("[backend] lost the result of a call: {err}");
                    std::thread::sleep(std::time::Duration::from_secs(1));
                }
            }
        }
    }
}

fn open_envelope(method: &str, raw: &str) -> BackendResult<Value> {
    let env: RpcEnvelope = serde_json::from_str(raw)?;
    if !env.ok {
        let error = env.error.unwrap_or_else(|| format!("Unknown error in {}", method));
        return Err(BackendError::Remote(error));
    }
    Ok(env.data.unwrap_or(Value::Object(Default::default())))
}

#[derive(Clone)]
pub struct FfiRcloneBackend {
    bridge: Arc<NativeBridge>,
}

impl FfiRcloneBackend {
    pub fn load(explicit_path: Option<&Path>) -> BackendResult<Self> {
        Ok(Self {
            bridge: NativeBridge::load(explicit_path)?,
        })
    }

    async fn call_raw(&self, method: &str, payload: Value) -> BackendResult<Value> {
        let bridge = Arc::clone(&self.bridge);
        let method_owned = method.to_string();
        let payload_str = serde_json::to_string(&payload)?;
        let raw = if matches!(method, "download_local" | "upload_local") {
            bridge.dispatch_started(method, &payload_str).await?
        } else {
            tokio::task::spawn_blocking(move || bridge.dispatch_raw(&method_owned, &payload_str))
                .await
                .map_err(|e| BackendError::Ffi(format!("blocking task join error: {}", e)))??
        };
        open_envelope(method, &raw)
    }

    async fn call<T: DeserializeOwned>(&self, method: &str, payload: Value) -> BackendResult<T> {
        let val = self.call_raw(method, payload).await?;
        Ok(serde_json::from_value(val)?)
    }
}

/// How far a search for folders is.
#[derive(Deserialize)]
struct FolderSearchStatus {
    folders_seen: usize,
    done: bool,
    folders: Vec<String>,
}

#[async_trait]
impl RcloneBackend for FfiRcloneBackend {
    async fn init(
        &self,
        vault_path: &str,
        keypair_seed_json: &str,
        default_local_root: &str,
    ) -> BackendResult<InitResult> {
        self.call(
            "init",
            json!({
                "vault_path": vault_path,
                "keypair_seed_json": keypair_seed_json,
                "default_local_root": default_local_root
            }),
        )
        .await
    }

    async fn security_info(&self) -> BackendResult<SecuritySummary> {
        self.call("security_info", json!({})).await
    }

    async fn supported_backends(&self) -> BackendResult<Vec<BackendTemplate>> {
        self.call("supported_backends", json!({})).await
    }

    async fn backend_options(&self, r#type: &str, provider: &str) -> BackendResult<BackendSchema> {
        self.call(
            "backend_options",
            json!({ "type": r#type, "provider": provider }),
        )
        .await
    }

    async fn validate_remote(
        &self,
        r#type: &str,
        params: &BTreeMap<String, String>,
    ) -> BackendResult<ValidationResult> {
        self.call(
            "validate_remote",
            json!({ "type": r#type, "params": params }),
        )
        .await
    }

    async fn list_remotes(&self) -> BackendResult<Vec<RemoteInfo>> {
        self.call("list_remotes", json!({})).await
    }

    async fn get_remote_config(
        &self,
        name: &str,
        redact_secrets: bool,
    ) -> BackendResult<BTreeMap<String, String>> {
        self.call(
            "get_remote_config",
            json!({ "name": name, "redact_secrets": redact_secrets }),
        )
        .await
    }

    async fn save_remote(
        &self,
        name: &str,
        r#type: &str,
        params: &BTreeMap<String, String>,
        obscure_keys: &[String],
    ) -> BackendResult<()> {
        self.call_raw(
            "save_remote",
            json!({
                "name": name,
                "type": r#type,
                "params": params,
                "obscure_keys": obscure_keys
            }),
        )
        .await?;
        Ok(())
    }

    async fn setup_crypt(&self, request: &CryptSetupRequest) -> BackendResult<()> {
        let payload = serde_json::to_value(request)?;
        self.call_raw("setup_crypt", payload).await?;
        Ok(())
    }

    async fn delete_remote(&self, name: &str) -> BackendResult<()> {
        self.call_raw("delete_remote", json!({ "name": name }))
            .await?;
        Ok(())
    }

    async fn top_is_buckets(&self, name: &str) -> BackendResult<bool> {
        let val = self.call_raw("top_is_buckets", json!({ "name": name })).await?;
        Ok(val.get("buckets").and_then(Value::as_bool).unwrap_or(false))
    }

    async fn test_remote(&self, name: &str) -> BackendResult<()> {
        self.call_raw("test_remote", json!({ "name": name }))
            .await?;
        Ok(())
    }

    async fn import_conf(&self, content: &str, merge: bool) -> BackendResult<usize> {
        let val = self
            .call_raw("import_conf", json!({ "content": content, "merge": merge }))
            .await?;
        Ok(val
            .get("imported_count")
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize)
    }

    async fn export_conf(&self) -> BackendResult<String> {
        let val = self.call_raw("export_conf", json!({})).await?;
        Ok(val
            .get("content")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string())
    }

    async fn export_pq_vault(&self, passphrase: &str) -> BackendResult<String> {
        let val = self
            .call_raw("export_pq_vault", json!({ "passphrase": passphrase }))
            .await?;
        Ok(val
            .get("vault_b64")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string())
    }

    async fn import_pq_vault(
        &self,
        passphrase: &str,
        vault_b64: &str,
        merge: bool,
    ) -> BackendResult<usize> {
        let val = self
            .call_raw(
                "import_pq_vault",
                json!({
                    "passphrase": passphrase,
                    "vault_b64": vault_b64,
                    "merge": merge
                }),
            )
            .await?;
        Ok(val
            .get("imported_count")
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize)
    }

    async fn list(&self, remote: &str, path: &str) -> BackendResult<Vec<FileEntry>> {
        self.call("list", json!({ "remote": remote, "path": path }))
            .await
    }

    async fn find_folders(
        &self,
        remote: &str,
        path: &str,
        name: &str,
        seen: &AtomicUsize,
    ) -> BackendResult<Option<Vec<String>>> {
        let skip = [MEDIA_CACHE_DIR_NAME, APP_DIR_NAME];
        let payload = json!({ "remote": remote, "path": path, "name": name, "skip": skip });
        let started = self.call_raw("find_folders", payload).await?;
        let Some(id) = started.get("id").and_then(Value::as_str).filter(|id| !id.is_empty()) else {
            return Ok(None);
        };
        // The core ends a search by itself when it isn't asked for any more.
        loop {
            let status: FolderSearchStatus = self.call("found_folders", json!({ "id": id })).await?;
            seen.store(status.folders_seen, Ordering::Relaxed);
            if status.done {
                return Ok(Some(status.folders));
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }

    async fn stat(&self, remote: &str, path: &str) -> BackendResult<FileEntry> {
        self.call("stat", json!({ "remote": remote, "path": path }))
            .await
    }

    async fn read_text(&self, remote: &str, path: &str, max_bytes: i64) -> BackendResult<String> {
        let val = self
            .call_raw(
                "read_text",
                json!({ "remote": remote, "path": path, "max_bytes": max_bytes }),
            )
            .await?;
        Ok(val
            .get("content")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string())
    }

    async fn write_text(&self, remote: &str, path: &str, content: &str) -> BackendResult<()> {
        self.call_raw(
            "write_text",
            json!({ "remote": remote, "path": path, "content": content }),
        )
        .await?;
        Ok(())
    }

    async fn mkdir(&self, remote: &str, path: &str) -> BackendResult<()> {
        self.call_raw("mkdir", json!({ "remote": remote, "path": path }))
            .await?;
        Ok(())
    }

    async fn delete(&self, remote: &str, path: &str, is_dir: bool) -> BackendResult<()> {
        self.call_raw(
            "delete",
            json!({ "remote": remote, "path": path, "is_dir": is_dir }),
        )
        .await?;
        Ok(())
    }

    async fn rename(
        &self,
        remote: &str,
        old_path: &str,
        new_path: &str,
        is_dir: bool,
    ) -> BackendResult<()> {
        self.call_raw(
            "rename",
            json!({
                "remote": remote,
                "old_path": old_path,
                "new_path": new_path,
                "is_dir": is_dir
            }),
        )
        .await?;
        Ok(())
    }

    async fn copy(
        &self,
        src_remote: &str,
        src_path: &str,
        dst_remote: &str,
        dst_path: &str,
        is_dir: bool,
    ) -> BackendResult<()> {
        self.call_raw(
            "copy",
            json!({
                "src_remote": src_remote,
                "src_path": src_path,
                "dst_remote": dst_remote,
                "dst_path": dst_path,
                "is_dir": is_dir
            }),
        )
        .await?;
        Ok(())
    }

    async fn move_item(
        &self,
        src_remote: &str,
        src_path: &str,
        dst_remote: &str,
        dst_path: &str,
        is_dir: bool,
    ) -> BackendResult<()> {
        self.call_raw(
            "move",
            json!({
                "src_remote": src_remote,
                "src_path": src_path,
                "dst_remote": dst_remote,
                "dst_path": dst_path,
                "is_dir": is_dir
            }),
        )
        .await?;
        Ok(())
    }

    async fn download_local(
        &self,
        remote: &str,
        path: &str,
        dest_local_path: &str,
    ) -> BackendResult<i64> {
        let val = self
            .call_raw(
                "download_local",
                json!({
                    "remote": remote,
                    "path": path,
                    "dest_local_path": dest_local_path
                }),
            )
            .await?;
        Ok(val.get("bytes").and_then(Value::as_i64).unwrap_or(0))
    }

    async fn download_local_tracked(
        &self,
        remote: &str,
        path: &str,
        dest_local_path: &str,
    ) -> BackendResult<i64> {
        let val = self
            .call_raw(
                "download_local",
                json!({
                    "remote": remote,
                    "path": path,
                    "dest_local_path": dest_local_path,
                    "track_transfer": true
                }),
            )
            .await?;
        Ok(val.get("bytes").and_then(Value::as_i64).unwrap_or(0))
    }

    async fn download_local_tracked_with_id(
        &self,
        remote: &str,
        path: &str,
        dest_local_path: &str,
        transfer_id: &str,
        hidden_from_list: bool,
    ) -> BackendResult<i64> {
        let val = self
            .call_raw(
                "download_local",
                json!({
                    "remote": remote,
                    "path": path,
                    "dest_local_path": dest_local_path,
                    "track_transfer": true,
                    "transfer_id": transfer_id,
                    "hidden_from_list": hidden_from_list
                }),
            )
            .await?;
        Ok(val.get("bytes").and_then(Value::as_i64).unwrap_or(0))
    }

    async fn upload_local(&self, local_path: &str, remote: &str, path: &str) -> BackendResult<()> {
        self.call_raw(
            "upload_local",
            json!({
                "local_path": local_path,
                "remote": remote,
                "path": path
            }),
        )
        .await?;
        Ok(())
    }

    async fn upload_local_tracked(
        &self,
        local_path: &str,
        remote: &str,
        path: &str,
    ) -> BackendResult<()> {
        self.call_raw(
            "upload_local",
            json!({
                "local_path": local_path,
                "remote": remote,
                "path": path,
                "track_transfer": true
            }),
        )
        .await?;
        Ok(())
    }

    async fn upload_local_tracked_with_id(
        &self,
        local_path: &str,
        remote: &str,
        path: &str,
        transfer_id: &str,
        hidden_from_list: bool,
    ) -> BackendResult<()> {
        self.call_raw(
            "upload_local",
            json!({
                "local_path": local_path,
                "remote": remote,
                "path": path,
                "track_transfer": true,
                "transfer_id": transfer_id,
                "hidden_from_list": hidden_from_list
            }),
        )
        .await?;
        Ok(())
    }

    async fn register_stream(&self, remote: &str, path: &str) -> BackendResult<StreamRegistration> {
        self.call(
            "register_stream",
            json!({ "remote": remote, "path": path }),
        )
        .await
    }

    async fn revoke_stream(&self, token: &str) -> BackendResult<()> {
        self.call_raw("revoke_stream", json!({ "token": token }))
            .await?;
        Ok(())
    }

    async fn stream_status(&self, token: &str) -> BackendResult<StreamStatus> {
        self.call("stream_status", json!({ "token": token })).await
    }

    async fn open_handle(&self, remote: &str, path: &str) -> BackendResult<HandleInfo> {
        self.call("open_handle", json!({ "remote": remote, "path": path }))
            .await
    }

    fn read_handle_bytes_sync(
        &self,
        handle_id: i64,
        offset: i64,
        length: i32,
    ) -> BackendResult<Vec<u8>> {
        self.bridge.read_handle_sync(handle_id, offset, length)
    }

    async fn close_handle(&self, handle_id: i64) -> BackendResult<()> {
        self.call_raw("close_handle", json!({ "handle_id": handle_id }))
            .await?;
        Ok(())
    }

    async fn start_transfer(
        &self,
        operation: &str,
        src_remote: &str,
        src_path: &str,
        dst_remote: &str,
        dst_path: &str,
        is_dir: bool,
    ) -> BackendResult<TransferJob> {
        self.call(
            "start_transfer",
            json!({
                "operation": operation,
                "src_remote": src_remote,
                "src_path": src_path,
                "dst_remote": dst_remote,
                "dst_path": dst_path,
                "is_dir": is_dir
            }),
        )
        .await
    }

    async fn upload_if_different_with_id(
        &self,
        local_path: &str,
        remote: &str,
        path: &str,
        transfer_id: &str,
        hidden_from_list: bool,
    ) -> BackendResult<bool> {
        let val = self
            .call_raw(
                "upload_local",
                json!({
                    "local_path": local_path,
                    "remote": remote,
                    "path": path,
                    "track_transfer": true,
                    "transfer_id": transfer_id,
                    "hidden_from_list": hidden_from_list,
                    "only_if_different": true
                }),
            )
            .await?;
        Ok(val.get("uploaded").and_then(Value::as_bool).unwrap_or(true))
    }

    async fn set_transfer_limits(&self, uploads: usize, downloads: usize) -> BackendResult<()> {
        self.call_raw(
            "set_transfer_limits",
            json!({ "uploads": uploads, "downloads": downloads }),
        )
        .await?;
        Ok(())
    }

    async fn hold_transfers(&self, hold: bool) -> BackendResult<()> {
        let scope = if hold { "all" } else { "none" };
        self.call_raw("hold_transfers", json!({ "scope": scope })).await?;
        Ok(())
    }

    async fn get_transfer(&self, id: &str) -> BackendResult<TransferJob> {
        self.call("get_transfer", json!({ "id": id })).await
    }

    async fn list_transfers(&self) -> BackendResult<Vec<TransferJob>> {
        self.call("list_transfers", json!({})).await
    }

    async fn cancel_transfer(&self, id: &str) -> BackendResult<bool> {
        let val = self
            .call_raw("cancel_transfer", json!({ "id": id }))
            .await?;
        Ok(val
            .get("cancelled")
            .and_then(Value::as_bool)
            .unwrap_or(false))
    }

    async fn clear_finished_transfers(&self) -> BackendResult<()> {
        self.call_raw("clear_finished_transfers", json!({})).await?;
        Ok(())
    }

    async fn generate_secret(&self, bits: i32) -> BackendResult<GeneratedSecret> {
        self.call("generate_secret", json!({ "bits": bits })).await
    }

    async fn estimate_entropy(&self, password: &str) -> BackendResult<EntropyEstimate> {
        self.call("estimate_entropy", json!({ "password": password }))
            .await
    }

    async fn oauth_start(
        &self,
        port: i32,
        auth_endpoint: &str,
        client_id: &str,
        scope: &str,
        extra_params: &BTreeMap<String, String>,
    ) -> BackendResult<OAuthStartResult> {
        self.call(
            "oauth_start",
            json!({
                "port": port,
                "auth_endpoint": auth_endpoint,
                "client_id": client_id,
                "scope": scope,
                "extra_params": extra_params
            }),
        )
        .await
    }

    async fn oauth_wait(&self, timeout_seconds: i32) -> BackendResult<OAuthWaitResult> {
        self.call(
            "oauth_wait",
            json!({ "timeout_seconds": timeout_seconds }),
        )
        .await
    }

    async fn oauth_close(&self) -> BackendResult<()> {
        self.call_raw("oauth_close", json!({})).await?;
        Ok(())
    }
}
