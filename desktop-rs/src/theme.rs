use crate::models::ThemeMode;
use egui::{Color32, CornerRadius, Stroke, Visuals};

pub const BG_BASE: Color32 = Color32::from_rgb(13, 18, 28);
pub const BG_SURFACE: Color32 = Color32::from_rgb(18, 25, 39);
pub const BG_SURFACE_ALT: Color32 = Color32::from_rgb(24, 34, 52);
pub const BG_CARD: Color32 = Color32::from_rgb(22, 31, 48);
pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(42, 56, 79);
pub const ACCENT_PRIMARY: Color32 = Color32::from_rgb(56, 189, 248); // Sky cyan
pub const ACCENT_TEAL: Color32 = Color32::from_rgb(16, 185, 129); // Emerald / vault teal
pub const ACCENT_AMBER: Color32 = Color32::from_rgb(245, 158, 11);
pub const ACCENT_DANGER: Color32 = Color32::from_rgb(239, 68, 68);
pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(235, 242, 252);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(148, 163, 184);

// Shared typography scale keeping all desktop tabs consistent
pub const FONT_HEADER: f32 = 16.0;
pub const FONT_HEADER_SUB: f32 = 11.5;
pub const FONT_SECTION: f32 = 12.0;
pub const FONT_ROW_TITLE: f32 = 14.0;
pub const FONT_ROW_META: f32 = 11.5;
pub const FONT_BADGE: f32 = 10.5;
pub const FONT_SMALL: f32 = 11.5;

#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    pub is_dark: bool,
    pub bg_base: Color32,
    pub bg_surface: Color32,
    pub bg_surface_alt: Color32,
    pub bg_card: Color32,
    pub border_subtle: Color32,
    pub text_primary: Color32,
    pub text_muted: Color32,
    pub accent_primary: Color32,
    pub accent_teal: Color32,
    pub accent_amber: Color32,
    pub accent_danger: Color32,
    pub accent_primary_btn: Color32,
    pub accent_teal_btn: Color32,
    pub teal_banner_bg: Color32,
    pub teal_banner_stroke: Color32,
    pub amber_banner_bg: Color32,
    pub amber_banner_stroke: Color32,
    pub danger_banner_bg: Color32,
    pub danger_banner_stroke: Color32,
    pub selection_bg: Color32,
    pub selection_stroke: Color32,
    pub progress_track: Color32,
}

impl ThemePalette {
    pub const DARK: Self = Self {
        is_dark: true,
        bg_base: Color32::from_rgb(13, 18, 28),
        bg_surface: Color32::from_rgb(18, 25, 39),
        bg_surface_alt: Color32::from_rgb(26, 36, 54),
        bg_card: Color32::from_rgb(22, 31, 48),
        border_subtle: Color32::from_rgb(42, 56, 79),
        text_primary: Color32::from_rgb(235, 242, 252),
        text_muted: Color32::from_rgb(148, 163, 184),
        accent_primary: Color32::from_rgb(56, 189, 248),
        accent_teal: Color32::from_rgb(16, 185, 129),
        accent_amber: Color32::from_rgb(245, 158, 11),
        accent_danger: Color32::from_rgb(248, 113, 113),
        accent_primary_btn: Color32::from_rgb(24, 118, 186),
        accent_teal_btn: Color32::from_rgb(13, 148, 136),
        teal_banner_bg: Color32::from_rgb(16, 40, 44),
        teal_banner_stroke: Color32::from_rgb(24, 92, 84),
        amber_banner_bg: Color32::from_rgb(48, 36, 14),
        amber_banner_stroke: Color32::from_rgb(146, 102, 24),
        danger_banner_bg: Color32::from_rgb(60, 24, 24),
        danger_banner_stroke: Color32::from_rgb(138, 46, 46),
        selection_bg: Color32::from_rgb(24, 58, 92),
        selection_stroke: Color32::from_rgb(56, 189, 248),
        progress_track: Color32::from_rgb(33, 45, 66),
    };

    pub const LIGHT: Self = Self {
        is_dark: false,
        bg_base: Color32::from_rgb(244, 247, 251),
        bg_surface: Color32::from_rgb(255, 255, 255),
        bg_surface_alt: Color32::from_rgb(233, 239, 247),
        bg_card: Color32::from_rgb(255, 255, 255),
        border_subtle: Color32::from_rgb(210, 220, 234),
        text_primary: Color32::from_rgb(17, 24, 39),
        text_muted: Color32::from_rgb(82, 96, 118),
        accent_primary: Color32::from_rgb(2, 132, 199),
        accent_teal: Color32::from_rgb(5, 150, 105),
        accent_amber: Color32::from_rgb(194, 106, 8),
        accent_danger: Color32::from_rgb(220, 38, 38),
        accent_primary_btn: Color32::from_rgb(14, 116, 182),
        accent_teal_btn: Color32::from_rgb(13, 148, 136),
        teal_banner_bg: Color32::from_rgb(231, 248, 242),
        teal_banner_stroke: Color32::from_rgb(144, 219, 193),
        amber_banner_bg: Color32::from_rgb(254, 246, 227),
        amber_banner_stroke: Color32::from_rgb(243, 199, 120),
        danger_banner_bg: Color32::from_rgb(254, 236, 236),
        danger_banner_stroke: Color32::from_rgb(242, 168, 168),
        selection_bg: Color32::from_rgb(219, 239, 254),
        selection_stroke: Color32::from_rgb(2, 132, 199),
        progress_track: Color32::from_rgb(222, 230, 242),
    };

    pub fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self::DARK,
            ThemeMode::Light => Self::LIGHT,
        }
    }
}

pub fn apply_theme(ctx: &egui::Context, mode: ThemeMode) {
    let p = ThemePalette::for_mode(mode);
    let mut style = (*ctx.style()).clone();
    let mut visuals = if p.is_dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    visuals.window_fill = p.bg_surface;
    visuals.panel_fill = p.bg_base;
    visuals.faint_bg_color = p.bg_surface_alt;
    visuals.extreme_bg_color = if p.is_dark {
        Color32::from_rgb(9, 13, 22)
    } else {
        Color32::from_rgb(236, 242, 249)
    };
    visuals.code_bg_color = p.bg_surface_alt;

    visuals.widgets.noninteractive.bg_fill = p.bg_surface;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border_subtle);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(8);

    visuals.widgets.inactive.bg_fill = p.bg_surface_alt;
    visuals.widgets.inactive.weak_bg_fill = p.bg_surface_alt;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.border_subtle);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(8);

    visuals.widgets.hovered.bg_fill = if p.is_dark {
        Color32::from_rgb(35, 50, 76)
    } else {
        Color32::from_rgb(218, 228, 242)
    };
    visuals.widgets.hovered.weak_bg_fill = visuals.widgets.hovered.bg_fill;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.accent_primary);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(8);

    visuals.widgets.active.bg_fill = p.selection_bg;
    visuals.widgets.active.weak_bg_fill = p.selection_bg;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, p.accent_primary);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.active.corner_radius = CornerRadius::same(8);

    visuals.selection.bg_fill = if p.is_dark {
        Color32::from_rgb(28, 78, 122)
    } else {
        Color32::from_rgb(186, 224, 253)
    };
    visuals.selection.stroke = Stroke::new(1.0_f32, p.accent_primary);
    visuals.window_stroke = Stroke::new(1.0_f32, p.border_subtle);
    visuals.window_corner_radius = CornerRadius::same(12);

    style.visuals = visuals;
    style.text_styles.insert(
        egui::TextStyle::Heading,
        egui::FontId::proportional(FONT_HEADER),
    );
    style.text_styles.insert(
        egui::TextStyle::Body,
        egui::FontId::proportional(13.5),
    );
    style.text_styles.insert(
        egui::TextStyle::Button,
        egui::FontId::proportional(13.0),
    );
    style.text_styles.insert(
        egui::TextStyle::Small,
        egui::FontId::proportional(FONT_SMALL),
    );
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    ctx.set_style(style);
}

#[allow(dead_code)]
pub fn apply_modern_dark_theme(ctx: &egui::Context) {
    apply_theme(ctx, ThemeMode::Dark);
}
