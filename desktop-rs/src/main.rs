#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use mobile_rclone_desktop::backend::{FfiRcloneBackend, RcloneBackend};
use mobile_rclone_desktop::media_cache::{FolderMediaCacheManager, RustMediaCompressor};
use mobile_rclone_desktop::models::ThemeMode;
use mobile_rclone_desktop::state::DesktopAppState;
use mobile_rclone_desktop::thumbnail_cache::ThumbnailCache;
use mobile_rclone_desktop::ui::{DesktopApp, ScreenshotTourConfig};
use mobile_rclone_desktop::vault_seed::DesktopPaths;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

struct CliArgs {
    data_dir: Option<PathBuf>,
    local_root: Option<PathBuf>,
    tour: Option<ScreenshotTourConfig>,
    window_size: Option<[f32; 2]>,
}

/// Parses `WxH`, for example `1240x820`.
fn parse_size(value: &str) -> Option<[f32; 2]> {
    let (w, h) = value.split_once(['x', 'X'])?;
    let (w, h) = (w.trim().parse::<f32>().ok()?, h.trim().parse::<f32>().ok()?);
    (w >= 100.0 && h >= 100.0).then_some([w, h])
}

fn parse_cli_args() -> CliArgs {
    let mut args = std::env::args().skip(1);
    let mut data_dir: Option<PathBuf> = None;
    let mut local_root: Option<PathBuf> = None;
    let mut tour_dir: Option<PathBuf> = None;
    let mut tour_folder = String::new();
    let mut tour_theme: Option<ThemeMode> = None;
    let mut tour_states = false;
    let mut window_size: Option<[f32; 2]> = None;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--data-dir" => {
                if let Some(val) = args.next() {
                    data_dir = Some(PathBuf::from(val));
                }
            }
            "--local-root" => {
                if let Some(val) = args.next() {
                    local_root = Some(PathBuf::from(val));
                }
            }
            "--screenshot-tour" => {
                if let Some(val) = args.next() {
                    tour_dir = Some(PathBuf::from(val));
                }
            }
            "--tour-folder" => {
                if let Some(val) = args.next() {
                    tour_folder = val;
                }
            }
            "--tour-theme" => {
                tour_theme = match args.next().as_deref() {
                    Some("dark") => Some(ThemeMode::Dark),
                    Some("light") => Some(ThemeMode::Light),
                    _ => None,
                };
            }
            "--tour-states" => tour_states = true,
            "--window-size" => {
                window_size = args.next().as_deref().and_then(parse_size);
            }
            _ => {}
        }
    }

    let tour = tour_dir.map(|output_dir| ScreenshotTourConfig {
        output_dir,
        target_folder: tour_folder,
        theme: tour_theme,
        states: tour_states,
    });
    CliArgs {
        data_dir,
        local_root,
        tour,
        window_size,
    }
}

fn load_window_icon() -> Option<egui::IconData> {
    let bytes = include_bytes!("../assets/icon.png");
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width: w,
        height: h,
    })
}

const SAVE_LIMIT: Duration = Duration::from_secs(10);
const STOP_LIMIT: Duration = Duration::from_secs(2);

fn main() -> eframe::Result<()> {
    let CliArgs {
        data_dir,
        local_root,
        tour,
        window_size,
    } = parse_cli_args();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("Failed to start Tokio runtime");

    let paths = DesktopPaths::resolve(data_dir.as_deref(), local_root.as_deref());
    let ffi_backend = FfiRcloneBackend::load(None).expect(
        "Unable to load embedded rclone bridge shared library (librclonebridge.so / rclonebridge.dll). \
         Run ./scripts/build-desktop-go.sh first or set MOBILE_RCLONE_BRIDGE_LIB.",
    );
    let backend: Arc<dyn RcloneBackend> = Arc::new(ffi_backend);

    let thumbnail_cache = Arc::new(ThumbnailCache::new(
        Arc::clone(&backend),
        &paths.cache_dir,
        Some(paths.default_local_root.clone()),
        4,
        128 * 1024 * 1024,
        64 * 1024 * 1024,
    ));
    let media_cache_manager = Arc::new(FolderMediaCacheManager::new(
        Arc::clone(&backend),
        Arc::new(RustMediaCompressor),
        &paths.cache_dir,
        Some(paths.default_local_root.clone()),
    ));

    let app_state = DesktopAppState::new(
        backend,
        paths,
        rt.handle().clone(),
        thumbnail_cache,
        media_cache_manager,
    );

    let tag_keeper = Arc::clone(&app_state.tag_keeper);

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("mobile-rclone Desktop")
        .with_inner_size(window_size.unwrap_or([1240.0, 820.0]))
        .with_min_inner_size([760.0, 520.0]);
    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(Arc::new(icon));
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    let result = eframe::run_native(
        "mobile-rclone Desktop",
        options,
        Box::new(move |cc| Ok(Box::new(DesktopApp::new(cc, app_state, tour)))),
    );
    // Tags that were set just before closing. Without an end to waiting, a storage that doesn't
    // answer would keep the program running without a window.
    rt.block_on(async {
        let _ = tokio::time::timeout(SAVE_LIMIT, tag_keeper.save_all()).await;
    });
    rt.shutdown_timeout(STOP_LIMIT);
    result
}
