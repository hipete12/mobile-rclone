//! Folders with the same pictures: the list of matches, and two folders next to each other.

use crate::duplicates::{CheckStep, Comparison, DuplicateGroup, DuplicatePair, SidePicture, Which};
use crate::helpers::format_bytes;
use crate::models::LOCAL_REMOTE;
use crate::state::{DesktopAppState, OpenComparison};
use crate::theme::{
    medium, regular, semibold, ThemePalette, CONTROL_H, FONT_BODY, FONT_BUTTON, FONT_ROW_META,
    FONT_ROW_TITLE, FONT_SECTION, FONT_SMALL, GUTTER, RADIUS_CARD, SPACE_LG, SPACE_MD, SPACE_SM,
    SPACE_XS,
};
use crate::ui::icons;
use crate::ui::widgets::{
    badge, banner, card, dialog, divider, elided_label, empty_state, gutter, help_text, icon_button, note,
    page_header, paint_icon, paint_text, progress_banner, segmented_fill, split_row, two_line_label, Btn,
    BtnKind, MenuItem, Tone,
};
use chrono::{Local, TimeZone};
use egui::{
    pos2, vec2, Align, Color32, CornerRadius, Frame, Layout, Margin, Rect, ScrollArea, Sense, Stroke,
    StrokeKind, TextureHandle, Ui, UiBuilder,
};
use std::collections::HashMap;
use std::sync::Arc;

type Textures = HashMap<String, (TextureHandle, f32)>;

/// Groups on the page at first, and how many more each click shows.
const GROUPS_AT_ONCE: usize = 50;
const MAX_LOADING: usize = 4;
const TILE_PX: u32 = 520;
const LARGE_PX: u32 = 1280;
const CAPTION_H: f32 = 48.0;

pub fn render_duplicates_screen(
    ctx: &egui::Context,
    ui: &mut Ui,
    state: &mut DesktopAppState,
    textures: &Textures,
) {
    let Some(mut open) = state.comparison.take() else {
        return render_list(ui, state);
    };
    let mut next = Next::Stay;
    match open.data.clone() {
        Some(data) if open.large.is_some_and(|i| i < data.pairs.len()) => {
            large_pair(ui, state, &mut open, &data, textures)
        }
        data => next = render_comparison(ui, state, &mut open, data.as_deref(), textures),
    }
    if let (Next::Stay, Some((which, folder)), Some(data)) = (&next, open.confirm, open.data.clone()) {
        next = confirm_dialog(ctx, &mut open, &data, which, folder);
    }
    match next {
        Next::Stay => state.comparison = Some(open),
        Next::Back => {}
        Next::Keep => {
            state.duplicates.keep(&[pair_of(&open)]);
            state.status_message = Some("Both folders are kept and won't be listed together again".into());
        }
        Next::ReadAgain => {
            open.changed = false;
            state.comparison = Some(open);
            state.read_comparison();
        }
        Next::Delete(which, folder) => {
            state.comparison = Some(open);
            state.delete_duplicates(which, folder);
        }
        Next::GoTo(which) => {
            let path = if which == Which::Left { &open.left } else { &open.right };
            state.open_remote(&open.remote, path);
        }
        Next::LeaveOut(which) => {
            let path = if which == Which::Left { &open.left } else { &open.right };
            state.leave_out_of_duplicates(&open.remote, path, true);
            state.status_message = Some(format!("{path} is left out from now on. Settings lists these folders"));
        }
    }
}

/// What a click on the page for two folders leads to.
enum Next {
    Stay,
    Back,
    Keep,
    ReadAgain,
    Delete(Which, bool),
    GoTo(Which),
    LeaveOut(Which),
}

fn pair_of(open: &OpenComparison) -> DuplicatePair {
    DuplicatePair {
        remote: open.remote.clone(),
        left: open.left.clone(),
        right: open.right.clone(),
        matched: 0,
        left_images: 0,
        right_images: 0,
    }
}

fn count(n: usize, one: &str, many: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {many}") }
}

fn pictures(n: usize) -> String {
    count(n, "picture", "pictures")
}

/// Never empty: the top folder of a remote has no name.
fn shown_path(path: &str) -> &str {
    if path.is_empty() { "/" } else { path }
}

fn folder_name(path: &str) -> &str {
    shown_path(path.rsplit('/').next().unwrap_or_default())
}

// ---------------------------------------------------------------------------------------------
// List
// ---------------------------------------------------------------------------------------------

fn render_list(ui: &mut Ui, state: &mut DesktopAppState) {
    let view = state.duplicates.view();
    let last = view.last_checked.and_then(|t| Local.timestamp_millis_opt(t).single());
    let subtitle = match last {
        Some(at) => match &view.checked_by {
            Some(device) => format!("Checked {} by {device}", at.format("%Y-%m-%d %H:%M")),
            None => format!("Checked {}", at.format("%Y-%m-%d %H:%M")),
        },
        None => "Folders on the same remote with the same pictures".to_string(),
    };
    let has_online = state.remotes.iter().any(|r| r.name != LOCAL_REMOTE && !state.is_local_storage(&r.name));
    let has_places = state.media_cache_config.has_places();
    let can_check = has_places && has_online;
    page_header(ui, "Duplicates", &subtitle, |ui| {
        if view.running.is_some() {
            if Btn::tonal("Stop").icon(icons::STOP).show(ui).clicked() {
                state.duplicates.stop();
            }
        } else if can_check {
            let label = if last.is_some() { "Check again" } else { "Check now" };
            if Btn::primary(label).icon(icons::SEARCH).show(ui).clicked() {
                state.duplicates.check_now();
            }
        }
    });

    gutter(ui, |ui| {
        ui.spacing_mut().item_spacing.y = SPACE_SM;
        if let Some(step) = view.running {
            let (text, detail, progress) = match step {
                CheckStep::Reading { done, known } => (
                    "Looking through your folders",
                    Some(format!("{done} of {known} folders so far")),
                    (known > 0).then(|| done as f32 / known as f32),
                ),
                CheckStep::Comparing => ("Comparing the folders", None, None),
                CheckStep::Waiting => {
                    let why = if state.jobs_suspended() {
                        "Background jobs are suspended"
                    } else {
                        "Goes on after the transfers or the video"
                    };
                    ("Waiting", Some(why.to_string()), None)
                }
            };
            progress_banner(ui, "dup_running", Tone::Info, icons::SEARCH, text, detail.as_deref(), progress, |_| {});
        } else if view.outdated && can_check {
            banner(ui, "dup_outdated", Tone::Info, icons::INFO, "Your settings have changed", Some("Check again to find more"), |_| {});
        }
        if view.last_checked.is_some() && view.not_cached > 0 {
            let text = if view.not_cached == 1 {
                "1 folder has no small copies yet and was left out".to_string()
            } else {
                format!("{} folders have no small copies yet and were left out", view.not_cached)
            };
            banner(ui, "dup_uncached", Tone::Neutral, icons::CACHE, &text, Some("Open them once to have the copies made"), |_| {});
        }
    });
    if view.groups.is_empty() {
        let (icon, title, text) = if !state.media_cache_config.enabled {
            (icons::CACHE, "Small copies are off", "Pictures are compared by their small copies. Turn them on in Settings to look for duplicates.")
        } else if !has_places {
            (icons::FOLDER, "No folders chosen", "Only folders that take part in the media cache are compared. Choose them in Settings, or in the menu of a folder.")
        } else if !has_online {
            (icons::CLOUD, "No online remotes", "Duplicates are only looked for on online remotes, never among the files on this device.")
        } else if view.last_checked.is_some() {
            (icons::SUCCESS, "No duplicates found", "No two folders on the same remote have enough of the same pictures.")
        } else {
            (icons::CACHE, "Not checked yet", "Finds folders on the same remote with the same pictures, also when they are smaller copies or in another format.")
        };
        let asks_settings = !has_places;
        empty_state(ui, icon, title, text, |ui| {
            if asks_settings && Btn::tonal("Open settings").icon(icons::SETTINGS).show(ui).clicked() {
                state.select_tab(crate::models::AppTab::Settings);
            }
        });
        return;
    }

    let limit_id = ui.id().with("groups_shown");
    let mut limit = ui.data(|d| d.get_temp(limit_id)).unwrap_or(GROUPS_AT_ONCE);
    ScrollArea::vertical().id_salt("duplicates").auto_shrink([false, false]).show(ui, |ui| {
        ui.add_space(SPACE_SM);
        gutter(ui, |ui| {
            ui.spacing_mut().item_spacing.y = SPACE_MD;
            for (i, group) in view.groups.iter().take(limit).enumerate() {
                ui.push_id(i, |ui| render_group(ui, state, group));
            }
            if view.groups.len() > limit {
                let more = format!("Show more ({})", view.groups.len() - limit);
                if Btn::tonal(more).show(ui).clicked() {
                    limit += GROUPS_AT_ONCE;
                    ui.data_mut(|d| d.insert_temp(limit_id, limit));
                }
            }
            ui.add_space(SPACE_LG);
        });
    });
}

fn render_group(ui: &mut Ui, state: &mut DesktopAppState, group: &DuplicateGroup) {
    let p = ThemePalette::of(ui);
    card(ui, |ui| {
        ui.spacing_mut().item_spacing.y = SPACE_SM;
        let title = format!("{} folders with the same pictures", group.folders.len());
        split_row(
            ui,
            "group",
            CONTROL_H,
            200.0,
            |ui| two_line_label(ui, &title, semibold(FONT_SECTION), &group.remote, regular(FONT_SMALL)),
            |ui| {
                let label = if group.folders.len() == 2 { "Keep both" } else { "Keep all" };
                let button = Btn::ghost(label).small().tooltip("Never list these folders together again");
                if button.show(ui).clicked() {
                    state.duplicates.keep_group(group);
                }
            },
        );
        for (i, pair) in group.pairs.iter().enumerate() {
            divider(ui);
            split_row(
                ui,
                ("pair", i),
                60.0,
                240.0,
                |ui| {
                    let w = ui.available_width();
                    let (rect, response) = ui.allocate_exact_size(vec2(w, 60.0), Sense::hover());
                    for (line, path) in [&pair.left, &pair.right].into_iter().enumerate() {
                        let y = rect.top() + 11.0 + line as f32 * 19.0;
                        paint_icon(ui, pos2(rect.left() + 8.0, y), icons::FOLDER, 16.0, p.icon_folder);
                        let text = Rect::from_min_max(pos2(rect.left() + 24.0, y - 9.0), pos2(rect.right(), y + 9.0));
                        // The end of a long path is what tells two folders apart.
                        let path = short_path(ui, shown_path(path), text.width());
                        paint_text(ui, text, &path, medium(FONT_ROW_TITLE), p.text_primary, Align::Min);
                    }
                    let smaller = pair.left_images.min(pair.right_images);
                    let text = format!("{} of {} match ({} %)", pair.matched, pictures(smaller), pair.percent());
                    let line = Rect::from_min_max(pos2(rect.left() + 24.0, rect.bottom() - 18.0), rect.max);
                    paint_text(ui, line, &text, regular(FONT_ROW_META), p.text_muted, Align::Min);
                    response.on_hover_text(format!("{}\n{}", shown_path(&pair.left), shown_path(&pair.right)));
                },
                |ui| {
                    if Btn::tonal("Compare").show(ui).clicked() {
                        state.compare_folders(&pair.remote, &pair.left, &pair.right);
                    }
                },
            );
        }
    });
}

/// Leaves out folders at the start of a path until the rest fits.
fn short_path(ui: &Ui, path: &str, width: f32) -> String {
    let fits = |text: &str| {
        let font = medium(FONT_ROW_TITLE);
        ui.painter().layout_no_wrap(text.to_string(), font, Color32::WHITE).size().x <= width
    };
    let (mut rest, mut text) = (path, path.to_string());
    while !fits(&text) {
        let Some((_, inner)) = rest.split_once('/') else { break };
        rest = inner;
        text = format!("…/{rest}");
    }
    text
}

// ---------------------------------------------------------------------------------------------
// Two folders
// ---------------------------------------------------------------------------------------------

fn render_comparison(
    ui: &mut Ui,
    state: &mut DesktopAppState,
    open: &mut OpenComparison,
    data: Option<&Comparison>,
    textures: &Textures,
) -> Next {
    let mut next = Next::Stay;
    let mut back = false;
    let subtitle = match data {
        Some(d) => format!("{}: {} in both", open.remote, pictures(d.pairs.len())),
        None => open.remote.clone(),
    };
    Frame::new()
        .inner_margin(Margin { left: GUTTER as i8, right: GUTTER as i8, top: 16, bottom: 12 })
        .show(ui, |ui| {
            split_row(
                ui,
                "compare_header",
                44.0,
                200.0,
                |ui| {
                    if icon_button(ui, icons::BACK, "Back to the list").clicked() {
                        back = true;
                    }
                    two_line_label(ui, "Compare folders", semibold(18.0), &subtitle, regular(FONT_SMALL));
                },
                |ui| {
                    if icon_button(ui, icons::REFRESH, "Read both folders again").clicked() && !open.is_deleting {
                        next = Next::ReadAgain;
                    }
                    Btn::icon_only(BtnKind::Ghost, icons::MORE, "More actions").menu(ui, |ui| {
                        let items = [
                            (icons::FOLDER_OPEN, "Open the left folder", Next::GoTo(Which::Left)),
                            (icons::FOLDER_OPEN, "Open the right folder", Next::GoTo(Which::Right)),
                            (icons::CANCELLED, "Always leave out the left folder", Next::LeaveOut(Which::Left)),
                            (icons::CANCELLED, "Always leave out the right folder", Next::LeaveOut(Which::Right)),
                        ];
                        for (icon, label, action) in items {
                            if MenuItem::new(icon, label).show(ui).clicked() {
                                next = action;
                                ui.close_menu();
                            }
                        }
                    });
                },
            );
        });

    if back {
        next = Next::Back;
    }

    let Some(data) = data else {
        if let Some(error) = &open.error {
            empty_state(ui, icons::ERROR, "The folders can't be read", error, |ui| {
                if Btn::tonal("Try again").icon(icons::REFRESH).show(ui).clicked() {
                    next = Next::ReadAgain;
                }
            });
        } else {
            empty_state(ui, icons::CACHE, "Reading both folders", "New pictures are compared as well, which can take a moment.", |ui| {
                ui.add(egui::Spinner::new().size(22.0));
            });
        }
        return next;
    };

    let fill = ThemePalette::of(ui).bg_surface;
    egui::TopBottomPanel::bottom("compare_actions")
        .show_separator_line(false)
        .frame(Frame::new().fill(fill).inner_margin(Margin::symmetric(GUTTER as i8, 12)))
        .show_inside(ui, |ui| {
            if open.is_deleting {
                ui.horizontal(|ui| {
                    ui.set_height(CONTROL_H);
                    ui.add(egui::Spinner::new().size(18.0));
                    ui.label("Deleting…");
                });
                return;
            }
            let can_delete = !data.pairs.is_empty();
            let rect = ui.allocate_exact_size(vec2(ui.available_width(), CONTROL_H), Sense::hover()).0;
            let mut part = |ui: &mut Ui, i: usize, layout: Layout, label: &str, action: Next| {
                let w = rect.width() / 3.0;
                let place = Rect::from_min_size(rect.min + vec2(w * i as f32, 0.0), vec2(w, CONTROL_H));
                let mut ui = ui.new_child(UiBuilder::new().max_rect(place).layout(layout).id_salt(i));
                let is_delete = !matches!(action, Next::Keep);
                ui.add_enabled_ui(can_delete || !is_delete, |ui| {
                    let button = if is_delete { Btn::danger(label).icon(icons::DELETE) } else { Btn::tonal(label) };
                    if button.show(ui).clicked() {
                        match action {
                            Next::Delete(which, folder) => open.confirm = Some((which, folder)),
                            action => next = action,
                        }
                    }
                });
            };
            let ask = |which| {
                // Everything goes only when nothing would be lost.
                Next::Delete(which, data.can_delete_folder(which) && data.rest(which).is_empty())
            };
            part(ui, 0, Layout::left_to_right(Align::Center), "Delete left…", ask(Which::Left));
            part(ui, 1, Layout::top_down(Align::Center), "Keep both", Next::Keep);
            part(ui, 2, Layout::right_to_left(Align::Center), "Delete right…", ask(Which::Right));
        });

    gutter(ui, |ui| {
        ui.spacing_mut().item_spacing.y = SPACE_SM;
        if let Some(error) = &open.error {
            banner(ui, "compare_error", Tone::Danger, icons::ERROR, "The folders can't be read again", Some(error), |_| {});
        }
        if open.changed {
            let detail = "Nothing more was deleted. This is what is in them now.";
            banner(ui, "compare_changed", Tone::Warn, icons::WARNING, "Something in the folders has changed", Some(detail), |_| {});
        }
        let col_w = column_width(ui.available_width());
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 62.0), Sense::hover());
        for which in [Which::Left, Which::Right] {
            let side = data.side(which);
            let x = if which == Which::Left { rect.left() } else { rect.right() - col_w };
            let place = Rect::from_min_size(pos2(x, rect.top()), vec2(col_w, 62.0));
            side_header(ui, place, which, side.path.as_str(), &side_details(data, which));
        }
    });

    ScrollArea::vertical().id_salt(("compare", &open.left, &open.right)).auto_shrink([false, false]).show(ui, |ui| {
        gutter(ui, |ui| {
            ui.spacing_mut().item_spacing.y = SPACE_SM;
            for i in 0..data.pairs.len() {
                let (l, r) = data.pairs[i];
                let better = data.better(i);
                let tiles = [Some(&data.left.pictures[l]), Some(&data.right.pictures[r])];
                if picture_row(ui, state, textures, &open.remote, tiles, better) {
                    open.large = Some(i);
                }
            }
            let rows = data.left_only.len().max(data.right_only.len());
            if rows > 0 {
                ui.add_space(SPACE_MD);
                let p = ThemePalette::of(ui);
                elided_label(ui, "Only in one of the folders", semibold(FONT_SECTION), p.text_primary);
                help_text(ui, "These pictures have no match, so the ones next to each other don't belong together.");
                for i in 0..rows {
                    let tiles = [
                        data.left_only.get(i).map(|&l| &data.left.pictures[l]),
                        data.right_only.get(i).map(|&r| &data.right.pictures[r]),
                    ];
                    picture_row(ui, state, textures, &open.remote, tiles, None);
                }
            }
            ui.add_space(SPACE_LG);
        });
    });
    next
}

fn column_width(width: f32) -> f32 {
    (width - SPACE_MD) * 0.5
}

fn side_details(data: &Comparison, which: Which) -> String {
    let side = data.side(which);
    let rest = data.rest(which);
    let mut parts = vec![pictures(side.pictures.len()), format_bytes(side.total_size())];
    if side.unchecked > 0 {
        parts.push(format!("{} not checked", side.unchecked));
    }
    if rest.videos > 0 {
        parts.push(count(rest.videos, "video", "videos"));
    }
    if rest.others > 0 {
        parts.push(count(rest.others, "other file", "other files"));
    }
    if side.has_folders() {
        parts.push("has folders inside".to_string());
    }
    parts.join(" · ")
}

fn side_header(ui: &mut Ui, rect: Rect, which: Which, path: &str, details: &str) {
    let p = ThemePalette::of(ui);
    ui.painter().rect_filled(rect, RADIUS_CARD, p.bg_card);
    if !p.is_dark {
        ui.painter().rect_stroke(rect, RADIUS_CARD, Stroke::new(1.0_f32, p.border_subtle), StrokeKind::Inside);
    }
    let inner = rect.shrink2(vec2(SPACE_MD, SPACE_SM));
    let line = |y: f32, h: f32| Rect::from_min_size(inner.min + vec2(0.0, y), vec2(inner.width(), h));
    let name = if which == Which::Left { "Left" } else { "Right" };
    let title = format!("{name}: {}", folder_name(path));
    paint_text(ui, line(0.0, 16.0), &title, medium(FONT_BUTTON), p.text_primary, Align::Min);
    let path_text = short_path(ui, shown_path(path), inner.width());
    paint_text(ui, line(16.0, 15.0), &path_text, regular(FONT_SMALL), p.text_muted, Align::Min);
    paint_text(ui, line(31.0, 15.0), details, regular(FONT_SMALL), p.text_muted, Align::Min);
    let response = ui.interact(rect, ui.id().with(("side", name)), Sense::hover());
    response.on_hover_text(format!("{}\n{details}", shown_path(path)));
}

/// Two pictures next to each other. Returns whether the row was clicked.
fn picture_row(
    ui: &mut Ui,
    state: &mut DesktopAppState,
    textures: &Textures,
    remote: &str,
    tiles: [Option<&SidePicture>; 2],
    better: Option<Which>,
) -> bool {
    let p = ThemePalette::of(ui);
    let col_w = column_width(ui.available_width());
    let media_h = (col_w * 0.68).clamp(110.0, 340.0);
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), media_h + CAPTION_H), Sense::click());
    let screen = ui.clip_rect();
    if !screen.expand2(vec2(0.0, screen.height())).intersects(rect) {
        return false;
    }
    let is_visible = ui.is_rect_visible(rect);
    for (which, tile) in [Which::Left, Which::Right].into_iter().zip(tiles) {
        let Some(picture) = tile else { continue };
        let x = if which == Which::Left { rect.left() } else { rect.right() - col_w };
        let tile = Rect::from_min_size(pos2(x, rect.top()), vec2(col_w, rect.height()));
        let key = preview(state, remote, picture, TILE_PX);
        if !is_visible {
            continue;
        }
        ui.painter().rect_filled(tile, RADIUS_CARD, p.bg_card);
        let media = tile.with_max_y(tile.top() + media_h);
        let radius = CornerRadius { sw: 0, se: 0, ..RADIUS_CARD };
        ui.painter().rect_filled(media, radius, p.bg_surface_alt);
        paint_preview(ui, media, textures.get(&key), picture, p.text_muted);
        let is_better = better == Some(which);
        let hovered = response.hovered();
        if hovered || !p.is_dark {
            let color = if hovered { p.control_strong } else { p.border_subtle };
            ui.painter().rect_stroke(tile, RADIUS_CARD, Stroke::new(1.0_f32, color), StrokeKind::Inside);
        }
        let caption = Rect::from_min_max(pos2(tile.left() + SPACE_MD, media.bottom()), tile.max - vec2(SPACE_MD, 0.0));
        let name_w = if is_better { (caption.width() - 78.0).max(40.0) } else { caption.width() };
        let line = |y: f32, w: f32| Rect::from_min_size(caption.min + vec2(0.0, y), vec2(w, 18.0));
        paint_text(ui, line(6.0, name_w), &picture.entry.name, medium(13.0), p.text_primary, Align::Min);
        paint_text(ui, line(24.0, name_w), &picture_details(picture), regular(FONT_ROW_META), p.text_muted, Align::Min);
        if is_better {
            let place = Rect::from_min_max(pos2(caption.right() - 72.0, caption.top()), caption.max);
            let layout = Layout::right_to_left(Align::Center);
            let mut ui = ui.new_child(UiBuilder::new().max_rect(place).layout(layout).id_salt("better"));
            badge(&mut ui, Tone::Secure, "", "Better").on_hover_text("Has more detail than the other one");
        }
    }
    let is_pair = tiles.iter().all(Option::is_some);
    let names = tiles.into_iter().flatten().map(|t| t.entry.name.as_str()).collect::<Vec<_>>().join("\n");
    response.on_hover_text_at_pointer(names).clicked() && is_pair
}

fn picture_details(picture: &SidePicture) -> String {
    let size = format_bytes(picture.entry.size);
    if picture.width > 0 && picture.height > 0 {
        format!("{} × {} · {size}", picture.width, picture.height)
    } else {
        size
    }
}

/// Key of the preview, which starts loading unless enough others do.
fn preview(state: &mut DesktopAppState, remote: &str, picture: &SidePicture, px: u32) -> String {
    let (entry, copy) = (&picture.entry, picture.copy.as_deref());
    let (key, ready_or_busy) = state.prepare_thumbnail_key(remote, entry, px, copy);
    if !ready_or_busy && state.in_flight_thumbs.len() < MAX_LOADING {
        state.request_thumbnail(remote, entry, px, copy);
    }
    state.thumb_used.insert(key.clone(), state.frame);
    key
}

fn paint_preview(ui: &Ui, area: Rect, texture: Option<&(TextureHandle, f32)>, picture: &SidePicture, color: Color32) {
    let Some((texture, aspect)) = texture else {
        let (icon, _) = icons::icon_for_entry(&picture.entry, &ThemePalette::of(ui));
        return paint_icon(ui, area.center(), icon, 28.0, color);
    };
    let aspect = aspect.max(0.05);
    let size = if aspect > area.width() / area.height() {
        vec2(area.width(), area.width() / aspect)
    } else {
        vec2(area.height() * aspect, area.height())
    };
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    ui.painter().image(texture.id(), Rect::from_center_size(area.center(), size), uv, Color32::WHITE);
}

/// One matching pair over the whole page.
fn large_pair(
    ui: &mut Ui,
    state: &mut DesktopAppState,
    open: &mut OpenComparison,
    data: &Arc<Comparison>,
    textures: &Textures,
) {
    let last = data.pairs.len() - 1;
    let at = open.large.unwrap_or(0).min(last);
    let mut to = Some(at);
    let (back, forward) = ui.input(|i| (i.key_pressed(egui::Key::ArrowLeft), i.key_pressed(egui::Key::ArrowRight)));
    page_header(ui, &format!("Match {} of {}", at + 1, last + 1), &open.remote, |ui| {
        let previous = ui.add_enabled_ui(at > 0, |ui| icon_button(ui, icons::CARET_LEFT, "Previous match")).inner;
        let following = ui.add_enabled_ui(at < last, |ui| icon_button(ui, icons::CARET_RIGHT, "Next match")).inner;
        if (previous.clicked() || back) && at > 0 {
            to = Some(at - 1);
        }
        if (following.clicked() || forward) && at < last {
            to = Some(at + 1);
        }
        if icon_button(ui, icons::CLOSE, "Back to all matches").clicked() {
            to = None;
        }
    });
    open.large = to;

    let p = ThemePalette::of(ui);
    let better = data.better(at);
    let pair = |i: usize| (&data.left.pictures[data.pairs[i].0], &data.right.pictures[data.pairs[i].1]);
    let (l, r) = pair(at);
    let area = ui.available_rect_before_wrap().shrink2(vec2(GUTTER, 0.0));
    let col_w = column_width(area.width());
    for (which, picture) in [(Which::Left, l), (Which::Right, r)] {
        let x = if which == Which::Left { area.left() } else { area.right() - col_w };
        let column = Rect::from_min_max(pos2(x, area.top()), pos2(x + col_w, area.bottom() - SPACE_MD));
        let media = column.with_max_y(column.bottom() - 62.0);
        ui.painter().rect_filled(media, RADIUS_CARD, p.bg_surface);
        let key = preview(state, &open.remote, picture, LARGE_PX);
        paint_preview(ui, media, textures.get(&key), picture, p.text_muted);
        let line = |y: f32| Rect::from_min_size(pos2(x, media.bottom() + y), vec2(col_w, 18.0));
        paint_text(ui, line(6.0), &picture.entry.name, medium(FONT_BODY), p.text_primary, Align::Min);
        let details = match better {
            Some(b) if b == which => format!("{} · better version", picture_details(picture)),
            _ => picture_details(picture),
        };
        paint_text(ui, line(24.0), &details, regular(FONT_SMALL), p.text_muted, Align::Min);
        let path = short_path(ui, shown_path(&data.side(which).path), col_w);
        paint_text(ui, line(41.0), &path, regular(FONT_SMALL), p.text_muted, Align::Min);
    }
    if at < last {
        let (l, r) = pair(at + 1);
        preview(state, &open.remote, l, LARGE_PX);
        preview(state, &open.remote, r, LARGE_PX);
    }
}

// ---------------------------------------------------------------------------------------------
// Deleting
// ---------------------------------------------------------------------------------------------

fn confirm_dialog(
    ctx: &egui::Context,
    open: &mut OpenComparison,
    data: &Comparison,
    which: Which,
    folder: bool,
) -> Next {
    let side = data.side(which);
    let rest = data.rest(which);
    let can_delete_folder = data.can_delete_folder(which);
    let mut whole = folder && can_delete_folder;
    let matched = data.pairs.len();
    let better = (0..matched).filter(|&i| data.better(i) == Some(which)).count();
    let (mut confirmed, mut cancelled) = (false, false);
    let was_whole = whole;
    let title = format!("Delete from {}?", folder_name(&side.path));
    let out = dialog(
        ctx,
        "delete_duplicates",
        &title,
        480.0,
        |ui| {
            help_text(ui, &format!("{}:/{}", data.remote, side.path));
            if can_delete_folder {
                let options = [(false, "Only the matching pictures"), (true, "The whole folder")];
                segmented_fill(ui, &mut whole, &options);
            }
            ui.add_space(SPACE_XS);
            let kept = shown_path(&data.side(which.other()).path);
            if whole {
                let files = matched + rest.pictures + rest.videos + rest.others;
                ui.label(format!("Deletes the folder with {}.", count(files, "file", "files")));
            } else {
                ui.label(format!("Deletes {}. Everything else in the folder stays.", pictures(matched)));
            }
            help_text(ui, &format!("The matching pictures in {kept} are kept."));
            if !can_delete_folder {
                note(ui, Tone::Info, "There are other folders inside, so only the matching pictures can be deleted.");
            }
            if whole && !rest.is_empty() {
                let parts = [
                    (rest.pictures > 0).then(|| pictures(rest.pictures)),
                    (rest.videos > 0).then(|| count(rest.videos, "video", "videos")),
                    (rest.others > 0).then(|| count(rest.others, "other file", "other files")),
                ];
                let parts: Vec<String> = parts.into_iter().flatten().collect();
                note(ui, Tone::Danger, &format!("Also deletes files without a match: {}.", parts.join(", ")));
                let mut names = rest.names.iter().take(6).cloned().collect::<Vec<_>>().join("\n");
                if rest.names.len() > 6 {
                    names.push_str(&format!("\nand {} more", rest.names.len() - 6));
                }
                help_text(ui, &names);
            }
            if whole && side.has_tags {
                note(ui, Tone::Warn, "Files here have tags or are favorites. That is deleted with the folder.");
            }
            if better > 0 {
                let text = if better == 1 {
                    "1 picture here is the better version of the two.".to_string()
                } else {
                    format!("{better} pictures here are the better version of the two.")
                };
                note(ui, Tone::Warn, &text);
            }
            help_text(ui, "Some storages have a trash to get files back from, others don't.");
        },
        |ui| {
            let label = if was_whole { "Delete folder".to_string() } else { format!("Delete {}", pictures(matched)) };
            confirmed = Btn::danger_filled(label).show(ui).clicked();
            cancelled = Btn::ghost("Cancel").show(ui).clicked();
        },
    );
    open.confirm = Some((which, whole));
    if out.close || cancelled {
        open.confirm = None;
    } else if confirmed {
        open.confirm = None;
        return Next::Delete(which, was_whole);
    }
    Next::Stay
}
