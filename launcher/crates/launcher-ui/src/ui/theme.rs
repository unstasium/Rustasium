//! Thème sombre proche de Prism Launcher : surfaces graphite, accent cuivré
//! assorti à l'icône MCRS (crabe orange / cuivre), marges aérées et coins
//! arrondis.

use egui::{Color32, Margin, Stroke};

/// Fond de fenêtre.
pub const BG: Color32 = Color32::from_rgb(0x16, 0x18, 0x1c);
/// Fond des panneaux (barre d'outils, liste latérale).
pub const PANEL: Color32 = Color32::from_rgb(0x1d, 0x20, 0x25);
/// Fond des cartes et champs.
pub const SURFACE: Color32 = Color32::from_rgb(0x25, 0x29, 0x2f);
/// Surface survolée.
pub const SURFACE_HOVER: Color32 = Color32::from_rgb(0x2e, 0x33, 0x3a);
/// Bord discret.
pub const BORDER: Color32 = Color32::from_rgb(0x38, 0x3d, 0x45);
/// Texte principal.
pub const TEXT: Color32 = Color32::from_rgb(0xe8, 0xea, 0xed);
/// Texte secondaire.
pub const MUTED: Color32 = Color32::from_rgb(0x9a, 0xa1, 0xaa);
/// Accent cuivré (couleur de l'icône MCRS).
pub const ACCENT: Color32 = Color32::from_rgb(0xE0, 0x86, 0x3c);
/// Accent survolé.
pub const ACCENT_HOVER: Color32 = Color32::from_rgb(0xF2, 0x9B, 0x50);
/// Succès.
pub const SUCCESS: Color32 = Color32::from_rgb(0x6f, 0xc2, 0x76);
/// Avertissement.
pub const WARNING: Color32 = Color32::from_rgb(0xe0, 0xb3, 0x41);
/// Erreur.
pub const ERROR: Color32 = Color32::from_rgb(0xe5, 0x6b, 0x6f);

/// Applique le thème sombre Prism et les métriques de l'interface.
pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::ThemePreference::Dark);
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = PANEL;
    visuals.window_fill = PANEL;
    visuals.extreme_bg_color = Color32::from_rgb(0x12, 0x14, 0x17);
    visuals.faint_bg_color = SURFACE;
    visuals.code_bg_color = Color32::from_rgb(0x12, 0x14, 0x17);
    visuals.hyperlink_color = ACCENT;
    visuals.override_text_color = Some(TEXT);
    visuals.selection.bg_fill = ACCENT.gamma_multiply(0.45);
    visuals.selection.stroke = Stroke::new(1.0, Color32::WHITE);
    visuals.window_corner_radius = egui::CornerRadius::same(8);
    visuals.menu_corner_radius = egui::CornerRadius::same(6);
    visuals.window_stroke = Stroke::new(1.0, BORDER);
    visuals.widgets.noninteractive.bg_fill = SURFACE;
    visuals.widgets.noninteractive.weak_bg_fill = PANEL;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    visuals.widgets.inactive.bg_fill = SURFACE;
    visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(0x2a, 0x2e, 0x34);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(6);
    visuals.widgets.hovered.bg_fill = SURFACE_HOVER;
    visuals.widgets.hovered.weak_bg_fill = SURFACE_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT.gamma_multiply(0.7));
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(6);
    visuals.widgets.active.bg_fill = ACCENT.gamma_multiply(0.7);
    visuals.widgets.active.weak_bg_fill = ACCENT.gamma_multiply(0.6);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    visuals.widgets.active.corner_radius = egui::CornerRadius::same(6);
    visuals.widgets.open.bg_fill = SURFACE_HOVER;
    visuals.widgets.open.corner_radius = egui::CornerRadius::same(6);

    let mut style = (*ctx.style_of(egui::Theme::Dark)).clone();
    style.visuals = visuals.clone();
    style.spacing.item_spacing = egui::vec2(8.0, 7.0);
    style.spacing.button_padding = egui::vec2(11.0, 6.0);
    style.spacing.interact_size.y = 28.0;
    style.spacing.menu_margin = Margin::same(8);
    style.spacing.window_margin = Margin::same(10);
    style.spacing.slider_width = 200.0;
    ctx.set_style_of(egui::Theme::Dark, style.clone());
    // Le mode clair n'est pas proposé : on garde le même rendu sombre.
    ctx.set_style_of(egui::Theme::Light, style);
    ctx.set_visuals_of(egui::Theme::Dark, visuals);
}
