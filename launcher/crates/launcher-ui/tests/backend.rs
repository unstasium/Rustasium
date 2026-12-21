//! Tests d'intégration du backend : canal de messages, instance, réglages.
//!
//! Ces tests tournent **sans affichage** (contexte egui par défaut) et
//! vérifient que l'interface reçoit bien ses messages par le canal.

use std::time::{Duration, Instant};

use launcher_core::game_options::{ChatVisibility, GameOptions, GraphicsMode};
use launcher_core::instance::Instance;
use launcher_core::instances::{InstanceManager, NewInstance};
use launcher_core::paths::LauncherPaths;
use launcher_core::settings::LauncherSettings;
use launcher_ui::backend::{Backend, UiMessage, UiProgress, UpdateReporter};
use launcher_ui::state::{GameOptionsForm, ImportKind, ModsKind};

/// Attend un message satisfaisant le prédicat (avec délai maximal).
fn wait_for<F>(backend: &mut Backend, predicate: F, timeout: Duration) -> Option<UiMessage>
where
    F: Fn(&UiMessage) -> bool,
{
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        for message in backend.drain() {
            if predicate(&message) {
                return Some(message);
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    None
}

#[test]
fn enregistrement_de_l_instance_par_le_canal() {
    let dir = tempfile::tempdir().unwrap();
    let paths = LauncherPaths::new(dir.path());
    let instance = Instance {
        memory_mb: 4096,
        ..Instance::default()
    };

    let mut backend = Backend::new(egui::Context::default()).unwrap();
    backend.save_instance(paths.clone(), instance);
    let message = wait_for(
        &mut backend,
        |m| matches!(m, UiMessage::InstanceSaved(_)),
        Duration::from_secs(10),
    )
    .expect("aucune réponse InstanceSaved");
    assert!(matches!(message, UiMessage::InstanceSaved(Ok(()))));
    assert_eq!(Instance::load(&paths).unwrap().memory_mb, 4096);
}

#[test]
fn enregistrement_des_reglages_et_de_l_instance() {
    let dir = tempfile::tempdir().unwrap();
    let settings_path = dir.path().join("cfg/settings.json");
    let data_dir = dir.path().join("donnees");
    let mut backend = Backend::new(egui::Context::default()).unwrap();
    let settings = LauncherSettings {
        data_dir: Some(data_dir.clone()),
        language: launcher_core::settings::Language::En,
        ..Default::default()
    };
    let paths = LauncherPaths::new(&data_dir);
    let instance = Instance::default();
    backend.save_settings_and_instance(
        settings.clone(),
        Some(settings_path.clone()),
        instance,
        paths.clone(),
    );
    let message = wait_for(
        &mut backend,
        |m| matches!(m, UiMessage::SettingsSaved(_)),
        Duration::from_secs(10),
    )
    .expect("aucune réponse SettingsSaved");
    assert!(matches!(message, UiMessage::SettingsSaved(Ok(()))));
    let loaded = LauncherSettings::load_from(&settings_path).unwrap();
    assert_eq!(loaded, settings);
    assert!(paths.instance_json().is_file());
}

#[test]
fn chargement_de_compte_par_le_canal() {
    let dir = tempfile::tempdir().unwrap();
    let mut backend = Backend::new(egui::Context::default()).unwrap();
    backend.load_account(dir.path().to_path_buf());
    let message = wait_for(
        &mut backend,
        |m| matches!(m, UiMessage::AccountLoaded(_, _)),
        Duration::from_secs(10),
    )
    .expect("aucune réponse AccountLoaded");
    assert!(matches!(message, UiMessage::AccountLoaded(None, None)));
}

#[test]
fn progression_envoyee_sur_le_canal() {
    let (tx, rx) = std::sync::mpsc::channel();
    let progress = UiProgress::new(tx, None);
    use launcher_core::download::Progress;
    progress.start(10, 4096);
    progress.file_started("lib.jar");
    progress.file_done(
        "lib.jar",
        1024,
        launcher_core::download::DownloadOutcome::Downloaded,
    );
    progress.message("terminé");
    progress.finish();

    let events: Vec<_> = rx
        .try_iter()
        .filter_map(|m| match m {
            UiMessage::Progress(event) => Some(event),
            _ => None,
        })
        .collect();
    assert!(events.len() >= 4);
    let last = events.last().unwrap();
    assert_eq!(last.files_total, 10);
    assert_eq!(last.files_done, 1);
    assert_eq!(last.bytes_downloaded, 1024);
    assert_eq!(last.current, "lib.jar");
    assert!(last.finished);
}

#[test]
fn progression_de_mise_a_jour_envoyee() {
    let (tx, rx) = std::sync::mpsc::channel();
    let progress = UpdateReporter::new(tx, None);
    use launcher_core::download::Progress;
    progress.start(1, 4096);
    progress.file_started("update.zip");
    progress.file_done(
        "update.zip",
        2048,
        launcher_core::download::DownloadOutcome::Downloaded,
    );
    progress.finish();

    let events: Vec<_> = rx
        .try_iter()
        .filter_map(|m| match m {
            UiMessage::UpdateProgress(event) => Some(event),
            _ => None,
        })
        .collect();
    assert!(events.len() >= 4);
    let last = events.last().unwrap();
    assert_eq!(last.files_total, 1);
    assert_eq!(last.files_done, 1);
    assert_eq!(last.bytes_expected, 4096);
    assert_eq!(last.bytes_downloaded, 2048);
    assert_eq!(last.message, "update.zip");
}

/// Sert `body` sur toutes les requêtes GET d'un petit serveur local.
fn serve_body(body: Vec<u8>) -> String {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").expect("écoute locale");
    let addr = listener.local_addr().expect("adresse locale");
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut buffer = [0u8; 2048];
            let _ = stream.read(&mut buffer);
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(header.as_bytes());
            let _ = stream.write_all(&body);
            let _ = stream.flush();
        }
    });
    format!("http://{addr}/latest.json")
}

#[test]
fn verification_de_mise_a_jour_par_le_canal() {
    let manifest = format!(
        r#"{{"version":"9.9.9","url":"https://exemple.invalid/a.zip","sha256":"{}"}}"#,
        "a".repeat(64)
    );
    let url = serve_body(manifest.into_bytes());
    let mut backend = Backend::new(egui::Context::default()).unwrap();
    backend.check_update(env!("CARGO_PKG_VERSION").to_string(), url);

    let message = wait_for(
        &mut backend,
        |m| matches!(m, UiMessage::UpdateChecked(_)),
        Duration::from_secs(20),
    )
    .expect("aucune réponse UpdateChecked");
    match message {
        UiMessage::UpdateChecked(Ok(Some(info))) => {
            assert_eq!(info.manifest.version, "9.9.9");
        }
        other => panic!("message inattendu : {other:?}"),
    }
}

#[test]
fn cycle_multi_instances_par_le_canal() {
    let dir = tempfile::tempdir().unwrap();
    let paths = LauncherPaths::new(dir.path());
    let mut backend = Backend::new(egui::Context::default()).unwrap();

    backend.create_instance(
        paths.clone(),
        NewInstance {
            name: Some("Pack test".into()),
            mc_version: Some("1.20.1".into()),
            memory_mb: Some(4096),
            ..Default::default()
        },
        None,
    );
    let created = wait_for(
        &mut backend,
        |m| matches!(m, UiMessage::InstanceCreated(_)),
        Duration::from_secs(10),
    )
    .expect("aucune réponse InstanceCreated");
    let instance = match created {
        UiMessage::InstanceCreated(Ok(instance)) => instance,
        other => panic!("message inattendu : {other:?}"),
    };
    let id = instance.effective_id();
    assert!(paths.instance_json_for(&id).is_file());
    assert_eq!(instance.memory_mb, 4096);

    backend.rename_instance(paths.clone(), id.clone(), "Pack renommé".into());
    let renamed = wait_for(
        &mut backend,
        |m| matches!(m, UiMessage::InstanceRenamed(_)),
        Duration::from_secs(10),
    )
    .expect("aucune réponse InstanceRenamed");
    assert!(matches!(renamed, UiMessage::InstanceRenamed(Ok(_))));
    assert_eq!(
        InstanceManager::new(paths.clone()).load(&id).unwrap().name,
        "Pack renommé"
    );

    backend.duplicate_instance(paths.clone(), id.clone());
    let duplicated = wait_for(
        &mut backend,
        |m| matches!(m, UiMessage::InstanceCreated(_)),
        Duration::from_secs(10),
    )
    .expect("aucune réponse InstanceCreated (duplication)");
    let duplicate = match duplicated {
        UiMessage::InstanceCreated(Ok(instance)) => instance,
        other => panic!("message inattendu : {other:?}"),
    };
    assert_ne!(duplicate.effective_id(), id);
    assert_eq!(InstanceManager::new(paths.clone()).list().unwrap().len(), 2);

    let archive = dir.path().join("export").join("pack.zip");
    backend.export_instance(paths.clone(), id.clone(), archive.clone());
    let exported = wait_for(
        &mut backend,
        |m| matches!(m, UiMessage::InstanceExported(_)),
        Duration::from_secs(10),
    )
    .expect("aucune réponse InstanceExported");
    assert!(matches!(exported, UiMessage::InstanceExported(Ok(_))));
    assert!(archive.is_file());

    backend.import_instance(
        paths.clone(),
        ImportKind::Zip,
        archive,
        Some("Import test".into()),
        None,
    );
    let imported = wait_for(
        &mut backend,
        |m| matches!(m, UiMessage::InstanceImported(_)),
        Duration::from_secs(10),
    )
    .expect("aucune réponse InstanceImported");
    let imported = match imported {
        UiMessage::InstanceImported(Ok(instance)) => instance,
        other => panic!("message inattendu : {other:?}"),
    };
    assert_eq!(InstanceManager::new(paths.clone()).list().unwrap().len(), 3);

    backend.delete_instance(paths.clone(), imported.effective_id());
    let deleted = wait_for(
        &mut backend,
        |m| matches!(m, UiMessage::InstanceDeleted(_)),
        Duration::from_secs(10),
    )
    .expect("aucune réponse InstanceDeleted");
    assert!(matches!(deleted, UiMessage::InstanceDeleted(Ok(_))));
    assert_eq!(InstanceManager::new(paths.clone()).list().unwrap().len(), 2);
}

#[test]
fn scan_et_activation_des_mods_locaux_par_le_canal() {
    let dir = tempfile::tempdir().unwrap();
    let game = dir.path().join("game");
    std::fs::create_dir_all(game.join("mods")).unwrap();
    std::fs::write(game.join("mods/exemple.jar"), b"jar").unwrap();
    let mut backend = Backend::new(egui::Context::default()).unwrap();

    backend.scan_local_mods(game.clone());
    let snapshot = wait_for(
        &mut backend,
        |m| matches!(m, UiMessage::LocalMods(_)),
        Duration::from_secs(10),
    )
    .expect("aucune réponse LocalMods");
    match snapshot {
        UiMessage::LocalMods(Ok(snapshot)) => {
            assert_eq!(snapshot.mods.len(), 1);
            assert_eq!(snapshot.mods[0].file_name, "exemple.jar");
            assert!(snapshot.mods[0].enabled);
        }
        other => panic!("message inattendu : {other:?}"),
    }

    backend.local_mod_action(
        game.clone(),
        ModsKind::Mod,
        "exemple.jar".into(),
        Some(false),
    );
    let action = wait_for(
        &mut backend,
        |m| matches!(m, UiMessage::ModAction(_)),
        Duration::from_secs(10),
    )
    .expect("aucune réponse ModAction");
    assert!(matches!(action, UiMessage::ModAction(Ok(_))));
    assert!(game.join("mods/exemple.jar.disabled").is_file());

    backend.local_mod_action(
        game.clone(),
        ModsKind::Mod,
        "exemple.jar.disabled".into(),
        None,
    );
    let action = wait_for(
        &mut backend,
        |m| matches!(m, UiMessage::ModAction(_)),
        Duration::from_secs(10),
    )
    .expect("aucune réponse ModAction");
    assert!(matches!(action, UiMessage::ModAction(Ok(_))));
    assert!(!game.join("mods/exemple.jar.disabled").exists());
}

#[test]
fn contenu_mondes_captures_et_serveurs_par_le_canal() {
    let dir = tempfile::tempdir().unwrap();
    let game = dir.path().join("game");
    let backup_root = dir.path().join("backups/worlds/test");
    let world_dir = game.join("saves/Monde");
    std::fs::create_dir_all(&world_dir).unwrap();
    std::fs::write(world_dir.join("level.dat"), b"nbt").unwrap();
    std::fs::write(world_dir.join("data.bin"), b"donnees").unwrap();
    std::fs::create_dir_all(game.join("screenshots")).unwrap();
    std::fs::write(game.join("screenshots/shot.png"), b"png").unwrap();

    // Fichier initial avec un serveur visible et un serveur masqué à préserver.
    let mut initial = launcher_core::servers::ServerList::new();
    initial.add(launcher_core::servers::ServerEntry::new(
        "Existant",
        "exemple.net",
    ));
    initial.add_hidden(launcher_core::servers::ServerEntry::new(
        "Masque",
        "cache.net",
    ));
    launcher_core::servers::write_servers(&game.join("servers.dat"), &initial).unwrap();

    let mut backend = Backend::new(egui::Context::default()).unwrap();
    backend.load_content("inst".into(), game.clone(), backup_root.clone());
    let loaded = wait_for(
        &mut backend,
        |m| matches!(m, UiMessage::ContentLoaded(_)),
        Duration::from_secs(10),
    )
    .expect("aucune réponse ContentLoaded");
    match loaded {
        UiMessage::ContentLoaded(Ok(snapshot)) => {
            assert_eq!(snapshot.instance_id, "inst");
            assert!(snapshot.worlds_error.is_none());
            assert!(snapshot.screenshots_error.is_none());
            assert!(snapshot.servers_error.is_none());
            assert_eq!(snapshot.worlds.len(), 1);
            assert_eq!(snapshot.worlds[0].name, "Monde");
            assert!(snapshot.worlds[0].backups.is_empty());
            assert_eq!(snapshot.screenshots.len(), 1);
            assert_eq!(snapshot.screenshots[0].name, "shot.png");
            assert_eq!(snapshot.servers.len(), 1);
            assert_eq!(snapshot.servers[0].name, "Existant");
            assert_eq!(snapshot.servers[0].ip, "exemple.net");
            assert_eq!(snapshot.servers[0].index, 0);
        }
        other => panic!("message inattendu : {other:?}"),
    }

    // Sauvegarde ZIP du monde puis relecture de l'instantané.
    backend.backup_world(game.clone(), backup_root.clone(), "Monde".into());
    let action = wait_for(
        &mut backend,
        |m| matches!(m, UiMessage::ContentActionDone(_)),
        Duration::from_secs(10),
    )
    .expect("aucune réponse ContentActionDone (backup)");
    assert!(matches!(action, UiMessage::ContentActionDone(Ok(_))));

    backend.load_content("inst".into(), game.clone(), backup_root.clone());
    let loaded = wait_for(
        &mut backend,
        |m| matches!(m, UiMessage::ContentLoaded(_)),
        Duration::from_secs(10),
    )
    .expect("aucune réponse ContentLoaded (backup)");
    let backup_path = match loaded {
        UiMessage::ContentLoaded(Ok(snapshot)) => {
            assert_eq!(snapshot.worlds.len(), 1);
            assert_eq!(snapshot.worlds[0].backups.len(), 1);
            let backup = &snapshot.worlds[0].backups[0];
            assert!(backup.file_name.ends_with(".zip"));
            assert!(backup.size_bytes > 0);
            assert!(backup.path.is_file());
            backup.path.clone()
        }
        other => panic!("message inattendu : {other:?}"),
    };

    // Restauration : l'ancien monde est conservé dans un dossier caché.
    backend.restore_world_backup(game.clone(), backup_path.clone(), "Monde".into());
    let action = wait_for(
        &mut backend,
        |m| matches!(m, UiMessage::ContentActionDone(_)),
        Duration::from_secs(10),
    )
    .expect("aucune réponse ContentActionDone (restauration)");
    assert!(matches!(action, UiMessage::ContentActionDone(Ok(_))));
    assert!(game.join("saves/Monde/level.dat").is_file());
    let preserved = std::fs::read_dir(game.join("saves"))
        .unwrap()
        .filter_map(|entry| entry.ok())
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(".mcrs-avant-restauration")
        })
        .count();
    assert_eq!(preserved, 1);

    // Suppression de la sauvegarde ZIP.
    backend.delete_world_backup(backup_path.clone(), backup_root.clone());
    let action = wait_for(
        &mut backend,
        |m| matches!(m, UiMessage::ContentActionDone(_)),
        Duration::from_secs(10),
    )
    .expect("aucune réponse ContentActionDone (suppression backup)");
    assert!(matches!(action, UiMessage::ContentActionDone(Ok(_))));
    assert!(!backup_path.exists());

    // Suppression d'une capture d'écran.
    backend.delete_screenshot(game.clone(), "shot.png".into());
    let action = wait_for(
        &mut backend,
        |m| matches!(m, UiMessage::ContentActionDone(_)),
        Duration::from_secs(10),
    )
    .expect("aucune réponse ContentActionDone (capture)");
    assert!(matches!(action, UiMessage::ContentActionDone(Ok(_))));
    assert!(!game.join("screenshots/shot.png").exists());

    // Ajout puis suppression d'un serveur en préservant le serveur masqué.
    backend.add_server(game.clone(), "Nouveau".into(), "jeu.exemple.net".into());
    let action = wait_for(
        &mut backend,
        |m| matches!(m, UiMessage::ContentActionDone(_)),
        Duration::from_secs(10),
    )
    .expect("aucune réponse ContentActionDone (ajout serveur)");
    assert!(matches!(action, UiMessage::ContentActionDone(Ok(_))));
    let servers = launcher_core::servers::read_servers(&game.join("servers.dat")).unwrap();
    assert_eq!(servers.servers().len(), 2);
    assert_eq!(servers.servers()[1].name, "Nouveau");
    assert_eq!(servers.hidden_servers().len(), 1);
    assert_eq!(servers.hidden_servers()[0].name, "Masque");

    backend.remove_server(game.clone(), 0);
    let action = wait_for(
        &mut backend,
        |m| matches!(m, UiMessage::ContentActionDone(_)),
        Duration::from_secs(10),
    )
    .expect("aucune réponse ContentActionDone (suppression serveur)");
    assert!(matches!(action, UiMessage::ContentActionDone(Ok(_))));
    let servers = launcher_core::servers::read_servers(&game.join("servers.dat")).unwrap();
    assert_eq!(servers.servers().len(), 1);
    assert_eq!(servers.servers()[0].name, "Nouveau");
    assert_eq!(servers.hidden_servers().len(), 1);

    // Suppression d'un monde.
    backend.delete_world(game.clone(), "Monde".into());
    let action = wait_for(
        &mut backend,
        |m| matches!(m, UiMessage::ContentActionDone(_)),
        Duration::from_secs(10),
    )
    .expect("aucune réponse ContentActionDone (suppression monde)");
    assert!(matches!(action, UiMessage::ContentActionDone(Ok(_))));
    assert!(!game.join("saves/Monde").exists());
}

#[test]
fn contenu_serveurs_corrompus_et_erreurs_isolees() {
    let dir = tempfile::tempdir().unwrap();
    let game = dir.path().join("game");
    let backup_root = dir.path().join("backups/worlds/test");
    let world_dir = game.join("saves/Monde");
    std::fs::create_dir_all(&world_dir).unwrap();
    std::fs::write(world_dir.join("level.dat"), b"nbt").unwrap();
    std::fs::create_dir_all(game.join("screenshots")).unwrap();
    std::fs::write(game.join("screenshots/shot.png"), b"png").unwrap();
    std::fs::write(game.join("servers.dat"), b"pas du NBT").unwrap();

    let mut backend = Backend::new(egui::Context::default()).unwrap();
    backend.load_content("inst".into(), game.clone(), backup_root);
    let loaded = wait_for(
        &mut backend,
        |m| matches!(m, UiMessage::ContentLoaded(_)),
        Duration::from_secs(10),
    )
    .expect("aucune réponse ContentLoaded");
    match loaded {
        UiMessage::ContentLoaded(Ok(snapshot)) => {
            // L'erreur de servers.dat n'empêche pas le scan des mondes/captures.
            assert!(snapshot.servers_error.is_some());
            assert!(snapshot.servers.is_empty());
            assert_eq!(snapshot.worlds.len(), 1);
            assert_eq!(snapshot.screenshots.len(), 1);
            assert!(snapshot.worlds_error.is_none());
            assert!(snapshot.screenshots_error.is_none());
        }
        other => panic!("message inattendu : {other:?}"),
    }

    // Une action sur un fichier corrompu échoue proprement sans l'écraser.
    backend.add_server(game.clone(), "Test".into(), "exemple.net".into());
    let action = wait_for(
        &mut backend,
        |m| matches!(m, UiMessage::ContentActionDone(_)),
        Duration::from_secs(10),
    )
    .expect("aucune réponse ContentActionDone");
    assert!(matches!(action, UiMessage::ContentActionDone(Err(_))));
    assert_eq!(
        std::fs::read(game.join("servers.dat")).unwrap(),
        b"pas du NBT"
    );
}

#[test]
fn options_du_jeu_absentes_renvoient_les_defauts() {
    let dir = tempfile::tempdir().unwrap();
    let game = dir.path().join("game");
    std::fs::create_dir_all(&game).unwrap();
    let mut backend = Backend::new(egui::Context::default()).unwrap();

    backend.load_game_options(game.clone());
    let loaded = wait_for(
        &mut backend,
        |m| matches!(m, UiMessage::GameOptionsLoaded(_)),
        Duration::from_secs(10),
    )
    .expect("aucune réponse GameOptionsLoaded");
    match loaded {
        UiMessage::GameOptionsLoaded(Ok(snapshot)) => {
            assert_eq!(snapshot.path, game.join("options.txt"));
            assert!(!snapshot.exists);
            assert_eq!(snapshot.language, "en_us");
            assert_eq!(snapshot.render_distance, 12);
            assert_eq!(snapshot.simulation_distance, 12);
            assert_eq!(snapshot.graphics_mode, GraphicsMode::Fancy);
            assert!(!snapshot.fullscreen);
            assert_eq!(snapshot.max_fps, 120);
            assert_eq!(snapshot.fov, 70);
            assert_eq!(snapshot.gui_scale, 0);
            assert!(snapshot.pause_on_lost_focus);
            assert!(!snapshot.auto_jump);
            assert_eq!(snapshot.chat_visibility, ChatVisibility::Full);
            assert!(snapshot.resource_packs.is_empty());
            assert!(snapshot.incompatible_resource_packs.is_empty());
            assert_eq!(snapshot.option_count, 0);
            assert_eq!(snapshot.raw_lines, 0);
        }
        other => panic!("message inattendu : {other:?}"),
    }
    // Un chargement ne crée jamais le fichier.
    assert!(!game.join("options.txt").exists());

    // Sauvegarder les valeurs par défaut crée le fichier.
    backend.save_game_options(game.clone(), GameOptionsForm::default());
    let saved = wait_for(
        &mut backend,
        |m| matches!(m, UiMessage::GameOptionsSaved(_)),
        Duration::from_secs(10),
    )
    .expect("aucune réponse GameOptionsSaved");
    assert!(matches!(saved, UiMessage::GameOptionsSaved(Ok(_))));
    assert!(game.join("options.txt").is_file());

    backend.load_game_options(game.clone());
    let loaded = wait_for(
        &mut backend,
        |m| matches!(m, UiMessage::GameOptionsLoaded(_)),
        Duration::from_secs(10),
    )
    .expect("aucune réponse GameOptionsLoaded (relecture)");
    match loaded {
        UiMessage::GameOptionsLoaded(Ok(snapshot)) => {
            assert!(snapshot.exists);
            assert_eq!(snapshot.language, "en_us");
            assert_eq!(snapshot.render_distance, 12);
            assert!(snapshot.pause_on_lost_focus);
            assert_eq!(snapshot.option_count, 13);
            assert_eq!(snapshot.raw_lines, 0);
        }
        other => panic!("message inattendu : {other:?}"),
    }
}

#[test]
fn options_du_jeu_existantes_lues_avec_inconnues() {
    let dir = tempfile::tempdir().unwrap();
    let game = dir.path().join("game");
    std::fs::create_dir_all(&game).unwrap();
    let path = game.join("options.txt");
    std::fs::write(
        &path,
        "# commentaire conservé\n\
         version:3465\n\
         lang:fr_fr\n\
         renderDistance:16\n\
         simulationDistance:10\n\
         graphicsMode:2\n\
         fullscreen:true\n\
         maxFps:144\n\
         fov:0.5\n\
         guiScale:3\n\
         pauseOnLostFocus:false\n\
         autoJump:true\n\
         chatVisibility:2\n\
         resourcePacks:[\"vanilla\",\"file/Mon Pack.zip\"]\n\
         incompatibleResourcePacks:[\"file/Old Pack.zip\"]\n\
         inconnueCle:valeurInconnue\n\
         lastServer:play.example.net:25565\n",
    )
    .unwrap();
    let mut backend = Backend::new(egui::Context::default()).unwrap();
    backend.load_game_options(game.clone());
    let loaded = wait_for(
        &mut backend,
        |m| matches!(m, UiMessage::GameOptionsLoaded(_)),
        Duration::from_secs(10),
    )
    .expect("aucune réponse GameOptionsLoaded");
    match loaded {
        UiMessage::GameOptionsLoaded(Ok(snapshot)) => {
            assert_eq!(snapshot.path, path);
            assert!(snapshot.exists);
            assert_eq!(snapshot.language, "fr_fr");
            assert_eq!(snapshot.render_distance, 16);
            assert_eq!(snapshot.simulation_distance, 10);
            assert_eq!(snapshot.graphics_mode, GraphicsMode::Fabulous);
            assert!(snapshot.fullscreen);
            assert_eq!(snapshot.max_fps, 144);
            assert_eq!(snapshot.fov, 90);
            assert_eq!(snapshot.gui_scale, 3);
            assert!(!snapshot.pause_on_lost_focus);
            assert!(snapshot.auto_jump);
            assert_eq!(snapshot.chat_visibility, ChatVisibility::Hidden);
            assert_eq!(
                snapshot.resource_packs,
                vec!["vanilla".to_string(), "file/Mon Pack.zip".to_string()]
            );
            assert_eq!(
                snapshot.incompatible_resource_packs,
                vec!["file/Old Pack.zip"]
            );
            assert_eq!(snapshot.option_count, 16);
            assert_eq!(snapshot.raw_lines, 1);
        }
        other => panic!("message inattendu : {other:?}"),
    }
}

#[test]
fn options_du_jeu_sauvegarde_preserve_inconnues_et_lignes_brutes() {
    let dir = tempfile::tempdir().unwrap();
    let game = dir.path().join("game");
    std::fs::create_dir_all(&game).unwrap();
    let path = game.join("options.txt");
    std::fs::write(
        &path,
        "# commentaire conservé\n\
         statut:inconnu\n\
         lastServer:play.exemple.net:25565\n\
         lang:en_us\n\
         renderDistance:8\n",
    )
    .unwrap();
    let mut backend = Backend::new(egui::Context::default()).unwrap();
    backend.load_game_options(game.clone());
    let loaded = wait_for(
        &mut backend,
        |m| matches!(m, UiMessage::GameOptionsLoaded(_)),
        Duration::from_secs(10),
    )
    .expect("aucune réponse GameOptionsLoaded");
    let snapshot = match loaded {
        UiMessage::GameOptionsLoaded(Ok(snapshot)) => snapshot,
        other => panic!("message inattendu : {other:?}"),
    };
    assert!(snapshot.exists);
    assert_eq!(snapshot.option_count, 4);
    assert_eq!(snapshot.raw_lines, 1);

    let mut form = GameOptionsForm::from_snapshot(&snapshot);
    form.language = " fr_fr ".into();
    form.render_distance = 20;
    form.simulation_distance = 10;
    form.graphics_mode = GraphicsMode::Fast;
    form.fullscreen = true;
    form.max_fps = 144;
    form.fov = 90;
    form.gui_scale = 2;
    form.pause_on_lost_focus = false;
    form.auto_jump = true;
    form.chat_visibility = ChatVisibility::System;
    form.resource_packs = "vanilla, file/Mon Pack.zip\nfile/Autre.zip".into();
    form.incompatible_resource_packs = "file/Old Pack.zip".into();

    backend.save_game_options(game.clone(), form);
    let saved = wait_for(
        &mut backend,
        |m| matches!(m, UiMessage::GameOptionsSaved(_)),
        Duration::from_secs(10),
    )
    .expect("aucune réponse GameOptionsSaved");
    assert!(matches!(saved, UiMessage::GameOptionsSaved(Ok(_))));

    let options = GameOptions::load(&path).unwrap();
    // Options inconnues, ligne brute et ordre d'origine préservés.
    assert_eq!(options.get("statut"), Some("inconnu"));
    assert_eq!(options.get("lastServer"), Some("play.exemple.net:25565"));
    assert_eq!(
        options.raw_lines().collect::<Vec<_>>(),
        vec!["# commentaire conservé"]
    );
    let text = options.to_text();
    assert!(text.starts_with(
        "# commentaire conservé\nstatut:inconnu\nlastServer:play.exemple.net:25565\nlang:fr_fr\nrenderDistance:20\n"
    ));
    // Valeurs modifiées appliquées via les helpers typés du cœur.
    assert_eq!(options.language(), "fr_fr");
    assert_eq!(options.render_distance(), 20);
    assert_eq!(options.simulation_distance(), 10);
    assert_eq!(options.graphics_mode(), GraphicsMode::Fast);
    assert!(options.fullscreen());
    assert_eq!(options.max_fps(), 144);
    assert_eq!(options.fov(), 90);
    assert_eq!(options.gui_scale(), 2);
    assert!(!options.pause_on_lost_focus());
    assert!(options.auto_jump());
    assert_eq!(options.chat_visibility(), ChatVisibility::System);
    assert_eq!(
        options.resource_packs(),
        vec![
            "vanilla".to_string(),
            "file/Mon Pack.zip".to_string(),
            "file/Autre.zip".to_string()
        ]
    );
    assert_eq!(
        options.incompatible_resource_packs(),
        vec!["file/Old Pack.zip".to_string()]
    );

    // Relecture via le backend : même contenu, compteurs à jour.
    backend.load_game_options(game.clone());
    let reloaded = wait_for(
        &mut backend,
        |m| matches!(m, UiMessage::GameOptionsLoaded(_)),
        Duration::from_secs(10),
    )
    .expect("aucune réponse GameOptionsLoaded (relecture)");
    match reloaded {
        UiMessage::GameOptionsLoaded(Ok(snapshot)) => {
            assert!(snapshot.exists);
            assert_eq!(snapshot.language, "fr_fr");
            assert_eq!(snapshot.render_distance, 20);
            assert_eq!(snapshot.resource_packs.len(), 3);
            assert_eq!(snapshot.raw_lines, 1);
            assert_eq!(snapshot.option_count, 15);
        }
        other => panic!("message inattendu : {other:?}"),
    }
}

#[test]
fn options_du_jeu_fichier_non_utf8_est_refuse_sans_ecrasement() {
    let dir = tempfile::tempdir().unwrap();
    let game = dir.path().join("game");
    std::fs::create_dir_all(&game).unwrap();
    let path = game.join("options.txt");
    let original = [0xff_u8, 0xfe, 0x00, b'a'];
    std::fs::write(&path, original).unwrap();
    let mut backend = Backend::new(egui::Context::default()).unwrap();

    backend.load_game_options(game.clone());
    let loaded = wait_for(
        &mut backend,
        |m| matches!(m, UiMessage::GameOptionsLoaded(_)),
        Duration::from_secs(10),
    )
    .expect("aucune réponse GameOptionsLoaded");
    match loaded {
        UiMessage::GameOptionsLoaded(Err(error)) => {
            assert!(
                error.to_lowercase().contains("utf-8"),
                "erreur peu lisible : {error}"
            );
        }
        other => panic!("message inattendu : {other:?}"),
    }
    assert_eq!(std::fs::read(&path).unwrap(), original);

    // Une sauvegarde échoue sans écraser le fichier corrompu.
    backend.save_game_options(game.clone(), GameOptionsForm::default());
    let saved = wait_for(
        &mut backend,
        |m| matches!(m, UiMessage::GameOptionsSaved(_)),
        Duration::from_secs(10),
    )
    .expect("aucune réponse GameOptionsSaved");
    assert!(matches!(saved, UiMessage::GameOptionsSaved(Err(_))));
    assert_eq!(std::fs::read(&path).unwrap(), original);
}

#[test]
fn options_du_jeu_langue_invalide_refusee() {
    let dir = tempfile::tempdir().unwrap();
    let game = dir.path().join("game");
    std::fs::create_dir_all(&game).unwrap();
    let mut backend = Backend::new(egui::Context::default()).unwrap();

    let mut form = GameOptionsForm::default();
    form.language = "fr fr".into();
    backend.save_game_options(game.clone(), form);
    let saved = wait_for(
        &mut backend,
        |m| matches!(m, UiMessage::GameOptionsSaved(_)),
        Duration::from_secs(10),
    )
    .expect("aucune réponse GameOptionsSaved");
    assert!(matches!(saved, UiMessage::GameOptionsSaved(Err(_))));
    assert!(!game.join("options.txt").exists());
}

/// Les tests de lancement manipulent `MCRS_ENGINE_BIN`/`MCRS_ENGINE_DATA_DIR`.
#[cfg(unix)]
static ENGINE_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(unix)]
#[test]
fn lancement_du_moteur_rust_sans_java_par_le_canal() {
    use std::os::unix::fs::PermissionsExt;

    let _guard = ENGINE_ENV_LOCK.lock().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let paths = LauncherPaths::new(dir.path().join("launcher-data"));
    let script = dir.path().join("faux-minecraft_rs");
    std::fs::write(
        &script,
        "#!/bin/sh\necho 'bonjour du moteur rust'\nexit 0\n",
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let engine_data = dir.path().join("engine-data");

    let saved_bin = std::env::var_os("MCRS_ENGINE_BIN");
    let saved_data = std::env::var_os("MCRS_ENGINE_DATA_DIR");
    let saved_skip_assets = std::env::var_os("MCRS_SKIP_ASSET_SETUP");
    std::env::set_var("MCRS_ENGINE_BIN", &script);
    std::env::set_var("MCRS_ENGINE_DATA_DIR", &engine_data);
    // Le lancement ne doit pas tenter de télécharger les assets Mojang ici.
    std::env::set_var("MCRS_SKIP_ASSET_SETUP", "1");

    let mut backend = Backend::new(egui::Context::default()).unwrap();
    backend.launch(
        paths.clone(),
        Instance::default(),
        LauncherSettings::default(),
        None,
    );

    let deadline = Instant::now() + Duration::from_secs(15);
    let mut lines = Vec::new();
    let mut saw_stage = false;
    let mut saw_started = false;
    let mut exit_code = None;
    while Instant::now() < deadline && exit_code.is_none() {
        for message in backend.drain() {
            match message {
                UiMessage::Stage(stage) => {
                    if stage == launcher_ui::backend::Stage::Launch {
                        saw_stage = true;
                    }
                }
                UiMessage::GameStarted(pid) => {
                    if pid > 0 {
                        saw_started = true;
                    }
                }
                UiMessage::Game(launcher_core::launch::GameEvent::Line(line)) => {
                    lines.push(line);
                }
                UiMessage::Game(launcher_core::launch::GameEvent::Exited(code)) => {
                    exit_code = Some(code);
                }
                UiMessage::Game(launcher_core::launch::GameEvent::Error(e)) => {
                    panic!("erreur du moteur : {e}");
                }
                UiMessage::LaunchFailed(e) => panic!("lancement en échec : {e}"),
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }

    match saved_bin {
        Some(value) => std::env::set_var("MCRS_ENGINE_BIN", value),
        None => std::env::remove_var("MCRS_ENGINE_BIN"),
    }
    match saved_data {
        Some(value) => std::env::set_var("MCRS_ENGINE_DATA_DIR", value),
        None => std::env::remove_var("MCRS_ENGINE_DATA_DIR"),
    }
    match saved_skip_assets {
        Some(value) => std::env::set_var("MCRS_SKIP_ASSET_SETUP", value),
        None => std::env::remove_var("MCRS_SKIP_ASSET_SETUP"),
    }

    assert!(saw_stage, "étape Stage::Launch attendue");
    assert!(saw_started, "GameStarted avec PID attendu");
    assert_eq!(exit_code, Some(0), "sortie du moteur : lignes {lines:?}");
    assert!(
        lines.iter().any(|line| line.contains("bonjour du moteur rust")),
        "lignes console : {lines:?}"
    );
    assert!(engine_data.is_dir(), "dossier de données moteur créé");
    assert!(
        paths
            .instance_log_for(&Instance::default().effective_id())
            .is_file(),
        "journal du moteur écrit dans le dossier de logs du launcher"
    );
}

#[cfg(unix)]
#[test]
fn le_moteur_recupere_la_racine_du_launcher() {
    use std::os::unix::fs::PermissionsExt;

    let _guard = ENGINE_ENV_LOCK.lock().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let paths = LauncherPaths::new(dir.path().join("racine launcher personnalisee"));
    let script = dir.path().join("faux-minecraft_rs");
    std::fs::write(
        &script,
        "#!/bin/sh\necho \"LDIR=$MCRS_LAUNCHER_DIR\"\nexit 0\n",
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let engine_data = dir.path().join("engine-data");

    let saved_bin = std::env::var_os("MCRS_ENGINE_BIN");
    let saved_data = std::env::var_os("MCRS_ENGINE_DATA_DIR");
    let saved_skip_assets = std::env::var_os("MCRS_SKIP_ASSET_SETUP");
    let saved_launcher_dir = std::env::var_os("MCRS_LAUNCHER_DIR");
    std::env::set_var("MCRS_ENGINE_BIN", &script);
    std::env::set_var("MCRS_ENGINE_DATA_DIR", &engine_data);
    std::env::set_var("MCRS_SKIP_ASSET_SETUP", "1");
    // Une racine ambiante différente ne doit pas masquer celle du launcher.
    std::env::set_var("MCRS_LAUNCHER_DIR", dir.path().join("autre-racine"));

    let mut backend = Backend::new(egui::Context::default()).unwrap();
    backend.launch(
        paths.clone(),
        Instance::default(),
        LauncherSettings::default(),
        None,
    );

    let deadline = Instant::now() + Duration::from_secs(15);
    let mut lines = Vec::new();
    let mut exit_code = None;
    while Instant::now() < deadline && exit_code.is_none() {
        for message in backend.drain() {
            match message {
                UiMessage::Game(launcher_core::launch::GameEvent::Line(line)) => {
                    lines.push(line);
                }
                UiMessage::Game(launcher_core::launch::GameEvent::Exited(code)) => {
                    exit_code = Some(code);
                }
                UiMessage::Game(launcher_core::launch::GameEvent::Error(e)) => {
                    panic!("erreur du moteur : {e}");
                }
                UiMessage::LaunchFailed(e) => panic!("lancement en échec : {e}"),
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }

    match saved_bin {
        Some(value) => std::env::set_var("MCRS_ENGINE_BIN", value),
        None => std::env::remove_var("MCRS_ENGINE_BIN"),
    }
    match saved_data {
        Some(value) => std::env::set_var("MCRS_ENGINE_DATA_DIR", value),
        None => std::env::remove_var("MCRS_ENGINE_DATA_DIR"),
    }
    match saved_skip_assets {
        Some(value) => std::env::set_var("MCRS_SKIP_ASSET_SETUP", value),
        None => std::env::remove_var("MCRS_SKIP_ASSET_SETUP"),
    }
    match saved_launcher_dir {
        Some(value) => std::env::set_var("MCRS_LAUNCHER_DIR", value),
        None => std::env::remove_var("MCRS_LAUNCHER_DIR"),
    }

    let expected = format!("LDIR={}", paths.root().display());
    assert_eq!(exit_code, Some(0), "lignes console : {lines:?}");
    assert!(
        lines.iter().any(|line| line == &expected),
        "MCRS_LAUNCHER_DIR attendu « {expected} », lignes console : {lines:?}"
    );
}

#[cfg(unix)]
#[test]
fn moteur_introuvable_renvoie_un_message_clair() {
    let _guard = ENGINE_ENV_LOCK.lock().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let paths = LauncherPaths::new(dir.path().join("launcher-data"));
    let missing = dir.path().join("moteur-absent");
    let saved_bin = std::env::var_os("MCRS_ENGINE_BIN");
    std::env::set_var("MCRS_ENGINE_BIN", &missing);

    let mut backend = Backend::new(egui::Context::default()).unwrap();
    backend.launch(
        paths,
        Instance::default(),
        LauncherSettings::default(),
        None,
    );
    let message = wait_for(
        &mut backend,
        |m| matches!(m, UiMessage::LaunchFailed(_)),
        Duration::from_secs(10),
    );
    match saved_bin {
        Some(value) => std::env::set_var("MCRS_ENGINE_BIN", value),
        None => std::env::remove_var("MCRS_ENGINE_BIN"),
    }
    match message {
        Some(UiMessage::LaunchFailed(e)) => {
            assert!(e.contains("introuvable"), "message peu clair : {e}");
            assert!(e.contains("moteur"), "message sans « moteur » : {e}");
        }
        other => panic!("message inattendu : {other:?}"),
    }
}
