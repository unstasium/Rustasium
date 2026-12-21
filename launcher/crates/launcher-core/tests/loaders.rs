//! Tests hors ligne de l'installation des mod loaders.
//!
//! Les fixtures proviennent des APIs officielles (Fabric, Quilt, Forge,
//! NeoForge) ; aucun réseau n'est nécessaire.

use std::path::{Path, PathBuf};

use launcher_core::loader::{
    compare_versions, compose_fabric_profile, compose_quilt_profile, ensure_launcher_profiles,
    find_generated_profile, install_loader, installer_url, is_stable_loader_version,
    loader_profile_id, materialize_launch_paths, neoforge_prefix, normalize_loader_version,
    parse_fabric_loader_list, parse_forge_metadata, parse_forge_promotions_for,
    parse_install_profile, parse_instance_loader, parse_neoforge_metadata, parse_quilt_loader_list,
    processor_plan, select_loader_version, verify_loader, LoaderKind, LoaderVersion,
};
use launcher_core::paths::LauncherPaths;

fn fixture(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/loaders")
        .join(name);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("fixture {} illisible : {e}", path.display()))
}

#[test]
fn listes_fabric_et_quilt() {
    let fabric = parse_fabric_loader_list(&fixture("fabric_loaders.json"), "1.20.1").unwrap();
    assert!(!fabric.is_empty());
    assert!(fabric.iter().any(|v| v.version == "0.20.1"));
    assert!(fabric.iter().any(|v| v.version == "0.15.11"));
    assert!(fabric.iter().all(|v| v.mc_version == "1.20.1"));
    let stable = fabric.iter().find(|v| v.version == "0.20.1").unwrap();
    assert!(stable.stable);
    assert!(stable.build.is_some());
    assert!(fabric.iter().any(|v| !v.stable));

    let quilt = parse_quilt_loader_list(&fixture("quilt_loaders.json"), "1.20.1").unwrap();
    assert!(quilt.iter().any(|v| v.version == "0.23.1" && v.stable));
    assert!(quilt
        .iter()
        .any(|v| v.version == "0.20.0-beta.9" && !v.stable));
}

#[test]
fn composition_profil_fabric() {
    let profile = compose_fabric_profile(
        &fixture("fabric_profile.json"),
        "1.20.1-fabric-0.15.11",
        "1.20.1",
        "0.15.11",
    )
    .unwrap();
    assert_eq!(profile.id.as_deref(), Some("1.20.1-fabric-0.15.11"));
    assert_eq!(profile.inherits_from.as_deref(), Some("1.20.1"));
    assert_eq!(
        profile.main_class.as_deref(),
        Some("net.fabricmc.loader.impl.launch.knot.KnotClient")
    );
    let names: Vec<&str> = profile.libraries.iter().map(|l| l.name.as_str()).collect();
    assert!(names.contains(&"net.fabricmc:fabric-loader:0.15.11"));
    assert!(names.contains(&"net.fabricmc:intermediary:1.20.1"));
    let args = profile.arguments.as_ref().unwrap();
    assert!(format!("{:?}", args.jvm).contains("FabricMcEmu"));
    // Aucune bibliothèque dupliquée (le profil officiel en contient déjà).
    let mut keys: Vec<String> = profile
        .libraries
        .iter()
        .map(|l| launcher_core::meta::resolve::library_dedup_key(&l.name))
        .collect();
    let before = keys.len();
    keys.sort();
    keys.dedup();
    assert_eq!(before, keys.len());
}

#[test]
fn composition_profil_quilt() {
    let profile = compose_quilt_profile(
        &fixture("quilt_profile.json"),
        "1.20.1-quilt-0.23.1",
        "1.20.1",
        "0.23.1",
    )
    .unwrap();
    assert_eq!(profile.inherits_from.as_deref(), Some("1.20.1"));
    let names: Vec<&str> = profile.libraries.iter().map(|l| l.name.as_str()).collect();
    assert!(names.contains(&"org.quiltmc:quilt-loader:0.23.1"));
    assert!(names.contains(&"org.quiltmc:hashed:1.20.1"));
    assert!(names.contains(&"net.fabricmc:intermediary:1.20.1"));
}

#[test]
fn composition_ajoute_les_bibliotheques_manquantes() {
    let minimal = r#"{"id":"brut","inheritsFrom":"1.20.1","mainClass":"X","libraries":[]}"#;
    let fabric = compose_fabric_profile(minimal, "inst", "1.20.1", "0.15.11").unwrap();
    assert_eq!(fabric.libraries.len(), 2);
    assert!(fabric
        .libraries
        .iter()
        .any(|l| l.name == "net.fabricmc:fabric-loader:0.15.11"));
    let quilt = compose_quilt_profile(minimal, "inst", "1.20.1", "0.23.1").unwrap();
    assert_eq!(quilt.libraries.len(), 3);
}

#[test]
fn promotions_et_builds_forge() {
    let text = fixture("forge_promotions.json");
    let promos = parse_forge_promotions_for(&text, "1.20.1").unwrap();
    assert_eq!(promos.recommended.as_deref(), Some("47.4.28"));
    assert_eq!(promos.latest.as_deref(), Some("47.4.28"));
    assert!(parse_forge_promotions_for(&text, "1.19.2").is_err());

    let builds = parse_forge_metadata(&fixture("forge_metadata.xml"), "1.20.1", &promos).unwrap();
    assert_eq!(builds.first().unwrap().version, "47.4.28");
    assert!(builds.first().unwrap().stable);
    assert!(builds
        .iter()
        .any(|v| v.version == "47.4.40".to_string() || v.version.starts_with("47.")));
    assert!(builds.iter().all(|v| v.mc_version == "1.20.1"));
    assert!(builds.iter().any(|v| v.version == "47.2.0"));
}

#[test]
fn builds_neoforge_et_prefixe() {
    assert_eq!(neoforge_prefix("1.20.2").as_deref(), Some("20.2"));
    assert_eq!(neoforge_prefix("1.21").as_deref(), Some("21.0"));
    assert_eq!(neoforge_prefix("1.21.1").as_deref(), Some("21.1"));
    assert!(neoforge_prefix("1.20.1").is_some());
    assert!(neoforge_prefix("2.0").is_none());

    let builds = parse_neoforge_metadata(&fixture("neoforge_metadata.xml"), "1.20.2").unwrap();
    assert!(builds.iter().any(|v| v.version == "20.2.93"));
    assert!(builds.iter().all(|v| v.version.starts_with("20.2.")));
    assert!(builds
        .iter()
        .any(|v| v.version.contains("beta") && !v.stable));
    // Aucun build NeoForge pour 1.20.1.
    assert!(parse_neoforge_metadata(&fixture("neoforge_metadata.xml"), "1.20.1").is_err());
}

#[test]
fn selection_et_normalisation_des_versions() {
    let list = vec![
        LoaderVersion {
            version: "0.20.1".into(),
            mc_version: "1.20.1".into(),
            stable: true,
            build: Some(1),
        },
        LoaderVersion {
            version: "0.19.0-beta.1".into(),
            mc_version: "1.20.1".into(),
            stable: false,
            build: None,
        },
        LoaderVersion {
            version: "0.15.11".into(),
            mc_version: "1.20.1".into(),
            stable: true,
            build: None,
        },
    ];
    assert_eq!(
        select_loader_version(&list, LoaderKind::Fabric, "1.20.1", None)
            .unwrap()
            .version,
        "0.20.1"
    );
    assert_eq!(
        select_loader_version(&list, LoaderKind::Fabric, "1.20.1", Some("latest"))
            .unwrap()
            .version,
        "0.20.1"
    );
    assert_eq!(
        select_loader_version(&list, LoaderKind::Fabric, "1.20.1", Some("recommended"))
            .unwrap()
            .version,
        "0.20.1"
    );
    assert_eq!(
        select_loader_version(&list, LoaderKind::Fabric, "1.20.1", Some("0.15.11"))
            .unwrap()
            .version,
        "0.15.11"
    );
    assert!(select_loader_version(&list, LoaderKind::Fabric, "1.20.1", Some("9.9.9")).is_err());

    assert_eq!(
        normalize_loader_version(LoaderKind::Forge, "1.20.1", "1.20.1-47.2.0"),
        "47.2.0"
    );
    assert_eq!(
        normalize_loader_version(LoaderKind::NeoForge, "1.20.2", "neoforge-20.2.93"),
        "20.2.93"
    );
    assert_eq!(
        normalize_loader_version(LoaderKind::Fabric, "1.20.1", " 0.15.11 "),
        "0.15.11"
    );
}

#[test]
fn versions_et_stabilite() {
    assert!(is_stable_loader_version("0.15.11"));
    assert!(!is_stable_loader_version("0.20.0-beta.9"));
    assert!(!is_stable_loader_version("0.20.0-alpha.1"));
    assert!(!is_stable_loader_version("20.2.93+snapshot-1"));
    assert_eq!(
        compare_versions("0.15.11", "0.15.9"),
        std::cmp::Ordering::Greater
    );
    assert_eq!(
        compare_versions("47.2.0", "47.10.0"),
        std::cmp::Ordering::Less
    );
    assert_eq!(
        compare_versions("20.2.93", "20.2.93-beta"),
        std::cmp::Ordering::Greater
    );
    assert_eq!(
        compare_versions("1.20", "1.20.0"),
        std::cmp::Ordering::Equal
    );
}

#[test]
fn url_des_installateurs() {
    let (url, file) = installer_url(LoaderKind::Forge, "1.20.1", "1.20.1-47.2.0").unwrap();
    assert_eq!(
        url,
        "https://maven.minecraftforge.net/net/minecraftforge/forge/1.20.1-47.2.0/forge-1.20.1-47.2.0-installer.jar"
    );
    assert_eq!(file, "forge-1.20.1-47.2.0-installer.jar");

    let (url, file) = installer_url(LoaderKind::NeoForge, "1.20.2", "20.2.93").unwrap();
    assert_eq!(
        url,
        "https://maven.neoforged.net/releases/net/neoforged/neoforge/20.2.93/neoforge-20.2.93-installer.jar"
    );
    assert_eq!(file, "neoforge-20.2.93-installer.jar");
    assert!(installer_url(LoaderKind::Fabric, "1.20.1", "0.15.11").is_err());
}

#[test]
fn parsing_et_plan_des_processeurs_forge() {
    let profile = parse_install_profile(&fixture("forge_install_profile.json")).unwrap();
    assert_eq!(profile.version, "1.20.1-forge-47.2.0");
    assert_eq!(profile.minecraft, "1.20.1");
    assert_eq!(profile.profile, "forge");
    assert!(!profile.processors.is_empty());
    assert!(profile.data.contains_key("MAPPINGS"));

    let dir = tempfile::tempdir().unwrap();
    let paths = LauncherPaths::new(dir.path());
    let installer = dir.path().join("installateur.jar");
    let mc_jar = paths.client_jar("1.20.1");
    let steps = processor_plan(&profile, "client", &paths, &mc_jar, &installer).unwrap();
    assert_eq!(steps.len(), 2);
    let libraries = paths.libraries_dir().to_string_lossy().to_string();
    assert!(steps.iter().all(|s| s.jar.starts_with(&libraries)));
    assert!(steps.iter().all(|s| !s.args.iter().any(|a| a == "{SIDE}")));
    assert!(steps
        .iter()
        .any(|s| s.args.windows(2).any(|w| w == ["--side", "client"])));
    assert!(steps.iter().all(|s| !s.classpath.is_empty()));

    let server_steps = processor_plan(&profile, "server", &paths, &mc_jar, &installer).unwrap();
    assert_eq!(server_steps.len(), 3);
    assert!(server_steps
        .iter()
        .any(|s| s.args.iter().any(|a| a.contains("data/run.sh"))));
    assert!(processor_plan(&profile, "demo", &paths, &mc_jar, &installer).is_err());
}

#[test]
fn detection_du_profil_genere() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let expected = root.join("versions/1.20.1-forge-47.2.0/1.20.1-forge-47.2.0.json");
    std::fs::create_dir_all(expected.parent().unwrap()).unwrap();
    std::fs::write(
        &expected,
        r#"{"id":"1.20.1-forge-47.2.0","inheritsFrom":"1.20.1","mainClass":"X"}"#,
    )
    .unwrap();
    assert_eq!(
        find_generated_profile(root, "1.20.1", LoaderKind::Forge, "1.20.1-forge-47.2.0").unwrap(),
        expected
    );

    // Le chemin attendu manque : la recherche par contenu prend le relais.
    let fallback = root.join("versions/forge-47.2.0/forge-47.2.0.json");
    std::fs::create_dir_all(fallback.parent().unwrap()).unwrap();
    std::fs::write(
        &fallback,
        r#"{"id":"forge-47.2.0","inheritsFrom":"1.20.1","mainClass":"X"}"#,
    )
    .unwrap();
    assert_eq!(
        find_generated_profile(root, "1.20.1", LoaderKind::Forge, "absent").unwrap(),
        fallback
    );

    // Un profil d'une autre version de MC est ignoré.
    assert!(find_generated_profile(root, "1.21.1", LoaderKind::Forge, "absent").is_err());
}

#[test]
fn verification_des_bibliotheques() {
    let dir = tempfile::tempdir().unwrap();
    let paths = LauncherPaths::new(dir.path());
    let path = paths.version_json("test-loader");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let version = r#"{
        "id":"test-loader",
        "inheritsFrom":"1.20.1",
        "mainClass":"net.fabricmc.loader.impl.launch.knot.KnotClient",
        "libraries":[{"name":"net.fabricmc:fabric-loader:0.15.11","url":"https://maven.fabricmc.net/"}]
    }"#;
    std::fs::write(&path, version).unwrap();

    let verification = verify_loader(&paths, "test-loader").unwrap();
    assert_eq!(verification.inherits_from, "1.20.1");
    assert!(!verification.is_complete());
    assert_eq!(verification.missing_libraries.len(), 1);

    let lib = verification.missing_libraries[0].clone();
    std::fs::create_dir_all(lib.parent().unwrap()).unwrap();
    std::fs::write(&lib, b"jar").unwrap();
    assert!(verify_loader(&paths, "test-loader").unwrap().is_complete());
}

#[test]
fn profil_de_launcher_minimal_pour_installateur() {
    let dir = tempfile::tempdir().unwrap();
    let path = ensure_launcher_profiles(dir.path()).unwrap();
    assert!(path.is_file());
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("\"profiles\""));
    // Un fichier existant est préservé tel quel.
    std::fs::write(&path, "{\"profiles\":{\"x\":{}}}").unwrap();
    ensure_launcher_profiles(dir.path()).unwrap();
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "{\"profiles\":{\"x\":{}}}"
    );
}

#[test]
fn materialisation_des_chemins_forge() {
    let dir = tempfile::tempdir().unwrap();
    let paths = LauncherPaths::new(dir.path());
    let mut version: launcher_core::meta::VersionJson = serde_json::from_str(
        r#"{
            "id":"forge",
            "inheritsFrom":"1.20.1",
            "mainClass":"X",
            "arguments":{
                "jvm":[
                    "-DlibraryDirectory=${library_directory}",
                    "-p",
                    "${library_directory}/a.jar${classpath_separator}${library_directory}/b.jar"
                ],
                "game":["--launchTarget","forgeclient"]
            }
        }"#,
    )
    .unwrap();
    materialize_launch_paths(&mut version, &paths);
    let args = version.arguments.unwrap();
    let joined = format!("{:?}", args.jvm);
    assert!(!joined.contains("${library_directory}"));
    assert!(!joined.contains("${classpath_separator}"));
    assert!(joined.contains("a.jar:") || joined.contains("a.jar;"));
}

#[test]
fn kinds_et_identifiants() {
    assert_eq!(LoaderKind::parse("neo-forge"), Some(LoaderKind::NeoForge));
    assert_eq!("FABRIC".parse::<LoaderKind>().unwrap(), LoaderKind::Fabric);
    assert!("inconnu".parse::<LoaderKind>().is_err());
    assert_eq!(LoaderKind::Quilt.to_string(), "quilt");
    assert!(LoaderKind::Fabric.is_meta_profile());
    assert!(!LoaderKind::Forge.is_meta_profile());
}

#[test]
fn profils_et_champs_loader_d_instance() {
    assert_eq!(
        loader_profile_id("1.20.1", LoaderKind::Fabric, "0.16.9"),
        "1.20.1-fabric-0.16.9"
    );
    assert_eq!(
        loader_profile_id("1.20.1", LoaderKind::Forge, "47.2.0"),
        "1.20.1-forge-47.2.0"
    );
    assert_eq!(
        parse_instance_loader("fabric 0.16.9"),
        Some((LoaderKind::Fabric, "0.16.9".to_string()))
    );
    assert_eq!(
        parse_instance_loader("neoforge 20.2.93"),
        Some((LoaderKind::NeoForge, "20.2.93".to_string()))
    );
    assert_eq!(parse_instance_loader("vanilla"), None);
    assert_eq!(parse_instance_loader("fabric"), None);
    assert_eq!(parse_instance_loader("inconnu 1.0"), None);
}

#[tokio::test]
async fn refus_des_identifiants_dangereux() {
    let dir = tempfile::tempdir().unwrap();
    let paths = LauncherPaths::new(dir.path());
    let progress = std::sync::Arc::new(launcher_core::download::NoProgress);
    // L'installation échoue avant tout accès réseau.
    let result = install_loader(
        &paths,
        "../evil",
        "1.20.1",
        LoaderKind::Fabric,
        Some("0.15.11"),
        progress,
    )
    .await;
    assert!(result.is_err());
    assert!(!Path::new("../evil").exists());
}
