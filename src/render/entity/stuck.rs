// render/entity/stuck.rs — Couches `StuckInBodyLayer`, `ArrowLayer` et
// `BeeStingerLayer` (Minecraft Java 1.20.1).
//
// Portage des renderers client (`net.minecraft.client.renderer.entity.layers` :
// `StuckInBodyLayer.java`, `ArrowLayer.java`, `BeeStingerLayer.java`) et de
// `PlayerModel.getRandomModelPart` pour le joueur :
//   · seules les entités `PlayerRenderer` ajoutent ces couches en 1.20.1
//     (`ArrowLayer` + `BeeStingerLayer`) ; les mobs exposent les compteurs
//     (`LivingEntity.DATA_ARROW_COUNT_ID`/`DATA_STINGER_COUNT_ID`) mais n'ont
//     pas ces couches dans Vanilla ;
//   · pour chaque flèche/dard, `RandomSource.create(entity.getId())` tire une
//     partie du `PlayerModel` puis un point dans son cube
//     (`Mth.lerp(nextFloat, min, max) / 16`), et les trois mêmes tirages
//     donnent la direction `(1 − 2u)` utilisée pour l'orientation ;
//   · `ArrowLayer` construit une flèche `ArrowRenderer` (6 quads : 2 de tête,
//     4 de hampe) orientée par `atan2(z, x)`/`atan2(y, horizontal)`, texture
//     `textures/entity/projectiles/arrow.png` ;
//   · `BeeStingerLayer` construit les 4 quads croisés de
//     `textures/entity/bee/bee_stinger.png` (échelle 0.03125, translation
//     +2.5, `Rx(45°)` puis `Rx(90°)` par quad, `entityCutoutNoCull` → quads
//     émis double face) ;
//   · les transformations de parties et la transformation monde du joueur
//     sont fournies par l'appelant (`render::models::player_stuck_layers`).
//
// Écarts documentés :
//   · l'ordre d'itération des parties suit l'ordre de construction du modèle
//     Rust (`head`, `hat`, `body`, …) et non l'ordre `HashMap` de
//     `PartDefinition.children` Java : la position d'une flèche donnée peut
//     différer, sans changer le nombre, la texture ni l'orientation ;
//   · `PlayerModel.ear`/`cloak` sont conservés dans le tirage (comme
//     `getAllParts` Java) bien que notre modèle ne les rende pas ;
//   · l'id d'entité Java n'existe pas pour le joueur local (les mobs et
//     wagonnets utilisent `entity::next_entity_id`) : la graine est fournie
//     par l'appelant (0 par défaut).

use cgmath::{Matrix4, Point3, Transform};

use crate::render::entity::equipment::EntityLayer;
use crate::render::entity::EntityVertex;
use crate::world::gen::rng::LegacyRandomSource;

/// `ArrowLayer` : texture de la flèche (`textures/entity/projectiles/arrow.png`).
pub const STUCK_ARROW_TEXTURE: &str = "minecraft/textures/entity/projectiles/arrow.png";
/// `BeeStingerLayer.BEE_STINGER_LOCATION` (`textures/entity/bee/bee_stinger.png`).
pub const BEE_STINGER_TEXTURE: &str = "minecraft/textures/entity/bee/bee_stinger.png";
/// `ArrowRenderer` : échelle du modèle de flèche (`ArrowRenderer.java:44`).
pub const STUCK_ARROW_SCALE: f32 = 0.05625;
/// `BeeStingerLayer` : échelle appliquée après la translation de 2.5.
pub const BEE_STINGER_SCALE: f32 = 0.03125;
/// `PlayerModel` : nombre de parties non vides susceptibles de recevoir un
/// projectile (`getAllParts().filter(!isEmpty)` : 14).
pub const PLAYER_STUCK_PART_COUNT: usize = 14;

/// Partie du `PlayerModel` participante au tirage de `StuckInBodyLayer`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StuckPart {
    /// Nom de la partie (`PlayerModel`).
    pub name: &'static str,
    /// Partie dont la pose `setupAnim` est copiée (`""` = pose identité,
    /// cas de `ear` et `cloak` que `HumanoidModel.setupAnim` ne touche pas).
    pub pose_source: &'static str,
    /// Pivot en unités modèle (`PartPose`).
    pub origin: [f32; 3],
    /// Coin minimum du cube en unités modèle (gonflement inclus).
    pub min: [f32; 3],
    /// Coin maximum du cube en unités modèle (gonflement inclus).
    pub max: [f32; 3],
}

/// Les 14 parties non vides du `PlayerModel` (`createMesh`), avec les pivots
/// accroupis identiques à `HumanoidModel.setupAnim` (l.160-171).
pub fn player_stuck_parts(crouching: bool) -> [StuckPart; PLAYER_STUCK_PART_COUNT] {
    let (head_y, body_y, arm_y, leg_y, leg_z) = if crouching {
        (4.2, 3.2, 5.2, 12.2, 4.0)
    } else {
        (0.0, 0.0, 2.0, 12.0, 0.0)
    };
    [
        StuckPart {
            name: "head",
            pose_source: "head",
            origin: [0.0, head_y, 0.0],
            min: [-4.0, -8.0, -4.0],
            max: [4.0, 0.0, 4.0],
        },
        StuckPart {
            name: "hat",
            pose_source: "head",
            origin: [0.0, head_y, 0.0],
            min: [-4.5, -8.5, -4.5],
            max: [4.5, 0.5, 4.5],
        },
        StuckPart {
            name: "body",
            pose_source: "body",
            origin: [0.0, body_y, 0.0],
            min: [-4.0, 0.0, -2.0],
            max: [4.0, 12.0, 2.0],
        },
        StuckPart {
            name: "right_arm",
            pose_source: "right_arm",
            origin: [-5.0, arm_y, 0.0],
            min: [-3.0, -2.0, -2.0],
            max: [1.0, 10.0, 2.0],
        },
        StuckPart {
            name: "left_arm",
            pose_source: "left_arm",
            origin: [5.0, arm_y, 0.0],
            min: [-1.0, -2.0, -2.0],
            max: [3.0, 10.0, 2.0],
        },
        StuckPart {
            name: "right_leg",
            pose_source: "right_leg",
            origin: [-1.9, leg_y, leg_z],
            min: [-2.0, 0.0, -2.0],
            max: [2.0, 12.0, 2.0],
        },
        StuckPart {
            name: "left_leg",
            pose_source: "left_leg",
            origin: [1.9, leg_y, leg_z],
            min: [-2.0, 0.0, -2.0],
            max: [2.0, 12.0, 2.0],
        },
        StuckPart {
            name: "jacket",
            pose_source: "body",
            origin: [0.0, body_y, 0.0],
            min: [-4.25, -0.25, -2.25],
            max: [4.25, 12.25, 2.25],
        },
        StuckPart {
            name: "right_sleeve",
            pose_source: "right_arm",
            origin: [-5.0, arm_y, 0.0],
            min: [-3.25, -2.25, -2.25],
            max: [1.25, 10.25, 2.25],
        },
        StuckPart {
            name: "left_sleeve",
            pose_source: "left_arm",
            origin: [5.0, arm_y, 0.0],
            min: [-1.25, -2.25, -2.25],
            max: [3.25, 10.25, 2.25],
        },
        StuckPart {
            name: "right_pants",
            pose_source: "right_leg",
            origin: [-1.9, leg_y, leg_z],
            min: [-2.25, -0.25, -2.25],
            max: [2.25, 12.25, 2.25],
        },
        StuckPart {
            name: "left_pants",
            pose_source: "left_leg",
            origin: [1.9, leg_y, leg_z],
            min: [-2.25, -0.25, -2.25],
            max: [2.25, 12.25, 2.25],
        },
        StuckPart {
            name: "ear",
            pose_source: "",
            origin: [0.0, 0.0, 0.0],
            min: [-3.0, -6.0, -1.0],
            max: [3.0, 0.0, 0.0],
        },
        StuckPart {
            name: "cloak",
            pose_source: "",
            origin: [0.0, 0.0, 0.0],
            min: [-5.0, 0.0, -1.0],
            max: [5.0, 16.0, 0.0],
        },
    ]
}

fn rot_x(p: [f32; 3], deg: f32) -> [f32; 3] {
    let (s, c) = deg.to_radians().sin_cos();
    [p[0], p[1] * c - p[2] * s, p[1] * s + p[2] * c]
}

fn rot_y(p: [f32; 3], deg: f32) -> [f32; 3] {
    let (s, c) = deg.to_radians().sin_cos();
    [p[0] * c + p[2] * s, p[1], -p[0] * s + p[2] * c]
}

fn rot_z(p: [f32; 3], deg: f32) -> [f32; 3] {
    let (s, c) = deg.to_radians().sin_cos();
    [p[0] * c - p[1] * s, p[0] * s + p[1] * c, p[2]]
}

fn add3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale3(v: [f32; 3], s: f32) -> [f32; 3] {
    [v[0] * s, v[1] * s, v[2] * s]
}

fn push_quad(
    vertices: &mut Vec<EntityVertex>,
    indices: &mut Vec<u32>,
    corners: [[f32; 3]; 4],
    uvs: [[f32; 2]; 4],
) {
    let base = vertices.len() as u32;
    for i in 0..4 {
        vertices.push(EntityVertex {
            position: corners[i],
            uv: uvs[i],
            tint: [1.0; 4],
            light: [0.0, 15.0],
        });
    }
    indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

/// `ArrowLayer.renderStuckItem` : une flèche modèle `ArrowRenderer` ancrée à
/// `anchor` (point du cube en monde), orientée par `yaw`/`pitch` (degrés
/// Vanilla, `atan2` sur la direction `(1 − 2u)`).
pub fn push_stuck_arrow(
    vertices: &mut Vec<EntityVertex>,
    indices: &mut Vec<u32>,
    anchor: [f32; 3],
    yaw: f32,
    pitch: f32,
) {
    let yaw_rot = yaw - 90.0;
    let point = |p: [f32; 3], extra_x: f32| -> [f32; 3] {
        let q = [p[0] - 4.0, p[1], p[2]];
        let q = scale3(q, STUCK_ARROW_SCALE);
        let q = rot_x(q, 45.0 + extra_x);
        let q = rot_z(q, pitch);
        let q = rot_y(q, yaw_rot);
        add3(q, anchor)
    };
    let head = [
        (
            [[-7.0, -2.0, -2.0], [-7.0, -2.0, 2.0], [-7.0, 2.0, 2.0], [-7.0, 2.0, -2.0]],
            [[0.0, 0.15625], [0.15625, 0.15625], [0.15625, 0.3125], [0.0, 0.3125]],
        ),
        (
            [[-7.0, 2.0, -2.0], [-7.0, 2.0, 2.0], [-7.0, -2.0, 2.0], [-7.0, -2.0, -2.0]],
            [[0.0, 0.15625], [0.15625, 0.15625], [0.15625, 0.3125], [0.0, 0.3125]],
        ),
    ];
    for (corners, uvs) in head {
        let mut world = [[0.0f32; 3]; 4];
        for k in 0..4 {
            world[k] = point(corners[k], 0.0);
        }
        push_quad(vertices, indices, world, uvs);
    }
    let shaft = [
        [-8.0, -2.0, 0.0],
        [8.0, -2.0, 0.0],
        [8.0, 2.0, 0.0],
        [-8.0, 2.0, 0.0],
    ];
    let shaft_uv = [[0.0, 0.0], [0.5, 0.0], [0.5, 0.15625], [0.0, 0.15625]];
    for j in 0..4 {
        let extra_x = 90.0 * (j + 1) as f32;
        let mut world = [[0.0f32; 3]; 4];
        for k in 0..4 {
            world[k] = point(shaft[k], extra_x);
        }
        push_quad(vertices, indices, world, shaft_uv);
    }
}

/// `BeeStingerLayer.renderStuckItem` : 4 quads croisés (émis double face
/// pour reproduire `entityCutoutNoCull` avec le pipeline entité à culling).
pub fn push_stuck_stinger(
    vertices: &mut Vec<EntityVertex>,
    indices: &mut Vec<u32>,
    anchor: [f32; 3],
    yaw: f32,
    pitch: f32,
) {
    let yaw_rot = yaw - 90.0;
    let local = [[-4.5, -1.0, 0.0], [4.5, -1.0, 0.0], [4.5, 1.0, 0.0], [-4.5, 1.0, 0.0]];
    let uvs = [[0.0, 0.0], [0.125, 0.0], [0.125, 0.0625], [0.0, 0.0625]];
    for i in 0..4 {
        let mut world = [[0.0f32; 3]; 4];
        for k in 0..4 {
            // `mulPose(XP, 90°)` appliqué avant chaque quad (1..=4).
            let p = rot_x(local[k], 90.0 * (i + 1) as f32);
            // `translate(2.5, 0, 0)` puis `scale(0.03125)`.
            let p = add3(p, [2.5, 0.0, 0.0]);
            let p = scale3(p, BEE_STINGER_SCALE);
            // `Rx(45°)`, puis `Rz(pitch)`, puis `Ry(yaw − 90°)`.
            let p = rot_x(p, 45.0);
            let p = rot_z(p, pitch);
            let p = rot_y(p, yaw_rot);
            world[k] = add3(p, anchor);
        }
        push_quad(vertices, indices, world, uvs);
        // Face arrière (NoCull Vanilla) : même quad avec l'ordre inversé.
        let reversed = [world[0], world[2], world[1], world[3]];
        let reversed_uvs = [uvs[0], uvs[2], uvs[1], uvs[3]];
        push_quad(vertices, indices, reversed, reversed_uvs);
    }
}

/// `StuckInBodyLayer.render` : produit les couches `ArrowLayer` puis
/// `BeeStingerLayer` pour un joueur.
///
/// `part_transform` transforme une partie du `PlayerModel` (pivot, rotation
/// `setupAnim`, transformation monde) en matrice modèle → monde. `seed` est
/// `Entity.getId()` (0 pour le joueur local du moteur, cf. en-tête).
pub fn build_stuck_layers(
    seed: i64,
    arrow_count: i32,
    stinger_count: i32,
    crouching: bool,
    part_transform: &dyn Fn(&StuckPart) -> Matrix4<f32>,
) -> Vec<EntityLayer> {
    let specs = player_stuck_parts(crouching);
    let mut layers = Vec::new();
    if arrow_count > 0 {
        let mut rng = LegacyRandomSource::new(seed);
        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        for _ in 0..arrow_count {
            let part_index = rng.next_int_bounded(PLAYER_STUCK_PART_COUNT as i32) as usize;
            let spec = &specs[part_index.min(PLAYER_STUCK_PART_COUNT - 1)];
            // `ModelPart.getRandomCube` : `nextInt(cubes.size())` (1 cube par
            // partie du PlayerModel, mais le tirage consomme le RNG Java).
            let _cube_index = rng.next_int_bounded(1);
            let f = rng.next_float();
            let f1 = rng.next_float();
            let f2 = rng.next_float();
            let local = [
                (spec.min[0] + (spec.max[0] - spec.min[0]) * f) / 16.0,
                (spec.min[1] + (spec.max[1] - spec.min[1]) * f1) / 16.0,
                (spec.min[2] + (spec.max[2] - spec.min[2]) * f2) / 16.0,
            ];
            let world = part_transform(spec).transform_point(Point3::new(local[0], local[1], local[2]));
            let anchor = [world.x, world.y, world.z];
            let dir = [1.0 - 2.0 * f, 1.0 - 2.0 * f1, 1.0 - 2.0 * f2];
            let yaw = dir[0].atan2(dir[2]).to_degrees();
            let pitch = dir[1].atan2((dir[0] * dir[0] + dir[2] * dir[2]).sqrt()).to_degrees();
            push_stuck_arrow(&mut vertices, &mut indices, anchor, yaw, pitch);
        }
        layers.push(EntityLayer {
            texture_path: STUCK_ARROW_TEXTURE.to_string(),
            tint: [1.0; 4],
            vertices,
            indices,
            item_atlas: false,
            emissive: false,
            energy_swirl: false,
            explosion: false,
            decal: false,
        });
    }
    if stinger_count > 0 {
        let mut rng = LegacyRandomSource::new(seed);
        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        for _ in 0..stinger_count {
            let part_index = rng.next_int_bounded(PLAYER_STUCK_PART_COUNT as i32) as usize;
            let spec = &specs[part_index.min(PLAYER_STUCK_PART_COUNT - 1)];
            let _cube_index = rng.next_int_bounded(1);
            let f = rng.next_float();
            let f1 = rng.next_float();
            let f2 = rng.next_float();
            let local = [
                (spec.min[0] + (spec.max[0] - spec.min[0]) * f) / 16.0,
                (spec.min[1] + (spec.max[1] - spec.min[1]) * f1) / 16.0,
                (spec.min[2] + (spec.max[2] - spec.min[2]) * f2) / 16.0,
            ];
            let world = part_transform(spec).transform_point(Point3::new(local[0], local[1], local[2]));
            let anchor = [world.x, world.y, world.z];
            let dir = [1.0 - 2.0 * f, 1.0 - 2.0 * f1, 1.0 - 2.0 * f2];
            let yaw = dir[0].atan2(dir[2]).to_degrees();
            let pitch = dir[1].atan2((dir[0] * dir[0] + dir[2] * dir[2]).sqrt()).to_degrees();
            push_stuck_stinger(&mut vertices, &mut indices, anchor, yaw, pitch);
        }
        layers.push(EntityLayer {
            texture_path: BEE_STINGER_TEXTURE.to_string(),
            tint: [1.0; 4],
            vertices,
            indices,
            item_atlas: false,
            emissive: false,
            energy_swirl: false,
            explosion: false,
            decal: false,
        });
    }
    layers
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parties_joueur_et_tirage_deterministe() {
        let parts = player_stuck_parts(false);
        assert_eq!(parts.len(), PLAYER_STUCK_PART_COUNT);
        assert_eq!(parts[0].name, "head");
        assert_eq!(parts[13].name, "cloak");
        let identity = |_p: &StuckPart| Matrix4::from_scale(1.0f32);
        // Un tirage identique pour la même graine, nombre de quads Vanilla :
        // flèche = 6 quads (24 sommets, 36 indices), dard = 4 quads double
        // face = 8 quads (32 sommets, 48 indices).
        let a = build_stuck_layers(0, 1, 0, false, &identity);
        let b = build_stuck_layers(0, 1, 0, false, &identity);
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].texture_path, STUCK_ARROW_TEXTURE);
        assert_eq!(a[0].vertices, b[0].vertices);
        assert_eq!(a[0].indices, b[0].indices);
        assert_eq!(a[0].vertices.len(), 24);
        assert_eq!(a[0].indices.len(), 36);
        let s = build_stuck_layers(0, 0, 1, false, &identity);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].texture_path, BEE_STINGER_TEXTURE);
        assert_eq!(s[0].vertices.len(), 32);
        assert_eq!(s[0].indices.len(), 48);
        let both = build_stuck_layers(0, 2, 3, true, &identity);
        assert_eq!(both.len(), 2);
        assert_eq!(both[0].vertices.len(), 48);
        assert_eq!(both[1].vertices.len(), 96);
        // Accroupi : les pivots déplacés restent dans une boîte bornée et
        // non dégénérée (aucune NaN ni coordonnée aberrante).
        for v in &both[0].vertices {
            assert!(v.position.iter().all(|c| c.is_finite() && c.abs() < 4.0));
        }
    }

    #[test]
    fn orientation_des_quads_et_double_face() {
        let mut v = Vec::new();
        let mut i = Vec::new();
        push_stuck_arrow(&mut v, &mut i, [1.0, 2.0, 3.0], 0.0, 0.0);
        // La hampe s'étend le long de l'axe Z (yaw 0 = +Z) autour de l'ancre.
        let z_min = v.iter().map(|p| p.position[2]).fold(f32::INFINITY, f32::min);
        let z_max = v.iter().map(|p| p.position[2]).fold(f32::NEG_INFINITY, f32::max);
        assert!(z_min < 3.0 && z_max > 3.0, "hampe autour de l'ancre");
        let mut v2 = Vec::new();
        let mut i2 = Vec::new();
        push_stuck_stinger(&mut v2, &mut i2, [0.0; 3], 0.0, 0.0);
        assert_eq!(v2.len(), 32);
        assert_eq!(i2.len(), 48);
        // Les quads 0 et 1 sont la même géométrie avec un ordre de sommets
        // inversé (deux faces opposées).
        assert_eq!(v2[0].position, v2[4].position);
        assert_eq!(v2[1].position, v2[6].position);
        assert_eq!(v2[2].position, v2[5].position);
        assert_eq!(v2[3].position, v2[7].position);
    }
}
