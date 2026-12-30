use async_trait::async_trait;
use image::{ImageBuffer, Rgb};
use mobile_rclone_desktop::backend::{BackendError, BackendResult, RcloneBackend};
use mobile_rclone_desktop::helpers::MEDIA_CACHE_MANIFEST_NAME;
use mobile_rclone_desktop::media_cache::{
    CompressedOutput, FolderMediaCacheManager, MediaCompressionEngine, PriorityMediaCacheScheduler,
    RustMediaCompressor,
};
use mobile_rclone_desktop::models::{
    BackendSchema, BackendTemplate, BackgroundCacheStatus, CacheLocation, CachePause, CryptSetupRequest, EntropyEstimate, FileEntry, GeneratedSecret,
    HandleInfo, ImageCompressionAlgorithm, InitResult, MediaCacheConfig, MediaCacheManifest,
    OAuthStartResult, OAuthWaitResult, RemoteInfo, SecuritySummary, StreamRegistration,
    TransferJob, ValidationResult, VideoCompressionAlgorithm,
};
use mobile_rclone_desktop::thumbnail_cache::{resolve_safe_local_file, ThumbnailCache};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

#[derive(Default)]
struct InMemoryRemote {
    files: HashMap<String, (Vec<u8>, i64)>,
    dirs: std::collections::HashSet<String>,
    read_only_remotes: std::collections::HashSet<String>,
    download_calls: AtomicUsize,
    stream_calls: AtomicUsize,
}

impl InMemoryRemote {
    fn key(remote: &str, path: &str) -> String {
        format!("{}::{}", remote, path.trim().trim_matches('/'))
    }

    fn put_file(&mut self, remote: &str, path: &str, bytes: Vec<u8>, mod_ms: i64) {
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

    fn list_entries(&self, remote: &str, folder: &str) -> Vec<FileEntry> {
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

fn guess_mime(name: &str) -> &'static str {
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

struct FakeBackend {
    state: Mutex<InMemoryRemote>,
    /// Tracked uploads running now, and the most seen at once.
    uploads: Mutex<(usize, usize)>,
    /// Reading a path that ends like this fails, as with a bad connection.
    unreachable: Mutex<Option<&'static str>>,
}

impl FakeBackend {
    fn new() -> Self {
        Self {
            state: Mutex::new(InMemoryRemote::default()),
            uploads: Mutex::new((0, 0)),
            unreachable: Mutex::new(None),
        }
    }

    fn reach(&self, path: &str) -> BackendResult<()> {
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
        self.reach(path)?;
        Ok(self.state.lock().unwrap().list_entries(remote, path))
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
        st.files = files.into_iter().map(|(k, v)| (moved(&k).unwrap_or(k), v)).collect();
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
        let mut st = self.state.lock().unwrap();
        if st.read_only_remotes.contains(remote) {
            return Err(BackendError::Remote("403 permission denied: read-only".to_string()));
        }
        st.put_file(remote, path, bytes, 1_700_000_000_000);
        Ok(())
    }
    async fn upload_local_tracked_with_id(
        &self,
        local_path: &str,
        remote: &str,
        path: &str,
        _: &str,
        _: bool,
    ) -> BackendResult<()> {
        {
            let mut up = self.uploads.lock().unwrap();
            up.0 += 1;
            up.1 = up.1.max(up.0);
        }
        tokio::time::sleep(std::time::Duration::from_millis(15)).await;
        let res = self.upload_local(local_path, remote, path).await;
        self.uploads.lock().unwrap().0 -= 1;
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
    async fn start_transfer(&self, _: &str, _: &str, _: &str, _: &str, _: &str, _: bool) -> BackendResult<TransferJob> {
        Ok(TransferJob::default())
    }
    async fn get_transfer(&self, _: &str) -> BackendResult<TransferJob> {
        Ok(TransferJob::default())
    }
    async fn list_transfers(&self) -> BackendResult<Vec<TransferJob>> {
        Ok(vec![])
    }
    async fn cancel_transfer(&self, _: &str) -> BackendResult<bool> {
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

#[derive(Default)]
struct StubCompressor {
    image_calls: AtomicUsize,
    poster_calls: AtomicUsize,
    video_calls: AtomicUsize,
    last_poster_was_http: Mutex<bool>,
}

#[async_trait]
impl MediaCompressionEngine for StubCompressor {
    async fn compress_image(
        &self,
        _source_file: &Path,
        dest_file: &Path,
        algorithm: ImageCompressionAlgorithm,
        quality_percent: u8,
        _max_dimension_px: u32,
    ) -> Result<CompressedOutput, String> {
        self.image_calls.fetch_add(1, Ordering::SeqCst);
        let payload = format!("stub-img-{:?}-q{}", algorithm, quality_percent).into_bytes();
        fs::write(dest_file, &payload).map_err(|e| e.to_string())?;
        Ok(CompressedOutput {
            output_file: dest_file.to_path_buf(),
            size_bytes: payload.len() as i64,
            mime_type: algorithm.mime_type().to_string(),
        })
    }

    async fn extract_video_poster(
        &self,
        _source_file_or_url: &str,
        is_http_url: bool,
        dest_file: &Path,
        image_algorithm: ImageCompressionAlgorithm,
        _quality_percent: u8,
        _max_dimension_px: u32,
    ) -> Result<Option<CompressedOutput>, String> {
        self.poster_calls.fetch_add(1, Ordering::SeqCst);
        *self.last_poster_was_http.lock().unwrap() = is_http_url;
        let payload = b"stub-video-poster".to_vec();
        fs::write(dest_file, &payload).map_err(|e| e.to_string())?;
        Ok(Some(CompressedOutput {
            output_file: dest_file.to_path_buf(),
            size_bytes: payload.len() as i64,
            mime_type: image_algorithm.mime_type().to_string(),
        }))
    }

    async fn compress_video(
        &self,
        _source_file: &Path,
        dest_file: &Path,
        _algorithm: VideoCompressionAlgorithm,
        _quality_percent: u8,
        _max_width_px: u32,
    ) -> Result<CompressedOutput, String> {
        self.video_calls.fetch_add(1, Ordering::SeqCst);
        let payload = b"stub-video-mp4".to_vec();
        fs::write(dest_file, &payload).map_err(|e| e.to_string())?;
        Ok(CompressedOutput {
            output_file: dest_file.to_path_buf(),
            size_bytes: payload.len() as i64,
            mime_type: "video/mp4".to_string(),
        })
    }
}

fn make_gradient_png_bytes(w: u32, h: u32) -> Vec<u8> {
    let img: ImageBuffer<Rgb<u8>, Vec<u8>> = ImageBuffer::from_fn(w, h, |x, y| {
        Rgb([
            ((x * 255) / w.max(1)) as u8,
            ((y * 255) / h.max(1)) as u8,
            (((x ^ y) * 3) % 255) as u8,
        ])
    });
    let mut buf = std::io::Cursor::new(Vec::new());
    img.write_to(&mut buf, image::ImageFormat::Png).unwrap();
    buf.into_inner()
}

#[tokio::test]
async fn rust_media_compressor_algorithms_and_crf_mapping() {
    let tmp = TempDir::new().unwrap();
    let src = tmp.path().join("src_photo.png");
    fs::write(&src, make_gradient_png_bytes(1200, 800)).unwrap();

    let comp = RustMediaCompressor;
    let out_webp_low = tmp.path().join("out_q35.webp");
    let out_webp_high = tmp.path().join("out_q90.webp");
    let out_webp_lossless = tmp.path().join("out_lossless.webp");
    let out_jpeg = tmp.path().join("out_q70.jpg");
    let out_png = tmp.path().join("out.png");

    let r_low = comp
        .compress_image(&src, &out_webp_low, ImageCompressionAlgorithm::WebpLossy, 35, 600)
        .await
        .unwrap();
    let r_high = comp
        .compress_image(&src, &out_webp_high, ImageCompressionAlgorithm::WebpLossy, 90, 600)
        .await
        .unwrap();
    let r_ll = comp
        .compress_image(&src, &out_webp_lossless, ImageCompressionAlgorithm::WebpLossless, 75, 600)
        .await
        .unwrap();
    let r_jpg = comp
        .compress_image(&src, &out_jpeg, ImageCompressionAlgorithm::Jpeg, 70, 600)
        .await
        .unwrap();
    let r_png = comp
        .compress_image(&src, &out_png, ImageCompressionAlgorithm::Png, 70, 600)
        .await
        .unwrap();

    assert!(r_low.size_bytes > 0 && r_high.size_bytes > 0);
    assert!(
        r_low.size_bytes <= r_high.size_bytes,
        "q35 WebP ({}) should not be larger than q90 WebP ({})",
        r_low.size_bytes,
        r_high.size_bytes
    );
    assert!(r_ll.size_bytes > 0);
    assert!(r_jpg.size_bytes > 0);
    assert!(r_png.size_bytes > 0);

    // Verify aspect ratio preservation after max_dimension_px = 600 resize (1200x800 -> 600x400)
    let decoded = image::open(&out_jpeg).unwrap();
    assert_eq!(decoded.width(), 600);
    assert_eq!(decoded.height(), 400);

    // CRF mapping must decrease (higher quality) as quality_percent increases
    assert!(RustMediaCompressor::quality_to_crf(20, false) > RustMediaCompressor::quality_to_crf(85, false));
    assert!(RustMediaCompressor::quality_to_crf(20, true) > RustMediaCompressor::quality_to_crf(85, true));
}

#[tokio::test]
async fn folder_media_cache_diff_lifecycle_gc_and_guards() {
    let backend = Arc::new(FakeBackend::new());
    let compressor = Arc::new(StubCompressor::default());
    let work = TempDir::new().unwrap();

    {
        let mut st = backend.state.lock().unwrap();
        st.put_file("cloud", "album/a.jpg", vec![1; 5000], 1_700_000_000_000);
        st.put_file("cloud", "album/b.png", vec![2; 6000], 1_700_000_000_000);
        st.put_file("cloud", "docs/readme.txt", b"hello".to_vec(), 1_700_000_000_000);
    }

    let mgr = FolderMediaCacheManager::new(
        Arc::clone(&backend) as Arc<dyn RcloneBackend>,
        Arc::clone(&compressor) as Arc<dyn MediaCompressionEngine>,
        work.path(),
        None,
    );
    let cfg = MediaCacheConfig {
        enabled: true,
        image_quality_percent: 65,
        image_algorithm: ImageCompressionAlgorithm::WebpLossy,
        ..Default::default()
    };

    // 1. Docs-only folder must NEVER create `.img`
    let docs_entries = backend.list("cloud", "docs").await.unwrap();
    mgr.sync_folder("cloud", "docs", &docs_entries, &cfg, false, Arc::new(AtomicBool::new(false)), |_| {}, |_| {}).await;
    assert!(!backend.list("cloud", "docs").await.unwrap().iter().any(|e| e.name == ".img"));

    // 2. First sync of `album` compresses both images and writes `.img/.manifest.json`
    let album_entries = backend.list("cloud", "album").await.unwrap();
    let s1 = mgr.sync_folder("cloud", "album", &album_entries, &cfg, false, Arc::new(AtomicBool::new(false)), |_| {}, |_| {}).await;
    assert_eq!(s1.cached_item_count, 2);
    assert_eq!(compressor.image_calls.load(Ordering::SeqCst), 2);
    assert!(backend.read_text("cloud", &format!("album/.img/{}", MEDIA_CACHE_MANIFEST_NAME), 1024 * 1024).await.is_ok());

    // 3. Re-opening unchanged folder with 1.5s modTime jitter (<= 2s tolerance) -> ZERO recompressions
    let mut jitter_entries = backend.list("cloud", "album").await.unwrap();
    for e in &mut jitter_entries {
        if !e.is_dir {
            e.mod_time_millis += 1500;
        }
    }
    mgr.sync_folder("cloud", "album", &jitter_entries, &cfg, false, Arc::new(AtomicBool::new(false)), |_| {}, |_| {}).await;
    assert_eq!(compressor.image_calls.load(Ordering::SeqCst), 2, "unchanged + <=2s jitter must be a no-op");

    // 4. Modify a.jpg (different size) and delete b.png -> recompress a.jpg & GC b.png's cached artifact
    {
        let mut st = backend.state.lock().unwrap();
        st.put_file("cloud", "album/a.jpg", vec![9; 7777], 1_700_000_010_000);
        st.files.remove(&InMemoryRemote::key("cloud", "album/b.png"));
    }
    let updated_entries = backend.list("cloud", "album").await.unwrap();
    let s2 = mgr.sync_folder("cloud", "album", &updated_entries, &cfg, false, Arc::new(AtomicBool::new(false)), |_| {}, |_| {}).await;
    assert_eq!(s2.cached_item_count, 1);
    assert_eq!(compressor.image_calls.load(Ordering::SeqCst), 3);

    let manifest_raw = backend
        .read_text("cloud", &format!("album/.img/{}", MEDIA_CACHE_MANIFEST_NAME), 1024 * 1024)
        .await
        .unwrap();
    let manifest: MediaCacheManifest = serde_json::from_str(&manifest_raw).unwrap();
    assert!(manifest.entries.contains_key("a.jpg"));
    assert!(!manifest.entries.contains_key("b.png"));

    // 5. A copy made with other settings (quality 65 -> 40) stays valid
    let mut cfg_q40 = cfg.clone();
    cfg_q40.image_quality_percent = 40;
    let cur_entries = backend.list("cloud", "album").await.unwrap();
    mgr.sync_folder("cloud", "album", &cur_entries, &cfg_q40, false, Arc::new(AtomicBool::new(false)), |_| {}, |_| {}).await;
    assert_eq!(compressor.image_calls.load(Ordering::SeqCst), 3);

    // 6. Recursion guard: syncing inside `album/.img` must never create `album/.img/.img`
    let img_entries = backend.list("cloud", "album/.img").await.unwrap();
    mgr.sync_folder("cloud", "album/.img", &img_entries, &cfg_q40, false, Arc::new(AtomicBool::new(false)), |_| {}, |_| {}).await;
    assert!(!backend.list("cloud", "album/.img").await.unwrap().iter().any(|e| e.name == ".img"));

    // 7. Manual clear_folder_cache deletes `.img`
    assert!(mgr.clear_folder_cache("cloud", "album").await);
    assert!(!backend.list("cloud", "album").await.unwrap().iter().any(|e| e.name == ".img"));
}

#[tokio::test]
async fn oversized_video_uses_http_stream_poster_without_full_download_and_read_only_skips() {
    let backend = Arc::new(FakeBackend::new());
    let compressor = Arc::new(StubCompressor::default());
    let work = TempDir::new().unwrap();

    // Put a 50 MiB logical entry (exceeds max_video_source_size_mb = 10)
    {
        let mut st = backend.state.lock().unwrap();
        st.put_file("cloud", "videos/big_movie.mp4", vec![0; 1024], 1_700_000_000_000);
        st.read_only_remotes.insert("ro_remote".to_string());
        st.put_file("ro_remote", "pics/x.jpg", vec![1; 100], 1_700_000_000_000);
    }

    let mgr = FolderMediaCacheManager::new(
        Arc::clone(&backend) as Arc<dyn RcloneBackend>,
        Arc::clone(&compressor) as Arc<dyn MediaCompressionEngine>,
        work.path(),
        None,
    );

    let big_entry = FileEntry {
        name: "big_movie.mp4".to_string(),
        path: "videos/big_movie.mp4".to_string(),
        size: 50 * 1024 * 1024,
        mime_type: "video/mp4".to_string(),
        mod_time_millis: 1_700_000_000_000,
        is_dir: false,
    };
    let cfg = MediaCacheConfig {
        enabled: true,
        video_algorithm: VideoCompressionAlgorithm::H264Avc,
        max_video_source_size_mb: 10,
        ..Default::default()
    };

    let status = mgr
        .sync_folder(
            "cloud",
            "videos",
            &[big_entry],
            &cfg,
            false,
            Arc::new(AtomicBool::new(false)),
            |_| {},
            |_| {},
        )
        .await;
    assert_eq!(status.cached_item_count, 1);
    assert_eq!(backend.state.lock().unwrap().download_calls.load(Ordering::SeqCst), 0);
    assert_eq!(backend.state.lock().unwrap().stream_calls.load(Ordering::SeqCst), 1);
    assert!(*compressor.last_poster_was_http.lock().unwrap());
    assert_eq!(compressor.video_calls.load(Ordering::SeqCst), 0);

    // Read-only remote marks itself read_only_skipped
    let ro_entries = backend.list("ro_remote", "pics").await.unwrap();
    let ro_status = mgr
        .sync_folder(
            "ro_remote",
            "pics",
            &ro_entries,
            &cfg,
            false,
            Arc::new(AtomicBool::new(false)),
            |_| {},
            |_| {},
        )
        .await;
    assert!(ro_status.read_only_skipped);
    assert_eq!(backend.state.lock().unwrap().download_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn thumbnail_cache_prefers_img_cache_persists_l2_and_blocks_traversal() {
    let backend = Arc::new(FakeBackend::new());
    let cache_dir = TempDir::new().unwrap();
    let local_root = TempDir::new().unwrap();

    let png_bytes = make_gradient_png_bytes(300, 600);
    {
        let mut st = backend.state.lock().unwrap();
        st.put_file("cloud", "album/.img/cached_preview.png", png_bytes.clone(), 1_700_000_000_000);
        st.put_file("cloud", "album/clip.mp4", vec![0; 500], 1_700_000_000_000);
    }

    let thumb_cache = ThumbnailCache::new(
        Arc::clone(&backend) as Arc<dyn RcloneBackend>,
        cache_dir.path(),
        Some(local_root.path().to_path_buf()),
        2,
        16 * 1024 * 1024,
        8 * 1024 * 1024,
    );

    // Video entry with `.img/` poster loads poster thumbnail!
    let clip = FileEntry {
        name: "clip.mp4".to_string(),
        path: "album/clip.mp4".to_string(),
        size: 500,
        mime_type: "video/mp4".to_string(),
        mod_time_millis: 1_700_000_000_000,
        is_dir: false,
    };
    let thumb = thumb_cache
        .load_thumbnail("cloud", &clip, 240, Some("album/.img/cached_preview.png"))
        .await
        .expect("load video poster thumbnail");
    assert!(thumb.height > thumb.width);
    assert_eq!(backend.state.lock().unwrap().download_calls.load(Ordering::SeqCst), 1);

    // Second instance with empty memory cache hits L2 disk cache with ZERO additional downloads!
    let thumb_cache_2 = ThumbnailCache::new(
        Arc::clone(&backend) as Arc<dyn RcloneBackend>,
        cache_dir.path(),
        Some(local_root.path().to_path_buf()),
        2,
        16 * 1024 * 1024,
        8 * 1024 * 1024,
    );
    let thumb2 = thumb_cache_2
        .load_thumbnail("cloud", &clip, 240, Some("album/.img/cached_preview.png"))
        .await
        .expect("L2 disk hit");
    assert_eq!(thumb2.width, thumb.width);
    assert_eq!(backend.state.lock().unwrap().download_calls.load(Ordering::SeqCst), 1);

    // Local fast path traversal check must block `../../etc/passwd`
    let outside = local_root.path().parent().unwrap().join("secret_escape.txt");
    let _ = fs::write(&outside, b"nope");
    assert!(resolve_safe_local_file(local_root.path(), "../secret_escape.txt").is_none());
    let _ = fs::remove_file(&outside);
    let inside = local_root.path().join("ok.txt");
    fs::write(&inside, b"ok").unwrap();
    assert!(resolve_safe_local_file(local_root.path(), "ok.txt").is_some());
    assert!(PathBuf::from(&inside).exists());
}

#[derive(Default)]
struct SlowFirstFolderCompressor {
    first_item_started: Arc<tokio::sync::Notify>,
    saw_first: AtomicBool,
}

#[async_trait]
impl MediaCompressionEngine for SlowFirstFolderCompressor {
    async fn compress_image(
        &self,
        source_file: &Path,
        dest_file: &Path,
        image_algorithm: ImageCompressionAlgorithm,
        _quality_percent: u8,
        _max_dimension_px: u32,
    ) -> Result<CompressedOutput, String> {
        let len = fs::metadata(source_file).map(|m| m.len()).unwrap_or(0);
        if len == 4000 {
            if !self.saw_first.swap(true, Ordering::SeqCst) {
                self.first_item_started.notify_one();
                // Yield briefly so caller opens Priority folder cleanly while SlowAlbum is active.
                tokio::time::sleep(std::time::Duration::from_millis(60)).await;
            } else {
                tokio::time::sleep(std::time::Duration::from_millis(15)).await;
            }
        }
        let payload = b"compressed-img".to_vec();
        fs::write(dest_file, &payload).map_err(|e| e.to_string())?;
        Ok(CompressedOutput {
            output_file: dest_file.to_path_buf(),
            size_bytes: payload.len() as i64,
            mime_type: image_algorithm.mime_type().to_string(),
        })
    }

    async fn compress_video(
        &self,
        _source_file: &Path,
        dest_file: &Path,
        _algorithm: VideoCompressionAlgorithm,
        _quality_percent: u8,
        _max_width_px: u32,
    ) -> Result<CompressedOutput, String> {
        let payload = b"stub-video".to_vec();
        fs::write(dest_file, &payload).map_err(|e| e.to_string())?;
        Ok(CompressedOutput {
            output_file: dest_file.to_path_buf(),
            size_bytes: payload.len() as i64,
            mime_type: "video/mp4".to_string(),
        })
    }

    async fn extract_video_poster(
        &self,
        _source_file_or_url: &str,
        _is_http_url: bool,
        _dest_file: &Path,
        _image_algorithm: ImageCompressionAlgorithm,
        _quality_percent: u8,
        _max_dimension_px: u32,
    ) -> Result<Option<CompressedOutput>, String> {
        Ok(None)
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn priority_scheduler_preempts_for_open_folder_resumes_visited_and_crawls_subfolders() {

    let backend = Arc::new(FakeBackend::new());
    let first_started = Arc::new(tokio::sync::Notify::new());
    let compressor = Arc::new(SlowFirstFolderCompressor {
        first_item_started: Arc::clone(&first_started),
        saw_first: AtomicBool::new(false),
    });
    let work = TempDir::new().unwrap();

    {
        let mut st = backend.state.lock().unwrap();
        st.put_file("cloud", "album_slow/slow_1.jpg", vec![1; 4000], 1_700_000_000_000);
        st.put_file("cloud", "album_slow/slow_2.jpg", vec![2; 4000], 1_700_000_000_000);
        st.put_file("cloud", "album_slow/slow_3.jpg", vec![3; 4000], 1_700_000_000_000);
        st.put_file("cloud", "album_slow/nested/deep.png", vec![4; 4000], 1_700_000_000_000);
        st.put_file("cloud", "album_slow/.git/ignore.png", vec![5; 4000], 1_700_000_000_000);
        st.put_file("cloud", "album_slow/node_modules/skip.png", vec![6; 4000], 1_700_000_000_000);

        st.put_file("cloud", "album_priority/fast_1.jpg", vec![7; 3000], 1_700_000_000_000);
        st.put_file("cloud", "album_priority/fast_2.jpg", vec![8; 3000], 1_700_000_000_000);
    }

    let mgr = Arc::new(FolderMediaCacheManager::new(
        Arc::clone(&backend) as Arc<dyn RcloneBackend>,
        Arc::clone(&compressor) as Arc<dyn MediaCompressionEngine>,
        work.path(),
        None,
    ));

    let completion_order = Arc::new(Mutex::new(Vec::<String>::new()));
    let comp_clone = Arc::clone(&completion_order);

    let cfg = MediaCacheConfig {
        enabled: true,
        background_crawl_enabled: true,
        parallel_jobs: 1,
        ..Default::default()
    };

    let scheduler = PriorityMediaCacheScheduler::new(
        Arc::clone(&mgr),
        tokio::runtime::Handle::current(),
        cfg,
        Arc::new(|_, _, _| {}),
        Arc::new(move |_, path, status| {
            let expected = match path.as_str() {
                "album_priority" => Some(2usize),
                "album_slow" => Some(3usize),
                "album_slow/nested" => Some(1usize),
                _ => None,
            };
            if let Some(exp) = expected {
                if !status.is_syncing && status.cached_item_count == exp {
                    let mut list = comp_clone.lock().unwrap();
                    if !list.contains(&path) {
                        list.push(path);
                    }
                }
            }
        }),
        Arc::new(|_| {}),
    );

    let slow_entries = backend.state.lock().unwrap().list_entries("cloud", "album_slow");
    let priority_entries = backend.state.lock().unwrap().list_entries("cloud", "album_priority");

    // 1. Open slow album first
    scheduler.open_folder("cloud", "album_slow", &slow_entries, false);
    first_started.notified().await;

    // 2. Immediately navigate into album_priority -> must preempt album_slow and finish FIRST!
    scheduler.open_folder("cloud", "album_priority", &priority_entries, false);

    // 3. Wait until album_priority, resumed album_slow, AND never-visited album_slow/nested all finish!
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let len = completion_order.lock().unwrap().len();
        if len >= 3 || tokio::time::Instant::now() >= deadline {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }

    let order = completion_order.lock().unwrap().clone();
    assert_eq!(
        order.first().map(String::as_str),
        Some("album_priority"),
        "Currently open folder must complete FIRST ahead of preempted folder: {:?}",
        order
    );
    assert!(
        order.contains(&"album_slow".to_string()),
        "Preempted visited folder must auto-resume in background: {:?}",
        order
    );
    assert!(
        order.contains(&"album_slow/nested".to_string()),
        "Unvisited crawlable subfolder must be auto-cached in background: {:?}",
        order
    );

    // Hidden .git and node_modules must NEVER be crawled
    let st = backend.state.lock().unwrap();
    assert!(!st.dirs.contains("cloud::album_slow/.git/.img"));
    assert!(!st.dirs.contains("cloud::album_slow/node_modules/.img"));
    assert!(st.files.contains_key(&format!("cloud::album_slow/.img/{}", MEDIA_CACHE_MANIFEST_NAME)));
    assert!(st.files.contains_key(&format!("cloud::album_slow/nested/.img/{}", MEDIA_CACHE_MANIFEST_NAME)));
}

#[tokio::test]
async fn enabling_media_cache_reuses_existing_img_and_on_demand_cache() {
    let backend = Arc::new(FakeBackend::new());
    let compressor = Arc::new(StubCompressor::default());
    let work_dir = TempDir::new().unwrap();
    {
        let mut st = backend.state.lock().unwrap();
        st.put_file("cloud", "gallery/a.jpg", vec![1u8; 1000], 1_700_000_000_000);
        st.put_file("cloud", "gallery/b.jpg", vec![2u8; 1200], 1_700_000_000_000);
    }

    let mgr = FolderMediaCacheManager::new(
        Arc::clone(&backend) as Arc<dyn RcloneBackend>,
        Arc::clone(&compressor) as Arc<dyn MediaCompressionEngine>,
        work_dir.path(),
        None,
    );
    let cfg = MediaCacheConfig {
        enabled: true,
        ..Default::default()
    };

    // 1. On-demand single image cache (used by Image Viewer sequential strip)
    let entries_before = backend.state.lock().unwrap().list_entries("cloud", "gallery");
    let a_entry = entries_before.iter().find(|e| e.name == "a.jpg").unwrap().clone();
    let rec = mgr
        .cache_single_image_if_needed("cloud", "gallery", &a_entry, &cfg, None, |_| {})
        .await;
    assert!(rec.is_some());
    assert_eq!(compressor.image_calls.load(Ordering::SeqCst), 1);

    // 2. Syncing folder with STALE entries snapshot missing `.img` still finds `.img`, skips `a.jpg`, and only compresses `b.jpg`.
    let status = mgr
        .sync_folder(
            "cloud",
            "gallery",
            &entries_before,
            &cfg,
            false,
            Arc::new(AtomicBool::new(false)),
            |_| {},
            |_| {},
        )
        .await;
    assert_eq!(status.cached_item_count, 2);
    assert_eq!(status.processed_count, 1);
    assert_eq!(compressor.image_calls.load(Ordering::SeqCst), 2);

    // 3. Fresh manager turning `.img` caching ON with stale snapshot performs ZERO compressions.
    let mgr2 = FolderMediaCacheManager::new(
        Arc::clone(&backend) as Arc<dyn RcloneBackend>,
        Arc::clone(&compressor) as Arc<dyn MediaCompressionEngine>,
        work_dir.path(),
        None,
    );
    let status2 = mgr2
        .sync_folder(
            "cloud",
            "gallery",
            &entries_before,
            &cfg,
            false,
            Arc::new(AtomicBool::new(false)),
            |_| {},
            |_| {},
        )
        .await;
    assert_eq!(status2.cached_item_count, 2);
    assert_eq!(status2.processed_count, 0);
    assert_eq!(compressor.image_calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn load_existing_manifest_fast_populates_without_auto_sync() {
    let backend = Arc::new(FakeBackend::new());
    let compressor = Arc::new(StubCompressor::default());
    let work_dir = TempDir::new().unwrap();
    {
        let mut st = backend.state.lock().unwrap();
        st.put_file("cloud", "album/shot.jpg", vec![1u8; 4000], 1_700_000_000_000);
        st.dirs.insert("cloud::album/.img".into());
        let manifest = MediaCacheManifest {
            schema_version: 1,
            updated_at_millis: 1000,
            entries: std::collections::BTreeMap::from([(
                "shot.jpg".to_string(),
                mobile_rclone_desktop::models::CachedMediaEntry {
                    source_name: "shot.jpg".into(),
                    source_size: 4000,
                    source_mod_time_millis: 1_700_000_000_000,
                    media_kind: mobile_rclone_desktop::models::MediaKind::Image,
                    cached_file_name: "shot.jpg.webp".into(),
                    cached_mime_type: "image/webp".into(),
                    cached_size: 320,
                    poster_file_name: String::new(),
                    poster_size: 0,
                    settings_fingerprint: "fp".into(),
                    updated_at_millis: 1000,
                },
            )]),
        };
        let raw = serde_json::to_string(&manifest).unwrap();
        st.put_file(
            "cloud",
            &format!("album/.img/{}", MEDIA_CACHE_MANIFEST_NAME),
            raw.into_bytes(),
            1_700_000_000_000,
        );
    }

    let mgr = FolderMediaCacheManager::new(
        Arc::clone(&backend) as Arc<dyn RcloneBackend>,
        Arc::clone(&compressor) as Arc<dyn MediaCompressionEngine>,
        work_dir.path(),
        None,
    );
    let entries = backend.state.lock().unwrap().list_entries("cloud", "album");
    let loaded = mgr.load_existing_manifest_fast("cloud", "album", &entries).await;
    assert!(loaded.entries.contains_key("shot.jpg"));
    assert_eq!(compressor.image_calls.load(Ordering::SeqCst), 0);
}

#[test]
fn cache_places_cover_whole_remotes_or_folders_but_never_local() {
    let everywhere = MediaCacheConfig::default();
    assert!(everywhere.covers("cloud", "") && everywhere.covers("cloud", "a/b"));
    assert!(!everywhere.covers("local", "") && !everywhere.covers("local", "Pictures"));

    let chosen = MediaCacheConfig {
        all_remotes: false,
        locations: vec![
            CacheLocation::new("photos", ""),
            CacheLocation::new("cloud", "/Albums/2025/"),
            CacheLocation::new("cloud", "Albums/2025"),
            CacheLocation::new("local", "Pictures"),
        ],
        ..Default::default()
    }
    .normalized();
    assert_eq!(chosen.locations.len(), 2, "duplicates and local are dropped");
    assert!(chosen.covers("photos", "") && chosen.covers("photos", "any/folder"));
    assert!(chosen.covers("cloud", "Albums/2025") && chosen.covers("cloud", "Albums/2025/May"));
    assert!(!chosen.covers("cloud", "") && !chosen.covers("cloud", "Albums"));
    assert!(!chosen.covers("cloud", "Albums/2025-old"));
    assert!(!chosen.covers("local", "Pictures") && !chosen.covers("other", ""));

    // Settings saved by an older version keep caching every online remote.
    let mut old = serde_json::to_value(&everywhere).unwrap();
    old.as_object_mut().unwrap().remove("all_remotes");
    old.as_object_mut().unwrap().remove("locations");
    assert_eq!(serde_json::from_value::<MediaCacheConfig>(old).unwrap(), everywhere);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn scheduler_caches_only_the_chosen_folder_below_an_open_one() {

    let backend = Arc::new(FakeBackend::new());
    {
        let mut st = backend.state.lock().unwrap();
        for path in ["top.jpg", "yes/a.jpg", "yes/sub/b.jpg", "no/c.jpg"] {
            st.put_file("cloud", path, vec![1; 4000], 1_700_000_000_000);
        }
    }
    let work = TempDir::new().unwrap();
    let mgr = Arc::new(FolderMediaCacheManager::new(
        Arc::clone(&backend) as Arc<dyn RcloneBackend>,
        Arc::new(StubCompressor::default()),
        work.path(),
        None,
    ));
    let cfg = MediaCacheConfig {
        enabled: true,
        all_remotes: false,
        locations: vec![CacheLocation::new("cloud", "yes")],
        ..Default::default()
    };
    let scheduler = PriorityMediaCacheScheduler::new(
        mgr,
        tokio::runtime::Handle::current(),
        cfg.clone(),
        Arc::new(|_, _, _| {}),
        Arc::new(|_, _, _| {}),
        Arc::new(|_| {}),
    );
    let cached = |path: &str| {
        let key = format!("cloud::{path}.img/{MEDIA_CACHE_MANIFEST_NAME}");
        backend.state.lock().unwrap().files.contains_key(&key)
    };
    let wait_for = |path: &'static str| {
        let cached = &cached;
        async move {
            for _ in 0..250 {
                if cached(path) {
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            panic!("{path} was not cached");
        }
    };

    let root = backend.state.lock().unwrap().list_entries("cloud", "");
    scheduler.open_folder("cloud", "", &root, false);
    wait_for("yes/").await;
    wait_for("yes/sub/").await;
    assert!(!cached("") && !cached("no/"));

    // Choosing every remote takes effect at once.
    scheduler.update_config(MediaCacheConfig { all_remotes: true, ..cfg });
    scheduler.open_folder("cloud", "", &root, false);
    wait_for("").await;
    wait_for("no/").await;
}

#[test]
fn uploads_run_in_parallel_up_to_the_setting_and_survive_a_pause() {
    use mobile_rclone_desktop::models::TransferBatchStatus;
    use mobile_rclone_desktop::state::DesktopAppState;
    use mobile_rclone_desktop::thumbnail_cache::ThumbnailCache;
    use mobile_rclone_desktop::vault_seed::DesktopPaths;
    use std::time::Duration;

    let tmp = TempDir::new().unwrap();
    let source = tmp.path().join("stuff");
    std::fs::create_dir_all(&source).unwrap();
    for i in 0..40 {
        std::fs::write(source.join(format!("{i:02}.bin")), vec![i as u8; 100]).unwrap();
    }
    let rt = tokio::runtime::Runtime::new().unwrap();
    let fake = Arc::new(FakeBackend::new());
    let backend = Arc::clone(&fake) as Arc<dyn RcloneBackend>;
    let paths = DesktopPaths::resolve(Some(&tmp.path().join("data")), Some(tmp.path()));
    let new_state = || {
        DesktopAppState::new(
            Arc::clone(&backend),
            paths.clone(),
            rt.handle().clone(),
            Arc::new(ThumbnailCache::new(Arc::clone(&backend), &paths.cache_dir, None, 2, 1 << 24, 1024)),
            Arc::new(FolderMediaCacheManager::new(
                Arc::clone(&backend),
                Arc::new(StubCompressor::default()),
                &paths.cache_dir,
                None,
            )),
        )
    };
    let mut app = new_state();
    assert_eq!((app.parallel_uploads(), app.parallel_downloads()), (4, 4));
    app.set_parallel_files(3, 9999);
    let reopened = new_state();
    assert_eq!((reopened.parallel_uploads(), reopened.parallel_downloads()), (3, 1000));

    app.current_remote = "cloud".to_string();
    let wait_until = |app: &mut DesktopAppState, what: &str, ok: &dyn Fn(&DesktopAppState) -> bool| {
        for _ in 0..500 {
            app.poll_messages();
            if ok(app) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("timed out: {what}: {:?}", app.batches);
    };
    app.upload_host_paths(vec![source]);
    wait_until(&mut app, "some files done", &|a| a.batches[0].completed_files >= 4);
    let id = app.batches[0].id.clone();
    app.pause_batch(&id);
    wait_until(&mut app, "paused", &|_| fake.uploads.lock().unwrap().0 == 0);
    std::thread::sleep(Duration::from_millis(60));
    app.poll_messages();
    let batch = &app.batches[0];
    assert_eq!(batch.status, TransferBatchStatus::Paused);
    assert!(batch.completed_files < 40, "pausing must hold back the rest");

    app.set_parallel_files(6, 4);
    app.resume_batch(&id);
    wait_until(&mut app, "completed", &|a| a.batches[0].status == TransferBatchStatus::Completed);
    let batch = &app.batches[0];
    assert_eq!((batch.completed_files, batch.failed_files), (40, 0));
    assert_eq!(batch.completed_bytes, 4000);
    assert_eq!(fake.uploads.lock().unwrap().1, 6, "most files at once");
    let st = fake.state.lock().unwrap();
    assert_eq!(st.files.keys().filter(|k| k.starts_with("cloud::stuff/")).count(), 40);
}

/// Takes a while for every picture and counts how many run at once.
#[derive(Default)]
struct SlowCompressor {
    running: AtomicUsize,
    most: AtomicUsize,
    calls: AtomicUsize,
    millis: u64,
}

#[async_trait]
impl MediaCompressionEngine for SlowCompressor {
    async fn compress_image(
        &self,
        _source_file: &Path,
        dest_file: &Path,
        algorithm: ImageCompressionAlgorithm,
        _quality_percent: u8,
        _max_dimension_px: u32,
    ) -> Result<CompressedOutput, String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let now = self.running.fetch_add(1, Ordering::SeqCst) + 1;
        self.most.fetch_max(now, Ordering::SeqCst);
        tokio::time::sleep(std::time::Duration::from_millis(self.millis)).await;
        self.running.fetch_sub(1, Ordering::SeqCst);
        fs::write(dest_file, b"copy").map_err(|e| e.to_string())?;
        Ok(CompressedOutput {
            output_file: dest_file.to_path_buf(),
            size_bytes: 4,
            mime_type: algorithm.mime_type().to_string(),
        })
    }

    async fn compress_video(
        &self,
        _: &Path,
        _: &Path,
        _: VideoCompressionAlgorithm,
        _: u8,
        _: u32,
    ) -> Result<CompressedOutput, String> {
        Err("no videos here".to_string())
    }

    async fn extract_video_poster(
        &self,
        _: &str,
        _: bool,
        _: &Path,
        _: ImageCompressionAlgorithm,
        _: u8,
        _: u32,
    ) -> Result<Option<CompressedOutput>, String> {
        Ok(None)
    }
}

/// A scheduler over a fake remote with these pictures, and every progress report it makes.
struct CacheRig {
    backend: Arc<FakeBackend>,
    compressor: Arc<SlowCompressor>,
    manager: Arc<FolderMediaCacheManager>,
    scheduler: PriorityMediaCacheScheduler,
    reports: Arc<Mutex<Vec<BackgroundCacheStatus>>>,
    _work: TempDir,
}

impl CacheRig {
    fn new(files: &[String], millis: u64, cfg: MediaCacheConfig) -> Self {
        let backend = Arc::new(FakeBackend::new());
        for path in files {
            let mut st = backend.state.lock().unwrap();
            st.put_file("cloud", path, vec![1; 4000], 1_600_000_000_000);
        }
        let compressor = Arc::new(SlowCompressor { millis, ..Default::default() });
        let work = TempDir::new().unwrap();
        let manager = Arc::new(FolderMediaCacheManager::new(
            Arc::clone(&backend) as Arc<dyn RcloneBackend>,
            Arc::clone(&compressor) as Arc<dyn MediaCompressionEngine>,
            work.path(),
            None,
        ));
        let reports = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&reports);
        let scheduler = PriorityMediaCacheScheduler::new(
            Arc::clone(&manager),
            tokio::runtime::Handle::current(),
            cfg,
            Arc::new(|_, _, _| {}),
            Arc::new(|_, _, _| {}),
            Arc::new(move |status| sink.lock().unwrap().push(status)),
        );
        Self { backend, compressor, manager, scheduler, reports, _work: work }
    }

    fn open(&self, path: &str) {
        let entries = self.backend.state.lock().unwrap().list_entries("cloud", path);
        self.scheduler.open_folder("cloud", path, &entries, false);
    }

    fn files(&self) -> Vec<String> {
        let st = self.backend.state.lock().unwrap();
        let mut names: Vec<String> =
            st.files.keys().chain(&st.dirs).map(|k| k.replace("cloud::", "")).collect();
        names.sort();
        names
    }

    async fn wait(&self, what: &str, done: impl Fn(&Self) -> bool) {
        for _ in 0..500 {
            if done(self) {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("waited too long: {what}; last report {:?}", self.reports.lock().unwrap().last());
    }

    async fn wait_until_idle(&self) {
        self.wait("idle", |rig| {
            rig.reports.lock().unwrap().last().is_some_and(|s| !s.is_running && s.total_files > 0)
        })
        .await;
    }
}

fn caching() -> MediaCacheConfig {
    MediaCacheConfig { enabled: true, ..Default::default() }
}

fn numbered(folder: &str, count: usize) -> Vec<String> {
    (0..count).map(|i| format!("{folder}/{i}.jpg")).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn moving_a_folder_pauses_caching_and_never_brings_the_folder_back() {
    let files = [numbered("trip", 6), numbered("trip/day 1", 4), numbered("other", 3)].concat();
    let rig = CacheRig::new(&files, 80, caching());
    rig.open("trip");
    rig.wait("first copy", |r| r.files().iter().any(|f| f.starts_with("trip/.img/"))).await;
    rig.wait("work in flight", |r| r.compressor.running.load(Ordering::SeqCst) > 0).await;

    let paths = vec![("cloud".to_string(), "trip".to_string()), ("cloud".into(), "old/trip".into())];
    let waiting = rig.scheduler.begin_file_operation(paths).await;
    let before = rig.files();
    // Even a slow move sees no writes, and the viewer can't write either.
    let entries = rig.backend.state.lock().unwrap().list_entries("cloud", "trip");
    let uncached = |e: &&FileEntry| rig.manager.get_cached_entry("cloud", "trip", &e.name).is_none();
    let entry = entries.iter().filter(|e| !e.is_dir).find(uncached).unwrap().clone();
    let cfg = caching();
    let cached = rig.manager.cache_single_image_if_needed("cloud", "trip", &entry, &cfg, None, |_| {});
    assert!(cached.await.is_none());
    rig.open("other");
    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    assert_eq!(rig.files(), before);
    let paused = rig.reports.lock().unwrap().last().cloned().unwrap();
    assert_eq!(paused.paused, Some(CachePause::FileOperation));

    rig.backend.move_item("cloud", "trip", "cloud", "old/trip", true).await.unwrap();
    drop(waiting);
    rig.wait_until_idle().await;
    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    let files = rig.files();
    assert!(!files.iter().any(|f| f == "trip" || f.starts_with("trip/")), "{files:?}");
    assert!(files.contains(&format!("other/.img/{MEDIA_CACHE_MANIFEST_NAME}")));

    // At its new place the folder is completed.
    rig.open("old/trip");
    rig.wait("copies at the new place", |r| {
        r.files().iter().filter(|f| f.starts_with("old/trip/") && f.ends_with(".webp")).count() == 10
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_moved_by_another_app_is_not_recreated() {
    let rig = CacheRig::new(&numbered("trip", 3), 120, caching());
    rig.open("trip");
    rig.wait("work in flight", |r| r.compressor.running.load(Ordering::SeqCst) > 0).await;
    rig.backend.move_item("cloud", "trip", "cloud", "elsewhere", true).await.unwrap();
    rig.wait_until_idle().await;
    assert!(!rig.files().iter().any(|f| f.starts_with("trip")), "{:?}", rig.files());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn copies_made_with_other_settings_stay_until_a_refresh_of_all_subfolders() {
    let files = [numbered("a", 2), numbered("a/b", 2), numbered("a/b/c", 1)].concat();
    let rig = CacheRig::new(&files, 1, caching());
    rig.open("a");
    rig.wait_until_idle().await;
    let calls = || rig.compressor.calls.load(Ordering::SeqCst);
    assert_eq!(calls(), 5);
    let first = rig.files();

    // Another client with other settings opens the same folders, and even without the manifest it
    // finds the copies.
    let jpeg = MediaCacheConfig {
        image_algorithm: ImageCompressionAlgorithm::Jpeg,
        image_quality_percent: 30,
        ..caching()
    };
    let manifest = format!("cloud::a/.img/{MEDIA_CACHE_MANIFEST_NAME}");
    rig.backend.state.lock().unwrap().files.remove(&manifest);
    let work = TempDir::new().unwrap();
    let other = FolderMediaCacheManager::new(
        Arc::clone(&rig.backend) as Arc<dyn RcloneBackend>,
        Arc::clone(&rig.compressor) as Arc<dyn MediaCompressionEngine>,
        work.path(),
        None,
    );
    for folder in ["a", "a/b", "a/b/c"] {
        let entries = rig.backend.list("cloud", folder).await.unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let status =
            other.sync_folder("cloud", folder, &entries, &jpeg, false, stop, |_| {}, |_| {}).await;
        assert!(status.cached_item_count > 0 && status.total_to_process == 0, "{folder}: {status:?}");
    }
    assert_eq!(calls(), 5);
    assert_eq!(rig.files(), first, "nothing is deleted or added");

    // Refreshing makes everything again, in all levels, and removes the old format.
    rig.scheduler.update_config(jpeg);
    rig.scheduler.refresh_folder("cloud", "a");
    rig.wait("refresh", |r| r.files().iter().filter(|f| f.ends_with(".jpg.jpg")).count() == 5).await;
    rig.wait_until_idle().await;
    assert_eq!(calls(), 10);
    assert!(!rig.files().iter().any(|f| f.ends_with(".webp")), "{:?}", rig.files());

    // Opening the folder again leaves the new copies alone.
    rig.open("a");
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert_eq!(calls(), 10);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn converts_several_files_at_once_and_reports_one_progress_for_all_folders() {
    let files = [numbered("a", 9), numbered("a/b", 5), numbered("a/c", 4)].concat();
    let rig = CacheRig::new(&files, 25, caching());
    rig.open("a");
    rig.wait_until_idle().await;
    assert_eq!(rig.compressor.most.load(Ordering::SeqCst), 3, "the default");
    {
        let reports = rig.reports.lock().unwrap();
        let last = reports.last().unwrap();
        assert_eq!((last.processed_files, last.total_files), (18, 18));
        // The folder itself comes first, then it says that the rest is for other ones.
        let working = |s: &&BackgroundCacheStatus| s.is_running && s.total_files > 0;
        let elsewhere: Vec<bool> = reports.iter().filter(working).map(|s| s.elsewhere).collect();
        assert!(!elsewhere[0] && *elsewhere.last().unwrap() && elsewhere.is_sorted(), "{elsewhere:?}");
        assert!(reports.iter().filter(working).all(|s| s.processed_files >= 9 || !s.elsewhere));
        assert!(reports.iter().all(|s| s.processed_files <= s.total_files));
        assert!(reports.windows(2).all(|w| w[0].processed_files <= w[1].processed_files));
    }

    // The setting applies right away, also when it is one.
    let rig = CacheRig::new(&numbered("a", 5), 20, MediaCacheConfig { parallel_jobs: 1, ..caching() });
    rig.open("a");
    rig.wait_until_idle().await;
    assert_eq!(rig.compressor.most.load(Ordering::SeqCst), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn transfers_and_videos_pause_the_work_and_it_continues_afterwards() {
    let rig = CacheRig::new(&numbered("a", 12), 20, caching());
    rig.scheduler.set_paused(CachePause::Transfer, true);
    rig.open("a");
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert_eq!(rig.compressor.calls.load(Ordering::SeqCst), 0);
    rig.scheduler.set_paused(CachePause::Transfer, false);
    rig.wait("start", |r| r.compressor.calls.load(Ordering::SeqCst) > 0).await;

    rig.scheduler.set_paused(CachePause::Playback, true);
    rig.wait("files in work to end", |r| r.compressor.running.load(Ordering::SeqCst) == 0).await;
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    let calls = rig.compressor.calls.load(Ordering::SeqCst);
    assert!(calls < 12);
    let report = rig.reports.lock().unwrap().last().cloned().unwrap();
    assert_eq!((report.paused, report.total_files), (Some(CachePause::Playback), 12));
    rig.scheduler.set_paused(CachePause::Playback, false);
    rig.wait_until_idle().await;
    assert_eq!(rig.compressor.calls.load(Ordering::SeqCst), 12, "nothing is converted twice");
    let report = rig.reports.lock().unwrap().last().cloned().unwrap();
    assert_eq!((report.processed_files, report.total_files), (12, 12));
}

/// Opens the app again: a new manager without memory, on the same storage and the same computer.
async fn sync_after_restart(rig: &CacheRig, folder: &str, retry: bool) -> usize {
    let before = rig.compressor.calls.load(Ordering::SeqCst);
    let manager = FolderMediaCacheManager::new(
        Arc::clone(&rig.backend) as Arc<dyn RcloneBackend>,
        Arc::clone(&rig.compressor) as Arc<dyn MediaCompressionEngine>,
        rig._work.path(),
        None,
    );
    let entries = rig.backend.state.lock().unwrap().list_entries("cloud", folder);
    let stop = Arc::new(AtomicBool::new(false));
    manager.sync_folder("cloud", folder, &entries, &caching(), retry, stop, |_| {}, |_| {}).await;
    rig.compressor.calls.load(Ordering::SeqCst) - before
}

fn set_dates(rig: &CacheRig, millis: i64) {
    let mut st = rig.backend.state.lock().unwrap();
    st.files.iter_mut().filter(|(k, _)| !k.contains(".img")).for_each(|(_, f)| f.1 = millis);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn copies_stay_when_another_connection_reports_other_dates() {
    let rig = CacheRig::new(&numbered("a", 4), 1, caching());
    rig.open("a");
    rig.wait_until_idle().await;
    // The upload date, a date in another time zone, and none at all.
    for date in [1_650_000_000_000, 1_600_000_000_000 - 7_200_000, 0] {
        set_dates(&rig, date);
        assert_eq!(sync_after_restart(&rig, "a", false).await, 0, "date {date}");
    }
    // Files that were changed after their copy was made get a new one.
    set_dates(&rig, chrono::Utc::now().timestamp_millis() + 60_000);
    assert_eq!(sync_after_restart(&rig, "a", false).await, 4);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_lookup_does_not_count_as_an_empty_cache() {
    let rig = CacheRig::new(&numbered("a", 4), 1, caching());
    rig.open("a");
    rig.wait_until_idle().await;
    let before = rig.files();
    for unreachable in ["a/.img", MEDIA_CACHE_MANIFEST_NAME] {
        // The date rules out that the copies are found again without the manifest.
        set_dates(&rig, 1_710_000_000_000);
        *rig.backend.unreachable.lock().unwrap() = Some(unreachable);
        assert_eq!(sync_after_restart(&rig, "a", false).await, 0, "{unreachable}");
        rig.open("a");
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        *rig.backend.unreachable.lock().unwrap() = None;
        assert_eq!(rig.compressor.calls.load(Ordering::SeqCst), 4, "{unreachable}");
        assert_eq!(rig.files(), before);
    }
    assert_eq!(sync_after_restart(&rig, "a", false).await, 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn files_that_cannot_be_converted_are_not_tried_at_every_start() {
    // The compressor of the rig can't read videos.
    let rig = CacheRig::new(&["a/clip.mp4".to_string()], 1, caching());
    let downloads = || rig.backend.state.lock().unwrap().download_calls.load(Ordering::SeqCst);
    // A second try, in case it was only a hiccup.
    for expected in [1, 2, 2, 2] {
        sync_after_restart(&rig, "a", false).await;
        assert_eq!(downloads(), expected);
    }
    // Asking for it tries again.
    sync_after_restart(&rig, "a", true).await;
    assert_eq!(downloads(), 3);
}
