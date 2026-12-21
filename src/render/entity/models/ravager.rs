// render/entity/models/ravager.rs - Famille `RavagerModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.RavagerModel` — kinds `ModelKind::Ravager`.
// `LayerDefinition.create(mesh, 128, 128)`.
//
//   neck  texOffs(68, 73) box(-5, -1, -18, 10, 10, 18)  pivot (0, -7, 5.5)
//     head texOffs(0, 0)   box(-8, -20, -14, 16, 20, 16) pivot (0, 16, -17)
//          texOffs(0, 0)   box(-2, -6, -18, 4, 8, 4)
//       right_horn texOffs(74, 55) box(0, -14, -2, 2, 14, 4) pivot (-10, -14, -8)
//                  rot 1.0995574 rad (63°)
//       left_horn  idem mirroir, pivot (8, -14, -8)
//       mouth texOffs(0, 36) box(-8, 0, -16, 16, 3, 16) pivot (0, -2, 2)
//   body  texOffs(0, 55) box(-7, -10, -7, 14, 16, 20)
//         texOffs(0, 91) box(-6, 6, -7, 12, 13, 18)  pivot (0, 1, 2) rot π/2
//   right_hind_leg  texOffs(96, 0) box(-4, 0, -4, 8, 37, 8) pivot (-8, -13, 18)
//   left_hind_leg   idem mirroir, pivot (8, -13, 18)
//   right_front_leg texOffs(64, 0) box(-4, 0, -4, 8, 37, 8) pivot (-8, -13, -5)
//   left_front_leg  idem mirroir, pivot (8, -13, -5)
//
// `setupAnim` : tête (lacet direct ; la limite `getMaxHeadYRot() = 45` est
// appliquée par l'IA/BodyRotationControl, pas par le renderer) et pattes à
// `cos(limbSwing * 0.6662F) * 0.4 * limbSwingAmount`, opposées deux à deux
// (les postérieures suivent la phase, les antérieures la phase + π).
//
// `prepareMobModel` porté par [`part_pose_ext`] via `EntityAnimationState` :
// `ravager_attack_tick`, `ravager_stunned_tick`, `ravager_roar_tick` et
// `ravager_neck_x_rot` (valeur courante de `neck.xRot` relue avant
// réécriture), `partial_tick` soustrait comme Java. `neck.y/z/x`, `mouth.xRot`
// et `neck.xRot` (étourdi 0.21991149 rad) suivent `RavagerModel.java`.
use super::{apply_pose, clamp_head_yaw, swing, AnimParams};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::{PI, TAU};

/// `RavagerModel.createBodyLayer()`.
pub fn build() -> ModelPart {
    let head = ModelPart::new([0.0, 16.0, -17.0])
        .add_box([0, 0], [-8.0, -20.0, -14.0], [16.0, 20.0, 16.0])
        .add_box([0, 0], [-2.0, -6.0, -18.0], [4.0, 8.0, 4.0])
        .child(
            "right_horn",
            ModelPart::new([-10.0, -14.0, -8.0])
                .rotated([63.0, 0.0, 0.0])
                .add_box([74, 55], [0.0, -14.0, -2.0], [2.0, 14.0, 4.0]),
        )
        .child(
            "left_horn",
            ModelPart::new([8.0, -14.0, -8.0])
                .rotated([63.0, 0.0, 0.0])
                .add_box_mirrored([74, 55], [0.0, -14.0, -2.0], [2.0, 14.0, 4.0]),
        )
        .child(
            "mouth",
            ModelPart::new([0.0, -2.0, 2.0]).add_box(
                [0, 36],
                [-8.0, 0.0, -16.0],
                [16.0, 3.0, 16.0],
            ),
        );
    let leg = |origin: [f32; 3], tex_offs: [u32; 2], mirror: bool| {
        let part = ModelPart::new(origin);
        if mirror {
            part.add_box_mirrored(tex_offs, [-4.0, 0.0, -4.0], [8.0, 37.0, 8.0])
        } else {
            part.add_box(tex_offs, [-4.0, 0.0, -4.0], [8.0, 37.0, 8.0])
        }
    };
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "neck",
            ModelPart::new([0.0, -7.0, 5.5])
                .add_box([68, 73], [-5.0, -1.0, -18.0], [10.0, 10.0, 18.0])
                .child("head", head),
        )
        .child(
            "body",
            ModelPart::new([0.0, 1.0, 2.0])
                .rotated([90.0, 0.0, 0.0])
                .add_box([0, 55], [-7.0, -10.0, -7.0], [14.0, 16.0, 20.0])
                .add_box([0, 91], [-6.0, 6.0, -7.0], [12.0, 13.0, 18.0]),
        )
        .child("right_hind_leg", leg([-8.0, -13.0, 18.0], [96, 0], false))
        .child("left_hind_leg", leg([8.0, -13.0, 18.0], [96, 0], true))
        .child("right_front_leg", leg([-8.0, -13.0, -5.0], [64, 0], false))
        .child("left_front_leg", leg([8.0, -13.0, -5.0], [64, 0], true))
}

/// `LayerDefinition.create(mesh, 128, 128)`.
pub fn tex_size() -> [u32; 2] {
    [128, 128]
}

/// Rotation d'une partie (`RavagerModel.setupAnim`), à partir de la rotation
/// initiale du modèle (`base`).
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    let phase = p.limb_swing * TAU;
    let amount = p.limb_swing_amount;
    let yaw = clamp_head_yaw(p.head_yaw).to_radians();
    let pitch = p.head_pitch.to_radians();

    match name {
        // `this.head.xRot = p_103631_ * (PI/180)` ; `head.yRot = p_103630_ * ...`.
        "head" => [pitch, yaw, 0.0],
        // `f = 0.4F * p_103628_` : pattes opposées deux à deux.
        "right_hind_leg" => [swing(phase, amount, 0.4), 0.0, 0.0],
        "left_hind_leg" => [swing(phase + PI, amount, 0.4), 0.0, 0.0],
        "right_front_leg" => [swing(phase + PI, amount, 0.4), 0.0, 0.0],
        "left_front_leg" => [swing(phase, amount, 0.4), 0.0, 0.0],
        // `neck` (position, `prepareMobModel`) et `mouth` (attaque/rugissement)
        // sont portés par `part_pose_ext` (état), pas par ce chemin historique.
        _ => base,
    }
}

/// `Mth.triangleWave(value, period)` (`Mth.java:530-532`).
fn triangle_wave(value: f32, period: f32) -> f32 {
    ((value % period - period * 0.5).abs() - period * 0.25) / (period * 0.25)
}

/// `RavagerModel.prepareMobModel` + `setupAnim`.
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let mut pose = PartPose::rotation_only(part_rotation(name, base, p));
    let partial = state.partial_tick;
    let stunned = state.ravager_stunned_tick;
    let roar = state.ravager_roar_tick;
    let attack = state.ravager_attack_tick;
    let old_neck_x_rot = state.ravager_neck_x_rot;

    if attack > 0.0 {
        let l = attack;
        let f = triangle_wave(l - partial, 10.0);
        let f1 = (1.0 + f) * 0.5;
        let f2 = f1 * f1 * f1 * 12.0;
        let f3 = f2 * old_neck_x_rot.sin();
        let f4 = (((l - partial) / 10.0) * PI * 0.25).sin();
        let mut mouth_x_rot = (PI / 2.0) * f4;
        if l > 5.0 {
            mouth_x_rot = (((-4.0 + l) - partial) / 4.0).sin() * PI * 0.4;
        } else {
            mouth_x_rot = 0.15707964 * (PI * (l - partial) / 10.0).sin();
        }
        match name {
            "neck" => {
                // `neck.x` et `neck.xRot` ne sont pas réécrits dans la branche
                // d'attaque (valeurs persistantes de l'état).
                pose.offset[0] = state.ravager_neck_x;
                pose.offset[1] = -f3;
                pose.offset[2] = -6.5 + f2 - 5.5;
                pose.rotation[0] = old_neck_x_rot;
            }
            "mouth" => pose.rotation[0] = mouth_x_rot,
            _ => {}
        }
    } else {
        let f6 = -old_neck_x_rot.sin();
        let flag = stunned > 0.0;
        let neck_x = 0.0f32;
        let neck_x_rot = if flag { 0.21991149 } else { 0.0 };
        let mut mouth_x_rot = PI * if flag { 0.05 } else { 0.01 };
        let neck_x = if flag {
            let d0 = stunned / 40.0;
            (d0 * 10.0).sin() * 3.0
        } else {
            neck_x
        };
        if !flag && roar > 0.0 {
            let f7 = (((20.0 - roar) - partial) / 20.0 * PI * 0.25).sin();
            mouth_x_rot = (PI / 2.0) * f7;
        }
        match name {
            "neck" => {
                pose.offset[0] = neck_x;
                pose.offset[1] = -f6;
                pose.offset[2] = 0.0;
                pose.rotation[0] = neck_x_rot;
            }
            "mouth" => pose.rotation[0] = mouth_x_rot,
            _ => {}
        }
    }
    pose
}

/// `setupAnim` : applique `part_rotation` aux parties d'un modèle cloné.
pub fn animate(model: &mut ModelPart, p: &AnimParams) {
    apply_pose(model, &|name, base| part_rotation(name, base, p));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nombre de cubes d'un arbre (récursif).
    fn cubes(model: &ModelPart) -> usize {
        model.cubes.len()
            + model
                .children
                .iter()
                .map(|(_, child)| cubes(child))
                .sum::<usize>()
    }

    /// 12 cubes : corps 2, cou 1, tête 2, cornes 2, bouche 1, pattes 4.
    #[test]
    fn boites_ravager_vanilla() {
        let m = build();
        assert_eq!(m.children.len(), 6);
        assert_eq!(cubes(&m), 12);
        assert_eq!(m.get("neck").unwrap().cubes.len(), 1);
        assert_eq!(m.get("neck").unwrap().get("head").unwrap().cubes.len(), 2);
        // Cou.
        let neck = m.get("neck").unwrap();
        assert_eq!(neck.origin, [0.0, -7.0, 5.5]);
        assert_eq!(neck.cubes[0].tex_offs, [68, 73]);
        assert_eq!(neck.cubes[0].min, [-5.0, -1.0, -18.0]);
        assert_eq!(neck.cubes[0].max, [5.0, 9.0, 0.0]);
        // Tête massive + groin.
        let head = neck.get("head").unwrap();
        assert_eq!(head.origin, [0.0, 16.0, -17.0]);
        assert_eq!(head.cubes.len(), 2);
        assert_eq!(head.cubes[0].min, [-8.0, -20.0, -14.0]);
        assert_eq!(head.cubes[0].max, [8.0, 0.0, 2.0]);
        assert_eq!(head.cubes[1].min, [-2.0, -6.0, -18.0]);
        // Cornes inclinées à 63° (1.0995574 rad), gauche miroir.
        let right = head.get("right_horn").unwrap();
        assert_eq!(right.origin, [-10.0, -14.0, -8.0]);
        assert!((right.rotation[0] - 63.0).abs() < 1e-4);
        assert!(!right.cubes[0].mirror);
        let left = head.get("left_horn").unwrap();
        assert_eq!(left.origin, [8.0, -14.0, -8.0]);
        assert!(left.cubes[0].mirror);
        // Bouche.
        let mouth = head.get("mouth").unwrap();
        assert_eq!(mouth.origin, [0.0, -2.0, 2.0]);
        assert_eq!(mouth.cubes[0].tex_offs, [0, 36]);
        // Corps incliné à 90° (2 cubes).
        let body = m.get("body").unwrap();
        assert_eq!(body.origin, [0.0, 1.0, 2.0]);
        assert_eq!(body.rotation, [90.0, 0.0, 0.0]);
        assert_eq!(body.cubes.len(), 2);
        assert_eq!(body.cubes[0].tex_offs, [0, 55]);
        assert_eq!(body.cubes[1].tex_offs, [0, 91]);
        // Pattes hautes de 37 unités, texOffs 96/64, gauches miroir.
        for (name, origin, tex) in [
            ("right_hind_leg", [-8.0, -13.0, 18.0], [96, 0]),
            ("left_hind_leg", [8.0, -13.0, 18.0], [96, 0]),
            ("right_front_leg", [-8.0, -13.0, -5.0], [64, 0]),
            ("left_front_leg", [8.0, -13.0, -5.0], [64, 0]),
        ] {
            let part = m.get(name).unwrap();
            assert_eq!(part.origin, origin, "{}", name);
            assert_eq!(part.cubes[0].tex_offs, tex, "{}", name);
            assert_eq!(part.cubes[0].min, [-4.0, 0.0, -4.0], "{}", name);
            assert_eq!(part.cubes[0].max, [4.0, 37.0, 4.0], "{}", name);
        }
        assert!(m.get("left_hind_leg").unwrap().cubes[0].mirror);
        assert!(m.get("left_front_leg").unwrap().cubes[0].mirror);
    }

    /// `setupAnim` : tête (lacet direct, tangage direct) et pattes à
    /// `cos * 0.4 * amount`, opposées deux à deux.
    #[test]
    fn setup_anim_ravager() {
        let p = AnimParams {
            limb_swing: 0.5,
            limb_swing_amount: 1.0,
            head_yaw: 200.0,
            head_pitch: 15.0,
        };
        let head = part_rotation("head", [0.0; 3], &p);
        assert!((head[0].to_degrees() - 15.0).abs() < 1e-4);
        assert!(
            (head[1] - p.head_yaw.to_radians()).abs() < 1e-4,
            "lacet = {}",
            head[1]
        );
        let rh = part_rotation("right_hind_leg", [0.0; 3], &p)[0];
        let lh = part_rotation("left_hind_leg", [0.0; 3], &p)[0];
        let rf = part_rotation("right_front_leg", [0.0; 3], &p)[0];
        let lf = part_rotation("left_front_leg", [0.0; 3], &p)[0];
        // Amplitude Vanilla du ravager : 0.4 * amount (et non 1.4).
        assert!((rh - (-0.4)).abs() < 1e-5, "rh = {}", rh);
        assert!((lh - 0.4).abs() < 1e-5);
        assert!((rf - 0.4).abs() < 1e-5);
        assert!((lf - (-0.4)).abs() < 1e-5);
        assert!((rh + lh).abs() < 1e-5 && (rh - lf).abs() < 1e-5);
        // Amount nul → pattes au repos ; `neck`/`mouth` inchangés.
        let idle = AnimParams {
            limb_swing_amount: 0.0,
            ..p
        };
        for leg in [
            "right_hind_leg",
            "left_hind_leg",
            "right_front_leg",
            "left_front_leg",
        ] {
            assert!(
                part_rotation(leg, [0.0; 3], &idle)[0].abs() < 1e-6,
                "{}",
                leg
            );
        }
        assert_eq!(part_rotation("neck", [0.1, 0.2, 0.3], &p), [0.1, 0.2, 0.3]);
        assert_eq!(part_rotation("mouth", [0.1, 0.2, 0.3], &p), [0.1, 0.2, 0.3]);
    }

    /// `LayerDefinition.create(mesh, 128, 128)`.
    #[test]
    fn texture_ravager_128() {
        assert_eq!(tex_size(), [128, 128]);
    }

    /// `prepareMobModel` : attaque (triangleWave), étourdi (cou incliné),
    /// rugissement et repos (bouche entrouverte `π × 0.01`).
    #[test]
    fn animation_ravager_cou_et_bouche() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        // Attaque à 10 ticks : f = triangleWave(10, 10) = 1 → f2 = 12.
        let s = EntityAnimationState {
            ravager_attack_tick: 10.0,
            ..EntityAnimationState::default()
        };
        let neck = part_pose_ext("neck", [0.0; 3], &p, &s);
        assert_eq!(neck.offset, [0.0, 0.0, 0.0]);
        let mouth = part_pose_ext("mouth", [0.0; 3], &p, &s);
        assert!((mouth.rotation[0] - 1.5f32.sin() * PI * 0.4).abs() < 1e-5);

        // Attaque à 2 ticks, partial 0.5 : f = 0.4, f1 = 0.7, f2 = 4.116.
        let s = EntityAnimationState {
            partial_tick: 0.5,
            ravager_attack_tick: 2.0,
            ..EntityAnimationState::default()
        };
        let neck = part_pose_ext("neck", [0.0; 3], &p, &s);
        assert!((neck.offset[2] - (-6.5 + 4.116 - 5.5)).abs() < 1e-4);
        assert_eq!(neck.offset[1], 0.0);
        let mouth = part_pose_ext("mouth", [0.0; 3], &p, &s);
        assert!(
            (mouth.rotation[0] - 0.15707964 * (PI * 1.5 / 10.0).sin()).abs() < 1e-5
        );

        // Étourdi 20 ticks : neck.xRot = 0.21991149, neck.x = 3 sin(5),
        // bouche = π × 0.05.
        let s = EntityAnimationState {
            ravager_stunned_tick: 20.0,
            ..EntityAnimationState::default()
        };
        let neck = part_pose_ext("neck", [0.0; 3], &p, &s);
        assert!((neck.rotation[0] - 0.21991149).abs() < 1e-6);
        assert!((neck.offset[0] - 3.0 * 5.0f32.sin()).abs() < 1e-5);
        assert_eq!(neck.offset[1], 0.0);
        assert_eq!(neck.offset[2], 0.0);
        let mouth = part_pose_ext("mouth", [0.0; 3], &p, &s);
        assert!((mouth.rotation[0] - PI * 0.05).abs() < 1e-5);
        // Stun avec ancien neck.xRot : f6 = −sin(0.21991149) → y = +sin(...).
        let s_old = EntityAnimationState {
            ravager_stunned_tick: 20.0,
            ravager_neck_x_rot: 0.21991149,
            ..EntityAnimationState::default()
        };
        let neck = part_pose_ext("neck", [0.0; 3], &p, &s_old);
        assert!((neck.offset[1] - 0.21991149f32.sin()).abs() < 1e-5);

        // Rugissement à 10 ticks : bouche = (π/2)·sin(π/8).
        let s = EntityAnimationState {
            ravager_roar_tick: 10.0,
            ..EntityAnimationState::default()
        };
        let mouth = part_pose_ext("mouth", [0.0; 3], &p, &s);
        assert!((mouth.rotation[0] - (PI / 2.0) * (PI / 8.0).sin()).abs() < 1e-5);

        // Repos : bouche π × 0.01, cou aux positions d'origine.
        let s = EntityAnimationState::default();
        let mouth = part_pose_ext("mouth", [0.0; 3], &p, &s);
        assert!((mouth.rotation[0] - PI * 0.01).abs() < 1e-6);
        let neck = part_pose_ext("neck", [0.0; 3], &p, &s);
        assert_eq!(neck.offset, [0.0; 3]);
        assert_eq!(neck.rotation[0], 0.0);
    }
}
