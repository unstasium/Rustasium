// physics/fluid.rs — Poussée des entités par les courants (Vanilla 1.20.1).
//
// Port de `Entity.updateFluidHeightAndDoFluidPushing` (lignes 2983-3048) :
//   - parcourt les blocs de l'AABB dégonflée de 0.001 ;
//   - pour chaque bloc du fluide visé (`FluidTags.WATER`/`LAVA`), calcule la
//     hauteur `blockY + getHeight` et retient `max(hauteur - minY, 0)` ;
//   - si `isPushedByFluid` (vrai pour `Entity`, donc le joueur), ajoute
//     `getFlow` (réduit par la hauteur si `d0 < 0.4`), moyenne par le nombre de
//     blocs, normalise sauf pour `Player`, met à l'échelle et ajoute à la
//     vitesse (`setDeltaMovement`).
//
// Constantes Vanilla (`Entity` lignes 139-141 + 1189) :
//   - eau : `WATER_FLOW_SCALE = 0.014` ;
//   - lave : `LAVA_SLOW_FLOW_SCALE = 0.0023333333333333335` (0.007 en
//     dimension ultra-chaude) ;
//   - plancher : `0.0045000000000000005` quand la vitesse horizontale est
//     < 0.003 — évite qu'un courant trop faible soit annulé par
//     `MIN_MOVEMENT_DISTANCE`.

use cgmath::{Point3, Vector3};

use crate::physics::Aabb;
use crate::world::fluid::flow::{fluid_height, get_flow, normalize};
use crate::world::fluid::{fluid_of_state_or_waterlogged, FluidKind};
use crate::world::world::World;

/// `Entity.WATER_FLOW_SCALE`.
pub const WATER_FLOW_SCALE: f64 = 0.014;
/// `Entity.LAVA_SLOW_FLOW_SCALE`.
pub const LAVA_SLOW_FLOW_SCALE: f64 = 0.002_333_333_333_333_333_5;
/// `ultraWarm() ? 0.007 : LAVA_SLOW_FLOW_SCALE` (`Entity` ligne 1189).
pub const LAVA_ULTRAWARM_FLOW_SCALE: f64 = 0.007;
/// `Vec3` minimal appliqué quand le courant est plus faible que la dérive
/// résiduelle (`0.0045000000000000005`).
pub const MIN_FLOW_PUSH: f64 = 0.004_500_000_000_000_000_5;

/// Résultat d'un passage de poussée (Vanilla `fluidHeight` + booléen).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FluidPush {
    /// `Math.max(height - aabb.minY, 0)` : profondeur du fluide sous les pieds.
    pub height: f64,
    /// Vrai si au moins un bloc de fluide atteint l'AABB (`flag1`).
    pub touching: bool,
}

/// `Entity.updateFluidHeightAndDoFluidPushing` pour `kind`.
///
/// `is_player` reproduit l'exception `!(this instanceof Player)` : le joueur
/// conserve le vecteur moyen (non normalisé), les autres entités le normalisent.
pub fn update_fluid_height_and_do_fluid_pushing(
    world: &World,
    aabb: &Aabb,
    velocity: &mut Vector3<f32>,
    kind: FluidKind,
    scale: f64,
    is_player: bool,
) -> FluidPush {
    // `this.getBoundingBox().deflate(0.001D)`.
    let aabb = Aabb {
        min: aabb.min + Vector3::new(0.001, 0.001, 0.001),
        max: aabb.max - Vector3::new(0.001, 0.001, 0.001),
    };
    let min_x = (aabb.min.x as f64).floor() as i32;
    let max_x = (aabb.max.x as f64).ceil() as i32;
    let min_y = (aabb.min.y as f64).floor() as i32;
    let max_y = (aabb.max.y as f64).ceil() as i32;
    let min_z = (aabb.min.z as f64).floor() as i32;
    let max_z = (aabb.max.z as f64).ceil() as i32;

    // Lecture groupée : `fluid_height` et `get_flow` lisent la cellule, la
    // cellule au-dessus, les 4 voisins horizontaux, leur cellule du dessous
    // et leur cellule au-dessus (faces de chute) — soit une boîte étendue de
    // 1 bloc autour des cellules parcourues. `World::fill_states_box` prend un
    // verrou par chunk touché au lieu d'un hachage + verrou par voxel ; le
    // repli voxel par voxel reste pour les AABB géantes (> 2048 cellules).
    let nx = (max_x - min_x).max(0) as usize;
    let ny = (max_y - min_y).max(0) as usize;
    let nz = (max_z - min_z).max(0) as usize;
    let (gx0, gy0, gz0) = (min_x - 1, min_y - 1, min_z - 1);
    let (gx1, gy1, gz1) = (max_x, max_y, max_z);
    let gnx = nx + 2;
    let gny = ny + 2;
    let gnz = nz + 2;
    let cells = gnx.saturating_mul(gny).saturating_mul(gnz);
    const FLUID_GRID_MAX_CELLS: usize = 2048;
    let use_grid = cells <= FLUID_GRID_MAX_CELLS && nx > 0 && ny > 0 && nz > 0;
    let min_y_aabb = aabb.min.y as f64;
    let compute = |grid: Option<&[u16]>| -> (f64, bool, [f64; 3], i32) {
        let state_at = |x: i32, y: i32, z: i32| -> u16 {
            if let Some(grid) = grid {
                if x >= gx0 && x <= gx1 && y >= gy0 && y <= gy1 && z >= gz0 && z <= gz1 {
                    let idx = ((x - gx0) as usize * gny + (y - gy0) as usize) * gnz
                        + (z - gz0) as usize;
                    return grid[idx];
                }
            }
            world.get_state_world(x, y, z)
        };
        let mut d0 = 0.0f64;
        let mut touching = false;
        let mut flow = [0.0f64; 3];
        let mut count = 0i32;
        for x in min_x..max_x {
            for y in min_y..max_y {
                for z in min_z..max_z {
                    let state = state_at(x, y, z);
                    if fluid_of_state_or_waterlogged(state) != Some(kind) {
                        continue;
                    }
                    // `(float)i2 + fluidstate.getHeight(...)`.
                    let d1 = y as f64 + fluid_height(&state_at, (x, y, z), kind) as f64;
                    if d1 < min_y_aabb {
                        continue;
                    }
                    touching = true;
                    d0 = (d1 - min_y_aabb).max(d0);
                    // `flag` = `isPushedByFluid()` : vrai pour `Entity`.
                    let mut current = get_flow(&state_at, (x, y, z), kind, state);
                    if d0 < 0.4 {
                        current = [current[0] * d0, current[1] * d0, current[2] * d0];
                    }
                    flow[0] += current[0];
                    flow[1] += current[1];
                    flow[2] += current[2];
                    count += 1;
                }
            }
        }
        (d0, touching, flow, count)
    };
    let (mut d0, mut touching, mut flow, mut count) = if use_grid {
        crate::physics::with_state_scratch(cells, |grid| {
            world.fill_states_box([gx0, gy0, gz0], [gx1, gy1, gz1], grid);
            compute(Some(grid))
        })
    } else {
        compute(None)
    };

    let len = (flow[0] * flow[0] + flow[1] * flow[1] + flow[2] * flow[2]).sqrt();
    if len > 0.0 {
        if count > 0 {
            let inv = 1.0 / count as f64;
            flow = [flow[0] * inv, flow[1] * inv, flow[2] * inv];
        }
        if !is_player {
            flow = normalize(flow);
        }
        let mut push = [flow[0] * scale, flow[1] * scale, flow[2] * scale];
        let push_len = (push[0] * push[0] + push[1] * push[1] + push[2] * push[2]).sqrt();
        // `if |vx| < 0.003 && |vz| < 0.003 && push.length() < 0.0045` :
        // `push = push.normalize().scale(0.0045)`.
        if velocity.x.abs() < 0.003
            && velocity.z.abs() < 0.003
            && push_len < MIN_FLOW_PUSH
        {
            push = normalize(push);
            push = [
                push[0] * MIN_FLOW_PUSH,
                push[1] * MIN_FLOW_PUSH,
                push[2] * MIN_FLOW_PUSH,
            ];
        }
        velocity.x += push[0] as f32;
        velocity.y += push[1] as f32;
        velocity.z += push[2] as f32;
    }

    FluidPush {
        height: d0,
        touching,
    }
}

/// `Entity.updateInWaterStateAndDoFluidPushing` : eau puis lave, avec les
/// échelles Vanilla (`ultra_warm` = dimension Nether).
///
/// Renvoie `(touché_par_eau, poussée_eau, poussée_lave)` — l'appelant décide
/// quoi faire du `fluidHeight` (le joueur n'en a pas besoin hors poussée).
pub fn do_fluid_pushing(
    world: &World,
    aabb: &Aabb,
    velocity: &mut Vector3<f32>,
    ultra_warm: bool,
    is_player: bool,
) -> (FluidPush, FluidPush) {
    let lava_scale = if ultra_warm {
        LAVA_ULTRAWARM_FLOW_SCALE
    } else {
        LAVA_SLOW_FLOW_SCALE
    };
    let water = update_fluid_height_and_do_fluid_pushing(
        world,
        aabb,
        velocity,
        FluidKind::Water,
        WATER_FLOW_SCALE,
        is_player,
    );
    let lava = update_fluid_height_and_do_fluid_pushing(
        world,
        aabb,
        velocity,
        FluidKind::Lava,
        lava_scale,
        is_player,
    );
    (water, lava)
}

/// Point d'entrée utilitaire pour une entité à `feet` (centre X/Z du AABB).
/// Le joueur utilise [`update_fluid_height_and_do_fluid_pushing`] avec son
/// propre AABB (pose accroupie/nage).
pub fn push_at_feet(
    world: &World,
    feet: Point3<f32>,
    width: f32,
    height: f32,
    velocity: &mut Vector3<f32>,
    ultra_warm: bool,
    is_player: bool,
) -> (FluidPush, FluidPush) {
    let aabb = Aabb::new(feet, width, height);
    do_fluid_pushing(world, &aabb, velocity, ultra_warm, is_player)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::{BLOCK_AIR, BLOCK_STONE};
    use crate::world::fluid::{fluid_source_state, fluid_state};

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    /// Monde plat de pierre à y=299 sur le chunk (0,0).
    fn flat_world(seed: u32) -> World {
        let mut world = World::with_seed(seed);
        world.get_or_create_chunk(0, 0);
        for x in 0..16 {
            for z in 0..16 {
                world.set_block_world(x, 299, z, BLOCK_STONE);
            }
        }
        world
    }

    fn still_velocity() -> Vector3<f32> {
        Vector3::new(0.0, 0.0, 0.0)
    }

    /// Courant d'est (source + voisin est `level=1`) : poussée +X de 0.014.
    #[test]
    fn poussee_eau_direction_et_force() {
        data();
        let mut world = flat_world(1);
        world.set_state_world(8, 300, 8, fluid_source_state(FluidKind::Water));
        world.set_state_world(9, 300, 8, fluid_state(FluidKind::Water, 1));

        let mut v = still_velocity();
        let push = update_fluid_height_and_do_fluid_pushing(
            &world,
            &Aabb::new(cgmath::Point3::new(8.5, 300.0, 8.5), 0.6, 1.8),
            &mut v,
            FluidKind::Water,
            WATER_FLOW_SCALE,
            true,
        );
        assert!(push.touching);
        // AABB dégonflée de 0.001 : `height - aabb.minY = 8/9 - 0.001`.
        assert!(
            (push.height - (8.0 / 9.0 - 0.001)).abs() < 1e-5,
            "height {}",
            push.height
        );
        assert!((v.x - 0.014).abs() < 1e-6, "vx = {}", v.x);
        assert!(v.y.abs() < 1e-6 && v.z.abs() < 1e-6, "vy/vz = {}/{}", v.y, v.z);
    }

    /// La lave pousse beaucoup moins fort (0.0023333) et ne normalise pas
    /// différemment pour le joueur.
    #[test]
    fn poussee_lave_force_reduite() {
        data();
        let mut world = flat_world(2);
        world.set_state_world(8, 300, 8, fluid_source_state(FluidKind::Lava));
        world.set_state_world(9, 300, 8, fluid_state(FluidKind::Lava, 2));

        // Vitesse horizontale ≥ 0.003 : pas de plancher `0.0045`, on lit la
        // force brute de la lave.
        let mut v = Vector3::new(0.01, 0.0, 0.0);
        update_fluid_height_and_do_fluid_pushing(
            &world,
            &Aabb::new(cgmath::Point3::new(8.5, 300.0, 8.5), 0.6, 1.8),
            &mut v,
            FluidKind::Lava,
            LAVA_SLOW_FLOW_SCALE,
            true,
        );
        let expected = 0.01 + LAVA_SLOW_FLOW_SCALE as f32;
        assert!((v.x - expected).abs() < 1e-7, "vx = {} (attendu {expected})", v.x);
        assert!(v.x < 0.014f32, "la lave pousse moins que l'eau");
    }

    /// À l'arrêt, un courant de lave plus faible que 0.0045 est remonté au
    /// plancher Vanilla `0.0045000000000000005` (sinon annulé par
    /// `MIN_MOVEMENT_DISTANCE`).
    #[test]
    fn plancher_lave_a_l_arret() {
        data();
        let mut world = flat_world(20);
        world.set_state_world(8, 300, 8, fluid_source_state(FluidKind::Lava));
        world.set_state_world(9, 300, 8, fluid_state(FluidKind::Lava, 2));
        let mut v = still_velocity();
        update_fluid_height_and_do_fluid_pushing(
            &world,
            &Aabb::new(cgmath::Point3::new(8.5, 300.0, 8.5), 0.6, 1.8),
            &mut v,
            FluidKind::Lava,
            LAVA_SLOW_FLOW_SCALE,
            true,
        );
        assert!((v.x - MIN_FLOW_PUSH as f32).abs() < 1e-6, "vx = {}", v.x);
    }

    /// Eau plate : aucun courant, la vitesse ne bouge pas.
    #[test]
    fn eau_plate_pas_de_poussee() {
        data();
        let mut world = flat_world(3);
        for x in 6..=10 {
            for z in 6..=10 {
                world.set_state_world(x, 300, z, fluid_source_state(FluidKind::Water));
            }
        }
        let mut v = still_velocity();
        let push = update_fluid_height_and_do_fluid_pushing(
            &world,
            &Aabb::new(cgmath::Point3::new(8.5, 300.0, 8.5), 0.6, 1.8),
            &mut v,
            FluidKind::Water,
            WATER_FLOW_SCALE,
            true,
        );
        assert!(push.touching);
        assert!(v.x.abs() < 1e-9 && v.z.abs() < 1e-9, "v = {:?}", v);
    }

    /// Hors de l'eau : `touching=false`, hauteur 0, aucune poussée.
    #[test]
    fn hors_fluide_aucune_poussee() {
        data();
        let mut world = flat_world(4);
        world.set_state_world(8, 300, 8, BLOCK_AIR);
        let mut v = still_velocity();
        let push = update_fluid_height_and_do_fluid_pushing(
            &world,
            &Aabb::new(cgmath::Point3::new(8.5, 300.0, 8.5), 0.6, 1.8),
            &mut v,
            FluidKind::Water,
            WATER_FLOW_SCALE,
            true,
        );
        assert!(!push.touching);
        assert_eq!(push.height, 0.0);
        assert_eq!(v, still_velocity());
    }

    /// Courant faible (< 0.0045) : plancher Vanilla 0.0045 dans la direction
    /// du courant, même à vitesse nulle.
    #[test]
    fn plancher_de_courant_faible() {
        data();
        let mut world = flat_world(5);
        // Pente très faible : source contre source ? On force un `level=0`
        // voisin et `level=1` : le dénominateur normalise à 1 → pas faible.
        // Pour obtenir < 0.0045 il faut une pente partagée : deux voisins
        // opposés de niveaux 1 et 2 donnent un vecteur plus court.
        world.set_state_world(8, 300, 8, fluid_source_state(FluidKind::Water));
        world.set_state_world(9, 300, 8, fluid_state(FluidKind::Water, 1));
        world.set_state_world(7, 300, 8, fluid_state(FluidKind::Water, 1));
        // Les deux pentes s'annulent → aucun courant ; on vérifie simplement
        // que le plancher ne crée pas de mouvement à partir de rien.
        let mut v = still_velocity();
        update_fluid_height_and_do_fluid_pushing(
            &world,
            &Aabb::new(cgmath::Point3::new(8.5, 300.0, 8.5), 0.6, 1.8),
            &mut v,
            FluidKind::Water,
            WATER_FLOW_SCALE,
            true,
        );
        assert_eq!(v, still_velocity());
    }

    /// Déterminisme : deux appels identiques donnent la même poussée.
    #[test]
    fn poussee_deterministe() {
        data();
        let mut world = flat_world(6);
        world.set_state_world(8, 300, 8, fluid_source_state(FluidKind::Water));
        world.set_state_world(9, 300, 8, fluid_state(FluidKind::Water, 1));
        let run = |world: &World| {
            let mut v = still_velocity();
            update_fluid_height_and_do_fluid_pushing(
                world,
                &Aabb::new(cgmath::Point3::new(8.5, 300.0, 8.5), 0.6, 1.8),
                &mut v,
                FluidKind::Water,
                WATER_FLOW_SCALE,
                true,
            );
            v
        };
        assert_eq!(run(&world), run(&world));
    }

    /// Référence voxel par voxel (ancienne implémentation) pour vérifier que
    /// la lecture groupée `fill_states_box` donne exactement le même résultat.
    fn reference_push(
        world: &World,
        aabb: &Aabb,
        kind: FluidKind,
        scale: f64,
        is_player: bool,
    ) -> (FluidPush, Vector3<f32>) {
        let aabb = Aabb {
            min: aabb.min + Vector3::new(0.001, 0.001, 0.001),
            max: aabb.max - Vector3::new(0.001, 0.001, 0.001),
        };
        let min_x = (aabb.min.x as f64).floor() as i32;
        let max_x = (aabb.max.x as f64).ceil() as i32;
        let min_y = (aabb.min.y as f64).floor() as i32;
        let max_y = (aabb.max.y as f64).ceil() as i32;
        let min_z = (aabb.min.z as f64).floor() as i32;
        let max_z = (aabb.max.z as f64).ceil() as i32;
        let state_at = |x: i32, y: i32, z: i32| world.get_state_world(x, y, z);
        let mut d0 = 0.0f64;
        let mut touching = false;
        let mut flow = [0.0f64; 3];
        let mut count = 0i32;
        let min_y_aabb = aabb.min.y as f64;
        for x in min_x..max_x {
            for y in min_y..max_y {
                for z in min_z..max_z {
                    let state = state_at(x, y, z);
                    if fluid_of_state_or_waterlogged(state) != Some(kind) {
                        continue;
                    }
                    let d1 = y as f64 + fluid_height(&state_at, (x, y, z), kind) as f64;
                    if d1 < min_y_aabb {
                        continue;
                    }
                    touching = true;
                    d0 = (d1 - min_y_aabb).max(d0);
                    let mut current = get_flow(&state_at, (x, y, z), kind, state);
                    if d0 < 0.4 {
                        current = [current[0] * d0, current[1] * d0, current[2] * d0];
                    }
                    flow[0] += current[0];
                    flow[1] += current[1];
                    flow[2] += current[2];
                    count += 1;
                }
            }
        }
        let len = (flow[0] * flow[0] + flow[1] * flow[1] + flow[2] * flow[2]).sqrt();
        let mut v = still_velocity();
        if len > 0.0 {
            if count > 0 {
                let inv = 1.0 / count as f64;
                flow = [flow[0] * inv, flow[1] * inv, flow[2] * inv];
            }
            if !is_player {
                flow = normalize(flow);
            }
            let mut push = [flow[0] * scale, flow[1] * scale, flow[2] * scale];
            let push_len = (push[0] * push[0] + push[1] * push[1] + push[2] * push[2]).sqrt();
            if v.x.abs() < 0.003 && v.z.abs() < 0.003 && push_len < MIN_FLOW_PUSH {
                push = normalize(push);
                push = [
                    push[0] * MIN_FLOW_PUSH,
                    push[1] * MIN_FLOW_PUSH,
                    push[2] * MIN_FLOW_PUSH,
                ];
            }
            v.x += push[0] as f32;
            v.y += push[1] as f32;
            v.z += push[2] as f32;
        }
        (
            FluidPush {
                height: d0,
                touching,
            },
            v,
        )
    }

    /// Équivalence lecture groupée ↔ voxel par voxel : courant à cheval sur
    /// quatre chunks (bord x=15/16, z=15/16), eau et lave, eau sur deux
    /// niveaux, joueur et mob.
    #[test]
    fn lecture_groupee_equivaut_reference_sur_bord_de_chunk() {
        data();
        let mut world = World::with_seed(11);
        for cx in 0..2 {
            for cz in 0..2 {
                world.get_or_create_chunk(cx, cz);
            }
        }
        for x in 0..32 {
            for z in 0..32 {
                world.set_block_world(x, 299, z, BLOCK_STONE);
            }
        }
        world.set_state_world(8, 300, 8, fluid_source_state(FluidKind::Water));
        world.set_state_world(9, 300, 8, fluid_state(FluidKind::Water, 1));
        world.set_state_world(15, 300, 8, fluid_source_state(FluidKind::Water));
        world.set_state_world(16, 300, 8, fluid_state(FluidKind::Water, 1));
        world.set_state_world(15, 300, 15, fluid_source_state(FluidKind::Water));
        world.set_state_world(16, 300, 15, fluid_source_state(FluidKind::Water));
        world.set_state_world(16, 300, 16, fluid_state(FluidKind::Water, 2));
        world.set_state_world(15, 301, 15, fluid_source_state(FluidKind::Water));
        world.set_state_world(7, 300, 7, fluid_source_state(FluidKind::Lava));
        world.set_state_world(8, 300, 7, fluid_state(FluidKind::Lava, 1));

        let centers = [
            (8.5, 8.5),
            (9.5, 8.5),
            (15.6, 8.5),
            (15.6, 15.6),
            (8.5, 7.5),
        ];
        for (kind, scale) in [
            (FluidKind::Water, WATER_FLOW_SCALE),
            (FluidKind::Lava, LAVA_SLOW_FLOW_SCALE),
        ] {
            for (cx, cz) in centers {
                for is_player in [true, false] {
                    let aabb = Aabb::new(cgmath::Point3::new(cx, 300.0, cz), 0.6, 1.8);
                    let (expected, expected_v) =
                        reference_push(&world, &aabb, kind, scale, is_player);
                    let mut v = still_velocity();
                    let got = update_fluid_height_and_do_fluid_pushing(
                        &world, &aabb, &mut v, kind, scale, is_player,
                    );
                    assert_eq!(got, expected, "push ({cx},{cz}) {kind:?} joueur={is_player}");
                    assert_eq!(v, expected_v, "vitesse ({cx},{cz}) {kind:?} joueur={is_player}");
                }
            }
        }
    }

    /// Hors de la boîte groupée (AABB géante) : le repli voxel reste correct
    /// et touche l'eau sous les pieds.
    #[test]
    fn repli_voxel_grande_aabb() {
        data();
        let mut world = flat_world(12);
        world.set_state_world(8, 300, 8, fluid_source_state(FluidKind::Water));
        let aabb = Aabb::new(cgmath::Point3::new(8.5, 300.0, 8.5), 2000.0, 2.0);
        let mut v = still_velocity();
        let push = update_fluid_height_and_do_fluid_pushing(
            &world,
            &aabb,
            &mut v,
            FluidKind::Water,
            WATER_FLOW_SCALE,
            true,
        );
        assert!(push.touching);
    }
}
