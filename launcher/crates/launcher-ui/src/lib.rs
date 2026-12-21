//! # launcher-ui — interface graphique MCRS (egui/eframe)
//!
//! L'interface est un simple consommateur du cœur [`launcher_core`] :
//! le runtime tokio vit dans [`backend`], les messages arrivent par un canal
//! `std::sync::mpsc` et la logique pure (états, filtres, formulaires) est
//! isolée dans [`state`] pour être testable sans affichage.
//!
//! ```no_run
//! # fn demo() {
//! let backend = launcher_ui::backend::Backend::new(egui::Context::default()).unwrap();
//! # let _ = backend;
//! # }
//! ```

#![forbid(unsafe_code)]
#![warn(missing_docs)]

/// Icône du projet MCRS (PNG 256×256 RGBA), embarquée dans le binaire pour
/// l'icône de fenêtre et le logo de l'interface.
pub const LOGO_PNG: &[u8] = include_bytes!("../assets/icon.png");

pub mod app;
pub mod backend;
pub mod i18n;
pub mod state;
pub mod ui;
