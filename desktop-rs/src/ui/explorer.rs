use crate::helpers::{
    assign_masonry_columns, breadcrumbs, file_extension_lower, format_bytes, format_speed,
    is_image_entry, is_video_entry, join_path, media_cache_dir_path, parent_path,
};
use crate::models::{
    CacheLocation, ClipboardMode, ExplorerViewMode, FileEntry, OpenStrategy, ProgressDetailTarget, SortOrder,
    TransferBatchDirection, TransferBatchStatus,
};
use crate::state::{DesktopAppState, TagShare, MAX_SUBFOLDER_FILES, MAX_THUMB_BYTES};
use crate::tags::FAVORITE;
use crate::theme::{
    medium, regular, with_alpha, ThemePalette, CONTROL_H, CONTROL_H_SM, FONT_BADGE,
    FONT_BODY, FONT_BUTTON, FONT_ICON_ROW, FONT_ROW_META, FONT_ROW_TITLE, GUTTER, RADIUS_CARD,
    RADIUS_CONTROL, ROW_H, SPACE_LG, SPACE_MD, SPACE_SM, SPACE_XS,
};
use crate::ui::dialogs::{
    render_grid_config_modal, render_local_upload_picker_modal, render_media_cache_modal,
    render_open_with_modal, render_simple_explorer_modals, ExplorerDialogState,
};
use crate::ui::icons::{self, FileKind};
use crate::ui::tags::{
    entry_star, paint_tags, render_filter_banner, render_sort_items, render_tag_filter_button, render_tag_filter_dialog,
    FilterDraft,
};
use crate::ui::widgets::{
    progress_banner,
    banner, checkbox, elided_galley, empty_state, icon_button, icon_button_small,
    menu_separator, menu_style, paint_icon, paint_row_bg, paint_text, search_input, section_title,
    segmented, select, split_row, use_media_style, Btn, BtnKind, MenuItem, Tone,
};
use egui::{
    pos2, vec2, Align, Color32, CornerRadius, Frame, Id, Layout, Margin, PointerButton, Rect,
    Response, Sense, Stroke, StrokeKind, TextureHandle, UiBuilder, Vec2,
};
use std::cell::RefCell;
use std::collections::HashMap;

/// From this content width on, secondary controls show their labels; below it only their icons.
const ROOMY_W: f32 = 860.0;
const ROOMY_BAR_W: f32 = 960.0;

pub fn render_explorer_screen(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
    textures: &HashMap<String, (TextureHandle, f32)>,
) {
    let visible = state.visible_entries();
    handle_explorer_shortcuts(ctx, state, dialogs, &visible);

    let is_grid = state.view_mode == ExplorerViewMode::Grid;
    let is_fullscreen = is_grid && state.is_grid_full_screen;
    let mut pending_drop_folder: Option<(String, String)> = None; // (folder_path, display_label)

    // Each region below is one child of `ui` in every state. That keeps the ids of the list
    // stable: a right click selects the row, and if the bar that then appears shifted the row's
    // id, its context menu would close at once.
    ui.spacing_mut().item_spacing.y = 0.0;
    ui.scope(|ui| {
        if !is_fullscreen {
            render_header(ui, state, dialogs, is_grid, &mut pending_drop_folder);
            render_what_is_listed(ui, state, dialogs);
            render_explorer_banners(ctx, ui, state, dialogs);
        }
    });

    let has_bar = !state.selected_paths.is_empty() || state.clipboard.is_some();
    if has_bar && !is_fullscreen {
        egui::TopBottomPanel::bottom("explorer_selection_bottom_bar")
            .show_separator_line(false)
            .frame(Frame::new().inner_margin(Margin {
                left: GUTTER as i8,
                right: GUTTER as i8,
                top: 8,
                bottom: 12,
            }))
            .show_inside(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                render_clipboard_bar(ui, state);
                render_selection_bar(ui, state, dialogs);
            });
    } else {
        ui.skip_ahead_auto_ids(1);
    }

    ui.scope(|ui| {
        if visible.is_empty() {
            render_nothing_to_list(ui, state, dialogs);
        } else if is_grid {
            render_masonry_grid(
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
    });

    handle_drag_and_drop_finish(ctx, state, pending_drop_folder);

    if is_fullscreen {
        render_fullscreen_toolbar(ctx, state, dialogs);
    }

    render_grid_config_modal(ctx, state, dialogs);
    render_media_cache_modal(ctx, state, dialogs);
    render_open_with_modal(ctx, state, dialogs);
    render_local_upload_picker_modal(ctx, state, dialogs);
    render_simple_explorer_modals(ctx, state, dialogs);
    render_tag_filter_dialog(ctx, state, &mut dialogs.tag_filter);
}

/// Whether tags filter the list, and what the grid with subfolders has found.
fn render_what_is_listed(ui: &mut egui::Ui, state: &mut DesktopAppState, dialogs: &mut ExplorerDialogState) {
    let problem = state.tags.errors.values().next().cloned();
    if state.tags.filter.is_none() && state.subfolders.is_none() && problem.is_none() {
        return;
    }
    let margin = Margin { left: GUTTER as i8, right: GUTTER as i8, top: 0, bottom: 8 };
    Frame::new().inner_margin(margin).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        render_filter_banner(ui, state, &mut dialogs.tag_filter);
        if let Some(problem) = problem {
            banner(ui, "tag_problem", Tone::Danger, icons::TAG, &problem, None, |_| {});
        }
        render_subfolder_banner(ui, state, &mut dialogs.tag_filter);
    });
}

fn render_subfolder_banner(ui: &mut egui::Ui, state: &mut DesktopAppState, draft: &mut Option<FilterDraft>) {
    let Some(view) = &state.subfolders else { return };
    let running = view.is_running();
    let filter = state.tags.filter.clone();
    let shown = if filter.is_some() { state.visible_entries().len() } else { state.entries.len() };
    let files = match shown {
        1 => "1 picture or video".to_string(),
        n => format!("{n} pictures and videos"),
    };
    let folders = count(view.folder_count(), "folder");
    let title = match (&filter, running) {
        (Some(filter), _) => format!("Filtered by {}", filter.label()),
        (None, true) => format!("Searching: {files} in {folders}"),
        (None, false) => format!("{files} in {folders}"),
    };
    let mut notes = Vec::new();
    if filter.is_some() {
        let searched = if running { "searched so far" } else { "searched" };
        notes.push(format!("{files}, {folders} {searched}"));
    }
    if view.is_full {
        notes.push(format!("Only the first {MAX_SUBFOLDER_FILES} are shown"));
    } else if view.was_stopped {
        notes.push("Stopped before all folders were read".to_string());
    }
    if let Some((folder, why)) = view.failed.first() {
        let others = match view.failed.len() {
            1 => String::new(),
            n => format!(" and {} more", count(n - 1, "folder")),
        };
        notes.push(format!("{folder}{others} can't be read: {why}"));
    }
    let detail = (!notes.is_empty()).then(|| notes.join(". "));
    let tone = if notes.is_empty() { Tone::Neutral } else { Tone::Warn };
    let icon = if filter.is_some() { icons::FILTER } else { icons::SUBFOLDERS };
    banner(ui, "subfolders", tone, icon, &title, detail.as_deref(), |ui| {
        ui.spacing_mut().item_spacing.x = SPACE_XS;
        if filter.is_some() && Btn::ghost("Change…").small().show(ui).clicked() {
            *draft = Some(FilterDraft::new(filter.as_ref(), &state.tags_to_filter_by(true), true));
        }
        if running && Btn::ghost("Stop").small().show(ui).clicked() {
            state.stop_subfolder_search();
        }
        let is_mixed = state.is_mixed();
        let mut mixed = is_mixed;
        if segmented(ui, &mut mixed, &[(false, "By folder"), (true, "Random")]) {
            state.sort_by(if mixed { SortOrder::Random } else { SortOrder::NameAsc });
        }
        if is_mixed && icon_button_small(ui, icons::MIX, "Mix again").clicked() {
            state.sort_by(SortOrder::Random);
        }
        if icon_button_small(ui, icons::CLOSE, "Show only this folder").clicked() {
            state.show_subfolders(false);
        }
    });
}

/// Shown instead of the list: loading, no search result, failed or empty folder.
fn render_nothing_to_list(
    ui: &mut egui::Ui,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
) {
    let is_searching = state.subfolders.as_ref().is_some_and(|view| view.is_running());
    if state.is_loading_files || is_searching && state.entries.is_empty() {
        let p = ThemePalette::of(ui);
        let rect = ui.available_rect_before_wrap();
        let center = rect.center_top() + vec2(0.0, rect.height() * 0.42);
        ui.put(
            Rect::from_center_size(center, Vec2::splat(28.0)),
            egui::Spinner::new().size(28.0).color(p.accent_primary),
        );
        paint_text(
            ui,
            Rect::from_center_size(center + vec2(0.0, 36.0), vec2(rect.width(), 24.0)),
            if is_searching && state.tags.filter.is_some() {
                "Looking for files with these tags…"
            } else if is_searching {
                "Looking for pictures…"
            } else {
                "Loading folder…"
            },
            regular(FONT_BODY),
            p.text_muted,
            Align::Center,
        );
        return;
    }

    // Behind the text: a click clears the selection, a right click opens the folder menu.
    let area = ui.available_rect_before_wrap();
    let back = ui.interact(area, Id::new("explorer_empty_area"), Sense::click());
    if back.clicked() {
        state.clear_selection();
    }
    back.context_menu(|ui| render_background_context_menu(ui, state, dialogs));

    if !state.search_query.trim().is_empty() {
        let text = format!("No name in this folder contains “{}”.", state.search_query.trim());
        empty_state(ui, icons::SEARCH, "No matching files", &text, |ui| {
            if Btn::tonal("Clear filter").show(ui).clicked() {
                state.search_query.clear();
            }
        });
    } else if let Some(filter) = state.tags.filter.as_ref().filter(|_| !state.entries.is_empty()) {
        let text = format!("The filter “{}” hides all files here.", filter.label());
        empty_state(ui, icons::FILTER, "No file fits the filter", &text, |ui| {
            if Btn::tonal("Show all files").show(ui).clicked() {
                state.set_tag_filter(None);
            }
        });
    } else if state.subfolders.is_some() {
        let (title, text) = match &state.tags.filter {
            Some(filter) => ("No file fits the filter", format!("No picture or video in this folder and the folders below it fits “{}”.", filter.label())),
            None => ("No pictures or videos", "There are none in this folder and the folders below it.".to_string()),
        };
        empty_state(ui, icons::SUBFOLDERS, title, &text, |ui| {
            if Btn::tonal("Show only this folder").show(ui).clicked() {
                state.show_subfolders(false);
            }
        });
    } else if state.error_message.is_some() {
        empty_state(
            ui,
            icons::WARNING,
            "Nothing to show",
            "Something went wrong. The message below has the details.",
            |ui| {
                if Btn::tonal("Refresh").icon(icons::REFRESH).show(ui).clicked() {
                    state.refresh_current_directory();
                }
            },
        );
    } else {
        empty_state(
            ui,
            icons::FOLDER_OPEN,
            "This folder is empty",
            "Upload files, or paste what you copied elsewhere with Ctrl+V.",
            |ui| {
                if Btn::tonal("Upload files…").icon(icons::UPLOAD).show(ui).clicked() {
                    pick_and_upload_files(state);
                }
            },
        );
    }
}

fn render_fullscreen_toolbar(
    ctx: &egui::Context,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
) {
    egui::Area::new(Id::new("fullscreen_grid_pill"))
        .anchor(egui::Align2::RIGHT_TOP, vec2(-GUTTER, GUTTER))
        .order(egui::Order::Middle)
        .show(ctx, |ui| {
            use_media_style(ui);
            let p = ThemePalette::of(ui);
            Frame::new()
                .fill(p.media_scrim)
                .corner_radius(RADIUS_CARD)
                .inner_margin(Margin::same(4))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        if !state.current_path.is_empty()
                            && icon_button(ui, icons::BACK, "Parent folder (Backspace)").clicked()
                        {
                            state.navigate_up();
                        }
                        if let Some(filter) = state.tags.filter.clone() {
                            let label = format!("Filtered by {}", filter.label());
                            let button = Btn::ghost(label).icon(icons::FILTER).icon_color(p.accent_amber);
                            if button.tooltip("Show all files").show(ui).clicked() {
                                state.set_tag_filter(None);
                            }
                        }
                        if icon_button(ui, icons::MIX, "Random order").clicked() {
                            state.sort_by(SortOrder::Random);
                        }
                        if icon_button(ui, icons::ADJUST, "Grid layout").clicked() {
                            dialogs.open_grid_config(&state.grid_config, true, false);
                        }
                        if Btn::ghost("Exit full screen")
                            .icon(icons::FULLSCREEN_EXIT)
                            .tooltip("Esc or F11")
                            .show(ui)
                            .clicked()
                        {
                            state.set_grid_full_screen(false);
                        }
                    });
                });
        });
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
        || state.exported_text_modal.is_some()
        || state.tag_dialog.is_some()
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
    let clean_dst = dst_folder.trim_matches('/');
    dragged.iter().any(|entry| {
        let clean_src = entry.path.trim_matches('/');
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
                format!("Move “{}”", dragged[0].name)
            } else {
                format!("Move {} items", dragged.len())
            };
            egui::Area::new(Id::new("explorer_drag_ghost"))
                .fixed_pos(pos + Vec2::new(14.0, 14.0))
                .order(egui::Order::Tooltip)
                .interactable(false)
                .show(ctx, |ui| {
                    let p = ThemePalette::of(ui);
                    Frame::popup(ui.style())
                        .corner_radius(RADIUS_CONTROL)
                        .inner_margin(Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.spacing_mut().interact_size.y = 18.0;
                            ui.horizontal(|ui| {
                                let mut part = |text: &str, color, max_w| {
                                    let font = medium(FONT_BUTTON);
                                    let g = elided_galley(ui.painter(), text, font, color, max_w);
                                    ui.add(egui::Label::new(g).extend());
                                };
                                part(&label, p.text_primary, 240.0);
                                if let Some((_, target)) = &pending_drop_folder {
                                    part(icons::FORWARD, p.text_muted, 40.0);
                                    part(target, p.accent_primary, 200.0);
                                }
                            });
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

/// Actions on the selected entries, pinned to the bottom so that selecting never moves the list.
fn render_selection_bar(
    ui: &mut egui::Ui,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
) {
    if state.selected_paths.is_empty() {
        return;
    }
    let selected = state.selected_entries();
    let single = selected.len() == 1;
    let files: Vec<FileEntry> = selected.iter().filter(|e| !e.is_dir).cloned().collect();
    let roomy = ui.available_width() >= ROOMY_BAR_W;
    let title = format!("{} selected", state.selected_paths.len());
    let action = |ui: &mut egui::Ui, icon, label: &str, tip: &str| {
        if roomy {
            Btn::ghost(label.to_owned()).icon(icon).tooltip(tip.to_owned())
        } else {
            Btn::icon_only(BtnKind::Ghost, icon, tip.to_owned())
        }
        .small()
        .show(ui)
        .clicked()
    };
    banner(ui, "selection", Tone::Info, icons::CHECK, &title, None, |ui| {
        ui.spacing_mut().item_spacing.x = SPACE_XS;
        if single && action(ui, icons::OPEN, "Open", "Open (Enter)") {
            state.open_file(selected[0].clone(), None, false, false);
        }
        if !selected.is_empty()
            && action(ui, icons::DOWNLOAD, "Download…", "Download files and whole folders")
        {
            if let Some(dest_dir) = rfd::FileDialog::new().pick_folder() {
                state.download_remote_entries_to_dir(selected.clone(), dest_dir);
            }
        }
        if action(ui, icons::COPY, "Copy", "Copy (Ctrl+C)") {
            state.copy_selection_to_clipboard(ClipboardMode::Copy, None);
        }
        if action(ui, icons::CUT, "Cut", "Cut (Ctrl+X)") {
            state.copy_selection_to_clipboard(ClipboardMode::Cut, None);
        }
        if selected.iter().any(|e| !e.is_dir) {
            let share = state.tag_share(&files, FAVORITE);
            let tip = if share == TagShare::All { "Remove from favorites" } else { "Add to favorites" };
            if Btn::icon_only(BtnKind::Ghost, icons::STAR, tip)
                .active(share == TagShare::All)
                .small()
                .show(ui)
                .clicked()
            {
                state.toggle_favorites(&files);
            }
            if action(ui, icons::TAG, "Tags…", "Show and change tags") {
                state.open_tag_dialog(files.clone());
            }
        }
        if single && action(ui, icons::EDIT, "Rename", "Rename (F2)") {
            dialogs.rename_value = selected[0].name.clone();
            dialogs.rename_target = Some(selected[0].clone());
        }
        let danger = ThemePalette::of(ui).accent_danger;
        let delete = if roomy {
            Btn::new(BtnKind::Ghost, "Delete").icon(icons::DELETE).tooltip("Delete (Del)")
        } else {
            Btn::icon_only(BtnKind::Ghost, icons::DELETE, "Delete (Del)")
        };
        if delete.icon_color(danger).small().show(ui).clicked() && !selected.is_empty() {
            dialogs.delete_targets = Some(selected.clone());
        }
        if action(ui, icons::SELECT_ALL, "Select all", "Select all (Ctrl+A)") {
            state.select_all_visible();
        }
        if icon_button_small(ui, icons::CLOSE, "Clear selection (Esc)").clicked() {
            state.clear_selection();
        }
    });
}

/// What Copy or Cut put aside, kept while browsing to the destination.
fn render_clipboard_bar(ui: &mut egui::Ui, state: &mut DesktopAppState) {
    let Some(cb) = state.clipboard.clone() else {
        return;
    };
    let verb = if cb.mode == ClipboardMode::Copy { "copy" } else { "move" };
    let title = format!("{} ready to {}", count(cb.items.len(), "item"), verb);
    banner(ui, "clipboard", Tone::Neutral, icons::PASTE, &title, None, |ui| {
        ui.spacing_mut().item_spacing.x = SPACE_XS;
        if Btn::tonal("Paste here")
            .icon(icons::PASTE)
            .tooltip("Paste into this folder (Ctrl+V)")
            .small()
            .show(ui)
            .clicked()
        {
            state.paste_clipboard_here();
        }
        if icon_button_small(ui, icons::CLOSE, "Clear clipboard").clicked() {
            state.clear_clipboard();
        }
    });
}

/// "1 item", "3 items".
fn count(n: usize, noun: &str) -> String {
    format!("{n} {noun}{}", if n == 1 { "" } else { "s" })
}

fn pick_and_upload_files(state: &mut DesktopAppState) {
    if let Some(files) = rfd::FileDialog::new().pick_files() {
        state.upload_host_paths(files);
    }
}

/// Path and "Add" on the first line, filter and view controls on the second.
fn render_header(
    ui: &mut egui::Ui,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
    is_grid: bool,
    pending_drop_folder: &mut Option<(String, String)>,
) {
    Frame::new()
        .inner_margin(Margin {
            left: GUTTER as i8,
            right: GUTTER as i8,
            // Puts the first line level with the app name in the sidebar.
            top: 22,
            bottom: 10,
        })
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(SPACE_SM, 10.0);
            // Both halves of a row act on the state; they run one after the other.
            let state = RefCell::new(state);
            split_row(
                ui,
                "path",
                CONTROL_H,
                0.0,
                |ui| render_path(ui, *state.borrow_mut(), pending_drop_folder),
                |ui| render_add_menu(ui, *state.borrow_mut(), dialogs),
            );
            let roomy = ui.available_width() >= ROOMY_W;
            split_row(
                ui,
                "tools",
                CONTROL_H,
                0.0,
                |ui| {
                    let w = ui.available_width().min(320.0);
                    search_input(ui, &mut state.borrow_mut().search_query, "Filter this folder", w);
                },
                |ui| render_view_controls(ui, *state.borrow_mut(), dialogs, is_grid, roomy),
            );
        });
}

fn mark_drop_target(ui: &egui::Ui, rect: Rect) {
    let color = ThemePalette::of(ui).accent_primary;
    let stroke = Stroke::new(2.0_f32, color);
    ui.painter().rect_stroke(rect, RADIUS_CONTROL, stroke, StrokeKind::Inside);
}

/// Up button, storage select and folder crumbs. Folders in the middle of a long path move into a
/// "…" menu. The crumbs are drop targets too.
fn render_path(
    ui: &mut egui::Ui,
    state: &mut DesktopAppState,
    pending_drop_folder: &mut Option<(String, String)>,
) {
    let p = ThemePalette::of(ui);
    let full_w = ui.available_width();
    let dragging = state.dragging_entries.clone();
    let mut nav_target: Option<String> = None;
    let mut drop_target = |ui: &egui::Ui, resp: &Response, path: &str, label: &str| {
        let droppable = dragging.as_ref().is_some_and(|d| can_drop_onto_folder(d, path));
        if droppable && resp.contains_pointer() {
            mark_drop_target(ui, resp.rect);
            *pending_drop_folder = Some((path.to_owned(), label.to_owned()));
        }
    };

    let in_folder = !state.current_path.is_empty();
    if in_folder {
        let up = Btn::icon_only(BtnKind::Tonal, icons::BACK, "Parent folder (Backspace)").show(ui);
        if up.clicked() {
            state.navigate_up();
        }
        drop_target(ui, &up, &parent_path(&state.current_path), "Parent folder");
    }

    let current = state.current_remote.clone();
    let remotes = state.remotes.clone();
    let icon = remotes
        .iter()
        .find(|r| r.name == current)
        .map_or(icons::CLOUD, icons::icon_for_remote);
    let select_w = if full_w >= 560.0 { 184.0 } else { 156.0 };
    select(ui, "explorer_remote", &format!("{icon}  {current}"), select_w, |ui| {
        for r in &remotes {
            let item = MenuItem::choice(r.name == current, r.name.as_str());
            if item.icon(icons::icon_for_remote(r)).show(ui).clicked() {
                state.open_remote(&r.name, "");
            }
        }
    });

    if in_folder {
        ui.spacing_mut().item_spacing.x = 0.0;
        let tip = format!("Top folder of {current}");
        let root = Btn::icon_only(BtnKind::Ghost, icons::FOLDER, tip).show(ui);
        if root.clicked() {
            nav_target = Some(String::new());
        }
        drop_target(ui, &root, "", &current);

        let crumbs = breadcrumbs(&state.current_remote, &state.current_path).split_off(1);
        let sep_w = 14.0;
        let pad = 6.0;
        let spinner_w = if state.is_loading_files { 28.0 } else { 0.0 };
        let avail = ui.available_width() - spinner_w;
        let widths: Vec<f32> = crumbs
            .iter()
            .map(|(label, _)| {
                let font = regular(FONT_BODY);
                let g = elided_galley(ui.painter(), label, font, p.text_muted, 180.0);
                g.size().x.ceil() + pad * 2.0 + sep_w
            })
            .collect();
        let more_w = CONTROL_H_SM + sep_w;
        let last = crumbs.len() - 1;
        let mut hidden = 0;
        let needed = |hidden: usize| {
            widths[hidden..].iter().sum::<f32>() + if hidden > 0 { more_w } else { 0.0 }
        };
        while hidden < last && needed(hidden) > avail {
            hidden += 1;
        }

        let separator = |ui: &mut egui::Ui| {
            let (r, _) = ui.allocate_exact_size(vec2(sep_w, CONTROL_H), Sense::hover());
            paint_icon(ui, r.center(), icons::CARET_RIGHT, 12.0, p.text_faint);
        };
        let end = ui.min_rect().right() + avail;
        if hidden > 0 {
            separator(ui);
            let more = Btn::icon_only(BtnKind::Ghost, icons::ELLIPSIS, "Folders in between").small();
            more.menu(ui, |ui| {
                for (label, path) in &crumbs[..hidden] {
                    if MenuItem::new(icons::FOLDER, label.as_str()).show(ui).clicked() {
                        nav_target = Some(path.clone());
                        ui.close_menu();
                    }
                }
            });
        }
        for (i, (label, path)) in crumbs.iter().enumerate().skip(hidden) {
            separator(ui);
            let is_last = i == last;
            let (font, color, max_w) = if is_last {
                let rest = end - ui.min_rect().right() - pad * 2.0;
                (medium(FONT_BODY), p.text_primary, rest)
            } else {
                (regular(FONT_BODY), p.text_muted, 180.0)
            };
            let galley = elided_galley(ui.painter(), label, font, color, max_w);
            let size = vec2(galley.size().x.ceil() + pad * 2.0, CONTROL_H_SM);
            let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
            resp.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Link, true, label.as_str())
            });
            if resp.hovered() {
                ui.painter().rect_filled(rect, RADIUS_CONTROL, p.hover);
            }
            let elided = galley.elided;
            let pos = pos2(rect.left() + pad, rect.center().y - galley.size().y * 0.5);
            ui.painter().galley(pos, galley, color);
            if elided {
                resp = resp.on_hover_text(label);
            }
            if resp.clicked() {
                nav_target = Some(path.clone());
            }
            if !is_last {
                drop_target(ui, &resp, path, label);
            }
        }
    }
    if state.is_loading_files && !state.entries.is_empty() {
        ui.add_space(SPACE_MD);
        ui.add(egui::Spinner::new().size(16.0).color(p.text_muted));
    }
    if let Some(target) = nav_target {
        state.navigate_to(&target);
    }
}

/// Lets the user choose one or more folders on this computer.
fn pick_folders() -> Option<Vec<std::path::PathBuf>> {
    #[cfg(windows)]
    return crate::ui::folder_dialog::pick_folders();
    #[cfg(not(windows))]
    rfd::FileDialog::new().pick_folders()
}

fn render_add_menu(
    ui: &mut egui::Ui,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
) {
    Btn::primary("Add").icon(icons::ADD).menu(ui, |ui| {
        if MenuItem::new(icons::UPLOAD, "Upload files…").show(ui).clicked() {
            ui.close_menu();
            pick_and_upload_files(state);
        }
        if MenuItem::new(icons::FOLDER_OPEN, "Upload folders…").show(ui).clicked() {
            ui.close_menu();
            if let Some(folders) = pick_folders() {
                state.upload_host_paths(folders);
            }
        }
        let tip = "Uploads only what is new or changed. Files that are the same are skipped, and \
                   nothing on the remote is deleted.";
        if MenuItem::new(icons::REFRESH, "Update files (changes only)…").show(ui).on_hover_text(tip).clicked() {
            ui.close_menu();
            if let Some(files) = rfd::FileDialog::new().pick_files() {
                state.update_from_host_paths(files);
            }
        }
        if MenuItem::new(icons::REFRESH, "Update folders (changes only)…").show(ui).on_hover_text(tip).clicked() {
            ui.close_menu();
            if let Some(folders) = pick_folders() {
                state.update_from_host_paths(folders);
            }
        }
        if MenuItem::new(icons::DEVICE, "Upload from this device…").show(ui).clicked() {
            state.local_picker_selected.clear();
            state.load_local_picker_dir("");
            dialogs.show_local_upload_picker = true;
            ui.close_menu();
        }
        menu_separator(ui);
        render_new_items(ui, dialogs);
    });
}

fn render_new_items(ui: &mut egui::Ui, dialogs: &mut ExplorerDialogState) {
    if MenuItem::new(icons::FOLDER_NEW, "New folder").show(ui).clicked() {
        dialogs.new_folder_name.clear();
        dialogs.show_new_folder = true;
        ui.close_menu();
    }
    if MenuItem::new(icons::NOTE_NEW, "New note or text file").show(ui).clicked() {
        dialogs.new_file_name = "note.md".to_string();
        dialogs.show_new_file = true;
        ui.close_menu();
    }
}

fn render_view_controls(
    ui: &mut egui::Ui,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
    is_grid: bool,
    roomy: bool,
) {
    let mut grid = is_grid;
    if segmented(ui, &mut grid, &[(false, "List"), (true, "Grid")]) {
        if grid {
            state.enter_grid_view(state.grid_config.clone(), false);
        } else {
            state.exit_grid_view();
        }
    }
    if is_grid
        && Btn::icon_only(BtnKind::Tonal, icons::FULLSCREEN, "Full screen (F11)").show(ui).clicked()
    {
        state.set_grid_full_screen(true);
    }
    if is_grid {
        let on = state.subfolders.is_some();
        let tip = if on { "Show only this folder" } else { "Also show pictures and videos from subfolders" };
        if Btn::icon_only(BtnKind::Tonal, icons::SUBFOLDERS, tip).active(on).show(ui).clicked() {
            state.show_subfolders(!on);
        }
    }

    render_tag_filter_button(ui, state, &mut dialogs.tag_filter, roomy);
    let sort = if roomy {
        Btn::tonal("Sort").icon(icons::SORT)
    } else {
        Btn::icon_only(BtnKind::Tonal, icons::SORT, "Sort")
    };
    sort.menu(ui, |ui| {
        render_sort_items(ui, state);
    });

    let caching = state.caches_folder(&state.current_remote, &state.current_path);
    let tip = if state.is_local_storage(&state.current_remote) {
        "Media cache. Files on this device are never cached."
    } else if state.media_cache_config.enabled && !caching {
        "Media cache. This folder doesn't take part."
    } else if caching {
        "Media cache is on. Small copies of pictures and videos load faster."
    } else {
        "Media cache is off. Choose folders to keep small copies of their pictures and videos."
    };
    let cache = if roomy {
        Btn::tonal("Media cache").icon(icons::CACHE).tooltip(tip)
    } else {
        Btn::icon_only(BtnKind::Tonal, icons::CACHE, tip)
    };
    if cache.active(caching).show(ui).clicked() {
        dialogs.open_media_cache(&state.media_cache_config);
    }

    Btn::icon_only(BtnKind::Tonal, icons::ADJUST, "View options").menu(ui, |ui| {
        if is_grid {
            if MenuItem::new(icons::VIEW_GRID, "Grid layout…").show(ui).clicked() {
                dialogs.open_grid_config(&state.grid_config, state.is_grid_full_screen, false);
                ui.close_menu();
            }
            menu_separator(ui);
        }
        let builtin = state.use_builtin_image_viewer;
        if MenuItem::new(icons::FILE_IMAGE, "Use built-in image viewer")
            .selected(builtin)
            .show(ui)
            .clicked()
        {
            state.use_builtin_image_viewer = !builtin;
            state.persist_settings();
            ui.close_menu();
        }
        let builtin = state.use_builtin_video_player;
        if MenuItem::new(icons::FILE_VIDEO, "Use built-in video player")
            .selected(builtin)
            .show(ui)
            .clicked()
        {
            state.set_use_builtin_video_player(!builtin);
            ui.close_menu();
        }
        menu_separator(ui);
        render_undo_and_refresh(ui, state);
    });
}

fn render_undo_and_refresh(ui: &mut egui::Ui, state: &mut DesktopAppState) {
    if !state.undo_stack.is_empty()
        && MenuItem::new(icons::UNDO, "Undo last action").shortcut("Ctrl+Z").show(ui).clicked()
    {
        state.undo_last_action();
        ui.close_menu();
    }
    if MenuItem::new(icons::REFRESH, "Refresh").shortcut("F5").show(ui).clicked() {
        state.refresh_current_directory();
        ui.close_menu();
    }
}

/// [`progress_banner`] that also reacts to a click beside its buttons. The click area is registered before
/// the buttons, so that it lies beneath them and doesn't take their clicks.
fn clickable_banner<R>(
    ui: &mut egui::Ui,
    salt: &'static str,
    tone: Tone,
    icon: &str,
    title: &str,
    progress: Option<f32>,
    actions: impl FnOnce(&mut egui::Ui) -> R,
) -> (R, bool) {
    let scope = ui.scope_builder(
        egui::UiBuilder::new().id_salt(("banner", salt)).sense(Sense::click()),
        |ui| progress_banner(ui, salt, tone, icon, title, None, progress, actions).inner,
    );
    (scope.inner, scope.response.clicked())
}

/// Transfers, streaming and media cache in progress, one line each.
fn render_explorer_banners(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
) {
    let batch = state
        .batches
        .iter()
        .find(|b| {
            b.status.is_active()
                || matches!(b.status, TransferBatchStatus::Paused | TransferBatchStatus::Failed)
        })
        .or_else(|| state.batches.iter().find(|b| b.is_caching))
        .cloned();
    let stream = state.active_stream.clone();
    let cache_on = state.media_cache_config.enabled;
    let folder_cache = state
        .folder_cache_status
        .clone()
        .filter(|s| cache_on && !s.is_syncing && (s.cached_item_count > 0 || s.refusal.is_some()));
    let background = state.background_cache_status.clone();
    let show_progress = cache_on && background.is_visible();
    if batch.is_none() && stream.is_none() && folder_cache.is_none() && !show_progress {
        return;
    }

    let margin = Margin { left: GUTTER as i8, right: GUTTER as i8, top: 0, bottom: 8 };
    Frame::new().inner_margin(margin).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;

        if let Some(batch) = batch {
            let upload = batch.direction == TransferBatchDirection::Upload;
            let verb = match (batch.status, upload) {
                (TransferBatchStatus::Failed, true) => "Upload failed at",
                (TransferBatchStatus::Failed, false) => "Download failed at",
                (TransferBatchStatus::Paused, true) => "Upload paused at",
                (TransferBatchStatus::Paused, false) => "Download paused at",
                (TransferBatchStatus::Waiting, true) => "Upload waiting at",
                (TransferBatchStatus::Waiting, false) => "Download waiting at",
                (TransferBatchStatus::Completed, _) => "Uploaded",
                (_, true) if batch.only_changed => "Updating",
                (_, true) => "Uploading",
                (_, false) => "Downloading",
            };
            let speed = format_speed(batch.speed_bytes_per_sec);
            let speed = if speed.is_empty() { speed } else { format!(", {speed}") };
            // Numbers first: a long folder name must not push them out.
            let cached = batch.cached_label().map_or_else(String::new, |label| format!(", {label}"));
            let title = if batch.is_caching {
                format!("{verb}{cached} – {}", batch.title)
            } else {
                format!(
                    "{verb} {} of {} files ({:.0}%{speed}){cached} – {}",
                    batch.completed_files,
                    batch.total_files,
                    batch.overall_progress() * 100.0,
                    batch.title,
                )
            };
            let progress = batch
                .is_caching
                .then(|| batch.pictures_cached as f32 / batch.pictures_to_cache.max(1) as f32);
            let (tone, icon) = match batch.status {
                TransferBatchStatus::Failed => (Tone::Danger, icons::ERROR),
                TransferBatchStatus::Paused => (Tone::Neutral, icons::PAUSE),
                TransferBatchStatus::Waiting => (Tone::Neutral, icons::PENDING),
                _ if batch.is_caching => (Tone::Neutral, icons::CACHE),
                _ if upload => (Tone::Neutral, icons::UPLOAD),
                _ => (Tone::Neutral, icons::DOWNLOAD),
            };
            let (details, clicked) = clickable_banner(ui, "batch", tone, icon, &title, progress, |ui| {
                ui.spacing_mut().item_spacing.x = SPACE_XS;
                if batch.status.is_active() {
                    if Btn::ghost("Pause").small().show(ui).clicked() {
                        state.pause_batch(&batch.id);
                    }
                } else if !batch.is_caching && Btn::ghost("Resume").small().show(ui).clicked() {
                    state.resume_batch(&batch.id);
                }
                Btn::ghost("Details").small().show(ui).clicked()
            });
            if details || clicked {
                state.open_progress_detail(ProgressDetailTarget::Batch(batch.id));
            }
        }

        if let Some(stream) = stream {
            let title = format!("Streaming {}", stream.file_name);
            banner(ui, "stream", Tone::Neutral, icons::STREAM, &title, None, |ui| {
                ui.spacing_mut().item_spacing.x = SPACE_XS;
                if Btn::ghost("Copy URL").small().show(ui).clicked() {
                    ctx.copy_text(stream.url.clone());
                    state.status_message = Some("Copied stream URL".to_string());
                }
                if Btn::ghost("Stop").small().show(ui).clicked() {
                    state.stop_active_stream();
                }
            });
        }

        // One line for all folders while work goes on, otherwise what the open folder has.
        let mut open_detail = false;
        if show_progress {
            let title = match background.paused {
                Some(reason) => {
                    format!("Previews: {}. {}", background.summary(), reason.label())
                }
                None => format!("{}: {}", background.label(), background.summary()),
            };
            let icon = if background.paused.is_some() { icons::PAUSE } else { icons::CACHE };
            let (details, clicked) = clickable_banner(
                ui,
                "cache",
                Tone::Neutral,
                icon,
                &title,
                background.fraction(),
                |ui| {
                    ui.spacing_mut().item_spacing.x = SPACE_XS;
                    if Btn::ghost("Stop").small().show(ui).clicked() {
                        state.cancel_current_folder_cache_sync();
                    }
                    Btn::ghost("Details").small().show(ui).clicked()
                },
            );
            open_detail |= details || clicked;
        } else if let Some(status) = folder_cache {
            let (tone, icon, title) = if let Some(refusal) = status.refusal {
                let title = format!("No new copies, {}", refusal.label());
                (Tone::Warn, icons::WARNING, title)
            } else {
                let title = format!(
                    "{} cached in .img ({}), saves about {} per view",
                    count(status.cached_item_count, "file"),
                    format_bytes(status.total_cached_bytes),
                    format_bytes(status.saved_bytes()),
                );
                (Tone::Neutral, icons::CACHE, title)
            };
            let (details, clicked) = clickable_banner(ui, "cache", tone, icon, &title, None, |ui| {
                ui.spacing_mut().item_spacing.x = SPACE_XS;
                if Btn::ghost("Options").small().show(ui).clicked() {
                    dialogs.open_media_cache(&state.media_cache_config);
                }
                Btn::ghost("Details").small().show(ui).clicked()
            });
            open_detail |= details || clicked;
        }
        if open_detail {
            state.open_progress_detail(ProgressDetailTarget::MediaCache);
        }
    });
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

/// Horizontal extents of the list columns within the page gutter. Type and then Modified drop out
/// when the window gets narrow.
struct ListColumns {
    /// Middle of the star.
    star: f32,
    icon_x: f32,
    name: egui::Rangef,
    size: egui::Rangef,
    modified: Option<egui::Rangef>,
    kind: Option<egui::Rangef>,
}

/// Side of the box that holds a row's icon or thumbnail.
const ROW_THUMB: f32 = 28.0;

impl ListColumns {
    fn new(content: egui::Rangef) -> Self {
        let w = content.span();
        let star = content.max - CONTROL_H_SM * 1.5;
        let mut right = content.max - CONTROL_H_SM * 2.0 - SPACE_SM;
        let mut column = |width: f32, gap: f32| {
            let range = egui::Rangef::new(right - width, right);
            right -= width + gap;
            range
        };
        let kind = (w >= 760.0).then(|| column(136.0, SPACE_LG));
        let modified = (w >= 580.0).then(|| column(132.0, 24.0));
        let size = column(72.0, SPACE_LG);
        let icon_x = content.min + 18.0 + SPACE_MD;
        Self {
            star,
            icon_x,
            name: egui::Rangef::new(icon_x + ROW_THUMB + SPACE_MD, right),
            size,
            modified,
            kind,
        }
    }
}

fn format_modified(millis: i64) -> Option<String> {
    if millis <= 0 {
        return None;
    }
    let time = chrono::DateTime::from_timestamp_millis(millis)?.with_timezone(&chrono::Local);
    Some(time.format("%-d %b %Y, %H:%M").to_string())
}

/// What a file is in everyday words; the MIME type is in the tooltip.
fn type_label(entry: &FileEntry) -> String {
    let ext = file_extension_lower(&entry.name);
    let known = match ext.as_str() {
        _ if entry.is_dir => "Folder",
        "jpg" | "jpeg" => "JPEG image",
        "webp" => "WebP image",
        "heic" | "heif" => "HEIC image",
        "tif" | "tiff" => "TIFF image",
        "mov" => "QuickTime video",
        "webm" => "WebM video",
        "ogg" | "opus" => "Ogg audio",
        "md" | "markdown" => "Markdown",
        "txt" => "Plain text",
        "log" => "Log file",
        "doc" | "docx" => "Word document",
        "xls" | "xlsx" => "Excel spreadsheet",
        "ods" => "Spreadsheet",
        "ppt" | "pptx" => "PowerPoint slides",
        "odp" => "Presentation",
        "odt" => "Text document",
        "epub" => "E-book",
        "gz" | "tgz" => "Gzip archive",
        "pqrclone" => "Encrypted backup",
        "py" => "Python code",
        "rs" => "Rust code",
        "js" | "jsx" => "JavaScript code",
        "tsx" => "TypeScript code",
        "sh" => "Shell script",
        _ => "",
    };
    if !known.is_empty() {
        return known.to_owned();
    }
    let noun = match FileKind::of(entry) {
        FileKind::Image => "image",
        FileKind::Video => "video",
        FileKind::Audio => "audio",
        FileKind::Archive => "archive",
        FileKind::Document => "document",
        _ => "file",
    };
    if ext.is_empty() || ext.chars().count() > 6 {
        let mut chars = noun.chars();
        let first = chars.next().map(|c| c.to_ascii_uppercase());
        return first.into_iter().chain(chars).collect();
    }
    format!("{} {noun}", ext.to_uppercase())
}

/// Lines with everything the columns show or leave out.
fn entry_details(entry: &FileEntry, state: &DesktopAppState) -> String {
    let mut lines = Vec::new();
    if entry.is_dir {
        lines.push("Folder".to_owned());
    } else {
        lines.push(format!("{} ({})", type_label(entry), entry.mime_type));
        lines.push(format_bytes(entry.size));
    }
    if let Some(modified) = format_modified(entry.mod_time_millis) {
        lines.push(format!("Modified {modified}"));
    }
    let tags = state.other_tags(entry);
    if !tags.is_empty() {
        lines.push(format!("Tags: {}", tags.join(", ")));
    }
    if state.subfolders.is_some() {
        lines.push(format!("In {}", parent_path(&entry.path)));
    }
    lines.join("\n")
}

/// Texture coordinates of the centred square of a picture with this aspect ratio.
fn square_uv(aspect: f32) -> Rect {
    let half = if aspect > 1.0 {
        vec2(0.5 / aspect, 0.5)
    } else {
        vec2(0.5, 0.5 * aspect)
    };
    Rect::from_center_size(pos2(0.5, 0.5), half * 2.0)
}

const FULL_UV: Rect = Rect {
    min: pos2(0.0, 0.0),
    max: pos2(1.0, 1.0),
};

fn paint_picture(
    ui: &egui::Ui,
    rect: Rect,
    radius: CornerRadius,
    texture: &TextureHandle,
    uv: Rect,
    alpha: f32,
) {
    let tint = with_alpha(Color32::WHITE, alpha);
    let shape = egui::epaint::RectShape::filled(rect, radius, tint).with_texture(texture.id(), uv);
    ui.painter().add(shape);
}

/// The square thumbnail of an entry, or the icon of its type centred in the same box.
fn paint_entry_icon(
    ui: &egui::Ui,
    rect: Rect,
    entry: &FileEntry,
    texture: Option<&(TextureHandle, f32)>,
    icon_size: f32,
    alpha: f32,
) {
    let p = ThemePalette::of(ui);
    if let Some((tex, aspect)) = texture {
        paint_picture(ui, rect, CornerRadius::same(6), tex, square_uv(*aspect), alpha);
        if is_video_entry(entry) {
            ui.painter().circle_filled(rect.center(), 9.0, p.media_scrim);
            paint_icon(ui, rect.center(), icons::PLAY, 10.0, p.on_media);
        }
    } else {
        let (icon, color) = icons::icon_for_entry(entry, &p);
        paint_icon(ui, rect.center(), icon, icon_size, with_alpha(color, alpha));
    }
}

/// Opacity of entries that were cut and wait to be pasted.
fn cut_alpha(state: &DesktopAppState, entry: &FileEntry) -> f32 {
    if state.is_path_cut(&entry.path) {
        0.5
    } else {
        1.0
    }
}

/// Whether the dragged entries hover over this folder; remembers it as the drop target.
fn is_drop_target(
    ui: &egui::Ui,
    rect: Rect,
    entry: &FileEntry,
    state: &DesktopAppState,
    pending_drop_folder: &mut Option<(String, String)>,
) -> bool {
    let hit = entry.is_dir
        && state.dragging_entries.as_ref().is_some_and(|dragged| {
            let pointer = ui.input(|i| i.pointer.interact_pos());
            pointer.is_some_and(|p| rect.intersect(ui.clip_rect()).contains(p))
                && can_drop_onto_folder(dragged, &entry.path)
        });
    if hit {
        *pending_drop_folder = Some((entry.path.clone(), entry.name.clone()));
    }
    hit
}

fn render_list_header(ui: &mut egui::Ui) {
    let p = ThemePalette::of(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
    let content = rect.shrink2(vec2(GUTTER, 0.0));
    let cols = ListColumns::new(content.x_range());
    let label = |x: egui::Rangef, text: &str, align| {
        let r = Rect::from_x_y_ranges(x, rect.y_range());
        paint_text(ui, r, text, medium(FONT_BADGE), p.text_muted, align);
    };
    label(egui::Rangef::new(cols.icon_x, cols.name.max), "Name", Align::Min);
    label(cols.size, "Size", Align::Max);
    if let Some(x) = cols.modified {
        label(x, "Modified", Align::Min);
    }
    if let Some(x) = cols.kind {
        label(x, "Type", Align::Min);
    }
    ui.painter().hline(
        content.x_range(),
        rect.bottom() - 0.5,
        Stroke::new(1.0_f32, p.border_subtle),
    );
}

fn render_list_view(
    ui: &mut egui::Ui,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
    textures: &HashMap<String, (TextureHandle, f32)>,
    visible: &[FileEntry],
    pending_drop_folder: &mut Option<(String, String)>,
) {
    let remote = state.current_remote.clone();

    render_list_header(ui);
    egui::ScrollArea::vertical()
        .id_salt("explorer_list_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(SPACE_XS);
            // Rows far from the screen are one empty space. It takes as many ids as the rows would,
            // so that open menus survive scrolling.
            let skip_rows = |ui: &mut egui::Ui, rows: usize| {
                if rows > 0 {
                    ui.allocate_exact_size(vec2(1.0, rows as f32 * ROW_H), Sense::hover());
                    ui.skip_ahead_auto_ids(rows * 2 - 1);
                }
            };
            let near = near_screen(ui);
            let top = ui.cursor().top();
            let row_at = |y: f32| (((y - top) / ROW_H).max(0.0) as usize).min(visible.len());
            let (first, end) = (row_at(near.top()), row_at(near.bottom() + ROW_H));
            skip_rows(ui, first);
            for entry in &visible[first..end] {
                let size = vec2(ui.available_width(), ROW_H);
                let (row, _) = ui.allocate_exact_size(size, Sense::hover());
                let cached_thumb_path = cached_preview_path(state, entry);
                let has_cached = has_cached_copy(state, entry);

                let thumb_key = if is_image_entry(entry)
                    || (is_video_entry(entry) && cached_thumb_path.is_some())
                {
                    let thumb = cached_thumb_path.as_deref();
                    let (key, ready_or_busy) =
                        state.prepare_thumbnail_key(&remote, entry, 64, thumb);
                    if !ready_or_busy && state.in_flight_thumbs.len() < MAX_THUMBS_IN_FLIGHT {
                        state.request_thumbnail(&remote, entry, 64, thumb);
                    }
                    state.thumb_used.insert(key.clone(), state.frame);
                    Some(key)
                } else {
                    None
                };

                if !ui.is_rect_visible(row) {
                    ui.skip_ahead_auto_ids(1);
                    continue;
                }
                let texture = thumb_key.as_ref().and_then(|k| textures.get(k));
                render_list_row(
                    ui,
                    row,
                    entry,
                    visible,
                    has_cached,
                    texture,
                    state,
                    dialogs,
                    pending_drop_folder,
                );
            }
            skip_rows(ui, visible.len() - end);

            // Empty space below the rows: a click clears the selection, a right click opens the
            // folder menu.
            let remaining = ui.available_size();
            let tail = vec2(remaining.x.max(100.0), remaining.y.max(48.0));
            let tail_resp = ui.allocate_response(tail, Sense::click());
            if tail_resp.clicked() && state.dragging_entries.is_none() {
                state.clear_selection();
            }
            tail_resp.context_menu(|ui| {
                render_background_context_menu(ui, state, dialogs);
            });
        });
}

/// One row. All of it selects on click, opens on double click, opens the menu on right click and
/// starts a drag; the check box and the menu button sit on top.
#[allow(clippy::too_many_arguments)]
fn render_list_row(
    ui: &mut egui::Ui,
    row: Rect,
    entry: &FileEntry,
    visible: &[FileEntry],
    has_cached: bool,
    texture: Option<&(TextureHandle, f32)>,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
    pending_drop_folder: &mut Option<(String, String)>,
) {
    let p = ThemePalette::of(ui);
    let is_selected = state.selected_paths.contains(&entry.path);
    let id = Id::new(("explorer_row", &entry.path));
    let resp = ui.interact(row, id, Sense::click_and_drag());

    // The highlight reaches a little past the gutter so that its content stays on it.
    let bg = row.shrink2(vec2(GUTTER - SPACE_SM, 1.0));
    paint_row_bg(ui, bg, &resp, is_selected);
    if is_drop_target(ui, row, entry, state, pending_drop_folder) {
        ui.painter().rect_filled(bg, RADIUS_CONTROL, p.selection_bg);
        mark_drop_target(ui, bg);
    }

    let content = row.shrink2(vec2(GUTTER, 0.0));
    let cols = ListColumns::new(content.x_range());
    let cy = row.center().y;
    let alpha = cut_alpha(state, entry);

    let icon_rect =
        Rect::from_min_size(pos2(cols.icon_x, cy - ROW_THUMB * 0.5), Vec2::splat(ROW_THUMB));
    paint_entry_icon(ui, icon_rect, entry, texture, FONT_ICON_ROW, alpha);

    let cached_w = if has_cached { 22.0 } else { 0.0 };
    let name = elided_galley(
        ui.painter(),
        &entry.name,
        regular(FONT_ROW_TITLE),
        with_alpha(p.text_primary, alpha),
        cols.name.span() - cached_w,
    );
    let name_right = cols.name.min + name.size().x;
    let name_elided = name.elided;
    let name_pos = pos2(cols.name.min, cy - name.size().y * 0.5);
    ui.painter().galley(name_pos, name, p.text_primary);
    if has_cached {
        paint_icon(ui, pos2(name_right + 15.0, cy), icons::CACHE, 14.0, p.text_faint);
    }
    let after_name = egui::Rangef::new(name_right + cached_w + SPACE_MD, cols.name.max);
    paint_tags(ui, after_name, cy, &state.other_tags(entry), with_alpha(p.text_muted, alpha));

    let meta_color = with_alpha(p.text_muted, alpha);
    let meta = |x: egui::Rangef, text: &str, align| {
        let rect = Rect::from_x_y_ranges(x, row.y_range());
        paint_text(ui, rect, text, regular(FONT_ROW_META), meta_color, align);
    };
    if !entry.is_dir {
        meta(cols.size, &format_bytes(entry.size), Align::Max);
    }
    if let (Some(x), Some(time)) = (cols.modified, format_modified(entry.mod_time_millis)) {
        meta(x, &time, Align::Min);
    }
    if let Some(x) = cols.kind {
        meta(x, &type_label(entry), Align::Min);
    }

    handle_entry_pointer_interaction(&resp, entry, visible, state);
    resp.context_menu(|ui| {
        menu_style(ui);
        render_entry_action_menu(ui, entry, has_cached, state, dialogs);
    });
    let hovered = resp.contains_pointer();
    if hovered && state.dragging_entries.is_none() {
        let pointer_x = resp.hover_pos().map_or(0.0, |pos| pos.x);
        if pointer_x > cols.name.max {
            resp.on_hover_text_at_pointer(entry_details(entry, state));
        } else if pointer_x > cols.name.min && pointer_x > name_right && has_cached {
            if pointer_x < name_right + 24.0 {
                resp.on_hover_text_at_pointer("A small copy for fast viewing is cached in .img");
            }
        } else if pointer_x > cols.name.min && name_elided {
            resp.on_hover_text_at_pointer(&entry.name);
        }
    }

    let mut controls = ui.new_child(
        UiBuilder::new()
            .max_rect(row)
            .layout(Layout::left_to_right(Align::Center))
            .id_salt(("explorer_row_controls", &entry.path)),
    );
    let quiet = !is_selected && !hovered;
    controls.scope_builder(
        UiBuilder::new().max_rect(Rect::from_center_size(
            pos2(content.left() + 9.0, cy),
            Vec2::splat(CONTROL_H_SM),
        )),
        |ui| {
            if quiet {
                ui.multiply_opacity(0.7);
            }
            if checkbox(ui, is_selected).clicked() {
                state.toggle_selection(entry);
            }
        },
    );
    if !entry.is_dir {
        entry_star(ui, pos2(cols.star, cy), entry, state, hovered || is_selected, false);
    }
    controls.scope_builder(
        UiBuilder::new().max_rect(Rect::from_center_size(
            pos2(content.right() - CONTROL_H_SM * 0.5, cy),
            Vec2::splat(CONTROL_H_SM),
        )),
        |ui| {
            Btn::icon_only(BtnKind::Ghost, icons::MORE, "More actions").small().menu(ui, |ui| {
                render_entry_action_menu(ui, entry, has_cached, state, dialogs);
            });
        },
    );
}

const MAX_THUMBS_IN_FLIGHT: usize = 4;

/// The visible part and one screen more in each direction, which has its previews loaded.
fn near_screen(ui: &egui::Ui) -> Rect {
    let screen = ui.clip_rect();
    screen.expand2(vec2(0.0, screen.height()))
}

/// The small copy that the media cache has for a preview of this entry.
fn cached_preview_path(state: &DesktopAppState, entry: &FileEntry) -> Option<String> {
    let record = state.manifest_of(entry)?.entries.get(&entry.name)?;
    let thumb = record.preferred_thumbnail_file_name();
    (!thumb.is_empty()).then(|| join_path(&media_cache_dir_path(&parent_path(&entry.path)), thumb))
}

fn has_cached_copy(state: &DesktopAppState, entry: &FileEntry) -> bool {
    let record = state.manifest_of(entry).and_then(|manifest| manifest.entries.get(&entry.name));
    record.is_some_and(|r| !r.cached_file_name.is_empty())
}

/// Key of the preview of a grid tile. Starts loading it when `load` is set and nothing else does.
fn grid_thumb_key(
    state: &mut DesktopAppState,
    textures: &HashMap<String, (TextureHandle, f32)>,
    entry: &FileEntry,
    target_px: u32,
    load: bool,
) -> String {
    // If this tile has already loaded or started loading a thumbnail for this grid session,
    // keep the locked key so finishing `.img` caching never causes the tile to swap & blink.
    if let Some(key) = state.active_grid_thumb_keys.get(&entry.path) {
        if textures.contains_key(key)
            || state.decoded_thumbs.contains_key(key)
            || state.in_flight_thumbs.contains(key)
        {
            return key.clone();
        }
    }
    let remote = state.current_remote.clone();
    let cached = cached_preview_path(state, entry);
    let (key, mut ready_or_busy) =
        state.prepare_thumbnail_key(&remote, entry, target_px, cached.as_deref());
    // A video without a small picture would be downloaded as a whole.
    let load = load && (cached.is_some() || !is_video_entry(entry));
    if !ready_or_busy && load && state.in_flight_thumbs.len() < MAX_THUMBS_IN_FLIGHT {
        state.request_thumbnail(&remote, entry, target_px, cached.as_deref());
        ready_or_busy = true;
    }
    if ready_or_busy {
        state.active_grid_thumb_keys.insert(entry.path.clone(), key.clone());
    }
    key
}

/// Shape of a picture, 1 until its preview was loaded for the first time.
fn grid_aspect(
    state: &mut DesktopAppState,
    textures: &HashMap<String, (TextureHandle, f32)>,
    entry: &FileEntry,
) -> f32 {
    if let Some(aspect) = state.grid_aspects.get(&entry.path) {
        return *aspect;
    }
    let loaded = state.active_grid_thumb_keys.get(&entry.path).and_then(|key| {
        let texture = textures.get(key).map(|(_, aspect)| *aspect);
        texture.or_else(|| Some(state.decoded_thumbs.get(key)?.as_ref()?.aspect_ratio()))
    });
    if let Some(aspect) = loaded {
        state.grid_aspects.insert(entry.path.clone(), aspect);
    }
    loaded.unwrap_or(1.0)
}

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

/// Uncropped masonry grid: pictures (and videos with a poster) first, then folders and other files
/// as compact tiles. Previews load from top to bottom, the ones on the screen first.
fn render_masonry_grid(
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

    let in_subfolders = state.subfolders.is_some();
    let (mut picture_indices, mut other_indices) = partition_grid_indices(visible);
    if in_subfolders {
        // In the order of the folders, or mixed.
        (picture_indices, other_indices) = ((0..visible.len()).collect(), Vec::new());
    }
    // Videos with a poster are pictures too: they follow the images.
    other_indices.retain(|&idx| {
        let entry = &visible[idx];
        let has_poster = cached_preview_path(state, entry).is_some() && is_video_entry(entry);
        if has_poster {
            picture_indices.push(idx);
        }
        !has_poster
    });
    // Runs of pictures under one heading.
    let mut groups: Vec<(Option<String>, std::ops::Range<usize>)> = Vec::new();
    if in_subfolders && !state.is_mixed() {
        for (i, entry) in visible.iter().enumerate() {
            let folder = entry.path.trim_matches('/').rsplit_once('/').map_or("", |(folder, _)| folder);
            match groups.last_mut() {
                Some((Some(last), range)) if last == folder => range.end = i + 1,
                _ => groups.push((Some(folder.to_string()), i..i + 1)),
            }
        }
    } else if !picture_indices.is_empty() {
        groups.push((None, 0..picture_indices.len()));
    }
    let mut open_folder = None;

    // Full screen is edge to edge; otherwise the grid keeps to the page gutter.
    let side = if is_fullscreen { spacing } else { GUTTER };
    let margin = Margin {
        left: side as i8,
        right: side as i8,
        top: if is_fullscreen { side as i8 } else { 2 },
        bottom: if is_fullscreen { side as i8 } else { SPACE_LG as i8 },
    };

    egui::ScrollArea::vertical()
        .id_salt("explorer_masonry_grid_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            Frame::new().inner_margin(margin).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let avail = ui.available_width();
                let total_gap = spacing * (cols as f32 - 1.0);
                let col_w = ((avail - total_gap) / cols as f32).max(48.0);
                let style = TileStyle {
                    col_w,
                    radius: if cfg.spacing_px == 0 { CornerRadius::ZERO } else { RADIUS_CARD },
                    caption_h: match cfg.show_labels {
                        true if col_w >= 200.0 => 52.0,
                        true => 32.0,
                        false => 0.0,
                    },
                };
                let near = near_screen(ui);
                let mut soon = Vec::new();
                for (n, (folder, range)) in groups.iter().enumerate() {
                    if let Some(folder) = folder {
                        if n > 0 {
                            ui.add_space(SPACE_LG);
                        }
                        if render_folder_heading(ui, state, folder, range.len()) {
                            open_folder = Some(folder.clone());
                        }
                    }
                    let pictures = &picture_indices[range.clone()];
                    let heights: Vec<f32> = pictures
                        .iter()
                        .map(|&idx| {
                            let aspect = grid_aspect(state, textures, &visible[idx]);
                            media_height(col_w, aspect) + style.caption_h
                        })
                        .collect();
                    let buckets = assign_masonry_columns(&heights, cols, spacing);
                    let mut tiles = Vec::with_capacity(heights.len());
                    let mut total_h = 0.0_f32;
                    for (col, bucket) in buckets.iter().enumerate() {
                        let x = col as f32 * (col_w + spacing);
                        let mut y = 0.0;
                        for &i in bucket {
                            let rect = Rect::from_min_size(pos2(x, y), vec2(col_w, heights[i]));
                            total_h = total_h.max(rect.bottom());
                            tiles.push((pictures[i], rect));
                            y = rect.bottom() + spacing;
                        }
                    }
                    let (area, _) = ui.allocate_exact_size(vec2(avail, total_h), Sense::hover());
                    if !near.intersects(area) {
                        ui.skip_ahead_auto_ids(tiles.len());
                        continue;
                    }
                    for (idx, rect) in tiles {
                        let rect = rect.translate(area.min.to_vec2());
                        let entry = &visible[idx];
                        if !ui.is_rect_visible(rect) {
                            ui.skip_ahead_auto_ids(1);
                            if near.intersects(rect) {
                                soon.push(entry);
                            }
                            continue;
                        }
                        let key = grid_thumb_key(state, textures, entry, target_px, true);
                        let media = TileMedia {
                            texture: textures.get(&key),
                            has_cached: has_cached_copy(state, entry),
                        };
                        state.thumb_used.insert(key, state.frame);
                        render_masonry_tile(
                            ui, rect, entry, visible, &media, &style, state, dialogs,
                        );
                    }
                }
                for entry in soon {
                    let key = grid_thumb_key(state, textures, entry, target_px, true);
                    state.thumb_used.insert(key, state.frame);
                }
                // Not for whole trees: many of their pictures may never be looked at, and folders
                // without a media cache would download the originals.
                if !in_subfolders {
                    preload_grid(state, textures, visible, &picture_indices, target_px);
                }

                if other_indices.is_empty() {
                    return;
                }
                if !picture_indices.is_empty() {
                    ui.add_space(SPACE_LG);
                    section_title(ui, "Folders and other files", Some(other_indices.len()));
                    ui.add_space(SPACE_SM);
                }
                // As many columns as chosen for the pictures, as long as names stay readable.
                let gap = spacing.clamp(SPACE_SM, SPACE_LG);
                let fit = |min_w: f32| ((avail + gap) / (min_w + gap)).floor().max(1.0) as usize;
                let cols = cols.clamp(fit(340.0), fit(210.0));
                let w = (avail - gap * (cols as f32 - 1.0)) / cols as f32;
                let rows = other_indices.len().div_ceil(cols) as f32;
                let total_h = rows * (COMPACT_TILE_H + gap) - gap;
                let (area, _) = ui.allocate_exact_size(vec2(avail, total_h), Sense::hover());
                for (i, &idx) in other_indices.iter().enumerate() {
                    let offset = vec2(
                        (i % cols) as f32 * (w + gap),
                        (i / cols) as f32 * (COMPACT_TILE_H + gap),
                    );
                    let rect = Rect::from_min_size(area.min + offset, vec2(w, COMPACT_TILE_H));
                    if !ui.is_rect_visible(rect) {
                        ui.skip_ahead_auto_ids(1);
                        continue;
                    }
                    let media = TileMedia {
                        texture: None,
                        has_cached: has_cached_copy(state, &visible[idx]),
                    };
                    render_compact_tile(
                        ui,
                        rect,
                        &visible[idx],
                        visible,
                        &media,
                        state,
                        dialogs,
                        pending_drop_folder,
                    );
                }
            });
        });
    if let Some(folder) = open_folder {
        state.navigate_to(&folder);
    }
}

/// Name of a folder above its pictures. Returns whether it was clicked, to open the folder.
fn render_folder_heading(ui: &mut egui::Ui, state: &DesktopAppState, folder: &str, files: usize) -> bool {
    let p = ThemePalette::of(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
    let inside = folder.strip_prefix(&state.current_path).map_or(folder, |rest| rest.trim_matches('/'));
    let name = match inside {
        "" if folder.is_empty() => state.current_remote.clone(),
        "" => format!("{} (this folder)", folder.rsplit('/').next().unwrap_or(folder)),
        inside => inside.split('/').collect::<Vec<_>>().join(" / "),
    };
    let cy = rect.center().y;
    let galley = elided_galley(ui.painter(), &name, medium(FONT_ROW_TITLE), p.text_primary, rect.width() - 110.0);
    let width = 28.0 + galley.size().x;
    let click = Rect::from_min_size(rect.min, vec2(width + SPACE_SM, rect.height()));
    let resp = ui.interact(click, Id::new(("folder_heading", folder)), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Link, true, name.as_str()));
    let color = if resp.hovered() { p.accent_primary } else { p.text_primary };
    paint_icon(ui, pos2(rect.left() + 10.0, cy), icons::FOLDER, 18.0, if resp.hovered() { color } else { p.text_muted });
    ui.painter().galley_with_override_text_color(pos2(rect.left() + 28.0, cy - galley.size().y * 0.5), galley, color);
    let number = rect.with_min_x(rect.left() + width + SPACE_MD);
    paint_text(ui, number, &files.to_string(), regular(FONT_ROW_META), p.text_muted, Align::Min);
    resp.on_hover_text("Open this folder").clicked()
}

/// Loads the rest of the folder from top to bottom while the screen is complete, as long as that
/// doesn't take much memory.
fn preload_grid(
    state: &mut DesktopAppState,
    textures: &HashMap<String, (TextureHandle, f32)>,
    visible: &[FileEntry],
    pictures: &[usize],
    target_px: u32,
) {
    let list = visible.as_ptr() as usize;
    if (state.grid_preloaded.0, state.grid_preloaded.1) != (list, target_px) {
        state.grid_preloaded = (list, target_px, 0);
    }
    while state.in_flight_thumbs.len() < MAX_THUMBS_IN_FLIGHT
        && state.thumb_bytes < MAX_THUMB_BYTES / 2
        && state.grid_preloaded.2 < pictures.len()
    {
        let entry = &visible[pictures[state.grid_preloaded.2]];
        state.grid_preloaded.2 += 1;
        grid_thumb_key(state, textures, entry, target_px, true);
    }
}

/// Height of a picture in a column of this width.
fn media_height(col_w: f32, aspect: f32) -> f32 {
    (col_w / aspect.clamp(0.25, 4.0)).max(48.0).round()
}

/// How the picture tiles of the current grid are drawn.
struct TileStyle {
    col_w: f32,
    radius: CornerRadius,
    /// Height of the caption; 0 without file names.
    caption_h: f32,
}

impl TileStyle {
    /// Size below the name.
    fn two_lines(&self) -> bool {
        self.caption_h > 40.0
    }
    /// Menu button inside the caption instead of over the picture.
    fn caption_menu(&self) -> bool {
        self.caption_h > 0.0 && self.col_w >= 150.0
    }
}

/// What a tile needs to know about its entry besides the entry itself.
struct TileMedia<'a> {
    texture: Option<&'a (TextureHandle, f32)>,
    has_cached: bool,
}

fn paint_tile_ring(ui: &egui::Ui, rect: Rect, radius: CornerRadius, selected: bool, hovered: bool) {
    let p = ThemePalette::of(ui);
    let stroke = if selected {
        Stroke::new(2.0_f32, p.selection_stroke)
    } else if hovered {
        Stroke::new(2.0_f32, p.control_strong)
    } else if !p.is_dark {
        // White on near-white needs a hairline, like every card.
        Stroke::new(1.0_f32, p.border_subtle)
    } else {
        return;
    };
    ui.painter().rect_stroke(rect, radius, stroke, StrokeKind::Inside);
}

fn paint_selected_mark(ui: &egui::Ui, center: egui::Pos2, radius: f32) {
    let p = ThemePalette::of(ui);
    ui.painter().circle_filled(center, radius, p.accent_primary_btn);
    paint_icon(ui, center, icons::CHECK, radius * 1.3, p.on_accent);
}

/// Picture with its whole area visible, name and size below.
#[allow(clippy::too_many_arguments)]
fn render_masonry_tile(
    ui: &mut egui::Ui,
    rect: Rect,
    entry: &FileEntry,
    visible: &[FileEntry],
    media: &TileMedia,
    style: &TileStyle,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
) {
    let p = ThemePalette::of(ui);
    let is_selected = state.selected_paths.contains(&entry.path);
    let alpha = cut_alpha(state, entry);
    let id = Id::new(("explorer_tile", &entry.path));
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    let hovered = resp.contains_pointer();

    let fill = if is_selected { p.selection_bg } else { p.bg_card };
    ui.painter().rect_filled(rect, style.radius, fill);

    let media_rect = rect.with_max_y(rect.bottom() - style.caption_h);
    let mut media_radius = style.radius;
    if style.caption_h > 0.0 {
        media_radius.sw = 0;
        media_radius.se = 0;
    }
    if let Some((tex, _)) = media.texture {
        paint_picture(ui, media_rect, media_radius, tex, FULL_UV, alpha);
        if is_video_entry(entry) {
            let r = if style.col_w < 150.0 { 14.0 } else { 20.0 };
            ui.painter().circle_filled(media_rect.center(), r, p.media_scrim);
            paint_icon(ui, media_rect.center(), icons::PLAY, r, p.on_media);
        }
    } else {
        ui.painter().rect_filled(media_rect, media_radius, p.bg_surface_alt);
        let (icon, color) = icons::icon_for_entry(entry, &p);
        let size = (style.col_w * 0.18).clamp(20.0, 40.0);
        paint_icon(ui, media_rect.center(), icon, size, with_alpha(color, alpha));
    }
    paint_tile_ring(ui, rect, style.radius, is_selected, hovered);
    if is_selected {
        paint_selected_mark(ui, media_rect.left_top() + vec2(18.0, 18.0), 10.0);
    }

    let caption_menu = style.caption_menu();
    let mut name_elided = true;
    if style.caption_h > 0.0 {
        let caption = rect.with_min_y(media_rect.bottom());
        let pad = if style.col_w < 150.0 { SPACE_SM } else { SPACE_MD };
        let menu_w = if caption_menu { CONTROL_H_SM } else { pad - SPACE_XS };
        let text = egui::Rangef::new(caption.left() + pad, caption.right() - menu_w - SPACE_XS);
        let line = |cy: f32, text_str: &str, font, color| {
            let r = Rect::from_x_y_ranges(text, egui::Rangef::new(cy - 10.0, cy + 10.0));
            paint_text(ui, r, text_str, font, with_alpha(color, alpha), Align::Min)
        };
        let cy = caption.center().y;
        let name_cy = if style.two_lines() { cy - 9.0 } else { cy };
        name_elided = line(name_cy, &entry.name, medium(13.0), p.text_primary);
        if style.two_lines() {
            let tags = state.other_tags(entry);
            let size = format_bytes(entry.size);
            let text = if tags.is_empty() { size } else { format!("{size}, {}", tags.join(", ")) };
            line(cy + 9.0, &text, regular(FONT_ROW_META), p.text_muted);
        }
    }

    handle_entry_pointer_interaction(&resp, entry, visible, state);
    resp.context_menu(|ui| {
        menu_style(ui);
        render_entry_action_menu(ui, entry, media.has_cached, state, dialogs);
    });
    if state.dragging_entries.is_none() {
        let details = entry_details(entry, state);
        let tip = if name_elided { format!("{}\n{details}", entry.name) } else { details };
        resp.on_hover_text_at_pointer(tip);
    }

    entry_star(ui, media_rect.right_bottom() - Vec2::splat(20.0), entry, state, hovered, true);
    // Without room in the caption the menu button floats over the picture on hover.
    let button_center = if caption_menu {
        pos2(rect.right() - SPACE_XS - CONTROL_H_SM * 0.5, rect.bottom() - style.caption_h * 0.5)
    } else {
        rect.right_top() + vec2(-20.0, 20.0)
    };
    let button = Rect::from_center_size(button_center, Vec2::splat(CONTROL_H_SM));
    let mut menu_ui = ui.new_child(
        UiBuilder::new().max_rect(button).id_salt(("explorer_tile_menu", &entry.path)),
    );
    if !caption_menu {
        let open_id = id.with("menu_open");
        let was_open = ui.data(|d| d.get_temp::<bool>(open_id)).unwrap_or(false);
        if hovered || was_open {
            menu_ui.painter().rect_filled(button, RADIUS_CONTROL, p.media_scrim);
        } else {
            menu_ui.set_opacity(0.0);
        }
        let out = Btn::icon_only(BtnKind::Ghost, icons::MORE, "More actions")
            .icon_color(p.on_media)
            .small()
            .menu(&mut menu_ui, |ui| {
                render_entry_action_menu(ui, entry, media.has_cached, state, dialogs);
            });
        ui.data_mut(|d| d.insert_temp(open_id, out.inner.is_some()));
    } else {
        Btn::icon_only(BtnKind::Ghost, icons::MORE, "More actions").small().menu(
            &mut menu_ui,
            |ui| render_entry_action_menu(ui, entry, media.has_cached, state, dialogs),
        );
    }
}

/// Height of the tiles for folders and files without a picture.
const COMPACT_TILE_H: f32 = 60.0;

/// Icon, name and size in one low tile, for folders and files without a picture.
#[allow(clippy::too_many_arguments)]
fn render_compact_tile(
    ui: &mut egui::Ui,
    rect: Rect,
    entry: &FileEntry,
    visible: &[FileEntry],
    media: &TileMedia,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
    pending_drop_folder: &mut Option<(String, String)>,
) {
    let p = ThemePalette::of(ui);
    let is_selected = state.selected_paths.contains(&entry.path);
    let alpha = cut_alpha(state, entry);
    let id = Id::new(("explorer_tile", &entry.path));
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    let is_target = is_drop_target(ui, rect, entry, state, pending_drop_folder);

    let fill = if is_selected || is_target { p.selection_bg } else { p.bg_card };
    ui.painter().rect_filled(rect, RADIUS_CARD, fill);
    let selected = is_selected || is_target;
    paint_tile_ring(ui, rect, RADIUS_CARD, selected, resp.contains_pointer());

    let cy = rect.center().y;
    let icon_rect = Rect::from_center_size(pos2(rect.left() + 30.0, cy), Vec2::splat(36.0));
    paint_entry_icon(ui, icon_rect, entry, media.texture, 26.0, alpha);
    if is_selected {
        paint_selected_mark(ui, icon_rect.right_bottom() - Vec2::splat(6.0), 8.0);
    }

    let stars = if entry.is_dir { 0.0 } else { CONTROL_H_SM };
    let text = egui::Rangef::new(rect.left() + 58.0, rect.right() - CONTROL_H_SM - stars - 10.0);
    let line = |cy: f32, text_str: &str, font, color| {
        let r = Rect::from_x_y_ranges(text, egui::Rangef::new(cy - 10.0, cy + 10.0));
        paint_text(ui, r, text_str, font, with_alpha(color, alpha), Align::Min)
    };
    let name_elided = line(cy - 9.0, &entry.name, medium(13.0), p.text_primary);
    let tags = state.other_tags(entry);
    let sub = match () {
        _ if entry.is_dir => "Folder".to_owned(),
        _ if tags.is_empty() => format_bytes(entry.size),
        _ => format!("{}, {}", format_bytes(entry.size), tags.join(", ")),
    };
    line(cy + 9.0, &sub, regular(FONT_ROW_META), p.text_muted);

    handle_entry_pointer_interaction(&resp, entry, visible, state);
    resp.context_menu(|ui| {
        menu_style(ui);
        render_entry_action_menu(ui, entry, media.has_cached, state, dialogs);
    });
    if state.dragging_entries.is_none() {
        let details = entry_details(entry, state);
        let tip = if name_elided { format!("{}\n{details}", entry.name) } else { details };
        resp.on_hover_text_at_pointer(tip);
    }

    if !entry.is_dir {
        let center = pos2(rect.right() - 6.0 - CONTROL_H_SM * 1.5, cy);
        let hovered = ui.rect_contains_pointer(rect);
        entry_star(ui, center, entry, state, hovered || is_selected, false);
    }
    let button = Rect::from_center_size(
        pos2(rect.right() - 6.0 - CONTROL_H_SM * 0.5, cy),
        Vec2::splat(CONTROL_H_SM),
    );
    let mut menu_ui = ui.new_child(
        UiBuilder::new().max_rect(button).id_salt(("explorer_tile_menu", &entry.path)),
    );
    Btn::icon_only(BtnKind::Ghost, icons::MORE, "More actions")
        .small()
        .menu(&mut menu_ui, |ui| {
            render_entry_action_menu(ui, entry, media.has_cached, state, dialogs);
        });
}

fn render_background_context_menu(
    ui: &mut egui::Ui,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
) {
    menu_style(ui);
    if state.clipboard.is_some() {
        if MenuItem::new(icons::PASTE, "Paste here").shortcut("Ctrl+V").show(ui).clicked() {
            state.paste_clipboard_here();
            ui.close_menu();
        }
        menu_separator(ui);
    }
    render_new_items(ui, dialogs);
    menu_separator(ui);
    render_undo_and_refresh(ui, state);
}

fn render_entry_action_menu(
    ui: &mut egui::Ui,
    entry: &FileEntry,
    has_cached: bool,
    state: &mut DesktopAppState,
    dialogs: &mut ExplorerDialogState,
) {
    let clicked = |ui: &mut egui::Ui, item: MenuItem| {
        let clicked = item.show(ui).clicked();
        if clicked {
            ui.close_menu();
        }
        clicked
    };
    if entry.is_dir {
        if clicked(ui, MenuItem::new(icons::FOLDER_OPEN, "Open folder").shortcut("Enter")) {
            state.open_file(entry.clone(), None, false, false);
        }
        if clicked(ui, MenuItem::new(icons::DOWNLOAD, "Download folder…")) {
            if let Some(dest_dir) = rfd::FileDialog::new().pick_folder() {
                state.download_remote_entries_to_dir(vec![entry.clone()], dest_dir);
            }
        }
        if state.caches_folder(&state.current_remote, &entry.path)
            && clicked(ui, MenuItem::new(icons::CACHE, "Refresh cached copies"))
        {
            state.refresh_folder_cache(&entry.path);
        }
        let remote = state.current_remote.clone();
        let place = CacheLocation::new(&remote, &entry.path);
        let takes_part = state.caches_folder(&remote, &entry.path);
        if !state.is_local_storage(&remote) && !takes_part {
            if clicked(ui, MenuItem::new(icons::CACHE, "Cache this folder")) {
                state.choose_folder(&entry.path, true);
            }
        } else if takes_part && state.media_cache_config.locations.contains(&place) {
            if clicked(ui, MenuItem::new(icons::CANCELLED, "Stop caching this folder")) {
                state.choose_folder(&entry.path, false);
            }
        }
        // Folders that don't take part are left out anyway.
        if takes_part {
            let is_left_out = state.duplicate_config.excluded.contains(&place);
            let by_parent = !is_left_out && state.duplicate_config.excludes(&remote, &entry.path);
            let (icon, label) = if is_left_out {
                (icons::DUPLICATES, "Look for duplicates here again")
            } else {
                (icons::CANCELLED, "Leave out of duplicates")
            };
            if !by_parent && clicked(ui, MenuItem::new(icon, label)) {
                state.leave_out_of_duplicates(&remote, &entry.path, !is_left_out);
            }
        }
    } else {
        if clicked(ui, MenuItem::new(icons::OPEN, "Open").shortcut("Enter")) {
            state.open_file(entry.clone(), None, false, false);
        }
        if is_image_entry(entry)
            && clicked(ui, MenuItem::new(icons::FILE_IMAGE, "Open in built-in viewer"))
        {
            state.open_image_viewer(entry.clone(), false);
        }
        if is_video_entry(entry)
            && !state.use_builtin_video_player
            && clicked(ui, MenuItem::new(icons::FILE_VIDEO, "Play in built-in player"))
        {
            state.open_video_player(entry.clone(), false);
        }
        if has_cached && clicked(ui, MenuItem::new(icons::FILE, "Open original (full quality)")) {
            state.open_file(entry.clone(), None, false, true);
        }
        if clicked(ui, MenuItem::new(icons::OPEN_WITH, "Open with…")) {
            state.open_file(entry.clone(), None, true, false);
        }
        if clicked(ui, MenuItem::new(icons::STREAM, "Stream to VLC or mpv")) {
            state.open_file(entry.clone(), Some(OpenStrategy::HttpStream), false, false);
        }
        if clicked(ui, MenuItem::new(icons::NOTE_NEW, "Edit as text")) {
            state.open_file(entry.clone(), Some(OpenStrategy::InAppTextEditor), false, false);
        }
        if clicked(ui, MenuItem::new(icons::DOWNLOAD, "Download as…")) {
            if let Some(dest) = rfd::FileDialog::new().set_file_name(&entry.name).save_file() {
                state.download_entry_to_host_file(entry.clone(), dest);
            }
        }
    }
    if !entry.is_dir {
        menu_separator(ui);
        let label = if state.is_favorite(entry) { "Remove from favorites" } else { "Add to favorites" };
        if clicked(ui, MenuItem::new(icons::STAR, label)) {
            state.toggle_favorite(entry);
        }
        if clicked(ui, MenuItem::new(icons::TAG, "Tags…")) {
            state.open_tag_dialog(vec![entry.clone()]);
        }
    }
    menu_separator(ui);
    let select = if state.selected_paths.contains(&entry.path) { "Deselect" } else { "Select" };
    if clicked(ui, MenuItem::new(icons::CHECK, select)) {
        state.toggle_selection(entry);
    }
    if clicked(ui, MenuItem::new(icons::COPY, "Copy").shortcut("Ctrl+C")) {
        state.copy_selection_to_clipboard(ClipboardMode::Copy, Some(entry.clone()));
    }
    if clicked(ui, MenuItem::new(icons::CUT, "Cut").shortcut("Ctrl+X")) {
        state.copy_selection_to_clipboard(ClipboardMode::Cut, Some(entry.clone()));
    }
    if clicked(ui, MenuItem::new(icons::EDIT, "Rename").shortcut("F2")) {
        dialogs.rename_value = entry.name.clone();
        dialogs.rename_target = Some(entry.clone());
    }
    menu_separator(ui);
    if clicked(ui, MenuItem::new(icons::DELETE, "Delete").shortcut("Del").danger()) {
        dialogs.delete_targets = Some(vec![entry.clone()]);
    }
}
