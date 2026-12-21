//! `mcrs-java` — import/export de mondes Minecraft Java 1.20.1.
//!
//! Ce crate est volontairement **indépendant du moteur et de l'UI**. Il fournit
//! les opérations de copie sûres utilisées par la CLI `mcrs-java` :
//!
//! - [`inspect_world`] lit un `level.dat` avec `mc-anvil` et vérifie la
//!   `DataVersion` (3465) ;
//! - [`import_world`] importe un dossier ou une archive ZIP dans un dossier
//!   de sauvegardes, sans jamais modifier la source ;
//! - [`export_world`] copie un monde vers un nouveau dossier `<nom>_rustexport`.
//!
//! Règles de sécurité appliquées partout : aucun lien symbolique n'est suivi,
//! les chemins ZIP absolus / `..` / lecteurs Windows sont refusés, `session.lock`
//! n'est jamais copié, et une destination existante n'est jamais écrasée.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};

use mc_anvil::nbt::{self, Root, Tag};
use mc_anvil::world::World;
use zip::ZipArchive;

/// Version de données Minecraft Java 1.20.1, seule version supportée.
pub const REQUIRED_DATA_VERSION: i32 = 3465;
/// Fichier de verrouillage à ne jamais copier.
pub const LOCK_FILE: &str = "session.lock";

const MAX_LEVEL_DAT_BYTES: u64 = 64 * 1024 * 1024;

/// Résumé d'un monde Java, affiché par `mcrs-java info`.
#[derive(Debug, Clone)]
pub struct WorldInfo {
    pub name: Option<String>,
    pub data_version: i32,
    pub seed: Option<i64>,
    pub game_mode: Option<i32>,
    /// `Data.hardcore` (monde hardcore).
    pub hardcore: bool,
    /// `Data.Difficulty` (0 = peaceful, 1 = easy, 2 = normal, 3 = hard).
    pub difficulty: Option<i32>,
    /// `Data.allowCommands` (`LevelSettings.allowCommands`).
    pub allow_commands: Option<bool>,
    /// `SpawnX`/`SpawnY`/`SpawnZ` du monde (`None` si absents).
    pub spawn: Option<(i32, i32, i32)>,
    /// Dimensions déclarées dans `WorldGenSettings.dimensions`.
    pub dimensions: Vec<String>,
    /// Dossiers de régions présents, avec leur nombre de fichiers `.mca`.
    pub regions: Vec<(String, usize)>,
}

impl WorldInfo {
    pub fn game_mode_name(&self) -> &'static str {
        match self.game_mode {
            Some(0) => "survival",
            Some(1) => "creative",
            Some(2) => "adventure",
            Some(3) => "spectator",
            Some(_) => "unknown",
            None => "unknown",
        }
    }

    /// Nom du niveau de difficulté Vanilla (`Difficulty.getKey`).
    pub fn difficulty_name(&self) -> &'static str {
        match self.difficulty {
            Some(0) => "peaceful",
            Some(1) => "easy",
            Some(2) => "normal",
            Some(3) => "hard",
            Some(_) => "unknown",
            None => "unknown",
        }
    }

    /// Rendu texte stable (utilisé par la CLI et les tests).
    pub fn render(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!(
            "World           : {}\n",
            self.name.as_deref().unwrap_or("?")
        ));
        out.push_str(&format!(
            "DataVersion     : {} (supported)\n",
            self.data_version
        ));
        match self.seed {
            Some(seed) => out.push_str(&format!("Seed            : {seed}\n")),
            None => out.push_str("Seed            : ?\n"),
        }
        match self.game_mode {
            Some(mode) => out.push_str(&format!(
                "Game mode       : {mode} ({})\n",
                self.game_mode_name()
            )),
            None => out.push_str("Game mode       : ?\n"),
        }
        out.push_str(&format!(
            "Hardcore        : {}\n",
            if self.hardcore { "true" } else { "false" }
        ));
        match self.difficulty {
            Some(level) => out.push_str(&format!(
                "Difficulty      : {level} ({})\n",
                self.difficulty_name()
            )),
            None => out.push_str("Difficulty      : ?\n"),
        }
        match self.allow_commands {
            Some(allowed) => out.push_str(&format!(
                "Allow commands  : {}\n",
                if allowed { "true" } else { "false" }
            )),
            None => out.push_str("Allow commands  : ?\n"),
        }
        match self.spawn {
            Some((x, y, z)) => out.push_str(&format!("Spawn           : {x}, {y}, {z}\n")),
            None => out.push_str("Spawn           : ?\n"),
        }

        out.push_str("Dimensions      :\n");
        if self.dimensions.is_empty() {
            out.push_str("  (none declared)\n");
        } else {
            for dim in &self.dimensions {
                out.push_str(&format!("  {dim}\n"));
            }
        }

        out.push_str("Regions         :\n");
        if self.regions.is_empty() {
            out.push_str("  (none)\n");
        } else {
            for (dim, files) in &self.regions {
                out.push_str(&format!("  {dim}: {files} .mca file(s)\n"));
            }
        }
        out
    }
}

/// Lit `level.dat` avec `mc-anvil` et refuse toute version autre que 1.20.1.
pub fn inspect_world(dir: impl AsRef<Path>) -> Result<WorldInfo, String> {
    let world = World::open(dir.as_ref())?;
    let root = read_level_root(&world.dir)?;
    let meta = level_meta(&root)?;
    let data = level_data(&root);

    let mut dimensions: Vec<String> = data
        .get("WorldGenSettings")
        .and_then(|w| w.get("dimensions"))
        .and_then(Tag::as_compound)
        .map(|dims| dims.iter().map(|(name, _)| name.clone()).collect())
        .unwrap_or_default();

    let mut regions = Vec::new();
    for (dim, path) in world.region_dirs() {
        let files = fs::read_dir(&path)
            .map_err(|e| format!("{} : {e}", path.display()))?
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .path()
                    .extension()
                    .and_then(OsStr::to_str)
                    .map(|ext| ext.eq_ignore_ascii_case("mca"))
                    .unwrap_or(false)
            })
            .count();
        regions.push((dim, files));
    }

    // Si level.dat ne déclare rien, les dossiers de régions restent une
    // information utile : on les expose comme dimensions présentes.
    if dimensions.is_empty() {
        dimensions = regions.iter().map(|(dim, _)| dim.clone()).collect();
    }

    Ok(WorldInfo {
        name: meta.name,
        data_version: meta.data_version,
        seed: meta.seed,
        game_mode: meta.game_mode,
        hardcore: meta.hardcore,
        difficulty: meta.difficulty,
        allow_commands: meta.allow_commands,
        spawn: meta.spawn,
        dimensions,
        regions,
    })
}

/// Importe `src` (dossier de monde ou archive ZIP) dans `saves`.
///
/// Le nom de destination est dérivé de `LevelName`, avec suffixe `(1)`, `(2)`…
/// en cas de collision. Le chemin créé est renvoyé.
pub fn import_world(src: impl AsRef<Path>, saves: impl AsRef<Path>) -> Result<PathBuf, String> {
    let src = src.as_ref();
    let saves = saves.as_ref();

    let meta = fs::symlink_metadata(src)
        .map_err(|e| format!("{} : source illisible : {e}", src.display()))?;
    if meta.file_type().is_symlink() {
        return Err(format!(
            "{} : les liens symboliques sont refusés",
            src.display()
        ));
    }

    if meta.is_dir() {
        import_directory(src, saves)
    } else if meta.is_file() {
        import_zip(src, saves)
    } else {
        Err(format!(
            "{} : source ni dossier ni fichier ZIP",
            src.display()
        ))
    }
}

/// Exporte `world_dir` vers `dest_dir/<nom>_rustexport[_N]`.
///
/// La copie est disque-vers-disque : aucune édition en mémoire n'est appliquée.
pub fn export_world(
    world_dir: impl AsRef<Path>,
    dest_dir: impl AsRef<Path>,
) -> Result<PathBuf, String> {
    let world_dir = world_dir.as_ref();
    let dest_dir = dest_dir.as_ref();

    let meta = fs::symlink_metadata(world_dir)
        .map_err(|e| format!("{} : monde illisible : {e}", world_dir.display()))?;
    if meta.file_type().is_symlink() {
        return Err(format!(
            "{} : les liens symboliques sont refusés",
            world_dir.display()
        ));
    }
    if !meta.is_dir() {
        return Err(format!("{} : ce n'est pas un dossier", world_dir.display()));
    }

    let src_canon =
        fs::canonicalize(world_dir).map_err(|e| format!("{} : {e}", world_dir.display()))?;
    let root = read_level_root(world_dir)?;
    let info = level_meta(&root)?;

    let fallback = world_dir
        .file_name()
        .and_then(OsStr::to_str)
        .unwrap_or("world");
    let base = sanitize_component(info.name.as_deref().unwrap_or(fallback));

    // Refuser une destination à l'intérieur du monde source avant de créer
    // quoi que ce soit (sinon la copie se copierait elle-même).
    let dest_resolved =
        resolve_for_compare(dest_dir).map_err(|e| format!("{} : {e}", dest_dir.display()))?;
    if dest_resolved.starts_with(&src_canon) {
        return Err(format!(
            "{} : la destination est à l'intérieur du monde source",
            dest_dir.display()
        ));
    }

    fs::create_dir_all(dest_dir).map_err(|e| format!("{} : {e}", dest_dir.display()))?;
    let dest_canon =
        fs::canonicalize(dest_dir).map_err(|e| format!("{} : {e}", dest_dir.display()))?;
    if dest_canon.starts_with(&src_canon) {
        return Err(format!(
            "{} : la destination est à l'intérieur du monde source",
            dest_dir.display()
        ));
    }

    let dest = create_unique_dir(dest_dir, &base, NameKind::Export)?;
    let result = copy_tree(world_dir, &dest).and_then(|_| make_tree_writable(&dest));
    if let Err(err) = result {
        cleanup_partial(&dest);
        return Err(err);
    }
    Ok(dest)
}

// ─────────────────────────────────────────────────────────────── import

fn import_directory(src: &Path, saves: &Path) -> Result<PathBuf, String> {
    let src_canon = fs::canonicalize(src).map_err(|e| format!("{} : {e}", src.display()))?;
    let root = read_level_root(src)?;
    let meta = level_meta(&root)?;
    let base = sanitize_component(meta.name.as_deref().unwrap_or("world"));

    let saves_resolved =
        resolve_for_compare(saves).map_err(|e| format!("{} : {e}", saves.display()))?;
    if saves_resolved.starts_with(&src_canon) {
        return Err(format!(
            "{} : le dossier de sauvegardes est à l'intérieur du monde source",
            saves.display()
        ));
    }

    fs::create_dir_all(saves).map_err(|e| format!("{} : {e}", saves.display()))?;
    let saves_canon = fs::canonicalize(saves).map_err(|e| format!("{} : {e}", saves.display()))?;
    if saves_canon.starts_with(&src_canon) {
        return Err(format!(
            "{} : le dossier de sauvegardes est à l'intérieur du monde source",
            saves.display()
        ));
    }

    let dest = create_unique_dir(saves, &base, NameKind::Import)?;
    let result = copy_tree(src, &dest).and_then(|_| make_tree_writable(&dest));
    if let Err(err) = result {
        cleanup_partial(&dest);
        return Err(err);
    }
    Ok(dest)
}

fn import_zip(src: &Path, saves: &Path) -> Result<PathBuf, String> {
    let file = File::open(src).map_err(|e| format!("{} : {e}", src.display()))?;
    let mut archive = ZipArchive::new(file)
        .map_err(|e| format!("{} : archive ZIP invalide : {e}", src.display()))?;

    // Première passe : valider tous les chemins et lire level.dat avant de
    // créer la moindre destination.
    let entries = scan_zip(&mut archive)?;
    let prefix = detect_root(&entries)?;
    let level_index = entries
        .iter()
        .find(|entry| {
            !entry.is_dir
                && strip_root_path(&entry.path, &prefix)
                    .map(|rest| rest == "level.dat")
                    .unwrap_or(false)
        })
        .map(|entry| entry.index)
        .ok_or_else(|| "archive ZIP : level.dat introuvable".to_string())?;

    let level_bytes = read_zip_entry(&mut archive, level_index)?;
    let root = nbt::read_gzip(&level_bytes)
        .map_err(|e| format!("archive ZIP : level.dat illisible : {e}"))?;
    let meta = level_meta(&root)?;
    let base = sanitize_component(meta.name.as_deref().unwrap_or("world"));

    fs::create_dir_all(saves).map_err(|e| format!("{} : {e}", saves.display()))?;
    let dest = create_unique_dir(saves, &base, NameKind::Import)?;
    let result =
        extract_zip(&mut archive, &entries, &prefix, &dest).and_then(|_| make_tree_writable(&dest));
    if let Err(err) = result {
        cleanup_partial(&dest);
        return Err(err);
    }
    Ok(dest)
}

#[derive(Debug)]
struct ZipEntryInfo {
    index: usize,
    /// Chemin normalisé, séparateurs `/`, sans slash final.
    path: String,
    is_dir: bool,
}

fn scan_zip(archive: &mut ZipArchive<File>) -> Result<Vec<ZipEntryInfo>, String> {
    let mut entries = Vec::with_capacity(archive.len());
    for index in 0..archive.len() {
        let entry = archive
            .by_index(index)
            .map_err(|e| format!("archive ZIP, entrée {} : {e}", index + 1))?;
        let is_dir = entry.is_dir();
        let path = normalize_zip_path(entry.name(), is_dir)?;

        if let Some(mode) = entry.unix_mode() {
            let kind = mode & 0o170000;
            if kind == 0o120000 {
                return Err(format!(
                    "archive ZIP : lien symbolique refusé ({})",
                    entry.name()
                ));
            }
            if kind != 0 && kind != 0o100000 && kind != 0o040000 {
                return Err(format!(
                    "archive ZIP : type de fichier spécial refusé ({})",
                    entry.name()
                ));
            }
        }

        entries.push(ZipEntryInfo {
            index,
            path,
            is_dir,
        });
    }
    Ok(entries)
}

/// Vérifie et normalise un chemin d'entrée ZIP.
fn normalize_zip_path(raw: &str, is_dir: bool) -> Result<String, String> {
    if raw.contains('\0') {
        return Err("archive ZIP : nom d'entrée contenant un octet NUL".to_string());
    }
    let normalized = raw.replace('\\', "/");
    if normalized.starts_with('/') {
        return Err(format!("archive ZIP : chemin absolu refusé ({raw})"));
    }

    let mut parts = Vec::new();
    for part in normalized.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return Err(format!("archive ZIP : chemin avec '..' refusé ({raw})"));
        }
        // Refuse les lecteurs Windows (`C:`) et les flux ADS (`fichier:flux`).
        if part.contains(':') {
            return Err(format!(
                "archive ZIP : chemin avec lecteur/flux Windows refusé ({raw})"
            ));
        }
        parts.push(part);
    }

    if parts.is_empty() {
        if is_dir {
            return Ok(String::new());
        }
        return Err(format!("archive ZIP : chemin d'entrée vide ({raw})"));
    }
    Ok(parts.join("/"))
}

/// Détermine le dossier racine commun à l'archive (souvent un dossier
/// enveloppant, par exemple `Monde/level.dat`).
fn detect_root(entries: &[ZipEntryInfo]) -> Result<String, String> {
    let levels: Vec<&ZipEntryInfo> = entries
        .iter()
        .filter(|entry| !entry.is_dir && entry.path.rsplit('/').next() == Some("level.dat"))
        .collect();

    if levels.len() != 1 {
        return Err(format!(
            "archive ZIP : un seul level.dat attendu, {} trouvé(s)",
            levels.len()
        ));
    }

    let level_path = &levels[0].path;
    let prefix = level_path
        .rsplit_once('/')
        .map(|(parent, _)| parent.to_string())
        .unwrap_or_default();

    for entry in entries {
        let inside = if prefix.is_empty() {
            true
        } else {
            entry.path == prefix || entry.path.starts_with(&format!("{prefix}/"))
        };
        if inside {
            continue;
        }
        // Un verrou ou des métadonnées macOS à la racine de l'archive ne
        // doivent pas empêcher l'import d'un monde enveloppé.
        let base = entry.path.rsplit('/').next().unwrap_or("");
        if base == LOCK_FILE || entry.path.starts_with("__MACOSX/") {
            continue;
        }
        return Err(format!(
            "archive ZIP : entrée hors du dossier racine '{prefix}' ({})",
            entry.path
        ));
    }

    let mut seen = HashSet::new();
    for entry in entries {
        if entry.is_dir {
            continue;
        }
        let Some(rest) = strip_root_path(&entry.path, &prefix) else {
            continue;
        };
        if rest.is_empty() {
            return Err("archive ZIP : entrée de fichier vide".to_string());
        }
        if rest.rsplit('/').next() == Some(LOCK_FILE) {
            continue;
        }
        if !seen.insert(rest.to_string()) {
            return Err(format!("archive ZIP : entrée dupliquée ({rest})"));
        }
    }

    Ok(prefix)
}

fn strip_root_path<'a>(path: &'a str, prefix: &str) -> Option<&'a str> {
    if prefix.is_empty() {
        return Some(path);
    }
    if path == prefix {
        return Some("");
    }
    path.strip_prefix(prefix)
        .and_then(|rest| rest.strip_prefix('/'))
}

fn read_zip_entry(archive: &mut ZipArchive<File>, index: usize) -> Result<Vec<u8>, String> {
    let entry = archive
        .by_index(index)
        .map_err(|e| format!("archive ZIP : {e}"))?;
    if entry.size() > MAX_LEVEL_DAT_BYTES {
        return Err(format!(
            "archive ZIP : level.dat trop volumineux ({} octets)",
            entry.size()
        ));
    }
    let mut bytes = Vec::new();
    entry
        .take(MAX_LEVEL_DAT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("archive ZIP : lecture de level.dat : {e}"))?;
    if bytes.len() as u64 > MAX_LEVEL_DAT_BYTES {
        return Err("archive ZIP : level.dat trop volumineux".to_string());
    }
    Ok(bytes)
}

fn extract_zip(
    archive: &mut ZipArchive<File>,
    entries: &[ZipEntryInfo],
    prefix: &str,
    dest: &Path,
) -> Result<(), String> {
    for entry in entries {
        let Some(rest) = strip_root_path(&entry.path, prefix) else {
            continue;
        };
        if rest.is_empty() {
            continue;
        }
        let base = rest.rsplit('/').next().unwrap_or("");
        if base == LOCK_FILE {
            continue;
        }

        let out = dest.join(rest);
        if entry.is_dir {
            fs::create_dir_all(&out).map_err(|e| format!("{} : {e}", out.display()))?;
            continue;
        }

        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("{} : {e}", parent.display()))?;
        }
        let mut source = archive
            .by_index(entry.index)
            .map_err(|e| format!("archive ZIP : {e}"))?;
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&out)
            .map_err(|e| format!("{} : {e}", out.display()))?;
        io::copy(&mut source, &mut file).map_err(|e| format!("{} : {e}", out.display()))?;
        file.flush()
            .map_err(|e| format!("{} : {e}", out.display()))?;
        drop(file);

        make_writable(&out, false)?;
    }
    Ok(())
}

// ─────────────────────────────────────────────────────── copie / permissions

/// Copie récursivement le contenu d'un monde, sans suivre les liens symboliques
/// et sans copier `session.lock`.
fn copy_tree(src: &Path, dst: &Path) -> Result<(), String> {
    let entries = fs::read_dir(src).map_err(|e| format!("{} : {e}", src.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("{} : {e}", src.display()))?;
        let name = entry.file_name();
        if name == OsStr::new(LOCK_FILE) {
            continue;
        }

        let from = entry.path();
        let to = dst.join(&name);
        let file_type = entry
            .file_type()
            .map_err(|e| format!("{} : {e}", from.display()))?;

        if file_type.is_symlink() {
            return Err(format!("{} : lien symbolique refusé", from.display()));
        }
        if file_type.is_dir() {
            fs::create_dir(&to).map_err(|e| format!("{} : {e}", to.display()))?;
            copy_tree(&from, &to)?;
            make_writable(&to, true)?;
        } else if file_type.is_file() {
            fs::copy(&from, &to)
                .map_err(|e| format!("{} -> {} : {e}", from.display(), to.display()))?;
            make_writable(&to, false)?;
        } else {
            return Err(format!(
                "{} : type de fichier spécial refusé",
                from.display()
            ));
        }
    }
    Ok(())
}

fn make_tree_writable(path: &Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("{} : {e}", path.display()))?;
    if meta.file_type().is_symlink() {
        return Err(format!("{} : lien symbolique refusé", path.display()));
    }
    if meta.is_dir() {
        let entries = fs::read_dir(path).map_err(|e| format!("{} : {e}", path.display()))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("{} : {e}", path.display()))?;
            make_tree_writable(&entry.path())?;
        }
    }
    make_writable(path, meta.is_dir())
}

fn make_writable(path: &Path, is_dir: bool) -> Result<(), String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("{} : {e}", path.display()))?;
    if meta.file_type().is_symlink() {
        return Err(format!("{} : lien symbolique refusé", path.display()));
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = meta.permissions();
        let add = if is_dir { 0o700 } else { 0o600 };
        perms.set_mode(perms.mode() | add);
        fs::set_permissions(path, perms)
            .map_err(|e| format!("{} : permissions : {e}", path.display()))?;
    }

    #[cfg(not(unix))]
    {
        let mut perms = meta.permissions();
        perms.set_readonly(false);
        fs::set_permissions(path, perms)
            .map_err(|e| format!("{} : permissions : {e}", path.display()))?;
    }

    Ok(())
}

// ─────────────────────────────────────────────────────────────── noms / chemins

#[derive(Debug, Clone, Copy)]
enum NameKind {
    Import,
    Export,
}

impl NameKind {
    fn candidate(self, base: &str, index: usize) -> String {
        match (self, index) {
            (NameKind::Import, 0) => base.to_string(),
            (NameKind::Import, n) => format!("{base} ({n})"),
            (NameKind::Export, 0) => format!("{base}_rustexport"),
            (NameKind::Export, n) => format!("{base}_rustexport_{n}"),
        }
    }
}

fn create_unique_dir(parent: &Path, base: &str, kind: NameKind) -> Result<PathBuf, String> {
    let mut index = 0usize;
    loop {
        let candidate = parent.join(kind.candidate(base, index));
        match fs::create_dir(&candidate) {
            Ok(()) => return Ok(candidate),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                index = index
                    .checked_add(1)
                    .ok_or_else(|| "trop de collisions de noms".to_string())?;
            }
            Err(err) => {
                return Err(format!("{} : {err}", candidate.display()));
            }
        }
    }
}

/// Transforme un `LevelName` en un unique composant de chemin portable.
fn sanitize_component(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.trim().chars() {
        if ch.is_control() || matches!(ch, '/' | '\\' | '<' | '>' | ':' | '"' | '|' | '?' | '*') {
            out.push('_');
        } else {
            out.push(ch);
        }
    }

    let mut out = out.trim_end_matches(|c| c == '.' || c == ' ').to_string();
    if out.is_empty() || out == "." || out == ".." {
        return "world".to_string();
    }

    const MAX_CHARS: usize = 120;
    if out.chars().count() > MAX_CHARS {
        out = out.chars().take(MAX_CHARS).collect();
        out = out.trim_end_matches(|c| c == '.' || c == ' ').to_string();
        if out.is_empty() {
            return "world".to_string();
        }
    }

    // Noms réservés Windows (CON, NUL, COM1, …), même sur Linux : le monde
    // doit rester copiable sur toutes les plateformes.
    let stem = out.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(
        stem.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    );
    if reserved {
        out.push('_');
    }
    out
}

fn absolute_lexical(path: &Path) -> io::Result<PathBuf> {
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };

    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    Ok(out)
}

/// Résout un chemin même s'il n'existe pas encore, en canonisant le plus long
/// ancêtre existant puis en rajoutant la partie manquante. Sert à comparer une
/// future destination au monde source avant toute création de dossier.
fn resolve_for_compare(path: &Path) -> io::Result<PathBuf> {
    let absolute = absolute_lexical(path)?;
    let mut probe = absolute.clone();
    let mut tail: Vec<OsString> = Vec::new();

    loop {
        match fs::canonicalize(&probe) {
            Ok(mut base) => {
                for part in tail.iter().rev() {
                    base.push(part);
                }
                return Ok(base);
            }
            Err(_) => {
                let Some(name) = probe.file_name().map(OsStr::to_os_string) else {
                    return Ok(absolute);
                };
                tail.push(name);
                if !probe.pop() {
                    return Ok(absolute);
                }
            }
        }
    }
}

fn cleanup_partial(dest: &Path) {
    let _ = make_tree_writable(dest);
    let _ = fs::remove_dir_all(dest);
}

// ─────────────────────────────────────────────────────────────── level.dat

#[derive(Debug, Clone)]
struct LevelMeta {
    name: Option<String>,
    data_version: i32,
    seed: Option<i64>,
    game_mode: Option<i32>,
    hardcore: bool,
    difficulty: Option<i32>,
    allow_commands: Option<bool>,
    spawn: Option<(i32, i32, i32)>,
}

fn level_data(root: &Root) -> &Tag {
    root.tag.get("Data").unwrap_or(&root.tag)
}

fn read_level_root(dir: &Path) -> Result<Root, String> {
    let path = dir.join("level.dat");
    let meta = fs::symlink_metadata(&path)
        .map_err(|e| format!("{} : level.dat introuvable : {e}", dir.display()))?;
    if meta.file_type().is_symlink() {
        return Err(format!(
            "{} : level.dat est un lien symbolique, refusé",
            path.display()
        ));
    }
    if !meta.is_file() {
        return Err(format!(
            "{} : level.dat n'est pas un fichier",
            path.display()
        ));
    }

    let bytes = fs::read(&path).map_err(|e| format!("{} : {e}", path.display()))?;
    nbt::read_gzip(&bytes).map_err(|e| format!("{} : level.dat illisible : {e}", path.display()))
}

fn level_meta(root: &Root) -> Result<LevelMeta, String> {
    let data = level_data(root);
    let data_version = data
        .get("DataVersion")
        .and_then(tag_i32)
        .ok_or_else(|| "level.dat : champ DataVersion absent".to_string())?;
    if data_version != REQUIRED_DATA_VERSION {
        return Err(format!(
            "level.dat : DataVersion {data_version}, version requise {REQUIRED_DATA_VERSION} (Minecraft Java 1.20.1)"
        ));
    }

    let name = data
        .get("LevelName")
        .and_then(Tag::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string);

    let seed = data
        .get("WorldGenSettings")
        .and_then(|w| w.get("seed"))
        .and_then(tag_i64)
        .or_else(|| data.get("RandomSeed").and_then(tag_i64));

    let game_mode = data.get("GameType").and_then(tag_i32);
    let hardcore = data
        .get("hardcore")
        .and_then(|tag| tag_i32(tag))
        .map(|v| v != 0)
        .unwrap_or(false);
    let difficulty = data.get("Difficulty").and_then(tag_i32);
    let allow_commands = data
        .get("allowCommands")
        .or_else(|| data.get("allow_commands"))
        .and_then(|tag| tag_i32(tag))
        .map(|v| v != 0);
    let spawn = match (
        data.get("SpawnX").and_then(tag_i32),
        data.get("SpawnY").and_then(tag_i32),
        data.get("SpawnZ").and_then(tag_i32),
    ) {
        (Some(x), Some(y), Some(z)) => Some((x, y, z)),
        _ => None,
    };

    Ok(LevelMeta {
        name,
        data_version,
        seed,
        game_mode,
        hardcore,
        difficulty,
        allow_commands,
        spawn,
    })
}

fn tag_i32(tag: &Tag) -> Option<i32> {
    tag.as_i32()
        .or_else(|| tag.as_i8().map(i32::from))
        .or_else(|| tag.as_i16().map(i32::from))
}

fn tag_i64(tag: &Tag) -> Option<i64> {
    tag.as_i64()
        .or_else(|| tag.as_i32().map(i64::from))
        .or_else(|| tag.as_i16().map(i64::from))
        .or_else(|| tag.as_i8().map(i64::from))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_rejects_traversal_and_separators() {
        assert_eq!(sanitize_component(".."), "world");
        assert_eq!(sanitize_component("a/b"), "a_b");
        assert_eq!(sanitize_component("a\\b"), "a_b");
        assert_eq!(sanitize_component("  "), "world");
        assert_eq!(sanitize_component("CON"), "CON_");
        assert_eq!(sanitize_component("Monde"), "Monde");
    }

    #[test]
    fn zip_paths_reject_absolute_and_parent() {
        assert!(normalize_zip_path("../evil", false).is_err());
        assert!(normalize_zip_path("/evil", false).is_err());
        assert!(normalize_zip_path("C:\\evil", false).is_err());
        assert!(normalize_zip_path("a/../b", false).is_err());
        assert_eq!(
            normalize_zip_path("Monde/level.dat", false).unwrap(),
            "Monde/level.dat"
        );
    }
}
