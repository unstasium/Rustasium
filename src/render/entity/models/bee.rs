// render/entity/models/bee.rs - Famille `BeeModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.BeeModel` — kind `ModelKind::Bee`.
//
//   `createBodyLayer()` (LayerDefinition.create(mesh, 64, 64)) :
//     bone (vide) pivot (0, 19, 0), enfant de la racine ;
//     body        texOffs( 0, 0) box(-3.5, -4, -5, 7, 7, 10)   (ZERO)
//     stinger     texOffs(26, 7) box( 0, -1,  5, 0, 1,  2)      (ZERO)
//     left_antenna  texOffs(2, 0) box( 1.5, -2, -3, 1, 2, 3)    pivot (0, -2, -5)
//     right_antenna texOffs(2, 3) box(-2.5, -2, -3, 1, 2, 3)    pivot (0, -2, -5)
//     right_wing  texOffs( 0,18) box(-9, 0, 0, 9, 0, 6) gonflé 0.001,
//                 pivot (-1.5, -4, -3), rot y = -0.2618 rad
//     left_wing   idem mirroir, pivot (1.5, -4, -3), rot y = +0.2618 rad
//     front_legs  texOffs(26, 1) box(-5, 0, 0, 7, 2, 0)  pivot (1.5, 3, -2)
//     middle_legs texOffs(26, 3) box(-5, 0, 0, 7, 2, 0)  pivot (1.5, 3,  0)
//     back_legs   texOffs(26, 5) box(-5, 0, 0, 7, 2, 0)  pivot (1.5, 3,  2)
//
//   `setupAnim` : ailes en vol `zRot = ±cos(age * 120.32113°) * π * 0.15`,
//   corps `bone.xRot = 0.1 + cos(age * 0.18) * π * 0.025`, antennes
//   `cos(age * 0.18) * π * 0.03`, pattes avant/arrière balancées par le même
//   cos, pattes médianes fixes à π/4.
//
// Portés par [`part_pose_ext`] via `EntityAnimationState` : `age_in_ticks`,
// `on_ground` + `delta_movement` (pose posée `flag`), `angry`, `roll_amount`
// (`rotlerpRad` vers 3.0915928), `has_stung` (`stinger.visible`), `bone.y =
// 19 − cos(age·0.18)·0.9` (`PartPose.offset`). Le chemin `part_rotation` reste
// l'approximation historique (horloge = phase de marche).
use super::{apply_pose, AnimParams};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{Cube, ModelPart, PartPose};
use std::f32::consts::{PI, TAU};

/// Ajoute un cube gonflé et mirroité (`CubeListBuilder.mirror()` +
/// `CubeDeformation`) : `ModelPart` n'a pas de méthode combinée.
fn add_box_inflated_mirrored(
    part: ModelPart,
    tex_offs: [u32; 2],
    min: [f32; 3],
    size: [f32; 3],
    inflate: f32,
) -> ModelPart {
    let mut part = part;
    part.cubes
        .push(Cube::inflated(tex_offs, min, size, inflate).mirrored());
    part
}

/// `BeeModel.createBodyLayer()`.
pub fn build() -> ModelPart {
    // `CubeDeformation(0.001F)` des ailes.
    const WING_INFLATE: f32 = 0.001;
    let leg = |origin: [f32; 3], tex: [u32; 2]| {
        ModelPart::new(origin).add_box(tex, [-5.0, 0.0, 0.0], [7.0, 2.0, 0.0])
    };
    let bone = ModelPart::new([0.0, 19.0, 0.0])
        .child(
            "body",
            ModelPart::new([0.0, 0.0, 0.0])
                .add_box([0, 0], [-3.5, -4.0, -5.0], [7.0, 7.0, 10.0])
                .child(
                    "stinger",
                    ModelPart::new([0.0, 0.0, 0.0]).add_box(
                        [26, 7],
                        [0.0, -1.0, 5.0],
                        [0.0, 1.0, 2.0],
                    ),
                )
                .child(
                    "left_antenna",
                    ModelPart::new([0.0, -2.0, -5.0]).add_box(
                        [2, 0],
                        [1.5, -2.0, -3.0],
                        [1.0, 2.0, 3.0],
                    ),
                )
                .child(
                    "right_antenna",
                    ModelPart::new([0.0, -2.0, -5.0]).add_box(
                        [2, 3],
                        [-2.5, -2.0, -3.0],
                        [1.0, 2.0, 3.0],
                    ),
                ),
        )
        .child(
            "right_wing",
            ModelPart::new([-1.5, -4.0, -3.0])
                .rotated([0.0, (-0.2618f32).to_degrees(), 0.0])
                .add_box_inflated([0, 18], [-9.0, 0.0, 0.0], [9.0, 0.0, 6.0], WING_INFLATE),
        )
        .child(
            "left_wing",
            add_box_inflated_mirrored(
                ModelPart::new([1.5, -4.0, -3.0]).rotated([0.0, 0.2618f32.to_degrees(), 0.0]),
                [0, 18],
                [0.0, 0.0, 0.0],
                [9.0, 0.0, 6.0],
                WING_INFLATE,
            ),
        )
        .child("front_legs", leg([1.5, 3.0, -2.0], [26, 1]))
        .child("middle_legs", leg([1.5, 3.0, 0.0], [26, 3]))
        .child("back_legs", leg([1.5, 3.0, 2.0], [26, 5]));
    ModelPart::new([0.0, 0.0, 0.0]).child("bone", bone)
}

/// `LayerDefinition.create(mesh, 64, 64)`.
pub fn tex_size() -> [u32; 2] {
    [64, 64]
}

/// Rotation d'une partie (`BeeModel.setupAnim`), à partir de la rotation
/// initiale du modèle (`base`).
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    // `ageInTicks` non exposé : la phase de marche 0..1 (2π) sert d'horloge.
    let age = p.limb_swing * TAU;
    // Branche « en vol, non en colère » : `f` = battement des ailes,
    // `f1` = respiration du corps (`Mth.cos(age * 0.18F)`).
    let f = age * 120.32113 * PI / 180.0;
    let f1 = (age * 0.18).cos();

    match name {
        // `bone.xRot = 0.1F + f1 * π * 0.025F` (les autres axes restent nuls).
        "bone" => [0.1 + f1 * PI * 0.025, 0.0, 0.0],
        // Ailes : `zRot = cos(f) * π * 0.15F`, opposées.
        "right_wing" => [0.0, 0.0, f.cos() * PI * 0.15],
        "left_wing" => [0.0, 0.0, -(f.cos() * PI * 0.15)],
        "left_antenna" | "right_antenna" => [f1 * PI * 0.03, 0.0, 0.0],
        // Pattes : avant/arrière balancées, médianes fixes à π/4 (vol).
        "front_legs" => [-f1 * PI * 0.1 + PI / 8.0, 0.0, 0.0],
        "middle_legs" => [PI / 4.0, 0.0, 0.0],
        "back_legs" => [-f1 * PI * 0.05 + PI / 4.0, 0.0, 0.0],
        _ => base,
    }
}

/// `ModelUtils.rotlerpRad(amount, current, target)`.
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

/// `BeeModel.prepareMobModel` + `setupAnim` complets.
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    _p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let age = state.age_in_ticks;
    let speed_sqr = state.delta_movement[0] * state.delta_movement[0]
        + state.delta_movement[1] * state.delta_movement[1]
        + state.delta_movement[2] * state.delta_movement[2];
    let flag = state.on_ground && speed_sqr < 1.0e-7;
    let angry = state.angry;
    let f1 = (age * 0.18).cos();
    let f = age * 120.32113 * PI / 180.0;

    let mut pose = PartPose::rotation_only(base);
    match name {
        "stinger" => {
            // `prepareMobModel` : `stinger.visible = !hasStung()`.
            pose.visible = !state.has_stung;
        }
        "bone" => {
            pose.rotation = [0.0, 0.0, 0.0];
            if !angry && !flag {
                pose.rotation[0] = 0.1 + f1 * PI * 0.025;
                pose.offset[1] = -f1 * 0.9;
            }
            if state.roll_amount > 0.0 {
                pose.rotation[0] =
                    rotlerp_rad(state.roll_amount, pose.rotation[0], 3.0915928);
            }
        }
        "right_wing" => {
            if flag {
                pose.rotation = [0.0, -0.2618, 0.0];
            } else {
                pose.rotation = [0.0, 0.0, f.cos() * PI * 0.15];
            }
        }
        "left_wing" => {
            if flag {
                pose.rotation = [0.0, 0.2618, 0.0];
            } else {
                pose.rotation = [0.0, 0.0, -(f.cos() * PI * 0.15)];
            }
            if flag {
                pose.rotation[0] = 0.0;
            }
        }
        "left_antenna" | "right_antenna" => {
            pose.rotation[0] = if !angry && !flag {
                f1 * PI * 0.03
            } else {
                0.0
            };
        }
        "front_legs" => {
            pose.rotation[0] = if flag {
                0.0
            } else if !angry {
                -f1 * PI * 0.1 + PI / 8.0
            } else {
                PI / 4.0
            };
        }
        "middle_legs" => {
            pose.rotation[0] = if flag { 0.0 } else { PI / 4.0 };
        }
        "back_legs" => {
            pose.rotation[0] = if flag {
                0.0
            } else if !angry {
                -f1 * PI * 0.05 + PI / 4.0
            } else {
                PI / 4.0
            };
        }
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

    /// Boîtes et pivots exacts de `createBodyLayer` : 9 cubes (corps, dard,
    /// 2 antennes, 2 ailes, 3 paires de pattes) sous `bone` (0, 19, 0).
    #[test]
    fn boites_bee_vanilla() {
        let m = build();
        let bone = m.get("bone").unwrap();
        assert_eq!(bone.origin, [0.0, 19.0, 0.0]);
        // 9 cubes : corps (1) + dard/antennes (3, enfants du corps) + ailes (2)
        // + pattes (3).
        let body = bone.get("body").unwrap();
        let cubes = body.cubes.len()
            + body
                .children
                .iter()
                .map(|(_, c)| c.cubes.len())
                .sum::<usize>()
            + bone.get("right_wing").unwrap().cubes.len()
            + bone.get("left_wing").unwrap().cubes.len()
            + bone.get("front_legs").unwrap().cubes.len()
            + bone.get("middle_legs").unwrap().cubes.len()
            + bone.get("back_legs").unwrap().cubes.len();
        assert_eq!(cubes, 9);
        // Corps : 1 cube 7x7x10 + dard + 2 antennes.
        assert_eq!(body.cubes[0].tex_offs, [0, 0]);
        assert_eq!(body.cubes[0].min, [-3.5, -4.0, -5.0]);
        assert_eq!(body.cubes[0].max, [3.5, 3.0, 5.0]);
        assert_eq!(
            body.get("stinger").unwrap().cubes[0].size(),
            [0.0, 1.0, 2.0]
        );
        assert_eq!(body.get("left_antenna").unwrap().origin, [0.0, -2.0, -5.0]);
        assert_eq!(
            body.get("right_antenna").unwrap().cubes[0].min,
            [-2.5, -2.0, -3.0]
        );
        // Ailes : gonflées de 0.001, gauches mirroitées, rot y initiale ±15°.
        let rw = bone.get("right_wing").unwrap();
        assert_eq!(rw.origin, [-1.5, -4.0, -3.0]);
        assert_eq!(rw.cubes[0].tex_offs, [0, 18]);
        assert_eq!(rw.cubes[0].inflate, 0.001);
        assert!((rw.rotation[1] + 15.0).abs() < 0.01);
        let lw = bone.get("left_wing").unwrap();
        assert!(lw.cubes[0].mirror);
        assert_eq!(lw.cubes[0].size(), [9.0, 0.0, 6.0]);
        assert!((lw.rotation[1] - 15.0).abs() < 0.01);
        // Pattes : plan 7x2x0, texOffs (26,1), (26,3), (26,5).
        assert_eq!(bone.get("front_legs").unwrap().origin, [1.5, 3.0, -2.0]);
        assert_eq!(bone.get("front_legs").unwrap().cubes[0].tex_offs, [26, 1]);
        assert_eq!(bone.get("middle_legs").unwrap().cubes[0].tex_offs, [26, 3]);
        assert_eq!(bone.get("back_legs").unwrap().cubes[0].tex_offs, [26, 5]);
        assert_eq!(bone.get("back_legs").unwrap().origin, [1.5, 3.0, 2.0]);
        assert_eq!(tex_size(), [64, 64]);
    }

    /// Bornes d'animation : ailes |zRot| ≤ π * 0.15, corps
    /// 0.1 ± π * 0.025, antennes ±π * 0.03, pattes médianes fixes π/4.
    #[test]
    fn bornes_animation_bee() {
        for i in 0..=40 {
            let p = AnimParams {
                limb_swing: i as f32 / 40.0,
                limb_swing_amount: 1.0,
                head_yaw: 0.0,
                head_pitch: 0.0,
            };
            let rw = part_rotation("right_wing", [0.0; 3], &p);
            let lw = part_rotation("left_wing", [0.0; 3], &p);
            assert!(rw[2].abs() <= PI * 0.15 + 1e-5, "aile = {}", rw[2]);
            assert!((rw[2] + lw[2]).abs() < 1e-5, "ailes opposées");
            let bone = part_rotation("bone", [0.0; 3], &p);
            assert!((bone[0] - 0.1).abs() <= PI * 0.025 + 1e-5);
            let ant = part_rotation("left_antenna", [0.0; 3], &p);
            assert!(ant[0].abs() <= PI * 0.03 + 1e-5);
            let front = part_rotation("front_legs", [0.0; 3], &p);
            assert!((front[0] - PI / 8.0).abs() <= PI * 0.1 + 1e-5);
            let mid = part_rotation("middle_legs", [0.0; 3], &p);
            assert!((mid[0] - PI / 4.0).abs() < 1e-6);
            let back = part_rotation("back_legs", [0.0; 3], &p);
            assert!((back[0] - PI / 4.0).abs() <= PI * 0.05 + 1e-5);
        }
        // Le dard n'est jamais tourné (seule sa visibilité change).
        let p = AnimParams {
            limb_swing: 0.5,
            limb_swing_amount: 1.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        assert_eq!(
            part_rotation("stinger", [0.1, 0.2, 0.3], &p),
            [0.1, 0.2, 0.3]
        );
    }

    /// `setupAnim` étendu : âge, posée (`on_ground` + vitesse nulle), dard,
    /// colère et roulis.
    #[test]
    fn animation_bee_etendue() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        let s = EntityAnimationState {
            age_in_ticks: 2.0,
            ..EntityAnimationState::default()
        };
        let bone = part_pose_ext("bone", [0.0; 3], &p, &s);
        let f1 = (2.0f32 * 0.18).cos();
        assert!((bone.rotation[0] - (0.1 + f1 * PI * 0.025)).abs() < 1e-5);
        assert!((bone.offset[1] + f1 * 0.9).abs() < 1e-5);
        let f = 2.0f32 * 120.32113 * PI / 180.0;
        let rw = part_pose_ext("right_wing", [0.0; 3], &p, &s);
        assert!((rw.rotation[2] - f.cos() * PI * 0.15).abs() < 1e-5);
        let ant = part_pose_ext("left_antenna", [0.0; 3], &p, &s);
        assert!((ant.rotation[0] - f1 * PI * 0.03).abs() < 1e-5);
        let front = part_pose_ext("front_legs", [0.0; 3], &p, &s);
        assert!((front.rotation[0] - (-f1 * PI * 0.1 + PI / 8.0)).abs() < 1e-5);
        let back = part_pose_ext("back_legs", [0.0; 3], &p, &s);
        assert!((back.rotation[0] - (-f1 * PI * 0.05 + PI / 4.0)).abs() < 1e-5);
        let mid = part_pose_ext("middle_legs", [0.0; 3], &p, &s);
        assert_eq!(mid.rotation[0], PI / 4.0);

        // Posée sur le sol : ailes repliées (±15°), pattes à 0.
        let ground = EntityAnimationState {
            age_in_ticks: 2.0,
            on_ground: true,
            delta_movement: [0.0; 3],
            ..EntityAnimationState::default()
        };
        let rw = part_pose_ext("right_wing", [0.0; 3], &p, &ground);
        assert_eq!(rw.rotation, [0.0, -0.2618, 0.0]);
        let lw = part_pose_ext("left_wing", [0.0; 3], &p, &ground);
        assert_eq!(lw.rotation, [0.0, 0.2618, 0.0]);
        let front = part_pose_ext("front_legs", [0.0; 3], &p, &ground);
        assert_eq!(front.rotation[0], 0.0);
        let bone = part_pose_ext("bone", [0.0; 3], &p, &ground);
        assert_eq!(bone.rotation[0], 0.0);
        assert_eq!(bone.offset[1], 0.0);

        // En vol, colère : plus de respiration ni d'antennes, pattes à π/4.
        let angry = EntityAnimationState {
            age_in_ticks: 2.0,
            angry: true,
            ..EntityAnimationState::default()
        };
        let bone = part_pose_ext("bone", [0.0; 3], &p, &angry);
        assert_eq!(bone.rotation[0], 0.0);
        assert_eq!(bone.offset[1], 0.0);
        let ant = part_pose_ext("left_antenna", [0.0; 3], &p, &angry);
        assert_eq!(ant.rotation[0], 0.0);
        let front = part_pose_ext("front_legs", [0.0; 3], &p, &angry);
        assert_eq!(front.rotation[0], PI / 4.0);

        // Roulis : rotlerpRad vers 3.0915928 (roulis complet = cible).
        let rolled = EntityAnimationState {
            age_in_ticks: 2.0,
            roll_amount: 1.0,
            ..EntityAnimationState::default()
        };
        let bone = part_pose_ext("bone", [0.0; 3], &p, &rolled);
        assert!((bone.rotation[0] - 3.0915928).abs() < 1e-5);

        // Dard masqué après piqûre.
        assert!(part_pose_ext("stinger", [0.0; 3], &p, &s).visible);
        let stung = EntityAnimationState {
            has_stung: true,
            ..EntityAnimationState::default()
        };
        assert!(!part_pose_ext("stinger", [0.0; 3], &p, &stung).visible);
    }
}
