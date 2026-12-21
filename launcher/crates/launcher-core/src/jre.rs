//! JRE : résolution locale et téléchargement depuis le manifeste officiel Mojang.
//!
//! Flux : `javaVersion.majorVersion` du JSON de version → chemin forcé des
//! réglages → JRE local sous `<données>/java/` → téléchargement du composant
//! officiel (`java-runtime-gamma`…) depuis
//! `https://launchermeta.mojang.com/v1/products/java-runtime/…/all.json` →
//! repli sur le `java` du PATH.
//!
//! Les fichiers du JRE sont vérifiés SHA-1, les liens symboliques et le bit
//! exécutable sont recréés, et un marqueur `.mcrs-complete` évite de
//! revérifier un JRE déjà installé.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::download::{DownloadTask, Downloader, Progress};
use crate::error::{Error, Result};
use crate::meta::rules::OsEnv;
use crate::meta::{DownloadInfo, VersionJson};
use crate::paths::LauncherPaths;
use crate::settings::LauncherSettings;

/// Index officiel des JRE Mojang.
pub const JAVA_RUNTIME_MANIFEST_URL: &str =
    "https://launchermeta.mojang.com/v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";

/// Marqueur d'installation complète d'un composant JRE.
pub const COMPLETE_MARKER: &str = ".mcrs-complete";

/// Index `all.json` : plateforme → composant → entrées disponibles.
pub type JavaRuntimeIndex = HashMap<String, HashMap<String, Vec<JavaRuntimeEntry>>>;

/// Entrée d'un composant dans `all.json`.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct JavaRuntimeEntry {
    /// Manifeste détaillé du composant.
    pub manifest: DownloadInfo,
    /// Version du runtime (ex. `17.0.15`).
    #[serde(default)]
    pub version: Option<JavaRuntimeVersion>,
}

/// Version d'un runtime.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct JavaRuntimeVersion {
    /// Nom de version.
    #[serde(default)]
    pub name: String,
    /// Date de publication.
    #[serde(default)]
    pub released: Option<String>,
}

/// Manifeste détaillé d'un composant (`files`).
#[derive(Debug, Clone, Deserialize)]
pub struct JavaComponentManifest {
    /// Fichiers indexés par chemin relatif.
    pub files: HashMap<String, JavaFileEntry>,
}

/// Entrée de fichier d'un manifeste de composant.
#[derive(Debug, Clone, Deserialize)]
pub struct JavaFileEntry {
    /// Type : `directory`, `file` ou `link`.
    #[serde(rename = "type")]
    pub kind: JavaFileKind,
    /// Téléchargements (`raw` privilégié, `lzma` ignoré).
    #[serde(default)]
    pub downloads: Option<JavaFileDownloads>,
    /// Fichier exécutable.
    #[serde(default)]
    pub executable: bool,
    /// Cible d'un lien symbolique (relative).
    #[serde(default)]
    pub target: Option<String>,
}

/// Type d'entrée du manifeste.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JavaFileKind {
    /// Dossier.
    Directory,
    /// Fichier régulier.
    File,
    /// Lien symbolique.
    Link,
}

/// Téléchargements d'un fichier de composant.
#[derive(Debug, Clone, Deserialize)]
pub struct JavaFileDownloads {
    /// Fichier brut (utilisé : pas de dépendance xz).
    #[serde(default)]
    pub raw: Option<DownloadInfo>,
    /// Fichier compressé LZMA (ignoré).
    #[serde(default)]
    pub lzma: Option<DownloadInfo>,
}

/// Plan d'extraction d'un JRE (pur, testable sans réseau).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JrePlan {
    /// Fichiers à télécharger.
    pub files: Vec<DownloadTask>,
    /// Dossiers à créer.
    pub directories: Vec<PathBuf>,
    /// Liens symboliques `(chemin, cible)`.
    pub links: Vec<(PathBuf, String)>,
    /// Fichiers à rendre exécutables.
    pub executables: Vec<PathBuf>,
}

/// Clé de plateforme du manifeste Mojang pour l'environnement donné.
pub fn platform_key(env: &OsEnv) -> Option<&'static str> {
    match (env.name.as_str(), env.arch.as_str()) {
        ("linux", "x86_64") | ("linux", "amd64") => Some("linux"),
        ("linux", "x86") | ("linux", "i386") | ("linux", "i686") => Some("linux-i386"),
        ("windows", "x86_64") | ("windows", "amd64") => Some("windows-x64"),
        ("windows", "x86") | ("windows", "i386") => Some("windows-x86"),
        ("windows", "arm64") | ("windows", "aarch64") => Some("windows-arm64"),
        ("osx", "x86_64") | ("osx", "amd64") => Some("mac-os"),
        ("osx", "arm64") | ("osx", "aarch64") => Some("mac-os-arm64"),
        _ => None,
    }
}

/// Composant JRE recommandé pour une version majeure de Java.
pub fn component_for_major(major: u32) -> Option<&'static str> {
    match major {
        8 => Some("jre-legacy"),
        16 => Some("java-runtime-alpha"),
        17 => Some("java-runtime-gamma"),
        21 => Some("java-runtime-delta"),
        25 => Some("java-runtime-epsilon"),
        _ => None,
    }
}

/// Chemin de l'exécutable Java dans un dossier de JRE.
pub fn jre_binary(dir: &Path) -> PathBuf {
    let name = if cfg!(windows) { "java.exe" } else { "java" };
    dir.join("bin").join(name)
}

/// Marqueur de complétion d'un JRE.
pub fn completion_marker(dir: &Path) -> PathBuf {
    dir.join(COMPLETE_MARKER)
}

/// Déduit la version majeure d'une chaîne de version Java.
///
/// Gère `1.8.0_202` (⇒ 8) et les formats modernes (`17.0.15`, `21`, `25.0.1`).
/// Tolère les espaces et guillemets englobants ; renvoie `None` si le premier
/// composant n'est pas numérique.
pub fn major_from_version_string(version: &str) -> Option<u32> {
    let version = version.trim().trim_matches('"');
    let mut parts = version.split(['.', '_', '+', '-']);
    let first: u32 = parts.next()?.parse().ok()?;
    if first == 1 {
        parts.next()?.parse().ok()
    } else {
        Some(first)
    }
}

/// Extrait la version majeure d'une sortie `java -version`.
///
/// Gère `1.8.0_202` (⇒ 8) et les formats modernes (`17.0.15`, `21`, `25.0.1`).
pub fn parse_java_version(output: &str) -> Option<u32> {
    let start = output.find("version \"")? + "version \"".len();
    let rest = &output[start..];
    let end = rest.find('"')?;
    major_from_version_string(&rest[..end])
}

/// Exécute `java -version` et renvoie la version majeure.
///
/// `None` si le binaire est introuvable ou illisible (repli silencieux).
pub fn java_major_version(java: &Path) -> Option<u32> {
    let output = std::process::Command::new(java)
        .arg("-version")
        .output()
        .ok()?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    parse_java_version(&stderr).or_else(|| parse_java_version(&stdout))
}

/// Sélectionne l'entrée d'un composant pour une plateforme.
pub fn select_runtime_entry<'a>(
    index: &'a JavaRuntimeIndex,
    platform: &str,
    component: &str,
) -> Option<&'a JavaRuntimeEntry> {
    index.get(platform)?.get(component)?.first()
}

/// Construit le plan d'extraction d'un composant JRE.
///
/// Rejette tout chemin absolu ou contenant `..` (sécurité).
pub fn build_jre_plan(jre_dir: &Path, manifest: &JavaComponentManifest) -> Result<JrePlan> {
    let mut plan = JrePlan {
        files: Vec::new(),
        directories: Vec::new(),
        links: Vec::new(),
        executables: Vec::new(),
    };
    // Ordre stable pour des tests déterministes.
    let mut entries: Vec<(&String, &JavaFileEntry)> = manifest.files.iter().collect();
    entries.sort_by(|a, b| a.0.cmp(b.0));
    for (rel, entry) in entries {
        let dest = safe_rel_join(jre_dir, rel)?;
        match entry.kind {
            JavaFileKind::Directory => plan.directories.push(dest),
            JavaFileKind::Link => {
                let target = entry
                    .target
                    .clone()
                    .ok_or_else(|| Error::msg(format!("lien sans cible : {rel}")))?;
                plan.links.push((dest, target));
            }
            JavaFileKind::File => {
                let info = entry
                    .downloads
                    .as_ref()
                    .and_then(|d| d.raw.as_ref())
                    .ok_or_else(|| {
                        Error::msg(format!("fichier sans téléchargement `raw` : {rel}"))
                    })?;
                plan.files.push(
                    DownloadTask::new(info.url.clone(), dest.clone())
                        .with_integrity(Some(info.sha1.clone()), Some(info.size))
                        .with_label(format!("JRE {rel}")),
                );
                if entry.executable {
                    plan.executables.push(dest);
                }
            }
        }
    }
    Ok(plan)
}

/// Joint un chemin relatif en interdisant `..` et les chemins absolus.
fn safe_rel_join(base: &Path, rel: &str) -> Result<PathBuf> {
    let candidate = Path::new(rel);
    if candidate.is_absolute()
        || candidate
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(Error::msg(format!(
            "chemin invalide dans le manifeste JRE : « {rel} »"
        )));
    }
    Ok(base.join(candidate))
}

/// Applique les liens symboliques d'un plan (Unix ; ignorés ailleurs).
pub fn apply_links(links: &[(PathBuf, String)]) -> Result<()> {
    for (path, target) in links {
        #[cfg(unix)]
        {
            if path.exists() || path.symlink_metadata().is_ok() {
                continue;
            }
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| Error::io(parent, e))?;
            }
            std::os::unix::fs::symlink(target, path).map_err(|e| Error::io(path, e))?;
        }
        #[cfg(not(unix))]
        {
            let _ = (path, target);
        }
    }
    Ok(())
}

/// Rend exécutables les fichiers marqués (Unix).
pub fn set_executable(paths: &[PathBuf]) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for path in paths {
            let meta = std::fs::metadata(path).map_err(|e| Error::io(path, e))?;
            let mut perms = meta.permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(path, perms).map_err(|e| Error::io(path, e))?;
        }
    }
    #[cfg(not(unix))]
    {
        let _ = paths;
    }
    Ok(())
}

/// Écrit le marqueur de complétion.
fn write_marker(jre_dir: &Path) -> Result<()> {
    let marker = completion_marker(jre_dir);
    std::fs::write(&marker, b"ok\n").map_err(|e| Error::io(&marker, e))
}

async fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    let bytes = tokio::fs::read(path)
        .await
        .map_err(|e| Error::io(path, e))?;
    let text = String::from_utf8(bytes)
        .map_err(|e| Error::msg(format!("JSON non UTF-8 ({}): {e}", path.display())))?;
    serde_json::from_str(&text).map_err(|source| Error::Json {
        path: path.to_path_buf(),
        source,
    })
}

/// Télécharge (si besoin) le composant JRE officiel requis par la version.
///
/// Renvoie `None` si la version ne déclare pas de `javaVersion` exploitable
/// (repli PATH côté appelant).
pub async fn ensure_jre(
    paths: &LauncherPaths,
    downloader: &Downloader,
    version: &VersionJson,
    progress: &dyn Progress,
) -> Result<Option<PathBuf>> {
    let Some(java_version) = &version.java_version else {
        return Ok(None);
    };
    let major = java_version.major_version;
    let component = match &java_version.component {
        Some(component) if !component.trim().is_empty() => component.clone(),
        _ => match component_for_major(major) {
            Some(component) => component.to_string(),
            None => return Ok(None),
        },
    };

    let jre_dir = paths.jre_dir(&component);
    let binary = jre_binary(&jre_dir);

    // 1. Déjà installé (marqueur) ou installation externe valide.
    if binary.is_file() {
        if completion_marker(&jre_dir).is_file() {
            return Ok(Some(binary));
        }
        if java_major_version(&binary).is_some_and(|v| v >= major) {
            write_marker(&jre_dir)?;
            return Ok(Some(binary));
        }
    }

    // 2. Index officiel des JRE.
    progress.message(&format!("JRE {component} : lecture du manifeste Mojang…"));
    let index_path = paths.meta_dir().join("java_runtime_all.json");
    let index_task = DownloadTask::new(JAVA_RUNTIME_MANIFEST_URL, index_path.clone())
        .with_label("index des JRE Mojang");
    downloader.download_one(&index_task, false).await?;
    let index: JavaRuntimeIndex = read_json(&index_path).await?;

    let env = OsEnv::current();
    let platform = platform_key(&env).ok_or_else(|| {
        Error::msg(format!(
            "aucune plateforme JRE Mojang connue pour {}/{}",
            env.name, env.arch
        ))
    })?;
    let entry = select_runtime_entry(&index, platform, &component)
        .ok_or_else(|| {
            Error::msg(format!(
                "composant JRE « {component} » indisponible pour la plateforme {platform}"
            ))
        })?
        .clone();

    // 3. Manifeste détaillé du composant.
    let manifest_path = paths
        .meta_dir()
        .join(format!("java-runtime-{component}.json"));
    let manifest_task = DownloadTask::new(entry.manifest.url.clone(), manifest_path.clone())
        .with_integrity(Some(entry.manifest.sha1.clone()), Some(entry.manifest.size))
        .with_label(format!("manifeste JRE {component}"));
    downloader.download_one(&manifest_task, false).await?;
    let manifest: JavaComponentManifest = read_json(&manifest_path).await?;

    // 4. Téléchargement vérifié de tous les fichiers.
    let plan = build_jre_plan(&jre_dir, &manifest)?;
    let total_mib =
        plan.files.iter().filter_map(|t| t.size).sum::<u64>() as f64 / (1024.0 * 1024.0);
    let runtime_name = entry
        .version
        .as_ref()
        .map(|v| v.name.clone())
        .unwrap_or_else(|| component.clone());
    progress.message(&format!(
        "JRE {runtime_name} : {} fichiers ({total_mib:.0} Mio)…",
        plan.files.len()
    ));
    for dir in &plan.directories {
        tokio::fs::create_dir_all(dir)
            .await
            .map_err(|e| Error::io(dir, e))?;
    }
    downloader.download_batch(plan.files.clone(), false).await?;

    // 5. Liens, exécutables, marqueur.
    apply_links(&plan.links)?;
    set_executable(&plan.executables)?;
    write_marker(&jre_dir)?;
    progress.message(&format!("JRE {runtime_name} prêt"));
    Ok(Some(binary))
}

/// Origine du chemin Java retenu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JavaSource {
    /// Chemin Java propre à l'instance (`Instance::java_path`, import Prism).
    InstancePath,
    /// Chemin forcé par les réglages globaux.
    SettingsPath,
    /// JRE installé sous `<données>/java/`.
    LocalJre,
    /// Repli sur le `java` du PATH.
    PathFallback,
}

impl JavaSource {
    /// Libellé court pour l'UI.
    pub fn label(self) -> &'static str {
        match self {
            JavaSource::InstancePath => "chemin de l'instance",
            JavaSource::SettingsPath => "réglages",
            JavaSource::LocalJre => "JRE local",
            JavaSource::PathFallback => "PATH",
        }
    }
}

/// Résolution du Java à utiliser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JavaResolution {
    /// Exécutable Java.
    pub path: PathBuf,
    /// Version majeure détectée, si connue.
    pub major: Option<u32>,
    /// Origine du chemin.
    pub source: JavaSource,
    /// Avertissements (version trop basse, repli PATH…).
    pub warnings: Vec<String>,
}

/// Vérifie qu'un chemin désigne un binaire Java existant.
fn existing_java_binary(path: &Path) -> Option<PathBuf> {
    if path.is_file() {
        return Some(path.to_path_buf());
    }
    if path.is_dir() {
        let bin = jre_binary(path);
        if bin.is_file() {
            return Some(bin);
        }
    }
    None
}

/// Cherche un JRE local satisfaisant la version majeure demandée.
pub fn find_local_jre(paths: &LauncherPaths, major: u32) -> Option<PathBuf> {
    scan_local_jres(&paths.java_dir(), major, &|p| java_major_version(p))
}

/// Scanne `<java_dir>/<composant>/bin/java` (testable avec un vérificateur factice).
pub fn scan_local_jres(
    java_dir: &Path,
    major: u32,
    check: &dyn Fn(&Path) -> Option<u32>,
) -> Option<PathBuf> {
    let entries = std::fs::read_dir(java_dir).ok()?;
    let mut higher: Option<PathBuf> = None;
    let mut candidates: Vec<PathBuf> = Vec::new();
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let bin = jre_binary(&dir);
        if bin.is_file() {
            candidates.push(bin);
        }
    }
    candidates.sort();
    for bin in candidates {
        match check(&bin) {
            Some(v) if v == major => return Some(bin),
            Some(v) if v > major && higher.is_none() => {
                higher = Some(bin);
            }
            _ => {}
        }
    }
    higher
}

/// Résolution **synchrone** du Java (sans téléchargement).
///
/// Priorité : réglages → JRE local → PATH. Variante conservant la signature
/// historique (sans chemin Java propre à l'instance) ; voir
/// [`resolve_java_with_instance`] pour la priorité d'instance.
pub fn resolve_java(
    paths: &LauncherPaths,
    version: &VersionJson,
    settings: &LauncherSettings,
) -> JavaResolution {
    resolve_java_with_instance(paths, version, settings, None)
}

/// Résolution **synchrone** du Java avec le chemin propre à l'instance.
///
/// Priorité :
/// 1. `instance_java_path` s'il désigne un binaire Java valide (fichier
///    exécutable) ou un dossier de JRE contenant `bin/java` (`java.exe` sous
///    Windows) — validé par [`crate::prism_java::DetectedJava::resolve_from_path`] ;
/// 2. `settings.java_path` (comportement historique : un fichier existant est
///    accepté même si sa version majeure est indéterminable) ;
/// 3. JRE local sous `<données>/java/` ;
/// 4. `java` du PATH.
///
/// Un chemin d'instance invalide ou introuvable n'est jamais fatal : il est
/// ignoré avec un avertissement visible dans [`JavaResolution::warnings`] et
/// la résolution se poursuit par les réglages puis le flux existant. Une
/// version majeure inférieure à celle requise produit aussi un avertissement
/// (sans bloquer, comme pour les réglages).
pub fn resolve_java_with_instance(
    paths: &LauncherPaths,
    version: &VersionJson,
    settings: &LauncherSettings,
    instance_java_path: Option<&Path>,
) -> JavaResolution {
    let required = version.java_version.as_ref().map(|j| j.major_version);
    let mut warnings = Vec::new();

    if let Some(path) = instance_java_path {
        match crate::prism_java::DetectedJava::resolve_from_path(
            path,
            crate::prism_java::PrismJavaSource::PrismOverride,
        ) {
            Some(java) => {
                if let (Some(major), Some(required)) = (java.major, required) {
                    if major < required {
                        warnings.push(format!(
                            "Java {major} détecté ({}) mais Java {required} requis par {}",
                            java.path.display(),
                            version.id.as_deref().unwrap_or("cette version")
                        ));
                    }
                }
                return JavaResolution {
                    path: java.path,
                    major: java.major,
                    source: JavaSource::InstancePath,
                    warnings,
                };
            }
            None => warnings.push(format!(
                "chemin Java de l'instance invalide ou introuvable ({}) : \
                 repli sur les réglages globaux",
                path.display()
            )),
        }
    }

    if let Some(path) = &settings.java_path {
        if let Some(bin) = existing_java_binary(path) {
            let major = java_major_version(&bin);
            if let (Some(major), Some(required)) = (major, required) {
                if major < required {
                    warnings.push(format!(
                        "Java {major} détecté ({}) mais Java {required} requis par {}",
                        bin.display(),
                        version.id.as_deref().unwrap_or("cette version")
                    ));
                }
            }
            return JavaResolution {
                path: bin,
                major,
                source: JavaSource::SettingsPath,
                warnings,
            };
        }
        warnings.push(format!(
            "chemin Java des réglages introuvable ({})",
            path.display()
        ));
    }

    if let Some(required) = required {
        if let Some(bin) = find_local_jre(paths, required) {
            let major = java_major_version(&bin);
            return JavaResolution {
                path: bin,
                major,
                source: JavaSource::LocalJre,
                warnings,
            };
        }
    }

    if let Some(required) = required {
        warnings.push(format!(
            "aucun JRE {required} local : repli sur le `java` du PATH \
             (installez Java {required} ou lancez le téléchargement automatique)"
        ));
    }
    JavaResolution {
        path: PathBuf::from("java"),
        major: None,
        source: JavaSource::PathFallback,
        warnings,
    }
}

/// Résolution **complète** historique : tente le téléchargement du JRE
/// officiel quand aucun chemin forcé ni JRE local n'est disponible.
pub async fn ensure_java(
    paths: &LauncherPaths,
    downloader: &Downloader,
    version: &VersionJson,
    settings: &LauncherSettings,
    progress: &dyn Progress,
) -> Result<JavaResolution> {
    ensure_java_with_instance(paths, downloader, version, settings, None, progress).await
}

/// Résolution **complète** avec le chemin Java propre à l'instance.
///
/// Même logique que [`ensure_java`] : si la résolution synchrone retombe sur
/// le `java` du PATH (chemin d'instance absent/invalide, réglages absents ou
/// invalides, aucun JRE local), le JRE officiel est téléchargé puis la
/// résolution est rejouée avec les mêmes priorités. Un échec de
/// téléchargement ne bloque pas le lancement : repli PATH avec avertissement.
pub async fn ensure_java_with_instance(
    paths: &LauncherPaths,
    downloader: &Downloader,
    version: &VersionJson,
    settings: &LauncherSettings,
    instance_java_path: Option<&Path>,
    progress: &dyn Progress,
) -> Result<JavaResolution> {
    let resolution = resolve_java_with_instance(paths, version, settings, instance_java_path);
    if resolution.source != JavaSource::PathFallback {
        return Ok(resolution);
    }
    match ensure_jre(paths, downloader, version, progress).await {
        Ok(Some(_)) => Ok(resolve_java_with_instance(
            paths,
            version,
            settings,
            instance_java_path,
        )),
        Ok(None) => Ok(resolution),
        Err(e) => {
            // Le téléchargement du JRE ne doit jamais bloquer un lancement qui
            // peut marcher avec le `java` du PATH.
            let mut fallback = resolution;
            fallback.warnings.push(format!(
                "téléchargement du JRE impossible ({e}) : repli PATH"
            ));
            Ok(fallback)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name)
    }

    #[test]
    fn cles_de_plateforme() {
        assert_eq!(
            platform_key(&OsEnv::new("linux", "x86_64", None)),
            Some("linux")
        );
        assert_eq!(
            platform_key(&OsEnv::new("linux", "x86", None)),
            Some("linux-i386")
        );
        assert_eq!(
            platform_key(&OsEnv::new("windows", "x86_64", None)),
            Some("windows-x64")
        );
        assert_eq!(
            platform_key(&OsEnv::new("windows", "arm64", None)),
            Some("windows-arm64")
        );
        assert_eq!(
            platform_key(&OsEnv::new("osx", "arm64", None)),
            Some("mac-os-arm64")
        );
        assert_eq!(
            platform_key(&OsEnv::new("osx", "x86_64", None)),
            Some("mac-os")
        );
        assert_eq!(platform_key(&OsEnv::new("linux", "riscv64", None)), None);
    }

    #[test]
    fn composants_par_version() {
        assert_eq!(component_for_major(8), Some("jre-legacy"));
        assert_eq!(component_for_major(17), Some("java-runtime-gamma"));
        assert_eq!(component_for_major(21), Some("java-runtime-delta"));
        assert_eq!(component_for_major(25), Some("java-runtime-epsilon"));
        assert_eq!(component_for_major(99), None);
    }

    #[test]
    fn parsing_versions_java() {
        assert_eq!(
            parse_java_version("openjdk version \"17.0.15\" 2025-04-15"),
            Some(17)
        );
        assert_eq!(
            parse_java_version("java version \"1.8.0_202\"\nJava(TM) SE"),
            Some(8)
        );
        assert_eq!(
            parse_java_version("openjdk version \"21\" 2023-09-19"),
            Some(21)
        );
        assert_eq!(
            parse_java_version("openjdk version \"25.0.1\" 2025-10-21 LTS"),
            Some(25)
        );
        assert_eq!(
            parse_java_version("OpenJDK Runtime Environment (build 17.0.15+6)"),
            None
        );
    }

    #[test]
    fn version_java_reelle_si_presente() {
        // Test « souple » : ne s'exécute que si un java est dans le PATH.
        if std::process::Command::new("java")
            .arg("-version")
            .output()
            .is_ok()
        {
            let major = java_major_version(Path::new("java"));
            assert!(major.is_some_and(|v| v >= 8), "java du PATH illisible");
        }
    }

    #[test]
    fn index_reel_mojang() {
        // Fixture : all.json officiel (13 Kio, sans binaires).
        let text = std::fs::read_to_string(fixture("java-runtime-all.json")).unwrap();
        let index: JavaRuntimeIndex = serde_json::from_str(&text).unwrap();
        assert!(index.contains_key("linux"));
        assert!(index.contains_key("windows-x64"));
        let entry = select_runtime_entry(&index, "linux", "java-runtime-gamma").unwrap();
        assert!(entry
            .manifest
            .url
            .starts_with("https://piston-meta.mojang.com/"));
        assert_eq!(entry.manifest.sha1.len(), 40);
        assert!(entry.version.as_ref().unwrap().name.starts_with("17."));
        assert!(select_runtime_entry(&index, "linux", "inexistant").is_none());
        assert!(select_runtime_entry(&index, "plan9", "java-runtime-gamma").is_none());
    }

    #[test]
    fn plan_jre_verifie_les_chemins() {
        let text = std::fs::read_to_string(fixture("java-runtime-sample.json")).unwrap();
        let manifest: JavaComponentManifest = serde_json::from_str(&text).unwrap();
        let plan = build_jre_plan(Path::new("/jre"), &manifest).unwrap();
        assert_eq!(plan.directories.len(), 2);
        assert_eq!(plan.links.len(), 1);
        assert_eq!(plan.files.len(), 2);
        assert_eq!(plan.executables.len(), 1);
        assert_eq!(
            plan.links[0].0,
            PathBuf::from("/jre/legal/java.base/LICENSE")
        );
        assert_eq!(plan.links[0].1, "../../java.base/LICENSE");
        assert!(plan.executables.contains(&PathBuf::from("/jre/bin/java")));
        for task in &plan.files {
            assert!(task.url.starts_with("https://piston-data.mojang.com/"));
            assert_eq!(task.sha1.as_deref().unwrap().len(), 40);
            assert!(task.size.unwrap() > 0);
        }
        // Toutes les destinations restent sous /jre.
        assert!(plan
            .files
            .iter()
            .all(|t| t.dest.starts_with("/jre") && !t.dest.to_string_lossy().contains("..")));

        // Chemin malveillant rejeté.
        let mut bad = manifest.clone();
        bad.files.insert(
            "../evil".into(),
            JavaFileEntry {
                kind: JavaFileKind::File,
                downloads: Some(JavaFileDownloads {
                    raw: Some(DownloadInfo {
                        sha1: "aa".into(),
                        size: 1,
                        url: "https://example.invalid/x".into(),
                        path: None,
                    }),
                    lzma: None,
                }),
                executable: false,
                target: None,
            },
        );
        assert!(build_jre_plan(Path::new("/jre"), &bad).is_err());
    }

    #[test]
    fn scan_jres_locaux_prefere_exact() {
        let dir = tempfile::tempdir().unwrap();
        let java_dir = dir.path().join("java");
        let mk = |name: &str| {
            let bin = jre_binary(&java_dir.join(name));
            std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
            std::fs::write(&bin, b"#!/bin/sh\n").unwrap();
            bin
        };
        let bin17 = mk("java-runtime-gamma");
        let bin21 = mk("java-runtime-delta");
        let versions = |p: &Path| {
            if p == bin17 {
                Some(17)
            } else if p == bin21 {
                Some(21)
            } else {
                None
            }
        };
        // Exact d'abord.
        assert_eq!(
            scan_local_jres(&java_dir, 17, &versions).as_deref(),
            Some(bin17.as_path())
        );
        // 21 convient pour 17 en repli si le 17 n'existe pas.
        std::fs::remove_file(&bin17).unwrap();
        assert_eq!(
            scan_local_jres(&java_dir, 17, &versions).as_deref(),
            Some(bin21.as_path())
        );
        // Rien pour 25.
        assert!(scan_local_jres(&java_dir, 25, &versions).is_none());
        // Dossier absent.
        assert!(scan_local_jres(&dir.path().join("absent"), 17, &versions).is_none());
    }

    #[test]
    fn resolution_prioritaire() {
        let dir = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::new(dir.path());
        let version: VersionJson = serde_json::from_str(
            r#"{"id":"1.20.1","javaVersion":{"component":"java-runtime-gamma","majorVersion":17}}"#,
        )
        .unwrap();
        let settings = LauncherSettings::default();

        // Aucun candidat : repli PATH avec avertissement.
        let res = resolve_java(&paths, &version, &settings);
        assert_eq!(res.source, JavaSource::PathFallback);
        assert_eq!(res.path, PathBuf::from("java"));
        assert!(res.warnings.iter().any(|w| w.contains("PATH")));

        // Chemin des réglages factice : binaire présent mais pas exécutable :
        // java_major_version renvoie None, la source reste les réglages.
        let fake = dir.path().join("faux-java");
        std::fs::write(&fake, b"pas un binaire").unwrap();
        let settings = LauncherSettings {
            java_path: Some(fake.clone()),
            ..Default::default()
        };
        let res = resolve_java(&paths, &version, &settings);
        assert_eq!(res.source, JavaSource::SettingsPath);
        assert_eq!(res.path, fake);
        assert_eq!(res.major, None);

        // Chemin des réglages introuvable : avertissement puis repli PATH.
        let settings = LauncherSettings {
            java_path: Some(dir.path().join("absent")),
            ..Default::default()
        };
        let res = resolve_java(&paths, &version, &settings);
        assert_eq!(res.source, JavaSource::PathFallback);
        assert!(res.warnings.iter().any(|w| w.contains("introuvable")));
    }

    fn fake_runtime(dir: &Path, version: &str) -> PathBuf {
        let bin = jre_binary(dir);
        std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
        std::fs::write(&bin, b"#!/bin/sh\nexit 0\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        std::fs::write(
            dir.join("release"),
            format!("JAVA_VERSION=\"{version}\"\nIMPLEMENTOR=\"Test\"\nOS_ARCH=\"amd64\"\n"),
        )
        .unwrap();
        bin
    }

    #[test]
    fn chemin_instance_prioritaire_sur_les_reglages() {
        let dir = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::new(dir.path().join("data"));
        let version: VersionJson = serde_json::from_str(
            r#"{"id":"1.20.1","javaVersion":{"component":"java-runtime-gamma","majorVersion":17}}"#,
        )
        .unwrap();
        let runtime = dir.path().join("jre-instance");
        let bin = fake_runtime(&runtime, "17.0.15");
        let settings_bin = dir.path().join("java-reglages");
        std::fs::write(&settings_bin, b"#!/bin/sh\nexit 0\n").unwrap();
        let settings = LauncherSettings {
            java_path: Some(settings_bin),
            ..Default::default()
        };

        // Dossier de JRE d'instance : normalisé vers bin/java et prioritaire.
        let res = resolve_java_with_instance(&paths, &version, &settings, Some(runtime.as_path()));
        assert_eq!(res.source, JavaSource::InstancePath);
        assert_eq!(res.path, std::fs::canonicalize(&bin).unwrap());
        assert_eq!(res.major, Some(17));
        assert!(
            res.warnings.is_empty(),
            "avertissements : {:?}",
            res.warnings
        );

        // Binaire explicite d'instance : accepté tel quel (canonicalisé).
        let res = resolve_java_with_instance(&paths, &version, &settings, Some(&bin));
        assert_eq!(res.source, JavaSource::InstancePath);
        assert_eq!(res.path, std::fs::canonicalize(&bin).unwrap());
        assert_eq!(res.major, Some(17));

        // Sans chemin d'instance, les réglages reprennent la main.
        let res = resolve_java_with_instance(&paths, &version, &settings, None);
        assert_eq!(res.source, JavaSource::SettingsPath);
    }

    #[test]
    fn chemin_instance_invalide_ignore_avec_avertissement() {
        let dir = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::new(dir.path().join("data"));
        let version: VersionJson = serde_json::from_str(
            r#"{"id":"1.20.1","javaVersion":{"component":"java-runtime-gamma","majorVersion":17}}"#,
        )
        .unwrap();
        let settings_bin = dir.path().join("java-reglages");
        std::fs::write(&settings_bin, b"#!/bin/sh\nexit 0\n").unwrap();
        let settings = LauncherSettings {
            java_path: Some(settings_bin.clone()),
            ..Default::default()
        };

        // Chemin inexistant : repli sur les réglages avec avertissement.
        let absent = dir.path().join("absent/bin/java");
        let res = resolve_java_with_instance(&paths, &version, &settings, Some(&absent));
        assert_eq!(res.source, JavaSource::SettingsPath);
        assert_eq!(res.path, settings_bin);
        assert!(
            res.warnings
                .iter()
                .any(|w| w.contains("instance") && w.contains("invalide")),
            "avertissements : {:?}",
            res.warnings
        );

        // Dossier sans bin/java : également ignoré proprement.
        let dossier_vide = dir.path().join("jre-vide");
        std::fs::create_dir_all(&dossier_vide).unwrap();
        let res = resolve_java_with_instance(&paths, &version, &settings, Some(&dossier_vide));
        assert_eq!(res.source, JavaSource::SettingsPath);
        assert!(res.warnings.iter().any(|w| w.contains("instance")));

        // Binaire non exécutable (Unix) : refusé, repli sur les réglages.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let non_exec = dir.path().join("java-non-exec");
            std::fs::write(&non_exec, b"#!/bin/sh\n").unwrap();
            std::fs::set_permissions(&non_exec, std::fs::Permissions::from_mode(0o644)).unwrap();
            let res = resolve_java_with_instance(&paths, &version, &settings, Some(&non_exec));
            assert_eq!(res.source, JavaSource::SettingsPath);
            assert!(res.warnings.iter().any(|w| w.contains("instance")));
        }

        // Sans réglages valides non plus : le repli continue jusqu'au PATH.
        let settings_vides = LauncherSettings {
            java_path: Some(dir.path().join("absent-reglages")),
            ..Default::default()
        };
        let res = resolve_java_with_instance(&paths, &version, &settings_vides, Some(&absent));
        assert_eq!(res.source, JavaSource::PathFallback);
        assert!(res.warnings.iter().any(|w| w.contains("instance")));
        assert!(res.warnings.iter().any(|w| w.contains("réglages")));
    }
}
