//! Client CurseForge (API Core v1).
//!
//! CurseForge exige une clé API. La clé est lue depuis les réglages du
//! launcher ou, à défaut, depuis `MCRS_CURSEFORGE_API_KEY` /
//! `CURSEFORGE_API_KEY`. Sans clé, le client n'est pas construit et le
//! launcher doit simplement désactiver l'onglet CurseForge.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

use super::errors::msg;

use super::download::{download_verified, ExpectedHash, VerifiedDownload};
use super::model::{Loader, ReleaseChannel};

/// URL de base de l'API CurseForge.
pub const CURSEFORGE_API_URL: &str = "https://api.curseforge.com";

/// Identifiant CurseForge du jeu Minecraft.
pub const CURSEFORGE_MINECRAFT_GAME_ID: u32 = 432;

/// Identifiant CurseForge de la classe « mods ».
pub const CURSEFORGE_MODS_CLASS_ID: u32 = 6;

/// Variable d'environnement de la clé API CurseForge (prioritaire).
pub const ENV_CURSEFORGE_API_KEY: &str = "MCRS_CURSEFORGE_API_KEY";

/// Variable d'environnement de repli.
pub const ENV_CURSEFORGE_API_KEY_FALLBACK: &str = "CURSEFORGE_API_KEY";

/// Message affiché lorsque CurseForge est désactivé faute de clé.
pub const CURSEFORGE_DISABLED_MESSAGE: &str = "CurseForge désactivé : aucune clé API configurée \
(définissez la variable MCRS_CURSEFORGE_API_KEY ou le champ curseforge_api_key des réglages)";

/// Catégorie CurseForge.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CurseCategory {
    /// Identifiant.
    #[serde(default)]
    pub id: u64,
    /// Nom.
    #[serde(default)]
    pub name: String,
    /// Slug.
    #[serde(default)]
    pub slug: String,
}

/// Liens externes d'un projet CurseForge.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CurseLinks {
    /// Page du projet.
    #[serde(default)]
    pub website_url: Option<String>,
    /// Icône.
    #[serde(default)]
    pub icon_url: Option<String>,
}

/// Projet CurseForge.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CurseMod {
    /// Identifiant du mod.
    pub id: u64,
    /// Nom.
    #[serde(default)]
    pub name: String,
    /// Slug.
    #[serde(default)]
    pub slug: String,
    /// Résumé.
    #[serde(default)]
    pub summary: String,
    /// Nombre de téléchargements.
    #[serde(default)]
    pub download_count: u64,
    /// Catégories.
    #[serde(default)]
    pub categories: Vec<CurseCategory>,
    /// Derniers fichiers publiés.
    #[serde(default)]
    pub latest_files: Vec<CurseFile>,
    /// Liens.
    #[serde(default)]
    pub links: CurseLinks,
}

/// Hash publiés par CurseForge.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CurseHashes {
    /// SHA-1.
    #[serde(default)]
    pub sha1: Option<String>,
    /// SHA-256.
    #[serde(default)]
    pub sha256: Option<String>,
}

/// Dépendance déclarée par un fichier CurseForge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CurseDependency {
    /// Identifiant du mod dépendant.
    #[serde(default)]
    pub mod_id: u64,
    /// Type de relation (1 = requis, 2 = intégré, 3 = optionnel…).
    #[serde(default)]
    pub relation_type: u32,
}

/// Fichier publié sur CurseForge.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CurseFile {
    /// Identifiant du fichier.
    pub id: u64,
    /// Mod parent.
    #[serde(default)]
    pub mod_id: u64,
    /// Nom affiché.
    #[serde(default)]
    pub display_name: String,
    /// Nom de fichier.
    #[serde(default)]
    pub file_name: String,
    /// Date de publication.
    #[serde(default)]
    pub file_date: Option<String>,
    /// Taille en octets.
    #[serde(default)]
    pub file_length: u64,
    /// Type de publication (1 release, 2 bêta, 3 alpha).
    #[serde(default)]
    pub release_type: u32,
    /// URL de téléchargement (absente si distribution désactivée).
    #[serde(default)]
    pub download_url: Option<String>,
    /// Versions de jeu et chargeurs (`["1.20.1", "Fabric"]`).
    #[serde(default)]
    pub game_versions: Vec<String>,
    /// Dépendances.
    #[serde(default)]
    pub dependencies: Vec<CurseDependency>,
    /// Hashes.
    #[serde(default)]
    pub hashes: CurseHashes,
}

impl CurseFile {
    /// Canal de publication (inconnu ⇒ `Release`).
    pub fn channel(&self) -> ReleaseChannel {
        ReleaseChannel::from_curseforge(self.release_type).unwrap_or(ReleaseChannel::Release)
    }

    /// Vrai si le fichier cible cette version de jeu.
    pub fn supports_game_version(&self, game_version: &str) -> bool {
        self.game_versions.is_empty()
            || self.game_versions.iter().any(|value| value == game_version)
    }

    /// Vrai si le fichier cible ce chargeur.
    pub fn supports_loader(&self, loader: Loader) -> bool {
        self.game_versions.is_empty()
            || self
                .game_versions
                .iter()
                .any(|value| Loader::parse(value) == Some(loader))
    }

    /// Empreinte la plus forte disponible.
    pub(crate) fn expected_hash(&self) -> Option<ExpectedHash> {
        ExpectedHash::strongest(
            None,
            self.hashes.sha256.as_deref(),
            self.hashes.sha1.as_deref(),
        )
    }
}

/// Pagination d'une réponse CurseForge.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CursePagination {
    /// Index de départ.
    #[serde(default)]
    pub index: u32,
    /// Taille de page.
    #[serde(default)]
    pub page_size: u32,
    /// Nombre total de résultats.
    #[serde(default)]
    pub total_count: u32,
}

/// Enveloppe des réponses CurseForge.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CurseResponse<T> {
    /// Données utiles.
    pub data: T,
    /// Pagination éventuelle.
    #[serde(default)]
    pub pagination: Option<CursePagination>,
}

/// Critères de recherche CurseForge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CurseSearchQuery {
    /// Texte recherché.
    pub search: String,
    /// Version de jeu.
    pub game_version: Option<String>,
    /// Chargeur.
    pub loader: Option<Loader>,
    /// Identifiant de classe (`6` = mods).
    pub class_id: u32,
    /// Index de départ.
    pub index: u32,
    /// Taille de page (1 à 50).
    pub page_size: u32,
}

impl Default for CurseSearchQuery {
    fn default() -> Self {
        Self {
            search: String::new(),
            game_version: None,
            loader: None,
            class_id: CURSEFORGE_MODS_CLASS_ID,
            index: 0,
            page_size: 20,
        }
    }
}

/// Filtre de versions CurseForge.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CurseVersionFilter {
    /// Version de jeu acceptée.
    pub game_version: Option<String>,
    /// Chargeur accepté.
    pub loader: Option<Loader>,
    /// Canal maximal accepté.
    pub channel: Option<ReleaseChannel>,
}

impl CurseVersionFilter {
    /// Vrai si le fichier satisfait le filtre.
    pub fn accepts(&self, file: &CurseFile) -> bool {
        if let Some(game_version) = &self.game_version {
            if !file.supports_game_version(game_version) {
                return false;
            }
        }
        if let Some(loader) = self.loader {
            if !file.supports_loader(loader) {
                return false;
            }
        }
        if let Some(channel) = self.channel {
            if !channel.accepts(file.channel()) {
                return false;
            }
        }
        true
    }
}

/// Client HTTP de l'API CurseForge.
#[derive(Debug, Clone)]
pub struct CurseForgeClient {
    base_url: String,
    api_key: String,
    client: reqwest::Client,
}

impl CurseForgeClient {
    /// Construit un client avec une clé explicite (non vide).
    pub fn new(api_key: impl Into<String>) -> Result<Self> {
        Self::with_base_url(api_key, CURSEFORGE_API_URL)
    }

    /// Construit un client sur une autre URL (tests, proxy).
    pub fn with_base_url(api_key: impl Into<String>, base_url: impl Into<String>) -> Result<Self> {
        let api_key = api_key.into().trim().to_string();
        if api_key.is_empty() {
            return Err(msg(CURSEFORGE_DISABLED_MESSAGE));
        }
        let client = reqwest::Client::builder()
            .user_agent(concat!(
                "mcrs-launcher/",
                env!("CARGO_PKG_VERSION"),
                " (+https://curseforge.com)"
            ))
            .timeout(Duration::from_secs(120))
            .connect_timeout(Duration::from_secs(30))
            .build()
            .map_err(|source| Error::Http {
                url: "client HTTP CurseForge".into(),
                source,
            })?;
        Ok(Self {
            base_url: base_url.into().trim_end_matches('/').to_string(),
            api_key,
            client,
        })
    }

    /// Lit la clé depuis l'environnement.
    pub fn api_key_from_env() -> Option<String> {
        for key in [ENV_CURSEFORGE_API_KEY, ENV_CURSEFORGE_API_KEY_FALLBACK] {
            if let Ok(value) = std::env::var(key) {
                let value = value.trim();
                if !value.is_empty() {
                    return Some(value.to_string());
                }
            }
        }
        None
    }

    /// Construit le client depuis l'environnement.
    pub fn from_env() -> Result<Self> {
        match Self::api_key_from_env() {
            Some(key) => Self::new(key),
            None => Err(msg(CURSEFORGE_DISABLED_MESSAGE)),
        }
    }

    /// Construit le client depuis les réglages du launcher, avec repli sur
    /// l'environnement.
    pub fn from_settings(settings: &crate::settings::LauncherSettings) -> Result<Self> {
        let key = settings.curseforge_api_key.trim();
        if !key.is_empty() {
            return Self::new(key);
        }
        Self::from_env()
    }

    /// Vrai si une clé est configurée dans l'environnement ou les réglages.
    pub fn is_available(settings: &crate::settings::LauncherSettings) -> bool {
        !settings.curseforge_api_key.trim().is_empty() || Self::api_key_from_env().is_some()
    }

    /// URL de base.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Recherche des projets.
    pub async fn search(&self, query: &CurseSearchQuery) -> Result<CurseResponse<Vec<CurseMod>>> {
        let mut params: Vec<(&str, String)> = vec![
            ("gameId", CURSEFORGE_MINECRAFT_GAME_ID.to_string()),
            ("classId", query.class_id.to_string()),
            ("searchFilter", query.search.clone()),
            ("index", query.index.to_string()),
            ("pageSize", query.page_size.clamp(1, 50).to_string()),
        ];
        if let Some(game_version) = &query.game_version {
            params.push(("gameVersion", game_version.clone()));
        }
        if let Some(loader) = query.loader {
            params.push(("modLoaderType", loader.curseforge_id().to_string()));
        }
        let url = format!("{}/v1/mods/search", self.base_url);
        self.get_json(&url, &params).await
    }

    /// Récupère un projet par identifiant.
    pub async fn project(&self, mod_id: u64) -> Result<CurseMod> {
        let url = format!("{}/v1/mods/{mod_id}", self.base_url);
        let response: CurseResponse<CurseMod> = self.get_json(&url, &[]).await?;
        Ok(response.data)
    }

    /// Liste les fichiers d'un projet.
    pub async fn versions(
        &self,
        mod_id: u64,
        filter: &CurseVersionFilter,
    ) -> Result<Vec<CurseFile>> {
        let mut params: Vec<(&str, String)> = Vec::new();
        if let Some(game_version) = &filter.game_version {
            params.push(("gameVersion", game_version.clone()));
        }
        if let Some(loader) = filter.loader {
            params.push(("modLoaderType", loader.curseforge_id().to_string()));
        }
        let url = format!("{}/v1/mods/{mod_id}/files", self.base_url);
        let response: CurseResponse<Vec<CurseFile>> = self.get_json(&url, &params).await?;
        Ok(response
            .data
            .into_iter()
            .filter(|file| filter.accepts(file))
            .collect())
    }

    /// Sélectionne le fichier le plus récent accepté par le canal.
    pub fn latest_file(&self, files: &[CurseFile], channel: ReleaseChannel) -> Option<CurseFile> {
        files
            .iter()
            .filter(|file| channel.accepts(file.channel()))
            .max_by(|a, b| {
                let date = a.file_date.cmp(&b.file_date);
                if date == std::cmp::Ordering::Equal {
                    a.id.cmp(&b.id)
                } else {
                    date
                }
            })
            .cloned()
    }

    /// Télécharge un fichier avec la meilleure empreinte disponible
    /// (SHA-256, sinon SHA-1).
    pub async fn download(
        &self,
        file: &CurseFile,
        dest: &std::path::Path,
    ) -> Result<VerifiedDownload> {
        let url = file.download_url.as_deref().ok_or_else(|| {
            msg(format!(
                "CurseForge ne fournit pas d'URL de téléchargement pour {} \
                 (distribution désactivée par l'auteur)",
                file.file_name
            ))
        })?;
        let expected = file.expected_hash().ok_or_else(|| {
            msg(format!(
                "CurseForge ne fournit aucun hash pour {} : téléchargement refusé",
                file.file_name
            ))
        })?;
        let size = (file.file_length > 0).then_some(file.file_length);
        download_verified(&self.client, url, dest, &expected, size).await
    }

    async fn get_json<T: serde::de::DeserializeOwned>(
        &self,
        url: &str,
        params: &[(&str, String)],
    ) -> Result<T> {
        let mut request = self
            .client
            .get(url)
            .header("x-api-key", &self.api_key)
            .header(reqwest::header::ACCEPT, "application/json");
        if !params.is_empty() {
            request = request.query(params);
        }
        let response = request.send().await.map_err(|source| Error::Http {
            url: url.to_string(),
            source,
        })?;
        let status = response.status();
        if status == reqwest::StatusCode::FORBIDDEN || status == reqwest::StatusCode::UNAUTHORIZED {
            return Err(msg(format!(
                "CurseForge a refusé la clé API ({status}) : vérifiez curseforge_api_key"
            )));
        }
        if !status.is_success() {
            return Err(Error::HttpStatus {
                url: url.to_string(),
                status,
            });
        }
        let bytes = response.bytes().await.map_err(|source| Error::Http {
            url: url.to_string(),
            source,
        })?;
        serde_json::from_slice(&bytes).map_err(|source| {
            msg(format!(
                "réponse JSON CurseForge invalide ({url}) : {source}"
            ))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(id: u64, channel: u32, date: &str) -> CurseFile {
        CurseFile {
            id,
            mod_id: 1,
            display_name: format!("f{id}"),
            file_name: format!("f{id}.jar"),
            file_date: Some(date.into()),
            file_length: 10,
            release_type: channel,
            download_url: Some("http://localhost/f".into()),
            game_versions: vec!["1.20.1".into(), "Fabric".into()],
            dependencies: vec![],
            hashes: CurseHashes::default(),
        }
    }

    #[test]
    fn cle_absente_desactive_proprement() {
        let err = CurseForgeClient::new("   ").unwrap_err();
        assert!(err.to_string().contains("CurseForge désactivé"));
        assert!(err.to_string().contains("MCRS_CURSEFORGE_API_KEY"));
    }

    #[test]
    fn selection_fichier_et_filtre() {
        let client = CurseForgeClient::new("cle").unwrap();
        let files = vec![
            file(1, 1, "2024-01-01"),
            file(2, 2, "2024-02-01"),
            file(3, 3, "2024-03-01"),
        ];
        assert_eq!(
            client
                .latest_file(&files, ReleaseChannel::Release)
                .unwrap()
                .id,
            1
        );
        assert_eq!(
            client.latest_file(&files, ReleaseChannel::Beta).unwrap().id,
            2
        );
        assert_eq!(
            client
                .latest_file(&files, ReleaseChannel::Alpha)
                .unwrap()
                .id,
            3
        );

        let filter = CurseVersionFilter {
            game_version: Some("1.20.1".into()),
            loader: Some(Loader::Fabric),
            channel: Some(ReleaseChannel::Release),
        };
        assert!(filter.accepts(&file(1, 1, "2024-01-01")));
        assert!(!filter.accepts(&file(1, 2, "2024-01-01")));
        let mut wrong = file(1, 1, "2024-01-01");
        wrong.game_versions = vec!["1.19.2".into(), "Fabric".into()];
        assert!(!filter.accepts(&wrong));
    }
}
