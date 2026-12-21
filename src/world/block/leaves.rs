// world/block/leaves.rs — Distance et décomposition des **feuilles** (Vanilla
// `LeavesBlock`, 1.20.1).
//
// Port de `LeavesBlock` :
//   - `DECAY_DISTANCE` = 7, propriétés `distance` (1..7), `persistent` ;
//   - `randomTick` : une feuille **décomposée** (`!persistent && distance == 7`)
//     disparaît (`dropResources` + `removeBlock`) ;
//   - `updateDistance`/`getDistanceAt` : distance = 1 + distance du voisin le
//     plus proche, bûche (`#logs`) = 0, plafond 7.
//
// Simplification documentée : Vanilla maintient `distance` par des ticks
// planifiés (`updateShape` → `scheduleTick(pos, this, 1)` → `tick`), le moteur
// n'a pas de hook de voisinage pour planifier ces ticks — le **random tick**
// recalcule la distance par un parcours en largeur plafonné à 7 (résultat
// identique : minimum du chemin par les feuilles jusqu'à une bûche). Les drops
// de ressources ne sont pas modélisés (le moteur n'a pas de ramassage de
// feuilles) ; `waterlogged` est conservé tel quel.
use std::collections::{HashSet, VecDeque};
use std::sync::OnceLock;

use crate::world::block::{block_of_state, edit_world, property, state_with_over};
use crate::world::chunk::BLOCK_AIR;
use crate::world::tick::Pos;
use crate::world::world::{ChunkKey, World};

/// `LeavesBlock.DECAY_DISTANCE` : distance maximale (décomposition à 7).
pub const DECAY_DISTANCE: u32 = 7;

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

/// `getDistanceAt(state)` : bûche (`#logs`) → 0, feuille → sa `distance`,
/// sinon 7.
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

/// `updateDistance` par parcours en largeur : distance de la feuille à la
/// bûche la plus proche (1 = adjacente), plafonnée à [`DECAY_DISTANCE`].
///
/// Le parcours ne traverse que des feuilles ; une bûche rencontrée termine le
/// chemin. Un parcours depuis `pos` trouve le minimum des chemins, comme la
/// propagation de proche en proche de Vanilla.
pub fn distance_from_logs(world: &World, pos: Pos) -> u32 {
    let mut visited: HashSet<Pos> = HashSet::new();
    let mut queue: VecDeque<(Pos, u32)> = VecDeque::new();
    visited.insert(pos);
    queue.push_back((pos, 0));
    while let Some((p, depth)) = queue.pop_front() {
        if depth >= DECAY_DISTANCE {
            continue;
        }
        for (dx, dy, dz) in [
            (1, 0, 0),
            (-1, 0, 0),
            (0, 1, 0),
            (0, -1, 0),
            (0, 0, 1),
            (0, 0, -1),
        ] {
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

/// `LeavesBlock.randomTick` : recalcule la distance, met à jour la propriété,
/// et retire la feuille si elle est décomposée (`distance == 7`).
///
/// Renvoie les chunks dont un état a changé (vide si la feuille est persistante
/// ou si la distance n'a pas bougé).
pub fn random_tick(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if !is_leaves(block_of_state(state)) {
        return dirty;
    }
    // Vanilla `isRandomlyTicking` : `distance == 7 && !persistent` ; la
    // distance est recalculée ici (cf. doc de module), donc toute feuille non
    // persistante est traitée.
    if property(state, "persistent") == Some("true") {
        return dirty;
    }
    let distance = distance_from_logs(world, pos);
    let current = property(state, "distance").and_then(|v| v.parse::<u32>().ok());
    if distance >= DECAY_DISTANCE {
        edit_world(world, pos, BLOCK_AIR, &mut dirty);
    } else if current != Some(distance) {
        let distance = distance.to_string();
        if let Some(next) = state_with_over(state, &[("distance", distance.as_str())]) {
            edit_world(world, pos, next, &mut dirty);
        }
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

    /// Pré-filtre : toutes les feuilles des données sont couvertes, et le
    /// tag `#logs` local reconnaît bûches et bois.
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

    /// Feuille isolée (distance 7, non persistante) : elle se décompose.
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
    }

    /// Feuille proche d'une bûche : distance recalculée (1, 2, 3…) et survie.
    #[test]
    fn distance_depuis_la_buche() {
        data();
        let mut world = empty_world(3);
        world.set_block_world(0, 300, 8, BLOCK_OAK_LOG);
        let leaf = state_with(BLOCK_OAK_LEAVES, &[("distance", "7")]).unwrap();
        for x in 1..=6 {
            world.set_state_world(x, 300, 8, leaf);
        }
        // Feuille à distance 1 : la distance est écrite, pas de décomposition.
        let dirty = random_tick(&mut world, (1, 300, 8));
        assert_eq!(dirty, vec![(0, 0)]);
        assert_eq!(
            property(world.get_state_world(1, 300, 8), "distance"),
            Some("1")
        );
        // Feuille à distance 2 (via la feuille 1) : idem.
        random_tick(&mut world, (2, 300, 8));
        assert_eq!(
            property(world.get_state_world(2, 300, 8), "distance"),
            Some("2")
        );
        // La feuille à distance 6 survit, sa distance est 6.
        random_tick(&mut world, (6, 300, 8));
        assert_eq!(world.get_block_world(6, 300, 8), BLOCK_OAK_LEAVES);
        assert_eq!(
            property(world.get_state_world(6, 300, 8), "distance"),
            Some("6")
        );
    }

    /// Borne 7 : une feuille à 7 feuilles de la bûche se décompose, celle à 6
    /// (distance 6) survit.
    #[test]
    fn borne_de_decomposition_a_7() {
        data();
        let mut world = empty_world(4);
        world.set_block_world(0, 300, 8, BLOCK_OAK_LOG);
        let leaf = state_with(BLOCK_OAK_LEAVES, &[("distance", "7")]).unwrap();
        for x in 1..=7 {
            world.set_state_world(x, 300, 8, leaf);
        }
        // Distance réelle 6 : mise à jour, survie.
        random_tick(&mut world, (6, 300, 8));
        assert_eq!(world.get_block_world(6, 300, 8), BLOCK_OAK_LEAVES);
        // Distance réelle 7 (6 sauts de feuille + bûche) : décomposition.
        assert_eq!(distance_from_logs(&world, (7, 300, 8)), 7);
        random_tick(&mut world, (7, 300, 8));
        assert_eq!(world.get_block_world(7, 300, 8), BLOCK_AIR);
    }

    /// Distance déjà correcte : aucun état modifié (aucun chunk renvoyé).
    #[test]
    fn distance_stable_ne_salit_pas() {
        data();
        let mut world = empty_world(5);
        world.set_block_world(0, 300, 8, BLOCK_OAK_LOG);
        let leaf = state_with(BLOCK_OAK_LEAVES, &[("distance", "1")]).unwrap();
        world.set_state_world(1, 300, 8, leaf);
        assert!(random_tick(&mut world, (1, 300, 8)).is_empty());
        assert_eq!(world.get_state_world(1, 300, 8), leaf);
    }

    /// Le dispatch classe les feuilles en comportement monde et le pré-filtre
    /// par palette les couvre.
    #[test]
    fn dispatch_et_candidats() {
        data();
        use crate::world::block::{random_tick_dispatch, RandomTickKind};
        let leaf = default_state(BLOCK_OAK_LEAVES);
        assert_eq!(random_tick_dispatch(leaf), RandomTickKind::World);
        assert!(crate::world::block::random_tick_candidate_blocks().contains(&BLOCK_OAK_LEAVES));
        assert!(!is_log(BLOCK_STONE) && !is_leaves(BLOCK_STONE));
    }

    /// Garde-fou : la distance suit bien le chemin des feuilles (sans
    /// diagonales).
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
        // Hors de la ligne : aucune bûche accessible → 7.
        assert_eq!(distance_from_logs(&world, (4, 300, 3)), 7);
    }
}
