// world/block/waterlog.rs - Waterlogging (`SimpleWaterloggedBlock`,
// états `waterlogged=true/false` de 1.20.1).
//
// Le moteur de fluides (`world::fluid`) traite désormais un état waterloggé
// comme une **source d'eau** Vanilla : `FluidState.getType` renvoie l'eau
// (`fluids::fluid_of_state_or_waterlogged`), la source se propage comme
// `FlowingFluid.spread` et le mesher en rend la surface. Ce module fournit la
// **rétention d'état** et les primitives que la pose de fluide / la casse
// branchent :
//   - [`is_waterloggable`] : l'état porte la propriété `waterlogged` ;
//   - [`waterlogged`] : lecture booléenne ;
//   - [`set_waterlogged`] : écrit `waterlogged` en conservant toutes les autres
//     propriétés (orientation, `open`, `half`, `level`…) et renvoie les chunks
//     sales ;
//   - [`on_water_placed`] / [`on_water_removed`] : raccourcis pour un fluide
//     qui arrive/se retire sur un bloc waterloggable.
//
// Correspondance Java :
//   - `placeLiquid` (`SimpleWaterloggedBlock`) : `waterlogged=true` + tick
//     d'eau planifié — branché par `fluid::sim::spread_to` ;
//   - `pickupBlock` : `waterlogged=false` sans casser le bloc hôte —
//     [`on_water_removed`] ; casser/remplacer le bloc hôte retire l'eau avec
//     l'état.
//
// Écarts documentés : collisions et luminosité d'un bloc waterloggé restent
// celles du bloc hôte (Vanilla n'ajoute pas d'AABB de collision pour le
// fluide) ; la nage/le souffle consultent `fluid_of_state_or_waterlogged`
// (`physics::player`, `Breath`). La sauvegarde n'est pas modifiée —
// `waterlogged` est une propriété d'état déjà sérialisée par le registre.
use crate::world::block::{block_of_state, edit_world, is_installed, property, state_with_over};
use crate::world::tick::Pos;
use crate::world::world::{ChunkKey, World};

/// Vrai si l'état porte la propriété `waterlogged`.
pub fn is_waterloggable(state: u16) -> bool {
    is_installed() && property(state, "waterlogged").is_some()
}

/// Valeur de `waterlogged` (`None` si le bloc n'est pas waterloggable).
pub fn waterlogged(state: u16) -> Option<bool> {
    match property(state, "waterlogged")? {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

/// Écrit `waterlogged` (les autres propriétés sont conservées). Renvoie les
/// chunks modifiés (vide si le bloc n'est pas waterloggable ou si l'état est
/// déjà correct).
///
/// `CampfireBlock.placeLiquid` (CampfireBlock.java:161-178) : l'eau posée sur
/// un feu de camp l'éteint aussi (`waterlogged=true, lit=false`, `dowse()` du
/// block entity, son d'extinction) — voir
/// [`crate::world::block_entity::campfire::apply_water_placement`].
pub fn set_waterlogged(world: &mut World, pos: Pos, wet: bool) -> Vec<ChunkKey> {
    let mut dirty = Vec::new();
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if !is_waterloggable(state) {
        return dirty;
    }
    if wet
        && crate::world::block_entity::campfire::apply_water_placement(world, pos, &mut dirty)
            .is_some()
    {
        return dirty;
    }
    let value = if wet { "true" } else { "false" };
    if property(state, "waterlogged") == Some(value) {
        return dirty;
    }
    if let Some(next) = state_with_over(state, &[("waterlogged", value)]) {
        edit_world(world, pos, next, &mut dirty);
    }
    dirty
}

/// Un fluide eau arrive sur la case : marque le bloc waterloggé s'il l'accepte.
pub fn on_water_placed(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    set_waterlogged(world, pos, true)
}

/// Le fluide se retire : enlève `waterlogged` (le bloc hôte reste).
pub fn on_water_removed(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    set_waterlogged(world, pos, false)
}

/// Vrai si le bloc est waterloggable dans son état par défaut (pratique pour
/// les appelants qui n'ont qu'un ID de bloc).
pub fn block_is_waterloggable(block: u16) -> bool {
    is_installed() && is_waterloggable(crate::world::block::default_state(block))
}

/// Nom du bloc hôte (diagnostic).
pub fn host_name(state: u16) -> &'static str {
    crate::minecraft_data::block_name(block_of_state(state))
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

    fn empty_world(seed: u32) -> World {
        let mut world = World::with_seed(seed);
        world
            .chunks
            .insert((0, 0), Arc::new(Mutex::new(Chunk::new(0, 0))));
        world
    }

    /// Pose/retrait de `waterlogged` sur une trappe : les autres propriétés
    /// (`facing`, `half`, `open`, `powered`) sont conservées.
    #[test]
    fn waterlog_preserve_les_autres_proprietes() {
        data();
        let mut world = empty_world(1);
        let trapdoor = crate::minecraft_data::id_by_name("oak_trapdoor").unwrap();
        let state = crate::world::block::state_with(
            trapdoor,
            &[
                ("facing", "west"),
                ("half", "top"),
                ("open", "true"),
                ("powered", "true"),
            ],
        )
        .unwrap();
        world.set_state_world(8, 300, 8, state);
        assert!(is_waterloggable(state));
        assert_eq!(waterlogged(state), Some(false));

        assert_eq!(set_waterlogged(&mut world, (8, 300, 8), true), vec![(0, 0)]);
        let wet = world.get_state_world(8, 300, 8);
        assert_eq!(waterlogged(wet), Some(true));
        assert_eq!(property(wet, "facing"), Some("west"));
        assert_eq!(property(wet, "half"), Some("top"));
        assert_eq!(property(wet, "open"), Some("true"));
        assert_eq!(property(wet, "powered"), Some("true"));

        // Idempotent : aucune écriture ni chunk sale.
        assert!(set_waterlogged(&mut world, (8, 300, 8), true).is_empty());
        assert_eq!(on_water_removed(&mut world, (8, 300, 8)), vec![(0, 0)]);
        assert_eq!(waterlogged(world.get_state_world(8, 300, 8)), Some(false));
    }

    /// Un bloc sans propriété `waterlogged` est ignoré.
    #[test]
    fn bloc_non_waterloggable_ignore() {
        data();
        let mut world = empty_world(2);
        let stone = crate::world::chunk::BLOCK_STONE;
        world.set_block_world(8, 300, 8, stone);
        assert!(!is_waterloggable(default_state(stone)));
        assert!(set_waterlogged(&mut world, (8, 300, 8), true).is_empty());
        assert_eq!(world.get_block_world(8, 300, 8), stone);
        assert!(block_is_waterloggable(
            crate::minecraft_data::id_by_name("oak_trapdoor").unwrap()
        ));
    }
}
