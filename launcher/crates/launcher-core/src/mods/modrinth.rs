//! Client Modrinth API v2 (recherche, projet, versions, téléchargement).
//!
//! Le client est volontairement sans état : il ne connaît ni le dossier de
//! jeu ni le lockfile. [`ModsManager`](super::ModsManager) orchestre
//! l'installation et les dépendances.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

use super::errors::msg;

use super::download::{download_verified, ExpectedHash, VerifiedDownload};
use super::model::{DependencyKind, Loader, ProjectKind, ReleaseChannel};

/// URL de base publique de l'API Modrinth v2.
pub const MODRINTH_API_URL: &str = "https://api.modrinth.com/v2";

/// Résultat d'une recherche Modrinth.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModrinthSearchResults {
    /// Projets correspondants.
    #[serde(default)]
    pub hits: Vec<ModrinthSearchHit>,
    /// Décalage demandé.
    #[serde(default)]
    pub offset: u32,
    /// Taille de page effective.
    #[serde(default)]
    pub limit: u32,
    /// Nombre total de résultats.
    #[serde(default)]
    pub total_hits: u32,
}

/// Projet renvoyé par une recherche.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModrinthSearchHit {
    /// Identifiant du projet.
    pub project_id: String,
    /// Slug lisible.
    #[serde(default)]
    pub slug: String,
    /// Titre.
    #[serde(default)]
    pub title: String,
    /// Description courte.
    #[serde(default)]
    pub description: String,
    /// Type de projet (`mod`, `resourcepack`, `shader`…).
    #[serde(default)]
    pub project_type: String,
    /// Téléchargements cumulés.
    #[serde(default)]
    pub downloads: u64,
    /// URL de l'icône.
    #[serde(default)]
    pub icon_url: Option<String>,
    /// Catégories.
    #[serde(default)]
    pub categories: Vec<String>,
    /// Versions de jeu compatibles.
    #[serde(default)]
    pub versions: Vec<String>,
    /// Chargeurs compatibles.
    #[serde(default)]
    pub loaders: Vec<String>,
}

/// Projet Modrinth détaillé.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModrinthProject {
    /// Identifiant du projet.
    pub id: String,
    /// Slug lisible.
    #[serde(default)]
    pub slug: String,
    /// Titre.
    #[serde(default)]
    pub title: String,
    /// Description.
    #[serde(default)]
    pub description: String,
    /// Type de projet.
    #[serde(default)]
    pub project_type: String,
    /// URL de l'icône.
    #[serde(default)]
    pub icon_url: Option<String>,
    /// Catégories.
    #[serde(default)]
    pub categories: Vec<String>,
    /// Versions de jeu compatibles.
    #[serde(default)]
    pub game_versions: Vec<String>,
    /// Chargeurs compatibles.
    #[serde(default)]
    pub loaders: Vec<String>,
    /// Identifiants des versions publiées.
    #[serde(default)]
    pub versions: Vec<String>,
}

/// Hashes publiés pour un fichier Modrinth.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModrinthHashes {
    /// SHA-1.
    #[serde(default)]
    pub sha1: Option<String>,
    /// SHA-512.
    #[serde(default)]
    pub sha512: Option<String>,
}

/// Fichier attaché à une version Modrinth.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModrinthFile {
    /// URL de téléchargement.
    pub url: String,
    /// Nom de fichier conseillé.
    pub filename: String,
    /// Hashes.
    #[serde(default)]
    pub hashes: ModrinthHashes,
    /// Taille en octets.
    #[serde(default)]
    pub size: u64,
    /// Fichier principal de la version.
    #[serde(default)]
    pub primary: bool,
    /// Type (`required-resource-pack`, etc.).
    #[serde(default, rename = "file_type")]
    pub file_type: Option<String>,
}

/// Dépendance déclarée par une version Modrinth.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModrinthDependency {
    /// Identifiant de version précis, si fourni.
    #[serde(default)]
    pub version_id: Option<String>,
    /// Identifiant de projet.
    #[serde(default)]
    pub project_id: Option<String>,
    /// Nom de fichier, pour les dépendances non hébergées.
    #[serde(default)]
    pub file_name: Option<String>,
    /// Type de dépendance.
    #[serde(default = "default_dependency_kind", rename = "dependency_type")]
    pub dependency_type: DependencyKind,
}

fn default_dependency_kind() -> DependencyKind {
    DependencyKind::Unknown
}

/// Version publiée d'un projet Modrinth.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModrinthVersion {
    /// Identifiant de version.
    pub id: String,
    /// Projet parent.
    pub project_id: String,
    /// Nom de la version.
    #[serde(default)]
    pub name: String,
    /// Numéro de version.
    #[serde(default)]
    pub version_number: String,
    /// Canal (`release`, `beta`, `alpha`).
    #[serde(default, rename = "version_type")]
    pub version_type: String,
    /// Versions de jeu compatibles.
    #[serde(default)]
    pub game_versions: Vec<String>,
    /// Chargeurs compatibles.
    #[serde(default)]
    pub loaders: Vec<String>,
    /// Dépendances.
    #[serde(default)]
    pub dependencies: Vec<ModrinthDependency>,
    /// Fichiers.
    #[serde(default)]
    pub files: Vec<ModrinthFile>,
    /// Date de publication RFC 3339.
    #[serde(default)]
    pub date_published: Option<String>,
}

impl ModrinthVersion {
    /// Canal de publication (valeur inconnue ⇒ `Release`).
    pub fn channel(&self) -> ReleaseChannel {
        ReleaseChannel::parse(&self.version_type).unwrap_or(ReleaseChannel::Release)
    }

    /// Fichier principal, ou premier fichier disponible.
    pub fn primary_file(&self) -> Option<&ModrinthFile> {
        self.files
            .iter()
            .find(|f| f.primary)
            .or_else(|| self.files.first())
    }

    /// Vrai si la version cible cette version de jeu.
    pub fn supports_game_version(&self, game_version: &str) -> bool {
        self.game_versions.is_empty() || self.game_versions.iter().any(|v| v == game_version)
    }

    /// Vrai si la version cible ce chargeur.
    pub fn supports_loader(&self, loader: Loader) -> bool {
        self.loaders.is_empty()
            || self
                .loaders
                .iter()
                .any(|l| Loader::parse(l) == Some(loader))
    }
}

/// Critères de recherche Modrinth.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModrinthSearchQuery {
    /// Texte recherché.
    pub query: String,
    /// Version de jeu filtrée.
    pub game_version: Option<String>,
    /// Chargeur filtré.
    pub loader: Option<Loader>,
    /// Type de projet.
    pub project_kind: ProjectKind,
    /// Taille de page (1 à 100).
    pub limit: u32,
    /// Décalage.
    pub offset: u32,
}

impl Default for ModrinthSearchQuery {
    fn default() -> Self {
        Self {
            query: String::new(),
            game_version: None,
            loader: None,
            project_kind: ProjectKind::Mod,
            limit: 20,
            offset: 0,
        }
    }
}

/// Filtre appliqué à la liste des versions d'un projet.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModrinthVersionFilter {
    /// Versions de jeu acceptées (vide = toutes).
    pub game_versions: Vec<String>,
    /// Chargeurs acceptés (vide = tous).
    pub loaders: Vec<Loader>,
    /// Canal maximal accepté (`None` = tous).
    pub channel: Option<ReleaseChannel>,
}

impl ModrinthVersionFilter {
    /// Filtre pour une version de jeu et un chargeur.
    pub fn new(game_version: impl Into<String>, loader: Loader) -> Self {
        Self {
            game_versions: vec![game_version.into()],
            loaders: vec![loader],
            channel: None,
        }
    }

    /// Vrai si la version satisfait tous les critères.
    pub fn accepts(&self, version: &ModrinthVersion) -> bool {
        if !self.game_versions.is_empty()
            && !self
                .game_versions
                .iter()
                .any(|gv| version.supports_game_version(gv))
        {
            return false;
        }
        if !self.loaders.is_empty()
            && !self
                .loaders
                .iter()
                .any(|loader| version.supports_loader(*loader))
        {
            return false;
        }
        if let Some(channel) = self.channel {
            if !channel.accepts(version.channel()) {
                return false;
            }
        }
        true
    }
}

/// Client HTTP de l'API Modrinth v2.
#[derive(Debug, Clone)]
pub struct ModrinthClient {
    base_url: String,
    client: reqwest::Client,
}

impl ModrinthClient {
    /// Crée un client sur l'API publique.
    pub fn new() -> Result<Self> {
        Self::with_base_url(MODRINTH_API_URL)
    }

    /// Crée un client sur une autre URL (tests, proxy, miroir).
    pub fn with_base_url(base_url: impl Into<String>) -> Result<Self> {
        let client = reqwest::Client::builder()
            .user_agent(concat!(
                "mcrs-launcher/",
                env!("CARGO_PKG_VERSION"),
                " (+https://modrinth.com)"
            ))
            .timeout(Duration::from_secs(120))
            .connect_timeout(Duration::from_secs(30))
            .build()
            .map_err(|source| Error::Http {
                url: "client HTTP Modrinth".into(),
                source,
            })?;
        Ok(Self {
            base_url: base_url.into().trim_end_matches('/').to_string(),
            client,
        })
    }

    /// URL de base (sans slash final).
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Client HTTP sous-jacent.
    pub fn http(&self) -> &reqwest::Client {
        &self.client
    }

    /// Recherche des projets.
    pub async fn search(&self, query: &ModrinthSearchQuery) -> Result<ModrinthSearchResults> {
        let mut facets: Vec<Vec<String>> = vec![vec![format!(
            "project_type:{}",
            query.project_kind.as_str()
        )]];
        if let Some(game_version) = &query.game_version {
            facets.push(vec![format!("versions:{game_version}")]);
        }
        if let Some(loader) = query.loader {
            facets.push(vec![format!("categories:{}", loader.as_str())]);
        }
        let facets = serde_json::to_string(&facets)
            .map_err(|e| msg(format!("facets Modrinth invalides : {e}")))?;
        let params = vec![
            ("query", query.query.clone()),
            ("limit", query.limit.clamp(1, 100).to_string()),
            ("offset", query.offset.to_string()),
            ("facets", facets),
        ];
        let url = format!("{}/search", self.base_url);
        self.get_json::<ModrinthSearchResults>(&url, &params).await
    }

    /// Récupère un projet par identifiant ou slug.
    pub async fn project(&self, id_or_slug: &str) -> Result<ModrinthProject> {
        let url = format!("{}/project/{}", self.base_url, id_or_slug);
        self.get_json::<ModrinthProject>(&url, &[]).await
    }

    /// Liste les versions d'un projet, filtrées côté serveur puis côté client.
    pub async fn versions(
        &self,
        id_or_slug: &str,
        filter: &ModrinthVersionFilter,
    ) -> Result<Vec<ModrinthVersion>> {
        let mut params: Vec<(&str, String)> = Vec::new();
        if !filter.game_versions.is_empty() {
            let value = serde_json::to_string(&filter.game_versions)
                .map_err(|e| msg(format!("game_versions invalides : {e}")))?;
            params.push(("game_versions", value));
        }
        if !filter.loaders.is_empty() {
            let loaders: Vec<&str> = filter.loaders.iter().map(|l| l.as_str()).collect();
            let value = serde_json::to_string(&loaders)
                .map_err(|e| msg(format!("loaders invalides : {e}")))?;
            params.push(("loaders", value));
        }
        let url = format!("{}/project/{}/version", self.base_url, id_or_slug);
        let versions: Vec<ModrinthVersion> = self.get_json(&url, &params).await?;
        Ok(versions
            .into_iter()
            .filter(|version| filter.accepts(version))
            .collect())
    }

    /// Récupère une version par son identifiant.
    pub async fn version(&self, version_id: &str) -> Result<ModrinthVersion> {
        let url = format!("{}/version/{}", self.base_url, version_id);
        self.get_json::<ModrinthVersion>(&url, &[]).await
    }

    /// Sélectionne la version la plus récente acceptée par le canal.
    pub fn latest_version(
        &self,
        versions: &[ModrinthVersion],
        channel: ReleaseChannel,
    ) -> Option<ModrinthVersion> {
        versions
            .iter()
            .filter(|v| channel.accepts(v.channel()))
            .max_by(|a, b| {
                let date = a.date_published.cmp(&b.date_published);
                if date == std::cmp::Ordering::Equal {
                    a.version_number.cmp(&b.version_number)
                } else {
                    date
                }
            })
            .cloned()
    }

    /// Télécharge un fichier de version avec vérification SHA-512.
    pub async fn download(
        &self,
        file: &ModrinthFile,
        dest: &std::path::Path,
    ) -> Result<VerifiedDownload> {
        let sha512 = file.hashes.sha512.as_deref().ok_or_else(|| {
            msg(format!(
                "Modrinth ne fournit pas de SHA-512 pour {} : téléchargement refusé",
                file.filename
            ))
        })?;
        let expected = ExpectedHash::Sha512(sha512.to_string());
        let size = (file.size > 0).then_some(file.size);
        download_verified(&self.client, &file.url, dest, &expected, size).await
    }

    async fn get_json<T: serde::de::DeserializeOwned>(
        &self,
        url: &str,
        params: &[(&str, String)],
    ) -> Result<T> {
        let mut request = self.client.get(url);
        if !params.is_empty() {
            request = request.query(params);
        }
        let response = request.send().await.map_err(|source| Error::Http {
            url: url.to_string(),
            source,
        })?;
        let status = response.status();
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
        serde_json::from_slice(&bytes)
            .map_err(|source| msg(format!("réponse JSON Modrinth invalide ({url}) : {source}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(id: &str, channel: &str, date: &str) -> ModrinthVersion {
        ModrinthVersion {
            id: id.into(),
            project_id: "p".into(),
            name: id.into(),
            version_number: id.into(),
            version_type: channel.into(),
            game_versions: vec!["1.20.1".into()],
            loaders: vec!["fabric".into()],
            dependencies: vec![],
            files: vec![],
            date_published: Some(date.into()),
        }
    }

    #[test]
    fn selection_par_canal_et_date() {
        let client = ModrinthClient::with_base_url("http://localhost").unwrap();
        let versions = vec![
            version("stable", "release", "2024-01-01T00:00:00Z"),
            version("beta", "beta", "2024-05-01T00:00:00Z"),
            version("alpha", "alpha", "2024-09-01T00:00:00Z"),
        ];
        assert_eq!(
            client
                .latest_version(&versions, ReleaseChannel::Release)
                .unwrap()
                .id,
            "stable"
        );
        assert_eq!(
            client
                .latest_version(&versions, ReleaseChannel::Beta)
                .unwrap()
                .id,
            "beta"
        );
        assert_eq!(
            client
                .latest_version(&versions, ReleaseChannel::Alpha)
                .unwrap()
                .id,
            "alpha"
        );
    }

    #[test]
    fn filtre_version() {
        let filter = ModrinthVersionFilter {
            game_versions: vec!["1.20.1".into()],
            loaders: vec![Loader::Fabric],
            channel: Some(ReleaseChannel::Release),
        };
        assert!(filter.accepts(&version("a", "release", "2024-01-01T00:00:00Z")));
        assert!(!filter.accepts(&version("b", "beta", "2024-01-01T00:00:00Z")));

        let other_game = ModrinthVersion {
            game_versions: vec!["1.19.2".into()],
            ..version("c", "release", "2024-01-01T00:00:00Z")
        };
        assert!(!filter.accepts(&other_game));
    }

    #[test]
    fn fichier_principal() {
        let v = ModrinthVersion {
            files: vec![
                ModrinthFile {
                    url: "u1".into(),
                    filename: "a.jar".into(),
                    hashes: ModrinthHashes::default(),
                    size: 1,
                    primary: false,
                    file_type: None,
                },
                ModrinthFile {
                    url: "u2".into(),
                    filename: "b.jar".into(),
                    hashes: ModrinthHashes::default(),
                    size: 1,
                    primary: true,
                    file_type: None,
                },
            ],
            ..version("x", "release", "2024-01-01T00:00:00Z")
        };
        assert_eq!(v.primary_file().unwrap().filename, "b.jar");
    }
}
