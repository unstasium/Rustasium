// world/block/copper.rs — Oxydation du **cuivre** par random ticks
// (Vanilla `WeatheringCopper`, `ChangeOverTimeBlock`, 1.20.1).
//
// Port fidèle des sources Java 1.20.1 :
//   - `WeatheringCopper.NEXT_BY_BLOCK` : les 4 états d'oxydation
//     (`UNAFFECTED`, `EXPOSED`, `WEATHERED`, `OXIDIZED`) pour les 4 formes
//     non cirées présentes en 1.20.1 : bloc plein (`copper_block`), bloc
//     taillé (`cut_copper`), escalier (`cut_copper_stairs`) et dalle
//     (`cut_copper_slab`). Les variantes `waxed_*` sont des blocs ordinaires
//     (`Block`/`StairBlock`/`SlabBlock`) : jamais d'oxydation, et elles ne
//     comptent pas comme `ChangeOverTimeBlock` dans le scan des voisins ;
//   - `ChangeOverTimeBlock.onRandomTick` : tirage `nextFloat() < 0.05688889F`
//     (ce n'est **pas** `nextInt(20) == 0` en 1.20.1), puis
//     `applyChangeOverTime` ;
//   - `applyChangeOverTime` : scan de tous les blocs dans la boule de
//     Manhattan de rayon `SCAN_DISTANCE = 4` autour de la position (soi-même
//     exclu). Si un voisin est un bloc d'oxydation d'âge strictement
//     inférieur, retour immédiat (aucune oxydation). Sinon `j` = nombre de
//     voisins d'âge égal, `k` = nombre de voisins plus oxydés,
//     `f = (k + 1) / (k + j + 1)`, `f1 = f * f * getChanceModifier()` et
//     oxydation si `nextFloat() < f1` ;
//   - `WeatheringCopper.getChanceModifier` : `0.75F` pour `UNAFFECTED`,
//     `1.0F` pour les autres âges ;
//   - `isRandomlyTicking` : `WeatheringCopper.getNext(block).isPresent()`,
//     donc les variantes `oxidized_*` (état terminal) ne reçoivent pas de
//     random tick ;
//   - `getNext(state)` : `nextBlock.withPropertiesOf(state)` : toutes les
//     propriétés (`facing`, `half`, `shape`, `waterlogged`, `type`…) sont
//     conservées à l'identique d'une forme à l'autre.
//
// En 1.20.1 il n'existe **pas** de portes, trappes ni ampoules en cuivre
// (`WeatheringCopperDoorBlock`/`TrapDoorBlock`/`CopperBulb` sont postérieurs à
// 1.20.1) : seules les 16 variantes non cirées ci-dessus sont classées.
//
// Écarts documentés :
//   - le PRNG est le xorshift déterministe du moteur (`entity::rand01`) et non
//     `LegacyRandomSource` Java — même convention que tous les autres random
//     ticks du moteur ; la formule et l'ordre des tirages sont identiques ;
//   - `ChangeOverTimeBlock` Java n'émet ni particule ni son dans
//     `applyChangeOverTime` (seul `setBlockAndUpdate`), il n'y a donc rien de
//     tel à porter ;
//   - `setBlockAndUpdate` (flags 3) est rendu par [`edit_world`] : écriture
//     `set_state_world_no_update`, chunk/section sales et notification de
//     voisinage en file (`queue_neighbor_update`), comme les autres random
//     ticks monde (feuilles, glace, farmland…).
use std::sync::OnceLock;

use crate::entity::rand01;
use crate::world::block::{
    block_of_state, edit_world, is_installed, state_properties, state_with,
};
use crate::world::tick::Pos;
use crate::world::world::{ChunkKey, World};

/// `ChangeOverTimeBlock.SCAN_DISTANCE` : rayon de Manhattan du scan voisin.
pub const SCAN_DISTANCE: i32 = 4;

/// `ChangeOverTimeBlock.onRandomTick` : `float f = 0.05688889F`.
pub const RANDOM_TICK_CHANCE: f32 = 0.05688889;

/// `WeatheringCopper.WeatherState` dans l'ordre des `ordinal()` Vanilla.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum WeatherState {
    Unaffected = 0,
    Exposed = 1,
    Weathered = 2,
    Oxidized = 3,
}

impl WeatherState {
    /// `Enum.ordinal()` (0 = UNAFFECTED … 3 = OXIDIZED).
    pub fn ordinal(self) -> usize {
        self as usize
    }
}

/// Les 12 blocs non cirés qui reçoivent un random tick (`isRandomlyTicking`).
const RANDOM_TICK_NAMES: &[&str] = &[
    "copper_block",
    "exposed_copper",
    "weathered_copper",
    "cut_copper",
    "exposed_cut_copper",
    "weathered_cut_copper",
    "cut_copper_stairs",
    "exposed_cut_copper_stairs",
    "weathered_cut_copper_stairs",
    "cut_copper_slab",
    "exposed_cut_copper_slab",
    "weathered_cut_copper_slab",
];

/// Âge d'oxydation d'un bloc (`ChangeOverTimeBlock.getAge()`), ou `None` si le
/// bloc n'est pas un `WeatheringCopper` (bloc ciré, minerai, cuivre brut,
/// autre bloc…).
///
/// Couvre les 16 blocs non cirés de 1.20.1 : les 12 qui s'oxydent et les 4
/// variantes `oxidized_*` terminales (qui restent des `ChangeOverTimeBlock`
/// comptés par le scan de voisins avec leur ordinal 3).
pub fn weather_state(block: u16) -> Option<WeatherState> {
    match crate::minecraft_data::block_name(block) {
        "copper_block" | "cut_copper" | "cut_copper_stairs" | "cut_copper_slab" => {
            Some(WeatherState::Unaffected)
        }
        "exposed_copper"
        | "exposed_cut_copper"
        | "exposed_cut_copper_stairs"
        | "exposed_cut_copper_slab" => Some(WeatherState::Exposed),
        "weathered_copper"
        | "weathered_cut_copper"
        | "weathered_cut_copper_stairs"
        | "weathered_cut_copper_slab" => Some(WeatherState::Weathered),
        "oxidized_copper"
        | "oxidized_cut_copper"
        | "oxidized_cut_copper_stairs"
        | "oxidized_cut_copper_slab" => Some(WeatherState::Oxidized),
        _ => None,
    }
}

/// `block instanceof WeatheringCopper` / `ChangeOverTimeBlock` : vrai pour
/// les 16 blocs non cirés (y compris les variantes oxydées).
pub fn is_weathering_copper(block: u16) -> bool {
    weather_state(block).is_some()
}

/// `isRandomlyTicking` : `WeatheringCopper.getNext(block).isPresent()`.
/// Faux pour les variantes `oxidized_*` (état terminal) et les blocs cirés.
pub fn is_randomly_ticking(block: u16) -> bool {
    matches!(
        weather_state(block),
        Some(WeatherState::Unaffected | WeatherState::Exposed | WeatherState::Weathered)
    )
}

/// `HoneycombItem.WAXABLES` (HoneycombItem.java:24-25) : bloc de cuivre non
/// ciré → variante cirée correspondante (`WAXED_*`), pour les 16 blocs de
/// 1.20.1 (bloc, taillé, escalier, dalle dans les 4 états d'oxydation).
pub fn waxed_block_for(name: &str) -> Option<&'static str> {
    Some(match name.strip_prefix("minecraft:").unwrap_or(name) {
        "copper_block" => "waxed_copper_block",
        "exposed_copper" => "waxed_exposed_copper",
        "weathered_copper" => "waxed_weathered_copper",
        "oxidized_copper" => "waxed_oxidized_copper",
        "cut_copper" => "waxed_cut_copper",
        "exposed_cut_copper" => "waxed_exposed_cut_copper",
        "weathered_cut_copper" => "waxed_weathered_cut_copper",
        "oxidized_cut_copper" => "waxed_oxidized_cut_copper",
        "cut_copper_slab" => "waxed_cut_copper_slab",
        "exposed_cut_copper_slab" => "waxed_exposed_cut_copper_slab",
        "weathered_cut_copper_slab" => "waxed_weathered_cut_copper_slab",
        "oxidized_cut_copper_slab" => "waxed_oxidized_cut_copper_slab",
        "cut_copper_stairs" => "waxed_cut_copper_stairs",
        "exposed_cut_copper_stairs" => "waxed_exposed_cut_copper_stairs",
        "weathered_cut_copper_stairs" => "waxed_weathered_cut_copper_stairs",
        "oxidized_cut_copper_stairs" => "waxed_oxidized_cut_copper_stairs",
        _ => return None,
    })
}

/// Bloc suivant dans `WeatheringCopper.NEXT_BY_BLOCK`, `None` pour l'état
/// oxydé terminal et tout bloc hors cuivre oxydable.
pub fn next_block(block: u16) -> Option<u16> {
    let next_name = match crate::minecraft_data::block_name(block) {
        "copper_block" => "exposed_copper",
        "exposed_copper" => "weathered_copper",
        "weathered_copper" => "oxidized_copper",
        "cut_copper" => "exposed_cut_copper",
        "exposed_cut_copper" => "weathered_cut_copper",
        "weathered_cut_copper" => "oxidized_cut_copper",
        "cut_copper_stairs" => "exposed_cut_copper_stairs",
        "exposed_cut_copper_stairs" => "weathered_cut_copper_stairs",
        "weathered_cut_copper_stairs" => "oxidized_cut_copper_stairs",
        "cut_copper_slab" => "exposed_cut_copper_slab",
        "exposed_cut_copper_slab" => "weathered_cut_copper_slab",
        "weathered_cut_copper_slab" => "oxidized_cut_copper_slab",
        _ => return None,
    };
    crate::minecraft_data::id_by_name(next_name)
}

/// `WeatheringCopper.getPrevious(block)` : bloc d'oxydation immédiatement
/// précédent (`PREVIOUS_BY_BLOCK` = inverse de `NEXT_BY_BLOCK`), `None` pour
/// l'état `UNAFFECTED` terminal.
pub fn previous_block(block: u16) -> Option<u16> {
    let prev_name = match crate::minecraft_data::block_name(block) {
        "exposed_copper" => "copper_block",
        "weathered_copper" => "exposed_copper",
        "oxidized_copper" => "weathered_copper",
        "exposed_cut_copper" => "cut_copper",
        "weathered_cut_copper" => "exposed_cut_copper",
        "oxidized_cut_copper" => "weathered_cut_copper",
        "exposed_cut_copper_stairs" => "cut_copper_stairs",
        "weathered_cut_copper_stairs" => "exposed_cut_copper_stairs",
        "oxidized_cut_copper_stairs" => "weathered_cut_copper_stairs",
        "exposed_cut_copper_slab" => "cut_copper_slab",
        "weathered_cut_copper_slab" => "exposed_cut_copper_slab",
        "oxidized_cut_copper_slab" => "weathered_cut_copper_slab",
        _ => return None,
    };
    crate::minecraft_data::id_by_name(prev_name)
}

/// `WeatheringCopper.getPrevious(state)` : bloc précédent avec toutes les
/// propriétés de `state` conservées (`withPropertiesOf`).
pub fn previous_state(state: u16) -> Option<u16> {
    let block = block_of_state(state);
    let prev = previous_block(block)?;
    let props = state_properties(state);
    let pairs: Vec<(&str, &str)> = props
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    state_with(prev, &pairs)
}

/// `WeatheringCopper.getFirst(block)` : remonte `PREVIOUS_BY_BLOCK`
/// jusqu'au bloc `UNAFFECTED` de la même forme.
pub fn first_block(block: u16) -> Option<u16> {
    let mut current = block;
    let mut changed = false;
    while let Some(prev) = previous_block(current) {
        current = prev;
        changed = true;
    }
    changed.then_some(current)
}

/// `WeatheringCopper.getFirst(state)` : premier état d'oxydation en
/// conservant toutes les propriétés de `state`.
pub fn first_state(state: u16) -> Option<u16> {
    let block = block_of_state(state);
    let first = first_block(block)?;
    let props = state_properties(state);
    let pairs: Vec<(&str, &str)> = props
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    state_with(first, &pairs)
}

/// `WeatheringCopper.getNext(state)` : état du bloc suivant avec **toutes**
/// les propriétés de `state` conservées (`nextBlock.withPropertiesOf(state)`).
///
/// Les 4 formes de cuivre partagent exactement les mêmes propriétés au sein
/// d'une famille (aucune pour les blocs pleins, `type`/`waterlogged` pour les
/// dalles, `facing`/`half`/`shape`/`waterlogged` pour les escaliers). Renvoie
/// `None` pour l'état terminal oxydé ou un état non concerné.
pub fn next_state(state: u16) -> Option<u16> {
    let block = block_of_state(state);
    let next = next_block(block)?;
    let props = state_properties(state);
    let pairs: Vec<(&str, &str)> = props
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    state_with(next, &pairs)
}

/// Pré-filtre par palette du passage de random ticks (Vanilla
/// `LevelChunkSection.maybeHas`) : les 12 blocs non cirés non oxydés.
pub fn candidate_blocks() -> &'static [u16] {
    static BLOCKS: OnceLock<Vec<u16>> = OnceLock::new();
    if !is_installed() {
        return &[];
    }
    BLOCKS.get_or_init(|| {
        RANDOM_TICK_NAMES
            .iter()
            .filter_map(|name| crate::minecraft_data::id_by_name(name))
            .collect()
    })
}

/// `WeatheringCopper.getChanceModifier` : `0.75F` pour `UNAFFECTED`, `1.0F`
/// sinon.
pub fn get_chance_modifier(age: WeatherState) -> f32 {
    if age == WeatherState::Unaffected {
        0.75
    } else {
        1.0
    }
}

/// Scan `ChangeOverTimeBlock.applyChangeOverTime` : compte les voisins
/// `WeatheringCopper` dans la boule de Manhattan de rayon [`SCAN_DISTANCE`]
/// (soi-même exclu).
///
/// Renvoie `Some((j, k))` avec `j` = voisins d'âge égal, `k` = voisins plus
/// oxydés, ou `None` si un voisin d'âge strictement inférieur existe (le Java
/// fait alors `return` immédiat, sans tirage supplémentaire).
pub fn scan_neighbors(world: &World, pos: Pos, age: WeatherState) -> Option<(u32, u32)> {
    let ordinal = age.ordinal();
    let mut same = 0u32;
    let mut more_oxidized = 0u32;
    for dx in -SCAN_DISTANCE..=SCAN_DISTANCE {
        for dy in -SCAN_DISTANCE..=SCAN_DISTANCE {
            for dz in -SCAN_DISTANCE..=SCAN_DISTANCE {
                if dx == 0 && dy == 0 && dz == 0 {
                    continue;
                }
                if dx.abs() + dy.abs() + dz.abs() > SCAN_DISTANCE {
                    continue;
                }
                let state = world.get_state_world(pos.0 + dx, pos.1 + dy, pos.2 + dz);
                let block = block_of_state(state);
                if let Some(other_age) = weather_state(block) {
                    let other_ordinal = other_age.ordinal();
                    if other_ordinal < ordinal {
                        return None;
                    }
                    if other_ordinal > ordinal {
                        more_oxidized += 1;
                    } else {
                        same += 1;
                    }
                }
            }
        }
    }
    Some((same, more_oxidized))
}

/// Formule exacte de `ChangeOverTimeBlock.applyChangeOverTime` :
/// `f = (k + 1) / (k + j + 1)` puis `f * f * getChanceModifier()`.
pub fn oxidation_chance(age: WeatherState, same: u32, more_oxidized: u32) -> f32 {
    let f = (more_oxidized + 1) as f32 / (more_oxidized + same + 1) as f32;
    f * f * get_chance_modifier(age)
}

/// `ChangeOverTimeBlock.applyChangeOverTime` : scan des voisins puis tirage
/// `nextFloat() < f1` et remplacement de l'état par [`next_state`].
///
/// Renvoie les chunks dont un état a changé (vide si bloqué par un voisin
/// moins oxydé, si le tirage échoue ou si l'état est terminal).
pub fn apply_change_over_time(
    world: &mut World,
    pos: Pos,
    state: u16,
    age: WeatherState,
    rng: &mut u32,
) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let Some((same, more_oxidized)) = scan_neighbors(world, pos, age) else {
        return dirty;
    };
    let chance = oxidation_chance(age, same, more_oxidized);
    if rand01(rng) < chance {
        if let Some(next) = next_state(state) {
            edit_world(world, pos, next, &mut dirty);
        }
    }
    dirty
}

/// `ChangeOverTimeBlock.onRandomTick` : tirage initial
/// `nextFloat() < 0.05688889F`, puis [`apply_change_over_time`].
///
/// Renvoie les chunks modifiés ; un bloc non concerné, ciré ou oxydé ne
/// consomme pas le RNG et ne change pas.
pub fn random_tick(world: &mut World, pos: Pos, rng: &mut u32) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let block = block_of_state(state);
    if !is_randomly_ticking(block) {
        return dirty;
    }
    let Some(age) = weather_state(block) else {
        return dirty;
    };
    if rand01(rng) < RANDOM_TICK_CHANCE {
        dirty = apply_change_over_time(world, pos, state, age, rng);
    }
    dirty
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::rand01;
    use crate::world::block::{
        default_state, property, random_tick_candidate_blocks, random_tick_dispatch, state_count,
        state_with, RandomTickKind,
    };
    use crate::world::chunk::{Chunk, BLOCK_STONE};
    use std::sync::{Arc, Mutex};

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn id(name: &str) -> u16 {
        crate::minecraft_data::id_by_name(name).unwrap_or_else(|| panic!("{name} absent"))
    }

    fn empty_world(seed: u32) -> World {
        let mut world = World::with_seed(seed);
        world
            .chunks
            .insert((0, 0), Arc::new(Mutex::new(Chunk::new(0, 0))));
        world
    }

    /// Les 16 blocs non cirés de 1.20.1 : nom, âge, nom du suivant (`None`
    /// pour l'état oxydé terminal).
    const COPPER_TABLE: &[(&str, WeatherState, Option<&str>)] = &[
        ("copper_block", WeatherState::Unaffected, Some("exposed_copper")),
        ("exposed_copper", WeatherState::Exposed, Some("weathered_copper")),
        ("weathered_copper", WeatherState::Weathered, Some("oxidized_copper")),
        ("oxidized_copper", WeatherState::Oxidized, None),
        ("cut_copper", WeatherState::Unaffected, Some("exposed_cut_copper")),
        ("exposed_cut_copper", WeatherState::Exposed, Some("weathered_cut_copper")),
        ("weathered_cut_copper", WeatherState::Weathered, Some("oxidized_cut_copper")),
        ("oxidized_cut_copper", WeatherState::Oxidized, None),
        (
            "cut_copper_stairs",
            WeatherState::Unaffected,
            Some("exposed_cut_copper_stairs"),
        ),
        (
            "exposed_cut_copper_stairs",
            WeatherState::Exposed,
            Some("weathered_cut_copper_stairs"),
        ),
        (
            "weathered_cut_copper_stairs",
            WeatherState::Weathered,
            Some("oxidized_cut_copper_stairs"),
        ),
        ("oxidized_cut_copper_stairs", WeatherState::Oxidized, None),
        (
            "cut_copper_slab",
            WeatherState::Unaffected,
            Some("exposed_cut_copper_slab"),
        ),
        (
            "exposed_cut_copper_slab",
            WeatherState::Exposed,
            Some("weathered_cut_copper_slab"),
        ),
        (
            "weathered_cut_copper_slab",
            WeatherState::Weathered,
            Some("oxidized_cut_copper_slab"),
        ),
        ("oxidized_cut_copper_slab", WeatherState::Oxidized, None),
    ];

    const WAXED_NAMES: &[&str] = &[
        "waxed_copper_block",
        "waxed_exposed_copper",
        "waxed_weathered_copper",
        "waxed_oxidized_copper",
        "waxed_cut_copper",
        "waxed_exposed_cut_copper",
        "waxed_weathered_cut_copper",
        "waxed_oxidized_cut_copper",
        "waxed_cut_copper_stairs",
        "waxed_exposed_cut_copper_stairs",
        "waxed_weathered_cut_copper_stairs",
        "waxed_oxidized_cut_copper_stairs",
        "waxed_cut_copper_slab",
        "waxed_exposed_cut_copper_slab",
        "waxed_weathered_cut_copper_slab",
        "waxed_oxidized_cut_copper_slab",
    ];

    const NON_WEATHERING_COPPER: &[&str] =
        &["copper_ore", "deepslate_copper_ore", "raw_copper_block"];

    /// Classification et mapping exhaustifs :
    /// - les 35 blocs dont le nom contient `copper` des données 1.20.1 sont
    ///   tous classés (16 non cirés, 16 cirés, 3 minerais/brut) ;
    /// - chaque famille non cirée suit sa chaîne d'oxydation complète ;
    /// - chaque état de chaque famille (toutes propriétés) se projette sur
    ///   l'état suivant en conservant toutes ses propriétés ;
    /// - l'état oxydé est terminal et n'est pas random-tické ;
    /// - les cirés et minerais/brut ne sont jamais classés ni candidats.
    #[test]
    fn classification_et_mapping_exhaustifs() {
        data();
        let candidates = candidate_blocks();

        // Inventaire complet des blocs « copper » des données.
        let mut data_copper_names: Vec<&str> = (0..crate::minecraft_data::block_count() as u16)
            .map(crate::minecraft_data::block_name)
            .filter(|name| name.contains("copper"))
            .collect();
        data_copper_names.sort_unstable();
        data_copper_names.dedup();
        let mut expected_names: Vec<&str> = COPPER_TABLE.iter().map(|(n, _, _)| *n).collect();
        expected_names.extend_from_slice(WAXED_NAMES);
        expected_names.extend_from_slice(NON_WEATHERING_COPPER);
        expected_names.sort_unstable();
        assert_eq!(
            data_copper_names, expected_names,
            "liste exhaustive des blocs copper 1.20.1"
        );

        // Tous les états de tous les blocs de cuivre non cirés : mapping et
        // conservation des propriétés.
        let total_states = state_count();
        for &(name, age, next_name) in COPPER_TABLE {
            let block = id(name);
            assert_eq!(weather_state(block), Some(age), "{name} âge");
            assert!(is_weathering_copper(block), "{name} ChangeOverTimeBlock");
            assert_eq!(age.ordinal(), age as usize);
            let expected_next = next_name.map(id);
            assert_eq!(next_block(block), expected_next, "{name} suivant");
            assert_eq!(
                is_randomly_ticking(block),
                expected_next.is_some(),
                "{name} isRandomlyTicking"
            );
            assert_eq!(
                candidates.contains(&block),
                expected_next.is_some(),
                "{name} pré-filtre"
            );
            let state = default_state(block);
            assert_eq!(
                random_tick_dispatch(state),
                if expected_next.is_some() {
                    RandomTickKind::World
                } else {
                    RandomTickKind::None
                },
                "{name} dispatch"
            );

            let mut seen_states = 0usize;
            for raw in 0..total_states as u32 {
                let st = raw as u16;
                if block_of_state(st) != block {
                    continue;
                }
                seen_states += 1;
                match expected_next {
                    Some(next) => {
                        let mapped = next_state(st)
                            .unwrap_or_else(|| panic!("{name} état {st} sans suivant"));
                        assert_eq!(block_of_state(mapped), next, "{name} → bloc suivant");
                        assert_eq!(
                            state_properties(mapped),
                            state_properties(st),
                            "{name} : propriétés conservées pour {st}"
                        );
                    }
                    None => assert_eq!(next_state(st), None, "{name} oxydé terminal : {st}"),
                }
            }
            assert!(seen_states > 0, "{name} : au moins un état");
        }

        // Blocs cirés : exclus (jamais classés, jamais candidats, jamais
        // tickés), y compris dans tous leurs états.
        for &name in WAXED_NAMES {
            let block = id(name);
            assert_eq!(weather_state(block), None, "{name} ciré non classé");
            assert!(!is_weathering_copper(block));
            assert!(!is_randomly_ticking(block));
            assert_eq!(next_block(block), None);
            assert!(!candidates.contains(&block), "{name} hors pré-filtre");
            let default = default_state(block);
            assert_eq!(random_tick_dispatch(default), RandomTickKind::None);
            assert_eq!(next_state(default), None);
            for raw in 0..total_states as u32 {
                let st = raw as u16;
                if block_of_state(st) == block {
                    assert_eq!(next_state(st), None, "{name} état {st}");
                }
            }
        }

        // Minerais, cuivre brut et blocs ordinaires : jamais concernés.
        for &name in &["copper_ore", "deepslate_copper_ore", "raw_copper_block"] {
            let block = id(name);
            assert_eq!(weather_state(block), None, "{name}");
            assert!(!is_weathering_copper(block));
            assert!(!is_randomly_ticking(block));
            assert_eq!(next_block(block), None);
            assert!(!candidates.contains(&block));
            assert_eq!(
                random_tick_dispatch(default_state(block)),
                RandomTickKind::None
            );
        }
        assert_eq!(weather_state(BLOCK_STONE), None);
        assert!(!is_weathering_copper(BLOCK_STONE));
        assert!(!is_randomly_ticking(BLOCK_STONE));
        assert_eq!(next_block(BLOCK_STONE), None);
        assert_eq!(next_state(default_state(BLOCK_STONE)), None);
    }

    /// Conservation explicite des propriétés des escaliers et dalles sur les
    /// 4 âges (facing/half/shape/waterlogged et type/waterlogged).
    #[test]
    fn proprietes_escaliers_et_dalles_conservees() {
        data();
        let stairs_props = [
            ("facing", "east"),
            ("half", "top"),
            ("shape", "outer_right"),
            ("waterlogged", "true"),
        ];
        let slab_props = [("type", "double"), ("waterlogged", "true")];
        let stair_chain = [
            "cut_copper_stairs",
            "exposed_cut_copper_stairs",
            "weathered_cut_copper_stairs",
            "oxidized_cut_copper_stairs",
        ];
        let slab_chain = [
            "cut_copper_slab",
            "exposed_cut_copper_slab",
            "weathered_cut_copper_slab",
            "oxidized_cut_copper_slab",
        ];
        for chain in [&stair_chain[..], &slab_chain[..]] {
            let props = if chain[0].ends_with("stairs") {
                &stairs_props[..]
            } else {
                &slab_props[..]
            };
            let mut current = state_with(id(chain[0]), props).unwrap();
            for &next in &chain[1..] {
                current = next_state(current).expect("état suivant");
                assert_eq!(block_of_state(current), id(next), "famille conservée");
                for (name, value) in props {
                    assert_eq!(property(current, name), Some(*value), "{next}.{name}");
                }
            }
            assert_eq!(next_state(current), None, "chaîne terminale");
        }
    }

    /// `getChanceModifier` et formule `(k+1)/(k+j+1)` au carré.
    #[test]
    fn chance_modifier_et_formule() {
        assert_eq!(get_chance_modifier(WeatherState::Unaffected), 0.75);
        assert_eq!(get_chance_modifier(WeatherState::Exposed), 1.0);
        assert_eq!(get_chance_modifier(WeatherState::Weathered), 1.0);
        assert_eq!(get_chance_modifier(WeatherState::Oxidized), 1.0);

        // Aucun voisin : f = 1 → chance = modificateur.
        assert_eq!(oxidation_chance(WeatherState::Unaffected, 0, 0), 0.75);
        assert_eq!(oxidation_chance(WeatherState::Exposed, 0, 0), 1.0);
        // 3 voisins de même âge : f = 1/4 → 1/16 * 0.75.
        assert_eq!(
            oxidation_chance(WeatherState::Unaffected, 3, 0),
            0.75 * 0.0625
        );
        assert_eq!(oxidation_chance(WeatherState::Weathered, 3, 0), 0.0625);
        // 2 plus oxydés, 1 même âge : f = 3/4 → 9/16.
        let c = oxidation_chance(WeatherState::Exposed, 1, 2);
        assert!((c - 0.5625).abs() < 1e-6, "{c}");
        // Plus de voisins oxydés accélère (f → 1).
        assert_eq!(oxidation_chance(WeatherState::Exposed, 0, 3), 1.0);
    }

    /// Scan de voisins : comptage j/k, exclusion de soi, des blocs cirés et
    /// des positions hors rayon de Manhattan 4 ; un voisin moins oxydé bloque.
    #[test]
    fn scan_voisins_comptage_et_blocage() {
        data();
        let pos = (8, 300, 8);
        let mut world = empty_world(11);
        world.set_block_world(pos.0, pos.1, pos.2, id("copper_block"));
        assert_eq!(
            scan_neighbors(&world, pos, WeatherState::Unaffected),
            Some((0, 0)),
            "seul : aucun voisin compté (soi exclu)"
        );

        // 3 voisins de même âge (formes différentes : toutes ChangeOverTime).
        world.set_block_world(9, 300, 8, id("cut_copper"));
        world.set_block_world(8, 301, 8, id("cut_copper_stairs"));
        world.set_block_world(8, 300, 7, id("cut_copper_slab"));
        // 1 voisin plus oxydé à distance de Manhattan 4.
        world.set_block_world(12, 300, 8, id("oxidized_copper"));
        // Blocs cirés et ordinaires : ignorés.
        world.set_block_world(7, 300, 8, id("waxed_exposed_copper"));
        world.set_block_world(8, 299, 8, BLOCK_STONE);
        assert_eq!(
            scan_neighbors(&world, pos, WeatherState::Unaffected),
            Some((3, 1)),
            "3 même âge + 1 plus oxydé ; cirés/pierre ignorés"
        );

        // Un moins oxydé (exposed pour weathered) à distance 4 : retour None.
        let mut world = empty_world(12);
        let center = (8, 300, 8);
        world.set_block_world(center.0, center.1, center.2, id("weathered_copper"));
        world.set_block_world(center.0 + 4, center.1, center.2, id("exposed_copper"));
        world.set_block_world(center.0 - 1, center.1, center.2, id("oxidized_copper"));
        assert_eq!(
            scan_neighbors(&world, center, WeatherState::Weathered),
            None,
            "voisin plus jeune à Manhattan 4 : oxydation bloquée"
        );

        // Le même voisin plus jeune à distance 5 (hors rayon) est ignoré.
        let mut world = empty_world(13);
        world.set_block_world(center.0, center.1, center.2, id("weathered_copper"));
        world.set_block_world(center.0 + 5, center.1, center.2, id("exposed_copper"));
        world.set_block_world(center.0, center.1, center.2 + 4, id("oxidized_copper"));
        assert_eq!(
            scan_neighbors(&world, center, WeatherState::Weathered),
            Some((0, 1)),
            "distance 5 exclue, distance 4 incluse"
        );
    }

    /// RNG déterministe : pour 20 graines (et au-delà), l'issue de
    /// `random_tick` correspond exactement à la formule Vanilla :
    /// `rand01 < 0.05688889` puis `rand01 < f² * modificateur`, avec la même
    /// consommation RNG (deux tirages si le premier passe, un seul sinon).
    #[test]
    fn rng_deterministe_formule_vanilla_sur_20_graines() {
        data();
        let pos = (8, 300, 8);
        let copper = id("copper_block");
        let exposed = id("exposed_copper");
        let mut world = empty_world(20);

        let mut changes = 0u32;
        let mut misses = 0u32;
        for i in 1..=200u32 {
            // Mélange les petites graines : les états xorshift bruts 1..200
            // ont tous un premier tirage très proche de 0.
            let seed = i.wrapping_mul(0x9E37_79B9) | 1;
            world.set_block_world(pos.0, pos.1, pos.2, copper);
            let mut rng = seed;
            let mut expected_rng = seed;
            let first_passes = rand01(&mut expected_rng) < RANDOM_TICK_CHANCE;
            let second_passes = first_passes && rand01(&mut expected_rng) < 0.75;
            let expected = if second_passes { exposed } else { copper };

            let dirty = random_tick(&mut world, pos, &mut rng);
            let actual = world.get_block_world(pos.0, pos.1, pos.2);
            assert_eq!(actual, expected, "graine {seed} : état attendu");
            assert_eq!(
                rng, expected_rng,
                "graine {seed} : consommation RNG identique à la formule"
            );
            assert_eq!(
                dirty.is_empty(),
                actual == copper,
                "graine {seed} : chunks sales cohérents"
            );
            if actual != copper {
                assert_eq!(dirty, vec![(0, 0)]);
                changes += 1;
            } else if !first_passes {
                misses += 1;
            }
            if i <= 20 {
                // Les 20 premiers cas explicitement couverts par la boucle.
                assert_eq!(actual, expected);
            }
        }
        assert!(changes > 0, "des graines réussissent l'oxydation");
        assert!(misses > 0, "des graines échouent au premier tirage");
    }

    /// Formule avec voisins : même âge (j) et plus oxydés (k) modifient la
    /// chance, un voisin plus jeune bloque sans consommer le second tirage.
    #[test]
    fn rng_deterministe_avec_voisins_et_blocage() {
        data();
        let pos = (8, 300, 8);
        // copper_block entouré de 2 même âge + 1 plus oxydé :
        // j = 2, k = 1 → f = 2/4 = 0.5 → chance = 0.25 * 0.75 = 0.1875.
        let mut world = empty_world(21);
        world.set_block_world(pos.0, pos.1, pos.2, id("copper_block"));
        world.set_block_world(9, 300, 8, id("cut_copper"));
        world.set_block_world(8, 300, 9, id("cut_copper_stairs"));
        world.set_block_world(7, 300, 8, id("exposed_copper"));
        assert_eq!(
            scan_neighbors(&world, pos, WeatherState::Unaffected),
            Some((2, 1))
        );
        let expected_chance = oxidation_chance(WeatherState::Unaffected, 2, 1);
        assert!((expected_chance - 0.1875).abs() < 1e-6);
        for i in 1..=20u32 {
            let seed = i.wrapping_mul(0x9E37_79B9) | 1;
            world.set_block_world(pos.0, pos.1, pos.2, id("copper_block"));
            let mut rng = seed;
            let mut expected_rng = seed;
            let first = rand01(&mut expected_rng) < RANDOM_TICK_CHANCE;
            let second = first && rand01(&mut expected_rng) < expected_chance;
            random_tick(&mut world, pos, &mut rng);
            assert_eq!(
                world.get_block_world(pos.0, pos.1, pos.2),
                if second { id("exposed_copper") } else { id("copper_block") },
                "graine {seed} avec voisins"
            );
            assert_eq!(rng, expected_rng, "graine {seed} RNG");
        }

        // Blocage : weathered (2) avec un voisin exposed (1) à Manhattan 4.
        // `applyChangeOverTime` retourne avant le second tirage : aucun
        // changement, RNG intact ; `random_tick` ne consomme que son tirage
        // initial (comme `onRandomTick` Java).
        let mut world = empty_world(22);
        world.set_block_world(pos.0, pos.1, pos.2, id("weathered_copper"));
        world.set_block_world(pos.0 + 4, pos.1, pos.2, id("exposed_copper"));
        let weathered_default = default_state(id("weathered_copper"));
        assert_eq!(
            scan_neighbors(&world, pos, WeatherState::Weathered),
            None
        );
        for i in 1..=20u32 {
            let seed = i.wrapping_mul(0x9E37_79B9) | 1;
            let mut rng = seed;
            let dirty = apply_change_over_time(
                &mut world,
                pos,
                weathered_default,
                WeatherState::Weathered,
                &mut rng,
            );
            assert!(dirty.is_empty(), "bloqué (graine {seed})");
            assert_eq!(rng, seed, "aucun tirage de chance quand bloqué");

            let mut rng = seed;
            let mut expected_rng = seed;
            let _ = rand01(&mut expected_rng);
            let dirty = random_tick(&mut world, pos, &mut rng);
            assert!(dirty.is_empty(), "random_tick bloqué (graine {seed})");
            assert_eq!(
                rng, expected_rng,
                "seul le tirage initial est consommé quand bloqué"
            );
            assert_eq!(
                world.get_block_world(pos.0, pos.1, pos.2),
                id("weathered_copper")
            );
        }
    }

    /// État oxydé terminal, blocs cirés et blocs non oxydables : le random
    /// tick ne change rien et ne consomme pas le RNG.
    #[test]
    fn etat_terminal_waxed_et_non_oxydable_inchanges() {
        data();
        let pos = (8, 300, 8);
        for name in [
            "oxidized_copper",
            "oxidized_cut_copper",
            "oxidized_cut_copper_stairs",
            "oxidized_cut_copper_slab",
            "waxed_copper_block",
            "waxed_exposed_copper",
            "waxed_weathered_cut_copper",
            "waxed_oxidized_cut_copper_stairs",
            "copper_ore",
            "deepslate_copper_ore",
            "raw_copper_block",
        ] {
            let mut world = empty_world(23);
            let block = id(name);
            world.set_block_world(pos.0, pos.1, pos.2, block);
            let mut rng = 0xDEAD_BEEF;
            let before = rng;
            for _ in 0..100 {
                let dirty = random_tick(&mut world, pos, &mut rng);
                assert!(dirty.is_empty(), "{name} inchangé");
            }
            assert_eq!(world.get_block_world(pos.0, pos.1, pos.2), block, "{name}");
            assert_eq!(rng, before, "{name} : RNG non consommé");
        }
    }

    /// Chaînes complètes par random ticks directs (cuivre → exposé → altéré →
    /// oxydé → terminal) et propriétés conservées à chaque étape.
    #[test]
    fn oxydation_par_etapes_puis_terminale() {
        data();
        let pos = (8, 300, 8);
        let mut world = empty_world(24);
        let stairs = state_with(
            id("cut_copper_stairs"),
            &[
                ("facing", "east"),
                ("half", "top"),
                ("shape", "outer_right"),
                ("waterlogged", "true"),
            ],
        )
        .unwrap();
        world.set_state_world(pos.0, pos.1, pos.2, stairs);
        let chain = [
            "cut_copper_stairs",
            "exposed_cut_copper_stairs",
            "weathered_cut_copper_stairs",
            "oxidized_cut_copper_stairs",
        ];
        let mut rng = 0x1234_5678u32;
        for expected_name in &chain[1..] {
            let before = world.get_state_world(pos.0, pos.1, pos.2);
            let mut advanced = false;
            for _ in 0..10_000 {
                let dirty = random_tick(&mut world, pos, &mut rng);
                let after = world.get_state_world(pos.0, pos.1, pos.2);
                if after != before {
                    assert_eq!(dirty, vec![(0, 0)], "chunk marqué sale");
                    advanced = true;
                    break;
                }
            }
            assert!(advanced, "transition vers {expected_name}");
            let state = world.get_state_world(pos.0, pos.1, pos.2);
            assert_eq!(block_of_state(state), id(expected_name));
            assert_eq!(property(state, "facing"), Some("east"));
            assert_eq!(property(state, "half"), Some("top"));
            assert_eq!(property(state, "shape"), Some("outer_right"));
            assert_eq!(property(state, "waterlogged"), Some("true"));
        }
        // Oxydé : plus aucune transition même sur 2000 random ticks.
        let terminal = world.get_state_world(pos.0, pos.1, pos.2);
        for _ in 0..2000 {
            assert!(random_tick(&mut world, pos, &mut rng).is_empty());
        }
        assert_eq!(world.get_state_world(pos.0, pos.1, pos.2), terminal);
    }

    /// Intégration au passage de random ticks **du monde** (`World::tick`) :
    /// un bloc de cuivre posé finit par s'oxyder (état modifié et chunk
    /// renvoyé sale), tandis qu'un bloc ciré et un bloc ordinaire du même
    /// chunk restent inchangés.
    #[test]
    fn integration_world_tick_oxyde_le_cuivre() {
        data();
        let mut world = empty_world(0xC0FF_EEu32);
        let pos = (8, 300, 8);
        let copper = id("copper_block");
        let waxed = id("waxed_copper_block");
        let exposed = id("exposed_copper");
        world.set_block_world(pos.0, pos.1, pos.2, copper);
        world.set_block_world(4, 300, 8, waxed);
        world.set_block_world(12, 300, 8, BLOCK_STONE);
        // Taux élevé pour atteindre un bloc isolé sans dizaines de milliers
        // de ticks (le tirage de position reste le PRNG du monde).
        world.set_random_tick_speed(2048);

        let mut changed_on_tick = None;
        for _ in 0..3000 {
            let dirty = world.tick();
            let state = world.get_block_world(pos.0, pos.1, pos.2);
            if state != copper {
                changed_on_tick = Some((state, dirty));
                break;
            }
        }
        let (state, dirty) = changed_on_tick.expect("le cuivre s'oxyde via World::tick");
        assert!(
            [exposed, id("weathered_copper"), id("oxidized_copper")].contains(&state),
            "état d'oxydation valide : {}",
            crate::minecraft_data::block_name(state)
        );
        assert!(dirty.contains(&(0, 0)), "le chunk modifié est renvoyé sale");
        assert_eq!(world.get_block_world(4, 300, 8), waxed, "ciré inchangé");
        assert_eq!(
            world.get_block_world(12, 300, 8),
            BLOCK_STONE,
            "bloc ordinaire inchangé"
        );
    }

    /// `HoneycombItem.WAXABLES` : les 16 blocs non cirés ont leur variante
    /// cirée dans le registre Prismarine, et les blocs non concernés renvoient
    /// `None` (les variantes déjà cirées ne se re-cirent pas).
    #[test]
    fn table_waxables_couvre_les_16_blocs_de_cuivre() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let unwaxed = [
            "copper_block",
            "exposed_copper",
            "weathered_copper",
            "oxidized_copper",
            "cut_copper",
            "exposed_cut_copper",
            "weathered_cut_copper",
            "oxidized_cut_copper",
            "cut_copper_slab",
            "exposed_cut_copper_slab",
            "weathered_cut_copper_slab",
            "oxidized_cut_copper_slab",
            "cut_copper_stairs",
            "exposed_cut_copper_stairs",
            "weathered_cut_copper_stairs",
            "oxidized_cut_copper_stairs",
        ];
        for name in unwaxed {
            let waxed = waxed_block_for(name).unwrap_or_else(|| panic!("ciré pour {name}"));
            assert_eq!(waxed, format!("waxed_{name}"));
            assert!(
                crate::minecraft_data::id_by_name(waxed).is_some(),
                "bloc {waxed} présent dans le registre"
            );
            assert_eq!(waxed_block_for(waxed), None, "{waxed} déjà ciré");
        }
        assert_eq!(waxed_block_for("pumpkin"), None);
        assert_eq!(waxed_block_for("waxed_copper_block"), None);
    }
}
