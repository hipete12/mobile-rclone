use crate::backend::RcloneBackend;
use crate::helpers::{
    cache_key_file_name, is_cacheable_media_entry, is_hidden_media_cache_folder, is_image_entry,
    is_inside_media_cache_path, is_video_entry, join_path, media_cache_dir_path,
    MEDIA_CACHE_MANIFEST_NAME,
};
use crate::fingerprint::PrintRecord;
use crate::models::{
    CachedMediaEntry, FileEntry, FolderCacheStatus,
    ImageCompressionAlgorithm, MediaCacheConfig, MediaCacheManifest, MediaKind,
    VideoCompressionAlgorithm, LOCAL_REMOTE,
};
use crate::thumbnail_cache::resolve_safe_local_file;
use async_trait::async_trait;
use futures_util::stream::{FuturesUnordered, StreamExt};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::sync::{Mutex as AsyncMutex, Notify, OnceCell, RwLock, RwLockReadGuard, Semaphore};
use uuid::Uuid;

mod prints;
mod work_queue;

pub use prints::FolderPrints;
use work_queue::{WorkQueue, PICK_ANY_EVERY};
pub use crate::cache_scheduler::PriorityMediaCacheScheduler;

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
    /// How many of the `up_to_date` records are new, for copies that no manifest mentioned.
    pub adopted: usize,
    pub orphan_cache_files: Vec<String>,
    pub removed_source_names: Vec<String>,
}

impl FolderCacheDiff {
    pub fn has_work(&self) -> bool {
        !self.to_process.is_empty()
            || self.adopted > 0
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

    /// False when the tools for videos are missing, so that videos aren't downloaded for nothing.
    fn handles_videos(&self) -> bool {
        true
    }
}

/// Starts building an ffmpeg call. On Windows the app has no console of its own, so without
/// `CREATE_NO_WINDOW` every call would flash a console window.
pub(crate) fn ffmpeg_command() -> Command {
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
    fn handles_videos(&self) -> bool {
        static FOUND: OnceLock<bool> = OnceLock::new();
        *FOUND.get_or_init(Self::has_ffmpeg)
    }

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
        // A decoded picture can take hundreds of megabytes, and more of them than there are
        // processors are no faster. The other files load or save in the meantime.
        static DECODERS: std::sync::OnceLock<Semaphore> = std::sync::OnceLock::new();
        let decoders = DECODERS.get_or_init(|| {
            Semaphore::new(std::thread::available_parallelism().map_or(4, |n| n.get()))
        });
        let _permit = decoders.acquire().await.map_err(|e| e.to_string())?;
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

/// The manifest is saved after this many new copies, and at the end.
const SAVE_EVERY: usize = 8;

/// How often to look for copies that other clients made in the same folder. New copies are also
/// saved after this time, so that the others know about them.
const LOOK_EVERY: Duration = Duration::from_secs(20);

/// Room for the records of more than 100,000 files.
const MAX_MANIFEST_BYTES: i64 = 64 * 1024 * 1024;

/// Why a file got no copy.
#[derive(Debug)]
enum CacheError {
    /// The file or its folder was moved or deleted meanwhile.
    Gone,
    /// The file can't be converted. Trying again would not help.
    Broken(String),
    /// Reading from or writing to the storage failed.
    Storage(String),
}

/// What `plan_folder` found.
pub enum Planned {
    /// Nothing to convert.
    Done(FolderCacheStatus),
    Work(FolderPlan),
}

/// The work to do in one folder.
pub struct FolderPlan {
    pub remote: String,
    pub path: String,
    first_media: Option<FileEntry>,
    existing_files: HashSet<String>,
    /// Records known when the plan was made.
    known: BTreeMap<String, CachedMediaEntry>,
    diff: FolderCacheDiff,
    refresh_before: Option<i64>,
    made: Instant,
    anywhere: bool,
}

impl FolderPlan {
    pub fn files(&self) -> usize {
        self.diff.to_process.len()
    }

    /// For folders that nobody looks at. It doesn't begin at the top then, so that another client
    /// that works on the same folder rarely takes the same files.
    pub fn begin_anywhere(&mut self) {
        self.anywhere = true;
    }

    /// Whether a file got its copy after the plan was made, here or from another client.
    fn is_news(&self, entry: &FileEntry, record: &CachedMediaEntry) -> bool {
        record.describes(entry)
            && self.known.get(&entry.name) != Some(record)
            && self.refresh_before.is_none_or(|t| record.updated_at_millis >= t)
    }
}

pub(crate) fn is_media_file(file: &Path) -> bool {
    let name = file.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
    is_cacheable_media_entry(&FileEntry { name, size: 1, ..Default::default() })
}

/// After how many new copies the manifest is saved.
fn save_after(saves: usize, is_shared: bool, waiting: usize) -> usize {
    if is_shared {
        // The fewer are left, the easier it is that two clients take the same one.
        (waiting / 8).clamp(1, SAVE_EVERY)
    } else if saves == 0 {
        // Soon, to find out whether somebody else is here. The last one of these is any file.
        PICK_ANY_EVERY
    } else {
        SAVE_EVERY
    }
}

#[derive(Default)]
pub struct RunOutcome {
    pub status: FolderCacheStatus,
    /// Files that were not looked at because the work was stopped.
    pub left: usize,
    /// A file operation took the folder away.
    pub moved: bool,
}

/// Limits how many files are converted at once. The limit can change at any time.
struct JobLimiter {
    limit: AtomicUsize,
    active: AtomicUsize,
    freed: Notify,
}

struct JobSlot<'a>(&'a JobLimiter);

impl JobLimiter {
    fn new(limit: usize) -> Self {
        Self { limit: AtomicUsize::new(limit), active: AtomicUsize::new(0), freed: Notify::new() }
    }

    fn limit(&self) -> usize {
        self.limit.load(Ordering::SeqCst).max(1)
    }

    fn set_limit(&self, limit: usize) {
        self.limit.store(limit, Ordering::SeqCst);
        self.freed.notify_waiters();
    }

    async fn acquire(&self) -> JobSlot<'_> {
        loop {
            let freed = self.freed.notified();
            tokio::pin!(freed);
            // Listen before checking, so that a slot freed in between is not missed.
            freed.as_mut().enable();
            let active = self.active.load(Ordering::SeqCst);
            if active < self.limit() {
                let taken =
                    self.active.compare_exchange(active, active + 1, Ordering::SeqCst, Ordering::SeqCst);
                if taken.is_ok() {
                    return JobSlot(self);
                }
                continue;
            }
            freed.await;
        }
    }
}

impl Drop for JobSlot<'_> {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, Ordering::SeqCst);
        self.0.freed.notify_waiters();
    }
}

/// The file on this device that was uploaded.
#[derive(Clone)]
struct LocalCopy {
    file: PathBuf,
    uploaded_at: i64,
}

/// Work that is going on in one folder.
#[derive(Clone)]
struct ActiveRun {
    id: u64,
    remote: String,
    path: String,
    /// Set for good once the folder is being moved or deleted.
    revoked: Arc<AtomicBool>,
    /// Held for reading during every write to the folder.
    gate: Arc<RwLock<()>>,
}

/// Files that could not be converted. They are not tried again until the user asks for it. Once they
/// failed after two starts of the app, it also waits a week over further starts.
struct FailedFiles {
    /// Next to the other files of this device: another one may well be able to convert them.
    /// Contains hashes, because names on an encrypted remote are private.
    path: PathBuf,
    now: HashSet<String>,
    earlier: BTreeMap<String, Failure>,
}

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
struct Failure {
    starts: u32,
    at_millis: i64,
}

impl FailedFiles {
    const WAIT_MILLIS: i64 = 7 * 24 * 60 * 60 * 1000;

    fn load(path: PathBuf) -> Self {
        let mut earlier: BTreeMap<String, Failure> =
            fs::read(&path).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default();
        earlier.retain(|_, f| (0..Self::WAIT_MILLIS).contains(&(now_millis() - f.at_millis)));
        Self { path, now: HashSet::new(), earlier }
    }

    fn folder(remote: &str, folder: &str) -> String {
        let digest = Sha256::digest(format!("{remote}::{}", folder.trim_matches('/')));
        hex::encode(&digest[..8])
    }

    fn key(remote: &str, folder: &str, entry: &FileEntry) -> String {
        let file = format!("{}|{}|{}", entry.name, entry.size, entry.mod_time_millis);
        format!("{}/{}", Self::folder(remote, folder), hex::encode(&Sha256::digest(file)[..12]))
    }

    fn contains(&self, key: &str) -> bool {
        self.now.contains(key) || self.earlier.get(key).is_some_and(|f| f.starts >= 2)
    }

    fn add(&mut self, key: String) {
        if self.now.insert(key.clone()) {
            let starts = self.earlier.get(&key).map_or(0, |f| f.starts) + 1;
            self.earlier.insert(key, Failure { starts, at_millis: now_millis() });
            self.save();
        }
    }

    fn forget_folder(&mut self, remote: &str, folder: &str) {
        let prefix = Self::folder(remote, folder) + "/";
        self.now.retain(|key| !key.starts_with(&prefix));
        let before = self.earlier.len();
        self.earlier.retain(|key, _| !key.starts_with(&prefix));
        if self.earlier.len() != before {
            self.save();
        }
    }

    fn save(&self) {
        if let Ok(raw) = serde_json::to_vec(&self.earlier) {
            let _ = fs::write(&self.path, raw);
        }
    }
}

/// Who works on folders, and which paths file operations are changing right now.
#[derive(Default)]
struct FolderAccess {
    next_id: u64,
    runs: Vec<ActiveRun>,
    operations: Vec<(u64, Vec<(String, String)>)>,
}

struct RunGuard<'a> {
    manager: &'a FolderMediaCacheManager,
    run: ActiveRun,
}

impl RunGuard<'_> {
    fn is_revoked(&self) -> bool {
        self.run.revoked.load(Ordering::SeqCst)
    }

    /// Every write to the storage needs this permit. File operations wait until it is dropped.
    async fn may_write(&self) -> Option<RwLockReadGuard<'_, ()>> {
        let permit = self.run.gate.read().await;
        (!self.is_revoked()).then_some(permit)
    }
}

impl Drop for RunGuard<'_> {
    fn drop(&mut self) {
        self.manager.access.lock().unwrap().runs.retain(|r| r.id != self.run.id);
    }
}

/// Keeps the media cache out of some paths until it is dropped.
pub struct FileOperationGuard {
    manager: Arc<FolderMediaCacheManager>,
    id: u64,
    paths: Vec<(String, String)>,
}

impl Drop for FileOperationGuard {
    fn drop(&mut self) {
        // What was known about the old places is not true any more.
        self.manager.manifests.lock().unwrap().retain(|key, _| {
            let (remote, path) = key.split_once("::").unwrap_or((key, ""));
            !self.paths.iter().any(|(r, p)| r == remote && is_same_or_below(path, p))
        });
        self.manager.access.lock().unwrap().operations.retain(|(id, _)| *id != self.id);
    }
}

/// `path` is `parent` or something inside it.
pub(crate) fn is_same_or_below(path: &str, parent: &str) -> bool {
    let (path, parent) = (path.trim_matches('/'), parent.trim_matches('/'));
    parent.is_empty()
        || path.strip_prefix(parent).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// A folder while its files are being converted.
struct OpenFolder<'a> {
    remote: &'a str,
    cache_dir: &'a str,
    run: &'a RunGuard<'a>,
    created: OnceCell<()>,
    /// Names of the copies that this client uploaded.
    stored: Mutex<HashSet<String>>,
    /// Another client makes copies in this folder too.
    shared: AtomicBool,
}

/// A file on this device. Temporary ones are deleted when they are no longer needed.
enum SourceFile {
    Borrowed(PathBuf),
    Temporary(PathBuf),
}

impl SourceFile {
    fn path(&self) -> &Path {
        match self {
            Self::Borrowed(path) | Self::Temporary(path) => path,
        }
    }
}

impl Drop for SourceFile {
    fn drop(&mut self) {
        if let Self::Temporary(path) = self {
            let _ = fs::remove_file(path);
        }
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
    failed: Mutex<FailedFiles>,
    /// Fingerprints of new copies by folder, until they are saved together with the manifest.
    new_prints: Mutex<HashMap<String, BTreeMap<String, PrintRecord>>>,
    /// Files that were uploaded from this device, by their remote and path.
    local_copies: Mutex<HashMap<(String, String), LocalCopy>>,
    look_every: Mutex<Duration>,
    access: Mutex<FolderAccess>,
    jobs: JobLimiter,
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
        // Left over when the app was ended in the middle of a conversion.
        for file in fs::read_dir(&work_dir).into_iter().flatten().flatten() {
            let age = file.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
            if age.is_some_and(|age| age.as_secs() > 24 * 60 * 60) {
                let _ = fs::remove_file(file.path());
            }
        }
        Self {
            backend,
            compressor,
            work_dir,
            open_cache_dir,
            local_storage_root,
            folder_locks: Mutex::new(HashMap::new()),
            manifests: Mutex::new(HashMap::new()),
            read_only_remotes: Mutex::new(HashSet::new()),
            failed: Mutex::new(FailedFiles::load(work_root.join("media_cache_failed.json"))),
            new_prints: Mutex::new(HashMap::new()),
            local_copies: Mutex::default(),
            look_every: Mutex::new(LOOK_EVERY),
            access: Mutex::new(FolderAccess::default()),
            jobs: JobLimiter::new(MediaCacheConfig::DEFAULT_PARALLEL_JOBS),
        }
    }

    fn folder_key(remote: &str, folder_path: &str) -> String {
        format!("{}::{}", remote, folder_path.trim_matches('/'))
    }

    /// Frees the memory for the list of copies in a folder. It is read again when it is needed.
    pub(crate) fn forget_manifest(&self, remote: &str, folder_path: &str) {
        let key = Self::folder_key(remote, folder_path);
        self.manifests.lock().unwrap().remove(&key);
        self.folder_locks.lock().unwrap().retain(|_, lock| Arc::strong_count(lock) > 1);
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
        let clean = folder_path.trim_matches('/');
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
        let clean = folder_path.trim_matches('/').to_string();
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
        let parsed =
            self.read_manifest(remote, &media_cache_dir_path(&clean)).await.unwrap_or_default();
        if !parsed.entries.is_empty() {
            if let Ok(mut map) = self.manifests.lock() {
                map.insert(key, parsed.clone());
            }
        }
        parsed
    }

    /// Looks at a folder and its `.img` and lists what has to be converted. Reads only, except that
    /// a left-over `.img` is deleted when the folder has no pictures or videos any more.
    ///
    /// Copies are valid whatever settings made them. With `refresh_before`, copies made before
    /// that time are made again.
    pub async fn plan_folder(
        &self,
        remote: &str,
        folder_path: &str,
        folder_entries: &[FileEntry],
        config: &MediaCacheConfig,
        retry: bool,
        refresh_before: Option<i64>,
        on_manifest: &mut (dyn FnMut(MediaCacheManifest) + Send),
    ) -> Planned {
        let cfg = config.normalized();
        let clean = folder_path.trim_matches('/').to_string();
        let nothing = FolderCacheStatus {
            remote: remote.to_string(),
            folder_path: clean.clone(),
            ..Default::default()
        };
        if is_inside_media_cache_path(&clean) || !self.may_cache(&cfg, remote, &clean).await {
            return Planned::Done(nothing);
        }
        if retry {
            self.read_only_remotes.lock().unwrap().remove(remote);
            self.failed.lock().unwrap().forget_folder(remote, &clean);
        }
        if self.is_remote_read_only(remote) {
            return Planned::Done(FolderCacheStatus {
                read_only_skipped: true,
                ..nothing
            });
        }
        let Some(run) = self.register_run(remote, &clean) else {
            return Planned::Done(nothing);
        };

        let key = Self::folder_key(remote, &clean);
        let lock = self.folder_lock(&key);
        let _guard = lock.lock().await;
        let cache_dir = media_cache_dir_path(&clean);
        let has_cache_dir = folder_entries.iter().any(is_hidden_media_cache_folder);

        // No media in the folder: never create `.img`, and delete one that is left over.
        if !folder_entries.iter().any(is_cacheable_media_entry) {
            if has_cache_dir {
                if let Some(_permit) = run.may_write().await {
                    let _ = self.backend.delete(remote, &cache_dir, true).await;
                }
                self.manifests.lock().unwrap().remove(&key);
                on_manifest(MediaCacheManifest::default());
            }
            return Planned::Done(nothing);
        }

        let expected = has_cache_dir || self.has_manifest(remote, &clean);
        let (existing_files, manifest) = match self.read_cache_dir(remote, &cache_dir, expected).await {
            Ok(found) => found,
            Err(err) => {
                let known = self.manifests.lock().unwrap().get(&key).cloned().unwrap_or_default();
                return Planned::Done(build_status(remote, &clean, &known, false, 0, 0, Some(err)));
            }
        };

        let mut diff = Self::compute_folder_diff(
            folder_entries,
            &manifest,
            &existing_files,
            &cfg,
            refresh_before,
        );
        {
            let failed = self.failed.lock().unwrap();
            diff.to_process.retain(|e| {
                !failed.contains(&FailedFiles::key(remote, &clean, e))
                    && (is_image_entry(e) || self.compressor.handles_videos())
            });
        }
        let known = MediaCacheManifest {
            // Files that are waiting for a new copy keep showing the old one.
            entries: manifest
                .entries
                .iter()
                .filter(|(name, _)| !diff.removed_source_names.contains(name))
                .chain(diff.up_to_date.iter())
                .map(|(name, record)| (name.clone(), record.clone()))
                .collect(),
            ..manifest
        };
        if known.entries.is_empty() {
            self.manifests.lock().unwrap().remove(&key);
        } else {
            self.manifests.lock().unwrap().insert(key, known.clone());
            on_manifest(known.clone());
        }

        if !diff.has_work() {
            return Planned::Done(build_status(remote, &clean, &known, false, 0, 0, None));
        }
        Planned::Work(FolderPlan {
            remote: remote.to_string(),
            path: clean,
            first_media: folder_entries.iter().find(|e| is_cacheable_media_entry(e)).cloned(),
            existing_files: existing_files.into_iter().map(|e| e.name).collect(),
            known: known.entries,
            diff,
            refresh_before,
            made: Instant::now(),
            anywhere: false,
        })
    }

    /// Converts the files of a plan, several at a time. `stop` ends the work after the files that
    /// are being converted; everything finished is kept. `on_file` is called for every file done.
    pub async fn run_plan(
        &self,
        plan: &FolderPlan,
        config: &MediaCacheConfig,
        stop: &AtomicBool,
        on_manifest: &mut (dyn FnMut(MediaCacheManifest) + Send),
        on_progress: &mut (dyn FnMut(FolderCacheStatus) + Send),
        on_file: &(dyn Fn() + Send + Sync),
    ) -> RunOutcome {
        let cfg = config.normalized();
        let (remote, path) = (plan.remote.as_str(), plan.path.as_str());
        let key = Self::folder_key(remote, path);
        let total = plan.diff.to_process.len();
        let lock = self.folder_lock(&key);
        let _guard = lock.lock().await;
        let Some(run) = self.register_run(remote, path) else {
            return RunOutcome { left: total, moved: true, ..Default::default() };
        };
        let cache_dir = media_cache_dir_path(path);
        let (stored, shared) = Default::default();
        let folder =
            OpenFolder { remote, cache_dir: &cache_dir, run: &run, created: OnceCell::new(), stored, shared };

        for orphan in &plan.diff.orphan_cache_files {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            let Some(_permit) = run.may_write().await else { break };
            let _ = self.backend.delete(remote, &join_path(&cache_dir, orphan), false).await;
        }

        let mut unsaved = usize::from(!plan.diff.removed_source_names.is_empty() || plan.diff.adopted > 0);
        let mut last_error: Option<String> = None;
        let mut processed = 0;
        let mut witness = plan.first_media.clone();
        // Before anything is downloaded, to notice a read-only storage.
        if let (Some(entry), Some(_permit)) = (&plan.first_media, run.may_write().await) {
            if let Err(CacheError::Storage(err)) = self.create_cache_dir(&folder, entry).await {
                if Self::is_likely_read_only_error(&err) {
                    self.read_only_remotes.lock().unwrap().insert(remote.to_string());
                }
                last_error = Some(err);
            }
        }
        let status = |processed: usize, syncing: bool, last_error: Option<String>| {
            let manifest = self.manifests.lock().unwrap().get(&key).cloned().unwrap_or_default();
            build_status(remote, path, &manifest, syncing, processed, total, last_error)
        };
        on_progress(status(0, true, None));

        let mut waiting = WorkQueue::new(&plan.diff.to_process, plan.anywhere);
        let mut running = FuturesUnordered::new();
        let look_every = self.look_every();
        let mut saved_at = Instant::now();
        // The plan may have waited for a long time.
        let mut looked_at = plan.made;
        // Also after saving the manifest: every time if somebody else is here, and less and less often
        // if not. Of two manifests that are saved at the same time only one remains, so the manifest
        // alone doesn't tell what the others did.
        let mut saves = 0_usize;
        let mut has_saved = false;
        // What other clients did may be known now.
        let mut has_news = false;
        loop {
            let is_shared = folder.shared.load(Ordering::Relaxed);
            let look_now = std::mem::take(&mut has_saved) && (is_shared || saves.is_power_of_two());
            if !waiting.is_empty() && (look_now || looked_at.elapsed() >= look_every) {
                self.take_over(&folder, plan, &cfg, on_manifest).await;
                looked_at = Instant::now();
                has_news = true;
            }
            let is_shared = folder.shared.load(Ordering::Relaxed);
            if std::mem::take(&mut has_news) && (is_shared || plan.anywhere) {
                waiting.spread();
                let done = {
                    let manifests = self.manifests.lock().unwrap();
                    let records = manifests.get(&key).map(|manifest| &manifest.entries);
                    waiting.drop_done(|entry| {
                        let record = records.and_then(|records| records.get(&entry.name));
                        record.is_some_and(|record| plan.is_news(entry, record))
                    })
                };
                for _ in 0..done {
                    processed += 1;
                    on_file();
                }
                if done > 0 {
                    on_progress(status(processed, true, None));
                }
            }
            while running.len() < self.jobs.limit() {
                let Some(entry) = waiting.take() else { break };
                let (folder, cfg, run) = (&folder, &cfg, &run);
                running.push(async move {
                    let _slot = self.jobs.acquire().await;
                    if stop.load(Ordering::Relaxed) || run.is_revoked() || self.is_remote_read_only(remote) {
                        return (entry, None);
                    }
                    // The image viewer may have cached this file in the meantime.
                    let record = self.get_cached_entry(remote, path, &entry.name);
                    if record.is_some_and(|record| plan.is_news(entry, &record)) {
                        return (entry, Some(Ok(None)));
                    }
                    (entry, Some(self.process_entry(folder, entry, cfg, None).await))
                });
            }
            let Some((entry, result)) = running.next().await else { break };
            match result {
                None => continue,
                Some(Ok(None)) => {}
                Some(Ok(Some(record))) => {
                    self.delete_replaced(&folder, plan, entry, &record).await;
                    on_manifest(self.remember(&key, &entry.name, record));
                    witness = Some(entry.clone());
                    unsaved += 1;
                }
                Some(Err(CacheError::Gone)) => {}
                Some(Err(CacheError::Broken(err))) => {
                    self.failed.lock().unwrap().add(FailedFiles::key(remote, path, entry));
                    last_error = Some(format!("{}: {}", entry.name, err));
                }
                Some(Err(CacheError::Storage(err))) => {
                    if Self::is_likely_read_only_error(&err) {
                        self.read_only_remotes.lock().unwrap().insert(remote.to_string());
                        last_error = Some(err);
                    } else {
                        last_error = Some(format!("{}: {}", entry.name, err));
                    }
                }
            }
            processed += 1;
            on_file();
            on_progress(status(processed, true, None));
            let save_after = save_after(saves, folder.shared.load(Ordering::Relaxed), waiting.len());
            if unsaved >= save_after || unsaved > 0 && saved_at.elapsed() >= look_every {
                self.save_manifest(&folder, &key, &plan.diff.removed_source_names, witness.as_ref()).await;
                unsaved = 0;
                saved_at = Instant::now();
                (has_saved, has_news) = (true, true);
                saves += 1;
            }
        }
        drop(running);
        if unsaved > 0 {
            self.save_manifest(&folder, &key, &plan.diff.removed_source_names, witness.as_ref()).await;
        }

        let moved = run.is_revoked();
        if moved {
            self.manifests.lock().unwrap().remove(&key);
        }
        let mut status = status(processed, false, last_error);
        status.read_only_skipped = self.is_remote_read_only(remote);
        on_progress(status.clone());
        RunOutcome { left: total - processed, moved, status }
    }

    /// Takes over the copies that other clients made in this folder since it was planned, so that
    /// they are not made again. This is one request as long as nobody else works here.
    async fn take_over(
        &self,
        folder: &OpenFolder<'_>,
        plan: &FolderPlan,
        config: &MediaCacheConfig,
        on_manifest: &mut (dyn FnMut(MediaCacheManifest) + Send),
    ) {
        // A copy of the other client and an old one that has to be made again look the same.
        if plan.refresh_before.is_some() {
            return;
        }
        let Ok(mut files) = self.backend.list(folder.remote, folder.cache_dir).await else { return };
        {
            let ours = folder.stored.lock().unwrap();
            files.retain(|f| {
                !f.is_dir && f.name != MEDIA_CACHE_MANIFEST_NAME && !ours.contains(&f.name)
            });
        }
        if files.iter().all(|f| plan.existing_files.contains(&f.name)) {
            return;
        }
        folder.shared.store(true, Ordering::Relaxed);
        let theirs = self.read_manifest(folder.remote, folder.cache_dir).await.unwrap_or_default();
        let all: HashMap<&str, &FileEntry> = files.iter().map(|f| (f.name.as_str(), f)).collect();
        let mut new = all.clone();
        new.retain(|name, _| !plan.existing_files.contains(*name));
        let mut found = false;
        let manifest = {
            let mut map = self.manifests.lock().unwrap();
            let manifest = map.entry(Self::folder_key(&plan.remote, &plan.path)).or_default();
            for entry in &plan.diff.to_process {
                if manifest.entries.get(&entry.name) != plan.known.get(&entry.name) {
                    continue;
                }
                let recorded = theirs.entries.get(&entry.name).filter(|record| {
                    record.describes(entry) && copies_exist(record, &all)
                });
                // A video has two copies, and maybe only the first one is there.
                let copied = || adopt_copies(entry, &new, config).filter(|_| is_image_entry(entry));
                if let Some(record) = recorded.cloned().or_else(copied) {
                    manifest.entries.insert(entry.name.clone(), record);
                    found = true;
                }
            }
            manifest.clone()
        };
        if found {
            on_manifest(manifest);
        }
    }

    /// Remembers that a file on a remote was uploaded from this device. Its copies are made from
    /// `file` then, without downloading it again.
    pub fn add_local_copy(&self, remote: &str, path: &str, file: PathBuf) {
        let place = (remote.to_string(), path.trim_matches('/').to_string());
        let copy = LocalCopy { file, uploaded_at: now_millis() };
        self.local_copies.lock().unwrap().insert(place, copy);
    }

    /// The file on this device that this one was uploaded from, unless one of them changed.
    fn local_copy(&self, remote: &str, entry: &FileEntry) -> Option<PathBuf> {
        const TOLERANCE: i64 = MediaCacheManifest::MOD_TIME_TOLERANCE_MS;
        /// The clock of the storage may be a bit ahead.
        const CLOCK_DIFFERENCE: i64 = 60_000;
        let place = (remote.to_string(), entry.path.trim_matches('/').to_string());
        let copy = self.local_copies.lock().unwrap().get(&place)?.clone();
        let file = fs::metadata(&copy.file).ok().filter(|m| m.is_file() && m.len() > 0)?;
        let time = file.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as i64;
        let remote_time = entry.mod_time_millis;
        // Some storages can't keep the date of a file and report when it was uploaded.
        let is_same = file.len() as i64 == entry.size
            && ((time - remote_time).abs() <= TOLERANCE
                || (time..=copy.uploaded_at + CLOCK_DIFFERENCE).contains(&remote_time));
        is_same.then_some(copy.file)
    }

    /// The pictures and videos in a file or folder of the local storage: their path below it, and
    /// where they are. For a file the path is empty.
    pub fn local_media(&self, path: &str) -> Vec<(String, PathBuf)> {
        let Some(root) = self.local_storage_root.as_ref().and_then(|r| fs::canonicalize(r).ok()) else {
            return Vec::new();
        };
        let Ok(top) = fs::canonicalize(root.join(path.trim_matches('/'))) else { return Vec::new() };
        if !top.starts_with(&root) {
            return Vec::new();
        }
        let files = walkdir::WalkDir::new(&top).into_iter().flatten();
        let files = files.filter(|f| f.file_type().is_file()).filter_map(|f| {
            let inside = f.path().strip_prefix(&top).ok()?;
            let parts: Option<Vec<&str>> = inside.iter().map(|part| part.to_str()).collect();
            Some((parts?.join("/"), f.into_path()))
        });
        files.filter(|(_, file)| is_media_file(file)).collect()
    }

    /// Makes the copies of the pictures in a folder that were uploaded from this device. Nothing is
    /// downloaded. Returns whether everything was done before `stop` was set.
    pub async fn cache_uploaded(
        &self,
        remote: &str,
        folder_path: &str,
        config: &MediaCacheConfig,
        stop: &AtomicBool,
        on_manifest: &mut (dyn FnMut(MediaCacheManifest) + Send),
    ) -> bool {
        if !self.may_cache(config, remote, folder_path).await {
            return true;
        }
        let Ok(entries) = self.backend.list(remote, folder_path).await else { return false };
        let planned =
            self.plan_folder(remote, folder_path, &entries, config, false, None, on_manifest).await;
        let Planned::Work(mut plan) = planned else { return true };
        plan.diff.to_process.retain(|e| is_image_entry(e) && self.local_copy(remote, e).is_some());
        if plan.diff.to_process.is_empty() {
            return true;
        }
        plan.begin_anywhere();
        self.run_plan(&plan, config, stop, on_manifest, &mut |_| {}, &|| {}).await.left == 0
    }

    pub(crate) fn look_every(&self) -> Duration {
        *self.look_every.lock().unwrap()
    }

    /// For tests: how long clients wait before they look for the work of others.
    #[doc(hidden)]
    pub fn set_look_every(&self, time: Duration) {
        *self.look_every.lock().unwrap() = time;
    }

    /// Brings `.img` of one folder up to date: plans the work and does it.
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
        let planned = self
            .plan_folder(
                remote,
                folder_path,
                folder_entries,
                config,
                force_retry_read_only,
                None,
                &mut on_manifest,
            )
            .await;
        match planned {
            Planned::Done(status) => {
                on_progress(status.clone());
                status
            }
            Planned::Work(plan) => {
                self.run_plan(&plan, config, &cancel_flag, &mut on_manifest, &mut on_progress, &|| {})
                    .await
                    .status
            }
        }
    }

    /// Caches one picture right away, for the image viewer. Returns the copy, also when it was
    /// there already.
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
        let clean = folder_path.trim_matches('/').to_string();
        if entry.is_dir
            || !is_image_entry(entry)
            || is_inside_media_cache_path(&clean)
            || self.is_remote_read_only(remote)
            || !self.may_cache(&cfg, remote, &clean).await
        {
            return None;
        }

        let key = Self::folder_key(remote, &clean);
        let cache_dir = media_cache_dir_path(&clean);
        if !self.has_manifest(remote, &clean) {
            let (_, stored) = self.read_cache_dir(remote, &cache_dir, true).await.ok()?;
            if !stored.entries.is_empty() {
                self.manifests.lock().unwrap().entry(key.clone()).or_insert(stored);
            }
        }
        if let Some(record) = self.get_cached_entry(remote, &clean, &entry.name) {
            if record.describes(entry) {
                return Some(record);
            }
        }

        let run = self.register_run(remote, &clean)?;
        let (stored, shared) = Default::default();
        let folder =
            OpenFolder { remote, cache_dir: &cache_dir, run: &run, created: OnceCell::new(), stored, shared };
        match self.process_entry(&folder, entry, &cfg, local_source).await {
            Ok(Some(record)) => {
                on_manifest(self.remember(&key, &entry.name, record.clone()));
                self.save_manifest(&folder, &key, &[], Some(entry)).await;
                Some(record)
            }
            Err(CacheError::Storage(err)) if Self::is_likely_read_only_error(&err) => {
                self.read_only_remotes.lock().unwrap().insert(remote.to_string());
                None
            }
            _ => None,
        }
    }

    /// Sets how many files are converted at the same time, over all folders.
    pub fn set_parallel_jobs(&self, limit: usize) {
        self.jobs.set_limit(limit);
    }

    /// Announces that these files or folders are about to be moved, renamed or deleted. Work on
    /// them loses the right to write, and this returns once no write is under way any more. New
    /// work on them starts only after the returned guard is dropped.
    pub async fn begin_file_operation(
        self: &Arc<Self>,
        paths: Vec<(String, String)>,
    ) -> FileOperationGuard {
        let (id, gates) = {
            let mut access = self.access.lock().unwrap();
            access.next_id += 1;
            let id = access.next_id;
            access.operations.push((id, paths.clone()));
            let mut gates = Vec::new();
            for run in &access.runs {
                if paths.iter().any(|(r, p)| *r == run.remote && is_same_or_below(&run.path, p)) {
                    run.revoked.store(true, Ordering::SeqCst);
                    gates.push(Arc::clone(&run.gate));
                }
            }
            (id, gates)
        };
        let guard = FileOperationGuard { manager: Arc::clone(self), id, paths };
        for gate in gates {
            let _ = gate.write().await;
        }
        guard
    }

    /// Registers work on a folder. `None` while a file operation is changing that folder.
    fn register_run(&self, remote: &str, path: &str) -> Option<RunGuard<'_>> {
        let mut access = self.access.lock().unwrap();
        let busy = access.operations.iter().flat_map(|(_, paths)| paths);
        if busy.into_iter().any(|(r, p)| r == remote && is_same_or_below(path, p)) {
            return None;
        }
        access.next_id += 1;
        let run = ActiveRun {
            id: access.next_id,
            remote: remote.to_string(),
            path: path.to_string(),
            revoked: Arc::new(AtomicBool::new(false)),
            gate: Arc::new(RwLock::new(())),
        };
        access.runs.push(run.clone());
        Some(RunGuard { manager: self, run })
    }

    /// The files in `.img` and what the manifest says about them. An error means that this can't be
    /// told right now. That is not the same as an empty cache, which would be made all over again.
    async fn read_cache_dir(
        &self,
        remote: &str,
        cache_dir: &str,
        expected: bool,
    ) -> Result<(Vec<FileEntry>, MediaCacheManifest), String> {
        let mut files = match self.backend.list(remote, cache_dir).await {
            Ok(files) => files,
            Err(e) if expected && !is_missing_error(&e.to_string()) => return Err(e.to_string()),
            Err(_) => Vec::new(),
        };
        files.retain(|e| !e.is_dir);
        let manifest = if files.iter().any(|e| e.name == MEDIA_CACHE_MANIFEST_NAME) {
            self.read_manifest(remote, cache_dir).await?
        } else {
            MediaCacheManifest::default()
        };
        Ok((files, manifest))
    }

    /// A manifest that is missing or damaged counts as empty.
    async fn read_manifest(&self, remote: &str, cache_dir: &str) -> Result<MediaCacheManifest, String> {
        let path = join_path(cache_dir, MEDIA_CACHE_MANIFEST_NAME);
        match self.backend.read_text(remote, &path, MAX_MANIFEST_BYTES).await {
            Ok(raw) => Ok(serde_json::from_str(&raw).unwrap_or_default()),
            Err(e) if is_missing_error(&e.to_string()) => Ok(MediaCacheManifest::default()),
            Err(e) => Err(e.to_string()),
        }
    }

    fn remember(&self, key: &str, name: &str, record: CachedMediaEntry) -> MediaCacheManifest {
        let mut map = self.manifests.lock().unwrap();
        let manifest = map.entry(key.to_string()).or_default();
        manifest.schema_version = MediaCacheManifest::CURRENT_SCHEMA_VERSION;
        manifest.updated_at_millis = now_millis();
        manifest.entries.insert(name.to_string(), record);
        manifest.clone()
    }

    /// Writes the manifest. Records that another device or app stored in the meantime are kept.
    async fn save_manifest(
        &self,
        folder: &OpenFolder<'_>,
        key: &str,
        removed: &[String],
        witness: Option<&FileEntry>,
    ) {
        let stored = self.read_manifest(folder.remote, folder.cache_dir).await.unwrap_or_default();
        let Some(_permit) = folder.run.may_write().await else { return };
        // Another app may have moved the folder. Writing would bring it back.
        if let Some(entry) = witness {
            if self.backend.stat(folder.remote, &entry.path).await.is_err() {
                return;
            }
        }
        let body = {
            let mut map = self.manifests.lock().unwrap();
            let manifest = map.entry(key.to_string()).or_default();
            for (name, theirs) in stored.entries {
                let ours = manifest.entries.get(&name);
                // Two clients at the same speed make the same copies. Only the records differ then.
                if !removed.contains(&name) && ours != Some(&theirs) {
                    folder.shared.store(true, Ordering::Relaxed);
                }
                if !removed.contains(&name)
                    && ours.is_none_or(|o| o.updated_at_millis < theirs.updated_at_millis)
                {
                    manifest.entries.insert(name, theirs);
                }
            }
            manifest.schema_version = MediaCacheManifest::CURRENT_SCHEMA_VERSION;
            manifest.updated_at_millis = now_millis();
            serde_json::to_string(manifest)
        };
        if let Ok(body) = body {
            let path = join_path(folder.cache_dir, MEDIA_CACHE_MANIFEST_NAME);
            let _ = self.backend.write_text(folder.remote, &path, &body).await;
        }
        self.save_new_prints(folder, key).await;
    }

    /// Makes sure that there is a `.img`. Converting takes a while: when `entry` is gone by now, its
    /// folder may be too, and writing would bring that folder back.
    async fn create_cache_dir(
        &self,
        folder: &OpenFolder<'_>,
        entry: &FileEntry,
    ) -> Result<(), CacheError> {
        if self.backend.stat(folder.remote, &entry.path).await.is_err() {
            return Err(CacheError::Gone);
        }
        folder
            .created
            .get_or_try_init(|| async {
                let made = self.backend.mkdir(folder.remote, folder.cache_dir).await;
                made.map_err(|e| CacheError::Storage(e.to_string()))
            })
            .await?;
        Ok(())
    }

    /// Puts a finished copy into `.img`.
    async fn store(
        &self,
        folder: &OpenFolder<'_>,
        entry: &FileEntry,
        copy: &Path,
        name: &str,
    ) -> Result<(), CacheError> {
        let _permit = folder.run.may_write().await.ok_or(CacheError::Gone)?;
        self.create_cache_dir(folder, entry).await?;
        let dest = join_path(folder.cache_dir, name);
        folder.stored.lock().unwrap().insert(name.to_string());
        self.backend
            .upload_local(&copy.to_string_lossy(), folder.remote, &dest)
            .await
            .map_err(|e| CacheError::Storage(e.to_string()))
    }

    /// Deletes older copies of a file that the new one does not overwrite, such as another format.
    async fn delete_replaced(
        &self,
        folder: &OpenFolder<'_>,
        plan: &FolderPlan,
        entry: &FileEntry,
        record: &CachedMediaEntry,
    ) {
        let mut old = possible_copy_names(entry);
        if let Some(before) = plan.known.get(&entry.name) {
            old.extend([before.cached_file_name.clone(), before.poster_file_name.clone()]);
        }
        old.sort();
        old.dedup();
        for name in old {
            if name == record.cached_file_name
                || name == record.poster_file_name
                || !plan.existing_files.contains(&name)
            {
                continue;
            }
            let Some(_permit) = folder.run.may_write().await else { return };
            let _ = self.backend.delete(folder.remote, &join_path(folder.cache_dir, &name), false).await;
        }
    }

    async fn process_entry(
        &self,
        folder: &OpenFolder<'_>,
        entry: &FileEntry,
        cfg: &MediaCacheConfig,
        local_source: Option<&Path>,
    ) -> Result<Option<CachedMediaEntry>, CacheError> {
        let mut record = CachedMediaEntry {
            source_name: entry.name.clone(),
            source_size: entry.size,
            source_mod_time_millis: entry.mod_time_millis,
            ..Default::default()
        };
        if is_image_entry(entry) {
            self.process_image(folder, entry, cfg, local_source, &mut record).await?;
        } else if is_video_entry(entry) {
            self.process_video(folder, entry, cfg, &mut record).await?;
        }
        record.updated_at_millis = now_millis();
        let place = (folder.remote.to_string(), entry.path.trim_matches('/').to_string());
        self.local_copies.lock().unwrap().remove(&place);
        let made = !record.cached_file_name.is_empty() || !record.poster_file_name.is_empty();
        Ok(made.then_some(record))
    }

    async fn process_image(
        &self,
        folder: &OpenFolder<'_>,
        entry: &FileEntry,
        cfg: &MediaCacheConfig,
        local_source: Option<&Path>,
        record: &mut CachedMediaEntry,
    ) -> Result<(), CacheError> {
        let usable = |p: &&Path| fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() > 0);
        let source = match local_source.filter(usable) {
            Some(path) => SourceFile::Borrowed(path.to_path_buf()),
            None => self.source_file(folder.remote, entry).await?,
        };
        let out = self.temp_file("img_out", cfg.image_algorithm.file_extension());
        let copy = self
            .compressor
            .compress_image(
                source.path(),
                out.path(),
                cfg.image_algorithm,
                cfg.image_quality_percent,
                cfg.image_max_dimension_px,
            )
            .await
            .map_err(CacheError::Broken)?;
        let print = Self::print_of_copy(entry, &copy.output_file, Some(source.path()), now_millis()).await;
        drop(source);
        let name = cfg.cached_image_file_name(&entry.name);
        self.store(folder, entry, &copy.output_file, &name).await?;
        if let Some(print) = print {
            self.add_new_print(folder, entry, print);
        }
        record.media_kind = MediaKind::Image;
        record.cached_file_name = name;
        record.cached_mime_type = copy.mime_type;
        record.cached_size = copy.size_bytes;
        record.settings_fingerprint = cfg.image_settings_fingerprint();
        Ok(())
    }

    async fn process_video(
        &self,
        folder: &OpenFolder<'_>,
        entry: &FileEntry,
        cfg: &MediaCacheConfig,
        record: &mut CachedMediaEntry,
    ) -> Result<(), CacheError> {
        record.media_kind = MediaKind::Video;
        record.settings_fingerprint = cfg.video_settings_fingerprint();
        let transcode =
            cfg.video_algorithm.transcodes_full_video() && entry.size <= cfg.max_video_source_bytes();
        let poster_name = cfg.cached_video_poster_file_name(&entry.name);
        let poster_file =
            self.temp_file("vid_poster", poster_name.rsplit('.').next().unwrap_or("webp"));

        // A video that is not converted is streamed for its poster, without a full download.
        let mut source = self.existing_source_file(folder.remote, entry).map(SourceFile::Borrowed);
        if transcode && source.is_none() {
            source = Some(self.source_file(folder.remote, entry).await?);
        }
        let stream = match &source {
            Some(_) => None,
            None => {
                let registered = self.backend.register_stream(folder.remote, &entry.path).await;
                Some(registered.map_err(|e| CacheError::Storage(e.to_string()))?)
            }
        };
        let input = match (&source, &stream) {
            (Some(file), _) => file.path().to_string_lossy().into_owned(),
            (_, Some(stream)) => stream.url.clone(),
            _ => return Ok(()),
        };
        let poster = self
            .compressor
            .extract_video_poster(
                &input,
                stream.is_some(),
                poster_file.path(),
                cfg.image_algorithm,
                cfg.image_quality_percent,
                cfg.image_max_dimension_px,
            )
            .await;
        if let Some(stream) = stream {
            let _ = self.backend.revoke_stream(&stream.token).await;
        }
        if let Ok(Some(poster)) = poster {
            if poster.size_bytes > 0 {
                self.store(folder, entry, &poster.output_file, &poster_name).await?;
                record.poster_file_name = poster_name;
                record.poster_size = poster.size_bytes;
            }
        }

        if let (true, Some(source)) = (transcode, source) {
            let out = self.temp_file("vid_out", cfg.video_algorithm.file_extension());
            let converted = self
                .compressor
                .compress_video(
                    source.path(),
                    out.path(),
                    cfg.video_algorithm,
                    cfg.video_quality_percent,
                    cfg.video_max_width_px,
                )
                .await;
            drop(source);
            match converted {
                Ok(video) => {
                    let name = cfg.cached_video_file_name(&entry.name);
                    self.store(folder, entry, &video.output_file, &name).await?;
                    record.cached_file_name = name;
                    record.cached_mime_type = video.mime_type;
                    record.cached_size = video.size_bytes;
                }
                // The poster alone is still useful.
                Err(err) if record.poster_file_name.is_empty() => return Err(CacheError::Broken(err)),
                Err(_) => {}
            }
        } else if record.poster_file_name.is_empty() {
            return Err(CacheError::Broken("no picture could be read from the video".to_string()));
        }
        Ok(())
    }

    fn temp_file(&self, prefix: &str, extension: &str) -> SourceFile {
        let _ = fs::create_dir_all(&self.work_dir);
        SourceFile::Temporary(self.work_dir.join(format!("{prefix}_{}.{extension}", Uuid::new_v4())))
    }

    fn existing_source_file(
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
        if let Some(uploaded) = self.local_copy(remote, entry) {
            return Some(uploaded);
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

    async fn source_file(&self, remote: &str, entry: &FileEntry) -> Result<SourceFile, CacheError> {
        if let Some(existing) = self.existing_source_file(remote, entry) {
            return Ok(SourceFile::Borrowed(existing));
        }
        let extension: String = entry
            .name
            .rsplit('.')
            .next()
            .unwrap_or("bin")
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .take(8)
            .collect();
        let file = self.temp_file("src", if extension.is_empty() { "bin" } else { &extension });
        self.backend
            .download_local(remote, &entry.path, &file.path().to_string_lossy())
            .await
            .map_err(|e| CacheError::Storage(e.to_string()))?;
        Ok(file)
    }

    /// Compares a folder with its manifest and the files in `.img`.
    ///
    /// A copy counts as long as it was made from the file as it is now, with any settings. Copies
    /// that no record mentions, for example because another device wrote its manifest at the same
    /// time, are adopted when they are newer than their file.
    pub fn compute_folder_diff(
        folder_entries: &[FileEntry],
        existing_manifest: &MediaCacheManifest,
        existing_cache_files: &[FileEntry],
        config: &MediaCacheConfig,
        refresh_before: Option<i64>,
    ) -> FolderCacheDiff {
        let files: HashMap<&str, &FileEntry> =
            existing_cache_files.iter().map(|e| (e.name.as_str(), e)).collect();
        let mut media_entries: Vec<&FileEntry> =
            folder_entries.iter().filter(|e| is_cacheable_media_entry(e)).collect();
        media_entries.sort_by_key(|e| (!is_image_entry(e), e.name.to_ascii_lowercase()));
        let media_names: HashSet<&str> = media_entries.iter().map(|e| e.name.as_str()).collect();

        let mut to_process = Vec::new();
        let mut up_to_date = BTreeMap::new();
        let mut adopted = 0;
        for entry in media_entries {
            let recorded = existing_manifest.entries.get(&entry.name);
            let record = match recorded {
                Some(record) => (record.describes(entry) && copies_exist(record, &files)
                    && refresh_before.is_none_or(|t| record.updated_at_millis >= t))
                .then(|| record.clone()),
                None if refresh_before.is_none() => {
                    let found = adopt_copies(entry, &files, config);
                    adopted += usize::from(found.is_some());
                    found
                }
                None => None,
            };
            match record {
                Some(record) => {
                    up_to_date.insert(entry.name.clone(), record);
                }
                None => to_process.push(entry.clone()),
            }
        }

        let removed_source_names: Vec<String> = existing_manifest
            .entries
            .keys()
            .filter(|name| !media_names.contains(name.as_str()))
            .cloned()
            .collect();

        // Copies of files that are still there are never deleted here.
        let prefixes: HashSet<String> =
            media_names.iter().map(|n| MediaCacheConfig::sanitize_cache_prefix(n)).collect();
        let has_source = |name: &str| {
            name.match_indices('.').any(|(dot, _)| prefixes.contains(&name[..dot]))
        };
        let mut orphan_cache_files: Vec<String> = files
            .keys()
            .filter(|name| **name != MEDIA_CACHE_MANIFEST_NAME && !has_source(name))
            .map(|name| name.to_string())
            .collect();
        orphan_cache_files.sort();

        FolderCacheDiff { to_process, up_to_date, adopted, orphan_cache_files, removed_source_names }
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

/// The storage answered, and there is no such file or folder.
pub(crate) fn is_missing_error(msg: &str) -> bool {
    let l = msg.to_ascii_lowercase();
    ["not found", "no such file", "does not exist", "doesn't exist"].iter().any(|m| l.contains(m))
}

/// The copies a record names are really there.
fn copies_exist(record: &CachedMediaEntry, files: &HashMap<&str, &FileEntry>) -> bool {
    let mut names = [&record.cached_file_name, &record.poster_file_name]
        .into_iter()
        .filter(|name| !name.is_empty())
        .peekable();
    names.peek().is_some() && names.all(|name| files.contains_key(name.as_str()))
}

/// Every name that a copy of this file can have, whatever the settings.
fn possible_copy_names(entry: &FileEntry) -> Vec<String> {
    let prefix = MediaCacheConfig::sanitize_cache_prefix(&entry.name);
    let endings: &[&str] = if is_image_entry(entry) {
        &["webp", "jpg", "png"]
    } else {
        &["mp4", "poster.webp", "poster.jpg"]
    };
    endings.iter().map(|ending| format!("{prefix}.{ending}")).collect()
}

/// Makes a record for copies that no manifest mentions.
fn adopt_copies(
    entry: &FileEntry,
    files: &HashMap<&str, &FileEntry>,
    config: &MediaCacheConfig,
) -> Option<CachedMediaEntry> {
    let newest = |wanted: &dyn Fn(&str) -> bool| {
        possible_copy_names(entry)
            .iter()
            .filter(|name| wanted(name))
            .filter_map(|name| files.get(name.as_str()).copied())
            .filter(|f| f.size > 0 && f.mod_time_millis >= entry.mod_time_millis)
            .max_by_key(|f| f.mod_time_millis)
    };
    let is_image = is_image_entry(entry);
    let is_poster = |name: &str| !is_image && !name.ends_with(".mp4");
    let copy = newest(&|name| !is_poster(name));
    let poster = newest(&is_poster);
    if is_image && copy.is_none() || !is_image && poster.is_none() {
        return None;
    }
    let made = copy.into_iter().chain(poster).map(|f| f.mod_time_millis).max().unwrap_or(0);
    Some(CachedMediaEntry {
        source_name: entry.name.clone(),
        source_size: entry.size,
        source_mod_time_millis: entry.mod_time_millis,
        media_kind: if is_image { MediaKind::Image } else { MediaKind::Video },
        cached_file_name: copy.map(|f| f.name.clone()).unwrap_or_default(),
        cached_mime_type: copy
            .map(|f| match f.name.rsplit('.').next() {
                Some("webp") => "image/webp",
                Some("jpg") => "image/jpeg",
                Some("png") => "image/png",
                _ => "video/mp4",
            })
            .unwrap_or_default()
            .to_string(),
        cached_size: copy.map_or(0, |f| f.size),
        poster_file_name: poster.map(|f| f.name.clone()).unwrap_or_default(),
        poster_size: poster.map_or(0, |f| f.size),
        settings_fingerprint: if is_image {
            config.image_settings_fingerprint()
        } else {
            config.video_settings_fingerprint()
        },
        updated_at_millis: made,
    })
}

fn build_status(
    remote: &str,
    folder_path: &str,
    manifest: &MediaCacheManifest,
    is_syncing: bool,
    processed_count: usize,
    total_to_process: usize,
    last_error: Option<String>,
) -> FolderCacheStatus {
    let records = || manifest.entries.values();
    FolderCacheStatus {
        remote: remote.to_string(),
        folder_path: folder_path.to_string(),
        is_syncing,
        processed_count,
        total_to_process,
        cached_item_count: manifest.entries.len(),
        total_original_bytes: records().map(|e| e.source_size).sum(),
        total_cached_bytes: records().map(|e| e.cached_size + e.poster_size).sum(),
        read_only_skipped: false,
        last_error,
    }
}

pub fn now_millis() -> i64 {
    chrono::Utc::now().timestamp_millis()
}
