use mobile_rclone_desktop::helpers::{
    assign_masonry_columns, breadcrumbs, choose_open_strategy, is_inside_media_cache_path,
    is_valid_remote_name, join_path, parent_path, preview_rclone_conf, validate_endpoint_url,
};
use mobile_rclone_desktop::models::{
    DesktopSettings, FileEntry, GridViewConfig, MediaCacheConfig, OpenStrategy,
};
use mobile_rclone_desktop::vault_seed::DesktopPaths;
use tempfile::TempDir;

#[test]
fn helpers_validation_conf_preview_and_paths() {
    assert!(is_valid_remote_name("gdrive_1"));
    assert!(is_valid_remote_name("s3.minio-prod"));
    assert!(!is_valid_remote_name(""));
    assert!(!is_valid_remote_name("-leading-dash"));
    assert!(!is_valid_remote_name("has spaces"));

    assert!(validate_endpoint_url("").is_none());
    assert!(validate_endpoint_url("https://s3.us-west-004.backblazeb2.com").is_none());
    assert!(validate_endpoint_url("http://127.0.0.1:9000").is_none());
    assert!(validate_endpoint_url("ftp://bad.host").is_some());
    assert!(validate_endpoint_url("https://bad host/path").is_some());

    // BOM + zero-width space + crypt referencing upstream remote
    let conf = "\u{FEFF}[gdrive_1]\ntype = drive\nscope = drive\n\n[gdrive_crypt]\ntype = crypt\nremote = gdrive_1:rclone\npassword = obscured\n";
    let sections = preview_rclone_conf(conf);
    assert_eq!(sections.len(), 2);
    assert_eq!(sections[0].name, "gdrive_1");
    assert_eq!(sections[0].r#type, "drive");
    assert_eq!(sections[1].name, "gdrive_crypt");
    assert_eq!(sections[1].r#type, "crypt");
    assert_eq!(sections[1].endpoint, "gdrive_1:rclone");

    assert_eq!(join_path("", "photos"), "photos");
    assert_eq!(join_path("photos/", "/2026"), "photos/2026");
    assert_eq!(parent_path("photos/2026/trip"), "photos/2026");
    assert_eq!(parent_path("photos"), "");
    assert_eq!(
        breadcrumbs("local", "photos/2026/trip"),
        vec![
            ("local".to_string(), "".to_string()),
            ("photos".to_string(), "photos".to_string()),
            ("2026".to_string(), "photos/2026".to_string()),
            ("trip".to_string(), "photos/2026/trip".to_string()),
        ]
    );

    assert!(is_inside_media_cache_path(".img"));
    assert!(is_inside_media_cache_path("album/.img"));
    assert!(is_inside_media_cache_path("album/.img/sub"));
    assert!(!is_inside_media_cache_path("album/images"));
}

#[test]
fn open_strategy_and_masonry_column_balancing() {
    let mk = |name: &str, mime: &str| FileEntry {
        name: name.to_string(),
        path: name.to_string(),
        size: 100,
        mime_type: mime.to_string(),
        mod_time_millis: 0,
        is_dir: false,
    };

    assert_eq!(
        choose_open_strategy(&mk("notes.md", "text/markdown")),
        OpenStrategy::InAppTextEditor
    );
    assert_eq!(
        choose_open_strategy(&mk("movie.mp4", "video/mp4")),
        OpenStrategy::HttpStream
    );
    assert_eq!(
        choose_open_strategy(&mk("song.flac", "audio/flac")),
        OpenStrategy::HttpStream
    );
    assert_eq!(
        choose_open_strategy(&mk("photo.jpg", "image/jpeg")),
        OpenStrategy::DownloadCache
    );

    // Tall portrait (200), wide panorama (40), square (100), portrait (166), landscape (67), square (100)
    let heights = vec![200.0, 40.0, 100.0, 166.0, 67.0, 100.0];
    let cols = assign_masonry_columns(&heights, 3, 8.0);
    assert_eq!(cols.len(), 3);
    // Every item assigned exactly once
    let mut flat: Vec<usize> = cols.iter().flatten().copied().collect();
    flat.sort();
    assert_eq!(flat, vec![0, 1, 2, 3, 4, 5]);
    // Shortest-column balancing keeps max column height diff small
    let col_totals: Vec<f32> = cols
        .iter()
        .map(|c| c.iter().map(|&idx| heights[idx]).sum())
        .collect();
    let max_h = col_totals.iter().copied().fold(0.0_f32, f32::max);
    let min_h = col_totals.iter().copied().fold(f32::MAX, f32::min);
    assert!(
        (max_h - min_h) <= 120.0,
        "masonry columns should stay balanced: {:?}",
        col_totals
    );
}

#[test]
fn desktop_settings_clamping_and_always_use_app_persistence() {
    let tmp = TempDir::new().unwrap();
    let local = TempDir::new().unwrap();
    let paths = DesktopPaths::resolve(Some(tmp.path()), Some(local.path()));

    let mut settings = DesktopSettings::default();
    settings.grid_config = GridViewConfig {
        columns: 99,
        spacing_px: 200,
        show_labels: false,
    }
    .normalized();
    assert_eq!(settings.grid_config.columns, GridViewConfig::MAX_COLUMNS);
    assert_eq!(settings.grid_config.spacing_px, GridViewConfig::MAX_SPACING_PX);

    settings.media_cache_config = MediaCacheConfig {
        enabled: true,
        image_quality_percent: 3,
        video_quality_percent: 120,
        ..Default::default()
    }
    .normalized();
    assert_eq!(
        settings.media_cache_config.image_quality_percent,
        MediaCacheConfig::MIN_QUALITY_PERCENT
    );
    assert_eq!(
        settings.media_cache_config.video_quality_percent,
        MediaCacheConfig::MAX_QUALITY_PERCENT
    );

    settings
        .default_apps_by_ext
        .insert("mp4".to_string(), "/usr/bin/mpv".to_string());
    settings
        .default_apps_by_ext
        .insert("jpg".to_string(), "/usr/bin/eog".to_string());

    paths.save_changes(&Default::default(), &settings).expect("save settings");
    let loaded = paths.load_settings();
    assert_eq!(loaded.grid_config.columns, GridViewConfig::MAX_COLUMNS);
    assert!(!loaded.grid_config.show_labels);
    assert_eq!(
        loaded.default_apps_by_ext.get("mp4").map(String::as_str),
        Some("/usr/bin/mpv")
    );
    assert_eq!(
        loaded.default_apps_by_ext.get("jpg").map(String::as_str),
        Some("/usr/bin/eog")
    );

    // Seed permission check on Unix
    paths.save_seed("{\"seed\":\"secret\"}").expect("save seed");
    assert_eq!(paths.load_seed().unwrap(), "{\"seed\":\"secret\"}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(paths.seed_path())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "PQ seed file must be owner-read/write only (0600)");
    }

    // A vault whose key is lost must not be replaced by a new one.
    std::fs::write(paths.vault_path(), "vault").unwrap();
    std::fs::write(paths.seed_path(), "").unwrap();
    assert!(paths.load_seed().is_err());
    std::fs::remove_file(paths.seed_path()).unwrap();
    assert!(paths.load_seed().is_err());
    std::fs::remove_file(paths.vault_path()).unwrap();
    assert_eq!(paths.load_seed().unwrap(), "");
}

#[test]
fn grid_view_orders_pictures_at_top_and_media_cache_diff_images_first() {
    use mobile_rclone_desktop::backend::FfiRcloneBackend;
    use mobile_rclone_desktop::media_cache::FolderMediaCacheManager;
    use mobile_rclone_desktop::models::{ExplorerViewMode, MediaCacheManifest};
    use mobile_rclone_desktop::state::DesktopAppState;
    use mobile_rclone_desktop::thumbnail_cache::ThumbnailCache;
    use std::sync::Arc;

    let tmp = TempDir::new().unwrap();
    let local = TempDir::new().unwrap();
    let paths = DesktopPaths::resolve(Some(tmp.path()), Some(local.path()));
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let backend: Arc<dyn mobile_rclone_desktop::backend::RcloneBackend> =
        Arc::new(FfiRcloneBackend::load(None).expect("load FFI bridge"));
    let thumb_cache = Arc::new(ThumbnailCache::new(
        Arc::clone(&backend),
        &paths.cache_dir,
        Some(local.path().to_path_buf()),
        2,
        16,
        1024 * 1024,
    ));
    let compressor = Arc::new(mobile_rclone_desktop::media_cache::RustMediaCompressor);
    let cache_mgr = Arc::new(FolderMediaCacheManager::new(
        Arc::clone(&backend),
        compressor,
        &paths.cache_dir,
        Some(local.path().to_path_buf()),
    ));
    let mut app = DesktopAppState::new(backend, paths, rt.handle().clone(), thumb_cache, cache_mgr);

    app.entries = vec![
        FileEntry {
            name: "AlbumFolder".into(),
            path: "AlbumFolder".into(),
            size: 0,
            mime_type: "inode/directory".into(),
            mod_time_millis: 100,
            is_dir: true,
        },
        FileEntry {
            name: "notes.md".into(),
            path: "notes.md".into(),
            size: 120,
            mime_type: "text/markdown".into(),
            mod_time_millis: 200,
            is_dir: false,
        },
        FileEntry {
            name: "clip.mp4".into(),
            path: "clip.mp4".into(),
            size: 5000,
            mime_type: "video/mp4".into(),
            mod_time_millis: 300,
            is_dir: false,
        },
        FileEntry {
            name: "z_photo.png".into(),
            path: "z_photo.png".into(),
            size: 2048,
            mime_type: "image/png".into(),
            mod_time_millis: 400,
            is_dir: false,
        },
        FileEntry {
            name: "a_photo.jpg".into(),
            path: "a_photo.jpg".into(),
            size: 1024,
            mime_type: "image/jpeg".into(),
            mod_time_millis: 500,
            is_dir: false,
        },
    ];

    // List View keeps folders first, then files sorted alphabetically.
    app.view_mode = ExplorerViewMode::List;
    let list_names: Vec<String> = app.visible_entries().iter().map(|e| e.name.clone()).collect();
    assert_eq!(
        list_names,
        vec!["AlbumFolder", "a_photo.jpg", "clip.mp4", "notes.md", "z_photo.png"]
    );

    // Grid View renders pictures first at the top, followed by videos, folders, then other files.
    app.enter_grid_view(GridViewConfig::default(), false);
    let grid_names: Vec<String> = app.visible_entries().iter().map(|e| e.name.clone()).collect();
    assert_eq!(
        grid_names,
        vec!["a_photo.jpg", "z_photo.png", "clip.mp4", "AlbumFolder", "notes.md"]
    );

    // .img background cache diff also schedules images from top to bottom before videos.
    let diff = FolderMediaCacheManager::compute_folder_diff(
        &app.entries,
        &MediaCacheManifest::default(),
        &[],
        &MediaCacheConfig {
            enabled: true,
            ..Default::default()
        },
        None,
    );
    let diff_names: Vec<String> = diff.to_process.into_iter().map(|e| e.name).collect();
    assert_eq!(diff_names, vec!["a_photo.jpg", "z_photo.png", "clip.mp4"]);
}

#[test]
fn builtin_image_viewer_default_and_toggle() {
    use mobile_rclone_desktop::backend::FfiRcloneBackend;
    use mobile_rclone_desktop::media_cache::FolderMediaCacheManager;
    use mobile_rclone_desktop::state::DesktopAppState;
    use mobile_rclone_desktop::thumbnail_cache::ThumbnailCache;
    use std::sync::Arc;

    let tmp = TempDir::new().unwrap();
    let local = TempDir::new().unwrap();
    let paths = DesktopPaths::resolve(Some(tmp.path()), Some(local.path()));
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let backend: Arc<dyn mobile_rclone_desktop::backend::RcloneBackend> =
        Arc::new(FfiRcloneBackend::load(None).expect("load FFI bridge"));
    let thumb_cache = Arc::new(ThumbnailCache::new(
        Arc::clone(&backend),
        &paths.cache_dir,
        Some(local.path().to_path_buf()),
        2,
        16,
        1024 * 1024,
    ));
    let compressor = Arc::new(mobile_rclone_desktop::media_cache::RustMediaCompressor);
    let cache_mgr = Arc::new(FolderMediaCacheManager::new(
        Arc::clone(&backend),
        compressor,
        &paths.cache_dir,
        Some(local.path().to_path_buf()),
    ));
    let mut app = DesktopAppState::new(backend, paths, rt.handle().clone(), thumb_cache, cache_mgr);

    assert!(app.use_builtin_image_viewer);
    app.entries = vec![
        FileEntry {
            name: "two.png".into(),
            path: "two.png".into(),
            size: 100,
            mime_type: "image/png".into(),
            mod_time_millis: 1,
            is_dir: false,
        },
        FileEntry {
            name: "one.jpg".into(),
            path: "one.jpg".into(),
            size: 100,
            mime_type: "image/jpeg".into(),
            mod_time_millis: 1,
            is_dir: false,
        },
        FileEntry {
            name: "readme.md".into(),
            path: "readme.md".into(),
            size: 50,
            mime_type: "text/markdown".into(),
            mod_time_millis: 1,
            is_dir: false,
        },
    ];

    let two = app.entries[0].clone();
    app.open_file(two.clone(), None, false, false);
    let viewer = app.image_viewer.as_ref().expect("image viewer opened by default");
    let names: Vec<String> = viewer.entries.iter().map(|e| e.name.clone()).collect();
    assert_eq!(names, vec!["one.jpg", "two.png"]);
    assert_eq!(viewer.current_index, 1);

    app.set_image_viewer_index(0);
    assert_eq!(
        app.image_viewer.as_ref().and_then(|v| v.current_entry()).map(|e| e.name.as_str()),
        Some("one.jpg")
    );
    app.close_image_viewer();
    assert!(app.image_viewer.is_none());

    app.set_use_builtin_image_viewer(false);
    assert!(!app.use_builtin_image_viewer);
    assert!(!app.paths.load_settings().use_builtin_image_viewer);
    app.open_file(two, None, false, false);
    assert!(app.image_viewer.is_none());
}

#[test]
fn theme_mode_progress_detail_prefer_cached_and_grid_auto_exit() {
    use mobile_rclone_desktop::backend::FfiRcloneBackend;
    use mobile_rclone_desktop::media_cache::FolderMediaCacheManager;
    use mobile_rclone_desktop::models::{ExplorerViewMode, ProgressDetailTarget, ThemeMode};
    use mobile_rclone_desktop::state::DesktopAppState;
    use mobile_rclone_desktop::thumbnail_cache::ThumbnailCache;
    use std::sync::Arc;

    let tmp = TempDir::new().unwrap();
    let local = TempDir::new().unwrap();
    std::fs::create_dir_all(local.path().join("SubFolder")).unwrap();
    let paths = DesktopPaths::resolve(Some(tmp.path()), Some(local.path()));
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let backend: Arc<dyn mobile_rclone_desktop::backend::RcloneBackend> =
        Arc::new(FfiRcloneBackend::load(None).expect("load FFI bridge"));
    let thumb_cache = Arc::new(ThumbnailCache::new(
        Arc::clone(&backend),
        &paths.cache_dir,
        Some(local.path().to_path_buf()),
        2,
        16,
        1024 * 1024,
    ));
    let compressor = Arc::new(mobile_rclone_desktop::media_cache::RustMediaCompressor);
    let cache_mgr = Arc::new(FolderMediaCacheManager::new(
        Arc::clone(&backend),
        compressor,
        &paths.cache_dir,
        Some(local.path().to_path_buf()),
    ));
    let mut app = DesktopAppState::new(backend, paths.clone(), rt.handle().clone(), thumb_cache, cache_mgr);

    assert_eq!(app.theme_mode, ThemeMode::Dark);
    app.toggle_theme_mode();
    assert_eq!(app.theme_mode, ThemeMode::Light);
    assert_eq!(paths.load_settings().theme_mode, ThemeMode::Light);
    app.set_theme_mode(ThemeMode::Dark);
    assert_eq!(paths.load_settings().theme_mode, ThemeMode::Dark);

    app.open_progress_detail(ProgressDetailTarget::MediaCache);
    assert_eq!(app.progress_detail_target, Some(ProgressDetailTarget::MediaCache));
    app.close_progress_detail();
    assert_eq!(app.progress_detail_target, None);

    // Grid View exits automatically to List View upon directory navigation
    app.enter_grid_view(GridViewConfig { columns: 5, spacing_px: 8, show_labels: true }, true);
    assert_eq!(app.view_mode, ExplorerViewMode::Grid);
    assert!(app.is_grid_full_screen);
    app.navigate_to("SubFolder");
    assert_eq!(app.view_mode, ExplorerViewMode::List);
    assert!(!app.is_grid_full_screen);
    assert_eq!(app.grid_config.columns, 5);

    // Viewer prefer_cached toggle
    app.entries = vec![FileEntry {
        name: "photo.jpg".into(),
        path: "photo.jpg".into(),
        size: 100,
        mime_type: "image/jpeg".into(),
        mod_time_millis: 1,
        is_dir: false,
    }];
    app.open_image_viewer(app.entries[0].clone(), false);
    assert!(!app.image_viewer.as_ref().unwrap().prefer_cached);
    app.switch_viewer_copies(true);
    assert!(app.image_viewer.as_ref().unwrap().prefer_cached);

    // Remembered for the next picture, also after a restart, and only for pictures.
    app.close_image_viewer();
    app.open_image_viewer(app.entries[0].clone(), false);
    assert!(app.image_viewer.as_ref().unwrap().prefer_cached);
    let saved = app.paths.load_settings().media_cache_config;
    assert!(saved.prefers_copy(false) && !saved.prefers_copy(true));

    // One original from the file menu leaves the choice alone.
    app.open_image_viewer(app.entries[0].clone(), true);
    assert!(!app.image_viewer.as_ref().unwrap().prefer_cached);
    app.close_image_viewer();
    app.open_image_viewer(app.entries[0].clone(), false);
    assert!(app.image_viewer.as_ref().unwrap().prefer_cached);
    app.switch_viewer_copies(false);
    assert!(!app.paths.load_settings().media_cache_config.prefers_copy(false));
}

#[test]
fn settings_of_older_versions_open_videos_like_pictures() {
    use mobile_rclone_desktop::models::MediaCacheConfig;
    let mut old = serde_json::to_value(MediaCacheConfig {
        prefer_cached_when_opening: true,
        ..Default::default()
    })
    .unwrap();
    old.as_object_mut().unwrap().remove("prefer_cached_videos");
    let config = serde_json::from_value::<MediaCacheConfig>(old).unwrap().normalized();
    assert!(config.prefers_copy(true) && config.prefers_copy(false));
    // From then on, the two are separate.
    let config = MediaCacheConfig { prefer_cached_when_opening: false, ..config }.normalized();
    assert!(config.prefers_copy(true) && !config.prefers_copy(false));
}

#[test]
fn bulk_folder_download_downloads_recursively_and_skips_img() {
    use mobile_rclone_desktop::backend::FfiRcloneBackend;
    use mobile_rclone_desktop::media_cache::FolderMediaCacheManager;
    use mobile_rclone_desktop::models::TransferBatchStatus;
    use mobile_rclone_desktop::state::DesktopAppState;
    use mobile_rclone_desktop::thumbnail_cache::ThumbnailCache;
    use std::sync::Arc;

    let tmp = TempDir::new().unwrap();
    let local_root = TempDir::new().unwrap();
    let dest_root = TempDir::new().unwrap();
    let album = local_root.path().join("Album");
    std::fs::create_dir_all(album.join("Day1")).unwrap();
    std::fs::create_dir_all(album.join(".img")).unwrap();
    std::fs::write(album.join("Day1/pic.jpg"), b"jpeg-payload").unwrap();
    std::fs::write(album.join(".img/pic.jpg.webp"), b"cached-skip").unwrap();
    std::fs::write(local_root.path().join("notes.txt"), b"top-note").unwrap();

    let paths = DesktopPaths::resolve(Some(tmp.path()), Some(local_root.path()));
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let backend: Arc<dyn mobile_rclone_desktop::backend::RcloneBackend> =
        Arc::new(FfiRcloneBackend::load(None).expect("load FFI bridge"));
    rt.block_on(backend.init(
        &paths.vault_path().to_string_lossy(),
        "",
        &local_root.path().to_string_lossy(),
    ))
    .unwrap();
    let thumb_cache = Arc::new(ThumbnailCache::new(
        Arc::clone(&backend),
        &paths.cache_dir,
        Some(local_root.path().to_path_buf()),
        2,
        16,
        1024 * 1024,
    ));
    let compressor = Arc::new(mobile_rclone_desktop::media_cache::RustMediaCompressor);
    let cache_mgr = Arc::new(FolderMediaCacheManager::new(
        Arc::clone(&backend),
        compressor,
        &paths.cache_dir,
        Some(local_root.path().to_path_buf()),
    ));
    let mut app = DesktopAppState::new(backend, paths, rt.handle().clone(), thumb_cache, cache_mgr);
    app.current_remote = "local".to_string();

    let entries = vec![
        FileEntry {
            name: "Album".into(),
            path: "Album".into(),
            size: 0,
            mime_type: "inode/directory".into(),
            mod_time_millis: 1,
            is_dir: true,
        },
        FileEntry {
            name: "notes.txt".into(),
            path: "notes.txt".into(),
            size: 8,
            mime_type: "text/plain".into(),
            mod_time_millis: 1,
            is_dir: false,
        },
    ];
    app.download_remote_entries_to_dir(entries, dest_root.path().to_path_buf());

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while std::time::Instant::now() < deadline {
        app.poll_messages();
        if app
            .batches
            .first()
            .is_some_and(|b| b.status == TransferBatchStatus::Completed)
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }

    let done = app.batches.first().expect("batch present");
    assert_eq!(done.status, TransferBatchStatus::Completed);
    assert_eq!(done.completed_files, 2);
    assert_eq!(
        std::fs::read(dest_root.path().join("Album/Day1/pic.jpg")).unwrap(),
        b"jpeg-payload"
    );
    assert_eq!(
        std::fs::read(dest_root.path().join("notes.txt")).unwrap(),
        b"top-note"
    );
    assert!(!dest_root.path().join("Album/.img/pic.jpg.webp").exists());
}

#[test]
fn viewer_cache_eviction_and_remotes_quick_connect() {
    use mobile_rclone_desktop::backend::FfiRcloneBackend;
    use mobile_rclone_desktop::media_cache::FolderMediaCacheManager;
    use mobile_rclone_desktop::state::DesktopAppState;
    use mobile_rclone_desktop::thumbnail_cache::{DecodedThumb, ThumbnailCache};
    use mobile_rclone_desktop::ui::remotes::RemotesDialogState;
    use std::sync::Arc;

    let tmp = TempDir::new().unwrap();
    let local_root = TempDir::new().unwrap();
    let paths = DesktopPaths::resolve(Some(tmp.path()), Some(local_root.path()));
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let backend: Arc<dyn mobile_rclone_desktop::backend::RcloneBackend> =
        Arc::new(FfiRcloneBackend::load(None).expect("load FFI bridge"));
    rt.block_on(backend.init(
        &paths.vault_path().to_string_lossy(),
        "",
        &local_root.path().to_string_lossy(),
    ))
    .unwrap();
    let thumb_cache = Arc::new(ThumbnailCache::new(
        Arc::clone(&backend),
        &paths.cache_dir,
        Some(local_root.path().to_path_buf()),
        2,
        16,
        1024 * 1024,
    ));
    let cache_mgr = Arc::new(FolderMediaCacheManager::new(
        Arc::clone(&backend),
        Arc::new(mobile_rclone_desktop::media_cache::RustMediaCompressor),
        &paths.cache_dir,
        Some(local_root.path().to_path_buf()),
    ));
    let mut app = DesktopAppState::new(backend, paths, rt.handle().clone(), thumb_cache, cache_mgr);

    let photos: Vec<FileEntry> = (0..12)
        .map(|i| FileEntry {
            name: format!("img_{:02}.jpg", i),
            path: format!("Photos/img_{:02}.jpg", i),
            size: 1024,
            mime_type: "image/jpeg".into(),
            mod_time_millis: 1000 + i as i64,
            is_dir: false,
        })
        .collect();
    app.current_remote = "local".to_string();
    app.current_path = "Photos".to_string();
    app.entries = photos.clone();
    app.open_image_viewer(photos[0].clone(), false);
    // Simulate 10 cached full-res decoded entries
    for entry in &photos[..10] {
        app.viewer_images.insert(
            app.viewer_image_key("local", entry, None),
            Some(Arc::new(DecodedThumb {
                width: 4,
                height: 4,
                rgba: vec![255; 64],
            })),
        );
    }
    app.set_image_viewer_index(8);
    assert!(
        app.viewer_images.len() <= 5,
        "viewer_images should evict entries far from index 8, got {}",
        app.viewer_images.len()
    );

    app.close_image_viewer();
    assert!(app.viewer_images.is_empty());
    assert!(app.clear_viewer_textures);

    let mut remotes_dialogs = RemotesDialogState::default();
    remotes_dialogs.open_add_remote_with("webdav", "nextcloud", &mut app);
    assert!(remotes_dialogs.show_add_edit);
    assert_eq!(remotes_dialogs.form_type, "webdav");
    assert_eq!(
        remotes_dialogs.form_params.get("vendor").map(String::as_str),
        Some("nextcloud")
    );
}


#[test]
fn update_uploads_only_new_and_changed_files() {
    use mobile_rclone_desktop::backend::{FfiRcloneBackend, RcloneBackend};
    use mobile_rclone_desktop::media_cache::{FolderMediaCacheManager, RustMediaCompressor};
    use mobile_rclone_desktop::models::TransferBatchStatus;
    use mobile_rclone_desktop::state::DesktopAppState;
    use mobile_rclone_desktop::thumbnail_cache::ThumbnailCache;
    use std::sync::Arc;
    use std::time::{Duration, SystemTime};

    let tmp = TempDir::new().unwrap();
    let paths = DesktopPaths::resolve(Some(&tmp.path().join("data")), Some(&tmp.path().join("root")));
    std::fs::create_dir_all(&paths.default_local_root).unwrap();
    let source = tmp.path().join("Notes");
    let day = Duration::from_secs(24 * 3600);
    let write = |name: &str, text: &str, age: Duration| {
        let path = source.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(SystemTime::now() - age).unwrap();
    };

    let rt = tokio::runtime::Runtime::new().unwrap();
    let backend: Arc<dyn RcloneBackend> = Arc::new(FfiRcloneBackend::load(None).expect("load FFI bridge"));
    rt.block_on(backend.init(
        &paths.vault_path().to_string_lossy(),
        "",
        &paths.default_local_root.to_string_lossy(),
    ))
    .unwrap();
    rt.block_on(backend.save_remote("cloud", "memory", &Default::default(), &[])).unwrap();
    let cache_dir = paths.cache_dir.clone();
    let mut app = DesktopAppState::new(
        Arc::clone(&backend),
        paths,
        rt.handle().clone(),
        Arc::new(ThumbnailCache::new(Arc::clone(&backend), &cache_dir, None, 2, 1 << 24, 1024)),
        Arc::new(FolderMediaCacheManager::new(
            Arc::clone(&backend),
            Arc::new(RustMediaCompressor),
            &cache_dir,
            None,
        )),
    );
    app.current_remote = "cloud".to_string();
    app.current_path = "bucket".to_string();

    // Returns (completed, unchanged) of the newest batch.
    let update = |app: &mut DesktopAppState| {
        app.update_from_host_paths(vec![source.clone()]);
        for _ in 0..1000 {
            app.poll_messages();
            if app.batches[0].status == TransferBatchStatus::Completed {
                let b = &app.batches[0];
                assert_eq!(b.completed_bytes, b.total_bytes);
                return (b.completed_files, b.unchanged_files, b.status_detail.clone());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("update did not finish: {:?}", app.batches[0]);
    };
    let read = |path: &str| {
        rt.block_on(backend.read_text("cloud", &format!("bucket/Notes/{path}"), 1000)).unwrap()
    };

    write("same.txt", "same", day * 5);
    write("changed.txt", "old!", day * 5);
    write("sub/touched.txt", "touched", day * 5);
    assert_eq!(update(&mut app), (3, 0, "3 files uploaded".to_string()));
    rt.block_on(backend.write_text("cloud", "bucket/Notes/only-remote.txt", "keep me")).unwrap();
    assert_eq!(update(&mut app), (3, 3, "everything is already up to date".to_string()));

    write("changed.txt", "new!", day); // same size, so only the date and content tell
    write("sub/touched.txt", "touched", day); // same content with a new date
    write("sub/new.txt", "new file", day);
    assert_eq!(update(&mut app), (4, 2, "2 files uploaded, 2 already up to date".to_string()));
    assert_eq!(read("changed.txt"), "new!");
    assert_eq!(read("sub/new.txt"), "new file");
    assert_eq!(read("only-remote.txt"), "keep me", "an update must never delete");
}

#[test]
fn built_in_video_player_uses_the_cached_copy_and_ends_its_stream() {
    use mobile_rclone_desktop::backend::{FfiRcloneBackend, RcloneBackend};
    use mobile_rclone_desktop::media_cache::FolderMediaCacheManager;
    use mobile_rclone_desktop::models::CachedMediaEntry;
    use mobile_rclone_desktop::state::DesktopAppState;
    use mobile_rclone_desktop::thumbnail_cache::ThumbnailCache;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    let tmp = TempDir::new().unwrap();
    let local = TempDir::new().unwrap();
    std::fs::create_dir(local.path().join(".img")).unwrap();
    std::fs::write(local.path().join("trip.mp4"), vec![1u8; 5000]).unwrap();
    std::fs::write(local.path().join(".img/trip_small.mp4"), vec![2u8; 700]).unwrap();
    let paths = DesktopPaths::resolve(Some(tmp.path()), Some(local.path()));
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    let backend: Arc<dyn RcloneBackend> =
        Arc::new(FfiRcloneBackend::load(None).expect("load FFI bridge"));
    let root = Some(local.path().to_path_buf());
    let thumbs = Arc::new(ThumbnailCache::new(
        Arc::clone(&backend),
        &paths.cache_dir,
        root.clone(),
        2,
        16,
        1024 * 1024,
    ));
    let cache = Arc::new(FolderMediaCacheManager::new(
        Arc::clone(&backend),
        Arc::new(mobile_rclone_desktop::media_cache::RustMediaCompressor),
        &paths.cache_dir,
        root,
    ));
    let mut app =
        DesktopAppState::new(Arc::clone(&backend), paths, rt.handle().clone(), thumbs, cache);
    let wait = |app: &mut DesktopAppState, what: &str, done: &dyn Fn(&DesktopAppState) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            app.poll_messages();
            if done(app) {
                return;
            }
            assert!(Instant::now() < deadline, "never happened: {what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    app.start();
    wait(&mut app, "the folder is listed", &|a| {
        !a.is_initializing && a.entries.iter().any(|e| e.name == "trip.mp4")
    });
    let trip = app.entries.iter().find(|e| e.name == "trip.mp4").unwrap().clone();

    // Without a copy the original plays, whatever the settings prefer.
    app.media_cache_config.prefer_cached_videos = Some(true);
    app.open_video_player(trip.clone(), false);
    let video = app.video.as_ref().unwrap();
    assert!(video.copy.is_none() && video.source().name == "trip.mp4");
    wait(&mut app, "the stream is ready", &|a| a.active_stream.is_some());
    let first = app.active_stream.clone().unwrap();
    assert_eq!(first.size, 5000);
    wait(&mut app, "the loaded parts are known", &|a| {
        a.video.as_ref().is_some_and(|v| v.loaded == [[0, 5000]] && v.size == 5000)
    });
    app.close_video_player();
    assert!(app.video.is_none() && app.active_stream.is_none());
    wait(&mut app, "the stream has ended", &|_| {
        !rt.block_on(backend.stream_status(&first.token)).unwrap().known
    });

    // With a copy it is used, and can be exchanged for the original.
    app.current_folder_cache_manifest.entries.insert(
        "trip.mp4".into(),
        CachedMediaEntry {
            cached_file_name: "trip_small.mp4".into(),
            cached_mime_type: "video/mp4".into(),
            cached_size: 700,
            ..Default::default()
        },
    );
    app.open_video_player(trip.clone(), false);
    wait(&mut app, "the copy is streamed", &|a| a.active_stream.is_some());
    let copy = app.active_stream.clone().unwrap();
    assert_eq!(copy.size, 700);
    app.switch_video_copy(false);
    wait(&mut app, "the original is streamed", &|a| {
        a.active_stream.as_ref().is_some_and(|s| s.size == 5000)
    });
    wait(&mut app, "the other stream has ended", &|_| {
        !rt.block_on(backend.stream_status(&copy.token)).unwrap().known
    });

    // The next video opens as the last one was left, also after a restart.
    app.close_video_player();
    app.open_video_player(trip.clone(), false);
    assert!(!app.video.as_ref().unwrap().show_copy);
    assert!(!app.paths.load_settings().media_cache_config.prefers_copy(true));
    app.switch_video_copy(true);
    app.close_video_player();
    app.open_video_player(trip.clone(), false);
    assert!(app.video.as_ref().unwrap().show_copy);
    let saved = app.paths.load_settings().media_cache_config;
    assert!(saved.prefers_copy(true) && !saved.prefers_copy(false));
    app.close_video_player();

    // A copy that is finished while the video is open can be chosen then.
    let manifest = std::mem::take(&mut app.current_folder_cache_manifest);
    app.open_video_player(trip.clone(), false);
    assert!(app.video.as_ref().unwrap().copy.is_none());
    app.switch_video_copy(true);
    assert!(!app.video.as_ref().unwrap().show_copy, "there is nothing to switch to");
    let update = |path: &str| mobile_rclone_desktop::state::AppMessage::FolderCacheManifestUpdated {
        remote: app.current_remote.clone(),
        path: path.into(),
        manifest: manifest.clone(),
    };
    let (elsewhere, here) = (update("Other"), update(""));
    app.tx.send(elsewhere).unwrap();
    app.poll_messages();
    assert!(app.video.as_ref().unwrap().copy.is_none());
    app.tx.send(here).unwrap();
    app.poll_messages();
    let video = app.video.as_ref().unwrap();
    assert!(video.copy.is_some() && !video.show_copy);
    app.switch_video_copy(true);
    assert_eq!(app.video.as_ref().unwrap().source().name, "trip_small.mp4");
    app.close_video_player();

    // Closed before the stream is ready: nothing may stay behind.
    app.open_video_player(trip.clone(), true);
    assert!(!app.video.as_ref().unwrap().show_copy);
    app.close_video_player();
    let quiet = Instant::now();
    wait(&mut app, "some time has passed", &|a| {
        assert!(a.active_stream.is_none());
        quiet.elapsed() > Duration::from_millis(300)
    });

    // Turned off, or with an app that was chosen for this kind of file, videos open elsewhere.
    app.set_use_builtin_video_player(false);
    assert!(!app.paths.load_settings().use_builtin_video_player);
}
