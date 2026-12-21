//! Lecture, validation et installation locale des modpacks Modrinth `.mrpack`.
//!
//! Un modpack Modrinth est une archive ZIP (formatVersion 1) contenant :
//!
//! ```text
//! modrinth.index.json   # index obligatoire à la racine
//! overrides/            # fichiers ajoutés au dossier de jeu (client + serveur)
//! client-overrides/     # fichiers ajoutés au dossier de jeu côté client uniquement
//! server-overrides/     # fichiers ajoutés au dossier de jeu côté serveur uniquement
//! ```
//!
//! L'index décrit les fichiers téléchargeables (`mods/`, `resourcepacks/`…)
//! avec leurs hashes SHA-1/SHA-512, leurs URL de téléchargement et un éventuel
//! indicateur d'environnement (`client` / `server` : `required`, `optional` ou
//! `unsupported`, l'absence valant `required`).
//!
//! Ce module ne réalise aucun accès réseau : il lit et valide l'index ou
//! l'archive, vérifie les fichiers locaux, prépare la liste des téléchargements
//! à effectuer et extrait les overrides de façon sûre. Il lit également le
//! `mrpack/modrinth.index.json` d'une instance Prism gérée via
//! [`read_index`].
//!
//! ## Sécurité
//!
//! - Tous les chemins relatifs sont validés par [`validate_relative_path`] :
//!   pas de chemin absolu, pas de `..`, pas d'antislash, pas de segment vide,
//!   pas de lecteur Windows (`:`), pas de caractère de contrôle.
//! - Les archives ont une taille bornée (index 16 Mio, un fichier d'override
//!   512 Mio, 2 Gio d'overrides au total, 100 000 entrées).
//! - Toute entrée ZIP dangereuse (`../`, chemin absolu, antislash…) fait
//!   échouer la lecture de l'archive.
//! - L'extraction des overrides n'écrase que des fichiers ordinaires existants
//!   (jamais un lien symbolique ni un dossier) et refuse tout composant parent
//!   qui serait un lien symbolique. Le dossier cible lui-même ne doit pas être
//!   un lien symbolique.
//! - Ordre d'application des overrides : `overrides/` d'abord, puis
//!   `client-overrides/` (côté client) ou `server-overrides/` (côté serveur),
//!   ces derniers prenant donc la priorité en cas de même chemin.

use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha1::Sha1;
use sha2::{Digest, Sha512};

use crate::error::{Error, Result};

/// Nom du fichier d'index à la racine d'une archive `.mrpack`.
pub const MRPACK_INDEX_PATH: &str = "modrinth.index.json";
/// Préfixe des overrides communs client et serveur.
pub const OVERRIDES_PREFIX: &str = "overrides/";
/// Préfixe des overrides réservés au client.
pub const CLIENT_OVERRIDES_PREFIX: &str = "client-overrides/";
/// Préfixe des overrides réservés au serveur.
pub const SERVER_OVERRIDES_PREFIX: &str = "server-overrides/";
/// Seule version du format `.mrpack` prise en charge.
pub const SUPPORTED_FORMAT_VERSION: u32 = 1;

/// Taille maximale lue pour `modrinth.index.json` (16 Mio).
const MAX_INDEX_BYTES: u64 = 16 * 1024 * 1024;
/// Taille maximale d'un fichier d'override (512 Mio).
const MAX_OVERRIDE_FILE_BYTES: u64 = 512 * 1024 * 1024;
/// Taille maximale cumulée des overrides chargés en mémoire (2 Gio).
const MAX_OVERRIDE_TOTAL_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// Nombre maximal d'entrées dans une archive `.mrpack`.
const MAX_ARCHIVE_ENTRIES: usize = 100_000;

fn err(message: impl Into<String>) -> Error {
    Error::Message(format!("modpack Modrinth : {}", message.into()))
}

/// Côté d'installation d'un modpack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MrpackSide {
    /// Côté client (jeu joué localement).
    Client,
    /// Côté serveur dédié.
    Server,
}

impl MrpackSide {
    /// Nom canonique du côté (`"client"` ou `"server"`).
    pub fn as_str(self) -> &'static str {
        match self {
            MrpackSide::Client => "client",
            MrpackSide::Server => "server",
        }
    }
}

impl std::fmt::Display for MrpackSide {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// État d'un fichier d'index pour un côté donné.
///
/// La spécification Modrinth considère qu'un côté absent vaut `required` ; la
/// valeur réelle `unknown` rencontrée dans certains packs est normalisée en
/// `required` par prudence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MrpackEnvStatus {
    /// Fichier obligatoire pour ce côté.
    Required,
    /// Fichier facultatif pour ce côté.
    Optional,
    /// Fichier interdit pour ce côté (ne doit pas être installé).
    Unsupported,
}

impl MrpackEnvStatus {
    /// `true` si le fichier est obligatoire.
    pub fn is_required(self) -> bool {
        matches!(self, MrpackEnvStatus::Required)
    }

    /// `true` si le fichier peut être installé (obligatoire ou facultatif).
    pub fn is_supported(self) -> bool {
        !matches!(self, MrpackEnvStatus::Unsupported)
    }
}

/// Environnement déclaré par un fichier de l'index (`env` de la spec).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MrpackEnv {
    /// État côté client (`required`, `optional`, `unsupported`).
    #[serde(default)]
    pub client: Option<String>,
    /// État côté serveur (`required`, `optional`, `unsupported`).
    #[serde(default)]
    pub server: Option<String>,
}

impl MrpackEnv {
    /// État pour le côté demandé (absence = [`MrpackEnvStatus::Required`]).
    pub fn status(&self, side: MrpackSide) -> MrpackEnvStatus {
        let raw = match side {
            MrpackSide::Client => self.client.as_deref(),
            MrpackSide::Server => self.server.as_deref(),
        };
        parse_env_status(raw)
    }
}

fn parse_env_status(raw: Option<&str>) -> MrpackEnvStatus {
    match raw {
        Some("optional") => MrpackEnvStatus::Optional,
        Some("unsupported") => MrpackEnvStatus::Unsupported,
        // `unknown` apparaît dans de vrais index Modrinth (valeur héritée de
        // l'API) : on le normalise comme `required` par prudence.
        Some("unknown") | Some("required") | None => MrpackEnvStatus::Required,
        _ => MrpackEnvStatus::Required,
    }
}

/// Hashes attendus d'un fichier de l'index.
///
/// La spécification fournit normalement SHA-1 et SHA-512 ; au moins l'un des
/// deux doit être présent. SHA-512 est prioritaire lors de la vérification.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MrpackHashes {
    /// Hash SHA-1 hexadécimal (40 caractères).
    #[serde(default)]
    pub sha1: Option<String>,
    /// Hash SHA-512 hexadécimal (128 caractères).
    #[serde(default)]
    pub sha512: Option<String>,
}

impl MrpackHashes {
    /// `true` si aucun hash exploitable n'est renseigné.
    pub fn is_empty(&self) -> bool {
        self.sha1.as_deref().map(str::is_empty).unwrap_or(true)
            && self.sha512.as_deref().map(str::is_empty).unwrap_or(true)
    }

    /// Hash prioritaire à vérifier : SHA-512 s'il est présent, sinon SHA-1.
    ///
    /// Retourne `(algorithme, valeur attendue)` avec `"sha512"` ou `"sha1"`.
    pub fn preferred(&self) -> Option<(&'static str, &str)> {
        match self.sha512.as_deref().filter(|v| !v.is_empty()) {
            Some(value) => Some(("sha512", value)),
            None => self
                .sha1
                .as_deref()
                .filter(|v| !v.is_empty())
                .map(|value| ("sha1", value)),
        }
    }
}

/// Fichier décrit par `files[]` dans `modrinth.index.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MrpackFile {
    /// Chemin relatif au dossier de jeu, séparé par `/`.
    pub path: String,
    /// Hashes attendus (au moins un).
    pub hashes: MrpackHashes,
    /// URL de téléchargement (au moins une, toutes `http(s)`).
    pub downloads: Vec<String>,
    /// Taille attendue en octets, si fournie.
    #[serde(default)]
    pub file_size: Option<u64>,
    /// Disponibilité par côté ; absent = obligatoire des deux côtés.
    #[serde(default)]
    pub env: Option<MrpackEnv>,
}

impl MrpackFile {
    /// État du fichier pour le côté demandé (absence de `env` ou de clé =
    /// [`MrpackEnvStatus::Required`]).
    pub fn env_status(&self, side: MrpackSide) -> MrpackEnvStatus {
        self.env
            .as_ref()
            .map(|env| env.status(side))
            .unwrap_or(MrpackEnvStatus::Required)
    }

    /// `true` si le fichier est obligatoire côté client.
    pub fn client_required(&self) -> bool {
        self.env_status(MrpackSide::Client).is_required()
    }

    /// `true` si le fichier est obligatoire côté serveur.
    pub fn server_required(&self) -> bool {
        self.env_status(MrpackSide::Server).is_required()
    }

    /// `true` si le fichier doit être installé côté `side` (obligatoire ou
    /// facultatif, c'est-à-dire tout sauf `unsupported`).
    pub fn supported_for(&self, side: MrpackSide) -> bool {
        self.env_status(side).is_supported()
    }
}

/// Index `modrinth.index.json` d'un modpack Modrinth (formatVersion 1).
///
/// Les champs inconnus du JSON sont ignorés par la désérialisation pour rester
/// compatible avec les évolutions de la spécification. Utiliser
/// [`parse_index`] ou [`read_index`] pour bénéficier de la validation complète.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MrpackIndex {
    /// Version du format (doit valoir [`SUPPORTED_FORMAT_VERSION`], soit 1).
    pub format_version: u32,
    /// Jeu cible (doit valoir `"minecraft"`).
    pub game: String,
    /// Identifiant de version du modpack.
    pub version_id: String,
    /// Nom affiché du modpack.
    pub name: String,
    /// Résumé facultatif.
    #[serde(default)]
    pub summary: Option<String>,
    /// Fichiers téléchargeables, dans l'ordre déclaré.
    pub files: Vec<MrpackFile>,
    /// Dépendances du pack (map libre : `minecraft`, `fabric-loader`, `forge`,
    /// `neoforge`, `quilt-loader`…).
    #[serde(default)]
    pub dependencies: BTreeMap<String, String>,
}

impl MrpackIndex {
    /// Valide les invariants de l'index (format, champs obligatoires, chemins,
    /// doublons, URL, hashes, valeurs d'environnement, tailles).
    pub fn validate(&self) -> Result<()> {
        if self.format_version != SUPPORTED_FORMAT_VERSION {
            return Err(err(format!(
                "formatVersion {} non pris en charge (seule la version {SUPPORTED_FORMAT_VERSION} est supportée)",
                self.format_version
            )));
        }
        if self.game != "minecraft" {
            return Err(err(format!(
                "jeu « {} » non pris en charge (seul « minecraft » est supporté)",
                self.game
            )));
        }
        if self.name.trim().is_empty() {
            return Err(err("le champ « name » ne doit pas être vide"));
        }
        if self.version_id.trim().is_empty() {
            return Err(err("le champ « versionId » ne doit pas être vide"));
        }

        let mut seen_paths = HashSet::with_capacity(self.files.len());
        for file in &self.files {
            let path = &file.path;
            validate_relative_path_inner(path)
                .map_err(|reason| err(format!("chemin de fichier invalide : {reason}")))?;
            if !seen_paths.insert(path.clone()) {
                return Err(err(format!("chemin dupliqué dans files : « {path} »")));
            }

            if file.downloads.is_empty() {
                return Err(err(format!(
                    "fichier « {path} » : downloads est vide (au moins une URL est requise)"
                )));
            }
            for url in &file.downloads {
                if url.trim().is_empty() {
                    return Err(err(format!(
                        "fichier « {path} » : URL de téléchargement vide"
                    )));
                }
                if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
                    return Err(err(format!(
                        "fichier « {path} » : URL de téléchargement invalide « {url} »"
                    )));
                }
                if !(url.starts_with("https://") || url.starts_with("http://")) {
                    return Err(err(format!(
                        "fichier « {path} » : seule une URL http(s) est acceptée, obtenu « {url} »"
                    )));
                }
            }

            if file.hashes.is_empty() {
                return Err(err(format!(
                    "fichier « {path} » : au moins un hash sha1 ou sha512 est requis"
                )));
            }
            if let Some(sha1) = &file.hashes.sha1 {
                validate_hex_hash(sha1, 40, "sha1", path)?;
            }
            if let Some(sha512) = &file.hashes.sha512 {
                validate_hex_hash(sha512, 128, "sha512", path)?;
            }

            if file.file_size == Some(0) {
                return Err(err(format!("fichier « {path} » : fileSize nul incohérent")));
            }

            if let Some(env) = &file.env {
                validate_env_value(env.client.as_deref(), "client", path)?;
                validate_env_value(env.server.as_deref(), "server", path)?;
            }
        }
        Ok(())
    }

    /// Dépendance déclarée par le pack (ex. `"minecraft"` ou `"fabric-loader"`),
    /// si présente.
    pub fn dependency(&self, name: &str) -> Option<&str> {
        self.dependencies.get(name).map(String::as_str)
    }

    /// Fichiers à considérer pour le côté demandé : tout sauf `unsupported`,
    /// dans l'ordre de l'index (obligatoires et facultatifs).
    pub fn files_for_side(&self, side: MrpackSide) -> Vec<&MrpackFile> {
        self.files
            .iter()
            .filter(|file| file.env_status(side).is_supported())
            .collect()
    }
}

fn validate_hex_hash(value: &str, expected_len: usize, algo: &str, path: &str) -> Result<()> {
    if value.len() != expected_len || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(err(format!(
            "fichier « {path} » : hash {algo} invalide (« {value} »), {expected_len} caractères hexadécimaux attendus"
        )));
    }
    Ok(())
}

fn validate_env_value(value: Option<&str>, side: &str, path: &str) -> Result<()> {
    match value {
        None | Some("required") | Some("optional") | Some("unsupported") | Some("unknown") => {
            Ok(())
        }
        Some(other) => Err(err(format!(
            "fichier « {path} » : valeur env.{side} inconnue « {other} » (attendu required, optional, unsupported ou unknown)"
        ))),
    }
}

/// Valide qu'un chemin relatif de modpack est sûr et normalisé.
///
/// Refuse notamment : chaîne vide, chemin absolu (commençant par `/`), toute
/// occurrence de `\`, le caractère `:` (lecteur Windows), les caractères de
/// contrôle, les segments vides (y compris `/` final ou double), `.` et `..`.
///
/// ```
/// # use launcher_core::modpacks::validate_relative_path;
/// assert!(validate_relative_path("mods/example.jar").is_ok());
/// assert!(validate_relative_path("../evil.txt").is_err());
/// assert!(validate_relative_path("/etc/passwd").is_err());
/// ```
pub fn validate_relative_path(path: &str) -> Result<()> {
    validate_relative_path_inner(path).map_err(err)
}

fn validate_relative_path_inner(path: &str) -> std::result::Result<(), String> {
    if path.is_empty() {
        return Err("chemin relatif vide interdit".to_string());
    }
    if path.chars().any(|c| c.is_control()) {
        return Err(format!(
            "chemin relatif « {path} » interdit : caractère de contrôle"
        ));
    }
    if path.starts_with('/') {
        return Err(format!(
            "chemin relatif « {path} » interdit : chemin absolu"
        ));
    }
    if path.contains('\\') {
        return Err(format!("chemin relatif « {path} » interdit : antislash"));
    }
    if path.contains(':') {
        return Err(format!("chemin relatif « {path} » interdit : deux-points"));
    }
    for segment in path.split('/') {
        match segment {
            "" => return Err(format!("chemin relatif « {path} » interdit : segment vide")),
            "." | ".." => {
                return Err(format!(
                    "chemin relatif « {path} » interdit : traversée « {segment} »"
                ))
            }
            _ => {}
        }
    }
    Ok(())
}

/// Joint un chemin relatif validé au dossier de jeu, sans jamais en sortir.
pub fn resolve_game_path(game_dir: &Path, relative_path: &str) -> Result<PathBuf> {
    validate_relative_path(relative_path)?;
    let mut path = game_dir.to_path_buf();
    for segment in relative_path.split('/') {
        path.push(segment);
    }
    Ok(path)
}

/// Fichier d'override conservé en mémoire avec sa couche d'origine.
#[derive(Debug, Clone, PartialEq, Eq)]
struct OverrideEntry {
    layer: OverrideLayer,
    relative_path: String,
    data: Vec<u8>,
}

/// Couche d'origine d'un override dans l'archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OverrideLayer {
    Common,
    Client,
    Server,
}

impl OverrideLayer {
    fn matches(self, side: MrpackSide) -> bool {
        match (self, side) {
            (OverrideLayer::Common, _) => true,
            (OverrideLayer::Client, MrpackSide::Client) => true,
            (OverrideLayer::Server, MrpackSide::Server) => true,
            _ => false,
        }
    }

    fn classify(archive_path: &str) -> Option<(OverrideLayer, &str)> {
        if let Some(rest) = archive_path.strip_prefix(OVERRIDES_PREFIX) {
            Some((OverrideLayer::Common, rest))
        } else if let Some(rest) = archive_path.strip_prefix(CLIENT_OVERRIDES_PREFIX) {
            Some((OverrideLayer::Client, rest))
        } else if let Some(rest) = archive_path.strip_prefix(SERVER_OVERRIDES_PREFIX) {
            Some((OverrideLayer::Server, rest))
        } else {
            None
        }
    }
}

/// Modpack `.mrpack` lu en mémoire : index validé et overrides.
///
/// Les overrides sont chargés lors de [`read_mrpack`] (taille bornée) et
/// extraits par [`MrpackPack::extract_overrides`] ou [`extract_overrides`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MrpackPack {
    /// Index validé du modpack.
    pub index: MrpackIndex,
    overrides: Vec<OverrideEntry>,
}

impl MrpackPack {
    /// Chemins relatifs des overrides qui seraient extraits pour `side`, triés.
    ///
    /// Les chemins sont relatifs au dossier de jeu et ne comportent pas le
    /// préfixe `overrides/`, `client-overrides/` ou `server-overrides/`.
    pub fn override_paths(&self, side: MrpackSide) -> Vec<String> {
        self.effective_overrides(side)
            .into_keys()
            .map(str::to_string)
            .collect()
    }

    /// Extrait les overrides du pack dans `target_game_dir` pour `side`.
    ///
    /// Voir [`extract_overrides`] pour le détail du comportement.
    pub fn extract_overrides(
        &self,
        target_game_dir: &Path,
        side: MrpackSide,
    ) -> Result<Vec<String>> {
        extract_overrides(self, target_game_dir, side)
    }

    /// Applique l'ordre de priorité : commun d'abord, puis spécifique au côté.
    fn effective_overrides(&self, side: MrpackSide) -> BTreeMap<&str, &[u8]> {
        let mut map = BTreeMap::new();
        for entry in &self.overrides {
            if entry.layer == OverrideLayer::Common {
                map.insert(entry.relative_path.as_str(), entry.data.as_slice());
            }
        }
        for entry in &self.overrides {
            if entry.layer != OverrideLayer::Common && entry.layer.matches(side) {
                map.insert(entry.relative_path.as_str(), entry.data.as_slice());
            }
        }
        map
    }
}

/// Parse et valide un `modrinth.index.json` depuis une chaîne JSON.
///
/// Refuse entre autres : `formatVersion` différent de 1, `game` différent de
/// `minecraft`, `name`/`versionId` vides, chemins dangereux ou dupliqués,
/// `downloads` vide ou non http(s), hashes absents/mal formés, `fileSize` nul
/// et valeurs `env` inconnues. Les champs inconnus sont ignorés.
pub fn parse_index(json: &str) -> Result<MrpackIndex> {
    let index: MrpackIndex =
        serde_json::from_str(json).map_err(|e| err(format!("index JSON invalide : {e}")))?;
    index.validate()?;
    Ok(index)
}

/// Lit et valide un fichier `modrinth.index.json` (taille bornée à 16 Mio).
///
/// Utilisable directement sur le `mrpack/modrinth.index.json` d'une instance
/// Prism gérée (`ManagedPackType=modrinth`).
pub fn read_index(path: &Path) -> Result<MrpackIndex> {
    let text = read_text_bounded(path, MAX_INDEX_BYTES, "index de modpack")?;
    parse_index(&text)
}

fn read_text_bounded(path: &Path, limit: u64, what: &str) -> Result<String> {
    let file = File::open(path).map_err(|e| Error::io(path, e))?;
    let meta = file.metadata().map_err(|e| Error::io(path, e))?;
    if meta.len() > limit {
        return Err(err(format!(
            "{what} « {} » trop volumineux ({} octets, limite {} octets)",
            path.display(),
            meta.len(),
            limit
        )));
    }
    let mut bytes = Vec::new();
    let mut reader = file.take(limit + 1);
    reader
        .read_to_end(&mut bytes)
        .map_err(|e| Error::io(path, e))?;
    if bytes.len() as u64 > limit {
        return Err(err(format!(
            "{what} « {} » trop volumineux (limite {} octets)",
            path.display(),
            limit
        )));
    }
    String::from_utf8(bytes).map_err(|_| {
        err(format!(
            "{what} « {} » n'est pas en UTF-8 valide",
            path.display()
        ))
    })
}

fn read_entry_bounded<R: Read + ?Sized>(reader: &mut R, limit: u64, name: &str) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut limited = reader.take(limit + 1);
    limited.read_to_end(&mut bytes).map_err(|e| {
        err(format!(
            "lecture de l'entrée ZIP « {name} » impossible : {e}"
        ))
    })?;
    if bytes.len() as u64 > limit {
        return Err(err(format!(
            "entrée ZIP « {name} » trop volumineuse (limite {limit} octets)"
        )));
    }
    Ok(bytes)
}

/// Lit une archive `.mrpack` (ZIP) et charge son index validé et ses overrides.
///
/// L'archive doit contenir `modrinth.index.json` à la racine. Toute entrée ZIP
/// au chemin dangereux (absolu, `..`, antislash, segment vide…) entraîne un
/// refus de l'archive entière, y compris hors des dossiers d'overrides. Les
/// entrées inconnues (fichiers annexes) sont ignorées. Les entrées d'overrides
/// sont chargées en mémoire dans une limite de 512 Mio par fichier et 2 Gio au
/// total ; l'index est limité à 16 Mio et l'archive à 100 000 entrées.
pub fn read_mrpack(path: &Path) -> Result<MrpackPack> {
    let file = File::open(path).map_err(|e| Error::io(path, e))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|source| Error::Zip {
        path: path.to_path_buf(),
        source,
    })?;
    if archive.len() > MAX_ARCHIVE_ENTRIES {
        return Err(err(format!(
            "archive « {} » trop nombreuse en entrées ({} entrées, limite {MAX_ARCHIVE_ENTRIES})",
            path.display(),
            archive.len()
        )));
    }

    let mut index_json: Option<String> = None;
    let mut overrides: Vec<OverrideEntry> = Vec::new();
    let mut total_override_bytes: u64 = 0;

    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|source| Error::Zip {
            path: path.to_path_buf(),
            source,
        })?;
        let raw_name = entry.name().to_string();
        let is_dir = entry.is_dir() || raw_name.ends_with('/');
        validate_zip_entry_name(&raw_name, is_dir).map_err(|reason| {
            err(format!(
                "entrée ZIP dangereuse « {raw_name} » dans « {} » : {reason}",
                path.display()
            ))
        })?;
        if is_dir {
            continue;
        }

        if raw_name == MRPACK_INDEX_PATH {
            if index_json.is_some() {
                return Err(err(format!(
                    "{MRPACK_INDEX_PATH} présent plusieurs fois dans l'archive « {} »",
                    path.display()
                )));
            }
            if entry.size() > MAX_INDEX_BYTES {
                return Err(err(format!(
                    "{MRPACK_INDEX_PATH} trop volumineux ({} octets, limite {MAX_INDEX_BYTES} octets)",
                    entry.size()
                )));
            }
            let bytes = read_entry_bounded(&mut entry, MAX_INDEX_BYTES, &raw_name)?;
            let text = String::from_utf8(bytes)
                .map_err(|_| err(format!("{MRPACK_INDEX_PATH} n'est pas en UTF-8 valide")))?;
            index_json = Some(text);
            continue;
        }

        if let Some((layer, relative)) = OverrideLayer::classify(&raw_name) {
            if relative.is_empty() {
                return Err(err(format!(
                    "entrée d'override sans chemin : « {raw_name} »"
                )));
            }
            validate_relative_path_inner(relative).map_err(|reason| {
                err(format!(
                    "chemin d'override dangereux « {raw_name} » dans « {} » : {reason}",
                    path.display()
                ))
            })?;
            if entry.size() > MAX_OVERRIDE_FILE_BYTES {
                return Err(err(format!(
                    "override « {raw_name} » trop volumineux ({} octets, limite {MAX_OVERRIDE_FILE_BYTES} octets)",
                    entry.size()
                )));
            }
            let bytes = read_entry_bounded(&mut entry, MAX_OVERRIDE_FILE_BYTES, &raw_name)?;
            total_override_bytes = total_override_bytes.saturating_add(bytes.len() as u64);
            if total_override_bytes > MAX_OVERRIDE_TOTAL_BYTES {
                return Err(err(format!(
                    "overrides de l'archive « {} » trop volumineux (limite {MAX_OVERRIDE_TOTAL_BYTES} octets)",
                    path.display()
                )));
            }
            overrides.push(OverrideEntry {
                layer,
                relative_path: relative.to_string(),
                data: bytes,
            });
        }
        // Les autres entrées (README, fichiers annexes…) sont ignorées.
    }

    let json = index_json.ok_or_else(|| {
        err(format!(
            "{MRPACK_INDEX_PATH} absent de l'archive « {} »",
            path.display()
        ))
    })?;
    let index = parse_index(&json)?;
    Ok(MrpackPack { index, overrides })
}

/// Valide le nom brut d'une entrée ZIP (répertoire autorisé avec `/` final).
fn validate_zip_entry_name(name: &str, is_dir: bool) -> std::result::Result<(), String> {
    if name.is_empty() {
        return Err("nom vide".to_string());
    }
    let trimmed = if is_dir {
        name.strip_suffix('/').unwrap_or(name)
    } else {
        name
    };
    if trimmed.is_empty() {
        return Err("nom vide".to_string());
    }
    validate_relative_path_inner(trimmed)
}

/// Extrait les overrides de `pack` dans `target_game_dir` pour `side`.
///
/// Comportement Modrinth standard : les overrides complètent et écrasent les
/// fichiers existants du dossier de jeu (création des dossiers parents).
/// `overrides/` est toujours appliqué ; `client-overrides/` uniquement pour
/// [`MrpackSide::Client`] et `server-overrides/` uniquement pour
/// [`MrpackSide::Server`]. En cas de même chemin, l'override spécifique au
/// côté remplace l'override commun, et les entrées plus tardives de l'archive
/// remplacent les précédentes.
///
/// Sécurité : aucun chemin ne peut sortir de `target_game_dir` ; le dossier
/// cible, ses parents intermédiaires et les fichiers de destination ne doivent
/// jamais être des liens symboliques (refus explicite dans ce cas).
///
/// Retourne la liste triée des chemins relatifs extraits (séparateur `/`).
/// L'opération est idempotente : réappeler la fonction réécrit les mêmes
/// fichiers et renvoie la même liste.
pub fn extract_overrides(
    pack: &MrpackPack,
    target_game_dir: &Path,
    side: MrpackSide,
) -> Result<Vec<String>> {
    prepare_target_root(target_game_dir)?;
    let effective = pack.effective_overrides(side);
    let mut extracted = Vec::with_capacity(effective.len());
    for (relative, data) in effective {
        write_safe_file(target_game_dir, relative, data)?;
        extracted.push(relative.to_string());
    }
    Ok(extracted)
}

/// Lit une archive `.mrpack` puis en extrait les overrides dans
/// `target_game_dir` pour `side`.
///
/// Raccourci équivalent à [`read_mrpack`] suivi de [`extract_overrides`].
pub fn extract_overrides_from_archive(
    archive_path: &Path,
    target_game_dir: &Path,
    side: MrpackSide,
) -> Result<Vec<String>> {
    let pack = read_mrpack(archive_path)?;
    extract_overrides(&pack, target_game_dir, side)
}

/// Vérifie que le dossier cible existe et n'est pas un lien symbolique.
fn prepare_target_root(target: &Path) -> Result<()> {
    match fs::symlink_metadata(target) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(err(format!(
                    "le dossier de jeu cible « {} » est un lien symbolique (refusé)",
                    target.display()
                )));
            }
            if !meta.is_dir() {
                return Err(err(format!(
                    "le dossier de jeu cible « {} » n'est pas un dossier",
                    target.display()
                )));
            }
        }
        Err(e) if e.kind() == ErrorKind::NotFound => {
            fs::create_dir_all(target).map_err(|e| Error::io(target, e))?;
        }
        Err(e) => return Err(Error::io(target, e)),
    }
    Ok(())
}

/// Écrit un fichier relatif validé sans suivre ni écraser de lien symbolique.
fn write_safe_file(target_root: &Path, relative: &str, data: &[u8]) -> Result<()> {
    validate_relative_path(relative)?;
    let segments: Vec<&str> = relative.split('/').collect();
    let (file_name, dirs) = segments
        .split_last()
        .ok_or_else(|| err(format!("chemin relatif vide « {relative} »")))?;

    let mut current = target_root.to_path_buf();
    for dir in dirs {
        current.push(dir);
        match fs::symlink_metadata(&current) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(err(format!(
                        "extraction refusée : « {} » est un lien symbolique",
                        current.display()
                    )));
                }
                if !meta.is_dir() {
                    return Err(err(format!(
                        "extraction refusée : « {} » existe et n'est pas un dossier",
                        current.display()
                    )));
                }
            }
            Err(e) if e.kind() == ErrorKind::NotFound => match fs::create_dir(&current) {
                Ok(()) => {}
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                    let meta =
                        fs::symlink_metadata(&current).map_err(|e| Error::io(&current, e))?;
                    if meta.file_type().is_symlink() || !meta.is_dir() {
                        return Err(err(format!(
                            "extraction refusée : « {} » n'est pas un dossier sûr",
                            current.display()
                        )));
                    }
                }
                Err(e) => return Err(Error::io(&current, e)),
            },
            Err(e) => return Err(Error::io(&current, e)),
        }
    }

    let destination = current.join(file_name);
    match fs::symlink_metadata(&destination) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(err(format!(
                    "extraction refusée : la cible « {} » est un lien symbolique",
                    destination.display()
                )));
            }
            if meta.is_dir() {
                return Err(err(format!(
                    "extraction refusée : la cible « {} » est un dossier",
                    destination.display()
                )));
            }
        }
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(Error::io(&destination, e)),
    }
    fs::write(&destination, data).map_err(|e| Error::io(&destination, e))
}

/// Vérifie qu'un fichier local correspond aux hashes et à la taille attendus.
///
/// - Fichier absent (ou qui n'est pas un fichier ordinaire) : `Ok(false)`.
/// - `file_size` fourni et différent de la taille réelle : `Ok(false)`.
/// - SHA-512 prioritaire s'il est présent, sinon repli SHA-1 ; hash différent :
///   `Ok(false)`.
/// - Hash et taille conformes : `Ok(true)`.
///
/// Une erreur d'E/S autre que l'absence, ou un [`MrpackFile`] sans aucun hash,
/// produit une `Err`.
pub fn verify_local_file(path: &Path, file: &MrpackFile) -> Result<bool> {
    let meta = match fs::metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(Error::io(path, e)),
    };
    if !meta.is_file() {
        return Ok(false);
    }
    if let Some(expected_size) = file.file_size {
        if meta.len() != expected_size {
            return Ok(false);
        }
    }
    let (algo, expected) = file.hashes.preferred().ok_or_else(|| {
        err(format!(
            "fichier « {} » : aucun hash sha1 ou sha512 à vérifier",
            file.path
        ))
    })?;
    let mut handle = match File::open(path) {
        Ok(handle) => handle,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(Error::io(path, e)),
    };
    let actual = match algo {
        "sha512" => {
            let mut hasher = Sha512::new();
            let mut buf = [0u8; 64 * 1024];
            loop {
                let read = handle.read(&mut buf).map_err(|e| Error::io(path, e))?;
                if read == 0 {
                    break;
                }
                hasher.update(&buf[..read]);
            }
            hex::encode(hasher.finalize())
        }
        _ => {
            let mut hasher = Sha1::new();
            let mut buf = [0u8; 64 * 1024];
            loop {
                let read = handle.read(&mut buf).map_err(|e| Error::io(path, e))?;
                if read == 0 {
                    break;
                }
                hasher.update(&buf[..read]);
            }
            hex::encode(hasher.finalize())
        }
    };
    Ok(actual.eq_ignore_ascii_case(expected))
}

/// Plan local d'installation des fichiers d'un modpack pour un côté.
///
/// Construit par [`plan_downloads`], sans aucun accès réseau.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MrpackDownloadPlan {
    /// Côté considéré.
    pub side: MrpackSide,
    /// Fichiers supportés dont le fichier local est absent, invalide ou de
    /// mauvaise taille, dans l'ordre de l'index.
    pub to_download: Vec<MrpackFile>,
    /// Chemins relatifs des fichiers supportés déjà présents et vérifiés,
    /// dans l'ordre de l'index.
    pub up_to_date: Vec<String>,
    /// Chemins relatifs des fichiers marqués `unsupported` pour ce côté,
    /// dans l'ordre de l'index.
    pub skipped: Vec<String>,
}

impl MrpackDownloadPlan {
    /// `true` s'il reste au moins un fichier à télécharger.
    pub fn needs_download(&self) -> bool {
        !self.to_download.is_empty()
    }

    /// Nombre de fichiers à télécharger.
    pub fn download_count(&self) -> usize {
        self.to_download.len()
    }
}

/// Prépare le plan d'installation local pour `files_dir` et `side`.
///
/// Pour chaque fichier non `unsupported` pour le côté, vérifie le fichier local
/// `files_dir/<path>` via [`verify_local_file`] : s'il correspond déjà (hash
/// SHA-512 prioritaire, sinon SHA-1, et `fileSize` si fourni), il est placé
/// dans `up_to_date` ; sinon il est placé dans `to_download`. Les fichiers
/// `unsupported` sont listés dans `skipped`. Aucun téléchargement n'est
/// effectué et l'ordre de l'index est préservé dans chaque liste.
pub fn plan_downloads(
    index: &MrpackIndex,
    files_dir: &Path,
    side: MrpackSide,
) -> Result<MrpackDownloadPlan> {
    index.validate()?;
    let mut to_download = Vec::new();
    let mut up_to_date = Vec::new();
    let mut skipped = Vec::new();
    for file in &index.files {
        match file.env_status(side) {
            MrpackEnvStatus::Unsupported => skipped.push(file.path.clone()),
            MrpackEnvStatus::Required | MrpackEnvStatus::Optional => {
                let local = resolve_game_path(files_dir, &file.path)?;
                if verify_local_file(&local, file)? {
                    up_to_date.push(file.path.clone());
                } else {
                    to_download.push(file.clone());
                }
            }
        }
    }
    Ok(MrpackDownloadPlan {
        side,
        to_download,
        up_to_date,
        skipped,
    })
}
