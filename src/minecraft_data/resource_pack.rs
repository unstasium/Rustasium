// minecraft_data/resource_pack.rs - Découverte et métadonnées des packs de
// ressources 1.20.1.
//
// Même philosophie que `datapack.rs` : module **pur**, sans UI ni chargement
// dans le moteur. Il découvre les packs de `resourcepacks/` (dossiers et
// `.zip`), lit `pack.mcmeta`, note la présence de `pack.png` et inventorie les
// namespaces sous `assets/<namespace>/...`.
//
// Toute entrée invalide est ignorée et collectée dans
// `ResourcePackScan::errors` ; un pack fautif ne fait jamais échouer le scan.
// Les chemins relatifs sont validés (`..`, absolus et lecteurs Windows
// refusés) et les liens symboliques ne sont jamais suivis.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::datapack::{
    is_safe_relative_path, is_valid_namespace, read_pack_file, scan_pack, PackError, PackIssue,
    PackMeta, PackSource, PACK_FORMAT_1_20_1,
};

/// Métadonnées d'un pack de ressources découvert.
///
/// `root` est le dossier du pack ou son fichier `.zip` ; `source` indique
/// comment lire ses fichiers. `files` liste les chemins relatifs normalisés,
/// triés.
#[derive(Debug, Clone)]
pub struct ResourcePack {
    /// Nom du dossier ou du `.zip` sans extension.
    pub name: String,
    /// Dossier du pack ou chemin du `.zip`.
    pub root: PathBuf,
    /// `pack.mcmeta` analysé (format 15 pour 1.20.1).
    pub meta: PackMeta,
    /// Namespaces présents sous `assets/`, triés.
    pub namespaces: Vec<String>,
    /// Vrai si `pack.png` (icône) est présent à la racine du pack.
    pub has_pack_png: bool,
    /// Origine du pack.
    pub source: PackSource,
    /// Fichiers relatifs au pack, triés.
    pub files: Vec<String>,
}

impl ResourcePack {
    /// Vrai si le pack est une archive ZIP.
    pub fn is_zip(&self) -> bool {
        self.source.is_zip()
    }

    /// Compatibilité avec les packs de ressources 1.20.1 (format 15).
    pub fn is_compatible_1_20_1(&self) -> bool {
        self.meta.supports_pack_format(PACK_FORMAT_1_20_1)
    }

    /// Tous les fichiers de `assets/<namespace>/`, relatifs à ce dossier.
    pub fn namespace_files(&self, namespace: &str) -> Vec<String> {
        if !is_valid_namespace(namespace) {
            return Vec::new();
        }
        let prefix = format!("assets/{namespace}/");
        self.files
            .iter()
            .filter_map(|path| path.strip_prefix(&prefix))
            .filter(|tail| !tail.is_empty())
            .map(str::to_string)
            .collect()
    }

    /// Fichiers sous `assets/<namespace>/<category>/`, relatifs à ce dossier.
    pub fn files_in_namespace_dir(&self, namespace: &str, category: &str) -> Vec<String> {
        if !is_valid_namespace(namespace) || !is_safe_relative_path(category) {
            return Vec::new();
        }
        let prefix = format!("assets/{namespace}/{category}/");
        self.files
            .iter()
            .filter_map(|path| path.strip_prefix(&prefix))
            .filter(|tail| !tail.is_empty())
            .map(str::to_string)
            .collect()
    }

    /// Nombre de fichiers sous `assets/<namespace>/<category>/`.
    pub fn namespace_file_count(&self, namespace: &str, category: &str) -> usize {
        self.files_in_namespace_dir(namespace, category).len()
    }

    /// Fichiers de textures (`assets/<ns>/textures/**`).
    pub fn texture_files(&self, namespace: &str) -> Vec<String> {
        self.files_in_namespace_dir(namespace, "textures")
    }

    /// Fichiers de modèles (`assets/<ns>/models/**`).
    pub fn model_files(&self, namespace: &str) -> Vec<String> {
        self.files_in_namespace_dir(namespace, "models")
    }

    /// Lit un fichier du pack par chemin relatif (ex.
    /// `assets/minecraft/lang/fr_fr.json`).
    pub fn read_file(&self, rel_path: &str) -> Result<Vec<u8>, PackError> {
        read_pack_file(&self.source, &self.root, rel_path)
    }

    /// Lit un JSON du pack par chemin relatif, avec validation du chemin.
    pub fn read_json_file(&self, rel_path: &str) -> Result<Value, PackError> {
        let bytes = self.read_file(rel_path)?;
        serde_json::from_slice(&bytes)
            .map_err(|e| PackError::InvalidJson(format!("{rel_path} : {e}")))
    }

    /// Lit `assets/<namespace>/<path>` en octets, sans sortir du pack.
    pub fn read_namespaced_file(&self, namespace: &str, path: &str) -> Result<Vec<u8>, PackError> {
        let rel = namespaced_path(namespace, path)?;
        self.read_file(&rel)
    }

    /// Lit `assets/<namespace>/<path>` en JSON, sans sortir du pack.
    pub fn read_namespaced_json(&self, namespace: &str, path: &str) -> Result<Value, PackError> {
        let rel = namespaced_path(namespace, path)?;
        self.read_json_file(&rel)
    }
}

fn namespaced_path(namespace: &str, path: &str) -> Result<String, PackError> {
    if !is_valid_namespace(namespace) {
        return Err(PackError::InvalidPath(format!(
            "namespace invalide : {namespace:?}"
        )));
    }
    if !is_safe_relative_path(path) {
        return Err(PackError::InvalidPath(path.to_string()));
    }
    Ok(format!("assets/{namespace}/{}", path.replace('\\', "/")))
}

/// Résultat d'un scan de `resourcepacks/`.
#[derive(Debug, Default)]
pub struct ResourcePackScan {
    /// Packs valides, triés par nom.
    pub packs: Vec<ResourcePack>,
    /// Entrées ignorées (pack.mcmeta absent/corrompu, ZIP illisible…).
    pub errors: Vec<PackIssue>,
}

/// Découvre les packs de ressources du répertoire courant (`./resourcepacks/`).
pub fn discover_resource_packs() -> ResourcePackScan {
    discover_resource_packs_in(Path::new("./resourcepacks"))
}

/// Scanne un dossier de packs de ressources donné (testable, sans dépendre du
/// répertoire courant).
///
/// Seuls les dossiers et les `.zip` contenant un `pack.mcmeta` lisible sont
/// retenus. Les entrées cachées (préfixe `.`) et les fichiers non-zip sont
/// ignorés silencieusement.
pub fn discover_resource_packs_in(dir: impl AsRef<Path>) -> ResourcePackScan {
    let dir = dir.as_ref();
    let mut scan = ResourcePackScan::default();
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return scan,
        Err(e) => {
            scan.errors.push(PackIssue {
                name: dir
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "resourcepacks".to_string()),
                path: dir.to_path_buf(),
                error: PackError::Io(format!("{} : {e}", dir.display())),
            });
            return scan;
        }
    };

    let mut candidates: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .collect();
    candidates.sort_by_key(|path| {
        path.file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default()
    });

    for path in candidates {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if name.is_empty() || name.starts_with('.') {
            continue;
        }
        let is_zip = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("zip"))
            .unwrap_or(false);
        if !path.is_dir() && !is_zip {
            continue;
        }
        match build_resource_pack(&path) {
            Ok(pack) => scan.packs.push(pack),
            Err(error) => scan.errors.push(PackIssue {
                name,
                path: path.clone(),
                error,
            }),
        }
    }

    scan.packs.sort_by(|a, b| a.name.cmp(&b.name));
    scan
}

fn build_resource_pack(path: &Path) -> Result<ResourcePack, PackError> {
    let scanned = scan_pack(path)?;
    let mut namespace_set = BTreeSet::new();
    for file in &scanned.files {
        if let Some(rest) = file.strip_prefix("assets/") {
            if let Some((namespace, tail)) = rest.split_once('/') {
                if !tail.is_empty() && is_valid_namespace(namespace) {
                    namespace_set.insert(namespace.to_string());
                }
            }
        }
    }
    let has_pack_png = scanned.files.iter().any(|file| file == "pack.png");
    let name = if path.is_dir() {
        path.file_name().map(|n| n.to_string_lossy().to_string())
    } else {
        path.file_stem().map(|n| n.to_string_lossy().to_string())
    }
    .filter(|n| !n.is_empty())
    .unwrap_or_else(|| "pack".to_string());

    Ok(ResourcePack {
        name,
        root: path.to_path_buf(),
        meta: scanned.meta,
        namespaces: namespace_set.into_iter().collect(),
        has_pack_png,
        source: scanned.source,
        files: scanned.files,
    })
}

// ─────────────────────────────── Tests ──────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static TEST_ID: AtomicUsize = AtomicUsize::new(0);

    fn temp_root(tag: &str) -> PathBuf {
        let id = TEST_ID.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "mcrs-resourcepack-{tag}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("dossier temporaire");
        root
    }

    fn write_file(root: &Path, rel: &str, bytes: &[u8]) {
        let path = root.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("dossier parent");
        }
        fs::write(path, bytes).expect("écriture fichier");
    }

    fn folder_pack(
        root: &Path,
        name: &str,
        meta: Option<&str>,
        files: &[(&str, &[u8])],
    ) -> PathBuf {
        let pack = root.join(name);
        fs::create_dir_all(&pack).expect("dossier pack");
        if let Some(meta) = meta {
            write_file(&pack, "pack.mcmeta", meta.as_bytes());
        }
        for (rel, contents) in files {
            write_file(&pack, rel, contents);
        }
        pack
    }

    fn zip_pack(path: &Path, entries: &[(&str, &[u8])]) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("dossier archive");
        }
        let file = fs::File::create(path).expect("création ZIP");
        let mut zip = zip::ZipWriter::new(file);
        let options =
            zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for (name, contents) in entries {
            zip.start_file(*name, options).expect("entrée ZIP");
            zip.write_all(contents).expect("écriture ZIP");
        }
        zip.finish().expect("finalisation ZIP");
    }

    const META_15: &str = r#"{"pack":{"pack_format":15,"description":"Resource"}}"#;

    #[test]
    fn folder_resource_pack_metadata_and_assets() {
        let root = temp_root("folder");
        let pack = folder_pack(
            &root,
            "Pretty",
            Some(
                r#"{"pack":{"pack_format":15,"description":{"text":"Beau","extra":[" pack"]},"supported_formats":[15,16]}}"#,
            ),
            &[
                ("pack.png", b"\x89PNG fake"),
                (
                    "assets/minecraft/textures/block/stone.png",
                    b"\x89PNG stone",
                ),
                (
                    "assets/my_pack/models/item/widget.json",
                    br#"{"parent":"minecraft:item/generated"}"#,
                ),
                ("assets/my_pack/lang/fr_fr.json", br#"{"key":"valeur"}"#),
            ],
        );

        let scan = discover_resource_packs_in(&root);
        assert!(scan.errors.is_empty(), "{:?}", scan.errors);
        assert_eq!(scan.packs.len(), 1);
        let resource_pack = &scan.packs[0];
        assert_eq!(resource_pack.name, "Pretty");
        assert_eq!(resource_pack.root, pack);
        assert_eq!(resource_pack.meta.description, "Beau pack");
        assert!(resource_pack.has_pack_png);
        assert!(!resource_pack.is_zip());
        assert!(resource_pack.is_compatible_1_20_1());
        assert_eq!(resource_pack.namespaces, vec!["minecraft", "my_pack"]);
        assert_eq!(
            resource_pack.texture_files("minecraft"),
            vec!["block/stone.png"]
        );
        assert_eq!(
            resource_pack.model_files("my_pack"),
            vec!["item/widget.json"]
        );
        assert_eq!(resource_pack.namespace_file_count("my_pack", "lang"), 1);

        let json = resource_pack
            .read_namespaced_json("my_pack", "lang/fr_fr.json")
            .expect("lecture JSON asset");
        assert_eq!(json["key"], "valeur");
        let bytes = resource_pack
            .read_namespaced_file("minecraft", "textures/block/stone.png")
            .expect("lecture octets asset");
        assert_eq!(bytes, b"\x89PNG stone");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn invalid_resource_packs_are_skipped_with_errors() {
        let root = temp_root("invalid");
        folder_pack(&root, "Good", Some(META_15), &[]);
        folder_pack(&root, "NoMeta", None, &[("pack.png", b"png")]);
        folder_pack(&root, "Corrupt", Some("{ nope"), &[]);
        write_file(&root, "readme.txt", b"ignored");
        folder_pack(&root, ".hidden", Some(META_15), &[]);

        let scan = discover_resource_packs_in(&root);
        assert_eq!(scan.packs.len(), 1);
        assert_eq!(scan.packs[0].name, "Good");
        assert!(!scan.packs[0].has_pack_png);
        assert_eq!(scan.errors.len(), 2, "{:?}", scan.errors);
        assert!(scan
            .errors
            .iter()
            .any(|e| matches!(e.error, PackError::MissingPackMeta)));
        assert!(scan
            .errors
            .iter()
            .any(|e| matches!(e.error, PackError::InvalidJson(_))));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn zip_resource_pack_with_nested_root_and_pack_png() {
        let root = temp_root("zip");
        let zip_path = root.join("Zippy.zip");
        zip_pack(
            &zip_path,
            &[
                ("Zippy/pack.mcmeta", META_15.as_bytes()),
                ("Zippy/pack.png", b"PNG"),
                ("Zippy/assets/minecraft/textures/item/apple.png", b"apple"),
                ("Zippy/assets/other/models/block/x.json", b"{}"),
            ],
        );

        let scan = discover_resource_packs_in(&root);
        assert!(scan.errors.is_empty(), "{:?}", scan.errors);
        assert_eq!(scan.packs.len(), 1);
        let resource_pack = &scan.packs[0];
        assert_eq!(resource_pack.name, "Zippy");
        assert!(resource_pack.is_zip());
        assert!(resource_pack.has_pack_png);
        assert_eq!(resource_pack.namespaces, vec!["minecraft", "other"]);
        assert!(resource_pack.files.iter().all(|f| !f.starts_with("Zippy/")));
        assert!(resource_pack
            .read_namespaced_file("minecraft", "textures/item/apple.png")
            .is_ok());

        // Un ZIP sans pack.mcmeta produit une erreur et reste isolé.
        let bad = root.join("Bad.zip");
        zip_pack(&bad, &[("Bad/assets/minecraft/x.png", b"x")]);
        let scan = discover_resource_packs_in(&root);
        assert_eq!(scan.packs.len(), 1);
        assert_eq!(scan.errors.len(), 1);
        assert!(matches!(scan.errors[0].error, PackError::MissingPackMeta));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn resource_pack_rejects_traversal_and_bad_paths() {
        let root = temp_root("traversal");
        folder_pack(
            &root,
            "Pack",
            Some(META_15),
            &[("assets/minecraft/lang/en_us.json", br#"{"a":"b"}"#)],
        );
        let scan = discover_resource_packs_in(&root);
        let resource_pack = &scan.packs[0];

        assert!(matches!(
            resource_pack.read_json_file("../pack.mcmeta"),
            Err(PackError::InvalidPath(_))
        ));
        assert!(matches!(
            resource_pack.read_namespaced_json("minecraft", "../../evil.json"),
            Err(PackError::InvalidPath(_))
        ));
        assert!(matches!(
            resource_pack.read_namespaced_file("../", "x"),
            Err(PackError::InvalidPath(_))
        ));
        assert!(matches!(
            resource_pack.read_namespaced_file("minecraft", "/etc/passwd"),
            Err(PackError::InvalidPath(_))
        ));
        assert!(resource_pack
            .read_namespaced_json("minecraft", "lang/en_us.json")
            .is_ok());

        // Entrées de ZIP malveillantes : ignorées à la découverte.
        let zip_path = root.join("Evil.zip");
        zip_pack(
            &zip_path,
            &[
                ("Evil/pack.mcmeta", META_15.as_bytes()),
                ("Evil/assets/minecraft/ok.json", b"{}"),
                ("Evil/../../escape.json", b"{}"),
                ("/absolute.png", b"x"),
            ],
        );
        let scan = discover_resource_packs_in(&root);
        let evil = scan
            .packs
            .iter()
            .find(|pack| pack.name == "Evil")
            .expect("pack Evil découvert");
        assert!(evil.files.iter().all(|f| !f.contains("..")));
        assert!(evil.files.iter().all(|f| !f.starts_with('/')));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn corrupt_asset_json_and_missing_dir_do_not_panic() {
        let root = temp_root("corrupt");
        folder_pack(
            &root,
            "Pack",
            Some(META_15),
            &[("assets/minecraft/models/bad.json", b"{ broken")],
        );
        let scan = discover_resource_packs_in(&root);
        let resource_pack = &scan.packs[0];
        assert!(matches!(
            resource_pack.read_namespaced_json("minecraft", "models/bad.json"),
            Err(PackError::InvalidJson(_))
        ));
        assert!(matches!(
            resource_pack.read_namespaced_json("minecraft", "models/absent.json"),
            Err(PackError::NotFound(_))
        ));

        let empty = discover_resource_packs_in(root.join("missing"));
        assert!(empty.packs.is_empty());
        assert!(empty.errors.is_empty());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn only_format_15_or_declared_range_is_compatible() {
        let root = temp_root("formats");
        folder_pack(
            &root,
            "Modern",
            Some(r#"{"pack":{"pack_format":15,"description":"m"}}"#),
            &[],
        );
        folder_pack(
            &root,
            "Future",
            Some(r#"{"pack":{"pack_format":22,"description":"f","supported_formats":[15,26]}}"#),
            &[],
        );
        folder_pack(
            &root,
            "Old",
            Some(r#"{"pack":{"pack_format":12,"description":"o"}}"#),
            &[],
        );
        let scan = discover_resource_packs_in(&root);
        assert_eq!(scan.packs.len(), 3);
        let by_name = |name: &str| {
            scan.packs
                .iter()
                .find(|pack| pack.name == name)
                .expect("pack présent")
        };
        assert!(by_name("Modern").is_compatible_1_20_1());
        assert!(by_name("Future").is_compatible_1_20_1());
        assert!(!by_name("Old").is_compatible_1_20_1());

        let _ = fs::remove_dir_all(&root);
    }
}
