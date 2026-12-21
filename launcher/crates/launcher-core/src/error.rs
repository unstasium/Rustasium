//! Erreurs du launcher.
//!
//! Toutes les erreurs sont « actionnables » : elles contiennent l'URL
//! concernée et, pour les hashes, la valeur attendue et la valeur obtenue.

use std::path::PathBuf;

/// Erreur du launcher.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Erreur réseau ou HTTP. Contient toujours l'URL pour diagnostic.
    #[error("erreur réseau sur {url} : {source}")]
    Http {
        /// URL appelée.
        url: String,
        /// Erreur sous-jacente de reqwest.
        #[source]
        source: reqwest::Error,
    },

    /// Le serveur a répondu avec un statut HTTP non-2xx.
    #[error("le serveur a répondu {status} pour {url}")]
    HttpStatus {
        /// URL appelée.
        url: String,
        /// Statut HTTP renvoyé.
        status: reqwest::StatusCode,
    },

    /// Le hash SHA-1 d'un fichier ne correspond pas à celui attendu.
    #[error(
        "hash SHA-1 invalide pour {path} : attendu {expected}, obtenu {actual} (source : {url})"
    )]
    HashMismatch {
        /// Fichier concerné.
        path: PathBuf,
        /// Hash attendu (SHA-1 hexadécimal minuscule).
        expected: String,
        /// Hash réellement calculé.
        actual: String,
        /// URL d'origine du fichier.
        url: String,
    },

    /// La taille d'un fichier téléchargé ne correspond pas.
    #[error("taille invalide pour {path} : attendu {expected} octets, obtenu {actual}")]
    SizeMismatch {
        /// Fichier concerné.
        path: PathBuf,
        /// Taille attendue.
        expected: u64,
        /// Taille obtenue.
        actual: u64,
    },

    /// JSON illisible ou schéma inattendu.
    #[error("JSON invalide dans {path} : {source}")]
    Json {
        /// Fichier concerné.
        path: PathBuf,
        /// Erreur serde sous-jacente.
        #[source]
        source: serde_json::Error,
    },

    /// Erreur d'entrée/sortie disque.
    #[error("erreur disque sur {path} : {source}")]
    Io {
        /// Fichier ou dossier concerné.
        path: PathBuf,
        /// Erreur système sous-jacente.
        #[source]
        source: std::io::Error,
    },

    /// Version inconnue dans le manifeste Mojang.
    #[error("version inconnue : « {0} » n'existe pas dans le manifeste Mojang")]
    UnknownVersion(String),

    /// La chaîne `inheritsFrom` est incohérente (cycle ou parent manquant).
    #[error("résolution de la chaîne d'héritage impossible : {0}")]
    Inheritance(String),

    /// Un champ obligatoire manque dans un JSON de version.
    #[error("champ obligatoire manquant dans le JSON de la version « {version} » : {field}")]
    MissingField {
        /// Version concernée.
        version: String,
        /// Nom du champ manquant.
        field: &'static str,
    },

    /// Nom d'utilisateur hors ligne invalide.
    #[error("pseudo hors ligne invalide « {0} » : 3 à 16 caractères [A-Za-z0-9_]")]
    InvalidUsername(String),

    /// Archive ZIP corrompue.
    #[error("archive ZIP illisible {path} : {source}")]
    Zip {
        /// Archive concernée.
        path: PathBuf,
        /// Erreur zip sous-jacente.
        #[source]
        source: zip::result::ZipError,
    },

    /// Le hash SHA-256 d'une archive ne correspond pas à celui du manifeste.
    #[error("hash SHA-256 invalide pour {path} : attendu {expected}, obtenu {actual} (source : {url})")]
    Sha256Mismatch {
        /// Archive concernée.
        path: PathBuf,
        /// Hash attendu (SHA-256 hexadécimal minuscule).
        expected: String,
        /// Hash réellement calculé.
        actual: String,
        /// URL d'origine de l'archive.
        url: String,
    },

    /// Manifeste de mise à jour illisible (JSON invalide ou champ manquant).
    #[error("manifeste de mise à jour illisible ({url}) : {source}")]
    UpdateManifest {
        /// URL du manifeste.
        url: String,
        /// Erreur serde sous-jacente.
        #[source]
        source: serde_json::Error,
    },

    /// Manifeste de mise à jour cohérent au niveau JSON mais invalide.
    #[error("manifeste de mise à jour invalide : {0}")]
    UpdateManifestInvalid(String),

    /// Version illisible ou mal formée.
    #[error("version invalide « {version} » : {reason}")]
    InvalidVersion {
        /// Version refusée.
        version: String,
        /// Raison du refus.
        reason: String,
    },

    /// Archive de mise à jour inutilisable (vide, non-ZIP…).
    #[error("archive de mise à jour inutilisable ({path}) : {reason}")]
    UpdateArchive {
        /// Archive concernée.
        path: PathBuf,
        /// Raison du refus.
        reason: String,
    },

    /// Le launcher n'a pas pu être relancé après une mise à jour.
    #[error("impossible de relancer le launcher {executable} : {source}")]
    LauncherSpawn {
        /// Exécutable tenté.
        executable: PathBuf,
        /// Erreur système sous-jacente.
        #[source]
        source: std::io::Error,
    },

    /// Échec du lancement de Java.
    #[error("impossible de lancer Java « {java} » : {source} (installez un JRE 17+ ou configurez le chemin Java dans les réglages)")]
    JavaSpawn {
        /// Chemin de Java tenté.
        java: PathBuf,
        /// Erreur système sous-jacente.
        #[source]
        source: std::io::Error,
    },

    /// Échec du lancement du moteur Rust.
    #[error("impossible de lancer le moteur Rust « {engine} » : {source} (compilez `cargo build --release --bin minecraft_rs` ou définissez MCRS_ENGINE_BIN)")]
    EngineSpawn {
        /// Chemin du moteur tenté.
        engine: PathBuf,
        /// Erreur système sous-jacente.
        #[source]
        source: std::io::Error,
    },

    /// Le jeu s'est terminé avec un code de sortie non nul (crash probable).
    #[error("le jeu s'est terminé avec le code {0} — consultez game/logs/latest.log")]
    GameCrashed(i32),

    /// Erreur générique avec contexte.
    #[error("{0}")]
    Message(String),
}

impl Error {
    /// `true` si l'erreur traduit un problème réseau probable (hors-ligne,
    /// délai dépassé, serveur 5xx), par opposition à un manifeste invalide.
    pub fn is_offline(&self) -> bool {
        match self {
            Error::Http { source, .. } => {
                source.is_connect() || source.is_timeout() || source.is_request()
            }
            Error::HttpStatus { status, .. } => status.is_server_error(),
            _ => false,
        }
    }

    /// Construit une erreur d'E/S en annotant le chemin.
    pub(crate) fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Error::Io {
            path: path.into(),
            source,
        }
    }

    /// Construit une erreur de message simple.
    pub(crate) fn msg(message: impl Into<String>) -> Self {
        Error::Message(message.into())
    }
}

/// Alias de résultat du launcher.
pub type Result<T> = std::result::Result<T, Error>;
