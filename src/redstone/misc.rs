// redstone/misc.rs - Composants redstone annexes : cloche et paratonnerre.
//
// `BellBlock` :
//   - `powered` suit `hasNeighborSignal` ; sur front montant, la cloche sonne
//     (`attemptToRing`) et l'état est écrit. Elle **n'émet aucun signal**, mais
//     `POWERED` est une propriété d'état existante ;
//   - pas d'animation/son côté module : l'événement part vers
//     [`RedstoneWorld::bell_ring`] ; [`bell_ring`] permet aussi un tintement
//     manuel (clic/projectile côté app).
//
// `LightningRodBlock` :
//   - un impact de foudre met `powered = true`, notifie le bloc opposé à
//     `facing` (`updateNeighbours`) et planifie 8 ticks ; au tick, `powered`
//     repasse à faux ;
//   - émet 15 en faible partout et 15 en fort vers `facing` (cf. `power.rs`).
//   - `onPlace` d'un paratonnerre déjà `powered` sans tick planifié le remet à
//     faux : non modélisé (le moteur ne pose pas d'état `powered` persistant).
use super::power::is_receiving_power;
use super::props::{prop_bool, prop_dir, with_bool};
use super::registry::{self, Kind};
use super::{
    dir, notify_neighbors, schedule, set_state_notify, Pending, Pos, RedstoneTicks, RedstoneWorld,
};

/// Durée du signal d'un paratonnerre (`LightningRodBlock` : 8 ticks).
pub const LIGHTNING_ROD_TICKS: u8 = 8;

// ── Cloche ───────────────────────────────────────────────────────────────────

/// `BellBlock.neighborChanged`.
pub(crate) fn bell_neighbor_update(
    world: &mut impl RedstoneWorld,
    pending: &mut Pending,
    pos: Pos,
    state: u16,
) {
    if registry::kind(world.block_id(state)) != Kind::Bell {
        return;
    }
    let receiving = is_receiving_power(world, pos);
    let powered = prop_bool(state, "powered").unwrap_or(false);
    if receiving != powered {
        if receiving {
            world.bell_ring(pos);
        }
        if let Some(next) = with_bool(state, "powered", receiving) {
            set_state_notify(world, pending, pos, next);
        }
    }
}

/// `LightningRodBlock.onPlace` : un état `powered` **posé** (chargé) sans tick
/// planifié est remis à faux. Ce n'est pas un comportement de voisinage : un
/// changement adjacent ne doit pas éteindre le paratonnerre avant ses 8 ticks.
pub(crate) fn lightning_neighbor_update(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pending: &mut Pending,
    pos: Pos,
    state: u16,
    source: Pos,
) {
    if registry::kind(world.block_id(state)) != Kind::LightningRod {
        return;
    }
    if source != pos {
        return;
    }
    if prop_bool(state, "powered").unwrap_or(false) && !ticks.is_scheduled(pos) {
        if let Some(next) = with_bool(state, "powered", false) {
            set_state_notify(world, pending, pos, next);
            if let Some(facing) = prop_dir(state, "facing") {
                notify_neighbors(pending, dir::offset(pos, facing.opposite()));
            }
        }
    }
}

/// Fait sonner une cloche manuellement (`BellBlock.onHit` : projectile, main).
/// Ne change pas `powered` (Vanilla). Renvoie `false` si ce n'est pas une
/// cloche.
pub fn bell_ring(world: &mut impl RedstoneWorld, pos: Pos) -> bool {
    if !super::ready() {
        return false;
    }
    let state = world.get_state(pos);
    if registry::kind(world.block_id(state)) != Kind::Bell {
        return false;
    }
    world.bell_ring(pos);
    true
}

// ── Paratonnerre ─────────────────────────────────────────────────────────────

/// `LightningRodBlock.onLightningStrike` : `powered = true`, notifie le bloc
/// derrière `facing` et planifie l'extinction à 8 ticks. Renvoie `false` si ce
/// n'est pas un paratonnerre.
pub fn lightning_strike(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pos: Pos,
) -> bool {
    if !super::ready() {
        return false;
    }
    let state = world.get_state(pos);
    if registry::kind(world.block_id(state)) != Kind::LightningRod {
        return false;
    }
    let mut pending = Pending::new();
    if let Some(next) = with_bool(state, "powered", true) {
        set_state_notify(world, &mut pending, pos, next);
    }
    if let Some(facing) = prop_dir(state, "facing") {
        notify_neighbors(&mut pending, dir::offset(pos, facing.opposite()));
    }
    if !ticks.is_scheduled(pos) {
        schedule(world, ticks, pos, LIGHTNING_ROD_TICKS);
    }
    super::flush(world, ticks, &mut pending);
    true
}

/// `LightningRodBlock.tick` : extinction et notification du bloc derrière.
pub(crate) fn scheduled_lightning_rod(
    world: &mut impl RedstoneWorld,
    pending: &mut Pending,
    pos: Pos,
) {
    let state = world.get_state(pos);
    if registry::kind(world.block_id(state)) != Kind::LightningRod {
        return;
    }
    if prop_bool(state, "powered").unwrap_or(false) {
        if let Some(next) = with_bool(state, "powered", false) {
            set_state_notify(world, pending, pos, next);
        }
        if let Some(facing) = prop_dir(state, "facing") {
            notify_neighbors(pending, dir::offset(pos, facing.opposite()));
        }
    }
}
