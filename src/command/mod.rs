// command/mod.rs — P4 : parseur de commandes façon Brigadier + console.
//
// Découpage :
//   - `parser`     : tokenisation (`StringReader` Brigadier) : mots, chaînes
//                    entre guillemets, nombres, coordonnées `~`/`^`, plages `..` ;
//   - `block_predicate` : entrées de bloc (`BlockStateParser`/`BlockInput`) et
//                    prédicats de bloc (`BlockPredicateArgument`) ;
//   - `types`      : types d'arguments Vanilla (`word`, `string`, `integer`,
//                    `double`, `bool`, `block_pos`, `item`, `block`, `gamemode`,
//                    `time`, `weather`, `entity`) + suggestions ;
//   - `dispatcher` : arbre de commandes (`CommandDispatcher`), parse/execute,
//                    suggestions du Tab, usages de `/help`, erreurs
//                    `CommandSyntaxException` (`<--[HERE]`) ;
//   - `components` : composants texte JSON → segments `(texte, couleur)` et
//                    codes « legacy » `§` (rendu du chat) ;
//   - `commands`   : enregistrement des commandes + exécuteurs sur `App` +
//                    `run_command` (entrée du chat).
pub mod block_predicate;
pub mod commands;
pub mod components;
pub mod dispatcher;
pub mod parser;
pub mod spreadplayers;
pub mod types;

pub use commands::{
    dispatcher, normalize_command, run_command, run_command_outcome,
    run_command_outcome_with_source, run_command_silent, suggestions_for_app,
    suggestions_for_input,
};
pub use components::TextSegment;
pub use dispatcher::{CommandDispatcher, CommandSyntaxException, Context};
