// redstone/simple.rs - Composants simples : levier, bouton, plaque, lampe,
// observateur (Vanilla 1.20.1).
//
// Levier (`LeverBlock`) : bascule `powered` ; émet 15 en faible dans toutes
// les directions, en fort vers `WallMountedBlock.getDirection` (le bloc qui le
// porte : dessous si `face=floor`, dessus si `face=ceiling`, le mur si
// `face=wall`).
//
// Bouton (`ButtonBlock`) : `press_button` presse (déjà pressé ⇒ ignoré), émet
// comme le levier, et planifie 20 ticks (pierre) / 30 (bois) avant relâche.
//
// Plaque (`AbstractPressurePlateBlock`) : `set_pressure_plate` est **immédiat**
// (pas de délai d'allumage) ; émet 15 en faible partout, en fort vers le bas
// (`dir == UP` : le bloc sous la plaque) ; re-planifie tant qu'elle est
// pressée (10 ticks pondérées / 20) — sans entités, c'est l'appelant qui
// relâche.
//
// Lampe (`RedstoneLampBlock`) : `lit` suit `isReceivingRedstonePower` —
// allumage immédiat, extinction après 4 ticks.
//
// Observateur (`ObserverBlock`) : détecte le changement d'état du bloc devant
// (`facing`), impulsion de 2 ticks émise derrière (`-facing`), faible et fort.
use super::power::{is_receiving_power, plate_output, wall_mounted_direction};
use super::props::{prop_bool, prop_dir, with_bool, with_u8};
use super::registry::{self, Kind};
use super::{
    dir, gate, notify_neighbors, schedule, set_state_notify, Dir, Pending, Pos, RedstoneTicks,
    RedstoneWorld,
};

/// Vanilla `updateNeighbors` des blocs montés (`LeverBlock`/`ButtonBlock`) :
/// notifie en plus les voisins du **bloc porteur** (`pos - getDirection`).
fn notify_attachment(pending: &mut Pending, pos: Pos, state: u16) {
    if let Some(dir) = wall_mounted_direction(state) {
        notify_neighbors(pending, dir::offset(pos, dir.opposite()));
    }
}

// ── Lampe ────────────────────────────────────────────────────────────────────

/// `RedstoneLampBlock.neighborUpdate`.
pub(crate) fn lamp_neighbor_update(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pending: &mut Pending,
    pos: Pos,
    state: u16,
) {
    let lit = prop_bool(state, "lit").unwrap_or(false);
    let receiving = is_receiving_power(world, pos);
    if lit != receiving {
        if lit {
            // Extinction différée de 4 ticks.
            schedule(world, ticks, pos, 4);
        } else if let Some(next) = with_bool(state, "lit", true) {
            set_state_notify(world, pending, pos, next);
        }
    }
}

/// `RedstoneLampBlock.scheduledTick` : éteint si plus alimentée.
pub(crate) fn lamp_scheduled_tick(world: &mut impl RedstoneWorld, pending: &mut Pending, pos: Pos) {
    let state = world.get_state(pos);
    if registry::kind(world.block_id(state)) != Kind::Lamp {
        return;
    }
    if prop_bool(state, "lit").unwrap_or(false) && !is_receiving_power(world, pos) {
        if let Some(next) = with_bool(state, "lit", false) {
            set_state_notify(world, pending, pos, next);
        }
    }
}

// ── Observateur ──────────────────────────────────────────────────────────────

/// `ObserverBlock.getStateForNeighborUpdate` : un changement sur la face
/// observée planifie l'impulsion (2 ticks) si l'observateur est au repos.
pub(crate) fn observer_neighbor_update(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pending: &mut Pending,
    pos: Pos,
    state: u16,
    source: Pos,
) {
    if prop_bool(state, "powered").unwrap_or(false) {
        // `ObserverBlock.onPlace` : un observateur posé (ou chargé) déjà
        // `powered` sans tick en attente est remis au repos et notifie sa
        // sortie. Sans cela il resterait bloqué à 15 indéfiniment.
        if source == pos && !ticks.is_scheduled(pos) {
            if let Some(next) = with_bool(state, "powered", false) {
                set_state_notify(world, pending, pos, next);
                gate::notify_target(pending, pos, prop_dir(state, "facing"));
            }
        }
        return;
    }
    if prop_dir(state, "facing") != dir::dir_to(pos, source) {
        return;
    }
    if !ticks.is_scheduled(pos) {
        schedule(world, ticks, pos, 2);
    }
}

/// `ObserverBlock.scheduledTick` : bascule `powered` ; allumage ⇒ replanifie
/// 2 ticks (impulsion de 2 ticks).
pub(crate) fn observer_scheduled_tick(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pending: &mut Pending,
    pos: Pos,
) {
    let state = world.get_state(pos);
    if registry::kind(world.block_id(state)) != Kind::Observer {
        return;
    }
    if prop_bool(state, "powered").unwrap_or(false) {
        if let Some(next) = with_bool(state, "powered", false) {
            set_state_notify(world, pending, pos, next);
        }
    } else {
        if let Some(next) = with_bool(state, "powered", true) {
            set_state_notify(world, pending, pos, next);
        }
        schedule(world, ticks, pos, 2);
    }
    gate::notify_target(pending, pos, prop_dir(state, "facing"));
}

// ── Levier ───────────────────────────────────────────────────────────────────

/// Bascule un levier (`LeverBlock.togglePower`). `false` si ce n'est pas un
/// levier ou si l'écriture d'état échoue.
pub(crate) fn lever_toggle(
    world: &mut impl RedstoneWorld,
    pending: &mut Pending,
    pos: Pos,
) -> bool {
    let state = world.get_state(pos);
    if registry::kind(world.block_id(state)) != Kind::Lever {
        return false;
    }
    let powered = prop_bool(state, "powered").unwrap_or(false);
    match with_bool(state, "powered", !powered) {
        Some(next) => {
            set_state_notify(world, pending, pos, next);
            notify_attachment(pending, pos, next);
            true
        }
        None => false,
    }
}

// ── Bouton ───────────────────────────────────────────────────────────────────

/// Presse un bouton (`ButtonBlock.onUse`/`powerOn`). Déjà pressé ⇒ `false`
/// (Vanilla consomme le clic). Planifie la relâche (20/30 ticks).
pub(crate) fn press_button(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pending: &mut Pending,
    pos: Pos,
) -> bool {
    let state = world.get_state(pos);
    let block = world.block_id(state);
    if registry::kind(block) != Kind::Button {
        return false;
    }
    if prop_bool(state, "powered").unwrap_or(false) {
        return false;
    }
    match with_bool(state, "powered", true) {
        Some(next) => {
            set_state_notify(world, pending, pos, next);
            notify_attachment(pending, pos, next);
            schedule(world, ticks, pos, registry::press_ticks(block));
            true
        }
        None => false,
    }
}

/// `ButtonBlock.scheduledTick` : relâche le bouton.
pub(crate) fn button_scheduled_tick(
    world: &mut impl RedstoneWorld,
    pending: &mut Pending,
    pos: Pos,
) {
    let state = world.get_state(pos);
    if registry::kind(world.block_id(state)) != Kind::Button {
        return;
    }
    if prop_bool(state, "powered").unwrap_or(false) {
        if let Some(next) = with_bool(state, "powered", false) {
            set_state_notify(world, pending, pos, next);
            notify_attachment(pending, pos, next);
        }
    }
}

// ── Plaque de pression ───────────────────────────────────────────────────────

/// Presse/relâche une plaque (`AbstractPressurePlateBlock.updatePlateState`).
/// `pressed` ⇒ sortie 15 (booléenne `powered`, ou `power` pour les pondérées).
/// Planifie la re-vérification tant qu'elle est pressée.
pub(crate) fn set_pressure_plate(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pending: &mut Pending,
    pos: Pos,
    pressed: bool,
) -> bool {
    let state = world.get_state(pos);
    let block = world.block_id(state);
    if registry::kind(block) != Kind::Plate {
        return false;
    }
    let next = if super::props::prop(state, "power").is_some() {
        with_u8(state, "power", if pressed { 15 } else { 0 })
    } else {
        with_bool(state, "powered", pressed)
    };
    let Some(next) = next else {
        return false;
    };
    set_state_notify(world, pending, pos, next);
    // Vanilla `updateNeighbors` des plaques : le bloc du dessous aussi.
    notify_neighbors(pending, dir::offset(pos, Dir::Down));
    if pressed {
        schedule(world, ticks, pos, registry::plate_tick_rate(block));
    }
    true
}

/// `AbstractPressurePlateBlock.scheduledTick` : sans entités modélisées, on
/// re-planifie tant qu'un signal est émis ; l'appelant relâche la plaque.
pub(crate) fn plate_scheduled_tick(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pos: Pos,
) {
    let state = world.get_state(pos);
    let block = world.block_id(state);
    if registry::kind(block) != Kind::Plate {
        return;
    }
    if plate_output(state) > 0 {
        schedule(world, ticks, pos, registry::plate_tick_rate(block));
    }
}
