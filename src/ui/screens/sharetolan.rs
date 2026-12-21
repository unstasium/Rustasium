// ui/screens/sharetolan.rs — rendu de l'écran « Open to LAN » (géométrie Vanilla exacte ;
// unités GUI, ×scale pour le rendu).
//
// ShareToLanScreen.render() :
//   - titre `lanServer.title`           : centré en (width/2, 50), blanc
//   - `lanServer.otherPlayers`          : centré en (width/2, 82)
//   - `lanServer.port` (PORT_INFO_TEXT) : centré en (width/2, 142)
// ShareToLanScreen.init() :
//   - CycleButton « Game Mode »    : (width/2 − 155, 100, 150, 20)  `selectWorld.gameMode`
//       withValues(SURVIVAL, SPECTATOR, CREATIVE, ADVENTURE) ; valeur = `GameType.getShortDisplayName()`
//   - CycleButton « Allow Cheats » : (width/2 + 5, 100, 150, 20)    `selectWorld.allowCommands`
//       onOffBuilder(commands) = withValues(true, false)
//   - EditBox « Port Number »      : (width/2 − 75, 160, 150, 20)   hint = port courant
//   - bouton « Start LAN World »   : (width/2 − 155, height − 28, 150, 20)
//   - bouton « Cancel »            : (width/2 + 5,  height − 28, 150, 20)
//   « Start LAN World » est désactivé (`button.active = false`) si le port est invalide
//   (`tryParsePort` ≠ null → texte rouge 0xFF5555 + tooltip).
//
// Câblage (clics/clavier vivent dans `crate::app`) :
//   - clic sur `port_box` → `ShareToLanState::focus_port()` (curseur + saisie) ;
//     clic ailleurs       → `blur_port()` ;
//   - saisie clavier       → `port_push_str` (chiffres, ≤ 5) / `port_backspace` ;
//   - « Start LAN World »  → `App::start_lan_world` (message `commands.publish.started`
//     puis retour au jeu ; la publication réseau n'existe pas encore) ;
//   - « Cancel »           → retour à l'écran précédent (`lastScreen` → Paused).
//
// Données/état : `crate::data::lan` ; façade publique : `crate::sharetolan`.
//
// Note fond : cet écran s'ouvre en jeu, où Vanilla utilise `renderTransparentBackground`
// (dégradé sombre `-1072689136 → -804253680`, cf. `ui::draw_ingame_gradient`).

use crate::data::lan::{
    allow_commands_cycle_label, cancel_label, game_mode_cycle_label, info_text, port_error_message,
    port_label, screen_title, start_label, ShareToLanState,
};
use crate::render::gui::{GuiRenderer, WHITE};
use crate::ui::screens::select_world::draw_edit_box;
use crate::ui::{draw_button_labeled, hit};

/// 0xFF5555 (INVALID_PORT_COLOR = 16733525) : texte/tooltip de port invalide.
const RED: [f32; 4] = [1.0, 0.333, 0.333, 1.0];

// ─────────────────────────────── Layout (Vanilla) ────────────────────────────

/// Positions de `ShareToLanScreen` (rects en pixels = GUI × scale).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShareToLanLayout {
    /// Titre centré (`width/2`, 50).
    pub title_y: f32,
    /// `lanServer.otherPlayers` centré (`width/2`, 82).
    pub info_y: f32,
    /// CycleButton mode de jeu (`width/2 − 155`, 100, 150×20).
    pub game_mode: [f32; 4],
    /// CycleButton cheats (`width/2 + 5`, 100, 150×20).
    pub allow_commands: [f32; 4],
    /// `lanServer.port` / « Port Number » centré (`width/2`, 142).
    pub port_label_y: f32,
    /// EditBox du port (`width/2 − 75`, 160, 150×20).
    pub port_box: [f32; 4],
    /// Bouton « Start LAN World » (`width/2 − 155`, height − 28, 150×20).
    pub start: [f32; 4],
    /// Bouton « Cancel » (`width/2 + 5`, height − 28, 150×20).
    pub cancel: [f32; 4],
}

/// Reproduit `ShareToLanScreen.init()` / `render()`.
pub fn sharetolan_layout(gw: f32, gh: f32, scale: f32) -> ShareToLanLayout {
    let r = |x: f32, y: f32, w: f32, h: f32| [x * scale, y * scale, w * scale, h * scale];
    ShareToLanLayout {
        title_y: 50.0 * scale,
        info_y: 82.0 * scale,
        game_mode: r(gw / 2.0 - 155.0, 100.0, 150.0, 20.0),
        allow_commands: r(gw / 2.0 + 5.0, 100.0, 150.0, 20.0),
        port_label_y: 142.0 * scale,
        port_box: r(gw / 2.0 - 75.0, 160.0, 150.0, 20.0),
        start: r(gw / 2.0 - 155.0, gh - 28.0, 150.0, 20.0),
        cancel: r(gw / 2.0 + 5.0, gh - 28.0, 150.0, 20.0),
    }
}

// ─────────────────────────────── Rendu ──────────────────────────────────────

/// Dessine `ShareToLanScreen` : fond, titre, textes centrés, deux CycleButton,
/// champ de port (+ message d'erreur rouge) et pied Start / Cancel.
pub fn draw_sharetolan(
    gui: &mut GuiRenderer,
    scale: f32,
    l: &ShareToLanLayout,
    s: &ShareToLanState,
    mouse: (f32, f32),
) {
    let (sw, _sh) = gui.screen;
    let cx = sw / 2.0;

    // `Screen.renderBackground` en jeu : gradient transparent Vanilla.
    crate::ui::draw_ingame_gradient(gui);

    // `drawCenteredString(font, texte, width/2, y, 0xFFFFFF)`.
    for (text, y) in [
        (screen_title(), l.title_y),
        (info_text(), l.info_y),
        (port_label(), l.port_label_y),
    ] {
        let tw = gui.text_width(text, scale);
        gui.draw_text(text, cx - tw / 2.0, y, scale, WHITE);
    }

    // CycleButtons : `getMessage()` = « <nom>: <valeur> » (options.generic_value).
    let gm = game_mode_cycle_label(s.game_mode);
    draw_button_labeled(
        gui,
        l.game_mode,
        &gm,
        hit(l.game_mode, mouse.0, mouse.1),
        false,
        scale,
    );
    let ac = allow_commands_cycle_label(s.allow_commands);
    draw_button_labeled(
        gui,
        l.allow_commands,
        &ac,
        hit(l.allow_commands, mouse.0, mouse.1),
        false,
        scale,
    );

    // EditBox du port : hint = port courant (`setHint("" + this.port)`, gris foncé) ;
    // focus (clic sur le champ) → bordure blanche + curseur clignotant.
    draw_edit_box(
        gui,
        scale,
        l.port_box,
        &s.port_text,
        &s.port.to_string(),
        s.port_focused,
    );

    // Tooltip rouge (`Tooltip.create(component)`) : message multi-lignes sous le champ.
    if let Some(err) = s.port_error {
        for (i, line) in port_error_message(err).lines().enumerate() {
            gui.draw_text(
                line,
                l.port_box[0],
                l.port_box[1] + (22.0 + i as f32 * 10.0) * scale,
                scale,
                RED,
            );
        }
    }

    // Pied : Start (désactivé si port invalide) + Cancel.
    draw_button_labeled(
        gui,
        l.start,
        start_label(),
        hit(l.start, mouse.0, mouse.1),
        !s.start_enabled(),
        scale,
    );
    draw_button_labeled(
        gui,
        l.cancel,
        cancel_label(),
        hit(l.cancel, mouse.0, mouse.1),
        false,
        scale,
    );
}

// ─────────────────────────────── Tests ──────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::lan::{host_port_line, GAME_MODES};

    #[test]
    fn layout_320x240() {
        // ShareToLanScreen.init()/render() pour une fenêtre 320×240 (scale 1).
        let l = sharetolan_layout(320.0, 240.0, 1.0);
        assert_eq!(l.title_y, 50.0); // drawCenteredString(..., 50)
        assert_eq!(l.info_y, 82.0);
        assert_eq!(l.game_mode, [5.0, 100.0, 150.0, 20.0]); // (w/2−155, 100)
        assert_eq!(l.allow_commands, [165.0, 100.0, 150.0, 20.0]); // (w/2+5, 100)
        assert_eq!(l.port_label_y, 142.0);
        assert_eq!(l.port_box, [85.0, 160.0, 150.0, 20.0]); // (w/2−75, 160)
        assert_eq!(l.start, [5.0, 212.0, 150.0, 20.0]); // (w/2−155, h−28)
        assert_eq!(l.cancel, [165.0, 212.0, 150.0, 20.0]); // (w/2+5, h−28)

        // L'échelle multiplie ordonnées et rects (scale 2).
        let s2 = sharetolan_layout(320.0, 240.0, 2.0);
        assert_eq!(s2.title_y, 100.0);
        assert_eq!(s2.game_mode, [10.0, 200.0, 300.0, 40.0]);
        assert_eq!(s2.start, [10.0, 424.0, 300.0, 40.0]);

        // Ordre Vanilla du CycleButton : SURVIVAL, SPECTATOR, CREATIVE, ADVENTURE.
        assert_eq!(
            GAME_MODES,
            ["survival", "spectator", "creative", "adventure"]
        );
        // Libellés « options.generic_value » = « %s: %s » (repli si langue non chargée).
        for (i, name) in ["Survival", "Spectator", "Creative", "Adventure"]
            .iter()
            .enumerate()
        {
            let label = game_mode_cycle_label(i);
            assert_eq!(label, format!("Game Mode: {name}"));
            assert!(label.ends_with(name));
        }
        assert!(allow_commands_cycle_label(true).ends_with("ON"));
        assert!(allow_commands_cycle_label(false).ends_with("OFF"));
        assert!(host_port_line(25565).ends_with("25565"));

        // CycleButton : bouclage avant/arrière (`Mth.positiveModulo`).
        let mut st = ShareToLanState::new(0, false);
        st.cycle_game_mode(false);
        assert_eq!(st.game_mode, 3); // Survival − 1 → Adventure
        st.cycle_game_mode(true);
        assert_eq!(st.game_mode, 0);
    }
}
