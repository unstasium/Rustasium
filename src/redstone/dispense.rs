// redstone/dispense.rs — Distributeur, goutteur et TNT (Vanilla 1.20.1).
//
// Port de `DispenserBlock.neighborChanged`/`tick`, `DropperBlock` (même
// déclenchement) et `TntBlock.neighborChanged` :
//   · **déclenchement** : `triggered` suit `hasNeighborSignal(pos) ||
//     hasNeighborSignal(pos.above())` ; au front **montant**, le blockstate
//     `triggered=true` est posé (flag 4 : sans notification de voisinage,
//     comme Vanilla) et un tick est planifié à **4 ticks** ; le tick échu
//     distribue (`RedstoneWorld::dispense` → `dispenser::dispense_from`) ;
//   · **front descendant** : `triggered=false` (pas de tick) ;
//   · **TNT** : au signal (`hasNeighborSignal`), amorçage + retrait du bloc
//     (`RedstoneWorld::ignite_tnt` puis mise à l'air notifiée).
use super::power::is_receiving_power;
use super::props::{default_state, prop_bool, with_bool};
use super::{dir, schedule, set_state_notify, Dir, Pending, Pos, RedstoneTicks, RedstoneWorld};

/// `DispenserBlock.TRIGGER_DURATION` : tick planifié au front montant.
pub(crate) const DISPENSE_TRIGGER_DELAY: u8 = 4;

/// `DispenserBlock.neighborChanged` (distributeur et goutteur).
pub(crate) fn dispenser_neighbor_update(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pending: &mut Pending,
    pos: Pos,
    state: u16,
) {
    // `hasNeighborSignal(pos) || hasNeighborSignal(pos.above())`.
    let flag =
        is_receiving_power(world, pos) || is_receiving_power(world, dir::offset(pos, Dir::Up));
    let triggered = prop_bool(state, "triggered").unwrap_or(false);
    if flag && !triggered {
        // `setBlock(..., 4)` : l'état change sans notifier le voisinage (le
        // rendu est marqué par l'adaptateur).
        if let Some(next) = with_bool(state, "triggered", true) {
            if world.get_state(pos) != next {
                world.set_state(pos, next);
            }
        }
        schedule(world, ticks, pos, DISPENSE_TRIGGER_DELAY);
    } else if !flag && triggered {
        if let Some(next) = with_bool(state, "triggered", false) {
            if world.get_state(pos) != next {
                world.set_state(pos, next);
            }
        }
    }
}

/// `DispenserBlock.tick` : `dispenseFrom` (le block entity et le comportement
/// d'item vivent dans `world::block_entity::dispenser`).
pub(crate) fn dispenser_scheduled_tick(world: &mut impl RedstoneWorld, pos: Pos) {
    world.dispense(pos);
}

/// `TntBlock.neighborChanged` : signal ⇒ amorçage (`PrimedTnt`) puis retrait
/// du bloc (`removeBlock(pos, false)` : notification de voisinage).
pub(crate) fn tnt_neighbor_update(world: &mut impl RedstoneWorld, pending: &mut Pending, pos: Pos) {
    if !is_receiving_power(world, pos) {
        return;
    }
    if world.ignite_tnt(pos) {
        set_state_notify(world, pending, pos, default_state(0));
    }
}
