// world/world_border.rs — Bordure du monde (`WorldBorder` 1.20.1).
//
// Port fidèle de `net.minecraft.world.level.border.WorldBorder` :
//   · centre (`centerX`/`centerZ`) et taille (`size`) avec deux extents
//     interchangeables, `StaticBorderExtent` et `MovingBorderExtent` ;
//   · interpolation `lerpSizeBetween` / `getSize` au temps **mural**
//     (`Util.getMillis`, ms) — les méthodes reçoivent l'instant courant pour
//     rester déterministes en test ;
//   · bornes `getMinX/getMaxX/getMinZ/getMaxZ` clampées par
//     `absoluteMaxSize` (29999984) ;
//   · `isWithinBounds`, `clampToBounds`, `getDistanceToBorder` ;
//   · buffer de dégâts (`damageSafeZone`), dégâts par bloc
//     (`damagePerBlock`), avertissements (`warningBlocks`/`warningTime`) ;
//   · `Settings.read/write` : clés `BorderCenterX`, `BorderCenterZ`,
//     `BorderSize`, `BorderSizeLerpTime`, `BorderSizeLerpTarget`,
//     `BorderSafeZone`, `BorderDamagePerBlock`, `BorderWarningBlocks`,
//     `BorderWarningTime` de `level.dat` (`PrimaryLevelData`/`LevelData`).
//
// Collision (`getCollisionShape`, utilisée par `Entity.collideBoundingBox`) :
// le moteur n'a pas de `VoxelShape` ; la forme Vanilla
//   `Shapes.join(Shapes.INFINITY,
//                Shapes.box(floor(minX), −∞, floor(minZ),
//                           ceil(maxX),  +∞, ceil(maxZ)), ONLY_FIRST)`
// est l'espace **hors** de la boîte alignée sur les blocs (`BorderCollision`).
// La physique confine l'AABB dans cette boîte : murs infinis en Y aux quatre
// plans `floor(minX)`, `ceil(maxX)`, `floor(minZ)`, `ceil(maxZ)`, avec
// l'epsilon de `Shapes.EPSILON` (1e-7).
//
// Dégâts (`LivingEntity.baseTick`, branche joueur) :
//   `d0 = getDistanceToBorder(entity) + getDamageSafeZone()`
//   si `d0 < 0` et `damagePerBlock > 0` :
//   `hurt(outsideBorder, max(1, floor(-d0 * damagePerBlock)))`.
// `outsideBorder` (`DamageTypes.OUTSIDE_BORDER`) porte
// `BYPASSES_ARMOR` et une exhaustion nulle.

use serde::{Deserialize, Serialize};

/// `WorldBorder.MAX_SIZE` : `(double)5.999997E7F` (float arrondi par Java).
pub const MAX_SIZE: f64 = 5.999997e7f32 as f64;
/// `WorldBorder.MAX_CENTER_COORDINATE`.
pub const MAX_CENTER_COORDINATE: f64 = 2.9999984e7;
/// `WorldBorder.absoluteMaxSize` par défaut.
pub const ABSOLUTE_MAX_SIZE: i32 = 29_999_984;

/// Instant mural en millisecondes (`Util.getMillis`).
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// `BorderStatus` (couleur du rendu `WorldBorderRenderer`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BorderStatus {
    Growing,
    Shrinking,
    Stationary,
}

impl BorderStatus {
    /// `BorderStatus.getColor()` : `0x40FF80`, `0xFF3030`, `0x20A0FF`.
    pub fn color(self) -> u32 {
        match self {
            BorderStatus::Growing => 4_259_712,
            BorderStatus::Shrinking => 16_724_016,
            BorderStatus::Stationary => 2_138_367,
        }
    }
}

/// `WorldBorder.BorderExtent` : statique ou interpolé.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Extent {
    Static {
        size: f64,
    },
    Moving {
        from: f64,
        to: f64,
        /// `Util.getMillis()` au moment de `lerpSizeBetween`.
        lerp_begin: u64,
        /// `lerpBegin + durée`.
        lerp_end: u64,
    },
}

impl Extent {
    /// `BorderExtent.getSize` (instant mural).
    fn size(&self, now: u64) -> f64 {
        match *self {
            Extent::Static { size } => size,
            Extent::Moving {
                from,
                to,
                lerp_begin,
                lerp_end,
            } => {
                let duration = lerp_end.saturating_sub(lerp_begin) as f64;
                if duration <= 0.0 {
                    return to;
                }
                let d0 = now.saturating_sub(lerp_begin) as f64 / duration;
                if d0 < 1.0 {
                    // `Mth.lerp(d0, from, to)`.
                    from + (to - from) * d0
                } else {
                    to
                }
            }
        }
    }

    fn lerp_remaining_time(&self, now: u64) -> u64 {
        match *self {
            Extent::Static { .. } => 0,
            Extent::Moving { lerp_end, .. } => lerp_end.saturating_sub(now),
        }
    }

    fn lerp_target(&self) -> f64 {
        match *self {
            Extent::Static { size } => size,
            Extent::Moving { to, .. } => to,
        }
    }

    /// `BorderExtent.getLerpSpeed` : `abs(from − to) / (lerpEnd − lerpBegin)`.
    fn lerp_speed(&self) -> f64 {
        match *self {
            Extent::Static { .. } => 0.0,
            Extent::Moving {
                from,
                to,
                lerp_begin,
                lerp_end,
            } => {
                let span = lerp_end.saturating_sub(lerp_begin);
                if span == 0 {
                    0.0
                } else {
                    (from - to).abs() / span as f64
                }
            }
        }
    }

    fn status(&self) -> BorderStatus {
        match *self {
            Extent::Static { .. } => BorderStatus::Stationary,
            Extent::Moving { from, to, .. } => {
                if to < from {
                    BorderStatus::Shrinking
                } else {
                    BorderStatus::Growing
                }
            }
        }
    }
}

/// `WorldBorder.Settings` : valeurs persistées de `level.dat`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorldBorderSettings {
    pub center_x: f64,
    pub center_z: f64,
    pub damage_per_block: f64,
    pub safe_zone: f64,
    pub warning_blocks: i32,
    pub warning_time: i32,
    pub size: f64,
    /// Durée restante de l'interpolation (ms) ; 0 = taille fixe.
    pub size_lerp_time: u64,
    pub size_lerp_target: f64,
}

impl Default for WorldBorderSettings {
    /// `WorldBorder.DEFAULT_SETTINGS` (vanilla 1.20.1).
    fn default() -> Self {
        Self {
            center_x: 0.0,
            center_z: 0.0,
            damage_per_block: 0.2,
            safe_zone: 5.0,
            warning_blocks: 5,
            warning_time: 15,
            size: MAX_SIZE,
            size_lerp_time: 0,
            size_lerp_target: 0.0,
        }
    }
}

impl WorldBorderSettings {
    /// `Settings.read(DynamicLike, defaults)` : chaque clé absente garde la
    /// valeur par défaut ; le centre est borné à ±`MAX_CENTER_COORDINATE`.
    pub fn with_nbt<F>(mut self, get: F) -> Self
    where
        F: Fn(&str) -> Option<f64>,
    {
        if let Some(v) = get("BorderCenterX") {
            self.center_x = v.clamp(-MAX_CENTER_COORDINATE, MAX_CENTER_COORDINATE);
        }
        if let Some(v) = get("BorderCenterZ") {
            self.center_z = v.clamp(-MAX_CENTER_COORDINATE, MAX_CENTER_COORDINATE);
        }
        if let Some(v) = get("BorderSize") {
            self.size = v;
        }
        if let Some(v) = get("BorderSizeLerpTime") {
            self.size_lerp_time = v.max(0.0) as u64;
        }
        if let Some(v) = get("BorderSizeLerpTarget") {
            self.size_lerp_target = v;
        }
        if let Some(v) = get("BorderSafeZone") {
            self.safe_zone = v;
        }
        if let Some(v) = get("BorderDamagePerBlock") {
            self.damage_per_block = v;
        }
        if let Some(v) = get("BorderWarningBlocks") {
            self.warning_blocks = v as i32;
        }
        if let Some(v) = get("BorderWarningTime") {
            self.warning_time = v as i32;
        }
        self
    }

    /// `Settings.write(CompoundTag)` : couples clé/valeur écrits dans
    /// `level.dat` (`BorderWarningBlocks`/`BorderWarningTime` y sont des
    /// doubles, comme Vanilla).
    pub fn nbt_entries(&self) -> Vec<(&'static str, f64)> {
        vec![
            ("BorderCenterX", self.center_x),
            ("BorderCenterZ", self.center_z),
            ("BorderSize", self.size),
            ("BorderSizeLerpTime", self.size_lerp_time as f64),
            ("BorderSafeZone", self.safe_zone),
            ("BorderDamagePerBlock", self.damage_per_block),
            ("BorderSizeLerpTarget", self.size_lerp_target),
            ("BorderWarningBlocks", self.warning_blocks as f64),
            ("BorderWarningTime", self.warning_time as f64),
        ]
    }
}

/// `WorldBorder.getCollisionShape()` : équivalent sans `VoxelShape`.
///
/// La forme Vanilla est le complément de la boîte
/// `[floor(minX), ceil(maxX)] × [floor(minZ), ceil(maxZ)]`, infinie en Y.
/// Une AABB à l'intérieur de cette boîte ne touche donc aucun mur ; les
/// quatre plans ci-dessous sont les faces intérieures des murs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BorderCollision {
    /// `floor(getMinX())` : face intérieure du mur ouest.
    pub min_x: f64,
    /// `ceil(getMaxX())` : face intérieure du mur est.
    pub max_x: f64,
    /// `floor(getMinZ())` : face intérieure du mur nord.
    pub min_z: f64,
    /// `ceil(getMaxZ())` : face intérieure du mur sud.
    pub max_z: f64,
}

/// Bordure du monde (`WorldBorder`).
#[derive(Clone, Debug, PartialEq)]
pub struct WorldBorder {
    damage_per_block: f64,
    damage_safe_zone: f64,
    warning_time: i32,
    warning_blocks: i32,
    center_x: f64,
    center_z: f64,
    absolute_max_size: i32,
    extent: Extent,
}

impl Default for WorldBorder {
    fn default() -> Self {
        Self::new()
    }
}

impl WorldBorder {
    /// `new WorldBorder()` : `StaticBorderExtent(MAX_SIZE)`, réglages défaut.
    pub fn new() -> Self {
        let s = WorldBorderSettings::default();
        Self {
            damage_per_block: s.damage_per_block,
            damage_safe_zone: s.safe_zone,
            warning_time: s.warning_time,
            warning_blocks: s.warning_blocks,
            center_x: s.center_x,
            center_z: s.center_z,
            absolute_max_size: ABSOLUTE_MAX_SIZE,
            extent: Extent::Static { size: s.size },
        }
    }

    // ── Réglages ────────────────────────────────────────────────────────────

    pub fn center_x(&self) -> f64 {
        self.center_x
    }

    pub fn center_z(&self) -> f64 {
        self.center_z
    }

    /// `setCenter` : le centre est appliqué immédiatement (les bornes sont
    /// calculées à la demande, comme `StaticBorderExtent.updateBox`).
    pub fn set_center(&mut self, x: f64, z: f64) {
        self.center_x = x;
        self.center_z = z;
    }

    pub fn damage_per_block(&self) -> f64 {
        self.damage_per_block
    }

    pub fn set_damage_per_block(&mut self, value: f64) {
        self.damage_per_block = value;
    }

    pub fn damage_safe_zone(&self) -> f64 {
        self.damage_safe_zone
    }

    pub fn set_damage_safe_zone(&mut self, value: f64) {
        self.damage_safe_zone = value;
    }

    pub fn warning_time(&self) -> i32 {
        self.warning_time
    }

    pub fn set_warning_time(&mut self, value: i32) {
        self.warning_time = value;
    }

    pub fn warning_blocks(&self) -> i32 {
        self.warning_blocks
    }

    pub fn set_warning_blocks(&mut self, value: i32) {
        self.warning_blocks = value;
    }

    pub fn absolute_max_size(&self) -> i32 {
        self.absolute_max_size
    }

    /// `setAbsoluteMaxSize` (`ServerLevel` : `getAbsoluteMaxWorldSize`).
    pub fn set_absolute_max_size(&mut self, value: i32) {
        self.absolute_max_size = value;
    }

    /// `createSettings`.
    pub fn settings(&self, now: u64) -> WorldBorderSettings {
        WorldBorderSettings {
            center_x: self.center_x,
            center_z: self.center_z,
            damage_per_block: self.damage_per_block,
            safe_zone: self.damage_safe_zone,
            warning_blocks: self.warning_blocks,
            warning_time: self.warning_time,
            size: self.size(now),
            size_lerp_time: self.lerp_remaining_time(now),
            size_lerp_target: self.lerp_target(),
        }
    }

    /// `applySettings` : centre, dégâts, avertissements puis taille (immédiate
    /// ou interpolée si `sizeLerpTime > 0`).
    pub fn apply_settings(&mut self, s: &WorldBorderSettings, now: u64) {
        self.set_center(s.center_x, s.center_z);
        self.set_damage_per_block(s.damage_per_block);
        self.set_damage_safe_zone(s.safe_zone);
        self.set_warning_blocks(s.warning_blocks);
        self.set_warning_time(s.warning_time);
        if s.size_lerp_time > 0 {
            self.lerp_size_between(s.size, s.size_lerp_target, s.size_lerp_time, now);
        } else {
            self.set_size(s.size);
        }
    }

    // ── Taille / interpolation ──────────────────────────────────────────────

    /// `getSize()` à l'instant `now`.
    pub fn size(&self, now: u64) -> f64 {
        self.extent.size(now)
    }

    /// `getLerpRemainingTime()`.
    pub fn lerp_remaining_time(&self, now: u64) -> u64 {
        self.extent.lerp_remaining_time(now)
    }

    /// `getLerpTarget()`.
    pub fn lerp_target(&self) -> f64 {
        self.extent.lerp_target()
    }

    /// `getLerpSpeed()`.
    pub fn lerp_speed(&self) -> f64 {
        self.extent.lerp_speed()
    }

    /// `getStatus()`.
    pub fn status(&self) -> BorderStatus {
        self.extent.status()
    }

    /// `setSize` (`StaticBorderExtent`).
    pub fn set_size(&mut self, size: f64) {
        self.extent = Extent::Static { size };
    }

    /// `lerpSizeBetween(from, to, durationMs)` : l'instant de départ est
    /// `now` (équivalent `Util.getMillis()` dans `MovingBorderExtent`).
    pub fn lerp_size_between(&mut self, from: f64, to: f64, duration_ms: u64, now: u64) {
        self.extent = if from == to {
            Extent::Static { size: to }
        } else {
            Extent::Moving {
                from,
                to,
                lerp_begin: now,
                lerp_end: now.saturating_add(duration_ms),
            }
        };
    }

    /// `tick()` : termine l'interpolation arrivée à échéance.
    /// Retourne vrai si l'extent a été remplacé par une taille statique.
    pub fn tick(&mut self, now: u64) -> bool {
        if let Extent::Moving { to, .. } = self.extent {
            if self.extent.lerp_remaining_time(now) == 0 {
                self.extent = Extent::Static { size: to };
                return true;
            }
        }
        false
    }

    // ── Bornes ──────────────────────────────────────────────────────────────

    fn clamp_coord(&self, v: f64) -> f64 {
        v.clamp(-self.absolute_max_size as f64, self.absolute_max_size as f64)
    }

    /// `getMinX()`.
    pub fn min_x(&self, now: u64) -> f64 {
        self.clamp_coord(self.center_x - self.size(now) / 2.0)
    }

    /// `getMaxX()`.
    pub fn max_x(&self, now: u64) -> f64 {
        self.clamp_coord(self.center_x + self.size(now) / 2.0)
    }

    /// `getMinZ()`.
    pub fn min_z(&self, now: u64) -> f64 {
        self.clamp_coord(self.center_z - self.size(now) / 2.0)
    }

    /// `getMaxZ()`.
    pub fn max_z(&self, now: u64) -> f64 {
        self.clamp_coord(self.center_z + self.size(now) / 2.0)
    }

    /// `isWithinBounds(BlockPos)` : la cellule `[x, x+1) × [z, z+1)` doit
    /// intersecter l'intérieur de la bordure.
    pub fn is_within_bounds_block(&self, x: i32, z: i32, now: u64) -> bool {
        (x + 1) as f64 > self.min_x(now)
            && (x as f64) < self.max_x(now)
            && (z + 1) as f64 > self.min_z(now)
            && (z as f64) < self.max_z(now)
    }

    /// `isWithinBounds(double x, double z)`.
    pub fn is_within_bounds(&self, x: f64, z: f64, now: u64) -> bool {
        x > self.min_x(now) && x < self.max_x(now) && z > self.min_z(now) && z < self.max_z(now)
    }

    /// `isWithinBounds(double x, double z, double margin)`.
    pub fn is_within_bounds_margin(&self, x: f64, z: f64, margin: f64, now: u64) -> bool {
        x > self.min_x(now) - margin
            && x < self.max_x(now) + margin
            && z > self.min_z(now) - margin
            && z < self.max_z(now) + margin
    }

    /// `isWithinBounds(AABB)` : intersection stricte sur X/Z.
    pub fn is_within_bounds_aabb(
        &self,
        min_x: f64,
        min_z: f64,
        max_x: f64,
        max_z: f64,
        now: u64,
    ) -> bool {
        max_x > self.min_x(now)
            && min_x < self.max_x(now)
            && max_z > self.min_z(now)
            && min_z < self.max_z(now)
    }

    /// `getCollisionShape()` : plans de collision alignés sur les blocs
    /// (`floor`/`ceil` de la boîte, comme `Shapes.box` dans Vanilla).
    pub fn collision_bounds(&self, now: u64) -> BorderCollision {
        BorderCollision {
            min_x: self.min_x(now).floor(),
            max_x: self.max_x(now).ceil(),
            min_z: self.min_z(now).floor(),
            max_z: self.max_z(now).ceil(),
        }
    }

    /// `clampToBounds(x, z)` : `(x, z)` ramenés dans `[minX, maxX] ×
    /// `[minZ, maxZ]`.
    pub fn clamp_to_bounds(&self, x: f64, z: f64, now: u64) -> (f64, f64) {
        (
            x.clamp(self.min_x(now), self.max_x(now)),
            z.clamp(self.min_z(now), self.max_z(now)),
        )
    }

    /// `getDistanceToBorder(x, z)` : distance signée au bord le plus proche
    /// (négative hors de la bordure).
    pub fn distance_to_border(&self, x: f64, z: f64, now: u64) -> f64 {
        let d0 = z - self.min_z(now);
        let d1 = self.max_z(now) - z;
        let d2 = x - self.min_x(now);
        let d3 = self.max_x(now) - x;
        d3.min(d2).min(d0).min(d1)
    }

    /// Dégâts hors bordure pour une entité en `(x, z)`
    /// (`LivingEntity.baseTick`, branche joueur) : `None` si dans le buffer
    /// ou si `damagePerBlock <= 0`.
    pub fn outside_border_damage(&self, x: f64, z: f64, now: u64) -> Option<f32> {
        border_damage(
            self.distance_to_border(x, z, now),
            self.damage_safe_zone,
            self.damage_per_block,
        )
    }
}

/// Formule Vanilla des dégâts de bordure :
/// `d0 = distance + safeZone` ; si `d0 < 0` et `damagePerBlock > 0`,
/// `max(1, floor(-d0 * damagePerBlock))`.
pub fn border_damage(
    distance_to_border: f64,
    damage_safe_zone: f64,
    damage_per_block: f64,
) -> Option<f32> {
    let d0 = distance_to_border + damage_safe_zone;
    if d0 < 0.0 && damage_per_block > 0.0 {
        Some(((-d0 * damage_per_block).floor()).max(1.0) as f32)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn border(size: f64) -> WorldBorder {
        let mut b = WorldBorder::new();
        b.set_size(size);
        b
    }

    #[test]
    fn defauts_vanilla() {
        let b = WorldBorder::new();
        let now = 1_000;
        assert_eq!(b.center_x(), 0.0);
        assert_eq!(b.center_z(), 0.0);
        assert_eq!(b.size(now), MAX_SIZE);
        assert_eq!(b.damage_per_block(), 0.2);
        assert_eq!(b.damage_safe_zone(), 5.0);
        assert_eq!(b.warning_time(), 15);
        assert_eq!(b.warning_blocks(), 5);
        assert_eq!(b.status(), BorderStatus::Stationary);
        // `MAX_SIZE / 2` = 29999984 = absoluteMaxSize.
        assert_eq!(b.min_x(now), -29_999_984.0);
        assert_eq!(b.max_z(now), 29_999_984.0);
        assert_eq!(BorderStatus::Growing.color(), 4_259_712);
        assert_eq!(BorderStatus::Shrinking.color(), 16_724_016);
        assert_eq!(BorderStatus::Stationary.color(), 2_138_367);
    }

    #[test]
    fn interpolation_taille_a_un_instant_donne() {
        let mut b = border(100.0);
        b.lerp_size_between(10.0, 20.0, 1_000, 5_000);
        // `getSize` : `lerp((now − begin)/durée, from, to)`.
        assert_eq!(b.size(5_000), 10.0);
        assert_eq!(b.size(5_500), 15.0);
        assert_eq!(b.size(6_000), 20.0);
        assert_eq!(b.size(9_000), 20.0, "au-delà de l'échéance : cible");
        assert_eq!(b.lerp_remaining_time(5_250), 750);
        assert_eq!(b.lerp_remaining_time(6_500), 0);
        assert_eq!(b.lerp_target(), 20.0);
        assert_eq!(b.status(), BorderStatus::Growing);
        // Vitesse : |10 − 20| / 1000 ms.
        assert!((b.lerp_speed() - 0.01).abs() < 1e-9);
        // Bornes calculées à la taille interpolée.
        assert_eq!(b.min_x(5_500), -7.5);
        assert_eq!(b.max_x(5_500), 7.5);

        // `tick` avant échéance : rien ; à l'échéance : extent statique.
        assert!(!b.tick(5_999));
        assert_eq!(b.status(), BorderStatus::Growing);
        assert!(b.tick(6_000));
        assert_eq!(b.status(), BorderStatus::Stationary);
        assert_eq!(b.lerp_remaining_time(6_000), 0);
        assert_eq!(b.size(99_999), 20.0);

        // `from == to` → extent statique direct (Vanilla).
        b.lerp_size_between(20.0, 20.0, 1_000, 7_000);
        assert_eq!(b.status(), BorderStatus::Stationary);
        assert_eq!(b.size(7_500), 20.0);

        // Rétrécissement.
        b.lerp_size_between(20.0, 4.0, 2_000, 8_000);
        assert_eq!(b.status(), BorderStatus::Shrinking);
        assert_eq!(b.size(9_000), 12.0);
    }

    #[test]
    fn clamp_et_distance_a_la_bordure() {
        let b = border(100.0);
        let now = 0;
        // `clampToBounds`.
        assert_eq!(b.clamp_to_bounds(0.0, 0.0, now), (0.0, 0.0));
        assert_eq!(b.clamp_to_bounds(60.0, -70.0, now), (50.0, -50.0));
        // `getDistanceToBorder` : signée, négative dehors.
        assert_eq!(b.distance_to_border(0.0, 0.0, now), 50.0);
        assert_eq!(b.distance_to_border(40.0, 0.0, now), 10.0);
        assert_eq!(b.distance_to_border(60.0, 0.0, now), -10.0);
        assert_eq!(b.distance_to_border(0.0, -55.0, now), -5.0);
        // `isWithinBounds`.
        assert!(b.is_within_bounds(49.9, 49.9, now));
        assert!(!b.is_within_bounds(50.0, 0.0, now), "bord strict");
        assert!(b.is_within_bounds_block(49, 49, now));
        assert!(!b.is_within_bounds_block(50, 0, now));
        assert!(b.is_within_bounds_block(-50, -50, now), "cellule -50..-49");
        assert!(b.is_within_bounds_aabb(49.0, 49.0, 51.0, 51.0, now));
        assert!(!b.is_within_bounds_aabb(50.0, 0.0, 60.0, 1.0, now));
        assert!(b.is_within_bounds_margin(55.0, 0.0, 6.0, now));
    }

    /// `getCollisionShape` : les plans sont alignés sur les blocs
    /// (`floor(min)` / `ceil(max)`), y compris en coordonnées négatives.
    #[test]
    fn collision_bounds_alignees_sur_les_blocs() {
        let mut b = WorldBorder::new();
        b.set_center(0.5, -0.5);
        b.set_size(10.0);
        let c = b.collision_bounds(0);
        // minX = −4.5 → floor −5 ; maxX = 5.5 → ceil 6.
        assert_eq!(c.min_x, -5.0);
        assert_eq!(c.max_x, 6.0);
        // minZ = −5.5 → floor −6 ; maxZ = 4.5 → ceil 5.
        assert_eq!(c.min_z, -6.0);
        assert_eq!(c.max_z, 5.0);

        // Coordonnées négatives exactes : aucun arrondi parasite.
        b.set_center(-10.0, -10.0);
        b.set_size(4.0);
        let c = b.collision_bounds(0);
        assert_eq!(
            (c.min_x, c.max_x, c.min_z, c.max_z),
            (-12.0, -8.0, -12.0, -8.0)
        );

        // La taille interpolée est prise à l'instant demandé.
        let mut m = WorldBorder::new();
        m.lerp_size_between(2.0, 8.0, 1_000, 0);
        assert_eq!(m.collision_bounds(0).max_x, 1.0); // size 2 → maxX 1
        assert_eq!(m.collision_bounds(1_000).max_x, 4.0); // size 8 → maxX 4
    }

    #[test]
    fn degats_hors_bordure() {
        let b = border(100.0);
        let now = 0;
        // Dans la bordure : aucun dégât.
        assert_eq!(b.outside_border_damage(0.0, 0.0, now), None);
        // Distance -10 + buffer 5 = -5 → floor(5 × 0.2) = 1.
        assert_eq!(b.outside_border_damage(60.0, 0.0, now), Some(1.0));
        // Distance -45 + 5 = -40 → floor(40 × 0.2) = 8.
        assert_eq!(b.outside_border_damage(95.0, 0.0, now), Some(8.0));
        // Minimum 1 même pour une infime sortie.
        let mut tiny = border(100.0);
        tiny.set_damage_per_block(0.001);
        assert_eq!(tiny.outside_border_damage(60.0, 0.0, now), Some(1.0));
        // Buffer plus large que la sortie : rien.
        let mut buffered = border(100.0);
        buffered.set_damage_safe_zone(20.0);
        assert_eq!(buffered.outside_border_damage(60.0, 0.0, now), None);
        // Dégâts par bloc nuls : rien.
        let mut none = border(100.0);
        none.set_damage_per_block(0.0);
        assert_eq!(none.outside_border_damage(1000.0, 0.0, now), None);
        assert_eq!(border_damage(-10.0, 5.0, 0.2), Some(1.0));
        assert_eq!(border_damage(-10.0, 5.0, 0.0), None);
        assert_eq!(border_damage(10.0, 5.0, 0.2), None);
    }

    #[test]
    fn settings_apply_et_cle_nbt() {
        let mut b = WorldBorder::new();
        b.set_center(300.0, -200.0);
        b.set_size(42.0);
        b.set_damage_per_block(0.5);
        b.set_damage_safe_zone(7.0);
        b.set_warning_blocks(3);
        b.set_warning_time(9);
        let s = b.settings(1_000);
        assert_eq!(s.center_x, 300.0);
        assert_eq!(s.center_z, -200.0);
        assert_eq!(s.size, 42.0);
        assert_eq!(s.size_lerp_time, 0);
        assert_eq!(s.damage_per_block, 0.5);
        assert_eq!(s.safe_zone, 7.0);
        assert_eq!(s.warning_blocks, 3);
        assert_eq!(s.warning_time, 9);

        let mut c = WorldBorder::new();
        c.apply_settings(&s, 1_000);
        assert_eq!(c.center_x(), 300.0);
        assert_eq!(c.size(1_000), 42.0);
        assert_eq!(c.damage_per_block(), 0.5);
        assert_eq!(c.damage_safe_zone(), 7.0);
        assert_eq!(c.warning_blocks(), 3);
        assert_eq!(c.warning_time(), 9);

        // `applySettings` avec interpolation : le target est conservé.
        let mut lerp = WorldBorderSettings::default();
        lerp.size = 100.0;
        lerp.size_lerp_target = 20.0;
        lerp.size_lerp_time = 1_000;
        c.apply_settings(&lerp, 2_000);
        assert_eq!(c.status(), BorderStatus::Shrinking);
        assert_eq!(c.size(2_000), 100.0);
        assert_eq!(c.lerp_target(), 20.0);
        assert_eq!(c.lerp_remaining_time(2_500), 500);

        // Lecture NBT : clés présentes écrasent les défauts, centre clampé.
        let s = WorldBorderSettings::default().with_nbt(|k| match k {
            "BorderCenterX" => Some(1.0e40),
            "BorderCenterZ" => Some(-12.5),
            "BorderSize" => Some(64.0),
            "BorderSizeLerpTime" => Some(500.0),
            "BorderSizeLerpTarget" => Some(32.0),
            "BorderSafeZone" => Some(2.5),
            "BorderDamagePerBlock" => Some(0.75),
            "BorderWarningBlocks" => Some(7.0),
            "BorderWarningTime" => Some(21.0),
            _ => None,
        });
        assert_eq!(s.center_x, MAX_CENTER_COORDINATE);
        assert_eq!(s.center_z, -12.5);
        assert_eq!(s.size, 64.0);
        assert_eq!(s.size_lerp_time, 500);
        assert_eq!(s.size_lerp_target, 32.0);
        assert_eq!(s.safe_zone, 2.5);
        assert_eq!(s.damage_per_block, 0.75);
        assert_eq!(s.warning_blocks, 7);
        assert_eq!(s.warning_time, 21);

        // `write` : les neuf clés de `LevelData` sont présentes.
        let entries = s.nbt_entries();
        let names: Vec<&str> = entries.iter().map(|(k, _)| *k).collect();
        assert_eq!(
            names,
            vec![
                "BorderCenterX",
                "BorderCenterZ",
                "BorderSize",
                "BorderSizeLerpTime",
                "BorderSafeZone",
                "BorderDamagePerBlock",
                "BorderSizeLerpTarget",
                "BorderWarningBlocks",
                "BorderWarningTime"
            ]
        );
        assert_eq!(entries[7].1, 7.0);
    }
}
