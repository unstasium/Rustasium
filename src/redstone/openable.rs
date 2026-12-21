// redstone/openable.rs - Blocs ouvrables : portes, trappes et portillons
// (`DoorBlock`, `TrapDoorBlock`, `FenceGateBlock`, 1.20.1).
//
// Règles portées :
//   - **Porte** (`DoorBlock.neighborChanged`) : `signal = hasNeighborSignal(pos)
//     || hasNeighborSignal(moitié opposée)` ; si `powered` change, `open` suit
//     le signal (`open = powered = signal`). La paire haut/bas est synchronisée
//     (Vanilla propage par `updateShape` ; le moteur n'a pas de shape update,
//     on écrit les deux moitiés).
//   - **Trappe** (`TrapDoorBlock.neighborChanged`) : `open = powered = signal`.
//   - **Portillon** (`FenceGateBlock.neighborChanged`) : idem ; `in_wall` est
//     recalculé depuis les murs perpendiculaires (`updateShape`).
//   - Les portes/trappes en **fer** réagissent au signal mais refusent
//     l'ouverture à la main (`BlockSetType.canOpenByHand == false`).
//   - À la main, une porte/trappe bois bascule `open` sans toucher `powered`
//     (Vanilla `use` : `cycle(OPEN)`) ; un portillon bascule de même `open`.
//     C'est [`use_openable`] (l'app garde son interaction actuelle ; le helper
//     est prêt à être branché).
use super::power::is_receiving_power;
use super::props::{prop, prop_bool, prop_dir, with_bool};
use super::registry::{self, Kind};
use super::{set_state_notify, Dir, Pending, Pos, RedstoneTicks, RedstoneWorld};

/// Vrai si `state` est une porte (`Kind::Door`).
fn door_half(state: u16) -> Option<(&'static str, Dir)> {
    match prop(state, "half") {
        Some("upper") => Some(("upper", Dir::Down)),
        Some("lower") => Some(("lower", Dir::Up)),
        _ => None,
    }
}

/// État de la moitié opposée d'une porte, si elle est bien la même porte.
fn door_pair(world: &impl RedstoneWorld, pos: Pos, state: u16) -> Option<(Pos, u16)> {
    let (_, up) = door_half(state)?;
    let pair_pos = super::dir::offset(pos, up);
    let pair_state = world.get_state(pair_pos);
    if world.block_id(pair_state) == world.block_id(state) {
        Some((pair_pos, pair_state))
    } else {
        None
    }
}

/// `DoorBlock` : applique `powered`/`open` aux deux moitiés. Renvoie l'état de
/// la moitié courante après écriture (pour les appels suivants).
fn set_door(
    world: &mut impl RedstoneWorld,
    pending: &mut Pending,
    pos: Pos,
    state: u16,
    signal: bool,
) -> u16 {
    let mut current = state;
    // Vanilla n'agit que si `powered` change : une bascule à la main (open
    // inversé, powered inchangé) survit aux notifications de voisinage.
    if prop_bool(state, "powered") != Some(signal) {
        let Some(next) = with_bool(
            with_bool(state, "powered", signal).unwrap_or(state),
            "open",
            signal,
        ) else {
            return state;
        };
        if set_state_notify(world, pending, pos, next) {
            current = next;
        }
    }
    if let Some((pair_pos, pair_state)) = door_pair(world, pos, current) {
        if prop_bool(pair_state, "powered") != Some(signal) {
            if let Some(next) = with_bool(
                with_bool(pair_state, "powered", signal).unwrap_or(pair_state),
                "open",
                signal,
            ) {
                set_state_notify(world, pending, pair_pos, next);
            }
        }
    }
    current
}

/// `TrapDoorBlock` / `FenceGateBlock` : `open = powered = signal`.
fn set_simple_open(
    world: &mut impl RedstoneWorld,
    pending: &mut Pending,
    pos: Pos,
    state: u16,
    signal: bool,
) {
    // Même règle que la porte : seule une variation de `powered` force
    // `open` (une bascule main avec `powered` inchangé est conservée).
    if prop_bool(state, "powered") == Some(signal) {
        return;
    }
    let Some(with_power) = with_bool(state, "powered", signal) else {
        return;
    };
    if let Some(next) = with_bool(with_power, "open", signal) {
        set_state_notify(world, pending, pos, next);
    }
}

/// Vrai si le nom est un mur (`BlockTags.WALLS`, approximation par suffixe).
fn is_wall(world: &impl RedstoneWorld, pos: Pos) -> bool {
    registry::name_of(world.block_id(world.get_state(pos))).ends_with("_wall")
}

/// `FenceGateBlock.updateShape` : `in_wall` si un mur est sur l'axe
/// perpendiculaire (`facing` nord/sud → murs est/ouest).
fn gate_in_wall(world: &impl RedstoneWorld, pos: Pos, state: u16) -> Option<bool> {
    let facing = prop_dir(state, "facing")?;
    let (a, b) = if matches!(facing, super::Dir::North | super::Dir::South) {
        (super::Dir::West, super::Dir::East)
    } else {
        (super::Dir::North, super::Dir::South)
    };
    Some(is_wall(world, super::dir::offset(pos, a)) || is_wall(world, super::dir::offset(pos, b)))
}

/// `neighborChanged` d'une porte/trappe/portillon.
pub(crate) fn neighbor_update(
    world: &mut impl RedstoneWorld,
    _ticks: &mut RedstoneTicks,
    pending: &mut Pending,
    pos: Pos,
    state: u16,
) {
    match registry::kind(world.block_id(state)) {
        Kind::Door => {
            let signal = is_receiving_power(world, pos)
                || door_pair(world, pos, state)
                    .is_some_and(|(pair, _)| is_receiving_power(world, pair));
            set_door(world, pending, pos, state, signal);
        }
        Kind::Trapdoor => {
            let signal = is_receiving_power(world, pos);
            set_simple_open(world, pending, pos, state, signal);
        }
        Kind::FenceGate => {
            let mut state = state;
            if let Some(in_wall) = gate_in_wall(world, pos, state) {
                if prop_bool(state, "in_wall") != Some(in_wall) {
                    if let Some(next) = with_bool(state, "in_wall", in_wall) {
                        set_state_notify(world, pending, pos, next);
                        state = next;
                    }
                }
            }
            let signal = is_receiving_power(world, pos);
            set_simple_open(world, pending, pos, state, signal);
        }
        _ => {}
    }
}

/// Interaction à la main (`use`) : bascule `open` sans modifier `powered`.
///
/// Renvoie `false` pour les portes/trappes en fer (aucune interaction) ou si
/// le bloc n'est pas ouvrable. Pour une porte, les deux moitiés basculent.
pub(crate) fn hand_use(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pos: Pos,
) -> bool {
    let state = world.get_state(pos);
    let block = world.block_id(state);
    let kind = registry::kind(block);
    if !matches!(kind, Kind::Door | Kind::Trapdoor | Kind::FenceGate)
        || registry::is_iron_openable(block)
    {
        return false;
    }
    let open = prop_bool(state, "open").unwrap_or(false);
    let mut pending = Pending::new();
    match kind {
        Kind::Door => {
            if let Some(next) = with_bool(state, "open", !open) {
                set_state_notify(world, &mut pending, pos, next);
            }
            if let Some((pair_pos, pair_state)) = door_pair(world, pos, state) {
                if let Some(next) = with_bool(pair_state, "open", !open) {
                    set_state_notify(world, &mut pending, pair_pos, next);
                }
            }
        }
        _ => {
            if let Some(next) = with_bool(state, "open", !open) {
                set_state_notify(world, &mut pending, pos, next);
            }
        }
    }
    super::flush(world, ticks, &mut pending);
    true
}

/// Recalcule une porte/trappe/portillon après un tick planifié : sans entité
/// ni impulsion propre, il suffit de relire le signal (les ticks ne sont pas
/// utilisés par ces blocs en Vanilla, mais l'entrée garde l'API homogène).
#[allow(dead_code)]
pub(crate) fn scheduled_tick(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pending: &mut Pending,
    pos: Pos,
) {
    let state = world.get_state(pos);
    neighbor_update(world, ticks, pending, pos, state);
}
