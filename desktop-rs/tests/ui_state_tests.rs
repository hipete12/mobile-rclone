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

    paths.save_settings(&settings).expect("save settings");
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
    assert_eq!(paths.load_seed_or_empty(), "{\"seed\":\"secret\"}");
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
}

#[test]
fn grid_view_orders_pictures_at_top_and_media_cache_diff_images_first() {
    use mobile_rclone_desktop::backend::FfiRcloneBackend;
    use mobile_rclone_desktop::media_cache::FolderMediaCacheManager;
    use mobile_rclone_desktop::models::{ExplorerViewMode, MediaCacheManifest};
    use mobile_rclone_desktop::state::DesktopAppState;
    use mobile_rclone_desktop::thumbnail_cache::ThumbnailCache;
    use std::collections::HashSet;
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
    let list_names: Vec<String> = app.visible_entries().into_iter().map(|e| e.name).collect();
    assert_eq!(
        list_names,
        vec!["AlbumFolder", "a_photo.jpg", "clip.mp4", "notes.md", "z_photo.png"]
    );

    // Grid View renders pictures first at the top, followed by videos, folders, then other files.
    app.enter_grid_view(GridViewConfig::default(), false);
    let grid_names: Vec<String> = app.visible_entries().into_iter().map(|e| e.name).collect();
    assert_eq!(
        grid_names,
        vec!["a_photo.jpg", "z_photo.png", "clip.mp4", "AlbumFolder", "notes.md"]
    );

    // .img background cache diff also schedules images from top to bottom before videos.
    let diff = FolderMediaCacheManager::compute_folder_diff(
        &app.entries,
        &MediaCacheManifest::default(),
        &HashSet::new(),
        &MediaCacheConfig {
            enabled: true,
            ..Default::default()
        },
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
