//! A storage in memory for the tests.
#![allow(dead_code)]

#[cfg(unix)]
pub mod computer;
pub mod webdav;

use async_trait::async_trait;
use image::{Rgb, RgbImage};
use mobile_rclone_desktop::backend::{BackendError, BackendResult, RcloneBackend};
use mobile_rclone_desktop::models::{
    BackendSchema, BackendTemplate, CryptSetupRequest, EntropyEstimate, FileEntry, GeneratedSecret,
    HandleInfo, InitResult, OAuthStartResult, OAuthWaitResult, RemoteInfo, SecuritySummary,
    StreamRegistration, TransferJob, ValidationResult,
};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

#[derive(Default)]
pub struct InMemoryRemote {
    pub files: HashMap<String, (Vec<u8>, i64)>,
    pub dirs: std::collections::HashSet<String>,
    pub read_only_remotes: std::collections::HashSet<String>,
    /// What uploads to paths with this beginning are answered with.
    pub upload_errors: HashMap<String, String>,
    pub download_calls: AtomicUsize,
    pub stream_calls: AtomicUsize,
}

impl InMemoryRemote {
    pub fn key(remote: &str, path: &str) -> String {
        format!("{}::{}", remote, path.trim().trim_matches('/'))
    }

    pub fn put_file(&mut self, remote: &str, path: &str, bytes: Vec<u8>, mod_ms: i64) {
        let clean = path.trim().trim_matches('/');
        if let Some((parent, _)) = clean.rsplit_once('/') {
            let mut acc = String::new();
            for seg in parent.split('/') {
                if !acc.is_empty() {
                    acc.push('/');
                }
                acc.push_str(seg);
                self.dirs.insert(Self::key(remote, &acc));
            }
        }
        self.files.insert(Self::key(remote, clean), (bytes, mod_ms));
    }

    pub fn list_entries(&self, remote: &str, folder: &str) -> Vec<FileEntry> {
        let clean_folder = folder.trim().trim_matches('/');
        let prefix = if clean_folder.is_empty() {
            format!("{}::", remote)
        } else {
            format!("{}::{}/", remote, clean_folder)
        };
        let mut out = Vec::new();
        let mut seen = std::collections::HashSet::new();

        for d in &self.dirs {
            if let Some(rest) = d.strip_prefix(&prefix) {
                if !rest.is_empty() && !rest.contains('/') && seen.insert(rest.to_string()) {
                    let full = if clean_folder.is_empty() {
                        rest.to_string()
                    } else {
                        format!("{}/{}", clean_folder, rest)
                    };
                    out.push(FileEntry {
                        name: rest.to_string(),
                        path: full,
                        size: 0,
                        mime_type: "inode/directory".to_string(),
                        mod_time_millis: 1_700_000_000_000,
                        is_dir: true,
                    });
                }
            }
        }
        for (k, (bytes, mod_ms)) in &self.files {
            if let Some(rest) = k.strip_prefix(&prefix) {
                if !rest.is_empty() && !rest.contains('/') && seen.insert(rest.to_string()) {
                    let full = if clean_folder.is_empty() {
                        rest.to_string()
                    } else {
                        format!("{}/{}", clean_folder, rest)
                    };
                    out.push(FileEntry {
                        name: rest.to_string(),
                        path: full,
                        size: bytes.len() as i64,
                        mime_type: guess_mime(rest).to_string(),
                        mod_time_millis: *mod_ms,
                        is_dir: false,
                    });
                }
            }
        }
        out
    }
}

pub fn guess_mime(name: &str) -> &'static str {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        "image/jpeg"
    } else if lower.ends_with(".png") {
        "image/png"
    } else if lower.ends_with(".webp") {
        "image/webp"
    } else if lower.ends_with(".mp4") {
        "video/mp4"
    } else if lower.ends_with(".json") {
        "application/json"
    } else {
        "application/octet-stream"
    }
}

/// The media cache with everything on these remotes.
pub fn cached(remotes: &[&str]) -> mobile_rclone_desktop::models::MediaCacheConfig {
    let mut config = mobile_rclone_desktop::models::MediaCacheConfig::default();
    for remote in remotes {
        config.add_place(mobile_rclone_desktop::models::CacheLocation::new(remote, ""));
    }
    config
}

pub struct FakeBackend {
    pub state: Mutex<InMemoryRemote>,
    /// Tracked uploads running now, and the most seen at once.
    pub uploads: Mutex<(usize, usize)>,
    /// Uploads don't end before this is turned off, or before they are cancelled.
    pub uploads_wait: AtomicBool,
    /// The ids of uploads running now, and the paths of those that got through.
    pub running: Mutex<std::collections::HashSet<String>>,
    pub sent: Mutex<Vec<String>>,
    /// Two folders that show the same files, as with a shortcut.
    pub linked: Mutex<Option<(&'static str, &'static str)>>,
    /// Reading a path that ends like this fails, as with a bad connection.
    pub unreachable: Mutex<Option<&'static str>>,
    /// The folders that were listed.
    pub listed: Mutex<Vec<String>>,
    /// Tells about a whole tree at once, as S3 does.
    pub lists_trees: AtomicBool,
    /// The folders at the top are buckets, and no file can be next to them.
    pub has_buckets: AtomicBool,
}

impl FakeBackend {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(InMemoryRemote::default()),
            uploads: Mutex::new((0, 0)),
            uploads_wait: AtomicBool::new(false),
            running: Mutex::default(),
            sent: Mutex::default(),
            linked: Mutex::new(None),
            unreachable: Mutex::new(None),
            listed: Mutex::default(),
            lists_trees: AtomicBool::new(false),
            has_buckets: AtomicBool::new(false),
        }
    }

    pub fn reach(&self, path: &str) -> BackendResult<()> {
        match *self.unreachable.lock().unwrap() {
            Some(end) if path.ends_with(end) => {
                Err(BackendError::Remote("read tcp: connection reset by peer".to_string()))
            }
            _ => Ok(()),
        }
    }
}

#[async_trait]
impl RcloneBackend for FakeBackend {
    async fn init(&self, _: &str, _: &str, _: &str) -> BackendResult<InitResult> {
        Ok(InitResult::default())
    }
    async fn security_info(&self) -> BackendResult<SecuritySummary> {
        Ok(SecuritySummary::default())
    }
    async fn supported_backends(&self) -> BackendResult<Vec<BackendTemplate>> {
        Ok(vec![])
    }
    async fn backend_options(&self, _: &str, _: &str) -> BackendResult<BackendSchema> {
        Ok(BackendSchema::default())
    }
    async fn validate_remote(&self, _: &str, _: &BTreeMap<String, String>) -> BackendResult<ValidationResult> {
        Ok(ValidationResult::default())
    }
    async fn list_remotes(&self) -> BackendResult<Vec<RemoteInfo>> {
        Ok(vec![])
    }
    async fn get_remote_config(&self, _: &str, _: bool) -> BackendResult<BTreeMap<String, String>> {
        Ok(BTreeMap::new())
    }
    async fn save_remote(&self, _: &str, _: &str, _: &BTreeMap<String, String>, _: &[String]) -> BackendResult<()> {
        Ok(())
    }
    async fn setup_crypt(&self, _: &CryptSetupRequest) -> BackendResult<()> {
        Ok(())
    }
    async fn delete_remote(&self, _: &str) -> BackendResult<()> {
        Ok(())
    }
    async fn test_remote(&self, _: &str) -> BackendResult<()> {
        Ok(())
    }
    async fn import_conf(&self, _: &str, _: bool) -> BackendResult<usize> {
        Ok(0)
    }
    async fn top_is_buckets(&self, _: &str) -> BackendResult<bool> {
        Ok(self.has_buckets.load(Ordering::SeqCst))
    }
    async fn export_conf(&self) -> BackendResult<String> {
        Ok(String::new())
    }
    async fn export_pq_vault(&self, _: &str) -> BackendResult<String> {
        Ok(String::new())
    }
    async fn import_pq_vault(&self, _: &str, _: &str, _: bool) -> BackendResult<usize> {
        Ok(0)
    }
    async fn list(&self, remote: &str, path: &str) -> BackendResult<Vec<FileEntry>> {
        self.listed.lock().unwrap().push(path.to_string());
        self.reach(path)?;
        Ok(self.state.lock().unwrap().list_entries(remote, path))
    }
    async fn find_folders(
        &self,
        remote: &str,
        path: &str,
        name: &str,
        seen: &AtomicUsize,
    ) -> BackendResult<Option<Vec<String>>> {
        if !self.lists_trees.load(Ordering::SeqCst) {
            return Ok(None);
        }
        self.reach(path)?;
        let root = InMemoryRemote::key(remote, path);
        let state = self.state.lock().unwrap();
        let is_below = |folder: &str| folder == root || folder.starts_with(&format!("{root}/"));
        seen.store(state.dirs.iter().filter(|dir| is_below(dir)).count(), Ordering::SeqCst);
        let folders = state.files.keys().filter_map(|file| file.strip_suffix(&format!("/{name}")));
        Ok(Some(folders.filter(|f| is_below(f)).map(|f| f[remote.len() + 2..].to_string()).collect()))
    }
    async fn stat(&self, remote: &str, path: &str) -> BackendResult<FileEntry> {
        let st = self.state.lock().unwrap();
        let key = InMemoryRemote::key(remote, path);
        if let Some((bytes, mod_ms)) = st.files.get(&key) {
            let name = path.rsplit('/').next().unwrap_or(path).to_string();
            return Ok(FileEntry {
                name: name.clone(),
                path: path.to_string(),
                size: bytes.len() as i64,
                mime_type: guess_mime(&name).to_string(),
                mod_time_millis: *mod_ms,
                is_dir: false,
            });
        }
        Err(BackendError::Remote("not found".to_string()))
    }
    async fn read_text(&self, remote: &str, path: &str, _: i64) -> BackendResult<String> {
        self.reach(path)?;
        let st = self.state.lock().unwrap();
        let key = InMemoryRemote::key(remote, path);
        let (bytes, _) = st
            .files
            .get(&key)
            .ok_or_else(|| BackendError::Remote("not found".to_string()))?;
        Ok(String::from_utf8_lossy(bytes).into_owned())
    }
    async fn write_text(&self, remote: &str, path: &str, content: &str) -> BackendResult<()> {
        let mut st = self.state.lock().unwrap();
        if st.read_only_remotes.contains(remote) {
            return Err(BackendError::Remote("403 permission denied: read-only".to_string()));
        }
        st.put_file(remote, path, content.as_bytes().to_vec(), 1_700_000_000_000);
        Ok(())
    }
    async fn mkdir(&self, remote: &str, path: &str) -> BackendResult<()> {
        let mut st = self.state.lock().unwrap();
        if st.read_only_remotes.contains(remote) {
            return Err(BackendError::Remote("403 permission denied: read-only".to_string()));
        }
        st.dirs.insert(InMemoryRemote::key(remote, path));
        Ok(())
    }
    async fn delete(&self, remote: &str, path: &str, is_dir: bool) -> BackendResult<()> {
        let mut st = self.state.lock().unwrap();
        if st.read_only_remotes.contains(remote) {
            return Err(BackendError::Remote("403 permission denied: read-only".to_string()));
        }
        let key = InMemoryRemote::key(remote, path);
        if is_dir {
            let prefix = format!("{}/", key);
            st.dirs.retain(|k| k != &key && !k.starts_with(&prefix));
            st.files.retain(|k, _| !k.starts_with(&prefix));
        } else {
            st.files.remove(&key);
            if let Some((a, b)) = *self.linked.lock().unwrap() {
                for (from, to) in [(a, b), (b, a)] {
                    if let Some(name) = path.strip_prefix(from) {
                        st.files.remove(&InMemoryRemote::key(remote, &format!("{to}{name}")));
                    }
                }
            }
        }
        Ok(())
    }
    async fn rename(&self, remote: &str, old: &str, new: &str, is_dir: bool) -> BackendResult<()> {
        self.move_item(remote, old, remote, new, is_dir).await
    }
    async fn copy(&self, _: &str, _: &str, _: &str, _: &str, _: bool) -> BackendResult<()> {
        Ok(())
    }
    async fn move_item(&self, remote: &str, src: &str, dst_remote: &str, dst: &str, _: bool) -> BackendResult<()> {
        let mut st = self.state.lock().unwrap();
        let (from, to) = (InMemoryRemote::key(remote, src), InMemoryRemote::key(dst_remote, dst));
        let moved = |key: &String| {
            let rest = key.strip_prefix(&from)?;
            (rest.is_empty() || rest.starts_with('/')).then(|| format!("{to}{rest}"))
        };
        let files = std::mem::take(&mut st.files);
        let (gone, mut files): (HashMap<_, _>, HashMap<_, _>) =
            files.into_iter().partition(|(k, _)| moved(k).is_some());
        // Moved files replace those that are there.
        files.extend(gone.into_iter().filter_map(|(k, v)| Some((moved(&k)?, v))));
        st.files = files;
        let dirs = std::mem::take(&mut st.dirs);
        st.dirs = dirs.into_iter().map(|k| moved(&k).unwrap_or(k)).collect();
        Ok(())
    }
    async fn download_local(&self, remote: &str, path: &str, dest_local_path: &str) -> BackendResult<i64> {
        let bytes = {
            let st = self.state.lock().unwrap();
            st.download_calls.fetch_add(1, Ordering::SeqCst);
            let key = InMemoryRemote::key(remote, path);
            st.files
                .get(&key)
                .ok_or_else(|| BackendError::Remote(format!("missing {}", path)))?
                .0
                .clone()
        };
        if let Some(p) = Path::new(dest_local_path).parent() {
            let _ = fs::create_dir_all(p);
        }
        fs::write(dest_local_path, &bytes).map_err(|e| BackendError::Remote(e.to_string()))?;
        Ok(bytes.len() as i64)
    }
    async fn upload_local(&self, local_path: &str, remote: &str, path: &str) -> BackendResult<()> {
        let bytes = fs::read(local_path).map_err(|e| BackendError::Remote(e.to_string()))?;
        let modified = fs::metadata(local_path).and_then(|m| m.modified()).unwrap();
        let modified = modified.duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
        let mut st = self.state.lock().unwrap();
        if st.read_only_remotes.contains(remote) {
            return Err(BackendError::Remote("403 permission denied: read-only".to_string()));
        }
        if let Some((_, error)) = st.upload_errors.iter().find(|(start, _)| path.starts_with(*start)) {
            return Err(BackendError::Remote(error.clone()));
        }
        st.put_file(remote, path, bytes, modified);
        Ok(())
    }
    async fn upload_local_tracked_with_id(
        &self,
        local_path: &str,
        remote: &str,
        path: &str,
        id: &str,
        _: bool,
    ) -> BackendResult<()> {
        self.running.lock().unwrap().insert(id.to_string());
        {
            let mut up = self.uploads.lock().unwrap();
            up.0 += 1;
            up.1 = up.1.max(up.0);
        }
        tokio::time::sleep(std::time::Duration::from_millis(15)).await;
        while self.uploads_wait.load(Ordering::SeqCst) && self.running.lock().unwrap().contains(id) {
            tokio::time::sleep(std::time::Duration::from_millis(2)).await;
        }
        let res = if self.running.lock().unwrap().remove(id) {
            self.upload_local(local_path, remote, path).await
        } else {
            Err(BackendError::Remote("context canceled".to_string()))
        };
        self.uploads.lock().unwrap().0 -= 1;
        if res.is_ok() {
            self.sent.lock().unwrap().push(path.to_string());
        }
        res
    }
    async fn register_stream(&self, remote: &str, path: &str) -> BackendResult<StreamRegistration> {
        let st = self.state.lock().unwrap();
        st.stream_calls.fetch_add(1, Ordering::SeqCst);
        Ok(StreamRegistration {
            token: "tok-stream-1".to_string(),
            url: format!("http://127.0.0.1:49999/stream/{}/{}", remote, path),
            mime_type: "video/mp4".to_string(),
            size: 100 * 1024 * 1024,
            file_name: path.rsplit('/').next().unwrap_or(path).to_string(),
        })
    }
    async fn revoke_stream(&self, _: &str) -> BackendResult<()> {
        Ok(())
    }
    async fn open_handle(&self, _: &str, _: &str) -> BackendResult<HandleInfo> {
        Ok(HandleInfo::default())
    }
    fn read_handle_bytes_sync(&self, _: i64, _: i64, _: i32) -> BackendResult<Vec<u8>> {
        Ok(vec![])
    }
    async fn close_handle(&self, _: i64) -> BackendResult<()> {
        Ok(())
    }
    async fn start_transfer(
        &self,
        op: &str,
        remote: &str,
        src: &str,
        dst_remote: &str,
        dst: &str,
        is_dir: bool,
    ) -> BackendResult<TransferJob> {
        if op == "move" {
            self.move_item(remote, src, dst_remote, dst, is_dir).await?;
        } else {
            let mut st = self.state.lock().unwrap();
            let from = InMemoryRemote::key(remote, src);
            let copies: Vec<_> = st
                .files
                .iter()
                .filter_map(|(key, file)| Some((key.strip_prefix(&from)?.to_string(), file.clone())))
                .filter(|(rest, _)| rest.is_empty() || rest.starts_with('/'))
                .collect();
            for (rest, (bytes, time)) in copies {
                st.put_file(dst_remote, &format!("{dst}{rest}"), bytes, time);
            }
        }
        Ok(TransferJob { status: "completed".to_string(), ..Default::default() })
    }
    async fn get_transfer(&self, _: &str) -> BackendResult<TransferJob> {
        Ok(TransferJob { status: "completed".to_string(), ..Default::default() })
    }
    async fn list_transfers(&self) -> BackendResult<Vec<TransferJob>> {
        Ok(vec![])
    }
    async fn cancel_transfer(&self, id: &str) -> BackendResult<bool> {
        self.running.lock().unwrap().remove(id);
        Ok(true)
    }
    async fn clear_finished_transfers(&self) -> BackendResult<()> {
        Ok(())
    }
    async fn generate_secret(&self, _: i32) -> BackendResult<GeneratedSecret> {
        Ok(GeneratedSecret::default())
    }
    async fn estimate_entropy(&self, _: &str) -> BackendResult<EntropyEstimate> {
        Ok(EntropyEstimate::default())
    }
    async fn oauth_start(&self, _: i32, _: &str, _: &str, _: &str, _: &BTreeMap<String, String>) -> BackendResult<OAuthStartResult> {
        Ok(OAuthStartResult::default())
    }
    async fn oauth_wait(&self, _: i32) -> BackendResult<OAuthWaitResult> {
        Ok(OAuthWaitResult::default())
    }
    async fn oauth_close(&self) -> BackendResult<()> {
        Ok(())
    }
}

/// A picture of its own for every number.
pub fn picture(n: u32, w: u32) -> RgbImage {
    let mut seed = u64::from(n).wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut next = |below: i64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        ((seed >> 20) % below as u64) as i64
    };
    let spots: Vec<[i64; 6]> = (0..14)
        .map(|_| [next(400), next(300), 20 + next(70), next(256), next(256), next(256)])
        .collect();
    RgbImage::from_fn(w, w * 3 / 4, |x, y| {
        let (x, y) = (i64::from(x * 400 / w), i64::from(y * 400 / w));
        let mut color = Rgb([(90 + x / 5) as u8, 120, (200 - y / 3) as u8]);
        for [cx, cy, r, red, green, blue] in &spots {
            if (x - cx).pow(2) + (y - cy).pow(2) < r * r {
                color = Rgb([*red as u8, *green as u8, *blue as u8]);
            }
        }
        color
    })
}

pub fn encoded(n: u32, w: u32, name: &str) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    let format = image::ImageFormat::from_path(name).unwrap();
    image::DynamicImage::ImageRgb8(picture(n, w)).write_to(&mut out, format).unwrap();
    out.into_inner()
}
