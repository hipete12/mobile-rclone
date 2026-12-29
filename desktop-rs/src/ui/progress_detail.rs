use crate::helpers::{format_bytes, format_duration, format_speed};
use crate::models::{
    ProgressDetailTarget, TransferBatchDirection, TransferBatchItemStatus, TransferBatchStatus,
};
use crate::state::DesktopAppState;
use crate::theme::ThemePalette;
use egui::{Align, CornerRadius, Layout, RichText, Stroke};

pub fn render_progress_detail_modal(ctx: &egui::Context, state: &mut DesktopAppState) {
    let Some(target) = state.progress_detail_target.clone() else {
        return;
    };
    let palette = ThemePalette::for_mode(state.theme_mode);
    let mut open = true;

    let title = match &target {
        ProgressDetailTarget::Batch(_) => "Batch Transfer Progress",
        ProgressDetailTarget::Job(_) => "Transfer Job Details",
        ProgressDetailTarget::MediaCache => ".img Media Cache Progress",
    };

    egui::Window::new(title)
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .default_width(660.0)
        .default_height(480.0)
        .show(ctx, |ui| match &target {
            ProgressDetailTarget::Batch(batch_id) => {
                let Some(batch) = state.batches.iter().find(|b| &b.id == batch_id).cloned() else {
                    ui.label("This transfer batch is no longer available.");
                    if ui.button("Close").clicked() {
                        state.close_progress_detail();
                    }
                    return;
                };
                render_batch_detail(ui, state, &palette, &batch);
            }
            ProgressDetailTarget::Job(job_id) => {
                let Some(job) = state.transfers.iter().find(|j| &j.id == job_id).cloned() else {
                    ui.label("This transfer job has been cleared.");
                    if ui.button("Close").clicked() {
                        state.close_progress_detail();
                    }
                    return;
                };
                render_job_detail(ui, state, &palette, &job);
            }
            ProgressDetailTarget::MediaCache => {
                render_media_cache_detail(ui, state, &palette);
            }
        });

    if !open {
        state.close_progress_detail();
    }
}

fn render_batch_detail(
    ui: &mut egui::Ui,
    state: &mut DesktopAppState,
    palette: &ThemePalette,
    batch: &crate::models::DesktopTransferBatch,
) {
    let dir_label = match batch.direction {
        TransferBatchDirection::Upload => "Bulk Upload",
        TransferBatchDirection::Download => "Bulk Download",
    };
    let status_color = match batch.status {
        TransferBatchStatus::Preparing | TransferBatchStatus::Running => palette.accent_primary,
        TransferBatchStatus::Paused => palette.accent_amber,
        TransferBatchStatus::Completed => palette.accent_teal,
        TransferBatchStatus::Failed => palette.accent_danger,
        TransferBatchStatus::Cancelled => palette.text_muted,
    };

    egui::Frame::new()
        .fill(palette.bg_card)
        .stroke(Stroke::new(1.0_f32, palette.border_subtle))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(&batch.title).strong().size(15.0));
                egui::Frame::new()
                    .fill(palette.bg_surface_alt)
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(egui::Margin::symmetric(6, 2))
                    .show(ui, |ui| {
                        ui.label(RichText::new(dir_label).small().color(palette.accent_primary));
                    });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(batch.status.label()).strong().color(status_color));
                });
            });
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!(
                    "{}:{} -> {}:{}",
                    batch.src_remote,
                    if batch.src_dir.is_empty() { "/" } else { &batch.src_dir },
                    batch.dst_remote,
                    if batch.dst_dir.is_empty() { "/" } else { &batch.dst_dir }
                ))
                .small()
                .color(palette.text_muted),
            );
            if !batch.status_detail.is_empty() {
                ui.label(RichText::new(&batch.status_detail).small());
            }
            ui.add_space(6.0);
            let frac = batch.overall_progress();
            let transferred = batch.transferred_bytes_overall();
            ui.add(
                egui::ProgressBar::new(frac)
                    .desired_width(ui.available_width())
                    .text(format!(
                        "{:.0}% • {}/{} files • {} / {}",
                        frac * 100.0,
                        batch.completed_files,
                        batch.total_files,
                        format_bytes(transferred),
                        format_bytes(batch.total_bytes)
                    )),
            );
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                let speed = format_speed(batch.speed_bytes_per_sec);
                if !speed.is_empty() {
                    ui.label(
                        RichText::new(format!("Speed: {}", speed))
                            .small()
                            .color(palette.accent_primary),
                    );
                }
                if let Some(eta) = batch.eta_seconds() {
                    ui.label(
                        RichText::new(format!("ETA: {}", format_duration(eta)))
                            .small()
                            .color(palette.text_muted),
                    );
                }
                if batch.failed_files > 0 {
                    ui.label(
                        RichText::new(format!("{} failed", batch.failed_files))
                            .small()
                            .color(palette.accent_danger),
                    );
                }
            });
            if !batch.active_file_name.is_empty() {
                ui.add_space(4.0);
                let active_frac = if batch.active_file_total > 0 {
                    (batch.active_file_transferred as f32 / batch.active_file_total as f32)
                        .clamp(0.0, 1.0)
                } else {
                    0.0
                };
                ui.label(
                    RichText::new(format!(
                        "Active file: {} ({} / {})",
                        batch.active_file_name,
                        format_bytes(batch.active_file_transferred),
                        format_bytes(batch.active_file_total)
                    ))
                    .small()
                    .color(palette.text_muted),
                );
                ui.add(
                    egui::ProgressBar::new(active_frac)
                        .desired_width(ui.available_width()),
                );
            }
            if !batch.last_error.is_empty() {
                ui.add_space(4.0);
                egui::Frame::new()
                    .fill(palette.danger_banner_bg)
                    .stroke(Stroke::new(1.0_f32, palette.danger_banner_stroke))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(6.0)
                    .show(ui, |ui| {
                        ui.label(RichText::new(&batch.last_error).small().color(palette.accent_danger));
                    });
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if batch.status.is_active() {
                    if ui.button("Pause").clicked() {
                        state.pause_batch(&batch.id);
                    }
                    if ui
                        .button(RichText::new("Cancel").color(palette.accent_danger))
                        .clicked()
                    {
                        state.cancel_batch(&batch.id);
                    }
                } else if matches!(batch.status, TransferBatchStatus::Paused | TransferBatchStatus::Failed)
                {
                    if ui
                        .button(RichText::new("Resume").color(palette.accent_teal).strong())
                        .clicked()
                    {
                        state.resume_batch(&batch.id);
                    }
                    if ui
                        .button(RichText::new("Cancel").color(palette.accent_danger))
                        .clicked()
                    {
                        state.cancel_batch(&batch.id);
                    }
                } else if ui.button("Remove").clicked() {
                    state.remove_batch(&batch.id);
                    state.close_progress_detail();
                }
            });
        });

    ui.add_space(8.0);
    ui.label(RichText::new(format!("Files ({})", batch.items.len())).strong());
    ui.add_space(4.0);
    egui::ScrollArea::vertical()
        .id_salt("batch_detail_items_scroll")
        .show(ui, |ui| {
            for item in &batch.items {
                let (badge, badge_col) = match item.status {
                    TransferBatchItemStatus::Completed => ("Done", palette.accent_teal),
                    TransferBatchItemStatus::Running => ("Running", palette.accent_primary),
                    TransferBatchItemStatus::Failed => ("Failed", palette.accent_danger),
                    TransferBatchItemStatus::Pending => ("Pending", palette.text_muted),
                };
                egui::Frame::new()
                    .fill(palette.bg_surface)
                    .stroke(Stroke::new(1.0_f32, palette.border_subtle))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(8.0)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&item.display_name).strong().small());
                            ui.label(
                                RichText::new(format_bytes(item.size_bytes))
                                    .small()
                                    .color(palette.text_muted),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(RichText::new(badge).small().strong().color(badge_col));
                            });
                        });
                        if !item.error.is_empty() {
                            ui.label(
                                RichText::new(&item.error)
                                    .small()
                                    .color(palette.accent_danger),
                            );
                        }
                    });
                ui.add_space(3.0);
            }
        });
}

fn render_job_detail(
    ui: &mut egui::Ui,
    state: &mut DesktopAppState,
    palette: &ThemePalette,
    job: &crate::models::TransferJob,
) {
    let pct = job.progress_fraction().unwrap_or(0.0);
    egui::Frame::new()
        .fill(palette.bg_card)
        .stroke(Stroke::new(1.0_f32, palette.border_subtle))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(job.operation.to_uppercase()).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(job.status.to_uppercase()).strong());
                });
            });
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!(
                    "{}:{} -> {}:{}",
                    job.src_remote, job.src_path, job.dst_remote, job.dst_path
                ))
                .small()
                .color(palette.text_muted),
            );
            ui.add_space(6.0);
            if job.total_bytes > 0 {
                ui.add(
                    egui::ProgressBar::new(pct)
                        .desired_width(ui.available_width())
                        .text(format!(
                            "{:.0}% • {} / {}",
                            pct * 100.0,
                            format_bytes(job.transferred_bytes),
                            format_bytes(job.total_bytes)
                        )),
                );
            } else {
                ui.label(format!(
                    "Transferred: {}",
                    format_bytes(job.transferred_bytes)
                ));
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let speed = format_speed(job.speed_bytes_per_sec);
                if !speed.is_empty() {
                    ui.label(
                        RichText::new(format!("Speed: {}", speed))
                            .small()
                            .color(palette.accent_primary),
                    );
                }
                if let Some(eta) = job.eta_seconds() {
                    ui.label(
                        RichText::new(format!("ETA: {}", format_duration(eta)))
                            .small()
                            .color(palette.text_muted),
                    );
                }
            });
            if !job.error.is_empty() {
                ui.add_space(4.0);
                ui.label(RichText::new(&job.error).small().color(palette.accent_danger));
            }
            if job.status == "running" || job.status == "pending" {
                ui.add_space(6.0);
                if ui
                    .button(RichText::new("Cancel Transfer").color(palette.accent_danger))
                    .clicked()
                {
                    state.cancel_transfer(&job.id);
                }
            }
        });
}

fn render_media_cache_detail(
    ui: &mut egui::Ui,
    state: &mut DesktopAppState,
    palette: &ThemePalette,
) {
    let status = state.folder_cache_status.clone().unwrap_or_default();
    let bg = state.background_cache_status.clone();
    let orig_mb = status.total_original_bytes as f64 / (1024.0 * 1024.0);
    let cache_mb = status.total_cached_bytes as f64 / (1024.0 * 1024.0);
    let view_saved_mb = status.saved_bytes() as f64 / (1024.0 * 1024.0);

    egui::Frame::new()
        .fill(palette.bg_card)
        .stroke(Stroke::new(1.0_f32, palette.border_subtle))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.label(RichText::new("Current Folder .img Cache").strong());
            ui.add_space(4.0);
            if status.is_syncing {
                let frac = if status.total_to_process > 0 {
                    status.processed_count as f32 / status.total_to_process as f32
                } else {
                    0.0
                };
                ui.add(
                    egui::ProgressBar::new(frac)
                        .desired_width(ui.available_width())
                        .text(format!(
                            "{}/{} processed • {}",
                            status.processed_count, status.total_to_process, status.current_file_name
                        )),
                );
            }
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!(
                    "Cached previews: {} item(s) • {:.2} MB added in .img/ (originals untouched: {:.2} MB)",
                    status.cached_item_count, cache_mb, orig_mb
                ))
                .small(),
            );
            ui.label(
                RichText::new(format!(
                    "Saves ~{:.2} MB per folder view in transfer bandwidth when previewing cached copies.",
                    view_saved_mb
                ))
                .small()
                .color(palette.accent_teal),
            );
            if let Some(err) = &status.last_error {
                ui.label(RichText::new(err).small().color(palette.accent_danger));
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if status.is_syncing {
                    if ui.button("Pause / Stop").clicked() {
                        state.cancel_current_folder_cache_sync();
                    }
                } else if ui.button("Sync Now").clicked() {
                    state.sync_current_folder_cache_now();
                }
            });
        });

    ui.add_space(8.0);
    egui::Frame::new()
        .fill(palette.bg_card)
        .stroke(Stroke::new(1.0_f32, palette.border_subtle))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.label(RichText::new("Background Crawler").strong());
            ui.add_space(4.0);
            ui.label(
                RichText::new(if bg.is_running {
                    format!(
                        "Active: {}:{} ({}) • {} queued • {} completed",
                        bg.active_remote,
                        bg.active_path,
                        bg.active_file_name,
                        bg.queued_folders,
                        bg.completed_folders
                    )
                } else {
                    format!(
                        "Idle • {} queued • {} folder(s) completed this session",
                        bg.queued_folders, bg.completed_folders
                    )
                })
                .small()
                .color(palette.text_muted),
            );
        });
}
