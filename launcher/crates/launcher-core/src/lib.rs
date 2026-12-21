//! # launcher-core — cœur du launcher MCRS
//!
//! Toute la logique d'installation et de lancement de Minecraft, sans
//! dépendance à une interface : manifestes Mojang, téléchargement vérifié
//! (SHA-1), assets, natives, instances multiples (import/export Prism,
//! MultiMC et `.minecraft`) et construction de la ligne de commande Java.
//! Le lancement effectif du launcher (UI et CLI) passe désormais exclusivement
//! par le module [`engine`] : binaire Rust `minecraft_rs`, sans Java, JRE,
//! manifeste Mojang ni compte Microsoft. Le flux Java de [`launch`] reste
//! disponible pour compatibilité et tests, mais n'est plus appelé.
//! Fournit aussi les mises à jour du launcher vérifiées par SHA-256
//! (`latest.json`).
//!
//! ```no_run
//! # async fn demo() -> launcher_core::Result<()> {
//! use std::sync::Arc;
//! use launcher_core::{download::{Downloader, NoProgress}, install::{install_version, InstallOptions}, paths::LauncherPaths};
//!
//! let paths = LauncherPaths::from_env()?;
//! let downloader = Downloader::new(16, Arc::new(NoProgress))?;
//! let report = install_version(&paths, &downloader, launcher_core::SUPPORTED_VERSION, &InstallOptions::default()).await?;
//! println!("{} fichiers, {:.1} Mo", report.files_downloaded, report.megabytes());
//! # Ok(())
//! # }
//! ```

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod assets;
pub mod auth;
pub mod content;
pub mod download;
pub mod engine;
pub mod error;
pub mod game_options;
pub mod install;
pub mod instance;
pub mod instances;
pub mod jre;
pub mod launch;
pub mod loader;
pub mod meta;
pub mod modpack_install;
pub mod modpacks;
pub mod mods;
pub mod paths;
pub mod prism;
pub mod prism_java;
pub mod proxy;
pub mod servers;
pub mod settings;
pub mod update;

pub use error::{Error, Result};
pub use paths::LauncherPaths;

/// Version de Minecraft prise en charge (unique).
pub const SUPPORTED_VERSION: &str = "1.20.1";
