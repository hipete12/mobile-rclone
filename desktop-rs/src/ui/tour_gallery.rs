//! The component kit on one page, captured by `--tour-states` to review the widgets themselves.

use crate::theme::{ThemePalette, CONTROL_H, SPACE_LG};
use crate::ui::icons;
use crate::ui::widgets::{self as w, Btn, BtnKind, MenuItem, TextInput, Tone};
use egui::{Context, Sense};

const LONG: &str =
    "Projects 2026 – 中文资料库 with a very long name that can't possibly fit in the space it has.pdf";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Gallery {
    Controls,
    Dialog,
}

pub(super) fn show(ctx: &Context, page: Gallery) {
    match page {
        Gallery::Controls => controls(ctx),
        Gallery::Dialog => dialog(ctx),
    }
}

fn controls(ctx: &Context) {
    let rect = ctx.screen_rect();
    egui::Area::new(egui::Id::new("gallery"))
        .fixed_pos(rect.min)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            let p = ThemePalette::of(ui);
            ui.set_min_size(rect.size());
            ui.set_max_size(rect.size());
            ui.painter().rect_filled(rect, 0.0, p.bg_base);
            w::page_header(ui, "Page title 标题", "Subtitle that explains the page", |ui| {
                Btn::ghost("Refresh").icon(icons::REFRESH).show(ui);
                Btn::tonal("Import").icon(icons::IMPORT).show(ui);
                Btn::tonal("Sort").icon(icons::SORT).menu(ui, |_| ());
                Btn::primary("Add remote").icon(icons::ADD).show(ui);
            });
            w::gutter(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for kind in [
                        BtnKind::Primary,
                        BtnKind::Tonal,
                        BtnKind::Ghost,
                        BtnKind::Danger,
                        BtnKind::DangerFilled,
                        BtnKind::SecureFilled,
                    ] {
                        Btn::new(kind, format!("{kind:?}")).icon(icons::CHECK).show(ui);
                    }
                    Btn::tonal("Active").active(true).show(ui);
                    Btn::tonal("Small").small().show(ui);
                    ui.add_enabled(false, Btn::primary("Disabled"));
                    w::icon_button(ui, icons::MORE, "More");
                });
                w::banner(ui, "b1", Tone::Info, icons::TRANSFER, LONG, Some("128 of 342 files, 11.8 MB/s"), |ui| {
                    Btn::ghost("Pause").small().show(ui);
                    Btn::ghost("Details").small().show(ui);
                });
                w::banner(ui, "b2", Tone::Secure, icons::SHIELD, "Encrypted vault is on", None, |ui| {
                    Btn::ghost("Details").small().show(ui);
                });
                w::banner(ui, "b3", Tone::Warn, icons::PASTE, "2 items ready to copy", None, |_| ());
                ui.horizontal_wrapped(|ui| {
                    for (tone, word) in [
                        (Tone::Neutral, "Cancelled"),
                        (Tone::Info, "Running"),
                        (Tone::Secure, "Completed"),
                        (Tone::Warn, "Paused"),
                        (Tone::Danger, "Failed"),
                    ] {
                        w::badge(ui, tone, tone.icon(), word);
                    }
                });
                w::section_title(ui, "List rows", Some(3));
                ui.spacing_mut().item_spacing.y = 2.0;
                for (i, name) in ["alps_sunrise.jpg", "年度报告 2026 最终版.pdf", LONG].iter().enumerate() {
                    w::list_row(ui, 40.0, i == 1, Sense::click(), |ui| {
                        w::split_row(
                            ui,
                            i,
                            40.0,
                            80.0,
                            |ui| {
                                w::checkbox(ui, i == 1);
                                w::elided_label(ui, name, crate::theme::regular(14.0), p.text_primary);
                            },
                            |ui| {
                                w::elided_label(ui, "2.3 MB", crate::theme::regular(12.5), p.text_muted);
                                w::icon_button_small(ui, icons::MORE, "More");
                            },
                        );
                    });
                }
                ui.spacing_mut().item_spacing.y = 8.0;
                w::section_title(ui, "Cards", None);
                w::card_grid(ui, "cards", 3, 200.0, 96.0, |ui, i| {
                    w::card(ui, |ui| {
                        w::two_line_label(
                            ui,
                            if i == 0 { LONG } else { "minio-homelab" },
                            crate::theme::medium(14.0),
                            "https://s3.homelab.example.com:9000",
                            crate::theme::regular(12.5),
                        );
                        w::progress_bar(ui, Some(0.2 + 0.3 * i as f32), Tone::Info);
                    });
                });
                w::empty_state(ui, icons::TRANSFER, "No transfers yet", "Uploads, downloads, copies and moves show up here while they run.", |ui| {
                    Btn::tonal("Refresh").show(ui);
                });
            });
        });
}

fn dialog(ctx: &Context) {
    let mut name = "vault_crypt".to_string();
    let mut empty = String::new();
    let mut secret = "correct horse battery".to_string();
    let mut quality = 60u8;
    let mut algo = 1;
    let mut size = 2;
    let (mut on, mut off) = (true, false);
    w::dialog(
        ctx,
        "gallery",
        "Dialog title 标题 that may be rather long but stays on one line",
        520.0,
        |ui| {
            w::text_field(ui, "Name", &mut name, "", Some("Letters, digits, - and _"), None);
            w::text_field(ui, "Endpoint", &mut empty, "https://…", None, Some("Enter the address of the server, for example https://s3.example.com"));
            w::field(ui, "Password", None, None, |ui| {
                w::split_row(
                    ui,
                    "pw",
                    CONTROL_H,
                    160.0,
                    |ui| TextInput::new(&mut secret).password(true).show(ui),
                    |ui| Btn::tonal("Generate").icon(icons::GENERATE).show(ui),
                );
            });
            w::select_field(ui, "sel", "Base remote", LONG, None, |ui| {
                MenuItem::choice(true, "local").show(ui);
            });
            w::field(ui, "Format", None, None, |ui| {
                w::segmented_fill(ui, &mut algo, &[(0, "WebP (lossy)"), (1, "JPEG"), (2, "WebP (lossless)"), (3, "PNG (lossless)")])
            });
            w::segmented(ui, &mut size, &[(1, "720 px"), (2, "1080 px"), (3, "4K")]);
            w::slider_row(ui, "Image quality", &mut quality, 10..=95, "%");
            w::checkbox_row(ui, &mut on, "Encrypt folder names", Some("People with access to the storage can't read them."));
            w::checkbox_row(ui, &mut off, "Merge with existing remotes", None);
            w::switch_row(ui, &mut on, "Cache previews", Some("Keeps small copies of pictures in a hidden folder."));
            w::search_input(ui, &mut name, "Filter", 240.0);
            w::text_area(ui, &mut empty, "Paste rclone.conf here", 3);
            w::note(ui, Tone::Warn, "Missing base remote \"deleted-remote\" referenced by orphan_crypt. Add it first, otherwise the encrypted remote can't be opened.");
            ui.add_space(SPACE_LG);
        },
        |ui| {
            Btn::primary("Save").show(ui);
            Btn::ghost("Cancel").show(ui);
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                Btn::tonal("Validate").show(ui);
            });
        },
    );
}
