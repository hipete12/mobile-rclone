use crate::helpers::{
    assign_masonry_columns, breadcrumbs, format_bytes, is_audio_entry, is_image_entry,
    is_text_entry, is_video_entry, join_path, media_cache_dir_path, parent_path,
};
use crate::models::{ClipboardMode, ExplorerViewMode, FileEntry, OpenStrategy, SortOrder};
use crate::state::DesktopAppState;
use crate::theme::{
    ThemePalette, ACCENT_DANGER, ACCENT_PRIMARY, ACCENT_TEAL, BORDER_SUBTLE, TEXT_MUTED,
};
use crate::ui::dialogs::{
    render_grid_config_modal, render_local_upload_picker_modal, render_media_cache_modal,
    render_open_with_modal, render_simple_explorer_modals, ExplorerDialogState,
};
use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Layout, PointerButton, RichText, Sense, Stroke,
    TextureHandle, Vec2,
};
use std::collections::HashMap;

pub fn render_explorer_screen(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
    textures: &HashMap<String, (TextureHandle, f32)>,
) {
    let palette = ThemePalette::for_mode(state.theme_mode);
    let visible = state.visible_entries();

    // 0. File-Explorer Keyboard Shortcuts (Ctrl+C, Ctrl+X, Ctrl+V, Ctrl+Z, Ctrl+A, Enter, Backspace, F2, Delete, F5, Arrows)
    handle_explorer_shortcuts(ctx, state, dialogs, &visible);

    let in_selection = !state.selected_paths.is_empty();
    let is_grid = state.view_mode == ExplorerViewMode::Grid;
    let is_fullscreen = is_grid && state.is_grid_full_screen;

    // Track drop target hovered during active Drag-and-Drop move
    let mut pending_drop_folder: Option<(String, String)> = None; // (folder_path, display_label)

    // 1. Compact Header Bar (stays visible even when items are selected, just like File Explorer!)
    if !is_fullscreen {
        render_compact_top_bar(ui, state, dialogs, is_grid, &mut pending_drop_folder);
    }

    // 2. Slim Subfolder Breadcrumb (also acts as drop targets!) + Compact Status Banners
    if !is_fullscreen {
        if !state.current_path.is_empty() {
            render_slim_breadcrumbs(ui, state, &mut pending_drop_folder);
        }
        render_explorer_banners(ctx, ui, state, dialogs);
    }

    // 2b. Contextual Selection Action Bar pinned to bottom (ZERO layout shift on single-click / double-click!)
    if in_selection && !is_fullscreen {
        egui::TopBottomPanel::bottom("explorer_selection_bottom_bar")
            .frame(egui::Frame::NONE)
            .show_inside(ui, |ui| {
                render_selection_bar(ui, state, dialogs);
            });
    }

    // 4. Loading indicator
    if state.is_loading_files {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(
                RichText::new("Loading folder…")
                    .small()
                    .color(palette.text_muted),
            );
        });
    }

    // 5. Main Content Area (List View or Uncropped Masonry Grid View)
    if !state.is_loading_files && visible.is_empty() {
        let empty_resp = ui.allocate_response(ui.available_size(), Sense::click());
        let msg = if state.search_query.trim().is_empty() {
            "Folder is empty — right-click or press Ctrl+V to paste"
        } else {
            "No matching files"
        };
        ui.painter().text(
            empty_resp.rect.center(),
            Align2::CENTER_CENTER,
            msg,
            FontId::proportional(13.5),
            palette.text_muted,
        );
        if empty_resp.clicked() {
            state.clear_selection();
        }
        empty_resp.context_menu(|ui| {
            render_background_context_menu(ui, state, dialogs);
        });
    } else if is_grid {
        render_masonry_grid(
            ctx,
            ui,
            state,
            dialogs,
            textures,
            &visible,
            is_fullscreen,
            &mut pending_drop_folder,
        );
    } else {
        render_list_view(ui, state, dialogs, textures, &visible, &mut pending_drop_folder);
    }

    // 6. Drag-and-Drop floating pill & drop completion on pointer release
    handle_drag_and_drop_finish(ctx, state, pending_drop_folder);

    // 7. Minimal translucent floating controls pill when in Fullscreen Grid Mode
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

    // 8. Modals
    render_grid_config_modal(ctx, state, dialogs);
    render_media_cache_modal(ctx, state, dialogs);
    render_open_with_modal(ctx, state, dialogs);
    render_local_upload_picker_modal(ctx, state, dialogs);
    render_simple_explorer_modals(ctx, state, dialogs);
}

fn handle_explorer_shortcuts(
    ctx: &egui::Context,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
    visible: &[FileEntry],
) {
    // Do not intercept shortcuts while typing in search/dialogs/text editor or while a modal is open.
    if ctx.wants_keyboard_input()
        || dialogs.any_open()
        || state.pending_open_with.is_some()
        || state.editor_doc.is_some()
    {
        return;
    }

    let mut do_copy = false;
    let mut do_cut = false;
    let mut do_paste = false;
    let mut do_undo = false;
    let mut do_select_all = false;
    let mut do_enter = false;
    let mut do_up_dir = false;
    let mut do_rename = false;
    let mut do_delete = false;
    let mut do_refresh = false;
    let mut arrow_delta: isize = 0;

    ctx.input(|i| {
        let cmd = i.modifiers.command;
        let alt = i.modifiers.alt;

        for ev in &i.events {
            match ev {
                egui::Event::Copy => do_copy = true,
                egui::Event::Cut => do_cut = true,
                egui::Event::Paste(_) => do_paste = true,
                _ => {}
            }
        }
        if cmd && i.key_pressed(egui::Key::C) {
            do_copy = true;
        }
        if cmd && i.key_pressed(egui::Key::X) {
            do_cut = true;
        }
        if cmd && i.key_pressed(egui::Key::V) {
            do_paste = true;
        }
        if cmd && i.key_pressed(egui::Key::Z) {
            do_undo = true;
        }
        if cmd && i.key_pressed(egui::Key::A) {
            do_select_all = true;
        }
        if i.key_pressed(egui::Key::Enter) {
            do_enter = true;
        }
        if i.key_pressed(egui::Key::Backspace) || (alt && i.key_pressed(egui::Key::ArrowUp)) {
            do_up_dir = true;
        }
        if i.key_pressed(egui::Key::F2) {
            do_rename = true;
        }
        if i.key_pressed(egui::Key::Delete) {
            do_delete = true;
        }
        if i.key_pressed(egui::Key::F5) || (cmd && i.key_pressed(egui::Key::R)) {
            do_refresh = true;
        }
        if !alt && i.key_pressed(egui::Key::ArrowDown) {
            arrow_delta = 1;
        } else if !alt && i.key_pressed(egui::Key::ArrowUp) {
            arrow_delta = -1;
        }
    });

    if do_copy {
        state.copy_selection_to_clipboard(ClipboardMode::Copy, None);
    }
    if do_cut {
        state.copy_selection_to_clipboard(ClipboardMode::Cut, None);
    }
    if do_paste {
        state.paste_clipboard_here();
    }
    if do_undo {
        state.undo_last_action();
    }
    if do_select_all {
        state.select_all_visible();
    }
    if do_enter {
        let selected: Vec<FileEntry> = visible
            .iter()
            .filter(|e| state.selected_paths.contains(&e.path))
            .cloned()
            .collect();
        if selected.len() == 1 {
            state.open_file(selected[0].clone(), None, false, false);
        }
    }
    if do_up_dir && !state.current_path.is_empty() {
        state.navigate_up();
    }
    if do_rename {
        let selected: Vec<FileEntry> = visible
            .iter()
            .filter(|e| state.selected_paths.contains(&e.path))
            .cloned()
            .collect();
        if selected.len() == 1 {
            dialogs.rename_value = selected[0].name.clone();
            dialogs.rename_target = Some(selected[0].clone());
        }
    }
    if do_delete && !state.selected_paths.is_empty() {
        let targets: Vec<FileEntry> = visible
            .iter()
            .filter(|e| state.selected_paths.contains(&e.path))
            .cloned()
            .collect();
        if !targets.is_empty() {
            dialogs.delete_targets = Some(targets);
        }
    }
    if do_refresh {
        state.refresh_current_directory();
    }
    if arrow_delta != 0 {
        state.move_selection_by(arrow_delta);
    }
}

fn can_drop_onto_folder(dragged: &[FileEntry], dst_folder: &str) -> bool {
    let clean_dst = dst_folder.trim().trim_matches('/');
    dragged.iter().any(|entry| {
        let clean_src = entry.path.trim().trim_matches('/');
        if entry.is_dir
            && (clean_dst == clean_src || clean_dst.starts_with(&format!("{}/", clean_src)))
        {
            return false;
        }
        join_path(clean_dst, &entry.name) != clean_src
    })
}

fn handle_drag_and_drop_finish(
    ctx: &egui::Context,
    state: &mut DesktopAppState,
    pending_drop_folder: Option<(String, String)>,
) {
    let Some(dragged) = state.dragging_entries.clone() else {
        return;
    };
    let primary_down = ctx.input(|i| i.pointer.primary_down());
    let pointer_pos = ctx.input(|i| i.pointer.interact_pos());

    if primary_down {
        if let Some(pos) = pointer_pos {
            let label = if dragged.len() == 1 {
                format!("Move \"{}\"", truncate_label(&dragged[0].name, 26))
            } else {
                format!("Move {} items", dragged.len())
            };
            let full_text = if let Some((_, ref dst_name)) = pending_drop_folder {
                format!("{}  ->  {}", label, dst_name)
            } else {
                label
            };
            egui::Area::new(egui::Id::new("explorer_drag_ghost"))
                .fixed_pos(pos + Vec2::new(14.0, 14.0))
                .order(egui::Order::Tooltip)
                .interactable(false)
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(Color32::from_rgba_unmultiplied(18, 28, 44, 235))
                        .stroke(Stroke::new(
                            1.5_f32,
                            if pending_drop_folder.is_some() {
                                ACCENT_TEAL
                            } else {
                                ACCENT_PRIMARY
                            },
                        ))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(egui::Margin::symmetric(10, 5))
                        .show(ui, |ui| {
                            ui.label(RichText::new(full_text).small().strong().color(Color32::WHITE));
                        });
                });
        }
    } else {
        // Mouse released: complete drag-and-drop move if over a valid folder/breadcrumb target.
        state.dragging_entries = None;
        if let Some((dst_path, _)) = pending_drop_folder {
            state.move_entries_to_folder(dragged, &dst_path);
        }
    }
}

fn render_selection_bar(
    ui: &mut egui::Ui,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
) {
    let palette = ThemePalette::for_mode(state.theme_mode);
    let selected = state.selected_entries();
    egui::Frame::new()
        .fill(palette.bg_surface)
        .stroke(Stroke::new(1.0_f32, palette.border_subtle))
        .inner_margin(egui::Margin::symmetric(10, 4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if ui.small_button("×").on_hover_text("Clear selection (Esc)").clicked() {
                    state.clear_selection();
                }
                ui.label(
                    RichText::new(format!("{} selected", state.selected_paths.len()))
                        .small()
                        .strong(),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .small_button(RichText::new("Delete").color(palette.accent_danger))
                        .on_hover_text("Delete selected (Del)")
                        .clicked()
                    {
                        if !selected.is_empty() {
                            dialogs.delete_targets = Some(selected.clone());
                        }
                    }
                    if selected.len() == 1
                        && ui
                            .small_button("Rename")
                            .on_hover_text("Rename selected (F2)")
                            .clicked()
                    {
                        dialogs.rename_value = selected[0].name.clone();
                        dialogs.rename_target = Some(selected[0].clone());
                    }
                    if !selected.is_empty()
                        && ui
                            .small_button(
                                RichText::new("Download…")
                                    .color(palette.accent_teal)
                                    .strong(),
                            )
                            .on_hover_text("Download selected files & folders recursively")
                            .clicked()
                    {
                        if let Some(dest_dir) = rfd::FileDialog::new().pick_folder() {
                            state.download_remote_entries_to_dir(selected.clone(), dest_dir);
                        }
                    }
                    if ui
                        .small_button("Cut")
                        .on_hover_text("Cut selected (Ctrl+X)")
                        .clicked()
                    {
                        state.copy_selection_to_clipboard(ClipboardMode::Cut, None);
                    }
                    if ui
                        .small_button("Copy")
                        .on_hover_text("Copy selected (Ctrl+C)")
                        .clicked()
                    {
                        state.copy_selection_to_clipboard(ClipboardMode::Copy, None);
                    }
                    if selected.len() == 1
                        && ui
                            .small_button(
                                RichText::new("Open")
                                    .color(palette.accent_primary)
                                    .strong(),
                            )
                            .on_hover_text("Open selected (Enter / Double-click)")
                            .clicked()
                    {
                        state.open_file(selected[0].clone(), None, false, false);
                    }
                    if ui
                        .small_button("Select All")
                        .on_hover_text("Select all (Ctrl+A)")
                        .clicked()
                    {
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
    pending_drop_folder: &mut Option<(String, String)>,
) {
    let palette = ThemePalette::for_mode(state.theme_mode);
    egui::Frame::new()
        .fill(palette.bg_surface)
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if !state.current_path.is_empty() {
                    let up_resp = ui.button("<").on_hover_text("Parent folder (Backspace)");
                    if up_resp.clicked() {
                        state.navigate_up();
                    }
                    if let Some(dragged) = &state.dragging_entries {
                        let up_path = parent_path(&state.current_path);
                        if up_resp.hovered() && can_drop_onto_folder(dragged, &up_path) {
                            ui.painter().rect_stroke(
                                up_resp.rect,
                                CornerRadius::same(4),
                                Stroke::new(2.0_f32, palette.accent_teal),
                                egui::StrokeKind::Outside,
                            );
                            *pending_drop_folder = Some((
                                up_path,
                                "Parent Folder".to_string(),
                            ));
                        }
                    }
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
                        RichText::new("+ Add").color(palette.accent_primary).strong(),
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
                            if ui.button("📁 Upload Folders… (Recursive)").clicked() {
                                ui.close_menu();
                                if let Some(folders) = rfd::FileDialog::new().pick_folders() {
                                    state.upload_host_paths(folders);
                                }
                            }
                        },
                    );

                    // Sort + Refresh menu
                    ui.menu_button("Sort", |ui| {
                        if ui.button("Refresh Folder (F5)").clicked() {
                            state.refresh_current_directory();
                            ui.close_menu();
                        }
                        if ui
                            .checkbox(
                                &mut state.use_builtin_image_viewer,
                                "Use Built-in Image Viewer",
                            )
                            .changed()
                        {
                            state.persist_settings();
                            ui.close_menu();
                        }
                        if !state.undo_stack.is_empty()
                            && ui.button("Undo Last Action (Ctrl+Z)").clicked()
                        {
                            state.undo_last_action();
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
                        RichText::new("• .img Cache").color(palette.accent_teal).strong()
                    } else {
                        RichText::new(".img Cache").color(palette.text_muted)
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
                        .on_hover_text("Open uncropped masonry grid viewer")
                        .clicked()
                    {
                        state.enter_grid_view(state.grid_config.clone(), false);
                    }
                });
            });
        });
}

fn render_slim_breadcrumbs(
    ui: &mut egui::Ui,
    state: &mut DesktopAppState,
    pending_drop_folder: &mut Option<(String, String)>,
) {
    let palette = ThemePalette::for_mode(state.theme_mode);
    let crumbs = breadcrumbs(&state.current_remote, &state.current_path);
    let mut nav_target: Option<String> = None;
    let dragging = state.dragging_entries.clone();
    egui::Frame::new()
        .fill(palette.bg_surface_alt)
        .inner_margin(egui::Margin::symmetric(10, 3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                for (idx, (label, path)) in crumbs.iter().enumerate() {
                    if idx > 0 {
                        ui.label(RichText::new("/").small().color(palette.text_muted));
                    }
                    let is_last = idx + 1 == crumbs.len();
                    let text = if is_last {
                        RichText::new(label)
                            .small()
                            .strong()
                            .color(palette.accent_primary)
                    } else {
                        RichText::new(label).small().color(palette.text_muted)
                    };
                    let resp = ui.selectable_label(false, text);
                    if resp.clicked() {
                        nav_target = Some(path.clone());
                    }
                    if let Some(ref dragged) = dragging {
                        if !is_last && resp.hovered() && can_drop_onto_folder(dragged, path) {
                            ui.painter().rect_stroke(
                                resp.rect.expand(2.0),
                                CornerRadius::same(4),
                                Stroke::new(1.5_f32, palette.accent_teal),
                                egui::StrokeKind::Outside,
                            );
                            *pending_drop_folder = Some((path.clone(), label.clone()));
                        }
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
    let palette = ThemePalette::for_mode(state.theme_mode);

    // Active or paused/failed bulk transfer batch banner (click or press Details to inspect)
    if let Some(batch) = state
        .batches
        .iter()
        .find(|b| b.status.is_active() || matches!(b.status, crate::models::TransferBatchStatus::Paused | crate::models::TransferBatchStatus::Failed))
        .cloned()
    {
        let bg = if batch.status == crate::models::TransferBatchStatus::Failed {
            palette.danger_banner_bg
        } else {
            palette.bg_card
        };
        let mut clicked_detail = false;
        let resp = egui::Frame::new()
            .fill(bg)
            .stroke(Stroke::new(1.0_f32, palette.border_subtle))
            .inner_margin(egui::Margin::symmetric(10, 5))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let frac = batch.overall_progress();
                    let dir = if batch.direction == crate::models::TransferBatchDirection::Download {
                        "Downloading"
                    } else {
                        "Uploading"
                    };
                    let speed = crate::helpers::format_speed(batch.speed_bytes_per_sec);
                    let speed_part = if speed.is_empty() {
                        String::new()
                    } else {
                        format!(" • {}", speed)
                    };
                    ui.label(
                        RichText::new(format!(
                            "⇄ {} \"{}\" ({}/{} files • {:.0}%{})",
                            dir,
                            batch.title,
                            batch.completed_files,
                            batch.total_files,
                            frac * 100.0,
                            speed_part
                        ))
                        .small()
                        .strong()
                        .color(palette.accent_primary),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("Details ›").clicked() {
                            clicked_detail = true;
                        }
                        if batch.status.is_active() && ui.small_button("Pause").clicked() {
                            state.pause_batch(&batch.id);
                        } else if matches!(
                            batch.status,
                            crate::models::TransferBatchStatus::Paused
                                | crate::models::TransferBatchStatus::Failed
                        ) && ui.small_button("Resume").clicked()
                        {
                            state.resume_batch(&batch.id);
                        }
                    });
                });
            })
            .response;
        if clicked_detail || resp.interact(Sense::click()).clicked() {
            state.open_progress_detail(crate::models::ProgressDetailTarget::Batch(batch.id));
        }
    }

    // Active HTTP stream banner
    if let Some(stream) = state.active_stream.clone() {
        egui::Frame::new()
            .fill(palette.teal_banner_bg)
            .stroke(Stroke::new(1.0_f32, palette.teal_banner_stroke))
            .inner_margin(egui::Margin::symmetric(10, 4))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("🎬 Streaming: {}", stream.file_name))
                            .small()
                            .color(palette.accent_primary),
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
            .fill(palette.amber_banner_bg)
            .stroke(Stroke::new(1.0_f32, palette.amber_banner_stroke))
            .inner_margin(egui::Margin::symmetric(10, 4))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let verb = if cb.mode == ClipboardMode::Copy {
                        "copy"
                    } else {
                        "move"
                    };
                    ui.label(
                        RichText::new(format!(
                            "• {} item(s) ready to {} (Ctrl+V)",
                            cb.items.len(),
                            verb
                        ))
                        .small()
                        .color(palette.accent_amber),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("×").clicked() {
                            state.clear_clipboard();
                        }
                        if ui
                            .small_button(RichText::new("Paste Here").color(palette.accent_primary))
                            .clicked()
                        {
                            state.paste_clipboard_here();
                        }
                    });
                });
            });
    }

    // Live .img cache status / progress banner (open folder prioritized, background crawl when idle)
    let open_syncing = state
        .folder_cache_status
        .as_ref()
        .is_some_and(|s| s.is_syncing);
    if let Some(status) = state.folder_cache_status.clone() {
        if state.media_cache_config.enabled
            && (status.is_syncing || status.cached_item_count > 0 || status.read_only_skipped)
        {
            let bg = if status.read_only_skipped {
                palette.danger_banner_bg
            } else {
                palette.bg_card
            };
            let mut open_detail = false;
            let resp = egui::Frame::new()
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
                                    .color(palette.accent_danger),
                            );
                        } else {
                            let bg_suffix = if state.background_cache_status.is_running {
                                let target = if state.background_cache_status.active_path.is_empty() {
                                    format!("{}:/", state.background_cache_status.active_remote)
                                } else {
                                    format!(
                                        "{}:/{}",
                                        state.background_cache_status.active_remote,
                                        state.background_cache_status.active_path
                                    )
                                };
                                format!(
                                    " • BG caching {} ({} queued)",
                                    target, state.background_cache_status.queued_folders
                                )
                            } else {
                                String::new()
                            };
                            ui.label(
                                RichText::new(format!(
                                    "• .img cached {} item(s) • {} in .img/ (saves ~{}/view){}",
                                    status.cached_item_count,
                                    format_bytes(status.total_cached_bytes),
                                    format_bytes(status.saved_bytes()),
                                    bg_suffix
                                ))
                                .small()
                                .color(palette.accent_teal),
                            );
                        }

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if status.is_syncing {
                                if ui.small_button("Details ›").clicked() {
                                    open_detail = true;
                                }
                                if ui.small_button("Stop").clicked() {
                                    state.cancel_current_folder_cache_sync();
                                }
                            } else {
                                if ui.small_button("Options").clicked() {
                                    dialogs.open_media_cache(&state.media_cache_config);
                                }
                                if ui.small_button("Details ›").clicked() {
                                    open_detail = true;
                                }
                            }
                        });
                    });
                })
                .response;
            if open_detail || resp.interact(Sense::click()).clicked() {
                state.open_progress_detail(crate::models::ProgressDetailTarget::MediaCache);
            }
        }
    }
    if !open_syncing
        && state.media_cache_config.enabled
        && state.background_cache_status.is_running
        && state
            .folder_cache_status
            .as_ref()
            .is_none_or(|s| !s.is_syncing && s.cached_item_count == 0 && !s.read_only_skipped)
    {
        let bg_target = if state.background_cache_status.active_path.is_empty() {
            format!("{}:/", state.background_cache_status.active_remote)
        } else {
            format!(
                "{}:/{}",
                state.background_cache_status.active_remote,
                state.background_cache_status.active_path
            )
        };
        let bg_file_part = if state.background_cache_status.active_file_name.is_empty() {
            String::new()
        } else {
            format!(" • {}", state.background_cache_status.active_file_name)
        };
        let bg_queued = state.background_cache_status.queued_folders;
        let mut open_detail = false;
        let resp = egui::Frame::new()
            .fill(palette.bg_card)
            .inner_margin(egui::Margin::symmetric(10, 4))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(
                        RichText::new(format!(
                            "Background .img: {}{} ({} queued)",
                            bg_target, bg_file_part, bg_queued
                        ))
                        .small()
                        .color(palette.text_muted),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("Details ›").clicked() {
                            open_detail = true;
                        }
                        if ui.small_button("Stop").clicked() {
                            state.cancel_current_folder_cache_sync();
                        }
                    });
                });
            })
            .response;
        if open_detail || resp.interact(Sense::click()).clicked() {
            state.open_progress_detail(crate::models::ProgressDetailTarget::MediaCache);
        }
    }
}

fn handle_entry_pointer_interaction(
    resp: &egui::Response,
    entry: &FileEntry,
    visible: &[FileEntry],
    state: &mut DesktopAppState,
) {
    if resp.double_clicked() {
        state.open_file(entry.clone(), None, false, false);
        return;
    }
    if resp.clicked() {
        let (ctrl, shift) = resp
            .ctx
            .input(|i| (i.modifiers.command, i.modifiers.shift));
        if shift {
            state.select_range_to(visible, &entry.path);
        } else if ctrl {
            state.toggle_selection(entry);
        } else {
            state.select_single(entry);
        }
    }
    if resp.secondary_clicked() && !state.selected_paths.contains(&entry.path) {
        state.select_single(entry);
    }
    if resp.drag_started_by(PointerButton::Primary) {
        if state.selected_paths.contains(&entry.path) && !state.selected_paths.is_empty() {
            state.dragging_entries = Some(state.selected_entries());
        } else {
            state.select_single(entry);
            state.dragging_entries = Some(vec![entry.clone()]);
        }
    }
}

fn render_list_view(
    ui: &mut egui::Ui,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
    textures: &HashMap<String, (TextureHandle, f32)>,
    visible: &[FileEntry],
    pending_drop_folder: &mut Option<(String, String)>,
) {
    let palette = ThemePalette::for_mode(state.theme_mode);
    let pointer_pos = ui.input(|i| i.pointer.interact_pos());
    let remote = state.current_remote.clone();
    let current_path = state.current_path.clone();

    egui::ScrollArea::vertical()
        .id_salt("explorer_list_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.add_space(4.0);
            for entry in visible {
                ui.push_id(&entry.path, |ui| {
                    let is_selected = state.selected_paths.contains(&entry.path);
                    let is_cut = state.is_path_cut(&entry.path);
                    let cached_rec = state.current_folder_cache_manifest.entries.get(&entry.name);
                    let cached_thumb_path = cached_rec
                        .map(|r| r.preferred_thumbnail_file_name())
                        .filter(|s| !s.is_empty())
                        .map(|thumb| join_path(&media_cache_dir_path(&current_path), thumb));
                    let has_cached = cached_rec.is_some_and(|r| !r.cached_file_name.is_empty());

                    let list_thumb_key = if is_image_entry(entry)
                        || (is_video_entry(entry) && cached_thumb_path.is_some())
                    {
                        let (k, ready_or_busy) = state.prepare_thumbnail_key(
                            &remote,
                            entry,
                            64,
                            cached_thumb_path.as_deref(),
                        );
                        if !ready_or_busy && state.in_flight_thumbs.len() < 4 {
                            Some(state.request_thumbnail(
                                &remote,
                                entry,
                                64,
                                cached_thumb_path.as_deref(),
                            ))
                        } else {
                            Some(k)
                        }
                    } else {
                        None
                    };

                    let row_h = 34.0;
                    let avail_w = ui.available_width();
                    let checkbox_w = 26.0;
                    let menu_w = 46.0;
                    let body_w = (avail_w - checkbox_w - menu_w - 20.0).max(120.0);

                    ui.horizontal(|ui| {
                        ui.add_space(6.0);
                        let mut checked = is_selected;
                        if ui.checkbox(&mut checked, "").changed() {
                            state.toggle_selection(entry);
                        }

                        // Full-row interactive hit target (single-click select, double-click open/navigate,
                        // right-click context menu, drag-and-drop move — ZERO dead zones!)
                        let (body_rect, body_resp) = ui.allocate_exact_size(
                            Vec2::new(body_w, row_h),
                            Sense::click_and_drag(),
                        );

                        let is_drop_target = entry.is_dir
                            && state.dragging_entries.as_ref().is_some_and(|dragged| {
                                pointer_pos.is_some_and(|p| body_rect.contains(p))
                                    && can_drop_onto_folder(dragged, &entry.path)
                            });
                        if is_drop_target {
                            *pending_drop_folder =
                                Some((entry.path.clone(), entry.name.clone()));
                        }

                        let painter = ui.painter_at(body_rect);
                        let row_bg = if is_drop_target {
                            palette.teal_banner_bg
                        } else if is_selected {
                            palette.selection_bg
                        } else if body_resp.hovered() {
                            if palette.is_dark {
                                Color32::from_rgba_unmultiplied(148, 163, 184, 20)
                            } else {
                                Color32::from_rgba_unmultiplied(15, 23, 42, 12)
                            }
                        } else {
                            Color32::TRANSPARENT
                        };
                        if row_bg != Color32::TRANSPARENT {
                            painter.rect_filled(body_rect, CornerRadius::same(6), row_bg);
                        }
                        if is_drop_target {
                            painter.rect_stroke(
                                body_rect,
                                CornerRadius::same(6),
                                Stroke::new(1.5_f32, palette.accent_teal),
                                egui::StrokeKind::Inside,
                            );
                        }

                        let dim = |c: Color32| {
                            if is_cut {
                                Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 130)
                            } else {
                                c
                            }
                        };

                        let cy = body_rect.center().y;
                        let thumb_tex = list_thumb_key.as_ref().and_then(|k| textures.get(k));
                        if let Some((tex, tex_ar)) = thumb_tex {
                            let thumb_rect = egui::Rect::from_min_size(
                                egui::pos2(body_rect.left() + 6.0, cy - 12.0),
                                Vec2::splat(24.0),
                            );
                            let uv = if *tex_ar > 1.0 {
                                let h = 0.5 / *tex_ar;
                                egui::Rect::from_min_max(
                                    egui::pos2(0.5 - h, 0.0),
                                    egui::pos2(0.5 + h, 1.0),
                                )
                            } else {
                                let h = 0.5 * *tex_ar;
                                egui::Rect::from_min_max(
                                    egui::pos2(0.0, 0.5 - h),
                                    egui::pos2(1.0, 0.5 + h),
                                )
                            };
                            painter.image(
                                tex.id(),
                                thumb_rect,
                                uv,
                                if is_cut {
                                    Color32::from_rgba_unmultiplied(255, 255, 255, 130)
                                } else {
                                    Color32::WHITE
                                },
                            );
                        } else {
                            let (icon, tint) = icon_badge_for(entry);
                            painter.text(
                                egui::pos2(body_rect.left() + 8.0, cy),
                                Align2::LEFT_CENTER,
                                icon,
                                FontId::proportional(15.0),
                                dim(tint),
                            );
                        }

                        let name_color = dim(if entry.is_dir {
                            palette.accent_primary
                        } else {
                            palette.text_primary
                        });
                        let meta = if entry.is_dir {
                            "Folder".to_string()
                        } else {
                            format!("{} • {}", format_bytes(entry.size), entry.mime_type)
                        };
                        let meta_max_w = (body_rect.width() * 0.42).max(90.0);
                        let meta_galley = single_line_ellipsis_galley(
                            &painter,
                            &meta,
                            FontId::proportional(crate::theme::FONT_ROW_META),
                            dim(palette.text_muted),
                            meta_max_w,
                        );
                        let meta_x = (body_rect.right() - meta_galley.size().x - 10.0)
                            .max(body_rect.left() + 140.0);
                        painter.galley(
                            egui::pos2(meta_x, cy - meta_galley.size().y * 0.5),
                            meta_galley,
                            dim(palette.text_muted),
                        );

                        let badge_reserve = if has_cached { 42.0 } else { 0.0 };
                        let max_name_w = (meta_x - body_rect.left() - 46.0 - badge_reserve).max(40.0);
                        let name_galley = single_line_ellipsis_galley(
                            &painter,
                            &entry.name,
                            FontId::proportional(crate::theme::FONT_ROW_TITLE),
                            name_color,
                            max_name_w,
                        );
                        let name_x = body_rect.left() + 36.0;
                        let name_w = name_galley.size().x;
                        painter.galley(
                            egui::pos2(name_x, cy - name_galley.size().y * 0.5),
                            name_galley,
                            name_color,
                        );

                        if has_cached {
                            let badge_x = (name_x + name_w + 8.0).min(meta_x - 40.0);
                            let badge_rect = egui::Rect::from_min_size(
                                egui::pos2(badge_x, cy - 8.0),
                                Vec2::new(32.0, 16.0),
                            );
                            painter.rect_filled(
                                badge_rect,
                                CornerRadius::same(4),
                                Color32::from_rgba_unmultiplied(16, 185, 129, 36),
                            );
                            painter.text(
                                badge_rect.center(),
                                Align2::CENTER_CENTER,
                                ".img",
                                FontId::proportional(crate::theme::FONT_BADGE),
                                palette.accent_teal,
                            );
                        }

                        handle_entry_pointer_interaction(&body_resp, entry, visible, state);

                        body_resp.context_menu(|ui| {
                            render_entry_action_menu(ui, entry, has_cached, state, dialogs);
                        });

                        // Unique per-row three-dots menu button (isolated inside ui.push_id(&entry.path))
                        ui.menu_button("•••", |ui| {
                            render_entry_action_menu(ui, entry, has_cached, state, dialogs);
                        });
                    });

                    ui.separator();
                });
            }

            // Clickable empty space below rows: single-click clears selection, right-click opens folder menu
            let remaining = ui.available_size();
            let tail_h = remaining.y.max(48.0);
            let tail_resp = ui.allocate_response(Vec2::new(remaining.x.max(100.0), tail_h), Sense::click());
            if tail_resp.clicked() && state.dragging_entries.is_none() {
                state.clear_selection();
            }
            tail_resp.context_menu(|ui| {
                render_background_context_menu(ui, state, dialogs);
            });
        });
}

const MAX_GRID_THUMBS_IN_FLIGHT: usize = 4;

fn partition_grid_indices(entries: &[FileEntry]) -> (Vec<usize>, Vec<usize>) {
    let mut picture_indices = Vec::new();
    let mut other_indices = Vec::new();
    for (idx, entry) in entries.iter().enumerate() {
        if !entry.is_dir && is_image_entry(entry) {
            picture_indices.push(idx);
        } else {
            other_indices.push(idx);
        }
    }
    (picture_indices, other_indices)
}

#[allow(clippy::too_many_arguments)]
fn render_masonry_section(
    ui: &mut egui::Ui,
    section_indices: &[usize],
    visible: &[FileEntry],
    col_w: f32,
    cols: usize,
    spacing: f32,
    label_h: f32,
    corner: CornerRadius,
    tile_keys: &[Option<String>],
    tile_cached_flags: &[bool],
    tile_aspects: &[f32],
    textures: &HashMap<String, (TextureHandle, f32)>,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
    pending_drop_folder: &mut Option<(String, String)>,
) {
    if section_indices.is_empty() {
        return;
    }
    let section_heights: Vec<f32> = section_indices
        .iter()
        .map(|&idx| (col_w / tile_aspects[idx].max(0.25)) + label_h)
        .collect();
    let buckets = assign_masonry_columns(&section_heights, cols, spacing);

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = spacing;
        for col_local_indices in &buckets {
            ui.allocate_ui_with_layout(
                Vec2::new(col_w, 0.0),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.spacing_mut().item_spacing.y = spacing;
                    for &local_i in col_local_indices {
                        let idx = section_indices[local_i];
                        let entry = &visible[idx];
                        let key_opt = &tile_keys[idx];
                        let has_cached = tile_cached_flags[idx];
                        let aspect = tile_aspects[idx];
                        render_masonry_tile(
                            ui,
                            entry,
                            visible,
                            col_w,
                            aspect,
                            corner,
                            key_opt.as_deref(),
                            has_cached,
                            textures,
                            state,
                            dialogs,
                            pending_drop_folder,
                        );
                    }
                },
            );
        }
    });
}

/// Uncropped Masonry Grid Viewer: starts with pictures at the top and works its way down
/// across N configurable columns separated by exact `spacing_px` margins, followed below by
/// any videos, subfolders, and other files. Thumbnails are also loaded progressively from top to bottom.
#[allow(clippy::too_many_arguments)]
fn render_masonry_grid(
    _ctx: &egui::Context,
    ui: &mut egui::Ui,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
    textures: &HashMap<String, (TextureHandle, f32)>,
    visible: &[FileEntry],
    is_fullscreen: bool,
    pending_drop_folder: &mut Option<(String, String)>,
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

    let (picture_indices, other_indices) = partition_grid_indices(visible);

    let mut tile_keys: Vec<Option<String>> = vec![None; visible.len()];
    let mut tile_cached_flags: Vec<bool> = vec![false; visible.len()];
    let mut tile_aspects: Vec<f32> = vec![1.0; visible.len()];
    let mut pending_thumb_requests: Vec<(usize, Option<String>)> = Vec::new();

    let avail_w = (ui.available_width() - spacing * 2.0 - 10.0).max(120.0);
    let total_gap = spacing * (cols.saturating_sub(1) as f32);
    let col_w = ((avail_w - total_gap) / cols as f32).max(64.0);
    let label_h = if cfg.show_labels {
        if cols <= 3 { 38.0 } else { 24.0 }
    } else {
        0.0
    };

    // Prepare metadata & thumbnail keys starting strictly with the top Pictures section,
    // then working down into Videos/Folders/Other items below.
    for &idx in picture_indices.iter().chain(other_indices.iter()) {
        let entry = &visible[idx];
        let cached_rec = state.current_folder_cache_manifest.entries.get(&entry.name);
        let cached_thumb_path = cached_rec
            .map(|r| r.preferred_thumbnail_file_name())
            .filter(|s| !s.is_empty())
            .map(|thumb| join_path(&media_cache_dir_path(&current_path), thumb));
        let has_cached = cached_rec.is_some_and(|r| !r.cached_file_name.is_empty());
        tile_cached_flags[idx] = has_cached;

        let can_load = is_image_entry(entry)
            || (is_video_entry(entry) && cached_thumb_path.is_some());
        if can_load {
            // If this tile has already loaded or started loading a thumbnail for this grid session,
            // keep the locked key so finishing `.img` caching never causes the tile to swap & blink.
            let locked = state.active_grid_thumb_keys.get(&entry.path).cloned().filter(|k| {
                textures.contains_key(k)
                    || state.decoded_thumbs.contains_key(k)
                    || state.in_flight_thumbs.contains(k)
            });
            let (key, ready_or_busy) = if let Some(k) = locked {
                (k, true)
            } else {
                let (k, ready) = state.prepare_thumbnail_key(
                    &remote,
                    entry,
                    target_px,
                    cached_thumb_path.as_deref(),
                );
                if ready {
                    state
                        .active_grid_thumb_keys
                        .insert(entry.path.clone(), k.clone());
                }
                (k, ready)
            };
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
            tile_keys[idx] = Some(key);
            tile_aspects[idx] = aspect;
            if !ready_or_busy {
                pending_thumb_requests.push((idx, cached_thumb_path));
            }
        } else {
            tile_keys[idx] = None;
            tile_aspects[idx] = if entry.is_dir { 2.4 } else { 2.0 };
        }
    }

    // Dispatch uncached thumbnails strictly from top to bottom up to MAX_GRID_THUMBS_IN_FLIGHT
    // so upper-row pictures always render first before lower items compete for I/O.
    for (idx, cached_thumb_path) in pending_thumb_requests {
        if state.in_flight_thumbs.len() >= MAX_GRID_THUMBS_IN_FLIGHT {
            break;
        }
        let entry = &visible[idx];
        let key = state.request_thumbnail(
            &remote,
            entry,
            target_px,
            cached_thumb_path.as_deref(),
        );
        state
            .active_grid_thumb_keys
            .insert(entry.path.clone(), key.clone());
        tile_keys[idx] = Some(key);
    }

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
                    if !picture_indices.is_empty() {
                        render_masonry_section(
                            ui,
                            &picture_indices,
                            visible,
                            col_w,
                            cols,
                            spacing,
                            label_h,
                            corner,
                            &tile_keys,
                            &tile_cached_flags,
                            &tile_aspects,
                            textures,
                            state,
                            dialogs,
                            pending_drop_folder,
                        );
                    }

                    if !picture_indices.is_empty() && !other_indices.is_empty() {
                        ui.add_space((spacing * 1.25).max(8.0));
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Folders & Other Files")
                                    .size(11.5)
                                    .color(ThemePalette::for_mode(state.theme_mode).text_muted),
                            );
                        });
                        ui.add_space((spacing * 0.5).max(4.0));
                    }

                    if !other_indices.is_empty() {
                        render_masonry_section(
                            ui,
                            &other_indices,
                            visible,
                            col_w,
                            cols,
                            spacing,
                            label_h,
                            corner,
                            &tile_keys,
                            &tile_cached_flags,
                            &tile_aspects,
                            textures,
                            state,
                            dialogs,
                            pending_drop_folder,
                        );
                    }
                });
        });
}

#[allow(clippy::too_many_arguments)]
fn render_masonry_tile(
    ui: &mut egui::Ui,
    entry: &FileEntry,
    visible: &[FileEntry],
    col_w: f32,
    aspect: f32,
    corner: CornerRadius,
    cache_key: Option<&str>,
    has_cached: bool,
    textures: &HashMap<String, (TextureHandle, f32)>,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
    pending_drop_folder: &mut Option<(String, String)>,
) {
    let palette = ThemePalette::for_mode(state.theme_mode);
    ui.push_id(&entry.path, |ui| {
        let is_selected = state.selected_paths.contains(&entry.path);
        let is_cut = state.is_path_cut(&entry.path);
        let is_video = is_video_entry(entry);
        let cols = state.grid_config.columns;
        let show_labels = state.grid_config.show_labels;
        let media_h = (col_w / aspect.clamp(0.25, 4.0)).max(48.0);
        let pointer_pos = ui.input(|i| i.pointer.interact_pos());

        let is_drop_target_preview = entry.is_dir
            && state.dragging_entries.as_ref().is_some_and(|dragged| {
                can_drop_onto_folder(dragged, &entry.path)
            });

        let border = if is_selected {
            Stroke::new(2.0_f32, palette.selection_stroke)
        } else {
            Stroke::new(1.0_f32, palette.border_subtle)
        };
        let card_fill = if is_selected {
            palette.selection_bg
        } else {
            palette.bg_card
        };

        let _card_resp = egui::Frame::new()
            .fill(card_fill)
            .stroke(border)
            .corner_radius(corner)
            .show(ui, |ui| {
                ui.set_width(col_w);
                ui.spacing_mut().item_spacing = Vec2::ZERO;

                // Media / Icon frame (supports single-click select, double-click open/navigate, drag to move)
                let (media_rect, media_resp) =
                    ui.allocate_exact_size(Vec2::new(col_w, media_h), Sense::click_and_drag());

                let hovered_drop = is_drop_target_preview
                    && pointer_pos.is_some_and(|p| media_rect.contains(p));
                if hovered_drop {
                    *pending_drop_folder = Some((entry.path.clone(), entry.name.clone()));
                }

                let loaded_tex = cache_key.and_then(|k| textures.get(k));
                let is_loading = cache_key.is_some_and(|k| state.in_flight_thumbs.contains(k));
                let img_tint = if is_cut {
                    Color32::from_rgba_unmultiplied(255, 255, 255, 130)
                } else {
                    Color32::WHITE
                };

                if let Some((tex, _)) = loaded_tex {
                    let painter = ui.painter();
                    painter.image(
                        tex.id(),
                        media_rect,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        img_tint,
                    );
                    if is_video {
                        let radius = if cols >= 6 { 13.0 } else { 18.0 };
                        let c = media_rect.center();
                        painter.circle_filled(
                            c,
                            radius,
                            Color32::from_rgba_unmultiplied(0, 0, 0, 155),
                        );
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
                    let bg_tint = if hovered_drop {
                        palette.teal_banner_bg
                    } else if is_video {
                        if palette.is_dark {
                            Color32::from_rgb(38, 28, 58)
                        } else {
                            Color32::from_rgb(240, 232, 252)
                        }
                    } else if entry.is_dir {
                        if palette.is_dark {
                            Color32::from_rgb(20, 44, 66)
                        } else {
                            Color32::from_rgb(228, 241, 254)
                        }
                    } else if is_audio_entry(entry) {
                        if palette.is_dark {
                            Color32::from_rgb(20, 50, 44)
                        } else {
                            Color32::from_rgb(225, 247, 238)
                        }
                    } else {
                        palette.bg_surface_alt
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
                        media_rect.center()
                            - Vec2::new(0.0, if !entry.is_dir { 8.0 } else { 0.0 }),
                        egui::Align2::CENTER_CENTER,
                        if is_loading { "⏳" } else { icon_str },
                        FontId::proportional(icon_px),
                        icon_color,
                    );

                    if !entry.is_dir && cols <= 5 {
                        let ext = entry
                            .name
                            .rsplit('.')
                            .next()
                            .unwrap_or("")
                            .to_ascii_uppercase();
                        if !ext.is_empty()
                            && ext.len() <= 5
                            && ext != entry.name.to_ascii_uppercase()
                        {
                            painter.text(
                                media_rect.center() + Vec2::new(0.0, icon_px * 0.65),
                                egui::Align2::CENTER_CENTER,
                                ext,
                                FontId::monospace(11.0),
                                palette.text_muted,
                            );
                        }
                    }
                }

                if hovered_drop {
                    ui.painter().rect_stroke(
                        media_rect,
                        corner,
                        Stroke::new(2.5_f32, ACCENT_TEAL),
                        egui::StrokeKind::Inside,
                    );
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
                        FontId::proportional(11.0),
                        Color32::BLACK,
                    );
                }

                // Keep folder name visible on bottom bar even when labels are hidden
                if !show_labels && entry.is_dir {
                    let strip = egui::Rect::from_min_max(
                        egui::pos2(media_rect.left(), media_rect.bottom() - 22.0),
                        media_rect.right_bottom(),
                    );
                    let painter = ui.painter_at(strip);
                    painter.rect_filled(
                        strip,
                        CornerRadius::ZERO,
                        Color32::from_rgba_unmultiplied(0, 0, 0, 155),
                    );
                    let strip_galley = single_line_ellipsis_galley(
                        &painter,
                        &entry.name,
                        FontId::proportional(crate::theme::FONT_ROW_META),
                        Color32::WHITE,
                        (strip.width() - 12.0).max(20.0),
                    );
                    painter.galley(
                        egui::pos2(strip.left() + 6.0, strip.center().y - strip_galley.size().y * 0.5),
                        strip_galley,
                        Color32::WHITE,
                    );
                }

                handle_entry_pointer_interaction(&media_resp, entry, visible, state);

                media_resp.context_menu(|ui| {
                    render_entry_action_menu(ui, entry, has_cached, state, dialogs);
                });

                // Optional label footer (with full-width click/double-click/drag hit target + unique `•••` button)
                if show_labels {
                    egui::Frame::new()
                        .inner_margin(egui::Margin::symmetric(6, 4))
                        .show(ui, |ui| {
                            let footer_w = (col_w - 12.0).max(20.0);
                            ui.set_width(footer_w);
                            let menu_reserve = if cols <= 4 { 38.0 } else { 0.0 };
                            let text_w = (footer_w - menu_reserve).max(20.0);
                            let footer_h = if cols <= 3 { 32.0 } else { 18.0 };
                            ui.horizontal(|ui| {
                                let (text_rect, text_resp) = ui.allocate_exact_size(
                                    Vec2::new(text_w, footer_h),
                                    Sense::click_and_drag(),
                                );
                                let p = ui.painter_at(text_rect);
                                let font_sz = if cols >= 5 { 11.0 } else { 12.5 };
                                let name_col = if entry.is_dir {
                                    palette.accent_primary
                                } else {
                                    palette.text_primary
                                };
                                let name_galley = single_line_ellipsis_galley(
                                    &p,
                                    &entry.name,
                                    FontId::proportional(font_sz),
                                    name_col,
                                    text_w,
                                );
                                p.galley(text_rect.left_top(), name_galley, name_col);
                                if cols <= 3 {
                                    let sub = if entry.is_dir {
                                        "Folder".to_string()
                                    } else {
                                        format_bytes(entry.size)
                                    };
                                    let sub_galley = single_line_ellipsis_galley(
                                        &p,
                                        &sub,
                                        FontId::proportional(crate::theme::FONT_ROW_META - 0.5),
                                        palette.text_muted,
                                        text_w,
                                    );
                                    p.galley(
                                        egui::pos2(text_rect.left(), text_rect.top() + 17.0),
                                        sub_galley,
                                        palette.text_muted,
                                    );
                                }
                                handle_entry_pointer_interaction(
                                    &text_resp,
                                    entry,
                                    visible,
                                    state,
                                );
                                text_resp.context_menu(|ui| {
                                    render_entry_action_menu(
                                        ui, entry, has_cached, state, dialogs,
                                    );
                                });
                                if cols <= 4 {
                                    ui.menu_button("•••", |ui| {
                                        render_entry_action_menu(
                                            ui, entry, has_cached, state, dialogs,
                                        );
                                    });
                                }
                            });
                        });
                }
            });
    });
}

fn render_background_context_menu(
    ui: &mut egui::Ui,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
) {
    if state.clipboard.is_some() && ui.button("Paste Here (Ctrl+V)").clicked() {
        state.paste_clipboard_here();
        ui.close_menu();
    }
    if !state.undo_stack.is_empty() && ui.button("Undo (Ctrl+Z)").clicked() {
        state.undo_last_action();
        ui.close_menu();
    }
    if state.clipboard.is_some() || !state.undo_stack.is_empty() {
        ui.separator();
    }
    if ui.button("📁 New Folder").clicked() {
        dialogs.new_folder_name.clear();
        dialogs.show_new_folder = true;
        ui.close_menu();
    }
    if ui.button("📝 New Note / Text File").clicked() {
        dialogs.new_file_name = "note.md".to_string();
        dialogs.show_new_file = true;
        ui.close_menu();
    }
    ui.separator();
    if ui.button("Refresh (F5)").clicked() {
        state.refresh_current_directory();
        ui.close_menu();
    }
}

fn render_entry_action_menu(
    ui: &mut egui::Ui,
    entry: &FileEntry,
    has_cached: bool,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
) {
    if entry.is_dir {
        if ui.button("Open Folder").clicked() {
            state.open_file(entry.clone(), None, false, false);
            ui.close_menu();
        }
        if ui.button("Download Folder…").clicked() {
            ui.close_menu();
            if let Some(dest_dir) = rfd::FileDialog::new().pick_folder() {
                state.download_remote_entries_to_dir(vec![entry.clone()], dest_dir);
            }
        }
        ui.separator();
    } else {
        if is_image_entry(entry) && ui.button("Open in Built-in Image Viewer").clicked() {
            state.open_image_viewer(entry.clone(), false);
            ui.close_menu();
        }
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
    if ui.button("Copy (Ctrl+C)").clicked() {
        state.copy_selection_to_clipboard(ClipboardMode::Copy, Some(entry.clone()));
        ui.close_menu();
    }
    if ui.button("Cut / Move (Ctrl+X)").clicked() {
        state.copy_selection_to_clipboard(ClipboardMode::Cut, Some(entry.clone()));
        ui.close_menu();
    }
    if ui.button("Rename (F2)").clicked() {
        dialogs.rename_value = entry.name.clone();
        dialogs.rename_target = Some(entry.clone());
        ui.close_menu();
    }
    if ui
        .button(RichText::new("Delete (Del)").color(ACCENT_DANGER))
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

#[allow(dead_code)]
fn truncate_label(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn single_line_ellipsis_galley(
    painter: &egui::Painter,
    text: &str,
    font_id: FontId,
    color: Color32,
    max_width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::single_section(
        text.to_owned(),
        egui::text::TextFormat {
            font_id,
            color,
            ..Default::default()
        },
    );
    job.wrap = egui::text::TextWrapping {
        max_width: max_width.max(8.0),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    painter.layout_job(job)
}
