//! Lockfile `.mcrs/mods.lock.json`.
//!
//! Le lockfile recense les archives installées par le launcher : projet,
//! version, nom de fichier, empreinte et provenance. Il permet les mises à
//! jour et la suppression sans rescanner les métadonnées des jars.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

use super::errors::{io, msg};

use super::model::{HashAlgorithm, ModSource};

/// Version courante du format de lockfile.
pub const LOCKFILE_VERSION: u32 = 1;

fn default_version() -> u32 {
    LOCKFILE_VERSION
}

/// Une archive installée par le launcher et suivie dans le lockfile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockedMod {
    /// Provenance (Modrinth, CurseForge, local).
    pub source: ModSource,
    /// Identifiant du projet sur la plateforme.
    pub project_id: String,
    /// Identifiant de la version installée.
    pub version_id: String,
    /// Nom de fichier final (sans suffixe `.disabled`).
    pub file_name: String,
    /// Empreinte hexadécimale du fichier.
    pub hash: String,
    /// Algorithme de l'empreinte.
    pub hash_algorithm: HashAlgorithm,
    /// Taille en octets, si connue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    /// Titre lisible du projet, si connu.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Slug du projet, si connu.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slug: Option<String>,
}

/// Contenu persistant du lockfile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModsLockfile {
    /// Version du format.
    pub version: u32,
    /// Entrées triées par ordre d'installation.
    pub mods: Vec<LockedMod>,
}

impl Default for ModsLockfile {
    fn default() -> Self {
        Self {
            version: default_version(),
            mods: Vec::new(),
        }
    }
}

impl ModsLockfile {
    /// Charge le lockfile ; un fichier absent renvoie un lockfile vide.
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let bytes = std::fs::read(path).map_err(|e| io(path, e))?;
        let text = String::from_utf8(bytes)
            .map_err(|e| msg(format!("lockfile non UTF-8 ({}) : {e}", path.display())))?;
        let lock: Self = serde_json::from_str(&text).map_err(|source| Error::Json {
            path: path.to_path_buf(),
            source,
        })?;
        if lock.version > LOCKFILE_VERSION {
            return Err(msg(format!(
                "lockfile {} trop récent (version {}, supportée : {})",
                path.display(),
                lock.version,
                LOCKFILE_VERSION
            )));
        }
        Ok(lock)
    }

    /// Enregistre le lockfile de façon atomique.
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| io(parent, e))?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| msg(format!("sérialisation du lockfile impossible : {e}")))?;
        let tmp = PathBuf::from(format!("{}.tmp", path.to_string_lossy()));
        std::fs::write(&tmp, json).map_err(|e| io(&tmp, e))?;
        std::fs::rename(&tmp, path).map_err(|e| io(path, e))?;
        Ok(())
    }

    /// Cherche une entrée par identifiant de projet.
    pub fn get(&self, project_id: &str) -> Option<&LockedMod> {
        self.mods.iter().find(|m| m.project_id == project_id)
    }

    /// Ajoute ou remplace l'entrée d'un projet.
    pub fn upsert(&mut self, entry: LockedMod) {
        if let Some(existing) = self
            .mods
            .iter_mut()
            .find(|m| m.project_id == entry.project_id)
        {
            *existing = entry;
        } else {
            self.mods.push(entry);
        }
    }

    /// Retire un projet ; renvoie l'entrée supprimée.
    pub fn remove(&mut self, project_id: &str) -> Option<LockedMod> {
        let index = self.mods.iter().position(|m| m.project_id == project_id)?;
        Some(self.mods.remove(index))
    }

    /// Vrai si le lockfile suit déjà ce projet.
    pub fn contains(&self, project_id: &str) -> bool {
        self.get(project_id).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(project: &str, version: &str, file: &str) -> LockedMod {
        LockedMod {
            source: ModSource::Modrinth,
            project_id: project.into(),
            version_id: version.into(),
            file_name: file.into(),
            hash: "abcd".into(),
            hash_algorithm: HashAlgorithm::Sha512,
            size: Some(12),
            title: Some("Exemple".into()),
            slug: None,
        }
    }

    #[test]
    fn aller_retour_et_upsert() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".mcrs/mods.lock.json");
        let mut lock = ModsLockfile::load(&path).unwrap();
        assert!(lock.mods.is_empty());
        lock.upsert(entry("a", "1", "a.jar"));
        lock.upsert(entry("b", "1", "b.jar"));
        lock.upsert(entry("a", "2", "a-2.jar"));
        lock.save(&path).unwrap();

        let loaded = ModsLockfile::load(&path).unwrap();
        assert_eq!(loaded.version, LOCKFILE_VERSION);
        assert_eq!(loaded.mods.len(), 2);
        assert_eq!(loaded.get("a").unwrap().version_id, "2");
        assert!(loaded.contains("b"));

        let mut loaded = loaded;
        let removed = loaded.remove("a").unwrap();
        assert_eq!(removed.file_name, "a-2.jar");
        assert!(!loaded.contains("a"));
    }

    #[test]
    fn version_future_rejetee() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mods.lock.json");
        std::fs::write(
            &path,
            format!("{{\"version\": {}, \"mods\": []}}", LOCKFILE_VERSION + 1),
        )
        .unwrap();
        assert!(ModsLockfile::load(&path).is_err());
    }
}
