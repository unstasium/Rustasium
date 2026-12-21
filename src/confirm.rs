// confirm.rs - Écran de confirmation générique (portage de `ConfirmScreen.java` 1.20.1).
//
// Géométrie Vanilla (unités GUI ; `width`/`height` = gw/gh, `scale` = pixels par unité GUI) :
//   multilineMessage = MultiLineLabel.create(font, message, width - 50)
//   titleTop   = Mth.clamp((height - messageHeight) / 2 - 20 - 9, 10, 80)
//   messageTop = titleTop + 20
//   boutonY    = Mth.clamp(messageTop + messageHeight + 20, height / 6 + 96, height - 24)
//   « Oui »    = (width / 2 - 155,         boutonY, 150, 20)   // ConfirmScreen.addButtons
//   « Non »    = (width / 2 - 155 + 160,   boutonY, 150, 20)
// avec messageHeight = nombre de lignes × 9 (`MultiLineLabel.renderCentered(..., 9, ...)`).
//
// Le fond est `Screen.renderBackground` → `renderDirtBackground` (dirt tuilé teinté 0.25),
// titre et message sont centrés en blanc 0xFFFFFF (avec ombre), boutons dessinés en dernier.
//
// Libellés usuels : `gui.yes` / `gui.no` (CommonComponents), mais les écrans concrets passent
// leurs propres textes (ex. `selectWorld.deleteButton` + `gui.cancel`).

use crate::menu::{draw_button_labeled, draw_dirt_background, hit};
use crate::render::gui::GuiRenderer;

/// Hauteur d'une ligne de message (GUI px) : `MultiLineLabel.renderCentered(..., 9, ...)`.
pub const LINE_HEIGHT: f32 = 9.0;
/// Marge horizontale du message : `MultiLineLabel.create(font, message, width - 50)`.
pub const MESSAGE_MARGIN: f32 = 50.0;

/// Positions d'un `ConfirmScreen` : titre, message, boutons Oui/Non (en pixels écran).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ConfirmLayout {
    /// Ordonnée du titre (`titleTop`), en pixels.
    pub title_y: f32,
    /// Ordonnée de la première ligne du message (`messageTop`), en pixels.
    pub message_y: f32,
    /// Rect du bouton « Oui » (`width/2 - 155`, largeur 150).
    pub yes: [f32; 4],
    /// Rect du bouton « Non » (`width/2 + 5`, largeur 150).
    pub no: [f32; 4],
}

fn rect_u(x: f32, y: f32, w: f32, h: f32, scale: f32) -> [f32; 4] {
    [x * scale, y * scale, w * scale, h * scale]
}

/// Layout pour un message d'**une seule ligne** (raccourci de `confirm_layout_lines`).
///
/// Pour un message qui se découpe en N lignes, calculer `lines = wrap_message(...)` puis
/// `confirm_layout_lines(gw, gh, scale, lines.len())` — la position des boutons en dépend.
pub fn confirm_layout(gw: f32, gh: f32, scale: f32) -> ConfirmLayout {
    confirm_layout_lines(gw, gh, scale, 1)
}

/// Layout fidèle à `ConfirmScreen.init()` pour un message de `line_count` lignes.
pub fn confirm_layout_lines(gw: f32, gh: f32, scale: f32, line_count: usize) -> ConfirmLayout {
    let message_height = line_count as f32 * LINE_HEIGHT;
    // `(height - messageHeight) / 2` est une division entière en Java.
    let centered = ((gh - message_height) / 2.0).floor();
    // Mth.clamp(v, min, max) = min(max(v, min), max) — pas de panique si min > max.
    let title_top = (centered - 20.0 - 9.0).max(10.0).min(80.0);
    let message_top = title_top + 20.0;
    let button_y = (message_top + message_height + 20.0)
        .max((gh / 6.0).floor() + 96.0)
        .min(gh - 24.0);
    let cx = gw / 2.0;
    ConfirmLayout {
        title_y: title_top * scale,
        message_y: message_top * scale,
        yes: rect_u(cx - 155.0, button_y, 150.0, 20.0, scale),
        no: rect_u(cx - 155.0 + 160.0, button_y, 150.0, 20.0, scale),
    }
}

/// Découpe grossière d'un texte sur `max_gui_w` unités GUI (équivalent pratique de
/// `Font.split` : retour aux espaces, et coupe forcée des mots plus longs que la largeur).
pub fn wrap_message(gui: &GuiRenderer, text: &str, max_gui_w: f32, scale: f32) -> Vec<String> {
    let max_px = max_gui_w * scale;
    let mut lines: Vec<String> = Vec::new();
    if text.trim().is_empty() {
        return lines;
    }
    let mut current = String::new();
    for word in text.split_whitespace() {
        let candidate = if current.is_empty() {
            word.to_string()
        } else {
            format!("{current} {word}")
        };
        if gui.text_width(&candidate, scale) <= max_px {
            current = candidate;
        } else {
            if !current.is_empty() {
                lines.push(std::mem::take(&mut current));
            }
            if gui.text_width(word, scale) > max_px {
                // Mot trop long : coupe caractère par caractère.
                let mut piece = String::new();
                for ch in word.chars() {
                    let cand = format!("{piece}{ch}");
                    if !piece.is_empty() && gui.text_width(&cand, scale) > max_px {
                        lines.push(std::mem::take(&mut piece));
                    }
                    piece.push(ch);
                }
                current = piece;
            } else {
                current = word.to_string();
            }
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

/// Texte centré façon `GuiGraphics.drawCenteredString` (x = width/2 − largeur/2, divisions
/// entières en GUI px comme en Java).
fn draw_centered(gui: &mut GuiRenderer, scale: f32, gw: f32, text: &str, y: f32, color: [f32; 4]) {
    let tw = gui.text_width(text, scale);
    let x = ((gw / 2.0).floor() - (tw / scale / 2.0).floor()) * scale;
    gui.draw_text(text, x, y, scale, color);
}

/// Dessine l'écran de confirmation complet :
/// fond dirt, titre centré, message multi-ligne centré (découpé si trop large), boutons.
pub fn draw_confirm(
    gui: &mut GuiRenderer,
    scale: f32,
    l: &ConfirmLayout,
    title: &str,
    message_lines: &[String],
    yes_label: &str,
    no_label: &str,
    mouse: (f32, f32),
) {
    let (sw, _sh) = gui.screen;
    let gw = sw / scale;

    // `Screen.renderBackground` → `renderDirtBackground` : dirt tuilé teinté 0.25.
    draw_dirt_background(gui, scale, 0.0);

    // Titre : `drawCenteredString(font, title, width/2, titleTop, 0xFFFFFF)`.
    draw_centered(gui, scale, gw, title, l.title_y, [1.0, 1.0, 1.0, 1.0]);

    // Message : `MultiLineLabel.renderCentered(width/2, messageTop, 9, 0xFFFFFF)` —
    // chaque ligne est centrée ; on redécoupe celles qui dépassent `width - 50`.
    let max_w = gw - MESSAGE_MARGIN;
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

    // Boutons (dessinés après titre/message, comme `super.render` dans ConfirmScreen).
    let yes_hover = hit(l.yes, mouse.0, mouse.1);
    let no_hover = hit(l.no, mouse.0, mouse.1);
    draw_button_labeled(gui, l.yes, yes_label, yes_hover, false, scale);
    draw_button_labeled(gui, l.no, no_label, no_hover, false, scale);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirm_layout_positions_320x240() {
        // Message d'une ligne (`confirm_layout` = `confirm_layout_lines(..., 1)`).
        // titleTop = clamp((240-9)/2 - 29, 10, 80) = clamp(86, 10, 80) = 80.
        let l = confirm_layout(320.0, 240.0, 1.0);
        assert_eq!(l.title_y, 80.0);
        assert_eq!(l.message_y, 100.0);
        // boutonY = clamp(100 + 9 + 20, 240/6 + 96, 240-24) = clamp(129, 136, 216) = 136.
        assert_eq!(l.yes, [5.0, 136.0, 150.0, 20.0]);
        assert_eq!(l.no, [165.0, 136.0, 150.0, 20.0]);

        // Deux lignes : messageHeight = 18, boutons 2 px plus bas.
        let l2 = confirm_layout_lines(320.0, 240.0, 1.0, 2);
        assert_eq!(l2.title_y, 80.0);
        assert_eq!(l2.message_y, 100.0);
        assert_eq!(l2.yes, [5.0, 138.0, 150.0, 20.0]);
        assert_eq!(l2.no, [165.0, 138.0, 150.0, 20.0]);

        // Trois lignes : titleTop = clamp((240-27)/2 - 29, 10, 80) = clamp(77, ...) = 77.
        let l3 = confirm_layout_lines(320.0, 240.0, 1.0, 3);
        assert_eq!(l3.title_y, 77.0);
        assert_eq!(l3.message_y, 97.0);
        assert_eq!(l3.yes, [5.0, 144.0, 150.0, 20.0]);
        assert_eq!(l3.no, [165.0, 144.0, 150.0, 20.0]);

        // L'échelle multiplie ordonnées et rects.
        let s2 = confirm_layout(320.0, 240.0, 2.0);
        assert_eq!(s2.title_y, 160.0);
        assert_eq!(s2.message_y, 200.0);
        assert_eq!(s2.yes, [10.0, 272.0, 300.0, 40.0]);
        assert_eq!(s2.no, [330.0, 272.0, 300.0, 40.0]);
    }
}
