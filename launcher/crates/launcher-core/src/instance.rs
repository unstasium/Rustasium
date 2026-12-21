//! Instance de jeu : `instances/<id>/instance.json`.
//!
//! Le format est rétrocompatible avec l'ancienne instance unique
//! `instances/1.20.1/instance.json` : les champs multi-instances (nom,
//! version, loader, icône, groupe, notes, dates) sont optionnels et prennent
//! des valeurs par défaut à la lecture d'un fichier historique.
//!
//! Le contenu du jeu vit dans `instances/<id>/game/` (mods, saves,
//! resourcepacks, shaderpacks, logs…).

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::paths::{validate_username, LauncherPaths};
use crate::prism::PrismManagedPack;
use crate::SUPPORTED_VERSION;

/// Nom du fichier de configuration d'une instance.
pub const INSTANCE_FILE: &str = "instance.json";

/// Alias de [`PrismManagedPack`] : métadonnées de modpack géré d'une instance.
pub type ManagedPackInfo = PrismManagedPack;

/// Configuration persistée d'une instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Instance {
    /// Mémoire maximale en Mo.
    #[serde(default = "default_memory")]
    pub memory_mb: u32,
    /// Largeur de fenêtre (0 = valeur du jeu).
    #[serde(default = "default_width")]
    pub width: u32,
    /// Hauteur de fenêtre (0 = valeur du jeu).
    #[serde(default = "default_height")]
    pub height: u32,
    /// Arguments JVM supplémentaires.
    #[serde(default)]
    pub jvm_args: Vec<String>,
    /// Arguments de jeu supplémentaires.
    #[serde(default)]
    pub game_args: Vec<String>,
    /// Pseudo hors ligne utilisé par défaut.
    #[serde(default = "default_username")]
    pub offline_username: String,
    /// Dossier du jeu, relatif au dossier de l'instance.
    #[serde(default = "default_game_dir")]
    pub dir: String,

    /// Identifiant slug unique (nom du dossier sous `instances/`).
    ///
    /// Vide dans un ancien `instance.json` : il est alors dérivé du nom du
    /// dossier à la lecture. Une instance créée par [`Instance::default`] a
    /// l'identifiant historique `1.20.1`.
    #[serde(default)]
    pub id: String,
    /// Nom affiché (libre, peut contenir des espaces et des accents).
    #[serde(default)]
    pub name: String,
    /// Icône : chemin relatif à l'instance, ou identifiant d'icône Prism.
    #[serde(default)]
    pub icon: Option<String>,
    /// Groupe d'organisation (libre, vide = aucun).
    #[serde(default)]
    pub group: String,
    /// Notes libres affichées dans l'interface.
    #[serde(default)]
    pub notes: String,
    /// Version Minecraft (`1.20.1`, `1.21.4`…).
    #[serde(default)]
    pub mc_version: String,
    /// Loader (`vanilla`, `fabric 0.16.9`, `forge 47.2.0`…).
    #[serde(default)]
    pub loader: String,
    /// Date de création (secondes Unix, 0 = inconnue).
    #[serde(default)]
    pub created_at: u64,
    /// Dernière utilisation (secondes Unix, 0 = jamais).
    #[serde(default)]
    pub last_used: u64,
    /// Temps de jeu cumulé (secondes), mis à jour pendant les sessions.
    #[serde(default)]
    pub play_seconds: u64,
    /// Dernier lancement (secondes Unix, 0 = jamais lancé).
    #[serde(default)]
    pub last_played: u64,
    /// Durée de la dernière session de jeu (secondes).
    #[serde(default)]
    pub last_session_seconds: u64,
    /// Chemin Java propre à l'instance (import Prism `JavaPath`), si défini.
    #[serde(default)]
    pub java_path: Option<PathBuf>,
    /// Modpack géré (Modrinth/CurseForge…) dont l'instance provient.
    #[serde(default)]
    pub managed_pack: Option<PrismManagedPack>,
}

fn default_memory() -> u32 {
    2048
}
fn default_width() -> u32 {
    1280
}
fn default_height() -> u32 {
    720
}
fn default_username() -> String {
    "Player".to_string()
}
fn default_game_dir() -> String {
    "game".to_string()
}
fn default_mc_version() -> String {
    SUPPORTED_VERSION.to_string()
}
fn default_loader() -> String {
    "vanilla".to_string()
}

impl Default for Instance {
    fn default() -> Self {
        Self {
            memory_mb: default_memory(),
            width: default_width(),
            height: default_height(),
            jvm_args: Vec::new(),
            game_args: Vec::new(),
            offline_username: default_username(),
            dir: default_game_dir(),
            id: SUPPORTED_VERSION.to_string(),
            name: format!("Minecraft {SUPPORTED_VERSION}"),
            icon: None,
            group: String::new(),
            notes: String::new(),
            mc_version: default_mc_version(),
            loader: default_loader(),
            created_at: 0,
            last_used: 0,
            play_seconds: 0,
            last_played: 0,
            last_session_seconds: 0,
            java_path: None,
            managed_pack: None,
        }
    }
}

/// Horodatage Unix courant en secondes.
pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl Instance {
    /// Charge l'instance historique (`instances/1.20.1/instance.json`).
    pub fn load(paths: &LauncherPaths) -> Result<Self> {
        Self::load_from_dir(&paths.instance_dir())
    }

    /// Charge une instance depuis un dossier contenant `instance.json`.
    ///
    /// Si l'identifiant est absent du fichier (ancien format), il est dérivé
    /// du nom du dossier.
    pub fn load_from_dir(dir: &Path) -> Result<Self> {
        let path = dir.join(INSTANCE_FILE);
        if !path.exists() {
            return Err(Error::msg(format!(
                "instance absente : {} (lancez `launcher install`)",
                path.display()
            )));
        }
        let bytes = std::fs::read(&path).map_err(|e| Error::io(&path, e))?;
        let text = String::from_utf8(bytes)
            .map_err(|e| Error::msg(format!("instance.json non UTF-8 : {e}")))?;
        let mut instance: Instance =
            serde_json::from_str(&text).map_err(|source| Error::Json { path, source })?;
        if instance.id.trim().is_empty() {
            if let Some(name) = dir.file_name().and_then(|n| n.to_str()) {
                instance.id = name.to_string();
            }
        }
        if instance.name.trim().is_empty() {
            instance.name = instance.id.clone();
        }
        if instance.mc_version.trim().is_empty() {
            instance.mc_version = SUPPORTED_VERSION.to_string();
        }
        if instance.loader.trim().is_empty() {
            instance.loader = default_loader();
        }
        Ok(instance)
    }

    /// Charge l'instance historique, ou la crée avec les valeurs par défaut au
    /// premier lancement (instance.json + arborescence `game/`).
    pub fn load_or_create(paths: &LauncherPaths) -> Result<Self> {
        if paths.instance_json().exists() {
            return Self::load(paths);
        }
        let instance = Self::default();
        instance.save(paths)?;
        instance.ensure_game_dirs(paths)?;
        Ok(instance)
    }

    /// Enregistre l'instance dans le dossier correspondant à son `id`.
    ///
    /// Pour l'identifiant historique `1.20.1`, le chemin reste
    /// `instances/1.20.1/instance.json` : l'API mono-instance est donc
    /// inchangée.
    pub fn save(&self, paths: &LauncherPaths) -> Result<()> {
        self.save_to_dir(&paths.instance_dir_for(&self.effective_id()))
    }

    /// Enregistre l'instance dans un dossier explicite (écriture atomique).
    pub fn save_to_dir(&self, dir: &Path) -> Result<()> {
        self.validate()?;
        std::fs::create_dir_all(dir).map_err(|e| Error::io(dir, e))?;
        let path = dir.join(INSTANCE_FILE);
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| Error::msg(format!("sérialisation de l'instance impossible : {e}")))?;
        let tmp = crate::download::tmp_path(&path);
        std::fs::write(&tmp, json).map_err(|e| Error::io(&tmp, e))?;
        std::fs::rename(&tmp, &path).map_err(|e| Error::io(&path, e))?;
        Ok(())
    }

    /// Vérifie les champs persistés avant écriture.
    pub fn validate(&self) -> Result<()> {
        validate_username(&self.offline_username)?;
        if self.memory_mb < 256 {
            return Err(Error::msg(format!(
                "mémoire trop faible : {} Mo (minimum 256)",
                self.memory_mb
            )));
        }
        validate_game_dir(&self.dir)?;
        validate_instance_id(&self.effective_id())?;
        if self.mc_version.trim().is_empty() {
            return Err(Error::msg("version Minecraft vide"));
        }
        Ok(())
    }

    /// Version Minecraft effective (repli sur `1.20.1` si le champ est vide).
    pub fn effective_version(&self) -> String {
        if self.mc_version.trim().is_empty() {
            SUPPORTED_VERSION.to_string()
        } else {
            self.mc_version.clone()
        }
    }

    /// Identifiant effectif (repli sur `1.20.1` si le champ est vide).
    pub fn effective_id(&self) -> String {
        if self.id.trim().is_empty() {
            SUPPORTED_VERSION.to_string()
        } else {
            self.id.clone()
        }
    }

    /// Dossier de l'instance (absolu).
    pub fn dir(&self, paths: &LauncherPaths) -> PathBuf {
        paths.instance_dir_for(&self.effective_id())
    }

    /// Dossier `game/` de l'instance (chemin absolu).
    pub fn game_dir(&self, paths: &LauncherPaths) -> PathBuf {
        self.dir(paths).join(&self.dir_name())
    }

    /// Nom du dossier de jeu relatif (`dir`, ou `game` si vide).
    fn dir_name(&self) -> String {
        if self.dir.trim().is_empty() {
            default_game_dir()
        } else {
            self.dir.clone()
        }
    }

    /// Dossier `natives/` de l'instance (chemin absolu).
    pub fn natives_dir(&self, paths: &LauncherPaths) -> PathBuf {
        paths.instance_natives_dir_for(&self.effective_id())
    }

    /// Journal `logs/latest.log` de l'instance (chemin absolu).
    pub fn log_path(&self, paths: &LauncherPaths) -> PathBuf {
        paths.instance_log_for(&self.effective_id())
    }

    /// Crée l'arborescence standard du jeu (mods, saves, resourcepacks, logs…).
    pub fn ensure_game_dirs(&self, paths: &LauncherPaths) -> Result<()> {
        let game = self.game_dir(paths);
        for sub in ["mods", "saves", "resourcepacks", "shaderpacks", "logs"] {
            let dir = game.join(sub);
            std::fs::create_dir_all(&dir).map_err(|e| Error::io(&dir, e))?;
        }
        let natives = self.natives_dir(paths);
        std::fs::create_dir_all(&natives).map_err(|e| Error::io(&natives, e))?;
        Ok(())
    }
}

/// Transformer un nom libre en identifiant slug.
///
/// Minuscules ASCII, `[a-z0-9._-]`, séparateurs regroupés en un `-`, sans
/// point ni tiret aux extrémités. Un nom vide ou entièrement non-ASCII donne
/// `instance`.
pub fn slugify(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut last_dash = false;
    for c in name.chars() {
        let c = fold_ascii(c);
        if c.is_ascii_alphanumeric() || c == '_' {
            out.push(c);
            last_dash = false;
        } else if c == '.' {
            // Un slug ne doit jamais contenir « .. » (identifiant invalide).
            if !out.is_empty() && !out.ends_with('.') {
                out.push('.');
            }
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    let out = out.trim_matches(['-', '.']).to_string();
    if out.is_empty() {
        "instance".to_string()
    } else {
        out
    }
}

/// Replie un caractère latin accentué vers son équivalent ASCII minuscule.
///
/// Les autres caractères non-ASCII sont renvoyés tels quels (ils deviennent
/// des séparateurs dans [`slugify`]).
fn fold_ascii(c: char) -> char {
    let lower = c.to_lowercase().next().unwrap_or(c);
    match lower {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'č' => 'c',
        'ď' | 'đ' => 'd',
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' => 'e',
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => 'g',
        'ĥ' | 'ħ' => 'h',
        'ì' | 'í' | 'î' | 'ï' | 'ī' | 'į' | 'ı' => 'i',
        'ĵ' => 'j',
        'ķ' => 'k',
        'ĺ' | 'ļ' | 'ľ' | 'ł' => 'l',
        'ñ' | 'ń' | 'ņ' | 'ň' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' => 'o',
        'ŕ' | 'ŗ' | 'ř' => 'r',
        'ś' | 'ş' | 'š' | 'ß' => 's',
        'ţ' | 'ť' | 'ŧ' => 't',
        'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' | 'ų' => 'u',
        'ŵ' => 'w',
        'ý' | 'ÿ' | 'ŷ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        'æ' => 'e',
        'œ' => 'o',
        _ => lower,
    }
}

/// Valide un identifiant d'instance.
///
/// Règles : 1 à 64 caractères `[A-Za-z0-9._-]`, sans `..`, sans chemin
/// absolu ni séparateur, et ni `.` ni `..`.
pub fn validate_instance_id(id: &str) -> Result<()> {
    let invalid = |reason: &str| {
        Err(Error::msg(format!(
            "identifiant d'instance invalide « {id} » : {reason}"
        )))
    };
    if id.is_empty() {
        return invalid("vide");
    }
    if id.len() > 64 {
        return invalid("64 caractères maximum");
    }
    if id == "." || id == ".." || id.contains("..") {
        return invalid("« .. » interdit");
    }
    if id.starts_with('.') || id.ends_with('.') {
        return invalid("point aux extrémités interdit");
    }
    if Path::new(id).is_absolute()
        || id.contains('/')
        || id.contains('\\')
        || id.chars().any(|c| c == '\0' || c.is_control())
    {
        return invalid("séparateur de chemin interdit");
    }
    if !id
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-')
    {
        return invalid("caractères autorisés : A-Z a-z 0-9 . _ -");
    }
    Ok(())
}

/// Vérifie qu'un chemin relatif ne sort pas du dossier de l'instance.
fn validate_game_dir(dir: &str) -> Result<()> {
    let candidate = Path::new(dir);
    if dir.trim().is_empty()
        || candidate.is_absolute()
        || candidate
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(Error::msg(format!(
            "dossier de jeu invalide « {dir} » : chemin relatif sans « .. » attendu"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aller_retour_instance() {
        let dir = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::new(dir.path());
        let instance = Instance {
            memory_mb: 4096,
            offline_username: "Steve".into(),
            ..Instance::default()
        };
        instance.save(&paths).unwrap();

        let loaded = Instance::load(&paths).unwrap();
        assert_eq!(loaded.memory_mb, 4096);
        assert_eq!(loaded.width, 1280);
        assert_eq!(loaded.offline_username, "Steve");
        assert_eq!(
            loaded.game_dir(&paths),
            dir.path().join("instances/1.20.1/game")
        );
    }

    #[test]
    fn creation_au_premier_lancement() {
        let dir = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::new(dir.path());
        let instance = Instance::load_or_create(&paths).unwrap();
        assert_eq!(instance.memory_mb, 2048);
        assert_eq!(instance.width, 1280);
        assert_eq!(instance.height, 720);
        assert!(paths.instance_json().is_file());
        let game = instance.game_dir(&paths);
        for sub in ["mods", "saves", "resourcepacks", "shaderpacks", "logs"] {
            assert!(game.join(sub).is_dir(), "sous-dossier {sub} absent");
        }
        // Deuxième appel : l'instance existante est relue telle quelle.
        let mut edited = instance.clone();
        edited.memory_mb = 8192;
        edited.save(&paths).unwrap();
        assert_eq!(Instance::load_or_create(&paths).unwrap().memory_mb, 8192);
    }

    #[test]
    fn memoire_trop_faible_rejetee() {
        let dir = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::new(dir.path());
        let instance = Instance {
            memory_mb: 64,
            ..Instance::default()
        };
        assert!(instance.save(&paths).is_err());
    }

    #[test]
    fn pseudo_et_dossier_de_jeu_invalides_rejetes() {
        let dir = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::new(dir.path());
        let mut instance = Instance {
            offline_username: "a".into(),
            ..Instance::default()
        };
        assert!(instance.save(&paths).is_err());
        instance.offline_username = "Steve".into();
        instance.dir = "../evil".into();
        assert!(instance.save(&paths).is_err());
        instance.dir = "/etc".into();
        assert!(instance.save(&paths).is_err());
    }

    #[test]
    fn ancien_manifeste_sans_nouveaux_champs() {
        // Format historique : aucun champ multi-instance.
        let dir = tempfile::tempdir().unwrap();
        let legacy = dir.path().join("instances/1.20.1");
        std::fs::create_dir_all(&legacy).unwrap();
        std::fs::write(
            legacy.join(INSTANCE_FILE),
            r#"{"memory_mb":3072,"width":1280,"height":720,"jvm_args":[],"game_args":[],"offline_username":"Alex","dir":"game"}"#,
        )
        .unwrap();
        let paths = LauncherPaths::new(dir.path());
        let instance = Instance::load(&paths).unwrap();
        assert_eq!(instance.id, "1.20.1");
        assert_eq!(instance.mc_version, SUPPORTED_VERSION);
        assert_eq!(instance.loader, "vanilla");
        assert_eq!(instance.memory_mb, 3072);
        // Le dossier historique est toujours celui de la compatibilité.
        assert_eq!(
            instance.game_dir(&paths),
            dir.path().join("instances/1.20.1/game")
        );
    }

    #[test]
    fn identifiant_derive_du_dossier() {
        let dir = tempfile::tempdir().unwrap();
        let custom = dir.path().join("instances/mon-pack");
        std::fs::create_dir_all(&custom).unwrap();
        std::fs::write(custom.join(INSTANCE_FILE), "{}").unwrap();
        let instance = Instance::load_from_dir(&custom).unwrap();
        assert_eq!(instance.id, "mon-pack");
        assert_eq!(instance.name, "mon-pack");
    }

    #[test]
    fn slugs_et_validation() {
        assert_eq!(slugify("Mon Pack 1.20.1"), "mon-pack-1.20.1");
        assert_eq!(slugify("  été / été  "), "ete-ete");
        assert_eq!(slugify("__déjà__"), "__deja__");
        assert_eq!(slugify("Pack Démo"), "pack-demo");
        assert_eq!(slugify("a..b"), "a.b");
        assert_eq!(slugify("A_b.c"), "a_b.c");
        assert!(validate_instance_id(&slugify("a..b")).is_ok());

        assert!(validate_instance_id("1.20.1").is_ok());
        assert!(validate_instance_id("mon-pack_2").is_ok());
        assert!(validate_instance_id("").is_err());
        assert!(validate_instance_id("..").is_err());
        assert!(validate_instance_id("a..b").is_err());
        assert!(validate_instance_id("../evil").is_err());
        assert!(validate_instance_id("/etc").is_err());
        assert!(validate_instance_id("a/b").is_err());
        assert!(validate_instance_id("a b").is_err());
        assert!(validate_instance_id(".cache").is_err());
        assert!(validate_instance_id(&"a".repeat(65)).is_err());
    }

    #[test]
    fn identifiants_multi_instances() {
        let dir = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::new(dir.path());
        let instance = Instance {
            id: "mon-pack".into(),
            name: "Mon pack".into(),
            mc_version: "1.21.4".into(),
            loader: "fabric 0.16.9".into(),
            ..Instance::default()
        };
        instance.save(&paths).unwrap();
        assert!(paths.instance_json_for("mon-pack").is_file());
        assert_eq!(
            instance.game_dir(&paths),
            dir.path().join("instances/mon-pack/game")
        );
        assert_eq!(
            instance.log_path(&paths),
            dir.path().join("instances/mon-pack/game/logs/latest.log")
        );
        let loaded = Instance::load_from_dir(&paths.instance_dir_for("mon-pack")).unwrap();
        assert_eq!(loaded.mc_version, "1.21.4");
        assert_eq!(loaded.loader, "fabric 0.16.9");
    }

    #[test]
    fn temps_de_jeu_persiste_et_ancien_format_zero() {
        let dir = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::new(dir.path());
        let legacy = dir.path().join("instances/1.20.1");
        std::fs::create_dir_all(&legacy).unwrap();
        std::fs::write(
            legacy.join(INSTANCE_FILE),
            r#"{"memory_mb":2048,"offline_username":"Alex"}"#,
        )
        .unwrap();
        assert_eq!(Instance::load(&paths).unwrap().play_seconds, 0);

        let instance = Instance {
            play_seconds: 4321,
            last_played: 1_700_000_000,
            last_session_seconds: 125,
            ..Instance::default()
        };
        instance.save(&paths).unwrap();
        let loaded = Instance::load(&paths).unwrap();
        assert_eq!(loaded.play_seconds, 4321);
        assert_eq!(loaded.last_played, 1_700_000_000);
        assert_eq!(loaded.last_session_seconds, 125);
        let manager = crate::instances::InstanceManager::new(paths.clone());
        let summary = manager.list().unwrap().into_iter().next().unwrap();
        assert_eq!(summary.play_seconds, 4321);
        assert_eq!(summary.last_played, 1_700_000_000);
        assert_eq!(summary.last_session_seconds, 125);
        let copy = manager.duplicate("1.20.1", Some("Copie")).unwrap();
        assert_eq!(copy.play_seconds, 0);
        assert_eq!(copy.last_played, 0);
        assert_eq!(copy.last_session_seconds, 0);
    }
}
