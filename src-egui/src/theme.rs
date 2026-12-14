//! Centralized visual theme and semantic color tokens for LexiShield egui.

use eframe::egui::{self, Color32, CornerRadius, Margin, Stroke, Visuals};

/// Semantic color palette synchronized with Dark and Light modes.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_active: Color32,
    pub surface: Color32,
    pub surface_alt: Color32,
    pub border: Color32,
    pub text_primary: Color32,
    pub text_muted: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub danger: Color32,
    #[allow(dead_code)]
    pub badge_bg: Color32,
}

impl Palette {
    /// Returns the semantic color palette for the active theme mode.
    #[must_use]
    pub fn for_mode(dark_mode: bool) -> Self {
        if dark_mode {
            Self {
                accent: Color32::from_rgb(14, 165, 233), // #0ea5e9 sky-500
                accent_hover: Color32::from_rgb(56, 189, 248), // #38bdf8 sky-400
                accent_active: Color32::from_rgb(2, 132, 199), // #0284c7 sky-600
                surface: Color32::from_rgb(15, 23, 42),  // #0f172a slate-900
                surface_alt: Color32::from_rgb(30, 41, 59), // #1e293b slate-800
                border: Color32::from_rgb(51, 65, 85),   // #334155 slate-700
                text_primary: Color32::from_rgb(241, 245, 249), // #f1f5f9 slate-100
                text_muted: Color32::from_rgb(148, 163, 184), // #94a3b8 slate-400
                success: Color32::from_rgb(34, 197, 94), // #22c55e green-500
                warning: Color32::from_rgb(245, 158, 11), // #f59e0b amber-500
                danger: Color32::from_rgb(239, 68, 68),  // #ef4444 red-500
                badge_bg: Color32::from_rgb(23, 37, 84), // #172554 blue-950
            }
        } else {
            Self {
                accent: Color32::from_rgb(14, 165, 233), // #0ea5e9 sky-500
                accent_hover: Color32::from_rgb(2, 132, 199), // #0284c7 sky-600
                accent_active: Color32::from_rgb(3, 105, 161), // #0369a1 sky-700
                surface: Color32::from_rgb(248, 250, 252), // #f8fafc slate-50
                surface_alt: Color32::from_rgb(255, 255, 255), // #ffffff
                border: Color32::from_rgb(203, 213, 225), // #cbd5e1 slate-300
                text_primary: Color32::from_rgb(15, 23, 42), // #0f172a slate-900
                text_muted: Color32::from_rgb(100, 116, 139), // #64748b slate-500
                success: Color32::from_rgb(22, 163, 74), // #16a34a green-600
                warning: Color32::from_rgb(217, 119, 6), // #d97706 amber-600
                danger: Color32::from_rgb(220, 38, 38),  // #dc2626 red-600
                badge_bg: Color32::from_rgb(224, 242, 254), // #e0f2fe sky-100
            }
        }
    }
}

/// Applies LexiShield's custom Dark or Light visuals and spacing to the egui context.
pub fn apply_theme(ctx: &egui::Context, dark_mode: bool) {
    let palette = Palette::for_mode(dark_mode);
    let radius = CornerRadius::same(8);

    let mut visuals = if dark_mode {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    visuals.override_text_color = Some(palette.text_primary);
    visuals.hyperlink_color = palette.accent;
    visuals.panel_fill = palette.surface;
    visuals.window_fill = palette.surface_alt;
    visuals.faint_bg_color = if dark_mode {
        Color32::from_rgb(22, 31, 48)
    } else {
        Color32::from_rgb(241, 245, 249)
    };
    visuals.extreme_bg_color = if dark_mode {
        Color32::from_rgb(9, 14, 26)
    } else {
        Color32::from_rgb(255, 255, 255)
    };
    visuals.code_bg_color = visuals.extreme_bg_color;
    visuals.window_corner_radius = radius;
    visuals.menu_corner_radius = radius;
    visuals.window_stroke = Stroke::new(1.0_f32, palette.border);

    visuals.selection.bg_fill = palette.accent.linear_multiply(0.32);
    visuals.selection.stroke = Stroke::new(1.0_f32, palette.accent);

    // Non-interactive surfaces
    visuals.widgets.noninteractive.bg_fill = palette.surface_alt;
    visuals.widgets.noninteractive.weak_bg_fill = palette.surface;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, palette.border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, palette.text_primary);
    visuals.widgets.noninteractive.corner_radius = radius;

    // Inactive widgets
    visuals.widgets.inactive.bg_fill = if dark_mode {
        Color32::from_rgb(30, 41, 59)
    } else {
        Color32::from_rgb(241, 245, 249)
    };
    visuals.widgets.inactive.weak_bg_fill = visuals.widgets.inactive.bg_fill;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, palette.border);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, palette.text_primary);
    visuals.widgets.inactive.corner_radius = radius;

    // Hovered widgets
    visuals.widgets.hovered.bg_fill = if dark_mode {
        Color32::from_rgb(40, 54, 77)
    } else {
        Color32::from_rgb(226, 232, 240)
    };
    visuals.widgets.hovered.weak_bg_fill = visuals.widgets.hovered.bg_fill;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, palette.accent);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, palette.text_primary);
    visuals.widgets.hovered.corner_radius = radius;

    // Active / pressed widgets
    visuals.widgets.active.bg_fill = palette.accent_active;
    visuals.widgets.active.weak_bg_fill = palette.accent_active;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, palette.accent_hover);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.active.corner_radius = radius;

    // Open combo / menu widgets
    visuals.widgets.open.bg_fill = visuals.widgets.hovered.bg_fill;
    visuals.widgets.open.weak_bg_fill = visuals.widgets.hovered.bg_fill;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, palette.accent);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, palette.text_primary);
    visuals.widgets.open.corner_radius = radius;

    let mut style = (*ctx.style()).clone();
    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.spacing.window_margin = Margin::same(12);
    style.spacing.indent = 16.0;
    style.spacing.interact_size = egui::vec2(36.0, 28.0);
    ctx.set_style(style);
}

/// Returns a consistent card frame matching LexiShield's surface tokens.
#[must_use]
pub fn card_frame(palette: Palette) -> egui::Frame {
    egui::Frame::NONE
        .fill(palette.surface_alt)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(10))
}
