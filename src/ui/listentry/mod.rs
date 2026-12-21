// listentry/mod.rs — Rendu des **entrées de liste** des écrans Singleplayer / Multiplayer :
// helpers communs (constantes Vanilla, géométrie, barre de sélection, voile d'icône, liserés,
// message de liste vide) + sous-modules `world` / `server`.
//
// Portage fidèle de Minecraft 1.20.1 :
//   · `WorldSelectionList.WorldListEntry.render`        (client/gui/screens/worldselection/WorldSelectionList.java)
//   · `ServerSelectionList.OnlineServerEntry.render`    (client/gui/screens/multiplayer/ServerSelectionList.java)
//   · `ServerSelectionList.NetworkServerEntry.render`   (entrées LAN, même fichier)
//   · `AbstractSelectionList.renderSelection`           (barre de sélection d'une entrée)
//   · `AbstractSelectionList.render` → `renderTopAndBottom` (dégradés haut/bas de la liste)
//
// Géométrie Vanilla (unités GUI ; `rect` = (rowLeft, rowTop, rowWidth, itemHeight − 4)) :
//   getRowLeft()   = x0 + width/2 − getRowWidth()/2 + 2
//                    (rowWidth = 220 + 50 = 270 pour les mondes, 220 + 85 = 305 pour les serveurs)
//   getRowTop(i)   = y0 + 4 − scroll + i × itemHeight  (itemHeight = 36, headerHeight = 0)
//   getRowBottom() = getRowTop + 36 ; l'entrée dessine dans itemHeight − 4 = 32 px de haut.
//   SelectWorldScreen    : `new WorldSelectionList(..., 48,  height − 64, 36)`
//   JoinMultiplayerScreen: `new ServerSelectionList(..., 32, height − 64, 36)`
//
// Dans le `render` d'une entrée, le Java dessine (offsets littéraux) :
//   nom              : (x + 32 + 3, y + 1)                 couleur 16777215 (0xFFFFFF)
//   2ᵉ ligne         : (x + 32 + 3, y + 9 + 3)             couleur  8421504 (0x808080)
//   3ᵉ ligne         : (x + 32 + 3, y + 9 + 9 + 3)         couleur  8421504 (0x808080)
//   vignette 32×32   : (x, y) — `blit(..., 0, 0, 32, 32, 32, 32)` (donc **pas** de +1)
//   survol           : `fill(x, y, x+32, y+32, −1601138544)` puis le sprite `*_selection.png`
//   serveur          : pastille de ping 10×8 en (x + rowWidth − 15, y) et statut aligné à droite
//                      (fin du texte = x + rowWidth − 15 − 2, couleur 0x808080).
//
// La barre de sélection (`renderSelection`) est dessinée **avant** le contenu de l'entrée :
//   `fill(x − 2, y − 2, x + rowWidth + 2, y + 34, bord)` puis `fill(x − 1, y − 1, ..., noir)`
//   (`itemHeight` = 36 → hauteur extérieure 36, intérieure 34). Bord = blanc (−1) si la liste a
//   le focus, gris (−8355712 = 0xFF808080) sinon. La liste 1.20.1 ne dessine **pas** de fond au
//   survol (`AbstractSelectionList.Entry.renderBack` est vide) : seul l'écran assombrit la zone.

use crate::render::gui::{GuiRenderer, WHITE};

pub mod server;
pub mod world;

pub use server::*;
pub use world::*;

// ─────────────────────────── Constantes Vanilla ──────────────────────────────

/// Vignette : `WorldListEntry.ICON_WIDTH` / `OnlineServerEntry.ICON_WIDTH` = 32.
pub const ICON_SIZE: f32 = 32.0;
/// Décalage du texte après la vignette : `x + 32 + 3`.
pub const ICON_TEXT_GAP: f32 = 3.0;
/// Abscisse du texte relative au rect de l'entrée : `x + 32 + 3` = 35.
pub const TEXT_LEFT: f32 = ICON_SIZE + ICON_TEXT_GAP;
/// Hauteur d'une ligne de police (`font.lineHeight` = 9).
pub const LINE_HEIGHT: f32 = 9.0;
/// Ordonnée du nom : `y + 1`.
pub const NAME_DY: f32 = 1.0;
/// Ordonnée de la 2ᵉ ligne : `y + 9 + 3` = 12.
pub const LINE2_DY: f32 = LINE_HEIGHT + 3.0;
/// Ordonnée de la 3ᵉ ligne : `y + 9 + 9 + 3` = 21.
pub const LINE3_DY: f32 = LINE_HEIGHT * 2.0 + 3.0;
/// `itemHeight` passé aux listes mondes/serveurs (36).
pub const ROW_HEIGHT: f32 = 36.0;
/// Hauteur dessinée d'une entrée : `itemHeight − 4` = 32.
pub const CONTENT_HEIGHT: f32 = ROW_HEIGHT - 4.0;
/// Largeur de rangée de `WorldSelectionList` : `super.getRowWidth() + 50` (220 + 50).
pub const WORLD_ROW_WIDTH: f32 = 270.0;
/// Largeur de rangée de `ServerSelectionList` : `super.getRowWidth() + 85` (220 + 85).
pub const SERVER_ROW_WIDTH: f32 = 305.0;
/// `y0` de la liste des mondes : `SelectWorldScreen` = 48.
pub const WORLD_LIST_Y0: f32 = 48.0;
/// `y0` de la liste des serveurs : `JoinMultiplayerScreen` = 32.
pub const SERVER_LIST_Y0: f32 = 32.0;
/// `y1` des deux listes : `height − 64`.
pub const LIST_BOTTOM_MARGIN: f32 = 64.0;
/// Âme de la barre de sélection : `renderSelection` déborde de 2 px.
pub const SELECTION_PAD: f32 = 2.0;
/// `itemHeight − 4` utilisé pour la hauteur de la boîte de sélection.
pub const SELECTION_HEIGHT: f32 = ROW_HEIGHT;

// Couleurs Java (ARGB) → [r, g, b, a] linéaires (sans conversion gamma).
/// `16777215` (0xFFFFFF) — nom de l'entrée.
pub const COLOR_NAME: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
/// `8421504` (0x808080) — lignes d'info (date/id, mode de jeu, MOTD).
pub const COLOR_INFO: [f32; 4] = [128.0 / 255.0, 128.0 / 255.0, 128.0 / 255.0, 1.0];
/// `3158064` (0x303030) — adresse d'une partie LAN.
pub const COLOR_ADDRESS: [f32; 4] = [48.0 / 255.0, 48.0 / 255.0, 48.0 / 255.0, 1.0];
/// `-65536` (0xFFFF0000) — « Hardcore » dans la ligne d'info (`LevelSummary.createInfo`).
pub const COLOR_HARDCORE: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
/// `ChatFormatting.RED` (0xFF5555) — info verrouillée / version incompatible.
pub const COLOR_RED: [f32; 4] = [1.0, 85.0 / 255.0, 85.0 / 255.0, 1.0];
/// `-1` (0xFFFFFFFF) — bord de sélection quand la liste a le focus.
pub const SELECTION_FOCUSED: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
/// `-8355712` (0xFF808080) — bord de sélection quand la liste n'a pas le focus.
pub const SELECTION_UNFOCUSED: [f32; 4] = [128.0 / 255.0, 128.0 / 255.0, 128.0 / 255.0, 1.0];
/// `-16777216` (0xFF000000) — intérieur noir de la boîte de sélection.
pub const SELECTION_INNER: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
/// `-1601138544` (0xA0909090) — voile sombre posé sur la vignette au survol.
pub const ICON_HOVER_OVERLAY: [f32; 4] =
    [144.0 / 255.0, 144.0 / 255.0, 144.0 / 255.0, 160.0 / 255.0];

// Pastille de ping (`blit(GUI_ICONS_LOCATION, x + width − 15, y, k*10, 176 + l*8, 10, 8, 256, 256)`).
/// Décalage depuis le bord droit de la rangée : `rowWidth − 15`.
pub const PING_RIGHT: f32 = 15.0;
/// Taille du sprite de ping (10×8).
pub const PING_SIZE: [f32; 2] = [10.0, 8.0];
/// `l = 0` (meilleur ping) → `v = 176`.
pub const PING_V_ONLINE: f32 = 176.0;
/// `l = 5` (aucune connexion, croix rouge) → `v = 176 + 5×8 = 216`.
pub const PING_V_OFFLINE: f32 = 216.0;
/// Le statut s'arrête à `rowWidth − 15 − 2`.
pub const STATUS_TEXT_RIGHT: f32 = PING_RIGHT + 2.0;

// Textures (noms de régions de l'atlas local = chemin `assets/…` sans extension, '/' → '_').
/// `textures/gui/world_selection.png` — flèche « jouer » posée sur la vignette (mondes).
pub const TEX_WORLD_SELECTION: &str = "minecraft_textures_gui_world_selection";
/// `textures/gui/server_selection.png` — flèches « jouer / monter / descendre » (serveurs).
pub const TEX_SERVER_SELECTION: &str = "minecraft_textures_gui_server_selection";
/// `textures/gui/icons.png` — sprites de ping (`176 + l×8`).
pub const TEX_ICONS: &str = "minecraft_textures_gui_icons";
/// `textures/misc/unknown_server.png` — vignette par défaut (`FaviconTexture` sans icône).
pub const TEX_UNKNOWN_ICON: &str = "minecraft_textures_misc_unknown_server";

// ───────────────────────────── Géométrie ─────────────────────────────────────

/// `AbstractSelectionList.getRowTop(i) + headerHeight` (0 ici) → ordonnée de la rangée.
pub fn row_top(y0: f32, i: usize, scroll: f64) -> f32 {
    y0 + 4.0 - scroll as f32 + i as f32 * ROW_HEIGHT
}

/// `AbstractSelectionList.getRowLeft()` (divisions entières Java).
pub fn row_left(gw: f32, row_width: f32) -> f32 {
    ((gw as i32) / 2 - (row_width as i32) / 2 + 2) as f32
}

/// Rect d'une entrée : `(rowLeft, getRowTop(i), rowWidth, itemHeight − 4)` en pixels écran.
///
/// `gw` = largeur GUI (`width`), `y0` = haut de la liste (48 mondes / 32 serveurs).
pub fn entry_rect(gw: f32, y0: f32, row_width: f32, i: usize, scroll: f64, scale: f32) -> [f32; 4] {
    [
        row_left(gw, row_width) * scale,
        row_top(y0, i, scroll) * scale,
        row_width * scale,
        CONTENT_HEIGHT * scale,
    ]
}

/// Rect d'une entrée de la liste des mondes (`WorldSelectionList`, `y0 = 48`, largeur 270).
pub fn world_entry_rect(gw: f32, i: usize, scroll: f64, scale: f32) -> [f32; 4] {
    entry_rect(gw, WORLD_LIST_Y0, WORLD_ROW_WIDTH, i, scroll, scale)
}

/// Rect d'une entrée de la liste des serveurs (`ServerSelectionList`, `y0 = 32`, largeur 305).
pub fn server_entry_rect(gw: f32, i: usize, scroll: f64, scale: f32) -> [f32; 4] {
    entry_rect(gw, SERVER_LIST_Y0, SERVER_ROW_WIDTH, i, scroll, scale)
}

/// Vrai si la rangée doit être dessinée. Le Java cull avec `getRowBottom(i) >= y0 && getRowTop(i) <= y1`
/// (`getRowBottom` = top + `itemHeight` = 36) puis **découpe** à la zone de liste ; le portage
/// n'ayant pas de scissor pour les listes, on cull avec la hauteur réellement dessinée (32 px)
/// pour ne rien peindre en dehors de la liste.
pub fn row_visible(y: f32, list_top: f32, list_bottom: f32) -> bool {
    y + CONTENT_HEIGHT >= list_top && y <= list_bottom
}

/// `AbstractSelectionList.renderSelection` : bord (2 px) + intérieur noir (1 px).
///
/// Le Java dessine `fill(x − 2, y − 2, x + rowWidth + 2, y + itemHeight)` puis l'intérieur noir
/// décalé de 1 px. `focused = false` → bord gris 0xFF808080 au lieu de blanc.
pub fn draw_selection_box(gui: &mut GuiRenderer, scale: f32, rect: [f32; 4], focused: bool) {
    let [x, y, w, h] = rect;
    let pad = SELECTION_PAD * scale;
    let border = if focused {
        SELECTION_FOCUSED
    } else {
        SELECTION_UNFOCUSED
    };
    gui.draw_rect([x - pad, y - pad, w + pad * 2.0, h + pad * 2.0], border);
    gui.draw_rect(
        [x - scale, y - scale, w + scale * 2.0, h + scale * 2.0],
        SELECTION_INNER,
    );
}

/// Dégradé de survol + flèche posés sur la vignette (`fill(..., −1601138544)` puis `blit`).
///
/// `sprite` = `TEX_WORLD_SELECTION` ou `TEX_SERVER_SELECTION` ; le sprite `(0, 0)` est la flèche
/// neutre, le `(u, 32)` la variante bleutée affichée quand le curseur est **sur la vignette**.
pub fn draw_icon_overlay(
    gui: &mut GuiRenderer,
    scale: f32,
    rect: [f32; 4],
    sprite: &str,
    cursor_on_icon: bool,
) {
    let (x, y) = (rect[0], rect[1]);
    let s = ICON_SIZE * scale;
    gui.draw_rect([x, y, s, s], ICON_HOVER_OVERLAY);
    let v = if cursor_on_icon { ICON_SIZE } else { 0.0 };
    gui.draw_region(sprite, [x, y, s, s], [0.0, v, ICON_SIZE, ICON_SIZE], WHITE);
}

/// Étiquette centrée d'un en-tête de liste vide (`LoadingHeader` / `LANHeader`) :
/// `x = (screenWidth − largeur) / 2`, `y = rowTop + (rowHeight − 9) / 2` (le texte est centré
/// sur la **largeur de l'écran**, pas sur la rangée).
pub fn draw_list_message(gui: &mut GuiRenderer, scale: f32, rect: [f32; 4], text: &str) {
    let (sw, _sh) = gui.screen;
    let tw = gui.text_width(text, scale);
    let y = rect[1] + ((rect[3] / scale - LINE_HEIGHT) / 2.0).floor() * scale;
    gui.draw_text(text, (sw - tw) / 2.0, y, scale, COLOR_NAME);
}

// ───────────────────── Dégradés du haut/bas de liste ─────────────────────────

/// `AbstractSelectionList.render` (`renderTopAndBottom`) : voile noir → transparent de 4 px
/// dessiné **par-dessus** le haut de la liste (donc sur la 1ʳᵉ entrée), après les entrées :
/// `fillGradient(x0, y0, x1, y0 + 4, 0xFF000000, 0x00000000)`. Rendu en 4 bandes de 1 px.
pub fn draw_list_overline(gui: &mut GuiRenderer, scale: f32, x0: f32, y: f32) {
    let (w, _h) = gui.screen;
    let span = (w - x0).max(0.0);
    for i in 0..4 {
        let a = 1.0 - (i as f32 + 0.5) / 4.0;
        gui.draw_rect([x0, y + i as f32 * scale, span, scale], [0.0, 0.0, 0.0, a]);
    }
}

/// Contrepartie basse : `fillGradient(x0, y1 − 4, x1, y1, 0x00000000, 0xFF000000)`
/// (le noir s'intensifie vers le bas de la liste).
pub fn draw_list_bottom_fade(gui: &mut GuiRenderer, scale: f32, x0: f32, y1: f32) {
    let (w, _h) = gui.screen;
    let span = (w - x0).max(0.0);
    for i in 0..4 {
        let a = (i as f32 + 0.5) / 4.0;
        gui.draw_rect(
            [x0, y1 - (4.0 - i as f32) * scale, span, scale],
            [0.0, 0.0, 0.0, a],
        );
    }
}

// ───────────────────────────────── Tests ─────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    /// ARGB Java (int) → u32 comparable.
    fn argb(c: [f32; 4]) -> u32 {
        let ch = |v: f32| (v * 255.0).round().clamp(0.0, 255.0) as u32;
        (ch(c[3]) << 24) | (ch(c[0]) << 16) | (ch(c[1]) << 8) | ch(c[2])
    }

    /// Offsets/constantes extraits du Java + signatures publiques (compilation).
    #[test]
    fn java_offsets_and_api() {
        // `WorldListEntry.render` : `p_282820_ + 32 + 3` ; `p_283181_ + 1` / `+ 9 + 3` / `+ 9 + 9 + 3`.
        assert_eq!(TEXT_LEFT, 35.0);
        assert_eq!(NAME_DY, 1.0);
        assert_eq!(LINE2_DY, 12.0);
        assert_eq!(LINE3_DY, 21.0);
        assert_eq!(ICON_SIZE, 32.0);
        // `itemHeight` = 36 → contenu dessiné sur `itemHeight − 4` = 32 px.
        assert_eq!(ROW_HEIGHT, 36.0);
        assert_eq!(CONTENT_HEIGHT, 32.0);
        // Couleurs Java : 16777215 / 8421504 / 3158064 / −65536 / −1601138544 / −8355712.
        assert_eq!(argb(COLOR_NAME), 0xFFFF_FFFF);
        assert_eq!(argb(COLOR_INFO), 0xFF80_8080);
        assert_eq!(argb(COLOR_ADDRESS), 0xFF30_3030);
        assert_eq!(argb(COLOR_HARDCORE), 0xFFFF_0000);
        assert_eq!(argb(COLOR_RED), 0xFFFF_5555);
        assert_eq!(argb(ICON_HOVER_OVERLAY), 0xA090_9090);
        assert_eq!(argb(SELECTION_FOCUSED), 0xFFFF_FFFF);
        assert_eq!(argb(SELECTION_UNFOCUSED), 0xFF80_8080);
        assert_eq!(argb(SELECTION_INNER), 0xFF00_0000);
        // Pastille : `x + rowWidth − 15`, 10×8, `v = 176 + l×8` (5 = croix rouge).
        assert_eq!(PING_RIGHT, 15.0);
        assert_eq!(STATUS_TEXT_RIGHT, 17.0);
        assert_eq!(PING_SIZE, [10.0, 8.0]);
        assert_eq!(PING_V_ONLINE, 176.0);
        assert_eq!(PING_V_OFFLINE, 216.0);
        // Largeurs de rangée : 220 + 50 / 220 + 85 ; listes à y0 = 48 / 32.
        assert_eq!(WORLD_ROW_WIDTH, 270.0);
        assert_eq!(SERVER_ROW_WIDTH, 305.0);
        // `getRowLeft()` : 0 + 1280/2 − 270/2 + 2 = 507 (mots) ; 640 − 152 + 2 = 490 (serveurs).
        assert_eq!(
            world_entry_rect(1280.0, 0, 0.0, 1.0),
            [507.0, 52.0, 270.0, 32.0]
        );
        assert_eq!(
            server_entry_rect(1280.0, 0, 0.0, 1.0),
            [490.0, 36.0, 305.0, 32.0]
        );
        assert_eq!(
            server_entry_rect(1280.0, 1, 36.0, 1.0),
            [490.0, 36.0, 305.0, 32.0]
        );
        assert!(row_visible(48.0, 48.0, 656.0));
        assert!(!row_visible(690.0, 48.0, 656.0));

        // Signatures publiques demandées (vérifie que la surface compile telle quelle).
        let _: fn(&mut GuiRenderer, f32, [f32; 4], &str, &str, bool, bool) = draw_world_entry;
        let _: fn(&mut GuiRenderer, f32, [f32; 4], &str, &str, bool, bool, bool) =
            draw_server_entry;
        let _: fn(&mut GuiRenderer, f32, f32, f32) = draw_list_overline;
    }
}
