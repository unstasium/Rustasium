// render/entity/models/parrot.rs - Famille `ParrotModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.ParrotModel.createBodyLayer`
// (`LayerDefinitions.PARROT`, texture 32x32) — kinds `ModelKind::Parrot`.
//
//   body       texOffs(2, 8)   box(-1.5,  0, -1.5, 3,6,3)  pivot ( 0,    16.5,  -3)
//   tail       texOffs(22, 1)  box(-1.5, -1, -1,   3,4,1)  pivot ( 0,    21.07,  1.16)
//   left_wing  texOffs(19, 8)  box(-0.5,  0, -1.5, 1,5,3)  pivot ( 1.5,  16.94, -2.76)
//   right_wing texOffs(19, 8)  box(-0.5,  0, -1.5, 1,5,3)  pivot (-1.5,  16.94, -2.76)
//   head       texOffs(2, 2)   box(-1, -1.5, -1,   2,3,2)  pivot ( 0,    15.69, -2.76)
//     head2    texOffs(10, 0)  box(-1, -0.5, -2,   2,1,4)  pivot ( 0,    -2,    -1)
//     beak1    texOffs(11, 7)  box(-0.5, -1, -0.5, 1,2,1)  pivot ( 0,    -0.5,  -1.5)
//     beak2    texOffs(16, 7)  box(-0.5,  0, -0.5, 1,2,1)  pivot ( 0,    -1.75, -2.45)
//     feather  texOffs(2, 18)  box( 0,   -4, -2,   0,5,4)  pivot ( 0,    -2.15,  0.15)
//   left_leg   texOffs(14, 18) box(-0.5,  0, -0.5, 1,2,1)  pivot ( 1,    22,    -1.05)
//   right_leg  texOffs(14, 18) box(-0.5,  0, -0.5, 1,2,1)  pivot (-1,    22,    -1.05)
//
// `ParrotModel` : `prepare()` (l.129-170) fixe la pose de base (corps x=0.4937,
// ailes x=-0.6981/y=-π, plume x=-0.2214, pattes x=-0.0299) ; `setupAnim`
// (l.77-127) anime ensuite tête, queue et pattes.
//
// Portés par [`part_pose_ext`] via `EntityAnimationState` : état
// `STANDING`/`SITTING`/`PARTY`/`FLYING`/`ON_SHOULDER`
// (`sitting`/`parrot_party`/`parrot_flying`/`parrot_on_shoulder`), positions
// absolues (`head.y`, `body.y`, `tail.y`, ailes `.x/.y`, pattes `.y`),
// `age_in_ticks` (terme `ageInTicks * 0.3` des ailes et oscillation PARTY) et
// `tickCount` (entier, `age_in_ticks.floor()`). Le chemin `part_rotation` reste
// l'état `STANDING` historique (sans positions, âge 0). L'état `ON_SHOULDER`
// est utilisé par la couche `ParrotOnShoulderLayer` du joueur
// (`render/models.rs::player_shoulder_parrot_layers`, âge 0 et tickCount du
// joueur, bras/queue comme `renderOnShoulder`).
use super::{apply_pose, clamp_head_yaw, swing, AnimParams, LEG_SWING};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::{PI, TAU};

/// `ParrotModel.createBodyLayer` : 11 boîtes (body, tail, 2 ailes, tête +
/// head2/beak1/beak2/feather, 2 pattes).
pub fn build() -> ModelPart {
    let leg = |origin: [f32; 3]| {
        ModelPart::new(origin).add_box([14, 18], [-0.5, 0.0, -0.5], [1.0, 2.0, 1.0])
    };
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "body",
            ModelPart::new([0.0, 16.5, -3.0]).add_box([2, 8], [-1.5, 0.0, -1.5], [3.0, 6.0, 3.0]),
        )
        .child(
            "tail",
            ModelPart::new([0.0, 21.07, 1.16]).add_box(
                [22, 1],
                [-1.5, -1.0, -1.0],
                [3.0, 4.0, 1.0],
            ),
        )
        .child(
            "left_wing",
            ModelPart::new([1.5, 16.94, -2.76]).add_box(
                [19, 8],
                [-0.5, 0.0, -1.5],
                [1.0, 5.0, 3.0],
            ),
        )
        .child(
            "right_wing",
            ModelPart::new([-1.5, 16.94, -2.76]).add_box(
                [19, 8],
                [-0.5, 0.0, -1.5],
                [1.0, 5.0, 3.0],
            ),
        )
        .child(
            "head",
            ModelPart::new([0.0, 15.69, -2.76])
                .add_box([2, 2], [-1.0, -1.5, -1.0], [2.0, 3.0, 2.0])
                .child(
                    "head2",
                    ModelPart::new([0.0, -2.0, -1.0]).add_box(
                        [10, 0],
                        [-1.0, -0.5, -2.0],
                        [2.0, 1.0, 4.0],
                    ),
                )
                .child(
                    "beak1",
                    ModelPart::new([0.0, -0.5, -1.5]).add_box(
                        [11, 7],
                        [-0.5, -1.0, -0.5],
                        [1.0, 2.0, 1.0],
                    ),
                )
                .child(
                    "beak2",
                    ModelPart::new([0.0, -1.75, -2.45]).add_box(
                        [16, 7],
                        [-0.5, 0.0, -0.5],
                        [1.0, 2.0, 1.0],
                    ),
                )
                .child(
                    "feather",
                    ModelPart::new([0.0, -2.15, 0.15]).add_box(
                        [2, 18],
                        [0.0, -4.0, -2.0],
                        [0.0, 5.0, 4.0],
                    ),
                ),
        )
        .child("left_leg", leg([1.0, 22.0, -1.05]))
        .child("right_leg", leg([-1.0, 22.0, -1.05]))
}

/// `LayerDefinition.create(mesh, 32, 32)`.
pub fn tex_size() -> [u32; 2] {
    [32, 32]
}

/// Rotation d'une partie (`ParrotModel.prepare` + `setupAnim`, état `STANDING`),
/// à partir de la rotation initiale du modèle (`base`).
///
/// - `body`/`feather`/ailes : constantes de `prepare()` ;
/// - `tail` : `1.015 + cos(phase) * 0.3 * amount` (`setupAnim`, branche
///   `FLYING`/`ON_SHOULDER`/défaut, atteinte par fallthrough depuis `STANDING`) ;
/// - pattes : `-0.0299 + cos(phase [+π]) * 1.4 * amount` (`STANDING`) ;
/// - ailes `zRot = ∓(0.0873 + ageInTicks * 0.3)` : le chemin historique fixe
///   `ageInTicks = 0` (la version complète avec âge, états et positions est
///   dans [`part_pose_ext`]) ; les offsets de position ne sont pas portables
///   par `part_rotation` seul.
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    let phase = p.limb_swing * TAU;
    let amount = p.limb_swing_amount;
    let head = [
        p.head_pitch.to_radians(),
        clamp_head_yaw(p.head_yaw).to_radians(),
        0.0,
    ];

    match name {
        "head" => head,
        // `prepare()` : `body.xRot = 0.4937F`.
        "body" => [0.4937, base[1], base[2]],
        // `setupAnim` : `tail.xRot = 1.015F + cos(limbSwing * 0.6662F) * 0.3F * amount`.
        "tail" => [1.015 + phase.cos() * 0.3 * amount, base[1], base[2]],
        // `prepare()` : xRot = -0.6981F, yRot = -π ; zRot = ∓0.0873F à l'âge 0.
        "left_wing" => [-0.6981, -PI, -0.0873],
        "right_wing" => [-0.6981, -PI, 0.0873],
        // `prepare()` : xRot = -0.0299F ; `STANDING` ajoute le balancement.
        "left_leg" => [-0.0299 + swing(phase, amount, LEG_SWING), 0.0, 0.0],
        "right_leg" => [-0.0299 + swing(phase + PI, amount, LEG_SWING), 0.0, 0.0],
        // `prepare()` : `feather.xRot = -0.2214F`.
        "feather" => [-0.2214, base[1], base[2]],
        _ => base,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ParrotState {
    Flying,
    Standing,
    Sitting,
    Party,
    OnShoulder,
}

/// `ParrotModel.prepare` + `setupAnim` complets.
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
    let tick_count = age.floor();

    // `getState` : PARTY > SITTING > FLYING ; `ON_SHOULDER` est un contexte de
    // rendu explicite prioritaire.
    let st = if state.parrot_on_shoulder {
        ParrotState::OnShoulder
    } else if state.parrot_party {
        ParrotState::Party
    } else if state.sitting {
        ParrotState::Sitting
    } else if state.parrot_flying {
        ParrotState::Flying
    } else {
        ParrotState::Standing
    };

    // `prepare()` : pose de base.
    let body = [0.4937, 0.0, 0.0];
    let feather = [-0.2214, 0.0, 0.0];
    let mut head = [pitch, yaw, 0.0];
    let mut tail = [0.0, 0.0, 0.0];
    let mut left_wing = [-0.6981, -PI, 0.0];
    let mut right_wing = [-0.6981, -PI, 0.0];
    let mut left_leg = [-0.0299, 0.0, 0.0];
    let mut right_leg = [-0.0299, 0.0, 0.0];
    let mut offsets = [[0.0f32; 3]; 7]; // head, body, tail, lw, rw, ll, rl

    // `prepare()` : cas d'état (positions et rotations).
    match st {
        ParrotState::Sitting => {
            offsets[0][1] = 17.59 - 15.69;
            tail[0] = 1.5388988;
            offsets[2][1] = 22.97 - 21.07;
            offsets[1][1] = 18.4 - 16.5;
            left_wing[2] = -0.0873;
            offsets[3][1] = 18.84 - 16.94;
            right_wing[2] = 0.0873;
            offsets[4][1] = 18.84 - 16.94;
            offsets[5][1] = 1.0;
            offsets[6][1] = 1.0;
            left_leg[0] += 1.0;
            right_leg[0] += 1.0;
        }
        ParrotState::Party => {
            left_leg[2] = -0.34906584;
            right_leg[2] = 0.34906584;
        }
        ParrotState::Flying => {
            left_leg[0] += 0.6981317;
            right_leg[0] += 0.6981317;
        }
        ParrotState::Standing | ParrotState::OnShoulder => {}
    }

    // `setupAnim`.
    match st {
        ParrotState::Sitting => {
            // setupAnim : rien de plus (break).
        }
        ParrotState::Party => {
            let c = tick_count.cos();
            let s = tick_count.sin();
            offsets[0] = [c, s, 0.0];
            head = [0.0, 0.0, s * 0.4];
            offsets[1] = [c, s, 0.0];
            left_wing[2] = -0.0873 - age;
            offsets[3] = [c, s, 0.0];
            right_wing[2] = 0.0873 + age;
            offsets[4] = [c, s, 0.0];
            offsets[2] = [c, s, 0.0];
        }
        ParrotState::Standing | ParrotState::Flying | ParrotState::OnShoulder => {
            if st == ParrotState::Standing {
                left_leg[0] += swing(phase, amount, LEG_SWING);
                right_leg[0] += swing(phase + PI, amount, LEG_SWING);
            }
            let f2 = age * 0.3;
            offsets[0][1] = f2;
            tail[0] = 1.015 + phase.cos() * 0.3 * amount;
            offsets[2][1] = f2;
            offsets[1][1] = f2;
            left_wing[2] = -0.0873 - age;
            offsets[3][1] = f2;
            right_wing[2] = 0.0873 + age;
            offsets[4][1] = f2;
            offsets[5][1] = f2;
            offsets[6][1] = f2;
        }
    }

    let mut pose = PartPose::rotation_only(base);
    match name {
        "head" => {
            pose.rotation = head;
            pose.offset = offsets[0];
        }
        "body" => {
            pose.rotation = body;
            pose.offset = offsets[1];
        }
        "tail" => {
            pose.rotation = tail;
            pose.offset = offsets[2];
        }
        "left_wing" => {
            pose.rotation = left_wing;
            pose.offset = offsets[3];
        }
        "right_wing" => {
            pose.rotation = right_wing;
            pose.offset = offsets[4];
        }
        "left_leg" => {
            pose.rotation = left_leg;
            pose.offset = offsets[5];
        }
        "right_leg" => {
            pose.rotation = right_leg;
            pose.offset = offsets[6];
        }
        "feather" => pose.rotation = feather,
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

    fn params() -> AnimParams {
        AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 1.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        }
    }

    fn cubes_rec(part: &ModelPart) -> usize {
        part.cubes.len()
            + part
                .children
                .iter()
                .map(|(_, c)| cubes_rec(c))
                .sum::<usize>()
    }

    /// 11 boîtes, arbre tête (head2/beak1/beak2/feather) et pivots exacts.
    #[test]
    fn boites_perroquet_vanilla() {
        let m = build();
        assert_eq!(m.children.len(), 7, "7 parties racine");
        assert_eq!(cubes_rec(&m), 11, "11 boîtes");

        let body = m.get("body").unwrap();
        assert_eq!(body.origin, [0.0, 16.5, -3.0]);
        assert_eq!(body.cubes[0].tex_offs, [2, 8]);
        assert_eq!(body.cubes[0].min, [-1.5, 0.0, -1.5]);
        assert_eq!(body.cubes[0].max, [1.5, 6.0, 1.5]);

        let tail = m.get("tail").unwrap();
        assert_eq!(tail.origin, [0.0, 21.07, 1.16]);
        assert_eq!(tail.cubes[0].tex_offs, [22, 1]);
        assert_eq!(tail.cubes[0].max, [1.5, 3.0, 0.0]);

        assert_eq!(m.get("left_wing").unwrap().origin, [1.5, 16.94, -2.76]);
        assert_eq!(m.get("right_wing").unwrap().origin, [-1.5, 16.94, -2.76]);
        assert_eq!(m.get("left_wing").unwrap().cubes[0].tex_offs, [19, 8]);
        assert_eq!(m.get("left_wing").unwrap().cubes[0].max, [0.5, 5.0, 1.5]);

        let head = m.get("head").unwrap();
        assert_eq!(head.origin, [0.0, 15.69, -2.76]);
        assert_eq!(head.cubes[0].tex_offs, [2, 2]);
        assert_eq!(head.get("head2").unwrap().origin, [0.0, -2.0, -1.0]);
        assert_eq!(head.get("head2").unwrap().cubes[0].tex_offs, [10, 0]);
        assert_eq!(head.get("beak1").unwrap().cubes[0].tex_offs, [11, 7]);
        assert_eq!(head.get("beak2").unwrap().cubes[0].tex_offs, [16, 7]);
        let feather = head.get("feather").unwrap();
        assert_eq!(feather.origin, [0.0, -2.15, 0.15]);
        assert_eq!(feather.cubes[0].tex_offs, [2, 18]);
        assert_eq!(feather.cubes[0].size(), [0.0, 5.0, 4.0]);

        assert_eq!(m.get("left_leg").unwrap().origin, [1.0, 22.0, -1.05]);
        assert_eq!(m.get("right_leg").unwrap().origin, [-1.0, 22.0, -1.05]);
        assert_eq!(m.get("left_leg").unwrap().cubes[0].tex_offs, [14, 18]);
    }

    /// `LayerDefinition.create(mesh, 32, 32)`.
    #[test]
    fn texture_32x32() {
        assert_eq!(tex_size(), [32, 32]);
    }

    /// `prepare()` + `setupAnim` (`STANDING`) : pose de base, queue bornée,
    /// pattes opposées, tête alignée sur le regard.
    #[test]
    fn animation_perroquet_debout() {
        let p = AnimParams {
            head_yaw: 15.0,
            head_pitch: 10.0,
            ..params()
        };
        let head = part_rotation("head", [0.0; 3], &p);
        assert!((head[0] - 10.0f32.to_radians()).abs() < 1e-6);
        assert!((head[1] - 15.0f32.to_radians()).abs() < 1e-6);
        assert_eq!(head[2], 0.0);

        // `prepare()` : constantes du corps, de la plume et des ailes.
        assert!((part_rotation("body", [0.0; 3], &p)[0] - 0.4937).abs() < 1e-6);
        assert!((part_rotation("feather", [0.0; 3], &p)[0] + 0.2214).abs() < 1e-6);
        let lw = part_rotation("left_wing", [0.0; 3], &p);
        assert!((lw[0] + 0.6981).abs() < 1e-6);
        assert!((lw[1] + PI).abs() < 1e-6);
        assert!((lw[2] + 0.0873).abs() < 1e-6);
        assert!((part_rotation("right_wing", [0.0; 3], &p)[2] - 0.0873).abs() < 1e-6);

        // Queue : `1.015 ± 0.3` → bornes [0.715, 1.315].
        assert!((part_rotation("tail", [0.0; 3], &p)[0] - 1.315).abs() < 1e-5);
        let half = AnimParams {
            limb_swing: 0.5,
            ..p
        };
        assert!((part_rotation("tail", [0.0; 3], &half)[0] - 0.715).abs() < 1e-5);

        // Pattes `STANDING` : -0.0299 ± 1.4 (opposées).
        let left = part_rotation("left_leg", [0.0; 3], &p)[0];
        let right = part_rotation("right_leg", [0.0; 3], &p)[0];
        assert!((left - (-0.0299 + LEG_SWING)).abs() < 1e-5);
        assert!((right - (-0.0299 - LEG_SWING)).abs() < 1e-5);
        assert!((left + right + 2.0 * 0.0299).abs() < 1e-5, "opposées");
    }

    /// `animate` pose le clone (corps incliné par `prepare`).
    #[test]
    fn animate_mute_le_clone() {
        let mut m = build();
        animate(&mut m, &params());
        assert!((m.get("body").unwrap().rotation[0] - 0.4937f32.to_degrees()).abs() < 1e-6);
        assert!((m.get("left_leg").unwrap().rotation[0] - (-0.0299 + LEG_SWING).to_degrees()).abs() < 1e-5);
        // Le template reste vierge (rotations `PartPose` = 0).
        assert_eq!(build().get("body").unwrap().rotation, [0.0; 3]);
    }

    /// États `SITTING`/`PARTY`/`FLYING`/`ON_SHOULDER` et positions.
    #[test]
    fn animation_perroquet_etats() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 15.0,
            head_pitch: 10.0,
        };
        // Assis : positions relevées de 1.9, pattes +1, pattes xRot +1.
        let sitt = EntityAnimationState {
            sitting: true,
            age_in_ticks: 3.0,
            ..EntityAnimationState::default()
        };
        let head = part_pose_ext("head", [0.0; 3], &p, &sitt);
        assert!((head.offset[1] - 1.9).abs() < 1e-5);
        assert!((head.rotation[0] - 10.0f32.to_radians()).abs() < 1e-5);
        let body = part_pose_ext("body", [0.0; 3], &p, &sitt);
        assert!((body.offset[1] - 1.9).abs() < 1e-5);
        let tail = part_pose_ext("tail", [0.0; 3], &p, &sitt);
        assert_eq!(tail.rotation[0], 1.5388988);
        assert!((tail.offset[1] - 1.9).abs() < 1e-5);
        let lw = part_pose_ext("left_wing", [0.0; 3], &p, &sitt);
        assert_eq!(lw.rotation[2], -0.0873);
        assert!((lw.offset[1] - 1.9).abs() < 1e-5);
        let rw = part_pose_ext("right_wing", [0.0; 3], &p, &sitt);
        assert_eq!(rw.rotation[2], 0.0873);
        let ll = part_pose_ext("left_leg", [0.0; 3], &p, &sitt);
        assert!((ll.rotation[0] - (-0.0299 + 1.0)).abs() < 1e-5);
        assert_eq!(ll.offset, [0.0, 1.0, 0.0]);

        // Party : oscillation cos/sin(tickCount), ailes zRot = ∓(0.0873 + age).
        let party = EntityAnimationState {
            parrot_party: true,
            age_in_ticks: 2.0,
            ..EntityAnimationState::default()
        };
        let head = part_pose_ext("head", [0.0; 3], &p, &party);
        assert!((head.offset[0] - 2.0f32.cos()).abs() < 1e-5);
        assert!((head.offset[1] - 2.0f32.sin()).abs() < 1e-5);
        assert_eq!(head.rotation[0], 0.0);
        assert_eq!(head.rotation[1], 0.0);
        assert!((head.rotation[2] - 2.0f32.sin() * 0.4).abs() < 1e-5);
        let lw = part_pose_ext("left_wing", [0.0; 3], &p, &party);
        assert!((lw.rotation[2] + 0.0873 + 2.0).abs() < 1e-5);
        assert!((lw.offset[0] - 2.0f32.cos()).abs() < 1e-5);
        assert!((lw.offset[1] - 2.0f32.sin()).abs() < 1e-5);
        let ll = part_pose_ext("left_leg", [0.0; 3], &p, &party);
        assert_eq!(ll.rotation[2], -0.34906584);
        assert_eq!(ll.offset, [0.0; 3]);

        // En vol : pattes +0.6981317, pas de balancement, y offset age*0.3.
        let fly = EntityAnimationState {
            parrot_flying: true,
            age_in_ticks: 2.0,
            ..EntityAnimationState::default()
        };
        let ll = part_pose_ext("left_leg", [0.0; 3], &p, &fly);
        assert!((ll.rotation[0] - (-0.0299 + 0.6981317)).abs() < 1e-5);
        assert!((ll.offset[1] - 0.6).abs() < 1e-5);
        let lw = part_pose_ext("left_wing", [0.0; 3], &p, &fly);
        assert!((lw.rotation[2] + 0.0873 + 2.0).abs() < 1e-5);
        assert!((lw.offset[1] - 0.6).abs() < 1e-5);
        let tail = part_pose_ext("tail", [0.0; 3], &p, &fly);
        assert!((tail.rotation[0] - 1.015).abs() < 1e-5);

        // Debout : balancement des pattes + positions age*0.3.
        let stand = EntityAnimationState {
            age_in_ticks: 2.0,
            ..EntityAnimationState::default()
        };
        let p_swing = AnimParams {
            limb_swing_amount: 1.0,
            ..p
        };
        let ll = part_pose_ext("left_leg", [0.0; 3], &p_swing, &stand);
        assert!((ll.rotation[0] - (-0.0299 + LEG_SWING)).abs() < 1e-5);
        assert!((ll.offset[1] - 0.6).abs() < 1e-5);
        // Épaule : même branche par défaut.
        let shoulder = EntityAnimationState {
            parrot_on_shoulder: true,
            age_in_ticks: 2.0,
            ..EntityAnimationState::default()
        };
        let ll = part_pose_ext("left_leg", [0.0; 3], &p, &shoulder);
        assert!((ll.rotation[0] + 0.0299).abs() < 1e-5);
        assert!((ll.offset[1] - 0.6).abs() < 1e-5);
    }
}
