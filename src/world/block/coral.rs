// world/block/coral.rs — Coraux vivants qui meurent hors de l'eau
// (`CoralBlock`, `CoralPlantBlock`, `CoralFanBlock`, `CoralWallFanBlock`,
// 1.20.1).
//
// Port de :
//   · `CoralBlock.updateShape` / `tick` : si `!scanForWater(level, pos)`,
//     planifie un tick à `60 + rand(40)` puis remplace le bloc par
//     `dead_<...>_coral_block` ;
//   · `BaseCoralPlantTypeBlock` : `getStateForPlacement` (`waterlogged` =
//     eau source dans la case), `scanForWater` (waterlogged ou eau dans un
//     voisin), `updateShape` (support dessous perdu → air ; sinon
//     `tryScheduleDieTick`), `canSurvive` (face supérieure pleine dessous) ;
//   · `CoralPlantBlock` / `CoralFanBlock` / `CoralWallFanBlock` : `onPlace`
//     planifie le tick de mort, `tick` remplace par la variante `dead_*`
//     (`waterlogged=false`, `facing` conservé pour le mur), `updateShape`
//     gère le support et replanifie ;
//   · `BaseCoralWallFanBlock.canSurvive` : la face de la direction `facing`
//     du bloc support (derrière la fleur murale) doit être pleine.
//
// Le test « fluide eau » inclut les blocs waterlogged
// (`fluid_of_state_or_waterlogged`), comme `Level.getFluidState`.
//
// Écarts documentés :
//   · le PRNG est le xorshift du moteur (`world.random_tick_rng`) au lieu de
//     `Level.random` (même convention que les autres blocs) ;
//   · la destruction par support perdu met l'état retiré en file
//     `World::pending_piston_drops` (équivalent `destroyBlock(pos, true)`),
//     drainée par l'app pour créer les items au sol ;
//   · la pose ventrale/plafond d'un corail (fans muraux) utilise
//     `getNearestLookingDirections` : les directions ordonnées du joueur sont
//     fournies par l'appelant (`placement_state`).

use crate::entity::rand_int;
use crate::minecraft_data::block_name;
use crate::world::block::{
    block_of_state, default_state, edit_world, is_installed, property, state_with,
    state_with_over,
};
use crate::world::chunk::{Face, BLOCK_AIR};
use crate::world::fluid::{fluid_of_state, fluid_of_state_or_waterlogged, state_amount, FluidKind};
use crate::world::gen::block_predicate::Dir;
use crate::world::gen::shape_update::is_face_sturdy;
use crate::world::tick::{Pos, TickPriority};
use crate::world::world::{ChunkKey, World};

/// Délai minimal avant la mort hors de l'eau (`60 + nextInt(40)`).
pub const DIE_TICK_MIN: u32 = 60;
/// Amplitude du délai `nextInt(40)`.
pub const DIE_TICK_SPREAD: u32 = 40;

/// Famille d'un corail vivant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoralKind {
    /// Bloc plein (`<couleur>_coral_block`).
    Block,
    /// Corail au sol (`<couleur>_coral`).
    Plant,
    /// Éventail au sol (`<couleur>_coral_fan`).
    Fan,
    /// Éventail mural (`<couleur>_coral_wall_fan`).
    WallFan,
}

/// Classe un nom de bloc de corail **vivant** (`None` pour un corail mort,
/// un bloc non-corail ou des données non chargées).
pub fn coral_kind_name(name: &str) -> Option<CoralKind> {
    if name.starts_with("dead_") {
        return None;
    }
    let is_coral_color = |prefix: &str| {
        matches!(
            prefix,
            "tube" | "brain" | "bubble" | "fire" | "horn"
        )
    };
    if let Some(prefix) = name.strip_suffix("_coral_block") {
        return is_coral_color(prefix).then_some(CoralKind::Block);
    }
    if let Some(prefix) = name.strip_suffix("_coral_wall_fan") {
        return is_coral_color(prefix).then_some(CoralKind::WallFan);
    }
    if let Some(prefix) = name.strip_suffix("_coral_fan") {
        return is_coral_color(prefix).then_some(CoralKind::Fan);
    }
    if let Some(prefix) = name.strip_suffix("_coral") {
        return is_coral_color(prefix).then_some(CoralKind::Plant);
    }
    None
}

/// Vrai si `block` est un corail vivant.
pub fn is_coral_block(block: u16) -> bool {
    is_installed() && coral_kind_name(block_name(block)).is_some()
}

/// Variante morte correspondante (`dead_<nom>`).
pub fn dead_block(block: u16) -> Option<u16> {
    let name = block_name(block);
    coral_kind_name(name)?;
    let dead_name = format!("dead_{name}");
    crate::minecraft_data::id_by_name(&dead_name)
}

/// Vrai si un fluide eau (ou bloc waterlogged) est présent dans l'état.
fn is_water_state(state: u16) -> bool {
    fluid_of_state_or_waterlogged(state) == Some(FluidKind::Water)
}

/// `BaseCoralPlantTypeBlock.scanForWater(state, level, pos)` : waterlogged ou
/// eau dans un des six voisins.
pub fn scan_for_water(world: &World, pos: Pos, state: u16) -> bool {
    if property(state, "waterlogged") == Some("true") {
        return true;
    }
    const NEIGHBORS: [(i32, i32, i32); 6] = [
        (0, -1, 0),
        (0, 1, 0),
        (0, 0, -1),
        (0, 0, 1),
        (-1, 0, 0),
        (1, 0, 0),
    ];
    NEIGHBORS.iter().any(|&(dx, dy, dz)| {
        is_water_state(world.get_state_world(pos.0 + dx, pos.1 + dy, pos.2 + dz))
    })
}

/// `CoralBlock.scanForWater(level, pos)` : eau dans un des six voisins
/// (sans tenir compte de `waterlogged` de la case elle-même).
fn scan_neighbors_for_water(world: &World, pos: Pos) -> bool {
    scan_for_water(world, pos, 0)
}

fn face_to_dir(face: Face) -> Option<(Dir, i32, i32, i32, &'static str)> {
    match face {
        Face::Down => Some((Dir::Down, 0, -1, 0, "down")),
        Face::Up => Some((Dir::Up, 0, 1, 0, "up")),
        Face::North => Some((Dir::North, 0, 0, -1, "north")),
        Face::South => Some((Dir::South, 0, 0, 1, "south")),
        Face::West => Some((Dir::West, -1, 0, 0, "west")),
        Face::East => Some((Dir::East, 1, 0, 0, "east")),
    }
}

/// `BaseCoralPlantTypeBlock.canSurvive` : face `UP` pleine sous la case.
fn plant_can_survive(world: &World, pos: Pos) -> bool {
    let below = world.get_state_world(pos.0, pos.1 - 1, pos.2);
    is_face_sturdy(below, Dir::Up)
}

fn dir_from_name(name: &str) -> Option<Dir> {
    match name {
        "down" => Some(Dir::Down),
        "up" => Some(Dir::Up),
        "north" => Some(Dir::North),
        "south" => Some(Dir::South),
        "west" => Some(Dir::West),
        "east" => Some(Dir::East),
        _ => None,
    }
}

/// `BaseCoralWallFanBlock.canSurvive` : la face `facing` du bloc support
/// (`pos.relative(facing.getOpposite())`) est pleine.
fn wall_fan_can_survive(world: &World, pos: Pos, state: u16) -> bool {
    let Some(facing) = property(state, "facing") else {
        return false;
    };
    let Some(dir) = dir_from_name(facing) else {
        return false;
    };
    let step = dir.step();
    let support = world.get_state_world(pos.0 - step.0, pos.1 - step.1, pos.2 - step.2);
    is_face_sturdy(support, dir)
}

/// Vrai si le corail peut survivre à cette position (`canSurvive`).
pub fn can_survive(world: &World, pos: Pos, state: u16) -> bool {
    match coral_kind_name(block_name(block_of_state(state))) {
        Some(CoralKind::Block) => true,
        Some(CoralKind::Plant) | Some(CoralKind::Fan) => plant_can_survive(world, pos),
        Some(CoralKind::WallFan) => wall_fan_can_survive(world, pos, state),
        None => true,
    }
}

/// `getStateForPlacement` d'un corail vivant non mural :
/// `waterlogged = eau source (amount == 8)` dans la case. Pour un éventail
/// mural, la direction est choisie parmi `dirs` (voir [`placement_state`]).
pub fn state_for_placement_base(block: u16, water_source: bool) -> Option<u16> {
    let waterlogged = if water_source { "true" } else { "false" };
    state_with(block, &[("waterlogged", waterlogged)])
}

/// `getStateForPlacement` complet d'un corail vivant :
///   · bloc plein : état par défaut ;
///   · corail/éventail au sol : `waterlogged` selon l'eau source de la case ;
///   · éventail mural : `facing = direction.getOpposite()` pour la première
///     direction horizontale de `dirs` dont le support est plein, plus
///     `waterlogged`.
///
/// `dirs` = `BlockPlaceContext.getNearestLookingDirections()` dans l'ordre.
/// Renvoie `None` si un éventail mural n'a aucun support valide.
pub fn placement_state(
    world: &World,
    pos: Pos,
    block: u16,
    dirs: &[Face],
) -> Option<u16> {
    let kind = coral_kind_name(block_name(block))?;
    let here = world.get_state_world(pos.0, pos.1, pos.2);
    let water_source = fluid_of_state(here) == Some(FluidKind::Water) && state_amount(here) == 8;
    let waterlogged = if water_source { "true" } else { "false" };
    match kind {
        CoralKind::Block => Some(default_state(block)),
        CoralKind::Plant | CoralKind::Fan => state_with(block, &[("waterlogged", waterlogged)]),
        CoralKind::WallFan => {
            for &face in dirs {
                let Some((_, dx, dy, dz, direction_name)) = face_to_dir(face) else {
                    continue;
                };
                if dy != 0 {
                    continue;
                }
                // `facing = direction.getOpposite()`.
                let facing = match direction_name {
                    "north" => "south",
                    "south" => "north",
                    "west" => "east",
                    _ => "west",
                };
                let Some(facing_dir) = dir_from_name(facing) else {
                    continue;
                };
                // Support dans la direction `dir`, face `facing` (= opposé).
                let support = world.get_state_world(pos.0 + dx, pos.1 + dy, pos.2 + dz);
                if !is_face_sturdy(support, facing_dir) {
                    continue;
                }
                if let Some(state) = state_with(
                    block,
                    &[("facing", facing), ("waterlogged", waterlogged)],
                ) {
                    return Some(state);
                }
            }
            None
        }
    }
}

fn schedule_die(world: &mut World, pos: Pos, block: u16) {
    let mut rng = world.random_tick_rng;
    let delay = DIE_TICK_MIN + rand_int(&mut rng, DIE_TICK_SPREAD);
    world.random_tick_rng = rng;
    world.schedule_block_tick(pos, block, delay, TickPriority::Normal);
}

fn dead_state_for(block: u16, state: u16) -> Option<u16> {
    let dead = dead_block(block)?;
    let kind = coral_kind_name(block_name(block))?;
    let base = default_state(dead);
    let mut next = base;
    if property(base, "waterlogged").is_some() {
        next = state_with_over(base, &[("waterlogged", "false")]).unwrap_or(base);
    }
    if kind == CoralKind::WallFan {
        if let Some(facing) = property(state, "facing") {
            next = state_with_over(next, &[("facing", facing)]).unwrap_or(next);
        }
    }
    Some(next)
}

/// `onPlace` : un corail/éventail (pas le bloc plein) planifie sa mort si
/// hors de l'eau. Appelé par `App::place_block`.
pub fn on_place(world: &mut World, pos: Pos, block: u16) {
    let Some(kind) = coral_kind_name(block_name(block)) else {
        return;
    };
    if kind == CoralKind::Block {
        return;
    }
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if !scan_for_water(world, pos, state) {
        schedule_die(world, pos, block);
    }
}

/// `tick` planifié : hors de l'eau, remplace par la variante morte
/// (`setBlock(..., 2)` : pas de notification de voisinage).
pub fn scheduled_tick(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut dirty = Vec::new();
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let block = block_of_state(state);
    if !is_coral_block(block) {
        return dirty;
    }
    let kind = coral_kind_name(block_name(block)).unwrap();
    let has_water = match kind {
        CoralKind::Block => scan_neighbors_for_water(world, pos),
        _ => scan_for_water(world, pos, state),
    };
    if has_water {
        return dirty;
    }
    // Support perdu : un corail/éventail au sol ou mural disparaît aussi
    // (`updateOrDestroy` → `destroyBlock(pos, true)`, butin mis en file).
    if !can_survive(world, pos, state) {
        world.pending_piston_drops.push((pos, state));
        if world.set_state_world_no_update(pos.0, pos.1, pos.2, BLOCK_AIR) {
            dirty.push(crate::world::tick::chunk_key_of(pos));
        }
        return dirty;
    }
    if let Some(next) = dead_state_for(block, state) {
        if world.set_state_world_no_update(pos.0, pos.1, pos.2, next) {
            dirty.push(crate::world::tick::chunk_key_of(pos));
        }
    }
    dirty
}

/// Hook `updateShape` : support perdu → air ; sinon replanifie la mort hors
/// de l'eau (`block::block_neighbor_update`).
pub fn neighbor_update(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut dirty = Vec::new();
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let block = block_of_state(state);
    let Some(kind) = coral_kind_name(block_name(block)) else {
        return dirty;
    };
    if kind != CoralKind::Block && !can_survive(world, pos, state) {
        world.pending_piston_drops.push((pos, state));
        edit_world(world, pos, BLOCK_AIR, &mut dirty);
        return dirty;
    }
    let has_water = match kind {
        CoralKind::Block => scan_neighbors_for_water(world, pos),
        _ => scan_for_water(world, pos, state),
    };
    if !has_water {
        schedule_die(world, pos, block);
    }
    dirty
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::Chunk;
    use std::sync::{Arc, Mutex};

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn id(name: &str) -> u16 {
        crate::minecraft_data::id_by_name(name).unwrap_or_else(|| panic!("{name} absent"))
    }

    fn empty_world() -> World {
        let mut w = World::with_seed(11);
        w.chunks
            .insert((0, 0), Arc::new(Mutex::new(Chunk::new(0, 0))));
        w
    }

    #[test]
    fn corail_hors_de_l_eau_meurt_apres_le_tick_planifie() {
        data();
        let mut w = empty_world();
        let flower = id("tube_coral");
        let dead = id("dead_tube_coral");
        let stone = id("stone");
        let pos = (8, 300, 8);
        w.set_state_world_no_update(pos.0, pos.1 - 1, pos.2, default_state(stone));
        let dry = state_with(flower, &[("waterlogged", "false")]).unwrap();
        w.set_state_world_no_update(pos.0, pos.1, pos.2, dry);
        let dirty = neighbor_update(&mut w, pos);
        assert!(dirty.is_empty());
        assert!(!w.ticks.is_empty(), "tick de mort planifié");
        let _ = scheduled_tick(&mut w, pos);
        let after = w.get_state_world(pos.0, pos.1, pos.2);
        assert_eq!(block_of_state(after), dead);
        assert_eq!(property(after, "waterlogged"), Some("false"));
    }

    #[test]
    fn corail_dans_l_eau_survit_et_bloc_plein_scan_les_voisins() {
        data();
        let mut w = empty_world();
        let coral = id("brain_coral_fan");
        let water = id("water");
        let stone = id("stone");
        let pos = (8, 300, 8);
        w.set_state_world_no_update(pos.0, pos.1 - 1, pos.2, default_state(stone));
        w.set_state_world_no_update(pos.0, pos.1, pos.2, default_state(coral));
        w.set_state_world_no_update(pos.0 + 1, pos.1, pos.2, default_state(water));
        assert!(scan_for_water(&w, pos, w.get_state_world(8, 300, 8)));
        assert!(neighbor_update(&mut w, pos).is_empty());
        assert!(w.ticks.is_empty());
        let _ = scheduled_tick(&mut w, pos);
        assert_eq!(block_of_state(w.get_state_world(8, 300, 8)), coral);
        // Bloc plein : ne tombe pas si le support manque, mais meurt avec l'eau retirée.
        let block = id("fire_coral_block");
        let dead_block = id("dead_fire_coral_block");
        w.set_state_world_no_update(pos.0, pos.1, pos.2, default_state(block));
        w.set_state_world_no_update(pos.0 + 1, pos.1, pos.2, default_state(stone));
        let _ = scheduled_tick(&mut w, pos);
        assert_eq!(block_of_state(w.get_state_world(8, 300, 8)), dead_block);
    }

    #[test]
    fn eventail_mural_choisit_le_support_et_tombe_sans_lui() {
        data();
        let mut w = empty_world();
        let fan = id("horn_coral_wall_fan");
        let stone = id("stone");
        let pos = (8, 300, 8);
        // Support à l'est : facing west, eau source absente.
        w.set_state_world_no_update(pos.0 + 1, pos.1, pos.2, default_state(stone));
        let state = placement_state(&w, pos, fan, &[Face::East]).expect("support plein");
        assert_eq!(property(state, "facing"), Some("west"));
        assert_eq!(property(state, "waterlogged"), Some("false"));
        w.set_state_world_no_update(pos.0, pos.1, pos.2, state);
        assert!(can_survive(&w, pos, state));
        assert!(neighbor_update(&mut w, pos).is_empty());
        // Retrait du support : disparition.
        w.set_state_world_no_update(pos.0 + 1, pos.1, pos.2, 0);
        let dirty = neighbor_update(&mut w, pos);
        assert!(!dirty.is_empty());
        assert_eq!(w.get_state_world(8, 300, 8), 0);
        assert_eq!(
            w.take_piston_drops(),
            vec![(pos, state)],
            "support perdu : butin du corail en file"
        );
    }
}
