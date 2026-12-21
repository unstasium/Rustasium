//! Assets : index `assets/indexes/<id>.json` et objets adressés par contenu
//! dans `assets/objects/<2 hex>/<sha1>`.
//!
//! Les objets proviennent exclusivement du CDN officiel Mojang
//! (`https://resources.download.minecraft.net`), jamais d'un miroir.

use std::collections::HashMap;
use std::path::PathBuf;

use crate::download::{DownloadReport, DownloadTask, Downloader};
use crate::error::{Error, Result};
use crate::meta::{AssetsIndex, VersionJson};
use crate::paths::LauncherPaths;

/// Base du CDN d'assets officiel.
pub const ASSET_BASE_URL: &str = "https://resources.download.minecraft.net";

/// Télécharge (ou met en cache) l'index d'assets d'une version.
pub async fn ensure_asset_index(
    paths: &LauncherPaths,
    downloader: &Downloader,
    version: &VersionJson,
    verify: bool,
) -> Result<AssetsIndex> {
    let info = version
        .asset_index
        .as_ref()
        .ok_or_else(|| Error::MissingField {
            version: version.id.clone().unwrap_or_else(|| "?".into()),
            field: "assetIndex",
        })?;

    let dest = paths.assets_indexes_dir().join(format!("{}.json", info.id));
    let task = DownloadTask::new(info.url.clone(), dest.clone())
        .with_integrity(Some(info.sha1.clone()), Some(info.size))
        .with_label(format!("index d'assets {}", info.id));
    downloader.download_one(&task, verify).await?;

    let bytes = tokio::fs::read(&dest)
        .await
        .map_err(|e| Error::io(&dest, e))?;
    let text = String::from_utf8(bytes).map_err(|e| {
        Error::msg(format!(
            "index d'assets non UTF-8 ({}): {e}",
            dest.display()
        ))
    })?;
    serde_json::from_str(&text).map_err(|source| Error::Json { path: dest, source })
}

/// Construit les tâches de téléchargement pour tous les objets de l'index.
///
/// Les objets partageant le même hash (très fréquent) sont dédoublonnés.
pub fn asset_tasks(paths: &LauncherPaths, index: &AssetsIndex) -> Vec<DownloadTask> {
    let mut tasks: HashMap<PathBuf, DownloadTask> = HashMap::with_capacity(index.objects.len());
    for (name, object) in &index.objects {
        if object.hash.len() < 2 {
            continue;
        }
        let dest = paths.asset_object(&object.hash);
        if tasks.contains_key(&dest) {
            continue;
        }
        let prefix = &object.hash[..2];
        let url = format!("{ASSET_BASE_URL}/{prefix}/{}", object.hash);
        let task = DownloadTask::new(url, dest)
            .with_integrity(Some(object.hash.clone()), Some(object.size))
            .with_label(name.clone());
        tasks.insert(task.dest.clone(), task);
    }
    let mut list: Vec<DownloadTask> = tasks.into_values().collect();
    list.sort_by(|a, b| a.dest.cmp(&b.dest));
    list
}

/// Télécharge tous les objets d'un index (avec vérification SHA-1).
pub async fn install_assets(
    paths: &LauncherPaths,
    downloader: &Downloader,
    index: &AssetsIndex,
    verify: bool,
) -> Result<DownloadReport> {
    let tasks = asset_tasks(paths, index);
    downloader.download_batch(tasks, verify).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meta::AssetsIndex;

    #[test]
    fn index_reel_et_taches() {
        // Fixture : index d'assets 5 (Minecraft 1.20.1), copié du CDN Mojang.
        let text = include_str!("../tests/fixtures/assets-index-5.json");
        let index: AssetsIndex = serde_json::from_str(text).unwrap();
        assert_eq!(index.objects.len(), 3598);
        let icon = index.objects.get("icons/icon_128x128.png").unwrap();
        assert_eq!(icon.hash, "b62ca8ec10d07e6bf5ac8dae0c8c1d2e6a1e3356");

        let paths = LauncherPaths::new("/data");
        let tasks = asset_tasks(&paths, &index);
        // Dédoublonnage : au plus 3598 tâches.
        assert!(tasks.len() <= 3598);
        assert!(!tasks.is_empty());
        for t in &tasks {
            assert!(t.url.starts_with(ASSET_BASE_URL));
            assert_eq!(
                t.dest.parent().unwrap().parent().unwrap(),
                paths.assets_objects_dir()
            );
            // Le nom du dossier fait 2 caractères hexadécimaux.
            let dir = t
                .dest
                .parent()
                .unwrap()
                .file_name()
                .unwrap()
                .to_string_lossy();
            assert_eq!(dir.len(), 2);
        }
    }
}
