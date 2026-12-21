// render/entity/models/polar_bear.rs - Famille `PolarBearModel` (Java 1.20.1).
//
// MCP: `PolarBearModel.createBodyLayer()` (`LayerDefinitions.POLAR_BEAR`,
// 128x64) :
//   head  pivot (0, 10, -16) :
//     texOffs(0, 0)   box(-3.5, -3, -3, 7, 7, 7)      (crâne)
//     texOffs(0, 44)  box(-2.5, 1, -6, 5, 3, 3)       ("mouth")
//     texOffs(26, 0)  box(-4.5, -4, -1, 2, 2, 1)      ("right_ear")
//     texOffs(26, 0).mirror() box(2.5, -4, -1, 2, 2, 1) ("left_ear")
//   body  pivot (-2, 9, 12) rot x=90° :
//     texOffs(0, 19)  box(-5, -13, -7, 14, 14, 11)
//     texOffs(39, 0)  box(-4, -25, -7, 12, 12, 10)
//   pattes arrière texOffs(50, 22) box(-2, 0, -2, 4, 10, 8) :
//     right_hind_leg (-4.5, 14, 6)  left_hind_leg (4.5, 14, 6)
//   pattes avant texOffs(50, 40) box(-2, 0, -2, 4, 10, 6) :
//     right_front_leg (-3.5, 14, -8) left_front_leg (3.5, 14, -8)
//
// `PolarBearModel.setupAnim` : `QuadrupedModel.setupAnim` puis l'animation de
// debout (`getStandingAnimationScale(partialTick)` : f1 = scale², f2 = 1−f1) :
// corps, pattes avant et tête repositionnés/animés ; l'âge `is_baby` ne joue
// que dans les positions de tête. Porté par [`part_pose_ext`] via
// `EntityAnimationState::polar_bear_standing_scale`/`is_baby`.
use super::{clamp_head_yaw, swing, AnimParams, LEG_SWING};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// `PolarBearModel.createBodyLayer()`.
pub fn build() -> ModelPart {
    let hind_leg = |origin: [f32; 3]| {
        ModelPart::new(origin).add_box([50, 22], [-2.0, 0.0, -2.0], [4.0, 10.0, 8.0])
    };
    let front_leg = |origin: [f32; 3]| {
        ModelPart::new(origin).add_box([50, 40], [-2.0, 0.0, -2.0], [4.0, 10.0, 6.0])
    };
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "head",
            ModelPart::new([0.0, 10.0, -16.0])
                .add_box([0, 0], [-3.5, -3.0, -3.0], [7.0, 7.0, 7.0])
                .add_box([0, 44], [-2.5, 1.0, -6.0], [5.0, 3.0, 3.0])
                .add_box([26, 0], [-4.5, -4.0, -1.0], [2.0, 2.0, 1.0])
                .add_box_mirrored([26, 0], [2.5, -4.0, -1.0], [2.0, 2.0, 1.0]),
        )
        .child(
            "body",
            ModelPart::new([-2.0, 9.0, 12.0])
                .rotated([FRAC_PI_2.to_degrees(), 0.0, 0.0])
                .add_box([0, 19], [-5.0, -13.0, -7.0], [14.0, 14.0, 11.0])
                .add_box([39, 0], [-4.0, -25.0, -7.0], [12.0, 12.0, 10.0]),
        )
        .child("right_hind_leg", hind_leg([-4.5, 14.0, 6.0]))
        .child("left_hind_leg", hind_leg([4.5, 14.0, 6.0]))
        .child("right_front_leg", front_leg([-3.5, 14.0, -8.0]))
        .child("left_front_leg", front_leg([3.5, 14.0, -8.0]))
}

/// `LayerDefinition.create(mesh, 128, 64)`.
pub fn tex_size() -> [u32; 2] {
    [128, 64]
}

/// Rotation d'une partie (chemin historique `QuadrupedModel.setupAnim` hérité),
/// à partir de la rotation initiale du modèle (`base`, en degrés). L'animation
/// de debout (`partialTick`) est portée par [`part_pose_ext`] via
/// `polar_bear_standing_scale`.
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    let phase = p.limb_swing * TAU;
    let amount = p.limb_swing_amount;
    let yaw = clamp_head_yaw(p.head_yaw).to_radians();
    let pitch = p.head_pitch.to_radians();

    match name {
        // `QuadrupedModel.setupAnim` : `head.xRot`/`head.yRot`.
        "head" => [pitch, yaw, 0.0],
        // `QuadrupedModel.setupAnim` : pattes opposées à `1.4F * amount`.
        "right_hind_leg" => [swing(phase, amount, LEG_SWING), 0.0, 0.0],
        "left_hind_leg" => [swing(phase + PI, amount, LEG_SWING), 0.0, 0.0],
        "right_front_leg" => [swing(phase + PI, amount, LEG_SWING), 0.0, 0.0],
        "left_front_leg" => [swing(phase, amount, LEG_SWING), 0.0, 0.0],
        _ => base,
    }
}

/// `PolarBearModel.setupAnim` complet (animation de debout).
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let mut pose = PartPose::rotation_only(part_rotation(name, base, p));
    let f1 = state.polar_bear_standing_scale;
    let f1 = f1 * f1;
    let f2 = 1.0 - f1;
    match name {
        "body" => {
            pose.rotation[0] = FRAC_PI_2 - f1 * PI * 0.35;
            pose.offset[1] = 9.0 * f2 + 11.0 * f1 - 9.0;
        }
        "right_front_leg" | "left_front_leg" => {
            pose.offset[1] = 14.0 * f2 - 6.0 * f1 - 14.0;
            pose.offset[2] = -8.0 * f2 - 4.0 * f1 - (-8.0);
            pose.rotation[0] -= f1 * PI * 0.45;
        }
        "head" => {
            if state.is_baby {
                pose.offset[1] = 10.0 * f2 - 9.0 * f1 - 10.0;
                pose.offset[2] = -16.0 * f2 - 7.0 * f1 - (-16.0);
            } else {
                pose.offset[1] = 10.0 * f2 - 14.0 * f1 - 10.0;
                pose.offset[2] = -16.0 * f2 - 3.0 * f1 - (-16.0);
            }
            pose.rotation[0] += f1 * PI * 0.15;
        }
        _ => {}
    }
    pose
}

/// `setupAnim` : applique `part_rotation` aux parties d'un modèle cloné.
pub fn animate(model: &mut ModelPart, p: &AnimParams) {
    super::apply_pose(model, &|name, base| part_rotation(name, base, p));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 10 cubes : tête 4 (crâne + gueule + 2 oreilles), corps 2, 4 pattes.
    #[test]
    fn boites_ours_polaire_vanilla() {
        let m = build();
        let head = m.get("head").unwrap();
        assert_eq!(head.cubes.len(), 4);
        assert_eq!(head.cubes[0].tex_offs, [0, 0]);
        assert_eq!(head.cubes[0].min, [-3.5, -3.0, -3.0]);
        assert_eq!(head.cubes[0].max, [3.5, 4.0, 4.0]);
        assert_eq!(head.cubes[1].tex_offs, [0, 44]);
        assert_eq!(head.cubes[1].min, [-2.5, 1.0, -6.0]);
        assert_eq!(head.cubes[2].tex_offs, [26, 0]);
        assert!(!head.cubes[2].mirror);
        assert_eq!(head.cubes[2].min, [-4.5, -4.0, -1.0]);
        // `left_ear` est mirroitée (`CubeListBuilder.mirror()`).
        assert!(head.cubes[3].mirror);
        assert_eq!(head.cubes[3].min, [2.5, -4.0, -1.0]);
        let body = m.get("body").unwrap();
        assert_eq!(body.cubes.len(), 2);
        assert_eq!(body.cubes[0].tex_offs, [0, 19]);
        assert_eq!(body.cubes[0].min, [-5.0, -13.0, -7.0]);
        assert_eq!(body.cubes[0].max, [9.0, 1.0, 4.0]);
        assert_eq!(body.cubes[1].tex_offs, [39, 0]);
        assert_eq!(body.cubes[1].min, [-4.0, -25.0, -7.0]);
        let total: usize = m.children.iter().map(|(_, p)| p.cubes.len()).sum::<usize>();
        assert_eq!(total, 10);
    }

    /// Pivots exacts (`PartPose`) et tailles des pattes.
    #[test]
    fn pivots_ours_polaire_vanilla() {
        let m = build();
        assert_eq!(m.get("head").unwrap().origin, [0.0, 10.0, -16.0]);
        assert_eq!(m.get("body").unwrap().origin, [-2.0, 9.0, 12.0]);
        assert_eq!(m.get("body").unwrap().rotation, [90.0, 0.0, 0.0]);
        for (name, origin) in [
            ("right_hind_leg", [-4.5, 14.0, 6.0]),
            ("left_hind_leg", [4.5, 14.0, 6.0]),
        ] {
            assert_eq!(m.get(name).unwrap().origin, origin);
            assert_eq!(m.get(name).unwrap().cubes[0].tex_offs, [50, 22]);
            assert_eq!(m.get(name).unwrap().cubes[0].max, [2.0, 10.0, 6.0]);
        }
        for (name, origin) in [
            ("right_front_leg", [-3.5, 14.0, -8.0]),
            ("left_front_leg", [3.5, 14.0, -8.0]),
        ] {
            assert_eq!(m.get(name).unwrap().origin, origin);
            assert_eq!(m.get(name).unwrap().cubes[0].tex_offs, [50, 40]);
            assert_eq!(m.get(name).unwrap().cubes[0].max, [2.0, 10.0, 4.0]);
        }
    }

    /// Animation : `QuadrupedModel` — pattes dans ±1.4·amount, lacet direct.
    #[test]
    fn animation_ours_polaire_bornes() {
        let p = AnimParams {
            limb_swing: 0.5,
            limb_swing_amount: 1.0,
            head_yaw: 100.0,
            head_pitch: 10.0,
        };
        let head = part_rotation("head", [0.0; 3], &p);
        assert!((head[0].to_degrees() - 10.0).abs() < 1e-4);
        assert!((head[1] - p.head_yaw.to_radians()).abs() < 1e-4);
        assert!((part_rotation("right_hind_leg", [0.0; 3], &p)[0] + LEG_SWING).abs() < 1e-5);
        assert!((part_rotation("left_front_leg", [0.0; 3], &p)[0] + LEG_SWING).abs() < 1e-5);
        let idle = AnimParams {
            limb_swing_amount: 0.0,
            ..p
        };
        assert_eq!(part_rotation("right_front_leg", [0.0; 3], &idle)[0], 0.0);
        assert_eq!(
            part_rotation("body", [90.0, 0.0, 0.0], &p),
            [90.0, 0.0, 0.0]
        );
    }

    /// `setupAnim` étendu : debout (échelle 1), corps/pattes/tête déplacés.
    #[test]
    fn animation_ours_polaire_debout() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        let s = EntityAnimationState {
            polar_bear_standing_scale: 1.0,
            ..EntityAnimationState::default()
        };
        // f1 = 1, f2 = 0.
        let body = part_pose_ext("body", [FRAC_PI_2, 0.0, 0.0], &p, &s);
        assert!((body.rotation[0] - (FRAC_PI_2 - PI * 0.35)).abs() < 1e-5);
        assert!((body.offset[1] - 2.0).abs() < 1e-5);
        let rf = part_pose_ext("right_front_leg", [0.0; 3], &p, &s);
        assert!((rf.offset[1] + 20.0).abs() < 1e-5);
        assert!((rf.offset[2] - 4.0).abs() < 1e-5);
        assert!((rf.rotation[0] + PI * 0.45).abs() < 1e-5);
        let lf = part_pose_ext("left_front_leg", [0.0; 3], &p, &s);
        assert_eq!(lf.offset, rf.offset);
        let head = part_pose_ext("head", [0.0; 3], &p, &s);
        assert!((head.offset[1] + 24.0).abs() < 1e-5);
        assert!((head.offset[2] - 13.0).abs() < 1e-5);
        assert!((head.rotation[0] - PI * 0.15).abs() < 1e-5);
        let baby = EntityAnimationState {
            is_baby: true,
            ..s
        };
        let head = part_pose_ext("head", [0.0; 3], &p, &baby);
        assert!((head.offset[1] + 19.0).abs() < 1e-5);
        assert!((head.offset[2] - 9.0).abs() < 1e-5);
        // Échelle 0.5 : f1 = 0.25, f2 = 0.75.
        let s = EntityAnimationState {
            polar_bear_standing_scale: 0.5,
            ..EntityAnimationState::default()
        };
        let body = part_pose_ext("body", [FRAC_PI_2, 0.0, 0.0], &p, &s);
        assert!((body.rotation[0] - (FRAC_PI_2 - 0.25 * PI * 0.35)).abs() < 1e-5);
        // Défaut (échelle 0) : pose quadrupède inchangée.
        let def = part_pose_ext("head", [0.0; 3], &p, &EntityAnimationState::default());
        assert_eq!(def.offset, [0.0; 3]);
        assert_eq!(def.rotation, [0.0; 3]);
    }
}
