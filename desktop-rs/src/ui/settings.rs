//! Settings page. Every change applies and is saved right away.

use crate::models::{
    CacheLocation, MediaCacheConfig, ThemeMode, DEFAULT_PARALLEL_FILES, MAX_PARALLEL_FILES,
};
use crate::state::DesktopAppState;
use crate::theme::{
    regular, ThemePalette, CONTROL_H, FONT_BODY, FONT_ICON, SPACE_LG, SPACE_MD, SPACE_SM, SPACE_XS,
};
use crate::ui::dialogs::{render_media_cache_modal, ExplorerDialogState};
use crate::ui::icons;
use crate::ui::widgets::{
    card, checkbox_row, elided_label, field, gutter, help_text, icon_button, note, page_header,
    paint_icon, section_title, segmented_fill, select, slider_row, split_row, switch_row, Btn,
    MenuItem, TextInput, Tone,
};
use egui::{ScrollArea, Sense, Ui, Vec2};

/// Lines stay readable in wide windows.
const MAX_WIDTH: f32 = 720.0;

#[derive(Debug)]
pub struct SettingsPageState {
    pub uploads: usize,
    pub downloads: usize,
    pub conversions: usize,
    /// Remote and folder of the place being added.
    pub new_remote: String,
    pub new_path: String,
}

impl Default for SettingsPageState {
    fn default() -> Self {
        Self {
            uploads: DEFAULT_PARALLEL_FILES,
            downloads: DEFAULT_PARALLEL_FILES,
            conversions: MediaCacheConfig::DEFAULT_PARALLEL_JOBS,
            new_remote: String::new(),
            new_path: String::new(),
        }
    }
}

pub fn render_settings_screen(
    ctx: &egui::Context,
    ui: &mut Ui,
    state: &mut DesktopAppState,
    page: &mut SettingsPageState,
    dialogs: &mut ExplorerDialogState,
) {
    page_header(ui, "Settings", "Changes are saved right away", |_| {});
    ScrollArea::vertical()
        .id_salt("settings")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            gutter(ui, |ui| {
                ui.set_max_width(MAX_WIDTH.min(ui.available_width()));
                ui.spacing_mut().item_spacing.y = SPACE_SM;
                section(ui, "Transfers", |ui| transfers(ui, state, page));
                section(ui, "Media cache", |ui| media_cache(ui, state, page, dialogs));
                section(ui, "Appearance", |ui| appearance(ui, state));
            });
        });
    render_media_cache_modal(ctx, state, dialogs);
}

fn section(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui)) {
    section_title(ui, title, None);
    card(ui, |ui| {
        ui.spacing_mut().item_spacing.y = SPACE_SM;
        add(ui);
    });
    ui.add_space(SPACE_LG);
}

fn transfers(ui: &mut Ui, state: &mut DesktopAppState, page: &mut SettingsPageState) {
    // While a slider or value is being edited the page holds the number; it is applied on release.
    let editing = ui.input(|i| i.pointer.any_down()) || ui.ctx().wants_keyboard_input();
    let saved = (state.parallel_uploads(), state.parallel_downloads());
    if !editing && !ui.input(|i| i.pointer.any_released()) {
        (page.uploads, page.downloads) = saved;
    }
    slider_row(ui, "Files to upload at once", &mut page.uploads, 1..=MAX_PARALLEL_FILES, "");
    slider_row(ui, "Files to download at once", &mut page.downloads, 1..=MAX_PARALLEL_FILES, "");
    help_text(
        ui,
        "Counts single files over all running transfers together, not transfers. Copies between \
         two online remotes count as uploads. A folder copy that is already running keeps its number.",
    );
    if !editing && (page.uploads, page.downloads) != saved {
        state.set_parallel_files(page.uploads, page.downloads);
    }
}

fn media_cache(
    ui: &mut Ui,
    state: &mut DesktopAppState,
    page: &mut SettingsPageState,
    dialogs: &mut ExplorerDialogState,
) {
    let mut config = state.media_cache_config.clone();
    switch_row(
        ui,
        &mut config.enabled,
        "Keep small copies of pictures and videos",
        Some("They go into a hidden .img folder next to your files, so previews load faster."),
    );
    note(ui, Tone::Secure, "Files on this device are never cached.");
    ui.add_space(SPACE_XS);

    field(ui, "Where to cache", None, None, |ui| {
        let options = [(true, "All online remotes"), (false, "Only the places I choose")];
        segmented_fill(ui, &mut config.all_remotes, &options);
    });
    if !config.all_remotes {
        places(ui, state, page, &mut config.locations);
    }

    // Like the sliders for transfers, this one applies when it is let go.
    let editing = ui.input(|i| i.pointer.any_down()) || ui.ctx().wants_keyboard_input();
    if !editing && !ui.input(|i| i.pointer.any_released()) {
        page.conversions = config.parallel_jobs;
    }
    let range = 1..=MediaCacheConfig::MAX_PARALLEL_JOBS;
    slider_row(ui, "Pictures and videos to convert at once", &mut page.conversions, range, "");
    help_text(ui, "More is faster, but uses more of the processor and the connection.");
    if !editing {
        config.parallel_jobs = page.conversions;
    }
    ui.add_space(SPACE_XS);

    if Btn::tonal("Formats and quality…").icon(icons::ADJUST).show(ui).clicked() {
        dialogs.open_media_cache(&config);
    }
    if config != state.media_cache_config {
        state.update_media_cache_config(config);
    }
}

fn places(
    ui: &mut Ui,
    state: &DesktopAppState,
    page: &mut SettingsPageState,
    locations: &mut Vec<CacheLocation>,
) {
    let p = ThemePalette::of(ui);
    let online: Vec<&str> = state
        .remotes
        .iter()
        .map(|r| r.name.as_str())
        .filter(|name| !state.is_local_storage(name))
        .collect();
    if online.is_empty() {
        help_text(ui, "There are no online remotes yet. Add one on the Remotes page.");
        return;
    }

    for name in &online {
        let whole = CacheLocation::new(name, "");
        let before = locations.contains(&whole);
        let mut on = before;
        checkbox_row(ui, &mut on, name, None);
        if on && !before {
            locations.push(whole);
        } else if before && !on {
            locations.retain(|l| *l != whole);
        }
    }

    ui.add_space(SPACE_XS);
    let mut removed = None;
    for (i, place) in locations.iter().enumerate().filter(|(_, l)| !l.path.is_empty()) {
        let (_, remove) = split_row(
            ui,
            ("place", i),
            CONTROL_H,
            80.0,
            |ui| {
                let (icon, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                paint_icon(ui, icon.center(), icons::FOLDER, FONT_ICON, p.icon_folder);
                let label = format!("{}:/{}", place.remote, place.path);
                elided_label(ui, &label, regular(FONT_BODY), p.text_primary);
            },
            |ui| icon_button(ui, icons::CLOSE, "Stop caching this folder").clicked(),
        );
        if remove {
            removed = Some(i);
        }
    }
    if let Some(i) = removed {
        locations.remove(i);
    }

    if !online.contains(&page.new_remote.as_str()) {
        page.new_remote = online[0].to_string();
    }
    let help = "The folder and everything in it. Copies are made when you open a folder.";
    field(ui, "Add a folder", Some(help), None, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = SPACE_SM;
            let chosen = page.new_remote.clone();
            select(ui, "place_remote", &chosen, 170.0, |ui| {
                for name in &online {
                    if MenuItem::choice(chosen == *name, *name).show(ui).clicked() {
                        page.new_remote = name.to_string();
                    }
                }
            });
            let place = CacheLocation::new(&page.new_remote, &page.new_path);
            let can_add = !place.path.is_empty() && !locations.contains(&place);
            let add = std::cell::Cell::new(false);
            split_row(
                ui,
                "place_path",
                CONTROL_H,
                120.0,
                |ui| {
                    let edit = TextInput::new(&mut page.new_path).hint("Pictures/2025").show(ui);
                    add.set(edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                },
                |ui| {
                    let button = Btn::tonal("Add").icon(icons::ADD);
                    let clicked = ui.add_enabled_ui(can_add, |ui| button.show(ui).clicked()).inner;
                    if clicked {
                        add.set(true);
                    }
                },
            );
            if add.get() && can_add {
                locations.push(place);
                page.new_path.clear();
            }
        });
    });

    let open = CacheLocation::new(&state.current_remote, &state.current_path);
    if !open.path.is_empty()
        && !state.is_local_storage(&open.remote)
        && !locations.iter().any(|l| l.contains(&open.remote, &open.path))
    {
        let label = format!("Add the open folder, {}:/{}", open.remote, open.path);
        if Btn::ghost(&label).icon(icons::FOLDER_OPEN).show(ui).clicked() {
            locations.push(open);
        }
    }
    if locations.is_empty() {
        note(ui, Tone::Warn, "Nothing is chosen, so nothing new is cached.");
    }
    ui.add_space(SPACE_XS);
}

fn appearance(ui: &mut Ui, state: &mut DesktopAppState) {
    field(ui, "Theme", None, None, |ui| {
        let mut theme = state.theme_mode;
        segmented_fill(ui, &mut theme, &[(ThemeMode::Dark, "Dark"), (ThemeMode::Light, "Light")]);
        if theme != state.theme_mode {
            state.set_theme_mode(theme);
        }
    });
    let mut builtin = state.use_builtin_image_viewer;
    switch_row(
        ui,
        &mut builtin,
        "Use the built-in image viewer",
        Some("When off, pictures open in another app."),
    );
    if builtin != state.use_builtin_image_viewer {
        state.set_use_builtin_image_viewer(builtin);
    }
    let mut player = state.use_builtin_video_player;
    switch_row(
        ui,
        &mut player,
        "Use the built-in video player",
        Some("Needs ffmpeg on this computer. When off, videos open in another app."),
    );
    if player != state.use_builtin_video_player {
        state.set_use_builtin_video_player(player);
    }
    ui.add_space(SPACE_MD - SPACE_SM);
}

