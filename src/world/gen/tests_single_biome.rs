//! Tests du preset **`single_biome_surface`** (`FixedBiomeSource`) : la source
//! de biomes du générateur Overworld, les biomes échantillonnés, les features
//! et structures filtrés par `possibleBiomes`, et la surface du biome unique.

use std::collections::HashSet;

use super::biome::{biome_key, biome_registry, BiomeId};
use super::chunk_gen::{
    fixed_biome_for, set_fixed_biome, OverworldGenerator,
};
use super::dimension::Dimension;
use crate::world::block::block_of_state;
use crate::world::chunk::{Chunk, CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};

fn biome_id(key: &str) -> BiomeId {
    biome_registry()
        .expect("registre des biomes")
        .id(key)
        .unwrap_or_else(|| panic!("biome absent : {key}"))
}

/// Générateur à biome unique : toutes les requêtes de biome (quart, bloc,
/// colonne, biome zoomé) renvoient le biome fixe, les features/structures sont
/// filtrées à ce biome et le chunk généré suit les règles de surface du biome.
#[test]
fn fixed_biome_generator_restricts_biomes_features_and_structures() {
    assert!(crate::minecraft_data::init(), "données Prismarine requises");
    let seed = 501_020_030_i64;
    let desert = biome_id("minecraft:desert");
    let plains = biome_id("minecraft:plains");
    let gen = OverworldGenerator::load_dimension_with_fixed_biome(
        seed,
        Dimension::Overworld,
        Some(desert),
    )
    .expect("générateur à biome fixe");
    assert_eq!(gen.biomes.possible_biomes(), vec![desert]);
    assert_eq!(gen.biomes.fixed().map(|s| s.biome), Some(desert));
    assert!(gen.biomes.multi_noise().is_none());

    for (x, y, z) in [
        (0, 64, 0),
        (-123, -40, 456),
        (9876, 200, -5432),
        (13, 0, -17),
    ] {
        assert_eq!(gen.biome_at(x, y, z), desert, "biome bloc ({x},{y},{z})");
        assert_eq!(biome_key(gen.biome_at(x, y, z)), "minecraft:desert");
    }
    for qx in [-9, -1, 0, 3, 17] {
        for qy in [-16, 0, 16, 79] {
            for qz in [-5, 0, 8, 21] {
                assert_eq!(gen.biome_at_quart(qx, qy, qz), desert);
            }
        }
    }
    let column = gen.biome_quart_column(5, -3);
    assert!(!column.is_empty());
    assert!(column.iter().all(|&b| b == desert));
    assert_eq!(gen.biome_at_fiddled(13, 70, -29), desert);
    assert_eq!(gen.biome_at_quart_cached(2, 5, 7), desert);

    // `possibleBiomes = {desert}` : seules les features du désert sont
    // listées par étape (`biome_steps` des autres biomes vide), et aucun type
    // n'est inconnu.
    assert!(
        gen.features.unsupported_types.is_empty(),
        "types inconnus : {:?}",
        gen.features.unsupported_types
    );
    assert!(!gen.features.steps.is_empty());
    assert!(!gen.features.biome_steps[desert.0 as usize]
        .iter()
        .all(|step| step.is_empty()));
    assert!(gen.features.biome_steps[plains.0 as usize]
        .iter()
        .all(|step| step.is_empty()));

    // Structures : seules celles dont le biome contient le biome fixe sont
    // gardées, et chaque set référencé ne pointe que vers elles.
    assert!(!gen.structures.structures.is_empty());
    for def in &gen.structures.structures {
        assert!(
            def.biomes.contains(&desert),
            "structure {} sans le biome fixe",
            def.short
        );
    }
    assert!(!gen.structures.sets.is_empty());
    for set in &gen.structures.sets {
        for (index, _) in &set.entries {
            assert!(gen.structures.structures[*index].biomes.contains(&desert));
        }
    }

    // Chunk généré : règles de surface du désert (sable/grès, pas d'herbe ni
    // de neige) et biome unique sur toutes ses cellules quart.
    let mut chunk = Chunk::new(0, 0);
    gen.generate_chunk(&mut chunk);
    let min_y = gen.settings.min_y;
    let mut top_names: HashSet<&'static str> = HashSet::new();
    for x in 0..CHUNK_SIZE_X {
        for z in 0..CHUNK_SIZE_Z {
            let mut top = None;
            for ly in (0..CHUNK_SIZE_Y).rev() {
                let state = chunk.get_state(x, ly, z);
                let block = block_of_state(state);
                let name = crate::minecraft_data::block_name(block);
                if !matches!(name, "air" | "cave_air" | "void_air" | "water" | "lava") {
                    top = Some(name);
                    break;
                }
            }
            if let Some(name) = top {
                top_names.insert(name);
                assert!(
                    !matches!(
                        name,
                        "grass_block"
                            | "dirt"
                            | "podzol"
                            | "mycelium"
                            | "snow_block"
                            | "ice"
                            | "packed_ice"
                            | "blue_ice"
                    ),
                    "bloc de surface hors désert : {name} en ({x},{z})"
                );
            }
            for qy in (min_y >> 2)..=((min_y + CHUNK_SIZE_Y as i32) >> 2) {
                let qx = (x as i32) >> 2;
                let qz = (z as i32) >> 2;
                // Une seule vérification par cellule quart suffit.
                if x % 4 == 0 && z % 4 == 0 {
                    assert_eq!(
                        gen.biome_at_quart_cached(qx, qy, qz),
                        desert,
                        "biome quart ({qx},{qy},{qz})"
                    );
                }
            }
        }
    }
    assert!(!top_names.is_empty(), "chunk non vide");
    assert!(
        top_names.iter().any(|n| *n == "sand" || *n == "sandstone"),
        "surface de désert (sable/grès) : {top_names:?}"
    );

    // Le biome fixe est mémorisé par `(dimension, graine)` et entre dans la
    // clé du cache de générateurs : multi-noise et biome fixe coexistent.
    let normal = super::world_gen_rc_dim_with_fixed_biome(seed, Dimension::Overworld, None)
        .expect("générateur multi-noise");
    assert!(normal.biomes.multi_noise().is_some());
    set_fixed_biome(seed, Dimension::Overworld, Some(desert));
    assert_eq!(fixed_biome_for(seed, Dimension::Overworld), Some(desert));
    let via_global = super::world_gen_rc_dim(seed, Dimension::Overworld).expect("générateur");
    assert_eq!(via_global.biomes.fixed().map(|s| s.biome), Some(desert));
    set_fixed_biome(seed, Dimension::Overworld, None);
}
