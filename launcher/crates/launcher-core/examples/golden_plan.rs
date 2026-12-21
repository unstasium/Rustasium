//! Imprime la ligne de commande de référence pour Minecraft 1.20.1.
//!
//! Utilisé pour générer `tests/fixtures/expected_command_1.20.1.txt`
//! (golden test) :
//!
//! ```sh
//! cargo run -p launcher-core --example golden_plan > crates/launcher-core/tests/fixtures/expected_command_1.20.1.txt
//! ```

use std::path::Path;

use launcher_core::instance::Instance;
use launcher_core::launch::build_launch_plan;
use launcher_core::meta::rules::{Features, OsEnv};
use launcher_core::meta::VersionJson;
use launcher_core::LauncherPaths;

fn main() {
    let text = include_str!("../tests/fixtures/1.20.1.json");
    let version = VersionJson::from_json_str(text, std::path::Path::new("1.20.1.json")).unwrap();

    let paths = LauncherPaths::new("/data");
    let instance = Instance {
        memory_mb: 4096,
        width: 1280,
        height: 720,
        offline_username: "Steve".to_string(),
        ..Instance::default()
    };

    let env = OsEnv::new("linux", "x86_64", None);
    let features = Features {
        has_custom_resolution: true,
        ..Features::default()
    };

    let plan = build_launch_plan(
        &paths,
        &instance,
        &version,
        &env,
        &features,
        Path::new("java"),
        None,
    )
    .unwrap();
    println!("{}", plan.command_line());
}
