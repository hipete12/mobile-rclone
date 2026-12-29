use crate::helpers::{format_bytes, format_duration, format_speed};
use crate::models::{
    ProgressDetailTarget, TransferBatchDirection, TransferBatchStatus,
};
use crate::state::DesktopAppState;
use crate::theme::ThemePalette;
use crate::ui::icons;
use crate::ui::widgets::Btn;
use egui::{Align, CornerRadius, Layout, RichText, Sense, Stroke};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum TransferFilter {
    #[default]
    All,
    Active,
    Completed,
    Failed,
}

impl TransferFilter {
    const ALL: [Self; 4] = [Self::All, Self::Active, Self::Completed, Self::Failed];

    fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Active => "Active",
            Self::Completed => "Completed",
            Self::Failed => "Failed",
        }
    }
}

pub fn render_transfers_screen(ui: &mut egui::Ui, state: &mut DesktopAppState) {
    let palette = ThemePalette::for_mode(state.theme_mode);
    let filter_id = egui::Id::new("transfers_tab_filter");
    let mut filter = ui
        .data(|d| d.get_temp::<TransferFilter>(filter_id))
        .unwrap_or_default();

    let batches_snap = state.batches.clone();
    let jobs_snap = state.transfers.clone();

    let active_batches = batches_snap.iter().filter(|b| b.status.is_active()).count();
    let active_jobs = jobs_snap
        .iter()
        .filter(|j| j.status == "running" || j.status == "pending")
        .count();
    let active_count = active_batches + active_jobs;
    let total_speed: f64 = batches_snap
        .iter()
        .filter(|b| b.status.is_active())
        .map(|b| b.speed_bytes_per_sec)
        .sum::<f64>()
        + jobs_snap
            .iter()
            .filter(|j| j.status == "running")
            .map(|j| j.speed_bytes_per_sec)
            .sum::<f64>();

    // Compact summary header bar
    egui::Frame::new()
        .fill(palette.bg_surface)
        .stroke(Stroke::new(1.0_f32, palette.border_subtle))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Transfers")
                        .strong()
                        .size(crate::theme::FONT_HEADER),
                );
                ui.separator();
                if active_count > 0 {
                    let speed_txt = format_speed(total_speed);
                    ui.label(
                        RichText::new(if speed_txt.is_empty() {
                            format!("{} active", active_count)
                        } else {
                            format!("{} active • {}", active_count, speed_txt)
                        })
                        .size(crate::theme::FONT_HEADER_SUB)
                        .strong()
                        .color(palette.accent_primary),
                    );
                } else {
                    ui.label(
                        RichText::new(format!(
                            "{} batch(es) • {} job(s)",
                            batches_snap.len(),
                            jobs_snap.len()
                        ))
                        .size(crate::theme::FONT_HEADER_SUB)
                        .color(palette.text_muted),
                    );
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Clear Finished").clicked() {
                        state.clear_finished_batches();
                        state.clear_finished_transfers();
                    }
                    if ui.button("Refresh").clicked() {
                        state.refresh_transfers();
                    }
                });
            });

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                for chip in TransferFilter::ALL {
                    let selected = filter == chip;
                    if ui
                        .selectable_label(
                            selected,
                            RichText::new(chip.label()).size(crate::theme::FONT_SMALL),
                        )
                        .clicked()
                    {
                        filter = chip;
                        ui.data_mut(|d| d.insert_temp(filter_id, filter));
                    }
                }
            });
        });

    ui.add_space(8.0);

    let filtered_batches: Vec<_> = batches_snap
        .into_iter()
        .filter(|b| match filter {
            TransferFilter::All => true,
            TransferFilter::Active => b.status.is_active() || b.status == TransferBatchStatus::Paused,
            TransferFilter::Completed => b.status == TransferBatchStatus::Completed,
            TransferFilter::Failed => matches!(
                b.status,
                TransferBatchStatus::Failed | TransferBatchStatus::Cancelled
            ),
        })
        .collect();

    let filtered_jobs: Vec<_> = jobs_snap
        .into_iter()
        .filter(|j| match filter {
            TransferFilter::All => true,
            TransferFilter::Active => j.status == "running" || j.status == "pending",
            TransferFilter::Completed => j.status == "completed",
            TransferFilter::Failed => j.status == "failed" || j.status == "cancelled",
        })
        .collect();

    let show_cache_card = state.folder_cache_status.as_ref().is_some_and(|s| s.is_syncing)
        || state.background_cache_status.is_running;

    if filtered_batches.is_empty() && filtered_jobs.is_empty() && !show_cache_card {
        ui.add_space(28.0);
        ui.vertical_centered(|ui| {
            ui.label(
                RichText::new("No matching transfers")
                    .size(crate::theme::FONT_ROW_TITLE)
                    .strong(),
            );
            ui.label(
                RichText::new(
                    "Bulk folder uploads, downloads, copies, and moves appear here with live file counts and speed.",
                )
                .size(crate::theme::FONT_ROW_META)
                .color(palette.text_muted),
            );
        });
        return;
    }

    egui::ScrollArea::vertical().show(ui, |ui| {
        if show_cache_card {
            let status = state.folder_cache_status.clone().unwrap_or_default();
            let card_resp = egui::Frame::new()
                .fill(palette.teal_banner_bg)
                .stroke(Stroke::new(1.0_f32, palette.teal_banner_stroke))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(10.0)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("{} .img Media Cache Sync", icons::CACHE))
                                .size(crate::theme::FONT_ROW_TITLE)
                                .strong()
                                .color(palette.accent_teal),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button("Details").clicked() {
                                state.open_progress_detail(ProgressDetailTarget::MediaCache);
                            }
                            if status.is_syncing && ui.button("Stop").clicked() {
                                state.cancel_current_folder_cache_sync();
                            }
                        });
                    });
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
                                    "{}/{} • {}",
                                    status.processed_count,
                                    status.total_to_process,
                                    status.current_file_name
                                )),
                        );
                    } else if state.background_cache_status.is_running {
                        let bg = &state.background_cache_status;
                        ui.label(
                            RichText::new(format!(
                                "Background crawler: {}:{} ({} queued)",
                                bg.active_remote, bg.active_path, bg.queued_folders
                            ))
                            .size(crate::theme::FONT_ROW_META)
                            .color(palette.text_muted),
                        );
                    }
                })
                .response;
            if card_resp.interact(Sense::click()).clicked() {
                state.open_progress_detail(ProgressDetailTarget::MediaCache);
            }
            ui.add_space(6.0);
        }

        for batch in filtered_batches {
            let status_color = match batch.status {
                TransferBatchStatus::Preparing | TransferBatchStatus::Running => palette.accent_primary,
                TransferBatchStatus::Paused => palette.accent_amber,
                TransferBatchStatus::Completed => palette.accent_teal,
                TransferBatchStatus::Failed => palette.accent_danger,
                TransferBatchStatus::Cancelled => palette.text_muted,
            };
            let dir_tag = match batch.direction {
                TransferBatchDirection::Upload => "UPLOAD",
                TransferBatchDirection::Download => "DOWNLOAD",
            };

            let resp = egui::Frame::new()
                .fill(palette.bg_card)
                .stroke(Stroke::new(1.0_f32, palette.border_subtle))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(10.0)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        egui::Frame::new()
                            .fill(palette.bg_surface_alt)
                            .corner_radius(CornerRadius::same(4))
                            .inner_margin(egui::Margin::symmetric(6, 2))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(dir_tag)
                                        .size(crate::theme::FONT_BADGE)
                                        .strong()
                                        .color(palette.accent_primary),
                                );
                            });
                        let controls_reserve = 265.0;
                        let title_w = ((ui.available_width() - controls_reserve).max(90.0)) * 0.68;
                        ui.allocate_ui_with_layout(
                            egui::vec2(title_w, 18.0),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.set_max_width(title_w);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&batch.title)
                                            .size(crate::theme::FONT_ROW_TITLE)
                                            .strong(),
                                    )
                                    .truncate(),
                                );
                            },
                        );
                        ui.label(
                            RichText::new(format!(
                                "{}/{} files",
                                batch.completed_files, batch.total_files
                            ))
                            .size(crate::theme::FONT_ROW_META)
                            .color(palette.text_muted),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.add(Btn::ghost("Details")).clicked() {
                                state.open_progress_detail(ProgressDetailTarget::Batch(
                                    batch.id.clone(),
                                ));
                            }
                            if batch.status.is_active() {
                                if ui.button("Cancel").clicked() {
                                    state.cancel_batch(&batch.id);
                                }
                                if ui.button("Pause").clicked() {
                                    state.pause_batch(&batch.id);
                                }
                            } else if matches!(
                                batch.status,
                                TransferBatchStatus::Paused | TransferBatchStatus::Failed
                            ) {
                                if ui.button("Cancel").clicked() {
                                    state.cancel_batch(&batch.id);
                                }
                                if ui
                                    .button(
                                        RichText::new("Resume")
                                            .color(palette.accent_teal)
                                            .strong(),
                                    )
                                    .clicked()
                                {
                                    state.resume_batch(&batch.id);
                                }
                            }
                            ui.label(
                                RichText::new(batch.status.label())
                                    .size(crate::theme::FONT_BADGE)
                                    .strong()
                                    .color(status_color),
                            );
                        });
                    });

                    ui.add_space(4.0);
                    let frac = batch.overall_progress();
                    let transferred = batch.transferred_bytes_overall();
                    ui.add(
                        egui::ProgressBar::new(frac)
                            .desired_width(ui.available_width())
                            .text(format!(
                                "{:.0}% • {} / {}",
                                frac * 100.0,
                                format_bytes(transferred),
                                format_bytes(batch.total_bytes)
                            )),
                    );

                    ui.horizontal(|ui| {
                        let subtitle = if !batch.active_file_name.is_empty() {
                            format!("Active: {}", batch.active_file_name)
                        } else {
                            batch.status_detail.clone()
                        };
                        let right_reserve = 140.0;
                        let sub_w = (ui.available_width() - right_reserve).max(90.0);
                        ui.allocate_ui_with_layout(
                            egui::vec2(sub_w, 16.0),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.set_max_width(sub_w);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(subtitle)
                                            .size(crate::theme::FONT_ROW_META)
                                            .color(palette.text_muted),
                                    )
                                    .truncate(),
                                );
                            },
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if let Some(eta) = batch.eta_seconds() {
                                ui.label(
                                    RichText::new(format!("ETA {}", format_duration(eta)))
                                        .size(crate::theme::FONT_ROW_META)
                                        .color(palette.text_muted),
                                );
                            }
                            let speed = format_speed(batch.speed_bytes_per_sec);
                            if !speed.is_empty() {
                                ui.label(
                                    RichText::new(speed)
                                        .size(crate::theme::FONT_ROW_META)
                                        .color(palette.accent_primary),
                                );
                            }
                        });
                    });
                })
                .response;

            if resp.interact(Sense::click()).clicked() {
                state.open_progress_detail(ProgressDetailTarget::Batch(batch.id));
            }
            ui.add_space(6.0);
        }

        for job in filtered_jobs {
            let status_color = match job.status.as_str() {
                "completed" => palette.accent_teal,
                "failed" => palette.accent_danger,
                "cancelled" => palette.accent_amber,
                _ => palette.accent_primary,
            };

            let resp = egui::Frame::new()
                .fill(palette.bg_card)
                .stroke(Stroke::new(1.0_f32, palette.border_subtle))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(10.0)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        egui::Frame::new()
                            .fill(palette.bg_surface_alt)
                            .corner_radius(CornerRadius::same(4))
                            .inner_margin(egui::Margin::symmetric(6, 2))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(job.operation.to_uppercase())
                                        .size(crate::theme::FONT_BADGE)
                                        .strong()
                                        .color(palette.accent_primary),
                                );
                            });
                        let right_reserve = 210.0;
                        let route_w = (ui.available_width() - right_reserve).max(90.0);
                        ui.allocate_ui_with_layout(
                            egui::vec2(route_w, 18.0),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.set_max_width(route_w);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!(
                                            "{}:{} -> {}:{}",
                                            job.src_remote, job.src_path, job.dst_remote, job.dst_path
                                        ))
                                        .size(crate::theme::FONT_ROW_TITLE - 0.5),
                                    )
                                    .truncate(),
                                );
                            },
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.add(Btn::ghost("Details")).clicked() {
                                state.open_progress_detail(ProgressDetailTarget::Job(
                                    job.id.clone(),
                                ));
                            }
                            if (job.status == "running" || job.status == "pending")
                                && ui.button("Cancel").clicked()
                            {
                                state.cancel_transfer(&job.id);
                            }
                            ui.label(
                                RichText::new(job.status.to_uppercase())
                                    .size(crate::theme::FONT_BADGE)
                                    .strong()
                                    .color(status_color),
                            );
                        });
                    });

                    ui.add_space(4.0);
                    if job.total_bytes > 0 {
                        let frac = job.progress_fraction().unwrap_or(0.0);
                        ui.add(
                            egui::ProgressBar::new(frac)
                                .desired_width(ui.available_width())
                                .text(format!(
                                    "{:.0}% • {} / {}",
                                    frac * 100.0,
                                    format_bytes(job.transferred_bytes),
                                    format_bytes(job.total_bytes)
                                )),
                        );
                    }
                    ui.horizontal(|ui| {
                        if !job.error.is_empty() {
                            ui.label(
                                RichText::new(&job.error)
                                    .small()
                                    .color(palette.accent_danger),
                            );
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if let Some(eta) = job.eta_seconds() {
                                ui.label(
                                    RichText::new(format!("ETA {}", format_duration(eta)))
                                        .small()
                                        .color(palette.text_muted),
                                );
                            }
                            let speed = format_speed(job.speed_bytes_per_sec);
                            if !speed.is_empty() {
                                ui.label(
                                    RichText::new(speed)
                                        .small()
                                        .color(palette.accent_primary),
                                );
                            }
                        });
                    });
                })
                .response;

            if resp.interact(Sense::click()).clicked() {
                state.open_progress_detail(ProgressDetailTarget::Job(job.id));
            }
            ui.add_space(6.0);
        }
    });
}
