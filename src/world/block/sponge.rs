// world/block/sponge.rs — Éponge et éponge mouillée (`SpongeBlock`,
// `WetSpongeBlock`, Minecraft Java 1.20.1).
//
// Portage fidèle des deux blocs :
//   · `SpongeBlock.tryAbsorbWater` / `removeWaterBreadthFirstSearch` :
//     parcours en largeur (`BlockPos.breadthFirstTraversal(pos, 6, 65, …)`,
//     ordre `Direction.values()` = DOWN, UP, NORTH, SOUTH, WEST, EAST) depuis
//     l'éponge ; chaque position visitée compte pour `i` si :
//       - c'est l'éponge elle-même (`i = 1`) ;
//       - le fluide est de l'eau (`FluidTags.WATER`, waterlogging et plantes
//         aquatiques `seagrass`/`tall_seagrass`/`kelp`/`kelp_plant` compris) ;
//       - `BucketPickup` : l'eau source liquide (`water[level=0]`) ou un bloc
//         `waterlogged=true` (vidé, bloc hôte conservé) ;
//       - `LiquidBlock` (eau qui coule) → air ;
//       - `kelp`/`kelp_plant`/`seagrass`/`tall_seagrass` → butin déposé
//         (`dropResources`) puis air ;
//       - tout autre bloc porteur d'eau (`bubble_column`…) → `false` (non
//         absorbé, pas de descente supplémentaire).
//     Le parcours s'arrête dès que `i >= 65` (l'éponge + 64 blocs d'eau) ; si
//     `i > 1`, l'éponge devient `wet_sponge` (`setBlock(..., 2)` : **sans**
//     notification de voisinage, donc pas de séchage immédiat au Nether) et
//     `levelEvent(2001, pos, Block.getId(water))` est émis.
//   · `SpongeBlock.onPlace`/`neighborChanged` : `tryAbsorbWater` est appelé à
//     la pose et à chaque changement de voisinage (Filet `block_neighbor_update`
//     de `world::block`, branché pour `sponge` et `wet_sponge`).
//   · `WetSpongeBlock.onPlace` : en dimension ultra-chaude (`DimensionType.
//     ultraWarm()`, c'est-à-dire le Nether ici), l'éponge mouillée redevient
//     `sponge` (`setBlock(..., 3)`), émet `levelEvent(2009, pos, 0)` (8
//     particules `CLOUD`) et joue `block.fire.extinguish` (`SoundSource.BLOCKS`,
//     volume 1,0, pitch `(1 + nextFloat·0,2) × 0,7`).
//   · `WetSpongeBlock.animateTick` (gouttes `DRIPPING_WATER`) est déjà porté
//     par `render::particles_ambient`.
//
// Écarts documentés :
//   · le PRNG des sons/particules est le xorshift déterministe du moteur
//     (`World::random_tick_rng`, `entity::rand01`), pas `RandomSource` Java ;
//   · `pickupBlock` d'un bloc `SimpleWaterloggedBlock` ne teste pas
//     `canSurvive` après retrait de l'eau (aucun bloc waterloggable de 1.20.1
//     ne dépend de l'eau pour survivre ; écart sans effet observable) ;
//   · le butin des plantes aquatiques passe par `World::pending_piston_drops`
//     (`Block.dropResources` sans outil côté Vanilla ; l'app applique son
//     outil tenu, écart déjà partagé par les autres drops différés) ;
//   · `levelEvent(2001)` réutilise la file `DispenserLevelEvent::BlockBreak`
//     (particules de destruction + son du `SoundType` — `SoundType.EMPTY`
//     pour l'eau, donc silencieux) ; `2009` est ajouté comme
//     `DispenserLevelEvent::WetSpongeDry`.

use std::collections::{HashSet, VecDeque};

use crate::entity::rand01;
use crate::minecraft_data::{block_name, id_by_name};
use crate::world::block::{
    block_of_state, default_state, edit_world, is_installed, state_with_over,
};
use crate::world::chunk::BLOCK_AIR;
use crate::world::fluid::{fluid_of_state_or_waterlogged, is_liquid_state, FluidKind};
use crate::world::gen::dimension::Dimension;
use crate::world::tick::{chunk_key_of, Pos};
use crate::world::world::{ChunkKey, World};

/// Profondeur maximale du parcours (`SpongeBlock.MAX_DEPTH`).
pub const MAX_DEPTH: i32 = 6;
/// Nombre maximal de positions comptées (`breadthFirstTraversal(..., 65)` :
/// l'éponge + `SpongeBlock.MAX_COUNT` = 64 blocs d'eau).
pub const MAX_COUNT: i32 = 64;
/// Compteur d'arrêt du parcours (`i >= 65`).
const TRAVERSAL_LIMIT: i32 = MAX_COUNT + 1;

/// `Direction.values()` dans l'ordre Java : DOWN, UP, NORTH, SOUTH, WEST,
/// EAST (`(dx, dy, dz)`).
const ALL_DIRECTIONS: [(i32, i32, i32); 6] = [
    (0, -1, 0),
    (0, 1, 0),
    (0, 0, -1),
    (0, 0, 1),
    (-1, 0, 0),
    (1, 0, 0),
];

/// Nom de registre d'un état (`""` si données non chargées).
fn state_block_name(state: u16) -> &'static str {
    is_installed().then(|| block_name(block_of_state(state))).unwrap_or("")
}

/// Vrai si `block` est le bloc `sponge`.
pub fn is_sponge_block(block: u16) -> bool {
    is_installed() && block_name(block) == "sponge"
}

/// Vrai si `block` est le bloc `wet_sponge`.
pub fn is_wet_sponge_block(block: u16) -> bool {
    is_installed() && block_name(block) == "wet_sponge"
}

/// Plantes aquatiques que `SpongeBlock` casse et dépose (liste Vanilla).
fn is_sponge_dropped_plant(name: &str) -> bool {
    matches!(
        name,
        "kelp" | "kelp_plant" | "seagrass" | "tall_seagrass"
    )
}

/// `state.getFluidState().is(FluidTags.WATER)` : eau liquide, bloc
/// waterloggé, ou plante aquatique dont le `getFluidState` Vanilla renvoie
/// une source d'eau (`SeagrassBlock`, `TallSeagrassBlock`, `KelpBlock`,
/// `KelpPlantBlock`, `BubbleColumnBlock`).
fn holds_water(state: u16) -> bool {
    if fluid_of_state_or_waterlogged(state) == Some(FluidKind::Water) {
        return true;
    }
    matches!(
        state_block_name(state),
        "seagrass" | "tall_seagrass" | "kelp" | "kelp_plant" | "bubble_column"
    )
}

/// État par défaut d'un bloc par nom (`None` si inconnu).
fn block_state(name: &str) -> Option<u16> {
    if !is_installed() {
        return None;
    }
    id_by_name(name).map(default_state)
}

/// `SpongeBlock.removeWaterBreadthFirstSearch` : parcourt et retire l'eau
/// autour de `pos` ; renvoie `true` si au moins un bloc d'eau a été absorbé
/// (`count > 1`). Les chunks modifiés sont ajoutés à `dirty`.
fn remove_water_breadth_first_search(world: &mut World, pos: Pos, dirty: &mut Vec<ChunkKey>) -> bool {
    let mut queue: VecDeque<(Pos, i32)> = VecDeque::new();
    let mut visited: HashSet<Pos> = HashSet::new();
    queue.push_back((pos, 0));
    let mut count = 0i32;

    while let Some((current, depth)) = queue.pop_front() {
        if !visited.insert(current) {
            continue;
        }
        // Prédicat Vanilla : l'éponge elle-même est toujours valide.
        let valid = if current == pos {
            true
        } else {
            let state = world.get_state_world(current.0, current.1, current.2);
            if !holds_water(state) {
                false
            } else {
                let name = state_block_name(state);
                if is_liquid_state(state) {
                    // `BucketPickup.pickupBlock` (source) ou branche
                    // `LiquidBlock` : dans les deux cas le bloc devient air.
                    let air = default_state(BLOCK_AIR);
                    edit_world(world, current, air, dirty);
                    true
                } else if is_sponge_dropped_plant(name) {
                    // `dropResources` puis `setBlock(AIR, 3)`.
                    world.pending_piston_drops.push((current, state));
                    let air = default_state(BLOCK_AIR);
                    edit_world(world, current, air, dirty);
                    true
                } else if state_with_over(state, &[("waterlogged", "false")]).is_some() {
                    // `SimpleWaterloggedBlock.pickupBlock` : l'eau est retirée,
                    // le bloc hôte reste (`waterlogged=false`).
                    if let Some(next) = state_with_over(state, &[("waterlogged", "false")]) {
                        edit_world(world, current, next, dirty);
                    }
                    true
                } else {
                    // Autre bloc porteur d'eau (`bubble_column`…) : ni
                    // `BucketPickup`, ni `LiquidBlock`, ni plante : non absorbé.
                    false
                }
            }
        };
        if valid {
            count += 1;
            if count >= TRAVERSAL_LIMIT {
                return count > 1;
            }
            if depth < MAX_DEPTH {
                for (dx, dy, dz) in ALL_DIRECTIONS {
                    queue.push_back((
                        (current.0 + dx, current.1 + dy, current.2 + dz),
                        depth + 1,
                    ));
                }
            }
        }
    }
    count > 1
}

/// `SpongeBlock.tryAbsorbWater` : si de l'eau est absorbée, l'éponge devient
/// `wet_sponge` (`setBlock(..., 2)` : sans notification de voisinage) et
/// `levelEvent(2001)` est émis avec l'état d'eau par défaut.
pub fn try_absorb_water(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    if !is_installed() {
        return dirty;
    }
    if !is_sponge_block(world.get_block_world(pos.0, pos.1, pos.2)) {
        return dirty;
    }
    // Vanilla : les `setBlock(..., 3)` du parcours passent par
    // `CollectingNeighborUpdater` alors que le `neighborChanged` courant
    // s'exécute : leurs notifications de voisinage sont mises en file et ne
    // s'exécutent qu'après le parcours et le passage de l'éponge à
    // `wet_sponge` (pas de ré-entrée dans `tryAbsorbWater`, donc la limite de
    // 65 positions est respectée).
    let previous_defer = world.defer_neighbor_updates;
    world.defer_neighbor_updates = true;
    let absorbed = remove_water_breadth_first_search(world, pos, &mut dirty);
    if absorbed {
        if let Some(wet) = block_state("wet_sponge") {
            if world.set_state_world_no_update(pos.0, pos.1, pos.2, wet) {
                let key = chunk_key_of(pos);
                if !dirty.contains(&key) {
                    dirty.push(key);
                }
            }
        }
        if let Some(water) = block_state("water") {
            crate::world::block_entity::dispenser::emit_block_break_level_event(world, pos, water);
        }
    }
    world.defer_neighbor_updates = previous_defer;
    if !previous_defer {
        for key in world.flush_neighbor_updates() {
            if !dirty.contains(&key) {
                dirty.push(key);
            }
        }
    }
    dirty
}

/// `SpongeBlock.onPlace` / `neighborChanged` : appelé par
/// `world::block::block_neighbor_update` pour une éponge.
pub fn neighbor_update(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    try_absorb_water(world, pos)
}

/// `WetSpongeBlock.onPlace` : en dimension ultra-chaude (Nether), l'éponge
/// mouillée redevient sèche, émet `levelEvent(2009)` et joue
/// `block.fire.extinguish`.
pub fn wet_neighbor_update(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    if !is_installed() {
        return dirty;
    }
    if !is_wet_sponge_block(world.get_block_world(pos.0, pos.1, pos.2)) {
        return dirty;
    }
    if world.dimension != Dimension::Nether {
        return dirty;
    }
    let Some(dry) = block_state("sponge") else {
        return dirty;
    };
    if !edit_world(world, pos, dry, &mut dirty) {
        return dirty;
    }
    crate::world::block_entity::dispenser::emit_wet_sponge_dry_event(world, pos);
    let mut rng = world.random_tick_rng;
    let pitch = (1.0 + rand01(&mut rng) * 0.2) * 0.7;
    world.random_tick_rng = rng;
    world.pending_block_sounds.push((
        pos,
        "block.fire.extinguish",
        1.0,
        pitch,
    ));
    dirty
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::default_state;
    use crate::world::block_entity::dispenser::{
        clear_dispenser_level_events, take_dispenser_level_events, DispenserLevelEvent,
    };
    use crate::world::chunk::Chunk;
    use std::sync::{Arc, Mutex};

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn state(name: &str) -> u16 {
        let id = id_by_name(name).unwrap_or_else(|| panic!("bloc {name} absent"));
        default_state(id)
    }

    fn world_with_chunk(seed: u32) -> World {
        let mut world = World::with_seed(seed);
        world.chunks.insert(
            (0, 0),
            Arc::new(Mutex::new(Chunk::new(0, 0))),
        );
        world
    }

    #[test]
    fn eponge_absorbe_l_eau_et_devient_mouillee() {
        data();
        let mut w = world_with_chunk(1);
        let center = (8, 300, 8);
        w.set_state_world_no_update(center.0, center.1, center.2, state("sponge"));
        for (dx, dy, dz) in [(-1, 0, 0), (1, 0, 0), (0, 0, 1), (0, 1, 0)] {
            w.set_state_world_no_update(
                center.0 + dx,
                center.1 + dy,
                center.2 + dz,
                state("water"),
            );
        }
        clear_dispenser_level_events();
        let dirty = try_absorb_water(&mut w, (center.0, center.1, center.2));
        assert_eq!(w.get_block_world(center.0, center.1, center.2), block_of_state(state("wet_sponge")));
        for (dx, dy, dz) in [(-1, 0, 0), (1, 0, 0), (0, 0, 1), (0, 1, 0)] {
            assert_eq!(
                w.get_block_world(center.0 + dx, center.1 + dy, center.2 + dz),
                BLOCK_AIR,
                "eau absorbée en ({dx},{dy},{dz})"
            );
        }
        assert!(!dirty.is_empty());
        let events = take_dispenser_level_events();
        assert!(events.iter().any(|ev| matches!(
            ev,
            DispenserLevelEvent::BlockBreak { pos, state: s }
                if *pos == (center.0, center.1, center.2) && *s == state("water")
        )));
        clear_dispenser_level_events();
    }

    #[test]
    fn profondeur_6_et_arret_du_parcours() {
        data();
        let mut w = world_with_chunk(2);
        let center = (8, 300, 8);
        w.set_state_world_no_update(center.0, center.1, center.2, state("sponge"));
        // Colonne d'eau vers +X : distances 1..=7.
        for d in 1..=7 {
            w.set_state_world_no_update(center.0 + d, center.1, center.2, state("water"));
        }
        let _ = try_absorb_water(&mut w, (center.0, center.1, center.2));
        assert_eq!(w.get_block_world(center.0 + 1, center.1, center.2), BLOCK_AIR);
        assert_eq!(w.get_block_world(center.0 + 6, center.1, center.2), BLOCK_AIR, "profondeur 6 absorbée");
        assert_eq!(
            w.get_block_world(center.0 + 7, center.1, center.2),
            block_of_state(state("water")),
            "profondeur 7 non atteinte"
        );
    }

    #[test]
    fn plafond_de_64_blocs_d_eau() {
        data();
        let mut w = world_with_chunk(3);
        let center = (8, 300, 8);
        w.set_state_world_no_update(center.0, center.1, center.2, state("sponge"));
        // Cube 5×5×5 moins le centre = 124 blocs d'eau (profondeur <= 3).
        let mut expected = 0usize;
        for dx in -2..=2 {
            for dy in -2..=2 {
                for dz in -2..=2 {
                    if (dx, dy, dz) == (0, 0, 0) {
                        continue;
                    }
                    w.set_state_world_no_update(
                        center.0 + dx,
                        center.1 + dy,
                        center.2 + dz,
                        state("water"),
                    );
                    expected += 1;
                }
            }
        }
        assert_eq!(expected, 124);
        let _ = try_absorb_water(&mut w, (center.0, center.1, center.2));
        let mut removed = 0usize;
        for dx in -2..=2 {
            for dy in -2..=2 {
                for dz in -2..=2 {
                    if (dx, dy, dz) == (0, 0, 0) {
                        continue;
                    }
                    if w.get_block_world(center.0 + dx, center.1 + dy, center.2 + dz) == BLOCK_AIR {
                        removed += 1;
                    }
                }
            }
        }
        assert_eq!(removed, 64, "SpongeBlock.MAX_COUNT = 64");
        assert_eq!(
            w.get_block_world(center.0, center.1, center.2),
            block_of_state(state("wet_sponge"))
        );
    }

    #[test]
    fn bloc_non_eau_bloque_le_parcours() {
        data();
        let mut w = world_with_chunk(4);
        let center = (8, 300, 8);
        w.set_state_world_no_update(center.0, center.1, center.2, state("sponge"));
        // Mur de pierre entre l'éponge et l'eau.
        w.set_state_world_no_update(center.0 + 1, center.1, center.2, state("stone"));
        w.set_state_world_no_update(center.0 + 2, center.1, center.2, state("water"));
        let dirty = try_absorb_water(&mut w, (center.0, center.1, center.2));
        assert!(dirty.is_empty());
        assert_eq!(w.get_block_world(center.0, center.1, center.2), block_of_state(state("sponge")));
        assert_eq!(
            w.get_block_world(center.0 + 2, center.1, center.2),
            block_of_state(state("water"))
        );
    }

    #[test]
    fn plantes_aquatiques_cassees_et_butin_en_file() {
        data();
        let mut w = world_with_chunk(5);
        let center = (8, 300, 8);
        w.set_state_world_no_update(center.0, center.1, center.2, state("sponge"));
        w.set_state_world_no_update(center.0 + 1, center.1, center.2, state("seagrass"));
        w.set_state_world_no_update(center.0, center.1, center.2 + 1, state("kelp"));
        let _ = try_absorb_water(&mut w, (center.0, center.1, center.2));
        assert_eq!(w.get_block_world(center.0 + 1, center.1, center.2), BLOCK_AIR);
        assert_eq!(w.get_block_world(center.0, center.1, center.2 + 1), BLOCK_AIR);
        assert!(w
            .pending_piston_drops
            .iter()
            .any(|(p, s)| *p == (center.0 + 1, center.1, center.2) && *s == state("seagrass")));
        assert!(w
            .pending_piston_drops
            .iter()
            .any(|(p, s)| *p == (center.0, center.1, center.2 + 1) && *s == state("kelp")));
    }

    #[test]
    fn bloc_waterlogue_vide_sans_casser_l_hote() {
        data();
        let mut w = world_with_chunk(6);
        let center = (8, 300, 8);
        w.set_state_world_no_update(center.0, center.1, center.2, state("sponge"));
        let slab_id = id_by_name("oak_slab").unwrap();
        let wet_slab = state_with_over(
            default_state(slab_id),
            &[("type", "bottom"), ("waterlogged", "true")],
        )
        .unwrap();
        w.set_state_world_no_update(center.0 + 1, center.1, center.2, wet_slab);
        let _ = try_absorb_water(&mut w, (center.0, center.1, center.2));
        let after = w.get_state_world(center.0 + 1, center.1, center.2);
        assert_eq!(block_of_state(after), slab_id, "dalle conservée");
        assert_eq!(
            crate::world::block::property(after, "waterlogged"),
            Some("false"),
            "eau retirée de la dalle"
        );
        assert_eq!(
            w.get_block_world(center.0, center.1, center.2),
            block_of_state(state("wet_sponge"))
        );
    }

    #[test]
    fn eponge_mouillee_seche_au_nether() {
        data();
        let mut w = World::with_seed_and_dimension(7, Dimension::Nether);
        w.chunks.insert((0, 0), Arc::new(Mutex::new(Chunk::new(0, 0))));
        let pos = (8, 300, 8);
        w.set_state_world_no_update(pos.0, pos.1, pos.2, state("wet_sponge"));
        clear_dispenser_level_events();
        w.pending_block_sounds.clear();
        let dirty = wet_neighbor_update(&mut w, (pos.0, pos.1, pos.2));
        assert!(!dirty.is_empty());
        assert_eq!(w.get_block_world(pos.0, pos.1, pos.2), block_of_state(state("sponge")));
        let events = take_dispenser_level_events();
        assert!(events
            .iter()
            .any(|ev| matches!(ev, DispenserLevelEvent::WetSpongeDry { pos: p } if *p == (pos.0, pos.1, pos.2))));
        let sound = w
            .pending_block_sounds
            .iter()
            .find(|(p, n, _, _)| *p == pos && *n == "block.fire.extinguish")
            .copied()
            .expect("son block.fire.extinguish");
        assert_eq!(sound.2, 1.0);
        assert!(sound.3 >= 0.7 && sound.3 < 0.84, "pitch (1+r·0.2)·0.7 = {}", sound.3);
        clear_dispenser_level_events();
    }

    #[test]
    fn eponge_mouillee_ne_seche_pas_dans_l_overworld() {
        data();
        let mut w = world_with_chunk(8);
        let pos = (8, 300, 8);
        w.set_state_world_no_update(pos.0, pos.1, pos.2, state("wet_sponge"));
        let dirty = wet_neighbor_update(&mut w, (pos.0, pos.1, pos.2));
        assert!(dirty.is_empty());
        assert_eq!(
            w.get_block_world(pos.0, pos.1, pos.2),
            block_of_state(state("wet_sponge"))
        );
        assert!(w.pending_block_sounds.is_empty());
    }

    #[test]
    fn pose_et_voisinage_absorbent_via_block_neighbor_update() {
        data();
        let mut w = world_with_chunk(9);
        let center = (8, 300, 8);
        w.set_state_world_no_update(center.0 + 1, center.1, center.2, state("water"));
        w.set_state_world_no_update(center.0, center.1, center.2 + 1, state("water"));
        // Pose de l'éponge via `set_state_world` : la file de voisinage
        // déclenche `block_neighbor_update` sur l'éponge posée.
        w.set_state_world(center.0, center.1, center.2, state("sponge"));
        assert_eq!(
            w.get_block_world(center.0, center.1, center.2),
            block_of_state(state("wet_sponge")),
            "l'éponge posée sur de l'eau absorbe immédiatement"
        );
        assert_eq!(w.get_block_world(center.0 + 1, center.1, center.2), BLOCK_AIR);
        assert_eq!(w.get_block_world(center.0, center.1, center.2 + 1), BLOCK_AIR);
    }
}
