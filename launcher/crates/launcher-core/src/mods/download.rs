//! Téléchargement atomique et vérifié des archives de mods.
//!
//! Contrairement aux fichiers Mojang (SHA-1), Modrinth publie un SHA-512 et
//! CurseForge un SHA-256 (parfois seulement un SHA-1). Ce module vérifie
//! l'empreinte la plus forte disponible avant de renommer le fichier
//! temporaire vers sa destination finale.

use std::path::{Path, PathBuf};

use futures::StreamExt;
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha512};
use tokio::io::AsyncWriteExt;

use crate::error::{Error, Result};

use super::errors::{io, msg};

use super::model::HashAlgorithm;

/// Empreinte attendue pour un téléchargement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ExpectedHash {
    /// SHA-512 hexadécimal.
    Sha512(String),
    /// SHA-256 hexadécimal.
    Sha256(String),
    /// SHA-1 hexadécimal.
    Sha1(String),
}

impl ExpectedHash {
    /// Algorithme associé.
    pub(crate) fn algorithm(&self) -> HashAlgorithm {
        match self {
            ExpectedHash::Sha512(_) => HashAlgorithm::Sha512,
            ExpectedHash::Sha256(_) => HashAlgorithm::Sha256,
            ExpectedHash::Sha1(_) => HashAlgorithm::Sha1,
        }
    }

    /// Empreinte hexadécimale.
    pub(crate) fn value(&self) -> &str {
        match self {
            ExpectedHash::Sha512(v) | ExpectedHash::Sha256(v) | ExpectedHash::Sha1(v) => v,
        }
    }

    fn hasher(&self) -> Hasher {
        match self {
            ExpectedHash::Sha512(_) => Hasher::Sha512(Sha512::new()),
            ExpectedHash::Sha256(_) => Hasher::Sha256(Sha256::new()),
            ExpectedHash::Sha1(_) => Hasher::Sha1(Sha1::new()),
        }
    }

    /// Construit l'empreinte la plus forte disponible.
    pub(crate) fn strongest(
        sha512: Option<&str>,
        sha256: Option<&str>,
        sha1: Option<&str>,
    ) -> Option<Self> {
        if let Some(value) = sha512.filter(|v| !v.trim().is_empty()) {
            Some(ExpectedHash::Sha512(value.to_string()))
        } else if let Some(value) = sha256.filter(|v| !v.trim().is_empty()) {
            Some(ExpectedHash::Sha256(value.to_string()))
        } else {
            sha1.filter(|v| !v.trim().is_empty())
                .map(|value| ExpectedHash::Sha1(value.to_string()))
        }
    }
}

/// Hasher polymorphe pour éviter trois passes de lecture.
enum Hasher {
    Sha512(Sha512),
    Sha256(Sha256),
    Sha1(Sha1),
}

impl Hasher {
    fn update(&mut self, bytes: &[u8]) {
        match self {
            Hasher::Sha512(h) => h.update(bytes),
            Hasher::Sha256(h) => h.update(bytes),
            Hasher::Sha1(h) => h.update(bytes),
        }
    }

    fn finalize_hex(self) -> String {
        match self {
            Hasher::Sha512(h) => hex::encode(h.finalize()),
            Hasher::Sha256(h) => hex::encode(h.finalize()),
            Hasher::Sha1(h) => hex::encode(h.finalize()),
        }
    }
}

/// Résultat d'un téléchargement vérifié.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedDownload {
    /// Chemin final.
    pub path: PathBuf,
    /// Octets nouvellement transférés (0 si le fichier était déjà valide).
    pub transferred: u64,
    /// Vrai si le fichier existait déjà avec la bonne empreinte.
    pub already_present: bool,
}

/// Télécharge `url` vers `dest` et vérifie l'empreinte avant renommage.
///
/// Si `dest` existe et que son empreinte correspond, aucun octet n'est
/// téléchargé. En cas d'échec de vérification, le fichier temporaire est
/// supprimé et `dest` n'est jamais modifié.
pub(crate) async fn download_verified(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    expected: &ExpectedHash,
    size: Option<u64>,
) -> Result<VerifiedDownload> {
    if dest.is_file() {
        let actual = hash_file(dest, expected).await?;
        let valid = actual.eq_ignore_ascii_case(expected.value());
        if valid {
            return Ok(VerifiedDownload {
                path: dest.to_path_buf(),
                transferred: 0,
                already_present: true,
            });
        }
    }

    let tmp = tmp_path(dest);
    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| io(parent, e))?;
    }

    let response = client.get(url).send().await.map_err(|source| Error::Http {
        url: url.to_string(),
        source,
    })?;
    let status = response.status();
    if !status.is_success() {
        return Err(Error::HttpStatus {
            url: url.to_string(),
            status,
        });
    }

    let mut file = tokio::fs::File::create(&tmp)
        .await
        .map_err(|e| io(&tmp, e))?;
    let mut hasher = expected.hasher();
    let mut written = 0u64;
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|source| Error::Http {
            url: url.to_string(),
            source,
        })?;
        file.write_all(&chunk).await.map_err(|e| io(&tmp, e))?;
        hasher.update(&chunk);
        written += chunk.len() as u64;
    }
    file.flush().await.map_err(|e| io(&tmp, e))?;
    drop(file);

    let actual = hasher.finalize_hex();
    if !actual.eq_ignore_ascii_case(expected.value()) {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(msg(super::model::hash_mismatch_message(
            expected.algorithm(),
            dest,
            expected.value(),
            &actual,
            url,
        )));
    }
    if let Some(expected_size) = size {
        if written != expected_size {
            let _ = tokio::fs::remove_file(&tmp).await;
            return Err(Error::SizeMismatch {
                path: dest.to_path_buf(),
                expected: expected_size,
                actual: written,
            });
        }
    }

    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| io(parent, e))?;
    }
    tokio::fs::rename(&tmp, dest)
        .await
        .map_err(|e| io(dest, e))?;

    Ok(VerifiedDownload {
        path: dest.to_path_buf(),
        transferred: written,
        already_present: false,
    })
}

/// Calcule l'empreinte d'un fichier existant.
pub(crate) async fn hash_file(path: &Path, expected: &ExpectedHash) -> Result<String> {
    use tokio::io::AsyncReadExt;
    let mut file = tokio::fs::File::open(path).await.map_err(|e| io(path, e))?;
    let mut hasher = expected.hasher();
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buffer).await.map_err(|e| io(path, e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    Ok(hasher.finalize_hex())
}

/// Chemin temporaire associé à une destination.
pub(crate) fn tmp_path(dest: &Path) -> PathBuf {
    PathBuf::from(format!("{}.tmp", dest.to_string_lossy()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choix_empreinte_la_plus_forte() {
        let e = ExpectedHash::strongest(Some("aa"), Some("bb"), Some("cc")).unwrap();
        assert_eq!(e.algorithm(), HashAlgorithm::Sha512);
        let e = ExpectedHash::strongest(None, Some("bb"), Some("cc")).unwrap();
        assert_eq!(e.algorithm(), HashAlgorithm::Sha256);
        let e = ExpectedHash::strongest(None, None, Some("cc")).unwrap();
        assert_eq!(e.algorithm(), HashAlgorithm::Sha1);
        assert!(ExpectedHash::strongest(None, None, Some("  ")).is_none());
    }
}
