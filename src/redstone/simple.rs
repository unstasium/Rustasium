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
// Plaque (`BasePressurePlateBlock` / `PressurePlateBlock` /
// `WeightedPressurePlateBlock`) :
//   - `getSignalStrength` compte les entités dont l'AABB intersecte
//     `TOUCH_AABB` (0,0625..0,9375 × 0..0,25 × 0,0625..0,9375), hors
//     spectateurs et `isIgnoringBlockTriggers()` ; les plaques normales
//     exigent une `LivingEntity` si `Sensitivity.MOBS` (pierre / pierre noire
//     polie), sinon toute entité (`EVERYTHING`) ; les pondérées comptent
//     `Entity.class` : or `maxWeight = 15`, fer `maxWeight = 150`,
//     signal = `ceil(min(maxWeight, n) / maxWeight * 15)` (0 si n = 0) ;
//   - `entityInside` ne fait rien si le signal courant est non nul ; sinon
//     `checkPressed` recompte et met à jour l'état (`powered` bool ou `power`
//     analogique), notifie la plaque et le bloc du dessous, et planifie
//     `getPressedTime()` (20 ticks, 10 pondérées) tant que le signal > 0 ;
//   - `tick` (toutes les 20/10 ticks) refait `checkPressed` si le signal > 0
//     (relâche la plaque si plus aucune entité, ou ajuste le signal pondéré) ;
//   - `set_pressure_plate` reste l'API historique de forçage manuel (sature
//     15) pour les mondes qui n'exposent pas `entity_contacts` ; elle est
//     conservée pour les appelants existants.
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
    dir, gate, notify_neighbors, schedule, set_state_notify, Dir, EntityAabb, EntityContact,
    Pending, Pos, RedstoneTicks, RedstoneWorld,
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

// ── Hopper ───────────────────────────────────────────────────────────────────

/// `HopperBlock.checkPoweredState` (`neighborChanged`) : `ENABLED` vaut
/// `!hasNeighborSignal` ; la différence d'état est écrite avec notification
/// (`setBlock(..., 4)`).
pub(crate) fn hopper_neighbor_update(
    world: &mut impl RedstoneWorld,
    pending: &mut Pending,
    pos: Pos,
    state: u16,
) {
    if registry::kind(world.block_id(state)) != Kind::Hopper {
        return;
    }
    let enabled = !is_receiving_power(world, pos);
    if prop_bool(state, "enabled").unwrap_or(true) != enabled {
        if let Some(next) = with_bool(state, "enabled", enabled) {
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

/// `BasePressurePlateBlock.TOUCH_AABB` : `Block.box(1, 0, 1, 15, 4, 15)`
/// (1/16 = 0,0625 ; 15/16 = 0,9375 ; 4/16 = 0,25).
const TOUCH_AABB_MIN: [f64; 3] = [0.0625, 0.0, 0.0625];
const TOUCH_AABB_MAX: [f64; 3] = [0.9375, 0.25, 0.9375];

/// Zone de contact d'une plaque à `pos` (`TOUCH_AABB.move(pos)`).
fn touch_aabb(pos: Pos) -> EntityAabb {
    EntityAabb::at_block(pos, TOUCH_AABB_MIN, TOUCH_AABB_MAX)
}

/// Prédicats `EntitySelector.NO_SPECTATORS.and(e -> !e.isIgnoringBlockTriggers())`
/// + `LivingEntity` pour `Sensitivity.MOBS`.
fn contact_counts(contact: &EntityContact, area: &EntityAabb, living_only: bool) -> bool {
    !contact.spectator
        && !contact.ignoring_block_triggers
        && (!living_only || contact.living)
        && contact.aabb.intersects(area)
}

/// `getSignalStrength` (partie pure) : signal 0-15 pour l'état et les entités
/// comptées. `max_weight` = `Some(15|150)` pour les plaques pondérées, `None`
/// pour une plaque booléenne (`MOBS` si `living_only`, sinon `EVERYTHING`).
fn signal_from_contacts(
    max_weight: Option<u16>,
    living_only: bool,
    contacts: &[EntityContact],
    area: &EntityAabb,
) -> u8 {
    let count = contacts
        .iter()
        .filter(|c| contact_counts(c, area, living_only))
        .count();
    match max_weight {
        Some(weight) => {
            let i = count.min(weight as usize);
            if i == 0 {
                0
            } else {
                // Formule Vanilla en `float` : `Mth.ceil(f * 15.0F)`.
                let f = (i as f32) / (weight as f32);
                (f * 15.0_f32).ceil() as u8
            }
        }
        None => {
            if count > 0 {
                15
            } else {
                0
            }
        }
    }
}

/// `getSignalStrength(level, pos)` pour une plaque à `pos`, `None` si le
/// monde n'expose pas d'entités (`entity_contacts` non implémenté).
fn plate_signal_strength(
    world: &impl RedstoneWorld,
    pos: Pos,
    state: u16,
) -> Option<u8> {
    let area = touch_aabb(pos);
    let contacts = world.entity_contacts(area)?;
    let block = world.block_id(state);
    let max_weight = registry::plate_max_weight(block);
    let living_only = max_weight.is_none() && registry::plate_sensitivity_mobs(block);
    Some(signal_from_contacts(max_weight, living_only, &contacts, &area))
}

/// `getSignalForState` : signal porté par l'état (0-15).
fn signal_for_state(state: u16) -> u8 {
    plate_output(state)
}

/// `setSignalForState` : `power` (pondérées) ou `powered` booléen.
fn set_signal_for_state(state: u16, signal: u8) -> Option<u16> {
    if super::props::prop(state, "power").is_some() {
        with_u8(state, "power", signal)
    } else {
        with_bool(state, "powered", signal > 0)
    }
}

/// `BasePressurePlateBlock.updateNeighbours` : notifie la plaque et le bloc
/// du dessous (le `set_state_notify` a déjà mis les 6 voisins de la plaque en
/// file ; on ajoute ceux du bloc inférieur).
fn update_plate_neighbours(pending: &mut Pending, pos: Pos) {
    notify_neighbors(pending, dir::offset(pos, Dir::Down));
}

/// `BasePressurePlateBlock.checkPressed` : recompte, écrit le signal si
/// différent, notifie le voisinage et re-planifie si le signal > 0.
/// `None` si `pos` n'est pas une plaque ou si le monde n'expose pas d'entités.
fn check_pressed(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pending: &mut Pending,
    pos: Pos,
) -> Option<bool> {
    let state = world.get_state(pos);
    let block = world.block_id(state);
    if registry::kind(block) != Kind::Plate {
        return Some(false);
    }
    let old_signal = signal_for_state(state);
    let signal = plate_signal_strength(world, pos, state)?;
    if old_signal != signal {
        if let Some(next) = set_signal_for_state(state, signal) {
            set_state_notify(world, pending, pos, next);
            update_plate_neighbours(pending, pos);
        }
    }
    if signal > 0 {
        schedule(world, ticks, pos, registry::plate_tick_rate(block));
    }
    Some(true)
}

/// `BasePressurePlateBlock.entityInside` : ne fait rien si la plaque émet
/// déjà (`getSignalForState != 0`) ; sinon `checkPressed`.
pub(crate) fn pressure_plate_entity_inside(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pending: &mut Pending,
    pos: Pos,
) -> bool {
    let state = world.get_state(pos);
    let block = world.block_id(state);
    if registry::kind(block) != Kind::Plate {
        return false;
    }
    let area = touch_aabb(pos);
    if world.entity_contacts(area).is_none() {
        // Compatibilité : monde sans entités exposées -> forçage booléen.
        return set_pressure_plate(world, ticks, pending, pos, true);
    }
    if signal_for_state(state) != 0 {
        return true;
    }
    check_pressed(world, ticks, pending, pos).unwrap_or(true)
}

/// Presse/relâche une plaque **manuellement** (API historique ; `pressed` ⇒
/// 15/0, ou `powered` booléen). Planifie la re-vérification tant qu'elle est
/// pressée.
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
    update_plate_neighbours(pending, pos);
    if pressed {
        schedule(world, ticks, pos, registry::plate_tick_rate(block));
    }
    true
}

/// `BasePressurePlateBlock.tick` / `scheduledTick` : si la plaque émet un
/// signal, refait `checkPressed` (recompte les entités ; relâche à 0 si plus
/// personne). Sans `entity_contacts` (monde historique), re-planifie tant
/// qu'un signal est émis ; l'appelant relâche la plaque.
pub(crate) fn plate_scheduled_tick(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pending: &mut Pending,
    pos: Pos,
) {
    let state = world.get_state(pos);
    let block = world.block_id(state);
    if registry::kind(block) != Kind::Plate {
        return;
    }
    if world.entity_contacts(touch_aabb(pos)).is_none() {
        if plate_output(state) > 0 {
            schedule(world, ticks, pos, registry::plate_tick_rate(block));
        }
        return;
    }
    if signal_for_state(state) > 0 {
        let _ = check_pressed(world, ticks, pending, pos);
    }
}
