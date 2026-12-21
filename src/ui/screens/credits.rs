// ui/screens/credits.rs — écran « Crédits et attributions » (portage de
// `CreditsAndAttributionScreen.java`) et défilement des crédits
// (`WinScreen.java`), 1.20.1.
//
// `CreditsAndAttributionScreen` (HeaderAndFooterLayout, en-tête/pied 36 px) :
//   - titre `credits_and_attribution.screen.title`, StringWidget 9 px centré
//     dans l'en-tête → y = (36 − 9) / 2 = 13 ;
//   - contenu : GridLayout vertical, 3 boutons 210×20 espacés de 8 px,
//     centrés horizontalement ; le contenu commence à `36 + 30` (marge de
//     30 px de `HeaderAndFooterLayout`) → y = 66, 94, 122 ;
//   - pied : bouton Done 150×20 centré à `height − 28`.
//
// `WinScreen` (défilement seul, aucun bouton) : logo 256×44, « Java Edition »,
// lignes espacées de 12 px, dernière ligne bloquée à `height/2 − 6`, fin à
// `totalScrollLength + height + height + 24`.
//
// Câblage : `draw_credits` = écran à trois boutons (depuis Options),
// `draw_win_screen` = crédits défilants (depuis le copyright du menu titre).
// Le clic « Done » existant (`credits_layout().done`) ferme l'écran ; la
// touche Échap fait de même.

use crate::data::credits_text::{color_of, decode_line, SECTION_HEADING};
use crate::menu::{draw_button_labeled, hit};
use crate::render::gui::{GuiRenderer, WHITE};

/// Vitesse de défilement des crédits (`WinScreen` : 0.75 sans poème).
pub const SCROLL_SPEED: f32 = 0.75;

/// Largeur des trois boutons (`BUTTON_WIDTH`).
pub const BUTTON_WIDTH: f32 = 210.0;
/// Espacement vertical (`BUTTON_SPACING`).
pub const BUTTON_SPACING: f32 = 8.0;
/// Hauteur d'un bouton Vanilla.
pub const BUTTON_HEIGHT: f32 = 20.0;
/// Hauteur de l'en-tête et du pied (`HeaderAndFooterLayout`).
pub const HEADER_HEIGHT: f32 = 36.0;
/// Marge haute du contenu (`HeaderAndFooterLayout.contentsFrame.paddingTop`).
pub const CONTENT_PADDING_TOP: f32 = 30.0;

/// Lien officiel du bouton « Attribution » (`CreditsAndAttributionScreen`).
pub const ATTRIBUTION_URL: &str = "https://aka.ms/MinecraftJavaAttribution";
/// Lien officiel du bouton « Licenses » (`CreditsAndAttributionScreen`).
pub const LICENSES_URL: &str = "https://aka.ms/MinecraftJavaLicenses";

/// Layout de `CreditsAndAttributionScreen` en pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CreditsLayout {
    /// Rect du bouton Done (`height − 28`, 150×20).
    pub done: [f32; 4],
    /// Ordonnée du titre d'en-tête (9 px centré dans 36 → 13), en pixels.
    pub title_y: f32,
    /// Contenu entre l'en-tête et le pied (pixels).
    pub area: [f32; 4],
    /// Bouton « Credits » (210×20) à `(width/2 − 105, 66)`.
    pub credits: [f32; 4],
    /// Bouton « Attribution » (210×20) à `y = 94`.
    pub attribution: [f32; 4],
    /// Bouton « Licenses » (210×20) à `y = 122`.
    pub licenses: [f32; 4],
}

/// `HeaderAndFooterLayout` : en-tête 36, contenu à 36+30, pied 36, boutons
/// 210×20 espacés de 8 px et Done 150×20 centré à `height − 28`.
pub fn credits_layout(gw: f32, gh: f32, scale: f32) -> CreditsLayout {
    let r = |x: f32, y: f32, w: f32, h: f32| [x * scale, y * scale, w * scale, h * scale];
    let bx = gw / 2.0 - BUTTON_WIDTH / 2.0;
    let by = HEADER_HEIGHT + CONTENT_PADDING_TOP;
    CreditsLayout {
        done: r(gw / 2.0 - 75.0, gh - 28.0, 150.0, 20.0),
        title_y: ((HEADER_HEIGHT - 9.0) / 2.0).floor() * scale,
        area: r(0.0, HEADER_HEIGHT, gw, (gh - 2.0 * HEADER_HEIGHT).max(0.0)),
        credits: r(bx, by, BUTTON_WIDTH, BUTTON_HEIGHT),
        attribution: r(
            bx,
            by + BUTTON_HEIGHT + BUTTON_SPACING,
            BUTTON_WIDTH,
            BUTTON_HEIGHT,
        ),
        licenses: r(
            bx,
            by + 2.0 * (BUTTON_HEIGHT + BUTTON_SPACING),
            BUTTON_WIDTH,
            BUTTON_HEIGHT,
        ),
    }
}

/// Hauteur totale du défilement (`WinScreen.totalScrollLength` = 12 px par ligne).
pub fn content_height(lines: &[String]) -> f64 {
    lines.len() as f64 * 12.0
}

/// Défilement à dépasser pour terminer (`WinScreen.tick` :
/// `totalScrollLength + height + height + 24`), `gh` en unités GUI.
pub fn end_scroll(lines: &[String], gh: f32) -> f64 {
    content_height(lines) + gh as f64 * 2.0 + 24.0
}

fn draw_centered(gui: &mut GuiRenderer, scale: f32, gw: f32, text: &str, y: f32, color: [f32; 4]) {
    // `drawCenteredString` : x = width/2 − font.width/2 (divisions entières).
    let tw = gui.text_width(text, scale);
    let x = ((gw / 2.0).floor() - (tw / scale / 2.0).floor()) * scale;
    gui.draw_text(text, x, y, scale, color);
}

fn label(key: &str, fallback: &str) -> String {
    let s = crate::minecraft_data::lang(key);
    if s.is_empty() {
        fallback.to_string()
    } else {
        s.to_string()
    }
}

/// Dessine `CreditsAndAttributionScreen` : fond dirt, titre d'en-tête, trois
/// boutons Vanilla (Credits / Attribution / Licenses) et Done.
pub fn draw_credits(
    gui: &mut GuiRenderer,
    scale: f32,
    l: &CreditsLayout,
    _lines: &[String],
    _scroll: f64,
    mouse: (f32, f32),
) {
    let (sw, sh) = gui.screen;
    crate::menu::draw_dirt_background(gui, scale, 0.0);

    let title = label(
        "credits_and_attribution.screen.title",
        "Credits and Attribution",
    );
    draw_centered(gui, scale, sw / scale, &title, l.title_y, WHITE);

    for (rect, key, fallback) in [
        (
            l.credits,
            "credits_and_attribution.button.credits",
            "Credits",
        ),
        (
            l.attribution,
            "credits_and_attribution.button.attribution",
            "Attribution",
        ),
        (
            l.licenses,
            "credits_and_attribution.button.licenses",
            "Licenses",
        ),
    ] {
        draw_button_labeled(
            gui,
            rect,
            &label(key, fallback),
            hit(rect, mouse.0, mouse.1),
            false,
            scale,
        );
    }

    let done = label("gui.done", "Done");
    draw_button_labeled(
        gui,
        l.done,
        &done,
        hit(l.done, mouse.0, mouse.1),
        false,
        scale,
    );
    let _ = sh;
}

/// Dessine les crédits défilants (`WinScreen.render`) : fond noir, logo +
/// « Java Edition » puis lignes translatées de `−scroll`. Aucun bouton :
/// la fin du défilement (ou Échap) ferme l'écran.
pub fn draw_win_screen(gui: &mut GuiRenderer, scale: f32, lines: &[String], scroll: f64) {
    let (sw, sh) = gui.screen;
    let gw = sw / scale;
    let gh = sh / scale;
    let scroll = scroll.max(0.0) as f32;

    // Fond noir plein écran.
    gui.draw_rect([0.0, 0.0, sw, sh], [0.0, 0.0, 0.0, 1.0]);

    // WinScreen.render : pose translatée de (0, −scroll).
    // Logo : LogoRenderer.renderLogo(width, 1.0, height + 50) — logo
    // personnalisé « MINECRAFT RUST EDITION » (1024×215) s'il est disponible,
    // sinon logo Vanilla `minecraft.png` + sous-titre « RUST EDITION ».
    let logo_y = gh + 50.0 - scroll;
    const RUST_LOGO: &str = "minecraft_textures_gui_title_minecraft_rust";
    if gui.has_region(RUST_LOGO) {
        let lw = 256.0 * scale;
        let lh = lw * 215.0 / 1024.0;
        gui.draw_region(
            RUST_LOGO,
            [sw / 2.0 - lw / 2.0, logo_y * scale, lw, lh],
            [0.0, 0.0, 1024.0, 215.0],
            WHITE,
        );
    } else {
        let logo_x = ((gw / 2.0).floor() - 128.0) * scale;
        gui.draw_region(
            "minecraft_textures_gui_title_minecraft",
            [logo_x, logo_y * scale, 256.0 * scale, 44.0 * scale],
            [0.0, 0.0, 1024.0, 176.0],
            WHITE,
        );
        crate::ui::draw_edition_subtitle(gui, scale, logo_y + 37.0);
    }

    // Lignes : k = logo_y + 100, pas de 12 px (translations incluses).
    let left = ((gw / 2.0).floor() - 128.0) * scale;
    let last = lines.len().saturating_sub(1);
    let mut k = logo_y + 100.0;
    for (i, line) in lines.iter().enumerate() {
        let (code, text) = decode_line(line);

        // Dernière ligne : bloquée à height/2 − 6 si elle remonte au-dessus.
        let mut y = k;
        if i == last {
            let pin = (gh / 2.0).floor() - 6.0;
            if y < pin {
                y = pin;
            }
        }

        // Visibilité : k + f + 12 + 8 > 0 && k + f < height.
        if k + 20.0 > 0.0 && k < gh {
            let color = color_of(code);
            if code == Some('e') || text == SECTION_HEADING {
                draw_centered(gui, scale, gw, &text, y * scale, color);
            } else {
                gui.draw_text(&text, left, y * scale, scale, color);
            }
        }
        k += 12.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credits_layout_positions_320x240() {
        let l = credits_layout(320.0, 240.0, 1.0);
        // Done : pied Vanilla (150×20) centré à `height − 28`.
        assert_eq!(l.done, [85.0, 212.0, 150.0, 20.0]);
        // En-tête 36 px : StringWidget 9 px centré → (36 − 9) / 2 = 13.
        assert_eq!(l.title_y, 13.0);
        // Zone entre l'en-tête (36) et le pied (36).
        assert_eq!(l.area, [0.0, 36.0, 320.0, 168.0]);
        // Trois boutons 210×20, espacement 8, contenu à 36 + 30 = 66.
        assert_eq!(l.credits, [55.0, 66.0, 210.0, 20.0]);
        assert_eq!(l.attribution, [55.0, 94.0, 210.0, 20.0]);
        assert_eq!(l.licenses, [55.0, 122.0, 210.0, 20.0]);

        // Échelle 2 : tout est multiplié.
        let l2 = credits_layout(320.0, 240.0, 2.0);
        assert_eq!(l2.done, [170.0, 424.0, 300.0, 40.0]);
        assert_eq!(l2.title_y, 26.0);
        assert_eq!(l2.area, [0.0, 72.0, 640.0, 336.0]);
        assert_eq!(l2.credits, [110.0, 132.0, 420.0, 40.0]);
    }

    #[test]
    fn content_height_is_twelve_per_line() {
        let lines = vec!["ligne".to_string(); 10];
        assert_eq!(content_height(&lines), 120.0);
        assert_eq!(end_scroll(&lines, 240.0), 120.0 + 480.0 + 24.0);
    }
}
