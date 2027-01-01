//! The built-in video player: the picture, the controls over it, and the gestures on it. Volume
//! is left to the system.

use crate::helpers::{format_bytes, format_clock};
use crate::models::OpenStrategy;
use crate::state::{DesktopAppState, OpenVideo};
use crate::theme::{medium, regular, with_alpha, ThemePalette, FONT_ROW_TITLE, FONT_SMALL, GUTTER, SPACE_MD, SPACE_SM};
use crate::ui::icons;
use crate::ui::tags::bar_star;
use crate::ui::widgets::{
    copy_switch, empty_state, icon_button, paint_icon, split_row, two_line_label, use_media_style, Btn,
};
use crate::video_player::VideoPlayer;
use egui::{
    pos2, vec2, Align, Color32, CursorIcon, Id, Key, Layout, Rect, Response, Sense, TextureHandle,
    TextureOptions, Ui, UiBuilder, Vec2,
};
use std::time::{Duration, Instant};

const TOP_H: f32 = 56.0;
const BOTTOM_H: f32 = 84.0;
const SKIP: f64 = 10.0;
/// The controls disappear when the pointer has not moved for this long.
const HIDE_AFTER: Duration = Duration::from_millis(2500);
const NOTE_FOR: Duration = Duration::from_millis(700);
/// Seconds a drag over the whole width moves, in videos that are longer than this.
const DRAG_SECS: f64 = 180.0;

/// What the interface remembers while a video is open.
#[derive(Default)]
pub struct VideoScreen {
    texture: Option<TextureHandle>,
    /// The video and the copy of it that are shown.
    source: Option<(String, String)>,
    last_moved: Option<Instant>,
    /// Position a drag on the picture or on the bar would go to, and where it began.
    scrub: Option<(f64, f64)>,
    note: Option<(Instant, &'static str, String)>,
    /// Decode again in the right size after the window has changed.
    resized: Option<Instant>,
}

impl VideoScreen {
    fn note(&mut self, icon: &'static str, text: impl Into<String>) {
        self.note = Some((Instant::now(), icon, text.into()));
    }

    fn skip(&mut self, player: &mut VideoPlayer, seconds: f64) {
        player.skip(seconds);
        let (icon, sign) = if seconds < 0.0 { (icons::SKIP_BACK, "-") } else { (icons::SKIP_AHEAD, "+") };
        self.note(icon, format!("{sign}{} s", seconds.abs()));
    }
}

/// What a click asked for that needs the whole state.
enum Action {
    Close,
    OpenExternally,
    ShowCopy(bool),
    FullScreen,
    Retry,
    Favorite,
    Tags,
}

pub fn render_video_player(
    ctx: &egui::Context,
    state: &mut DesktopAppState,
    screen: &mut VideoScreen,
) {
    let prefers_copy = state.media_cache_config.prefers_copy(true);
    let is_favorite = state.video.as_ref().is_some_and(|video| state.is_favorite(&video.entry));
    // The window for tags has the keys while it is open.
    let has_keys = state.tag_dialog.is_none();
    let Some(video) = &mut state.video else {
        *screen = VideoScreen::default();
        return;
    };
    let source = (video.entry.path.clone(), video.source().path.clone());
    if screen.source.as_ref() != Some(&source) {
        // The last picture stays until the first one of the other copy is there.
        let same = screen.source.as_ref().is_some_and(|(entry, _)| *entry == source.0);
        *screen = VideoScreen {
            texture: screen.texture.take().filter(|_| same),
            source: Some(source),
            last_moved: Some(Instant::now()),
            ..Default::default()
        };
    }

    let mut action = None;
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(ThemePalette::DARK.media_bg).inner_margin(0.0))
        .show(ctx, |ui| {
            use_media_style(ui);
            action = render(ui, video, screen, prefers_copy, is_favorite, has_keys);
        });

    match action {
        Some(Action::Favorite) => {
            if let Some(entry) = state.video.as_ref().map(|video| video.entry.clone()) {
                state.toggle_favorite(&entry);
            }
        }
        Some(Action::Tags) => {
            if let Some(entry) = state.video.as_ref().map(|video| video.entry.clone()) {
                state.open_tag_dialog(vec![entry]);
            }
        }
        Some(Action::Close) => state.close_video_player(),
        Some(Action::ShowCopy(small)) => state.switch_video_copy(small),
        Some(Action::FullScreen) => {
            if let Some(video) = &mut state.video {
                video.full_screen = !video.full_screen;
                screen.resized = Some(Instant::now());
            }
        }
        Some(Action::Retry) => match state.video.as_mut().and_then(|v| v.player.as_mut()) {
            Some(player) => player.retry(),
            None => state.load_video(),
        },
        Some(Action::OpenExternally) => {
            if let Some(video) = &state.video {
                let (entry, original) = (video.entry.clone(), !video.show_copy);
                state.close_video_player();
                state.open_file(entry, Some(OpenStrategy::HttpStream), false, original);
            }
        }
        None => {}
    }
}

fn render(
    ui: &mut Ui,
    video: &mut OpenVideo,
    screen: &mut VideoScreen,
    prefers_copy: bool,
    is_favorite: bool,
    has_keys: bool,
) -> Option<Action> {
    let ctx = ui.ctx().clone();
    let full = ui.max_rect();
    let mut action = if has_keys { handle_keys(&ctx, video, screen) } else { None };

    if let Some(player) = &mut video.player {
        let scale = ctx.pixels_per_point();
        let settled = screen.resized.is_some_and(|at| at.elapsed() > Duration::from_millis(500));
        player.set_view([full.width() * scale, full.height() * scale], settled);
        if settled {
            screen.resized = None;
        }
        if let Some(image) = player.tick() {
            match &mut screen.texture {
                Some(texture) => texture.set(image, TextureOptions::LINEAR),
                None => screen.texture = Some(ctx.load_texture("video", image, TextureOptions::LINEAR)),
            }
        }
        if let Some(wait) = player.next_tick() {
            ctx.request_repaint_after(wait);
        }
    }

    let surface = ui.interact(full, Id::new("video_surface"), Sense::click_and_drag());
    if let Some(texture) = &screen.texture {
        let size = texture.size_vec2();
        let fit = size * (full.width() / size.x).min(full.height() / size.y);
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        ui.painter().image(
            texture.id(),
            Rect::from_center_size(full.center(), fit),
            uv,
            Color32::WHITE,
        );
    }

    let error = video
        .error
        .clone()
        .or_else(|| video.player.as_ref()?.error().map(str::to_string));
    if let Some(error) = &error {
        ui.painter().rect_filled(full, 0.0, with_alpha(ThemePalette::DARK.media_bg, 0.8));
        let mut area = ui.new_child(UiBuilder::new().max_rect(full.shrink2(vec2(0.0, TOP_H))));
        let choice = empty_state(&mut area, icons::FILE_VIDEO, "This video can't be played", error, |ui| {
            ui.spacing_mut().item_spacing.x = SPACE_SM;
            let again = Btn::tonal("Try again").icon(icons::REFRESH).show(ui).clicked();
            let other = Btn::tonal("Open in another app").icon(icons::OPEN).show(ui).clicked();
            (again, other)
        });
        match choice {
            (true, _) => action = Some(Action::Retry),
            (_, true) => action = Some(Action::OpenExternally),
            _ => {}
        }
    } else if let Some(player) = &mut video.player {
        if handle_gestures(&ctx, &surface, full, player, screen) {
            action = Some(Action::FullScreen);
        }
    }

    let loading = error.is_none() && video.player.as_ref().is_none_or(VideoPlayer::is_loading);
    let p = ThemePalette::DARK;
    if let Some((_, target)) = screen.scrub {
        let from = video.player.as_ref().map_or(0.0, VideoPlayer::position);
        let sign = if target < from { "-" } else { "+" };
        let text = format!("{}  ({sign}{})", format_clock(target), format_clock((target - from).abs()));
        paint_note(ui, full, None, &text);
    } else if let Some((at, icon, text)) = &screen.note {
        if at.elapsed() < NOTE_FOR {
            paint_note(ui, full, Some(icon), text);
            ctx.request_repaint_after(NOTE_FOR.saturating_sub(at.elapsed()));
        } else {
            screen.note = None;
        }
    } else if loading {
        let spinner = Rect::from_center_size(full.center(), Vec2::splat(36.0));
        ui.painter().circle_filled(full.center(), 30.0, p.media_scrim);
        ui.put(spinner, egui::Spinner::new().size(32.0).color(p.on_media));
    }

    // Controls
    if ctx.input(|i| i.pointer.delta() != Vec2::ZERO || i.pointer.any_down() || !i.keys_down.is_empty()) {
        screen.last_moved = Some(Instant::now());
    }
    let idle = screen.last_moved.map_or(HIDE_AFTER, |at| at.elapsed());
    let top = Rect::from_min_max(full.min, pos2(full.right(), full.top() + TOP_H));
    let bottom = Rect::from_min_max(pos2(full.left(), full.bottom() - BOTTOM_H), full.max);
    let pointer = ctx.input(|i| i.pointer.hover_pos());
    let on_controls = pointer.is_some_and(|at| top.contains(at) || bottom.contains(at));
    let playing = video.player.as_ref().is_some_and(|v| v.is_playing() && !v.is_loading());
    let visible = !playing || on_controls || screen.scrub.is_some() || idle < HIDE_AFTER;
    let opacity = ctx.animate_bool_with_time(Id::new("video_controls"), visible, 0.15);
    if visible {
        if playing {
            ctx.request_repaint_after(HIDE_AFTER.saturating_sub(idle));
        }
    } else {
        ctx.set_cursor_icon(CursorIcon::None);
    }
    if opacity > 0.0 {
        ui.scope(|ui| {
            ui.multiply_opacity(opacity);
            action = top_bar(ui, top, video, prefers_copy, is_favorite).or(action.take());
            if error.is_none() {
                action = bottom_bar(ui, bottom, video, screen).or(action.take());
            }
        });
    }
    action
}

fn handle_keys(ctx: &egui::Context, video: &mut OpenVideo, screen: &mut VideoScreen) -> Option<Action> {
    // A button that was reached with Tab takes the keys itself.
    let focused = ctx.memory(|m| m.focused().is_some());
    let pressed = |key: Key| ctx.input(|i| i.key_pressed(key) && !i.modifiers.any());
    if pressed(Key::Escape) {
        return Some(if video.full_screen { Action::FullScreen } else { Action::Close });
    }
    if pressed(Key::F) || pressed(Key::F11) {
        return Some(Action::FullScreen);
    }
    let player = video.player.as_mut().filter(|v| v.error().is_none())?;
    if focused {
        return None;
    }
    if pressed(Key::Space) || pressed(Key::K) {
        player.toggle();
        show_toggle(player, screen);
    }
    if pressed(Key::ArrowLeft) || pressed(Key::J) {
        screen.skip(player, -SKIP);
    }
    if pressed(Key::ArrowRight) || pressed(Key::L) {
        screen.skip(player, SKIP);
    }
    if pressed(Key::Home) {
        player.seek(0.0);
    }
    None
}

fn show_toggle(player: &VideoPlayer, screen: &mut VideoScreen) {
    if player.is_playing() {
        screen.note(icons::PLAY, "Play");
    } else {
        screen.note(icons::PAUSE, "Pause");
    }
}

/// Click: play or pause. Double click: skip at the sides, full screen in the middle. Drag to the
/// side: move through the video. Returns whether to switch full screen.
fn handle_gestures(
    ctx: &egui::Context,
    surface: &Response,
    full: Rect,
    player: &mut VideoPlayer,
    screen: &mut VideoScreen,
) -> bool {
    let mut full_screen = false;
    if surface.clicked() {
        // The second click of a double click takes the first one back.
        player.toggle();
        show_toggle(player, screen);
    }
    if surface.double_clicked() {
        let x = surface.interact_pointer_pos().map_or(0.5, |at| (at.x - full.left()) / full.width());
        match x {
            x if x < 0.3 => screen.skip(player, -SKIP),
            x if x > 0.7 => screen.skip(player, SKIP),
            _ => {
                screen.note = None;
                full_screen = true;
            }
        }
    }

    let duration = player.duration();
    if duration <= 0.0 {
        return full_screen;
    }
    if surface.drag_started() {
        screen.scrub = Some((player.position(), player.position()));
    }
    if surface.dragged() {
        if let Some((from, target)) = &mut screen.scrub {
            let moved = ctx
                .input(|i| Some(i.pointer.latest_pos()?.x - i.pointer.press_origin()?.x))
                .unwrap_or(0.0);
            let secs = f64::from(moved / full.width()) * duration.min(DRAG_SECS);
            *target = (*from + secs).clamp(0.0, duration);
        }
    }
    if surface.drag_stopped() {
        if let Some((_, target)) = screen.scrub.take() {
            player.seek(target);
        }
    }
    full_screen
}

/// A short message in the middle of the picture.
fn paint_note(ui: &Ui, full: Rect, icon: Option<&str>, text: &str) {
    let p = ThemePalette::DARK;
    let galley = ui.painter().layout_no_wrap(text.to_string(), medium(FONT_ROW_TITLE), p.on_media);
    let icon_w = if icon.is_some() { 26.0 } else { 0.0 };
    let size = vec2(galley.size().x + icon_w + 32.0, 40.0);
    let rect = Rect::from_center_size(full.center(), size);
    ui.painter().rect_filled(rect, 20.0, p.media_scrim);
    if let Some(icon) = icon {
        paint_icon(ui, pos2(rect.left() + 26.0, rect.center().y), icon, 18.0, p.on_media);
    }
    let at = pos2(rect.left() + 16.0 + icon_w, rect.center().y - galley.size().y * 0.5);
    ui.painter().galley(at, galley, p.on_media);
}

/// A bar over the picture. Clicks on it don't reach the picture.
fn bar(ui: &mut Ui, rect: Rect, id: &str) -> Ui {
    ui.interact(rect, Id::new(id), Sense::click_and_drag());
    ui.painter().rect_filled(rect, 0.0, ThemePalette::DARK.media_scrim);
    ui.new_child(
        UiBuilder::new()
            .max_rect(rect.shrink2(vec2(GUTTER, 0.0)))
            .layout(Layout::left_to_right(Align::Center))
            .id_salt(id),
    )
}

fn top_bar(ui: &mut Ui, rect: Rect, video: &OpenVideo, prefers_copy: bool, is_favorite: bool) -> Option<Action> {
    let source = video.source();
    let kind = if video.show_copy {
        "Small copy"
    } else if prefers_copy && video.copy.is_none() {
        "Original, no small copy"
    } else {
        "Original"
    };
    let mut info = kind.to_string();
    if source.size > 0 {
        info = format!("{info}, {}", format_bytes(source.size));
    }
    if let Some(media) = video.player.as_ref().and_then(VideoPlayer::info) {
        info = format!("{info}, {} × {}", media.width, media.height);
    }
    let mut bar_ui = bar(ui, rect, "video_top_bar");
    let (back, action) = split_row(
        &mut bar_ui,
        "video_bar",
        TOP_H,
        140.0,
        |ui| {
            ui.spacing_mut().item_spacing.x = SPACE_MD;
            let back = icon_button(ui, icons::BACK, "Back to the files (Esc)").clicked();
            two_line_label(ui, &video.entry.name, medium(FONT_ROW_TITLE), &info, regular(FONT_SMALL));
            back
        },
        |ui| {
            let mut action = None;
            if bar_star(ui, is_favorite).clicked() {
                action = Some(Action::Favorite);
            }
            if icon_button(ui, icons::TAG, "Tags of this video").clicked() {
                action = Some(Action::Tags);
            }
            let mut small = video.show_copy;
            if video.copy.is_some() && copy_switch(ui, &mut small) {
                action = Some(Action::ShowCopy(small));
            }
            if Btn::tonal("Open in another app").icon(icons::OPEN).show(ui).clicked() {
                action = Some(Action::OpenExternally);
            }
            action
        },
    );
    if back { Some(Action::Close) } else { action }
}

fn bottom_bar(
    ui: &mut Ui,
    rect: Rect,
    video: &mut OpenVideo,
    screen: &mut VideoScreen,
) -> Option<Action> {
    let p = ThemePalette::DARK;
    let mut bar_ui = bar(ui, rect, "video_bottom_bar");
    let line = Rect::from_min_size(
        pos2(rect.left() + GUTTER, rect.top() + 6.0),
        vec2(rect.width() - 2.0 * GUTTER, 24.0),
    );
    seek_bar(&bar_ui, line, video, screen);

    let row = Rect::from_min_max(pos2(line.left(), line.bottom() + 2.0), line.right_bottom() + vec2(0.0, 48.0));
    let mut row_ui = bar_ui.new_child(
        UiBuilder::new().max_rect(row).layout(Layout::left_to_right(Align::Center)),
    );
    let full_screen = video.full_screen;
    let ready = video.player.as_ref().is_some_and(|v| v.info().is_some());
    let position = screen.scrub.map(|(_, target)| target);
    let (_, action) = split_row(
        &mut row_ui,
        "video_controls",
        row.height(),
        200.0,
        |ui| {
            ui.spacing_mut().item_spacing.x = SPACE_SM;
            ui.add_enabled_ui(ready, |ui| {
                if icon_button(ui, icons::SKIP_BACK, "Back 10 seconds (Left arrow)").clicked() {
                    if let Some(player) = &mut video.player {
                        screen.skip(player, -SKIP);
                    }
                }
                let (icon, tip) = match &video.player {
                    Some(v) if v.has_ended() => (icons::REPLAY, "Play again (Space)"),
                    Some(v) if !v.is_playing() => (icons::PLAY, "Play (Space)"),
                    _ => (icons::PAUSE, "Pause (Space)"),
                };
                if icon_button(ui, icon, tip).clicked() {
                    if let Some(player) = &mut video.player {
                        player.toggle();
                    }
                }
                if icon_button(ui, icons::SKIP_AHEAD, "Ahead 10 seconds (Right arrow)").clicked() {
                    if let Some(player) = &mut video.player {
                        screen.skip(player, SKIP);
                    }
                }
            });
            let (now, duration) = video
                .player
                .as_ref()
                .map_or((0.0, 0.0), |v| (position.unwrap_or(v.position()), v.duration()));
            let mut time = format_clock(now);
            if duration > 0.0 {
                time = format!("{time} / {}", format_clock(duration));
            }
            ui.add_space(SPACE_SM);
            ui.label(egui::RichText::new(time).font(regular(FONT_SMALL)).color(p.on_media));
        },
        |ui| {
            let (icon, tip) = if full_screen {
                (icons::FULLSCREEN_EXIT, "Leave full screen (F)")
            } else {
                (icons::FULLSCREEN, "Full screen (F)")
            };
            icon_button(ui, icon, tip).clicked().then_some(Action::FullScreen)
        },
    );
    action
}

/// The time line: what was played, what is loaded, and the rest, each in its own colour.
fn seek_bar(ui: &Ui, rect: Rect, video: &mut OpenVideo, screen: &mut VideoScreen) {
    let p = ThemePalette::DARK;
    let (duration, mut position) =
        video.player.as_ref().map_or((0.0, 0.0), |v| (v.duration(), v.position()));
    let resp = ui.interact(rect, Id::new("video_seek"), Sense::click_and_drag());
    let time_at = |x: f32| f64::from(((x - rect.left()) / rect.width()).clamp(0.0, 1.0)) * duration;
    if duration > 0.0 {
        if let Some(at) = resp.interact_pointer_pos() {
            let from = screen.scrub.map_or(position, |(from, _)| from);
            screen.scrub = Some((from, time_at(at.x)));
        }
        if resp.clicked() || resp.drag_stopped() {
            if let (Some((_, target)), Some(player)) = (screen.scrub.take(), &mut video.player) {
                player.seek(target);
                position = target;
            }
        }
        if let Some((_, target)) = screen.scrub {
            position = target;
        }
    }

    let active = resp.hovered() || resp.dragged() || resp.has_focus();
    let half = if active { 3.0 } else { 2.0 };
    let y = rect.center().y;
    let part = |from: f64, to: f64, color: Color32| {
        let x = |f: f64| rect.left() + rect.width() * f.clamp(0.0, 1.0) as f32;
        let part = Rect::from_min_max(pos2(x(from), y - half), pos2(x(to), y + half));
        ui.painter().rect_filled(part, half, color);
    };
    part(0.0, 1.0, with_alpha(p.on_media, 0.22));
    if video.size > 0 {
        for [from, to] in &video.loaded {
            let size = video.size as f64;
            part(*from as f64 / size, *to as f64 / size, with_alpha(p.on_media, 0.55));
        }
    }
    if duration > 0.0 {
        part(0.0, position / duration, p.accent_primary);
        let x = rect.left() + rect.width() * (position / duration).clamp(0.0, 1.0) as f32;
        ui.painter().circle_filled(pos2(x, y), if active { 8.0 } else { 6.0 }, p.accent_primary);
    }
    let label = format!("Position {} of {}", format_clock(position), format_clock(duration));
    resp.widget_info(|| egui::WidgetInfo::slider(true, position, label.clone()));
    if duration > 0.0 {
        if let Some(at) = resp.hover_pos().filter(|_| !resp.dragged()) {
            let text = format_clock(time_at(at.x));
            let galley = ui.painter().layout_no_wrap(text, regular(FONT_SMALL), p.on_media);
            let size = galley.size() + vec2(16.0, 8.0);
            let x = at.x.clamp(rect.left() + size.x * 0.5, rect.right() - size.x * 0.5);
            let tip = Rect::from_center_size(pos2(x, rect.top() - 6.0 - size.y * 0.5), size);
            ui.painter().rect_filled(tip, 6.0, p.media_scrim);
            ui.painter().galley(tip.min + vec2(8.0, 4.0), galley, p.on_media);
        }
    }
}
