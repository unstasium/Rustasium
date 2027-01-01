//! Tests P2d : carvers (grottes/canyons) et décorations (arbres, minerais,
//! végétation), intégration `World` (WorldGenRegion 3×3), déterminisme et
//! performance.

use std::sync::{Arc, Mutex};
use std::time::Instant;

use super::carver::CarvingMask;
use super::chunk_gen::Heightmaps;
use super::feature::{self, WorldGenRegion};
use super::router::DEFAULT_DATA_ROOT;
use crate::world::block::block_of_state;
use crate::world::chunk::{
    Chunk, BLOCK_DIRT, BLOCK_GRASS_BLOCK, BLOCK_STONE, BLOCK_WATER, CHUNK_SIZE_X, CHUNK_SIZE_Y,
    CHUNK_SIZE_Z,
};
use crate::world::world::World;

/// Générateur worldgen (données réelles) pour une graine.
fn generator(seed: i64) -> std::rc::Rc<super::chunk_gen::OverworldGenerator> {
    assert!(
        crate::minecraft_data::init(),
        "données Prismine requises pour les tests P2d"
    );
    super::with_world_gen(seed, |_| ()).expect("données worldgen disponibles");
    super::world_gen_rc(seed).expect("générateur worldgen")
}

/// Région 3×3 verrouillée autour d'un centre, terrain généré.
fn build_region<'a>(
    gen: &'a super::chunk_gen::OverworldGenerator,
    center: (i32, i32),
) -> (Vec<Arc<Mutex<Chunk>>>, [(i32, i32); 9]) {
    let mut arcs = Vec::with_capacity(9);
    let mut keys = [(0, 0); 9];
    for dz in -1..=1 {
        for dx in -1..=1 {
            let key = (center.0 + dx, center.1 + dz);
            let mut chunk = Chunk::new(key.0, key.1);
            gen.generate_chunk(&mut chunk);
            keys[((dx + 1) + (dz + 1) * 3) as usize] = key;
            arcs.push(Arc::new(Mutex::new(chunk)));
        }
    }
    (arcs, keys)
}

fn region<'a>(
    arcs: &'a [Arc<Mutex<Chunk>>],
    keys: [(i32, i32); 9],
    center: (i32, i32),
    gen: &'a super::chunk_gen::OverworldGenerator,
    mask: &'a CarvingMask,
) -> WorldGenRegion<'a> {
    let guards = arcs.iter().map(|arc| arc.lock().unwrap()).collect();
    WorldGenRegion::new(guards, keys, center, gen, mask)
}

/// Décor d'un chunk : compte les blocs par type dans le chunk central.
fn count_block(chunk: &Chunk, name: &str) -> usize {
    let id = crate::minecraft_data::id_by_name(name).unwrap_or(0);
    (0..CHUNK_SIZE_Y)
        .map(|y| {
            (0..CHUNK_SIZE_X)
                .flat_map(|x| (0..CHUNK_SIZE_Z).map(move |z| (x, y, z)))
                .filter(|(x, y, z)| block_of_state(chunk.get_state(*x, *y, *z)) == id)
                .count()
        })
        .sum()
}

/// Nom court d'un variant de `ConfiguredFeature` (pour les assertions).
fn kind_of(feature: &feature::ConfiguredFeature) -> &'static str {
    use feature::ConfiguredFeature as F;
    match feature {
        F::NoOp => "no_op",
        F::Ore(_) => "ore",
        F::ScatteredOre(_) => "scattered_ore",
        F::Tree(_) => "tree",
        F::RandomPatch(_) => "random_patch",
        F::SimpleBlock(_) => "simple_block",
        F::BlockColumn(_) => "block_column",
        F::BlockPile(_) => "block_pile",
        F::Bamboo(_) => "bamboo",
        F::Lake(_) => "lake",
        F::Seagrass(_) => "seagrass",
        F::Kelp => "kelp",
        F::FreezeTopLayer => "freeze_top_layer",
        F::Disk(_) => "disk",
        F::Spring(_) => "spring",
        F::SeaPickle(_) => "sea_pickle",
        F::Vines => "vines",
        F::BlockBlob(_) => "block_blob",
        F::Iceberg(_) => "iceberg",
        F::BlueIce => "blue_ice",
        F::IceSpike => "ice_spike",
        F::HugeMushroom { .. } => "huge_mushroom",
        F::DesertWell => "desert_well",
        F::MonsterRoom => "monster_room",
        F::UnderwaterMagma(_) => "underwater_magma",
        F::MultifaceGrowth(_) => "multiface_growth",
        F::VegetationPatch(_) => "vegetation_patch",
        F::RandomSelector(_) => "random_selector",
        F::SimpleRandomSelector(_) => "simple_random_selector",
        F::RandomBooleanSelector { .. } => "random_boolean_selector",
        // Nether (P7).
        F::GlowstoneBlob => "glowstone_blob",
        F::HugeFungus(_) => "huge_fungus",
        F::NetherForestVegetation(_) => "nether_forest_vegetation",
        F::WeepingVines => "weeping_vines",
        F::TwistingVines(_) => "twisting_vines",
        F::BasaltPillar => "basalt_pillar",
        F::BasaltColumns(_) => "basalt_columns",
        F::Delta(_) => "delta_feature",
        F::ReplaceBlobs(_) => "netherrack_replace_blobs",
        // Overworld (P2d+).
        F::Geode(_) => "geode",
        F::DripstoneCluster(_) => "dripstone_cluster",
        F::LargeDripstone(_) => "large_dripstone",
        F::PointedDripstone(_) => "pointed_dripstone",
        F::SculkPatch(_) => "sculk_patch",
        F::RootSystem(_) => "root_system",
        F::CoralTree => "coral_tree",
        F::CoralClaw => "coral_claw",
        F::CoralMushroom => "coral_mushroom",
        F::Fossil(_) => "fossil",
        // End (P8).
        F::ChorusPlant(_) => "chorus_plant",
        F::EndIsland(_) => "end_island",
        F::EndSpike(_) => "end_spike",
        F::EndGateway(_) => "end_gateway",
        F::BonusChest => "bonus_chest",
        F::VoidStartPlatform => "void_start_platform",
        F::Unsupported(_) => "unsupported",
    }
}

/// **Registre** : les features des biomes de l'overworld sont parsées ; les
/// types non portés sont exactement la liste documentée du README.
#[test]
fn feature_registry_parses_overworld_features() {
    let gen = generator(42);
    let registry = &gen.features;
    let mut kinds = std::collections::HashSet::new();
    let mut unsupported = 0usize;
    for pf in registry.placed_all.values() {
        let kind = kind_of(&pf.feature);
        if kind == "unsupported" {
            unsupported += 1;
        }
        kinds.insert(kind);
    }
    let mut kinds: Vec<&str> = kinds.into_iter().collect();
    kinds.sort_unstable();
    println!(
        "[P2D] registre : {} placed features ({} types portés, {unsupported} non portées), {:?}",
        registry.placed_all.len(),
        kinds.len(),
        registry.unsupported_types
    );
    assert!(
        registry.placed_all.len() >= 150,
        "placed features chargées ({})",
        registry.placed_all.len()
    );
    for kind in [
        "ore",
        "tree",
        "random_patch",
        "simple_block",
        "block_column",
        "bamboo",
        "lake",
        "seagrass",
        "kelp",
        "freeze_top_layer",
        "disk",
        "spring",
        "sea_pickle",
        "vines",
        "block_blob",
        "blue_ice",
        "ice_spike",
        "desert_well",
        "monster_room",
        "underwater_magma",
        "multiface_growth",
        "vegetation_patch",
        "random_selector",
        "simple_random_selector",
        "random_boolean_selector",
        "geode",
        "dripstone_cluster",
        "large_dripstone",
        "sculk_patch",
        "root_system",
        "fossil",
    ] {
        assert!(kinds.contains(&kind), "type porté présent : {kind}");
    }
    // Types portés mais référencés inline (champignons géants) ou absents des
    // biomes de l'overworld (tas de blocs) : présents dans le registre des
    // configured features.
    let mut configured_kinds: Vec<&str> = registry
        .configured_all
        .values()
        .map(|f| kind_of(f))
        .collect();
    configured_kinds.sort_unstable();
    configured_kinds.dedup();
    for kind in ["huge_mushroom"] {
        assert!(
            configured_kinds.contains(&kind),
            "type porté présent (configured) : {kind}"
        );
    }
    // Liste blanche des types non portés : vide, `fossil` est désormais porté
    // (templates NBT `fossil/*` + processeurs `fossil_coal`/`fossil_diamonds`).
    let allowed: [&str; 0] = [];
    for entry in &registry.unsupported_types {
        let short = entry.split([' ', '(']).next().unwrap_or(entry);
        assert!(
            allowed.contains(&short),
            "type non porté inattendu : {entry}"
        );
    }
}

/// **Grottes** : les carvers creusent de l'air sous la surface (sur 2 graines).
#[test]
fn carvers_carve_caves_below_surface() {
    for seed in [42i64, 12345] {
        let gen = generator(seed);
        let mut air_below = 0usize;
        let mut underground = 0usize;
        for cx in 0..3 {
            for cz in 0..3 {
                let mut chunk = Chunk::new(cx, cz);
                gen.generate_chunk(&mut chunk);
                let min_y = gen.settings.min_y;
                for x in 0..CHUNK_SIZE_X {
                    for z in 0..CHUNK_SIZE_Z {
                        for y in 0..(64 - min_y) as usize {
                            let state = chunk.get_state(x, y, z);
                            let block = block_of_state(state);
                            // Sous la surface (profondeur > 8 blocs) et hors
                            // bedrock/deepslate : pierre ou air.
                            let depth_ok = (y as i32 + min_y) < 0;
                            if depth_ok {
                                underground += 1;
                                if block == crate::world::chunk::BLOCK_AIR {
                                    air_below += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
        let ratio = air_below as f64 / underground.max(1) as f64;
        println!(
            "[P2D] graine {seed} : {air_below} blocs d'air sous y=0 sur {underground} ({:.2} %)",
            ratio * 100.0
        );
        assert!(
            ratio > 0.002,
            "graine {seed} : grottes présentes (ratio {ratio:.4})"
        );
    }
}

/// **Arbres** : un biome forestier contient des troncs et des feuilles.
#[test]
fn decorations_place_trees_in_forest() {
    let seed = 42i64;
    let gen = generator(seed);
    // Le spawn de la graine 42 est sur terre en dark_forest (cf. tests P2c) :
    // on décore son chunk (le chunk (0,0) est sous l'eau).
    let (sx, sz) = gen.find_spawn();
    let center = (sx.div_euclid(16), sz.div_euclid(16));
    let (arcs, keys) = build_region(&gen, center);
    let mask = CarvingMask::new(gen.settings.min_y, gen.settings.height);
    let mut logs = 0usize;
    let mut leaves = 0usize;
    {
        let mut region = region(&arcs, keys, center, &gen, &mask);
        let biomes = feature::region_biomes(&mut region, center);
        feature::decorate_chunk(&mut region, &gen.features, &biomes, center.0, center.1);
    }
    for arc in &arcs {
        let chunk = arc.lock().unwrap();
        for name in ["oak_log", "dark_oak_log", "birch_log"] {
            logs += count_block(&chunk, name);
        }
        for name in ["oak_leaves", "dark_oak_leaves", "birch_leaves"] {
            leaves += count_block(&chunk, name);
        }
    }
    println!(
        "[P2D] graine {seed} : {logs} troncs, {leaves} feuilles sur 3×3 chunks (spawn {sx},{sz})"
    );
    assert!(logs > 0, "des troncs d'arbre");
    assert!(leaves > logs, "des feuilles en plus grand nombre");
}

/// **Minerais** : fer/charbon présents dans les bonnes plages de Y.
#[test]
fn decorations_place_ores_in_expected_y_ranges() {
    let seed = 7i64;
    let gen = generator(seed);
    let mut iron = Vec::new();
    let mut coal = Vec::new();
    let (arcs, keys) = build_region(&gen, (0, 0));
    let mask = CarvingMask::new(gen.settings.min_y, gen.settings.height);
    {
        let mut region = region(&arcs, keys, (0, 0), &gen, &mask);
        let biomes = feature::region_biomes(&mut region, (0, 0));
        feature::decorate_chunk(&mut region, &gen.features, &biomes, 0, 0);
    }
    for arc in &arcs {
        let chunk = arc.lock().unwrap();
        for y in 0..CHUNK_SIZE_Y {
            for x in 0..CHUNK_SIZE_X {
                for z in 0..CHUNK_SIZE_Z {
                    let name =
                        crate::minecraft_data::block_name(block_of_state(chunk.get_state(x, y, z)));
                    let wy = y as i32 + gen.settings.min_y;
                    if name == "iron_ore" || name == "deepslate_iron_ore" {
                        iron.push(wy);
                    }
                    if name == "coal_ore" || name == "deepslate_coal_ore" {
                        coal.push(wy);
                    }
                }
            }
        }
    }
    println!(
        "[P2D] graine {seed} : {} fer (y {}..{}), {} charbon (y {}..{})",
        iron.len(),
        iron.iter().min().copied().unwrap_or(0),
        iron.iter().max().copied().unwrap_or(0),
        coal.len(),
        coal.iter().min().copied().unwrap_or(0),
        coal.iter().max().copied().unwrap_or(0),
    );
    assert!(!iron.is_empty(), "du fer généré");
    assert!(!coal.is_empty(), "du charbon généré");
    assert!(
        iron.iter().all(|y| (-64..=72).contains(y)),
        "fer dans la plage Vanilla"
    );
    assert!(
        coal.iter().all(|y| (-64..=320).contains(y)),
        "charbon dans la plage Vanilla"
    );
}

/// **Déterminisme** : deux décorations du même chunk → états identiques.
#[test]
fn decoration_is_deterministic() {
    let seed = 42i64;
    let gen = generator(seed);
    let run = || {
        let (arcs, keys) = build_region(&gen, (1, 1));
        let mask = CarvingMask::new(gen.settings.min_y, gen.settings.height);
        {
            let mut region = region(&arcs, keys, (1, 1), &gen, &mask);
            let biomes = feature::region_biomes(&mut region, (1, 1));
            feature::decorate_chunk(&mut region, &gen.features, &biomes, 1, 1);
        }
        let mut states = Vec::new();
        for arc in &arcs {
            let chunk = arc.lock().unwrap();
            for i in 0..Chunk::block_count() {
                states.push(chunk.state_at_index(i));
            }
        }
        states
    };
    assert_eq!(run(), run(), "décorations identiques");
}

/// **Intégration `World`** : `update_around_player` décore les chunks
/// (troncs/feuilles/minerais présents) et reste déterministe.
#[test]
fn world_decoration_integration() {
    use cgmath::Point3;
    let gen = generator(42);
    let (sx, sz) = gen.find_spawn();
    let mut world = World::with_seed(42);
    world.render_distance = 3;
    world.update_around_player(Point3::new(sx as f32 + 0.5, 100.0, sz as f32 + 0.5));
    assert_eq!(world.loaded_chunk_count(), 49);
    let mut logs = 0usize;
    let mut leaves = 0usize;
    let mut ores = 0usize;
    let center = (sx.div_euclid(16), sz.div_euclid(16));
    for cx in (center.0 - 3)..=(center.0 + 3) {
        for cz in (center.1 - 3)..=(center.1 + 3) {
            let chunk = world.get_chunk(cx, cz).unwrap();
            let chunk = chunk.lock().unwrap();
            for name in ["oak_log", "birch_log", "dark_oak_log", "spruce_log"] {
                logs += count_block(&chunk, name);
            }
            for name in [
                "oak_leaves",
                "birch_leaves",
                "dark_oak_leaves",
                "spruce_leaves",
            ] {
                leaves += count_block(&chunk, name);
            }
            for name in [
                "coal_ore",
                "deepslate_coal_ore",
                "iron_ore",
                "deepslate_iron_ore",
                "copper_ore",
                "deepslate_copper_ore",
            ] {
                ores += count_block(&chunk, name);
            }
        }
    }
    println!("[P2D] World : {logs} troncs, {leaves} feuilles, {ores} minerais sur 49 chunks");
    assert!(logs > 0 && leaves > 0, "arbres dans le monde");
    assert!(ores > 0, "minerais dans le monde");
    // L'ancien invariant « aucun minerai avec de l'eau au-dessus et en dessous »
    // était **infidèle à Vanilla** : `OreFeature.canPlaceOre` (1.20.1) n'exige
    // que le `RuleTest` (tags `stone_ore_replaceables` /
    // `deepslate_ore_replaceables`) et, pour `discard_chance_on_air_exposure > 0`,
    // l'absence d'exposition à l'**air** (`isAdjacentToAir`). L'eau n'est pas de
    // l'air (`BlockState.isAir()` = air/cave_air/void_air), donc une veine de
    // pierre d'un bloc coincée entre deux cellules d'aquifère est une cible
    // légale et le minerai qui la remplace est lui aussi légal. L'invariant
    // réel — « un minerai ne remplace jamais un fluide » — est vérifié par
    // `ores_never_replace_fluid` (snapshot avant/après décoration).
}

/// **Les minerais ne remplacent jamais un fluide** : invariant réel de
/// `OreFeature.canPlaceOre` (1.20.1). La cible doit passer le `RuleTest`
/// (`stone_ore_replaceables` : stone/granite/diorite/andesite ; ou
/// `deepslate_ore_replaceables`) — aucune de ces cibles n'est un fluide — et,
/// si `discard_chance_on_air_exposure > 0`, ne pas être adjacente à l'air.
/// L'eau n'étant pas de l'air, un minerai peut en revanche se retrouver dans
/// une veine de pierre d'un bloc entre deux cellules d'aquifère (légal). On
/// vérifie donc qu'aucun minerai n'occupe une position qui était un fluide
/// **avant** la décoration.
#[test]
fn ores_never_replace_fluid() {
    let gen = generator(42);
    let (sx, sz) = gen.find_spawn();
    let center = (sx.div_euclid(16), sz.div_euclid(16));
    let (arcs, keys) = build_region(&gen, center);
    let water = crate::world::chunk::BLOCK_WATER;
    let lava = super::blocks::BLOCK_LAVA;
    let is_fluid = |chunk: &Chunk, x: usize, y: usize, z: usize| {
        let b = block_of_state(chunk.get_state(x, y, z));
        b == water || b == lava
    };
    // Fluides du terrain (aquifères) avant décoration.
    let mut fluid_before = std::collections::HashSet::new();
    for (i, arc) in arcs.iter().enumerate() {
        let chunk = arc.lock().unwrap();
        for x in 0..CHUNK_SIZE_X {
            for y in 0..CHUNK_SIZE_Y {
                for z in 0..CHUNK_SIZE_Z {
                    if is_fluid(&chunk, x, y, z) {
                        fluid_before.insert((keys[i].0, keys[i].1, x, y, z));
                    }
                }
            }
        }
    }
    let mask = CarvingMask::new(gen.settings.min_y, gen.settings.height);
    {
        let mut region = region(&arcs, keys, center, &gen, &mask);
        let biomes = feature::region_biomes(&mut region, center);
        feature::decorate_chunk(&mut region, &gen.features, &biomes, center.0, center.1);
    }
    let mut ores = 0usize;
    let mut replaced_fluid = 0usize;
    for (i, arc) in arcs.iter().enumerate() {
        let chunk = arc.lock().unwrap();
        for x in 0..CHUNK_SIZE_X {
            for y in 0..CHUNK_SIZE_Y {
                for z in 0..CHUNK_SIZE_Z {
                    let name =
                        crate::minecraft_data::block_name(block_of_state(chunk.get_state(x, y, z)));
                    if !name.ends_with("_ore") {
                        continue;
                    }
                    ores += 1;
                    if fluid_before.contains(&(keys[i].0, keys[i].1, x, y, z)) {
                        replaced_fluid += 1;
                    }
                }
            }
        }
    }
    println!("[P2D] {ores} minerais décorés, {replaced_fluid} posés sur un fluide préexistant");
    assert!(ores > 0, "des minerais générés");
    assert_eq!(replaced_fluid, 0, "aucun minerai ne remplace un fluide");
}

/// **Régression graine de décoration** : valeurs du `setDecorationSeed` Java
/// (oracle `gradlew runserver` instrumenté, graine du corpus). Le chunk (0,0)
/// ne valide que le cas `x = z = 0` (la graine vaut alors le level seed) ; les
/// voisins exposent la composition `BitRandomSource.nextLong` (moitiés signées).
#[test]
fn decoration_seed_matches_java_oracle_neighbours() {
    let seed = 2_283_676_330_622_849_061i64;
    let cases = [
        ((0, 0), 2_283_676_330_622_849_061i64),
        ((16, 0), 849_742_021_631_972_181i64),
        ((0, 16), -1_600_457_582_163_366_827i64),
        ((16, 16), 1_532_960_719_105_748_933i64),
        ((-16, 0), -849_742_021_631_972_171i64),
        ((0, -16), 1_600_457_582_163_366_837i64),
    ];
    for ((x, z), expected) in cases {
        assert_eq!(
            feature::set_decoration_seed(seed, x, z),
            expected,
            "setDecorationSeed({seed}, {x}, {z})"
        );
    }
}

/// **Diagnostic ordre** (ignoré) : décore les 9 chunks autour de (0,0) dans
/// plusieurs ordres et mesure l'écart avec le chunk Java. Sert à choisir l'ordre
/// de `World::decorate_pending` (les blobs de minerai se recouvrent d'un chunk à
/// l'autre : le dernier décorateur gagne).
#[ignore = "diagnostic ordre de décoration 3×3 vs Java"]
#[test]
fn decoration_order_diagnostic_chunk_0_0() {
    use crate::world::gen::dimension::Dimension;
    use crate::world::java::JavaWorld;
    use std::collections::BTreeMap;
    let dir = std::path::PathBuf::from("test_worlds/Minecraft_Rust");
    if !dir.join("level.dat").is_file() {
        eprintln!("corpus absent — test ignoré");
        return;
    }
    assert!(crate::minecraft_data::init(), "données requises");
    let java = JavaWorld::open(&dir).unwrap();
    let imported = java
        .load_chunk(0, 0, Dimension::Overworld)
        .expect("chunk (0,0) full");
    let seed = java.level.seed;
    let gen = generator(seed);
    // 5×5 autour de (0,0) : les 9 chunks décorables ont leurs 8 voisins.
    let mut chunks: BTreeMap<(i32, i32), Arc<Mutex<Chunk>>> = BTreeMap::new();
    for cz in -2..=2 {
        for cx in -2..=2 {
            let mut chunk = Chunk::new(cx, cz);
            gen.generate_chunk(&mut chunk);
            chunks.insert((cx, cz), Arc::new(Mutex::new(chunk)));
        }
    }
    let decorate = |key: (i32, i32)| {
        let mut arcs = Vec::with_capacity(9);
        let mut keys = [(0, 0); 9];
        for dz in -1..=1 {
            for dx in -1..=1 {
                let k = (key.0 + dx, key.1 + dz);
                keys[((dx + 1) + (dz + 1) * 3) as usize] = k;
                arcs.push(chunks[&k].clone());
            }
        }
        let mask = CarvingMask::new(gen.settings.min_y, gen.settings.height);
        let guards = arcs.iter().map(|arc| arc.lock().unwrap()).collect();
        let mut region = WorldGenRegion::new(guards, keys, key, &gen, &mask);
        let biomes = feature::region_biomes(&mut region, key);
        feature::decorate_chunk(&mut region, &gen.features, &biomes, key.0, key.1);
    };
    let mismatch = |chunk: &Chunk| {
        let mut n = 0usize;
        for x in 0..CHUNK_SIZE_X {
            for z in 0..CHUNK_SIZE_Z {
                for y in 0..CHUNK_SIZE_Y {
                    if block_of_state(imported.get_state(x, y, z))
                        != block_of_state(chunk.get_state(x, y, z))
                    {
                        n += 1;
                    }
                }
            }
        }
        n
    };
    let keys9: Vec<(i32, i32)> = (-1..=1)
        .flat_map(|dz| (-1..=1).map(move |dx| (dx, dz)))
        .collect();
    let orders: Vec<(&str, Vec<(i32, i32)>)> = vec![
        (
            "centre d'abord",
            std::iter::once((0, 0))
                .chain(keys9.iter().copied().filter(|k| *k != (0, 0)))
                .collect(),
        ),
        (
            "centre en dernier",
            keys9
                .iter()
                .copied()
                .filter(|k| *k != (0, 0))
                .chain(std::iter::once((0, 0)))
                .collect(),
        ),
        ("ligne par ligne", keys9.iter().copied().collect()),
        ("ligne inverse", keys9.iter().rev().copied().collect()),
        (
            "anneau puis centre",
            vec![
                (0, -1),
                (1, -1),
                (1, 0),
                (1, 1),
                (0, 1),
                (-1, 1),
                (-1, 0),
                (-1, -1),
                (0, 0),
            ],
        ),
        (
            "centre puis anneau horaire",
            vec![
                (0, 0),
                (0, -1),
                (1, -1),
                (1, 0),
                (1, 1),
                (0, 1),
                (-1, 1),
                (-1, 0),
                (-1, -1),
            ],
        ),
    ];
    for (name, order) in orders {
        // Repartir de copies fraîches (terrain seul).
        for ((cx, cz), arc) in chunks.iter() {
            let mut chunk = Chunk::new(*cx, *cz);
            gen.generate_chunk(&mut chunk);
            *arc.lock().unwrap() = chunk;
        }
        for key in &order {
            if chunks.contains_key(&(key.0 - 1, key.1 - 1))
                && chunks.contains_key(&(key.0 + 1, key.1 + 1))
            {
                decorate(*key);
            }
        }
        let n = {
            let c = chunks[&(0, 0)].lock().unwrap();
            mismatch(&c)
        };
        eprintln!("[DECOR-ORDER] {name}: {n} divergences");
    }
}

/// **Diagnostic origines** (ignoré) : décore uniquement le chunk (0,0) du corpus
/// avec `MC_DECOR_DEBUG=1` ; les lignes `[DECOR-SEED]`/`[ORE]` donnent la
/// séquence origine par feature à comparer aux sondes Java (`PROBE-ORE`).
#[ignore = "diagnostic origines minerais chunk (0,0)"]
#[test]
fn ore_origins_diagnostic_chunk_0_0() {
    let seed = 2_283_676_330_622_849_061i64;
    let gen = generator(seed);
    let center = (0, 0);
    let (arcs, keys) = build_region(&gen, center);
    let mask = CarvingMask::new(gen.settings.min_y, gen.settings.height);
    let mut region = region(&arcs, keys, center, &gen, &mask);
    let biomes = feature::region_biomes(&mut region, center);
    eprintln!("[DECOR-BIOMES] {biomes:?}");
    feature::decorate_chunk(&mut region, &gen.features, &biomes, center.0, center.1);
}

/// **Diagnostic** (M4/P2d) : compare le chunk (0,0) **décoré** par l'engine au
/// chunk Java importé (features + tick côté Java).
///
/// Deux chiffres : le total brut (inclut les artefacts du **tick** Java — eau
/// écoulée, obsidienne sur lave, eau gelée) et le total *normalisé* qui exclut
/// les divergences dont le bloc Java est `water`/`obsidian`. Le résidu de
/// worldgen est de 30 cellules : `glow_lichen` est désormais fidèle (0 écart) ;
/// restent `moss_block`/`cave_vines` (patchs de lush caves hors biome fidèle
/// dans cette région), 5 minerais et 1 glace.
#[test]
fn decorated_features_diagnostic_vs_java_chunk_0_0() {
    use crate::world::gen::dimension::Dimension;
    use crate::world::java::JavaWorld;
    let dir = std::path::PathBuf::from("test_worlds/Minecraft_Rust");
    if !dir.join("level.dat").is_file() {
        eprintln!("corpus absent — test ignoré");
        return;
    }
    assert!(
        crate::minecraft_data::init(),
        "données Prismarine requises pour le diagnostic"
    );
    let java = JavaWorld::open(&dir).unwrap();
    let imported = java
        .load_chunk(0, 0, Dimension::Overworld)
        .expect("chunk (0,0) full");
    // Chunk (0,0) chargé (terrain + décoration) : update autour du bloc (0,0).
    use cgmath::Point3;
    let mut world = World::with_seed_i64(java.level.seed);
    // RD 2 : les 8 voisins ont leurs propres 8 voisins, donc leurs features
    // (ancrées chez eux mais qui écrivent dans (0,0)) sont exécutées. Avec
    // RD 1, seul (0,0) était décoré et le diagnostic était biaisé.
    world.render_distance = 2;
    world.update_around_player(Point3::new(0.5, 100.0, 0.5));
    let generated = world.get_chunk(0, 0).unwrap();
    let generated = generated.lock().unwrap();
    let name =
        |state: u16| crate::minecraft_data::block_name(crate::world::block::block_of_state(state));
    let mut mismatches = 0usize;
    // Blocs dont l'absence vient des **features** (blobs de minerai, glace,
    // lichen…), pas du terrain : les compter séparément donne le vrai résidu
    // terrain.
    let feature_block = |n: &str| {
        n.ends_with("_ore")
            || matches!(
                n,
                "tuff"
                    | "granite"
                    | "diorite"
                    | "andesite"
                    | "dirt"
                    | "gravel"
                    | "obsidian"
                    | "ice"
                    | "moss_block"
                    | "glow_lichen"
                    | "clay"
            )
    };
    let mut terrain = 0usize;
    // Le chunk Java de référence a été **tické** : l'eau qui s'écoule et la
    // lave devenue obsidienne sont des artefacts post-génération, pas du
    // worldgen. On les compte à part pour rendre visible le vrai résidu.
    let mut ticked = 0usize;
    let mut examples: Vec<String> = Vec::new();
    let mut pair_counts: std::collections::BTreeMap<(String, String), usize> =
        std::collections::BTreeMap::new();
    let mut java_counts: std::collections::BTreeMap<String, usize> =
        std::collections::BTreeMap::new();
    let mut engine_counts: std::collections::BTreeMap<String, usize> =
        std::collections::BTreeMap::new();
    let mut common_counts: std::collections::BTreeMap<String, usize> =
        std::collections::BTreeMap::new();
    for x in 0..CHUNK_SIZE_X {
        for z in 0..CHUNK_SIZE_Z {
            for y in 0..CHUNK_SIZE_Y {
                let a = imported.get_state(x, y, z);
                let b = generated.get_state(x, y, z);
                let na = name(a);
                let nb = name(b);
                *java_counts.entry(na.to_string()).or_default() += 1;
                *engine_counts.entry(nb.to_string()).or_default() += 1;
                if block_of_state(a) != block_of_state(b) {
                    mismatches += 1;
                    *pair_counts
                        .entry((na.to_string(), nb.to_string()))
                        .or_default() += 1;
                    if matches!(na, "water" | "obsidian") {
                        ticked += 1;
                    }
                    if !feature_block(name(a)) {
                        terrain += 1;
                    }
                    if examples.len() < 12 {
                        examples.push(format!("({x},{y},{z}) java={na} engine={nb}"));
                    }
                } else if na == nb
                    && matches!(
                        na,
                        "tuff" | "granite" | "diorite" | "andesite" | "deepslate"
                    )
                {
                    *common_counts.entry(na.to_string()).or_default() += 1;
                }
            }
        }
    }
    eprintln!(
        "[JAVA-DECOR] {mismatches}/98304 divergences — résidu hors features : {terrain} — exemples : {examples:?}"
    );
    eprintln!(
        "[JAVA-DECOR] normalisé (hors tick eau/obsidienne) : {} /98304 (artefacts tick : {ticked})",
        mismatches - ticked
    );
    let mut top_pairs: Vec<_> = pair_counts.iter().collect();
    top_pairs.sort_by(|a, b| b.1.cmp(a.1));
    let table: Vec<String> = top_pairs
        .iter()
        .take(14)
        .map(|((ja, en), n)| format!("{ja}->{en}={n}"))
        .collect();
    eprintln!("[JAVA-DECOR] paires (java->engine) : {}", table.join(", "));
    let per_block: Vec<String> = [
        "tuff",
        "granite",
        "diorite",
        "andesite",
        "deepslate",
        "water",
        "obsidian",
    ]
    .iter()
    .map(|b| {
        format!(
            "{b}: java={} engine={} common={}",
            java_counts.get(*b).copied().unwrap_or(0),
            engine_counts.get(*b).copied().unwrap_or(0),
            common_counts.get(*b).copied().unwrap_or(0)
        )
    })
    .collect();
    eprintln!("[JAVA-DECOR] blocs : {}", per_block.join(" | "));

    // Garde-fou de non-régression (oracle Java du corpus). Les 239 écarts
    // d'eau/obsidienne sont des artefacts de tick du chunk Java ; le résidu
    // worldgen réel doit rester très faible.
    assert!(
        mismatches <= 280,
        "divergences décorées : {mismatches} (attendu ≤ 280)"
    );
    assert!(
        mismatches - ticked <= 32,
        "résidu worldgen normalisé : {} (attendu ≤ 32)",
        mismatches - ticked
    );
}

/// **Aucune végétation dans l'eau** : chaque plante posée repose sur un sol
/// (jamais sur/à la place de l'eau ou dans l'air) — invariant `can_survive` /
/// `would_survive` des placements.
#[test]
fn vegetation_never_in_water() {
    use cgmath::Point3;
    let mut world = World::with_seed(42);
    world.render_distance = 3;
    world.update_around_player(Point3::new(0.5, 100.0, 0.5));
    // Plantes simples (support obligatoire sous le bloc).
    let plants = [
        "short_grass",
        "grass",
        "fern",
        "dead_bush",
        "dandelion",
        "poppy",
        "blue_orchid",
        "allium",
        "azure_bluet",
        "red_tulip",
        "orange_tulip",
        "white_tulip",
        "pink_tulip",
        "oxeye_daisy",
        "cornflower",
        "lily_of_the_valley",
        "oak_sapling",
        "birch_sapling",
        "spruce_sapling",
        "cactus",
        "sugar_cane",
        "bamboo",
        "moss_carpet",
    ];
    let plant_ids: Vec<u16> = plants
        .iter()
        .filter_map(|n| crate::minecraft_data::id_by_name(n))
        .collect();
    let mut checked = 0usize;
    let mut water_support = 0usize;
    let mut air_support = 0usize;
    for cx in -3..=3 {
        for cz in -3..=3 {
            let chunk = world.get_chunk(cx, cz).unwrap();
            let chunk = chunk.lock().unwrap();
            for x in 0..CHUNK_SIZE_X {
                for z in 0..CHUNK_SIZE_Z {
                    for y in 1..CHUNK_SIZE_Y {
                        let block = block_of_state(chunk.get_state(x, y, z));
                        if !plant_ids.contains(&block) {
                            continue;
                        }
                        checked += 1;
                        let below = block_of_state(chunk.get_state(x, y - 1, z));
                        if below == crate::world::chunk::BLOCK_WATER {
                            water_support += 1;
                        }
                        if below == crate::world::chunk::BLOCK_AIR {
                            air_support += 1;
                        }
                    }
                }
            }
        }
    }
    println!(
        "[P2D] végétation : {checked} plantes, {water_support} sur eau, {air_support} flottantes"
    );
    assert!(checked > 0, "des plantes générées");
    assert_eq!(water_support, 0, "aucune plante posée sur l'eau");
    assert_eq!(air_support, 0, "aucune plante flottante");
}

/// Cache de colonnes : vérification exhaustive sur la zone du test
/// d'équivalence asynchrone (graine 91) — chaque entrée doit être bit-à-bit
/// `biome_at_quart`.
#[test]
fn biome_quart_column_matches_point_sampling_seed91() {
    let gen = generator(91);
    let min_qy = gen.settings.min_y >> 2;
    let max_qy = (gen.settings.min_y + gen.settings.height) >> 2;
    for qx in -12..=12 {
        for qz in -12..=12 {
            let column = gen.biome_quart_column(qx, qz);
            assert_eq!(column.len(), (max_qy - min_qy) as usize);
            for qy in min_qy..max_qy {
                assert_eq!(
                    column[(qy - min_qy) as usize],
                    gen.biome_at_quart(qx, qy, qz),
                    "biome ({qx},{qy},{qz})"
                );
            }
        }
    }
}

/// **Non-régression `Heightmaps::update` fusionné** : après une série
/// d'écritures (pose et retrait, y variés), les six heightmaps incrémentaux
/// doivent être identiques à un `prime` complet du chunk final.
#[test]
fn heightmap_incremental_matches_prime() {
    use super::chunk_gen::HeightmapKind;
    let gen = generator(42);
    let mut chunk = Chunk::new(0, 0);
    gen.generate_chunk(&mut chunk);
    let min_y = gen.settings.min_y;
    let mut hm = Heightmaps::prime(&chunk, min_y);
    let mut state = 0x1234_5678_9abc_def0u64;
    let mut rng = move || {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (state >> 33) as u32
    };
    let palette = [
        crate::world::block::default_state(BLOCK_STONE),
        crate::world::block::default_state(BLOCK_DIRT),
        crate::world::block::default_state(BLOCK_GRASS_BLOCK),
        crate::world::block::default_state(BLOCK_WATER),
        0,
        0,
    ];
    for _ in 0..2_000 {
        let x = (rng() % CHUNK_SIZE_X as u32) as usize;
        let z = (rng() % CHUNK_SIZE_Z as u32) as usize;
        // Priorité aux couches proches de la surface, plus quelques blocs
        // profonds/élevés pour exercer les deux branches (pose vs retrait).
        let y = if rng() % 4 == 0 {
            (rng() % CHUNK_SIZE_Y as u32) as i32 + min_y
        } else {
            let column_top = hm.get_first_available(HeightmapKind::WorldSurface, x, z);
            (column_top - 3 + (rng() % 7) as i32).clamp(min_y, min_y + CHUNK_SIZE_Y as i32 - 1)
        };
        let new_state = palette[(rng() % palette.len() as u32) as usize];
        if chunk.set_state(x, (y - min_y) as usize, z, new_state) {
            hm.update(&chunk, x, y, z);
        }
    }
    let fresh = Heightmaps::prime(&chunk, min_y);
    for kind in [
        HeightmapKind::WorldSurfaceWg,
        HeightmapKind::OceanFloorWg,
        HeightmapKind::WorldSurface,
        HeightmapKind::OceanFloor,
        HeightmapKind::MotionBlocking,
        HeightmapKind::MotionBlockingNoLeaves,
    ] {
        for x in 0..CHUNK_SIZE_X {
            for z in 0..CHUNK_SIZE_Z {
                assert_eq!(
                    hm.get_first_available(kind, x, z),
                    fresh.get_first_available(kind, x, z),
                    "{kind:?} colonne ({x},{z})"
                );
            }
        }
    }
}

/// **Non-régression du cache de colonnes de biomes** : `region_biomes` doit
/// renvoyer exactement la même liste (même ordre d'insertion) qu'un scan
/// direct `biome_at_quart`, sans passer par `biome_quart_column`.
#[test]
fn region_biomes_matches_direct_sampling() {
    let seed = 42i64;
    let gen = generator(seed);
    let (arcs, keys) = build_region(&gen, (1, 1));
    let mask = CarvingMask::new(gen.settings.min_y, gen.settings.height);
    let cached = {
        let mut region = region(&arcs, keys, (1, 1), &gen, &mask);
        feature::region_biomes(&mut region, (1, 1))
    };
    let mut direct: Vec<super::biome::BiomeId> = Vec::new();
    let min_quart_y = gen.settings.min_y >> 2;
    let max_quart_y = (gen.settings.min_y + gen.settings.height) >> 2;
    for dz in -1..=1 {
        for dx in -1..=1 {
            let min_x = (1 + dx) * CHUNK_SIZE_X as i32;
            let min_z = (1 + dz) * CHUNK_SIZE_Z as i32;
            for i in 0..4 {
                for j in 0..4 {
                    let qx = (min_x >> 2) + i;
                    let qz = (min_z >> 2) + j;
                    for qy in min_quart_y..max_quart_y {
                        let biome = gen.biome_at_quart(qx, qy, qz);
                        if !direct.contains(&biome) {
                            direct.push(biome);
                        }
                    }
                }
            }
        }
    }
    assert_eq!(cached, direct, "cache de colonnes transparent");
}

/// **Performance série** de la décoration d'une ligne de chunks distincts
/// (chemin streaming : un chunk à la fois sur le thread principal).
///
/// `#[ignore]` : mesure dépendante de la charge. Lancer avec
/// `--ignored --test-threads=1`, éventuellement `MC_DECO_PROFILE=1`.
#[test]
#[ignore = "perf dépendante de la charge — lancer avec --ignored"]
fn decoration_serial_streaming_performance() {
    let gen = generator(42);
    let (sx, sz) = gen.find_spawn();
    let center = (
        sx.div_euclid(CHUNK_SIZE_X as i32),
        sz.div_euclid(CHUNK_SIZE_Z as i32),
    );
    let mask = CarvingMask::new(gen.settings.min_y, gen.settings.height);
    let mut rows = Vec::new();
    for dz in -1..=1 {
        for dx in -1..=1 {
            let c = (center.0 + dx, center.1 + dz);
            let (arcs, keys) = build_region(&gen, c);
            let mut region = region(&arcs, keys, c, &gen, &mask);
            let start = Instant::now();
            let biomes = feature::region_biomes(&mut region, c);
            let biomes_ms = start.elapsed().as_secs_f64() * 1000.0;
            let start = Instant::now();
            feature::decorate_chunk(&mut region, &gen.features, &biomes, c.0, c.1);
            let features_ms = start.elapsed().as_secs_f64() * 1000.0;
            rows.push((c, biomes_ms, features_ms));
        }
    }
    let worst = rows.iter().map(|(_, b, f)| b + f).fold(0.0f64, f64::max);
    let avg = rows.iter().map(|(_, b, f)| b + f).sum::<f64>() / rows.len() as f64;
    for (c, b, f) in &rows {
        println!(
            "[P2D] streaming chunk ({},{}) : biomes {b:.2} ms, features {f:.2} ms",
            c.0, c.1
        );
    }
    println!("[P2D] streaming série : moyenne {avg:.2} ms/chunk, pire {worst:.2} ms");
    assert!(
        worst < 120.0,
        "décoration série bornée sous charge ({worst:.2} ms)"
    );
}

/// **Performance** : décoration d'un chunk (région 3×3 déjà générée).
#[test]
fn decoration_performance() {
    let seed = 42i64;
    let gen = generator(seed);
    let (arcs, keys) = build_region(&gen, (0, 0));
    let mask = CarvingMask::new(gen.settings.min_y, gen.settings.height);
    // Préchauffage (caches de bruit, tags).
    {
        let mut region = region(&arcs, keys, (0, 0), &gen, &mask);
        let biomes = feature::region_biomes(&mut region, (0, 0));
        feature::decorate_chunk(&mut region, &gen.features, &biomes, 0, 0);
    }
    let iterations = 8;
    let start = Instant::now();
    for _ in 0..iterations {
        let mut region = region(&arcs, keys, (0, 0), &gen, &mask);
        let biomes = feature::region_biomes(&mut region, (0, 0));
        feature::decorate_chunk(&mut region, &gen.features, &biomes, 0, 0);
    }
    let ms = start.elapsed().as_secs_f64() * 1000.0 / iterations as f64;
    println!("[P2D] décoration : {ms:.2} ms/chunk (région 3×3, release)");
    // Garde-fou **tolérant à la charge** (valeur au repos ~1 ms/chunk ; sous
    // `cargo test` parallèle, la mesure en temps réel peut être 20× plus haute).
    assert!(
        ms < 120.0,
        "décoration < 120 ms/chunk sous charge ({ms:.2})"
    );
}

/// **Performance de démarrage** : terrain + décoration sur un lot réel
/// (`World::update_around_player`), ms/chunk en release.
///
/// `#[ignore]` : mesure en temps réel dépendante de la charge machine ; sous
/// `cargo test` parallèle elle dépasse régulièrement le seuil alors que la
/// valeur au repos est bonne. Lancer avec `--ignored`.
#[test]
#[ignore = "perf dépendante de la charge — lancer avec --ignored"]
fn startup_terrain_plus_decoration_performance() {
    use cgmath::Point3;
    let gen = generator(42);
    let (sx, sz) = gen.find_spawn();
    let start = Instant::now();
    let mut world = World::with_seed(42);
    world.render_distance = 6;
    world.update_around_player(Point3::new(sx as f32 + 0.5, 100.0, sz as f32 + 0.5));
    let total = start.elapsed();
    let n = world.loaded_chunk_count();
    let ms = total.as_secs_f64() * 1000.0 / n as f64;
    println!(
        "[P2D] démarrage : {n} chunks en {:.2} s ({ms:.2} ms/chunk, terrain + décoration)",
        total.as_secs_f64()
    );
    assert_eq!(n, 169, "169 chunks (13×13)");
    // Garde-fou **tolérant à la charge** : sous `cargo test` parallèle (16
    // threads + autres tests), la génération parallèle est mesurée en temps réel
    // et peut dépasser largement la valeur au repos (~9 ms/chunk). Les chiffres
    // de référence sont mesurés en release via `MC_PERF` (`[WORLDGEN]`).
    assert!(
        ms < 60.0,
        "génération complète < 60 ms/chunk sous charge ({ms:.2})"
    );
}

/// `Heightmaps::prime` saute les sections vides au-dessus du terrain sans
/// changer aucune des six hauteurs : chunk vide (min_y partout), solide sous
/// des feuilles (océan/écoulement plus bas que la surface), eau au-dessus.
#[test]
fn heightmaps_prime_saute_sections_vides_et_garde_les_six_types() {
    use super::chunk_gen::{HeightmapKind, Heightmaps};
    assert!(crate::minecraft_data::init(), "données Prismarine requises");
    let min_y = -64i32;
    let empty = Chunk::new(0, 0);
    let hm = Heightmaps::prime(&empty, min_y);
    for kind in [
        HeightmapKind::WorldSurfaceWg,
        HeightmapKind::OceanFloorWg,
        HeightmapKind::WorldSurface,
        HeightmapKind::OceanFloor,
        HeightmapKind::MotionBlocking,
        HeightmapKind::MotionBlockingNoLeaves,
    ] {
        for x in 0..16 {
            for z in 0..16 {
                assert_eq!(hm.get_first_available(kind, x, z), min_y, "{kind:?} vide");
            }
        }
    }

    let mut chunk = Chunk::new(0, 0);
    let stone = crate::world::block::default_state(BLOCK_STONE);
    let leaves = crate::world::block::default_state(crate::world::chunk::BLOCK_OAK_LEAVES);
    let water = crate::world::block::default_state(BLOCK_WATER);
    // Colonne (3,5) : pierre locale y=100 (monde 36) et eau y=130.
    chunk.set_state(3, 100, 5, stone);
    chunk.set_state(3, 130, 5, water);
    // Colonne (4,5) : pierre y=100 et feuilles y=120 (exclues de
    // `MotionBlockingNoLeaves` mais bloquantes pour `OceanFloor`).
    chunk.set_state(4, 100, 5, stone);
    chunk.set_state(4, 120, 5, leaves);
    // Colonne (9,9) : pierre locale y=3 (monde -61) seulement.
    chunk.set_state(9, 3, 9, stone);
    let hm = Heightmaps::prime(&chunk, min_y);
    let ground = min_y + 101;
    assert_eq!(hm.get_first_available(HeightmapKind::WorldSurfaceWg, 3, 5), min_y + 131);
    assert_eq!(hm.get_first_available(HeightmapKind::OceanFloorWg, 3, 5), ground);
    assert_eq!(hm.get_first_available(HeightmapKind::WorldSurface, 3, 5), min_y + 131);
    assert_eq!(hm.get_first_available(HeightmapKind::OceanFloor, 3, 5), ground);
    assert_eq!(hm.get_first_available(HeightmapKind::MotionBlocking, 3, 5), min_y + 131);
    assert_eq!(hm.get_first_available(HeightmapKind::MotionBlockingNoLeaves, 3, 5), min_y + 131);
    for kind in [
        HeightmapKind::WorldSurfaceWg,
        HeightmapKind::OceanFloorWg,
        HeightmapKind::WorldSurface,
        HeightmapKind::OceanFloor,
        HeightmapKind::MotionBlocking,
    ] {
        assert_eq!(hm.get_first_available(kind, 4, 5), min_y + 121, "{kind:?} feuilles");
    }
    assert_eq!(
        hm.get_first_available(HeightmapKind::MotionBlockingNoLeaves, 4, 5),
        ground,
        "feuilles exclues de MOTION_BLOCKING_NO_LEAVES"
    );
    let low = min_y + 4;
    for kind in [
        HeightmapKind::WorldSurfaceWg,
        HeightmapKind::OceanFloorWg,
        HeightmapKind::WorldSurface,
        HeightmapKind::OceanFloor,
        HeightmapKind::MotionBlocking,
        HeightmapKind::MotionBlockingNoLeaves,
    ] {
        assert_eq!(hm.get_first_available(kind, 9, 9), low, "{kind:?} basse");
    }
}

/// Performance : `Heightmaps::prime` et `region_biomes` (diagnostic).
#[test]
fn decoration_substep_performance() {
    let seed = 42i64;
    let gen = generator(seed);
    let (arcs, keys) = build_region(&gen, (0, 0));
    let mask = CarvingMask::new(gen.settings.min_y, gen.settings.height);
    let start = Instant::now();
    for _ in 0..10 {
        let chunk = arcs[4].lock().unwrap();
        let _ = Heightmaps::prime(&chunk, gen.settings.min_y);
    }
    let prime_ms = start.elapsed().as_secs_f64() * 1000.0 / 10.0;
    let start = Instant::now();
    for _ in 0..10 {
        let mut region = region(&arcs, keys, (0, 0), &gen, &mask);
        let _ = feature::region_biomes(&mut region, (0, 0));
    }
    let biomes_ms = start.elapsed().as_secs_f64() * 1000.0 / 10.0;
    println!("[P2D] prime {prime_ms:.2} ms, region_biomes {biomes_ms:.2} ms");
}

// ─────────────────────────────────────────────────────────────────────────────
// Features « manquantes » (P2d+) : tests synthétiques déterministes
// ─────────────────────────────────────────────────────────────────────────────

use super::rng::Rng;

/// Neuf chunks vides (aucun terrain) pour sculpter un décor contrôlé.
fn synthetic_chunks() -> (Vec<Arc<Mutex<Chunk>>>, [(i32, i32); 9]) {
    let mut arcs = Vec::with_capacity(9);
    let mut keys = [(0, 0); 9];
    for dz in -1..=1 {
        for dx in -1..=1 {
            let key = (dx, dz);
            keys[((dx + 1) + (dz + 1) * 3) as usize] = key;
            arcs.push(Arc::new(Mutex::new(Chunk::new(key.0, key.1))));
        }
    }
    (arcs, keys)
}

fn fill_world(
    arcs: &[Arc<Mutex<Chunk>>],
    keys: [(i32, i32); 9],
    gen: &super::chunk_gen::OverworldGenerator,
    y_min: i32,
    y_max: i32,
    f: impl Fn(i32, i32, i32) -> u16,
) {
    let min_y = gen.settings.min_y;
    for (i, arc) in arcs.iter().enumerate() {
        let mut chunk = arc.lock().unwrap();
        let (cx, cz) = keys[i];
        for ly in (y_min - min_y)..(y_max - min_y) {
            let wy = ly + min_y;
            for lx in 0..CHUNK_SIZE_X {
                for lz in 0..CHUNK_SIZE_Z {
                    let wx = cx * 16 + lx as i32;
                    let wz = cz * 16 + lz as i32;
                    // `Chunk::set_state` attend l'index Y **local** moteur
                    // (0..384) ; `set_state_world` ne traduit pas Y
                    // (contrairement à X/Z), d'où l'écriture directe en local.
                    chunk.set_state(lx, ly as usize, lz, f(wx, wy, wz));
                }
            }
        }
    }
}

fn run_configured(
    gen: &super::chunk_gen::OverworldGenerator,
    arcs: &[Arc<Mutex<Chunk>>],
    keys: [(i32, i32); 9],
    name: &str,
    seed: i64,
    origin: super::feature::Pos,
) -> bool {
    let feature = gen
        .features
        .configured_all
        .get(name)
        .unwrap_or_else(|| panic!("configured feature absente : {name}"))
        .clone();
    let mask = CarvingMask::new(gen.settings.min_y, gen.settings.height);
    let guards: Vec<_> = arcs.iter().map(|arc| arc.lock().unwrap()).collect();
    let mut region = WorldGenRegion::new(guards, keys, (0, 0), gen, &mask);
    let mut rng = Rng::worldgen_seed(seed);
    feature::place_feature(&feature, &mut region, &mut rng, origin)
}

fn count_all(arcs: &[Arc<Mutex<Chunk>>], name: &str) -> usize {
    arcs.iter()
        .map(|arc| count_block(&arc.lock().unwrap(), name))
        .sum()
}

fn snapshot(arcs: &[Arc<Mutex<Chunk>>]) -> Vec<u16> {
    let mut states = Vec::new();
    for arc in arcs {
        let chunk = arc.lock().unwrap();
        for i in 0..Chunk::block_count() {
            states.push(chunk.state_at_index(i));
        }
    }
    states
}

fn stone() -> u16 {
    crate::world::block::default_state(BLOCK_STONE)
}

fn air() -> u16 {
    0
}

fn block_state(name: &str) -> u16 {
    crate::minecraft_data::id_by_name(name)
        .map(crate::world::block::default_state)
        .unwrap_or(0)
}

/// `GeodeFeature` : coquille de calcite/basalt lisse, améthyste et buds.
#[test]
fn geode_places_amethyst_layers_and_is_deterministic() {
    let gen = generator(42);
    let build = || {
        let (arcs, keys) = synthetic_chunks();
        fill_world(&arcs, keys, &gen, gen.settings.min_y, 100, |_, y, _| {
            if y < 80 {
                stone()
            } else {
                air()
            }
        });
        (arcs, keys)
    };
    let (arcs, keys) = build();
    assert!(run_configured(
        &gen,
        &arcs,
        keys,
        "minecraft:amethyst_geode",
        7,
        super::feature::Pos::new(8, 40, 8),
    ));
    let amethyst = count_all(&arcs, "amethyst_block");
    let calcite = count_all(&arcs, "calcite");
    let basalt = count_all(&arcs, "smooth_basalt");
    println!("[FEATURE] geode : {amethyst} amethyst, {calcite} calcite, {basalt} smooth_basalt");
    assert!(amethyst > 0 && calcite > 0 && basalt > 0, "couches de géode");

    let first = snapshot(&arcs);
    let (arcs2, keys2) = build();
    run_configured(
        &gen,
        &arcs2,
        keys2,
        "minecraft:amethyst_geode",
        7,
        super::feature::Pos::new(8, 40, 8),
    );
    assert_eq!(first, snapshot(&arcs2), "géode déterministe");
}

/// `DripstoneClusterFeature` : sol/plafond de grotte, dripstone et pointes.
#[test]
fn dripstone_cluster_places_stalactites_and_stalagmites() {
    let gen = generator(42);
    let build = || {
        let (arcs, keys) = synthetic_chunks();
        fill_world(&arcs, keys, &gen, gen.settings.min_y, 100, |_, y, _| {
            if y < 30 || y > 46 {
                stone()
            } else {
                air()
            }
        });
        (arcs, keys)
    };
    let (arcs, keys) = build();
    assert!(run_configured(
        &gen,
        &arcs,
        keys,
        "minecraft:dripstone_cluster",
        11,
        super::feature::Pos::new(8, 38, 8),
    ));
    let blocks = count_all(&arcs, "dripstone_block");
    let spikes = count_all(&arcs, "pointed_dripstone");
    println!("[FEATURE] dripstone_cluster : {blocks} dripstone_block, {spikes} pointed_dripstone");
    assert!(blocks > 0, "couches de dripstone_block");
    assert!(spikes > 0, "stalactites/stalagmites");

    let first = snapshot(&arcs);
    let (arcs2, keys2) = build();
    run_configured(
        &gen,
        &arcs2,
        keys2,
        "minecraft:dripstone_cluster",
        11,
        super::feature::Pos::new(8, 38, 8),
    );
    assert_eq!(first, snapshot(&arcs2), "dripstone cluster déterministe");
}

/// `LargeDripstoneFeature` : grandes colonnes dans une grotte.
#[test]
fn large_dripstone_places_columns() {
    let gen = generator(42);
    let (arcs, keys) = synthetic_chunks();
    fill_world(&arcs, keys, &gen, gen.settings.min_y, 100, |_, y, _| {
        if y < 30 || y > 46 {
            stone()
        } else {
            air()
        }
    });
    assert!(run_configured(
        &gen,
        &arcs,
        keys,
        "minecraft:large_dripstone",
        13,
        super::feature::Pos::new(8, 38, 8),
    ));
    let blocks = count_all(&arcs, "dripstone_block");
    let spikes = count_all(&arcs, "pointed_dripstone");
    println!("[FEATURE] large_dripstone : {blocks} dripstone_block, {spikes} pointed_dripstone");
    // `LargeDripstoneFeature` ne pose que des colonnes de `dripstone_block`
    // (`DripstoneGenerator.generate`) ; les pointes proviennent des
    // `pointed_dripstone`/`dripstone_cluster` voisins, pas de cette feature.
    assert!(blocks > 0, "grandes colonnes de dripstone");
    assert_eq!(spikes, 0, "large_dripstone ne pose pas de pointed_dripstone");
}

/// `SmallDripstoneFeature` : pointe sur un sol de pierre.
#[test]
fn pointed_dripstone_places_spikes_on_floor() {
    let gen = generator(42);
    let (arcs, keys) = synthetic_chunks();
    fill_world(&arcs, keys, &gen, gen.settings.min_y, 100, |_, y, _| {
        if y <= 30 || y >= 42 {
            stone()
        } else {
            air()
        }
    });
    // `pointed_dripstone.json` est un `simple_random_selector` de deux
    // variantes (scan vers le bas sur un sol, vers le haut sous un plafond) :
    // le monde synthétique doit offrir les deux surfaces pour que la variante
    // tirée par le RNG puisse toujours se poser.
    assert!(run_configured(
        &gen,
        &arcs,
        keys,
        "minecraft:pointed_dripstone",
        17,
        super::feature::Pos::new(8, 31, 8),
    ));
    let spikes = count_all(&arcs, "pointed_dripstone");
    let blocks = count_all(&arcs, "dripstone_block");
    println!("[FEATURE] pointed_dripstone : {spikes} pointes, {blocks} dripstone_block");
    assert!(spikes > 0, "pointes de dripstone");
}

/// `SculkPatchFeature` : sculk/veines/catalyseur sur deepslate.
#[test]
fn sculk_patch_spreads_sculk_and_is_deterministic() {
    let gen = generator(42);
    let build = || {
        let (arcs, keys) = synthetic_chunks();
        fill_world(&arcs, keys, &gen, gen.settings.min_y, 80, |_, y, _| {
            if y <= 30 {
                block_state("deepslate")
            } else if y <= 60 {
                air()
            } else {
                stone()
            }
        });
        (arcs, keys)
    };
    let (arcs, keys) = build();
    assert!(run_configured(
        &gen,
        &arcs,
        keys,
        "minecraft:sculk_patch_deep_dark",
        19,
        super::feature::Pos::new(8, 31, 8),
    ));
    let sculk = count_all(&arcs, "sculk");
    let veins = count_all(&arcs, "sculk_vein");
    let catalysts = count_all(&arcs, "sculk_catalyst");
    println!("[FEATURE] sculk_patch : {sculk} sculk, {veins} veines, {catalysts} catalyseurs");
    assert!(sculk > 0, "sculk posé");

    let first = snapshot(&arcs);
    let (arcs2, keys2) = build();
    run_configured(
        &gen,
        &arcs2,
        keys2,
        "minecraft:sculk_patch_deep_dark",
        19,
        super::feature::Pos::new(8, 31, 8),
    );
    assert_eq!(first, snapshot(&arcs2), "sculk patch déterministe");
}

/// `IcebergFeature` : glace compactée/bleue au niveau de la mer.
#[test]
fn iceberg_places_ice_and_snow() {
    let gen = generator(42);
    let sea_level = gen.gen_settings.sea_level;
    let (arcs, keys) = synthetic_chunks();
    fill_world(&arcs, keys, &gen, gen.settings.min_y, 100, |_, y, _| {
        if y <= sea_level + 20 {
            block_state("water")
        } else {
            air()
        }
    });
    assert!(run_configured(
        &gen,
        &arcs,
        keys,
        "minecraft:iceberg_packed",
        23,
        super::feature::Pos::new(8, sea_level, 8),
    ));
    let packed = count_all(&arcs, "packed_ice");
    let snow = count_all(&arcs, "snow_block");
    let blue = count_all(&arcs, "blue_ice");
    println!("[FEATURE] iceberg : {packed} packed_ice, {snow} snow_block, {blue} blue_ice");
    assert!(packed > 0, "iceberg de glace compactée");
}

/// `CoralTree/Claw/MushroomFeature` (sélecteur de `warm_ocean_vegetation`).
#[test]
fn warm_ocean_corals_place_coral_blocks() {
    let gen = generator(42);
    let (arcs, keys) = synthetic_chunks();
    fill_world(&arcs, keys, &gen, gen.settings.min_y, 100, |_, y, _| {
        if y >= 30 && y <= 80 {
            block_state("water")
        } else {
            air()
        }
    });
    assert!(run_configured(
        &gen,
        &arcs,
        keys,
        "minecraft:warm_ocean_vegetation",
        29,
        super::feature::Pos::new(8, 40, 8),
    ));
    let corals: usize = [
        "tube_coral_block",
        "brain_coral_block",
        "bubble_coral_block",
        "fire_coral_block",
        "horn_coral_block",
    ]
    .iter()
    .map(|name| count_all(&arcs, name))
    .sum();
    let corals_plants: usize = ["tube_coral", "brain_coral", "bubble_coral", "fire_coral", "horn_coral"]
        .iter()
        .map(|name| count_all(&arcs, name))
        .sum();
    println!("[FEATURE] coraux : {corals} blocs, {corals_plants} plantes");
    assert!(corals > 0, "bloc de corail vivant");
}

/// `RootSystemFeature` : arbre d'azalée + racines.
#[test]
fn root_system_grows_azalea_tree() {
    let gen = generator(42);
    let (arcs, keys) = synthetic_chunks();
    let dirt = block_state("dirt");
    fill_world(&arcs, keys, &gen, gen.settings.min_y, 100, |_, y, _| {
        if y == 31 {
            dirt
        } else {
            air()
        }
    });
    assert!(run_configured(
        &gen,
        &arcs,
        keys,
        "minecraft:rooted_azalea_tree",
        31,
        super::feature::Pos::new(8, 25, 8),
    ));
    let logs = count_all(&arcs, "oak_log");
    let leaves = count_all(&arcs, "azalea_leaves") + count_all(&arcs, "flowering_azalea_leaves");
    let roots = count_all(&arcs, "rooted_dirt");
    println!("[FEATURE] root_system : {logs} troncs, {leaves} feuilles, {roots} rooted_dirt");
    assert!(logs > 0 && leaves > 0, "arbre d'azalée généré");
}

/// `noise_threshold_provider` : les fleurs de `flower_plain` ne sont plus
/// ignorées (le registre les parsait auparavant en `Unsupported`).
#[test]
fn flower_noise_threshold_provider_places_flowers() {
    let gen = generator(42);
    let (arcs, keys) = synthetic_chunks();
    let grass = block_state("grass_block");
    let dirt = block_state("dirt");
    fill_world(&arcs, keys, &gen, gen.settings.min_y, 100, |_, y, _| {
        if y <= 28 {
            dirt
        } else if y == 29 {
            grass
        } else {
            air()
        }
    });
    assert!(run_configured(
        &gen,
        &arcs,
        keys,
        "minecraft:flower_plain",
        37,
        super::feature::Pos::new(8, 31, 8),
    ));
    let flowers: usize = [
        "dandelion",
        "poppy",
        "azure_bluet",
        "oxeye_daisy",
        "cornflower",
        "orange_tulip",
        "red_tulip",
        "pink_tulip",
        "white_tulip",
    ]
    .iter()
    .map(|name| count_all(&arcs, name))
    .sum();
    println!("[FEATURE] flower_plain : {flowers} fleurs");
    assert!(flowers > 0, "fleurs posées via noise_threshold_provider");
}

/// doit placer le blob `ore_tuff` de Java. La cellule `(0, 48, 5)` (y local ;
/// y monde = -16) est `tuff` dans le chunk Java de référence
/// (`test_worlds/Minecraft_Rust`, graine `2283676330622849061`) et provient du
/// blob d'`ore_tuff` (composante y 46..53), pas des filons de fer.
///
/// Défaut corrigé : `place_with_biome_check` collectait **toutes** les
/// positions des modifiers avant de poser la feature ; Java (`PlacedFeature`
/// + `Stream.forEach`) pose chaque position dès qu'elle est produite, donc le
/// RNG consommé par `OreFeature` décale les positions suivantes (`count > 1`).
#[test]
fn ore_tuff_matches_java_chunk_0_0() {
    use cgmath::Point3;
    let seed = 2_283_676_330_622_849_061i64;
    let mut world = World::with_seed_i64(seed);
    world.render_distance = 2;
    world.update_around_player(Point3::new(0.5, 100.0, 0.5));
    let chunk = world.get_chunk(0, 0).unwrap();
    let chunk = chunk.lock().unwrap();
    let tuff = crate::minecraft_data::id_by_name("tuff").unwrap();
    let state = chunk.get_state(0, 48, 5);
    assert_eq!(
        block_of_state(state),
        tuff,
        "(0,48,5) doit être tuff (blob ore_tuff de Java), état={}",
        crate::minecraft_data::block_name(block_of_state(state))
    );
}

/// Construit un monde synthétique de pierre jusqu'à `y = 80` (air au-dessus)
/// et pose la feature `name` à `origin` : renvoie les 9 chunks et le résultat.
fn run_fossil(
    name: &str,
    seed: i64,
    origin: super::feature::Pos,
) -> (Vec<Arc<Mutex<Chunk>>>, bool) {
    let gen = generator(42);
    let (arcs, keys) = synthetic_chunks();
    fill_world(&arcs, keys, &gen, gen.settings.min_y, 100, |_, y, _| {
        if y < 80 {
            stone()
        } else {
            air()
        }
    });
    let placed = run_configured(&gen, &arcs, keys, name, seed, origin);
    (arcs, placed)
}

/// **Fossile de charbon** (`fossil_coal`) : le template de base pose des
/// `bone_block`, l'overlay `fossil_coal` ajoute du `coal_ore`, et la pose est
/// déterministe (même graine → même chunk).
#[test]
fn fossil_coal_places_bone_and_coal_deterministically() {
    let origin = super::feature::Pos::new(5, 45, 3);
    let (arcs, placed) = run_fossil("minecraft:fossil_coal", 7, origin);
    assert!(placed, "fossil_coal posé");
    let bones = count_all(&arcs, "bone_block");
    let coal = count_all(&arcs, "coal_ore");
    println!("[FEATURE] fossil_coal : {bones} bone_block, {coal} coal_ore");
    assert!(bones > 0, "le squelette pose des bone_block ({bones})");
    assert!(coal > 0, "l'overlay fossil_coal pose du coal_ore ({coal})");

    let (arcs2, placed2) = run_fossil("minecraft:fossil_coal", 7, origin);
    assert!(placed2);
    assert_eq!(snapshot(&arcs), snapshot(&arcs2), "pose déterministe");
}

/// **Fossile de diamants** (`fossil_diamonds`) : la règle du processeur
/// remplace le `coal_ore` de l'overlay par du `deepslate_diamond_ore`.
#[test]
fn fossil_diamonds_replaces_coal_with_diamond_ore() {
    let origin = super::feature::Pos::new(5, 45, 3);
    let (arcs, placed) = run_fossil("minecraft:fossil_diamonds", 7, origin);
    assert!(placed, "fossil_diamonds posé");
    let bones = count_all(&arcs, "bone_block");
    let diamonds = count_all(&arcs, "deepslate_diamond_ore");
    println!("[FEATURE] fossil_diamonds : {bones} bone_block, {diamonds} diamant");
    assert!(bones > 0, "le squelette pose des bone_block ({bones})");
    assert!(
        diamonds > 0,
        "l'overlay fossil_diamonds pose du deepslate_diamond_ore ({diamonds})"
    );
}

/// `BonusChestFeature` (`bonus_chest`) : coffre au premier emplacement
/// `MOTION_BLOCKING_NO_LEAVES` disponible, table `chests/spawn_bonus_chest`
/// mise en attente (et `nextLong` consommé), 4 torches posées autour sur sol
/// plein.
#[test]
fn bonus_chest_places_chest_loot_table_and_torches() {
    use crate::world::block_entity;
    let _guard = block_entity::test_lock();
    let gen = generator(42);
    let (arcs, keys) = synthetic_chunks();
    fill_world(&arcs, keys, &gen, gen.settings.min_y, 100, |_, y, _| {
        if y < 80 {
            stone()
        } else {
            air()
        }
    });
    let mask = CarvingMask::new(gen.settings.min_y, gen.settings.height);
    let placed = {
        let guards: Vec<_> = arcs.iter().map(|arc| arc.lock().unwrap()).collect();
        let mut region = WorldGenRegion::new(guards, keys, (0, 0), &gen, &mask);
        let mut rng = Rng::worldgen_seed(1234);
        feature::place_feature(
            &feature::ConfiguredFeature::BonusChest,
            &mut region,
            &mut rng,
            super::feature::Pos::new(5, 70, 5),
        )
    };
    assert!(placed, "bonus_chest posé");
    let chest_id = crate::minecraft_data::id_by_name("chest").unwrap();
    let mut chest_pos = None;
    for (i, arc) in arcs.iter().enumerate() {
        let chunk = arc.lock().unwrap();
        let (cx, cz) = keys[i];
        for x in 0..CHUNK_SIZE_X {
            for z in 0..CHUNK_SIZE_Z {
                if chunk.get_block(x, (80 - gen.settings.min_y) as usize, z) == chest_id {
                    chest_pos = Some((cx * 16 + x as i32, 80, cz * 16 + z as i32));
                }
            }
        }
    }
    let pos = chest_pos.expect("coffre du bonus chest");
    let expected =
        crate::minecraft_data::loot::index_of("chests/spawn_bonus_chest").expect("table");
    assert_eq!(block_entity::pending_chest_loot(pos), Some(expected));
    assert_eq!(count_all(&arcs, "torch"), 4, "4 torches autour du coffre");
    assert_eq!(block_entity::pending_chest_loot(pos), Some(expected));
    let _ = block_entity::take_pending_chest_loot(pos);
}

/// `VoidStartPlatformFeature` (`void_start_platform`) : plateforme Tchebychev
/// de rayon 16 autour de `(8, origin.y + 3, 8)` (cobblestone au centre, stone
/// ailleurs), écrite pour la part du chunk de l'origine ; aucun effet hors de
/// `[-1,1]` en chunks.
#[test]
fn void_start_platform_builds_platform_only_near_origin_chunk() {
    let gen = generator(42);
    let min_y = gen.settings.min_y;
    let feature = feature::ConfiguredFeature::VoidStartPlatform;
    let run = |origin: super::feature::Pos, arcs: &[Arc<Mutex<Chunk>>], keys: [(i32, i32); 9]| {
        let mask = CarvingMask::new(min_y, gen.settings.height);
        let guards: Vec<_> = arcs.iter().map(|arc| arc.lock().unwrap()).collect();
        let mut region = WorldGenRegion::new(guards, keys, (0, 0), &gen, &mask);
        let mut rng = Rng::worldgen_seed(1);
        feature::place_feature(&feature, &mut region, &mut rng, origin)
    };
    let ly = (13 - min_y) as usize;

    // Chunk d'origine (0,0) : tout le chunk est dans le rayon 16 autour de
    // (8,8) ; centre en cobblestone, reste en stone.
    let (arcs, keys) = synthetic_chunks();
    assert!(run(super::feature::Pos::new(8, 10, 8), &arcs, keys));
    {
        let chunk = arcs[4].lock().unwrap();
        assert_eq!(keys[4], (0, 0));
        let cobble = block_of_state(chunk.get_state(8, ly, 8));
        let stone = block_of_state(chunk.get_state(8, ly, 9));
        let corner = block_of_state(chunk.get_state(0, ly, 0));
        assert_eq!(crate::minecraft_data::block_name(cobble), "cobblestone");
        assert_eq!(crate::minecraft_data::block_name(stone), "stone");
        assert_eq!(crate::minecraft_data::block_name(corner), "stone");
    }

    // Chunk (1,0) : seule la part x ∈ [16, 24] (distance ≤ 16 de x=8) est
    // posée ; x = 25 reste vide.
    let (arcs, keys) = synthetic_chunks();
    assert!(run(super::feature::Pos::new(20, 10, 8), &arcs, keys));
    {
        let chunk0 = arcs[5].lock().unwrap();
        assert_eq!(keys[5], (1, 0));
        assert_eq!(
            crate::minecraft_data::block_name(block_of_state(chunk0.get_state(0, ly, 0))),
            "stone",
            "x=16 dans le rayon"
        );
        assert_eq!(
            crate::minecraft_data::block_name(block_of_state(chunk0.get_state(8, ly, 8))),
            "stone",
            "x=24 dans le rayon"
        );
        assert_eq!(
            crate::minecraft_data::block_name(block_of_state(chunk0.get_state(9, ly, 8))),
            "air",
            "x=25 hors rayon"
        );
    }

    // Chunk (2,0) : hors du carré [-1,1], aucun bloc posé (renvoie `true`).
    let (arcs, keys) = synthetic_chunks();
    assert!(run(super::feature::Pos::new(40, 10, 8), &arcs, keys));
    let chunk0 = arcs[4].lock().unwrap();
    assert_eq!(
        block_of_state(chunk0.get_state(8, ly, 8)),
        0,
        "aucun bloc hors rayon (air = 0)"
    );
}


/// Construit neuf chunks avec un sol plat : pierre sous `top`, `top_state` à
/// `y = 63` (ou la fonction `surface`), air au-dessus.
fn flat_region(
    gen: &super::chunk_gen::OverworldGenerator,
    surface: impl Fn(i32, i32) -> u16,
) -> (Vec<Arc<Mutex<Chunk>>>, [(i32, i32); 9]) {
    let (arcs, keys) = synthetic_chunks();
    fill_world(&arcs, keys, gen, gen.settings.min_y, 100, |wx, y, wz| {
        if y < 63 {
            stone()
        } else if y == 63 {
            surface(wx, wz)
        } else {
            air()
        }
    });
    (arcs, keys)
}

/// **Nénuphars** (`patch_waterlily`) : `WaterlilyBlock.mayPlaceOn` exige de
/// l'eau (ou de la glace) sous le bloc. Sans cette règle `can_survive`
/// retombait sur `true` et `random_patch` (qui ne filtre que `air`) posait des
/// nénuphars sur toute la terre ferme autour des lacs/marais.
#[test]
fn patch_waterlily_ne_pose_que_sur_l_eau() {
    let gen = generator(42);
    let grass = block_state("grass_block");
    let water = block_state("water");

    // Tout en terre ferme : aucun nénuphar ne doit être posé.
    let (arcs, keys) = flat_region(&gen, |_, _| grass);
    assert!(
        !run_configured(
            &gen,
            &arcs,
            keys,
            "minecraft:patch_waterlily",
            7,
            super::feature::Pos::new(8, 64, 8),
        ),
        "aucun nénuphar sur la terre ferme"
    );
    assert_eq!(count_all(&arcs, "lily_pad"), 0, "zéro nénuphar sur terre");

    // Étang central (x,z ∈ 2..14 à y=63) entouré de terre : les nénuphars
    // posés doivent tous surplomber de l'eau.
    let pond = |wx: i32, wz: i32| -> u16 {
        let lx = wx.rem_euclid(16);
        let lz = wz.rem_euclid(16);
        if (2..14).contains(&lx) && (2..14).contains(&lz) {
            water
        } else {
            grass
        }
    };
    let mut total = 0usize;
    for seed in 0..12i64 {
        let (arcs, keys) = flat_region(&gen, pond);
        run_configured(
            &gen,
            &arcs,
            keys,
            "minecraft:patch_waterlily",
            seed,
            super::feature::Pos::new(8, 64, 8),
        );
        for (i, arc) in arcs.iter().enumerate() {
            let chunk = arc.lock().unwrap();
            let (cx, cz) = keys[i];
            let id = crate::minecraft_data::id_by_name("lily_pad").unwrap();
            for x in 0..CHUNK_SIZE_X {
                for z in 0..CHUNK_SIZE_Z {
                    for y in 0..CHUNK_SIZE_Y {
                        if block_of_state(chunk.get_state(x, y, z)) == id {
                            total += 1;
                            let below = if y > 0 {
                                chunk.get_state(x, y - 1, z)
                            } else {
                                0
                            };
                            assert_eq!(
                                block_of_state(below),
                                crate::world::chunk::BLOCK_WATER,
                                "nénuphar sans eau dessous ({cx},{cz}) local ({x},{y},{z})"
                            );
                        }
                    }
                }
            }
        }
    }
    assert!(total > 0, "des nénuphars dans l'étang");
}

/// **Buissons morts** (`patch_dead_bush`) : `DeadBushBlock.mayPlaceOn`
/// (`#dead_bush_may_place_on`) refuse la pierre ; le sable l'accepte.
#[test]
fn patch_dead_bush_respecte_son_sol() {
    let gen = generator(42);
    let sand = block_state("sand");
    let (arcs, keys) = flat_region(&gen, |_, _| stone());
    assert!(!run_configured(
        &gen,
        &arcs,
        keys,
        "minecraft:patch_dead_bush",
        7,
        super::feature::Pos::new(8, 64, 8),
    ));
    assert_eq!(count_all(&arcs, "dead_bush"), 0, "pas de buisson mort sur pierre");

    let mut placed = 0usize;
    for seed in 0..16i64 {
        let (arcs, keys) = flat_region(&gen, |_, _| sand);
        if run_configured(
            &gen,
            &arcs,
            keys,
            "minecraft:patch_dead_bush",
            seed,
            super::feature::Pos::new(8, 64, 8),
        ) {
            placed += count_all(&arcs, "dead_bush");
        }
    }
    assert!(placed > 0, "des buissons morts sur le sable");
}

/// **Herbes courtes et hautes** : les features ne se superposent jamais sur
/// un même bloc. `SimpleBlockFeature` pour `tall_grass` refuse quand le bloc
/// au-dessus est occupé, et un filtre `matching_blocks=air` empêche une
/// seconde plante d'écraser l'existante. Vérifie aussi que des patchs réels
/// `patch_grass` + `patch_tall_grass` produisent des paires bas/haut valides
/// sans moitié orpheline.
#[test]
fn herbes_courtes_et_hautes_sans_superposition() {
    use super::block_predicate::BlockPredicate;
    use super::feature::{
        place_inline, BlockStateProvider, ConfiguredFeature, InlineFeature, PlacementModifier,
        SimpleBlockConfig,
    };
    use std::rc::Rc;
    let gen = generator(42);
    let grass = block_state("grass_block");
    let short_grass = block_state("grass");
    let tall = crate::minecraft_data::id_by_name("tall_grass").expect("tall_grass");
    let tall_lower = crate::world::block::state_with(tall, &[("half", "lower")]).unwrap();
    let tall_upper = crate::world::block::state_with(tall, &[("half", "upper")]).unwrap();
    let air_id = crate::minecraft_data::id_by_name("air").unwrap();

    let feature_with_air_predicate = |state: u16| -> InlineFeature {
        InlineFeature {
            feature: Rc::new(ConfiguredFeature::SimpleBlock(SimpleBlockConfig {
                to_place: BlockStateProvider::Simple(state),
            })),
            placement: vec![PlacementModifier::BlockPredicateFilter(
                BlockPredicate::MatchingBlocks {
                    offset: [0, 0, 0],
                    blocks: vec![air_id],
                },
            )],
        }
    };
    let place = |arcs: &[Arc<Mutex<Chunk>>],
                 keys: [(i32, i32); 9],
                 inline: &InlineFeature,
                 pos: super::feature::Pos|
     -> bool {
        let mask = CarvingMask::new(gen.settings.min_y, gen.settings.height);
        let guards: Vec<_> = arcs.iter().map(|arc| arc.lock().unwrap()).collect();
        let mut region = WorldGenRegion::new(guards, keys, (0, 0), &gen, &mask);
        let mut rng = Rng::worldgen_seed(123);
        place_inline(&mut region, &mut rng, pos, inline)
    };

    let short_inline = feature_with_air_predicate(short_grass);
    let tall_inline = feature_with_air_predicate(tall_lower);
    let min_y = gen.settings.min_y;
    let ly64 = (64 - min_y) as usize;
    let ly65 = (65 - min_y) as usize;

    // 1) Bloc déjà occupé par de l'herbe courte : la grande herbe est refusée.
    let (arcs, keys) = flat_region(&gen, |_, _| grass);
    arcs[4].lock().unwrap().set_state(8, ly64, 8, short_grass);
    assert!(!place(&arcs, keys, &tall_inline, super::feature::Pos::new(8, 64, 8)));
    {
        let c = arcs[4].lock().unwrap();
        assert_eq!(c.get_state(8, ly64, 8), short_grass, "herbe courte conservée");
        assert_eq!(c.get_state(8, ly65, 8), 0, "aucune moitié haute orpheline");
    }

    // 2) Bloc au-dessus occupé par de l'herbe courte : la grande herbe est
    //    refusée et n'écrase pas l'herbe courte (DoublePlantBlock).
    let (arcs, keys) = flat_region(&gen, |_, _| grass);
    arcs[4].lock().unwrap().set_state(8, ly65, 8, short_grass);
    assert!(!place(&arcs, keys, &tall_inline, super::feature::Pos::new(8, 64, 8)));
    {
        let c = arcs[4].lock().unwrap();
        assert_eq!(c.get_state(8, ly64, 8), 0, "pas de moitié basse posée");
        assert_eq!(c.get_state(8, ly65, 8), short_grass, "herbe courte intacte");
    }

    // 3) Pose normale : bas + haut corrects, puis herbe courte refusée sur les
    //    deux cellules.
    let (arcs, keys) = flat_region(&gen, |_, _| grass);
    assert!(place(&arcs, keys, &tall_inline, super::feature::Pos::new(8, 64, 8)));
    {
        let c = arcs[4].lock().unwrap();
        assert_eq!(c.get_state(8, ly64, 8), tall_lower, "moitié basse");
        assert_eq!(c.get_state(8, ly65, 8), tall_upper, "moitié haute");
    }
    assert!(!place(&arcs, keys, &short_inline, super::feature::Pos::new(8, 64, 8)));
    assert!(!place(&arcs, keys, &short_inline, super::feature::Pos::new(8, 65, 8)));
    {
        let c = arcs[4].lock().unwrap();
        assert_eq!(c.get_state(8, ly64, 8), tall_lower, "grande herbe intacte (bas)");
        assert_eq!(c.get_state(8, ly65, 8), tall_upper, "grande herbe intacte (haut)");
    }

    // 4) Patchs réels enchaînés sur un sol plat : toutes les grandes herbes
    //    forment des paires bas/haut complètes, sans chevauchement.
    for seed in 0..8i64 {
        let (arcs, keys) = flat_region(&gen, |_, _| grass);
        run_configured(
            &gen,
            &arcs,
            keys,
            "minecraft:patch_grass",
            seed,
            super::feature::Pos::new(8, 64, 8),
        );
        run_configured(
            &gen,
            &arcs,
            keys,
            "minecraft:patch_tall_grass",
            seed + 100,
            super::feature::Pos::new(8, 64, 8),
        );
        let mut halves = 0usize;
        for arc in &arcs {
            let c = arc.lock().unwrap();
            for x in 0..CHUNK_SIZE_X {
                for z in 0..CHUNK_SIZE_Z {
                    for y in 0..CHUNK_SIZE_Y {
                        let st = c.get_state(x, y, z);
                        if block_of_state(st) != tall {
                            continue;
                        }
                        let props = crate::world::block::state_properties(st);
                        let half = props
                            .iter()
                            .find(|(k, _)| k == "half")
                            .map(|(_, v)| v.as_str())
                            .unwrap_or("");
                        if half == "lower" {
                            halves += 1;
                            assert!(y + 1 < CHUNK_SIZE_Y);
                            assert_eq!(
                                c.get_state(x, y + 1, z),
                                tall_upper,
                                "tall_grass bas sans moitié haute"
                            );
                        } else {
                            assert!(y > 0);
                            assert_eq!(
                                c.get_state(x, y - 1, z),
                                tall_lower,
                                "tall_grass haut sans moitié basse"
                            );
                        }
                    }
                }
            }
        }
        assert!(halves > 0, "graine {seed} : des grandes herbes générées");
    }
}
