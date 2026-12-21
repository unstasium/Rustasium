//! Filtrage des logs console : silencieux par défaut en mode normal/release.
//!
//! Les messages de diagnostic verbeux (`[GPU]`, `[WORLDGEN]`, `[LIGHT]`,
//! `[PRELOAD]`, `[JOUEUR]`/`[ENTITÉ]`/`[CIEL]` de repli, compteur FPS
//! périodique, `assets : …`) ne sont émis que si :
//!   * `--verbose` (ou `-v`) est passé en ligne de commande, ou
//!   * `MC_VERBOSE` est défini (non vide et différent de `0`), ou
//!   * `RUST_LOG` contient `debug` ou `trace`.
//!
//! Les benchmarks (`MC_PERF`, `MC_STATS`) gardent leurs propres sorties et
//! l'overlay F3 affiche les statistiques à l'écran sans écrire dans la console.

use std::sync::OnceLock;

/// Vrai si les logs de diagnostic verbeux sont activés (cf. en-tête du module).
pub fn enabled() -> bool {
    static FLAG: OnceLock<bool> = OnceLock::new();
    *FLAG.get_or_init(|| {
        if std::env::args()
            .skip(1)
            .any(|a| a == "--verbose" || a == "-v")
        {
            return true;
        }
        if let Some(v) = std::env::var_os("MC_VERBOSE") {
            let s = v.to_string_lossy();
            if !s.is_empty() && s != "0" && !s.eq_ignore_ascii_case("false") {
                return true;
            }
        }
        std::env::var("RUST_LOG")
            .map(|v| {
                let v = v.to_ascii_lowercase();
                v.contains("debug") || v.contains("trace")
            })
            .unwrap_or(false)
    })
}

/// Écrit sur stderr uniquement si [`enabled`] est vrai (voir `crate::vlog!`).
#[macro_export]
macro_rules! vlog {
    ($($arg:tt)*) => {
        if $crate::verbose::enabled() {
            eprintln!($($arg)*);
        }
    };
}
