//! Modules d'interface : barre d'outils, grille d'instances, panneau latéral,
//! pages, barre de statut et thème.
//!
//! L'ergonomie reprend celle de Prism Launcher (barre d'outils supérieure,
//! grille d'instances groupées, panneau de détail et pages dédiées) avec un
//! thème sombre cuivré propre à Rustasium.

pub mod about;
pub mod accounts;
pub mod backups;
pub mod console;
pub mod dialogs;
pub mod game_options;
pub mod instances_grid;
pub mod instance_window;
pub mod java;
pub mod mods;
pub mod overview;
pub mod prism_icons;
pub mod right_panel;
pub mod screenshots;
pub mod servers;
pub mod settings;
pub mod settings_dialog;
pub mod statusbar;
pub mod theme;
pub mod toolbar;

use std::time::{Duration, Instant};

use egui::{Color32, RichText, Ui};

use crate::i18n::Tr;
use crate::state::{AppState, GamePhase};

pub use theme::{
    ACCENT, ACCENT_HOVER, ACCENT_SOFT, ALTERNATE, BASE, BG, BORDER, BORDER_LIGHT, DISABLED,
    ERROR, LINK, MUTED, ON_ACCENT, PANEL, SUCCESS, SURFACE, SURFACE_HOVER, TEXT, TOOLTIP,
    WARNING,
};

/// Couleur d'information (alias de l'accent).
#[allow(non_snake_case)]
pub fn INFO() -> Color32 {
    ACCENT()
}

/// Carte légère utilisée pour les blocs de contenu.
pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(SURFACE())
        .stroke(egui::Stroke::new(1.0, BORDER()))
        .corner_radius(egui::CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// En-tête de page : titre, sous-titre optionnel et actions à droite.
pub fn page_header(ui: &mut Ui, title: &str, subtitle: Option<&str>) -> egui::Response {
    ui.add_space(4.0);
    let response = ui.horizontal(|ui| {
        ui.label(RichText::new(title).size(22.0).strong().color(TEXT()));
        if let Some(subtitle) = subtitle {
            ui.add_space(6.0);
            ui.label(RichText::new(subtitle).small().color(MUTED()));
        }
    });
    ui.add_space(8.0);
    response.response
}

/// Icône d'instance simple : carré arrondi avec les initiales.
pub fn instance_icon(ui: &mut Ui, summary: &crate::state::InstanceSummary, selected: bool) {
    let size = egui::vec2(38.0, 38.0);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    paint_instance_icon(ui.painter(), rect, &summary.name, None, selected);
}

/// Peint une icône d'instance dans `rect` : texture réelle si disponible,
/// sinon initiales sur fond arrondi.
pub fn paint_instance_icon(
    painter: &egui::Painter,
    rect: egui::Rect,
    name: &str,
    texture: Option<&egui::TextureHandle>,
    selected: bool,
) {
    let radius = egui::CornerRadius::same((rect.width() * 0.2).clamp(6.0, 14.0) as u8);
    let fill = if selected {
        ACCENT().gamma_multiply(0.82)
    } else {
        SURFACE_HOVER()
    };
    painter.rect_filled(rect, radius, fill);
    if let Some(texture) = texture {
        painter.image(
            texture.id(),
            rect.shrink(1.0),
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        let initials: String = name
            .split_whitespace()
            .filter_map(|word| word.chars().next())
            .take(2)
            .collect::<String>()
            .to_uppercase();
        let font_size = (rect.height() * 0.42).clamp(11.0, 30.0);
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            if initials.is_empty() {
                "?"
            } else {
                initials.as_str()
            },
            egui::FontId::proportional(font_size),
            Color32::WHITE,
        );
    }
}

/// Affiche la pastille d'état de la session.
pub fn phase_badge(ui: &mut Ui, state: &AppState, tr: Tr) {
    let (text, color) = match &state.phase {
        GamePhase::Idle => (tr.t("phase_idle").to_string(), MUTED()),
        GamePhase::Preparing(stage) => (tr.t(stage).to_string(), WARNING()),
        GamePhase::Running { pid } => (format!("{} ({pid})", tr.t("phase_running")), SUCCESS()),
        GamePhase::Stopping => (tr.t("phase_stopping").to_string(), WARNING()),
        GamePhase::Finished(code) => (format!("{} {code}", tr.t("phase_finished")), INFO()),
        GamePhase::Failed(_) => (tr.t("phase_failed").to_string(), ERROR()),
    };
    if state.phase.is_running() {
        ui.add(egui::Spinner::new().size(14.0).color(SUCCESS()));
    } else if state.phase.is_active() {
        ui.add(egui::Spinner::new().size(14.0).color(WARNING()));
    }
    ui.colored_label(color, text);
}

/// Notification éphémère en bas à droite (6 s).
pub fn toast_area(ctx: &egui::Context, state: &mut AppState, toast_at: &mut Option<Instant>) {
    let Some(toast) = state.toast.clone() else {
        return;
    };
    let age = toast_at.map(|t| t.elapsed()).unwrap_or_default();
    if age > Duration::from_secs(6) {
        state.toast = None;
        *toast_at = None;
        return;
    }
    let color = match toast.kind {
        crate::state::ToastKind::Info => INFO(),
        crate::state::ToastKind::Success => SUCCESS(),
        crate::state::ToastKind::Warning => WARNING(),
        crate::state::ToastKind::Error => ERROR(),
    };
    egui::Area::new(egui::Id::new("mcrs-toast"))
        .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-16.0, -16.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style())
                .fill(SURFACE())
                .stroke(egui::Stroke::new(1.0, BORDER()))
                .corner_radius(egui::CornerRadius::same(8))
                .show(ui, |ui| {
                    ui.set_max_width(460.0);
                    ui.colored_label(color, &toast.text);
                });
        });
    ctx.request_repaint_after(Duration::from_millis(250));
}

/// Titre de section.
pub fn section(ui: &mut Ui, title: &str) {
    ui.add_space(8.0);
    ui.label(RichText::new(title).strong().color(TEXT()));
    ui.add_space(2.0);
}

/// Mémoire lisible (`4096 Mo` → `4.0 Gio`).
pub fn human_memory(mb: u32) -> String {
    if mb >= 1024 {
        format!("{:.1} Gio", mb as f64 / 1024.0)
    } else {
        format!("{mb} Mio")
    }
}

/// Petit badge coloré.
pub fn badge(ui: &mut Ui, text: &str, color: Color32) -> egui::Response {
    ui.label(RichText::new(text).small().color(color))
}
