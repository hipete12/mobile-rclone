use crate::models::EditorDocument;
use crate::state::DesktopAppState;
use crate::theme::{
    regular, semibold, ThemePalette, FONT_ROW_META, FONT_SMALL, GUTTER, SPACE_MD, SPACE_XS,
};
use crate::ui::icons;
use crate::ui::widgets::{
    badge, banner, dialog, elided_label, icon_button, icon_button_small, split_row, two_line_label, Btn, BtnKind, Tone,
};
use egui::{Align, FontId, Layout, Margin, Ui};

const TEXT_SIZE: f32 = 14.0;
const LINE_H: f32 = 22.0;
/// Left edge of the text, on the same line as the arrow of the back button.
const TEXT_X: i8 = 28;

pub fn render_text_editor(ctx: &egui::Context, state: &mut DesktopAppState) {
    // Ctrl+S shortcut to save
    if ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::S)) && !state.is_saving_editor
    {
        state.save_editor_document(false);
    }
    let Some(doc) = state.editor_doc.clone() else {
        return;
    };
    let palette = ThemePalette::for_mode(state.theme_mode);
    render_top_bar(ctx, state, &palette, &doc);
    render_status_line(ctx, &palette, &doc);
    render_error(ctx, state, &palette);

    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(palette.bg_base))
        .show(ctx, |ui| {
            if let Some(doc) = &mut state.editor_doc {
                text_surface(ui, &mut doc.content);
            }
        });
    if state.editor_close_asked {
        render_close_question(ctx, state, &doc.file_name);
    }
}

fn render_close_question(ctx: &egui::Context, state: &mut DesktopAppState, file_name: &str) {
    let saving = state.is_saving_editor;
    let (mut save, mut discard, mut cancel) = (false, false, false);
    let out = dialog(
        ctx,
        "editor_close",
        "Save your changes?",
        420.0,
        |ui| {
            let p = ThemePalette::of(ui);
            let text = format!("The changes to {file_name} are lost when you don't save them.");
            ui.add(egui::Label::new(egui::RichText::new(text).color(p.text_muted)).wrap());
        },
        |ui| {
            save = ui.add_enabled(!saving, Btn::primary("Save and close")).clicked();
            discard = Btn::danger("Don't save").show(ui).clicked();
            cancel = Btn::ghost("Cancel").show(ui).clicked();
        },
    );
    if save {
        // When saving fails, the text is still there.
        state.editor_close_asked = false;
        state.save_editor_document(true);
    } else if discard {
        state.close_editor();
    } else if cancel || out.close {
        state.editor_close_asked = false;
    }
}

fn render_top_bar(
    ctx: &egui::Context,
    state: &mut DesktopAppState,
    palette: &ThemePalette,
    doc: &EditorDocument,
) {
    let saving = state.is_saving_editor;
    let narrow = ctx.screen_rect().width() < 720.0;
    // The bars get a hairline in light mode, where white on near-white isn't enough.
    egui::TopBottomPanel::top("editor_top_bar")
        .show_separator_line(!palette.is_dark)
        .frame(
            egui::Frame::new()
                .fill(palette.bg_surface)
                .inner_margin(Margin::symmetric(GUTTER as i8, 10)),
        )
        .show(ctx, |ui| {
            let (back, save) = split_row(
                ui,
                "editor_bar",
                40.0,
                160.0,
                |ui| {
                    ui.spacing_mut().item_spacing.x = SPACE_MD;
                    let back = icon_button(ui, icons::BACK, "Back to the files (Esc)").clicked();
                    two_line_label(
                        ui,
                        &doc.file_name,
                        semibold(16.0),
                        &format!("{}:/{}", doc.remote, doc.path),
                        regular(FONT_SMALL),
                    );
                    back
                },
                |ui| {
                    let (tone, icon, text) = if saving {
                        (Tone::Info, icons::PENDING, "Saving…")
                    } else if doc.is_dirty() {
                        (Tone::Warn, icons::EDIT, "Unsaved changes")
                    } else {
                        (Tone::Neutral, icons::CHECK, "No changes")
                    };
                    badge(ui, tone, icon, text);
                    ui.add_space(SPACE_XS);
                    let save = if narrow {
                        Btn::icon_only(BtnKind::Tonal, icons::SAVE, "Save (Ctrl+S)")
                    } else {
                        Btn::tonal("Save").icon(icons::SAVE).tooltip("Ctrl+S")
                    };
                    let keep_open = ui.add_enabled(!saving, save).clicked();
                    let and_close = ui.add_enabled(!saving, Btn::primary("Save and close")).clicked();
                    (keep_open || and_close).then_some(and_close)
                },
            );
            if back {
                state.request_close_editor();
            } else if let Some(close_after) = save {
                state.save_editor_document(close_after);
            }
        });
}

/// The message bar of the main window isn't visible here: show why saving failed.
fn render_error(ctx: &egui::Context, state: &mut DesktopAppState, palette: &ThemePalette) {
    let Some(error) = state.error_message.clone() else {
        return;
    };
    egui::TopBottomPanel::bottom("editor_error")
        .show_separator_line(false)
        .frame(
            egui::Frame::new()
                .fill(palette.bg_base)
                .inner_margin(Margin::symmetric(GUTTER as i8, 8)),
        )
        .show(ctx, |ui| {
            let dismissed = banner(ui, "error", Tone::Danger, icons::ERROR, &error, None, |ui| {
                icon_button_small(ui, icons::CLOSE, "Dismiss").clicked()
            });
            if dismissed.inner {
                state.error_message = None;
            }
        });
}

fn render_status_line(ctx: &egui::Context, palette: &ThemePalette, doc: &EditorDocument) {
    egui::TopBottomPanel::bottom("editor_status_bar")
        .show_separator_line(!palette.is_dark)
        .frame(egui::Frame::new().fill(palette.bg_surface).inner_margin(Margin {
            left: TEXT_X,
            right: GUTTER as i8,
            top: 0,
            bottom: 0,
        }))
        .exact_height(30.0)
        .show(ctx, |ui| {
            let count = |n: usize, word: &str| {
                if n == 1 {
                    format!("1 {word}")
                } else {
                    format!("{n} {word}s")
                }
            };
            let lines = doc.content.lines().count().max(1);
            let chars = doc.content.chars().count();
            let text = format!("{}, {}", count(lines, "line"), count(chars, "character"));
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                elided_label(ui, &text, regular(FONT_ROW_META), palette.text_muted);
                if doc.is_new {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        elided_label(ui, "New file", regular(FONT_ROW_META), palette.text_muted);
                    });
                }
            });
        });
}

/// The text itself, over the whole width and at least as high as the window, so that a click
/// anywhere puts the cursor into it.
fn text_surface(ui: &mut Ui, content: &mut String) {
    let p = ThemePalette::of(ui);
    let mut layouter = |ui: &Ui, text: &str, wrap_width: f32| {
        let mut job = egui::text::LayoutJob::single_section(
            text.to_owned(),
            egui::TextFormat {
                font_id: FontId::monospace(TEXT_SIZE),
                color: p.text_primary,
                line_height: Some(LINE_H),
                ..Default::default()
            },
        );
        job.wrap.max_width = wrap_width;
        ui.fonts(|f| f.layout_job(job))
    };
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.add_sized(
                ui.available_size(),
                egui::TextEdit::multiline(content)
                    .frame(false)
                    .margin(Margin {
                        left: TEXT_X,
                        right: TEXT_X,
                        top: 20,
                        bottom: 32,
                    })
                    .layouter(&mut layouter)
                    .lock_focus(true)
                    .desired_width(f32::INFINITY),
            );
        });
}
