//! Mises à jour du launcher : manifeste `latest.json`, téléchargement
//! vérifié (SHA-256) et application dans le dossier d'installation.
//!
//! # Format du manifeste
//!
//! ```json
//! {
//!   "version": "0.2.0",
//!   "date": "2026-10-13",
//!   "notes": "Corrections et nouvelles fonctionnalités.",
//!   "url": "https://exemple/minecraft_rs-portable-0.2.0-linux-x86_64.zip",
//!   "sha256": "ba7816bf…15ad",
//!   "size": 12345678
//! }
//! ```
//!
//! Seuls `version`, `url` et `sha256` sont obligatoires ; `date`, `notes` et
//! `size` sont facultatifs. `size`, quand il est présent, est contrôlé pendant
//! le téléchargement et le SHA-256 est **toujours** vérifié avant extraction.
//!
//! # Stratégie de remplacement
//!
//! 1. l'archive est téléchargée dans un dossier temporaire situé **dans**
//!    le dossier d'installation (même système de fichiers) ;
//! 2. son SHA-256 est comparé au manifeste ; en cas d'écart, rien n'est écrit ;
//! 3. elle est extraite dans ce dossier temporaire (les entrées dont le nom
//!    sortirait du dossier — `..`, chemin absolu — sont ignorées) ;
//! 4. chaque fichier extrait remplace le fichier correspondant de
//!    l'installation ; le dossier temporaire est supprimé à la fin.
//!
//! Sous Unix, le remplacement passe par un renommage atomique : les
//! permissions d'exécution stockées dans le ZIP sont restaurées, complétées
//! d'un bit exécutable pour les binaires connus (`minecraft_rs`, `launcher`,
//! `launcher-ui`, `run.sh`) afin que les archives créées sous Windows
//! restent utilisables. Un binaire en cours d'exécution peut ainsi être
//! remplacé sans erreur (l'ancien inode reste ouvert par le processus).
//!
//! Sous Windows, un exécutable **en cours d'exécution** est verrouillé et ne
//! peut être ni écrasé ni renommé : [`apply_update`] renvoie alors une erreur
//! explicite demandant de fermer le launcher puis de relancer la mise à jour
//! (voir `docs/PACKAGING.md` pour la stratégie par script de remplacement).
//!
//! Une installation **système** (paquet `.deb` installé dans
//! `/opt/minecraft-rust`, Flatpak, AppImage) appartient à root : le dossier de
//! l'exécutable n'est pas inscriptible par l'utilisateur. [`apply_update`]
//! refuse alors la mise à jour **avant tout téléchargement**, via
//! [`ensure_install_dir_writable`], avec un message renvoyant vers le
//! gestionnaire de paquets (limite documentée dans `docs/DEB_RELEASE.md`).
//!
//! # URL par défaut et modes
//!
//! Sans surcharge, le manifeste est lu depuis la dernière release GitHub du
//! projet : [`DEFAULT_MANIFEST_URL`]. La compilation
//! (`MCRS_RELEASE_MANIFEST_URL`) et l'exécution (`MCRS_UPDATE_URL`) peuvent la
//! remplacer, par exemple pour un miroir ou un test local.
//!
//! [`UpdateMode::Silent`] est le mode du démarrage automatique : une panne
//! réseau ou un manifeste invalide ne bloque jamais le lancement et n'affiche
//! rien. [`UpdateMode::Manual`] conserve le détail de l'erreur pour le bouton
//! « Vérifier les mises à jour » de l'interface. Dans les deux cas,
//! [`StartupCheck::Available`] contient le manifeste validé ; l'appelant peut
//! ensuite appeler [`apply_update_and_relaunch`] pour appliquer la mise à jour
//! puis relancer le launcher.
//!
//! # Test hors ligne
//!
//! [`check_for_update`], [`apply_update`] et [`UpdateMode::check`] ne
//! dépendent que du client HTTP (reqwest) : les tests d'intégration servent
//! `latest.json` et une petite archive depuis un serveur `TcpListener` local,
//! sans accès réseau externe.

use std::cmp::Ordering;
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::download::{DownloadTask, Downloader, NoProgress, Progress};
use crate::error::{Error, Result};

/// Nom du fichier de manifeste publié à côté des archives.
pub const MANIFEST_FILE_NAME: &str = "latest.json";

/// URL de manifeste utilisée quand aucune surcharge n'est fournie.
///
/// Le workflow `.github/workflows/launcher-release.yml` publie `latest.json`
/// comme asset de la dernière release GitHub ; l'URL ci-dessous suit donc
/// automatiquement la release marquée « latest ».
pub const DEFAULT_MANIFEST_URL: &str =
    "https://github.com/unstasium/Minecraft_Rust/releases/latest/download/latest.json";

/// Variable d'environnement qui surcharge l'URL du manifeste à l'exécution.
pub const ENV_UPDATE_URL: &str = "MCRS_UPDATE_URL";

/// Variable d'environnement qui fixe l'URL du manifeste à la compilation
/// (`MCRS_RELEASE_MANIFEST_URL`), utilisée en priorité par [`manifest_url`].
pub const ENV_RELEASE_MANIFEST_URL: &str = "MCRS_RELEASE_MANIFEST_URL";

/// Noms de fichiers dont le bit exécutable est forcé après mise à jour, même
/// si l'archive ne conserve pas les permissions (ZIP créée sous Windows).
pub const EXECUTABLE_NAMES: &[&str] =
    &["minecraft_rs", "launcher", "launcher-ui", "mcrs-java", "run.sh"];

/// Taille des buffers de lecture pour le hachage.
const HASH_BUFFER: usize = 64 * 1024;

/// Résout l'URL du manifeste à partir des surcharges éventuelles.
///
/// Priorité : compilation (`MCRS_RELEASE_MANIFEST_URL`), puis exécution
/// (`MCRS_UPDATE_URL`), puis [`DEFAULT_MANIFEST_URL`]. Les valeurs vides ou
/// composées uniquement d'espaces sont ignorées. Fonction pure, exposée pour
/// les tests et les intégrations qui veulent la même règle de priorité.
pub fn resolve_manifest_url(
    compile_override: Option<&str>,
    runtime_override: Option<&str>,
) -> String {
    compile_override
        .map(str::trim)
        .filter(|url| !url.is_empty())
        .or_else(|| {
            runtime_override
                .map(str::trim)
                .filter(|url| !url.is_empty())
        })
        .unwrap_or(DEFAULT_MANIFEST_URL)
        .to_string()
}

/// URL du manifeste de mise à jour configurée à la compilation
/// (`MCRS_RELEASE_MANIFEST_URL`) ou à l'exécution (`MCRS_UPDATE_URL`).
///
/// Retourne toujours une URL : [`DEFAULT_MANIFEST_URL`] (dernière release
/// GitHub) si aucune surcharge n'est définie. Le type `Option` est conservé
/// pour ne pas casser les appelants existants ; il vaut toujours `Some(_)`.
pub fn manifest_url() -> Option<String> {
    let runtime = std::env::var(ENV_UPDATE_URL).ok();
    Some(resolve_manifest_url(
        option_env!("MCRS_RELEASE_MANIFEST_URL"),
        runtime.as_deref(),
    ))
}

// ---------------------------------------------------------------------------
// Versions (sous-ensemble de semver)
// ---------------------------------------------------------------------------

/// Identifiant de pré-version (`alpha`, `1`, `rc-2`…).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Prerelease {
    /// Identifiant numérique (priorité la plus faible).
    Numeric(u64),
    /// Identifiant alphanumérique.
    Alpha(String),
}

/// Version analysée : `majeur.mineur.correctif` + pré-version optionnelle.
///
/// Accepte un préfixe `v`, un à trois nombres (`1`, `1.2`, `1.2.3`) et une
/// pré-version `-alpha.1` ; les métadonnées de compilation (`+build`) sont
/// ignorées. Une version sans pré-version est considérée **plus récente**
/// que la même avec pré-version (règle semver).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    major: u64,
    minor: u64,
    patch: u64,
    pre: Vec<Prerelease>,
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if !self.pre.is_empty() {
            write!(f, "-")?;
            for (index, identifier) in self.pre.iter().enumerate() {
                if index > 0 {
                    write!(f, ".")?;
                }
                match identifier {
                    Prerelease::Numeric(value) => write!(f, "{value}")?,
                    Prerelease::Alpha(value) => write!(f, "{value}")?,
                }
            }
        }
        Ok(())
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        self.major
            .cmp(&other.major)
            .then_with(|| self.minor.cmp(&other.minor))
            .then_with(|| self.patch.cmp(&other.patch))
            .then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                // Une version finale est plus récente que sa pré-version.
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => self.pre.cmp(&other.pre),
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Analyse une version (`v1.2.3`, `1.2`, `1.0.0-rc.1`…).
pub fn parse_version(text: &str) -> Result<Version> {
    let trimmed = text.trim();
    let without_v = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    let core_pre = without_v.split('+').next().unwrap_or(without_v);
    let (core, pre_text) = match core_pre.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (core_pre, None),
    };

    let mut numbers = [0u64; 3];
    let mut count = 0usize;
    for part in core.split('.') {
        if count == 3 || part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return Err(invalid_version(
                text,
                "format attendu : 1, 1.2 ou 1.2.3, pré-version optionnelle",
            ));
        }
        numbers[count] = part
            .parse::<u64>()
            .map_err(|_| invalid_version(text, "composant numérique trop grand"))?;
        count += 1;
    }
    if count == 0 {
        return Err(invalid_version(text, "version vide"));
    }

    let pre = match pre_text {
        Some(pre) => parse_prerelease(pre, text)?,
        None => Vec::new(),
    };
    Ok(Version {
        major: numbers[0],
        minor: numbers[1],
        patch: numbers[2],
        pre,
    })
}

fn parse_prerelease(pre: &str, full: &str) -> Result<Vec<Prerelease>> {
    if pre.is_empty() {
        return Err(invalid_version(full, "pré-version vide"));
    }
    let mut identifiers = Vec::new();
    for identifier in pre.split('.') {
        let valid = !identifier.is_empty()
            && identifier
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-');
        if !valid {
            return Err(invalid_version(
                full,
                &format!("identifiant de pré-version invalide « {identifier} »"),
            ));
        }
        if identifier.bytes().all(|b| b.is_ascii_digit()) {
            identifiers.push(Prerelease::Numeric(
                identifier.parse().unwrap_or(u64::MAX),
            ));
        } else {
            identifiers.push(Prerelease::Alpha(identifier.to_string()));
        }
    }
    Ok(identifiers)
}

fn invalid_version(version: &str, reason: &str) -> Error {
    Error::InvalidVersion {
        version: version.to_string(),
        reason: reason.to_string(),
    }
}

/// `true` si `candidate` est strictement plus récente que `current`.
pub fn is_newer(current: &str, candidate: &str) -> Result<bool> {
    Ok(parse_version(candidate)? > parse_version(current)?)
}

// ---------------------------------------------------------------------------
// Manifeste
// ---------------------------------------------------------------------------

/// Manifeste de mise à jour (`latest.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateManifest {
    /// Version publiée (`0.2.0` ou `v0.2.0`).
    pub version: String,
    /// Date de publication (ISO 8601, informative).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    /// Notes de version (texte libre, affiché dans l'interface).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    /// URL de l'archive ZIP de mise à jour.
    pub url: String,
    /// SHA-256 attendu de l'archive (64 caractères hexadécimaux).
    pub sha256: String,
    /// Taille attendue de l'archive en octets (facultatif).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
}

/// `true` si la chaîne est un SHA-256 hexadécimal (64 caractères).
pub fn is_sha256_hex(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Analyse et valide un manifeste de mise à jour.
///
/// `source_url` sert uniquement au diagnostic. Un champ obligatoire manquant
/// (`version`, `url`, `sha256`), une version illisible, une URL non
/// `http(s)://` ou un SHA-256 mal formé sont refusés.
pub fn parse_manifest(body: &str, source_url: &str) -> Result<UpdateManifest> {
    let manifest: UpdateManifest =
        serde_json::from_str(body).map_err(|source| Error::UpdateManifest {
            url: source_url.to_string(),
            source,
        })?;
    if manifest.version.trim().is_empty() {
        return Err(Error::UpdateManifestInvalid(
            "champ « version » vide".to_string(),
        ));
    }
    parse_version(&manifest.version)?;
    let http = manifest.url.starts_with("http://") || manifest.url.starts_with("https://");
    if !http {
        return Err(Error::UpdateManifestInvalid(format!(
            "URL d'archive invalide « {} » (http:// ou https:// attendu)",
            manifest.url
        )));
    }
    if !is_sha256_hex(&manifest.sha256) {
        return Err(Error::UpdateManifestInvalid(
            "champ « sha256 » invalide : 64 caractères hexadécimaux attendus".to_string(),
        ));
    }
    if manifest.size == Some(0) {
        return Err(Error::UpdateManifestInvalid(
            "champ « size » nul".to_string(),
        ));
    }
    Ok(manifest)
}

/// Version distante validée, prête à être appliquée.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateInfo {
    /// Manifeste distant validé.
    pub manifest: UpdateManifest,
    /// Version analysée du manifeste.
    pub version: Version,
}

impl UpdateInfo {
    /// Version annoncée, telle qu'écrite dans le manifeste.
    pub fn version_string(&self) -> &str {
        &self.manifest.version
    }
}

/// Télécharge et valide le manifeste, sans comparaison de version.
pub async fn fetch_update(manifest_url: &str) -> Result<UpdateInfo> {
    let downloader = Downloader::new(2, Arc::new(NoProgress))?;
    fetch_update_with(&downloader, manifest_url).await
}

/// Variante de [`fetch_update`] réutilisant un client existant.
pub async fn fetch_update_with(downloader: &Downloader, manifest_url: &str) -> Result<UpdateInfo> {
    let body = downloader.fetch_text(manifest_url).await?;
    let manifest = parse_manifest(&body, manifest_url)?;
    let version = parse_version(&manifest.version)?;
    Ok(UpdateInfo { manifest, version })
}

/// Vérifie s'il existe une version plus récente que `current_version`.
///
/// Renvoie `Ok(None)` si le manifeste annonce une version égale ou plus
/// ancienne, `Ok(Some(info))` sinon. Les erreurs réseau, JSON ou de schéma
/// sont remontées explicitement (l'appelant décide quoi en faire).
pub async fn check_for_update(
    current_version: &str,
    manifest_url: &str,
) -> Result<Option<UpdateInfo>> {
    let info = fetch_update(manifest_url).await?;
    let current = parse_version(current_version)?;
    Ok((info.version > current).then_some(info))
}

/// Mode de vérification d'une mise à jour.
///
/// Le mode ne change pas la façon de télécharger ni de valider le manifeste :
/// il décide seulement de la restitution des erreurs au démarrage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateMode {
    /// Vérification automatique au démarrage : silencieuse et non bloquante.
    /// Une panne réseau, un manifeste absent ou invalide ne produit aucune
    /// alerte et le launcher démarre normalement.
    Silent,
    /// Vérification demandée par l'utilisateur : le détail de l'erreur est
    /// conservé pour l'affichage.
    Manual,
}

/// Résultat d'une vérification au démarrage, sans erreur fatale.
#[derive(Debug)]
pub enum StartupCheck {
    /// Une version strictement plus récente est disponible.
    Available(UpdateInfo),
    /// Le launcher est déjà à jour (ou le manifeste annonce une version plus
    /// ancienne).
    UpToDate,
    /// Vérification silencieuse impossible (hors-ligne, serveur indisponible
    /// ou manifeste invalide) : aucun message à afficher.
    Unavailable,
    /// Mode manuel : l'appareil semble hors-ligne ou le serveur est injoignable.
    Offline(String),
    /// Mode manuel : le manifeste ou la réponse est invalide.
    Failed(String),
}

impl StartupCheck {
    /// Manifeste validé si une mise à jour est disponible.
    pub fn update(&self) -> Option<&UpdateInfo> {
        match self {
            StartupCheck::Available(info) => Some(info),
            _ => None,
        }
    }

    /// `true` si une version plus récente est disponible.
    pub fn is_update_available(&self) -> bool {
        matches!(self, StartupCheck::Available(_))
    }
}

impl UpdateMode {
    /// Vérifie `manifest_url` selon ce mode.
    ///
    /// Ne renvoie jamais d'erreur : le mode silencieux transforme les échecs en
    /// [`StartupCheck::Unavailable`], le mode manuel les classe en
    /// [`StartupCheck::Offline`] (réseau) ou [`StartupCheck::Failed`]
    /// (manifeste/réponse).
    pub async fn check(self, current_version: &str, manifest_url: &str) -> StartupCheck {
        match check_for_update(current_version, manifest_url).await {
            Ok(Some(info)) => StartupCheck::Available(info),
            Ok(None) => StartupCheck::UpToDate,
            Err(error) => match self {
                UpdateMode::Silent => StartupCheck::Unavailable,
                UpdateMode::Manual if error.is_offline() => {
                    StartupCheck::Offline(error.to_string())
                }
                UpdateMode::Manual => StartupCheck::Failed(error.to_string()),
            },
        }
    }

    /// Vérifie l'URL par défaut ([`manifest_url`]) selon ce mode.
    pub async fn check_on_startup(self, current_version: &str) -> StartupCheck {
        let url = manifest_url().unwrap_or_else(|| DEFAULT_MANIFEST_URL.to_string());
        self.check(current_version, &url).await
    }
}

// ---------------------------------------------------------------------------
// SHA-256
// ---------------------------------------------------------------------------

/// Calcule le SHA-256 d'un tampon (hexadécimal minuscule).
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

/// Calcule le SHA-256 d'un fichier en streaming (hexadécimal minuscule).
pub async fn sha256_file(path: &Path) -> Result<String> {
    use tokio::io::AsyncReadExt;
    let mut file = tokio::fs::File::open(path)
        .await
        .map_err(|e| Error::io(path, e))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; HASH_BUFFER];
    loop {
        let read = file
            .read(&mut buffer)
            .await
            .map_err(|e| Error::io(path, e))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// Vérifie qu'un fichier a bien le SHA-256 attendu.
pub async fn verify_sha256(path: &Path, expected: &str) -> Result<bool> {
    Ok(sha256_file(path)
        .await?
        .eq_ignore_ascii_case(expected.trim()))
}

// ---------------------------------------------------------------------------
// Application
// ---------------------------------------------------------------------------

/// Vérifie que `dir` peut recevoir une mise à jour, et le refuse sinon.
///
/// La mise à jour remplace les fichiers « au dossier de l'exécutable » : c'est
/// impossible sur une **installation système** (paquet `.deb` installé dans
/// `/opt/minecraft-rust`, Flatpak, AppImage), où le dossier appartient à root
/// ou est monté en lecture seule. Le refus intervient **avant tout
/// téléchargement** et renvoie explicitement vers le gestionnaire de paquets.
///
/// Le test est concret (création puis suppression d'un fichier sonde) : il
/// reflète réellement la capacité à écrire, contrairement à une simple lecture
/// des bits de permission (un root pourrait écrire dans un dossier 0555).
pub fn ensure_install_dir_writable(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir).map_err(|e| Error::io(dir, e))?;
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let probe = dir.join(format!(".mcrs-write-test-{}-{nanos}", std::process::id()));
    match std::fs::File::create(&probe) {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            Ok(())
        }
        // Permission refusée, système de fichiers en lecture seule, etc. : le
        // message reste le même, la cause système est jointe.
        Err(source) => Err(Error::msg(format!(
            "le dossier d'installation {} n'est pas inscriptible ({source}) : la mise à \
             jour automatique du launcher n'est pas possible sur une installation \
             système (paquet .deb dans /opt/minecraft-rust, Flatpak, AppImage). Mettez à \
             jour avec le gestionnaire de paquets (par exemple `sudo apt install \
             ./minecraft-rust_<version>_<arch>.deb`), ou ciblez un dossier utilisateur \
             inscriptible avec `launcher update apply --dest <dossier>`.",
            dir.display()
        ))),
    }
}

/// Applique une mise à jour dans `dest` sans progression.
pub async fn apply_update(info: &UpdateInfo, dest: &Path) -> Result<()> {
    apply_update_with_progress(info, dest, Arc::new(NoProgress)).await
}

/// Applique une mise à jour dans `dest` en rapportant la progression.
///
/// L'archive est téléchargée dans un sous-dossier temporaire de `dest`, son
/// SHA-256 est vérifié, elle est extraite puis ses fichiers remplacent ceux
/// de `dest`. Le dossier temporaire est supprimé dans tous les cas.
///
/// Si `dest` n'est pas inscriptible (installation système), l'erreur de
/// [`ensure_install_dir_writable`] est renvoyée **avant tout téléchargement**.
pub async fn apply_update_with_progress(
    info: &UpdateInfo,
    dest: &Path,
    progress: Arc<dyn Progress>,
) -> Result<()> {
    ensure_install_dir_writable(dest)?;
    let staging = StagingDir::create(dest)?;
    let archive = staging.path().join("update.zip");

    // 1. Téléchargement (taille contrôlée par le Downloader si connue).
    let downloader = Downloader::new(4, progress)?;
    let task = DownloadTask::new(info.manifest.url.clone(), &archive)
        .with_integrity(None, info.manifest.size)
        .with_label("archive de mise à jour");
    downloader.download_batch(vec![task], true).await?;

    // 2. Vérification SHA-256 : rien n'est extrait tant qu'elle échoue.
    let actual = sha256_file(&archive).await?;
    if !actual.eq_ignore_ascii_case(&info.manifest.sha256) {
        return Err(Error::Sha256Mismatch {
            path: archive,
            expected: info.manifest.sha256.clone(),
            actual,
            url: info.manifest.url.clone(),
        });
    }

    // 3. Extraction dans le dossier temporaire (intégrité ZIP + chemins sûrs).
    let extract_dir = staging.path().join("extract");
    let archive_for_extract = archive.clone();
    let extract_target = extract_dir.clone();
    let extracted =
        tokio::task::spawn_blocking(move || extract_zip(&archive_for_extract, &extract_target))
            .await
            .map_err(|e| Error::msg(format!("extraction interrompue : {e}")))??;
    if extracted == 0 {
        return Err(Error::UpdateArchive {
            path: archive,
            reason: "aucun fichier dans l'archive".to_string(),
        });
    }

    // 4. Remplacement des fichiers de l'installation.
    let dest_target = dest.to_path_buf();
    tokio::task::spawn_blocking(move || install_tree(&extract_dir, &dest_target))
        .await
        .map_err(|e| Error::msg(format!("installation interrompue : {e}")))??;
    Ok(())
}

/// Applique une mise à jour puis relance le launcher nouvellement installé.
///
/// Renvoie le PID du processus relancé. Sous Windows, le remplacement de
/// l'exécutable en cours est impossible (fichier verrouillé) : l'erreur
/// explicite de [`apply_update`] est remontée avant toute tentative de
/// relance.
pub async fn apply_update_and_relaunch(info: &UpdateInfo, dest: &Path) -> Result<u32> {
    apply_update(info, dest).await?;
    relaunch_launcher_from(dest)
}

/// Variante de [`apply_update_and_relaunch`] avec progression de
/// téléchargement.
pub async fn apply_update_and_relaunch_with_progress(
    info: &UpdateInfo,
    dest: &Path,
    progress: Arc<dyn Progress>,
) -> Result<u32> {
    apply_update_with_progress(info, dest, progress).await?;
    relaunch_launcher_from(dest)
}

/// Chemin du binaire d'interface à relancer dans `dest`, s'il existe.
///
/// Préfère `launcher-ui` (interface graphique) puis `launcher` (CLI), avec
/// l'extension `.exe` sous Windows.
pub fn launcher_executable_in(dest: &Path) -> Option<PathBuf> {
    let suffix = if cfg!(windows) { ".exe" } else { "" };
    for name in ["launcher-ui", "launcher"] {
        let candidate = dest.join(format!("{name}{suffix}"));
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Relance le launcher présent dans `dest` après une mise à jour.
///
/// Si `dest` ne contient aucun binaire connu, relance l'exécutable courant
/// (utile quand la mise à jour cible un autre dossier). Le nouveau processus
/// reçoit les mêmes arguments que le processus courant et est détaché
/// (stdio coupé sous Unix, `DETACHED_PROCESS` sous Windows). L'appelant doit
/// quitter le processus courant pour libérer l'ancien binaire.
pub fn relaunch_launcher_from(dest: &Path) -> Result<u32> {
    let executable = match launcher_executable_in(dest) {
        Some(path) => path,
        None => std::env::current_exe().map_err(|e| Error::io(dest, e))?,
    };
    let args = std::env::args_os().skip(1).collect::<Vec<OsString>>();
    spawn_launcher(&executable, &args)
}

/// Relance l'exécutable courant avec ses arguments.
pub fn relaunch_launcher() -> Result<u32> {
    let executable = std::env::current_exe().map_err(|e| Error::io(".", e))?;
    let args = std::env::args_os().skip(1).collect::<Vec<OsString>>();
    spawn_launcher(&executable, &args)
}

/// Lance `executable` en arrière-plan et renvoie son PID.
///
/// Aucun shell n'est impliqué : les arguments sont transmis tels quels.
pub fn spawn_launcher(executable: &Path, args: &[OsString]) -> Result<u32> {
    let mut command = Command::new(executable);
    command.args(args);

    #[cfg(unix)]
    {
        use std::process::Stdio;
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Détache le processus du launcher courant pour qu'il survive à sa
        // fermeture. Le remplacement d'un exe verrouillé reste traité plus
        // haut par `replace_file`.
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }

    let child = command.spawn().map_err(|source| Error::LauncherSpawn {
        executable: executable.to_path_buf(),
        source,
    })?;
    Ok(child.id())
}

/// Dossier de travail temporaire, supprimé à la destruction.
struct StagingDir {
    path: PathBuf,
}

impl StagingDir {
    fn create(dest: &Path) -> Result<Self> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let path = dest.join(format!(".mcrs-update-{}-{nanos}", std::process::id()));
        if path.exists() {
            std::fs::remove_dir_all(&path).map_err(|e| Error::io(&path, e))?;
        }
        std::fs::create_dir_all(&path).map_err(|e| Error::io(&path, e))?;
        Ok(Self { path })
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

/// Extrait une archive ZIP dans `dest`.
///
/// Renvoie le nombre de fichiers extraits. Les entrées dont le nom sortirait
/// de `dest` (`..`, chemin absolu) sont ignorées, comme pour les natives.
fn extract_zip(zip_path: &Path, dest: &Path) -> Result<usize> {
    let file = std::fs::File::open(zip_path).map_err(|e| Error::io(zip_path, e))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|source| Error::Zip {
        path: zip_path.to_path_buf(),
        source,
    })?;
    std::fs::create_dir_all(dest).map_err(|e| Error::io(dest, e))?;

    let mut count = 0usize;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|source| Error::Zip {
            path: zip_path.to_path_buf(),
            source,
        })?;
        if entry.is_dir() {
            continue;
        }
        let Some(relative) = entry.enclosed_name() else {
            // Entrée hors du dossier (chemin absolu ou `..`) : ignorée.
            continue;
        };
        let out_path = dest.join(&relative);
        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| Error::io(parent, e))?;
        }
        let mut out = std::fs::File::create(&out_path).map_err(|e| Error::io(&out_path, e))?;
        io::copy(&mut entry, &mut out).map_err(|e| Error::io(&out_path, e))?;
        drop(out);
        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&out_path, std::fs::Permissions::from_mode(mode & 0o7777))
                .map_err(|e| Error::io(&out_path, e))?;
        }
        count += 1;
    }
    Ok(count)
}

/// Copie l'arborescence extraite vers le dossier d'installation.
fn install_tree(extract_dir: &Path, dest: &Path) -> Result<()> {
    let root = match single_root(extract_dir)? {
        Some(root) => root,
        None => extract_dir.to_path_buf(),
    };
    copy_tree(&root, &root, dest)
}

/// Si `extract_dir` ne contient qu'un seul dossier (archive « portable »),
/// renvoie ce dossier pour que son contenu aille à la racine de `dest`.
fn single_root(dir: &Path) -> Result<Option<PathBuf>> {
    let entries = std::fs::read_dir(dir)
        .map_err(|e| Error::io(dir, e))?
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|e| Error::io(dir, e))?;
    if entries.len() == 1 {
        let only = &entries[0];
        let file_type = only.file_type().map_err(|e| Error::io(only.path(), e))?;
        if file_type.is_dir() {
            return Ok(Some(only.path()));
        }
    }
    Ok(None)
}

fn copy_tree(root: &Path, dir: &Path, dest: &Path) -> Result<()> {
    let entries = std::fs::read_dir(dir).map_err(|e| Error::io(dir, e))?;
    for entry in entries {
        let entry = entry.map_err(|e| Error::io(dir, e))?;
        let path = entry.path();
        let relative = path
            .strip_prefix(root)
            .map_err(|e| Error::msg(format!("chemin relatif impossible : {e}")))?;
        let target = dest.join(relative);
        let file_type = entry.file_type().map_err(|e| Error::io(&path, e))?;
        if file_type.is_dir() {
            std::fs::create_dir_all(&target).map_err(|e| Error::io(&target, e))?;
            copy_tree(root, &path, dest)?;
        } else if file_type.is_file() {
            replace_file(&path, &target)?;
        }
        // Les liens symboliques sont ignorés : jamais d'écriture hors de dest.
    }
    Ok(())
}

/// Remplace `dst` par `src` via un fichier voisin renommé.
///
/// Le renommage est atomique et remplace un binaire en cours d'exécution sous
/// Unix. Sous Windows, un fichier verrouillé provoque une erreur explicite.
fn replace_file(src: &Path, dst: &Path) -> Result<()> {
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent).map_err(|e| Error::io(parent, e))?;
    }
    let sidecar = sidecar_path(dst);
    std::fs::copy(src, &sidecar).map_err(|e| Error::io(&sidecar, e))?;
    apply_permissions(src, &sidecar)?;

    if let Err(first) = std::fs::rename(&sidecar, dst) {
        if cfg!(windows) {
            // Windows : `rename` refuse d'écraser un fichier existant.
            let _ = std::fs::remove_file(dst);
            if let Err(second) = std::fs::rename(&sidecar, dst) {
                let _ = std::fs::remove_file(&sidecar);
                return Err(Error::msg(format!(
                    "remplacement de {} impossible ({first} / {second}) : fermez le launcher \
                     (un exécutable en cours ne peut pas être remplacé sous Windows) puis \
                     relancez la mise à jour",
                    dst.display()
                )));
            }
        } else {
            let _ = std::fs::remove_file(&sidecar);
            return Err(Error::io(dst, first));
        }
    }
    Ok(())
}

/// Fichier voisin utilisé pour un remplacement atomique (`<nom>.mcrs-new`).
fn sidecar_path(dst: &Path) -> PathBuf {
    let mut name = dst
        .file_name()
        .map(|name| name.to_os_string())
        .unwrap_or_else(|| std::ffi::OsString::from("mcrs-update"));
    name.push(".mcrs-new");
    match dst.parent() {
        Some(parent) => parent.join(name),
        None => PathBuf::from(name),
    }
}

/// Applique les permissions de `src` à `dst` (bit exécutable forcé pour les
/// binaires connus). Sans effet hors Unix.
#[cfg(unix)]
fn apply_permissions(src: &Path, dst: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let metadata = std::fs::metadata(src).map_err(|e| Error::io(src, e))?;
    let mut mode = metadata.permissions().mode() & 0o7777;
    if is_executable_name(dst) {
        mode |= 0o755;
    }
    std::fs::set_permissions(dst, std::fs::Permissions::from_mode(mode))
        .map_err(|e| Error::io(dst, e))
}

/// Variante sans effet pour les plateformes non Unix.
#[cfg(not(unix))]
fn apply_permissions(_src: &Path, _dst: &Path) -> Result<()> {
    Ok(())
}

/// `true` si le nom de fichier fait partie des binaires connus.
fn is_executable_name(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| EXECUTABLE_NAMES.contains(&name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordre_des_versions() {
        assert!(is_newer("1.0.0", "1.0.1").unwrap());
        assert!(is_newer("1.0.1", "1.1.0").unwrap());
        assert!(is_newer("0.1.0", "1.0.0").unwrap());
        assert!(!is_newer("1.0.0", "1.0.0").unwrap());
        assert!(!is_newer("1.0.1", "1.0.0").unwrap());
        assert!(!is_newer("1.1.0", "1.0.9").unwrap());
        assert!(is_newer("v1.0.0", "v1.0.1").unwrap());
        assert!(!is_newer("v1.2.0", "1.2.0").unwrap());
    }

    #[test]
    fn normalisation_des_versions() {
        assert_eq!(parse_version("v1.2").unwrap().to_string(), "1.2.0");
        assert_eq!(parse_version("1").unwrap().to_string(), "1.0.0");
        assert_eq!(parse_version(" 2.3.4 ").unwrap().to_string(), "2.3.4");
        assert_eq!(
            parse_version("1.0.0+build.7").unwrap().to_string(),
            "1.0.0"
        );
        // Une pré-version est antérieure à la version finale.
        assert!(is_newer("1.0.0-rc.1", "1.0.0").unwrap());
        assert!(!is_newer("1.0.0", "1.0.0-rc.1").unwrap());
        assert!(is_newer("1.0.0-alpha", "1.0.0-beta").unwrap());
        assert!(is_newer("1.0.0-alpha.1", "1.0.0-alpha.2").unwrap());
        assert!(is_newer("1.0.0-alpha", "1.0.0-alpha.1").unwrap());
    }

    #[test]
    fn versions_invalides_rejetees() {
        for bad in ["", "abc", "1..2", "1.2.3.4", "1.x", "v", "-1.0", "1.0.0-"] {
            assert!(parse_version(bad).is_err(), "« {bad} » devrait être refusé");
        }
    }

    #[test]
    fn manifeste_valide() {
        let manifest = parse_manifest(
            r#"{
                "version": "0.2.0",
                "date": "2026-10-13",
                "notes": "correctifs",
                "url": "https://exemple/mcrs.zip",
                "sha256": "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
                "size": 42
            }"#,
            "https://exemple/latest.json",
        )
        .unwrap();
        assert_eq!(manifest.version, "0.2.0");
        assert_eq!(manifest.size, Some(42));
        assert!(is_sha256_hex(&manifest.sha256));
        assert_eq!(manifest.notes.as_deref(), Some("correctifs"));
    }

    #[test]
    fn manifeste_incomplet_ou_invalide() {
        let cases = [
            r#"{"version":"0.2.0","url":"https://exemple/a.zip"}"#, // sha256 manquant
            r#"{"version":"0.2.0","sha256":"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"}"#, // url manquante
            r#"{"url":"https://exemple/a.zip","sha256":"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"}"#, // version manquante
            r#"{"version":"pas-une-version","url":"https://exemple/a.zip","sha256":"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"}"#,
            r#"{"version":"1.0.0","url":"ftp://exemple/a.zip","sha256":"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"}"#,
            r#"{"version":"1.0.0","url":"https://exemple/a.zip","sha256":"trop-court"}"#,
            "pas du json",
        ];
        for body in cases {
            assert!(
                parse_manifest(body, "https://exemple/latest.json").is_err(),
                "manifeste accepté à tort : {body}"
            );
        }
    }

    #[test]
    fn url_par_defaut_github() {
        assert_eq!(
            DEFAULT_MANIFEST_URL,
            "https://github.com/unstasium/Minecraft_Rust/releases/latest/download/latest.json"
        );
        assert_eq!(
            resolve_manifest_url(None, None),
            DEFAULT_MANIFEST_URL.to_string()
        );
        assert_eq!(
            resolve_manifest_url(Some(""), Some("  ")),
            DEFAULT_MANIFEST_URL.to_string()
        );
        assert_eq!(
            resolve_manifest_url(Some("https://compile/latest.json"), None),
            "https://compile/latest.json"
        );
        assert_eq!(
            resolve_manifest_url(
                Some("https://compile/latest.json"),
                Some("https://runtime/latest.json")
            ),
            "https://compile/latest.json",
            "la surcharge de compilation est prioritaire"
        );
        assert_eq!(
            resolve_manifest_url(None, Some("https://runtime/latest.json")),
            "https://runtime/latest.json"
        );
        // `manifest_url()` retourne toujours une URL (Option conservé pour
        // compatibilité avec les appelants existants).
        assert!(manifest_url().is_some());
    }

    #[test]
    fn manifeste_de_release_github() {
        // Forme exacte produite par le workflow : asset versionné + SHA-256.
        let body = r#"{
            "version": "0.2.0",
            "date": "2026-11-06",
            "notes": "Launcher : auto-update GitHub.",
            "url": "https://github.com/unstasium/Minecraft_Rust/releases/download/launcher-v0.2.0/mcrs-launcher-0.2.0-linux-x86_64.zip",
            "sha256": "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            "size": 42
        }"#;
        let manifest = parse_manifest(body, DEFAULT_MANIFEST_URL).unwrap();
        assert_eq!(manifest.version, "0.2.0");
        assert!(manifest.url.ends_with(".zip"));
        assert_eq!(manifest.size, Some(42));
        assert_eq!(
            parse_version(&manifest.version).unwrap().to_string(),
            "0.2.0"
        );
    }

    #[test]
    fn choix_du_binaire_a_relancer() {
        let dir = tempfile::tempdir().unwrap();
        assert!(launcher_executable_in(dir.path()).is_none());

        std::fs::write(dir.path().join("launcher"), b"cli").unwrap();
        assert_eq!(
            launcher_executable_in(dir.path()),
            Some(dir.path().join("launcher"))
        );

        // L'interface graphique est prioritaire sur la CLI.
        std::fs::write(dir.path().join("launcher-ui"), b"ui").unwrap();
        assert_eq!(
            launcher_executable_in(dir.path()),
            Some(dir.path().join("launcher-ui"))
        );
    }

    #[test]
    fn empreinte_sha256_connue() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert!(is_sha256_hex(&sha256_hex(b"")));
        assert!(!is_sha256_hex("abc"));
    }

    #[test]
    fn noms_executables() {
        assert!(is_executable_name(Path::new("/tmp/launcher-ui")));
        assert!(is_executable_name(Path::new("run.sh")));
        assert!(is_executable_name(Path::new("/opt/minecraft-rust/mcrs-java")));
        assert!(!is_executable_name(Path::new("README.txt")));
        assert!(!is_executable_name(Path::new("/tmp/launcher-ui.exe")));
    }

    #[test]
    fn dossier_inscriptible_accepte_et_sonde_nettoyee() {
        let dir = tempfile::tempdir().unwrap();
        assert!(ensure_install_dir_writable(dir.path()).is_ok());
        let leftovers = std::fs::read_dir(dir.path()).unwrap().count();
        assert_eq!(leftovers, 0, "le fichier sonde doit être retiré");
    }

    #[cfg(unix)]
    #[test]
    fn refus_d_installation_systeme_en_lecture_seule() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let locked = dir.path().join("opt");
        std::fs::create_dir(&locked).unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).unwrap();
        let result = ensure_install_dir_writable(&locked);
        // root (ou un système de fichiers particulier) n'applique pas les
        // permissions : le test n'a de sens que pour un utilisateur normal.
        if result.is_ok() {
            return;
        }
        let message = result.unwrap_err().to_string();
        assert!(
            message.contains("inscriptible"),
            "message inattendu : {message}"
        );
        assert!(
            message.contains("gestionnaire de paquets"),
            "message inattendu : {message}"
        );
        assert!(
            message.contains("update apply --dest"),
            "message inattendu : {message}"
        );
    }

    #[test]
    fn fichier_voisin() {
        assert_eq!(
            sidecar_path(Path::new("/a/b/launcher")),
            PathBuf::from("/a/b/launcher.mcrs-new")
        );
    }
}
