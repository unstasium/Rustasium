// telemetry/mod.rs - Écran « Telemetry Data Collection » (portage fidèle 1.20.1 de
// `client/gui/screens/telemetry/TelemetryInfoScreen.java` + `TelemetryEventWidget.java`).
//
// Organisation : ce module (géométrie, constantes, découpe de texte), `draw.rs`
// (dessin : `draw_telemetry`, `draw_event_widget`) et `tests.rs` (tests).
//
// Géométrie Vanilla (unités GUI ; `gw`/`gh` = largeur/hauteur en unités GUI,
// `scale` = pixels par unité GUI, rects renvoyés en pixels = GUI × scale).
//
// L'écran monte un FrameLayout (padding 8 sur tous côtés, minHeight = hauteur) contenant :
//   - une GridLayout `grid` (1 colonne ; cellules `alignHorizontallyCenter` + `paddingBottom(8)`),
//     ancrée en haut (align 0.5/0.0) : rangées titre (StringWidget, h = 9), description
//     (MultiLineTextWidget centré, maxWidth = largeur - 16, h = lignes × 9), rangée de boutons
//     `twoButtonContainer` (150×20, paddingHorizontal 4 → 316 de large) et TelemetryEventWidget ;
//   - une GridLayout `grid2` (même twoButtonContainer) ancrée en bas (align 0.5/1.0).
//
// Le moteur de layout Java donne (dérivation exacte, `a`/`b` itérés par arrangeElements) :
//   col_w    = max(largeur(titre), largeur_max_ligne(description), 316)   // colonne de la grille
//   frame_w  = col_w + 16                                                 // + padding 8 ×2
//   shift_x  = (int)((gw - frame_w) / 2)      // FrameLayout.alignInRectangle(..., 0.5, 0.0)
//   grid_x   = (int)((frame_w - col_w) / 2) + shift_x = 8 + shift_x
//   grid_y   = 8                              // setY(align 0.0, padding 8) → 8
//   titre    : y = 8,               x = grid_x + (col_w - titre_w)/2 (tronqué)
//   descr.   : y = 25,  centre x = grid_x + (col_w - desc_w)/2 + desc_w/2   (divisions entières)
//   rangée 2 : y = 25 + desc_h + 8  ; boutons x = row_x + 4 et row_x + 162,
//              row_x = grid_x + (col_w - 316)/2 (tronqué) = position de `twoButtonContainer`
//   widget   : x = grid_x + (col_w - (gw - 40))/2, y = 61 + desc_h,
//              w = gw - 40, h = gh - 97 - desc_h   // construit AVANT le 2e arrangeElements
//   rangée du bas : y = gh - 28     ; privacy x = row_x + 4, done x = row_x + 162
// (97 = 28 [bas] + 53 [marge au-dessus du widget] + 16 [marge sous le widget].)
//
// La description et les textes du widget sont découpés avec `Font.width`
// (table de largeurs `render::gui::char_width`), sans dépendre des assets.
//
// Câblage nécessaire (hors module) :
//   * `telemetry_layout(gw, gh, scale)` à l'ouverture / au redimensionnement ;
//   * `draw_telemetry(...)` entre les autres écrans (avant les boutons de bas d'écran) ;
//   * clics : give_feedback → ConfirmLinkScreen("https://aka.ms/javafeedback?ref=game"),
//     open_data → ouvrir le dossier de télémétrie, privacy → basculer le niveau
//     (TelemetryOptInExtra : minimal ↔ all), done / ESC → écran précédent ;
//   * molette dans `widget` : défilement de `scrollRate()` = 9.0 unités GUI par cran.

mod draw;
#[cfg(test)]
mod tests;

pub use draw::draw_telemetry;

use crate::minecraft_data::lang;
use crate::render::gui::char_width;

// ---------------------------------------------------------------------------
// Constantes de géométrie (unités GUI)
// ---------------------------------------------------------------------------

/// `TelemetryInfoScreen.PADDING` (padding du FrameLayout et paddingBottom des cellules).
pub const PADDING: f32 = 8.0;
/// Hauteur d'une ligne de texte : `MultiLineTextWidget` / `MultiLineLabel` (9).
pub const LINE_HEIGHT: f32 = 9.0;
/// Boutons des `twoButtonContainer` (Button.Builder par défaut : 150×20).
pub const BUTTON_W: f32 = 150.0;
/// Hauteur des boutons Vanilla (150×20).
pub const BUTTON_H: f32 = 20.0;
/// Écart entre les deux boutons d'une rangée (4 + 4 de `paddingHorizontal(4)`).
pub const BUTTON_GAP: f32 = 8.0;
/// Largeur totale d'un `twoButtonContainer` : 316.
pub const BUTTON_ROW_W: f32 = BUTTON_W * 2.0 + BUTTON_GAP * 2.0;
/// Marge de la description : `MultiLineTextWidget.setMaxWidth(width - 16)`.
pub const MAX_WIDTH_MARGIN: f32 = 16.0;
/// Règle de découpe des textes : `maxWidth = width - 64` (HEADER_HORIZONTAL_PADDING ×2).
pub const HEADER_PAD: f32 = 32.0;
/// Marge latérale du panneau : `new TelemetryEventWidget(..., this.width - 40, ...)`.
pub const WIDGET_MARGIN: f32 = 40.0;
/// `AbstractScrollWidget.INNER_PADDING` (contenu décalé de 4 et rétréci de 8).
pub const WIDGET_INNER_PADDING: f32 = 4.0;

// Couleurs (ARGB Vanilla) ---------------------------------------------------
/// Blanc 0xFFFFFF (texte).
pub const COLOR_WHITE: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
/// `ChatFormatting.GRAY` = 0xAAAAAA (description et descriptions d'événements).
pub const COLOR_GRAY: [f32; 4] = [0.666_666_7, 0.666_666_7, 0.666_666_7, 1.0];

// ---------------------------------------------------------------------------
// Layout
// ---------------------------------------------------------------------------

/// Positions de `TelemetryInfoScreen` (en pixels écran = GUI × scale).
///
/// Noms alignés sur les boutons réels du Java :
/// `give_feedback` = « Give Feedback », `open_data` = « Open My Data »,
/// `privacy` = bascule `options.telemetry.button` (« Data Collection : … »),
/// `done` = « Done ».
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TelemetryLayout {
    /// Ordonnée du titre (`StringWidget`, rangée 0) en pixels.
    pub title_y: f32,
    /// Abscisse du titre (le StringWidget a exactement la largeur du texte).
    pub title_x: f32,
    /// Ordonnée de la première ligne de la description (rangée 1) en pixels.
    pub description_y: f32,
    /// Abscisse du centre du bloc de description (`renderCentered` :
    /// `x + getWidth() / 2`, division entière).
    pub description_cx: f32,
    /// Rect du panneau `TelemetryEventWidget` (`width - 40` de large).
    pub widget: [f32; 4],
    /// Rect du bouton « Give Feedback » (`telemetry_info.button.give_feedback`).
    pub give_feedback: [f32; 4],
    /// Rect du bouton « Open My Data » (`telemetry_info.button.show_data`).
    pub open_data: [f32; 4],
    /// Rect de la bascule `options.telemetry.button` (état courant).
    pub privacy: [f32; 4],
    /// Rect du bouton « Done » (`gui.done`).
    pub done: [f32; 4],
}

/// `(int)` Java : troncature vers zéro (le layout Vanilla calcule en entiers).
pub(crate) fn jint(v: f32) -> f32 {
    (v as i32) as f32
}

/// Aire d'un rect en unités GUI → pixels écran.
fn rect_px(x: f32, y: f32, w: f32, h: f32, scale: f32) -> [f32; 4] {
    [x * scale, y * scale, w * scale, h * scale]
}

/// Largeur d'un texte au sens `Font.width` (mêmes avances que la table de `render::gui`).
pub fn gui_text_width(text: &str) -> f32 {
    text.chars().map(|c| char_width(c) as f32).sum()
}

/// Découpe `text` à `max_w` unités GUI comme `Font.split` : retour aux espaces,
/// sauts de ligne explicites (`\n`) respectés, mots trop longs coupés caractère par caractère.
pub fn wrap_text(text: &str, max_w: f32) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    if text.is_empty() {
        return lines;
    }
    for paragraph in text.split('\n') {
        let mut current = String::new();
        for word in paragraph.split_whitespace() {
            let candidate = if current.is_empty() {
                word.to_string()
            } else {
                format!("{current} {word}")
            };
            if gui_text_width(&candidate) <= max_w {
                current = candidate;
            } else {
                if !current.is_empty() {
                    lines.push(std::mem::take(&mut current));
                }
                if gui_text_width(word) > max_w {
                    let mut piece = String::new();
                    for ch in word.chars() {
                        let cand = format!("{piece}{ch}");
                        if !piece.is_empty() && gui_text_width(&cand) > max_w {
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

/// Layout pour le titre et la description réels (`lang`) de l'écran.
pub fn telemetry_layout(gw: f32, gh: f32, scale: f32) -> TelemetryLayout {
    let desc_lines = wrap_text(
        lang("telemetry_info.screen.description"),
        gw - MAX_WIDTH_MARGIN,
    );
    let desc_w = desc_lines
        .iter()
        .map(|l| gui_text_width(l))
        .fold(0.0f32, f32::max);
    let desc_h = desc_lines.len() as f32 * LINE_HEIGHT;
    let title_w = gui_text_width(lang("telemetry_info.screen.title"));
    telemetry_layout_sized(gw, gh, scale, title_w, desc_w, desc_h)
}

/// Cœur du layout (métriques de texte fournies) — fidèle à `init()` du Java.
///
/// * `title_w` : largeur du titre (`Font.width(title)`) ;
/// * `desc_w`  : largeur de la plus large ligne de description ;
/// * `desc_h`  : hauteur de la description (lignes × 9).
pub fn telemetry_layout_sized(
    gw: f32,
    gh: f32,
    scale: f32,
    title_w: f32,
    desc_w: f32,
    desc_h: f32,
) -> TelemetryLayout {
    // FrameLayout : largeur = max(filles) ; minHeight = hauteur écran.
    let col_w = title_w.max(desc_w).max(BUTTON_ROW_W);
    let frame_w = col_w + 2.0 * PADDING;
    // alignInRectangle(framelayout, 0, 0, gw, gh, 0.5, 0.0).
    let shift_x = jint((gw - frame_w) * 0.5);
    let grid_x = jint((frame_w - col_w) * 0.5) + shift_x;
    let grid_y = PADDING;

    // Rangée 0 : titre (StringWidget, largeur = largeur du texte).
    let title_x = grid_x + jint((col_w - title_w) * 0.5);
    let title_y = grid_y;

    // Rangée 1 : description centrée (cellule centrée, puis `renderCentered`).
    let desc_x = grid_x + jint((col_w - desc_w) * 0.5);
    let description_cx = desc_x + (desc_w * 0.5).floor();
    let description_y = grid_y + LINE_HEIGHT + PADDING;

    // Rangée 2 : `twoButtonContainer` (316 de large) centré dans la colonne.
    let row_x = grid_x + jint((col_w - BUTTON_ROW_W) * 0.5);
    let row2_y = description_y + desc_h + PADDING;
    let give_feedback = rect_px(row_x + 4.0, row2_y, BUTTON_W, BUTTON_H, scale);
    let open_data = rect_px(
        row_x + 4.0 + BUTTON_W + BUTTON_GAP,
        row2_y,
        BUTTON_W,
        BUTTON_H,
        scale,
    );

    // Rangée 3 : panneau d'événements (hauteur figée par le 1er arrangeElements).
    let widget_w = gw - WIDGET_MARGIN;
    let widget_h = gh - 97.0 - desc_h;
    let widget_x = grid_x + jint((col_w - widget_w) * 0.5);
    let widget = rect_px(
        widget_x,
        row2_y + BUTTON_H + PADDING,
        widget_w,
        widget_h,
        scale,
    );

    // Rangée du bas (`grid2`, ancrée à gh - 8 - 20).
    let bottom_y = gh - BUTTON_H - PADDING;
    let privacy = rect_px(row_x + 4.0, bottom_y, BUTTON_W, BUTTON_H, scale);
    let done = rect_px(
        row_x + 4.0 + BUTTON_W + BUTTON_GAP,
        bottom_y,
        BUTTON_W,
        BUTTON_H,
        scale,
    );

    TelemetryLayout {
        title_y: title_y * scale,
        title_x: title_x * scale,
        description_y: description_y * scale,
        description_cx: description_cx * scale,
        widget,
        give_feedback,
        open_data,
        privacy,
        done,
    }
}
