// redstone/target.rs - Bloc cible (`TargetBlock`, 1.20.1).
//
// Un projectile qui touche la cible produit une puissance **analogique** selon
// la distance du point d'impact au centre de la face touchée :
// ```text
// d3 = max(|frac(x)-0.5|, |frac(y)-0.5|) selon l'axe de la face
// power = max(1, ceil(15 * clamp((0.5 - d3) / 0.5, 0, 1)))
// ```
// Centre = 15, bord = 1 (jamais 0 sur un impact). L'état `power` redescend à 0
// après **20 ticks** pour une flèche (`AbstractArrow`) et **8 ticks** pour les
// autres projectiles (`TargetBlock.updateRedstoneOutput`). Un impact pendant
// qu'un tick de décroissance est déjà planifié ne modifie pas la puissance
// (Vanilla : `hasScheduledTick` → pas de nouveau `setOutputPower`).
//
// Le moteur ne tick pas encore les projectiles dans le module redstone :
// l'appelant branche son `onHitBlock` sur [`on_projectile_hit`] (ou
// [`target_hit_power`] pour la formule pure). Aucun état de block entity n'est
// nécessaire.
use super::props::{prop_u8, with_u8};
use super::registry::{self, Kind};
use super::{set_state_notify, Dir, Pending, Pos, RedstoneTicks, RedstoneWorld};

/// Nombre de ticks avant retombée à 0 : flèche (Vanilla `ACTIVATION_TICKS_ARROWS`).
pub const TARGET_TICKS_ARROW: u8 = 20;
/// Nombre de ticks avant retombée à 0 : autre projectile.
pub const TARGET_TICKS_OTHER: u8 = 8;

/// Impact de projectile sur une cible : face touchée + coordonnées locales
/// (0.0..1.0 dans le bloc, comme `BlockHitResult.getLocation()` moins la
/// position du bloc).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct TargetHit {
    pub face: Dir,
    pub local: (f32, f32, f32),
}

impl TargetHit {
    pub fn new(face: Dir, local: (f32, f32, f32)) -> Self {
        Self { face, local }
    }

    /// Impact au centre de `face` (puissance 15).
    pub fn centered(face: Dir) -> Self {
        Self {
            face,
            local: (0.5, 0.5, 0.5),
        }
    }
}

/// `TargetBlock.getRedstoneStrength` (partie pure).
pub fn target_hit_power(face: Dir, local: (f32, f32, f32)) -> u8 {
    let frac = |v: f32| v - v.floor();
    let d0 = (frac(local.0) - 0.5).abs();
    let d1 = (frac(local.1) - 0.5).abs();
    let d2 = (frac(local.2) - 0.5).abs();
    let d3 = match face {
        Dir::Down | Dir::Up => d0.max(d2),
        Dir::North | Dir::South => d0.max(d1),
        Dir::West | Dir::East => d1.max(d2),
    };
    let strength = (15.0 * ((0.5 - d3) / 0.5).clamp(0.0, 1.0)).ceil() as u8;
    strength.max(1)
}

/// `TargetBlock.updateRedstoneOutput` : écrit `power` (si aucun tick de
/// décroissance en attente) puis planifie la retombée. Renvoie la puissance
/// calculée (0 si `pos` n'est pas une cible).
pub fn on_projectile_hit(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pos: Pos,
    hit: TargetHit,
    arrow: bool,
) -> u8 {
    if !super::ready() {
        return 0;
    }
    let state = world.get_state(pos);
    if registry::kind(world.block_id(state)) != Kind::Target {
        return 0;
    }
    let power = target_hit_power(hit.face, hit.local);
    if !ticks.is_scheduled(pos) {
        let mut pending = Pending::new();
        if let Some(next) = with_u8(state, "power", power) {
            set_state_notify(world, &mut pending, pos, next);
        }
        super::schedule(
            world,
            ticks,
            pos,
            if arrow {
                TARGET_TICKS_ARROW
            } else {
                TARGET_TICKS_OTHER
            },
        );
        super::flush(world, ticks, &mut pending);
    }
    power
}

/// `TargetBlock.onPlace` : une cible **posée** avec `power > 0` sans tick de
/// décroissance en attente retombe immédiatement à 0 (Vanilla flag 18).
///
/// C'est un comportement de **pose** (`onPlace`), pas de voisinage : un
/// changement de bloc adjacent ne doit pas remettre la puissance à 0.
pub(crate) fn neighbor_update(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pending: &mut Pending,
    pos: Pos,
    state: u16,
    source: Pos,
) {
    if registry::kind(world.block_id(state)) != Kind::Target {
        return;
    }
    if source != pos {
        return;
    }
    if prop_u8(state, "power").unwrap_or(0) > 0 && !ticks.is_scheduled(pos) {
        if let Some(next) = with_u8(state, "power", 0) {
            set_state_notify(world, pending, pos, next);
        }
    }
}

/// `TargetBlock.tick` : retombe à 0.
pub(crate) fn scheduled_tick(world: &mut impl RedstoneWorld, pending: &mut Pending, pos: Pos) {
    let state = world.get_state(pos);
    if registry::kind(world.block_id(state)) != Kind::Target {
        return;
    }
    if prop_u8(state, "power").unwrap_or(0) != 0 {
        if let Some(next) = with_u8(state, "power", 0) {
            set_state_notify(world, pending, pos, next);
        }
    }
}
