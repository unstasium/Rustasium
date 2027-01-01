// redstone/wire.rs - Poudre de redstone (`RedStoneWireBlock` 1.20.1).
//
// Règles portées :
//   - **Puissance** (`update`/`getReceivedRedstonePower`) : la poudre reçoit le
//     max entre (a) les sources non-poudre (`received_power` avec
//     `give = false` : torche, répéteur, bloc alimenté…) et (b) la puissance
//     des poudres voisines **moins 1** (voisinage direct horizontal, ou une
//     marche au-dessus/en dessous : `j - 1`). Une source directe donne 15 ;
//     la puissance décroît de 1 par bloc et ne remonte jamais (les poudres
//     n'émettent pas pendant leur propre calcul → pas de boucle).
//   - **Forme/connexions** (`getPlacementState`/`getRenderConnectionType`) :
//     une poudre se connecte à une autre poudre, aux portes logiques alignées,
//     à l'observateur qui la regarde, et à tout bloc `emitsRedstonePower`
//     (torche, levier, bouton, plaque, bloc de redstone). Les « stubs » de
//     Vanilla ajoutent `side` sur l'axe opposé quand un axe est vide : une
//     poudre isolée (ou en ligne) alimente ainsi les mécanismes de l'autre axe
//     (c'est ce qui permet poudre → piston sans connexion visuelle).
//   - **Émission** (`getWeakRedstonePower`) : vers le bas toujours, vers le
//     haut jamais, horizontalement seulement vers un côté connecté.
//
// `RedStoneWireBlock.canSurvive`/`canSurviveOn` : la poudre exige un support
// de face supérieure rigide sous elle (ou un `hopper`) ; la perte de support
// est détectée par le noyau (`check_can_survive` : butin + retrait + voisinage).
// Simplification documentée : l'émission lit la forme **mémorisée** (maintenue
// à jour par `shape`) au lieu de recalculer `getPlacementState` à chaque
// requête.
use super::dir::offset;
use super::power::received_power;
use super::props::{prop_u8, with_str, with_u8};
use super::registry::{self, Kind};
use super::{set_state_notify_around, Dir, Pending, Pos, RedstoneWorld};

/// Connexion d'une poudre à un côté (`WireConnection`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Conn {
    None,
    Side,
    Up,
}

impl Conn {
    fn as_str(self) -> &'static str {
        match self {
            Conn::None => "none",
            Conn::Side => "side",
            Conn::Up => "up",
        }
    }
}

/// `getStateForNeighborUpdate` + `update` : recalcule la forme et la puissance.
pub(crate) fn neighbor_update(
    world: &mut impl RedstoneWorld,
    pending: &mut Pending,
    pos: Pos,
    state: u16,
) {
    // Un seul `get_state` du bloc au-dessus pour `shape` et `target_power`.
    let above_solid = world.is_solid(world.get_state(offset(pos, Dir::Up)));
    let shaped = shape(world, pos, state, above_solid);
    let target = target_power(world, pos, above_solid);
    let mut next = shaped;
    if prop_u8(next, "power") != Some(target) {
        match with_u8(next, "power", target) {
            Some(s) => next = s,
            None => return,
        }
    }
    if next != state {
        set_state_notify_around(world, pending, pos, next);
    }
}

/// Recalcule les quatre connexions (+ stubs) en conservant la puissance.
///
/// Vanilla pose la poudre avec l'état `dotState` (connexions `side` sur les
/// quatre côtés), donc une poudre sans voisin connecté garde des stubs : on
/// applique **toujours** les stubs quand un axe est vide (l'état `none` pur
/// n'existe que dans des cas limites de chargement, non modélisés).
pub(crate) fn shape(
    world: &impl RedstoneWorld,
    pos: Pos,
    state: u16,
    above_open: bool,
) -> u16 {
    let mut out = state;
    for dir in Dir::HORIZONTAL {
        let conn = render_connection(world, pos, dir, above_open);
        match with_str(out, dir.name(), conn.as_str()) {
            Some(s) => out = s,
            None => return state,
        }
    }
    // « Stubs » Vanilla : si un axe est entièrement déconnecté, l'autre axe
    // reçoit des connexions `side` (poudre en point/ligne qui alimente les
    // mécanismes adjacents).
    let north = connected(out, Dir::North);
    let south = connected(out, Dir::South);
    let east = connected(out, Dir::East);
    let west = connected(out, Dir::West);
    let ns_empty = !north && !south;
    let ew_empty = !east && !west;
    if ns_empty {
        if !east {
            out = set_conn(out, Dir::East, Conn::Side);
        }
        if !west {
            out = set_conn(out, Dir::West, Conn::Side);
        }
    }
    if ew_empty {
        if !north {
            out = set_conn(out, Dir::North, Conn::Side);
        }
        if !south {
            out = set_conn(out, Dir::South, Conn::Side);
        }
    }
    out
}

/// Puissance cible de la poudre (`getReceivedRedstonePower` + décroissance).
/// `above_solid` est l'état `is_solid` du bloc au-dessus, déjà lu par
/// l'appelant (`shape` le réutilise).
pub(crate) fn target_power(world: &impl RedstoneWorld, pos: Pos, above_solid: bool) -> u8 {
    // Les poudres n'émettent pas pendant ce calcul (pas de boucle).
    let direct = received_power(world, pos, false);
    let mut neighbor = 0u8;
    if direct < 15 {
        for dir in Dir::HORIZONTAL {
            let np = offset(pos, dir);
            let ns = world.get_state(np);
            neighbor = neighbor.max(wire_power_of_state(world, ns));
            if world.is_solid(ns) {
                // Voisin plein : une poudre posée dessus compte (marche).
                if !above_solid {
                    neighbor = neighbor.max(wire_power(world, offset(np, Dir::Up)));
                }
            } else {
                // Voisin traversable : une poudre en dessous compte.
                neighbor = neighbor.max(wire_power(world, offset(np, Dir::Down)));
            }
        }
    }
    direct.max(neighbor.saturating_sub(1))
}

/// `getRenderConnectionType` : connexion d'un côté (none/side/up).
/// `above_open` = `!is_solid(état au-dessus)`, calculé une fois par `shape`.
fn render_connection(world: &impl RedstoneWorld, pos: Pos, dir: Dir, above_open: bool) -> Conn {
    let np = offset(pos, dir);
    let ns = world.get_state(np);
    if above_open {
        let can_run = registry::is_trapdoor(world.block_id(ns)) || can_run_on_top(world, ns);
        if can_run && connects_to(world, world.get_state(offset(np, Dir::Up)), None) {
            // `isSideSolidFullSquare` : approximation = cube plein.
            return if world.is_solid(ns) {
                Conn::Up
            } else {
                Conn::Side
            };
        }
    }
    if connects_to(world, ns, Some(dir))
        || (!world.is_solid(ns) && connects_to(world, world.get_state(offset(np, Dir::Down)), None))
    {
        Conn::Side
    } else {
        Conn::None
    }
}

/// `RedStoneWireBlock.connectsTo` : le bloc attire-t-il une connexion ?
fn connects_to(world: &impl RedstoneWorld, state: u16, dir: Option<Dir>) -> bool {
    match registry::kind(world.block_id(state)) {
        Kind::Wire => true,
        Kind::Repeater => dir.is_some_and(|d| {
            super::props::prop_dir(state, "facing")
                .is_some_and(|facing| facing == d || facing == d.opposite())
        }),
        Kind::Observer => dir.is_some_and(|d| super::props::prop_dir(state, "facing") == Some(d)),
        kind if registry::emits(kind) => dir.is_some(),
        _ => false,
    }
}

/// `canRunOnTop` : cube plein ou hopper.
fn can_run_on_top(world: &impl RedstoneWorld, state: u16) -> bool {
    world.is_solid(state) || world.block_id(state) == registry::hopper()
}

/// Puissance portée par une poudre (`0` si ce n'est pas une poudre), à partir
/// de l'état déjà lu.
fn wire_power_of_state(world: &impl RedstoneWorld, state: u16) -> u8 {
    if registry::kind(world.block_id(state)) == Kind::Wire {
        prop_u8(state, "power").unwrap_or(0)
    } else {
        0
    }
}

/// Variante qui lit l'état d'un voisin (marches au-dessus/en dessous).
fn wire_power(world: &impl RedstoneWorld, pos: Pos) -> u8 {
    wire_power_of_state(world, world.get_state(pos))
}

fn connected(state: u16, dir: Dir) -> bool {
    matches!(
        super::props::prop(state, dir.name()),
        Some("side") | Some("up")
    )
}

fn set_conn(state: u16, dir: Dir, conn: Conn) -> u16 {
    with_str(state, dir.name(), conn.as_str()).unwrap_or(state)
}
