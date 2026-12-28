#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use mobile_rclone_desktop::backend::{FfiRcloneBackend, RcloneBackend};
use mobile_rclone_desktop::media_cache::{FolderMediaCacheManager, RustMediaCompressor};
use mobile_rclone_desktop::state::DesktopAppState;
use mobile_rclone_desktop::thumbnail_cache::ThumbnailCache;
use mobile_rclone_desktop::ui::{DesktopApp, ScreenshotTourConfig};
use mobile_rclone_desktop::vault_seed::DesktopPaths;
use std::path::PathBuf;
use std::sync::Arc;

fn parse_cli_args() -> (Option<PathBuf>, Option<PathBuf>, Option<ScreenshotTourConfig>) {
    let mut args = std::env::args().skip(1);
    let mut data_dir: Option<PathBuf> = None;
    let mut local_root: Option<PathBuf> = None;
    let mut tour_dir: Option<PathBuf> = None;
    let mut tour_folder = String::new();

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
            _ => {}
        }
    }

    let tour = tour_dir.map(|output_dir| ScreenshotTourConfig {
        output_dir,
        target_folder: tour_folder,
    });
    (data_dir, local_root, tour)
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

fn main() -> eframe::Result<()> {
    let (data_dir, local_root, tour) = parse_cli_args();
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
        256,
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

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("mobile-rclone Desktop")
        .with_inner_size([1240.0, 820.0])
        .with_min_inner_size([760.0, 520.0]);
    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(Arc::new(icon));
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "mobile-rclone Desktop",
        options,
        Box::new(move |cc| Ok(Box::new(DesktopApp::new(cc, app_state, tour)))),
    )
}
