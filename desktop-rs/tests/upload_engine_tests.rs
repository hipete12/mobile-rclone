//! Copies of uploaded pictures with the real engine, on an online kind of remote and through `crypt`.

mod common;

use async_trait::async_trait;
use common::encoded;
use mobile_rclone_desktop::backend::{FfiRcloneBackend, RcloneBackend};
use mobile_rclone_desktop::media_cache::{
    CompressedOutput, FolderMediaCacheManager, MediaCompressionEngine, RustMediaCompressor,
};
use mobile_rclone_desktop::models::{
    ClipboardEntry, ClipboardMode, ClipboardState, CryptSetupRequest, ImageCompressionAlgorithm,
    MediaCacheConfig, VideoCompressionAlgorithm,
};
use mobile_rclone_desktop::state::DesktopAppState;
use mobile_rclone_desktop::thumbnail_cache::ThumbnailCache;
use mobile_rclone_desktop::vault_seed::DesktopPaths;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tempfile::TempDir;

/// Remembers which files the copies are made from.
#[derive(Default)]
struct Watched(Mutex<Vec<PathBuf>>);

#[async_trait]
impl MediaCompressionEngine for Watched {
    async fn compress_image(
        &self,
        source: &Path,
        dest: &Path,
        algorithm: ImageCompressionAlgorithm,
        quality: u8,
        size: u32,
    ) -> Result<CompressedOutput, String> {
        self.0.lock().unwrap().push(source.to_path_buf());
        RustMediaCompressor.compress_image(source, dest, algorithm, quality, size).await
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

#[test]
fn every_kind_of_upload_uses_the_files_on_this_device() {
    let name = match std::env::consts::OS {
        "windows" => "rclonebridge.dll",
        "macos" => "librclonebridge.dylib",
        _ => "librclonebridge.so",
    };
    let lib = Path::new(env!("CARGO_MANIFEST_DIR")).join("native").join(name);
    let backend: Arc<dyn RcloneBackend> = Arc::new(FfiRcloneBackend::load(Some(&lib)).unwrap());
    let tmp = TempDir::new().unwrap();
    let storage = tmp.path().join("files");
    for folder in ["Trip 照片/day 1", "host/sub"] {
        std::fs::create_dir_all(storage.join(folder)).unwrap();
    }
    let pictures = ["Trip 照片/0.png", "Trip 照片/day 1/1.jpg", "single.png", "host/2.png", "host/sub/3.jpg"];
    for (n, path) in pictures.iter().enumerate() {
        std::fs::write(storage.join(path), encoded(n as u32, 300, path)).unwrap();
    }
    std::fs::write(storage.join("host/notes.txt"), "text").unwrap();

    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let vault = tmp.path().join("vault");
        backend.init(&vault.to_string_lossy(), "", &storage.to_string_lossy()).await.unwrap();
        backend.save_remote("mem", "memory", &BTreeMap::new(), &[]).await.unwrap();
        let crypt = CryptSetupRequest {
            name: "secret".into(),
            target_remote: "mem:vault/data".into(),
            password: "a long password for this test".into(),
            salt: "and a salt for it".into(),
            ..Default::default()
        };
        backend.setup_crypt(&crypt).await.unwrap();
    });
    let paths = DesktopPaths::resolve(Some(&tmp.path().join("data")), Some(&storage));
    let watched = Arc::new(Watched::default());
    let manager = Arc::new(FolderMediaCacheManager::new(
        Arc::clone(&backend),
        Arc::clone(&watched) as Arc<dyn MediaCompressionEngine>,
        &paths.cache_dir,
        Some(storage.clone()),
    ));
    let mut app = DesktopAppState::new(
        Arc::clone(&backend),
        paths.clone(),
        rt.handle().clone(),
        Arc::new(ThumbnailCache::new(Arc::clone(&backend), &paths.cache_dir, None, 2, 1 << 24, 1024)),
        manager,
    );
    app.update_media_cache_config(MediaCacheConfig {
        enabled: true,
        background_crawl_enabled: false,
        ..Default::default()
    });

    let root = std::fs::canonicalize(&storage).unwrap();
    for remote in ["mem", "secret"] {
        let list = |remote: &str, path: &str| rt.block_on(backend.list(remote, path)).unwrap_or_default();
        let local = list("local", "");
        let pick = |name: &str| local.iter().find(|e| e.name == name).unwrap().clone();
        for (top, kind) in [("a", "upload"), ("b", "paste"), ("c", "host")] {
            app.current_remote = remote.to_string();
            app.current_path = top.to_string();
            rt.block_on(backend.mkdir(remote, top)).unwrap();
            watched.0.lock().unwrap().clear();
            let wanted: &[&str] = match kind {
                "upload" => {
                    app.upload_local_remote_entries(vec![pick("Trip 照片"), pick("single.png")]);
                    &pictures[..3]
                }
                "paste" => {
                    let items = vec![pick("Trip 照片"), pick("single.png")].into_iter();
                    let items = items.map(|entry| ClipboardEntry { remote: "local".into(), entry });
                    app.clipboard =
                        Some(ClipboardState { mode: ClipboardMode::Copy, items: items.collect() });
                    app.paste_clipboard_here();
                    &pictures[..3]
                }
                _ => {
                    app.upload_host_paths(vec![storage.join("host")]);
                    &pictures[3..]
                }
            };
            let missing = || -> Vec<&str> {
                let is_missing = |path: &&&str| {
                    let full = format!("{top}/{path}");
                    let (folder, name) = full.rsplit_once('/').unwrap();
                    let copies = list(remote, &format!("{folder}/.img"));
                    let has = |start: &str| copies.iter().any(|c| c.name.starts_with(start));
                    !has(name) || !has(".manifest.json")
                };
                wanted.iter().filter(is_missing).copied().collect()
            };
            let mut tries = 0;
            while !missing().is_empty() {
                tries += 1;
                assert!(tries < 300, "{remote} {kind}: no copy of {:?}", missing());
                app.poll_messages();
                std::thread::sleep(Duration::from_millis(20));
            }
            let sources = watched.0.lock().unwrap().clone();
            assert_eq!(sources.len(), wanted.len(), "{remote} {kind}: {sources:?}");
            for source in sources {
                let source = std::fs::canonicalize(source).unwrap();
                assert!(source.starts_with(&root), "{remote} {kind}: downloaded {source:?}");
            }
        }
    }
    let hidden = walkdir::WalkDir::new(&storage).into_iter().flatten().any(|f| f.file_name() == ".img");
    assert!(!hidden, "files on this device never get a cache");
}
