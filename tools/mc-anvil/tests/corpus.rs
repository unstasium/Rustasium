//! Test d'intégration sur le corpus réel, s'il est présent.
//!
//! Le corpus (`test_worlds/`) est gitignoré : le test est ignoré s'il manque,
//! pour ne pas casser une CI sans données utilisateur.

use std::path::PathBuf;

#[test]
fn corpus_verify_and_roundtrip() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test_worlds/Minecraft_Rust");
    if !dir.is_dir() {
        eprintln!("corpus absent ({}) — test ignoré", dir.display());
        return;
    }

    let world = mc_anvil::world::World::open(&dir).unwrap();
    let report = world.verify().unwrap();
    assert!(report.chunks > 1000, "chunks : {}", report.chunks);
    assert!(report.full_chunks > 0, "aucun chunk full");
    assert!(report.errors.is_empty(), "erreurs : {:?}", report.errors);
    assert!(report.block_entities.values().sum::<usize>() > 0);
    assert!(report.entities.values().sum::<usize>() > 0);

    let out = std::env::temp_dir().join(format!(
        "mc-anvil-corpus-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    world.roundtrip(&out).unwrap();
    assert!(out.join("level.dat").is_file());
    assert!(out.join("region").is_dir());

    let back = mc_anvil::world::World::open(&out).unwrap();
    let report2 = back.verify().unwrap();
    assert_eq!(report.chunks, report2.chunks);
    assert_eq!(report.statuses, report2.statuses);
    assert!(
        report2.errors.is_empty(),
        "erreurs après roundtrip : {:?}",
        report2.errors
    );

    std::fs::remove_dir_all(&out).ok();

    // Patch d'un bloc du portail : glowstone -> glass.
    let patched = std::env::temp_dir().join(format!(
        "mc-anvil-patch-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    world
        .patch(&patched, -132, 67, -34, "minecraft:glass")
        .unwrap();
    let patched_world = mc_anvil::world::World::open(&patched).unwrap();
    assert_eq!(
        patched_world.block(-132, 67, -34).unwrap(),
        "minecraft:glass"
    );
    std::fs::remove_dir_all(&patched).ok();
}
