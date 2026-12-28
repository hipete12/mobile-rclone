use crate::helpers::{
    assign_masonry_columns, breadcrumbs, format_bytes, is_audio_entry, is_image_entry,
    is_text_entry, is_video_entry, join_path, media_cache_dir_path,
};
use crate::models::{ClipboardMode, ExplorerViewMode, FileEntry, OpenStrategy, SortOrder};
use crate::state::DesktopAppState;
use crate::theme::{
    ACCENT_AMBER, ACCENT_DANGER, ACCENT_PRIMARY, ACCENT_TEAL, BG_CARD, BG_SURFACE, BG_SURFACE_ALT,
    BORDER_SUBTLE, TEXT_MUTED, TEXT_PRIMARY,
};
use crate::ui::dialogs::{
    render_grid_config_modal, render_local_upload_picker_modal, render_media_cache_modal,
    render_open_with_modal, render_simple_explorer_modals, ExplorerDialogState,
};
use egui::{Align, Color32, CornerRadius, Layout, RichText, Sense, Stroke, TextureHandle, Vec2};
use std::collections::HashMap;

pub fn render_explorer_screen(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
    textures: &HashMap<String, (TextureHandle, f32)>,
) {
    let in_selection = !state.selected_paths.is_empty();
    let is_grid = state.view_mode == ExplorerViewMode::Grid;
    let is_fullscreen = is_grid && state.is_grid_full_screen;

    // 1. Compact Header Bar (hidden in Fullscreen Grid Mode unless multi-selecting)
    if in_selection {
        render_selection_bar(ui, state, dialogs);
    } else if !is_fullscreen {
        render_compact_top_bar(ui, state, dialogs, is_grid);
    }

    // 2. Slim Subfolder Breadcrumb + Compact Status Banners (hidden in Fullscreen Grid Mode)
    if !is_fullscreen {
        if !state.current_path.is_empty() {
            render_slim_breadcrumbs(ui, state);
        }
        render_explorer_banners(ctx, ui, state, dialogs);
    }

    // 3. Loading indicator
    if state.is_loading_files {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(RichText::new("Loading folder…").small().color(TEXT_MUTED));
        });
    }

    // 4. Main Content Area (List View or Uncropped Masonry Grid View)
    let visible = state.visible_entries();
    if !state.is_loading_files && visible.is_empty() {
        ui.centered_and_justified(|ui| {
            let msg = if state.search_query.trim().is_empty() {
                "Folder is empty"
            } else {
                "No matching files"
            };
            ui.label(RichText::new(msg).color(TEXT_MUTED));
        });
    } else if is_grid {
        render_masonry_grid(ctx, ui, state, dialogs, textures, &visible, is_fullscreen);
    } else {
        render_list_view(ui, state, dialogs, &visible);
    }

    // 5. Minimal translucent floating controls pill when in Fullscreen Grid Mode
    if is_fullscreen && !in_selection {
        egui::Area::new(egui::Id::new("fullscreen_grid_pill"))
            .anchor(egui::Align2::RIGHT_TOP, Vec2::new(-14.0, 14.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(12, 16, 26, 200))
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(20))
                    .inner_margin(egui::Margin::symmetric(8, 4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if !state.current_path.is_empty() && ui.button("< Up").clicked() {
                                state.navigate_up();
                            }
                            if ui.button("⚙ Grid").clicked() {
                                dialogs.open_grid_config(&state.grid_config, true, false);
                            }
                            if ui
                                .button(RichText::new("× Exit Fullscreen").color(ACCENT_PRIMARY))
                                .clicked()
                            {
                                state.set_grid_full_screen(false);
                            }
                        });
                    });
            });
    }

    // 6. Modals
    render_grid_config_modal(ctx, state, dialogs);
    render_media_cache_modal(ctx, state, dialogs);
    render_open_with_modal(ctx, state, dialogs);
    render_local_upload_picker_modal(ctx, state, dialogs);
    render_simple_explorer_modals(ctx, state, dialogs);
}

fn render_selection_bar(
    ui: &mut egui::Ui,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
) {
    egui::Frame::new()
        .fill(Color32::from_rgb(20, 42, 64))
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if ui.button("×").on_hover_text("Clear selection").clicked() {
                    state.clear_selection();
                }
                ui.label(
                    RichText::new(format!("{} selected", state.selected_paths.len())).strong(),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .button(RichText::new("Delete").color(ACCENT_DANGER))
                        .clicked()
                    {
                        let targets = state
                            .entries
                            .iter()
                            .filter(|e| state.selected_paths.contains(&e.path))
                            .cloned()
                            .collect();
                        dialogs.delete_targets = Some(targets);
                    }
                    if ui.button("Cut").clicked() {
                        state.copy_selection_to_clipboard(ClipboardMode::Cut, None);
                    }
                    if ui.button("Copy").clicked() {
                        state.copy_selection_to_clipboard(ClipboardMode::Copy, None);
                    }
                    if ui.button("Select All").clicked() {
                        state.select_all_visible();
                    }
                });
            });
        });
}

fn render_compact_top_bar(
    ui: &mut egui::Ui,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
    is_grid: bool,
) {
    egui::Frame::new()
        .fill(BG_SURFACE)
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if !state.current_path.is_empty()
                    && ui
                        .button("<")
                        .on_hover_text("Parent folder")
                        .clicked()
                {
                    state.navigate_up();
                }

                // Compact clickable remote dropdown right inside the 44px bar
                let current_remote = state.current_remote.clone();
                let remotes_snap = state.remotes.clone();
                egui::ComboBox::from_id_salt("explorer_remote_combo")
                    .selected_text(RichText::new(&current_remote).strong())
                    .width(135.0)
                    .show_ui(ui, |ui| {
                        for r in &remotes_snap {
                            let badge = if r.is_default_local {
                                "💻 "
                            } else if r.is_crypt {
                                "🔒 "
                            } else {
                                "☁ "
                            };
                            if ui
                                .selectable_label(
                                    r.name == current_remote,
                                    format!("{}{}", badge, r.name),
                                )
                                .clicked()
                            {
                                state.open_remote(&r.name, "");
                            }
                        }
                    });

                // Compact inline search filter
                ui.add(
                    egui::TextEdit::singleline(&mut state.search_query)
                        .hint_text("Filter folder…")
                        .desired_width(150.0),
                );
                if !state.search_query.is_empty() && ui.small_button("×").clicked() {
                    state.search_query.clear();
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    // + Create / Upload menu
                    ui.menu_button(
                        RichText::new("+ Add").color(ACCENT_PRIMARY).strong(),
                        |ui| {
                            if ui.button("📝 New Note / Text File").clicked() {
                                dialogs.new_file_name = "note.md".to_string();
                                dialogs.show_new_file = true;
                                ui.close_menu();
                            }
                            if ui.button("📁 New Folder").clicked() {
                                dialogs.new_folder_name.clear();
                                dialogs.show_new_folder = true;
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui.button("✓ Upload from Device (Select All)").clicked() {
                                state.local_picker_selected.clear();
                                state.load_local_picker_dir("");
                                dialogs.show_local_upload_picker = true;
                                ui.close_menu();
                            }
                            if ui.button("+ Upload Files (System Picker)").clicked() {
                                ui.close_menu();
                                if let Some(files) = rfd::FileDialog::new().pick_files() {
                                    state.upload_host_paths(files);
                                }
                            }
                            if ui.button("📁 Upload Folder (Recursive)").clicked() {
                                ui.close_menu();
                                if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                                    state.upload_host_paths(vec![folder]);
                                }
                            }
                        },
                    );

                    // Sort + Refresh menu
                    ui.menu_button("Sort", |ui| {
                        if ui.button("Refresh Folder").clicked() {
                            state.refresh_current_directory();
                            ui.close_menu();
                        }
                        ui.separator();
                        for order in SortOrder::ALL {
                            if ui
                                .selectable_label(state.sort_order == order, order.label())
                                .clicked()
                            {
                                state.sort_order = order;
                                ui.close_menu();
                            }
                        }
                    });

                    // .img Media Cache Settings button
                    let cache_label = if state.media_cache_config.enabled {
                        RichText::new("• .img Cache").color(ACCENT_TEAL).strong()
                    } else {
                        RichText::new(".img Cache").color(TEXT_MUTED)
                    };
                    if ui
                        .button(cache_label)
                        .on_hover_text("Configure per-folder .img image & video compression cache")
                        .clicked()
                    {
                        dialogs.open_media_cache(&state.media_cache_config);
                    }

                    // Grid / List / Fullscreen controls
                    if is_grid {
                        if ui
                            .button("⛶")
                            .on_hover_text("Fullscreen grid (F11)")
                            .clicked()
                        {
                            state.set_grid_full_screen(true);
                        }
                        if ui
                            .button("⚙ Grid")
                            .on_hover_text("Adjust columns, margins, and labels")
                            .clicked()
                        {
                            dialogs.open_grid_config(
                                &state.grid_config,
                                state.is_grid_full_screen,
                                false,
                            );
                        }
                        if ui
                            .button("☰ List")
                            .on_hover_text("Switch back to list view")
                            .clicked()
                        {
                            state.exit_grid_view();
                        }
                    } else if ui
                        .button("Grid")
                        .on_hover_text("Configure and open uncropped masonry grid viewer")
                        .clicked()
                    {
                        dialogs.open_grid_config(&state.grid_config, false, true);
                    }
                });
            });
        });
}

fn render_slim_breadcrumbs(ui: &mut egui::Ui, state: &mut DesktopAppState) {
    let crumbs = breadcrumbs(&state.current_remote, &state.current_path);
    let mut nav_target: Option<String> = None;
    egui::Frame::new()
        .fill(BG_SURFACE_ALT)
        .inner_margin(egui::Margin::symmetric(10, 3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                for (idx, (label, path)) in crumbs.iter().enumerate() {
                    if idx > 0 {
                        ui.label(RichText::new("/").small().color(TEXT_MUTED));
                    }
                    let is_last = idx + 1 == crumbs.len();
                    let text = if is_last {
                        RichText::new(label).small().strong().color(ACCENT_PRIMARY)
                    } else {
                        RichText::new(label).small().color(TEXT_MUTED)
                    };
                    if ui.selectable_label(false, text).clicked() {
                        nav_target = Some(path.clone());
                    }
                }
            });
        });
    if let Some(target) = nav_target {
        state.navigate_to(&target);
    }
}

fn render_explorer_banners(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
) {
    // Active HTTP stream banner
    if let Some(stream) = state.active_stream.clone() {
        egui::Frame::new()
            .fill(Color32::from_rgb(20, 48, 60))
            .inner_margin(egui::Margin::symmetric(10, 4))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("🎬 Streaming: {}", stream.file_name))
                            .small()
                            .color(ACCENT_PRIMARY),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("Stop").clicked() {
                            state.stop_active_stream();
                        }
                        if ui.small_button("Copy URL").clicked() {
                            ctx.copy_text(stream.url.clone());
                            state.status_message = Some("Copied stream URL".to_string());
                        }
                    });
                });
            });
    }

    // Persistent cross-remote clipboard banner
    if let Some(cb) = state.clipboard.clone() {
        egui::Frame::new()
            .fill(Color32::from_rgb(46, 36, 20))
            .inner_margin(egui::Margin::symmetric(10, 4))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let verb = if cb.mode == ClipboardMode::Copy {
                        "copy"
                    } else {
                        "move"
                    };
                    ui.label(
                        RichText::new(format!("• {} item(s) ready to {}", cb.items.len(), verb))
                            .small()
                            .color(ACCENT_AMBER),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("×").clicked() {
                            state.clear_clipboard();
                        }
                        if ui
                            .small_button(RichText::new("Paste Here").color(ACCENT_PRIMARY))
                            .clicked()
                        {
                            state.paste_clipboard_here();
                        }
                    });
                });
            });
    }

    // Live .img cache status / progress banner
    if let Some(status) = state.folder_cache_status.clone() {
        if state.media_cache_config.enabled
            && (status.is_syncing || status.cached_item_count > 0 || status.read_only_skipped)
        {
            let bg = if status.read_only_skipped {
                Color32::from_rgb(60, 22, 26)
            } else {
                BG_CARD
            };
            egui::Frame::new()
                .fill(bg)
                .inner_margin(egui::Margin::symmetric(10, 4))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if status.is_syncing {
                            ui.spinner();
                            let file_part = if status.current_file_name.is_empty() {
                                String::new()
                            } else {
                                format!(" • {}", status.current_file_name)
                            };
                            ui.label(
                                RichText::new(format!(
                                    "Caching .img ({}/{}){}",
                                    status.processed_count, status.total_to_process, file_part
                                ))
                                .small(),
                            );
                        } else if status.read_only_skipped {
                            ui.label(
                                RichText::new(".img cache skipped (read-only remote)")
                                    .small()
                                    .color(ACCENT_DANGER),
                            );
                        } else {
                            ui.label(
                                RichText::new(format!(
                                    "• .img cached {} item(s) • saved {}",
                                    status.cached_item_count,
                                    format_bytes(status.saved_bytes())
                                ))
                                .small()
                                .color(ACCENT_TEAL),
                            );
                        }

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if status.is_syncing {
                                if ui.small_button("Stop").clicked() {
                                    state.cancel_current_folder_cache_sync();
                                }
                            } else if ui.small_button("Options").clicked() {
                                dialogs.open_media_cache(&state.media_cache_config);
                            }
                        });
                    });
                });
        }
    }
}

fn render_list_view(
    ui: &mut egui::Ui,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
    visible: &[FileEntry],
) {
    let in_selection = !state.selected_paths.is_empty();
    let media_cache_on = state.media_cache_config.enabled;

    egui::ScrollArea::vertical()
        .id_salt("explorer_list_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.add_space(4.0);
            for entry in visible {
                let is_selected = state.selected_paths.contains(&entry.path);
                let has_cached = media_cache_on
                    && state
                        .current_folder_cache_manifest
                        .entries
                        .get(&entry.name)
                        .is_some_and(|r| !r.cached_file_name.is_empty());

                let row_bg = if is_selected {
                    Color32::from_rgba_unmultiplied(56, 189, 248, 36)
                } else {
                    Color32::TRANSPARENT
                };

                let frame_resp = egui::Frame::new()
                    .fill(row_bg)
                    .inner_margin(egui::Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let mut checked = is_selected;
                            if ui.checkbox(&mut checked, "").changed() {
                                state.toggle_selection(entry);
                            }

                            let (icon, tint) = icon_badge_for(entry);
                            ui.label(RichText::new(icon).color(tint).size(15.0));

                            let name_resp = ui.add(
                                egui::Label::new(
                                    RichText::new(&entry.name)
                                        .strong()
                                        .color(if entry.is_dir {
                                            ACCENT_PRIMARY
                                        } else {
                                            TEXT_PRIMARY
                                        }),
                                )
                                .sense(Sense::click()),
                            );
                            if name_resp.clicked() {
                                if in_selection {
                                    state.toggle_selection(entry);
                                } else {
                                    state.open_file(entry.clone(), None, false, false);
                                }
                            }

                            if has_cached {
                                egui::Frame::new()
                                    .fill(Color32::from_rgba_unmultiplied(16, 185, 129, 36))
                                    .corner_radius(CornerRadius::same(4))
                                    .inner_margin(egui::Margin::symmetric(5, 1))
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new(".img")
                                                .small()
                                                .color(ACCENT_TEAL),
                                        );
                                    });
                            }

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.menu_button("•••", |ui| {
                                    render_entry_action_menu(
                                        ui,
                                        entry,
                                        has_cached,
                                        state,
                                        dialogs,
                                    );
                                });
                                let meta = if entry.is_dir {
                                    "Folder".to_string()
                                } else {
                                    format!("{} • {}", format_bytes(entry.size), entry.mime_type)
                                };
                                ui.label(RichText::new(meta).small().color(TEXT_MUTED));
                            });
                        });
                    });

                frame_resp.response.context_menu(|ui| {
                    render_entry_action_menu(ui, entry, has_cached, state, dialogs);
                });

                ui.separator();
            }
            ui.add_space(24.0);
        });
}

/// Uncropped Masonry Grid Viewer: preserves every image and video poster's full natural
/// aspect ratio across N configurable columns separated by exact `spacing_px` margins.
fn render_masonry_grid(
    _ctx: &egui::Context,
    ui: &mut egui::Ui,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
    textures: &HashMap<String, (TextureHandle, f32)>,
    visible: &[FileEntry],
    is_fullscreen: bool,
) {
    let cfg = state.grid_config.clone();
    let cols = cfg.columns.clamp(1, 8);
    let spacing = cfg.spacing_px as f32;
    let target_px: u32 = match cols {
        1 => 1280,
        2 => 720,
        3 => 520,
        4 => 380,
        _ => 280,
    };

    let remote = state.current_remote.clone();
    let current_path = state.current_path.clone();
    let media_cache_on = state.media_cache_config.enabled;
    let in_selection = !state.selected_paths.is_empty();

    // First pass: queue thumbnail loads & estimate exact tile heights for shortest-column masonry balancing.
    let mut tile_keys: Vec<Option<String>> = Vec::with_capacity(visible.len());
    let mut tile_cached_flags: Vec<bool> = Vec::with_capacity(visible.len());
    let mut tile_aspects: Vec<f32> = Vec::with_capacity(visible.len());

    let avail_w = (ui.available_width() - spacing * 2.0 - 10.0).max(120.0);
    let total_gap = spacing * (cols.saturating_sub(1) as f32);
    let col_w = ((avail_w - total_gap) / cols as f32).max(64.0);
    let label_h = if cfg.show_labels {
        if cols <= 3 { 38.0 } else { 24.0 }
    } else {
        0.0
    };

    for entry in visible {
        let cached_rec = if media_cache_on {
            state.current_folder_cache_manifest.entries.get(&entry.name)
        } else {
            None
        };
        let cached_thumb_path = cached_rec
            .map(|r| r.preferred_thumbnail_file_name())
            .filter(|s| !s.is_empty())
            .map(|thumb| join_path(&media_cache_dir_path(&current_path), thumb));
        let has_cached = cached_rec.is_some_and(|r| !r.cached_file_name.is_empty());
        tile_cached_flags.push(has_cached);

        let can_load = is_image_entry(entry)
            || (is_video_entry(entry) && cached_thumb_path.is_some());
        if can_load {
            let key = state.request_thumbnail(
                &remote,
                entry,
                target_px,
                cached_thumb_path.as_deref(),
            );
            let aspect = textures
                .get(&key)
                .map(|(_, ar)| *ar)
                .or_else(|| {
                    state
                        .decoded_thumbs
                        .get(&key)
                        .and_then(|o| o.as_ref())
                        .map(|t| t.aspect_ratio())
                })
                .unwrap_or(1.0);
            tile_keys.push(Some(key));
            tile_aspects.push(aspect);
        } else {
            tile_keys.push(None);
            tile_aspects.push(if entry.is_dir { 2.4 } else { 2.0 });
        }
    }

    let est_heights: Vec<f32> = tile_aspects
        .iter()
        .map(|ar| (col_w / ar.max(0.25)) + label_h)
        .collect();
    let buckets = assign_masonry_columns(&est_heights, cols, spacing);

    let corner = if cfg.spacing_px == 0 {
        CornerRadius::ZERO
    } else {
        CornerRadius::same(10)
    };

    egui::ScrollArea::vertical()
        .id_salt("explorer_masonry_grid_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let pad_bottom = if is_fullscreen { spacing } else { 24.0 };
            egui::Frame::new()
                .inner_margin(egui::Margin {
                    left: spacing.round() as i8,
                    right: spacing.round() as i8,
                    top: spacing.round() as i8,
                    bottom: pad_bottom.round() as i8,
                })
                .show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = spacing;
                        for col_indices in &buckets {
                            ui.allocate_ui_with_layout(
                                Vec2::new(col_w, 0.0),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.spacing_mut().item_spacing.y = spacing;
                                    for &idx in col_indices {
                                        let entry = &visible[idx];
                                        let key_opt = &tile_keys[idx];
                                        let has_cached = tile_cached_flags[idx];
                                        let aspect = tile_aspects[idx];
                                        render_masonry_tile(
                                            ui,
                                            entry,
                                            col_w,
                                            aspect,
                                            corner,
                                            key_opt.as_deref(),
                                            has_cached,
                                            in_selection,
                                            textures,
                                            state,
                                            dialogs,
                                        );
                                    }
                                },
                            );
                        }
                    });
                });
        });
}

#[allow(clippy::too_many_arguments)]
fn render_masonry_tile(
    ui: &mut egui::Ui,
    entry: &FileEntry,
    col_w: f32,
    aspect: f32,
    corner: CornerRadius,
    cache_key: Option<&str>,
    has_cached: bool,
    in_selection: bool,
    textures: &HashMap<String, (TextureHandle, f32)>,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
) {
    let is_selected = state.selected_paths.contains(&entry.path);
    let is_video = is_video_entry(entry);
    let cols = state.grid_config.columns;
    let show_labels = state.grid_config.show_labels;
    let media_h = (col_w / aspect.clamp(0.25, 4.0)).max(48.0);

    let border = if is_selected {
        Stroke::new(2.0_f32, ACCENT_PRIMARY)
    } else {
        Stroke::new(1.0_f32, BORDER_SUBTLE)
    };
    let card_fill = if is_selected {
        Color32::from_rgb(20, 46, 68)
    } else {
        BG_CARD
    };

    let card_resp = egui::Frame::new()
        .fill(card_fill)
        .stroke(border)
        .corner_radius(corner)
        .show(ui, |ui| {
            ui.set_width(col_w);
            ui.spacing_mut().item_spacing = Vec2::ZERO;

            // Media / Icon frame
            let (media_rect, media_resp) =
                ui.allocate_exact_size(Vec2::new(col_w, media_h), Sense::click());

            let loaded_tex = cache_key.and_then(|k| textures.get(k));
            let is_loading = cache_key.is_some_and(|k| state.in_flight_thumbs.contains(k));

            if let Some((tex, _)) = loaded_tex {
                // Uncropped full image filling the exact natural-aspect-ratio column rect!
                let painter = ui.painter();
                painter.image(
                    tex.id(),
                    media_rect,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
                // Video Play badge overlay
                if is_video {
                    let radius = if cols >= 6 { 13.0 } else { 18.0 };
                    let c = media_rect.center();
                    painter.circle_filled(c, radius, Color32::from_rgba_unmultiplied(0, 0, 0, 155));
                    let s = if cols >= 6 { 5.0 } else { 7.5 };
                    painter.add(egui::Shape::convex_polygon(
                        vec![
                            egui::pos2(c.x - s * 0.6, c.y - s),
                            egui::pos2(c.x - s * 0.6, c.y + s),
                            egui::pos2(c.x + s * 1.1, c.y),
                        ],
                        Color32::WHITE,
                        Stroke::NONE,
                    ));
                }
            } else {
                // Styled folder / file icon tile
                let bg_tint = if entry.is_dir {
                    Color32::from_rgb(20, 44, 66)
                } else if is_video {
                    Color32::from_rgb(38, 28, 58)
                } else if is_audio_entry(entry) {
                    Color32::from_rgb(20, 50, 44)
                } else {
                    BG_SURFACE_ALT
                };
                let painter = ui.painter();
                painter.rect_filled(media_rect, corner, bg_tint);

                let (icon_str, icon_color) = icon_badge_for(entry);
                let icon_px = if cols <= 2 {
                    44.0
                } else if cols <= 4 {
                    34.0
                } else {
                    24.0
                };
                painter.text(
                    media_rect.center() - Vec2::new(0.0, if !entry.is_dir { 8.0 } else { 0.0 }),
                    egui::Align2::CENTER_CENTER,
                    if is_loading { "⏳" } else { icon_str },
                    egui::FontId::proportional(icon_px),
                    icon_color,
                );

                if !entry.is_dir && cols <= 5 {
                    let ext = entry
                        .name
                        .rsplit('.')
                        .next()
                        .unwrap_or("")
                        .to_ascii_uppercase();
                    if !ext.is_empty() && ext.len() <= 5 && ext != entry.name.to_ascii_uppercase() {
                        painter.text(
                            media_rect.center() + Vec2::new(0.0, icon_px * 0.65),
                            egui::Align2::CENTER_CENTER,
                            ext,
                            egui::FontId::monospace(11.0),
                            TEXT_MUTED,
                        );
                    }
                }
            }

            // Selection highlight scrim & badge
            if is_selected {
                let painter = ui.painter();
                painter.rect_filled(
                    media_rect,
                    corner,
                    Color32::from_rgba_unmultiplied(56, 189, 248, 52),
                );
                let badge_center = media_rect.left_top() + Vec2::new(14.0, 14.0);
                painter.circle_filled(badge_center, 9.0, ACCENT_PRIMARY);
                painter.text(
                    badge_center,
                    egui::Align2::CENTER_CENTER,
                    "✓",
                    egui::FontId::proportional(11.0),
                    Color32::BLACK,
                );
            }

            // Keep folder name visible on bottom bar even when labels are hidden
            if !show_labels && entry.is_dir {
                let strip = egui::Rect::from_min_max(
                    egui::pos2(media_rect.left(), media_rect.bottom() - 22.0),
                    media_rect.right_bottom(),
                );
                let painter = ui.painter();
                painter.rect_filled(strip, CornerRadius::ZERO, Color32::from_rgba_unmultiplied(0, 0, 0, 155));
                painter.text(
                    egui::pos2(strip.left() + 6.0, strip.center().y),
                    egui::Align2::LEFT_CENTER,
                    truncate_label(&entry.name, 18),
                    egui::FontId::proportional(11.5),
                    Color32::WHITE,
                );
            }

            // Click / Ctrl+Click handling
            if media_resp.clicked() {
                let ctrl = ui.input(|i| i.modifiers.command || i.modifiers.shift);
                if ctrl || in_selection {
                    state.toggle_selection(entry);
                } else {
                    state.open_file(entry.clone(), None, false, false);
                }
            }

            media_resp.context_menu(|ui| {
                render_entry_action_menu(ui, entry, has_cached, state, dialogs);
            });

            // Optional label footer
            if show_labels {
                egui::Frame::new()
                    .inner_margin(egui::Margin::symmetric(6, 4))
                    .show(ui, |ui| {
                        ui.set_width((col_w - 12.0).max(20.0));
                        ui.add(
                            egui::Label::new(
                                RichText::new(&entry.name)
                                    .size(if cols >= 5 { 11.0 } else { 12.5 })
                                    .strong(),
                            )
                            .truncate(),
                        );
                        if cols <= 3 {
                            let sub = if entry.is_dir {
                                "Folder".to_string()
                            } else {
                                format_bytes(entry.size)
                            };
                            ui.label(RichText::new(sub).small().color(TEXT_MUTED));
                        }
                    });
            }
        });

    card_resp.response.context_menu(|ui| {
        render_entry_action_menu(ui, entry, has_cached, state, dialogs);
    });
}

fn render_entry_action_menu(
    ui: &mut egui::Ui,
    entry: &FileEntry,
    has_cached: bool,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
) {
    if !entry.is_dir {
        if ui.button("Open").clicked() {
            state.open_file(entry.clone(), None, false, false);
            ui.close_menu();
        }
        if has_cached && ui.button("Open Original (Full Quality)").clicked() {
            state.open_file(entry.clone(), None, false, true);
            ui.close_menu();
        }
        if ui.button("Open with… (Set Always-Use App)").clicked() {
            state.open_file(entry.clone(), None, true, false);
            ui.close_menu();
        }
        if ui.button("Stream via HTTP (VLC / mpv)").clicked() {
            state.open_file(entry.clone(), Some(OpenStrategy::HttpStream), false, false);
            ui.close_menu();
        }
        if ui.button("Edit as Text / Note").clicked() {
            state.open_file(
                entry.clone(),
                Some(OpenStrategy::InAppTextEditor),
                false,
                false,
            );
            ui.close_menu();
        }
        if ui.button("Download As…").clicked() {
            ui.close_menu();
            if let Some(dest) = rfd::FileDialog::new()
                .set_file_name(&entry.name)
                .save_file()
            {
                state.download_entry_to_host_file(entry.clone(), dest);
            }
        }
        ui.separator();
    }
    if ui.button("Select / Deselect").clicked() {
        state.toggle_selection(entry);
        ui.close_menu();
    }
    if ui.button("Copy").clicked() {
        state.copy_selection_to_clipboard(ClipboardMode::Copy, Some(entry.clone()));
        ui.close_menu();
    }
    if ui.button("Cut / Move").clicked() {
        state.copy_selection_to_clipboard(ClipboardMode::Cut, Some(entry.clone()));
        ui.close_menu();
    }
    if ui.button("Rename").clicked() {
        dialogs.rename_value = entry.name.clone();
        dialogs.rename_target = Some(entry.clone());
        ui.close_menu();
    }
    if ui
        .button(RichText::new("Delete").color(ACCENT_DANGER))
        .clicked()
    {
        dialogs.delete_targets = Some(vec![entry.clone()]);
        ui.close_menu();
    }
}

fn icon_badge_for(entry: &FileEntry) -> (&'static str, Color32) {
    if entry.is_dir {
        ("📁", ACCENT_PRIMARY)
    } else if is_video_entry(entry) {
        ("🎬", Color32::from_rgb(192, 132, 252))
    } else if is_audio_entry(entry) {
        ("🎵", ACCENT_TEAL)
    } else if is_image_entry(entry) {
        ("🖼", Color32::from_rgb(251, 191, 36))
    } else if is_text_entry(entry) {
        ("📝", Color32::from_rgb(147, 197, 253))
    } else {
        ("📄", TEXT_MUTED)
    }
}

fn truncate_label(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}
