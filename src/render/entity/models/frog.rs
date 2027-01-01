// render/entity/models/frog.rs - Famille `FrogModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.FrogModel.createBodyLayer`
// (`LayerDefinitions.FROG`, texture 48x48) — kinds `ModelKind::Frog`.
//
//   root(0,24,0) → body(0,-2,4) texOffs(3,1)+texOffs(23,22)
//     head(0,-2,-1) texOffs(23,13)+texOffs(0,13) → eyes(-0.5,0,2)
//       right_eye(-1.5,-3,-6.5) texOffs(0,0)  left_eye(2.5,-3,-6.5) texOffs(0,5)
//     croaking_body(0,-1,-5) texOffs(26,5) inflate -0.1
//     tongue(0,-1.01,1) texOffs(17,13)
//     left_arm(4,-1,-6.5) texOffs(0,32) → left_hand(0,3,-1) texOffs(18,40)
//     right_arm(-4,-1,-6.5) texOffs(0,38) → right_hand(0,3,0) texOffs(2,40)
//   left_leg(3.5,-3,4) texOffs(14,25) → left_foot(2,3,0) texOffs(2,32)
//   right_leg(-3.5,-3,4) texOffs(0,25) → right_foot(-2,3,0) texOffs(18,32)
//
// 16 boîtes (yeux, langue et « croaking_body » inclus — portage géométrie).
//
// `FrogModel.setupAnim` (l.66-79) : keyframes `FrogAnimation`
// (FROG_JUMP/CROAK/TONGUE/SWIM/WALK/IDLE_WATER), `croakingBody.visible =
// croakAnimationState.isStarted()`. Porté par [`part_pose_ext`] via
// `EntityAnimationState::{frog_jump_ticks, frog_croak_ticks, frog_tongue_ticks,
// frog_idle_water_ticks, in_water}` (ticks écoulés, `Option` = état démarré ;
// `in_water` tient lieu d'`isInWaterOrBubble`). Les canaux rotation/position/
// échelle sont lus par `animation::sample_bone`. `part_rotation` reste `base`.
// `animateWalk` utilise `limbSwing` brut non modulo
// (`EntityAnimationState::limb_swing_raw`, position `WalkAnimationState`).
use super::{apply_pose, animation_defs as anim, raw_limb_swing, AnimParams};
use crate::render::entity::animation::{sample_bone, AnimationDef, EntityAnimationState};
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::TAU;

/// `FrogModel.createBodyLayer` : racine vide (0,24,0) + 16 boîtes.
pub fn build() -> ModelPart {
    let body = ModelPart::new([0.0, -2.0, 4.0])
        .add_box([3, 1], [-3.5, -2.0, -8.0], [7.0, 3.0, 9.0])
        .add_box([23, 22], [-3.5, -1.0, -8.0], [7.0, 0.0, 9.0])
        .child(
            "head",
            ModelPart::new([0.0, -2.0, -1.0])
                .add_box([23, 13], [-3.5, -1.0, -7.0], [7.0, 0.0, 9.0])
                .add_box([0, 13], [-3.5, -2.0, -7.0], [7.0, 3.0, 9.0])
                .child(
                    "eyes",
                    ModelPart::new([-0.5, 0.0, 2.0])
                        .child(
                            "right_eye",
                            ModelPart::new([-1.5, -3.0, -6.5]).add_box(
                                [0, 0],
                                [-1.5, -1.0, -1.5],
                                [3.0, 2.0, 3.0],
                            ),
                        )
                        .child(
                            "left_eye",
                            ModelPart::new([2.5, -3.0, -6.5]).add_box(
                                [0, 5],
                                [-1.5, -1.0, -1.5],
                                [3.0, 2.0, 3.0],
                            ),
                        ),
                ),
        )
        .child(
            "croaking_body",
            ModelPart::new([0.0, -1.0, -5.0]).add_box_inflated(
                [26, 5],
                [-3.5, -0.1, -2.9],
                [7.0, 2.0, 3.0],
                -0.1,
            ),
        )
        .child(
            "tongue",
            ModelPart::new([0.0, -1.01, 1.0]).add_box([17, 13], [-2.0, 0.0, -7.1], [4.0, 0.0, 7.0]),
        )
        .child(
            "left_arm",
            ModelPart::new([4.0, -1.0, -6.5])
                .add_box([0, 32], [-1.0, 0.0, -1.0], [2.0, 3.0, 3.0])
                .child(
                    "left_hand",
                    ModelPart::new([0.0, 3.0, -1.0]).add_box(
                        [18, 40],
                        [-4.0, 0.01, -4.0],
                        [8.0, 0.0, 8.0],
                    ),
                ),
        )
        .child(
            "right_arm",
            ModelPart::new([-4.0, -1.0, -6.5])
                .add_box([0, 38], [-1.0, 0.0, -1.0], [2.0, 3.0, 3.0])
                .child(
                    "right_hand",
                    ModelPart::new([0.0, 3.0, 0.0]).add_box(
                        [2, 40],
                        [-4.0, 0.01, -5.0],
                        [8.0, 0.0, 8.0],
                    ),
                ),
        );
    let left_leg = ModelPart::new([3.5, -3.0, 4.0])
        .add_box([14, 25], [-1.0, 0.0, -2.0], [3.0, 3.0, 4.0])
        .child(
            "left_foot",
            ModelPart::new([2.0, 3.0, 0.0]).add_box([2, 32], [-4.0, 0.01, -4.0], [8.0, 0.0, 8.0]),
        );
    let right_leg = ModelPart::new([-3.5, -3.0, 4.0])
        .add_box([0, 25], [-2.0, 0.0, -2.0], [3.0, 3.0, 4.0])
        .child(
            "right_foot",
            ModelPart::new([-2.0, 3.0, 0.0]).add_box([18, 32], [-4.0, 0.01, -4.0], [8.0, 0.0, 8.0]),
        );
    ModelPart::new([0.0, 0.0, 0.0]).child(
        "root",
        ModelPart::new([0.0, 24.0, 0.0])
            .child("body", body)
            .child("left_leg", left_leg)
            .child("right_leg", right_leg),
    )
}

/// `LayerDefinition.create(mesh, 48, 48)`.
pub fn tex_size() -> [u32; 2] {
    [48, 48]
}

/// Rotation d'une partie (`FrogModel.setupAnim`), à partir de la rotation
/// initiale du modèle (`base`).
///
/// `setupAnim` applique uniquement les keyframes `FrogAnimation` (états
/// saut/coassement/langue/nage/marche + visibilité de `croaking_body`) : ni
/// l'état ni les canaux position/échelle ne sont dans `AnimParams` → `base`
/// est conservé pour toutes les parties.
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    let _ = (name, p);
    base
}

fn apply_def(
    pose: &mut PartPose,
    name: &str,
    def: &AnimationDef,
    seconds: f32,
    weight: f32,
    looping: bool,
) {
    let mut t = seconds;
    if looping && def.length > 0.0 {
        t %= def.length;
    }
    let offset = sample_bone(def, name, t);
    for i in 0..3 {
        pose.rotation[i] += offset.rotation[i] * weight;
        pose.offset[i] += offset.position[i] * weight;
        pose.scale[i] += offset.scale[i] * weight;
    }
}

/// `FrogModel.setupAnim` complet (keyframes + visibilité `croaking_body`).
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let mut pose = PartPose::rotation_only(base);
    let apply = |pose: &mut PartPose, ticks: Option<f32>, def: &AnimationDef, looping: bool| {
        if let Some(ticks) = ticks {
            apply_def(pose, name, def, ticks / 20.0, 1.0, looping);
        }
    };
    apply(&mut pose, state.frog_jump_ticks, &anim::FROG_JUMP, false);
    apply(&mut pose, state.frog_croak_ticks, &anim::FROG_CROAK, false);
    apply(&mut pose, state.frog_tongue_ticks, &anim::FROG_TONGUE, false);

    // `animateWalk(FROG_SWIM/FROG_WALK, limbSwing, amount, speed, 2.5)`.
    let speed = if state.in_water { 1.0 } else { 1.5 };
    let limb_swing = raw_limb_swing(p, state.limb_swing_raw);
    let ms = (limb_swing * 50.0 * speed) as i64;
    let walk_seconds = ms as f32 / 1000.0;
    let walk_weight = (p.limb_swing_amount * 2.5).min(1.0);
    if state.in_water {
        apply_def(
            &mut pose,
            name,
            &anim::FROG_SWIM,
            walk_seconds,
            walk_weight,
            true,
        );
    } else {
        apply_def(
            &mut pose,
            name,
            &anim::FROG_WALK,
            walk_seconds,
            walk_weight,
            true,
        );
    }

    apply(
        &mut pose,
        state.frog_idle_water_ticks,
        &anim::FROG_IDLE_WATER,
        true,
    );
    if name == "croaking_body" {
        pose.visible = state.frog_croak_ticks.is_some();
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

    fn cubes_rec(part: &ModelPart) -> usize {
        part.cubes.len()
            + part
                .children
                .iter()
                .map(|(_, c)| cubes_rec(c))
                .sum::<usize>()
    }

    /// 16 boîtes et pivots clés de `createBodyLayer` (hiérarchie complète).
    #[test]
    fn boites_grenouille_vanilla() {
        let m = build();
        let root = m.get("root").unwrap();
        assert_eq!(root.origin, [0.0, 24.0, 0.0]);
        assert_eq!(cubes_rec(&m), 16, "16 boîtes Vanilla");

        let body = root.get("body").unwrap();
        assert_eq!(body.origin, [0.0, -2.0, 4.0]);
        assert_eq!(body.cubes.len(), 2, "corps + plan ventral h=0");
        assert_eq!(body.cubes[0].tex_offs, [3, 1]);
        assert_eq!(body.cubes[0].min, [-3.5, -2.0, -8.0]);
        assert_eq!(body.cubes[0].max, [3.5, 1.0, 1.0]);
        assert_eq!(body.cubes[1].tex_offs, [23, 22]);
        assert_eq!(body.cubes[1].size(), [7.0, 0.0, 9.0]);

        let head = body.get("head").unwrap();
        assert_eq!(head.origin, [0.0, -2.0, -1.0]);
        assert_eq!(head.cubes.len(), 2);
        assert_eq!(head.cubes[0].tex_offs, [23, 13]);
        assert_eq!(head.cubes[1].tex_offs, [0, 13]);

        let eyes = head.get("eyes").unwrap();
        assert_eq!(eyes.origin, [-0.5, 0.0, 2.0]);
        assert_eq!(eyes.cubes.len(), 0, "pivot vide");
        assert_eq!(eyes.get("right_eye").unwrap().origin, [-1.5, -3.0, -6.5]);
        assert_eq!(eyes.get("right_eye").unwrap().cubes[0].tex_offs, [0, 0]);
        assert_eq!(eyes.get("left_eye").unwrap().origin, [2.5, -3.0, -6.5]);
        assert_eq!(eyes.get("left_eye").unwrap().cubes[0].tex_offs, [0, 5]);

        let croak = body.get("croaking_body").unwrap();
        assert_eq!(croak.origin, [0.0, -1.0, -5.0]);
        assert_eq!(croak.cubes[0].tex_offs, [26, 5]);
        assert!(
            (croak.cubes[0].inflate + 0.1).abs() < 1e-6,
            "CubeDeformation(-0.1)"
        );

        let tongue = body.get("tongue").unwrap();
        assert_eq!(tongue.origin, [0.0, -1.01, 1.0]);
        assert_eq!(tongue.cubes[0].size(), [4.0, 0.0, 7.0]);
        assert_eq!(tongue.cubes[0].min, [-2.0, 0.0, -7.1]);

        let left_arm = body.get("left_arm").unwrap();
        assert_eq!(left_arm.origin, [4.0, -1.0, -6.5]);
        assert_eq!(left_arm.cubes[0].tex_offs, [0, 32]);
        assert_eq!(left_arm.get("left_hand").unwrap().origin, [0.0, 3.0, -1.0]);
        assert_eq!(
            left_arm.get("left_hand").unwrap().cubes[0].tex_offs,
            [18, 40]
        );
        let right_arm = body.get("right_arm").unwrap();
        assert_eq!(right_arm.origin, [-4.0, -1.0, -6.5]);
        assert_eq!(right_arm.cubes[0].tex_offs, [0, 38]);
        assert_eq!(right_arm.get("right_hand").unwrap().origin, [0.0, 3.0, 0.0]);
        assert_eq!(
            right_arm.get("right_hand").unwrap().cubes[0].tex_offs,
            [2, 40]
        );

        let left_leg = root.get("left_leg").unwrap();
        assert_eq!(left_leg.origin, [3.5, -3.0, 4.0]);
        assert_eq!(left_leg.cubes[0].tex_offs, [14, 25]);
        assert_eq!(left_leg.get("left_foot").unwrap().origin, [2.0, 3.0, 0.0]);
        assert_eq!(
            left_leg.get("left_foot").unwrap().cubes[0].tex_offs,
            [2, 32]
        );
        let right_leg = root.get("right_leg").unwrap();
        assert_eq!(right_leg.origin, [-3.5, -3.0, 4.0]);
        assert_eq!(right_leg.cubes[0].tex_offs, [0, 25]);
        assert_eq!(
            right_leg.get("right_foot").unwrap().cubes[0].tex_offs,
            [18, 32]
        );
    }

    /// `LayerDefinition.create(mesh, 48, 48)`.
    #[test]
    fn texture_48x48() {
        assert_eq!(tex_size(), [48, 48]);
    }

    /// Chemin historique sans état : `base` conservé, `animate` sans effet sur
    /// les rotations (les keyframes sont portées par `part_pose_ext`).
    #[test]
    fn animation_documentee_sans_etat() {
        let p = AnimParams {
            limb_swing: 0.4,
            limb_swing_amount: 0.8,
            head_yaw: 30.0,
            head_pitch: -5.0,
        };
        assert_eq!(part_rotation("body", [0.0; 3], &p), [0.0; 3]);
        assert_eq!(part_rotation("head", [0.1, 0.2, 0.3], &p), [0.1, 0.2, 0.3]);
        let mut m = build();
        animate(&mut m, &p);
        assert_eq!(
            m.get("root").unwrap().get("body").unwrap().rotation,
            [0.0; 3]
        );
    }

    /// `setupAnim` étendu : keyframes saut/coassement/langue, marche/nage,
    /// visibilité de `croaking_body`.
    #[test]
    fn animation_grenouille_keyframes() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        // Saut à 0 s : body xRot = −22.5°, left_arm xRot = −56.14°.
        let jump = EntityAnimationState {
            frog_jump_ticks: Some(0.0),
            ..EntityAnimationState::default()
        };
        let body = part_pose_ext("body", [0.0; 3], &p, &jump);
        assert!((body.rotation[0] + 22.5f32.to_radians()).abs() < 1e-5);
        let arm = part_pose_ext("left_arm", [0.0; 3], &p, &jump);
        assert!((arm.rotation[0] + 56.14f32.to_radians()).abs() < 1e-4);

        // Coassement : `croaking_body` visible, scale 1.3/2.1/1.6 à 0.5417 s,
        // position y = 1 → offset y = −1 (0.4583 s).
        let croak = EntityAnimationState {
            frog_croak_ticks: Some(0.5417 * 20.0),
            ..EntityAnimationState::default()
        };
        let cb = part_pose_ext("croaking_body", [0.0; 3], &p, &croak);
        assert!(cb.visible);
        assert!((cb.scale[0] - 1.3).abs() < 0.02, "scale = {:?}", cb.scale);
        assert!((cb.scale[1] - 2.1).abs() < 0.03);
        assert!((cb.scale[2] - 1.6).abs() < 0.02);
        let croak_pos = EntityAnimationState {
            frog_croak_ticks: Some(0.4583 * 20.0),
            ..EntityAnimationState::default()
        };
        let cb = part_pose_ext("croaking_body", [0.0; 3], &p, &croak_pos);
        assert!((cb.offset[1] + 1.0).abs() < 1e-4);
        assert!(!part_pose_ext("croaking_body", [0.0; 3], &p, &EntityAnimationState::default()).visible);

        // Langue à 0.1667 s : head xRot = −60°, tongue scale [0.5,1,5].
        let tongue = EntityAnimationState {
            frog_tongue_ticks: Some(0.1667 * 20.0),
            ..EntityAnimationState::default()
        };
        let head = part_pose_ext("head", [0.0; 3], &p, &tongue);
        assert!((head.rotation[0] + 60.0f32.to_radians()).abs() < 1e-4);
        assert!((head.scale[0] - 0.998).abs() < 0.01);
        let tng = part_pose_ext("tongue", [0.0; 3], &p, &tongue);
        assert!((tng.scale[0] - 0.5).abs() < 0.03, "scale = {:?}", tng.scale);
        assert!((tng.scale[2] - 5.0).abs() < 0.2);

        // Marche : poids = min(amount × 2.5, 1) ; à amount 0, rien.
        let walk0 = part_pose_ext("body", [0.1, 0.2, 0.3], &p, &EntityAnimationState::default());
        assert_eq!(walk0.rotation, [0.1, 0.2, 0.3]);
    }

    /// `animateWalk(FROG_WALK …, 1.5, 2.5)` : temps `(long)(limbSwing × 50 ×
    /// 1.5)` ms depuis `limb_swing_raw` ; deux cycles de même phase diffèrent.
    #[test]
    fn frog_marche_utilise_le_limb_swing_brut() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 1.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        let s1 = EntityAnimationState {
            limb_swing_raw: 0.1,
            ..EntityAnimationState::default()
        };
        let s2 = EntityAnimationState {
            limb_swing_raw: 0.1 + TAU / 0.6662,
            ..EntityAnimationState::default()
        };
        let a = part_pose_ext("left_leg", [0.0; 3], &p, &s1);
        let b = part_pose_ext("left_leg", [0.0; 3], &p, &s2);
        assert_ne!(a.rotation, b.rotation);
    }

}
