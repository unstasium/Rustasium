// experiments.rs - Écran « Experiments » (portage de `ExperimentsScreen.java` 1.20.1).
//
// Géométrie Vanilla (unités GUI ; `width`/`height` = gw/gh, `scale` = pixels par unité GUI) :
//   HeaderAndFooterLayout : en-tête 36, pied 36 ; contenu = (0, 36, width, height − 72),
//     réglage par défaut des enfants align (0.5, 0.0) + paddingTop 30.
//   Titre (StringWidget `selectWorld.experiments`) : centré dans l'en-tête 36, hauteur 9
//     → y = round((36 − 9) / 2) = 14, x = (width − largeur) / 2.
//   Contenu (GridLayout 1 colonne, largeur max 310, x = width/2 − 155, y = 36 + 30 = 66) :
//     - avertissement rouge (`selectWorld.experiments.info`) : MultiLineTextWidget maxWidth 310,
//       paddingBottom 15 (le SwitchGrid commence donc à 66 + 9×lignes + 15) ;
//     - SwitchGrid : colonne 0 = 266 (= 310 − 44), colonne 1 = 44, rowSpacing 4.
//       Chaque pack occupe 2 rangées (hauteurs 20 puis 14, toujours 14 grâce à
//       `withInfoUnderneath(2, true)`) ; pas vertical = 46 entre mêmes rangées → 42 par pack :
//         · libellé  (StringWidget align left) : (grid_x, rangée + 6)
//         · bouton ON/OFF (CycleButton 44×20, `displayOnlyValue`) : (grid_x + 266, rangée)
//         · description (MultiLineTextWidget 2 lignes max, grise) : (grid_x, rangée + 24)
//   Pied : GridLayout 2 boutons de 150, columnSpacing 10, centré dans (0, height − 36, width, 36) :
//     Done   = (width/2 − 155, height − 28, 150, 20)
//     Cancel = (width/2 − 155 + 160, height − 28, 150, 20)
//   Rendu (`ExperimentsScreen.render`) : dirt teinté 0.25 (renderBackground), puis
//   `options_background` teinté 0.125 sur la zone de contenu (y ∈ [36, height − 36]).
//
// Libellés : `selectWorld.experiments` (titre), `selectWorld.experiments.info` (rouge
// ChatFormatting.RED = 0xFF5555), `options.on` / `options.off` (bouton), `gui.done`,
// `gui.cancel` ; titre de pack : `dataPack.<id>.name` si la clé existe, sinon son titre.

use crate::menu::{draw_button_labeled, draw_dirt_background, hit};
use crate::render::gui::{GuiRenderer, WHITE};

/// Largeur du contenu principal (`MAIN_CONTENT_WIDTH`).
pub const MAIN_CONTENT_WIDTH: f32 = 310.0;
/// Largeur d'un bouton ON/OFF (`CycleButton` du SwitchGrid).
pub const SWITCH_WIDTH: f32 = 44.0;
/// Hauteur d'en-tête / de pied (`HeaderAndFooterLayout(..., 36)`).
const HEADER_HEIGHT: f32 = 36.0;
const FOOTER_HEIGHT: f32 = 36.0;
/// Marge haute du contenu (`paddingTop(30)`).
const CONTENT_MARGIN_TOP: f32 = 30.0;
/// Espacement vertical entre rangées du SwitchGrid (`withRowSpacing(4)`).
const ROW_SPACING: f32 = 4.0;
/// Hauteur d'une ligne de texte (`Font.lineHeight`).
const LINE_HEIGHT: f32 = 9.0;

/// Un pack expérimental affiché par l'écran.
#[derive(Debug, Clone, PartialEq)]
pub struct ExperimentPack {
    /// Identifiant du pack (`Pack.getId()`), sert à résoudre `dataPack.<id>.name`.
    pub id: String,
    /// Titre du pack (`getTitle()`), utilisé si la clé de traduction est absente.
    pub title: String,
    /// Description (`getDescription()`), affichée sur 2 lignes maximum.
    pub description: String,
    /// État de la case ON/OFF (`packs.getBoolean(pack)`).
    pub enabled: bool,
}

/// Positions d'une ligne de pack (pixels écran).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExperimentRow {
    /// Position du libellé (StringWidget aligné à gauche), texte à cette ordonnée.
    pub label: [f32; 2],
    /// Rect du bouton ON/OFF (CycleButton 44×20).
    pub switch: [f32; 4],
    /// Position de la première ligne de la description (2 lignes de 9 px max).
    pub info: [f32; 2],
}

/// Layout de `ExperimentsScreen` (unités GUI × `scale`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExperimentsLayout {
    /// Ordonnée du titre d'en-tête : round((36 − 9) / 2) = 14.
    pub title_y: f32,
    /// Zone de contenu assombrie à 0.125 : (0, 36, width, height − 72).
    pub content: [f32; 4],
    /// Origine du GridLayout de contenu : (width/2 − 155, 66) — l'avertissement rouge
    /// est dessiné à cette position, la liste des packs commence `9×lignes + 15` plus bas.
    pub grid: [f32; 2],
    /// Bouton `gui.done` : (width/2 − 155, height − 28, 150, 20).
    pub done: [f32; 4],
    /// Bouton `gui.cancel` : (width/2 + 5, height − 28, 150, 20).
    pub cancel: [f32; 4],
}

impl ExperimentsLayout {
    /// Ligne du pack `i` (`info_lines` = nombre de lignes du texte d'avertissement,
    /// qui décale toute la liste ; chaque pack avance de 42 px).
    pub fn row(&self, scale: f32, info_lines: usize, i: usize) -> ExperimentRow {
        // Origine du SwitchGrid : sous l'avertissement (hauteur `9×lignes`) + paddingBottom 15.
        let top = self.grid[1] + (info_lines as f32 * LINE_HEIGHT + 15.0) * scale;
        // Rangée du libellé du pack i : rowSpacing initial 4, puis 42 par pack.
        let label_row = top + (ROW_SPACING + 42.0 * i as f32) * scale;
        // Texte du libellé centré verticalement dans la rangée de 20 : round((20 − 9)/2) = 6.
        let info_row = top + (24.0 + 42.0 * i as f32) * scale;
        ExperimentRow {
            label: [self.grid[0], label_row + 6.0 * scale],
            switch: [
                self.grid[0] + 266.0 * scale,
                label_row,
                SWITCH_WIDTH * scale,
                20.0 * scale,
            ],
            info: [self.grid[0], info_row],
        }
    }
}

fn rect_u(x: f32, y: f32, w: f32, h: f32, scale: f32) -> [f32; 4] {
    [x * scale, y * scale, w * scale, h * scale]
}

/// Layout de `ExperimentsScreen` pour une fenêtre `gw × gh` (unités GUI).
pub fn experiments_layout(gw: f32, gh: f32, scale: f32) -> ExperimentsLayout {
    let gx = gw / 2.0 - MAIN_CONTENT_WIDTH / 2.0;
    ExperimentsLayout {
        title_y: 14.0 * scale,
        content: rect_u(
            0.0,
            HEADER_HEIGHT,
            gw,
            gh - HEADER_HEIGHT - FOOTER_HEIGHT,
            scale,
        ),
        grid: [(gx) * scale, (HEADER_HEIGHT + CONTENT_MARGIN_TOP) * scale],
        done: rect_u(gx, gh - 28.0, 150.0, 20.0, scale),
        cancel: rect_u(gx + 160.0, gh - 28.0, 150.0, 20.0, scale),
    }
}

/// `getHumanReadableTitle(Pack)` : `dataPack.<id>.name` si la clé existe, sinon `title`.
pub fn pack_title(id: &str, title: &str) -> String {
    let key = format!("dataPack.{}.name", id);
    if crate::minecraft_data::lang_exists(&key) {
        crate::minecraft_data::lang(&key).to_string()
    } else {
        title.to_string()
    }
}

/// Découpe un texte sur `max_gui_w` unités GUI (équivalent pratique de `Font.split`).
fn wrap(gui: &GuiRenderer, text: &str, max_gui_w: f32, scale: f32) -> Vec<String> {
    let max_px = max_gui_w * scale;
    let mut lines: Vec<String> = Vec::new();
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
                // Mot trop long : coupe caractère par caractère (comme `Font.split`).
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

/// Dessine `ExperimentsScreen` : fond dirt, titre, avertissement rouge, liste de packs
/// (libellé + description grise + bouton ON/OFF) et boutons Done / Cancel.
pub fn draw_experiments(
    gui: &mut GuiRenderer,
    scale: f32,
    l: &ExperimentsLayout,
    packs: &[ExperimentPack],
    mouse: (f32, f32),
) {
    let (sw, _sh) = gui.screen;

    // `renderBackground` (dirt teinté 0.25) puis blit `options_background` teinté 0.125
    // sur la zone de contenu (ExperimentsScreen.render).
    draw_dirt_background(gui, scale, 0.0);
    gui.draw_tiled_region(
        "minecraft_textures_gui_options_background",
        l.content,
        32.0 * scale,
        [0.125, 0.125, 0.125, 1.0],
    );

    // Titre (StringWidget centré dans l'en-tête, blanc).
    let title = crate::minecraft_data::lang("selectWorld.experiments");
    let tw = gui.text_width(title, scale);
    gui.draw_text(title, (sw - tw) / 2.0, l.title_y, scale, WHITE);

    // Avertissement rouge (MultiLineTextWidget maxWidth 310, ChatFormatting.RED).
    let info = crate::minecraft_data::lang("selectWorld.experiments.info");
    let info_lines = wrap(gui, info, MAIN_CONTENT_WIDTH, scale);
    for (k, line) in info_lines.iter().enumerate() {
        gui.draw_text(
            line,
            l.grid[0],
            l.grid[1] + k as f32 * LINE_HEIGHT * scale,
            scale,
            [1.0, 0.333, 0.333, 1.0],
        );
    }

    // Liste des packs : libellé (blanc), description (grise, 2 lignes max), bouton ON/OFF.
    for (i, pack) in packs.iter().enumerate() {
        let row = l.row(scale, info_lines.len(), i);
        let label = pack_title(&pack.id, &pack.title);
        gui.draw_text(&label, row.label[0], row.label[1], scale, WHITE);
        let desc_lines = wrap(gui, &pack.description, 266.0, scale);
        for (k, line) in desc_lines.iter().take(2).enumerate() {
            gui.draw_text(
                line,
                row.info[0],
                row.info[1] + k as f32 * LINE_HEIGHT * scale,
                scale,
                [0.667, 0.667, 0.667, 1.0],
            );
        }
        let value = crate::minecraft_data::lang(if pack.enabled {
            "options.on"
        } else {
            "options.off"
        });
        draw_button_labeled(
            gui,
            row.switch,
            value,
            hit(row.switch, mouse.0, mouse.1),
            false,
            scale,
        );
    }

    // Pied de page (CommonComponents.GUI_DONE / GUI_CANCEL).
    draw_button_labeled(
        gui,
        l.done,
        crate::minecraft_data::lang("gui.done"),
        hit(l.done, mouse.0, mouse.1),
        false,
        scale,
    );
    draw_button_labeled(
        gui,
        l.cancel,
        crate::minecraft_data::lang("gui.cancel"),
        hit(l.cancel, mouse.0, mouse.1),
        false,
        scale,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn experiments_layout_320x240() {
        let l = experiments_layout(320.0, 240.0, 1.0);
        // En-tête 36 (titre y = round((36−9)/2) = 14), pied 36.
        assert_eq!(l.title_y, 14.0);
        assert_eq!(l.content, [0.0, 36.0, 320.0, 168.0]);
        // Contenu en colonne de 310 centrée à x = 320/2 − 155 = 5, y = 36 + 30 = 66.
        assert_eq!(l.grid, [5.0, 66.0]);
        // Pied : Done (5, 212, 150, 20), Cancel (5 + 160, 212, 150, 20).
        assert_eq!(l.done, [5.0, 212.0, 150.0, 20.0]);
        assert_eq!(l.cancel, [165.0, 212.0, 150.0, 20.0]);

        // Avertissement sur 3 lignes (≈ le texte en_us à cette largeur) : SwitchGrid
        // à 66 + 27 + 15 = 108.
        let r0 = l.row(1.0, 3, 0);
        assert_eq!(r0.label, [5.0, 118.0]); // 108 + 4 + 6
        assert_eq!(r0.switch, [271.0, 112.0, 44.0, 20.0]); // 5 + 266, 108 + 4
        assert_eq!(r0.info, [5.0, 132.0]); // 108 + 24
                                           // Pas de 42 px par pack (20 + 4 + 14 + 4).
        let r1 = l.row(1.0, 3, 1);
        assert_eq!(r1.label, [5.0, 160.0]);
        assert_eq!(r1.switch, [271.0, 154.0, 44.0, 20.0]);
        assert_eq!(r1.info, [5.0, 174.0]);

        // L'échelle multiplie toutes les positions.
        let s2 = experiments_layout(320.0, 240.0, 2.0);
        assert_eq!(s2.title_y, 28.0);
        assert_eq!(s2.done, [10.0, 424.0, 300.0, 40.0]);
        assert_eq!(s2.cancel, [330.0, 424.0, 300.0, 40.0]);
    }
}
