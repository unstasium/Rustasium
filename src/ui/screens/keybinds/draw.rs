// ui/screens/keybinds/draw.rs — Rendu de l'écran « Key Binds ».

use crate::data::binds::{
    any_non_default, binding_label, category_label, done_label, has_collision, is_default, key_of,
    keybinds_rows, reset_all_label, reset_label, KeyRow, BINDINGS,
};
use crate::menu::{draw_button_labeled, draw_list_area, hit};
use crate::render::gui::{GuiRenderer, WHITE};

use super::{
    change_rect, list_y0, list_y1, max_scroll, reset_rect, row_left, row_top, screen_title,
    scrollbar_x, KeyBindsLayout, ITEM_HEIGHT, ROW_WIDTH,
};

// ─────────────────────────── Couleurs Vanilla ────────────────────────────────

/// 0xFFFF55 (ChatFormatting.YELLOW)
const YELLOW: [f32; 4] = [1.0, 1.0, 0.333, 1.0];
/// 0xFF5555 (ChatFormatting.RED)
const RED: [f32; 4] = [1.0, 0.333, 0.333, 1.0];
/// 0xA0A0A0 (libellé de bouton désactivé)
const GRAY: [f32; 4] = [0.627, 0.627, 0.627, 1.0];

// ─────────────────────────────── Rendu ──────────────────────────────────────

/// Dessine un libellé centré en plusieurs segments colorés (bouton Vanilla :
/// « > « touche » < » jaune, « [ touche ] » rouge, etc.). `underline` souligne
/// le segment (ChatFormatting.UNDERLINE).
fn draw_button_parts(
    gui: &mut GuiRenderer,
    scale: f32,
    rect: [f32; 4],
    parts: &[(&str, [f32; 4], bool)],
) {
    let total: f32 = parts.iter().map(|(t, _, _)| gui.text_width(t, scale)).sum();
    let mut x = rect[0] + (rect[2] - total) / 2.0;
    // `renderScrollingString` : y = (minY + maxY − 9) / 2 + 1
    let hg = rect[3] / scale;
    let y = rect[1] + (((hg - 9.0) / 2.0).floor() + 1.0) * scale;
    for (t, c, underline) in parts {
        let w = gui.draw_text(t, x, y, scale, *c);
        if *underline {
            gui.draw_rect([x, y + 9.0 * scale, w, scale], *c);
        }
        x += w;
    }
}

/// Coupe un rectangle à la bande verticale visible de la liste (équivalent du
/// scissor Vanilla `enableScissor(x0, y0, x1, y1)` pour un quad).
fn clip_band(rect: [f32; 4], band: [f32; 2]) -> Option<[f32; 4]> {
    let top = rect[1].max(band[0]);
    let bottom = (rect[1] + rect[3]).min(band[1]);
    (bottom > top).then_some([rect[0], top, rect[2], bottom - top])
}

/// Un texte (haut de ligne 9 GUI) tient-il entièrement dans la bande visible ?
fn text_fits(y: f32, scale: f32, band: [f32; 2]) -> bool {
    y >= band[0] - 0.01 && y + 9.0 * scale <= band[1] + 0.01
}

/// Dessine l'écran « Key Binds ».
///
/// `scroll` = `getScrollAmount()`, `selected` = index `BINDINGS` en cours de
/// reconfiguration (`selectedKey`), `mouse` = position souris en pixels.
pub fn draw_keybinds(
    gui: &mut GuiRenderer,
    scale: f32,
    l: &KeyBindsLayout,
    scroll: f64,
    selected: Option<usize>,
    mouse: (f32, f32),
) {
    draw_keybinds_with_background(gui, scale, l, scroll, selected, mouse, false);
}

/// Comme [`draw_keybinds`], avec le fond Vanilla de l'écran : dégradé sombre
/// quand l'écran est ouvert depuis le menu pause, dirt depuis le menu titre.
pub fn draw_keybinds_in_game(
    gui: &mut GuiRenderer,
    scale: f32,
    l: &KeyBindsLayout,
    scroll: f64,
    selected: Option<usize>,
    mouse: (f32, f32),
) {
    draw_keybinds_with_background(gui, scale, l, scroll, selected, mouse, true);
}

fn draw_keybinds_with_background(
    gui: &mut GuiRenderer,
    scale: f32,
    l: &KeyBindsLayout,
    scroll: f64,
    selected: Option<usize>,
    mouse: (f32, f32),
    in_game: bool,
) {
    let (sw, sh) = gui.screen;
    let gw = sw / scale;
    let gh = (sh / scale) as i32;

    // Fond (`Screen.renderBackground`) puis zone de liste (dirt 0.125 +
    // séparateurs haut/bas : `AbstractSelectionList.render`).
    crate::ui::draw_screen_background(gui, scale, in_game);
    draw_list_area(gui, scale, l.list);

    // Titre centré en (width/2, 8).
    let title = screen_title();
    let tw = gui.text_width(title, scale);
    gui.draw_text(title, (sw - tw) / 2.0, l.title_y, scale, WHITE);

    let rows = keybinds_rows();
    let y0 = list_y0();
    let y1 = list_y1(gh);
    let band = [l.list[1], l.list[1] + l.list[3]];
    let row_left = row_left(gw);

    // maxNameWidth : largeur du plus long libellé (en px GUI).
    let max_name = (0..BINDINGS.len())
        .map(|i| gui.text_width(binding_label(i), 1.0))
        .fold(0.0f32, f32::max);

    for (i, row) in rows.iter().enumerate() {
        let top = row_top(scroll, i, gh);
        let top_px = top as f32 * scale;
        let bottom_px = top_px + ITEM_HEIGHT as f32 * scale;
        if bottom_px < band[0] || top_px > band[1] {
            continue;
        }
        match row {
            KeyRow::Category(cat) => {
                // Nom centré en (width/2, top + 16 − 9 − 1).
                let name = category_label(cat);
                let w = gui.text_width(name, scale);
                let y = top_px + 6.0 * scale;
                if text_fits(y, scale, band) {
                    gui.draw_text(name, sw / 2.0 - w / 2.0, y, scale, WHITE);
                }
            }
            KeyRow::Binding(idx) => {
                let idx = *idx;
                // Case de sélection (fond de case quand cette touche est
                // sélectionnée) : `AbstractSelectionList.renderSelection`.
                if selected == Some(idx) {
                    let left = row_left - 2;
                    let right = row_left + ROW_WIDTH + 2;
                    gui.draw_rect(
                        [
                            left as f32 * scale,
                            top_px - 2.0 * scale,
                            (right - left) as f32 * scale,
                            20.0 * scale,
                        ],
                        [0.502, 0.502, 0.502, 1.0],
                    );
                    gui.draw_rect(
                        [
                            (left + 1) as f32 * scale,
                            top_px - scale,
                            (right - left - 2) as f32 * scale,
                            18.0 * scale,
                        ],
                        [0.0, 0.0, 0.0, 1.0],
                    );
                }

                // Description : x = rowLeft + 90 − maxNameWidth, y = top + 4.
                let label = binding_label(idx);
                let name_y = top_px + 4.0 * scale;
                if text_fits(name_y, scale, band) {
                    gui.draw_text(
                        label,
                        (row_left as f32 + 90.0 - max_name) * scale,
                        name_y,
                        scale,
                        WHITE,
                    );
                }

                let change = change_rect(scale, gw, top);
                let reset = reset_rect(scale, gw, top);
                let collide = has_collision(idx);
                let key = key_of(idx);

                // Barre rouge de collision : (change.x − 6, top + 2 … top + 18).
                if collide {
                    if let Some(bar) = clip_band(
                        [
                            change[0] - 6.0 * scale,
                            top_px + 2.0 * scale,
                            3.0 * scale,
                            16.0 * scale,
                        ],
                        band,
                    ) {
                        gui.draw_rect(bar, RED);
                    }
                }

                // Bouton « touche » (75×20), message :
                //   normal    : « touche »
                //   collision : « [ touche ] » (brackets rouges, touche blanche)
                //   sélection : « > [ touche ] < » (jaune, touche soulignée)
                if let Some(sprite) = clip_band(change, band) {
                    gui.draw_button_state(sprite, false, hit(change, mouse.0, mouse.1), scale);
                }
                let change_label_y = change[1] + 6.0 * scale;
                if text_fits(change_label_y, scale, band) {
                    let bracketed = format!("[ {} ]", key);
                    let mut parts: Vec<(&str, [f32; 4], bool)> = Vec::new();
                    if selected == Some(idx) {
                        parts.push(("> ", YELLOW, false));
                        parts.push((bracketed.as_str(), WHITE, true));
                        parts.push((" <", YELLOW, false));
                    } else if collide {
                        parts.push(("[ ", RED, false));
                        parts.push((key.as_str(), WHITE, false));
                        parts.push((" ]", RED, false));
                    } else {
                        parts.push((key.as_str(), WHITE, false));
                    }
                    draw_button_parts(gui, scale, change, &parts);
                }

                // Bouton « Reset » (50×20), désactivé si la touche est celle par défaut.
                let disabled = is_default(idx);
                if let Some(sprite) = clip_band(reset, band) {
                    gui.draw_button_state(sprite, disabled, hit(reset, mouse.0, mouse.1), scale);
                }
                let reset_label_y = reset[1] + 6.0 * scale;
                if text_fits(reset_label_y, scale, band) {
                    let color = if disabled { GRAY } else { WHITE };
                    draw_button_parts(gui, scale, reset, &[(reset_label(), color, false)]);
                }
            }
        }
    }

    // Scrollbar (AbstractSelectionList.render) : uniquement si la liste déborde.
    let ms = max_scroll(rows.len(), gh);
    if ms > 0.0 {
        let sx = scrollbar_x(gw) as f32 * scale;
        let inner = (y1 - y0) as f32;
        let max_pos = (rows.len() as f32) * ITEM_HEIGHT as f32;
        let mut thumb = (inner * inner) / max_pos.max(1.0);
        thumb = thumb.clamp(32.0, inner - 8.0);
        let k = (scroll as f32) * (inner - thumb) / ms as f32 + y0 as f32;
        let k = k.max(y0 as f32);
        gui.draw_rect(
            [sx, y0 as f32 * scale, 6.0 * scale, (y1 - y0) as f32 * scale],
            [0.0, 0.0, 0.0, 1.0],
        );
        gui.draw_rect(
            [sx, k * scale, 6.0 * scale, thumb * scale],
            [0.5, 0.5, 0.5, 1.0],
        );
        gui.draw_rect(
            [sx, k * scale, 5.0 * scale, (thumb - 1.0).max(1.0) * scale],
            [0.75, 0.75, 0.75, 1.0],
        );
    }

    // Pied : Reset Keys (actif si une touche a été modifiée) + Done.
    draw_button_labeled(
        gui,
        l.reset,
        reset_all_label(),
        hit(l.reset, mouse.0, mouse.1),
        !any_non_default(),
        scale,
    );
    draw_button_labeled(
        gui,
        l.done,
        done_label(),
        hit(l.done, mouse.0, mouse.1),
        false,
        scale,
    );
}
