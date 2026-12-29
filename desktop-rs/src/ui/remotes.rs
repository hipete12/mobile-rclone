use crate::helpers::preview_rclone_conf;
use crate::models::{
    BackendOptionExample, BackendOptionSpec, BackendSchema, CryptSetupRequest, RemoteInfo,
    ValidationResult,
};
use crate::state::DesktopAppState;
use crate::theme::{
    medium, regular, semibold, ThemePalette, CONTROL_H, CONTROL_H_SM, FONT_BADGE, FONT_ICON_ROW,
    FONT_ROW_META, FONT_ROW_TITLE, FONT_SMALL, GUTTER, RADIUS_CARD, RADIUS_CONTROL, SPACE_LG,
    SPACE_MD, SPACE_SM, SPACE_XL, SPACE_XS,
};
use crate::ui::icons;
use crate::ui::widgets::{
    badge, banner, card, card_grid, dialog, dialog_with, divider, elided_galley, elided_label,
    field, gutter, help_text, note, page_header, paint_icon, paint_text, section_title,
    segmented_fill, select, select_field, split_row, switch_row, text_field,
    two_line_label, Btn, BtnKind, MenuItem, TextInput, Tone,
};
use egui::{
    pos2, vec2, Align, FontId, Layout, Response, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2,
    WidgetInfo, WidgetType,
};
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
    /// The backup dialog shows "Restore" instead of "Create".
    pub pq_restore: bool,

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

// ---------------------------------------------------------------------------------------------
// Wording
// ---------------------------------------------------------------------------------------------

/// What people call a backend type.
fn type_name(kind: &str) -> &str {
    match kind {
        "s3" => "S3-compatible",
        "webdav" => "WebDAV",
        "sftp" => "SFTP",
        "ftp" => "FTP",
        "smb" => "SMB network share",
        "http" => "HTTP",
        "drive" => "Google Drive",
        "onedrive" => "OneDrive",
        "dropbox" => "Dropbox",
        "b2" => "Backblaze B2",
        "crypt" => "Encrypted",
        "alias" => "Alias",
        "local" => "Local folder",
        "memory" => "In-memory",
        "" => "Unknown type",
        other => other,
    }
}

fn type_icon(remote: &RemoteInfo) -> &'static str {
    if remote.is_default_local || remote.is_crypt {
        return icons::icon_for_remote(remote);
    }
    match remote.r#type.as_str() {
        "s3" | "b2" => icons::BUCKET,
        "webdav" | "http" | "ftp" => icons::GLOBE,
        "sftp" => icons::KEY,
        "drive" => icons::DRIVE,
        "onedrive" => icons::ONEDRIVE,
        "dropbox" => icons::DROPBOX,
        "alias" | "local" => icons::FOLDER,
        _ => icons::CLOUD,
    }
}

/// Readable label for a raw rclone option key: `access_key_id` becomes "Access key ID".
fn option_label(key: &str) -> String {
    match key {
        "pass" => return "Password".into(),
        "user" => return "Username".into(),
        "url" => return "Address (URL)".into(),
        "env_auth" => return "Use credentials from the environment".into(),
        "acl" => return "Access control (ACL)".into(),
        "key_file" => return "Private key file".into(),
        "key_pem" => return "Private key (PEM)".into(),
        "key_file_pass" => return "Private key passphrase".into(),
        "service_account_file" => return "Service account file".into(),
        _ => {}
    }
    let words: Vec<&str> = key
        .split('_')
        .filter(|w| !w.is_empty())
        .map(|word| match word {
            "id" => "ID",
            "ids" => "IDs",
            "url" => "URL",
            "acl" => "ACL",
            "api" => "API",
            "arn" => "ARN",
            "aws" => "AWS",
            "sts" => "STS",
            "sse" => "SSE",
            "kms" => "KMS",
            "md5" => "MD5",
            "sha1" => "SHA-1",
            "http" => "HTTP",
            "http2" => "HTTP/2",
            "tls" => "TLS",
            "ssh" => "SSH",
            "sftp" => "SFTP",
            "ip" => "IP",
            "cpu" => "CPU",
            "v2" => "V2",
            "v4" => "V4",
            "oauth" => "OAuth",
            "mtime" => "modification time",
            "dir" => "folder",
            "auth" => "authentication",
            "config" => "configuration",
            other => other,
        })
        .collect();
    let text = words.join(" ");
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => text,
    }
}

/// "Object Storage" becomes "Object storage"; words with inner capitals stay.
fn sentence_case(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at_word_start = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let plain_word = at_word_start && chars.peek().is_some_and(|n| n.is_lowercase());
        if plain_word {
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
        at_word_start = c == ' ' || c == '-';
    }
    out
}

/// Placeholder for an empty option: its default, or how a value looks when that isn't obvious.
fn option_hint(opt: &BackendOptionSpec) -> String {
    if !opt.default.is_empty() {
        return format!("Default: {}", opt.default);
    }
    match opt.r#type.as_str() {
        "string" | "" => String::new(),
        "int" | "int64" | "uint" | "uint32" => "Number".into(),
        "SizeSuffix" => "Size, for example 64M".into(),
        "Duration" => "Duration, for example 1m30s".into(),
        "CommaSepList" => "Values separated by commas".into(),
        "SpaceSepList" => "Values separated by spaces".into(),
        other => other.to_string(),
    }
}

fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or("").trim()
}

/// Value and explanation of one of rclone's suggestions, as one menu line.
fn example_label(ex: &BackendOptionExample) -> String {
    match (ex.value.as_str(), first_line(&ex.help)) {
        ("", "") => "None".into(),
        ("", help) => help.to_string(),
        (value, "") => value.to_string(),
        (value, help) if help.trim_end_matches('.') == value => value.to_string(),
        (value, help) => format!("{value}: {help}"),
    }
}

/// The base remote a crypt remote points at, when it doesn't exist.
fn missing_base(remote: &RemoteInfo, known: &HashSet<String>) -> Option<String> {
    if !remote.is_crypt {
        return None;
    }
    let base = remote.target_remote.split(':').next().unwrap_or("").trim();
    (!base.is_empty() && !known.contains(base)).then(|| base.to_string())
}

// ---------------------------------------------------------------------------------------------
// Screen
// ---------------------------------------------------------------------------------------------

/// Takes over results that arrived for the open dialogs.
fn sync_dialog_results(state: &mut DesktopAppState, dialogs: &mut RemotesDialogState) {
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
}

pub fn render_remotes_screen(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    state: &mut DesktopAppState,
    dialogs: &mut RemotesDialogState,
) {
    sync_dialog_results(state, dialogs);
    ui.spacing_mut().item_spacing.y = 0.0;

    let remotes = state.remotes.clone();
    render_header(ui, state, dialogs, &remotes);

    egui::ScrollArea::vertical()
        .id_salt("remotes_main_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            gutter(ui, |ui| {
                let details = banner(
                    ui,
                    "vault",
                    Tone::Secure,
                    icons::SHIELD,
                    "Encrypted vault is on",
                    Some("Remote settings and passwords are only stored encrypted."),
                    |ui| Btn::ghost("Details").small().show(ui).clicked(),
                );
                if details.inner {
                    dialogs.show_security_info = true;
                }

                ui.add_space(SPACE_LG);
                section_title(ui, "Your remotes", Some(remotes.len()));
                ui.add_space(SPACE_SM);
                let known: HashSet<String> = remotes.iter().map(|r| r.name.clone()).collect();
                card_grid(ui, "remotes", remotes.len(), 316.0, REMOTE_CARD_H, |ui, i| {
                    remote_card(ui, &remotes[i], &known, state, dialogs);
                });

                ui.add_space(SPACE_XL);
                section_title(ui, "Connect a service", None);
                ui.add_space(SPACE_SM);
                render_services(ui, state, dialogs);
                ui.add_space(GUTTER);
            });
        });

    render_add_edit_dialog(ctx, state, dialogs);
    render_crypt_dialog(ctx, state, dialogs);
    render_import_dialog(ctx, state, dialogs);
    render_backup_dialog(ctx, state, dialogs);
    render_security_dialog(ctx, state, dialogs);
    render_delete_dialog(ctx, state, dialogs);
}

fn render_header(
    ui: &mut Ui,
    state: &mut DesktopAppState,
    dialogs: &mut RemotesDialogState,
    remotes: &[RemoteInfo],
) {
    let crypt_count = remotes.iter().filter(|r| r.is_crypt).count();
    let subtitle = if crypt_count > 0 {
        format!("{} configured, {} encrypted", remotes.len(), crypt_count)
    } else {
        format!("{} configured", remotes.len())
    };
    let actions = [
        (icons::IMPORT, "Import", HeaderAction::Import),
        (icons::EXPORT, "Export", HeaderAction::Export),
        (icons::BACKUP, "Backup", HeaderAction::Backup),
        (icons::LOCK, "Encrypted remote", HeaderAction::Crypt),
    ];
    let wide = ui.available_width() >= 860.0;
    let mut chosen = None;
    page_header(ui, "Remotes", &subtitle, |ui| {
        if wide {
            for (icon, label, action) in actions {
                let btn = if action == HeaderAction::Crypt {
                    Btn::tonal(label)
                } else {
                    Btn::ghost(label)
                };
                if btn.icon(icon).tooltip(action.tooltip()).show(ui).clicked() {
                    chosen = Some(action);
                }
            }
        } else {
            Btn::icon_only(BtnKind::Tonal, icons::MORE, "More actions").menu(ui, |ui| {
                for (icon, label, action) in actions {
                    if MenuItem::new(icon, label).show(ui).clicked() {
                        chosen = Some(action);
                        ui.close_menu();
                    }
                }
            });
        }
        if Btn::primary("Add remote").icon(icons::ADD).show(ui).clicked() {
            chosen = Some(HeaderAction::Add);
        }
    });
    match chosen {
        Some(HeaderAction::Add) => dialogs.open_add_remote(state),
        Some(HeaderAction::Crypt) => dialogs.open_crypt_wizard(state),
        Some(HeaderAction::Import) => {
            dialogs.import_merge = true;
            dialogs.show_import_conf = true;
        }
        Some(HeaderAction::Export) => state.export_rclone_conf(),
        Some(HeaderAction::Backup) => {
            dialogs.pq_merge = true;
            dialogs.show_pq_vault = true;
        }
        None => {}
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HeaderAction {
    Add,
    Crypt,
    Import,
    Export,
    Backup,
}

impl HeaderAction {
    fn tooltip(self) -> &'static str {
        match self {
            Self::Add => "",
            Self::Crypt => "Encrypt a folder of another remote",
            Self::Import => "Import remotes from an rclone.conf file",
            Self::Export => "Show all remotes as rclone.conf text",
            Self::Backup => "Create or restore an encrypted backup of all remotes",
        }
    }
}

const REMOTE_CARD_H: f32 = 140.0;
/// Side of the soft square behind the icon of a card.
const ICON_BOX: f32 = 40.0;

/// Icon in a soft square, `side` big.
fn icon_box(ui: &mut Ui, icon: &str, side: f32, tone: Tone) {
    let p = ThemePalette::of(ui);
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
    ui.painter().rect_filled(rect, RADIUS_CONTROL, tone.fill(&p));
    let color = if tone == Tone::Neutral { p.text_primary } else { tone.color(&p) };
    paint_icon(ui, rect.center(), icon, FONT_ICON_ROW, color);
}

fn remote_card(
    ui: &mut Ui,
    remote: &RemoteInfo,
    known: &HashSet<String>,
    state: &mut DesktopAppState,
    dialogs: &mut RemotesDialogState,
) {
    let p = ThemePalette::of(ui);
    card(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let kind = if remote.is_default_local {
            "This device"
        } else {
            type_name(&remote.r#type)
        };
        let subtitle = if remote.has_custom_endpoint {
            format!("{kind}, custom endpoint")
        } else {
            kind.to_string()
        };
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), ICON_BOX),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = SPACE_MD;
                let tone = if remote.is_crypt { Tone::Secure } else { Tone::Neutral };
                icon_box(ui, type_icon(remote), ICON_BOX, tone);
                two_line_label(
                    ui,
                    &remote.name,
                    semibold(FONT_ROW_TITLE),
                    &subtitle,
                    regular(FONT_SMALL),
                );
            },
        );

        ui.add_space(10.0);
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), 18.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.set_height(18.0);
                if let Some(base) = missing_base(remote, known) {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                    paint_icon(ui, r.center(), icons::WARNING, 16.0, p.accent_danger);
                    let text = format!(
                        "Missing base remote \"{base}\", used by {}",
                        remote.target_remote
                    );
                    elided_label(ui, &text, regular(FONT_ROW_META), p.accent_danger);
                    return;
                }
                let address = if remote.is_crypt {
                    format!("Encrypts {}", remote.target_remote)
                } else if !remote.endpoint.is_empty() {
                    remote.endpoint.clone()
                } else if !remote.target_remote.is_empty() {
                    remote.target_remote.clone()
                } else {
                    "Settings are in the encrypted vault".to_string()
                };
                elided_label(ui, &address, regular(FONT_ROW_META), p.text_muted);
            },
        );

        ui.add_space(SPACE_MD);
        let (_, remove) = split_row(
            ui,
            "actions",
            CONTROL_H_SM,
            0.0,
            |ui| {
                ui.spacing_mut().item_spacing.x = SPACE_XS;
                if Btn::tonal("Browse").small().show(ui).clicked() {
                    state.open_remote(&remote.name, "");
                }
                if Btn::ghost("Test")
                    .small()
                    .tooltip("Check that this remote can be reached")
                    .show(ui)
                    .clicked()
                {
                    state.test_remote(&remote.name);
                }
                if !remote.is_default_local && Btn::ghost("Edit").small().show(ui).clicked() {
                    dialogs.open_edit_remote(&remote.name, &remote.r#type, state);
                }
                if !remote.is_crypt
                    && Btn::ghost("Encrypt")
                        .small()
                        .tooltip("Add an encrypted remote that stores its files here")
                        .show(ui)
                        .clicked()
                {
                    dialogs.open_crypt_wizard(state);
                    dialogs.crypt_base_remote = remote.name.clone();
                }
            },
            |ui| {
                !remote.is_default_local
                    && Btn::icon_only(BtnKind::Ghost, icons::DELETE, "Remove")
                        .icon_color(p.accent_danger)
                        .small()
                        .show(ui)
                        .clicked()
            },
        );
        if remove {
            dialogs.delete_remote_target = Some(remote.name.clone());
        }
    });
}

#[derive(Clone, Copy)]
enum ServiceAction {
    /// Backend type and provider to start the form with.
    Add(&'static str, &'static str),
    Crypt,
    Import,
}

const SERVICES: [(&str, &str, &str, ServiceAction); 8] = [
    (icons::BUCKET, "S3, R2, MinIO", "S3-compatible buckets", ServiceAction::Add("s3", "Other")),
    (icons::GLOBE, "WebDAV, Nextcloud", "Self-hosted over HTTPS", ServiceAction::Add("webdav", "other")),
    (icons::DRIVE, "Google Drive", "Sign in with Google", ServiceAction::Add("drive", "")),
    (icons::KEY, "SFTP", "Any server with SSH", ServiceAction::Add("sftp", "")),
    (icons::ONEDRIVE, "OneDrive", "Personal or SharePoint", ServiceAction::Add("onedrive", "")),
    (icons::DROPBOX, "Dropbox", "Sign in with Dropbox", ServiceAction::Add("dropbox", "")),
    (icons::LOCK, "Encrypted remote", "Encrypt names and files", ServiceAction::Crypt),
    (icons::IMPORT, "Import rclone.conf", "Bring existing remotes", ServiceAction::Import),
];

fn render_services(ui: &mut Ui, state: &mut DesktopAppState, dialogs: &mut RemotesDialogState) {
    // Only column counts that fill every row.
    let avail = ui.available_width();
    let width_of = |cols: f32| (avail - SPACE_MD * (cols - 1.0)) / cols;
    let cols = [8.0, 4.0, 2.0].into_iter().find(|c| width_of(*c) >= 200.0);
    let min_w = width_of(cols.unwrap_or(1.0)) - 1.0;
    card_grid(ui, "services", SERVICES.len(), min_w, 60.0, |ui, i| {
        let (icon, title, text, action) = SERVICES[i];
        if !service_tile(ui, icon, title, text).clicked() {
            return;
        }
        match action {
            ServiceAction::Add(kind, provider) => {
                dialogs.open_add_remote_with(kind, provider, state);
            }
            ServiceAction::Crypt => dialogs.open_crypt_wizard(state),
            ServiceAction::Import => {
                dialogs.import_merge = true;
                dialogs.show_import_conf = true;
            }
        }
    });
}

/// Clickable tile that fills its grid cell.
fn service_tile(ui: &mut Ui, icon: &str, title: &str, text: &str) -> Response {
    let p = ThemePalette::of(ui);
    let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, title));
    let fill = if response.hovered() { p.hover } else { p.bg_card };
    let stroke = if response.has_focus() {
        Stroke::new(1.5_f32, p.accent_primary)
    } else if p.is_dark {
        Stroke::NONE
    } else {
        Stroke::new(1.0_f32, p.border_subtle)
    };
    ui.painter()
        .rect(rect, RADIUS_CARD, fill, stroke, StrokeKind::Inside);
    let mut content = ui.new_child(
        UiBuilder::new()
            .max_rect(rect.shrink2(vec2(SPACE_MD, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    content.spacing_mut().item_spacing.x = 10.0;
    let (r, _) = content.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
    paint_icon(&content, r.center(), icon, FONT_ICON_ROW, p.accent_primary);
    two_line_label(&mut content, title, medium(FONT_ROW_TITLE), text, regular(FONT_SMALL));
    response
}

// ---------------------------------------------------------------------------------------------
// Add and edit
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum FormAction {
    Cancel,
    Validate,
    Save,
}

fn non_empty_params(params: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    params
        .iter()
        .filter(|(_, v)| !v.trim().is_empty())
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

fn render_add_edit_dialog(
    ctx: &egui::Context,
    state: &mut DesktopAppState,
    dialogs: &mut RemotesDialogState,
) {
    if !dialogs.show_add_edit {
        return;
    }
    let is_edit = dialogs.editing_name.is_some();
    let title = if is_edit {
        format!("Edit {}", dialogs.form_name)
    } else {
        "Add remote".to_string()
    };
    let schema = state.active_schema.clone();
    let validation = state.active_validation.clone();
    let mut action = None;

    let out = dialog_with(
        ctx,
        "remote_form",
        &title,
        560.0,
        dialogs,
        |ui, dialogs| remote_form(ui, state, dialogs, schema.as_ref(), validation.as_ref()),
        |ui, dialogs| {
            let can_save = !dialogs.form_name.trim().is_empty();
            let save = ui.add_enabled(can_save, Btn::primary("Save remote"));
            if save.clicked() {
                action = Some(FormAction::Save);
            }
            save.on_disabled_hover_text("Enter a name first");
            if Btn::tonal("Validate")
                .tooltip("Check the settings without saving")
                .show(ui)
                .clicked()
            {
                action = Some(FormAction::Validate);
            }
            if Btn::ghost("Cancel").show(ui).clicked() {
                action = Some(FormAction::Cancel);
            }
            // The messages may be scrolled out of view: say here what came out.
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| match &validation {
                Some(v) if !v.valid => {
                    let n = v.field_errors.len().max(1);
                    let text = if n == 1 { "1 problem".to_string() } else { format!("{n} problems") };
                    badge(ui, Tone::Danger, icons::ERROR, &text);
                }
                Some(_) => {
                    badge(ui, Tone::Secure, icons::SUCCESS, "Settings are valid");
                }
                None => {}
            });
        },
    );
    if out.close {
        action = Some(FormAction::Cancel);
    }

    match action {
        Some(FormAction::Cancel) => dialogs.show_add_edit = false,
        Some(FormAction::Validate) => {
            state.validate_remote_live(&dialogs.form_type, non_empty_params(&dialogs.form_params));
        }
        Some(FormAction::Save) => {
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
            state.save_remote(
                &dialogs.form_name,
                &dialogs.form_type,
                non_empty_params(&dialogs.form_params),
                obscure_keys,
            );
            dialogs.show_add_edit = false;
        }
        None => {}
    }
}

fn remote_form(
    ui: &mut Ui,
    state: &mut DesktopAppState,
    dialogs: &mut RemotesDialogState,
    schema: Option<&BackendSchema>,
    validation: Option<&ValidationResult>,
) {
    let is_edit = dialogs.editing_name.is_some();
    let name_help = if is_edit {
        "The name can't be changed after a remote was added."
    } else {
        "Letters, digits, dots, dashes and underscores."
    };
    field(ui, "Name", Some(name_help), None, |ui| {
        ui.add_enabled(
            !is_edit,
            TextInput::new(&mut dialogs.form_name).hint("For example minio-lab"),
        )
    });

    type_field(ui, state, dialogs, schema);
    oauth_field(ui, state, dialogs);

    let Some(sc) = schema else {
        ui.horizontal(|ui| {
            let p = ThemePalette::of(ui);
            ui.add(egui::Spinner::new().size(16.0).color(p.accent_primary));
            help_text(ui, "Loading the settings of this type…");
        });
        return;
    };

    // Provider of backends that have variants, such as S3 `provider` or WebDAV `vendor`
    if let Some(opt) = sc
        .all_options()
        .into_iter()
        .find(|o| !sc.provider_key.is_empty() && o.name == sc.provider_key)
    {
        let before = dialogs.form_provider.clone();
        option_label_row(ui, opt, |ui| {
            let selected = if dialogs.form_provider.is_empty() {
                "Choose a provider…"
            } else {
                &dialogs.form_provider
            }
            .to_string();
            let w = ui.available_width();
            select(ui, "remote_provider", &selected, w, |ui| {
                wide_options(ui, |ui| {
                    for ex in &opt.examples {
                        let is_current = dialogs.form_provider == ex.value;
                        if MenuItem::choice(is_current, example_label(ex)).show(ui).clicked() {
                            dialogs.form_provider = ex.value.clone();
                        }
                    }
                });
            });
        });
        ui.add_space(SPACE_XS);
        if dialogs.form_provider != before {
            dialogs
                .form_params
                .insert(sc.provider_key.clone(), dialogs.form_provider.clone());
            state.load_backend_schema(&dialogs.form_type, &dialogs.form_provider);
        }
    }

    let (required, optional): (Vec<_>, Vec<_>) = sc
        .basic_options
        .iter()
        .filter(|o| o.name != sc.provider_key)
        .partition(|o| o.required);
    for opt in required.into_iter().chain(optional) {
        option_field(ui, opt, &mut dialogs.form_params, validation);
    }

    if !sc.advanced_options.is_empty() {
        divider(ui);
        ui.add_space(SPACE_XS);
        switch_row(
            ui,
            &mut dialogs.show_advanced_options,
            "Show advanced options",
            Some(&format!(
                "{} more settings. The defaults suit most people.",
                sc.advanced_options.len()
            )),
        );
        if dialogs.show_advanced_options {
            ui.add_space(SPACE_SM);
            for opt in &sc.advanced_options {
                option_field(ui, opt, &mut dialogs.form_params, validation);
            }
        }
    }

    // Results that don't belong to a visible field
    if let Some(val) = validation {
        let shown = |key: &str| {
            key != sc.provider_key
                && (sc.basic_options.iter().any(|o| o.name == key)
                    || (dialogs.show_advanced_options
                        && sc.advanced_options.iter().any(|o| o.name == key)))
        };
        for (key, err) in val.field_errors.iter().filter(|(k, _)| !shown(k)) {
            note(ui, Tone::Danger, &format!("{} ({key}): {err}", option_label(key)));
        }
        for w in &val.warnings {
            note(ui, Tone::Warn, w);
        }
    }
}

fn type_field(
    ui: &mut Ui,
    state: &mut DesktopAppState,
    dialogs: &mut RemotesDialogState,
    schema: Option<&BackendSchema>,
) {
    let selected = state
        .templates
        .iter()
        .find(|t| t.r#type == dialogs.form_type)
        .map_or_else(|| type_name(&dialogs.form_type).to_string(), |t| t.display_name.clone());
    let mut chosen = None;
    field(ui, "Type", None, None, |ui| {
        let w = ui.available_width();
        select(ui, "remote_type", &selected, w, |ui| {
            wide_options(ui, |ui| {
                let p = ThemePalette::of(ui);
                // Templates of one category aren't always adjacent; group them under one heading.
                let mut order: Vec<&str> = Vec::new();
                for tpl in &state.templates {
                    if !order.contains(&tpl.category.as_str()) {
                        order.push(&tpl.category);
                    }
                }
                let mut templates: Vec<_> = state.templates.iter().collect();
                templates.sort_by_key(|t| order.iter().position(|c| *c == t.category));
                let mut category = "";
                for tpl in templates {
                    if tpl.category != category {
                        if !category.is_empty() {
                            ui.add_space(SPACE_SM);
                        }
                        category = &tpl.category;
                        ui.horizontal(|ui| {
                            ui.spacing_mut().interact_size.y = 20.0;
                            ui.add_space(SPACE_SM);
                            elided_label(ui, &sentence_case(category), medium(FONT_BADGE), p.text_muted);
                        });
                    }
                    let current = dialogs.form_type == tpl.r#type;
                    if MenuItem::choice(current, tpl.display_name.as_str())
                        .shortcut(&tpl.r#type)
                        .show(ui)
                        .clicked()
                    {
                        chosen = Some(tpl.r#type.clone());
                    }
                }
            });
        });
        let new_info = |sc: &&BackendSchema| {
            !sc.description.is_empty() && sc.description != selected
        };
        if let Some(sc) = schema.filter(new_info) {
            let p = ThemePalette::of(ui);
            elided_label(ui, &sc.description, regular(FONT_SMALL), p.text_muted);
        }
    });
    if let Some(kind) = chosen.filter(|k| *k != dialogs.form_type) {
        dialogs.form_type = kind;
        dialogs.form_provider.clear();
        dialogs.form_params.clear();
        state.active_validation = None;
        state.load_backend_schema(&dialogs.form_type, "");
    }
}

/// Browser sign-in, for the types that support it.
fn oauth_field(ui: &mut Ui, state: &mut DesktopAppState, dialogs: &mut RemotesDialogState) {
    if !state
        .templates
        .iter()
        .any(|t| t.r#type == dialogs.form_type && t.supports_oauth)
    {
        return;
    }
    let help = "Needs your OAuth client ID in the field below. You can also paste an rclone token instead.";
    let clicked = field(ui, "Account", Some(help), None, |ui| {
        Btn::tonal("Sign in with the browser")
            .icon(icons::OPEN)
            .fill_width()
            .show(ui)
            .clicked()
    });
    if !clicked {
        return;
    }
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
            "Enter your OAuth client ID below first, or paste an rclone token JSON.".to_string(),
        );
    }
}

/// Label row of an rclone option: readable name on the left, the raw key on the right for people
/// who know rclone, then the input.
fn option_label_row<R>(
    ui: &mut Ui,
    opt: &BackendOptionSpec,
    input: impl FnOnce(&mut Ui) -> R,
) -> R {
    let p = ThemePalette::of(ui);
    ui.spacing_mut().item_spacing.y = 6.0;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
    let key = elided_galley(
        ui.painter(),
        &opt.name,
        FontId::monospace(12.0),
        p.text_faint,
        rect.width() * 0.4,
    );
    let key_x = rect.right() - key.size().x;
    let label = if opt.required {
        format!("{} (required)", option_label(&opt.name))
    } else {
        option_label(&opt.name)
    };
    let label_rect = egui::Rect::from_min_max(rect.min, pos2(key_x - SPACE_MD, rect.bottom()));
    paint_text(ui, label_rect, &label, medium(13.0), p.text_primary, Align::Min);
    let key_pos = pos2(key_x, rect.center().y - key.size().y * 0.5);
    ui.painter().galley(key_pos, key, p.text_faint);
    let r = input(ui);
    ui.spacing_mut().item_spacing.y = SPACE_SM;
    r
}

fn option_field(
    ui: &mut Ui,
    opt: &BackendOptionSpec,
    params: &mut BTreeMap<String, String>,
    validation: Option<&ValidationResult>,
) {
    let val = params.entry(opt.name.clone()).or_default();
    let error = validation.and_then(|v| v.field_errors.get(&opt.name));
    let help = first_line(&opt.help);
    let footnote = |ui: &mut Ui| {
        if let Some(err) = error {
            note(ui, Tone::Danger, err);
        } else if !help.is_empty() {
            help_text(ui, help);
        }
    };

    if opt.r#type == "bool" {
        let mut on = val == "true" || (val.is_empty() && opt.default == "true");
        let label = option_label(&opt.name);
        let row = switch_row(ui, &mut on, &label, Some(help));
        if row.changed() {
            *val = on.to_string();
        }
        row.on_hover_text(&opt.name);
        if let Some(err) = error {
            note(ui, Tone::Danger, err);
        }
        ui.add_space(SPACE_SM);
        return;
    }

    option_label_row(ui, opt, |ui| {
        let w = ui.available_width();
        if !opt.examples.is_empty() && opt.exclusive {
            let selected = match (val.is_empty(), opt.default.is_empty()) {
                (false, _) => val.clone(),
                (true, true) => "Default".to_string(),
                (true, false) => format!("Default: {}", opt.default),
            };
            select(ui, ("option", &opt.name), &selected, w, |ui| {
                wide_options(ui, |ui| {
                    for ex in &opt.examples {
                        if MenuItem::choice(*val == ex.value, example_label(ex)).show(ui).clicked() {
                            *val = ex.value.clone();
                        }
                    }
                });
            });
        } else {
            let hint = option_hint(opt);
            let secret = opt.is_password || opt.sensitive;
            if opt.examples.is_empty() {
                TextInput::new(val).hint(&hint).password(secret).show(ui);
            } else {
                input_with_presets(ui, opt, val, &hint, secret);
            }
        }
        footnote(ui);
    });
    ui.add_space(SPACE_SM);
}

/// Free-text input with a button at its right end that lists rclone's suggestions below it.
fn input_with_presets(
    ui: &mut Ui,
    opt: &BackendOptionSpec,
    val: &mut String,
    hint: &str,
    secret: bool,
) {
    let popup = ui.make_persistent_id(("presets", &opt.name));
    let row = ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = SPACE_XS;
        ui.allocate_ui_with_layout(
            vec2(ui.available_width() - CONTROL_H - SPACE_XS, CONTROL_H),
            Layout::left_to_right(Align::Center),
            |ui| {
                let input = TextInput::new(val).hint(hint).password(secret).show(ui);
                // The list hangs off the whole row, so a click here doesn't count as outside it.
                if input.clicked() || input.gained_focus() {
                    ui.memory_mut(|m| {
                        if m.is_popup_open(popup) {
                            m.close_popup();
                        }
                    });
                }
            },
        );
        let open = ui.memory(|m| m.is_popup_open(popup));
        if Btn::icon_only(BtnKind::Tonal, icons::CARET_DOWN, "Presets")
            .active(open)
            .show(ui)
            .clicked()
        {
            ui.memory_mut(|m| m.toggle_popup(popup));
        }
    });
    let max_h = 300.0;
    let below = ui.ctx().screen_rect().bottom() - row.response.rect.bottom();
    let side = if below < max_h + SPACE_XL && row.response.rect.top() > below {
        egui::AboveOrBelow::Above
    } else {
        egui::AboveOrBelow::Below
    };
    egui::popup_above_or_below_widget(
        ui,
        popup,
        &row.response,
        side,
        egui::PopupCloseBehavior::CloseOnClick,
        |ui| {
            egui::ScrollArea::vertical().max_height(max_h).show(ui, |ui| {
                wide_options(ui, |ui| {
                    for ex in &opt.examples {
                        if MenuItem::choice(*val == ex.value, example_label(ex)).show(ui).clicked() {
                            *val = ex.value.clone();
                        }
                    }
                });
            });
        },
    );
}

// ---------------------------------------------------------------------------------------------
// Encrypted remote
// ---------------------------------------------------------------------------------------------

fn render_crypt_dialog(
    ctx: &egui::Context,
    state: &mut DesktopAppState,
    dialogs: &mut RemotesDialogState,
) {
    if !dialogs.show_crypt_wizard {
        return;
    }
    let mut create = false;
    let mut cancel = false;
    let out = dialog_with(
        ctx,
        "crypt_wizard",
        "New encrypted remote",
        520.0,
        dialogs,
        |ui, dialogs| crypt_form(ui, state, dialogs),
        |ui, dialogs| {
            let valid = !dialogs.crypt_name.trim().is_empty()
                && !dialogs.crypt_base_remote.trim().is_empty()
                && !dialogs.crypt_password.is_empty();
            let btn = ui.add_enabled(valid, Btn::secure_filled("Create encrypted remote").icon(icons::LOCK));
            create = btn.clicked();
            btn.on_disabled_hover_text("Enter a name and a password first");
            cancel = Btn::ghost("Cancel").show(ui).clicked();
        },
    );
    if cancel || out.close {
        dialogs.show_crypt_wizard = false;
    }
    if create {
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

fn crypt_form(ui: &mut Ui, state: &mut DesktopAppState, dialogs: &mut RemotesDialogState) {
    help_text(
        ui,
        "Files you put into this remote are encrypted on this device, then stored in a folder of another remote.",
    );
    ui.add_space(SPACE_SM);
    text_field(ui, "Name", &mut dialogs.crypt_name, "For example vault", None, None);

    let base = dialogs.crypt_base_remote.clone();
    select_field(ui, "crypt_base", "Store the encrypted files in", &base, None, |ui| {
        wide_options(ui, |ui| {
            for r in state.remotes.iter().filter(|r| !r.is_crypt) {
                let current = dialogs.crypt_base_remote == r.name;
                if MenuItem::choice(current, r.name.as_str())
                    .icon(type_icon(r))
                    .show(ui)
                    .clicked()
                {
                    dialogs.crypt_base_remote = r.name.clone();
                }
            }
        });
    });
    text_field(
        ui,
        "Folder on that remote",
        &mut dialogs.crypt_subpath,
        "For example rclone/vault",
        Some("Leave empty to use the whole remote."),
        None,
    );

    field(ui, "Password", None, None, |ui| {
        let (edited, generate) = split_row(
            ui,
            "crypt_password",
            CONTROL_H,
            160.0,
            |ui| {
                TextInput::new(&mut dialogs.crypt_password)
                    .password(true)
                    .show(ui)
                    .changed()
            },
            |ui| {
                let mut bits = None;
                Btn::tonal("Generate").icon(icons::GENERATE).menu(ui, |ui| {
                    for (n, label) in [(256, "256-bit password"), (512, "512-bit password")] {
                        if MenuItem::new(icons::KEY, label).show(ui).clicked() {
                            bits = Some(n);
                            ui.close_menu();
                        }
                    }
                });
                bits
            },
        );
        if edited {
            state.estimate_password_entropy(&dialogs.crypt_password);
        }
        if let Some(bits) = generate {
            state.generate_crypt_secret(bits, false);
        }
        match &state.last_entropy {
            Some(est) if !dialogs.crypt_password.is_empty() => {
                let (tone, word) = if est.pq_bits >= 128.0 {
                    (Tone::Secure, "Strong")
                } else if est.pq_bits >= 64.0 {
                    (Tone::Warn, "Fair")
                } else {
                    (Tone::Danger, "Weak")
                };
                note(
                    ui,
                    tone,
                    &format!(
                        "{word}: {:.0} bits of entropy, {:.0} against quantum computers",
                        est.classical_bits, est.pq_bits
                    ),
                );
            }
            _ => {
                help_text(ui, "Without this password nobody can read the files, including you.");
            }
        }
    });

    field(
        ui,
        "Salt (optional)",
        Some("A second password that makes the first one harder to guess. Keep it as safe."),
        None,
        |ui| {
            split_row(
                ui,
                "crypt_salt",
                CONTROL_H,
                160.0,
                |ui| TextInput::new(&mut dialogs.crypt_salt).password(true).show(ui),
                |ui| {
                    if Btn::tonal("Generate").icon(icons::GENERATE).show(ui).clicked() {
                        state.generate_crypt_secret(256, true);
                    }
                },
            );
        },
    );

    let help = match dialogs.crypt_fn_enc.as_str() {
        "standard" => "Names are encrypted. Very long names may not fit on some services.",
        "obfuscate" => "Names are only scrambled, not encrypted.",
        _ => "Names stay readable. Only the contents are encrypted.",
    };
    field(ui, "File names", Some(help), None, |ui| {
        segmented_fill(
            ui,
            &mut dialogs.crypt_fn_enc,
            &[
                ("standard".to_string(), "Encrypted"),
                ("obfuscate".to_string(), "Obfuscated"),
                ("off".to_string(), "Off"),
            ],
        );
    });
    switch_row(ui, &mut dialogs.crypt_dir_enc, "Encrypt folder names", None);
}

// ---------------------------------------------------------------------------------------------
// Import and backup
// ---------------------------------------------------------------------------------------------

const MERGE_HELP: &str = "Turn off to replace everything in the vault with the imported remotes.";

/// Monospace input, `rows` high, that scrolls inside itself, so pasting a long text doesn't
/// stretch the dialog.
fn paste_area(ui: &mut Ui, salt: &str, value: &mut String, hint: &str, rows: usize) {
    let p = ThemePalette::of(ui);
    let font = FontId::monospace(13.0);
    let frame = egui::Frame::new()
        .fill(p.bg_surface_alt)
        .corner_radius(RADIUS_CONTROL)
        .inner_margin(egui::Margin::symmetric(0, 6));
    let out = frame.show(ui, |ui| {
        ui.visuals_mut().clip_rect_margin = 0.0;
        let row_h = ui.fonts(|f| f.row_height(&font));
        egui::ScrollArea::vertical()
            .id_salt(salt)
            .max_height((rows as f32 * row_h).ceil())
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(value)
                        .frame(false)
                        .font(font)
                        .hint_text(egui::RichText::new(hint).color(p.text_faint))
                        .margin(egui::Margin::symmetric(12, 0))
                        .desired_rows(rows)
                        .desired_width(f32::INFINITY),
                )
                .has_focus()
            })
            .inner
    });
    if out.inner {
        ui.painter().rect_stroke(
            out.response.rect,
            RADIUS_CONTROL,
            Stroke::new(1.5_f32, p.accent_primary),
            StrokeKind::Inside,
        );
    }
}

/// Rows of a drop-down that may be long: full names, and room for the scroll bar next to them.
fn wide_options(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let margin = egui::Margin {
        right: 12,
        ..Default::default()
    };
    egui::Frame::new().inner_margin(margin).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.spacing_mut().menu_width = ui.available_width();
        add(ui);
    });
}

/// Lets the user pick a file and returns its text.
fn pick_text_file() -> Option<String> {
    let path = rfd::FileDialog::new().pick_file()?;
    std::fs::read_to_string(path).ok()
}

fn render_import_dialog(
    ctx: &egui::Context,
    state: &mut DesktopAppState,
    dialogs: &mut RemotesDialogState,
) {
    if !dialogs.show_import_conf {
        return;
    }
    let mut import = false;
    let mut cancel = false;
    let out = dialog_with(
        ctx,
        "import_conf",
        "Import rclone.conf",
        560.0,
        dialogs,
        |ui, dialogs| {
            let p = ThemePalette::of(ui);
            help_text(ui, "Copy the remotes of an existing rclone setup into the encrypted vault.");
            ui.add_space(SPACE_SM);
            field(ui, "Contents of rclone.conf", None, None, |ui| {
                paste_area(
                    ui,
                    "conf_text",
                    &mut dialogs.import_conf_text,
                    "Paste the text here, or open the file",
                    9,
                );
                ui.add_space(2.0);
                if Btn::tonal("Open file…").icon(icons::FOLDER_OPEN).show(ui).clicked() {
                    if let Some(text) = pick_text_file() {
                        dialogs.import_conf_text = text;
                    }
                }
            });

            let sections = preview_rclone_conf(&dialogs.import_conf_text);
            if !sections.is_empty() {
                section_title(ui, "Remotes found", Some(sections.len()));
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.spacing_mut().interact_size.y = 24.0;
                for sec in sections.iter().take(6) {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                        paint_icon(ui, r.center(), icons::CLOUD, 16.0, p.text_muted);
                        let text = if sec.endpoint.is_empty() {
                            type_name(&sec.r#type).to_string()
                        } else {
                            format!("{}, {}", type_name(&sec.r#type), sec.endpoint)
                        };
                        let half = (ui.available_width() - SPACE_SM) * 0.45;
                        let (name_rect, _) =
                            ui.allocate_exact_size(vec2(half, 24.0), Sense::hover());
                        paint_text(ui, name_rect, &sec.name, medium(13.0), p.text_primary, Align::Min);
                        elided_label(ui, &text, regular(FONT_SMALL), p.text_muted);
                    });
                }
                if sections.len() > 6 {
                    help_text(ui, &format!("and {} more", sections.len() - 6));
                }
                ui.spacing_mut().item_spacing.y = SPACE_SM;
                ui.add_space(SPACE_SM);
            }
            switch_row(
                ui,
                &mut dialogs.import_merge,
                "Keep the remotes I already have",
                Some(MERGE_HELP),
            );
        },
        |ui, dialogs| {
            let ready = !dialogs.import_conf_text.trim().is_empty();
            import = ui.add_enabled(ready, Btn::primary("Import")).clicked();
            cancel = Btn::ghost("Cancel").show(ui).clicked();
        },
    );
    if cancel || out.close {
        dialogs.show_import_conf = false;
    }
    if import {
        let text = std::mem::take(&mut dialogs.import_conf_text);
        dialogs.show_import_conf = false;
        state.import_rclone_conf(text, dialogs.import_merge);
    }
}

fn render_backup_dialog(
    ctx: &egui::Context,
    state: &mut DesktopAppState,
    dialogs: &mut RemotesDialogState,
) {
    if !dialogs.show_pq_vault {
        return;
    }
    let mut run = false;
    let mut cancel = false;
    let out = dialog_with(
        ctx,
        "pq_backup",
        "Encrypted backup",
        520.0,
        dialogs,
        |ui, dialogs| {
            segmented_fill(
                ui,
                &mut dialogs.pq_restore,
                &[(false, "Create a backup"), (true, "Restore a backup")],
            );
            ui.add_space(SPACE_XS);
            help_text(
                ui,
                if dialogs.pq_restore {
                    "Brings back the remotes from a .pqrclone backup made on this device or on Android."
                } else {
                    "Puts all remotes into one encrypted .pqrclone text that you can keep or restore on another device, Android included."
                },
            );
            ui.add_space(SPACE_SM);
            if dialogs.pq_restore {
                field(ui, "Backup", None, None, |ui| {
                    paste_area(
                        ui,
                        "backup_text",
                        &mut dialogs.pq_import_b64,
                        "Paste the backup text here, or open the file",
                        5,
                    );
                    ui.add_space(2.0);
                if Btn::tonal("Open file…").icon(icons::FOLDER_OPEN).show(ui).clicked() {
                        if let Some(text) = pick_text_file() {
                            dialogs.pq_import_b64 = text.trim().to_string();
                        }
                    }
                });
            }
            let help = if dialogs.pq_restore {
                "The one you chose when you made the backup."
            } else {
                "You need it to restore the backup. It can't be recovered."
            };
            field(ui, "Passphrase", Some(help), None, |ui| {
                TextInput::new(&mut dialogs.pq_passphrase).password(true).show(ui)
            });
            if dialogs.pq_restore {
                switch_row(
                    ui,
                    &mut dialogs.pq_merge,
                    "Keep the remotes I already have",
                    Some(MERGE_HELP),
                );
            }
        },
        |ui, dialogs| {
            let ready = !dialogs.pq_passphrase.is_empty()
                && (!dialogs.pq_restore || !dialogs.pq_import_b64.trim().is_empty());
            let label = if dialogs.pq_restore { "Restore" } else { "Create backup" };
            run = ui.add_enabled(ready, Btn::primary(label)).clicked();
            cancel = Btn::ghost("Cancel").show(ui).clicked();
        },
    );
    if cancel || out.close {
        dialogs.show_pq_vault = false;
    }
    if run {
        if dialogs.pq_restore {
            state.import_pq_vault(
                dialogs.pq_passphrase.clone(),
                dialogs.pq_import_b64.trim().to_string(),
                dialogs.pq_merge,
            );
        } else {
            state.export_pq_vault(dialogs.pq_passphrase.clone());
        }
        dialogs.show_pq_vault = false;
    }
}

// ---------------------------------------------------------------------------------------------
// Security and removal
// ---------------------------------------------------------------------------------------------

fn render_security_dialog(
    ctx: &egui::Context,
    state: &DesktopAppState,
    dialogs: &mut RemotesDialogState,
) {
    if !dialogs.show_security_info {
        return;
    }
    let s = &state.security;
    let mut done = false;
    let out = dialog(
        ctx,
        "security_info",
        "How your data is protected",
        520.0,
        |ui| {
            help_text(
                ui,
                "All remotes, with their passwords and keys, are kept in an encrypted vault that also withstands attacks by quantum computers.",
            );
            ui.add_space(SPACE_SM);
            let rows = [
                ("Vault key exchange", s.vault_kem.as_str()),
                ("Vault encryption", &s.vault_aead),
                ("Backup passphrase", &s.export_kdf),
                ("Connections", &s.transport_tls),
                ("Encrypted remotes", &s.remote_crypt_cipher),
                (
                    "Plain text on disk",
                    if s.plaintext_on_disk { "Yes" } else { "None" },
                ),
            ];
            let p = ThemePalette::of(ui);
            ui.spacing_mut().item_spacing.y = 0.0;
            for (i, (label, value)) in rows.into_iter().enumerate() {
                if i > 0 {
                    divider(ui);
                }
                let value = if value.is_empty() { "Unknown" } else { value };
                let w = ui.available_width();
                let label_w = 152.0;
                let value_g = ui.painter().layout(
                    value.to_owned(),
                    regular(13.0),
                    p.text_primary,
                    w - label_w,
                );
                let h = value_g.size().y + 20.0;
                let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
                let label_g = elided_galley(
                    ui.painter(),
                    label,
                    regular(13.0),
                    p.text_muted,
                    label_w - SPACE_MD,
                );
                let y = rect.top() + 10.0;
                ui.painter().galley(pos2(rect.left(), y), label_g, p.text_muted);
                ui.painter()
                    .galley(pos2(rect.left() + label_w, y), value_g, p.text_primary);
            }
        },
        |ui| done = Btn::tonal("Close").show(ui).clicked(),
    );
    if done || out.close {
        dialogs.show_security_info = false;
    }
}

fn render_delete_dialog(
    ctx: &egui::Context,
    state: &mut DesktopAppState,
    dialogs: &mut RemotesDialogState,
) {
    let Some(target) = dialogs.delete_remote_target.clone() else {
        return;
    };
    let mut remove = false;
    let mut cancel = false;
    let out = dialog(
        ctx,
        "delete_remote",
        "Remove this remote?",
        440.0,
        |ui| {
            let p = ThemePalette::of(ui);
            let remote = state.remotes.iter().find(|r| r.name == target);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = SPACE_MD;
                let icon = remote.map_or(icons::CLOUD, type_icon);
                icon_box(ui, icon, ICON_BOX, Tone::Neutral);
                two_line_label(
                    ui,
                    &target,
                    semibold(FONT_ROW_TITLE),
                    remote.map_or("", |r| type_name(&r.r#type)),
                    regular(FONT_SMALL),
                );
            });
            ui.add_space(SPACE_XS);
            ui.label(
                egui::RichText::new(
                    "Its settings are deleted from the encrypted vault on this device. The files on the server stay where they are.",
                )
                .color(p.text_muted),
            );
        },
        |ui| {
            remove = Btn::danger_filled("Remove").icon(icons::DELETE).show(ui).clicked();
            cancel = Btn::ghost("Cancel").show(ui).clicked();
        },
    );
    if remove {
        dialogs.delete_remote_target = None;
        state.delete_remote(&target);
    } else if cancel || out.close {
        dialogs.delete_remote_target = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn option_labels_are_readable() {
        for (key, label) in [
            ("access_key_id", "Access key ID"),
            ("secret_access_key", "Secret access key"),
            ("pass", "Password"),
            ("sse_kms_key_id", "SSE KMS key ID"),
            ("dir_cache_time", "Folder cache time"),
            ("endpoint", "Endpoint"),
        ] {
            assert_eq!(option_label(key), label);
        }
    }
}
