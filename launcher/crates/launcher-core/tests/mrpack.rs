//! Tests d'intégration du module `modpacks` (fixtures `.mrpack` locales, sans réseau).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use launcher_core::modpacks::{
    extract_overrides, extract_overrides_from_archive, parse_index, plan_downloads, read_index,
    read_mrpack, resolve_game_path, validate_relative_path, verify_local_file, MrpackDownloadPlan,
    MrpackEnv, MrpackEnvStatus, MrpackFile, MrpackHashes, MrpackIndex, MrpackPack, MrpackSide,
    MRPACK_INDEX_PATH,
};
use launcher_core::Error;
use serde_json::{json, Value};
use sha1::Sha1;
use sha2::{Digest, Sha512};
use tempfile::tempdir;

const MOD_A: &[u8] = b"mod-a-payload";
const MOD_B: &[u8] = b"mod-b-payload";
const RESOURCE_PACK: &[u8] = b"resourcepack-payload";
const SERVER_MOD: &[u8] = b"server-only-payload";

fn sha1_hex(bytes: &[u8]) -> String {
    hex::encode(Sha1::digest(bytes))
}

fn sha512_hex(bytes: &[u8]) -> String {
    hex::encode(Sha512::digest(bytes))
}

fn file_json(path: &str, bytes: &[u8], env: Option<Value>) -> Value {
    let mut object = json!({
        "path": path,
        "hashes": {
            "sha1": sha1_hex(bytes),
            "sha512": sha512_hex(bytes),
        },
        "downloads": [format!("https://cdn.modrinth.com/data/test/versions/1/{}", path.rsplit('/').next().unwrap_or(path))],
        "fileSize": bytes.len(),
    });
    if let Some(env) = env {
        object["env"] = env;
    }
    object
}

fn realistic_files() -> Vec<Value> {
    vec![
        file_json(
            "mods/a.jar",
            MOD_A,
            Some(json!({"client": "required", "server": "required"})),
        ),
        file_json(
            "mods/b.jar",
            MOD_B,
            Some(json!({"client": "optional", "server": "unsupported"})),
        ),
        file_json("resourcepacks/pack.zip", RESOURCE_PACK, None),
        file_json(
            "mods/server-only.jar",
            SERVER_MOD,
            Some(json!({"client": "unsupported", "server": "required"})),
        ),
    ]
}

fn realistic_index_json() -> String {
    json!({
        "formatVersion": 1,
        "game": "minecraft",
        "versionId": "1.2.3",
        "name": "Pack de test",
        "summary": "Fixture locale",
        "files": realistic_files(),
        "dependencies": {
            "minecraft": "1.21.1",
            "fabric-loader": "0.16.9"
        },
        "champInconnu": {"ignore": true}
    })
    .to_string()
}

fn minimal_index_json() -> String {
    json!({
        "formatVersion": 1,
        "game": "minecraft",
        "versionId": "0.1",
        "name": "Minimal",
        "files": [],
        "dependencies": {}
    })
    .to_string()
}

fn build_zip(path: &Path, entries: &[(&str, &[u8])]) {
    let file = fs::File::create(path).unwrap();
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in entries {
        if name.ends_with('/') {
            writer
                .add_directory(name.trim_end_matches('/'), options)
                .unwrap();
        } else {
            writer.start_file(*name, options).unwrap();
            writer.write_all(data).unwrap();
        }
    }
    writer.finish().unwrap();
}

fn build_realistic_mrpack(dir: &Path) -> PathBuf {
    let archive = dir.join("pack.mrpack");
    let index = realistic_index_json();
    let entries: &[(&str, &[u8])] = &[
        (MRPACK_INDEX_PATH, index.as_bytes()),
        ("README.md", b"a ignorer"),
        ("overrides/", b""),
        ("overrides/config/", b""),
        ("overrides/config/game.toml", b"common-game\n"),
        ("overrides/config/only-common.txt", b"common\n"),
        ("overrides/shared.txt", b"common-shared\n"),
        ("client-overrides/config/game.toml", b"client-game\n"),
        ("client-overrides/options.txt", b"client-options\n"),
        ("client-overrides/shared.txt", b"client-shared\n"),
        ("server-overrides/config/game.toml", b"server-game\n"),
        ("server-overrides/server.properties", b"server-props\n"),
    ];
    build_zip(&archive, entries);
    archive
}

fn assert_modpack_error(error: &Error) -> String {
    let text = error.to_string();
    assert!(
        text.starts_with("modpack Modrinth : "),
        "erreur inattendue : {text}"
    );
    text
}

fn file_for(path: &str, bytes: &[u8]) -> MrpackFile {
    MrpackFile {
        path: path.to_string(),
        hashes: MrpackHashes {
            sha1: Some(sha1_hex(bytes)),
            sha512: Some(sha512_hex(bytes)),
        },
        downloads: vec!["https://example.invalid/file".to_string()],
        file_size: Some(bytes.len() as u64),
        env: None,
    }
}

#[test]
fn parse_index_realiste_et_valeurs_par_defaut() {
    let index = parse_index(&realistic_index_json()).unwrap();
    assert_eq!(index.format_version, 1);
    assert_eq!(index.game, "minecraft");
    assert_eq!(index.version_id, "1.2.3");
    assert_eq!(index.name, "Pack de test");
    assert_eq!(index.summary.as_deref(), Some("Fixture locale"));
    assert_eq!(index.files.len(), 4);
    assert_eq!(index.dependencies.len(), 2);
    assert_eq!(index.dependency("minecraft"), Some("1.21.1"));
    assert_eq!(index.dependency("fabric-loader"), Some("0.16.9"));
    assert_eq!(index.dependency("absent"), None);

    let a = &index.files[0];
    assert_eq!(a.path, "mods/a.jar");
    let expected_sha1 = sha1_hex(MOD_A);
    let expected_sha512 = sha512_hex(MOD_A);
    assert_eq!(a.hashes.sha1.as_deref(), Some(expected_sha1.as_str()));
    assert_eq!(a.hashes.sha512.as_deref(), Some(expected_sha512.as_str()));
    assert_eq!(a.file_size, Some(MOD_A.len() as u64));
    assert!(a.client_required());
    assert!(a.server_required());
    assert!(a.supported_for(MrpackSide::Client));
    assert!(a.supported_for(MrpackSide::Server));

    let b = &index.files[1];
    assert_eq!(b.env_status(MrpackSide::Client), MrpackEnvStatus::Optional);
    assert_eq!(
        b.env_status(MrpackSide::Server),
        MrpackEnvStatus::Unsupported
    );
    assert!(!b.client_required());
    assert!(!b.server_required());
    assert!(b.supported_for(MrpackSide::Client));
    assert!(!b.supported_for(MrpackSide::Server));

    let resource_pack = &index.files[2];
    assert!(resource_pack.env.is_none());
    assert_eq!(
        resource_pack.env_status(MrpackSide::Client),
        MrpackEnvStatus::Required
    );
    assert_eq!(
        resource_pack.env_status(MrpackSide::Server),
        MrpackEnvStatus::Required
    );
    assert!(resource_pack.client_required());
    assert!(resource_pack.server_required());

    let server_only = &index.files[3];
    assert_eq!(
        server_only.env_status(MrpackSide::Client),
        MrpackEnvStatus::Unsupported
    );
    assert!(server_only.server_required());

    let client_paths: Vec<&str> = index
        .files_for_side(MrpackSide::Client)
        .into_iter()
        .map(|f| f.path.as_str())
        .collect();
    assert_eq!(
        client_paths,
        vec!["mods/a.jar", "mods/b.jar", "resourcepacks/pack.zip"]
    );
    let server_paths: Vec<&str> = index
        .files_for_side(MrpackSide::Server)
        .into_iter()
        .map(|f| f.path.as_str())
        .collect();
    assert_eq!(
        server_paths,
        vec![
            "mods/a.jar",
            "resourcepacks/pack.zip",
            "mods/server-only.jar"
        ]
    );

    // Champs facultatifs absents et champs inconnus tolérés.
    let minimal = parse_index(&minimal_index_json()).unwrap();
    assert!(minimal.summary.is_none());
    assert!(minimal.dependencies.is_empty());
    assert!(minimal.files.is_empty());

    // Env partiel : absent => required ; `unknown` normalisé en required.
    let env = MrpackEnv {
        client: Some("optional".into()),
        server: None,
    };
    assert_eq!(env.status(MrpackSide::Client), MrpackEnvStatus::Optional);
    assert_eq!(env.status(MrpackSide::Server), MrpackEnvStatus::Required);
    let unknown = MrpackEnv {
        client: Some("unknown".into()),
        server: Some("unknown".into()),
    };
    assert_eq!(
        unknown.status(MrpackSide::Client),
        MrpackEnvStatus::Required
    );
    assert_eq!(
        unknown.status(MrpackSide::Server),
        MrpackEnvStatus::Required
    );
    let unknown_json = index_with_single_file(file_json(
        "mods/unknown.jar",
        MOD_A,
        Some(json!({"client": "unknown", "server": "unknown"})),
    ));
    let unknown_index = parse_index(&unknown_json).unwrap();
    assert!(unknown_index.files[0].client_required());
    assert!(unknown_index.files[0].server_required());
    assert!(MrpackEnvStatus::Required.is_supported());
    assert!(MrpackEnvStatus::Optional.is_supported());
    assert!(!MrpackEnvStatus::Unsupported.is_supported());
}

fn index_with_single_file(file: Value) -> String {
    json!({
        "formatVersion": 1,
        "game": "minecraft",
        "versionId": "1.0",
        "name": "Test",
        "files": [file],
        "dependencies": {}
    })
    .to_string()
}

#[test]
fn parse_index_refuse_les_donnees_invalides() {
    // JSON syntaxiquement invalide.
    assert_modpack_error(&parse_index("{").unwrap_err());

    for (label, json_text) in [
        (
            "formatVersion",
            json!({"formatVersion": 2, "game": "minecraft", "versionId": "1", "name": "N", "files": [], "dependencies": {}}).to_string(),
        ),
        (
            "game",
            json!({"formatVersion": 1, "game": "terraria", "versionId": "1", "name": "N", "files": [], "dependencies": {}}).to_string(),
        ),
        (
            "name vide",
            json!({"formatVersion": 1, "game": "minecraft", "versionId": "1", "name": "   ", "files": [], "dependencies": {}}).to_string(),
        ),
        (
            "versionId vide",
            json!({"formatVersion": 1, "game": "minecraft", "versionId": "", "name": "N", "files": [], "dependencies": {}}).to_string(),
        ),
    ] {
        let error = parse_index(&json_text).unwrap_err();
        let text = assert_modpack_error(&error);
        assert!(!text.is_empty(), "cas {label} sans message");
    }

    // Chemins dangereux ou non normalisés.
    for bad_path in [
        "",
        "/etc/passwd",
        "../evil.txt",
        "mods/../../evil.txt",
        "mods/../evil.jar",
        "mods\\evil.jar",
        "mods//evil.jar",
        "mods/./evil.jar",
        "mods/evil.jar/",
        "C:evil.jar",
        "mods/evil\0.jar",
    ] {
        let json_text = index_with_single_file(file_json(bad_path, MOD_A, None));
        let error = parse_index(&json_text).unwrap_err();
        let text = assert_modpack_error(&error);
        assert!(
            text.contains("chemin") || text.contains("invalide"),
            "message peu clair pour « {bad_path} » : {text}"
        );
        assert!(validate_relative_path(bad_path).is_err());
    }

    // Doublon de chemin (même avec des hashes différents).
    let duplicate = json!({
        "formatVersion": 1,
        "game": "minecraft",
        "versionId": "1.0",
        "name": "Test",
        "files": [
            file_json("mods/a.jar", MOD_A, None),
            file_json("mods/a.jar", MOD_B, None)
        ],
        "dependencies": {}
    })
    .to_string();
    let error = parse_index(&duplicate).unwrap_err();
    assert!(assert_modpack_error(&error).contains("dupliqué"));

    // Downloads vide ou invalide.
    for downloads in [
        json!([]),
        json!([""]),
        json!(["ftp://example.invalid/a.jar"]),
        json!(["https://cdn.modrinth.com/a b.jar"]),
    ] {
        let mut file = file_json("mods/a.jar", MOD_A, None);
        file["downloads"] = downloads;
        let error = parse_index(&index_with_single_file(file)).unwrap_err();
        let text = assert_modpack_error(&error);
        assert!(text.contains("URL") || text.contains("downloads"), "{text}");
    }

    // Hashes absents ou mal formés.
    for hashes in [
        json!({}),
        json!({"sha1": "abc", "sha512": sha512_hex(MOD_A)}),
        json!({"sha1": "z".repeat(40), "sha512": sha512_hex(MOD_A)}),
        json!({"sha1": sha1_hex(MOD_A), "sha512": "1234"}),
        json!({"sha1": "", "sha512": sha512_hex(MOD_A)}),
    ] {
        let mut file = file_json("mods/a.jar", MOD_A, None);
        file["hashes"] = hashes.clone();
        let result = parse_index(&index_with_single_file(file));
        assert!(result.is_err(), "hashes invalides acceptés : {hashes}");
        assert_modpack_error(&result.unwrap_err());
    }

    // Un seul hash valide suffit (SHA-1 seul ou SHA-512 seul).
    for hashes in [
        json!({"sha1": sha1_hex(MOD_A)}),
        json!({"sha512": sha512_hex(MOD_A)}),
    ] {
        let mut file = file_json("mods/a.jar", MOD_A, None);
        file["hashes"] = hashes;
        parse_index(&index_with_single_file(file)).unwrap();
    }

    // Valeurs env inconnues.
    for env in [
        json!({"client": "maybe"}),
        json!({"server": ""}),
        json!({"client": "Required"}),
    ] {
        let json_text = index_with_single_file(file_json("mods/a.jar", MOD_A, Some(env)));
        let error = parse_index(&json_text).unwrap_err();
        assert!(assert_modpack_error(&error).contains("env"));
    }

    // fileSize nul.
    let mut file = file_json("mods/a.jar", MOD_A, None);
    file["fileSize"] = json!(0);
    let error = parse_index(&index_with_single_file(file)).unwrap_err();
    assert!(assert_modpack_error(&error).contains("fileSize"));
}

#[test]
fn validation_chemin_et_resolution() {
    for good in ["mods/a.jar", "config/foo/bar.toml", "options.txt", "a"] {
        validate_relative_path(good).unwrap();
    }
    for bad in [
        "", "/a", "../a", "a/../b", "a\\b", "a//b", "./a", "a/", "x:y",
    ] {
        assert!(
            validate_relative_path(bad).is_err(),
            "chemin accepté : {bad}"
        );
    }
    assert_eq!(
        resolve_game_path(Path::new("/jeu"), "config/a.toml").unwrap(),
        PathBuf::from("/jeu/config/a.toml")
    );
    assert!(resolve_game_path(Path::new("/jeu"), "../evasion").is_err());
}

#[test]
fn read_index_depuis_un_fichier() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("modrinth.index.json");
    let json_text = realistic_index_json();
    fs::write(&path, &json_text).unwrap();

    let from_file = read_index(&path).unwrap();
    let from_text = parse_index(&json_text).unwrap();
    assert_eq!(from_file, from_text);

    let bad = dir.path().join("bad.json");
    fs::write(&bad, "{").unwrap();
    assert_modpack_error(&read_index(&bad).unwrap_err());

    assert!(matches!(
        read_index(&dir.path().join("absent.json")),
        Err(Error::Io { .. })
    ));
}

#[test]
fn read_mrpack_charge_index_et_overrides() {
    let dir = tempdir().unwrap();
    let archive = build_realistic_mrpack(dir.path());

    let pack: MrpackPack = read_mrpack(&archive).unwrap();
    assert_eq!(pack.index.name, "Pack de test");
    assert_eq!(pack.index.files.len(), 4);
    assert_eq!(
        pack.override_paths(MrpackSide::Client),
        vec![
            "config/game.toml",
            "config/only-common.txt",
            "options.txt",
            "shared.txt"
        ]
    );
    assert_eq!(
        pack.override_paths(MrpackSide::Server),
        vec![
            "config/game.toml",
            "config/only-common.txt",
            "server.properties",
            "shared.txt"
        ]
    );

    // Entrées dangereuses refusées (zip-slip, absolu, antislash).
    let index = minimal_index_json();
    for (i, bad_name) in [
        "../evil.txt",
        "/abs.txt",
        "overrides/../evil.txt",
        "overrides/config/../../evil.txt",
        "overrides\\evil.txt",
        "client-overrides/../evil.txt",
        "overrides//evil.txt",
    ]
    .into_iter()
    .enumerate()
    {
        let bad_archive = dir.path().join(format!("bad-{i}.mrpack"));
        build_zip(
            &bad_archive,
            &[(MRPACK_INDEX_PATH, index.as_bytes()), (bad_name, b"evil")],
        );
        let error = read_mrpack(&bad_archive).unwrap_err();
        let text = error.to_string();
        assert!(
            text.contains("dangereuse") || text.contains("invalide"),
            "message inattendu pour {bad_name} : {text}"
        );
    }

    // Index absent.
    let no_index = dir.path().join("sans-index.mrpack");
    build_zip(&no_index, &[("overrides/options.txt", b"x")]);
    let error = read_mrpack(&no_index).unwrap_err();
    assert!(error.to_string().contains("absent"));

    // Archive non ZIP.
    let not_zip = dir.path().join("pas-un-zip.mrpack");
    fs::write(&not_zip, b"pas un zip").unwrap();
    assert!(matches!(read_mrpack(&not_zip), Err(Error::Zip { .. })));

    // Archive inexistante.
    assert!(matches!(
        read_mrpack(&dir.path().join("absent.mrpack")),
        Err(Error::Io { .. })
    ));
}

#[test]
fn verification_hash_taille_et_absence() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("mod.jar");
    fs::write(&path, MOD_A).unwrap();

    let valid = file_for("mod.jar", MOD_A);
    assert!(verify_local_file(&path, &valid).unwrap());

    // Même taille mais contenu différent => hash invalide.
    let other = vec![b'x'; MOD_A.len()];
    fs::write(&path, &other).unwrap();
    assert!(!verify_local_file(&path, &valid).unwrap());

    // Taille différente.
    fs::write(&path, b"court").unwrap();
    assert!(!verify_local_file(&path, &valid).unwrap());

    // fileSize incohérent même avec un hash correct.
    fs::write(&path, MOD_A).unwrap();
    let mut wrong_size = valid.clone();
    wrong_size.file_size = Some(MOD_A.len() as u64 + 1);
    assert!(!verify_local_file(&path, &wrong_size).unwrap());

    // Absent.
    assert!(!verify_local_file(&dir.path().join("absent.jar"), &valid).unwrap());

    // Dossier au lieu d'un fichier.
    assert!(!verify_local_file(dir.path(), &valid).unwrap());

    // Repli SHA-1 si SHA-512 absent.
    let mut sha1_only = valid.clone();
    sha1_only.hashes.sha512 = None;
    assert!(verify_local_file(&path, &sha1_only).unwrap());

    // SHA-512 prioritaire sur SHA-1 même si SHA-1 correspond.
    let mut sha512_priority = valid.clone();
    sha512_priority.hashes.sha512 = Some("0".repeat(128));
    assert!(!verify_local_file(&path, &sha512_priority).unwrap());

    // Aucun hash => erreur.
    let mut no_hash = valid.clone();
    no_hash.hashes = MrpackHashes {
        sha1: None,
        sha512: None,
    };
    assert_modpack_error(&verify_local_file(&path, &no_hash).unwrap_err());
}

#[test]
fn plan_downloads_par_cote_et_ordre() {
    let dir = tempdir().unwrap();
    let files_dir = dir.path().join("game");
    fs::create_dir_all(files_dir.join("mods")).unwrap();
    fs::create_dir_all(files_dir.join("resourcepacks")).unwrap();
    let index: MrpackIndex = parse_index(&realistic_index_json()).unwrap();

    // État initial : a.jar valide, b.jar corrompu, resourcepack absent, server-only absent.
    fs::write(files_dir.join("mods/a.jar"), MOD_A).unwrap();
    fs::write(files_dir.join("mods/b.jar"), b"mauvais-contenu").unwrap();

    let client: MrpackDownloadPlan =
        plan_downloads(&index, &files_dir, MrpackSide::Client).unwrap();
    assert_eq!(client.side, MrpackSide::Client);
    assert!(client.needs_download());
    assert_eq!(client.download_count(), 2);
    assert_eq!(
        client
            .to_download
            .iter()
            .map(|f| f.path.as_str())
            .collect::<Vec<_>>(),
        vec!["mods/b.jar", "resourcepacks/pack.zip"]
    );
    assert_eq!(client.up_to_date, vec!["mods/a.jar"]);
    assert_eq!(client.skipped, vec!["mods/server-only.jar"]);

    // Côté serveur : a.jar valide, server-only.jar valide, resourcepack mauvais contenu, b ignoré.
    fs::write(files_dir.join("mods/server-only.jar"), SERVER_MOD).unwrap();
    fs::write(files_dir.join("resourcepacks/pack.zip"), b"court").unwrap();
    let server = plan_downloads(&index, &files_dir, MrpackSide::Server).unwrap();
    assert_eq!(server.side, MrpackSide::Server);
    assert_eq!(
        server
            .to_download
            .iter()
            .map(|f| f.path.as_str())
            .collect::<Vec<_>>(),
        vec!["resourcepacks/pack.zip"]
    );
    assert_eq!(
        server.up_to_date,
        vec!["mods/a.jar", "mods/server-only.jar"]
    );
    assert_eq!(server.skipped, vec!["mods/b.jar"]);

    // Une fois tous les fichiers valides, plus rien à télécharger.
    fs::write(files_dir.join("mods/b.jar"), MOD_B).unwrap();
    fs::write(files_dir.join("resourcepacks/pack.zip"), RESOURCE_PACK).unwrap();
    for side in [MrpackSide::Client, MrpackSide::Server] {
        let plan = plan_downloads(&index, &files_dir, side).unwrap();
        assert!(!plan.needs_download());
        assert!(plan.to_download.is_empty());
        assert_eq!(plan.download_count(), 0);
    }
    let client_done = plan_downloads(&index, &files_dir, MrpackSide::Client).unwrap();
    assert_eq!(
        client_done.up_to_date,
        vec!["mods/a.jar", "mods/b.jar", "resourcepacks/pack.zip"]
    );
    let server_done = plan_downloads(&index, &files_dir, MrpackSide::Server).unwrap();
    assert_eq!(
        server_done.up_to_date,
        vec![
            "mods/a.jar",
            "resourcepacks/pack.zip",
            "mods/server-only.jar"
        ]
    );
}

#[test]
fn extraction_overrides_priorite_ecrasement_et_idempotence() {
    let dir = tempdir().unwrap();
    let archive = build_realistic_mrpack(dir.path());
    let pack = read_mrpack(&archive).unwrap();

    // Cible client avec fichiers existants à écraser.
    let client_dir = dir.path().join("client-game");
    fs::create_dir_all(client_dir.join("config")).unwrap();
    fs::write(client_dir.join("config/game.toml"), b"ancien-client").unwrap();
    fs::write(client_dir.join("shared.txt"), b"ancien-commun").unwrap();

    let extracted = extract_overrides(&pack, &client_dir, MrpackSide::Client).unwrap();
    assert_eq!(
        extracted,
        vec![
            "config/game.toml",
            "config/only-common.txt",
            "options.txt",
            "shared.txt"
        ]
    );
    assert_eq!(
        fs::read_to_string(client_dir.join("config/game.toml")).unwrap(),
        "client-game\n"
    );
    assert_eq!(
        fs::read_to_string(client_dir.join("shared.txt")).unwrap(),
        "client-shared\n"
    );
    assert_eq!(
        fs::read_to_string(client_dir.join("config/only-common.txt")).unwrap(),
        "common\n"
    );
    assert_eq!(
        fs::read_to_string(client_dir.join("options.txt")).unwrap(),
        "client-options\n"
    );
    assert!(!client_dir.join("server.properties").exists());
    assert!(!client_dir.join("README.md").exists());

    // Cible serveur : pas de client-overrides, server-overrides prioritaire sur overrides.
    let server_dir = dir.path().join("server-game");
    fs::create_dir_all(server_dir.join("config")).unwrap();
    fs::write(server_dir.join("config/game.toml"), b"ancien-serveur").unwrap();

    let extracted_server =
        extract_overrides_from_archive(&archive, &server_dir, MrpackSide::Server).unwrap();
    assert_eq!(
        extracted_server,
        vec![
            "config/game.toml",
            "config/only-common.txt",
            "server.properties",
            "shared.txt"
        ]
    );
    assert_eq!(
        fs::read_to_string(server_dir.join("config/game.toml")).unwrap(),
        "server-game\n"
    );
    assert_eq!(
        fs::read_to_string(server_dir.join("shared.txt")).unwrap(),
        "common-shared\n"
    );
    assert_eq!(
        fs::read_to_string(server_dir.join("config/only-common.txt")).unwrap(),
        "common\n"
    );
    assert_eq!(
        fs::read_to_string(server_dir.join("server.properties")).unwrap(),
        "server-props\n"
    );
    assert!(!server_dir.join("options.txt").exists());
    assert!(!server_dir.join("README.md").exists());
    // Le contenu client n'a jamais fui côté serveur.
    for entry in walk_files(&server_dir) {
        let content = fs::read_to_string(&entry).unwrap_or_default();
        assert!(
            !content.contains("client-options") && !content.contains("client-game"),
            "override client extrait côté serveur : {}",
            entry.display()
        );
    }

    // Idempotence : même liste et mêmes contenus à la seconde exécution.
    let again_client = pack
        .extract_overrides(&client_dir, MrpackSide::Client)
        .unwrap();
    assert_eq!(again_client, extracted);
    assert_eq!(
        fs::read_to_string(client_dir.join("config/game.toml")).unwrap(),
        "client-game\n"
    );
    let again_server = extract_overrides(&pack, &server_dir, MrpackSide::Server).unwrap();
    assert_eq!(again_server, extracted_server);
    assert_eq!(
        fs::read_to_string(server_dir.join("config/game.toml")).unwrap(),
        "server-game\n"
    );

    // Cible créée automatiquement si absente.
    let fresh = dir.path().join("nouveau/dossier");
    let created = extract_overrides(&pack, &fresh, MrpackSide::Server).unwrap();
    assert_eq!(created, extracted_server);
    assert!(fresh.join("config/game.toml").is_file());
}

fn walk_files(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir(root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                out.extend(walk_files(&path));
            } else {
                out.push(path);
            }
        }
    }
    out
}

#[test]
fn extraction_refuse_les_archives_dangereuses() {
    let dir = tempdir().unwrap();
    let index = minimal_index_json();
    let archive = dir.path().join("traversee.mrpack");
    build_zip(
        &archive,
        &[
            (MRPACK_INDEX_PATH, index.as_bytes()),
            ("overrides/../evil.txt", b"evil"),
        ],
    );
    assert_modpack_error(&read_mrpack(&archive).unwrap_err());
    let target = dir.path().join("game");
    fs::create_dir_all(&target).unwrap();
    assert!(extract_overrides_from_archive(&archive, &target, MrpackSide::Client).is_err());
    assert!(!target.join("evil.txt").exists());
    assert!(!dir.path().join("evil.txt").exists());
}

#[cfg(unix)]
#[test]
fn extraction_refuse_les_liens_symboliques() {
    use std::os::unix::fs::symlink;

    let dir = tempdir().unwrap();
    let index = minimal_index_json();

    // Lien symbolique dans le dossier cible (dossier parent).
    let escape_archive = dir.path().join("escape-dir.mrpack");
    build_zip(
        &escape_archive,
        &[
            (MRPACK_INDEX_PATH, index.as_bytes()),
            ("overrides/escape/evil.txt", b"evil"),
        ],
    );
    let pack = read_mrpack(&escape_archive).unwrap();
    let outside = dir.path().join("outside");
    fs::create_dir_all(&outside).unwrap();
    let target = dir.path().join("game1");
    fs::create_dir_all(&target).unwrap();
    symlink(&outside, target.join("escape")).unwrap();
    let error = extract_overrides(&pack, &target, MrpackSide::Client).unwrap_err();
    assert!(error.to_string().contains("lien symbolique"), "{error}");
    assert!(!outside.join("evil.txt").exists());

    // Lien symbolique sur le fichier de destination.
    let file_archive = dir.path().join("escape-file.mrpack");
    build_zip(
        &file_archive,
        &[
            (MRPACK_INDEX_PATH, index.as_bytes()),
            ("overrides/options.txt", b"nouveau"),
        ],
    );
    let file_pack = read_mrpack(&file_archive).unwrap();
    let secret = outside.join("secret.txt");
    fs::write(&secret, b"secret").unwrap();
    let target2 = dir.path().join("game2");
    fs::create_dir_all(&target2).unwrap();
    symlink(&secret, target2.join("options.txt")).unwrap();
    let error = extract_overrides(&file_pack, &target2, MrpackSide::Client).unwrap_err();
    assert!(error.to_string().contains("lien symbolique"), "{error}");
    assert_eq!(fs::read(&secret).unwrap(), b"secret");

    // Dossier cible lui-même lien symbolique.
    let real = dir.path().join("reel");
    fs::create_dir_all(&real).unwrap();
    let link = dir.path().join("game-link");
    symlink(&real, &link).unwrap();
    let error = extract_overrides(&file_pack, &link, MrpackSide::Client).unwrap_err();
    assert!(error.to_string().contains("lien symbolique"), "{error}");
    assert!(!real.join("options.txt").exists());
}

#[test]
fn index_prism_reel_si_present() {
    let Some(home) = std::env::var_os("HOME") else {
        return;
    };
    let instances = PathBuf::from(home)
        .join(".var/app/org.prismlauncher.PrismLauncher/data/PrismLauncher/instances");
    let Ok(entries) = fs::read_dir(&instances) else {
        return;
    };
    for entry in entries.flatten() {
        let index_path = entry.path().join("mrpack/modrinth.index.json");
        if !index_path.is_file() {
            continue;
        }
        let index = read_index(&index_path)
            .unwrap_or_else(|e| panic!("index Prism illisible {} : {e}", index_path.display()));
        assert_eq!(index.format_version, 1);
        assert_eq!(index.game, "minecraft");
        assert!(!index.name.trim().is_empty());
        assert!(!index.version_id.trim().is_empty());
        for file in &index.files {
            validate_relative_path(&file.path).unwrap();
        }
    }
}
