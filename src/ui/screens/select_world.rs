// ui/screens/select_world.rs — SelectWorldScreen (liste des mondes solo).
//
// Porté de `SelectWorldScreen.java` + `WorldSelectionList.java` (1.20.1) :
// titre `selectWorld.title` (width/2, 8), recherche `selectWorld.search`
// (width/2 − 100, 22, 200, 20), liste `y0 = 48` → `height − 64` (pas de 36,
// largeur 270), boutons `selectWorld.select/create/edit/delete/recreate` +
// `gui.cancel` aux positions exactes du Java.
//
// Scroll : `AbstractSelectionList` (molette : `itemHeight / 2` = 18 px par cran,
// borné à `getMaxScroll = max(0, n·36 − (liste − 4))`). `gui.rs` (hors
// périmètre) appelle `draw_select_world` avec `0.0` en dur : l'App pousse la
// valeur réelle via [`set_world_scroll`] (surcharge ignorée par les appels
// directs, donc les tests passent leur propre valeur).
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::render::gui::GuiRenderer;
use crate::ui::{draw_button_labeled, draw_dirt_background, draw_list_area, hit, lang_or, WHITE};

/// Layout de `SelectWorldScreen` (coordonnées Vanilla exactes).
pub struct SelectWorldLayout {
    pub title_y: f32,
    pub search: [f32; 4],
    pub list: [f32; 4],
    pub select: [f32; 4],
    pub create: [f32; 4],
    pub edit: [f32; 4],
    pub delete: [f32; 4],
    pub recreate: [f32; 4],
    pub cancel: [f32; 4],
}

pub fn select_world_layout(gw: f32, gh: f32, scale: f32) -> SelectWorldLayout {
    let r = |x: f32, y: f32, w: f32, h: f32| [x * scale, y * scale, w * scale, h * scale];
    SelectWorldLayout {
        title_y: 8.0 * scale,
        search: r(gw / 2.0 - 100.0, 22.0, 200.0, 20.0),
        list: r(0.0, 48.0, gw, gh - 64.0 - 48.0),
        select: r(gw / 2.0 - 154.0, gh - 52.0, 150.0, 20.0),
        create: r(gw / 2.0 + 4.0, gh - 52.0, 150.0, 20.0),
        edit: r(gw / 2.0 - 154.0, gh - 28.0, 72.0, 20.0),
        delete: r(gw / 2.0 - 76.0, gh - 28.0, 72.0, 20.0),
        recreate: r(gw / 2.0 + 4.0, gh - 28.0, 72.0, 20.0),
        cancel: r(gw / 2.0 + 82.0, gh - 28.0, 72.0, 20.0),
    }
}

/// Champ de saisie Vanilla (EditBox) : fond noir, bordure, texte + placeholder.
///
/// `EditBox.renderWidget` : la bordure est **hors** du widget
/// (`x−1 … x+width+1`, couleur `-6250336` ou blanche si focalisé), le fond noir
/// occupe exactement le rectangle, le texte commence à `x+4` et le hint
/// (affiché seulement vide et non focalisé) hérite de la couleur du texte
/// (`0xE0E0E0`), sauf style explicite (`DARK_GRAY` pour la graine).
pub fn draw_edit_box(
    gui: &mut GuiRenderer,
    scale: f32,
    rect: [f32; 4],
    text: &str,
    placeholder: &str,
    focused: bool,
) {
    draw_edit_box_styled(
        gui,
        scale,
        rect,
        text,
        placeholder,
        focused,
        [224.0 / 255.0, 224.0 / 255.0, 224.0 / 255.0, 1.0],
    );
}

/// Variante de [`draw_edit_box`] avec couleur de hint explicite (style
/// `ChatFormatting` du composant `setHint`, ex. `DARK_GRAY` pour la graine).
pub fn draw_edit_box_styled(
    gui: &mut GuiRenderer,
    scale: f32,
    rect: [f32; 4],
    text: &str,
    placeholder: &str,
    focused: bool,
    hint_color: [f32; 4],
) {
    let b = scale;
    let border = if focused {
        [1.0, 1.0, 1.0, 1.0]
    } else {
        [0.62, 0.62, 0.62, 1.0]
    };
    // Bordure `fill(x−1, y−1, x+w+1, y+h+1)` puis fond noir `fill(x, y, x+w, y+h)`.
    gui.draw_rect(
        [rect[0] - b, rect[1] - b, rect[2] + 2.0 * b, rect[3] + 2.0 * b],
        border,
    );
    gui.draw_rect(rect, [0.0, 0.0, 0.0, 1.0]);
    let ty = rect[1] + (rect[3] - 8.0 * scale) / 2.0;
    if text.is_empty() && !focused {
        gui.draw_text(
            placeholder,
            rect[0] + 4.0 * scale,
            ty,
            scale,
            hint_color,
        );
    } else {
        gui.draw_text(text, rect[0] + 4.0 * scale, ty, scale, WHITE);
        // Curseur clignotant (barre verticale 1 px, comme EditBox)
        let blink = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() / 500 % 2)
            .unwrap_or(0)
            == 0;
        if focused && blink {
            let cw = gui.text_width(text, scale);
            gui.draw_rect(
                [rect[0] + 4.0 * scale + cw, ty - scale, scale, 10.0 * scale],
                WHITE,
            );
        }
    }
}

/// Rectangle d'une entrée de la liste des mondes (pas de 36, largeur **270**, `rowLeft = w/2−133`).
///
/// Même géométrie que [`crate::ui::listentry::world_entry_rect`]
/// (`getRowTop = 48 + 4 − scroll + i·36`).
pub fn select_world_entry_rect(gw: f32, scale: f32, i: usize, scroll: f64) -> [f32; 4] {
    crate::ui::listentry::world_entry_rect(gw, i, scroll, scale)
}

/// Scroll maximal de la liste des mondes (`AbstractSelectionList.getMaxScroll`) :
/// `max(0, n·itemHeight − (y1 − y0 − 4))`, avec `y0 = 48` et `y1 = height − 64`.
pub fn select_world_max_scroll(entry_count: usize, gh: f32) -> f64 {
    let max_position = entry_count as f64 * crate::ui::listentry::ROW_HEIGHT as f64;
    let inner = (gh - 64.0) - 48.0 - 4.0;
    (max_position - inner as f64).max(0.0)
}

/// Pixels par cran de molette (`AbstractSelectionList.mouseScrolled` :
/// `itemHeight / 2`).
pub fn scroll_step() -> f64 {
    crate::ui::listentry::ROW_HEIGHT as f64 / 2.0
}

/// Scroll de la liste, poussé par l'App (`frame.rs`) — voir l'en-tête du module.
static WORLD_SCROLL: AtomicU64 = AtomicU64::new(0);
static WORLD_SCROLL_ACTIVE: AtomicBool = AtomicBool::new(false);

/// Publie le scroll réel de la liste (bits de `f64`) pour le prochain dessin.
pub fn set_world_scroll(scroll: f64) {
    WORLD_SCROLL.store(scroll.to_bits(), Ordering::Relaxed);
    WORLD_SCROLL_ACTIVE.store(true, Ordering::Relaxed);
}

/// Scroll effectif : la valeur publiée par l'App si elle existe, sinon le
/// paramètre (appels directs / tests).
fn effective_scroll(scroll: f64) -> f64 {
    if WORLD_SCROLL_ACTIVE.load(Ordering::Relaxed) {
        f64::from_bits(WORLD_SCROLL.load(Ordering::Relaxed))
    } else {
        scroll
    }
}

/// Dessine `SelectWorldScreen`.
pub fn draw_select_world(
    gui: &mut GuiRenderer,
    scale: f32,
    l: &SelectWorldLayout,
    search: &str,
    focused: bool,
    entries: &[(usize, String, String)],
    selected: Option<usize>,
    scroll: f64,
    mouse: (f32, f32),
) {
    let (sw, _sh) = gui.screen;
    let scroll = effective_scroll(scroll);
    draw_dirt_background(gui, scale, 0.0);
    // Zone de liste assombrie + séparateurs
    draw_list_area(gui, scale, l.list);
    // Titre en (width/2, 8) : `selectWorld.title`.
    let title = lang_or("selectWorld.title", "Select World");
    let tw = gui.text_width(&title, scale);
    gui.draw_text(&title, (sw - tw) / 2.0, l.title_y, scale, WHITE);
    // Entrées de la liste
    for (i, (orig, name, info)) in entries.iter().enumerate() {
        let r = select_world_entry_rect(sw / scale, scale, i, scroll);
        if !crate::listentry::row_visible(r[1], l.list[1], l.list[1] + l.list[3]) {
            continue;
        }
        let hovered = hit(r, mouse.0, mouse.1);
        let icon = format!("minecraft_textures_gui_world_icons_{}", orig);
        crate::listentry::draw_world_entry_icon(
            gui,
            scale,
            r,
            Some(icon.as_str()),
            name,
            info,
            selected == Some(*orig),
            hovered,
        );
    }
    crate::listentry::draw_list_overline(gui, scale, 0.0, l.list[1]);
    crate::listentry::draw_list_bottom_fade(gui, scale, 0.0, l.list[1] + l.list[3]);
    // Liste vide : aucun message (Vanilla n'affiche que la liste vide ;
    // le CreateWorld est ouvert directement par `SelectWorldScreen`).
    // Recherche : `selectWorld.search` sert seulement de message de narration,
    // pas de hint (`SelectWorldScreen.init` n'appelle pas `setHint`) : champ vide.
    draw_edit_box(gui, scale, l.search, search, "", focused);
    // Boutons (sélection/édit/recréer/suppr désactivés sans monde sélectionné).
    let has_sel = selected.is_some();
    let select = lang_or("selectWorld.select", "Play Selected World");
    let create = lang_or("selectWorld.create", "Create New World");
    let edit = lang_or("selectWorld.edit", "Edit");
    let delete = lang_or("selectWorld.delete", "Delete");
    let recreate = lang_or("selectWorld.recreate", "Re-Create");
    let cancel = lang_or("gui.cancel", "Cancel");
    draw_button_labeled(
        gui,
        l.select,
        &select,
        hit(l.select, mouse.0, mouse.1),
        !has_sel,
        scale,
    );
    draw_button_labeled(
        gui,
        l.create,
        &create,
        hit(l.create, mouse.0, mouse.1),
        false,
        scale,
    );
    draw_button_labeled(
        gui,
        l.edit,
        &edit,
        hit(l.edit, mouse.0, mouse.1),
        !has_sel,
        scale,
    );
    draw_button_labeled(
        gui,
        l.delete,
        &delete,
        hit(l.delete, mouse.0, mouse.1),
        !has_sel,
        scale,
    );
    draw_button_labeled(
        gui,
        l.recreate,
        &recreate,
        hit(l.recreate, mouse.0, mouse.1),
        !has_sel,
        scale,
    );
    draw_button_labeled(
        gui,
        l.cancel,
        &cancel,
        hit(l.cancel, mouse.0, mouse.1),
        false,
        scale,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `getMaxScroll` : n·36 − (y1 − y0 − 4), borné à 0.
    #[test]
    fn max_scroll_matches_vanilla() {
        // 320×240 : y0 = 48, y1 = 176 → inner = 176 − 48 − 4 = 124.
        assert_eq!(select_world_max_scroll(0, 240.0), 0.0);
        assert_eq!(
            select_world_max_scroll(3, 240.0),
            0.0,
            "3·36 < 124 → borné à 0"
        );
        assert_eq!(select_world_max_scroll(4, 240.0), 144.0 - 124.0);
        assert_eq!(select_world_max_scroll(10, 240.0), 360.0 - 124.0);
        // 640×360 : inner = (360−64) − 48 − 4 = 244.
        assert_eq!(select_world_max_scroll(10, 360.0), 360.0 - 244.0);
        // Pas de cran de molette négatif.
        assert_eq!(scroll_step(), 18.0);
    }

    /// Le scroll publié par l'App est utilisé par le dessin (surcharge).
    #[test]
    fn published_scroll_overrides_parameter() {
        set_world_scroll(72.0);
        assert_eq!(effective_scroll(0.0), 72.0);
        assert_eq!(effective_scroll(5.0), 72.0);
    }
}
