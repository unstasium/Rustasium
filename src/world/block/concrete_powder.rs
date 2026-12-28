// world/block/concrete_powder.rs — Poudre de béton (`ConcretePowderBlock`, 1.20.1).
//
// Port de `net.minecraft.world.level.block.ConcretePowderBlock` :
//   · `getStateForPlacement` : pose en béton si `shouldSolidify(level, pos,
//     blockState)` (l'état visé est de l'eau, ou un voisin qui touche est de
//     l'eau non pleine sur la face regardant la poudre) ;
//   · `onLand` : même test à l'atterrissage d'un `FallingBlockEntity` (avec
//     l'ancien état de la case, qui vaut eau pour une chute dans l'eau) ;
//   · `updateShape` : `touchesLiquid(level, pos)` → conversion en béton dès
//     qu'un voisin d'eau arrive au contact.
//
// L'état produit est `Blocks.<couleur>_concrete.defaultBlockState()` : les
// poudres n'ont aucune propriété d'état en 1.20.1.
//
// Écarts documentés :
//   · `getDustColor` (couleur des particules de chute, côté client) utilise
//     déjà la table de couleurs de carte du moteur (`FallingBlock.animateTick`
//     via `ParticleKind::FallingDust`) : rien à ajouter ici ;
//   · la chute dans l'eau est détectée dans `FallingBlock::tick` (`flag1` de
//     `FallingBlockEntity.tick`) puis résolue par l'app via [`on_land`].

use crate::world::block::{block_of_state, default_state, edit_world, is_installed};
use crate::world::fluid::{fluid_of_state_or_waterlogged, FluidKind};
use crate::world::gen::block_predicate::Dir;
use crate::world::gen::shape_update::is_face_sturdy;
use crate::world::tick::Pos;
use crate::world::world::{ChunkKey, World};

/// Vrai si `block` est une poudre de béton (`*_concrete_powder`).
pub fn is_concrete_powder(block: u16) -> bool {
    is_installed() && crate::minecraft_data::block_name(block).ends_with("_concrete_powder")
}

/// Vrai si l'état contient de l'eau (`BlockState.getFluidState().is(WATER)`).
pub fn is_water_state(state: u16) -> bool {
    fluid_of_state_or_waterlogged(state) == Some(FluidKind::Water)
}

/// État de béton correspondant à une poudre (`ConcretePowderBlock.concrete`).
pub fn concrete_state(powder_block: u16) -> Option<u16> {
    if !is_concrete_powder(powder_block) {
        return None;
    }
    let name = crate::minecraft_data::block_name(powder_block);
    let concrete_name = name.strip_suffix("_concrete_powder")?;
    let full = format!("{concrete_name}_concrete");
    let id = crate::minecraft_data::id_by_name(&full)?;
    Some(default_state(id))
}

/// `ConcretePowderBlock.canSolidify` : l'état est de l'eau (fluide ou
/// waterlogged).
fn can_solidify(state: u16) -> bool {
    is_water_state(state)
}

/// `ConcretePowderBlock.touchesLiquid(level, pos)` : parcourt les six
/// directions dans l'ordre de `Direction.values()` (`DOWN, UP, NORTH, SOUTH,
/// WEST, EAST`). La condition `direction != DOWN || canSolidify(self_state)`
/// reproduit le test Java (une poudre n'a pas d'état waterlogged ; `self_state`
/// vaut l'état de la case avant remplacement lors de `getStateForPlacement`).
fn touches_liquid(world: &World, pos: Pos, self_state: u16) -> bool {
    const DIRS: [(Dir, (i32, i32, i32)); 6] = [
        (Dir::Down, (0, -1, 0)),
        (Dir::Up, (0, 1, 0)),
        (Dir::North, (0, 0, -1)),
        (Dir::South, (0, 0, 1)),
        (Dir::West, (-1, 0, 0)),
        (Dir::East, (1, 0, 0)),
    ];
    for (dir, (dx, dy, dz)) in DIRS {
        if dir == Dir::Down && !can_solidify(self_state) {
            continue;
        }
        let neighbor_state = world.get_state_world(pos.0 + dx, pos.1 + dy, pos.2 + dz);
        if can_solidify(neighbor_state) && !is_face_sturdy(neighbor_state, dir.opposite()) {
            return true;
        }
    }
    false
}

/// `ConcretePowderBlock.shouldSolidify(level, pos, state)` : l'état fourni est
/// de l'eau, ou un voisin d'eau non pleine touche la case.
pub fn should_solidify(world: &World, pos: Pos, state: u16) -> bool {
    can_solidify(state) || touches_liquid(world, pos, world.get_state_world(pos.0, pos.1, pos.2))
}

/// `ConcretePowderBlock.getStateForPlacement` : état de béton à poser, ou
/// `None` si la poudre reste de la poudre.
pub fn placement_state(world: &World, pos: Pos, powder_block: u16, current_state: u16) -> Option<u16> {
    if !is_concrete_powder(powder_block) {
        return None;
    }
    if should_solidify(world, pos, current_state) {
        concrete_state(powder_block)
    } else {
        None
    }
}

/// `ConcretePowderBlock.onLand` : état final après atterrissage d'une entité
/// de chute (`old_state` = état de la case avant la pose, comme Java).
pub fn on_land(world: &World, pos: Pos, powder_block: u16, old_state: u16) -> Option<u16> {
    if !is_concrete_powder(powder_block) {
        return None;
    }
    if can_solidify(old_state) || touches_liquid(world, pos, world.get_state_world(pos.0, pos.1, pos.2)) {
        concrete_state(powder_block)
    } else {
        None
    }
}

/// Hook `updateShape` : convertit la poudre en béton si un voisin d'eau la
/// touche (`block::block_neighbor_update`).
pub fn neighbor_update(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut dirty = Vec::new();
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let block = block_of_state(state);
    if !is_concrete_powder(block) {
        return dirty;
    }
    if !touches_liquid(world, pos, state) {
        return dirty;
    }
    if let Some(concrete) = concrete_state(block) {
        if concrete != state {
            edit_world(world, pos, concrete, &mut dirty);
        }
    }
    dirty
}

/// Applique la conversion après un atterrissage (utilisé par l'app) ; renvoie
/// l'état final et les chunks modifiés.
pub fn solidify_on_land(world: &mut World, pos: Pos, state: u16) -> Option<u16> {
    let block = block_of_state(state);
    if !is_concrete_powder(block) {
        return None;
    }
    if can_solidify(state) || touches_liquid(world, pos, world.get_state_world(pos.0, pos.1, pos.2)) {
        let concrete = concrete_state(block)?;
        if world.set_state_world_no_update(pos.0, pos.1, pos.2, concrete) {
            world.queue_neighbor_update(pos);
        }
        Some(concrete)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::default_state;
    use crate::world::chunk::Chunk;
    use std::sync::{Arc, Mutex};

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn id(name: &str) -> u16 {
        crate::minecraft_data::id_by_name(name).unwrap_or_else(|| panic!("{name} absent"))
    }

    fn empty_world() -> World {
        let mut w = World::with_seed(7);
        w.chunks
            .insert((0, 0), Arc::new(Mutex::new(Chunk::new(0, 0))));
        w
    }

    #[test]
    fn poudre_au_contact_de_l_eau_devient_beton() {
        data();
        let mut w = empty_world();
        let powder = id("white_concrete_powder");
        let concrete = id("white_concrete");
        let water = id("water");
        let pos = (8, 300, 8);
        w.set_state_world_no_update(pos.0, pos.1, pos.2, default_state(powder));
        // Aucun voisin d'eau : reste poudre.
        assert!(neighbor_update(&mut w, pos).is_empty());
        assert_eq!(crate::world::block::block_of_state(w.get_state_world(8, 300, 8)), powder);
        // Eau au-dessus (non pleine) : conversion en béton.
        w.set_state_world_no_update(pos.0, pos.1 + 1, pos.2, default_state(water));
        let dirty = neighbor_update(&mut w, pos);
        assert!(!dirty.is_empty());
        assert_eq!(crate::world::block::block_of_state(w.get_state_world(8, 300, 8)), concrete);
        // Béton toujours obtenu par placement dans l'eau.
        let mut w2 = empty_world();
        w2.set_state_world_no_update(8, 300, 9, default_state(water));
        let cur = w2.get_state_world(8, 300, 8);
        assert_eq!(placement_state(&w2, pos, powder, cur), Some(default_state(concrete)));
        // Atterrissage dans l'eau (ancien état = eau) → béton.
        assert_eq!(on_land(&w2, (8, 300, 9), powder, default_state(water)), Some(default_state(concrete)));
    }

    #[test]
    fn eau_sous_une_dalle_pleine_ne_solidifie_pas() {
        data();
        let mut w = empty_world();
        let powder = id("blue_concrete_powder");
        let water = id("water");
        let stone = id("stone");
        let pos = (8, 300, 8);
        w.set_state_world_no_update(pos.0, pos.1, pos.2, default_state(powder));
        // Eau au-dessus mais derrière une face pleine (bloc de pierre) : pas de contact.
        w.set_state_world_no_update(pos.0, pos.1 + 1, pos.2, default_state(stone));
        w.set_state_world_no_update(pos.0, pos.1 + 2, pos.2, default_state(water));
        assert!(neighbor_update(&mut w, pos).is_empty());
    }
}
