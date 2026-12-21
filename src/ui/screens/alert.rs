// ui/screens/alert.rs — AlertScreen (client/gui/screens/AlertScreen.java) 1.20.1.
//
//   init()      : message = MultiLineLabel.create(font, messageText, width - 50)
//                 i (hauteur texte) = nb_lignes × 9
//                 buttonY = Mth.clamp(90 + i + 12, height / 6 + 96, height - 24)
//                 bouton = ((width - 150) / 2, buttonY, 150, 20)   // un seul bouton
//   render()    : title   = drawCenteredString(font, title, width / 2, 70, 0xFFFFFF)
//                 message = MultiLineLabel.renderCentered(width / 2, 90)  // 9 px/ligne
//
// Libellé par défaut du bouton : `CommonComponents.GUI_BACK` → clé « gui.back »
// (les titres concrets sont fournis par l'appelant : « selectWorld.futureworld.error.title »,
// « datapackFailure.safeMode.failed.title », « options.graphics.warning.title »…).
// NB : la clé « gui.alert.title » N'EXISTE PAS en 1.20.1 (vérifié dans en_us.json).
//
// La géométrie partagée (hauteur de ligne/bouton, découpe du message) vit dans
// [`super::popup`].

use super::popup::{draw_centered, draw_message_lines, BUTTON_HEIGHT, LINE_HEIGHT};
use crate::render::gui::GuiRenderer;
use crate::ui::{draw_button_labeled, draw_dirt_background, hit, rect_u, WHITE};

/// Ordonnée du titre d'`AlertScreen` (`render` : y = 70).
pub const ALERT_TITLE_Y: f32 = 70.0;
/// Ordonnée de la première ligne du message (`render` : y = 90).
pub const ALERT_MESSAGE_Y: f32 = 90.0;
/// Marge horizontale du message : `MultiLineLabel.create(font, text, width - 50)`.
pub const ALERT_MESSAGE_MARGIN: f32 = 50.0;
/// Largeur du bouton d'`AlertScreen` (`bounds(..., 150, 20)`).
pub const ALERT_BUTTON_WIDTH: f32 = 150.0;
/// Écart entre deux boutons (PopupScreen : BUTTON_MARGIN × 2).
pub const BUTTON_GAP: f32 = 10.0;

/// Positions d'un `AlertScreen` (en pixels écran : unités GUI × `scale`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AlertLayout {
    /// Ordonnée du titre (`70`), en pixels.
    pub title_y: f32,
    /// Ordonnée de la première ligne du message (`90`), en pixels.
    pub message_y: f32,
    /// Zone des boutons : rect du bouton Vanilla `((width - 150) / 2, buttonY, 150, 20)`.
    /// `draw_alert` répartit N libellés en ligne centrée sur cette zone (N = 1 → rect exact).
    pub buttons: [f32; 4],
}

/// `Mth.clamp(v, min, max)` = min(max(v, min), max) — pas de panique si min > max.
fn clamp(v: f32, min: f32, max: f32) -> f32 {
    v.max(min).min(max)
}

/// Layout fidèle à `AlertScreen.init()` pour un message de `line_count` lignes.
pub fn alert_layout(gw: f32, gh: f32, scale: f32, line_count: usize) -> AlertLayout {
    let message_height = line_count as f32 * LINE_HEIGHT;
    // `Mth.clamp(90 + i + 12, height / 6 + 96, height - 24)` (divisions entières en Java).
    let button_y = clamp(
        ALERT_MESSAGE_Y + message_height + 12.0,
        (gh / 6.0).floor() + 96.0,
        gh - 24.0,
    );
    AlertLayout {
        title_y: ALERT_TITLE_Y * scale,
        message_y: ALERT_MESSAGE_Y * scale,
        buttons: rect_u(
            ((gw - ALERT_BUTTON_WIDTH) / 2.0).floor(),
            button_y,
            ALERT_BUTTON_WIDTH,
            BUTTON_HEIGHT,
            scale,
        ),
    }
}

/// Rect du i-ème bouton quand `count` libellés sont affichés en ligne (comme PopupScreen :
/// pas = largeur + 2 × marge, rangée centrée) ; `count == 1` redonne `l.buttons`.
pub fn alert_button_rect(l: &AlertLayout, scale: f32, count: usize, index: usize) -> [f32; 4] {
    if count == 0 || index >= count {
        return l.buttons;
    }
    let w = l.buttons[2];
    let step = w + BUTTON_GAP * scale;
    let total = count as f32 * w + (count - 1) as f32 * BUTTON_GAP * scale;
    let center = l.buttons[0] + l.buttons[2] / 2.0;
    let x0 = center - total / 2.0;
    [x0 + index as f32 * step, l.buttons[1], w, l.buttons[3]]
}

/// Dessine un `AlertScreen` complet : fond dirt, titre centré, message multi-ligne
/// centré (redécoupé si trop large), puis la liste de boutons en bas.
pub fn draw_alert(
    gui: &mut GuiRenderer,
    scale: f32,
    l: &AlertLayout,
    title: &str,
    lines: &[String],
    button_labels: &[&str],
    mouse: (f32, f32),
) {
    let (sw, _sh) = gui.screen;
    let gw = sw / scale;

    // `Screen.renderBackground` → `renderDirtBackground` (dirt tuilé teinté 0.25).
    draw_dirt_background(gui, scale, 0.0);

    // Titre : `drawCenteredString(font, title, width / 2, 70, 0xFFFFFF)`.
    draw_centered(gui, scale, gw, title, l.title_y, WHITE);

    // Message : `MultiLineLabel.renderCentered(width / 2, 90)` — largeur `width - 50`.
    draw_message_lines(
        gui,
        scale,
        gw,
        lines,
        l.message_y,
        gw - ALERT_MESSAGE_MARGIN,
    );

    // Boutons (dessinés en dernier, comme `super.render`).
    let count = button_labels.len();
    for (i, label) in button_labels.iter().enumerate() {
        let rect = alert_button_rect(l, scale, count, i);
        let hovered = hit(rect, mouse.0, mouse.1);
        draw_button_labeled(gui, rect, label, hovered, false, scale);
    }
}

/// Libellé par défaut du bouton d'`AlertScreen` (`CommonComponents.GUI_BACK` → « gui.back »).
pub fn alert_ok_label() -> &'static str {
    let s = crate::minecraft_data::lang("gui.back");
    if s.is_empty() {
        "Back"
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alert_layouts_positions_320x240() {
        // titleTop = 70, messageTop = 90 ;
        // buttonY = clamp(90 + 1×9 + 12, 240 / 6 + 96, 240 - 24) = clamp(111, 136, 216) = 136.
        let a = alert_layout(320.0, 240.0, 1.0, 1);
        assert_eq!(a.title_y, 70.0);
        assert_eq!(a.message_y, 90.0);
        assert_eq!(a.buttons, [85.0, 136.0, 150.0, 20.0]);
        assert_eq!(alert_button_rect(&a, 1.0, 1, 0), a.buttons);

        // 3 lignes (27 px) : clamp(129, 136, 216) = 136 → bouton inchangé.
        let a3 = alert_layout(320.0, 240.0, 1.0, 3);
        assert_eq!(a3.title_y, 70.0);
        assert_eq!(a3.message_y, 90.0);
        assert_eq!(a3.buttons, [85.0, 136.0, 150.0, 20.0]);

        // 5 lignes (45 px) : clamp(147, 136, 216) = 147.
        let a5 = alert_layout(320.0, 240.0, 1.0, 5);
        assert_eq!(a5.buttons, [85.0, 147.0, 150.0, 20.0]);

        // Échelle ×2 : tout est multiplié (pixels = GUI × scale).
        let a2 = alert_layout(320.0, 240.0, 2.0, 1);
        assert_eq!(a2.title_y, 140.0);
        assert_eq!(a2.message_y, 180.0);
        assert_eq!(a2.buttons, [170.0, 272.0, 300.0, 40.0]);
    }
}
