use crate::backend::RcloneBackend;
use crate::helpers::{
    cache_key_file_name, is_cacheable_media_entry, is_hidden_media_cache_folder, is_image_entry,
    is_inside_media_cache_path, is_video_entry, join_path, media_cache_dir_path,
    should_background_crawl_dir, MEDIA_CACHE_MANIFEST_NAME,
};
use crate::models::{
    BackgroundCacheStatus, CachedMediaEntry, FileEntry, FolderCacheStatus,
    ImageCompressionAlgorithm, MediaCacheConfig, MediaCacheManifest, MediaKind,
    VideoCompressionAlgorithm, LOCAL_REMOTE,
};
use crate::thumbnail_cache::resolve_safe_local_file;
use async_trait::async_trait;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::runtime::Handle;
use tokio::sync::{Mutex as AsyncMutex, Notify};
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct CompressedOutput {
    pub output_file: PathBuf,
    pub size_bytes: i64,
    pub mime_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderCacheDiff {
    pub to_process: Vec<FileEntry>,
    pub up_to_date: BTreeMap<String, CachedMediaEntry>,
    pub orphan_cache_files: Vec<String>,
    pub removed_source_names: Vec<String>,
}

impl FolderCacheDiff {
    pub fn has_work(&self) -> bool {
        !self.to_process.is_empty()
            || !self.orphan_cache_files.is_empty()
            || !self.removed_source_names.is_empty()
    }
}

/// Abstracted media compression engine for images & videos so folder diff/cache logic
/// can be unit-tested deterministically without requiring ffmpeg.
#[async_trait]
pub trait MediaCompressionEngine: Send + Sync {
    async fn compress_image(
        &self,
        source_file: &Path,
        dest_file: &Path,
        algorithm: ImageCompressionAlgorithm,
        quality_percent: u8,
        max_dimension_px: u32,
    ) -> Result<CompressedOutput, String>;

    async fn extract_video_poster(
        &self,
        source_file_or_url: &str,
        is_http_url: bool,
        dest_file: &Path,
        image_algorithm: ImageCompressionAlgorithm,
        quality_percent: u8,
        max_dimension_px: u32,
    ) -> Result<Option<CompressedOutput>, String>;

    async fn compress_video(
        &self,
        source_file: &Path,
        dest_file: &Path,
        algorithm: VideoCompressionAlgorithm,
        quality_percent: u8,
        max_width_px: u32,
    ) -> Result<CompressedOutput, String>;
}

/// Starts building an ffmpeg call. On Windows the app has no console of its own, so without
/// `CREATE_NO_WINDOW` every call would flash a console window.
fn ffmpeg_command() -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new("ffmpeg");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Native Rust image compressor (`image` + `webp` crates) + `ffmpeg`-backed video
/// compressor / HTTP-range poster extractor (gracefully degrading when ffmpeg is absent).
#[derive(Debug, Default, Clone)]
pub struct RustMediaCompressor;

impl RustMediaCompressor {
    pub fn has_ffmpeg() -> bool {
        ffmpeg_command()
            .arg("-version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }

    /// Maps quality percentage (10..95) to ffmpeg CRF (lower CRF = higher quality).
    pub fn quality_to_crf(quality_percent: u8, is_hevc: bool) -> u8 {
        let q = quality_percent.clamp(
            MediaCacheConfig::MIN_QUALITY_PERCENT,
            MediaCacheConfig::MAX_QUALITY_PERCENT,
        ) as f32;
        let norm = (q - 10.0) / 85.0; // 0.0 (smallest) .. 1.0 (sharpest)
        let (max_crf, min_crf) = if is_hevc { (38.0, 20.0) } else { (34.0, 18.0) };
        (max_crf - norm * (max_crf - min_crf)).round() as u8
    }
}

#[async_trait]
impl MediaCompressionEngine for RustMediaCompressor {
    async fn compress_image(
        &self,
        source_file: &Path,
        dest_file: &Path,
        algorithm: ImageCompressionAlgorithm,
        quality_percent: u8,
        max_dimension_px: u32,
    ) -> Result<CompressedOutput, String> {
        let src = source_file.to_path_buf();
        let dst = dest_file.to_path_buf();
        tokio::task::spawn_blocking(move || {
            let img = image::ImageReader::open(&src)
                .map_err(|e| format!("Unable to open image {}: {}", src.display(), e))?
                .with_guessed_format()
                .map_err(|e| format!("Unable to detect image format {}: {}", src.display(), e))?
                .decode()
                .map_err(|e| format!("Unable to decode image {}: {}", src.display(), e))?;
            let scaled = if max_dimension_px > 0 && img.width().max(img.height()) > max_dimension_px
            {
                img.resize(
                    max_dimension_px,
                    max_dimension_px,
                    image::imageops::FilterType::Triangle,
                )
            } else {
                img
            };
            if let Some(parent) = dst.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let q = quality_percent.clamp(
                MediaCacheConfig::MIN_QUALITY_PERCENT,
                MediaCacheConfig::MAX_QUALITY_PERCENT,
            );
            match algorithm {
                ImageCompressionAlgorithm::WebpLossy => {
                    let rgba = scaled.to_rgba8();
                    let encoder = webp::Encoder::from_rgba(rgba.as_raw(), rgba.width(), rgba.height());
                    let mem = encoder.encode(q as f32);
                    fs::write(&dst, &*mem).map_err(|e| e.to_string())?;
                }
                ImageCompressionAlgorithm::WebpLossless => {
                    let rgba = scaled.to_rgba8();
                    let encoder = webp::Encoder::from_rgba(rgba.as_raw(), rgba.width(), rgba.height());
                    let mem = encoder.encode_lossless();
                    fs::write(&dst, &*mem).map_err(|e| e.to_string())?;
                }
                ImageCompressionAlgorithm::Jpeg => {
                    let rgb = scaled.to_rgb8();
                    let mut out = fs::File::create(&dst).map_err(|e| e.to_string())?;
                    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, q);
                    enc.encode_image(&rgb).map_err(|e| e.to_string())?;
                }
                ImageCompressionAlgorithm::Png => {
                    scaled
                        .save_with_format(&dst, image::ImageFormat::Png)
                        .map_err(|e| e.to_string())?;
                }
            }

            // Bloat guard: if same format & output ended up larger than source, keep source copy.
            let src_ext = src
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            let same_fmt = src_ext == algorithm.file_extension()
                || (src_ext == "jpeg" && algorithm == ImageCompressionAlgorithm::Jpeg);
            let src_len = fs::metadata(&src).map(|m| m.len()).unwrap_or(0);
            let dst_len = fs::metadata(&dst).map(|m| m.len()).unwrap_or(0);
            if same_fmt && src_len > 0 && dst_len > src_len {
                let _ = fs::copy(&src, &dst);
            }

            let final_len = fs::metadata(&dst).map(|m| m.len() as i64).unwrap_or(0);
            Ok(CompressedOutput {
                output_file: dst,
                size_bytes: final_len,
                mime_type: algorithm.mime_type().to_string(),
            })
        })
        .await
        .map_err(|e| e.to_string())?
    }

    async fn extract_video_poster(
        &self,
        source_file_or_url: &str,
        _is_http_url: bool,
        dest_file: &Path,
        image_algorithm: ImageCompressionAlgorithm,
        quality_percent: u8,
        max_dimension_px: u32,
    ) -> Result<Option<CompressedOutput>, String> {
        let src = source_file_or_url.to_string();
        let dst = dest_file.to_path_buf();
        tokio::task::spawn_blocking(move || {
            if !Self::has_ffmpeg() {
                return Ok(None);
            }
            if let Some(parent) = dst.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let tmp_png = dst.with_extension("frame.png");
            let status = ffmpeg_command()
                .args([
                    "-y",
                    "-loglevel",
                    "error",
                    "-ss",
                    "00:00:01",
                    "-i",
                    &src,
                    "-frames:v",
                    "1",
                    &tmp_png.to_string_lossy(),
                ])
                .status();

            let ok = status.map(|s| s.success()).unwrap_or(false) && tmp_png.exists();
            if !ok {
                // Retry at timestamp 0 for very short clips (< 1s)
                let _ = ffmpeg_command()
                    .args([
                        "-y",
                        "-loglevel",
                        "error",
                        "-i",
                        &src,
                        "-frames:v",
                        "1",
                        &tmp_png.to_string_lossy(),
                    ])
                    .status();
            }
            if !tmp_png.exists() {
                return Ok(None);
            }
            let poster_algo = if image_algorithm == ImageCompressionAlgorithm::Jpeg {
                ImageCompressionAlgorithm::Jpeg
            } else {
                ImageCompressionAlgorithm::WebpLossy
            };
            let max_dim = if max_dimension_px > 0 {
                max_dimension_px.min(720)
            } else {
                720
            };
            let img = match image::open(&tmp_png) {
                Ok(i) => i,
                Err(_) => {
                    let _ = fs::remove_file(&tmp_png);
                    return Ok(None);
                }
            };
            let _ = fs::remove_file(&tmp_png);
            let scaled = if img.width().max(img.height()) > max_dim {
                img.resize(max_dim, max_dim, image::imageops::FilterType::Triangle)
            } else {
                img
            };
            let q = quality_percent.clamp(
                MediaCacheConfig::MIN_QUALITY_PERCENT,
                MediaCacheConfig::MAX_QUALITY_PERCENT,
            );
            match poster_algo {
                ImageCompressionAlgorithm::Jpeg => {
                    let rgb = scaled.to_rgb8();
                    let mut out = fs::File::create(&dst).map_err(|e| e.to_string())?;
                    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, q);
                    enc.encode_image(&rgb).map_err(|e| e.to_string())?;
                }
                _ => {
                    let rgba = scaled.to_rgba8();
                    let encoder = webp::Encoder::from_rgba(rgba.as_raw(), rgba.width(), rgba.height());
                    let mem = encoder.encode(q as f32);
                    fs::write(&dst, &*mem).map_err(|e| e.to_string())?;
                }
            }
            let len = fs::metadata(&dst).map(|m| m.len() as i64).unwrap_or(0);
            Ok(Some(CompressedOutput {
                output_file: dst,
                size_bytes: len,
                mime_type: poster_algo.mime_type().to_string(),
            }))
        })
        .await
        .map_err(|e| e.to_string())?
    }

    async fn compress_video(
        &self,
        source_file: &Path,
        dest_file: &Path,
        algorithm: VideoCompressionAlgorithm,
        quality_percent: u8,
        max_width_px: u32,
    ) -> Result<CompressedOutput, String> {
        if !algorithm.transcodes_full_video() {
            return Err("Algorithm does not transcode full video".to_string());
        }
        let src = source_file.to_path_buf();
        let dst = dest_file.to_path_buf();
        tokio::task::spawn_blocking(move || {
            if !Self::has_ffmpeg() {
                return Err("ffmpeg not found on PATH; install ffmpeg or choose Poster Thumbnail Only".to_string());
            }
            if let Some(parent) = dst.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let run_encode = |is_hevc: bool| -> Result<(), String> {
                let codec = if is_hevc { "libx265" } else { "libx264" };
                let crf = Self::quality_to_crf(quality_percent, is_hevc).to_string();
                let vf = format!(
                    "scale='min({},iw)':-2",
                    (max_width_px & !1).max(240)
                );
                let out = ffmpeg_command()
                    .args([
                        "-y",
                        "-loglevel",
                        "error",
                        "-i",
                        &src.to_string_lossy(),
                        "-vf",
                        &vf,
                        "-c:v",
                        codec,
                        "-crf",
                        &crf,
                        "-preset",
                        "veryfast",
                        "-c:a",
                        "aac",
                        "-b:a",
                        "128k",
                        "-movflags",
                        "+faststart",
                        &dst.to_string_lossy(),
                    ])
                    .output()
                    .map_err(|e| e.to_string())?;
                if out.status.success() {
                    Ok(())
                } else {
                    Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
                }
            };

            let is_hevc = algorithm == VideoCompressionAlgorithm::H265Hevc;
            if let Err(err) = run_encode(is_hevc) {
                if is_hevc {
                    let _ = fs::remove_file(&dst);
                    run_encode(false)?;
                } else {
                    return Err(err);
                }
            }

            // Bloat guard
            let src_len = fs::metadata(&src).map(|m| m.len()).unwrap_or(0);
            let dst_len = fs::metadata(&dst).map(|m| m.len()).unwrap_or(0);
            if src
                .extension()
                .and_then(|s| s.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("mp4"))
                && src_len > 0
                && dst_len > src_len
            {
                let _ = fs::copy(&src, &dst);
            }
            let final_len = fs::metadata(&dst).map(|m| m.len() as i64).unwrap_or(0);
            Ok(CompressedOutput {
                output_file: dst,
                size_bytes: final_len,
                mime_type: "video/mp4".to_string(),
            })
        })
        .await
        .map_err(|e| e.to_string())?
    }
}

/// Manages per-folder `.img` compressed media caches across any rclone remote
/// (local, S3, WebDAV, Google Drive, and transparently encrypted `crypt` remotes).
pub struct FolderMediaCacheManager {
    backend: Arc<dyn RcloneBackend>,
    compressor: Arc<dyn MediaCompressionEngine>,
    work_dir: PathBuf,
    open_cache_dir: PathBuf,
    local_storage_root: Option<PathBuf>,
    folder_locks: Mutex<HashMap<String, Arc<AsyncMutex<()>>>>,
    manifests: Mutex<HashMap<String, MediaCacheManifest>>,
    read_only_remotes: Mutex<HashSet<String>>,
}

impl FolderMediaCacheManager {
    pub fn new(
        backend: Arc<dyn RcloneBackend>,
        compressor: Arc<dyn MediaCompressionEngine>,
        work_root: &Path,
        local_storage_root: Option<PathBuf>,
    ) -> Self {
        let work_dir = work_root.join("media_cache_work");
        let open_cache_dir = work_root.join("open_cache");
        let _ = fs::create_dir_all(&work_dir);
        Self {
            backend,
            compressor,
            work_dir,
            open_cache_dir,
            local_storage_root,
            folder_locks: Mutex::new(HashMap::new()),
            manifests: Mutex::new(HashMap::new()),
            read_only_remotes: Mutex::new(HashSet::new()),
        }
    }

    fn folder_key(remote: &str, folder_path: &str) -> String {
        format!("{}::{}", remote, folder_path.trim().trim_matches('/'))
    }

    pub fn backend(&self) -> Arc<dyn RcloneBackend> {
        Arc::clone(&self.backend)
    }

    pub fn is_remote_read_only(&self, remote: &str) -> bool {
        self.read_only_remotes
            .lock()
            .map(|ro| ro.contains(remote))
            .unwrap_or(false)
    }

    /// True when the remote keeps its files on this device, under whatever name. Such files are
    /// never cached. When the remotes can't be read, the answer is true to stay on the safe side.
    pub async fn is_local_storage(&self, remote: &str) -> bool {
        if remote == LOCAL_REMOTE {
            return true;
        }
        match self.backend.list_remotes().await {
            Ok(remotes) => remotes
                .iter()
                .any(|r| r.name == remote && (r.is_default_local || r.is_local_storage)),
            Err(_) => true,
        }
    }

    /// The single rule for what may be cached: covered by the settings and not on this device.
    async fn may_cache(&self, config: &MediaCacheConfig, remote: &str, path: &str) -> bool {
        config.enabled && config.covers(remote, path) && !self.is_local_storage(remote).await
    }

    pub fn get_cached_entry(
        &self,
        remote: &str,
        folder_path: &str,
        file_name: &str,
    ) -> Option<CachedMediaEntry> {
        let key = Self::folder_key(remote, folder_path);
        self.manifests
            .lock()
            .ok()?
            .get(&key)?
            .entries
            .get(file_name)
            .cloned()
    }

    pub fn get_cached_thumbnail_path(
        &self,
        remote: &str,
        folder_path: &str,
        file_name: &str,
    ) -> Option<String> {
        let entry = self.get_cached_entry(remote, folder_path, file_name)?;
        let thumb = entry.preferred_thumbnail_file_name();
        if thumb.is_empty() {
            return None;
        }
        Some(join_path(&media_cache_dir_path(folder_path), thumb))
    }

    pub async fn clear_folder_cache(&self, remote: &str, folder_path: &str) -> bool {
        let clean = folder_path.trim().trim_matches('/');
        if is_inside_media_cache_path(clean) {
            return false;
        }
        let key = Self::folder_key(remote, clean);
        let lock = self.folder_lock(&key);
        let _guard = lock.lock().await;
        let cache_dir = media_cache_dir_path(clean);
        let deleted = self.backend.delete(remote, &cache_dir, true).await.is_ok();
        if let Ok(mut map) = self.manifests.lock() {
            map.remove(&key);
        }
        deleted
    }

    fn has_manifest(&self, remote: &str, folder_path: &str) -> bool {
        let key = Self::folder_key(remote, folder_path);
        self.manifests.lock().is_ok_and(|map| map.contains_key(&key))
    }

    fn folder_lock(&self, key: &str) -> Arc<AsyncMutex<()>> {
        let mut locks = self.folder_locks.lock().unwrap();
        locks
            .entry(key.to_string())
            .or_insert_with(|| Arc::new(AsyncMutex::new(())))
            .clone()
    }

    pub async fn load_existing_manifest_fast(
        &self,
        remote: &str,
        folder_path: &str,
        folder_entries: &[FileEntry],
    ) -> MediaCacheManifest {
        let clean = folder_path.trim().trim_matches('/').to_string();
        // Copies that an older version left on this device are not kept up to date: ignore them.
        if is_inside_media_cache_path(&clean)
            || !folder_entries.iter().any(is_hidden_media_cache_folder)
                && !self.has_manifest(remote, &clean)
            || self.is_local_storage(remote).await
        {
            return MediaCacheManifest::default();
        }
        let key = Self::folder_key(remote, &clean);
        if let Ok(map) = self.manifests.lock() {
            if let Some(cached) = map.get(&key) {
                return cached.clone();
            }
        }
        if !folder_entries.iter().any(is_hidden_media_cache_folder) {
            return MediaCacheManifest::default();
        }
        let lock = self.folder_lock(&key);
        let _guard = lock.lock().await;
        if let Ok(map) = self.manifests.lock() {
            if let Some(cached) = map.get(&key) {
                return cached.clone();
            }
        }
        let cache_dir = media_cache_dir_path(&clean);
        let manifest_path = join_path(&cache_dir, MEDIA_CACHE_MANIFEST_NAME);
        let parsed = self
            .backend
            .read_text(remote, &manifest_path, 4 * 1024 * 1024)
            .await
            .ok()
            .and_then(|raw| serde_json::from_str::<MediaCacheManifest>(&raw).ok())
            .unwrap_or_default();
        if !parsed.entries.is_empty() {
            if let Ok(mut map) = self.manifests.lock() {
                map.insert(key, parsed.clone());
            }
        }
        parsed
    }

    pub async fn sync_folder<FM, FP>(
        &self,
        remote: &str,
        folder_path: &str,
        folder_entries: &[FileEntry],
        config: &MediaCacheConfig,
        force_retry_read_only: bool,
        cancel_flag: Arc<AtomicBool>,
        mut on_manifest: FM,
        mut on_progress: FP,
    ) -> FolderCacheStatus
    where
        FM: FnMut(MediaCacheManifest) + Send,
        FP: FnMut(FolderCacheStatus) + Send,
    {
        let cfg = config.normalized();
        let clean = folder_path.trim().trim_matches('/').to_string();
        if is_inside_media_cache_path(&clean) || !self.may_cache(&cfg, remote, &clean).await {
            return FolderCacheStatus {
                remote: remote.to_string(),
                folder_path: clean,
                ..Default::default()
            };
        }

        if force_retry_read_only {
            if let Ok(mut ro) = self.read_only_remotes.lock() {
                ro.remove(remote);
            }
        }
        if self
            .read_only_remotes
            .lock()
            .map(|ro| ro.contains(remote))
            .unwrap_or(false)
        {
            let status = FolderCacheStatus {
                remote: remote.to_string(),
                folder_path: clean,
                read_only_skipped: true,
                ..Default::default()
            };
            on_progress(status.clone());
            return status;
        }

        let key = Self::folder_key(remote, &clean);
        let lock = self.folder_lock(&key);
        let _guard = lock.lock().await;

        let cache_dir = media_cache_dir_path(&clean);
        let manifest_path = join_path(&cache_dir, MEDIA_CACHE_MANIFEST_NAME);
        let has_cache_dir = folder_entries.iter().any(is_hidden_media_cache_folder);
        let media_entries: Vec<FileEntry> = folder_entries
            .iter()
            .filter(|e| is_cacheable_media_entry(e))
            .cloned()
            .collect();

        // No media in folder -> never create `.img`; delete stale `.img` if all media was removed.
        if media_entries.is_empty() {
            if has_cache_dir {
                let _ = self.backend.delete(remote, &cache_dir, true).await;
                if let Ok(mut map) = self.manifests.lock() {
                    map.remove(&key);
                }
                on_manifest(MediaCacheManifest::default());
            }
            let empty = FolderCacheStatus {
                remote: remote.to_string(),
                folder_path: clean,
                ..Default::default()
            };
            on_progress(empty.clone());
            return empty;
        }

        let listed = self.backend.list(remote, &cache_dir).await;
        let existing_cache_entries = listed.unwrap_or_default();
        let dir_already_exists = has_cache_dir || !existing_cache_entries.is_empty();
        let existing_cache_files: HashSet<String> = existing_cache_entries
            .into_iter()
            .filter(|e| !e.is_dir)
            .map(|e| e.name)
            .collect();

        let existing_manifest: MediaCacheManifest =
            if existing_cache_files.contains(MEDIA_CACHE_MANIFEST_NAME) {
                self.backend
                    .read_text(remote, &manifest_path, 4 * 1024 * 1024)
                    .await
                    .ok()
                    .and_then(|raw| serde_json::from_str(&raw).ok())
                    .unwrap_or_default()
            } else {
                MediaCacheManifest::default()
            };

        if !existing_manifest.entries.is_empty() {
            if let Ok(mut map) = self.manifests.lock() {
                map.insert(key.clone(), existing_manifest.clone());
            }
            on_manifest(existing_manifest.clone());
        }

        let diff = Self::compute_folder_diff(
            folder_entries,
            &existing_manifest,
            &existing_cache_files,
            &cfg,
        );

        if !diff.has_work() {
            let done = build_status(remote, &clean, &existing_manifest, false, 0, 0, "", false, None);
            on_progress(done.clone());
            return done;
        }

        if !dir_already_exists {
            if let Err(err) = self.backend.mkdir(remote, &cache_dir).await {
                let msg = err.to_string();
                let ro = Self::is_likely_read_only_error(&msg);
                if ro {
                    if let Ok(mut set) = self.read_only_remotes.lock() {
                        set.insert(remote.to_string());
                    }
                }
                let failed = build_status(
                    remote,
                    &clean,
                    &existing_manifest,
                    false,
                    0,
                    0,
                    "",
                    ro,
                    Some(msg),
                );
                on_progress(failed.clone());
                return failed;
            }
        }

        let mut working = diff.up_to_date.clone();
        let mut dirty = !diff.removed_source_names.is_empty() || !diff.orphan_cache_files.is_empty();
        let mut processed = 0usize;
        let total = diff.to_process.len();
        let mut last_error: Option<String> = None;

        on_progress(build_status(
            remote,
            &clean,
            &MediaCacheManifest {
                schema_version: MediaCacheManifest::CURRENT_SCHEMA_VERSION,
                updated_at_millis: now_millis(),
                entries: working.clone(),
            },
            true,
            0,
            total,
            "",
            false,
            None,
        ));

        for orphan in &diff.orphan_cache_files {
            if cancel_flag.load(Ordering::Relaxed) {
                break;
            }
            let orphan_path = join_path(&cache_dir, orphan);
            let _ = self.backend.delete(remote, &orphan_path, false).await;
        }

        for entry in &diff.to_process {
            if cancel_flag.load(Ordering::Relaxed) {
                break;
            }

            let expected_fp = if is_image_entry(entry) {
                cfg.image_settings_fingerprint()
            } else {
                cfg.video_settings_fingerprint()
            };
            let concurrent_hit = self
                .manifests
                .lock()
                .ok()
                .and_then(|map| map.get(&key).and_then(|m| m.entries.get(&entry.name).cloned()))
                .filter(|rec| rec.matches_source(entry, &expected_fp));
            if let Some(rec) = concurrent_hit {
                working.insert(entry.name.clone(), rec);
                processed += 1;
                continue;
            }

            on_progress(build_status(
                remote,
                &clean,
                &MediaCacheManifest {
                    schema_version: MediaCacheManifest::CURRENT_SCHEMA_VERSION,
                    updated_at_millis: now_millis(),
                    entries: working.clone(),
                },
                true,
                processed,
                total,
                &entry.name,
                false,
                None,
            ));

            match self.process_entry(remote, &cache_dir, entry, &cfg).await {
                Ok(Some(record)) => {
                    working.insert(entry.name.clone(), record);
                    dirty = true;
                    let snapshot = {
                        let mut map = self.manifests.lock().unwrap();
                        let mut merged = map
                            .get(&key)
                            .map(|m| m.entries.clone())
                            .unwrap_or_default();
                        for (k, v) in &working {
                            merged.insert(k.clone(), v.clone());
                        }
                        let snap = MediaCacheManifest {
                            schema_version: MediaCacheManifest::CURRENT_SCHEMA_VERSION,
                            updated_at_millis: now_millis(),
                            entries: merged,
                        };
                        map.insert(key.clone(), snap.clone());
                        snap
                    };
                    on_manifest(snapshot);
                }
                Ok(None) => {}
                Err(err) => {
                    if Self::is_likely_read_only_error(&err) {
                        if let Ok(mut set) = self.read_only_remotes.lock() {
                            set.insert(remote.to_string());
                        }
                        last_error = Some(err);
                        break;
                    }
                    last_error = Some(format!("{}: {}", entry.name, err));
                }
            }

            processed += 1;
            if dirty && processed % 3 == 0 {
                let snap = {
                    let map = self.manifests.lock().unwrap();
                    let mut merged = map
                        .get(&key)
                        .map(|m| m.entries.clone())
                        .unwrap_or_default();
                    for (k, v) in &working {
                        merged.insert(k.clone(), v.clone());
                    }
                    MediaCacheManifest {
                        schema_version: MediaCacheManifest::CURRENT_SCHEMA_VERSION,
                        updated_at_millis: now_millis(),
                        entries: merged,
                    }
                };
                if let Ok(body) = serde_json::to_string(&snap) {
                    let _ = self.backend.write_text(remote, &manifest_path, &body).await;
                    dirty = false;
                }
            }
        }

        let final_manifest = {
            let mut map = self.manifests.lock().unwrap();
            let mut merged = map
                .get(&key)
                .map(|m| m.entries.clone())
                .unwrap_or_default();
            for rm in &diff.removed_source_names {
                merged.remove(rm);
            }
            for (k, v) in working {
                merged.insert(k, v);
            }
            let snap = MediaCacheManifest {
                schema_version: MediaCacheManifest::CURRENT_SCHEMA_VERSION,
                updated_at_millis: now_millis(),
                entries: merged,
            };
            map.insert(key, snap.clone());
            snap
        };
        if dirty {
            if let Ok(body) = serde_json::to_string(&final_manifest) {
                let _ = self.backend.write_text(remote, &manifest_path, &body).await;
            }
        }
        on_manifest(final_manifest.clone());

        let is_ro = self
            .read_only_remotes
            .lock()
            .map(|ro| ro.contains(remote))
            .unwrap_or(false);
        let final_status = build_status(
            remote,
            &clean,
            &final_manifest,
            false,
            processed,
            total,
            "",
            is_ro,
            last_error,
        );
        on_progress(final_status.clone());
        final_status
    }

    pub async fn cache_single_image_if_needed<FM>(
        &self,
        remote: &str,
        folder_path: &str,
        entry: &FileEntry,
        config: &MediaCacheConfig,
        local_source: Option<&Path>,
        mut on_manifest: FM,
    ) -> Option<CachedMediaEntry>
    where
        FM: FnMut(MediaCacheManifest),
    {
        let cfg = config.normalized();
        let clean = folder_path.trim().trim_matches('/').to_string();
        if entry.is_dir
            || !is_image_entry(entry)
            || is_inside_media_cache_path(&clean)
            || self.is_remote_read_only(remote)
            || !self.may_cache(&cfg, remote, &clean).await
        {
            return None;
        }

        let key = Self::folder_key(remote, &clean);
        let expected_fp = cfg.image_settings_fingerprint();
        let cache_dir = media_cache_dir_path(&clean);
        let manifest_path = join_path(&cache_dir, MEDIA_CACHE_MANIFEST_NAME);

        let mut existing = self
            .manifests
            .lock()
            .ok()
            .and_then(|map| map.get(&key).and_then(|m| m.entries.get(&entry.name).cloned()));
        if existing.is_none() {
            if let Ok(entries) = self.backend.list(remote, &cache_dir).await {
                if entries.iter().any(|e| !e.is_dir && e.name == MEDIA_CACHE_MANIFEST_NAME) {
                    if let Ok(raw) = self
                        .backend
                        .read_text(remote, &manifest_path, 4 * 1024 * 1024)
                        .await
                    {
                        if let Ok(parsed) = serde_json::from_str::<MediaCacheManifest>(&raw) {
                            let mut map = self.manifests.lock().unwrap();
                            let mut merged = parsed.entries.clone();
                            if let Some(prev) = map.get(&key) {
                                for (k, v) in &prev.entries {
                                    merged.insert(k.clone(), v.clone());
                                }
                            }
                            let updated = MediaCacheManifest {
                                schema_version: parsed.schema_version,
                                updated_at_millis: parsed.updated_at_millis,
                                entries: merged,
                            };
                            existing = updated.entries.get(&entry.name).cloned();
                            map.insert(key.clone(), updated);
                        }
                    }
                }
            }
        }
        if let Some(rec) = existing {
            if rec.matches_source(entry, &expected_fp) {
                return Some(rec);
            }
        }

        if let Err(err) = self.backend.mkdir(remote, &cache_dir).await {
            if Self::is_likely_read_only_error(&err.to_string()) {
                if let Ok(mut set) = self.read_only_remotes.lock() {
                    set.insert(remote.to_string());
                }
            }
            return None;
        }

        let record = match self
            .process_image_with_optional_source(remote, &cache_dir, entry, &cfg, local_source)
            .await
        {
            Ok(rec) => rec,
            Err(err) => {
                if Self::is_likely_read_only_error(&err) {
                    if let Ok(mut set) = self.read_only_remotes.lock() {
                        set.insert(remote.to_string());
                    }
                }
                return None;
            }
        };

        let updated_manifest = {
            let mut map = self.manifests.lock().unwrap();
            let mut merged = map
                .get(&key)
                .map(|m| m.entries.clone())
                .unwrap_or_default();
            merged.insert(entry.name.clone(), record.clone());
            let snap = MediaCacheManifest {
                schema_version: MediaCacheManifest::CURRENT_SCHEMA_VERSION,
                updated_at_millis: now_millis(),
                entries: merged,
            };
            map.insert(key, snap.clone());
            snap
        };
        if let Ok(body) = serde_json::to_string(&updated_manifest) {
            let _ = self.backend.write_text(remote, &manifest_path, &body).await;
        }
        on_manifest(updated_manifest);
        Some(record)
    }

    async fn process_entry(
        &self,
        remote: &str,
        cache_dir: &str,
        entry: &FileEntry,
        cfg: &MediaCacheConfig,
    ) -> Result<Option<CachedMediaEntry>, String> {
        if is_image_entry(entry) {
            return self
                .process_image_with_optional_source(remote, cache_dir, entry, cfg, None)
                .await
                .map(Some);
        }

        if is_video_entry(entry) {
            let should_transcode =
                cfg.video_algorithm.transcodes_full_video() && entry.size <= cfg.max_video_source_bytes();
            let poster_name = cfg.cached_video_poster_file_name(&entry.name);
            let poster_ext = poster_name.rsplit('.').next().unwrap_or("webp");
            let tmp_poster = self
                .work_dir
                .join(format!("vid_poster_{}.{}", Uuid::new_v4(), poster_ext));
            let tmp_video = self.work_dir.join(format!(
                "vid_out_{}.{}",
                Uuid::new_v4(),
                cfg.video_algorithm.file_extension()
            ));

            let mut uploaded_poster_name = String::new();
            let mut uploaded_poster_size = 0i64;
            let mut uploaded_video_name = String::new();
            let mut uploaded_video_mime = String::new();
            let mut uploaded_video_size = 0i64;

            if should_transcode {
                let (src_path, cleanup_src) = self.resolve_or_download_source(remote, entry).await?;
                if let Ok(Some(poster)) = self
                    .compressor
                    .extract_video_poster(
                        &src_path.to_string_lossy(),
                        false,
                        &tmp_poster,
                        cfg.image_algorithm,
                        cfg.image_quality_percent,
                        cfg.image_max_dimension_px,
                    )
                    .await
                {
                    if poster.size_bytes > 0 {
                        let remote_poster = join_path(cache_dir, &poster_name);
                        if self
                            .backend
                            .upload_local(
                                &poster.output_file.to_string_lossy(),
                                remote,
                                &remote_poster,
                            )
                            .await
                            .is_ok()
                        {
                            uploaded_poster_name = poster_name;
                            uploaded_poster_size = poster.size_bytes;
                        }
                    }
                }
                let _ = fs::remove_file(&tmp_poster);

                let video_res = self
                    .compressor
                    .compress_video(
                        &src_path,
                        &tmp_video,
                        cfg.video_algorithm,
                        cfg.video_quality_percent,
                        cfg.video_max_width_px,
                    )
                    .await;
                if let Some(tmp) = cleanup_src {
                    let _ = fs::remove_file(tmp);
                }
                match video_res {
                    Ok(compressed) => {
                        let video_name = cfg.cached_video_file_name(&entry.name);
                        let remote_vid = join_path(cache_dir, &video_name);
                        let up = self
                            .backend
                            .upload_local(
                                &compressed.output_file.to_string_lossy(),
                                remote,
                                &remote_vid,
                            )
                            .await;
                        let _ = fs::remove_file(&tmp_video);
                        up.map_err(|e| e.to_string())?;
                        uploaded_video_name = video_name;
                        uploaded_video_mime = compressed.mime_type;
                        uploaded_video_size = compressed.size_bytes;
                    }
                    Err(err) => {
                        let _ = fs::remove_file(&tmp_video);
                        if uploaded_poster_name.is_empty() {
                            return Err(err);
                        }
                    }
                }
            } else {
                // Fast Thumbnail-Only or oversized movie: extract poster over local file OR localhost HTTP Byte-Range stream!
                let poster_res = if let Some(local) = self.resolve_existing_local_or_open_cache(remote, entry) {
                    self.compressor
                        .extract_video_poster(
                            &local.to_string_lossy(),
                            false,
                            &tmp_poster,
                            cfg.image_algorithm,
                            cfg.image_quality_percent,
                            cfg.image_max_dimension_px,
                        )
                        .await
                } else {
                    let reg = self
                        .backend
                        .register_stream(remote, &entry.path)
                        .await
                        .map_err(|e| e.to_string())?;
                    let extracted = self
                        .compressor
                        .extract_video_poster(
                            &reg.url,
                            true,
                            &tmp_poster,
                            cfg.image_algorithm,
                            cfg.image_quality_percent,
                            cfg.image_max_dimension_px,
                        )
                        .await;
                    let _ = self.backend.revoke_stream(&reg.token).await;
                    extracted
                };

                if let Ok(Some(poster)) = poster_res {
                    if poster.size_bytes > 0 {
                        let remote_poster = join_path(cache_dir, &poster_name);
                        self.backend
                            .upload_local(
                                &poster.output_file.to_string_lossy(),
                                remote,
                                &remote_poster,
                            )
                            .await
                            .map_err(|e| e.to_string())?;
                        uploaded_poster_name = poster_name;
                        uploaded_poster_size = poster.size_bytes;
                    }
                }
                let _ = fs::remove_file(&tmp_poster);
            }

            if uploaded_poster_name.is_empty() && uploaded_video_name.is_empty() {
                return Ok(None);
            }

            return Ok(Some(CachedMediaEntry {
                source_name: entry.name.clone(),
                source_size: entry.size,
                source_mod_time_millis: entry.mod_time_millis,
                media_kind: MediaKind::Video,
                cached_file_name: uploaded_video_name,
                cached_mime_type: uploaded_video_mime,
                cached_size: uploaded_video_size,
                poster_file_name: uploaded_poster_name,
                poster_size: uploaded_poster_size,
                settings_fingerprint: cfg.video_settings_fingerprint(),
                updated_at_millis: now_millis(),
            }));
        }

        Ok(None)
    }

    async fn process_image_with_optional_source(
        &self,
        remote: &str,
        cache_dir: &str,
        entry: &FileEntry,
        cfg: &MediaCacheConfig,
        local_source: Option<&Path>,
    ) -> Result<CachedMediaEntry, String> {
        let out_name = cfg.cached_image_file_name(&entry.name);
        let tmp_out = self.work_dir.join(format!(
            "img_out_{}.{}",
            Uuid::new_v4(),
            cfg.image_algorithm.file_extension()
        ));
        let (src_path, cleanup_src) = match local_source {
            Some(p) if p.exists() && p.is_file() && fs::metadata(p).map(|m| m.len() > 0).unwrap_or(false) => {
                (p.to_path_buf(), None)
            }
            _ => self.resolve_or_download_source(remote, entry).await?,
        };
        let res = self
            .compressor
            .compress_image(
                &src_path,
                &tmp_out,
                cfg.image_algorithm,
                cfg.image_quality_percent,
                cfg.image_max_dimension_px,
            )
            .await;
        if let Some(tmp) = cleanup_src {
            let _ = fs::remove_file(tmp);
        }
        let compressed = match res {
            Ok(c) => c,
            Err(e) => {
                let _ = fs::remove_file(&tmp_out);
                return Err(e);
            }
        };
        let remote_dest = join_path(cache_dir, &out_name);
        let up = self
            .backend
            .upload_local(&compressed.output_file.to_string_lossy(), remote, &remote_dest)
            .await;
        let _ = fs::remove_file(&tmp_out);
        up.map_err(|e| e.to_string())?;
        Ok(CachedMediaEntry {
            source_name: entry.name.clone(),
            source_size: entry.size,
            source_mod_time_millis: entry.mod_time_millis,
            media_kind: MediaKind::Image,
            cached_file_name: out_name,
            cached_mime_type: compressed.mime_type,
            cached_size: compressed.size_bytes,
            poster_file_name: String::new(),
            poster_size: 0,
            settings_fingerprint: cfg.image_settings_fingerprint(),
            updated_at_millis: now_millis(),
        })
    }

    fn resolve_existing_local_or_open_cache(
        &self,
        remote: &str,
        entry: &FileEntry,
    ) -> Option<PathBuf> {
        if remote == "local" {
            if let Some(root) = &self.local_storage_root {
                if let Some(local) = resolve_safe_local_file(root, &entry.path) {
                    return Some(local);
                }
            }
        }
        let open_cached = self
            .open_cache_dir
            .join(cache_key_file_name(remote, entry));
        if let Ok(meta) = fs::metadata(&open_cached) {
            if meta.len() > 0 && (entry.size <= 0 || meta.len() as i64 == entry.size) {
                return Some(open_cached);
            }
        }
        None
    }

    async fn resolve_or_download_source(
        &self,
        remote: &str,
        entry: &FileEntry,
    ) -> Result<(PathBuf, Option<PathBuf>), String> {
        if let Some(existing) = self.resolve_existing_local_or_open_cache(remote, entry) {
            return Ok((existing, None));
        }
        let _ = fs::create_dir_all(&self.work_dir);
        let ext: String = entry
            .name
            .rsplit('.')
            .next()
            .unwrap_or("bin")
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .take(8)
            .collect();
        let tmp = self.work_dir.join(format!(
            "src_{}.{}",
            Uuid::new_v4(),
            if ext.is_empty() { "bin" } else { &ext }
        ));
        self.backend
            .download_local(remote, &entry.path, &tmp.to_string_lossy())
            .await
            .map_err(|e| e.to_string())?;
        Ok((tmp.clone(), Some(tmp)))
    }

    /// Pure diff engine computing exactly which media files need compression/re-compression
    /// and which cached files inside `.img/` are orphaned and should be garbage-collected.
    pub fn compute_folder_diff(
        folder_entries: &[FileEntry],
        existing_manifest: &MediaCacheManifest,
        existing_cache_files: &HashSet<String>,
        config: &MediaCacheConfig,
    ) -> FolderCacheDiff {
        let cfg = config.normalized();
        let mut media_entries: Vec<&FileEntry> = folder_entries
            .iter()
            .filter(|e| is_cacheable_media_entry(e))
            .collect();
        media_entries.sort_by(|a, b| {
            let a_non_img = !is_image_entry(a);
            let b_non_img = !is_image_entry(b);
            a_non_img
                .cmp(&b_non_img)
                .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
        });
        let media_names: HashSet<&str> = media_entries.iter().map(|e| e.name.as_str()).collect();

        let mut to_process = Vec::new();
        let mut up_to_date = BTreeMap::new();
        let mut expected_files = HashSet::new();

        for entry in media_entries {
            let is_img = is_image_entry(entry);
            let expected_fp = if is_img {
                cfg.image_settings_fingerprint()
            } else {
                cfg.video_settings_fingerprint()
            };
            let valid_record = existing_manifest.entries.get(&entry.name).filter(|rec| {
                rec.matches_source(entry, &expected_fp)
                    && has_required_artifacts(entry, rec, existing_cache_files, &cfg)
            });

            if let Some(rec) = valid_record {
                up_to_date.insert(entry.name.clone(), rec.clone());
                if !rec.cached_file_name.is_empty() {
                    expected_files.insert(rec.cached_file_name.clone());
                }
                if !rec.poster_file_name.is_empty() {
                    expected_files.insert(rec.poster_file_name.clone());
                }
            } else {
                to_process.push(entry.clone());
                if is_img {
                    expected_files.insert(cfg.cached_image_file_name(&entry.name));
                } else {
                    expected_files.insert(cfg.cached_video_poster_file_name(&entry.name));
                    if cfg.video_algorithm.transcodes_full_video()
                        && entry.size <= cfg.max_video_source_bytes()
                    {
                        expected_files.insert(cfg.cached_video_file_name(&entry.name));
                    }
                }
            }
        }

        let removed_source_names: Vec<String> = existing_manifest
            .entries
            .keys()
            .filter(|k| !media_names.contains(k.as_str()))
            .cloned()
            .collect();

        let mut orphan_cache_files: Vec<String> = existing_cache_files
            .iter()
            .filter(|name| {
                name.as_str() != MEDIA_CACHE_MANIFEST_NAME && !expected_files.contains(*name)
            })
            .cloned()
            .collect();
        orphan_cache_files.sort();

        FolderCacheDiff {
            to_process,
            up_to_date,
            orphan_cache_files,
            removed_source_names,
        }
    }

    pub fn is_likely_read_only_error(msg: &str) -> bool {
        let l = msg.to_ascii_lowercase();
        l.contains("read-only")
            || l.contains("readonly")
            || l.contains("read only")
            || l.contains("permission denied")
            || l.contains("access denied")
            || l.contains("method not allowed")
            || l.contains("not supported")
            || l.contains("403")
            || l.contains("405")
    }
}

fn has_required_artifacts(
    entry: &FileEntry,
    rec: &CachedMediaEntry,
    existing_files: &HashSet<String>,
    cfg: &MediaCacheConfig,
) -> bool {
    match rec.media_kind {
        MediaKind::Image => {
            !rec.cached_file_name.is_empty() && existing_files.contains(&rec.cached_file_name)
        }
        MediaKind::Video => {
            let expects_video = cfg.video_algorithm.transcodes_full_video()
                && entry.size <= cfg.max_video_source_bytes();
            let video_ok = if expects_video {
                !rec.cached_file_name.is_empty() && existing_files.contains(&rec.cached_file_name)
            } else {
                true
            };
            let poster_ok = if !rec.poster_file_name.is_empty() {
                existing_files.contains(&rec.poster_file_name)
            } else {
                expects_video
            };
            video_ok && poster_ok
        }
    }
}

fn build_status(
    remote: &str,
    folder_path: &str,
    manifest: &MediaCacheManifest,
    is_syncing: bool,
    processed_count: usize,
    total_to_process: usize,
    current_file_name: &str,
    read_only_skipped: bool,
    last_error: Option<String>,
) -> FolderCacheStatus {
    let total_original: i64 = manifest.entries.values().map(|e| e.source_size).sum();
    let total_cached: i64 = manifest
        .entries
        .values()
        .map(|e| e.cached_size + e.poster_size)
        .sum();
    FolderCacheStatus {
        remote: remote.to_string(),
        folder_path: folder_path.to_string(),
        is_syncing,
        processed_count,
        total_to_process,
        cached_item_count: manifest.entries.len(),
        total_original_bytes: total_original,
        total_cached_bytes: total_cached,
        current_file_name: current_file_name.to_string(),
        read_only_skipped,
        last_error,
    }
}

pub fn now_millis() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

#[derive(Debug, Clone)]
struct ForegroundCacheRequest {
    remote: String,
    path: String,
    entries: Vec<FileEntry>,
    force_retry_ro: bool,
}

#[derive(Debug, Clone)]
struct BgCrawlTask {
    remote: String,
    path: String,
    depth: usize,
}

struct SchedulerState {
    config: MediaCacheConfig,
    fg_pending: Option<ForegroundCacheRequest>,
    fg_active: Option<(String, String, Arc<AtomicBool>)>,
    current_open_key: Option<String>,
    bg_queue: VecDeque<BgCrawlTask>,
    bg_queued_keys: HashSet<String>,
    completed_keys: HashSet<String>,
    bg_preempt: Arc<AtomicBool>,
    stopped: bool,
    worker_started: bool,
    shutdown: bool,
    completed_folders: usize,
}

pub type ManifestCallback = Arc<dyn Fn(String, String, MediaCacheManifest) + Send + Sync>;
pub type FolderStatusCallback = Arc<dyn Fn(String, String, FolderCacheStatus) + Send + Sync>;
pub type BackgroundStatusCallback = Arc<dyn Fn(BackgroundCacheStatus) + Send + Sync>;

/// Two-tier priority `.img` cache scheduler that stays active while the application is open:
/// - **High priority:** the currently open folder (`open_folder`), immediately preempting any
///   background folder sync without losing already-saved `.manifest.json` progress.
/// - **Low priority:** unfinished visited folders and subdirectories discovered under visited
///   directories, automatically resuming whenever the open folder is caught up.
pub struct PriorityMediaCacheScheduler {
    manager: Arc<FolderMediaCacheManager>,
    rt: Handle,
    state: Arc<Mutex<SchedulerState>>,
    notify: Arc<Notify>,
    on_manifest: ManifestCallback,
    on_folder_status: FolderStatusCallback,
    on_bg_status: BackgroundStatusCallback,
}

impl PriorityMediaCacheScheduler {
    pub fn new(
        manager: Arc<FolderMediaCacheManager>,
        rt: Handle,
        initial_config: MediaCacheConfig,
        on_manifest: ManifestCallback,
        on_folder_status: FolderStatusCallback,
        on_bg_status: BackgroundStatusCallback,
    ) -> Self {
        Self {
            manager,
            rt,
            state: Arc::new(Mutex::new(SchedulerState {
                config: initial_config.normalized(),
                fg_pending: None,
                fg_active: None,
                current_open_key: None,
                bg_queue: VecDeque::new(),
                bg_queued_keys: HashSet::new(),
                completed_keys: HashSet::new(),
                bg_preempt: Arc::new(AtomicBool::new(false)),
                stopped: false,
                worker_started: false,
                shutdown: false,
                completed_folders: 0,
            })),
            notify: Arc::new(Notify::new()),
            on_manifest,
            on_folder_status,
            on_bg_status,
        }
    }

    fn key(remote: &str, path: &str) -> String {
        format!("{}::{}", remote, path.trim().trim_matches('/'))
    }

    fn emit_idle(&self, completed_folders: usize, queued_folders: usize) {
        (self.on_bg_status)(BackgroundCacheStatus {
            is_running: false,
            active_remote: String::new(),
            active_path: String::new(),
            active_file_name: String::new(),
            queued_folders,
            completed_folders,
        });
    }

    fn ensure_worker_started(&self) {
        let mut st = self.state.lock().unwrap();
        if st.worker_started || st.shutdown {
            return;
        }
        st.worker_started = true;
        drop(st);

        let manager = Arc::clone(&self.manager);
        let state = Arc::clone(&self.state);
        let notify = Arc::clone(&self.notify);
        let on_manifest = Arc::clone(&self.on_manifest);
        let on_folder_status = Arc::clone(&self.on_folder_status);
        let on_bg_status = Arc::clone(&self.on_bg_status);

        self.rt.spawn(async move {
            Self::worker_loop(
                manager,
                state,
                notify,
                on_manifest,
                on_folder_status,
                on_bg_status,
            )
            .await;
        });
    }

    pub fn update_config(&self, config: MediaCacheConfig) {
        let cfg = config.normalized();
        let (should_start, completed, queued) = {
            let mut st = self.state.lock().unwrap();
            let prev_fingerprints = (
                st.config.image_settings_fingerprint(),
                st.config.video_settings_fingerprint(),
            );
            let next_fingerprints = (
                cfg.image_settings_fingerprint(),
                cfg.video_settings_fingerprint(),
            );
            let places_changed =
                (st.config.all_remotes, &st.config.locations) != (cfg.all_remotes, &cfg.locations);
            st.config = cfg.clone();

            if !cfg.enabled {
                st.stopped = true;
                st.fg_pending = None;
                if let Some((_, _, cancel)) = &st.fg_active {
                    cancel.store(true, Ordering::Relaxed);
                }
                st.bg_preempt.store(true, Ordering::Relaxed);
                st.bg_queue.clear();
                st.bg_queued_keys.clear();
                st.completed_keys.clear();
                (false, st.completed_folders, 0)
            } else {
                st.stopped = false;
                if prev_fingerprints != next_fingerprints {
                    // Settings changed -> re-evaluate previously completed folders under new compression settings
                    st.completed_keys.clear();
                }
                if places_changed {
                    // Stop work on folders that are no longer chosen, and look at the others again.
                    st.completed_keys.clear();
                    st.fg_pending = st.fg_pending.take().filter(|r| cfg.covers(&r.remote, &r.path));
                    if let Some((r, p, cancel)) = &st.fg_active {
                        if !cfg.covers(r, p) {
                            cancel.store(true, Ordering::Relaxed);
                        }
                    }
                    st.bg_preempt.store(true, Ordering::Relaxed);
                }
                if !cfg.background_crawl_enabled {
                    st.bg_preempt.store(true, Ordering::Relaxed);
                    st.bg_queue.clear();
                    st.bg_queued_keys.clear();
                }
                (true, st.completed_folders, st.bg_queue.len())
            }
        };

        if !should_start {
            self.emit_idle(completed, queued);
        } else {
            self.ensure_worker_started();
            self.notify.notify_one();
        }
    }

    pub fn open_folder(
        &self,
        remote: &str,
        path: &str,
        entries: &[FileEntry],
        force_retry_ro: bool,
    ) {
        let clean_path = path.trim().trim_matches('/').to_string();
        if is_inside_media_cache_path(&clean_path) {
            return;
        }
        let open_key = Self::key(remote, &clean_path);

        let should_wake = {
            let mut st = self.state.lock().unwrap();
            if !st.config.enabled {
                return;
            }
            st.stopped = false;
            st.current_open_key = Some(open_key.clone());
            // Revisit/refresh should re-check this folder even if completed earlier in session.
            st.completed_keys.remove(&open_key);

            // If another folder was actively syncing in foreground, abort it cleanly and push it
            // to the front of the background queue so the newly opened folder takes priority first.
            if let Some((prev_r, prev_p, prev_cancel)) = st.fg_active.clone() {
                let prev_key = Self::key(&prev_r, &prev_p);
                if prev_key != open_key {
                    prev_cancel.store(true, Ordering::Relaxed);
                    if st.config.background_crawl_enabled && st.bg_queued_keys.insert(prev_key.clone()) {
                        st.bg_queue.push_front(BgCrawlTask {
                            remote: prev_r,
                            path: prev_p,
                            depth: 0,
                        });
                    }
                } else {
                    // Same folder updated (e.g. Force Retry / new files uploaded): cancel stale pass cleanly
                    prev_cancel.store(true, Ordering::Relaxed);
                }
            }

            // Preempt any active background crawl folder immediately between files.
            st.bg_preempt.store(true, Ordering::Relaxed);

            // Queue crawlable child directories for background discovery once foreground completes.
            if st.config.background_crawl_enabled {
                Self::enqueue_child_dirs_locked(&mut st, remote, entries, 1);
            }

            st.fg_pending = st.config.covers(remote, &clean_path).then(|| ForegroundCacheRequest {
                remote: remote.to_string(),
                path: clean_path,
                entries: entries.to_vec(),
                force_retry_ro,
            });
            true
        };

        if should_wake {
            self.ensure_worker_started();
            self.notify.notify_one();
        }
    }

    pub fn stop_all(&self) {
        let completed = {
            let mut st = self.state.lock().unwrap();
            st.stopped = true;
            st.fg_pending = None;
            if let Some((_, _, cancel)) = &st.fg_active {
                cancel.store(true, Ordering::Relaxed);
            }
            st.bg_preempt.store(true, Ordering::Relaxed);
            st.bg_queue.clear();
            st.bg_queued_keys.clear();
            st.completed_folders
        };
        self.emit_idle(completed, 0);
        self.notify.notify_one();
    }

    pub fn clear_folder_state(&self, remote: &str, path: &str) {
        let target_key = Self::key(remote, path);
        let mut st = self.state.lock().unwrap();
        if st
            .fg_pending
            .as_ref()
            .is_some_and(|r| Self::key(&r.remote, &r.path) == target_key)
        {
            st.fg_pending = None;
        }
        if let Some((r, p, cancel)) = &st.fg_active {
            if Self::key(r, p) == target_key {
                cancel.store(true, Ordering::Relaxed);
            }
        }
        st.bg_queue.retain(|t| Self::key(&t.remote, &t.path) != target_key);
        st.bg_queued_keys.remove(&target_key);
        st.completed_keys.remove(&target_key);
    }

    fn enqueue_child_dirs_locked(
        st: &mut SchedulerState,
        remote: &str,
        entries: &[FileEntry],
        depth: usize,
    ) {
        let mut dirs: Vec<&FileEntry> = entries
            .iter()
            .filter(|e| should_background_crawl_dir(e, depth))
            .collect();
        dirs.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));

        for dir in dirs {
            if !st.config.covers(remote, &dir.path) {
                continue;
            }
            let k = Self::key(remote, &dir.path);
            if st.current_open_key.as_deref() == Some(k.as_str()) {
                continue;
            }
            if st.completed_keys.contains(&k) || !st.bg_queued_keys.insert(k) {
                continue;
            }
            st.bg_queue.push_back(BgCrawlTask {
                remote: remote.to_string(),
                path: dir.path.clone(),
                depth,
            });
        }
    }

    async fn worker_loop(
        manager: Arc<FolderMediaCacheManager>,
        state: Arc<Mutex<SchedulerState>>,
        notify: Arc<Notify>,
        on_manifest: ManifestCallback,
        on_folder_status: FolderStatusCallback,
        on_bg_status: BackgroundStatusCallback,
    ) {
        loop {
            let next_action = {
                let notified = notify.notified();
                let mut st = state.lock().unwrap();
                if st.shutdown {
                    return;
                }
                if !st.config.enabled || st.stopped {
                    Err(notified)
                } else if let Some(fg) = st.fg_pending.take() {
                    let cancel = Arc::new(AtomicBool::new(false));
                    st.fg_active = Some((fg.remote.clone(), fg.path.clone(), Arc::clone(&cancel)));
                    Ok(LoopWork::Foreground(fg, cancel, st.config.clone()))
                } else if st.config.background_crawl_enabled {
                    let mut chosen: Option<BgCrawlTask> = None;
                    while let Some(cand) = st.bg_queue.pop_front() {
                        let k = Self::key(&cand.remote, &cand.path);
                        st.bg_queued_keys.remove(&k);
                        if st.completed_keys.contains(&k)
                            || !st.config.covers(&cand.remote, &cand.path)
                            || manager.is_remote_read_only(&cand.remote)
                        {
                            continue;
                        }
                        chosen = Some(cand);
                        break;
                    }
                    if let Some(bg) = chosen {
                        st.bg_preempt.store(false, Ordering::Relaxed);
                        Ok(LoopWork::Background(
                            bg,
                            Arc::clone(&st.bg_preempt),
                            st.config.clone(),
                            st.bg_queue.len(),
                            st.completed_folders,
                        ))
                    } else {
                        Err(notified)
                    }
                } else {
                    Err(notified)
                }
            };

            match next_action {
                Err(notified) => {
                    let (completed, queued) = {
                        let st = state.lock().unwrap();
                        (st.completed_folders, st.bg_queue.len())
                    };
                    (on_bg_status)(BackgroundCacheStatus {
                        is_running: false,
                        active_remote: String::new(),
                        active_path: String::new(),
                        active_file_name: String::new(),
                        queued_folders: queued,
                        completed_folders: completed,
                    });
                    notified.await;
                }
                Ok(LoopWork::Foreground(fg, cancel, cfg)) => {
                    let fg_r = fg.remote.clone();
                    let fg_p = fg.path.clone();
                    let fg_key = Self::key(&fg_r, &fg_p);

                    let m_cb = Arc::clone(&on_manifest);
                    let r_m = fg_r.clone();
                    let p_m = fg_p.clone();
                    let s_cb = Arc::clone(&on_folder_status);
                    let r_s = fg_r.clone();
                    let p_s = fg_p.clone();

                    let status = manager
                        .sync_folder(
                            &fg_r,
                            &fg_p,
                            &fg.entries,
                            &cfg,
                            fg.force_retry_ro,
                            Arc::clone(&cancel),
                            move |manifest| (m_cb)(r_m.clone(), p_m.clone(), manifest),
                            move |folder_status| (s_cb)(r_s.clone(), p_s.clone(), folder_status),
                        )
                        .await;

                    let was_canceled = cancel.load(Ordering::Relaxed);
                    let mut st = state.lock().unwrap();
                    if st
                        .fg_active
                        .as_ref()
                        .is_some_and(|(_, _, c)| Arc::ptr_eq(c, &cancel))
                    {
                        st.fg_active = None;
                    }
                    if !was_canceled && !status.read_only_skipped && !st.stopped {
                        st.completed_keys.insert(fg_key);
                    }
                }
                Ok(LoopWork::Background(bg, preempt, cfg, queued_remaining, completed_so_far)) => {
                    let bg_r = bg.remote.clone();
                    let bg_p = bg.path.clone();
                    let bg_key = Self::key(&bg_r, &bg_p);
                    if manager.is_local_storage(&bg_r).await {
                        continue;
                    }

                    (on_bg_status)(BackgroundCacheStatus {
                        is_running: true,
                        active_remote: bg_r.clone(),
                        active_path: bg_p.clone(),
                        active_file_name: String::new(),
                        queued_folders: queued_remaining,
                        completed_folders: completed_so_far,
                    });

                    let entries_res = manager.backend().list(&bg_r, &bg_p).await;
                    if preempt.load(Ordering::Relaxed) {
                        let mut st = state.lock().unwrap();
                        if st.config.enabled && st.config.background_crawl_enabled && !st.stopped {
                            if st.bg_queued_keys.insert(bg_key) {
                                st.bg_queue.push_front(bg);
                            }
                        }
                        continue;
                    }

                    let Ok(entries) = entries_res else {
                        continue;
                    };

                    let updated_queue_len = {
                        let mut st = state.lock().unwrap();
                        if st.config.background_crawl_enabled && !st.stopped {
                            Self::enqueue_child_dirs_locked(&mut st, &bg_r, &entries, bg.depth + 1);
                        }
                        st.bg_queue.len()
                    };

                    let m_cb = Arc::clone(&on_manifest);
                    let r_m = bg_r.clone();
                    let p_m = bg_p.clone();
                    let s_cb = Arc::clone(&on_folder_status);
                    let r_s = bg_r.clone();
                    let p_s = bg_p.clone();
                    let b_cb = Arc::clone(&on_bg_status);
                    let bg_r_prog = bg_r.clone();
                    let bg_p_prog = bg_p.clone();
                    let state_for_prog = Arc::clone(&state);

                    let status = manager
                        .sync_folder(
                            &bg_r,
                            &bg_p,
                            &entries,
                            &cfg,
                            false,
                            Arc::clone(&preempt),
                            move |manifest| (m_cb)(r_m.clone(), p_m.clone(), manifest),
                            move |folder_status| {
                                (s_cb)(r_s.clone(), p_s.clone(), folder_status.clone());
                                let (q_len, done_cnt) = state_for_prog
                                    .lock()
                                    .map(|s| (s.bg_queue.len(), s.completed_folders))
                                    .unwrap_or((updated_queue_len, completed_so_far));
                                (b_cb)(BackgroundCacheStatus {
                                    is_running: folder_status.is_syncing,
                                    active_remote: bg_r_prog.clone(),
                                    active_path: bg_p_prog.clone(),
                                    active_file_name: folder_status.current_file_name,
                                    queued_folders: q_len,
                                    completed_folders: done_cnt,
                                });
                            },
                        )
                        .await;

                    let was_preempted = preempt.load(Ordering::Relaxed);
                    let mut st = state.lock().unwrap();
                    if was_preempted {
                        // Interrupted because user opened a directory: re-queue at front so it resumes right after!
                        if st.config.enabled && st.config.background_crawl_enabled && !st.stopped {
                            if st.bg_queued_keys.insert(bg_key) {
                                st.bg_queue.push_front(bg);
                            }
                        }
                    } else if !status.read_only_skipped && !st.stopped {
                        st.completed_keys.insert(bg_key);
                        st.completed_folders += 1;
                    }
                }
            }
        }
    }
}

enum LoopWork {
    Foreground(ForegroundCacheRequest, Arc<AtomicBool>, MediaCacheConfig),
    Background(BgCrawlTask, Arc<AtomicBool>, MediaCacheConfig, usize, usize),
}

impl Drop for PriorityMediaCacheScheduler {
    fn drop(&mut self) {
        if let Ok(mut st) = self.state.lock() {
            st.shutdown = true;
            st.fg_pending = None;
            if let Some((_, _, cancel)) = &st.fg_active {
                cancel.store(true, Ordering::Relaxed);
            }
            st.bg_preempt.store(true, Ordering::Relaxed);
        }
        self.notify.notify_one();
    }
}
