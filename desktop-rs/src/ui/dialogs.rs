use crate::external_open::discover_suggested_apps;
use crate::helpers::{format_bytes, parent_path};
use crate::models::{
    FileEntry, FolderCacheStatus, GridViewConfig, ImageCompressionAlgorithm, MediaCacheConfig,
    VideoCompressionAlgorithm,
};
use crate::state::DesktopAppState;
use crate::theme::ThemePalette;
use crate::ui::icons;
use crate::ui::widgets::Btn;
use egui::{Align, CornerRadius, Layout, RichText, Sense, Vec2};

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
    }
}

pub fn render_grid_config_modal(
    ctx: &egui::Context,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
) {
    if !dialogs.show_grid_config {
        return;
    }
    let title = if dialogs.grid_config_entering {
        "Grid View Options"
    } else {
        "Adjust Grid Layout"
    };
    let mut open = true;
    let mut confirmed = false;

    egui::Window::new(title)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
        .fixed_size(Vec2::new(430.0, 0.0))
        .open(&mut open)
        .show(ctx, |ui| {
            // Live masonry preview
            draw_masonry_preview(ui, dialogs.draft_grid_cols, dialogs.draft_grid_spacing);
            ui.add_space(10.0);

            ui.label(
                RichText::new(format!(
                    "Images / icons side by side: {}",
                    dialogs.draft_grid_cols
                ))
                .strong(),
            );
            ui.horizontal_wrapped(|ui| {
                for count in GridViewConfig::MIN_COLUMNS..=GridViewConfig::MAX_COLUMNS {
                    let selected = dialogs.draft_grid_cols == count;
                    if ui
                        .selectable_label(selected, RichText::new(format!(" {} ", count)))
                        .clicked()
                    {
                        dialogs.draft_grid_cols = count;
                    }
                }
            });

            ui.add_space(8.0);
            ui.label(
                RichText::new(format!(
                    "Margin between items: {} px",
                    dialogs.draft_grid_spacing
                ))
                .strong(),
            );
            ui.horizontal_wrapped(|ui| {
                for preset in [0u32, 4, 8, 12, 16, 24] {
                    let label = if preset == 0 {
                        "None".to_string()
                    } else {
                        format!("{} px", preset)
                    };
                    if ui
                        .selectable_label(dialogs.draft_grid_spacing == preset, label)
                        .clicked()
                    {
                        dialogs.draft_grid_spacing = preset;
                    }
                }
            });
            ui.add(
                egui::Slider::new(
                    &mut dialogs.draft_grid_spacing,
                    GridViewConfig::MIN_SPACING_PX..=GridViewConfig::MAX_SPACING_PX,
                )
                .suffix(" px"),
            );

            ui.add_space(6.0);
            ui.checkbox(
                &mut dialogs.draft_grid_labels,
                "Show file names beneath tiles",
            );
            ui.checkbox(
                &mut dialogs.draft_grid_fullscreen,
                "Full screen mode (hide sidebar & chrome for edge-to-edge viewing)",
            );

            ui.add_space(10.0);
            ui.separator();
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let btn_label = if dialogs.grid_config_entering {
                    "Open Grid View"
                } else {
                    "Apply"
                };
                if ui
                    .add(
                        Btn::primary(btn_label),
                    )
                    .clicked()
                {
                    confirmed = true;
                }
                if ui.button("Cancel").clicked() {
                    dialogs.show_grid_config = false;
                }
            });
        });

    if !open {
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

fn draw_masonry_preview(ui: &mut egui::Ui, columns: usize, spacing_px: u32) {
    let cols = columns.clamp(1, 8);
    let desired = Vec2::new(ui.available_width(), 92.0);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, CornerRadius::same(10), ui.visuals().faint_bg_color);
    let inner = rect.shrink(8.0);
    let gap = (spacing_px as f32) * 0.45;
    let total_gap = gap * (cols.saturating_sub(1) as f32);
    let col_w = ((inner.width() - total_gap) / cols as f32).max(8.0);
    let corner = if spacing_px == 0 {
        CornerRadius::ZERO
    } else {
        CornerRadius::same(5)
    };

    for c in 0..cols {
        let x = inner.left() + (c as f32) * (col_w + gap);
        let top_h = if c % 2 == 0 { 44.0 } else { 28.0 };
        let bot_h = (inner.height() - top_h - gap).max(12.0);
        let top_rect = egui::Rect::from_min_size(egui::pos2(x, inner.top()), Vec2::new(col_w, top_h));
        let bot_rect = egui::Rect::from_min_size(
            egui::pos2(x, inner.top() + top_h + gap),
            Vec2::new(col_w, bot_h),
        );
        painter.rect_filled(
            top_rect,
            corner,
            ThemePalette::of(ui).icon_folder,
        );
        painter.rect_filled(
            bot_rect,
            corner,
            ThemePalette::of(ui).control_strong,
        );
    }
}

pub fn render_media_cache_modal(
    ctx: &egui::Context,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
) {
    if !dialogs.show_media_cache {
        return;
    }
    let mut open = true;
    let mut save_clicked = false;
    let mut sync_clicked = false;
    let mut clear_clicked = false;
    let folder_label = format!("{}:/{}", state.current_remote, state.current_path);
    let status_snap: Option<FolderCacheStatus> = state.folder_cache_status.clone();

    egui::Window::new("Folder Media Cache (.img)")
        .collapsible(false)
        .resizable(true)
        .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
        .min_width(530.0)
        .default_size(Vec2::new(545.0, 600.0))
        .open(&mut open)
        .show(ctx, |ui| {
            egui::ScrollArea::vertical().max_height(535.0).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.checkbox(
                        &mut dialogs.draft_media_cache.enabled,
                        RichText::new("Enable per-folder .img media caching").strong(),
                    );
                });
                ui.label(
                    RichText::new("Keeps your original folder & files completely untouched, and creates a hidden .img subfolder with compressed copies for fast previews.")
                        .small()
                        .color(ThemePalette::of(ui).text_muted),
                );
                ui.checkbox(
                    &mut dialogs.draft_media_cache.background_crawl_enabled,
                    "Continue caching visited folders & subfolders in background (open folder prioritized)",
                );
                let bg = &state.background_cache_status;
                if bg.is_running || bg.completed_folders > 0 {
                    ui.label(
                        RichText::new(if bg.is_running {
                            let target = if bg.active_path.is_empty() {
                                format!("{}:/", bg.active_remote)
                            } else {
                                format!("{}:/{}", bg.active_remote, bg.active_path)
                            };
                            format!(
                                "Background queue: {} ({} folder(s) queued, {} done)",
                                target, bg.queued_folders, bg.completed_folders
                            )
                        } else {
                            format!(
                                "Background queue idle • {} folder(s) completed this session",
                                bg.completed_folders
                            )
                        })
                        .small()
                        .color(ThemePalette::of(ui).accent_primary),
                    );
                }

                if let Some(status) = &status_snap {
                    if status.cached_item_count > 0 || status.read_only_skipped {
                        ui.add_space(6.0);
                        egui::Frame::new()
                            .fill(ui.visuals().faint_bg_color)
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(8.0)
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(format!("Current folder: {}", folder_label))
                                        .small()
                                        .strong(),
                                );
                                if status.read_only_skipped {
                                    ui.label(
                                        RichText::new("Remote appears read-only — .img creation was skipped.")
                                            .small()
                                            .color(ThemePalette::of(ui).accent_danger),
                                    );
                                } else {
                                    ui.label(
                                        RichText::new(format!(
                                            "{} cached • Originals untouched ({}) + {} in .img/ • Saves ~{}/view",
                                            status.cached_item_count,
                                            format_bytes(status.total_original_bytes),
                                            format_bytes(status.total_cached_bytes),
                                            format_bytes(status.saved_bytes())
                                        ))
                                        .small()
                                        .color(ThemePalette::of(ui).accent_teal),
                                    );
                                }
                            });
                    }
                }

                ui.add_space(8.0);
                ui.separator();
                ui.label(RichText::new("Image Compression").strong());
                ui.horizontal_wrapped(|ui| {
                    for algo in ImageCompressionAlgorithm::ALL {
                        if ui
                            .selectable_label(
                                dialogs.draft_media_cache.image_algorithm == algo,
                                algo.display_name(),
                            )
                            .clicked()
                        {
                            dialogs.draft_media_cache.image_algorithm = algo;
                        }
                    }
                });

                if !dialogs.draft_media_cache.image_algorithm.is_lossless() {
                    ui.horizontal(|ui| {
                        ui.label("Image quality:");
                        ui.add(
                            egui::Slider::new(
                                &mut dialogs.draft_media_cache.image_quality_percent,
                                MediaCacheConfig::MIN_QUALITY_PERCENT
                                    ..=MediaCacheConfig::MAX_QUALITY_PERCENT,
                            )
                            .suffix("%"),
                        );
                    });
                }

                ui.horizontal_wrapped(|ui| {
                    ui.label("Max dimension:");
                    for (dim, label) in [
                        (720u32, "720px"),
                        (1080, "1080px"),
                        (1440, "1440px"),
                        (2160, "4K"),
                        (0, "Original"),
                    ] {
                        if ui
                            .selectable_label(
                                dialogs.draft_media_cache.image_max_dimension_px == dim,
                                label,
                            )
                            .clicked()
                        {
                            dialogs.draft_media_cache.image_max_dimension_px = dim;
                        }
                    }
                });

                ui.add_space(8.0);
                ui.separator();
                ui.label(RichText::new("Video Compression").strong());
                ui.horizontal_wrapped(|ui| {
                    for algo in VideoCompressionAlgorithm::ALL {
                        if ui
                            .selectable_label(
                                dialogs.draft_media_cache.video_algorithm == algo,
                                algo.display_name(),
                            )
                            .clicked()
                        {
                            dialogs.draft_media_cache.video_algorithm = algo;
                        }
                    }
                });

                if dialogs.draft_media_cache.video_algorithm.transcodes_full_video() {
                    ui.horizontal(|ui| {
                        ui.label("Video quality / bitrate:");
                        ui.add(
                            egui::Slider::new(
                                &mut dialogs.draft_media_cache.video_quality_percent,
                                MediaCacheConfig::MIN_QUALITY_PERCENT
                                    ..=MediaCacheConfig::MAX_QUALITY_PERCENT,
                            )
                            .suffix("%"),
                        );
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Max video width:");
                        for (w, label) in [(480u32, "480p"), (720, "720p"), (1080, "1080p")] {
                            if ui
                                .selectable_label(
                                    dialogs.draft_media_cache.video_max_width_px == w,
                                    label,
                                )
                                .clicked()
                            {
                                dialogs.draft_media_cache.video_max_width_px = w;
                            }
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Max source size to transcode:");
                        for (mb, label) in [
                            (25u32, "25 MB"),
                            (50, "50 MB"),
                            (100, "100 MB"),
                            (250, "250 MB"),
                            (0, "No limit"),
                        ] {
                            if ui
                                .selectable_label(
                                    dialogs.draft_media_cache.max_video_source_size_mb == mb,
                                    label,
                                )
                                .clicked()
                            {
                                dialogs.draft_media_cache.max_video_source_size_mb = mb;
                            }
                        }
                    });
                    ui.label(
                        RichText::new("Larger videos automatically fall back to fast range-streamed poster thumbnails (no full download).")
                            .small()
                            .color(ThemePalette::of(ui).text_muted),
                    );
                }

                ui.add_space(8.0);
                ui.separator();
                ui.checkbox(
                    &mut dialogs.draft_media_cache.prefer_cached_when_opening,
                    "Prefer cached .img version when opening (full original always available in menu)",
                );
                ui.checkbox(
                    &mut dialogs.draft_media_cache.show_hidden_cache_folders,
                    "Show hidden .img folders in explorer",
                );

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Sync Folder Now").clicked() {
                        sync_clicked = true;
                    }
                    if ui
                        .button(RichText::new("Clear .img in This Folder").color(ThemePalette::of(ui).accent_danger))
                        .clicked()
                    {
                        clear_clicked = true;
                    }
                });
            });

            ui.separator();
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add(
                        Btn::primary("Save"),
                    )
                    .clicked()
                {
                    save_clicked = true;
                }
                if ui.button("Cancel").clicked() {
                    dialogs.show_media_cache = false;
                }
            });
        });

    if !open {
        dialogs.show_media_cache = false;
    }
    if sync_clicked {
        let was_enabled = state.media_cache_config.enabled;
        let mut cfg = dialogs.draft_media_cache.clone();
        cfg.enabled = true;
        state.update_media_cache_config(cfg);
        if was_enabled {
            state.sync_current_folder_cache_now();
        }
        dialogs.show_media_cache = false;
    } else if clear_clicked {
        state.clear_current_folder_cache();
        dialogs.show_media_cache = false;
    } else if save_clicked {
        state.update_media_cache_config(dialogs.draft_media_cache.clone());
        dialogs.show_media_cache = false;
    }
}

pub fn render_open_with_modal(
    ctx: &egui::Context,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
) {
    let Some(pending) = state.pending_open_with.clone() else {
        return;
    };
    let mut open = true;
    let mut launch_app: Option<Option<String>> = None;

    egui::Window::new(format!("Open \"{}\" with…", pending.display_name))
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
        .fixed_size(Vec2::new(430.0, 0.0))
        .open(&mut open)
        .show(ctx, |ui| {
            if let Some(current_default) = state.default_apps_by_ext.get(&pending.extension) {
                ui.label(
                    RichText::new(format!(
                        "Current default for .{}: {}",
                        pending.extension, current_default
                    ))
                    .small()
                    .color(ThemePalette::of(ui).accent_teal),
                );
            }

            ui.label("Choose an installed app or enter a custom executable:");
            let suggested = discover_suggested_apps(pending.is_stream);
            if !suggested.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    for (label, bin) in suggested {
                        if ui.button(label).clicked() {
                            dialogs.open_with_custom_cmd = bin.to_string();
                        }
                    }
                });
            }

            ui.horizontal(|ui| {
                ui.text_edit_singleline(&mut dialogs.open_with_custom_cmd);
                if ui.button("Browse…").clicked() {
                    if let Some(path) = rfd::FileDialog::new().pick_file() {
                        dialogs.open_with_custom_cmd = path.to_string_lossy().into_owned();
                    }
                }
            });

            if !pending.extension.is_empty() {
                ui.checkbox(
                    &mut dialogs.open_with_always,
                    format!("Always use this app for .{} files", pending.extension),
                );
            }

            ui.add_space(6.0);
            ui.separator();
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .button(RichText::new("Open").color(ThemePalette::of(ui).accent_primary).strong())
                    .clicked()
                {
                    let cmd = dialogs.open_with_custom_cmd.trim().to_string();
                    launch_app = Some(if cmd.is_empty() { None } else { Some(cmd) });
                }
                if ui.button("Use System Default").clicked() {
                    launch_app = Some(None);
                }
                if ui.button("Cancel").clicked() {
                    state.pending_open_with = None;
                }
            });
        });

    if !open {
        state.pending_open_with = None;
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
    let mut open = true;
    let mut trigger_upload = false;
    let mut navigate_to: Option<String> = None;

    let all_selected = !state.local_picker_entries.is_empty()
        && state
            .local_picker_entries
            .iter()
            .all(|e| state.local_picker_selected.contains_key(&e.path));

    egui::Window::new("Upload from Device (Select All)")
        .collapsible(false)
        .resizable(true)
        .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
        .default_size(Vec2::new(500.0, 440.0))
        .open(&mut open)
        .show(ctx, |ui| {
            ui.label(
                RichText::new(format!(
                    "Destination: {}:/{}",
                    state.current_remote, state.current_path
                ))
                .small()
                .color(ThemePalette::of(ui).text_muted),
            );

            ui.horizontal(|ui| {
                if !state.local_picker_path.is_empty() && ui.button("< Up").clicked() {
                    navigate_to = Some(parent_path(&state.local_picker_path));
                }
                let loc = if state.local_picker_path.is_empty() {
                    "/local".to_string()
                } else {
                    format!("/{}", state.local_picker_path)
                };
                ui.label(RichText::new(loc).monospace().small());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let toggle_label = if all_selected {
                        "Deselect All"
                    } else {
                        "Select All"
                    };
                    if ui
                        .add_enabled(
                            !state.local_picker_entries.is_empty(),
                            egui::Button::new(toggle_label),
                        )
                        .clicked()
                    {
                        if all_selected {
                            for e in &state.local_picker_entries {
                                state.local_picker_selected.remove(&e.path);
                            }
                        } else {
                            for e in &state.local_picker_entries {
                                state
                                    .local_picker_selected
                                    .insert(e.path.clone(), e.clone());
                            }
                        }
                    }
                });
            });

            if state.local_picker_loading {
                ui.spinner();
            }
            if let Some(err) = &state.local_picker_error {
                ui.label(RichText::new(err).color(ThemePalette::of(ui).accent_danger).small());
            }

            ui.separator();
            egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                let list = state.local_picker_entries.clone();
                for entry in list {
                    let mut checked = state.local_picker_selected.contains_key(&entry.path);
                    ui.horizontal(|ui| {
                        if ui.checkbox(&mut checked, "").changed() {
                            if checked {
                                state
                                    .local_picker_selected
                                    .insert(entry.path.clone(), entry.clone());
                            } else {
                                state.local_picker_selected.remove(&entry.path);
                            }
                        }
                        let icon = icons::icon_for_entry(&entry, &ThemePalette::of(ui)).0;
                        let resp = ui.selectable_label(false, format!("{} {}", icon, entry.name));
                        if resp.clicked() {
                            if entry.is_dir {
                                navigate_to = Some(entry.path.clone());
                            } else if checked {
                                state.local_picker_selected.remove(&entry.path);
                            } else {
                                state
                                    .local_picker_selected
                                    .insert(entry.path.clone(), entry.clone());
                            }
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let meta = if entry.is_dir {
                                "Folder".to_string()
                            } else {
                                format_bytes(entry.size)
                            };
                            ui.label(RichText::new(meta).small().color(ThemePalette::of(ui).text_muted));
                        });
                    });
                }
            });

            ui.separator();
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let count = state.local_picker_selected.len();
                if ui
                    .add_enabled(
                        count > 0,
                        egui::Button::new(
                            RichText::new(format!("Upload ({})", count))
                                .color(ThemePalette::of(ui).accent_primary)
                                .strong(),
                        ),
                    )
                    .clicked()
                {
                    trigger_upload = true;
                }
                if count > 0 && ui.button("Clear").clicked() {
                    state.local_picker_selected.clear();
                }
                if ui.button("Cancel").clicked() {
                    dialogs.show_local_upload_picker = false;
                }
            });
        });

    if !open {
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

pub fn render_simple_explorer_modals(
    ctx: &egui::Context,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
) {
    // New Folder
    if dialogs.show_new_folder {
        let mut open = true;
        let mut confirm = false;
        egui::Window::new("New Folder")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label("Folder name:");
                let resp = ui.text_edit_singleline(&mut dialogs.new_folder_name);
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    confirm = true;
                }
                ui.add_space(6.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add_enabled(
                            !dialogs.new_folder_name.trim().is_empty(),
                            egui::Button::new("Create"),
                        )
                        .clicked()
                    {
                        confirm = true;
                    }
                    if ui.button("Cancel").clicked() {
                        dialogs.show_new_folder = false;
                    }
                });
            });
        if !open {
            dialogs.show_new_folder = false;
        }
        if confirm && !dialogs.new_folder_name.trim().is_empty() {
            let name = dialogs.new_folder_name.clone();
            dialogs.new_folder_name.clear();
            dialogs.show_new_folder = false;
            state.create_folder(&name);
        }
    }

    // New File / Note
    if dialogs.show_new_file {
        let mut open = true;
        let mut confirm = false;
        egui::Window::new("New File / Note")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label("File name (e.g. notes.md):");
                let resp = ui.text_edit_singleline(&mut dialogs.new_file_name);
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    confirm = true;
                }
                ui.add_space(6.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add_enabled(
                            !dialogs.new_file_name.trim().is_empty(),
                            egui::Button::new("Create & Edit"),
                        )
                        .clicked()
                    {
                        confirm = true;
                    }
                    if ui.button("Cancel").clicked() {
                        dialogs.show_new_file = false;
                    }
                });
            });
        if !open {
            dialogs.show_new_file = false;
        }
        if confirm && !dialogs.new_file_name.trim().is_empty() {
            let name = dialogs.new_file_name.clone();
            dialogs.show_new_file = false;
            state.create_new_text_file(&name);
        }
    }

    // Rename
    if let Some(target) = dialogs.rename_target.clone() {
        let mut open = true;
        let mut confirm = false;
        egui::Window::new("Rename")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(format!("Rename \"{}\":", target.name));
                let resp = ui.text_edit_singleline(&mut dialogs.rename_value);
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    confirm = true;
                }
                ui.add_space(6.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add_enabled(
                            !dialogs.rename_value.trim().is_empty(),
                            egui::Button::new("Rename"),
                        )
                        .clicked()
                    {
                        confirm = true;
                    }
                    if ui.button("Cancel").clicked() {
                        dialogs.rename_target = None;
                    }
                });
            });
        if !open {
            dialogs.rename_target = None;
        }
        if confirm && !dialogs.rename_value.trim().is_empty() {
            let new_name = dialogs.rename_value.clone();
            dialogs.rename_target = None;
            state.rename_entry(target, &new_name);
        }
    }

    // Delete confirmation
    if let Some(targets) = dialogs.delete_targets.clone() {
        let mut open = true;
        let mut confirm = false;
        egui::Window::new(format!("Delete {} item(s)?", targets.len()))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(format!(
                        "This permanently deletes the selected item(s) from {}:",
                        state.current_remote
                    ))
                    .color(ThemePalette::of(ui).accent_amber),
                );
                for item in targets.iter().take(5) {
                    ui.label(format!("• {}", item.name));
                }
                if targets.len() > 5 {
                    ui.label(format!("…and {} more", targets.len() - 5));
                }
                ui.add_space(8.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .button(RichText::new("Delete").color(ThemePalette::of(ui).accent_danger).strong())
                        .clicked()
                    {
                        confirm = true;
                    }
                    if ui.button("Cancel").clicked() {
                        dialogs.delete_targets = None;
                    }
                });
            });
        if !open {
            dialogs.delete_targets = None;
        }
        if confirm {
            dialogs.delete_targets = None;
            state.delete_entries(targets);
        }
    }

    // Exported text modal (rclone.conf or PQ vault)
    if let Some(exported) = state.exported_text_modal.clone() {
        let mut open = true;
        egui::Window::new(format!("Exported: {}", exported.title))
            .collapsible(false)
            .resizable(true)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .default_size(Vec2::new(560.0, 400.0))
            .open(&mut open)
            .show(ctx, |ui| {
                let mut text = exported.content.clone();
                egui::ScrollArea::vertical().max_height(310.0).show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut text)
                            .font(egui::TextStyle::Monospace)
                            .desired_width(f32::INFINITY)
                            .desired_rows(14),
                    );
                });
                ui.separator();
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Close").clicked() {
                        state.exported_text_modal = None;
                    }
                    if ui.button("Save to File…").clicked() {
                        let suggested = if exported.title.contains("pqrclone") {
                            "backup.pqrclone"
                        } else {
                            "rclone.conf"
                        };
                        if let Some(path) = rfd::FileDialog::new()
                            .set_file_name(suggested)
                            .save_file()
                        {
                            match std::fs::write(&path, &exported.content) {
                                Ok(()) => {
                                    state.status_message =
                                        Some(format!("Saved to {}", path.display()));
                                }
                                Err(err) => {
                                    state.error_message = Some(err.to_string());
                                }
                            }
                        }
                    }
                    if ui
                        .button(RichText::new("Copy to Clipboard").color(ThemePalette::of(ui).accent_primary))
                        .clicked()
                    {
                        ctx.copy_text(exported.content.clone());
                        state.status_message = Some("Copied to clipboard".to_string());
                    }
                });
            });
        if !open {
            state.exported_text_modal = None;
        }
    }
}
