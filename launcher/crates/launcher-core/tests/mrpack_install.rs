//! Tests d'intégration de l'installation des modpacks Modrinth `.mrpack`.
//!
//! Aucun accès Internet : les archives et dossiers sont des fixtures
//! temporaires, et les téléchargements utilisent un serveur HTTP local
//! (`tokio::net::TcpListener` sur `127.0.0.1:0`) ou des URL locales
//! inaccessibles lorsque aucun téléchargement ne doit avoir lieu.

use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use launcher_core::download::{Downloader, NoProgress, Progress};
use launcher_core::modpack_install::{
    install_mrpack_archive, install_mrpack_dir, plan_mrpack_archive_install,
    plan_mrpack_dir_install, plan_mrpack_install, MrpackInstallOptions, MrpackInstallPlan,
    MrpackInstallReport,
};
use launcher_core::modpacks::{parse_index, MrpackSide, MRPACK_INDEX_PATH};
use launcher_core::Result;
use serde_json::{json, Value};
use sha1::Sha1;
use sha2::{Digest, Sha512};
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::task::JoinHandle;

const MOD_A: &[u8] = b"mod-a-payload-client";
const MOD_B: &[u8] = b"mod-b-payload-optional";
const RESOURCE_PACK: &[u8] = b"resourcepack-payload";
const SERVER_MOD: &[u8] = b"server-only-payload";
const FALLBACK_MOD: &[u8] = b"fallback-mod-payload";
const SHARED_DOWNLOAD: &[u8] = b"downloaded-config\n";
const SHARED_OVERRIDE: &[u8] = b"override-config\n";
const GOOD_BYTES: &[u8] = b"good-content-123";
const BAD_BYTES: &[u8] = b"evil-content-123";

fn sha1_hex(bytes: &[u8]) -> String {
    hex::encode(Sha1::digest(bytes))
}

fn sha512_hex(bytes: &[u8]) -> String {
    hex::encode(Sha512::digest(bytes))
}

fn file_json_with_downloads(
    path: &str,
    bytes: &[u8],
    downloads: Vec<String>,
    env: Option<Value>,
) -> Value {
    let mut object = json!({
        "path": path,
        "hashes": {
            "sha1": sha1_hex(bytes),
            "sha512": sha512_hex(bytes),
        },
        "downloads": downloads,
        "fileSize": bytes.len(),
    });
    if let Some(env) = env {
        object["env"] = env;
    }
    object
}

fn file_json(path: &str, bytes: &[u8], env: Option<Value>) -> Value {
    file_json_with_downloads(
        path,
        bytes,
        vec![format!(
            "https://cdn.invalid/{}/{}",
            path,
            path.rsplit('/').next().unwrap_or(path)
        )],
        env,
    )
}

fn index_json(files: Vec<Value>) -> String {
    json!({
        "formatVersion": 1,
        "game": "minecraft",
        "versionId": "1.0.0",
        "name": "Pack de test installation",
        "files": files,
        "dependencies": {
            "minecraft": "1.21.1",
            "fabric-loader": "0.16.9"
        }
    })
    .to_string()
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

fn write_file(root: &Path, relative: &str, bytes: &[u8]) {
    let path = root.join(relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, bytes).unwrap();
}

fn override_entries() -> Vec<(&'static str, &'static [u8])> {
    vec![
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
    ]
}

fn build_realistic_archive(dir: &Path) -> PathBuf {
    let archive = dir.join("pack.mrpack");
    let index = index_json(realistic_files());
    let mut entries: Vec<(&str, &[u8])> = vec![
        (MRPACK_INDEX_PATH, index.as_bytes()),
        ("README.md", b"a ignorer"),
    ];
    entries.extend(override_entries());
    build_zip(&archive, &entries);
    archive
}

fn list_dir_names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

struct LocalServer {
    base: String,
    hits: Arc<AtomicUsize>,
    task: JoinHandle<()>,
}

impl Drop for LocalServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl LocalServer {
    async fn start(routes: HashMap<String, (u16, Vec<u8>)>) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .unwrap();
        let addr = listener.local_addr().unwrap();
        let routes = Arc::new(routes);
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_task = Arc::clone(&hits);
        let task = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let routes = Arc::clone(&routes);
                let hits = Arc::clone(&hits_task);
                tokio::spawn(async move {
                    let mut buffer = vec![0u8; 16 * 1024];
                    let read = socket.read(&mut buffer).await.unwrap_or(0);
                    if read == 0 {
                        return;
                    }
                    let request = String::from_utf8_lossy(&buffer[..read]);
                    let path = request
                        .lines()
                        .next()
                        .and_then(|line| line.split_whitespace().nth(1))
                        .unwrap_or("/")
                        .split('?')
                        .next()
                        .unwrap_or("/")
                        .to_string();
                    hits.fetch_add(1, Ordering::SeqCst);
                    let (status, body) = routes
                        .get(&path)
                        .cloned()
                        .unwrap_or((404, b"not found".to_vec()));
                    let reason = match status {
                        200 => "OK",
                        404 => "Not Found",
                        _ => "Error",
                    };
                    let headers = format!(
                        "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = socket.write_all(headers.as_bytes()).await;
                    let _ = socket.write_all(&body).await;
                });
            }
        });
        Self {
            base: format!("http://{addr}"),
            hits,
            task,
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base, path)
    }

    fn hits(&self) -> usize {
        self.hits.load(Ordering::SeqCst)
    }
}

async fn run_install_archive(
    archive: &Path,
    game_dir: &Path,
    options: &MrpackInstallOptions,
) -> Result<MrpackInstallReport> {
    let downloader = Downloader::new(4, Arc::new(NoProgress)).unwrap();
    let progress: Arc<dyn Progress> = Arc::new(NoProgress);
    install_mrpack_archive(archive, game_dir, options, &downloader, progress).await
}

async fn run_install_dir(
    index_path: &Path,
    game_dir: &Path,
    options: &MrpackInstallOptions,
) -> Result<MrpackInstallReport> {
    let downloader = Downloader::new(4, Arc::new(NoProgress)).unwrap();
    let progress: Arc<dyn Progress> = Arc::new(NoProgress);
    install_mrpack_dir(index_path, game_dir, options, &downloader, progress).await
}

#[test]
fn plan_filtre_cote_et_etat_local() {
    let dir = tempdir().unwrap();
    let index = parse_index(&index_json(realistic_files())).unwrap();
    let game_dir = dir.path().join("game");

    // a.jar valide, resourcepack corrompu, b.jar et server-only absents.
    write_file(&game_dir, "mods/a.jar", MOD_A);
    write_file(&game_dir, "resourcepacks/pack.zip", b"contenu-invalide");

    let client_options = MrpackInstallOptions::default();
    assert_eq!(client_options.side, MrpackSide::Client);
    assert!(client_options.include_optional);
    let client = plan_mrpack_install(&index, &game_dir, &client_options).unwrap();
    assert_eq!(client.side, MrpackSide::Client);
    let paths = |plan: &MrpackInstallPlan| -> Vec<String> {
        plan.to_download.iter().map(|f| f.path.clone()).collect()
    };
    assert_eq!(
        paths(&client),
        vec!["mods/b.jar", "resourcepacks/pack.zip"]
    );
    assert_eq!(client.up_to_date, vec!["mods/a.jar"]);
    assert_eq!(client.skipped, vec!["mods/server-only.jar"]);
    assert!(client.overrides.is_empty());
    assert!(client.needs_download());
    assert_eq!(client.download_count(), 2);
    assert_eq!(
        client.total_download_bytes(),
        (MOD_B.len() + RESOURCE_PACK.len()) as u64
    );

    // Sans fichiers optionnels : b.jar rejoint les ignorés.
    let required_only = MrpackInstallOptions {
        include_optional: false,
        ..MrpackInstallOptions::default()
    };
    let client_required = plan_mrpack_install(&index, &game_dir, &required_only).unwrap();
    assert_eq!(paths(&client_required), vec!["resourcepacks/pack.zip"]);
    assert_eq!(client_required.up_to_date, vec!["mods/a.jar"]);
    assert_eq!(
        client_required.skipped,
        vec!["mods/b.jar", "mods/server-only.jar"]
    );

    // Côté serveur : b.jar ignoré, server-only.jar à télécharger.
    let server = plan_mrpack_install(
        &index,
        &game_dir,
        &MrpackInstallOptions::for_side(MrpackSide::Server),
    )
    .unwrap();
    assert_eq!(
        paths(&server),
        vec!["resourcepacks/pack.zip", "mods/server-only.jar"]
    );
    assert_eq!(server.up_to_date, vec!["mods/a.jar"]);
    assert_eq!(server.skipped, vec!["mods/b.jar"]);

    // La planification n'a rien écrit.
    assert!(!game_dir.join("mods/b.jar").exists());
    assert!(!game_dir.join("mods/server-only.jar").exists());
    // Un dossier de jeu inexistant reste inexistant.
    let absent_dir = dir.path().join("absent");
    let plan_absent = plan_mrpack_install(&index, &absent_dir, &client_options).unwrap();
    assert_eq!(plan_absent.to_download.len(), 3);
    assert!(!absent_dir.exists());
}

#[test]
fn plan_archive_et_dossier_exposent_overrides_par_cote() {
    let dir = tempdir().unwrap();
    let archive = build_realistic_archive(dir.path());
    let game_dir = dir.path().join("game");

    let client = plan_mrpack_archive_install(
        &archive,
        &game_dir,
        &MrpackInstallOptions::default(),
    )
    .unwrap();
    assert_eq!(
        client.overrides,
        vec![
            "config/game.toml",
            "config/only-common.txt",
            "options.txt",
            "shared.txt"
        ]
    );

    let server = plan_mrpack_archive_install(
        &archive,
        &game_dir,
        &MrpackInstallOptions::for_side(MrpackSide::Server),
    )
    .unwrap();
    assert_eq!(
        server.overrides,
        vec![
            "config/game.toml",
            "config/only-common.txt",
            "server.properties",
            "shared.txt"
        ]
    );

    // Même résultat depuis un dossier décompressé.
    let pack_dir = dir.path().join("pack-decompresse");
    write_file(&pack_dir, MRPACK_INDEX_PATH, index_json(realistic_files()).as_bytes());
    for (name, data) in override_entries() {
        if name.ends_with('/') {
            fs::create_dir_all(pack_dir.join(name)).unwrap();
        } else {
            write_file(&pack_dir, name, data);
        }
    }
    let index_path = pack_dir.join(MRPACK_INDEX_PATH);
    let dir_client = plan_mrpack_dir_install(
        &index_path,
        &game_dir,
        &MrpackInstallOptions::default(),
    )
    .unwrap();
    assert_eq!(dir_client.overrides, client.overrides);
    assert_eq!(dir_client.to_download, client.to_download);
    let dir_server = plan_mrpack_dir_install(
        &index_path,
        &game_dir,
        &MrpackInstallOptions::for_side(MrpackSide::Server),
    )
    .unwrap();
    assert_eq!(dir_server.overrides, server.overrides);
    assert!(!game_dir.exists());
}

#[tokio::test]
async fn installation_locale_sans_reseau_et_overrides() {
    let dir = tempdir().unwrap();
    let archive = build_realistic_archive(dir.path());

    // Côté client : tous les fichiers supportés sont déjà valides.
    let client_dir = dir.path().join("client");
    write_file(&client_dir, "mods/a.jar", MOD_A);
    write_file(&client_dir, "mods/b.jar", MOD_B);
    write_file(&client_dir, "resourcepacks/pack.zip", RESOURCE_PACK);
    write_file(&client_dir, "mods/autre-mod-utilisateur.jar", b"conserve");

    let report = run_install_archive(&archive, &client_dir, &MrpackInstallOptions::default())
        .await
        .unwrap();
    assert_eq!(report.side, MrpackSide::Client);
    assert_eq!(report.files_downloaded, 0);
    assert_eq!(report.files_up_to_date, 3);
    assert_eq!(report.files_skipped, 1);
    assert_eq!(report.overrides_extracted, 4);
    assert_eq!(report.bytes_downloaded, 0);
    assert_eq!(report.files_total(), 4);
    assert!(report.downloaded_paths.is_empty());
    assert_eq!(
        report.up_to_date_paths,
        vec!["mods/a.jar", "mods/b.jar", "resourcepacks/pack.zip"]
    );
    assert_eq!(report.skipped_paths, vec!["mods/server-only.jar"]);
    assert_eq!(
        report.overrides,
        vec![
            "config/game.toml",
            "config/only-common.txt",
            "options.txt",
            "shared.txt"
        ]
    );
    assert!(report.warnings.is_empty());

    assert_eq!(
        fs::read_to_string(client_dir.join("config/game.toml")).unwrap(),
        "client-game\n"
    );
    assert_eq!(
        fs::read_to_string(client_dir.join("config/only-common.txt")).unwrap(),
        "common\n"
    );
    assert_eq!(
        fs::read_to_string(client_dir.join("options.txt")).unwrap(),
        "client-options\n"
    );
    assert_eq!(
        fs::read_to_string(client_dir.join("shared.txt")).unwrap(),
        "client-shared\n"
    );
    assert!(!client_dir.join("server.properties").exists());
    assert_eq!(
        fs::read(client_dir.join("mods/autre-mod-utilisateur.jar")).unwrap(),
        b"conserve"
    );

    // Côté serveur : fichiers serveur présents, client-overrides jamais fuité.
    let server_dir = dir.path().join("server");
    write_file(&server_dir, "mods/a.jar", MOD_A);
    write_file(&server_dir, "resourcepacks/pack.zip", RESOURCE_PACK);
    write_file(&server_dir, "mods/server-only.jar", SERVER_MOD);
    let server_report = run_install_archive(
        &archive,
        &server_dir,
        &MrpackInstallOptions::for_side(MrpackSide::Server),
    )
    .await
    .unwrap();
    assert_eq!(server_report.side, MrpackSide::Server);
    assert_eq!(server_report.files_downloaded, 0);
    assert_eq!(server_report.files_up_to_date, 3);
    assert_eq!(server_report.files_skipped, 1);
    assert_eq!(server_report.overrides_extracted, 4);
    assert_eq!(
        server_report.overrides,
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
        fs::read_to_string(server_dir.join("server.properties")).unwrap(),
        "server-props\n"
    );
    assert_eq!(
        fs::read_to_string(server_dir.join("shared.txt")).unwrap(),
        "common-shared\n"
    );
    assert!(!server_dir.join("options.txt").exists());
    assert!(!server_dir.join("mods/b.jar").exists());
    assert!(!fs::read_to_string(server_dir.join("config/game.toml"))
        .unwrap()
        .contains("client"));
}

#[tokio::test]
async fn installation_sans_optionnels_ignore_les_fichiers_optionnels() {
    let dir = tempdir().unwrap();
    let archive = build_realistic_archive(dir.path());
    let game_dir = dir.path().join("game");
    write_file(&game_dir, "mods/a.jar", MOD_A);
    write_file(&game_dir, "resourcepacks/pack.zip", RESOURCE_PACK);

    let options = MrpackInstallOptions {
        include_optional: false,
        ..MrpackInstallOptions::default()
    };
    let report = run_install_archive(&archive, &game_dir, &options)
        .await
        .unwrap();
    assert_eq!(report.files_downloaded, 0);
    assert_eq!(report.files_up_to_date, 2);
    assert_eq!(report.files_skipped, 2);
    assert_eq!(report.bytes_downloaded, 0);
    assert_eq!(
        report.skipped_paths,
        vec!["mods/b.jar", "mods/server-only.jar"]
    );
    assert!(!game_dir.join("mods/b.jar").exists());
}

#[tokio::test]
async fn installation_serveur_local_repli_et_idempotence() {
    let dir = tempdir().unwrap();
    let mut routes = HashMap::new();
    routes.insert(
        "/mods/a.jar".to_string(),
        (200, MOD_A.to_vec()),
    );
    routes.insert(
        "/mods/fallback.jar".to_string(),
        (200, FALLBACK_MOD.to_vec()),
    );
    let server = LocalServer::start(routes).await;

    let files = vec![
        file_json_with_downloads(
            "mods/a.jar",
            MOD_A,
            vec![server.url("/mods/a.jar")],
            None,
        ),
        json!({
            "path": "mods/fallback.jar",
            "hashes": { "sha512": sha512_hex(FALLBACK_MOD) },
            "downloads": [
                server.url("/absente.jar"),
                server.url("/mods/fallback.jar"),
            ],
            "fileSize": FALLBACK_MOD.len(),
        }),
    ];
    let archive = dir.path().join("pack.mrpack");
    let index = index_json(files);
    build_zip(&archive, &[(MRPACK_INDEX_PATH, index.as_bytes())]);

    let game_dir = dir.path().join("game");
    write_file(&game_dir, "mods/utilisateur.jar", b"mod-utilisateur");

    let plan = plan_mrpack_archive_install(&archive, &game_dir, &MrpackInstallOptions::default())
        .unwrap();
    assert_eq!(plan.to_download.len(), 2);
    assert_eq!(plan.up_to_date.len(), 0);

    let report = run_install_archive(&archive, &game_dir, &MrpackInstallOptions::default())
        .await
        .unwrap();
    assert_eq!(report.files_downloaded, 2);
    assert_eq!(report.files_up_to_date, 0);
    assert_eq!(report.files_skipped, 0);
    assert_eq!(report.downloaded_paths, vec!["mods/a.jar", "mods/fallback.jar"]);
    assert_eq!(report.bytes_downloaded, (MOD_A.len() + FALLBACK_MOD.len()) as u64);
    assert_eq!(report.warnings.len(), 1);
    assert!(
        report.warnings[0].contains("repli") && report.warnings[0].contains("mods/fallback.jar"),
        "avertissement inattendu : {:?}",
        report.warnings
    );
    assert_eq!(fs::read(game_dir.join("mods/a.jar")).unwrap(), MOD_A);
    assert_eq!(
        fs::read(game_dir.join("mods/fallback.jar")).unwrap(),
        FALLBACK_MOD
    );
    assert_eq!(
        fs::read(game_dir.join("mods/utilisateur.jar")).unwrap(),
        b"mod-utilisateur"
    );
    assert_eq!(server.hits(), 3);

    // Seconde exécution : idempotence complète, aucun nouvel accès réseau.
    let second = run_install_archive(&archive, &game_dir, &MrpackInstallOptions::default())
        .await
        .unwrap();
    assert_eq!(second.files_downloaded, 0);
    assert_eq!(second.files_up_to_date, 2);
    assert_eq!(second.bytes_downloaded, 0);
    assert!(second.downloaded_paths.is_empty());
    assert!(second.warnings.is_empty());
    assert_eq!(server.hits(), 3);
    assert_eq!(
        list_dir_names(&game_dir.join("mods")),
        vec!["a.jar", "fallback.jar", "utilisateur.jar"]
    );
}

#[tokio::test]
async fn overrides_ecrasent_fichier_telecharge() {
    let dir = tempdir().unwrap();
    let mut routes = HashMap::new();
    routes.insert(
        "/shared.txt".to_string(),
        (200, SHARED_DOWNLOAD.to_vec()),
    );
    let server = LocalServer::start(routes).await;

    let files = vec![file_json_with_downloads(
        "config/shared.txt",
        SHARED_DOWNLOAD,
        vec![server.url("/shared.txt")],
        None,
    )];
    let archive = dir.path().join("pack.mrpack");
    let index = index_json(files);
    build_zip(
        &archive,
        &[
            (MRPACK_INDEX_PATH, index.as_bytes()),
            ("overrides/config/shared.txt", SHARED_OVERRIDE),
        ],
    );

    let game_dir = dir.path().join("game");
    let plan = plan_mrpack_archive_install(&archive, &game_dir, &MrpackInstallOptions::default())
        .unwrap();
    assert_eq!(plan.to_download.len(), 1);
    assert_eq!(plan.overrides, vec!["config/shared.txt"]);

    let report = run_install_archive(&archive, &game_dir, &MrpackInstallOptions::default())
        .await
        .unwrap();
    assert_eq!(report.files_downloaded, 1);
    assert_eq!(report.bytes_downloaded, SHARED_DOWNLOAD.len() as u64);
    assert_eq!(report.downloaded_paths, vec!["config/shared.txt"]);
    assert_eq!(report.overrides_extracted, 1);
    assert_eq!(report.overrides, vec!["config/shared.txt"]);
    // L'override est appliqué après le téléchargement et gagne.
    assert_eq!(
        fs::read(game_dir.join("config/shared.txt")).unwrap(),
        SHARED_OVERRIDE
    );
}

#[tokio::test]
async fn echec_hash_ne_laisse_pas_de_fichier_corrompu() {
    let dir = tempdir().unwrap();
    assert_eq!(GOOD_BYTES.len(), BAD_BYTES.len());
    let mut routes = HashMap::new();
    routes.insert("/mods/bad".to_string(), (200, BAD_BYTES.to_vec()));
    routes.insert("/mods/bad2".to_string(), (200, BAD_BYTES.to_vec()));
    let server = LocalServer::start(routes).await;

    // Cas 1 : SHA-512 seul, même taille que la taille annoncée : seule la
    // vérification SHA-512 après téléchargement peut détecter la corruption.
    let files = vec![json!({
        "path": "mods/corrupt.jar",
        "hashes": { "sha512": sha512_hex(GOOD_BYTES) },
        "downloads": [server.url("/mods/bad")],
        "fileSize": BAD_BYTES.len(),
    })];
    let archive = dir.path().join("corrupt.mrpack");
    let index = index_json(files);
    build_zip(&archive, &[(MRPACK_INDEX_PATH, index.as_bytes())]);

    let game_dir = dir.path().join("game1");
    let error = run_install_archive(&archive, &game_dir, &MrpackInstallOptions::default())
        .await
        .unwrap_err();
    let text = error.to_string();
    assert!(
        text.contains("mods/corrupt.jar"),
        "chemin absent de l'erreur : {text}"
    );
    assert!(text.contains("/mods/bad"), "URL absente de l'erreur : {text}");
    assert!(text.contains("SHA-512"), "algorithme absent : {text}");
    assert!(!game_dir.join("mods/corrupt.jar").exists());
    assert!(list_dir_names(&game_dir.join("mods")).is_empty());

    // Cas 2 : fichier local déjà corrompu + téléchargement d'un contenu de
    // hash invalide : le fichier existant n'est pas écrasé et aucun temporaire
    // ne subsiste.
    let files = vec![file_json_with_downloads(
        "mods/local-corrupt.jar",
        GOOD_BYTES,
        vec![server.url("/mods/bad2")],
        None,
    )];
    let archive2 = dir.path().join("corrupt2.mrpack");
    let index2 = index_json(files);
    build_zip(&archive2, &[(MRPACK_INDEX_PATH, index2.as_bytes())]);

    let game_dir2 = dir.path().join("game2");
    write_file(&game_dir2, "mods/local-corrupt.jar", b"already-bad");
    let error = run_install_archive(&archive2, &game_dir2, &MrpackInstallOptions::default())
        .await
        .unwrap_err();
    let text = error.to_string();
    assert!(
        text.contains("mods/local-corrupt.jar"),
        "chemin absent de l'erreur : {text}"
    );
    assert!(text.contains("/mods/bad2"), "URL absente de l'erreur : {text}");
    assert_eq!(
        fs::read(game_dir2.join("mods/local-corrupt.jar")).unwrap(),
        b"already-bad"
    );
    assert_eq!(
        list_dir_names(&game_dir2.join("mods")),
        vec!["local-corrupt.jar"]
    );
}

#[tokio::test]
async fn installation_depuis_dossier_et_limite_prism() {
    let dir = tempdir().unwrap();
    let files = vec![file_json("mods/a.jar", MOD_A, None)];
    let index_text = index_json(files);

    // Dossier décompressé avec index + overrides voisins.
    let pack_dir = dir.path().join("pack");
    write_file(&pack_dir, MRPACK_INDEX_PATH, index_text.as_bytes());
    write_file(&pack_dir, "overrides/options.txt", b"dir-common\n");
    write_file(&pack_dir, "client-overrides/options.txt", b"dir-client\n");
    write_file(&pack_dir, "server-overrides/server.properties", b"dir-server\n");
    let index_path = pack_dir.join(MRPACK_INDEX_PATH);

    let game_dir = dir.path().join("game-client");
    write_file(&game_dir, "mods/a.jar", MOD_A);

    let plan = plan_mrpack_dir_install(&index_path, &game_dir, &MrpackInstallOptions::default())
        .unwrap();
    assert_eq!(plan.up_to_date, vec!["mods/a.jar"]);
    assert!(plan.to_download.is_empty());
    assert_eq!(plan.overrides, vec!["options.txt"]);

    let report = run_install_dir(&index_path, &game_dir, &MrpackInstallOptions::default())
        .await
        .unwrap();
    assert_eq!(report.files_downloaded, 0);
    assert_eq!(report.files_up_to_date, 1);
    assert_eq!(report.overrides_extracted, 1);
    assert_eq!(report.overrides, vec!["options.txt"]);
    assert_eq!(
        fs::read_to_string(game_dir.join("options.txt")).unwrap(),
        "dir-client\n"
    );
    assert!(!game_dir.join("server.properties").exists());

    // Côté serveur : server-overrides appliqué, client-overrides ignoré.
    let server_dir = dir.path().join("game-server");
    write_file(&server_dir, "mods/a.jar", MOD_A);
    let server_report = run_install_dir(
        &index_path,
        &server_dir,
        &MrpackInstallOptions::for_side(MrpackSide::Server),
    )
    .await
    .unwrap();
    assert_eq!(server_report.overrides_extracted, 2);
    assert_eq!(
        server_report.overrides,
        vec!["options.txt", "server.properties"]
    );
    assert_eq!(
        fs::read_to_string(server_dir.join("options.txt")).unwrap(),
        "dir-common\n"
    );
    assert_eq!(
        fs::read_to_string(server_dir.join("server.properties")).unwrap(),
        "dir-server\n"
    );

    // Limite Prism : seul `mrpack/modrinth.index.json` est conservé, sans
    // dossiers d'overrides voisins. L'installation reste valide et n'extrait
    // aucun override.
    let prism_dir = dir.path().join("prism/mrpack");
    write_file(&prism_dir, MRPACK_INDEX_PATH, index_text.as_bytes());
    let prism_game = dir.path().join("prism/minecraft");
    write_file(&prism_game, "mods/a.jar", MOD_A);
    let prism_report = run_install_dir(
        &prism_dir.join(MRPACK_INDEX_PATH),
        &prism_game,
        &MrpackInstallOptions::default(),
    )
    .await
    .unwrap();
    assert_eq!(prism_report.files_downloaded, 0);
    assert_eq!(prism_report.files_up_to_date, 1);
    assert_eq!(prism_report.overrides_extracted, 0);
    assert!(prism_report.overrides.is_empty());
}

#[cfg(unix)]
#[tokio::test]
async fn dossier_refuse_les_liens_symboliques_dans_les_overrides() {
    use std::os::unix::fs::symlink;

    let dir = tempdir().unwrap();
    let outside = dir.path().join("secret.txt");
    fs::write(&outside, b"secret").unwrap();
    let pack_dir = dir.path().join("pack");
    write_file(&pack_dir, MRPACK_INDEX_PATH, index_json(Vec::new()).as_bytes());
    fs::create_dir_all(pack_dir.join("overrides")).unwrap();
    symlink(&outside, pack_dir.join("overrides/fuite.txt")).unwrap();

    let game_dir = dir.path().join("game");
    let error = plan_mrpack_dir_install(
        &pack_dir.join(MRPACK_INDEX_PATH),
        &game_dir,
        &MrpackInstallOptions::default(),
    )
    .unwrap_err();
    assert!(
        error.to_string().contains("lien symbolique"),
        "erreur inattendue : {error}"
    );
    assert!(run_install_dir(
        &pack_dir.join(MRPACK_INDEX_PATH),
        &game_dir,
        &MrpackInstallOptions::default(),
    )
    .await
    .is_err());
    assert!(!game_dir.join("fuite.txt").exists());
}
