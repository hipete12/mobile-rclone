use egui::{Color32, CornerRadius, FontId, Stroke, Style, TextStyle, Visuals};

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

pub fn apply_modern_dark_theme(ctx: &egui::Context) {
    crate::fonts::install_multilingual_fonts(ctx);
    let mut visuals = Visuals::dark();
    visuals.panel_fill = BG_BASE;
    visuals.window_fill = BG_SURFACE;
    visuals.extreme_bg_color = Color32::from_rgb(10, 14, 22);
    visuals.faint_bg_color = BG_SURFACE_ALT;
    visuals.override_text_color = Some(TEXT_PRIMARY);
    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(56, 189, 248, 64);
    visuals.selection.stroke = Stroke::new(1.5_f32, ACCENT_PRIMARY);

    visuals.window_corner_radius = CornerRadius::same(12);
    visuals.window_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.menu_corner_radius = CornerRadius::same(8);

    visuals.widgets.noninteractive.bg_fill = BG_SURFACE;
    visuals.widgets.noninteractive.weak_bg_fill = BG_SURFACE;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(8);

    visuals.widgets.inactive.bg_fill = BG_SURFACE_ALT;
    visuals.widgets.inactive.weak_bg_fill = BG_SURFACE_ALT;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(8);

    visuals.widgets.hovered.bg_fill = Color32::from_rgb(33, 47, 72);
    visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(33, 47, 72);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT_PRIMARY);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(8);

    visuals.widgets.active.bg_fill = Color32::from_rgb(24, 90, 130);
    visuals.widgets.active.weak_bg_fill = Color32::from_rgb(24, 90, 130);
    visuals.widgets.active.bg_stroke = Stroke::new(1.5_f32, ACCENT_PRIMARY);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.active.corner_radius = CornerRadius::same(8);

    ctx.set_visuals(visuals);

    let mut style: Style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.text_styles.insert(TextStyle::Heading, FontId::proportional(19.0));
    style.text_styles.insert(TextStyle::Body, FontId::proportional(13.5));
    style.text_styles.insert(TextStyle::Button, FontId::proportional(13.0));
    style.text_styles.insert(TextStyle::Small, FontId::proportional(11.5));
    style.text_styles.insert(TextStyle::Monospace, FontId::monospace(12.5));
    ctx.set_style(style);
}
