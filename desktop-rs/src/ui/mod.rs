pub mod dialogs;
pub mod editor;
pub mod explorer;
pub mod image_viewer;
pub mod progress_detail;
pub mod remotes;
pub mod transfers;

use crate::models::{AppTab, ExplorerViewMode, GridViewConfig, ThemeMode};
use crate::state::DesktopAppState;
use crate::theme::ThemePalette;
use crate::ui::dialogs::ExplorerDialogState;
use crate::ui::editor::render_text_editor;
use crate::ui::explorer::render_explorer_screen;
use crate::ui::image_viewer::render_image_viewer;
use crate::ui::progress_detail::render_progress_detail_modal;
use crate::ui::remotes::{render_remotes_screen, RemotesDialogState};
use crate::ui::transfers::render_transfers_screen;
use egui::{Color32, ColorImage, RichText, TextureHandle, TextureOptions, Vec2};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct ScreenshotTourConfig {
    pub output_dir: PathBuf,
    pub target_folder: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TourPhase {
    WaitInit,
    StepList,
    StepGridOptions,
    StepMasonryGrid,
    StepFullscreenGrid,
    StepMediaCacheDialog,
    StepRemotes,
    StepAddRemote,
    StepCryptWizard,
    StepEditor,
    StepTransfers,
    StepImageViewer,
    StepLightMode,
    Done,
}

struct TourRunner {
    cfg: ScreenshotTourConfig,
    phase: TourPhase,
    frames_in_phase: u32,
    screenshot_requested: bool,
    pending_filename: Option<&'static str>,
}

impl TourRunner {
    fn new(cfg: ScreenshotTourConfig) -> Self {
        let _ = std::fs::create_dir_all(&cfg.output_dir);
        Self {
            cfg,
            phase: TourPhase::WaitInit,
            frames_in_phase: 0,
            screenshot_requested: false,
            pending_filename: None,
        }
    }
}

pub struct DesktopApp {
    pub state: DesktopAppState,
    pub explorer_dialogs: ExplorerDialogState,
    pub remotes_dialogs: RemotesDialogState,
    brand_icon: Option<TextureHandle>,
    textures: HashMap<String, (TextureHandle, f32)>,
    viewer_textures: HashMap<String, (TextureHandle, f32)>,
    applied_theme_mode: Option<ThemeMode>,
    last_fullscreen_sent: bool,
    last_transfer_poll: Instant,
    tour: Option<TourRunner>,
}

impl DesktopApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        mut state: DesktopAppState,
        tour_cfg: Option<ScreenshotTourConfig>,
    ) -> Self {
        let initial_theme = state.theme_mode;
        // Must run before the first frame: without the OS fallback fonts every CJK file name
        // (and any symbol missing from egui's Latin fonts) renders as an empty `□` box.
        crate::fonts::install_multilingual_fonts(&cc.egui_ctx);
        crate::theme::apply_theme(&cc.egui_ctx, initial_theme);
        let brand_icon = image::load_from_memory(include_bytes!("../../assets/icon.png"))
            .ok()
            .map(|img| {
                let rgba = img.to_rgba8();
                let color_img = ColorImage::from_rgba_unmultiplied(
                    [rgba.width() as usize, rgba.height() as usize],
                    rgba.as_raw(),
                );
                cc.egui_ctx.load_texture("brand_icon", color_img, TextureOptions::LINEAR)
            });
        let ctx_clone = cc.egui_ctx.clone();
        state.on_notify = Some(Arc::new(move || {
            ctx_clone.request_repaint();
        }));
        state.start();

        Self {
            state,
            explorer_dialogs: ExplorerDialogState::default(),
            remotes_dialogs: RemotesDialogState::default(),
            brand_icon,
            textures: HashMap::new(),
            viewer_textures: HashMap::new(),
            applied_theme_mode: Some(initial_theme),
            last_fullscreen_sent: false,
            last_transfer_poll: Instant::now(),
            tour: tour_cfg.map(TourRunner::new),
        }
    }

    fn sync_textures(&mut self, ctx: &egui::Context) {
        if self.state.clear_viewer_textures {
            self.state.clear_viewer_textures = false;
            self.viewer_textures.clear();
        }
        // Handle incremental uploads from async worker notifications (O(1) steady frames)
        if !self.state.pending_thumb_uploads.is_empty() {
            let pending: Vec<String> = self.state.pending_thumb_uploads.drain(..).collect();
            for key in pending {
                if self.textures.contains_key(&key) {
                    continue;
                }
                if let Some(Some(thumb)) = self.state.decoded_thumbs.get(&key) {
                    let color_img =
                        ColorImage::from_rgba_unmultiplied([thumb.width, thumb.height], &thumb.rgba);
                    let handle = ctx.load_texture(
                        format!("thumb_{}", key),
                        color_img,
                        TextureOptions::LINEAR,
                    );
                    self.textures.insert(key, (handle, thumb.aspect_ratio()));
                }
            }
            if self.textures.len() > 600 {
                let to_drop: Vec<String> = self
                    .textures
                    .keys()
                    .filter(|k| !self.state.decoded_thumbs.contains_key(*k))
                    .cloned()
                    .collect();
                for k in to_drop {
                    self.textures.remove(&k);
                }
            }
        } else if self.textures.len() < self.state.decoded_thumbs.values().filter(|v| v.is_some()).count() {
            // Fallback sync when tests or direct helpers populate decoded_thumbs without queue
            for (key, thumb_opt) in &self.state.decoded_thumbs {
                if self.textures.contains_key(key) {
                    continue;
                }
                if let Some(thumb) = thumb_opt {
                    let color_img =
                        ColorImage::from_rgba_unmultiplied([thumb.width, thumb.height], &thumb.rgba);
                    let handle = ctx.load_texture(
                        format!("thumb_{}", key),
                        color_img,
                        TextureOptions::LINEAR,
                    );
                    self.textures
                        .insert(key.clone(), (handle, thumb.aspect_ratio()));
                }
            }
        }

        if !self.state.pending_viewer_uploads.is_empty() {
            let pending: Vec<String> = self.state.pending_viewer_uploads.drain(..).collect();
            for key in pending {
                if self.viewer_textures.contains_key(&key) {
                    continue;
                }
                if let Some(Some(img)) = self.state.viewer_images.get(&key) {
                    let color_img =
                        ColorImage::from_rgba_unmultiplied([img.width, img.height], &img.rgba);
                    let handle = ctx.load_texture(
                        format!("viewer_{}", key),
                        color_img,
                        TextureOptions::LINEAR,
                    );
                    self.viewer_textures.insert(key, (handle, img.aspect_ratio()));
                }
            }
            // Evict GPU viewer textures whose backing image was already trimmed from state
            if self.viewer_textures.len() > 8 {
                let stale: Vec<String> = self
                    .viewer_textures
                    .keys()
                    .filter(|k| !self.state.viewer_images.contains_key(*k))
                    .cloned()
                    .collect();
                for k in stale {
                    self.viewer_textures.remove(&k);
                }
            }
        }
    }

    fn handle_keyboard_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.key_pressed(egui::Key::F11))
            && self.state.active_tab == AppTab::Explorer
            && self.state.view_mode == ExplorerViewMode::Grid
        {
            self.state.toggle_grid_full_screen();
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            if self.state.image_viewer.is_some() {
                self.state.close_image_viewer();
            } else if self.state.dragging_entries.is_some() {
                self.state.dragging_entries = None;
            } else if self.state.editor_doc.is_some() {
                self.state.close_editor();
            } else if self.state.is_grid_full_screen {
                self.state.set_grid_full_screen(false);
            } else if !self.state.selected_paths.is_empty() {
                self.state.clear_selection();
            } else if self.state.clipboard.is_some() {
                self.state.clear_clipboard();
            }
        }
    }

    fn advance_screenshot_tour(&mut self, ctx: &egui::Context) {
        // First check if a screenshot event arrived this frame.
        let mut captured_img: Option<Arc<ColorImage>> = None;
        ctx.input(|i| {
            for ev in &i.events {
                if let egui::Event::Screenshot { image, .. } = ev {
                    captured_img = Some(Arc::clone(image));
                }
            }
        });

        let Some(tour) = &mut self.tour else {
            return;
        };

        if let Some(img) = captured_img {
            if let Some(fname) = tour.pending_filename.take() {
                let out_path = tour.cfg.output_dir.join(fname);
                let raw: Vec<u8> = img.pixels.iter().flat_map(|p| p.to_array()).collect();
                if let Some(rgba) =
                    image::RgbaImage::from_raw(img.size[0] as u32, img.size[1] as u32, raw)
                {
                    let _ = rgba.save(&out_path);
                }
                tour.screenshot_requested = false;
                tour.frames_in_phase = 0;
                tour.phase = next_tour_phase(tour.phase);
                if tour.phase == TourPhase::Done {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    return;
                }
            }
        }

        tour.frames_in_phase += 1;
        ctx.request_repaint_after(Duration::from_millis(60));

        if tour.screenshot_requested {
            return;
        }

        match tour.phase {
            TourPhase::WaitInit => {
                if !self.state.is_initializing && !self.state.is_loading_files && tour.frames_in_phase >= 6 {
                    if !tour.cfg.target_folder.is_empty() && self.state.current_path != tour.cfg.target_folder {
                        self.state.navigate_to(&tour.cfg.target_folder);
                        tour.frames_in_phase = 0;
                        return;
                    }
                    tour.phase = TourPhase::StepList;
                    tour.frames_in_phase = 0;
                }
            }
            TourPhase::StepList => {
                if tour.frames_in_phase == 1 {
                    self.state.active_tab = AppTab::Explorer;
                    self.state.exit_grid_view();
                    self.explorer_dialogs.show_grid_config = false;
                    self.explorer_dialogs.show_media_cache = false;
                }
                if tour.frames_in_phase >= 8 {
                    tour.pending_filename = Some("01_explorer_list.png");
                    tour.screenshot_requested = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
                }
            }
            TourPhase::StepGridOptions => {
                if tour.frames_in_phase == 1 {
                    self.explorer_dialogs
                        .open_grid_config(&GridViewConfig { columns: 3, spacing_px: 10, show_labels: true }, false, true);
                }
                if tour.frames_in_phase >= 6 {
                    tour.pending_filename = Some("02_grid_options_dialog.png");
                    tour.screenshot_requested = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
                }
            }
            TourPhase::StepMasonryGrid => {
                if tour.frames_in_phase == 1 {
                    self.explorer_dialogs.show_grid_config = false;
                    self.state.enter_grid_view(
                        GridViewConfig {
                            columns: 3,
                            spacing_px: 10,
                            show_labels: true,
                        },
                        false,
                    );
                }
                // Wait until thumbnails finish decoding so the masonry grid shows real uncropped images!
                if tour.frames_in_phase >= 20 && self.state.in_flight_thumbs.is_empty() {
                    tour.pending_filename = Some("03_masonry_grid.png");
                    tour.screenshot_requested = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
                }
            }
            TourPhase::StepFullscreenGrid => {
                if tour.frames_in_phase == 1 {
                    self.state.set_grid_full_screen(true);
                }
                if tour.frames_in_phase >= 10 {
                    tour.pending_filename = Some("04_fullscreen_grid.png");
                    tour.screenshot_requested = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
                }
            }
            TourPhase::StepMediaCacheDialog => {
                if tour.frames_in_phase == 1 {
                    self.state.set_grid_full_screen(false);
                    self.explorer_dialogs
                        .open_media_cache(&self.state.media_cache_config);
                }
                if tour.frames_in_phase >= 8 {
                    tour.pending_filename = Some("05_media_cache_dialog.png");
                    tour.screenshot_requested = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
                }
            }
            TourPhase::StepRemotes => {
                if tour.frames_in_phase == 1 {
                    self.explorer_dialogs.show_media_cache = false;
                    self.state.select_tab(AppTab::Remotes);
                }
                if tour.frames_in_phase >= 8 {
                    tour.pending_filename = Some("06_remotes_vault.png");
                    tour.screenshot_requested = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
                }
            }
            TourPhase::StepAddRemote => {
                if tour.frames_in_phase == 1 {
                    self.remotes_dialogs.open_add_remote(&mut self.state);
                }
                if tour.frames_in_phase >= 14 && self.state.active_schema.is_some() {
                    tour.pending_filename = Some("07_add_remote_schema.png");
                    tour.screenshot_requested = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
                }
            }
            TourPhase::StepCryptWizard => {
                if tour.frames_in_phase == 1 {
                    self.remotes_dialogs.show_add_edit = false;
                    self.remotes_dialogs.open_crypt_wizard(&mut self.state);
                    self.state.generate_crypt_secret(256, false);
                }
                if tour.frames_in_phase >= 10 {
                    tour.pending_filename = Some("08_crypt_wizard.png");
                    tour.screenshot_requested = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
                }
            }
            TourPhase::StepEditor => {
                if tour.frames_in_phase == 1 {
                    self.remotes_dialogs.show_crypt_wizard = false;
                    self.state.select_tab(AppTab::Explorer);
                    self.state.create_new_text_file("field_notes.md");
                    if let Some(doc) = &mut self.state.editor_doc {
                        doc.content = "# mobile-rclone Desktop\n\n- Embedded Go rclone engine over FFI\n- Post-Quantum ML-KEM-1024 + X25519 encrypted vault\n- Uncropped Masonry Grid Viewer & Fullscreen Mode\n- Per-folder .img image & video compression cache\n- Multilingual Unicode: 中文测试 · 繁體中文 · 日本語「写真・動画」 · 한국어 · Привет · Ελληνικά\n".to_string();
                    }
                }
                if tour.frames_in_phase >= 8 {
                    tour.pending_filename = Some("09_text_editor.png");
                    tour.screenshot_requested = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
                }
            }
            TourPhase::StepTransfers => {
                if tour.frames_in_phase == 1 {
                    self.state.close_editor();
                    self.state.select_tab(AppTab::Transfers);
                }
                if tour.frames_in_phase >= 8 {
                    tour.pending_filename = Some("10_transfers.png");
                    tour.screenshot_requested = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
                }
            }
            TourPhase::StepImageViewer => {
                if tour.frames_in_phase == 1 {
                    self.state.select_tab(AppTab::Explorer);
                    let first_img = self
                        .state
                        .visible_entries()
                        .into_iter()
                        .find(|e| !e.is_dir && crate::helpers::is_image_entry(e));
                    if let Some(img_entry) = first_img {
                        self.state.open_image_viewer(img_entry, false);
                    } else {
                        tour.phase = TourPhase::StepLightMode;
                        tour.frames_in_phase = 0;
                        return;
                    }
                }
                if tour.frames_in_phase >= 14
                    && self.state.in_flight_viewer_images.is_empty()
                {
                    tour.pending_filename = Some("11_image_viewer.png");
                    tour.screenshot_requested = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
                }
            }
            TourPhase::StepLightMode => {
                if tour.frames_in_phase == 1 {
                    self.state.close_image_viewer();
                    self.state.select_tab(AppTab::Explorer);
                    self.state.set_theme_mode(ThemeMode::Light);
                }
                if tour.frames_in_phase >= 8 {
                    tour.pending_filename = Some("12_light_mode.png");
                    tour.screenshot_requested = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
                }
            }
            TourPhase::Done => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }
}

fn next_tour_phase(p: TourPhase) -> TourPhase {
    match p {
        TourPhase::WaitInit => TourPhase::StepList,
        TourPhase::StepList => TourPhase::StepGridOptions,
        TourPhase::StepGridOptions => TourPhase::StepMasonryGrid,
        TourPhase::StepMasonryGrid => TourPhase::StepFullscreenGrid,
        TourPhase::StepFullscreenGrid => TourPhase::StepMediaCacheDialog,
        TourPhase::StepMediaCacheDialog => TourPhase::StepRemotes,
        TourPhase::StepRemotes => TourPhase::StepAddRemote,
        TourPhase::StepAddRemote => TourPhase::StepCryptWizard,
        TourPhase::StepCryptWizard => TourPhase::StepEditor,
        TourPhase::StepEditor => TourPhase::StepTransfers,
        TourPhase::StepTransfers => TourPhase::StepImageViewer,
        TourPhase::StepImageViewer => TourPhase::StepLightMode,
        TourPhase::StepLightMode | TourPhase::Done => TourPhase::Done,
    }
}

impl eframe::App for DesktopApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.applied_theme_mode != Some(self.state.theme_mode) {
            crate::theme::apply_theme(ctx, self.state.theme_mode);
            self.applied_theme_mode = Some(self.state.theme_mode);
        }
        let palette = ThemePalette::for_mode(self.state.theme_mode);

        self.state.poll_messages();
        self.state.poll_stream_child();
        self.sync_textures(ctx);
        self.handle_keyboard_shortcuts(ctx);

        // Sync OS window fullscreen state (skipped during fixed-size screenshot tour so window stays predictable)
        let want_fs = self.state.active_tab == AppTab::Explorer
            && self.state.viewMode_is_grid_fullscreen();
        if self.tour.is_none() && want_fs != self.last_fullscreen_sent {
            self.last_fullscreen_sent = want_fs;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(want_fs));
        }

        // Poll active transfers every 750ms when viewing Transfers tab or while any transfer is running
        let has_active_transfers = self
            .state
            .transfers
            .iter()
            .any(|t| t.status == "running" || t.status == "pending")
            || self.state.batches.iter().any(|b| b.status.is_active());
        if (self.state.active_tab == AppTab::Transfers || has_active_transfers)
            && self.last_transfer_poll.elapsed() >= Duration::from_millis(750)
        {
            self.last_transfer_poll = Instant::now();
            self.state.refresh_transfers();
            if has_active_transfers {
                ctx.request_repaint_after(Duration::from_millis(750));
            }
        }

        if self.state.is_initializing {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.centered_and_justified(|ui| {
                    ui.vertical_centered(|ui| {
                        ui.spinner();
                        ui.add_space(10.0);
                        ui.label(
                            RichText::new("Unlocking Post-Quantum rclone Vault…")
                                .size(15.0)
                                .strong(),
                        );
                    });
                });
            });
            self.advance_screenshot_tour(ctx);
            return;
        }

        if self.state.image_viewer.is_some() {
            render_image_viewer(ctx, &mut self.state, &self.textures, &self.viewer_textures);
            self.advance_screenshot_tour(ctx);
            return;
        }

        if self.state.editor_doc.is_some() {
            render_text_editor(ctx, &mut self.state);
            self.advance_screenshot_tour(ctx);
            return;
        }

        let is_immersive = self.state.active_tab == AppTab::Explorer
            && self.state.view_mode == ExplorerViewMode::Grid
            && self.state.is_grid_full_screen;

        // Compact Left Navigation Rail (hidden in Fullscreen Grid Mode)
        if !is_immersive {
            egui::SidePanel::left("desktop_nav_rail")
                .resizable(false)
                .exact_width(176.0)
                .frame(
                    egui::Frame::new()
                        .fill(palette.bg_surface)
                        .inner_margin(egui::Margin::symmetric(10, 10)),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        if let Some(icon) = &self.brand_icon {
                            ui.add(egui::Image::new(icon).fit_to_exact_size(Vec2::splat(24.0)));
                        }
                        ui.label(
                            RichText::new("mobile-rclone")
                                .strong()
                                .size(crate::theme::FONT_HEADER),
                        );
                    });
                    ui.label(
                        RichText::new("Desktop • PQ Vault")
                            .size(crate::theme::FONT_HEADER_SUB)
                            .color(palette.accent_teal),
                    );
                    ui.add_space(10.0);

                    let running_tx = self
                        .state
                        .transfers
                        .iter()
                        .filter(|t| t.status == "running")
                        .count()
                        + self
                            .state
                            .batches
                            .iter()
                            .filter(|b| b.status.is_active())
                            .count();

                    let nav_btn = |ui: &mut egui::Ui, active: bool, label: String| {
                        let fill = if active {
                            palette.accent_primary_btn
                        } else {
                            Color32::TRANSPARENT
                        };
                        let text = if active {
                            RichText::new(label)
                                .size(crate::theme::FONT_ROW_TITLE - 0.5)
                                .strong()
                                .color(Color32::WHITE)
                        } else {
                            RichText::new(label).size(crate::theme::FONT_ROW_TITLE - 0.5)
                        };
                        ui.add_sized(
                            Vec2::new(ui.available_width(), 30.0),
                            egui::Button::new(text).fill(fill),
                        )
                    };

                    if nav_btn(
                        ui,
                        self.state.active_tab == AppTab::Explorer,
                        "📁  Files".to_string(),
                    )
                    .clicked()
                    {
                        self.state.select_tab(AppTab::Explorer);
                    }
                    if nav_btn(
                        ui,
                        self.state.active_tab == AppTab::Remotes,
                        format!("☁  Remotes ({})", self.state.remotes.len()),
                    )
                    .clicked()
                    {
                        self.state.select_tab(AppTab::Remotes);
                    }
                    let tx_label = if running_tx > 0 {
                        format!("»  Transfers ({})", running_tx)
                    } else {
                        "»  Transfers".to_string()
                    };
                    if nav_btn(ui, self.state.active_tab == AppTab::Transfers, tx_label).clicked() {
                        self.state.select_tab(AppTab::Transfers);
                    }

                    ui.add_space(12.0);
                    ui.separator();
                    ui.label(RichText::new("REMOTES").small().color(palette.text_muted));
                    ui.add_space(4.0);

                    let remotes_snap = self.state.remotes.clone();
                    egui::ScrollArea::vertical()
                        .max_height((ui.available_height() - 44.0).max(80.0))
                        .show(ui, |ui| {
                            for r in &remotes_snap {
                                let active = self.state.active_tab == AppTab::Explorer
                                    && self.state.current_remote == r.name;
                                let icon = if r.is_default_local {
                                    "💻"
                                } else if r.is_crypt {
                                    "🔒"
                                } else {
                                    "☁"
                                };
                                if ui
                                    .selectable_label(active, format!("{} {}", icon, r.name))
                                    .clicked()
                                {
                                    self.state.open_remote(&r.name, "");
                                }
                            }
                        });

                    ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                        let theme_label = match self.state.theme_mode {
                            ThemeMode::Dark => "☀ Light Mode",
                            ThemeMode::Light => "🌙 Dark Mode",
                        };
                        if ui
                            .add_sized(
                                Vec2::new(ui.available_width(), 28.0),
                                egui::Button::new(RichText::new(theme_label).small()),
                            )
                            .on_hover_text("Switch between Dark and Light appearance")
                            .clicked()
                        {
                            self.state.toggle_theme_mode();
                        }
                    });
                });
        }

        // Bottom toast / status bar (only when there is a status/error message and not fullscreen)
        if !is_immersive
            && (self.state.error_message.is_some() || self.state.status_message.is_some())
        {
            egui::TopBottomPanel::bottom("toast_bar")
                .frame(
                    egui::Frame::new()
                        .fill(if self.state.error_message.is_some() {
                            palette.danger_banner_bg
                        } else {
                            palette.teal_banner_bg
                        })
                        .inner_margin(egui::Margin::symmetric(12, 6)),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        if let Some(err) = &self.state.error_message {
                            ui.label(
                                RichText::new(format!("⚠ {}", err))
                                    .small()
                                    .color(palette.accent_danger),
                            );
                        } else if let Some(msg) = &self.state.status_message {
                            ui.label(
                                RichText::new(msg)
                                    .small()
                                    .color(palette.accent_teal),
                            );
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("Dismiss").clicked() {
                                self.state.status_message = None;
                                self.state.error_message = None;
                            }
                        });
                    });
                });
        }

        // Central view
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(palette.bg_base).inner_margin(0.0))
            .show(ctx, |ui| match self.state.active_tab {
                AppTab::Explorer => render_explorer_screen(
                    ctx,
                    ui,
                    &mut self.state,
                    &mut self.explorer_dialogs,
                    &self.textures,
                ),
                AppTab::Remotes => render_remotes_screen(
                    ctx,
                    ui,
                    &mut self.state,
                    &mut self.remotes_dialogs,
                ),
                AppTab::Transfers => render_transfers_screen(ui, &mut self.state),
            });

        render_progress_detail_modal(ctx, &mut self.state);
        self.advance_screenshot_tour(ctx);
    }
}

trait FullscreenHelper {
    #[allow(non_snake_case)]
    fn viewMode_is_grid_fullscreen(&self) -> bool;
}

impl FullscreenHelper for DesktopAppState {
    fn viewMode_is_grid_fullscreen(&self) -> bool {
        self.view_mode == ExplorerViewMode::Grid && self.is_grid_full_screen
    }
}
