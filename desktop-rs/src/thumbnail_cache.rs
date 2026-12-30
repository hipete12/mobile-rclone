use crate::backend::RcloneBackend;
use crate::helpers::{
    cache_key_file_name, is_image_entry, is_video_entry, thumbnail_cache_key,
};
use crate::models::{FileEntry, LOCAL_REMOTE};
use lru::LruCache;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;
use tokio::sync::{Mutex as AsyncMutex, Semaphore};
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct DecodedThumb {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

impl DecodedThumb {
    pub fn aspect_ratio(&self) -> f32 {
        let w = self.width.max(1) as f32;
        let h = self.height.max(1) as f32;
        (w / h).clamp(0.25, 4.0)
    }
}

/// The last used previews, limited by their size: one for a wide grid takes 5 MB, a small one 20 kB.
struct MemoryCache {
    items: LruCache<String, Arc<DecodedThumb>>,
    bytes: usize,
    max_bytes: usize,
}

impl MemoryCache {
    fn put(&mut self, key: String, thumb: Arc<DecodedThumb>) {
        self.bytes += thumb.rgba.len();
        if let Some((_, old)) = self.items.push(key, thumb) {
            self.bytes -= old.rgba.len();
        }
        while self.bytes > self.max_bytes && self.items.len() > 1 {
            let Some((_, old)) = self.items.pop_lru() else { break };
            self.bytes -= old.rgba.len();
        }
    }
}

/// Reading the whole folder for every new preview would be slow.
const SAVES_PER_TRIM: usize = 16;

/// Two-level (in-memory LRU + bounded disk cache) asynchronous thumbnail loader
/// supporting images, `.img/` compressed previews, `.img/` video poster frames,
/// local fast path, `open_cache` reuse, concurrency capping, and per-key deduplication.
pub struct ThumbnailCache {
    backend: Arc<dyn RcloneBackend>,
    thumb_dir: PathBuf,
    open_cache_dir: PathBuf,
    local_storage_root: Option<PathBuf>,
    memory_cache: Mutex<MemoryCache>,
    semaphore: Arc<Semaphore>,
    key_locks: Mutex<HashMap<String, Arc<AsyncMutex<()>>>>,
    saves: AtomicUsize,
    max_disk_cache_bytes: u64,
    max_remote_download_bytes: i64,
}

impl ThumbnailCache {
    pub fn new(
        backend: Arc<dyn RcloneBackend>,
        cache_root: &Path,
        local_storage_root: Option<PathBuf>,
        max_concurrency: usize,
        max_memory_bytes: usize,
        max_disk_cache_bytes: u64,
    ) -> Self {
        let thumb_dir = cache_root.join("thumb_cache");
        let open_cache_dir = cache_root.join("open_cache");
        let _ = fs::create_dir_all(&thumb_dir);
        Self {
            backend,
            thumb_dir,
            open_cache_dir,
            local_storage_root,
            memory_cache: Mutex::new(MemoryCache {
                items: LruCache::unbounded(),
                bytes: 0,
                max_bytes: max_memory_bytes,
            }),
            semaphore: Arc::new(Semaphore::new(max_concurrency.max(1))),
            key_locks: Mutex::new(HashMap::new()),
            saves: AtomicUsize::new(0),
            max_disk_cache_bytes,
            max_remote_download_bytes: 35 * 1024 * 1024,
        }
    }

    pub fn compute_key(
        remote: &str,
        entry: &FileEntry,
        target_px: u32,
        cached_remote_path: Option<&str>,
    ) -> String {
        let base = thumbnail_cache_key(remote, entry, target_px);
        match cached_remote_path {
            Some(p) if !p.is_empty() => format!("{}_c", base),
            _ => base,
        }
    }

    pub fn peek_memory(
        &self,
        remote: &str,
        entry: &FileEntry,
        target_px: u32,
        cached_remote_path: Option<&str>,
    ) -> Option<Arc<DecodedThumb>> {
        let can_preview = is_image_entry(entry)
            || (is_video_entry(entry) && cached_remote_path.is_some_and(|p| !p.is_empty()));
        if !can_preview || target_px == 0 {
            return None;
        }
        let key = Self::compute_key(remote, entry, target_px, cached_remote_path);
        self.memory_cache.lock().ok()?.items.get(&key).cloned()
    }

    pub async fn load_thumbnail(
        &self,
        remote: &str,
        entry: &FileEntry,
        target_px: u32,
        cached_remote_path: Option<&str>,
    ) -> Option<Arc<DecodedThumb>> {
        let is_img = is_image_entry(entry);
        let is_video_with_poster =
            is_video_entry(entry) && cached_remote_path.is_some_and(|p| !p.is_empty());
        if (!is_img && !is_video_with_poster) || target_px == 0 {
            return None;
        }

        let key = Self::compute_key(remote, entry, target_px, cached_remote_path);
        if let Some(hit) = self.memory_cache.lock().ok()?.items.get(&key).cloned() {
            return Some(hit);
        }

        let key_lock = {
            let mut locks = self.key_locks.lock().ok()?;
            locks
                .entry(key.clone())
                .or_insert_with(|| Arc::new(AsyncMutex::new(())))
                .clone()
        };
        let thumb = {
            let _guard = key_lock.lock().await;
            self.load_with_turn(remote, entry, key.clone(), target_px, cached_remote_path, is_img)
                .await
        };
        if let Ok(mut locks) = self.key_locks.lock() {
            // One here and one in the map: nobody else waits for this preview.
            if Arc::strong_count(&key_lock) <= 2 {
                locks.remove(&key);
            }
        }
        thumb
    }

    async fn load_with_turn(
        &self,
        remote: &str,
        entry: &FileEntry,
        key: String,
        target_px: u32,
        cached_remote_path: Option<&str>,
        is_img: bool,
    ) -> Option<Arc<DecodedThumb>> {
        if let Some(hit) = self.memory_cache.lock().ok()?.items.get(&key).cloned() {
            return Some(hit);
        }

        // Files on this device are read directly, so their previews only stay in memory.
        let use_disk = remote != LOCAL_REMOTE;
        let disk_file = self.thumb_dir.join(format!("{}.jpg", key));
        if use_disk && disk_file.exists() {
            let disk_clone = disk_file.clone();
            if let Ok(Some(decoded)) =
                tokio::task::spawn_blocking(move || decode_sampled_image(&disk_clone, target_px))
                    .await
            {
                let arc = Arc::new(decoded);
                if let Ok(mut cache) = self.memory_cache.lock() {
                    cache.put(key.clone(), Arc::clone(&arc));
                }
                return Some(arc);
            } else {
                let _ = fs::remove_file(&disk_file);
            }
        }

        let _permit = self.semaphore.acquire().await.ok()?;
        if let Some(hit) = self.memory_cache.lock().ok()?.items.get(&key).cloned() {
            return Some(hit);
        }

        let decoded = self
            .resolve_and_decode(remote, entry, &key, target_px, cached_remote_path, is_img)
            .await?;

        let arc = Arc::new(decoded);
        if use_disk {
            let save_thumb = Arc::clone(&arc);
            let thumb_dir = self.thumb_dir.clone();
            let max_bytes = self.max_disk_cache_bytes;
            let trim = self.saves.fetch_add(1, Ordering::Relaxed) % SAVES_PER_TRIM == 0;
            let _ = tokio::task::spawn_blocking(move || {
                let _ = write_disk_thumb(&disk_file, &save_thumb);
                if trim {
                    trim_disk_cache_dir(&thumb_dir, max_bytes);
                }
            })
            .await;
        }

        if let Ok(mut cache) = self.memory_cache.lock() {
            cache.put(key, Arc::clone(&arc));
        }
        Some(arc)
    }

    async fn resolve_and_decode(
        &self,
        remote: &str,
        entry: &FileEntry,
        key: &str,
        target_px: u32,
        cached_remote_path: Option<&str>,
        is_img: bool,
    ) -> Option<DecodedThumb> {
        // Fast path 0: `.img/` compressed image or video poster
        if let Some(cached_path) = cached_remote_path.filter(|p| !p.is_empty()) {
            if let Some(thumb) = self
                .decode_from_remote_or_local(remote, cached_path, key, target_px)
                .await
            {
                return Some(thumb);
            }
            if !is_img {
                return None;
            }
        }

        if !is_img {
            return None;
        }

        // Fast path 1: direct local read
        if remote == "local" {
            if let Some(root) = &self.local_storage_root {
                if let Some(local_file) = resolve_safe_local_file(root, &entry.path) {
                    if let Ok(Some(thumb)) = tokio::task::spawn_blocking(move || {
                        decode_sampled_image(&local_file, target_px)
                    })
                    .await
                    {
                        return Some(thumb);
                    }
                }
            }
        }

        // Fast path 2: reuse already-downloaded full image in open_cache
        let open_cached = self
            .open_cache_dir
            .join(cache_key_file_name(remote, entry));
        if open_cached.exists() {
            if let Ok(meta) = fs::metadata(&open_cached) {
                if meta.len() > 0 && (entry.size <= 0 || meta.len() as i64 == entry.size) {
                    if let Ok(Some(thumb)) = tokio::task::spawn_blocking(move || {
                        decode_sampled_image(&open_cached, target_px)
                    })
                    .await
                    {
                        return Some(thumb);
                    }
                }
            }
        }

        if entry.size > self.max_remote_download_bytes {
            return None;
        }

        self.decode_from_remote_or_local(remote, &entry.path, key, target_px)
            .await
    }

    async fn decode_from_remote_or_local(
        &self,
        remote: &str,
        remote_rel_path: &str,
        key: &str,
        target_px: u32,
    ) -> Option<DecodedThumb> {
        if remote == "local" {
            if let Some(root) = &self.local_storage_root {
                if let Some(local_file) = resolve_safe_local_file(root, remote_rel_path) {
                    if let Ok(Some(thumb)) = tokio::task::spawn_blocking(move || {
                        decode_sampled_image(&local_file, target_px)
                    })
                    .await
                    {
                        return Some(thumb);
                    }
                }
            }
        }

        let _ = fs::create_dir_all(&self.thumb_dir);
        let tmp_file = self
            .thumb_dir
            .join(format!("dl_{}_{}.tmp", key, Uuid::new_v4()));
        let dl_ok = self
            .backend
            .download_local(remote, remote_rel_path, &tmp_file.to_string_lossy())
            .await
            .is_ok();
        if !dl_ok {
            let _ = fs::remove_file(&tmp_file);
            return None;
        }
        let tmp_clone = tmp_file.clone();
        let decoded =
            tokio::task::spawn_blocking(move || decode_sampled_image(&tmp_clone, target_px))
                .await
                .ok()
                .flatten();
        let _ = fs::remove_file(&tmp_file);
        decoded
    }

    pub async fn resolve_original_source_file(
        &self,
        remote: &str,
        entry: &FileEntry,
    ) -> Option<PathBuf> {
        if remote == "local" {
            if let Some(root) = &self.local_storage_root {
                if let Some(local_file) = resolve_safe_local_file(root, &entry.path) {
                    return Some(local_file);
                }
            }
        }
        let _ = fs::create_dir_all(&self.open_cache_dir);
        let dest = self
            .open_cache_dir
            .join(cache_key_file_name(remote, entry));
        let already = fs::metadata(&dest)
            .map(|m| m.len() > 0 && (entry.size <= 0 || m.len() as i64 == entry.size))
            .unwrap_or(false);
        if already {
            return Some(dest);
        }
        if self
            .backend
            .download_local(remote, &entry.path, &dest.to_string_lossy())
            .await
            .is_ok()
            && fs::metadata(&dest).map(|m| m.len() > 0).unwrap_or(false)
        {
            Some(dest)
        } else {
            let _ = fs::remove_file(&dest);
            None
        }
    }

    pub async fn load_viewer_image(
        &self,
        remote: &str,
        entry: &FileEntry,
        cached_remote_path: Option<&str>,
        max_dim_px: u32,
    ) -> Option<(DecodedThumb, Option<PathBuf>)> {
        if let Some(cached_path) = cached_remote_path.filter(|p| !p.is_empty()) {
            let key = Self::compute_key(remote, entry, max_dim_px, Some(cached_path));
            if let Some(decoded) = self
                .decode_from_remote_or_local(remote, cached_path, &key, max_dim_px)
                .await
            {
                return Some((decoded, None));
            }
        }
        let source = self.resolve_original_source_file(remote, entry).await?;
        let src_clone = source.clone();
        let decoded = tokio::task::spawn_blocking(move || decode_sampled_image(&src_clone, max_dim_px))
            .await
            .ok()
            .flatten()?;
        Some((decoded, Some(source)))
    }

    pub fn store_memory_thumbnail(
        &self,
        remote: &str,
        entry: &FileEntry,
        target_px: u32,
        cached_remote_path: Option<&str>,
        thumb: Arc<DecodedThumb>,
    ) {
        let key = Self::compute_key(remote, entry, target_px, cached_remote_path);
        if let Ok(mut cache) = self.memory_cache.lock() {
            cache.put(key, thumb);
        }
    }

    pub fn clear_memory(&self) {
        if let Ok(mut cache) = self.memory_cache.lock() {
            cache.items.clear();
            cache.bytes = 0;
        }
    }
}

pub fn resolve_safe_local_file(root: &Path, rel_path: &str) -> Option<PathBuf> {
    let clean = rel_path.trim_matches('/');
    if clean.is_empty() {
        return None;
    }
    let root_canon = fs::canonicalize(root).ok()?;
    let candidate = fs::canonicalize(root_canon.join(clean)).ok()?;
    if candidate.starts_with(&root_canon) && candidate.is_file() {
        Some(candidate)
    } else {
        None
    }
}

pub fn decode_sampled_image(path: &Path, max_dim_px: u32) -> Option<DecodedThumb> {
    if !path.exists() || max_dim_px == 0 {
        return None;
    }
    let img = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?
        .decode()
        .ok()?;
    let resized = if img.width().max(img.height()) > max_dim_px {
        img.thumbnail(max_dim_px, max_dim_px)
    } else {
        img
    };
    let rgba = resized.to_rgba8();
    Some(DecodedThumb {
        width: rgba.width() as usize,
        height: rgba.height() as usize,
        rgba: rgba.into_raw(),
    })
}

fn write_disk_thumb(dest: &Path, thumb: &DecodedThumb) -> std::io::Result<()> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let part = dest.with_extension("part");
    let img_buf = image::RgbaImage::from_raw(
        thumb.width as u32,
        thumb.height as u32,
        thumb.rgba.clone(),
    )
    .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "invalid rgba buffer"))?;
    let rgb = image::DynamicImage::ImageRgba8(img_buf).to_rgb8();
    let mut out = fs::File::create(&part)?;
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82);
    enc.encode_image(&rgb)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
    drop(out);
    if fs::rename(&part, dest).is_err() {
        let _ = fs::copy(&part, dest);
        let _ = fs::remove_file(&part);
    }
    Ok(())
}

pub fn trim_disk_cache_dir(dir: &Path, max_bytes: u64) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(PathBuf, u64, SystemTime)> = entries
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if !p.is_file() || p.extension().and_then(|s| s.to_str()) != Some("jpg") {
                return None;
            }
            let meta = e.metadata().ok()?;
            let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            Some((p, meta.len(), mtime))
        })
        .collect();
    files.sort_by_key(|(_, _, t)| *t);
    let mut total: u64 = files.iter().map(|(_, len, _)| *len).sum();
    for (p, len, _) in files {
        if total <= max_bytes {
            break;
        }
        if fs::remove_file(&p).is_ok() {
            total = total.saturating_sub(len);
        }
    }
}
