//! Golden test : la ligne de commande complète pour Minecraft 1.20.1 doit
//! correspondre exactement à la référence figée
//! `tests/fixtures/expected_command_1.20.1.txt`.
//!
//! Ce test couvre d'un coup : sélection des bibliothèques (rules Linux),
//! classpath, ordre des arguments JVM/jeu, substitution de **toutes** les
//! variables et mode hors ligne (UUID v3, jeton `0`, `userType legacy`).
//!
//! Pour régénérer la référence :
//! `cargo run -p launcher-core --example golden_plan > crates/launcher-core/tests/fixtures/expected_command_1.20.1.txt`

use std::path::Path;

use launcher_core::instance::Instance;
use launcher_core::launch::{build_launch_plan, LaunchPlan};
use launcher_core::meta::rules::{Features, OsEnv};
use launcher_core::meta::VersionJson;
use launcher_core::LauncherPaths;

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

/// Construit le plan de référence (identique à l'exemple `golden_plan`).
fn golden_plan() -> LaunchPlan {
    let version =
        VersionJson::from_json_str(&fixture("1.20.1.json"), std::path::Path::new("1.20.1.json"))
            .unwrap();

    let paths = LauncherPaths::new("/data");
    let instance = Instance {
        memory_mb: 4096,
        width: 1280,
        height: 720,
        offline_username: "Steve".to_string(),
        ..Instance::default()
    };

    let env = OsEnv::new("linux", "x86_64", None);
    let features = Features {
        has_custom_resolution: true,
        ..Features::default()
    };

    build_launch_plan(
        &paths,
        &instance,
        &version,
        &env,
        &features,
        Path::new("java"),
        None,
    )
    .unwrap()
}

#[test]
fn ligne_de_commande_complete_1_20_1() {
    let plan = golden_plan();
    let expected = fixture("expected_command_1.20.1.txt");
    let expected = expected.trim_end();

    assert_eq!(
        plan.command_line(),
        expected,
        "\n--- obtenu ---\n{}\n--- attendu ---\n{}\n",
        plan.command_line(),
        expected
    );
    assert!(
        plan.warnings.is_empty(),
        "aucune variable inconnue attendue"
    );
}

#[test]
fn proprietes_essentielles_du_plan() {
    let plan = golden_plan();

    // Aucun argument réservé à un autre OS.
    assert!(!plan.args.iter().any(|a| a == "-XstartOnFirstThread"));
    assert!(!plan.args.iter().any(|a| a.contains("HeapDumpPath")));
    assert!(!plan.args.iter().any(|a| a == "-Xss1M"));

    // Mémoire depuis l'instance.
    assert!(plan.args.contains(&"-Xmx4096M".to_string()));
    assert!(plan.args.contains(&"-Xms512M".to_string()));

    // Natives et classpath.
    let cp_pos = plan.args.iter().position(|a| a == "-cp").unwrap();
    assert_eq!(
        plan.args[cp_pos - 1],
        format!(
            "-Dminecraft.launcher.version={}",
            env!("CARGO_PKG_VERSION")
        )
    );
    assert_eq!(
        plan.classpath.len(),
        53,
        "52 bibliothèques Linux + client.jar"
    );
    assert!(plan
        .classpath
        .last()
        .unwrap()
        .ends_with("versions/1.20.1/1.20.1.jar"));
    assert!(plan.classpath.iter().any(|p| p
        .to_string_lossy()
        .contains("lwjgl-3.3.1-natives-linux.jar")));
    assert!(!plan
        .classpath
        .iter()
        .any(|p| p.to_string_lossy().contains("natives-windows")));
    assert!(!plan
        .classpath
        .iter()
        .any(|p| p.to_string_lossy().contains("natives-macos")));

    // Arguments de jeu : substitution complète, mode hors ligne.
    let idx = |flag: &str| plan.args.iter().position(|a| a == flag).unwrap();
    assert_eq!(plan.args[idx("--username") + 1], "Steve");
    assert_eq!(plan.args[idx("--version") + 1], "1.20.1");
    assert_eq!(
        plan.args[idx("--gameDir") + 1],
        "/data/instances/1.20.1/game"
    );
    assert_eq!(plan.args[idx("--assetsDir") + 1], "/data/assets");
    assert_eq!(plan.args[idx("--assetIndex") + 1], "5");
    assert_eq!(
        plan.args[idx("--uuid") + 1],
        "5627dd98e6be3c21b8a8e92344183641",
        "UUID v3 dérivé de OfflinePlayer:Steve"
    );
    assert_eq!(plan.args[idx("--accessToken") + 1], "0");
    assert_eq!(plan.args[idx("--userType") + 1], "legacy");
    assert_eq!(plan.args[idx("--versionType") + 1], "release");
    assert_eq!(plan.args[idx("--width") + 1], "1280");
    assert_eq!(plan.args[idx("--height") + 1], "720");

    // Le main class précède les arguments de jeu.
    let main_pos = plan
        .args
        .iter()
        .position(|a| a == "net.minecraft.client.main.Main")
        .unwrap();
    assert!(main_pos > cp_pos);
    assert!(main_pos < idx("--username"));

    // Aucun placeholder non résolu dans la commande finale.
    assert!(
        !plan.command_line().contains("${"),
        "placeholders restants : {}",
        plan.command_line()
    );
}

#[test]
fn resolution_sans_placeholders_inconnus_1_6_4() {
    // Le format legacy `minecraftArguments` est converti puis substitué.
    let version =
        VersionJson::from_json_str(&fixture("1.6.4.json"), std::path::Path::new("1.6.4.json"))
            .unwrap();
    let resolved = launcher_core::meta::resolve::merge_chain(&[version]).unwrap();

    let paths = LauncherPaths::new("/data");
    let instance = Instance {
        offline_username: "Notch".to_string(),
        ..Instance::default()
    };
    let env = OsEnv::new("linux", "x86_64", None);

    let plan = build_launch_plan(
        &paths,
        &instance,
        &resolved,
        &env,
        &Features::default(),
        Path::new("java"),
        None,
    )
    .unwrap();
    assert!(
        plan.args.iter().any(|a| a == "--username"),
        "args générés : {:?}",
        plan.args
    );
    let idx = |flag: &str| plan.args.iter().position(|a| a == flag).unwrap();
    assert_eq!(plan.args[idx("--username") + 1], "Notch");
    // Le format legacy utilise --session ${auth_session} (et non --uuid/--accessToken).
    assert_eq!(plan.args[idx("--session") + 1], "0");
    assert_eq!(plan.args[idx("--version") + 1], "1.6.4");
    // ${auth_session} et ${game_assets} sont couverts.
    assert!(plan.args.iter().any(|a| a == "/data/assets"));
    assert!(
        !plan.command_line().contains("${"),
        "placeholders restants : {}",
        plan.command_line()
    );
    // Les natives LWJGL 2 font partie des téléchargements (pas du classpath).
    assert!(plan
        .classpath
        .iter()
        .all(|p| !p.to_string_lossy().contains("natives")));
}
