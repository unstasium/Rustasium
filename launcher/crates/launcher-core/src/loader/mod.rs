//! Installation et composition des mod loaders (parité Prism).
//!
//! Le module est **indépendant de l'interface** : il expose une API unique,
//! [`install_loader`], qui installe un loader Fabric, Quilt, Forge ou NeoForge
//! dans une instance donnée.
//!
//! # Stratégies
//!
//! * **Fabric / Quilt** : les métadonnées officielles sont interrogées
//!   (`meta.fabricmc.net`, `meta.quiltmc.org`), puis le profil officiel du
//!   loader est récupéré et recomposé en JSON de version autonome
//!   (`id`, `inheritsFrom`, `mainClass`, `arguments`, bibliothèques Maven).
//!   Les bibliothèques sont téléchargées et vérifiées avant l'écriture du
//!   JSON dans `meta/versions/<instance>.json`.
//! * **Forge / NeoForge** : les builds officiels sont résolus depuis
//!   `promotions_slim.json` et les métadonnées Maven. L'installateur Java
//!   officiel est téléchargé puis exécuté avec `--installClient <racine>`.
//!   Le processus est tracé dans `meta/loaders/<kind>/…-install.log`, le
//!   profil généré est détecté, importé et vérifié. Si Java est absent,
//!   l'erreur est explicite et aucune installation partielle n'est validée.
//!   Le plan de processeurs (`install_profile.json`) est aussi exposé à des
//!   fins d'inspection/tests, sans être exécuté par cette implémentation.
//!
//! Les tests sont hors ligne : ils utilisent des fixtures officielles
//! (`tests/fixtures/loaders/`).

use std::collections::HashMap;
use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::str::FromStr;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

use crate::download::{DownloadTask, Downloader, Progress};
use crate::error::{Error, Result};
use crate::instance::Instance;
use crate::meta::rules::{rules_allow, Features, OsEnv};
use crate::meta::{Argument, ArgumentValue, Library, VersionJson};
use crate::paths::LauncherPaths;
use crate::settings::LauncherSettings;

/// Base de l'API meta Fabric.
pub const FABRIC_META_URL: &str = "https://meta.fabricmc.net/v2";
/// Base de l'API meta Quilt.
pub const QUILT_META_URL: &str = "https://meta.quiltmc.org/v3";
/// Dépôt Maven Fabric.
pub const FABRIC_MAVEN_URL: &str = "https://maven.fabricmc.net/";
/// Dépôt Maven Quilt.
pub const QUILT_MAVEN_URL: &str = "https://maven.quiltmc.org/repository/release/";
/// Dépôt Maven Forge.
pub const FORGE_MAVEN_URL: &str = "https://maven.minecraftforge.net";
/// Dépôt Maven NeoForge.
pub const NEOFORGE_MAVEN_URL: &str = "https://maven.neoforged.net/releases";
/// Promotions officielles Forge (`latest` / `recommended` par version de MC).
pub const FORGE_PROMOTIONS_URL: &str =
    "https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json";

/// Type de mod loader supporté.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LoaderKind {
    /// Fabric (`meta.fabricmc.net`).
    Fabric,
    /// Quilt (`meta.quiltmc.org`).
    Quilt,
    /// Forge (`maven.minecraftforge.net`).
    Forge,
    /// NeoForge (`maven.neoforged.net`).
    NeoForge,
}

impl LoaderKind {
    /// Tous les loaders supportés.
    pub const ALL: [LoaderKind; 4] = [
        LoaderKind::Fabric,
        LoaderKind::Quilt,
        LoaderKind::Forge,
        LoaderKind::NeoForge,
    ];

    /// Identifiant stable, utilisé dans les chemins et la sérialisation.
    pub fn as_str(self) -> &'static str {
        match self {
            LoaderKind::Fabric => "fabric",
            LoaderKind::Quilt => "quilt",
            LoaderKind::Forge => "forge",
            LoaderKind::NeoForge => "neoforge",
        }
    }

    /// Nom lisible pour les messages.
    pub fn display_name(self) -> &'static str {
        match self {
            LoaderKind::Fabric => "Fabric",
            LoaderKind::Quilt => "Quilt",
            LoaderKind::Forge => "Forge",
            LoaderKind::NeoForge => "NeoForge",
        }
    }

    /// `true` pour les loaders installés par composition de profil JSON.
    pub fn is_meta_profile(self) -> bool {
        matches!(self, LoaderKind::Fabric | LoaderKind::Quilt)
    }

    /// Analyse un identifiant (`fabric`, `quilt`, `forge`, `neoforge`).
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "fabric" => Some(LoaderKind::Fabric),
            "quilt" => Some(LoaderKind::Quilt),
            "forge" => Some(LoaderKind::Forge),
            "neoforge" | "neo-forge" | "neo_forge" => Some(LoaderKind::NeoForge),
            _ => None,
        }
    }
}

impl FromStr for LoaderKind {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        LoaderKind::parse(s).ok_or_else(|| {
            Error::msg(format!(
                "loader inconnu « {s} » (attendu : fabric, quilt, forge ou neoforge)"
            ))
        })
    }
}

impl fmt::Display for LoaderKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Identifiant du JSON de version produit pour un loader.
///
/// Convention partagée par l'interface, la CLI et [`install_loader`] :
/// `<minecraft>-<loader>-<version>`, par exemple
/// `1.20.1-fabric-0.16.9` ou `1.20.1-forge-47.2.0`. Les loaders Forge et
/// NeoForge ne publient pas de builds pour `1.20.1` (NeoForge) mais la
/// convention reste identique.
pub fn loader_profile_id(mc_version: &str, kind: LoaderKind, version: &str) -> String {
    format!("{}-{}-{}", mc_version.trim(), kind.as_str(), version.trim())
}

/// Analyse le champ `loader` d'une instance (`"fabric 0.16.9"`, `"forge
/// 47.2.0"`, `"vanilla"`).
///
/// Renvoie `None` pour Vanilla ou pour une valeur non reconnue.
pub fn parse_instance_loader(loader: &str) -> Option<(LoaderKind, String)> {
    let mut parts = loader.split_whitespace();
    let kind = LoaderKind::parse(parts.next()?)?;
    let version = parts.next()?.trim();
    if version.is_empty() {
        None
    } else {
        Some((kind, version.to_string()))
    }
}

/// Cible de lancement calculée à partir d'une instance.
///
/// Utilisée par le chemin de lancement partagé (CLI et futurs appelants) pour
/// éviter de diverger de l'interface : une instance Vanilla lance sa version
/// de base, une instance avec loader lance le profil
/// `<base>-<loader>-<version>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceLaunchTarget {
    /// Version Minecraft de base (`1.20.1`, `1.21.1`…).
    pub base_version: String,
    /// Identifiant du JSON de version à lancer (profil loader ou base).
    pub version_id: String,
    /// Loader détecté et version demandée (`None` pour Vanilla).
    pub loader: Option<(LoaderKind, String)>,
}

impl InstanceLaunchTarget {
    /// `true` si l'instance demande un profil loader.
    pub fn has_loader(&self) -> bool {
        self.loader.is_some()
    }
}

/// Calcule la cible de lancement d'une instance.
///
/// Vanilla ou champ `loader` non reconnu : `version_id` vaut la version de
/// base et `loader` vaut `None`. Loader reconnu : `version_id` est le profil
/// produit par [`loader_profile_id`].
pub fn instance_launch_target(instance: &Instance) -> InstanceLaunchTarget {
    let base_version = instance.effective_version();
    match parse_instance_loader(&instance.loader) {
        Some((kind, version)) => {
            let version_id = loader_profile_id(&base_version, kind, &version);
            InstanceLaunchTarget {
                base_version,
                version_id,
                loader: Some((kind, version)),
            }
        }
        None => InstanceLaunchTarget {
            base_version: base_version.clone(),
            version_id: base_version,
            loader: None,
        },
    }
}

/// Une version de loader proposée par les métadonnées officielles.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoaderVersion {
    /// Version du loader (sans préfixe de version Minecraft).
    pub version: String,
    /// Version de Minecraft associée.
    pub mc_version: String,
    /// Version marquée stable/recommandée par la source.
    pub stable: bool,
    /// Numéro de build lorsqu'il est publié (Fabric/Quilt).
    #[serde(default)]
    pub build: Option<u32>,
}

impl LoaderVersion {
    fn new(version: impl Into<String>, mc_version: &str, stable: bool) -> Self {
        Self {
            version: version.into(),
            mc_version: mc_version.to_string(),
            stable,
            build: None,
        }
    }
}

/// Options avancées d'installation.
#[derive(Debug, Clone, Default)]
pub struct LoaderInstallOptions {
    /// Exécutable Java à utiliser pour les installateurs Forge/NeoForge.
    /// `None` déclenche la détection automatique (`MCRS_JAVA`, `JAVA_HOME`,
    /// JRE locaux, puis `java` du `PATH`).
    pub java: Option<PathBuf>,
    /// Vérifie la présence de toutes les bibliothèques après installation.
    pub verify_libraries: bool,
}

/// Bilan d'une installation de loader.
#[derive(Debug, Clone)]
pub struct LoaderInstallReport {
    /// Loader installé.
    pub kind: LoaderKind,
    /// Identifiant d'instance (nom du JSON de version).
    pub instance_id: String,
    /// Version Minecraft de base.
    pub mc_version: String,
    /// Version du loader retenue.
    pub loader_version: String,
    /// JSON de version écrit dans `meta/versions/<instance_id>.json`.
    pub version_json: PathBuf,
    /// Bibliothèques téléchargées.
    pub libraries_downloaded: u64,
    /// Octets de bibliothèques téléchargés.
    pub libraries_bytes: u64,
    /// Installateur officiel utilisé (Forge/NeoForge uniquement).
    pub installer: Option<PathBuf>,
    /// Journal de l'installateur (Forge/NeoForge uniquement).
    pub installer_log: Option<PathBuf>,
    /// Java utilisé par l'installateur.
    pub java: Option<PathBuf>,
    /// Avertissements non bloquants.
    pub warnings: Vec<String>,
}

impl LoaderInstallReport {
    /// Taille téléchargée pour les bibliothèques, en mégaoctets.
    pub fn megabytes(&self) -> f64 {
        self.libraries_bytes as f64 / (1024.0 * 1024.0)
    }
}

/// Résultat de la vérification d'une installation existante.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoaderVerification {
    /// JSON de version du loader.
    pub version_json: PathBuf,
    /// Identifiant d'instance.
    pub instance_id: String,
    /// Version Minecraft héritée.
    pub inherits_from: String,
    /// `mainClass` du profil.
    pub main_class: String,
    /// Bibliothèques manquantes sur disque.
    pub missing_libraries: Vec<PathBuf>,
}

impl LoaderVerification {
    /// `true` si toutes les bibliothèques déclarées sont présentes.
    pub fn is_complete(&self) -> bool {
        self.missing_libraries.is_empty()
    }
}

// ---------------------------------------------------------------------------
// API publique
// ---------------------------------------------------------------------------

/// Installe un mod loader dans une instance.
///
/// `instance_id` est le nom du JSON de version produit (par exemple
/// `1.20.1-fabric-0.15.11`). `version` peut être une version exacte, `latest`,
/// `recommended`/`stable`, ou `None` (version stable la plus récente).
///
/// La version de base (`mc_version`) est préalablement assurée : JSON Mojang,
/// bibliothèques et `client.jar` sont téléchargés si nécessaire. Les assets
/// restent gérés par l'installation vanilla ([`crate::install::install_version`]).
pub async fn install_loader(
    paths: &LauncherPaths,
    instance_id: &str,
    mc_version: &str,
    kind: LoaderKind,
    version: Option<&str>,
    progress: Arc<dyn Progress>,
) -> Result<LoaderInstallReport> {
    install_loader_with_options(
        paths,
        instance_id,
        mc_version,
        kind,
        version,
        &LoaderInstallOptions::default(),
        progress,
    )
    .await
}

/// Variante d'[`install_loader`] avec un [`Downloader`] et des options
/// explicites (utilisée par l'orchestrateur et les tests d'intégration).
pub async fn install_loader_with_downloader(
    paths: &LauncherPaths,
    downloader: &Downloader,
    instance_id: &str,
    mc_version: &str,
    kind: LoaderKind,
    version: Option<&str>,
    options: &LoaderInstallOptions,
    progress: &dyn Progress,
) -> Result<LoaderInstallReport> {
    validate_identifier(instance_id, "identifiant d'instance")?;
    validate_identifier(mc_version, "version Minecraft")?;

    let resolved = resolve_loader_version(downloader, mc_version, kind, version).await?;
    progress.message(&format!(
        "{} {} pour Minecraft {}",
        kind.display_name(),
        resolved.version,
        mc_version
    ));

    // La version de base doit être exploitable avant toute composition.
    ensure_base_runtime(paths, downloader, mc_version, progress).await?;

    let mut report = LoaderInstallReport {
        kind,
        instance_id: instance_id.to_string(),
        mc_version: mc_version.to_string(),
        loader_version: resolved.version.clone(),
        version_json: paths.version_json(instance_id),
        libraries_downloaded: 0,
        libraries_bytes: 0,
        installer: None,
        installer_log: None,
        java: None,
        warnings: Vec::new(),
    };

    if kind.is_meta_profile() {
        install_meta_profile(
            paths,
            downloader,
            instance_id,
            mc_version,
            kind,
            &resolved.version,
            &mut report,
            progress,
        )
        .await?;
    } else {
        install_official_installer(
            paths,
            downloader,
            instance_id,
            mc_version,
            kind,
            &resolved.version,
            options,
            &mut report,
            progress,
        )
        .await?;
    }

    if options.verify_libraries {
        let verification = verify_loader(paths, instance_id)?;
        if !verification.is_complete() {
            return Err(Error::msg(format!(
                "installation incomplète de {instance_id} : {} bibliothèque(s) manquante(s), par exemple {}",
                verification.missing_libraries.len(),
                verification.missing_libraries[0].display()
            )));
        }
    }

    progress.message(&format!(
        "{} {} installé ({})",
        kind.display_name(),
        resolved.version,
        report.version_json.display()
    ));
    Ok(report)
}

/// Vérifie le loader d'une instance et l'installe s'il manque ou est
/// incomplet.
///
/// Renvoie `Ok(None)` pour une instance Vanilla ou si le JSON de version du
/// loader existe déjà et que toutes ses bibliothèques sont présentes (aucun
/// accès au réseau). Sinon, appelle [`install_loader_with_downloader`] avec la
/// version de base et la version demandée par l'instance, et renvoie le bilan
/// d'installation. C'est le cœur partagé du lancement avec loader (l'UI
/// effectue les mêmes étapes dans `launch_flow`).
pub async fn ensure_instance_loader(
    paths: &LauncherPaths,
    downloader: &Downloader,
    instance: &Instance,
    options: &LoaderInstallOptions,
    progress: &dyn Progress,
) -> Result<Option<LoaderInstallReport>> {
    let target = instance_launch_target(instance);
    let Some((kind, loader_version)) = target.loader else {
        return Ok(None);
    };
    let installed = verify_loader(paths, &target.version_id)
        .map(|verification| verification.is_complete())
        .unwrap_or(false);
    if installed {
        return Ok(None);
    }
    progress.message(&format!(
        "loader {} {} : profil manquant ou incomplet, installation…",
        kind.display_name(),
        loader_version
    ));
    let report = install_loader_with_downloader(
        paths,
        downloader,
        &target.version_id,
        &target.base_version,
        kind,
        Some(&loader_version),
        options,
        progress,
    )
    .await?;
    Ok(Some(report))
}

/// Variante complète d'[`install_loader`] avec options.
pub async fn install_loader_with_options(
    paths: &LauncherPaths,
    instance_id: &str,
    mc_version: &str,
    kind: LoaderKind,
    version: Option<&str>,
    options: &LoaderInstallOptions,
    progress: Arc<dyn Progress>,
) -> Result<LoaderInstallReport> {
    let downloader = Downloader::new(crate::download::DEFAULT_CONCURRENCY, progress.clone())?;
    install_loader_with_downloader(
        paths,
        &downloader,
        instance_id,
        mc_version,
        kind,
        version,
        options,
        progress.as_ref(),
    )
    .await
}

/// Liste les versions de loader disponibles pour une version de Minecraft.
pub async fn list_loader_versions(
    downloader: &Downloader,
    mc_version: &str,
    kind: LoaderKind,
) -> Result<Vec<LoaderVersion>> {
    validate_identifier(mc_version, "version Minecraft")?;
    match kind {
        LoaderKind::Fabric => {
            let url = format!("{FABRIC_META_URL}/versions/loader/{mc_version}");
            let text = downloader.fetch_text(&url).await?;
            parse_fabric_loader_list(&text, mc_version)
        }
        LoaderKind::Quilt => {
            let url = format!("{QUILT_META_URL}/versions/loader/{mc_version}");
            let text = downloader.fetch_text(&url).await?;
            parse_quilt_loader_list(&text, mc_version)
        }
        LoaderKind::Forge => {
            // Les promotions sont un confort (recommandé/stable) : leur
            // absence ne doit pas empêcher de lister les builds Maven.
            let promos = downloader
                .fetch_text(FORGE_PROMOTIONS_URL)
                .await
                .ok()
                .and_then(|text| parse_forge_promotions_for(&text, mc_version).ok())
                .unwrap_or_default();
            let url = format!("{FORGE_MAVEN_URL}/net/minecraftforge/forge/maven-metadata.xml");
            let xml = downloader.fetch_text(&url).await?;
            parse_forge_metadata(&xml, mc_version, &promos)
        }
        LoaderKind::NeoForge => {
            let url = format!("{NEOFORGE_MAVEN_URL}/net/neoforged/neoforge/maven-metadata.xml");
            let xml = downloader.fetch_text(&url).await?;
            parse_neoforge_metadata(&xml, mc_version)
        }
    }
}

/// Résout une version de loader à partir de `latest`, `recommended`/`stable`,
/// `None` (stable la plus récente) ou d'une version exacte.
pub async fn resolve_loader_version(
    downloader: &Downloader,
    mc_version: &str,
    kind: LoaderKind,
    requested: Option<&str>,
) -> Result<LoaderVersion> {
    let mut list = list_loader_versions(downloader, mc_version, kind).await?;
    if list.is_empty() {
        return Err(Error::msg(format!(
            "aucune version de {} n'est disponible pour Minecraft {mc_version}",
            kind.display_name()
        )));
    }
    sort_versions_desc(&mut list);
    select_loader_version(&list, kind, mc_version, requested)
}

/// Sélectionne une version dans une liste déjà triée (fonction pure).
pub fn select_loader_version(
    list: &[LoaderVersion],
    kind: LoaderKind,
    mc_version: &str,
    requested: Option<&str>,
) -> Result<LoaderVersion> {
    let Some(first) = list.first() else {
        return Err(Error::msg(format!(
            "aucune version de {} n'est disponible pour Minecraft {mc_version}",
            kind.display_name()
        )));
    };
    let requested = requested.map(str::trim).filter(|s| !s.is_empty());
    let Some(requested) = requested else {
        return Ok(first.clone());
    };
    match requested.to_ascii_lowercase().as_str() {
        "latest" => Ok(first.clone()),
        "recommended" | "stable" => Ok(list
            .iter()
            .find(|v| v.stable)
            .cloned()
            .unwrap_or_else(|| first.clone())),
        _ => {
            let normalized = normalize_loader_version(kind, mc_version, requested);
            list.iter()
                .find(|v| v.version.eq_ignore_ascii_case(&normalized))
                .cloned()
                .ok_or_else(|| {
                    Error::msg(format!(
                        "{} {} n'existe pas pour Minecraft {mc_version}",
                        kind.display_name(),
                        requested
                    ))
                })
        }
    }
}

/// Normalise une version saisie par l'utilisateur.
///
/// Forge accepte `1.20.1-47.2.0` et `47.2.0` ; NeoForge accepte un éventuel
/// préfixe `neoforge-`.
pub fn normalize_loader_version(kind: LoaderKind, mc_version: &str, version: &str) -> String {
    let version = version.trim();
    match kind {
        LoaderKind::Forge => version
            .strip_prefix(&format!("{mc_version}-"))
            .unwrap_or(version)
            .to_string(),
        LoaderKind::NeoForge => version
            .strip_prefix("neoforge-")
            .unwrap_or(version)
            .to_string(),
        _ => version.to_string(),
    }
}

/// Vérifie une installation de loader existante.
pub fn verify_loader(paths: &LauncherPaths, instance_id: &str) -> Result<LoaderVerification> {
    let path = paths.version_json(instance_id);
    let text = std::fs::read_to_string(&path).map_err(|e| Error::io(&path, e))?;
    let version = VersionJson::from_json_str(&text, &path)?;
    let inherits_from = version.inherits_from.clone().ok_or_else(|| {
        Error::msg(format!(
            "le JSON de version {} ne déclare pas `inheritsFrom`",
            path.display()
        ))
    })?;
    let main_class = version.main_class.clone().ok_or_else(|| {
        Error::msg(format!(
            "le JSON de version {} ne déclare pas `mainClass`",
            path.display()
        ))
    })?;
    let env = OsEnv::current();
    let features = Features::default().to_map();
    let mut missing_libraries = Vec::new();
    for lib in &version.libraries {
        if !rules_allow(lib.rules.as_deref(), &env, &features) {
            continue;
        }
        if let Some(entry) = library_classpath_entry(paths, lib) {
            if !entry.is_file() {
                missing_libraries.push(entry);
            }
        }
    }
    Ok(LoaderVerification {
        version_json: path,
        instance_id: instance_id.to_string(),
        inherits_from,
        main_class,
        missing_libraries,
    })
}

// ---------------------------------------------------------------------------
// Métadonnées et composition Fabric / Quilt
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct FabricEntry {
    loader: FabricLoaderInfo,
}

#[derive(Debug, Deserialize)]
struct FabricLoaderInfo {
    version: String,
    #[serde(default)]
    stable: bool,
    #[serde(default)]
    build: Option<u32>,
}

/// Parse la liste officielle Fabric (`/v2/versions/loader/<mc>`).
pub fn parse_fabric_loader_list(text: &str, mc_version: &str) -> Result<Vec<LoaderVersion>> {
    let entries: Vec<FabricEntry> = serde_json::from_str(text)
        .map_err(|e| Error::msg(format!("liste des loaders Fabric illisible : {e}")))?;
    let mut out = Vec::with_capacity(entries.len());
    for entry in entries {
        let mut version = LoaderVersion::new(entry.loader.version, mc_version, entry.loader.stable);
        version.build = entry.loader.build;
        out.push(version);
    }
    Ok(out)
}

#[derive(Debug, Deserialize)]
struct QuiltEntry {
    loader: QuiltLoaderInfo,
}

#[derive(Debug, Deserialize)]
struct QuiltLoaderInfo {
    version: String,
    #[serde(default)]
    build: Option<u32>,
}

/// Parse la liste officielle Quilt (`/v3/versions/loader/<mc>`).
pub fn parse_quilt_loader_list(text: &str, mc_version: &str) -> Result<Vec<LoaderVersion>> {
    let entries: Vec<QuiltEntry> = serde_json::from_str(text)
        .map_err(|e| Error::msg(format!("liste des loaders Quilt illisible : {e}")))?;
    let mut out = Vec::with_capacity(entries.len());
    for entry in entries {
        let stable = is_stable_loader_version(&entry.loader.version);
        let mut version = LoaderVersion::new(entry.loader.version, mc_version, stable);
        version.build = entry.loader.build;
        out.push(version);
    }
    Ok(out)
}

/// `true` si la version ne contient pas de suffixe pré-release usuel.
pub fn is_stable_loader_version(version: &str) -> bool {
    let lower = version.to_ascii_lowercase();
    !["alpha", "beta", "pre", "rc", "snapshot"]
        .iter()
        .any(|tag| lower.split(['-', '+', '.']).any(|part| part == *tag))
        && !lower.contains("-pre")
}

/// Recompose un profil Fabric officiel en JSON de version autonome.
pub fn compose_fabric_profile(
    raw: &str,
    instance_id: &str,
    mc_version: &str,
    loader_version: &str,
) -> Result<VersionJson> {
    compose_meta_profile(
        raw,
        LoaderKind::Fabric,
        instance_id,
        mc_version,
        loader_version,
    )
}

/// Recompose un profil Quilt officiel en JSON de version autonome.
pub fn compose_quilt_profile(
    raw: &str,
    instance_id: &str,
    mc_version: &str,
    loader_version: &str,
) -> Result<VersionJson> {
    compose_meta_profile(
        raw,
        LoaderKind::Quilt,
        instance_id,
        mc_version,
        loader_version,
    )
}

fn compose_meta_profile(
    raw: &str,
    kind: LoaderKind,
    instance_id: &str,
    mc_version: &str,
    loader_version: &str,
) -> Result<VersionJson> {
    let mut profile = VersionJson::from_json_str(raw, Path::new("profil-loader.json"))?;
    profile.id = Some(instance_id.to_string());
    profile.inherits_from = Some(mc_version.to_string());
    if profile.version_type.is_none() {
        profile.version_type = Some("release".into());
    }
    if profile.main_class.is_none() {
        profile.main_class = Some(default_main_class(kind).to_string());
    }
    ensure_loader_libraries(&mut profile, kind, mc_version, loader_version);
    if kind == LoaderKind::Fabric {
        ensure_fabric_jvm_argument(&mut profile);
    }
    Ok(profile)
}

fn default_main_class(kind: LoaderKind) -> &'static str {
    match kind {
        LoaderKind::Fabric => "net.fabricmc.loader.impl.launch.knot.KnotClient",
        LoaderKind::Quilt => "org.quiltmc.loader.impl.launch.knot.KnotClient",
        LoaderKind::Forge => "cpw.mods.bootstraplauncher.BootstrapLauncher",
        LoaderKind::NeoForge => "cpw.mods.bootstraplauncher.BootstrapLauncher",
    }
}

fn ensure_fabric_jvm_argument(profile: &mut VersionJson) {
    let args = profile.arguments.get_or_insert_with(Default::default);
    let already = args
        .jvm
        .iter()
        .any(|a| format!("{a:?}").contains("FabricMcEmu"));
    if !already {
        args.jvm.push(crate::meta::Argument::Plain(
            "-DFabricMcEmu= net.minecraft.client.main.Main ".into(),
        ));
    }
}

fn ensure_loader_libraries(
    profile: &mut VersionJson,
    kind: LoaderKind,
    mc_version: &str,
    loader_version: &str,
) {
    let mut required: Vec<(&str, &str)> = Vec::new();
    match kind {
        LoaderKind::Fabric => {
            required.push(("net.fabricmc:fabric-loader", "net.fabricmc:fabric-loader"));
            required.push(("net.fabricmc:intermediary", "net.fabricmc:intermediary"));
        }
        LoaderKind::Quilt => {
            required.push(("org.quiltmc:quilt-loader", "org.quiltmc:quilt-loader"));
            required.push(("org.quiltmc:hashed", "org.quiltmc:hashed"));
            required.push(("net.fabricmc:intermediary", "net.fabricmc:intermediary"));
        }
        LoaderKind::Forge | LoaderKind::NeoForge => return,
    }

    for (prefix, _) in required {
        let (version, url) = match prefix {
            "net.fabricmc:intermediary" => (mc_version, FABRIC_MAVEN_URL),
            "org.quiltmc:hashed" => (mc_version, QUILT_MAVEN_URL),
            _ => (loader_version, loader_maven_url(kind)),
        };
        let dedup_key = crate::meta::resolve::library_dedup_key(prefix);
        let exists = profile
            .libraries
            .iter()
            .any(|lib| crate::meta::resolve::library_dedup_key(&lib.name) == dedup_key);
        if !exists {
            profile.libraries.push(Library {
                name: format!("{prefix}:{version}"),
                url: Some(url.to_string()),
                downloads: None,
                natives: None,
                rules: None,
                extract: None,
                sha1: None,
                size: None,
            });
        }
    }
}

fn loader_maven_url(kind: LoaderKind) -> &'static str {
    match kind {
        LoaderKind::Fabric => FABRIC_MAVEN_URL,
        LoaderKind::Quilt => QUILT_MAVEN_URL,
        LoaderKind::Forge => FORGE_MAVEN_URL,
        LoaderKind::NeoForge => NEOFORGE_MAVEN_URL,
    }
}

async fn install_meta_profile(
    paths: &LauncherPaths,
    downloader: &Downloader,
    instance_id: &str,
    mc_version: &str,
    kind: LoaderKind,
    loader_version: &str,
    report: &mut LoaderInstallReport,
    progress: &dyn Progress,
) -> Result<()> {
    let url = match kind {
        LoaderKind::Fabric => {
            format!("{FABRIC_META_URL}/versions/loader/{mc_version}/{loader_version}/profile/json")
        }
        LoaderKind::Quilt => {
            format!("{QUILT_META_URL}/versions/loader/{mc_version}/{loader_version}/profile/json")
        }
        _ => unreachable!("profil meta réservé à Fabric/Quilt"),
    };
    progress.message(&format!("profil {} : {url}", kind.display_name()));
    let raw = downloader.fetch_text(&url).await?;
    let profile = compose_meta_profile(&raw, kind, instance_id, mc_version, loader_version)?;
    download_profile_libraries(paths, downloader, &profile, report, progress).await?;
    write_version_json(paths, instance_id, &profile)?;
    Ok(())
}

async fn download_profile_libraries(
    paths: &LauncherPaths,
    downloader: &Downloader,
    profile: &VersionJson,
    report: &mut LoaderInstallReport,
    progress: &dyn Progress,
) -> Result<()> {
    let env = OsEnv::current();
    let tasks = crate::install::library_tasks(paths, profile, &env);
    progress.message(&format!(
        "{} bibliothèques {} à vérifier…",
        tasks.len(),
        report.kind.display_name()
    ));
    let result = downloader.download_batch(tasks, false).await?;
    report.libraries_downloaded += result.files_downloaded;
    report.libraries_bytes += result.bytes_downloaded;
    Ok(())
}

/// Remplace les variables de chemin propres aux loaders Forge/NeoForge
/// (`${library_directory}`, `${classpath_separator}`) par leurs valeurs
/// concrètes.
///
/// Le constructeur de commande existant ne connaît que les variables Mojang ;
/// matérialiser ces deux variables dans le JSON importé rend le profil
/// directement lançable sans modifier `launch.rs`. `${version_name}` reste
/// dynamique et est fourni par le lanceur.
pub fn materialize_launch_paths(version: &mut VersionJson, paths: &LauncherPaths) {
    let library_directory = paths.libraries_dir().to_string_lossy().to_string();
    let separator = if cfg!(windows) { ";" } else { ":" };
    let replace = |value: &str| -> String {
        value
            .replace("${library_directory}", &library_directory)
            .replace("${classpath_separator}", separator)
    };
    if let Some(arguments) = &mut version.arguments {
        for arg in arguments.jvm.iter_mut().chain(arguments.game.iter_mut()) {
            match arg {
                Argument::Plain(value) => *value = replace(value),
                Argument::Conditional { value, .. } => match value {
                    ArgumentValue::Single(item) => *item = replace(item),
                    ArgumentValue::Multiple(items) => {
                        for item in items {
                            *item = replace(item);
                        }
                    }
                },
            }
        }
    }
    if let Some(legacy) = &version.minecraft_arguments {
        version.minecraft_arguments = Some(replace(legacy));
    }
}

fn write_version_json(
    paths: &LauncherPaths,
    instance_id: &str,
    version: &VersionJson,
) -> Result<PathBuf> {
    let path = paths.version_json(instance_id);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| Error::io(parent, e))?;
    }
    let json = serde_json::to_string_pretty(version)
        .map_err(|e| Error::msg(format!("sérialisation du profil loader impossible : {e}")))?;
    let tmp = crate::download::tmp_path(&path);
    std::fs::write(&tmp, json).map_err(|e| Error::io(&tmp, e))?;
    std::fs::rename(&tmp, &path).map_err(|e| Error::io(&path, e))?;
    Ok(path)
}

// ---------------------------------------------------------------------------
// Résolution Forge / NeoForge
// ---------------------------------------------------------------------------

/// Promotions Forge pour une version de Minecraft.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ForgePromotions {
    /// Build `latest` (peut être une pré-release).
    pub latest: Option<String>,
    /// Build `recommended` (stable).
    pub recommended: Option<String>,
}

/// Parse `promotions_slim.json` et extrait les promotions d'une version.
pub fn parse_forge_promotions_for(text: &str, mc_version: &str) -> Result<ForgePromotions> {
    let value: serde_json::Value = serde_json::from_str(text)
        .map_err(|e| Error::msg(format!("promotions Forge illisibles : {e}")))?;
    let promos = value
        .get("promos")
        .and_then(|v| v.as_object())
        .ok_or_else(|| Error::msg("promotions Forge : champ `promos` absent"))?;
    let get = |suffix: &str| {
        promos
            .get(&format!("{mc_version}-{suffix}"))
            .and_then(|v| v.as_str())
            .map(str::to_string)
    };
    let promotions = ForgePromotions {
        latest: get("latest"),
        recommended: get("recommended"),
    };
    if promotions.latest.is_none() && promotions.recommended.is_none() {
        return Err(Error::msg(format!(
            "aucune promotion Forge pour Minecraft {mc_version}"
        )));
    }
    Ok(promotions)
}

/// Parse l'intégralité de `promotions_slim.json` en gardant la structure
/// sérialisable (utilisé par les tests et l'outillage).
pub fn parse_forge_promotions(text: &str) -> Result<serde_json::Value> {
    serde_json::from_str(text).map_err(|e| Error::msg(format!("promotions Forge illisibles : {e}")))
}

/// Extrait les versions d'un `maven-metadata.xml` sans dépendance XML.
pub fn parse_maven_metadata_versions(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("<version>") {
        let after = &rest[start + "<version>".len()..];
        let Some(end) = after.find("</version>") else {
            break;
        };
        let value = after[..end].trim();
        if !value.is_empty() {
            out.push(value.to_string());
        }
        rest = &after[end + "</version>".len()..];
    }
    out
}

/// Parse les métadonnées Maven Forge pour une version de Minecraft.
///
/// Les versions Maven sont de la forme `<mc>-<forge>` ; le résultat expose le
/// numéro Forge seul, trié du plus récent au plus ancien.
pub fn parse_forge_metadata(
    xml: &str,
    mc_version: &str,
    promotions: &ForgePromotions,
) -> Result<Vec<LoaderVersion>> {
    let all = parse_maven_metadata_versions(xml);
    if all.is_empty() {
        return Err(Error::msg("métadonnées Maven Forge illisibles"));
    }
    let prefix = format!("{mc_version}-");
    let mut versions: Vec<String> = all
        .into_iter()
        .filter_map(|v| v.strip_prefix(&prefix).map(str::to_string))
        .collect();
    versions.sort();
    versions.dedup();
    if versions.is_empty() {
        return Err(Error::msg(format!(
            "aucun build Forge dans les métadonnées pour Minecraft {mc_version}"
        )));
    }
    let recommended = promotions.recommended.as_deref();
    let latest = promotions.latest.as_deref();
    let mut out: Vec<LoaderVersion> = versions
        .into_iter()
        .map(|version| {
            let stable = recommended == Some(version.as_str())
                || (recommended.is_none() && latest == Some(version.as_str()));
            LoaderVersion::new(version, mc_version, stable)
        })
        .collect();
    sort_versions_desc(&mut out);
    Ok(out)
}

/// Préfixe de version NeoForge correspondant à une version Minecraft.
///
/// `1.20.2` → `20.2`, `1.21` → `21.0`. Renvoie `None` pour les versions
/// antérieures au fork (NeoForge commence à 1.20.2).
pub fn neoforge_prefix(mc_version: &str) -> Option<String> {
    let parts: Vec<&str> = mc_version.trim().split('.').collect();
    if parts.len() < 2 || parts[0] != "1" {
        return None;
    }
    let minor: u32 = parts[1].parse().ok()?;
    let patch: u32 = parts.get(2).and_then(|p| p.parse().ok()).unwrap_or(0);
    Some(format!("{minor}.{patch}"))
}

/// Parse les métadonnées Maven NeoForge pour une version de Minecraft.
pub fn parse_neoforge_metadata(xml: &str, mc_version: &str) -> Result<Vec<LoaderVersion>> {
    let prefix = neoforge_prefix(mc_version).ok_or_else(|| {
        Error::msg(format!(
            "NeoForge n'existe pas pour Minecraft {mc_version} (support à partir de 1.20.2)"
        ))
    })?;
    let all = parse_maven_metadata_versions(xml);
    if all.is_empty() {
        return Err(Error::msg("métadonnées Maven NeoForge illisibles"));
    }
    let prefix = format!("{prefix}.");
    let mut versions: Vec<String> = all.into_iter().filter(|v| v.starts_with(&prefix)).collect();
    versions.sort();
    versions.dedup();
    if versions.is_empty() {
        return Err(Error::msg(format!(
            "aucun build NeoForge dans les métadonnées pour Minecraft {mc_version}"
        )));
    }
    let mut out: Vec<LoaderVersion> = versions
        .into_iter()
        .map(|version| {
            let stable = is_stable_loader_version(&version);
            LoaderVersion::new(version, mc_version, stable)
        })
        .collect();
    sort_versions_desc(&mut out);
    Ok(out)
}

/// URL et nom de fichier de l'installateur officiel Forge/NeoForge.
pub fn installer_url(
    kind: LoaderKind,
    mc_version: &str,
    loader_version: &str,
) -> Result<(String, String)> {
    let loader_version = normalize_loader_version(kind, mc_version, loader_version);
    match kind {
        LoaderKind::Forge => {
            let id = format!("{mc_version}-{loader_version}");
            let file = format!("forge-{id}-installer.jar");
            Ok((
                format!("{FORGE_MAVEN_URL}/net/minecraftforge/forge/{id}/{file}"),
                file,
            ))
        }
        LoaderKind::NeoForge => {
            let file = format!("neoforge-{loader_version}-installer.jar");
            Ok((
                format!("{NEOFORGE_MAVEN_URL}/net/neoforged/neoforge/{loader_version}/{file}"),
                file,
            ))
        }
        _ => Err(Error::msg(format!(
            "{} ne dispose pas d'installateur Java",
            kind.display_name()
        ))),
    }
}

async fn install_official_installer(
    paths: &LauncherPaths,
    downloader: &Downloader,
    instance_id: &str,
    mc_version: &str,
    kind: LoaderKind,
    loader_version: &str,
    options: &LoaderInstallOptions,
    report: &mut LoaderInstallReport,
    progress: &dyn Progress,
) -> Result<()> {
    let (url, file_name) = installer_url(kind, mc_version, loader_version)?;
    let dir = paths.meta_dir().join("loaders").join(kind.as_str());
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| Error::io(&dir, e))?;
    let installer = dir.join(&file_name);
    progress.message(&format!(
        "installateur {} : téléchargement de {file_name}…",
        kind.display_name()
    ));
    let task = DownloadTask::new(url, installer.clone())
        .with_label(format!("installateur {}", kind.display_name()));
    downloader.download_one(&task, false).await?;

    let profile = read_installer_profile(&installer)?;
    if !profile.minecraft.is_empty() && profile.minecraft != mc_version {
        return Err(Error::msg(format!(
            "l'installateur {} cible Minecraft {} et non {mc_version}",
            kind.display_name(),
            profile.minecraft
        )));
    }

    let java = options
        .java
        .clone()
        .or_else(|| detect_java(paths))
        .ok_or_else(|| {
            Error::msg(format!(
                "Java est introuvable : l'installateur {} nécessite Java 17+. \
                 Installez un JRE, définissez JAVA_HOME/MCRS_JAVA ou renseignez le \
                 chemin Java des réglages.",
                kind.display_name()
            ))
        })?;
    report.java = Some(java.clone());

    let log_path = dir.join(format!("{instance_id}-install.log"));
    // L'installateur Forge/NeoForge refuse de démarrer sans profil de launcher.
    ensure_launcher_profiles(paths.root())?;
    progress.message(&format!(
        "exécution de l'installateur {} (Java : {})…",
        kind.display_name(),
        java.display()
    ));
    run_installer(&java, &installer, paths.root(), &log_path, progress).await?;

    let generated = find_generated_profile(paths.root(), mc_version, kind, &profile.version)?;
    let mut version = read_version_json(&generated)?;
    if version.main_class.is_none() {
        return Err(Error::msg(format!(
            "profil généré invalide ({}) : `mainClass` absent",
            generated.display()
        )));
    }
    // Le JSON importé porte l'identifiant demandé par l'appelant.
    version.id = Some(instance_id.to_string());
    if version.inherits_from.is_none() {
        version.inherits_from = Some(mc_version.to_string());
    }
    materialize_launch_paths(&mut version, paths);
    let missing = missing_libraries(paths, &version);
    if !missing.is_empty() {
        return Err(Error::msg(format!(
            "installation {} incomplète : {} bibliothèque(s) manquante(s), par exemple {}",
            kind.display_name(),
            missing.len(),
            missing[0].display()
        )));
    }
    write_version_json(paths, instance_id, &version)?;

    report.installer = Some(installer);
    report.installer_log = Some(log_path);
    report.libraries_downloaded = version
        .libraries
        .iter()
        .filter(|lib| library_classpath_entry(paths, lib).is_some_and(|p| p.is_file()))
        .count() as u64;
    Ok(())
}

/// Détecte le Java de l'installateur Forge/NeoForge avec les réglages.
///
/// `detect_java` charge les réglages (sans échouer s'ils sont illisibles) et
/// délègue ici ; les signatures publiques existantes (`install_loader`,
/// `install_loader_with_options`) restent inchangées pour l'UI.
fn detect_java(paths: &LauncherPaths) -> Option<PathBuf> {
    let settings = LauncherSettings::load().ok();
    detect_installer_java(paths, settings.as_ref())
}

/// Détecte l'exécutable Java à utiliser pour les installateurs officiels
/// Forge/NeoForge.
///
/// Priorité :
/// 1. `MCRS_JAVA` (fichier explicite) ;
/// 2. `settings.java_path` s'il pointe un binaire exécutable ou un dossier de
///    JRE contenant `bin/java` (`java.exe` sous Windows) — c'est le même
///    chemin que le lancement du jeu, sans téléchargement ;
/// 3. `JAVA_HOME` ;
/// 4. JRE locaux sous `<données>/java/` (majeur 17 privilégié) ;
/// 5. `java` du `PATH`.
///
/// Un `settings.java_path` invalide est ignoré silencieusement (repli sur les
/// candidats suivants). `settings = None` désactive l'étape 2 (utile hors
/// ligne/tests).
pub fn detect_installer_java(
    paths: &LauncherPaths,
    settings: Option<&LauncherSettings>,
) -> Option<PathBuf> {
    if let Ok(value) = std::env::var("MCRS_JAVA") {
        let path = PathBuf::from(value);
        if path.is_file() {
            return Some(path);
        }
    }
    if let Some(settings) = settings {
        if let Some(path) = settings.java_path.as_deref() {
            if let Some(java) = crate::prism_java::DetectedJava::resolve_from_path(
                path,
                crate::prism_java::PrismJavaSource::ConfigJavaPath,
            ) {
                return Some(java.path);
            }
        }
    }
    if let Ok(home) = std::env::var("JAVA_HOME") {
        if !home.trim().is_empty() {
            let candidate = crate::jre::jre_binary(Path::new(&home));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    if let Some(candidate) = crate::jre::scan_local_jres(&paths.java_dir(), 17, &|p| {
        crate::jre::java_major_version(p)
    }) {
        return Some(candidate);
    }
    if std::process::Command::new("java")
        .arg("-version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
    {
        return Some(PathBuf::from("java"));
    }
    None
}

/// Crée un `launcher_profiles.json` minimal si la racine n'en contient pas.
///
/// Les installateurs officiels Forge/NeoForge exigent ce fichier (sinon :
/// « There is no minecraft launcher profile »). Un fichier existant n'est
/// jamais modifié.
pub fn ensure_launcher_profiles(root: &Path) -> Result<PathBuf> {
    let path = root.join("launcher_profiles.json");
    if path.exists() {
        return Ok(path);
    }
    std::fs::create_dir_all(root).map_err(|e| Error::io(root, e))?;
    let tmp = crate::download::tmp_path(&path);
    std::fs::write(&tmp, b"{\"profiles\":{},\"settings\":{},\"version\":3}\n")
        .map_err(|e| Error::io(&tmp, e))?;
    std::fs::rename(&tmp, &path).map_err(|e| Error::io(&path, e))?;
    Ok(path)
}

async fn run_installer(
    java: &Path,
    installer: &Path,
    root: &Path,
    log_path: &Path,
    progress: &dyn Progress,
) -> Result<()> {
    if let Some(parent) = log_path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| Error::io(parent, e))?;
    }
    let mut log = tokio::fs::File::create(log_path)
        .await
        .map_err(|e| Error::io(log_path, e))?;
    let header = format!(
        "=== installateur {} — {} --installClient {} ===\n",
        installer.display(),
        java.display(),
        root.display()
    );
    log.write_all(header.as_bytes())
        .await
        .map_err(|e| Error::io(log_path, e))?;

    let mut child = tokio::process::Command::new(java)
        .arg("-jar")
        .arg(installer)
        .arg("--installClient")
        .arg(root)
        .current_dir(installer.parent().unwrap_or(root))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|source| Error::JavaSpawn {
            java: java.to_path_buf(),
            source,
        })?;

    let (tx, mut rx) = mpsc::channel::<String>(512);
    let mut readers = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        readers.push(tokio::spawn(pump_lines(stdout, tx.clone())));
    }
    if let Some(stderr) = child.stderr.take() {
        readers.push(tokio::spawn(pump_lines(stderr, tx.clone())));
    }
    drop(tx);

    let drain = async {
        while let Some(line) = rx.recv().await {
            progress.message(&format!("[installateur] {line}"));
            let _ = log.write_all(line.as_bytes()).await;
            let _ = log.write_all(b"\n").await;
        }
    };
    let wait = async { child.wait().await };
    let (status, ()) = tokio::join!(wait, drain);
    for reader in readers {
        let _ = reader.await;
    }
    let _ = log.flush().await;

    let status = status.map_err(|e| {
        Error::msg(format!(
            "attente de l'installateur {} échouée : {e}",
            installer.display()
        ))
    })?;
    if !status.success() {
        return Err(Error::msg(format!(
            "l'installateur {} a échoué (code {:?}) ; journal : {}",
            installer.display(),
            status.code(),
            log_path.display()
        )));
    }
    Ok(())
}

async fn pump_lines<R>(stream: R, tx: mpsc::Sender<String>)
where
    R: tokio::io::AsyncRead + Unpin,
{
    let mut lines = BufReader::new(stream).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        if tx.send(line).await.is_err() {
            break;
        }
    }
}

fn read_version_json(path: &Path) -> Result<VersionJson> {
    let text = std::fs::read_to_string(path).map_err(|e| Error::io(path, e))?;
    VersionJson::from_json_str(&text, path)
}

/// Cherche le profil de version généré par un installateur.
///
/// Le chemin attendu (`versions/<profile_id>/<profile_id>.json`) est testé en
/// premier ; sinon les JSON voisins sont inspectés et filtrés sur
/// `inheritsFrom == mc_version` et sur le nom du loader.
pub fn find_generated_profile(
    root: &Path,
    mc_version: &str,
    kind: LoaderKind,
    expected_id: &str,
) -> Result<PathBuf> {
    let expected = root
        .join("versions")
        .join(expected_id)
        .join(format!("{expected_id}.json"));
    if expected.is_file() {
        return Ok(expected);
    }
    let versions_dir = root.join("versions");
    let entries = std::fs::read_dir(&versions_dir).map_err(|e| Error::io(&versions_dir, e))?;
    let mut candidates = Vec::new();
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let Some(name) = dir.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let json = dir.join(format!("{name}.json"));
        if !json.is_file() {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&json) else {
            continue;
        };
        let Ok(version) = VersionJson::from_json_str(&text, &json) else {
            continue;
        };
        if version.inherits_from.as_deref() != Some(mc_version) {
            continue;
        }
        let marker = format!("{}-{}", mc_version, kind.as_str());
        let id = version.id.as_deref().unwrap_or("");
        let matches_kind = match kind {
            // « neoforge » contient « forge » : il faut discriminer.
            LoaderKind::Forge => {
                (name.contains("forge") && !name.contains("neoforge"))
                    || (id.contains("forge") && !id.contains("neoforge"))
            }
            LoaderKind::NeoForge => name.contains("neoforge") || id.contains("neoforge"),
            _ => name.contains(kind.as_str()) || id.contains(kind.as_str()),
        } || name.contains(&marker);
        if matches_kind {
            candidates.push(json);
        }
    }
    candidates.sort();
    candidates.pop().ok_or_else(|| {
        Error::msg(format!(
            "l'installateur {} n'a produit aucun profil dans {}",
            kind.display_name(),
            versions_dir.display()
        ))
    })
}

// ---------------------------------------------------------------------------
// Installateur : lecture de profil et plan de processeurs (inspection)
// ---------------------------------------------------------------------------

/// Valeur d'une entrée `data` de `install_profile.json`.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(untagged)]
pub enum ProfileDataValue {
    /// Valeur par côté (`client` / `server`).
    Sides {
        /// Valeur côté client.
        #[serde(default)]
        client: Option<String>,
        /// Valeur côté serveur.
        #[serde(default)]
        server: Option<String>,
    },
    /// Valeur unique.
    Literal(String),
}

/// Processeur déclaré par un installateur Forge/NeoForge.
#[derive(Debug, Clone, Deserialize)]
pub struct InstallerProcessor {
    /// Côtés concernés (`client`, `server`). Vide = les deux.
    #[serde(default)]
    pub sides: Vec<String>,
    /// Coordonnées Maven du jar à exécuter.
    pub jar: String,
    /// Classpath Maven additionnel.
    #[serde(default)]
    pub classpath: Vec<String>,
    /// Arguments avec placeholders `{...}`.
    #[serde(default)]
    pub args: Vec<String>,
    /// Sorties attendues (placeholder → hash).
    #[serde(default)]
    pub outputs: HashMap<String, String>,
}

/// Contenu utile de `install_profile.json` d'un installateur officiel.
#[derive(Debug, Clone, Deserialize)]
pub struct InstallerProfile {
    /// Version de spécification.
    #[serde(default)]
    pub spec: Option<u32>,
    /// Nom du profil (`forge`, `neoforge`).
    pub profile: String,
    /// Identifiant de la version générée.
    pub version: String,
    /// Version Minecraft cible.
    pub minecraft: String,
    /// Chemin du JSON de version dans l'archive.
    #[serde(default)]
    pub path: Option<String>,
    /// Données résolues par placeholders.
    #[serde(default)]
    pub data: HashMap<String, ProfileDataValue>,
    /// Processeurs d'installation.
    #[serde(default)]
    pub processors: Vec<InstallerProcessor>,
    /// Bibliothèques de l'installateur.
    #[serde(default)]
    pub libraries: Vec<Library>,
    /// Chemin interne du JSON de version (ex. `/version.json`).
    #[serde(default)]
    pub json: Option<String>,
}

/// Une étape de processeur résolue, prête à être exécutée ou inspectée.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessorStep {
    /// Jar principal (chemin absolu).
    pub jar: String,
    /// Classpath (chemins absolus).
    pub classpath: Vec<String>,
    /// Arguments substitués.
    pub args: Vec<String>,
    /// Sorties `(chemin, hash attendu)`.
    pub outputs: Vec<(String, String)>,
}

/// Parse un `install_profile.json`.
pub fn parse_install_profile(text: &str) -> Result<InstallerProfile> {
    serde_json::from_str(text)
        .map_err(|e| Error::msg(format!("install_profile.json illisible : {e}")))
}

/// Lit et parse l'`install_profile.json` embarqué dans un installateur.
pub fn read_installer_profile(installer: &Path) -> Result<InstallerProfile> {
    let file = std::fs::File::open(installer).map_err(|e| Error::io(installer, e))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|source| Error::Zip {
        path: installer.to_path_buf(),
        source,
    })?;
    let mut entry = archive
        .by_name("install_profile.json")
        .map_err(|source| Error::Zip {
            path: installer.to_path_buf(),
            source,
        })?;
    let mut text = String::new();
    entry
        .read_to_string(&mut text)
        .map_err(|e| Error::io(installer, e))?;
    parse_install_profile(&text)
}

/// Construit le plan des processeurs côté `side` (`client` ou `server`).
///
/// Cette fonction pure ne télécharge rien et n'exécute rien : elle résout les
/// placeholders à partir de `data`, des coordonnées Maven et de la racine.
/// L'installation réelle utilise l'installateur officiel ; ce plan sert à
/// l'inspection, aux diagnostics et à une future implémentation native.
pub fn processor_plan(
    profile: &InstallerProfile,
    side: &str,
    paths: &LauncherPaths,
    minecraft_jar: &Path,
    installer: &Path,
) -> Result<Vec<ProcessorStep>> {
    let side = side.trim().to_ascii_lowercase();
    if side != "client" && side != "server" {
        return Err(Error::msg(format!(
            "côté de processeur invalide « {side} » (client ou server attendu)"
        )));
    }

    let mut variables: HashMap<String, String> = HashMap::new();
    variables.insert("SIDE".into(), side.clone());
    variables.insert(
        "MINECRAFT_JAR".into(),
        minecraft_jar.to_string_lossy().into(),
    );
    variables.insert("MINECRAFT_VERSION".into(), profile.minecraft.clone());
    variables.insert("ROOT".into(), paths.root().to_string_lossy().into());
    variables.insert("INSTALLER".into(), installer.to_string_lossy().into());
    variables.insert(
        "LIBRARY_DIR".into(),
        paths.libraries_dir().to_string_lossy().into(),
    );

    for (key, value) in &profile.data {
        let raw = match value {
            ProfileDataValue::Sides { client, server } => {
                if side == "client" {
                    client.clone()
                } else {
                    server.clone()
                }
            }
            ProfileDataValue::Literal(v) => Some(v.clone()),
        };
        if let Some(raw) = raw {
            variables.insert(key.clone(), resolve_data_value(&raw, paths, installer));
        }
    }

    let mut steps = Vec::new();
    for processor in &profile.processors {
        if !processor.sides.is_empty()
            && !processor
                .sides
                .iter()
                .any(|s| s.eq_ignore_ascii_case(&side))
        {
            continue;
        }
        let jar = resolve_maven_coordinate(&processor.jar, paths);
        let classpath = processor
            .classpath
            .iter()
            .map(|c| resolve_maven_coordinate(c, paths))
            .collect();
        let args = processor
            .args
            .iter()
            .map(|arg| substitute_placeholders(arg, &variables))
            .collect();
        let outputs = processor
            .outputs
            .iter()
            .map(|(k, v)| {
                (
                    substitute_placeholders(k, &variables),
                    substitute_placeholders(v, &variables),
                )
            })
            .collect();
        steps.push(ProcessorStep {
            jar,
            classpath,
            args,
            outputs,
        });
    }
    Ok(steps)
}

fn resolve_data_value(raw: &str, paths: &LauncherPaths, installer: &Path) -> String {
    let raw = raw.trim();
    if raw.starts_with('[') && raw.ends_with(']') {
        return resolve_maven_coordinate(raw.trim_matches(|c| c == '[' || c == ']'), paths);
    }
    if raw.starts_with('\'') && raw.ends_with('\'') && raw.len() >= 2 {
        return raw[1..raw.len() - 1].to_string();
    }
    if raw.starts_with('/') {
        let installer_dir = installer.parent().unwrap_or_else(|| Path::new("."));
        return installer_dir
            .join(raw.trim_start_matches('/'))
            .to_string_lossy()
            .to_string();
    }
    raw.to_string()
}

fn resolve_maven_coordinate(coordinate: &str, paths: &LauncherPaths) -> String {
    let coordinate = coordinate.trim();
    if coordinate.contains('/') || coordinate.starts_with('.') {
        return coordinate.to_string();
    }
    maven_coordinate_path(coordinate)
        .map(|path| {
            paths
                .libraries_dir()
                .join(path)
                .to_string_lossy()
                .to_string()
        })
        .unwrap_or_else(|| coordinate.to_string())
}

fn maven_coordinate_path(coordinate: &str) -> Option<String> {
    let parts: Vec<&str> = coordinate.split(':').collect();
    if parts.len() < 3 {
        return None;
    }
    let (group, artifact, version) = (parts[0], parts[1], parts[2]);
    let classifier = parts.get(3).copied();
    let mut extension = "jar";
    let classifier = classifier.map(|c| {
        if let Some((value, ext)) = c.split_once('@') {
            extension = ext;
            value
        } else {
            c
        }
    });
    let file = match classifier {
        Some(c) => format!("{artifact}-{version}-{c}.{extension}"),
        None => format!("{artifact}-{version}.{extension}"),
    };
    Some(format!(
        "{}/{artifact}/{version}/{file}",
        group.replace('.', "/")
    ))
}

fn substitute_placeholders(input: &str, variables: &HashMap<String, String>) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else {
            out.push_str(&rest[start..]);
            return out;
        };
        let key = &after[..end];
        match variables.get(key) {
            Some(value) => out.push_str(value),
            None => {
                out.push('{');
                out.push_str(key);
                out.push('}');
            }
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

// ---------------------------------------------------------------------------
// Utilitaires
// ---------------------------------------------------------------------------

async fn ensure_base_runtime(
    paths: &LauncherPaths,
    downloader: &Downloader,
    mc_version: &str,
    progress: &dyn Progress,
) -> Result<()> {
    progress.message(&format!("version de base {mc_version} : vérification…"));
    let manifest = crate::install::ensure_manifest(paths, downloader, false).await?;
    let resolved =
        crate::install::resolve_version(paths, downloader, &manifest, mc_version, false).await?;
    let env = OsEnv::current();
    let tasks = crate::install::library_tasks(paths, &resolved, &env);
    if !tasks.is_empty() {
        downloader.download_batch(tasks, false).await?;
    }
    let client = crate::meta::resolve::client_download(&resolved)
        .ok_or_else(|| Error::MissingField {
            version: mc_version.to_string(),
            field: "downloads.client",
        })?
        .clone();
    let task = DownloadTask::new(client.url.clone(), paths.client_jar(mc_version))
        .with_integrity(Some(client.sha1.clone()), Some(client.size))
        .with_label(format!("client {mc_version}"));
    downloader.download_one(&task, false).await?;
    Ok(())
}

fn library_classpath_entry(paths: &LauncherPaths, lib: &Library) -> Option<PathBuf> {
    if let Some(artifact) = lib.downloads.as_ref().and_then(|d| d.artifact.as_ref()) {
        if let Some(path) = artifact.path.clone() {
            return Some(paths.libraries_dir().join(path));
        }
    }
    if lib.url.is_some() {
        if let Some(path) = crate::install::maven_path(&lib.name) {
            return Some(paths.libraries_dir().join(path));
        }
    }
    None
}

fn missing_libraries(paths: &LauncherPaths, version: &VersionJson) -> Vec<PathBuf> {
    let env = OsEnv::current();
    let features = Features::default().to_map();
    let mut missing = Vec::new();
    for lib in &version.libraries {
        if !rules_allow(lib.rules.as_deref(), &env, &features) {
            continue;
        }
        if let Some(path) = library_classpath_entry(paths, lib) {
            if !path.is_file() {
                missing.push(path);
            }
        }
    }
    missing
}

fn validate_identifier(value: &str, what: &str) -> Result<()> {
    if value.trim().is_empty()
        || value == "."
        || value == ".."
        || value.contains('/')
        || value.contains('\\')
    {
        return Err(Error::msg(format!(
            "{what} invalide « {value} » : nom de fichier simple attendu"
        )));
    }
    Ok(())
}

fn sort_versions_desc(versions: &mut [LoaderVersion]) {
    versions.sort_by(|a, b| compare_versions(&b.version, &a.version));
}

/// Compare deux versions numériques avec suffixes (`0.15.11`, `47.2.0`,
/// `20.2.93-beta`). Les suffixes pré-release sont classés avant la version
/// finale correspondante.
pub fn compare_versions(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;

    fn split(value: &str) -> (&str, Option<&str>) {
        match value.find(['-', '+']) {
            Some(index) => (&value[..index], Some(&value[index + 1..])),
            None => (value, None),
        }
    }

    fn core_tokens(value: &str) -> Vec<&str> {
        value
            .split(['.', '_'])
            .filter(|part| !part.is_empty())
            .collect()
    }

    let (core_a, suffix_a) = split(a);
    let (core_b, suffix_b) = split(b);
    let ta = core_tokens(core_a);
    let tb = core_tokens(core_b);
    for index in 0..ta.len().max(tb.len()) {
        let x = ta.get(index).copied().unwrap_or("0");
        let y = tb.get(index).copied().unwrap_or("0");
        let ord = match (x.parse::<u64>(), y.parse::<u64>()) {
            (Ok(nx), Ok(ny)) => nx.cmp(&ny),
            _ => x.cmp(y),
        };
        if ord != Ordering::Equal {
            return ord;
        }
    }
    // Une version finale est supérieure à sa pré-release.
    match (suffix_a, suffix_b) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(sa), Some(sb)) => sa.cmp(sb),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::download::NoProgress;
    use std::fs;

    /// Protège les tests qui manipulent `MCRS_JAVA` / `JAVA_HOME`.
    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn restore_env(key: &str, saved: Option<String>) {
        match saved {
            Some(value) => std::env::set_var(key, value),
            None => std::env::remove_var(key),
        }
    }

    #[test]
    fn cibles_de_lancement_vanilla_et_loaders() {
        let vanilla = Instance {
            mc_version: "1.20.1".into(),
            loader: "vanilla".into(),
            ..Instance::default()
        };
        let target = instance_launch_target(&vanilla);
        assert_eq!(target.base_version, "1.20.1");
        assert_eq!(target.version_id, "1.20.1");
        assert!(target.loader.is_none());
        assert!(!target.has_loader());

        let fabric = Instance {
            mc_version: "1.20.1".into(),
            loader: "fabric 0.16.9".into(),
            ..Instance::default()
        };
        let target = instance_launch_target(&fabric);
        assert_eq!(target.base_version, "1.20.1");
        assert_eq!(target.version_id, "1.20.1-fabric-0.16.9");
        assert_eq!(
            target.loader,
            Some((LoaderKind::Fabric, "0.16.9".to_string()))
        );
        assert!(target.has_loader());

        let neoforge = Instance {
            mc_version: "1.21.1".into(),
            loader: "neoforge 21.1.233".into(),
            ..Instance::default()
        };
        let target = instance_launch_target(&neoforge);
        assert_eq!(target.base_version, "1.21.1");
        assert_eq!(target.version_id, "1.21.1-neoforge-21.1.233");
        assert_eq!(
            target.loader,
            Some((LoaderKind::NeoForge, "21.1.233".to_string()))
        );

        // Loader inconnu ou incomplet : traité comme Vanilla.
        let inconnu = Instance {
            mc_version: "1.20.1".into(),
            loader: "fabric".into(),
            ..Instance::default()
        };
        let target = instance_launch_target(&inconnu);
        assert_eq!(target.version_id, "1.20.1");
        assert!(target.loader.is_none());
    }

    #[tokio::test]
    async fn ensure_instance_loader_hors_ligne() {
        let dir = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::new(dir.path());
        let downloader = Downloader::silent().unwrap();
        let progress = NoProgress;
        let options = LoaderInstallOptions::default();

        // Vanilla : aucun travail, aucun accès réseau.
        let vanilla = Instance {
            mc_version: "1.20.1".into(),
            loader: "vanilla".into(),
            ..Instance::default()
        };
        let report = ensure_instance_loader(&paths, &downloader, &vanilla, &options, &progress)
            .await
            .unwrap();
        assert!(report.is_none());

        // Profil déjà installé et complet : aucun accès réseau.
        let profile_id = "1.20.1-fabric-0.15.11";
        let profile_json = serde_json::json!({
            "id": profile_id,
            "inheritsFrom": "1.20.1",
            "mainClass": "net.fabricmc.loader.impl.launch.knot.KnotClient",
            "libraries": []
        });
        let path = paths.version_json(profile_id);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, serde_json::to_string_pretty(&profile_json).unwrap()).unwrap();
        let verification = verify_loader(&paths, profile_id).unwrap();
        assert!(verification.is_complete());

        let fabric = Instance {
            mc_version: "1.20.1".into(),
            loader: "fabric 0.15.11".into(),
            ..Instance::default()
        };
        let report = ensure_instance_loader(&paths, &downloader, &fabric, &options, &progress)
            .await
            .unwrap();
        assert!(report.is_none(), "profil complet : pas de réinstallation");
    }

    #[test]
    fn java_installateur_respecte_les_reglages() {
        let _guard = ENV_LOCK.lock().unwrap();
        let saved_mcrs = std::env::var("MCRS_JAVA").ok();
        let saved_home = std::env::var("JAVA_HOME").ok();
        std::env::remove_var("MCRS_JAVA");
        std::env::remove_var("JAVA_HOME");

        let dir = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::new(dir.path().join("data"));
        let runtime = dir.path().join("jre-reglages");
        let bin = crate::jre::jre_binary(&runtime);
        fs::create_dir_all(bin.parent().unwrap()).unwrap();
        fs::write(&bin, b"#!/bin/sh\nexit 0\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        }
        fs::write(
            runtime.join("release"),
            "JAVA_VERSION=\"17.0.15\"\nIMPLEMENTOR=\"Test\"\nOS_ARCH=\"amd64\"\n",
        )
        .unwrap();

        let settings = LauncherSettings {
            java_path: Some(runtime.clone()),
            ..Default::default()
        };
        let detected = detect_installer_java(&paths, Some(&settings)).unwrap();
        assert_eq!(detected, fs::canonicalize(&bin).unwrap());

        // MCRS_JAVA reste prioritaire sur les réglages.
        let override_java = dir.path().join("java-env");
        fs::write(&override_java, b"#!/bin/sh\nexit 0\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&override_java, fs::Permissions::from_mode(0o755)).unwrap();
        }
        std::env::set_var("MCRS_JAVA", &override_java);
        let detected = detect_installer_java(&paths, Some(&settings)).unwrap();
        assert_eq!(detected, override_java);
        std::env::remove_var("MCRS_JAVA");

        // Chemin des réglages invalide : ignoré sans erreur, repli propre.
        let invalide = dir.path().join("absent/bin/java");
        let settings_invalides = LauncherSettings {
            java_path: Some(invalide.clone()),
            ..Default::default()
        };
        let detected = detect_installer_java(&paths, Some(&settings_invalides));
        assert_ne!(detected.as_deref(), Some(invalide.as_path()));

        restore_env("MCRS_JAVA", saved_mcrs);
        restore_env("JAVA_HOME", saved_home);
    }
}
