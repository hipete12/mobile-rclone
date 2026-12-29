use crate::helpers::preview_rclone_conf;
use crate::models::CryptSetupRequest;
use crate::state::DesktopAppState;
use crate::theme::ThemePalette;
use crate::ui::icons;
use crate::ui::widgets::Btn;
use egui::{Align, Color32, CornerRadius, Layout, RichText, Stroke, Vec2};
use std::collections::{BTreeMap, HashSet};

#[derive(Debug, Default)]
pub struct RemotesDialogState {
    pub show_add_edit: bool,
    pub editing_name: Option<String>,
    pub form_name: String,
    pub form_type: String,
    pub form_provider: String,
    pub form_params: BTreeMap<String, String>,
    pub show_advanced_options: bool,
    pub custom_key: String,
    pub custom_val: String,

    pub show_crypt_wizard: bool,
    pub crypt_name: String,
    pub crypt_base_remote: String,
    pub crypt_subpath: String,
    pub crypt_password: String,
    pub crypt_salt: String,
    pub crypt_fn_enc: String,
    pub crypt_dir_enc: bool,

    pub show_import_conf: bool,
    pub import_conf_text: String,
    pub import_merge: bool,

    pub show_pq_vault: bool,
    pub pq_passphrase: String,
    pub pq_import_b64: String,
    pub pq_merge: bool,

    pub show_security_info: bool,
    pub delete_remote_target: Option<String>,
}

impl RemotesDialogState {
    pub fn open_add_remote(&mut self, state: &mut DesktopAppState) {
        self.open_add_remote_with("s3", "Other", state);
    }

    pub fn open_add_remote_with(
        &mut self,
        backend_type: &str,
        provider: &str,
        state: &mut DesktopAppState,
    ) {
        self.show_add_edit = true;
        self.editing_name = None;
        self.form_name.clear();
        self.form_type = backend_type.to_string();
        self.form_provider = provider.to_string();
        self.form_params.clear();
        if !provider.is_empty() {
            let p_key = if backend_type == "webdav" {
                "vendor"
            } else {
                "provider"
            };
            self.form_params
                .insert(p_key.to_string(), provider.to_string());
        }
        self.show_advanced_options = false;
        self.custom_key.clear();
        self.custom_val.clear();
        state.active_schema = None;
        state.active_validation = None;
        state.load_backend_schema(&self.form_type, &self.form_provider);
    }

    pub fn open_edit_remote(&mut self, name: &str, r#type: &str, state: &mut DesktopAppState) {
        self.show_add_edit = true;
        self.editing_name = Some(name.to_string());
        self.form_name = name.to_string();
        self.form_type = r#type.to_string();
        self.form_provider.clear();
        self.form_params.clear();
        self.show_advanced_options = false;
        state.active_schema = None;
        state.active_validation = None;
        state.load_remote_config_for_edit(name);
        state.load_backend_schema(r#type, "");
    }

    pub fn open_crypt_wizard(&mut self, state: &mut DesktopAppState) {
        self.show_crypt_wizard = true;
        self.crypt_name = "vault_crypt".to_string();
        self.crypt_base_remote = state
            .remotes
            .iter()
            .find(|r| !r.is_crypt)
            .map(|r| r.name.clone())
            .unwrap_or_else(|| "local".to_string());
        self.crypt_subpath = "encrypted".to_string();
        self.crypt_password.clear();
        self.crypt_salt.clear();
        self.crypt_fn_enc = "standard".to_string();
        self.crypt_dir_enc = true;
        state.last_entropy = None;
    }
}

pub fn render_remotes_screen(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    state: &mut DesktopAppState,
    dialogs: &mut RemotesDialogState,
) {
    let palette = ThemePalette::for_mode(state.theme_mode);
    // Sync async helper results into open modals
    if let Some((name, params)) = state.loaded_edit_config.take() {
        if dialogs.editing_name.as_deref() == Some(name.as_str()) {
            let t = params.get("type").cloned().unwrap_or_else(|| dialogs.form_type.clone());
            let prov = params
                .get("provider")
                .or_else(|| params.get("vendor"))
                .cloned()
                .unwrap_or_default();
            dialogs.form_type = t.clone();
            dialogs.form_provider = prov.clone();
            dialogs.form_params = params;
            dialogs.form_params.remove("type");
            state.load_backend_schema(&t, &prov);
        }
    }
    if let Some((for_salt, sec)) = state.last_generated_secret.take() {
        if for_salt {
            dialogs.crypt_salt = sec.secret;
        } else {
            dialogs.crypt_password = sec.secret.clone();
            state.estimate_password_entropy(&sec.secret);
        }
    }
    if let Some((_prov, code)) = state.last_oauth_code.take() {
        dialogs.form_params.insert("token".to_string(), code);
    }

    let remotes_snap = state.remotes.clone();
    let crypt_count = remotes_snap.iter().filter(|r| r.is_crypt).count();
    let known_names: HashSet<String> = remotes_snap.iter().map(|r| r.name.clone()).collect();

    // Unified compact top header bar matching Files & Transfers tabs
    egui::Frame::new()
        .fill(palette.bg_surface)
        .stroke(Stroke::new(1.0_f32, palette.border_subtle))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Remotes")
                        .size(crate::theme::FONT_HEADER)
                        .strong(),
                );
                ui.separator();
                let summary = if crypt_count > 0 {
                    format!("{} configured • {} crypt • PQ Vault", remotes_snap.len(), crypt_count)
                } else {
                    format!("{} configured • PQ Vault", remotes_snap.len())
                };
                ui.label(
                    RichText::new(summary)
                        .size(crate::theme::FONT_HEADER_SUB)
                        .color(palette.text_muted),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .button(
                            RichText::new("+ Add Remote")
                                .color(palette.accent_primary)
                                .strong(),
                        )
                        .clicked()
                    {
                        dialogs.open_add_remote(state);
                    }
                    if ui
                        .add(Btn::tonal("Crypt").icon(icons::LOCK))
                        .clicked()
                    {
                        dialogs.open_crypt_wizard(state);
                    }
                    if ui.button("Import .conf").clicked() {
                        dialogs.import_merge = true;
                        dialogs.show_import_conf = true;
                    }
                    if ui.button("Export").clicked() {
                        state.export_rclone_conf();
                    }
                    if ui.button("PQ Backup").clicked() {
                        dialogs.pq_merge = true;
                        dialogs.show_pq_vault = true;
                    }
                    if ui.add(Btn::tonal("Security").icon(icons::SHIELD)).clicked() {
                        dialogs.show_security_info = true;
                    }
                });
            });
        });

    ui.add_space(6.0);

    // Full-width slim PQ Vault status strip
    egui::Frame::new()
        .fill(palette.teal_banner_bg)
        .stroke(Stroke::new(1.0_f32, palette.teal_banner_stroke))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            let kem = if state.security.vault_kem.is_empty() {
                "ML-KEM-1024 + X25519"
            } else {
                &state.security.vault_kem
            };
            let aead = if state.security.vault_aead.is_empty() {
                "XChaCha20-Poly1305"
            } else {
                &state.security.vault_aead
            };
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("{} Post-Quantum Vault Active", icons::SHIELD))
                        .size(crate::theme::FONT_ROW_TITLE)
                        .strong()
                        .color(palette.accent_teal),
                );
                let vault_info_w = (ui.available_width() - 96.0).max(80.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(vault_info_w, 18.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.set_max_width(vault_info_w);
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!(
                                    "• {} • {} • Zero plaintext rclone.conf on disk",
                                    kem, aead
                                ))
                                .size(crate::theme::FONT_ROW_META)
                                .color(palette.text_muted),
                            )
                            .truncate(),
                        );
                    },
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(Btn::ghost("Details").small()).clicked() {
                        dialogs.show_security_info = true;
                    }
                });
            });
        });

    ui.add_space(8.0);

    egui::ScrollArea::vertical()
        .id_salt("remotes_main_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let avail_w = ui.available_width().max(260.0);
            let gap = 8.0_f32;
            let cols = if avail_w >= 760.0 { 2usize } else { 1usize };
            let card_w = ((avail_w - gap * (cols.saturating_sub(1) as f32)) / cols as f32)
                .max(220.0);

            ui.label(
                RichText::new(format!("CONFIGURED REMOTES ({})", remotes_snap.len()))
                    .size(crate::theme::FONT_SECTION)
                    .strong()
                    .color(palette.text_muted),
            );
            ui.add_space(4.0);

            for chunk in remotes_snap.chunks(cols) {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for remote in chunk {
                        let missing_crypt_base = if remote.is_crypt && !remote.target_remote.is_empty() {
                            let base = remote
                                .target_remote
                                .split(':')
                                .next()
                                .unwrap_or("")
                                .trim();
                            if !base.is_empty() && !known_names.contains(base) {
                                Some(base.to_string())
                            } else {
                                None
                            }
                        } else {
                            None
                        };

                        ui.allocate_ui_with_layout(
                            Vec2::new(card_w, 0.0),
                            Layout::top_down(Align::Min),
                            |ui| {
                                egui::Frame::new()
                                    .fill(palette.bg_card)
                                    .stroke(Stroke::new(1.0_f32, palette.border_subtle))
                                    .corner_radius(CornerRadius::same(10))
                                    .inner_margin(10.0)
                                    .show(ui, |ui| {
                                        let inner_w = (card_w - 22.0).max(160.0);
                                        ui.set_width(inner_w);

                                        // Header row inside card: Icon + Left-aligned Name + Type Pill + right Browse btn
                                        ui.horizontal(|ui| {
                                            let icon = icons::icon_for_remote(remote);
                                            ui.label(RichText::new(icon).size(16.0));
                                            let pill_text = if remote.is_default_local {
                                                "LOCAL".to_string()
                                            } else {
                                                remote.r#type.to_uppercase()
                                            };
                                            let open_reserve = 68.0;
                                            let pill_reserve = (pill_text.len() as f32 * 7.0 + 20.0).min(84.0);
                                            let left_budget = (inner_w - open_reserve).max(90.0);
                                            ui.allocate_ui_with_layout(
                                                Vec2::new(left_budget, 20.0),
                                                Layout::left_to_right(Align::Center),
                                                |ui| {
                                                    ui.set_max_width(left_budget);
                                                    let name_max = (left_budget - pill_reserve).max(50.0);
                                                    ui.scope(|ui| {
                                                        ui.set_max_width(name_max);
                                                        ui.add(
                                                            egui::Label::new(
                                                                RichText::new(&remote.name)
                                                                    .size(crate::theme::FONT_ROW_TITLE)
                                                                    .strong(),
                                                            )
                                                            .truncate(),
                                                        );
                                                    });
                                                    egui::Frame::new()
                                                        .fill(palette.bg_surface_alt)
                                                        .corner_radius(CornerRadius::same(4))
                                                        .inner_margin(egui::Margin::symmetric(5, 1))
                                                        .show(ui, |ui| {
                                                            ui.label(
                                                                RichText::new(&pill_text)
                                                                    .size(crate::theme::FONT_BADGE)
                                                                    .strong()
                                                                    .color(if remote.is_crypt {
                                                                        palette.accent_teal
                                                                    } else {
                                                                        palette.accent_primary
                                                                    }),
                                                            );
                                                        });
                                                },
                                            );
                                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                if ui
                                                    .add(egui::Button::new(
                                                        RichText::new("Browse")
                                                            .color(Color32::WHITE)
                                                            .size(crate::theme::FONT_SMALL)
                                                            .strong(),
                                                    )
                                                    .fill(palette.accent_primary_btn))
                                                    .clicked()
                                                {
                                                    state.open_remote(&remote.name, "");
                                                }
                                            });
                                        });

                                        // Left-aligned single-line truncated endpoint / target line
                                        let subtitle = if remote.is_crypt {
                                            format!("Encrypts {}", remote.target_remote)
                                        } else if !remote.endpoint.is_empty() {
                                            remote.endpoint.clone()
                                        } else if !remote.target_remote.is_empty() {
                                            remote.target_remote.clone()
                                        } else {
                                            "Configured in PQ vault".to_string()
                                        };
                                        ui.allocate_ui_with_layout(
                                            Vec2::new(inner_w, 16.0),
                                            Layout::left_to_right(Align::Center),
                                            |ui| {
                                                ui.set_max_width(inner_w);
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

                                        if let Some(missing_base) = &missing_crypt_base {
                                            ui.add_space(4.0);
                                            egui::Frame::new()
                                                .fill(palette.danger_banner_bg)
                                                .stroke(Stroke::new(1.0_f32, palette.danger_banner_stroke))
                                                .corner_radius(CornerRadius::same(6))
                                                .inner_margin(6.0)
                                                .show(ui, |ui| {
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "{} Missing base remote \"{}\" referenced by {}",
                                                            icons::WARNING,
                                                            missing_base, remote.target_remote
                                                        ))
                                                        .size(crate::theme::FONT_SMALL)
                                                        .color(palette.accent_danger),
                                                    );
                                                });
                                        }

                                        ui.add_space(6.0);
                                        ui.separator();
                                        ui.horizontal(|ui| {
                                            if ui.small_button("Test").clicked() {
                                                state.test_remote(&remote.name);
                                            }
                                            if !remote.is_default_local && ui.small_button("Edit").clicked() {
                                                dialogs.open_edit_remote(&remote.name, &remote.r#type, state);
                                            }
                                            if !remote.is_crypt && ui.small_button("Encrypt").clicked() {
                                                dialogs.open_crypt_wizard(state);
                                                dialogs.crypt_base_remote = remote.name.clone();
                                            }
                                            if remote.has_custom_endpoint {
                                                ui.label(
                                                    RichText::new("• Custom Endpoint")
                                                        .size(crate::theme::FONT_BADGE)
                                                        .color(palette.accent_amber),
                                                );
                                            }
                                            if !remote.is_default_local {
                                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                    if ui
                                                        .small_button(
                                                            RichText::new("Remove").color(palette.accent_danger),
                                                        )
                                                        .clicked()
                                                    {
                                                        dialogs.delete_remote_target = Some(remote.name.clone());
                                                    }
                                                });
                                            }
                                        });
                                    });
                            },
                        );
                    }
                });
                ui.add_space(6.0);
            }

            ui.add_space(10.0);
            ui.label(
                RichText::new("QUICK CONNECT PROVIDER")
                    .size(crate::theme::FONT_SECTION)
                    .strong()
                    .color(palette.text_muted),
            );
            ui.add_space(4.0);

            struct QuickProviderCard<'a> {
                icon: &'a str,
                title: &'a str,
                subtitle: &'a str,
                action: QuickAction<'a>,
            }
            enum QuickAction<'a> {
                Add(&'a str, &'a str),
                Crypt,
                ImportConf,
            }

            let providers = [
                QuickProviderCard {
                    icon: icons::BUCKET,
                    title: "S3 / R2 / MinIO",
                    subtitle: "Compatible object buckets",
                    action: QuickAction::Add("s3", "Other"),
                },
                QuickProviderCard {
                    icon: icons::GLOBE,
                    title: "WebDAV / Nextcloud",
                    subtitle: "HTTPS self-hosted share",
                    action: QuickAction::Add("webdav", "other"),
                },
                QuickProviderCard {
                    icon: icons::DRIVE,
                    title: "Google Drive",
                    subtitle: "OAuth2 cloud drive",
                    action: QuickAction::Add("drive", ""),
                },
                QuickProviderCard {
                    icon: icons::KEY,
                    title: "SFTP / SSH",
                    subtitle: "Host, port & keypair",
                    action: QuickAction::Add("sftp", ""),
                },
                QuickProviderCard {
                    icon: icons::ONEDRIVE,
                    title: "OneDrive",
                    subtitle: "Personal or SharePoint",
                    action: QuickAction::Add("onedrive", ""),
                },
                QuickProviderCard {
                    icon: icons::DROPBOX,
                    title: "Dropbox",
                    subtitle: "OAuth2 sync folders",
                    action: QuickAction::Add("dropbox", ""),
                },
                QuickProviderCard {
                    icon: icons::LOCK,
                    title: "Crypt Wrapper",
                    subtitle: "Encrypt names & files",
                    action: QuickAction::Crypt,
                },
                QuickProviderCard {
                    icon: icons::IMPORT,
                    title: "Import rclone.conf",
                    subtitle: "Migrate existing sections",
                    action: QuickAction::ImportConf,
                },
            ];

            let q_cols = if avail_w >= 860.0 {
                4usize
            } else if avail_w >= 540.0 {
                2usize
            } else {
                1usize
            };
            let q_card_w = ((avail_w - gap * (q_cols.saturating_sub(1) as f32)) / q_cols as f32)
                .max(170.0);

            for q_chunk in providers.chunks(q_cols) {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for item in q_chunk {
                        let (clicked, _) = ui
                            .allocate_ui_with_layout(
                                Vec2::new(q_card_w, 54.0),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    let frame_resp = egui::Frame::new()
                                        .fill(palette.bg_surface)
                                        .stroke(Stroke::new(1.0_f32, palette.border_subtle))
                                        .corner_radius(CornerRadius::same(8))
                                        .inner_margin(egui::Margin::symmetric(10, 8))
                                        .show(ui, |ui| {
                                            ui.set_width((q_card_w - 22.0).max(120.0));
                                            ui.horizontal(|ui| {
                                                ui.label(RichText::new(item.icon).size(16.0));
                                                ui.vertical(|ui| {
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(item.title)
                                                                .size(crate::theme::FONT_ROW_TITLE - 0.5)
                                                                .strong(),
                                                        )
                                                        .truncate(),
                                                    );
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(item.subtitle)
                                                                .size(crate::theme::FONT_ROW_META)
                                                                .color(palette.text_muted),
                                                        )
                                                        .truncate(),
                                                    );
                                                });
                                            });
                                        })
                                        .response
                                        .interact(egui::Sense::click());
                                    frame_resp.clicked()
                                },
                            )
                            .inner
                            .then_some((true, ()))
                            .unwrap_or((false, ()));
                        if clicked {
                            match item.action {
                                QuickAction::Add(btype, prov) => {
                                    dialogs.open_add_remote_with(btype, prov, state);
                                }
                                QuickAction::Crypt => dialogs.open_crypt_wizard(state),
                                QuickAction::ImportConf => {
                                    dialogs.import_merge = true;
                                    dialogs.show_import_conf = true;
                                }
                            }
                        }
                    }
                });
                ui.add_space(6.0);
            }
        });

    // Modals
    render_add_edit_remote_modal(ctx, state, dialogs);
    render_crypt_wizard_modal(ctx, state, dialogs);
    render_import_conf_modal(ctx, state, dialogs);
    render_pq_vault_modal(ctx, state, dialogs);
    render_security_info_modal(ctx, state, dialogs);

    if let Some(target) = dialogs.delete_remote_target.clone() {
        let mut open = true;
        egui::Window::new(format!("Delete remote \"{}\"?", target))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label("This removes the remote from your Post-Quantum encrypted vault (files on the remote server are not deleted).");
                ui.add_space(8.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .button(RichText::new("Delete").color(ThemePalette::of(ui).accent_danger).strong())
                        .clicked()
                    {
                        dialogs.delete_remote_target = None;
                        state.delete_remote(&target);
                    }
                    if ui.button("Cancel").clicked() {
                        dialogs.delete_remote_target = None;
                    }
                });
            });
        if !open {
            dialogs.delete_remote_target = None;
        }
    }
}

fn render_add_edit_remote_modal(
    ctx: &egui::Context,
    state: &mut DesktopAppState,
    dialogs: &mut RemotesDialogState,
) {
    if !dialogs.show_add_edit {
        return;
    }
    let is_edit = dialogs.editing_name.is_some();
    let title = if is_edit {
        format!("Edit Remote: {}", dialogs.form_name)
    } else {
        "Add Remote".to_string()
    };
    let mut open = true;
    let mut save_clicked = false;
    let mut validate_clicked = false;

    let templates = state.templates.clone();
    let schema = state.active_schema.clone();
    let validation = state.active_validation.clone();

    egui::Window::new(title)
        .collapsible(false)
        .resizable(true)
        .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
        .default_size(Vec2::new(560.0, 560.0))
        .open(&mut open)
        .show(ctx, |ui| {
            egui::ScrollArea::vertical().max_height(480.0).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Remote Name:");
                    ui.add_enabled(
                        !is_edit,
                        egui::TextEdit::singleline(&mut dialogs.form_name)
                            .hint_text("e.g. minio-lab, gdrive"),
                    );
                });

                ui.horizontal(|ui| {
                    ui.label("Backend Type:");
                    let prev_type = dialogs.form_type.clone();
                    egui::ComboBox::from_id_salt("add_remote_type")
                        .selected_text(&dialogs.form_type)
                        .width(240.0)
                        .show_ui(ui, |ui| {
                            for tpl in &templates {
                                ui.selectable_value(
                                    &mut dialogs.form_type,
                                    tpl.r#type.clone(),
                                    format!("{} ({}) — {}", tpl.display_name, tpl.r#type, tpl.category),
                                );
                            }
                        });
                    if dialogs.form_type != prev_type {
                        dialogs.form_provider.clear();
                        dialogs.form_params.clear();
                        state.active_validation = None;
                        state.load_backend_schema(&dialogs.form_type, "");
                    }
                });

                // OAuth2 button if supported by selected backend
                if templates
                    .iter()
                    .any(|t| t.r#type == dialogs.form_type && t.supports_oauth)
                {
                    if ui
                        .add(Btn::tonal("Sign in with OAuth2 (browser)").icon(icons::GLOBE))
                        .clicked()
                    {
                        let (auth_ep, scope) = match dialogs.form_type.as_str() {
                            "drive" => (
                                "https://accounts.google.com/o/oauth2/v2/auth",
                                "https://www.googleapis.com/auth/drive",
                            ),
                            "onedrive" => (
                                "https://login.microsoftonline.com/common/oauth2/v2.0/authorize",
                                "Files.ReadWrite.All offline_access",
                            ),
                            "dropbox" => ("https://www.dropbox.com/oauth2/authorize", ""),
                            _ => ("", ""),
                        };
                        let client_id = dialogs
                            .form_params
                            .get("client_id")
                            .cloned()
                            .unwrap_or_default();
                        if !auth_ep.is_empty() && !client_id.is_empty() {
                            state.start_oauth_flow(
                                dialogs.form_type.clone(),
                                auth_ep.to_string(),
                                client_id,
                                scope.to_string(),
                                BTreeMap::new(),
                            );
                        } else {
                            state.status_message = Some(
                                "Enter your OAuth client_id below first, or paste an rclone token JSON."
                                    .to_string(),
                            );
                        }
                    }
                }

                ui.separator();

                // Live provider-aware fs.Registry options
                if let Some(sc) = &schema {
                    if !sc.description.is_empty() {
                        ui.label(RichText::new(&sc.description).small().color(ThemePalette::of(ui).text_muted));
                    }

                    // Provider selector when backend has provider_key (e.g., s3 `provider` or webdav `vendor`)
                    if !sc.provider_key.is_empty() {
                        if let Some(prov_opt) = sc
                            .all_options()
                            .into_iter()
                            .find(|o| o.name == sc.provider_key)
                        {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(format!("{}:", prov_opt.name)).strong());
                                let prev = dialogs.form_provider.clone();
                                egui::ComboBox::from_id_salt("remote_provider_combo")
                                    .selected_text(if dialogs.form_provider.is_empty() {
                                        "Select provider…"
                                    } else {
                                        &dialogs.form_provider
                                    })
                                    .width(240.0)
                                    .show_ui(ui, |ui| {
                                        for ex in &prov_opt.examples {
                                            ui.selectable_value(
                                                &mut dialogs.form_provider,
                                                ex.value.clone(),
                                                if ex.help.is_empty() {
                                                    ex.value.clone()
                                                } else {
                                                    format!("{} — {}", ex.value, ex.help)
                                                },
                                            );
                                        }
                                    });
                                if dialogs.form_provider != prev {
                                    dialogs
                                        .form_params
                                        .insert(sc.provider_key.clone(), dialogs.form_provider.clone());
                                    state.load_backend_schema(&dialogs.form_type, &dialogs.form_provider);
                                }
                            });
                        }
                    }

                    ui.add_space(4.0);
                    ui.label(RichText::new("Configuration Options").strong());
                    for opt in &sc.basic_options {
                        if opt.name == sc.provider_key {
                            continue;
                        }
                        render_schema_option_field(ui, opt, &mut dialogs.form_params, validation.as_ref());
                    }

                    if !sc.advanced_options.is_empty() {
                        ui.add_space(6.0);
                        ui.checkbox(
                            &mut dialogs.show_advanced_options,
                            format!("Show Advanced Options ({})", sc.advanced_options.len()),
                        );
                        if dialogs.show_advanced_options {
                            for opt in &sc.advanced_options {
                                render_schema_option_field(
                                    ui,
                                    opt,
                                    &mut dialogs.form_params,
                                    validation.as_ref(),
                                );
                            }
                        }
                    }
                } else {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(RichText::new("Loading live rclone options…").small().color(ThemePalette::of(ui).text_muted));
                    });
                }

                // Live validation feedback
                if let Some(val) = &validation {
                    ui.add_space(6.0);
                    if val.valid {
                        ui.label(RichText::new(format!("{} Configuration validated against rclone schema", icons::SUCCESS)).small().color(ThemePalette::of(ui).accent_teal));
                    } else {
                        for (k, err) in &val.field_errors {
                            ui.label(
                                RichText::new(format!("{} {}: {}", icons::ERROR, k, err))
                                    .small()
                                    .color(ThemePalette::of(ui).accent_danger),
                            );
                        }
                    }
                    for w in &val.warnings {
                        ui.label(RichText::new(format!("{} {}", icons::WARNING, w)).small().color(ThemePalette::of(ui).accent_amber));
                    }
                }
            });

            ui.separator();
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled(
                        !dialogs.form_name.trim().is_empty(),
                        Btn::primary("Save remote"),
                    )
                    .clicked()
                {
                    save_clicked = true;
                }
                if ui.button("Validate").clicked() {
                    validate_clicked = true;
                }
                if ui.button("Cancel").clicked() {
                    dialogs.show_add_edit = false;
                }
            });
        });

    if !open {
        dialogs.show_add_edit = false;
    }
    if validate_clicked {
        let non_empty: BTreeMap<String, String> = dialogs
            .form_params
            .iter()
            .filter(|(_, v)| !v.trim().is_empty())
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        state.validate_remote_live(&dialogs.form_type, non_empty);
    }
    if save_clicked {
        let non_empty: BTreeMap<String, String> = dialogs
            .form_params
            .iter()
            .filter(|(_, v)| !v.trim().is_empty())
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let obscure_keys: Vec<String> = schema
            .as_ref()
            .map(|sc| {
                sc.all_options()
                    .into_iter()
                    .filter(|o| o.is_password)
                    .map(|o| o.name.clone())
                    .collect()
            })
            .unwrap_or_default();
        state.save_remote(&dialogs.form_name, &dialogs.form_type, non_empty, obscure_keys);
        dialogs.show_add_edit = false;
    }
}

fn render_schema_option_field(
    ui: &mut egui::Ui,
    opt: &crate::models::BackendOptionSpec,
    params: &mut BTreeMap<String, String>,
    validation: Option<&crate::models::ValidationResult>,
) {
    let val = params.entry(opt.name.clone()).or_default();
    ui.horizontal(|ui| {
        let req = if opt.required { " *" } else { "" };
        ui.label(RichText::new(format!("{}{}", opt.name, req)).small().strong());
        if opt.r#type == "bool" {
            let mut b = val == "true" || (val.is_empty() && opt.default == "true");
            if ui.checkbox(&mut b, "").changed() {
                *val = b.to_string();
            }
        } else if !opt.examples.is_empty() && opt.exclusive {
            egui::ComboBox::from_id_salt(format!("opt_combo_{}", opt.name))
                .selected_text(if val.is_empty() {
                    if opt.default.is_empty() {
                        "(default)"
                    } else {
                        &opt.default
                    }
                } else {
                    val.as_str()
                })
                .width(240.0)
                .show_ui(ui, |ui| {
                    for ex in &opt.examples {
                        ui.selectable_value(val, ex.value.clone(), &ex.value);
                    }
                });
        } else {
            let mut te = egui::TextEdit::singleline(val)
                .desired_width(240.0)
                .hint_text(if !opt.default.is_empty() {
                    format!("default: {}", opt.default)
                } else {
                    opt.r#type.clone()
                });
            if opt.is_password || opt.sensitive {
                te = te.password(true);
            }
            ui.add(te);
            if !opt.examples.is_empty() {
                ui.menu_button("Presets", |ui| {
                    for ex in &opt.examples {
                        if ui.button(&ex.value).clicked() {
                            *val = ex.value.clone();
                            ui.close_menu();
                        }
                    }
                });
            }
        }
    });
    if let Some(err) = validation.and_then(|v| v.field_errors.get(&opt.name)) {
        ui.label(RichText::new(err).small().color(ThemePalette::of(ui).accent_danger));
    } else if !opt.help.is_empty() {
        let first_line = opt.help.lines().next().unwrap_or("");
        ui.label(RichText::new(first_line).small().color(ThemePalette::of(ui).text_muted));
    }
}

fn render_crypt_wizard_modal(
    ctx: &egui::Context,
    state: &mut DesktopAppState,
    dialogs: &mut RemotesDialogState,
) {
    if !dialogs.show_crypt_wizard {
        return;
    }
    let mut open = true;
    let mut create_clicked = false;
    let base_remotes: Vec<String> = state
        .remotes
        .iter()
        .filter(|r| !r.is_crypt)
        .map(|r| r.name.clone())
        .collect();

    egui::Window::new("Guided Crypt Remote Setup (XSalsa20-Poly1305)")
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
        .fixed_size(Vec2::new(500.0, 0.0))
        .open(&mut open)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label("Crypt Remote Name:");
                ui.text_edit_singleline(&mut dialogs.crypt_name);
            });
            ui.horizontal(|ui| {
                ui.label("Wrap Base Remote:");
                egui::ComboBox::from_id_salt("crypt_base_combo")
                    .selected_text(&dialogs.crypt_base_remote)
                    .show_ui(ui, |ui| {
                        for r in &base_remotes {
                            ui.selectable_value(&mut dialogs.crypt_base_remote, r.clone(), r);
                        }
                    });
            });
            ui.horizontal(|ui| {
                ui.label("Encrypted Subfolder:");
                ui.add(
                    egui::TextEdit::singleline(&mut dialogs.crypt_subpath)
                        .hint_text("e.g. rclone/vault"),
                );
            });

            ui.separator();
            ui.horizontal(|ui| {
                ui.label("Password:");
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut dialogs.crypt_password)
                            .password(true)
                            .desired_width(220.0),
                    )
                    .changed()
                {
                    state.estimate_password_entropy(&dialogs.crypt_password);
                }
                if ui.button("Gen 256-bit").clicked() {
                    state.generate_crypt_secret(256, false);
                }
                if ui.button("Gen 512-bit").clicked() {
                    state.generate_crypt_secret(512, false);
                }
            });

            if let Some(est) = &state.last_entropy {
                let color = if est.pq_bits >= 128.0 {
                    ThemePalette::of(ui).accent_teal
                } else if est.pq_bits >= 64.0 {
                    ThemePalette::of(ui).accent_amber
                } else {
                    ThemePalette::of(ui).accent_danger
                };
                ui.label(
                    RichText::new(format!(
                        "Entropy: {:.0} classical bits • {:.0} PQ Grover-resistant bits",
                        est.classical_bits, est.pq_bits
                    ))
                    .small()
                    .color(color),
                );
            }

            ui.horizontal(|ui| {
                ui.label("Optional Salt:");
                ui.add(
                    egui::TextEdit::singleline(&mut dialogs.crypt_salt)
                        .password(true)
                        .desired_width(220.0),
                );
                if ui.button("Gen Salt").clicked() {
                    state.generate_crypt_secret(256, true);
                }
            });

            ui.horizontal(|ui| {
                ui.label("Filename encryption:");
                egui::ComboBox::from_id_salt("crypt_fn_enc")
                    .selected_text(&dialogs.crypt_fn_enc)
                    .show_ui(ui, |ui| {
                        for mode in ["standard", "obfuscate", "off"] {
                            ui.selectable_value(&mut dialogs.crypt_fn_enc, mode.to_string(), mode);
                        }
                    });
            });
            ui.checkbox(&mut dialogs.crypt_dir_enc, "Encrypt directory names");

            ui.add_space(8.0);
            ui.separator();
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let valid = !dialogs.crypt_name.trim().is_empty()
                    && !dialogs.crypt_base_remote.trim().is_empty()
                    && !dialogs.crypt_password.is_empty();
                if ui
                    .add_enabled(
                        valid,
                        egui::Button::new(
                            RichText::new("Create Crypt Remote")
                                .color(Color32::WHITE)
                                .strong(),
                        )
                        .fill(Color32::from_rgb(13, 148, 136)),
                    )
                    .clicked()
                {
                    create_clicked = true;
                }
                if ui.button("Cancel").clicked() {
                    dialogs.show_crypt_wizard = false;
                }
            });
        });

    if !open {
        dialogs.show_crypt_wizard = false;
    }
    if create_clicked {
        let sub = dialogs.crypt_subpath.trim().trim_matches('/');
        let target = if sub.is_empty() {
            format!("{}:", dialogs.crypt_base_remote.trim())
        } else {
            format!("{}:{}", dialogs.crypt_base_remote.trim(), sub)
        };
        state.setup_crypt(CryptSetupRequest {
            name: dialogs.crypt_name.trim().to_string(),
            target_remote: target,
            password: dialogs.crypt_password.clone(),
            salt: dialogs.crypt_salt.clone(),
            filename_encryption: dialogs.crypt_fn_enc.clone(),
            directory_name_encryption: dialogs.crypt_dir_enc,
            filename_encoding: String::new(),
        });
        dialogs.show_crypt_wizard = false;
    }
}

fn render_import_conf_modal(
    ctx: &egui::Context,
    state: &mut DesktopAppState,
    dialogs: &mut RemotesDialogState,
) {
    if !dialogs.show_import_conf {
        return;
    }
    let mut open = true;
    let mut do_import = false;

    egui::Window::new("Import rclone.conf into PQ Vault")
        .collapsible(false)
        .resizable(true)
        .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
        .default_size(Vec2::new(540.0, 440.0))
        .open(&mut open)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui.add(Btn::tonal("Load rclone.conf file…").icon(icons::FOLDER_OPEN)).clicked() {
                    if let Some(path) = rfd::FileDialog::new().pick_file() {
                        if let Ok(text) = std::fs::read_to_string(&path) {
                            dialogs.import_conf_text = text;
                        }
                    }
                }
                ui.checkbox(&mut dialogs.import_merge, "Merge with existing remotes");
            });

            egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut dialogs.import_conf_text)
                        .font(egui::TextStyle::Monospace)
                        .hint_text("Paste rclone.conf contents here…")
                        .desired_width(f32::INFINITY)
                        .desired_rows(10),
                );
            });

            let sections = preview_rclone_conf(&dialogs.import_conf_text);
            if !sections.is_empty() {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!("Detected {} remote section(s):", sections.len()))
                        .small()
                        .color(ThemePalette::of(ui).accent_teal),
                );
                for sec in sections.iter().take(6) {
                    ui.label(
                        RichText::new(format!("• [{}] ({}) {}", sec.name, sec.r#type, sec.endpoint))
                            .small()
                            .color(ThemePalette::of(ui).text_muted),
                    );
                }
            }

            ui.separator();
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled(
                        !dialogs.import_conf_text.trim().is_empty(),
                        egui::Button::new(RichText::new("Import").color(ThemePalette::of(ui).accent_primary).strong()),
                    )
                    .clicked()
                {
                    do_import = true;
                }
                if ui.button("Cancel").clicked() {
                    dialogs.show_import_conf = false;
                }
            });
        });

    if !open {
        dialogs.show_import_conf = false;
    }
    if do_import {
        let text = dialogs.import_conf_text.clone();
        let merge = dialogs.import_merge;
        dialogs.import_conf_text.clear();
        dialogs.show_import_conf = false;
        state.import_rclone_conf(text, merge);
    }
}

fn render_pq_vault_modal(
    ctx: &egui::Context,
    state: &mut DesktopAppState,
    dialogs: &mut RemotesDialogState,
) {
    if !dialogs.show_pq_vault {
        return;
    }
    let mut open = true;
    egui::Window::new("Portable Post-Quantum Backup (.pqrclone)")
        .collapsible(false)
        .resizable(true)
        .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
        .default_size(Vec2::new(500.0, 380.0))
        .open(&mut open)
        .show(ctx, |ui| {
            ui.label(
                RichText::new("Protected with Argon2id + XChaCha20-Poly1305. Compatible with mobile-rclone Android backups.")
                    .small()
                    .color(ThemePalette::of(ui).text_muted),
            );
            ui.horizontal(|ui| {
                ui.label("Passphrase:");
                ui.add(
                    egui::TextEdit::singleline(&mut dialogs.pq_passphrase)
                        .password(true)
                        .desired_width(260.0),
                );
                if ui
                    .add_enabled(
                        !dialogs.pq_passphrase.is_empty(),
                        egui::Button::new("Export Backup"),
                    )
                    .clicked()
                {
                    state.export_pq_vault(dialogs.pq_passphrase.clone());
                    dialogs.show_pq_vault = false;
                }
            });

            ui.separator();
            ui.label(RichText::new("Or Restore from .pqrclone Backup:").strong());
            ui.horizontal(|ui| {
                if ui.add(Btn::tonal("Open .pqrclone file…").icon(icons::FOLDER_OPEN)).clicked() {
                    if let Some(path) = rfd::FileDialog::new().pick_file() {
                        if let Ok(text) = std::fs::read_to_string(&path) {
                            dialogs.pq_import_b64 = text.trim().to_string();
                        }
                    }
                }
                ui.checkbox(&mut dialogs.pq_merge, "Merge");
            });
            ui.add(
                egui::TextEdit::multiline(&mut dialogs.pq_import_b64)
                    .font(egui::TextStyle::Monospace)
                    .hint_text("Paste base64 .pqrclone vault payload…")
                    .desired_width(f32::INFINITY)
                    .desired_rows(5),
            );

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled(
                        !dialogs.pq_passphrase.is_empty() && !dialogs.pq_import_b64.trim().is_empty(),
                        egui::Button::new(
                            RichText::new("Decrypt & Import")
                                .color(ThemePalette::of(ui).accent_teal)
                                .strong(),
                        ),
                    )
                    .clicked()
                {
                    state.import_pq_vault(
                        dialogs.pq_passphrase.clone(),
                        dialogs.pq_import_b64.trim().to_string(),
                        dialogs.pq_merge,
                    );
                    dialogs.show_pq_vault = false;
                }
                if ui.button("Close").clicked() {
                    dialogs.show_pq_vault = false;
                }
            });
        });
    if !open {
        dialogs.show_pq_vault = false;
    }
}

fn render_security_info_modal(
    ctx: &egui::Context,
    state: &DesktopAppState,
    dialogs: &mut RemotesDialogState,
) {
    if !dialogs.show_security_info {
        return;
    }
    let mut open = true;
    egui::Window::new("Post-Quantum Security Architecture")
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
        .fixed_size(Vec2::new(450.0, 0.0))
        .open(&mut open)
        .show(ctx, |ui| {
            let s = &state.security;
            egui::Grid::new("sec_info_grid")
                .num_columns(2)
                .spacing([12.0, 6.0])
                .show(ui, |ui| {
                    ui.label(RichText::new("Vault KEM:").strong());
                    ui.label(&s.vault_kem);
                    ui.end_row();
                    ui.label(RichText::new("Vault AEAD:").strong());
                    ui.label(&s.vault_aead);
                    ui.end_row();
                    ui.label(RichText::new("Backup KDF:").strong());
                    ui.label(&s.export_kdf);
                    ui.end_row();
                    ui.label(RichText::new("Transport TLS:").strong());
                    ui.label(&s.transport_tls);
                    ui.end_row();
                    ui.label(RichText::new("Remote Crypt:").strong());
                    ui.label(&s.remote_crypt_cipher);
                    ui.end_row();
                    ui.label(RichText::new("Plaintext on disk:").strong());
                    ui.label(if s.plaintext_on_disk { "YES" } else { "NO (Zero plaintext)" });
                    ui.end_row();
                });
            ui.add_space(8.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Close").clicked() {
                    dialogs.show_security_info = false;
                }
            });
        });
    if !open {
        dialogs.show_security_info = false;
    }
}
