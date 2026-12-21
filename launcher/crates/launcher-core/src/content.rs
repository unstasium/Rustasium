//! Gestion des mondes et des captures d'écran d'une instance.
//!
//! Ce module est volontairement **pur** (aucune dépendance à l'interface) et
//! travaille sur le dossier de jeu d'une instance (par exemple
//! `instances/1.20.1/game`) :
//!
//! * [`scan_worlds`] liste les mondes de `saves/` (sous-dossiers directs non
//!   cachés contenant un fichier régulier `level.dat`) ;
//! * [`backup_world`] crée une archive ZIP Deflate d'un monde dans
//!   `<backup_root>/<monde>/<monde>-<horodatage_unix>.zip` (suffixe `-1`,
//!   `-2`… en cas de collision dans la même seconde). Les chemins de
//!   l'archive sont relatifs au dossier du monde ; les liens symboliques et
//!   le fichier `session.lock` à la racine du monde sont exclus ;
//! * [`list_world_backups`] et [`delete_world_backup`] gèrent ces archives ;
//! * [`restore_world_backup`] valide toutes les entrées de l'archive (aucun
//!   chemin hors archive, aucun lien symbolique, aucun type spécial), extrait
//!   le monde dans un dossier temporaire caché sous `saves/`, puis remplace
//!   `saves/<monde>`. Si le monde cible existe déjà, il est d'abord renommé
//!   en `saves/.mcrs-avant-restauration-<horodatage>` (dossier caché, donc
//!   ignoré par [`scan_worlds`]) et son chemin est renvoyé dans
//!   [`RestoreOutcome::previous`] ;
//! * [`delete_world`] supprime récursivement un monde de `saves/` ;
//! * [`scan_screenshots`] et [`delete_screenshot`] gèrent `screenshots/`
//!   (fichiers `.png`, `.jpg` et `.jpeg`, extension insensible à la casse).
//!
//! Toutes les opérations sur un monde ou une capture valident strictement
//! leur nom (nom simple, sans séparateur, sans `..`, sans caractère de
//! contrôle) et refusent les liens symboliques, afin de ne jamais sortir de
//! `saves/` ou de `screenshots/`.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::error::{Error, Result};

/// Nom du sous-dossier des mondes, relatif à la racine du jeu.
pub const SAVES_DIR: &str = "saves";

/// Nom du sous-dossier des captures d'écran, relatif à la racine du jeu.
pub const SCREENSHOTS_DIR: &str = "screenshots";

/// Nom du fichier de niveau présent à la racine de chaque monde.
pub const LEVEL_DAT: &str = "level.dat";

/// Nom de l'icône optionnelle d'un monde.
pub const WORLD_ICON: &str = "icon.png";

/// Préfixe des dossiers cachés créés lors d'une restauration (ancien monde
/// conservé et dossier temporaire d'extraction).
const RESTORE_PREFIX: &str = ".mcrs-";

/// Informations sur un monde détecté dans `saves/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorldInfo {
    /// Nom du dossier du monde (simple nom sous `saves/`).
    pub name: String,
    /// Chemin du dossier du monde (`<jeu>/saves/<name>`).
    pub path: PathBuf,
    /// Taille totale récursive en octets, sans suivre les liens symboliques.
    pub size_bytes: u64,
    /// Date de modification la plus récente du dossier et de son contenu
    /// (secondes depuis l'époque Unix).
    pub modified: u64,
    /// `true` si une icône régulière `icon.png` est présente.
    pub has_icon: bool,
    /// Chemin de l'icône `icon.png` si elle est présente.
    pub icon_path: Option<PathBuf>,
    /// Nombre de fichiers réguliers contenus dans le monde (récursif).
    pub file_count: u64,
}

/// Informations sur une capture d'écran détectée dans `screenshots/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenshotInfo {
    /// Nom de fichier simple (sous `screenshots/`).
    pub name: String,
    /// Chemin complet du fichier.
    pub path: PathBuf,
    /// Taille du fichier en octets.
    pub size_bytes: u64,
    /// Date de modification (secondes depuis l'époque Unix).
    pub modified: u64,
}

/// Métadonnées d'une sauvegarde ZIP de monde.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorldBackup {
    /// Nom du monde sauvegardé.
    pub world: String,
    /// Chemin de l'archive ZIP.
    pub path: PathBuf,
    /// Taille de l'archive en octets.
    pub size_bytes: u64,
    /// Date de modification de l'archive (secondes depuis l'époque Unix).
    pub modified: u64,
}

/// Résultat d'une restauration de sauvegarde de monde.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreOutcome {
    /// Nom du monde restauré.
    pub world: String,
    /// Dossier final du monde restauré (`<jeu>/saves/<world>`).
    pub path: PathBuf,
    /// Ancien dossier du monde, déplacé dans un dossier caché de `saves/`
    /// s'il existait avant la restauration.
    pub previous: Option<PathBuf>,
    /// Nombre de fichiers réguliers extraits de l'archive.
    pub files_restored: u64,
}

/// Valide un nom de monde (nom simple de dossier sous `saves/`).
///
/// Sont refusés : chaîne vide ou composée uniquement d'espaces, `.` et `..`,
/// noms commençant par `.` (dossiers cachés réservés aux opérations internes),
/// séparateurs `/` et `\`, chemins absolus, caractères de contrôle (dont
/// `\0`) et tout nom qui ne forme pas un unique composant `Normal`.
pub fn validate_world_name(name: &str) -> Result<()> {
    validate_simple_name(name, "nom de monde", true)
}

/// Valide un nom de fichier de capture d'écran (nom simple sous
/// `screenshots/`).
///
/// Sont refusés : chaîne vide ou composée uniquement d'espaces, `.` et `..`,
/// séparateurs `/` et `\`, chemins absolus, caractères de contrôle (dont
/// `\0`) et tout nom qui ne forme pas un unique composant `Normal`.
pub fn validate_screenshot_name(file_name: &str) -> Result<()> {
    validate_simple_name(file_name, "nom de capture", false)
}

fn validate_simple_name(name: &str, what: &str, reject_hidden: bool) -> Result<()> {
    let invalid = |reason: &str| Err(Error::msg(format!("{what} invalide « {name} » : {reason}")));
    if name.is_empty() {
        return invalid("vide");
    }
    if name.trim().is_empty() {
        return invalid("espaces uniquement");
    }
    if name == "." || name == ".." {
        return invalid("« . » et « .. » interdits");
    }
    if reject_hidden && name.starts_with('.') {
        return invalid("les dossiers cachés (commençant par « . ») sont réservés");
    }
    if name.contains('/') || name.contains('\\') {
        return invalid("séparateur de chemin interdit");
    }
    if name.contains('\0') || name.chars().any(|c| c.is_control()) {
        return invalid("caractère de contrôle interdit");
    }
    if Path::new(name).is_absolute() {
        return invalid("chemin absolu interdit");
    }
    let mut components = Path::new(name).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => Ok(()),
        _ => invalid("nom simple attendu"),
    }
}

/// Calcule la taille récursive d'un dossier de monde en octets, sans suivre
/// les liens symboliques.
///
/// Refuse si `world_dir` est un lien symbolique ou n'est pas un dossier.
pub fn world_size(world_dir: &Path) -> Result<u64> {
    let meta = std::fs::symlink_metadata(world_dir).map_err(|e| Error::io(world_dir, e))?;
    if meta.file_type().is_symlink() {
        return Err(Error::msg(format!(
            "dossier de monde refusé : {} est un lien symbolique",
            world_dir.display()
        )));
    }
    if !meta.is_dir() {
        return Err(Error::msg(format!(
            "dossier de monde invalide : {} n'est pas un dossier",
            world_dir.display()
        )));
    }
    Ok(tree_stats(world_dir)?.size_bytes)
}

/// Scanne `saves/` et renvoie les mondes détectés.
///
/// Seuls les sous-dossiers directs de `saves/` dont le nom est valide, non
/// caché et qui contiennent un fichier régulier `level.dat` (jamais un lien
/// symbolique) sont retenus. Les liens symboliques et les fichiers simples
/// sont ignorés. Le résultat est trié par date de modification décroissante
/// puis par nom croissant. Si `saves/` est absent, la liste est vide.
pub fn scan_worlds(game_dir: &Path) -> Result<Vec<WorldInfo>> {
    let saves = match existing_dir(&game_dir.join(SAVES_DIR), "dossier des mondes")? {
        Some(dir) => dir,
        None => return Ok(Vec::new()),
    };
    let entries = std::fs::read_dir(&saves).map_err(|e| Error::io(&saves, e))?;
    let mut worlds = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| Error::io(&saves, e))?;
        let name = match entry.file_name().into_string() {
            Ok(name) => name,
            Err(_) => continue,
        };
        if validate_world_name(&name).is_err() {
            continue;
        }
        let path = entry.path();
        let file_type = match entry.file_type() {
            Ok(file_type) => file_type,
            Err(_) => continue,
        };
        if file_type.is_symlink() || !file_type.is_dir() {
            continue;
        }
        if !has_regular_level_dat(&path) {
            continue;
        }
        let stats = tree_stats(&path)?;
        let icon = path.join(WORLD_ICON);
        let has_icon = is_regular_file_no_symlink(&icon);
        let icon_path = has_icon.then_some(icon);
        worlds.push(WorldInfo {
            name,
            path,
            size_bytes: stats.size_bytes,
            modified: stats.modified,
            has_icon,
            icon_path,
            file_count: stats.files,
        });
    }
    worlds.sort_by(|a, b| {
        b.modified
            .cmp(&a.modified)
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(worlds)
}

/// Sauvegarde un monde dans une archive ZIP.
///
/// L'archive est créée sous `<backup_root>/<world>/<world>-<horodatage>.zip`
/// (horodatage en secondes Unix, suffixe `-1`, `-2`… si le nom est déjà pris).
/// Les dossiers manquants sont créés. Les chemins dans l'archive sont
/// relatifs au dossier du monde, compressés en Deflate ; les liens
/// symboliques et `session.lock` à la racine sont exclus. Le monde doit
/// exister sous `saves/` (dossier régulier non lien avec `level.dat`
/// régulier).
pub fn backup_world(game_dir: &Path, world: &str, backup_root: &Path) -> Result<WorldBackup> {
    let world_dir = require_world_dir(game_dir, world)?;
    std::fs::create_dir_all(backup_root).map_err(|e| Error::io(backup_root, e))?;
    let backup_dir = backup_root.join(world);
    std::fs::create_dir_all(&backup_dir).map_err(|e| Error::io(&backup_dir, e))?;
    let dir_meta = std::fs::symlink_metadata(&backup_dir).map_err(|e| Error::io(&backup_dir, e))?;
    if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
        return Err(Error::msg(format!(
            "dossier de sauvegardes refusé : {} est un lien symbolique ou n'est pas un dossier",
            backup_dir.display()
        )));
    }

    let timestamp = now_unix();
    let mut created: Option<(PathBuf, File)> = None;
    for attempt in 0..1000u32 {
        let file_name = if attempt == 0 {
            format!("{world}-{timestamp}.zip")
        } else {
            format!("{world}-{timestamp}-{attempt}.zip")
        };
        let dest = backup_dir.join(file_name);
        match OpenOptions::new().write(true).create_new(true).open(&dest) {
            Ok(file) => {
                created = Some((dest, file));
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(Error::io(&dest, e)),
        }
    }
    let Some((dest, file)) = created else {
        return Err(Error::msg(format!(
            "impossible de choisir un nom de sauvegarde unique pour « {world} » dans {}",
            backup_dir.display()
        )));
    };

    let result = (|| -> Result<()> {
        let mut writer = zip::ZipWriter::new(file);
        zip_add_world_tree(&mut writer, &world_dir, &world_dir, &dest)?;
        writer.finish().map_err(|source| Error::Zip {
            path: dest.clone(),
            source,
        })?;
        Ok(())
    })();
    if let Err(error) = result {
        let _ = std::fs::remove_file(&dest);
        return Err(error);
    }

    let meta = std::fs::symlink_metadata(&dest).map_err(|e| Error::io(&dest, e))?;
    Ok(WorldBackup {
        world: world.to_string(),
        path: dest,
        size_bytes: meta.len(),
        modified: modified_secs(&meta),
    })
}

/// Liste les sauvegardes ZIP d'un monde, de la plus récente à la plus
/// ancienne (puis par nom croissant).
///
/// Seuls les fichiers réguliers portant l'extension `.zip` (insensible à la
/// casse) et ouvrables comme archives ZIP sont retenus ; les liens
/// symboliques, dossiers, fichiers non ZIP et archives illisibles sont
/// ignorés. Un dossier de sauvegardes absent donne une liste vide.
pub fn list_world_backups(backup_root: &Path, world: &str) -> Result<Vec<WorldBackup>> {
    validate_world_name(world)?;
    let world_dir = match existing_dir(&backup_root.join(world), "dossier de sauvegardes")? {
        Some(dir) => dir,
        None => return Ok(Vec::new()),
    };
    let entries = std::fs::read_dir(&world_dir).map_err(|e| Error::io(&world_dir, e))?;
    let mut backups = Vec::new();
    for entry in entries {
        let Ok(entry) = entry else { continue };
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        if !lower.ends_with(".zip") {
            continue;
        }
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() || !file_type.is_file() {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_file() {
            continue;
        }
        let Ok(file) = File::open(&path) else {
            continue;
        };
        if zip::ZipArchive::new(file).is_err() {
            continue;
        }
        backups.push(WorldBackup {
            world: world.to_string(),
            path,
            size_bytes: meta.len(),
            modified: modified_secs(&meta),
        });
    }
    backups.sort_by(|a, b| {
        b.modified.cmp(&a.modified).then_with(|| {
            let a_name = a.path.file_name().unwrap_or_default();
            let b_name = b.path.file_name().unwrap_or_default();
            a_name.cmp(b_name)
        })
    });
    Ok(backups)
}

/// Supprime une sauvegarde ZIP de monde.
///
/// Le chemin doit désigner un fichier régulier (jamais un lien symbolique)
/// situé sous `backup_root`, après résolution canonique.
pub fn delete_world_backup(backup: &Path, backup_root: &Path) -> Result<()> {
    let meta = std::fs::symlink_metadata(backup).map_err(|e| Error::io(backup, e))?;
    if meta.file_type().is_symlink() {
        return Err(Error::msg(format!(
            "suppression de sauvegarde refusée : {} est un lien symbolique",
            backup.display()
        )));
    }
    if !meta.is_file() {
        return Err(Error::msg(format!(
            "suppression de sauvegarde refusée : {} n'est pas un fichier régulier",
            backup.display()
        )));
    }
    let root = std::fs::canonicalize(backup_root).map_err(|e| Error::io(backup_root, e))?;
    let target = std::fs::canonicalize(backup).map_err(|e| Error::io(backup, e))?;
    if target == root || !target.starts_with(&root) {
        return Err(Error::msg(format!(
            "suppression de sauvegarde refusée : {} est hors de {}",
            backup.display(),
            backup_root.display()
        )));
    }
    std::fs::remove_file(&target).map_err(|e| Error::io(backup, e))
}

/// Restaure une sauvegarde ZIP dans `saves/<world>`.
///
/// L'archive est d'abord entièrement validée : chaque entrée doit rester
/// dans l'archive (aucun `..`, chemin absolu, séparateur `\` ou nom de
/// composant vide), ne pas être un lien symbolique ni un type spécial, et
/// l'archive doit contenir un fichier régulier `level.dat` à sa racine. Le
/// contenu est ensuite extrait dans un dossier temporaire caché sous
/// `saves/`, jamais directement dans le dossier cible.
///
/// Si `saves/<world>` existe déjà (dossier régulier non lien), il est
/// renommé en `saves/.mcrs-avant-restauration-<horodatage>` avant le
/// remplacement ; le dossier extrait est alors déplacé vers
/// `saves/<world>`. En cas d'échec, le dossier temporaire est supprimé et
/// l'ancien monde est remis en place si possible.
pub fn restore_world_backup(game_dir: &Path, backup: &Path, world: &str) -> Result<RestoreOutcome> {
    validate_world_name(world)?;
    let backup_meta = std::fs::symlink_metadata(backup).map_err(|e| Error::io(backup, e))?;
    if backup_meta.file_type().is_symlink() {
        return Err(Error::msg(format!(
            "sauvegarde refusée : {} est un lien symbolique",
            backup.display()
        )));
    }
    if !backup_meta.is_file() {
        return Err(Error::msg(format!(
            "sauvegarde invalide : {} n'est pas un fichier régulier",
            backup.display()
        )));
    }

    let file = File::open(backup).map_err(|e| Error::io(backup, e))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|source| Error::Zip {
        path: backup.to_path_buf(),
        source,
    })?;

    // Première passe : valider toutes les entrées avant toute écriture.
    let mut has_level_dat = false;
    for index in 0..archive.len() {
        let entry = archive.by_index(index).map_err(|source| Error::Zip {
            path: backup.to_path_buf(),
            source,
        })?;
        let raw_name = entry.name().to_string();
        let is_dir = entry.is_dir();
        let is_symlink = entry.is_symlink();
        let unix_mode = entry.unix_mode();
        let enclosed = entry.enclosed_name();
        let (relative, dir) =
            validate_archive_entry(backup, &raw_name, enclosed, is_dir, is_symlink, unix_mode)?;
        if !dir && relative == Path::new(LEVEL_DAT) {
            has_level_dat = true;
        }
    }
    if !has_level_dat {
        return Err(Error::msg(format!(
            "sauvegarde invalide ({}) : fichier {LEVEL_DAT} absent de l'archive",
            backup.display()
        )));
    }

    let saves = ensure_saves_dir(game_dir)?;
    let target = saves.join(world);
    if let Ok(meta) = std::fs::symlink_metadata(&target) {
        if meta.file_type().is_symlink() {
            return Err(Error::msg(format!(
                "restauration refusée : le monde cible {} est un lien symbolique",
                target.display()
            )));
        }
        if !meta.is_dir() {
            return Err(Error::msg(format!(
                "restauration refusée : le chemin cible {} existe et n'est pas un dossier",
                target.display()
            )));
        }
    } else if let Err(e) = std::fs::symlink_metadata(&target) {
        if e.kind() != std::io::ErrorKind::NotFound {
            return Err(Error::io(&target, e));
        }
    }

    let staging = StagingDir::create(&saves)?;
    // Deuxième passe : extraction dans le dossier temporaire caché.
    let mut files_restored = 0u64;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|source| Error::Zip {
            path: backup.to_path_buf(),
            source,
        })?;
        let raw_name = entry.name().to_string();
        let is_dir = entry.is_dir();
        let is_symlink = entry.is_symlink();
        let unix_mode = entry.unix_mode();
        let enclosed = entry.enclosed_name();
        let (relative, dir) =
            validate_archive_entry(backup, &raw_name, enclosed, is_dir, is_symlink, unix_mode)?;
        let out_path = staging.path().join(&relative);
        if dir {
            std::fs::create_dir_all(&out_path).map_err(|e| Error::io(&out_path, e))?;
            continue;
        }
        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| Error::io(parent, e))?;
        }
        let mut out = File::create(&out_path).map_err(|e| Error::io(&out_path, e))?;
        std::io::copy(&mut entry, &mut out).map_err(|e| Error::io(&out_path, e))?;
        files_restored += 1;
    }

    if !is_regular_file_no_symlink(&staging.path().join(LEVEL_DAT)) {
        return Err(Error::msg(format!(
            "sauvegarde invalide ({}) : {LEVEL_DAT} extrait absent ou invalide",
            backup.display()
        )));
    }

    let target_exists = std::fs::symlink_metadata(&target).is_ok();
    let previous = if target_exists {
        let preserved = unique_preserved_path(&saves)?;
        std::fs::rename(&target, &preserved).map_err(|e| Error::io(&target, e))?;
        if let Err(error) = std::fs::rename(staging.path(), &target) {
            let _ = std::fs::rename(&preserved, &target);
            return Err(Error::io(&target, error));
        }
        Some(preserved)
    } else {
        std::fs::rename(staging.path(), &target).map_err(|e| Error::io(&target, e))?;
        None
    };

    Ok(RestoreOutcome {
        world: world.to_string(),
        path: target,
        previous,
        files_restored,
    })
}

/// Supprime récursivement un monde sous `saves/`.
///
/// Refuse un nom invalide, un dossier absent ou qui n'est pas un monde
/// (`level.dat` régulier requis), tout comme un dossier ou `level.dat` qui
/// serait un lien symbolique. Les liens symboliques éventuellement contenus
/// dans le monde ne sont pas suivis.
pub fn delete_world(game_dir: &Path, world: &str) -> Result<()> {
    let world_dir = require_world_dir(game_dir, world)?;
    std::fs::remove_dir_all(&world_dir).map_err(|e| Error::io(&world_dir, e))
}

/// Scanne `screenshots/` et renvoie les captures d'écran détectées.
///
/// Seuls les fichiers réguliers ayant l'extension `.png`, `.jpg` ou `.jpeg`
/// (insensible à la casse) sont retenus ; les liens symboliques, dossiers et
/// autres fichiers sont ignorés. Le résultat est trié par date de
/// modification décroissante puis par nom croissant. Si `screenshots/` est
/// absent, la liste est vide.
pub fn scan_screenshots(game_dir: &Path) -> Result<Vec<ScreenshotInfo>> {
    let dir = match existing_dir(&game_dir.join(SCREENSHOTS_DIR), "dossier des captures")? {
        Some(dir) => dir,
        None => return Ok(Vec::new()),
    };
    let entries = std::fs::read_dir(&dir).map_err(|e| Error::io(&dir, e))?;
    let mut shots = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| Error::io(&dir, e))?;
        let name = match entry.file_name().into_string() {
            Ok(name) => name,
            Err(_) => continue,
        };
        if validate_screenshot_name(&name).is_err() || !is_supported_image_name(&name) {
            continue;
        }
        let path = entry.path();
        let file_type = match entry.file_type() {
            Ok(file_type) => file_type,
            Err(_) => continue,
        };
        if file_type.is_symlink() || !file_type.is_file() {
            continue;
        }
        let meta = match std::fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(_) => continue,
        };
        if meta.file_type().is_symlink() || !meta.is_file() {
            continue;
        }
        shots.push(ScreenshotInfo {
            name,
            path,
            size_bytes: meta.len(),
            modified: modified_secs(&meta),
        });
    }
    shots.sort_by(|a, b| {
        b.modified
            .cmp(&a.modified)
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(shots)
}

/// Supprime une capture d'écran de `screenshots/`.
///
/// Le nom doit être un simple nom de fichier d'extension `.png`, `.jpg` ou
/// `.jpeg` (insensible à la casse) ; les chemins, traversals et liens
/// symboliques sont refusés.
pub fn delete_screenshot(game_dir: &Path, file_name: &str) -> Result<()> {
    validate_screenshot_name(file_name)?;
    if !is_supported_image_name(file_name) {
        return Err(Error::msg(format!(
            "capture d'écran invalide « {file_name} » : extension .png, .jpg ou .jpeg attendue"
        )));
    }
    let dir = match existing_dir(&game_dir.join(SCREENSHOTS_DIR), "dossier des captures")? {
        Some(dir) => dir,
        None => {
            return Err(Error::msg(format!(
                "capture d'écran « {file_name} » introuvable : dossier {SCREENSHOTS_DIR} absent"
            )))
        }
    };
    let path = dir.join(file_name);
    let meta = match std::fs::symlink_metadata(&path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(Error::msg(format!(
                "capture d'écran « {file_name} » introuvable dans {}",
                dir.display()
            )))
        }
        Err(e) => return Err(Error::io(&path, e)),
    };
    if meta.file_type().is_symlink() {
        return Err(Error::msg(format!(
            "suppression de capture refusée : {} est un lien symbolique",
            path.display()
        )));
    }
    if !meta.is_file() {
        return Err(Error::msg(format!(
            "suppression de capture refusée : {} n'est pas un fichier régulier",
            path.display()
        )));
    }
    std::fs::remove_file(&path).map_err(|e| Error::io(&path, e))
}

/// Ouvre un dossier existant en refusant les liens symboliques.
///
/// Renvoie `None` si le chemin est absent, une erreur s'il est un lien
/// symbolique ou n'est pas un dossier.
fn existing_dir(path: &Path, what: &str) -> Result<Option<PathBuf>> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(Error::msg(format!(
                    "{what} refusé : {} est un lien symbolique",
                    path.display()
                )));
            }
            if !meta.is_dir() {
                return Err(Error::msg(format!(
                    "{what} invalide : {} n'est pas un dossier",
                    path.display()
                )));
            }
            Ok(Some(path.to_path_buf()))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Error::io(path, e)),
    }
}

/// Crée `saves/` si nécessaire et vérifie que ce n'est pas un lien
/// symbolique.
fn ensure_saves_dir(game_dir: &Path) -> Result<PathBuf> {
    let saves = game_dir.join(SAVES_DIR);
    match std::fs::symlink_metadata(&saves) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(Error::msg(format!(
                    "dossier des mondes refusé : {} est un lien symbolique",
                    saves.display()
                )));
            }
            if !meta.is_dir() {
                return Err(Error::msg(format!(
                    "dossier des mondes invalide : {} n'est pas un dossier",
                    saves.display()
                )));
            }
            Ok(saves)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            std::fs::create_dir_all(&saves).map_err(|e| Error::io(&saves, e))?;
            let meta = std::fs::symlink_metadata(&saves).map_err(|e| Error::io(&saves, e))?;
            if meta.file_type().is_symlink() || !meta.is_dir() {
                return Err(Error::msg(format!(
                    "dossier des mondes invalide : {} est un lien symbolique ou n'est pas un dossier",
                    saves.display()
                )));
            }
            Ok(saves)
        }
        Err(e) => Err(Error::io(&saves, e)),
    }
}

/// Résout un monde existant sous `saves/` en exigeant un dossier régulier
/// non lien contenant un `level.dat` régulier non lien.
fn require_world_dir(game_dir: &Path, world: &str) -> Result<PathBuf> {
    validate_world_name(world)?;
    let saves =
        existing_dir(&game_dir.join(SAVES_DIR), "dossier des mondes")?.ok_or_else(|| {
            Error::msg(format!(
                "monde « {world} » introuvable : dossier {SAVES_DIR} absent"
            ))
        })?;
    let dir = saves.join(world);
    let meta = match std::fs::symlink_metadata(&dir) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(Error::msg(format!(
                "monde « {world} » introuvable dans {}",
                saves.display()
            )))
        }
        Err(e) => return Err(Error::io(&dir, e)),
    };
    if meta.file_type().is_symlink() {
        return Err(Error::msg(format!(
            "monde « {world} » refusé : {} est un lien symbolique",
            dir.display()
        )));
    }
    if !meta.is_dir() {
        return Err(Error::msg(format!(
            "monde « {world} » introuvable : {} n'est pas un dossier",
            dir.display()
        )));
    }
    let level = dir.join(LEVEL_DAT);
    match std::fs::symlink_metadata(&level) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(Error::msg(format!(
                    "monde « {world} » invalide : {} est un lien symbolique",
                    level.display()
                )));
            }
            if !meta.is_file() {
                return Err(Error::msg(format!(
                    "monde « {world} » invalide : {LEVEL_DAT} n'est pas un fichier régulier"
                )));
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(Error::msg(format!(
                "monde « {world} » introuvable : {LEVEL_DAT} absent"
            )))
        }
        Err(e) => return Err(Error::io(&level, e)),
    }
    Ok(dir)
}

fn has_regular_level_dat(world_dir: &Path) -> bool {
    is_regular_file_no_symlink(&world_dir.join(LEVEL_DAT))
}

fn is_regular_file_no_symlink(path: &Path) -> bool {
    match std::fs::symlink_metadata(path) {
        Ok(meta) => !meta.file_type().is_symlink() && meta.is_file(),
        Err(_) => false,
    }
}

fn is_supported_image_name(name: &str) -> bool {
    match Path::new(name).extension().and_then(|ext| ext.to_str()) {
        Some(ext) => {
            let lower = ext.to_ascii_lowercase();
            lower == "png" || lower == "jpg" || lower == "jpeg"
        }
        None => false,
    }
}

struct TreeStats {
    size_bytes: u64,
    files: u64,
    modified: u64,
}

fn modified_secs(meta: &std::fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

/// Parcourt récursivement un dossier sans suivre les liens symboliques.
fn tree_stats(dir: &Path) -> Result<TreeStats> {
    let meta = std::fs::symlink_metadata(dir).map_err(|e| Error::io(dir, e))?;
    let mut stats = TreeStats {
        size_bytes: 0,
        files: 0,
        modified: modified_secs(&meta),
    };
    tree_stats_walk(dir, &mut stats)?;
    Ok(stats)
}

fn tree_stats_walk(dir: &Path, stats: &mut TreeStats) -> Result<()> {
    let entries = std::fs::read_dir(dir).map_err(|e| Error::io(dir, e))?;
    for entry in entries {
        let entry = entry.map_err(|e| Error::io(dir, e))?;
        let path = entry.path();
        let file_type = entry.file_type().map_err(|e| Error::io(&path, e))?;
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            let meta = std::fs::symlink_metadata(&path).map_err(|e| Error::io(&path, e))?;
            stats.modified = stats.modified.max(modified_secs(&meta));
            tree_stats_walk(&path, stats)?;
        } else if file_type.is_file() {
            let meta = entry.metadata().map_err(|e| Error::io(&path, e))?;
            stats.size_bytes = stats.size_bytes.saturating_add(meta.len());
            stats.files = stats.files.saturating_add(1);
            stats.modified = stats.modified.max(modified_secs(&meta));
        }
    }
    Ok(())
}

/// Ajoute l'arborescence d'un monde à une archive ZIP (hors liens
/// symboliques et `session.lock` à la racine).
fn zip_add_world_tree<W: Write + std::io::Seek>(
    writer: &mut zip::ZipWriter<W>,
    root: &Path,
    dir: &Path,
    archive: &Path,
) -> Result<()> {
    let entries = std::fs::read_dir(dir).map_err(|e| Error::io(dir, e))?;
    let mut entries = entries
        .collect::<std::io::Result<Vec<_>>>()
        .map_err(|e| Error::io(dir, e))?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let relative = path
            .strip_prefix(root)
            .map_err(|e| Error::msg(format!("chemin relatif impossible : {e}")))?;
        if relative == Path::new("session.lock") {
            continue;
        }
        let file_type = entry.file_type().map_err(|e| Error::io(&path, e))?;
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            let name = format!("{}/", relative.to_string_lossy().replace('\\', "/"));
            writer
                .add_directory(
                    name,
                    zip::write::SimpleFileOptions::default().unix_permissions(0o755),
                )
                .map_err(|source| Error::Zip {
                    path: archive.to_path_buf(),
                    source,
                })?;
            zip_add_world_tree(writer, root, &path, archive)?;
        } else if file_type.is_file() {
            let name = relative.to_string_lossy().replace('\\', "/");
            writer
                .start_file(
                    name,
                    zip::write::SimpleFileOptions::default()
                        .compression_method(zip::CompressionMethod::Deflated)
                        .unix_permissions(0o644),
                )
                .map_err(|source| Error::Zip {
                    path: archive.to_path_buf(),
                    source,
                })?;
            let mut file = File::open(&path).map_err(|e| Error::io(&path, e))?;
            let mut buffer = [0u8; 64 * 1024];
            loop {
                let read = file.read(&mut buffer).map_err(|e| Error::io(&path, e))?;
                if read == 0 {
                    break;
                }
                writer
                    .write_all(&buffer[..read])
                    .map_err(|e| Error::io(archive, e))?;
            }
        }
    }
    Ok(())
}

/// Valide une entrée d'archive de sauvegarde et renvoie son chemin relatif
/// sûr et son indicateur de dossier.
fn validate_archive_entry(
    archive: &Path,
    raw_name: &str,
    enclosed: Option<PathBuf>,
    is_dir: bool,
    is_symlink: bool,
    unix_mode: Option<u32>,
) -> Result<(PathBuf, bool)> {
    let reject = |reason: &str| {
        Err(Error::msg(format!(
            "archive de sauvegarde invalide ({}) : entrée « {raw_name} » refusée : {reason}",
            archive.display()
        )))
    };
    if raw_name.is_empty() {
        return reject("nom vide");
    }
    if raw_name.starts_with('/') || raw_name.contains('\\') || raw_name.contains('\0') {
        return reject("chemin absolu ou séparateur interdit");
    }
    if raw_name.chars().any(|c| c.is_control()) {
        return reject("caractère de contrôle interdit");
    }
    let trimmed = raw_name.strip_suffix('/').unwrap_or(raw_name);
    if trimmed.is_empty()
        || trimmed
            .split('/')
            .any(|segment| segment.is_empty() || segment == "." || segment == "..")
    {
        return reject("composant de chemin interdit (traversal)");
    }
    if is_symlink {
        return reject("lien symbolique interdit");
    }
    if let Some(mode) = unix_mode {
        let kind = mode & 0o170000;
        match kind {
            0 => {}
            0o100000 => {
                if is_dir {
                    return reject("type d'entrée incohérent");
                }
            }
            0o040000 => {
                if !is_dir {
                    return reject("type d'entrée incohérent");
                }
            }
            0o120000 => return reject("lien symbolique interdit"),
            _ => return reject("type d'entrée spécial interdit"),
        }
    }
    let dir = is_dir || raw_name.ends_with('/');
    let Some(relative) = enclosed else {
        return reject("chemin hors archive (traversal)");
    };
    if relative.is_absolute()
        || relative
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return reject("chemin hors archive (traversal)");
    }
    // Le chemin relatif doit correspondre exactement aux composants validés.
    let mut expected = PathBuf::new();
    for segment in trimmed.split('/') {
        expected.push(segment);
    }
    if relative != expected {
        return reject("chemin non canonique");
    }
    Ok((relative, dir))
}

/// Dossier temporaire caché sous `saves/`, nettoyé à la destruction.
struct StagingDir {
    path: PathBuf,
}

impl StagingDir {
    fn create(saves: &Path) -> Result<Self> {
        let base = format!(
            "{RESTORE_PREFIX}restauration-{}-{}",
            std::process::id(),
            now_unix()
        );
        for attempt in 0..1000u32 {
            let name = if attempt == 0 {
                base.clone()
            } else {
                format!("{base}-{attempt}")
            };
            let path = saves.join(name);
            match std::fs::create_dir(&path) {
                Ok(()) => return Ok(Self { path }),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(Error::io(&path, e)),
            }
        }
        Err(Error::msg(format!(
            "impossible de créer un dossier temporaire de restauration dans {}",
            saves.display()
        )))
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for StagingDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Choisit un chemin caché libre sous `saves/` pour conserver l'ancien monde.
fn unique_preserved_path(saves: &Path) -> Result<PathBuf> {
    let timestamp = now_unix();
    for attempt in 0..1000u32 {
        let name = if attempt == 0 {
            format!("{RESTORE_PREFIX}avant-restauration-{timestamp}")
        } else {
            format!("{RESTORE_PREFIX}avant-restauration-{timestamp}-{attempt}")
        };
        let candidate = saves.join(name);
        match std::fs::symlink_metadata(&candidate) {
            Ok(_) => continue,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(candidate),
            Err(e) => return Err(Error::io(&candidate, e)),
        }
    }
    Err(Error::msg(format!(
        "impossible de trouver un nom de conservation pour l'ancien monde dans {}",
        saves.display()
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn write_file(path: &Path, bytes: &[u8]) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, bytes).unwrap();
    }

    fn set_mtime(path: &Path, secs: u64) {
        let file = std::fs::File::options().write(true).open(path).unwrap();
        file.set_modified(UNIX_EPOCH + Duration::from_secs(secs))
            .unwrap();
    }

    fn make_world(game: &Path, name: &str, level: &[u8]) -> PathBuf {
        let dir = game.join("saves").join(name);
        write_file(&dir.join("level.dat"), level);
        write_file(&dir.join("region/r.0.0.mca"), b"region");
        dir
    }

    fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        let file = File::create(path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .unix_permissions(0o644);
        for (name, data) in entries {
            writer.start_file(*name, options).unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap();
    }

    #[test]
    fn scan_mondes_tri_taille_icone_et_level_dat_requis() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path();

        // Dossiers ignorés : sans level.dat, caché, fichier simple.
        write_file(&game.join("saves/SansNiveau/data.bin"), b"abc");
        write_file(&game.join("saves/.cache/level.dat"), b"cache");
        write_file(&game.join("saves/fichier.txt"), b"fichier");

        let ancien = make_world(game, "Ancien", b"niveau ancien");
        write_file(&ancien.join("icon.png"), b"png");
        let recent = make_world(game, "Récent", "niveau récent".as_bytes());
        let alpha = make_world(game, "Alpha", b"a");
        let zeta = make_world(game, "Zeta", b"z");
        write_file(&zeta.join("data/players.dat"), b"joueur");

        let base = now_unix() + 10_000;
        set_mtime(&ancien.join("level.dat"), base + 10);
        set_mtime(&recent.join("level.dat"), base + 40);
        set_mtime(&alpha.join("level.dat"), base + 20);
        set_mtime(&zeta.join("level.dat"), base + 20);

        #[cfg(unix)]
        {
            // Lien symbolique de dossier et level.dat lien : ignorés.
            let outside = dir.path().join("outside");
            write_file(&outside.join("level.dat"), b"hors");
            std::os::unix::fs::symlink(&outside, game.join("saves/Lien")).unwrap();
            let lien_niveau = make_world(game, "LienNiveau", b"x");
            std::fs::remove_file(lien_niveau.join("level.dat")).unwrap();
            std::os::unix::fs::symlink(outside.join("level.dat"), lien_niveau.join("level.dat"))
                .unwrap();
        }

        let worlds = scan_worlds(game).unwrap();
        let names: Vec<&str> = worlds.iter().map(|w| w.name.as_str()).collect();
        assert_eq!(names, ["Récent", "Alpha", "Zeta", "Ancien"]);

        let recent_info = &worlds[0];
        assert!(!recent_info.has_icon);
        assert_eq!(recent_info.icon_path, None);
        assert_eq!(recent_info.path, recent);
        assert_eq!(recent_info.size_bytes, ("niveau récent".len() + 6) as u64);
        assert_eq!(recent_info.file_count, 2);
        assert_eq!(recent_info.modified, base + 40);

        let ancien_info = worlds.iter().find(|w| w.name == "Ancien").unwrap();
        assert!(ancien_info.has_icon);
        assert_eq!(ancien_info.icon_path, Some(ancien.join("icon.png")));
        assert_eq!(
            ancien_info.size_bytes,
            (b"niveau ancien".len() + 6 + 3) as u64
        );
        assert_eq!(ancien_info.file_count, 3);

        let zeta_info = worlds.iter().find(|w| w.name == "Zeta").unwrap();
        assert_eq!(zeta_info.file_count, 3);
        assert_eq!(zeta_info.size_bytes, 1 + 6 + 6);
    }

    #[test]
    fn dossiers_absents_et_noms_invalides() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("jeu");
        std::fs::create_dir_all(&game).unwrap();
        let backups = dir.path().join("backups");

        assert!(scan_worlds(&game).unwrap().is_empty());
        assert!(scan_screenshots(&game).unwrap().is_empty());
        assert!(list_world_backups(&backups, "Monde").unwrap().is_empty());
        assert!(delete_world(&game, "Monde").is_err());
        assert!(delete_world_backup(&backups.join("x.zip"), &backups).is_err());
        assert!(restore_world_backup(&game, &backups.join("x.zip"), "Monde").is_err());

        for invalid in [
            "",
            "   ",
            ".",
            "..",
            "../evil",
            "a/b",
            "a\\b",
            "/etc/passwd",
            "a\0b",
            "a\nb",
            ".cache",
        ] {
            assert!(validate_world_name(invalid).is_err(), "{invalid:?}");
            assert!(backup_world(&game, invalid, &backups).is_err());
            assert!(delete_world(&game, invalid).is_err());
            assert!(list_world_backups(&backups, invalid).is_err());
            assert!(restore_world_backup(&game, &backups.join("x.zip"), invalid).is_err());
        }
        for valid in ["Monde", "Mon monde", "Survie_2024", "a.b", "Été"] {
            assert!(validate_world_name(valid).is_ok(), "{valid:?}");
        }
        for invalid in [
            "", "   ", ".", "..", "../evil", "a/b", "a\\b", "/abs", "a\0b",
        ] {
            assert!(validate_screenshot_name(invalid).is_err(), "{invalid:?}");
            assert!(delete_screenshot(&game, invalid).is_err());
        }
        assert!(validate_screenshot_name("photo.png").is_ok());
    }

    #[test]
    fn backup_zip_roundtrip_contenu_et_exclusions() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path();
        let backups = dir.path().join("sauvegardes");
        let world = make_world(game, "Monde", b"niveau");
        write_file(&world.join("data/players.dat"), b"joueurs");
        write_file(&world.join("session.lock"), b"verrou");
        write_file(&world.join("region/session.lock"), b"imbrique");
        write_file(&world.join("icon.png"), b"icone");
        std::fs::create_dir_all(world.join("vide")).unwrap();

        #[cfg(unix)]
        let secret = {
            let secret = dir.path().join("secret.txt");
            write_file(&secret, b"secret");
            std::os::unix::fs::symlink(&secret, world.join("lien.txt")).unwrap();
            secret
        };

        let first = backup_world(game, "Monde", &backups).unwrap();
        assert_eq!(first.world, "Monde");
        assert!(first.path.starts_with(backups.join("Monde")));
        let file_name = first.path.file_name().unwrap().to_str().unwrap();
        assert!(file_name.starts_with("Monde-"));
        assert!(file_name.ends_with(".zip"));
        assert_eq!(
            first.size_bytes,
            std::fs::metadata(&first.path).unwrap().len()
        );
        assert!(first.size_bytes > 0);
        assert!(first.modified > 0);

        let file = File::open(&first.path).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        let mut names = Vec::new();
        for index in 0..archive.len() {
            let mut entry = archive.by_index(index).unwrap();
            names.push(entry.name().to_string());
            if entry.is_dir() {
                continue;
            }
            assert_eq!(entry.compression(), zip::CompressionMethod::Deflated);
            let mut content = Vec::new();
            entry.read_to_end(&mut content).unwrap();
            match entry.name() {
                "level.dat" => assert_eq!(content, b"niveau"),
                "data/players.dat" => assert_eq!(content, b"joueurs"),
                "region/r.0.0.mca" => assert_eq!(content, b"region"),
                "region/session.lock" => assert_eq!(content, b"imbrique"),
                "icon.png" => assert_eq!(content, b"icone"),
                other => panic!("entrée inattendue : {other}"),
            }
        }
        assert!(names.iter().any(|n| n == "level.dat"));
        assert!(names.iter().any(|n| n == "region/r.0.0.mca"));
        assert!(names.iter().any(|n| n == "data/players.dat"));
        assert!(names.iter().any(|n| n == "region/session.lock"));
        assert!(!names.iter().any(|n| n == "session.lock"));
        assert!(names.iter().any(|n| n == "vide/"));
        #[cfg(unix)]
        {
            assert!(!names.iter().any(|n| n == "lien.txt"));
            assert!(secret.exists());
        }

        // Deux sauvegardes dans la même seconde : noms uniques.
        let second = backup_world(game, "Monde", &backups).unwrap();
        assert_ne!(second.path, first.path);
        assert!(second.path.exists());

        // Monde inexistant : erreur.
        assert!(backup_world(game, "Inexistant", &backups).is_err());
    }

    #[test]
    fn liste_et_suppression_backups() {
        let dir = tempfile::tempdir().unwrap();
        let backups = dir.path().join("backups");
        let dossier = backups.join("Monde");
        std::fs::create_dir_all(&dossier).unwrap();
        let old = dossier.join("Monde-100.zip");
        let new = dossier.join("Monde-200.zip");
        write_zip(&old, &[("level.dat", b"old")]);
        write_zip(&new, &[("level.dat", b"new")]);
        let base = now_unix() + 10_000;
        set_mtime(&old, base + 5);
        set_mtime(&new, base + 9);
        write_file(&dossier.join("notes.txt"), b"pas zip");
        write_file(&dossier.join("corrompu.zip"), b"pas un zip");
        std::fs::create_dir_all(dossier.join("dossier.zip")).unwrap();

        #[cfg(unix)]
        {
            let outside = dir.path().join("cible.zip");
            write_zip(&outside, &[("level.dat", b"x")]);
            std::os::unix::fs::symlink(&outside, dossier.join("lien.zip")).unwrap();
        }

        let list = list_world_backups(&backups, "Monde").unwrap();
        let paths: Vec<&Path> = list.iter().map(|b| b.path.as_path()).collect();
        assert_eq!(paths, vec![new.as_path(), old.as_path()]);
        assert_eq!(list[0].world, "Monde");
        assert_eq!(list[0].size_bytes, std::fs::metadata(&new).unwrap().len());
        assert_eq!(list[0].modified, base + 9);

        delete_world_backup(&old, &backups).unwrap();
        assert!(!old.exists());
        assert!(delete_world_backup(&old, &backups).is_err());

        // Chemin hors de backup_root refusé, fichier intact.
        let outside = dir.path().join("ailleurs.zip");
        write_zip(&outside, &[("level.dat", b"x")]);
        assert!(delete_world_backup(&outside, &backups).is_err());
        assert!(outside.exists());
        assert!(delete_world_backup(&dossier, &backups).is_err());
        assert!(delete_world_backup(&backups, &backups).is_err());

        #[cfg(unix)]
        {
            let link = dossier.join("lien.zip");
            assert!(delete_world_backup(&link, &backups).is_err());
            assert!(dossier.join("lien.zip").is_symlink());
        }
    }

    #[test]
    fn restauration_remplace_et_preserve_ancien() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path();
        let backups = dir.path().join("backups");
        let world = make_world(game, "Monde", b"version 1");
        write_file(&world.join("data/ancien.dat"), b"ancien");

        let backup = backup_world(game, "Monde", &backups).unwrap();

        // Modifications après sauvegarde.
        write_file(&world.join("level.dat"), b"version 2");
        write_file(&world.join("nouveau.txt"), b"nouveau");

        let outcome = restore_world_backup(game, &backup.path, "Monde").unwrap();
        assert_eq!(outcome.world, "Monde");
        assert_eq!(outcome.path, game.join("saves/Monde"));
        assert_eq!(outcome.files_restored, 3);
        let previous = outcome.previous.expect("ancien monde préservé");
        assert!(previous.starts_with(game.join("saves")));
        assert_eq!(
            std::fs::read(world.join("level.dat")).unwrap(),
            b"version 1"
        );
        assert!(world.join("data/ancien.dat").exists());
        assert!(!world.join("nouveau.txt").exists());
        assert_eq!(
            std::fs::read(previous.join("level.dat")).unwrap(),
            b"version 2"
        );
        assert_eq!(
            std::fs::read(previous.join("nouveau.txt")).unwrap(),
            b"nouveau"
        );

        // Le dossier caché préservé n'apparaît pas dans le scan.
        let worlds = scan_worlds(game).unwrap();
        assert_eq!(worlds.len(), 1);
        assert_eq!(worlds[0].name, "Monde");

        // Restauration vers un monde qui n'existe pas encore.
        let copie = restore_world_backup(game, &backup.path, "Copie").unwrap();
        assert_eq!(copie.world, "Copie");
        assert_eq!(copie.previous, None);
        assert_eq!(copie.files_restored, 3);
        assert_eq!(
            std::fs::read(game.join("saves/Copie/level.dat")).unwrap(),
            b"version 1"
        );
        let worlds = scan_worlds(game).unwrap();
        assert_eq!(worlds.len(), 2);
    }

    #[test]
    fn restauration_refuse_zip_malveillant_et_sans_level_dat() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path();
        let world = make_world(game, "Monde", b"sur");
        let zips = dir.path().join("zips");

        let traversal = zips.join("traversal.zip");
        write_zip(
            &traversal,
            &[("level.dat", b"x"), ("../evil.txt", b"malveillant")],
        );
        let before: Vec<_> = std::fs::read_dir(game.join("saves"))
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert!(restore_world_backup(game, &traversal, "Monde").is_err());
        assert_eq!(std::fs::read(world.join("level.dat")).unwrap(), b"sur");
        assert!(!game.join("saves/evil.txt").exists());
        assert!(!game.join("evil.txt").exists());
        let after: Vec<_> = std::fs::read_dir(game.join("saves"))
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(before.len(), after.len());
        assert!(restore_world_backup(game, &traversal, "Nouveau").is_err());
        assert!(!game.join("saves/Nouveau").exists());

        let absolu = zips.join("absolu.zip");
        write_zip(
            &absolu,
            &[
                ("level.dat", b"x"),
                ("/tmp/evil-absolu.txt", b"malveillant"),
            ],
        );
        assert!(restore_world_backup(game, &absolu, "Monde").is_err());

        let anti_slash = zips.join("antislash.zip");
        write_zip(
            &anti_slash,
            &[("level.dat", b"x"), ("..\\evil.txt", b"malveillant")],
        );
        assert!(restore_world_backup(game, &anti_slash, "Monde").is_err());

        let sans_niveau = zips.join("sans-niveau.zip");
        write_zip(&sans_niveau, &[("data/a.dat", b"x")]);
        assert!(restore_world_backup(game, &sans_niveau, "Monde").is_err());
        assert_eq!(std::fs::read(world.join("level.dat")).unwrap(), b"sur");

        let lien = zips.join("lien.zip");
        {
            std::fs::create_dir_all(&zips).unwrap();
            let file = File::create(&lien).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            writer.start_file("level.dat", options).unwrap();
            writer.write_all(b"x").unwrap();
            writer.add_symlink("lien", "../ailleurs", options).unwrap();
            writer.finish().unwrap();
        }
        assert!(restore_world_backup(game, &lien, "Monde").is_err());
        assert_eq!(std::fs::read(world.join("level.dat")).unwrap(), b"sur");
    }

    #[test]
    fn suppression_monde_et_taille() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path();
        let world = make_world(game, "Monde", b"niveau");
        write_file(&world.join("data/joueurs.dat"), b"123456");
        assert_eq!(
            world_size(&world).unwrap(),
            b"niveau".len() as u64 + b"region".len() as u64 + 6
        );

        #[cfg(unix)]
        {
            let outside_dir = dir.path().join("hors");
            write_file(&outside_dir.join("precieux.txt"), b"precieux");
            std::os::unix::fs::symlink(&outside_dir, world.join("lien")).unwrap();
            // La taille ignore le lien symbolique.
            assert_eq!(
                world_size(&world).unwrap(),
                b"niveau".len() as u64 + b"region".len() as u64 + 6
            );
        }

        let voisin = make_world(game, "Voisin", b"voisin");
        delete_world(game, "Monde").unwrap();
        assert!(!world.exists());
        assert!(delete_world(game, "Monde").is_err());
        assert!(voisin.exists());

        #[cfg(unix)]
        {
            assert!(dir.path().join("hors/precieux.txt").exists());
            let outside = dir.path().join("ailleurs");
            write_file(&outside.join("level.dat"), b"hors");
            std::os::unix::fs::symlink(&outside, game.join("saves/Lien")).unwrap();
            assert!(delete_world(game, "Lien").is_err());
            assert!(outside.join("level.dat").exists());
            assert!(world_size(&outside).unwrap() > 0);
            assert!(world_size(&game.join("saves/Lien")).is_err());
        }

        // Un dossier sans level.dat n'est pas un monde supprimable.
        std::fs::create_dir_all(game.join("saves/PasUnMonde")).unwrap();
        assert!(delete_world(game, "PasUnMonde").is_err());
        assert!(game.join("saves/PasUnMonde").exists());
    }

    #[test]
    fn scan_et_suppression_captures() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path();
        let shots = game.join("screenshots");
        write_file(&shots.join("a.png"), b"aaa");
        write_file(&shots.join("b.PNG"), b"bbbb");
        write_file(&shots.join("photo.jpg"), b"ccccc");
        write_file(&shots.join("image.jpeg"), b"dddddd");
        write_file(&shots.join("notes.txt"), b"texte");
        std::fs::create_dir_all(shots.join("dossier.png")).unwrap();
        let base = now_unix() + 10_000;
        set_mtime(&shots.join("a.png"), base + 1);
        set_mtime(&shots.join("b.PNG"), base + 2);
        set_mtime(&shots.join("photo.jpg"), base + 4);
        set_mtime(&shots.join("image.jpeg"), base + 2);

        #[cfg(unix)]
        {
            let outside = dir.path().join("hors.png");
            write_file(&outside, b"hors");
            std::os::unix::fs::symlink(&outside, shots.join("lien.png")).unwrap();
        }

        let list = scan_screenshots(game).unwrap();
        let names: Vec<&str> = list.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, vec!["photo.jpg", "b.PNG", "image.jpeg", "a.png"]);
        assert_eq!(list[0].size_bytes, 5);
        assert_eq!(list[0].modified, base + 4);
        assert_eq!(list[0].path, shots.join("photo.jpg"));

        delete_screenshot(game, "a.png").unwrap();
        assert!(!shots.join("a.png").exists());
        assert!(delete_screenshot(game, "a.png").is_err());
        assert!(delete_screenshot(game, "notes.txt").is_err());
        assert!(shots.join("notes.txt").exists());
        assert!(delete_screenshot(game, "../hors.png").is_err());
        assert!(delete_screenshot(game, "b.PNG").is_ok());
        #[cfg(unix)]
        {
            assert!(delete_screenshot(game, "lien.png").is_err());
            assert!(dir.path().join("hors.png").exists());
        }

        let list = scan_screenshots(game).unwrap();
        assert_eq!(list.len(), 2);
    }

    #[cfg(unix)]
    #[test]
    fn liens_symboliques_refuses_hors_des_dossiers() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let game = dir.path();
        let outside = dir.path().join("hors");
        let outside_world = outside.join("Monde");
        write_file(&outside_world.join("level.dat"), b"hors");
        write_file(&outside.join("capture.png"), b"png");

        // `saves` lui-même est un lien symbolique.
        std::fs::create_dir_all(game).unwrap();
        symlink(&outside, game.join("saves")).unwrap();
        assert!(scan_worlds(game).is_err());
        assert!(backup_world(game, "Monde", &dir.path().join("backups")).is_err());
        assert!(delete_world(game, "Monde").is_err());
        assert!(restore_world_backup(game, &dir.path().join("x.zip"), "Monde").is_err());
        assert!(outside_world.join("level.dat").exists());
        std::fs::remove_file(game.join("saves")).unwrap();

        // `screenshots` lui-même est un lien symbolique.
        symlink(&outside, game.join("screenshots")).unwrap();
        assert!(scan_screenshots(game).is_err());
        assert!(delete_screenshot(game, "capture.png").is_err());
        assert!(outside.join("capture.png").exists());
        std::fs::remove_file(game.join("screenshots")).unwrap();

        // Monde cible de restauration qui est un lien symbolique.
        let backups = dir.path().join("backups");
        make_world(game, "Reel", b"reel");
        let backup = backup_world(game, "Reel", &backups).unwrap();
        let saved = game.join("saves/Reel");
        std::fs::rename(&saved, &game.join("saves/Ailleurs")).unwrap();
        symlink(&game.join("saves/Ailleurs"), game.join("saves/Reel")).unwrap();
        assert!(restore_world_backup(game, &backup.path, "Reel").is_err());
        assert!(game.join("saves/Ailleurs/level.dat").exists());

        // Dossier de sauvegardes qui est un lien symbolique.
        let backup_root = dir.path().join("backup_root");
        std::fs::create_dir_all(&backup_root).unwrap();
        let target = dir.path().join("cible_backup");
        std::fs::create_dir_all(&target).unwrap();
        symlink(&target, backup_root.join("Ailleurs")).unwrap();
        assert!(backup_world(game, "Ailleurs", &backup_root).is_err());
        assert!(list_world_backups(&backup_root, "Ailleurs").is_err());
    }
}
