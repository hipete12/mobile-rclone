//! Settings page. Every change applies and is saved right away.

use crate::models::{
    CacheLocation, DuplicateConfig, MediaCacheConfig, ThemeMode, MAX_PARALLEL_FILES, SLIDER_PARALLEL_FILES,
};
use crate::state::DesktopAppState;
use crate::tags::{clean_tag, same_tag, FAVORITE};
use crate::theme::{
    regular, ThemePalette, CONTROL_H, FONT_BODY, FONT_ICON, SPACE_LG, SPACE_MD, SPACE_SM, SPACE_XS,
};
use crate::ui::dialogs::{render_media_cache_modal, ExplorerDialogState};
use crate::ui::icons;
use crate::ui::widgets::{
    card, checkbox_row, elided_label, field, gutter, help_text, icon_button, menu_separator, note, number_row, page_header,
    paint_icon, section_title, segmented_fill, select, split_row, switch_row, Btn,
    MenuItem, TextInput, Tone,
};
use egui::{ScrollArea, Sense, Ui, Vec2};

/// Lines stay readable in wide windows.
const MAX_WIDTH: f32 = 720.0;

#[derive(Debug, Default)]
pub struct SettingsPageState {
    /// Remote and folder of the place being added.
    pub new_remote: String,
    pub new_path: String,
    /// The same for the folder that is left out of the search for duplicates.
    pub left_out_remote: String,
    pub left_out_path: String,
    /// The name of a tag for the grid, while it is typed.
    pub grid_tag: Option<String>,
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
                section(ui, "Transfers", |ui| transfers(ui, state));
                section(ui, "Background jobs", |ui| background_jobs(ui, state));
                section(ui, "Grid", |ui| grid(ui, state, page));
                section(ui, "Media cache", |ui| media_cache(ui, state, page, dialogs));
                section(ui, "Duplicates", |ui| duplicates(ui, state, page));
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

fn transfers(ui: &mut Ui, state: &mut DesktopAppState) {
    let saved = (state.parallel_uploads(), state.parallel_downloads());
    let (mut uploads, mut downloads) = saved;
    let slider = 1..=SLIDER_PARALLEL_FILES;
    let many = "This many can be slower, and some providers refuse so many connections.";
    let max = MAX_PARALLEL_FILES;
    number_row(ui, "Files to upload at once", &mut uploads, slider.clone(), max, many);
    number_row(ui, "Files to download at once", &mut downloads, slider, max, many);
    help_text(
        ui,
        "Counts single files over all running transfers together, not transfers. Copies between \
         two online remotes count as uploads. A folder copy that is already running keeps its number.",
    );
    if (uploads, downloads) != saved {
        state.set_parallel_files(uploads, downloads);
    }
}

fn background_jobs(ui: &mut Ui, state: &mut DesktopAppState) {
    let mut suspend = state.jobs_suspended();
    switch_row(
        ui,
        &mut suspend,
        "Suspend all background jobs",
        Some(
            "Uploads, downloads, copies, small copies of pictures and the check for duplicates wait \
             until you turn this off. Opening files still works.",
        ),
    );
    if suspend != state.jobs_suspended() {
        state.suspend_jobs(suspend);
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
    if state.service_running {
        let text = "The mrc service runs on this computer. It looks for new files and duplicates in these places, also while this app is closed.";
        note(ui, Tone::Info, text);
    }
    ui.add_space(SPACE_XS);

    section_title(ui, "Folders that take part", None);
    help_text(ui, "Only these are cached and looked through for duplicates, with everything in them.");
    let form = (&mut page.new_remote, &mut page.new_path);
    let before = config.locations.len();
    places(ui, state, "cache", CACHED_PLACES, form, &mut config.locations);
    // Choosing something also turns the cache on.
    config.enabled |= config.locations.len() > before;
    if config.enabled && config.locations.is_empty() {
        note(ui, Tone::Warn, "Nothing is chosen yet, so nothing is cached.");
    }
    ui.add_space(SPACE_XS);

    number_row(
        ui,
        "Pictures and videos to convert at once",
        &mut config.parallel_jobs,
        1..=MediaCacheConfig::SLIDER_PARALLEL_JOBS,
        MediaCacheConfig::MAX_PARALLEL_JOBS,
        "This many need a lot of memory and disk space and can slow down this computer.",
    );
    help_text(ui, "More is faster, but uses more of the processor and the connection.");
    ui.add_space(SPACE_XS);

    if Btn::tonal("Formats and quality…").icon(icons::ADJUST).show(ui).clicked() {
        dialogs.open_media_cache(&config);
    }
    if config != state.media_cache_config {
        state.update_media_cache_config(config);
    }
}

/// Texts of a list of remotes and folders: help for adding one, and the button to remove one.
type PlaceTexts = (&'static str, &'static str);
const CACHED_PLACES: PlaceTexts = (
    "The folder and everything in it. Copies are made when you open a folder.",
    "Stop caching this folder",
);
const LEFT_OUT_PLACES: PlaceTexts =
    ("The folder and everything in it.", "Look for duplicates here again");

fn duplicates(ui: &mut Ui, state: &mut DesktopAppState, page: &mut SettingsPageState) {
    let mut config = state.duplicate_config.clone();
    switch_row(
        ui,
        &mut config.background,
        "Look for duplicates once a day",
        Some("In the folders you chose above, while the app is open and has nothing else to do. The Duplicates page also has a button."),
    );
    note(ui, Tone::Secure, "Files on this device are never compared or deleted.");
    ui.add_space(SPACE_XS);
    number_row(
        ui,
        "Pictures a folder needs to take part",
        &mut config.min_images,
        2..=DuplicateConfig::SLIDER_IMAGES,
        DuplicateConfig::MAX_IMAGES,
        "Only very large folders take part.",
    );
    number_row(
        ui,
        "Percent of the pictures that have to match",
        &mut config.min_percent,
        DuplicateConfig::MIN_PERCENT..=100,
        100,
        "",
    );
    help_text(ui, "Counted in the smaller one of the two folders. Subfolders count on their own.");
    ui.add_space(SPACE_XS);
    section_title(ui, "Left out", None);
    let form = (&mut page.left_out_remote, &mut page.left_out_path);
    places(ui, state, "left_out", LEFT_OUT_PLACES, form, &mut config.excluded);

    let kept = state.duplicates.view().kept;
    if kept > 0 {
        ui.add_space(SPACE_XS);
        let label = format!("List folders again that you kept ({kept})");
        if Btn::tonal(label).icon(icons::UNDO).show(ui).clicked() {
            state.duplicates.list_kept_again();
        }
    }
    if config != state.duplicate_config {
        state.set_duplicate_config(config);
    }
}

fn places(
    ui: &mut Ui,
    state: &DesktopAppState,
    salt: &str,
    (help, remove_tip): PlaceTexts,
    (new_remote, new_path): (&mut String, &mut String),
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
            (salt, "place", i),
            CONTROL_H,
            80.0,
            |ui| {
                let (icon, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                paint_icon(ui, icon.center(), icons::FOLDER, FONT_ICON, p.icon_folder);
                let label = format!("{}:/{}", place.remote, place.path);
                elided_label(ui, &label, regular(FONT_BODY), p.text_primary);
            },
            |ui| icon_button(ui, icons::CLOSE, remove_tip).clicked(),
        );
        if remove {
            removed = Some(i);
        }
    }
    if let Some(i) = removed {
        locations.remove(i);
    }

    if !online.contains(&new_remote.as_str()) {
        *new_remote = online[0].to_string();
    }
    field(ui, "Add a folder", Some(help), None, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = SPACE_SM;
            let chosen = new_remote.clone();
            select(ui, (salt, "place_remote"), &chosen, 170.0, |ui| {
                for name in &online {
                    if MenuItem::choice(chosen == *name, *name).show(ui).clicked() {
                        *new_remote = name.to_string();
                    }
                }
            });
            let place = CacheLocation::new(new_remote, new_path);
            let can_add = !place.path.is_empty() && !locations.contains(&place);
            let add = std::cell::Cell::new(false);
            split_row(
                ui,
                (salt, "place_path"),
                CONTROL_H,
                120.0,
                |ui| {
                    let edit = TextInput::new(new_path).hint("Pictures/2025").show(ui);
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
                new_path.clear();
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
}

fn grid(ui: &mut Ui, state: &mut DesktopAppState, page: &mut SettingsPageState) {
    let now = state.grid_tag().to_string();
    let mut tags = vec![FAVORITE.to_string(), now.clone()];
    tags.extend(state.tags_to_filter_by(true));
    let mut seen = std::collections::HashSet::new();
    tags.retain(|tag| seen.insert(tag.to_lowercase()));
    let name = |tag: &str| if same_tag(tag, FAVORITE) { "Favorite".to_string() } else { tag.to_string() };

    let help = "A click on the button of a tile adds this tag or removes it. In the list, the star is always for favorites.";
    let problem = page.grid_tag.as_ref().filter(|typed| !typed.trim().is_empty()).and_then(|typed| clean_tag(typed).err());
    field(ui, "Tag for the button on tiles", Some(help), problem, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = SPACE_SM;
            let shown = if page.grid_tag.is_some() { "Another tag…".to_string() } else { name(&now) };
            select(ui, "grid_tag", &shown, 200.0, |ui| {
                for tag in &tags {
                    let chosen = page.grid_tag.is_none() && same_tag(tag, &now);
                    if MenuItem::choice(chosen, name(tag)).show(ui).clicked() {
                        page.grid_tag = None;
                        state.set_grid_tag(tag);
                    }
                }
                menu_separator(ui);
                if MenuItem::new(icons::EDIT, "Another tag…").show(ui).clicked() {
                    page.grid_tag = Some(String::new());
                }
            });
            let Some(typed) = &mut page.grid_tag else { return };
            let can_use = clean_tag(typed).is_ok();
            let (entered, clicked) = split_row(
                ui,
                "typed_grid_tag",
                CONTROL_H,
                90.0,
                |ui| {
                    let edit = TextInput::new(typed).hint("Name of the tag").show(ui);
                    edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
                },
                |ui| ui.add_enabled(can_use, Btn::tonal("Use")).clicked(),
            );
            if (entered || clicked) && can_use {
                state.set_grid_tag(typed);
                page.grid_tag = None;
            }
        });
    });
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

