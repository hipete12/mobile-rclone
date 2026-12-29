use crate::helpers::{format_bytes, format_duration, format_speed};
use crate::models::{
    DesktopTransferBatch, ProgressDetailTarget, TransferBatchDirection, TransferBatchStatus,
    TransferJob,
};
use crate::state::DesktopAppState;
use crate::theme::{
    medium, regular, ThemePalette, FONT_ICON_ROW, FONT_ROW_META, FONT_ROW_TITLE,
    GUTTER, RADIUS_CARD, RADIUS_CONTROL, SPACE_LG, SPACE_MD, SPACE_SM, SPACE_XS,
};
use crate::ui::icons;
use crate::ui::widgets::{
    badge, elided_galley, elided_label, empty_state, gutter, note, page_header, paint_icon,
    paint_text, progress_bar, segmented, split_row, Btn, BtnKind, Tone,
};
use egui::{pos2, vec2, Align, Layout, Margin, Rect, Response, Sense, Stroke, Ui, UiBuilder, Vec2};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum TransferFilter {
    #[default]
    All,
    Active,
    Completed,
    Failed,
}

impl TransferFilter {
    const OPTIONS: [(Self, &'static str); 4] = [
        (Self::All, "All"),
        (Self::Active, "Active"),
        (Self::Completed, "Completed"),
        (Self::Failed, "Failed"),
    ];

    fn shows_batch(self, status: TransferBatchStatus) -> bool {
        match self {
            Self::All => true,
            Self::Active => status.is_active() || status == TransferBatchStatus::Paused,
            Self::Completed => status == TransferBatchStatus::Completed,
            Self::Failed => matches!(
                status,
                TransferBatchStatus::Failed | TransferBatchStatus::Cancelled
            ),
        }
    }

    fn shows_job(self, status: &str) -> bool {
        match self {
            Self::All => true,
            Self::Active => is_job_active(status),
            Self::Completed => status == "completed",
            Self::Failed => status == "failed" || status == "cancelled",
        }
    }

    /// Icon, title and text of the empty list.
    fn empty(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::All => (
                icons::TRANSFER,
                "No transfers yet",
                "Uploads, downloads, copies and moves show up here with their progress and speed.",
            ),
            Self::Active => (
                icons::TRANSFER,
                "Nothing is running",
                "Transfers that are running, waiting or paused show up here.",
            ),
            Self::Completed => (
                icons::SUCCESS,
                "No completed transfers",
                "Finished transfers stay here until you clear them.",
            ),
            Self::Failed => (
                icons::ERROR,
                "No failed transfers",
                "Transfers that failed or were cancelled show up here.",
            ),
        }
    }
}

/// Where the screen keeps the chosen filter between frames.
pub(super) fn filter_id() -> egui::Id {
    egui::Id::new("transfers_tab_filter")
}

pub(super) fn is_job_active(status: &str) -> bool {
    status == "running" || status == "pending"
}

// ---------------------------------------------------------------------------------------------
// Wording shared with the progress dialog
// ---------------------------------------------------------------------------------------------

pub(super) fn batch_status(status: TransferBatchStatus) -> (Tone, &'static str) {
    match status {
        TransferBatchStatus::Preparing => (Tone::Info, icons::PENDING),
        TransferBatchStatus::Running => (Tone::Info, icons::TRANSFER),
        TransferBatchStatus::Paused => (Tone::Warn, icons::PAUSE),
        TransferBatchStatus::Completed => (Tone::Secure, icons::SUCCESS),
        TransferBatchStatus::Failed => (Tone::Danger, icons::ERROR),
        TransferBatchStatus::Cancelled => (Tone::Neutral, icons::CANCELLED),
    }
}

pub(super) fn batch_direction(direction: TransferBatchDirection) -> (&'static str, &'static str) {
    match direction {
        TransferBatchDirection::Upload => (icons::UPLOAD, "Upload"),
        TransferBatchDirection::Download => (icons::DOWNLOAD, "Download"),
    }
}

/// Tone, icon and word for the status of a single transfer.
pub(super) fn job_status(status: &str) -> (Tone, &'static str, String) {
    let (tone, icon) = match status {
        "running" => (Tone::Info, icons::TRANSFER),
        "pending" => (Tone::Info, icons::PENDING),
        "completed" => (Tone::Secure, icons::SUCCESS),
        "failed" => (Tone::Danger, icons::ERROR),
        "cancelled" => (Tone::Neutral, icons::CANCELLED),
        _ => (Tone::Neutral, icons::INFO),
    };
    let word = if status == "pending" { "Waiting".to_string() } else { capitalized(status) };
    (tone, icon, word)
}

pub(super) fn job_operation(job: &TransferJob) -> (&'static str, String) {
    let icon = match job.operation.as_str() {
        "copy" => icons::COPY,
        "move" => icons::FORWARD,
        "upload" => icons::UPLOAD,
        "download" => icons::DOWNLOAD,
        _ => icons::TRANSFER,
    };
    (icon, capitalized(&job.operation))
}

pub(super) fn job_title(job: &TransferJob) -> &str {
    let name = |path: &'_ str| path.trim_end_matches('/').rfind('/').map_or(0, |i| i + 1);
    let title = &job.src_path[name(&job.src_path)..];
    if title.is_empty() {
        &job.src_remote
    } else {
        title
    }
}

pub(super) fn job_route(job: &TransferJob) -> (String, String) {
    (
        format!("{}:{}", job.src_remote, job.src_path),
        format!("{}:{}", job.dst_remote, job.dst_path),
    )
}

pub(super) fn batch_route(batch: &DesktopTransferBatch) -> (String, String) {
    let end = |remote: &str, dir: &str| format!("{remote}:{}", if dir.is_empty() { "/" } else { dir });
    (
        end(&batch.src_remote, &batch.src_dir),
        end(&batch.dst_remote, &batch.dst_dir),
    )
}

fn capitalized(word: &str) -> String {
    let mut chars = word.chars();
    chars
        .next()
        .map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

/// "Upload  from → to" on one line. Both ends share the width; what doesn't fit is shown on hover.
pub(super) fn route_line(ui: &mut Ui, verb: &str, from: &str, to: &str) -> Response {
    let p = ThemePalette::of(ui);
    let font = regular(FONT_ROW_META);
    let w = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(w, 18.0), Sense::hover());
    let mut x = rect.left();
    if !verb.is_empty() {
        let g = elided_galley(ui.painter(), verb, medium(FONT_ROW_META), p.text_muted, w * 0.4);
        let pos = pos2(x, rect.center().y - g.size().y * 0.5);
        x += g.size().x + SPACE_SM;
        ui.painter().galley(pos, g, p.text_muted);
    }
    let arrow_w = 26.0;
    let room = (rect.right() - x - arrow_w).max(32.0);
    let natural = |text: &str| {
        elided_galley(ui.painter(), text, font.clone(), p.text_muted, f32::INFINITY)
            .size()
            .x
    };
    let (from_w, to_w) = (natural(from), natural(to));
    // A short end gives its spare width to the other one.
    let from_max = room - to_w.min(room * 0.5);
    let from_g = elided_galley(ui.painter(), from, font.clone(), p.text_muted, from_max);
    let to_g = elided_galley(
        ui.painter(),
        to,
        font,
        p.text_muted,
        room - from_w.min(from_max),
    );
    let elided = from_g.elided || to_g.elided;
    let y = |h: f32| rect.center().y - h * 0.5;
    let from_right = x + from_g.size().x;
    ui.painter()
        .galley(pos2(x, y(from_g.size().y)), from_g, p.text_muted);
    let arrow = pos2(from_right + arrow_w * 0.5, rect.center().y);
    paint_icon(ui, arrow, icons::FORWARD, 14.0, p.text_faint);
    ui.painter()
        .galley(pos2(from_right + arrow_w, y(to_g.size().y)), to_g, p.text_muted);
    if elided {
        response.on_hover_ui(|ui| {
            ui.label(format!("From {from}"));
            ui.label(format!("To {to}"));
        })
    } else {
        response
    }
}

// ---------------------------------------------------------------------------------------------
// Card
// ---------------------------------------------------------------------------------------------

/// Everything a transfer card shows, for batches, single transfers and the preview cache.
#[derive(Default)]
struct CardView {
    icon: &'static str,
    title: String,
    verb: String,
    from: String,
    to: String,
    status: Option<(Tone, &'static str, String)>,
    /// `None` when the total isn't known.
    fraction: Option<f32>,
    /// The bar moves although the total isn't known.
    busy: bool,
    amount: String,
    speed: String,
    time_left: String,
    files: String,
    /// Current file or what the transfer is doing.
    detail: String,
    error: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CardAction {
    Resume,
    Pause,
    Cancel,
    Stop,
    Details,
}

impl CardAction {
    fn label(self) -> &'static str {
        match self {
            Self::Resume => "Resume",
            Self::Pause => "Pause",
            Self::Cancel => "Cancel",
            Self::Stop => "Stop",
            Self::Details => "Details",
        }
    }
    fn icon(self) -> &'static str {
        match self {
            Self::Resume => icons::PLAY,
            Self::Pause => icons::PAUSE,
            Self::Cancel => icons::CLOSE,
            Self::Stop => icons::STOP,
            Self::Details => icons::INFO,
        }
    }
}

/// Draws one card and returns the clicked action; a click elsewhere on the card opens the details.
fn transfer_card(ui: &mut Ui, id: &str, view: &CardView, actions: &[CardAction]) -> Option<CardAction> {
    let p = ThemePalette::of(ui);
    let mut chosen = None;
    let scope = ui.scope_builder(
        UiBuilder::new()
            .id_salt(("transfer", id))
            .sense(Sense::click()),
        |ui| {
            let hovered = ui.response().contains_pointer();
            let stroke = if p.is_dark {
                Stroke::NONE
            } else {
                Stroke::new(1.0_f32, if hovered { p.control_strong } else { p.border_subtle })
            };
            let fill = if hovered && p.is_dark {
                p.bg_card.lerp_to_gamma(p.hover, 0.35)
            } else {
                p.bg_card
            };
            egui::Frame::new()
                .fill(fill)
                .stroke(stroke)
                .corner_radius(RADIUS_CARD)
                .inner_margin(Margin::symmetric(SPACE_LG as i8, SPACE_MD as i8))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 0.0;
                    chosen = card_contents(ui, view, actions);
                });
        },
    );
    if chosen.is_none() && scope.response.clicked() {
        chosen = Some(CardAction::Details);
    }
    chosen
}

const ICON_BOX: f32 = 40.0;

fn card_contents(ui: &mut Ui, view: &CardView, actions: &[CardAction]) -> Option<CardAction> {
    let p = ThemePalette::of(ui);
    let labelled = ui.available_width() >= 620.0;
    let tone = view.status.as_ref().map_or(Tone::Info, |s| s.0);

    let (_, chosen) = split_row(
        ui,
        "head",
        ICON_BOX,
        120.0,
        |ui| {
            ui.spacing_mut().item_spacing.x = SPACE_MD;
            let (r, _) = ui.allocate_exact_size(Vec2::splat(ICON_BOX), Sense::hover());
            ui.painter()
                .rect_filled(r, RADIUS_CONTROL, p.bg_surface_alt);
            paint_icon(ui, r.center(), view.icon, FONT_ICON_ROW, p.text_primary);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                elided_label(ui, &view.title, medium(FONT_ROW_TITLE), p.text_primary);
                if view.to.is_empty() {
                    elided_label(ui, &view.from, regular(FONT_ROW_META), p.text_muted);
                } else {
                    route_line(ui, &view.verb, &view.from, &view.to);
                }
            });
        },
        |ui| {
            ui.spacing_mut().item_spacing.x = SPACE_XS;
            let mut chosen = None;
            for &action in actions {
                let kind = if action == CardAction::Resume { BtnKind::Tonal } else { BtnKind::Ghost };
                let btn = if labelled {
                    Btn::new(kind, action.label())
                } else {
                    Btn::icon_only(kind, action.icon(), action.label())
                };
                if btn.small().show(ui).clicked() {
                    chosen = Some(action);
                }
            }
            chosen
        },
    );

    ui.add_space(SPACE_MD);
    let fraction = if view.busy { None } else { Some(view.fraction.unwrap_or(0.0)) };
    progress_bar(ui, fraction, tone);
    ui.add_space(SPACE_SM);
    meta_line(ui, view);

    if !view.error.is_empty() {
        ui.add_space(6.0);
        note(ui, Tone::Danger, &view.error);
    }
    chosen
}

/// Status and numbers at fixed positions, so they line up down the list and don't jump.
fn meta_line(ui: &mut Ui, view: &CardView) {
    let p = ThemePalette::of(ui);
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, 22.0), Sense::hover());
    let mut x = rect.left();
    if let Some((tone, icon, word)) = &view.status {
        let cell = Rect::from_min_size(rect.min, vec2(104.0, rect.height()));
        let mut badge_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(cell)
                .layout(Layout::left_to_right(Align::Center))
                .id_salt("status"),
        );
        badge(&mut badge_ui, *tone, icon, word);
        x += 112.0;
    }
    let mut cell = |ui: &Ui, text: &str, width: f32, strong: bool| {
        let r = Rect::from_min_size(pos2(x, rect.top()), vec2(width, rect.height()));
        x += width + SPACE_MD;
        if strong {
            paint_text(ui, r, text, medium(FONT_ROW_META), p.text_primary, Align::Min);
        } else {
            paint_text(ui, r, text, regular(FONT_ROW_META), p.text_muted, Align::Min);
        }
    };
    let percent = view
        .fraction
        .map_or_else(String::new, |f| format!("{:.0}%", f * 100.0));
    let wide = w >= 760.0;
    cell(ui, &percent, 36.0, true);
    cell(ui, &view.amount, if wide { 146.0 } else { 136.0 }, false);
    if wide {
        cell(ui, &view.files, 116.0, false);
    }
    // At rest there is no speed: narrow cards use its place for the file count.
    let moving = !view.speed.is_empty() || !view.time_left.is_empty();
    if wide || moving {
        cell(ui, &view.speed, 70.0, false);
    }
    let rest = |x: f32| Rect::from_min_max(pos2(x.min(rect.right()), rect.top()), rect.max);
    let text = |ui: &Ui, r: Rect, text: &str, align: Align| {
        if r.width() > 24.0 && paint_text(ui, r, text, regular(FONT_ROW_META), p.text_muted, align) {
            ui.interact(r, ui.id().with(("meta", r.left() as i32)), Sense::hover())
                .on_hover_text(text);
        }
    };
    if wide {
        cell(ui, &view.time_left, 88.0, false);
        text(ui, rest(x), &view.detail, Align::Max);
        return;
    }
    if moving {
        text(ui, rest(x), &view.time_left, Align::Max);
        let line = match (view.files.is_empty(), view.detail.is_empty()) {
            (false, false) => format!("{}, {}", view.files, view.detail),
            (false, true) => view.files.clone(),
            (true, _) => view.detail.clone(),
        };
        if !line.is_empty() {
            ui.add_space(6.0);
            elided_label(ui, &line, regular(FONT_ROW_META), p.text_muted);
        }
    } else {
        text(ui, rest(x), &view.files, Align::Max);
        if !view.detail.is_empty() {
            ui.add_space(6.0);
            elided_label(ui, &view.detail, regular(FONT_ROW_META), p.text_muted);
        }
    }
}

fn amount(done: i64, total: i64) -> String {
    if total > 0 {
        format!("{} of {}", format_bytes(done), format_bytes(total))
    } else if done > 0 {
        format_bytes(done)
    } else {
        String::new()
    }
}

fn time_left(seconds: Option<u64>) -> String {
    seconds.map_or_else(String::new, |s| format!("{} left", format_duration(s)))
}

fn batch_view(batch: &DesktopTransferBatch) -> CardView {
    let (icon, verb) = batch_direction(batch.direction);
    let (tone, status_icon) = batch_status(batch.status);
    let (from, to) = batch_route(batch);
    CardView {
        icon,
        title: batch.title.clone(),
        verb: verb.to_string(),
        from,
        to,
        status: Some((tone, status_icon, batch.status.label().to_string())),
        fraction: Some(batch.overall_progress()),
        busy: false,
        amount: amount(batch.transferred_bytes_overall(), batch.total_bytes),
        speed: format_speed(batch.speed_bytes_per_sec),
        time_left: time_left(batch.eta_seconds()),
        files: format!("{} of {} files", batch.completed_files, batch.total_files),
        detail: if batch.active_file_name.is_empty() {
            batch.status_detail.clone()
        } else {
            batch.active_file_name.clone()
        },
        error: if batch.status == TransferBatchStatus::Failed {
            batch.last_error.clone()
        } else {
            String::new()
        },
    }
}

fn job_view(job: &TransferJob) -> CardView {
    let (icon, verb) = job_operation(job);
    let (from, to) = job_route(job);
    CardView {
        icon,
        title: job_title(job).to_string(),
        verb,
        from,
        to,
        status: Some(job_status(&job.status)),
        fraction: match job.progress_fraction() {
            None if job.status == "completed" => Some(1.0),
            f => f,
        },
        busy: job.status == "running" && job.total_bytes <= 0,
        amount: amount(job.transferred_bytes, job.total_bytes),
        speed: format_speed(job.speed_bytes_per_sec),
        time_left: time_left(job.eta_seconds()),
        error: job.error.clone(),
        ..Default::default()
    }
}

fn batch_actions(status: TransferBatchStatus) -> &'static [CardAction] {
    use CardAction::{Cancel, Details, Pause, Resume};
    match status {
        s if s.is_active() => &[Pause, Cancel, Details],
        TransferBatchStatus::Paused | TransferBatchStatus::Failed => &[Resume, Cancel, Details],
        _ => &[Details],
    }
}

// ---------------------------------------------------------------------------------------------
// Screen
// ---------------------------------------------------------------------------------------------

pub fn render_transfers_screen(ui: &mut Ui, state: &mut DesktopAppState) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let mut filter = ui
        .data(|d| d.get_temp::<TransferFilter>(filter_id()))
        .unwrap_or_default();
    let batches = state.batches.clone();
    let jobs = state.transfers.clone();

    render_header(ui, state, &batches, &jobs);
    gutter(ui, |ui| {
        if segmented(ui, &mut filter, &TransferFilter::OPTIONS) {
            ui.data_mut(|d| d.insert_temp(filter_id(), filter));
        }
    });
    ui.add_space(SPACE_MD);

    let batches: Vec<_> = batches
        .into_iter()
        .filter(|b| filter.shows_batch(b.status))
        .collect();
    let jobs: Vec<_> = jobs
        .into_iter()
        .filter(|j| filter.shows_job(&j.status))
        .collect();
    let show_cache = state.folder_cache_status.as_ref().is_some_and(|s| s.is_syncing)
        || state.background_cache_status.is_running;

    if batches.is_empty() && jobs.is_empty() && !show_cache {
        let (icon, title, text) = filter.empty();
        empty_state(ui, icon, title, text, |_| {});
        return;
    }

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            gutter(ui, |ui| {
                ui.spacing_mut().item_spacing.y = SPACE_SM;
                if show_cache {
                    render_cache_card(ui, state);
                }
                for batch in &batches {
                    let action = transfer_card(ui, &batch.id, &batch_view(batch), batch_actions(batch.status));
                    match action {
                        Some(CardAction::Resume) => state.resume_batch(&batch.id),
                        Some(CardAction::Pause) => state.pause_batch(&batch.id),
                        Some(CardAction::Cancel) => state.cancel_batch(&batch.id),
                        Some(_) => {
                            state.open_progress_detail(ProgressDetailTarget::Batch(batch.id.clone()));
                        }
                        None => {}
                    }
                }
                for job in &jobs {
                    let actions: &[CardAction] = if is_job_active(&job.status) {
                        &[CardAction::Cancel, CardAction::Details]
                    } else {
                        &[CardAction::Details]
                    };
                    match transfer_card(ui, &job.id, &job_view(job), actions) {
                        Some(CardAction::Cancel) => state.cancel_transfer(&job.id),
                        Some(_) => {
                            state.open_progress_detail(ProgressDetailTarget::Job(job.id.clone()));
                        }
                        None => {}
                    }
                }
                ui.add_space(GUTTER - SPACE_SM);
            });
        });
}

fn render_header(
    ui: &mut Ui,
    state: &mut DesktopAppState,
    batches: &[DesktopTransferBatch],
    jobs: &[TransferJob],
) {
    let active = batches.iter().filter(|b| b.status.is_active()).count()
        + jobs.iter().filter(|j| is_job_active(&j.status)).count();
    let speed: f64 = batches
        .iter()
        .filter(|b| b.status.is_active())
        .map(|b| b.speed_bytes_per_sec)
        .chain(
            jobs.iter()
                .filter(|j| j.status == "running")
                .map(|j| j.speed_bytes_per_sec),
        )
        .sum();
    let count = |n: usize, one: &str, many: &str| {
        if n == 1 {
            format!("1 {one}")
        } else {
            format!("{n} {many}")
        }
    };
    let speed = format_speed(speed);
    let subtitle = if batches.is_empty() && jobs.is_empty() {
        "Nothing in the list".to_string()
    } else if active == 0 {
        format!(
            "{}, {}",
            count(batches.len(), "batch", "batches"),
            count(jobs.len(), "single transfer", "single transfers")
        )
    } else if speed.is_empty() {
        format!("{active} active")
    } else {
        format!("{active} active, {speed}")
    };
    page_header(ui, "Transfers", &subtitle, |ui| {
        if Btn::ghost("Refresh").icon(icons::REFRESH).show(ui).clicked() {
            state.refresh_transfers();
        }
        if Btn::tonal("Clear finished").icon(icons::CHECK).show(ui).clicked() {
            state.clear_finished_batches();
            state.clear_finished_transfers();
        }
    });
}

fn render_cache_card(ui: &mut Ui, state: &mut DesktopAppState) {
    let status = state.folder_cache_status.clone().unwrap_or_default();
    let bg = &state.background_cache_status;
    let mut view = CardView {
        icon: icons::CACHE,
        title: "Preview cache".into(),
        status: Some((Tone::Info, icons::TRANSFER, "Running".into())),
        ..Default::default()
    };
    if status.is_syncing {
        view.from = "Making small previews of the pictures and videos in this folder".into();
        view.fraction = Some(if status.total_to_process > 0 {
            status.processed_count as f32 / status.total_to_process as f32
        } else {
            0.0
        });
        view.amount = format!("{} of {} files", status.processed_count, status.total_to_process);
        view.detail = status.current_file_name.clone();
    } else {
        view.from = format!("In the background: {}:{}", bg.active_remote, bg.active_path);
        view.busy = true;
        view.amount = format!("{} folders waiting", bg.queued_folders);
    }
    let actions: &[CardAction] = if status.is_syncing {
        &[CardAction::Stop, CardAction::Details]
    } else {
        &[CardAction::Details]
    };
    match transfer_card(ui, "media_cache", &view, actions) {
        Some(CardAction::Stop) => state.cancel_current_folder_cache_sync(),
        Some(_) => state.open_progress_detail(ProgressDetailTarget::MediaCache),
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Shape};

    /// Clicks the text `target` on a running card and returns the resulting action.
    fn click(target: &str) -> Option<CardAction> {
        let ctx = egui::Context::default();
        crate::fonts::install_multilingual_fonts(&ctx);
        let view = CardView {
            title: "Camera Roll".into(),
            from: "device:Pictures".into(),
            to: "cloud:Pictures".into(),
            detail: "photo.jpg".into(),
            ..Default::default()
        };
        let mut chosen = None;
        let mut frame = |events: Vec<Event>| {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 400.0))),
                events,
                ..Default::default()
            };
            ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let actions = batch_actions(TransferBatchStatus::Running);
                    chosen = chosen.or(transfer_card(ui, "b", &view, actions));
                });
            })
        };
        frame(vec![]);
        let out = frame(vec![]);
        let pos = out
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == target => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                _ => None,
            })
            .expect("text on the card");
        frame(vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(vec![Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }]);
        }
        chosen
    }

    #[test]
    fn buttons_win_over_the_card_and_the_card_opens_the_details() {
        assert!(click("Pause") == Some(CardAction::Pause));
        assert!(click("Cancel") == Some(CardAction::Cancel));
        assert!(click("Details") == Some(CardAction::Details));
        assert!(click("Camera Roll") == Some(CardAction::Details));
        assert!(click("photo.jpg") == Some(CardAction::Details));
    }
}
