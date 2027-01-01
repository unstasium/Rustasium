// confirm_link.rs - Écran de confirmation d'ouverture de lien
// (portage de `ConfirmLinkScreen.java`, Minecraft Java 1.20.1).
//
// `ConfirmLinkScreen` étend `ConfirmScreen` : même fond dirt, même titre
// centré (`titleTop`), même message multi-ligne (`messageTop`), mêmes calculs
// de `buttonY = clamp(messageTop + messageHeight + 20, height / 6 + 96,
// height - 24)`. Trois boutons de **100×20** remplacent les deux boutons de
// 150×20 (`addButtons`) :
//   · « Oui »  : `width / 2 - 50 - 105` (`= width / 2 - 155`) ;
//   · « Copier » : `width / 2 - 50` ;
//   · « Non »  : `width / 2 - 50 + 105` (`= width / 2 + 55`).
//
// Libellés (`ConfirmLinkScreen` constructeurs) :
//   · lien de confiance (`trusted = true`, ex. menu pause, crédits, options) :
//     titre `chat.link.confirmTrusted` + espace + URL, message = URL,
//     bouton oui = `chat.link.open`, bouton non = `gui.cancel`, aucune
//     avertissement (`showWarning = false`) ;
//   · lien non fiable (`trusted = false`, ex. clic dans le chat) :
//     titre `chat.link.confirm` + espace + URL, message = URL,
//     bouton oui = `gui.yes`, bouton non = `gui.no`, et l'avertissement
//     `chat.link.warning` est centré à `y = 110` en `0xFFCCCC`
//     (`16764108`).
//
// Le bouton « Copier » copie l'URL dans le presse-papiers puis rappelle le
// callback avec `false` (retour à l'écran précédent), comme Vanilla.

use crate::confirm::{wrap_message, LINE_HEIGHT};
use crate::menu::{draw_button_labeled, draw_dirt_background, hit};
use crate::render::gui::GuiRenderer;

/// Largeur d'un des trois boutons (`ConfirmLinkScreen.addButtons`).
pub const LINK_BUTTON_WIDTH: f32 = 100.0;
/// Hauteur des boutons (`ConfirmScreen`).
pub const LINK_BUTTON_HEIGHT: f32 = 20.0;
/// Ordonnée GUI de l'avertissement `chat.link.warning`.
pub const WARNING_Y: f32 = 110.0;
/// Couleur de l'avertissement (`16764108` = `0xFFCCCC`).
pub const WARNING_COLOR: [f32; 4] = [
    0xFF as f32 / 255.0,
    0xCC as f32 / 255.0,
    0xCC as f32 / 255.0,
    1.0,
];

/// Positions des trois boutons et de l'avertissement (pixels écran).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ConfirmLinkLayout {
    /// Ordonnée du titre centré (`ConfirmScreen.titleTop`), en pixels.
    pub title_y: f32,
    /// Ordonnée de la première ligne du message (`messageTop`), en pixels.
    pub message_y: f32,
    /// Bouton « Oui » / « Ouvrir dans le navigateur » (`width/2 - 155`).
    pub yes: [f32; 4],
    /// Bouton « Copier dans le presse-papiers » (`width/2 - 50`).
    pub copy: [f32; 4],
    /// Bouton « Non » / « Annuler » (`width/2 + 55`).
    pub no: [f32; 4],
    /// Ordonnée de l'avertissement (`110` GUI), en pixels.
    pub warning_y: f32,
}

/// Bouton cliqué sur `ConfirmLinkScreen`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmLinkButton {
    Yes,
    Copy,
    No,
}

fn rect_u(x: f32, y: f32, w: f32, h: f32, scale: f32) -> [f32; 4] {
    [x * scale, y * scale, w * scale, h * scale]
}

/// Layout fidèle à `ConfirmScreen.init()` + `ConfirmLinkScreen.addButtons()`.
pub fn confirm_link_layout_lines(
    gw: f32,
    gh: f32,
    scale: f32,
    line_count: usize,
) -> ConfirmLinkLayout {
    let message_height = line_count as f32 * LINE_HEIGHT;
    let centered = ((gh - message_height) / 2.0).floor();
    let title_top = (centered - 20.0 - 9.0).max(10.0).min(80.0);
    let message_top = title_top + 20.0;
    let button_y = (message_top + message_height + 20.0)
        .max((gh / 6.0).floor() + 96.0)
        .min(gh - 24.0);
    let cx = gw / 2.0;
    ConfirmLinkLayout {
        title_y: title_top * scale,
        message_y: message_top * scale,
        yes: rect_u(cx - 155.0, button_y, LINK_BUTTON_WIDTH, LINK_BUTTON_HEIGHT, scale),
        copy: rect_u(cx - 50.0, button_y, LINK_BUTTON_WIDTH, LINK_BUTTON_HEIGHT, scale),
        no: rect_u(cx + 55.0, button_y, LINK_BUTTON_WIDTH, LINK_BUTTON_HEIGHT, scale),
        warning_y: WARNING_Y * scale,
    }
}

/// Layout avec une seule ligne de message (raccourci).
pub fn confirm_link_layout(gw: f32, gh: f32, scale: f32) -> ConfirmLinkLayout {
    confirm_link_layout_lines(gw, gh, scale, 1)
}

/// Bouton sous le curseur (`None` si aucun).
pub fn link_button_at(l: &ConfirmLinkLayout, mx: f32, my: f32) -> Option<ConfirmLinkButton> {
    if hit(l.yes, mx, my) {
        Some(ConfirmLinkButton::Yes)
    } else if hit(l.copy, mx, my) {
        Some(ConfirmLinkButton::Copy)
    } else if hit(l.no, mx, my) {
        Some(ConfirmLinkButton::No)
    } else {
        None
    }
}

fn draw_centered(gui: &mut GuiRenderer, scale: f32, gw: f32, text: &str, y: f32, color: [f32; 4]) {
    let tw = gui.text_width(text, scale);
    let x = ((gw / 2.0).floor() - (tw / scale / 2.0).floor()) * scale;
    gui.draw_text(text, x, y, scale, color);
}

/// Dessine l'écran complet : fond dirt, titre, message (URL), avertissement
/// éventuel et les trois boutons.
#[allow(clippy::too_many_arguments)]
pub fn draw_confirm_link(
    gui: &mut GuiRenderer,
    scale: f32,
    l: &ConfirmLinkLayout,
    title: &str,
    message_lines: &[String],
    yes_label: &str,
    copy_label: &str,
    no_label: &str,
    show_warning: bool,
    warning_label: &str,
    mouse: (f32, f32),
) {
    let (sw, _sh) = gui.screen;
    let gw = sw / scale;
    draw_dirt_background(gui, scale, 0.0);
    draw_centered(gui, scale, gw, title, l.title_y, [1.0, 1.0, 1.0, 1.0]);

    let max_w = gw - 50.0;
    let mut y = l.message_y;
    for line in message_lines {
        if gui.text_width(line, scale) > max_w * scale {
            for sub in wrap_message(gui, line, max_w, scale) {
                draw_centered(gui, scale, gw, &sub, y, [1.0, 1.0, 1.0, 1.0]);
                y += LINE_HEIGHT * scale;
            }
        } else {
            draw_centered(gui, scale, gw, line, y, [1.0, 1.0, 1.0, 1.0]);
            y += LINE_HEIGHT * scale;
        }
    }

    if show_warning {
        draw_centered(gui, scale, gw, warning_label, l.warning_y, WARNING_COLOR);
    }

    let yes_hover = hit(l.yes, mouse.0, mouse.1);
    let copy_hover = hit(l.copy, mouse.0, mouse.1);
    let no_hover = hit(l.no, mouse.0, mouse.1);
    draw_button_labeled(gui, l.yes, yes_label, yes_hover, false, scale);
    draw_button_labeled(gui, l.copy, copy_label, copy_hover, false, scale);
    draw_button_labeled(gui, l.no, no_label, no_hover, false, scale);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_trois_boutons_100x20() {
        let l = confirm_link_layout(320.0, 240.0, 1.0);
        // titleTop = clamp((240-9)/2 - 29, 10, 80) = 80 ; messageTop = 100.
        assert_eq!(l.title_y, 80.0);
        assert_eq!(l.message_y, 100.0);
        // buttonY = clamp(100 + 9 + 20, 240/6 + 96, 240-24) = clamp(129, 136, 216) = 136.
        assert_eq!(l.yes, [5.0, 136.0, 100.0, 20.0]);
        assert_eq!(l.copy, [110.0, 136.0, 100.0, 20.0]);
        assert_eq!(l.no, [215.0, 136.0, 100.0, 20.0]);
        assert_eq!(l.warning_y, 110.0);

        // Échelle 2 : tout est multiplié.
        let s2 = confirm_link_layout(320.0, 240.0, 2.0);
        assert_eq!(s2.title_y, 160.0);
        assert_eq!(s2.copy, [220.0, 272.0, 200.0, 40.0]);

        // 3 lignes de message décalent les boutons comme ConfirmScreen.
        let l3 = confirm_link_layout_lines(320.0, 240.0, 1.0, 3);
        assert_eq!(l3.title_y, 77.0);
        assert_eq!(l3.message_y, 97.0);
        assert_eq!(l3.yes[1], 144.0);
    }

    #[test]
    fn hit_test_boutons() {
        let l = confirm_link_layout(320.0, 240.0, 1.0);
        assert_eq!(link_button_at(&l, 10.0, 140.0), Some(ConfirmLinkButton::Yes));
        assert_eq!(link_button_at(&l, 120.0, 145.0), Some(ConfirmLinkButton::Copy));
        assert_eq!(link_button_at(&l, 250.0, 146.0), Some(ConfirmLinkButton::No));
        assert_eq!(link_button_at(&l, 107.0, 145.0), None, "espace entre boutons");
        assert_eq!(link_button_at(&l, 120.0, 100.0), None, "au-dessus");
    }
}
