// render/entity/models/panda.rs - Famille `PandaModel` (Java 1.20.1).
//
// MCP: `PandaModel.createBodyLayer()` (`LayerDefinitions.PANDA`, 64x64) :
//   head  pivot (0, 11.5, -17) :
//     texOffs(0, 6)   box(-6.5, -5, -4, 13, 10, 9)   (crâne)
//     texOffs(45, 16) box(-3.5, 0, -6, 7, 5, 2)      ("nose")
//     texOffs(52, 25) box(3.5, -8, -1, 5, 4, 1)      ("left_ear")
//     texOffs(52, 25) box(-8.5, -8, -1, 5, 4, 1)     ("right_ear")
//   body  pivot (0, 10, 0) rot x=90°  texOffs(0, 25) box(-9.5, -13, -6.5, 19, 26, 13)
//   pattes texOffs(40, 0) box(-3, 0, -3, 6, 9, 6) :
//     right_hind_leg (-5.5, 15, 9)   left_hind_leg (5.5, 15, 9)
//     right_front_leg(-5.5, 15, -9)  left_front_leg(5.5, 15, -9)
//
// `PandaModel.setupAnim` : `QuadrupedModel.setupAnim` (tête + pattes opposées à
// 1.4·amount) puis les états d'humeur (`unhappyCounter`, `sneezing`,
// `sneezeCounter`, `eating`, `scared`) et d'assise (`sitAmount`,
// `lieOnBackAmount`, `rollAmount`, avec `sin(ageInTicks)`/`rotlerpRad`) —
// portés par [`part_pose_ext`] depuis `EntityAnimationState` (les montants
// interpolés `getSitAmount`/`getLieOnBackAmount`/`getRollAmount` sont fournis
// par l'appelant, comme `prepareMobModel` les lit avec `partialTick`).
use super::{clamp_head_yaw, swing, AnimParams, LEG_SWING};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// `PandaModel.createBodyLayer()`.
pub fn build() -> ModelPart {
    let leg = |origin: [f32; 3]| {
        ModelPart::new(origin).add_box([40, 0], [-3.0, 0.0, -3.0], [6.0, 9.0, 6.0])
    };
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "head",
            ModelPart::new([0.0, 11.5, -17.0])
                .add_box([0, 6], [-6.5, -5.0, -4.0], [13.0, 10.0, 9.0])
                .add_box([45, 16], [-3.5, 0.0, -6.0], [7.0, 5.0, 2.0])
                .add_box([52, 25], [3.5, -8.0, -1.0], [5.0, 4.0, 1.0])
                .add_box([52, 25], [-8.5, -8.0, -1.0], [5.0, 4.0, 1.0]),
        )
        .child(
            "body",
            ModelPart::new([0.0, 10.0, 0.0])
                .rotated([FRAC_PI_2.to_degrees(), 0.0, 0.0])
                .add_box([0, 25], [-9.5, -13.0, -6.5], [19.0, 26.0, 13.0]),
        )
        .child("right_hind_leg", leg([-5.5, 15.0, 9.0]))
        .child("left_hind_leg", leg([5.5, 15.0, 9.0]))
        .child("right_front_leg", leg([-5.5, 15.0, -9.0]))
        .child("left_front_leg", leg([5.5, 15.0, -9.0]))
}

/// `LayerDefinition.create(mesh, 64, 64)`.
pub fn tex_size() -> [u32; 2] {
    [64, 64]
}

/// Rotation d'une partie (`QuadrupedModel.setupAnim` hérité), à partir de la
/// rotation initiale du modèle (`base`, en degrés). Les états d'humeur/assise
/// du panda sont portés par [`part_pose_ext`].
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

/// `ModelUtils.rotlerpRad(amount, current, target)` (radians).
fn rotlerp_rad(amount: f32, current: f32, target: f32) -> f32 {
    let mut f = (target - current) % TAU;
    if f < -PI {
        f += TAU;
    }
    if f >= PI {
        f -= TAU;
    }
    current + amount * f
}

/// `PandaModel.setupAnim` complet : base quadrupède puis humeur, assise,
/// position sur le dos et roulade.
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let mut pose = PartPose::rotation_only(part_rotation(name, base, p));
    let age = state.age_in_ticks;
    let age_sin = |w: f32| (w * age).sin();

    let unhappy = state.panda_unhappy_counter > 0.0;
    let sneezing = state.panda_sneezing;
    let sneeze_counter = state.panda_sneeze_counter as i32;
    let eating = state.eating;
    let scared = state.panda_scared;
    let sit = state.panda_sit_amount;
    let lie = state.panda_lie_on_back_amount;
    let roll = state.panda_roll_amount;

    match name {
        "head" => {
            if unhappy {
                pose.rotation[1] = 0.35 * age_sin(0.6);
                pose.rotation[2] = 0.35 * age_sin(0.6);
            } else {
                pose.rotation[2] = 0.0;
            }
            if sneezing {
                if sneeze_counter < 15 {
                    pose.rotation[0] =
                        (-PI / 4.0) * sneeze_counter as f32 / 14.0;
                } else if sneeze_counter < 20 {
                    // Java : `float f = (float)((i - 15) / 5);` (division
                    // entière : 0 pour 15..=19).
                    let f = ((sneeze_counter - 15) / 5) as f32;
                    pose.rotation[0] = (-PI / 4.0) + (PI / 4.0) * f;
                }
            }
            if sit > 0.0 {
                pose.rotation[0] = rotlerp_rad(sit, pose.rotation[0], FRAC_PI_2);
                if eating {
                    pose.rotation[0] = FRAC_PI_2 + 0.2 * age_sin(0.6);
                }
                if scared {
                    pose.rotation[0] = 2.1707964;
                }
            }
            if lie > 0.0 {
                pose.rotation[0] = rotlerp_rad(lie, pose.rotation[0], FRAC_PI_2);
            }
            if roll > 0.0 {
                pose.rotation[0] = rotlerp_rad(roll, pose.rotation[0], 2.0561945);
            }
        }
        "body" => {
            if sit > 0.0 {
                pose.rotation[0] = rotlerp_rad(sit, base[0], 1.7407963);
            }
        }
        "right_hind_leg" | "left_hind_leg" | "right_front_leg" | "left_front_leg" => {
            let (is_front, is_right) = match name {
                "right_front_leg" => (true, true),
                "left_front_leg" => (true, false),
                "right_hind_leg" => (false, true),
                _ => (false, false),
            };
            // Pattes avant : influences de l'humeur et de l'assise.
            if is_front {
                if unhappy {
                    pose.rotation[0] = if is_right {
                        -0.75 * age_sin(0.3)
                    } else {
                        0.75 * age_sin(0.3)
                    };
                }
                if sit > 0.0 {
                    pose.rotation[2] = if is_right { -0.27079642 } else { 0.27079642 };
                    if eating {
                        pose.rotation[0] = -0.4 - 0.2 * age_sin(0.6);
                    }
                    if scared {
                        pose.rotation[0] = -0.9;
                    }
                } else {
                    pose.rotation[2] = 0.0;
                }
            } else if sit > 0.0 {
                pose.rotation[2] = if is_right { 0.5707964 } else { -0.5707964 };
            } else {
                pose.rotation[2] = 0.0;
            }
            if lie > 0.0 {
                pose.rotation[0] = match name {
                    "right_hind_leg" => -0.6 * age_sin(0.15),
                    "left_hind_leg" => 0.6 * age_sin(0.15),
                    "right_front_leg" => 0.3 * age_sin(0.25),
                    _ => -0.3 * age_sin(0.25),
                };
            }
            if roll > 0.0 {
                pose.rotation[0] = match name {
                    "right_hind_leg" => -0.5 * age_sin(0.5),
                    "left_hind_leg" => 0.5 * age_sin(0.5),
                    "right_front_leg" => 0.5 * age_sin(0.5),
                    _ => -0.5 * age_sin(0.5),
                };
            }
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

    /// 9 cubes : tête 4 (crâne + museau + 2 oreilles), corps 1, 4 pattes.
    #[test]
    fn boites_panda_vanilla() {
        let m = build();
        let head = m.get("head").unwrap();
        assert_eq!(head.cubes.len(), 4);
        assert_eq!(head.cubes[0].tex_offs, [0, 6]);
        assert_eq!(head.cubes[0].min, [-6.5, -5.0, -4.0]);
        assert_eq!(head.cubes[0].max, [6.5, 5.0, 5.0]);
        assert_eq!(head.cubes[1].tex_offs, [45, 16]);
        assert_eq!(head.cubes[1].min, [-3.5, 0.0, -6.0]);
        assert_eq!(head.cubes[2].tex_offs, [52, 25]);
        assert_eq!(head.cubes[2].min, [3.5, -8.0, -1.0]);
        assert_eq!(head.cubes[3].min, [-8.5, -8.0, -1.0]);
        let body = m.get("body").unwrap();
        assert_eq!(body.cubes.len(), 1);
        assert_eq!(body.cubes[0].tex_offs, [0, 25]);
        assert_eq!(body.cubes[0].min, [-9.5, -13.0, -6.5]);
        assert_eq!(body.cubes[0].max, [9.5, 13.0, 6.5]);
        let total: usize = m.children.iter().map(|(_, p)| p.cubes.len()).sum::<usize>();
        assert_eq!(total, 9);
    }

    /// Pivots exacts (`PartPose`).
    #[test]
    fn pivots_panda_vanilla() {
        let m = build();
        assert_eq!(m.get("head").unwrap().origin, [0.0, 11.5, -17.0]);
        assert_eq!(m.get("body").unwrap().origin, [0.0, 10.0, 0.0]);
        assert_eq!(m.get("body").unwrap().rotation, [90.0, 0.0, 0.0]);
        for (name, origin) in [
            ("right_hind_leg", [-5.5, 15.0, 9.0]),
            ("left_hind_leg", [5.5, 15.0, 9.0]),
            ("right_front_leg", [-5.5, 15.0, -9.0]),
            ("left_front_leg", [5.5, 15.0, -9.0]),
        ] {
            assert_eq!(m.get(name).unwrap().origin, origin);
            assert_eq!(m.get(name).unwrap().cubes[0].tex_offs, [40, 0]);
            assert_eq!(m.get(name).unwrap().cubes[0].max, [3.0, 9.0, 3.0]);
        }
    }

    /// Animation : `QuadrupedModel` — pattes dans ±1.4·amount, lacet direct.
    #[test]
    fn animation_panda_bornes() {
        let p = AnimParams {
            limb_swing: 0.5,
            limb_swing_amount: 0.6,
            head_yaw: -100.0,
            head_pitch: 25.0,
        };
        let head = part_rotation("head", [0.0; 3], &p);
        assert!((head[0].to_degrees() - 25.0).abs() < 1e-4);
        assert!((head[1] - p.head_yaw.to_radians()).abs() < 1e-4);
        assert!((part_rotation("right_hind_leg", [0.0; 3], &p)[0] + LEG_SWING * 0.6).abs() < 1e-5);
        assert!((part_rotation("left_hind_leg", [0.0; 3], &p)[0] - LEG_SWING * 0.6).abs() < 1e-5);
        assert_eq!(
            part_rotation("right_front_leg", [0.0; 3], &p),
            part_rotation("left_hind_leg", [0.0; 3], &p)
        );
        // Le corps (90°) garde la pose du mesh (pas de suivi de lacet).
        assert_eq!(
            part_rotation("body", [90.0, 0.0, 0.0], &p),
            [90.0, 0.0, 0.0]
        );
    }

    fn params() -> AnimParams {
        AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        }
    }

    /// Humeur maussade et éternuement (`PandaModel.setupAnim`).
    #[test]
    fn animation_panda_humeur() {
        let p = params();
        let body_base = [FRAC_PI_2, 0.0, 0.0];
        let s = EntityAnimationState {
            age_in_ticks: 10.0,
            panda_unhappy_counter: 5.0,
            ..EntityAnimationState::default()
        };
        let head = part_pose_ext("head", [0.0; 3], &p, &s);
        assert!((head.rotation[1] - 0.35 * 6.0f32.sin()).abs() < 1e-5);
        assert!((head.rotation[2] - 0.35 * 6.0f32.sin()).abs() < 1e-5);
        let rf = part_pose_ext("right_front_leg", [0.0; 3], &p, &s);
        let lf = part_pose_ext("left_front_leg", [0.0; 3], &p, &s);
        assert!((rf.rotation[0] + 0.75 * 3.0f32.sin()).abs() < 1e-5);
        assert!((lf.rotation[0] - 0.75 * 3.0f32.sin()).abs() < 1e-5);
        assert_eq!(part_pose_ext("body", body_base, &p, &s).rotation, body_base);

        // Éternuement : 7 < 15 → −π/4 × 7 / 14 = −π/8.
        let mut s = EntityAnimationState {
            panda_sneezing: true,
            panda_sneeze_counter: 7.0,
            ..EntityAnimationState::default()
        };
        let head = part_pose_ext("head", [0.0; 3], &p, &s);
        assert!((head.rotation[0] + PI / 8.0).abs() < 1e-5);
        // 17 : division entière Java `(17-15)/5 = 0` → −π/4.
        s.panda_sneeze_counter = 17.0;
        let head = part_pose_ext("head", [0.0; 3], &p, &s);
        assert!((head.rotation[0] + PI / 4.0).abs() < 1e-5);
        // 20 : hors bornes, tangage d'origine.
        s.panda_sneeze_counter = 20.0;
        assert_eq!(part_pose_ext("head", [0.0; 3], &p, &s).rotation[0], 0.0);
    }

    /// Assise, repas, peur, dos et roulade.
    #[test]
    fn animation_panda_assise_et_roulade() {
        let p = params();
        let body_base = [FRAC_PI_2, 0.0, 0.0];
        let s = EntityAnimationState {
            age_in_ticks: 10.0,
            panda_sit_amount: 1.0,
            eating: true,
            ..EntityAnimationState::default()
        };
        let body = part_pose_ext("body", body_base, &p, &s);
        assert!((body.rotation[0] - 1.7407963).abs() < 1e-5);
        // En mangeant : tête = π/2 + 0.2 sin(6), pattes avant = −0.4 − 0.2 sin(6).
        let head = part_pose_ext("head", [0.0; 3], &p, &s);
        assert!((head.rotation[0] - (PI / 2.0 + 0.2 * 6.0f32.sin())).abs() < 1e-5);
        let rf = part_pose_ext("right_front_leg", [0.0; 3], &p, &s);
        let lf = part_pose_ext("left_front_leg", [0.0; 3], &p, &s);
        assert!((rf.rotation[0] - (-0.4 - 0.2 * 6.0f32.sin())).abs() < 1e-5);
        assert!((lf.rotation[0] - (-0.4 - 0.2 * 6.0f32.sin())).abs() < 1e-5);
        assert!((rf.rotation[2] + 0.27079642).abs() < 1e-6);
        assert!((lf.rotation[2] - 0.27079642).abs() < 1e-6);
        let rh = part_pose_ext("right_hind_leg", [0.0; 3], &p, &s);
        let lh = part_pose_ext("left_hind_leg", [0.0; 3], &p, &s);
        assert!((rh.rotation[2] - 0.5707964).abs() < 1e-6);
        assert!((lh.rotation[2] + 0.5707964).abs() < 1e-6);

        // Peur (assise) : tête et pattes avant figées.
        let s = EntityAnimationState {
            panda_sit_amount: 1.0,
            panda_scared: true,
            ..EntityAnimationState::default()
        };
        let head = part_pose_ext("head", [0.0; 3], &p, &s);
        assert!((head.rotation[0] - 2.1707964).abs() < 1e-6);
        assert!((part_pose_ext("right_front_leg", [0.0; 3], &p, &s).rotation[0] + 0.9).abs() < 1e-6);
        assert!((part_pose_ext("left_front_leg", [0.0; 3], &p, &s).rotation[0] + 0.9).abs() < 1e-6);

        // Sans assise : zRot des pattes remis à 0.
        let idle = part_pose_ext("right_front_leg", [0.0; 3], &p, &EntityAnimationState::default());
        assert_eq!(idle.rotation[2], 0.0);

        // Sur le dos : pattes animées par age, tête vers π/2.
        let s = EntityAnimationState {
            age_in_ticks: 4.0,
            panda_lie_on_back_amount: 1.0,
            ..EntityAnimationState::default()
        };
        let head = part_pose_ext("head", [0.0; 3], &p, &s);
        assert!((head.rotation[0] - FRAC_PI_2).abs() < 1e-5);
        let rh = part_pose_ext("right_hind_leg", [0.0; 3], &p, &s);
        assert!((rh.rotation[0] + 0.6 * (4.0f32 * 0.15).sin()).abs() < 1e-5);
        let lf = part_pose_ext("left_front_leg", [0.0; 3], &p, &s);
        assert!((lf.rotation[0] + 0.3 * (4.0f32 * 0.25).sin()).abs() < 1e-5);

        // Roulade : tête à 2.0561945, pattes ±0.5 sin(age*0.5).
        let s = EntityAnimationState {
            age_in_ticks: 4.0,
            panda_roll_amount: 1.0,
            ..EntityAnimationState::default()
        };
        let head = part_pose_ext("head", [0.0; 3], &p, &s);
        assert!((head.rotation[0] - 2.0561945).abs() < 1e-5);
        let rh = part_pose_ext("right_hind_leg", [0.0; 3], &p, &s);
        assert!((rh.rotation[0] + 0.5 * 2.0f32.sin()).abs() < 1e-5);
        let lh = part_pose_ext("left_hind_leg", [0.0; 3], &p, &s);
        assert!((lh.rotation[0] - 0.5 * 2.0f32.sin()).abs() < 1e-5);
    }
}
