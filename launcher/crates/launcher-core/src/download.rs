//! Téléchargements : vérification SHA-1, écriture atomique, reprise et
//! parallélisme borné.
//!
//! Chaque fichier est d'abord écrit dans `<dest>.tmp`, vérifié (SHA-1 et
//! taille) puis renommé atomiquement vers sa destination. Si un `.tmp`
//! partiel existe, la requête reprend avec `Range` quand le serveur le
//! supporte.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use sha1::{Digest, Sha1};
use tokio::io::AsyncWriteExt;

use crate::error::{Error, Result};

/// Nombre de téléchargements simultanés par défaut.
pub const DEFAULT_CONCURRENCY: usize = 16;

/// Taille des buffers de lecture pour le hachage.
const HASH_BUFFER: usize = 64 * 1024;

/// Un fichier à télécharger et vérifier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadTask {
    /// URL source.
    pub url: String,
    /// Chemin de destination final.
    pub dest: PathBuf,
    /// SHA-1 attendu (hexadécimal minuscule), si connu.
    pub sha1: Option<String>,
    /// Taille attendue, si connue.
    pub size: Option<u64>,
    /// Libellé lisible pour la progression.
    pub label: String,
}

impl DownloadTask {
    /// Construit une tâche depuis une URL et une destination.
    pub fn new(url: impl Into<String>, dest: impl Into<PathBuf>) -> Self {
        let url = url.into();
        let dest = dest.into();
        Self {
            label: dest
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| url.clone()),
            url,
            dest,
            sha1: None,
            size: None,
        }
    }

    /// Ajoute les informations d'intégrité.
    pub fn with_integrity(mut self, sha1: Option<String>, size: Option<u64>) -> Self {
        self.sha1 = sha1;
        self.size = size;
        self
    }

    /// Remplace le libellé de progression.
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }
}

/// Résultat du traitement d'un fichier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadOutcome {
    /// Fichier déjà présent et valide : aucun téléchargement.
    AlreadyPresent,
    /// Téléchargé intégralement.
    Downloaded,
    /// Repris après une interruption.
    Resumed,
    /// Présent mais corrompu : réparé.
    Repaired,
}

impl DownloadOutcome {
    /// `true` si des octets ont été téléchargés.
    pub fn transferred(self) -> bool {
        !matches!(self, DownloadOutcome::AlreadyPresent)
    }
}

/// Bilan d'un lot de téléchargements.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DownloadReport {
    /// Fichiers traités au total.
    pub files_total: u64,
    /// Fichiers déjà valides.
    pub files_skipped: u64,
    /// Fichiers téléchargés ou réparés.
    pub files_downloaded: u64,
    /// Octets réellement téléchargés.
    pub bytes_downloaded: u64,
}

/// Callback de progression, indépendant de toute UI.
pub trait Progress: Send + Sync {
    /// Début d'un lot.
    fn start(&self, _files_total: usize, _bytes_expected: u64) {}
    /// Un fichier va être traité.
    fn file_started(&self, _label: &str) {}
    /// Un fichier est terminé.
    fn file_done(&self, _label: &str, _bytes: u64, _outcome: DownloadOutcome) {}
    /// Un fichier a échoué.
    fn file_failed(&self, _label: &str, _error: &str) {}
    /// Message informatif.
    fn message(&self, _message: &str) {}
    /// Fin du lot.
    fn finish(&self) {}
}

/// Progression silencieuse.
pub struct NoProgress;

impl Progress for NoProgress {}

/// Client de téléchargement partagé.
#[derive(Clone)]
pub struct Downloader {
    client: reqwest::Client,
    concurrency: usize,
    progress: Arc<dyn Progress>,
}

impl Downloader {
    /// Crée un client avec le parallélisme et la progression donnés.
    pub fn new(concurrency: usize, progress: Arc<dyn Progress>) -> Result<Self> {
        let client = crate::proxy::apply(
            reqwest::Client::builder()
                .user_agent(concat!(
                    "mcrs-launcher/",
                    env!("CARGO_PKG_VERSION"),
                    " (+https://piston-meta.mojang.com)"
                ))
                .timeout(Duration::from_secs(300))
                .connect_timeout(Duration::from_secs(30)),
        )
        .build()
        .map_err(|source| Error::Http {
            url: "client HTTP".into(),
            source,
        })?;
        Ok(Self {
            client,
            concurrency: concurrency.max(1),
            progress,
        })
    }

    /// Client avec parallélisme par défaut et progression silencieuse.
    pub fn silent() -> Result<Self> {
        Self::new(DEFAULT_CONCURRENCY, Arc::new(NoProgress))
    }

    /// Récupère le corps d'une URL en mémoire (JSON, petits fichiers).
    pub async fn fetch_bytes(&self, url: &str) -> Result<Vec<u8>> {
        let response = self
            .client
            .get(url)
            .send()
            .await
            .map_err(|source| Error::Http {
                url: url.to_string(),
                source,
            })?;
        if !response.status().is_success() {
            return Err(Error::HttpStatus {
                url: url.to_string(),
                status: response.status(),
            });
        }
        let bytes = response.bytes().await.map_err(|source| Error::Http {
            url: url.to_string(),
            source,
        })?;
        Ok(bytes.to_vec())
    }

    /// Récupère une URL en texte UTF-8.
    pub async fn fetch_text(&self, url: &str) -> Result<String> {
        let bytes = self.fetch_bytes(url).await?;
        String::from_utf8(bytes)
            .map_err(|e| Error::msg(format!("réponse non UTF-8 pour {url} : {e}")))
    }

    /// Télécharge un lot de fichiers avec parallélisme borné.
    pub async fn download_batch(
        &self,
        tasks: Vec<DownloadTask>,
        verify_existing: bool,
    ) -> Result<DownloadReport> {
        let total_files = tasks.len();
        let bytes_expected: u64 = tasks.iter().filter_map(|t| t.size).sum();
        self.progress.start(total_files, bytes_expected);

        let results: Vec<Result<(DownloadOutcome, u64)>> = futures::stream::iter(tasks)
            .map(|task| {
                let this = self.clone();
                async move { this.download_one(&task, verify_existing).await }
            })
            .buffer_unordered(self.concurrency)
            .collect()
            .await;

        let mut report = DownloadReport {
            files_total: total_files as u64,
            ..Default::default()
        };
        let mut first_error: Option<Error> = None;
        for result in results {
            match result {
                Ok((outcome, bytes)) => {
                    if outcome.transferred() {
                        report.files_downloaded += 1;
                        report.bytes_downloaded += bytes;
                    } else {
                        report.files_skipped += 1;
                    }
                }
                Err(e) => {
                    self.progress.file_failed("", &e.to_string());
                    if first_error.is_none() {
                        first_error = Some(e);
                    }
                }
            }
        }
        self.progress.finish();
        match first_error {
            Some(e) => Err(e),
            None => Ok(report),
        }
    }

    /// Traite un fichier unique.
    pub async fn download_one(
        &self,
        task: &DownloadTask,
        verify_existing: bool,
    ) -> Result<(DownloadOutcome, u64)> {
        self.progress.file_started(&task.label);

        // 1. Fichier déjà présent ?
        if task.dest.exists() {
            let valid = self.existing_is_valid(task, verify_existing).await?;
            if valid {
                self.progress
                    .file_done(&task.label, 0, DownloadOutcome::AlreadyPresent);
                return Ok((DownloadOutcome::AlreadyPresent, 0));
            }
        }

        // 2. Reprise éventuelle depuis le fichier temporaire.
        let tmp = tmp_path(&task.dest);
        let mut offset = 0u64;
        if let Ok(meta) = tokio::fs::metadata(&tmp).await {
            if task.size.is_none() || meta.len() < task.size.unwrap_or(u64::MAX) {
                offset = meta.len();
            } else {
                let _ = tokio::fs::remove_file(&tmp).await;
            }
        }

        if let Some(parent) = task.dest.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|e| Error::io(parent, e))?;
        }

        // 3. Requête HTTP (avec Range si reprise).
        let mut request = self.client.get(&task.url);
        if offset > 0 {
            request = request.header(reqwest::header::RANGE, format!("bytes={offset}-"));
        }
        let response = request.send().await.map_err(|source| Error::Http {
            url: task.url.clone(),
            source,
        })?;

        let status = response.status();
        let resumed = offset > 0 && status == reqwest::StatusCode::PARTIAL_CONTENT;
        if !status.is_success() {
            return Err(Error::HttpStatus {
                url: task.url.clone(),
                status,
            });
        }
        if offset > 0 && !resumed {
            // Le serveur ignore Range : on repart de zéro.
            offset = 0;
            let _ = tokio::fs::remove_file(&tmp).await;
        }

        // 4. Écriture en streaming + hachage.
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(resumed)
            .truncate(!resumed)
            .open(&tmp)
            .await
            .map_err(|e| Error::io(&tmp, e))?;

        let mut hasher = Sha1::new();
        if resumed {
            // Le hachage doit couvrir le préfixe déjà présent.
            hash_file_into(&tmp, &mut hasher).await?;
        }
        let mut written = offset;
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|source| Error::Http {
                url: task.url.clone(),
                source,
            })?;
            hasher.update(&chunk);
            file.write_all(&chunk)
                .await
                .map_err(|e| Error::io(&tmp, e))?;
            written += chunk.len() as u64;
        }
        file.flush().await.map_err(|e| Error::io(&tmp, e))?;
        drop(file);

        // 5. Vérifications d'intégrité.
        let actual_hash = hex::encode(hasher.finalize());
        if let Some(expected) = &task.sha1 {
            if !actual_hash.eq_ignore_ascii_case(expected) {
                let _ = tokio::fs::remove_file(&tmp).await;
                return Err(Error::HashMismatch {
                    path: task.dest.clone(),
                    expected: expected.clone(),
                    actual: actual_hash,
                    url: task.url.clone(),
                });
            }
        }
        if let Some(expected_size) = task.size {
            if written != expected_size {
                let _ = tokio::fs::remove_file(&tmp).await;
                return Err(Error::SizeMismatch {
                    path: task.dest.clone(),
                    expected: expected_size,
                    actual: written,
                });
            }
        }

        // 6. Renommage atomique.
        if let Some(parent) = task.dest.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|e| Error::io(parent, e))?;
        }
        let existed = task.dest.exists();
        tokio::fs::rename(&tmp, &task.dest)
            .await
            .map_err(|e| Error::io(&task.dest, e))?;

        let outcome = if existed {
            DownloadOutcome::Repaired
        } else if resumed {
            DownloadOutcome::Resumed
        } else {
            DownloadOutcome::Downloaded
        };
        let transferred = written - if resumed { offset } else { 0 };
        self.progress.file_done(&task.label, transferred, outcome);
        Ok((outcome, transferred))
    }

    /// Vérifie un fichier existant (hash si demandé, sinon taille).
    async fn existing_is_valid(&self, task: &DownloadTask, verify: bool) -> Result<bool> {
        if let Some(expected) = &task.sha1 {
            if verify {
                let actual = sha1_file(&task.dest).await?;
                return Ok(actual.eq_ignore_ascii_case(expected));
            }
            // Sans vérification explicite, on se fie à la taille si connue,
            // sinon à la simple présence du fichier.
            if let Some(size) = task.size {
                let meta = tokio::fs::metadata(&task.dest)
                    .await
                    .map_err(|e| Error::io(&task.dest, e))?;
                return Ok(meta.len() == size);
            }
            return Ok(true);
        }
        if let Some(size) = task.size {
            let meta = tokio::fs::metadata(&task.dest)
                .await
                .map_err(|e| Error::io(&task.dest, e))?;
            return Ok(meta.len() == size);
        }
        Ok(true)
    }
}

/// Chemin du fichier temporaire associé à une destination.
pub fn tmp_path(dest: &Path) -> PathBuf {
    PathBuf::from(format!("{}.tmp", dest.to_string_lossy()))
}

/// Calcule le SHA-1 d'un fichier (hexadécimal minuscule).
pub async fn sha1_file(path: &Path) -> Result<String> {
    let mut hasher = Sha1::new();
    hash_file_into(path, &mut hasher).await?;
    Ok(hex::encode(hasher.finalize()))
}

/// Vérifie qu'un fichier existant a bien le SHA-1 attendu.
pub async fn verify_sha1(path: &Path, expected: &str) -> Result<bool> {
    let actual = sha1_file(path).await?;
    Ok(actual.eq_ignore_ascii_case(expected))
}

/// Ajoute le contenu d'un fichier à un hasher SHA-1 en streaming.
async fn hash_file_into(path: &Path, hasher: &mut Sha1) -> Result<()> {
    use tokio::io::AsyncReadExt;
    let mut file = tokio::fs::File::open(path)
        .await
        .map_err(|e| Error::io(path, e))?;
    let mut buffer = vec![0u8; HASH_BUFFER];
    loop {
        let n = file
            .read(&mut buffer)
            .await
            .map_err(|e| Error::io(path, e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tmp_suffixe() {
        assert_eq!(
            tmp_path(Path::new("/a/b.jar")),
            PathBuf::from("/a/b.jar.tmp")
        );
    }
}
