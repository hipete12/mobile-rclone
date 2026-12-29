use crate::helpers::{format_bytes, format_duration, format_speed};
use crate::models::{
    DesktopBatchItem, DesktopTransferBatch, FileEntry, ProgressDetailTarget,
    TransferBatchItemStatus, TransferBatchStatus, TransferJob,
};
use crate::state::DesktopAppState;
use crate::theme::{
    medium, regular, semibold, ThemePalette, FONT_ICON_ROW, FONT_ROW_META,
    FONT_ROW_TITLE, FONT_SMALL, RADIUS_CONTROL, SPACE_MD, SPACE_SM, SPACE_XS,
};
use crate::ui::icons;
use crate::ui::transfers::{
    batch_direction, batch_route, batch_status, is_job_active, job_operation, job_route,
    job_status, job_title, route_line,
};
use crate::ui::widgets::{
    badge, card_grid, floating_dialog, divider, elided_label, help_text, note, paint_icon, paint_text,
    progress_bar, section_title, split_row, Btn, Tone,
};
use egui::{pos2, vec2, Align, Layout, Rect, Sense, Ui, Vec2};

/// What a button in the footer asks for. The dialog body only shows data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    Pause,
    Resume,
    CancelTransfer,
    Remove,
    SyncCache,
    StopCache,
    Close,
}

const WIDTH: f32 = 640.0;

pub fn render_progress_detail_modal(ctx: &egui::Context, state: &mut DesktopAppState) {
    let Some(target) = state.progress_detail_target.clone() else {
        return;
    };
    let action = match &target {
        ProgressDetailTarget::Batch(id) => {
            match state.batches.iter().find(|b| &b.id == id) {
                Some(batch) => batch_dialog(ctx, batch),
                None => gone_dialog(ctx),
            }
        }
        ProgressDetailTarget::Job(id) => match state.transfers.iter().find(|j| &j.id == id) {
            Some(job) => job_dialog(ctx, job),
            None => gone_dialog(ctx),
        },
        ProgressDetailTarget::MediaCache => cache_dialog(ctx, state),
    };
    match (action, &target) {
        (Some(Action::Close), _) => state.close_progress_detail(),
        (Some(Action::Pause), ProgressDetailTarget::Batch(id)) => state.pause_batch(id),
        (Some(Action::Resume), ProgressDetailTarget::Batch(id)) => state.resume_batch(id),
        (Some(Action::CancelTransfer), ProgressDetailTarget::Batch(id)) => state.cancel_batch(id),
        (Some(Action::CancelTransfer), ProgressDetailTarget::Job(id)) => state.cancel_transfer(id),
        (Some(Action::Remove), ProgressDetailTarget::Batch(id)) => {
            state.remove_batch(id);
            state.close_progress_detail();
        }
        (Some(Action::SyncCache), _) => state.sync_current_folder_cache_now(),
        (Some(Action::StopCache), _) => state.cancel_current_folder_cache_sync(),
        _ => {}
    }
}

/// Footer shared by the dialogs: Close at the right end, then the buttons, the main one first. A
/// destructive one goes to the left end.
fn footer(ui: &mut Ui, buttons: Vec<(Btn<'_>, Action)>, left: Option<(Btn<'_>, Action)>) -> Option<Action> {
    let mut chosen = None;
    for (btn, action) in buttons {
        if btn.show(ui).clicked() {
            chosen = Some(action);
        }
    }
    if let Some((btn, action)) = left {
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            if btn.show(ui).clicked() {
                chosen = Some(action);
            }
        });
    }
    chosen
}

fn gone_dialog(ctx: &egui::Context) -> Option<Action> {
    let mut action = None;
    let out = floating_dialog(
        ctx,
        "progress",
        "Transfer details",
        440.0,
        |ui| help_text(ui, "This transfer is no longer in the list. It was cleared or removed."),
        |ui| action = footer(ui, vec![(Btn::tonal("Close"), Action::Close)], None),
    );
    if out.close {
        action = Some(Action::Close);
    }
    action
}

// ---------------------------------------------------------------------------------------------
// Pieces
// ---------------------------------------------------------------------------------------------

/// Icon, name, route and status at the top of the dialog.
fn heading(
    ui: &mut Ui,
    icon: &str,
    title: &str,
    verb: &str,
    (from, to): &(String, String),
    (tone, status_icon, word): (Tone, &str, &str),
) {
    let p = ThemePalette::of(ui);
    split_row(
        ui,
        "heading",
        44.0,
        120.0,
        |ui| {
            ui.spacing_mut().item_spacing.x = SPACE_MD;
            let (r, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
            ui.painter()
                .rect_filled(r, RADIUS_CONTROL, p.bg_surface_alt);
            paint_icon(ui, r.center(), icon, FONT_ICON_ROW, p.text_primary);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                elided_label(ui, title, semibold(FONT_ROW_TITLE), p.text_primary);
                route_line(ui, verb, from, to);
            });
        },
        |ui| badge(ui, tone, status_icon, word),
    );
}

/// Section title without the height of a row of controls.
fn group_title(ui: &mut Ui, text: &str, count: Option<usize>) {
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = 20.0;
        section_title(ui, text, count);
    });
}

/// Equal cells with a label over a value, in full rows.
fn metrics(ui: &mut Ui, cells: &[(&str, String, Tone)]) {
    let p = ThemePalette::of(ui);
    let columns = if cells.len() == 4 { 4.0 } else { 3.0 };
    let gap_before = ui.spacing().item_spacing.y;
    ui.spacing_mut().item_spacing.y = 0.0;
    let min_w = (ui.available_width() - SPACE_MD * (columns - 1.0)) / columns - 1.0;
    card_grid(ui, cells[0].0, cells.len(), min_w, 58.0, |ui, i| {
        let (label, value, tone) = &cells[i];
        let rect = ui.max_rect();
        ui.painter().rect_filled(rect, RADIUS_CONTROL, p.bg_base);
        let inner = rect.shrink2(vec2(SPACE_MD, 9.0));
        let (top, bottom) = inner.split_top_bottom_at_fraction(0.44);
        paint_text(ui, top, label, regular(FONT_SMALL), p.text_muted, Align::Min);
        let color = if *tone == Tone::Neutral { p.text_primary } else { tone.color(&p) };
        let text = if value.is_empty() { "–" } else { value };
        paint_text(ui, bottom, text, medium(15.0), color, Align::Min);
    });
    ui.spacing_mut().item_spacing.y = gap_before;
    ui.add_space(SPACE_SM);
}

fn percent(fraction: f32) -> String {
    format!("{:.0}%", fraction * 100.0)
}

/// Label of the cell that shows how much was transferred.
fn done_label(total: i64) -> String {
    if total > 0 {
        format!("Done of {}", format_bytes(total))
    } else {
        "Transferred".to_string()
    }
}

fn done_of(done: i64, total: i64) -> String {
    if total > 0 {
        format!("{} of {}", format_bytes(done), format_bytes(total))
    } else {
        format_bytes(done)
    }
}

/// Error text in a soft box, wrapped in full.
fn error_box(ui: &mut Ui, text: &str) {
    let p = ThemePalette::of(ui);
    egui::Frame::new()
        .fill(p.danger_banner_bg)
        .corner_radius(RADIUS_CONTROL)
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| note(ui, Tone::Danger, text));
}

// ---------------------------------------------------------------------------------------------
// Batch
// ---------------------------------------------------------------------------------------------

fn batch_dialog(ctx: &egui::Context, batch: &DesktopTransferBatch) -> Option<Action> {
    let (icon, verb) = batch_direction(batch.direction);
    let mut action = None;
    let out = floating_dialog(
        ctx,
        "progress",
        &format!("{verb} details"),
        WIDTH,
        |ui| batch_body(ui, batch, icon, verb),
        |ui| {
            let close = (Btn::ghost("Close"), Action::Close);
            let cancel = (
                Btn::danger("Cancel transfer"),
                Action::CancelTransfer,
            );
            action = match batch.status {
                s if s.is_active() => footer(
                    ui,
                    vec![(Btn::tonal("Pause").icon(icons::PAUSE), Action::Pause), close],
                    Some(cancel),
                ),
                TransferBatchStatus::Paused | TransferBatchStatus::Failed => footer(
                    ui,
                    vec![(Btn::primary("Resume").icon(icons::PLAY), Action::Resume), close],
                    Some(cancel),
                ),
                _ => footer(
                    ui,
                    vec![(Btn::tonal("Close"), Action::Close)],
                    Some((
                        Btn::ghost("Remove from list").icon(icons::DELETE),
                        Action::Remove,
                    )),
                ),
            };
        },
    );
    if out.close {
        action = Some(Action::Close);
    }
    action
}

fn batch_body(ui: &mut Ui, batch: &DesktopTransferBatch, icon: &str, verb: &str) {
    let p = ThemePalette::of(ui);
    let (tone, status_icon) = batch_status(batch.status);
    heading(
        ui,
        icon,
        &batch.title,
        verb,
        &batch_route(batch),
        (tone, status_icon, batch.status.label()),
    );
    let fraction = batch.overall_progress();
    progress_bar(ui, Some(fraction), tone);
    ui.add_space(SPACE_XS);
    let failed_tone = if batch.failed_files > 0 { Tone::Danger } else { Tone::Neutral };
    metrics(
        ui,
        &[
            ("Progress", percent(fraction), Tone::Neutral),
            (
                &done_label(batch.total_bytes),
                format_bytes(batch.transferred_bytes_overall()),
                Tone::Neutral,
            ),
            ("Files", format!("{} of {}", batch.completed_files, batch.total_files), Tone::Neutral),
            ("Speed", format_speed(batch.speed_bytes_per_sec), Tone::Neutral),
            (
                "Time left",
                batch.eta_seconds().map_or_else(String::new, format_duration),
                Tone::Neutral,
            ),
            ("Failed", batch.failed_files.to_string(), failed_tone),
        ],
    );
    ui.add_space(SPACE_XS);

    if !batch.active_file_name.is_empty() {
        split_row(
            ui,
            "current",
            20.0,
            80.0,
            |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                elided_label(ui, "Now", medium(FONT_ROW_META), p.text_primary);
                elided_label(ui, &batch.active_file_name, regular(FONT_ROW_META), p.text_muted);
            },
            |ui| {
                let text = done_of(batch.active_file_transferred, batch.active_file_total);
                elided_label(ui, &text, regular(FONT_ROW_META), p.text_muted);
            },
        );
        let fraction = if batch.active_file_total > 0 {
            batch.active_file_transferred as f32 / batch.active_file_total as f32
        } else {
            0.0
        };
        progress_bar(ui, Some(fraction), Tone::Info);
        ui.add_space(SPACE_XS);
    } else if !batch.status_detail.is_empty() {
        help_text(ui, &batch.status_detail);
    }
    if !batch.last_error.is_empty() {
        error_box(ui, &batch.last_error);
    }

    ui.add_space(SPACE_XS);
    group_title(ui, "Files", Some(batch.items.len()));
    ui.spacing_mut().item_spacing.y = 0.0;
    for (i, item) in batch.items.iter().enumerate() {
        if i > 0 {
            divider(ui);
        }
        item_row(ui, item);
    }
}

/// Width of the size and status columns of the file list.
const SIZE_W: f32 = 76.0;
const STATUS_W: f32 = 78.0;

fn item_row(ui: &mut Ui, item: &DesktopBatchItem) {
    let p = ThemePalette::of(ui);
    let (word, icon, tone) = match item.status {
        TransferBatchItemStatus::Completed => ("Done", icons::SUCCESS, Tone::Secure),
        TransferBatchItemStatus::Running => ("Running", icons::TRANSFER, Tone::Info),
        TransferBatchItemStatus::Failed => ("Failed", icons::ERROR, Tone::Danger),
        TransferBatchItemStatus::Pending => ("Waiting", icons::PENDING, Tone::Neutral),
    };
    let w = ui.available_width();
    let text_x = 28.0;
    let error = (!item.error.is_empty()).then(|| {
        ui.painter().layout(
            item.error.clone(),
            regular(FONT_SMALL),
            p.accent_danger,
            w - text_x - STATUS_W - SPACE_MD,
        )
    });
    let line_h = 36.0;
    let h = line_h + error.as_ref().map_or(0.0, |g| g.size().y + 8.0);
    let (rect, response) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    // Batches can have thousands of files.
    if !ui.is_rect_visible(rect) {
        return;
    }
    let line = Rect::from_min_size(rect.min, vec2(w, line_h));
    let cy = line.center().y;
    let entry = FileEntry {
        name: item.display_name.clone(),
        ..Default::default()
    };
    let (file_icon, tint) = icons::icon_for_entry(&entry, &p);
    paint_icon(ui, pos2(line.left() + 9.0, cy), file_icon, 17.0, tint);

    let status = Rect::from_min_max(pos2(line.right() - STATUS_W, line.top()), line.max);
    let size = Rect::from_min_max(
        pos2(status.left() - SPACE_MD - SIZE_W, line.top()),
        pos2(status.left() - SPACE_MD, line.bottom()),
    );
    let name = Rect::from_min_max(
        pos2(line.left() + text_x, line.top()),
        pos2(size.left() - SPACE_SM, line.bottom()),
    );
    let elided = paint_text(ui, name, &item.display_name, regular(13.5), p.text_primary, Align::Min);
    let bytes = format_bytes(item.size_bytes);
    paint_text(ui, size, &bytes, regular(FONT_ROW_META), p.text_muted, Align::Max);
    let color = tone.color(&p);
    paint_icon(ui, pos2(status.left() + 12.0, cy), icon, 15.0, color);
    let word_rect = Rect::from_min_max(pos2(status.left() + 26.0, line.top()), status.max);
    paint_text(ui, word_rect, word, medium(FONT_ROW_META), color, Align::Min);
    if let Some(g) = error {
        ui.painter()
            .galley(pos2(name.left(), line.bottom() - 4.0), g, p.accent_danger);
    }
    if elided {
        response.on_hover_text(&item.display_name);
    }
}

// ---------------------------------------------------------------------------------------------
// Single transfer
// ---------------------------------------------------------------------------------------------

fn job_dialog(ctx: &egui::Context, job: &TransferJob) -> Option<Action> {
    let (icon, verb) = job_operation(job);
    let mut action = None;
    let out = floating_dialog(
        ctx,
        "progress",
        &format!("{verb} details"),
        WIDTH,
        |ui| {
            let (tone, status_icon, word) = job_status(&job.status);
            let route = job_route(job);
            heading(ui, icon, job_title(job), &verb, &route, (tone, status_icon, &word));
            let known = job.progress_fraction();
            let finished = job.status == "completed";
            let bar = match known {
                None if job.status == "running" => None,
                None => Some(if finished { 1.0 } else { 0.0 }),
                f => f,
            };
            progress_bar(ui, bar, tone);
            ui.add_space(SPACE_XS);
            metrics(
                ui,
                &[
                    ("Progress", known.map_or_else(String::new, percent), Tone::Neutral),
                    (
                        &done_label(job.total_bytes),
                        format_bytes(job.transferred_bytes),
                        Tone::Neutral,
                    ),
                    ("Speed", format_speed(job.speed_bytes_per_sec), Tone::Neutral),
                    (
                        "Time left",
                        job.eta_seconds().map_or_else(String::new, format_duration),
                        Tone::Neutral,
                    ),
                ],
            );
            ui.add_space(SPACE_XS);
            if !job.error.is_empty() {
                error_box(ui, &job.error);
            }
            place(ui, "From", &route.0);
            place(ui, "To", &route.1);
        },
        |ui| {
            let close = vec![(Btn::tonal("Close"), Action::Close)];
            let cancel = is_job_active(&job.status).then(|| {
                (Btn::danger("Cancel transfer"), Action::CancelTransfer)
            });
            action = footer(ui, close, cancel);
        },
    );
    if out.close {
        action = Some(Action::Close);
    }
    action
}

/// One end of a transfer with its complete path.
fn place(ui: &mut Ui, label: &str, path: &str) {
    let p = ThemePalette::of(ui);
    let label_w = 52.0;
    let w = ui.available_width();
    let mut job = egui::text::LayoutJob::simple(
        path.to_owned(),
        regular(13.0),
        p.text_primary,
        w - label_w,
    );
    // Paths have few spaces to break at.
    job.wrap.break_anywhere = true;
    let galley = ui.painter().layout_job(job);
    let (rect, _) = ui.allocate_exact_size(vec2(w, galley.size().y.max(18.0)), Sense::hover());
    let label_rect = Rect::from_min_size(rect.min, vec2(label_w, 17.0));
    paint_text(ui, label_rect, label, regular(13.0), p.text_muted, Align::Min);
    ui.painter()
        .galley(pos2(rect.left() + label_w, rect.top()), galley, p.text_primary);
}

// ---------------------------------------------------------------------------------------------
// Preview cache
// ---------------------------------------------------------------------------------------------

fn cache_dialog(ctx: &egui::Context, state: &DesktopAppState) -> Option<Action> {
    let status = state.folder_cache_status.clone().unwrap_or_default();
    let bg = &state.background_cache_status;
    let mut action = None;
    let out = floating_dialog(
        ctx,
        "progress",
        "Preview cache",
        WIDTH,
        |ui| {
            let p = ThemePalette::of(ui);
            group_title(ui, "This folder", None);
            help_text(
                ui,
                "Small copies of pictures and videos in a hidden .img folder make this folder open faster. The originals stay untouched.",
            );
            if status.is_syncing {
                let fraction = if status.total_to_process > 0 {
                    status.processed_count as f32 / status.total_to_process as f32
                } else {
                    0.0
                };
                ui.add_space(SPACE_XS);
                split_row(
                    ui,
                    "current",
                    20.0,
                    80.0,
                    |ui| {
                        elided_label(
                            ui,
                            &status.current_file_name,
                            regular(FONT_ROW_META),
                            p.text_muted,
                        );
                    },
                    |ui| {
                        let text =
                            format!("{} of {}", status.processed_count, status.total_to_process);
                        elided_label(ui, &text, medium(FONT_ROW_META), p.text_primary);
                    },
                );
                progress_bar(ui, Some(fraction), Tone::Info);
            }
            ui.add_space(SPACE_XS);
            metrics(
                ui,
                &[
                    ("Previews", status.cached_item_count.to_string(), Tone::Neutral),
                    ("Added in .img", format_bytes(status.total_cached_bytes), Tone::Neutral),
                    ("Originals", format_bytes(status.total_original_bytes), Tone::Neutral),
                    ("Saved per view", format_bytes(status.saved_bytes()), Tone::Neutral),
                ],
            );
            if let Some(err) = &status.last_error {
                ui.add_space(SPACE_XS);
                error_box(ui, err);
            }

            ui.add_space(SPACE_MD);
            group_title(ui, "Other folders, in the background", None);
            if bg.is_running {
                let text = format!("Working on {}:{}", bg.active_remote, bg.active_path);
                elided_label(ui, &text, regular(FONT_SMALL), p.text_muted);
                if !bg.active_file_name.is_empty() {
                    elided_label(ui, &bg.active_file_name, regular(FONT_SMALL), p.text_muted);
                }
            } else {
                help_text(ui, "Nothing to do right now.");
            }
            ui.add_space(SPACE_XS);
            let running = if bg.is_running { "Running" } else { "Idle" };
            let tone = if bg.is_running { Tone::Info } else { Tone::Neutral };
            metrics(
                ui,
                &[
                    ("Status", running.to_string(), tone),
                    ("Folders waiting", bg.queued_folders.to_string(), Tone::Neutral),
                    ("Done this session", bg.completed_folders.to_string(), Tone::Neutral),
                ],
            );
        },
        |ui| {
            let main = if status.is_syncing {
                (Btn::tonal("Stop").icon(icons::STOP), Action::StopCache)
            } else {
                (Btn::primary("Sync now").icon(icons::REFRESH), Action::SyncCache)
            };
            action = footer(ui, vec![main, (Btn::ghost("Close"), Action::Close)], None);
        },
    );
    if out.close {
        action = Some(Action::Close);
    }
    action
}
