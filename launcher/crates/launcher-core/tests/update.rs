//! Tests d'intégration des mises à jour : manifeste, SHA-256 et remplacement.
//!
//! Aucun accès réseau externe : un serveur HTTP minimal (`std::net`) sert le
//! manifeste `latest.json` et une petite archive ZIP construite à la volée.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::Arc;
use std::thread;

use launcher_core::update::{
    apply_update, check_for_update, fetch_update, parse_version, sha256_file, sha256_hex,
    verify_sha256, StartupCheck, UpdateManifest, UpdateMode, DEFAULT_MANIFEST_URL,
};

/// Sert `routes` sur `127.0.0.1` et renvoie l'URL de base.
///
/// Le constructeur reçoit l'URL de base pour pouvoir la citer dans le
/// manifeste (URL de l'archive). Le thread serveur meurt avec le processus
/// de test.
fn serve<F>(build_routes: F) -> String
where
    F: FnOnce(&str) -> Vec<(&'static str, Vec<u8>)>,
{
    let listener = TcpListener::bind("127.0.0.1:0").expect("écoute locale");
    let addr = listener.local_addr().expect("adresse locale");
    let base = format!("http://{addr}");
    let routes: HashMap<String, Vec<u8>> = build_routes(&base)
        .into_iter()
        .map(|(path, body)| (path.to_string(), body))
        .collect();
    let routes = Arc::new(routes);
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let routes = Arc::clone(&routes);
            let _ = thread::spawn(move || handle(&mut stream, &routes));
        }
    });
    base
}

fn handle(stream: &mut TcpStream, routes: &HashMap<String, Vec<u8>>) {
    let Ok(clone) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(clone);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).unwrap_or(0) == 0 {
        return;
    }
    let path = request_line.split_whitespace().nth(1).unwrap_or("/");
    let path = path.split('?').next().unwrap_or("/");
    // Vide les en-têtes (requêtes GET sans corps).
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        if line == "\r\n" || line == "\n" {
            break;
        }
    }
    match routes.get(path) {
        Some(body) => respond(stream, "200 OK", body),
        None => respond(stream, "404 Not Found", &[]),
    }
}

fn respond(stream: &mut TcpStream, status: &str, body: &[u8]) {
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

/// Construit une archive ZIP en mémoire (`executable` ⇒ mode Unix 0755).
fn zip_with(entries: &[(&str, &[u8], bool)]) -> Vec<u8> {
    let mut buffer = Vec::new();
    {
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(&mut buffer));
        for (name, data, executable) in entries {
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated)
                .unix_permissions(if *executable { 0o755 } else { 0o644 });
            writer.start_file(*name, options).expect("entrée ZIP");
            writer.write_all(data).expect("écriture ZIP");
        }
        writer.finish().expect("finalisation ZIP");
    }
    buffer
}

fn manifest_json(version: &str, url: &str, sha256: &str, size: usize) -> String {
    serde_json::json!({
        "version": version,
        "date": "2026-10-13",
        "notes": "mise à jour de test",
        "url": url,
        "sha256": sha256,
        "size": size,
    })
    .to_string()
}

fn staging_leftovers(dest: &Path) -> bool {
    std::fs::read_dir(dest)
        .expect("lecture du dossier")
        .filter_map(|entry| entry.ok())
        .any(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(".mcrs-update-")
        })
}

#[tokio::test]
async fn aucune_mise_a_jour_si_version_egale_ou_superieure() {
    let digest = sha256_hex(b"archive");
    let base = serve(|base| {
        vec![(
            "/latest.json",
            manifest_json("1.0.0", &format!("{base}/update.zip"), &digest, 7).into_bytes(),
        )]
    });
    let url = format!("{base}/latest.json");

    assert!(check_for_update("1.0.0", &url).await.unwrap().is_none());
    assert!(check_for_update("1.0.1", &url).await.unwrap().is_none());
    assert!(check_for_update("v1.0.0", &url).await.unwrap().is_none());
    assert!(check_for_update("1.1.0", &url).await.unwrap().is_none());
}

#[tokio::test]
async fn mise_a_jour_detectee_et_manifeste_complet() {
    let digest = sha256_hex(b"archive");
    let base = serve(|base| {
        vec![(
            "/latest.json",
            manifest_json("1.1.0", &format!("{base}/update.zip"), &digest, 7).into_bytes(),
        )]
    });

    let info = check_for_update("1.0.0", &format!("{base}/latest.json"))
        .await
        .unwrap()
        .expect("mise à jour attendue");
    assert_eq!(info.version_string(), "1.1.0");
    assert_eq!(info.version, parse_version("1.1.0").unwrap());
    assert_eq!(info.manifest.notes.as_deref(), Some("mise à jour de test"));
    assert_eq!(info.manifest.date.as_deref(), Some("2026-10-13"));
    assert_eq!(info.manifest.size, Some(7));
}

#[tokio::test]
async fn manifeste_invalide_ou_absent_est_une_erreur() {
    let base = serve(|_| {
        vec![
            ("/latest.json", b"{ pas du json".to_vec()),
            (
                "/incomplet.json",
                br#"{"version":"2.0.0","url":"https://exemple/a.zip"}"#.to_vec(),
            ),
        ]
    });

    assert!(check_for_update("1.0.0", &format!("{base}/latest.json"))
        .await
        .is_err());
    assert!(
        check_for_update("1.0.0", &format!("{base}/incomplet.json"))
            .await
            .is_err(),
        "un manifeste sans sha256 doit être refusé"
    );
    assert!(fetch_update(&format!("{base}/absent.json")).await.is_err());
}

#[tokio::test]
async fn verification_au_demarrage_silencieuse_ou_manuelle() {
    let digest = sha256_hex(b"archive");
    let base = serve(|base| {
        vec![(
            "/latest.json",
            manifest_json("1.1.0", &format!("{base}/update.zip"), &digest, 7).into_bytes(),
        )]
    });
    let url = format!("{base}/latest.json");

    let silent = UpdateMode::Silent.check("1.0.0", &url).await;
    assert!(silent.is_update_available());
    assert_eq!(
        silent.update().map(|info| info.version_string()),
        Some("1.1.0")
    );

    let manual = UpdateMode::Manual.check("1.1.0", &url).await;
    assert!(matches!(manual, StartupCheck::UpToDate));

    // Port fermé : hors-ligne. Le mode silencieux ne produit aucune alerte,
    // le mode manuel conserve le détail pour l'interface.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let offline_url = format!("http://{}/latest.json", listener.local_addr().unwrap());
    drop(listener);

    assert!(matches!(
        UpdateMode::Silent.check("1.0.0", &offline_url).await,
        StartupCheck::Unavailable
    ));
    assert!(matches!(
        UpdateMode::Manual.check("1.0.0", &offline_url).await,
        StartupCheck::Offline(_)
    ));
}

#[tokio::test]
async fn url_de_manifeste_par_defaut_github() {
    assert_eq!(
        DEFAULT_MANIFEST_URL,
        "https://github.com/unstasium/Minecraft_Rust/releases/latest/download/latest.json"
    );
    assert_eq!(
        launcher_core::update::resolve_manifest_url(None, None),
        DEFAULT_MANIFEST_URL
    );
}

#[tokio::test]
async fn verification_sha256_de_fichier() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("payload.bin");
    std::fs::write(&file, b"abc").unwrap();

    let expected = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    assert_eq!(sha256_file(&file).await.unwrap(), expected);
    // La casse est tolérée.
    assert!(verify_sha256(&file, &expected.to_uppercase()).await.unwrap());

    std::fs::write(&file, b"abd").unwrap();
    assert!(!verify_sha256(&file, expected).await.unwrap());
}

#[tokio::test]
async fn application_remplace_les_fichiers_et_permissions() {
    let dest = tempfile::tempdir().unwrap();
    std::fs::write(dest.path().join("README.txt"), b"ancien").unwrap();
    std::fs::write(dest.path().join("launcher-ui"), b"ancien binaire").unwrap();
    std::fs::write(dest.path().join("perso.txt"), b"garde-moi").unwrap();

    let zip = zip_with(&[
        ("launcher-ui", b"nouveau binaire", true),
        ("launcher", b"nouveau cli", true),
        ("README.txt", b"nouveau readme", false),
        ("scripts/tool.sh", b"echo ok\n", true),
    ]);
    let base = serve(|base| {
        vec![
            ("/update.zip", zip.clone()),
            (
                "/latest.json",
                manifest_json(
                    "1.1.0",
                    &format!("{base}/update.zip"),
                    &sha256_hex(&zip),
                    zip.len(),
                )
                .into_bytes(),
            ),
        ]
    });

    let info = fetch_update(&format!("{base}/latest.json")).await.unwrap();
    apply_update(&info, dest.path()).await.unwrap();

    assert_eq!(
        std::fs::read(dest.path().join("README.txt")).unwrap(),
        b"nouveau readme"
    );
    assert_eq!(
        std::fs::read(dest.path().join("launcher-ui")).unwrap(),
        b"nouveau binaire"
    );
    assert!(dest.path().join("launcher").is_file());
    assert!(dest.path().join("scripts/tool.sh").is_file());
    // Les fichiers installés par l'utilisateur ne sont pas touchés.
    assert_eq!(
        std::fs::read(dest.path().join("perso.txt")).unwrap(),
        b"garde-moi"
    );
    // Le dossier temporaire de mise à jour est nettoyé.
    assert!(!staging_leftovers(dest.path()));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for name in ["launcher-ui", "launcher", "scripts/tool.sh"] {
            let mode = std::fs::metadata(dest.path().join(name))
                .unwrap()
                .permissions()
                .mode();
            assert_ne!(mode & 0o111, 0, "{name} devrait être exécutable");
        }
    }
}

#[tokio::test]
async fn application_refuse_une_archive_corrompue() {
    let dest = tempfile::tempdir().unwrap();
    std::fs::write(dest.path().join("README.txt"), b"ancien").unwrap();

    let zip = zip_with(&[("README.txt", b"nouveau", false)]);
    let mauvais_sha = sha256_hex(b"pas cette archive");
    let base = serve(|base| {
        vec![
            ("/update.zip", zip.clone()),
            (
                "/latest.json",
                manifest_json(
                    "1.1.0",
                    &format!("{base}/update.zip"),
                    &mauvais_sha,
                    zip.len(),
                )
                .into_bytes(),
            ),
        ]
    });

    let info = fetch_update(&format!("{base}/latest.json")).await.unwrap();
    let error = apply_update(&info, dest.path()).await.unwrap_err();
    assert!(
        matches!(error, launcher_core::Error::Sha256Mismatch { .. }),
        "erreur inattendue : {error}"
    );
    // Aucun fichier n'a été remplacé et le dossier temporaire est nettoyé.
    assert_eq!(
        std::fs::read(dest.path().join("README.txt")).unwrap(),
        b"ancien"
    );
    assert!(!staging_leftovers(dest.path()));
}

#[tokio::test]
async fn application_deballe_un_dossier_racine_unique() {
    let dest = tempfile::tempdir().unwrap();
    let zip = zip_with(&[
        ("minecraft_rs-portable-1.1.0/launcher", b"binaire", true),
        ("minecraft_rs-portable-1.1.0/README.txt", b"lisez-moi", false),
    ]);
    let base = serve(|base| {
        vec![
            ("/update.zip", zip.clone()),
            (
                "/latest.json",
                manifest_json(
                    "1.1.0",
                    &format!("{base}/update.zip"),
                    &sha256_hex(&zip),
                    zip.len(),
                )
                .into_bytes(),
            ),
        ]
    });

    let info = fetch_update(&format!("{base}/latest.json")).await.unwrap();
    apply_update(&info, dest.path()).await.unwrap();

    assert!(dest.path().join("launcher").is_file());
    assert!(dest.path().join("README.txt").is_file());
    assert!(!dest.path().join("minecraft_rs-portable-1.1.0").exists());
}

#[tokio::test]
async fn application_refuse_une_archive_vide() {
    let dest = tempfile::tempdir().unwrap();
    let zip = zip_with(&[]);
    let base = serve(|base| {
        vec![
            ("/update.zip", zip.clone()),
            (
                "/latest.json",
                manifest_json(
                    "1.1.0",
                    &format!("{base}/update.zip"),
                    &sha256_hex(&zip),
                    zip.len(),
                )
                .into_bytes(),
            ),
        ]
    });

    let info = fetch_update(&format!("{base}/latest.json")).await.unwrap();
    let error = apply_update(&info, dest.path()).await.unwrap_err();
    assert!(
        matches!(error, launcher_core::Error::UpdateArchive { .. }),
        "erreur inattendue : {error}"
    );
    assert!(!staging_leftovers(dest.path()));
}

/// Le manifeste sérialisé reste relisible tel quel (contrat de publication).
#[test]
fn aller_retour_du_manifeste() {
    let manifest = UpdateManifest {
        version: "0.3.0".to_string(),
        date: Some("2026-10-13".to_string()),
        notes: None,
        url: "https://exemple/update.zip".to_string(),
        sha256: sha256_hex(b"x"),
        size: Some(1),
    };
    let body = serde_json::to_string(&manifest).unwrap();
    let parsed = launcher_core::update::parse_manifest(&body, "memoire").unwrap();
    assert_eq!(parsed, manifest);
}
