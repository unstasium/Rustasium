//! Découverte et sélection des JRE locaux façon Prism Launcher.
//!
//! Ce module lit l'installation d'un Prism Launcher (ou MultiMC compatible)
//! sans réseau ni téléchargement :
//!
//! - `prismlauncher.cfg` (section `[General]`) : `JavaDir` (relatif à la racine
//!   Prism ou absolu, vide ⇒ `java`), `JavaPath` global optionnel, ainsi que
//!   `JavaVersion`, `JavaVendor` et `JavaArchitecture` à titre informatif ;
//! - `instance.cfg` : `JavaPath` d'instance utilisé uniquement lorsque
//!   `OverrideJavaLocation=true` (sémantique Prism) ;
//! - les sous-dossiers **directs** de `JavaDir` (`java-runtime-gamma`,
//!   `jre-legacy`, …), plus `JavaDir` lui-même s'il est directement un JRE.
//!   Le parcours n'est jamais récursif au-delà de ce niveau.
//!
//! Pour chaque candidat, le binaire `bin/java` (`bin/java.exe` sous Windows)
//! doit être un fichier régulier. Les liens symboliques sont suivis via
//! `metadata` : un lien cassé est ignoré et un lien valide vers un fichier
//! régulier est accepté. Sous Unix, le fichier doit porter au moins un bit
//! d'exécution (`0o111`). Les métadonnées (`JAVA_VERSION`, `IMPLEMENTOR`,
//! `OS_ARCH`) sont lues dans le fichier `release` du dossier du runtime, sans
//! exécuter le binaire. Si `release` est absent ou sans version exploitable,
//! la version majeure peut être obtenue en dernier recours par
//! [`jre::java_major_version`] (`java -version`). Les résultats sont
//! dédoublonnés par chemin canonique (absolu à défaut), les candidats issus du
//! dossier `JavaDir` étant prioritaires sur le `JavaPath` global, puis triés
//! par version majeure, version texte puis chemin.
//!
//! La sélection ([`select_java_for_major`]) ne contient aucune table de
//! versions Minecraft : l'appelant fournit la version majeure requise (8 pour
//! ≤ 1.16, 17 pour 1.17–1.20.4, 21 pour 1.20.5–1.21.x, 25 pour les versions
//! récentes par exemple).

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::error::{Error, Result};
use crate::jre::{self, jre_binary};

/// Origine d'un Java détecté dans une installation Prism.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PrismJavaSource {
    /// JRE trouvé dans le dossier `JavaDir` de Prism (`java/<composant>/bin/java`).
    PrismJavaDir,
    /// `JavaPath` global renseigné dans `prismlauncher.cfg`.
    ConfigJavaPath,
    /// `JavaPath` d'une instance (`instance.cfg` avec `OverrideJavaLocation=true`).
    PrismOverride,
}

impl PrismJavaSource {
    /// Libellé court en français pour l'affichage.
    pub fn label(self) -> &'static str {
        match self {
            PrismJavaSource::PrismJavaDir => "dossier Java Prism",
            PrismJavaSource::ConfigJavaPath => "chemin global Prism",
            PrismJavaSource::PrismOverride => "surcharge d'instance",
        }
    }
}

/// Java détecté localement : binaire validé et métadonnées associées.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedJava {
    /// Chemin absolu (canonicalisé si possible) de l'exécutable `bin/java`.
    pub path: PathBuf,
    /// Version majeure (8, 17, 21, 25…), si connue.
    pub major: Option<u32>,
    /// Version texte complète lue dans `release` (ex. `17.0.15`, `1.8.0_202`).
    /// Vaut `None` si seul le repli par exécution a fourni le majeur.
    pub version: Option<String>,
    /// Nom du dossier du runtime (ex. `java-runtime-gamma`, `jre-legacy`).
    pub component: Option<String>,
    /// Origine de la détection.
    pub source: PrismJavaSource,
    /// Éditeur/implémenteur lu dans `IMPLEMENTOR` (ex. `Microsoft`).
    pub implementor: Option<String>,
    /// Architecture lue dans `OS_ARCH` (ex. `amd64`, `aarch64`).
    pub arch: Option<String>,
}

impl DetectedJava {
    /// Valide un binaire Java isolé et construit sa fiche descriptive.
    ///
    /// `path` peut désigner l'exécutable (`.../bin/java`) ou le dossier d'un
    /// JRE (`.../<runtime>`, auquel cas `bin/java` est utilisé). Le fichier
    /// `release` est cherché deux niveaux au-dessus du binaire lorsqu'il est
    /// dans un dossier `bin/` (`.../bin/java` ⇒ `.../release`), sinon dans le
    /// dossier parent du binaire. Si `release` est absent ou ne donne pas de
    /// version majeure, [`jre::java_major_version`] est tenté en dernier
    /// recours (exécution locale de `java -version`, aucun réseau).
    ///
    /// Renvoie `None` si le binaire est absent, n'est pas un fichier régulier,
    /// correspond à un lien symbolique cassé ou, sous Unix, n'est pas
    /// exécutable.
    pub fn resolve_from_path(path: impl AsRef<Path>, source: PrismJavaSource) -> Option<Self> {
        let input = path.as_ref();
        let binary = normalize_binary_input(input);
        if !is_valid_java_binary(&binary) {
            return None;
        }
        let bin_dir = binary.parent()?;
        let in_bin = bin_dir
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.eq_ignore_ascii_case("bin"));
        let home = if in_bin {
            bin_dir.parent().unwrap_or(bin_dir)
        } else {
            bin_dir
        };
        let component = home
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_string);
        detect_java_binary(&binary, home, component, source)
    }
}

/// Contenu utile d'un fichier `release` d'un JRE.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JavaRelease {
    /// `JAVA_VERSION` sans guillemets (ex. `17.0.15`, `1.8.0_202`).
    pub version: Option<String>,
    /// Version majeure déduite de [`JavaRelease::version`].
    pub major: Option<u32>,
    /// `IMPLEMENTOR` (éditeur du JRE).
    pub implementor: Option<String>,
    /// `OS_ARCH` (architecture cible).
    pub arch: Option<String>,
}

/// Configuration Java extraite de `prismlauncher.cfg`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrismJavaConfig {
    /// Dossier des JRE locaux, résolu : relatif à la racine Prism ou absolu ;
    /// vaut `<racine Prism>/java` si `JavaDir` est absent ou vide.
    pub java_dir: PathBuf,
    /// Chemin Java global (`JavaPath`) s'il est renseigné, résolu par rapport
    /// à la racine Prism s'il est relatif. Le fichier n'est pas validé ici.
    pub java_path: Option<PathBuf>,
    /// `JavaVersion` de la configuration (information, non utilisée pour la
    /// détection).
    pub java_version: Option<String>,
    /// `JavaVendor` de la configuration (information).
    pub java_vendor: Option<String>,
    /// `JavaArchitecture` de la configuration (information).
    pub java_architecture: Option<String>,
}

/// Analyse le texte d'un fichier `release` Java sans exécuter de binaire.
///
/// Format attendu : lignes `JAVA_VERSION="17.0.15"` (guillemets facultatifs),
/// `IMPLEMENTOR="Microsoft"`, `OS_ARCH="amd64"`. Un fichier incomplet produit
/// un [`JavaRelease`] dont les champs manquants valent `None` ; une
/// `JAVA_VERSION` non numérique laisse `major` à `None`.
pub fn parse_release(text: &str) -> JavaRelease {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut release = JavaRelease::default();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = unquote(value).trim();
        match key.trim() {
            "JAVA_VERSION" => release.version = non_empty(value),
            "IMPLEMENTOR" => release.implementor = non_empty(value),
            "OS_ARCH" => release.arch = non_empty(value),
            _ => {}
        }
    }
    release.major = release
        .version
        .as_deref()
        .and_then(jre::major_from_version_string);
    release
}

/// Lit `<jre_dir>/release` s'il est présent et lisible.
///
/// N'exécute jamais le binaire. Un fichier présent mais incomplet renvoie
/// `Some(JavaRelease)` avec les champs manquants à `None` ; un fichier absent
/// ou illisible renvoie `None`.
pub fn read_release(jre_dir: &Path) -> Option<JavaRelease> {
    let path = jre_dir.join("release");
    let bytes = std::fs::read(&path).ok()?;
    Some(parse_release(&String::from_utf8_lossy(&bytes)))
}

/// Lit `prismlauncher.cfg` et en extrait la configuration Java.
///
/// Le fichier est un INI simple ; seuls les clés de la section `[General]`
/// (ou situées avant toute section) sont prises en compte. Un fichier absent
/// n'est pas une erreur : les valeurs par défaut sont renvoyées (`JavaDir`
/// vide ⇒ `<prism_root>/java`, pas de `JavaPath` global).
///
/// `JavaDir` et `JavaPath` relatifs sont résolus par rapport à `prism_root` ;
/// les chemins absolus sont conservés tels quels. Les guillemets englobants
/// éventuels sont retirés. Une erreur d'E/S autre qu'un fichier absent est
/// propagée.
pub fn parse_prism_java_config(prism_root: &Path) -> Result<PrismJavaConfig> {
    let cfg_path = prism_root.join("prismlauncher.cfg");
    let bytes = match std::fs::read(&cfg_path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(err) => return Err(Error::io(&cfg_path, err)),
    };
    let text = String::from_utf8_lossy(&bytes);
    let entries = parse_ini_general(&text);
    let lookup = |key: &str| -> Option<String> {
        entries
            .get(key)
            .map(|value| value.trim())
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    };

    let java_dir_raw = lookup("JavaDir").unwrap_or_else(|| "java".to_string());
    let java_dir = resolve_against(prism_root, Path::new(&java_dir_raw));
    let java_path = lookup("JavaPath").map(|raw| resolve_against(prism_root, Path::new(&raw)));

    Ok(PrismJavaConfig {
        java_dir,
        java_path,
        java_version: lookup("JavaVersion"),
        java_vendor: lookup("JavaVendor"),
        java_architecture: lookup("JavaArchitecture"),
    })
}

/// Lit le `JavaPath` d'une instance Prism (`instance.cfg`).
///
/// Renvoie `Some(chemin)` uniquement si `OverrideJavaLocation` vaut `true`
/// (ou `1`, `yes`, `on`, insensible à la casse) **et** que `JavaPath` est non
/// vide. C'est la sémantique de Prism : sans surcharge explicite, l'instance
/// utilise le Java global ou automatique, même si `JavaPath` contient une
/// valeur résiduelle. Un `JavaPath` relatif est résolu par rapport à
/// `instance_dir`.
///
/// Un `instance.cfg` absent renvoie `Ok(None)` ; une erreur de lecture autre
/// qu'un fichier absent est propagée. Ce chemin n'est pas validé ici (voir
/// [`DetectedJava::resolve_from_path`] et [`resolve_instance_java`]).
pub fn read_instance_java_path(instance_dir: &Path) -> Result<Option<PathBuf>> {
    let cfg_path = instance_dir.join("instance.cfg");
    let bytes = match std::fs::read(&cfg_path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(Error::io(&cfg_path, err)),
    };
    let text = String::from_utf8_lossy(&bytes);
    let entries = parse_ini_general(&text);

    let overridden = entries
        .get("OverrideJavaLocation")
        .map(|value| parse_cfg_bool(value))
        .unwrap_or(false);
    if !overridden {
        return Ok(None);
    }
    let Some(raw) = entries
        .get("JavaPath")
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
    else {
        return Ok(None);
    };
    let path = PathBuf::from(raw);
    Ok(Some(resolve_against(instance_dir, &path)))
}

/// Scanne une installation Prism pour lister les JRE locaux exploitables.
///
/// Étapes :
/// 1. lecture de `prismlauncher.cfg` via [`parse_prism_java_config`] ;
/// 2. examen de `JavaDir` lui-même s'il contient directement `bin/java`, puis
///    de ses sous-dossiers **directs uniquement** (jamais de récursion) ;
///    chaque dossier valide est identifié par son nom (`component`), avec les
///    métadonnées de son fichier `release` ;
/// 3. ajout du `JavaPath` global s'il pointe vers un binaire valide (ou un
///    dossier de JRE, normalisé en `bin/java`), avec la source
///    [`PrismJavaSource::ConfigJavaPath`] ;
/// 4. dédoublonnage par chemin canonique : le premier détecté l'emporte (les
///    entrées de `JavaDir`, parcourues par nom trié, priment sur le
///    `JavaPath` global) ;
/// 5. tri croissant par version majeure (les majeurs inconnus en dernier),
///    puis version texte comparable numériquement (`17.0.9` < `17.0.15`),
///    puis chemin.
///
/// Les dossiers sans binaire valide (binaire absent, lien cassé, fichier non
/// exécutable sous Unix) sont ignorés silencieusement. Un `JavaDir` absent
/// n'est pas une erreur : la liste peut être vide ou ne contenir que le
/// `JavaPath` global. Aucun réseau n'est utilisé.
pub fn scan_prism_java(prism_root: &Path) -> Result<Vec<DetectedJava>> {
    let config = parse_prism_java_config(prism_root)?;
    let mut found: Vec<DetectedJava> = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();

    // 1. JavaDir est-il directement un dossier de JRE ?
    let direct_component = config
        .java_dir
        .file_name()
        .and_then(|name| name.to_str())
        .map(str::to_string);
    insert_unique(
        &mut found,
        &mut seen,
        scan_runtime_dir(
            &config.java_dir,
            direct_component,
            PrismJavaSource::PrismJavaDir,
        ),
    );

    // 2. Sous-dossiers directs uniquement, triés par nom pour un dédoublonnage
    //    déterministe même si des liens symboliques se recoupent.
    let mut children: Vec<(std::ffi::OsString, PathBuf)> = Vec::new();
    match std::fs::read_dir(&config.java_dir) {
        Ok(entries) => {
            for entry in entries.flatten() {
                let path = entry.path();
                let Ok(meta) = std::fs::metadata(&path) else {
                    continue;
                };
                if !meta.is_dir() {
                    continue;
                }
                children.push((entry.file_name(), path));
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(Error::io(&config.java_dir, err)),
    }
    children.sort_by(|a, b| a.0.cmp(&b.0));
    for (name, path) in children {
        let component = Some(name.to_string_lossy().into_owned());
        insert_unique(
            &mut found,
            &mut seen,
            scan_runtime_dir(&path, component, PrismJavaSource::PrismJavaDir),
        );
    }

    // 3. JavaPath global de prismlauncher.cfg.
    if let Some(path) = &config.java_path {
        let binary = normalize_binary_input(path);
        insert_unique(
            &mut found,
            &mut seen,
            DetectedJava::resolve_from_path(&binary, PrismJavaSource::ConfigJavaPath),
        );
    }

    // 4. Tri déterministe.
    found.sort_by(compare_detected);
    Ok(found)
}

/// Choisit le meilleur Java pour une version majeure requise.
///
/// Politique (sans table de versions Minecraft : `required_major` est fourni
/// par l'appelant) :
/// 1. un candidat de majeur **exactement** égal à `required_major` est
///    privilégié ;
/// 2. sinon, le candidat de plus **petit majeur supérieur** (requis 17 avec
///    21 et 25 disponibles ⇒ 21) ;
/// 3. sinon (tous inférieurs), le candidat de **plus haut majeur** disponible
///    (requis 17 avec 8 et 16 ⇒ 16) ;
/// 4. à majeur égal, la version texte la plus récente l'emporte (comparaison
///    numérique : `17.0.15` > `17.0.9`), puis le plus petit chemin canonique
///    pour départager de façon déterministe.
///
/// Les candidats dont le majeur est inconnu (`None`) sont ignorés ; si aucun
/// majeur n'est connu, la fonction renvoie `None`. Elle est indépendante de
/// l'ordre d'entrée.
pub fn select_java_for_major(jres: &[DetectedJava], required_major: u32) -> Option<&DetectedJava> {
    if let Some(best) = best_of_major(
        jres.iter()
            .filter(|java| java.major == Some(required_major)),
    ) {
        return Some(best);
    }
    let higher = jres
        .iter()
        .filter_map(|java| java.major)
        .filter(|major| *major > required_major)
        .min();
    if let Some(major) = higher {
        return best_of_major(jres.iter().filter(|java| java.major == Some(major)));
    }
    let lower = jres
        .iter()
        .filter_map(|java| java.major)
        .filter(|major| *major < required_major)
        .max();
    if let Some(major) = lower {
        return best_of_major(jres.iter().filter(|java| java.major == Some(major)));
    }
    None
}

/// Résout le Java d'une instance Prism sans téléchargement ni réseau.
///
/// Le `JavaPath` de l'instance (si `OverrideJavaLocation=true`, voir
/// [`read_instance_java_path`]) est prioritaire s'il pointe vers un binaire
/// valide, **quelle que soit sa version majeure** : Prism respecte la
/// surcharge explicite de l'instance, l'appelant pouvant avertir en cas
/// d'incompatibilité. Si l'instance ne surcharge rien, si la surcharge est
/// invalide ou si `instance.cfg` est absent, la fonction retombe sur
/// [`scan_prism_java`] puis [`select_java_for_major`] avec `required_major`.
///
/// Renvoie `Ok(None)` si aucun Java exploitable n'est trouvé. Ne télécharge
/// jamais de JRE et n'accède pas au réseau.
pub fn resolve_instance_java(
    prism_root: &Path,
    instance_dir: &Path,
    required_major: u32,
) -> Result<Option<DetectedJava>> {
    if let Some(path) = read_instance_java_path(instance_dir)? {
        if let Some(java) = DetectedJava::resolve_from_path(&path, PrismJavaSource::PrismOverride) {
            return Ok(Some(java));
        }
    }
    let jres = scan_prism_java(prism_root)?;
    Ok(select_java_for_major(&jres, required_major).cloned())
}

/// Vérifie qu'un chemin désigne un binaire Java utilisable.
///
/// `std::fs::metadata` suit les liens symboliques (un lien cassé échoue donc),
/// exige un fichier régulier et, sous Unix, au moins un bit d'exécution.
fn is_valid_java_binary(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o111 == 0 {
            return false;
        }
    }
    true
}

/// Convertit un dossier de JRE en `bin/java` ; laisse un chemin de fichier tel quel.
fn normalize_binary_input(path: &Path) -> PathBuf {
    if std::fs::metadata(path)
        .map(|meta| meta.is_dir())
        .unwrap_or(false)
    {
        jre_binary(path)
    } else {
        path.to_path_buf()
    }
}

/// Canonicalise un chemin si possible, sinon le rend absolu.
fn canonical_or_absolute(path: &Path) -> PathBuf {
    if let Ok(canonical) = std::fs::canonicalize(path) {
        return canonical;
    }
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    }
}

/// Construit une fiche [`DetectedJava`] pour un binaire déjà localisé dans `home`.
fn detect_java_binary(
    binary: &Path,
    home: &Path,
    component: Option<String>,
    source: PrismJavaSource,
) -> Option<DetectedJava> {
    if !is_valid_java_binary(binary) {
        return None;
    }
    let canonical = canonical_or_absolute(binary);
    let release = read_release(home);
    let version = release.as_ref().and_then(|r| r.version.clone());
    let implementor = release.as_ref().and_then(|r| r.implementor.clone());
    let arch = release.as_ref().and_then(|r| r.arch.clone());
    let mut major = release.as_ref().and_then(|r| r.major);
    if major.is_none() {
        // Repli optionnel : exécution locale uniquement, jamais de réseau.
        major = jre::java_major_version(binary);
    }
    Some(DetectedJava {
        path: canonical,
        major,
        version,
        component,
        source,
        implementor,
        arch,
    })
}

/// Détecte le runtime d'un dossier donné (`<dir>/bin/java` + `<dir>/release`).
fn scan_runtime_dir(
    dir: &Path,
    component: Option<String>,
    source: PrismJavaSource,
) -> Option<DetectedJava> {
    let binary = jre_binary(dir);
    detect_java_binary(&binary, dir, component, source)
}

/// Insère un candidat s'il n'a pas déjà été vu (clé : chemin canonique).
fn insert_unique(
    found: &mut Vec<DetectedJava>,
    seen: &mut HashSet<PathBuf>,
    java: Option<DetectedJava>,
) {
    if let Some(java) = java {
        if seen.insert(java.path.clone()) {
            found.push(java);
        }
    }
}

/// Ordre de tri : majeur (inconnus en dernier), version texte, chemin.
fn compare_detected(a: &DetectedJava, b: &DetectedJava) -> Ordering {
    (a.major.is_none(), a.major)
        .cmp(&(b.major.is_none(), b.major))
        .then_with(|| compare_version_strings(a.version.as_deref(), b.version.as_deref()))
        .then_with(|| a.path.cmp(&b.path))
}

/// Compare deux versions textes de façon numérique (`17.0.9` < `17.0.15`).
fn compare_version_strings(a: Option<&str>, b: Option<&str>) -> Ordering {
    match (a, b) {
        (Some(x), Some(y)) => compare_version_tokens(x, y),
        (None, Some(_)) => Ordering::Less,
        (Some(_), None) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

fn compare_version_tokens(a: &str, b: &str) -> Ordering {
    let mut parts_a = a.split(['.', '_', '+', '-']);
    let mut parts_b = b.split(['.', '_', '+', '-']);
    loop {
        match (parts_a.next(), parts_b.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) => {
                let ord = match (x.parse::<u64>(), y.parse::<u64>()) {
                    (Ok(nx), Ok(ny)) => nx.cmp(&ny),
                    _ => x.cmp(y),
                };
                if ord != Ordering::Equal {
                    return ord;
                }
            }
        }
    }
}

/// Préfère la version la plus récente, puis le plus petit chemin.
fn is_preferred(candidate: &DetectedJava, current: &DetectedJava) -> bool {
    match compare_version_strings(candidate.version.as_deref(), current.version.as_deref()) {
        Ordering::Greater => true,
        Ordering::Less => false,
        Ordering::Equal => candidate.path < current.path,
    }
}

fn best_of_major<'a>(
    mut candidates: impl Iterator<Item = &'a DetectedJava>,
) -> Option<&'a DetectedJava> {
    let mut best: Option<&'a DetectedJava> = None;
    for candidate in &mut candidates {
        match best {
            None => best = Some(candidate),
            Some(current) if is_preferred(candidate, current) => best = Some(candidate),
            Some(_) => {}
        }
    }
    best
}

/// Résout un chemin relatif par rapport à `base`, conserve un chemin absolu.
fn resolve_against(base: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        base.join(path)
    }
}

/// Retire une paire de guillemets doubles englobants éventuelle.
fn unquote(raw: &str) -> &str {
    let raw = raw.trim();
    if raw.len() >= 2 && raw.starts_with('"') && raw.ends_with('"') {
        &raw[1..raw.len() - 1]
    } else {
        raw
    }
}

fn non_empty(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// INI simple : clés avant toute section ou dans `[General]` uniquement.
fn parse_ini_general(text: &str) -> HashMap<String, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut map = HashMap::new();
    let mut in_general = true;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if line.starts_with('[') {
            let section = line
                .trim_start_matches('[')
                .split(']')
                .next()
                .unwrap_or("")
                .trim();
            in_general = section.eq_ignore_ascii_case("General");
            continue;
        }
        if !in_general {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            let key = key.trim();
            if !key.is_empty() {
                map.insert(key.to_string(), unquote(value).trim().to_string());
            }
        }
    }
    map
}

fn parse_cfg_bool(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "true" | "1" | "yes" | "on"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write_bin(path: &Path, executable: bool) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, b"#!/bin/sh\nexit 0\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = if executable { 0o755 } else { 0o644 };
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        }
        #[cfg(not(unix))]
        let _ = executable;
    }

    fn release_text(version: &str, implementor: &str, arch: &str) -> String {
        format!("JAVA_VERSION=\"{version}\"\nIMPLEMENTOR=\"{implementor}\"\nOS_ARCH=\"{arch}\"\n")
    }

    fn fake_runtime(base: &Path, name: &str, release: &str) -> PathBuf {
        let dir = base.join(name);
        write_bin(&jre_binary(&dir), true);
        fs::write(dir.join("release"), release).unwrap();
        dir
    }

    fn detected(path: &str, major: Option<u32>, version: Option<&str>) -> DetectedJava {
        DetectedJava {
            path: PathBuf::from(path),
            major,
            version: version.map(str::to_string),
            component: None,
            source: PrismJavaSource::PrismJavaDir,
            implementor: None,
            arch: None,
        }
    }

    #[test]
    fn release_versions_courantes() {
        for (version, expected) in [
            ("1.8.0_202", 8),
            ("17.0.15", 17),
            ("21.0.7", 21),
            ("25.0.1", 25),
        ] {
            let release = parse_release(&release_text(version, "Microsoft", "amd64"));
            assert_eq!(release.version.as_deref(), Some(version));
            assert_eq!(release.major, Some(expected));
            assert_eq!(release.implementor.as_deref(), Some("Microsoft"));
            assert_eq!(release.arch.as_deref(), Some("amd64"));
        }
    }

    #[test]
    fn release_incomplet_et_sans_guillemets() {
        let incomplet = parse_release("IMPLEMENTOR=\"Eclipse Adoptium\"\nOS_ARCH=\"aarch64\"\n");
        assert_eq!(incomplet.version, None);
        assert_eq!(incomplet.major, None);
        assert_eq!(incomplet.implementor.as_deref(), Some("Eclipse Adoptium"));
        assert_eq!(incomplet.arch.as_deref(), Some("aarch64"));

        let sans_guillemets = parse_release("JAVA_VERSION=17.0.15\r\nOS_ARCH=amd64\r\n");
        assert_eq!(sans_guillemets.version.as_deref(), Some("17.0.15"));
        assert_eq!(sans_guillemets.major, Some(17));
        assert_eq!(sans_guillemets.arch.as_deref(), Some("amd64"));

        assert_eq!(
            parse_release("JAVA_VERSION=\"\"\nIMPLEMENTOR=\n"),
            JavaRelease::default()
        );

        let inconnu = parse_release("JAVA_VERSION=\"sans-numero\"\n");
        assert_eq!(inconnu.version.as_deref(), Some("sans-numero"));
        assert_eq!(inconnu.major, None);
    }

    #[test]
    fn parse_config_prism_defauts_et_variantes() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();

        // Fichier absent : défauts.
        let defaut = parse_prism_java_config(root).unwrap();
        assert_eq!(defaut.java_dir, root.join("java"));
        assert_eq!(defaut.java_path, None);
        assert_eq!(defaut.java_version, None);
        assert_eq!(defaut.java_vendor, None);
        assert_eq!(defaut.java_architecture, None);

        // Relatif, section [General], BOM, guillemets, section ignorée.
        fs::write(
            root.join("prismlauncher.cfg"),
            "\u{feff}[General]\n\
             JavaDir=\"java-perso\"\n\
             JavaPath=jre/bin/java\n\
             JavaVersion=21.0.7\n\
             JavaVendor=Microsoft\n\
             JavaArchitecture=64\n\
             [Autre]\n\
             JavaPath=/ignorer\n\
             JavaDir=/ignorer\n",
        )
        .unwrap();
        let cfg = parse_prism_java_config(root).unwrap();
        assert_eq!(cfg.java_dir, root.join("java-perso"));
        assert_eq!(cfg.java_path, Some(root.join("jre/bin/java")));
        assert_eq!(cfg.java_version.as_deref(), Some("21.0.7"));
        assert_eq!(cfg.java_vendor.as_deref(), Some("Microsoft"));
        assert_eq!(cfg.java_architecture.as_deref(), Some("64"));

        // JavaDir absolu + JavaPath vide.
        let absolu = tmp.path().join("autre-java");
        fs::write(
            root.join("prismlauncher.cfg"),
            format!("[General]\nJavaDir={}\nJavaPath=\n", absolu.display()),
        )
        .unwrap();
        let cfg = parse_prism_java_config(root).unwrap();
        assert_eq!(cfg.java_dir, absolu);
        assert_eq!(cfg.java_path, None);

        // JavaDir vide : repli sur <racine>/java.
        fs::write(
            root.join("prismlauncher.cfg"),
            "[General]\nJavaDir=\nJavaPath=\n",
        )
        .unwrap();
        let cfg = parse_prism_java_config(root).unwrap();
        assert_eq!(cfg.java_dir, root.join("java"));
        assert_eq!(cfg.java_path, None);
    }

    #[test]
    fn chemin_java_dinstance_selon_override() {
        let tmp = tempfile::tempdir().unwrap();
        let inst = tmp.path().join("inst");
        fs::create_dir_all(&inst).unwrap();

        // Sans instance.cfg.
        assert_eq!(read_instance_java_path(&inst).unwrap(), None);

        let java = tmp.path().join("jre/bin/java");
        let ecrire = |contenu: String| fs::write(inst.join("instance.cfg"), contenu).unwrap();

        // OverrideJavaLocation=false => ignoré.
        ecrire(format!(
            "OverrideJavaLocation=false\nJavaPath={}\n",
            java.display()
        ));
        assert_eq!(read_instance_java_path(&inst).unwrap(), None);

        // OverrideJavaLocation absent => ignoré.
        ecrire(format!("JavaPath={}\n", java.display()));
        assert_eq!(read_instance_java_path(&inst).unwrap(), None);

        // OverrideJavaLocation=true => chemin (guillemets retirés).
        ecrire(format!(
            "JavaPath=\"{}\"\nOverrideJavaLocation=true\nJavaVersion=21.0.7\n",
            java.display()
        ));
        assert_eq!(read_instance_java_path(&inst).unwrap(), Some(java.clone()));

        // Chemin relatif résolu par rapport au dossier d'instance.
        ecrire("JavaPath=java/bin/java\nOverrideJavaLocation=true\n".to_string());
        assert_eq!(
            read_instance_java_path(&inst).unwrap(),
            Some(inst.join("java/bin/java"))
        );

        // Override true mais JavaPath vide => None.
        ecrire("JavaPath=\nOverrideJavaLocation=true\n".to_string());
        assert_eq!(read_instance_java_path(&inst).unwrap(), None);
    }

    #[test]
    fn resolution_binaire_isole_et_dossier() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let runtime = fake_runtime(
            root,
            "java-runtime-gamma",
            &release_text("17.0.15", "Microsoft", "amd64"),
        );
        let bin = jre_binary(&runtime);

        let java = DetectedJava::resolve_from_path(&bin, PrismJavaSource::PrismJavaDir).unwrap();
        assert_eq!(java.major, Some(17));
        assert_eq!(java.version.as_deref(), Some("17.0.15"));
        assert_eq!(java.component.as_deref(), Some("java-runtime-gamma"));
        assert_eq!(java.source, PrismJavaSource::PrismJavaDir);
        assert_eq!(java.implementor.as_deref(), Some("Microsoft"));
        assert_eq!(java.arch.as_deref(), Some("amd64"));
        assert_eq!(java.path, fs::canonicalize(&bin).unwrap());

        // Un dossier de runtime est accepté et normalisé vers bin/java.
        let par_dossier =
            DetectedJava::resolve_from_path(&runtime, PrismJavaSource::ConfigJavaPath).unwrap();
        assert_eq!(par_dossier.path, java.path);
        assert_eq!(par_dossier.major, Some(17));
        assert_eq!(par_dossier.source, PrismJavaSource::ConfigJavaPath);

        // Chemin inexistant refusé.
        assert!(DetectedJava::resolve_from_path(
            root.join("absent/bin/java"),
            PrismJavaSource::PrismJavaDir
        )
        .is_none());
    }

    #[cfg(unix)]
    #[test]
    fn sans_release_repli_sur_execution_locale() {
        let tmp = tempfile::tempdir().unwrap();
        let runtime = tmp.path().join("runtime-sonde");
        let bin = jre_binary(&runtime);
        fs::create_dir_all(bin.parent().unwrap()).unwrap();
        fs::write(
            &bin,
            b"#!/bin/sh\necho 'openjdk version \"21.0.7\" 2025-01-01' >&2\n",
        )
        .unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let java = DetectedJava::resolve_from_path(&bin, PrismJavaSource::PrismJavaDir).unwrap();
        assert_eq!(java.major, Some(21));
        assert_eq!(java.version, None);
        assert_eq!(java.component.as_deref(), Some("runtime-sonde"));
    }

    #[cfg(unix)]
    #[test]
    fn binaire_non_executable_refuse() {
        let tmp = tempfile::tempdir().unwrap();
        let runtime = fake_runtime(
            tmp.path(),
            "runtime-non-exec",
            &release_text("17.0.15", "Microsoft", "amd64"),
        );
        let bin = jre_binary(&runtime);
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&bin, fs::Permissions::from_mode(0o644)).unwrap();
        }
        assert!(DetectedJava::resolve_from_path(&bin, PrismJavaSource::PrismJavaDir).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn liens_symboliques_suivis_et_casses_refuses() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let shared = root.join("shared-java");
        write_bin(&shared, true);

        // bin/java -> lien valide vers un binaire réel ; release lu dans le runtime.
        let runtime = root.join("runtime-lien");
        fs::create_dir_all(runtime.join("bin")).unwrap();
        std::os::unix::fs::symlink(&shared, runtime.join("bin/java")).unwrap();
        fs::write(
            runtime.join("release"),
            release_text("17.0.15", "Microsoft", "amd64"),
        )
        .unwrap();
        let java = DetectedJava::resolve_from_path(
            runtime.join("bin/java"),
            PrismJavaSource::PrismJavaDir,
        )
        .unwrap();
        assert_eq!(java.major, Some(17));
        assert_eq!(java.component.as_deref(), Some("runtime-lien"));
        assert_eq!(java.path, fs::canonicalize(&shared).unwrap());

        // Lien cassé refusé.
        let casse = root.join("runtime-casse");
        fs::create_dir_all(casse.join("bin")).unwrap();
        std::os::unix::fs::symlink(root.join("absent"), casse.join("bin/java")).unwrap();
        assert!(DetectedJava::resolve_from_path(
            casse.join("bin/java"),
            PrismJavaSource::PrismJavaDir
        )
        .is_none());
    }

    #[test]
    fn selection_exacte_au_dessus_plus_haut_aucun() {
        let jres = vec![
            detected("/jre/8", Some(8), Some("1.8.0_202")),
            detected("/jre/17-a", Some(17), Some("17.0.9")),
            detected("/jre/17-b", Some(17), Some("17.0.15")),
            detected("/jre/21", Some(21), Some("21.0.7")),
            detected("/jre/25", Some(25), Some("25.0.1")),
        ];
        // Exact + version la plus récente.
        assert_eq!(
            select_java_for_major(&jres, 17).unwrap().path,
            PathBuf::from("/jre/17-b")
        );
        assert_eq!(
            select_java_for_major(&jres, 21).unwrap().path,
            PathBuf::from("/jre/21")
        );

        // Au-dessus : plus petit majeur supérieur.
        let sans17: Vec<_> = jres
            .iter()
            .filter(|java| java.major != Some(17))
            .cloned()
            .collect();
        assert_eq!(select_java_for_major(&sans17, 17).unwrap().major, Some(21));

        // Plus haut disponible si tous inférieurs.
        assert_eq!(select_java_for_major(&sans17, 99).unwrap().major, Some(25));
        let bas = vec![
            detected("/b/8", Some(8), Some("1.8.0_202")),
            detected("/b/16", Some(16), Some("16")),
        ];
        assert_eq!(select_java_for_major(&bas, 17).unwrap().major, Some(16));

        // Vide.
        assert!(select_java_for_major(&[], 17).is_none());

        // Majeurs inconnus ignorés.
        let inconnus = vec![detected("/x/inconnu", None, None)];
        assert!(select_java_for_major(&inconnus, 17).is_none());
        let mixte = vec![
            detected("/x/inconnu", None, None),
            detected("/x/8", Some(8), Some("1.8.0_202")),
        ];
        assert_eq!(select_java_for_major(&mixte, 17).unwrap().major, Some(8));

        // Égalité de version : plus petit chemin.
        let egal = vec![
            detected("/b/17", Some(17), Some("17.0.15")),
            detected("/a/17", Some(17), Some("17.0.15")),
        ];
        assert_eq!(
            select_java_for_major(&egal, 17).unwrap().path,
            PathBuf::from("/a/17")
        );
    }
}
