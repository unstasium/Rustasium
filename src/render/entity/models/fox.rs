// render/entity/models/fox.rs - Famille `FoxModel` (Java 1.20.1).
//
// MCP: `FoxModel.createBodyLayer()` (`LayerDefinitions.FOX`, 48x32) :
//   head       pivot (-1, 16.5, -3) :
//     texOffs(1, 5)  box(-3, -2, -5, 8, 6, 6)   (crâne)
//     enfants `PartPose.ZERO` :
//       right_ear texOffs(8, 1)  box(-3, -4, -4, 2, 2, 1)
//       left_ear  texOffs(15, 1) box(3, -4, -4, 2, 2, 1)
//       nose      texOffs(6, 18) box(-1, 2.01, -8, 4, 2, 3)
//   body       pivot (0, 16, -6) rot x=90°  texOffs(24, 15) box(-3, 3.999, -3.5, 6, 11, 6)
//     tail     pivot (-4, 15, -1) rot x=-0.05235988  texOffs(30, 0) box(2, 0, -1, 4, 9, 5)
//   pattes (`CubeDeformation(0.001F)`) box(2, 0.5, -1, 2, 6, 2) :
//     right_hind_leg texOffs(13, 24) (-5, 17.5, 7)   left_hind_leg texOffs(4, 24) (-1, 17.5, 7)
//     right_front_leg texOffs(13, 24) (-5, 17.5, 0)  left_front_leg texOffs(4, 24) (-1, 17.5, 0)
//
// `FoxModel.setupAnim` : tête (tangage + lacet) hors sommeil/faceplant/crouch ;
// branches d'état et `prepareMobModel` (positions/rotations de corps, queue,
// tête et pattes) portées par [`part_pose_ext`] via `EntityAnimationState` :
// `sleeping`, `sitting`, `crouching`, `fox_head_roll_angle`,
// `fox_crouch_amount`, `fox_faceplanted`, `fox_leg_motion_pos`, `is_baby`,
// `age_in_ticks`. La marche balance les 4 pattes (`cos(limbSwing*0.6662F)`).
use super::{clamp_head_yaw, swing, AnimParams, LEG_SWING};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// `FoxModel.createBodyLayer()`.
pub fn build() -> ModelPart {
    let hind_leg = |tex_offs: [u32; 2], origin: [f32; 3]| {
        ModelPart::new(origin).add_box_inflated(tex_offs, [2.0, 0.5, -1.0], [2.0, 6.0, 2.0], 0.001)
    };
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "head",
            ModelPart::new([-1.0, 16.5, -3.0])
                .add_box([1, 5], [-3.0, -2.0, -5.0], [8.0, 6.0, 6.0])
                .child(
                    "right_ear",
                    ModelPart::new([0.0, 0.0, 0.0]).add_box(
                        [8, 1],
                        [-3.0, -4.0, -4.0],
                        [2.0, 2.0, 1.0],
                    ),
                )
                .child(
                    "left_ear",
                    ModelPart::new([0.0, 0.0, 0.0]).add_box(
                        [15, 1],
                        [3.0, -4.0, -4.0],
                        [2.0, 2.0, 1.0],
                    ),
                )
                .child(
                    "nose",
                    ModelPart::new([0.0, 0.0, 0.0]).add_box(
                        [6, 18],
                        [-1.0, 2.01, -8.0],
                        [4.0, 2.0, 3.0],
                    ),
                ),
        )
        .child(
            "body",
            ModelPart::new([0.0, 16.0, -6.0])
                .rotated([FRAC_PI_2.to_degrees(), 0.0, 0.0])
                .add_box([24, 15], [-3.0, 3.999, -3.5], [6.0, 11.0, 6.0])
                .child(
                    "tail",
                    ModelPart::new([-4.0, 15.0, -1.0])
                        .rotated([(-0.05235988_f32).to_degrees(), 0.0, 0.0])
                        .add_box([30, 0], [2.0, 0.0, -1.0], [4.0, 9.0, 5.0]),
                ),
        )
        .child("right_hind_leg", hind_leg([13, 24], [-5.0, 17.5, 7.0]))
        .child("left_hind_leg", hind_leg([4, 24], [-1.0, 17.5, 7.0]))
        .child("right_front_leg", hind_leg([13, 24], [-5.0, 17.5, 0.0]))
        .child("left_front_leg", hind_leg([4, 24], [-1.0, 17.5, 0.0]))
}

/// `LayerDefinition.create(mesh, 48, 32)`.
pub fn tex_size() -> [u32; 2] {
    [48, 32]
}

/// Rotation d'une partie (`setupAnim` + marche de `prepareMobModel`), à partir
/// de la rotation initiale du modèle (`base`, en degrés).
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    let phase = p.limb_swing * TAU;
    let amount = p.limb_swing_amount;
    let yaw = clamp_head_yaw(p.head_yaw).to_radians();
    let pitch = p.head_pitch.to_radians();

    match name {
        // `setupAnim` (ni sommeil, ni faceplant, ni crouch) : tête.
        "head" => [pitch, yaw, 0.0],
        // `prepareMobModel` (marche) : pattes opposées deux à deux.
        "right_hind_leg" => [swing(phase, amount, LEG_SWING), 0.0, 0.0],
        "left_hind_leg" => [swing(phase + PI, amount, LEG_SWING), 0.0, 0.0],
        "right_front_leg" => [swing(phase + PI, amount, LEG_SWING), 0.0, 0.0],
        "left_front_leg" => [swing(phase, amount, LEG_SWING), 0.0, 0.0],
        // `body` (rot 90°) et `tail` (-3°) gardent leur pose de mesh.
        _ => base,
    }
}

/// `FoxModel.prepareMobModel` + `setupAnim` complets.
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let phase = p.limb_swing * TAU;
    let amount = p.limb_swing_amount;
    let yaw = clamp_head_yaw(p.head_yaw).to_radians();
    let pitch = p.head_pitch.to_radians();
    let age = state.age_in_ticks;

    let mut pose = PartPose::rotation_only(base);
    // Positions `setPos` absolues de `prepareMobModel` (pivots mesh connus).
    // Pivots : head (-1, 16.5, -3), body (0,16,-6), tail (-4,15,-1),
    // rightHind (-5,17.5,7), leftHind (-1,17.5,7), rightFront (-5,17.5,0),
    // leftFront (-1,17.5,0).
    let mut head_offset = [0.0f32; 3];
    let mut body_offset = [0.0f32; 3];
    let mut tail_offset = [0.0f32; 3];
    let mut leg_offsets = [[0.0f32; 3]; 4];
    let mut leg_visible = true;

    // `prepareMobModel` : valeurs par défaut.
    let mut body_x = FRAC_PI_2;
    let mut body_z = 0.0f32;
    let mut tail_x = -0.05235988;
    let mut head_x = pitch;
    let mut head_y = yaw;
    let mut head_z = state.fox_head_roll_angle;
    let mut leg_x = [
        swing(phase, amount, LEG_SWING),          // right_hind
        swing(phase + PI, amount, LEG_SWING),     // left_hind
        swing(phase + PI, amount, LEG_SWING),     // right_front
        swing(phase, amount, LEG_SWING),          // left_front
    ];
    let mut leg_z = [0.0f32; 4];
    let mut body_y_rot = 0.0f32;

    if state.crouching {
        body_x = 1.6755161;
        let f = state.fox_crouch_amount;
        body_offset[1] = f;
        head_offset[1] = f;
        head_y = 0.0;
    } else if state.sleeping {
        body_z = -FRAC_PI_2;
        body_offset[1] = 5.0;
        tail_x = -2.6179938;
        if state.is_baby {
            tail_x = -2.1816616;
            body_offset[2] = 4.0;
        }
        head_offset[0] = 2.0;
        head_offset[1] = 2.99;
        head_x = 0.0;
        head_y = -2.0943952;
        head_z = 0.0;
        leg_visible = false;
    } else if state.sitting {
        body_x = PI / 6.0;
        body_offset[1] = 9.0 - 16.0;
        body_offset[2] = -3.0 - (-6.0);
        tail_x = PI / 4.0;
        tail_offset[2] = -2.0 - (-1.0);
        head_offset[1] = 10.0 - 16.5;
        head_offset[2] = -0.25 - (-3.0);
        head_x = 0.0;
        head_y = 0.0;
        if state.is_baby {
            head_offset[1] = 13.0 - 16.5;
            head_offset[2] = -3.75 - (-3.0);
        }
        // right/left hind : xRot = -1.3089969, pos y=21.5 z=6.75.
        leg_x[0] = -1.3089969;
        leg_x[1] = -1.3089969;
        leg_offsets[0][1] = 21.5 - 17.5;
        leg_offsets[0][2] = 6.75 - 7.0;
        leg_offsets[1][1] = 21.5 - 17.5;
        leg_offsets[1][2] = 6.75 - 7.0;
        leg_x[2] = -0.2617994;
        leg_x[3] = -0.2617994;
    }

    // `setupAnim`.
    if !state.sleeping && !state.fox_faceplanted && !state.crouching {
        head_x = pitch;
        head_y = yaw;
    }
    if state.sleeping {
        head_x = 0.0;
        head_y = -2.0943952;
        head_z = (age * 0.027).cos() / 22.0;
    }
    if state.crouching {
        let f = age.cos() * 0.01;
        body_y_rot = f;
        leg_z[0] = f;
        leg_z[1] = f;
        leg_z[2] = f / 2.0;
        leg_z[3] = f / 2.0;
    }
    if state.fox_faceplanted {
        let lm = state.fox_leg_motion_pos;
        let c = (lm * 0.4662).cos() * 0.1;
        leg_x[0] = c;
        leg_x[1] = (lm * 0.4662 + PI).cos() * 0.1;
        leg_x[2] = (lm * 0.4662 + PI).cos() * 0.1;
        leg_x[3] = c;
    }

    match name {
        "head" => {
            pose.rotation = [head_x, head_y, head_z];
            pose.offset = head_offset;
        }
        "body" => {
            pose.rotation = [body_x, body_y_rot, body_z];
            pose.offset = body_offset;
        }
        "tail" => {
            pose.rotation = [tail_x, base[1], base[2]];
            pose.offset = tail_offset;
        }
        "right_hind_leg" | "left_hind_leg" | "right_front_leg" | "left_front_leg" => {
            let idx = match name {
                "right_hind_leg" => 0,
                "left_hind_leg" => 1,
                "right_front_leg" => 2,
                _ => 3,
            };
            pose.rotation = [leg_x[idx], 0.0, leg_z[idx]];
            pose.offset = leg_offsets[idx];
            pose.visible = leg_visible;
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

    /// 10 cubes : tête 1 (crâne) + 3 enfants (2 oreilles + museau), corps 1,
    /// queue 1, 4 pattes — comptes de `createBodyLayer`.
    #[test]
    fn boites_renard_vanilla() {
        let m = build();
        let head = m.get("head").unwrap();
        assert_eq!(head.cubes.len(), 1);
        assert_eq!(head.cubes[0].tex_offs, [1, 5]);
        assert_eq!(head.cubes[0].min, [-3.0, -2.0, -5.0]);
        assert_eq!(head.cubes[0].max, [5.0, 4.0, 1.0]);
        // Oreilles et museau sont des enfants de la tête (`PartPose.ZERO`).
        let right_ear = head.get("right_ear").unwrap();
        assert_eq!(right_ear.origin, [0.0, 0.0, 0.0]);
        assert_eq!(right_ear.cubes[0].tex_offs, [8, 1]);
        assert_eq!(right_ear.cubes[0].min, [-3.0, -4.0, -4.0]);
        let left_ear = head.get("left_ear").unwrap();
        assert_eq!(left_ear.cubes[0].tex_offs, [15, 1]);
        assert_eq!(left_ear.cubes[0].min, [3.0, -4.0, -4.0]);
        let nose = head.get("nose").unwrap();
        assert_eq!(nose.cubes[0].tex_offs, [6, 18]);
        assert_eq!(nose.cubes[0].min, [-1.0, 2.01, -8.0]);
        let body = m.get("body").unwrap();
        assert_eq!(body.cubes.len(), 1);
        assert_eq!(body.cubes[0].tex_offs, [24, 15]);
        assert_eq!(body.cubes[0].min, [-3.0, 3.999, -3.5]);
        let tail = body.get("tail").unwrap();
        assert_eq!(tail.cubes.len(), 1);
        assert_eq!(tail.cubes[0].tex_offs, [30, 0]);
        assert_eq!(tail.cubes[0].max, [6.0, 9.0, 4.0]);
        // Pattes gonflées de `CubeDeformation(0.001F)`.
        let legs = [
            ("right_hind_leg", [13, 24]),
            ("left_hind_leg", [4, 24]),
            ("right_front_leg", [13, 24]),
            ("left_front_leg", [4, 24]),
        ];
        for (name, tex_offs) in legs {
            let leg = m.get(name).unwrap();
            assert_eq!(leg.cubes.len(), 1);
            assert_eq!(leg.cubes[0].tex_offs, tex_offs);
            assert_eq!(leg.cubes[0].inflate, 0.001);
        }
        let legs_cubes: usize = [
            "right_hind_leg",
            "left_hind_leg",
            "right_front_leg",
            "left_front_leg",
        ]
        .iter()
        .map(|name| m.get(name).unwrap().cubes.len())
        .sum();
        let head_cubes =
            head.cubes.len() + right_ear.cubes.len() + left_ear.cubes.len() + nose.cubes.len();
        assert_eq!(
            head_cubes + body.cubes.len() + tail.cubes.len() + legs_cubes,
            10
        );
    }

    /// Pivots et rotations exacts (`PartPose`).
    #[test]
    fn pivots_renard_vanilla() {
        let m = build();
        assert_eq!(m.get("head").unwrap().origin, [-1.0, 16.5, -3.0]);
        assert_eq!(m.get("body").unwrap().origin, [0.0, 16.0, -6.0]);
        assert_eq!(m.get("body").unwrap().rotation, [90.0, 0.0, 0.0]);
        let tail = m.get("body").unwrap().get("tail").unwrap();
        assert_eq!(tail.origin, [-4.0, 15.0, -1.0]);
        // `-0.05235988F` rad = −3°.
        assert!((tail.rotation[0] + 3.0).abs() < 1e-6);
        for (name, origin) in [
            ("right_hind_leg", [-5.0, 17.5, 7.0]),
            ("left_hind_leg", [-1.0, 17.5, 7.0]),
            ("right_front_leg", [-5.0, 17.5, 0.0]),
            ("left_front_leg", [-1.0, 17.5, 0.0]),
        ] {
            assert_eq!(m.get(name).unwrap().origin, origin);
            assert_eq!(m.get(name).unwrap().cubes[0].min, [2.0, 0.5, -1.0]);
        }
    }

    /// Animation : lacet direct, pattes dans ±1.4·amount, corps/queue au repos.
    #[test]
    fn animation_renard_bornes() {
        let p = AnimParams {
            limb_swing: 0.5,
            limb_swing_amount: 1.0,
            head_yaw: -120.0,
            head_pitch: 15.0,
        };
        let head = part_rotation("head", [0.0; 3], &p);
        assert!((head[0].to_degrees() - 15.0).abs() < 1e-4);
        assert!((head[1] - p.head_yaw.to_radians()).abs() < 1e-4);
        assert!((part_rotation("right_hind_leg", [0.0; 3], &p)[0] + LEG_SWING).abs() < 1e-5);
        assert!((part_rotation("left_front_leg", [0.0; 3], &p)[0] + LEG_SWING).abs() < 1e-5);
        let idle = AnimParams {
            limb_swing_amount: 0.0,
            ..p
        };
        assert_eq!(part_rotation("left_hind_leg", [0.0; 3], &idle)[0], 0.0);
        // Corps (90°) et queue (−3°) conservent la pose du mesh.
        assert_eq!(
            part_rotation("body", [90.0, 0.0, 0.0], &p),
            [90.0, 0.0, 0.0]
        );
        assert_eq!(
            part_rotation("tail", [-3.0, 0.0, 0.0], &p),
            [-3.0, 0.0, 0.0]
        );
    }

    /// `FoxModel.prepareMobModel`/`setupAnim` étendus : assis, dormant,
    /// accroupi, faceplant et âge.
    #[test]
    fn animation_renard_etats() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 20.0,
            head_pitch: 10.0,
        };
        // Assis.
        let s = EntityAnimationState {
            sitting: true,
            ..EntityAnimationState::default()
        };
        let body = part_pose_ext("body", [0.0; 3], &p, &s);
        assert!((body.rotation[0] - PI / 6.0).abs() < 1e-5);
        assert_eq!(body.offset, [0.0, -7.0, 3.0]);
        let head = part_pose_ext("head", [0.0; 3], &p, &s);
        assert_eq!(head.offset, [0.0, -6.5, 2.75]);
        // `setupAnim` applique le regard (ni sommeil, ni faceplant, ni crouch).
        assert!((head.rotation[0] - 10.0f32.to_radians()).abs() < 1e-5);
        assert!((head.rotation[1] - 20.0f32.to_radians()).abs() < 1e-5);
        let rh = part_pose_ext("right_hind_leg", [0.0; 3], &p, &s);
        assert!((rh.rotation[0] + 1.3089969).abs() < 1e-5);
        assert_eq!(rh.offset, [0.0, 4.0, -0.25]);
        let lf = part_pose_ext("left_front_leg", [0.0; 3], &p, &s);
        assert!((lf.rotation[0] + 0.2617994).abs() < 1e-5);
        let tail = part_pose_ext("tail", [0.0; 3], &p, &s);
        assert!((tail.rotation[0] - PI / 4.0).abs() < 1e-5);
        assert_eq!(tail.offset, [0.0, 0.0, -1.0]);

        // Dormant : corps couché, pattes masquées, tête zRot animée.
        let s = EntityAnimationState {
            sleeping: true,
            age_in_ticks: 2.0,
            ..EntityAnimationState::default()
        };
        let body = part_pose_ext("body", [0.0; 3], &p, &s);
        assert_eq!(body.rotation[2], -FRAC_PI_2);
        assert_eq!(body.offset, [0.0, 5.0, 0.0]);
        let head = part_pose_ext("head", [0.0; 3], &p, &s);
        assert_eq!(head.offset, [2.0, 2.99, 0.0]);
        assert_eq!(head.rotation[0], 0.0);
        assert_eq!(head.rotation[1], -2.0943952);
        assert!((head.rotation[2] - (2.0f32 * 0.027).cos() / 22.0).abs() < 1e-6);
        assert!(!part_pose_ext("right_hind_leg", [0.0; 3], &p, &s).visible);
        let tail = part_pose_ext("tail", [0.0; 3], &p, &s);
        assert_eq!(tail.rotation[0], -2.6179938);
        // Bébé endormi : queue -2.1816616, corps avancé de 4.
        let baby = EntityAnimationState {
            is_baby: true,
            ..s
        };
        let tail = part_pose_ext("tail", [0.0; 3], &p, &baby);
        assert_eq!(tail.rotation[0], -2.1816616);
        let body = part_pose_ext("body", [0.0; 3], &p, &baby);
        assert_eq!(body.offset, [0.0, 5.0, 4.0]);

        // Accroupi : offsets de crouch, roulis du corps/pattes.
        let s = EntityAnimationState {
            crouching: true,
            fox_crouch_amount: 1.5,
            age_in_ticks: 0.0,
            ..EntityAnimationState::default()
        };
        let body = part_pose_ext("body", [0.0; 3], &p, &s);
        assert!((body.rotation[0] - 1.6755161).abs() < 1e-5);
        assert_eq!(body.offset, [0.0, 1.5, 0.0]);
        assert!((body.rotation[1] - 0.01).abs() < 1e-6);
        let rf = part_pose_ext("right_front_leg", [0.0; 3], &p, &s);
        assert!((rf.rotation[2] - 0.005).abs() < 1e-6);
        let head = part_pose_ext("head", [0.0; 3], &p, &s);
        assert_eq!(head.offset[1], 1.5);
        assert_eq!(head.rotation[1], 0.0);

        // Faceplant : pattes animées par legMotionPos.
        let s = EntityAnimationState {
            fox_faceplanted: true,
            fox_leg_motion_pos: 2.0,
            ..EntityAnimationState::default()
        };
        let rh = part_pose_ext("right_hind_leg", [0.0; 3], &p, &s);
        assert!((rh.rotation[0] - (2.0f32 * 0.4662).cos() * 0.1).abs() < 1e-5);
        let lh = part_pose_ext("left_hind_leg", [0.0; 3], &p, &s);
        assert!((lh.rotation[0] - (2.0f32 * 0.4662 + PI).cos() * 0.1).abs() < 1e-5);
        // Tête non animée par le regard pendant faceplant.
        let head = part_pose_ext("head", [0.0; 3], &p, &s);
        assert!((head.rotation[0] - 10.0f32.to_radians()).abs() < 1e-5);
        assert_eq!(head.rotation[2], 0.0);
    }
}
