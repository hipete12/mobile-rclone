//! The star, the window for the tags of files, and the filter by tags.

use crate::helpers::parent_path;
use crate::models::{FileEntry, SortOrder};
use crate::state::{DesktopAppState, TagDialog, TagShare};
use crate::tags::{clean_tag, same_tag, TagCondition, TagFilter, TagTest, FAVORITE};
use crate::theme::*;
use crate::ui::icons;
use crate::ui::widgets::*;
use egui::{pos2, vec2, Align, Color32, Id, Mesh, Rect, Response, Sense, Shape, Stroke, UiBuilder, Vec2};

/// How a tag is called on the screen.
pub fn tag_label(tag: &str) -> &str {
    if same_tag(tag, FAVORITE) { "Favorites" } else { tag }
}

fn tag_icon(tag: &str) -> &'static str {
    if same_tag(tag, FAVORITE) { icons::STAR } else { icons::TAG }
}

/// A star, filled for favorites. The icon font only has the outline.
pub fn paint_star(ui: &egui::Ui, center: egui::Pos2, size: f32, filled: bool, color: Color32) {
    if !filled {
        paint_icon(ui, center, icons::STAR, size, color);
        return;
    }
    let corner = |i: usize| {
        let radius = if i % 2 == 0 { size * 0.46 } else { size * 0.22 };
        let angle = std::f32::consts::PI * (i as f32 / 5.0 - 0.5);
        center + vec2(0.0, size * 0.03) + radius * Vec2::angled(angle)
    };
    let corners: Vec<_> = (0..10).map(corner).collect();
    let mut mesh = Mesh::default();
    mesh.colored_vertex(center, color);
    for (i, at) in corners.iter().enumerate() {
        mesh.colored_vertex(*at, color);
        mesh.add_triangle(0, i as u32 + 1, (i as u32 + 1) % 10 + 1);
    }
    ui.painter().add(Shape::mesh(mesh));
    // Smooths the edges.
    ui.painter().add(Shape::closed_line(corners, Stroke::new(size * 0.09, color)));
}

fn star_color(p: &ThemePalette) -> Color32 {
    if p.is_dark { p.accent_amber } else { Color32::from_rgb(0xC9, 0x84, 0x00) }
}

fn star_tip(on: bool) -> &'static str {
    if on { "Remove from favorites" } else { "Add to favorites" }
}

/// The star on a file of the list or the grid. While it is off it only shows under the pointer.
pub fn entry_star(
    ui: &mut egui::Ui,
    center: egui::Pos2,
    entry: &FileEntry,
    state: &mut DesktopAppState,
    hovered: bool,
    on_picture: bool,
) {
    let on = state.is_favorite(entry);
    let rect = Rect::from_center_size(center, Vec2::splat(CONTROL_H_SM));
    let star_ui = ui.new_child(UiBuilder::new().max_rect(rect).id_salt(("star", &entry.path)));
    let resp = star_ui.interact(rect, Id::new(("explorer_star", &entry.path)), Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, on, format!("Favorite: {}", entry.name))
    });
    let p = ThemePalette::of(ui);
    if on || hovered || resp.has_focus() {
        if on_picture {
            ui.painter().circle_filled(center, 14.0, p.media_scrim);
        } else if resp.hovered() {
            ui.painter().rect_filled(rect, RADIUS_CONTROL, p.hover);
        }
        let color = match on {
            true if on_picture => star_color(&ThemePalette::DARK),
            true => star_color(&p),
            false if on_picture => p.on_media,
            false => p.text_muted,
        };
        paint_star(ui, center, 18.0, on, color);
    }
    if resp.clicked() {
        state.toggle_favorite(entry);
    }
    resp.on_hover_text(star_tip(on));
}

/// The star in the bar of the picture viewer and the video player.
pub fn bar_star(ui: &mut egui::Ui, on: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(CONTROL_H), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, on, "Favorite"));
    let p = ThemePalette::of(ui);
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(rect, RADIUS_CONTROL, p.hover);
    }
    let color = if on { star_color(&p) } else { p.text_primary };
    paint_star(ui, rect.center(), 20.0, on, color);
    resp.on_hover_text(star_tip(on))
}

/// Shows and changes the tags of one or more files. It can be open over every screen.
pub fn render_tag_dialog(ctx: &egui::Context, state: &mut DesktopAppState) {
    let Some(TagDialog { files, mut new_tag }) = state.tag_dialog.take() else { return };
    let title = match files.as_slice() {
        [one] => format!("Tags of {}", one.name),
        many => format!("Tags of {} files", many.len()),
    };
    let mut change: Option<(String, bool)> = None;
    let mut forget: Option<String> = None;
    let mut done = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    let mut listed = state.listed_tags();
    if !listed.iter().any(|tag| same_tag(tag, FAVORITE)) {
        listed.insert(0, FAVORITE.to_string());
    }
    let mut suggested = state.suggested_tags();
    suggested.retain(|tag| !same_tag(tag, FAVORITE));

    let out = dialog(
        ctx,
        "tags",
        &title,
        460.0,
        |ui| {
            if let Some(why) = files.iter().find_map(|e| state.tags.errors.get(&parent_path(&e.path))) {
                note(ui, Tone::Danger, why);
            }
            let typed = clean_tag(&new_tag);
            let (entered, _) = split_row(
                ui,
                "new_tag",
                CONTROL_H,
                120.0,
                |ui| {
                    let input = TextInput::new(&mut new_tag).hint("New tag, for example beach").show(ui);
                    input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
                },
                |ui| {
                    if ui.add_enabled(typed.is_ok(), Btn::tonal("Add").icon(icons::ADD)).clicked() {
                        change = typed.clone().ok().map(|tag| (tag, true));
                    }
                },
            );
            if entered {
                change = typed.clone().ok().map(|tag| (tag, true));
            }
            if let (Err(why), false) = (&typed, new_tag.trim().is_empty()) {
                note(ui, Tone::Danger, why);
            }
            ui.add_space(SPACE_XS);
            for tag in &listed {
                if let Some(on) = tag_row(ui, state, &files, tag) {
                    change = Some((tag.clone(), on));
                }
            }
            if !suggested.is_empty() {
                ui.add_space(SPACE_SM);
                section_title(ui, "Used in other folders", None);
                for tag in &suggested {
                    split_row(
                        ui,
                        ("suggested", tag),
                        CONTROL_H,
                        100.0,
                        |ui| tag_name(ui, tag, None),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = SPACE_XS;
                            if Btn::ghost("Add").small().show(ui).clicked() {
                                change = Some((tag.clone(), true));
                            }
                            if icon_button_small(ui, icons::CLOSE, "Don't suggest this tag any more").clicked() {
                                forget = Some(tag.clone());
                            }
                        },
                    );
                }
            }
        },
        |ui| done |= Btn::primary("Done").show(ui).clicked(),
    );
    if let Some((tag, on)) = change {
        if same_tag(&tag, new_tag.trim()) {
            new_tag.clear();
        }
        state.set_tag(&files, &tag, on);
    }
    if let Some(tag) = forget {
        state.forget_suggested_tag(&tag);
    }
    if !done && !out.close {
        state.tag_dialog = Some(TagDialog { files, new_tag });
    }
}

fn tag_name(ui: &mut egui::Ui, tag: &str, state: Option<&str>) {
    let p = ThemePalette::of(ui);
    ui.spacing_mut().item_spacing.x = 10.0;
    let (r, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
    let icon_color = if state.is_some() { p.accent_primary } else { p.text_faint };
    if same_tag(tag, FAVORITE) {
        let color = if state.is_some() { star_color(&p) } else { p.text_faint };
        paint_star(ui, r.center(), 18.0, state.is_some(), color);
    } else {
        paint_icon(ui, r.center(), icons::TAG, 18.0, icon_color);
    }
    let name = if same_tag(tag, FAVORITE) { "Favorite" } else { tag };
    two_line_label(ui, name, medium(FONT_BODY), "", regular(FONT_SMALL));
}

/// One tag with what the files have now. Returns whether to add or remove it.
fn tag_row(ui: &mut egui::Ui, state: &DesktopAppState, files: &[FileEntry], tag: &str) -> Option<bool> {
    let share = state.tag_share(files, tag);
    let text = match (share, files) {
        (TagShare::None, _) => None,
        (TagShare::All, [one]) => match state.tag_value(one, tag) {
            value if value < 1.0 => Some(format!("{value}")),
            _ => Some("Set".to_string()),
        },
        (TagShare::All, _) => Some("On all".to_string()),
        (TagShare::Some(n), many) => Some(format!("On {n} of {}", many.len())),
    };
    let mut change = None;
    split_row(
        ui,
        ("tag", tag),
        CONTROL_H,
        100.0,
        |ui| tag_name(ui, tag, text.as_deref()),
        |ui| {
            ui.spacing_mut().item_spacing.x = SPACE_XS;
            if let Some(text) = &text {
                badge(ui, if share == TagShare::All { Tone::Info } else { Tone::Neutral }, "", text);
                ui.add_space(SPACE_XS);
            }
            // Both are always there: to add it to all files, or to remove it from all.
            if Btn::ghost("Add").small().active(share == TagShare::All).show(ui).clicked() {
                change = Some(true);
            }
            if Btn::ghost("Remove").small().show(ui).clicked() {
                change = Some(false);
            }
        },
    );
    change
}

/// The button in the toolbar for showing only files with a tag.
pub fn render_tag_filter_button(
    ui: &mut egui::Ui,
    state: &mut DesktopAppState,
    draft: &mut Option<FilterDraft>,
    roomy: bool,
) {
    let active = state.tags.filter.is_some();
    let button = if roomy {
        Btn::tonal("Tags").icon(icons::TAG).tooltip("Show only files with a tag")
    } else {
        Btn::icon_only(BtnKind::Tonal, icons::TAG, "Show only files with a tag")
    };
    button.active(active).menu(ui, |ui| {
        let tags = state.listed_tags();
        if tags.is_empty() {
            let text = egui::RichText::new("No file here has a tag yet").color(ThemePalette::of(ui).text_muted);
            ui.add_space(SPACE_XS);
            ui.label(text);
            ui.add_space(SPACE_XS);
            return;
        }
        let shown = state.tags.filter.as_ref().and_then(|f| f.single_tag().map(str::to_string));
        for tag in &tags {
            let is_shown = shown.as_ref().is_some_and(|shown| same_tag(shown, tag));
            if MenuItem::choice(is_shown, tag_label(tag)).icon(tag_icon(tag)).show(ui).clicked() {
                state.set_tag_filter((!is_shown).then(|| TagFilter::has(tag)));
                ui.close_menu();
            }
        }
        menu_separator(ui);
        if MenuItem::new(icons::ADJUST, "Several tags or values…").show(ui).clicked() {
            *draft = Some(FilterDraft::new(state.tags.filter.as_ref(), &tags));
            ui.close_menu();
        }
        if active && MenuItem::new(icons::CLOSE, "Show all files").show(ui).clicked() {
            state.set_tag_filter(None);
            ui.close_menu();
        }
    });
}

/// The orders in the Sort menu.
pub fn render_sort_items(ui: &mut egui::Ui, state: &mut DesktopAppState) {
    let by_tag = state.tags.sort_by.clone();
    for order in SortOrder::ALL {
        let chosen = by_tag.is_none() && state.sort_order == order;
        if MenuItem::choice(chosen, order.label()).show(ui).clicked() {
            state.sort_by(order);
            ui.close_menu();
        }
    }
    let tags = state.listed_tags();
    if tags.is_empty() {
        return;
    }
    menu_separator(ui);
    for tag in tags {
        let chosen = by_tag.as_ref().is_some_and(|by| same_tag(by, &tag));
        let item = MenuItem::choice(chosen, format!("{} first", tag_label(&tag))).icon(tag_icon(&tag));
        if item.show(ui).on_hover_text("Highest value first, then by name").clicked() {
            state.sort_by_tag((!chosen).then_some(tag));
            ui.close_menu();
        }
    }
}

/// Says that not everything is shown, and how to see it again.
pub fn render_filter_banner(ui: &mut egui::Ui, state: &mut DesktopAppState, draft: &mut Option<FilterDraft>) {
    let Some(filter) = state.tags.filter.clone() else { return };
    let shown = state.visible_entries().len();
    let all = state.files_without_tag_filter();
    let title = format!("Filtered by {}: {shown} of {}", filter.label(), count(all, "file"));
    banner(ui, "tag_filter", Tone::Warn, icons::FILTER, &title, None, |ui| {
        ui.spacing_mut().item_spacing.x = SPACE_XS;
        if Btn::ghost("Change…").small().show(ui).clicked() {
            *draft = Some(FilterDraft::new(Some(&filter), &state.listed_tags()));
        }
        if Btn::tonal("Show all files").icon(icons::CLOSE).small().show(ui).clicked() {
            state.set_tag_filter(None);
        }
    });
}

/// "1 file", "3 files".
fn count(n: usize, noun: &str) -> String {
    format!("{n} {noun}{}", if n == 1 { "" } else { "s" })
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Has,
    HasNot,
    Above,
    Below,
}

impl Kind {
    const ALL: [Kind; 4] = [Kind::Has, Kind::HasNot, Kind::Above, Kind::Below];

    fn label(self) -> &'static str {
        match self {
            Kind::Has => "is set",
            Kind::HasNot => "is not set",
            Kind::Above => "is above",
            Kind::Below => "is below",
        }
    }
}

/// The filter while it is being put together.
#[derive(Debug)]
pub struct FilterDraft {
    conditions: Vec<(String, Kind, String)>,
    any: bool,
    only_known: bool,
}

impl FilterDraft {
    pub fn new(filter: Option<&TagFilter>, tags: &[String]) -> Self {
        let condition = |c: &TagCondition| {
            let (kind, value) = match c.test {
                TagTest::Has => (Kind::Has, 0.5),
                TagTest::HasNot => (Kind::HasNot, 0.5),
                TagTest::Above(value) => (Kind::Above, value),
                TagTest::Below(value) => (Kind::Below, value),
            };
            (c.tag.clone(), kind, value.to_string())
        };
        let mut conditions: Vec<_> = filter.into_iter().flat_map(|f| f.conditions.iter().map(condition)).collect();
        if conditions.is_empty() {
            conditions.extend(tags.first().map(|tag| (tag.clone(), Kind::Has, "0.5".to_string())));
        }
        let (any, only_known) = filter.map_or((false, false), |f| (f.any, f.only_known));
        Self { conditions, any, only_known }
    }

    /// `None` while a value is no number from 0 to 1.
    fn filter(&self) -> Option<TagFilter> {
        let condition = |(tag, kind, value): &(String, Kind, String)| {
            let value = value.trim().replace(',', ".").parse::<f64>().ok().filter(|v| (0.0..=1.0).contains(v));
            let test = match kind {
                Kind::Has => TagTest::Has,
                Kind::HasNot => TagTest::HasNot,
                Kind::Above => TagTest::Above(value?),
                Kind::Below => TagTest::Below(value?),
            };
            Some(TagCondition { tag: tag.clone(), test })
        };
        let conditions = self.conditions.iter().map(condition).collect::<Option<Vec<_>>>()?;
        Some(TagFilter { conditions, any: self.any, only_known: self.only_known })
    }
}

pub fn render_tag_filter_dialog(ctx: &egui::Context, state: &mut DesktopAppState, draft: &mut Option<FilterDraft>) {
    let Some(mut now) = draft.take() else { return };
    let tags = state.listed_tags();
    let (mut apply, mut close) = (false, ctx.input(|i| i.key_pressed(egui::Key::Escape)));
    let out = dialog_with(
        ctx,
        "tag_filter",
        "Filter by tags",
        500.0,
        &mut now,
        |ui, now| {
            let mut removed = None;
            let several = now.conditions.len() > 1;
            for (i, (tag, kind, value)) in now.conditions.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = SPACE_SM;
                    let shown = tag_label(tag).to_string();
                    select(ui, ("filter_tag", i), &shown, 180.0, |ui| {
                        for known in &tags {
                            if MenuItem::choice(same_tag(known, tag), tag_label(known)).show(ui).clicked() {
                                *tag = known.clone();
                            }
                        }
                    });
                    select(ui, ("filter_kind", i), kind.label(), 116.0, |ui| {
                        for other in Kind::ALL {
                            if MenuItem::choice(*kind == other, other.label()).show(ui).clicked() {
                                *kind = other;
                            }
                        }
                    });
                    if matches!(kind, Kind::Above | Kind::Below) {
                        ui.allocate_ui(vec2(84.0, CONTROL_H), |ui| TextInput::new(value).hint("0 to 1").show(ui));
                    }
                    if several {
                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            if icon_button(ui, icons::CLOSE, "Remove this condition").clicked() {
                                removed = Some(i);
                            }
                        });
                    }
                });
            }
            if let Some(i) = removed {
                now.conditions.remove(i);
            }
            if Btn::ghost("Add a condition").icon(icons::ADD).show(ui).clicked() {
                let used = |tag: &&String| !now.conditions.iter().any(|(other, ..)| same_tag(other, tag));
                let tag = tags.iter().find(used).or(tags.first()).cloned().unwrap_or_else(|| FAVORITE.to_string());
                now.conditions.push((tag, Kind::Has, "0.5".to_string()));
            }
            if several {
                ui.add_space(SPACE_XS);
                segmented_fill(ui, &mut now.any, &[(false, "All must fit"), (true, "One is enough")]);
            }
            if now.conditions.iter().any(|(_, kind, _)| matches!(kind, Kind::HasNot | Kind::Below)) {
                ui.add_space(SPACE_XS);
                let help = "A file that was never given a value counts as 0. This leaves such files out.";
                switch_row(ui, &mut now.only_known, "Only files with a value", Some(help));
            }
            if now.filter().is_none() {
                note(ui, Tone::Danger, "Type a number from 0 to 1, for example 0.8");
            }
        },
        |ui, now| {
            apply = ui.add_enabled(now.filter().is_some(), Btn::primary("Filter")).clicked();
            close |= Btn::ghost("Cancel").show(ui).clicked();
        },
    );
    if apply {
        let needs_known = now.conditions.iter().any(|(_, kind, _)| matches!(kind, Kind::HasNot | Kind::Below));
        now.only_known &= needs_known;
        state.set_tag_filter(now.filter());
    } else if !close && !out.close {
        *draft = Some(now);
    }
}

/// The tags of a file in one short line, next to its name or size.
pub fn paint_tags(ui: &egui::Ui, x: egui::Rangef, cy: f32, tags: &[String], color: Color32) -> f32 {
    if tags.is_empty() || x.span() < 48.0 {
        return 0.0;
    }
    paint_icon(ui, pos2(x.min + 7.0, cy), icons::TAG, 13.0, color);
    let galley = elided_galley(ui.painter(), &tags.join(", "), regular(FONT_ROW_META), color, x.span() - 18.0);
    let width = galley.size().x;
    ui.painter().galley(pos2(x.min + 18.0, cy - galley.size().y * 0.5), galley, color);
    width + 18.0
}
