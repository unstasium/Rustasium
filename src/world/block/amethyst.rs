// world/block/amethyst.rs — Améthyste (Vanilla `BuddingAmethystBlock`,
// `AmethystClusterBlock`, `AmethystBlock`, 1.20.1).
//
// Port fidèle de `BuddingAmethystBlock.randomTick` :
//   - tirage `random.nextInt(5) == 0` ; s'il échoue, rien d'autre n'est
//     consommé (`GROWTH_CHANCE = 5`) ;
//   - puis une direction est tirée dans `Direction.values()` (ordre Java :
//     DOWN, UP, NORTH, SOUTH, WEST, EAST) ;
//   - la case voisine dans cette direction :
//       · air ou bloc `water` d'amount 8 (`canClusterGrowAtState`) →
//         `small_amethyst_bud` avec `facing = direction` et `waterlogged` =
//         présence d'eau dans la case voisine ;
//       · `small_amethyst_bud` / `medium_amethyst_bud` / `large_amethyst_bud`
//         de même `facing` → stade suivant (`medium` / `large` / cluster),
//         `waterlogged` recalculé depuis l'état voisin ;
//   - écriture `setBlockAndUpdate` (état complet, eau remplacée par le bud
//     waterlogged).
//
// Précisions vérifiées dans `BuddingAmethystBlock.java` :
//   - `facing` vaut la **direction tirée** (direction du bloc de bourgeon vers
//     le cristal, donc opposée au support) — et non l'inverse ;
//   - les cristaux (`AmethystClusterBlock` et les buds) portent bien
//     `.randomTicks()` dans `Blocks.java` (copie des propriétés du cluster),
//     mais n'ont **aucun** `randomTick` : ils héritent du `Block.randomTick`
//     vide. La croissance des buds est donc uniquement pilotée par le bloc
//     `budding_amethyst` voisin, exactement comme en Vanilla ;
//   - `canSurvive`/`updateShape` de `AmethystClusterBlock` : un cristal ne
//     survit que si la face du support opposée à `facing` est pleine
//     (`isFaceSturdy(support, facing)`). Le moteur n'ayant pas de dispatch
//     générique d'`updateShape`, le hook de voisinage (`neighbor_update`) est
//     appelé par `World::on_neighbor_changed` et retire le cristal quand son
//     support disparaît (même règle, déclenchée sur toute édition voisine).
//
// Écarts documentés :
//   - `AmethystBlock.onProjectileHit` (sons `block.amethyst_block.hit` puis
//     `chime`, pitch `0.5 + rand × 1.2`) est porté par
//     `world::projectile_hit` (appelé par `app::mobs::update_projectiles`) ;
//   - le moteur n'a pas de random tick pour les cristaux eux-mêmes (Vanilla
//     les marque `isRandomlyTicking` mais leur `randomTick` est vide : aucun
//     effet observable perdu).
use crate::entity::rand_int;
use crate::world::block::{
    block_of_state, edit_world, is_air_state, property, state_with, state_with_over,
};
use crate::world::chunk::{Face, BLOCK_AIR};
use crate::world::fluid::{
    fluid_of_state, fluid_of_state_or_waterlogged, state_amount, FluidKind,
};
use crate::world::tick::Pos;
use crate::world::world::{ChunkKey, World};

/// `BuddingAmethystBlock.GROWTH_CHANCE`.
pub const GROWTH_CHANCE: u32 = 5;

/// Ordre exact de `Direction.values()` en Java 1.20.1.
const JAVA_DIRECTIONS: [(&str, i32, i32, i32, Face); 6] = [
    ("down", 0, -1, 0, Face::Down),
    ("up", 0, 1, 0, Face::Up),
    ("north", 0, 0, -1, Face::North),
    ("south", 0, 0, 1, Face::South),
    ("west", -1, 0, 0, Face::West),
    ("east", 1, 0, 0, Face::East),
];

fn id(name: &str) -> Option<u16> {
    crate::minecraft_data::id_by_name(name)
}

fn direction_of_facing(facing: &str) -> Option<(&'static str, i32, i32, i32, Face)> {
    JAVA_DIRECTIONS
        .iter()
        .find(|(name, ..)| *name == facing)
        .copied()
}

/// Vrai si `block` est le bloc `budding_amethyst`.
pub fn is_budding_amethyst(block: u16) -> bool {
    crate::world::block::is_installed()
        && crate::minecraft_data::block_name(block) == "budding_amethyst"
}

/// Vrai si `block` est un cristal d'améthyste (`small_amethyst_bud`,
/// `medium_amethyst_bud`, `large_amethyst_bud` ou `amethyst_cluster`).
pub fn is_amethyst_cluster(block: u16) -> bool {
    crate::world::block::is_installed()
        && matches!(
            crate::minecraft_data::block_name(block),
            "small_amethyst_bud"
                | "medium_amethyst_bud"
                | "large_amethyst_bud"
                | "amethyst_cluster"
        )
}

/// Pré-filtre par palette du passage de random ticks : seul le bloc
/// `budding_amethyst` a un `randomTick` non vide dans Vanilla.
pub fn candidate_blocks() -> &'static [u16] {
    static BLOCKS: std::sync::OnceLock<Vec<u16>> = std::sync::OnceLock::new();
    if !crate::world::block::is_installed() {
        return &[];
    }
    BLOCKS.get_or_init(|| id("budding_amethyst").into_iter().collect())
}

/// `BuddingAmethystBlock.canClusterGrowAtState` :
/// `state.isAir() || (state.is(Blocks.WATER) && fluidState.getAmount() == 8)`.
pub fn can_cluster_grow_at_state(state: u16) -> bool {
    if is_air_state(state) {
        return true;
    }
    fluid_of_state(state) == Some(FluidKind::Water) && state_amount(state) == 8
}

/// `BuddingAmethystBlock.randomTick` : croissance d'un cristal sur une case
/// voisine. Renvoie les chunks dont un état a changé.
pub fn random_tick(world: &mut World, pos: Pos, rng: &mut u32) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if !is_budding_amethyst(block_of_state(state)) {
        return dirty;
    }
    // `if (random.nextInt(5) == 0)` : un tirage raté ne consomme pas la
    // direction.
    if rand_int(rng, GROWTH_CHANCE) != 0 {
        return dirty;
    }
    let dir_index = rand_int(rng, JAVA_DIRECTIONS.len() as u32) as usize;
    let (facing, dx, dy, dz, _) = JAVA_DIRECTIONS[dir_index];
    let target = (pos.0 + dx, pos.1 + dy, pos.2 + dz);
    let target_state = world.get_state_world(target.0, target.1, target.2);
    let target_block = block_of_state(target_state);

    let next_block = if can_cluster_grow_at_state(target_state) {
        Some("small_amethyst_bud")
    } else if target_block == id("small_amethyst_bud").unwrap_or(u16::MAX)
        && property(target_state, "facing") == Some(facing)
    {
        Some("medium_amethyst_bud")
    } else if target_block == id("medium_amethyst_bud").unwrap_or(u16::MAX)
        && property(target_state, "facing") == Some(facing)
    {
        Some("large_amethyst_bud")
    } else if target_block == id("large_amethyst_bud").unwrap_or(u16::MAX)
        && property(target_state, "facing") == Some(facing)
    {
        Some("amethyst_cluster")
    } else {
        None
    };

    if let Some(next_name) = next_block {
        let Some(next_id) = id(next_name) else {
            return dirty;
        };
        // `blockstate.getFluidState().getType() == Fluids.WATER` : air → false,
        // eau source → true, bud waterlogged → true.
        let waterlogged = fluid_of_state_or_waterlogged(target_state) == Some(FluidKind::Water);
        let next = state_with(
            next_id,
            &[
                ("facing", facing),
                ("waterlogged", if waterlogged { "true" } else { "false" }),
            ],
        );
        if let Some(next) = next {
            edit_world(world, target, next, &mut dirty);
        }
    }
    dirty
}

/// Vrai si la face `face` de l'état `state` est pleine (approximation exacte
/// de `BlockState.isFaceSturdy` via la forme de collision, cf. `SupportType.FULL`
/// et `Block.isFaceFull`).
pub(crate) fn is_face_sturdy(state: u16, face: Face) -> bool {
    let boxes = crate::physics::collision::block_collision_boxes_for_state(state);
    crate::world::block_model::is_face_full(boxes, face)
}

/// `AmethystClusterBlock.canSurvive` : la face du bloc support (opposé à
/// `facing`) est pleine.
pub fn can_survive(world: &World, pos: Pos, state: u16) -> bool {
    let Some(facing) = property(state, "facing") else {
        return false;
    };
    let Some((_, dx, dy, dz, face)) = direction_of_facing(facing) else {
        return false;
    };
    // `pos.relative(direction.getOpposite())`.
    let support = (pos.0 - dx, pos.1 - dy, pos.2 - dz);
    let support_state = world.get_state_world(support.0, support.1, support.2);
    is_face_sturdy(support_state, face)
}

/// Équivalent du hook `updateShape` d'`AmethystClusterBlock` : retire le
/// cristal si son support n'est plus plein. Appelé par le hook de voisinage
/// (`block::block_neighbor_update`).
pub fn neighbor_update(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if !is_amethyst_cluster(block_of_state(state)) {
        return dirty;
    }
    if !can_survive(world, pos, state) {
        world.pending_piston_drops.push((pos, state));
        edit_world(world, pos, BLOCK_AIR, &mut dirty);
    }
    dirty
}

/// `AmethystClusterBlock.getStateForPlacement` : `facing = face cliquée`,
/// `waterlogged = eau dans la case`.
pub fn placement_state(world: &World, pos: Pos, block: u16, face: Face) -> Option<u16> {
    if !is_amethyst_cluster(block) {
        return None;
    }
    let face_name = match face {
        Face::Down => "down",
        Face::Up => "up",
        Face::North => "north",
        Face::South => "south",
        Face::West => "west",
        Face::East => "east",
    };
    let current = world.get_state_world(pos.0, pos.1, pos.2);
    let waterlogged = fluid_of_state_or_waterlogged(current) == Some(FluidKind::Water);
    state_with(
        block,
        &[
            ("facing", face_name),
            ("waterlogged", if waterlogged { "true" } else { "false" }),
        ],
    )
}

/// État dérivé d'un état de cristal existant en changeant seulement `facing`
/// (utile aux tests/outils) — retourne l'état inchangé si non cristal.
pub fn with_facing(state: u16, facing: &str) -> u16 {
    if !is_amethyst_cluster(block_of_state(state)) {
        return state;
    }
    state_with_over(state, &[("facing", facing)]).unwrap_or(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::{default_state, random_tick_dispatch, state_with, RandomTickKind};
    use crate::world::chunk::Chunk;
    use crate::world::fluid::fluid_state;
    use crate::world::tick::Pos;
    use std::sync::{Arc, Mutex};

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn empty_world(seed: u32) -> World {
        let mut world = World::with_seed(seed);
        world
            .chunks
            .insert((0, 0), Arc::new(Mutex::new(Chunk::new(0, 0))));
        world
    }

    fn block_id(name: &str) -> u16 {
        id(name).unwrap_or_else(|| panic!("bloc {name}"))
    }

    fn find_seed_dir(dir: usize) -> u32 {
        for seed in 1..2_000_000u32 {
            let mut rng = seed;
            if rand_int(&mut rng, 5) != 0 {
                continue;
            }
            if rand_int(&mut rng, 6) as usize == dir {
                return seed;
            }
        }
        panic!("aucune graine pour direction {dir}");
    }

    fn find_seed_non_grow() -> u32 {
        for seed in 1..100_000u32 {
            let mut rng = seed;
            if rand_int(&mut rng, 5) != 0 {
                return seed;
            }
        }
        panic!("aucune graine sans croissance");
    }

    #[test]
    fn dispatch_candidats_et_regles() {
        data();
        let budding = block_id("budding_amethyst");
        let stone = crate::world::chunk::BLOCK_STONE;
        assert!(is_budding_amethyst(budding));
        assert!(!is_budding_amethyst(stone));
        assert!(candidate_blocks().contains(&budding));
        assert_eq!(
            random_tick_dispatch(default_state(budding)),
            RandomTickKind::World
        );
        // Les cristaux sont marqués `randomTicks()` par Vanilla mais leur
        // `randomTick` est vide : aucun dispatch monde nécessaire.
        for name in [
            "small_amethyst_bud",
            "medium_amethyst_bud",
            "large_amethyst_bud",
            "amethyst_cluster",
        ] {
            let b = block_id(name);
            assert!(is_amethyst_cluster(b));
            assert_eq!(random_tick_dispatch(default_state(b)), RandomTickKind::None);
        }

        let air = default_state(crate::world::chunk::BLOCK_AIR);
        let water_src = fluid_state(FluidKind::Water, 0);
        let water_flow = fluid_state(FluidKind::Water, 1);
        assert!(can_cluster_grow_at_state(air));
        assert!(can_cluster_grow_at_state(water_src));
        assert!(!can_cluster_grow_at_state(water_flow));
        assert!(!can_cluster_grow_at_state(default_state(stone)));
        let wet_bud = state_with(
            block_id("small_amethyst_bud"),
            &[("facing", "up"), ("waterlogged", "true")],
        )
        .unwrap();
        assert!(
            !can_cluster_grow_at_state(wet_bud),
            "un bud waterlogged n'est pas Blocks.WATER"
        );
    }

    /// Pour chacune des 6 directions Java : le bud apparaît dans la case
    /// voisine avec `facing = direction` et `waterlogged=false`.
    #[test]
    fn budding_pousse_dans_les_six_directions_avec_facing() {
        data();
        let budding = block_id("budding_amethyst");
        let bud = block_id("small_amethyst_bud");
        for (dir_index, (facing, dx, dy, dz, _)) in JAVA_DIRECTIONS.iter().enumerate() {
            let mut world = empty_world(1 + dir_index as u32);
            world.set_block_world(8, 300, 8, budding);
            let mut rng = find_seed_dir(dir_index);
            let dirty = random_tick(&mut world, (8, 300, 8), &mut rng);
            let target = (8 + dx, 300 + dy, 8 + dz);
            let state = world.get_state_world(target.0, target.1, target.2);
            assert_eq!(
                block_of_state(state),
                bud,
                "bud attendu en direction {facing}"
            );
            assert_eq!(property(state, "facing"), Some(*facing));
            assert_eq!(property(state, "waterlogged"), Some("false"));
            assert_eq!(dirty, vec![(0, 0)]);
        }
    }

    /// Eau source dans la case voisine : le bud est créé `waterlogged=true` et
    /// remplace l'eau ; l'eau courante (amount < 8) et les blocs pleins ne
    /// sont jamais remplacés.
    #[test]
    fn budding_dans_l_eau_waterlog_et_ignore_eau_courante_et_blocs() {
        data();
        let budding = block_id("budding_amethyst");
        let bud = block_id("small_amethyst_bud");
        // direction UP (index 1) : cible au-dessus.
        let dir = 1usize;
        let (facing, dx, dy, dz, _) = JAVA_DIRECTIONS[dir];
        let target = (8 + dx, 300 + dy, 8 + dz);

        let mut world = empty_world(11);
        world.set_block_world(8, 300, 8, budding);
        world.set_state_world(target.0, target.1, target.2, fluid_state(FluidKind::Water, 0));
        let mut rng = find_seed_dir(dir);
        random_tick(&mut world, (8, 300, 8), &mut rng);
        let state = world.get_state_world(target.0, target.1, target.2);
        assert_eq!(block_of_state(state), bud);
        assert_eq!(property(state, "facing"), Some(facing));
        assert_eq!(property(state, "waterlogged"), Some("true"));

        // Eau courante (amount 7) : pas de croissance.
        let mut world = empty_world(12);
        world.set_block_world(8, 300, 8, budding);
        world.set_state_world(target.0, target.1, target.2, fluid_state(FluidKind::Water, 1));
        let mut rng = find_seed_dir(dir);
        let dirty = random_tick(&mut world, (8, 300, 8), &mut rng);
        assert!(dirty.is_empty());
        assert_eq!(
            world.get_block_world(target.0, target.1, target.2),
            crate::world::chunk::BLOCK_WATER,
            "l'eau courante reste"
        );

        // Bloc plein : pas de croissance.
        let mut world = empty_world(13);
        world.set_block_world(8, 300, 8, budding);
        world.set_block_world(target.0, target.1, target.2, crate::world::chunk::BLOCK_STONE);
        let mut rng = find_seed_dir(dir);
        assert!(random_tick(&mut world, (8, 300, 8), &mut rng).is_empty());
        assert_eq!(
            world.get_block_world(target.0, target.1, target.2),
            crate::world::chunk::BLOCK_STONE
        );
    }

    /// Les 4 stades grandissent quand le budding voisin tire la bonne
    /// direction ; le `waterlogged` du bud est conservé à la montée de stade ;
    /// une face différente ne grandit pas.
    #[test]
    fn croissance_des_stades_et_preservation_waterlogged() {
        data();
        let dir = 3usize; // SOUTH
        let (facing, dx, dy, dz, _) = JAVA_DIRECTIONS[dir];
        let target = (8 + dx, 300 + dy, 8 + dz);
        // small → medium → large → cluster, bud waterlogged=true.
        let mut current = block_id("small_amethyst_bud");
        let current_state = state_with(
            current,
            &[("facing", facing), ("waterlogged", "true")],
        )
        .unwrap();
        let mut world = empty_world(21);
        world.set_block_world(8, 300, 8, block_id("budding_amethyst"));
        world.set_state_world(target.0, target.1, target.2, current_state);
        for next_name in ["medium_amethyst_bud", "large_amethyst_bud", "amethyst_cluster"] {
            let mut rng = find_seed_dir(dir);
            random_tick(&mut world, (8, 300, 8), &mut rng);
            let state = world.get_state_world(target.0, target.1, target.2);
            current = block_id(next_name);
            assert_eq!(block_of_state(state), current, "stade {next_name}");
            assert_eq!(property(state, "facing"), Some(facing));
            assert_eq!(property(state, "waterlogged"), Some("true"));
        }
        // Déjà cluster : plus de stade suivant.
        let mut rng = find_seed_dir(dir);
        let snapshot = world.get_state_world(target.0, target.1, target.2);
        assert!(random_tick(&mut world, (8, 300, 8), &mut rng).is_empty());
        assert_eq!(world.get_state_world(target.0, target.1, target.2), snapshot);

        // Bud avec une autre face : aucune croissance. La face `north` exige
        // un support au nord (z+1) pour que le hook `canSurvive` conserve le
        // bud ; le budding est au sud (z-1).
        let mut world = empty_world(22);
        world.set_block_world(8, 300, 8, block_id("budding_amethyst"));
        world.set_block_world(target.0, target.1, target.2 + 1, crate::world::chunk::BLOCK_STONE);
        let wrong = state_with(
            block_id("small_amethyst_bud"),
            &[("facing", "north"), ("waterlogged", "false")],
        )
        .unwrap();
        world.set_state_world(target.0, target.1, target.2, wrong);
        assert_eq!(world.get_state_world(target.0, target.1, target.2), wrong);
        let mut rng = find_seed_dir(dir);
        assert_ne!(facing, "north");
        assert!(random_tick(&mut world, (8, 300, 8), &mut rng).is_empty());
        assert_eq!(world.get_state_world(target.0, target.1, target.2), wrong);
    }

    /// Tirage `nextInt(5) != 0` : aucun changement et seule la première
    /// consommation de RNG a lieu (pas de tirage de direction).
    #[test]
    fn tirage_rate_ne_consomme_pas_la_direction() {
        data();
        let mut world = empty_world(31);
        world.set_block_world(8, 300, 8, block_id("budding_amethyst"));
        let seed = find_seed_non_grow();
        let mut rng = seed;
        let dirty = random_tick(&mut world, (8, 300, 8), &mut rng);
        assert!(dirty.is_empty());
        let mut expected = seed;
        let _ = rand_int(&mut expected, 5);
        assert_eq!(rng, expected, "une seule consommation RNG");
        for (dx, dy, dz) in [(0, 1, 0), (0, -1, 0), (1, 0, 0), (-1, 0, 0), (0, 0, 1), (0, 0, -1)] {
            assert_eq!(
                world.get_block_world(8 + dx, 300 + dy, 8 + dz),
                crate::world::chunk::BLOCK_AIR
            );
        }
        // Un bloc non-budding ne fait rien (même avec une graine favorable).
        let mut rng = find_seed_dir(0);
        assert!(random_tick(&mut world, (0, 300, 0), &mut rng).is_empty());
    }

    /// `canSurvive` et hook de voisinage : retirer le support retire le
    /// cristal (toutes orientations).
    #[test]
    fn cristal_survit_et_tombe_si_support_retire() {
        data();
        let cluster = block_id("amethyst_cluster");
        let stone = crate::world::chunk::BLOCK_STONE;
        let mut world = empty_world(41);
        // Cluster posé au-dessus d'une pierre (facing=up), waterlogged=true.
        world.set_block_world(8, 299, 8, stone);
        let state = state_with(
            cluster,
            &[("facing", "up"), ("waterlogged", "true")],
        )
        .unwrap();
        world.set_state_world(8, 300, 8, state);
        assert_eq!(world.get_state_world(8, 300, 8), state);
        assert!(can_survive(&world, (8, 300, 8), state));

        // Retrait du support : le hook de voisinage retire le cristal et met
        // son état en file de butin.
        world.set_block_world(8, 299, 8, crate::world::chunk::BLOCK_AIR);
        assert_eq!(
            world.get_block_world(8, 300, 8),
            crate::world::chunk::BLOCK_AIR,
            "cristal retiré avec son support"
        );
        assert!(
            world
                .take_piston_drops()
                .iter()
                .any(|&(p, s)| p == (8, 300, 8) && s == state),
            "cristal retiré : butin en file"
        );

        // Même règle pour un cristal latéral (facing=east, support à l'ouest).
        let lateral = state_with(
            cluster,
            &[("facing", "east"), ("waterlogged", "false")],
        )
        .unwrap();
        world.set_block_world(7, 300, 8, stone);
        world.set_state_world(8, 300, 8, lateral);
        assert_eq!(world.get_state_world(8, 300, 8), lateral);
        world.set_block_world(7, 300, 8, crate::world::chunk::BLOCK_AIR);
        assert_eq!(world.get_block_world(8, 300, 8), crate::world::chunk::BLOCK_AIR);
        assert!(
            world
                .take_piston_drops()
                .iter()
                .any(|&(p, s)| p == (8, 300, 8) && s == lateral),
            "cristal latéral retiré : butin en file"
        );
    }

    /// Placement : `facing = face cliquée`, `waterlogged` selon l'eau présente.
    #[test]
    fn placement_etat_et_eau() {
        data();
        let cluster = block_id("amethyst_cluster");
        let mut world = empty_world(51);
        world.set_block_world(8, 300, 8, crate::world::chunk::BLOCK_STONE);
        let state = placement_state(&world, (8, 301, 8), cluster, Face::Up).unwrap();
        assert_eq!(property(state, "facing"), Some("up"));
        assert_eq!(property(state, "waterlogged"), Some("false"));
        world.set_state_world(8, 301, 8, fluid_state(FluidKind::Water, 0));
        let state = placement_state(&world, (8, 301, 8), cluster, Face::South).unwrap();
        assert_eq!(property(state, "facing"), Some("south"));
        assert_eq!(property(state, "waterlogged"), Some("true"));
    }
}
