use crate::external_open::discover_suggested_apps;
use crate::helpers::{format_bytes, parent_path};
use crate::models::{
    AppTab, CacheLocation, FileEntry, GridViewConfig, ImageCompressionAlgorithm, MediaCacheConfig,
    VideoCompressionAlgorithm,
};
use crate::state::DesktopAppState;
use crate::theme::{
    medium, regular, with_alpha, ThemePalette, CONTROL_H, FONT_BODY, FONT_ICON, FONT_ICON_ROW,
    FONT_ROW_META, FONT_ROW_TITLE, FONT_SMALL, RADIUS_CARD, RADIUS_CONTROL, ROW_H, SPACE_LG,
    SPACE_MD, SPACE_SM, SPACE_XS,
};
use crate::ui::icons;
use crate::ui::tags::FilterDraft;
use crate::ui::widgets::{
    help_text,
    checkbox, checkbox_row, dialog, dialog_with, elided_label, field, list_row, note, paint_icon,
    paint_text, section_title, segmented_fill, slider_row, split_row, switch_row, text_area, Btn,
    BtnKind, TextInput, Tone,
};
use egui::{
    pos2, vec2, Align, Color32, CornerRadius, Frame, Layout, Margin, Rect, RichText, Sense, Vec2,
};
use std::cell::RefCell;

#[derive(Debug, Default)]
pub struct ExplorerDialogState {
    pub show_grid_config: bool,
    pub grid_config_entering: bool,
    pub draft_grid_cols: usize,
    pub draft_grid_spacing: u32,
    pub draft_grid_labels: bool,
    pub draft_grid_fullscreen: bool,

    pub show_media_cache: bool,
    pub draft_media_cache: MediaCacheConfig,

    pub show_new_folder: bool,
    pub new_folder_name: String,

    pub show_new_file: bool,
    pub new_file_name: String,

    pub rename_target: Option<FileEntry>,
    pub rename_value: String,

    pub delete_targets: Option<Vec<FileEntry>>,

    pub show_local_upload_picker: bool,

    pub tag_filter: Option<FilterDraft>,

    pub open_with_custom_cmd: String,
    pub open_with_always: bool,
}

impl ExplorerDialogState {
    pub fn open_grid_config(&mut self, current: &GridViewConfig, current_fs: bool, entering: bool) {
        self.show_grid_config = true;
        self.grid_config_entering = entering;
        self.draft_grid_cols = current.columns;
        self.draft_grid_spacing = current.spacing_px;
        self.draft_grid_labels = current.show_labels;
        self.draft_grid_fullscreen = current_fs;
    }

    pub fn open_media_cache(&mut self, current: &MediaCacheConfig) {
        self.show_media_cache = true;
        self.draft_media_cache = current.clone();
    }

    pub fn any_open(&self) -> bool {
        self.show_grid_config
            || self.show_media_cache
            || self.show_new_folder
            || self.show_new_file
            || self.rename_target.is_some()
            || self.delete_targets.is_some()
            || self.show_local_upload_picker
            || self.tag_filter.is_some()
    }
}

fn folder_label(state: &DesktopAppState) -> String {
    format!("{}:/{}", state.current_remote, state.current_path)
}

/// Opens a group of fields after another one.
fn group(ui: &mut egui::Ui, title: &str) {
    ui.add_space(SPACE_MD);
    section_title(ui, title, None);
}

/// Inset area for a list inside a dialog.
fn list_well<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let p = ThemePalette::of(ui);
    Frame::new()
        .fill(p.bg_base)
        .corner_radius(RADIUS_CONTROL)
        .inner_margin(Margin::same(4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            add(ui)
        })
        .inner
}

pub fn render_grid_config_modal(
    ctx: &egui::Context,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
) {
    if !dialogs.show_grid_config {
        return;
    }
    let entering = dialogs.grid_config_entering;
    let mut confirmed = false;
    let mut cancelled = false;

    let out = dialog_with(
        ctx,
        "grid_config",
        "Grid layout",
        480.0,
        dialogs,
        |ui, dialogs| {
            draw_masonry_preview(ui, dialogs.draft_grid_cols, dialogs.draft_grid_spacing);
            ui.add_space(SPACE_SM);

            field(ui, "Pictures side by side", None, None, |ui| {
                let columns: Vec<(usize, String)> = (GridViewConfig::MIN_COLUMNS
                    ..=GridViewConfig::MAX_COLUMNS)
                    .map(|n| (n, n.to_string()))
                    .collect();
                segmented_fill(ui, &mut dialogs.draft_grid_cols, &columns);
            });
            slider_row(
                ui,
                "Space between pictures",
                &mut dialogs.draft_grid_spacing,
                GridViewConfig::MIN_SPACING_PX..=GridViewConfig::MAX_SPACING_PX,
                " px",
            );
            let presets = [
                (0u32, "None"),
                (4, "4 px"),
                (8, "8 px"),
                (12, "12 px"),
                (16, "16 px"),
                (24, "24 px"),
            ];
            segmented_fill(ui, &mut dialogs.draft_grid_spacing, &presets);
            ui.add_space(SPACE_SM);
            switch_row(ui, &mut dialogs.draft_grid_labels, "Show file names", None);
            switch_row(
                ui,
                &mut dialogs.draft_grid_fullscreen,
                "Full screen",
                Some("Hides the sidebar and toolbar. Press Esc to leave."),
            );
        },
        |ui, _| {
            let label = if entering { "Open grid view" } else { "Apply" };
            confirmed = Btn::primary(label).show(ui).clicked();
            cancelled = Btn::ghost("Cancel").show(ui).clicked();
        },
    );

    if out.close || cancelled {
        dialogs.show_grid_config = false;
    }
    if confirmed {
        let cfg = GridViewConfig {
            columns: dialogs.draft_grid_cols,
            spacing_px: dialogs.draft_grid_spacing,
            show_labels: dialogs.draft_grid_labels,
        }
        .normalized();
        if dialogs.grid_config_entering {
            state.enter_grid_view(cfg, dialogs.draft_grid_fullscreen);
        } else {
            state.update_grid_config(cfg);
            state.set_grid_full_screen(dialogs.draft_grid_fullscreen);
        }
        dialogs.show_grid_config = false;
    }
}

/// Miniature of the grid with the chosen columns and spacing.
fn draw_masonry_preview(ui: &mut egui::Ui, columns: usize, spacing_px: u32) {
    let p = ThemePalette::of(ui);
    let cols = columns.clamp(GridViewConfig::MIN_COLUMNS, GridViewConfig::MAX_COLUMNS);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 108.0), Sense::hover());
    ui.painter().rect_filled(rect, RADIUS_CARD, p.bg_base);
    let inner = rect.shrink(SPACE_MD);
    let gap = spacing_px as f32 * 0.45;
    let col_w = (inner.width() - gap * (cols as f32 - 1.0)) / cols as f32;
    let corner = CornerRadius::same(if spacing_px == 0 { 0 } else { 5 });

    for c in 0..cols {
        let x = inner.left() + c as f32 * (col_w + gap);
        let split = inner.top() + inner.height() * if c % 2 == 0 { 0.6 } else { 0.4 };
        let x_range = egui::Rangef::new(x, x + col_w);
        let tiles = [
            (inner.top(), split - gap * 0.5, with_alpha(p.icon_folder, 0.55)),
            (split + gap * 0.5, inner.bottom(), p.control_strong),
        ];
        for (top, bottom, color) in tiles {
            let tile = Rect::from_x_y_ranges(x_range, egui::Rangef::new(top, bottom));
            ui.painter().rect_filled(tile, corner, color);
        }
    }
}

fn image_format_label(algorithm: ImageCompressionAlgorithm) -> &'static str {
    match algorithm {
        ImageCompressionAlgorithm::WebpLossy => "WebP lossy",
        ImageCompressionAlgorithm::Jpeg => "JPEG",
        ImageCompressionAlgorithm::WebpLossless => "WebP lossless",
        ImageCompressionAlgorithm::Png => "PNG lossless",
    }
}

fn video_format_label(algorithm: VideoCompressionAlgorithm) -> &'static str {
    match algorithm {
        VideoCompressionAlgorithm::H264Avc => "H.264 (AVC)",
        VideoCompressionAlgorithm::H265Hevc => "H.265 (HEVC), smaller",
        VideoCompressionAlgorithm::ThumbnailOnly => "Poster only, fast",
    }
}

#[derive(Default)]
struct MediaCacheClicks {
    save: bool,
    cancel: bool,
    sync: bool,
    refresh: bool,
    clear: bool,
    places: bool,
}

pub fn render_media_cache_modal(
    ctx: &egui::Context,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
) {
    if !dialogs.show_media_cache {
        return;
    }
    let mut clicks = MediaCacheClicks::default();
    let mut cx = (&mut *dialogs, &mut clicks);
    let out = dialog_with(
        ctx,
        "media_cache",
        "Media cache",
        560.0,
        &mut cx,
        |ui, (dialogs, clicks)| {
            media_cache_form(ui, state, &mut dialogs.draft_media_cache, clicks);
        },
        |ui, (_, clicks)| {
            clicks.save = Btn::primary("Save").show(ui).clicked();
            clicks.cancel = Btn::ghost("Cancel").show(ui).clicked();
        },
    );

    if clicks.sync {
        let was_enabled = state.media_cache_config.enabled;
        let mut cfg = dialogs.draft_media_cache.clone();
        cfg.enabled = true;
        if !cfg.covers(&state.current_remote, &state.current_path) {
            cfg.add_place(CacheLocation::new(&state.current_remote, &state.current_path));
        }
        state.update_media_cache_config(cfg);
        if was_enabled {
            state.sync_current_folder_cache_now();
        }
    } else if clicks.places {
        state.update_media_cache_config(dialogs.draft_media_cache.clone());
        state.select_tab(AppTab::Settings);
    } else if clicks.refresh {
        let cfg = MediaCacheConfig { enabled: true, ..dialogs.draft_media_cache.clone() };
        state.update_media_cache_config(cfg);
        let path = state.current_path.clone();
        state.refresh_folder_cache(&path);
    } else if clicks.clear {
        state.clear_current_folder_cache();
    } else if clicks.save {
        state.update_media_cache_config(dialogs.draft_media_cache.clone());
    } else if !clicks.cancel && !out.close {
        return;
    }
    dialogs.show_media_cache = false;
}

fn media_cache_form(
    ui: &mut egui::Ui,
    state: &DesktopAppState,
    draft: &mut MediaCacheConfig,
    clicks: &mut MediaCacheClicks,
) {
    let quality = MediaCacheConfig::MIN_QUALITY_PERCENT..=MediaCacheConfig::MAX_QUALITY_PERCENT;

    switch_row(
        ui,
        &mut draft.enabled,
        "Keep small copies of pictures and videos",
        Some(
            "They go into a hidden .img folder next to your files, so previews load faster. \
             Your own files are never changed.",
        ),
    );
    switch_row(
        ui,
        &mut draft.background_crawl_enabled,
        "Continue in the background",
        Some("Also caches visited folders and their subfolders, after the open one."),
    );
    let places = match draft.locations.len() {
        0 => "Nothing is chosen yet, so nothing is cached.".to_string(),
        1 => "Only the folder or remote you chose, with everything in it.".to_string(),
        n => format!("Only the {n} folders and remotes you chose, with everything in them."),
    };
    field(ui, "Folders that take part", Some(&places), None, |ui| {
        clicks.places = Btn::tonal("Choose in Settings…")
            .icon(icons::SETTINGS)
            .tooltip("Saves these settings and opens the Settings page")
            .show(ui)
            .clicked();
    });
    let bg = &state.background_cache_status;
    if bg.is_visible() {
        note(ui, Tone::Info, &format!("{}: {}.", bg.label(), bg.summary()));
    }

    group(ui, "Pictures");
    field(ui, "Format", None, None, |ui| {
        let options = ImageCompressionAlgorithm::ALL.map(|a| (a, image_format_label(a)));
        segmented_fill(ui, &mut draft.image_algorithm, &options);
    });
    if !draft.image_algorithm.is_lossless() {
        slider_row(ui, "Quality", &mut draft.image_quality_percent, quality.clone(), "%");
    }
    field(ui, "Longest side", None, None, |ui| {
        let options = [
            (720u32, "720 px"),
            (1080, "1080 px"),
            (1440, "1440 px"),
            (2160, "4K"),
            (0, "Original"),
        ];
        segmented_fill(ui, &mut draft.image_max_dimension_px, &options);
    });

    group(ui, "Videos");
    field(ui, "Format", None, None, |ui| {
        let options = VideoCompressionAlgorithm::ALL.map(|a| (a, video_format_label(a)));
        segmented_fill(ui, &mut draft.video_algorithm, &options);
    });
    if draft.video_algorithm.transcodes_full_video() {
        slider_row(ui, "Quality", &mut draft.video_quality_percent, quality, "%");
        field(ui, "Largest width", None, None, |ui| {
            let options = [(480u32, "480p"), (720, "720p"), (1080, "1080p")];
            segmented_fill(ui, &mut draft.video_max_width_px, &options);
        });
        let help = "Larger videos only get a poster picture, without downloading the whole file.";
        field(ui, "Convert videos up to", Some(help), None, |ui| {
            let options = [
                (25u32, "25 MB"),
                (50, "50 MB"),
                (100, "100 MB"),
                (250, "250 MB"),
                (0, "No limit"),
            ];
            segmented_fill(ui, &mut draft.max_video_source_size_mb, &options);
        });
    }

    group(ui, "Browsing");
    switch_row(
        ui,
        &mut draft.prefer_cached_when_opening,
        "Open the small copy of pictures first",
        None,
    );
    let mut videos = draft.prefers_copy(true);
    switch_row(
        ui,
        &mut videos,
        "Open the small copy of videos first",
        Some("Where there is no copy, the original opens. The picture viewer and the video player have a switch for this too, and remember what you chose last."),
    );
    draft.prefer_cached_videos = Some(videos);
    switch_row(ui, &mut draft.show_hidden_cache_folders, "Show .img folders", None);

    group(ui, "This folder");
    let p = ThemePalette::of(ui);
    elided_label(ui, &folder_label(state), regular(FONT_BODY), p.text_muted);
    let local = state.is_local_storage(&state.current_remote);
    let covered = draft.covers(&state.current_remote, &state.current_path);
    if local {
        note(ui, Tone::Neutral, "This folder is on this device, so it is never cached.");
    } else if !covered {
        note(ui, Tone::Neutral, "This folder doesn't take part, so nothing is cached here.");
    } else if let Some(status) = &state.folder_cache_status {
        if let Some(refusal) = status.refusal {
            note(ui, Tone::Warn, &format!("Nothing new is cached, {}.", refusal.label()));
        } else if status.cached_item_count > 0 {
            let text = format!(
                "Files cached: {}. The copies take {} instead of {}, saving about {} per view.",
                status.cached_item_count,
                format_bytes(status.total_cached_bytes),
                format_bytes(status.total_original_bytes),
                format_bytes(status.saved_bytes())
            );
            note(ui, Tone::Secure, &text);
        }
    }
    help_text(
        ui,
        "Copies made with other settings or by your other devices are kept and used. Refresh them \
         to make all of them again, in this folder and its subfolders, with these settings.",
    );
    ui.add_space(SPACE_XS);
    ui.horizontal_wrapped(|ui| {
        let (label, tip) = if covered || local {
            (
                "Save and cache now",
                "Saves these settings, turns the media cache on and starts with this folder",
            )
        } else {
            (
                "Add this folder and cache now",
                "Saves these settings, turns the media cache on and adds this folder to your places",
            )
        };
        let sync = Btn::tonal(label).icon(icons::REFRESH).tooltip(tip);
        clicks.sync = ui.add_enabled_ui(!local, |ui| sync.show(ui).clicked()).inner;
        let refresh = Btn::tonal("Refresh all copies").icon(icons::CACHE).tooltip(
            "Saves these settings and makes every copy in this folder and its subfolders again",
        );
        clicks.refresh = ui.add_enabled_ui(!local && covered, |ui| refresh.show(ui).clicked()).inner;
        clicks.clear = Btn::danger("Clear cached copies")
            .icon(icons::DELETE)
            .tooltip("Deletes the .img folder in this folder. Your own files stay.")
            .show(ui)
            .clicked();
    });
}

pub fn render_open_with_modal(
    ctx: &egui::Context,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
) {
    let Some(pending) = state.pending_open_with.clone() else {
        return;
    };
    let current_default = state.default_apps_by_ext.get(&pending.extension).cloned();
    let mut launch_app: Option<Option<String>> = None;
    let mut cancelled = false;

    let out = dialog_with(
        ctx,
        "open_with",
        &format!("Open “{}” with", pending.display_name),
        480.0,
        dialogs,
        |ui, dialogs| {
            if let Some(app) = &current_default {
                let text = format!(".{} files open with {app} now.", pending.extension);
                note(ui, Tone::Neutral, &text);
                ui.add_space(SPACE_XS);
            }
            let suggested = discover_suggested_apps(pending.is_stream);
            if !suggested.is_empty() {
                field(ui, "Installed apps", None, None, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for (label, bin) in suggested {
                            let chosen = dialogs.open_with_custom_cmd == bin;
                            if Btn::tonal(label).active(chosen).show(ui).clicked() {
                                dialogs.open_with_custom_cmd = bin.to_string();
                            }
                        }
                    });
                });
            }
            let help = "Leave empty to use the app your system opens this file with.";
            field(ui, "App or command", Some(help), None, |ui| {
                let command = RefCell::new(&mut dialogs.open_with_custom_cmd);
                split_row(
                    ui,
                    "command",
                    CONTROL_H,
                    160.0,
                    |ui| {
                        TextInput::new(&mut command.borrow_mut())
                            .hint("vlc or /usr/bin/vlc")
                            .show(ui);
                    },
                    |ui| {
                        if Btn::tonal("Browse…").show(ui).clicked() {
                            if let Some(path) = rfd::FileDialog::new().pick_file() {
                                **command.borrow_mut() = path.to_string_lossy().into_owned();
                            }
                        }
                    },
                );
            });
            if !pending.extension.is_empty() {
                checkbox_row(
                    ui,
                    &mut dialogs.open_with_always,
                    &format!("Always use it for .{} files", pending.extension),
                    None,
                );
            }
        },
        |ui, dialogs| {
            if Btn::primary("Open").show(ui).clicked() {
                let cmd = dialogs.open_with_custom_cmd.trim().to_string();
                launch_app = Some((!cmd.is_empty()).then_some(cmd));
            }
            cancelled = Btn::ghost("Cancel").show(ui).clicked();
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                if Btn::tonal("Use system default").show(ui).clicked() {
                    launch_app = Some(None);
                }
            });
        },
    );

    if out.close || cancelled {
        state.pending_open_with = None;
        if pending.is_stream {
            state.stop_active_stream_silent();
        }
    }
    if let Some(cmd_opt) = launch_app {
        let always = dialogs.open_with_always;
        dialogs.open_with_always = false;
        state.confirm_open_with(cmd_opt, always);
    }
}

pub fn render_local_upload_picker_modal(
    ctx: &egui::Context,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
) {
    if !dialogs.show_local_upload_picker {
        return;
    }
    let mut trigger_upload = false;
    let mut cancelled = false;
    let mut navigate_to: Option<String> = None;

    let out = dialog_with(
        ctx,
        "local_upload_picker",
        "Upload from this device",
        560.0,
        state,
        |ui, state| upload_picker_body(ui, state, &mut navigate_to),
        |ui, state| {
            let count = state.local_picker_selected.len();
            let label = match count {
                0 => "Upload".to_string(),
                1 => "Upload 1 item".to_string(),
                n => format!("Upload {n} items"),
            };
            trigger_upload = ui.add_enabled(count > 0, Btn::primary(label)).clicked();
            cancelled = Btn::ghost("Cancel").show(ui).clicked();
            if count > 0 {
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    if Btn::ghost("Clear selection").show(ui).clicked() {
                        state.local_picker_selected.clear();
                    }
                });
            }
        },
    );

    if out.close || cancelled {
        dialogs.show_local_upload_picker = false;
    }
    if let Some(next_path) = navigate_to {
        state.load_local_picker_dir(&next_path);
    }
    if trigger_upload {
        let items: Vec<FileEntry> = state.local_picker_selected.values().cloned().collect();
        state.local_picker_selected.clear();
        dialogs.show_local_upload_picker = false;
        state.upload_local_remote_entries(items);
    }
}

fn upload_picker_body(
    ui: &mut egui::Ui,
    state: &mut DesktopAppState,
    navigate_to: &mut Option<String>,
) {
    let p = ThemePalette::of(ui);
    let target = format!("Choose what to upload to {}", folder_label(state));
    elided_label(ui, &target, regular(FONT_SMALL), p.text_muted);

    let list = state.local_picker_entries.clone();
    let all_selected = !list.is_empty()
        && list.iter().all(|e| state.local_picker_selected.contains_key(&e.path));
    let path = state.local_picker_path.clone();
    split_row(
        ui,
        "location",
        CONTROL_H,
        120.0,
        |ui| {
            if !path.is_empty()
                && Btn::icon_only(BtnKind::Tonal, icons::BACK, "Parent folder").show(ui).clicked()
            {
                *navigate_to = Some(parent_path(&path));
            }
            let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
            paint_icon(ui, icon_rect.center(), icons::DEVICE, FONT_ICON, p.text_muted);
            let place = if path.is_empty() { "This device".to_owned() } else { format!("/{path}") };
            elided_label(ui, &place, medium(FONT_BODY), p.text_primary);
        },
        |ui| {
            let label = if all_selected { "Deselect all" } else { "Select all" };
            if ui.add_enabled(!list.is_empty(), Btn::tonal(label)).clicked() {
                for e in &list {
                    if all_selected {
                        state.local_picker_selected.remove(&e.path);
                    } else {
                        state.local_picker_selected.insert(e.path.clone(), e.clone());
                    }
                }
            }
            if state.local_picker_loading && !list.is_empty() {
                ui.add(egui::Spinner::new().size(18.0).color(p.accent_primary));
            }
        },
    );
    if let Some(err) = &state.local_picker_error {
        note(ui, Tone::Danger, err);
    }

    let screen_h = ui.ctx().screen_rect().height();
    let max_h = (screen_h - 330.0).clamp(ROW_H * 3.0, ROW_H * 10.0);
    list_well(ui, |ui| {
        if list.is_empty() {
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), ROW_H * 3.0), Sense::hover());
            if state.local_picker_loading {
                let spinner = Rect::from_center_size(rect.center(), Vec2::splat(22.0));
                ui.put(spinner, egui::Spinner::new().size(22.0).color(p.accent_primary));
            } else if state.local_picker_error.is_none() {
                let font = regular(FONT_BODY);
                paint_text(ui, rect, "This folder is empty", font, p.text_muted, Align::Center);
            }
            return;
        }
        egui::ScrollArea::vertical()
            .id_salt("upload_picker_list")
            .max_height(max_h)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                // Room for the scroll bar next to the sizes.
                ui.set_max_width(ui.available_width() - SPACE_SM);
                for entry in &list {
                    ui.push_id(&entry.path, |ui| {
                        upload_picker_row(ui, state, entry, navigate_to);
                    });
                }
            });
    });
}

fn upload_picker_row(
    ui: &mut egui::Ui,
    state: &mut DesktopAppState,
    entry: &FileEntry,
    navigate_to: &mut Option<String>,
) {
    let p = ThemePalette::of(ui);
    let checked = state.local_picker_selected.contains_key(&entry.path);
    let mut toggle = false;
    let row = list_row(ui, ROW_H, checked, Sense::click(), |ui| {
        toggle = checkbox(ui, checked).clicked();
        let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
        let (icon, color) = icons::icon_for_entry(entry, &p);
        paint_icon(ui, icon_rect.center(), icon, FONT_ICON_ROW, color);

        let right = ui.available_rect_before_wrap();
        let size_rect = right.with_min_x(right.right() - 72.0);
        let name_rect = right.with_max_x(size_rect.left() - SPACE_MD);
        let font = regular(FONT_ROW_TITLE);
        let elided = paint_text(ui, name_rect, &entry.name, font, p.text_primary, Align::Min);
        if entry.is_dir {
            let at = pos2(right.right() - 8.0, right.center().y);
            paint_icon(ui, at, icons::CARET_RIGHT, 14.0, p.text_faint);
        } else {
            let size = format_bytes(entry.size);
            let font = regular(FONT_ROW_META);
            paint_text(ui, size_rect, &size, font, p.text_muted, Align::Max);
        }
        elided
    });
    if row.response.clicked() {
        if entry.is_dir {
            *navigate_to = Some(entry.path.clone());
        } else {
            toggle = true;
        }
    }
    if row.inner {
        row.response.on_hover_text(&entry.name);
    }
    if toggle {
        if checked {
            state.local_picker_selected.remove(&entry.path);
        } else {
            state.local_picker_selected.insert(entry.path.clone(), entry.clone());
        }
    }
}

/// What to do after a dialog with one text field was shown.
#[derive(PartialEq)]
enum NameChoice {
    Pending,
    Cancel,
    Confirm,
}

/// Dialog that asks for a file or folder name. Enter confirms.
fn name_dialog(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    label: &str,
    help: &str,
    confirm_label: &str,
    value: &mut String,
) -> NameChoice {
    let mut confirm = false;
    let mut cancel = false;
    let out = dialog_with(
        ctx,
        id,
        title,
        440.0,
        value,
        |ui, value| {
            field(ui, label, None, None, |ui| {
                let response = TextInput::new(value).show(ui);
                if !help.is_empty() {
                    let color = ThemePalette::of(ui).text_muted;
                    elided_label(ui, help, regular(FONT_SMALL), color);
                }
                response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
            })
        },
        |ui, value| {
            let named = !value.trim().is_empty();
            confirm = ui.add_enabled(named, Btn::primary(confirm_label)).clicked();
            cancel = Btn::ghost("Cancel").show(ui).clicked();
        },
    );
    if out.close || cancel {
        NameChoice::Cancel
    } else if (confirm || out.body) && !value.trim().is_empty() {
        NameChoice::Confirm
    } else {
        NameChoice::Pending
    }
}

pub fn render_simple_explorer_modals(
    ctx: &egui::Context,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
) {
    if dialogs.show_new_folder {
        let choice = name_dialog(
            ctx,
            "new_folder",
            "New folder",
            "Folder name",
            &format!("Created in {}", folder_label(state)),
            "Create",
            &mut dialogs.new_folder_name,
        );
        if choice != NameChoice::Pending {
            dialogs.show_new_folder = false;
        }
        if choice == NameChoice::Confirm {
            let name = std::mem::take(&mut dialogs.new_folder_name);
            state.create_folder(&name);
        }
    }

    if dialogs.show_new_file {
        let choice = name_dialog(
            ctx,
            "new_file",
            "New note or text file",
            "File name",
            "For example notes.md. It opens in the editor.",
            "Create and edit",
            &mut dialogs.new_file_name,
        );
        if choice != NameChoice::Pending {
            dialogs.show_new_file = false;
        }
        if choice == NameChoice::Confirm {
            state.create_new_text_file(&dialogs.new_file_name.clone());
        }
    }

    if let Some(target) = dialogs.rename_target.clone() {
        let choice = name_dialog(
            ctx,
            "rename",
            if target.is_dir { "Rename folder" } else { "Rename file" },
            "New name",
            &format!("Now: {}", target.name),
            "Rename",
            &mut dialogs.rename_value,
        );
        if choice != NameChoice::Pending {
            dialogs.rename_target = None;
        }
        if choice == NameChoice::Confirm {
            state.rename_entry(target, &dialogs.rename_value.clone());
        }
    }

    render_delete_modal(ctx, state, dialogs);
}

fn render_delete_modal(
    ctx: &egui::Context,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
) {
    const SHOWN: usize = 5;
    let Some(targets) = dialogs.delete_targets.clone() else {
        return;
    };
    let title = match targets.as_slice() {
        [one] if one.is_dir => "Delete this folder?".to_string(),
        [_] => "Delete this file?".to_string(),
        many => format!("Delete {} items?", many.len()),
    };
    let mut confirm = false;
    let mut cancel = false;
    let out = dialog(
        ctx,
        "delete",
        &title,
        440.0,
        |ui| {
            let p = ThemePalette::of(ui);
            let what = match targets.as_slice() {
                [one] if one.is_dir => "This folder and everything in it",
                [_] => "This file",
                _ => "These items",
            };
            let mut text = format!("{what} will be permanently deleted from {}.", state.current_remote);
            if targets.len() > 1 && targets.iter().any(|t| t.is_dir) {
                text.push_str(" Folders are deleted with everything in them.");
            }
            ui.add(egui::Label::new(RichText::new(text).color(p.text_muted)).wrap());
            ui.add_space(SPACE_XS);
            list_well(ui, |ui| {
                let line = |ui: &mut egui::Ui, icon: Option<(&str, Color32)>, text: &str, color| {
                    let size = vec2(ui.available_width(), 30.0);
                    let (row, resp) = ui.allocate_exact_size(size, Sense::hover());
                    if let Some((icon, color)) = icon {
                        let center = pos2(row.left() + SPACE_LG, row.center().y);
                        paint_icon(ui, center, icon, FONT_ICON, color);
                    }
                    let name = Rect::from_min_max(
                        pos2(row.left() + 32.0, row.top()),
                        row.right_bottom() - vec2(SPACE_SM, 0.0),
                    );
                    if paint_text(ui, name, text, regular(FONT_BODY), color, Align::Min) {
                        resp.on_hover_text(text);
                    }
                };
                for item in targets.iter().take(SHOWN) {
                    let icon = icons::icon_for_entry(item, &p);
                    line(ui, Some(icon), &item.name, p.text_primary);
                }
                if targets.len() > SHOWN {
                    let more = format!("and {} more", targets.len() - SHOWN);
                    line(ui, None, &more, p.text_muted);
                }
            });
        },
        |ui| {
            confirm = Btn::danger_filled("Delete").icon(icons::DELETE).show(ui).clicked();
            cancel = Btn::ghost("Cancel").show(ui).clicked();
        },
    );
    if out.close || cancel || confirm {
        dialogs.delete_targets = None;
    }
    if confirm {
        state.delete_entries(targets);
    }
}

/// Exported rclone.conf or encrypted backup, to copy or save. Shown on every page.
pub fn render_exported_text_modal(ctx: &egui::Context, state: &mut DesktopAppState) {
    let Some(exported) = state.exported_text_modal.clone() else {
        return;
    };
    let mut close = false;
    let out = dialog(
        ctx,
        "exported_text",
        &exported.title,
        600.0,
        |ui| {
            let mut text = exported.content.clone();
            text_area(ui, &mut text, "", 8);
        },
        |ui| {
            if Btn::primary("Copy").icon(icons::COPY).show(ui).clicked() {
                ctx.copy_text(exported.content.clone());
                state.status_message = Some("Copied to clipboard".to_string());
            }
            if Btn::tonal("Save to file…").icon(icons::SAVE).show(ui).clicked() {
                let suggested = if exported.title.contains("pqrclone") {
                    "backup.pqrclone"
                } else {
                    "rclone.conf"
                };
                if let Some(path) = rfd::FileDialog::new().set_file_name(suggested).save_file() {
                    match std::fs::write(&path, &exported.content) {
                        Ok(()) => {
                            state.status_message = Some(format!("Saved to {}", path.display()));
                        }
                        Err(err) => state.error_message = Some(err.to_string()),
                    }
                }
            }
            close = Btn::ghost("Close").show(ui).clicked();
        },
    );
    if out.close || close {
        state.exported_text_modal = None;
    }
}
