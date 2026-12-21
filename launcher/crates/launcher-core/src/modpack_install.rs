//! Cœur d'installation et de mise à jour d'un modpack Modrinth `.mrpack`
//! dans un dossier de jeu.
//!
//! Ce module complète [`crate::modpacks`] (lecture/validation de l'index,
//! vérification locale, plan de téléchargement et extraction des overrides)
//! en orchestrant une installation complète et idempotente :
//!
//! 1. filtrage des fichiers selon le côté choisi (`client` / `server`) et
//!    les options (fichiers facultatifs inclus ou ignorés) ;
//! 2. vérification des fichiers locaux via
//!    [`crate::modpacks::verify_local_file`] : seuls les fichiers absents,
//!    de mauvaise taille ou au hash invalide sont retéléchargés ;
//! 3. téléchargement vérifié (SHA-1 et/ou SHA-512, taille `fileSize`) via
//!    [`Downloader::download_one`], avec repli sur les URL suivantes de
//!    `downloads` en cas d'échec et écriture atomique (fichier temporaire
//!    voisin puis renommage) ;
//! 4. extraction des overrides **après** les téléchargements, conformément à
//!    la spécification Modrinth : `overrides/` puis `client-overrides/` ou
//!    `server-overrides/` écrasent donc les fichiers téléchargés du pack en
//!    cas de même chemin.
//!
//! Les fichiers déjà présents dans le dossier de jeu mais absents du modpack
//! (mods ajoutés par l'utilisateur, sauvegardes, etc.) ne sont jamais
//! supprimés. Réinstaller le même pack est idempotent : une seconde
//! installation ne télécharge plus aucun fichier déjà valide et réapplique
//! simplement les overrides.
//!
//! ## Installation depuis un dossier (instance Prism)
//!
//! [`install_mrpack_dir`] et [`plan_mrpack_dir_install`] lisent un
//! `modrinth.index.json` décompressé (par exemple
//! `instances/<nom>/mrpack/modrinth.index.json` d'une instance Prism) et
//! cherchent les dossiers `overrides/`, `client-overrides/` et
//! `server-overrides/` à côté de ce fichier d'index. Prism Launcher ne
//! conserve en général que l'index dans `mrpack/` (les overrides ayant déjà
//! été appliqués au dossier `minecraft/`) : si ces dossiers sont absents,
//! l'installation se contente des fichiers listés dans l'index, sans erreur.
//!
//! Aucune fonction de planification n'écrit sur le disque ni n'accède au
//! réseau.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use futures::StreamExt;
use sha1::Sha1;
use sha2::{Digest, Sha512};
use tokio::io::AsyncReadExt;

use crate::download::{
    tmp_path, DownloadTask, Downloader, Progress, DEFAULT_CONCURRENCY,
};
use crate::error::{Error, Result};
use crate::modpacks::{
    read_index, read_mrpack, resolve_game_path, validate_relative_path, verify_local_file,
    MrpackEnvStatus, MrpackFile, MrpackIndex, MrpackSide,
};

fn err(message: impl Into<String>) -> Error {
    Error::Message(format!("modpack Modrinth : {}", message.into()))
}

/// Options d'installation d'un modpack Modrinth.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MrpackInstallOptions {
    /// Côté installé (`client` par défaut).
    pub side: MrpackSide,
    /// `true` (défaut) pour installer aussi les fichiers marqués `optional`
    /// pour le côté choisi ; `false` pour ne garder que les `required`.
    ///
    /// Les fichiers `unsupported` ne sont jamais installés.
    pub include_optional: bool,
}

impl Default for MrpackInstallOptions {
    fn default() -> Self {
        Self {
            side: MrpackSide::Client,
            include_optional: true,
        }
    }
}

impl MrpackInstallOptions {
    /// Options pour un côté donné, fichiers facultatifs inclus.
    pub fn for_side(side: MrpackSide) -> Self {
        Self {
            side,
            include_optional: true,
        }
    }
}

/// Plan d'installation d'un modpack dans un dossier de jeu.
///
/// Construit sans accès réseau ni écriture disque par
/// [`plan_mrpack_install`], [`plan_mrpack_archive_install`] ou
/// [`plan_mrpack_dir_install`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MrpackInstallPlan {
    /// Côté considéré.
    pub side: MrpackSide,
    /// Fichiers à télécharger (absents, taille différente ou hash invalide),
    /// dans l'ordre de l'index.
    pub to_download: Vec<MrpackFile>,
    /// Chemins relatifs des fichiers supportés déjà présents et valides,
    /// dans l'ordre de l'index.
    pub up_to_date: Vec<String>,
    /// Chemins relatifs des fichiers ignorés : `unsupported` pour ce côté, ou
    /// `optional` lorsque [`MrpackInstallOptions::include_optional`] vaut
    /// `false`, dans l'ordre de l'index.
    pub skipped: Vec<String>,
    /// Chemins relatifs des overrides qui seraient extraits pour ce côté,
    /// triés. Vide lorsque le plan est construit depuis un [`MrpackIndex`]
    /// seul (sans archive ni dossier d'overrides).
    pub overrides: Vec<String>,
}

impl MrpackInstallPlan {
    /// `true` s'il reste au moins un fichier à télécharger.
    pub fn needs_download(&self) -> bool {
        !self.to_download.is_empty()
    }

    /// Nombre de fichiers à télécharger.
    pub fn download_count(&self) -> usize {
        self.to_download.len()
    }

    /// Somme des tailles `fileSize` connues des fichiers à télécharger.
    pub fn total_download_bytes(&self) -> u64 {
        self.to_download
            .iter()
            .filter_map(|file| file.file_size)
            .sum()
    }
}

/// Bilan d'une installation de modpack Modrinth.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MrpackInstallReport {
    /// Côté installé.
    pub side: MrpackSide,
    /// Nombre de fichiers effectivement téléchargés (créés ou réparés).
    pub files_downloaded: usize,
    /// Nombre de fichiers déjà présents et valides avant l'installation.
    pub files_up_to_date: usize,
    /// Nombre de fichiers ignorés (`unsupported` pour le côté ou
    /// `optional` exclus par les options).
    pub files_skipped: usize,
    /// Nombre d'overrides extraits (dernière écriture par chemin effectif).
    pub overrides_extracted: usize,
    /// Octets réellement téléchargés pour les fichiers du pack.
    pub bytes_downloaded: u64,
    /// Chemins relatifs des fichiers téléchargés, dans l'ordre de l'index.
    pub downloaded_paths: Vec<String>,
    /// Chemins relatifs des fichiers déjà à jour, dans l'ordre de l'index.
    pub up_to_date_paths: Vec<String>,
    /// Chemins relatifs des fichiers ignorés, dans l'ordre de l'index.
    pub skipped_paths: Vec<String>,
    /// Chemins relatifs des overrides extraits, triés.
    pub overrides: Vec<String>,
    /// Avertissements non bloquants (repli sur une URL secondaire, etc.).
    pub warnings: Vec<String>,
}

impl MrpackInstallReport {
    /// Nombre total de fichiers de l'index pris en compte (téléchargés, déjà
    /// à jour ou ignorés).
    pub fn files_total(&self) -> usize {
        self.files_downloaded + self.files_up_to_date + self.files_skipped
    }
}

/// Planifie l'installation des fichiers d'un index dans `game_dir` pour le
/// côté et les options donnés.
///
/// L'index est validé via [`MrpackIndex::validate`]. Chaque fichier est
/// classé : `unsupported` (ou `optional` exclu) dans `skipped`, fichier local
/// valide au sens de [`verify_local_file`] dans `up_to_date`, sinon dans
/// `to_download`. Les chemins cibles sont validés par
/// [`resolve_game_path`]. Aucun fichier n'est écrit et aucun accès réseau
/// n'est effectué. Le champ `overrides` du plan est vide : utiliser
/// [`plan_mrpack_archive_install`] ou [`plan_mrpack_dir_install`] pour
/// connaître aussi les overrides à extraire.
pub fn plan_mrpack_install(
    index: &MrpackIndex,
    game_dir: &Path,
    options: &MrpackInstallOptions,
) -> Result<MrpackInstallPlan> {
    plan_index(index, game_dir, options, Vec::new())
}

/// Planifie l'installation d'une archive `.mrpack` (index + overrides).
///
/// L'archive est entièrement lue et validée avant toute écriture. Les
/// chemins d'overrides effectifs pour le côté choisi sont exposés dans
/// [`MrpackInstallPlan::overrides`].
pub fn plan_mrpack_archive_install(
    archive: &Path,
    game_dir: &Path,
    options: &MrpackInstallOptions,
) -> Result<MrpackInstallPlan> {
    let pack = read_mrpack(archive)?;
    let overrides = pack.override_paths(options.side);
    plan_index(&pack.index, game_dir, options, overrides)
}

/// Planifie l'installation depuis un `modrinth.index.json` décompressé et
/// les éventuels dossiers d'overrides voisins.
///
/// Les dossiers `overrides/`, puis `client-overrides/` (côté client) ou
/// `server-overrides/` (côté serveur), sont recherchés dans le même dossier
/// que `index_path`. S'ils sont absents, le plan contient simplement zéro
/// override.
pub fn plan_mrpack_dir_install(
    index_path: &Path,
    game_dir: &Path,
    options: &MrpackInstallOptions,
) -> Result<MrpackInstallPlan> {
    let index = read_index(index_path)?;
    let base_dir = index_base_dir(index_path);
    let overrides = collect_dir_overrides(base_dir, options.side)?;
    let paths = overrides.keys().cloned().collect();
    plan_index(&index, game_dir, options, paths)
}

fn plan_index(
    index: &MrpackIndex,
    game_dir: &Path,
    options: &MrpackInstallOptions,
    overrides: Vec<String>,
) -> Result<MrpackInstallPlan> {
    index.validate()?;
    let mut to_download = Vec::new();
    let mut up_to_date = Vec::new();
    let mut skipped = Vec::new();
    for file in &index.files {
        match file.env_status(options.side) {
            MrpackEnvStatus::Unsupported => skipped.push(file.path.clone()),
            MrpackEnvStatus::Optional if !options.include_optional => {
                skipped.push(file.path.clone())
            }
            MrpackEnvStatus::Required | MrpackEnvStatus::Optional => {
                let local = resolve_game_path(game_dir, &file.path)?;
                if verify_local_file(&local, file)? {
                    up_to_date.push(file.path.clone());
                } else {
                    to_download.push(file.clone());
                }
            }
        }
    }
    Ok(MrpackInstallPlan {
        side: options.side,
        to_download,
        up_to_date,
        skipped,
        overrides,
    })
}

/// Installe une archive `.mrpack` dans `game_dir`.
///
/// Comportement : voir la documentation du module. En résumé :
///
/// - les fichiers listés dans `files[]` sont filtrés par côté/options puis
///   téléchargés uniquement s'ils sont absents ou invalides ; chaque
///   téléchargement vérifie les hashes et la taille disponibles, essaie les
///   URL de `downloads` dans l'ordre et n'écrit la destination finale
///   qu'après vérification via un fichier temporaire voisin et un renommage
///   atomique ;
/// - les overrides de l'archive sont extraits **après** les téléchargements
///   comme le prévoit la spécification Modrinth, donc un override écrase un
///   fichier téléchargé de même chemin ;
/// - les fichiers existants du dossier de jeu absents du pack sont conservés ;
/// - l'opération est idempotente : une seconde exécution ne télécharge plus
///   les fichiers déjà valides.
///
/// En cas d'échec d'un téléchargement ou d'une vérification, aucun fichier
/// corrompu n'est laissé à la destination finale (le temporaire est
/// supprimé) et l'erreur mentionne le chemin du pack, la destination et les
/// URL tentées.
pub async fn install_mrpack_archive(
    archive: &Path,
    game_dir: &Path,
    options: &MrpackInstallOptions,
    downloader: &Downloader,
    progress: Arc<dyn Progress>,
) -> Result<MrpackInstallReport> {
    let pack = read_mrpack(archive)?;
    let overrides = pack.override_paths(options.side);
    let plan = plan_index(&pack.index, game_dir, options, overrides)?;
    prepare_game_root(game_dir)?;
    let mut report = install_plan_files(&plan, game_dir, downloader, progress).await?;
    // Spécification Modrinth : les overrides sont appliqués après les
    // fichiers téléchargés et les écrasent en cas de collision.
    let extracted = pack.extract_overrides(game_dir, options.side)?;
    report.overrides_extracted = extracted.len();
    report.overrides = extracted;
    Ok(report)
}

/// Installe un modpack depuis un `modrinth.index.json` décompressé.
///
/// Même comportement que [`install_mrpack_archive`], mais l'index est lu
/// depuis `index_path` et les overrides sont cherchés dans les dossiers
/// `overrides/`, `client-overrides/` et `server-overrides/` situés à côté de
/// l'index. Dans une instance Prism gérée, `mrpack/` ne contient souvent que
/// `modrinth.index.json` (les overrides sont déjà dans `minecraft/`) : dans
/// ce cas aucun override n'est extrait et l'installation des fichiers de
/// l'index reste valide.
pub async fn install_mrpack_dir(
    index_path: &Path,
    game_dir: &Path,
    options: &MrpackInstallOptions,
    downloader: &Downloader,
    progress: Arc<dyn Progress>,
) -> Result<MrpackInstallReport> {
    let index = read_index(index_path)?;
    let base_dir = index_base_dir(index_path);
    let overrides = collect_dir_overrides(base_dir, options.side)?;
    let override_paths: Vec<String> = overrides.keys().cloned().collect();
    let plan = plan_index(&index, game_dir, options, override_paths)?;
    prepare_game_root(game_dir)?;
    let mut report = install_plan_files(&plan, game_dir, downloader, progress).await?;
    let extracted = extract_dir_overrides(&overrides, game_dir)?;
    report.overrides_extracted = extracted.len();
    report.overrides = extracted;
    Ok(report)
}

/// Télécharge les fichiers `to_download` du plan avec une concurrence bornée
/// par [`DEFAULT_CONCURRENCY`], puis remplit le bilan.
async fn install_plan_files(
    plan: &MrpackInstallPlan,
    game_dir: &Path,
    downloader: &Downloader,
    progress: Arc<dyn Progress>,
) -> Result<MrpackInstallReport> {
    let mut report = MrpackInstallReport {
        side: plan.side,
        files_downloaded: 0,
        files_up_to_date: plan.up_to_date.len(),
        files_skipped: plan.skipped.len(),
        overrides_extracted: 0,
        bytes_downloaded: 0,
        downloaded_paths: Vec::new(),
        up_to_date_paths: plan.up_to_date.clone(),
        skipped_paths: plan.skipped.clone(),
        overrides: Vec::new(),
        warnings: Vec::new(),
    };

    let tasks: Vec<MrpackFile> = plan.to_download.clone();
    progress.start(tasks.len(), plan.total_download_bytes());

    let results: Vec<std::result::Result<(usize, String, u64, Vec<String>), (usize, Error)>> =
        futures::stream::iter(tasks.into_iter().enumerate())
            .map(|(index, file)| {
                let game_dir = game_dir.to_path_buf();
                let downloader = downloader.clone();
                async move {
                    match download_pack_file(&file, &game_dir, &downloader).await {
                        Ok((bytes, warnings)) => Ok((index, file.path.clone(), bytes, warnings)),
                        Err(error) => Err((index, error)),
                    }
                }
            })
            .buffer_unordered(DEFAULT_CONCURRENCY)
            .collect()
            .await;
    progress.finish();

    let mut results = results;
    results.sort_by_key(|result| match result {
        Ok((index, ..)) => *index,
        Err((index, _)) => *index,
    });

    let mut first_error: Option<Error> = None;
    for result in results {
        match result {
            Ok((_, path, bytes, warnings)) => {
                report.files_downloaded += 1;
                report.bytes_downloaded += bytes;
                report.downloaded_paths.push(path);
                report.warnings.extend(warnings);
            }
            Err((_, error)) => {
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }
    }
    if let Some(error) = first_error {
        return Err(error);
    }
    Ok(report)
}

/// Télécharge un fichier du pack vers sa destination finale de façon atomique,
/// en essayant chaque URL de `downloads` dans l'ordre.
async fn download_pack_file(
    file: &MrpackFile,
    game_dir: &Path,
    downloader: &Downloader,
) -> Result<(u64, Vec<String>)> {
    let dest = resolve_game_path(game_dir, &file.path)?;
    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| Error::io(parent, e))?;
    }

    let staging = staging_path(&dest);
    let mut failures: Vec<String> = Vec::new();

    for (attempt_index, url) in file.downloads.iter().enumerate() {
        cleanup_file(&staging).await;
        cleanup_file(&tmp_path(&staging)).await;

        let sha1 = file
            .hashes
            .sha1
            .as_deref()
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let task = DownloadTask::new(url.clone(), staging.clone())
            .with_integrity(sha1, file.file_size)
            .with_label(file.path.clone());

        let attempt = async {
            let (_outcome, transferred) = downloader.download_one(&task, false).await?;
            verify_staged_file(&staging, file, url).await?;
            tokio::fs::rename(&staging, &dest)
                .await
                .map_err(|e| Error::io(&dest, e))?;
            Ok::<u64, Error>(transferred)
        }
        .await;

        match attempt {
            Ok(bytes) => {
                let mut warnings = Vec::new();
                if attempt_index > 0 {
                    warnings.push(format!(
                        "fichier « {} » téléchargé depuis l'URL de repli {} ({}) après échec de : {}",
                        file.path,
                        attempt_index + 1,
                        url,
                        failures.join(" ; ")
                    ));
                }
                return Ok((bytes, warnings));
            }
            Err(error) => {
                cleanup_file(&staging).await;
                cleanup_file(&tmp_path(&staging)).await;
                failures.push(format!("{url} : {error}"));
            }
        }
    }

    Err(err(format!(
        "échec du téléchargement de « {} » vers {} : toutes les URL ont échoué ({})",
        file.path,
        dest.display(),
        failures.join(" ; ")
    )))
}

/// Vérifie le fichier téléchargé (taille, SHA-1 et SHA-512 disponibles)
/// avant son renommage vers la destination finale.
async fn verify_staged_file(path: &Path, file: &MrpackFile, url: &str) -> Result<()> {
    let meta = tokio::fs::metadata(path)
        .await
        .map_err(|e| Error::io(path, e))?;
    if let Some(expected_size) = file.file_size {
        if meta.len() != expected_size {
            return Err(err(format!(
                "taille invalide pour « {} » après téléchargement depuis {url} : attendu {expected_size} octets, obtenu {}",
                file.path,
                meta.len()
            )));
        }
    }

    let sha1_expected = file
        .hashes
        .sha1
        .as_deref()
        .filter(|value| !value.is_empty());
    let sha512_expected = file
        .hashes
        .sha512
        .as_deref()
        .filter(|value| !value.is_empty());
    if sha1_expected.is_none() && sha512_expected.is_none() {
        return Err(err(format!(
            "fichier « {} » : aucun hash sha1 ou sha512 à vérifier",
            file.path
        )));
    }

    let mut handle = tokio::fs::File::open(path)
        .await
        .map_err(|e| Error::io(path, e))?;
    let mut sha1 = sha1_expected.map(|_| Sha1::new());
    let mut sha512 = sha512_expected.map(|_| Sha512::new());
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let read = handle
            .read(&mut buffer)
            .await
            .map_err(|e| Error::io(path, e))?;
        if read == 0 {
            break;
        }
        if let Some(hasher) = sha1.as_mut() {
            hasher.update(&buffer[..read]);
        }
        if let Some(hasher) = sha512.as_mut() {
            hasher.update(&buffer[..read]);
        }
    }

    if let (Some(expected), Some(hasher)) = (sha1_expected, sha1) {
        let actual = hex::encode(hasher.finalize());
        if !actual.eq_ignore_ascii_case(expected) {
            return Err(err(format!(
                "hash SHA-1 invalide pour « {} » depuis {url} : attendu {expected}, obtenu {actual}",
                file.path
            )));
        }
    }
    if let (Some(expected), Some(hasher)) = (sha512_expected, sha512) {
        let actual = hex::encode(hasher.finalize());
        if !actual.eq_ignore_ascii_case(expected) {
            return Err(err(format!(
                "hash SHA-512 invalide pour « {} » depuis {url} : attendu {expected}, obtenu {actual}",
                file.path
            )));
        }
    }
    Ok(())
}

/// Chemin temporaire voisin (même dossier, donc même système de fichiers)
/// utilisé pour le téléchargement avant renommage atomique.
fn staging_path(dest: &Path) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
    let file_name = dest
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    dest.with_file_name(format!(
        ".{file_name}.{}.{}.mcrs-part",
        std::process::id(),
        sequence
    ))
}

async fn cleanup_file(path: &Path) {
    match tokio::fs::remove_file(path).await {
        Ok(()) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(_) => {}
    }
}

fn index_base_dir(index_path: &Path) -> &Path {
    index_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

/// Vérifie que le dossier racine du jeu existe et n'est pas un lien
/// symbolique (le crée si absent).
fn prepare_game_root(game_dir: &Path) -> Result<()> {
    match fs::symlink_metadata(game_dir) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(err(format!(
                    "le dossier de jeu cible « {} » est un lien symbolique (refusé)",
                    game_dir.display()
                )));
            }
            if !meta.is_dir() {
                return Err(err(format!(
                    "le dossier de jeu cible « {} » n'est pas un dossier",
                    game_dir.display()
                )));
            }
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {
            fs::create_dir_all(game_dir).map_err(|e| Error::io(game_dir, e))?;
        }
        Err(error) => return Err(Error::io(game_dir, error)),
    }
    Ok(())
}

/// Rassemble les overrides effectifs des dossiers voisins de l'index :
/// `overrides/` d'abord, puis `client-overrides/` ou `server-overrides/`
/// selon le côté, ces derniers écrasant les premiers à chemin égal.
fn collect_dir_overrides(
    base_dir: &Path,
    side: MrpackSide,
) -> Result<BTreeMap<String, PathBuf>> {
    let mut map = BTreeMap::new();
    collect_override_layer(&base_dir.join("overrides"), &mut map)?;
    let specific = match side {
        MrpackSide::Client => "client-overrides",
        MrpackSide::Server => "server-overrides",
    };
    collect_override_layer(&base_dir.join(specific), &mut map)?;
    Ok(map)
}

fn collect_override_layer(root: &Path, map: &mut BTreeMap<String, PathBuf>) -> Result<()> {
    match fs::symlink_metadata(root) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(err(format!(
                    "extraction d'overrides refusée : le dossier « {} » est un lien symbolique",
                    root.display()
                )));
            }
            if !meta.is_dir() {
                return Err(err(format!(
                    "extraction d'overrides refusée : « {} » n'est pas un dossier",
                    root.display()
                )));
            }
        }
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(Error::io(root, error)),
    }
    walk_override_dir(root, "", map)
}

fn walk_override_dir(
    dir: &Path,
    prefix: &str,
    map: &mut BTreeMap<String, PathBuf>,
) -> Result<()> {
    let entries = fs::read_dir(dir).map_err(|e| Error::io(dir, e))?;
    for entry in entries {
        let entry = entry.map_err(|e| Error::io(dir, e))?;
        let name = entry.file_name().into_string().map_err(|_| {
            err(format!(
                "nom de fichier non UTF-8 dans les overrides « {} »",
                dir.display()
            ))
        })?;
        let relative = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        validate_relative_path(&relative)?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path).map_err(|e| Error::io(&path, e))?;
        if meta.file_type().is_symlink() {
            return Err(err(format!(
                "extraction d'overrides refusée : « {} » est un lien symbolique",
                path.display()
            )));
        }
        if meta.is_dir() {
            walk_override_dir(&path, &relative, map)?;
        } else if meta.is_file() {
            map.insert(relative, path);
        } else {
            return Err(err(format!(
                "extraction d'overrides refusée : « {} » n'est pas un fichier ordinaire",
                path.display()
            )));
        }
    }
    Ok(())
}

fn extract_dir_overrides(
    overrides: &BTreeMap<String, PathBuf>,
    game_dir: &Path,
) -> Result<Vec<String>> {
    prepare_game_root(game_dir)?;
    let mut extracted = Vec::with_capacity(overrides.len());
    for (relative, source) in overrides {
        write_dir_override(game_dir, relative, source)?;
        extracted.push(relative.clone());
    }
    Ok(extracted)
}

/// Écrit un override issu d'un dossier sans suivre ni écraser de lien
/// symbolique, avec les mêmes règles de sécurité que l'extraction d'archive
/// de [`crate::modpacks`].
fn write_dir_override(target_root: &Path, relative: &str, source: &Path) -> Result<()> {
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
            Err(error) if error.kind() == ErrorKind::NotFound => match fs::create_dir(&current) {
                Ok(()) => {}
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                    let meta =
                        fs::symlink_metadata(&current).map_err(|e| Error::io(&current, e))?;
                    if meta.file_type().is_symlink() || !meta.is_dir() {
                        return Err(err(format!(
                            "extraction refusée : « {} » n'est pas un dossier sûr",
                            current.display()
                        )));
                    }
                }
                Err(error) => return Err(Error::io(&current, error)),
            },
            Err(error) => return Err(Error::io(&current, error)),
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
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(Error::io(&destination, error)),
    }

    let mut data = Vec::new();
    File::open(source)
        .and_then(|mut file| file.read_to_end(&mut data))
        .map_err(|e| Error::io(source, e))?;
    fs::write(&destination, data).map_err(|e| Error::io(&destination, e))
}
