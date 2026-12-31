use egui::{Color32, FontId, Rounding, Stroke, TextStyle, Visuals};

// Note: egui 0.29 uses `Rounding` instead of `CornerRadius` (which arrived in 0.31).
// Keep helper using `Rounding` cleanly so there are zero deprecation warnings.
pub const SURFACE_BG: Color32 = Color32::from_rgb(15, 23, 42); // #0F172A Slate 900
pub const PANEL_BG: Color32 = Color32::from_rgb(30, 41, 59); // #1E293B Slate 800
pub const PANEL_HOVER: Color32 = Color32::from_rgb(51, 65, 85); // #334155 Slate 700
pub const BORDER: Color32 = Color32::from_rgb(51, 65, 85); // #334155
pub const ACCENT: Color32 = Color32::from_rgb(56, 189, 248); // #38BDF8 Sky 400
pub const ACCENT_DARK: Color32 = Color32::from_rgb(14, 116, 144); // #0E7490
pub const DANGER: Color32 = Color32::from_rgb(239, 68, 68); // #EF4444 Red 500
pub const SUCCESS: Color32 = Color32::from_rgb(16, 185, 129); // #10B981 Emerald 500
pub const WARNING: Color32 = Color32::from_rgb(245, 158, 11); // #F59E0B Amber 500
pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(248, 250, 252); // #F8FAFC
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(148, 163, 184); // #94A3B8
pub const SCRIM: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 115); // 45% dark scrim

pub const RADIUS_CARD: f32 = 8.0;
pub const RADIUS_BUTTON: f32 = 6.0;
pub const RADIUS_PILL: f32 = 12.0;

pub fn card_rounding() -> Rounding {
    Rounding::same(RADIUS_CARD)
}

pub fn button_rounding() -> Rounding {
    Rounding::same(RADIUS_BUTTON)
}

pub fn pill_rounding() -> Rounding {
    Rounding::same(RADIUS_PILL)
}

pub fn apply_theme(ctx: &egui::Context) {
    let mut visuals = Visuals::dark();
    visuals.window_fill = SURFACE_BG;
    visuals.panel_fill = SURFACE_BG;
    visuals.extreme_bg_color = Color32::from_rgb(9, 14, 26);
    visuals.faint_bg_color = PANEL_BG;
    visuals.window_stroke = Stroke::new(1.0_f32, BORDER);
    visuals.window_rounding = card_rounding();
    visuals.menu_rounding = card_rounding();
    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(56, 189, 248, 65);
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.override_text_color = Some(TEXT_PRIMARY);

    let widgets = &mut visuals.widgets;
    widgets.noninteractive.bg_fill = PANEL_BG;
    widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    widgets.noninteractive.rounding = button_rounding();

    widgets.inactive.bg_fill = PANEL_BG;
    widgets.inactive.weak_bg_fill = PANEL_BG;
    widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    widgets.inactive.rounding = button_rounding();

    widgets.hovered.bg_fill = PANEL_HOVER;
    widgets.hovered.weak_bg_fill = PANEL_HOVER;
    widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    widgets.hovered.rounding = button_rounding();

    widgets.active.bg_fill = ACCENT_DARK;
    widgets.active.weak_bg_fill = ACCENT_DARK;
    widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    widgets.active.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    widgets.active.rounding = button_rounding();

    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(10.0, 6.0);
    style.text_styles.insert(
        TextStyle::Heading,
        FontId::new(18.0, egui::FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Body,
        FontId::new(13.5, egui::FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Button,
        FontId::new(13.0, egui::FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Small,
        FontId::new(11.5, egui::FontFamily::Proportional),
    );
    ctx.set_style(style);
}
