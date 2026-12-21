//! Thème sombre Prism Launcher (palette `DarkTheme.cpp` 1:1).
//!
//! Palette Qt 1.20.1 / Prism 12 : fenêtre `#313131`, base `#222222`,
//! alternance `#2a2a2a`, boutons `#303030`, surbrillance vert acide
//! `#96db59` (texte noir), lien `#2fa3c6`, info-bulles `#2a82da`.
//! Les coins sont peu arrondis (3 px) et les métriques compactes, comme
//! Fusion sous Prism.

use egui::{Color32, Margin, Shadow, Stroke};

/// Fond de fenêtre (`QPalette::Window` : #313131).
pub const PANEL: Color32 = Color32::from_rgb(0x31, 0x31, 0x31);
/// Alias historique du fond de fenêtre.
pub const BG: Color32 = Color32::from_rgb(0x22, 0x22, 0x22);
/// Base des vues/listes/champs (`QPalette::Base` : #222222).
pub const BASE: Color32 = Color32::from_rgb(0x22, 0x22, 0x22);
/// Base alternée (`QPalette::AlternateBase` : #2a2a2a).
pub const ALTERNATE: Color32 = Color32::from_rgb(0x2a, 0x2a, 0x2a);
/// Fond des cartes/boutons (`QPalette::Button` : #303030).
pub const SURFACE: Color32 = Color32::from_rgb(0x30, 0x30, 0x30);
/// Surface survolée.
pub const SURFACE_HOVER: Color32 = Color32::from_rgb(0x3d, 0x3d, 0x3d);
/// Bord discret Fusion.
pub const BORDER: Color32 = Color32::from_rgb(0x1f, 0x1f, 0x1f);
/// Bord clair des cadres.
pub const BORDER_LIGHT: Color32 = Color32::from_rgb(0x4a, 0x4a, 0x4a);
/// Texte principal (`QPalette::Text` : blanc).
pub const TEXT: Color32 = Color32::WHITE;
/// Texte secondaire / désactivé (`PlaceholderText` / Disabled).
pub const MUTED: Color32 = Color32::from_rgb(0xa9, 0xa9, 0xa9);
/// Texte désactivé.
pub const DISABLED: Color32 = Color32::from_rgb(0x7f, 0x7f, 0x7f);
/// Surbrillance Prism (`QPalette::Highlight` : #96db59).
pub const ACCENT: Color32 = Color32::from_rgb(0x96, 0xdb, 0x59);
/// Surbrillance prête/survolée.
pub const ACCENT_HOVER: Color32 = Color32::from_rgb(0xa8, 0xe6, 0x6f);
/// Fond surbrillance très discret.
pub const ACCENT_SOFT: Color32 = Color32::from_rgb(0x2f, 0x3a, 0x25);
/// Texte sur surbrillance (`QPalette::HighlightedText` : noir).
pub const ON_ACCENT: Color32 = Color32::BLACK;
/// Succès (vert Prism).
pub const SUCCESS: Color32 = Color32::from_rgb(0x96, 0xdb, 0x59);
/// Avertissement.
pub const WARNING: Color32 = Color32::from_rgb(0xe0, 0xb3, 0x41);
/// Erreur.
pub const ERROR: Color32 = Color32::from_rgb(0xff, 0x6b, 0x6b);
/// Lien (`QPalette::Link` : #2fa3c6).
pub const LINK: Color32 = Color32::from_rgb(0x2f, 0xa3, 0xc6);
/// Info-bulle (`QPalette::ToolTipBase` : #2a82da).
pub const TOOLTIP: Color32 = Color32::from_rgb(0x2a, 0x82, 0xda);

/// Applique le thème sombre Prism et les métriques Fusion compactes.
pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::ThemePreference::Dark);
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = PANEL;
    visuals.window_fill = PANEL;
    visuals.extreme_bg_color = BASE;
    visuals.faint_bg_color = ALTERNATE;
    visuals.code_bg_color = BASE;
    visuals.hyperlink_color = LINK;
    visuals.override_text_color = Some(TEXT);
    visuals.selection.bg_fill = ACCENT;
    visuals.selection.stroke = Stroke::new(0.0, ACCENT);
    visuals.window_corner_radius = egui::CornerRadius::same(3);
    visuals.menu_corner_radius = egui::CornerRadius::same(2);
    visuals.window_stroke = Stroke::new(1.0, Color32::from_rgb(0x17, 0x17, 0x17));
    visuals.window_shadow = Shadow {
        offset: [0, 4],
        blur: 12,
        spread: 0,
        color: Color32::from_rgba_unmultiplied(0, 0, 0, 110),
    };
    visuals.popup_shadow = Shadow {
        offset: [0, 2],
        blur: 8,
        spread: 0,
        color: Color32::from_rgba_unmultiplied(0, 0, 0, 100),
    };

    visuals.widgets.noninteractive.bg_fill = PANEL;
    visuals.widgets.noninteractive.weak_bg_fill = PANEL;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    visuals.widgets.noninteractive.corner_radius = egui::CornerRadius::same(2);

    visuals.widgets.inactive.bg_fill = SURFACE;
    visuals.widgets.inactive.weak_bg_fill = SURFACE;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(2);

    visuals.widgets.hovered.bg_fill = SURFACE_HOVER;
    visuals.widgets.hovered.weak_bg_fill = SURFACE_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, BORDER_LIGHT);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, TEXT);
    visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(2);

    visuals.widgets.active.bg_fill = ACCENT.gamma_multiply(0.35);
    visuals.widgets.active.weak_bg_fill = ACCENT.gamma_multiply(0.30);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, TEXT);
    visuals.widgets.active.corner_radius = egui::CornerRadius::same(2);

    visuals.widgets.open.bg_fill = SURFACE_HOVER;
    visuals.widgets.open.weak_bg_fill = SURFACE_HOVER;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, BORDER_LIGHT);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, TEXT);
    visuals.widgets.open.corner_radius = egui::CornerRadius::same(2);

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
