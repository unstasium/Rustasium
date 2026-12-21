// render/entity/models/cat.rs - Famille `CatModel` (Java 1.20.1).
//
// MCP: `CatModel extends OcelotModel` — **aucun** `createBodyLayer` propre :
// `LayerDefinitions.java:125` `layerdefinition9 = LayerDefinition.create(
// OcelotModel.createBodyMesh(CubeDeformation.NONE), 64, 32)`, posée pour
// `CAT` (:148) **et** `OCELOT` (:211). En 1.20.1 la géométrie du chat est donc
// identique à celle de l'ocelot (crâne/museau/oreilles compris) ; seule
// l'animation diffère (`CatModel.setupAnim` ajoute les états d'assise couchée).
//
// `CatModel.setupAnim` : `super.setupAnim` (= `OcelotModel`, état 1 par défaut)
// puis, si `lieDownAmount > 0`, tête/pattes/queues via `rotlerpRad`
// (`getLieDownAmount`/`getLieDownAmountTail`/`getRelaxStateOneAmount`), et
// `prepareMobModel` : assise (`isInSittingPose`) + reset des pattes/tête.
// Portés par [`part_pose_ext`] depuis `EntityAnimationState` :
// `sitting`, `cat_lie_down_amount`, `cat_lie_down_amount_tail`,
// `cat_relax_state_one_amount` (+ `crouching`/`sprinting` hérités d'ocelot).
use super::ocelot;
use super::{apply_pose, AnimParams};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// `LayerDefinitions.CAT` : même mesh que `OCELOT` (`layerdefinition9`).
pub fn build() -> ModelPart {
    // MCP: LayerDefinitions.java:125,148 — `OcelotModel.createBodyMesh(NONE)`.
    ocelot::build()
}

/// `LayerDefinition.create(mesh, 64, 32)` (partagée avec l'ocelot).
pub fn tex_size() -> [u32; 2] {
    [64, 32]
}

/// Rotation d'une partie (`OcelotModel.setupAnim` hérité, état 1 par défaut) ;
/// les états couchés/assis du chat sont portés par [`part_pose_ext`].
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    ocelot::part_rotation(name, base, p)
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

/// `CatModel.prepareMobModel` + `setupAnim` complets (assise + couché/relax).
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let lie = state.cat_lie_down_amount;
    let lie_tail = state.cat_lie_down_amount_tail;
    let relax = state.cat_relax_state_one_amount;

    let code = if state.crouching {
        0
    } else if state.sprinting {
        2
    } else {
        1
    };
    let mut pose = ocelot::base_pose_ext(
        name,
        base,
        p,
        if state.sitting { 3 } else { code },
        state,
    );

    // `prepareMobModel` : si `lieDownAmount <= 0`, remise à zéro tête/pattes
    // (les rotations x des pattes et de la tête sont ensuite réécrites par
    // `setupAnim` ; seuls `zRot` et les positions comptent ici, déjà aux
    // valeurs par défaut du mesh).
    if lie <= 0.0 {
        match name {
            "head" | "left_front_leg" | "right_front_leg" | "right_hind_leg" => {
                pose.rotation[2] = 0.0;
            }
            _ => {}
        }
    }

    // `prepareMobModel` : `if (isInSittingPose()) { ... state = 3 }`.
    if state.sitting {
        match name {
            "body" => {
                pose.rotation[0] = PI / 4.0;
                pose.offset[1] += -4.0;
                pose.offset[2] += 5.0;
            }
            "head" => {
                pose.offset[1] += -3.3;
                pose.offset[2] += 1.0;
            }
            "tail1" => {
                pose.offset[1] += 8.0;
                pose.offset[2] += -2.0;
                pose.rotation[0] = 1.7278761;
            }
            "tail2" => {
                pose.offset[1] += 2.0;
                pose.offset[2] += -0.8;
                pose.rotation[0] = 2.670354;
            }
            "left_front_leg" | "right_front_leg" => {
                pose.rotation[0] = -0.15707964;
                pose.offset[1] = 16.1 - 14.1;
                pose.offset[2] = -7.0 - (-5.0);
            }
            "left_hind_leg" | "right_hind_leg" => {
                pose.rotation[0] = -FRAC_PI_2;
                pose.offset[1] = 21.0 - 18.0;
                pose.offset[2] = 1.0 - 5.0;
            }
            _ => {}
        }
    }

    // `setupAnim` : branche `lieDownAmount > 0`.
    if lie > 0.0 {
        match name {
            "head" => {
                pose.rotation[2] = rotlerp_rad(lie, pose.rotation[2], -1.2707963);
                pose.rotation[1] = rotlerp_rad(lie, pose.rotation[1], 1.2707963);
            }
            "left_front_leg" => pose.rotation[0] = -1.2707963,
            "right_front_leg" => {
                pose.rotation[0] = -0.47079635;
                pose.rotation[2] = -0.2;
                // `rightFrontLeg.x = -0.2` (pivot d'origine −1.2).
                pose.offset[0] = 1.0;
            }
            "left_hind_leg" => pose.rotation[0] = -0.4,
            "right_hind_leg" => {
                pose.rotation[0] = 0.5;
                pose.rotation[2] = -0.5;
                // `rightHindLeg.x = -0.3`, `.y = 20` (origine −1.1, 18).
                pose.offset[0] = 0.8;
                pose.offset[1] = 2.0;
            }
            "tail1" => {
                pose.rotation[0] = rotlerp_rad(lie_tail, pose.rotation[0], 0.8);
            }
            "tail2" => {
                pose.rotation[0] = rotlerp_rad(lie_tail, pose.rotation[0], -0.4);
            }
            _ => {}
        }
    }
    if relax > 0.0 && name == "head" {
        pose.rotation[0] = rotlerp_rad(relax, pose.rotation[0], -0.58177644);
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

    /// Le chat partage exactement le mesh de l'ocelot (`layerdefinition9`) :
    /// mêmes 11 cubes, même tête à museau (`OcelotModel`).
    #[test]
    fn boites_chat_identiques_ocelot() {
        let cat = build();
        let ocelot = ocelot::build();
        assert_eq!(cat.children.len(), ocelot.children.len());
        let total: usize = cat
            .children
            .iter()
            .map(|(_, p)| p.cubes.len())
            .sum::<usize>();
        assert_eq!(total, 11);
        let head = cat.get("head").unwrap();
        assert_eq!(head.cubes.len(), 4);
        assert_eq!(head.cubes[1].tex_offs, [0, 24]); // museau (nose)
        assert_eq!(head.cubes[1].min, [-1.5, -0.001, -4.0]);
        assert_eq!(head.origin, [0.0, 15.0, -9.0]);
        assert_eq!(cat.get("body").unwrap().rotation, [90.0, 0.0, 0.0]);
        assert_eq!(cat.get("tail1").unwrap().origin, [0.0, 15.0, 8.0]);
        assert_eq!(cat.get("tail2").unwrap().cubes[0].inflate, -0.02);
        // Pivots des pattes (avant/arrière) inchangés.
        assert_eq!(cat.get("left_front_leg").unwrap().origin, [1.2, 14.1, -5.0]);
        assert_eq!(cat.get("right_hind_leg").unwrap().origin, [-1.1, 18.0, 5.0]);
    }

    /// Animation héritée : identique à `OcelotModel.setupAnim` (état 1).
    #[test]
    fn animation_chat_heritee_ocelot() {
        let p = AnimParams {
            limb_swing: 0.5,
            limb_swing_amount: 0.8,
            head_yaw: 45.0,
            head_pitch: -10.0,
        };
        for name in [
            "head",
            "body",
            "tail1",
            "tail2",
            "left_hind_leg",
            "right_hind_leg",
            "left_front_leg",
            "right_front_leg",
        ] {
            let base = [0.1, 0.2, 0.3];
            assert_eq!(
                part_rotation(name, base, &p),
                ocelot::part_rotation(name, base, &p),
                "{name}"
            );
        }
        // Bornes : pattes dans ±0.8 (amplitude 1.0).
        assert!(part_rotation("left_hind_leg", [0.0; 3], &p)[0].abs() <= 0.8 + 1e-5);
        assert!((part_rotation("head", [0.0; 3], &p)[1].to_degrees() - 45.0).abs() < 1e-4);
    }

    fn params() -> AnimParams {
        AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        }
    }

    /// Chat assis (`isInSittingPose`) : positions/rotations de `prepareMobModel`.
    #[test]
    fn animation_chat_assis() {
        let p = params();
        let s = EntityAnimationState {
            sitting: true,
            ..EntityAnimationState::default()
        };
        let body = part_pose_ext("body", [FRAC_PI_2, 0.0, 0.0], &p, &s);
        assert!((body.rotation[0] - PI / 4.0).abs() < 1e-6);
        assert_eq!(body.offset, [0.0, -4.0, 5.0]);
        let head = part_pose_ext("head", [0.0; 3], &p, &s);
        assert_eq!(head.offset, [0.0, -3.3, 1.0]);
        let tail1 = part_pose_ext("tail1", [0.0; 3], &p, &s);
        assert_eq!(tail1.offset, [0.0, 8.0, -2.0]);
        assert!((tail1.rotation[0] - 1.7278761).abs() < 1e-6);
        let tail2 = part_pose_ext("tail2", [0.0; 3], &p, &s);
        assert_eq!(tail2.offset, [0.0, 2.0, -0.8]);
        assert!((tail2.rotation[0] - 2.670354).abs() < 1e-6);
        let lf = part_pose_ext("left_front_leg", [0.0; 3], &p, &s);
        assert!((lf.rotation[0] + 0.15707964).abs() < 1e-6);
        assert_eq!(lf.offset, [0.0, 2.0, -2.0]);
        let rh = part_pose_ext("right_hind_leg", [0.0; 3], &p, &s);
        assert!((rh.rotation[0] + FRAC_PI_2).abs() < 1e-6);
        assert_eq!(rh.offset, [0.0, 3.0, -4.0]);
    }

    /// Chat couché (`lieDownAmount`) et relax (`relaxStateOneAmount`).
    #[test]
    fn animation_chat_couche_et_relax() {
        let p = params();
        let s = EntityAnimationState {
            cat_lie_down_amount: 1.0,
            cat_lie_down_amount_tail: 1.0,
            ..EntityAnimationState::default()
        };
        let head = part_pose_ext("head", [0.0; 3], &p, &s);
        assert!((head.rotation[2] + 1.2707963).abs() < 1e-5);
        assert!((head.rotation[1] - 1.2707963).abs() < 1e-5);
        let lf = part_pose_ext("left_front_leg", [0.0; 3], &p, &s);
        assert!((lf.rotation[0] + 1.2707963).abs() < 1e-6);
        let rf = part_pose_ext("right_front_leg", [0.0; 3], &p, &s);
        assert!((rf.rotation[0] + 0.47079635).abs() < 1e-6);
        assert!((rf.rotation[2] + 0.2).abs() < 1e-6);
        assert!((rf.offset[0] - 1.0).abs() < 1e-6);
        let lh = part_pose_ext("left_hind_leg", [0.0; 3], &p, &s);
        assert!((lh.rotation[0] + 0.4).abs() < 1e-6);
        let rh = part_pose_ext("right_hind_leg", [0.0; 3], &p, &s);
        assert!((rh.rotation[0] - 0.5).abs() < 1e-6);
        assert!((rh.rotation[2] + 0.5).abs() < 1e-6);
        assert!((rh.offset[0] - 0.8).abs() < 1e-6);
        assert!((rh.offset[1] - 2.0).abs() < 1e-6);
        let tail1 = part_pose_ext("tail1", [0.0; 3], &p, &s);
        assert!((tail1.rotation[0] - 0.8).abs() < 1e-5);
        let tail2 = part_pose_ext("tail2", [0.0; 3], &p, &s);
        assert!((tail2.rotation[0] + 0.4).abs() < 1e-5);

        // Coucher partiel : interpolation `rotlerpRad`.
        let half = EntityAnimationState {
            cat_lie_down_amount: 0.5,
            cat_lie_down_amount_tail: 0.5,
            ..EntityAnimationState::default()
        };
        let lf = part_pose_ext("left_front_leg", [0.0; 3], &p, &half);
        assert!((lf.rotation[0] + 1.2707963).abs() < 1e-6);
        // Relax : tête vers −0.58177644 rad.
        let relax = EntityAnimationState {
            cat_relax_state_one_amount: 1.0,
            ..EntityAnimationState::default()
        };
        let head = part_pose_ext("head", [0.0; 3], &p, &relax);
        assert!((head.rotation[0] + 0.58177644).abs() < 1e-5);
        // Sans coucher : zRot de la tête remis à 0.
        let idle = part_pose_ext("head", [0.0; 3], &p, &EntityAnimationState::default());
        assert_eq!(idle.rotation[2], 0.0);
    }
}
