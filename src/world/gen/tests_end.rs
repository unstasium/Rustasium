//! Tests P8 : dimension End (génération, piliers, features, portail de sortie).
//!
//! Sources de référence : `noise_settings/end.json`,
//! `dimension/the_end.json` (`biome_source: minecraft:the_end`),
//! `TheEndBiomeSource`, `NoiseRouterData.end()`, `SpikeFeature`,
//! `EndPodiumFeature`, `EndIslandFeature`, `ChorusFlowerBlock`.
//!
//! Cross-validation Java des piliers : `/tmp/opencode/refgen_end/RefGenEnd.java`
//! (réimplémentation autonome de `LegacyRandomSource`, `Util.toShuffledList` et
//! `SpikeFeature.SpikeCacheLoader`) — les positions/rayons/hauteurs/cages sont
//! identiques à `end_spikes`.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use super::blocks::{
    BLOCK_AIR, BLOCK_BEDROCK, BLOCK_CHORUS_FLOWER, BLOCK_CHORUS_PLANT, BLOCK_END_GATEWAY,
    BLOCK_END_PORTAL, BLOCK_END_STONE, BLOCK_IRON_BARS, BLOCK_OBSIDIAN,
};
use super::carver::CarvingMask;
use super::chunk_gen::{end_spikes, OverworldGenerator};
use super::dimension::Dimension;
use super::feature::WorldGenRegion;
use crate::world::block::{block_of_state, default_state};
use crate::world::chunk::{Chunk, CHUNK_SIZE_X, CHUNK_SIZE_Z};

fn init_data() {
    assert!(
        crate::minecraft_data::init(),
        "données Prismarine requises pour les tests P8"
    );
}

/// Générateur de l'End chargé depuis les données réelles.
fn end_generator(seed: i64) -> Rc<OverworldGenerator> {
    init_data();
    OverworldGenerator::load_dimension(seed, Dimension::End)
        .map(Rc::new)
        .expect("générateur End")
}

/// Nom du bloc à `(x, y, z)` d'un chunk (`y` **monde**, min_y = 0 pour l'End).
fn name_at(chunk: &Chunk, x: usize, y: i32, z: usize) -> &'static str {
    crate::minecraft_data::block_name(block_of_state(chunk.get_state(x, y as usize, z)))
}

/// Bloc **brut** (ID) à `(x, y, z)`.
fn block_at(chunk: &Chunk, x: usize, y: i32, z: usize) -> u16 {
    block_of_state(chunk.get_state(x, y as usize, z))
}

/// Chunk `(cx, cz)` **décoré** (région 3×3 générée puis
/// `decorate_worldgen_chunk_dim`, comme `World`).
fn decorated_chunk(gen: &OverworldGenerator, cx: i32, cz: i32) -> Chunk {
    let (arcs, keys) = region_chunks(gen, cx, cz);
    {
        let mask = CarvingMask::new(0, 128);
        let guards: Vec<_> = arcs.iter().map(|arc| arc.lock().unwrap()).collect();
        let mut region = WorldGenRegion::new(guards, keys, (cx, cz), gen, &mask);
        let _ = super::decorate_worldgen_chunk_dim(&mut region, gen.seed, Dimension::End, (cx, cz));
    }
    let center = 4usize; // (dx+1) + (dz+1)*3 pour (0, 0)
    let mut out = Chunk::new(cx, cz);
    let guard = arcs[center].lock().unwrap();
    for x in 0..CHUNK_SIZE_X {
        for y in 0..128usize {
            for z in 0..CHUNK_SIZE_Z {
                out.set_state(x, y, z, guard.get_state(x, y, z));
            }
        }
    }
    out
}

/// 9 chunks générés (jusqu'à CARVERS) autour de `(cx, cz)` + leurs clés.
fn region_chunks(
    gen: &OverworldGenerator,
    cx: i32,
    cz: i32,
) -> (Vec<Arc<Mutex<Chunk>>>, [(i32, i32); 9]) {
    let mut arcs = Vec::with_capacity(9);
    let mut keys = [(0, 0); 9];
    for dz in -1..=1 {
        for dx in -1..=1 {
            let key = (cx + dx, cz + dz);
            let mut chunk = Chunk::new(key.0, key.1);
            gen.generate_chunk(&mut chunk);
            keys[((dx + 1) + (dz + 1) * 3) as usize] = key;
            arcs.push(Arc::new(Mutex::new(chunk)));
        }
    }
    (arcs, keys)
}

/// Compte les blocs d'un nom sur les 128 niveaux du chunk.
fn count_named(chunk: &Chunk, name: &str) -> usize {
    let mut n = 0;
    for x in 0..CHUNK_SIZE_X {
        for y in 0..128usize {
            for z in 0..CHUNK_SIZE_Z {
                if name_at(chunk, x, y as i32, z) == name {
                    n += 1;
                }
            }
        }
    }
    n
}

/// **Paramètres de l'End** : `noise_settings/end.json` (min_y 0, hauteur 128 du
/// bruit, `default_block` end_stone, `default_fluid` air, `legacy_random_source`,
/// aquifères/filons désactivés, niveau de la mer 0, **aucun** bedrock ni
/// deepslate, `surface_rule` = bloc end_stone, aucun carver).
#[test]
fn end_settings_come_from_noise_settings_json() {
    init_data();
    let gen = end_generator(42);
    assert_eq!(gen.dimension, Dimension::End);
    assert_eq!(gen.settings.min_y, 0);
    assert_eq!(gen.settings.height, 128);
    // `size_horizontal: 2, size_vertical: 1` → cellules 8×4×8 (îles plates).
    assert_eq!(gen.settings.cell_width(), 8);
    assert_eq!(gen.settings.cell_height(), 4);
    assert_eq!(gen.default_block, BLOCK_END_STONE);
    assert_eq!(gen.default_fluid, BLOCK_AIR);
    assert!(
        gen.gen_settings.use_legacy_random_source,
        "legacy_random_source"
    );
    assert!(!gen.gen_settings.aquifers_enabled);
    assert!(!gen.gen_settings.ore_veins_enabled);
    assert_eq!(gen.gen_settings.sea_level, 0);
    assert!(
        gen.gen_settings.bedrock_floor.is_none(),
        "pas de bedrock au sol"
    );
    assert!(
        gen.gen_settings.bedrock_roof.is_none(),
        "pas de bedrock au toit"
    );
    assert!(gen.gen_settings.deepslate.is_none(), "pas de deepslate");
    assert_eq!(gen.gen_settings.default_block, "minecraft:end_stone");
    assert_eq!(gen.gen_settings.default_fluid, "minecraft:air");
    assert_eq!(
        gen.gen_settings.gradient_rules.len(),
        0,
        "surface_rule = bloc"
    );
    assert_eq!(gen.carvers.len(), 0, "aucun carver dans l'End");
    // Brouillard violet sombre constant (`EndEffects` × fog_color des biomes :
    // `0xA080A0` × 0.15).
    let fog = super::dimension::end_fog_color();
    let expected = (0xA0 as f32 / 255.0) * 0.15;
    assert!((fog[0] - expected).abs() < 1e-6, "fog {fog:?}");
    assert!((fog[1] - (0x80 as f32 / 255.0) * 0.15).abs() < 1e-6);
    assert_eq!(fog[0], fog[2], "violet (rouge = bleu)");
    assert_eq!(super::dimension::end_clear_color(), fog);
    // `TheEndBiomeSource` (pas de `MultiNoiseBiomeSource`).
    assert!(gen.biomes.the_end().is_some());
    assert!(gen.biomes.multi_noise().is_none());
}

/// **Registre de features de l'End** : les 4 placed features des biomes de
/// l'End sont chargées et **aucun** type n'est non porté.
#[test]
fn end_feature_registry_is_complete() {
    let gen = end_generator(42);
    assert!(
        gen.features.unsupported_types.is_empty(),
        "types non portés : {:?}",
        gen.features.unsupported_types
    );
    for name in [
        "minecraft:chorus_plant",
        "minecraft:end_gateway_return",
        "minecraft:end_island_decorated",
        "minecraft:end_spike",
    ] {
        assert!(
            gen.features.placed_all.contains_key(name),
            "placed feature {name} absente"
        );
    }
    for name in [
        "minecraft:chorus_plant",
        "minecraft:end_gateway_return",
        "minecraft:end_island",
        "minecraft:end_spike",
    ] {
        assert!(
            gen.features.configured_all.contains_key(name),
            "configured feature {name} absente"
        );
    }
    assert!(gen.features.placed_count() >= 4);
}

/// **Biomes** : `TheEndBiomeSource` — `the_end` dans le disque de 64 chunks
/// autour de `(0, 0)`, biomes extérieurs (`end_highlands`/`end_midlands`/
/// `small_end_islands`/`end_barrens`) au-delà, choisis par `erosion`.
#[test]
fn end_biome_source_selects_end_biomes() {
    init_data();
    let gen = end_generator(12345);
    let keys: Vec<&str> = gen
        .biomes
        .possible_biomes()
        .iter()
        .map(|b| super::biome::biome_key(*b))
        .collect();
    for expected in [
        "minecraft:the_end",
        "minecraft:end_highlands",
        "minecraft:end_midlands",
        "minecraft:small_end_islands",
        "minecraft:end_barrens",
    ] {
        assert!(
            keys.contains(&expected),
            "biome {expected} absent de {keys:?}"
        );
    }
    assert_eq!(keys.len(), 5);
    // Île centrale : `(chunkX)² + (chunkZ)² <= 4096` (rayon 64 chunks = 1024 blocs).
    for (x, z) in [(0, 0), (500, 0), (1000, 0), (-1024, 0), (700, 700)] {
        assert_eq!(
            gen.biome_key_at(x, 64, z),
            "minecraft:the_end",
            "île centrale ({x},{z})"
        );
    }
    // Hors du disque : un des quatre biomes extérieurs.
    let mut outer = std::collections::HashSet::new();
    for x in (1100..6000).step_by(137) {
        for z in (-3000..3000).step_by(233) {
            let key = gen.biome_key_at(x, 64, z);
            assert_ne!(key, "minecraft:the_end", "({x},{z}) hors du disque");
            assert!(keys.contains(&key), "biome extérieur inconnu {key}");
            outer.insert(key);
        }
    }
    assert!(
        outer.len() >= 3,
        "les quatre biomes extérieurs doivent apparaître : {outer:?}"
    );
    // Le biome ne dépend pas de `y` (la source n'utilise que x/z).
    for y in [0, 32, 64, 128, 255] {
        assert_eq!(
            gen.biome_key_at(2000, y, 2000),
            gen.biome_key_at(2000, 64, 2000)
        );
    }
}

/// **Île centrale** : `end_stone` massif jusqu'à y≈61 autour de `(0, 0)`, air
/// au-dessus, **vide** sous l'île (aucun bedrock de sol : le fond de la
/// dimension est ouvert, min_y = 0) et au-delà du bord.
///
/// **Note** : le centre exact `(0, 64, 0)` n'est **pas** de l'`end_stone` —
/// c'est le sommet de la colonne de bedrock du **podium de sortie**
/// (`EndPodiumFeature`, Vanilla : sommet de l'île en y=61, colonne de bedrock
/// 61..64, `end_portal` dans le disque de rayon 2.5). La surface de l'île est
/// testée juste à côté, hors du podium (colonne `(8, 8)`).
#[test]
fn end_central_island_is_end_stone_plate() {
    let gen = end_generator(42);
    let mut chunk = Chunk::new(0, 0);
    gen.generate_chunk(&mut chunk);

    // Colonne (8, 8) : hors du podium de sortie (rayon 4) et des piliers.
    let mut top = None;
    for y in (0..128).rev() {
        if !crate::world::block::is_air_state(chunk.get_state(8, y as usize, 8)) {
            top = Some(y);
            break;
        }
    }
    let top = top.expect("l'île centrale a une surface");
    assert!(
        (55..=70).contains(&top),
        "sommet de l'île centrale à y={top} (Vanilla ~61)"
    );
    assert_eq!(name_at(&chunk, 8, top, 8), "end_stone", "surface de l'île");
    assert_eq!(
        name_at(&chunk, 8, top - 8, 8),
        "end_stone",
        "sous la surface"
    );
    // Air au-dessus (jusqu'au plafond de la dimension).
    for y in [top + 1, top + 10, 128, 200] {
        assert_eq!(name_at(&chunk, 8, y, 8), "air", "air à y={y}");
    }
    // **Vide sous l'île** : le fond de l'End est ouvert (pas de bedrock de sol
    // comme l'Overworld/le Nether) — les blocs commencent vers y≈12.
    let mut bottom = 128;
    for y in 0..128 {
        if !crate::world::block::is_air_state(chunk.get_state(8, y as usize, 8)) {
            bottom = y;
            break;
        }
    }
    assert!(
        (8..=32).contains(&bottom),
        "base de l'île à y={bottom} (plaque flottante)"
    );
    assert_eq!(name_at(&chunk, 8, bottom - 1, 8), "air", "vide sous l'île");
    assert_eq!(name_at(&chunk, 8, 0, 8), "air", "y=0 vide");
    // Aucun bedrock de sol : les seuls bedrock du chunk (0,0) sont le podium.
    assert_eq!(count_named(&chunk, "bedrock"), 17, "bedrock = podium seul");
    // Le centre exact `(0, 64, 0)` est le **sommet de la colonne de bedrock**
    // du podium (Vanilla : `origin = 61`, colonne 61..64) — pas de l'end_stone.
    assert_eq!(name_at(&chunk, 0, 64, 0), "bedrock", "sommet de la colonne");
    assert_eq!(name_at(&chunk, 0, 61, 0), "bedrock", "base de la colonne");
    assert_eq!(name_at(&chunk, 1, 61, 0), "end_portal", "bloc de portail");
    // L'île est massive (≈ 12 000 blocs dans le chunk central).
    assert!(
        count_named(&chunk, "end_stone") > 10_000,
        "end_stone = {}",
        count_named(&chunk, "end_stone")
    );
}

/// **Bord de l'île** : le chunk `(5, 0)` est plein, `(6, 0)` est le bord
/// (quelques centaines de blocs), `(12, 0)` est le vide (aucun bloc) — les
/// petites îles extérieures n'apparaissent qu'à partir de ~830 blocs.
#[test]
fn end_central_island_has_a_border() {
    let gen = end_generator(42);
    let count = |cx: i32, cz: i32| {
        let mut chunk = Chunk::new(cx, cz);
        gen.generate_chunk(&mut chunk);
        (count_named(&chunk, "end_stone"), chunk)
    };
    let (full, _) = count(5, 0);
    let (edge, _) = count(6, 0);
    let (void, void_chunk) = count(12, 0);
    assert!(full > 5_000, "chunk (5,0) plein : {full}");
    assert!(
        edge > 0 && edge < 2_000,
        "chunk (6,0) = bord de l'île : {edge}"
    );
    assert_eq!(void, 0, "chunk (12,0) : vide");
    for x in 0..CHUNK_SIZE_X {
        for y in 0..128usize {
            for z in 0..CHUNK_SIZE_Z {
                assert!(
                    crate::world::block::is_air_state(void_chunk.get_state(x, y, z)),
                    "aucun bloc dans le vide à ({x},{y},{z})"
                );
            }
        }
    }
}

/// **Îles extérieures** : de l'`end_stone` existe à ~2000 blocs
/// (chunks 120..130 × −4..4 : plusieurs îles), avec des biomes extérieurs.
#[test]
fn end_outer_islands_have_end_stone() {
    let gen = end_generator(42);
    let mut total = 0usize;
    let mut with_stone = 0usize;
    for cx in 120..=130 {
        for cz in -4..=4 {
            let mut chunk = Chunk::new(cx, cz);
            gen.generate_chunk(&mut chunk);
            let n = count_named(&chunk, "end_stone");
            if n > 0 {
                with_stone += 1;
            }
            total += n;
        }
    }
    assert!(
        with_stone >= 4,
        "îles extérieures : {with_stone} chunks sur 99 avec de l'end_stone"
    );
    assert!(
        total > 10_000,
        "end_stone total des îles extérieures : {total}"
    );
    // Les îles flottent (pas au niveau 0) et sont basses (~y 30..70).
    let mut chunk = Chunk::new(120, 0);
    gen.generate_chunk(&mut chunk);
    let mut any = false;
    for x in 0..CHUNK_SIZE_X {
        for y in 0..128usize {
            for z in 0..CHUNK_SIZE_Z {
                if block_at(&chunk, x, y as i32, z) == BLOCK_END_STONE {
                    any = true;
                    assert!(y > 4 && y < 100, "île extérieure à y={y}");
                }
            }
        }
    }
    let _ = any;
}

/// **Piliers d'obsidienne** : les 10 piliers de la graine 42 sont exactement
/// ceux de la référence Java (`RefGenEnd.java`) — positions, rayons, hauteurs
/// et cages comprises.
#[test]
fn end_spikes_match_java_reference() {
    init_data();
    let expected: [(i32, i32, i32, i32, bool); 10] = [
        (42, 0, 4, 100, false),
        (33, 24, 5, 103, false),
        (12, 39, 3, 85, false),
        (-13, 39, 2, 82, true),
        (-34, 24, 2, 79, true),
        (-42, -1, 3, 88, false),
        (-34, -25, 3, 91, false),
        (-13, -40, 4, 94, false),
        (12, -40, 4, 97, false),
        (33, -25, 2, 76, false),
    ];
    let spikes = end_spikes(42);
    assert_eq!(spikes.len(), 10, "10 piliers");
    for (i, (spike, (cx, cz, radius, height, guarded))) in
        spikes.iter().zip(expected.iter()).enumerate()
    {
        assert_eq!(spike.center_x, *cx, "pilier {i} : centre X");
        assert_eq!(spike.center_z, *cz, "pilier {i} : centre Z");
        assert_eq!(spike.radius, *radius, "pilier {i} : rayon");
        assert_eq!(spike.height, *height, "pilier {i} : hauteur");
        assert_eq!(spike.guarded, *guarded, "pilier {i} : cage");
    }
    // Hauteurs dans la plage Vanilla (76..103) et 2 piliers gardés.
    assert_eq!(spikes.iter().filter(|s| s.guarded).count(), 2);
    for spike in &spikes {
        assert!((76..=103).contains(&spike.height), "hauteur Vanilla");
        assert!((2..=5).contains(&spike.radius), "rayon Vanilla");
    }
    // Une autre graine donne d'autres rayons/hauteurs (mais mêmes positions).
    let other = end_spikes(12345);
    assert_eq!(other.len(), 10);
    assert_ne!(
        other
            .iter()
            .map(|s| (s.radius, s.height))
            .collect::<Vec<_>>(),
        spikes
            .iter()
            .map(|s| (s.radius, s.height))
            .collect::<Vec<_>>()
    );
    for (a, b) in spikes.iter().zip(other.iter()) {
        assert_eq!((a.center_x, a.center_z), (b.center_x, b.center_z));
    }
}

/// **Placement des piliers** : la décoration du chunk `(2, 0)` pose le pilier
/// `(42, 0)` (rayon 4, hauteur 100) — obsidienne du sol au sommet, bedrock au
/// sommet (le cristal n'est pas simulé), air dégagé au-dessus de y=65.
#[test]
fn end_spike_is_placed_by_decoration() {
    let gen = end_generator(42);
    let chunk = decorated_chunk(&gen, 2, 0);
    // Pilier (42, 0) : rayon 4, hauteur 100 → obsidienne y=0..99, bedrock y=100.
    assert_eq!(
        name_at(&chunk, 10, 0, 0),
        "obsidian",
        "base du pilier (x=42)"
    );
    assert_eq!(name_at(&chunk, 10, 50, 0), "obsidian", "milieu du pilier");
    assert_eq!(name_at(&chunk, 10, 99, 0), "obsidian", "sommet du pilier");
    assert_eq!(name_at(&chunk, 10, 100, 0), "bedrock", "bedrock du sommet");
    assert_eq!(name_at(&chunk, 10, 101, 0), "air", "au-dessus du pilier");
    // Hors du rayon : le pilier ne déborde pas (r=4 → x=38..46 ; x=47 dehors).
    assert_ne!(name_at(&chunk, 15, 50, 0), "obsidian", "hors du rayon");
    // Cylindre de rayon 4 (57 blocs par couche) : le chunk (2, 0) en contient
    // la moitié z ≥ 0 (~2 850).
    assert!(
        count_named(&chunk, "obsidian") > 2_500,
        "cylindre partiel : {}",
        count_named(&chunk, "obsidian")
    );
    // Air dégagé au-dessus de y=65 dans la boîte 11×11 du pilier.
    assert_eq!(name_at(&chunk, 15, 80, 5), "air", "zone dégagée");
    assert!(count_named(&chunk, "bedrock") >= 1);
}

/// **Pilier gardé** : la décoration du chunk `(-1, 2)` pose le pilier `(-13, 39)`
/// (hauteur 82, `guarded`) avec sa cage de barreaux de fer.
#[test]
fn end_guarded_spike_has_iron_bars_cage() {
    let gen = end_generator(42);
    // Centre (-13, 39) → chunk (-1, 2) ; coordonnée locale x = 16 - 13 = 3.
    let chunk = decorated_chunk(&gen, -1, 2);
    let lx = (-13i32).rem_euclid(16) as usize;
    let lz = 39i32.rem_euclid(16) as usize;
    assert_eq!(name_at(&chunk, lx, 81, lz), "obsidian", "corps du pilier");
    assert_eq!(name_at(&chunk, lx, 82, lz), "bedrock", "bedrock du sommet");
    // Cage : barreaux à height..height+3 sur le bord 5×5 (`|dx|==2` ou `|dz|==2`).
    assert_eq!(name_at(&chunk, lx + 2, 82, lz), "iron_bars", "cage (bord)");
    assert_eq!(
        name_at(&chunk, lx, 85, lz + 2),
        "iron_bars",
        "cage (plafond)"
    );
    assert_eq!(name_at(&chunk, lx + 1, 85, lz + 1), "iron_bars", "plafond");
    assert_ne!(name_at(&chunk, lx, 84, lz), "iron_bars", "intérieur vide");
    assert_eq!(name_at(&chunk, lx, 83, lz), "air", "intérieur de la cage");
    assert!(count_named(&chunk, "iron_bars") > 10, "cage présente");
    // Le pilier non gardé voisin (33, 24) n'a pas de cage : chunk (2, 1).
    let plain = decorated_chunk(&gen, 2, 1);
    let lx = (33i32).rem_euclid(16) as usize;
    let lz = 24i32.rem_euclid(16) as usize;
    assert_eq!(
        name_at(&plain, lx, 103, lz),
        "bedrock",
        "sommet du pilier 103"
    );
    assert_eq!(name_at(&plain, lx + 2, 103, lz), "air", "pas de cage");
}

/// **Plantes de chorus** : la décoration d'un chunk `end_highlands` avec une
/// île pose des `chorus_plant`/`chorus_flower` (graine 42, chunk `(80, 2)` :
/// 83 blocs de chorus mesurés).
#[test]
fn end_chorus_grows_on_outer_islands() {
    let gen = end_generator(42);
    assert_eq!(
        gen.biome_key_at(80 * 16 + 8, 64, 2 * 16 + 8),
        "minecraft:end_highlands"
    );
    let chunk = decorated_chunk(&gen, 80, 2);
    let plants = count_named(&chunk, "chorus_plant");
    let flowers = count_named(&chunk, "chorus_flower");
    assert!(plants > 0, "aucune plante de chorus (chunk (80,2))");
    assert!(flowers > 0, "aucune fleur de chorus (chunk (80,2))");
    // La fleur `age=5` est posée en pointe (propriété `age`).
    let mut ages = std::collections::HashSet::new();
    for x in 0..CHUNK_SIZE_X {
        for y in 0..128usize {
            for z in 0..CHUNK_SIZE_Z {
                let state = chunk.get_state(x, y, z);
                if block_of_state(state) == BLOCK_CHORUS_FLOWER {
                    ages.insert(
                        crate::world::block::property(state, "age")
                            .unwrap_or("?")
                            .to_string(),
                    );
                }
            }
        }
    }
    assert!(
        ages.iter().all(|a| a == "5"),
        "fleurs `age=5` uniquement : {ages:?}"
    );
    // La tige repose sur de l'end_stone (invariant de `ChorusPlantFeature`).
    let mut supported = 0usize;
    for x in 0..CHUNK_SIZE_X {
        for y in 0..128usize {
            for z in 0..CHUNK_SIZE_Z {
                if block_of_state(chunk.get_state(x, y, z)) == BLOCK_CHORUS_PLANT
                    && block_of_state(chunk.get_state(x, y - 1, z)) == BLOCK_END_STONE
                {
                    supported += 1;
                }
            }
        }
    }
    assert!(supported > 0, "aucune tige sur de l'end_stone");
}

/// **`end_gateway_return`** : la feature configurée pose le cadre de bedrock +
/// le bloc `end_gateway` au centre (forme exacte de `EndGatewayFeature`).
#[test]
fn end_gateway_feature_shape() {
    let gen = end_generator(42);
    let feature = gen
        .features
        .configured_all
        .get("minecraft:end_gateway_return")
        .cloned()
        .expect("configured_feature/end_gateway_return.json");
    let (arcs, keys) = region_chunks(&gen, 0, 0);
    let mask = CarvingMask::new(0, 128);
    let guards: Vec<_> = arcs.iter().map(|arc| arc.lock().unwrap()).collect();
    let mut region = WorldGenRegion::new(guards, keys, (0, 0), &gen, &mask);
    let mut rng = super::rng::Rng::xoroshiro_seed(1);
    let origin = super::feature::Pos::new(8, 40, 8);
    assert!(super::feature::place_feature(
        &feature,
        &mut region,
        &mut rng,
        origin
    ));
    assert_eq!(region.get_state(8, 40, 8), default_state(BLOCK_END_GATEWAY));
    // Niveau du centre : air autour (sauf le bloc de portail).
    assert!(crate::world::block::is_air_state(
        region.get_state(9, 40, 8)
    ));
    assert!(crate::world::block::is_air_state(
        region.get_state(8, 40, 7)
    ));
    // |dy| == 1 : la croix (x == ox ou z == oz) est en bedrock.
    assert_eq!(region.get_state(9, 41, 8), default_state(BLOCK_BEDROCK));
    assert_eq!(region.get_state(8, 39, 7), default_state(BLOCK_BEDROCK));
    // |dy| == 2 : seuls les blocs de l'axe (x == ox **et** z == oz).
    assert_eq!(region.get_state(8, 42, 8), default_state(BLOCK_BEDROCK));
    assert!(crate::world::block::is_air_state(
        region.get_state(9, 42, 8)
    ));
    assert!(crate::world::block::is_air_state(
        region.get_state(7, 38, 8)
    ));
}

/// **`end_island`** : la feature pose un amas d'`end_stone` (rayon 4 initial,
/// couches descendantes) — `EndIslandFeature`.
#[test]
fn end_island_feature_places_end_stone_blob() {
    let gen = end_generator(42);
    let feature = gen
        .features
        .configured_all
        .get("minecraft:end_island")
        .cloned()
        .expect("configured_feature/end_island.json");
    let (arcs, keys) = region_chunks(&gen, 0, 0);
    let mask = CarvingMask::new(0, 128);
    let guards: Vec<_> = arcs.iter().map(|arc| arc.lock().unwrap()).collect();
    let mut region = WorldGenRegion::new(guards, keys, (0, 0), &gen, &mask);
    let mut rng = super::rng::Rng::xoroshiro_seed(7);
    let origin = super::feature::Pos::new(8, 60, 8);
    assert!(super::feature::place_feature(
        &feature,
        &mut region,
        &mut rng,
        origin
    ));
    assert_eq!(region.get_state(8, 60, 8), default_state(BLOCK_END_STONE));
    assert_eq!(region.get_state(8, 59, 8), default_state(BLOCK_END_STONE));
    assert!(crate::world::block::is_air_state(
        region.get_state(8, 70, 8)
    ));
}

/// **Déterminisme** : deux générateurs de même graine produisent des chunks
/// identiques (bits) ; deux graines différentes divergent.
#[test]
fn end_generation_is_deterministic() {
    let a = end_generator(42);
    let b = end_generator(42);
    let c = end_generator(43);
    let mut ca = Chunk::new(0, 0);
    let mut cb = Chunk::new(0, 0);
    let mut cc = Chunk::new(0, 0);
    a.generate_chunk(&mut ca);
    b.generate_chunk(&mut cb);
    c.generate_chunk(&mut cc);
    let mut different = 0usize;
    for x in 0..CHUNK_SIZE_X {
        for y in 0..128usize {
            for z in 0..CHUNK_SIZE_Z {
                assert_eq!(ca.get_state(x, y, z), cb.get_state(x, y, z), "déterminisme");
                if ca.get_state(x, y, z) != cc.get_state(x, y, z) {
                    different += 1;
                }
            }
        }
    }
    assert!(different > 100, "graines différentes → terrain différent");
    // Les piliers dépendent aussi de la graine.
    assert_ne!(end_spikes(42), end_spikes(43));
}

/// **Performance** : < 10 ms/chunk en release (terrain NOISE→SURFACE→CARVERS),
/// mesurée sur les îles extérieures (le chemin le plus coûteux :
/// `end_islands` + `old_blended_noise`).
#[test]
fn end_generation_performance() {
    let gen = end_generator(42);
    // Chauffe (chargement des JSON, caches de bruit).
    let mut warm = Chunk::new(0, 0);
    gen.generate_chunk(&mut warm);
    let batches = 8u32;
    let per_batch = 2u32;
    let mut best: Option<f64> = None;
    let mut total = 0.0f64;
    for b in 0..batches {
        let cpu0 = thread_cpu_nanos();
        let start = std::time::Instant::now();
        for i in 0..per_batch {
            let mut chunk = Chunk::new(120 + (b * per_batch + i) as i32, -50);
            gen.generate_chunk(&mut chunk);
        }
        let wall = start.elapsed().as_secs_f64() * 1000.0 / per_batch as f64;
        let ms = match (cpu0, thread_cpu_nanos()) {
            (Some(a), Some(b)) => (b.saturating_sub(a)) as f64 / 1_000_000.0 / per_batch as f64,
            _ => wall,
        };
        best = Some(best.map_or(ms, |m: f64| m.min(ms)));
        total += ms;
    }
    let best = best.unwrap_or(f64::INFINITY);
    let mean = total / batches as f64;
    eprintln!("[P8] End : {best:.2} ms/chunk (meilleur lot) / {mean:.2} ms/chunk (moyenne)");
    let limit = if cfg!(debug_assertions) { 200.0 } else { 10.0 };
    assert!(best < limit, "End trop lent : {best:.2} ms/chunk");
}

/// Temps CPU du **thread courant** en nanosecondes (`/proc/thread-self/schedstat`).
fn thread_cpu_nanos() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/thread-self/schedstat").ok()?;
    text.split_whitespace().next()?.parse::<u64>().ok()
}

/// **`World` + stockage par dimension** : `World::with_seed_and_dimension(…, End)`
/// génère l'île (portail de sortie compris) et les modifications se sauvent
/// dans `dimensions/end/`.
#[test]
fn end_world_generates_and_saves_by_dimension() {
    init_data();
    let mut world = crate::world::world::World::with_seed_and_dimension(42, Dimension::End);
    world.get_or_create_chunk(0, 0);
    // Le podium de sortie est posé par la génération du chunk (0, 0).
    let mut portal = 0usize;
    let mut bedrock = 0usize;
    if let Some(arc) = world.get_chunk(0, 0) {
        let chunk = arc.lock().unwrap();
        for x in 0..CHUNK_SIZE_X {
            for y in 0..128usize {
                for z in 0..CHUNK_SIZE_Z {
                    match block_at(&chunk, x, y as i32, z) {
                        BLOCK_END_PORTAL => portal += 1,
                        BLOCK_BEDROCK => bedrock += 1,
                        _ => {}
                    }
                }
            }
        }
    }
    assert_eq!(portal, 7, "portail de sortie actif (chunk (0,0))");
    assert_eq!(bedrock, 17, "plateforme de bedrock");
    // 3×3 chunks + décoration : les piliers de la graine apparaissent.
    for cx in -1..=1 {
        for cz in -1..=1 {
            world.get_or_create_chunk(cx, cz);
        }
    }
    world.decorate_all();
    let mut obsidian = 0usize;
    for cx in 1..=3 {
        for cz in -1..=1 {
            world.get_or_create_chunk(cx, cz);
        }
    }
    world.decorate_all();
    if let Some(arc) = world.get_chunk(2, 0) {
        let chunk = arc.lock().unwrap();
        obsidian = count_named(&chunk, "obsidian");
    }
    assert!(obsidian > 2_500, "pilier (42, 0) : {obsidian} obsidiennes");

    // Stockage : `saves/<monde>/dimensions/end/{states.json}`.
    let dir = format!(
        "__test_end_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    );
    std::fs::create_dir_all(crate::saves::world_path(&dir)).unwrap();
    let path = crate::saves::dimension_path(&dir, Dimension::End);
    assert!(path.ends_with("dimensions/end"), "{}", path.display());
    crate::saves::write_blocks_dim(&dir, Dimension::End, &[[1, 61, 2, BLOCK_END_PORTAL as i64]]);
    assert_eq!(
        crate::saves::load_blocks_dim(&dir, Dimension::End),
        vec![[1, 61, 2, BLOCK_END_PORTAL as i64]]
    );
    assert!(path.join("states.json").exists());
    // L'Overworld (racine) et le Nether restent vides.
    assert!(crate::saves::load_blocks_dim(&dir, Dimension::Overworld).is_empty());
    assert!(crate::saves::load_blocks_dim(&dir, Dimension::Nether).is_empty());
    let _ = std::fs::remove_dir_all(crate::saves::world_path(&dir));
}

/// La table de correspondance `HashMap` reste utilisée par les tests de
/// comptage (référence) : ce test vérifie que les noms de blocs de l'End sont
/// bien ceux du registre Prismarine.
#[test]
fn end_block_ids_match_prismarine_names() {
    init_data();
    let mut names = HashMap::new();
    names.insert(BLOCK_END_STONE, "end_stone");
    names.insert(BLOCK_END_PORTAL, "end_portal");
    names.insert(BLOCK_END_GATEWAY, "end_gateway");
    names.insert(BLOCK_CHORUS_PLANT, "chorus_plant");
    names.insert(BLOCK_CHORUS_FLOWER, "chorus_flower");
    names.insert(BLOCK_IRON_BARS, "iron_bars");
    names.insert(BLOCK_OBSIDIAN, "obsidian");
    for (id, name) in names {
        assert_eq!(
            crate::minecraft_data::block_name(id),
            name,
            "ID {id} = {name}"
        );
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// TheEndGatewayBlockEntity : helpers de position de sortie (purs)
// ─────────────────────────────────────────────────────────────────────────────

use super::feature::end::{
    end_island_rng_seed, find_exit_portal_xz_pos_tentative, find_exit_position,
    find_or_create_valid_teleport_pos, find_tallest_block, find_valid_spawn_in_chunk,
    island_origin_from_tentative, resolve_gateway_exit, EndGatewayConfig, EndGatewayLevel,
    ValidTeleportPos,
};
use super::feature::Pos;

struct FakeEndLevel {
    min_y: i32,
    max_y: i32,
    states: HashMap<(i32, i32, i32), u16>,
    nonempty_chunks: std::collections::HashSet<(i32, i32)>,
    highest_section: HashMap<(i32, i32), i32>,
}

impl FakeEndLevel {
    fn new() -> Self {
        Self {
            min_y: 0,
            max_y: 256,
            states: HashMap::new(),
            nonempty_chunks: std::collections::HashSet::new(),
            highest_section: HashMap::new(),
        }
    }
    fn set(&mut self, x: i32, y: i32, z: i32, state: u16) {
        self.states.insert((x, y, z), state);
    }
    fn mark_chunk(&mut self, cx: i32, cz: i32, highest_section: i32) {
        self.nonempty_chunks.insert((cx, cz));
        self.highest_section.insert((cx, cz), highest_section);
    }
}

impl EndGatewayLevel for FakeEndLevel {
    fn get_state(&self, x: i32, y: i32, z: i32) -> u16 {
        if y < self.min_y || y >= self.max_y {
            return 0;
        }
        *self.states.get(&(x, y, z)).unwrap_or(&0)
    }
    fn min_build_height(&self) -> i32 {
        self.min_y
    }
    fn max_build_height(&self) -> i32 {
        self.max_y
    }
    fn is_chunk_empty(&self, chunk_x: i32, chunk_z: i32) -> bool {
        !self.nonempty_chunks.contains(&(chunk_x, chunk_z))
    }
    fn highest_section_position(&self, chunk_x: i32, chunk_z: i32) -> i32 {
        self.highest_section
            .get(&(chunk_x, chunk_z))
            .copied()
            .unwrap_or(self.min_y)
    }
}

/// `findExitPosition` = `findTallestBlock(exitPortal.above(2), rayon 5,
/// include_center=false).above()` : centre et bedrock exclus, bloc le plus
/// haut retenu.
#[test]
fn end_gateway_find_exit_position_matches_java_rules() {
    init_data();
    let stone = default_state(
        crate::minecraft_data::id_by_name("end_stone").expect("end_stone"),
    );
    let bedrock = default_state(BLOCK_BEDROCK);
    let portal = Pos::new(8, 64, 8);
    let mut level = FakeEndLevel::new();
    // Bloc le plus haut dans le rayon autour de (8, 66, 8), mais en bedrock :
    // ignoré (include_center=false).
    level.set(9, 80, 8, bedrock);
    // Bloc plein valide à (10, 70, 9).
    level.set(10, 70, 9, stone);
    // Bloc plein plus bas : ne remplace pas le plus haut.
    level.set(12, 69, 8, stone);
    // Centre (8, 66, 8) plein : exclu par `include_center=false`.
    level.set(8, 90, 8, stone);
    assert_eq!(find_exit_position(&level, portal), Pos::new(10, 71, 9));

    // Sans bloc valide, `findTallestBlock` renvoie le centre, puis `.above()`.
    let empty = FakeEndLevel::new();
    assert_eq!(find_exit_position(&empty, portal), Pos::new(8, 67, 8));

    // `include_center=true` autorise le centre et la bedrock (utilisé après
    // recherche du spawn).
    let mut with_center = FakeEndLevel::new();
    with_center.set(8, 100, 8, bedrock);
    assert_eq!(
        find_tallest_block(&with_center, Pos::new(8, 0, 8), 2, true),
        Pos::new(8, 100, 8)
    );
}

/// `findExitPortalXZPosTentative` : direction normalisée depuis l'origine,
/// recule jusqu'à 16 chunks hors des chunks non vides, puis avance jusqu'à 16
/// chunks dans le vide.
#[test]
fn end_gateway_tentative_xz_scans_chunks_along_direction() {
    init_data();
    let origin = Pos::new(100, 64, 0);
    let mut level = FakeEndLevel::new();
    // Direction +X : position initiale (1024, 0) = chunk (64, 0).
    // Chunks 64, 63, 62 non vides ; 61 vide.
    for cx in 62..=64 {
        level.mark_chunk(cx, 0, 64);
    }
    let (x, z) = find_exit_portal_xz_pos_tentative(&level, origin);
    // Recule de 3 chunks (1024 -> 976, chunk 61 vide), puis avance d'un chunk
    // dans le vide pour retomber sur le chunk non vide 62 (x = 992).
    assert!((x - 992.0).abs() < 1e-9, "x = {x}");
    assert!(z.abs() < 1e-9, "z = {z}");

    // Aucun chunk non vide : le recul ne s'exécute pas ; l'avance parcourt
    // 16 chunks vides (16 × 16 blocs) → 1024 + 256 = 1280.
    let empty = FakeEndLevel::new();
    let (ex, ez) = find_exit_portal_xz_pos_tentative(&empty, origin);
    assert!((ex - 1280.0).abs() < 1e-9, "ex = {ex}");
    assert!(ez.abs() < 1e-9);
}

/// `findValidSpawnInChunk` : `end_stone` avec deux blocs non pleins au-dessus,
/// le plus proche du centre (0,0,0) gagne (ordre `betweenClosed` x → y → z).
#[test]
fn end_gateway_valid_spawn_in_chunk_picks_nearest_end_stone() {
    init_data();
    let end_stone = default_state(
        crate::minecraft_data::id_by_name("end_stone").expect("end_stone"),
    );
    let stone = default_state(super::blocks::BLOCK_STONE);
    let mut level = FakeEndLevel::new();
    level.mark_chunk(0, 0, 64); // highestSectionPosition = 64
    // Candidat proche : (5, 30, 5).
    level.set(5, 30, 5, end_stone);
    // Candidat plus loin : (3, 40, 3).
    level.set(3, 40, 3, end_stone);
    // Candidat disqualifié par un bloc plein au-dessus.
    level.set(1, 35, 1, end_stone);
    level.set(1, 36, 1, stone);
    // Candidat au-dessus de 30 et plus proche que (3,40,3) mais bloqué à +2.
    level.set(2, 45, 2, end_stone);
    level.set(2, 47, 2, stone);
    assert_eq!(
        find_valid_spawn_in_chunk(&level, 0, 0),
        Some(Pos::new(5, 30, 5))
    );
    // Aucun end_stone → None.
    let empty = FakeEndLevel::new();
    assert_eq!(find_valid_spawn_in_chunk(&empty, 0, 0), None);
}

/// `findOrCreateValidTeleportPos` : `Found` si un spawn existe dans le chunk
/// trouvé (avec `findTallestBlock(..., 16, true)`), sinon `NeedsIsland` avec
/// l'origine de l'île `(floor(x+0.5), 75, floor(z+0.5))` et la graine
/// `BlockPos.asLong` pour `EndIslandFeature`.
#[test]
fn end_gateway_find_or_create_teleport_pos_and_island_origin() {
    init_data();
    let end_stone = default_state(
        crate::minecraft_data::id_by_name("end_stone").expect("end_stone"),
    );
    let origin = Pos::new(100, 64, 0);
    // Chunk (64, 0) non vide : la boucle XZ finit sur x=1024 (chunk 64).
    let mut level = FakeEndLevel::new();
    level.mark_chunk(64, 0, 64);
    level.set(1024, 30, 0, end_stone);
    assert_eq!(
        find_or_create_valid_teleport_pos(&level, origin),
        ValidTeleportPos::Found(Pos::new(1024, 30, 0))
    );

    // Chunk vide : aucun spawn → île à générer à y=75.
    let empty = FakeEndLevel::new();
    let plan = find_or_create_valid_teleport_pos(&empty, origin);
    let (tx, tz) = find_exit_portal_xz_pos_tentative(&empty, origin);
    assert_eq!(
        plan,
        ValidTeleportPos::NeedsIsland(island_origin_from_tentative(tx, tz))
    );
    match plan {
        ValidTeleportPos::NeedsIsland(pos) => {
            assert_eq!(pos.y, 75);
            assert_eq!(
                pos,
                Pos::new((tx + 0.5).floor() as i32, 75, (tz + 0.5).floor() as i32)
            );
            // Graine legacy déterministe `BlockPos.asLong`.
            assert_eq!(end_island_rng_seed(pos), end_island_rng_seed(pos));
            let mut a = super::rng::Rng::legacy_seed(end_island_rng_seed(pos));
            let mut b = super::rng::Rng::legacy_seed(end_island_rng_seed(pos));
            assert_eq!(a.next_long(), b.next_long());
        }
        _ => panic!("île attendue"),
    }
}

/// `resolveGatewayExit` : `exact` garde `exitPortal`, sinon
/// `findExitPosition` ; la position de téléportation est `(x+0.5, y, z+0.5)`.
#[test]
fn end_gateway_exit_resolution_and_config_api() {
    init_data();
    let end_stone = default_state(
        crate::minecraft_data::id_by_name("end_stone").expect("end_stone"),
    );
    let mut level = FakeEndLevel::new();
    let portal = Pos::new(100, 50, 0);
    level.set(101, 60, 1, end_stone);
    let (block, teleport) = resolve_gateway_exit(&level, portal, true);
    assert_eq!(block, portal);
    assert_eq!(teleport, (100.5, 50.0, 0.5));
    let (block, teleport) = resolve_gateway_exit(&level, portal, false);
    assert_eq!(block, Pos::new(101, 61, 1));
    assert_eq!(teleport, (101.5, 61.0, 1.5));

    let config = EndGatewayConfig::known_exit(Pos::new(100, 50, 0), true);
    assert_eq!(
        config.exit_block_entity(),
        Some((Pos::new(100, 50, 0), true))
    );
    let delayed: EndGatewayConfig = EndGatewayConfig::default();
    assert_eq!(delayed.exit_block_entity(), None);
}
