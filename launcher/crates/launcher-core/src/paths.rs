//! Arborescence de données du launcher.
//!
//! Racine par défaut : `dirs::data_dir()/mcrs-launcher`, surchargeable par
//! la variable d'environnement `MCRS_LAUNCHER_DIR`.
//!
//! ```text
//! <racine>/
//!   meta/version_manifest_v2.json       # manifeste Mojang mis en cache
//!   meta/versions/<id>.json             # JSON de version (cache)
//!   assets/indexes/<id>.json            # index d'assets (cache)
//!   assets/objects/<2 hex>/<sha1>       # objets d'assets
//!   libraries/<group>/<artifact>/...    # bibliothèques Maven
//!   versions/<id>/<id>.jar              # client.jar
//!   java/                               # JRE téléchargés
//!   instances/<id>/instance.json        # configuration d'une instance
//!   instances/<id>/game/                # mods/, saves/, resourcepacks/, logs/…
//!   instances/<id>/natives/             # natives extraites (≤ 1.12)
//!   instances/1.20.1/…                  # instance historique (compatibilité)
//! ```

use std::path::{Path, PathBuf};

use crate::error::{Error, Result};
use crate::SUPPORTED_VERSION;

/// Nom de la variable d'environnement qui surcharge la racine de données.
pub const ENV_DATA_DIR: &str = "MCRS_LAUNCHER_DIR";

/// Nom de dossier par défaut sous `dirs::data_dir()`.
pub const DEFAULT_DIR_NAME: &str = "mcrs-launcher";

/// Chemins de l'installation du launcher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LauncherPaths {
    root: PathBuf,
}

impl LauncherPaths {
    /// Crée un ensemble de chemins à partir d'une racine explicite.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Racine par défaut : `MCRS_LAUNCHER_DIR` si défini, sinon
    /// `dirs::data_dir()/mcrs-launcher`.
    pub fn from_env() -> Result<Self> {
        if let Ok(dir) = std::env::var(ENV_DATA_DIR) {
            if !dir.trim().is_empty() {
                return Ok(Self::new(dir));
            }
        }
        let data = dirs::data_dir().ok_or_else(|| {
            Error::msg(
                "impossible de déterminer le dossier de données utilisateur ; \
                 définissez MCRS_LAUNCHER_DIR",
            )
        })?;
        Ok(Self::new(data.join(DEFAULT_DIR_NAME)))
    }

    /// Racine de données.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Dossier `meta/`.
    pub fn meta_dir(&self) -> PathBuf {
        self.root.join("meta")
    }

    /// Cache du manifeste de versions.
    pub fn version_manifest(&self) -> PathBuf {
        self.meta_dir().join("version_manifest_v2.json")
    }

    /// Dossier des JSON de versions (`meta/versions`).
    pub fn versions_meta_dir(&self) -> PathBuf {
        self.meta_dir().join("versions")
    }

    /// JSON d'une version précise (`meta/versions/<id>.json`).
    pub fn version_json(&self, id: &str) -> PathBuf {
        self.versions_meta_dir().join(format!("{id}.json"))
    }

    /// Dossier `libraries/`.
    pub fn libraries_dir(&self) -> PathBuf {
        self.root.join("libraries")
    }

    /// Dossier `assets/`.
    pub fn assets_dir(&self) -> PathBuf {
        self.root.join("assets")
    }

    /// Dossier `assets/objects/`.
    pub fn assets_objects_dir(&self) -> PathBuf {
        self.assets_dir().join("objects")
    }

    /// Dossier `assets/indexes/`.
    pub fn assets_indexes_dir(&self) -> PathBuf {
        self.assets_dir().join("indexes")
    }

    /// Chemin d'un objet d'assets à partir de son hash SHA-1.
    pub fn asset_object(&self, hash: &str) -> PathBuf {
        let prefix = hash.get(..2).unwrap_or("00");
        self.assets_objects_dir().join(prefix).join(hash)
    }

    /// Dossier `versions/` (jars client).
    pub fn versions_dir(&self) -> PathBuf {
        self.root.join("versions")
    }

    /// Chemin du `client.jar` d'une version.
    pub fn client_jar(&self, id: &str) -> PathBuf {
        self.versions_dir().join(id).join(format!("{id}.jar"))
    }

    /// Dossier `java/` (JRE téléchargés).
    pub fn java_dir(&self) -> PathBuf {
        self.root.join("java")
    }

    /// Dossier `instances/`.
    pub fn instances_dir(&self) -> PathBuf {
        self.root.join("instances")
    }

    /// Dossier d'une instance par identifiant (`instances/<id>/`).
    ///
    /// L'identifiant doit avoir été validé en amont (voir
    /// [`crate::instance::validate_instance_id`]) : cette méthode ne fait
    /// qu'assembler un chemin.
    pub fn instance_dir_for(&self, id: &str) -> PathBuf {
        self.instances_dir().join(id)
    }

    /// Fichier `instance.json` d'une instance (`instances/<id>/instance.json`).
    pub fn instance_json_for(&self, id: &str) -> PathBuf {
        self.instance_dir_for(id).join("instance.json")
    }

    /// Dossier `natives/` d'une instance.
    pub fn instance_natives_dir_for(&self, id: &str) -> PathBuf {
        self.instance_dir_for(id).join("natives")
    }

    /// Journal `game/logs/latest.log` d'une instance.
    pub fn instance_log_for(&self, id: &str) -> PathBuf {
        self.instance_dir_for(id)
            .join("game")
            .join("logs")
            .join("latest.log")
    }

    /// Dossier de l'instance historique (`instances/1.20.1/`).
    ///
    /// Conservé pour la compatibilité avec l'installation mono-instance : les
    /// nouvelles instances passent par [`Self::instance_dir_for`].
    pub fn instance_dir(&self) -> PathBuf {
        self.instance_dir_for(SUPPORTED_VERSION)
    }

    /// Fichier `instance.json` de l'instance historique.
    pub fn instance_json(&self) -> PathBuf {
        self.instance_json_for(SUPPORTED_VERSION)
    }

    /// Dossier `natives/` de l'instance historique.
    pub fn instance_natives_dir(&self) -> PathBuf {
        self.instance_natives_dir_for(SUPPORTED_VERSION)
    }

    /// Dossier `accounts/` (métadonnées des comptes Microsoft).
    pub fn accounts_dir(&self) -> PathBuf {
        self.root.join("accounts")
    }

    /// Fichier `accounts/microsoft.json`.
    pub fn microsoft_account_file(&self) -> PathBuf {
        self.accounts_dir().join("microsoft.json")
    }

    /// Dossier d'un composant JRE téléchargé (`java/<composant>`).
    pub fn jre_dir(&self, component: &str) -> PathBuf {
        self.java_dir().join(component)
    }

    /// Chemin du journal `game/logs/latest.log` de l'instance historique.
    pub fn instance_log(&self) -> PathBuf {
        self.instance_log_for(SUPPORTED_VERSION)
    }
}

/// Vérifie qu'un pseudo hors ligne est plausible (règles Mojang 3-16).
pub fn validate_username(name: &str) -> Result<()> {
    let ok = (3..=16).contains(&name.chars().count())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if ok {
        Ok(())
    } else {
        Err(Error::InvalidUsername(name.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chemins_conformes() {
        let p = LauncherPaths::new("/data");
        assert_eq!(
            p.version_manifest(),
            PathBuf::from("/data/meta/version_manifest_v2.json")
        );
        assert_eq!(
            p.version_json("1.20.1"),
            PathBuf::from("/data/meta/versions/1.20.1.json")
        );
        assert_eq!(
            p.asset_object("abcdef"),
            PathBuf::from("/data/assets/objects/ab/abcdef")
        );
        assert_eq!(
            p.client_jar("1.20.1"),
            PathBuf::from("/data/versions/1.20.1/1.20.1.jar")
        );
        assert_eq!(
            p.instance_json(),
            PathBuf::from("/data/instances/1.20.1/instance.json")
        );
        assert_eq!(
            p.instance_log(),
            PathBuf::from("/data/instances/1.20.1/game/logs/latest.log")
        );
        assert_eq!(p.libraries_dir(), PathBuf::from("/data/libraries"));
        assert_eq!(p.assets_dir(), PathBuf::from("/data/assets"));
    }

    #[test]
    fn pseudos_invalides_rejetes() {
        assert!(validate_username("Steve").is_ok());
        assert!(validate_username("ab").is_err());
        assert!(validate_username("a b").is_err());
        assert!(validate_username("a".repeat(17).as_str()).is_err());
    }
}
