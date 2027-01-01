//! The search for duplicates with the real engine, on an online kind of remote and through `crypt`.

mod common;

use common::encoded;
use mobile_rclone_desktop::backend::{FfiRcloneBackend, RcloneBackend};
use mobile_rclone_desktop::duplicates::{CompareError, DuplicateFinder, Which};
use mobile_rclone_desktop::media_cache::{
    FolderMediaCacheManager, PriorityMediaCacheScheduler, RustMediaCompressor,
};
use mobile_rclone_desktop::models::{CryptSetupRequest, DuplicateConfig, MediaCacheConfig};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;
use tokio::runtime::Handle;

async fn check(finder: &DuplicateFinder) -> usize {
    finder.check_now();
    while finder.view().running.is_some() {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    finder.view().groups.len()
}

#[tokio::test(flavor = "multi_thread")]
async fn finds_compares_and_deletes_with_the_real_engine() {
    let name = match std::env::consts::OS {
        "windows" => "rclonebridge.dll",
        "macos" => "librclonebridge.dylib",
        _ => "librclonebridge.so",
    };
    let lib = Path::new(env!("CARGO_MANIFEST_DIR")).join("native").join(name);
    let backend: Arc<dyn RcloneBackend> = Arc::new(FfiRcloneBackend::load(Some(&lib)).unwrap());
    let tmp = TempDir::new().unwrap();
    let in_tmp = |name: &str| tmp.path().join(name).to_string_lossy().into_owned();
    std::fs::create_dir_all(tmp.path().join("files")).unwrap();
    backend.init(&in_tmp("vault"), "", &in_tmp("files")).await.unwrap();
    backend.save_remote("mem", "memory", &BTreeMap::new(), &[]).await.unwrap();
    let crypt = CryptSetupRequest {
        name: "secret".into(),
        target_remote: "mem:vault/data".into(),
        password: "a long password for this test".into(),
        salt: "and a salt for it".into(),
        ..Default::default()
    };
    backend.setup_crypt(&crypt).await.unwrap();

    let cache = MediaCacheConfig { enabled: true, all_remotes: true, ..Default::default() };
    let manager = Arc::new(FolderMediaCacheManager::new(
        backend.clone(),
        Arc::new(RustMediaCompressor),
        tmp.path(),
        None,
    ));
    let scheduler = Arc::new(PriorityMediaCacheScheduler::new(
        Arc::clone(&manager),
        Handle::current(),
        cache.clone(),
        Arc::new(|_: String, _: String, _: _| {}),
        Arc::new(|_: String, _: String, _: _| {}),
        Arc::new(|_: _| {}),
    ));

    for (remote, top) in [("mem", "box"), ("secret", "Photos 照片")] {
        let (a, b) = (format!("{top}/Trips/Oslo"), format!("{top}/Backup/old/Oslo"));
        for n in 0..5 {
            for (folder, ext, width) in [(&a, "png", 480), (&b, "jpg", 200)] {
                let name = format!("{n}.{ext}");
                let file = in_tmp(&name);
                std::fs::write(&file, encoded(n, width, &name)).unwrap();
                backend.upload_local(&file, remote, &format!("{folder}/{name}")).await.unwrap();
            }
        }
        for folder in [&a, &b] {
            let entries = backend.list(remote, folder).await.unwrap();
            let stop = Arc::new(AtomicBool::new(false));
            manager.sync_folder(remote, folder, &entries, &cache, false, stop, |_| {}, |_| {}).await;
            let prints = format!("{folder}/.img/fingerprints/v1.json");
            assert!(backend.stat(remote, &prints).await.unwrap().size > 500, "{remote}:{prints}");
        }
        let finder = DuplicateFinder::new(
            Arc::clone(&manager),
            Arc::clone(&scheduler),
            Handle::current(),
            tmp.path().join(remote),
            DuplicateConfig { min_images: 4, ..Default::default() },
            cache.clone(),
            || {},
        );
        finder.set_remotes(vec![remote.to_string()]);
        assert_eq!(check(&finder).await, 1, "{remote}");
        // The top of the first one has only buckets, so the results are in one of them.
        finder.share_now("here").await;
        let home = if remote == "mem" { "box/" } else { "" };
        let shared = backend.list(remote, &format!("{home}.mobile-rclone/duplicates")).await.unwrap();
        assert_eq!(shared.len(), 1, "{remote}");
        let shown = finder.compare(remote, &a, &b).await.unwrap();
        assert_eq!(shown.pairs.len(), 5);
        assert_eq!(shown.better(0), Some(Which::Left));

        backend.write_text(remote, &format!("{b}/new.txt"), "new").await.unwrap();
        assert_eq!(finder.delete(&shown, Which::Right, true).await, Err(CompareError::Changed));
        let shown = finder.compare(remote, &a, &b).await.unwrap();
        assert_eq!(finder.delete(&shown, Which::Right, false).await, Ok(5));
        let left: Vec<String> =
            backend.list(remote, &b).await.unwrap().into_iter().filter(|e| !e.is_dir).map(|e| e.name).collect();
        assert_eq!(left, ["new.txt"]);
        assert!(finder.view().groups.is_empty());

        // The same with a whole folder, which another app deletes afterwards.
        let copy = format!("{top}/Copy");
        for n in 0..5 {
            let file = in_tmp(&format!("{n}.png"));
            backend.upload_local(&file, remote, &format!("{copy}/{n}.png")).await.unwrap();
        }
        let entries = backend.list(remote, &copy).await.unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        manager.sync_folder(remote, &copy, &entries, &cache, false, stop, |_| {}, |_| {}).await;
        assert_eq!(check(&finder).await, 1);
        let shown = finder.compare(remote, &a, &copy).await.unwrap();
        assert_eq!(finder.delete(&shown, Which::Right, true).await, Ok(5));
        let rest = backend.list(remote, &copy).await.unwrap_or_default();
        assert!(rest.is_empty(), "{rest:?}");
        assert!(matches!(finder.compare(remote, &a, &copy).await, Err(CompareError::Gone(_))));
        let kept = backend.list(remote, &a).await.unwrap();
        assert_eq!(kept.iter().filter(|e| !e.is_dir).count(), 5);
        assert!(finder.view().groups.is_empty());
    }
}
