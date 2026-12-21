//! Binaire `launcher-ui` : interface graphique Rustasium (eframe/egui, backend wgpu).
//!
//! ```text
//! launcher-ui [--dir DOSSIER]
//! ```
//!
//! `--dir` surcharge le dossier de données (sinon réglages / `MCRS_LAUNCHER_DIR`).

#![forbid(unsafe_code)]

use std::path::PathBuf;

use launcher_ui::app::LauncherApp;

fn main() -> eframe::Result<()> {
    let dir_override = parse_args();
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1180.0, 780.0])
        .with_min_inner_size([900.0, 580.0])
        .with_title("Rustasium Launcher");
    if let Some(icon) = window_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "Rustasium Launcher",
        options,
        Box::new(move |cc| Ok(Box::new(LauncherApp::new(cc, dir_override)))),
    )
}

/// Icône de fenêtre : logo Rustasium embarqué (`launcher_ui::LOGO_PNG`), décodé en
/// RGBA pour `egui::IconData` (X11 ; Wayland utilise l'icône du `.desktop`).
fn window_icon() -> Option<std::sync::Arc<egui::IconData>> {
    let img = image::load_from_memory(launcher_ui::LOGO_PNG)
        .ok()?
        .to_rgba8();
    let (width, height) = img.dimensions();
    Some(std::sync::Arc::new(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    }))
}

/// Analyse `--dir DOSSIER` / `--help`.
fn parse_args() -> Option<PathBuf> {
    let mut args = std::env::args().skip(1);
    match args.next() {
        None => None,
        Some(arg) if arg == "--dir" => args.next().map(PathBuf::from),
        Some(arg) if arg == "--help" || arg == "-h" => {
            println!("launcher-ui [--dir DOSSIER]");
            std::process::exit(0);
        }
        Some(other) => {
            eprintln!("argument inconnu : {other}");
            eprintln!("usage : launcher-ui [--dir DOSSIER]");
            std::process::exit(2);
        }
    }
}
