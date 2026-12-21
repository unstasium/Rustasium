// ui/screens/keybinds/mod.rs — Écran « Key Binds » (portage fidèle de KeyBindsScreen / KeyBindsList 1.20.1)
//
// Géométrie Vanilla exacte (en pixels GUI, ×scale pour le rendu) :
//   KeyBindsScreen.init() :
//     - Reset Keys : (width/2 − 155, height − 29, 150×20)   [controls.resetAll]
//     - Done       : (width/2 − 155 + 160, height − 29, 150×20)  [gui.done]
//   KeyBindsScreen.render() :
//     - titre « Key Binds » centré en (width/2, 8)
//   KeyBindsList : ContainerObjectSelectionList(width + 45, height, 20, height − 32, 20)
//     - x0 = 0, x1 = width + 45, y0 = 20, y1 = height − 32, pas (itemHeight) = 20
//     - rowWidth = 220 + 32 = 252, rowLeft = (width + 45)/2 − 252/2 + 2   (x0 = 0)
//     - rowTop(i) = y0 + 4 − scroll + i*20                (headerHeight = 0)
//     - scrollbar à x = (width + 45)/2 + 124 + 15
//   KeyBindsList.KeyEntry.render() :
//     - description : x = rowLeft + 90 − maxNameWidth, y = top + (20−4)/2 − 9/2 = top + 4
//     - touche      : bouton 75×20 à (rowLeft + 105, top)
//     - reset       : bouton 50×20 à (rowLeft + 190, top), actif si ≠ défaut
//     - collision   : barre rouge 3 px à (touche.x − 6, top + 2 … top + 18)
//     - sélection   : message « > <touche> < » jaune (touche blanche soulignée)
//   KeyBindsList.CategoryEntry.render() :
//     - nom de catégorie centré en (width/2, top + 16 − 9 − 1 = top + 6)
//
// Câblage (comme en Vanilla) :
//   - clic sur le bouton « touche » d'une ligne → `selected = Some(index)` (selectedKey) ;
//     la prochaine touche pressée appelle `set_key(index, touche)` (256/Escape → non lié) ;
//   - clic sur « Reset » d'une ligne → `set_key(index, BINDINGS[index].1)` ;
//   - clic sur « Reset Keys » → `reset_keys()` (toutes les touches par défaut) ;
//   - clic sur « Done » → retour à l'écran précédent (Controls).
//
// Données, catégories et état runtime : `crate::data::binds`.

mod draw;
#[cfg(test)]
mod tests;

pub use draw::{draw_keybinds, draw_keybinds_in_game};

use crate::data::binds::tr;

// ─────────────────────────── Géométrie de la liste ───────────────────────────

/// Largeur de ligne : `KeyBindsList.getRowWidth()` = 220 + 32.
pub const ROW_WIDTH: i32 = 252;
/// Pas des lignes : `itemHeight` = 20.
pub const ITEM_HEIGHT: i32 = 20;

/// `y0` de la liste (KeyBindsList : 20).
pub fn list_y0() -> i32 {
    20
}

/// `y1` de la liste (KeyBindsList : height − 32).
pub fn list_y1(height: i32) -> i32 {
    height - 32
}

/// `AbstractSelectionList.getRowLeft()` : x0 + width/2 − rowWidth/2 + 2
/// avec x0 = 0 et width = gw + 45 (`KeyBindsList`).
pub fn row_left(gw: f32) -> i32 {
    let width = gw as i32 + 45;
    width / 2 - ROW_WIDTH / 2 + 2
}

/// `AbstractSelectionList.getRowTop(i)` (headerHeight = 0).
pub fn row_top(scroll: f64, i: usize, height: i32) -> i32 {
    let _ = height;
    list_y0() + 4 - scroll as i32 + (i as i32) * ITEM_HEIGHT
}

/// `AbstractSelectionList.getMaxScroll()`.
pub fn max_scroll(n_rows: usize, height: i32) -> f64 {
    let content = (n_rows as i32) * ITEM_HEIGHT;
    let inner = (list_y1(height) - list_y0()) - 4;
    (content - inner).max(0) as f64
}

/// `KeyBindsList.getScrollbarPosition()` = width/2 + 124 + 15 (width = gw + 45).
pub fn scrollbar_x(gw: f32) -> i32 {
    (gw as i32 + 45) / 2 + 124 + 15
}

/// Rectangle (px) du bouton « touche » d'une ligne (75×20 à rowLeft + 105).
pub fn change_rect(scale: f32, gw: f32, top: i32) -> [f32; 4] {
    [
        (row_left(gw) + 105) as f32 * scale,
        top as f32 * scale,
        75.0 * scale,
        20.0 * scale,
    ]
}

/// Rectangle (px) du bouton « Reset » d'une ligne (50×20 à rowLeft + 190).
pub fn reset_rect(scale: f32, gw: f32, top: i32) -> [f32; 4] {
    [
        (row_left(gw) + 190) as f32 * scale,
        top as f32 * scale,
        50.0 * scale,
        20.0 * scale,
    ]
}

// ─────────────────────────────── Layout ─────────────────────────────────────

/// Layout de `KeyBindsScreen` (rects en pixels = GUI × scale).
pub struct KeyBindsLayout {
    /// Ordonnée du titre centré (`KeyBindsScreen.render` : y = 8).
    pub title_y: f32,
    /// Zone de liste [x, y, w, h] : x0 = 0 … x1 = width + 45, y0 = 20, y1 = height − 32.
    pub list: [f32; 4],
    /// Bouton « Reset Keys » (150×20) à (width/2 − 155, height − 29).
    pub reset: [f32; 4],
    /// Bouton « Done » (150×20) à (width/2 − 155 + 160, height − 29).
    pub done: [f32; 4],
}

/// Reproduit `KeyBindsScreen.init()` / `KeyBindsScreen.render()`.
pub fn keybinds_layout(gw: f32, gh: f32, scale: f32) -> KeyBindsLayout {
    let r = |x: f32, y: f32, w: f32, h: f32| [x * scale, y * scale, w * scale, h * scale];
    KeyBindsLayout {
        title_y: 8.0 * scale,
        // La liste déborde de 45 px à droite (blit Vanilla x0..x1 = 0..width+45).
        list: r(
            0.0,
            list_y0() as f32,
            gw + 45.0,
            (list_y1(gh as i32) - list_y0()) as f32,
        ),
        reset: r(gw / 2.0 - 155.0, gh - 29.0, 150.0, 20.0),
        done: r(gw / 2.0 - 155.0 + 160.0, gh - 29.0, 150.0, 20.0),
    }
}

/// Titre de l'écran (`controls.keybinds.title`, sinon `controls.keybinds`).
pub fn screen_title() -> &'static str {
    tr(
        "controls.keybinds.title",
        tr("controls.keybinds", "Key Binds"),
    )
}
