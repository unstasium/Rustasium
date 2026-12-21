// redstone/daylight.rs - Détecteur de lumière du jour
// (`DaylightDetectorBlock`, 1.20.1).
//
// Formule Vanilla (`updateSignalStrength`) :
// ```text
// i = skyLight(pos) - skyDarken
// si inverted : i = 15 - i
// sinon si i > 0 :
//     f = sunAngle
//     f1 = (f < PI) ? 0 : 2*PI
//     f += (f1 - f) * 0.2
//     i = round(i * cos(f))
// i = clamp(i, 0, 15)
// ```
// En mode normal, `sunAngle = 0` (zénith) donne 15 et `sunAngle = PI`
// (minuit) donne -15 → 0. En mode inversé, la valeur brute
// `skyLight - skyDarken` est inversée **avant** l'application du cosinus
// (comportement Vanilla) : un ciel à 0 donne 15.
//
// Le bloc est re-évalué toutes les 20 ticks (équivalent du block entity
// ticker) et à chaque changement de voisinage (pose/bascule), puis à chaque
// tick planifié. `cycle_inverted` reproduit le clic (bascule `inverted` +
// recalcul immédiat).
use super::props::{prop_bool, prop_u8, with_bool, with_u8};
use super::registry::{self, Kind};
use super::{set_state_notify, Pending, Pos, RedstoneTicks, RedstoneWorld};
use std::f32::consts::PI;

/// Intervalle de rafraîchissement du détecteur (`getGameTime() % 20 == 0`).
pub const DAYLIGHT_TICK_RATE: u8 = 20;

/// `DaylightDetectorBlock.updateSignalStrength` (partie pure).
///
/// `sky_light` et `sky_darken` sont des entiers 0-15 / 0-11 ; `sun_angle` est
/// l'angle du soleil en radians (`Level.getSunAngle`).
pub fn daylight_power(sky_light: u8, sky_darken: u8, sun_angle: f32, inverted: bool) -> u8 {
    let mut level = i32::from(sky_light.min(15)) - i32::from(sky_darken.min(15));
    if inverted {
        level = 15 - level;
    } else if level > 0 {
        let mut angle = sun_angle;
        let target = if angle < PI { 0.0 } else { PI * 2.0 };
        angle += (target - angle) * 0.2;
        level = (level as f32 * angle.cos()).round() as i32;
    }
    level.clamp(0, 15) as u8
}

/// `DimensionType.timeOfDay(day_time)` puis `Level.getSunAngle` : angle du
/// soleil en radians pour un `day_time` mondial (0 = matin, 6000 = midi).
pub fn sun_angle_from_day_time(day_time: u64) -> f32 {
    let day = (day_time % 24_000) as f64;
    let frac = (day / 24_000.0 - 0.25).rem_euclid(1.0);
    let shaped = 0.5 - (frac * std::f64::consts::PI).cos() / 2.0;
    let time_of_day = (frac * 2.0 + shaped) / 3.0;
    (time_of_day as f32) * 2.0 * PI
}

/// Recalcule la puissance du détecteur à `pos` et écrit l'état si nécessaire.
/// Renvoie la nouvelle puissance (0-15).
pub(crate) fn update(
    world: &mut impl RedstoneWorld,
    pending: &mut Pending,
    pos: Pos,
    state: u16,
) -> u8 {
    let inverted = prop_bool(state, "inverted").unwrap_or(false);
    let power = daylight_power(
        world.sky_light(pos),
        world.sky_darken(),
        world.sun_angle(),
        inverted,
    );
    if prop_u8(state, "power") != Some(power) {
        if let Some(next) = with_u8(state, "power", power) {
            set_state_notify(world, pending, pos, next);
        }
    }
    power
}

/// `neighborChanged`/pose : recalcul immédiat et entretien du tick de 20.
pub(crate) fn neighbor_update(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pending: &mut Pending,
    pos: Pos,
    state: u16,
) {
    if registry::kind(world.block_id(state)) != Kind::DaylightDetector {
        return;
    }
    update(world, pending, pos, state);
    if !ticks.is_scheduled(pos) {
        super::schedule(world, ticks, pos, DAYLIGHT_TICK_RATE);
    }
}

/// `DaylightDetectorBlock.tickEntity` : recalcul puis re-planification à 20.
pub(crate) fn scheduled_tick(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pending: &mut Pending,
    pos: Pos,
) {
    let state = world.get_state(pos);
    if registry::kind(world.block_id(state)) != Kind::DaylightDetector {
        return;
    }
    update(world, pending, pos, state);
    super::schedule(world, ticks, pos, DAYLIGHT_TICK_RATE);
}

/// Bascule `inverted` et recalcule (`DaylightDetectorBlock.use`). `false` si
/// ce n'est pas un détecteur.
pub fn cycle_inverted(world: &mut impl RedstoneWorld, ticks: &mut RedstoneTicks, pos: Pos) -> bool {
    if !super::ready() {
        return false;
    }
    let state = world.get_state(pos);
    if registry::kind(world.block_id(state)) != Kind::DaylightDetector {
        return false;
    }
    let inverted = prop_bool(state, "inverted").unwrap_or(false);
    let Some(next) = with_bool(state, "inverted", !inverted) else {
        return false;
    };
    let mut pending = Pending::new();
    super::set_state_notify(world, &mut pending, pos, next);
    update(world, &mut pending, pos, next);
    super::flush(world, ticks, &mut pending);
    true
}

/// Force un recalcul immédiat (utile quand l'appelant vient de changer
/// l'heure/météo). Renvoie la puissance.
pub fn update_daylight(world: &mut impl RedstoneWorld, ticks: &mut RedstoneTicks, pos: Pos) -> u8 {
    if !super::ready() {
        return 0;
    }
    let state = world.get_state(pos);
    if registry::kind(world.block_id(state)) != Kind::DaylightDetector {
        return 0;
    }
    let mut pending = Pending::new();
    let power = update(world, &mut pending, pos, state);
    super::flush(world, ticks, &mut pending);
    power
}
