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
// Passes de mort (`EnderDragonRenderer.render`, l. 44-110) :
//   · `dragon_exploding.png` (`RenderType.dragonExplosionAlpha`, vert alpha
//     `dragonDeathTime / 200`, shader `entity_alpha` : `discard` si
//     `texel.a < vertexColor.a`) et `DECAL` (`RenderType.entityDecal`,
//     texture du dragon, overlay rouge seulement si `hurtTime > 0`) remplacent
//     le corps (`render/entity/mod.rs`) ;
//   · `RenderType.lightning()` : 3 triangles par rayon, `i` de 0 à
//     `(f5 + f5²) / 2 × 60` (strictement), `f5 = (dragonDeathTime +
//     partialTick) / 200`, `f7 = min((f5 − 0.8) / 0.2, 1)` si `f5 > 0.8`,
//     six rotations `RandomSource.create(432L)`, longueurs `f3`/`f4`,
//     couleur `(255,255,255,j)` à l'origine (`j = 255 × (1 − f7)`) et
//     `(255,0,255,0)` aux pointes, mélange additif `SRC_ALPHA / ONE`
//     (`render/lightning.rs`). [`build_death_lightning`] produit ces sommets
//     dans l'espace monde ; `app/frame.rs` les publie au `LightningRenderer`.
use super::{apply_pose, AnimParams};
use crate::render::entity::model::ModelPart;
use crate::render::lightning::LightningVertex;
use crate::world::gen::rng::LegacyRandomSource;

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
use crate::render::entity::animation::DragonRenderState;
use crate::render::entity::model::{world_transform, PartPose};
use crate::render::entity::EntityRenderData;

/// `EnderDragonRenderer.render` (l. 42-50) : `T(pos) · Ry(−latency(7)[0]) ·
/// Rx((latency(5)[1] − latency(10)[1]) × 10°) · T(0,0,1) · S(−1,−1,1) ·
/// T(0,−1,501,0)`. Sans échantillons du runtime (`dragon_render == false`),
/// repli sur la transformée générique `LivingEntityRenderer` (l'axe Y reste
/// exact pour un yaw de mob ordinaire).
pub fn render_world_transform(
    data: &EntityRenderData,
    dragon: Option<&DragonRenderState>,
) -> Matrix4<f32> {
    let Some(anim) = dragon else {
        return world_transform(data);
    };
    let f = anim.latency[7][0];
    let f1 = (anim.latency[5][1] - anim.latency[10][1]) * 10.0;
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
    dragon: Option<&DragonRenderState>,
    out: &mut Vec<crate::render::entity::EntityVertex>,
) {
    let zero = DragonRenderState::default();
    let anim = dragon.unwrap_or(&zero);
    let f = anim.flap;
    let f2pi = f * std::f32::consts::TAU;
    let jaw_x = (f2pi.sin() + 1.0) * 0.2;
    let f1_raw = (f2pi - 1.0).sin() + 1.0;
    let f1 = (f1_raw * f1_raw + f1_raw * 2.0) * 0.05;
    let base = world
        * Matrix4::from_translation(Vector3::new(0.0, f1 - 2.0, -3.0))
        * Matrix4::from_angle_x(Rad((f1 * 2.0).to_radians()));

    let lat = |off: usize| anim.latency[off];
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
        let x_rot = f9 + anim.head_y_offsets[i] * deg * 1.5 * 5.0;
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
    let head_x_rot = wrap_degrees(anim.head_y_offsets[5]) * deg * 1.5 * 5.0;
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

/// `EnderDragonRenderer.render` (l. 81-110) : rayons `RenderType.lightning()`
/// émis pendant `dragonDeathTime > 0`, dans l'espace monde (transformée du
/// dragon puis translation `(0, -1, -2)`), prêts pour le mélange additif
/// `SRC_ALPHA / ONE` du `LightningRenderer`. Graine Vanilla `432L` et ordre
/// exact des tirages `nextFloat()`.
pub fn build_death_lightning(
    data: &EntityRenderData,
    dragon: Option<&DragonRenderState>,
) -> Vec<LightningVertex> {
    use cgmath::{Matrix4, Rad, Transform as _, Vector3};
    let Some(anim) = dragon else {
        return Vec::new();
    };
    if anim.death_time <= 0 {
        return Vec::new();
    }
    let f5 = (anim.death_time as f32 + anim.partial_tick) / 200.0;
    let f7 = if f5 > 0.8 {
        ((f5 - 0.8) / 0.2).min(1.0)
    } else {
        0.0
    };
    let mut randomsource = LegacyRandomSource::new(432);
    let base = render_world_transform(data, dragon)
        * Matrix4::from_translation(Vector3::new(0.0, -1.0, -2.0));
    const HALF_SQRT_3: f32 = 0.866_025_4; // Math.sqrt(3.0) / 2.0
    let j = (255.0 * (1.0 - f7)) as i32;
    let origin_color = [1.0, 1.0, 1.0, (j as f32) / 255.0];
    let tip_color = [1.0, 0.0, 1.0, 0.0];
    let limit = (f5 + f5 * f5) / 2.0 * 60.0;
    let mut out = Vec::new();
    let mut i = 0i32;
    while (i as f32) < limit {
        let mut m = base;
        m = m * Matrix4::from_angle_x(Rad((randomsource.next_float() * 360.0).to_radians()));
        m = m * Matrix4::from_angle_y(Rad((randomsource.next_float() * 360.0).to_radians()));
        m = m * Matrix4::from_angle_z(Rad((randomsource.next_float() * 360.0).to_radians()));
        m = m * Matrix4::from_angle_x(Rad((randomsource.next_float() * 360.0).to_radians()));
        m = m * Matrix4::from_angle_y(Rad((randomsource.next_float() * 360.0).to_radians()));
        m = m * Matrix4::from_angle_z(Rad(
            (randomsource.next_float() * 360.0 + f5 * 90.0).to_radians(),
        ));
        let f3 = randomsource.next_float() * 20.0 + 5.0 + f7 * 10.0;
        let f4 = randomsource.next_float() * 2.0 + 1.0 + f7 * 2.0;
        let v0 = m.transform_point(cgmath::Point3::new(0.0, 0.0, 0.0));
        let v2 = m.transform_point(cgmath::Point3::new(
            -HALF_SQRT_3 * f4,
            f3,
            -0.5 * f4,
        ));
        let v3 = m.transform_point(cgmath::Point3::new(
            HALF_SQRT_3 * f4,
            f3,
            -0.5 * f4,
        ));
        let v4 = m.transform_point(cgmath::Point3::new(0.0, f3, f4));
        let origin = LightningVertex {
            position: [v0.x, v0.y, v0.z],
            color: origin_color,
        };
        let a = LightningVertex {
            position: [v2.x, v2.y, v2.z],
            color: tip_color,
        };
        let b = LightningVertex {
            position: [v3.x, v3.y, v3.z],
            color: tip_color,
        };
        let c = LightningVertex {
            position: [v4.x, v4.y, v4.z],
            color: tip_color,
        };
        // Ordre Vanilla `vertex01/vertex2/vertex3`, puis `01/3/4`, `01/4/2`.
        out.extend_from_slice(&[origin, a, b, origin, b, c, origin, c, a]);
        i += 1;
    }
    out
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
        use crate::render::entity::animation::DragonRenderState;
        let model = build();
        let mut a = DragonRenderState::default();
        let mut v0 = Vec::new();
        render_animated(&model, tex_size(), cgmath::Matrix4::from_scale(1.0), Some(&a), &mut v0);
        assert_eq!(v0.len(), 65 * 24, "sommets = 65 cubes × 24");
        let mut i0 = Vec::new();
        crate::render::entity::model::append_quad_indices(0, v0.len(), &mut i0);
        assert_eq!(i0.len(), 65 * 36);
        assert!(i0.iter().all(|&i| (i as usize) < v0.len()));

        // Battement d'ailes : les positions changent avec `dragon_flap`.
        a.flap = 0.25;
        let mut v1 = Vec::new();
        render_animated(&model, tex_size(), cgmath::Matrix4::from_scale(1.0), Some(&a), &mut v1);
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
        let mut b = DragonRenderState::default();
        for (k, p) in b.latency.iter_mut().enumerate() {
            p[0] = k as f32 * 4.0;
            p[1] = 64.0 + (k as f32) * 0.25;
        }
        let mut v2 = Vec::new();
        render_animated(&model, tex_size(), cgmath::Matrix4::from_scale(1.0), Some(&b), &mut v2);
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
        use crate::render::entity::animation::DragonRenderState;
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
        let mut anim = DragonRenderState::default();
        anim.latency[7][0] = 90.0;
        let m = render_world_transform(&data, Some(&anim));
        let p = m.transform_point(cgmath::Point3::new(0.0, 0.0, 0.0));
        // T(0,−1.501,0) → S(−1,−1,1) → T(0,0,1) → Ry(−90°) : (−1, 1.501, 0).
        assert!((p.x + 1.0).abs() < 1e-4, "x = {}", p.x);
        assert!((p.y - 1.501).abs() < 1e-4, "y = {}", p.y);
        assert!(p.z.abs() < 1e-4, "z = {}", p.z);
        // Sans échantillons : repli générique identique à `world_transform`.
        assert_eq!(
            render_world_transform(&data, None),
            crate::render::entity::model::world_transform(&data)
        );
    }

    fn dragon_render_data() -> (EntityRenderData, crate::render::entity::EntityVisualData) {
        use crate::render::entity::{EntityRenderData, EntityVisualData, ModelKind};
        let data = EntityRenderData {
            model: ModelKind::EnderDragon,
            position: [0.0, 100.0, 0.0],
            yaw: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            scale: 1.0,
            renderer_scale: [1.0; 3],
        };
        let mut visuals = EntityVisualData::default();
        visuals.animation.damage_overlay = true;
        visuals.animation.death_time = 0.5;
        (data, visuals)
    }

    /// `EnderDragonRenderer.render` l. 44-67 : `dragonDeathTime > 0` remplace
    /// le corps par `dragonExplosionAlpha` (alpha `deathTime / 200`) puis
    /// `DECAL` (sans overlay rouge si `hurtTime == 0`), suivi des yeux ; le
    /// corps vivant reste une passe normale.
    #[test]
    fn passes_de_mort_exploding_decal_et_yeux() {
        use crate::render::entity::animation::DragonRenderState;
        use crate::render::entity::{entity_layers_ext, DRAGON_EXPLODING_TEXTURE};
        let (data, mut visuals) = dragon_render_data();

        // Mort à dragonDeathTime = 100 (alpha 0.5), hurtTime = 0.
        visuals.dragon = Some(Box::new(DragonRenderState {
            death_time: 100,
            hurt_overlay: false,
            partial_tick: 0.5,
            ..Default::default()
        }));
        let layers = entity_layers_ext(&data, &visuals);
        assert_eq!(layers.len(), 3, "explosion + decal + yeux");
        assert_eq!(layers[0].texture_path, DRAGON_EXPLODING_TEXTURE);
        assert!(layers[0].explosion && !layers[0].decal);
        assert!((layers[0].tint[3] - 0.5).abs() < 1e-6);
        assert!(layers[0]
            .vertices
            .iter()
            .all(|v| (v.tint[3] - 0.5).abs() < 1e-6));
        assert_eq!(
            layers[1].texture_path,
            "minecraft/textures/entity/enderdragon/dragon.png"
        );
        assert!(!layers[1].explosion && layers[1].decal);
        // Mort sans `hurtTime > 0` : pas d'overlay rouge sur le decal, même
        // si `damage_overlay`/`death_time` (LivingEntity) sont vrais.
        assert!(layers[1]
            .vertices
            .iter()
            .all(|v| (v.tint[1] - 1.0).abs() < 1e-6 && (v.tint[2] - 1.0).abs() < 1e-6));
        assert_eq!(
            layers[2].texture_path,
            "minecraft/textures/entity/enderdragon/dragon_eyes.png"
        );
        assert!(layers[2].emissive && !layers[2].explosion && !layers[2].decal);

        // Avec `hurtTime > 0` : le decal porte l'overlay rouge Vanilla
        // (`1 - 178/255` sur G et B).
        visuals.dragon = Some(Box::new(DragonRenderState {
            death_time: 100,
            hurt_overlay: true,
            partial_tick: 0.0,
            ..Default::default()
        }));
        let layers = entity_layers_ext(&data, &visuals);
        let factor = 1.0 - 178.0 / 255.0;
        assert!(layers[1]
            .vertices
            .iter()
            .all(|v| (v.tint[1] - factor).abs() < 1e-5 && (v.tint[2] - factor).abs() < 1e-5));

        // Dragon vivant : pas de passe explosion/decal spéciale.
        visuals.animation.damage_overlay = false;
        visuals.animation.death_time = 0.0;
        visuals.dragon = Some(Box::new(DragonRenderState::default()));
        let layers = entity_layers_ext(&data, &visuals);
        assert!(layers.iter().all(|l| !l.explosion && !l.decal));
        assert_eq!(
            layers[0].texture_path,
            "minecraft/textures/entity/enderdragon/dragon.png"
        );
        assert_eq!(
            layers[1].texture_path,
            "minecraft/textures/entity/enderdragon/dragon_eyes.png"
        );
    }

    /// `EnderDragonRenderer.render` l. 81-110 : rayons `RenderType.lightning()`
    /// déterministes (`RandomSource.create(432L)`), compte
    /// `ceil((f5 + f5²)/2 × 60)`, 3 triangles par rayon, couleurs
    /// `(255,255,255,j)` et `(255,0,255,0)`.
    #[test]
    fn rayons_de_mort_lightning_fideles_a_enderdragonrenderer() {
        use crate::render::entity::animation::DragonRenderState;
        let (data, _) = dragon_render_data();
        let mut state = DragonRenderState {
            death_time: 100,
            partial_tick: 0.5,
            ..Default::default()
        };
        let rays = build_death_lightning(&data, Some(&state));
        let f5 = (100.0f32 + 0.5) / 200.0;
        let limit = (f5 + f5 * f5) / 2.0 * 60.0;
        let mut expected_rays = 0;
        while (expected_rays as f32) < limit {
            expected_rays += 1;
        }
        assert_eq!(expected_rays, 23, "borne Java (f5 + f5²)/2×60");
        assert_eq!(rays.len(), expected_rays * 9, "3 triangles = 9 sommets/rayon");
        // Première rayon : f7 = 0, j = 255 → origine blanche alpha 1, pointes
        // magenta alpha 0 ; positions finies.
        assert_eq!(rays[0].color, [1.0, 1.0, 1.0, 1.0]);
        assert_eq!(rays[1].color, [1.0, 0.0, 1.0, 0.0]);
        assert_eq!(rays[2].color, [1.0, 0.0, 1.0, 0.0]);
        assert!(rays.iter().all(|v| v.position.iter().all(|c| c.is_finite())));
        assert_eq!(rays, build_death_lightning(&data, Some(&state)), "déterministe");
        // Tous les sommets d'un même rayon partagent leur origine (vertex01).
        for tri in rays.chunks(9) {
            assert_eq!(tri[0], tri[3]);
            assert_eq!(tri[0], tri[6]);
        }

        // f5 = 0.9 → f7 = min((0.9−0.8)/0.2, 1) = 0.5 ; j = 127.
        state.death_time = 180;
        state.partial_tick = 0.0;
        let rays = build_death_lightning(&data, Some(&state));
        let f5 = 180.0f32 / 200.0;
        let limit = (f5 + f5 * f5) / 2.0 * 60.0;
        let mut expected_rays = 0;
        while (expected_rays as f32) < limit {
            expected_rays += 1;
        }
        assert_eq!(rays.len(), expected_rays * 9);
        assert!((rays[0].color[3] - 127.0 / 255.0).abs() < 1e-6);

        // DeathTime nul : aucun rayon.
        state.death_time = 0;
        assert!(build_death_lightning(&data, Some(&state)).is_empty());
        assert!(build_death_lightning(&data, None).is_empty());
    }
}
