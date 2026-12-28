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
