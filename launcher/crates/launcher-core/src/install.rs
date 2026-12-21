//! Installation d'une version : manifeste → JSON → bibliothèques → client.jar
//! → index et objets d'assets.
//!
//! L'installation est **idempotente** : les fichiers déjà valides sont
//! ignorés ; avec `verify`, chaque hash SHA-1 est recalculé et les fichiers
//! manquants ou corrompus sont retéléchargés.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use crate::assets::{ensure_asset_index, install_assets};
use crate::download::{DownloadReport, DownloadTask, Downloader, Progress};
use crate::error::{Error, Result};
use crate::meta::rules::{rules_allow, Features, OsEnv};
use crate::meta::{DownloadInfo, Library, ManifestVersion, VersionJson, VersionManifest};
use crate::paths::LauncherPaths;

/// URL officielle du manifeste de versions.
pub const VERSION_MANIFEST_URL: &str =
    "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";

/// Options d'installation.
pub struct InstallOptions {
    /// Revérifie tous les SHA-1 et répare (sinon se fie aux tailles).
    pub verify: bool,
    /// Nombre de téléchargements simultanés.
    pub concurrency: usize,
    /// Callback de progression.
    pub progress: Arc<dyn Progress>,
}

impl Default for InstallOptions {
    fn default() -> Self {
        Self {
            verify: false,
            concurrency: crate::download::DEFAULT_CONCURRENCY,
            progress: Arc::new(crate::download::NoProgress),
        }
    }
}

/// Bilan d'une installation.
#[derive(Debug, Clone, Default)]
pub struct InstallReport {
    /// Version installée.
    pub version_id: String,
    /// Bibliothèques téléchargées.
    pub libraries: u64,
    /// Octets des bibliothèques.
    pub libraries_bytes: u64,
    /// `client.jar` téléchargé (1 si récupéré, 0 si déjà présent).
    pub client_jar: u64,
    /// Octets du `client.jar`.
    pub client_jar_bytes: u64,
    /// Objets d'assets téléchargés.
    pub assets: u64,
    /// Octets d'assets.
    pub assets_bytes: u64,
    /// Nombre total de fichiers écrits.
    pub files_downloaded: u64,
    /// Nombre total d'octets téléchargés.
    pub bytes_downloaded: u64,
}

impl InstallReport {
    /// Fusionne un rapport de téléchargement dans les compteurs.
    fn absorb(&mut self, report: &DownloadReport) {
        self.files_downloaded += report.files_downloaded;
        self.bytes_downloaded += report.bytes_downloaded;
    }

    /// Taille téléchargée en mégaoctets.
    pub fn megabytes(&self) -> f64 {
        self.bytes_downloaded as f64 / (1024.0 * 1024.0)
    }
}

/// Récupère (ou met en cache) le manifeste de versions.
///
/// `force` force le re-téléchargement (utile avec `--verify`).
pub async fn ensure_manifest(
    paths: &LauncherPaths,
    downloader: &Downloader,
    force: bool,
) -> Result<VersionManifest> {
    let dest = paths.version_manifest();
    if !dest.exists() || force {
        let task = DownloadTask::new(VERSION_MANIFEST_URL, dest.clone())
            .with_label("manifeste des versions");
        downloader.download_one(&task, false).await?;
    }
    let bytes = tokio::fs::read(&dest)
        .await
        .map_err(|e| Error::io(&dest, e))?;
    let text = String::from_utf8(bytes)
        .map_err(|e| Error::msg(format!("manifeste non UTF-8 ({}): {e}", dest.display())))?;
    serde_json::from_str(&text).map_err(|source| Error::Json { path: dest, source })
}

/// Charge un JSON de version depuis le cache, ou le télécharge depuis le manifeste.
pub async fn load_or_download_version(
    paths: &LauncherPaths,
    downloader: &Downloader,
    manifest: &VersionManifest,
    id: &str,
    force: bool,
) -> Result<VersionJson> {
    let dest = paths.version_json(id);
    let entry: Option<&ManifestVersion> = manifest.find(id);

    let need_download = force || !dest.exists();
    if need_download {
        let entry = entry.ok_or_else(|| Error::UnknownVersion(id.to_string()))?;
        let task = DownloadTask::new(entry.url.clone(), dest.clone())
            .with_integrity(entry.sha1.clone(), None)
            .with_label(format!("version {id}"));
        downloader.download_one(&task, false).await?;
    }

    let bytes = tokio::fs::read(&dest)
        .await
        .map_err(|e| Error::io(&dest, e))?;
    let text = String::from_utf8(bytes)
        .map_err(|e| Error::msg(format!("JSON non UTF-8 ({}): {e}", dest.display())))?;
    VersionJson::from_json_str(&text, &dest)
}

/// Charge une version et résout toute sa chaîne `inheritsFrom`.
pub async fn resolve_version(
    paths: &LauncherPaths,
    downloader: &Downloader,
    manifest: &VersionManifest,
    id: &str,
    force: bool,
) -> Result<VersionJson> {
    let leaf = load_or_download_version(paths, downloader, manifest, id, force).await?;
    // Les parents sont chargés de façon synchrone (fichiers locaux) : on
    // précharge la chaîne avant d'appeler la fusion pure.
    let mut chain = vec![leaf];
    let mut visited = vec![id.to_string()];
    while let Some(parent_id) = chain.last().and_then(|v| v.inherits_from.clone()) {
        if visited.contains(&parent_id) {
            return Err(Error::Inheritance(format!(
                "cycle détecté sur « {parent_id} »"
            )));
        }
        visited.push(parent_id.clone());
        let parent =
            load_or_download_version(paths, downloader, manifest, &parent_id, false).await?;
        chain.push(parent);
    }
    crate::meta::resolve::merge_chain(&chain)
}

/// Calcule le chemin Maven d'une bibliothèque à partir de ses coordonnées.
pub fn maven_path(name: &str) -> Option<String> {
    let parts: Vec<&str> = name.split(':').collect();
    if parts.len() < 3 {
        return None;
    }
    let (group, artifact, version) = (parts[0], parts[1], parts[2]);
    let classifier = parts.get(3);
    let file = match classifier {
        Some(c) => format!("{artifact}-{version}-{c}.jar"),
        None => format!("{artifact}-{version}.jar"),
    };
    Some(format!(
        "{}/{artifact}/{version}/{file}",
        group.replace('.', "/")
    ))
}

/// Construit les tâches de téléchargement des bibliothèques.
///
/// Gère les artefacts classifiés Mojang (natives) et les URLs Maven directes.
pub fn library_tasks(
    paths: &LauncherPaths,
    version: &VersionJson,
    env: &OsEnv,
) -> Vec<DownloadTask> {
    let features = Features::default().to_map();
    let mut tasks = Vec::new();

    for lib in &version.libraries {
        if !rules_allow(lib.rules.as_deref(), env, &features) {
            continue;
        }
        // 1. Artefact principal officiel.
        if let Some(artifact) = lib.downloads.as_ref().and_then(|d| d.artifact.as_ref()) {
            if let Some(path) = artifact_path(lib, artifact) {
                tasks.push(download_task_for(paths, &path, artifact, &lib.name));
            }
        } else if let Some(url) = &lib.url {
            // 2. Bibliothèque sans `downloads` : URL Maven directe.
            if let Some(path) = maven_path(&lib.name) {
                let base = url.trim_end_matches('/');
                let full_url = format!("{base}/{path}");
                let dest = paths.libraries_dir().join(&path);
                tasks.push(
                    DownloadTask::new(full_url, dest)
                        .with_integrity(lib.sha1.clone(), lib.size)
                        .with_label(lib.name.clone()),
                );
            }
        }
        // 3. Artefact natif classifié (versions ≤ 1.12).
        if let Some((_classifier, info)) = crate::meta::natives::native_artifact(lib, env) {
            if let Some(path) = artifact_path(lib, info) {
                tasks.push(
                    download_task_for(paths, &path, info, &lib.name)
                        .with_label(format!("{} (natives)", lib.name)),
                );
            }
        }
    }
    dedup_tasks(tasks)
}

/// Chemin relatif Maven d'un artefact (champ `path` ou reconstruction).
fn artifact_path(lib: &Library, info: &DownloadInfo) -> Option<String> {
    info.path.clone().or_else(|| maven_path(&lib.name))
}

/// Construit une tâche à partir du chemin Maven d'un artefact.
fn download_task_for(
    paths: &LauncherPaths,
    path: &str,
    info: &DownloadInfo,
    label: &str,
) -> DownloadTask {
    DownloadTask::new(info.url.clone(), paths.libraries_dir().join(path))
        .with_integrity(Some(info.sha1.clone()), Some(info.size))
        .with_label(label.to_string())
}

/// Dédoublonne des tâches par destination (en conservant l'ordre).
fn dedup_tasks(tasks: Vec<DownloadTask>) -> Vec<DownloadTask> {
    let mut seen: HashMap<PathBuf, ()> = HashMap::new();
    let mut out = Vec::with_capacity(tasks.len());
    for task in tasks {
        if seen.insert(task.dest.clone(), ()).is_none() {
            out.push(task);
        }
    }
    out
}

/// Installe (ou répare) une version complète.
///
/// `downloader` porte la progression et le parallélisme.
pub async fn install_version(
    paths: &LauncherPaths,
    downloader: &Downloader,
    version_id: &str,
    opts: &InstallOptions,
) -> Result<InstallReport> {
    let mut report = InstallReport {
        version_id: version_id.to_string(),
        ..Default::default()
    };

    // 1. Manifeste et JSON de version (chaîne d'héritage résolue).
    let manifest = ensure_manifest(paths, downloader, opts.verify).await?;
    let resolved = resolve_version(paths, downloader, &manifest, version_id, opts.verify).await?;

    // 2. Bibliothèques.
    let env = OsEnv::current();
    let lib_tasks = library_tasks(paths, &resolved, &env);
    let lib_report = downloader.download_batch(lib_tasks, opts.verify).await?;
    report.libraries = lib_report.files_downloaded;
    report.libraries_bytes = lib_report.bytes_downloaded;
    report.absorb(&lib_report);

    // 3. client.jar.
    let client = crate::meta::resolve::client_download(&resolved)
        .ok_or_else(|| Error::MissingField {
            version: version_id.to_string(),
            field: "downloads.client",
        })?
        .clone();
    let dest = paths.client_jar(version_id);
    let task = DownloadTask::new(client.url.clone(), dest)
        .with_integrity(Some(client.sha1.clone()), Some(client.size))
        .with_label(format!("client {version_id}"));
    let (outcome, bytes) = downloader.download_one(&task, opts.verify).await?;
    if outcome.transferred() {
        report.client_jar = 1;
        report.client_jar_bytes = bytes;
        report.files_downloaded += 1;
        report.bytes_downloaded += bytes;
    }

    // 4. Index et objets d'assets.
    opts.progress.message("index d'assets…");
    let index = ensure_asset_index(paths, downloader, &resolved, opts.verify).await?;
    opts.progress.message(&format!(
        "{} objets d'assets à vérifier…",
        index.objects.len()
    ));
    let asset_report = install_assets(paths, downloader, &index, opts.verify).await?;
    report.assets = asset_report.files_downloaded;
    report.assets_bytes = asset_report.bytes_downloaded;
    report.absorb(&asset_report);

    Ok(report)
}

/// Prépare les natives de l'instance historique : extrait les jars natifs
/// vers `instances/1.20.1/natives/`.
///
/// Renvoie le nombre de fichiers extraits.
pub fn prepare_natives(paths: &LauncherPaths, version: &VersionJson, env: &OsEnv) -> Result<usize> {
    let dest = paths.instance_natives_dir();
    prepare_natives_into(paths, &dest, version, env)
}

/// Prépare les natives d'une instance donnée.
pub fn prepare_natives_for(
    paths: &LauncherPaths,
    instance: &crate::instance::Instance,
    version: &VersionJson,
    env: &OsEnv,
) -> Result<usize> {
    let dest = instance.natives_dir(paths);
    prepare_natives_into(paths, &dest, version, env)
}

/// Extrait les jars natifs applicables vers `dest`.
fn prepare_natives_into(
    paths: &LauncherPaths,
    dest: &std::path::Path,
    version: &VersionJson,
    env: &OsEnv,
) -> Result<usize> {
    use crate::meta::natives::{extract_excludes, extract_natives, native_artifact};

    let features = Features::default().to_map();
    let mut total = 0usize;
    for lib in &version.libraries {
        if !rules_allow(lib.rules.as_deref(), env, &features) {
            continue;
        }
        let Some((_classifier, info)) = native_artifact(lib, env) else {
            continue;
        };
        let path = info
            .path
            .clone()
            .or_else(|| maven_path(&lib.name))
            .ok_or_else(|| Error::msg(format!("chemin Maven indéterminable pour {}", lib.name)))?;
        let jar = paths.libraries_dir().join(path);
        if !jar.exists() {
            return Err(Error::msg(format!(
                "jar natif manquant : {} (relancez `install`)",
                jar.display()
            )));
        }
        let excludes = extract_excludes(lib);
        total += extract_natives(&jar, dest, &excludes)?;
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chemin_maven() {
        assert_eq!(
            maven_path("org.lwjgl:lwjgl:3.3.1").unwrap(),
            "org/lwjgl/lwjgl/3.3.1/lwjgl-3.3.1.jar"
        );
        assert_eq!(
            maven_path("org.lwjgl.lwjgl:lwjgl-platform:2.9.0:natives-linux").unwrap(),
            "org/lwjgl/lwjgl/lwjgl-platform/2.9.0/lwjgl-platform-2.9.0-natives-linux.jar"
        );
        assert!(maven_path("invalide").is_none());
    }

    #[test]
    fn taches_libs_1_20_1() {
        let text = include_str!("../tests/fixtures/1.20.1.json");
        let version =
            VersionJson::from_json_str(text, std::path::Path::new("1.20.1.json")).unwrap();
        let paths = LauncherPaths::new("/data");
        let env = OsEnv::new("linux", "x86_64", None);
        let tasks = library_tasks(&paths, &version, &env);
        // 52 bibliothèques applicables sous Linux (sur 88 dans le JSON) :
        // les natives macOS/Windows et java-objc-bridge sont exclues.
        assert_eq!(tasks.len(), 52);
        assert!(tasks
            .iter()
            .all(|t| !t.dest.to_string_lossy().contains("natives-windows")
                && !t.dest.to_string_lossy().contains("natives-macos")));
        assert!(tasks
            .iter()
            .any(|t| t.dest.to_string_lossy().contains("natives-linux")));
        // Aucune extraction native classifiée en 1.20.1 : LWJGL 3 est
        // distribué en artefacts par OS, pas en classifiers `natives`.
        assert!(tasks.iter().all(|t| !t.label.ends_with("(natives)")));
        // Toutes les destinations sont dans libraries/.
        assert!(tasks
            .iter()
            .all(|t| t.dest.starts_with(paths.libraries_dir())));
    }

    #[test]
    fn taches_libs_1_6_4_avec_natives() {
        let text = include_str!("../tests/fixtures/1.6.4.json");
        let version = VersionJson::from_json_str(text, std::path::Path::new("1.6.4.json")).unwrap();
        let paths = LauncherPaths::new("/data");
        let env = OsEnv::new("linux", "x86_64", None);
        let tasks = library_tasks(&paths, &version, &env);
        assert!(tasks.iter().any(|t| t.label.contains("natives")));
        // Le classifier OSX ne doit pas être téléchargé sous Linux.
        assert!(tasks
            .iter()
            .all(|t| !t.dest.to_string_lossy().contains("natives-osx")));
    }
}
