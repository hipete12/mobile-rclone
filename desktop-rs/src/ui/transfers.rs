use crate::helpers::{format_bytes, format_duration, format_speed};
use crate::state::DesktopAppState;
use crate::theme::{
    ACCENT_AMBER, ACCENT_DANGER, ACCENT_PRIMARY, ACCENT_TEAL, BG_CARD, BG_SURFACE, TEXT_MUTED,
};
use egui::{Align, CornerRadius, Layout, ProgressBar, RichText};

pub fn render_transfers_screen(ui: &mut egui::Ui, state: &mut DesktopAppState) {
    // Compact top header
    egui::Frame::new()
        .fill(BG_SURFACE)
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Background Transfers").strong().size(16.0));
                let running = state
                    .transfers
                    .iter()
                    .filter(|t| t.status == "running" || t.status == "pending")
                    .count();
                if running > 0 {
                    ui.label(
                        RichText::new(format!("• {} active", running))
                            .small()
                            .color(ACCENT_PRIMARY),
                    );
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Clear Finished").clicked() {
                        state.clear_finished_transfers();
                    }
                    if ui.button("Refresh").clicked() {
                        state.refresh_transfers();
                    }
                });
            });
        });

    ui.add_space(6.0);

    if state.transfers.is_empty() {
        ui.centered_and_justified(|ui| {
            ui.label(
                RichText::new(
                    "No transfers yet. Upload, download, copy, or move files to see live progress and speed here.",
                )
                .color(TEXT_MUTED),
            );
        });
        return;
    }

    let jobs = state.transfers.clone();
    egui::ScrollArea::vertical().show(ui, |ui| {
        for job in jobs {
            egui::Frame::new()
                .fill(BG_CARD)
                .corner_radius(CornerRadius::same(10))
                .inner_margin(10.0)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let status_color = match job.status.as_str() {
                            "completed" => ACCENT_TEAL,
                            "running" => ACCENT_PRIMARY,
                            "failed" => ACCENT_DANGER,
                            _ => ACCENT_AMBER,
                        };
                        ui.label(
                            RichText::new(job.operation.to_ascii_uppercase())
                                .small()
                                .strong()
                                .color(ACCENT_PRIMARY),
                        );
                        ui.label(
                            RichText::new(format!(
                                "{}:/{}  ->  {}:/{}",
                                job.src_remote, job.src_path, job.dst_remote, job.dst_path
                            ))
                            .strong(),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if (job.status == "running" || job.status == "pending")
                                && ui.button("Cancel").clicked()
                            {
                                state.cancel_transfer(&job.id);
                            }
                            ui.label(
                                RichText::new(&job.status)
                                    .small()
                                    .strong()
                                    .color(status_color),
                            );
                        });
                    });

                    ui.add_space(4.0);
                    let progress = if job.status == "completed" {
                        1.0
                    } else if job.total_bytes > 0 {
                        (job.transferred_bytes as f32 / job.total_bytes as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    ui.add(
                        ProgressBar::new(progress)
                            .desired_height(6.0)
                            .animate(job.status == "running"),
                    );
                    ui.horizontal(|ui| {
                        let mut parts: Vec<String> = Vec::new();
                        if job.total_bytes > 0 {
                            let pct = (progress * 100.0).round() as u32;
                            parts.push(format!(
                                "{} / {} ({}%)",
                                format_bytes(job.transferred_bytes),
                                format_bytes(job.total_bytes),
                                pct
                            ));
                        } else if job.transferred_bytes > 0 {
                            parts.push(format_bytes(job.transferred_bytes));
                        }
                        let speed = format_speed(job.speed_bytes_per_sec);
                        if !speed.is_empty() {
                            if job.status == "completed" {
                                parts.push(format!("Avg {}", speed));
                            } else {
                                parts.push(speed);
                            }
                        }
                        if job.status == "running"
                            && job.total_bytes > job.transferred_bytes
                            && job.speed_bytes_per_sec > 1.0
                        {
                            let eta_s = ((job.total_bytes - job.transferred_bytes) as f64
                                / job.speed_bytes_per_sec)
                                .ceil()
                                .max(1.0) as u64;
                            parts.push(format!("~{} left", format_duration(eta_s)));
                        }
                        let detail = parts.join(" • ");
                        let detail_color = if job.status == "running" {
                            ACCENT_PRIMARY
                        } else {
                            TEXT_MUTED
                        };
                        ui.label(RichText::new(detail).small().color(detail_color));
                        if !job.error.is_empty() {
                            ui.label(RichText::new(&job.error).small().color(ACCENT_DANGER));
                        }
                    });
                });
            ui.add_space(6.0);
        }
    });
}
