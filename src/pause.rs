// pause.rs - Menu pause in-game (portage fidèle de `PauseScreen.java` 1.20.1, `showPauseMenu = true`).
//
// Géométrie Vanilla (unités GUI ; `gw`/`gh` = width/height de l'écran, `scale` = pixels par unité GUI).
// `PauseScreen.createPauseMenu()` construit un `GridLayout` à 2 colonnes, cellule par défaut
// `padding(4, 4, 4, 0)` = (gauche 4, droite 4, haut 4, bas 0), sans espacement :
//
//   rangée 0 : « Back to Game »              204×20, span 2, paddingTop 50
//   rangée 1 : « Advancements » 98×20    |   « Statistics » 98×20
//   rangée 2 : « Give Feedback » 98×20   |   « Report Bugs » 98×20
//   rangée 3 : « Options... » 98×20      |   « Open to LAN » / « Player Reporting » 98×20
//   rangée 4 : « Save and Quit to Title » / « Disconnect »   204×20, span 2
//
// Largeur de colonne = (204+8)/2 = 106 → grille 212 de large. Hauteurs de rangées (padding
// haut 4 / bas 0) : 70, 24, 24, 24, 24 → grille 166 de haut.
// `FrameLayout.alignInRectangle(grid, 0, 0, width, height, 0.5F, 0.25F)` (troncature Java) :
//   gridX = (int)(0.5 · (width − 212)),  gridY = (int)(0.25 · (height − 166))
// Enfants : x = gridX + 4 (colonne 0) ou gridX + 110 (colonne 1) ;
//           y = gridY + 50 (rangée 0) ou gridY + 70 + 24·i + 4 (rangées i = 1..4).
// Titre : `StringWidget(0, 40, width, 9)` (`menu.game` = « Game Menu »), blanc avec ombre, centré.
//
// Contexte multi-joueurs : la seconde cellule de la rangée 3 est « Open to LAN » si le serveur
// local n'est pas publié, sinon « Player Reporting » (`menu.playerReporting`) ; le libellé du
// bouton de sortie est `menu.returnToMenu` en solo et `menu.disconnect` sur un serveur.
// (Aucun réseau n'existe dans ce moteur : `pause_layout` construit toujours la variante solo ;
// le champ `multiplayer` et son rendu restent pour le jour où le multijoueur arrivera.)
//
// Fond : dans ce moteur le monde reste figé derrière l'écran ; `draw_pause` applique donc
// `menu::draw_dark_overlay(0.78)` (approximation du gradient in-game `-1072689136 → -804253680`),
// comme le fait déjà main.rs. Ne pas ajouter de voile supplémentaire côté appelant.
//
// Câblage des clics (`app/click_title.rs`) :
//   back        → `this.minecraft.setScreen(null)` + grab souris → GameState::Playing
//   options     → OptionsScreen → GameState::Settings (prev = Paused)
//   lan         → ShareToLanScreen (`GameState::ShareToLan`, écran implémenté)
//   lan (multi) → SocialInteractionsScreen (non implémenté)
//   quit        → save + TitleScreen (`menu.returnToMenu`) / JoinMultiplayerScreen (`menu.disconnect`)
//   advancements / statistics : écrans implémentés (`GameState::Advancements` / `Statistics`)
//   feedback / report_bugs    : `ConfirmLinkScreen` non implémenté → ouverture d'URL directe

use crate::menu::{draw_button_labeled, draw_dark_overlay, hit};
use crate::minecraft_data::lang;
use crate::render::gui::{GuiRenderer, WHITE};

/// Positions du menu pause (pixels écran), d'après `PauseScreen.createPauseMenu()`.
/// `lan` porte soit « Open to LAN » (solo), soit « Player Reporting » (multi).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PauseLayout {
    /// Ordonnée du titre (`StringWidget(0, 40, width, 9)`), en pixels.
    pub title_y: f32,
    /// « Back to Game » (204×20, span 2).
    pub back: [f32; 4],
    /// « Advancements » (98×20, colonne 0, rangée 1).
    pub advancements: [f32; 4],
    /// « Statistics » (98×20, colonne 1, rangée 1).
    pub statistics: [f32; 4],
    /// « Give Feedback » (98×20, colonne 0, rangée 2) — `menu.sendFeedback`.
    pub feedback: [f32; 4],
    /// « Report Bugs » (98×20, colonne 1, rangée 2) — `menu.reportBugs`.
    pub report_bugs: [f32; 4],
    /// « Options... » (98×20, colonne 0, rangée 3).
    pub options: [f32; 4],
    /// « Open to LAN » ou « Player Reporting » (98×20, colonne 1, rangée 3).
    pub lan: [f32; 4],
    /// « Save and Quit to Title » (solo) ou « Disconnect » (multi) — 204×20, span 2.
    pub quit: [f32; 4],
    /// Vrai en multijoueur : `lan` affiche « Player Reporting », `quit` affiche « Disconnect ».
    pub multiplayer: bool,
}

fn rect_u(x: f32, y: f32, w: f32, h: f32, scale: f32) -> [f32; 4] {
    [x * scale, y * scale, w * scale, h * scale]
}

/// Layout du menu pause en solo : « Open to LAN » et « Save and Quit to Title ».
pub fn pause_layout(gw: f32, gh: f32, scale: f32) -> PauseLayout {
    build(gw, gh, scale, false)
}

/// Reproduit la grille de `createPauseMenu()` (voir l'en-tête pour le détail des constantes).
fn build(gw: f32, gh: f32, scale: f32, multiplayer: bool) -> PauseLayout {
    // `width` / `height` sont des entiers en Java.
    let w = gw.floor() as i32;
    let h = gh.floor() as i32;

    const GRID_W: i32 = 212; // 204 + 4 + 4 (span 2) — et 106 + 106 en colonnes.
    const GRID_H: i32 = 166; // 70 + 24 + 24 + 24 + 24 (rangées avec padding haut 4 / bas 0).

    // `FrameLayout.alignInDimension` : (int)Mth.lerp(..., 0, dimension) — troncature vers zéro.
    let gx = ((w - GRID_W) as f32 * 0.5) as i32;
    let gy = ((h - GRID_H) as f32 * 0.25) as i32;

    // x des enfants : padding gauche 4 (alignement 0) ; colonne 1 = +106.
    let x0 = (gx + 4) as f32;
    let x1 = (gx + 110) as f32;
    // y : rangée 0 → paddingTop 50 ; rangées 1..4 → offset de rangée + padding haut 4.
    let y0 = (gy + 50) as f32;
    let row = |i: i32| (gy + 70 + 24 * i + 4) as f32;

    PauseLayout {
        title_y: 40.0 * scale,
        back: rect_u(x0, y0, 204.0, 20.0, scale),
        advancements: rect_u(x0, row(0), 98.0, 20.0, scale),
        statistics: rect_u(x1, row(0), 98.0, 20.0, scale),
        feedback: rect_u(x0, row(1), 98.0, 20.0, scale),
        report_bugs: rect_u(x1, row(1), 98.0, 20.0, scale),
        options: rect_u(x0, row(2), 98.0, 20.0, scale),
        lan: rect_u(x1, row(2), 98.0, 20.0, scale),
        quit: rect_u(x0, row(3), 204.0, 20.0, scale),
        multiplayer,
    }
}

/// Titre centré : `StringWidget.renderWidget` (x = `Math.round(0.5 · (width − largeur texte))`),
/// blanc avec ombre (`gui.draw_text` applique déjà l'ombre Vanilla +1 px).
fn draw_title(gui: &mut GuiRenderer, scale: f32, y: f32, text: &str) {
    let (sw, _sh) = gui.screen;
    let gw = sw / scale; // unités GUI
    let tw = gui.text_width(text, scale) / scale; // largeur en unités GUI
                                                  // Math.round(f) = floor(f + 0.5) ; x arrondi en unités GUI, puis mis à l'échelle.
    let x = ((gw - tw) * 0.5 + 0.5).floor() * scale;
    gui.draw_text(text, x, y, scale, WHITE);
}

/// Dessine le menu pause complet : voile sombre, titre « Game Menu », puis les 8 boutons.
pub fn draw_pause(gui: &mut GuiRenderer, scale: f32, l: &PauseLayout, mouse: (f32, f32)) {
    // `PauseScreen.renderBackground` : monde figé + voile sombre (gradient Vanilla approximé).
    draw_dark_overlay(gui, 0.78);

    let hov = |r: [f32; 4]| hit(r, mouse.0, mouse.1);

    // Titre `menu.game` (« Game Menu ») en (width/2, 40).
    draw_title(gui, scale, l.title_y, lang("menu.game"));

    // Rangée 0 : retour au jeu.
    draw_button_labeled(
        gui,
        l.back,
        lang("menu.returnToGame"),
        hov(l.back),
        false,
        scale,
    );

    // Rangée 1 : Advancements / Statistics — les deux écrans existent
    // (`GameState::Advancements` / `GameState::Statistics`) → actifs.
    draw_button_labeled(
        gui,
        l.advancements,
        lang("gui.advancements"),
        hov(l.advancements),
        false,
        scale,
    );
    draw_button_labeled(
        gui,
        l.statistics,
        lang("gui.stats"),
        hov(l.statistics),
        false,
        scale,
    );

    // Rangée 2 : Give Feedback / Report Bugs — `ConfirmLinkScreen` (liens web) non implémenté → désactivés.
    draw_button_labeled(
        gui,
        l.feedback,
        lang("menu.sendFeedback"),
        hov(l.feedback),
        false,
        scale,
    );
    draw_button_labeled(
        gui,
        l.report_bugs,
        lang("menu.reportBugs"),
        hov(l.report_bugs),
        false,
        scale,
    );

    // Rangée 3 : Options... puis Open to LAN (solo) ou Player Reporting (multi).
    draw_button_labeled(
        gui,
        l.options,
        lang("menu.options"),
        hov(l.options),
        false,
        scale,
    );
    let second_key = if l.multiplayer {
        "menu.playerReporting"
    } else {
        "menu.shareToLan"
    };
    draw_button_labeled(gui, l.lan, lang(second_key), hov(l.lan), false, scale);

    // Rangée 4 : Save and Quit to Title (solo) ou Disconnect (multijoueur).
    let quit_key = if l.multiplayer {
        "menu.disconnect"
    } else {
        "menu.returnToMenu"
    };
    draw_button_labeled(gui, l.quit, lang(quit_key), hov(l.quit), false, scale);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pause_layout_positions_320x240() {
        // Écran GUI 320×240 (scale 1) : grille 212×166 →
        // gridX = (int)(0.5·(320−212)) = 54, gridY = (int)(0.25·(240−166)) = (int)18.5 = 18.
        let l = pause_layout(320.0, 240.0, 1.0);
        assert_eq!(l.title_y, 40.0);
        // Rangée 0 (paddingTop 50) : y = 18 + 50 = 68 ; 204×20 centré → x = (320−204)/2 = 58.
        assert_eq!(l.back, [58.0, 68.0, 204.0, 20.0]);
        // Rangée 1 : y = 18 + 70 + 4 = 92 ; colonnes x = 54+4 = 58 et 54+110 = 164.
        assert_eq!(l.advancements, [58.0, 92.0, 98.0, 20.0]);
        assert_eq!(l.statistics, [164.0, 92.0, 98.0, 20.0]);
        // Rangées 2..4 : +24 px par rangée.
        assert_eq!(l.feedback, [58.0, 116.0, 98.0, 20.0]);
        assert_eq!(l.report_bugs, [164.0, 116.0, 98.0, 20.0]);
        assert_eq!(l.options, [58.0, 140.0, 98.0, 20.0]);
        assert_eq!(l.lan, [164.0, 140.0, 98.0, 20.0]);
        assert_eq!(l.quit, [58.0, 164.0, 204.0, 20.0]); // bas = 184 = 18 + 166 (grille alignée).
        assert!(!l.multiplayer);

        // Variante multijoueur (mêmes positions, seuls les libellés changent) :
        // aucun réseau n'existe, elle n'est plus exposée publiquement mais reste
        // vérifiée ici via le constructeur interne.
        let m = build(320.0, 240.0, 1.0, true);
        assert!(m.multiplayer);
        assert_eq!(m.lan, l.lan);
        assert_eq!(m.quit, l.quit);

        // L'échelle multiplie ordonnées et rects (gw/gh restent en unités GUI).
        let s2 = pause_layout(320.0, 240.0, 2.0);
        assert_eq!(s2.title_y, 80.0);
        assert_eq!(s2.back, [116.0, 136.0, 408.0, 40.0]);
        assert_eq!(s2.quit, [116.0, 328.0, 408.0, 40.0]);
    }
}
