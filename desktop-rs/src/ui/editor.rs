use crate::state::DesktopAppState;
use crate::theme::ThemePalette;
use egui::{Align, Layout, RichText};

pub fn render_text_editor(ctx: &egui::Context, state: &mut DesktopAppState) {
    let palette = ThemePalette::for_mode(state.theme_mode);
    // Ctrl+S shortcut to save
    if ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::S)) && !state.is_saving_editor
    {
        state.save_editor_document(false);
    }

    let Some(doc_snap) = state.editor_doc.clone() else {
        return;
    };

    egui::TopBottomPanel::top("editor_top_bar")
        .frame(
            egui::Frame::new()
                .fill(palette.bg_surface)
                .inner_margin(egui::Margin::symmetric(12, 8)),
        )
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui.button("< Back").clicked() {
                    state.close_editor();
                }
                ui.separator();
                ui.label(
                    RichText::new(&doc_snap.file_name)
                        .size(crate::theme::FONT_HEADER)
                        .strong(),
                );
                ui.label(
                    RichText::new(format!("{}:/{}", doc_snap.remote, doc_snap.path))
                        .size(crate::theme::FONT_HEADER_SUB)
                        .color(palette.text_muted),
                );
                if doc_snap.is_dirty() {
                    ui.label(
                        RichText::new("• Modified")
                            .size(crate::theme::FONT_HEADER_SUB)
                            .color(palette.accent_amber),
                    );
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add_enabled(
                            !state.is_saving_editor,
                            egui::Button::new(
                                RichText::new("Save & Close")
                                    .color(egui::Color32::WHITE)
                                    .strong(),
                            )
                            .fill(palette.accent_primary_btn),
                        )
                        .clicked()
                    {
                        state.save_editor_document(true);
                    }
                    if ui
                        .add_enabled(
                            !state.is_saving_editor,
                            egui::Button::new(if state.is_saving_editor {
                                "Saving…"
                            } else {
                                "Save (Ctrl+S)"
                            }),
                        )
                        .clicked()
                    {
                        state.save_editor_document(false);
                    }
                });
            });
        });

    egui::TopBottomPanel::bottom("editor_status_bar")
        .frame(
            egui::Frame::new()
                .fill(palette.bg_surface)
                .inner_margin(egui::Margin::symmetric(12, 5)),
        )
        .show(ctx, |ui| {
            if let Some(doc) = &state.editor_doc {
                let lines = doc.content.lines().count().max(1);
                let chars = doc.content.chars().count();
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("{} line(s) • {} character(s)", lines, chars))
                            .small()
                            .color(palette.text_muted),
                    );
                    if doc.is_new {
                        ui.label(
                            RichText::new("New file")
                                .small()
                                .color(palette.accent_primary),
                        );
                    }
                });
            }
        });

    egui::CentralPanel::default().show(ctx, |ui| {
        if let Some(doc) = &mut state.editor_doc {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.add_sized(
                    ui.available_size(),
                    egui::TextEdit::multiline(&mut doc.content)
                        .font(egui::TextStyle::Monospace)
                        .lock_focus(true)
                        .desired_width(f32::INFINITY),
                );
            });
        }
    });
}
