//! Tests P2b : remplissage de chunk Vanilla (NoiseChunk, aquifères, filons,
//! biomes) et intégration au `World`.

use super::blocks::{
    BLOCK_AIR, BLOCK_BEDROCK, BLOCK_DEEPSLATE, BLOCK_LAVA, BLOCK_STONE, BLOCK_WATER,
};
use super::chunk_gen::OverworldGenerator;
use super::density::Point;
use super::router::DEFAULT_DATA_ROOT;
use crate::world::chunk::{Chunk, CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};
use std::path::Path;
use std::time::Instant;

const SEED: i64 = 42;

fn generator(seed: i64) -> OverworldGenerator {
    OverworldGenerator::load(seed).expect("données worldgen disponibles")
}

/// Statistiques d'un chunk (blocs par ID) pour les tests.
fn counts(chunk: &Chunk) -> std::collections::HashMap<u16, usize> {
    let mut out = std::collections::HashMap::new();
    chunk.for_each_block(|_, _, _, id| {
        *out.entry(id).or_insert(0) += 1;
    });
    out
}

#[test]
fn chunk_generation_smoke() {
    let gen = generator(SEED);
    println!("[P2B] bedrock_rule={:?}", gen.gen_settings.bedrock_floor);
    println!("[P2B] deepslate_rule={:?}", gen.gen_settings.deepslate);
    println!("[P2B] spawn_target={:?}", gen.gen_settings.spawn_target);
    let mut chunk = Chunk::new(0, 0);
    let t0 = Instant::now();
    gen.generate_chunk(&mut chunk);
    let dt = t0.elapsed();
    let c = counts(&chunk);
    println!("[P2B] chunk (0,0) seed {SEED} en {:?}", dt);
    println!(
        "[P2B] stone={:?} deepslate={:?} water={:?} bedrock={:?} lava={:?}",
        c.get(&BLOCK_STONE),
        c.get(&BLOCK_DEEPSLATE),
        c.get(&BLOCK_WATER),
        c.get(&BLOCK_BEDROCK),
        c.get(&BLOCK_LAVA)
    );
    let non_air = chunk.non_air_count();
    println!(
        "[P2B] non_air={} ({}%)",
        non_air,
        non_air * 100 / (CHUNK_SIZE_X * CHUNK_SIZE_Y * CHUNK_SIZE_Z)
    );
    // Bedrock en bas.
    for x in 0..CHUNK_SIZE_X {
        for z in 0..CHUNK_SIZE_Z {
            assert_eq!(
                chunk.get_block(x, 0, z),
                BLOCK_BEDROCK,
                "bedrock y=-64 en ({x},{z})"
            );
        }
    }
    // Deepslate sous y=0 majoritaire.
    assert!(
        c.get(&BLOCK_DEEPSLATE).copied().unwrap_or(0) > 10_000,
        "deepslate présent"
    );
    // Le biome de spawn doit être plausible.
    let biome = gen.biome_key_at(0, 70, 0);
    println!("[P2B] biome (0,70,0) = {}", biome);
    // La hauteur de base doit être dans une plage plausible.
    let h = gen.base_height(8, 8);
    println!("[P2B] base_height(8,8) = {}", h);
    assert!(h > -64 && h < 320);
}

#[test]
fn determinism_same_chunk_bytes() {
    let gen = generator(SEED);
    let mut a = Chunk::new(3, -2);
    let mut b = Chunk::new(3, -2);
    gen.generate_chunk(&mut a);
    gen.generate_chunk(&mut b);
    let mut diffs = 0usize;
    for y in 0..CHUNK_SIZE_Y {
        for z in 0..CHUNK_SIZE_Z {
            for x in 0..CHUNK_SIZE_X {
                if a.get_state(x, y, z) != b.get_state(x, y, z) {
                    diffs += 1;
                }
            }
        }
    }
    assert_eq!(
        diffs, 0,
        "deux générations du même chunk doivent être identiques"
    );
}

#[test]
fn neighbouring_chunks_share_aquifers() {
    let gen = generator(SEED);
    let mut a = Chunk::new(0, 0);
    let mut b = Chunk::new(1, 0);
    gen.generate_chunk(&mut a);
    gen.generate_chunk(&mut b);
    // L'aquifère partage ses centres sur 16 blocs : les colonnes de bord
    // doivent être proches (continuité du terrain), pas du bruit blanc.
    let mut max_diff = 0i32;
    for z in 0..CHUNK_SIZE_Z {
        let ha = top_solid(&a, CHUNK_SIZE_X - 1, z);
        let hb = top_solid(&b, 0, z);
        max_diff = max_diff.max((ha - hb).abs());
    }
    println!("[P2B] écart max de hauteur à la jointure x=15/16 : {max_diff}");
    assert!(
        max_diff <= 8,
        "terrain continu à la jointure (écart {max_diff})"
    );
}

fn top_solid(chunk: &Chunk, x: usize, z: usize) -> i32 {
    for y in (0..CHUNK_SIZE_Y).rev() {
        if chunk.get_block(x, y, z) != 0 {
            return y as i32;
        }
    }
    -64
}

#[test]
fn performance_one_chunk() {
    let gen = generator(SEED);
    // 4 chunks pour amortir le chargement du routeur.
    let t0 = Instant::now();
    let mut total = 0usize;
    for cx in 0..4 {
        let mut chunk = Chunk::new(cx, 0);
        gen.generate_chunk(&mut chunk);
        total += chunk.non_air_count();
    }
    let dt = t0.elapsed();
    println!(
        "[P2B] perf : {} ms/chunk (total {:?}, {} blocs non-air)",
        dt.as_millis() as u64 / 4,
        dt,
        total
    );
}

#[test]
fn biome_at_is_coherent_over_a_zone() {
    let gen = generator(SEED);
    // 32×32 colonnes : pas de bruit blanc (le biome change rarement).
    let mut changes = 0usize;
    let mut prev = gen.biome_at(0, 70, 0);
    for x in 0..32 {
        for z in 0..32 {
            let b = gen.biome_at(x * 4, 70, z * 4);
            if b != prev {
                changes += 1;
            }
            prev = b;
        }
    }
    println!("[P2B] changements de biome sur 1024 points : {changes}");
    assert!(changes < 200, "biomes cohérents (pas de bruit blanc)");
}

#[test]
fn climate_rtree_matches_brute_force() {
    let gen = generator(SEED);
    // L'arbre RTree doit renvoyer exactement la même valeur que la force brute
    // sur les points réellement échantillonnés par le générateur.
    let mut mismatches = 0usize;
    for i in 0..500 {
        let x = (i * 37 % 400) - 200;
        let z = (i * 91 % 400) - 200;
        let target = gen.biome_sampler.sample(x >> 2, 4, z >> 2);
        let source = gen
            .biomes
            .multi_noise()
            .expect("Overworld : source multi-noise");
        let a = source.biome_at(&target);
        let b = source.biome_at_brute_force(&target);
        if a != b {
            mismatches += 1;
        }
    }
    assert_eq!(mismatches, 0, "RTree == force brute");
}

#[test]
fn vertical_gradient_deepslate_transition() {
    let gen = generator(SEED);
    let mut chunk = Chunk::new(0, 0);
    gen.generate_chunk(&mut chunk);
    // Le gradient deepslate est aléatoire par colonne : le plus haut y monde
    // deepslate de la zone de transition (y=1..7) doit varier selon (x, z).
    // y local = y monde + 64.
    let mut levels = std::collections::HashSet::new();
    for x in 0..CHUNK_SIZE_X {
        for z in 0..CHUNK_SIZE_Z {
            let mut top = 0i32;
            for world_y in 1..8 {
                if chunk.get_block(x, (world_y + 64) as usize, z) == BLOCK_DEEPSLATE {
                    top = world_y as i32;
                }
            }
            levels.insert(top);
        }
    }
    println!("[P2B] niveaux de transition deepslate : {:?}", levels);
    assert!(
        levels.len() > 1,
        "transition deepslate aléatoire par colonne"
    );
    assert!(levels.iter().all(|&l| l <= 7));
    // Bedrock sur la couche du bas (monde -64..-59).
    for x in 0..CHUNK_SIZE_X {
        for z in 0..CHUNK_SIZE_Z {
            assert_eq!(
                chunk.get_block(x, 0, z),
                BLOCK_BEDROCK,
                "bedrock monde y=-64"
            );
        }
    }
}

#[test]
fn density_point_evaluation_matches_router() {
    // L'évaluation ponctuelle du routeur (P2a) et le NoiseChunk (P2b) doivent
    // partager la même sémantique hors boucle de chunk.
    let gen = generator(SEED);
    let p = Point {
        x: 123,
        y: 70,
        z: -45,
    };
    let a = gen.router.temperature.compute(p);
    let b = gen.router.temperature.compute_ctx(p, false);
    assert_eq!(a.to_bits(), b.to_bits());
    assert_eq!(DEFAULT_DATA_ROOT, "./minecraft_data_json/worldgen/worldgen");
}

/// Sérialisation canonique d'une entrée de la liste de paramètres (identique
/// au dump Java `BiomeGen.java`).
fn serialize_entry(biome: &str, p: &super::biome::ParameterPoint) -> String {
    format!(
        "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
        biome,
        p.temperature.min,
        p.temperature.max,
        p.humidity.min,
        p.humidity.max,
        p.continentalness.min,
        p.continentalness.max,
        p.erosion.min,
        p.erosion.max,
        p.depth.min,
        p.depth.max,
        p.weirdness.min,
        p.weirdness.max,
        p.offset
    )
}

/// FNV-1a 64 (identique au dump Java).
fn fnv1a(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    h
}

/// **Cross-validation Java** : la liste `OverworldBiomeBuilder` (7593 entrées
/// en 1.20.1) doit être identique au dump de `/tmp/opencode/refgen2/BiomeGen.java`
/// (hash FNV-1a 64) et, si le fichier de référence est présent, ligne à ligne.
#[test]
fn overworld_biome_builder_matches_java_reference() {
    let registry = super::biome::biome_registry().expect("registre de biomes");
    let mut builder = super::biome::OverworldBiomeBuilder::new();
    builder.add_biomes();
    let mut dump = String::new();
    let mut lines = Vec::with_capacity(builder.entries().len());
    for (point, key) in builder.entries() {
        let line = serialize_entry(key, point);
        dump.push_str(&line);
        dump.push('\n');
        lines.push(line);
    }
    let hash = fnv1a(&dump);
    println!(
        "[P2B] OverworldBiomeBuilder : {} entrées, hash FNV-1a = {}",
        lines.len(),
        hash
    );
    assert_eq!(lines.len(), 7593, "nombre d'entrées Vanilla 1.20.1");
    assert_eq!(hash, 3_637_503_415_988_503_582, "hash de la liste Java");
    let _ = registry;

    // Comparaison ligne à ligne quand la référence est disponible (dev).
    let reference = "/tmp/opencode/refgen2/biome_reference.txt";
    if let Ok(text) = std::fs::read_to_string(reference) {
        let expected: Vec<&str> = text.lines().filter(|l| !l.starts_with('#')).collect();
        assert_eq!(expected.len(), lines.len());
        for (i, (e, a)) in expected.iter().zip(lines.iter()).enumerate() {
            assert_eq!(e, a, "entrée {i}");
        }
        println!("[P2B] comparaison ligne à ligne OK ({reference})");
    }
}

/// Le `spawn_target` lu dans `noise_settings/overworld.json` doit correspondre
/// au `OverworldBiomeBuilder.spawnTarget()` Java.
#[test]
fn spawn_target_matches_java_reference() {
    let gen = generator(SEED);
    let expected = [
        "spawn|-10000|10000|-10000|10000|-1100|10000|-10000|10000|0|0|-10000|-1600|0",
        "spawn|-10000|10000|-10000|10000|-1100|10000|-10000|10000|0|0|1600|10000|0",
    ];
    assert_eq!(gen.gen_settings.spawn_target.len(), 2);
    for (point, line) in gen.gen_settings.spawn_target.iter().zip(expected) {
        assert_eq!(serialize_entry("spawn", point), line);
    }
}

/// **Chaînage P2a → P2b** : aux points dont `final_density` a été cross-validé
/// bit-à-bit avec Java (graine 12345, `router_evaluation_snapshot`), le chunk
/// généré doit être solide quand la densité est > 0 et non solide sinon.
#[test]
fn fill_matches_java_validated_density_points() {
    let gen = generator(12345);
    // (x, y, z, final_density Java, attendu solide ?)
    let cases = [
        (0, 64, 0, -0.18769932651119756f64, false),
        (-500, 100, 300, 0.05874088692286737f64, true),
        (-1234, -40, 4321, 0.03223044512284673f64, true),
    ];
    for (x, y, z, density, solid) in cases {
        // Vérifie que le routeur P2a redonne bien la valeur Java (sécurité).
        let computed = gen.router.final_density.compute(Point { x, y, z });
        assert_eq!(computed.to_bits(), density.to_bits());
        let cx = x.div_euclid(16);
        let cz = z.div_euclid(16);
        let mut chunk = Chunk::new(cx, cz);
        gen.generate_chunk(&mut chunk);
        let lx = x.rem_euclid(16) as usize;
        let ly = (y + 64) as usize;
        let lz = z.rem_euclid(16) as usize;
        let block = chunk.get_block(lx, ly, lz);
        if solid {
            assert!(
                block != 0 && block != BLOCK_WATER && block != BLOCK_LAVA,
                "({x},{y},{z}) densité {density} > 0 → solide, obtenu {block}"
            );
        } else {
            assert!(
                block == 0 || block == BLOCK_WATER || block == BLOCK_LAVA,
                "({x},{y},{z}) densité {density} < 0 → fluide/air, obtenu {block}"
            );
        }
    }
}

/// Aquifères : eau jusqu'au niveau de la mer dans les océans, lave sous -54
/// dans les zones non solides, et pas de lave au-dessus de la mer.
#[test]
fn aquifer_water_level_and_lava_below_minus_54() {
    let gen = generator(42);
    let mut ocean_columns = 0usize;
    let mut lava_blocks = 0usize;
    let mut lava_above_sea = 0usize;
    for cx in -3..6 {
        for cz in -3..6 {
            let mut chunk = Chunk::new(cx, cz);
            gen.generate_chunk(&mut chunk);
            for x in 0..CHUNK_SIZE_X {
                for z in 0..CHUNK_SIZE_Z {
                    // Océan : eau à y=62 (local 126), pas de bloc au-dessus.
                    if chunk.get_block(x, 126, z) == BLOCK_WATER && chunk.get_block(x, 127, z) == 0
                    {
                        ocean_columns += 1;
                        // Sous la surface de l'eau : eau ou sol de l'océan.
                        let below = chunk.get_block(x, 125, z);
                        assert!(
                            below == BLOCK_WATER || (below != 0 && below != BLOCK_LAVA),
                            "sous la surface de l'océan : eau ou sol (obtenu {below})"
                        );
                    }
                    for wy in -64..320 {
                        if chunk.get_block(x, (wy + 64) as usize, z) == BLOCK_LAVA {
                            lava_blocks += 1;
                            if wy > 63 {
                                lava_above_sea += 1;
                            }
                        }
                    }
                }
            }
        }
    }
    println!(
        "[P2B] colonnes océaniques={ocean_columns}, blocs de lave={lava_blocks}, lave au-dessus de la mer={lava_above_sea}"
    );
    assert!(ocean_columns > 0, "au moins un océan sur la zone testée");
    assert!(lava_blocks > 0, "lave sous -54 attendue");
    assert_eq!(
        lava_above_sea, 0,
        "pas de lave au-dessus du niveau de la mer"
    );
}

/// Intégration `World` : le chunk créé par `get_or_create_chunk` vient bien du
/// générateur worldgen (bedrock à y=-64, terrain Vanilla) et le spawn proposé
/// par `get_height` est au-dessus du sol.
#[test]
fn world_integration_uses_worldgen() {
    use crate::world::world::World;
    let mut world = World::with_seed(42);
    world.get_or_create_chunk(0, 0);
    let chunk_arc = world.get_chunk(0, 0).unwrap();
    let chunk = chunk_arc.lock().unwrap();
    // Bedrock monde y=-64 → local 0.
    assert_eq!(chunk.get_block(0, 0, 0), BLOCK_BEDROCK);
    assert_eq!(chunk.get_block(15, 0, 15), BLOCK_BEDROCK);
    drop(chunk);
    // La hauteur de spawn (premier bloc non-air) est au-dessus du sol.
    let h = world.get_height(8.0, 8.0);
    assert!(h > -64 && h < 320, "hauteur de spawn plausible : {h}");
    let above = world.get_block_world(8, h + 1, 8);
    assert_eq!(above, 0, "au-dessus de la hauteur de spawn : air");
    // Le seed alimente bien le worldgen : deux mondes de graines différentes
    // donnent des terrains différents.
    let mut other = World::with_seed(43);
    other.get_or_create_chunk(0, 0);
    let other_arc = other.get_chunk(0, 0).unwrap();
    let other_chunk = other_arc.lock().unwrap();
    let mut diff = 0usize;
    for y in 0..CHUNK_SIZE_Y {
        for z in 0..CHUNK_SIZE_Z {
            for x in 0..CHUNK_SIZE_X {
                if world
                    .get_chunk(0, 0)
                    .unwrap()
                    .lock()
                    .unwrap()
                    .get_state(x, y, z)
                    != other_chunk.get_state(x, y, z)
                {
                    diff += 1;
                }
            }
        }
    }
    assert!(diff > 0, "deux graines différentes → terrains différents");
}

/// Le biome de spawn (surface, y≈64) est un biome de surface plausible, et la
/// clé expose le préfixe `minecraft:`.
#[test]
fn spawn_biome_is_plausible() {
    let gen = generator(42);
    let biome = gen.biome_at(8, 64, 8);
    let key = super::biome::biome_key(biome);
    println!("[P2B] biome de spawn (8,64,8) = {key}");
    assert!(key.starts_with("minecraft:"), "clé de biome {key}");
    let surface = [
        "plains",
        "forest",
        "dark_forest",
        "birch_forest",
        "taiga",
        "ocean",
        "river",
        "beach",
        "savanna",
        "desert",
        "jungle",
        "swamp",
        "meadow",
        "snowy_plains",
        "flower_forest",
        "sunflower_plains",
        "snowy_taiga",
        "grove",
        "stony_shore",
        "windswept_hills",
        "old_growth_spruce_taiga",
        "old_growth_pine_taiga",
        "old_growth_birch_forest",
    ];
    assert!(
        surface.iter().any(|s| key == format!("minecraft:{s}")),
        "biome de surface plausible, obtenu {key}"
    );
    // Le registre expose bien les métadonnées des biomes.
    let b = super::biome::biome(biome).expect("biome du registre");
    assert!(b.temperature.is_finite() && b.downfall.is_finite());
    assert!(!b.carvers.is_empty(), "carvers parsés");
    assert!(!b.features.is_empty(), "features parsées");
}

/// **Cross-validation Java** de la plomberie d'aléa P2b
/// (`/tmp/opencode/refgen2/RngPlumbing.java`) : chaîne
/// `RandomState.random → fromHashOf → forkPositional`, `nextInt(bound)`,
/// `nextFloat` (bits IEEE-754), `PositionalRandomFactory.at`.
#[test]
fn rng_plumbing_matches_java_reference() {
    use super::rng::XoroshiroRandomSource;

    let mut rs = XoroshiroRandomSource::from_seed(42);
    let random = rs.fork_positional();
    let aquifer = random.from_hash_of("minecraft:aquifer").fork_positional();
    let ore = random.from_hash_of("minecraft:ore").fork_positional();
    let bedrock = random
        .from_hash_of("minecraft:bedrock_floor")
        .fork_positional();
    let deepslate = random.from_hash_of("minecraft:deepslate").fork_positional();

    // Centres d'aquifère (grille) : nextInt(10), nextInt(9), nextInt(10).
    let grids = [
        (-1, -7, -1, 8, 4, 0),
        (0, 0, 0, 7, 7, 9),
        (1, 3, 2, 5, 3, 0),
        (2, -2, 5, 7, 4, 1),
        (3, 26, 4, 0, 0, 3),
    ];
    for (gx, gy, gz, a, b, c) in grids {
        let mut r = aquifer.at(gx, gy, gz);
        assert_eq!(
            (
                r.next_int_bounded(10),
                r.next_int_bounded(9),
                r.next_int_bounded(10)
            ),
            (a, b, c),
            "centre d'aquifère ({gx},{gy},{gz})"
        );
    }

    // Gradients verticaux (nextFloat, bits).
    let bed = [
        (0, -64, 0, 1058781615u32),
        (5, -60, 7, 1052976820),
        (-3, 3, 9, 1060985338),
        (123, 7, -45, 1034257800),
        (0, -59, 15, 1049080392),
    ];
    for (x, y, z, bits) in bed {
        assert_eq!(
            bedrock.at(x, y, z).next_float().to_bits(),
            bits,
            "bedrock ({x},{y},{z})"
        );
    }
    let deep = [
        (0, -64, 0, 1057885535u32),
        (5, -60, 7, 1051715812),
        (-3, 3, 9, 1060875698),
        (123, 7, -45, 1033418456),
        (0, -59, 15, 1046001700),
    ];
    for (x, y, z, bits) in deep {
        assert_eq!(
            deepslate.at(x, y, z).next_float().to_bits(),
            bits,
            "deepslate ({x},{y},{z})"
        );
    }

    // Filons : 3 nextFloat par point.
    let ore_pts = [
        (0, 0, 0, 1053454572u32, 1047761300, 1064946497),
        (8, -20, 8, 1057951300, 1061571616, 1049351572),
        (-100, 30, 42, 1045251628, 1058184328, 1053775622),
        (3, 45, 7, 1060760122, 1065226592, 1062488040),
    ];
    for (x, y, z, a, b, c) in ore_pts {
        let mut r = ore.at(x, y, z);
        assert_eq!(
            (
                r.next_float().to_bits(),
                r.next_float().to_bits(),
                r.next_float().to_bits()
            ),
            (a, b, c),
            "ore ({x},{y},{z})"
        );
    }

    // nextFloat brut.
    let mut r2 = XoroshiroRandomSource::from_seed(12345);
    let expected = [
        1057969496u32,
        1055178698,
        1046873676,
        1032334136,
        1058029652,
        1044644744,
        1031153184,
        1062186986,
    ];
    for (i, bits) in expected.iter().enumerate() {
        assert_eq!(r2.next_float().to_bits(), *bits, "next_float #{i}");
    }
    let mut r3 = XoroshiroRandomSource::from_seed(-77);
    for _ in 0..5 {
        r3.next_long();
    }
    let expected5 = [1063532915u32, 1060922246, 1052572974, 1052864538];
    for (i, bits) in expected5.iter().enumerate() {
        assert_eq!(r3.next_float().to_bits(), *bits, "next_float avancé #{i}");
    }
}

/// **Cross-validation Java** de la pression d'aquifère
/// (`/tmp/opencode/refgen2/AquiferPressure.java`) : `calculatePressure` et
/// `similarity` sur des statuts synthétiques, bits IEEE-754 comparés.
#[test]
fn aquifer_pressure_matches_java_reference() {
    use super::aquifer::{similarity, FluidStatus, NoiseBasedAquifer};
    use super::density::DensityFunction;
    use super::noise_chunk::PreliminarySurface;
    use super::rng::XoroshiroRandomSource;
    use std::rc::Rc;

    let constant = |v: f64| DensityFunction::constant(v);
    let preliminary = Rc::new(PreliminarySurface::new(constant(1.0), -64, 384, 8));
    let aquifer = NoiseBasedAquifer::new(
        preliminary,
        constant(0.0),
        constant(0.0),
        constant(0.0),
        constant(0.0),
        constant(0.0),
        constant(0.0),
        super::rng::PositionalFactory::from_seed(0, false),
        0,
        0,
        -64,
        384,
        super::aquifer::GlobalFluidPicker::new(63, BLOCK_WATER),
    );

    // (y, level1, type1, level2, type2, bits(barrier=0), bits(barrier=0.123456789))
    let cases: [(i32, i32, u16, i32, u16, u64, u64); 12] = [
        (64, 63, BLOCK_WATER, 63, BLOCK_WATER, 0, 0),
        (
            64,
            63,
            BLOCK_WATER,
            40,
            BLOCK_WATER,
            -4615288898129284301i64 as u64,
            -4616612177999557234i64 as u64,
        ),
        (
            64,
            40,
            BLOCK_WATER,
            63,
            BLOCK_WATER,
            -4615288898129284301i64 as u64,
            -4616612177999557234i64 as u64,
        ),
        (
            -30,
            -54,
            BLOCK_LAVA,
            63,
            BLOCK_WATER,
            4625853592255157589,
            4625853592255157589,
        ),
        (
            -30,
            63,
            BLOCK_WATER,
            -54,
            BLOCK_LAVA,
            4625853592255157589,
            4625853592255157589,
        ),
        (-30, -54, BLOCK_LAVA, -54, BLOCK_LAVA, 0, 0),
        (
            0,
            63,
            BLOCK_WATER,
            -32512,
            BLOCK_AIR,
            4635564478951675221,
            4635564478951675221,
        ),
        (
            -5,
            63,
            BLOCK_WATER,
            -32512,
            BLOCK_AIR,
            4636033603912859648,
            4636033603912859648,
        ),
        (
            10,
            20,
            BLOCK_WATER,
            10,
            BLOCK_WATER,
            4612436618365282987,
            4612992618314219745,
        ),
        (
            30,
            63,
            BLOCK_WATER,
            55,
            BLOCK_WATER,
            -4606844648827964621i64 as u64,
            -4606844648827964621i64 as u64,
        ),
        (
            -64,
            -54,
            BLOCK_LAVA,
            -60,
            BLOCK_AIR,
            -4631501856787818086i64 as u64,
            4594461139771627154,
        ),
        (
            100,
            63,
            BLOCK_WATER,
            0,
            BLOCK_AIR,
            -4594234569871327232i64 as u64,
            -4594234569871327232i64 as u64,
        ),
    ];
    for (y, level1, type1, level2, type2, bits0, bitsb) in cases {
        let s1 = FluidStatus::new(level1, type1);
        let s2 = FluidStatus::new(level2, type2);
        let p = Point { x: 0, y, z: 0 };
        let mut barrier = 0.0f64;
        let v0 = aquifer.calculate_pressure(p, &mut barrier, s1, s2);
        assert_eq!(
            v0.to_bits(),
            bits0,
            "pression (y={y}, {level1}/{type1}, {level2}/{type2}) b=0"
        );
        let mut barrier = 0.123456789f64;
        let vb = aquifer.calculate_pressure(p, &mut barrier, s1, s2);
        assert_eq!(
            vb.to_bits(),
            bitsb,
            "pression (y={y}, {level1}/{type1}, {level2}/{type2}) b=0.123456789"
        );
    }

    let sims: [(i32, i32, u64); 6] = [
        (0, 0, 4607182418800017408),
        (0, 25, 0),
        (100, 144, -4618351345875896238i64 as u64),
        (5, 3, 4606461842859638129),
        (-7, 9, 4600156803381319434),
        (-100, 100, -4603804719079489536i64 as u64),
    ];
    for (a, b, bits) in sims {
        assert_eq!(similarity(a, b).to_bits(), bits, "similarity({a},{b})");
    }
}

/// L'accès rapide par positions pré-décodées (`select_three_nearest_xyz`,
/// utilisé par l'aquifère) donne exactement les mêmes trois centres et
/// distances que la version historique sur positions packées `BlockPos.asLong`.
#[test]
fn aquifer_nearest_xyz_equivalent_a_packed() {
    use super::aquifer::{select_three_nearest, select_three_nearest_xyz};
    let as_long = |x: i32, y: i32, z: i32| -> i64 {
        (((x as i64) & 0x3FF_FFFF) << 38) | ((y as i64) & 0xFFF) | (((z as i64) & 0x3FF_FFFF) << 12)
    };
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    for case in 0..32 {
        let mut packed = [0i64; 12];
        let mut xyz = [(0i32, 0i32, 0i32); 12];
        for i in 0..12 {
            let v = next();
            let x = ((v & 0xFF) as i32) - 128;
            let y = (((v >> 8) & 0xFF) as i32) - 128;
            let z = (((v >> 16) & 0xFF) as i32) - 128;
            // Quelques doublons pour couvrir les égalités `>=` de Java.
            let (x, y, z) = if i % 5 == 0 { (x & !15, y & !15, z & !15) } else { (x, y, z) };
            packed[i] = as_long(x, y, z);
            xyz[i] = (x, y, z);
        }
        for p in [
            Point { x: 0, y: 0, z: 0 },
            Point { x: -37, y: 19, z: 54 },
            Point { x: 12, y: -60, z: -8 },
        ] {
            let (j2, k2, l2, k1, l1, i2) = select_three_nearest(&packed, p);
            let (a, b, c, ak, al, ai) = select_three_nearest_xyz(&xyz, p);
            let decode = |v: i64| -> (i32, i32, i32) {
                (
                    (v >> 38) as i32,
                    ((v << 52) >> 52) as i32,
                    ((v << 26) >> 38) as i32,
                )
            };
            assert_eq!(
                (decode(j2), decode(k2), decode(l2), k1, l1, i2),
                (a, b, c, ak, al, ai),
                "cas {case} point {p:?}"
            );
        }
    }
}

/// **Cross-validation Java** de la sélection des 3 centres d'aquifère
/// (`/tmp/opencode/refgen2/AquiferNearest.java`), y compris les égalités.
#[test]
fn aquifer_nearest_centers_match_java_reference() {
    use super::aquifer::select_three_nearest;

    let as_long = |x: i32, y: i32, z: i32| -> i64 {
        (((x as i64) & 0x3FF_FFFF) << 38) | ((y as i64) & 0xFFF) | (((z as i64) & 0x3FF_FFFF) << 12)
    };
    let sets: Vec<Vec<i64>> = vec![
        vec![
            as_long(0, -64, 0),
            as_long(5, -60, 3),
            as_long(-2, -50, 7),
            as_long(10, -40, 12),
            as_long(1, -30, 1),
            as_long(-6, -20, -3),
            as_long(8, -10, 8),
            as_long(3, 0, 4),
            as_long(-4, 10, 2),
            as_long(12, 20, 11),
            as_long(6, 30, 6),
            as_long(2, 40, 9),
        ],
        vec![as_long(0, 0, 0); 12],
        vec![
            as_long(-16, -60, -16),
            as_long(16, -60, 16),
            as_long(-16, -60, 16),
            as_long(16, -60, -16),
            as_long(-16, -48, -16),
            as_long(16, -48, 16),
            as_long(-16, -48, 16),
            as_long(16, -48, -16),
            as_long(-16, -36, -16),
            as_long(16, -36, 16),
            as_long(-16, -36, 16),
            as_long(16, -36, -16),
        ],
        vec![
            as_long(1, 1, 1),
            as_long(2, 2, 2),
            as_long(3, 3, 3),
            as_long(4, 4, 4),
            as_long(5, 5, 5),
            as_long(6, 6, 6),
            as_long(7, 7, 7),
            as_long(8, 8, 8),
            as_long(9, 9, 9),
            as_long(10, 10, 10),
            as_long(11, 11, 11),
            as_long(12, 12, 12),
        ],
    ];
    let points = [(0, 0, 0), (8, -30, 8), (-4, -55, 12), (100, 50, -100)];
    // (j2, k2, l2) en coordonnées bloc, sortie Java.
    let expected: [[(i32, i32, i32, i32, i32, i32, i32, i32, i32); 4]; 4] = [
        [
            (3, 0, 4, -4, 10, 2, 8, -10, 8),
            (1, -30, 1, 10, -40, 12, 8, -10, 8),
            (-2, -50, 7, 5, -60, 3, 0, -64, 0),
            (6, 30, 6, 12, 20, 11, 2, 40, 9),
        ],
        [
            (0, 0, 0, 0, 0, 0, 0, 0, 0),
            (0, 0, 0, 0, 0, 0, 0, 0, 0),
            (0, 0, 0, 0, 0, 0, 0, 0, 0),
            (0, 0, 0, 0, 0, 0, 0, 0, 0),
        ],
        [
            (16, -36, -16, -16, -36, 16, 16, -36, 16),
            (16, -36, 16, 16, -48, 16, 16, -36, -16),
            (-16, -60, 16, -16, -48, 16, 16, -60, 16),
            (16, -36, -16, 16, -48, -16, 16, -60, -16),
        ],
        [
            (1, 1, 1, 2, 2, 2, 3, 3, 3),
            (1, 1, 1, 2, 2, 2, 3, 3, 3),
            (1, 1, 1, 2, 2, 2, 3, 3, 3),
            (12, 12, 12, 11, 11, 11, 10, 10, 10),
        ],
    ];
    let get = |packed: i64| -> (i32, i32, i32) {
        (
            (packed >> 38) as i32,
            ((packed << 52) >> 52) as i32,
            ((packed << 26) >> 38) as i32,
        )
    };
    for (s, set) in sets.iter().enumerate() {
        for (pi, (px, py, pz)) in points.iter().enumerate() {
            let (j2, k2, l2, _k1, _l1, _i2) = select_three_nearest(
                set,
                Point {
                    x: *px,
                    y: *py,
                    z: *pz,
                },
            );
            let (ax, ay, az) = get(j2);
            let (bx, by, bz) = get(k2);
            let (cx, cy, cz) = get(l2);
            let e = expected[s][pi];
            assert_eq!(
                (ax, ay, az, bx, by, bz, cx, cy, cz),
                (e.0, e.1, e.2, e.3, e.4, e.5, e.6, e.7, e.8),
                "set {s}, point {pi}"
            );
        }
    }
}

/// **Mesure reproductible** (`#[ignore]`) : coût de la génération complète
/// d'un chunk (NOISE + SURFACE + CARVERS + structures) hors chargement du
/// générateur. 8 chunks distincts, graine 42.
/// `cargo test --bin minecraft_rs --profile test bench_generation_chunk -- --ignored --nocapture --test-threads=1`
#[test]
#[ignore]
fn bench_generation_chunk() {
    let gen = generator(SEED);
    // Échauffement (caches paresseux, structures).
    let mut warm = Chunk::new(0, 0);
    gen.generate_chunk(&mut warm);
    let coords = [(1, 0), (0, 1), (1, 1), (2, 0), (0, 2), (2, 2), (-1, 1), (1, -1)];
    let mut total = std::time::Duration::ZERO;
    let mut digest = 0u64;
    for (cx, cz) in coords {
        let mut chunk = Chunk::new(cx, cz);
        let t = Instant::now();
        gen.generate_chunk(&mut chunk);
        total += t.elapsed();
        digest = digest.wrapping_add(u64::from(chunk.get_state(8, 100, 8)));
    }
    let ms = total.as_secs_f64() * 1000.0;
    println!(
        "[GEN-BENCH] {} chunks en {:.2} ms ({:.2} ms/chunk), digest={digest}",
        coords.len(),
        ms,
        ms / coords.len() as f64
    );
}
