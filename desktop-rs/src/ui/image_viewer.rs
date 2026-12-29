use crate::helpers::{format_bytes, join_path, media_cache_dir_path};
use crate::state::DesktopAppState;
use crate::theme::ThemePalette;
use crate::ui::icons;
use crate::ui::widgets::Btn;
use egui::{Align, Color32, CornerRadius, Key, Layout, Rect, RichText, Sense, Stroke, TextureHandle, Vec2};
use std::collections::HashMap;

fn center_crop_uv(tex_aspect: f32, target_aspect: f32) -> Rect {
    if tex_aspect <= 0.0 || target_aspect <= 0.0 {
        return Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    }
    if tex_aspect > target_aspect {
        let half_u = 0.5 * (target_aspect / tex_aspect);
        Rect::from_min_max(egui::pos2(0.5 - half_u, 0.0), egui::pos2(0.5 + half_u, 1.0))
    } else {
        let half_v = 0.5 * (tex_aspect / target_aspect);
        Rect::from_min_max(egui::pos2(0.0, 0.5 - half_v), egui::pos2(1.0, 0.5 + half_v))
    }
}

pub fn render_image_viewer(
    ctx: &egui::Context,
    state: &mut DesktopAppState,
    thumb_textures: &HashMap<String, (TextureHandle, f32)>,
    viewer_textures: &HashMap<String, (TextureHandle, f32)>,
) {
    let palette = ThemePalette::for_mode(state.theme_mode);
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

    let Some(viewer_snap) = state.image_viewer.clone() else {
        return;
    };
    let Some(current) = viewer_snap.current_entry().cloned() else {
        state.close_image_viewer();
        return;
    };

    let manifest_entry = state
        .current_folder_cache_manifest
        .entries
        .get(&current.name)
        .cloned();
    let has_cached = manifest_entry
        .as_ref()
        .is_some_and(|m| !m.cached_file_name.is_empty());
    let force_orig = viewer_snap.force_original_paths.contains(&current.path);
    let cached_path = state.viewer_cached_media_path_for(
        &viewer_snap.folder_path,
        &current,
        viewer_snap.prefer_cached,
        force_orig,
    );
    let viewer_key = state.viewer_image_key(&viewer_snap.remote, &current, cached_path.as_deref());
    let is_showing_cached = cached_path.is_some();

    let mut zoom = viewer_snap.zoom;
    let mut pan = viewer_snap.pan;
    let mut toggle_chrome = false;
    let mut delta_index: isize = 0;

    let backdrop = ThemePalette::DARK.media_bg;
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(backdrop).inner_margin(0.0))
        .show(ctx, |ui| {
            let full_rect = ui.max_rect();

            let resp = ui.interact(
                full_rect,
                egui::Id::new("viewer_canvas_interact"),
                Sense::click_and_drag(),
            );

            if resp.hovered() {
                let scroll_y = ctx.input(|i| i.smooth_scroll_delta.y);
                let zoom_gesture = ctx.input(|i| i.zoom_delta());
                if (zoom_gesture - 1.0).abs() > 0.005 {
                    zoom = (zoom * zoom_gesture).clamp(1.0, 6.0);
                } else if ctx.input(|i| i.modifiers.ctrl) && scroll_y.abs() > 0.5 {
                    let factor = 1.0 + (scroll_y * 0.003).clamp(-0.3, 0.3);
                    zoom = (zoom * factor).clamp(1.0, 6.0);
                }
            }

            if resp.double_clicked() {
                if zoom > 1.2 {
                    zoom = 1.0;
                    pan = [0.0, 0.0];
                } else {
                    zoom = 2.5;
                }
            } else if resp.clicked() {
                toggle_chrome = true;
            }

            if zoom > 1.05 {
                let drag = resp.drag_delta();
                pan[0] += drag.x;
                pan[1] += drag.y;
                let max_x = full_rect.width() * 0.5 * (zoom - 1.0);
                let max_y = full_rect.height() * 0.5 * (zoom - 1.0);
                pan[0] = pan[0].clamp(-max_x, max_x);
                pan[1] = pan[1].clamp(-max_y, max_y);
            } else {
                pan = [0.0, 0.0];
                if resp.drag_stopped() {
                    let total_dx = resp.interact_pointer_pos()
                        .zip(ctx.input(|i| i.pointer.press_origin()))
                        .map(|(cur, orig)| cur.x - orig.x)
                        .unwrap_or(0.0);
                    if total_dx <= -72.0 {
                        delta_index = 1;
                    } else if total_dx >= 72.0 {
                        delta_index = -1;
                    }
                }
            }

            if let Some((tex, tex_aspect)) = viewer_textures.get(&viewer_key) {
                let avail_w = full_rect.width().max(64.0);
                let avail_h = full_rect.height().max(64.0);
                let box_aspect = avail_w / avail_h;
                let (base_w, base_h) = if *tex_aspect > box_aspect {
                    (avail_w, avail_w / tex_aspect.max(0.1))
                } else {
                    (avail_h * tex_aspect, avail_h)
                };
                let draw_w = base_w * zoom;
                let draw_h = base_h * zoom;
                let center = full_rect.center() + egui::vec2(pan[0], pan[1]);
                let img_rect = Rect::from_center_size(center, egui::vec2(draw_w, draw_h));
                ui.painter().image(
                    tex.id(),
                    img_rect,
                    Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
            } else {
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(full_rect), |ui| {
                    ui.centered_and_justified(|ui| {
                        ui.vertical_centered(|ui| {
                            ui.spinner();
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(format!("Loading {}…", current.name))
                                    .color(Color32::WHITE),
                            );
                        });
                    });
                });
            }

            if viewer_snap.show_chrome {
                // Top translucent toolbar
                let top_rect = Rect::from_min_max(
                    full_rect.min,
                    egui::pos2(full_rect.max.x, full_rect.min.y + 48.0),
                );
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(top_rect), |ui| {
                    egui::Frame::new()
                        .fill(ThemePalette::DARK.media_scrim)
                        .inner_margin(egui::Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            crate::ui::widgets::use_media_style(ui);
                            ui.horizontal(|ui| {
                                if ui.add(Btn::ghost("Back").icon(icons::BACK)).clicked() {
                                    state.close_image_viewer();
                                    return;
                                }
                                ui.add_space(6.0);
                                ui.label(RichText::new(&current.name).strong().color(Color32::WHITE));
                                ui.label(
                                    RichText::new(format!(
                                        "{}/{} • {}",
                                        viewer_snap.current_index + 1,
                                        viewer_snap.entries.len(),
                                        format_bytes(current.size)
                                    ))
                                    .small()
                                    .color(ThemePalette::DARK.on_media_muted),
                                );

                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui.button("Open Externally").clicked() {
                                        state.open_file(
                                            current.clone(),
                                            Some(crate::models::OpenStrategy::DownloadCache),
                                            false,
                                            force_orig || !viewer_snap.prefer_cached,
                                        );
                                    }
                                    let cache_label = if viewer_snap.prefer_cached && has_cached {
                                        ".img Preview ON"
                                    } else if viewer_snap.prefer_cached {
                                        ".img ON (No Cache Yet)"
                                    } else {
                                        ".img Cache OFF (Original)"
                                    };
                                    let cache_btn_fill = if viewer_snap.prefer_cached && has_cached {
                                        palette.accent_teal_btn
                                    } else if viewer_snap.prefer_cached {
                                        palette.accent_primary_btn
                                    } else {
                                        ThemePalette::DARK.media_hover
                                    };
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(cache_label)
                                                    .small()
                                                    .strong()
                                                    .color(Color32::WHITE),
                                            )
                                            .fill(cache_btn_fill),
                                        )
                                        .on_hover_text(
                                            "Toggle viewing .img compressed preview vs original quality across the viewer",
                                        )
                                        .clicked()
                                    {
                                        state.toggle_image_viewer_prefer_cached();
                                    }
                                    if is_showing_cached && !force_orig {
                                        if ui
                                            .button("HD Once")
                                            .on_hover_text("Load full original resolution for this image only")
                                            .clicked()
                                        {
                                            state.toggle_image_viewer_original(&current.path);
                                        }
                                    } else if force_orig && viewer_snap.prefer_cached && has_cached {
                                        if ui.button("Back to .img").clicked() {
                                            state.toggle_image_viewer_original(&current.path);
                                        }
                                    }
                                });
                            });
                        });
                });

                // Bottom filmstrip & prev/next controls
                let strip_h = if viewer_snap.entries.len() > 1 { 92.0 } else { 40.0 };
                let bot_rect = Rect::from_min_max(
                    egui::pos2(full_rect.min.x, full_rect.max.y - strip_h),
                    full_rect.max,
                );
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(bot_rect), |ui| {
                    egui::Frame::new()
                        .fill(ThemePalette::DARK.media_scrim)
                        .inner_margin(egui::Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            crate::ui::widgets::use_media_style(ui);
                            if viewer_snap.entries.len() > 1 {
                                ui.horizontal(|ui| {
                                    if ui
                                        .add_enabled(
                                            viewer_snap.current_index > 0,
                                            Btn::tonal("Prev").icon(icons::CARET_LEFT),
                                        )
                                        .clicked()
                                    {
                                        delta_index = -1;
                                    }
                                    egui::ScrollArea::horizontal()
                                        .id_salt("viewer_filmstrip_scroll")
                                        .max_height(64.0)
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                for (idx, item) in viewer_snap.entries.iter().enumerate() {
                                                    let selected = idx == viewer_snap.current_index;
                                                    let thumb_size = Vec2::splat(56.0);
                                                    let (rect, item_resp) = ui.allocate_exact_size(
                                                        thumb_size,
                                                        Sense::click(),
                                                    );
                                                    let cached_p = state
                                                        .current_folder_cache_manifest
                                                        .entries
                                                        .get(&item.name)
                                                        .filter(|m| !m.cached_file_name.is_empty())
                                                        .map(|m| {
                                                            join_path(
                                                                &media_cache_dir_path(&viewer_snap.folder_path),
                                                                &m.cached_file_name,
                                                            )
                                                        });
                                                    let (thumb_key, _) = state.prepare_thumbnail_key(
                                                        &viewer_snap.remote,
                                                        item,
                                                        180,
                                                        cached_p.as_deref(),
                                                    );
                                                    if let Some((tex, tex_ar)) = thumb_textures.get(&thumb_key) {
                                                        // Center-crop to square thumbnail
                                                        let uv = center_crop_uv(*tex_ar, 1.0);
                                                        ui.painter().image(
                                                            tex.id(),
                                                            rect,
                                                            uv,
                                                            Color32::WHITE,
                                                        );
                                                    } else {
                                                        ui.painter().rect_filled(
                                                            rect,
                                                            CornerRadius::same(6),
                                                            ThemePalette::DARK.media_hover,
                                                        );
                                                    }
                                                    ui.painter().rect_stroke(
                                                        rect,
                                                        CornerRadius::same(6),
                                                        if selected {
                                                            Stroke::new(2.5_f32, palette.accent_primary)
                                                        } else {
                                                            Stroke::new(1.0_f32, ThemePalette::DARK.border_subtle)
                                                        },
                                                        egui::StrokeKind::Inside,
                                                    );
                                                    if selected {
                                                        item_resp.scroll_to_me(Some(Align::Center));
                                                    }
                                                    if item_resp.clicked() {
                                                        state.set_image_viewer_index(idx);
                                                    }
                                                }
                                            });
                                        });
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui
                                            .add_enabled(
                                                viewer_snap.current_index + 1 < viewer_snap.entries.len(),
                                                Btn::tonal("Next").icon(icons::CARET_RIGHT),
                                            )
                                            .clicked()
                                        {
                                            delta_index = 1;
                                        }
                                    });
                                });
                            }
                        });
                });
            }
        });

    if let Some(viewer) = &mut state.image_viewer {
        viewer.zoom = zoom;
        viewer.pan = pan;
        if toggle_chrome {
            viewer.show_chrome = !viewer.show_chrome;
        }
    }
    if delta_index != 0 {
        let next = (viewer_snap.current_index as isize + delta_index)
            .clamp(0, viewer_snap.entries.len().saturating_sub(1) as isize)
            as usize;
        state.set_image_viewer_index(next);
    }
}
