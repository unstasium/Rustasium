//! Tests de la commande `launcher run` : lancement exclusif du moteur Rust.
//!
//! Chaque test lance le binaire du launcher dans un sous-processus avec son
//! propre environnement. Aucun JRE, manifeste Mojang ou accès réseau n'est
//! nécessaire : un faux moteur shell est fourni via `MCRS_ENGINE_BIN`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn launcher() -> Command {
    Command::new(env!("CARGO_BIN_EXE_launcher"))
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let unique = format!(
            "mcrs-engine-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("horloge avant l'époque Unix")
                .as_nanos()
        );
        let path = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&path).expect("création du dossier temporaire");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(unix)]
#[test]
fn run_lance_le_moteur_rust_dans_son_dossier_de_donnees() {
    use std::os::unix::fs::PermissionsExt;

    let temp = TempDir::new("run");
    let root = temp.path();
    let engine = root.join("faux-minecraft_rs");
    std::fs::write(
        &engine,
        "#!/bin/sh\necho \"bonjour du moteur:$PWD\"\nexit 0\n",
    )
    .unwrap();
    std::fs::set_permissions(&engine, std::fs::Permissions::from_mode(0o755)).unwrap();
    let launcher_dir = root.join("launcher-data");
    let engine_data = root.join("engine-data");

    let output = launcher()
        .arg("--dir")
        .arg(&launcher_dir)
        .args(["run"])
        .env("MCRS_ENGINE_BIN", &engine)
        .env("MCRS_ENGINE_DATA_DIR", &engine_data)
        .output()
        .expect("exécution du launcher");

    assert!(
        output.status.success(),
        "stderr: {}\nstdout: {}",
        stderr(&output),
        stdout(&output)
    );
    let text = stdout(&output);
    assert!(
        text.contains(&format!(
            "bonjour du moteur:{}",
            engine_data.display()
        )),
        "sortie du moteur ou cwd inattendu :\n{text}"
    );
    assert!(engine_data.is_dir());
    assert!(text.contains("code 0"), "stdout :\n{text}");
}

#[test]
fn run_sans_moteur_donne_une_erreur_claire() {
    let temp = TempDir::new("run-absent");
    let root = temp.path();
    let missing = root.join("moteur-introuvable");
    let output = launcher()
        .arg("--dir")
        .arg(root.join("launcher-data"))
        .args(["run"])
        .env("MCRS_ENGINE_BIN", &missing)
        .env("MCRS_ENGINE_DATA_DIR", root.join("engine-data"))
        .output()
        .expect("exécution du launcher");

    assert!(!output.status.success());
    assert_eq!(output.status.code(), Some(1));
    let error = stderr(&output);
    assert!(
        error.contains("moteur Rust introuvable"),
        "erreur peu claire :\n{error}"
    );
    assert!(
        error.contains("MCRS_ENGINE_BIN"),
        "message sans piste de résolution :\n{error}"
    );
}
