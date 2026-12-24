//! Tests des presets de monde **`large_biomes`** et **`amplified`**
//! (`world_preset/large_biomes.json`, `world_preset/amplified.json`).
//!
//! Références Vanilla 1.20.1 :
//! - `world/level/levelgen/presets/WorldPresets.java` : `LARGE_BIOMES` et
//!   `AMPLIFIED` réutilisent la même `MultiNoiseBiomeSource` (`overworld`)
//!   que `NORMAL` mais référencent respectivement
//!   `NoiseGeneratorSettings.LARGE_BIOMES` et `NoiseGeneratorSettings.AMPLIFIED` ;
//! - `minecraft_data_json/worldgen/worldgen/world_preset/{large_biomes,amplified}.json` ;
//! - `minecraft_data_json/worldgen/worldgen/noise_settings/{large_biomes,amplified}.json`
//!   et les densités `overworld_large_biomes/*` / `overworld_amplified/*`
//!   (`temperature_large`/`vegetation_large` pour large biomes).

use std::path::Path;
use std::rc::Rc;

use super::chunk_gen::{
    set_fixed_biome, set_world_preset, world_preset_for, OverworldGenerator,
};
use super::dimension::{Dimension, WorldPreset};
use super::router::{NoiseRouter, DEFAULT_DATA_ROOT};
use crate::world::chunk::{Chunk, CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};

const SEED: i64 = 0x5EED_A3B1_2026_i64;

fn init_data() {
    assert!(
        crate::minecraft_data::init(),
        "données Prismarine requises pour les tests de presets"
    );
}

/// Empreinte FNV-1a 64 bits de tous les états d'un chunk (ordre fixe).
fn hash_chunk_states(chunk: &Chunk) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for x in 0..CHUNK_SIZE_X {
        for y in 0..CHUNK_SIZE_Y {
            for z in 0..CHUNK_SIZE_Z {
                let state = chunk.get_state(x, y, z);
                h ^= state as u64;
                h = h.wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
    }
    h
}

const SAMPLE_POINTS: [(i32, i32, i32); 12] = [
    (0, 64, 0),
    (123, 70, -45),
    (-500, 100, 300),
    (2000, 120, -1500),
    (-1234, -40, 4321),
    (9876, 200, -5432),
    (3, 319, -7),
    (-64, -64, 64),
    (128, 80, 128),
    (512, 96, -512),
    (-2048, 140, 1024),
    (10000, 60, 10000),
];

#[test]
fn world_preset_indices_and_dimension_selection_match_world_presets() {
    // Indices de `saves::WORLD_TYPES` (ordre du tag `world_preset` NORMAL).
    let expected = [
        (0usize, WorldPreset::Normal, "normal"),
        (1, WorldPreset::Flat, "flat"),
        (2, WorldPreset::LargeBiomes, "large_biomes"),
        (3, WorldPreset::Amplified, "amplified"),
        (4, WorldPreset::SingleBiomeSurface, "single_biome_surface"),
    ];
    for (index, preset, name) in expected {
        assert_eq!(WorldPreset::from_world_type(index), preset);
        assert_eq!(preset.as_str(), name);
        assert_eq!(crate::saves::WORLD_TYPES[index], name);
    }
    assert_eq!(WorldPreset::from_world_type(usize::MAX), WorldPreset::Normal);

    // Overworld : `large_biomes`/`amplified` sélectionnent leur noise_settings,
    // les autres presets gardent `overworld` ; la source de biomes reste
    // `overworld` pour les trois presets noise.
    assert_eq!(
        Dimension::Overworld.noise_settings_for(WorldPreset::Normal),
        "overworld"
    );
    assert_eq!(
        Dimension::Overworld.noise_settings_for(WorldPreset::LargeBiomes),
        "large_biomes"
    );
    assert_eq!(
        Dimension::Overworld.noise_settings_for(WorldPreset::Amplified),
        "amplified"
    );
    assert_eq!(
        Dimension::Overworld.noise_settings_for(WorldPreset::Flat),
        "overworld"
    );
    assert_eq!(
        Dimension::Overworld.noise_settings_for(WorldPreset::SingleBiomeSurface),
        "overworld"
    );
    for preset in [
        WorldPreset::Normal,
        WorldPreset::Flat,
        WorldPreset::LargeBiomes,
        WorldPreset::Amplified,
        WorldPreset::SingleBiomeSurface,
    ] {
        assert_eq!(Dimension::Overworld.biome_preset_for(preset), "overworld");
        // Le Nether et l'End ne dépendent pas du preset de monde.
        assert_eq!(Dimension::Nether.noise_settings_for(preset), "nether");
        assert_eq!(Dimension::End.noise_settings_for(preset), "end");
        assert_eq!(Dimension::Nether.biome_preset_for(preset), "nether");
        assert_eq!(Dimension::End.biome_preset_for(preset), "the_end");
    }
    assert!(WorldPreset::SingleBiomeSurface.uses_fixed_biome_source());
    assert!(!WorldPreset::Normal.uses_fixed_biome_source());
    assert!(!WorldPreset::LargeBiomes.uses_fixed_biome_source());
    assert!(!WorldPreset::Amplified.uses_fixed_biome_source());
}

/// `large_biomes` et `amplified` chargent leurs JSON réels
/// (`noise_settings/<preset>.json` + densités `overworld_large_biomes/*` /
/// `overworld_amplified/*`), exposent un routeur bit-à-bit identique au
/// parseur direct du preset, différent du routeur Overworld normal, et
/// génèrent un chunk témoin de façon déterministe.
#[test]
fn large_biomes_and_amplified_generators_use_their_preset_router() {
    init_data();
    let root = Path::new(DEFAULT_DATA_ROOT);
    let normal_router = NoiseRouter::from_data_root(root, "overworld", SEED).expect("overworld");
    let normal_gen = OverworldGenerator::load_dimension_with_preset_and_fixed_biome(
        SEED,
        Dimension::Overworld,
        WorldPreset::Normal,
        None,
    )
    .expect("générateur normal");
    for preset in [WorldPreset::LargeBiomes, WorldPreset::Amplified] {
        let name = preset.overworld_noise_settings();
        let expected = NoiseRouter::from_data_root(root, name, SEED)
            .unwrap_or_else(|e| panic!("parse noise_settings/{name}.json : {e}"));
        let gen = OverworldGenerator::load_dimension_with_preset_and_fixed_biome(
            SEED,
            Dimension::Overworld,
            preset,
            None,
        )
        .unwrap_or_else(|e| panic!("chargement preset {name} : {e}"));

        assert_eq!(gen.world_preset, preset);
        assert_eq!(gen.dimension, Dimension::Overworld);
        assert_eq!(gen.settings, expected.noise_settings);
        assert_eq!(gen.settings.min_y, -64);
        assert_eq!(gen.settings.height, 384);
        assert_eq!(gen.gen_settings.sea_level, 63);
        assert!(gen.gen_settings.aquifers_enabled);
        assert!(gen.gen_settings.ore_veins_enabled);
        assert!(!gen.gen_settings.use_legacy_random_source);
        assert_eq!(gen.gen_settings.spawn_target.len(), 2);
        // Biome source : `MultiNoiseBiomeSource` avec le preset `overworld`
        // (pas de `FixedBiomeSource`).
        assert!(
            gen.biomes.multi_noise().is_some(),
            "{name}: source multi-noise attendue"
        );
        assert!(gen.biomes.fixed().is_none());

        // Tous les champs du routeur sont ceux du noise_settings du preset.
        let mut differs_from_normal = false;
        for (x, y, z) in SAMPLE_POINTS {
            let actual = gen.router.compute(x, y, z);
            let want = expected.compute(x, y, z);
            assert_eq!(
                actual, want,
                "{name}: routeur ({x},{y},{z}) différent du parse direct"
            );
            if actual != normal_router.compute(x, y, z) {
                differs_from_normal = true;
            }
        }
        assert!(
            differs_from_normal,
            "{name}: le routeur doit différer de noise_settings/overworld.json"
        );

        // Chunk témoin déterministe : deux chargements indépendants du même
        // preset produisent les mêmes états ; le chunk diffère du monde normal
        // sur au moins une des colonnes témoins (routeur de densité distinct).
        let gen2 = OverworldGenerator::load_dimension_with_preset_and_fixed_biome(
            SEED,
            Dimension::Overworld,
            preset,
            None,
        )
        .expect("second chargement du preset");
        let mut witness = None;
        for key in [(0, 0), (1, 0), (-1, 1), (2, -1), (-3, 2)] {
            let mut c1 = Chunk::new(key.0, key.1);
            gen.generate_chunk(&mut c1);
            let mut c2 = Chunk::new(key.0, key.1);
            gen2.generate_chunk(&mut c2);
            let h1 = hash_chunk_states(&c1);
            let h2 = hash_chunk_states(&c2);
            assert_eq!(h1, h2, "{name}: chunk {key:?} non déterministe");
            let mut normal_chunk = Chunk::new(key.0, key.1);
            normal_gen.generate_chunk(&mut normal_chunk);
            if h1 != hash_chunk_states(&normal_chunk) {
                witness = Some(key);
                break;
            }
        }
        assert!(
            witness.is_some(),
            "{name}: au moins un chunk témoin doit différer du monde normal"
        );
    }
}

/// Le cache de générateurs (`gen::world_gen_rc_dim`) sépare les presets d'une
/// même graine et le réglage global publié est lu par les appelants qui ne
/// connaissent que graine + dimension (workers asynchrones/décoration).
#[test]
fn generator_cache_separates_world_presets() {
    init_data();
    let seed = SEED ^ 0x1234_5678;
    let cleanup = || {
        set_world_preset(seed, Dimension::Overworld, WorldPreset::Normal);
        set_world_preset(seed, Dimension::Nether, WorldPreset::Normal);
        set_fixed_biome(seed, Dimension::Overworld, None);
    };

    set_world_preset(seed, Dimension::Overworld, WorldPreset::LargeBiomes);
    assert_eq!(
        world_preset_for(seed, Dimension::Overworld),
        WorldPreset::LargeBiomes
    );
    // Le Nether de la même graine reste `Normal`.
    assert_eq!(
        world_preset_for(seed, Dimension::Nether),
        WorldPreset::Normal
    );
    let large = super::world_gen_rc_dim(seed, Dimension::Overworld).expect("générateur large");
    assert_eq!(large.world_preset, WorldPreset::LargeBiomes);

    set_world_preset(seed, Dimension::Overworld, WorldPreset::Amplified);
    let amplified =
        super::world_gen_rc_dim(seed, Dimension::Overworld).expect("générateur amplified");
    assert_eq!(amplified.world_preset, WorldPreset::Amplified);

    set_world_preset(seed, Dimension::Overworld, WorldPreset::Normal);
    let normal = super::world_gen_rc_dim(seed, Dimension::Overworld).expect("générateur normal");
    assert_eq!(normal.world_preset, WorldPreset::Normal);

    assert!(!Rc::ptr_eq(&large, &amplified));
    assert!(!Rc::ptr_eq(&large, &normal));
    assert!(!Rc::ptr_eq(&amplified, &normal));

    let nether = super::world_gen_rc_dim(seed, Dimension::Nether).expect("générateur nether");
    assert_eq!(nether.world_preset, WorldPreset::Normal);
    assert_eq!(nether.settings.min_y, 0);
    assert_eq!(nether.settings.height, 128);
    assert!(nether.router.legacy_random_source);

    cleanup();
    assert_eq!(
        world_preset_for(seed, Dimension::Overworld),
        WorldPreset::Normal
    );
}

/// Les caches de biomes (`biome_at_quart_cached`, `biome_quart_column`)
/// incluent le preset de monde dans leur clé : un même `(graine, dimension)`
/// en `normal` et en `large_biomes` (`temperature_large`/`vegetation_large`,
/// `overworld_large_biomes/*`) ne se mélange pas.
#[test]
fn biome_caches_are_isolated_per_world_preset() {
    init_data();
    let seed = SEED ^ 0xABCD_1234;
    let normal = super::world_gen_rc_dim_with_preset(
        seed,
        Dimension::Overworld,
        WorldPreset::Normal,
        None,
    )
    .expect("générateur normal");
    let large = super::world_gen_rc_dim_with_preset(
        seed,
        Dimension::Overworld,
        WorldPreset::LargeBiomes,
        None,
    )
    .expect("générateur large_biomes");
    let amplified = super::world_gen_rc_dim_with_preset(
        seed,
        Dimension::Overworld,
        WorldPreset::Amplified,
        None,
    )
    .expect("générateur amplified");

    let direct_column = |gen: &OverworldGenerator, qx: i32, qz: i32| -> Vec<u16> {
        let min_qy = gen.settings.min_y >> 2;
        let max_qy = (gen.settings.min_y + gen.settings.height) >> 2;
        (min_qy..max_qy)
            .map(|qy| gen.biome_at_quart(qx, qy, qz).0)
            .collect()
    };
    let cached_column = |gen: &OverworldGenerator, qx: i32, qz: i32| -> Vec<u16> {
        gen.biome_quart_column(qx, qz)
            .iter()
            .map(|b| b.0)
            .collect()
    };

    let columns = [(0, 0), (100, 64), (-77, 12), (3, -5), (500, -300)];
    let mut large_differs = false;
    for (qx, qz) in columns {
        let normal_direct = direct_column(&normal, qx, qz);
        let large_direct = direct_column(&large, qx, qz);
        let amp_direct = direct_column(&amplified, qx, qz);
        assert_eq!(cached_column(&normal, qx, qz), normal_direct);
        assert_eq!(cached_column(&large, qx, qz), large_direct);
        assert_eq!(cached_column(&amplified, qx, qz), amp_direct);
        // Lecture entrelacée des caches quartz (autre cache thread-local).
        let qy = 16;
        assert_eq!(
            normal.biome_at_quart_cached(qx, qy, qz),
            normal.biome_at_quart(qx, qy, qz)
        );
        assert_eq!(
            large.biome_at_quart_cached(qx, qy, qz),
            large.biome_at_quart(qx, qy, qz)
        );
        if normal_direct != large_direct {
            large_differs = true;
        }
    }
    assert!(
        large_differs,
        "large_biomes doit produire au moins une colonne de biomes différente du normal"
    );

    super::chunk_gen::clear_biome_column_cache();
    assert_eq!(
        cached_column(&large, 0, 0),
        direct_column(&large, 0, 0)
    );
}
