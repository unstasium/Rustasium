//! Tests de parsing des JSON réels (fixtures Mojang).

use launcher_core::meta::{VersionJson, VersionManifest};

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap_or_else(|e| panic!("fixture {name} illisible : {e}"))
}

#[test]
fn manifeste_reel() {
    let text = fixture("version_manifest_v2.json");
    let manifest: VersionManifest = serde_json::from_str(&text).unwrap();
    assert!(manifest.versions.len() > 100, "manifeste complet attendu");
    assert!(!manifest.latest.release.is_empty());

    let entry = manifest.find("1.20.1").expect("1.20.1 dans le manifeste");
    assert_eq!(entry.version_type, "release");
    assert!(entry.url.starts_with("https://piston-meta.mojang.com/"));
    assert!(entry.sha1.as_deref().is_some_and(|s| s.len() == 40));
    assert!(
        entry
            .release_time
            .as_deref()
            .is_some_and(|d| d.starts_with("20")),
        "releaseTime parsé : {:?}",
        entry.release_time
    );
    assert!(manifest.find("version-inexistante-xyz").is_none());
}

#[test]
fn version_1_20_1() {
    let text = fixture("1.20.1.json");
    let v = VersionJson::from_json_str(&text, std::path::Path::new("1.20.1.json")).unwrap();

    assert_eq!(v.id.as_deref(), Some("1.20.1"));
    assert_eq!(
        v.main_class.as_deref(),
        Some("net.minecraft.client.main.Main")
    );
    assert_eq!(v.assets.as_deref(), Some("5"));
    assert_eq!(v.version_type.as_deref(), Some("release"));
    assert!(v.inherits_from.is_none());

    let index = v.asset_index.as_ref().unwrap();
    assert_eq!(index.id, "5");
    assert_eq!(index.sha1, "c8035a2d33a185b89644c37f1fb98e5d0120273d");
    assert!(index.url.starts_with("https://piston-meta.mojang.com/"));

    let client = v.downloads.as_ref().unwrap().client.as_ref().unwrap();
    assert_eq!(client.sha1, "0c3ec587af28e5a785c0b4a7b8a30f9a8f78f838");
    assert_eq!(client.size, 23_028_853);

    let java = v.java_version.as_ref().unwrap();
    assert_eq!(java.major_version, 17);
    assert_eq!(java.component.as_deref(), Some("java-runtime-gamma"));

    assert_eq!(v.libraries.len(), 88);
    assert!(!v.is_legacy_arguments());

    let args = v.arguments.as_ref().unwrap();
    assert!(!args.jvm.is_empty());
    assert!(!args.game.is_empty());
    // Toutes les bibliothèques ont des coordonnées Maven valides.
    for lib in &v.libraries {
        assert!(
            lib.name.split(':').count() >= 3,
            "nom Maven invalide : {}",
            lib.name
        );
    }
}

#[test]
fn version_legacy_1_6_4() {
    let text = fixture("1.6.4.json");
    let v = VersionJson::from_json_str(&text, std::path::Path::new("1.6.4.json")).unwrap();

    assert_eq!(v.id.as_deref(), Some("1.6.4"));
    assert!(v.arguments.is_none());
    assert!(v.is_legacy_arguments());
    let legacy = v.minecraft_arguments.as_deref().unwrap();
    assert!(legacy.contains("${auth_player_name}"));
    assert!(legacy.contains("${game_assets}"));
    assert_eq!(v.assets.as_deref(), Some("legacy"));

    // Bibliothèques natives classifiées (LWJGL 2).
    let natives: Vec<_> = v.libraries.iter().filter(|l| l.natives.is_some()).collect();
    assert!(!natives.is_empty());
    let lwjgl = natives
        .iter()
        .find(|l| l.name.contains("lwjgl-platform"))
        .expect("lwjgl-platform");
    let classifiers = lwjgl
        .downloads
        .as_ref()
        .unwrap()
        .classifiers
        .as_ref()
        .unwrap();
    assert!(classifiers.contains_key("natives-linux"));
    assert!(classifiers.contains_key("natives-windows"));
    assert!(classifiers.contains_key("natives-osx"));
    assert_eq!(
        lwjgl.extract.as_ref().unwrap().exclude,
        vec!["META-INF/".to_string()]
    );
}

#[test]
fn index_assets_reel() {
    let text = fixture("assets-index-5.json");
    let index: launcher_core::meta::AssetsIndex = serde_json::from_str(&text).unwrap();
    assert_eq!(index.objects.len(), 3598);
    for (_, object) in index.objects.iter().take(50) {
        assert_eq!(object.hash.len(), 40, "SHA-1 complet attendu");
        assert!(object.size > 0);
    }
}
