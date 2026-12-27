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
// Les quatre rails (`rail`, `powered_rail`, `detector_rail`, `activator_rail`)
// portent le portage complet de `BaseRailBlock`/`RailBlock`/`RailState` :
//   - `getStateForPlacement` (côté app) : axe selon la direction du joueur ;
//   - `onPlace` → `updateState(..., true)` → `RailState.place(true, …)` :
//     la forme suit les connexions voisines (droite, courbe, pente
//     ascendante), avec propagation de la forme aux rails voisins ;
//   - `neighborChanged` : suppression + butin (`dropResources`) si le support
//     manque (dessous, ou côté de la pente ascendante), sinon `updateState`
//     spécifique au type (`RailBlock.updateState` recalcule la forme d'un
//     carrefour à 3 connexions si la source est un émetteur ; rails
//     propulsé/activateur mettent à jour `powered` ; le rail détecteur ne
//     change pas de forme sur voisinage, comme la source Java) ;
//   - `isStraight` : seuls les rails simples courbent (les trois autres
//     gardent des formes droites/ascendantes).
// Écart documenté : `BaseRailBlock.updateShape` (tick d'eau du waterlogged)
// n'est pas planifié ici ; `canSupportRigidBlock` utilise la forme de
// collision réelle (`shape_update::can_support_rigid_block`).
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
    // `DetectorRailBlock.checkPressed` : `if (this.canSurvive(...))`.
    if should_be_removed(world, pos, shape_of(state)) {
        return false;
    }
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

// ── `BaseRailBlock` / `RailState` : formes et connexions ────────────────────

/// Les quatre blocs de rail (`BlockTags.RAILS` + `BaseRailBlock`).
fn is_rail_kind(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::Rail | Kind::PoweredRail | Kind::DetectorRail | Kind::ActivatorRail
    )
}

fn is_rail_state(world: &impl RedstoneWorld, state: u16) -> bool {
    is_rail_kind(registry::kind(world.block_id(state)))
}

fn kind_of_state(world: &impl RedstoneWorld, state: u16) -> Kind {
    registry::kind(world.block_id(state))
}

/// Vrai si `kind` est droit (`PoweredRailBlock`/`DetectorRailBlock`/
/// `ActivatorRailBlock` : `isStraight = true`, seul `RailBlock` courbe).
fn is_straight_kind(kind: Kind) -> bool {
    matches!(kind, Kind::PoweredRail | Kind::DetectorRail | Kind::ActivatorRail)
}

fn north_of(pos: Pos) -> Pos {
    (pos.0, pos.1, pos.2 - 1)
}
fn south_of(pos: Pos) -> Pos {
    (pos.0, pos.1, pos.2 + 1)
}
fn west_of(pos: Pos) -> Pos {
    (pos.0 - 1, pos.1, pos.2)
}
fn east_of(pos: Pos) -> Pos {
    (pos.0 + 1, pos.1, pos.2)
}
fn above(pos: Pos) -> Pos {
    (pos.0, pos.1 + 1, pos.2)
}

/// `RailState` : connexions et forme d'un rail.
#[derive(Clone, Debug)]
struct RailState {
    pos: Pos,
    state: u16,
    is_straight: bool,
    connections: Vec<Pos>,
}

impl RailState {
    fn new(world: &impl RedstoneWorld, pos: Pos, state: u16) -> Self {
        let is_straight = is_straight_kind(kind_of_state(world, state));
        let shape = shape_of(state);
        let mut rs = Self {
            pos,
            state,
            is_straight,
            connections: Vec::new(),
        };
        rs.update_connections(shape);
        rs
    }

    /// `RailState.updateConnections`.
    fn update_connections(&mut self, shape: &str) {
        self.connections.clear();
        match shape {
            "north_south" => {
                self.connections.push(north_of(self.pos));
                self.connections.push(south_of(self.pos));
            }
            "east_west" => {
                self.connections.push(west_of(self.pos));
                self.connections.push(east_of(self.pos));
            }
            "ascending_east" => {
                self.connections.push(west_of(self.pos));
                self.connections.push(above(east_of(self.pos)));
            }
            "ascending_west" => {
                self.connections.push(above(west_of(self.pos)));
                self.connections.push(east_of(self.pos));
            }
            "ascending_north" => {
                self.connections.push(above(north_of(self.pos)));
                self.connections.push(south_of(self.pos));
            }
            "ascending_south" => {
                self.connections.push(north_of(self.pos));
                self.connections.push(above(south_of(self.pos)));
            }
            "south_east" => {
                self.connections.push(east_of(self.pos));
                self.connections.push(south_of(self.pos));
            }
            "south_west" => {
                self.connections.push(west_of(self.pos));
                self.connections.push(south_of(self.pos));
            }
            "north_west" => {
                self.connections.push(west_of(self.pos));
                self.connections.push(north_of(self.pos));
            }
            "north_east" => {
                self.connections.push(east_of(self.pos));
                self.connections.push(north_of(self.pos));
            }
            _ => {}
        }
    }

    fn has_connection(&self, pos: Pos) -> bool {
        self.connections
            .iter()
            .any(|c| c.0 == pos.0 && c.2 == pos.2)
    }

    /// `RailState.connectsTo(other)`.
    fn connects_to(&self, other: &RailState) -> bool {
        self.has_connection(other.pos)
    }

    /// `RailState.canConnectTo(other)`.
    fn can_connect_to(&self, other: &RailState) -> bool {
        self.connects_to(other) || self.connections.len() != 2
    }

    /// `RailState.hasRail`.
    fn has_rail(world: &impl RedstoneWorld, pos: Pos) -> bool {
        is_rail_state(world, world.get_state(pos))
            || is_rail_state(world, world.get_state(above(pos)))
            || is_rail_state(world, world.get_state((pos.0, pos.1 - 1, pos.2)))
    }

    /// `RailState.getRail` : rail à `pos`, sinon au-dessus, sinon en dessous.
    fn get_rail(world: &impl RedstoneWorld, pos: Pos) -> Option<RailState> {
        let state = world.get_state(pos);
        if is_rail_state(world, state) {
            return Some(RailState::new(world, pos, state));
        }
        let up = above(pos);
        let state = world.get_state(up);
        if is_rail_state(world, state) {
            return Some(RailState::new(world, up, state));
        }
        let down = (pos.0, pos.1 - 1, pos.2);
        let state = world.get_state(down);
        if is_rail_state(world, state) {
            return Some(RailState::new(world, down, state));
        }
        None
    }

    /// `RailState.removeSoftConnections`.
    fn remove_soft_connections(&mut self, world: &impl RedstoneWorld) {
        let mut i = 0;
        while i < self.connections.len() {
            let conn = self.connections[i];
            match Self::get_rail(world, conn) {
                Some(other) if other.connects_to(self) => {
                    self.connections[i] = other.pos;
                    i += 1;
                }
                _ => {
                    self.connections.remove(i);
                }
            }
        }
    }

    /// `RailState.hasNeighborRail`.
    fn has_neighbor_rail(world: &impl RedstoneWorld, pos: Pos, this: &RailState) -> bool {
        match Self::get_rail(world, pos) {
            None => false,
            Some(mut other) => {
                other.remove_soft_connections(world);
                other.can_connect_to(this)
            }
        }
    }

    /// `RailState.countPotentialConnections`.
    fn count_potential_connections(&self, world: &impl RedstoneWorld) -> i32 {
        let mut i = 0;
        for p in [
            north_of(self.pos),
            south_of(self.pos),
            west_of(self.pos),
            east_of(self.pos),
        ] {
            if Self::has_rail(world, p) {
                i += 1;
            }
        }
        i
    }

    /// `RailState.connectTo(other)` : ajoute `other` aux connexions et recalcule
    /// la forme en conséquence.
    fn connect_to(
        &mut self,
        world: &mut impl RedstoneWorld,
        pending: &mut Pending,
        other_pos: Pos,
    ) {
        self.connections.push(other_pos);
        let n = north_of(self.pos);
        let s = south_of(self.pos);
        let w = west_of(self.pos);
        let e = east_of(self.pos);
        let flag = self.has_connection(n);
        let flag1 = self.has_connection(s);
        let flag2 = self.has_connection(w);
        let flag3 = self.has_connection(e);
        let mut railshape: Option<&'static str> = None;
        if flag || flag1 {
            railshape = Some("north_south");
        }
        if flag2 || flag3 {
            railshape = Some("east_west");
        }
        if !self.is_straight {
            if flag1 && flag3 && !flag && !flag2 {
                railshape = Some("south_east");
            }
            if flag1 && flag2 && !flag && !flag3 {
                railshape = Some("south_west");
            }
            if flag && flag2 && !flag1 && !flag3 {
                railshape = Some("north_west");
            }
            if flag && flag3 && !flag1 && !flag2 {
                railshape = Some("north_east");
            }
        }
        if railshape == Some("north_south") {
            if is_rail_state(world, world.get_state(above(n))) {
                railshape = Some("ascending_north");
            }
            if is_rail_state(world, world.get_state(above(s))) {
                railshape = Some("ascending_south");
            }
        }
        if railshape == Some("east_west") {
            if is_rail_state(world, world.get_state(above(e))) {
                railshape = Some("ascending_east");
            }
            if is_rail_state(world, world.get_state(above(w))) {
                railshape = Some("ascending_west");
            }
        }
        let shape = railshape.unwrap_or("north_south");
        if let Some(next) = super::props::with_str(self.state, "shape", shape) {
            self.state = next;
        }
        self.update_connections(shape);
        set_state_notify(world, pending, self.pos, self.state);
    }

    /// `RailState.place` : recalcule la forme d'après les voisins, l'écrit si
    /// besoin (ou si `force`) et propage aux rails connectés.
    fn place(
        &mut self,
        world: &mut impl RedstoneWorld,
        pending: &mut Pending,
        powered: bool,
        force: bool,
        initial_shape: &'static str,
    ) {
        let n = north_of(self.pos);
        let s = south_of(self.pos);
        let w = west_of(self.pos);
        let e = east_of(self.pos);
        let flag = Self::has_neighbor_rail(world, n, self);
        let flag1 = Self::has_neighbor_rail(world, s, self);
        let flag2 = Self::has_neighbor_rail(world, w, self);
        let flag3 = Self::has_neighbor_rail(world, e, self);
        let mut railshape: Option<&'static str> = None;
        let flag4 = flag || flag1;
        let flag5 = flag2 || flag3;
        if flag4 && !flag5 {
            railshape = Some("north_south");
        }
        if flag5 && !flag4 {
            railshape = Some("east_west");
        }
        let flag6 = flag1 && flag3;
        let flag7 = flag1 && flag2;
        let flag8 = flag && flag3;
        let flag9 = flag && flag2;
        if !self.is_straight {
            if flag6 && !flag && !flag2 {
                railshape = Some("south_east");
            }
            if flag7 && !flag && !flag3 {
                railshape = Some("south_west");
            }
            if flag9 && !flag1 && !flag3 {
                railshape = Some("north_west");
            }
            if flag8 && !flag1 && !flag2 {
                railshape = Some("north_east");
            }
        }
        if railshape.is_none() {
            if flag4 && flag5 {
                railshape = Some(initial_shape);
            } else if flag4 {
                railshape = Some("north_south");
            } else if flag5 {
                railshape = Some("east_west");
            }
            if !self.is_straight {
                if powered {
                    if flag6 {
                        railshape = Some("south_east");
                    }
                    if flag7 {
                        railshape = Some("south_west");
                    }
                    if flag8 {
                        railshape = Some("north_east");
                    }
                    if flag9 {
                        railshape = Some("north_west");
                    }
                } else {
                    if flag9 {
                        railshape = Some("north_west");
                    }
                    if flag8 {
                        railshape = Some("north_east");
                    }
                    if flag7 {
                        railshape = Some("south_west");
                    }
                    if flag6 {
                        railshape = Some("south_east");
                    }
                }
            }
        }
        if railshape == Some("north_south") {
            if is_rail_state(world, world.get_state(above(n))) {
                railshape = Some("ascending_north");
            }
            if is_rail_state(world, world.get_state(above(s))) {
                railshape = Some("ascending_south");
            }
        }
        if railshape == Some("east_west") {
            if is_rail_state(world, world.get_state(above(e))) {
                railshape = Some("ascending_east");
            }
            if is_rail_state(world, world.get_state(above(w))) {
                railshape = Some("ascending_west");
            }
        }
        let shape = railshape.unwrap_or(initial_shape);
        self.update_connections(shape);
        if let Some(next) = super::props::with_str(self.state, "shape", shape) {
            self.state = next;
        }
        if force || world.get_state(self.pos) != self.state {
            set_state_notify(world, pending, self.pos, self.state);
            let conns = self.connections.clone();
            for conn in conns {
                if let Some(mut other) = Self::get_rail(world, conn) {
                    other.remove_soft_connections(world);
                    if other.can_connect_to(self) {
                        other.connect_to(world, pending, self.pos);
                    }
                }
            }
        }
    }
}

/// `BaseRailBlock.updateDir` : `(new RailState).place(hasNeighborSignal,
/// movedByPiston, shape).getState()`.
fn update_dir(
    world: &mut impl RedstoneWorld,
    pending: &mut Pending,
    pos: Pos,
    state: u16,
    force: bool,
) -> u16 {
    let initial = shape_of(state);
    let powered = is_receiving_power(world, pos);
    let mut rs = RailState::new(world, pos, state);
    rs.place(world, pending, powered, force, initial);
    rs.state
}

/// `BaseRailBlock.shouldBeRemoved`.
fn should_be_removed(world: &impl RedstoneWorld, pos: Pos, shape: &str) -> bool {
    let below = (pos.0, pos.1 - 1, pos.2);
    if !world.supports_rail(below) {
        return true;
    }
    match shape {
        "ascending_east" => !world.supports_rail(east_of(pos)),
        "ascending_west" => !world.supports_rail(west_of(pos)),
        "ascending_north" => !world.supports_rail(north_of(pos)),
        "ascending_south" => !world.supports_rail(south_of(pos)),
        _ => false,
    }
}

/// `BaseRailBlock.onPlace`/`neighborChanged` pour les quatre rails.
///
/// `source` vaut `pos` (ou `None`) quand le bloc vient d'être posé/édité
/// (`onPlace` Vanilla) ; sinon c'est la position du voisin dont le changement a
/// déclenché `neighborChanged`.
pub(crate) fn rail_neighbor_update(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pending: &mut Pending,
    pos: Pos,
    state: u16,
    source: Option<Pos>,
) {
    let kind = kind_of_state(world, state);
    if !is_rail_kind(kind) {
        return;
    }
    let on_place = match source {
        None => true,
        Some(src) => src == pos,
    };
    if on_place {
        // `BaseRailBlock.onPlace` → `updateState(state, level, pos, true)` :
        // `updateDir` puis, si le rail est droit, `neighborChanged` sur lui-même.
        let updated = update_dir(world, pending, pos, state, true);
        let current = {
            let s = world.get_state(pos);
            if is_rail_state(world, s) {
                s
            } else {
                updated
            }
        };
        if is_straight_kind(kind) {
            if should_be_removed(world, pos, shape_of(current)) {
                world.drop_block_resources(pos, current);
                set_state_notify(world, pending, pos, 0);
                return;
            }
            match kind {
                Kind::PoweredRail | Kind::ActivatorRail => {
                    powered_neighbor_update(world, pending, pos, current)
                }
                Kind::DetectorRail => {
                    // `DetectorRailBlock.onPlace` : `updateState` puis
                    // `checkPressed`.
                    check_pressed(world, ticks, pending, pos, current);
                }
                _ => {}
            }
        }
        return;
    }

    // `BaseRailBlock.neighborChanged`.
    if should_be_removed(world, pos, shape_of(state)) {
        world.drop_block_resources(pos, state);
        set_state_notify(world, pending, pos, 0);
        return;
    }
    match kind {
        Kind::Rail => {
            // `RailBlock.updateState(state, level, pos, block)` : recalcule la
            // forme d'un carrefour à 3 connexions si la source est un émetteur.
            let src = source.unwrap_or(pos);
            let src_state = world.get_state(src);
            if registry::emits(kind_of_state(world, src_state)) {
                let rs = RailState::new(world, pos, state);
                if rs.count_potential_connections(world) == 3 {
                    let _ = update_dir(world, pending, pos, state, false);
                }
            }
        }
        Kind::PoweredRail | Kind::ActivatorRail => {
            powered_neighbor_update(world, pending, pos, state)
        }
        Kind::DetectorRail => {}
        _ => {}
    }
}
