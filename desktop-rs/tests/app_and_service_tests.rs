//! The desktop app and the service of `mrc` on the same computer.
#![cfg(unix)]

mod common;

use common::computer::{put, Computer};
use common::webdav::WebDav;
use mobile_rclone_desktop::backend::{FfiRcloneBackend, RcloneBackend};
use mobile_rclone_desktop::media_cache::{FolderMediaCacheManager, RustMediaCompressor};
use mobile_rclone_desktop::models::{AppTab, DuplicateConfig, ThemeMode};
use mobile_rclone_desktop::state::DesktopAppState;
use mobile_rclone_desktop::thumbnail_cache::ThumbnailCache;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tempfile::TempDir;
use tokio::runtime::Handle;

fn wait(app: &mut DesktopAppState, what: &str, is_true: impl Fn(&DesktopAppState) -> bool) {
    let begin = Instant::now();
    loop {
        app.poll_messages();
        if is_true(app) {
            return;
        }
        assert!(begin.elapsed() < Duration::from_secs(20), "{what}: {:?}", app.error_message);
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_app_and_the_service_share_settings_and_remotes() {
    let tmp = TempDir::new().unwrap();
    let cloud = WebDav::start(&tmp.path().join("cloud")).await;
    for n in 0..4 {
        put(&cloud, &format!("Photos/A/{n}.png"), 10 + n);
        put(&cloud, &format!("Photos/B/{n}.png"), 10 + n);
    }
    let pc = Computer::with_remote("cloud", &cloud);
    pc.ok(&["cache", "add", "cloud:Photos"]);
    pc.ok(&["duplicates", "config", "--min-pictures", "3", "--daily", "on"]);

    let paths = pc.paths();
    let backend: Arc<dyn RcloneBackend> = Arc::new(FfiRcloneBackend::load(None).unwrap());
    let thumbnails = Arc::new(ThumbnailCache::new(Arc::clone(&backend), &paths.cache_dir, None, 2, 20, 1 << 20));
    let compressor = Arc::new(RustMediaCompressor);
    let manager = FolderMediaCacheManager::new(Arc::clone(&backend), compressor, &paths.cache_dir, None);
    let mut app = DesktopAppState::new(backend, paths.clone(), Handle::current(), thumbnails, Arc::new(manager));
    app.start();
    wait(&mut app, "the app doesn't start", |a| !a.is_initializing);
    assert!(app.remotes.iter().any(|r| r.name == "cloud"), "the app uses the vault of mrc");
    assert_eq!(app.media_cache_config.locations.len(), 1);
    assert!(!app.service_running);

    pc.ok(&["start"]);
    wait(&mut app, "the app doesn't notice the service", |a| a.service_running);
    pc.wait_for("no check for duplicates", || pc.ok(&["status"]).contains("1 group found"));
    // The service does the check, and the app has its result without one of its own.
    app.select_tab(AppTab::Duplicates);
    wait(&mut app, "the app doesn't show what the service has found", |a| a.duplicates.view().groups.len() == 1);
    assert!(app.duplicates.view().checked_by.is_some());

    // Both change something at the same time.
    app.set_theme_mode(ThemeMode::Light);
    pc.ok(&["cache", "config", "--image-quality", "77"]);
    app.set_parallel_files(7, 8);
    wait(&mut app, "the app doesn't notice the settings", |a| a.media_cache_config.image_quality_percent == 77);
    assert_eq!((app.theme_mode, app.parallel_uploads(), app.parallel_downloads()), (ThemeMode::Light, 7, 8));
    let saved = paths.load_settings();
    assert_eq!((saved.theme_mode, saved.parallel_uploads), (ThemeMode::Light, 7));
    assert_eq!(saved.media_cache_config.image_quality_percent, 77);
    let mut config = app.media_cache_config.clone();
    config.parallel_jobs = 5;
    app.update_media_cache_config(config);
    pc.wait_for("the service ignores the app", || pc.ok(&["cache", "config"]).contains("--jobs              5"));

    // Left out in the app, and gone from the list of the service.
    app.set_duplicate_config(DuplicateConfig { excluded: vec![], min_images: 4, ..app.duplicate_config.clone() });
    app.leave_out_of_duplicates("cloud", "Photos/B", true);
    pc.wait_for("the service still compares it", || pc.ok(&["status"]).contains("0 groups found"));

    // A remote added in the terminal.
    let conf = tmp.path().join("more.conf");
    std::fs::write(&conf, cloud.conf("second")).unwrap();
    pc.ok(&["import", conf.to_str().unwrap()]);
    wait(&mut app, "the app doesn't notice the remote", |a| a.remotes.iter().any(|r| r.name == "second"));

    // Suspended on one side, and resumed on the other.
    app.suspend_jobs(true);
    pc.wait_for("the service doesn't wait", || pc.ok(&["status"]).contains("Suspended"));
    put(&cloud, "Photos/A/late.png", 99);
    assert!(pc.fails(&["cache", "now"]).contains("mrc resume"));
    assert!(pc.fails(&["duplicates", "check"]).contains("mrc resume"));
    let late = || cloud.count("PUT", "Photos/A/.img/");
    let before = late();
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(late(), before);
    pc.ok(&["resume"]);
    wait(&mut app, "the app doesn't go on", |a| !a.jobs_suspended());
    pc.wait_for("the service doesn't go on", || !pc.ok(&["status"]).contains("Suspended"));
    pc.ok(&["cache", "now"]);
    assert!(late() > before);

    // The app opens where it was.
    app.open_remote("second", "Photos");
    let restarted = || {
        let backend: Arc<dyn RcloneBackend> = Arc::new(FfiRcloneBackend::load(None).unwrap());
        let thumbnails = ThumbnailCache::new(Arc::clone(&backend), &paths.cache_dir, None, 2, 20, 1 << 20);
        let compressor = Arc::new(RustMediaCompressor);
        let manager = FolderMediaCacheManager::new(Arc::clone(&backend), compressor, &paths.cache_dir, None);
        let mut app =
            DesktopAppState::new(backend, paths.clone(), Handle::current(), Arc::new(thumbnails), Arc::new(manager));
        app.start();
        wait(&mut app, "the app doesn't start again", |a| !a.is_initializing && !a.is_loading_files);
        app
    };
    let second = restarted();
    assert_eq!((second.current_remote.as_str(), second.current_path.as_str()), ("second", ""));
    assert!(second.entries.iter().any(|e| e.name == "Photos"), "{:?}", second.error_message);
    drop(second);
    wait(&mut app, "the folder doesn't open", |a| !a.is_loading_files);
    app.delete_remote("second");
    wait(&mut app, "the remote is still there", |a| a.remotes.iter().all(|r| r.name != "second"));
    let usual = restarted();
    assert!(usual.remotes.iter().any(|r| r.name == usual.current_remote && r.is_default_local));
    drop(usual);

    pc.ok(&["stop"]);
    wait(&mut app, "the app doesn't notice the end of the service", |a| !a.service_running);
    assert!(app.media_cache_config.background_crawl_enabled, "the setting of the user has changed");
    assert!(paths.load_settings().duplicates.background);
    assert_eq!(cloud.count("DELETE", "Photos/A/"), 0);
}
