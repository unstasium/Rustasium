//! Métadonnées Mojang : manifeste de versions, JSON de version, index d'assets.
//!
//! Les structures reproduisent le format officiel `piston-meta`
//! (<https://piston-meta.mojang.com/mc/game/version_manifest_v2.json>).
//! Tous les champs facultatifs sont des `Option` afin de permettre la
//! résolution `inheritsFrom` (un JSON dérivé ne redéfinit qu'une partie).

pub mod natives;
pub mod resolve;
pub mod rules;

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

/// Manifeste des versions (`version_manifest_v2.json`).
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct VersionManifest {
    /// Dernières versions release/snapshot.
    pub latest: LatestVersions,
    /// Toutes les versions connues, de la plus récente à la plus ancienne.
    pub versions: Vec<ManifestVersion>,
}

/// Dernières versions publiées.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct LatestVersions {
    /// Dernière version stable.
    pub release: String,
    /// Dernière snapshot.
    pub snapshot: String,
}

/// Entrée du manifeste pour une version.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestVersion {
    /// Identifiant de version (ex. `1.20.1`).
    pub id: String,
    /// Type : `release`, `snapshot`, `old_beta`, `old_alpha`.
    #[serde(rename = "type")]
    pub version_type: String,
    /// URL du JSON détaillé.
    pub url: String,
    /// SHA-1 du JSON détaillé.
    #[serde(default)]
    pub sha1: Option<String>,
    /// Date de publication ISO-8601.
    #[serde(default)]
    pub release_time: Option<String>,
    /// Date de mise à jour ISO-8601.
    #[serde(default)]
    pub time: Option<String>,
    /// Niveau de conformité.
    #[serde(default)]
    pub compliance_level: Option<u32>,
}

impl VersionManifest {
    /// Cherche une version par identifiant.
    pub fn find(&self, id: &str) -> Option<&ManifestVersion> {
        self.versions.iter().find(|v| v.id == id)
    }
}

/// JSON détaillé d'une version.
///
/// `Default` permet de construire un enfant sans champ puis de le fusionner.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct VersionJson {
    /// Identifiant de version.
    pub id: Option<String>,
    /// Version parente dont celle-ci hérite (`inheritsFrom`).
    pub inherits_from: Option<String>,
    /// Classe principale à lancer.
    pub main_class: Option<String>,
    /// Identifiant de l'index d'assets (ex. `5`).
    pub assets: Option<String>,
    /// Informations sur l'index d'assets.
    pub asset_index: Option<AssetIndexInfo>,
    /// Téléchargements (client, server, mappings…).
    pub downloads: Option<Downloads>,
    /// Version de Java requise.
    pub java_version: Option<JavaVersion>,
    /// Bibliothèques.
    pub libraries: Vec<Library>,
    /// Arguments structurés (format moderne).
    pub arguments: Option<Arguments>,
    /// Ancien format d'arguments (chaîne unique, versions < 1.13).
    pub minecraft_arguments: Option<String>,
    /// Configuration de logging (log4j), ignorée en P0.
    pub logging: Option<serde_json::Value>,
    /// Type de version (`release`, `snapshot`…).
    #[serde(rename = "type")]
    pub version_type: Option<String>,
    /// Date de publication.
    pub release_time: Option<String>,
    /// Date de mise à jour.
    pub time: Option<String>,
    /// Niveau de conformité.
    pub compliance_level: Option<u32>,
    /// Version minimale de launcher requise.
    pub minimum_launcher_version: Option<u32>,
}

impl VersionJson {
    /// Parse un JSON de version depuis une chaîne, en annotant le chemin en cas d'erreur.
    pub fn from_json_str(json: &str, path: &std::path::Path) -> Result<Self> {
        serde_json::from_str(json).map_err(|source| Error::Json {
            path: path.to_path_buf(),
            source,
        })
    }

    /// `true` si la version utilise l'ancien champ `minecraftArguments`.
    pub fn is_legacy_arguments(&self) -> bool {
        self.arguments.is_none() && self.minecraft_arguments.is_some()
    }
}

/// Informations sur l'index d'assets.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetIndexInfo {
    /// Identifiant (`5`, `17`…).
    pub id: String,
    /// SHA-1 du fichier d'index.
    pub sha1: String,
    /// Taille en octets.
    pub size: u64,
    /// Taille totale des objets.
    #[serde(default)]
    pub total_size: Option<u64>,
    /// URL de téléchargement.
    pub url: String,
}

/// Ensemble des téléchargements d'une version.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Downloads {
    /// Jar client.
    pub client: Option<DownloadInfo>,
    /// Jar serveur.
    pub server: Option<DownloadInfo>,
    /// Mappings client.
    pub client_mappings: Option<DownloadInfo>,
    /// Mappings serveur.
    pub server_mappings: Option<DownloadInfo>,
}

/// Description d'un fichier téléchargeable.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct DownloadInfo {
    /// SHA-1 attendu.
    pub sha1: String,
    /// Taille en octets.
    pub size: u64,
    /// URL.
    pub url: String,
    /// Chemin relatif Maven (bibliothèques uniquement).
    #[serde(default)]
    pub path: Option<String>,
}

/// Version de Java requise par une version du jeu.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JavaVersion {
    /// Composant Mojang (ex. `java-runtime-gamma`).
    #[serde(default)]
    pub component: Option<String>,
    /// Version majeure (8, 17, 21…).
    pub major_version: u32,
}

/// Une bibliothèque Maven.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Library {
    /// Coordonnées Maven `group:artifact:version[:classifier]`.
    pub name: String,
    /// Dépôt Maven direct (bibliothèques sans `downloads`).
    #[serde(default)]
    pub url: Option<String>,
    /// Téléchargements officiels.
    #[serde(default)]
    pub downloads: Option<LibraryDownloads>,
    /// Correspondance OS → classifier natif (`{"linux": "natives-linux"}`).
    #[serde(default)]
    pub natives: Option<HashMap<String, String>>,
    /// Règles d'applicabilité.
    #[serde(default)]
    pub rules: Option<Vec<Rule>>,
    /// Instructions d'extraction des natives.
    #[serde(default)]
    pub extract: Option<Extract>,
    /// Hash SHA-1 fourni hors `downloads` (dépôt Maven direct).
    #[serde(default)]
    pub sha1: Option<String>,
    /// Taille associée au hash direct.
    #[serde(default)]
    pub size: Option<u64>,
}

/// Téléchargements d'une bibliothèque.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct LibraryDownloads {
    /// Artefact principal.
    pub artifact: Option<DownloadInfo>,
    /// Artefacts classifiés (natives).
    pub classifiers: Option<HashMap<String, DownloadInfo>>,
}

/// Instructions d'extraction.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Extract {
    /// Motifs exclus (ex. `["META-INF/"]`).
    pub exclude: Vec<String>,
}

/// Une règle d'applicabilité.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Rule {
    /// Action si la règle correspond.
    pub action: RuleAction,
    /// Condition sur l'OS.
    #[serde(default)]
    pub os: Option<OsRule>,
    /// Conditions sur les fonctionnalités (démo, résolution…).
    #[serde(default)]
    pub features: Option<HashMap<String, bool>>,
}

/// Action d'une règle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RuleAction {
    /// Autorise.
    Allow,
    /// Interdit.
    Disallow,
}

/// Condition sur le système d'exploitation.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct OsRule {
    /// Nom : `linux`, `windows`, `osx`.
    pub name: Option<String>,
    /// Architecture : `x86`, `x86_64`, `arm64`.
    pub arch: Option<String>,
    /// Regex sur la version du système.
    pub version: Option<String>,
}

/// Arguments structurés d'une version moderne.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Arguments {
    /// Arguments de la JVM.
    pub jvm: Vec<Argument>,
    /// Arguments du jeu.
    pub game: Vec<Argument>,
}

/// Un argument : soit une chaîne simple, soit conditionnel.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(untagged)]
pub enum Argument {
    /// Valeur inconditionnelle.
    Plain(String),
    /// Valeur conditionnée par des règles.
    Conditional {
        /// Règles d'applicabilité.
        rules: Vec<Rule>,
        /// Valeur(s) si les règles autorisent.
        value: ArgumentValue,
    },
}

/// Valeur d'un argument conditionnel : une chaîne ou une liste.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(untagged)]
pub enum ArgumentValue {
    /// Une seule valeur.
    Single(String),
    /// Plusieurs valeurs.
    Multiple(Vec<String>),
}

impl ArgumentValue {
    /// Itère sur les valeurs sous forme de tranche de chaînes.
    pub fn as_slice(&self) -> Vec<&str> {
        match self {
            ArgumentValue::Single(s) => vec![s.as_str()],
            ArgumentValue::Multiple(v) => v.iter().map(String::as_str).collect(),
        }
    }
}

/// Index d'assets (`assets/indexes/<id>.json`).
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct AssetsIndex {
    /// Objets indexés par chemin logique.
    pub objects: HashMap<String, AssetObject>,
}

/// Objet d'asset adressé par contenu.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct AssetObject {
    /// Hash SHA-1.
    pub hash: String,
    /// Taille en octets.
    pub size: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn argument_untagged() {
        let plain: Argument = serde_json::from_str(r#""--username""#).unwrap();
        assert!(matches!(plain, Argument::Plain(_)));

        let cond: Argument = serde_json::from_str(
            r#"{"rules":[{"action":"allow","features":{"is_demo_user":true}}],"value":"--demo"}"#,
        )
        .unwrap();
        match cond {
            Argument::Conditional { rules, value } => {
                assert_eq!(rules.len(), 1);
                assert_eq!(value.as_slice(), vec!["--demo"]);
            }
            _ => panic!("attendu conditionnel"),
        }
    }
}
