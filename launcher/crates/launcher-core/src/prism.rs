//! Modèle d'une installation Prism Launcher / MultiMC.
//!
//! Ce module lit une racine Prism Launcher (`instances/`, `instgroups.json`,
//! `icons/`, `prismlauncher.cfg`), scanne chaque instance (`instance.cfg` +
//! `mmc-pack.json`) et expose les métadonnées nécessaires à un import complet
//! en une opération. Aucun chemin de compte ni secret n'est lu.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::instances::InstanceSummary;
use crate::SUPPORTED_VERSION;

/// Largeur de fenêtre par défaut si `MinecraftWinWidth` est absent ou nul.
const DEFAULT_WIDTH: u32 = 1280;
/// Hauteur de fenêtre par défaut si `MinecraftWinHeight` est absent ou nul.
const DEFAULT_HEIGHT: u32 = 720;
/// Mémoire par défaut sauf si `MaxMemAlloc` est absent ou invalide.
const DEFAULT_MEMORY_MB: u32 = 2048;

/// Valeurs globales de repli tirées de `prismlauncher.cfg` (`MaxMemAlloc`,
/// `MinecraftWinWidth`, `MinecraftWinHeight`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PrismDefaults {
    memory_mb: u32,
    width: u32,
    height: u32,
}

impl Default for PrismDefaults {
    fn default() -> Self {
        Self {
            memory_mb: DEFAULT_MEMORY_MB,
            width: DEFAULT_WIDTH,
            height: DEFAULT_HEIGHT,
        }
    }
}

impl PrismDefaults {
    fn from_config(config: &HashMap<String, String>) -> Self {
        let memory_mb = config
            .get("MaxMemAlloc")
            .and_then(|v| v.trim().parse::<u32>().ok())
            .filter(|v| *v >= 256)
            .unwrap_or(DEFAULT_MEMORY_MB);
        let width = parse_positive_dimension(config, "MinecraftWinWidth", DEFAULT_WIDTH);
        let height = parse_positive_dimension(config, "MinecraftWinHeight", DEFAULT_HEIGHT);
        Self {
            memory_mb,
            width,
            height,
        }
    }
}

/// Extensions d'icônes acceptées dans `icons/`.
const ICON_EXTENSIONS: [&str; 4] = ["png", "webp", "jpg", "jpeg"];

/// Informations de modpack géré (Modrinth, CurseForge…) extraites de
/// `instance.cfg` (`ManagedPack*`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrismManagedPack {
    /// Type de gestionnaire (`modrinth`, `curseforge`…).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Identifiant du modpack chez le fournisseur.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Nom lisible du modpack.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Identifiant de la version installée.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version_id: Option<String>,
    /// Nom lisible de la version installée.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version_name: Option<String>,
    /// URL de référence du modpack (si fournie).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// Métadonnées extraites d'une instance Prism Launcher / MultiMC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrismInstanceInfo {
    /// Dossier de l'instance dans l'installation Prism.
    pub source: PathBuf,
    /// Nom du dossier d'instance (clé utilisée dans `instgroups.json`).
    pub folder_name: String,
    /// Nom affiché (`name`, repli sur le nom du dossier).
    pub name: String,
    /// Groupe d'organisation (`instgroups.json` prioritaire, sinon `group`).
    pub group: String,
    /// Notes libres.
    pub notes: String,
    /// Version Minecraft (`net.minecraft`, sinon `IntendedVersion`).
    pub mc_version: String,
    /// Loader détecté (`vanilla`, `fabric 0.16.9`, `neoforge 21.1.77`…).
    pub loader: String,
    /// Mémoire maximale en Mo (minimum 256, défaut 2048).
    pub memory_mb: u32,
    /// Largeur de fenêtre (`MinecraftWinWidth` si > 0, sinon 1280).
    pub width: u32,
    /// Hauteur de fenêtre (`MinecraftWinHeight` si > 0, sinon 720).
    pub height: u32,
    /// Arguments JVM (`JvmArgs`).
    pub jvm_args: Vec<String>,
    /// Arguments de jeu (`MinecraftArgs`, vide si absent).
    pub game_args: Vec<String>,
    /// Valeur brute de `iconKey` (champ libre si l'icône n'est pas trouvée).
    pub icon_key: Option<String>,
    /// Fichier d'icône régulier trouvé dans `icons/` ou `icon.png` local.
    pub icon_path: Option<PathBuf>,
    /// Chemin Java (`JavaPath`) déclaré par l'instance.
    pub java_path: Option<PathBuf>,
    /// Modpack géré (`ManagedPack=true`).
    pub managed_pack: Option<PrismManagedPack>,
    /// Dernière utilisation (secondes Unix depuis `lastLaunchTime`, 0 sinon).
    pub last_used: u64,
}

impl PrismInstanceInfo {
    /// Dossier contenant le contenu du jeu : `.minecraft/` (MultiMC/ancien),
    /// `minecraft/` (Prism 1.x), sinon le dossier de l'instance lui-même.
    pub fn game_source(&self) -> PathBuf {
        let legacy = self.source.join(".minecraft");
        if legacy.is_dir() {
            return legacy;
        }
        let modern = self.source.join("minecraft");
        if modern.is_dir() {
            return modern;
        }
        self.source.clone()
    }
}

/// Entrée ignorée lors d'un import en masse d'une installation Prism.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrismBulkSkip {
    /// Dossier (ou chemin source) concerné.
    pub source: PathBuf,
    /// Nom du dossier ou de l'instance ignorée.
    pub name: String,
    /// Raison lisible de l'échec ou de l'ignorance.
    pub reason: String,
}

/// Bilan d'un import en masse d'une installation Prism Launcher.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PrismBulkReport {
    /// Instances importées avec succès (résumés prêts pour l'interface).
    pub imported: Vec<InstanceSummary>,
    /// Entrées ignorées avec leur raison.
    pub skipped: Vec<PrismBulkSkip>,
}

/// Installation Prism Launcher / MultiMC détectée sur disque.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrismInstallation {
    root: PathBuf,
    config: HashMap<String, String>,
    groups: HashMap<String, String>,
    instances_dir: PathBuf,
    icons_dir: PathBuf,
}

impl PrismInstallation {
    /// Résout la racine d'une installation Prism.
    ///
    /// Accepte le dossier contenant directement `instances/` (par exemple
    /// `.../PrismLauncher`) ainsi qu'un dossier parent contenant
    /// `PrismLauncher/instances`.
    pub fn resolve_root(source: &Path) -> Result<PathBuf> {
        if source.join("instances").is_dir() {
            return Ok(source.to_path_buf());
        }
        let nested = source.join("PrismLauncher");
        if nested.join("instances").is_dir() {
            return Ok(nested);
        }
        Err(Error::msg(format!(
            "aucune installation Prism Launcher détectée dans {} (dossier instances/ absent)",
            source.display()
        )))
    }

    /// Détecte et charge une installation Prism (configuration, groupes et
    /// dossiers d'instances/icônes).
    ///
    /// `source` peut être la racine elle-même ou son dossier parent contenant
    /// `PrismLauncher/instances`. Les fichiers annexes absents
    /// (`prismlauncher.cfg`, `instgroups.json`, `icons/`) sont tolérés.
    pub fn detect(source: &Path) -> Result<Self> {
        let root = Self::resolve_root(source)?;
        let config = match std::fs::read_to_string(root.join("prismlauncher.cfg")) {
            Ok(text) => parse_ini(&text),
            Err(_) => HashMap::new(),
        };
        let groups = parse_instgroups_file(&root.join("instgroups.json"));
        let instances_dir = root.join("instances");
        let icons_dir = root.join("icons");
        Ok(Self {
            root,
            config,
            groups,
            instances_dir,
            icons_dir,
        })
    }

    /// Racine de l'installation (dossier contenant `instances/`).
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Dossier des instances (`<racine>/instances`).
    pub fn instances_dir(&self) -> &Path {
        &self.instances_dir
    }

    /// Dossier des icônes (`<racine>/icons`).
    pub fn icons_dir(&self) -> &Path {
        &self.icons_dir
    }

    /// Configuration `prismlauncher.cfg` analysée (clé → valeur).
    pub fn config(&self) -> &HashMap<String, String> {
        &self.config
    }

    /// Valeur d'une clé de `prismlauncher.cfg`, si présente.
    pub fn config_value(&self, key: &str) -> Option<&str> {
        self.config.get(key).map(String::as_str)
    }

    /// Groupe associé à un dossier d'instance par `instgroups.json`.
    pub fn group_for_folder(&self, folder: &str) -> Option<&str> {
        self.groups
            .get(folder)
            .map(String::as_str)
            .filter(|group| !group.trim().is_empty())
    }

    /// Résout `iconKey` vers un fichier régulier de `icons/` avec une
    /// extension autorisée (`.png`, `.webp`, `.jpg`, `.jpeg`).
    ///
    /// Les liens symboliques et les clés contenant un séparateur de chemin
    /// sont refusés.
    pub fn resolve_icon(&self, icon_key: &str) -> Option<PathBuf> {
        resolve_icon_in_dir(&self.icons_dir, icon_key)
    }

    /// Lit les métadonnées d'une instance (`instance.cfg` + `mmc-pack.json`)
    /// en appliquant les groupes de l'installation et ses icônes.
    pub fn read_instance(&self, dir: &Path) -> Result<PrismInstanceInfo> {
        let folder = dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("instance");
        let group_override = self.group_for_folder(folder);
        let icon_dirs = [self.icons_dir.clone()];
        let defaults = PrismDefaults::from_config(&self.config);
        read_prism_instance(dir, folder, group_override, &icon_dirs, defaults)
    }

    /// Scanne le dossier `instances/` de l'installation.
    ///
    /// Renvoie la liste triée des instances valides et celle des entrées
    /// candidates invalides (raison lisible). Les dossiers cachés (`.tmp*`
    /// compris), les liens symboliques et les dossiers qui ne ressemblent pas
    /// à une instance sont ignorés silencieusement.
    pub fn scan_instances(&self) -> Result<(Vec<PrismInstanceInfo>, Vec<PrismBulkSkip>)> {
        let entries = std::fs::read_dir(&self.instances_dir)
            .map_err(|e| Error::io(&self.instances_dir, e))?;
        let mut candidates: Vec<(String, PathBuf)> = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|e| Error::io(&self.instances_dir, e))?;
            let file_type = entry.file_type().map_err(|e| Error::io(entry.path(), e))?;
            if !file_type.is_dir() || file_type.is_symlink() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if name.is_empty() || name.starts_with('.') || name.starts_with(".tmp") {
                continue;
            }
            let dir = entry.path();
            let looks_like_instance = dir.join("instance.cfg").is_file()
                || dir.join("mmc-pack.json").is_file()
                || dir.join("minecraft").is_dir()
                || dir.join(".minecraft").is_dir();
            if !looks_like_instance {
                continue;
            }
            candidates.push((name, dir));
        }
        candidates.sort_by(|a, b| a.0.cmp(&b.0));

        let mut infos = Vec::new();
        let mut skipped = Vec::new();
        for (name, dir) in candidates {
            match self.read_instance(&dir) {
                Ok(info) => infos.push(info),
                Err(error) => skipped.push(PrismBulkSkip {
                    source: dir,
                    name,
                    reason: format!("{error}"),
                }),
            }
        }
        Ok((infos, skipped))
    }
}

/// Lit les métadonnées d'une instance avec un contexte Prism optionnel.
fn read_prism_instance(
    source: &Path,
    folder_name: &str,
    group_override: Option<&str>,
    icon_dirs: &[PathBuf],
    defaults: PrismDefaults,
) -> Result<PrismInstanceInfo> {
    if !source.is_dir() {
        return Err(Error::msg(format!(
            "dossier d'instance Prism introuvable : {}",
            source.display()
        )));
    }
    let cfg_path = source.join("instance.cfg");
    if !cfg_path.is_file() {
        return Err(Error::msg(format!(
            "fichier instance.cfg absent dans {}",
            source.display()
        )));
    }
    let cfg = parse_ini(&read_text(&cfg_path)?);
    let pack = parse_mmc_pack(&source.join("mmc-pack.json"))?;

    let name = cfg
        .get("name")
        .map(String::as_str)
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| folder_name.to_string());
    let mc_version = pack
        .mc_version
        .clone()
        .filter(|v| !v.trim().is_empty())
        .or_else(|| {
            cfg.get("IntendedVersion")
                .cloned()
                .filter(|v| !v.trim().is_empty())
        })
        .unwrap_or_else(|| SUPPORTED_VERSION.to_string());
    let loader = if pack.loader.trim().is_empty() {
        "vanilla".to_string()
    } else {
        pack.loader.clone()
    };
    let memory_mb = cfg
        .get("MaxMemAlloc")
        .and_then(|v| v.trim().parse::<u32>().ok())
        .filter(|v| *v >= 256)
        .unwrap_or(defaults.memory_mb);
    let width = parse_positive_dimension(&cfg, "MinecraftWinWidth", defaults.width);
    let height = parse_positive_dimension(&cfg, "MinecraftWinHeight", defaults.height);
    let jvm_args = cfg
        .get("JvmArgs")
        .map(|args| split_args(args))
        .unwrap_or_default();
    let game_args = cfg
        .get("MinecraftArgs")
        .map(|args| split_args(args))
        .unwrap_or_default();
    let notes = cfg.get("notes").cloned().unwrap_or_default();
    let group = group_override
        .map(str::to_string)
        .filter(|g| !g.trim().is_empty())
        .or_else(|| cfg.get("group").cloned().filter(|g| !g.trim().is_empty()))
        .unwrap_or_default();

    let icon_key = cfg
        .get("iconKey")
        .map(|k| k.trim())
        .filter(|k| !k.is_empty())
        .map(str::to_string);
    let mut icon_path = icon_key
        .as_deref()
        .and_then(|key| resolve_icon_in_dirs(icon_dirs, key));
    if icon_path.is_none() {
        let local = source.join("icon.png");
        if is_regular_file(&local) {
            icon_path = Some(local);
        }
    }

    let java_path = cfg
        .get("JavaPath")
        .map(|p| p.trim())
        .filter(|p| !p.is_empty())
        .map(PathBuf::from);

    let managed_pack = if cfg
        .get("ManagedPack")
        .map(|v| v.trim().eq_ignore_ascii_case("true"))
        .unwrap_or(false)
    {
        Some(PrismManagedPack {
            kind: cfg_non_empty(&cfg, "ManagedPackType"),
            id: cfg_non_empty(&cfg, "ManagedPackID"),
            name: cfg_non_empty(&cfg, "ManagedPackName"),
            version_id: cfg_non_empty(&cfg, "ManagedPackVersionID"),
            version_name: cfg_non_empty(&cfg, "ManagedPackVersionName"),
            url: cfg_non_empty(&cfg, "ManagedPackURL"),
        })
    } else {
        None
    };

    let last_used = cfg
        .get("lastLaunchTime")
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map(|millis| millis / 1000)
        .unwrap_or(0);

    Ok(PrismInstanceInfo {
        source: source.to_path_buf(),
        folder_name: folder_name.to_string(),
        name,
        group,
        notes,
        mc_version,
        loader,
        memory_mb,
        width,
        height,
        jvm_args,
        game_args,
        icon_key,
        icon_path,
        java_path,
        managed_pack,
        last_used,
    })
}

/// Lit une valeur non vide de `instance.cfg` (chaîne vide → `None`).
fn cfg_non_empty(cfg: &HashMap<String, String>, key: &str) -> Option<String> {
    cfg.get(key)
        .map(|v| v.trim())
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

/// Lit une dimension positive (`> 0`), sinon la valeur par défaut.
fn parse_positive_dimension(cfg: &HashMap<String, String>, key: &str, default: u32) -> u32 {
    cfg.get(key)
        .and_then(|v| v.trim().parse::<u32>().ok())
        .filter(|v| *v > 0)
        .unwrap_or(default)
}

/// Vrai si `path` est un fichier régulier (jamais un lien symbolique).
fn is_regular_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .map(|meta| meta.file_type().is_file())
        .unwrap_or(false)
}

/// Résout `iconKey` dans une liste de dossiers `icons/` (premier trouvé).
pub(crate) fn resolve_icon_in_dirs(icon_dirs: &[PathBuf], icon_key: &str) -> Option<PathBuf> {
    icon_dirs
        .iter()
        .find_map(|dir| resolve_icon_in_dir(dir, icon_key))
}

/// Résout `iconKey` dans un dossier `icons/` donné.
///
/// Seul un nom de fichier simple est accepté : aucun séparateur, aucune
/// composante `..`, et le résultat doit être un fichier régulier (les liens
/// symboliques sont ignorés).
fn resolve_icon_in_dir(icons_dir: &Path, icon_key: &str) -> Option<PathBuf> {
    let key = icon_key.trim();
    if key.is_empty()
        || key.contains('\0')
        || key == "."
        || key == ".."
        || key.contains('/')
        || key.contains('\\')
    {
        return None;
    }
    let mut components = Path::new(key).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => {}
        _ => return None,
    }
    for extension in ICON_EXTENSIONS {
        let candidate = icons_dir.join(format!("{key}.{extension}"));
        if is_regular_file(&candidate) {
            return Some(candidate);
        }
    }
    None
}

/// Analyse un fichier `instgroups.json` et renvoie dossier d'instance → groupe.
///
/// Fichier absent ou JSON invalide → table vide (l'import reste possible).
pub(crate) fn parse_instgroups_file(path: &Path) -> HashMap<String, String> {
    let mut groups = HashMap::new();
    let Ok(bytes) = std::fs::read(path) else {
        return groups;
    };
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return groups;
    };
    let Some(object) = value.get("groups").and_then(|v| v.as_object()) else {
        return groups;
    };
    for (group_name, group) in object {
        let Some(instances) = group.get("instances").and_then(|v| v.as_array()) else {
            continue;
        };
        for folder in instances.iter().filter_map(|v| v.as_str()) {
            if !folder.trim().is_empty() {
                groups.insert(folder.to_string(), group_name.clone());
            }
        }
    }
    groups
}

/// Importe les fichiers de configuration Prism (INI simple).
///
/// Les sections `[Section]` sont ignorées : seules les paires `clé = valeur`
/// sont conservées (les valeurs sont rognées).
pub(crate) fn parse_ini(text: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty()
            || line.starts_with('#')
            || line.starts_with(';')
            || line.starts_with('[')
        {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            map.insert(key.trim().to_string(), value.trim().to_string());
        }
    }
    map
}

/// Informations extraites de `mmc-pack.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct MmcPackInfo {
    /// Version Minecraft (`net.minecraft`).
    pub(crate) mc_version: Option<String>,
    /// Loader détecté (`vanilla` par défaut).
    pub(crate) loader: String,
}

/// Analyse `mmc-pack.json` (absent → vanilla sans version).
pub(crate) fn parse_mmc_pack(path: &Path) -> Result<MmcPackInfo> {
    if !path.is_file() {
        return Ok(MmcPackInfo {
            mc_version: None,
            loader: "vanilla".to_string(),
        });
    }
    let text = read_text(path)?;
    let value: serde_json::Value = serde_json::from_str(&text).map_err(|source| Error::Json {
        path: path.to_path_buf(),
        source,
    })?;
    let mut info = MmcPackInfo {
        mc_version: None,
        loader: "vanilla".to_string(),
    };
    if let Some(components) = value.get("components").and_then(|v| v.as_array()) {
        for component in components {
            let uid = component.get("uid").and_then(|v| v.as_str()).unwrap_or("");
            let version = component
                .get("version")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            match uid {
                "net.minecraft" => info.mc_version = Some(version.to_string()),
                "net.fabricmc.fabric-loader" => {
                    info.loader = loader_label("fabric", version);
                }
                "org.quiltmc.quilt-loader" => {
                    info.loader = loader_label("quilt", version);
                }
                "net.minecraftforge" => {
                    info.loader = loader_label("forge", version);
                }
                "net.neoforged" => {
                    info.loader = loader_label("neoforge", version);
                }
                "com.mumfrey.liteloader" => {
                    info.loader = loader_label("liteloader", version);
                }
                _ => {}
            }
        }
    }
    Ok(info)
}

/// Formate un loader avec sa version (`fabric 0.16.9`, ou `fabric` si vide).
fn loader_label(name: &str, version: &str) -> String {
    if version.is_empty() {
        name.to_string()
    } else {
        format!("{name} {version}")
    }
}

/// Découpe grossière d'une ligne d'arguments (guillemets simples/doubles).
pub(crate) fn split_args(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    for c in text.chars() {
        match (quote, c) {
            (Some(q), ch) if ch == q => quote = None,
            (Some(_), ch) => current.push(ch),
            (None, '"') | (None, '\'') => quote = Some(c),
            (None, ch) if ch.is_whitespace() => {
                if !current.is_empty() {
                    out.push(std::mem::take(&mut current));
                }
            }
            (None, ch) => current.push(ch),
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

/// Lit un fichier texte UTF-8.
pub(crate) fn read_text(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path).map_err(|e| Error::io(path, e))?;
    String::from_utf8(bytes)
        .map_err(|e| Error::msg(format!("{} n'est pas UTF-8 : {e}", path.display())))
}

/// Construit le contexte d'un import unitaire à partir d'un dossier d'instance
/// situé ou non dans une installation Prism.
///
/// Détecte le parent contenant `instgroups.json`/`icons/` et la racine
/// `PrismLauncher/instances/...` éventuelle.
pub(crate) fn read_import_instance(source: &Path) -> Result<PrismInstanceInfo> {
    let folder = source
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("instance");
    let mut icon_dirs: Vec<PathBuf> = Vec::new();
    let mut group_override: Option<String> = None;
    let mut defaults = PrismDefaults::default();

    if let Some(parent) = source.parent() {
        // Le parent contient-il directement `instgroups.json` / `icons/` ?
        let direct_groups = parse_instgroups_file(&parent.join("instgroups.json"));
        if let Some(group) = direct_groups.get(folder).filter(|g| !g.trim().is_empty()) {
            group_override = Some(group.clone());
        }
        let direct_icons = parent.join("icons");
        if direct_icons.is_dir() {
            icon_dirs.push(direct_icons);
        }
        // Le parent est-il le dossier `instances/` d'une racine Prism ?
        let root_candidate = parent.parent().and_then(|grandparent| {
            PrismInstallation::resolve_root(grandparent)
                .ok()
                .filter(|root| root.join("instances") == *parent)
        });
        if let Some(root) = root_candidate {
            let root_icons = root.join("icons");
            if root_icons.is_dir() {
                icon_dirs.push(root_icons);
            }
            let groups = parse_instgroups_file(&root.join("instgroups.json"));
            if let Some(group) = groups.get(folder).filter(|g| !g.trim().is_empty()) {
                group_override = Some(group.clone());
            }
            if let Ok(text) = std::fs::read_to_string(root.join("prismlauncher.cfg")) {
                defaults = PrismDefaults::from_config(&parse_ini(&text));
            }
        }
    }
    icon_dirs.dedup();
    read_prism_instance(
        source,
        folder,
        group_override.as_deref(),
        &icon_dirs,
        defaults,
    )
}
