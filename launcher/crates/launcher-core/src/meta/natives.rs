//! Natives : sélection du classifier adapté à l'OS et extraction des `.so`/`.dll`/`.dylib`.
//!
//! Les versions récentes (LWJGL 3) listent les natives comme des artefacts
//! classifiés normaux, mais les versions ≤ 1.12 utilisent le champ
//! `natives` + `downloads.classifiers` : ce module gère les deux cas.

use std::io;
use std::path::{Path, PathBuf};

use super::rules::OsEnv;
use super::{DownloadInfo, Library};

use crate::error::{Error, Result};

/// Renvoie le classifier natif applicable à l'environnement, s'il existe.
///
/// Exemple : `{"linux": "natives-linux"}` + env `linux` ⇒ `natives-linux`.
/// Le jeton `${arch}` (LWJGL 2.9.1+) est remplacé par `32` ou `64`.
pub fn native_classifier(lib: &Library, env: &OsEnv) -> Option<String> {
    let natives = lib.natives.as_ref()?;
    let classifier = natives.get(&env.name)?;
    if classifier.contains("${arch}") {
        let arch = if env.arch == "x86" { "32" } else { "64" };
        Some(classifier.replace("${arch}", arch))
    } else {
        Some(classifier.clone())
    }
}

/// Renvoie l'artefact natif (`classifier` + informations de téléchargement).
pub fn native_artifact<'a>(lib: &'a Library, env: &OsEnv) -> Option<(String, &'a DownloadInfo)> {
    let classifier = native_classifier(lib, env)?;
    let downloads = lib.downloads.as_ref()?;
    let classifiers = downloads.classifiers.as_ref()?;
    let info = classifiers.get(&classifier)?;
    Some((classifier, info))
}

/// `true` si une entrée d'archive doit être extraite, compte tenu des exclusions.
///
/// Un motif sans slash final (`META-INF`) exclut le fichier homonyme **et**
/// tout le dossier (`META-INF/...`).
pub fn should_extract(entry_name: &str, excludes: &[String]) -> bool {
    let normalized = entry_name.replace('\\', "/");
    for pattern in excludes {
        let p = pattern.replace('\\', "/");
        let p = p.trim_end_matches('/');
        if p.is_empty() {
            continue;
        }
        if normalized == p || normalized.starts_with(&format!("{p}/")) {
            return false;
        }
    }
    true
}

/// Extrait une archive de natives vers `dest`, en appliquant `excludes`.
///
/// Renvoie le nombre de fichiers extraits. La structure interne de l'archive
/// est préservée ; les chemins dangereux (`..`) sont ignorés.
pub fn extract_natives(zip_path: &Path, dest: &Path, excludes: &[String]) -> Result<usize> {
    let file = std::fs::File::open(zip_path).map_err(|e| Error::io(zip_path, e))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|source| Error::Zip {
        path: zip_path.to_path_buf(),
        source,
    })?;

    std::fs::create_dir_all(dest).map_err(|e| Error::io(dest, e))?;
    let mut count = 0usize;

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|source| Error::Zip {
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
        let name = relative.to_string_lossy().replace('\\', "/");
        if !should_extract(&name, excludes) {
            continue;
        }
        let out_path: PathBuf = dest.join(&relative);
        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| Error::io(parent, e))?;
        }
        let mut out = std::fs::File::create(&out_path).map_err(|e| Error::io(&out_path, e))?;
        io::copy(&mut entry, &mut out).map_err(|e| Error::io(&out_path, e))?;
        count += 1;
    }
    Ok(count)
}

/// Exclusions effectives d'une bibliothèque (défaut : rien d'exclu).
pub fn extract_excludes(lib: &Library) -> Vec<String> {
    lib.extract
        .as_ref()
        .map(|e| e.exclude.clone())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meta::Library;

    fn lib(json: &str) -> Library {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn selection_classifier_linux() {
        let l = lib(r#"{
                "name":"org.lwjgl.lwjgl:lwjgl-platform:2.9.0",
                "natives":{"linux":"natives-linux","windows":"natives-windows","osx":"natives-osx"},
                "downloads":{"classifiers":{
                    "natives-linux":{"sha1":"aa","size":10,"url":"https://example.invalid/linux.jar"},
                    "natives-windows":{"sha1":"bb","size":10,"url":"https://example.invalid/win.jar"},
                    "natives-osx":{"sha1":"cc","size":10,"url":"https://example.invalid/osx.jar"}
                }},
                "extract":{"exclude":["META-INF/"]}
            }"#);
        let env = OsEnv::new("linux", "x86_64", None);
        let (classifier, info) = native_artifact(&l, &env).unwrap();
        assert_eq!(classifier, "natives-linux");
        assert!(info.url.ends_with("linux.jar"));
        assert_eq!(extract_excludes(&l), vec!["META-INF/"]);

        let env = OsEnv::new("osx", "x86_64", None);
        assert_eq!(native_artifact(&l, &env).unwrap().0, "natives-osx");
    }

    #[test]
    fn classifier_avec_arch() {
        let l = lib(r#"{
                "name":"org.lwjgl.lwjgl:lwjgl-platform:2.9.4",
                "natives":{"linux":"natives-linux-${arch}"},
                "downloads":{"classifiers":{
                    "natives-linux-32":{"sha1":"aa","size":10,"url":"https://example.invalid/32.jar"},
                    "natives-linux-64":{"sha1":"bb","size":10,"url":"https://example.invalid/64.jar"}
                }}
            }"#);
        let env = OsEnv::new("linux", "x86_64", None);
        assert_eq!(native_classifier(&l, &env).unwrap(), "natives-linux-64");
        let env = OsEnv::new("linux", "x86", None);
        assert_eq!(native_classifier(&l, &env).unwrap(), "natives-linux-32");
    }

    #[test]
    fn exclusion_meta_inf() {
        let excludes = vec!["META-INF/".to_string()];
        assert!(!should_extract("META-INF/MANIFEST.MF", &excludes));
        assert!(!should_extract("META-INF/", &excludes));
        assert!(should_extract("liblwjgl.so", &excludes));
        assert!(should_extract("sub/liblwjgl.so", &excludes));

        let excludes = vec!["META-INF".to_string()];
        assert!(!should_extract("META-INF/MANIFEST.MF", &excludes));
        assert!(!should_extract("META-INF", &excludes));
    }
}
