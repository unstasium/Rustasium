// ui/screens/popup.rs — PopupScreen (client/gui/screens/PopupScreen.java) 1.20.1,
// et géométrie/découpe partagée des dialogues (hauteurs de ligne/bouton, wrap du
// message — utilisées aussi par `ui/screens/alert.rs`).
//
//   BUTTON_PADDING = 20, BUTTON_MARGIN = 5, BUTTON_HEIGHT = 20
//   init()      : buttonWidth = max(20 + font.width(libellé) + 20)
//                 l  (pas)  = 5 + buttonWidth + 5
//                 i1 (total)= l × nb_boutons            // inclut les 2 marges de chaque bouton
//                 message   = MultiLineLabel.create(font, message, i1)   // largeur = i1
//                 contentTop = (int)(height / 2.0 - (nb_lignes × 9) / 2.0)
//                 buttonY    = contentTop + nb_lignes × 9 + 9 × 2
//                 k          = (int)(width / 2.0 - i1 / 2.0), boutons à (k + n×l, buttonY, buttonWidth, 20)
//   render()    : title = drawCenteredString(font, title, width / 2, contentTop - 9 × 2, -1)
//                 fond `renderDirtBackground` uniquement (aucun panneau : Vanilla)
//
// Libellés (fournis par l'appelant) : « options.graphics.warning.accept »
// / « options.graphics.warning.cancel » pour le popup d'avertissement graphique.
//
// Géométrie partagée dessin/clic : [`popup_geometry`] redécoupe le message sur la
// largeur Vanilla `i1` (comme `MultiLineLabel.create(font, message, i1)`) et
// expose les rects effectifs des boutons ([`PopupGeometry::button_at`]) — le
// handler de clic doit l'utiliser telle quelle. Le titre de l'avertissement
// graphique est rouge (`ChatFormatting.RED`, `options.graphics.warning.title`).

use crate::render::gui::GuiRenderer;
use crate::ui::{draw_button_labeled, draw_dirt_background, hit, rect_u, WHITE};

/// Hauteur d'une ligne de message (GUI px) : `MultiLineLabel.renderCentered(..., 9, ...)`.
pub const LINE_HEIGHT: f32 = 9.0;
/// Hauteur des boutons (GUI px).
pub const BUTTON_HEIGHT: f32 = 20.0;
/// Décalage vertical boutons ↔ message dans PopupScreen : `9 * 2`.
pub const POPUP_BUTTON_OFFSET: f32 = 18.0;

// ── PopupScreen ──────────────────────────────────────────────────────────────────

/// `BUTTON_MARGIN` de `PopupScreen`.
pub const POPUP_BUTTON_MARGIN: f32 = 5.0;
/// `BUTTON_PADDING` de `PopupScreen` (marge interne gauche/droite de chaque bouton).
pub const POPUP_BUTTON_PADDING: f32 = 20.0;
/// Nombre maximal de boutons gérés (l'API demandée expose `button1` et `button2`).
pub const POPUP_MAX_BUTTONS: usize = 2;
/// Largeur de repli d'un bouton de popup (GUI px) : en Vanilla elle dépend du texte
/// (`20 + largeur + 20`) ; `popup_layout` ne recevant aucun libellé, on prend 100 px
/// (les boutons réels « Accept » / « Cancel » font ~70 px). Utiliser
/// [`popup_layout_buttons`] pour la géométrie exacte à partir des textes mesurés.
pub const POPUP_BUTTON_WIDTH: f32 = 100.0;
/// Marge entre le contenu (titre → boutons) et le bord du panneau cadre (GUI px).
pub const POPUP_FRAME_PADDING: f32 = 12.0;
/// Titre rouge de l'avertissement graphique : `ChatFormatting.RED` (0xFF5555,
/// `options.graphics.warning.title` dans `VideoSettingsScreen`).
pub const POPUP_TITLE_RED: [f32; 4] = [1.0, 85.0 / 255.0, 85.0 / 255.0, 1.0];

/// Clé de langue du titre de l'avertissement graphique.
pub const GRAPHICS_WARNING_TITLE_KEY: &str = "options.graphics.warning.title";
/// Repli si `language.json` n'est pas chargé (même repli que `open_graphics_warning`).
pub const GRAPHICS_WARNING_TITLE_FALLBACK: &str = "Graphics Quality";

/// Le titre est-il celui de l'avertissement graphique (`options.graphics.warning.title`) ?
/// Dans Vanilla le composant porte `ChatFormatting.RED` (voir [`POPUP_TITLE_RED`]).
pub fn is_graphics_warning_title(title: &str) -> bool {
    if title == GRAPHICS_WARNING_TITLE_FALLBACK {
        return true;
    }
    let translated = crate::minecraft_data::lang(GRAPHICS_WARNING_TITLE_KEY);
    !translated.is_empty() && title == translated
}

/// Positions d'un `PopupScreen` (en pixels écran : unités GUI × `scale`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PopupLayout {
    /// Panneau (cadre + fond) englobant titre, message et boutons.
    pub panel: [f32; 4],
    /// Ordonnée du titre (`contentTop - 9 × 2`), en pixels.
    pub title_y: f32,
    /// Ordonnée de la première ligne du message (`contentTop`), en pixels.
    pub message_y: f32,
    /// Rect du bouton gauche (Vanilla : `k`, largeur `buttonWidth`).
    pub button1: [f32; 4],
    /// Rect du bouton droit (Vanilla : `k + l`).
    pub button2: [f32; 4],
}

/// Cœur du layout, fidèle à `PopupScreen.init()` pour une largeur de bouton donnée.
fn popup_layout_w(
    gw: f32,
    gh: f32,
    scale: f32,
    line_count: usize,
    button_width: f32,
    button_count: usize,
) -> PopupLayout {
    let count = button_count.clamp(1, POPUP_MAX_BUTTONS);
    let step = POPUP_BUTTON_MARGIN + button_width + POPUP_BUTTON_MARGIN; // l
    let row_w = step * count as f32; // i1 = l × nb (inclut les marges de chaque bouton)
    let message_height = line_count as f32 * LINE_HEIGHT;

    // `contentTop = (int)(height / 2.0 - hauteurMessage / 2.0)`.
    let content_top = (gh / 2.0 - message_height / 2.0).floor();
    let title_y = content_top - POPUP_BUTTON_OFFSET;
    let button_y = content_top + message_height + POPUP_BUTTON_OFFSET;
    // `k = (int)(width / 2.0 - i1 / 2.0)`.
    let row_x = (gw / 2.0 - row_w / 2.0).floor();

    // Panneau demandé (absent du Vanilla 1.20.1) : cadre autour du contenu, largeur = i1.
    let panel_w = (row_w + 2.0 * POPUP_FRAME_PADDING).min(gw);
    let panel_x = ((gw - panel_w) / 2.0).floor().max(0.0);
    let panel_y = title_y - POPUP_FRAME_PADDING;
    let panel_h = (button_y + BUTTON_HEIGHT) - title_y + 2.0 * POPUP_FRAME_PADDING;

    PopupLayout {
        panel: [
            panel_x * scale,
            panel_y * scale,
            panel_w * scale,
            panel_h * scale,
        ],
        title_y: title_y * scale,
        message_y: content_top * scale,
        button1: rect_u(row_x, button_y, button_width, BUTTON_HEIGHT, scale),
        button2: rect_u(row_x + step, button_y, button_width, BUTTON_HEIGHT, scale),
    }
}

/// Layout de `PopupScreen` pour un message de `line_count` lignes, avec la largeur de
/// bouton de repli [`POPUP_BUTTON_WIDTH`] et **deux** boutons (le maximum).
///
/// Pour un seul bouton affiché (`b2` vide), utiliser [`popup_button_rect`] avec `count = 1`
/// (le rect est alors recentré sur la largeur du pas Vanilla).
pub fn popup_layout(gw: f32, gh: f32, scale: f32, line_count: usize) -> PopupLayout {
    popup_layout_w(
        gw,
        gh,
        scale,
        line_count,
        POPUP_BUTTON_WIDTH,
        POPUP_MAX_BUTTONS,
    )
}

/// Variante fidèle à `PopupScreen.init()` : `text_widths[i]` = largeur du texte du
/// bouton i (GUI px, `font.width`) ; `buttonWidth = max(20 + largeur + 20)` et le
/// message se découpe sur `i1 = (5 + buttonWidth + 5) × nb_boutons`.
pub fn popup_layout_buttons(
    gw: f32,
    gh: f32,
    scale: f32,
    line_count: usize,
    text_widths: &[f32],
) -> PopupLayout {
    let button_width = text_widths
        .iter()
        .fold(0.0f32, |m, &w| {
            m.max(POPUP_BUTTON_PADDING + w + POPUP_BUTTON_PADDING)
        })
        .max(POPUP_BUTTON_WIDTH);
    popup_layout_w(gw, gh, scale, line_count, button_width, text_widths.len())
}

/// Rect effectif du i-ème bouton de popup quand `count` boutons sont affichés :
/// `count = 2` → les emplacements `button1` / `button2` du layout ; `count = 1` →
/// bouton recentré avec le pas Vanilla (i1 = l × 1, donc décalé de 5 px à gauche du
/// centre exact, comme en Java). À utiliser pour les tests de survol/clic.
pub fn popup_button_rect(
    l: &PopupLayout,
    gw: f32,
    scale: f32,
    count: usize,
    index: usize,
) -> [f32; 4] {
    if count == 0 || index >= count {
        return l.button1;
    }
    let wg = l.button1[2] / scale;
    let step = wg + 2.0 * POPUP_BUTTON_MARGIN;
    let row_w = step * count as f32;
    let row_x = (gw / 2.0 - row_w / 2.0).floor();
    rect_u(
        row_x + index as f32 * step,
        l.button1[1] / scale,
        wg,
        BUTTON_HEIGHT,
        scale,
    )
}

/// Géométrie complète d'un `PopupScreen` — **source unique** du dessin et des
/// clics : lignes redécoupées à la largeur Vanilla `i1` et rects effectifs des
/// boutons (un seul bouton → recentré avec le pas Vanilla, comme
/// [`popup_button_rect`]).
#[derive(Debug, Clone, PartialEq)]
pub struct PopupGeometry {
    /// Layout Vanilla (panneau, titre, message, `button1`/`button2`).
    pub layout: PopupLayout,
    /// Message redécoupé sur `i1` (mêmes lignes que celles dessinées).
    pub lines: Vec<String>,
    /// Rects effectifs des boutons affichés (1 ou 2) : **ceux du dessin**.
    pub buttons: Vec<[f32; 4]>,
}

impl PopupGeometry {
    /// Indice du bouton touché par `(mx, my)` (0 = gauche/OK, 1 = droite), ou
    /// `None`. Utilise exactement les rects du dessin.
    pub fn button_at(&self, mx: f32, my: f32) -> Option<usize> {
        self.buttons.iter().position(|r| hit(*r, mx, my))
    }
}

/// Géométrie d'un popup à partir de ses **lignes brutes** et de ses libellés.
///
/// `text_width` mesure un texte en **pixels écran** (`font.width × scale`) —
/// les tests peuvent passer une mesure factice sans `GuiRenderer` (voir le test
/// `popup_geometry_click_matches_draw`). Le nombre de lignes utilisé pour le
/// layout est celui du message redécoupé : le clic et le dessin calculent donc
/// le même `button_y` (contrairement à `popup_layout(lines.len())` appelé sur
/// les lignes non découpées).
pub fn popup_geometry<F: Fn(&str) -> f32>(
    gw: f32,
    gh: f32,
    scale: f32,
    raw_lines: &[String],
    b1: &str,
    b2: &str,
    text_width: F,
) -> PopupGeometry {
    let count = if b2.is_empty() { 1 } else { POPUP_MAX_BUTTONS };
    // `buttonWidth = max(20 + font.width(libellé) + 20)` (plancher moteur
    // `POPUP_BUTTON_WIDTH`, comme `popup_layout_buttons`).
    let mut button_width = POPUP_BUTTON_WIDTH;
    for label in [b1, b2].iter().take(count) {
        let w = text_width(label) / scale;
        button_width = button_width.max(POPUP_BUTTON_PADDING + w + POPUP_BUTTON_PADDING);
    }
    let step = POPUP_BUTTON_MARGIN + button_width + POPUP_BUTTON_MARGIN;
    let row_w = step * count as f32; // i1 : largeur de découpe du message

    let mut lines: Vec<String> = Vec::new();
    for line in raw_lines {
        lines.extend(wrap_lines_px(line, row_w * scale, &text_width));
    }

    let layout = popup_layout_w(gw, gh, scale, lines.len(), button_width, count);
    let buttons = (0..count)
        .map(|i| popup_button_rect(&layout, gw, scale, count, i))
        .collect();
    PopupGeometry {
        layout,
        lines,
        buttons,
    }
}

/// Dessine un `PopupScreen` : fond dirt, panneau centré à cadre (`draw_nine_sliced`),
/// titre, message multi-ligne, puis jusqu'à 2 boutons (`b2` vide = un seul bouton).
///
/// Le titre est blanc ; utiliser [`draw_popup_geometry`] pour un titre coloré
/// (avertissement graphique) et pour partager la géométrie avec les clics.
pub fn draw_popup(
    gui: &mut GuiRenderer,
    scale: f32,
    l: &PopupLayout,
    title: &str,
    lines: &[String],
    b1: &str,
    b2: &str,
    mouse: (f32, f32),
) {
    let (sw, _sh) = gui.screen;
    let gw = sw / scale;
    let count = if b2.is_empty() { 1 } else { POPUP_MAX_BUTTONS };
    let buttons: Vec<[f32; 4]> = (0..count)
        .map(|i| popup_button_rect(l, gw, scale, count, i))
        .collect();
    draw_popup_parts(gui, scale, l, lines, title, WHITE, b1, b2, &buttons, mouse);
}

/// Dessine un `PopupScreen` à partir de sa [`PopupGeometry`] : mêmes lignes
/// redécoupées et mêmes rects de boutons que ceux testés par les clics
/// (`PopupGeometry::button_at`).
#[allow(clippy::too_many_arguments)]
pub fn draw_popup_geometry(
    gui: &mut GuiRenderer,
    scale: f32,
    g: &PopupGeometry,
    title: &str,
    title_color: [f32; 4],
    b1: &str,
    b2: &str,
    mouse: (f32, f32),
) {
    draw_popup_parts(
        gui,
        scale,
        &g.layout,
        &g.lines,
        title,
        title_color,
        b1,
        b2,
        &g.buttons,
        mouse,
    );
}

/// Cœur du rendu (partagé par [`draw_popup`] et [`draw_popup_geometry`]).
#[allow(clippy::too_many_arguments)]
fn draw_popup_parts(
    gui: &mut GuiRenderer,
    scale: f32,
    l: &PopupLayout,
    lines: &[String],
    title: &str,
    title_color: [f32; 4],
    b1: &str,
    b2: &str,
    buttons: &[[f32; 4]],
    mouse: (f32, f32),
) {
    let (sw, _sh) = gui.screen;
    let gw = sw / scale;

    // `PopupScreen.render` → `renderDirtBackground` (dirt tuilé teinté 0.25).
    // Vanilla n'ajoute aucun panneau : le message et les boutons flottent sur
    // le fond dirt.
    draw_dirt_background(gui, scale, 0.0);

    // Titre : `drawCenteredString(font, title, width / 2, contentTop - 18, -1)`.
    draw_centered(gui, scale, gw, title, l.title_y, title_color);

    // Message : largeur de découpe Vanilla `i1` (pas + marge de panneau).
    let max_w = l.panel[2] / scale - 2.0 * POPUP_FRAME_PADDING;
    draw_message_lines(gui, scale, gw, lines, l.message_y, max_w);

    // Boutons (`super.render` : dessinés après titre/message), mêmes rects que le clic.
    for (i, r) in buttons.iter().enumerate() {
        let label = if i == 0 { b1 } else { b2 };
        draw_button_labeled(gui, *r, label, hit(*r, mouse.0, mouse.1), false, scale);
    }
}

// ── Aides communes (partagées avec AlertScreen) ─────────────────────────────────

/// Texte centré façon `GuiGraphics.drawCenteredString` (divisions entières en GUI px
/// comme en Java).
pub(super) fn draw_centered(
    gui: &mut GuiRenderer,
    scale: f32,
    gw: f32,
    text: &str,
    y: f32,
    color: [f32; 4],
) {
    let tw = gui.text_width(text, scale);
    let x = ((gw / 2.0).floor() - (tw / scale / 2.0).floor()) * scale;
    gui.draw_text(text, x, y, scale, color);
}

/// Dessine un message multi-ligne centré (`MultiLineLabel.renderCentered`, pas 9 px) ;
/// les lignes plus larges que `max_gui_w` sont redécoupées via [`wrap_lines`].
pub(super) fn draw_message_lines(
    gui: &mut GuiRenderer,
    scale: f32,
    gw: f32,
    lines: &[String],
    y0: f32,
    max_gui_w: f32,
) {
    let mut y = y0;
    for line in lines {
        if gui.text_width(line, scale) > max_gui_w * scale {
            for sub in wrap_lines(gui, line, max_gui_w, scale) {
                draw_centered(gui, scale, gw, &sub, y, WHITE);
                y += LINE_HEIGHT * scale;
            }
        } else {
            draw_centered(gui, scale, gw, line, y, WHITE);
            y += LINE_HEIGHT * scale;
        }
    }
}

/// Découpe un texte sur `max_gui_w` unités GUI (`Font.split`) : sauts de ligne `\n`
/// conservés, retour aux espaces, coupe forcée des mots plus longs que la largeur.
pub fn wrap_lines(gui: &GuiRenderer, text: &str, max_gui_w: f32, scale: f32) -> Vec<String> {
    wrap_lines_px(text, max_gui_w * scale, |s| gui.text_width(s, scale))
}

/// Cœur de [`wrap_lines`] : découpe sur une largeur en **pixels écran** avec une
/// mesure fournie (`font.width × scale`). Testable sans `GuiRenderer` et
/// partagé par [`popup_geometry`] (clic == dessin).
pub fn wrap_lines_px<F: Fn(&str) -> f32>(text: &str, max_px: f32, text_width: F) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    if text.is_empty() {
        return lines;
    }
    for paragraph in text.split('\n') {
        if paragraph.trim().is_empty() {
            // Ligne vide explicite (`\n\n`), comme `Font.split`.
            lines.push(String::new());
            continue;
        }
        let mut current = String::new();
        for word in paragraph.split_whitespace() {
            let candidate = if current.is_empty() {
                word.to_string()
            } else {
                format!("{current} {word}")
            };
            if text_width(&candidate) <= max_px {
                current = candidate;
            } else {
                if !current.is_empty() {
                    lines.push(std::mem::take(&mut current));
                }
                if text_width(word) > max_px {
                    // Mot trop long : coupe caractère par caractère.
                    let mut piece = String::new();
                    for ch in word.chars() {
                        let cand = format!("{piece}{ch}");
                        if !piece.is_empty() && text_width(&cand) > max_px {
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
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popup_layouts_positions_320x240() {
        // 1 ligne : contentTop = (int)(240/2 - 9/2) = 115 ; titleY = 115 - 18 = 97 ;
        // buttonY = 115 + 9 + 18 = 142 ; l = 5 + 100 + 5 = 110 ; i1 = 220 ;
        // k = (int)(320/2 - 220/2) = 50.
        let p = popup_layout(320.0, 240.0, 1.0, 1);
        assert_eq!(p.title_y, 97.0);
        assert_eq!(p.message_y, 115.0);
        assert_eq!(p.button1, [50.0, 142.0, 100.0, 20.0]);
        assert_eq!(p.button2, [160.0, 142.0, 100.0, 20.0]);
        // panneau : largeur i1 + 2×12 = 244, centré (x = 38), y = 97 - 12 = 85, h = 89.
        assert_eq!(p.panel, [38.0, 85.0, 244.0, 89.0]);

        // 2 lignes : contentTop = (int)(120 - 9) = 111 ; titleY = 93 ; buttonY = 147.
        let p2 = popup_layout(320.0, 240.0, 1.0, 2);
        assert_eq!(p2.title_y, 93.0);
        assert_eq!(p2.message_y, 111.0);
        assert_eq!(p2.button1, [50.0, 147.0, 100.0, 20.0]);
        assert_eq!(p2.button2, [160.0, 147.0, 100.0, 20.0]);
        assert_eq!(p2.panel, [38.0, 81.0, 244.0, 98.0]);

        // Un seul bouton affiché (`b2` vide) : recentré avec le pas Vanilla (i1 = 110).
        assert_eq!(
            popup_button_rect(&p, 320.0, 1.0, 1, 0),
            [105.0, 142.0, 100.0, 20.0]
        );

        // Échelle ×2.
        let p2s = popup_layout(320.0, 240.0, 2.0, 1);
        assert_eq!(p2s.title_y, 194.0);
        assert_eq!(p2s.message_y, 230.0);
        assert_eq!(p2s.button1, [100.0, 284.0, 200.0, 40.0]);
        assert_eq!(p2s.panel, [76.0, 170.0, 488.0, 178.0]);
    }

    /// Mesure factice : 6 px par caractère (pas de `GuiRenderer` en test).
    fn fake_width(s: &str) -> f32 {
        s.chars().count() as f32 * 6.0
    }

    /// Géométrie partagée du popup : le clic utilise **exactement** les rects du
    /// dessin, y compris pour un popup à un seul bouton (le bug : le clic lisait
    /// `l.button2` et déclenchait « Cancel » sur la zone du OK recentré).
    #[test]
    fn popup_geometry_click_matches_draw() {
        // Message court (1 ligne) + un seul bouton « OK ».
        let raw = vec!["Salut".to_string()];
        let g = popup_geometry(320.0, 240.0, 1.0, &raw, "OK", "", fake_width);
        assert_eq!(g.lines, vec!["Salut".to_string()]);
        assert_eq!(g.buttons.len(), 1);
        // Bouton recentré avec le pas Vanilla (i1 = 110) : x = 105, y = 142.
        assert_eq!(g.buttons[0], [105.0, 142.0, 100.0, 20.0]);
        // Pour `count = 1`, `layout.button1` coïncide avec le rect dessiné.
        assert_eq!(g.layout.button1, g.buttons[0]);
        // L'ancien handler utilisait `popup_layout` (2 emplacements, i1 = 220) :
        // ses rects ne sont PAS ceux du dessin.
        let old = popup_layout(320.0, 240.0, 1.0, 1);
        assert_eq!(old.button1, [50.0, 142.0, 100.0, 20.0]);
        assert_eq!(old.button2, [160.0, 142.0, 100.0, 20.0]);

        // Zone 160..205 : dans le bouton dessiné (105..205) mais aussi dans
        // l'ancien `button2` (160..260) — l'ancien handler y déclenchait Cancel.
        assert_eq!(g.button_at(180.0, 152.0), Some(0));
        assert!(hit(old.button2, 180.0, 152.0));
        // Centre du bouton dessiné, hors des deux anciens rects (150..160).
        assert_eq!(g.button_at(155.0, 152.0), Some(0));
        assert!(!hit(old.button1, 155.0, 152.0));
        assert!(!hit(old.button2, 155.0, 152.0));
        // Hors bouton.
        assert_eq!(g.button_at(20.0, 152.0), None);
        assert_eq!(g.button_at(180.0, 20.0), None);

        // Deux boutons : rects = button1 / button2 du layout, chacun sa zone.
        let g2 = popup_geometry(320.0, 240.0, 1.0, &raw, "Accept", "Cancel", fake_width);
        assert_eq!(g2.buttons.len(), 2);
        assert_eq!(g2.buttons[0], g2.layout.button1);
        assert_eq!(g2.buttons[1], g2.layout.button2);
        assert_eq!(g2.button_at(100.0, 152.0), Some(0));
        assert_eq!(g2.button_at(210.0, 152.0), Some(1));
        assert_eq!(g2.button_at(155.0, 152.0), None);
    }

    /// Le nombre de lignes redécoupées est le même des deux côtés : le layout est
    /// calculé sur `geometry.lines.len()` (pas sur les lignes brutes).
    #[test]
    fn popup_geometry_wraps_before_layout() {
        // 30 caractères × 6 px = 180 px > i1 (110 px) → 2 lignes.
        let raw = vec!["AAAAAAAAAAAAAAAAAAAAAAAAAAAAAA".to_string()];
        let g = popup_geometry(320.0, 240.0, 1.0, &raw, "OK", "", fake_width);
        assert_eq!(g.lines.len(), 2);
        assert_eq!(g.lines[0].len(), 18, "18 × 6 = 108 ≤ 110");
        // contentTop = (int)(120 − 2×9/2) = 111 ; buttonY = 111 + 18 + 18 = 147.
        assert_eq!(g.layout.message_y, 111.0);
        assert_eq!(g.layout.title_y, 93.0);
        assert_eq!(g.buttons[0][1], 147.0);
        // Le clic suit ce button_y (et pas celui des lignes brutes : 142..162).
        assert_eq!(g.button_at(155.0, 157.0), Some(0));
        assert_eq!(g.button_at(155.0, 165.0), Some(0), "bas du nouveau rect");
        assert_eq!(
            g.button_at(155.0, 144.0),
            None,
            "ancien button_y (142), périmé"
        );

        // Un texte multi-paragraphes (`\n\n`, comme le message d'avertissement)
        // conserve la ligne vide : même découpe que `MultiLineLabel`.
        let raw2 = vec!["Deux\n\nlignes".to_string()];
        let g2 = popup_geometry(320.0, 240.0, 1.0, &raw2, "OK", "", fake_width);
        assert_eq!(
            g2.lines,
            vec!["Deux".to_string(), String::new(), "lignes".to_string()]
        );
    }

    /// Titre de l'avertissement graphique → rouge (0xFF5555).
    #[test]
    fn graphics_warning_title_is_red() {
        assert!(is_graphics_warning_title(GRAPHICS_WARNING_TITLE_FALLBACK));
        let translated = crate::minecraft_data::lang(GRAPHICS_WARNING_TITLE_KEY);
        if !translated.is_empty() {
            assert!(is_graphics_warning_title(translated));
        }
        assert!(!is_graphics_warning_title("Autre titre"));
        assert_eq!(POPUP_TITLE_RED, [1.0, 85.0 / 255.0, 85.0 / 255.0, 1.0]);
    }

    /// `wrap_lines` (pixels) et son cœur `wrap_lines_px` donnent la même découpe.
    #[test]
    fn wrap_lines_px_core_matches_pixels() {
        let text = "un deux trois quatre cinq six sept huit neuf dix";
        let lines = wrap_lines_px(text, 60.0, fake_width);
        // 6 px/car : chaque ligne tient en 10 caractères (60 px).
        assert!(lines.len() > 1);
        for l in &lines {
            assert!(fake_width(l) <= 60.0, "{l}");
        }
        assert_eq!(lines.join(" "), text);
    }
}
