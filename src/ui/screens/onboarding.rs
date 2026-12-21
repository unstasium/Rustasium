// ui/screens/onboarding.rs — écran d'accueil « Accessibilité » (portage de
// `AccessibilityOnboardingScreen.java` 1.20.1) : layout et rendu. Extrait de
// l'ancien `src/onboarding.rs` ; les libellés et l'état du narrateur vivent dans
// `crate::data::onboarding_text` (façade publique : `crate::onboarding`).
//
// Géométrie Vanilla (unités GUI ; `gw`/`gh` = width/height de l'écran, `scale` = pixels par unité GUI) :
//
//   initTitleYPos() = 90  →  `FrameLayout(width, height − 90)` (minWidth = width, minHeight = height − 90),
//   cellules enfants par défaut : alignement horizontal centré, vertical haut, padding 4.
//
//   Cadre → `GridLayout` 1 colonne (`createRowHelper(1)`), cellules centrées horizontalement
//   (`alignHorizontallyCenter`), padding 2 (le `padding(4)` de la grille est écrasé par le `padding(2)`
//   du RowHelper, qui mute les mêmes `LayoutSettings`) :
//     rangée 0 : `AccessibilityOnboardingTextWidget` (texte `accessibility.onboarding.screen.title`
//                découpé sur `width`, hauteur = 9 × nb de lignes), padding bas 16
//     rangée 1 : bouton narrateur (`Options.narrator().createButton(...)`, CycleOptionButton 150×20)
//     rangée 2 : `TextAndImageButton` « Accessibility Settings... » (`options.accessibility.title`)
//     rangée 3 : `TextAndImageButton` « Language... » (`options.language`)
//   Cadre → bouton `gui.continue` (« Continue »), 150×20, aligné en bas (`alignVerticallyBottom`, padding 8).
//
//   `FrameLayout.arrangeElements()` puis `alignInRectangle(cadre, 0, 90, width, height, 0.5F, 0.0F)` :
//     largeur du cadre  = max(width, largeur grille + 8, 166)   hauteur = max(height − 90, h grille + 8, 36)
//     x du cadre        = (int)lerp(0.5, 0, width − largeur cadre)   (troncature Java, y du cadre = 90)
//     x d'un enfant     = cadre.x + (int)lerp(align, paddingG, largeurCadre − largeurEnfant − paddingD)
//     y d'un enfant     = cadre.y + Math.round(lerp(align, paddingHaut, hauteurCadre − hauteurEnfant − paddingBas))
//
//   Le texte d'accueil (`AccessibilityOnboardingTextWidget`) est encadré : bordure 1 px (0xFFA0A0A0,
//   blanche si focalisé) autour d'une marge de 3 px, fond 0x55000000, lignes centrées en blanc, pas 9.
//   Les `TextAndImageButton` dessinent leur libellé centré dans [x + 2, x + 150 − 14 − 6] et une icône
//   14 px à droite (`x = width/2 − 7 + 65`, source `yTexStart + 20` au survol).

use crate::data::onboarding_text::{
    label, narrator_label, narrator_state, onboarding_text_lines, text_width_gui,
};
use crate::menu::{draw_button_labeled, draw_logo, hit};
use crate::render::gui::{GuiRenderer, WHITE};

/// `AccessibilityOnboardingScreen.initTitleYPos()` : décalage vertical du cadre (et du titre).
const TITLE_Y: i32 = 90;
/// `AccessibilityOnboardingScreen.PADDING` : padding des enfants du `FrameLayout`.
const PADDING: i32 = 4;
/// `rowhelper.defaultCellSetting().padding(2)` : padding des cellules de la grille.
const CELL_PADDING: i32 = 2;
/// `AccessibilityOnboardingScreen.TITLE_PADDING` : `paddingBottom(16)` de la cellule du texte.
const TITLE_PADDING: i32 = 16;
/// Hauteur / largeur d'un bouton Vanilla (`Button.DEFAULT_HEIGHT`, largeur passée par l'écran).
const BUTTON_H: i32 = 20;
const BUTTON_W: i32 = 150;
/// Hauteur d'une ligne de `MultiLineLabel` (`renderCentered(..., 9, ...)`).
const LINE_HEIGHT: i32 = 9;
/// Marge du texte : `AccessibilityOnboardingTextWidget.PADDING` (3) et `BORDER` (1).
const TEXT_PADDING: f32 = 3.0;
const TEXT_BORDER_W: f32 = 1.0;
/// Bordure du texte non focalisé : `-6250336` = 0xFFA0A0A0.
const TEXT_BORDER: [f32; 4] = [0.627_451, 0.627_451, 0.627_451, 1.0];
/// Fond du texte : `1426063360` = 0x55000000 (alpha 85/255).
const TEXT_BACKGROUND: [f32; 4] = [0.0, 0.0, 0.0, 85.0 / 255.0];
/// Voile posé sur le panorama : `fill(0, 0, width, height, -1877995504)` = 0x90101010.
const BACKGROUND_VEIL: [f32; 4] = [16.0 / 255.0, 16.0 / 255.0, 16.0 / 255.0, 144.0 / 255.0];

// ─────────────────────────────────── Layout ────────────────────────────────────

/// Positions de l'écran d'accueil (pixels écran), d'après `AccessibilityOnboardingScreen.init()`.
#[derive(Debug, Clone)]
pub struct OnboardingLayout {
    /// Texte d'accueil découpé (`accessibility.onboarding.screen.title`), ligne par ligne.
    pub text_lines: Vec<String>,
    /// Rect du widget texte (`AccessibilityOnboardingTextWidget`) : le cadre/bordure est dessiné autour.
    pub text: [f32; 4],
    /// Bouton narrateur (`options.narrator`), désactivé si le narrateur est indisponible.
    pub narrator: [f32; 4],
    /// Bouton « Accessibility Settings... » (`options.accessibility.title`).
    pub accessibility: [f32; 4],
    /// Bouton « Language... » (`options.language`).
    pub language: [f32; 4],
    /// Bouton « Continue » (`gui.continue`) aligné en bas du cadre.
    pub continue_btn: [f32; 4],
    /// Narrateur disponible ? (`Options.narrator()` → `active`).
    pub narrator_available: bool,
    /// Libellé du bouton narrateur (déjà formaté, ex. « Narrator: OFF »).
    pub narrator_label: String,
}

/// `Mth.lerp`.
fn lerp(t: f32, a: f32, b: f32) -> f32 {
    a + t * (b - a)
}

/// `Math.round(float)` = `floor(f + 0.5)`.
fn jround(f: f32) -> i32 {
    (f + 0.5).floor() as i32
}

/// `AbstractChildWrapper.setX` : `(int)Mth.lerp(align, paddingGauche, largeurCellule − largeurEnfant − paddingDroit)`.
fn child_x(cell_w: i32, el_w: i32, pad_l: i32, pad_r: i32, align: f32) -> i32 {
    lerp(align, pad_l as f32, (cell_w - el_w - pad_r) as f32) as i32
}

/// `AbstractChildWrapper.setY` : `Math.round(Mth.lerp(align, paddingHaut, hauteurCellule − hauteurEnfant − paddingBas))`.
fn child_y(cell_h: i32, el_h: i32, pad_t: i32, pad_b: i32, align: f32) -> i32 {
    jround(lerp(align, pad_t as f32, (cell_h - el_h - pad_b) as f32))
}

/// Layout fidèle de `AccessibilityOnboardingScreen.init()` (voir l'en-tête pour le détail).
pub fn onboarding_layout(gw: f32, gh: f32, scale: f32) -> OnboardingLayout {
    // `width` / `height` sont des entiers en Java.
    let width = gw.floor() as i32;
    let height = gh.floor() as i32;

    // ── Texte : `new AccessibilityOnboardingTextWidget(font, title, width)` ──
    let lines = onboarding_text_lines(width as f32);
    let text_w = lines
        .iter()
        .map(|l| text_width_gui(l))
        .fold(0.0f32, f32::max) as i32;
    let text_h = lines.len() as i32 * LINE_HEIGHT;

    // ── GridLayout (1 colonne) : hauteurs de rangées (enfant + paddings) ──
    let row0_h = text_h + CELL_PADDING + TITLE_PADDING; // texte + padding haut 2 / bas 16
    let row_h = BUTTON_H + 2 * CELL_PADDING; // boutons + padding 2
    let grid_w = (text_w + 2 * CELL_PADDING).max(BUTTON_W + 2 * CELL_PADDING);
    let grid_h = row0_h + 3 * row_h;

    // ── FrameLayout(width, height − 90) ──
    let frame_w = width.max(grid_w + 2 * PADDING).max(BUTTON_W + 2 * PADDING);
    let frame_h = (height - TITLE_Y)
        .max(grid_h + 2 * PADDING)
        .max(BUTTON_H + 2 * PADDING);

    // Enfants du cadre (relatif au cadre) : la grille (padding 4, aligné en haut) et le bouton du bas.
    let grid_x = child_x(frame_w, grid_w, PADDING, PADDING, 0.5);
    let grid_y = child_y(frame_h, grid_h, PADDING, PADDING, 0.0);
    let cont_x = child_x(frame_w, BUTTON_W, 8, 8, 0.5);
    let cont_y = child_y(frame_h, BUTTON_H, 8, 8, 1.0);

    // `FrameLayout.alignInRectangle(cadre, 0, 90, width, height, 0.5F, 0.0F)`.
    let frame_x = lerp(0.5, 0.0, (width - frame_w) as f32) as i32;
    let frame_y = TITLE_Y;

    // ── Enfants de la grille : x centré dans la colonne, y = rangée + padding haut ──
    let rows = [0, row0_h, row0_h + row_h, row0_h + 2 * row_h];
    let btn_x = frame_x + grid_x + child_x(grid_w, BUTTON_W, CELL_PADDING, CELL_PADDING, 0.5);
    let btn_y = |row_y: i32| {
        frame_y + grid_y + row_y + child_y(row_h, BUTTON_H, CELL_PADDING, CELL_PADDING, 0.0)
    };
    let text_x = frame_x + grid_x + child_x(grid_w, text_w, CELL_PADDING, CELL_PADDING, 0.5);
    let text_y =
        frame_y + grid_y + rows[0] + child_y(row0_h, text_h, CELL_PADDING, TITLE_PADDING, 0.0);

    let rect_u = |x: i32, y: i32, w: i32, h: i32| {
        [
            x as f32 * scale,
            y as f32 * scale,
            w as f32 * scale,
            h as f32 * scale,
        ]
    };
    let (available, index) = narrator_state();
    OnboardingLayout {
        text_lines: lines,
        text: rect_u(text_x, text_y, text_w, text_h),
        narrator: rect_u(btn_x, btn_y(rows[1]), BUTTON_W, BUTTON_H),
        accessibility: rect_u(btn_x, btn_y(rows[2]), BUTTON_W, BUTTON_H),
        language: rect_u(btn_x, btn_y(rows[3]), BUTTON_W, BUTTON_H),
        continue_btn: rect_u(frame_x + cont_x, frame_y + cont_y, BUTTON_W, BUTTON_H),
        narrator_available: available,
        narrator_label: narrator_label(available, index),
    }
}

// ─────────────────────────────────── Rendu ─────────────────────────────────────

/// Dessine l'écran d'accueil : voile sur le panorama, logo, texte encadré, puis les boutons.
pub fn draw_onboarding(gui: &mut GuiRenderer, scale: f32, l: &OnboardingLayout, mouse: (f32, f32)) {
    let (sw, sh) = gui.screen;
    // Fond : panorama de l'écran titre rendu par le moteur derrière l'interface (comme le menu
    // principal) puis `GuiGraphics.fill(0, 0, width, height, -1877995504)`.
    gui.draw_rect([0.0, 0.0, sw, sh], BACKGROUND_VEIL);
    // `LogoRenderer.renderLogo(width, 1.0F)` : logo + « Java Edition » à y = 30.
    draw_logo(gui, scale);
    // Widget texte : cadre + fond + lignes centrées.
    draw_onboarding_text(gui, scale, l);

    // Boutons (`Button.renderWidget` : désactivé = grisé).
    let hov = |r: [f32; 4]| hit(r, mouse.0, mouse.1);
    draw_button_labeled(
        gui,
        l.narrator,
        &l.narrator_label,
        hov(l.narrator),
        !l.narrator_available,
        scale,
    );
    draw_image_label_button(
        gui,
        scale,
        l.accessibility,
        label("options.accessibility.title", "Accessibility Settings..."),
        "minecraft_textures_gui_accessibility",
        3.0,
        2.0,
        16.0,
        2.0,
        hov(l.accessibility),
    );
    draw_image_label_button(
        gui,
        scale,
        l.language,
        label("options.language", "Language..."),
        "minecraft_textures_gui_widgets",
        3.0,
        109.0,
        14.0,
        3.0,
        hov(l.language),
    );
    draw_button_labeled(
        gui,
        l.continue_btn,
        label("gui.continue", "Continue"),
        hov(l.continue_btn),
        false,
        scale,
    );
}

/// `AccessibilityOnboardingTextWidget.renderWidget` : bordure 1 px autour de la marge de 3 px,
/// fond noir alpha 0x55, puis `MultiLineLabel.renderCentered(x + width/2, y, 9, 0xFFFFFF)`.
fn draw_onboarding_text(gui: &mut GuiRenderer, scale: f32, l: &OnboardingLayout) {
    let [x, y, w, h] = l.text;
    let pad = TEXT_PADDING * scale;
    let b = TEXT_BORDER_W * scale;
    let (x0, y0) = (x - pad, y - pad);
    let (x1, y1) = (x + w + pad, y + h + pad);
    // Bords gauche/droit puis haut/bas (le `fill` Java normalise des rectangles inversés) et fond.
    gui.draw_rect([x0 - b, y0 - b, b, y1 - y0 + 2.0 * b], TEXT_BORDER);
    gui.draw_rect([x1, y0 - b, b, y1 - y0 + 2.0 * b], TEXT_BORDER);
    gui.draw_rect([x0, y0 - b, x1 - x0, b], TEXT_BORDER);
    gui.draw_rect([x0, y1, x1 - x0, b], TEXT_BORDER);
    gui.draw_rect([x0, y0, x1 - x0, y1 - y0], TEXT_BACKGROUND);

    // Centre du widget en unités GUI (`getX() + getWidth() / 2`, division entière).
    let cx_gui = (x / scale).floor() + (w / scale).floor() / 2.0;
    let mut line_y = y;
    for line in &l.text_lines {
        let lw_gui = (gui.text_width(line, scale) / scale).floor();
        gui.draw_text(
            line,
            (cx_gui - (lw_gui / 2.0).floor()) * scale,
            line_y,
            scale,
            WHITE,
        );
        line_y += LINE_HEIGHT as f32 * scale;
    }
}

/// `TextAndImageButton.renderWidget` : bouton + libellé centré dans `[x + 2, x + width − 14 − 6]`
/// + icône à droite (`x = width/2 − 7 + 65`, y = button.y + offset, source `yTexStart + 20` au survol).
#[allow(clippy::too_many_arguments)]
fn draw_image_label_button(
    gui: &mut GuiRenderer,
    scale: f32,
    rect: [f32; 4],
    text: &str,
    tex: &str,
    u: f32,
    v: f32,
    icon_h: f32,
    y_off: f32,
    hovered: bool,
) {
    const ICON_W: f32 = 14.0;
    gui.draw_button_state(rect, false, hovered, scale);
    // `renderScrollingString(font, message, x + 2, y, x + width − 14 − 6, y + height, color)` :
    // texte centré dans la fenêtre, y = (minY + maxY − 9) / 2 + 1.
    let xg = (rect[0] / scale).floor();
    let yg = (rect[1] / scale).floor();
    let wg = (rect[2] / scale).floor();
    let hg = (rect[3] / scale).floor();
    let min_x = xg + 2.0;
    let max_x = xg + wg - ICON_W - 6.0;
    let tw = (gui.text_width(text, scale) / scale).floor();
    let tx = ((min_x + max_x) / 2.0).floor() - (tw / 2.0).floor();
    let ty = yg + ((hg - 9.0) / 2.0).floor() + 1.0;
    gui.draw_text(text, tx * scale, ty * scale, scale, WHITE);
    // Icône (`AbstractWidget.renderTexture`).
    let ix = xg + (wg / 2.0).floor() - (ICON_W / 2.0).floor() + 65.0;
    let iv = if hovered { v + 20.0 } else { v };
    gui.draw_region(
        tex,
        [
            ix * scale,
            (yg + y_off) * scale,
            ICON_W * scale,
            icon_h * scale,
        ],
        [u, iv, ICON_W, icon_h],
        WHITE,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn onboarding_layout_positions_320x240() {
        // 320×240 GUI : le texte d'accueil se découpe en 4 lignes (« Welcome to Minecraft! »,
        // ligne vide du « \n\n », puis le paragraphe coupé en 2) → widget 309×36 (pas 9).
        // Grille 1 colonne : 309+4 = 313 de large, 36+18 + 3×24 = 126 de haut.
        // Cadre : max(320, 313+8 = 321, 166) × max(150, 126+8 = 134, 36) = 321×150 → x = 0, y = 90.
        let l = onboarding_layout(320.0, 240.0, 1.0);
        assert_eq!(l.text_lines.len(), 4);
        assert_eq!(l.text_lines[0], "Welcome to Minecraft!");
        assert_eq!(l.text_lines[1], "");
        assert_eq!(
            l.text_lines[2],
            "Would you like to enable the Narrator or visit the Accessibility"
        );
        assert_eq!(l.text_lines[3], "Settings?");
        // x du cadre = (int)(0.5 × (320 − 321)) = 0 ; grille en (0+4, 90+4) = (4, 94).
        assert_eq!(l.text, [6.0, 96.0, 309.0, 36.0]); // 4 + (int)lerp(0.5, 2, 2) = 6 ; 94 + 2 = 96
        assert_eq!(l.narrator, [85.0, 150.0, 150.0, 20.0]); // 4 + 81 ; 94 + 54 + 2
        assert_eq!(l.accessibility, [85.0, 174.0, 150.0, 20.0]);
        assert_eq!(l.language, [85.0, 198.0, 150.0, 20.0]);
        // Bouton du bas : alignement en bas du cadre (padding 8) → y = 90 + 150 − 28 = 212.
        assert_eq!(l.continue_btn, [85.0, 212.0, 150.0, 20.0]);
        // Fidélité Java : à 240 de haut le cadre minimal (150) est plus court que la grille (126 + 8),
        // le bouton Language (198..218) mord donc de 6 px sur Continue (212..232) — même chevauchement
        // que le layout d'origine à cette résolution.
        assert!(l.language[1] + l.language[3] > l.continue_btn[1]);
        // Narrateur absent par défaut → bouton désactivé et libellé « ... : Not Available ».
        assert!(!l.narrator_available);
        assert!(l.narrator_label.ends_with("Not Available"));

        // L'échelle multiplie les rects (gw/gh restent en unités GUI).
        let s2 = onboarding_layout(320.0, 240.0, 2.0);
        assert_eq!(s2.text, [12.0, 192.0, 618.0, 72.0]);
        assert_eq!(s2.narrator, [170.0, 300.0, 300.0, 40.0]);
        assert_eq!(s2.continue_btn, [170.0, 424.0, 300.0, 40.0]);
    }
}
