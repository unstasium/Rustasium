// ui/mod.rs — helpers UI partagés (échelle GUI, formes, dessins communs) + sous-modules.
use crate::render::gui::GuiRenderer;

pub use crate::render::gui::WHITE;

pub mod container;
pub mod creative;
pub mod hud;
pub mod listentry;
pub mod screens;
pub mod toast;
pub mod tooltip;

/// Échelle GUI forcée (0 = Auto, sinon valeur du menu Options).
static FORCED_GUI_SCALE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Force l'échelle GUI (Options → GUI Scale). 0 = auto.
pub fn set_forced_gui_scale(s: u32) {
    FORCED_GUI_SCALE.store(s, std::sync::atomic::Ordering::Relaxed);
}

/// Échelle GUI entière façon Minecraft (auto, sauf si forcée par les options).
pub fn gui_scale(width: u32, height: u32) -> f32 {
    let forced = FORCED_GUI_SCALE.load(std::sync::atomic::Ordering::Relaxed);
    if forced >= 1 {
        return forced as f32;
    }
    let mut s: u32 = 1;
    while width / (s + 1) >= 320 && height / (s + 1) >= 240 {
        s += 1;
    }
    s as f32
}

/// Rectangle exprimé en unités GUI, converti en pixels.
pub fn rect_u(x: f32, y: f32, w: f32, h: f32, scale: f32) -> [f32; 4] {
    [x * scale, y * scale, w * scale, h * scale]
}

/// Traduction `en_us` d'une clé (`minecraft_data::lang`) avec repli si les
/// données Prismarine sont absentes — ne jamais afficher une clé brute.
pub fn lang_or(key: &str, fallback: &str) -> String {
    let s = crate::minecraft_data::lang(key);
    if s.is_empty() {
        fallback.to_string()
    } else {
        s.to_string()
    }
}

/// `CommonComponents.optionNameValue` : « libellé: valeur » (`options.generic_value`).
pub fn option_value(label: &str, value: &str) -> String {
    let fmt = crate::minecraft_data::lang("options.generic_value");
    if fmt.is_empty() {
        format!("{label}: {value}")
    } else {
        fmt.replacen("%s", label, 1).replacen("%s", value, 1)
    }
}

/// Point dans un rectangle ?
pub fn hit(rect: [f32; 4], x: f32, y: f32) -> bool {
    x >= rect[0] && x <= rect[0] + rect[2] && y >= rect[1] && y <= rect[1] + rect[3]
}

/// Fond dirt Vanilla (`Screen.renderDirtBackground`) : dirt tuilée avec **teinte 0.25**.
pub fn draw_dirt_background(gui: &mut GuiRenderer, scale: f32, _darken: f32) {
    let _ = scale;
    gui.draw_tiled_fullscreen(
        "minecraft_textures_gui_options_background",
        32.0 * scale,
        [0.25, 0.25, 0.25, 1.0],
    );
}

/// Zone de liste Vanilla (`AbstractSelectionList.renderBackground`) : dirt teinte **0.125**,
/// plus les séparateurs haut/bas.
pub fn draw_list_area(gui: &mut GuiRenderer, scale: f32, rect: [f32; 4]) {
    let (w, _) = gui.screen;
    gui.draw_tiled_region(
        "minecraft_textures_gui_options_background",
        rect,
        32.0 * scale,
        [0.125, 0.125, 0.125, 1.0],
    );
    gui.draw_region(
        "minecraft_textures_gui_header_separator",
        [0.0, rect[1] - scale, w, scale],
        [0.0, 0.0, 32.0, 2.0],
        WHITE,
    );
    gui.draw_region(
        "minecraft_textures_gui_footer_separator",
        [0.0, rect[1] + rect[3], w, scale],
        [0.0, 0.0, 32.0, 2.0],
        WHITE,
    );
}

/// Gradient sombre Vanilla des écrans **en jeu**
/// (`Screen.renderTransparentBackground`) : `-1072689136 → -804253680`, soit
/// `#C0101010 → #D0101010` (alpha 0xC0 → 0xD0). Dessiné en bandes (le moteur
/// GUI n'a pas de quad dégradé) ; 16 bandes suffisent pour un dégradé lisse.
pub fn draw_ingame_gradient(gui: &mut GuiRenderer) {
    let (w, h) = gui.screen;
    const BANDS: u32 = 16;
    let top = [16.0 / 255.0, 16.0 / 255.0, 16.0 / 255.0, 192.0 / 255.0];
    let bottom = [16.0 / 255.0, 16.0 / 255.0, 16.0 / 255.0, 208.0 / 255.0];
    let band_h = h / BANDS as f32;
    for i in 0..BANDS {
        let t = i as f32 / (BANDS - 1) as f32;
        let color = [
            top[0] + (bottom[0] - top[0]) * t,
            top[1] + (bottom[1] - top[1]) * t,
            top[2] + (bottom[2] - top[2]) * t,
            top[3] + (bottom[3] - top[3]) * t,
        ];
        let y = i as f32 * band_h;
        let y_end = if i == BANDS - 1 { h } else { y + band_h };
        gui.draw_rect([0.0, y, w, y_end - y], color);
    }
}

/// Fond d'écran Vanilla : dégradé sombre en jeu (`renderTransparentBackground`),
/// dirt tuilé hors jeu (`renderDirtBackground`).
pub fn draw_screen_background(gui: &mut GuiRenderer, scale: f32, in_game: bool) {
    if in_game {
        draw_ingame_gradient(gui);
    } else {
        draw_dirt_background(gui, scale, 0.0);
    }
}

/// Voile sombre des menus. En jeu, Vanilla utilise le gradient transparent
/// (`draw_ingame_gradient`) plutôt qu'un aplat : on route les valeurs opaques
/// (menu pause, `alpha = 0.78`) vers ce gradient, et `alpha = 0` vers rien.
pub fn draw_dark_overlay(gui: &mut GuiRenderer, alpha: f32) {
    if alpha <= 0.0 {
        return;
    }
    if alpha >= 0.5 {
        draw_ingame_gradient(gui);
        return;
    }
    let (w, h) = gui.screen;
    gui.draw_rect([0.0, 0.0, w, h], [0.0, 0.0, 0.0, alpha]);
}

/// `GenericDirtMessageScreen` (1.20.1) : fond dirt (`renderDirtBackground`,
/// teinte 0.25) + titre centré à `(width/2, 70)` en blanc, sans bouton ni
/// fermeture par Échap (`shouldCloseOnEsc() = false`).
///
/// Utilisé pendant la génération/le chargement d'un monde
/// (`selectWorld.data_read`, `createWorld.preparing`).
pub fn draw_generic_dirt_message(gui: &mut GuiRenderer, scale: f32, title: &str) {
    draw_dirt_background(gui, scale, 0.0);
    let (w, _h) = gui.screen;
    let tw = gui.text_width(title, scale);
    gui.draw_text(title, (w - tw) / 2.0, 70.0 * scale, scale, WHITE);
}

/// Logo principal : logo personnalisé « MINECRAFT RUST EDITION » (région
/// `minecraft_textures_gui_title_minecraft_rust`, 1024×215) centré à y=30,
/// ou repli sur le logo Vanilla `minecraft.png` (256×44) + petit sous-titre
/// texte « RUST EDITION ».
pub fn draw_logo(gui: &mut GuiRenderer, scale: f32) {
    let (w, _h) = gui.screen;
    const RUST_LOGO: &str = "minecraft_textures_gui_title_minecraft_rust";
    if gui.has_region(RUST_LOGO) {
        let lw = 256.0 * scale;
        let lh = lw * 215.0 / 1024.0;
        gui.draw_region(
            RUST_LOGO,
            [w / 2.0 - lw / 2.0, 30.0 * scale, lw, lh],
            [0.0, 0.0, 1024.0, 215.0],
            WHITE,
        );
        return;
    }
    let lx = w / 2.0 - 128.0 * scale;
    let ly = 30.0 * scale;
    // Le PNG est la planche ×4 (1024×176) : on échantillonne toute l'image.
    gui.draw_region(
        "minecraft_textures_gui_title_minecraft",
        [lx, ly, 256.0 * scale, 44.0 * scale],
        [0.0, 0.0, 1024.0, 176.0],
        WHITE,
    );
    draw_edition_subtitle(gui, scale, 30.0 + 37.0);
}

/// Sous-titre discret sous le logo — remplace le bandeau Vanilla
/// « JAVA EDITION » (`edition.png`) par le texte pixel art « RUST EDITION »
/// (même encombrement : ~128×14 px GUI, police 8 px à l'échelle 2).
/// `y_logical` = ligne (coordonnées GUI) où commence le texte.
pub fn draw_edition_subtitle(gui: &mut GuiRenderer, scale: f32, y_logical: f32) {
    let (w, _h) = gui.screen;
    let text = "RUST EDITION";
    let s = 2.0 * scale;
    let tw = gui.text_width(text, s);
    gui.draw_text(
        text,
        ((w - tw) / 2.0).floor(),
        y_logical * scale,
        s,
        [0.93, 0.91, 0.86, 1.0],
    );
}

/// Splash jaune incliné (SplashRenderer : translate(w/2+123, 69), rotation -20°,
/// échelle dynamique `1.8*100/(largeur+32)`).
pub fn draw_splash(gui: &mut GuiRenderer, scale: f32, text: &str) {
    let (w, _h) = gui.screen;
    let font_w = gui.text_width(text, 1.0);
    let f = 1.8 * 100.0 / (font_w + 32.0);
    let s = scale * f;
    let cx = w / 2.0 + 123.0 * scale;
    let cy = 69.0 * scale - 4.0 * s;
    gui.draw_text_rotated(text, cx, cy, s, [1.0, 1.0, 0.0, 1.0], -20f32.to_radians());
}

/// Dessine un bouton avec son libellé (centré) et un état désactivé.
pub fn draw_button_labeled(
    gui: &mut GuiRenderer,
    rect: [f32; 4],
    label: &str,
    hovered: bool,
    disabled: bool,
    scale: f32,
) {
    gui.draw_button_state(rect, disabled, hovered, scale);
    let tw = gui.text_width(label, scale);
    let tx = rect[0] + (rect[2] - tw) / 2.0;
    // `renderScrollingString` : y = (minY + maxY − 9) / 2 + 1
    let hg = rect[3] / scale;
    let ty = rect[1] + (((hg - 9.0) / 2.0).floor() + 1.0) * scale;
    // Couleur : blanc si actif, 0xA0A0A0 (10526880) si désactivé.
    let color = if disabled {
        [0.627, 0.627, 0.627, 1.0]
    } else {
        [1.0, 1.0, 1.0, 1.0]
    };
    gui.draw_text(label, tx, ty, scale, color);
}

/// Bouton-image Vanilla (20×20) : sprite à `src_v`, variante survol `src_v + 20`.
pub fn draw_image_button(
    gui: &mut GuiRenderer,
    rect: [f32; 4],
    tex: &str,
    src_v: f32,
    hovered: bool,
) {
    let v = if hovered { src_v + 20.0 } else { src_v };
    gui.draw_region(tex, rect, [0.0, v, 20.0, 20.0], WHITE);
}

/// Case à cocher Vanilla (`Checkbox` 1.20.1) : sprite 20×20 de
/// `gui/checkbox.png` (u = survol × 20, v = coché × 20) puis libellé
/// éventuel à `x + 24` (couleur 0xE0E0E0, 0xFFFFA0 au survol).
pub fn draw_checkbox(
    gui: &mut GuiRenderer,
    rect: [f32; 4],
    label: &str,
    checked: bool,
    hovered: bool,
    scale: f32,
) {
    let u = if hovered { 20.0 } else { 0.0 };
    let v = if checked { 20.0 } else { 0.0 };
    gui.draw_region(
        "minecraft_textures_gui_checkbox",
        [rect[0], rect[1], 20.0 * scale, 20.0 * scale],
        [u, v, 20.0, 20.0],
        WHITE,
    );
    if label.is_empty() {
        return;
    }
    let hg = rect[3] / scale;
    let ty = rect[1] + (((hg - 9.0) / 2.0).floor() + 1.0) * scale;
    let color = if hovered {
        [1.0, 1.0, 160.0 / 255.0, 1.0]
    } else {
        [224.0 / 255.0, 224.0 / 255.0, 224.0 / 255.0, 1.0]
    };
    gui.draw_text(label, rect[0] + 24.0 * scale, ty, scale, color);
}

/// Petit bouton icône (sans texte)
pub fn draw_icon_button(gui: &mut GuiRenderer, rect: [f32; 4], hovered: bool, scale: f32) {
    gui.draw_button(rect, hovered, scale);
}

/// Titre d'écran centré (menu pause, options)
pub fn draw_screen_title(gui: &mut GuiRenderer, text: &str, scale: f32) {
    let (w, _h) = gui.screen;
    let tw = gui.text_width(text, scale * 2.0);
    gui.draw_text(
        text,
        (w - tw) / 2.0,
        40.0 * scale,
        scale * 2.0,
        [1.0, 1.0, 1.0, 1.0],
    );
}

/// Textes du bas d'écran du menu principal (TitleScreen) :
/// "Rustasium 1.20.1" à gauche, crédit à droite (y = height-10).
pub fn draw_bottom_texts(gui: &mut GuiRenderer, scale: f32) {
    let (w, h) = gui.screen;
    let y = (h / scale - 10.0) * scale;
    gui.draw_text(
        "Rustasium 1.20.1",
        2.0 * scale,
        y,
        scale,
        [1.0, 1.0, 1.0, 1.0],
    );
    let cr = "By Unstasium";
    let cw = gui.text_width(cr, scale);
    gui.draw_text(cr, w - cw - 2.0 * scale, y, scale, [1.0, 1.0, 1.0, 1.0]);
}

#[cfg(test)]
mod tests;
