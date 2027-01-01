// redstone/gate.rs - Portes logiques : répéteur et comparateur.
//
// Porté de `AbstractRedstoneGateBlock` (Yarn) / `DiodeBlock` + `RepeaterBlock`
// + `ComparatorBlock` (1.20.1).
//
// Orientation Vanilla : `facing` pointe vers l'**entrée** (le bloc lu devant,
// `getInputSignal` : `pos.offset(FACING)`), la sortie est `-facing`
// (`getWeakRedstonePower` : `FACING == direction` avec dir = récepteur →
// émetteur). Quand un joueur pose un répéteur/comparateur, la sortie part à
// l'opposé de son regard.
//
// Répéteur :
//   - délai `delay * 2` ticks (1..4 ⇒ 2/4/6/8) ;
//   - verrouillage : `locked = entrée de côté > 0` avec `gates_only = true`
//     (seuls répéteur/comparateur comptent), recalculé à chaque changement de
//     voisin ; verrouillé, il ignore les mises à jour et ticks ;
//   - `neighborUpdate` planifie si `powered != has_power` ;
//   - `scheduledTick` bascule `powered` et replanifie tant que l'entrée est
//     présente mais le signal pas encore propagé.
//
// Comparateur :
//   - `getPower` lit d'abord le signal devant, puis la **sortie analogique**
//     d'un bloc (`hasAnalogOutputSignal` : composteur, chaudron, ruche, rail
//     détecteur, bloc de commande, bureau de lecture, cadre de portail de
//     l'End, gâteau/bougie, ancre de réapparition) ou d'un conteneur devant
//     (interface `ContainerSignal` fournie par l'appelant : coffres, hoppers,
//     fours, jukebox, bibliothèque sculptée, capteur sculk…), ou derrière un
//     bloc plein (sortie du bloc au-delà et/ou **cadre d'objet** de même
//     direction via `RedstoneWorld::item_frame_analog_output`, comme
//     `ComparatorBlock.getItemFrame`) ;
//   - comparaison : `sortie = entrée` si côté ≤ entrée, sinon 0 ;
//     soustraction : `sortie = entrée - côté` si côté ≤ entrée, sinon 0 ;
//   - `powered = sortie > 0`, mise à jour après 2 ticks ;
//   - pas de BlockEntity : la sortie est recalculée à la volée, et
//     [`RedstoneTicks`] mémorise la dernière sortie pour détecter les
//     changements et planifier la propagation.
use super::dir::offset;
use super::power::{control_input, emitted_power};
use super::props::{prop_bool, prop_dir, prop_u8, with_bool};
use super::rail;
use super::registry::{self, Kind};
use super::ticks::TickPriority;
use super::{schedule_priority, set_state_notify, Dir, Pending, Pos, RedstoneTicks, RedstoneWorld};

/// `AbstractRedstoneGateBlock.getPower` : signal lu devant la porte.
pub(crate) fn gate_power(world: &impl RedstoneWorld, pos: Pos, state: u16) -> u8 {
    let Some(facing) = prop_dir(state, "facing") else {
        return 0;
    };
    let front = offset(pos, facing);
    let mut signal = emitted_power(world, front, facing, true);
    if signal < 15 {
        let front_state = world.get_state(front);
        if registry::kind(world.block_id(front_state)) == Kind::Wire {
            signal = signal.max(prop_u8(front_state, "power").unwrap_or(0));
        }
    }
    signal
}

/// `getMaxInputLevelSides` : max des entrées de côté.
fn side_input(world: &impl RedstoneWorld, pos: Pos, state: u16, gates_only: bool) -> u8 {
    let Some(facing) = prop_dir(state, "facing") else {
        return 0;
    };
    let clockwise = facing.rotate_cw();
    let counter = facing.rotate_ccw();
    control_input(world, offset(pos, clockwise), clockwise, gates_only, true).max(control_input(
        world,
        offset(pos, counter),
        counter,
        gates_only,
        true,
    ))
}

/// `updateTarget` : notifie le bloc derrière la porte puis ses voisins sauf
/// la porte elle-même (Vanilla `updateNeighborsExcept(blockPos, this, FACING)`).
pub(crate) fn notify_target(pending: &mut Pending, pos: Pos, facing: Option<Dir>) {
    let Some(facing) = facing else {
        super::notify_neighbors(pending, pos);
        return;
    };
    let behind = offset(pos, facing.opposite());
    pending.push((behind, pos));
    for dir in Dir::ALL {
        if dir != facing {
            pending.push((offset(behind, dir), pos));
        }
    }
}

// ── Répéteur ─────────────────────────────────────────────────────────────────

/// `RepeaterBlock.isLocked` : une porte logique alimente un côté.
pub(crate) fn repeater_is_locked(world: &impl RedstoneWorld, pos: Pos, state: u16) -> bool {
    side_input(world, pos, state, true) > 0
}

/// `DiodeBlock.shouldPrioritize` : la porte logique **derrière** (côté sortie)
/// est une autre diode orientée différemment — Vanilla élève alors la priorité
/// du tick (EXTREMELY_HIGH pour un répéteur, HIGH pour un comparateur).
fn should_prioritize(world: &impl RedstoneWorld, pos: Pos, state: u16) -> bool {
    let Some(facing) = prop_dir(state, "facing") else {
        return false;
    };
    let behind = offset(pos, facing.opposite());
    let behind_state = world.get_state(behind);
    matches!(
        registry::kind(world.block_id(behind_state)),
        Kind::Repeater | Kind::Comparator
    ) && prop_dir(behind_state, "facing") != Some(facing.opposite())
}

/// `neighborUpdate`/`updatePowered` du répéteur.
pub(crate) fn repeater_neighbor_update(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pending: &mut Pending,
    pos: Pos,
    state: u16,
    source: Pos,
) {
    // `DiodeBlock.onPlace` : toute écriture serveur d'une porte notifie le bloc
    // de sortie **et ses voisins** (`updateNeighborsInFront`). C'est ce qui
    // réveille une poudre posée derrière le bloc fortement alimenté.
    if source == pos {
        notify_target(pending, pos, prop_dir(state, "facing"));
    }
    // `getStateForNeighborUpdate` met à jour `locked` (changement latéral).
    let locked = repeater_is_locked(world, pos, state);
    let mut state = state;
    if prop_bool(state, "locked") != Some(locked) {
        match with_bool(state, "locked", locked) {
            Some(next) => {
                set_state_notify(world, pending, pos, next);
                state = next;
            }
            None => return,
        }
    }
    let powered = prop_bool(state, "powered").unwrap_or(false);
    let has_power = gate_power(world, pos, state) > 0;
    // `DiodeBlock.setPlacedBy` : une porte posée avec une entrée active est
    // tickée à **1 tick** (priorité NORMAL) avant que `checkTickOnNeighbor`
    // n'ait pu planifier son délai normal (indépendant du verrou, comme
    // Vanilla).
    if source == pos && has_power && !ticks.is_scheduled(pos) {
        schedule_priority(world, ticks, pos, 1, TickPriority::Normal);
        return;
    }
    if locked {
        return;
    }
    if powered != has_power && !ticks.is_scheduled(pos) {
        // Vanilla `DiodeBlock.checkTickOnNeighbor` : HIGH par défaut,
        // EXTREMELY_HIGH si la porte derrière est une diode mal orientée,
        // sinon VERY_HIGH à l'extinction.
        let priority = if should_prioritize(world, pos, state) {
            TickPriority::ExtremelyHigh
        } else if powered {
            TickPriority::VeryHigh
        } else {
            TickPriority::High
        };
        schedule_priority(world, ticks, pos, repeater_delay(state), priority);
    }
}

/// `getUpdateDelayInternal` : `delay * 2` ticks (2/4/6/8).
pub(crate) fn repeater_delay(state: u16) -> u8 {
    prop_u8(state, "delay").unwrap_or(1).clamp(1, 4) * 2
}

/// `AbstractRedstoneGateBlock.scheduledTick` du répéteur.
pub(crate) fn repeater_scheduled_tick(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pending: &mut Pending,
    pos: Pos,
) {
    let state = world.get_state(pos);
    if registry::kind(world.block_id(state)) != Kind::Repeater {
        return;
    }
    if repeater_is_locked(world, pos, state) {
        return;
    }
    let powered = prop_bool(state, "powered").unwrap_or(false);
    let has_power = gate_power(world, pos, state) > 0;
    if powered && !has_power {
        if let Some(next) = with_bool(state, "powered", false) {
            set_state_notify(world, pending, pos, next);
            // `updateNeighborsInFront` : le bloc de sortie ré-émet vers ses
            // propres voisins (poudre, mécanismes).
            notify_target(pending, pos, prop_dir(state, "facing"));
        }
    } else if !powered {
        if let Some(next) = with_bool(state, "powered", true) {
            set_state_notify(world, pending, pos, next);
            notify_target(pending, pos, prop_dir(state, "facing"));
        }
        if !has_power {
            schedule_priority(
                world,
                ticks,
                pos,
                repeater_delay(state),
                TickPriority::VeryHigh,
            );
        }
    }
}

/// `RepeaterBlock.use` : cycle `delay` 1→2→3→4→1. Renvoie `false` si le
/// bloc n'est pas un répéteur.
pub(crate) fn repeater_use(
    world: &mut impl RedstoneWorld,
    pending: &mut Pending,
    pos: Pos,
) -> bool {
    let state = world.get_state(pos);
    if registry::kind(world.block_id(state)) != Kind::Repeater {
        return false;
    }
    let delay = prop_u8(state, "delay").unwrap_or(1).clamp(1, 4);
    let next_delay = if delay >= 4 { 1 } else { delay + 1 };
    if let Some(next) = super::props::with_u8(state, "delay", next_delay) {
        set_state_notify(world, pending, pos, next);
    }
    true
}

// ── Comparateur ──────────────────────────────────────────────────────────────

/// `ComparatorBlock.use` : cycle `mode` compare ↔ subtract puis
/// `refreshOutputState` (recalcule la sortie, met à jour `powered` et notifie
/// la cible). Renvoie le nouveau mode `subtract` (pour le pitch du son), ou
/// `None` si ce n'est pas un comparateur.
pub(crate) fn comparator_use(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pending: &mut Pending,
    pos: Pos,
) -> Option<bool> {
    let state = world.get_state(pos);
    if registry::kind(world.block_id(state)) != Kind::Comparator {
        return None;
    }
    let was_subtract = super::props::prop(state, "mode") == Some("subtract");
    let next_mode = if was_subtract { "compare" } else { "subtract" };
    let mut current = state;
    if let Some(next) = super::props::with_str(state, "mode", next_mode) {
        set_state_notify(world, pending, pos, next);
        current = next;
    }
    let output = comparator_output(world, pos, current);
    let previous = ticks.comparator_output(pos);
    ticks.set_comparator_output(pos, output);
    crate::world::block_entity::comparator::set_output_signal(pos, i32::from(output));
    let powered = prop_bool(current, "powered").unwrap_or(false);
    let has_power = output > 0;
    if output != previous || next_mode == "compare" {
        if powered != has_power {
            if let Some(next) = with_bool(current, "powered", has_power) {
                set_state_notify(world, pending, pos, next);
            }
        }
        notify_target(pending, pos, prop_dir(current, "facing"));
    }
    Some(next_mode == "subtract")
}

/// `ComparatorBlock.getOutputSignal` recalculé : `calculateOutputSignal`.
pub(crate) fn comparator_output(world: &impl RedstoneWorld, pos: Pos, state: u16) -> u8 {
    let input = comparator_input(world, pos, state);
    if input == 0 {
        return 0;
    }
    let side = side_input(world, pos, state, false);
    if side > input {
        return 0;
    }
    if super::props::prop(state, "mode") == Some("subtract") {
        input - side
    } else {
        input
    }
}

/// `ComparatorBlock.getPower` : signal devant, ou sortie d'un conteneur
/// devant (ou derrière un bloc plein).
fn comparator_input(world: &impl RedstoneWorld, pos: Pos, state: u16) -> u8 {
    let mut signal = gate_power(world, pos, state);
    let Some(facing) = prop_dir(state, "facing") else {
        return signal;
    };
    let front = offset(pos, facing);
    // `BlockState.hasAnalogOutputSignal` : composteur (`level`) et chaudron
    // (niveau d'eau / neige poudreuse, 3 pour la lave) sont lus directement,
    // avant l'interface de conteneur.
    if let Some(output) = block_analog_output(world, front) {
        return output;
    }
    if let Some(output) = container_output(world, front) {
        return output;
    }
    if signal < 15 && world.is_solid(world.get_state(front)) {
        let beyond = offset(front, facing);
        // `ComparatorBlock.getItemFrame` : `max` de la sortie du cadre
        // (0..8, 0 si vide) et de celle du bloc au-delà, en ignorant les
        // absents (`Integer.MIN_VALUE` Java) ; `i = j` dès qu'au moins un
        // existe.
        let frame = world.item_frame_analog_output(beyond, facing);
        let block = block_analog_output(world, beyond).or_else(|| container_output(world, beyond));
        match (frame, block) {
            (None, None) => {}
            (Some(a), Some(b)) => signal = a.max(b),
            (Some(a), None) => signal = a,
            (None, Some(b)) => signal = b,
        }
    }
    signal
}

/// Sortie analogique d'un conteneur (`ContainerSignal` fourni par l'appelant).
fn container_output(world: &impl RedstoneWorld, pos: Pos) -> Option<u8> {
    let signal = world.container_signal()?;
    signal.analog_output(pos).map(|out| out.min(15))
}

/// `getAnalogOutputSignal` des blocs sans état complexe portés ici :
/// composteur (`level` 0-8), chaudron (niveau, 3 pour la lave), rail
/// détecteur (`DetectorRailBlock.hasAnalogOutputSignal` : signal du wagonnet
/// présent, 0 sinon — y compris rail non alimenté), cadre de portail de l'End
/// (`EndPortalFrameBlock` : 15 si `eye`, 0 sinon), gâteau
/// (`CakeBlock` : `(7 - bites) * 2`, 14 pour le gâteau entier), gâteau à
/// bougie (`CandleCakeBlock` : `FULL_CAKE_SIGNAL` = 14), ancre de
/// réapparition (`RespawnAnchorBlock.getScaledChargeLevel` :
/// `floor(charge / 4 * 15)`).
fn block_analog_output(world: &impl RedstoneWorld, pos: Pos) -> Option<u8> {
    let state = world.get_state(pos);
    let block = world.block_id(state);
    let name = registry::name_of(block);
    // `BeehiveBlock.getAnalogOutputSignal` = `honey_level` (0..5).
    if matches!(name, "beehive" | "bee_nest") {
        return Some(prop_u8(state, "honey_level").unwrap_or(0).min(15));
    }
    // `EndPortalFrameBlock.getAnalogOutputSignal` : `HAS_EYE ? 15 : 0`.
    // Même règle que `world::block::portal::end_portal_frame_analog_output`.
    if name == "end_portal_frame" {
        return Some(if prop_bool(state, "eye").unwrap_or(false) {
            15
        } else {
            0
        });
    }
    // `CakeBlock.getAnalogOutputSignal` / `getOutputSignal(bites)`.
    if name == "cake" {
        let bites = prop_u8(state, "bites").unwrap_or(0).min(6);
        return Some((7 - bites) * 2);
    }
    // `CandleCakeBlock.getAnalogOutputSignal` = `CakeBlock.FULL_CAKE_SIGNAL`
    // (`getOutputSignal(0)` = 14) ; noms `candle_cake` et `<color>_candle_cake`.
    if name == "candle_cake" || name.ends_with("_candle_cake") {
        return Some(14);
    }
    // `RespawnAnchorBlock.getAnalogOutputSignal` =
    // `getScaledChargeLevel(state, 15)` = `floor(charge / 4.0F * 15.0F)`.
    if name == "respawn_anchor" {
        let charge = prop_u8(state, "charge").unwrap_or(0).min(4);
        return Some((f32::from(charge) / 4.0_f32 * 15.0_f32).floor() as u8);
    }
    // `LecternBlock.getAnalogOutputSignal` : si `has_book`, lit
    // `LecternBlockEntity.getRedstoneSignal` via l'adaptateur
    // (`RedstoneWorld::lectern_analog_output`) ; sinon 0.
    if registry::kind(block) == Kind::Lectern {
        if !prop_bool(state, "has_book").unwrap_or(false) {
            return Some(0);
        }
        return Some(world.lectern_analog_output(pos).unwrap_or(0).min(15));
    }
    match registry::kind(block) {
        Kind::Composter => Some(prop_u8(state, "level").unwrap_or(0).min(15)),
        Kind::Cauldron => Some(cauldron_analog_output(world, pos, state)),
        Kind::DetectorRail => Some(rail::detector_analog_output(world, pos).unwrap_or(0)),
        Kind::CommandBlock => Some(
            world
                .command_block_analog_output(pos)
                .unwrap_or(0)
                .min(15),
        ),
        _ => None,
    }
}

/// `LayeredCauldronBlock.getAnalogOutputSignal` = `level` ;
/// `LavaCauldronBlock` = 3 ; chaudron vide = 0.
fn cauldron_analog_output(world: &impl RedstoneWorld, _pos: Pos, state: u16) -> u8 {
    match registry::name_of(world.block_id(state)) {
        "lava_cauldron" => 3,
        "water_cauldron" | "powder_snow_cauldron" => prop_u8(state, "level").unwrap_or(0),
        _ => 0,
    }
}

/// `ComparatorBlock.updatePowered` : planifie 2 ticks si la sortie ou
/// `powered` change.
pub(crate) fn comparator_neighbor_update(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pos: Pos,
    state: u16,
    source: Pos,
) {
    if ticks.is_scheduled(pos) {
        return;
    }
    let output = comparator_output(world, pos, state);
    let powered = prop_bool(state, "powered").unwrap_or(false);
    // `DiodeBlock.setPlacedBy` : pose avec entrée active → tick à 1 (NORMAL).
    if source == pos && output > 0 {
        schedule_priority(world, ticks, pos, 1, TickPriority::Normal);
        return;
    }
    if output != ticks.comparator_output(pos) || powered != (output > 0) {
        // Vanilla `ComparatorBlock.checkTickOnNeighbor` : HIGH si une diode
        // mal orientée est derrière, sinon NORMAL (contrairement au répéteur).
        let priority = if should_prioritize(world, pos, state) {
            TickPriority::High
        } else {
            TickPriority::Normal
        };
        schedule_priority(world, ticks, pos, 2, priority);
    }
}

/// `ComparatorBlock.scheduledTick` → `update` : mémorise la sortie, met à jour
/// `powered` et notifie la cible.
pub(crate) fn comparator_scheduled_tick(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pending: &mut Pending,
    pos: Pos,
) {
    let state = world.get_state(pos);
    if registry::kind(world.block_id(state)) != Kind::Comparator {
        return;
    }
    let output = comparator_output(world, pos, state);
    let previous = ticks.comparator_output(pos);
    ticks.set_comparator_output(pos, output);
    crate::world::block_entity::comparator::set_output_signal(pos, i32::from(output));
    let powered = prop_bool(state, "powered").unwrap_or(false);
    let has_power = output > 0;
    if output != previous || super::props::prop(state, "mode") == Some("compare") {
        if powered != has_power {
            if let Some(next) = with_bool(state, "powered", has_power) {
                set_state_notify(world, pending, pos, next);
            }
        }
        notify_target(pending, pos, prop_dir(state, "facing"));
    }
}
