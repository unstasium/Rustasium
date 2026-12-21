//! CLI autonome d'import/export de mondes Minecraft Java 1.20.1.
//!
//! Aucune UI, aucun rendu : uniquement des opérations de fichiers sûres.

use std::path::PathBuf;
use std::process::ExitCode;

use mcrs_java::{export_world, import_world, inspect_world};

const USAGE: &str = "\
mcrs-java - import/export de mondes Minecraft Java 1.20.1

USAGE:
    mcrs-java info <world-dir>
    mcrs-java import <src-dir|src.zip> [--saves <dir>]
    mcrs-java export <world-dir> <dest-dir>
    mcrs-java --help
    mcrs-java --version

COMMANDS:
    info      Affiche nom, DataVersion, seed, mode de jeu, dimensions et régions.
    import    Copie un dossier de monde ou une archive ZIP dans <saves>/<nom>.
              Le dossier de sauvegardes par défaut est ./saves.
    export    Copie un monde vers <dest-dir>/<nom>_rustexport[_N].

Le monde doit être un monde Minecraft Java 1.20.1 (DataVersion 3465).
Les liens symboliques, chemins ZIP absolus et entrées '..' sont refusés.
session.lock n'est jamais copié et aucune destination existante n'est écrasée.
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err((code, message)) => {
            eprintln!("mcrs-java: {message}");
            ExitCode::from(code)
        }
    }
}

fn run(args: &[String]) -> Result<(), (u8, String)> {
    if args.is_empty() {
        return Err(usage_error("commande manquante"));
    }

    if args[0] == "--help" || args[0] == "-h" || args[0] == "help" {
        print!("{USAGE}");
        return Ok(());
    }
    if args[0] == "--version" || args[0] == "-V" {
        println!("mcrs-java {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }

    // `mcrs-java info --help`, `mcrs-java import --help`, etc.
    if args.len() > 1 && (args[1] == "--help" || args[1] == "-h") {
        print!("{USAGE}");
        return Ok(());
    }

    match args[0].as_str() {
        "info" => {
            if args.len() != 2 {
                return Err(usage_error("info attend exactement <world-dir>"));
            }
            let info = inspect_world(&args[1]).map_err(failure)?;
            print!("{}", info.render());
            Ok(())
        }
        "import" => {
            let (source, saves) = parse_import_args(&args[1..])?;
            let destination = import_world(&source, &saves).map_err(failure)?;
            println!("{}", destination.display());
            Ok(())
        }
        "export" => {
            if args.len() != 3 {
                return Err(usage_error(
                    "export attend exactement <world-dir> <dest-dir>",
                ));
            }
            let destination = export_world(&args[1], &args[2]).map_err(failure)?;
            println!("{}", destination.display());
            Ok(())
        }
        other => Err(usage_error(&format!("commande inconnue : {other}"))),
    }
}

fn parse_import_args(args: &[String]) -> Result<(PathBuf, PathBuf), (u8, String)> {
    let mut source: Option<PathBuf> = None;
    let mut saves = PathBuf::from("saves");
    let mut index = 0usize;

    while index < args.len() {
        let arg = &args[index];
        if arg == "--saves" {
            index += 1;
            let Some(value) = args.get(index) else {
                return Err(usage_error("--saves attend un dossier"));
            };
            if value.is_empty() {
                return Err(usage_error("--saves attend un dossier non vide"));
            }
            saves = PathBuf::from(value);
        } else if let Some(value) = arg.strip_prefix("--saves=") {
            if value.is_empty() {
                return Err(usage_error("--saves attend un dossier non vide"));
            }
            saves = PathBuf::from(value);
        } else if arg.starts_with('-') {
            return Err(usage_error(&format!("option inconnue : {arg}")));
        } else if source.is_none() {
            source = Some(PathBuf::from(arg));
        } else {
            return Err(usage_error("import attend une seule source"));
        }
        index += 1;
    }

    let source = source.ok_or_else(|| usage_error("import attend <src-dir|src.zip>"))?;
    Ok((source, saves))
}

fn failure(message: String) -> (u8, String) {
    (1, message)
}

fn usage_error(message: &str) -> (u8, String) {
    (2, format!("{message}\n\n{USAGE}"))
}
