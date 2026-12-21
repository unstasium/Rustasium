//! Scan et activation des mods/packs locaux.
//!
//! Les métadonnées sont lues « au mieux » : un jar illisible reste listé,
//! simplement sans identifiant. La désactivation se fait par renommage avec
//! le suffixe `.disabled`, ce que Minecraft ignore nativement.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::Result;

use super::errors::{io, msg};

use super::model::Loader;

/// Suffixe utilisé pour désactiver un fichier ou un dossier.
pub const DISABLED_SUFFIX: &str = ".disabled";

/// Nature d'une entrée du dossier `mods`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LocalModKind {
    /// Archive `.jar`.
    Jar,
    /// Dossier de mod (Fabric/Forge moderne).
    Directory,
}

/// Métadonnées extraites d'un mod (best-effort).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModMetadata {
    /// Identifiant du mod (`modId` Forge, `id` Fabric).
    pub id: Option<String>,
    /// Nom lisible.
    pub name: Option<String>,
    /// Version déclarée.
    pub version: Option<String>,
    /// Chargeur détecté d'après le fichier de métadonnées.
    pub loader: Option<Loader>,
    /// Identifiants requis (hors composants de base).
    pub requires: Vec<String>,
    /// Identifiants déclarés incompatibles.
    pub conflicts: Vec<String>,
}

/// Mod présent dans le dossier `mods`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalMod {
    /// Nom de fichier effectif (suffixe `.disabled` inclus).
    pub file_name: String,
    /// Chemin absolu.
    pub path: PathBuf,
    /// Jar ou dossier.
    pub kind: LocalModKind,
    /// Faux si le nom se termine par `.disabled`.
    pub enabled: bool,
    /// Métadonnées best-effort.
    pub metadata: ModMetadata,
}

impl LocalMod {
    /// Nom lisible : métadonnée si présente, sinon nom de fichier.
    pub fn display_name(&self) -> &str {
        self.metadata
            .name
            .as_deref()
            .filter(|name| !name.is_empty())
            .unwrap_or(&self.file_name)
    }

    /// Identifiant stable, si les métadonnées en fournissent un.
    pub fn id(&self) -> Option<&str> {
        self.metadata.id.as_deref()
    }
}

/// Type de pack local.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PackKind {
    /// `resourcepacks/`.
    ResourcePack,
    /// `shaderpacks/`.
    ShaderPack,
}

impl PackKind {
    /// Nom du sous-dossier du jeu.
    pub fn dir_name(self) -> &'static str {
        match self {
            PackKind::ResourcePack => "resourcepacks",
            PackKind::ShaderPack => "shaderpacks",
        }
    }
}

/// Pack de ressources ou shader présent sur le disque.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalPack {
    /// Nom effectif (suffixe `.disabled` inclus).
    pub name: String,
    /// Chemin absolu.
    pub path: PathBuf,
    /// Type de pack.
    pub kind: PackKind,
    /// Faux si le nom se termine par `.disabled`.
    pub enabled: bool,
    /// Vrai pour une archive ZIP.
    pub archive: bool,
    /// `pack_format` déclaré, si lisible.
    pub format: Option<u32>,
    /// Description déclarée, si lisible.
    pub description: Option<String>,
}

impl LocalPack {
    /// Nom sans suffixe `.disabled` (tel qu'affiché par le jeu).
    pub fn enabled_name(&self) -> &str {
        strip_disabled(&self.name).0
    }
}

/// Type de conflit détecté entre mods actifs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConflictKind {
    /// Deux mods actifs déclarent le même identifiant.
    DuplicateId,
    /// Une dépendance obligatoire n'est pas présente.
    MissingDependency,
    /// Un mod actif déclare un autre mod actif incompatible.
    Incompatible,
}

/// Conflit entre mods.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModConflict {
    /// Nature du conflit.
    pub kind: ConflictKind,
    /// Fichiers concernés.
    pub mods: Vec<String>,
    /// Explication lisible.
    pub detail: String,
}

/// Identifiants fournis par le jeu ou le chargeur, jamais signalés comme
/// dépendances manquantes.
const BUILTIN_IDS: &[&str] = &[
    "minecraft",
    "java",
    "fabric",
    "fabricloader",
    "quilt_loader",
    "forge",
    "neoforge",
    "minecraftforge",
];

/// Scanne un dossier de mods.
pub fn scan_mods(dir: &Path) -> Result<Vec<LocalMod>> {
    let mut mods = Vec::new();
    if !dir.exists() {
        return Ok(mods);
    }
    let entries = std::fs::read_dir(dir).map_err(|e| io(dir, e))?;
    for entry in entries {
        let entry = entry.map_err(|e| io(dir, e))?;
        let name = match entry.file_name().to_str() {
            Some(name) => name.to_string(),
            None => continue,
        };
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let lower = name.to_ascii_lowercase();
        let (_, enabled) = strip_disabled(&name);
        let kind = if lower.ends_with(".jar") || lower.ends_with(".jar.disabled") {
            LocalModKind::Jar
        } else if path.is_dir() {
            LocalModKind::Directory
        } else {
            continue;
        };
        let metadata = if kind == LocalModKind::Jar {
            read_jar_metadata(&path).unwrap_or_default()
        } else {
            read_dir_metadata(&path).unwrap_or_default()
        };
        mods.push(LocalMod {
            file_name: name,
            path,
            kind,
            enabled,
            metadata,
        });
    }
    mods.sort_by(|a, b| a.file_name.cmp(&b.file_name));
    Ok(mods)
}

/// Scanne un dossier de packs (resourcepacks ou shaderpacks).
pub fn scan_packs(dir: &Path, kind: PackKind) -> Result<Vec<LocalPack>> {
    let mut packs = Vec::new();
    if !dir.exists() {
        return Ok(packs);
    }
    let entries = std::fs::read_dir(dir).map_err(|e| io(dir, e))?;
    for entry in entries {
        let entry = entry.map_err(|e| io(dir, e))?;
        let name = match entry.file_name().to_str() {
            Some(name) => name.to_string(),
            None => continue,
        };
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let lower = name.to_ascii_lowercase();
        let is_zip = lower.ends_with(".zip") || lower.ends_with(".zip.disabled");
        if !is_zip && !path.is_dir() {
            continue;
        }
        let (_, enabled) = strip_disabled(&name);
        let metadata = if is_zip {
            read_zip_pack_metadata(&path)
        } else {
            read_dir_pack_metadata(&path)
        };
        packs.push(LocalPack {
            name,
            path,
            kind,
            enabled,
            archive: is_zip,
            format: metadata.as_ref().and_then(|(format, _)| *format),
            description: metadata.and_then(|(_, description)| description),
        });
    }
    packs.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(packs)
}

/// Active ou désactive une entrée (mod ou pack) par renommage.
///
/// `current_name` est un nom de fichier simple, sans séparateur de chemin.
/// Renvoie `true` si le fichier a effectivement été renommé.
pub fn set_enabled(dir: &Path, current_name: &str, enabled: bool) -> Result<bool> {
    validate_entry_name(current_name)?;
    let current = dir.join(current_name);
    if !current.exists() {
        return Err(msg(format!("entrée introuvable : {}", current.display())));
    }
    let (base, is_enabled) = strip_disabled(current_name);
    if is_enabled == enabled {
        return Ok(false);
    }
    let target_name = if enabled {
        base.to_string()
    } else {
        format!("{base}{DISABLED_SUFFIX}")
    };
    validate_entry_name(&target_name)?;
    let target = dir.join(&target_name);
    if target.exists() {
        return Err(msg(format!(
            "renommage impossible : {} existe déjà",
            target.display()
        )));
    }
    std::fs::rename(&current, &target).map_err(|e| io(&target, e))?;
    Ok(true)
}

/// Supprime une entrée et, le cas échéant, sa variante `.disabled`.
pub fn delete_entry(dir: &Path, name: &str) -> Result<bool> {
    validate_entry_name(name)?;
    let (base, _) = strip_disabled(name);
    let mut removed = false;
    for candidate in [base.to_string(), format!("{base}{DISABLED_SUFFIX}")] {
        let path = dir.join(&candidate);
        if path.exists() {
            if path.is_dir() {
                std::fs::remove_dir_all(&path).map_err(|e| io(&path, e))?;
            } else {
                std::fs::remove_file(&path).map_err(|e| io(&path, e))?;
            }
            removed = true;
        }
    }
    Ok(removed)
}

/// Détecte les conflits parmi les mods actifs.
pub fn detect_conflicts(mods: &[LocalMod]) -> Vec<ModConflict> {
    let active: Vec<&LocalMod> = mods.iter().filter(|m| m.enabled).collect();
    let mut by_id: BTreeMap<&str, Vec<&LocalMod>> = BTreeMap::new();
    for m in &active {
        if let Some(id) = m.id() {
            by_id.entry(id).or_default().push(m);
        }
    }

    let mut conflicts = Vec::new();
    for (id, group) in &by_id {
        if group.len() > 1 {
            conflicts.push(ModConflict {
                kind: ConflictKind::DuplicateId,
                mods: group.iter().map(|m| m.file_name.clone()).collect(),
                detail: format!(
                    "identifiant « {id} » fourni par {} mods actifs",
                    group.len()
                ),
            });
        }
    }

    let provided: BTreeSet<&str> = by_id.keys().copied().collect();
    for m in &active {
        for required in &m.metadata.requires {
            if !is_builtin(required) && !provided.contains(required.as_str()) {
                conflicts.push(ModConflict {
                    kind: ConflictKind::MissingDependency,
                    mods: vec![m.file_name.clone()],
                    detail: format!("dépendance obligatoire « {required} » absente"),
                });
            }
        }
        for incompatible in &m.metadata.conflicts {
            if is_builtin(incompatible) {
                continue;
            }
            if let Some(group) = by_id.get(incompatible.as_str()) {
                let mut involved = vec![m.file_name.clone()];
                involved.extend(group.iter().map(|other| other.file_name.clone()));
                conflicts.push(ModConflict {
                    kind: ConflictKind::Incompatible,
                    mods: involved,
                    detail: format!("incompatibilité déclarée avec « {incompatible} »"),
                });
            }
        }
    }
    conflicts
}

/// Vérifie qu'un nom d'entrée est un simple nom de fichier/dossier.
pub(crate) fn validate_entry_name(name: &str) -> Result<()> {
    let invalid = name.trim().is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.contains('\0');
    if invalid {
        return Err(msg(format!(
            "nom d'entrée invalide « {name} » : nom simple attendu"
        )));
    }
    Ok(())
}

fn is_builtin(id: &str) -> bool {
    let id = id.trim().to_ascii_lowercase();
    BUILTIN_IDS.contains(&id.as_str())
        || id.starts_with("fabricloader")
        || id.starts_with("java")
        || id.starts_with("minecraft")
}

/// Renvoie le nom sans `.disabled` et l'état activé.
fn strip_disabled(name: &str) -> (&str, bool) {
    if name.len() >= DISABLED_SUFFIX.len()
        && name[name.len() - DISABLED_SUFFIX.len()..].eq_ignore_ascii_case(DISABLED_SUFFIX)
    {
        (&name[..name.len() - DISABLED_SUFFIX.len()], false)
    } else {
        (name, true)
    }
}

fn read_jar_metadata(path: &Path) -> Option<ModMetadata> {
    let file = File::open(path).ok()?;
    let mut archive = zip::ZipArchive::new(file).ok()?;
    if let Some(text) = read_zip_text(&mut archive, &["fabric.mod.json"]) {
        return Some(parse_fabric_metadata(&text));
    }
    if let Some(text) = read_zip_text(&mut archive, &["quilt.mod.json"]) {
        return Some(parse_quilt_metadata(&text));
    }
    for name in [
        "META-INF/mods.toml",
        "mods.toml",
        "META-INF/neoforge.mods.toml",
    ] {
        if let Some(text) = read_zip_text(&mut archive, &[name]) {
            let loader = if name.contains("neoforge") {
                Loader::NeoForge
            } else {
                Loader::Forge
            };
            return Some(parse_forge_metadata(&text, loader));
        }
    }
    None
}

fn read_dir_metadata(dir: &Path) -> Option<ModMetadata> {
    for name in ["fabric.mod.json", "quilt.mod.json"] {
        if let Some(text) = read_text_file(&dir.join(name)) {
            return Some(if name.starts_with("fabric") {
                parse_fabric_metadata(&text)
            } else {
                parse_quilt_metadata(&text)
            });
        }
    }
    for (relative, loader) in [
        ("META-INF/mods.toml", Loader::Forge),
        ("mods.toml", Loader::Forge),
        ("META-INF/neoforge.mods.toml", Loader::NeoForge),
    ] {
        if let Some(text) = read_text_file(&dir.join(relative)) {
            return Some(parse_forge_metadata(&text, loader));
        }
    }
    None
}

fn read_text_file(path: &Path) -> Option<String> {
    let mut text = String::new();
    File::open(path).ok()?.read_to_string(&mut text).ok()?;
    Some(text)
}

fn read_zip_text(archive: &mut zip::ZipArchive<File>, names: &[&str]) -> Option<String> {
    for name in names {
        if let Ok(mut entry) = archive.by_name(name) {
            let mut text = String::new();
            if entry.read_to_string(&mut text).is_ok() {
                return Some(text);
            }
        }
    }
    None
}

fn parse_fabric_metadata(text: &str) -> ModMetadata {
    let value: serde_json::Value = match serde_json::from_str(text) {
        Ok(value) => value,
        Err(_) => return ModMetadata::default(),
    };
    let mut metadata = ModMetadata {
        id: json_string(value.get("id")),
        name: json_string(value.get("name")),
        version: json_string(value.get("version")),
        loader: Some(Loader::Fabric),
        ..ModMetadata::default()
    };
    if let Some(depends) = value.get("depends").and_then(|v| v.as_object()) {
        metadata.requires = depends
            .keys()
            .filter(|id| !is_builtin(id))
            .map(|id| id.to_string())
            .collect();
        metadata.requires.sort();
    }
    if let Some(breaks) = value.get("breaks").and_then(|v| v.as_object()) {
        metadata.conflicts = breaks.keys().map(|id| id.to_string()).collect();
        metadata.conflicts.sort();
    }
    metadata
}

fn parse_quilt_metadata(text: &str) -> ModMetadata {
    let value: serde_json::Value = match serde_json::from_str(text) {
        Ok(value) => value,
        Err(_) => return ModMetadata::default(),
    };
    let quilt = value.get("quilt_loader").unwrap_or(&value);
    let mut metadata = ModMetadata {
        id: json_string(quilt.get("id")),
        name: json_string(quilt.get("name")).or_else(|| json_string(value.get("name"))),
        version: json_string(quilt.get("version")),
        loader: Some(Loader::Quilt),
        ..ModMetadata::default()
    };
    if let Some(depends) = quilt.get("depends").and_then(|v| v.as_array()) {
        metadata.requires = depends
            .iter()
            .filter_map(|dep| json_string(dep.get("id")))
            .filter(|id| !is_builtin(id))
            .collect();
        metadata.requires.sort();
    }
    metadata
}

fn parse_forge_metadata(text: &str, loader: Loader) -> ModMetadata {
    let mut metadata = ModMetadata {
        loader: Some(loader),
        ..ModMetadata::default()
    };
    let mut in_dependencies = false;
    let mut in_mods = false;
    let mut mandatory = true;
    let mut dependency_id: Option<String> = None;
    let mut incompatible = false;

    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            flush_forge_dependency(&mut metadata, dependency_id.take(), mandatory, incompatible);
            let lower = line.to_ascii_lowercase();
            in_dependencies = lower.contains("dependencies");
            in_mods = lower == "[[mods]]";
            mandatory = true;
            incompatible = false;
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = unquote(value.trim());
        if in_dependencies {
            match key {
                "modId" => dependency_id = Some(value),
                "mandatory" => mandatory = !value.eq_ignore_ascii_case("false"),
                "type" => incompatible = value.eq_ignore_ascii_case("incompatible"),
                _ => {}
            }
        } else if in_mods {
            match key {
                "modId" if metadata.id.is_none() => metadata.id = Some(value),
                "displayName" if metadata.name.is_none() => metadata.name = Some(value),
                "version" if metadata.version.is_none() => metadata.version = Some(value),
                _ => {}
            }
        }
    }
    flush_forge_dependency(&mut metadata, dependency_id.take(), mandatory, incompatible);
    metadata.requires.sort();
    metadata.conflicts.sort();
    metadata.conflicts.dedup();
    metadata
}

fn flush_forge_dependency(
    metadata: &mut ModMetadata,
    id: Option<String>,
    mandatory: bool,
    incompatible: bool,
) {
    let Some(id) = id else { return };
    if is_builtin(&id) {
        return;
    }
    if incompatible {
        metadata.conflicts.push(id);
    } else if mandatory && !metadata.requires.contains(&id) {
        metadata.requires.push(id);
    }
}

fn json_string(value: Option<&serde_json::Value>) -> Option<String> {
    match value {
        Some(serde_json::Value::String(s)) if !s.trim().is_empty() => Some(s.clone()),
        Some(serde_json::Value::Number(n)) => Some(n.to_string()),
        _ => None,
    }
}

fn unquote(value: &str) -> String {
    let value = value.trim();
    if value.len() >= 2
        && ((value.starts_with('"') && value.ends_with('"'))
            || (value.starts_with('\'') && value.ends_with('\'')))
    {
        value[1..value.len() - 1].to_string()
    } else {
        value.to_string()
    }
}

fn read_zip_pack_metadata(path: &Path) -> Option<(Option<u32>, Option<String>)> {
    let file = File::open(path).ok()?;
    let mut archive = zip::ZipArchive::new(file).ok()?;
    let text = read_zip_text(&mut archive, &["pack.mcmeta", "shaderpack.mcmeta"])?;
    Some(parse_pack_metadata(&text))
}

fn read_dir_pack_metadata(dir: &Path) -> Option<(Option<u32>, Option<String>)> {
    for name in ["pack.mcmeta", "shaderpack.mcmeta"] {
        if let Some(text) = read_text_file(&dir.join(name)) {
            return Some(parse_pack_metadata(&text));
        }
    }
    None
}

fn parse_pack_metadata(text: &str) -> (Option<u32>, Option<String>) {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
        return (None, None);
    };
    let pack = value.get("pack").unwrap_or(&value);
    let format = pack
        .get("pack_format")
        .and_then(|v| v.as_u64())
        .map(|v| v as u32);
    let description = pack.get("description").map(description_to_string);
    (format, description)
}

fn description_to_string(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Object(map) => map
            .get("text")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| value.to_string()),
        _ => value.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zip::write::SimpleFileOptions;

    fn write_jar(path: &Path, entries: &[(&str, &str)]) {
        let file = File::create(path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        for (name, content) in entries {
            writer
                .start_file(*name, SimpleFileOptions::default())
                .unwrap();
            use std::io::Write;
            writer.write_all(content.as_bytes()).unwrap();
        }
        writer.finish().unwrap();
    }

    #[test]
    fn metadonnees_fabric_et_forge() {
        let fabric = r#"{
            "id":"example","name":"Example","version":"1.2.3",
            "depends":{"minecraft":"1.20.1","fabricloader":">=0.15","fabric-api":"*"},
            "breaks":{"badmod":"*"}
        }"#;
        let meta = parse_fabric_metadata(fabric);
        assert_eq!(meta.id.as_deref(), Some("example"));
        assert_eq!(meta.name.as_deref(), Some("Example"));
        assert_eq!(meta.version.as_deref(), Some("1.2.3"));
        assert_eq!(meta.requires, vec!["fabric-api"]);
        assert_eq!(meta.conflicts, vec!["badmod"]);

        let forge = r#"
modLoader="javafml"
[[mods]]
modId="forge_mod"
version="2.0"
displayName="Forge Mod"
[[dependencies.forge_mod]]
modId="forge"
mandatory=true
[[dependencies.forge_mod]]
modId="other"
mandatory=true
[[dependencies.forge_mod]]
modId="optional_dep"
mandatory=false
[[dependencies.forge_mod]]
modId="oldmod"
mandatory=true
type="incompatible"
"#;
        let meta = parse_forge_metadata(forge, Loader::Forge);
        assert_eq!(meta.id.as_deref(), Some("forge_mod"));
        assert_eq!(meta.name.as_deref(), Some("Forge Mod"));
        assert_eq!(meta.version.as_deref(), Some("2.0"));
        assert_eq!(meta.loader, Some(Loader::Forge));
        assert_eq!(meta.requires, vec!["other"]);
        assert_eq!(meta.conflicts, vec!["oldmod"]);
    }

    #[test]
    fn scan_jars_dossiers_et_activation() {
        let dir = tempfile::tempdir().unwrap();
        let mods = dir.path().join("mods");
        std::fs::create_dir_all(&mods).unwrap();
        write_jar(
            &mods.join("fabric.jar"),
            &[(
                "fabric.mod.json",
                r#"{"id":"fabric_mod","name":"Fabric Mod","version":"1.0","depends":{"fabric-api":"*"}}"#,
            )],
        );
        write_jar(
            &mods.join("forge.jar.disabled"),
            &[(
                "META-INF/mods.toml",
                "[[mods]]\nmodId=\"forge_mod\"\ndisplayName=\"Forge Mod\"\nversion=\"1.0\"\n",
            )],
        );
        let folder = mods.join("dossier");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join("fabric.mod.json"),
            r#"{"id":"folder_mod","name":"Folder","version":"0.1"}"#,
        )
        .unwrap();

        let mods = scan_mods(&mods).unwrap();
        assert_eq!(mods.len(), 3);
        assert_eq!(mods[0].file_name, "dossier");
        assert_eq!(mods[0].kind, LocalModKind::Directory);
        assert_eq!(mods[0].id(), Some("folder_mod"));
        assert_eq!(mods[1].file_name, "fabric.jar");
        assert!(mods[1].enabled);
        assert_eq!(mods[2].file_name, "forge.jar.disabled");
        assert!(!mods[2].enabled);
        assert_eq!(mods[2].metadata.loader, Some(Loader::Forge));

        let mods_dir = dir.path().join("mods");
        assert!(set_enabled(&mods_dir, "fabric.jar", false).unwrap());
        assert!(mods_dir.join("fabric.jar.disabled").is_file());
        assert!(!set_enabled(&mods_dir, "fabric.jar.disabled", false).unwrap());
        assert!(set_enabled(&mods_dir, "fabric.jar.disabled", true).unwrap());
        assert!(mods_dir.join("fabric.jar").is_file());
        assert!(delete_entry(&mods_dir, "fabric.jar").unwrap());
        assert!(!mods_dir.join("fabric.jar").exists());
    }

    #[test]
    fn conflits_detectes() {
        let make = |name: &str, id: &str, requires: &[&str], conflicts: &[&str]| LocalMod {
            file_name: name.into(),
            path: PathBuf::from(name),
            kind: LocalModKind::Jar,
            enabled: true,
            metadata: ModMetadata {
                id: Some(id.into()),
                requires: requires.iter().map(|s| s.to_string()).collect(),
                conflicts: conflicts.iter().map(|s| s.to_string()).collect(),
                ..ModMetadata::default()
            },
        };
        let mods = vec![
            make("a.jar", "same", &["missing", "b"], &["b"]),
            make("b.jar", "b", &[], &[]),
            make("c.jar", "same", &[], &[]),
        ];
        let conflicts = detect_conflicts(&mods);
        assert!(conflicts
            .iter()
            .any(|c| c.kind == ConflictKind::DuplicateId));
        assert!(conflicts
            .iter()
            .any(|c| c.kind == ConflictKind::MissingDependency));
        assert!(conflicts
            .iter()
            .any(|c| c.kind == ConflictKind::Incompatible));
    }

    #[test]
    fn scan_packs_et_metadonnees() {
        let dir = tempfile::tempdir().unwrap();
        let resourcepacks = dir.path().join("resourcepacks");
        std::fs::create_dir_all(resourcepacks.join("BeauPack")).unwrap();
        std::fs::write(
            resourcepacks.join("BeauPack/pack.mcmeta"),
            r#"{"pack":{"pack_format":15,"description":"Très beau"}}"#,
        )
        .unwrap();
        let file = File::create(resourcepacks.join("ZipPack.zip")).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        writer
            .start_file("pack.mcmeta", SimpleFileOptions::default())
            .unwrap();
        use std::io::Write;
        writer
            .write_all(br#"{"pack":{"pack_format":12,"description":"Zip"}}"#)
            .unwrap();
        writer.finish().unwrap();

        let packs = scan_packs(&resourcepacks, PackKind::ResourcePack).unwrap();
        assert_eq!(packs.len(), 2);
        assert_eq!(packs[0].name, "BeauPack");
        assert_eq!(packs[0].format, Some(15));
        assert_eq!(packs[0].description.as_deref(), Some("Très beau"));
        assert_eq!(packs[1].name, "ZipPack.zip");
        assert!(packs[1].archive);
        assert_eq!(packs[1].format, Some(12));

        assert!(set_enabled(&resourcepacks, "BeauPack", false).unwrap());
        let packs = scan_packs(&resourcepacks, PackKind::ResourcePack).unwrap();
        assert_eq!(packs[0].name, "BeauPack.disabled");
        assert!(!packs[0].enabled);
        assert_eq!(packs[0].enabled_name(), "BeauPack");

        let shaderpacks = dir.path().join("shaderpacks");
        std::fs::create_dir_all(shaderpacks.join("Shader")).unwrap();
        std::fs::create_dir_all(shaderpacks.join("Shader/shaders")).unwrap();
        let packs = scan_packs(&shaderpacks, PackKind::ShaderPack).unwrap();
        assert_eq!(packs.len(), 1);
        assert_eq!(packs[0].kind, PackKind::ShaderPack);
    }
}
