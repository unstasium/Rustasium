#![allow(dead_code, unused_imports)]

//! Tests d'intégration du module mods : fixtures JSON et serveur HTTP local.
//!
//! Le module `mods` est public depuis `launcher_core::mods` ; ces tests
//! exercent donc exactement l'API utilisée par l'interface.

use std::collections::HashMap;
use std::sync::Arc;

use sha2::{Digest, Sha256, Sha512};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::RwLock;

const SUPPORTED_VERSION: &str = launcher_core::SUPPORTED_VERSION;

use launcher_core::mods;
use mods::curseforge::{CurseForgeClient, CurseSearchQuery, CurseVersionFilter};
use mods::local::PackKind;
use mods::model::Loader;
use mods::modrinth::{ModrinthClient, ModrinthSearchQuery};
use mods::{
    HashAlgorithm, InstallOutcome, ModInstallOptions, ModsManager, ReleaseChannel, UpdateOutcome,
};

const ROOT_BYTES: &[u8] = b"root-v2-payload";
const ROOT3_BYTES: &[u8] = b"root-v3-payload";
const DEP_BYTES: &[u8] = b"dep-payload";
const OPTIONAL_BYTES: &[u8] = b"optional-payload";
const CURSE_BYTES: &[u8] = b"curse-mod-payload";

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/tests/fixtures/mods/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap_or_else(|e| panic!("fixture {name} illisible : {e}"))
}

fn fill(template: &str, pairs: &[(&str, &str)]) -> String {
    let mut text = template.to_string();
    for (needle, value) in pairs {
        text = text.replace(needle, value);
    }
    text
}

fn sha512_hex(bytes: &[u8]) -> String {
    hex::encode(Sha512::digest(bytes))
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

#[derive(Clone)]
struct Route {
    status: u16,
    reason: &'static str,
    content_type: &'static str,
    body: Vec<u8>,
}

struct MockServer {
    base: String,
    routes: Arc<RwLock<HashMap<String, Route>>>,
    task: tokio::task::JoinHandle<()>,
}

impl MockServer {
    async fn spawn() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let routes: Arc<RwLock<HashMap<String, Route>>> = Arc::new(RwLock::new(HashMap::new()));
        let routes_task = routes.clone();
        let task = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let routes = routes_task.clone();
                tokio::spawn(async move {
                    let mut buffer = vec![0u8; 16 * 1024];
                    let n = socket.read(&mut buffer).await.unwrap_or(0);
                    let request = String::from_utf8_lossy(&buffer[..n]).to_string();
                    let path = request
                        .lines()
                        .next()
                        .and_then(|line| line.split_whitespace().nth(1))
                        .unwrap_or("/")
                        .split('?')
                        .next()
                        .unwrap_or("/")
                        .to_string();
                    let route = routes.read().await.get(&path).cloned().unwrap_or(Route {
                        status: 404,
                        reason: "Not Found",
                        content_type: "text/plain",
                        body: b"not found".to_vec(),
                    });
                    let headers = format!(
                        "HTTP/1.1 {} {}\r\nContent-Length: {}\r\nContent-Type: {}\r\nConnection: close\r\n\r\n",
                        route.status,
                        route.reason,
                        route.body.len(),
                        route.content_type
                    );
                    let _ = socket.write_all(headers.as_bytes()).await;
                    let _ = socket.write_all(&route.body).await;
                });
            }
        });
        Self {
            base: format!("http://{addr}"),
            routes,
            task,
        }
    }

    async fn set(&self, path: &str, route: Route) {
        self.routes.write().await.insert(path.to_string(), route);
    }

    async fn bytes(&self, path: &str, body: &[u8], content_type: &'static str) {
        self.set(
            path,
            Route {
                status: 200,
                reason: "OK",
                content_type,
                body: body.to_vec(),
            },
        )
        .await;
    }

    async fn json(&self, path: &str, value: &serde_json::Value) {
        self.bytes(
            path,
            &serde_json::to_vec(value).unwrap(),
            "application/json",
        )
        .await;
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn setup_modrinth(server: &MockServer) {
    server
        .json(
            "/v2/search",
            &serde_json::from_str(&fixture("modrinth_search.json")).unwrap(),
        )
        .await;
    let project: serde_json::Value =
        serde_json::from_str(&fixture("modrinth_project.json")).unwrap();
    server.json("/v2/project/rootproj", &project).await;
    server.json("/v2/project/root-mod", &project).await;

    let root_sha = sha512_hex(ROOT_BYTES);
    let dep_sha = sha512_hex(DEP_BYTES);
    let optional_sha = sha512_hex(OPTIONAL_BYTES);
    let versions = fill(
        &fixture("modrinth_versions.json"),
        &[
            ("__BASE__", &server.base),
            ("__ROOT_SHA__", &root_sha),
            ("__ROOT_SIZE__", &ROOT_BYTES.len().to_string()),
            ("__DEP_SHA__", &dep_sha),
            ("__DEP_SIZE__", &DEP_BYTES.len().to_string()),
            ("__OPTIONAL_SHA__", &optional_sha),
            ("__OPTIONAL_SIZE__", &OPTIONAL_BYTES.len().to_string()),
        ],
    );
    server
        .json(
            "/v2/project/rootproj/version",
            &serde_json::from_str(&versions).unwrap(),
        )
        .await;

    let dep_versions = fill(
        &fixture("modrinth_dep_versions.json"),
        &[
            ("__BASE__", &server.base),
            ("__DEP_SHA__", &dep_sha),
            ("__DEP_SIZE__", &DEP_BYTES.len().to_string()),
        ],
    );
    server
        .json(
            "/v2/project/dep/version",
            &serde_json::from_str(&dep_versions).unwrap(),
        )
        .await;

    let optional_versions = fill(
        &fixture("modrinth_optional_versions.json"),
        &[
            ("__BASE__", &server.base),
            ("__OPTIONAL_SHA__", &optional_sha),
            ("__OPTIONAL_SIZE__", &OPTIONAL_BYTES.len().to_string()),
        ],
    );
    server
        .json(
            "/v2/project/optionalproj/version",
            &serde_json::from_str(&optional_versions).unwrap(),
        )
        .await;

    server
        .bytes(
            "/files/root-2.0.jar",
            ROOT_BYTES,
            "application/java-archive",
        )
        .await;
    server
        .bytes("/files/dep-1.0.jar", DEP_BYTES, "application/java-archive")
        .await;
    server
        .bytes(
            "/files/optional-1.0.jar",
            OPTIONAL_BYTES,
            "application/java-archive",
        )
        .await;
}

async fn set_root_v3(server: &MockServer) {
    let root3_sha = sha512_hex(ROOT3_BYTES);
    let versions = fill(
        &fixture("modrinth_versions_v3.json"),
        &[
            ("__BASE__", &server.base),
            ("__ROOT3_SHA__", &root3_sha),
            ("__ROOT3_SIZE__", &ROOT3_BYTES.len().to_string()),
        ],
    );
    server
        .json(
            "/v2/project/rootproj/version",
            &serde_json::from_str(&versions).unwrap(),
        )
        .await;
    server
        .bytes(
            "/files/root-3.0.jar",
            ROOT3_BYTES,
            "application/java-archive",
        )
        .await;
}

#[tokio::test]
async fn modrinth_recherche_projet_et_versions() {
    let server = MockServer::spawn().await;
    setup_modrinth(&server).await;
    let client = ModrinthClient::with_base_url(format!("{}/v2", server.base)).unwrap();

    let results = client
        .search(&ModrinthSearchQuery {
            query: "root".into(),
            game_version: Some("1.20.1".into()),
            loader: Some(Loader::Fabric),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(results.total_hits, 1);
    assert_eq!(results.hits[0].project_id, "rootproj");
    assert_eq!(results.hits[0].title, "Root Mod");

    let project = client.project("rootproj").await.unwrap();
    assert_eq!(project.slug, "root-mod");
    assert_eq!(project.loaders, vec!["fabric"]);

    let versions = client
        .versions(
            "rootproj",
            &mods::ModrinthVersionFilter {
                game_versions: vec!["1.20.1".into()],
                loaders: vec![Loader::Fabric],
                channel: Some(ReleaseChannel::Release),
            },
        )
        .await
        .unwrap();
    assert_eq!(versions.len(), 2, "la bêta doit être filtrée");
    assert!(versions.iter().all(|v| v.id != "root-v2-beta"));
}

#[tokio::test]
async fn modrinth_installation_dependances_et_lockfile() {
    let server = MockServer::spawn().await;
    setup_modrinth(&server).await;
    let client = ModrinthClient::with_base_url(format!("{}/v2", server.base)).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let manager = ModsManager::new(dir.path());

    let report = manager
        .install_modrinth_project(&client, "root-mod", &ModInstallOptions::default())
        .await
        .unwrap();

    assert_eq!(report.installed.len(), 2, "racine + dépendance obligatoire");
    let root = report
        .installed
        .iter()
        .find(|m| m.project_id == "rootproj")
        .unwrap();
    assert_eq!(root.file_name, "root-2.0.jar");
    assert_eq!(root.version_id, "root-v2");
    assert_eq!(root.outcome, InstallOutcome::Installed);
    assert_eq!(root.hash, sha512_hex(ROOT_BYTES));
    assert_eq!(root.hash_algorithm, HashAlgorithm::Sha512);
    assert!(manager.mods_dir().join("root-2.0.jar").is_file());
    assert!(manager.mods_dir().join("dep-1.0.jar").is_file());
    assert!(!manager.mods_dir().join("optional-1.0.jar").exists());
    assert!(report
        .warnings
        .iter()
        .any(|w| w.contains("optionalproj") && w.contains("non installée")));
    assert!(report
        .warnings
        .iter()
        .any(|w| w.contains("incompat") && w.contains("incompatible")));

    let lock = manager.load_lockfile().unwrap();
    assert_eq!(lock.mods.len(), 2);
    let root_lock = lock.get("rootproj").unwrap();
    assert_eq!(root_lock.version_id, "root-v2");
    assert_eq!(root_lock.file_name, "root-2.0.jar");
    assert_eq!(root_lock.hash, sha512_hex(ROOT_BYTES));
    assert_eq!(root_lock.hash_algorithm, HashAlgorithm::Sha512);
    assert_eq!(root_lock.source, mods::ModSource::Modrinth);
    assert_eq!(root_lock.title.as_deref(), Some("Root Mod"));
    assert_eq!(root_lock.slug.as_deref(), Some("root-mod"));
    assert!(lock.get("dep").is_some());

    // Réinstallation : le fichier valide n'est pas retéléchargé.
    let again = manager
        .install_modrinth_project(&client, "rootproj", &ModInstallOptions::default())
        .await
        .unwrap();
    let root = again
        .installed
        .iter()
        .find(|m| m.project_id == "rootproj")
        .unwrap();
    assert_eq!(root.outcome, InstallOutcome::AlreadyPresent);

    // Suppression : fichier et entrée de lockfile.
    assert!(manager.remove_mod("rootproj").unwrap());
    assert!(!manager.mods_dir().join("root-2.0.jar").exists());
    assert!(!manager.is_locked("rootproj").unwrap());
    assert!(!manager.remove_mod("rootproj").unwrap());
}

#[tokio::test]
async fn modrinth_dependances_optionnelles() {
    let server = MockServer::spawn().await;
    setup_modrinth(&server).await;
    let client = ModrinthClient::with_base_url(format!("{}/v2", server.base)).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let manager = ModsManager::new(dir.path());
    let options = ModInstallOptions {
        install_optional_dependencies: true,
        ..Default::default()
    };

    let report = manager
        .install_modrinth_project(&client, "rootproj", &options)
        .await
        .unwrap();
    assert_eq!(report.installed.len(), 3);
    assert!(manager.mods_dir().join("optional-1.0.jar").is_file());
    assert!(manager
        .load_lockfile()
        .unwrap()
        .get("optionalproj")
        .is_some());
    assert!(!report
        .warnings
        .iter()
        .any(|w| w.contains("optionalproj") && w.contains("non installée")));
}

#[tokio::test]
async fn modrinth_mise_a_jour_et_remplacement_ancien_fichier() {
    let server = MockServer::spawn().await;
    setup_modrinth(&server).await;
    let client = ModrinthClient::with_base_url(format!("{}/v2", server.base)).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let manager = ModsManager::new(dir.path());
    let options = ModInstallOptions::default();
    manager
        .install_modrinth_project(&client, "rootproj", &options)
        .await
        .unwrap();
    assert!(manager.mods_dir().join("root-2.0.jar").is_file());

    set_root_v3(&server).await;
    let report = manager.update_modrinth(&client, &options).await.unwrap();
    assert_eq!(report.updated_count(), 1);
    let root = report
        .updates
        .iter()
        .find(|u| u.project_id == "rootproj")
        .unwrap();
    assert_eq!(root.outcome, UpdateOutcome::Updated);
    assert_eq!(root.from_version, "root-v2");
    assert_eq!(root.to_version.as_deref(), Some("root-v3"));
    let dep = report
        .updates
        .iter()
        .find(|u| u.project_id == "dep")
        .unwrap();
    assert_eq!(dep.outcome, UpdateOutcome::UpToDate);

    assert!(!manager.mods_dir().join("root-2.0.jar").exists());
    assert!(manager.mods_dir().join("root-3.0.jar").is_file());
    let lock = manager.load_lockfile().unwrap();
    let root = lock.get("rootproj").unwrap();
    assert_eq!(root.version_id, "root-v3");
    assert_eq!(root.file_name, "root-3.0.jar");
    assert_eq!(root.hash, sha512_hex(ROOT3_BYTES));
}

#[tokio::test]
async fn modrinth_hash_sha512_invalide_refuse() {
    let server = MockServer::spawn().await;
    setup_modrinth(&server).await;
    // Remplace le hash de la racine par une valeur fausse.
    let bad = fill(
        &fixture("modrinth_versions.json"),
        &[
            ("__BASE__", &server.base),
            ("__ROOT_SHA__", &"00".repeat(64)),
            ("__ROOT_SIZE__", &ROOT_BYTES.len().to_string()),
            ("__DEP_SHA__", &sha512_hex(DEP_BYTES)),
            ("__DEP_SIZE__", &DEP_BYTES.len().to_string()),
            ("__OPTIONAL_SHA__", &sha512_hex(OPTIONAL_BYTES)),
            ("__OPTIONAL_SIZE__", &OPTIONAL_BYTES.len().to_string()),
        ],
    );
    server
        .json(
            "/v2/project/rootproj/version",
            &serde_json::from_str(&bad).unwrap(),
        )
        .await;
    let client = ModrinthClient::with_base_url(format!("{}/v2", server.base)).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let manager = ModsManager::new(dir.path());

    let error = manager
        .install_modrinth_project(&client, "rootproj", &ModInstallOptions::default())
        .await
        .unwrap_err();
    assert!(
        error.to_string().contains("hash sha512 invalide"),
        "erreur inattendue : {error}"
    );
    assert!(!manager.mods_dir().join("root-2.0.jar").exists());
    assert!(!manager.lockfile_path().exists());
}

#[tokio::test]
async fn curseforge_recherche_versions_et_installation() {
    let server = MockServer::spawn().await;
    let search: serde_json::Value =
        serde_json::from_str(&fixture("curseforge_search.json")).unwrap();
    server.json("/v1/mods/search", &search).await;
    let one_mod = serde_json::json!({ "data": search["data"][0].clone() });
    server.json("/v1/mods/123", &one_mod).await;

    let curse_sha = sha256_hex(CURSE_BYTES);
    let files = fill(
        &fixture("curseforge_files.json"),
        &[
            ("__BASE__", &server.base),
            ("__CURSE_SHA256__", &curse_sha),
            ("__CURSE_SIZE__", &CURSE_BYTES.len().to_string()),
        ],
    );
    server
        .json("/v1/mods/123/files", &serde_json::from_str(&files).unwrap())
        .await;
    server
        .bytes(
            "/curse/files/curse-mod-1.0.jar",
            CURSE_BYTES,
            "application/java-archive",
        )
        .await;

    let client = CurseForgeClient::with_base_url("cle-test", &server.base).unwrap();
    let results = client
        .search(&CurseSearchQuery {
            search: "curse".into(),
            game_version: Some("1.20.1".into()),
            loader: Some(Loader::Fabric),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(results.data.len(), 1);
    assert_eq!(results.data[0].id, 123);
    assert_eq!(results.data[0].name, "Curse Mod");

    let project = client.project(123).await.unwrap();
    assert_eq!(project.slug, "curse-mod");

    let filter = CurseVersionFilter {
        game_version: Some("1.20.1".into()),
        loader: Some(Loader::Fabric),
        channel: Some(ReleaseChannel::Release),
    };
    let versions = client.versions(123, &filter).await.unwrap();
    assert_eq!(versions.len(), 1, "la bêta doit être filtrée");
    assert_eq!(versions[0].file_name, "curse-mod-1.0.jar");

    let dir = tempfile::tempdir().unwrap();
    let manager = ModsManager::new(dir.path());
    let installed = manager
        .install_curseforge_latest(&client, &project, &filter)
        .await
        .unwrap();
    assert_eq!(installed.file_name, "curse-mod-1.0.jar");
    assert_eq!(installed.hash, curse_sha);
    assert_eq!(installed.hash_algorithm, HashAlgorithm::Sha256);
    assert!(manager.mods_dir().join("curse-mod-1.0.jar").is_file());
    let lock = manager.load_lockfile().unwrap();
    let entry = lock.get("123").unwrap();
    assert_eq!(entry.source, mods::ModSource::CurseForge);
    assert_eq!(entry.hash_algorithm, HashAlgorithm::Sha256);
}

#[test]
fn curseforge_sans_cle_est_desactive_avec_message() {
    let error = CurseForgeClient::new("   ").unwrap_err();
    let message = error.to_string();
    assert!(message.contains("CurseForge désactivé"));
    assert!(message.contains("curseforge_api_key"));
    assert!(message.contains("MCRS_CURSEFORGE_API_KEY"));

    let settings = launcher_core::settings::LauncherSettings {
        curseforge_api_key: "cle-settings".into(),
        ..Default::default()
    };
    assert!(settings.curseforge_enabled());
    assert!(CurseForgeClient::is_available(&settings));
    assert!(CurseForgeClient::from_settings(&settings).is_ok());
}

#[test]
fn gestion_locale_packs_et_activation() {
    let dir = tempfile::tempdir().unwrap();
    let manager = ModsManager::new(dir.path());
    manager.ensure_dirs().unwrap();

    let pack = manager.resourcepacks_dir().join("BeauPack");
    std::fs::create_dir_all(&pack).unwrap();
    std::fs::write(
        pack.join("pack.mcmeta"),
        r#"{"pack":{"pack_format":15,"description":"Très beau"}}"#,
    )
    .unwrap();

    let packs = manager.scan_resourcepacks().unwrap();
    assert_eq!(packs.len(), 1);
    assert_eq!(packs[0].name, "BeauPack");
    assert_eq!(packs[0].format, Some(15));
    assert!(packs[0].enabled);

    assert!(manager.set_resourcepack_enabled("BeauPack", false).unwrap());
    assert!(manager
        .resourcepacks_dir()
        .join("BeauPack.disabled")
        .is_dir());
    let packs = manager.scan_resourcepacks().unwrap();
    assert!(!packs[0].enabled);
    assert_eq!(packs[0].enabled_name(), "BeauPack");

    assert!(manager
        .delete_pack(PackKind::ResourcePack, "BeauPack")
        .unwrap());
    assert!(!manager
        .resourcepacks_dir()
        .join("BeauPack.disabled")
        .exists());
}

#[tokio::test]
async fn installation_d_un_pack_modrinth_dans_resourcepacks() {
    let server = MockServer::spawn().await;
    setup_modrinth(&server).await;
    let client = ModrinthClient::with_base_url(format!("{}/v2", server.base)).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let manager = ModsManager::new(dir.path());

    let versions = client
        .versions(
            "rootproj",
            &mods::ModrinthVersionFilter::new("1.20.1", Loader::Fabric),
        )
        .await
        .unwrap();
    let version = versions.first().unwrap();
    let path = manager
        .install_modrinth_pack(&client, version, PackKind::ResourcePack)
        .await
        .unwrap();

    assert!(path.starts_with(manager.resourcepacks_dir()));
    assert!(path.is_file());
    assert!(!manager
        .mods_dir()
        .join(version.primary_file().unwrap().filename.clone())
        .exists());
}
