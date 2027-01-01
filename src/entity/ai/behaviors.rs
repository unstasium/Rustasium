// entity/ai/behaviors.rs — Fragments de comportements Vanilla (1.20.1)
// réutilisés par `mob.rs`, purs ou quasi purs (monde + rng en entrée) :
//
//   - cibles aléatoires `DefaultRandomPos.getPos` / `getPosAway`
//     (`DefaultRandomPos.java`) validées par A* (`pathfinding`) ;
//   - ligne de vue (`Entity.hasLineOfSight`/`Level.clip`) échantillonnée sur
//     les boîtes de collision d'état, utilisée par l'enderman et le squelette ;
//   - aggro au regard de l'enderman (`EnderMan.isLookingAtMe`,
//     EnderMan.java:200-210) et destinations de téléportation
//     (`EnderMan.teleport` l. 249-295, `LivingEntity.randomTeleport`
//     l. 3030-3070) ;
//   - formule de dégâts d'explosion (`Explosion.java:186-198`) ;
//   - constantes de vitesse/taille par mob (constructeurs des buts) ;
//   - helpers slime (`Slime.getJumpDelay` l. 149-151, `setSize` l. 1784-1791,
//     `MagmaCube.java:60-84`).
//
// Chaque fonction cite sa source ; les simplifications (échantillonnage de
// ligne de vue, visibilité d'explosion = 1, verticalité limitée) sont
// documentées au point d'usage.

use cgmath::{InnerSpace, Point3, Vector3};

use crate::entity::pathfinding::{
    find_path_budget, find_swim_path_budget, Node, MAX_EXPLORED_NODES,
};
use crate::entity::registry::MobKind;
use super::targeting::{TargetClass, TargetPredicate};
use crate::entity::{rand01, rand_int};
use crate::physics::collision::{
    block_collision_boxes_for_state, block_collision_boxes_for_state_at,
};
use crate::physics::{Aabb, PlayerPhysics};
use crate::world::chunk::{BLOCK_AIR, BLOCK_LAVA, BLOCK_WATER, CHUNK_SIZE_Y};
use crate::world::world::World;

const TAU: f32 = std::f32::consts::TAU;

// ── Ligne de vue ────────────────────────────────────────────────────────────

/// `Entity.hasLineOfSight` / `Level.clip` (1.20.1) : le segment des yeux
/// `from`→`to` traverse-t-il une **boîte de collision** de bloc ?
///
/// Échantillonnage déterministe tous les `LOS_SAMPLE` blocs (0.1) : les formes
/// pleines, dalles, escaliers, clôtures et portes fermées bloquent la vue ;
/// l'air, l'eau, l'herbe haute et une porte **ouverte** la laissent passer.
/// Limite documentée : un rayon qui ne ferait qu'effleurer un coin de boîte
/// entre deux échantillons peut être considéré comme dégagé (pas de clip
/// exact `VoxelShape`).
pub fn has_line_of_sight(world: &World, from: Vector3<f32>, to: Vector3<f32>) -> bool {
    const LOS_SAMPLE: f32 = 0.1;
    let delta = to - from;
    let len = delta.magnitude();
    if len < 1.0e-4 {
        return true;
    }
    let steps = (len / LOS_SAMPLE).ceil() as i32;
    for i in 1..steps {
        let t = i as f32 / steps as f32;
        let p = from + delta * t;
        let (x, y, z) = (p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32);
        if y < 0 || y >= CHUNK_SIZE_Y as i32 {
            continue;
        }
        // Formes **connectées** (barrières, murets, vitres) comme la physique :
        // un rayon ne traverse pas les bras d'une barrière.
        for b in block_collision_boxes_for_state_at(world, x, y, z) {
            let inside = p.x >= x as f32 + b[0]
                && p.x <= x as f32 + b[3]
                && p.y >= y as f32 + b[1]
                && p.y <= y as f32 + b[4]
                && p.z >= z as f32 + b[2]
                && p.z <= z as f32 + b[5];
            if inside {
                return false;
            }
        }
    }
    true
}

// ── Cibles aléatoires ───────────────────────────────────────────────────────

/// Point candidat `DefaultRandomPos.getPos(mob, horizontal, vertical)` :
/// distance horizontale ∈ [min, range], hauteur ∈ ±vertical.
pub(crate) fn random_candidate(
    from: Vector3<f32>,
    rng: &mut u32,
    range: f32,
    min_dist: f32,
    vertical: i32,
) -> Vector3<f32> {
    let ang = rand01(rng) * TAU;
    let dist = min_dist + rand01(rng) * (range - min_dist).max(0.0);
    let dy = if vertical <= 0 {
        0.0
    } else {
        rand_int(rng, (2 * vertical + 1) as u32) as f32 - vertical as f32
    };
    Vector3::new(
        from.x + ang.cos() * dist,
        from.y + dy,
        from.z + ang.sin() * dist,
    )
}

/// Cible d'errance/fuite **atteignable** (A*, `pathfinding::find_path_budget`) :
/// jusqu'à `tries` candidats, rejetés s'ils ne sont pas du bon type de terrain
/// (`allow_water` : cible dans l'eau pour la nage, hors de l'eau sinon) —
/// équivalent moteur de `LandRandomPos.getPos` / `BehaviorUtils.getRandomSwimmablePos`.
pub fn pick_random_target(
    world: &World,
    from: Vector3<f32>,
    width: f32,
    height: f32,
    rng: &mut u32,
    range: f32,
    min_dist: f32,
    vertical: i32,
    tries: u32,
    allow_water: bool,
) -> Option<Vector3<f32>> {
    pick_random_target_filtered(
        world,
        from,
        width,
        height,
        rng,
        range,
        min_dist,
        vertical,
        tries,
        allow_water,
        |_| true,
    )
}

/// Variante de [`pick_random_target`] avec filtre de position (`GoalUtils.
/// mobRestricted` : le candidat doit rester dans la zone de restriction du
/// mob quand `DefaultRandomPos.getPos` l'impose).
#[allow(clippy::too_many_arguments)]
pub fn pick_random_target_filtered(
    world: &World,
    from: Vector3<f32>,
    width: f32,
    height: f32,
    rng: &mut u32,
    range: f32,
    min_dist: f32,
    vertical: i32,
    tries: u32,
    allow_water: bool,
    allow_pos: impl Fn([i32; 3]) -> bool,
) -> Option<Vector3<f32>> {
    let start = Node::from_pos(from);
    for _ in 0..tries {
        let target = random_candidate(from, rng, range, min_dist, vertical);
        let (bx, by, bz) = (
            target.x.floor() as i32,
            target.y.floor() as i32,
            target.z.floor() as i32,
        );
        if !allow_pos([bx, by, bz]) {
            continue;
        }
        let feet = world.get_block_world(bx, by, bz);
        let above = world.get_block_world(bx, by + 1, bz);
        let below = world.get_block_world(bx, by - 1, bz);
        if feet == BLOCK_LAVA || above == BLOCK_LAVA || below == BLOCK_LAVA {
            continue;
        }
        let water = feet == BLOCK_WATER || above == BLOCK_WATER;
        if allow_water != water {
            continue;
        }
        if !allow_water && below == BLOCK_WATER {
            continue;
        }
        let reachable = if allow_water {
            let swim_start = Node::new(start.x, (from.y + 0.5).floor() as i32, start.z);
            find_swim_path_budget(
                world,
                width,
                height,
                swim_start,
                Node::from_pos(target),
                MAX_EXPLORED_NODES,
            )
            .is_some()
        } else {
            find_path_budget(
                world,
                width,
                height,
                start,
                Node::from_pos(target),
                MAX_EXPLORED_NODES,
            )
            .is_some()
        };
        if reachable {
            return Some(target);
        }
    }
    None
}

/// Cible **à l'opposé** de `away` — `DefaultRandomPos.getPosAway(mob, 16, 7,
/// away)` + garde d'`AvoidEntityGoal.canUse` (AvoidEntityGoal.java:278-286) :
/// la cible doit être plus loin de `away` que le mob. `allow_water` choisit le
/// type de terrain comme [`pick_random_target`] : les poissons/calmars fuient
/// **dans l'eau** (`SquidFleeGoal`, Squid.java:51-54), les autres à terre.
pub fn pick_random_target_away(
    world: &World,
    from: Vector3<f32>,
    away: Vector3<f32>,
    width: f32,
    height: f32,
    rng: &mut u32,
    range: f32,
    vertical: i32,
    tries: u32,
    allow_water: bool,
) -> Option<Vector3<f32>> {
    let start = Node::from_pos(from);
    for _ in 0..tries {
        let target = random_candidate(from, rng, range, 0.0, vertical);
        // `toAvoid.distanceToSqr(vec3) < toAvoid.distanceToSqr(mob)` → rejet.
        if (target - away).magnitude2() < (from - away).magnitude2() {
            continue;
        }
        let (bx, by, bz) = (
            target.x.floor() as i32,
            target.y.floor() as i32,
            target.z.floor() as i32,
        );
        let feet = world.get_block_world(bx, by, bz);
        let above = world.get_block_world(bx, by + 1, bz);
        let below = world.get_block_world(bx, by - 1, bz);
        if feet == BLOCK_LAVA || above == BLOCK_LAVA || below == BLOCK_LAVA {
            continue;
        }
        let water = feet == BLOCK_WATER || above == BLOCK_WATER;
        if allow_water != water {
            continue;
        }
        if !allow_water && below == BLOCK_WATER {
            continue;
        }
        let reachable = if allow_water {
            let swim_start = Node::new(start.x, (from.y + 0.5).floor() as i32, start.z);
            find_swim_path_budget(
                world,
                width,
                height,
                swim_start,
                Node::from_pos(target),
                MAX_EXPLORED_NODES,
            )
            .is_some()
        } else {
            find_path_budget(
                world,
                width,
                height,
                start,
                Node::from_pos(target),
                MAX_EXPLORED_NODES,
            )
            .is_some()
        };
        if reachable {
            return Some(target);
        }
    }
    None
}

/// `DefaultRandomPos.getPosTowards` (DefaultRandomPos.java:26-34) pour la
/// tortue : 10 candidats dans un cône de `max_angle` autour de la direction
/// `target − from`, filtrés par bornes du monde, malus (lave/feu) et
/// `isStableDestination` (`travelling` → eau ; sinon bloc du dessous non air),
/// puis meilleur score `getWalkTargetValue`.
#[allow(clippy::too_many_arguments)]
pub fn default_random_pos_towards_scored(
    world: &World,
    from: Vector3<f32>,
    rng: &mut u32,
    xz: i32,
    y: i32,
    target: Vector3<f32>,
    max_angle: f32,
    travelling: bool,
    mut score: impl FnMut(&World, (i32, i32, i32)) -> f32,
) -> Option<Vector3<f32>> {
    let dir = target - from;
    let mut best: Option<((i32, i32, i32), f32)> = None;
    for _ in 0..10 {
        let Some(offset) =
            random_direction_within_radians(rng, xz, y, 0, dir.x, dir.z, max_angle)
        else {
            continue;
        };
        let p = random_pos_toward_direction(from, offset);
        if outside_limits(world, p) || has_malus_at(world, p) {
            continue;
        }
        let stable = if travelling {
            is_water_at(world, p)
        } else {
            world.get_block_world(p.0, p.1 - 1, p.2) != BLOCK_AIR
        };
        if !stable {
            continue;
        }
        let s = score(world, p);
        if best.map_or(true, |(_, b)| s > b) {
            best = Some((p, s));
        }
    }
    best.map(|((x, y, z), _)| Vector3::new(x as f32 + 0.5, y as f32, z as f32 + 0.5))
}

/// `DefaultRandomPos.getPosTowards(mob, xz, y, target, maxAngle)` (1.20.1)
/// avec restriction : `generateRandomPos` fait 10 tentatives,
/// `generateRandomDirectionWithinRadians` puis
/// `generateRandomPosTowardDirection` (qui rapproche le déplacement du centre
/// de restriction quand `hasRestriction()`), filtre `isOutsideLimits`,
/// `isRestricted`, `isNotStable` (bloc plein dessous) et `hasMalus`.
///
/// `restriction` = `Some((centre, rayon))` si le mob a une restriction,
/// `restricted_flag` = `GoalUtils.mobRestricted(mob, xz)`. Le score
/// `getWalkTargetValue` (0 par défaut pour `WanderingTrader`) retient la
/// première position acceptée (`d1 > d0`). Retourne le centre bas du bloc
/// (`Vec3.atBottomCenterOf`).
#[allow(clippy::too_many_arguments)]
pub fn default_random_pos_towards_restricted(
    world: &World,
    from: Vector3<f32>,
    rng: &mut u32,
    xz: i32,
    y: i32,
    target: Vector3<f32>,
    max_angle: f32,
    restriction: Option<([i32; 3], f32)>,
    restricted_flag: bool,
) -> Option<Vector3<f32>> {
    let dir = target - from;
    let within = |p: [i32; 3]| -> bool {
        match restriction {
            None => true,
            Some((c, r)) => {
                let dx = (p[0] - c[0]) as f64;
                let dy = (p[1] - c[1]) as f64;
                let dz = (p[2] - c[2]) as f64;
                dx * dx + dy * dy + dz * dz < (r as f64) * (r as f64)
            }
        }
    };
    for _ in 0..10 {
        let Some(mut offset) =
            random_direction_within_radians(rng, xz, y, 0, dir.x, dir.z, max_angle)
        else {
            continue;
        };
        // `RandomPos.generateRandomPosTowardDirection` : rapprochement du
        // centre de restriction (tirages `nextInt(xz / 2)`).
        if let (Some((center, _)), true) = (restriction, xz > 1) {
            let half = (xz / 2).max(1) as u32;
            if from.x > center[0] as f32 {
                offset.0 -= rand_int(rng, half) as i32;
            } else {
                offset.0 += rand_int(rng, half) as i32;
            }
            if from.z > center[2] as f32 {
                offset.2 -= rand_int(rng, half) as i32;
            } else {
                offset.2 += rand_int(rng, half) as i32;
            }
        }
        let p = random_pos_toward_direction(from, offset);
        if outside_limits(world, p) || has_malus_at(world, p) {
            continue;
        }
        if restricted_flag && !within([p.0, p.1, p.2]) {
            continue;
        }
        if !is_solid_at(world, (p.0, p.1 - 1, p.2)) {
            continue;
        }
        return Some(Vector3::new(p.0 as f32 + 0.5, p.1 as f32, p.2 as f32 + 0.5));
    }
    None
}

// ── Positions aléatoires de vol (`entity.ai.util`) ──────────────────────────
//
// Portage de `RandomPos`, `GoalUtils`, `HoverRandomPos`, `AirAndWaterRandomPos`,
// `AirRandomPos` et `LandRandomPos` (1.20.1) pour les buts volants
// (`Parrot.ParrotWanderGoal`, `WaterAvoidingRandomFlyingGoal`, `BeeWanderGoal`).
//
// Écarts documentés : `GoalUtils.mobRestricted` (restriction/home) et
// `hasMalus` (table `WalkNodeEvaluator` par bloc) sont simplifiés — le malus
// rejette uniquement lave et blocs de feu ; `isStableDestination` de
// `FlyingPathNavigation` est approché par « bloc solide dessous, pieds dans
// l'air » ; `nextDouble` Vanilla est approché par `rand01` (f32) sans changer
// l'ordre des tirages.

/// `BlockPos.containing(double, double, double)` : plancher des coordonnées.
fn block_pos_containing(x: f32, y: f32, z: f32) -> (i32, i32, i32) {
    (x.floor() as i32, y.floor() as i32, z.floor() as i32)
}

/// Borne haute de construction (`Level.getMaxBuildHeight`, exclue).
fn max_build_height(world: &World) -> i32 {
    world.dimension.min_y() + world.dimension.height()
}

fn outside_limits(world: &World, p: (i32, i32, i32)) -> bool {
    p.1 < world.dimension.min_y() || p.1 > max_build_height(world)
}

fn is_solid_at(world: &World, p: (i32, i32, i32)) -> bool {
    let state = world.get_state_world(p.0, p.1, p.2);
    crate::world::chunk::Chunk::is_solid(crate::world::block::block_of_state(state))
}

fn is_water_at(world: &World, p: (i32, i32, i32)) -> bool {
    world.get_block_world(p.0, p.1, p.2) == BLOCK_WATER
}

/// `GoalUtils.hasMalus` simplifié : lave et blocs de feu (cf. écart d'en-tête
/// du bloc).
fn has_malus_at(world: &World, p: (i32, i32, i32)) -> bool {
    let id = world.get_block_world(p.0, p.1, p.2);
    if id == BLOCK_LAVA {
        return true;
    }
    let name = crate::minecraft_data::block_name(id);
    name == "fire" || name == "soul_fire"
}

/// `RandomPos.generateRandomDirectionWithinRadians` (RandomPos.java:24-41).
/// Retourne un décalage de bloc relatif `(dx, dy, dz)` ou `None` hors bornes.
fn random_direction_within_radians(
    rng: &mut u32,
    xz: i32,
    y: i32,
    y_offset: i32,
    dir_x: f32,
    dir_z: f32,
    max_angle: f32,
) -> Option<(i32, i32, i32)> {
    let d0 = (dir_z as f64).atan2(dir_x as f64) - std::f64::consts::FRAC_PI_2;
    let d1 = d0 + (2.0 * rand01(rng) as f64 - 1.0) * max_angle as f64;
    let d2 = (rand01(rng) as f64).sqrt() * std::f64::consts::SQRT_2 * xz as f64;
    let d3 = -d2 * d1.sin();
    let d4 = d2 * d1.cos();
    if d3.abs() > xz as f64 || d4.abs() > xz as f64 {
        return None;
    }
    let i = rand_int(rng, (2 * y + 1) as u32) as i32 - y + y_offset;
    Some((d3.floor() as i32, i, d4.floor() as i32))
}

/// `RandomPos.generateRandomDirection` (RandomPos.java:14-19).
fn random_direction(rng: &mut u32, xz: i32, y: i32) -> (i32, i32, i32) {
    let i = rand_int(rng, (2 * xz + 1) as u32) as i32 - xz;
    let j = rand_int(rng, (2 * y + 1) as u32) as i32 - y;
    let k = rand_int(rng, (2 * xz + 1) as u32) as i32 - xz;
    (i, j, k)
}

/// `RandomPos.generateRandomPosTowardDirection` (RandomPos.java:94-118) sans
/// restriction (`hasRestriction() == false`).
fn random_pos_toward_direction(from: Vector3<f32>, dir: (i32, i32, i32)) -> (i32, i32, i32) {
    let x = ((dir.0 as f64) + from.x as f64) as f32;
    let y = ((dir.1 as f64) + from.y as f64) as f32;
    let z = ((dir.2 as f64) + from.z as f64) as f32;
    block_pos_containing(x, y, z)
}

/// `RandomPos.moveUpOutOfSolid` (RandomPos.java:49-60).
fn move_up_out_of_solid(world: &World, mut p: (i32, i32, i32)) -> (i32, i32, i32) {
    let max_y = max_build_height(world);
    if !is_solid_at(world, p) {
        return p;
    }
    p.1 += 1;
    while p.1 < max_y && is_solid_at(world, p) {
        p.1 += 1;
    }
    p
}

/// `RandomPos.moveUpToAboveSolid` (RandomPos.java:63-87).
fn move_up_to_above_solid(
    world: &World,
    mut p: (i32, i32, i32),
    above_solid_amount: i32,
    max_y: i32,
) -> (i32, i32, i32) {
    if above_solid_amount < 0 {
        return p;
    }
    if !is_solid_at(world, p) {
        return p;
    }
    while p.1 < max_y && is_solid_at(world, p) {
        p.1 += 1;
    }
    let base_y = p.1;
    let mut next = p;
    while next.1 < max_y && next.1 - base_y < above_solid_amount {
        let up = (next.0, next.1 + 1, next.2);
        if is_solid_at(world, up) {
            break;
        }
        next = up;
    }
    next
}

/// `PathfinderMob.getWalkTargetValue` : 0 par défaut ; `Bee` renvoie 10 pour
/// l'air et 0 sinon (`Bee.java:146-148`).
pub(crate) fn walk_target_value(kind: MobKind, world: &World, p: (i32, i32, i32)) -> f32 {
    if kind == MobKind::Bee {
        if world.get_block_world(p.0, p.1, p.2) == BLOCK_AIR {
            10.0
        } else {
            0.0
        }
    } else if kind.category() == crate::entity::registry::MobCategory::Monster {
        // `Monster.getWalkTargetValue` = `-getPathfindingCostFromLightLevels`
        // = `0,5 − getLightLevelDependentMagicValue` (Overworld, ambientLight
        // 0). `magic = f / (4 − 3f)` avec `f = max(sky, block) / 15`.
        let light = world.get_light_world(p.0, p.1, p.2);
        let raw = ((light >> 4).max(light & 0x0F) as f32) / 15.0;
        let magic = raw / (4.0 - 3.0 * raw);
        0.5 - magic
    } else {
        0.0
    }
}

/// `RandomPos.generateRandomPos` (RandomPos.java:89-108) : 10 essais, garde le
/// meilleur score `getWalkTargetValue`, convertit en `Vec3.atBottomCenterOf`.
fn best_random_block(
    world: &World,
    kind: MobKind,
    rng: &mut u32,
    mut candidate: impl FnMut(&mut u32) -> Option<(i32, i32, i32)>,
) -> Option<Vector3<f32>> {
    let mut best_score = f64::NEG_INFINITY;
    let mut best: Option<(i32, i32, i32)> = None;
    for _ in 0..10 {
        if let Some(p) = candidate(rng) {
            let score = walk_target_value(kind, world, p) as f64;
            if score > best_score {
                best_score = score;
                best = Some(p);
            }
        }
    }
    best.map(|(x, y, z)| Vector3::new(x as f32 + 0.5, y as f32, z as f32 + 0.5))
}

/// `HoverRandomPos.getPos` (HoverRandomPos.java:8-30) : direction dans un
/// cône autour de `(dir_x, dir_z)`, destination remontée au-dessus du sol
/// (`min_above..=max_above` blocs), hors eau et malus.
pub fn hover_random_pos(
    world: &World,
    kind: MobKind,
    from: Vector3<f32>,
    rng: &mut u32,
    xz: i32,
    y: i32,
    dir_x: f32,
    dir_z: f32,
    max_angle: f32,
    min_above_solid: i32,
    max_above_solid: i32,
) -> Option<Vector3<f32>> {
    let max_y = max_build_height(world);
    let span = (max_above_solid - min_above_solid + 1).max(1) as u32;
    best_random_block(world, kind, rng, |rng| {
        let dir = random_direction_within_radians(rng, xz, y, 0, dir_x, dir_z, max_angle)?;
        let p = random_pos_toward_direction(from, dir);
        let amount = min_above_solid + rand_int(rng, span) as i32;
        let p = move_up_to_above_solid(world, p, amount, max_y);
        if is_water_at(world, p) || has_malus_at(world, p) {
            None
        } else {
            Some(p)
        }
    })
}

/// `AirAndWaterRandomPos.generateRandomPos` (AirAndWaterRandomPos.java:20-38) :
/// direction dans un cône (`y_offset` décale la plage verticale), remontée
/// hors du sol, eau autorisée.
pub fn air_and_water_random_pos(
    world: &World,
    kind: MobKind,
    from: Vector3<f32>,
    rng: &mut u32,
    xz: i32,
    y: i32,
    y_offset: i32,
    dir_x: f32,
    dir_z: f32,
    max_angle: f32,
) -> Option<Vector3<f32>> {
    best_random_block(world, kind, rng, |rng| {
        let dir =
            random_direction_within_radians(rng, xz, y, y_offset, dir_x, dir_z, max_angle)?;
        let p = random_pos_toward_direction(from, dir);
        if outside_limits(world, p) {
            return None;
        }
        let p = move_up_out_of_solid(world, p);
        if has_malus_at(world, p) {
            None
        } else {
            Some(p)
        }
    })
}

/// `AirRandomPos.getPosTowards` (AirRandomPos.java:12-21) : comme
/// `AirAndWaterRandomPos` mais rejette l'eau.
pub fn air_random_pos_towards(
    world: &World,
    kind: MobKind,
    from: Vector3<f32>,
    rng: &mut u32,
    xz: i32,
    y: i32,
    y_offset: i32,
    target: Vector3<f32>,
    max_angle: f32,
) -> Option<Vector3<f32>> {
    let dir = target - from;
    best_random_block(world, kind, rng, |rng| {
        let delta =
            random_direction_within_radians(rng, xz, y, y_offset, dir.x, dir.z, max_angle)?;
        let p = random_pos_toward_direction(from, delta);
        if outside_limits(world, p) {
            return None;
        }
        let p = move_up_out_of_solid(world, p);
        if is_water_at(world, p) || has_malus_at(world, p) {
            None
        } else {
            Some(p)
        }
    })
}

/// `LandRandomPos.getPos` (LandRandomPos.java:14-30) : direction aléatoire
/// ±`xz`/±`y`, destination remontée hors du sol, hors eau/malus et posée
/// au-dessus d'un bloc solide (approximation de `isStableDestination`).
fn land_random_pos_candidate(
    world: &World,
    kind: MobKind,
    from: Vector3<f32>,
    rng: &mut u32,
    xz: i32,
    y: i32,
    dir: (i32, i32, i32),
) -> Option<(i32, i32, i32)> {
    let p = random_pos_toward_direction(from, dir);
    if outside_limits(world, p) {
        return None;
    }
    let p = move_up_out_of_solid(world, p);
    if is_water_at(world, p) || has_malus_at(world, p) {
        return None;
    }
    // `FlyingPathNavigation.isStableDestination` simplifié : sol solide
    // dessous et case des pieds vide.
    let below = (p.0, p.1 - 1, p.2);
    if !is_solid_at(world, below) {
        return None;
    }
    Some(p)
}

/// `LandRandomPos.getPos(mob, xz, y)`.
pub fn land_random_pos(
    world: &World,
    kind: MobKind,
    from: Vector3<f32>,
    rng: &mut u32,
    xz: i32,
    y: i32,
) -> Option<Vector3<f32>> {
    best_random_block(world, kind, rng, |rng| {
        let dir = random_direction(rng, xz, y);
        land_random_pos_candidate(world, kind, from, rng, xz, y, dir)
    })
}

/// `LandRandomPos.getPos(mob, xz, y, predicate)` avec un score explicite :
/// 10 candidats (direction aléatoire, remontée hors sol, hors eau/malus, sol
/// stable) ; le meilleur score strictement supérieur l'emporte (`score`
/// peut renvoyer `f64::NEG_INFINITY` pour rejeter, ex. `MoveThroughVillageGoal`
/// et `StrollThroughVillageGoal`).
pub fn land_random_pos_scored(
    world: &World,
    kind: MobKind,
    from: Vector3<f32>,
    rng: &mut u32,
    xz: i32,
    y: i32,
    mut score: impl FnMut(&World, (i32, i32, i32)) -> f64,
) -> Option<Vector3<f32>> {
    let mut best_score = f64::NEG_INFINITY;
    let mut best: Option<(i32, i32, i32)> = None;
    for _ in 0..10 {
        let dir = random_direction(rng, xz, y);
        if let Some(p) = land_random_pos_candidate(world, kind, from, rng, xz, y, dir) {
            let s = score(world, p);
            if s > best_score {
                best_score = s;
                best = Some(p);
            }
        }
    }
    best.map(|(x, y, z)| Vector3::new(x as f32 + 0.5, y as f32, z as f32 + 0.5))
}

/// `LandRandomPos.getPosTowards` / `getPosAway` (via
/// `RandomPos.generateRandomDirectionWithinRadians`).
pub fn land_random_pos_towards(
    world: &World,
    kind: MobKind,
    from: Vector3<f32>,
    rng: &mut u32,
    xz: i32,
    y: i32,
    dir_x: f32,
    dir_z: f32,
    max_angle: f32,
) -> Option<Vector3<f32>> {
    best_random_block(world, kind, rng, |rng| {
        let dir = random_direction_within_radians(rng, xz, y, 0, dir_x, dir_z, max_angle)?;
        land_random_pos_candidate(world, kind, from, rng, xz, y, dir)
    })
}

/// `Parrot.ParrotWanderGoal.getTreePos` (Parrot.java:416-439) : première
/// position vide dont le bloc inférieur est une feuille ou un bois, dans la
/// boîte `±3 × ±6 × ±3` (hors bloc du perroquet), avec la case supérieure
/// vide. Approximation : `BlockTags.LOGS` reconnu par suffixe de nom
/// (`_log`, `_wood`, `_stem`, `_hyphae`).
pub fn parrot_tree_pos(world: &World, from: Vector3<f32>) -> Option<Vector3<f32>> {
    let bx = from.x.floor() as i32;
    let by = from.y.floor() as i32;
    let bz = from.z.floor() as i32;
    let is_leaves_or_log = |id: u16| -> bool {
        let name = crate::minecraft_data::block_name(id);
        let name = name.strip_prefix("minecraft:").unwrap_or(name);
        name.ends_with("_leaves")
            || name == "leaves"
            || name.ends_with("_log")
            || name.ends_with("_wood")
            || name.ends_with("_stem")
            || name.ends_with("_hyphae")
    };
    for x in (bx - 3)..=(bx + 3) {
        for y in (by - 6)..=(by + 6) {
            for z in (bz - 3)..=(bz + 3) {
                if (x, y, z) == (bx, by, bz) {
                    continue;
                }
                let below = world.get_block_world(x, y - 1, z);
                if !is_leaves_or_log(below) {
                    continue;
                }
                if world.get_block_world(x, y, z) == BLOCK_AIR
                    && world.get_block_world(x, y + 1, z) == BLOCK_AIR
                {
                    return Some(Vector3::new(x as f32 + 0.5, y as f32, z as f32 + 0.5));
                }
            }
        }
    }
    None
}

/// `WaterAvoidingRandomFlyingGoal.getPosition` (WaterAvoidingRandomFlyingGoal.java:10-24)
/// sans le cas eau : `nextFloat() >= 0.001F` → `LandRandomPos(10, 7)`, sinon
/// `super.getPosition()` (`HoverRandomPos` 8/7 → `AirAndWaterRandomPos`
/// 8/4/-2). `in_water` est traité par l'appelant (`LandRandomPos(15, 7)`).
fn water_avoiding_flying_super(
    world: &World,
    kind: MobKind,
    from: Vector3<f32>,
    yaw: f32,
    rng: &mut u32,
) -> Option<Vector3<f32>> {
    let rad = yaw.to_radians();
    let dir_x = rad.cos();
    let dir_z = rad.sin();
    hover_random_pos(
        world,
        kind,
        from,
        rng,
        8,
        7,
        dir_x,
        dir_z,
        std::f32::consts::FRAC_PI_2,
        3,
        1,
    )
    .or_else(|| {
        air_and_water_random_pos(
            world,
            kind,
            from,
            rng,
            8,
            4,
            -2,
            dir_x,
            dir_z,
            std::f32::consts::FRAC_PI_2,
        )
    })
}

/// `WaterAvoidingRandomFlyingGoal.getPosition` (1.20.1).
pub fn water_avoiding_random_flying_target(
    world: &World,
    kind: MobKind,
    from: Vector3<f32>,
    in_water: bool,
    yaw: f32,
    rng: &mut u32,
) -> Option<Vector3<f32>> {
    if in_water {
        return land_random_pos(world, kind, from, rng, 15, 7)
            .or_else(|| water_avoiding_flying_super(world, kind, from, yaw, rng));
    }
    if rand01(rng) >= 0.001 {
        land_random_pos(world, kind, from, rng, 10, 7)
    } else {
        water_avoiding_flying_super(world, kind, from, yaw, rng)
    }
}

/// `Parrot.ParrotWanderGoal.getPosition` (Parrot.java:407-415) :
/// `getTreePos()` prioritaire (si `nextFloat() >= 0.001`), sinon
/// `WaterAvoidingRandomFlyingGoal.getPosition` ; en eau, `LandRandomPos(15,15)`
/// est d'abord tenté avant l'appel à `getTreePos` (qui l'écrase s'il renvoie
/// une position).
pub fn parrot_wander_target(
    world: &World,
    kind: MobKind,
    from: Vector3<f32>,
    in_water: bool,
    yaw: f32,
    rng: &mut u32,
) -> Option<Vector3<f32>> {
    let mut vec = if in_water {
        land_random_pos(world, kind, from, rng, 15, 15)
    } else {
        None
    };
    if rand01(rng) >= 0.001 {
        vec = parrot_tree_pos(world, from);
    }
    match vec {
        Some(v) => Some(v),
        None => water_avoiding_random_flying_target(world, kind, from, in_water, yaw, rng),
    }
}

/// `Bee.BeeWanderGoal.findPos` (Bee.java:1203-1216) : direction vers la ruche
/// si elle est valide et à plus de 22 blocs (`hive_dir`), sinon regard ;
/// `HoverRandomPos(8, 7, …, π/2, 3, 1)` puis `AirAndWaterRandomPos(8, 4, -2,
/// …, π/2)`.
pub fn bee_wander_target(
    world: &World,
    from: Vector3<f32>,
    yaw: f32,
    hive_dir: Option<Vector3<f32>>,
    rng: &mut u32,
) -> Option<Vector3<f32>> {
    let (dir_x, dir_z) = match hive_dir {
        Some(d) if d.magnitude2() > 1.0e-8 => {
            let n = d.normalize();
            (n.x, n.z)
        }
        _ => {
            let rad = yaw.to_radians();
            (rad.cos(), rad.sin())
        }
    };
    hover_random_pos(
        world,
        MobKind::Bee,
        from,
        rng,
        8,
        7,
        dir_x,
        dir_z,
        std::f32::consts::FRAC_PI_2,
        3,
        1,
    )
    .or_else(|| {
        air_and_water_random_pos(
            world,
            MobKind::Bee,
            from,
            rng,
            8,
            4,
            -2,
            dir_x,
            dir_z,
            std::f32::consts::FRAC_PI_2,
        )
    })
}

// ── Enderman : regard + téléportation ───────────────────────────────────────

/// `EnderMan.isLookingAtMe(Player)` (EnderMan.java:200-210) : le vecteur de
/// regard du joueur pointe vers les yeux de l'enderman (`dot > 1 - 0.025/d`)
/// **et** la ligne de vue est dégagée (`player.hasLineOfSight`, l. 210, porté
/// par [`has_line_of_sight`]). La casquette de citrouille (l. 201-204) n'est
/// pas modélisée — documenté.
pub fn is_looking_at(world: &World, eye: Vector3<f32>, player: &PlayerPhysics) -> bool {
    let view = player.camera.forward_vector();
    let pe = player.eye_position();
    let to = Vector3::new(eye.x - pe.x, eye.y - pe.y, eye.z - pe.z);
    let d = to.magnitude();
    if d < 1.0e-4 {
        return true;
    }
    view.dot(to / d) > 1.0 - 0.025 / d
        && has_line_of_sight(world, Vector3::new(pe.x, pe.y, pe.z), eye)
}

/// Destination valide d'une téléportation : scan vers le bas jusqu'au premier
/// bloc qui bloque le mouvement (`EnderMan.teleport`, EnderMan.java:270-283),
/// puis AABB libre de collision et sans liquide
/// (`LivingEntity.randomTeleport`, LivingEntity.java:3030-3070).
/// Renvoie la hauteur des pieds, ou `None` si la destination est invalide.
fn valid_teleport(world: &World, x: f32, y: f32, z: f32, width: f32, height: f32) -> Option<f32> {
    let (bx, bz) = (x.floor() as i32, z.floor() as i32);
    let mut by = y.floor() as i32;
    while by > 1 && block_collision_boxes_for_state(world.get_state_world(bx, by, bz)).is_empty() {
        by -= 1;
    }
    if by <= 1 || by >= CHUNK_SIZE_Y as i32 - 1 {
        return None;
    }
    if block_collision_boxes_for_state(world.get_state_world(bx, by, bz)).is_empty() {
        return None; // pas de sol sous la colonne
    }
    if world.get_block_world(bx, by, bz) == BLOCK_WATER {
        return None; // `blockstate.getFluidState().is(WATER)` (l. 279)
    }
    let feet = by as f32 + 1.0;
    let aabb = Aabb::new(Point3::new(x, feet, z), width, height);
    if aabb_blocked(world, &aabb) {
        return None;
    }
    // `!level.containsAnyLiquid(this.getBoundingBox())` (l. 3056).
    let mid = (feet + height * 0.5).floor() as i32;
    if world.get_block_world(bx, feet.floor() as i32, bz) == BLOCK_WATER
        || world.get_block_world(bx, mid, bz) == BLOCK_WATER
    {
        return None;
    }
    Some(feet)
}

/// L'AABB touche-t-elle une boîte de collision de bloc ? (duplicata local de
/// `pathfinding::aabb_blocked`, privé).
fn aabb_blocked(world: &World, aabb: &Aabb) -> bool {
    let min_x = (aabb.min.x - 1.0e-4).floor() as i32;
    let max_x = (aabb.max.x + 1.0e-4).floor() as i32;
    let min_y = (aabb.min.y - 1.0e-4).floor() as i32;
    let max_y = (aabb.max.y + 1.0e-4).floor() as i32;
    let min_z = (aabb.min.z - 1.0e-4).floor() as i32;
    let max_z = (aabb.max.z + 1.0e-4).floor() as i32;
    for x in min_x..=max_x {
        for y in min_y..=max_y {
            for z in min_z..=max_z {
                for b in block_collision_boxes_for_state(world.get_state_world(x, y, z)) {
                    let block_aabb = Aabb {
                        min: Point3::new(x as f32 + b[0], y as f32 + b[1], z as f32 + b[2]),
                        max: Point3::new(x as f32 + b[3], y as f32 + b[4], z as f32 + b[5]),
                    };
                    if aabb.intersects(&block_aabb) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// `EnderMan.teleport()` (EnderMan.java:249-258) : destination aléatoire à
/// ±32 blocs en X/Z et ±32 en Y (`(rand-0.5)*64`, `randInt(64)-32`).
pub fn random_teleport_destination(
    world: &World,
    from: Vector3<f32>,
    width: f32,
    height: f32,
    rng: &mut u32,
) -> Option<Vector3<f32>> {
    let x = from.x + (rand01(rng) - 0.5) * 64.0;
    let y = from.y + (rand_int(rng, 64) as f32 - 32.0);
    let z = from.z + (rand01(rng) - 0.5) * 64.0;
    valid_teleport(world, x, y, z, width, height).map(|feet| Vector3::new(x, feet, z))
}

/// `ChorusFruitItem.finishUsingItem` : 16 tentatives de téléportation
/// aléatoire (`LivingEntity.randomTeleport(x, y, z, true)`), ±8 en X/Z et
/// ±8 en Y autour de la position, Y borné au monde, destination sur un sol
/// solide sans collision ni liquide. Retourne les pieds de la destination.
pub fn chorus_destination(
    world: &World,
    from: Vector3<f32>,
    rng: &mut u32,
) -> Option<Vector3<f32>> {
    let min_y = world.dimension.min_y();
    let max_y = min_y + crate::world::chunk::CHUNK_SIZE_Y as i32 - 1;
    for _ in 0..16 {
        let x = from.x + (rand01(rng) - 0.5) * 16.0;
        let y = (from.y + (rand_int(rng, 16) as f32 - 8.0))
            .clamp(min_y as f32, max_y as f32);
        let z = from.z + (rand01(rng) - 0.5) * 16.0;
        if let Some(feet) = valid_teleport(
            world,
            x,
            y,
            z,
            crate::physics::PLAYER_WIDTH,
            crate::physics::PLAYER_HEIGHT,
        ) {
            return Some(Vector3::new(x, feet, z));
        }
    }
    None
}

/// `EnderMan.teleportTowards(Entity)` (EnderMan.java:260-268) : 16 blocs vers
/// la cible, ±4 en X/Z et ±8 en Y autour de ce point.
pub fn teleport_towards_destination(
    world: &World,
    from: Vector3<f32>,
    target: Vector3<f32>,
    width: f32,
    height: f32,
    rng: &mut u32,
) -> Option<Vector3<f32>> {
    let mut dir = from - target;
    let len = dir.magnitude();
    if len < 1.0e-4 {
        return None;
    }
    dir /= len;
    let x = from.x + (rand01(rng) - 0.5) * 8.0 - dir.x * 16.0;
    let y = from.y + (rand_int(rng, 16) as f32 - 8.0) - dir.y * 16.0;
    let z = from.z + (rand01(rng) - 0.5) * 8.0 - dir.z * 16.0;
    valid_teleport(world, x, y, z, width, height).map(|feet| Vector3::new(x, feet, z))
}

// ── Explosion du creeper ────────────────────────────────────────────────────

/// Dégâts d'explosion sur le joueur — `Explosion.java:186-198` :
/// `d12 = dist / (2·r)`, `d10 = (1 − d12) × visibilité`, dégâts =
/// `(int)((d10² + d10)/2 × 7 × 2r + 1)`. La visibilité (`getSeenPercent`,
/// l. 90) vaut 1 ici : pas d'occlusion de bloc modélisée — documenté.
pub fn explosion_damage(center: Vector3<f32>, player: &PlayerPhysics, radius: f32) -> f32 {
    let dist = Vector3::new(
        player.position.x - center.x,
        player.position.y - center.y,
        player.position.z - center.z,
    )
    .magnitude();
    let f2 = radius * 2.0;
    let d12 = dist / f2;
    if d12 > 1.0 {
        return 0.0;
    }
    let d10 = 1.0 - d12;
    let raw = (d10 * d10 + d10) / 2.0 * 7.0 * f2 + 1.0;
    (raw as i32) as f32 // `(int)` Java : troncature vers zéro.
}

// ── Slime / MagmaCube ───────────────────────────────────────────────────────

/// `Slime.getJumpDelay()` (Slime.java:149-151) : `rand(20) + 10` ; divisé par
/// 3 en attaque (`SlimeMoveControl`, l. 458-463) ; × 4 pour le magma cube
/// (`MagmaCube.getJumpDelay`, MagmaCube.java:60-62).
pub fn slime_jump_delay(rng: &mut u32, magma: bool, aggressive: bool) -> i32 {
    let base = rand_int(rng, 20) as i32 + 10;
    let base = if aggressive { base / 3 } else { base };
    if magma {
        base * 4
    } else {
        base
    }
}

/// `LivingEntity.getJumpPower()` (LivingEntity.java:1941-1943) : 0.42 ;
/// `MagmaCube.jumpFromGround` (MagmaCube.java:64-68) ajoute `taille × 0.1`.
pub fn slime_jump_power(magma: bool, size: i32) -> f32 {
    let base = 0.42;
    if magma {
        base + size as f32 * 0.1
    } else {
        base
    }
}

/// `Slime.setSize` (Slime.java:1784-1791) : `MOVEMENT_SPEED = 0.2 + 0.1·taille`.
pub fn slime_speed(size: i32) -> f32 {
    0.2 + 0.1 * size as f32
}

/// `Slime.setSize` (Slime.java:1784-1791) : `ATTACK_DAMAGE = taille` ;
/// `MagmaCube.getAttackDamage` (MagmaCube.java:82-84) : +2.
pub fn slime_attack_damage(magma: bool, size: i32) -> f32 {
    let dmg = size as f32;
    if magma {
        dmg + 2.0
    } else {
        dmg
    }
}

/// `Slime.getDimensions` (Slime.java:200-202) : dimensions × `0.255·taille`
/// (appliqué aux dimensions `EntityType` du registre, 2.04).
pub fn slime_scale(size: i32) -> f32 {
    0.255 * size as f32
}

// ── Vitesses et portées par mob (constructeurs des buts) ────────────────────

/// Multiplicateur de vitesse de `PanicGoal` (constructeurs, cf. commentaires).
pub fn panic_speed(kind: MobKind) -> f32 {
    match kind {
        MobKind::Cow | MobKind::Mooshroom => 2.0, // Cow.java:40
        MobKind::Chicken => 1.4,                  // Chicken.java:55
        MobKind::Sheep => 1.25,                   // Sheep.java:110
        MobKind::Pig => 1.25,                     // Pig.java:61
        MobKind::Rabbit => 2.2,                   // Rabbit.java:94 (RabbitPanicGoal)
        MobKind::Strider => 1.65,                 // Strider.java:150
        MobKind::TraderLlama => 2.0,              // TraderLlama.java:55
        MobKind::Llama => 1.2,                    // Llama.java:118
        MobKind::Horse | MobKind::Donkey | MobKind::Mule => 1.2, // AbstractHorse.java:147
        MobKind::SkeletonHorse | MobKind::ZombieHorse => 1.2, // AbstractHorse.java:147
        MobKind::Fox => 2.2,                      // Fox.java:341 (FoxPanicGoal)
        MobKind::Panda => 2.0,                    // Panda.java:578
        MobKind::Turtle => 1.2,                   // Turtle.java:946 (TurtlePanicGoal)
        MobKind::PolarBear => 2.0,                // PolarBear.java:322 (PolarBearPanicGoal)
        MobKind::WanderingTrader => 0.5,          // WanderingTrader.java:73
        MobKind::Parrot => 1.25,                  // Parrot.java:618
        MobKind::Cat => 1.5,                      // Cat.java:101
        MobKind::Wolf => 1.5,                     // Wolf.java:100 (WolfPanicGoal)
        _ => 1.2,                                 // AbstractHorse.java:147 (défaut)
    }
}

/// Multiplicateur de `FollowParentGoal` (constructeurs).
pub fn follow_parent_speed(kind: MobKind) -> f32 {
    match kind {
        MobKind::Cow | MobKind::Mooshroom => 1.25, // Cow.java:253
        MobKind::Chicken => 1.1,                   // Chicken.java:212
        MobKind::Pig => 1.1,                       // Pig.java:664
        MobKind::Sheep => 1.1,                     // Sheep.java:828
        MobKind::Strider => 1.0,                   // Strider.java:1851
        MobKind::Llama | MobKind::TraderLlama => 1.0, // Llama.java:420
        MobKind::Horse | MobKind::Donkey | MobKind::Mule => 1.0, // AbstractHorse.java:375
        MobKind::SkeletonHorse | MobKind::ZombieHorse => 1.0,
        MobKind::Fox => 1.25,       // Fox.java:357
        MobKind::Panda => 1.25,     // Panda.java:591
        MobKind::PolarBear => 1.25, // PolarBear.java:704
        MobKind::Bee => 1.25,       // Bee.java:91
        _ => 1.0,
    }
}

/// `(marche, sprint)` d'`AvoidEntityGoal` (constructeurs) : la vitesse sprint
/// s'applique quand l'entité évitée est à moins de 7 blocs
/// (AvoidEntityGoal.java:302-308).
pub fn avoid_speeds(kind: MobKind) -> (f32, f32) {
    match kind {
        // AbstractFish.java:88 — aussi Tadpole (extends AbstractFish).
        MobKind::Cod
        | MobKind::Salmon
        | MobKind::TropicalFish
        | MobKind::Pufferfish
        | MobKind::Tadpole => (1.6, 1.4),
        // SquidFleeGoal : `setWantedPosition(..., 3.0)` (Squid.java:51-54).
        MobKind::Squid | MobKind::GlowSquid => (3.0, 3.0),
        MobKind::Rabbit => (2.2, 2.2),  // Rabbit.java:787-789
        MobKind::Fox => (1.6, 1.4),     // Fox.java:343
        MobKind::Panda => (2.0, 2.0),   // Panda.java:582
        MobKind::Evoker => (0.6, 1.0),  // Evoker.java:1356
        MobKind::Ocelot | MobKind::Cat => (0.8, 1.33), // Ocelot/Cat AvoidEntityGoal<Player>
        _ => (1.0, 1.0),
    }
}

/// Portée d'activation d'`AvoidEntityGoal` (constructeurs).
pub fn avoid_range(kind: MobKind) -> f32 {
    match kind {
        MobKind::Fox => 16.0,    // Fox.java:343
        MobKind::Ocelot | MobKind::Cat => 16.0, // Ocelot/Cat AvoidEntityGoal<Player>
        _ => 8.0, // AbstractFish.java:88, Rabbit.java:787, Panda.java:582, Evoker.java:1356
    }
}

/// Spécification d'un `AvoidEntityGoal<T>` : classe cible, portée de
/// recherche (AABB `inflate(maxDist, 3, maxDist)`), prédicat et vitesses
/// marche/sprint.
///
/// Écarts documentés : conditions `isWorried()/canPerformAction()` du panda
/// sont désormais posées dans `Mob::goal_can_use` (`Goal::Avoid`) ; la
/// confiance/`isDefending()` du renard et `getStrength()` du lama face au loup
/// ne sont pas modélisées ; la fuite utilise les vitesses
/// déclarées ici et la cible active la plus proche par `TargetingConditions`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AvoidSpec {
    pub class: TargetClass,
    pub range: f32,
    pub predicate: TargetPredicate,
    pub walk_speed: f32,
    pub sprint_speed: f32,
}

const fn avoid(
    class: TargetClass,
    range: f32,
    predicate: TargetPredicate,
    walk_speed: f32,
    sprint_speed: f32,
) -> AvoidSpec {
    AvoidSpec {
        class,
        range,
        predicate,
        walk_speed,
        sprint_speed,
    }
}

const AVOID_FISH: &[AvoidSpec] = &[avoid(
    TargetClass::Player,
    8.0,
    TargetPredicate::Any,
    1.6,
    1.4,
)];

/// Rabbit.java:99-101 : joueur 8, loup 10, monstre 4 (vitesses 2.2/2.2) ;
/// désactivé pour le lapin tueur (variante EVIL).
const AVOID_RABBIT: &[AvoidSpec] = &[
    avoid(TargetClass::Player, 8.0, TargetPredicate::Any, 2.2, 2.2),
    avoid(TargetClass::Wolf, 10.0, TargetPredicate::Any, 2.2, 2.2),
    avoid(TargetClass::Monster, 4.0, TargetPredicate::Any, 2.2, 2.2),
];

/// Fox.java:161-168 : joueur 16, loup non apprivoisé 8, ours polaire 8.
const AVOID_FOX: &[AvoidSpec] = &[
    avoid(TargetClass::Player, 16.0, TargetPredicate::Any, 1.6, 1.4),
    avoid(
        TargetClass::Wolf,
        8.0,
        TargetPredicate::UntamedWolf,
        1.6,
        1.4,
    ),
    avoid(TargetClass::Polarbear, 8.0, TargetPredicate::Any, 1.6, 1.4),
];

/// Panda.java:263-264 : joueur 8, monstre 4 (2.0/2.0) ; condition
/// `isWorried() && canPerformAction()` appliquée par `Goal::Avoid`.
const AVOID_PANDA: &[AvoidSpec] = &[
    avoid(TargetClass::Player, 8.0, TargetPredicate::Any, 2.0, 2.0),
    avoid(TargetClass::Monster, 4.0, TargetPredicate::Any, 2.0, 2.0),
];

/// Ocelot : joueur 16 (0.8/1.33), désactivé si `trusting`.
const AVOID_OCELOT: &[AvoidSpec] = &[avoid(
    TargetClass::Player,
    16.0,
    TargetPredicate::Any,
    0.8,
    1.33,
)];

/// Cat.java: `CatAvoidEntityGoal<Player>` 4 (16, 0.8/1.33), désactivé si
/// apprivoisé.
const AVOID_CAT: &[AvoidSpec] = &[avoid(
    TargetClass::Player,
    16.0,
    TargetPredicate::Any,
    0.8,
    1.33,
)];

/// Evoker.java:54 : joueur 8 (0.6/1.0).
const AVOID_EVOKER: &[AvoidSpec] = &[avoid(
    TargetClass::Player,
    8.0,
    TargetPredicate::Any,
    0.6,
    1.0,
)];

/// Wolf.java:103 : lama 24 (1.5/1.5), loups non apprivoisés seulement.
const AVOID_WOLF: &[AvoidSpec] = &[avoid(
    TargetClass::Llama,
    24.0,
    TargetPredicate::Any,
    1.5,
    1.5,
)];

/// Creeper.java:60-61 : ocelot 6, chat 6 (1.0/1.2).
const AVOID_CREEPER: &[AvoidSpec] = &[
    avoid(TargetClass::Ocelot, 6.0, TargetPredicate::Any, 1.0, 1.2),
    avoid(TargetClass::Cat, 6.0, TargetPredicate::Any, 1.0, 1.2),
];

/// AbstractSkeleton.java:70 : loup 6 (1.0/1.2).
const AVOID_SKELETON: &[AvoidSpec] = &[avoid(
    TargetClass::Wolf,
    6.0,
    TargetPredicate::Any,
    1.0,
    1.2,
)];

/// WanderingTrader.java:66-72 : zombi 8, évocateur 12, vindicateur 8, vex 8,
/// pilleur 15, illusionniste 12, zoglin 10 (0.5/0.5).
const AVOID_WANDERING_TRADER: &[AvoidSpec] = &[
    avoid(TargetClass::Zombie, 8.0, TargetPredicate::Any, 0.5, 0.5),
    avoid(TargetClass::Evoker, 12.0, TargetPredicate::Any, 0.5, 0.5),
    avoid(TargetClass::Vindicator, 8.0, TargetPredicate::Any, 0.5, 0.5),
    avoid(TargetClass::Vex, 8.0, TargetPredicate::Any, 0.5, 0.5),
    avoid(TargetClass::Pillager, 15.0, TargetPredicate::Any, 0.5, 0.5),
    avoid(TargetClass::Illusioner, 12.0, TargetPredicate::Any, 0.5, 0.5),
    avoid(TargetClass::Zoglin, 10.0, TargetPredicate::Any, 0.5, 0.5),
];

/// SquidFleeGoal : joueur 8, vitesse 3.0 (cible aquatique).
const AVOID_SQUID: &[AvoidSpec] = &[avoid(
    TargetClass::Player,
    8.0,
    TargetPredicate::Any,
    3.0,
    3.0,
)];

/// Liste ordonnée des `AvoidEntityGoal` enregistrés par l'espèce
/// (`registerGoals()` Java) : le premier qui trouve une cible gagne (même
/// priorité/drapeau `MOVE`).
pub fn avoid_specs(kind: MobKind) -> &'static [AvoidSpec] {
    match kind {
        MobKind::Cod
        | MobKind::Salmon
        | MobKind::TropicalFish
        | MobKind::Pufferfish
        | MobKind::Tadpole => AVOID_FISH,
        MobKind::Rabbit => AVOID_RABBIT,
        MobKind::Fox => AVOID_FOX,
        MobKind::Panda => AVOID_PANDA,
        MobKind::Cat => AVOID_CAT,
        MobKind::Ocelot => AVOID_OCELOT,
        MobKind::Evoker => AVOID_EVOKER,
        MobKind::Wolf => AVOID_WOLF,
        MobKind::Creeper => AVOID_CREEPER,
        MobKind::Skeleton | MobKind::Stray | MobKind::WitherSkeleton => AVOID_SKELETON,
        MobKind::WanderingTrader => AVOID_WANDERING_TRADER,
        MobKind::Squid | MobKind::GlowSquid => AVOID_SQUID,
        _ => &[],
    }
}

/// Vitesses `(marche, sprint)` de la spécification d'évitement.
pub fn avoid_speeds_for(_kind: MobKind, spec: AvoidSpec) -> (f32, f32) {
    (spec.walk_speed, spec.sprint_speed)
}

/// Vitesse verticale initiale de `LeapAtTargetGoal` (`yd` du constructeur).
pub fn leap_velocity(kind: MobKind) -> f32 {
    match kind {
        MobKind::Cat | MobKind::Ocelot => 0.3, // Cat.java:176, Ocelot.java:539
        _ => 0.4,                              // Spider.java:1805, Wolf.java:991, Fox.java:360
    }
}

/// Multiplicateur de `TemptGoal` (constructeurs ; le blé est le seul item du
/// moteur, cf. `breeding`).
pub fn tempt_speed(kind: MobKind) -> f32 {
    match kind {
        MobKind::Cow | MobKind::Mooshroom => 1.25, // Cow.java:252
        MobKind::Sheep => 1.1,                     // Sheep.java:827
        MobKind::Chicken => 1.0,                   // Chicken.java:211
        MobKind::Pig => 1.2,                       // Pig.java:662
        MobKind::Rabbit => 1.0,                    // Rabbit.java:786
        MobKind::Cat | MobKind::Ocelot => 0.6,     // Cat.java:167, Ocelot.java:536
        MobKind::Bee => 1.25,                      // Bee.java:88
        MobKind::Turtle => 1.1,                    // Turtle.java:949
        MobKind::Strider => 1.4,                   // Strider.java:1848
        MobKind::Llama | MobKind::TraderLlama => 1.25, // Llama.java:419
        MobKind::Horse | MobKind::Donkey | MobKind::Mule => 1.25, // AbstractHorse.java:388
        MobKind::Panda => 1.0,                     // Panda.java:581
        _ => 1.25,                                 // défaut moteur (P5c)
    }
}

/// Multiplicateur de `BreedGoal` (constructeurs) / `AnimalMakeLove` (Brain).
pub fn breed_speed(kind: MobKind) -> f32 {
    match kind {
        MobKind::Cat | MobKind::Ocelot | MobKind::Rabbit => 0.8, // Cat.java:178, Ocelot.java:541, Rabbit.java:785
        // `HoglinAi.java:73` : `new AnimalMakeLove(EntityType.HOGLIN, 0.6F)`.
        MobKind::Hoglin => 0.6,
        // `AxolotlAi.java:74` : `AnimalMakeLove(AXOLOTL, 0.2F)`.
        MobKind::Axolotl => 0.2,
        _ => 1.0, // Cow.java:251, Chicken.java:210, Pig.java:661, Sheep.java:826, Wolf.java:994, Fox.java:342, Panda.java:579, Bee.java:87, Turtle.java:947, Strider.java:1847, Llama.java:418, AbstractHorse.java:374
    }
}

/// Portée de poursuite `FOLLOW_RANGE` (`Mob.createMobAttributes`,
/// Mob.java:1072 : 16 par défaut) — utilisée pour l'acquisition de cible.
pub fn follow_range(kind: MobKind) -> f32 {
    match kind {
        MobKind::Enderman => 64.0, // EnderMan.java:109
        MobKind::Blaze => 48.0,    // Blaze.java:1199
        MobKind::Zombie
        | MobKind::Husk
        | MobKind::Drowned
        | MobKind::ZombieVillager
        | MobKind::ZombifiedPiglin => 35.0, // Zombie.java:2068
        MobKind::Pillager => 32.0, // Pillager.java:1613
        MobKind::Ravager => 32.0,  // Ravager.java:1664
        MobKind::PolarBear => 20.0, // PolarBear.java:716
        MobKind::Llama | MobKind::TraderLlama => 40.0, // Llama.java:131
        // Ghast : `createAttributes` ajoute `FOLLOW_RANGE` 100
        // (Ghast.java:93) ; le tir reste à 64 blocs (`d² < 4096`).
        MobKind::Ghast => 100.0,
        MobKind::Vex => 16.0,
        // Bee : `FOLLOW_RANGE` 48 (Bee.java:526) ; Wither 40
        // (WitherBoss.java:462).
        MobKind::Bee => 48.0,
        MobKind::Wither => 40.0,
        MobKind::Vindicator => 12.0, // Vindicator.java:1953
        MobKind::Evoker => 12.0,   // Evoker.java:1370
        MobKind::Illusioner => 18.0, // Illusioner.java:78
        _ => 16.0,
    }
}

/// Portée de `LookAtPlayerGoal` (constructeurs ; 8.0 par défaut).
pub fn look_at_player_range(kind: MobKind) -> f32 {
    match kind {
        MobKind::Fox => 24.0,                                     // Fox.java:363
        MobKind::Pillager => 15.0,                                // Pillager.java:1604
        MobKind::Cat | MobKind::Ocelot | MobKind::Rabbit => 10.0, // Cat.java:180, Ocelot.java:543, Rabbit.java:792
        MobKind::Evoker | MobKind::Vindicator => 3.0, // Evoker.java:1361, Vindicator.java:1939
        MobKind::Cow
        | MobKind::Mooshroom
        | MobKind::Chicken
        | MobKind::Pig
        | MobKind::Sheep
        | MobKind::Horse
        | MobKind::Donkey
        | MobKind::Mule
        | MobKind::SkeletonHorse
        | MobKind::ZombieHorse
        | MobKind::Llama
        | MobKind::TraderLlama
        | MobKind::PolarBear
        | MobKind::SnowGolem
        | MobKind::IronGolem
        | MobKind::Dolphin
        | MobKind::Ravager => 6.0,
        _ => 8.0, // Blaze.java:1192, Spider.java:1808, Zombie.java:2051, Guardian.java:1440…
    }
}

/// `LookAtPlayerGoal.onlyHorizontal` (constructeur `Shulker.java` :
/// `new LookAtPlayerGoal(this, Player.class, 8.0F, 0.02F, true)`) : seul le
/// shulker vise le lacet du joueur sans incliner la tête (cible à la hauteur
/// des yeux du mob).
pub const fn look_at_player_only_horizontal(kind: MobKind) -> bool {
    matches!(kind, MobKind::Shulker)
}

/// `Mob.getMaxHeadYRot()` (Mob.java:768, défaut 75°) : écart maximal entre
/// `yHeadRot` et `yBodyRot` (degrés) appliqué par `LookControl`/
/// `BodyRotationControl` (`Mth.rotateIfNecessary`).
pub const fn max_head_yaw(kind: MobKind) -> f32 {
    match kind {
        MobKind::Ravager => 45.0,  // Ravager.java:111
        MobKind::Shulker => 180.0, // Shulker.java:491
        MobKind::Frog => 5.0,      // Frog.java:124
        MobKind::Camel => 30.0,    // Camel.java:505
        MobKind::Axolotl => 1.0,   // Axolotl.java:303
        MobKind::Sniffer => 50.0,  // Sniffer.java:387
        MobKind::Goat => 15.0,     // Goat.java:177
        MobKind::Dolphin => 1.0,   // Dolphin.java:196
        _ => 75.0,
    }
}

/// `Mob.getHeadRotSpeed()` (Mob.java:772, défaut 10°/tick) : vitesse de
/// rotation de `yHeadRot` vers la cible du `LookControl` quand un but ne
/// fournit pas sa propre vitesse (`LookAtPlayerGoal`, `RandomLookAroundGoal`,
/// `LookControl.setLookAt(x, y, z)`).
pub const fn head_rot_speed(kind: MobKind) -> f32 {
    match kind {
        MobKind::Frog => 35.0, // Frog.java:120
        _ => 10.0,
    }
}

/// Portée du second `LookAtPlayerGoal(this, Mob.class, ...)` (Illagers,
/// Vex, Ravager, marchand errant) et des variantes ciblant une sous-classe
/// précise : 15 pour le Pillager (Pillager.java:72), 12 pour le Gardien
/// (`LookAtPlayerGoal(this, Guardian.class, 12.0F, 0.01F)`,
/// Guardian.java:81), 8 pour tous les autres (Vex.java:95,
/// Vindicator.java:75, Evoker.java:60, Ravager.java:71, Illusioner.java:70,
/// WanderingTrader.java:79, Strider.java:160).
pub fn look_at_mob_range(kind: MobKind) -> f32 {
    match kind {
        MobKind::Pillager => 15.0,
        MobKind::Guardian | MobKind::ElderGuardian => 12.0,
        _ => 8.0,
    }
}

/// Vitesse de `MoveTowardsRestrictionGoal` : `0.35` pour le marchand errant
/// (WanderingTrader.java:76), `1.0` pour le Blaze (Blaze.java:44) et le
/// Gardien (Guardian.java:75).
pub fn move_towards_restriction_speed(kind: MobKind) -> f32 {
    match kind {
        MobKind::WanderingTrader => 0.35,
        _ => 1.0,
    }
}

/// Probabilité par tick de sélecteur de `LookAtPlayerGoal<Mob>` : défaut
/// `0.02F` (`LookAtPlayerGoal.DEFAULT_PROBABILITY`) ; la variante
/// `LookAtPlayerGoal<Guardian>(12.0F, 0.01F)` (Guardian.java:81) passe
/// `0.01F`.
pub fn look_at_mob_probability(kind: MobKind) -> f32 {
    match kind {
        MobKind::Guardian | MobKind::ElderGuardian => 0.01,
        _ => 0.02,
    }
}

/// Probabilité par tick de sélecteur de `LookAtPlayerGoal`
/// (`LookAtPlayerGoal.DEFAULT_PROBABILITY = 0.02F`, LookAtPlayerGoal.java:20) ;
/// surchargée à `1.0F` par `Pillager` (Pillager.java:71), `Vex`
/// (Vex.java:94), `Vindicator` (Vindicator.java:74), `Evoker`
/// (Evoker.java:59) et `Illusioner` (Illusioner.java:69).
pub fn look_at_player_probability(kind: MobKind) -> f32 {
    match kind {
        MobKind::Pillager
        | MobKind::Vex
        | MobKind::Vindicator
        | MobKind::Evoker
        | MobKind::Illusioner => 1.0,
        _ => 0.02,
    }
}

/// Vitesse absolue de nage (blocs/tick) : `FishSwimGoal` =
/// `RandomSwimmingGoal(1.0)` (AbstractFish.java:190) ; le calmar applique un
/// vecteur `(cos×0.2, −0.1..0.1, sin×0.2)` (Squid.java:287-290) → 0.2.
pub fn swim_speed(kind: MobKind) -> f32 {
    match kind {
        MobKind::Squid | MobKind::GlowSquid => 0.2,
        _ => kind.speed(),
    }
}

/// Intervalle de re-choix de cible de nage (ticks) : poissons 40
/// (AbstractFish.java:190), dauphin 10 (Dolphin.java:294), calmar 50
/// (Squid.java:286).
pub fn swim_interval(kind: MobKind) -> i32 {
    match kind {
        MobKind::Squid | MobKind::GlowSquid => 50,
        MobKind::Dolphin => 10,
        _ => 40,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::{BLOCK_AIR, BLOCK_OAK_DOOR, BLOCK_STONE};

    /// Sol de pierre à y=299 sur 32×32 (4 chunks), au-dessus du terrain généré.
    fn flat_world() -> World {
        let mut world = World::with_seed(21);
        for cx in 0..=1 {
            for cz in 0..=1 {
                world.get_or_create_chunk(cx, cz);
            }
        }
        for x in 0..32 {
            for z in 0..32 {
                world.set_block_world(x, 299, z, BLOCK_STONE);
                for y in 300..=305 {
                    world.set_block_world(x, y, z, BLOCK_AIR);
                }
            }
        }
        world
    }

    /// `EnderMan.isLookingAtMe` : le joueur qui pointe ses yeux vers les yeux
    /// de l'enderman est détecté, un regard à côté non (EnderMan.java:200-210).
    #[test]
    fn regard_vers_les_yeux() {
        let world = flat_world();
        let mob_eye = Vector3::new(8.5, 302.465, 8.5);
        let mut player = PlayerPhysics::new(Point3::new(14.5, 300.0, 8.5));
        // Regarde vers l'ouest (−X) et précisément vers les yeux (2.9 de haut).
        let pe = Vector3::new(
            player.position.x,
            player.position.y + crate::physics::PLAYER_EYE_HEIGHT,
            player.position.z,
        );
        let dy = mob_eye.y - pe.y;
        let dxz = ((mob_eye.x - pe.x).powi(2) + (mob_eye.z - pe.z).powi(2)).sqrt();
        player.camera.yaw = 180.0;
        player.camera.pitch = -dy.atan2(dxz).to_degrees();
        assert!(
            is_looking_at(&world, mob_eye, &player),
            "regard dans l'axe des yeux"
        );
        player.camera.yaw = 0.0; // regarde à l'opposé
        assert!(!is_looking_at(&world, mob_eye, &player));
        // Distance : le seuil `1 - 0.025/d` tolère le bruit près des yeux.
        player.camera.pitch = 0.0;
        let near_eye = Vector3::new(14.5 + 0.05, 301.62, 8.5);
        assert!(is_looking_at(&world, near_eye, &player));
    }

    /// `has_line_of_sight` : un mur plein coupe la vue, une porte ouverte ou
    /// l'air la laisse passer (`Level.clip`/`Entity.hasLineOfSight`).
    #[test]
    fn ligne_de_vue_bloquee_par_un_mur() {
        let mut world = flat_world();
        let eye = |x: f32, z: f32| Vector3::new(x, 301.6, z);
        let from = eye(2.5, 8.5);
        let to = eye(14.5, 8.5);
        assert!(has_line_of_sight(&world, from, to), "ciel dégagé");

        for y in 300..=302 {
            for z in 0..16 {
                world.set_block_world(8, y, z, BLOCK_STONE);
            }
        }
        assert!(!has_line_of_sight(&world, from, to), "mur plein devant");

        // Au-dessus du mur (3 blocs de haut, yeux à 301.6) : la vue passe.
        let above = Vector3::new(2.5, 303.6, 8.5);
        let above_to = Vector3::new(14.5, 303.6, 8.5);
        assert!(has_line_of_sight(&world, above, above_to));

        // Porte fermée : opaque ; ouverte : transparente.
        let mut door_world = flat_world();
        let door = crate::world::block::state_with(
            BLOCK_OAK_DOOR,
            &[("half", "lower"), ("facing", "east"), ("open", "false")],
        )
        .unwrap();
        let door_upper = crate::world::block::state_with(
            BLOCK_OAK_DOOR,
            &[("half", "upper"), ("facing", "east"), ("open", "false")],
        )
        .unwrap();
        door_world.set_state_world(8, 300, 8, door);
        door_world.set_state_world(8, 301, 8, door_upper);
        let door_from = Vector3::new(6.5, 301.5, 8.5);
        let door_to = Vector3::new(10.5, 301.5, 8.5);
        assert!(!has_line_of_sight(&door_world, door_from, door_to));
        let open = crate::world::block::state_with_over(door, &[("open", "true")]).unwrap();
        let open_upper =
            crate::world::block::state_with_over(door_upper, &[("open", "true")]).unwrap();
        door_world.set_state_world(8, 300, 8, open);
        door_world.set_state_world(8, 301, 8, open_upper);
        assert!(has_line_of_sight(&door_world, door_from, door_to));
    }

    /// `random_teleport_destination` : ±32 blocs, atterrit sur un sol valide
    /// (EnderMan.java:249-258, LivingEntity.java:3030-3070).
    #[test]
    fn teleportation_aleatoire_32_blocs() {
        let world = flat_world();
        let from = Vector3::new(16.0, 300.0, 16.0);
        let mut rng = 0xC0FFEEu32;
        let mut landed = 0;
        for _ in 0..64 {
            if let Some(dest) = random_teleport_destination(&world, from, 0.6, 2.9, &mut rng) {
                landed += 1;
                assert!((dest.x - from.x).abs() <= 32.0 + 1.0, "x={}", dest.x);
                assert!((dest.z - from.z).abs() <= 32.0 + 1.0, "z={}", dest.z);
                // Le scan vers le bas pose les pieds sur le sol de pierre (299).
                assert!((dest.y - 300.0).abs() < 1e-3, "y={}", dest.y);
            }
        }
        assert!(landed > 0, "au moins une destination valide attendue");
    }

    /// `teleport_towards_destination` : se rapproche de la cible de ~16 blocs.
    #[test]
    fn teleportation_vers_la_cible() {
        let world = flat_world();
        let from = Vector3::new(2.0, 300.0, 2.0);
        let target = Vector3::new(26.0, 300.0, 2.0);
        let mut rng = 0xABCDu32;
        let mut moved_closer = false;
        for _ in 0..32 {
            if let Some(dest) =
                teleport_towards_destination(&world, from, target, 0.6, 2.9, &mut rng)
            {
                let before = (from - target).magnitude();
                let after = (dest - target).magnitude();
                assert!(after < before, "doit se rapprocher : {before} → {after}");
                moved_closer = true;
            }
        }
        assert!(moved_closer);
    }

    /// Formule d'explosion (Explosion.java:186-198) : décroît avec la
    /// distance, nulle au-delà de `2 × rayon`, tronquée (cast `(int)`).
    #[test]
    fn degats_explosion_formule_vanilla() {
        let center = Vector3::new(0.0, 300.0, 0.0);
        let player = PlayerPhysics::new(Point3::new(0.0, 300.0, 0.0));
        let point_blank = explosion_damage(center, &player, 3.0);
        // d10 = 1 → (1+1)/2 × 7 × 6 + 1 = 43.
        assert!((point_blank - 43.0).abs() < 1e-3, "{point_blank}");
        let player_mid = PlayerPhysics::new(Point3::new(1.5, 300.0, 0.0));
        // d12 = 1.5/6 = 0.25, d10 = 0.75 → (0.5625+0.75)/2×42+1 = 28.58 → 28.
        assert_eq!(explosion_damage(center, &player_mid, 3.0), 28.0);
        let player_far = PlayerPhysics::new(Point3::new(6.0, 300.0, 0.0));
        // d12 = 1.0 → `d12 <= 1` (Java) : 1 dégât à la limite exacte du rayon.
        assert_eq!(explosion_damage(center, &player_far, 3.0), 1.0);
        let player_out = PlayerPhysics::new(Point3::new(6.1, 300.0, 0.0));
        assert_eq!(explosion_damage(center, &player_out, 3.0), 0.0);
    }

    /// Helpers slime : formules de `Slime.setSize` / `getJumpDelay` et
    /// `MagmaCube`.
    #[test]
    fn helpers_slime() {
        assert_eq!(slime_speed(4), 0.6); // 0.2 + 0.4 (Slime.java:1785)
        assert_eq!(slime_speed(1), 0.3);
        assert_eq!(slime_attack_damage(false, 4), 4.0); // taille (Slime.java:1786)
        assert_eq!(slime_attack_damage(true, 4), 6.0); // +2 (MagmaCube.java:82-84)
        assert!((slime_scale(4) - 1.02).abs() < 1e-6); // 0.255 × 4 (Slime.java:200-202)
        assert!((slime_jump_power(false, 4) - 0.42).abs() < 1e-6); // LivingEntity.java:1942
        assert!((slime_jump_power(true, 4) - 0.82).abs() < 1e-6); // + 0.4 (MagmaCube.java:64-68)
        let mut rng = 7u32;
        for _ in 0..64 {
            let d = slime_jump_delay(&mut rng, false, false);
            assert!((10..=29).contains(&d), "{d}"); // rand(20)+10
            let dm = slime_jump_delay(&mut rng, true, true);
            assert!(dm >= 12 && dm <= 116, "{dm}"); // (rand(20)+10)/3 × 4
        }
    }

    /// Cible aléatoire atteignable : terrain sec pour l'errance, cible dans
    /// l'eau pour la nage.
    #[test]
    fn cibles_aleatoires_par_type_de_terrain() {
        let mut world = flat_world();
        // Piscine de 3 blocs de profondeur à l'est.
        for x in 18..28 {
            for z in 12..20 {
                for y in 296..=299 {
                    world.set_block_world(x, y, z, BLOCK_WATER);
                }
            }
        }
        let from = Vector3::new(8.5, 300.0, 8.5);
        let mut rng = 42u32;
        let land = pick_random_target(&world, from, 0.9, 1.4, &mut rng, 10.0, 4.0, 0, 8, false);
        assert!(land.is_some(), "cible terrestre attendue");
        let land = land.unwrap();
        assert_ne!(
            world.get_block_world(
                land.x.floor() as i32,
                land.y.floor() as i32,
                land.z.floor() as i32
            ),
            BLOCK_WATER
        );

        let water = pick_random_target(
            &world,
            Vector3::new(20.0, 299.0, 15.0),
            0.5,
            0.3,
            &mut rng,
            10.0,
            1.0,
            0,
            10,
            true,
        );
        assert!(water.is_some(), "cible aquatique attendue");
        let water = water.unwrap();
        let feet = world.get_block_world(
            water.x.floor() as i32,
            water.y.floor() as i32,
            water.z.floor() as i32,
        );
        assert_eq!(feet, BLOCK_WATER);
    }

    /// `pick_random_target_away` : la cible s'éloigne du point évité
    /// (AvoidEntityGoal.java:278-286).
    #[test]
    fn cible_a_l_oppose() {
        let world = flat_world();
        let from = Vector3::new(16.5, 300.0, 16.5);
        let threat = Vector3::new(10.5, 300.0, 16.5);
        let mut rng = 99u32;
        let target =
            pick_random_target_away(&world, from, threat, 0.9, 1.4, &mut rng, 16.0, 7, 10, false);
        assert!(target.is_some());
        let target = target.unwrap();
        assert!(
            (target - threat).magnitude2() >= (from - threat).magnitude2(),
            "la cible doit être plus loin de la menace"
        );
    }

    /// Vitesses/portées citées : quelques valeurs Vanilla ponctuelles.
    #[test]
    fn vitesses_par_mob_vanilla() {
        assert_eq!(panic_speed(MobKind::Cow), 2.0);
        assert_eq!(panic_speed(MobKind::WanderingTrader), 0.5);
        assert_eq!(tempt_speed(MobKind::Cat), 0.6);
        assert_eq!(follow_range(MobKind::Enderman), 64.0);
        assert_eq!(follow_range(MobKind::Zombie), 35.0);
        assert_eq!(look_at_player_range(MobKind::Fox), 24.0);
        assert_eq!(avoid_speeds(MobKind::Evoker), (0.6, 1.0));
        assert_eq!(avoid_speeds(MobKind::Squid), (3.0, 3.0));
        assert_eq!(avoid_speeds(MobKind::Ocelot), (0.8, 1.33));
        assert_eq!(avoid_range(MobKind::Ocelot), 16.0);
        assert_eq!(leap_velocity(MobKind::Cat), 0.3);
        assert_eq!(swim_interval(MobKind::Dolphin), 10);
        assert_eq!(swim_speed(MobKind::Squid), 0.2);
        // `HoglinAi.java:73` : `AnimalMakeLove(HOGLIN, 0.6F)`.
        assert_eq!(breed_speed(MobKind::Hoglin), 0.6);
        // `createAttributes` : FOLLOW_RANGE 100 Ghast (Ghast.java:93),
        // 48 Bee (Bee.java:526), 40 Wither (WitherBoss.java:462).
        assert_eq!(follow_range(MobKind::Ghast), 100.0);
        assert_eq!(follow_range(MobKind::Bee), 48.0);
        assert_eq!(follow_range(MobKind::Wither), 40.0);
    }

    /// Positions aléatoires de vol (`HoverRandomPos`, `AirAndWaterRandomPos`,
    /// `ParrotWanderGoal.getTreePos`, `WaterAvoidingRandomFlyingGoal`).
    #[test]
    fn positions_de_vol_hover_air_et_arbre() {
        assert!(crate::minecraft_data::init(), "données requises");
        let mut world = flat_world();
        let from = Vector3::new(16.5, 303.0, 16.5);
        let mut rng = 0x5EEDu32;
        let target = hover_random_pos(
            &world,
            MobKind::Parrot,
            from,
            &mut rng,
            8,
            7,
            1.0,
            0.0,
            std::f32::consts::FRAC_PI_2,
            3,
            1,
        )
        .expect("HoverRandomPos doit trouver une cible");
        assert!(target.y >= 299.0 && target.y <= 312.0, "y={}", target.y);
        let (tx, ty, tz) = (
            target.x.floor() as i32,
            target.y.floor() as i32,
            target.z.floor() as i32,
        );
        assert_ne!(world.get_block_world(tx, ty, tz), BLOCK_WATER);
        assert!(!is_solid_at(&world, (tx, ty, tz)));
        assert!(
            air_and_water_random_pos(
                &world,
                MobKind::Bee,
                from,
                &mut rng,
                8,
                4,
                -2,
                1.0,
                0.0,
                std::f32::consts::FRAC_PI_2,
            )
            .is_some(),
            "AirAndWaterRandomPos"
        );

        // Arbre : case vide au-dessus de feuilles.
        let leaves = crate::minecraft_data::id_by_name("oak_leaves").expect("oak_leaves");
        world.set_block_world(18, 302, 16, leaves);
        world.set_block_world(18, 303, 16, BLOCK_AIR);
        world.set_block_world(18, 304, 16, BLOCK_AIR);
        let tree = parrot_tree_pos(&world, from).expect("arbre");
        assert_eq!(tree, Vector3::new(18.5, 303.0, 16.5));

        // Déterminisme : même graine → même cible (avion/land/air).
        let mut a = 42u32;
        let mut b = 42u32;
        assert_eq!(
            water_avoiding_random_flying_target(
                &world,
                MobKind::Wither,
                from,
                false,
                0.0,
                &mut a
            ),
            water_avoiding_random_flying_target(
                &world,
                MobKind::Wither,
                from,
                false,
                0.0,
                &mut b
            )
        );
        let mut a = 7u32;
        let mut b = 7u32;
        assert_eq!(
            land_random_pos(&world, MobKind::Parrot, from, &mut a, 10, 7),
            land_random_pos(&world, MobKind::Parrot, from, &mut b, 10, 7)
        );
    }
}
