//! Tests P2c : règles de surface (`SurfaceSystem`/`SurfaceRules`), heightmaps,
//! placement du spawn (`Climate.SpawnFinder`) et parallélisation de la
//! génération (`World::update_around_player`).
//!
//! Les valeurs de référence des bruits/RNG nouveaux viennent de
//! `/tmp/opencode/refgen3/SurfaceRef.java` (réimplémentation Java depuis les
//! sources décompilées 1.20.1), comparées bit-à-bit (`to_bits`).

use super::biome::biome_key;
use super::blocks::{
    is_fluid_block, BLOCK_BEDROCK, BLOCK_DEEPSLATE, BLOCK_DIRT, BLOCK_GRASS_BLOCK, BLOCK_GRAVEL,
    BLOCK_ICE, BLOCK_LAVA, BLOCK_PACKED_ICE, BLOCK_SAND, BLOCK_SNOW_BLOCK, BLOCK_STONE,
    BLOCK_WATER,
};
use super::chunk_gen::{HeightmapKind, OverworldGenerator};
use super::noise::PerlinSimplexNoise;
use super::rng::{obfuscate_seed, LegacyRandomSource};
use crate::world::block::{block_of_state, is_air_state};
use crate::world::chunk::{Chunk, CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};
use std::time::Instant;

fn generator(seed: i64) -> OverworldGenerator {
    OverworldGenerator::load(seed).expect("données worldgen disponibles")
}

/// Plus haut bloc non-air d'une colonne : (y local, bloc).
fn top_block(chunk: &Chunk, x: usize, z: usize) -> (usize, u16) {
    for y in (0..CHUNK_SIZE_Y).rev() {
        let block = chunk.get_block(x, y, z);
        if block != 0 {
            return (y, block);
        }
    }
    (0, 0)
}

/// Plus haut bloc « solide » (non-air, non-fluide) d'une colonne, en partant
/// du haut ; `None` si la colonne est vide.
fn top_solid(chunk: &Chunk, x: usize, z: usize) -> Option<(usize, u16)> {
    for y in (0..CHUNK_SIZE_Y).rev() {
        let block = chunk.get_block(x, y, z);
        if block != 0 && !is_fluid_block(block) {
            return Some((y, block));
        }
    }
    None
}

/// Biome « zoomé » de la surface d'une colonne (`SurfaceSystem` : échantillon
/// à `top_y + 1`).
fn surface_biome(gen: &OverworldGenerator, chunk: &Chunk, x: usize, z: usize) -> &'static str {
    let (ty, _) = top_block(chunk, x, z);
    let wx = chunk.chunk_x * 16 + x as i32;
    let wz = chunk.chunk_z * 16 + z as i32;
    let wy = ty as i32 - 64;
    biome_key(gen.biome_at_fiddled(wx, wy + 1, wz))
}

// ─────────────────────────────────────────────────────────────────────────────
// Cross-validation Java (SurfaceRef.java)
// ─────────────────────────────────────────────────────────────────────────────

/// SHA-256 + `BiomeManager.obfuscateSeed` (Guava `hashLong`/`asLong`).
#[test]
fn obfuscate_seed_matches_java_reference() {
    use super::rng::sha256;
    // Vecteurs FIPS 180-4.
    let empty = sha256(b"");
    let mut hex = String::new();
    for b in empty {
        hex.push_str(&format!("{b:02x}"));
    }
    assert_eq!(
        hex,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    let abc = sha256(b"abc");
    let mut hex = String::new();
    for b in abc {
        hex.push_str(&format!("{b:02x}"));
    }
    assert_eq!(
        hex,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    // obfuscateSeed (SurfaceRef : OBJ).
    assert_eq!(obfuscate_seed(42), -1367808920112270650);
    assert_eq!(obfuscate_seed(12345), -2210082894509960444);
    assert_eq!(obfuscate_seed(1), 8980073438861410214);
    assert_eq!(obfuscate_seed(-123456789), 8831232625110932690);
}

/// `PerlinSimplexNoise` (bruits de température des biomes) — bits IEEE-754.
#[test]
fn perlin_simplex_noise_matches_java_reference() {
    let mut rnd = LegacyRandomSource::new(1234);
    let temperature = PerlinSimplexNoise::new(&mut rnd, &[0]);
    let mut rnd = LegacyRandomSource::new(3456);
    let frozen = PerlinSimplexNoise::new(&mut rnd, &[-2, -1, 0]);
    let mut rnd = LegacyRandomSource::new(2345);
    let info = PerlinSimplexNoise::new(&mut rnd, &[0]);

    let cases: [(i32, i32); 4] = [(0, 0), (100, -300), (-500, 700), (12345, 54321)];
    let expected_temp: [u64; 4] = [
        0,
        4600417915130185079,
        -4621888537533954359i64 as u64,
        -4621533595767006224i64 as u64,
    ];
    let expected_frozen: [u64; 4] = [
        0,
        -4627886144308638136i64 as u64,
        4598964775998586379,
        -4627552422688147780i64 as u64,
    ];
    let expected_info: [u64; 4] = [
        0,
        -4623235102716378630i64 as u64,
        4603236207522929204,
        4600961333614473891,
    ];
    let expected_info9: [u64; 4] = [
        0,
        4602646605611871166,
        -4619594013357349641i64 as u64,
        -4619820242283451530i64 as u64,
    ];
    for (i, (x, z)) in cases.iter().enumerate() {
        assert_eq!(
            temperature
                .get_value((*x as f32 / 8.0) as f64, (*z as f32 / 8.0) as f64, false)
                .to_bits(),
            expected_temp[i],
            "TEMPERATURE_NOISE ({x},{z})"
        );
        assert_eq!(
            frozen
                .get_value(*x as f64 * 0.05, *z as f64 * 0.05, false)
                .to_bits(),
            expected_frozen[i],
            "FROZEN_TEMPERATURE_NOISE ({x},{z})"
        );
        assert_eq!(
            info.get_value(*x as f64 * 0.2, *z as f64 * 0.2, false)
                .to_bits(),
            expected_info[i],
            "BIOME_INFO_NOISE ({x},{z})"
        );
        assert_eq!(
            info.get_value(*x as f64 * 0.09, *z as f64 * 0.09, false)
                .to_bits(),
            expected_info9[i],
            "BIOME_INFO_NOISE*0.09 ({x},{z})"
        );
    }
}

/// `BiomeManager.getFiddledDistance` + choix du coin quart (zoom de biome) :
/// distances bit-à-bit et coins identiques à la référence Java.
#[test]
fn biome_zoom_matches_java_reference() {
    use super::chunk_gen::get_fiddled_distance;
    // (seed, x, y, z, coinX, coinY, coinZ, bits(distance))
    let cases: [(i64, i32, i32, i32, i32, i32, i32, u64); 10] = [
        (42, 0, 70, 0, -1, 17, -1, 4600887139548979528),
        (42, 8, 64, -3, 2, 16, -1, 4585724637119753750),
        (42, -100, 71, 250, -26, 17, 62, 4602327563346882067),
        (42, 1000, 90, -1000, 250, 22, -251, 4602457572006931989),
        (42, 5, 63, 5, 1, 15, 1, 4599213206969128060),
        (12345, 0, 70, 0, -1, 17, -1, 4600244866875360542),
        (12345, 8, 64, -3, 1, 15, -2, 4601261578405617336),
        (12345, -100, 71, 250, -26, 17, 62, 4603399484877842677),
        (12345, 1000, 90, -1000, 250, 22, -251, 4598742324450059879),
        (12345, 5, 63, 5, 1, 15, 1, 4599006252767379457),
    ];
    for (seed, x, y, z, qx, qy, qz, bits) in cases {
        let gen = generator(seed);
        assert_eq!(
            gen.biome_at_fiddled(x, y, z),
            gen.biome_at_quart(qx, qy, qz),
            "coin quart de ({x},{y},{z}) graine {seed}"
        );
        // Recalcule la distance du coin gagnant comme le fait `getBiome`.
        let zoom = obfuscate_seed(seed);
        let i = x - 2;
        let j = y - 2;
        let k = z - 2;
        let (l, i1, j1) = (i >> 2, j >> 2, k >> 2);
        let (d0, d1, d2) = (
            (i & 3) as f64 / 4.0,
            (j & 3) as f64 / 4.0,
            (k & 3) as f64 / 4.0,
        );
        // `flag` (bit 4) → x, `flag1` (bit 2) → y, `flag2` (bit 1) → z.
        let flag = qx == l;
        let flag1 = qy == i1;
        let flag2 = qz == j1;
        let d = get_fiddled_distance(
            zoom,
            if flag { l } else { l + 1 },
            if flag1 { i1 } else { i1 + 1 },
            if flag2 { j1 } else { j1 + 1 },
            if flag { d0 } else { d0 - 1.0 },
            if flag1 { d1 } else { d1 - 1.0 },
            if flag2 { d2 } else { d2 - 1.0 },
        );
        assert_eq!(d.to_bits(), bits, "distance ({x},{y},{z}) graine {seed}");
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Matériaux de surface par biome
// ─────────────────────────────────────────────────────────────────────────────

/// Plaines/forêt : herbe en surface (avec terre dessous), et **pas d'herbe
/// sous l'eau** ; plage/océan : sable/gravier, jamais d'herbe immergée.
#[test]
fn surface_materials_grass_sand_and_no_grass_under_water() {
    assert!(crate::minecraft_data::init(), "données Prismarine requises");
    let gen = generator(42);
    let mut grass_columns = 0usize;
    let mut grass_with_dirt = 0usize;
    let mut underwater_columns = 0usize;
    let mut underwater_grass = 0usize;
    let mut beach_sand = 0usize;
    let mut ocean_floor_ok = 0usize;
    let forest_biomes = [
        "minecraft:dark_forest",
        "minecraft:forest",
        "minecraft:plains",
        "minecraft:flower_forest",
        "minecraft:birch_forest",
        "minecraft:taiga",
        "minecraft:old_growth_pine_taiga",
        "minecraft:old_growth_spruce_taiga",
        "minecraft:snowy_plains",
        "minecraft:snowy_taiga",
        "minecraft:meadow",
        "minecraft:savanna",
    ];
    for cx in -5..=5 {
        for cz in -5..=5 {
            let mut chunk = Chunk::new(cx, cz);
            gen.generate_chunk(&mut chunk);
            for x in 0..CHUNK_SIZE_X {
                for z in 0..CHUNK_SIZE_Z {
                    let (ty, top) = top_block(&chunk, x, z);
                    if top == BLOCK_WATER {
                        // Colonne immergée : le fond (premier bloc solide) ne
                        // doit jamais être de l'herbe (branche `water`).
                        if let Some((_, floor)) = top_solid(&chunk, x, z) {
                            underwater_columns += 1;
                            if floor == BLOCK_GRASS_BLOCK {
                                underwater_grass += 1;
                            }
                            let key = surface_biome(&gen, &chunk, x, z);
                            if key.contains("ocean")
                                && matches!(floor, BLOCK_SAND | BLOCK_DIRT | BLOCK_GRAVEL)
                            {
                                ocean_floor_ok += 1;
                            }
                        }
                        continue;
                    }
                    let key = surface_biome(&gen, &chunk, x, z);
                    if key == "minecraft:beach" || key == "minecraft:snowy_beach" {
                        if top == BLOCK_SAND {
                            beach_sand += 1;
                        }
                    }
                    if forest_biomes.contains(&key) {
                        // Les colonnes « trou » (sous la surface préliminaire)
                        // restent de la pierre, comme Vanilla ; on ne teste que
                        // les colonnes réellement mises en herbe.
                        if top == BLOCK_GRASS_BLOCK {
                            grass_columns += 1;
                            if ty > 0 && chunk.get_block(x, ty - 1, z) == BLOCK_DIRT {
                                grass_with_dirt += 1;
                            }
                        }
                    }
                }
            }
        }
    }
    println!(
        "[P2C] herbe={grass_columns} (dont terre dessous={grass_with_dirt}), immergées={underwater_columns} (herbe={underwater_grass}), sable de plage={beach_sand}, fond océanique plausible={ocean_floor_ok}"
    );
    assert!(
        grass_columns > 500,
        "herbe en plaines/forêt (obtenu {grass_columns})"
    );
    assert!(
        grass_with_dirt * 100 / grass_columns.max(1) > 95,
        "terre sous l'herbe ({} / {})",
        grass_with_dirt,
        grass_columns
    );
    assert!(underwater_columns > 100, "colonnes immergées testées");
    assert_eq!(underwater_grass, 0, "pas d'herbe sous l'eau");
    assert!(beach_sand > 100, "sable en plage (obtenu {beach_sand})");
    assert!(ocean_floor_ok > 0, "fond océanique sable/terre");
}

/// Matériaux spécifiques par biome (graine 42, positions trouvées par scan) :
/// badlands (sable rouge/terracotta), mycélium, podzol/terre grossière, désert,
/// pics rocheux, océan chaud.
#[test]
fn biome_specific_materials() {
    assert!(crate::minecraft_data::init(), "données Prismarine requises");
    use super::blocks::{
        BLOCK_COARSE_DIRT, BLOCK_MYCELIUM, BLOCK_ORANGE_TERRACOTTA, BLOCK_PODZOL, BLOCK_RED_SAND,
        BLOCK_TERRACOTTA,
    };
    let gen = generator(42);
    // (nom, cx, cz, prédicat)
    let spots: [(&str, i32, i32, fn(u16) -> bool); 6] = [
        ("mushroom_fields (mycélium)", -117, -313, |b| {
            b == BLOCK_MYCELIUM
        }),
        (
            "old_growth_pine_taiga (podzol/coarse_dirt)",
            -371,
            365,
            |b| b == BLOCK_PODZOL || b == BLOCK_COARSE_DIRT,
        ),
        ("desert (sable)", -375, -279, |b| b == BLOCK_SAND),
        ("stony_peaks (pierre)", -365, -97, |b| b == BLOCK_STONE),
        ("eroded_badlands (red sand/terracotta)", -371, -313, |b| {
            b == BLOCK_RED_SAND || b == BLOCK_TERRACOTTA || b == BLOCK_ORANGE_TERRACOTTA
        }),
        ("warm_ocean (eau)", -375, -349, |b| b == BLOCK_WATER),
    ];
    for (name, cx, cz, matches) in spots {
        let mut chunk = Chunk::new(cx, cz);
        gen.generate_chunk(&mut chunk);
        let mut count = 0usize;
        for x in 0..CHUNK_SIZE_X {
            for z in 0..CHUNK_SIZE_Z {
                if matches(chunk.get_block(x, top_block(&chunk, x, z).0, z)) {
                    count += 1;
                }
            }
        }
        println!("[P2C] {name} chunk({cx},{cz}) : {count}/256 colonnes");
        assert!(
            count >= 200,
            "{name} : matériau attendu (obtenu {count}/256)"
        );
    }
}

/// Biomes froids : neige/glace en surface (frozen_peaks, ice_spikes).
#[test]
fn cold_biomes_have_snow_and_ice() {
    assert!(crate::minecraft_data::init(), "données Prismarine requises");
    let gen = generator(42);
    // Positions trouvées par scan de biome (graine 42).
    let spots: [(&str, i32, i32, usize); 2] = [
        ("frozen_peaks", -179, 79, 100),
        ("ice_spikes", 341, 99, 100),
    ];
    for (name, cx, cz, min_snow) in spots {
        let mut chunk = Chunk::new(cx, cz);
        gen.generate_chunk(&mut chunk);
        let mut snow = 0usize;
        let mut ice = 0usize;
        let mut packed = 0usize;
        for x in 0..CHUNK_SIZE_X {
            for z in 0..CHUNK_SIZE_Z {
                match chunk.get_block(x, top_block(&chunk, x, z).0, z) {
                    BLOCK_SNOW_BLOCK => snow += 1,
                    BLOCK_ICE => ice += 1,
                    BLOCK_PACKED_ICE => packed += 1,
                    _ => {}
                }
            }
        }
        println!("[P2C] {name} chunk({cx},{cz}) : snow={snow} ice={ice} packed_ice={packed}");
        assert!(
            snow >= min_snow,
            "{name} : neige en surface (obtenu {snow})"
        );
    }
}

/// Bedrock à y=-64, deepslate sous y=0, et aucun matériau de surface
/// (herbe/terre/sable) sous y=0 après la passe de surface.
#[test]
fn bedrock_deepslate_and_no_surface_below_zero() {
    let gen = generator(42);
    let mut chunk = Chunk::new(0, 0);
    gen.generate_chunk(&mut chunk);
    let mut deepslate = 0usize;
    for x in 0..CHUNK_SIZE_X {
        for z in 0..CHUNK_SIZE_Z {
            assert_eq!(
                chunk.get_block(x, 0, z),
                BLOCK_BEDROCK,
                "bedrock à y=-64 en ({x},{z})"
            );
            // y monde -63..-1 → local 1..63.
            for ly in 1..64 {
                let block = chunk.get_block(x, ly, z);
                if block == BLOCK_DEEPSLATE {
                    deepslate += 1;
                }
                assert!(
                    !matches!(block, BLOCK_GRASS_BLOCK | BLOCK_DIRT | BLOCK_SAND),
                    "matériau de surface sous y=0 : {block} en ({x},{} ,{z})",
                    ly as i32 - 64
                );
            }
        }
    }
    assert!(
        deepslate > 10_000,
        "deepslate sous y=0 (obtenu {deepslate})"
    );
}

/// Heightmaps : `WORLD_SURFACE_WG` (non-air) et `OCEAN_FLOOR_WG` (solide) sur
/// une colonne océanique, comparés à la colonne réellement générée.
#[test]
fn heightmaps_world_surface_and_ocean_floor() {
    let gen = generator(42);
    // Océan gelé trouvé par scan (graine 42).
    let (cx, cz) = (349i32, -27i32);
    let mut chunk = Chunk::new(cx, cz);
    gen.generate_chunk(&mut chunk);
    let mut checked = 0usize;
    for x in 0..CHUNK_SIZE_X {
        for z in 0..CHUNK_SIZE_Z {
            let (ty, top) = top_block(&chunk, x, z);
            if top != BLOCK_WATER {
                continue;
            }
            let wx = cx * 16 + x as i32;
            let wz = cz * 16 + z as i32;
            let vanilla_y = ty as i32 - 64;
            assert_eq!(
                gen.base_height(wx, wz),
                vanilla_y + 1,
                "WORLD_SURFACE_WG en ({wx},{wz})"
            );
            let (floor_y, floor) = top_solid(&chunk, x, z).expect("fond océanique");
            assert_eq!(
                gen.base_height_of(wx, wz, HeightmapKind::OceanFloorWg),
                floor_y as i32 - 64 + 1,
                "OCEAN_FLOOR_WG en ({wx},{wz}) (fond {floor})"
            );
            assert_ne!(floor, BLOCK_WATER);
            checked += 1;
        }
    }
    assert!(checked > 0, "au moins une colonne océanique");
}

// ─────────────────────────────────────────────────────────────────────────────
// Spawn
// ─────────────────────────────────────────────────────────────────────────────

/// `gen::find_spawn(seed)` : sur plusieurs graines, le point tombe sur de la
/// terre ferme (bloc de surface solide, pas d'eau au-dessus).
#[test]
fn spawn_on_land_for_several_seeds() {
    assert!(crate::minecraft_data::init(), "données Prismarine requises");
    for seed in [42u64, 12345, 1, 0, 7] {
        let (x, z) = super::find_spawn(seed);
        let gen = generator(seed as i64);
        let cx = x.div_euclid(16);
        let cz = z.div_euclid(16);
        let mut chunk = Chunk::new(cx, cz);
        gen.generate_chunk(&mut chunk);
        let lx = x.rem_euclid(16) as usize;
        let lz = z.rem_euclid(16) as usize;
        let (ty, top) = top_block(&chunk, lx, lz);
        let above = if ty + 1 < CHUNK_SIZE_Y {
            chunk.get_block(lx, ty + 1, lz)
        } else {
            0
        };
        let biome = surface_biome(&gen, &chunk, lx, lz);
        println!(
            "[P2C] spawn seed={seed} ({x},{z}) y={} bloc={} dessus={} biome={biome}",
            ty as i32 - 64,
            crate::world::chunk::block_name(top),
            crate::world::chunk::block_name(above)
        );
        assert!(
            !matches!(top, BLOCK_WATER | BLOCK_LAVA | 0),
            "seed {seed} : spawn sur terre ferme (bloc {top})"
        );
        assert!(
            Chunk::is_solid(top),
            "seed {seed} : bloc de spawn solide ({top})"
        );
        assert!(
            above == 0,
            "seed {seed} : pas d'eau/neige au-dessus du spawn (bloc {above})"
        );
        assert!(
            !biome.contains("ocean"),
            "seed {seed} : biome de spawn non océanique ({biome})"
        );
    }
}

/// Le spawn est déterministe pour une même graine.
#[test]
fn spawn_is_deterministic() {
    let a = super::find_spawn(12345);
    let b = super::find_spawn(12345);
    assert_eq!(a, b);
}

// ─────────────────────────────────────────────────────────────────────────────
// Déterminisme et parallélisation
// ─────────────────────────────────────────────────────────────────────────────

/// Deux générations du même chunk (surface comprise) → états identiques.
#[test]
fn generation_with_surface_is_deterministic() {
    let gen = generator(42);
    let mut a = Chunk::new(3, -2);
    let mut b = Chunk::new(3, -2);
    gen.generate_chunk(&mut a);
    gen.generate_chunk(&mut b);
    let mut diffs = 0usize;
    for i in 0..Chunk::block_count() {
        if a.state_at_index(i) != b.state_at_index(i) {
            diffs += 1;
        }
    }
    assert_eq!(diffs, 0, "générations identiques");
}

/// La génération parallèle (`World::update_around_player` → rayon) produit des
/// chunks identiques à la génération série (`get_or_create_chunk`).
#[test]
fn parallel_generation_matches_serial() {
    use crate::world::world::World;
    use cgmath::Point3;

    let mut serial = World::with_seed(42);
    serial.render_distance = 3;
    for cx in -3..=3 {
        for cz in -3..=3 {
            serial.get_or_create_chunk(cx, cz);
        }
    }
    serial.decorate_all();
    assert_eq!(serial.loaded_chunk_count(), 49);

    let mut parallel = World::with_seed(42);
    parallel.render_distance = 3;
    parallel.update_around_player(Point3::new(8.5, 100.0, 8.5));
    assert_eq!(parallel.loaded_chunk_count(), 49, "49 chunks (7×7)");

    let mut diffs = 0usize;
    for cx in -3..=3 {
        for cz in -3..=3 {
            let a = serial.get_chunk(cx, cz).expect("chunk série");
            let b = parallel.get_chunk(cx, cz).expect("chunk parallèle");
            let a = a.lock().unwrap();
            let b = b.lock().unwrap();
            for i in 0..Chunk::block_count() {
                if a.state_at_index(i) != b.state_at_index(i) {
                    diffs += 1;
                }
            }
        }
    }
    assert_eq!(diffs, 0, "série == parallèle (déterminisme par graine)");
}

/// **Performance** : 49 chunks en série vs en parallèle (rayon), et ms/chunk
/// pour la passe de surface.
///
/// `#[ignore]` : mesure en temps réel dépendante de la charge machine (le
/// parallèle peut paraître plus lent sous `cargo test`). Lancer avec
/// `--ignored` sur une machine au repos.
#[test]
#[ignore = "perf dépendante de la charge — lancer avec --ignored"]
fn performance_serial_vs_parallel() {
    use crate::world::world::World;
    use cgmath::Point3;

    let t0 = Instant::now();
    let mut serial = World::with_seed(42);
    serial.render_distance = 3;
    for cx in -3..=3 {
        for cz in -3..=3 {
            serial.get_or_create_chunk(cx, cz);
        }
    }
    // Même décoration que le chemin parallèle (ordre trié des clés).
    serial.decorate_all();
    let serial_time = t0.elapsed();

    let t0 = Instant::now();
    let mut parallel = World::with_seed(42);
    parallel.render_distance = 3;
    parallel.update_around_player(Point3::new(8.5, 100.0, 8.5));
    let parallel_time = t0.elapsed();

    let n = 49.0;
    println!(
        "[P2C] 49 chunks : série {:?} ({:.1} ms/chunk) → rayon {:?} ({:.1} ms/chunk), ×{:.1}",
        serial_time,
        serial_time.as_secs_f64() * 1000.0 / n,
        parallel_time,
        parallel_time.as_secs_f64() * 1000.0 / n,
        serial_time.as_secs_f64() / parallel_time.as_secs_f64()
    );
    assert_eq!(serial.loaded_chunk_count(), 49);
    assert_eq!(parallel.loaded_chunk_count(), 49);
    assert!(
        parallel_time < serial_time,
        "la génération rayon doit être plus rapide (série {:?}, rayon {:?})",
        serial_time,
        parallel_time
    );
}

/// La passe de surface ne doit pas casser les invariants de biome : sur une
/// zone mixte, les clés de biome restent cohérentes (pas de bruit blanc).
#[test]
fn surface_biomes_are_coherent() {
    let gen = generator(42);
    let mut changes = 0usize;
    let mut prev = gen.biome_at_fiddled(0, 70, 0);
    for x in 0..32 {
        for z in 0..32 {
            let b = gen.biome_at_fiddled(x * 4, 70, z * 4);
            if b != prev {
                changes += 1;
            }
            prev = b;
        }
    }
    println!("[P2C] changements de biome zoomé sur 1024 points : {changes}");
    assert!(
        changes < 250,
        "biomes zoomés cohérents (pas de bruit blanc)"
    );
}

/// `block_of_state`/`is_air_state` sur les états écrits par la surface :
/// garde-fou (herbe non-air, eau fluide).
#[test]
fn surface_states_map_back_to_blocks() {
    let gen = generator(42);
    let mut grass = 0usize;
    let mut water = 0usize;
    for cx in -2..=2 {
        for cz in -2..=2 {
            let mut chunk = Chunk::new(cx, cz);
            gen.generate_chunk(&mut chunk);
            for i in 0..Chunk::block_count() {
                let state = chunk.state_at_index(i);
                let block = block_of_state(state);
                if block == BLOCK_GRASS_BLOCK {
                    assert!(!is_air_state(state));
                    grass += 1;
                }
                if block == BLOCK_WATER {
                    assert!(is_fluid_block(block));
                    water += 1;
                }
            }
        }
    }
    println!("[P2C] 5×5 chunks autour du spawn : grass={grass} water={water}");
    assert!(
        grass > 0 && water > 0,
        "herbe et eau présentes près du spawn"
    );
}

