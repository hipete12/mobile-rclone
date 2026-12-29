//! Design tokens (colour, type, spacing, radius) and the global egui style built from them.
//!
//! Screens never spell out a colour or a size: they take a [`ThemePalette`] (from the current
//! mode or from the `Ui`) and the constants below.

use crate::fonts::{medium_family, semibold_family};
use crate::models::ThemeMode;
use egui::epaint::Shadow;
use egui::{Color32, CornerRadius, FontFamily, FontId, Margin, RichText, Stroke, Vec2, Visuals};

// ---------------------------------------------------------------------------------------------
// Type scale
// ---------------------------------------------------------------------------------------------

/// Page titles.
pub const FONT_HEADER: f32 = 20.0;
/// Subtitles under a page title.
pub const FONT_HEADER_SUB: f32 = 13.0;
/// Dialog and empty-state titles.
pub const FONT_DIALOG_TITLE: f32 = 16.0;
/// Section titles inside a page or dialog.
pub const FONT_SECTION: f32 = 13.0;
/// Running text.
pub const FONT_BODY: f32 = 14.0;
/// File, remote and transfer names in lists and cards.
pub const FONT_ROW_TITLE: f32 = 14.0;
/// Sizes, dates and other secondary text in lists.
pub const FONT_ROW_META: f32 = 12.5;
/// Button and menu labels.
pub const FONT_BUTTON: f32 = 13.5;
/// Text in badges and counters.
pub const FONT_BADGE: f32 = 12.0;
/// Help text.
pub const FONT_SMALL: f32 = 12.5;
/// Icons in buttons, menus and navigation.
pub const FONT_ICON: f32 = 17.0;
/// File-type icons in lists.
pub const FONT_ICON_ROW: f32 = 20.0;

// ---------------------------------------------------------------------------------------------
// Spacing (4 px grid) and radius
// ---------------------------------------------------------------------------------------------

pub const SPACE_XS: f32 = 4.0;
pub const SPACE_SM: f32 = 8.0;
pub const SPACE_MD: f32 = 12.0;
pub const SPACE_LG: f32 = 16.0;
pub const SPACE_XL: f32 = 24.0;
pub const SPACE_XXL: f32 = 32.0;

/// Left and right margin of every page. Titles, toolbars, banners, lists and cards share it.
pub const GUTTER: f32 = 20.0;
/// Height of buttons, inputs, selects and segmented controls.
pub const CONTROL_H: f32 = 32.0;
/// Height of compact buttons inside rows, cards and banners.
pub const CONTROL_H_SM: f32 = 28.0;
/// Height of a single-line list row.
pub const ROW_H: f32 = 40.0;
/// Width of the navigation sidebar.
pub const SIDEBAR_W: f32 = 216.0;

pub const RADIUS_CONTROL: CornerRadius = CornerRadius::same(8);
pub const RADIUS_CARD: CornerRadius = CornerRadius::same(12);
pub const RADIUS_DIALOG: CornerRadius = CornerRadius::same(16);

// ---------------------------------------------------------------------------------------------
// Colour
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    pub is_dark: bool,
    /// Window background.
    pub bg_base: Color32,
    /// Sidebar and bars.
    pub bg_surface: Color32,
    /// Tonal buttons and inputs.
    pub bg_surface_alt: Color32,
    /// Cards and dialogs.
    pub bg_card: Color32,
    /// Hovered row or control.
    pub hover: Color32,
    /// Dividers and hairlines.
    pub border_subtle: Color32,
    /// Unchecked checkbox outlines, slider rails: controls that need more presence than a divider.
    pub control_strong: Color32,
    pub text_primary: Color32,
    /// Secondary text.
    pub text_muted: Color32,
    /// Tertiary text: never for essential information.
    pub text_faint: Color32,
    /// Interactive or selected text and icons.
    pub accent_primary: Color32,
    /// Encryption, vault and success only.
    pub accent_teal: Color32,
    pub accent_amber: Color32,
    pub accent_danger: Color32,
    /// Fill of the primary button.
    pub accent_primary_btn: Color32,
    /// Fill of the confirming button for encryption actions.
    pub accent_teal_btn: Color32,
    /// Fill of the confirming button for destructive actions.
    pub accent_danger_btn: Color32,
    /// Text and icons on any of the filled buttons.
    pub on_accent: Color32,
    pub teal_banner_bg: Color32,
    pub teal_banner_stroke: Color32,
    pub amber_banner_bg: Color32,
    pub amber_banner_stroke: Color32,
    pub danger_banner_bg: Color32,
    pub danger_banner_stroke: Color32,
    /// Selected row and active navigation item.
    pub selection_bg: Color32,
    pub selection_stroke: Color32,
    pub progress_track: Color32,
    /// Behind dialogs.
    pub backdrop: Color32,
    pub shadow: Color32,

    // File-type tints
    pub icon_folder: Color32,
    pub icon_image: Color32,
    pub icon_video: Color32,
    pub icon_audio: Color32,
    pub icon_document: Color32,
    pub icon_archive: Color32,
    pub icon_code: Color32,
    pub icon_generic: Color32,

    // Media surfaces: the same in both modes because they sit on pictures.
    /// Background of the image viewer.
    pub media_bg: Color32,
    /// Bars, pills and captions floating over pictures.
    pub media_scrim: Color32,
    /// Hovered control on a scrim.
    pub media_hover: Color32,
    pub on_media: Color32,
    pub on_media_muted: Color32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

impl ThemePalette {
    pub const DARK: Self = Self {
        is_dark: true,
        bg_base: rgb(0x0E1320),
        bg_surface: rgb(0x131A2A),
        bg_surface_alt: rgb(0x222D45),
        bg_card: rgb(0x1A2337),
        hover: rgb(0x2A3753),
        border_subtle: rgb(0x263149),
        control_strong: rgb(0x46567A),
        text_primary: rgb(0xE8EDF7),
        text_muted: rgb(0xA3B0C8),
        text_faint: rgb(0x7585A3),
        accent_primary: rgb(0x6BA6FF),
        accent_teal: rgb(0x34D399),
        accent_amber: rgb(0xF5B94A),
        accent_danger: rgb(0xFF8080),
        accent_primary_btn: rgb(0x3B7BF0),
        accent_teal_btn: rgb(0x047857),
        accent_danger_btn: rgb(0xD13B3B),
        on_accent: Color32::WHITE,
        teal_banner_bg: rgb(0x11332D),
        teal_banner_stroke: rgb(0x11332D),
        amber_banner_bg: rgb(0x38290F),
        amber_banner_stroke: rgb(0x38290F),
        danger_banner_bg: rgb(0x3D1B22),
        danger_banner_stroke: rgb(0x3D1B22),
        selection_bg: rgb(0x1C2F55),
        selection_stroke: rgb(0x6BA6FF),
        progress_track: rgb(0x2A3753),
        backdrop: Color32::from_rgba_premultiplied(3, 5, 9, 168),
        shadow: Color32::from_black_alpha(110),
        icon_folder: rgb(0x6BA6FF),
        icon_image: rgb(0xB79CF5),
        icon_video: rgb(0xF092B4),
        icon_audio: rgb(0xE8B071),
        icon_document: rgb(0xA3B0C8),
        icon_archive: rgb(0xCFA988),
        icon_code: rgb(0x7CC4E8),
        icon_generic: rgb(0x7585A3),
        media_bg: rgb(0x070A10),
        media_scrim: Color32::from_rgba_premultiplied(12, 17, 28, 224),
        media_hover: rgb(0x2A3753),
        on_media: rgb(0xF4F7FC),
        on_media_muted: rgb(0xB6C1D4),
    };

    pub const LIGHT: Self = Self {
        is_dark: false,
        bg_base: rgb(0xF5F7FB),
        bg_surface: rgb(0xFFFFFF),
        bg_surface_alt: rgb(0xEAEFF7),
        bg_card: rgb(0xFFFFFF),
        hover: rgb(0xDFE7F3),
        border_subtle: rgb(0xDDE4EF),
        control_strong: rgb(0xA9B6CB),
        text_primary: rgb(0x131B2E),
        text_muted: rgb(0x51607A),
        text_faint: rgb(0x6B7A94),
        accent_primary: rgb(0x2563EB),
        accent_teal: rgb(0x047857),
        accent_amber: rgb(0xA65F00),
        accent_danger: rgb(0xC62828),
        accent_primary_btn: rgb(0x2563EB),
        accent_teal_btn: rgb(0x047857),
        accent_danger_btn: rgb(0xC62828),
        on_accent: Color32::WHITE,
        teal_banner_bg: rgb(0xDFF5EA),
        teal_banner_stroke: rgb(0xDFF5EA),
        amber_banner_bg: rgb(0xFDF1DA),
        amber_banner_stroke: rgb(0xFDF1DA),
        danger_banner_bg: rgb(0xFDE7E7),
        danger_banner_stroke: rgb(0xFDE7E7),
        selection_bg: rgb(0xE3ECFF),
        selection_stroke: rgb(0x2563EB),
        progress_track: rgb(0xDFE7F3),
        backdrop: Color32::from_rgba_premultiplied(10, 14, 24, 110),
        shadow: Color32::from_rgba_premultiplied(5, 8, 14, 44),
        icon_folder: rgb(0x2F6FE4),
        icon_image: rgb(0x7C4FD6),
        icon_video: rgb(0xC43D70),
        icon_audio: rgb(0xA8611A),
        icon_document: rgb(0x51607A),
        icon_archive: rgb(0x8A5F3C),
        icon_code: rgb(0x1F7BA6),
        icon_generic: rgb(0x6B7A94),
        media_bg: rgb(0x070A10),
        media_scrim: Color32::from_rgba_premultiplied(12, 17, 28, 224),
        media_hover: rgb(0x2A3753),
        on_media: rgb(0xF4F7FC),
        on_media_muted: rgb(0xB6C1D4),
    };

    pub fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self::DARK,
            ThemeMode::Light => Self::LIGHT,
        }
    }

    /// Palette of the style active in `ui`, for widgets that don't know the app state.
    pub fn of(ui: &egui::Ui) -> Self {
        Self::of_visuals(ui.visuals())
    }

    pub fn of_visuals(visuals: &Visuals) -> Self {
        if visuals.dark_mode {
            Self::DARK
        } else {
            Self::LIGHT
        }
    }
}

/// `color` at `alpha` (0 to 1) of its own opacity.
pub fn with_alpha(color: Color32, alpha: f32) -> Color32 {
    color.gamma_multiply(alpha)
}

// ---------------------------------------------------------------------------------------------
// Font helpers
// ---------------------------------------------------------------------------------------------

pub fn regular(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

/// Control labels, names that need emphasis.
pub fn medium(size: f32) -> FontId {
    FontId::new(size, medium_family())
}

/// Page, dialog and section titles.
pub fn semibold(size: f32) -> FontId {
    FontId::new(size, semibold_family())
}

/// Real weights for `RichText`; `RichText::strong` only changes the colour.
pub trait RichTextWeight {
    fn medium(self) -> RichText;
    fn semibold(self) -> RichText;
}

impl RichTextWeight for RichText {
    fn medium(self) -> RichText {
        self.family(medium_family())
    }
    fn semibold(self) -> RichText {
        self.family(semibold_family())
    }
}

// ---------------------------------------------------------------------------------------------
// egui style
// ---------------------------------------------------------------------------------------------

fn build_visuals(p: &ThemePalette) -> Visuals {
    let mut v = if p.is_dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    v.panel_fill = p.bg_base;
    v.window_fill = p.bg_card;
    v.window_stroke = Stroke::new(1.0_f32, p.border_subtle);
    v.window_corner_radius = RADIUS_DIALOG;
    v.window_highlight_topmost = false;
    v.menu_corner_radius = RADIUS_CARD;
    v.window_shadow = Shadow {
        offset: [0, 12],
        blur: 36,
        spread: 0,
        color: p.shadow,
    };
    v.popup_shadow = Shadow {
        offset: [0, 6],
        blur: 20,
        spread: 0,
        color: p.shadow,
    };

    v.faint_bg_color = p.bg_surface_alt;
    v.extreme_bg_color = p.bg_surface_alt;
    v.code_bg_color = p.bg_surface_alt;
    v.hyperlink_color = p.accent_primary;
    v.warn_fg_color = p.accent_amber;
    v.error_fg_color = p.accent_danger;
    v.slider_trailing_fill = true;
    v.handle_shape = egui::style::HandleShape::Circle;
    v.collapsing_header_frame = false;
    v.indent_has_left_vline = false;
    v.text_cursor.stroke = Stroke::new(1.5_f32, p.accent_primary);

    let w = &mut v.widgets;
    for state in [
        &mut w.noninteractive,
        &mut w.inactive,
        &mut w.hovered,
        &mut w.active,
        &mut w.open,
    ] {
        state.corner_radius = RADIUS_CONTROL;
        state.expansion = 0.0;
        state.bg_stroke = Stroke::NONE;
        state.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    }
    w.noninteractive.bg_fill = p.bg_card;
    w.noninteractive.weak_bg_fill = p.bg_card;
    // Separators and frames.
    w.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border_subtle);

    // `weak_bg_fill` paints buttons and combo boxes, `bg_fill` checkboxes and slider rails.
    w.inactive.weak_bg_fill = p.bg_surface_alt;
    w.inactive.bg_fill = p.control_strong;
    w.hovered.weak_bg_fill = p.hover;
    w.hovered.bg_fill = p.control_strong;
    w.active.weak_bg_fill = p.selection_bg;
    w.active.bg_fill = p.accent_primary_btn;
    w.active.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    w.open.weak_bg_fill = p.hover;
    w.open.bg_fill = p.hover;
    // Keyboard focus ring: egui paints focused widgets with the `hovered` visuals.
    w.hovered.bg_stroke = Stroke::new(1.0_f32, with_alpha(p.accent_primary, 0.55));

    v.selection.bg_fill = p.selection_bg;
    v.selection.stroke = Stroke::new(1.5_f32, p.accent_primary);
    v
}

/// Dark visuals regardless of the current mode, for controls over pictures.
pub fn dark_visuals() -> Visuals {
    build_visuals(&ThemePalette::DARK)
}

/// Installs the style for `mode` on `ctx`.
pub fn apply_theme(ctx: &egui::Context, mode: ThemeMode) {
    let p = ThemePalette::for_mode(mode);
    let mut style = (*ctx.style()).clone();
    style.visuals = build_visuals(&p);

    use egui::TextStyle;
    style.text_styles = [
        (TextStyle::Heading, semibold(FONT_HEADER)),
        (TextStyle::Body, regular(FONT_BODY)),
        (TextStyle::Button, medium(FONT_BUTTON)),
        (TextStyle::Small, regular(FONT_SMALL)),
        (TextStyle::Monospace, FontId::monospace(13.0)),
    ]
    .into();

    let s = &mut style.spacing;
    s.item_spacing = Vec2::new(SPACE_SM, SPACE_SM);
    s.button_padding = Vec2::new(SPACE_MD, 7.0);
    s.interact_size = Vec2::new(CONTROL_H, CONTROL_H);
    s.window_margin = Margin::same(SPACE_LG as i8);
    s.menu_margin = Margin::same(6);
    s.menu_width = 340.0;
    s.menu_spacing = SPACE_XS;
    s.icon_width = 18.0;
    s.icon_width_inner = 10.0;
    s.icon_spacing = SPACE_SM;
    s.combo_width = 120.0;
    s.combo_height = 320.0;
    s.slider_rail_height = 4.0;
    s.tooltip_width = 420.0;
    s.scroll = egui::style::ScrollStyle {
        floating: true,
        bar_width: 9.0,
        floating_width: 5.0,
        floating_allocated_width: 0.0,
        handle_min_length: 28.0,
        bar_inner_margin: 2.0,
        bar_outer_margin: 2.0,
        foreground_color: true,
        dormant_background_opacity: 0.0,
        active_background_opacity: 0.0,
        interact_background_opacity: 0.0,
        dormant_handle_opacity: 0.18,
        active_handle_opacity: 0.28,
        interact_handle_opacity: 0.5,
    };
    style.interaction.tooltip_delay = 0.4;
    style.animation_time = 0.1;

    // The app has its own dark/light switch: pin both egui theme slots to the chosen one so a
    // change of the desktop's preference can't swap in egui's stock style.
    let style = std::sync::Arc::new(style);
    ctx.set_style_of(egui::Theme::Dark, style.clone());
    ctx.set_style_of(egui::Theme::Light, style);
    ctx.set_theme(if p.is_dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    });
}
