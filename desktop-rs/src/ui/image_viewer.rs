use crate::helpers::{format_bytes, join_path, media_cache_dir_path};
use crate::models::{FileEntry, ImageViewerState};
use crate::state::DesktopAppState;
use crate::theme::{
    medium, regular, with_alpha, ThemePalette, FONT_ROW_TITLE, FONT_SMALL, GUTTER, RADIUS_CONTROL,
    SPACE_MD, SPACE_SM,
};
use crate::ui::icons;
use crate::ui::widgets::{
    elided_galley, empty_state, icon_button, paint_icon, split_row, two_line_label,
    use_media_style, Btn,
};
use egui::{
    pos2, vec2, Align, Color32, CornerRadius, Id, Key, Layout, Rect, Sense, Stroke, StrokeKind,
    TextureHandle, Ui, UiBuilder, Vec2,
};
use std::collections::HashMap;

/// Textures by cache key, with their aspect ratio.
type Textures = HashMap<String, (TextureHandle, f32)>;

const TOP_H: f32 = 56.0;
const STRIP_H: f32 = 80.0;
const THUMB: f32 = 56.0;

const FULL_UV: Rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));

fn center_crop_uv(tex_aspect: f32, target_aspect: f32) -> Rect {
    if tex_aspect <= 0.0 || target_aspect <= 0.0 {
        return FULL_UV;
    }
    if tex_aspect > target_aspect {
        let half_u = 0.5 * (target_aspect / tex_aspect);
        Rect::from_min_max(pos2(0.5 - half_u, 0.0), pos2(0.5 + half_u, 1.0))
    } else {
        let half_v = 0.5 * (tex_aspect / target_aspect);
        Rect::from_min_max(pos2(0.0, 0.5 - half_v), pos2(1.0, 0.5 + half_v))
    }
}

/// What the picture area shows.
enum Stage<'a> {
    Picture(&'a TextureHandle, f32),
    Loading,
    Failed,
}

pub fn render_image_viewer(
    ctx: &egui::Context,
    state: &mut DesktopAppState,
    thumb_textures: &Textures,
    viewer_textures: &Textures,
) {
    let Some(viewer_snap) = state.image_viewer.clone() else {
        return;
    };

    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        state.close_image_viewer();
        return;
    }
    if ctx.input(|i| i.key_pressed(Key::ArrowLeft)) && viewer_snap.current_index > 0 {
        state.set_image_viewer_index(viewer_snap.current_index - 1);
    }
    if ctx.input(|i| i.key_pressed(Key::ArrowRight))
        && viewer_snap.current_index + 1 < viewer_snap.entries.len()
    {
        state.set_image_viewer_index(viewer_snap.current_index + 1);
    }

    let Some(viewer) = state.image_viewer.clone() else {
        return;
    };
    let Some(current) = viewer.current_entry().cloned() else {
        state.close_image_viewer();
        return;
    };

    let force_orig = viewer.force_original_paths.contains(&current.path);
    let cached_path = state.viewer_cached_media_path_for(
        &viewer.folder_path,
        &current,
        viewer.prefer_cached,
        force_orig,
    );
    let viewer_key = state.viewer_image_key(&viewer.remote, &current, cached_path.as_deref());
    let stage = match viewer_textures.get(&viewer_key) {
        Some((tex, aspect)) => Stage::Picture(tex, *aspect),
        None if matches!(state.viewer_images.get(&viewer_key), Some(None)) => Stage::Failed,
        None => Stage::Loading,
    };

    let mut view = View {
        zoom: viewer.zoom,
        pan: viewer.pan,
        toggle_chrome: false,
        step: 0,
    };
    let backdrop = ThemePalette::DARK.media_bg;
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(backdrop).inner_margin(0.0))
        .show(ctx, |ui| {
            use_media_style(ui);
            let full = ui.max_rect();
            let several = viewer.entries.len() > 1;
            // The picture fits between the bars, and fills the window when they are hidden.
            let mut area = full;
            if viewer.show_chrome {
                area.min.y += TOP_H;
                if several {
                    area.max.y -= STRIP_H;
                }
            }
            handle_canvas(ui, full, area, &mut view);
            match stage {
                Stage::Picture(tex, aspect) => paint_picture(ui, area, tex, aspect, &view),
                Stage::Loading => paint_loading(ui, area, &current.name),
                Stage::Failed => {
                    let mut stage_ui = ui.new_child(UiBuilder::new().max_rect(area));
                    empty_state(
                        &mut stage_ui,
                        icons::FILE_IMAGE,
                        "This picture can't be shown",
                        "The file may be damaged, unreachable or in a format the viewer doesn't know. You can still open it externally.",
                        |_| {},
                    );
                }
            }
            if !viewer.show_chrome {
                return;
            }
            let top = Rect::from_min_max(full.min, pos2(full.right(), full.top() + TOP_H));
            render_top_bar(ui, top, state, &viewer, &current, cached_path.is_some());
            if several {
                let strip = Rect::from_min_max(pos2(full.left(), full.bottom() - STRIP_H), full.max);
                render_strip(ui, strip, state, &viewer, thumb_textures);
                let last = viewer.entries.len() - 1;
                if side_button(ui, area, Align::Min, viewer.current_index > 0) {
                    view.step = -1;
                }
                if side_button(ui, area, Align::Max, viewer.current_index < last) {
                    view.step = 1;
                }
            }
        });

    if let Some(v) = &mut state.image_viewer {
        // A step in this frame has already reset both for the new picture.
        if v.current_index == viewer.current_index {
            v.zoom = view.zoom;
            v.pan = view.pan;
        }
        if view.toggle_chrome {
            v.show_chrome = !v.show_chrome;
        }
    }
    if view.step != 0 {
        let next = (viewer.current_index as isize + view.step)
            .clamp(0, viewer.entries.len().saturating_sub(1) as isize) as usize;
        state.set_image_viewer_index(next);
    }
}

/// Zoom, position and what the pointer asked for in this frame.
struct View {
    zoom: f32,
    pan: [f32; 2],
    toggle_chrome: bool,
    /// -1 for the previous picture, 1 for the next.
    step: isize,
}

/// Zooming, panning, swiping and showing or hiding the bars.
fn handle_canvas(ui: &Ui, full: Rect, area: Rect, view: &mut View) {
    let ctx = ui.ctx().clone();
    let resp = ui.interact(full, Id::new("viewer_canvas_interact"), Sense::click_and_drag());

    if resp.hovered() {
        let scroll_y = ctx.input(|i| i.smooth_scroll_delta.y);
        let zoom_gesture = ctx.input(|i| i.zoom_delta());
        if (zoom_gesture - 1.0).abs() > 0.005 {
            view.zoom = (view.zoom * zoom_gesture).clamp(1.0, 6.0);
        } else if ctx.input(|i| i.modifiers.ctrl) && scroll_y.abs() > 0.5 {
            let factor = 1.0 + (scroll_y * 0.003).clamp(-0.3, 0.3);
            view.zoom = (view.zoom * factor).clamp(1.0, 6.0);
        }
    }

    if resp.double_clicked() {
        if view.zoom > 1.2 {
            view.zoom = 1.0;
            view.pan = [0.0, 0.0];
        } else {
            view.zoom = 2.5;
        }
    } else if resp.clicked() {
        view.toggle_chrome = true;
    }

    if view.zoom > 1.05 {
        let drag = resp.drag_delta();
        let max_x = (area.width() * 0.5 * (view.zoom - 1.0)).max(0.0);
        let max_y = (area.height() * 0.5 * (view.zoom - 1.0)).max(0.0);
        view.pan[0] = (view.pan[0] + drag.x).clamp(-max_x, max_x);
        view.pan[1] = (view.pan[1] + drag.y).clamp(-max_y, max_y);
    } else {
        view.pan = [0.0, 0.0];
        if resp.drag_stopped() {
            let total_dx = resp
                .interact_pointer_pos()
                .zip(ctx.input(|i| i.pointer.press_origin()))
                .map(|(cur, orig)| cur.x - orig.x)
                .unwrap_or(0.0);
            if total_dx <= -72.0 {
                view.step = 1;
            } else if total_dx >= 72.0 {
                view.step = -1;
            }
        }
    }
}

fn paint_picture(ui: &Ui, area: Rect, tex: &TextureHandle, aspect: f32, view: &View) {
    let (w, h) = (area.width().max(64.0), area.height().max(64.0));
    let base = if aspect > w / h {
        vec2(w, w / aspect.max(0.1))
    } else {
        vec2(h * aspect, h)
    };
    let center = area.center() + vec2(view.pan[0], view.pan[1]);
    let rect = Rect::from_center_size(center, base * view.zoom);
    ui.painter().image(tex.id(), rect, FULL_UV, Color32::WHITE);
}

fn paint_loading(ui: &mut Ui, area: Rect, name: &str) {
    let p = ThemePalette::DARK;
    let c = area.center();
    let spinner = Rect::from_center_size(pos2(c.x, c.y - 18.0), Vec2::splat(28.0));
    ui.put(spinner, egui::Spinner::new().size(28.0).color(p.on_media_muted));
    let text = format!("Loading {name}…");
    let g = elided_galley(
        ui.painter(),
        &text,
        regular(FONT_ROW_TITLE),
        p.on_media_muted,
        (area.width() - 160.0).min(560.0),
    );
    ui.painter()
        .galley(pos2(c.x - g.size().x * 0.5, c.y + 12.0), g, p.on_media_muted);
}

fn open_externally(state: &mut DesktopAppState, viewer: &ImageViewerState, current: &FileEntry) {
    let force_orig = viewer.force_original_paths.contains(&current.path);
    state.open_file(
        current.clone(),
        Some(crate::models::OpenStrategy::DownloadCache),
        false,
        force_orig || !viewer.prefer_cached,
    );
}

/// Bar over the picture with `sides` px of margin. Clicks on it don't reach the picture.
fn bar(ui: &mut Ui, rect: Rect, id: &str, sides: f32) -> Ui {
    ui.interact(rect, Id::new(id), Sense::click_and_drag());
    ui.painter()
        .rect_filled(rect, 0.0, ThemePalette::DARK.media_scrim);
    ui.new_child(
        UiBuilder::new()
            .max_rect(rect.shrink2(vec2(sides, 0.0)))
            .layout(Layout::left_to_right(Align::Center))
            .id_salt(id),
    )
}

fn render_top_bar(
    ui: &mut Ui,
    rect: Rect,
    state: &mut DesktopAppState,
    viewer: &ImageViewerState,
    current: &FileEntry,
    is_showing_cached: bool,
) {
    let force_orig = viewer.force_original_paths.contains(&current.path);
    let has_cached = state
        .current_folder_cache_manifest
        .entries
        .get(&current.name)
        .is_some_and(|m| !m.cached_file_name.is_empty());
    let quality = if is_showing_cached {
        "showing the cached preview"
    } else if viewer.prefer_cached && !has_cached {
        "original, no cached preview yet"
    } else {
        "original"
    };
    let info = format!(
        "{} of {}, {}, {quality}",
        viewer.current_index + 1,
        viewer.entries.len(),
        format_bytes(current.size)
    );
    let mut bar_ui = bar(ui, rect, "viewer_top_bar", GUTTER);
    let (back, action) = split_row(
        &mut bar_ui,
        "viewer_bar",
        TOP_H,
        140.0,
        |ui| {
            ui.spacing_mut().item_spacing.x = SPACE_MD;
            let back = icon_button(ui, icons::BACK, "Back to the files (Esc)").clicked();
            two_line_label(ui, &current.name, medium(FONT_ROW_TITLE), &info, regular(FONT_SMALL));
            back
        },
        |ui| {
            let mut action = None;
            if is_showing_cached && !force_orig {
                if Btn::ghost("Load original")
                    .tooltip("Show this one picture in full quality")
                    .show(ui)
                    .clicked()
                {
                    action = Some(TopAction::ToggleOriginal);
                }
            } else if force_orig
                && viewer.prefer_cached
                && has_cached
                && Btn::ghost("Back to preview").show(ui).clicked()
            {
                action = Some(TopAction::ToggleOriginal);
            }
            let tip = if viewer.prefer_cached {
                "Cached previews are used where they exist. Click to always show originals."
            } else {
                "Originals are shown. Click to use the small cached previews from .img."
            };
            if Btn::tonal("Previews")
                .icon(icons::CACHE)
                .active(viewer.prefer_cached)
                .tooltip(tip)
                .show(ui)
                .clicked()
            {
                action = Some(TopAction::TogglePreviews);
            }
            if Btn::tonal("Open externally").icon(icons::OPEN).show(ui).clicked() {
                action = Some(TopAction::OpenExternally);
            }
            action
        },
    );
    if back {
        state.close_image_viewer();
        return;
    }
    match action {
        Some(TopAction::ToggleOriginal) => state.toggle_image_viewer_original(&current.path),
        Some(TopAction::TogglePreviews) => state.toggle_image_viewer_prefer_cached(),
        Some(TopAction::OpenExternally) => open_externally(state, viewer, current),
        None => {}
    }
}

#[derive(Clone, Copy)]
enum TopAction {
    ToggleOriginal,
    TogglePreviews,
    OpenExternally,
}

/// Round previous or next button at the middle of one side. Returns whether it was clicked.
fn side_button(ui: &Ui, area: Rect, side: Align, enabled: bool) -> bool {
    let p = ThemePalette::DARK;
    let r = 22.0;
    let inset = GUTTER + r;
    let (x, icon, tip) = if side == Align::Min {
        (area.left() + inset, icons::CARET_LEFT, "Previous picture (Left arrow)")
    } else {
        (area.right() - inset, icons::CARET_RIGHT, "Next picture (Right arrow)")
    };
    let center = pos2(x, area.center().y.round());
    let rect = Rect::from_center_size(center, Vec2::splat(r * 2.0));
    let id = Id::new("viewer_side").with(icon);
    // Also swallows clicks while disabled, so the bars don't disappear at the last picture.
    let resp = ui.interact(rect, id, Sense::click());
    let (fill, color) = match (enabled, resp.hovered()) {
        (true, true) => (p.media_hover, p.on_media),
        (true, false) => (p.media_scrim, p.on_media),
        _ => (with_alpha(p.media_scrim, 0.45), with_alpha(p.on_media_muted, 0.45)),
    };
    ui.painter().circle_filled(center, r, fill);
    if resp.has_focus() {
        ui.painter()
            .circle_stroke(center, r, Stroke::new(1.5_f32, p.accent_primary));
    }
    paint_icon(ui, center, icon, 20.0, color);
    let clicked = resp.clicked();
    if enabled {
        resp.on_hover_text(tip);
    }
    enabled && clicked
}

/// Thumbnails of all pictures, centred while they fit.
fn render_strip(
    ui: &mut Ui,
    rect: Rect,
    state: &mut DesktopAppState,
    viewer: &ImageViewerState,
    thumb_textures: &Textures,
) {
    let mut bar_ui = bar(ui, rect, "viewer_strip", 0.0);
    let n = viewer.entries.len() as f32;
    let total = n * THUMB + (n - 1.0) * SPACE_SM;
    let avail = bar_ui.available_width();
    bar_ui.spacing_mut().item_spacing.x = SPACE_SM;

    // Follow the current picture, but leave the strip alone while the user scrolls it.
    let shown_id = Id::new("viewer_strip_shown");
    let marker = (viewer.folder_path.clone(), viewer.current_index);
    let follow =
        bar_ui.data(|d| d.get_temp::<(String, usize)>(shown_id)).as_ref() != Some(&marker);
    bar_ui.data_mut(|d| d.insert_temp(shown_id, marker));

    egui::ScrollArea::horizontal()
        .id_salt("viewer_filmstrip_scroll")
        .auto_shrink([false, false])
        .show(&mut bar_ui, |ui| {
            ui.horizontal_centered(|ui| {
                let left = ((avail - total) * 0.5).floor().max(GUTTER);
                ui.add_space(left);
                // Previews load around what is shown, also when the strip is scrolled by hand.
                let middle = ui.clip_rect().center().x - ui.min_rect().left() - left;
                state.update_viewer_strip_focus((middle / (THUMB + SPACE_SM)).max(0.0) as usize);
                for (idx, item) in viewer.entries.iter().enumerate() {
                    let selected = idx == viewer.current_index;
                    if thumbnail(ui, state, viewer, item, selected, follow, thumb_textures) {
                        state.set_image_viewer_index(idx);
                    }
                }
                if total + GUTTER * 2.0 > avail {
                    ui.add_space(GUTTER - SPACE_SM);
                }
            });
        });
}

/// One picture of the strip. Returns whether it was clicked.
fn thumbnail(
    ui: &mut Ui,
    state: &mut DesktopAppState,
    viewer: &ImageViewerState,
    item: &FileEntry,
    selected: bool,
    follow: bool,
    thumb_textures: &Textures,
) -> bool {
    let p = ThemePalette::DARK;
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(THUMB), Sense::click());
    if selected && follow {
        resp.scroll_to_me(Some(Align::Center));
    }
    if ui.is_rect_visible(rect) {
        let cached = state
            .current_folder_cache_manifest
            .entries
            .get(&item.name)
            .filter(|m| !m.cached_file_name.is_empty())
            .map(|m| join_path(&media_cache_dir_path(&viewer.folder_path), &m.cached_file_name));
        let (key, _) = state.prepare_thumbnail_key(&viewer.remote, item, 180, cached.as_deref());
        state.thumb_used.insert(key.clone(), state.frame);
        // The current picture gets a ring with a gap, the others step back a little.
        let inner = if selected { rect.shrink(4.0) } else { rect };
        let radius = if selected { CornerRadius::same(5) } else { RADIUS_CONTROL };
        if let Some((tex, aspect)) = thumb_textures.get(&key) {
            let tint = if selected || resp.hovered() {
                Color32::WHITE
            } else {
                with_alpha(Color32::WHITE, 0.62)
            };
            egui::Image::new(egui::load::SizedTexture::new(tex.id(), inner.size()))
                .uv(center_crop_uv(*aspect, 1.0))
                .corner_radius(radius)
                .tint(tint)
                .paint_at(ui, inner);
        } else {
            ui.painter().rect_filled(inner, radius, p.media_hover);
            paint_icon(ui, inner.center(), icons::FILE_IMAGE, 20.0, p.on_media_muted);
        }
        if selected {
            ui.painter().rect_stroke(
                rect,
                RADIUS_CONTROL,
                Stroke::new(2.0_f32, p.accent_primary),
                StrokeKind::Inside,
            );
        } else if resp.has_focus() {
            ui.painter().rect_stroke(
                rect,
                RADIUS_CONTROL,
                Stroke::new(1.5_f32, p.on_media),
                StrokeKind::Inside,
            );
        }
    }
    let clicked = resp.clicked();
    resp.on_hover_text(&item.name);
    clicked
}
