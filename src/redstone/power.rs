// redstone/power.rs - Requêtes de puissance (cœur Vanilla `SignalGetter`).
//
// Porté de `net.minecraft.world.level.SignalGetter` / `RedstoneView` (1.20.1) :
//   - `weak_power`      = `BlockState.getSignal` (signal faible) ;
//   - `strong_power`    = `BlockState.getDirectSignal` (signal fort) ;
//   - `emitted_power`   = `SignalGetter.getSignal` : signal faible du bloc,
//     plus, s'il est **conducteur** (cube plein), la puissance forte qu'il
//     reçoit (`getDirectSignalTo`) — c'est le « bloc alimenté qui alimente » ;
//   - `received_power`  = `getBestNeighborSignal` : max des signaux reçus.
//
// Convention : `dir` va **du récepteur vers l'émetteur** (comme Vanilla) :
// l'émetteur à `pos` émet vers `pos + dir.getOpposite()`.
//
// `give` = `RedStoneWireBlock.wiresGivePower` : faux pendant le calcul de la
// poudre (`wire::target_power`) pour que les poudres ne s'alimentent pas en
// boucle (elles ne comptent que via le voisinage direct, décroissance -1).
//
// Garde de profondeur : la sortie analogique d'un comparateur est recalculée à
// la volée (pas de BlockEntity, cf. `gate.rs`) ; une chaîne/ boucle de
// comparateurs est bornée par `MAX_DEPTH` (au-delà : 0, documenté).
use std::cell::Cell;

use super::dir::offset;
use super::gate;
use super::props::{self, prop_bool, prop_dir, prop_u8};
use super::registry::{self, Kind};
use super::{Dir, Pos, RedstoneWorld};

/// Profondeur maximale des requêtes de puissance récursives.
const MAX_DEPTH: u16 = 256;

thread_local! {
    static DEPTH: Cell<u16> = const { Cell::new(0) };
}

/// Garde RAII de profondeur (thread-local : les tests parallèles sont isolés).
struct DepthGuard;

impl DepthGuard {
    fn enter() -> Option<DepthGuard> {
        DEPTH.with(|d| {
            let v = d.get();
            if v >= MAX_DEPTH {
                None
            } else {
                d.set(v + 1);
                Some(DepthGuard)
            }
        })
    }
}

impl Drop for DepthGuard {
    fn drop(&mut self) {
        DEPTH.with(|d| d.set(d.get().saturating_sub(1)));
    }
}

/// `BlockState.getSignal` : signal **faible** émis par le bloc à `pos` vers
/// `dir` (dir = récepteur → émetteur).
pub(crate) fn weak_power(world: &impl RedstoneWorld, pos: Pos, dir: Dir, give: bool) -> u8 {
    let state = world.get_state(pos);
    weak_power_of_state(world, pos, state, dir, give)
}

/// Variante interne de [`weak_power`] quand l'état du bloc est déjà lu
/// (`emitted_power`, `strong_power`) : évite un `get_state` (verrou de chunk +
/// hachage) redondant par voisin.
fn weak_power_of_state(
    world: &impl RedstoneWorld,
    pos: Pos,
    state: u16,
    dir: Dir,
    give: bool,
) -> u8 {
    let _guard = match DepthGuard::enter() {
        Some(g) => g,
        None => return 0,
    };
    match registry::kind(world.block_id(state)) {
        Kind::Wire => {
            if !give || dir == Dir::Down {
                return 0;
            }
            let power = prop_u8(state, "power").unwrap_or(0);
            if power == 0 {
                return 0;
            }
            // Vers le bas (dir == Up : récepteur sous la poudre) toujours ;
            // horizontalement seulement si la poudre pointe vers le récepteur.
            if dir == Dir::Up || wire_connects(state, dir.opposite()) {
                power
            } else {
                0
            }
        }
        Kind::Torch => {
            if prop_bool(state, "lit").unwrap_or(true) && dir != Dir::Up {
                15
            } else {
                0
            }
        }
        Kind::WallTorch => {
            // `RedstoneWallTorchBlock.getSignal` : tout sauf la direction de
            // requête `facing` (récepteur = bloc d'accroche) — y compris vers
            // le bas, contrairement à la torche au sol.
            let facing = prop_dir(state, "facing");
            if prop_bool(state, "lit").unwrap_or(true) && facing != Some(dir) {
                15
            } else {
                0
            }
        }
        Kind::Repeater => gate_weak(state, dir),
        Kind::Comparator => {
            if prop_bool(state, "powered").unwrap_or(false)
                && prop_dir(state, "facing") == Some(dir)
            {
                gate::comparator_output(world, pos, state)
            } else {
                0
            }
        }
        Kind::Lever | Kind::Button => {
            if prop_bool(state, "powered").unwrap_or(false) {
                15
            } else {
                0
            }
        }
        Kind::Plate => plate_output(state),
        Kind::Observer => {
            if prop_bool(state, "powered").unwrap_or(false)
                && prop_dir(state, "facing") == Some(dir)
            {
                15
            } else {
                0
            }
        }
        Kind::RedstoneBlock => 15,
        Kind::DaylightDetector | Kind::Target => prop_u8(state, "power").unwrap_or(0),
        Kind::DetectorRail => {
            if prop_bool(state, "powered").unwrap_or(false) {
                15
            } else {
                0
            }
        }
        Kind::Jukebox => {
            // `JukeboxBlock.getSignal` : 15 seulement si `isRecordPlaying()`
            // (le disque peut rester dans le bloc une fois le morceau fini).
            if world.jukebox_playing(pos) {
                15
            } else {
                0
            }
        }
        // `SculkSensorBlock.getSignal` : puissance de l'état (0..15), dans
        // toutes les directions. `CalibratedSculkSensorBlock.getSignal`
        // renvoie 0 vers `facing` (`direction != FACING ? super : 0`).
        Kind::SculkSensor => {
            let power = prop_u8(state, "power").unwrap_or(0);
            if registry::is_calibrated_sculk_sensor(world.block_id(state))
                && prop_dir(state, "facing") == Some(dir)
            {
                0
            } else {
                power
            }
        }
        Kind::LightningRod => {
            if prop_bool(state, "powered").unwrap_or(false) {
                15
            } else {
                0
            }
        }
        // `TripWireHookBlock.getSignal` : 15 faible dans toutes les directions.
        Kind::TripwireHook => {
            if prop_bool(state, "powered").unwrap_or(false) {
                15
            } else {
                0
            }
        }
        // `LecternBlock.getSignal` : 15 faible partout pendant l'impulsion
        // `powered` (changement de page, 2 ticks).
        Kind::Lectern => {
            if prop_bool(state, "powered").unwrap_or(false) {
                15
            } else {
                0
            }
        }
        _ => 0,
    }
}

/// Porte logique : émet 15 vers son côté de sortie (`-facing`).
fn gate_weak(state: u16, dir: Dir) -> u8 {
    if prop_bool(state, "powered").unwrap_or(false) && prop_dir(state, "facing") == Some(dir) {
        15
    } else {
        0
    }
}

/// `BlockState.getDirectSignal` : signal **fort**.
///
/// La poudre et les portes logiques délèguent au faible ; la torche ne
/// traverse que vers le haut (récepteur au-dessus ⇒ `dir == Down`) ; le
/// levier/bouton alimentent fort le bloc qui les porte (`getDirection`) ; la
/// plaque le bloc du dessous.
pub(crate) fn strong_power(world: &impl RedstoneWorld, pos: Pos, dir: Dir, give: bool) -> u8 {
    let state = world.get_state(pos);
    strong_power_of_state(world, pos, state, dir, give)
}

/// Variante interne de [`strong_power`] avec état déjà lu.
fn strong_power_of_state(
    world: &impl RedstoneWorld,
    pos: Pos,
    state: u16,
    dir: Dir,
    give: bool,
) -> u8 {
    let _guard = match DepthGuard::enter() {
        Some(g) => g,
        None => return 0,
    };
    match registry::kind(world.block_id(state)) {
        Kind::Wire | Kind::Repeater | Kind::Comparator | Kind::Observer => {
            weak_power_of_state(world, pos, state, dir, give)
        }
        Kind::Torch | Kind::WallTorch => {
            if dir == Dir::Down {
                weak_power_of_state(world, pos, state, dir, give)
            } else {
                0
            }
        }
        Kind::Lever | Kind::Button => {
            if prop_bool(state, "powered").unwrap_or(false)
                && wall_mounted_direction(state) == Some(dir)
            {
                15
            } else {
                0
            }
        }
        Kind::Plate => {
            if dir == Dir::Up {
                plate_output(state)
            } else {
                0
            }
        }
        Kind::DetectorRail => {
            if prop_bool(state, "powered").unwrap_or(false) && dir == Dir::Up {
                15
            } else {
                0
            }
        }
        Kind::LightningRod => {
            if prop_bool(state, "powered").unwrap_or(false)
                && prop_dir(state, "facing") == Some(dir)
            {
                15
            } else {
                0
            }
        }
        // `TripWireHookBlock.getDirectSignal` : fort vers `facing` seulement.
        Kind::TripwireHook => {
            if prop_bool(state, "powered").unwrap_or(false)
                && prop_dir(state, "facing") == Some(dir)
            {
                15
            } else {
                0
            }
        }
        // `SculkSensorBlock.getDirectSignal` : `direction == UP ? getSignal : 0`
        // (récepteur sous le capteur ⇒ `dir == Up`, fort vers le bas).
        Kind::SculkSensor => {
            if dir == Dir::Up {
                weak_power_of_state(world, pos, state, dir, give)
            } else {
                0
            }
        }
        // `LecternBlock.getDirectSignal` : 15 fort vers le bas seulement
        // (`direction == Direction.UP`, récepteur sous le bureau ⇒
        // `dir == Up`) pendant l'impulsion `powered`.
        Kind::Lectern => {
            if prop_bool(state, "powered").unwrap_or(false) && dir == Dir::Up {
                15
            } else {
                0
            }
        }
        _ => 0,
    }
}

/// `SignalGetter.getSignal` : signal faible du bloc à `pos`, plus la puissance
/// forte reçue si le bloc est conducteur (cube plein opaque).
pub(crate) fn emitted_power(world: &impl RedstoneWorld, pos: Pos, dir: Dir, give: bool) -> u8 {
    let state = world.get_state(pos);
    let weak = weak_power_of_state(world, pos, state, dir, give);
    if world.is_solid(state) {
        weak.max(received_strong(world, pos, give))
    } else {
        weak
    }
}

/// `SignalGetter.getDirectSignalTo` : max des signaux forts reçus.
pub(crate) fn received_strong(world: &impl RedstoneWorld, pos: Pos, give: bool) -> u8 {
    let mut best = 0;
    for d in Dir::ALL {
        best = best.max(strong_power(world, offset(pos, d), d, give));
    }
    best
}

/// `SignalGetter.getBestNeighborSignal` : puissance reçue (0-15).
pub(crate) fn received_power(world: &impl RedstoneWorld, pos: Pos, give: bool) -> u8 {
    let mut best = 0;
    for d in Dir::ALL {
        let signal = emitted_power(world, offset(pos, d), d, give);
        if signal >= 15 {
            return 15;
        }
        best = best.max(signal);
    }
    best
}

/// `SignalGetter.hasNeighborSignal`.
pub(crate) fn is_receiving_power(world: &impl RedstoneWorld, pos: Pos) -> bool {
    received_power(world, pos, true) > 0
}

/// `SignalGetter.getControlInputSignal` : entrée de **côté** d'une porte
/// logique (`gates_only` = répéteur : seulement répéteur/comparateur ; sinon
/// bloc de redstone = 15, poudre = `power`, sinon signal fort des sources).
pub(crate) fn control_input(
    world: &impl RedstoneWorld,
    pos: Pos,
    dir: Dir,
    gates_only: bool,
    give: bool,
) -> u8 {
    let state = world.get_state(pos);
    let kind = registry::kind(world.block_id(state));
    if gates_only {
        if matches!(kind, Kind::Repeater | Kind::Comparator) {
            strong_power_of_state(world, pos, state, dir, give)
        } else {
            0
        }
    } else if kind == Kind::RedstoneBlock {
        15
    } else if kind == Kind::Wire {
        prop_u8(state, "power").unwrap_or(0)
    } else if registry::emits(kind) {
        strong_power_of_state(world, pos, state, dir, give)
    } else {
        0
    }
}

/// Sortie d'une plaque de pression : `power` (pondérées) ou `powered` (15).
pub(crate) fn plate_output(state: u16) -> u8 {
    if let Some(power) = prop_u8(state, "power") {
        power
    } else if prop_bool(state, "powered").unwrap_or(false) {
        15
    } else {
        0
    }
}

/// Vrai si la poudre pointe vers le côté `side` (propriété `side` = side/up).
fn wire_connects(state: u16, side: Dir) -> bool {
    matches!(props::prop(state, side.name()), Some("side") | Some("up"))
}

/// `WallMountedBlock.getDirection` : bloc alimenté fort par levier/bouton.
pub(crate) fn wall_mounted_direction(state: u16) -> Option<Dir> {
    match props::prop(state, "face") {
        Some("floor") => Some(Dir::Up),
        Some("ceiling") => Some(Dir::Down),
        Some("wall") => prop_dir(state, "facing"),
        _ => prop_dir(state, "facing"),
    }
}
