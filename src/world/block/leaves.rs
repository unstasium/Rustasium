// world/block/leaves.rs — Distance et décomposition des **feuilles** (Vanilla
// `LeavesBlock`, 1.20.1).
//
// Port fidèle de `LeavesBlock` :
//   - `DECAY_DISTANCE` = 7, propriétés `distance` (1..7), `persistent`,
//     `waterlogged` ;
//   - `updateShape` (`neighbor_update`) : replanifie l'eau si `waterlogged`,
//     puis planifie un tick du bloc à 1 tick si `getDistanceAt(voisin) + 1 != 1`
//     ou diffère de la `distance` courante (`LeavesBlock.updateShape`) ; chaque
//     voisin modifié propage ainsi la décroissance de proche en proche ;
//   - `tick` (`scheduled_tick`) : `updateDistance` sur les 6 voisins
//     (`min(getDistanceAt(voisin) + 1, 7)`) et écrit la nouvelle `distance` via
//     `setBlock(..., 3)`, ce qui notifie le voisinage (cascade) ;
//   - `randomTick` : une feuille **décomposée** (`!persistent && distance == 7`)
//     dépose son butin (`pending_leaf_drops`, drainé par l'app comme les autres
//     butins du monde) puis est retirée (`removeBlock(pos, false)`) ;
//   - `getStateForPlacement` (`state_for_placement`) : `persistent = true`,
//     `waterlogged` selon le fluide de la case, puis `updateDistance`.
//
// `distance_from_logs` (parcours en largeur plafonné à 7) reste fourni comme
// utilitaire de vérification (même minimum que la propagation de proche en
// proche de Vanilla) ; le jeu passe désormais par les ticks planifiés.
use std::collections::VecDeque;
use std::sync::OnceLock;

use crate::world::block::{block_of_state, edit_world, property, state_with, state_with_over};
use crate::world::chunk::BLOCK_AIR;
use crate::world::fluid::{fluid_of_state_or_waterlogged, FluidKind};
use crate::world::tick::{Pos, TickPriority};
use crate::world::world::{ChunkKey, PosSet, World};

/// `LeavesBlock.DECAY_DISTANCE` : distance maximale (décomposition à 7).
pub const DECAY_DISTANCE: u32 = 7;
/// `LeavesBlock.TICK_DELAY` : délai des ticks planifiés de recalcul (1 tick).
pub const TICK_DELAY: u32 = 1;

/// Blocs de feuilles (`*_leaves`, y compris `azalea_leaves`) : pré-filtre par
/// palette du passage de random ticks.
pub fn leaves_blocks() -> &'static [u16] {
    static BLOCKS: OnceLock<Vec<u16>> = OnceLock::new();
    if crate::minecraft_data::block_count() == 0 {
        return &[];
    }
    BLOCKS.get_or_init(|| {
        (0..crate::minecraft_data::block_count() as u16)
            .filter(|&b| crate::minecraft_data::block_name(b).ends_with("_leaves"))
            .collect()
    })
}

/// Vrai si `block` est un bloc de feuilles.
pub fn is_leaves(block: u16) -> bool {
    crate::minecraft_data::block_name(block).ends_with("_leaves")
}

/// `getOptionalDistanceAt(state).isPresent()` : le bloc porte la propriété
/// `distance` (feuille).
pub fn has_distance(state: u16) -> bool {
    property(state, "distance").is_some()
}

/// `decaying(state)` : `!persistent && distance == 7`.
pub fn decaying(state: u16) -> bool {
    property(state, "persistent") != Some("true") && property(state, "distance") == Some("7")
}

/// `LeavesBlock.getDistanceAt(BlockState)` : bûche (`#logs`) → 0, feuille → sa
/// `distance`, sinon 7.
///
/// `#logs` n'est pas dans les tags reconstruits du worldgen (`tags.rs`) :
/// liste locale documentée (bûches, bois, tiges/hyphes et leurs variantes
/// écorcées), équivalente au tag officiel pour les blocs du moteur.
fn get_distance_at(state: u16) -> u32 {
    let block = block_of_state(state);
    let name = crate::minecraft_data::block_name(block);
    if is_log_name(name) {
        return 0;
    }
    property(state, "distance")
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(DECAY_DISTANCE)
}

/// `#minecraft:logs` approximé par les noms (`*_log`, `*_wood`, `*_stem`,
/// `*_hyphae`).
fn is_log_name(name: &str) -> bool {
    name.ends_with("_log")
        || name.ends_with("_wood")
        || name.ends_with("_stem")
        || name.ends_with("_hyphae")
}

/// Vrai si `block` est une bûche (`#logs`).
pub fn is_log(block: u16) -> bool {
    is_log_name(crate::minecraft_data::block_name(block))
}

const NEIGHBORS_6: [(i32, i32, i32); 6] = [
    (1, 0, 0),
    (-1, 0, 0),
    (0, 1, 0),
    (0, -1, 0),
    (0, 0, 1),
    (0, 0, -1),
];

/// `LeavesBlock.updateDistance` : `min(getDistanceAt(voisin) + 1, 7)` sur les
/// 6 voisins, écrit dans la propriété `distance` de `state`.
pub fn update_distance(world: &World, pos: Pos, state: u16) -> u16 {
    let mut i = DECAY_DISTANCE;
    for (dx, dy, dz) in NEIGHBORS_6 {
        let neighbor = world.get_state_world(pos.0 + dx, pos.1 + dy, pos.2 + dz);
        i = i.min(get_distance_at(neighbor) + 1);
        if i == 1 {
            break;
        }
    }
    if i == get_distance_at(state) && has_distance(state) {
        // Même distance : aucun état modifié (comme `setValue` avec la valeur
        // courante, qui renvoie le même état immuable).
        return state;
    }
    let distance = i.to_string();
    state_with_over(state, &[("distance", distance.as_str())]).unwrap_or(state)
}

/// `LeavesBlock.getStateForPlacement` : `persistent = true`,
/// `waterlogged = fluide de la case == eau`, puis `updateDistance`.
pub fn state_for_placement(world: &World, pos: Pos, block_id: u16) -> u16 {
    let waterlogged = fluid_of_state_or_waterlogged(world.get_state_world(pos.0, pos.1, pos.2))
        == Some(FluidKind::Water);
    let base = state_with(
        block_id,
        &[
            ("persistent", "true"),
            ("waterlogged", if waterlogged { "true" } else { "false" }),
        ],
    )
    .unwrap_or(block_id);
    update_distance(world, pos, base)
}

/// `LeavesBlock.updateShape` (hook de voisinage) : si `waterlogged`, replanifie
/// un tick d'eau ; puis si `getDistanceAt(voisin) + 1 != 1` ou diffère de la
/// `distance` courante d'un voisin, planifie un tick de feuille à 1 tick.
///
/// Le hook du moteur reçoit la feuille sans la direction du voisin modifié :
/// on évalue les 6 directions, ce qui planifie au plus un tick (dédupliqué)
/// dont le calcul `updateDistance` reste identique à Vanilla.
pub fn neighbor_update(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let block = block_of_state(state);
    if !is_leaves(block) {
        return Vec::new();
    }
    if property(state, "waterlogged") == Some("true") {
        world.schedule_fluid_tick(pos, FluidKind::Water, FluidKind::Water.tick_delay());
    }
    let current = property(state, "distance").and_then(|v| v.parse::<u32>().ok());
    for (dx, dy, dz) in NEIGHBORS_6 {
        let neighbor = world.get_state_world(pos.0 + dx, pos.1 + dy, pos.2 + dz);
        let i = get_distance_at(neighbor) + 1;
        if i != 1 || current != Some(i) {
            world.schedule_block_tick(pos, block, TICK_DELAY, TickPriority::Normal);
            break;
        }
    }
    Vec::new()
}

/// `LeavesBlock.tick` : recalcule `distance` depuis les 6 voisins et écrit
/// l'état (`setBlock(pos, updateDistance, 3)`). Renvoie le chunk modifié.
pub fn scheduled_tick(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if !is_leaves(block_of_state(state)) {
        return dirty;
    }
    let next = update_distance(world, pos, state);
    if next != state {
        edit_world(world, pos, next, &mut dirty);
    }
    dirty
}

/// `updateDistance` par parcours en largeur : distance de la feuille à la
/// bûche la plus proche (1 = adjacente), plafonnée à [`DECAY_DISTANCE`].
///
/// Le parcours ne traverse que des feuilles ; une bûche rencontrée termine le
/// chemin. Un parcours depuis `pos` trouve le minimum des chemins, comme la
/// propagation de proche en proche de Vanilla (utilisé par les tests et comme
/// vérification indépendante des ticks planifiés).
pub fn distance_from_logs(world: &World, pos: Pos) -> u32 {
    let mut visited: PosSet = PosSet::default();
    let mut queue: VecDeque<(Pos, u32)> = VecDeque::new();
    visited.insert(pos);
    queue.push_back((pos, 0));
    while let Some((p, depth)) = queue.pop_front() {
        if depth >= DECAY_DISTANCE {
            continue;
        }
        for (dx, dy, dz) in NEIGHBORS_6 {
            let next = (p.0 + dx, p.1 + dy, p.2 + dz);
            if !visited.insert(next) {
                continue;
            }
            let state = world.get_state_world(next.0, next.1, next.2);
            if is_log(block_of_state(state)) {
                return depth + 1;
            }
            if is_leaves(block_of_state(state)) {
                queue.push_back((next, depth + 1));
            }
        }
    }
    DECAY_DISTANCE
}

/// `LeavesBlock.randomTick` : une feuille décomposée (`!persistent && distance
/// == 7`) dépose son butin puis est retirée ; sinon rien.
///
/// Renvoie les chunks dont un état a changé (vide si la feuille est persistante
/// ou si `distance < 7`).
pub fn random_tick(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if !is_leaves(block_of_state(state)) || !decaying(state) {
        return dirty;
    }
    if edit_world(world, pos, BLOCK_AIR, &mut dirty) {
        world.pending_leaf_drops.push((pos, state));
    }
    dirty
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::{default_state, property, state_with};
    use crate::world::chunk::{Chunk, BLOCK_AIR, BLOCK_OAK_LEAVES, BLOCK_OAK_LOG, BLOCK_STONE};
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

    #[test]
    fn feuilles_et_buches_reconnues() {
        data();
        let blocks = leaves_blocks();
        assert!(blocks.contains(&BLOCK_OAK_LEAVES));
        for &b in blocks {
            assert!(is_leaves(b), "bloc {b} non reconnu comme feuille");
        }
        assert!(is_log(BLOCK_OAK_LOG));
        assert!(is_log(
            crate::minecraft_data::id_by_name("stripped_oak_wood").unwrap()
        ));
        assert!(is_log(
            crate::minecraft_data::id_by_name("crimson_stem").unwrap()
        ));
        assert!(!is_log(BLOCK_STONE));
        assert!(!is_log(BLOCK_OAK_LEAVES));
    }

    /// Feuille isolée (distance 7, non persistante) : le random tick la
    /// décompose et met son état en file de butin.
    #[test]
    fn feuille_isolee_se_decompose() {
        data();
        let mut world = empty_world(1);
        let leaf = state_with(BLOCK_OAK_LEAVES, &[("distance", "7")]).unwrap();
        world.set_state_world(8, 300, 8, leaf);
        assert!(decaying(leaf));
        let dirty = random_tick(&mut world, (8, 300, 8));
        assert_eq!(world.get_block_world(8, 300, 8), BLOCK_AIR);
        assert_eq!(dirty, vec![(0, 0)]);
        let drops = world.take_leaf_drops();
        assert_eq!(drops, vec![((8, 300, 8), leaf)]);
    }

    /// Feuille persistante : jamais décomposée, même à distance 7.
    #[test]
    fn feuille_persistante_ne_se_decompose_pas() {
        data();
        let mut world = empty_world(2);
        let leaf = state_with(
            BLOCK_OAK_LEAVES,
            &[("distance", "7"), ("persistent", "true")],
        )
        .unwrap();
        world.set_state_world(8, 300, 8, leaf);
        assert!(!decaying(leaf));
        assert!(random_tick(&mut world, (8, 300, 8)).is_empty());
        assert_eq!(world.get_block_world(8, 300, 8), BLOCK_OAK_LEAVES);
        assert!(world.take_leaf_drops().is_empty());
    }

    /// `tick` : distance recalculée sur les voisins immédiats (1 près d'une
    /// bûche, 2 près d'une feuille à distance 1…), sans retirer la feuille.
    #[test]
    fn distance_depuis_la_buche_par_ticks_planifies() {
        data();
        let mut world = empty_world(3);
        world.set_block_world(0, 300, 8, BLOCK_OAK_LOG);
        let leaf = state_with(BLOCK_OAK_LEAVES, &[("distance", "7")]).unwrap();
        for x in 1..=6 {
            world.set_state_world(x, 300, 8, leaf);
        }
        let dirty = scheduled_tick(&mut world, (1, 300, 8));
        assert_eq!(dirty, vec![(0, 0)]);
        assert_eq!(
            property(world.get_state_world(1, 300, 8), "distance"),
            Some("1")
        );
        scheduled_tick(&mut world, (2, 300, 8));
        assert_eq!(
            property(world.get_state_world(2, 300, 8), "distance"),
            Some("2")
        );
        for x in 3..=6 {
            scheduled_tick(&mut world, (x, 300, 8));
        }
        assert_eq!(world.get_block_world(6, 300, 8), BLOCK_OAK_LEAVES);
        assert_eq!(
            property(world.get_state_world(6, 300, 8), "distance"),
            Some("6")
        );
        scheduled_tick(&mut world, (6, 300, 8));
        assert_eq!(world.get_block_world(6, 300, 8), BLOCK_OAK_LEAVES);
    }

    /// Borne 7 : `update_distance` plafonne à 7 et `decaying` ne retire que
    /// les feuilles à distance 7 non persistantes.
    #[test]
    fn borne_de_decomposition_a_7() {
        data();
        let mut world = empty_world(4);
        world.set_block_world(0, 300, 8, BLOCK_OAK_LOG);
        let leaf = state_with(BLOCK_OAK_LEAVES, &[("distance", "7")]).unwrap();
        for x in 1..=7 {
            world.set_state_world(x, 300, 8, leaf);
        }
        scheduled_tick(&mut world, (6, 300, 8));
        assert_eq!(world.get_block_world(6, 300, 8), BLOCK_OAK_LEAVES);
        assert_eq!(distance_from_logs(&world, (7, 300, 8)), 7);
        assert!(decaying(world.get_state_world(7, 300, 8)));
        random_tick(&mut world, (7, 300, 8));
        assert_eq!(world.get_block_world(7, 300, 8), BLOCK_AIR);
    }

    /// Distance déjà correcte : `update_distance` ne change rien.
    #[test]
    fn distance_stable_ne_salit_pas() {
        data();
        let mut world = empty_world(5);
        world.set_block_world(0, 300, 8, BLOCK_OAK_LOG);
        let leaf = state_with(BLOCK_OAK_LEAVES, &[("distance", "1")]).unwrap();
        world.set_state_world(1, 300, 8, leaf);
        assert_eq!(update_distance(&world, (1, 300, 8), leaf), leaf);
        assert!(scheduled_tick(&mut world, (1, 300, 8)).is_empty());
        assert_eq!(world.get_state_world(1, 300, 8), leaf);
        assert!(random_tick(&mut world, (1, 300, 8)).is_empty());
        assert_eq!(world.get_state_world(1, 300, 8), leaf);
    }

    /// `updateShape` : retirer la bûche voisine planifie un tick à 1 tick qui
    /// recalcule la distance (7 sans bûche ni feuille proche).
    #[test]
    fn retrait_de_la_buche_planifie_et_propage() {
        data();
        let mut world = empty_world(7);
        world.set_block_world(0, 300, 8, BLOCK_OAK_LOG);
        let leaf = state_with(BLOCK_OAK_LEAVES, &[("distance", "7")]).unwrap();
        for x in 1..=3 {
            world.set_state_world(x, 300, 8, leaf);
        }
        scheduled_tick(&mut world, (1, 300, 8));
        assert_eq!(
            property(world.get_state_world(1, 300, 8), "distance"),
            Some("1")
        );
        world.set_block_world(0, 300, 8, BLOCK_AIR);
        assert!(world.ticks.pending_ticks().iter().any(|t| {
            t.pos == (1, 300, 8)
                && matches!(t.kind, crate::world::tick::TickKind::Block(b) if b == BLOCK_OAK_LEAVES)
        }));
        world.tick();
        assert_eq!(
            property(world.get_state_world(1, 300, 8), "distance"),
            Some("7")
        );
    }

    /// `getStateForPlacement` : `persistent=true`, `waterlogged` selon la case
    /// et `distance` calculée depuis les voisins.
    #[test]
    fn pose_feuille_persistante_et_distance() {
        data();
        let mut world = empty_world(8);
        world.set_block_world(0, 300, 8, BLOCK_OAK_LOG);
        let state = state_for_placement(&world, (1, 300, 8), BLOCK_OAK_LEAVES);
        assert_eq!(property(state, "persistent"), Some("true"));
        assert_eq!(property(state, "waterlogged"), Some("false"));
        assert_eq!(property(state, "distance"), Some("1"));
        let water = crate::world::fluid::fluid_source_state(FluidKind::Water);
        world.set_state_world(2, 300, 8, water);
        let wet = state_for_placement(&world, (2, 300, 8), BLOCK_OAK_LEAVES);
        assert_eq!(property(wet, "waterlogged"), Some("true"));
        assert!(!decaying(wet));
    }

    #[test]
    fn dispatch_et_candidats() {
        data();
        use crate::world::block::{random_tick_dispatch, RandomTickKind};
        let leaf = default_state(BLOCK_OAK_LEAVES);
        assert_eq!(random_tick_dispatch(leaf), RandomTickKind::World);
        assert!(crate::world::block::random_tick_candidate_blocks().contains(&BLOCK_OAK_LEAVES));
        assert!(!is_log(BLOCK_STONE) && !is_leaves(BLOCK_STONE));
        let mut world = empty_world(9);
        world.set_block_world(0, 300, 8, BLOCK_OAK_LOG);
        world.set_state_world(1, 300, 8, leaf);
        let dirty = crate::world::block::scheduled_tick(&mut world, (1, 300, 8), BLOCK_OAK_LEAVES);
        assert!(!dirty.is_empty());
        assert_eq!(
            property(world.get_state_world(1, 300, 8), "distance"),
            Some("1")
        );
    }

    #[test]
    fn parcours_horizontal() {
        data();
        let mut world = empty_world(6);
        world.set_block_world(0, 300, 0, BLOCK_OAK_LOG);
        let leaf = state_with(BLOCK_OAK_LEAVES, &[("distance", "7")]).unwrap();
        for x in 1..=4 {
            world.set_state_world(x, 300, 0, leaf);
        }
        assert_eq!(distance_from_logs(&world, (4, 300, 0)), 4);
        assert_eq!(distance_from_logs(&world, (4, 300, 3)), 7);
    }
}
