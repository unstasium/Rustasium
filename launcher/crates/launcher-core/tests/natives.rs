//! Tests d'extraction des natives (ZIP construit localement, sans réseau).

use std::io::Write;

use launcher_core::meta::natives::{extract_natives, should_extract};

/// Crée un petit ZIP imitant une archive de natives LWJGL.
fn make_zip(path: &std::path::Path) {
    let file = std::fs::File::create(path).unwrap();
    let mut zip = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    for (name, content) in [
        ("META-INF/MANIFEST.MF", "Manifest-Version: 1.0\n"),
        ("liblwjgl.so", "binaire-linux"),
        ("liblwjgl64.so", "binaire-linux-64"),
        ("sub/liblwjgl.so", "binaire-imbrique"),
        ("lwjgl.dll", "binaire-windows"),
    ] {
        zip.start_file(name, options).unwrap();
        zip.write_all(content.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
}

#[test]
fn extraction_avec_exclusions() {
    let dir = tempfile::tempdir().unwrap();
    let zip_path = dir.path().join("natives.jar");
    make_zip(&zip_path);

    let dest = dir.path().join("natives");
    let excludes = vec!["META-INF/".to_string()];
    let count = extract_natives(&zip_path, &dest, &excludes).unwrap();

    assert_eq!(count, 4, "META-INF exclu, 4 fichiers extraits");
    assert!(dest.join("liblwjgl.so").exists());
    assert!(dest.join("liblwjgl64.so").exists());
    assert!(dest.join("sub/liblwjgl.so").exists());
    assert!(dest.join("lwjgl.dll").exists());
    assert!(!dest.join("META-INF").exists());

    // Contenu intact.
    let content = std::fs::read_to_string(dest.join("liblwjgl.so")).unwrap();
    assert_eq!(content, "binaire-linux");

    // Idempotence : réextraire fonctionne.
    let count2 = extract_natives(&zip_path, &dest, &excludes).unwrap();
    assert_eq!(count2, 4);
}

#[test]
fn extraction_sans_exclusion() {
    let dir = tempfile::tempdir().unwrap();
    let zip_path = dir.path().join("natives.jar");
    make_zip(&zip_path);
    let dest = dir.path().join("tout");
    let count = extract_natives(&zip_path, &dest, &[]).unwrap();
    assert_eq!(count, 5);
    assert!(dest.join("META-INF/MANIFEST.MF").exists());
}

#[test]
fn entrees_dangereuses_ignorees() {
    // `should_extract` est le filtre d'exclusion ; les chemins `..` sont
    // rejetés par `enclosed_name` de la crate zip.
    assert!(should_extract("a/b.so", &["META-INF/".to_string()]));
    assert!(!should_extract(
        "META-INF/services/x",
        &["META-INF/".to_string()]
    ));
    assert!(!should_extract("META-INF", &["META-INF".to_string()]));
}
