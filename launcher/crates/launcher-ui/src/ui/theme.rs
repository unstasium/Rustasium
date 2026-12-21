//! Thème sombre moderne de Rustasium : surfaces graphite/slate bien
//! contrastées, accent cuivré/orange assorti au logo MCRS, bordures discrètes,
//! coins arrondis et états hover/sélection lisibles.
//!
//! Volontairement différent du thème bleu de Prism Launcher tout en gardant
//! son ergonomie (barre d'outils, grille d'instances, panneau latéral).

use egui::{Color32, Margin, Shadow, Stroke};

/// Fond de fenêtre.
pub const BG: Color32 = Color32::from_rgb(0x10, 0x12, 0x16);
/// Fond des panneaux (barre d'outils, panneau droit, barre de statut).
pub const PANEL: Color32 = Color32::from_rgb(0x17, 0x1a, 0x20);
/// Fond des cartes, champs et tuiles.
pub const SURFACE: Color32 = Color32::from_rgb(0x1f, 0x24, 0x2c);
/// Surface survolée / tuile active.
pub const SURFACE_HOVER: Color32 = Color32::from_rgb(0x2a, 0x31, 0x3c);
/// Bord discret.
pub const BORDER: Color32 = Color32::from_rgb(0x33, 0x3b, 0x47);
/// Texte principal.
pub const TEXT: Color32 = Color32::from_rgb(0xed, 0xf0, 0xf4);
/// Texte secondaire.
pub const MUTED: Color32 = Color32::from_rgb(0x99, 0xa3, 0xb2);
/// Accent cuivré (couleur de l'icône MCRS).
pub const ACCENT: Color32 = Color32::from_rgb(0xE0, 0x86, 0x3C);
/// Accent survolé, plus lumineux.
pub const ACCENT_HOVER: Color32 = Color32::from_rgb(0xF2, 0x9B, 0x50);
/// Fond cuivré très discret pour les sélections.
pub const ACCENT_SOFT: Color32 = Color32::from_rgb(0x3a, 0x2a, 0x1d);
/// Succès.
pub const SUCCESS: Color32 = Color32::from_rgb(0x6f, 0xc9, 0x89);
/// Avertissement.
pub const WARNING: Color32 = Color32::from_rgb(0xe6, 0xb4, 0x4c);
/// Erreur.
pub const ERROR: Color32 = Color32::from_rgb(0xef, 0x6b, 0x73);

/// Applique le thème sombre cuivré et les métriques de l'interface.
pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::ThemePreference::Dark);
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = PANEL;
    visuals.window_fill = PANEL;
    visuals.extreme_bg_color = Color32::from_rgb(0x0c, 0x0e, 0x11);
    visuals.faint_bg_color = SURFACE;
    visuals.code_bg_color = Color32::from_rgb(0x0c, 0x0e, 0x11);
    visuals.hyperlink_color = ACCENT_HOVER;
    visuals.override_text_color = Some(TEXT);
    visuals.selection.bg_fill = ACCENT.gamma_multiply(0.42);
    visuals.selection.stroke = Stroke::new(1.0, ACCENT_HOVER);
    visuals.window_corner_radius = egui::CornerRadius::same(10);
    visuals.menu_corner_radius = egui::CornerRadius::same(8);
    visuals.window_stroke = Stroke::new(1.0, BORDER);
    visuals.window_shadow = Shadow {
        offset: [0, 8],
        blur: 24,
        spread: 0,
        color: Color32::from_rgba_unmultiplied(0, 0, 0, 130),
    };
    visuals.popup_shadow = Shadow {
        offset: [0, 4],
        blur: 16,
        spread: 0,
        color: Color32::from_rgba_unmultiplied(0, 0, 0, 120),
    };

    visuals.widgets.noninteractive.bg_fill = SURFACE;
    visuals.widgets.noninteractive.weak_bg_fill = PANEL;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    visuals.widgets.noninteractive.corner_radius = egui::CornerRadius::same(8);

    visuals.widgets.inactive.bg_fill = SURFACE;
    visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(0x23, 0x28, 0x31);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(7);

    visuals.widgets.hovered.bg_fill = SURFACE_HOVER;
    visuals.widgets.hovered.weak_bg_fill = SURFACE_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT.gamma_multiply(0.75));
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(7);

    visuals.widgets.active.bg_fill = ACCENT.gamma_multiply(0.78);
    visuals.widgets.active.weak_bg_fill = ACCENT.gamma_multiply(0.62);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT_HOVER);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    visuals.widgets.active.corner_radius = egui::CornerRadius::same(7);

    visuals.widgets.open.bg_fill = SURFACE_HOVER;
    visuals.widgets.open.weak_bg_fill = SURFACE_HOVER;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, ACCENT.gamma_multiply(0.6));
    visuals.widgets.open.corner_radius = egui::CornerRadius::same(7);

    let mut style = (*ctx.style_of(egui::Theme::Dark)).clone();
    style.visuals = visuals.clone();
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(12.0, 6.0);
    style.spacing.interact_size.y = 30.0;
    style.spacing.menu_margin = Margin::same(8);
    style.spacing.window_margin = Margin::same(12);
    style.spacing.slider_width = 200.0;
    ctx.set_style_of(egui::Theme::Dark, style.clone());
    // Le mode clair n'est pas proposé : on garde le même rendu sombre.
    ctx.set_style_of(egui::Theme::Light, style);
    ctx.set_visuals_of(egui::Theme::Dark, visuals);
}
