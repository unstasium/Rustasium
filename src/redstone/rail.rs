// redstone/rail.rs - Rails propulsés / détecteurs / activateurs (1.20.1).
//
// `PoweredRailBlock` :
//   - `powered = hasNeighborSignal(pos) || findPoweredRailSignal(true, 0) ||
//     findPoweredRailSignal(false, 0)` ;
//   - propagation le long du rail jusqu'à **8 blocs** dans chaque sens, en
//     suivant `shape` (`north_south`, `east_west`, `ascending_*`) ; un palier
//     ascendant se poursuit une fois avec le bloc inférieur ;
//   - au changement, notifie le bloc du dessous et, si ascendant, celui du
//     dessus ;
//   - n'émet aucun signal (le moteur de wagonnets lit [`powered_rail_at`]).
//
// `DetectorRailBlock` :
//   - `powered` si un wagonnet occupe la case (`minecart_on_rail`), re-vérifié
//     toutes les 20 ticks tant qu'il est présent ;
//   - émet 15 en faible partout, 15 en fort vers le bas
//     (`getDirectSignal direction == UP`) ;
//   - sortie analogique du wagonnet via [`RedstoneWorld::minecart_analog_output`].
//
// `ActivatorRailBlock` :
//   - `powered = hasNeighborSignal(pos)` (pas de propagation de chaîne) ;
//   - au passage d'un wagonnet, `activate_minecart` est appelé si alimenté
//     (`MinecartTNT` → amorçage, wagonnet à entonnoir → désactivation, etc.,
//     côté intégration).
//
// `rail` simple : aucun comportement. La forme n'est pas recalculée
// automatiquement (pas de `RailState`/connexions) : les états posés par le
// moteur sont conservés.
use super::dir::offset;
use super::power::is_receiving_power;
use super::props::{prop_bool, with_bool};
use super::registry::{self, Kind};
use super::{
    notify_neighbors, schedule, set_state_notify, Dir, MinecartKind, Pending, Pos, RedstoneTicks,
    RedstoneWorld,
};

/// Portée de propagation d'un rail propulsé (`findPoweredRailSignal` : 8).
pub const POWERED_RAIL_RANGE: u8 = 8;
/// Période de re-vérification du rail détecteur (`PRESSED_CHECK_PERIOD`).
pub const DETECTOR_CHECK_PERIOD: u8 = 20;

/// Vrai si le rail à `pos` est un rail propulsé alimenté (pour la physique des
/// wagonnets). Faux pour tout autre bloc.
pub fn powered_rail_at(world: &impl RedstoneWorld, pos: Pos) -> bool {
    let state = world.get_state(pos);
    registry::kind(world.block_id(state)) == Kind::PoweredRail
        && prop_bool(state, "powered").unwrap_or(false)
}

/// `BaseRailBlock.updateState` + `PoweredRailBlock.updateState` /
/// `ActivatorRailBlock.updateState`.
pub(crate) fn powered_neighbor_update(
    world: &mut impl RedstoneWorld,
    pending: &mut Pending,
    pos: Pos,
    state: u16,
) {
    let kind = registry::kind(world.block_id(state));
    if !matches!(kind, Kind::PoweredRail | Kind::ActivatorRail) {
        return;
    }
    let powered = prop_bool(state, "powered").unwrap_or(false);
    let target = if kind == Kind::PoweredRail {
        is_receiving_power(world, pos)
            || find_powered_rail_signal(world, pos, state, true, 0)
            || find_powered_rail_signal(world, pos, state, false, 0)
    } else {
        is_receiving_power(world, pos)
    };
    if target == powered {
        return;
    }
    let Some(next) = with_bool(state, "powered", target) else {
        return;
    };
    set_state_notify(world, pending, pos, next);
    notify_neighbors(pending, offset(pos, Dir::Down));
    if shape_is_ascending(&shape_of(state)) {
        notify_neighbors(pending, offset(pos, Dir::Up));
    }
}

fn shape_of(state: u16) -> &'static str {
    super::props::prop(state, "shape").unwrap_or("north_south")
}

fn shape_is_ascending(shape: &str) -> bool {
    shape.starts_with("ascending_")
}

/// `PoweredRailBlock.findPoweredRailSignal` : parcourt le rail dans un sens.
fn find_powered_rail_signal(
    world: &impl RedstoneWorld,
    pos: Pos,
    state: u16,
    forward: bool,
    depth: u8,
) -> bool {
    if depth >= POWERED_RAIL_RANGE {
        return false;
    }
    let (mut x, mut y, mut z) = pos;
    let mut flag = true;
    let mut shape = shape_of(state);
    match shape {
        "north_south" => {
            if forward {
                z += 1;
            } else {
                z -= 1;
            }
        }
        "east_west" => {
            if forward {
                x -= 1;
            } else {
                x += 1;
            }
        }
        "ascending_east" => {
            if forward {
                x -= 1;
            } else {
                x += 1;
                y += 1;
                flag = false;
            }
            shape = "east_west";
        }
        "ascending_west" => {
            if forward {
                x -= 1;
                y += 1;
                flag = false;
            } else {
                x += 1;
            }
            shape = "east_west";
        }
        "ascending_north" => {
            if forward {
                z += 1;
            } else {
                z -= 1;
                y += 1;
                flag = false;
            }
            shape = "north_south";
        }
        "ascending_south" => {
            if forward {
                z += 1;
                y += 1;
                flag = false;
            } else {
                z -= 1;
            }
            shape = "north_south";
        }
        _ => {}
    }
    let next = (x, y, z);
    if same_rail_with_power(world, next, forward, depth, shape) {
        return true;
    }
    flag && same_rail_with_power(world, (x, y - 1, z), forward, depth, shape)
}

/// `PoweredRailBlock.isSameRailWithPower`.
fn same_rail_with_power(
    world: &impl RedstoneWorld,
    pos: Pos,
    forward: bool,
    depth: u8,
    expected: &str,
) -> bool {
    let state = world.get_state(pos);
    if registry::kind(world.block_id(state)) != Kind::PoweredRail {
        return false;
    }
    let shape = shape_of(state);
    // Axes incompatibles : Vanilla refuse un rail perpendiculaire.
    let perpendicular_ns = matches!(shape, "north_south" | "ascending_north" | "ascending_south");
    let perpendicular_ew = matches!(shape, "east_west" | "ascending_east" | "ascending_west");
    if expected == "east_west" && perpendicular_ns {
        return false;
    }
    if expected == "north_south" && perpendicular_ew {
        return false;
    }
    if !prop_bool(state, "powered").unwrap_or(false) {
        return false;
    }
    is_receiving_power(world, pos)
        || find_powered_rail_signal(world, pos, state, forward, depth + 1)
}

/// `DetectorRailBlock.neighborChanged`/`onPlace` → `checkPressed`.
pub(crate) fn detector_neighbor_update(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pending: &mut Pending,
    pos: Pos,
    state: u16,
) {
    if registry::kind(world.block_id(state)) != Kind::DetectorRail {
        return;
    }
    check_pressed(world, ticks, pending, pos, state);
}

/// `DetectorRailBlock.tick` : re-vérifie la présence d'un wagonnet.
pub(crate) fn detector_scheduled_tick(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pending: &mut Pending,
    pos: Pos,
) {
    let state = world.get_state(pos);
    if registry::kind(world.block_id(state)) != Kind::DetectorRail {
        return;
    }
    check_pressed(world, ticks, pending, pos, state);
}

/// `DetectorRailBlock.checkPressed`.
fn check_pressed(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pending: &mut Pending,
    pos: Pos,
    state: u16,
) -> bool {
    let occupied = world.minecart_on_rail(pos);
    let powered = prop_bool(state, "powered").unwrap_or(false);
    let mut changed = false;
    if occupied != powered {
        if let Some(next) = with_bool(state, "powered", occupied) {
            set_state_notify(world, pending, pos, next);
            notify_neighbors(pending, offset(pos, Dir::Down));
            changed = true;
        }
    }
    if occupied {
        schedule(world, ticks, pos, DETECTOR_CHECK_PERIOD);
    }
    changed
}

/// `ActivatorRailBlock`/`DetectorRailBlock.onMinecartPass` : à appeler par
/// l'intégration quand un wagonnet entre sur (ou passe à) `pos`. Renvoie `true`
/// si un effet a eu lieu.
///
/// - rail détecteur : met `powered` à vrai immédiatement et planifie la
///   re-vérification à 20 ticks ;
/// - rail activateur alimenté : [`RedstoneWorld::activate_minecart`] ;
/// - rail propulsé : aucun effet ici (la physique lit [`powered_rail_at`]).
pub fn on_minecart_pass(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pos: Pos,
    kind: MinecartKind,
) -> bool {
    if !super::ready() {
        return false;
    }
    let state = world.get_state(pos);
    match registry::kind(world.block_id(state)) {
        Kind::DetectorRail => {
            let mut pending = Pending::new();
            let changed = check_pressed(world, ticks, &mut pending, pos, state);
            super::flush(world, ticks, &mut pending);
            changed
        }
        Kind::ActivatorRail => {
            if !prop_bool(state, "powered").unwrap_or(false) {
                return false;
            }
            world.activate_minecart(pos, kind)
        }
        _ => false,
    }
}

/// `DetectorRailBlock.getAnalogOutputSignal` : sortie du wagonnet présent.
/// Exposé pour l'intégration comparateur (le rail lui-même n'a pas de block
/// entity).
pub fn detector_analog_output(world: &impl RedstoneWorld, pos: Pos) -> Option<u8> {
    let state = world.get_state(pos);
    if registry::kind(world.block_id(state)) != Kind::DetectorRail {
        return None;
    }
    if !prop_bool(state, "powered").unwrap_or(false) {
        return None;
    }
    world.minecart_analog_output(pos).map(|v| v.min(15))
}

/// Propriété `shape` d'un rail (`north_south` par défaut).
pub fn rail_shape(world: &impl RedstoneWorld, pos: Pos) -> Option<&'static str> {
    let state = world.get_state(pos);
    if !matches!(
        registry::kind(world.block_id(state)),
        Kind::Rail | Kind::PoweredRail | Kind::DetectorRail | Kind::ActivatorRail
    ) {
        return None;
    }
    Some(shape_of(state))
}
