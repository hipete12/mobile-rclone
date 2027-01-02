pub mod dialogs;
pub mod duplicates;
pub mod editor;
pub mod explorer;
#[cfg(windows)]
mod folder_dialog;
pub mod icons;
pub mod image_viewer;
pub mod progress_detail;
pub mod remotes;
mod tour;
mod tour_gallery;
pub mod settings;
mod tags;
pub mod transfers;
pub mod video_player;
pub mod widgets;

pub use tour::ScreenshotTourConfig;

use crate::models::{AppTab, ExplorerViewMode, ThemeMode};
use crate::state::{DesktopAppState, MAX_THUMB_BYTES};
use crate::theme::{
    regular, semibold, RichTextWeight, ThemePalette, FONT_BADGE, FONT_DIALOG_TITLE, FONT_ICON,
    FONT_SMALL, GUTTER, SIDEBAR_W, SPACE_LG, SPACE_SM,
};
use crate::thumbnail_cache::DecodedThumb;
use crate::ui::dialogs::ExplorerDialogState;
use crate::ui::duplicates::render_duplicates_screen;
use crate::ui::editor::render_text_editor;
use crate::ui::explorer::render_explorer_screen;
use crate::ui::image_viewer::render_image_viewer;
use crate::ui::progress_detail::render_progress_detail_modal;
use crate::ui::remotes::{render_remotes_screen, RemotesDialogState};
use crate::ui::settings::{render_settings_screen, SettingsPageState};
use crate::ui::transfers::render_transfers_screen;
use crate::ui::video_player::{render_video_player, VideoScreen};
use crate::ui::widgets::Tone;
use egui::{
    pos2, ColorImage, Rect, RichText, Sense, TextureHandle, TextureOptions, Vec2,
};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

const SIDEBAR_MARGIN: f32 = 12.0;

pub struct DesktopApp {
    pub state: DesktopAppState,
    pub explorer_dialogs: ExplorerDialogState,
    pub remotes_dialogs: RemotesDialogState,
    pub settings_page: SettingsPageState,
    brand_icon: Option<TextureHandle>,
    textures: HashMap<String, (TextureHandle, f32)>,
    viewer_textures: HashMap<String, (TextureHandle, f32)>,
    video_screen: VideoScreen,
    applied_theme_mode: Option<ThemeMode>,
    last_fullscreen_sent: bool,
    last_transfer_poll: Instant,
    tour: Option<tour::TourRunner>,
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
            settings_page: SettingsPageState::default(),
            brand_icon,
            textures: HashMap::new(),
            viewer_textures: HashMap::new(),
            video_screen: VideoScreen::default(),
            applied_theme_mode: Some(initial_theme),
            last_fullscreen_sent: false,
            last_transfer_poll: Instant::now(),
            tour: tour_cfg.map(tour::TourRunner::new),
        }
    }

    /// Removes the previews that were off the screen for the longest time.
    fn drop_old_thumbs(&mut self, keep_bytes: usize) {
        let state = &mut self.state;
        let last_used = |key: &String| state.thumb_used.get(key).copied().unwrap_or(0);
        let mut old: Vec<(u64, String)> = self
            .textures
            .keys()
            .map(|key| (last_used(key), key.clone()))
            .filter(|(used, _)| used + 2 < state.frame)
            .collect();
        old.sort();
        for (_, key) in old {
            if state.thumb_bytes <= keep_bytes {
                break;
            }
            if let Some((texture, _)) = self.textures.remove(&key) {
                let [w, h] = texture.size();
                state.thumb_bytes = state.thumb_bytes.saturating_sub(w * h * 4);
            }
            state.decoded_thumbs.remove(&key);
            state.thumb_used.remove(&key);
        }
    }

    fn sync_textures(&mut self, ctx: &egui::Context) {
        if self.state.clear_viewer_textures {
            self.state.clear_viewer_textures = false;
            self.viewer_textures.clear();
        }
        self.state.frame += 1;
        for key in std::mem::take(&mut self.state.pending_thumb_uploads) {
            if self.textures.contains_key(&key) {
                continue;
            }
            let Some(Some(thumb)) = self.state.decoded_thumbs.get_mut(&key) else {
                continue;
            };
            let size = [thumb.width, thumb.height];
            let aspect = thumb.aspect_ratio();
            let image = ColorImage::from_rgba_unmultiplied(size, &thumb.rgba);
            self.state.thumb_bytes += thumb.rgba.len();
            // The graphics card has the picture now, its size is all that is needed here.
            *thumb = Arc::new(DecodedThumb { width: size[0], height: size[1], rgba: Vec::new() });
            let handle = ctx.load_texture(format!("thumb_{key}"), image, TextureOptions::LINEAR);
            self.textures.insert(key, (handle, aspect));
        }
        if self.state.thumb_bytes > MAX_THUMB_BYTES {
            self.drop_old_thumbs(MAX_THUMB_BYTES / 4 * 3);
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
        if self.state.video.is_some() || self.state.tag_dialog.is_some() || self.explorer_dialogs.tag_filter.is_some() {
            // They have their own keys.
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::F11))
            && self.state.active_tab == AppTab::Explorer
            && self.state.view_mode == ExplorerViewMode::Grid
        {
            self.state.toggle_grid_full_screen();
        }
        if self.state.active_tab == AppTab::Duplicates && self.state.comparison.is_some() {
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.state.leave_comparison();
            }
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            if self.state.image_viewer.is_some() {
                self.state.close_image_viewer();
            } else if self.state.dragging_entries.is_some() {
                self.state.dragging_entries = None;
            } else if self.state.editor_doc.is_some() {
                self.state.request_close_editor();
            } else if self.state.is_grid_full_screen {
                self.state.set_grid_full_screen(false);
            } else if !self.state.selected_paths.is_empty() {
                self.state.clear_selection();
            } else if self.state.clipboard.is_some() {
                self.state.clear_clipboard();
            }
        }
    }

    fn render_loading(&self, ctx: &egui::Context, palette: &ThemePalette) {
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(palette.bg_base))
            .show(ctx, |ui| {
                ui.add_space((ui.available_height() * 0.5 - 90.0).max(0.0));
                ui.vertical_centered(|ui| {
                    if let Some(icon) = &self.brand_icon {
                        ui.add(egui::Image::new(icon).fit_to_exact_size(Vec2::splat(64.0)));
                        ui.add_space(SPACE_LG);
                    }
                    ui.label(
                        RichText::new("Unlocking your vault…")
                            .semibold()
                            .size(FONT_DIALOG_TITLE),
                    );
                    ui.add_space(SPACE_SM);
                    ui.add(egui::Spinner::new().size(22.0).color(palette.accent_primary));
                });
            });
    }

    fn render_sidebar(&mut self, ctx: &egui::Context, palette: &ThemePalette) {
        egui::SidePanel::left("desktop_nav_rail")
            .resizable(false)
            .exact_width(SIDEBAR_W)
            // The surface tone separates it in dark mode; white on near-white needs the hairline.
            .show_separator_line(!palette.is_dark)
            .frame(
                egui::Frame::new()
                    .fill(palette.bg_surface)
                    .inner_margin(egui::Margin::symmetric(SIDEBAR_MARGIN as i8, 0)),
            )
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;

                // Vault status and appearance, pinned to the bottom
                egui::TopBottomPanel::bottom("nav_footer")
                    .show_separator_line(false)
                    .frame(egui::Frame::new().inner_margin(egui::Margin {
                        left: 0,
                        right: 0,
                        top: 8,
                        bottom: 12,
                    }))
                    .show_inside(ui, |ui| self.render_sidebar_footer(ui, palette));

                // Brand, on the same line as the page title
                let (brand, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 68.0), Sense::hover());
                let cy = brand.top() + 38.0;
                if let Some(icon) = &self.brand_icon {
                    let rect = Rect::from_center_size(
                        pos2(brand.left() + 20.0, cy),
                        Vec2::splat(28.0),
                    );
                    egui::Image::new(icon).paint_at(ui, rect);
                }
                widgets::paint_text(
                    ui,
                    Rect::from_min_max(
                        pos2(brand.left() + 44.0, cy - 12.0),
                        pos2(brand.right(), cy + 12.0),
                    ),
                    "mobile-rclone",
                    semibold(15.0),
                    palette.text_primary,
                    egui::Align::Min,
                );

                let running = self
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
                let duplicates = self.state.duplicates.view().groups.len();
                let tabs = [
                    (AppTab::Explorer, icons::FOLDER, "Files", None),
                    (
                        AppTab::Remotes,
                        icons::CLOUD,
                        "Remotes",
                        Some(self.state.remotes.len()),
                    ),
                    (
                        AppTab::Transfers,
                        icons::TRANSFER,
                        "Transfers",
                        (running > 0).then_some(running),
                    ),
                    (
                        AppTab::Duplicates,
                        icons::DUPLICATES,
                        "Duplicates",
                        (duplicates > 0).then_some(duplicates),
                    ),
                ];
                for (tab, icon, label, count) in tabs {
                    let active = self.state.active_tab == tab;
                    if widgets::nav_item(ui, icon, label, count, active, 36.0).clicked() {
                        self.state.select_tab(tab);
                    }
                }

                ui.add_space(SPACE_LG);
                ui.horizontal(|ui| {
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new("Storage")
                            .medium()
                            .size(FONT_BADGE)
                            .color(palette.text_muted),
                    );
                });

                let remotes_snap = self.state.remotes.clone();
                // The scroll bar runs in the sidebar's right margin, next to the rows, not over them.
                // A detached child, so that the extra width doesn't widen the panel itself.
                let row_w = ui.available_width();
                let mut list_rect = ui.available_rect_before_wrap();
                list_rect.max.x += SIDEBAR_MARGIN - 2.0;
                let mut list_ui = ui.new_child(egui::UiBuilder::new().max_rect(list_rect));
                egui::ScrollArea::vertical()
                    .id_salt("nav_remotes")
                    .auto_shrink([false, false])
                    .show(&mut list_ui, |ui| {
                        ui.set_max_width(row_w);
                        for r in &remotes_snap {
                            let active = self.state.active_tab == AppTab::Explorer
                                && self.state.current_remote == r.name;
                            let icon = icons::icon_for_remote(r);
                            if widgets::nav_item(ui, icon, &r.name, None, active, 32.0).clicked() {
                                self.state.open_remote(&r.name, "");
                            }
                        }
                    });
            });
    }

    fn render_suspended(&mut self, ui: &mut egui::Ui, palette: &ThemePalette) {
        let size = Vec2::new(ui.available_width(), 32.0);
        let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
        let button = Rect::from_min_max(pos2(rect.right() - 72.0, rect.top()), rect.right_bottom());
        let icon = pos2(rect.left() + 18.0, rect.center().y);
        widgets::paint_icon(ui, icon, icons::PAUSE, FONT_ICON, palette.accent_amber);
        let text = Rect::from_min_max(pos2(rect.left() + 36.0, rect.top()), button.left_bottom());
        widgets::paint_text(ui, text, "Suspended", regular(FONT_SMALL), palette.accent_amber, egui::Align::Min);
        response.on_hover_text("Background jobs wait until you resume them");
        let layout = egui::Layout::right_to_left(egui::Align::Center);
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(button).layout(layout));
        if widgets::Btn::ghost("Resume").small().show(&mut ui).clicked() {
            self.state.suspend_jobs(false);
        }
    }

    fn render_sidebar_footer(&mut self, ui: &mut egui::Ui, palette: &ThemePalette) {
        ui.spacing_mut().item_spacing.y = 2.0;
        if self.state.jobs_suspended() {
            self.render_suspended(ui, palette);
        }
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 32.0), Sense::hover());
        let cy = rect.center().y;
        widgets::paint_icon(
            ui,
            pos2(rect.left() + 18.0, cy),
            icons::SHIELD,
            FONT_ICON,
            palette.accent_teal,
        );
        widgets::paint_text(
            ui,
            Rect::from_min_max(pos2(rect.left() + 36.0, rect.top()), rect.right_bottom()),
            "Encrypted vault is on",
            regular(FONT_SMALL),
            palette.accent_teal,
            egui::Align::Min,
        );
        response.on_hover_text(
            "Remote settings and passwords are kept in a post-quantum encrypted vault on this device",
        );

        let active = self.state.active_tab == AppTab::Settings;
        if widgets::nav_item(ui, icons::SETTINGS, "Settings", None, active, 32.0).clicked() {
            self.state.select_tab(AppTab::Settings);
        }

        let (icon, label) = match self.state.theme_mode {
            ThemeMode::Dark => (icons::THEME_LIGHT, "Light mode"),
            ThemeMode::Light => (icons::THEME_DARK, "Dark mode"),
        };
        if widgets::nav_item(ui, icon, label, None, false, 32.0)
            .on_hover_text("Switch between dark and light appearance")
            .clicked()
        {
            self.state.toggle_theme_mode();
        }
    }

    fn render_toast(&mut self, ctx: &egui::Context, palette: &ThemePalette) {
        let (tone, text) = match (&self.state.error_message, &self.state.status_message) {
            (Some(err), _) => (Tone::Danger, err.clone()),
            (None, Some(msg)) => (Tone::Info, msg.clone()),
            (None, None) => return,
        };
        egui::TopBottomPanel::bottom("toast_bar")
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(palette.bg_base).inner_margin(egui::Margin {
                left: GUTTER as i8,
                right: GUTTER as i8,
                top: 8,
                bottom: 12,
            }))
            .show(ctx, |ui| {
                let dismissed = widgets::banner(ui, "toast", tone, tone.icon(), &text, None, |ui| {
                    widgets::icon_button_small(ui, icons::CLOSE, "Dismiss").clicked()
                })
                .inner;
                if dismissed {
                    self.state.status_message = None;
                    self.state.error_message = None;
                }
            });
    }
}

impl eframe::App for DesktopApp {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        if let Some(tour) = &mut self.tour {
            raw_input.events.extend(tour.next_input());
        }
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.applied_theme_mode != Some(self.state.theme_mode) {
            crate::theme::apply_theme(ctx, self.state.theme_mode);
            self.applied_theme_mode = Some(self.state.theme_mode);
        }
        let palette = ThemePalette::for_mode(self.state.theme_mode);

        self.state.poll_messages();
        self.sync_textures(ctx);
        self.handle_keyboard_shortcuts(ctx);

        // Sync OS window fullscreen state (skipped during fixed-size screenshot tour so window stays predictable)
        let want_fs = match &self.state.video {
            Some(video) => video.full_screen,
            None => {
                self.state.active_tab == AppTab::Explorer
                    && self.state.viewMode_is_grid_fullscreen()
            }
        };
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
            self.render_loading(ctx, &palette);
            tour::advance(self, ctx);
            return;
        }

        if self.state.video.is_some() {
            render_video_player(ctx, &mut self.state, &mut self.video_screen);
            tags::render_tag_dialog(ctx, &mut self.state);
            tour::advance(self, ctx);
            return;
        }
        self.video_screen = VideoScreen::default();

        if self.state.image_viewer.is_some() {
            render_image_viewer(ctx, &mut self.state, &self.textures, &self.viewer_textures);
            tags::render_tag_dialog(ctx, &mut self.state);
            tour::advance(self, ctx);
            return;
        }

        if self.state.editor_doc.is_some() {
            if ctx.input(|i| i.viewport().close_requested())
                && self.state.editor_doc.as_ref().is_some_and(|doc| doc.is_dirty())
            {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.state.request_close_editor();
            }
            render_text_editor(ctx, &mut self.state);
            tour::advance(self, ctx);
            return;
        }

        let is_immersive = self.state.active_tab == AppTab::Explorer
            && self.state.view_mode == ExplorerViewMode::Grid
            && self.state.is_grid_full_screen;

        // Left navigation (hidden in fullscreen grid mode)
        if !is_immersive {
            self.render_sidebar(ctx, &palette);
        }

        // Status / error message at the bottom of the content area
        if !is_immersive {
            self.render_toast(ctx, &palette);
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
                AppTab::Duplicates => {
                    render_duplicates_screen(ctx, ui, &mut self.state, &self.textures)
                }
                AppTab::Settings => render_settings_screen(
                    ctx,
                    ui,
                    &mut self.state,
                    &mut self.settings_page,
                    &mut self.explorer_dialogs,
                ),
            });

        render_progress_detail_modal(ctx, &mut self.state);
        dialogs::render_exported_text_modal(ctx, &mut self.state);
        tags::render_tag_dialog(ctx, &mut self.state);
        tour::advance(self, ctx);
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
