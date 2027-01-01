// render/entity/models/ender_dragon.rs - Famille `EnderDragonRenderer.DragonModel`
// (Java 1.20.1).
//
// MCP: `net.minecraft.client.renderer.entity.EnderDragonRenderer.createBodyLayer`
// (`LayerDefinitions.ENDER_DRAGON`, `LayerDefinition.create(mesh, 256, 256)`) :
//
//   head              pivot ZERO — 6 cubes :
//     upperlip  (176, 44) box(-6, -1, -24, 12, 5, 16)
//     upperhead (112, 30) box(-8, -8, -10, 16, 16, 16)
//     scale     (0, 0) mirroir box(-5, -12, -4, 2, 4, 6)   + box(3, -12, -4, 2, 4, 6)
//     nostril   (112, 0) mirroir box(-5, -3, -22, 2, 2, 4) + box(3, -3, -22, 2, 2, 4)
//   jaw        (176, 65) box(-6, 0, -16, 12, 4, 16)   pivot (0, 4, −8)
//   neck       (192, 104) box(-5, -5, -5, 10, 10, 10) + (48, 0) box(-1, -9, -3, 2, 4, 6)
//              pivot ZERO
//   body       (0, 0) box(-12, 0, -16, 24, 24, 64)
//              + (220, 53) box(-1, -6, −10|10|30, 2, 6, 12) × 3   pivot (0, 4, 8)
//   left_wing  (112, 88) mirroir box(0, -4, -4, 56, 8, 8)
//              + (0, 88) mirroir box(0, 0, 2, 56, 0, 56)          pivot (12, 5, 2)
//   left_wing_tip  (112, 136) mirroir box(0, -2, -2, 56, 4, 4)
//                  + (0, 144) mirroir box(0, 0, 2, 56, 0, 56)     pivot (56, 0, 0)
//   left_front_leg     (112, 104) box(-4, -4, -4, 8, 24, 8)     pivot (12, 20, 2)
//   left_front_leg_tip (226, 138) box(-3, -1, -3, 6, 24, 6)     pivot (0, 20, −1)
//   left_front_foot    (144, 104) box(-4, 0, -12, 8, 4, 16)     pivot (0, 23, 0)
//   left_hind_leg      (0, 0) box(-8, -4, -8, 16, 32, 16)       pivot (16, 16, 42)
//   left_hind_leg_tip  (196, 0) box(-6, -2, 0, 12, 32, 12)      pivot (0, 32, −4)
//   left_hind_foot     (112, 0) box(-9, 0, -20, 18, 6, 24)      pivot (0, 31, 4)
//   right_* : mêmes boîtes non mirroitées, pivots en x opposés
//             (aile −12, pointe −56, pattes −12/−16).
//
// Les peaux d'ailes Java utilisent `texOffs(-56, 88)` / `texOffs(-56, 144)`
// (`Cube.tex_offs` signé) : `u + d = 0` place la membrane visible sur
// `[0, 56]` texels, exactement comme `EnderDragonRenderer.java:178-179,186-187`.
//
// `DragonModel.setupAnim` est **vide** : toute l'animation du dragon
// (ailes/battement/cou/queue/mâchoire) est faite dans `renderToBuffer` à partir
// de l'état de l'entité (`oFlapTime`, `getLatencyPos`, `getHeadPartYOffset`).
// `part_rotation` reste la pose de repos de `setupAnim` ; le chemin de rendu
// (`render_animated` + `render_world_transform`) porte `renderToBuffer` ligne
// à ligne (5 segments de cou, tête + mâchoire, corps, ailes/ailerons, pattes,
// 12 segments de queue, 65 cubes émis).
// Écarts restants documentés : les passes `dragon_exploding.png` (alpha de
// mort `dragonDeathTime / 200`) et `DECAL` (`RenderType.entityDecal`) de
// `EnderDragonRenderer.render` ne sont pas encore émises (la géométrie et la
// couche d'yeux `dragon_eyes.png` le sont).
use super::{apply_pose, AnimParams};
use crate::render::entity::model::ModelPart;

/// `EnderDragonRenderer.createBodyLayer()`.
pub fn build() -> ModelPart {
    // Aile gauche : `CubeListBuilder.create().mirror()` — le mirroir s'applique
    // aux deux boîtes (os + peau) ; aile droite sans mirroir.
    let left_wing = ModelPart::new([12.0, 5.0, 2.0])
        .add_box_mirrored([112, 88], [0.0, -4.0, -4.0], [56.0, 8.0, 8.0])
        .add_box_mirrored([-56, 88], [0.0, 0.0, 2.0], [56.0, 0.0, 56.0])
        .child(
            "left_wing_tip",
            ModelPart::new([56.0, 0.0, 0.0])
                .add_box_mirrored([112, 136], [0.0, -2.0, -2.0], [56.0, 4.0, 4.0])
                .add_box_mirrored([-56, 144], [0.0, 0.0, 2.0], [56.0, 0.0, 56.0]),
        );
    let right_wing = ModelPart::new([-12.0, 5.0, 2.0])
        .add_box([112, 88], [-56.0, -4.0, -4.0], [56.0, 8.0, 8.0])
        .add_box([-56, 88], [-56.0, 0.0, 2.0], [56.0, 0.0, 56.0])
        .child(
            "right_wing_tip",
            ModelPart::new([-56.0, 0.0, 0.0])
                .add_box([112, 136], [-56.0, -2.0, -2.0], [56.0, 4.0, 4.0])
                .add_box([-56, 144], [-56.0, 0.0, 2.0], [56.0, 0.0, 56.0]),
        );
    let front_leg = |side: &str, x: f32| {
        ModelPart::new([x, 20.0, 2.0])
            .add_box([112, 104], [-4.0, -4.0, -4.0], [8.0, 24.0, 8.0])
            .child(
                &format!("{}_front_leg_tip", side),
                ModelPart::new([0.0, 20.0, -1.0])
                    .add_box([226, 138], [-3.0, -1.0, -3.0], [6.0, 24.0, 6.0])
                    .child(
                        &format!("{}_front_foot", side),
                        ModelPart::new([0.0, 23.0, 0.0]).add_box(
                            [144, 104],
                            [-4.0, 0.0, -12.0],
                            [8.0, 4.0, 16.0],
                        ),
                    ),
            )
    };
    let hind_leg = |side: &str, x: f32| {
        ModelPart::new([x, 16.0, 42.0])
            .add_box([0, 0], [-8.0, -4.0, -8.0], [16.0, 32.0, 16.0])
            .child(
                &format!("{}_hind_leg_tip", side),
                ModelPart::new([0.0, 32.0, -4.0])
                    .add_box([196, 0], [-6.0, -2.0, 0.0], [12.0, 32.0, 12.0])
                    .child(
                        &format!("{}_hind_foot", side),
                        ModelPart::new([0.0, 31.0, 4.0]).add_box(
                            [112, 0],
                            [-9.0, 0.0, -20.0],
                            [18.0, 6.0, 24.0],
                        ),
                    ),
            )
    };
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "head",
            ModelPart::new([0.0, 0.0, 0.0])
                .add_box([176, 44], [-6.0, -1.0, -24.0], [12.0, 5.0, 16.0])
                .add_box([112, 30], [-8.0, -8.0, -10.0], [16.0, 16.0, 16.0])
                .add_box_mirrored([0, 0], [-5.0, -12.0, -4.0], [2.0, 4.0, 6.0])
                .add_box_mirrored([112, 0], [-5.0, -3.0, -22.0], [2.0, 2.0, 4.0])
                .add_box_mirrored([0, 0], [3.0, -12.0, -4.0], [2.0, 4.0, 6.0])
                .add_box_mirrored([112, 0], [3.0, -3.0, -22.0], [2.0, 2.0, 4.0])
                .child(
                    "jaw",
                    ModelPart::new([0.0, 4.0, -8.0]).add_box(
                        [176, 65],
                        [-6.0, 0.0, -16.0],
                        [12.0, 4.0, 16.0],
                    ),
                ),
        )
        .child(
            "neck",
            ModelPart::new([0.0, 0.0, 0.0])
                .add_box([192, 104], [-5.0, -5.0, -5.0], [10.0, 10.0, 10.0])
                .add_box([48, 0], [-1.0, -9.0, -3.0], [2.0, 4.0, 6.0]),
        )
        .child(
            "body",
            ModelPart::new([0.0, 4.0, 8.0])
                .add_box([0, 0], [-12.0, 0.0, -16.0], [24.0, 24.0, 64.0])
                .add_box([220, 53], [-1.0, -6.0, -10.0], [2.0, 6.0, 12.0])
                .add_box([220, 53], [-1.0, -6.0, 10.0], [2.0, 6.0, 12.0])
                .add_box([220, 53], [-1.0, -6.0, 30.0], [2.0, 6.0, 12.0]),
        )
        .child("left_wing", left_wing)
        .child("left_front_leg", front_leg("left", 12.0))
        .child("right_wing", right_wing)
        .child("right_front_leg", front_leg("right", -12.0))
        .child("left_hind_leg", hind_leg("left", 16.0))
        .child("right_hind_leg", hind_leg("right", -16.0))
}

/// `LayerDefinition.create(mesh, 256, 256)`.
pub fn tex_size() -> [u32; 2] {
    [256, 256]
}

/// Rotation d'une partie : `DragonModel.setupAnim` est vide ; l'animation est
/// dans `renderToBuffer` (`render_animated`), donc `part_rotation` reste la
/// pose de repos pour le chemin `setupAnim` historique.
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    let _ = (name, p);
    base
}

/// `setupAnim` : applique `part_rotation` aux parties d'un modèle cloné.
pub fn animate(model: &mut ModelPart, p: &AnimParams) {
    apply_pose(model, &|name, base| part_rotation(name, base, p));
}

// ─────────────────────────────── Rendu animé ────────────────────────────────
//
// `EnderDragonRenderer.DragonModel.setupAnim` est vide : l'animation complète
// est produite dans `renderToBuffer` (l. 247-336 Java) à partir de l'état de
// l'entité (`oFlapTime`/`flapTime`, `getLatencyPos`, `getHeadPartYOffset`).
// Ce portage reproduit la chaîne de transformations et les 5 segments de cou,
// la tête (+ mâchoire), le corps, les ailes/ailerons et les 12 segments de
// queue, dans l'ordre exact de `renderToBuffer`.

use cgmath::{Matrix4, Rad, Vector3};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{world_transform, PartPose};
use crate::render::entity::EntityRenderData;

/// `EnderDragonRenderer.render` (l. 42-50) : `T(pos) · Ry(−latency(7)[0]) ·
/// Rx((latency(5)[1] − latency(10)[1]) × 10°) · T(0,0,1) · S(−1,−1,1) ·
/// T(0,−1,501,0)`. Sans échantillons du runtime (`dragon_render == false`),
/// repli sur la transformée générique `LivingEntityRenderer` (l'axe Y reste
/// exact pour un yaw de mob ordinaire).
pub fn render_world_transform(data: &EntityRenderData, anim: &EntityAnimationState) -> Matrix4<f32> {
    if !anim.dragon_render {
        return world_transform(data);
    }
    let f = anim.dragon_latency[7][0];
    let f1 = (anim.dragon_latency[5][1] - anim.dragon_latency[10][1]) * 10.0;
    Matrix4::from_translation(Vector3::new(data.position[0], data.position[1], data.position[2]))
        * Matrix4::from_angle_y(Rad((-f).to_radians()))
        * Matrix4::from_angle_x(Rad(f1.to_radians()))
        * Matrix4::from_translation(Vector3::new(0.0, 0.0, 1.0))
        * Matrix4::from_nonuniform_scale(-1.0, -1.0, 1.0)
        * Matrix4::from_translation(Vector3::new(0.0, -1.501, 0.0))
}

fn wrap_degrees(degrees: f32) -> f32 {
    let mut f = degrees % 360.0;
    if f >= 180.0 {
        f -= 360.0;
    }
    if f < -180.0 {
        f += 360.0;
    }
    f
}

/// Émet la géométrie complète de `DragonModel.renderToBuffer` (65 cubes :
/// tête 7, cou ×17 = 34, corps 4, ailes 8, pattes 12) dans `out`.
pub fn render_animated(
    model: &ModelPart,
    tex_size: [u32; 2],
    world: Matrix4<f32>,
    anim: &EntityAnimationState,
    out: &mut Vec<crate::render::entity::EntityVertex>,
) {
    let f = anim.dragon_flap;
    let f2pi = f * std::f32::consts::TAU;
    let jaw_x = (f2pi.sin() + 1.0) * 0.2;
    let f1_raw = (f2pi - 1.0).sin() + 1.0;
    let f1 = (f1_raw * f1_raw + f1_raw * 2.0) * 0.05;
    let base = world
        * Matrix4::from_translation(Vector3::new(0.0, f1 - 2.0, -3.0))
        * Matrix4::from_angle_x(Rad((f1 * 2.0).to_radians()));

    let lat = |off: usize| anim.dragon_latency[off];
    let adouble = lat(6);
    let f6 = wrap_degrees(lat(5)[0] - lat(10)[0]);
    let f7 = wrap_degrees(lat(5)[0] + f6 / 2.0);
    let f8 = f2pi;

    let lw_x = 0.125 - f2pi.cos() * 0.2;
    let lw_y = -0.25;
    let lw_z = -(f2pi.sin() + 0.125) * 0.8;
    let lwt_z = ((f2pi + 2.0).sin() + 0.5) * 0.75;
    let deg = std::f32::consts::PI / 180.0;
    let front_main = 1.3 + f1 * 0.1;
    let front_tip = -0.5 - f1 * 0.1;
    let front_foot = 0.75 + f1 * 0.1;
    let rear_main = 1.0 + f1 * 0.1;
    let rear_tip = 0.5 + f1 * 0.1;
    let rear_foot = 0.75 + f1 * 0.1;

    let child_pose = |name: &str, base_rot: [f32; 3]| -> PartPose {
        let rot = match name {
            "jaw" => [jaw_x, 0.0, 0.0],
            "left_wing_tip" => [0.0, 0.0, lwt_z],
            "right_wing_tip" => [0.0, 0.0, -lwt_z],
            "left_front_leg" | "right_front_leg" => [front_main, 0.0, 0.0],
            "left_front_leg_tip" | "right_front_leg_tip" => [front_tip, 0.0, 0.0],
            "left_front_foot" | "right_front_foot" => [front_foot, 0.0, 0.0],
            "left_hind_leg" | "right_hind_leg" => [rear_main, 0.0, 0.0],
            "left_hind_leg_tip" | "right_hind_leg_tip" => [rear_tip, 0.0, 0.0],
            "left_hind_foot" | "right_hind_foot" => [rear_foot, 0.0, 0.0],
            _ => base_rot,
        };
        PartPose::rotation_only(rot)
    };

    // Cou : 5 segments réutilisant la partie `neck`.
    let mut nx = 0.0f32;
    let mut ny = 20.0f32;
    let mut nz = -12.0f32;
    for i in 0..5 {
        let a1 = lat(5 - i);
        let f9 = (i as f32 * 0.45 + f8).cos() * 0.15;
        let y_rot = wrap_degrees(a1[0] - adouble[0]) * deg * 1.5;
        let x_rot = f9 + anim.dragon_head_y_offsets[i] * deg * 1.5 * 5.0;
        let z_rot = -wrap_degrees(a1[0] - f7) * deg * 1.5;
        let pose = PartPose {
            rotation: [x_rot, y_rot, z_rot],
            offset: [nx, ny, nz],
            ..PartPose::IDENTITY
        };
        if let Some(neck) = model.get("neck") {
            neck.render_with_root_pose(out, tex_size, base, pose, &child_pose);
        }
        ny += x_rot.sin() * 10.0;
        nz -= y_rot.cos() * x_rot.cos() * 10.0;
        nx -= y_rot.sin() * x_rot.cos() * 10.0;
    }

    // Tête (la mâchoire est son enfant `jaw`).
    let a0 = lat(0);
    let head_y_rot = wrap_degrees(a0[0] - adouble[0]) * deg;
    let head_x_rot = wrap_degrees(anim.dragon_head_y_offsets[5]) * deg * 1.5 * 5.0;
    let head_z_rot = -wrap_degrees(a0[0] - f7) * deg;
    if let Some(head) = model.get("head") {
        let pose = PartPose {
            rotation: [head_x_rot, head_y_rot, head_z_rot],
            offset: [nx, ny, nz],
            ..PartPose::IDENTITY
        };
        head.render_with_root_pose(out, tex_size, base, pose, &child_pose);
    }

    // Corps : `push · T(0,1,0) · Rz(−f6·1,5°) · T(0,−1,0)`, `body.zRot = 0`.
    let body_base = base
        * Matrix4::from_translation(Vector3::new(0.0, 1.0, 0.0))
        * Matrix4::from_angle_z(Rad((-f6 * 1.5).to_radians()))
        * Matrix4::from_translation(Vector3::new(0.0, -1.0, 0.0));
    if let Some(body) = model.get("body") {
        body.render_with_root_pose(
            out,
            tex_size,
            body_base,
            PartPose::IDENTITY,
            &child_pose,
        );
    }

    // Ailes + pattes : `renderSide` gauche puis droite.
    for left in [true, false] {
        let (wing_name, front_name, rear_name) = if left {
            ("left_wing", "left_front_leg", "left_hind_leg")
        } else {
            ("right_wing", "right_front_leg", "right_hind_leg")
        };
        if let Some(wing) = model.get(wing_name) {
            let pose = PartPose::rotation_only(if left {
                [lw_x, lw_y, lw_z]
            } else {
                [lw_x, -lw_y, -lw_z]
            });
            wing.render_with_root_pose(out, tex_size, base, pose, &child_pose);
        }
        if let Some(front) = model.get(front_name) {
            front.render_with_root_pose(
                out,
                tex_size,
                base,
                PartPose::rotation_only([front_main, 0.0, 0.0]),
                &child_pose,
            );
        }
        if let Some(rear) = model.get(rear_name) {
            rear.render_with_root_pose(
                out,
                tex_size,
                base,
                PartPose::rotation_only([rear_main, 0.0, 0.0]),
                &child_pose,
            );
        }
    }

    // Queue : 12 segments réutilisant `neck`, base `T(0,10,60)`.
    let mut f11 = 0.0f32;
    let f8_tail = f * std::f32::consts::TAU;
    let mut tx = 0.0f32;
    let mut ty = 10.0f32;
    let mut tz = 60.0f32;
    let adouble_tail = lat(11);
    for j in 0..12 {
        let a2 = lat(12 + j);
        f11 += (j as f32 * 0.45 + f8_tail).sin() * 0.05;
        let y_rot = (wrap_degrees(a2[0] - adouble_tail[0]) * 1.5 + 180.0) * deg;
        let x_rot = f11 + (a2[1] - adouble_tail[1]) * deg * 1.5 * 5.0;
        let z_rot = wrap_degrees(a2[0] - f7) * deg * 1.5;
        let pose = PartPose {
            rotation: [x_rot, y_rot, z_rot],
            offset: [tx, ty, tz],
            ..PartPose::IDENTITY
        };
        if let Some(neck) = model.get("neck") {
            neck.render_with_root_pose(out, tex_size, base, pose, &child_pose);
        }
        ty += x_rot.sin() * 10.0;
        tz -= y_rot.cos() * x_rot.cos() * 10.0;
        tx -= y_rot.sin() * x_rot.cos() * 10.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 33 cubes et la hiérarchie exacte de `createBodyLayer` (tête → mâchoire,
    /// aile → pointe, pattes → pointe → pied).
    #[test]
    fn boites_dragon_vanilla() {
        let m = build();
        assert_eq!(m.children.len(), 9);
        let head = m.get("head").unwrap();
        assert_eq!(head.cubes.len(), 6);
        assert_eq!(head.cubes[0].tex_offs, [176, 44]);
        assert_eq!(head.cubes[0].min, [-6.0, -1.0, -24.0]);
        assert_eq!(head.cubes[1].tex_offs, [112, 30]);
        assert_eq!(head.cubes[1].max, [8.0, 8.0, 6.0]);
        // Écailles/narines mirroitées (`.mirror()` avant `addBox`).
        for i in [2, 3, 4, 5] {
            assert!(head.cubes[i].mirror, "cube {} mirroité", i);
        }
        assert!(!head.cubes[0].mirror && !head.cubes[1].mirror);
        assert_eq!(head.cubes[4].min, [3.0, -12.0, -4.0]);
        let jaw = head.get("jaw").unwrap();
        assert_eq!(jaw.origin, [0.0, 4.0, -8.0]);
        assert_eq!(jaw.cubes[0].tex_offs, [176, 65]);
        assert_eq!(jaw.cubes[0].max, [6.0, 4.0, 0.0]);
        let neck = m.get("neck").unwrap();
        assert_eq!(neck.origin, [0.0, 0.0, 0.0]);
        assert_eq!(neck.cubes.len(), 2);
        assert_eq!(neck.cubes[0].tex_offs, [192, 104]);
        assert_eq!(neck.cubes[1].tex_offs, [48, 0]);
        let body = m.get("body").unwrap();
        assert_eq!(body.origin, [0.0, 4.0, 8.0]);
        assert_eq!(body.cubes.len(), 4);
        assert_eq!(body.cubes[0].max, [12.0, 24.0, 48.0]);
        assert_eq!(body.cubes[3].min, [-1.0, -6.0, 30.0]);
        // Ailes : pivots, mirroir à gauche seulement, peaux plates (h = 0).
        let lw = m.get("left_wing").unwrap();
        assert_eq!(lw.origin, [12.0, 5.0, 2.0]);
        assert_eq!(lw.cubes.len(), 2);
        assert!(lw.cubes[0].mirror && lw.cubes[1].mirror);
        assert_eq!(lw.cubes[1].max, [56.0, 0.0, 58.0]);
        let lwt = lw.get("left_wing_tip").unwrap();
        assert_eq!(lwt.origin, [56.0, 0.0, 0.0]);
        assert_eq!(lwt.cubes[0].tex_offs, [112, 136]);
        assert!(lwt.cubes[1].mirror);
        let rw = m.get("right_wing").unwrap();
        assert_eq!(rw.origin, [-12.0, 5.0, 2.0]);
        assert!(!rw.cubes[0].mirror && !rw.cubes[1].mirror);
        assert_eq!(rw.cubes[1].min, [-56.0, 0.0, 2.0]);
        assert_eq!(rw.get("right_wing_tip").unwrap().origin, [-56.0, 0.0, 0.0]);
        // Pattes avant : pivot → pointe (0, 20, −1) → pied (0, 23, 0).
        let lfl = m.get("left_front_leg").unwrap();
        assert_eq!(lfl.origin, [12.0, 20.0, 2.0]);
        assert_eq!(lfl.cubes[0].tex_offs, [112, 104]);
        let tip = lfl.get("left_front_leg_tip").unwrap();
        assert_eq!(tip.origin, [0.0, 20.0, -1.0]);
        assert_eq!(tip.cubes[0].tex_offs, [226, 138]);
        let foot = tip.get("left_front_foot").unwrap();
        assert_eq!(foot.origin, [0.0, 23.0, 0.0]);
        assert_eq!(foot.cubes[0].min, [-4.0, 0.0, -12.0]);
        // Pattes arrière : pivot → pointe (0, 32, −4) → pied (0, 31, 4).
        let lhl = m.get("left_hind_leg").unwrap();
        assert_eq!(lhl.origin, [16.0, 16.0, 42.0]);
        assert_eq!(lhl.cubes[0].min, [-8.0, -4.0, -8.0]);
        let tip = lhl.get("left_hind_leg_tip").unwrap();
        assert_eq!(tip.origin, [0.0, 32.0, -4.0]);
        assert_eq!(tip.cubes[0].tex_offs, [196, 0]);
        let foot = tip.get("left_hind_foot").unwrap();
        assert_eq!(foot.origin, [0.0, 31.0, 4.0]);
        assert_eq!(foot.cubes[0].min, [-9.0, 0.0, -20.0]);
        assert_eq!(m.get("right_hind_leg").unwrap().origin, [-16.0, 16.0, 42.0]);
        // 33 cubes au total (6 tête + 1 mâchoire + 2 cou + 4 corps + 20 membres).
        let cubes: usize = count_cubes(&m);
        assert_eq!(cubes, 33);
    }

    fn count_cubes(part: &ModelPart) -> usize {
        part.cubes.len()
            + part
                .children
                .iter()
                .map(|(_, c)| count_cubes(c))
                .sum::<usize>()
    }

    /// Taille canonique du layer.
    #[test]
    fn texture_dragon() {
        assert_eq!(tex_size(), [256, 256]);
    }

    /// `setupAnim` vide : aucune rotation animée, quels que soient les paramètres.
    #[test]
    fn animation_dragon_vide() {
        let p = AnimParams {
            limb_swing: 0.3,
            limb_swing_amount: 0.8,
            head_yaw: 45.0,
            head_pitch: -10.0,
        };
        for name in [
            "head",
            "jaw",
            "neck",
            "body",
            "left_wing",
            "left_wing_tip",
            "left_front_leg",
            "left_front_leg_tip",
            "left_front_foot",
            "left_hind_leg",
            "left_hind_leg_tip",
        ] {
            assert_eq!(part_rotation(name, [0.1, 0.2, 0.3], &p), [0.1, 0.2, 0.3]);
        }
    }

    /// `renderToBuffer` émet 65 cubes (tête 7 + cou 17×2 + corps 4 + ailes 8 +
    /// pattes 12) et son animation dépend du battement et des échantillons de
    /// latency (ailes, cou, queue, tête).
    #[test]
    fn render_animated_emet_65_cubes_et_suit_les_echantillons() {
        use crate::render::entity::animation::EntityAnimationState;
        let model = build();
        let mut a = EntityAnimationState::default();
        let mut v0 = Vec::new();
        render_animated(&model, tex_size(), cgmath::Matrix4::from_scale(1.0), &a, &mut v0);
        assert_eq!(v0.len(), 65 * 24, "sommets = 65 cubes × 24");
        let mut i0 = Vec::new();
        crate::render::entity::model::append_quad_indices(0, v0.len(), &mut i0);
        assert_eq!(i0.len(), 65 * 36);
        assert!(i0.iter().all(|&i| (i as usize) < v0.len()));

        // Battement d'ailes : les positions changent avec `dragon_flap`.
        a.dragon_flap = 0.25;
        let mut v1 = Vec::new();
        render_animated(&model, tex_size(), cgmath::Matrix4::from_scale(1.0), &a, &mut v1);
        assert_eq!(v1.len(), v0.len());
        assert!(
            v0.iter().zip(&v1).any(|(x, y)| {
                (x.position[0] - y.position[0]).abs() > 1e-3
                    || (x.position[1] - y.position[1]).abs() > 1e-3
                    || (x.position[2] - y.position[2]).abs() > 1e-3
            }),
            "le battement doit déplacer les ailes"
        );

        // Latency yaw différent entre les segments : cou et queue s'incurvent.
        let mut b = EntityAnimationState::default();
        for (k, p) in b.dragon_latency.iter_mut().enumerate() {
            p[0] = k as f32 * 4.0;
            p[1] = 64.0 + (k as f32) * 0.25;
        }
        let mut v2 = Vec::new();
        render_animated(&model, tex_size(), cgmath::Matrix4::from_scale(1.0), &b, &mut v2);
        assert_eq!(v2.len(), 65 * 24);
        let dist = |a: &[crate::render::entity::EntityVertex],
                    b: &[crate::render::entity::EntityVertex]| {
            a.iter()
                .zip(b)
                .map(|(x, y)| {
                    (x.position[0] - y.position[0]).abs()
                        + (x.position[1] - y.position[1]).abs()
                        + (x.position[2] - y.position[2]).abs()
                })
                .fold(0.0f32, f32::max)
        };
        assert!(
            dist(&v0, &v2) > 1.0,
            "les segments de cou/queue/tête doivent se déplacer"
        );
    }

    /// `EnderDragonRenderer.render` : `Ry(−latency(7)[0]) · T(0,0,1) ·
    /// S(−1,−1,1) · T(0,−1,501,0)` avec `dragon_render = true`.
    #[test]
    fn render_world_transform_fidele_enderdragonrenderer() {
        use crate::render::entity::animation::EntityAnimationState;
        use crate::render::entity::{EntityRenderData, ModelKind};
        use cgmath::Transform as _;
        let data = EntityRenderData {
            model: ModelKind::EnderDragon,
            position: [0.0; 3],
            yaw: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            scale: 1.0,
            renderer_scale: [1.0; 3],
        };
        let mut anim = EntityAnimationState {
            dragon_render: true,
            ..EntityAnimationState::default()
        };
        anim.dragon_latency[7][0] = 90.0;
        let m = render_world_transform(&data, &anim);
        let p = m.transform_point(cgmath::Point3::new(0.0, 0.0, 0.0));
        // T(0,−1.501,0) → S(−1,−1,1) → T(0,0,1) → Ry(−90°) : (−1, 1.501, 0).
        assert!((p.x + 1.0).abs() < 1e-4, "x = {}", p.x);
        assert!((p.y - 1.501).abs() < 1e-4, "y = {}", p.y);
        assert!(p.z.abs() < 1e-4, "z = {}", p.z);
        // Sans échantillons : repli générique identique à `world_transform`.
        let fallback = EntityAnimationState::default();
        assert_eq!(
            render_world_transform(&data, &fallback),
            crate::render::entity::model::world_transform(&data)
        );
    }
}
