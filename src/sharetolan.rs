// sharetolan.rs — façade « Open to LAN » (portage de `ShareToLanScreen.java` 1.20.1).
//
// Découpage :
//   - `crate::data::lan`               : libellés, `GAME_MODES`, validation/parse du port,
//                                        `ShareToLanState` (+ méthodes) ;
//   - `crate::ui::screens::sharetolan` : `ShareToLanLayout`, `sharetolan_layout`,
//                                        `draw_sharetolan` (+ tests).
//
// Géométrie Vanilla exacte (unités GUI ; ×scale pour le rendu) :
//   ShareToLanScreen.render() :
//     - titre `lanServer.title`           : centré en (width/2, 50), blanc
//     - `lanServer.otherPlayers`          : centré en (width/2, 82)
//     - `lanServer.port` (PORT_INFO_TEXT) : centré en (width/2, 142)
//   ShareToLanScreen.init() :
//     - CycleButton « Game Mode »    : (width/2 − 155, 100, 150, 20)  `selectWorld.gameMode`
//         withValues(SURVIVAL, SPECTATOR, CREATIVE, ADVENTURE) ; valeur = `GameType.getShortDisplayName()`
//         → `selectWorld.gameMode.<survival|spectator|creative|adventure>`
//     - CycleButton « Allow Cheats » : (width/2 + 5, 100, 150, 20)    `selectWorld.allowCommands`
//         onOffBuilder(commands) = withValues(true, false)
//     - EditBox « Port Number »      : (width/2 − 75, 160, 150, 20)   hint = port courant
//     - bouton « Start LAN World »   : (width/2 − 155, height − 28, 150, 20)
//     - bouton « Cancel »            : (width/2 + 5,  height − 28, 150, 20)
//   CycleButton avec libellé : `createFullName` → `options.generic_value` = « %s: %s »
//   (« Game Mode: Survival », « Allow Cheats: ON » / « OFF » via options.on / options.off).
//   « Start LAN World » est désactivé (`button.active = false`) si le port est invalide
//   (`tryParsePort` ≠ null → texte rouge 0xFF5555 + tooltip).
//
// Câblage prévu (main.rs, hors de ce fichier) :
//   - menu pause (« Open to LAN ») → `GameState::ShareToLan` avec
//     `ShareToLanState::new(gamemode, allow_commands)` (comme `init()` qui relit
//     `getSingleplayerServer().getDefaultGameType()` / `getWorldData().getAllowCommands()`) ;
//   - clic sur le CycleButton mode → `state.cycle_game_mode(!shift)` (Vanilla : `onPress`
//     avance de 1, Maj recule de 1 ; molette haut = recule, bas = avance) ;
//   - clic sur le CycleButton cheats → `state.toggle_allow_commands()` ;
//   - saisie du port → `state.set_port_text(...)` (responder `tryParsePort`) ;
//   - clic « Start LAN World » (si `state.start_enabled()`) → publishServer puis message de chat
//     `host_port_line(state.port)` (`PublishCommand.getSuccessMessage`) ou `publish_failed_label()` ;
//   - clic « Cancel » → retour à l'écran précédent (`lastScreen`).

pub use crate::data::lan::*;
pub use crate::ui::screens::sharetolan::*;
