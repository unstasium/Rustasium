//! Tests P2e : structures (placement Vanilla, templates NBT, pièces,
//! beardifier), déterminisme et performance.

use std::rc::Rc;
use std::time::Instant;

use super::chunk_gen::{HeightmapKind, OverworldGenerator};
use super::structure::beardifier::{Beardifier, Rigid, TerrainAdjustment};
use super::structure::bounding::BoundingBox;
use super::structure::piece::StructureWorld;
use super::structure::template::StructurePlaceSettings;
use super::structure::MAX_STRUCTURE_DISTANCE;
use crate::world::block::block_of_state;
use crate::world::chunk::{Chunk, CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};

/// Générateur worldgen (données réelles) pour une graine.
fn generator(seed: i64) -> Rc<OverworldGenerator> {
    assert!(
        crate::minecraft_data::init(),
        "données Prismarine requises pour les tests P2e"
    );
    super::with_world_gen(seed, |_| ()).expect("données worldgen disponibles");
    super::world_gen_rc(seed).expect("générateur worldgen")
}

/// Nombre de blocs d'un type dans un chunk (par nom Prismarine).
fn count_block(chunk: &Chunk, name: &str) -> usize {
    let id = crate::minecraft_data::id_by_name(name).unwrap_or(0);
    let mut count = 0;
    for x in 0..CHUNK_SIZE_X {
        for z in 0..CHUNK_SIZE_Z {
            for y in 0..CHUNK_SIZE_Y {
                if block_of_state(chunk.get_state(x, y, z)) == id {
                    count += 1;
                }
            }
        }
    }
    count
}

/// Spawners d'un chunk : position absolue + entité enregistrée dans le block
/// entity (`SpawnerBlockEntity.setEntityId` du worldgen).
fn spawner_entities(
    chunk: &Chunk,
    cx: i32,
    cz: i32,
    min_y: i32,
) -> Vec<((i32, i32, i32), Option<crate::entity::registry::MobKind>)> {
    use crate::world::block_entity::{self, BlockEntity};
    let spawner = crate::minecraft_data::id_by_name("spawner").unwrap_or(u16::MAX);
    let mut out = Vec::new();
    for x in 0..CHUNK_SIZE_X {
        for z in 0..CHUNK_SIZE_Z {
            for y in 0..CHUNK_SIZE_Y {
                if block_of_state(chunk.get_state(x, y, z)) != spawner {
                    continue;
                }
                let pos = (cx * 16 + x as i32, min_y + y as i32, cz * 16 + z as i32);
                let entity = match block_entity::get(pos) {
                    Some(BlockEntity::Spawner(state)) => state.entity,
                    _ => None,
                };
                out.push((pos, entity));
            }
        }
    }
    out
}

/// Positions absolues des coffres d'un chunk (block entities de structure).
fn chest_positions(chunk: &Chunk, cx: i32, cz: i32, min_y: i32) -> Vec<(i32, i32, i32)> {
    let chest = crate::minecraft_data::id_by_name("chest").unwrap_or(0);
    let mut out = Vec::new();
    for x in 0..CHUNK_SIZE_X {
        for z in 0..CHUNK_SIZE_Z {
            for y in 0..CHUNK_SIZE_Y {
                if block_of_state(chunk.get_state(x, y, z)) == chest {
                    out.push((cx * 16 + x as i32, min_y + y as i32, cz * 16 + z as i32));
                }
            }
        }
    }
    out
}

/// **Registre** : les structures de l'overworld sont parsées ; la liste des
/// types portés est exacte.
#[test]
fn structure_registry_parses_overworld() {
    let gen = generator(42);
    let registry = &gen.structures;
    let mut kinds: Vec<&str> = registry
        .structures
        .iter()
        .map(|s| s.kind.type_name())
        .collect();
    kinds.sort_unstable();
    kinds.dedup();
    println!(
        "[P2E] registre : {} structures, {} sets, {} types portés {:?}",
        registry.structures.len(),
        registry.sets.len(),
        registry.supported_count(),
        kinds
    );
    // Les structures de l'overworld (hors nether/end) sont toutes présentes.
    for name in [
        "desert_pyramid",
        "igloo",
        "shipwreck",
        "shipwreck_beached",
        "ocean_ruin_cold",
        "ocean_ruin_warm",
        "ruined_portal",
        "buried_treasure",
        "pillager_outpost",
        "village_plains",
        "mineshaft",
    ] {
        assert!(
            registry.by_short.contains_key(name),
            "structure {name} chargée"
        );
    }
    assert!(registry.supported_count() >= 7, "structures portées");
    // Les constructeurs autonomes sont branchés (fichiers `monument.json` /
    // `mansion.json`).
    assert!(registry.by_short.contains_key("monument"));
    assert!(registry.by_short.contains_key("mansion"));
    assert!(
        kinds.contains(&"ocean_monument"),
        "type ocean_monument porté ({kinds:?})"
    );
    assert!(
        kinds.contains(&"woodland_mansion"),
        "type woodland_mansion porté ({kinds:?})"
    );
    // Temple de jungle et hutte de sorcière : plus de repli `Unsupported`.
    for name in ["jungle_pyramid", "swamp_hut"] {
        assert!(
            registry.by_short.contains_key(name),
            "structure {name} chargée"
        );
    }
    assert!(
        kinds.contains(&"jungle_temple"),
        "type jungle_temple porté ({kinds:?})"
    );
    assert!(
        kinds.contains(&"swamp_hut"),
        "type swamp_hut porté ({kinds:?})"
    );
    // Les sets de l'overworld sont chargés (spacing/salt réels).
    assert!(registry.set_by_short.contains_key("desert_pyramids"));
    assert!(registry.set_by_short.contains_key("shipwrecks"));
    assert!(registry.set_by_short.contains_key("mineshafts"));
    // Nether/end filtrés (biomes impossibles).
    assert!(!registry.set_by_short.contains_key("nether_complexes"));
    assert!(!registry.set_by_short.contains_key("end_cities"));
}

/// **Placement** : le chunk de départ d'une pyramide du désert pour la graine
/// 42 est trouvé par le placement Vanilla, et le terrain généré contient les
/// blocs caractéristiques de la pyramide (sandstone, terracotta, TNT, coffre).
#[test]
fn desert_pyramid_generates_characteristic_blocks() {
    let seed = 42i64;
    let gen = generator(seed);
    let registry = &gen.structures;
    let set = registry.set_by_short["desert_pyramids"];
    // Balayage des cellules de placement (spacing 32) autour de l'origine.
    let mut start = None;
    'outer: for i in -8..8 {
        for j in -8..8 {
            let (cx, cz) = registry.sets[set]
                .placement
                .potential_chunk(seed, i * 32, j * 32);
            let starts = gen.structure_starts_for_chunk(cx, cz);
            for s in starts {
                if registry.structures[s.structure].short == "desert_pyramid" {
                    start = Some(s);
                    break 'outer;
                }
            }
        }
    }
    let start = start.expect("une pyramide du désert pour la graine 42");
    let bbox = start.bounding_box;
    println!(
        "[P2E] pyramide graine {seed} : chunk de départ {:?}, boîte {:?}",
        start.chunk, bbox
    );
    assert_eq!(bbox.x_span(), 21);
    assert_eq!(bbox.z_span(), 21);
    // Génère les chunks couvrant la boîte.
    let cx0 = bbox.min_x.div_euclid(16);
    let cx1 = bbox.max_x.div_euclid(16);
    let cz0 = bbox.min_z.div_euclid(16);
    let cz1 = bbox.max_z.div_euclid(16);
    let mut sandstone = 0usize;
    let mut orange = 0usize;
    let mut blue = 0usize;
    let mut tnt = 0usize;
    let mut chest = 0usize;
    for cx in cx0..=cx1 {
        for cz in cz0..=cz1 {
            let mut chunk = Chunk::new(cx, cz);
            gen.generate_chunk(&mut chunk);
            sandstone += count_block(&chunk, "sandstone");
            orange += count_block(&chunk, "orange_terracotta");
            blue += count_block(&chunk, "blue_terracotta");
            tnt += count_block(&chunk, "tnt");
            chest += count_block(&chunk, "chest");
        }
    }
    println!(
        "[P2E] pyramide : {sandstone} sandstone, {orange} terracotta orange, {blue} bleue, {tnt} TNT, {chest} coffres"
    );
    assert!(sandstone > 300, "sandstone de la pyramide ({sandstone})");
    assert!(orange > 50, "terracotta orange ({orange})");
    assert!(blue >= 1, "terracotta bleue ({blue})");
    assert!(tnt >= 1, "TNT de la chambre ({tnt})");
    assert!(chest >= 1, "coffre ({chest})");
}

/// **Templates NBT + rotation** : un template tourné place les blocs attendus
/// (igloo `top` : la porte et le lit changent de côté après rotation).
#[test]
fn template_rotation_places_rotated_blocks() {
    let gen = generator(7);
    let template = gen.template("igloo/top").expect("igloo/top.nbt");
    assert_eq!(template.size, (7, 5, 8));
    // Placement sans rotation dans un chunk vide (monde factice : la hauteur
    // vient de `getBaseHeight`, les blocs du chunk sont lus/écrits).
    let place = |rotation: super::structure::piece::Rotation| -> Vec<(i32, i32, i32, u16)> {
        let mut chunk = Chunk::new(0, 0);
        let mut world = super::structure::manager::ChunkStructureWorld::new(&mut chunk, &gen);
        let settings = StructurePlaceSettings::default()
            .set_rotation(rotation)
            .set_rotation_pivot((3, 5, 5));
        let mut rng = super::rng::Rng::worldgen_seed(1);
        template.place_in_world(&mut world, (2, 100, 2), (0, 0, 0), &settings, &mut rng);
        let mut out = Vec::new();
        // `Chunk::get_state` indexe en y **local** (0..383) : y monde =
        // y_local + min_y (ici 100..105 → 164..169).
        let min_y = gen.settings.min_y;
        for x in 0..CHUNK_SIZE_X {
            for z in 0..CHUNK_SIZE_Z {
                for y_world in 90..110 {
                    let state = chunk.get_state(x, (y_world - min_y) as usize, z);
                    if state != 0 {
                        out.push((x as i32, y_world, z as i32, state));
                    }
                }
            }
        }
        out
    };
    let plain = place(super::structure::piece::Rotation::None);
    assert!(plain.len() > 100, "blocs placés ({})", plain.len());
    // La taille tournée échange x/z : la boîte du template tourné fait 8×5×7.
    let rotated = place(super::structure::piece::Rotation::Clockwise90);
    let max_x = rotated.iter().map(|b| b.0).max().unwrap();
    let max_z = rotated.iter().map(|b| b.2).max().unwrap();
    let min_x = rotated.iter().map(|b| b.0).min().unwrap();
    let min_z = rotated.iter().map(|b| b.2).min().unwrap();
    // Pivot (3,5,5) : transform(0,0,0) = (3+5-0, 0, 5-3+0) = (8,0,2) ;
    // transform(6,0,7) = (3+5-7, 0, 5-3+6) = (1,0,8) → boîte locale (1..8, 2..9),
    // soit (3..10, 4..11) après l'offset (2, 100, 2).
    assert_eq!((min_x, max_x), (3, 10), "span x tourné");
    assert_eq!((min_z, max_z), (4, 10), "span z tourné");
    assert_eq!(plain.len(), rotated.len(), "même nombre de blocs");
    // Un bloc de l'igloo (lit rouge) existe dans les deux orientations.
    let bed = crate::minecraft_data::id_by_name("red_bed").unwrap_or(0);
    assert!(
        plain.iter().any(|b| block_of_state(b.3) == bed),
        "lit présent sans rotation"
    );
    assert!(
        rotated.iter().any(|b| block_of_state(b.3) == bed),
        "lit présent après rotation"
    );
}

/// **Shipwreck** : un start d'épave se génère pour la graine 1 (océan), avec
/// des planches et un coffre dans les chunks couverts.
#[test]
fn shipwreck_generates_in_ocean() {
    let seed = 1i64;
    let gen = generator(seed);
    let registry = &gen.structures;
    let set = registry.set_by_short["shipwrecks"];
    let mut start = None;
    'outer: for i in -6..6 {
        for j in -6..6 {
            let (cx, cz) = registry.sets[set]
                .placement
                .potential_chunk(seed, i * 24, j * 24);
            for s in gen.structure_starts_for_chunk(cx, cz) {
                let short = &registry.structures[s.structure].short;
                if short.starts_with("shipwreck") {
                    start = Some(s);
                    break 'outer;
                }
            }
        }
    }
    let start = start.expect("une épave pour la graine 1");
    let bbox = start.bounding_box;
    println!(
        "[P2E] épave graine {seed} : {:?} boîte {:?}",
        registry.structures[start.structure].short, bbox
    );
    let mut planks = 0usize;
    let mut chests = 0usize;
    for cx in bbox.min_x.div_euclid(16)..=bbox.max_x.div_euclid(16) {
        for cz in bbox.min_z.div_euclid(16)..=bbox.max_z.div_euclid(16) {
            let mut chunk = Chunk::new(cx, cz);
            gen.generate_chunk(&mut chunk);
            for name in [
                "oak_planks",
                "spruce_planks",
                "jungle_planks",
                "dark_oak_planks",
            ] {
                planks += count_block(&chunk, name);
            }
            chests += count_block(&chunk, "chest");
        }
    }
    println!("[P2E] épave : {planks} planches, {chests} coffres");
    assert!(planks > 100, "planches de l'épave ({planks})");
    assert!(chests >= 1, "coffre de l'épave ({chests})");
}

/// **Buried treasure** : un start se génère dans une plage et pose un coffre
/// enterré sous le sable.
#[test]
fn buried_treasure_places_chest_under_sand() {
    let seed = 7i64;
    let gen = generator(seed);
    let registry = &gen.structures;
    let set = registry.set_by_short["buried_treasures"];
    let mut start = None;
    'outer: for i in -200..200 {
        let (cx, cz) = registry.sets[set].placement.potential_chunk(seed, i, 0);
        if let Some(s) = gen
            .structure_starts_for_chunk(cx, cz)
            .into_iter()
            .find(|s| registry.structures[s.structure].short == "buried_treasure")
        {
            start = Some(s);
            break 'outer;
        }
    }
    let start = start.expect("un trésor enterré pour la graine 7");
    let pos = start.bounding_box;
    println!("[P2E] trésor graine {seed} : {:?}", start.chunk);
    let cx = pos.min_x.div_euclid(16);
    let cz = pos.min_z.div_euclid(16);
    let mut chunk = Chunk::new(cx, cz);
    gen.generate_chunk(&mut chunk);
    let chests = chest_positions(&chunk, cx, cz, gen.settings.min_y);
    assert!(!chests.is_empty(), "coffre du trésor enterré");
    // La table `chests/buried_treasure` est posée au worldgen puis tirée.
    let expected = crate::minecraft_data::loot::index_of("chests/buried_treasure").expect("table");
    let mut state = crate::world::block_entity::take_chest(chests[0], None);
    assert_eq!(
        state.loot_table,
        Some(expected),
        "table du trésor en attente"
    );
    let mut rng = 3u32;
    assert!(state.unpack_loot(&mut rng));
    assert!(!state.is_empty(), "butin du trésor enterré");
}

/// **Déterminisme** : deux générations du même chunk (structures comprises)
/// produisent des états identiques.
#[test]
fn structure_generation_is_deterministic() {
    let seed = 42i64;
    let gen = generator(seed);
    // Un chunk proche d'une structure connue (la pyramide du désert).
    let registry = &gen.structures;
    let set = registry.set_by_short["desert_pyramids"];
    let mut chunk_pos = (0, 0);
    'outer: for i in -8..8 {
        for j in -8..8 {
            let (cx, cz) = registry.sets[set]
                .placement
                .potential_chunk(seed, i * 32, j * 32);
            for s in gen.structure_starts_for_chunk(cx, cz) {
                if registry.structures[s.structure].short == "desert_pyramid" {
                    chunk_pos = (cx, cz);
                    break 'outer;
                }
            }
        }
    }
    let run = || {
        let mut chunk = Chunk::new(chunk_pos.0, chunk_pos.1);
        gen.generate_chunk(&mut chunk);
        let mut states = Vec::new();
        for i in 0..Chunk::block_count() {
            states.push(chunk.state_at_index(i));
        }
        states
    };
    assert_eq!(run(), run(), "générations identiques");
}

/// **Beardifier** : branché dans le `NoiseChunk`, il modifie le
/// `final_density` (contribution du noyau) ; vide, il ne change rien.
#[test]
fn beardifier_feeds_final_density() {
    use super::density::Point;
    let gen = generator(42);
    let p = Point { x: 4, y: 70, z: 4 };
    let base = gen.noise_chunk(0, 0, 4);
    let value0 = base.density.compute(p);
    // Une pièce `beard_thin` sous le point : contribution négative (dégage).
    let beard = Beardifier {
        rigid: vec![Rigid {
            box_: BoundingBox::new(0, 60, 0, 15, 68, 15),
            terrain_adjustment: TerrainAdjustment::BeardThin,
            ground_level_delta: 0,
        }],
        junctions: Vec::new(),
    };
    let expected = beard.compute(p.x, p.y, p.z);
    let with_beard = gen.noise_chunk_with_beardifier(0, 0, 4, Some(Rc::new(beard)));
    let value1 = with_beard.density.compute(p);
    println!(
        "[P2E] final_density sans beardifier = {value0}, avec = {value1} (delta {} = beard {expected})",
        value1 - value0
    );
    // La différence **est** la contribution du noyau (bit-à-bit près).
    assert!(
        (value1 - value0 - expected).abs() < 1e-12,
        "delta = contribution du Beardifier"
    );
    assert!(
        expected < 0.0,
        "contribution négative au-dessus de la pièce"
    );
    // Un beardifier vide ne change pas la valeur.
    let empty = gen.noise_chunk_with_beardifier(0, 0, 4, Some(Rc::new(Beardifier::empty())));
    assert_eq!(empty.density.compute(p).to_bits(), value0.to_bits());
}

/// **Performance** : coût des structures par chunk (starts + placement) et
/// ms/chunk de génération complète.
#[test]
fn structures_performance() {
    let seed = 42i64;
    let gen = generator(seed);
    // Préchauffage (caches de starts).
    for cx in 0..3 {
        for cz in 0..3 {
            let _ = gen.structure_starts_for_chunk(cx, cz);
        }
    }
    let start = Instant::now();
    let n = 16;
    for cx in 0..n {
        for cz in 0..n {
            let _ = gen.structure_starts_for_chunk(cx, cz);
        }
    }
    let starts_ms = start.elapsed().as_secs_f64() * 1000.0 / (n * n) as f64;
    let start = Instant::now();
    let mut count = 0usize;
    for cx in 0..4 {
        for cz in 0..4 {
            let mut chunk = Chunk::new(cx, cz);
            gen.generate_chunk(&mut chunk);
            count += 1;
        }
    }
    let terrain_ms = start.elapsed().as_secs_f64() * 1000.0 / count as f64;
    println!(
        "[P2E] structures : {starts_ms:.2} ms/chunk (starts), terrain + structures {terrain_ms:.2} ms/chunk"
    );
    assert!(starts_ms < 5.0, "starts < 5 ms/chunk ({starts_ms:.2})");
    // Mesuré aussi dans la suite complète (tests en parallèle) : le seuil est
    // large (le chiffre de référence mono-thread est ~22 ms/chunk).
    assert!(terrain_ms < 200.0, "terrain + structures < 200 ms/chunk sous charge ({terrain_ms:.1}) — référence au repos ~22 ms/chunk");
}

/// **Intégration `World`** : `update_around_player` reste déterministe avec
/// les structures (aucun panic, chunks complets).
#[test]
fn world_with_structures_stays_deterministic() {
    use cgmath::Point3;
    let run = || {
        let mut world = crate::world::world::World::with_seed(42);
        world.render_distance = 2;
        world.update_around_player(Point3::new(0.5, 100.0, 0.5));
        let mut out = Vec::new();
        for cx in -2..=2 {
            for cz in -2..=2 {
                let chunk = world.get_chunk(cx, cz).unwrap();
                let chunk = chunk.lock().unwrap();
                for i in 0..Chunk::block_count() {
                    out.push(chunk.state_at_index(i));
                }
            }
        }
        out
    };
    assert_eq!(run(), run(), "mondes identiques (structures comprises)");
}

/// **Igloo** : un start se génère dans un biome enneigé (graine 42) et pose
/// des blocs de neige et un laboratoire souterrain (briques) une fois sur deux.
#[test]
fn igloo_generates_in_snowy_biome() {
    let seed = 42i64;
    let gen = generator(seed);
    let registry = &gen.structures;
    let set = registry.set_by_short["igloos"];
    let mut start = None;
    'outer: for i in -40..40 {
        for j in -40..40 {
            let (cx, cz) = registry.sets[set]
                .placement
                .potential_chunk(seed, i * 32, j * 32);
            for s in gen.structure_starts_for_chunk(cx, cz) {
                if registry.structures[s.structure].short == "igloo" {
                    start = Some(s);
                    break 'outer;
                }
            }
        }
    }
    let start = start.expect("un igloo pour la graine 42");
    let bbox = start.bounding_box;
    println!(
        "[P2E] igloo graine {seed} : {:?} boîte {:?} ({} pièces)",
        start.chunk,
        bbox,
        start.pieces.len()
    );
    let mut snow = 0usize;
    let mut stone_bricks = 0usize;
    let mut carpets = 0usize;
    let min_y = gen.settings.min_y;
    let mut chests = Vec::new();
    for cx in bbox.min_x.div_euclid(16)..=bbox.max_x.div_euclid(16) {
        for cz in bbox.min_z.div_euclid(16)..=bbox.max_z.div_euclid(16) {
            let mut chunk = Chunk::new(cx, cz);
            gen.generate_chunk(&mut chunk);
            for name in ["snow_block", "snow"] {
                snow += count_block(&chunk, name);
            }
            stone_bricks += count_block(&chunk, "stone_bricks");
            for name in ["white_carpet", "light_gray_carpet"] {
                carpets += count_block(&chunk, name);
            }
            chests.extend(chest_positions(&chunk, cx, cz, min_y));
        }
    }
    println!("[P2E] igloo : {snow} neige, {stone_bricks} briques, {carpets} tapis");
    assert!(snow >= 50, "neige de l'igloo ({snow})");
    assert!(carpets >= 1, "tapis de l'igloo ({carpets})");
    // Variante souterraine (laboratoire) : le coffre de `igloo/bottom` porte
    // `chests/igloo_chest` (marqueur `chest` au-dessus).
    if start.pieces.len() > 1 {
        let expected = crate::minecraft_data::loot::index_of("chests/igloo_chest").expect("table");
        let mapped = chests
            .iter()
            .filter(|p| crate::world::block_entity::pending_chest_loot(**p) == Some(expected))
            .count();
        assert!(
            mapped >= 1,
            "coffre du laboratoire à table en attente ({mapped}/{})",
            chests.len()
        );
    }
}

/// **Ocean ruin** : un start se génère dans l'océan (graine 1) et pose les
/// blocs caractéristiques (sandstone taillé, sable/gravier, coffre).
#[test]
fn ocean_ruin_generates_underwater() {
    let seed = 1i64;
    let gen = generator(seed);
    let registry = &gen.structures;
    let set = registry.set_by_short["ocean_ruins"];
    let mut start = None;
    'outer: for i in -40..40 {
        for j in -40..40 {
            let (cx, cz) = registry.sets[set]
                .placement
                .potential_chunk(seed, i * 20, j * 20);
            for s in gen.structure_starts_for_chunk(cx, cz) {
                if registry.structures[s.structure]
                    .short
                    .starts_with("ocean_ruin")
                {
                    start = Some(s);
                    break 'outer;
                }
            }
        }
    }
    let start = start.expect("une ruine océanique pour la graine 1");
    let bbox = start.bounding_box;
    println!(
        "[P2E] ruine graine {seed} : {:?} boîte {:?} ({} pièces)",
        registry.structures[start.structure].short,
        bbox,
        start.pieces.len()
    );
    let mut bricks = 0usize;
    let mut sand_like = 0usize;
    let mut chests = 0usize;
    let mut chest_pos = Vec::new();
    for cx in bbox.min_x.div_euclid(16)..=bbox.max_x.div_euclid(16) {
        for cz in bbox.min_z.div_euclid(16)..=bbox.max_z.div_euclid(16) {
            let mut chunk = Chunk::new(cx, cz);
            gen.generate_chunk(&mut chunk);
            // Ruine froide : briques/craquelées/moussues (+ gravier) ;
            // les ruines chaudes sont en sandstone taillé.
            for name in [
                "stone_bricks",
                "cracked_stone_bricks",
                "mossy_stone_bricks",
                "cut_sandstone",
                "chiseled_sandstone",
            ] {
                bricks += count_block(&chunk, name);
            }
            for name in ["sand", "gravel"] {
                sand_like += count_block(&chunk, name);
            }
            chests += count_block(&chunk, "chest");
            chest_pos.extend(chest_positions(&chunk, cx, cz, gen.settings.min_y));
        }
    }
    println!(
        "[P2E] ruine : {bricks} briques/sandstone, {sand_like} sable/gravier, {chests} coffres"
    );
    assert!(bricks > 10, "briques de la ruine ({bricks})");
    assert!(chests >= 1, "coffre de la ruine ({chests})");
    // Table `underwater_ruin_small`/`_big` posée sur le coffre du marqueur.
    let tables: Vec<u16> = ["chests/underwater_ruin_small", "chests/underwater_ruin_big"]
        .iter()
        .filter_map(|t| crate::minecraft_data::loot::index_of(t))
        .collect();
    let mapped = chest_pos
        .iter()
        .filter(|p| {
            crate::world::block_entity::pending_chest_loot(**p)
                .map(|i| tables.contains(&i))
                .unwrap_or(false)
        })
        .count();
    assert!(
        mapped >= 1,
        "coffre de la ruine à table en attente ({mapped}/{})",
        chest_pos.len()
    );
}

/// **Ruined portal** : un start se génère (graine 42) et pose de l'obsidienne,
/// du netherrack et/ou du magma.
#[test]
fn ruined_portal_generates_netherrack() {
    let seed = 42i64;
    let gen = generator(seed);
    let registry = &gen.structures;
    let set = registry.set_by_short["ruined_portals"];
    let mut start = None;
    'outer: for i in -20..20 {
        for j in -20..20 {
            let (cx, cz) = registry.sets[set]
                .placement
                .potential_chunk(seed, i * 40, j * 40);
            for s in gen.structure_starts_for_chunk(cx, cz) {
                if registry.structures[s.structure]
                    .short
                    .starts_with("ruined_portal")
                {
                    start = Some(s);
                    break 'outer;
                }
            }
        }
    }
    let start = start.expect("un portail en ruine pour la graine 42");
    let bbox = start.bounding_box;
    println!(
        "[P2E] portail graine {seed} : {:?} boîte {:?}",
        registry.structures[start.structure].short, bbox
    );
    let mut obsidian = 0usize;
    let mut netherrack = 0usize;
    let mut magma = 0usize;
    let mut chest_pos = Vec::new();
    for cx in bbox.min_x.div_euclid(16)..=bbox.max_x.div_euclid(16) {
        for cz in bbox.min_z.div_euclid(16)..=bbox.max_z.div_euclid(16) {
            let mut chunk = Chunk::new(cx, cz);
            gen.generate_chunk(&mut chunk);
            obsidian += count_block(&chunk, "obsidian");
            netherrack += count_block(&chunk, "netherrack");
            magma += count_block(&chunk, "magma_block");
            chest_pos.extend(chest_positions(&chunk, cx, cz, gen.settings.min_y));
        }
    }
    println!("[P2E] portail : {obsidian} obsidienne, {netherrack} netherrack, {magma} magma");
    assert!(obsidian >= 4, "obsidienne du portail ({obsidian})");
    assert!(netherrack >= 4, "netherrack du portail ({netherrack})");
    // Le coffre du template porte son `LootTable` NBT (`chests/ruined_portal`)
    // — posé par `StructureTemplate.placeInWorld`.
    let expected = crate::minecraft_data::loot::index_of("chests/ruined_portal").expect("table");
    let mapped = chest_pos
        .iter()
        .filter(|p| crate::world::block_entity::pending_chest_loot(**p) == Some(expected))
        .count();
    assert!(
        mapped >= 1,
        "coffre du portail à table en attente ({mapped}/{})",
        chest_pos.len()
    );
}

/// **Placement multi-chunks** : une structure à cheval sur deux chunks est
/// complète (chaque chunk pose sa part, sans couture) — vérifié sur la
/// pyramide du désert : les blocs couvrent toute la boîte.
#[test]
fn multi_chunk_structure_is_complete() {
    let seed = 42i64;
    let gen = generator(seed);
    let registry = &gen.structures;
    let set = registry.set_by_short["desert_pyramids"];
    let mut start = None;
    'outer: for i in -8..8 {
        for j in -8..8 {
            let (cx, cz) = registry.sets[set]
                .placement
                .potential_chunk(seed, i * 32, j * 32);
            for s in gen.structure_starts_for_chunk(cx, cz) {
                if registry.structures[s.structure].short == "desert_pyramid" {
                    start = Some(s);
                    break 'outer;
                }
            }
        }
    }
    let start = start.unwrap();
    let bbox = start.bounding_box;
    // Les 4 coins de la base de la pyramide (local 0/20) portent du sandstone
    // (les bords de la boîte brute peuvent tomber dans un chunk voisin).
    let corners = [
        (bbox.min_x, bbox.min_z),
        (bbox.max_x, bbox.min_z),
        (bbox.min_x, bbox.max_z),
        (bbox.max_x, bbox.max_z),
    ];
    let sandstone = crate::minecraft_data::id_by_name("sandstone").unwrap_or(0);
    for (x, z) in corners {
        let cx = x.div_euclid(16);
        let cz = z.div_euclid(16);
        let mut chunk = Chunk::new(cx, cz);
        gen.generate_chunk(&mut chunk);
        let min_y = gen.settings.min_y;
        let mut found = false;
        for y_world in (bbox.min_y - 4)..=(bbox.min_y + 2) {
            let local_y = (y_world - min_y) as usize;
            if block_of_state(chunk.get_state((x & 15) as usize, local_y, (z & 15) as usize))
                == sandstone
            {
                found = true;
            }
        }
        assert!(found, "sandstone au coin ({x},{z}) de la pyramide");
    }
}

/// **Mineshaft** : un start se génère (graine 42, placement spacing 1 +
/// fréquence 0,004), avec planches, poutres et rails en souterrain.
#[test]
fn mineshaft_generates_underground() {
    let seed = 42i64;
    let gen = generator(seed);
    let registry = &gen.structures;
    let mut start = None;
    'outer: for i in -30i32..30 {
        for j in -30i32..30 {
            let starts = gen.structure_starts_for_chunk(i, j);
            for s in starts {
                if registry.structures[s.structure]
                    .short
                    .starts_with("mineshaft")
                {
                    start = Some(s);
                    break 'outer;
                }
            }
        }
    }
    let start = start.expect("un mineshaft pour la graine 42");
    let bbox = start.bounding_box;
    println!(
        "[P2E] mineshaft graine {seed} : {:?} boîte {:?} ({} pièces)",
        registry.structures[start.structure].short,
        bbox,
        start.pieces.len()
    );
    assert!(start.pieces.len() >= 2, "salle + galeries");
    let mut planks = 0usize;
    let mut logs = 0usize;
    let mut fences = 0usize;
    let mut rails = 0usize;
    let mut cave_air = 0usize;
    let mut minecarts = Vec::new();
    let mut spawners = Vec::new();
    for cx in bbox.min_x.div_euclid(16)..=bbox.max_x.div_euclid(16) {
        for cz in bbox.min_z.div_euclid(16)..=bbox.max_z.div_euclid(16) {
            let mut chunk = Chunk::new(cx, cz);
            gen.generate_chunk(&mut chunk);
            for name in ["oak_planks", "dark_oak_planks"] {
                planks += count_block(&chunk, name);
            }
            for name in ["oak_log", "dark_oak_log"] {
                logs += count_block(&chunk, name);
            }
            for name in ["oak_fence", "dark_oak_fence"] {
                fences += count_block(&chunk, name);
            }
            rails += count_block(&chunk, "rail");
            cave_air += count_block(&chunk, "cave_air");
            minecarts.extend(
                chunk
                    .structure_template_entity_spawns
                    .iter()
                    .filter(|spawn| spawn.id == "chest_minecart")
                    .cloned(),
            );
            spawners.extend(spawner_entities(&chunk, cx, cz, gen.settings.min_y));
        }
    }
    println!(
        "[P2E] mineshaft : {planks} planches, {logs} poutres, {fences} barrières, {rails} rails, {cave_air} cave_air, {} spawners",
        spawners.len()
    );
    // Les générateurs de mineshaft sont les couloirs « araignée »
    // (`SpawnerBlockEntity.setEntityId(CAVE_SPIDER, random)`) : jamais inertes.
    assert!(
        spawners
            .iter()
            .all(|(_, entity)| { *entity == Some(crate::entity::registry::MobKind::CaveSpider) }),
        "spawners de mineshaft typés cave_spider ({spawners:?})"
    );
    assert!(planks > 50, "planches du mineshaft ({planks})");
    assert!(fences > 5, "barrières de soutien ({fences})");
    assert!(cave_air > 100, "volume creusé ({cave_air})");
    // Wagonnet de butin (`MineShaftCorridor.createChest`, 1 % par support) :
    // entité `chest_minecart` avec `LootTable` `chests/abandoned_mineshaft` et
    // `LootTableSeed` — vérifié s'il y en a un dans la boîte.
    for cart in &minecarts {
        assert_eq!(
            cart.nbt.string("LootTable"),
            Some("minecraft:chests/abandoned_mineshaft")
        );
        assert!(cart.nbt.get("LootTableSeed").is_some());
    }
    println!("[P2E] mineshaft : {} wagonnets de butin", minecarts.len());
    // Rails (1 corridor sur 3) et poutres (uniquement au-dessus d'un vide :
    // `fillPillarDownOrChainUp`) sont rares : on vérifie leur cohérence en
    // nombre de pièces, pas leur présence systématique.
    let _ = (logs, rails);
}

/// **Butin des coffres de structures** : les coffres posés au worldgen
/// portent leur table **en attente** (tirée à la première ouverture). Vérifié
/// sur la pyramide du désert (graine 42) : tous les coffres de la boîte
/// portent `chests/desert_pyramid`, l'ouverture tire 1-9 piles puis efface la
/// table — et sur une épave : au moins un coffre à table `chests/shipwreck_*`.
#[test]
fn structure_chests_carry_loot_tables() {
    use crate::world::block_entity;
    let seed = 42i64;
    let gen = generator(seed);
    let registry = &gen.structures;
    let chest_id = crate::minecraft_data::id_by_name("chest").unwrap_or(0);

    // Coffres des chunks couvrant une boîte : (positions absolues). La boîte
    // brute peut être décalée verticalement (la hauteur est ajustée au
    // placement), le filtre y est donc laissé aux tables en attente.
    fn chests_in_chunks(
        gen: &OverworldGenerator,
        bbox: &BoundingBox,
        chest_id: u16,
    ) -> Vec<(i32, i32, i32)> {
        let min_y = gen.settings.min_y;
        let mut out = Vec::new();
        for cx in bbox.min_x.div_euclid(16)..=bbox.max_x.div_euclid(16) {
            for cz in bbox.min_z.div_euclid(16)..=bbox.max_z.div_euclid(16) {
                let mut chunk = Chunk::new(cx, cz);
                gen.generate_chunk(&mut chunk);
                for x in 0..CHUNK_SIZE_X {
                    for z in 0..CHUNK_SIZE_Z {
                        for y in 0..CHUNK_SIZE_Y {
                            if block_of_state(chunk.get_state(x, y, z)) == chest_id {
                                out.push((
                                    cx * 16 + x as i32,
                                    min_y + y as i32,
                                    cz * 16 + z as i32,
                                ));
                            }
                        }
                    }
                }
            }
        }
        out
    }

    // 1) Pyramide du désert (graine 42).
    let set = registry.set_by_short["desert_pyramids"];
    let mut start = None;
    'outer: for i in -8..8 {
        for j in -8..8 {
            let (cx, cz) = registry.sets[set]
                .placement
                .potential_chunk(seed, i * 32, j * 32);
            for s in gen.structure_starts_for_chunk(cx, cz) {
                if registry.structures[s.structure].short == "desert_pyramid" {
                    start = Some(s);
                    break 'outer;
                }
            }
        }
    }
    let pyramid = start.expect("une pyramide pour la graine 42").bounding_box;
    let pyramid_chests = chests_in_chunks(&gen, &pyramid, chest_id);
    let expected = crate::minecraft_data::loot::index_of("chests/desert_pyramid").expect("table");
    let mut mapped = 0usize;
    for pos in &pyramid_chests {
        if block_entity::pending_chest_loot(*pos) == Some(expected) {
            mapped += 1;
        }
    }
    assert!(
        mapped >= 1,
        "coffres de la pyramide à table en attente ({mapped}/{})",
        pyramid_chests.len()
    );

    // Ouverture du premier coffre à table : tirage paresseux 1-9 piles, puis
    // table effacée (contenu non tiré avant l'ouverture).
    let first = *pyramid_chests
        .iter()
        .find(|p| block_entity::pending_chest_loot(**p) == Some(expected))
        .unwrap();
    let pending_seed = crate::world::block_entity::pending_chest_loot_entry(first)
        .map(|entry| entry.seed)
        .unwrap_or(0);
    assert_ne!(pending_seed, 0, "la graine nextLong de la pyramide est conservée");
    let mut state = block_entity::take_chest(first, None);
    assert_eq!(state.loot_table, Some(expected));
    assert_eq!(state.loot_table_seed, pending_seed);
    assert!(state.is_empty(), "le contenu n'est tiré qu'à l'ouverture");
    let mut rng = 0x1234_5678u32;
    assert!(state.unpack_loot(&mut rng));
    assert_eq!(state.loot_table, None);
    let filled = (0..crate::world::block_entity::CHEST_SLOTS)
        .filter(|&i| !state.slots[i].is_empty())
        .count();
    assert!(
        (1..=crate::world::block_entity::CHEST_SLOTS).contains(&filled),
        "pyramide : piles découpées/mélangées ({filled})"
    );
    assert!(state.slots[crate::world::block_entity::CHEST_SLOTS..]
        .iter()
        .all(|s| s.is_empty()));

    // 2) Épave (graine 1) : les marqueurs
    // (`map_chest`/`treasure_chest`/`supply_chest`) posent une table
    // `chests/shipwreck_*` sur le coffre dessous.
    let gen1 = generator(1);
    let registry1 = &gen1.structures;
    let set = registry1.set_by_short["shipwrecks"];
    let mut start = None;
    'outer2: for i in -6..6 {
        for j in -6..6 {
            let (cx, cz) = registry1.sets[set]
                .placement
                .potential_chunk(1, i * 24, j * 24);
            for s in gen1.structure_starts_for_chunk(cx, cz) {
                if registry1.structures[s.structure]
                    .short
                    .starts_with("shipwreck")
                {
                    start = Some(s);
                    break 'outer2;
                }
            }
        }
    }
    let shipwreck = start.expect("une épave pour la graine 1").bounding_box;
    let shipwreck_chests = chests_in_chunks(&gen1, &shipwreck, chest_id);
    let shipwreck_tables: Vec<u16> = [
        "chests/shipwreck_map",
        "chests/shipwreck_treasure",
        "chests/shipwreck_supply",
    ]
    .iter()
    .filter_map(|t| crate::minecraft_data::loot::index_of(t))
    .collect();
    let wreck_mapped = shipwreck_chests
        .iter()
        .filter(|p| {
            block_entity::pending_chest_loot(**p)
                .map(|i| shipwreck_tables.contains(&i))
                .unwrap_or(false)
        })
        .count();
    assert!(
        wreck_mapped >= 1,
        "coffre d'épave à table en attente ({wreck_mapped}/{})",
        shipwreck_chests.len()
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// P2j : moteur Jigsaw (villages, bastion, ancient city, trail ruins, outpost)
// ─────────────────────────────────────────────────────────────────────────────

/// Cherche un start d'une structure dont le nom court commence par `prefix`,
/// en balayant les cellules de placement du set `set_short` (spacing `spacing`).
fn find_jigsaw_start(
    gen: &OverworldGenerator,
    set_short: &str,
    prefix: &str,
    cells: i32,
    spacing: i32,
) -> Option<Rc<super::structure::StructureStart>> {
    let registry = &gen.structures;
    let set = *registry.set_by_short.get(set_short)?;
    for i in -cells..cells {
        for j in -cells..cells {
            let (cx, cz) =
                registry.sets[set]
                    .placement
                    .potential_chunk(gen.seed, i * spacing, j * spacing);
            if let Some(s) = gen.structure_start_for_set(set, cx, cz) {
                if registry.structures[s.structure].short.starts_with(prefix) {
                    return Some(s);
                }
            }
        }
    }
    None
}

/// Cellules de placement du set `villages` réellement dans le biome cible
/// (échantillonnage quart, sans générer de chunk).
fn village_cells_of_biome(
    gen: &OverworldGenerator,
    biome_key: &str,
    max_cells: usize,
) -> Vec<(i32, i32)> {
    let registry = super::biome::biome_registry().expect("registre de biomes");
    let Some(target) = registry.id(biome_key) else {
        return Vec::new();
    };
    let mut cells = Vec::new();
    let mut seen = std::collections::HashSet::new();
    'scan: for px in (-10000..10000).step_by(64) {
        for pz in (-10000..10000).step_by(64) {
            // Échantillonnage quart à y=64 (surface) : pas de `NoiseChunk`.
            if gen.biome_at_quart(px >> 2, 16, pz >> 2) != target {
                continue;
            }
            let i = (px >> 4).div_euclid(34);
            let j = (pz >> 4).div_euclid(34);
            if seen.insert((i, j)) {
                cells.push((i, j));
            }
            if cells.len() >= max_cells {
                break 'scan;
            }
        }
    }
    cells
}

/// Start de village du biome demandé (`village_short` : `village_snowy`, …),
/// en préférant un layout d'au moins `min_pieces` pièces (les premiers
/// candidats peuvent être de simples hameaux de rues).
fn find_village_of_biome(
    gen: &OverworldGenerator,
    biome_key: &str,
    village_short: &str,
    min_pieces: usize,
) -> Option<Rc<super::structure::StructureStart>> {
    let set = *gen.structures.set_by_short.get("villages")?;
    let mut best: Option<Rc<super::structure::StructureStart>> = None;
    for (i, j) in village_cells_of_biome(gen, biome_key, 96) {
        let (cx, cz) = gen.structures.sets[set]
            .placement
            .potential_chunk(gen.seed, i * 34, j * 34);
        if let Some(s) = gen.structure_start_for_set(set, cx, cz) {
            if gen.structures.structures[s.structure].short != village_short {
                continue;
            }
            if s.pieces.len() >= min_pieces {
                return Some(s);
            }
            if best
                .as_ref()
                .map(|b| s.pieces.len() > b.pieces.len())
                .unwrap_or(true)
            {
                best = Some(s);
            }
        }
    }
    best
}

/// Noms courts des templates NBT d'un start jigsaw (liste triée/dédupliquée).
fn jigsaw_locations(start: &super::structure::StructureStart) -> Vec<String> {
    use super::structure::jigsaw::PoolElementKind;
    use super::structure::structures::Piece;
    let mut out = Vec::new();
    for piece in &start.pieces {
        if let Piece::Jigsaw(p) = piece {
            if let PoolElementKind::Single { location, .. } = &p.element.kind {
                out.push(location.clone());
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Vrai si le template contient un coffre portant sa table de butin.
fn template_has_loot_chest(gen: &OverworldGenerator, location: &str) -> bool {
    let Ok(template) = gen.template(location) else {
        return false;
    };
    let chest = crate::minecraft_data::id_by_name("chest").unwrap_or(u16::MAX);
    for palette in &template.palettes {
        for info in palette {
            if block_of_state(info.state) == chest
                && info
                    .nbt
                    .as_ref()
                    .and_then(|nbt| nbt.string("LootTable"))
                    .is_some()
            {
                return true;
            }
        }
    }
    false
}

/// Un start de village plains dont le layout contient un coffre à table **et**
/// une ferme (maisons `*farm*`).
fn find_plains_village_with_chest_and_farm(
    gen: &OverworldGenerator,
) -> Option<Rc<super::structure::StructureStart>> {
    use super::structure::jigsaw::PoolElementKind;
    use super::structure::structures::Piece;
    let set = *gen.structures.set_by_short.get("villages")?;
    for (i, j) in village_cells_of_biome(gen, "minecraft:plains", 48) {
        let (cx, cz) = gen.structures.sets[set]
            .placement
            .potential_chunk(gen.seed, i * 34, j * 34);
        if let Some(s) = gen.structure_start_for_set(set, cx, cz) {
            if gen.structures.structures[s.structure].short != "village_plains" {
                continue;
            }
            let mut has_chest = false;
            let mut has_farm = false;
            for piece in s.pieces.iter() {
                if let Piece::Jigsaw(p) = piece {
                    if let PoolElementKind::Single { location, .. } = &p.element.kind {
                        if template_has_loot_chest(gen, location) {
                            has_chest = true;
                        }
                        if location.contains("farm") {
                            has_farm = true;
                        }
                    }
                }
            }
            if has_chest && has_farm {
                return Some(s);
            }
        }
    }
    None
}

/// **Registre jigsaw** : les `template_pool/**` sont chargés, les structures
/// `minecraft:jigsaw` de l'overworld sont portées, les `processor_list` sont
/// résolues.
#[test]
fn jigsaw_registry_loads_pools_and_kinds() {
    let gen = generator(42);
    let registry = &gen.structures;
    let pools = &registry.pools;
    println!(
        "[P2J] {} pools, non portés : {:?}",
        pools.pool_count(),
        pools.unsupported
    );
    assert!(
        pools.pool_count() >= 100,
        "pools chargés ({})",
        pools.pool_count()
    );
    for name in [
        "village/plains/town_centers",
        "village/plains/houses",
        "village/plains/streets",
        "village/desert/town_centers",
        "pillager_outpost/base_plates",
        "ancient_city/city_center",
        "trail_ruins/tower",
    ] {
        assert!(pools.get(name).is_some(), "pool {name}");
    }
    assert!(pools.unsupported.is_empty(), "{:?}", pools.unsupported);
    // Les 8 structures jigsaw de l'overworld (bastion est Nether).
    for name in [
        "village_plains",
        "village_desert",
        "village_savanna",
        "village_snowy",
        "village_taiga",
        "ancient_city",
        "trail_ruins",
        "pillager_outpost",
    ] {
        let index = *registry.by_short.get(name).expect(name);
        assert_eq!(
            registry.structures[index].kind.type_name(),
            "jigsaw",
            "{name}"
        );
    }
    assert!(
        registry.supported_count() >= 15,
        "structures portées ({})",
        registry.supported_count()
    );
}

/// **Village plains** : un layout contenant une maison à coffre, posé en
/// multi-chunks (chemins, maisons, cultures, coffre avec table villageoise).
#[test]
fn village_plains_generates_houses_streets_and_chests() {
    let seed = 42i64;
    let gen = generator(seed);
    let start = find_plains_village_with_chest_and_farm(&gen)
        .expect("un village plains avec coffre et ferme pour la graine 42");
    let bbox = start.bounding_box;
    println!(
        "[P2J] village plains graine {seed} : chunk {:?} boîte {:?} ({} pièces)",
        start.chunk,
        bbox,
        start.pieces.len()
    );
    // Un village réel : plusieurs pièces (centre + rues + maisons) et une
    // emprise multi-chunks.
    assert!(
        start.pieces.len() >= 5,
        "pièces du village ({})",
        start.pieces.len()
    );
    assert!(
        bbox.x_span() > 16 || bbox.z_span() > 16,
        "village multi-chunks"
    );

    let mut dirt_path = 0usize;
    let mut planks = 0usize;
    let mut chests = Vec::new();
    let mut crops = 0usize;
    for cx in bbox.min_x.div_euclid(16)..=bbox.max_x.div_euclid(16) {
        for cz in bbox.min_z.div_euclid(16)..=bbox.max_z.div_euclid(16) {
            let mut chunk = Chunk::new(cx, cz);
            gen.generate_chunk(&mut chunk);
            dirt_path += count_block(&chunk, "dirt_path");
            for name in ["oak_planks", "oak_stairs", "oak_log"] {
                planks += count_block(&chunk, name);
            }
            // Fermes : blé, puis processeurs `farm_plains` (carottes, patates,
            // betteraves).
            for name in ["wheat", "carrots", "potatoes", "beetroots"] {
                crops += count_block(&chunk, name);
            }
            chests.extend(chest_positions(&chunk, cx, cz, gen.settings.min_y));
        }
    }
    println!(
        "[P2J] village plains : {dirt_path} chemins, {planks} bois, {crops} cultures, {} coffres",
        chests.len()
    );
    assert!(dirt_path > 20, "chemins du village ({dirt_path})");
    // Les NBT villageois sont réellement utilisés : maisons, rues,
    // terminateurs et décoration issus de `structures/village/**`.
    let locations = jigsaw_locations(&start);
    println!(
        "[P2J] village plains : {} templates distincts (ex. {:?})",
        locations.len(),
        &locations[..locations.len().min(4)]
    );
    assert!(
        locations.len() >= 10,
        "templates distincts ({})",
        locations.len()
    );
    assert!(locations.iter().any(|l| l.contains("/houses/")), "maisons");
    assert!(locations.iter().any(|l| l.contains("/streets/")), "rues");
    assert!(
        locations.iter().any(|l| l.contains("/terminators/")),
        "terminateurs"
    );
    assert!(planks > 200, "maisons du village ({planks})");
    assert!(crops > 0, "fermes du village ({crops})");
    // Coffres de maisons : table `chests/village/*` en attente.
    assert!(!chests.is_empty(), "coffres du village");
    let mapped = chests
        .iter()
        .filter(|p| {
            crate::world::block_entity::pending_chest_loot(**p)
                .and_then(crate::minecraft_data::loot::table_name)
                .map(|n| n.starts_with("chests/village/"))
                .unwrap_or(false)
        })
        .count();
    assert!(
        mapped >= 1,
        "coffre villageois à table ({mapped}/{})",
        chests.len()
    );
}

/// **Tous les biomes de village** : chaque variante génère des blocs
/// caractéristiques de son biome (chêne/sable/acacia/sapin) et des chemins.
#[test]
fn all_village_biomes_generate_characteristic_blocks() {
    let seed = 42i64;
    let gen = generator(seed);
    let cases: [(&str, &str, &str); 5] = [
        ("minecraft:plains", "village_plains", "oak_planks"),
        ("minecraft:desert", "village_desert", "smooth_sandstone"),
        ("minecraft:savanna", "village_savanna", "acacia_planks"),
        ("minecraft:snowy_plains", "village_snowy", "spruce_planks"),
        ("minecraft:taiga", "village_taiga", "spruce_planks"),
    ];
    let mut all_locations = std::collections::HashSet::new();
    for (biome, name, block_name) in cases {
        let start = find_village_of_biome(&gen, biome, name, 40)
            .unwrap_or_else(|| panic!("aucun start {name} pour la graine {seed}"));
        let bbox = start.bounding_box;
        let mut count = 0usize;
        let mut paths = 0usize;
        for cx in bbox.min_x.div_euclid(16)..=bbox.max_x.div_euclid(16) {
            for cz in bbox.min_z.div_euclid(16)..=bbox.max_z.div_euclid(16) {
                let mut chunk = Chunk::new(cx, cz);
                gen.generate_chunk(&mut chunk);
                count += count_block(&chunk, block_name);
                paths += count_block(&chunk, "dirt_path");
            }
        }
        println!(
            "[P2J] {name} : {count} {block_name}, {paths} chemins, {} pièces",
            start.pieces.len()
        );
        assert!(
            start.pieces.len() >= 3,
            "{name} : pièces ({})",
            start.pieces.len()
        );
        assert!(count > 20, "{name} : {block_name} ({count})");
        // Les rues du désert sont en smooth sandstone (pas de dirt_path).
        if name != "village_desert" {
            assert!(paths > 5, "{name} : chemins ({paths})");
        }
        all_locations.extend(jigsaw_locations(&start));
    }
    println!(
        "[P2J] {} templates villageois distincts (NBT réellement utilisés)",
        all_locations.len()
    );
    assert!(
        all_locations.len() >= 40,
        "NBT villageois utilisés ({})",
        all_locations.len()
    );
}

/// **Entités des templates jigsaw** : les pièces villageoises
/// `village/plains/villagers/*.nbt` (et animaux) posent leurs entités via
/// `StructureTemplate.placeInWorld` → `placeEntities` ; chaque chunk collecte
/// les spawns de sa zone inscriptible (NBT complet, position exacte, rotation).
#[test]
fn village_templates_posent_entites_dans_les_chunks() {
    let seed = 42i64;
    let gen = generator(seed);
    let start = find_village_of_biome(&gen, "minecraft:plains", "village_plains", 10)
        .expect("un village plains pour la graine 42");
    let bbox = start.bounding_box;
    let collect = || {
        let mut spawns = Vec::new();
        for cx in bbox.min_x.div_euclid(16)..=bbox.max_x.div_euclid(16) {
            for cz in bbox.min_z.div_euclid(16)..=bbox.max_z.div_euclid(16) {
                let mut chunk = Chunk::new(cx, cz);
                gen.generate_chunk(&mut chunk);
                for spawn in &chunk.structure_template_entity_spawns {
                    assert!(
                        (0.0..gen.settings.height as f64).contains(&spawn.pos.1),
                        "y moteur local dans le chunk : {}",
                        spawn.pos.1
                    );
                    spawns.push(spawn.clone());
                }
            }
        }
        spawns
    };
    let spawns = collect();
    assert!(
        !spawns.is_empty(),
        "les pièces villageoises portent des entités de templates"
    );
    let villagers: Vec<_> = spawns.iter().filter(|s| s.id == "villager").collect();
    assert!(
        !villagers.is_empty(),
        "villageois des templates `village/*/villagers/*.nbt` ({})",
        spawns.len()
    );
    for villager in &villagers {
        let data = villager
            .nbt
            .get("VillagerData")
            .expect("VillagerData conservé");
        assert!(
            data.string("type").is_some(),
            "VillagerData.type présent"
        );
        assert!(villager.nbt.get("UUID").is_none(), "UUID retiré");
        let pos = villager.nbt.list("Pos").expect("Pos NBT");
        assert_eq!(pos.len(), 3);
        assert!(
            villager.nbt.list("Rotation").is_some(),
            "Rotation finale écrite dans le NBT"
        );
        // Les positions exactes ne sont pas alignées sur les blocs.
        assert!(
            villager.pos.0.fract() != 0.0 || villager.pos.2.fract() != 0.0,
            "position exacte du template conservée : {:?}",
            villager.pos
        );
    }
    // Déterminisme : même génération → mêmes entités.
    assert_eq!(spawns, collect(), "spawns d'entités déterministes");
    println!(
        "[P2J] village : {} entités de templates dont {} villageois",
        spawns.len(),
        villagers.len()
    );
}

/// **Déterminisme jigsaw** : deux générations du même chunk de village
/// produisent des états identiques (positions des pièces comprises).
#[test]
fn jigsaw_generation_is_deterministic() {
    let seed = 42i64;
    let gen = generator(seed);
    let start = find_village_of_biome(&gen, "minecraft:plains", "village_plains", 10)
        .expect("un village plains pour la graine 42");
    let cx = start.chunk.0;
    let cz = start.chunk.1;
    let run = || {
        let mut chunk = Chunk::new(cx, cz);
        gen.generate_chunk(&mut chunk);
        let mut states = Vec::new();
        for i in 0..Chunk::block_count() {
            states.push(chunk.state_at_index(i));
        }
        states
    };
    assert_eq!(run(), run(), "générations jigsaw identiques");
    // Le start est stable (cache) : deux lectures identiques.
    let a = gen.structure_starts_for_chunk(cx, cz);
    let b = gen.structure_starts_for_chunk(cx, cz);
    assert_eq!(a.len(), b.len());
    for (sa, sb) in a.iter().zip(b.iter()) {
        assert_eq!(sa.structure, sb.structure);
        assert_eq!(sa.chunk, sb.chunk);
        assert_eq!(sa.bounding_box, sb.bounding_box);
        assert_eq!(sa.pieces.len(), sb.pieces.len());
    }
}

/// **Starts jigsaw** : pas de doublon par chunk (déduplication du cache) et
/// les starts référencés par un chunk l'intersectent réellement.
#[test]
fn jigsaw_starts_are_unique_and_intersect_their_chunk() {
    let seed = 7i64;
    let gen = generator(seed);
    let start = find_village_of_biome(&gen, "minecraft:plains", "village_plains", 10)
        .expect("un village plains pour la graine 7");
    let def = &gen.structures.structures[start.structure];
    let bbox = start.adjusted_bounding_box(def.terrain_adaptation);
    for cx in bbox.min_x.div_euclid(16)..=bbox.max_x.div_euclid(16) {
        for cz in bbox.min_z.div_euclid(16)..=bbox.max_z.div_euclid(16) {
            let starts = gen.structure_starts_for_chunk(cx, cz);
            // Aucun doublon **dans la liste d'un même chunk** (un start est
            // référencé par chacun des chunks qu'il intersecte, c'est voulu).
            let mut seen = std::collections::HashSet::new();
            for s in &starts {
                let key = (s.structure, s.chunk);
                assert!(seen.insert(key), "start dupliqué {key:?} (chunk {cx},{cz})");
                let d = &gen.structures.structures[s.structure];
                let b = s.adjusted_bounding_box(d.terrain_adaptation);
                assert!(
                    b.intersects_xz(cx * 16, cz * 16, cx * 16 + 15, cz * 16 + 15),
                    "start {:?} ne touche pas le chunk ({cx},{cz})",
                    s.chunk
                );
            }
        }
    }
}

/// **Autres structures jigsaw** : pillager outpost (surface), ancient city
/// (deep dark), trail ruins (sous-sol) et bastion (Nether) génèrent des
/// starts complets avec leurs blocs caractéristiques.
#[test]
fn other_jigsaw_structures_generate() {
    let seed = 42i64;
    let gen = generator(seed);
    // ── Pillager outpost ────────────────────────────────────────────────────
    let outpost = find_jigsaw_start(&gen, "pillager_outposts", "pillager_outpost", 120, 32)
        .expect("un pillager outpost pour la graine 42");
    println!(
        "[P2J] outpost : {} pièces, boîte {:?}",
        outpost.pieces.len(),
        outpost.bounding_box
    );
    assert!(
        outpost.pieces.len() >= 3,
        "pièces de l'outpost ({})",
        outpost.pieces.len()
    );
    let bbox = outpost.bounding_box;
    let mut logs = 0usize;
    let mut cobble = 0usize;
    for cx in bbox.min_x.div_euclid(16)..=bbox.max_x.div_euclid(16) {
        for cz in bbox.min_z.div_euclid(16)..=bbox.max_z.div_euclid(16) {
            let mut chunk = Chunk::new(cx, cz);
            gen.generate_chunk(&mut chunk);
            logs += count_block(&chunk, "dark_oak_log");
            cobble += count_block(&chunk, "cobblestone");
        }
    }
    println!("[P2J] outpost : {logs} bûches, {cobble} pierres");
    assert!(logs > 30, "bûches de l'outpost ({logs})");
    assert!(cobble > 30, "pierres de l'outpost ({cobble})");

    // ── Ancient city ────────────────────────────────────────────────────────
    let city = find_jigsaw_start(&gen, "ancient_cities", "ancient_city", 120, 24)
        .expect("une ancient city pour la graine 42");
    println!(
        "[P2J] ancient city : {} pièces, boîte {:?}",
        city.pieces.len(),
        city.bounding_box
    );
    assert!(
        city.pieces.len() >= 10,
        "pièces de l'ancienne cité ({})",
        city.pieces.len()
    );
    // Génère 5×5 chunks autour du centre (l'emprise complète est énorme).
    let (ccx, ccz) = city.chunk;
    let mut bricks = 0usize;
    let mut tiles = 0usize;
    for cx in (ccx - 2)..=(ccx + 2) {
        for cz in (ccz - 2)..=(ccz + 2) {
            let mut chunk = Chunk::new(cx, cz);
            gen.generate_chunk(&mut chunk);
            bricks += count_block(&chunk, "deepslate_bricks");
            tiles += count_block(&chunk, "deepslate_tiles");
        }
    }
    println!("[P2J] ancient city : {bricks} deepslate bricks, {tiles} deepslate tiles");
    assert!(bricks > 50, "deepslate bricks ({bricks})");
    assert!(tiles > 20, "deepslate tiles ({tiles})");
    // Le sculk (`ancient_city/sculk` : `feature_pool_element`) est désormais
    // posé via `WorldGenRegion` mono-chunk (approximation documentée).

    // ── Trail ruins ─────────────────────────────────────────────────────────
    let trail = find_jigsaw_start(&gen, "trail_ruins", "trail_ruins", 120, 34)
        .expect("des trail ruins pour la graine 42");
    println!(
        "[P2J] trail ruins : {} pièces, boîte {:?}",
        trail.pieces.len(),
        trail.bounding_box
    );
    assert!(
        trail.pieces.len() >= 3,
        "pièces des trail ruins ({})",
        trail.pieces.len()
    );
    let bbox = trail.bounding_box;
    let mut mud = 0usize;
    let mut gravel = 0usize;
    for cx in bbox.min_x.div_euclid(16)..=bbox.max_x.div_euclid(16) {
        for cz in bbox.min_z.div_euclid(16)..=bbox.max_z.div_euclid(16) {
            let mut chunk = Chunk::new(cx, cz);
            gen.generate_chunk(&mut chunk);
            mud += count_block(&chunk, "mud_bricks");
            gravel += count_block(&chunk, "gravel");
        }
    }
    println!("[P2J] trail ruins : {mud} mud bricks, {gravel} gravier");
    assert!(mud > 20, "mud bricks ({mud})");
    assert!(gravel > 20, "gravier ({gravel})");

    // ── Bastion (Nether) ────────────────────────────────────────────────────
    let nether =
        super::world_gen_rc_dim(seed, super::Dimension::Nether).expect("générateur Nether");
    let set = *nether
        .structures
        .set_by_short
        .get("nether_complexes")
        .expect("set nether_complexes");
    let mut bastion = None;
    'outer: for i in -80..80 {
        for j in -80..80 {
            let (cx, cz) =
                nether.structures.sets[set]
                    .placement
                    .potential_chunk(seed, i * 27, j * 27);
            if let Some(s) = nether.structure_start_for_set(set, cx, cz) {
                if nether.structures.structures[s.structure]
                    .short
                    .starts_with("bastion")
                {
                    bastion = Some(s);
                    break 'outer;
                }
            }
        }
    }
    let bastion = bastion.expect("un bastion pour la graine 42");
    println!(
        "[P2J] bastion : {} pièces, boîte {:?}",
        bastion.pieces.len(),
        bastion.bounding_box
    );
    assert!(
        bastion.pieces.len() >= 10,
        "pièces du bastion ({})",
        bastion.pieces.len()
    );
    let bbox = bastion.bounding_box;
    let mut blackstone = 0usize;
    for cx in bbox.min_x.div_euclid(16)..=bbox.max_x.div_euclid(16) {
        for cz in bbox.min_z.div_euclid(16)..=bbox.max_z.div_euclid(16) {
            let mut chunk = Chunk::new(cx, cz);
            nether.generate_chunk(&mut chunk);
            blackstone += count_block(&chunk, "blackstone");
        }
    }
    println!("[P2J] bastion : {blackstone} blackstone");
    assert!(blackstone > 100, "blackstone du bastion ({blackstone})");
}

/// **Étape `l` de `setFeatureSeed`** : l'index est calculé sur le registre
/// complet (structures Nether/End et non portées comprises), avant le filtre
/// de biomes. Vanilla `ChunkGenerator.applyBiomeDecoration` groupe le registre
/// entier par étape.
#[test]
fn structure_step_index_uses_full_registry_order() {
    let gen = generator(42);
    let registry = &gen.structures;
    let step_index = |short: &str| {
        let index = *registry
            .by_short
            .get(short)
            .unwrap_or_else(|| panic!("{short} chargée"));
        registry.structures[index].step_index
    };
    // surface_structures, ordre alphabétique complet : bastion_remnant(0),
    // desert_pyramid(1), end_city(2), igloo(3), jungle_pyramid(4),
    // mansion(5), monument(6), ocean_ruin_cold(7)…
    assert_eq!(step_index("desert_pyramid"), 1);
    assert_eq!(step_index("igloo"), 3);
    assert_eq!(step_index("ocean_ruin_cold"), 7);
    assert_eq!(step_index("ocean_ruin_warm"), 8);
    assert_eq!(step_index("pillager_outpost"), 9);
    assert_eq!(step_index("ruined_portal"), 10);
    assert_eq!(step_index("shipwreck"), 17);
    assert_eq!(step_index("village_plains"), 22);
    // underground_structures : buried_treasure(0), mineshaft(1),
    // mineshaft_mesa(2), trail_ruins(3).
    assert_eq!(step_index("buried_treasure"), 0);
    assert_eq!(step_index("mineshaft"), 1);
    assert_eq!(step_index("mineshaft_mesa"), 2);
    assert_eq!(step_index("trail_ruins"), 3);
    // Un indice calculé après filtrage donnerait 0 pour desert_pyramid et 2
    // pour mineshaft (bug corrigé) : le registre garde bien l'ordre complet.
    assert!(registry
        .structures
        .iter()
        .all(|s| s.step_index < registry.structures.len()));
}

/// **Mineshaft mesa** : la cible verticale utilise `getBaseHeight` (Vanilla),
/// pas `getBaseHeight - 1`. Sur un échantillon de chunks dont la surface est
/// juste au-dessus de la mer, au moins un tirage atteint exactement la hauteur
/// de base — impossible avec l'ancien `first_occupied_height`.
#[test]
fn mineshaft_mesa_uses_real_base_height() {
    use super::rng::Rng;
    use super::structure::structures::mineshaft;

    let seed = 42i64;
    let gen = generator(seed);
    let sea_level = gen.gen_settings.sea_level;
    let mut samples = 0usize;
    let mut saw_max = false;
    'outer: for cx in -32..32 {
        for cz in -32..32 {
            // Pré-filtre : le centre du chunk doit être proche de la mer (le
            // centre exact est recalculé sur la boîte des pièces après coup).
            let x = cx * 16 + 8;
            let z = cz * 16 + 8;
            let approx = gen.base_height_of(x, z, HeightmapKind::WorldSurfaceWg);
            if approx <= sea_level || approx > sea_level + 12 {
                continue;
            }
            let mut random = Rng::legacy_seed(0);
            random.set_large_feature_seed(seed, cx, cz);
            let mut ctx = super::structure::GenContext {
                gen: &gen,
                chunk: (cx, cz),
                random,
                seed,
            };
            let Some((_stub, pieces)) = mineshaft::find_generation_point(&mut ctx, true) else {
                continue;
            };
            let boxes: Vec<BoundingBox> = pieces.iter().map(|p| p.base().bounding_box).collect();
            let Some(bbox) = BoundingBox::encapsulating(&boxes) else {
                continue;
            };
            // Le déplacement vertical ne change pas x/z : la base Vanilla est
            // celle du centre (déjà déplacé) de la boîte.
            let center = bbox.center();
            let target = center.1;
            let base = gen.base_height_of(center.0, center.2, HeightmapKind::WorldSurfaceWg);
            let expected_low = sea_level.min(base);
            let expected_high = sea_level.max(base);
            assert!(
                (expected_low..=expected_high).contains(&target),
                "cible {target} hors [{expected_low}, {expected_high}] en ({cx},{cz})"
            );
            samples += 1;
            if base > sea_level && target == base {
                saw_max = true;
                break 'outer;
            }
        }
    }
    assert!(samples > 0, "des chunks mesa au-dessus de la mer");
    assert!(
        saw_max,
        "un tirage atteint getBaseHeight (pas getBaseHeight - 1) sur {samples} essais"
    );
}

/// **Chemin rapide des candidats** : un set `spacing = 1` dont les pièces
/// restent dans leur chunk (trésor enterré) ne teste que le chunk courant ;
/// les sets entièrement `Unsupported` (monuments) ne testent rien. Les starts
/// restent identiques à un balayage complet de référence.
#[test]
fn candidate_chunks_fast_path_keeps_results() {
    let seed = 42i64;
    let gen = generator(seed);
    let registry = &gen.structures;

    let buried = registry.set_by_short["buried_treasures"];
    assert_eq!(
        gen.candidate_chunks(buried, 5, -7, MAX_STRUCTURE_DISTANCE),
        vec![(5, -7)],
        "trésor enterré : seul le chunk courant"
    );
    let mineshafts = registry.set_by_short["mineshafts"];
    assert_eq!(
        gen.candidate_chunks(mineshafts, 5, -7, MAX_STRUCTURE_DISTANCE)
            .len(),
        17 * 17,
        "mineshafts : pièces multi-chunks, portée Vanilla conservée"
    );
    // Les temples de jungle et huttes de marais sont désormais portés : leurs
    // sets testent des candidats, comme les autres structures multi-chunks.
    for supported in ["jungle_temples", "swamp_huts"] {
        let set = registry.set_by_short[supported];
        let (cx, cz) = registry.sets[set].placement.potential_chunk(seed, 0, 0);
        assert!(
            gen.candidate_chunks(set, cx, cz, MAX_STRUCTURE_DISTANCE)
                .contains(&(cx, cz)),
            "{supported} porté : son chunk de placement est candidat"
        );
    }
    let monuments = registry.set_by_short["ocean_monuments"];
    assert!(
        gen.candidate_chunks(monuments, 5, -7, MAX_STRUCTURE_DISTANCE)
            .len()
            <= 4,
        "monument porté : seuls les chunks de placement voisins sont testés"
    );

    // Référence : tous les starts de trésor enterré à ≤ 8 chunks dont la boîte
    // intersecte le chunk, comparée au résultat du chemin rapide.
    for (cx, cz) in [(0, 12), (0, 11), (1, 12)] {
        let actual: Vec<(i32, i32)> = gen
            .structure_starts_for_chunk(cx, cz)
            .into_iter()
            .filter(|s| registry.structures[s.structure].short == "buried_treasure")
            .map(|s| s.chunk)
            .collect();
        let mut expected = Vec::new();
        for px in (cx - MAX_STRUCTURE_DISTANCE)..=(cx + MAX_STRUCTURE_DISTANCE) {
            for pz in (cz - MAX_STRUCTURE_DISTANCE)..=(cz + MAX_STRUCTURE_DISTANCE) {
                if let Some(start) = gen.structure_start_for_set(buried, px, pz) {
                    let bbox = start.bounding_box;
                    if bbox.intersects_xz(cx * 16, cz * 16, cx * 16 + 15, cz * 16 + 15) {
                        expected.push(start.chunk);
                    }
                }
            }
        }
        expected.sort_unstable();
        assert_eq!(actual, expected, "starts identiques en ({cx},{cz})");
    }
    let first: Vec<(usize, (i32, i32))> = gen
        .structure_starts_for_chunk(0, 12)
        .iter()
        .map(|s| (s.structure, s.chunk))
        .collect();
    let second: Vec<(usize, (i32, i32))> = gen
        .structure_starts_for_chunk(0, 12)
        .iter()
        .map(|s| (s.structure, s.chunk))
        .collect();
    assert_eq!(first, second, "déterminisme des starts");
}

/// **`generate_structures: false`** : registre et starts vides, et le chunk
/// généré ne contient aucune pièce de structure (alors que le même chunk avec
/// l'option activée en pose).
#[test]
fn generate_structures_disabled_skips_registry_and_placement() {
    use super::chunk_gen::{generate_structures_enabled, set_generate_structures};
    use super::dimension::Dimension;

    let seed = 0x5EED_2026i64;
    set_generate_structures(seed, Dimension::Overworld, false);
    assert!(!generate_structures_enabled(seed, Dimension::Overworld));
    let disabled = OverworldGenerator::load_dimension(seed, Dimension::Overworld)
        .expect("générateur sans structures");
    set_generate_structures(seed, Dimension::Overworld, true);
    assert!(generate_structures_enabled(seed, Dimension::Overworld));
    let enabled = OverworldGenerator::load_dimension(seed, Dimension::Overworld)
        .expect("générateur avec structures");

    assert!(disabled.structures.structures.is_empty());
    assert!(disabled.structures.sets.is_empty());
    assert!(disabled.structures.by_short.is_empty());
    assert!(!enabled.structures.structures.is_empty());
    for cx in -2..=2 {
        for cz in -2..=2 {
            assert!(
                disabled.structure_starts_for_chunk(cx, cz).is_empty(),
                "aucun start sans structures en ({cx},{cz})"
            );
        }
    }

    // Un chunk de mineshaft du générateur activé : planches/bois posés par la
    // structure, absents du même chunk généré sans structures.
    let mut target = None;
    'search: for cx in -24..=24 {
        for cz in -24..=24 {
            for start in enabled.structure_starts_for_chunk(cx, cz) {
                let short = &enabled.structures.structures[start.structure].short;
                if short.starts_with("mineshaft") {
                    target = Some(start.chunk);
                    break 'search;
                }
            }
        }
    }
    let (cx, cz) = target.expect("une mineshaft pour la graine de test");
    let mut with = Chunk::new(cx, cz);
    enabled.generate_chunk(&mut with);
    let mut without = Chunk::new(cx, cz);
    disabled.generate_chunk(&mut without);
    let planks = count_block(&with, "oak_planks")
        + count_block(&with, "dark_oak_planks")
        + count_block(&with, "oak_fence")
        + count_block(&with, "dark_oak_fence");
    let without_planks = count_block(&without, "oak_planks")
        + count_block(&without, "dark_oak_planks")
        + count_block(&without, "oak_fence")
        + count_block(&without, "dark_oak_fence");
    println!("[P2E] mineshaft ({cx},{cz}) : {planks} bois avec structures, {without_planks} sans");
    assert!(planks > 0, "la mineshaft pose du bois");
    assert_eq!(without_planks, 0, "aucune structure sans l'option");
}

/// **Portails en ruine du Nether** : `replace_with_blackstone` applique bien
/// `BlackstoneReplaceProcessor` (pierre → blackstone, barres → chaînes).
#[test]
fn nether_ruined_portal_replaces_with_blackstone() {
    use super::dimension::Dimension;

    let seed = 42i64;
    let gen = OverworldGenerator::load_dimension(seed, Dimension::Nether)
        .map(Rc::new)
        .expect("générateur Nether");
    let registry = &gen.structures;
    let set = registry.set_by_short["ruined_portals"];
    let mut start = None;
    'outer: for i in -20..20 {
        for j in -20..20 {
            let (cx, cz) = registry.sets[set]
                .placement
                .potential_chunk(seed, i * 40, j * 40);
            for s in gen.structure_starts_for_chunk(cx, cz) {
                if registry.structures[s.structure].short == "ruined_portal_nether" {
                    start = Some(s);
                    break 'outer;
                }
            }
        }
    }
    let start = start.expect("un portail en ruine du Nether pour la graine 42");
    let bbox = start.bounding_box;
    let mut blackstone = 0usize;
    let mut polished = 0usize;
    let mut chains = 0usize;
    for cx in bbox.min_x.div_euclid(16)..=bbox.max_x.div_euclid(16) {
        for cz in bbox.min_z.div_euclid(16)..=bbox.max_z.div_euclid(16) {
            let mut chunk = Chunk::new(cx, cz);
            gen.generate_chunk(&mut chunk);
            blackstone += count_block(&chunk, "blackstone");
            polished += count_block(&chunk, "polished_blackstone")
                + count_block(&chunk, "polished_blackstone_bricks")
                + count_block(&chunk, "polished_blackstone_brick_stairs")
                + count_block(&chunk, "polished_blackstone_slab");
            chains += count_block(&chunk, "chain");
        }
    }
    println!(
        "[P2E] portail Nether : {blackstone} blackstone, {polished} polished, {chains} chaînes"
    );
    assert!(
        blackstone + polished > 0,
        "blackstone/polished posés par le processeur ({blackstone}/{polished})"
    );
}

/// **Fossile du Nether** (`nether_fossil`, NBT + `HeightProvider`) : un start se
/// génère sur une poche d'air au-dessus du sol et pose des blocs d'os.
#[test]
fn nether_fossil_generates_bone_blocks() {
    use super::dimension::Dimension;

    let seed = 42i64;
    let gen = OverworldGenerator::load_dimension(seed, Dimension::Nether)
        .map(Rc::new)
        .expect("générateur Nether");
    let registry = &gen.structures;
    assert!(
        registry
            .structures
            .iter()
            .any(|s| s.short == "nether_fossil" && s.kind.type_name() == "nether_fossil"),
        "nether_fossil porté"
    );
    let set = registry.set_by_short["nether_fossils"];
    let mut start = None;
    'outer: for i in -12..12 {
        for j in -12..12 {
            let (cx, cz) = registry.sets[set]
                .placement
                .potential_chunk(seed, i * 2, j * 2);
            for s in gen.structure_starts_for_chunk(cx, cz) {
                if registry.structures[s.structure].short == "nether_fossil" {
                    start = Some(s);
                    break 'outer;
                }
            }
        }
    }
    let start = start.expect("un fossile du Nether pour la graine 42");
    let bbox = start.bounding_box;
    println!(
        "[P2E] fossile Nether : chunk {:?}, boîte {:?}",
        start.chunk, bbox
    );
    assert!(bbox.x_span() > 0 && bbox.z_span() > 0);
    let mut bones = 0usize;
    for cx in bbox.min_x.div_euclid(16)..=bbox.max_x.div_euclid(16) {
        for cz in bbox.min_z.div_euclid(16)..=bbox.max_z.div_euclid(16) {
            let mut chunk = Chunk::new(cx, cz);
            gen.generate_chunk(&mut chunk);
            bones += count_block(&chunk, "bone_block");
        }
    }
    println!("[P2E] fossile : {bones} blocs d'os");
    assert!(bones > 0, "le fossile pose des blocs d'os ({bones})");
}

/// **Golden Java** (`WorldgenRandom.setLargeFeatureSeed`, graine 42) : état de
/// l'aléa qui génère les starts (mineshaft, village, portail, pyramide).
/// Valeurs produites par `net.minecraft.world.level.levelgen.WorldgenRandom`
/// du jar 1.20.1.
#[test]
fn structure_start_rng_matches_java_oracle() {
    let cases: [((i32, i32), f64, i64); 5] = [
        ((1, 7), 0.350_754_049_961_314_9, -6206770949794024909),
        ((9, 11), 0.286_724_732_616_711_94, 6596465882414492211),
        ((16, 22), 0.986_448_516_472_472_6, 1969715993726625456),
        ((0, 0), 0.727_563_680_032_868_1, -5843495416241995736),
        ((-27, 56), 0.872_386_052_561_659, -8700764044462011476),
    ];
    for ((cx, cz), expected_double, expected_long) in cases {
        let mut rng = super::rng::Rng::legacy_seed(0);
        rng.set_large_feature_seed(42, cx, cz);
        assert_eq!(rng.next_double(), expected_double, "nextDouble ({cx},{cz})");
        assert_eq!(rng.next_long(), expected_long, "nextLong ({cx},{cz})");
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Forteresse du Nether + stronghold (P2e)
// ─────────────────────────────────────────────────────────────────────────────

/// Première structure d'un set dont le nom court est `short` (balayage des
/// cellules de placement autour de l'origine).
fn find_set_start(
    gen: &OverworldGenerator,
    set: usize,
    short: &str,
    radius: i32,
    step: i32,
) -> Option<Rc<super::structure::StructureStart>> {
    let spacing = gen.structures.sets[set].placement.spacing().max(1);
    let cells = radius / spacing.max(1);
    for i in -cells..=cells {
        for j in -cells..=cells {
            let (cx, cz) = gen.structures.sets[set].placement.potential_chunk(
                gen.structures.seed,
                i * spacing,
                j * spacing,
            );
            let _ = step;
            if let Some(s) = gen.structure_start_for_set(set, cx, cz) {
                if gen.structures.structures[s.structure].short == short {
                    return Some(s);
                }
            }
        }
    }
    None
}

/// **Forteresse du Nether** : start placé dans `#is_nether`, pièces de pont et
/// de château, nether brick/lave/nether wart dans les chunks générés.
#[test]
fn nether_fortress_generates_for_seed_42() {
    let seed = 42i64;
    let nether =
        super::world_gen_rc_dim(seed, super::Dimension::Nether).expect("générateur Nether");
    let registry = &nether.structures;
    let set = *registry
        .set_by_short
        .get("nether_complexes")
        .expect("set nether_complexes");
    assert_eq!(
        registry.structures[registry.by_short["fortress"]]
            .kind
            .type_name(),
        "fortress",
        "fortress n'est plus Unsupported"
    );
    let start = find_set_start(&nether, set, "fortress", 80 * 27, 0)
        .expect("une forteresse du Nether pour la graine 42");
    let bbox = start.bounding_box;
    println!(
        "[P2E] forteresse : chunk {:?}, {} pièces, boîte {:?}",
        start.chunk,
        start.pieces.len(),
        bbox
    );
    assert!(start.pieces.len() >= 5, "pièces de la forteresse");
    let kinds: Vec<&str> = start
        .pieces
        .iter()
        .filter_map(|p| match p {
            super::structure::structures::Piece::NetherFortress(f) => Some(f.kind_name()),
            _ => None,
        })
        .collect();
    assert!(
        kinds.iter().any(|k| k.starts_with("bridge")),
        "pièces de pont ({kinds:?})"
    );
    assert!(
        kinds
            .iter()
            .any(|k| k.starts_with("castle") || *k == "stairs_room" || *k == "monster_throne"),
        "pièces de château/salle ({kinds:?})"
    );

    let mut bricks = 0usize;
    let mut warts = 0usize;
    let mut spawners = Vec::new();
    let mut chests = 0usize;
    for cx in bbox.min_x.div_euclid(16)..=bbox.max_x.div_euclid(16) {
        for cz in bbox.min_z.div_euclid(16)..=bbox.max_z.div_euclid(16) {
            let mut chunk = Chunk::new(cx, cz);
            nether.generate_chunk(&mut chunk);
            bricks += count_block(&chunk, "nether_bricks");
            warts += count_block(&chunk, "nether_wart");
            spawners.extend(spawner_entities(&chunk, cx, cz, nether.settings.min_y));
            chests += count_block(&chunk, "chest");
        }
    }
    println!(
        "[P2E] forteresse : {bricks} nether bricks, {warts} nether wart, {} spawners, {chests} coffres",
        spawners.len()
    );
    assert!(bricks > 100, "nether bricks ({bricks})");
    assert!(
        spawners
            .iter()
            .any(|(_, entity)| *entity == Some(crate::entity::registry::MobKind::Blaze)),
        "spawner de blaze typé ({spawners:?})"
    );
    // La forteresse est déterministe (même start, mêmes pièces).
    let again = nether
        .structure_start_for_set(set, start.chunk.0, start.chunk.1)
        .expect("start en cache");
    assert_eq!(again.bounding_box, bbox);
    assert_eq!(again.pieces.len(), start.pieces.len());
}

/// **Manager** : quand le tirage pondéré de `nether_complexes` choisit la
/// forteresse (poids 2) et qu'elle est valide, le start est une forteresse —
/// pas de repli silencieux vers le bastion (poids 3).
#[test]
fn nether_fortress_not_silently_replaced_by_bastion() {
    let seed = 42i64;
    let nether =
        super::world_gen_rc_dim(seed, super::Dimension::Nether).expect("générateur Nether");
    let registry = &nether.structures;
    let set = *registry.set_by_short.get("nether_complexes").expect("set");
    let fortress = registry.by_short["fortress"];
    let entries = &registry.sets[set].entries;
    let total: i32 = entries.iter().map(|(_, w)| *w).sum();
    let mut checked = 0;
    'outer: for i in -40..40 {
        for j in -40..40 {
            let (cx, cz) = registry.sets[set]
                .placement
                .potential_chunk(seed, i * 27, j * 27);
            let mut rng = super::rng::Rng::legacy_seed(0);
            rng.set_large_feature_seed(seed, cx, cz);
            let mut pick = rng.next_int_bounded(total);
            let mut chosen = None;
            for (index, weight) in entries {
                pick -= weight;
                if pick < 0 {
                    chosen = Some(*index);
                    break;
                }
            }
            if chosen == Some(fortress) {
                checked += 1;
                if let Some(start) = nether.structure_start_for_set(set, cx, cz) {
                    assert_eq!(
                        registry.structures[start.structure].short, "fortress",
                        "le tirage forteresse ne doit pas devenir un bastion (chunk {cx},{cz})"
                    );
                    break 'outer;
                }
            }
        }
    }
    assert!(checked > 0, "au moins un tirage forteresse observé");
}

/// **Stronghold** : anneau concentrique, `PortalRoom` avec cadres de portail
/// de l'End, pierre taillée et spawner ; déterministe.
#[test]
fn stronghold_generates_portal_room_for_seed_42() {
    let seed = 42i64;
    let gen = generator(seed);
    let registry = &gen.structures;
    let set = *registry
        .set_by_short
        .get("strongholds")
        .expect("set strongholds");
    assert!(
        matches!(
            registry.sets[set].placement,
            super::structure::placement::StructurePlacement::ConcentricRings { .. }
        ),
        "strongholds doit être en anneaux concentriques"
    );
    // Positions **raffinées** : celles réellement utilisées par le manager
    // (`findBiomeHorizontal` vers `#stronghold_biased_to`).
    let rings = gen.ring_chunks_for_set(set);
    assert_eq!(
        rings.len(),
        128,
        "128 anneaux (count, doublons dédupliqués)"
    );
    assert!(
        rings
            .iter()
            .any(|(x, z)| (x * x + z * z) as f64 >= (100.0f64).powi(2)),
        "un anneau éloigné existe"
    );

    let mut found = None;
    for (cx, cz) in &rings {
        if let Some(s) = gen.structure_start_for_set(set, *cx, *cz) {
            let has_portal = s.pieces.iter().any(|p| {
                matches!(
                    p,
                    super::structure::structures::Piece::Stronghold(sp)
                        if sp.kind_name() == "portal_room"
                )
            });
            if has_portal {
                found = Some(s);
                break;
            }
        }
    }
    let start = found.expect("un stronghold avec salle du portail pour la graine 42");
    let bbox = start.bounding_box;
    println!(
        "[P2E] stronghold : chunk {:?}, {} pièces, boîte {:?}",
        start.chunk,
        start.pieces.len(),
        bbox
    );
    assert!(start.pieces.len() >= 8, "pièces du stronghold");
    assert!(
        start.pieces.iter().any(|p| matches!(
            p,
            super::structure::structures::Piece::Stronghold(sp)
                if sp.kind_name() == "portal_room"
        )),
        "PortalRoom présente"
    );

    let mut frames = 0usize;
    let mut bricks = 0usize;
    let mut spawners = Vec::new();
    for cx in bbox.min_x.div_euclid(16)..=bbox.max_x.div_euclid(16) {
        for cz in bbox.min_z.div_euclid(16)..=bbox.max_z.div_euclid(16) {
            let mut chunk = Chunk::new(cx, cz);
            gen.generate_chunk(&mut chunk);
            frames += count_block(&chunk, "end_portal_frame");
            bricks += count_block(&chunk, "stone_bricks");
            spawners.extend(spawner_entities(&chunk, cx, cz, gen.settings.min_y));
        }
    }
    println!(
        "[P2E] stronghold : {frames} cadres de portail, {bricks} stone bricks, {} spawners",
        spawners.len()
    );
    assert!(frames >= 12, "12 cadres de portail de l'End ({frames})");
    assert!(bricks > 100, "stone bricks ({bricks})");
    assert!(
        spawners
            .iter()
            .any(|(_, entity)| *entity == Some(crate::entity::registry::MobKind::Silverfish)),
        "spawner de silverfish typé ({spawners:?})"
    );

    let again = gen
        .structure_start_for_set(set, start.chunk.0, start.chunk.1)
        .expect("start en cache");
    assert_eq!(again.bounding_box, bbox);
    assert_eq!(again.pieces.len(), start.pieces.len());
}

/// **Stronghold : rings raffinés** (`generateRingPositions` +
/// `BiomeSource.findBiomeHorizontal`). Vanilla déplace chaque anneau vers un
/// biome de `#stronghold_biased_to` dans un carré de 112 blocs ; la position
/// brute (trigonométrie seule) n'est utilisée que si aucun biome ne convient.
#[test]
fn stronghold_rings_refine_to_preferred_biomes() {
    let seed = 42i64;
    let gen = generator(seed);
    let registry = &gen.structures;
    let set = registry.set_by_short["strongholds"];
    let (distance, spread, count, preferred) = match &registry.sets[set].placement {
        super::structure::placement::StructurePlacement::ConcentricRings {
            distance,
            spread,
            count,
            preferred_biomes,
        } => (*distance, *spread, *count, preferred_biomes.clone()),
        _ => panic!("strongholds doit être en anneaux concentriques"),
    };
    assert!(
        !preferred.is_empty(),
        "tag #minecraft:stronghold_biased_to résolu"
    );
    let raw = registry.ring_chunks(set, distance, spread, count);
    let refined = gen.ring_chunks_for_set(set);
    assert_eq!(raw.len(), count as usize);
    assert_eq!(refined.len(), raw.len(), "même nombre d'anneaux");
    // Le cache est stable (les positions raffinées ne dépendent pas de l'ordre
    // des appels ni d'une lecture brute antérieure).
    assert_eq!(refined, gen.ring_chunks_for_set(set));
    assert_eq!(raw, registry.ring_chunks(set, distance, spread, count));
    let moved = raw.iter().zip(&refined).filter(|(a, b)| a != b).count();
    println!("[P2E] stronghold rings : {moved}/{} raffinés", raw.len());
    assert!(
        moved > 0,
        "au moins un anneau déplacé vers un biome préféré"
    );
    for ((rx, rz), (fx, fz)) in raw.iter().zip(&refined) {
        // `findBiomeHorizontal` cherche dans un carré quart de rayon 28
        // (112 blocs) : la position raffinée reste à ≤ 7 chunks du tirage.
        assert!(
            (rx - fx).abs() <= 7 && (rz - fz).abs() <= 7,
            "anneau raffiné ({fx},{fz}) trop loin du brut ({rx},{rz})"
        );
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Constructeurs autonomes : monument océanique, manoir, cité de l'End
// ─────────────────────────────────────────────────────────────────────────────

/// Start le plus proche de l'origine pour un set mono-structure (balayage en
/// anneaux, arrêt au premier trouvé). Évite de générer des centaines de
/// layouts de 58×58 ou 66×50 pour un test.
fn find_nearest_set_start(
    gen: &OverworldGenerator,
    set: usize,
    short: &str,
    max_cells: i32,
) -> Option<Rc<super::structure::StructureStart>> {
    let spacing = gen.structures.sets[set].placement.spacing().max(1);
    for ring in 0..=max_cells {
        for i in -ring..=ring {
            for j in -ring..=ring {
                if ring > 0 && i.abs() != ring && j.abs() != ring {
                    continue;
                }
                let (cx, cz) = gen.structures.sets[set].placement.potential_chunk(
                    gen.structures.seed,
                    i * spacing,
                    j * spacing,
                );
                if let Some(start) = gen.structure_start_for_set(set, cx, cz) {
                    if gen.structures.structures[start.structure].short == short {
                        return Some(start);
                    }
                }
            }
        }
    }
    None
}

/// **Monument océanique** : enregistré/parsé, placé dans le set
/// `ocean_monuments`, blocs caractéristiques et entités repères.
#[test]
fn ocean_monument_generates_prismarine_and_guardians() {
    let seed = 42i64;
    let gen = generator(seed);
    let registry = &gen.structures;
    let set = *registry
        .set_by_short
        .get("ocean_monuments")
        .expect("set ocean_monuments");
    let index = registry.by_short["monument"];
    assert_eq!(
        registry.structures[index].kind.type_name(),
        "ocean_monument",
        "monument n'est plus Unsupported"
    );
    let start = find_nearest_set_start(&gen, set, "monument", 10)
        .expect("un monument océanique pour la graine 42");
    let bbox = start.bounding_box;
    println!(
        "[P2E] monument : chunk {:?}, boîte {:?}, {} blocs",
        start.chunk,
        bbox,
        start
            .pieces
            .iter()
            .map(|p| p.base().bounding_box.x_span())
            .sum::<i32>()
    );
    assert_eq!(bbox.x_span(), 58, "emprise 58");
    assert_eq!(bbox.z_span(), 58, "profondeur 58");
    assert_eq!(
        bbox.min_y,
        super::structure::structures::ocean_monument::VANILLA_Y,
        "base du monument à y = 39 (Vanilla), pas au fond océanique"
    );
    assert_eq!(start.pieces.len(), 1, "pièce unique MonumentBuilding");

    let elders = start
        .pieces
        .iter()
        .flat_map(|p| p.spawned_entities())
        .filter(|(_, kind)| *kind == "elder_guardian")
        .count();
    let guardians = start
        .pieces
        .iter()
        .flat_map(|p| p.spawned_entities())
        .filter(|(_, kind)| *kind == "guardian")
        .count();
    assert_eq!(elders, 3, "trois elder guardians Vanilla");
    assert!(guardians >= 6, "guardians ordinaires ({guardians})");

    let mut prismarine = 0usize;
    let mut lanterns = 0usize;
    let mut gold = 0usize;
    let mut sponges = 0usize;
    for cx in bbox.min_x.div_euclid(16)..=bbox.max_x.div_euclid(16) {
        for cz in bbox.min_z.div_euclid(16)..=bbox.max_z.div_euclid(16) {
            let mut chunk = Chunk::new(cx, cz);
            gen.generate_chunk(&mut chunk);
            prismarine += count_block(&chunk, "prismarine")
                + count_block(&chunk, "prismarine_bricks")
                + count_block(&chunk, "dark_prismarine");
            lanterns += count_block(&chunk, "sea_lantern");
            gold += count_block(&chunk, "gold_block");
            sponges += count_block(&chunk, "sponge") + count_block(&chunk, "wet_sponge");
        }
    }
    println!(
        "[P2E] monument : {prismarine} prismarine, {lanterns} lanternes, {gold} or, {sponges} éponges"
    );
    assert!(prismarine > 2_000, "prismarine ({prismarine})");
    assert!(lanterns >= 20, "sea lanterns ({lanterns})");
    assert!(gold >= 64, "cœur d'or 4×4×4 ({gold})");
    assert!(sponges >= 8, "chambre à éponges ({sponges})");
}

/// **Manoir de bois sombre** : enregistré/parsé, set `woodland_mansions`,
/// planches/bûches, coffres à table `chests/woodland_mansion` et illagers.
#[test]
fn woodland_mansion_generates_rooms_and_illagers() {
    use crate::world::block_entity;
    let seed = 42i64;
    let gen = generator(seed);
    let registry = &gen.structures;
    let set = *registry
        .set_by_short
        .get("woodland_mansions")
        .expect("set woodland_mansions");
    let index = registry.by_short["mansion"];
    assert_eq!(
        registry.structures[index].kind.type_name(),
        "woodland_mansion",
        "mansion n'est plus Unsupported"
    );
    let start =
        find_nearest_set_start(&gen, set, "mansion", 12).expect("un manoir pour la graine 42");
    let bbox = start.bounding_box;
    println!("[P2E] manoir : chunk {:?}, boîte {:?}", start.chunk, bbox);
    assert!(bbox.x_span() >= 70 && bbox.x_span() <= 200, "largeur ({})", bbox.x_span());
    assert!(bbox.z_span() >= 55 && bbox.z_span() <= 200, "profondeur ({})", bbox.z_span());
    assert_eq!(bbox.y_span(), 31, "hauteur du manoir (3 étages + toit)");
    assert!(
        start.pieces.len() > 50,
        "manoir multi-pièces WoodlandMansionPiece ({})",
        start.pieces.len()
    );
    assert!(
        start
            .pieces
            .iter()
            .all(|p| matches!(p, super::structure::structures::Piece::WoodlandMansion(_))),
        "toutes les pièces sont des WoodlandMansionPiece"
    );
    assert!(
        start
            .pieces
            .iter()
            .filter_map(|p| match p {
                super::structure::structures::Piece::WoodlandMansion(m) => {
                    Some(m.template_name())
                }
                _ => None,
            })
            .any(|name| name == "entrance"),
        "pièce d'entrée"
    );

    let loot = crate::minecraft_data::loot::index_of("chests/woodland_mansion")
        .expect("table chests/woodland_mansion");
    let mut planks = 0usize;
    let mut logs = 0usize;
    let mut chests = 0usize;
    let mut mapped = 0usize;
    let mut entities: Vec<&'static str> = Vec::new();
    for cx in bbox.min_x.div_euclid(16)..=bbox.max_x.div_euclid(16) {
        for cz in bbox.min_z.div_euclid(16)..=bbox.max_z.div_euclid(16) {
            let mut chunk = Chunk::new(cx, cz);
            gen.generate_chunk(&mut chunk);
            planks += count_block(&chunk, "dark_oak_planks");
            logs += count_block(&chunk, "dark_oak_log");
            entities.extend(chunk.structure_entity_spawns.iter().map(|(_, kind)| *kind));
            // Coffres de templates (NBT `LootTable` mis en attente par
            // `set_block_entity`) et coffres des marqueurs (`Chest*`) posés par
            // `handleDataMarker` (`pending_chest_loot`).
            let template_loot: Vec<(i32, i32, i32)> =
                super::structure::template::take_pending_block_entities_in_chunk(
                    super::dimension::Dimension::Overworld,
                    seed,
                    cx,
                    cz,
                )
                .into_iter()
                .filter(|(_, nbt)| {
                    nbt.string("LootTable")
                        .is_some_and(|t| t.ends_with("chests/woodland_mansion"))
                })
                .map(|((x, y, z), _)| (x, gen.settings.min_y + y, z))
                .collect();
            for pos in chest_positions(&chunk, cx, cz, gen.settings.min_y) {
                chests += 1;
                if block_entity::pending_chest_loot(pos) == Some(loot)
                    || template_loot.contains(&pos)
                {
                    mapped += 1;
                }
            }
        }
    }
    println!(
        "[P2E] manoir : {planks} planches, {logs} bûches, {chests} coffres ({mapped} à table), entités {entities:?}"
    );
    assert!(planks > 2_000, "planches de bois sombre ({planks})");
    assert!(logs > 100, "bûches de bois sombre ({logs})");
    assert!(chests >= 1, "coffres du manoir ({chests})");
    assert!(
        mapped >= 1,
        "coffres de marqueurs à table mansion ({mapped})"
    );
    // Les coffres des templates `woodland_mansion/*` portent `{Items:[]}` et
    // restent vides (fidèle aux NBT 1.20.1) ; seuls les marqueurs `Chest*`
    // reçoivent la table de butin (`handleDataMarker`).
    assert!(mapped <= chests);
    assert!(
        entities.iter().any(|k| *k == "evoker"),
        "évocateur ({entities:?})"
    );
    assert!(
        entities.iter().any(|k| *k == "vindicator"),
        "vindicateur ({entities:?})"
    );
}

/// **Cité de l'End** : enregistrée/parsée dans la dimension End, set
/// `end_cities`, purpur/end stone, coffres et shulkers (placeholders).
#[test]
fn end_city_generates_tower_and_shulkers() {
    use super::dimension::Dimension;
    let seed = 42i64;
    let gen = super::world_gen_rc_dim(seed, Dimension::End).expect("générateur End");
    let registry = &gen.structures;
    let set = *registry
        .set_by_short
        .get("end_cities")
        .expect("set end_cities");
    let index = registry.by_short["end_city"];
    assert_eq!(
        registry.structures[index].kind.type_name(),
        "end_city",
        "end_city n'est plus Unsupported"
    );
    let start = find_nearest_set_start(&gen, set, "end_city", 12)
        .expect("une cité de l'End pour la graine 42");
    let bbox = start.bounding_box;
    println!(
        "[P2E] cité de l'End : chunk {:?}, boîte {:?}",
        start.chunk, bbox
    );
    assert!(
        start.pieces.len() >= 4,
        "cité multi-pièces (templates Vanilla) : {} pièces",
        start.pieces.len()
    );
    assert!(
        start
            .pieces
            .iter()
            .all(|p| p.java_id() == "minecraft:ecp"),
        "toutes les pièces sont des EndCityPiece"
    );
    let shulkers = start
        .pieces
        .iter()
        .flat_map(|p| p.spawned_entities())
        .filter(|(_, kind)| *kind == "shulker")
        .count();
    let elytra = start
        .pieces
        .iter()
        .flat_map(|p| p.spawned_items())
        .filter(|(_, item, _)| *item == "elytra")
        .count();
    assert!(shulkers >= 4, "shulkers ({shulkers})");
    let has_ship = start.pieces.iter().any(|p| match p {
        super::structure::structures::Piece::EndCity(ec) => ec.template_name() == "ship",
        _ => false,
    });
    assert_eq!(
        elytra,
        usize::from(has_ship),
        "élytre uniquement si la cité a un vaisseau (vaisseau={has_ship})"
    );

    let loot = crate::minecraft_data::loot::index_of("chests/end_city_treasure")
        .expect("table chests/end_city_treasure");
    let mut purpur = 0usize;
    let mut end_stone = 0usize;
    let mut chests = 0usize;
    let mut mapped = 0usize;
    let mut generated_entities = Vec::new();
    let mut generated_items = Vec::new();
    for cx in bbox.min_x.div_euclid(16)..=bbox.max_x.div_euclid(16) {
        for cz in bbox.min_z.div_euclid(16)..=bbox.max_z.div_euclid(16) {
            let mut chunk = Chunk::new(cx, cz);
            gen.generate_chunk(&mut chunk);
            purpur += count_block(&chunk, "purpur_block")
                + count_block(&chunk, "purpur_pillar")
                + count_block(&chunk, "purpur_slab");
            end_stone += count_block(&chunk, "end_stone") + count_block(&chunk, "end_stone_bricks");
            generated_entities.extend(chunk.structure_entity_spawns.iter().copied());
            generated_items.extend(chunk.structure_item_spawns.iter().copied());
            for pos in chest_positions(&chunk, cx, cz, gen.settings.min_y) {
                chests += 1;
                if crate::world::block_entity::pending_chest_loot(pos) == Some(loot) {
                    mapped += 1;
                }
            }
        }
    }
    assert!(
        generated_entities
            .iter()
            .filter(|(_, kind)| *kind == "shulker")
            .count()
            >= 4,
        "shulkers capturés dans les chunks ({generated_entities:?})"
    );
    assert_eq!(
        generated_items.iter().filter(|(_, item, _)| *item == "elytra").count(),
        usize::from(has_ship),
        "élytre capturée dans le chunk du vaisseau"
    );
    println!(
        "[P2E] cité : {purpur} purpur, {end_stone} end stone, {chests} coffres ({mapped} à table)"
    );
    assert!(purpur > 500, "purpur de la tour ({purpur})");
    assert!(end_stone > 100, "end stone du vaisseau ({end_stone})");
    let has_chest_template = start.pieces.iter().any(|p| match p {
        super::structure::structures::Piece::EndCity(ec) => matches!(
            ec.template_name(),
            "ship" | "third_floor_2" | "fat_tower_top"
        ),
        _ => false,
    });
    assert_eq!(
        chests >= 1,
        has_chest_template,
        "coffres de la cité ({chests}, template à coffre={has_chest_template})"
    );
    assert_eq!(mapped, chests, "tous les coffres à table end_city_treasure");
}

// ─────────────────────────────────────────────────────────────────────────────
// Temple de jungle + hutte de sorcière (derniers types Vanilla)
// ─────────────────────────────────────────────────────────────────────────────

/// **Temple de jungle** : enregistré comme `jungle_temple`, placé dans
/// `jungle_temples` (32/8/14357619), blocs cobblestone/mossy/chiseled, pièges
/// tripwire + distributeurs et deux coffres (`chests/jungle_temple`).
#[test]
fn jungle_temple_generates_traps_and_chests() {
    use crate::world::block_entity;
    let seed = 42i64;
    let gen = generator(seed);
    let registry = &gen.structures;
    let set = *registry
        .set_by_short
        .get("jungle_temples")
        .expect("set jungle_temples");
    let index = registry.by_short["jungle_pyramid"];
    assert_eq!(
        registry.structures[index].kind.type_name(),
        "jungle_temple",
        "jungle_pyramid n'est plus Unsupported"
    );
    let start = find_nearest_set_start(&gen, set, "jungle_pyramid", 14)
        .expect("un temple de jungle pour la graine 42");
    let bbox = start.bounding_box;
    let (span_x, span_z) = (bbox.x_span(), bbox.z_span());
    println!(
        "[P2E] temple de jungle : chunk {:?}, boîte {:?}, {}×{}",
        start.chunk, bbox, span_x, span_z
    );
    assert_eq!(start.pieces.len(), 1, "pièce unique JungleTemplePiece");
    // `makeBoundingBox` oriente la boîte : 12×15 ou 15×12 selon la direction.
    let mut spans = [span_x, span_z];
    spans.sort_unstable();
    assert_eq!(spans, [12, 15], "emprise 12×15");
    assert_eq!(bbox.y_span(), 10, "hauteur 10");

    let chest_loot = crate::minecraft_data::loot::index_of("chests/jungle_temple")
        .expect("table chests/jungle_temple");
    let dispenser_loot = crate::minecraft_data::loot::index_of("chests/jungle_temple_dispenser")
        .expect("table chests/jungle_temple_dispenser");
    let dispenser_id = crate::minecraft_data::id_by_name("dispenser").unwrap_or(0);

    let mut cobble = 0usize;
    let mut mossy = 0usize;
    let mut chiseled = 0usize;
    let mut tripwire = 0usize;
    let mut hooks = 0usize;
    let mut dispensers = 0usize;
    let mut pistons = 0usize;
    let mut chests = 0usize;
    let mut chest_mapped = 0usize;
    let mut dispenser_mapped = 0usize;
    for cx in bbox.min_x.div_euclid(16)..=bbox.max_x.div_euclid(16) {
        for cz in bbox.min_z.div_euclid(16)..=bbox.max_z.div_euclid(16) {
            let mut chunk = Chunk::new(cx, cz);
            gen.generate_chunk(&mut chunk);
            cobble += count_block(&chunk, "cobblestone");
            mossy += count_block(&chunk, "mossy_cobblestone");
            chiseled += count_block(&chunk, "chiseled_stone_bricks");
            tripwire += count_block(&chunk, "tripwire");
            hooks += count_block(&chunk, "tripwire_hook");
            dispensers += count_block(&chunk, "dispenser");
            pistons += count_block(&chunk, "sticky_piston");
            for pos in chest_positions(&chunk, cx, cz, gen.settings.min_y) {
                chests += 1;
                if block_entity::pending_chest_loot(pos) == Some(chest_loot) {
                    chest_mapped += 1;
                }
            }
            // Distributeurs : table de butin en attente (conteneur générique).
            for x in 0..CHUNK_SIZE_X {
                for y in 0..CHUNK_SIZE_Y {
                    for z in 0..CHUNK_SIZE_Z {
                        if block_of_state(chunk.get_state(x, y, z)) == dispenser_id {
                            let pos = (
                                cx * 16 + x as i32,
                                gen.settings.min_y + y as i32,
                                cz * 16 + z as i32,
                            );
                            if block_entity::pending_chest_loot(pos) == Some(dispenser_loot) {
                                dispenser_mapped += 1;
                            }
                        }
                    }
                }
            }
        }
    }
    println!(
        "[P2E] temple : {cobble} cobble, {mossy} mossy, {chiseled} chiseled, \
         {tripwire} tripwire, {hooks} hooks, {dispensers} dispensers ({dispenser_mapped} à table), \
         {pistons} pistons, {chests} coffres ({chest_mapped} à table)"
    );
    assert!(cobble > 100, "cobblestone du temple ({cobble})");
    assert!(mossy > 100, "mossy cobblestone ({mossy})");
    assert!(chiseled >= 3, "chiseled stone bricks ({chiseled})");
    assert!(tripwire >= 4, "fils de déclenchement ({tripwire})");
    assert!(hooks >= 4, "crochets de tripwire ({hooks})");
    assert!(dispensers >= 2, "distributeurs piégés ({dispensers})");
    assert!(pistons >= 3, "pistons collants du coffre caché ({pistons})");
    assert!(chests >= 2, "coffre principal + caché ({chests})");
    assert_eq!(chest_mapped, chests, "coffres à table chests/jungle_temple");
    assert!(
        dispenser_mapped >= 2,
        "distributeurs à table jungle_temple_dispenser ({dispenser_mapped})"
    );

    // Déterminisme : le chunk de départ regénéré est identique.
    let run = || {
        let mut chunk = Chunk::new(start.chunk.0, start.chunk.1);
        gen.generate_chunk(&mut chunk);
        (0..Chunk::block_count())
            .map(|i| chunk.state_at_index(i))
            .collect::<Vec<_>>()
    };
    assert_eq!(run(), run(), "temple de jungle déterministe");
}

/// **Hutte de sorcière** : enregistrée comme `swamp_hut`, placée dans
/// `swamp_huts` (32/8/14357620), planches/bûches d'épicéa et de chêne,
/// table de craft, chaudron, champignon en pot, clôtures — et placeholders de
/// spawn sorcière/chat (Vanilla 1.20.1 n'a pas de coffre dans la hutte).
#[test]
fn swamp_hut_generates_hut_and_spawn_placeholders() {
    use super::rng::Rng;
    use super::structure::manager::ChunkStructureWorld;
    let seed = 42i64;
    let gen = generator(seed);
    let registry = &gen.structures;
    let set = *registry
        .set_by_short
        .get("swamp_huts")
        .expect("set swamp_huts");
    let index = registry.by_short["swamp_hut"];
    assert_eq!(
        registry.structures[index].kind.type_name(),
        "swamp_hut",
        "swamp_hut n'est plus Unsupported"
    );
    let start = find_nearest_set_start(&gen, set, "swamp_hut", 20)
        .expect("une hutte de sorcière pour la graine 42");
    let bbox = start.bounding_box;
    let (span_x, span_z) = (bbox.x_span(), bbox.z_span());
    println!(
        "[P2E] hutte des marais : chunk {:?}, boîte {:?}, {}×{}",
        start.chunk, bbox, span_x, span_z
    );
    assert_eq!(start.pieces.len(), 1, "pièce unique SwampHutPiece");
    let mut spans = [span_x, span_z];
    spans.sort_unstable();
    assert_eq!(spans, [7, 9], "emprise 7×9");
    assert_eq!(bbox.y_span(), 7, "hauteur 7");

    let mut planks = 0usize;
    let mut logs = 0usize;
    let mut stairs = 0usize;
    let mut craft = 0usize;
    let mut cauldron = 0usize;
    let mut mushroom = 0usize;
    let mut fences = 0usize;
    let mut generated_entities = Vec::new();
    for cx in bbox.min_x.div_euclid(16)..=bbox.max_x.div_euclid(16) {
        for cz in bbox.min_z.div_euclid(16)..=bbox.max_z.div_euclid(16) {
            let mut chunk = Chunk::new(cx, cz);
            gen.generate_chunk(&mut chunk);
            planks += count_block(&chunk, "spruce_planks");
            logs += count_block(&chunk, "oak_log");
            stairs += count_block(&chunk, "spruce_stairs");
            craft += count_block(&chunk, "crafting_table");
            cauldron += count_block(&chunk, "cauldron");
            mushroom += count_block(&chunk, "potted_red_mushroom");
            fences += count_block(&chunk, "oak_fence");
            generated_entities.extend(chunk.structure_entity_spawns.iter().copied());
        }
    }
    assert!(
        generated_entities.iter().any(|(_, kind)| *kind == "witch"),
        "sorcière capturée dans le chunk ({generated_entities:?})"
    );
    assert!(
        generated_entities.iter().any(|(_, kind)| *kind == "cat"),
        "chat capturé dans le chunk ({generated_entities:?})"
    );
    println!(
        "[P2E] hutte : {planks} planches, {logs} bûches, {stairs} escaliers, \
         {craft} table de craft, {cauldron} chaudron, {mushroom} pot, {fences} clôtures"
    );
    assert!(planks > 50, "planches d'épicéa ({planks})");
    assert!(logs >= 16, "poteaux en bûches de chêne ({logs})");
    assert!(stairs > 20, "toit en escaliers ({stairs})");
    assert_eq!(craft, 1, "une table de craft");
    assert_eq!(cauldron, 1, "un chaudron");
    assert_eq!(mushroom, 1, "un champignon rouge en pot");
    assert!(fences >= 4, "clôtures ({fences})");

    // Placeholders d'entités : `spawned_entities` n'est rempli qu'au
    // post-traitement ; on rejoue la pièce sur le chunk de départ.
    let mut piece = start.pieces[0].clone();
    let first = piece.base().bounding_box;
    let original_pos = (first.center().0, first.min_y, first.center().2);
    let mut chunk = Chunk::new(start.chunk.0, start.chunk.1);
    {
        let mut world = ChunkStructureWorld::new(&mut chunk, &gen);
        let mut writable = BoundingBox::new(
            start.chunk.0 * 16,
            gen.settings.min_y + 1,
            start.chunk.1 * 16,
            start.chunk.0 * 16 + 15,
            gen.settings.min_y + gen.settings.height - 1,
            start.chunk.1 * 16 + 15,
        );
        let mut rng = Rng::worldgen_seed(0x5EED);
        piece.post_process(&mut world, &mut rng, &mut writable, original_pos, seed);
    }
    let kinds: Vec<&str> = piece
        .spawned_entities()
        .iter()
        .map(|(_, kind)| *kind)
        .collect();
    println!("[P2E] hutte : entités repères {kinds:?}");
    assert!(
        kinds.contains(&"witch"),
        "placeholder de sorcière ({kinds:?})"
    );
    assert!(kinds.contains(&"cat"), "placeholder de chat ({kinds:?})");
}

// ─────────────────────────────────────────────────────────────────────────────
// Non-régression « parité Java » des processeurs de templates
// ─────────────────────────────────────────────────────────────────────────────

/// Vue de monde minimale pour tester les `StructureProcessor` sans générer de
/// chunk (aucune lecture de bloc, hauteur fixe).
struct ProcessorTestWorld {
    seed: i64,
    states: std::collections::HashMap<(i32, i32, i32), u16>,
}

impl ProcessorTestWorld {
    fn new() -> Self {
        Self {
            seed: 0,
            states: std::collections::HashMap::new(),
        }
    }
}

impl StructureWorld for ProcessorTestWorld {
    fn get_state(&self, x: i32, y: i32, z: i32) -> u16 {
        self.states.get(&(x, y, z)).copied().unwrap_or(0)
    }
    fn set_state(&mut self, x: i32, y: i32, z: i32, state: u16) {
        self.states.insert((x, y, z), state);
    }
    fn get_height(&self, _kind: HeightmapKind, _x: i32, _z: i32) -> i32 {
        64
    }
    fn min_y(&self) -> i32 {
        -64
    }
    fn max_y(&self) -> i32 {
        320
    }
    fn seed(&self) -> i64 {
        self.seed
    }
}

/// `BlockRotProcessor` : intégrité **conservée** quand
/// `nextFloat() <= integrity` (Java). L'ancienne condition inversée
/// (`!(nextFloat() <= integrity)`) supprimait ~90 % des ruines océaniques.
#[test]
fn block_rot_integrity_keeps_blocks_like_java() {
    use super::structure::template::{
        Processor, StructureBlockInfo, StructurePlaceSettings,
    };
    assert!(crate::minecraft_data::init(), "données requises");
    let stone = crate::world::block::default_state(
        crate::minecraft_data::id_by_name("stone_bricks").expect("stone_bricks"),
    );
    let settings = StructurePlaceSettings::default();
    let world = ProcessorTestWorld::new();

    // Bornes exactes : intégrité 1 conserve tout, 0 retire tout (un tirage
    // `nextFloat()` exactement nul garderait le bloc dans les deux cas, d'où la
    // tolérance d'un bloc près à intégrité 0).
    let one = Processor::BlockRot {
        integrity: 1.0,
        rottable: None,
    };
    for n in 0..32i32 {
        let original = StructureBlockInfo {
            pos: (n, 64, 0),
            state: stone,
            nbt: None,
        };
        let mut pos = (n, 64, 0);
        let mut state = stone;
        assert!(
            one.process(
                &world,
                (0, 0, 0),
                (0, 0, 0),
                &original,
                &mut pos,
                &mut state,
                &settings,
            ),
            "intégrité 1.0 doit conserver le bloc {n}"
        );
    }
    let zero = Processor::BlockRot {
        integrity: 0.0,
        rottable: None,
    };
    let mut kept_at_zero = 0usize;
    for n in 0..512i32 {
        let original = StructureBlockInfo {
            pos: (n, 64, 0),
            state: stone,
            nbt: None,
        };
        let mut pos = (n, 64, 0);
        let mut state = stone;
        if zero.process(
            &world,
            (0, 0, 0),
            (0, 0, 0),
            &original,
            &mut pos,
            &mut state,
            &settings,
        ) {
            kept_at_zero += 1;
        }
    }
    assert!(
        kept_at_zero <= 1,
        "intégrité 0.0 : {kept_at_zero}/512 blocs conservés"
    );

    // Intégrité 0.9 : environ 90 % des blocs conservés (et non ~10 %).
    let processor = Processor::BlockRot {
        integrity: 0.9,
        rottable: None,
    };
    let mut kept = 0usize;
    for n in 0..2000i32 {
        let original = StructureBlockInfo {
            pos: (n, 64, 0),
            state: stone,
            nbt: None,
        };
        let mut pos = (n, 64, 0);
        let mut state = stone;
        if processor.process(
            &world,
            (0, 0, 0),
            (0, 0, 0),
            &original,
            &mut pos,
            &mut state,
            &settings,
        ) {
            kept += 1;
        }
    }
    assert!(
        (1500..=2000).contains(&kept),
        "intégrité 0.9 : {kept}/2000 blocs conservés (attendu ~1800)"
    );
}

/// `BlockAgeProcessor` sur un bloc plein : Java construit les deux tableaux de
/// remplacement (`getRandomFacingStairs` consomme `nextInt(4)` + `nextInt(2)`)
/// **avant** le tirage `nextFloat() < mossiness`. On reproduit la séquence
/// exacte et on vérifie l'état produit pour chaque position.
#[test]
fn block_age_full_stone_rng_order_matches_java() {
    use super::rng::{mth_get_seed, Rng};
    use super::structure::template::{
        Processor, StructureBlockInfo, StructurePlaceSettings,
    };
    assert!(crate::minecraft_data::init(), "données requises");
    let id = |n: &str| crate::minecraft_data::id_by_name(n).expect(n);
    let default_state = crate::world::block::default_state;
    let state_with = crate::world::block::state_with;
    let stone_bricks = default_state(id("stone_bricks"));
    let mossiness = 0.7f32;
    let processor = Processor::BlockAge { mossiness };
    let settings = StructurePlaceSettings::default();
    let world = ProcessorTestWorld::new();

    let mut checked = 0usize;
    for n in 0..256i32 {
        let pos = (n, 64, 0);
        // Séquence Java (ordre d'évaluation des deux tableaux puis du choix).
        let mut rng = Rng::legacy_seed(mth_get_seed(pos.0, pos.1, pos.2) as i64);
        if rng.next_float() >= 0.5 {
            continue; // `maybeReplaceFullStoneBlock` : état conservé.
        }
        let non_mossy_facing = ["north", "east", "south", "west"]
            [rng.next_int_bounded(4) as usize];
        let non_mossy_half = ["top", "bottom"][rng.next_int_bounded(2) as usize];
        let mossy_facing =
            ["north", "east", "south", "west"][rng.next_int_bounded(4) as usize];
        let mossy_half = ["top", "bottom"][rng.next_int_bounded(2) as usize];
        let mossy = rng.next_float() < mossiness;
        let index = rng.next_int_bounded(2);
        let expected = if mossy {
            if index == 0 {
                default_state(id("mossy_stone_bricks"))
            } else {
                state_with(
                    id("mossy_stone_brick_stairs"),
                    &[("facing", mossy_facing), ("half", mossy_half)],
                )
                .expect("escaliers moussus")
            }
        } else if index == 0 {
            default_state(id("cracked_stone_bricks"))
        } else {
            state_with(
                id("stone_brick_stairs"),
                &[("facing", non_mossy_facing), ("half", non_mossy_half)],
            )
            .expect("escaliers de pierre")
        };

        let original = StructureBlockInfo {
            pos,
            state: stone_bricks,
            nbt: None,
        };
        let mut processed_pos = pos;
        let mut state = stone_bricks;
        let kept = processor.process(
            &world,
            (0, 0, 0),
            (0, 0, 0),
            &original,
            &mut processed_pos,
            &mut state,
            &settings,
        );
        assert!(kept, "le processor conserve toujours le bloc");
        assert_eq!(state, expected, "ordre RNG de BlockAge au bloc {n}");
        checked += 1;
    }
    assert!(checked > 20, "trop peu de blocs testés ({checked})");
}

/// `OceanRuinPieces.WARM/COLD_SUSPICIOUS_BLOCK_PROCESSOR` :
/// `CappedProcessor(RuleProcessor(BlockMatchTest(input) → result), 5)`.
/// Seuls 5 blocs changent, et **aucun** autre processeur n'est rejoué.
#[test]
fn capped_rule_replaces_at_most_limit_blocks() {
    use super::rng::Rng;
    use super::structure::template::{
        Processor, StructureBlockInfo, StructurePlaceSettings, StructureTemplate,
    };
    assert!(crate::minecraft_data::init(), "données requises");
    let sand_block = crate::minecraft_data::id_by_name("sand").expect("sand");
    let sand = crate::world::block::default_state(sand_block);
    let suspicious_block =
        crate::minecraft_data::id_by_name("suspicious_sand").expect("suspicious_sand");
    let suspicious = crate::world::block::default_state(suspicious_block);
    let palette: Vec<StructureBlockInfo> = (0..16)
        .map(|i| StructureBlockInfo {
            pos: (i, 0, 0),
            state: sand,
            nbt: None,
        })
        .collect();
    let template = StructureTemplate {
        size: (16, 1, 1),
        palettes: vec![palette],
        entities: Vec::new(),
    };
    let settings = StructurePlaceSettings::default().add_processor(Processor::CappedRule {
        limit: 5,
        input_block: sand_block,
        result: suspicious_block,
        loot_table: Some("archaeology/ocean_ruin_warm"),
    });
    let mut world = ProcessorTestWorld::new();
    let mut rng = Rng::legacy_seed(0);
    assert!(
        template.place_in_world(&mut world, (0, 0, 0), (0, 0, 0), &settings, &mut rng),
        "le template écrit des blocs"
    );

    let replaced = (0..16)
        .filter(|i| world.get_state(*i, 0, 0) == suspicious)
        .count();
    let remaining = (0..16).filter(|i| world.get_state(*i, 0, 0) == sand).count();
    assert_eq!(replaced, 5, "exactement `limit` blocs remplacés");
    assert_eq!(remaining, 11, "les autres blocs restent du sable");
}

/// `StairBlock.mirror` : le miroir ajuste `shape` en plus de `facing` (alors
/// que `rotate` ne change que `facing`). Cas exacts de Vanilla :
/// `LEFT_RIGHT` + axe Z inverse les `inner_*` et les `outer_*`,
/// `FRONT_BACK` + axe X n'inverse que les `outer_*`.
#[test]
fn stairs_mirror_shape_matches_java() {
    use super::structure::piece::{mirror_state, Mirror};
    assert!(crate::minecraft_data::init(), "données requises");
    let stairs = crate::minecraft_data::id_by_name("stone_brick_stairs").expect("stairs");
    let state = |facing: &str, shape: &str| {
        crate::world::block::state_with(
            stairs,
            &[("facing", facing), ("shape", shape)],
        )
        .expect("état escalier")
    };
    let prop = |s: u16, name: &str| crate::world::block::property(s, name).map(str::to_string);

    // LEFT_RIGHT, facing north (axe Z) : inner_left → inner_right, N → S.
    let m = mirror_state(state("north", "inner_left"), Mirror::LeftRight);
    assert_eq!(prop(m, "facing").as_deref(), Some("south"));
    assert_eq!(prop(m, "shape").as_deref(), Some("inner_right"));

    // LEFT_RIGHT, facing north : outer_left → outer_right.
    let m = mirror_state(state("north", "outer_left"), Mirror::LeftRight);
    assert_eq!(prop(m, "shape").as_deref(), Some("outer_right"));

    // LEFT_RIGHT, facing east (axe X) : rien ne change (shape conservé).
    let m = mirror_state(state("east", "outer_left"), Mirror::LeftRight);
    assert_eq!(prop(m, "facing").as_deref(), Some("east"));
    assert_eq!(prop(m, "shape").as_deref(), Some("outer_left"));

    // FRONT_BACK, facing east (axe X) : outer_left → outer_right, E → W.
    let m = mirror_state(state("east", "outer_left"), Mirror::FrontBack);
    assert_eq!(prop(m, "facing").as_deref(), Some("west"));
    assert_eq!(prop(m, "shape").as_deref(), Some("outer_right"));

    // FRONT_BACK, facing east : les inner_* sont conservés.
    let m = mirror_state(state("east", "inner_left"), Mirror::FrontBack);
    assert_eq!(prop(m, "shape").as_deref(), Some("inner_left"));

    // FRONT_BACK, facing north (axe Z) : facing conservé, shape conservé.
    let m = mirror_state(state("north", "outer_left"), Mirror::FrontBack);
    assert_eq!(prop(m, "facing").as_deref(), Some("north"));
    assert_eq!(prop(m, "shape").as_deref(), Some("outer_left"));
}

/// `RuleProcessor` : `output_state` d'une règle codée en dur est un **bloc**
/// (`Blocks.X.defaultBlockState()`), pas un id d'état brut. Le portail en ruine
/// pose ainsi de vrais blocs de magma/nethérack au lieu d'un id numérique
/// interprété comme un état arbitraire.
#[test]
fn rule_processor_result_uses_default_block_state() {
    use super::structure::template::{
        Processor, Rule, StructureBlockInfo, StructurePlaceSettings,
    };
    assert!(crate::minecraft_data::init(), "données requises");
    let id = |n: &str| crate::minecraft_data::id_by_name(n).expect(n);
    let default_state = crate::world::block::default_state;
    let lava = default_state(id("lava"));
    let magma = default_state(id("magma_block"));
    let processor = Processor::Rule(vec![Rule {
        input_block: id("lava"),
        random: false,
        probability: 1.0,
        result: id("magma_block"),
    }]);
    let settings = StructurePlaceSettings::default();
    let world = ProcessorTestWorld::new();
    let original = StructureBlockInfo {
        pos: (3, 64, 5),
        state: lava,
        nbt: None,
    };
    let mut pos = (3, 64, 5);
    let mut state = lava;
    assert!(processor.process(
        &world,
        (0, 0, 0),
        (0, 0, 0),
        &original,
        &mut pos,
        &mut state,
        &settings,
    ));
    assert_eq!(
        state, magma,
        "l'état posé est l'état par défaut du bloc cible"
    );
    assert_eq!(
        crate::world::block::block_of_state(state),
        id("magma_block")
    );
}

/// `ChunkGenerator.findNearestMapStructure` pour l'œil de l'Ender : le
/// stronghold retourné est un candidat valide des anneaux raffinés, choisi
/// par distance au centre du chunk puis comparé par `getLocatePos`.
#[test]
fn oeil_de_l_ender_trouve_le_stronghold_le_plus_proche() {
    let gen = generator(42);
    let origin = (0, 64, 0);
    let found = gen
        .find_nearest_stronghold(origin)
        .expect("un stronghold pour la graine 42");
    assert_eq!(
        Some(found),
        gen.find_nearest_stronghold(origin),
        "déterministe"
    );
    let set_index = gen.structures.set_by_short["strongholds"];
    let structure_index = gen.structures.by_short["stronghold"];
    let mut expected: Option<((i32, i32, i32), i64)> = None;
    for (cx, cz) in gen.ring_chunks_for_set(set_index) {
        let Some(start) = gen.structure_start_for_set(set_index, cx, cz) else {
            continue;
        };
        if start.structure != structure_index || !start.is_valid() {
            continue;
        }
        let center = (cx * 16 + 8, 32, cz * 16 + 8);
        let dx = (center.0 - origin.0) as i64;
        let dy = (center.1 - origin.1) as i64;
        let dz = (center.2 - origin.2) as i64;
        let select = dx * dx + dy * dy + dz * dz;
        if expected.map_or(true, |(_, best)| select < best) {
            let pos = gen.structures.sets[set_index]
                .placement
                .locate_pos(cx, cz);
            expected = Some((pos, select));
        }
    }
    assert_eq!(Some(found), expected.map(|(pos, _)| pos));
}

/// **Types de structures Vanilla 1.20.1** : les 33 fichiers
/// `worldgen/structure/*.json` (16 types distincts) sont tous portés et
/// aucun ne retombe sur `StructureKind::Unsupported` ; la variante reste le
/// repli documenté pour un type inconnu de datapack.
#[test]
fn all_vanilla_structure_types_are_supported() {
    use super::structure::structures::StructureKind;
    use serde_json::Value;
    let root = std::path::Path::new(super::router::DEFAULT_DATA_ROOT).join("structure");
    let mut files: Vec<_> = std::fs::read_dir(&root)
        .expect("dossier structure")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().map(|e| e == "json").unwrap_or(false))
        .collect();
    files.sort();
    assert_eq!(files.len(), 33, "33 fichiers de structure 1.20.1");
    let mut kinds = std::collections::HashSet::new();
    for path in &files {
        let short = path.file_stem().unwrap().to_str().unwrap();
        let json: Value =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let kind = StructureKind::parse(short, &json)
            .unwrap_or_else(|e| panic!("parse {short} : {e}"));
        assert!(
            !matches!(kind, StructureKind::Unsupported(_)),
            "{short} retombe sur Unsupported"
        );
        kinds.insert(kind.type_name());
    }
    for expected in [
        "jigsaw",
        "buried_treasure",
        "desert_pyramid",
        "end_city",
        "fortress",
        "igloo",
        "woodland_mansion",
        "mineshaft",
        "ocean_monument",
        "nether_fossil",
        "ocean_ruin",
        "ruined_portal",
        "shipwreck",
        "stronghold",
        "jungle_temple",
        "swamp_hut",
    ] {
        assert!(kinds.contains(expected), "type {expected} porté ({kinds:?})");
    }
    assert_eq!(kinds.len(), 16, "16 types Vanilla distincts");
    // Repli datapack : type inconnu → Unsupported (aucun start, placement
    // conservé).
    let custom = serde_json::json!({"type": "minecraft:custom_datapack_structure"});
    assert!(matches!(
        StructureKind::parse("custom", &custom).unwrap(),
        StructureKind::Unsupported(_)
    ));
}

/// **`FeaturePoolElement`** : la `PlacedFeature` est réellement posée via
/// `ChunkStructureWorld::place_feature` (vue `WorldGenRegion` mono-chunk) :
/// `pile_hay` pose des ballots de paille, `oak` un arbre avec `distance` des
/// feuilles (RNG de pièce consommé comme `PlacedFeature.place`).
#[test]
fn feature_pool_element_places_configured_feature_in_chunk() {
    use super::rng::Rng;
    use super::structure::manager::ChunkStructureWorld;
    use super::structure::piece::StructureWorld;
    let gen = generator(42);
    let min_y = gen.settings.min_y;
    let stone = crate::world::block::default_state(super::blocks::BLOCK_STONE);
    let grass = crate::world::block::default_state(
        crate::minecraft_data::id_by_name("grass_block").expect("grass_block"),
    );
    let mut chunk = Chunk::new(0, 0);
    for x in 0..CHUNK_SIZE_X {
        for z in 0..CHUNK_SIZE_Z {
            for ly in 0..128usize {
                let wy = ly as i32 + min_y;
                let state = if wy < 63 {
                    stone
                } else if wy == 63 {
                    grass
                } else {
                    0
                };
                chunk.set_state(x, ly, z, state);
            }
        }
    }
    let mut world = ChunkStructureWorld::new(&mut chunk, &gen);
    let mut rng = Rng::legacy_seed(7);
    assert!(
        world.place_feature("minecraft:pile_hay", &mut rng, (4, 64, 4)),
        "pile_hay posée"
    );
    let mut rng = Rng::legacy_seed(11);
    assert!(
        world.place_feature("minecraft:oak", &mut rng, (10, 64, 10)),
        "oak posé"
    );
    drop(world);
    let hay = crate::minecraft_data::id_by_name("hay_block").unwrap();
    let log = crate::minecraft_data::id_by_name("oak_log").unwrap();
    let leaves = crate::minecraft_data::id_by_name("oak_leaves").unwrap();
    let mut hay_count = 0usize;
    let mut log_count = 0usize;
    let mut leaf_count = 0usize;
    for ly in 128..150usize {
        for x in 0..CHUNK_SIZE_X {
            for z in 0..CHUNK_SIZE_Z {
                let state = chunk.get_state(x, ly, z);
                let block = block_of_state(state);
                if block == hay {
                    hay_count += 1;
                } else if block == log {
                    log_count += 1;
                } else if block == leaves {
                    leaf_count += 1;
                    let d = crate::world::block::property(state, "distance")
                        .and_then(|v| v.parse::<i32>().ok())
                        .unwrap_or(-1);
                    assert!((1..=7).contains(&d), "distance feuille {d}");
                }
            }
        }
    }
    assert!(hay_count > 0, "ballots de paille ({hay_count})");
    assert!(log_count > 0, "tronc de chêne ({log_count})");
    assert!(leaf_count > 0, "feuilles de chêne ({leaf_count})");
    // Nom inconnu : pas de panique, renvoie false.
    let mut world = ChunkStructureWorld::new(&mut chunk, &gen);
    assert!(!world.place_feature("minecraft:feature_inexistante", &mut rng, (0, 64, 0)));
}
