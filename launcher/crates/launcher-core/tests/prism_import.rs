//! Tests d'intégration de l'import complet d'une installation Prism Launcher.

use std::path::{Path, PathBuf};

use launcher_core::instance::Instance;
use launcher_core::instances::{InstanceManager, NewInstance};
use launcher_core::paths::LauncherPaths;
use launcher_core::prism::{PrismInstallation, PrismManagedPack};

const ICON_WEBP: &[u8] = b"RIFF\x00\x00\x00\x00WEBPfake";
const ICON_PNG: &[u8] = b"\x89PNG\r\n\x1a\nfake";

fn write_file(root: &Path, relative: &str, content: impl AsRef<[u8]>) {
    let path = root.join(relative);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, content).unwrap();
}

struct Fixture {
    base_temp: tempfile::TempDir,
    base: PathBuf,
    root: PathBuf,
}

fn build_fixture() -> Fixture {
    let base_temp = tempfile::tempdir().unwrap();
    let base = base_temp.path().to_path_buf();
    let root = base.join("PrismLauncher");
    std::fs::create_dir_all(root.join("instances")).unwrap();

    write_file(
        &root,
        "prismlauncher.cfg",
        "[General]\nLanguage=fr\nIconsDir=icons\nJavaPath=\nMaxMemAlloc=4096\nMinecraftWinWidth=1024\nMinecraftWinHeight=768\n\n[Extra]\nDummy=1\n",
    );
    write_file(
        &root,
        "instgroups.json",
        r#"{"formatVersion":"1","groups":{"Survie":{"instances":["Fabric Pack"]}}}"#,
    );
    write_file(&root, "icons/my_icon.webp", ICON_WEBP);
    write_file(&root, "icons/neo_icon.png", ICON_PNG);

    // Instance 1 : Fabric 1.20.1, groupe via instgroups, icône WebP, JavaPath,
    // mémoire/arguments/notes, contenu moderne `minecraft/`.
    write_file(
        &root,
        "instances/Fabric Pack/instance.cfg",
        "[General]\nname=Pack Fabric 1.20.1\ngroup=AncienGroupe\nnotes=Notes de survie\nMaxMemAlloc=6144\nJvmArgs=-XX:+UseG1GC -Dfoo=\"bar baz\"\nMinecraftArgs=--quickPlaySingleplayer \"Mon Monde\"\nMinecraftWinWidth=1920\nMinecraftWinHeight=1080\nJavaPath=/opt/jdk21/bin/java\nOverrideJavaLocation=true\niconKey=my_icon\nlastLaunchTime=1700000000123\nManagedPack=false\n",
    );
    write_file(
        &root,
        "instances/Fabric Pack/mmc-pack.json",
        r#"{"formatVersion":1,"components":[
            {"uid":"net.minecraft","version":"1.20.1"},
            {"uid":"net.fabricmc.fabric-loader","version":"0.15.11"}
        ]}"#,
    );
    write_file(
        &root,
        "instances/Fabric Pack/minecraft/mods/sodium.jar",
        b"jar",
    );
    write_file(
        &root,
        "instances/Fabric Pack/minecraft/config/a.toml",
        b"cfg",
    );
    write_file(
        &root,
        "instances/Fabric Pack/minecraft/saves/monde/level.dat",
        b"world",
    );
    write_file(&root, "instances/Fabric Pack/minecraft/options.txt", b"opt");
    // Secrets, logs et rapports de crash qui ne doivent jamais être copiés.
    write_file(
        &root,
        "instances/Fabric Pack/minecraft/launcher_accounts.json",
        b"secret",
    );
    write_file(
        &root,
        "instances/Fabric Pack/minecraft/launcher_profiles.json",
        b"secret",
    );
    write_file(&root, "instances/Fabric Pack/minecraft/usercount", b"1");
    write_file(
        &root,
        "instances/Fabric Pack/minecraft/logs/latest.log",
        b"log",
    );
    write_file(
        &root,
        "instances/Fabric Pack/minecraft/logs/debug.log",
        b"log",
    );
    write_file(
        &root,
        "instances/Fabric Pack/minecraft/crash-reports/crash.txt",
        b"crash",
    );
    // Dossier de modpack géré à ne pas recopier.
    write_file(
        &root,
        "instances/Fabric Pack/mrpack/modrinth.index.json",
        b"{}",
    );

    // Instance 2 : NeoForge avec ManagedPack Modrinth, icône PNG et contenu
    // MultiMC/ancien `.minecraft/`. Largeur fournie, hauteur absente → 720.
    write_file(
        &root,
        "instances/Neo Pack/instance.cfg",
        "[General]\nname=Neo Pack\ngroup=Moddé\nnotes=Pack géré\nManagedPack=true\nManagedPackType=modrinth\nManagedPackID=abc123\nManagedPackName=Neo Modpack\nManagedPackURL=https://modrinth.com/modpack/abc123\nManagedPackVersionID=ver42\nManagedPackVersionName=1.2.3\niconKey=neo_icon\nMinecraftWinWidth=1600\nlastLaunchTime=invalide\n",
    );
    write_file(
        &root,
        "instances/Neo Pack/mmc-pack.json",
        r#"{"formatVersion":1,"components":[
            {"uid":"net.minecraft","version":"1.21.1"},
            {"uid":"net.neoforged","version":"21.1.77"}
        ]}"#,
    );
    write_file(
        &root,
        "instances/Neo Pack/.minecraft/mods/neoforge.jar",
        b"jar",
    );
    write_file(&root, "instances/Neo Pack/.minecraft/options.txt", b"opt");
    write_file(
        &root,
        "instances/Neo Pack/.minecraft/launcher_accounts.json",
        b"secret",
    );

    // Entrée invalide : instance.cfg absent.
    write_file(
        &root,
        "instances/Broken NoCfg/mmc-pack.json",
        r#"{"formatVersion":1,"components":[{"uid":"net.minecraft","version":"1.20.1"}]}"#,
    );
    write_file(&root, "instances/Broken NoCfg/minecraft/mods/x.jar", b"x");

    // Entrée invalide : mmc-pack.json illisible.
    write_file(
        &root,
        "instances/Broken BadPack/instance.cfg",
        "[General]\nname=Cassé\n",
    );
    write_file(
        &root,
        "instances/Broken BadPack/mmc-pack.json",
        "{ ceci n'est pas du JSON",
    );
    write_file(
        &root,
        "instances/Broken BadPack/.minecraft/options.txt",
        b"opt",
    );

    // Entrées à ignorer silencieusement.
    write_file(
        &root,
        "instances/.tmp-import-123/instance.cfg",
        "[General]\nname=Temp\n",
    );
    write_file(
        &root,
        "instances/.hidden/instance.cfg",
        "[General]\nname=Caché\n",
    );
    write_file(&root, "instances/not-an-instance/readme.txt", b"x");
    write_file(
        &root,
        "instances/instgroups.json",
        r#"{"formatVersion":"1","groups":{}}"#,
    );

    Fixture {
        base_temp,
        base,
        root,
    }
}

fn fresh_manager() -> (tempfile::TempDir, InstanceManager) {
    let dir = tempfile::tempdir().unwrap();
    let paths = LauncherPaths::new(dir.path());
    (dir, InstanceManager::new(paths))
}

#[test]
fn detection_racine_parent_groupe_icones_et_scan() {
    let fixture = build_fixture();

    // Détection depuis la racine elle-même.
    let installation = PrismInstallation::detect(&fixture.root).unwrap();
    assert_eq!(installation.root(), fixture.root.as_path());
    assert_eq!(
        installation.instances_dir(),
        fixture.root.join("instances").as_path()
    );
    assert_eq!(
        installation.icons_dir(),
        fixture.root.join("icons").as_path()
    );
    assert_eq!(installation.config_value("Language"), Some("fr"));
    assert!(installation
        .config()
        .keys()
        .all(|key| !key.starts_with('[')));
    assert_eq!(installation.group_for_folder("Fabric Pack"), Some("Survie"));
    assert_eq!(installation.group_for_folder("Neo Pack"), None);

    // Icônes : résolution par extension, refus des traversées/inconnues.
    assert_eq!(
        installation.resolve_icon("my_icon"),
        Some(fixture.root.join("icons/my_icon.webp"))
    );
    assert_eq!(
        installation.resolve_icon("neo_icon"),
        Some(fixture.root.join("icons/neo_icon.png"))
    );
    assert_eq!(installation.resolve_icon("../prismlauncher.cfg"), None);
    assert_eq!(installation.resolve_icon("inconnue"), None);
    assert_eq!(installation.resolve_icon(""), None);

    // Détection depuis le parent contenant PrismLauncher/instances.
    let from_parent = PrismInstallation::detect(&fixture.base).unwrap();
    assert_eq!(from_parent.root(), fixture.root.as_path());

    // Un dossier quelconque n'est pas une installation Prism.
    let other = tempfile::tempdir().unwrap();
    assert!(PrismInstallation::detect(other.path()).is_err());

    // Scan : deux valides (triées par dossier) et deux invalides explicites.
    let (infos, skipped) = installation.scan_instances().unwrap();
    let folders: Vec<&str> = infos.iter().map(|i| i.folder_name.as_str()).collect();
    assert_eq!(folders, vec!["Fabric Pack", "Neo Pack"]);
    assert_eq!(skipped.len(), 2);
    let skipped_names: Vec<&str> = skipped.iter().map(|s| s.name.as_str()).collect();
    assert!(skipped_names.contains(&"Broken NoCfg"));
    assert!(skipped_names.contains(&"Broken BadPack"));

    let fabric = &infos[0];
    assert_eq!(fabric.name, "Pack Fabric 1.20.1");
    assert_eq!(fabric.group, "Survie");
    assert_eq!(fabric.notes, "Notes de survie");
    assert_eq!(fabric.mc_version, "1.20.1");
    assert_eq!(fabric.loader, "fabric 0.15.11");
    assert_eq!(fabric.memory_mb, 6144);
    assert_eq!(fabric.width, 1920);
    assert_eq!(fabric.height, 1080);
    assert_eq!(fabric.jvm_args, vec!["-XX:+UseG1GC", "-Dfoo=bar baz"]);
    assert_eq!(
        fabric.game_args,
        vec!["--quickPlaySingleplayer", "Mon Monde"]
    );
    assert_eq!(fabric.icon_key.as_deref(), Some("my_icon"));
    assert_eq!(
        fabric.icon_path,
        Some(fixture.root.join("icons/my_icon.webp"))
    );
    assert_eq!(fabric.java_path, Some(PathBuf::from("/opt/jdk21/bin/java")));
    assert!(fabric.managed_pack.is_none());
    assert_eq!(fabric.last_used, 1_700_000_000);
    assert_eq!(
        fabric.game_source(),
        fixture.root.join("instances/Fabric Pack/minecraft")
    );

    let neo = &infos[1];
    assert_eq!(neo.name, "Neo Pack");
    assert_eq!(neo.group, "Moddé");
    assert_eq!(neo.mc_version, "1.21.1");
    assert_eq!(neo.loader, "neoforge 21.1.77");
    assert_eq!(neo.memory_mb, 4096);
    assert_eq!(neo.width, 1600);
    assert_eq!(neo.height, 768);
    assert!(neo.java_path.is_none());
    assert_eq!(neo.last_used, 0);
    assert_eq!(neo.icon_path, Some(fixture.root.join("icons/neo_icon.png")));
    assert_eq!(
        neo.managed_pack,
        Some(PrismManagedPack {
            kind: Some("modrinth".into()),
            id: Some("abc123".into()),
            name: Some("Neo Modpack".into()),
            version_id: Some("ver42".into()),
            version_name: Some("1.2.3".into()),
            url: Some("https://modrinth.com/modpack/abc123".into()),
        })
    );
    assert_eq!(
        neo.game_source(),
        fixture.root.join("instances/Neo Pack/.minecraft")
    );

    // Les raisons de skip sont lisibles et distinctes.
    for skip in &skipped {
        assert!(!skip.reason.is_empty());
        if skip.name == "Broken NoCfg" {
            assert!(
                skip.reason.contains("instance.cfg absent"),
                "{}",
                skip.reason
            );
        } else {
            assert!(skip.reason.contains("JSON"), "{}", skip.reason);
        }
    }

    // Une racine minimale (instances/ seule, sans cfg ni groupes) est détectée.
    let minimal = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(minimal.path().join("instances")).unwrap();
    let installation = PrismInstallation::detect(minimal.path()).unwrap();
    assert!(installation.config().is_empty());
    let (infos, skipped) = installation.scan_instances().unwrap();
    assert!(infos.is_empty());
    assert!(skipped.is_empty());

    drop(fixture.base_temp);
}

#[test]
fn import_en_masse_fidele_et_exclusions() {
    let fixture = build_fixture();
    let (_dir, manager) = fresh_manager();

    let report = manager.import_prism_installation(&fixture.root).unwrap();
    assert_eq!(report.imported.len(), 2, "rapport : {report:?}");
    assert_eq!(report.skipped.len(), 2, "rapport : {report:?}");

    // Résumé du rapport.
    let fabric_summary = report
        .imported
        .iter()
        .find(|entry| entry.name == "Pack Fabric 1.20.1")
        .expect("résumé Fabric absent");
    assert_eq!(fabric_summary.id, "pack-fabric-1.20.1");
    assert_eq!(fabric_summary.group, "Survie");
    assert_eq!(fabric_summary.loader, "fabric 0.15.11");
    assert_eq!(fabric_summary.mc_version, "1.20.1");
    assert_eq!(fabric_summary.icon.as_deref(), Some("icon.webp"));
    assert_eq!(fabric_summary.memory_mb, 6144);

    let neo_summary = report
        .imported
        .iter()
        .find(|entry| entry.name == "Neo Pack")
        .expect("résumé Neo absent");
    assert_eq!(neo_summary.id, "neo-pack");
    assert_eq!(neo_summary.group, "Moddé");
    assert_eq!(neo_summary.loader, "neoforge 21.1.77");
    assert_eq!(neo_summary.mc_version, "1.21.1");
    assert_eq!(neo_summary.icon.as_deref(), Some("icon.png"));

    // Instance Fabric : toutes les métadonnées et le contenu.
    let fabric = manager.load("pack-fabric-1.20.1").unwrap();
    assert_eq!(fabric.name, "Pack Fabric 1.20.1");
    assert_eq!(fabric.group, "Survie");
    assert_eq!(fabric.notes, "Notes de survie");
    assert_eq!(fabric.mc_version, "1.20.1");
    assert_eq!(fabric.loader, "fabric 0.15.11");
    assert_eq!(fabric.memory_mb, 6144);
    assert_eq!(fabric.width, 1920);
    assert_eq!(fabric.height, 1080);
    assert_eq!(fabric.jvm_args, vec!["-XX:+UseG1GC", "-Dfoo=bar baz"]);
    assert_eq!(
        fabric.game_args,
        vec!["--quickPlaySingleplayer", "Mon Monde"]
    );
    assert_eq!(fabric.icon.as_deref(), Some("icon.webp"));
    assert_eq!(fabric.last_used, 1_700_000_000);
    assert_eq!(fabric.java_path, Some(PathBuf::from("/opt/jdk21/bin/java")));
    assert!(fabric.managed_pack.is_none());

    let game = fabric.game_dir(manager.paths());
    assert!(game.join("mods/sodium.jar").is_file());
    assert!(game.join("config/a.toml").is_file());
    assert!(game.join("saves/monde/level.dat").is_file());
    assert!(game.join("options.txt").is_file());
    for forbidden in [
        "launcher_accounts.json",
        "launcher_profiles.json",
        "usercount",
        "logs/latest.log",
        "logs/debug.log",
        "crash-reports/crash.txt",
    ] {
        assert!(
            !game.join(forbidden).exists(),
            "fichier interdit copié : {forbidden}"
        );
    }
    let dest = manager.paths().instance_dir_for("pack-fabric-1.20.1");
    assert_eq!(std::fs::read(dest.join("icon.webp")).unwrap(), ICON_WEBP);
    assert!(!dest.join("mrpack").exists());
    assert!(!dest.join("instance.cfg").exists());
    assert!(!dest.join("mmc-pack.json").exists());
    assert!(dest.join("game").is_dir());

    // Instance NeoForge : ManagedPack, largeur/hauteur, icône PNG, contenu
    // `.minecraft/` copié dans `game/`.
    let neo = manager.load("neo-pack").unwrap();
    assert_eq!(neo.name, "Neo Pack");
    assert_eq!(neo.group, "Moddé");
    assert_eq!(neo.mc_version, "1.21.1");
    assert_eq!(neo.loader, "neoforge 21.1.77");
    assert_eq!(neo.memory_mb, 4096);
    assert_eq!(neo.width, 1600);
    assert_eq!(neo.height, 768);
    assert_eq!(neo.icon.as_deref(), Some("icon.png"));
    assert_eq!(neo.last_used, 0);
    assert!(neo.java_path.is_none());
    assert_eq!(
        neo.managed_pack,
        Some(PrismManagedPack {
            kind: Some("modrinth".into()),
            id: Some("abc123".into()),
            name: Some("Neo Modpack".into()),
            version_id: Some("ver42".into()),
            version_name: Some("1.2.3".into()),
            url: Some("https://modrinth.com/modpack/abc123".into()),
        })
    );
    let neo_game = neo.game_dir(manager.paths());
    assert!(neo_game.join("mods/neoforge.jar").is_file());
    assert!(neo_game.join("options.txt").is_file());
    assert!(!neo_game.join("launcher_accounts.json").exists());
    let neo_dest = manager.paths().instance_dir_for("neo-pack");
    assert_eq!(std::fs::read(neo_dest.join("icon.png")).unwrap(), ICON_PNG);
    assert!(!neo_dest.join(".minecraft").exists());

    // Les entrées ignorées mentionnent les instances invalides, jamais les
    // dossiers cachés ou non-instances.
    let skipped_names: Vec<&str> = report.skipped.iter().map(|s| s.name.as_str()).collect();
    assert!(skipped_names.contains(&"Broken NoCfg"));
    assert!(skipped_names.contains(&"Broken BadPack"));
    assert!(!skipped_names.contains(&".tmp-import-123"));
    assert!(!skipped_names.contains(&".hidden"));
    assert!(!skipped_names.contains(&"not-an-instance"));
    assert_eq!(manager.list().unwrap().len(), 2);

    drop(fixture.base_temp);
}

#[test]
fn import_unitaire_groupe_icone_metadonnees_et_retrocompat() {
    let fixture = build_fixture();
    let (_dir, manager) = fresh_manager();

    // Depuis une instance située sous <racine>/instances : groupe instgroups,
    // icône icons/, métadonnées complètes.
    let fabric_dir = fixture.root.join("instances/Fabric Pack");
    let fabric = manager.import_prism(&fabric_dir, None).unwrap();
    assert_eq!(fabric.id, "pack-fabric-1.20.1");
    assert_eq!(fabric.name, "Pack Fabric 1.20.1");
    assert_eq!(fabric.group, "Survie");
    assert_eq!(fabric.mc_version, "1.20.1");
    assert_eq!(fabric.loader, "fabric 0.15.11");
    assert_eq!(fabric.memory_mb, 6144);
    assert_eq!(fabric.width, 1920);
    assert_eq!(fabric.height, 1080);
    assert_eq!(fabric.icon.as_deref(), Some("icon.webp"));
    assert_eq!(fabric.last_used, 1_700_000_000);
    assert_eq!(fabric.java_path, Some(PathBuf::from("/opt/jdk21/bin/java")));
    assert_eq!(
        std::fs::read(
            manager
                .paths()
                .instance_dir_for("pack-fabric-1.20.1")
                .join("icon.webp")
        )
        .unwrap(),
        ICON_WEBP
    );
    let game = fabric.game_dir(manager.paths());
    assert!(game.join("mods/sodium.jar").is_file());
    assert!(!game.join("launcher_accounts.json").exists());

    // Neo Pack avec nom explicite : le nom change, les métadonnées restent.
    let neo_dir = fixture.root.join("instances/Neo Pack");
    let neo = manager.import_prism(&neo_dir, Some("Neo Renommé")).unwrap();
    assert_eq!(neo.id, "neo-renomme");
    assert_eq!(neo.name, "Neo Renommé");
    assert_eq!(neo.group, "Moddé");
    assert!(neo.managed_pack.is_some());
    assert_eq!(neo.icon.as_deref(), Some("icon.png"));

    // Import unitaire rétrocompatible : dossier isolé hors installation Prism,
    // `icon.png` local, groupe dans instance.cfg, `.minecraft/`.
    let plain = tempfile::tempdir().unwrap();
    write_file(
        plain.path(),
        "instance.cfg",
        "[General]\nname=Pack Isolé\ngroup=Local\nMaxMemAlloc=4096\niconKey=default\n",
    );
    write_file(
        plain.path(),
        "mmc-pack.json",
        r#"{"formatVersion":1,"components":[
            {"uid":"net.minecraft","version":"1.20.1"},
            {"uid":"org.quiltmc.quilt-loader","version":"0.26.0"}
        ]}"#,
    );
    write_file(plain.path(), ".minecraft/mods/a.jar", b"a");
    write_file(plain.path(), "icon.png", ICON_PNG);
    write_file(plain.path(), ".minecraft/launcher_accounts.json", b"secret");

    let isolated = manager.import_prism(plain.path(), None).unwrap();
    assert_eq!(isolated.id, "pack-isole");
    assert_eq!(isolated.name, "Pack Isolé");
    assert_eq!(isolated.group, "Local");
    assert_eq!(isolated.loader, "quilt 0.26.0");
    assert_eq!(isolated.mc_version, "1.20.1");
    assert_eq!(isolated.memory_mb, 4096);
    assert_eq!(isolated.height, 720);
    assert_eq!(isolated.icon.as_deref(), Some("icon.png"));
    assert_eq!(
        std::fs::read(
            manager
                .paths()
                .instance_dir_for("pack-isole")
                .join("icon.png")
        )
        .unwrap(),
        ICON_PNG
    );
    let game = isolated.game_dir(manager.paths());
    assert!(game.join("mods/a.jar").is_file());
    assert!(!game.join("launcher_accounts.json").exists());

    drop(fixture.base_temp);
}

#[test]
fn persistance_json_aller_retour_des_nouveaux_champs() {
    let (_dir, manager) = fresh_manager();
    manager.create(NewInstance::named("Persistance")).unwrap();
    let managed = PrismManagedPack {
        kind: Some("modrinth".into()),
        id: Some("packid".into()),
        name: Some("Pack Persisté".into()),
        version_id: Some("vid".into()),
        version_name: Some("2.0.0".into()),
        url: Some("https://modrinth.com/modpack/packid".into()),
    };
    manager
        .update("persistance", |instance| {
            instance.java_path = Some(PathBuf::from("/usr/lib/jvm/java-21/bin/java"));
            instance.managed_pack = Some(managed.clone());
            instance.width = 1920;
            instance.height = 1080;
            instance.game_args = vec!["--demo".into()];
        })
        .unwrap();

    let dir = manager.paths().instance_dir_for("persistance");
    let json = std::fs::read_to_string(dir.join("instance.json")).unwrap();
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(
        value.get("java_path").and_then(|v| v.as_str()),
        Some("/usr/lib/jvm/java-21/bin/java")
    );
    assert_eq!(
        value.pointer("/managed_pack/kind").and_then(|v| v.as_str()),
        Some("modrinth")
    );
    assert_eq!(
        value
            .pointer("/managed_pack/version_id")
            .and_then(|v| v.as_str()),
        Some("vid")
    );

    let loaded = Instance::load_from_dir(&dir).unwrap();
    assert_eq!(
        loaded.java_path,
        Some(PathBuf::from("/usr/lib/jvm/java-21/bin/java"))
    );
    assert_eq!(loaded.managed_pack, Some(managed));
    assert_eq!(loaded.width, 1920);
    assert_eq!(loaded.height, 1080);
    assert_eq!(loaded.game_args, vec!["--demo".to_string()]);

    // Ancien JSON sans les nouveaux champs : lecture rétrocompatible.
    let legacy = tempfile::tempdir().unwrap();
    let legacy_dir = legacy.path().join("instances/1.20.1");
    std::fs::create_dir_all(&legacy_dir).unwrap();
    std::fs::write(
        legacy_dir.join("instance.json"),
        r#"{"memory_mb":3072,"width":1280,"height":720,"jvm_args":[],"game_args":[],"offline_username":"Alex","dir":"game"}"#,
    )
    .unwrap();
    let old = Instance::load_from_dir(&legacy_dir).unwrap();
    assert!(old.java_path.is_none());
    assert!(old.managed_pack.is_none());
}

#[cfg(unix)]
#[test]
fn icone_lien_symbolique_refusee() {
    let fixture = build_fixture();
    let installation = PrismInstallation::detect(&fixture.root).unwrap();
    let link = fixture.root.join("icons/evil.png");
    let target = fixture.root.join("prismlauncher.cfg");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    assert_eq!(installation.resolve_icon("evil"), None);
    // Une icône réelle reste résolue.
    assert!(installation.resolve_icon("neo_icon").is_some());
    drop(fixture.base_temp);
}
