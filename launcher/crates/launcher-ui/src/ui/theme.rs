//! Thème **Rustasium** greffé sur la coque Prism Launcher 1:1.
//!
//! La géométrie reste compacte comme Prism (barres d'outils, listes,
//! `InstanceView`, `PageContainer`), avec la palette Rustasium :
//! - sombre (défaut) : surfaces graphite/slate (`#101216`, `#171a20`,
//!   `#1f242c`, `#2a313c`) et accent cuivré `#e0863c` ;
//! - clair (`UiTheme::Bright`) : surfaces papier/fusion claires et cuivre
//!   assombri pour le contraste.
//!
//! Les couleurs sont exposées par des fonctions (lues à chaque frame selon le
//! thème actif), ce qui permet au sélecteur Système/Sombre/Clair de Prism de
//! repeindre toute l'interface sans redémarrage.

use std::sync::atomic::{AtomicBool, Ordering};

use egui::{Color32, Margin, Shadow, Stroke};

/// `true` quand le thème clair est actif.
static LIGHT: AtomicBool = AtomicBool::new(false);

/// Indique si le thème clair est actif (lu par les accesseurs de palette).
pub fn is_light() -> bool {
    LIGHT.load(Ordering::Relaxed)
}

const fn c(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

macro_rules! palette {
    ($name:ident, $dark:expr, $light:expr) => {
        /// Couleur de la palette Rustasium (sombre ou claire selon le thème actif).
        #[allow(non_snake_case)]
        pub fn $name() -> Color32 {
            if is_light() {
                $light
            } else {
                $dark
            }
        }
    };
}

palette!(PANEL, c(0x17, 0x1a, 0x20), c(0xf0, 0xf2, 0xf5));
palette!(BG, c(0x10, 0x12, 0x16), c(0xf5, 0xf6, 0xf8));
palette!(BASE, c(0x10, 0x12, 0x16), c(0xff, 0xff, 0xff));
palette!(ALTERNATE, c(0x1b, 0x20, 0x28), c(0xec, 0xef, 0xf3));
palette!(SURFACE, c(0x1f, 0x24, 0x2c), c(0xe6, 0xe9, 0xee));
palette!(SURFACE_HOVER, c(0x2a, 0x31, 0x3c), c(0xd8, 0xdd, 0xe5));
palette!(BORDER, c(0x33, 0x3b, 0x47), c(0xc3, 0xc9, 0xd2));
palette!(BORDER_LIGHT, c(0x46, 0x51, 0x64), c(0xa9, 0xb2, 0xbf));
palette!(TEXT, c(0xff, 0xff, 0xff), c(0x1c, 0x21, 0x28));
palette!(MUTED, c(0x99, 0xa3, 0xb2), c(0x5c, 0x66, 0x75));
palette!(DISABLED, c(0x5b, 0x65, 0x75), c(0x98, 0xa1, 0xae));
palette!(ACCENT, c(0xe0, 0x86, 0x3c), c(0xc4, 0x66, 0x1f));
palette!(ACCENT_HOVER, c(0xf2, 0x9b, 0x50), c(0xa5, 0x52, 0x12));
palette!(ACCENT_SOFT, c(0x3a, 0x2a, 0x1d), c(0xf7, 0xe5, 0xd4));
palette!(ON_ACCENT, c(0x14, 0x10, 0x0c), c(0xff, 0xff, 0xff));
palette!(SUCCESS, c(0x6f, 0xc9, 0x89), c(0x2e, 0x7d, 0x4f));
palette!(WARNING, c(0xe6, 0xb4, 0x4c), c(0x8a, 0x5d, 0x0c));
palette!(ERROR, c(0xef, 0x6b, 0x73), c(0xbe, 0x31, 0x2c));
palette!(LINK, c(0xf2, 0x9b, 0x50), c(0xa5, 0x52, 0x12));
palette!(TOOLTIP, c(0x2a, 0x31, 0x3c), c(0xff, 0xff, 0xff));

fn visuals(light: bool) -> egui::Visuals {
    let mut visuals = if light {
        egui::Visuals::light()
    } else {
        egui::Visuals::dark()
    };
    visuals.panel_fill = PANEL();
    visuals.window_fill = if light { c(0xfa, 0xfb, 0xfc) } else { PANEL() };
    visuals.extreme_bg_color = if light { c(0xff, 0xff, 0xff) } else { c(0x0c, 0x0e, 0x11) };
    visuals.faint_bg_color = ALTERNATE();
    visuals.code_bg_color = if light { c(0xf1, 0xf3, 0xf6) } else { c(0x0c, 0x0e, 0x11) };
    visuals.hyperlink_color = ACCENT_HOVER();
    visuals.override_text_color = Some(TEXT());
    visuals.selection.bg_fill = ACCENT().gamma_multiply(0.42);
    visuals.selection.stroke = Stroke::new(1.0, ACCENT_HOVER());
    visuals.window_corner_radius = egui::CornerRadius::same(8);
    visuals.menu_corner_radius = egui::CornerRadius::same(6);
    visuals.window_stroke = Stroke::new(1.0, BORDER());
    visuals.window_shadow = Shadow {
        offset: [0, 8],
        blur: 24,
        spread: 0,
        color: Color32::from_rgba_unmultiplied(0, 0, 0, if light { 60 } else { 130 }),
    };
    visuals.popup_shadow = Shadow {
        offset: [0, 4],
        blur: 16,
        spread: 0,
        color: Color32::from_rgba_unmultiplied(0, 0, 0, if light { 50 } else { 120 }),
    };

    visuals.widgets.noninteractive.bg_fill = PANEL();
    visuals.widgets.noninteractive.weak_bg_fill = PANEL();
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER());
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT());
    visuals.widgets.noninteractive.corner_radius = egui::CornerRadius::same(6);

    visuals.widgets.inactive.bg_fill = SURFACE();
    visuals.widgets.inactive.weak_bg_fill = if light { c(0xea, 0xed, 0xf1) } else { c(0x23, 0x28, 0x31) };
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER());
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT());
    visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(6);

    visuals.widgets.hovered.bg_fill = SURFACE_HOVER();
    visuals.widgets.hovered.weak_bg_fill = SURFACE_HOVER();
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, BORDER_LIGHT());
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, TEXT());
    visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(6);

    visuals.widgets.active.bg_fill = ACCENT().gamma_multiply(0.35);
    visuals.widgets.active.weak_bg_fill = ACCENT().gamma_multiply(0.30);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT());
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, TEXT());
    visuals.widgets.active.corner_radius = egui::CornerRadius::same(6);

    visuals.widgets.open.bg_fill = SURFACE_HOVER();
    visuals.widgets.open.weak_bg_fill = SURFACE_HOVER();
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, BORDER_LIGHT());
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, TEXT());
    visuals.widgets.open.corner_radius = egui::CornerRadius::same(6);

    visuals
}

fn build_style(base: egui::Style, visuals: egui::Visuals) -> egui::Style {
    let mut style = base;
    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(5.0, 4.0);
    style.spacing.button_padding = egui::vec2(7.0, 3.0);
    style.spacing.interact_size.y = 22.0;
    style.spacing.menu_margin = Margin::same(4);
    style.spacing.window_margin = Margin::same(8);
    style.spacing.slider_width = 200.0;
    style.spacing.scroll.bar_width = 10.0;
    style.spacing.scroll.floating = false;
    style.spacing.scroll.foreground_color = false;
    style
}

/// Applique le thème Rustasium choisi dans les Paramètres (`Système`, `Sombre`
/// ou `Clair`) : styles egui des deux thèmes + préférence active.
pub fn apply(ctx: &egui::Context, theme: launcher_core::settings::UiTheme) {
    use launcher_core::settings::UiTheme;
    let (pref, light) = match theme {
        UiTheme::Dark => (egui::ThemePreference::Dark, false),
        UiTheme::Bright => (egui::ThemePreference::Light, true),
        UiTheme::System => {
            let light = ctx.system_theme() == Some(egui::Theme::Light);
            (egui::ThemePreference::System, light)
        }
    };
    ctx.set_theme(pref);

    // Construit les deux palettes avec le drapeau correspondant.
    LIGHT.store(false, Ordering::Relaxed);
    let dark = build_style((*ctx.style_of(egui::Theme::Dark)).clone(), visuals(false));
    LIGHT.store(true, Ordering::Relaxed);
    let light_style = build_style((*ctx.style_of(egui::Theme::Light)).clone(), visuals(true));
    LIGHT.store(light, Ordering::Relaxed);

    ctx.set_style_of(egui::Theme::Dark, dark);
    ctx.set_style_of(egui::Theme::Light, light_style);
}
