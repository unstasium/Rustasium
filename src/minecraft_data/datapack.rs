// minecraft_data/datapack.rs - Découverte, métadonnées et surcharges des
// datapacks 1.20.1.
//
// Ce module sait :
//   - lire un `pack.mcmeta` (format 15 pour 1.20.1, `supported_formats`
//     optionnel, description en composant texte JSON tolérée) ;
//   - découvrir les packs d'un monde dans `<monde>/datapacks/` : dossiers et
//     archives `.zip` (avec ou sans dossier racine dans l'archive) ;
//   - inventorier les namespaces (`data/<namespace>/...`) et les catégories
//     utiles (`dimension`, `dimension_type`, `worldgen`, `recipes`,
//     `loot_tables`, `tags`) ;
//   - relire un fichier JSON namespacé en refusant tout chemin qui sortirait
//     du pack (`..`, absolu, lecteur Windows, séparateurs inversés inclus) ;
//   - appliquer les surcharges d'un monde aux registres en mémoire
//     (`apply_world_datapacks`, ou `apply_world_datapacks_selected` avec une
//     liste `DataPacks.Enabled` explicite de monde natif) : recettes, tables
//     de butin, tags d'items.
//
// Les entrées invalides ne font jamais échouer l'ensemble du scan : elles sont
// collectées dans `DatapackScan::errors` et le pack concerné est ignoré. À
// l'application, chaque fichier fautif est consigné dans le rapport et ignoré.
//
// Découpage volontairement minimal : aucune dépendance nouvelle, aucune
// interaction avec l'UI, le rendu, le monde ou la sauvegarde.

use std::collections::BTreeSet;
use std::fmt;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use serde_json::Value;

/// Format de pack de données de Minecraft 1.20.1.
pub const PACK_FORMAT_1_20_1: i32 = 15;

// ────────────────────────────── Erreurs ─────────────────────────────────────

/// Erreur de découverte / lecture d'un pack. Volontairement simple et
/// clonable : les scans agrègent les erreurs sans les propager.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackError {
    /// Erreur d'entrée/sortie (fichier illisible, permission…).
    Io(String),
    /// `pack.mcmeta` ou fichier JSON syntaxiquement invalide.
    InvalidJson(String),
    /// `pack.mcmeta` absent.
    MissingPackMeta,
    /// Chemin relatif refusé (traversée, absolu, namespace invalide…).
    InvalidPath(String),
    /// Archive ZIP illisible.
    InvalidArchive(String),
    /// Fichier demandé absent du pack.
    NotFound(String),
}

impl fmt::Display for PackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PackError::Io(e) => write!(f, "erreur d'E/S : {e}"),
            PackError::InvalidJson(e) => write!(f, "JSON invalide : {e}"),
            PackError::MissingPackMeta => write!(f, "pack.mcmeta manquant"),
            PackError::InvalidPath(p) => write!(f, "chemin refusé : {p}"),
            PackError::InvalidArchive(e) => write!(f, "archive illisible : {e}"),
            PackError::NotFound(p) => write!(f, "fichier absent du pack : {p}"),
        }
    }
}

impl std::error::Error for PackError {}

/// Problème rencontré pour une entrée de `datapacks/` ou `resourcepacks/`.
/// Le pack fautif est ignoré, les autres restent découverts.
#[derive(Debug, Clone)]
pub struct PackIssue {
    /// Nom du dossier ou du fichier `.zip`.
    pub name: String,
    /// Chemin complet de la source fautive.
    pub path: PathBuf,
    /// Cause précise.
    pub error: PackError,
}

impl fmt::Display for PackIssue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} ({}) : {}",
            self.name,
            self.path.display(),
            self.error
        )
    }
}

// ────────────────────────────── pack.mcmeta ─────────────────────────────────

/// Contenu utile de `pack.mcmeta`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackMeta {
    /// `pack.pack_format` (15 pour 1.20.1).
    pub pack_format: i32,
    /// Description déjà aplatie en texte (composant JSON toléré).
    pub description: String,
    /// `pack.supported_formats` éventuel, intervalle **inclusif**.
    ///
    /// Accepte les trois formes vanilla : `[min, max]`, un entier unique ou
    /// `{ "min_inclusive": …, "max_inclusive": … }`. Une valeur malformée est
    /// ignorée (les packs ne doivent pas faire paniquer le scan).
    pub supported_formats: Option<(i32, i32)>,
}

impl PackMeta {
    /// Analyse le texte d'un `pack.mcmeta`.
    pub fn parse(text: &str) -> Result<Self, PackError> {
        let root: Value = serde_json::from_str(text)
            .map_err(|e| PackError::InvalidJson(format!("pack.mcmeta : {e}")))?;
        let pack = root
            .get("pack")
            .ok_or_else(|| PackError::InvalidJson("pack.mcmeta : champ `pack` manquant".into()))?;
        let raw_format = pack
            .get("pack_format")
            .and_then(Value::as_i64)
            .ok_or_else(|| {
                PackError::InvalidJson("pack.mcmeta : `pack.pack_format` manquant".into())
            })?;
        let pack_format = i32::try_from(raw_format).map_err(|_| {
            PackError::InvalidJson(format!(
                "pack.mcmeta : pack_format hors bornes ({raw_format})"
            ))
        })?;
        let description = pack
            .get("description")
            .map(component_text)
            .unwrap_or_default();
        let supported_formats = pack
            .get("supported_formats")
            .and_then(parse_supported_formats);
        Ok(Self {
            pack_format,
            description,
            supported_formats,
        })
    }

    /// Lit et analyse `<path>/pack.mcmeta`.
    pub fn load(dir: &Path) -> Result<Self, PackError> {
        let path = dir.join("pack.mcmeta");
        let text = fs::read_to_string(&path).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                PackError::MissingPackMeta
            } else {
                PackError::Io(format!("{} : {e}", path.display()))
            }
        })?;
        Self::parse(&text)
    }

    /// Intervalle de formats revendiqué (inclusif).
    pub fn effective_range(&self) -> (i32, i32) {
        self.supported_formats
            .unwrap_or((self.pack_format, self.pack_format))
    }

    /// Vrai si ce pack déclare supporter `format`.
    pub fn supports_pack_format(&self, format: i32) -> bool {
        let (min, max) = self.effective_range();
        min <= format && format <= max
    }

    /// Compatibilité avec les packs de données / ressources 1.20.1.
    pub fn is_compatible_1_20_1(&self) -> bool {
        self.supports_pack_format(PACK_FORMAT_1_20_1)
    }
}

/// Aplatit un composant texte JSON en chaîne lisible. Les clés inconnues sont
/// ignorées ; les tableaux et `extra` sont concaténés dans l'ordre.
fn component_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts.iter().map(component_text).collect(),
        Value::Object(obj) => {
            let mut out = String::new();
            if let Some(text) = obj.get("text") {
                out.push_str(&component_text(text));
            } else if let Some(key) = obj.get("translate") {
                out.push_str(&component_text(key));
            }
            if let Some(extra) = obj.get("extra") {
                out.push_str(&component_text(extra));
            }
            out
        }
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn json_i32(value: &Value) -> Option<i32> {
    value.as_i64().and_then(|n| i32::try_from(n).ok())
}

fn parse_supported_formats(value: &Value) -> Option<(i32, i32)> {
    match value {
        Value::Array(items) if items.len() >= 2 => {
            Some((json_i32(items.first()?)?, json_i32(items.get(1)?)?))
        }
        Value::Number(_) => {
            let n = json_i32(value)?;
            Some((n, n))
        }
        Value::Object(obj) => {
            let min = json_i32(obj.get("min_inclusive")?)?;
            let max = json_i32(obj.get("max_inclusive")?)?;
            Some((min, max))
        }
        _ => None,
    }
}

// ───────────────────────── Chemins & sources ────────────────────────────────

/// Origine d'un pack : dossier simple ou archive ZIP (avec son éventuel
/// dossier racine interne, ex. `MyPack/`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackSource {
    Folder,
    /// Préfixe interne de l'archive, avec son `/` final (vide si le pack est
    /// à la racine du ZIP).
    Zip {
        prefix: String,
    },
}

impl PackSource {
    pub fn is_zip(&self) -> bool {
        matches!(self, PackSource::Zip { .. })
    }

    pub fn zip_prefix(&self) -> Option<&str> {
        match self {
            PackSource::Zip { prefix } => Some(prefix.as_str()),
            PackSource::Folder => None,
        }
    }
}

/// Vrai si `path` est un chemin relatif sûr, utilisable dans un pack :
/// pas absolu, pas de lecteur Windows, aucun segment vide/`.`/`..`.
/// Les `\` sont traités comme des `/` (archives créées sous Windows).
pub fn is_safe_relative_path(path: &str) -> bool {
    if path.is_empty() || path.contains('\0') {
        return false;
    }
    let normalized = path.replace('\\', "/");
    if normalized.starts_with('/') {
        return false;
    }
    let bytes = normalized.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return false;
    }
    normalized
        .split('/')
        .all(|segment| !segment.is_empty() && segment != "." && segment != "..")
}

/// Joint `rel` sous `root` uniquement si le chemin relatif est sûr.
pub fn safe_join(root: &Path, rel: &str) -> Option<PathBuf> {
    if !is_safe_relative_path(rel) {
        return None;
    }
    Some(root.join(rel.replace('\\', "/")))
}

/// Un namespace Minecraft : un seul segment `[a-zA-Z0-9_.-]`, ni `.` ni `..`.
pub fn is_valid_namespace(namespace: &str) -> bool {
    !namespace.is_empty()
        && namespace != "."
        && namespace != ".."
        && namespace
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

fn normalize_entry_name(raw: &str) -> String {
    let mut name = raw.replace('\\', "/");
    while let Some(rest) = name.strip_prefix("./") {
        name = rest.to_string();
    }
    name
}

// ────────────────────────────── Datapack ────────────────────────────────────

/// Compteurs de fichiers d'un namespace (ou d'un pack entier).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DatapackCounts {
    pub dimensions: usize,
    pub dimension_types: usize,
    pub worldgen: usize,
    pub recipes: usize,
    pub loot_tables: usize,
    pub tags: usize,
    /// `data/<ns>/predicates/**` (ou `predicate/`).
    pub predicates: usize,
    /// `data/<ns>/item_modifiers/**` (ou `item_modifier/`).
    pub item_modifiers: usize,
}

impl DatapackCounts {
    pub fn total(&self) -> usize {
        self.dimensions
            + self.dimension_types
            + self.worldgen
            + self.recipes
            + self.loot_tables
            + self.tags
            + self.predicates
            + self.item_modifiers
    }
}

/// Métadonnées d'un datapack découvert.
///
/// `root` est le dossier du pack, ou le fichier `.zip` ; `source` indique
/// comment le lire. `files` contient tous les fichiers relatifs au pack
/// (chemins normalisés en `/`, triés), ce qui permet aux chargeurs futurs de
/// travailler sans re-parcourir le système de fichiers.
#[derive(Debug, Clone)]
pub struct Datapack {
    /// Nom du dossier ou du `.zip` sans extension.
    pub name: String,
    /// Dossier du pack ou chemin du `.zip`.
    pub root: PathBuf,
    /// `pack.mcmeta` analysé.
    pub meta: PackMeta,
    /// Namespaces présents sous `data/`, triés.
    pub namespaces: Vec<String>,
    /// Au moins un fichier sous `data/<ns>/worldgen/`.
    pub has_worldgen: bool,
    /// Au moins un fichier sous `data/<ns>/dimension/` ou `dimension_type/`.
    pub has_dimensions: bool,
    /// Origine du pack.
    pub source: PackSource,
    /// Fichiers relatifs au pack, triés.
    pub files: Vec<String>,
}

impl Datapack {
    /// Vrai si le pack est une archive ZIP.
    pub fn is_zip(&self) -> bool {
        self.source.is_zip()
    }

    /// Compatibilité 1.20.1 (format 15, ou intervalle déclaré).
    pub fn is_compatible_1_20_1(&self) -> bool {
        self.meta.is_compatible_1_20_1()
    }

    /// Tous les fichiers de `data/<namespace>/`, relatifs à ce dossier.
    pub fn namespace_files(&self, namespace: &str) -> Vec<String> {
        if !is_valid_namespace(namespace) {
            return Vec::new();
        }
        let prefix = format!("data/{namespace}/");
        self.files
            .iter()
            .filter_map(|path| path.strip_prefix(&prefix))
            .filter(|tail| !tail.is_empty())
            .map(str::to_string)
            .collect()
    }

    /// Fichiers sous `data/<namespace>/<category>/`, relatifs à ce dossier.
    pub fn files_in_namespace_dir(&self, namespace: &str, category: &str) -> Vec<String> {
        if !is_valid_namespace(namespace) || !is_safe_relative_path(category) {
            return Vec::new();
        }
        let prefix = format!("data/{namespace}/{category}/");
        self.files
            .iter()
            .filter_map(|path| path.strip_prefix(&prefix))
            .filter(|tail| !tail.is_empty())
            .map(str::to_string)
            .collect()
    }

    /// Nombre de fichiers sous `data/<namespace>/<category>/`.
    pub fn namespace_file_count(&self, namespace: &str, category: &str) -> usize {
        self.files_in_namespace_dir(namespace, category).len()
    }

    /// `data/<ns>/dimension/**` (relatif à `dimension/`).
    pub fn dimension_files(&self, namespace: &str) -> Vec<String> {
        self.files_in_namespace_dir(namespace, "dimension")
    }

    /// `data/<ns>/dimension_type/**` (relatif à `dimension_type/`).
    pub fn dimension_type_files(&self, namespace: &str) -> Vec<String> {
        self.files_in_namespace_dir(namespace, "dimension_type")
    }

    /// `data/<ns>/worldgen/**` (relatif à `worldgen/`).
    pub fn worldgen_files(&self, namespace: &str) -> Vec<String> {
        self.files_in_namespace_dir(namespace, "worldgen")
    }

    /// `data/<ns>/recipes/**` (relatif à `recipes/`), avec repli sur le
    /// dossier singulier `recipe/` utilisé par les packs récents.
    pub fn recipe_files(&self, namespace: &str) -> Vec<String> {
        files_in_either_dir(self, namespace, "recipes", "recipe")
    }

    /// `data/<ns>/loot_tables/**` (relatif à `loot_tables/`), avec repli sur
    /// `loot_table/`.
    pub fn loot_table_files(&self, namespace: &str) -> Vec<String> {
        files_in_either_dir(self, namespace, "loot_tables", "loot_table")
    }

    /// `data/<ns>/tags/**` (relatif à `tags/`).
    pub fn tag_files(&self, namespace: &str) -> Vec<String> {
        self.files_in_namespace_dir(namespace, "tags")
    }

    /// `data/<ns>/predicates/**` (relatif à `predicates/`), avec repli sur
    /// `predicate/`.
    pub fn predicate_files(&self, namespace: &str) -> Vec<String> {
        files_in_either_dir(self, namespace, "predicates", "predicate")
    }

    /// `data/<ns>/item_modifiers/**` (relatif à `item_modifiers/`), avec repli
    /// sur `item_modifier/`.
    pub fn item_modifier_files(&self, namespace: &str) -> Vec<String> {
        files_in_either_dir(self, namespace, "item_modifiers", "item_modifier")
    }

    /// Compteurs pour un namespace donné.
    pub fn file_counts_for(&self, namespace: &str) -> DatapackCounts {
        DatapackCounts {
            dimensions: self.dimension_files(namespace).len(),
            dimension_types: self.dimension_type_files(namespace).len(),
            worldgen: self.worldgen_files(namespace).len(),
            recipes: self.recipe_files(namespace).len(),
            loot_tables: self.loot_table_files(namespace).len(),
            tags: self.tag_files(namespace).len(),
            predicates: self.predicate_files(namespace).len(),
            item_modifiers: self.item_modifier_files(namespace).len(),
        }
    }

    /// Compteurs cumulés sur tous les namespaces.
    pub fn file_counts(&self) -> DatapackCounts {
        let mut total = DatapackCounts::default();
        for namespace in &self.namespaces {
            let counts = self.file_counts_for(namespace);
            total.dimensions += counts.dimensions;
            total.dimension_types += counts.dimension_types;
            total.worldgen += counts.worldgen;
            total.recipes += counts.recipes;
            total.loot_tables += counts.loot_tables;
            total.tags += counts.tags;
            total.predicates += counts.predicates;
            total.item_modifiers += counts.item_modifiers;
        }
        total
    }

    /// Lit un fichier du pack par chemin relatif (ex.
    /// `data/minecraft/recipes/stick.json`).
    pub fn read_file(&self, rel_path: &str) -> Result<Vec<u8>, PackError> {
        read_pack_file(&self.source, &self.root, rel_path)
    }

    /// Lit un JSON du pack par chemin relatif, avec validation du chemin.
    pub fn read_json_file(&self, rel_path: &str) -> Result<Value, PackError> {
        let bytes = self.read_file(rel_path)?;
        serde_json::from_slice(&bytes)
            .map_err(|e| PackError::InvalidJson(format!("{rel_path} : {e}")))
    }

    /// Lit `data/<namespace>/<path>` en JSON, sans jamais sortir du pack.
    pub fn read_namespaced_json(&self, namespace: &str, path: &str) -> Result<Value, PackError> {
        let rel = namespaced_path(namespace, path)?;
        self.read_json_file(&rel)
    }

    /// Lit `data/<namespace>/<path>` en octets, sans jamais sortir du pack.
    pub fn read_namespaced_file(&self, namespace: &str, path: &str) -> Result<Vec<u8>, PackError> {
        let rel = namespaced_path(namespace, path)?;
        self.read_file(&rel)
    }
}

/// Fichiers de `data/<ns>/<first>/` ou `data/<ns>/<second>/`, fusionnés et
/// triés (dossiers singulier/pluriel selon la version du pack).
fn files_in_either_dir(
    datapack: &Datapack,
    namespace: &str,
    first: &str,
    second: &str,
) -> Vec<String> {
    let mut files = datapack.files_in_namespace_dir(namespace, first);
    files.extend(datapack.files_in_namespace_dir(namespace, second));
    files.sort();
    files.dedup();
    files
}

fn namespaced_path(namespace: &str, path: &str) -> Result<String, PackError> {
    if !is_valid_namespace(namespace) {
        return Err(PackError::InvalidPath(format!(
            "namespace invalide : {namespace:?}"
        )));
    }
    if !is_safe_relative_path(path) {
        return Err(PackError::InvalidPath(path.to_string()));
    }
    Ok(format!("data/{namespace}/{}", path.replace('\\', "/")))
}

/// Résultat d'un scan de `datapacks/`.
#[derive(Debug, Default)]
pub struct DatapackScan {
    /// Packs valides, triés par nom.
    pub packs: Vec<Datapack>,
    /// Entrées ignorées (pack.mcmeta absent/corrompu, ZIP illisible…).
    pub errors: Vec<PackIssue>,
}

/// Découvre `<world_dir>/datapacks/`.
///
/// Un pack est retenu s'il est un dossier ou un `.zip` contenant un
/// `pack.mcmeta` lisible. Les entrées cachées (préfixe `.`) et les fichiers
/// autres que `.zip` sont ignorés sans erreur.
pub fn discover_datapacks(world_dir: impl AsRef<Path>) -> DatapackScan {
    discover_datapacks_in_dir(world_dir.as_ref().join("datapacks"))
}

/// Variante testable : scanne directement le dossier de datapacks fourni.
pub fn discover_datapacks_in_dir(dir: impl AsRef<Path>) -> DatapackScan {
    let dir = dir.as_ref();
    let mut scan = DatapackScan::default();
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return scan,
        Err(e) => {
            scan.errors.push(PackIssue {
                name: dir
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "datapacks".to_string()),
                path: dir.to_path_buf(),
                error: PackError::Io(format!("{} : {e}", dir.display())),
            });
            return scan;
        }
    };

    let mut candidates: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .collect();
    candidates.sort_by_key(|path| {
        path.file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default()
    });

    for path in candidates {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if name.is_empty() || name.starts_with('.') {
            continue;
        }
        let is_zip = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("zip"))
            .unwrap_or(false);
        if !path.is_dir() && !is_zip {
            continue;
        }
        let pack_name = pack_name(&path);
        match build_datapack(pack_name, &path) {
            Ok(pack) => scan.packs.push(pack),
            Err(error) => scan.errors.push(PackIssue {
                name,
                path: path.clone(),
                error,
            }),
        }
    }

    scan.packs.sort_by(|a, b| a.name.cmp(&b.name));
    scan
}

fn pack_name(path: &Path) -> String {
    if path.is_dir() {
        path.file_name()
            .map(|n| n.to_string_lossy().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "pack".to_string())
    } else {
        path.file_stem()
            .map(|n| n.to_string_lossy().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "pack".to_string())
    }
}

fn build_datapack(name: String, path: &Path) -> Result<Datapack, PackError> {
    let scanned = scan_pack(path)?;
    let mut namespace_set = BTreeSet::new();
    let mut has_worldgen = false;
    let mut has_dimensions = false;
    for file in &scanned.files {
        if let Some((namespace, tail)) = data_path_parts(file) {
            if is_valid_namespace(namespace) {
                namespace_set.insert(namespace.to_string());
                if tail.starts_with("worldgen/") {
                    has_worldgen = true;
                }
                if tail.starts_with("dimension/") || tail.starts_with("dimension_type/") {
                    has_dimensions = true;
                }
            }
        }
    }
    Ok(Datapack {
        name,
        root: path.to_path_buf(),
        meta: scanned.meta,
        namespaces: namespace_set.into_iter().collect(),
        has_worldgen,
        has_dimensions,
        source: scanned.source,
        files: scanned.files,
    })
}

/// `data/<ns>/<reste>` → `(ns, reste)`.
pub(crate) fn data_path_parts(path: &str) -> Option<(&str, &str)> {
    let rest = path.strip_prefix("data/")?;
    let (namespace, tail) = rest.split_once('/')?;
    if namespace.is_empty() || tail.is_empty() {
        None
    } else {
        Some((namespace, tail))
    }
}

// ─────────────────────── Scan commun dossier / ZIP ──────────────────────────

pub(crate) struct ScannedPack {
    pub source: PackSource,
    pub files: Vec<String>,
    pub meta: PackMeta,
}

pub(crate) fn scan_pack(path: &Path) -> Result<ScannedPack, PackError> {
    if path.is_dir() {
        scan_folder_pack(path)
    } else {
        scan_zip_pack(path)
    }
}

fn scan_folder_pack(root: &Path) -> Result<ScannedPack, PackError> {
    let meta_path = root.join("pack.mcmeta");
    let text = fs::read_to_string(&meta_path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            PackError::MissingPackMeta
        } else {
            PackError::Io(format!("{} : {e}", meta_path.display()))
        }
    })?;
    let meta = PackMeta::parse(&text)?;
    let mut files = Vec::new();
    walk_folder(root, root, &mut files)?;
    files.sort();
    files.dedup();
    Ok(ScannedPack {
        source: PackSource::Folder,
        files,
        meta,
    })
}

fn walk_folder(root: &Path, dir: &Path, out: &mut Vec<String>) -> Result<(), PackError> {
    let entries =
        fs::read_dir(dir).map_err(|e| PackError::Io(format!("{} : {e}", dir.display())))?;
    for entry in entries {
        let entry = entry.map_err(|e| PackError::Io(format!("{} : {e}", dir.display())))?;
        let file_type = entry
            .file_type()
            .map_err(|e| PackError::Io(format!("{} : {e}", entry.path().display())))?;
        // Ne jamais suivre un lien symbolique : un pack ne doit pas pouvoir
        // exposer un fichier extérieur via un lien.
        if file_type.is_symlink() {
            continue;
        }
        let path = entry.path();
        if file_type.is_dir() {
            walk_folder(root, &path, out)?;
        } else if file_type.is_file() {
            if let Ok(rel) = path.strip_prefix(root) {
                let rel = rel.to_string_lossy().replace('\\', "/");
                if is_safe_relative_path(&rel) {
                    out.push(rel);
                }
            }
        }
    }
    Ok(())
}

fn scan_zip_pack(zip_path: &Path) -> Result<ScannedPack, PackError> {
    let file =
        File::open(zip_path).map_err(|e| PackError::Io(format!("{} : {e}", zip_path.display())))?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| PackError::InvalidArchive(format!("{} : {e}", zip_path.display())))?;

    // Toutes les entrées-fichiers dont le nom normalisé est sûr.
    let mut entries: Vec<(usize, String)> = Vec::new();
    for index in 0..archive.len() {
        let entry = archive
            .by_index(index)
            .map_err(|e| PackError::InvalidArchive(format!("{} : {e}", zip_path.display())))?;
        if entry.is_dir() {
            continue;
        }
        let name = normalize_entry_name(entry.name());
        if !is_safe_relative_path(&name) {
            continue;
        }
        entries.push((index, name));
    }

    // `pack.mcmeta` le moins profond : il définit la racine du pack dans un
    // ZIP qui contient un dossier englobant (cas le plus fréquent).
    let (meta_index, meta_name) = entries
        .iter()
        .filter(|(_, name)| name == "pack.mcmeta" || name.ends_with("/pack.mcmeta"))
        .min_by_key(|(_, name)| name.matches('/').count())
        .map(|(index, name)| (*index, name.clone()))
        .ok_or(PackError::MissingPackMeta)?;

    let prefix = meta_name
        .strip_suffix("pack.mcmeta")
        .unwrap_or("")
        .to_string();

    let mut meta_text = String::new();
    {
        let mut entry = archive
            .by_index(meta_index)
            .map_err(|e| PackError::InvalidArchive(format!("{} : {e}", zip_path.display())))?;
        entry
            .read_to_string(&mut meta_text)
            .map_err(|e| PackError::Io(format!("{}:{} : {e}", zip_path.display(), meta_name)))?;
    }
    let meta = PackMeta::parse(&meta_text)?;

    let mut files: Vec<String> = entries
        .into_iter()
        .filter_map(|(_, name)| {
            name.strip_prefix(&prefix)
                .filter(|tail| !tail.is_empty())
                .map(str::to_string)
        })
        .filter(|tail| is_safe_relative_path(tail))
        .collect();
    files.sort();
    files.dedup();

    Ok(ScannedPack {
        source: PackSource::Zip { prefix },
        files,
        meta,
    })
}

/// Lecture brute d'un fichier d'un pack, avec validation du chemin relatif.
pub(crate) fn read_pack_file(
    source: &PackSource,
    root: &Path,
    rel_path: &str,
) -> Result<Vec<u8>, PackError> {
    if !is_safe_relative_path(rel_path) {
        return Err(PackError::InvalidPath(rel_path.to_string()));
    }
    let rel_path = rel_path.replace('\\', "/");
    match source {
        PackSource::Folder => {
            let path = safe_join(root, &rel_path)
                .ok_or_else(|| PackError::InvalidPath(rel_path.clone()))?;
            fs::read(&path).map_err(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    PackError::NotFound(rel_path)
                } else {
                    PackError::Io(format!("{} : {e}", path.display()))
                }
            })
        }
        PackSource::Zip { prefix } => {
            let wanted = format!("{prefix}{rel_path}");
            let file =
                File::open(root).map_err(|e| PackError::Io(format!("{} : {e}", root.display())))?;
            let mut archive = zip::ZipArchive::new(file)
                .map_err(|e| PackError::InvalidArchive(format!("{} : {e}", root.display())))?;
            for index in 0..archive.len() {
                let mut entry = archive
                    .by_index(index)
                    .map_err(|e| PackError::InvalidArchive(format!("{} : {e}", root.display())))?;
                if entry.is_dir() {
                    continue;
                }
                if normalize_entry_name(entry.name()) != wanted {
                    continue;
                }
                let mut bytes = Vec::with_capacity(entry.size() as usize);
                entry
                    .read_to_end(&mut bytes)
                    .map_err(|e| PackError::Io(format!("{}:{wanted} : {e}", root.display())))?;
                return Ok(bytes);
            }
            Err(PackError::NotFound(rel_path))
        }
    }
}

// ─────────────────── Application des surcharges d'un monde ───────────────────

/// Catégorie d'une surcharge appliquée (ou d'un fichier ignoré).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DatapackApplyKind {
    /// Pack invalide (scan `datapacks/`).
    Pack,
    Recipe,
    LootTable,
    Tag,
}

/// Fichier de datapack ignoré, avec une cause lisible (jamais de panic).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatapackApplyIssue {
    pub pack: String,
    /// Chemin relatif au pack (ou chemin absolu pour un pack invalide).
    pub path: String,
    pub kind: DatapackApplyKind,
    pub error: String,
}

impl fmt::Display for DatapackApplyIssue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{} ({:?}) : {}",
            self.pack, self.path, self.kind, self.error
        )
    }
}

/// Surcharge effectivement appliquée (recette, table, tag).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatapackOverride {
    pub pack: String,
    pub kind: DatapackApplyKind,
    /// Identité normalisée : `stick.json`, `chests/foo`, `mypack:bar`.
    pub id: String,
    /// Vrai si une entrée Vanilla (ou d'un pack précédent) a été remplacée.
    pub replaced: bool,
}

/// Origine de l'ordre d'application des packs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DatapackPriority {
    /// `level.dat` `DataPacks.Enabled` lisible : ordre exact du monde.
    LevelDat,
    /// Pas de `level.dat` exploitable : ordre alphabétique des noms de packs.
    SortedName,
    /// Aucun pack découvert.
    #[default]
    None,
}

/// Résultat de [`apply_world_datapacks`] : priorité, surcharges et erreurs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DatapackApplyReport {
    /// Packs appliqués, du moins prioritaire au plus prioritaire.
    pub packs: Vec<String>,
    /// Packs découverts mais absents de `DataPacks.Enabled` (désactivés).
    pub disabled_packs: Vec<String>,
    pub priority: DatapackPriority,
    pub recipes_applied: usize,
    pub recipes_overridden: usize,
    pub loot_tables_applied: usize,
    pub loot_tables_overridden: usize,
    pub tags_applied: usize,
    pub overrides: Vec<DatapackOverride>,
    pub errors: Vec<DatapackApplyIssue>,
}

impl DatapackApplyReport {
    /// Vrai si au moins une recette, table ou tag a été surchargé.
    pub fn has_overrides(&self) -> bool {
        !self.overrides.is_empty()
    }
}

/// Lit `DataPacks.Enabled` d'un `level.dat` (ou de son repli `level.dat_old`).
/// Renvoie `None` si le fichier est absent/illisible ou si le champ manque.
fn enabled_data_packs(world_dir: &Path) -> Option<Vec<String>> {
    let read = |path: PathBuf| {
        std::fs::read(&path)
            .ok()
            .and_then(|bytes| mc_anvil::nbt::read_gzip(&bytes).ok())
    };
    let root =
        read(world_dir.join("level.dat")).or_else(|| read(world_dir.join("level.dat_old")))?;
    let data = root.tag.get("Data").unwrap_or(&root.tag);
    data.get("DataPacks")?
        .get("Enabled")?
        .as_list()
        .map(|list| {
            list.iter()
                .filter_map(|tag| tag.as_str().map(str::to_string))
                .collect()
        })
}

pub(crate) fn pack_matches_enabled_id(pack: &Datapack, id: &str) -> bool {
    let file_name = pack
        .root
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    id == pack.name
        || id == file_name
        || id == format!("file/{}", pack.name)
        || (!file_name.is_empty() && id == format!("file/{file_name}"))
}

/// Ordonne les packs et écarte ceux désactivés dans `level.dat`.
fn order_packs(
    packs: Vec<Datapack>,
    world_dir: &Path,
) -> (Vec<Datapack>, Vec<String>, DatapackPriority) {
    if packs.is_empty() {
        return (packs, Vec::new(), DatapackPriority::None);
    }
    let Some(enabled) = enabled_data_packs(world_dir) else {
        return (packs, Vec::new(), DatapackPriority::SortedName);
    };
    order_packs_by_ids(packs, &enabled, DatapackPriority::LevelDat)
}

/// Ordonne les packs selon une liste d'identifiants `Enabled` explicite
/// (config `DataPacks.Enabled` d'un monde natif `level.json`).
fn order_packs_by_ids(
    packs: Vec<Datapack>,
    enabled: &[String],
    priority: DatapackPriority,
) -> (Vec<Datapack>, Vec<String>, DatapackPriority) {
    if packs.is_empty() {
        return (packs, Vec::new(), DatapackPriority::None);
    }
    let mut used = vec![false; packs.len()];
    let mut ordered = Vec::with_capacity(packs.len());
    for id in enabled {
        for (index, pack) in packs.iter().enumerate() {
            if !used[index] && pack_matches_enabled_id(pack, id) {
                used[index] = true;
                ordered.push(pack.clone());
            }
        }
    }
    let disabled = packs
        .iter()
        .enumerate()
        .filter(|(index, _)| !used[*index])
        .map(|(_, pack)| pack.name.clone())
        .collect();
    (ordered, disabled, priority)
}

/// Applique les datapacks du monde sur les registres Vanilla **en mémoire**.
///
/// - réinitialise d'abord recettes et tables de butin à leur état Vanilla :
///   charger un autre monde efface donc les surcharges du précédent ;
/// - ordre d'application : `DataPacks.Enabled` de `level.dat` s'il est
///   lisible (packs désactivés écartés), sinon ordre alphabétique des noms ;
///   un pack appliqué plus tard gagne (priorité croissante) ;
/// - `data/<ns>/recipes/**` (ou `recipe/`) : remplace la recette Vanilla de
///   même identité pour `minecraft`, ajoute les namespaces custom ;
/// - `data/<ns>/loot_tables/**` (ou `loot_table/`) : idem, en conservant les
///   index Vanilla (coffres persistés) ;
/// - `data/<ns>/tags/items/**` : remplace (`replace: true`) ou fusionne les
///   tags d'items utilisés par les recettes ;
/// - tout JSON invalide ou type non supporté est consigné dans `errors` et
///   ignoré, sans jamais faire échouer les autres fichiers ni paniquer.
///
/// Cette fonction modifie un état global (registres du processus) : elle est
/// prévue pour être appelée au chargement d'un monde, depuis le thread
/// principal. Le dernier appel gagne ; aucun pack = registre Vanilla exact.
pub fn apply_world_datapacks(world_dir: impl AsRef<Path>) -> DatapackApplyReport {
    apply_world_datapacks_inner(world_dir.as_ref(), None)
}

/// Variante de [`apply_world_datapacks`] avec une liste `DataPacks.Enabled`
/// explicite (monde natif : `WorldSave.data_packs` dans `level.json`).
/// Les packs découverts absents de `enabled` sont désactivés et consignés
/// dans `report.disabled_packs`.
pub fn apply_world_datapacks_selected(
    world_dir: impl AsRef<Path>,
    enabled: &[String],
) -> DatapackApplyReport {
    apply_world_datapacks_inner(world_dir.as_ref(), Some(enabled))
}

fn apply_world_datapacks_inner(
    world_dir: &Path,
    enabled_override: Option<&[String]>,
) -> DatapackApplyReport {
    let scan = discover_datapacks(world_dir);
    let (packs, disabled_packs, priority) = match enabled_override {
        Some(enabled) => order_packs_by_ids(
            scan.packs,
            enabled,
            DatapackPriority::LevelDat,
        ),
        None => order_packs(scan.packs, world_dir),
    };

    let mut report = DatapackApplyReport {
        packs: packs.iter().map(|pack| pack.name.clone()).collect(),
        disabled_packs,
        priority,
        errors: scan
            .errors
            .into_iter()
            .map(|issue| DatapackApplyIssue {
                pack: issue.name,
                path: issue.path.display().to_string(),
                kind: DatapackApplyKind::Pack,
                error: issue.error.to_string(),
            })
            .collect(),
        ..DatapackApplyReport::default()
    };

    // Toujours repartir de Vanilla, même sans pack : c'est ce qui garantit
    // qu'un changement de monde ne conserve pas les surcharges précédentes.
    super::recipes::reset_datapack_overrides();
    super::loot::reset_datapack_overrides();
    if !packs.is_empty() {
        super::recipes::apply_datapack_recipes(&packs, &mut report);
        super::loot::apply_datapack_loot(&packs, &mut report);
        report.tags_applied = report
            .overrides
            .iter()
            .filter(|over| over.kind == DatapackApplyKind::Tag)
            .count();
    }
    report
}

// ─────────────────────────────── Tests ──────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::minecraft_data::CraftResult;
    use mc_anvil::nbt::{Root, Tag};
    use std::io::Write;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static TEST_ID: AtomicUsize = AtomicUsize::new(0);

    fn temp_root(tag: &str) -> PathBuf {
        let id = TEST_ID.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("mcrs-datapack-{tag}-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("dossier temporaire");
        root
    }

    fn write_file(root: &Path, rel: &str, contents: &str) {
        let path = root.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("dossier parent");
        }
        fs::write(path, contents).expect("écriture fichier");
    }

    fn folder_pack(root: &Path, name: &str, meta: Option<&str>, files: &[(&str, &str)]) -> PathBuf {
        let pack = root.join("datapacks").join(name);
        fs::create_dir_all(&pack).expect("dossier pack");
        if let Some(meta) = meta {
            write_file(&pack, "pack.mcmeta", meta);
        }
        for (rel, contents) in files {
            write_file(&pack, rel, contents);
        }
        pack
    }

    fn zip_pack(path: &Path, entries: &[(&str, &str)]) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("dossier archive");
        }
        let file = File::create(path).expect("création ZIP");
        let mut zip = zip::ZipWriter::new(file);
        let options =
            zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for (name, contents) in entries {
            zip.start_file(*name, options).expect("entrée ZIP");
            zip.write_all(contents.as_bytes()).expect("écriture ZIP");
        }
        zip.finish().expect("finalisation ZIP");
    }

    const META_15: &str = r#"{"pack":{"pack_format":15,"description":"Test pack"}}"#;

    #[test]
    fn pack_meta_parses_formats_and_text_components() {
        let meta = PackMeta::parse(
            r#"{"pack":{"pack_format":15,"description":{"text":"Hello","extra":[{"text":" world"}]},"supported_formats":[15,20]}}"#,
        )
        .expect("meta valide");
        assert_eq!(meta.pack_format, 15);
        assert_eq!(meta.description, "Hello world");
        assert_eq!(meta.supported_formats, Some((15, 20)));
        assert!(meta.supports_pack_format(18));
        assert!(!meta.supports_pack_format(21));
        assert!(meta.is_compatible_1_20_1());

        let plain = PackMeta::parse(r#"{"pack":{"pack_format":12,"description":"Old"}}"#)
            .expect("meta simple");
        assert_eq!(plain.description, "Old");
        assert_eq!(plain.effective_range(), (12, 12));
        assert!(plain.supports_pack_format(12));
        assert!(!plain.is_compatible_1_20_1());

        let object = PackMeta::parse(
            r#"{"pack":{"pack_format":15,"description":"x","supported_formats":{"min_inclusive":10,"max_inclusive":18}}}"#,
        )
        .expect("formats objet");
        assert_eq!(object.supported_formats, Some((10, 18)));
        assert!(object.supports_pack_format(18));

        let single = PackMeta::parse(
            r#"{"pack":{"pack_format":15,"description":"x","supported_formats":16}}"#,
        )
        .expect("format unique");
        assert_eq!(single.supported_formats, Some((16, 16)));
        assert!(!single.is_compatible_1_20_1());
    }

    #[test]
    fn pack_meta_rejects_missing_required_fields() {
        assert!(matches!(
            PackMeta::parse("{}"),
            Err(PackError::InvalidJson(_))
        ));
        assert!(matches!(
            PackMeta::parse(r#"{"pack":{"description":"no format"}}"#),
            Err(PackError::InvalidJson(_))
        ));
        assert!(matches!(
            PackMeta::parse(r#"{"pack":{"pack_format":15,"#),
            Err(PackError::InvalidJson(_))
        ));
    }

    #[test]
    fn folder_datapack_inventory_and_json_read() {
        let root = temp_root("folder");
        let pack = folder_pack(
            &root,
            "MyPack",
            Some(
                r#"{"pack":{"pack_format":15,"description":{"text":"Mine"},"supported_formats":[15,18]}}"#,
            ),
            &[
                (
                    "data/minecraft/recipes/stick.json",
                    r#"{"type":"minecraft:crafting_shaped"}"#,
                ),
                ("data/minecraft/loot_tables/chests/simple.json", "{}"),
                ("data/minecraft/tags/items/planks.json", "{}"),
                ("data/alpha/dimension/void.json", "{}"),
                ("data/alpha/dimension_type/void.json", "{}"),
                ("data/alpha/worldgen/biome/void.json", "{}"),
                ("data/alpha/worldgen/configured_feature/spike.json", "{}"),
            ],
        );
        let scan = discover_datapacks(&root);
        assert!(scan.errors.is_empty(), "{:?}", scan.errors);
        assert_eq!(scan.packs.len(), 1);
        let datapack = &scan.packs[0];
        assert_eq!(datapack.name, "MyPack");
        assert_eq!(datapack.root, pack);
        assert_eq!(datapack.meta.description, "Mine");
        assert!(datapack.is_compatible_1_20_1());
        assert!(!datapack.is_zip());
        assert_eq!(datapack.namespaces, vec!["alpha", "minecraft"]);
        assert!(datapack.has_worldgen);
        assert!(datapack.has_dimensions);

        assert_eq!(datapack.recipe_files("minecraft"), vec!["stick.json"]);
        assert_eq!(
            datapack.loot_table_files("minecraft"),
            vec!["chests/simple.json"]
        );
        assert_eq!(datapack.tag_files("minecraft"), vec!["items/planks.json"]);
        assert_eq!(datapack.dimension_files("alpha"), vec!["void.json"]);
        assert_eq!(datapack.dimension_type_files("alpha"), vec!["void.json"]);
        assert_eq!(
            datapack.worldgen_files("alpha"),
            vec!["biome/void.json", "configured_feature/spike.json"]
        );
        assert_eq!(datapack.namespace_file_count("alpha", "worldgen"), 2);

        let counts = datapack.file_counts_for("alpha");
        assert_eq!(counts.dimensions, 1);
        assert_eq!(counts.dimension_types, 1);
        assert_eq!(counts.worldgen, 2);
        assert_eq!(counts.total(), 4);
        assert_eq!(datapack.file_counts().recipes, 1);

        let json = datapack
            .read_namespaced_json("minecraft", "recipes/stick.json")
            .expect("lecture JSON namespacé");
        assert_eq!(json["type"], "minecraft:crafting_shaped");
        let json = datapack
            .read_json_file("data/alpha/dimension/void.json")
            .expect("lecture JSON relative");
        assert_eq!(json, serde_json::json!({}));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn invalid_packs_are_skipped_with_errors() {
        let root = temp_root("invalid");
        folder_pack(
            &root,
            "Good",
            Some(META_15),
            &[("data/minecraft/recipes/x.json", "{}")],
        );
        folder_pack(
            &root,
            "NoMeta",
            None,
            &[("data/minecraft/recipes/x.json", "{}")],
        );
        folder_pack(&root, "Corrupt", Some("{ not json"), &[]);
        // Fichiers non-zip et dossiers cachés : ignorés silencieusement.
        write_file(&root.join("datapacks"), "notes.txt", "ignore");
        folder_pack(&root, ".hidden", Some(META_15), &[]);

        let scan = discover_datapacks(&root);
        assert_eq!(scan.packs.len(), 1);
        assert_eq!(scan.packs[0].name, "Good");
        assert_eq!(scan.errors.len(), 2, "{:?}", scan.errors);
        let names: Vec<&str> = scan.errors.iter().map(|e| e.name.as_str()).collect();
        assert!(names.contains(&"NoMeta"));
        assert!(names.contains(&"Corrupt"));
        assert!(scan
            .errors
            .iter()
            .any(|e| matches!(e.error, PackError::MissingPackMeta)));
        assert!(scan
            .errors
            .iter()
            .any(|e| matches!(e.error, PackError::InvalidJson(_))));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn zip_datapack_with_nested_root() {
        let root = temp_root("zip");
        let zip_path = root.join("datapacks").join("cool.zip");
        zip_pack(
            &zip_path,
            &[
                ("cool/pack.mcmeta", META_15),
                ("cool/data/minecraft/recipes/stick.json", r#"{"a":1}"#),
                ("cool/data/my_ns/dimension/void.json", "{}"),
                ("cool/README.txt", "ignored metadata"),
            ],
        );

        let scan = discover_datapacks(&root);
        assert!(scan.errors.is_empty(), "{:?}", scan.errors);
        assert_eq!(scan.packs.len(), 1);
        let datapack = &scan.packs[0];
        assert_eq!(datapack.name, "cool");
        assert_eq!(datapack.root, zip_path);
        assert!(datapack.is_zip());
        assert_eq!(datapack.namespaces, vec!["minecraft", "my_ns"]);
        assert!(datapack.has_dimensions);
        assert!(!datapack.has_worldgen);
        assert!(datapack.files.iter().all(|f| !f.starts_with("cool/")));
        assert!(datapack.files.iter().any(|f| f == "README.txt"));
        assert_eq!(datapack.recipe_files("minecraft"), vec!["stick.json"]);
        assert_eq!(
            datapack
                .read_namespaced_json("minecraft", "recipes/stick.json")
                .expect("lecture ZIP")["a"],
            1
        );

        // ZIP sans pack.mcmeta → erreur, pas de panique.
        let bad = root.join("datapacks").join("bad.zip");
        zip_pack(&bad, &[("bad/data/minecraft/recipes/x.json", "{}")]);
        let scan = discover_datapacks(&root);
        assert_eq!(scan.packs.len(), 1);
        assert_eq!(scan.errors.len(), 1);
        assert!(matches!(scan.errors[0].error, PackError::MissingPackMeta));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn traversal_and_absolute_paths_are_rejected() {
        assert!(is_safe_relative_path("data/minecraft/recipes/x.json"));
        assert!(!is_safe_relative_path("../evil.json"));
        assert!(!is_safe_relative_path("data/../../evil.json"));
        assert!(!is_safe_relative_path("data/./x.json"));
        assert!(!is_safe_relative_path("/etc/passwd"));
        assert!(!is_safe_relative_path("C:/Windows/system32"));
        assert!(!is_safe_relative_path("data\\..\\evil.json"));
        assert!(!is_safe_relative_path(""));

        let root = temp_root("traversal");
        let pack = folder_pack(
            &root,
            "Pack",
            Some(META_15),
            &[("data/minecraft/recipes/x.json", "{}")],
        );
        assert!(safe_join(&pack, "../x").is_none());

        let scan = discover_datapacks(&root);
        assert!(scan.errors.is_empty(), "{:?}", scan.errors);
        let datapack = &scan.packs[0];
        assert!(matches!(
            datapack.read_json_file("../pack.mcmeta"),
            Err(PackError::InvalidPath(_))
        ));
        assert!(matches!(
            datapack.read_namespaced_json("minecraft", "../../pack.mcmeta"),
            Err(PackError::InvalidPath(_))
        ));
        assert!(matches!(
            datapack.read_namespaced_json("..", "recipes/x.json"),
            Err(PackError::InvalidPath(_))
        ));
        assert!(!is_valid_namespace("../minecraft"));
        assert!(!is_valid_namespace("mine craft"));
        assert!(is_valid_namespace("my-ns_1.2"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn zip_traversal_entries_are_ignored() {
        let root = temp_root("ziptraversal");
        let zip_path = root.join("datapacks").join("evil.zip");
        zip_pack(
            &zip_path,
            &[
                ("Pack/pack.mcmeta", META_15),
                ("Pack/data/minecraft/recipes/ok.json", "{}"),
                ("Pack/../../escape.json", "{}"),
                ("/absolute.json", "{}"),
                ("Pack/data/minecraft/../../escape2.json", "{}"),
            ],
        );
        let scan = discover_datapacks(&root);
        assert!(scan.errors.is_empty(), "{:?}", scan.errors);
        let datapack = &scan.packs[0];
        assert!(datapack.files.iter().all(|f| !f.contains("..")));
        assert!(datapack.files.iter().all(|f| !f.starts_with('/')));
        assert!(datapack
            .read_namespaced_json("minecraft", "recipes/ok.json")
            .is_ok());
        assert!(matches!(
            datapack.read_namespaced_json("minecraft", "../../escape.json"),
            Err(PackError::InvalidPath(_))
        ));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn corrupt_or_missing_namespaced_json_returns_error() {
        let root = temp_root("corrupt");
        folder_pack(
            &root,
            "Pack",
            Some(META_15),
            &[("data/minecraft/recipes/bad.json", "{ broken")],
        );
        let scan = discover_datapacks(&root);
        let datapack = &scan.packs[0];
        assert!(matches!(
            datapack.read_namespaced_json("minecraft", "recipes/bad.json"),
            Err(PackError::InvalidJson(_))
        ));
        assert!(matches!(
            datapack.read_namespaced_json("minecraft", "recipes/absent.json"),
            Err(PackError::NotFound(_))
        ));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn missing_datapacks_directory_is_empty_without_panic() {
        let root = temp_root("missing");
        let scan = discover_datapacks(&root);
        assert!(scan.packs.is_empty());
        assert!(scan.errors.is_empty());

        let scan = discover_datapacks_in_dir(root.join("does_not_exist"));
        assert!(scan.packs.is_empty());
        assert!(scan.errors.is_empty());

        let _ = fs::remove_dir_all(&root);
    }

    // ───────────────────── Surcharges de datapacks ──────────────────────────

    use std::sync::Mutex;

    /// Sérialise les tests qui touchent aux registres globaux entre eux. Les
    /// autres tests du crate ne sont pas bloqués : les surcharges de ces tests
    /// gardent les mêmes compteurs Vanilla (même catégorie) et sont remises à
    /// zéro dès la fin (y compris en cas d'échec via ce garde).
    static APPLY_TEST_LOCK: Mutex<()> = Mutex::new(());

    struct OverrideReset;

    impl Drop for OverrideReset {
        fn drop(&mut self) {
            crate::minecraft_data::recipes::reset_datapack_overrides();
            crate::minecraft_data::loot::reset_datapack_overrides();
        }
    }

    fn apply_lock() -> std::sync::MutexGuard<'static, ()> {
        APPLY_TEST_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    const OVERRIDE_RECIPE: &str = r##"{
        "type":"minecraft:crafting_shaped",
        "category":"misc",
        "pattern":["#"],
        "key":{"#":{"item":"minecraft:oak_planks"}},
        "result":{"item":"minecraft:stick","count":7}
    }"##;

    const OVERRIDE_LOOT: &str = r#"{
        "type":"minecraft:chest",
        "pools":[{
            "rolls":1,
            "entries":[{
                "type":"minecraft:item",
                "name":"minecraft:diamond",
                "functions":[{"function":"minecraft:set_count","count":5}]
            }]
        }]
    }"#;

    fn shaped_result(source: &str) -> Option<CraftResult> {
        crate::minecraft_data::registry()
            .shaped
            .iter()
            .find(|r| r.source == source)
            .map(|r| r.result)
    }

    #[test]
    fn apply_world_datapacks_overrides_one_recipe_and_one_loot_table() {
        assert!(crate::minecraft_data::init(), "données Vanilla requises");
        let _lock = apply_lock();
        let _reset = OverrideReset;

        let base_result = shaped_result("acacia_fence_gate.json")
            .expect("recette Vanilla acacia_fence_gate.json");
        let base_tables = crate::minecraft_data::loot::table_count();

        let root = temp_root("apply-folder");
        folder_pack(
            &root,
            "OverridePack",
            Some(META_15),
            &[
                (
                    "data/minecraft/recipes/acacia_fence_gate.json",
                    OVERRIDE_RECIPE,
                ),
                (
                    "data/minecraft/loot_tables/chests/ancient_city_ice_box.json",
                    OVERRIDE_LOOT,
                ),
            ],
        );

        let report = apply_world_datapacks(&root);
        assert_eq!(report.priority, DatapackPriority::SortedName);
        assert_eq!(report.packs, vec!["OverridePack"]);
        assert!(report.disabled_packs.is_empty());
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_eq!(report.recipes_applied, 1);
        assert_eq!(report.recipes_overridden, 1);
        assert_eq!(report.loot_tables_applied, 1);
        assert_eq!(report.loot_tables_overridden, 1);
        assert!(report.has_overrides());

        let stick = crate::minecraft_data::item_id_by_name("stick").unwrap();
        assert_eq!(
            shaped_result("acacia_fence_gate.json"),
            Some(CraftResult {
                item: stick,
                count: 7
            }),
            "la recette est remplacée, pas dupliquée"
        );
        assert_eq!(
            crate::minecraft_data::recipe_counts().total(),
            1174,
            "remplacement de même catégorie : total Vanilla inchangé"
        );

        let diamond = crate::minecraft_data::item_id_by_name("diamond").unwrap() as u16;
        let mut rng = 7u32;
        let stacks = crate::minecraft_data::loot::roll("chests/ancient_city_ice_box", &mut rng);
        assert_eq!(stacks.len(), 1);
        assert_eq!(stacks[0].id, diamond);
        assert_eq!(stacks[0].count, 5);

        // Un monde sans datapack réinitialise complètement les surcharges.
        let empty = temp_root("apply-empty");
        let reset = apply_world_datapacks(&empty);
        assert_eq!(reset.priority, DatapackPriority::None);
        assert!(!reset.has_overrides());
        assert_eq!(shaped_result("acacia_fence_gate.json"), Some(base_result));
        assert_eq!(crate::minecraft_data::loot::table_count(), base_tables);
        assert_eq!(
            crate::minecraft_data::recipe_counts().total(),
            1174,
            "registre Vanilla identique"
        );

        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&empty);
    }

    #[test]
    fn apply_world_datapacks_zip_and_custom_namespace() {
        assert!(crate::minecraft_data::init(), "données Vanilla requises");
        let _lock = apply_lock();
        let _reset = OverrideReset;

        let root = temp_root("apply-zip");
        let zip_path = root.join("datapacks").join("ZipPack.zip");
        zip_pack(
            &zip_path,
            &[
                ("ZipPack/pack.mcmeta", META_15),
                (
                    "ZipPack/data/minecraft/recipes/acacia_fence_gate.json",
                    OVERRIDE_RECIPE,
                ),
                (
                    "ZipPack/data/minecraft/loot_tables/chests/ancient_city_ice_box.json",
                    OVERRIDE_LOOT,
                ),
                (
                    "ZipPack/data/mypack/loot_tables/custom/reward.json",
                    r#"{"type":"minecraft:chest","pools":[{"rolls":1,"entries":[{"type":"minecraft:item","name":"minecraft:emerald","functions":[{"function":"minecraft:set_count","count":2}]}]}]}"#,
                ),
            ],
        );

        let report = apply_world_datapacks(&root);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_eq!(report.packs, vec!["ZipPack"]);
        assert_eq!(report.recipes_overridden, 1);
        assert_eq!(report.loot_tables_overridden, 1);
        assert_eq!(report.loot_tables_applied, 2);
        assert!(report.overrides.iter().any(|over| {
            over.kind == DatapackApplyKind::LootTable
                && over.id == "mypack:custom/reward"
                && !over.replaced
        }));

        // Namespace custom : table ajoutée et interrogeable avec son préfixe.
        assert!(crate::minecraft_data::loot::table_exists(
            "mypack:custom/reward"
        ));
        let emerald = crate::minecraft_data::item_id_by_name("emerald").unwrap() as u16;
        let mut rng = 3u32;
        let stacks = crate::minecraft_data::loot::roll("mypack:custom/reward", &mut rng);
        assert_eq!(stacks.len(), 1);
        assert_eq!(stacks[0].id, emerald);
        assert_eq!(stacks[0].count, 2);
        assert!(crate::minecraft_data::loot::table_exists(
            "minecraft:chests/ancient_city_ice_box"
        ));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn apply_world_datapacks_ignores_invalid_json_per_file() {
        assert!(crate::minecraft_data::init(), "données Vanilla requises");
        let _lock = apply_lock();
        let _reset = OverrideReset;

        let base_stick = shaped_result("stick.json").expect("recette bâtons Vanilla");
        let mut rng = 11u32;
        let base_pyramid = crate::minecraft_data::loot::roll("chests/desert_pyramid", &mut rng);

        let root = temp_root("apply-invalid");
        folder_pack(
            &root,
            "BrokenPack",
            Some(META_15),
            &[
                ("data/minecraft/recipes/stick.json", "{ pas du JSON"),
                (
                    "data/minecraft/loot_tables/chests/desert_pyramid.json",
                    "[1,2,3]",
                ),
            ],
        );

        let report = apply_world_datapacks(&root);
        assert_eq!(report.recipes_applied, 0);
        assert_eq!(report.loot_tables_applied, 0);
        assert!(!report.has_overrides());
        assert_eq!(report.errors.len(), 2, "{:?}", report.errors);
        assert!(report
            .errors
            .iter()
            .any(|e| e.kind == DatapackApplyKind::Recipe));
        assert!(report
            .errors
            .iter()
            .any(|e| e.kind == DatapackApplyKind::LootTable));
        assert!(report
            .errors
            .iter()
            .all(|e| !e.pack.is_empty() && !e.path.is_empty() && !e.error.is_empty()));

        // Aucun fichier valide : les registres restent strictement Vanilla.
        assert_eq!(shaped_result("stick.json"), Some(base_stick));
        let mut rng = 11u32;
        assert_eq!(
            crate::minecraft_data::loot::roll("chests/desert_pyramid", &mut rng),
            base_pyramid
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn apply_world_datapacks_without_packs_is_vanilla_identical() {
        assert!(crate::minecraft_data::init(), "données Vanilla requises");
        let _lock = apply_lock();
        let _reset = OverrideReset;

        let counts = crate::minecraft_data::recipe_counts();
        let tables = crate::minecraft_data::loot::table_count();
        let root = temp_root("apply-none");

        let report = apply_world_datapacks(&root);
        assert_eq!(report.priority, DatapackPriority::None);
        assert!(report.packs.is_empty());
        assert!(!report.has_overrides());
        assert!(report.errors.is_empty());
        assert_eq!(report.recipes_applied, 0);
        assert_eq!(report.loot_tables_applied, 0);
        assert_eq!(crate::minecraft_data::recipe_counts(), counts);
        assert_eq!(crate::minecraft_data::loot::table_count(), tables);
        assert_eq!(crate::minecraft_data::recipe_counts().total(), 1174);

        let _ = fs::remove_dir_all(&root);
    }

    fn write_level_dat_with_packs(root: &Path, enabled: &[&str]) {
        let list = Tag::List {
            elem_type: 8,
            items: enabled
                .iter()
                .map(|id| Tag::String((*id).to_string()))
                .collect(),
        };
        let root_tag = Root::new(Tag::Compound(vec![(
            "Data".to_string(),
            Tag::Compound(vec![(
                "DataPacks".to_string(),
                Tag::Compound(vec![("Enabled".to_string(), list)]),
            )]),
        )]));
        let bytes = mc_anvil::nbt::write_gzip(&root_tag).expect("level.dat NBT");
        fs::write(root.join("level.dat"), bytes).expect("écriture level.dat");
    }

    #[test]
    fn apply_world_datapacks_uses_level_dat_enabled_order() {
        assert!(crate::minecraft_data::init(), "données Vanilla requises");
        let _lock = apply_lock();
        let _reset = OverrideReset;

        let root = temp_root("apply-priority");
        let recipe = |count: u32| {
            format!(
                r##"{{"type":"minecraft:crafting_shaped","pattern":["#"],"key":{{"#":{{"item":"minecraft:oak_planks"}}}},"result":{{"item":"minecraft:stick","count":{count}}}}}"##
            )
        };
        folder_pack(
            &root,
            "PackA",
            Some(META_15),
            &[("data/minecraft/recipes/acacia_fence_gate.json", &recipe(3))],
        );
        // Le pack B est déclaré avant A : A est appliqué en dernier et gagne.
        folder_pack(
            &root,
            "PackB",
            Some(META_15),
            &[("data/minecraft/recipes/acacia_fence_gate.json", &recipe(4))],
        );
        folder_pack(
            &root,
            "PackC",
            Some(META_15),
            &[("data/minecraft/recipes/acacia_fence_gate.json", &recipe(5))],
        );
        write_level_dat_with_packs(&root, &["file/PackB", "file/PackA"]);

        let report = apply_world_datapacks(&root);
        assert_eq!(report.priority, DatapackPriority::LevelDat);
        assert_eq!(report.packs, vec!["PackB", "PackA"]);
        assert_eq!(report.disabled_packs, vec!["PackC"]);
        assert_eq!(report.recipes_overridden, 2);
        let stick = crate::minecraft_data::item_id_by_name("stick").unwrap();
        assert_eq!(
            shaped_result("acacia_fence_gate.json"),
            Some(CraftResult {
                item: stick,
                count: 3
            }),
            "dernier pack activé = priorité la plus haute"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn apply_world_datapacks_selected_filtre_et_ordonne() {
        assert!(crate::minecraft_data::init(), "données Vanilla requises");
        let _lock = apply_lock();
        let _reset = OverrideReset;
        let root = temp_root("selected");
        folder_pack(&root, "PackA", Some(META_15), &[]);
        folder_pack(&root, "PackB", Some(META_15), &[]);
        let report = apply_world_datapacks_selected(
            &root,
            &["vanilla".to_string(), "file/PackB".to_string()],
        );
        assert_eq!(report.packs, vec!["PackB"]);
        assert_eq!(report.disabled_packs, vec!["PackA"]);
        assert_eq!(report.priority, DatapackPriority::LevelDat);
        assert!(report.errors.is_empty());

        let none = apply_world_datapacks_selected(&root, &["vanilla".to_string()]);
        assert!(none.packs.is_empty());
        assert_eq!(none.disabled_packs, vec!["PackA", "PackB"]);
        let _ = fs::remove_dir_all(&root);
    }
}
