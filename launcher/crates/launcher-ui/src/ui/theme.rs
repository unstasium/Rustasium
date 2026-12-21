//! Thème sombre **Rustasium** greffé sur la coque Prism Launcher 1:1.
//!
//! La géométrie reste compacte comme Prism (barres d'outils, listes,
//! `InstanceView`, `PageContainer`), mais la palette est celle de Rustasium :
//! surfaces graphite/slate (`#101216`, `#171a20`, `#1f242c`, `#2a313c`),
//! accent cuivré `#e0863c` (surbrillance `#f29b50`) et états sémantiques
//! associés.

use egui::{Color32, Margin, Shadow, Stroke};

/// Fond de fenêtre (`QPalette::Window` : #313131).
pub const PANEL: Color32 = Color32::from_rgb(0x17, 0x1a, 0x20);
/// Alias historique du fond de fenêtre.
pub const BG: Color32 = Color32::from_rgb(0x10, 0x12, 0x16);
/// Base des vues/listes/champs (`QPalette::Base` : #222222).
pub const BASE: Color32 = Color32::from_rgb(0x10, 0x12, 0x16);
/// Base alternée (`QPalette::AlternateBase` : #2a2a2a).
pub const ALTERNATE: Color32 = Color32::from_rgb(0x1b, 0x20, 0x28);
/// Fond des cartes/boutons (`QPalette::Button` : #303030).
pub const SURFACE: Color32 = Color32::from_rgb(0x1f, 0x24, 0x2c);
/// Surface survolée.
pub const SURFACE_HOVER: Color32 = Color32::from_rgb(0x2a, 0x31, 0x3c);
/// Bord discret Fusion.
pub const BORDER: Color32 = Color32::from_rgb(0x33, 0x3b, 0x47);
/// Bord clair des cadres.
pub const BORDER_LIGHT: Color32 = Color32::from_rgb(0x46, 0x51, 0x64);
/// Texte principal (`QPalette::Text` : blanc).
pub const TEXT: Color32 = Color32::WHITE;
/// Texte secondaire / désactivé (`PlaceholderText` / Disabled).
pub const MUTED: Color32 = Color32::from_rgb(0x99, 0xa3, 0xb2);
/// Texte désactivé.
pub const DISABLED: Color32 = Color32::from_rgb(0x5b, 0x65, 0x75);
/// Surbrillance Prism (`QPalette::Highlight` : #96db59).
pub const ACCENT: Color32 = Color32::from_rgb(0xe0, 0x86, 0x3c);
/// Surbrillance prête/survolée.
pub const ACCENT_HOVER: Color32 = Color32::from_rgb(0xf2, 0x9b, 0x50);
/// Fond surbrillance très discret.
pub const ACCENT_SOFT: Color32 = Color32::from_rgb(0x3a, 0x2a, 0x1d);
/// Texte sur surbrillance (`QPalette::HighlightedText` : noir).
pub const ON_ACCENT: Color32 = Color32::from_rgb(0x14, 0x10, 0x0c);
/// Succès (vert Prism).
pub const SUCCESS: Color32 = Color32::from_rgb(0x6f, 0xc9, 0x89);
/// Avertissement.
pub const WARNING: Color32 = Color32::from_rgb(0xe6, 0xb4, 0x4c);
/// Erreur.
pub const ERROR: Color32 = Color32::from_rgb(0xef, 0x6b, 0x73);
/// Lien (`QPalette::Link` : #2fa3c6).
pub const LINK: Color32 = Color32::from_rgb(0xf2, 0x9b, 0x50);
/// Info-bulle (`QPalette::ToolTipBase` : #2a82da).
pub const TOOLTIP: Color32 = Color32::from_rgb(0x2a, 0x31, 0x3c);

/// Applique le thème sombre Prism et les métriques Fusion compactes.
pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::ThemePreference::Dark);
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = PANEL;
    visuals.window_fill = PANEL;
    visuals.extreme_bg_color = Color32::from_rgb(0x0c, 0x0e, 0x11);
    visuals.faint_bg_color = ALTERNATE;
    visuals.code_bg_color = Color32::from_rgb(0x0c, 0x0e, 0x11);
    visuals.hyperlink_color = ACCENT_HOVER;
    visuals.override_text_color = Some(TEXT);
    visuals.selection.bg_fill = ACCENT.gamma_multiply(0.42);
    visuals.selection.stroke = Stroke::new(1.0, ACCENT_HOVER);
    visuals.window_corner_radius = egui::CornerRadius::same(8);
    visuals.menu_corner_radius = egui::CornerRadius::same(6);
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

    visuals.widgets.noninteractive.bg_fill = PANEL;
    visuals.widgets.noninteractive.weak_bg_fill = PANEL;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    visuals.widgets.noninteractive.corner_radius = egui::CornerRadius::same(6);

    visuals.widgets.inactive.bg_fill = SURFACE;
    visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(0x23, 0x28, 0x31);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(6);

    visuals.widgets.hovered.bg_fill = SURFACE_HOVER;
    visuals.widgets.hovered.weak_bg_fill = SURFACE_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, BORDER_LIGHT);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, TEXT);
    visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(6);

    visuals.widgets.active.bg_fill = ACCENT.gamma_multiply(0.35);
    visuals.widgets.active.weak_bg_fill = ACCENT.gamma_multiply(0.30);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, TEXT);
    visuals.widgets.active.corner_radius = egui::CornerRadius::same(6);

    visuals.widgets.open.bg_fill = SURFACE_HOVER;
    visuals.widgets.open.weak_bg_fill = SURFACE_HOVER;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, BORDER_LIGHT);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, TEXT);
    visuals.widgets.open.corner_radius = egui::CornerRadius::same(6);

    let mut style = (*ctx.style_of(egui::Theme::Dark)).clone();
    style.visuals = visuals.clone();
    style.spacing.item_spacing = egui::vec2(5.0, 4.0);
    style.spacing.button_padding = egui::vec2(7.0, 3.0);
    style.spacing.interact_size.y = 22.0;
    style.spacing.menu_margin = Margin::same(4);
    style.spacing.window_margin = Margin::same(8);
    style.spacing.slider_width = 200.0;
    style.spacing.scroll.bar_width = 10.0;
    style.spacing.scroll.floating = false;
    style.spacing.scroll.foreground_color = false;
    ctx.set_style_of(egui::Theme::Dark, style.clone());
    ctx.set_style_of(egui::Theme::Light, style);
    ctx.set_visuals_of(egui::Theme::Dark, visuals);
}
