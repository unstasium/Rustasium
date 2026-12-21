//! Tests de la résolution du dossier de données CLI (`--dir`,
//! `MCRS_LAUNCHER_DIR`, `data_dir` des réglages, défaut) et de l'aide `run`.
//!
//! Chaque test lance le binaire dans un sous-processus avec son propre
//! environnement : aucun état global du processus de test n'est modifié et
//! aucun accès réseau n'est effectué (`instances list` est purement local).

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

/// Répertoire temporaire nettoyé à la fin du test (même approche que
/// `java_cli.rs`, sans dépendance externe).
struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let unique = format!(
            "mcrs-launcher-{label}-{}-{}",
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

fn json_path(path: &Path) -> String {
    format!(
        "\"{}\"",
        path.to_string_lossy()
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
    )
}

#[test]
fn priorite_dir_env_reglages_sans_polluer_l_environnement() {
    let temp = TempDir::new("paths");
    let root = temp.path();
    let settings_dir = root.join("donnees-reglages");
    let env_dir = root.join("donnees-env");
    let cli_dir = root.join("donnees-cli");
    let config = root.join("config").join("settings.json");
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    std::fs::write(
        &config,
        format!("{{\"data_dir\": {}}}", json_path(&settings_dir)),
    )
    .unwrap();

    // 1. Sans --dir ni MCRS_LAUNCHER_DIR : data_dir des réglages.
    let output = launcher()
        .env_remove("MCRS_LAUNCHER_DIR")
        .env("MCRS_LAUNCHER_CONFIG", &config)
        .args(["instances", "list"])
        .output()
        .expect("exécution du launcher");
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(
        stdout(&output).contains(&settings_dir.join("instances").display().to_string()),
        "stdout: {}",
        stdout(&output)
    );

    // 2. MCRS_LAUNCHER_DIR prime sur data_dir des réglages.
    let output = launcher()
        .env("MCRS_LAUNCHER_DIR", &env_dir)
        .env("MCRS_LAUNCHER_CONFIG", &config)
        .args(["instances", "list"])
        .output()
        .expect("exécution du launcher");
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let text = stdout(&output);
    assert!(
        text.contains(&env_dir.join("instances").display().to_string()),
        "stdout: {text}"
    );
    assert!(
        !text.contains(&settings_dir.join("instances").display().to_string()),
        "les réglages ne doivent pas primer sur l'environnement : {text}"
    );

    // 3. --dir prime sur MCRS_LAUNCHER_DIR et les réglages.
    let output = launcher()
        .env("MCRS_LAUNCHER_DIR", &env_dir)
        .env("MCRS_LAUNCHER_CONFIG", &config)
        .arg("--dir")
        .arg(&cli_dir)
        .args(["instances", "list"])
        .output()
        .expect("exécution du launcher");
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let text = stdout(&output);
    assert!(
        text.contains(&cli_dir.join("instances").display().to_string()),
        "stdout: {text}"
    );
    assert!(
        !text.contains(&env_dir.join("instances").display().to_string()),
        "--dir doit primer sur l'environnement : {text}"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn defaut_quand_aucun_reglage_ni_env() {
    let temp = TempDir::new("paths-defaut");
    let root = temp.path();
    let xdg = root.join("xdg-data");
    let config_absent = root.join("absent.json");

    let output = launcher()
        .env_remove("MCRS_LAUNCHER_DIR")
        .env("MCRS_LAUNCHER_CONFIG", &config_absent)
        .env("XDG_DATA_HOME", &xdg)
        .args(["instances", "list"])
        .output()
        .expect("exécution du launcher");
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(
        stdout(&output).contains(
            &xdg.join("mcrs-launcher")
                .join("instances")
                .display()
                .to_string()
        ),
        "stdout: {}",
        stdout(&output)
    );
}

#[test]
fn reglages_illisibles_avertissent_et_repli_propre() {
    let temp = TempDir::new("paths-corrompu");
    let root = temp.path();
    let config = root.join("settings.json");
    std::fs::write(&config, "ceci n'est pas du JSON").unwrap();

    let mut command = launcher();
    command
        .env_remove("MCRS_LAUNCHER_DIR")
        .env("MCRS_LAUNCHER_CONFIG", &config);
    #[cfg(target_os = "linux")]
    command.env("XDG_DATA_HOME", root.join("xdg-data"));
    let output = command
        .args(["instances", "list"])
        .output()
        .expect("exécution du launcher");

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let err = stderr(&output);
    assert!(
        err.contains("avertissement") && err.contains("réglages illisibles"),
        "avertissement attendu : {err}"
    );
    #[cfg(target_os = "linux")]
    assert!(
        stdout(&output).contains(
            &root
                .join("xdg-data")
                .join("mcrs-launcher")
                .join("instances")
                .display()
                .to_string()
        ),
        "stdout: {}",
        stdout(&output)
    );
    #[cfg(not(target_os = "linux"))]
    let _ = stdout(&output);
}

#[test]
fn aide_run_et_install_documentent_les_options() {
    let output = launcher()
        .args(["run", "--help"])
        .output()
        .expect("exécution du launcher");
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let help = stdout(&output);
    for option in ["--instance", "--offline", "--offline-user", "--memory"] {
        assert!(help.contains(option), "aide run sans {option} :\n{help}");
    }

    let output = launcher()
        .args(["install", "--help"])
        .output()
        .expect("exécution du launcher");
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let help = stdout(&output);
    for option in ["--verify", "--version", "--concurrency"] {
        assert!(
            help.contains(option),
            "aide install sans {option} :\n{help}"
        );
    }

    let output = launcher()
        .args(["verify", "--help"])
        .output()
        .expect("exécution du launcher");
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let help = stdout(&output);
    assert!(
        help.contains("--version"),
        "aide verify sans --version :\n{help}"
    );
}
