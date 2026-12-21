//! Petits constructeurs d'erreurs locaux au module `mods`.
//!
//! `Error::io` et `Error::msg` sont `pub(crate)` dans le crate
//! `launcher-core`. Les tests d'intégration incluent ce module par chemin
//! (tant que `lib.rs` n'est pas câblé) ; ces helpers gardent le code
//! utilisable dans les deux contextes.

use std::path::PathBuf;

use crate::error::Error;

/// Construit une erreur d'E/S annotée.
pub(crate) fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Error {
    Error::Io {
        path: path.into(),
        source,
    }
}

/// Construit une erreur de message.
pub(crate) fn msg(message: impl Into<String>) -> Error {
    Error::Message(message.into())
}
