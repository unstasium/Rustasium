// listentry/world.rs — Entrée de la liste des mondes
// (`WorldSelectionList.WorldListEntry.render`) : vignette + nom + info + flèche de survol.

use crate::render::gui::{GuiRenderer, WHITE};

use super::{
    draw_icon_overlay, draw_selection_box, COLOR_INFO, COLOR_NAME, ICON_SIZE, LINE2_DY, LINE3_DY,
    NAME_DY, TEXT_LEFT, TEX_UNKNOWN_ICON, TEX_WORLD_SELECTION,
};

/// Découpe `info` en (2ᵉ ligne, 3ᵉ ligne) : « ligne2\nligne3 ».
///
/// Une seule ligne est posée sur la **2ᵉ** ligne (`y + 12`), position de l'id/date d'un monde et
/// du MOTD d'un serveur ; la 3ᵉ ligne (`y + 21`) reste vide (info de monde / 2ᵉ ligne de MOTD).
fn info_lines(info: &str) -> (Option<&str>, Option<&str>) {
    match info.split_once('\n') {
        Some((a, b)) => (Some(a), Some(b)),
        None if info.is_empty() => (None, None),
        None => (Some(info), None),
    }
}

/// Icône de bloc (même logique que `menu::block_icon`) pour remplacer la vignette de monde.
fn block_icon(id: u16) -> (Option<&'static str>, [f32; 4]) {
    if let Some(name) = crate::registry::icon(id) {
        let t = crate::registry::tint(id, 0);
        return (Some(name), [t[0], t[1], t[2], 1.0]);
    }
    (None, WHITE)
}

/// Vignette d'entrée : 32×32 à `(x, y)`. `block_id = Some(id)` → icône de bloc (atlas 16×16
/// étirée ×2, comme `menu.rs`), sinon `unknown_server.png` (vignette par défaut de `FaviconTexture`).
///
/// Partagée avec l'entrée serveur (`server.rs`), dont la vignette est toujours l'icône inconnue.
pub(super) fn draw_thumbnail(
    gui: &mut GuiRenderer,
    scale: f32,
    rect: [f32; 4],
    block_id: Option<u16>,
) {
    let dst = [rect[0], rect[1], ICON_SIZE * scale, ICON_SIZE * scale];
    match block_id {
        Some(id) => match block_icon(id) {
            (Some(tex), tint) => gui.draw_region(tex, dst, [0.0, 0.0, 16.0, 16.0], tint),
            (None, _) => gui.draw_region(TEX_UNKNOWN_ICON, dst, [0.0, 0.0, 128.0, 128.0], WHITE),
        },
        None => gui.draw_region(TEX_UNKNOWN_ICON, dst, [0.0, 0.0, 128.0, 128.0], WHITE),
    }
}

/// Entrée de la liste des mondes (`WorldSelectionList.WorldListEntry.render`).
///
/// `rect` = `(rowLeft, rowTop, rowWidth, itemHeight − 4)` (voir [`super::world_entry_rect`]).
/// `info` = « 2ᵉ ligne\n3ᵉ ligne » : id + date (`selectWorld`) puis `LevelSummary.getInfo()`
/// (« Game Mode: … - Version: … ») ; une seule ligne va sur la 2ᵉ ligne. `selected` dessine la
/// barre blanche (`renderSelection`), `hovered` le voile + la flèche sur la vignette (le Java
/// ajoute le touchscreen ; non modélisé ici).
pub fn draw_world_entry(
    gui: &mut GuiRenderer,
    scale: f32,
    rect: [f32; 4],
    name: &str,
    info: &str,
    selected: bool,
    hovered: bool,
) {
    draw_world_entry_with(gui, scale, rect, None, name, info, selected, hovered);
}

/// Variante avec vignette explicite (`icon.png` du monde copié dans l'atlas,
/// nom de région `minecraft_textures_gui_world_icons_<index>`). Si la région
/// n'existe pas, repli `unknown_server.png` comme `FaviconTexture`.
pub fn draw_world_entry_icon(
    gui: &mut GuiRenderer,
    scale: f32,
    rect: [f32; 4],
    icon: Option<&str>,
    name: &str,
    info: &str,
    selected: bool,
    hovered: bool,
) {
    draw_world_entry_with_icon(gui, scale, rect, icon, name, info, selected, hovered);
}

/// Variante « vignette = icône de bloc » (en l'absence d'`icon.png` dans `./saves`).
pub fn draw_world_entry_block(
    gui: &mut GuiRenderer,
    scale: f32,
    rect: [f32; 4],
    block_id: u16,
    name: &str,
    info: &str,
    selected: bool,
    hovered: bool,
) {
    draw_world_entry_with(
        gui,
        scale,
        rect,
        Some(block_id),
        name,
        info,
        selected,
        hovered,
    );
}

/// Cœur du rendu d'une entrée de monde (vignette paramétrable).
#[allow(clippy::too_many_arguments)]
fn draw_world_entry_with(
    gui: &mut GuiRenderer,
    scale: f32,
    rect: [f32; 4],
    block_id: Option<u16>,
    name: &str,
    info: &str,
    selected: bool,
    hovered: bool,
) {
    draw_world_entry_full(
        gui, scale, rect, None, block_id, name, info, selected, hovered,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_world_entry_with_icon(
    gui: &mut GuiRenderer,
    scale: f32,
    rect: [f32; 4],
    icon: Option<&str>,
    name: &str,
    info: &str,
    selected: bool,
    hovered: bool,
) {
    draw_world_entry_full(gui, scale, rect, icon, None, name, info, selected, hovered);
}

#[allow(clippy::too_many_arguments)]
fn draw_world_entry_full(
    gui: &mut GuiRenderer,
    scale: f32,
    rect: [f32; 4],
    icon: Option<&str>,
    block_id: Option<u16>,
    name: &str,
    info: &str,
    selected: bool,
    hovered: bool,
) {
    let (x, y) = (rect[0], rect[1]);
    if selected {
        draw_selection_box(gui, scale, rect, true);
    }
    // `WorldListEntry.render` : vignette `icon.png` (FaviconTexture) 32×32.
    if let Some(tex) = icon.filter(|t| gui.has_region(t)) {
        gui.draw_region(
            tex,
            [x, y, ICON_SIZE * scale, ICON_SIZE * scale],
            [0.0, 0.0, 64.0, 64.0],
            WHITE,
        );
    } else {
        draw_thumbnail(gui, scale, rect, block_id);
    }

    let tx = x + TEXT_LEFT * scale;
    gui.draw_text(name, tx, y + NAME_DY * scale, scale, COLOR_NAME);
    let (l2, l3) = info_lines(info);
    if let Some(l) = l2 {
        gui.draw_text(l, tx, y + LINE2_DY * scale, scale, COLOR_INFO);
    }
    if let Some(l) = l3 {
        gui.draw_text(l, tx, y + LINE3_DY * scale, scale, COLOR_INFO);
    }

    if hovered {
        // Sans position souris : flèche neutre `(0, 0)` (le Java prend `(0, 32)` quand le
        // curseur est sur la vignette).
        draw_icon_overlay(gui, scale, rect, TEX_WORLD_SELECTION, false);
    }
}
