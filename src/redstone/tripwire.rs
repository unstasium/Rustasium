// redstone/tripwire.rs - Fil de déclenchement et crochets (`TripWireBlock`,
// `TripWireHookBlock`, 1.20.1).
//
// Règles portées :
//   - **Connexions** (`TripWireBlock.updateShape`) : `north/east/south/west`
//     vrais vers un autre fil ou vers un crochet dont `facing` pointe vers le
//     fil (`shouldConnectTo`) ;
//   - **Chaîne** (`TripWireHookBlock.calculateState`) : depuis un crochet, on
//     parcourt `facing` jusqu'à 42 blocs ; un second crochet de `facing` opposé
//     rend la chaîne `attached`. `powered` = chaîne attachée et au moins un fil
//     **non désarmé** sous tension. Les deux crochets et tous les fils portent
//     `attached` ; les crochets portent `powered` ;
//   - **Passage d'entité** (`TripWireBlock.entityInside`/`checkPressed`) :
//     [`on_entity_cross`] met le fil sous tension, met à jour les crochets et
//     planifie une re-vérification à 10 ticks ; [`set_entity_present`] permet à
//     l'appelant de maintenir/relâcher l'état tant qu'une entité occupe le fil.
//     Au tick, le module interroge [`RedstoneWorld::entity_on_tripwire`] (le
//     monde réel y branche le joueur ; les mobs restent à câbler) ;
//   - **Cisailles** (`playerWillDestroy`) : [`disarm`] passe `disarmed = true`
//     (le fil reste posé et ne fait plus émettre les crochets) ;
//   - le crochet émet 15 (faible partout, fort vers `facing`).
//
// Sans entités dans le cœur redstone, le crochet n'a pas d'AABB à tester :
// `on_entity_cross` est le point d'entrée explicite et la re-vérification
// utilise le hook du monde (défaut : aucune entité).
use super::props::{prop_bool, prop_dir, with_bool};
use super::registry::{self, Kind};
use super::{dir, schedule, set_state_notify, Dir, Pending, Pos, RedstoneTicks, RedstoneWorld};

/// Période de re-vérification d'un fil sous tension
/// (`TripWireBlock.RECHECK_PERIOD`).
pub const TRIPWIRE_RECHECK: u8 = 10;

/// Longueur maximale d'une chaîne (`WIRE_DIST_MAX`).
const WIRE_DIST_MAX: i32 = 42;

/// Vrai si le bloc voisin doit être connecté au fil dans la direction `d`
/// (`TripWireBlock.shouldConnectTo`).
fn should_connect(world: &impl RedstoneWorld, neighbor: u16, d: Dir) -> bool {
    match registry::kind(world.block_id(neighbor)) {
        Kind::Tripwire => true,
        Kind::TripwireHook => prop_dir(neighbor, "facing") == Some(d.opposite()),
        _ => false,
    }
}

/// `pos + dir * i`.
fn along(pos: Pos, d: Dir, i: i32) -> Pos {
    let (dx, dy, dz) = d.offset();
    (pos.0 + dx * i, pos.1 + dy * i, pos.2 + dz * i)
}

/// Recalcule `attached`/`powered` des deux crochets et `attached` des fils
/// d'une chaîne, à partir de la tension des fils (portée par `powered`).
fn calculate_state(
    world: &mut impl RedstoneWorld,
    _ticks: &mut RedstoneTicks,
    pending: &mut Pending,
    hook_pos: Pos,
    state: u16,
) {
    let Some(facing) = prop_dir(state, "facing") else {
        return;
    };
    let mut wires: Vec<(Pos, u16)> = Vec::new();
    let mut found = 0i32;
    let mut wire_powered = false;
    for i in 1..WIRE_DIST_MAX {
        let pos = along(hook_pos, facing, i);
        let neighbor = world.get_state(pos);
        match registry::kind(world.block_id(neighbor)) {
            Kind::TripwireHook => {
                if prop_dir(neighbor, "facing") == Some(facing.opposite()) {
                    found = i;
                }
                break;
            }
            Kind::Tripwire => {
                let armed = !prop_bool(neighbor, "disarmed").unwrap_or(false);
                wire_powered |= armed && prop_bool(neighbor, "powered").unwrap_or(false);
                wires.push((pos, neighbor));
            }
            _ => break,
        }
    }

    let attached = found > 1;
    let powered = attached && wire_powered;

    // `attached` sur les fils (Vanilla ne réécrit que si le crochet change
    // d'état, mais l'écriture conditionnelle converge de la même façon).
    for (pos, wire_state) in wires {
        if prop_bool(wire_state, "attached") != Some(attached) {
            if let Some(next) = with_bool(wire_state, "attached", attached) {
                set_state_notify(world, pending, pos, next);
            }
        }
    }

    let hook_next = with_bool(
        with_bool(state, "attached", attached).unwrap_or(state),
        "powered",
        powered,
    );
    if let Some(next) = hook_next {
        set_state_notify(world, pending, hook_pos, next);
    }
    if found > 0 {
        let other_pos = along(hook_pos, facing, found);
        let other = world.get_state(other_pos);
        if let Some(next) = with_bool(
            with_bool(other, "attached", attached).unwrap_or(other),
            "powered",
            powered,
        ) {
            set_state_notify(world, pending, other_pos, next);
        }
        // `TripWireHookBlock.notifyNeighbors` : le bloc derrière le crochet.
        super::notify_neighbors(pending, dir::offset(other_pos, facing));
    }
    // Le bloc d'accroche du crochet (derrière `facing`) est notifié comme dans
    // Vanilla quand la sortie change.
    if prop_bool(state, "powered") != Some(powered) {
        super::notify_neighbors(pending, dir::offset(hook_pos, facing.opposite()));
    }
}

/// Recalcule l'état des crochets atteignables depuis un fil (`updateSource`).
fn update_source(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pending: &mut Pending,
    pos: Pos,
    state: u16,
) {
    let _ = state;
    for d in Dir::HORIZONTAL {
        for i in 1..WIRE_DIST_MAX {
            let p = along(pos, d, i);
            let neighbor = world.get_state(p);
            match registry::kind(world.block_id(neighbor)) {
                Kind::TripwireHook => {
                    if prop_dir(neighbor, "facing") == Some(d.opposite()) {
                        calculate_state(world, ticks, pending, p, neighbor);
                    }
                    break;
                }
                Kind::Tripwire => {}
                _ => break,
            }
        }
    }
}

/// `TripWireBlock.neighborChanged` / `TripWireHookBlock.neighborChanged`.
pub(crate) fn neighbor_update(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pending: &mut Pending,
    pos: Pos,
    state: u16,
) {
    match registry::kind(world.block_id(state)) {
        Kind::Tripwire => {
            let mut state = state;
            for d in Dir::HORIZONTAL {
                let neighbor = world.get_state(dir::offset(pos, d));
                let connect = should_connect(world, neighbor, d);
                if prop_bool(state, d.name()) != Some(connect) {
                    if let Some(next) = with_bool(state, d.name(), connect) {
                        set_state_notify(world, pending, pos, next);
                        state = next;
                    }
                }
            }
            update_source(world, ticks, pending, pos, state);
        }
        Kind::TripwireHook => calculate_state(world, ticks, pending, pos, state),
        _ => {}
    }
}

/// `TripWireBlock.entityInside` : une entité traverse le fil. Met le fil sous
/// tension, met à jour les crochets et planifie la re-vérification à 10 ticks.
///
/// `pos` peut être un fil ou un crochet ; pour un crochet, le premier fil de
/// sa chaîne est utilisé. Renvoie `true` si un fil a été trouvé.
pub fn on_entity_cross(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pos: Pos,
) -> bool {
    if !super::ready() {
        return false;
    }
    set_entity_present(world, ticks, pos, true)
}

/// Maintient/relâche l'état « entité sur le fil » (équivalent
/// `TripWireBlock.checkPressed`, sans AABB : l'appelant sait qui croise).
///
/// `present = true` arme le fil et replanifie 10 ticks ; `present = false`
/// relâche immédiatement. Renvoie `false` si `pos` n'est ni un fil ni un
/// crochet relié à un fil.
pub fn set_entity_present(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pos: Pos,
    present: bool,
) -> bool {
    if !super::ready() {
        return false;
    }
    let state = world.get_state(pos);
    match registry::kind(world.block_id(state)) {
        Kind::Tripwire => {
            let mut pending = Pending::new();
            let powered = prop_bool(state, "powered").unwrap_or(false);
            let mut state = state;
            if powered != present {
                if let Some(next) = with_bool(state, "powered", present) {
                    set_state_notify(world, &mut pending, pos, next);
                    state = next;
                }
            }
            update_source(world, ticks, &mut pending, pos, state);
            if present && !ticks.is_scheduled(pos) {
                schedule(world, ticks, pos, TRIPWIRE_RECHECK);
            }
            super::flush(world, ticks, &mut pending);
            true
        }
        Kind::TripwireHook => {
            // Depuis un crochet, le premier fil dans `facing` porte l'état.
            let Some(facing) = prop_dir(state, "facing") else {
                return false;
            };
            for i in 1..WIRE_DIST_MAX {
                let p = along(pos, facing, i);
                let neighbor = world.get_state(p);
                match registry::kind(world.block_id(neighbor)) {
                    Kind::Tripwire => {
                        return set_entity_present(world, ticks, p, present);
                    }
                    _ => return false,
                }
            }
            false
        }
        _ => false,
    }
}

/// `TripWireBlock.tick` : si le fil est sous tension, re-vérifie la présence
/// d'une entité via le hook du monde ; sinon relâche. Replanifie à 10 ticks
/// tant qu'une entité est présente.
pub(crate) fn scheduled_tick(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pending: &mut Pending,
    pos: Pos,
) {
    let state = world.get_state(pos);
    match registry::kind(world.block_id(state)) {
        Kind::Tripwire => {
            if !prop_bool(state, "powered").unwrap_or(false) {
                return;
            }
            let present = world.entity_on_tripwire(pos);
            let mut state = state;
            if !present {
                if let Some(next) = with_bool(state, "powered", false) {
                    set_state_notify(world, pending, pos, next);
                    state = next;
                }
                update_source(world, ticks, pending, pos, state);
            } else if !ticks.is_scheduled(pos) {
                schedule(world, ticks, pos, TRIPWIRE_RECHECK);
            }
        }
        Kind::TripwireHook => calculate_state(world, ticks, pending, pos, state),
        _ => {}
    }
}

/// `TripWireBlock.playerWillDestroy` avec des cisailles : `disarmed = true`.
///
/// Renvoie `false` si ce n'est pas un fil. Le bloc n'est pas retiré (Vanilla :
/// les cisailles désarment sans casser).
pub fn disarm(world: &mut impl RedstoneWorld, ticks: &mut RedstoneTicks, pos: Pos) -> bool {
    if !super::ready() {
        return false;
    }
    let state = world.get_state(pos);
    if registry::kind(world.block_id(state)) != Kind::Tripwire {
        return false;
    }
    let mut pending = Pending::new();
    let mut state = state;
    if !prop_bool(state, "disarmed").unwrap_or(false) {
        if let Some(next) = with_bool(state, "disarmed", true) {
            set_state_notify(world, &mut pending, pos, next);
            state = next;
        }
    }
    update_source(world, ticks, &mut pending, pos, state);
    super::flush(world, ticks, &mut pending);
    true
}
