//! Shared component kit. Every screen and dialog is assembled from these pieces so that heights,
//! gutters, colours and truncation behave the same everywhere.
//!
//! Conventions
//! * Widgets read their colours from the active style, so no palette has to be passed in.
//! * Controls are [`CONTROL_H`] high ([`CONTROL_H_SM`] with `.small()`).
//! * Anything that shows user data is one line with an ellipsis and the full text on hover.
//! * "Fill" widgets take `ui.available_width()`; put them in a column or a [`split_row`] to limit
//!   them.

use crate::theme::{
    medium, regular, semibold, with_alpha, ThemePalette, CONTROL_H, CONTROL_H_SM, FONT_BADGE,
    FONT_BODY, FONT_BUTTON, FONT_DIALOG_TITLE, FONT_HEADER, FONT_HEADER_SUB, FONT_ICON,
    FONT_SECTION, FONT_SMALL, GUTTER, RADIUS_CARD, RADIUS_CONTROL, RADIUS_DIALOG, SPACE_LG,
    SPACE_MD, SPACE_SM, SPACE_XL, SPACE_XS,
};
use crate::ui::icons;
use egui::menu::{BarState, MenuRoot};
use egui::{
    pos2, vec2, Align, Align2, Color32, Context, CornerRadius, FontId, Frame, Galley, Id,
    InnerResponse, Layout, Margin, Rect, Response, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2,
    Widget, WidgetInfo, WidgetType,
};
use std::borrow::Cow;
use std::hash::Hash;
use std::sync::Arc;

// ---------------------------------------------------------------------------------------------
// Text
// ---------------------------------------------------------------------------------------------

/// Lays out `text` on one line of at most `max_width`, ending in an ellipsis when it doesn't fit.
/// `galley.elided` tells whether it was shortened.
pub fn elided_galley(
    painter: &egui::Painter,
    text: &str,
    font: FontId,
    color: Color32,
    max_width: f32,
) -> Arc<Galley> {
    let mut job = egui::text::LayoutJob::single_section(
        text.replace(['\n', '\r'], " "),
        egui::text::TextFormat {
            font_id: font,
            color,
            ..Default::default()
        },
    );
    job.wrap = egui::text::TextWrapping {
        // Rounded up: a natural width of 80.3 must not be cut at 80.
        max_width: max_width.max(8.0).ceil(),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    painter.layout_job(job)
}

/// Paints one elided line inside `rect`, vertically centred and aligned to `align` horizontally.
/// Returns whether the text was shortened, so callers can add a tooltip.
pub fn paint_text(
    ui: &Ui,
    rect: Rect,
    text: &str,
    font: FontId,
    color: Color32,
    align: Align,
) -> bool {
    let galley = elided_galley(ui.painter(), text, font, color, rect.width());
    let x = match align {
        Align::Min => rect.left(),
        Align::Center => rect.center().x - galley.size().x * 0.5,
        Align::Max => rect.right() - galley.size().x,
    };
    let elided = galley.elided;
    let pos = pos2(x, rect.center().y - galley.size().y * 0.5);
    ui.painter().galley(pos, galley, color);
    elided
}

/// Paints an icon centred on `center`.
pub fn paint_icon(ui: &Ui, center: egui::Pos2, icon: &str, size: f32, color: Color32) {
    ui.painter()
        .text(center, Align2::CENTER_CENTER, icon, regular(size), color);
}

/// One line of text that shortens to the available width and shows the full text on hover.
/// Use for every name, path, remote or error that comes from data.
pub fn elided_label(ui: &mut Ui, text: &str, font: FontId, color: Color32) -> Response {
    let galley = elided_galley(ui.painter(), text, font, color, ui.available_width());
    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, text));
    let elided = galley.elided;
    ui.painter().galley(rect.min, galley, color);
    if elided {
        response.on_hover_text(text)
    } else {
        response
    }
}

/// Wrapping secondary text.
pub fn help_text(ui: &mut Ui, text: &str) -> Response {
    let p = ThemePalette::of(ui);
    ui.add(
        egui::Label::new(egui::RichText::new(text).size(FONT_SMALL).color(p.text_muted)).wrap(),
    )
}

/// Title over a subtitle, both elided, as one block that centres correctly next to controls.
/// Fills the available width.
pub fn two_line_label(
    ui: &mut Ui,
    title: &str,
    title_font: FontId,
    subtitle: &str,
    subtitle_font: FontId,
) -> Response {
    let p = ThemePalette::of(ui);
    let w = ui.available_width();
    let title_g = elided_galley(ui.painter(), title, title_font, p.text_primary, w);
    let sub_g = (!subtitle.is_empty())
        .then(|| elided_galley(ui.painter(), subtitle, subtitle_font, p.text_muted, w));
    let gap = 2.0;
    let h = title_g.size().y + sub_g.as_ref().map_or(0.0, |g| g.size().y + gap);
    let (rect, response) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let mut hover = Vec::new();
    if title_g.elided {
        hover.push(title);
    }
    let sub_y = rect.top() + title_g.size().y + gap;
    ui.painter().galley(rect.min, title_g, p.text_primary);
    if let Some(g) = sub_g {
        if g.elided {
            hover.push(subtitle);
        }
        ui.painter()
            .galley(pos2(rect.left(), sub_y), g, p.text_muted);
    }
    if hover.is_empty() {
        response
    } else {
        response.on_hover_text(hover.join("\n"))
    }
}

// ---------------------------------------------------------------------------------------------
// Tones
// ---------------------------------------------------------------------------------------------

/// Meaning of a badge, banner, note or progress bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Neutral,
    /// In progress, selected, informative.
    Info,
    /// Encryption, vault, success.
    Secure,
    Warn,
    Danger,
}

impl Tone {
    /// Text and icon colour.
    pub fn color(self, p: &ThemePalette) -> Color32 {
        match self {
            Self::Neutral => p.text_muted,
            Self::Info => p.accent_primary,
            Self::Secure => p.accent_teal,
            Self::Warn => p.accent_amber,
            Self::Danger => p.accent_danger,
        }
    }

    /// Soft background.
    pub fn fill(self, p: &ThemePalette) -> Color32 {
        match self {
            Self::Neutral => p.bg_surface_alt,
            Self::Info => p.selection_bg,
            Self::Secure => p.teal_banner_bg,
            Self::Warn => p.amber_banner_bg,
            Self::Danger => p.danger_banner_bg,
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Neutral | Self::Info => icons::INFO,
            Self::Secure => icons::SUCCESS,
            Self::Warn => icons::WARNING,
            Self::Danger => icons::ERROR,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Buttons
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BtnKind {
    /// Filled accent. At most one per view or dialog.
    Primary,
    /// Soft fill. The default for everything else.
    Tonal,
    /// No fill until hovered. Toolbars, rows, cancel.
    Ghost,
    /// Destructive action that still asks for confirmation.
    Danger,
    /// The confirming button of a destructive dialog.
    DangerFilled,
    /// The confirming button of an encryption dialog.
    SecureFilled,
}

/// Button with an optional leading icon. Build it, then `ui.add(btn)`, `btn.show(ui)`,
/// `ui.add_enabled(cond, btn)`, or `btn.menu(ui, |ui| …)` to open a popup menu.
#[must_use = "add it to a Ui"]
pub struct Btn<'a> {
    kind: BtnKind,
    label: Cow<'a, str>,
    icon: Option<&'a str>,
    tooltip: Option<Cow<'a, str>>,
    small: bool,
    active: bool,
    caret: bool,
    fill_width: bool,
    icon_color: Option<Color32>,
}

impl<'a> Btn<'a> {
    pub fn new(kind: BtnKind, label: impl Into<Cow<'a, str>>) -> Self {
        Self {
            kind,
            label: label.into(),
            icon: None,
            tooltip: None,
            small: false,
            active: false,
            caret: false,
            fill_width: false,
            icon_color: None,
        }
    }
    pub fn primary(label: impl Into<Cow<'a, str>>) -> Self {
        Self::new(BtnKind::Primary, label)
    }
    pub fn tonal(label: impl Into<Cow<'a, str>>) -> Self {
        Self::new(BtnKind::Tonal, label)
    }
    pub fn ghost(label: impl Into<Cow<'a, str>>) -> Self {
        Self::new(BtnKind::Ghost, label)
    }
    pub fn danger(label: impl Into<Cow<'a, str>>) -> Self {
        Self::new(BtnKind::Danger, label)
    }
    pub fn danger_filled(label: impl Into<Cow<'a, str>>) -> Self {
        Self::new(BtnKind::DangerFilled, label)
    }
    pub fn secure_filled(label: impl Into<Cow<'a, str>>) -> Self {
        Self::new(BtnKind::SecureFilled, label)
    }
    /// Square button showing only `icon`; the tooltip says what it does.
    pub fn icon_only(kind: BtnKind, icon: &'a str, tooltip: impl Into<Cow<'a, str>>) -> Self {
        Self::new(kind, "").icon(icon).tooltip(tooltip)
    }
    pub fn icon(mut self, icon: &'a str) -> Self {
        self.icon = Some(icon);
        self
    }
    pub fn icon_color(mut self, color: Color32) -> Self {
        self.icon_color = Some(color);
        self
    }
    pub fn tooltip(mut self, text: impl Into<Cow<'a, str>>) -> Self {
        self.tooltip = Some(text.into());
        self
    }
    /// Compact height, for rows, cards and banners.
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }
    /// Shows the button as switched on (soft accent).
    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }
    /// Adds a trailing down caret (set automatically by [`Btn::menu`] on labelled buttons).
    pub fn caret(mut self) -> Self {
        self.caret = true;
        self
    }
    /// Takes the whole available width.
    pub fn fill_width(mut self) -> Self {
        self.fill_width = true;
        self
    }

    pub fn show(self, ui: &mut Ui) -> Response {
        let mut this = self;
        let tooltip = this.tooltip.take();
        let response = this.show_impl(ui, false);
        match tooltip {
            Some(t) if !t.is_empty() => response.on_hover_text(t.as_ref()),
            _ => response,
        }
    }

    /// Opens a popup menu on click. Fill it with [`MenuItem`]s and call `ui.close_menu()` when one
    /// is clicked. `inner` is `None` while the menu is closed.
    pub fn menu<R>(
        self,
        ui: &mut Ui,
        add_contents: impl FnOnce(&mut Ui) -> R,
    ) -> InnerResponse<Option<R>> {
        let mut this = self;
        let tooltip = this.tooltip.take();
        if !this.label.is_empty() {
            this.caret = true;
        }
        // One state per button, so opening one menu never affects another.
        let open_id = ui.next_auto_id().with("btn-menu");
        let mut bar = BarState::load(ui.ctx(), open_id);
        let is_open = bar.is_some();
        let mut response = this.show_impl(ui, is_open);
        MenuRoot::stationary_click_interaction(&response, &mut bar);
        let size_id = open_id.with("size");
        if let Some(root) = bar.as_ref() {
            // A menu that would touch the window edge lines up with the right end of its button.
            let size = ui.data(|d| d.get_temp::<Vec2>(size_id)).unwrap_or(Vec2::ZERO);
            let screen = ui.ctx().screen_rect().shrink(SPACE_SM);
            let mut menu = root.menu_state.write();
            let mut pos = menu.rect.min;
            if pos.x + size.x > screen.right() {
                pos.x = response.rect.right().min(screen.right()) - size.x;
            }
            pos.y = pos.y.min(screen.bottom() - size.y);
            menu.rect = Rect::from_min_size(pos.max(screen.min), size);
        }
        // egui only hands back the contents' result when the menu closes.
        let mut inner = None;
        bar.show(&response, |ui| {
            menu_style(ui);
            inner = Some(add_contents(ui));
        });
        if let Some(root) = bar.as_ref() {
            let size = root.menu_state.read().rect.size();
            ui.data_mut(|d| d.insert_temp(size_id, size));
        }
        bar.store(ui.ctx(), open_id);
        if !is_open {
            if let Some(t) = tooltip {
                response = response.on_hover_text(t.as_ref());
            }
        }
        InnerResponse::new(inner, response)
    }

    fn show_impl(self, ui: &mut Ui, open: bool) -> Response {
        let p = ThemePalette::of(ui);
        let h = if self.small { CONTROL_H_SM } else { CONTROL_H };
        let font_size = if self.small { 13.0 } else { FONT_BUTTON };
        let icon_size = if self.small { 15.0 } else { FONT_ICON };
        let icon_only = self.label.is_empty() && self.icon.is_some();

        let (fill, hover, text) = match self.kind {
            _ if self.active => (p.selection_bg, p.hover, p.accent_primary),
            BtnKind::Primary => (
                p.accent_primary_btn,
                mix(p.accent_primary_btn, p.on_accent, 0.12),
                p.on_accent,
            ),
            BtnKind::DangerFilled => (
                p.accent_danger_btn,
                mix(p.accent_danger_btn, p.on_accent, 0.12),
                p.on_accent,
            ),
            BtnKind::SecureFilled => (
                p.accent_teal_btn,
                mix(p.accent_teal_btn, p.on_accent, 0.12),
                p.on_accent,
            ),
            BtnKind::Tonal => (p.bg_surface_alt, p.hover, p.text_primary),
            BtnKind::Ghost => (Color32::TRANSPARENT, p.hover, p.text_primary),
            BtnKind::Danger => (p.bg_surface_alt, p.danger_banner_bg, p.accent_danger),
        };
        let icon_color = self.icon_color.unwrap_or(match self.kind {
            _ if self.active => p.accent_primary,
            BtnKind::Tonal | BtnKind::Ghost => p.text_muted,
            _ => text,
        });

        let pad = if self.small { 10.0 } else { SPACE_MD };
        let gap = 6.0;
        let icon_w = if self.icon.is_some() { icon_size + gap } else { 0.0 };
        let caret_w = if self.caret { 12.0 + gap } else { 0.0 };
        let natural =
            elided_galley(ui.painter(), &self.label, medium(font_size), text, f32::INFINITY);
        let mut width = if icon_only {
            h
        } else {
            pad * 2.0 + icon_w + natural.size().x.ceil() + caret_w
        };
        // Shorten instead of running past the edge, except where the layout can wrap the button.
        let mut galley = natural;
        if !icon_only && !ui.layout().main_wrap() {
            let avail = ui.available_width();
            if width > avail && avail > 48.0 {
                let text_w = avail - (width - galley.size().x.ceil());
                galley =
                    elided_galley(ui.painter(), &self.label, medium(font_size), text, text_w);
                width = avail;
            }
        }
        if self.fill_width {
            width = width.max(ui.available_width());
        }

        let (rect, mut response) = ui.allocate_exact_size(vec2(width, h), Sense::click());
        let enabled = ui.is_enabled();
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, &*self.label));
        if ui.is_rect_visible(rect) {
            let bg = if response.is_pointer_button_down_on() {
                mix(hover, p.bg_base, 0.18)
            } else if response.hovered() || open {
                hover
            } else {
                fill
            };
            ui.painter().rect_filled(rect, RADIUS_CONTROL, bg);
            focus_ring(ui, &response, rect, RADIUS_CONTROL, &p);
            if icon_only {
                let color = if (response.hovered() || open) && self.kind == BtnKind::Ghost {
                    self.icon_color.unwrap_or(p.text_primary)
                } else {
                    icon_color
                };
                paint_icon(ui, rect.center(), self.icon.unwrap_or(""), icon_size, color);
            } else {
                let content = icon_w + galley.size().x + caret_w;
                let mut x = rect.left() + ((rect.width() - content) * 0.5).max(pad);
                let cy = rect.center().y;
                if let Some(icon) = self.icon {
                    paint_icon(ui, pos2(x + icon_size * 0.5, cy), icon, icon_size, icon_color);
                    x += icon_w;
                }
                let text_w = galley.size().x;
                let pos = pos2(x, cy - galley.size().y * 0.5);
                let elided = galley.elided;
                ui.painter().galley(pos, galley, text);
                if self.caret {
                    let cx = x + text_w + gap + 6.0;
                    paint_icon(ui, pos2(cx, cy), icons::CARET_DOWN, 12.0, icon_color);
                }
                if elided {
                    response = response.on_hover_text(self.label.as_ref());
                }
            }
        }
        response
    }
}

impl Widget for Btn<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        self.show(ui)
    }
}

/// Ghost icon button, [`CONTROL_H`] square.
pub fn icon_button(ui: &mut Ui, icon: &str, tooltip: &str) -> Response {
    Btn::icon_only(BtnKind::Ghost, icon, tooltip).show(ui)
}

/// Ghost icon button for rows and inputs, [`CONTROL_H_SM`] square.
pub fn icon_button_small(ui: &mut Ui, icon: &str, tooltip: &str) -> Response {
    Btn::icon_only(BtnKind::Ghost, icon, tooltip).small().show(ui)
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    if a == Color32::TRANSPARENT {
        return a;
    }
    a.lerp_to_gamma(b, t)
}

fn focus_ring(ui: &Ui, response: &Response, rect: Rect, radius: CornerRadius, p: &ThemePalette) {
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            radius,
            Stroke::new(1.5_f32, p.accent_primary),
            StrokeKind::Outside,
        );
    }
}

// ---------------------------------------------------------------------------------------------
// Menus
// ---------------------------------------------------------------------------------------------

/// Spacing for popup menus. [`Btn::menu`] applies it; call it first inside
/// `response.context_menu(|ui| …)`.
pub fn menu_style(ui: &mut Ui) {
    ui.spacing_mut().item_spacing.y = 2.0;
    ui.set_min_width(212.0);
}

/// Thin divider between groups of menu items.
pub fn menu_separator(ui: &mut Ui) {
    let p = ThemePalette::of(ui);
    let w = if ui.is_sizing_pass() { 0.0 } else { ui.available_width() };
    let (rect, _) = ui.allocate_exact_size(vec2(w, 7.0), Sense::hover());
    ui.painter().hline(
        rect.x_range(),
        rect.center().y.round() + 0.5,
        Stroke::new(1.0_f32, p.border_subtle),
    );
}

/// Full-width menu row: icon, label, optional shortcut hint or check mark.
#[must_use = "add it to a Ui"]
pub struct MenuItem<'a> {
    icon: Option<&'a str>,
    label: Cow<'a, str>,
    shortcut: Option<&'a str>,
    selected: bool,
    danger: bool,
}

impl<'a> MenuItem<'a> {
    pub fn new(icon: &'a str, label: impl Into<Cow<'a, str>>) -> Self {
        Self {
            icon: Some(icon),
            label: label.into(),
            shortcut: None,
            selected: false,
            danger: false,
        }
    }
    /// One of several choices: the chosen one is accented and ticked.
    pub fn choice(selected: bool, label: impl Into<Cow<'a, str>>) -> Self {
        Self {
            icon: None,
            label: label.into(),
            shortcut: None,
            selected,
            danger: false,
        }
    }
    pub fn icon(mut self, icon: &'a str) -> Self {
        self.icon = Some(icon);
        self
    }
    /// Key hint, right-aligned and dimmed.
    pub fn shortcut(mut self, keys: &'a str) -> Self {
        self.shortcut = Some(keys);
        self
    }
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
    /// Destructive entry.
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
    pub fn show(self, ui: &mut Ui) -> Response {
        let p = ThemePalette::of(ui);
        let text = if self.danger {
            p.accent_danger
        } else if self.selected {
            p.accent_primary
        } else {
            p.text_primary
        };
        let icon_color = if self.danger || self.selected { text } else { p.text_muted };
        let pad = 8.0;
        let icon_w = if self.icon.is_some() { FONT_ICON + 10.0 } else { 0.0 };
        let shortcut = self
            .shortcut
            .map(|s| elided_galley(ui.painter(), s, regular(12.0), p.text_faint, f32::INFINITY));
        let trail_w = shortcut.as_ref().map_or(0.0, |g| g.size().x + 24.0)
            + if self.selected { 24.0 } else { 0.0 };
        let font = if self.selected { medium(FONT_BUTTON) } else { regular(FONT_BUTTON) };
        let max_text = (ui.spacing().menu_width - pad * 2.0 - icon_w - trail_w).max(80.0);
        let galley = elided_galley(ui.painter(), &self.label, font, text, max_text);
        let natural = pad * 2.0 + icon_w + galley.size().x.ceil() + trail_w;
        let width = if ui.is_sizing_pass() {
            natural.max(ui.min_size().x)
        } else {
            natural.max(ui.available_width())
        };
        let (rect, response) = ui.allocate_exact_size(vec2(width, CONTROL_H), Sense::click());
        let enabled = ui.is_enabled();
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, &*self.label));
        if response.hovered() || response.has_focus() {
            let bg = if self.danger { p.danger_banner_bg } else { p.hover };
            ui.painter().rect_filled(rect, RADIUS_CONTROL, bg);
        }
        let cy = rect.center().y;
        let mut x = rect.left() + pad;
        if let Some(icon) = self.icon {
            paint_icon(ui, pos2(x + FONT_ICON * 0.5, cy), icon, FONT_ICON, icon_color);
            x += icon_w;
        }
        let elided = galley.elided;
        ui.painter()
            .galley(pos2(x, cy - galley.size().y * 0.5), galley, text);
        let mut right = rect.right() - pad;
        if self.selected {
            paint_icon(ui, pos2(right - 8.0, cy), icons::CHECK, 16.0, p.accent_primary);
            right -= 24.0;
        }
        if let Some(g) = shortcut {
            ui.painter().galley(
                pos2(right - g.size().x, cy - g.size().y * 0.5),
                g,
                p.text_faint,
            );
        }
        if elided {
            response.on_hover_text(self.label.as_ref())
        } else {
            response
        }
    }
}

impl Widget for MenuItem<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        self.show(ui)
    }
}

// ---------------------------------------------------------------------------------------------
// Rows and layout
// ---------------------------------------------------------------------------------------------

/// Flexible content on the left, controls aligned to the right edge. `left` gets exactly the
/// width that remains, so elided text and full-width inputs in it stop before the controls. When
/// less than `min_left` would remain, the controls move to their own line below and wrap there.
///
/// Both closures lay out left to right, vertically centred in `height`. Don't use widgets that
/// fill the available width in `right`. `salt` must be unique within `ui`.
pub fn split_row<L, R>(
    ui: &mut Ui,
    salt: impl Hash,
    height: f32,
    min_left: f32,
    left: impl FnOnce(&mut Ui) -> L,
    right: impl FnOnce(&mut Ui) -> R,
) -> (L, R) {
    let id = ui.make_persistent_id(("split_row", salt));
    let known: Option<f32> = ui.ctx().data(|d| d.get_temp(id));
    let avail = ui.available_width();
    let right_w = known.unwrap_or(0.0);
    let gap = if right_w > 0.0 { SPACE_MD } else { 0.0 };
    let row = Layout::left_to_right(Align::Center);

    let one_line = right_w <= 0.0 || avail - right_w - gap >= min_left;
    let left_w = if one_line { avail - right_w - gap } else { avail };
    let (rect, _) = ui.allocate_exact_size(vec2(avail, height), Sense::hover());

    let left_rect = Rect::from_min_size(rect.min, vec2(left_w.max(0.0), height));
    let mut left_ui = ui.new_child(UiBuilder::new().max_rect(left_rect).layout(row).id_salt("l"));
    let l = left(&mut left_ui);

    let (r, measured) = if one_line {
        // Unbounded to the right so that content which has grown reports its real width.
        let right_rect =
            Rect::from_min_size(pos2(rect.right() - right_w, rect.top()), vec2(1.0e4, height));
        let mut right_ui =
            ui.new_child(UiBuilder::new().max_rect(right_rect).layout(row).id_salt("r"));
        let r = right(&mut right_ui);
        (r, right_ui.min_rect().width())
    } else if right_w <= avail {
        let (line, _) = ui.allocate_exact_size(vec2(avail, CONTROL_H), Sense::hover());
        let line = Rect::from_min_size(line.min, vec2(1.0e4, CONTROL_H));
        let mut right_ui =
            ui.new_child(UiBuilder::new().max_rect(line).layout(row).id_salt("r"));
        let r = right(&mut right_ui);
        (r, right_ui.min_rect().width())
    } else {
        let resp = ui.horizontal_wrapped(right);
        let single = resp.response.rect.height() < CONTROL_H * 1.5;
        // A wrapped block hides its natural width: keep the last known one.
        let w = if single { resp.response.rect.width() } else { right_w };
        (resp.inner, w)
    };
    if known.is_none_or(|k| (k - measured).abs() > 0.5) {
        ui.ctx().data_mut(|d| d.insert_temp(id, measured));
        ui.ctx().request_discard("split_row measured its controls");
    }
    (l, r)
}

/// Page title, subtitle and right-aligned actions on the page gutter. Pass actions left to right,
/// the primary one last. They move below the title when the window is narrow.
pub fn page_header<R>(
    ui: &mut Ui,
    title: &str,
    subtitle: &str,
    actions: impl FnOnce(&mut Ui) -> R,
) -> R {
    Frame::new()
        .inner_margin(Margin {
            left: GUTTER as i8,
            right: GUTTER as i8,
            top: 16,
            bottom: 12,
        })
        .show(ui, |ui| {
            let h = if subtitle.is_empty() { CONTROL_H } else { 44.0 };
            split_row(
                ui,
                "page_header",
                h,
                200.0,
                |ui| {
                    two_line_label(
                        ui,
                        title,
                        semibold(FONT_HEADER),
                        subtitle,
                        regular(FONT_HEADER_SUB),
                    );
                },
                actions,
            )
            .1
        })
        .inner
}

/// Insets content by the page gutter. Put it inside a `ScrollArea`, not around it, so the scroll
/// bar stays at the window edge.
pub fn gutter<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> InnerResponse<R> {
    Frame::new()
        .inner_margin(Margin::symmetric(GUTTER as i8, 0))
        .show(ui, add)
}

/// Heading of a group inside a page or dialog, with an optional count.
pub fn section_title(ui: &mut Ui, text: &str, count: Option<usize>) -> Response {
    let p = ThemePalette::of(ui);
    ui.horizontal(|ui| {
        ui.spacing_mut().interact_size.y = 20.0;
        ui.spacing_mut().item_spacing.x = 6.0;
        elided_label(ui, text, semibold(FONT_SECTION), p.text_primary);
        if let Some(n) = count {
            elided_label(ui, &n.to_string(), regular(FONT_SECTION), p.text_muted);
        }
    })
    .response
}

/// Card surface that fills the available width.
pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> InnerResponse<R> {
    card_frame(ui).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        add(ui)
    })
}

/// The frame [`card`] uses, for custom layouts.
pub fn card_frame(ui: &Ui) -> Frame {
    let p = ThemePalette::of(ui);
    // White on near-white needs a hairline; in dark mode the tone alone separates the card.
    let stroke = if p.is_dark {
        Stroke::NONE
    } else {
        Stroke::new(1.0_f32, p.border_subtle)
    };
    Frame::new()
        .fill(p.bg_card)
        .stroke(stroke)
        .corner_radius(RADIUS_CARD)
        .inner_margin(Margin::same(SPACE_LG as i8))
}

/// Columns and column width for a grid of `count` equal cards at least `min_w` wide that spans
/// `avail`; a few cards stretch instead of leaving empty columns.
pub fn grid_columns(avail: f32, min_w: f32, gap: f32, count: usize) -> (usize, f32) {
    let fit = ((avail + gap) / (min_w + gap)).floor() as usize;
    let cols = fit.min(count).max(1);
    (cols, (avail - gap * (cols as f32 - 1.0)) / cols as f32)
}

/// Responsive grid of `count` equal cells, `height` high and at least `min_w` wide, spanning the
/// available width. `add` gets a top-down `Ui` of exactly the cell size.
pub fn card_grid(
    ui: &mut Ui,
    salt: impl Hash + Copy,
    count: usize,
    min_w: f32,
    height: f32,
    mut add: impl FnMut(&mut Ui, usize),
) {
    let gap = SPACE_MD;
    let avail = ui.available_width();
    let (cols, w) = grid_columns(avail, min_w, gap, count);
    let rows = count.div_ceil(cols);
    for row in 0..rows {
        let (rect, _) = ui.allocate_exact_size(vec2(avail, height), Sense::hover());
        for col in 0..cols {
            let i = row * cols + col;
            if i >= count {
                break;
            }
            let min = pos2(rect.left() + col as f32 * (w + gap), rect.top());
            let mut cell = ui.new_child(
                UiBuilder::new()
                    .max_rect(Rect::from_min_size(min, vec2(w, height)))
                    .layout(Layout::top_down(Align::Min))
                    .id_salt((salt, i)),
            );
            add(&mut cell, i);
        }
        if row + 1 < rows {
            ui.add_space(gap - ui.spacing().item_spacing.y);
        }
    }
}

/// Paints the background of a list row: selected, hovered or none.
pub fn paint_row_bg(ui: &Ui, rect: Rect, response: &Response, selected: bool) {
    let p = ThemePalette::of(ui);
    let fill = if selected {
        p.selection_bg
    } else if response.hovered() || response.contains_pointer() {
        with_alpha(p.hover, 0.55)
    } else {
        return;
    };
    ui.painter().rect_filled(rect, RADIUS_CONTROL, fill);
}

/// Full-width list row, `height` high, with hover and selected states. Content is laid out left
/// to right, vertically centred, 12 px in from both ends. Buttons inside keep working. Set
/// `ui.spacing_mut().item_spacing.y` to 0 to 2 before a list: the default gap is for form fields.
pub fn list_row<R>(
    ui: &mut Ui,
    height: f32,
    selected: bool,
    sense: Sense,
    add: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<R> {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), sense);
    paint_row_bg(ui, rect, &response, selected);
    let mut content = ui.new_child(
        UiBuilder::new()
            .max_rect(rect.shrink2(vec2(SPACE_MD, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    InnerResponse::new(add(&mut content), response)
}

/// Switches `ui` to the dark style in both modes, for controls that float over pictures. Fill the
/// area behind them with `ThemePalette::media_scrim`.
pub fn use_media_style(ui: &mut Ui) {
    *ui.visuals_mut() = crate::theme::dark_visuals();
}

/// Navigation entry: icon, label and right-aligned count, accented while `active`. Fills the
/// width.
pub fn nav_item(
    ui: &mut Ui,
    icon: &str,
    label: &str,
    count: Option<usize>,
    active: bool,
    height: f32,
) -> Response {
    let p = ThemePalette::of(ui);
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| {
        WidgetInfo::selected(WidgetType::SelectableLabel, enabled, active, label)
    });
    if active || response.hovered() {
        let fill = if active { p.selection_bg } else { with_alpha(p.hover, 0.55) };
        ui.painter().rect_filled(rect, RADIUS_CONTROL, fill);
    }
    focus_ring(ui, &response, rect, RADIUS_CONTROL, &p);
    let (text, icon_color) = if active {
        (p.accent_primary, p.accent_primary)
    } else {
        (p.text_primary, p.text_muted)
    };
    let cy = rect.center().y;
    paint_icon(ui, pos2(rect.left() + 18.0, cy), icon, FONT_ICON, icon_color);
    let mut right = rect.right() - 10.0;
    if let Some(n) = count {
        let color = if active { p.accent_primary } else { p.text_muted };
        let g = elided_galley(
            ui.painter(),
            &n.to_string(),
            medium(FONT_BADGE),
            color,
            f32::INFINITY,
        );
        right -= g.size().x;
        ui.painter()
            .galley(pos2(right, cy - g.size().y * 0.5), g, color);
        right -= SPACE_SM;
    }
    let text_rect = Rect::from_min_max(
        pos2(rect.left() + 36.0, rect.top()),
        pos2(right, rect.bottom()),
    );
    // Main destinations are taller and heavier than the places listed below them.
    let font = if height > CONTROL_H || active {
        medium(FONT_BUTTON)
    } else {
        regular(FONT_BUTTON)
    };
    if paint_text(ui, text_rect, label, font, text, Align::Min) {
        response.on_hover_text(label)
    } else {
        response
    }
}

/// Hairline across the available width, without extra spacing.
pub fn divider(ui: &mut Ui) {
    let p = ThemePalette::of(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, p.border_subtle);
}

// ---------------------------------------------------------------------------------------------
// Choices
// ---------------------------------------------------------------------------------------------

/// Single choice of a few options, as wide as its labels. Wraps into an even grid when the options
/// don't fit on one line. Returns whether the value changed.
pub fn segmented<T: PartialEq + Clone, S: AsRef<str>>(
    ui: &mut Ui,
    value: &mut T,
    options: &[(T, S)],
) -> bool {
    segmented_impl(ui, value, options, false)
}

/// [`segmented`] with equal segments over the whole available width, for forms and dialogs.
pub fn segmented_fill<T: PartialEq + Clone, S: AsRef<str>>(
    ui: &mut Ui,
    value: &mut T,
    options: &[(T, S)],
) -> bool {
    segmented_impl(ui, value, options, true)
}

/// The switch of the picture viewer and the video player between the small copy in the media cache
/// (`true`) and the original.
pub fn copy_switch(ui: &mut Ui, small: &mut bool) -> bool {
    segmented(ui, small, &[(true, "Small copy"), (false, "Original")])
}

fn segmented_impl<T: PartialEq + Clone, S: AsRef<str>>(
    ui: &mut Ui,
    value: &mut T,
    options: &[(T, S)],
    fill: bool,
) -> bool {
    let n = options.len();
    if n == 0 {
        return false;
    }
    let p = ThemePalette::of(ui);
    let pad = 3.0;
    let gap = 2.0;
    let cell_h = CONTROL_H - pad * 2.0;
    let font = medium(13.0);
    let widths: Vec<f32> = options
        .iter()
        .map(|(_, label)| {
            let g = elided_galley(
                ui.painter(),
                label.as_ref(),
                font.clone(),
                p.text_primary,
                f32::INFINITY,
            );
            g.size().x.ceil() + 22.0
        })
        .collect();
    let max_w = widths.iter().copied().fold(0.0, f32::max);
    let gaps = |c: usize| gap * (c as f32 - 1.0) + pad * 2.0;
    let avail = ui.available_width();

    // Cells as (column x offset, width) per option plus the grid shape.
    let natural = widths.iter().sum::<f32>() + gaps(n);
    let (cols, cell_ws): (usize, Vec<f32>) = if !fill && natural <= avail {
        (n, widths)
    } else if fill && natural <= avail && max_w * n as f32 + gaps(n) > avail {
        // Labels of very different length: share out the spare width instead of wrapping.
        let extra = (avail - natural) / n as f32;
        (n, widths.iter().map(|w| w + extra).collect())
    } else {
        let mut cols = n;
        while cols > 1 && max_w * cols as f32 + gaps(cols) > avail {
            cols -= 1;
        }
        let cols = n.div_ceil(n.div_ceil(cols));
        let w = if fill { (avail - gaps(cols)) / cols as f32 } else { max_w };
        (cols, vec![w.min(avail - gaps(1)); n])
    };
    let rows = n.div_ceil(cols);
    let total_w = cell_ws[..cols.min(n)].iter().sum::<f32>() + gaps(cols);
    let total_h = cell_h * rows as f32 + gap * (rows as f32 - 1.0) + pad * 2.0;

    let (rect, outer) = ui.allocate_exact_size(vec2(total_w, total_h), Sense::hover());
    ui.painter()
        .rect_filled(rect, RADIUS_CONTROL, p.bg_surface_alt);
    let mut changed = false;
    let mut x = rect.left() + pad;
    for (i, (opt, label)) in options.iter().enumerate() {
        let (row, col) = (i / cols, i % cols);
        if col == 0 {
            x = rect.left() + pad;
        }
        let min = pos2(x, rect.top() + pad + row as f32 * (cell_h + gap));
        let cell = Rect::from_min_size(min, vec2(cell_ws[i], cell_h));
        x += cell_ws[i] + gap;
        let resp = ui.interact(cell, outer.id.with(i), Sense::click());
        let selected = *value == *opt;
        let enabled = ui.is_enabled();
        resp.widget_info(|| {
            WidgetInfo::selected(WidgetType::RadioButton, enabled, selected, label.as_ref())
        });
        let radius = CornerRadius::same(6);
        if selected {
            let bg = if p.is_dark {
                mix(p.selection_bg, p.accent_primary_btn, 0.35)
            } else {
                p.bg_card
            };
            ui.painter().rect_filled(cell, radius, bg);
        } else if resp.hovered() {
            ui.painter().rect_filled(cell, radius, p.hover);
        }
        focus_ring(ui, &resp, cell, radius, &p);
        let color = match (selected, p.is_dark) {
            (true, true) => p.text_primary,
            (true, false) => p.accent_primary,
            _ => p.text_muted,
        };
        let text_rect = cell.shrink2(vec2(6.0, 0.0));
        if paint_text(ui, text_rect, label.as_ref(), font.clone(), color, Align::Center) {
            resp.clone().on_hover_text(label.as_ref());
        }
        if resp.clicked() && !selected {
            *value = opt.clone();
            changed = true;
        }
    }
    changed
}

fn paint_checkbox(ui: &Ui, rect: Rect, checked: bool, hovered: bool, p: &ThemePalette) {
    let radius = CornerRadius::same(5);
    if checked {
        ui.painter().rect_filled(rect, radius, p.accent_primary_btn);
        paint_icon(ui, rect.center(), icons::CHECK, 13.0, p.on_accent);
    } else {
        let color = if hovered { p.accent_primary } else { p.control_strong };
        ui.painter()
            .rect_stroke(rect, radius, Stroke::new(1.5_f32, color), StrokeKind::Inside);
    }
}

/// Bare checkbox for list rows, 18 px with a 28 px click area. The caller flips the value.
pub fn checkbox(ui: &mut Ui, checked: bool) -> Response {
    let p = ThemePalette::of(ui);
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(CONTROL_H_SM), Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, enabled, checked, ""));
    let hovered = response.hovered() || response.has_focus();
    let box_rect = Rect::from_center_size(rect.center(), Vec2::splat(18.0));
    paint_checkbox(ui, box_rect, checked, hovered, &p);
    response
}

fn label_and_help(
    ui: &Ui,
    label: &str,
    help: Option<&str>,
    width: f32,
    p: &ThemePalette,
) -> (Arc<Galley>, Option<Arc<Galley>>, f32) {
    let label_g = ui
        .painter()
        .layout(label.to_owned(), regular(FONT_BODY), p.text_primary, width);
    let help_g = help.filter(|h| !h.is_empty()).map(|h| {
        ui.painter()
            .layout(h.to_owned(), regular(FONT_SMALL), p.text_muted, width)
    });
    let h = label_g.size().y + help_g.as_ref().map_or(0.0, |g| g.size().y + 2.0);
    (label_g, help_g, h)
}

/// Checkbox with a wrapping label and optional help below it. The whole row toggles.
pub fn checkbox_row(ui: &mut Ui, value: &mut bool, label: &str, help: Option<&str>) -> Response {
    toggle_impl(ui, value, label, help, false)
}

/// Label and optional help on the left, switch on the right. The whole row toggles.
pub fn switch_row(ui: &mut Ui, value: &mut bool, label: &str, help: Option<&str>) -> Response {
    toggle_impl(ui, value, label, help, true)
}

fn toggle_impl(
    ui: &mut Ui,
    value: &mut bool,
    label: &str,
    help: Option<&str>,
    switch: bool,
) -> Response {
    let p = ThemePalette::of(ui);
    let w = ui.available_width();
    let ctl_w = if switch { 36.0 } else { 18.0 };
    let gap = if switch { SPACE_LG } else { 10.0 };
    let (label_g, help_g, text_h) =
        label_and_help(ui, label, help, (w - ctl_w - gap).max(40.0), &p);
    let h = (text_h + 6.0).max(CONTROL_H_SM);
    let (rect, mut response) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    let on = *value;
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, enabled, on, label));

    let text_top = rect.center().y - text_h * 0.5;
    let first_line_cy = text_top + label_g.rows.first().map_or(8.5, |r| r.rect.height() * 0.5);
    let text_x = if switch { rect.left() } else { rect.left() + ctl_w + gap };
    let label_h = label_g.size().y;
    ui.painter()
        .galley(pos2(text_x, text_top), label_g, p.text_primary);
    if let Some(g) = help_g {
        ui.painter()
            .galley(pos2(text_x, text_top + label_h + 2.0), g, p.text_muted);
    }
    let hovered = response.hovered() || response.has_focus();
    if switch {
        let track = Rect::from_center_size(
            pos2(rect.right() - ctl_w * 0.5, rect.center().y),
            vec2(ctl_w, 20.0),
        );
        let t = ui.ctx().animate_bool_responsive(response.id, on);
        let off = if hovered { mix(p.control_strong, p.accent_primary, 0.3) } else { p.control_strong };
        let fill = off.lerp_to_gamma(p.accent_primary_btn, t);
        ui.painter().rect_filled(track, CornerRadius::same(10), fill);
        let cx = egui::lerp(track.left() + 10.0..=track.right() - 10.0, t);
        ui.painter()
            .circle_filled(pos2(cx, track.center().y), 7.0, p.on_accent);
    } else {
        let b = Rect::from_center_size(pos2(rect.left() + 9.0, first_line_cy), Vec2::splat(18.0));
        paint_checkbox(ui, b, on, hovered, &p);
    }
    response
}

/// Slider with its label on the left and an editable value aligned to the right edge, rail below
/// over the full width.
pub fn slider_row<Num: egui::emath::Numeric>(
    ui: &mut Ui,
    label: &str,
    value: &mut Num,
    range: std::ops::RangeInclusive<Num>,
    suffix: &str,
) -> Response {
    let p = ThemePalette::of(ui);
    let before = value.to_f64();
    let w = ui.available_width();
    ui.vertical(|ui| {
        ui.set_width(w);
        ui.spacing_mut().item_spacing.y = 2.0;
        let drag = egui::DragValue::new(value)
            .range(range.clone())
            .suffix(suffix.to_owned());
        let value_w = 64.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().interact_size.y = CONTROL_H_SM;
            ui.allocate_ui_with_layout(
                vec2((w - value_w - SPACE_SM).max(40.0), CONTROL_H_SM),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.set_width((w - value_w - SPACE_SM).max(40.0));
                    elided_label(ui, label, regular(FONT_BODY), p.text_primary);
                },
            );
            ui.add_sized(vec2(value_w, CONTROL_H_SM), drag);
        });
        let mut response = slider_rail(ui, value, range);
        if value.to_f64() != before {
            response.mark_changed();
        }
        response
    })
    .inner
}

/// The rail with its handle, over the full width.
fn slider_rail<Num: egui::emath::Numeric>(
    ui: &mut Ui,
    value: &mut Num,
    range: std::ops::RangeInclusive<Num>,
) -> Response {
    let p = ThemePalette::of(ui);
    ui.spacing_mut().slider_width = ui.available_width();
    ui.visuals_mut().selection.bg_fill = p.accent_primary_btn;
    ui.visuals_mut().widgets.inactive.bg_fill = p.progress_track;
    ui.visuals_mut().widgets.hovered.bg_fill = p.progress_track;
    let v = &mut ui.visuals_mut().widgets;
    for state in [&mut v.inactive, &mut v.hovered, &mut v.active] {
        state.fg_stroke = Stroke::NONE;
    }
    ui.spacing_mut().interact_size.y = 24.0;
    let response = ui.add(egui::Slider::new(value, range.clone()).show_value(false));
    // The stock handle looks like the rail: cover it with an accent one.
    let (lo, hi) = (range.start().to_f64(), range.end().to_f64());
    if hi > lo {
        let t = ((value.to_f64() - lo) / (hi - lo)).clamp(0.0, 1.0) as f32;
        let r = response.rect.height() / 2.5;
        let rail = response.rect.x_range().shrink(r);
        let center = pos2(egui::lerp(rail.min..=rail.max, t), response.rect.center().y);
        let r = if response.hovered() || response.dragged() { r } else { r - 1.0 };
        ui.painter().circle_filled(center, r + 0.5, p.accent_primary_btn);
        ui.painter().circle_filled(center, r - 4.5, p.on_accent);
    }
    response
}

/// Slider for a count, with a box that also takes numbers beyond the end of the slider, up to
/// `max`. `value` only changes once the handle is let go or a valid number is entered. `many` is
/// the warning for numbers beyond the slider.
pub fn number_row(
    ui: &mut Ui,
    label: &str,
    value: &mut usize,
    slider: std::ops::RangeInclusive<usize>,
    max: usize,
    many: &str,
) {
    let p = ThemePalette::of(ui);
    let id = ui.id().with(label);
    let (typed_id, dragged_id) = (id.with("typed"), id.with("dragged"));
    let (min, slider_max) = (*slider.start(), *slider.end());
    let parse = |text: &str| text.trim().parse::<usize>().ok().filter(|n| (min..=max).contains(n));
    let w = ui.available_width();
    ui.vertical(|ui| {
        ui.set_width(w);
        ui.spacing_mut().item_spacing.y = 2.0;
        let dragged: Option<usize> = ui.data(|d| d.get_temp(dragged_id));
        let typed: Option<String> = ui.data(|d| d.get_temp(typed_id));
        let mut text = typed.unwrap_or_else(|| dragged.unwrap_or(*value).to_string());
        let mut shown = parse(&text);

        let box_w = 64.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().interact_size.y = CONTROL_H_SM;
            let label_size = vec2((w - box_w - SPACE_SM).max(40.0), CONTROL_H_SM);
            ui.allocate_ui_with_layout(label_size, Layout::left_to_right(Align::Center), |ui| {
                ui.set_width(label_size.x);
                elided_label(ui, label, regular(FONT_BODY), p.text_primary);
            });
            if shown.is_none() {
                ui.visuals_mut().selection.stroke.color = Tone::Danger.color(&p);
            }
            let edit = egui::TextEdit::singleline(&mut text)
                .id(id.with("box"))
                .font(regular(FONT_BODY))
                .horizontal_align(Align::Center)
                .vertical_align(Align::Center)
                .margin(Margin::symmetric(6, 2))
                .min_size(vec2(0.0, CONTROL_H_SM))
                .desired_width(box_w - 12.0)
                .show(ui);
            let response = edit.response;
            if response.gained_focus() {
                // Typing replaces the number.
                let mut state = edit.state;
                let all = egui::text::CCursorRange::two(
                    egui::text::CCursor::new(0),
                    egui::text::CCursor::new(text.chars().count()),
                );
                state.cursor.set_char_range(Some(all));
                state.store(ui.ctx(), response.id);
            }
            shown = parse(&text);
            if response.has_focus() {
                ui.data_mut(|d| d.insert_temp(typed_id, text.clone()));
            } else if response.lost_focus() {
                ui.data_mut(|d| d.remove::<String>(typed_id));
                let cancelled = ui.input(|i| i.key_pressed(egui::Key::Escape));
                if let Some(n) = shown.filter(|_| !cancelled) {
                    *value = n;
                }
                shown = Some(*value);
            }
        });

        let mut position = dragged.or(shown).unwrap_or(*value).clamp(min, slider_max);
        let before = position;
        let rail = slider_rail(ui, &mut position, slider);
        if position != before {
            ui.data_mut(|d| d.insert_temp(dragged_id, position));
            shown = Some(position);
        }
        if !rail.is_pointer_button_down_on() {
            if let Some(n) = ui.data_mut(|d| d.remove_temp::<usize>(dragged_id)) {
                *value = n;
            }
        }

        match shown {
            None => {
                note(ui, Tone::Danger, &format!("Enter a whole number from {min} to {max}."));
            }
            Some(n) if n > slider_max => {
                note(ui, Tone::Warn, many);
            }
            Some(_) => {}
        }
    });
}

// ---------------------------------------------------------------------------------------------
// Forms
// ---------------------------------------------------------------------------------------------

/// Form field: label above, `input` below (use a full-width input), then the error, or the help
/// text when there is no error. Ends with the space to the next field.
pub fn field<R>(
    ui: &mut Ui,
    label: &str,
    help: Option<&str>,
    error: Option<&str>,
    input: impl FnOnce(&mut Ui) -> R,
) -> R {
    let p = ThemePalette::of(ui);
    let w = ui.available_width();
    ui.vertical(|ui| {
        ui.set_width(w);
        ui.spacing_mut().item_spacing.y = 6.0;
        elided_label(ui, label, medium(13.0), p.text_primary);
        let r = input(ui);
        if let Some(err) = error.filter(|e| !e.is_empty()) {
            note(ui, Tone::Danger, err);
        } else if let Some(help) = help.filter(|h| !h.is_empty()) {
            help_text(ui, help);
        }
        ui.add_space(SPACE_XS);
        r
    })
    .inner
}

/// Single-line input that fills the available width, [`CONTROL_H`] high.
#[must_use = "call show"]
pub struct TextInput<'a> {
    text: &'a mut String,
    hint: &'a str,
    password: bool,
    monospace: bool,
    id: Option<Id>,
}

impl<'a> TextInput<'a> {
    pub fn new(text: &'a mut String) -> Self {
        Self {
            text,
            hint: "",
            password: false,
            monospace: false,
            id: None,
        }
    }
    pub fn hint(mut self, hint: &'a str) -> Self {
        self.hint = hint;
        self
    }
    /// Hides the characters.
    pub fn password(mut self, password: bool) -> Self {
        self.password = password;
        self
    }
    /// For keys, commands and encoded data.
    pub fn monospace(mut self) -> Self {
        self.monospace = true;
        self
    }
    pub fn id(mut self, id: Id) -> Self {
        self.id = Some(id);
        self
    }
    pub fn show(self, ui: &mut Ui) -> Response {
        let p = ThemePalette::of(ui);
        let font = if self.monospace {
            FontId::monospace(13.0)
        } else {
            regular(FONT_BODY)
        };
        let mut edit = egui::TextEdit::singleline(self.text)
            .font(font)
            .hint_text(egui::RichText::new(self.hint).color(p.text_faint))
            .password(self.password)
            .margin(Margin::symmetric(12, 6))
            .min_size(vec2(0.0, CONTROL_H))
            .vertical_align(Align::Center)
            .desired_width(f32::INFINITY);
        if let Some(id) = self.id {
            edit = edit.id(id);
        }
        ui.add(edit)
    }
}

impl Widget for TextInput<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        self.show(ui)
    }
}

/// [`field`] with a [`TextInput`].
pub fn text_field(
    ui: &mut Ui,
    label: &str,
    value: &mut String,
    hint: &str,
    help: Option<&str>,
    error: Option<&str>,
) -> Response {
    field(ui, label, help, error, |ui| {
        TextInput::new(value).hint(hint).show(ui)
    })
}

/// Multi-line monospace input that fills the available width.
pub fn text_area(ui: &mut Ui, value: &mut String, hint: &str, rows: usize) -> Response {
    let p = ThemePalette::of(ui);
    ui.add(
        egui::TextEdit::multiline(value)
            .font(FontId::monospace(13.0))
            .hint_text(egui::RichText::new(hint).color(p.text_faint))
            .margin(Margin::symmetric(12, 8))
            .desired_rows(rows)
            .desired_width(f32::INFINITY),
    )
}

/// Filter input, `width` wide, with a search icon and a clear button while it has text.
pub fn search_input(ui: &mut Ui, value: &mut String, hint: &str, width: f32) -> Response {
    let p = ThemePalette::of(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(width, CONTROL_H), Sense::hover());
    let bg = ui.painter().add(egui::Shape::Noop);
    paint_icon(
        ui,
        pos2(rect.left() + 18.0, rect.center().y),
        icons::SEARCH,
        16.0,
        p.text_muted,
    );
    let clear_w = if value.is_empty() { 8.0 } else { 32.0 };
    let edit_rect = Rect::from_min_max(
        pos2(rect.left() + 34.0, rect.top()),
        pos2(rect.right() - clear_w, rect.bottom()),
    );
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(edit_rect)
            .layout(Layout::left_to_right(Align::Center))
            .id_salt("search"),
    );
    let response = child.add(
        egui::TextEdit::singleline(value)
            .id_salt("search_text")
            .frame(false)
            .font(regular(FONT_BODY))
            .hint_text(egui::RichText::new(hint).color(p.text_faint))
            .margin(Margin::symmetric(0, 6))
            .min_size(vec2(0.0, CONTROL_H))
            .vertical_align(Align::Center)
            .desired_width(f32::INFINITY),
    );
    if clear_w > 8.0 {
        let r = Rect::from_center_size(
            pos2(rect.right() - 16.0, rect.center().y),
            Vec2::splat(24.0),
        );
        let clear = ui
            .interact(r, response.id.with("clear"), Sense::click())
            .on_hover_text("Clear");
        let color = if clear.hovered() { p.text_primary } else { p.text_muted };
        paint_icon(ui, r.center(), icons::CLOSE, 14.0, color);
        if clear.clicked() {
            value.clear();
        }
    }
    let stroke = if response.has_focus() {
        Stroke::new(1.5_f32, p.accent_primary)
    } else {
        Stroke::NONE
    };
    ui.painter().set(
        bg,
        egui::epaint::RectShape::new(
            rect,
            RADIUS_CONTROL,
            p.bg_surface_alt,
            stroke,
            StrokeKind::Inside,
        ),
    );
    response
}

/// Drop-down select, exactly `width` wide. Fill the list with [`MenuItem::choice`] rows; it closes
/// on click by itself.
pub fn select<R>(
    ui: &mut Ui,
    salt: impl Hash,
    selected_text: &str,
    width: f32,
    options: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<Option<R>> {
    let w = width.min(ui.available_width());
    let id_salt = Id::new(salt);
    ui.allocate_ui_with_layout(
        vec2(w, CONTROL_H),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.set_width(w);
            egui::ComboBox::from_id_salt(id_salt)
                .selected_text(selected_text)
                .width(w)
                .truncate()
                .icon(|ui, rect, _visuals, _open, _above| {
                    let p = ThemePalette::of(ui);
                    paint_icon(ui, rect.center(), icons::CARET_DOWN, 14.0, p.text_muted);
                })
                .show_ui(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    options(ui)
                })
        },
    )
    .inner
}

/// [`field`] with a full-width [`select`].
pub fn select_field<R>(
    ui: &mut Ui,
    salt: impl Hash,
    label: &str,
    selected_text: &str,
    help: Option<&str>,
    options: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<Option<R>> {
    field(ui, label, help, None, |ui| {
        let w = ui.available_width();
        select(ui, salt, selected_text, w, options)
    })
}

// ---------------------------------------------------------------------------------------------
// Status
// ---------------------------------------------------------------------------------------------

/// Pill with an icon and a word (pass `""` for no icon). Shortens to the available width.
pub fn badge(ui: &mut Ui, tone: Tone, icon: &str, text: &str) -> Response {
    let p = ThemePalette::of(ui);
    let color = tone.color(&p);
    let h = 22.0;
    let icon_w = if icon.is_empty() { 0.0 } else { 18.0 };
    let max = ui.available_width().max(48.0) - 16.0 - icon_w;
    let galley = elided_galley(ui.painter(), text, medium(FONT_BADGE), color, max);
    let w = 16.0 + icon_w + galley.size().x.ceil();
    let (rect, response) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, text));
    ui.painter()
        .rect_filled(rect, CornerRadius::same(11), tone.fill(&p));
    if !icon.is_empty() {
        paint_icon(ui, pos2(rect.left() + 14.0, rect.center().y), icon, 14.0, color);
    }
    let elided = galley.elided;
    let pos = pos2(rect.left() + 8.0 + icon_w, rect.center().y - galley.size().y * 0.5);
    ui.painter().galley(pos, galley, color);
    if elided {
        response.on_hover_text(text)
    } else {
        response
    }
}

/// Icon plus wrapping text in the tone's colour, for messages inside dialogs and forms.
pub fn note(ui: &mut Ui, tone: Tone, text: &str) -> Response {
    let p = ThemePalette::of(ui);
    let color = tone.color(&p);
    let w = ui.available_width();
    let galley = ui
        .painter()
        .layout(text.to_owned(), regular(FONT_SMALL), color, (w - 22.0).max(40.0));
    let first = galley.rows.first().map_or(15.0, |r| r.rect.height());
    let (rect, response) = ui.allocate_exact_size(vec2(w, galley.size().y), Sense::hover());
    paint_icon(
        ui,
        pos2(rect.left() + 8.0, rect.top() + first * 0.5),
        tone.icon(),
        15.0,
        color,
    );
    ui.painter()
        .galley(pos2(rect.left() + 22.0, rect.top()), galley, color);
    response
}

/// Message bar: icon, one-line title, optional one-line detail, actions on the right (small
/// buttons). Spans the available width. `salt` must be unique within `ui`.
pub fn banner<R>(
    ui: &mut Ui,
    salt: impl Hash,
    tone: Tone,
    icon: &str,
    title: &str,
    detail: Option<&str>,
    actions: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<R> {
    progress_banner(ui, salt, tone, icon, title, detail, None, actions)
}

/// [`banner`] with a progress bar along its lower edge.
#[allow(clippy::too_many_arguments)]
pub fn progress_banner<R>(
    ui: &mut Ui,
    salt: impl Hash,
    tone: Tone,
    icon: &str,
    title: &str,
    detail: Option<&str>,
    progress: Option<f32>,
    actions: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<R> {
    let p = ThemePalette::of(ui);
    let fill = if tone == Tone::Neutral { p.bg_card } else { tone.fill(&p) };
    Frame::new()
        .fill(fill)
        .corner_radius(RADIUS_CARD)
        .inner_margin(Margin {
            left: 12,
            right: 8,
            top: 6,
            bottom: 6,
        })
        .show(ui, |ui| {
            let detail = detail.unwrap_or("");
            let h = if detail.is_empty() { CONTROL_H_SM } else { 40.0 };
            let result = split_row(
                ui,
                salt,
                h,
                180.0,
                |ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    let (r, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                    paint_icon(ui, r.center(), icon, 18.0, tone.color(&p));
                    two_line_label(ui, title, medium(FONT_BUTTON), detail, regular(FONT_SMALL));
                },
                actions,
            )
            .1;
            if let Some(fraction) = progress {
                ui.add_space(2.0);
                Frame::new().inner_margin(Margin { right: 4, bottom: 2, ..Margin::ZERO }).show(ui, |ui| {
                    progress_bar(ui, Some(fraction), Tone::Info);
                });
            }
            result
        })
}

/// Progress bar over the available width. `None` shows an indeterminate animation.
pub fn progress_bar(ui: &mut Ui, fraction: Option<f32>, tone: Tone) -> Response {
    let p = ThemePalette::of(ui);
    let h = 6.0;
    let radius = CornerRadius::same(3);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    ui.painter().rect_filled(rect, radius, p.progress_track);
    let color = if tone == Tone::Neutral { p.control_strong } else { tone.color(&p) };
    let bar = match fraction {
        Some(f) => {
            let f = f.clamp(0.0, 1.0);
            let w = if f > 0.0 { (rect.width() * f).max(h) } else { 0.0 };
            Rect::from_min_size(rect.min, vec2(w, h))
        }
        None => {
            let t = ui.input(|i| i.time) as f32;
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(33));
            let w = rect.width() * 0.3;
            let phase = (t * 0.7).fract();
            let x = rect.left() - w + (rect.width() + w) * phase;
            Rect::from_min_size(pos2(x, rect.top()), vec2(w, h)).intersect(rect)
        }
    };
    if bar.is_positive() {
        ui.painter().rect_filled(bar, radius, color);
    }
    response
}

/// Centred icon, title, one helpful sentence and optional buttons, in the middle of the remaining
/// space. Pass `|_| {}` when there is no action.
pub fn empty_state<R>(
    ui: &mut Ui,
    icon: &str,
    title: &str,
    text: &str,
    action: impl FnOnce(&mut Ui) -> R,
) -> R {
    let p = ThemePalette::of(ui);
    let id = ui.make_persistent_id(("empty_state", title));
    let known: Option<Vec2> = ui.ctx().data(|d| d.get_temp(id));
    let area = ui.available_size();
    let w = (area.x - SPACE_XL * 2.0).clamp(80.0, 420.0);
    let text_g = ui.painter().layout_job({
        let mut job = egui::text::LayoutJob::simple(
            text.to_owned(),
            regular(FONT_BODY),
            p.text_muted,
            w,
        );
        job.halign = Align::Center;
        job
    });
    let action_size = known.unwrap_or(Vec2::ZERO);
    let action_h = if action_size.y > 0.0 { action_size.y + SPACE_LG } else { 0.0 };
    let block = 56.0 + SPACE_LG + 20.0 + SPACE_XS + text_g.size().y + action_h;
    let (rect, _) = ui.allocate_exact_size(vec2(area.x, area.y.max(block)), Sense::hover());
    // Slightly above the middle reads as centred.
    let mut y = rect.top() + ((rect.height() - block) * 0.45).max(0.0);
    let cx = rect.center().x;
    ui.painter()
        .circle_filled(pos2(cx, y + 28.0), 28.0, p.bg_surface_alt);
    paint_icon(ui, pos2(cx, y + 28.0), icon, 26.0, p.text_muted);
    y += 56.0 + SPACE_LG;
    paint_text(
        ui,
        Rect::from_center_size(pos2(cx, y + 10.0), vec2(w, 20.0)),
        title,
        semibold(FONT_DIALOG_TITLE),
        p.text_primary,
        Align::Center,
    );
    y += 20.0 + SPACE_XS;
    let text_h = text_g.size().y;
    ui.painter().galley(pos2(cx, y), text_g, p.text_muted);
    y += text_h + SPACE_LG;
    let mut action_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(Rect::from_min_size(
                pos2(cx - action_size.x * 0.5, y),
                vec2(1.0e4, CONTROL_H),
            ))
            .layout(Layout::left_to_right(Align::Center))
            .id_salt("empty_action"),
    );
    let r = action(&mut action_ui);
    let measured = action_ui.min_rect().size();
    let measured = if measured.x < 1.0 { Vec2::ZERO } else { measured };
    if known.is_none_or(|k| (k - measured).length() > 0.5) {
        ui.ctx().data_mut(|d| d.insert_temp(id, measured));
        ui.ctx().request_discard("empty_state measured its action");
    }
    r
}

// ---------------------------------------------------------------------------------------------
// Dialog
// ---------------------------------------------------------------------------------------------

/// Result of [`dialog`].
pub struct DialogOutput<R> {
    /// The close icon was clicked. The caller closes the dialog.
    pub close: bool,
    /// What the body returned.
    pub body: R,
}

/// Modal dialog: dimmed backdrop, centred, `width` wide but never larger than the window, title
/// and close icon on top, scrolling body, footer pinned at the bottom.
///
/// `footer` is laid out from the right edge: add the primary button first, then Cancel. For
/// something on the left, end it with `ui.with_layout(Layout::left_to_right(Align::Center), …)`.
/// The body is a column of fixed width; just add fields to it.
///
/// Neither Escape nor a click on the backdrop closes it, so typed input can't be lost by accident.
/// When body and footer change the same state, use [`dialog_with`].
pub fn dialog<R>(
    ctx: &Context,
    id: impl Hash,
    title: &str,
    width: f32,
    body: impl FnOnce(&mut Ui) -> R,
    footer: impl FnOnce(&mut Ui),
) -> DialogOutput<R> {
    dialog_with(ctx, id, title, width, &mut (), |ui, _| body(ui), |ui, _| footer(ui))
}

/// [`dialog`] that lends the same mutable `cx` to the body and to the footer.
pub fn dialog_with<C, R>(
    ctx: &Context,
    id: impl Hash,
    title: &str,
    width: f32,
    cx: &mut C,
    body: impl FnOnce(&mut Ui, &mut C) -> R,
    footer: impl FnOnce(&mut Ui, &mut C),
) -> DialogOutput<R> {
    let id = Id::new("dialog").with(id);
    let p = ThemePalette::of_visuals(&ctx.style().visuals);
    egui::Modal::new(id)
        .backdrop_color(p.backdrop)
        .frame(dialog_frame(ctx, &p))
        .show(ctx, |ui| dialog_contents(ui, title, width, cx, body, footer))
        .inner
}

/// Looks like [`dialog`] but floats: no backdrop, the app behind it stays usable, and it can be
/// dragged aside. For things people keep open while they go on working.
pub fn floating_dialog<R>(
    ctx: &Context,
    id: impl Hash,
    title: &str,
    width: f32,
    body: impl FnOnce(&mut Ui) -> R,
    footer: impl FnOnce(&mut Ui),
) -> DialogOutput<R> {
    let p = ThemePalette::of_visuals(&ctx.style().visuals);
    let frame = dialog_frame(ctx, &p).stroke(Stroke::new(1.0_f32, p.border_subtle));
    egui::Window::new(title)
        .id(Id::new("floating_dialog").with(id))
        .title_bar(false)
        .resizable(false)
        .collapsible(false)
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.screen_rect().center())
        .frame(frame)
        .show(ctx, |ui| {
            dialog_contents(ui, title, width, &mut (), |ui, _| body(ui), |ui, _| footer(ui))
        })
        .and_then(|r| r.inner)
        .expect("a window that can't be closed or collapsed always shows its contents")
}

fn dialog_frame(ctx: &Context, p: &ThemePalette) -> Frame {
    Frame::new()
        .fill(p.bg_card)
        .corner_radius(RADIUS_DIALOG)
        .shadow(ctx.style().visuals.window_shadow)
}

fn dialog_contents<C, R>(
    ui: &mut Ui,
    title: &str,
    width: f32,
    cx: &mut C,
    body: impl FnOnce(&mut Ui, &mut C) -> R,
    footer: impl FnOnce(&mut Ui, &mut C),
) -> DialogOutput<R> {
    let p = ThemePalette::of(ui);
    let screen = ui.ctx().screen_rect().size();
    let side = SPACE_XL;
    let width = width.min(screen.x - SPACE_XL * 2.0).max(side * 2.0 + 80.0);
    let (header_h, footer_h) = (56.0, 64.0);
    let max_body = (screen.y - SPACE_XL * 2.0 - header_h - footer_h).max(80.0);
    ui.set_width(width);
    ui.spacing_mut().item_spacing.y = 0.0;

    let mut close = false;
    let (head, _) = ui.allocate_exact_size(vec2(width, header_h), Sense::hover());
    let title_rect = Rect::from_min_max(
        pos2(head.left() + side, head.top() + 4.0),
        pos2(head.right() - 56.0, head.bottom()),
    );
    let mut head_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(title_rect)
            .layout(Layout::left_to_right(Align::Center))
            .id_salt("title"),
    );
    elided_label(
        &mut head_ui,
        title,
        semibold(FONT_DIALOG_TITLE),
        p.text_primary,
    );
    let close_rect = Rect::from_center_size(
        pos2(head.right() - side - 6.0, title_rect.center().y),
        Vec2::splat(CONTROL_H),
    );
    let mut close_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(close_rect)
            .layout(Layout::left_to_right(Align::Center))
            .id_salt("close"),
    );
    if icon_button(&mut close_ui, icons::CLOSE, "Close").clicked() {
        close = true;
    }

    let scroll = egui::ScrollArea::vertical()
        .id_salt("dialog_body")
        .max_height(max_body)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            Frame::new()
                .inner_margin(Margin {
                    left: side as i8,
                    right: side as i8,
                    top: 4,
                    bottom: 4,
                })
                .show(ui, |ui| {
                    ui.set_width(width - side * 2.0);
                    ui.spacing_mut().item_spacing.y = SPACE_SM;
                    body(ui, cx)
                })
                .inner
        });

    let (foot, _) = ui.allocate_exact_size(vec2(width, footer_h), Sense::hover());
    if scroll.content_size.y > scroll.inner_rect.height() + 1.0 {
        ui.painter().hline(
            foot.x_range(),
            foot.top() + 0.5,
            Stroke::new(1.0_f32, p.border_subtle),
        );
    }
    let mut foot_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(foot.shrink2(vec2(side, SPACE_LG)))
            .layout(Layout::right_to_left(Align::Center))
            .id_salt("footer"),
    );
    footer(&mut foot_ui, cx);

    DialogOutput {
        close,
        body: scroll.inner,
    }
}
