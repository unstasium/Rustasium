//! Types communs aux mods, packs de ressources et shaders.
//!
//! Ces types ne dépendent d'aucune interface : ils décrivent les chargeurs,
//! les canaux de publication, la provenance d'un fichier et les hashes
//! utilisés par le lockfile.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// Chargeur de mods reconnu par les API et par les métadonnées locales.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Loader {
    /// Fabric.
    Fabric,
    /// Forge.
    Forge,
    /// NeoForge.
    NeoForge,
    /// Quilt.
    Quilt,
}

impl Loader {
    /// Nom canonique utilisé par Modrinth et CurseForge.
    pub fn as_str(self) -> &'static str {
        match self {
            Loader::Fabric => "fabric",
            Loader::Forge => "forge",
            Loader::NeoForge => "neoforge",
            Loader::Quilt => "quilt",
        }
    }

    /// Identifiant numérique CurseForge (`modLoaderType`).
    pub fn curseforge_id(self) -> u32 {
        match self {
            Loader::Forge => 1,
            Loader::Fabric => 4,
            Loader::Quilt => 5,
            Loader::NeoForge => 6,
        }
    }

    /// Analyse un nom de chargeur (insensible à la casse).
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "fabric" => Some(Loader::Fabric),
            "forge" => Some(Loader::Forge),
            "neoforge" | "neo_forge" => Some(Loader::NeoForge),
            "quilt" => Some(Loader::Quilt),
            _ => None,
        }
    }
}

impl Default for Loader {
    fn default() -> Self {
        Loader::Fabric
    }
}

impl fmt::Display for Loader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Loader {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Loader::parse(s).ok_or(())
    }
}

/// Canal de publication d'une version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReleaseChannel {
    /// Version stable.
    Release,
    /// Version bêta.
    Beta,
    /// Version alpha.
    Alpha,
}

impl ReleaseChannel {
    /// Nom canonique Modrinth.
    pub fn as_str(self) -> &'static str {
        match self {
            ReleaseChannel::Release => "release",
            ReleaseChannel::Beta => "beta",
            ReleaseChannel::Alpha => "alpha",
        }
    }

    /// Analyse un canal (inconnu ⇒ `None`).
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "release" | "stable" => Some(ReleaseChannel::Release),
            "beta" => Some(ReleaseChannel::Beta),
            "alpha" => Some(ReleaseChannel::Alpha),
            _ => None,
        }
    }

    /// Vrai si ce canal est accepté par le canal maximal demandé.
    ///
    /// `Release` n'accepte que les releases, `Beta` accepte releases et bêtas,
    /// `Alpha` accepte tout.
    pub fn accepts(self, candidate: ReleaseChannel) -> bool {
        candidate <= self
    }

    pub(crate) fn from_curseforge(value: u32) -> Option<Self> {
        match value {
            1 => Some(ReleaseChannel::Release),
            2 => Some(ReleaseChannel::Beta),
            3 => Some(ReleaseChannel::Alpha),
            _ => None,
        }
    }
}

impl Default for ReleaseChannel {
    fn default() -> Self {
        ReleaseChannel::Release
    }
}

impl fmt::Display for ReleaseChannel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Provenance d'une entrée du lockfile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModSource {
    /// Téléchargé depuis Modrinth.
    Modrinth,
    /// Téléchargé depuis CurseForge.
    CurseForge,
    /// Fichier local géré par le launcher.
    Local,
}

impl ModSource {
    /// Nom lisible.
    pub fn as_str(self) -> &'static str {
        match self {
            ModSource::Modrinth => "modrinth",
            ModSource::CurseForge => "curseforge",
            ModSource::Local => "local",
        }
    }
}

/// Algorithme du hash stocké dans le lockfile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HashAlgorithm {
    /// SHA-512 (Modrinth).
    Sha512,
    /// SHA-256 (CurseForge).
    Sha256,
    /// SHA-1 (repli CurseForge).
    Sha1,
}

impl HashAlgorithm {
    /// Nom lisible.
    pub fn as_str(self) -> &'static str {
        match self {
            HashAlgorithm::Sha512 => "sha512",
            HashAlgorithm::Sha256 => "sha256",
            HashAlgorithm::Sha1 => "sha1",
        }
    }

    /// Renvoie l'empreinte correspondante à partir d'un hash hexadécimal.
    pub fn hash_matches(self, actual: &str, expected: &str) -> bool {
        actual.eq_ignore_ascii_case(expected)
    }
}

impl fmt::Display for HashAlgorithm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Type de projet Modrinth demandé par une recherche.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProjectKind {
    /// Mod.
    Mod,
    /// Pack de ressources.
    ResourcePack,
    /// Shader.
    Shader,
    /// Datapack.
    Datapack,
    /// Plugin serveur.
    Plugin,
}

impl ProjectKind {
    /// Valeur acceptée par le facet Modrinth.
    pub fn as_str(self) -> &'static str {
        match self {
            ProjectKind::Mod => "mod",
            ProjectKind::ResourcePack => "resourcepack",
            ProjectKind::Shader => "shader",
            ProjectKind::Datapack => "datapack",
            ProjectKind::Plugin => "plugin",
        }
    }
}

impl Default for ProjectKind {
    fn default() -> Self {
        ProjectKind::Mod
    }
}

/// Type de dépendance déclarée par une version Modrinth.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DependencyKind {
    /// Dépendance obligatoire.
    Required,
    /// Dépendance optionnelle.
    Optional,
    /// Mod incompatible.
    Incompatible,
    /// Dépendance embarquée dans l'archive.
    Embedded,
    /// Type inconnu (compatibilité ascendante).
    #[serde(other)]
    Unknown,
}

impl DependencyKind {
    /// Analyse une valeur de l'API Modrinth.
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "required" => DependencyKind::Required,
            "optional" => DependencyKind::Optional,
            "incompatible" => DependencyKind::Incompatible,
            "embedded" => DependencyKind::Embedded,
            _ => DependencyKind::Unknown,
        }
    }
}

/// Erreur d'un téléchargement déjà présente dans `Error`, mais assortie de
/// l'algorithme de hash concerné.
pub(crate) fn hash_mismatch_message(
    algorithm: HashAlgorithm,
    path: &std::path::Path,
    expected: &str,
    actual: &str,
    url: &str,
) -> String {
    format!(
        "hash {} invalide pour {} : attendu {expected}, obtenu {actual} (source : {url})",
        algorithm.as_str(),
        path.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chargeurs_et_canaux() {
        assert_eq!(Loader::parse("NeoForge"), Some(Loader::NeoForge));
        assert_eq!(Loader::Fabric.curseforge_id(), 4);
        assert_eq!(Loader::NeoForge.curseforge_id(), 6);
        assert_eq!(Loader::parse("inconnu"), None);

        assert!(ReleaseChannel::Beta.accepts(ReleaseChannel::Release));
        assert!(ReleaseChannel::Beta.accepts(ReleaseChannel::Beta));
        assert!(!ReleaseChannel::Beta.accepts(ReleaseChannel::Alpha));
        assert!(ReleaseChannel::Alpha.accepts(ReleaseChannel::Alpha));
        assert_eq!(ReleaseChannel::parse("ALPHA"), Some(ReleaseChannel::Alpha));
    }

    #[test]
    fn hash_algorithm_compare_sans_casse() {
        assert!(HashAlgorithm::Sha512.hash_matches("ABCD", "abcd"));
        assert!(!HashAlgorithm::Sha512.hash_matches("abcd", "abce"));
        assert_eq!(HashAlgorithm::Sha256.as_str(), "sha256");
    }

    #[test]
    fn source_et_projet_serialises() {
        let json = serde_json::to_string(&ModSource::CurseForge).unwrap();
        assert_eq!(json, "\"curseforge\"");
        let json = serde_json::to_string(&ProjectKind::ResourcePack).unwrap();
        assert_eq!(json, "\"resourcepack\"");
    }

    #[test]
    fn canal_curseforge() {
        assert_eq!(
            ReleaseChannel::from_curseforge(1),
            Some(ReleaseChannel::Release)
        );
        assert_eq!(
            ReleaseChannel::from_curseforge(2),
            Some(ReleaseChannel::Beta)
        );
        assert_eq!(
            ReleaseChannel::from_curseforge(3),
            Some(ReleaseChannel::Alpha)
        );
        assert_eq!(ReleaseChannel::from_curseforge(9), None);
    }
}
