//! Lancement du moteur Rust `minecraft_rs` — **chemin exclusif du launcher**.
//!
//! Le launcher (interface graphique et CLI) ne lance plus Java/JRE/LWJGL, ne
//! télécharge plus de manifeste Mojang et n'a plus besoin de compte Microsoft :
//! il exécute directement le binaire moteur Rust dans son dossier de données
//! (`${XDG_DATA_HOME:-~/.local/share}/minecraft-rust`, surchargeable par
//! `MCRS_ENGINE_DATA_DIR`). Le flux Java historique de [`crate::launch`] reste
//! compilé pour compatibilité et tests, mais n'est plus appelé.
//!
//! ```text
//! résolution du binaire : MCRS_ENGINE_BIN > voisin de l'exécutable > repli dev
//! données du moteur     : MCRS_ENGINE_DATA_DIR > dirs::data_dir()/minecraft-rust
//! bootstrap             : fusion sans écrasement de assets/ et minecraft_data_json/
//! ```

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use tokio::sync::broadcast;

use crate::error::{Error, Result};
use crate::launch::{spawn_process, GameControl, GameEvent, ProcessKind, ProcessSpec};

/// Variable d'environnement qui fixe explicitement le binaire moteur.
pub const ENV_ENGINE_BIN: &str = "MCRS_ENGINE_BIN";
/// Variable d'environnement qui surcharge le dossier de données du moteur.
pub const ENV_ENGINE_DATA_DIR: &str = "MCRS_ENGINE_DATA_DIR";
/// Désactive le provisionnement réseau des assets Minecraft (tests hors ligne).
pub const ENV_SKIP_ASSET_SETUP: &str = "MCRS_SKIP_ASSET_SETUP";
/// Nom du binaire moteur (suffixe `.exe` ajouté sous Windows).
pub const ENGINE_BINARY_NAME: &str = "minecraft_rs";
/// Nom du dossier de données du moteur sous `dirs::data_dir()`.
pub const ENGINE_DATA_DIR_NAME: &str = "minecraft-rust";

/// Nom du binaire moteur sur la plateforme courante.
fn engine_binary_name() -> String {
    format!("{ENGINE_BINARY_NAME}{}", std::env::consts::EXE_SUFFIX)
}

/// Message d'erreur actionnable quand aucun binaire moteur n'est trouvé.
pub fn missing_engine_message() -> String {
    format!(
        "moteur Rust introuvable (binaire « {} »). Définissez {}, placez-le à côté \
         du launcher, ou compilez-le avec `cargo build --release --bin {}` \
         (recherche aussi dans target/release et target/debug).",
        engine_binary_name(),
        ENV_ENGINE_BIN,
        ENGINE_BINARY_NAME
    )
}

/// Résout le binaire du moteur Rust.
///
/// Ordre de recherche :
/// 1. `MCRS_ENGINE_BIN` (chemin explicite ; s'il est défini mais invalide,
///    aucun autre emplacement n'est essayé afin de ne pas masquer une
///    configuration erronée) ;
/// 2. à côté de l'exécutable courant (`minecraft_rs[.exe]`, cas du `.deb`
///    `/opt/minecraft-rust/launcher-ui` et `/opt/minecraft-rust/minecraft_rs`) ;
/// 3. repli développement : `target/release/minecraft_rs[.exe]` puis
///    `target/debug/minecraft_rs[.exe]`, en remontant les parents du dossier
///    courant puis du dossier de l'exécutable.
pub fn engine_executable() -> Option<PathBuf> {
    let env_bin = std::env::var_os(ENV_ENGINE_BIN);
    let current_exe = std::env::current_exe().ok();
    let current_dir = std::env::current_dir().ok();
    resolve_engine_executable(env_bin.as_deref(), current_exe.as_deref(), current_dir.as_deref())
}

/// Cœur testable de [`engine_executable`] (environnement injecté).
fn resolve_engine_executable(
    env_bin: Option<&OsStr>,
    current_exe: Option<&Path>,
    current_dir: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(raw) = env_bin {
        if !raw.is_empty() {
            let candidate = PathBuf::from(raw);
            return candidate.is_file().then_some(candidate);
        }
    }

    let binary = engine_binary_name();
    if let Some(exe) = current_exe {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join(&binary);
            if sibling.is_file() {
                return Some(sibling);
            }
        }
    }

    let mut roots: Vec<&Path> = Vec::new();
    if let Some(cwd) = current_dir {
        roots.push(cwd);
    }
    if let Some(exe) = current_exe {
        if let Some(dir) = exe.parent() {
            roots.push(dir);
        }
    }
    for profile in ["release", "debug"] {
        for root in &roots {
            for ancestor in root.ancestors() {
                let candidate = ancestor.join("target").join(profile).join(&binary);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

/// Dossier de données du moteur (`cwd` du processus `minecraft_rs`).
///
/// Priorité : `MCRS_ENGINE_DATA_DIR` (tests / surcharge), sinon
/// `dirs::data_dir()/minecraft-rust` (soit `${XDG_DATA_HOME:-~/.local/share}/
/// minecraft-rust` sous Linux).
pub fn engine_data_dir() -> Result<PathBuf> {
    if let Ok(dir) = std::env::var(ENV_ENGINE_DATA_DIR) {
        if !dir.trim().is_empty() {
            return Ok(PathBuf::from(dir));
        }
    }
    let data = dirs::data_dir().ok_or_else(|| {
        Error::msg(format!(
            "impossible de déterminer le dossier de données utilisateur ; \
             définissez {ENV_ENGINE_DATA_DIR}"
        ))
    })?;
    Ok(data.join(ENGINE_DATA_DIR_NAME))
}

/// Prépare le dossier de données du moteur et fusionne ses ressources.
///
/// Retourne le dossier de données à utiliser comme `current_dir` du moteur.
/// Le dossier d'installation est le parent du binaire moteur (par exemple
/// `/opt/minecraft-rust/` pour `/opt/minecraft-rust/minecraft_rs`).
pub fn prepare_engine_data_dir(engine_executable: &Path) -> Result<PathBuf> {
    let data_dir = engine_data_dir()?;
    let install_dir = engine_executable.parent().unwrap_or_else(|| Path::new("."));
    bootstrap_engine_data(&data_dir, install_dir)?;
    Ok(data_dir)
}

/// Crée le dossier de données et y fusionne `assets/` et
/// `minecraft_data_json/` depuis `install_dir`, sans jamais écraser un fichier
/// déjà présent (fusion idempotente).
///
/// Si une source n'existe pas (mode développement sans données à côté du
/// binaire), le dossier de données est simplement créé et la fonction réussit.
pub fn bootstrap_engine_data(data_dir: &Path, install_dir: &Path) -> Result<()> {
    std::fs::create_dir_all(data_dir).map_err(|e| Error::io(data_dir, e))?;
    for name in ["assets", "minecraft_data_json"] {
        let source = install_dir.join(name);
        if source.is_dir() {
            let destination = data_dir.join(name);
            merge_dir_no_overwrite(&source, &destination)?;
        }
    }
    Ok(())
}

/// Copie récursivement `source` vers `destination` sans écraser l'existant.
fn merge_dir_no_overwrite(source: &Path, destination: &Path) -> Result<()> {
    std::fs::create_dir_all(destination).map_err(|e| Error::io(destination, e))?;
    if source == destination {
        return Ok(());
    }
    if let (Ok(src), Ok(dst)) = (
        std::fs::canonicalize(source),
        std::fs::canonicalize(destination),
    ) {
        if src == dst {
            return Ok(());
        }
    }
    let entries = std::fs::read_dir(source).map_err(|e| Error::io(source, e))?;
    for entry in entries {
        let entry = entry.map_err(|e| Error::io(source, e))?;
        let src_path = entry.path();
        let dst_path = destination.join(entry.file_name());
        let metadata = std::fs::metadata(&src_path).map_err(|e| Error::io(&src_path, e))?;
        if metadata.is_dir() {
            merge_dir_no_overwrite(&src_path, &dst_path)?;
        } else if metadata.is_file() && !dst_path.exists() {
            std::fs::copy(&src_path, &dst_path).map_err(|e| Error::io(&dst_path, e))?;
        }
    }
    Ok(())
}

/// Lance le moteur Rust en arrière-plan et renvoie sa poignée + ses événements.
///
/// Le processus tourne avec `current_dir(data_dir)`, `stdin` nul, `stdout` et
/// `stderr` redirigés vers le journal `log_path` et vers le flux
/// [`GameEvent::Line`]. L'arrêt passe par [`GameControl::stop`] (SIGTERM puis
/// SIGKILL). Les événements sont les mêmes que pour [`crate::launch::spawn_game`] :
/// lignes de console, `Exited(code)` ou `Error(message)`.
pub fn spawn_engine(
    handle: &tokio::runtime::Handle,
    engine: impl Into<PathBuf>,
    data_dir: impl Into<PathBuf>,
    log_path: impl Into<PathBuf>,
    capacity: usize,
) -> (GameControl, broadcast::Receiver<GameEvent>) {
    spawn_engine_with_env(handle, engine, data_dir, log_path, capacity, Vec::new())
}

/// Variante de [`spawn_engine`] qui ajoute des variables d'environnement au
/// processus moteur (par exemple `MCRS_LAUNCHER_DIR` pour lui transmettre la
/// racine de données du launcher).
pub fn spawn_engine_with_env(
    handle: &tokio::runtime::Handle,
    engine: impl Into<PathBuf>,
    data_dir: impl Into<PathBuf>,
    log_path: impl Into<PathBuf>,
    capacity: usize,
    envs: Vec<(String, String)>,
) -> (GameControl, broadcast::Receiver<GameEvent>) {
    let engine = engine.into();
    let spec = ProcessSpec {
        header: format!(
            "=== {} {} — lancement du moteur Rust ===\n{}\n\n",
            crate::launch::LAUNCHER_NAME,
            env!("CARGO_PKG_VERSION"),
            engine.display()
        ),
        program: engine,
        args: Vec::new(),
        cwd: data_dir.into(),
        log_path: log_path.into(),
        envs,
    };
    spawn_process(handle, spec, ProcessKind::Engine, capacity)
}

/// Vérifie qu'une racine d'installation (`~/.minecraft` ou dossier du
/// launcher) contient de quoi alimenter le moteur : client.jar 1.20.1/1.20 et
/// un index d'assets dont l'objet panorama du menu est présent sur disque.
pub fn root_has_engine_assets(root: &Path) -> bool {
    let jar = ["versions/1.20.1/1.20.1.jar", "versions/1.20/1.20.jar"]
        .iter()
        .any(|rel| root.join(rel).is_file());
    if !jar {
        return false;
    }
    let Ok(entries) = std::fs::read_dir(root.join("assets/indexes")) else {
        return false;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) else {
            continue;
        };
        let Some(hash) = json
            .get("objects")
            .and_then(|o| o.get("minecraft/textures/gui/title/background/panorama_0.png"))
            .and_then(|o| o.get("hash"))
            .and_then(|h| h.as_str())
        else {
            continue;
        };
        let prefix = hash.get(..2).unwrap_or("00");
        if root.join("assets/objects").join(prefix).join(hash).is_file() {
            return true;
        }
    }
    false
}

/// Ressources Minecraft 1.20.1 déjà exploitables par le moteur ?
///
/// Vrai si `~/.minecraft` ou le dossier du launcher contient le client et le
/// panorama du menu, ou si le dossier de données du moteur a déjà extrait le
/// panorama lors d'un lancement précédent. Évite de retélécharger ~300 Mo
/// d'assets quand tout est déjà là.
pub fn minecraft_assets_available(paths: &crate::LauncherPaths) -> bool {
    if root_has_engine_assets(paths.root()) {
        return true;
    }
    if dirs::home_dir().is_some_and(|home| root_has_engine_assets(&home.join(".minecraft"))) {
        return true;
    }
    engine_data_dir().is_ok_and(|dir| {
        dir.join("assets/minecraft/textures/gui/title/background/panorama_0.png")
            .is_file()
    })
}

/// Télécharge (si absents) le client 1.20.1 et les assets officiels dans le
/// dossier du launcher (`paths`) afin que le moteur Rust dispose des textures,
/// du panorama du menu, des langues et des sons.
///
/// Aucune JRE/Java n'est requise : seuls `meta/versions/1.20.1.json`,
/// `versions/1.20.1/1.20.1.jar` et `assets/{indexes,objects}` sont récupérés
/// depuis les serveurs officiels Mojang — le moteur lit ces emplacements via
/// `meta/versions` (racine du launcher, cf. `src/assets.rs`).
///
/// Retourne `true` si au moins un fichier a été téléchargé (ou `false` si les
/// ressources sont déjà exploitables ou si [`ENV_SKIP_ASSET_SETUP`] est
/// défini). En cas d'échec réseau, renvoie l'erreur (l'appelant peut lancer
/// le moteur sans).
pub async fn ensure_minecraft_assets(
    paths: &crate::LauncherPaths,
    progress: std::sync::Arc<dyn crate::download::Progress>,
) -> Result<bool> {
    use crate::assets::{ensure_asset_index, install_assets};
    use crate::download::{DownloadTask, Downloader};
    use crate::install::{ensure_manifest, resolve_version};
    use crate::meta::resolve::client_download;

    if std::env::var_os(ENV_SKIP_ASSET_SETUP).is_some() || minecraft_assets_available(paths) {
        return Ok(false);
    }

    let version_id = crate::SUPPORTED_VERSION;
    let downloader = Downloader::new(8, progress)?;
    let manifest = ensure_manifest(paths, &downloader, false).await?;
    let resolved = resolve_version(paths, &downloader, &manifest, version_id, false).await?;
    let mut downloaded = false;

    // 1) client.jar (textures, modèles, blockstates, polices…).
    let jar = paths.client_jar(version_id);
    if !jar.is_file() {
        if let Some(client) = client_download(&resolved) {
            let task = DownloadTask::new(client.url.clone(), jar)
                .with_integrity(Some(client.sha1.clone()), Some(client.size))
                .with_label(format!("client {version_id}"));
            let (outcome, _) = downloader.download_one(&task, false).await?;
            downloaded |= outcome.transferred();
        }
    }

    // 2) Index d'assets et objets (panorama du menu, langues, sons…).
    let index = ensure_asset_index(paths, &downloader, &resolved, false).await?;
    // 2a) Priorité au panorama du menu : même si le lot complet échoue en
    // cours de route (un objet en erreur fait échouer `download_batch`), le
    // vrai fond est déjà sur disque dans le dossier du launcher.
    let essential = crate::assets::essential_asset_index(&index);
    let essential_report = install_assets(paths, &downloader, &essential, false).await?;
    downloaded |= essential_report.files_downloaded > 0;
    // 2b) Lot complet (textures, langues, sons…).
    let report = install_assets(paths, &downloader, &index, false).await?;
    downloaded |= report.files_downloaded > 0;

    Ok(downloaded)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::time::Duration;

    /// Les tests qui manipulent les variables d'environnement ne doivent pas
    /// se chevaucher : le processus de test est multi-thread.
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    fn write_file(path: &Path, content: &str) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, content).unwrap();
    }

    #[test]
    fn resolution_env_explicite() {
        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("moteur-perso");
        write_file(&fake, "#!/bin/sh\nexit 0\n");
        assert_eq!(
            resolve_engine_executable(Some(fake.as_os_str()), None, None),
            Some(fake.clone())
        );

        // Un chemin explicite invalide ne retombe pas sur les autres candidats.
        let absent = dir.path().join("absent");
        let sibling = dir.path().join(engine_binary_name());
        write_file(&sibling, "#!/bin/sh\n");
        assert_eq!(
            resolve_engine_executable(Some(absent.as_os_str()), Some(&sibling), None),
            None
        );

        // Variable vide : ignorée, on passe au voisin de l'exécutable.
        assert_eq!(
            resolve_engine_executable(Some(OsStr::new("")), Some(&sibling), None),
            Some(sibling)
        );
    }

    #[test]
    fn resolution_env_public() {
        let _guard = ENV_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("minecraft_rs-test");
        write_file(&fake, "#!/bin/sh\nexit 0\n");
        let saved = std::env::var_os(ENV_ENGINE_BIN);
        std::env::set_var(ENV_ENGINE_BIN, &fake);
        assert_eq!(engine_executable(), Some(fake.clone()));
        std::env::set_var(ENV_ENGINE_BIN, dir.path().join("introuvable"));
        assert_eq!(engine_executable(), None);
        match saved {
            Some(value) => std::env::set_var(ENV_ENGINE_BIN, value),
            None => std::env::remove_var(ENV_ENGINE_BIN),
        }
    }

    #[test]
    fn resolution_voisin_de_l_exe() {
        let dir = tempfile::tempdir().unwrap();
        let bin_dir = dir.path().join("opt/minecraft-rust");
        let exe = bin_dir.join("launcher-ui");
        let engine = bin_dir.join(engine_binary_name());
        write_file(&exe, "");
        write_file(&engine, "");
        assert_eq!(
            resolve_engine_executable(None, Some(&exe), None),
            Some(engine)
        );
    }

    #[test]
    fn resolution_repli_dev_release_puis_debug() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let cwd = root.join("launcher/crates/launcher-core");
        std::fs::create_dir_all(&cwd).unwrap();
        let debug = root
            .join("target/debug")
            .join(engine_binary_name());
        write_file(&debug, "");
        assert_eq!(
            resolve_engine_executable(None, None, Some(&cwd)),
            Some(debug.clone())
        );

        let release = root
            .join("target/release")
            .join(engine_binary_name());
        write_file(&release, "");
        assert_eq!(
            resolve_engine_executable(None, None, Some(&cwd)),
            Some(release)
        );

        let elsewhere = tempfile::tempdir().unwrap();
        assert_eq!(
            resolve_engine_executable(None, None, Some(elsewhere.path())),
            None
        );
    }

    #[test]
    fn data_dir_surcharge_env() {
        let _guard = ENV_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let custom = dir.path().join("donnees-moteur");
        let saved = std::env::var_os(ENV_ENGINE_DATA_DIR);
        std::env::set_var(ENV_ENGINE_DATA_DIR, &custom);
        assert_eq!(engine_data_dir().unwrap(), custom);
        match saved {
            Some(value) => std::env::set_var(ENV_ENGINE_DATA_DIR, value),
            None => std::env::remove_var(ENV_ENGINE_DATA_DIR),
        }
    }

    #[test]
    fn bootstrap_copie_assets_et_donnees() {
        let dir = tempfile::tempdir().unwrap();
        let install = dir.path().join("install");
        let data = dir.path().join("data");
        write_file(&install.join("assets/minecraft/a.txt"), "asset-a");
        write_file(&install.join("assets/minecraft/sub/b.txt"), "asset-b");
        write_file(
            &install.join("minecraft_data_json/data/pc/1.20/blocks.json"),
            "{}",
        );
        // Fichier extérieur aux deux dossiers : ne doit pas être copié.
        write_file(&install.join("minecraft_rs"), "binaire");

        bootstrap_engine_data(&data, &install).unwrap();
        assert_eq!(
            std::fs::read_to_string(data.join("assets/minecraft/a.txt")).unwrap(),
            "asset-a"
        );
        assert_eq!(
            std::fs::read_to_string(data.join("assets/minecraft/sub/b.txt")).unwrap(),
            "asset-b"
        );
        assert_eq!(
            std::fs::read_to_string(
                data.join("minecraft_data_json/data/pc/1.20/blocks.json")
            )
            .unwrap(),
            "{}"
        );
        assert!(!data.join("minecraft_rs").exists());

        // Idempotence : un second appel ne casse rien et conserve le contenu.
        bootstrap_engine_data(&data, &install).unwrap();
        assert_eq!(
            std::fs::read_to_string(data.join("assets/minecraft/a.txt")).unwrap(),
            "asset-a"
        );
    }

    #[test]
    fn bootstrap_fusion_sans_ecrasement() {
        let dir = tempfile::tempdir().unwrap();
        let install = dir.path().join("install");
        let data = dir.path().join("data");
        write_file(&install.join("assets/a.txt"), "source-a");
        write_file(&install.join("assets/nouveau.txt"), "source-nouveau");
        write_file(&install.join("minecraft_data_json/data.json"), "source-data");
        // L'utilisateur a déjà un fichier modifié dans son dossier de données.
        write_file(&data.join("assets/a.txt"), "local-a");
        write_file(&data.join("minecraft_data_json/data.json"), "local-data");

        bootstrap_engine_data(&data, &install).unwrap();
        assert_eq!(
            std::fs::read_to_string(data.join("assets/a.txt")).unwrap(),
            "local-a",
            "un fichier existant ne doit jamais être écrasé"
        );
        assert_eq!(
            std::fs::read_to_string(data.join("assets/nouveau.txt")).unwrap(),
            "source-nouveau"
        );
        assert_eq!(
            std::fs::read_to_string(data.join("minecraft_data_json/data.json")).unwrap(),
            "local-data"
        );
    }

    #[test]
    fn bootstrap_sans_source_cree_uniquement_le_dossier() {
        let dir = tempfile::tempdir().unwrap();
        let install = dir.path().join("install-sans-donnees");
        let data = dir.path().join("data");
        std::fs::create_dir_all(&install).unwrap();
        bootstrap_engine_data(&data, &install).unwrap();
        assert!(data.is_dir());
        assert!(!data.join("assets").exists());
        assert!(!data.join("minecraft_data_json").exists());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn spawn_engine_flux_console_et_journal() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("faux-moteur");
        std::fs::write(
            &script,
            "#!/bin/sh\necho 'bonjour du moteur rust'\necho 'sortie erreur' >&2\nexit 0\n",
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let data_dir = dir.path().join("data");
        let log_path = dir.path().join("logs/latest.log");

        let handle = tokio::runtime::Handle::current();
        let (control, mut rx) = spawn_engine(&handle, &script, &data_dir, &log_path, 64);
        let (lines, exit_code) = tokio::time::timeout(Duration::from_secs(10), async {
            let mut lines = Vec::new();
            let mut exit_code = None;
            loop {
                match rx.recv().await {
                    Ok(GameEvent::Line(line)) => lines.push(line),
                    Ok(GameEvent::Exited(code)) => {
                        exit_code = Some(code);
                        break;
                    }
                    Ok(GameEvent::Error(e)) => panic!("erreur inattendue du moteur : {e}"),
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
            (lines, exit_code)
        })
        .await
        .expect("le faux moteur n'a pas terminé à temps");

        assert_eq!(exit_code, Some(0));
        assert!(
            lines.iter().any(|l| l.contains("bonjour du moteur rust")),
            "lignes console : {lines:?}"
        );
        assert!(
            lines.iter().any(|l| l.contains("sortie erreur")),
            "stderr doit aussi être relayé : {lines:?}"
        );
        assert!(control.pid() > 0);
        assert!(data_dir.is_dir(), "le cwd du moteur doit être créé");
        let log = std::fs::read_to_string(&log_path).unwrap();
        assert!(log.contains("bonjour du moteur rust"));
        assert!(log.contains("sortie erreur"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn spawn_engine_with_env_transmet_les_variables() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("faux-moteur-env");
        std::fs::write(
            &script,
            "#!/bin/sh\necho \"LDIR=$MCRS_LAUNCHER_DIR\"\necho \"AUTRE=$MCRS_AUTRE\"\nexit 0\n",
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let data_dir = dir.path().join("data");
        let log_path = dir.path().join("logs/latest.log");
        let attendu = dir.path().join("racine launcher");

        let handle = tokio::runtime::Handle::current();
        let (_control, mut rx) = spawn_engine_with_env(
            &handle,
            &script,
            &data_dir,
            &log_path,
            64,
            vec![
                (
                    crate::paths::ENV_DATA_DIR.to_string(),
                    attendu.display().to_string(),
                ),
                ("MCRS_AUTRE".to_string(), "valeur".to_string()),
            ],
        );
        let lines = tokio::time::timeout(Duration::from_secs(10), async {
            let mut lines = Vec::new();
            loop {
                match rx.recv().await {
                    Ok(GameEvent::Line(line)) => lines.push(line),
                    Ok(GameEvent::Exited(0)) => break,
                    Ok(GameEvent::Exited(code)) => panic!("code de sortie inattendu : {code}"),
                    Ok(GameEvent::Error(e)) => panic!("erreur inattendue du moteur : {e}"),
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
            lines
        })
        .await
        .expect("le faux moteur n'a pas terminé à temps");

        assert!(
            lines
                .iter()
                .any(|l| l == &format!("LDIR={}", attendu.display())),
            "MCRS_LAUNCHER_DIR non transmis : {lines:?}"
        );
        assert!(
            lines.iter().any(|l| l == "AUTRE=valeur"),
            "variable personnalisée non transmise : {lines:?}"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn spawn_engine_binaire_absent_emet_une_erreur_claire() {
        let dir = tempfile::tempdir().unwrap();
        let absent = dir.path().join("moteur-absent");
        let handle = tokio::runtime::Handle::current();
        let (_control, mut rx) = spawn_engine(
            &handle,
            &absent,
            dir.path().join("data"),
            dir.path().join("logs/latest.log"),
            16,
        );
        let event = tokio::time::timeout(Duration::from_secs(10), rx.recv())
            .await
            .expect("délai dépassé")
            .expect("événement attendu");
        match event {
            GameEvent::Error(e) => {
                assert!(e.contains("moteur Rust"), "message peu clair : {e}");
                assert!(e.contains("moteur-absent"), "message sans chemin : {e}");
            }
            other => panic!("événement inattendu : {other:?}"),
        }
    }

    #[test]
    fn root_has_engine_assets_exige_jar_et_objet_panorama() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert!(!root_has_engine_assets(root), "racine vide");

        // Un index sans objet panorama présent sur disque ne suffit pas.
        let hash = "ab0123456789abcdef0123456789abcdef012345";
        let indexes = root.join("assets/indexes");
        let objects = root.join("assets/objects/ab");
        let jar = root.join("versions/1.20.1/1.20.1.jar");
        std::fs::create_dir_all(&indexes).unwrap();
        std::fs::create_dir_all(&objects).unwrap();
        std::fs::create_dir_all(jar.parent().unwrap()).unwrap();
        std::fs::write(&jar, b"jar").unwrap();
        std::fs::write(
            indexes.join("5.json"),
            format!(
                "{{\"objects\":{{\"minecraft/textures/gui/title/background/panorama_0.png\":{{\"hash\":\"{hash}\",\"size\":1}}}}}}"
            ),
        )
        .unwrap();
        assert!(!root_has_engine_assets(root), "objet panorama absent");

        std::fs::write(objects.join(hash), b"png").unwrap();
        assert!(root_has_engine_assets(root), "jar + index + objet panorama");
        assert!(minecraft_assets_available(&crate::LauncherPaths::new(root)));

        // Sans JAR, rien n'est exploitable.
        std::fs::remove_file(&jar).unwrap();
        assert!(!root_has_engine_assets(root), "jar absent");
    }
}
