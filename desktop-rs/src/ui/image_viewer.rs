use crate::helpers::{format_bytes, join_path, media_cache_dir_path};
use crate::state::DesktopAppState;
use crate::theme::{ACCENT_PRIMARY, BG_SURFACE, TEXT_MUTED};
use crate::thumbnail_cache::ThumbnailCache;
use egui::{
    Align, Color32, CornerRadius, Key, Layout, Pos2, Rect, RichText, Sense, Stroke, StrokeKind,
    TextureHandle, Vec2,
};
use std::collections::HashMap;

pub fn render_image_viewer(
    ctx: &egui::Context,
    state: &mut DesktopAppState,
    thumb_textures: &HashMap<String, (TextureHandle, f32)>,
    viewer_textures: &HashMap<String, (TextureHandle, f32)>,
) {
    let Some(mut viewer) = state.image_viewer.clone() else {
        return;
    };
    if viewer.entries.is_empty() {
        state.close_image_viewer();
        return;
    }
    let total = viewer.entries.len();
    let idx = viewer.current_index.min(total - 1);
    viewer.current_index = idx;
    let entry = viewer.entries[idx].clone();
    let force_orig = viewer.force_original_paths.contains(&entry.path);
    let cached_media_path =
        state.viewer_cached_media_path_for(&viewer.folder_path, &entry, force_orig);
    let full_key = state.viewer_image_key(&viewer.remote, &entry, cached_media_path.as_deref());
    let is_cached_preview = cached_media_path.is_some();
    let has_cached_entry = state
        .current_folder_cache_manifest
        .entries
        .get(&entry.name)
        .map(|r| !r.cached_file_name.is_empty())
        .unwrap_or(false)
        && state.media_cache_config.enabled
        && state.media_cache_config.prefer_cached_when_opening;

    let mut action_close = false;
    let mut next_index: Option<usize> = None;
    let mut toggle_orig = false;
    let mut open_external = false;

    // Keyboard shortcuts inside viewer
    let is_zoomed = viewer.zoom > 1.02;
    ctx.input(|i| {
        if !is_zoomed && i.key_pressed(Key::ArrowLeft) && idx > 0 {
            next_index = Some(idx - 1);
        }
        if !is_zoomed && i.key_pressed(Key::ArrowRight) && idx + 1 < total {
            next_index = Some(idx + 1);
        }
        if i.key_pressed(Key::Plus) || i.key_pressed(Key::Equals) {
            viewer.zoom = (viewer.zoom * 1.25).clamp(1.0, 8.0);
        }
        if i.key_pressed(Key::Minus) {
            viewer.zoom = (viewer.zoom / 1.25).clamp(1.0, 8.0);
            if viewer.zoom <= 1.02 {
                viewer.zoom = 1.0;
                viewer.pan = [0.0, 0.0];
            }
        }
        if i.key_pressed(Key::Num0) {
            viewer.zoom = 1.0;
            viewer.pan = [0.0, 0.0];
        }
    });

    if viewer.show_chrome {
        egui::TopBottomPanel::top("image_viewer_top_bar")
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(15, 21, 33, 240))
                    .inner_margin(egui::Margin::symmetric(12, 8)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui.button("← Back").clicked() {
                        action_close = true;
                    }
                    ui.separator();
                    ui.vertical(|ui| {
                        ui.label(RichText::new(&entry.name).strong().size(14.5));
                        let suffix = if is_cached_preview {
                            " • .img preview"
                        } else {
                            ""
                        };
                        ui.label(
                            RichText::new(format!(
                                "{} / {} • {}{}",
                                idx + 1,
                                total,
                                format_bytes(entry.size),
                                suffix
                            ))
                            .small()
                            .color(TEXT_MUTED),
                        );
                    });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Open External…").clicked() {
                            open_external = true;
                        }
                        if has_cached_entry {
                            let label = if force_orig {
                                "Use .img Preview"
                            } else {
                                "Full Original"
                            };
                            if ui.button(label).clicked() {
                                toggle_orig = true;
                            }
                        }
                        ui.separator();
                        if ui
                            .add_enabled(idx + 1 < total, egui::Button::new("Next ›"))
                            .clicked()
                        {
                            next_index = Some(idx + 1);
                        }
                        if ui
                            .add_enabled(idx > 0, egui::Button::new("‹ Prev"))
                            .clicked()
                        {
                            next_index = Some(idx - 1);
                        }
                        ui.separator();
                        if ui.button("+").on_hover_text("Zoom In").clicked() {
                            viewer.zoom = (viewer.zoom * 1.25).clamp(1.0, 8.0);
                        }
                        let zoom_lbl = if viewer.zoom <= 1.02 {
                            "Fit".to_string()
                        } else {
                            format!("{}%", (viewer.zoom * 100.0).round() as i32)
                        };
                        if ui.button(zoom_lbl).on_hover_text("Reset Zoom (0)").clicked() {
                            viewer.zoom = 1.0;
                            viewer.pan = [0.0, 0.0];
                        }
                        if ui.button("−").on_hover_text("Zoom Out").clicked() {
                            viewer.zoom = (viewer.zoom / 1.25).clamp(1.0, 8.0);
                            if viewer.zoom <= 1.02 {
                                viewer.zoom = 1.0;
                                viewer.pan = [0.0, 0.0];
                            }
                        }
                    });
                });
            });
    }

    if viewer.show_chrome && total > 1 {
        let strip_target_px: u32 = 180;
        egui::TopBottomPanel::bottom("image_viewer_filmstrip")
            .exact_height(84.0)
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(15, 21, 33, 240))
                    .inner_margin(egui::Margin::symmetric(12, 8)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::horizontal()
                    .id_salt("viewer_filmstrip_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            for (i, item) in viewer.entries.iter().enumerate() {
                                let selected = i == idx;
                                let size = if selected { 64.0 } else { 56.0 };
                                let cached_thumb_path = state
                                    .current_folder_cache_manifest
                                    .entries
                                    .get(&item.name)
                                    .and_then(|r| {
                                        let name = r.preferred_thumbnail_file_name();
                                        if name.is_empty() {
                                            None
                                        } else {
                                            Some(join_path(
                                                &media_cache_dir_path(&viewer.folder_path),
                                                name,
                                            ))
                                        }
                                    });
                                let t_key_cached = ThumbnailCache::compute_key(
                                    &viewer.remote,
                                    item,
                                    strip_target_px,
                                    cached_thumb_path.as_deref(),
                                );
                                let t_key_orig = ThumbnailCache::compute_key(
                                    &viewer.remote,
                                    item,
                                    strip_target_px,
                                    None,
                                );
                                let thumb_handle = thumb_textures
                                    .get(&t_key_cached)
                                    .or_else(|| thumb_textures.get(&t_key_orig))
                                    .map(|(h, _)| h);

                                let (rect, resp) = ui.allocate_exact_size(
                                    Vec2::splat(size),
                                    Sense::click(),
                                );
                                if ui.is_rect_visible(rect) && selected {
                                    state.update_viewer_strip_focus(i);
                                }
                                let painter = ui.painter();
                                painter.rect_filled(rect, CornerRadius::same(6), BG_SURFACE);
                                if let Some(tex) = thumb_handle {
                                    painter.image(
                                        tex.id(),
                                        rect.shrink(2.0),
                                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                                        if selected {
                                            Color32::WHITE
                                        } else {
                                            Color32::from_rgba_unmultiplied(255, 255, 255, 190)
                                        },
                                    );
                                } else {
                                    painter.text(
                                        rect.center(),
                                        egui::Align2::CENTER_CENTER,
                                        "🖼",
                                        egui::FontId::proportional(18.0),
                                        TEXT_MUTED,
                                    );
                                }
                                let border = if selected {
                                    Stroke::new(2.5_f32, ACCENT_PRIMARY)
                                } else {
                                    Stroke::new(1.0_f32, Color32::from_white_alpha(40))
                                };
                                painter.rect_stroke(
                                    rect,
                                    CornerRadius::same(6),
                                    border,
                                    StrokeKind::Inside,
                                );
                                if resp.clicked() {
                                    next_index = Some(i);
                                }
                                if resp.hovered() {
                                    state.update_viewer_strip_focus(i);
                                    resp.on_hover_text(&item.name);
                                }
                            }
                        });
                    });
            });
    }

    egui::CentralPanel::default()
        .frame(
            egui::Frame::new()
                .fill(Color32::from_rgb(8, 11, 18))
                .inner_margin(0.0),
        )
        .show(ctx, |ui| {
            let canvas_rect = ui.available_rect_before_wrap();
            let resp = ui.allocate_rect(canvas_rect, Sense::click_and_drag());

            if resp.hovered() {
                let scroll = ctx.input(|i| i.raw_scroll_delta);
                if viewer.zoom <= 1.02 && scroll.x.abs() > scroll.y.abs() * 1.3 && scroll.x.abs() > 14.0 {
                    if scroll.x < 0.0 && idx + 1 < total {
                        next_index = Some(idx + 1);
                    } else if scroll.x > 0.0 && idx > 0 {
                        next_index = Some(idx - 1);
                    }
                } else if scroll.y.abs() > 0.01 {
                    viewer.zoom = (viewer.zoom * 1.003_f32.powf(scroll.y)).clamp(1.0, 8.0);
                    if viewer.zoom <= 1.02 {
                        viewer.zoom = 1.0;
                        viewer.pan = [0.0, 0.0];
                    }
                }
            }

            if resp.double_clicked() {
                if viewer.zoom > 1.02 {
                    viewer.zoom = 1.0;
                    viewer.pan = [0.0, 0.0];
                } else {
                    viewer.zoom = 2.5;
                }
            } else if resp.clicked() {
                viewer.show_chrome = !viewer.show_chrome;
            }

            if resp.dragged() && viewer.zoom > 1.02 {
                let delta = resp.drag_delta();
                let max_x = (canvas_rect.width() * (viewer.zoom - 1.0) * 0.5).max(0.0);
                let max_y = (canvas_rect.height() * (viewer.zoom - 1.0) * 0.5).max(0.0);
                viewer.pan[0] = (viewer.pan[0] + delta.x).clamp(-max_x, max_x);
                viewer.pan[1] = (viewer.pan[1] + delta.y).clamp(-max_y, max_y);
            }

            let strip_target_px: u32 = 180;
            let cached_thumb_path = state
                .current_folder_cache_manifest
                .entries
                .get(&entry.name)
                .and_then(|r| {
                    let name = r.preferred_thumbnail_file_name();
                    if name.is_empty() {
                        None
                    } else {
                        Some(join_path(&media_cache_dir_path(&viewer.folder_path), name))
                    }
                });
            let t_key_cached = ThumbnailCache::compute_key(
                &viewer.remote,
                &entry,
                strip_target_px,
                cached_thumb_path.as_deref(),
            );
            let t_key_orig =
                ThumbnailCache::compute_key(&viewer.remote, &entry, strip_target_px, None);

            let full_tex = viewer_textures.get(&full_key);
            let fallback_tex = thumb_textures
                .get(&t_key_cached)
                .or_else(|| thumb_textures.get(&t_key_orig));
            let active_tex = full_tex.or(fallback_tex);

            let painter = ui.painter_at(canvas_rect);
            if let Some((tex, _aspect)) = active_tex {
                let tex_size = tex.size_vec2();
                let fit_scale = (canvas_rect.width() / tex_size.x.max(1.0))
                    .min(canvas_rect.height() / tex_size.y.max(1.0))
                    .min(4.0);
                let draw_size = tex_size * fit_scale * viewer.zoom;
                let center = canvas_rect.center() + Vec2::new(viewer.pan[0], viewer.pan[1]);
                let img_rect = Rect::from_center_size(center, draw_size);
                painter.image(
                    tex.id(),
                    img_rect,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    Color32::WHITE,
                );
                if full_tex.is_none() && state.in_flight_viewer_images.contains(&full_key) {
                    ui.put(
                        Rect::from_center_size(canvas_rect.center(), Vec2::splat(32.0)),
                        egui::Spinner::new().size(28.0),
                    );
                }
            } else if state.in_flight_viewer_images.contains(&full_key) {
                ui.put(
                    Rect::from_center_size(canvas_rect.center(), Vec2::splat(36.0)),
                    egui::Spinner::new().size(32.0),
                );
            } else {
                painter.text(
                    canvas_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "Unable to decode image",
                    egui::FontId::proportional(15.0),
                    TEXT_MUTED,
                );
            }
        });

    state.image_viewer = Some(viewer);

    if action_close {
        state.close_image_viewer();
    } else if toggle_orig {
        state.toggle_image_viewer_original(&entry.path);
    } else if open_external {
        state.open_file(entry, None, true, true);
    } else if let Some(target_idx) = next_index {
        state.set_image_viewer_index(target_idx);
    }
}
