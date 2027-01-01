// render/entity/models/allay.rs - Famille `AllayModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.AllayModel` — kind `ModelKind::Allay`.
// **Vérifié : `AllayModel` n'étend PAS `VexModel` en 1.20.1** (contrairement
// au soupçon) : c'est un `HierarchicalModel<Allay>` à géométrie propre
// (racine à y = 23.5, corps à deux boîtes, bras fins gonflés −0.01, ailes
// planes) ; la texture allay (32x32) est la seule chose partagée avec le Vex.
//
//   `createBodyLayer()` (LayerDefinition.create(mesh, 32, 32)) :
//     root (vide) pivot (0, 23.5, 0) ;
//     head  texOffs( 0, 0) box(-2.5, -5, -2.5, 5, 5, 5)  pivot (0, -3.99, 0)
//     body  texOffs( 0,10) box(-1.5,  0, -1, 3, 4, 2)
//           texOffs( 0,16) box(-1.5,  0, -1, 3, 5, 2) gonflé −0.2, pivot (0, -4, 0)
//     right_arm texOffs(23, 0) box(-0.75, -0.5, -1, 1, 4, 2) gonflé −0.01, pivot (-1.75, 0.5, 0)
//     left_arm  texOffs(23, 6) box(-0.25, -0.5, -1, 1, 4, 2) gonflé −0.01, pivot ( 1.75, 0.5, 0)
//     right_wing texOffs(16,14) box(0, 1, 0, 0, 5, 8)  pivot (-0.5, 0, 0.6)
//     left_wing  texOffs(16,14) box(0, 1, 0, 0, 5, 8)  pivot ( 0.5, 0, 0.6)
//
//   `setupAnim` : ailes `xRot = 0.43633232 * (1 − f4)` et
//   `yRot = ∓π/4 ± (cos(age * 20° + limbSwing) * π * 0.15 + amount)`, corps
//   `xRot = f4 * π/4` (`f4 = min(amount / 0.3, 1)`), bras `zRot = ±f14`
//   (`f14 = 0.43633232 − cos(age * 9° + 1.5π) * π * 0.075 * (1 − f4)`).
//
// Portés par [`part_pose_ext`] via `EntityAnimationState` : `age_in_ticks`
// (remplace l'horloge historique), `holding_item_animation`,
// `allay_dancing`, `allay_spinning`, `allay_spinning_progress`,
// `root.y += cos(age·9°)·0.25·(1−f4)` (`PartPose.offset`) et la branche
// dansante (root/head/bras) ; `part_rotation` garde le chemin historique.
//
// `limbSwing` brut : `EntityAnimationState::limb_swing_raw` (position
// `WalkAnimationState` non modulo) alimenté par `Mob::render_visuals_at` ; le
// chemin historique sans état (`part_rotation`) reconstruit
// `limb_swing × 2π / 0.6662` modulo un cycle.
use super::{apply_pose, clamp_head_yaw, raw_limb_swing, AnimParams};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::{PI, TAU};

/// `AllayModel.createBodyLayer()`.
pub fn build() -> ModelPart {
    ModelPart::new([0.0, 23.5, 0.0])
        .child(
            "head",
            ModelPart::new([0.0, -3.99, 0.0]).add_box([0, 0], [-2.5, -5.0, -2.5], [5.0, 5.0, 5.0]),
        )
        .child(
            "body",
            ModelPart::new([0.0, -4.0, 0.0])
                .add_box([0, 10], [-1.5, 0.0, -1.0], [3.0, 4.0, 2.0])
                .add_box_inflated([0, 16], [-1.5, 0.0, -1.0], [3.0, 5.0, 2.0], -0.2)
                .child(
                    "right_arm",
                    ModelPart::new([-1.75, 0.5, 0.0]).add_box_inflated(
                        [23, 0],
                        [-0.75, -0.5, -1.0],
                        [1.0, 4.0, 2.0],
                        -0.01,
                    ),
                )
                .child(
                    "left_arm",
                    ModelPart::new([1.75, 0.5, 0.0]).add_box_inflated(
                        [23, 6],
                        [-0.25, -0.5, -1.0],
                        [1.0, 4.0, 2.0],
                        -0.01,
                    ),
                )
                .child(
                    "right_wing",
                    ModelPart::new([-0.5, 0.0, 0.6]).add_box(
                        [16, 14],
                        [0.0, 1.0, 0.0],
                        [0.0, 5.0, 8.0],
                    ),
                )
                .child(
                    "left_wing",
                    ModelPart::new([0.5, 0.0, 0.6]).add_box(
                        [16, 14],
                        [0.0, 1.0, 0.0],
                        [0.0, 5.0, 8.0],
                    ),
                ),
        )
}

/// `LayerDefinition.create(mesh, 32, 32)`.
pub fn tex_size() -> [u32; 2] {
    [32, 32]
}

/// Rotation d'une partie (`AllayModel.setupAnim`), à partir de la rotation
/// initiale du modèle (`base`).
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    // `ageInTicks` non exposé : la phase de marche 0..1 (2π) sert d'horloge
    // (elle remplace aussi le `limbSwing` brut additionné par Java).
    let age = p.limb_swing * TAU / 0.6662;
    let limb_swing = p.limb_swing * TAU / 0.6662;
    let amount = p.limb_swing_amount;
    let yaw = clamp_head_yaw(p.head_yaw).to_radians();
    let pitch = p.head_pitch.to_radians();

    // `f = age * 20° + limbSwing` ; `f1 = cos(f) * π * 0.15 + amount`.
    let f = age * 20.0f32.to_radians() + limb_swing;
    let f1 = f.cos() * PI * 0.15 + amount;
    // `f3 = age * 9°` ; `f4 = min(amount / 0.3, 1)` ; `f5 = 1 − f4` ; `f6 = 0`.
    let f3 = age * 9.0f32.to_radians();
    let f4 = (amount / 0.3).min(1.0);
    let f5 = 1.0 - f4;
    // `f14` : ciseau des bras (`f13 = f5` car `f6 = 0`).
    let f14 = 0.43633232 - (f3 + PI * 1.5).cos() * PI * 0.075 * f5;

    match name {
        // Tête : `xRot = headPitch`, `yRot = netHeadYaw` (hors danse).
        "head" => [pitch, yaw, base[2]],
        // Ailes : `xRot` suit `f4`, `yRot` bat avec `f1` (opposées).
        "right_wing" => [0.43633232 * (1.0 - f4), -PI / 4.0 + f1, base[2]],
        "left_wing" => [0.43633232 * (1.0 - f4), PI / 4.0 - f1, base[2]],
        // Corps : incliné par la marche (`f4 * π/4`).
        "body" => [f4 * PI / 4.0, base[1], base[2]],
        // Bras : `xRot = f12 = 0` (pas d'item), `zRot = ±f14`, `yRot = 0`.
        "right_arm" => [0.0, 0.0, f14],
        "left_arm" => [0.0, 0.0, -f14],
        _ => base,
    }
}

/// `AllayModel.setupAnim` complet (âge, objet tenu, danse/tournoiement).
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let mut pose = PartPose::rotation_only(base);
    let age = state.age_in_ticks;
    let limb_swing = raw_limb_swing(p, state.limb_swing_raw);
    let amount = p.limb_swing_amount;
    let yaw = clamp_head_yaw(p.head_yaw).to_radians();
    let pitch = p.head_pitch.to_radians();

    let f = age * 20.0f32.to_radians() + limb_swing;
    let f1 = f.cos() * PI * 0.15 + amount;
    let f3 = age * 9.0f32.to_radians();
    let f4 = (amount / 0.3).min(1.0);
    let f5 = 1.0 - f4;
    let f6 = state.holding_item_animation;

    if state.allay_dancing {
        let f7 = age * 8.0f32.to_radians() + limb_swing;
        let f8 = f7.cos() * 16.0f32.to_radians();
        let f9 = state.allay_spinning_progress;
        let f10 = f7.cos() * 14.0f32.to_radians();
        let f11 = f7.cos() * 30.0f32.to_radians();
        if name == "root" {
            pose.rotation[1] = if state.allay_spinning {
                12.566371 * f9
            } else {
                0.0
            };
            pose.rotation[2] = f8 * (1.0 - f9);
        } else if name == "head" {
            pose.rotation = [0.0, f11 * (1.0 - f9), f10 * (1.0 - f9)];
        }
    } else {
        match name {
            "root" => {
                pose.rotation[1] = 0.0;
                pose.rotation[2] = 0.0;
            }
            "head" => pose.rotation = [pitch, yaw, 0.0],
            _ => {}
        }
    }

    match name {
        "right_wing" => {
            pose.rotation = [
                0.43633232 * (1.0 - f4),
                -PI / 4.0 + f1,
                base[2],
            ];
        }
        "left_wing" => {
            pose.rotation = [
                0.43633232 * (1.0 - f4),
                PI / 4.0 - f1,
                base[2],
            ];
        }
        "body" => {
            pose.rotation = [f4 * PI / 4.0, base[1], base[2]];
        }
        "right_arm" => {
            let f12 = f6 * (-PI / 3.0 + f4 * (-1.134464 + PI / 3.0));
            pose.rotation = [f12, 0.27925268 * f6, 0.43633232];
        }
        "left_arm" => {
            let f12 = f6 * (-PI / 3.0 + f4 * (-1.134464 + PI / 3.0));
            pose.rotation = [f12, -0.27925268 * f6, -0.43633232];
        }
        _ => {}
    }

    // `f13 = f5 · (1 − f6)`, `f14 = 0.43633232 − cos(f3 + 1.5π)·π·0.075·f13`.
    let f13 = f5 * (1.0 - f6);
    let f14 = 0.43633232 - (f3 + PI * 1.5).cos() * PI * 0.075 * f13;
    match name {
        "right_arm" => pose.rotation[2] = f14,
        "left_arm" => pose.rotation[2] = -f14,
        "root" => pose.offset[1] = f3.cos() * 0.25 * f5,
        _ => {}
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

    /// Boîtes et pivots exacts de `createBodyLayer` : 7 cubes (tête, corps 2
    /// boîtes, 2 bras, 2 ailes) sous `root` (0, 23.5, 0).
    #[test]
    fn boites_allay_vanilla() {
        let m = build();
        assert_eq!(m.origin, [0.0, 23.5, 0.0]);
        assert_eq!(m.get("head").unwrap().origin, [0.0, -3.99, 0.0]);
        assert_eq!(m.get("head").unwrap().cubes[0].tex_offs, [0, 0]);
        assert_eq!(m.get("head").unwrap().cubes[0].max, [2.5, 0.0, 2.5]);
        let body = m.get("body").unwrap();
        assert_eq!(body.origin, [0.0, -4.0, 0.0]);
        assert_eq!(body.cubes.len(), 2);
        assert_eq!(body.cubes[0].tex_offs, [0, 10]);
        assert_eq!(body.cubes[1].tex_offs, [0, 16]);
        assert_eq!(body.cubes[1].inflate, -0.2);
        assert_eq!(body.cubes[1].max, [1.5, 5.0, 1.0]);
        assert_eq!(body.get("right_arm").unwrap().origin, [-1.75, 0.5, 0.0]);
        assert_eq!(body.get("right_arm").unwrap().cubes[0].tex_offs, [23, 0]);
        assert_eq!(body.get("right_arm").unwrap().cubes[0].inflate, -0.01);
        assert_eq!(body.get("left_arm").unwrap().cubes[0].tex_offs, [23, 6]);
        assert_eq!(body.get("right_wing").unwrap().origin, [-0.5, 0.0, 0.6]);
        assert_eq!(body.get("left_wing").unwrap().origin, [0.5, 0.0, 0.6]);
        assert_eq!(
            body.get("right_wing").unwrap().cubes[0].size(),
            [0.0, 5.0, 8.0]
        );
        // Total : 1 + 2 + 1 + 1 + 1 + 1.
        let cubes = m.get("head").unwrap().cubes.len() + body.cubes.len() + 4;
        assert_eq!(cubes, 7);
        assert_eq!(tex_size(), [32, 32]);
    }

    /// Bornes d'animation : ailes `xRot ∈ [0, 0.43633232]`, `yRot` autour de
    /// ∓π/4, corps `xRot ∈ [0, π/4]`, bras `zRot = ±f14` bornés.
    #[test]
    fn bornes_animation_allay() {
        for i in 0..=20 {
            for amount in [0.0f32, 0.15, 0.5, 1.0] {
                let p = AnimParams {
                    limb_swing: i as f32 / 20.0,
                    limb_swing_amount: amount,
                    head_yaw: 30.0,
                    head_pitch: -15.0,
                };
                let rw = part_rotation("right_wing", [0.0; 3], &p);
                let lw = part_rotation("left_wing", [0.0; 3], &p);
                assert!((0.0..=0.43633232 + 1e-6).contains(&rw[0]));
                assert!(rw[0] == lw[0]);
                assert!(rw[1] >= -PI / 4.0 - PI * 0.15 - amount - 1e-5);
                assert!(rw[1] <= -PI / 4.0 + PI * 0.15 + amount + 1e-5);
                assert!((rw[1] + PI / 4.0 + (lw[1] - PI / 4.0)).abs() < 1e-5);
                let body = part_rotation("body", [0.0; 3], &p);
                assert!((0.0..=PI / 4.0 + 1e-6).contains(&body[0]));
                let ra = part_rotation("right_arm", [0.0; 3], &p);
                let la = part_rotation("left_arm", [0.0; 3], &p);
                assert!((ra[2] + la[2]).abs() < 1e-6, "bras opposés");
                assert!(ra[2] >= 0.43633232 - PI * 0.075 - 1e-5);
                assert!(ra[2] <= 0.43633232 + PI * 0.075 + 1e-5);
                let head = part_rotation("head", [0.0; 3], &p);
                assert!((head[0] - (-15.0f32).to_radians()).abs() < 1e-5);
                assert!((head[1] - 30.0f32.to_radians()).abs() < 1e-5);
            }
        }
    }

    /// `setupAnim` étendu : âge, objet tenu, flottement, danse et
    /// tournoiement.
    #[test]
    fn animation_allay_etendue() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.3,
            head_yaw: 20.0,
            head_pitch: -10.0,
        };
        let s = EntityAnimationState {
            age_in_ticks: 5.0,
            ..EntityAnimationState::default()
        };
        let root = part_pose_ext("root", [0.0; 3], &p, &s);
        // f3 = 5 × 9° ; f4 = min(0.3/0.3,1) = 1 → f5 = 0 : pas de flottement.
        assert_eq!(root.offset[1], 0.0);
        let body = part_pose_ext("body", [0.0; 3], &p, &s);
        assert!((body.rotation[0] - PI / 4.0).abs() < 1e-6);
        let f = 5.0f32 * 20.0f32.to_radians();
        let f1 = f.cos() * PI * 0.15 + 0.3;
        let rw = part_pose_ext("right_wing", [0.0; 3], &p, &s);
        assert_eq!(rw.rotation[0], 0.0);
        assert!((rw.rotation[1] - (-PI / 4.0 + f1)).abs() < 1e-5);
        let lw = part_pose_ext("left_wing", [0.0; 3], &p, &s);
        assert!((lw.rotation[1] - (PI / 4.0 - f1)).abs() < 1e-5);

        // Objet tenu : bras xRot = f6 × lerp(f4, −π/3, −1.134464), yRot ±.
        let held = EntityAnimationState {
            age_in_ticks: 5.0,
            holding_item_animation: 1.0,
            ..EntityAnimationState::default()
        };
        let ra = part_pose_ext("right_arm", [0.0; 3], &p, &held);
        assert!((ra.rotation[0] + 1.134464).abs() < 1e-5);
        assert!((ra.rotation[1] - 0.27925268).abs() < 1e-5);
        let la = part_pose_ext("left_arm", [0.0; 3], &p, &held);
        assert!((la.rotation[1] + 0.27925268).abs() < 1e-5);
        // f13 = f5·(1−f6) = 0 → zRot = ±0.43633232.
        assert!((ra.rotation[2] - 0.43633232).abs() < 1e-6);
        assert!((la.rotation[2] + 0.43633232).abs() < 1e-6);

        // Sans amount : f5 = 1 → flottement cos(f3)·0.25.
        let idle_p = AnimParams {
            limb_swing_amount: 0.0,
            ..p
        };
        let root = part_pose_ext("root", [0.0; 3], &idle_p, &s);
        let f3 = 5.0f32 * 9.0f32.to_radians();
        assert!((root.offset[1] - f3.cos() * 0.25).abs() < 1e-5);
        // f14 = 0.43633232 − cos(f3 + 1.5π)·π·0.075.
        let ra = part_pose_ext("right_arm", [0.0; 3], &idle_p, &s);
        let f14 = 0.43633232 - (f3 + PI * 1.5).cos() * PI * 0.075;
        assert!((ra.rotation[2] - f14).abs() < 1e-5);

        // Danse : head.zRot/yRot = f10/f11 · (1−f9), root.zRot = f8·(1−f9).
        let dancing = EntityAnimationState {
            age_in_ticks: 5.0,
            allay_dancing: true,
            allay_spinning: false,
            allay_spinning_progress: 0.25,
            ..EntityAnimationState::default()
        };
        let head = part_pose_ext("head", [0.0; 3], &p, &dancing);
        let f7 = 5.0f32 * 8.0f32.to_radians();
        assert!((head.rotation[2] - f7.cos() * 14.0f32.to_radians() * 0.75).abs() < 1e-5);
        assert!((head.rotation[1] - f7.cos() * 30.0f32.to_radians() * 0.75).abs() < 1e-5);
        assert_eq!(head.rotation[0], 0.0);
        let root = part_pose_ext("root", [0.0; 3], &p, &dancing);
        assert!((root.rotation[2] - f7.cos() * 16.0f32.to_radians() * 0.75).abs() < 1e-5);
        assert_eq!(root.rotation[1], 0.0);

        // Tournoiement : root.yRot = 12.566371·f9.
        let spinning = EntityAnimationState {
            allay_dancing: true,
            allay_spinning: true,
            allay_spinning_progress: 0.5,
            ..EntityAnimationState::default()
        };
        let root = part_pose_ext("root", [0.0; 3], &p, &spinning);
        assert!((root.rotation[1] - 12.566371 * 0.5).abs() < 1e-5);
    }

    /// `limbSwing` brut non modulo : même phase 0..1 mais cycles écoulés
    /// différents → `cos(age·20° + limbSwing)` diffère (AllayModel.java).
    #[test]
    fn allay_limb_swing_brut_non_modulo() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.3,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        let age = 5.0f32;
        let raw = 2.0f32;
        let state = EntityAnimationState {
            age_in_ticks: age,
            limb_swing_raw: raw,
            ..EntityAnimationState::default()
        };
        let rw = part_pose_ext("right_wing", [0.0; 3], &p, &state);
        let f = age * 20.0f32.to_radians() + raw;
        let f1 = f.cos() * PI * 0.15 + 0.3;
        assert!((rw.rotation[1] - (-PI / 4.0 + f1)).abs() < 1e-5);
    }

}
