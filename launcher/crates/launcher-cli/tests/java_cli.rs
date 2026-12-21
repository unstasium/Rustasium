//! Tests de la sous-commande `java` du launcher (interface clap seulement).
//!
//! Ces tests ne construisent ni n'exécutent le vrai binaire `mcrs-java` : ils
//! vérifient l'analyse des arguments, l'aide et le chemin d'erreur quand le
//! binaire est absent. Un test Unix utilise un script factice pour contrôler la
//! transmission des arguments et du code de sortie.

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

#[test]
fn java_help_lists_all_subcommands() {
    let output = launcher()
        .args(["java", "--help"])
        .output()
        .expect("exécution du launcher");
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let help = stdout(&output);
    for command in ["info", "import", "export"] {
        assert!(help.contains(command), "aide sans {command} :\n{help}");
    }
    // L'option de résolution du binaire est visible au niveau `java`.
    assert!(
        help.contains("--mcrs-java"),
        "aide sans --mcrs-java :\n{help}"
    );
}

#[test]
fn java_info_help_documents_world_argument() {
    let output = launcher()
        .args(["java", "info", "--help"])
        .output()
        .expect("exécution du launcher");
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let help = stdout(&output);
    assert!(help.contains("MONDE"), "aide sans <MONDE> :\n{help}");
    assert!(help.contains("DataVersion"), "aide incomplète :\n{help}");
}

#[test]
fn java_import_help_documents_saves_option() {
    let output = launcher()
        .args(["java", "import", "--help"])
        .output()
        .expect("exécution du launcher");
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let help = stdout(&output);
    assert!(help.contains("SOURCE"), "aide sans <SOURCE> :\n{help}");
    assert!(help.contains("--saves"), "aide sans --saves :\n{help}");
}

#[test]
fn java_export_help_documents_both_arguments() {
    let output = launcher()
        .args(["java", "export", "--help"])
        .output()
        .expect("exécution du launcher");
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let help = stdout(&output);
    assert!(help.contains("MONDE"), "aide sans <MONDE> :\n{help}");
    assert!(
        help.contains("DESTINATION"),
        "aide sans <DESTINATION> :\n{help}"
    );
}

#[test]
fn java_without_subcommand_is_a_usage_error() {
    let output = launcher()
        .args(["java"])
        .output()
        .expect("exécution du launcher");
    assert!(!output.status.success());
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("Usage"), "{}", stderr(&output));
}

#[test]
fn java_info_requires_a_world() {
    let output = launcher()
        .args(["java", "info"])
        .output()
        .expect("exécution du launcher");
    assert!(!output.status.success());
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("MONDE"), "{}", stderr(&output));
}

#[test]
fn missing_binary_prints_build_instructions() {
    let missing = Path::new("/nonexistent/mcrs-java-does-not-exist");
    let output = launcher()
        .args(["java", "--mcrs-java"])
        .arg(missing)
        .args(["info", "/tmp/unknown-world"])
        .output()
        .expect("exécution du launcher");

    assert!(!output.status.success());
    assert_eq!(output.status.code(), Some(1));
    let error = stderr(&output);
    assert!(error.contains("mcrs-java"), "erreur inattendue :\n{error}");
    assert!(
        error.contains("cargo build --release -p mcrs-java"),
        "instructions de compilation absentes :\n{error}"
    );
    assert!(
        error.contains(&missing.display().to_string()),
        "chemin recherché absent :\n{error}"
    );
    assert!(
        stdout(&output).is_empty(),
        "stdout inattendu : {}",
        stdout(&output)
    );
}

#[test]
fn missing_binary_from_env_prints_build_instructions() {
    let missing = "/nonexistent/mcrs-java-from-env";
    let output = launcher()
        .env("MCRS_JAVA_BIN", missing)
        .args(["java", "export", "/tmp/world", "/tmp/out"])
        .output()
        .expect("exécution du launcher");

    assert!(!output.status.success());
    assert_eq!(output.status.code(), Some(1));
    let error = stderr(&output);
    assert!(
        error.contains("MCRS_JAVA_BIN"),
        "erreur inattendue :\n{error}"
    );
    assert!(
        error.contains("cargo build --release -p mcrs-java"),
        "instructions de compilation absentes :\n{error}"
    );
}

/// Répertoire temporaire nettoyé à la fin du test (sans dépendance externe).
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

#[cfg(unix)]
#[test]
fn forwards_arguments_and_exit_status() {
    use std::os::unix::fs::PermissionsExt;

    let temp = TempDir::new("java-stub");
    let stub = temp.path().join("mcrs-java");
    std::fs::write(
        &stub,
        "#!/bin/sh\nfor arg in \"$@\"; do printf '%s\\n' \"$arg\"; done\nexit 7\n",
    )
    .expect("écriture du script factice");
    std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755))
        .expect("chmod du script factice");

    let output = launcher()
        .args(["java", "--mcrs-java"])
        .arg(&stub)
        .args(["import", "/src/world", "--saves", "/tmp/saves"])
        .output()
        .expect("exécution du launcher");

    assert_eq!(output.status.code(), Some(7), "stderr: {}", stderr(&output));
    let text = stdout(&output);
    let forwarded: Vec<&str> = text.lines().collect();
    assert_eq!(
        forwarded,
        ["import", "/src/world", "--saves", "/tmp/saves"],
        "arguments mal transmis"
    );
}

#[cfg(unix)]
#[test]
fn global_option_is_accepted_after_subcommand() {
    use std::os::unix::fs::PermissionsExt;

    let temp = TempDir::new("java-stub-global");
    let stub = temp.path().join("mcrs-java");
    std::fs::write(&stub, "#!/bin/sh\nprintf '%s\\n' \"$@\"\n")
        .expect("écriture du script factice");
    std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755))
        .expect("chmod du script factice");

    let output = launcher()
        .args(["java", "info", "/tmp/world", "--mcrs-java"])
        .arg(&stub)
        .output()
        .expect("exécution du launcher");

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let text = stdout(&output);
    let forwarded: Vec<&str> = text.lines().collect();
    assert_eq!(forwarded, ["info", "/tmp/world"]);
}
