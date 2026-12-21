// world/block/lectern.rs - État de bloc du bureau de lecture (`LecternBlock`,
// Minecraft 1.20.1).
//
// Porté de `LecternBlock.java` :
//   · `resetBookState` : `POWERED=false`, `HAS_BOOK=<bool>` (les autres
//     propriétés, dont `facing`, sont conservées) + notification du bloc du
//     dessous (`updateBelow`) ;
//   · `signalPageChange` : `POWERED=true`, tick planifié à
//     `PAGE_CHANGE_IMPULSE_TICKS` (2 ticks), puis `levelEvent(1043)` (son
//     `item.book.page_turn` spatialisé, joué par l'app) ;
//   · `tick` (`scheduled_tick`) : `POWERED=false` à l'échéance
//     (`changePowered(false)`), ce qui éteint la sortie redstone 15 impulsion.
//
// `getSignal` (15 faible si `powered`) / `getDirectSignal` (15 fort vers le
// haut seulement) sont portés par le noyau redstone (`redstone/power.rs`,
// `Kind::Lectern`) ; la sortie analogique (`getAnalogOutputSignal`) est lue
// depuis `Gate::block_analog_output` via `RedstoneWorld::lectern_analog_output`
// (registre des block entities, `LecternState::redstone_signal`).
//
// L'écran de lecture gelant la boucle de ticks du monde (état `Furnace`), le
// tick planifié de retour à `powered=false` est servi à 20 Hz par
// `World::tick_lectern_screen` (appelé par `App::tick_block_entity_step`),
// sans faire avancer les autres systèmes du monde.
use crate::world::block::{block_of_state, property, state_with, state_with_over};
use crate::world::block_entity::lectern as lectern_be;
use crate::world::tick::{chunk_key_of, Pos, TickPriority};
use crate::world::world::{ChunkKey, World};

pub use crate::world::block_entity::lectern::PAGE_CHANGE_IMPULSE_TICKS;

/// Vrai si l'id de bloc est un bureau de lecture.
pub fn is_lectern(block: u16) -> bool {
    lectern_be::is_block(block)
}

/// Id de bloc du bureau de lecture (`0` sans données).
pub fn lectern_block() -> u16 {
    lectern_be::lectern_block()
}

/// Vrai si l'état de bloc porte `has_book=true`.
pub fn has_book(state: u16) -> bool {
    property(state, "has_book") == Some("true")
}

/// Vrai si l'état de bloc porte `powered=true`.
pub fn powered(state: u16) -> bool {
    property(state, "powered") == Some("true")
}

/// Applique les propriétés à l'état de lectern existant, notifie le bloc du
/// dessous et la redstone hors `World::tick` (dans le tick, `set_state_world`
/// s'en charge déjà). Renvoie les chunks dont l'état/redstone a changé.
fn apply_state(world: &mut World, pos: Pos, props: &[(&str, &str)]) -> Vec<ChunkKey> {
    let current = world.get_state_world(pos.0, pos.1, pos.2);
    let block = block_of_state(current);
    if !is_lectern(block) {
        return Vec::new();
    }
    let Some(next) = state_with_over(current, props) else {
        return Vec::new();
    };
    if next == current {
        return Vec::new();
    }
    world.set_state_world(pos.0, pos.1, pos.2, next);
    // `LecternBlock.updateBelow` : `level.updateNeighborsAt(pos.below(), this)`.
    world.queue_neighbor_update((pos.0, pos.1 - 1, pos.2));
    let mut dirty = vec![chunk_key_of(pos)];
    if !world.tick_redstone_notify {
        for key in world.redstone_neighbor_changed(pos) {
            if !dirty.contains(&key) {
                dirty.push(key);
            }
        }
    }
    dirty
}

/// `LecternBlock.resetBookState` : remet `powered=false` et met `has_book`.
/// Renvoie les chunks modifiés (à re-mailler).
pub fn reset_book_state(world: &mut World, pos: Pos, with_book: bool) -> Vec<ChunkKey> {
    apply_state(
        world,
        pos,
        &[
            ("powered", "false"),
            ("has_book", if with_book { "true" } else { "false" }),
        ],
    )
}

/// `LecternBlock.changePowered` : règle `powered` en conservant le reste.
pub fn change_powered(world: &mut World, pos: Pos, powered: bool) -> Vec<ChunkKey> {
    apply_state(
        world,
        pos,
        &[("powered", if powered { "true" } else { "false" })],
    )
}

/// `LecternBlock.signalPageChange` : impulsion `powered=true` de 2 ticks +
/// planification du retour à zéro (`LecternBlock.tick`). Le `levelEvent(1043)`
/// (son `item.book.page_turn`) est joué par l'appelant.
pub fn signal_page_change(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let dirty = change_powered(world, pos, true);
    let block = block_of_state(world.get_state_world(pos.0, pos.1, pos.2));
    if is_lectern(block) {
        world.schedule_block_tick(
            pos,
            block,
            PAGE_CHANGE_IMPULSE_TICKS,
            TickPriority::Normal,
        );
    }
    dirty
}

/// `LecternBlock.tick` : `changePowered(level, pos, state, false)`.
pub fn scheduled_tick(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    change_powered(world, pos, false)
}

/// État de lectern avec `facing` donné (test/utilitaire de pose).
pub fn state_with_facing(block: u16, facing: &str) -> u16 {
    state_with(
        block,
        &[
            ("facing", facing),
            ("has_book", "false"),
            ("powered", "false"),
        ],
    )
    .unwrap_or(block)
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

    fn world_with_lectern(state: u16) -> (World, Pos) {
        let mut world = World::with_seed(11);
        world
            .chunks
            .insert((0, 0), Arc::new(Mutex::new(Chunk::new(0, 0))));
        let pos = (5, 300, 5);
        world.set_state_world(pos.0, pos.1, pos.2, state);
        (world, pos)
    }

    /// `signalPageChange` passe `powered=true`, planifie un tick à 2 ticks et
    /// `LecternBlock.tick` remet `powered=false` à l'échéance.
    #[test]
    fn changement_de_page_powered_pendant_deux_ticks() {
        data();
        let block = lectern_block();
        let state = state_with_facing(block, "east");
        let (mut world, pos) = world_with_lectern(state);
        assert_eq!(property(world.get_state_world(pos.0, pos.1, pos.2), "facing"), Some("east"));

        let dirty = signal_page_change(&mut world, pos);
        let after = world.get_state_world(pos.0, pos.1, pos.2);
        assert!(powered(after));
        assert_eq!(property(after, "facing"), Some("east"), "facing conservé");
        assert!(!dirty.is_empty());
        assert_eq!(world.ticks.len(), 1, "tick de 2 ticks planifié");

        // 1 tick : toujours allumé (échéance à 2).
        let _ = world.tick();
        assert!(powered(world.get_state_world(pos.0, pos.1, pos.2)));
        // 2e tick : `LecternBlock.tick` éteint l'impulsion.
        let _ = world.tick();
        assert!(!powered(world.get_state_world(pos.0, pos.1, pos.2)));
        assert_eq!(
            property(world.get_state_world(pos.0, pos.1, pos.2), "facing"),
            Some("east")
        );
    }

    /// `resetBookState` met `has_book`, éteint `powered` et garde `facing`.
    #[test]
    fn reset_book_state_conserve_l_orientation() {
        data();
        let block = lectern_block();
        let state = state_with_facing(block, "west");
        let (mut world, pos) = world_with_lectern(state);
        let dirty = reset_book_state(&mut world, pos, true);
        assert!(!dirty.is_empty());
        let s = world.get_state_world(pos.0, pos.1, pos.2);
        assert!(has_book(s));
        assert!(!powered(s));
        assert_eq!(property(s, "facing"), Some("west"));

        // Impulsion puis retrait du livre : powered retombe et has_book=false.
        let _ = signal_page_change(&mut world, pos);
        assert!(powered(world.get_state_world(pos.0, pos.1, pos.2)));
        let _ = reset_book_state(&mut world, pos, false);
        let s = world.get_state_world(pos.0, pos.1, pos.2);
        assert!(!has_book(s));
        assert!(!powered(s));

        // Un bloc non-lectern est ignoré.
        let stone = default_state(crate::minecraft_data::id_by_name("stone").unwrap());
        world.set_state_world(pos.0, pos.1, pos.2, stone);
        assert!(reset_book_state(&mut world, pos, true).is_empty());
        assert_eq!(world.get_state_world(pos.0, pos.1, pos.2), stone);
    }
}
