// render/entity/models/piglin.rs - Famille `PiglinModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.PiglinModel.createMesh(CubeDeformation.NONE)`
// (`LayerDefinitions.PIGLIN`/`PIGLIN_BRUTE`/`ZOMBIFIED_PIGLIN`, 64x64) —
// partagé brute/zombifié. Part de `PlayerModel.createMesh(NONE, false)` (joueur
// « wide »), puis remplace corps/tête/chapeau :
//
//   head       texOffs(0, 0)   box(-5, -8, -4, 10, 8, 8)   pivot ZERO
//              texOffs(31, 1)  box(-2, -4, -5, 4, 4, 1)    (groin)
//              texOffs(2, 4)   box(2, -2, -5, 1, 2, 1)     (défense droite)
//              texOffs(2, 0)   box(-3, -2, -5, 1, 2, 1)    (défense gauche)
//   left_ear   texOffs(51, 6)  box(0, 0, -2, 1, 5, 4)      pivot (4.5, −6, 0) rot z=−π/6
//   right_ear  texOffs(39, 6)  box(-1, 0, -2, 1, 5, 4)     pivot (−4.5, −6, 0) rot z=π/6
//   hat        vide (CubeListBuilder.create()), pivot ZERO
//   body       texOffs(16, 16) box(-4, 0, -2, 8, 12, 4)    pivot ZERO
//   right_arm  texOffs(40, 16) box(-3, -2, -2, 4, 12, 4)   pivot (−5, 2, 0)
//   left_arm   texOffs(32, 48) box(-1, -2, -2, 4, 12, 4)   pivot (5, 2, 0)
//   right_leg  texOffs(0, 16)  box(-2, 0, -2, 4, 12, 4)    pivot (−1.9, 12, 0)
//   left_leg   texOffs(16, 48) box(-2, 0, -2, 4, 12, 4)    pivot (1.9, 12, 0)
//   left_sleeve  texOffs(48, 48) box(-1, -2, -2, 4, 12, 4) gonflé 0.25, pivot (5, 2, 0)
//   right_sleeve texOffs(40, 32) box(-3, -2, -2, 4, 12, 4) gonflé 0.25, pivot (−5, 2, 0)
//   left_pants   texOffs(0, 48)  box(-2, 0, -2, 4, 12, 4)  gonflé 0.25, pivot (1.9, 12, 0)
//   right_pants  texOffs(0, 32)  box(-2, 0, -2, 4, 12, 4)  gonflé 0.25, pivot (−1.9, 12, 0)
//   jacket       texOffs(16, 32) box(-4, 0, -2, 8, 12, 4)  gonflé 0.25, pivot ZERO
//
// `PlayerModel` `ear` (texOffs 24,0) et `cloak` (0,0) existent dans le mesh Java
// mais ne sont **jamais rendus** pour un piglin (`renderEars`/`renderCloak`
// réservés au joueur).
//
// Écarts documentés : `cloak` n'est pas rendu pour un piglin (`PiglinRenderer`
// n'appelle pas `renderCloak`, comme `ear`) ; les arguments `1.0F, 0.5F` de
// `PlayerModel.createMesh` l.71 sont les échelles UV `uScale/vScale` (et non
// un `CubeDeformation`), sans effet sur la géométrie.
//
// `setupAnim` : `PlayerModel` (`HumanoidModel.setupAnim` + copies
// pantalons/manches/veste/chapeau) puis oreilles
// (`±π/6 ∓ cos(age × 0.1 + limbSwing × 0.5) × (0.08 + amount × 0.4)`), puis
// `PiglinArmPose` (DANCING, ATTACKING_WITH_MELEE_WEAPON + `swingWeaponDown` /
// `holdWeaponHigh`, CROSSBOW_HOLD/CHARGE, ADMIRING_ITEM) ou
// `animateZombieArms` pour le zombifié. Porté par [`part_pose_ext`] /
// [`part_pose_ext_with_kind`] via `EntityAnimationState`.
use super::{apply_pose, clamp_head_yaw, humanoid, swing, AnimParams, ARM_SWING, LEG_SWING, LEG_YAW_RAD};
use crate::render::entity::animation::{EntityAnimationState, PiglinArmPose};
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::{PI, TAU};

/// Conversion phase projet 0..1 → `limbSwing` Vanilla (`limbSwing × 0.6662`).
const LIMB_SWING: f32 = TAU / 0.6662;

/// `PiglinModel.createMesh(CubeDeformation.NONE)`.
pub fn build() -> ModelPart {
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "head",
            ModelPart::new([0.0, 0.0, 0.0])
                .add_box([0, 0], [-5.0, -8.0, -4.0], [10.0, 8.0, 8.0])
                .add_box([31, 1], [-2.0, -4.0, -5.0], [4.0, 4.0, 1.0])
                .add_box([2, 4], [2.0, -2.0, -5.0], [1.0, 2.0, 1.0])
                .add_box([2, 0], [-3.0, -2.0, -5.0], [1.0, 2.0, 1.0])
                .child(
                    "left_ear",
                    ModelPart::new([4.5, -6.0, 0.0])
                        .rotated([0.0, 0.0, (-(PI / 6.0f32)).to_degrees()])
                        .add_box([51, 6], [0.0, 0.0, -2.0], [1.0, 5.0, 4.0]),
                )
                .child(
                    "right_ear",
                    ModelPart::new([-4.5, -6.0, 0.0])
                        .rotated([0.0, 0.0, (PI / 6.0f32).to_degrees()])
                        .add_box([39, 6], [-1.0, 0.0, -2.0], [1.0, 5.0, 4.0]),
                ),
        )
        // `addOrReplaceChild("hat", CubeListBuilder.create(), PartPose.ZERO)`.
        .child("hat", ModelPart::new([0.0, 0.0, 0.0]))
        .child(
            "body",
            ModelPart::new([0.0, 0.0, 0.0]).add_box([16, 16], [-4.0, 0.0, -2.0], [8.0, 12.0, 4.0]),
        )
        .child(
            "right_arm",
            ModelPart::new([-5.0, 2.0, 0.0]).add_box(
                [40, 16],
                [-3.0, -2.0, -2.0],
                [4.0, 12.0, 4.0],
            ),
        )
        .child(
            "left_arm",
            ModelPart::new([5.0, 2.0, 0.0]).add_box([32, 48], [-1.0, -2.0, -2.0], [4.0, 12.0, 4.0]),
        )
        .child(
            "right_leg",
            ModelPart::new([-1.9, 12.0, 0.0]).add_box([0, 16], [-2.0, 0.0, -2.0], [4.0, 12.0, 4.0]),
        )
        .child(
            "left_leg",
            ModelPart::new([1.9, 12.0, 0.0]).add_box([16, 48], [-2.0, 0.0, -2.0], [4.0, 12.0, 4.0]),
        )
        .child(
            "left_sleeve",
            ModelPart::new([5.0, 2.0, 0.0]).add_box_inflated(
                [48, 48],
                [-1.0, -2.0, -2.0],
                [4.0, 12.0, 4.0],
                0.25,
            ),
        )
        .child(
            "right_sleeve",
            ModelPart::new([-5.0, 2.0, 0.0]).add_box_inflated(
                [40, 32],
                [-3.0, -2.0, -2.0],
                [4.0, 12.0, 4.0],
                0.25,
            ),
        )
        .child(
            "left_pants",
            ModelPart::new([1.9, 12.0, 0.0]).add_box_inflated(
                [0, 48],
                [-2.0, 0.0, -2.0],
                [4.0, 12.0, 4.0],
                0.25,
            ),
        )
        .child(
            "right_pants",
            ModelPart::new([-1.9, 12.0, 0.0]).add_box_inflated(
                [0, 32],
                [-2.0, 0.0, -2.0],
                [4.0, 12.0, 4.0],
                0.25,
            ),
        )
        .child(
            "jacket",
            ModelPart::new([0.0, 0.0, 0.0]).add_box_inflated(
                [16, 32],
                [-4.0, 0.0, -2.0],
                [8.0, 12.0, 4.0],
                0.25,
            ),
        )
}

/// `LayerDefinition.create(mesh, 64, 64)`.
pub fn tex_size() -> [u32; 2] {
    [64, 64]
}

/// Rotation d'une partie (chemin historique `PiglinModel.setupAnim` :
/// `super.setupAnim` (`HumanoidModel`) + oreilles ; pantalons/manches/veste
/// suivent par `copyFrom` ; l'âge et les poses de bras d'entité sont portés
/// par [`part_pose_ext`]).
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    let phase = p.limb_swing * TAU; // `limbSwing × 0.6662`
    let amount = p.limb_swing_amount;
    let yaw = clamp_head_yaw(p.head_yaw).to_radians();
    let pitch = p.head_pitch.to_radians();
    let limb = p.limb_swing * LIMB_SWING; // `limbSwing` Vanilla
                                          // `f1 = age × 0.1 + limbSwing × 0.5` : le chemin historique fixe l'âge à 0.
    let f1 = limb * 0.5;
    let f2 = 0.08 + amount * 0.4;

    match name {
        // `head.yRot = headYaw` ; `head.xRot = headPitch` ; `hat.copyFrom(head)`.
        "head" | "hat" => [pitch, yaw, 0.0],
        // Bras : `cos(limbSwing × 0.6662 + π|0) × 2 × amount × 0.5` (bob d'âge
        // à 0 dans le chemin historique).
        "right_arm" | "right_sleeve" => [swing(phase + PI, amount, ARM_SWING), 0.0, 0.0],
        "left_arm" | "left_sleeve" => [swing(phase, amount, ARM_SWING), 0.0, 0.0],
        // Jambes : `cos(limbSwing × 0.6662 + 0|π) × 1.4 × amount` + pincement 0.005 rad.
        "right_leg" | "right_pants" => [swing(phase, amount, LEG_SWING), LEG_YAW_RAD, LEG_YAW_RAD],
        "left_leg" | "left_pants" => [
            swing(phase + PI, amount, LEG_SWING),
            -LEG_YAW_RAD,
            -LEG_YAW_RAD,
        ],
        // `body.xRot = 0` ; `jacket.copyFrom(body)`.
        "body" | "jacket" => [0.0, 0.0, 0.0],
        // Oreilles : `leftEar.zRot = −π/6 − cos(f1 × 1.2) × f2` ;
        // `rightEar.zRot = π/6 + cos(f1) × f2`.
        "left_ear" => [0.0, 0.0, -(PI / 6.0) - (f1 * 1.2).cos() * f2],
        "right_ear" => [0.0, 0.0, PI / 6.0 + f1.cos() * f2],
        _ => base,
    }
}

/// `PiglinModel.setupAnim` pour `ZOMBIFIED_PIGLIN` : `AnimationUtils.
/// animateZombieArms(leftArm, rightArm, isAggressive, attackTime, ageInTicks)`
/// remplace la pose des bras (et les manches `copyFrom`). Le reste suit le
/// piglin (tête, oreilles, jambes).
pub fn part_rotation_zombified(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    aggressive: bool,
    attack_time: f32,
) -> [f32; 3] {
    match name {
        "right_arm" | "right_sleeve" => zombie_arm(true, aggressive, attack_time),
        "left_arm" | "left_sleeve" => zombie_arm(false, aggressive, attack_time),
        _ => part_rotation(name, base, p),
    }
}

/// `AnimationUtils.animateZombieArms` pour un bras (âge 0 : `bobArms` ajoute
/// `zRot = ±0.1`, `xRot` inchangé).
fn zombie_arm(right: bool, aggressive: bool, attack_time: f32) -> [f32; 3] {
    let attack_time = attack_time.clamp(0.0, 1.0);
    let f = (attack_time * PI).sin();
    let f1 = ((1.0 - (1.0 - attack_time) * (1.0 - attack_time)) * PI).sin();
    let x_base = -PI / if aggressive { 1.5 } else { 2.25 };
    let x = x_base + f * 1.2 - f1 * 0.4;
    let y = if right {
        -(0.1 - f * 0.6)
    } else {
        0.1 - f * 0.6
    };
    let z = if right { 0.1 } else { -0.1 };
    [x, y, z]
}

/// `PiglinModel.setupAnim` complet (piglin ou zombifié).
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    part_pose_ext_with_kind(name, base, p, state, false)
}

/// Variante `zombified` : `EntityType.ZOMBIFIED_PIGLIN` remplace les poses de
/// bras par `animateZombieArms`.
pub fn part_pose_ext_with_kind(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
    zombified: bool,
) -> PartPose {
    let limb = p.limb_swing * LIMB_SWING;
    let amount = p.limb_swing_amount;
    let age = state.age_in_ticks;
    let yaw = clamp_head_yaw(p.head_yaw).to_radians();
    let pitch = p.head_pitch.to_radians();
    let head = [pitch, yaw, 0.0];
    let main_right = state.main_arm_right;

    // `setupAttackAnimation` surchargé : `swingWeaponDown` pour un Piglin en
    // `ATTACKING_WITH_MELEE_WEAPON` avec `attackTime > 0`.
    let swing_override = !zombified
        && state.piglin_arm_pose == PiglinArmPose::AttackingWithMeleeWeapon
        && state.attack_ticks > 0.0;
    let mut effective = *state;
    effective.right_arm_pose = crate::render::entity::animation::HumanoidArmPose::Empty;
    effective.left_arm_pose = crate::render::entity::animation::HumanoidArmPose::Empty;

    // `PlayerModel.setupAnim` : pantalons/manches/veste/chapeau copiés
    // (`copyFrom`) des parties de base.
    let target = match name {
        "right_sleeve" => "right_arm",
        "left_sleeve" => "left_arm",
        "right_pants" => "right_leg",
        "left_pants" => "left_leg",
        "jacket" => "body",
        "hat" => "head",
        other => other,
    };

    let mut pose = humanoid::part_pose_ext_opts(target, base, p, &effective, swing_override);

    // Oreilles (`setupAnim`).
    if target == "right_ear" || target == "left_ear" {
        let f1 = age * 0.1 + limb * 0.5;
        let f2 = 0.08 + amount * 0.4;
        let z = if target == "left_ear" {
            -(PI / 6.0) - (f1 * 1.2).cos() * f2
        } else {
            PI / 6.0 + f1.cos() * f2
        };
        pose.rotation = [0.0, 0.0, z];
        pose.offset = [0.0; 3];
    }

    if zombified {
        let attack = state.attack_ticks.clamp(0.0, 1.0);
        match target {
            "right_arm" => {
                pose.rotation =
                    humanoid::zombie_arm_pose(true, state.aggressive, attack, age);
            }
            "left_arm" => {
                pose.rotation =
                    humanoid::zombie_arm_pose(false, state.aggressive, attack, age);
            }
            _ => {}
        }
        return pose;
    }

    // `PiglinArmPose` (Piglin/PiglinBrute).
    match state.piglin_arm_pose {
        PiglinArmPose::AttackingWithMeleeWeapon => {
            if state.attack_ticks <= 0.0 {
                // `holdWeaponHigh` : arme levée dans la main principale.
                if main_right {
                    if target == "right_arm" {
                        pose.rotation[0] = -1.8;
                    }
                } else if target == "left_arm" {
                    pose.rotation[0] = -1.8;
                }
            }
        }
        PiglinArmPose::CrossbowHold | PiglinArmPose::CrossbowCharge => {
            if target == "right_arm" || target == "left_arm" {
                let mut r =
                    pose_from_humanoid_arm(base, p, &effective, true, swing_override);
                let mut l =
                    pose_from_humanoid_arm(base, p, &effective, false, swing_override);
                if state.piglin_arm_pose == PiglinArmPose::CrossbowHold {
                    humanoid::crossbow_hold(&mut r, &mut l, head, main_right);
                } else {
                    humanoid::crossbow_charge(
                        &mut r,
                        &mut l,
                        main_right,
                        state.use_item_ticks,
                        state.use_item_duration,
                    );
                }
                pose.rotation = if target == "right_arm" { r } else { l };
            }
        }
        PiglinArmPose::AdmiringItem => match target {
            "head" => pose.rotation = [0.5, 0.0, 0.0],
            "left_arm" if main_right => {
                pose.rotation[0] = -0.9;
                pose.rotation[1] = 0.5;
            }
            "right_arm" if !main_right => {
                pose.rotation[0] = -0.9;
                pose.rotation[1] = -0.5;
            }
            _ => {}
        },
        PiglinArmPose::Dancing => {
            let f3 = age / 60.0;
            match target {
                "right_ear" => {
                    pose.rotation[2] =
                        PI / 6.0 + (PI / 180.0) * (f3 * 30.0).sin() * 10.0;
                }
                "left_ear" => {
                    pose.rotation[2] =
                        -(PI / 6.0) - (PI / 180.0) * (f3 * 30.0).cos() * 10.0;
                }
                "head" => {
                    pose.offset[0] = (f3 * 10.0).sin();
                    pose.offset[1] = (f3 * 40.0).sin() + 0.4;
                }
                "right_arm" => {
                    pose.rotation[2] =
                        (PI / 180.0) * (70.0 + (f3 * 40.0).cos() * 10.0);
                    pose.offset[1] = (f3 * 40.0).sin() * 0.5 - 0.5;
                }
                "left_arm" => {
                    let r = (PI / 180.0) * (70.0 + (f3 * 40.0).cos() * 10.0);
                    pose.rotation[2] = -r;
                    pose.offset[1] = (f3 * 40.0).sin() * 0.5 - 0.5;
                }
                "body" => {
                    pose.offset[1] = (f3 * 40.0).sin() * 0.35;
                }
                _ => {}
            }
        }
        PiglinArmPose::Default => {}
    }
    pose
}

fn pose_from_humanoid_arm(
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
    right: bool,
    swing_override: bool,
) -> [f32; 3] {
    let name = if right { "right_arm" } else { "left_arm" };
    humanoid::part_pose_ext_opts(name, base, p, state, swing_override).rotation
}

/// `setupAnim` : applique `part_rotation` aux parties d'un modèle cloné.
pub fn animate(model: &mut ModelPart, p: &AnimParams) {
    apply_pose(model, &|name, base| part_rotation(name, base, p));
}

/// Variante zombifiée (`animateZombieArms` neutre, attaque au repos).
pub fn animate_zombified(model: &mut ModelPart, p: &AnimParams) {
    apply_pose(model, &|name, base| {
        part_rotation_zombified(name, base, p, false, 0.0)
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 16 cubes : 4 de tête (crâne/groin/2 défenses), 2 oreilles, corps, 2 bras,
    /// 2 jambes, 2 manches, 2 pantalons, veste ; chapeau vide.
    #[test]
    fn boites_piglin_vanilla() {
        let m = build();
        let head = m.get("head").unwrap();
        assert_eq!(head.cubes.len(), 4);
        assert_eq!(head.cubes[0].tex_offs, [0, 0]);
        assert_eq!(head.cubes[0].min, [-5.0, -8.0, -4.0]);
        assert_eq!(head.cubes[0].max, [5.0, 0.0, 4.0]);
        assert_eq!(head.cubes[1].tex_offs, [31, 1]);
        assert_eq!(head.cubes[1].min, [-2.0, -4.0, -5.0]);
        assert_eq!(head.cubes[1].max, [2.0, 0.0, -4.0]);
        assert_eq!(head.cubes[2].tex_offs, [2, 4]);
        assert_eq!(head.cubes[2].min, [2.0, -2.0, -5.0]);
        assert_eq!(head.cubes[3].tex_offs, [2, 0]);
        assert_eq!(head.cubes[3].min, [-3.0, -2.0, -5.0]);
        let le = head.get("left_ear").unwrap();
        assert_eq!(le.origin, [4.5, -6.0, 0.0]);
        assert_eq!(le.cubes[0].tex_offs, [51, 6]);
        assert!((le.rotation[2] - (-(PI / 6.0f32)).to_degrees()).abs() < 1e-5);
        let re = head.get("right_ear").unwrap();
        assert_eq!(re.origin, [-4.5, -6.0, 0.0]);
        assert_eq!(re.cubes[0].tex_offs, [39, 6]);
        assert_eq!(re.cubes[0].min, [-1.0, 0.0, -2.0]);
        assert!((re.rotation[2] - (PI / 6.0f32).to_degrees()).abs() < 1e-5);
        assert!(m.get("hat").unwrap().cubes.is_empty());
        let body = m.get("body").unwrap();
        assert_eq!(body.cubes[0].tex_offs, [16, 16]);
        assert_eq!(body.cubes[0].max, [4.0, 12.0, 2.0]);
        assert_eq!(m.get("right_arm").unwrap().origin, [-5.0, 2.0, 0.0]);
        assert_eq!(m.get("right_arm").unwrap().cubes[0].tex_offs, [40, 16]);
        assert_eq!(m.get("left_arm").unwrap().origin, [5.0, 2.0, 0.0]);
        assert_eq!(m.get("left_arm").unwrap().cubes[0].tex_offs, [32, 48]);
        assert_eq!(m.get("right_leg").unwrap().cubes[0].tex_offs, [0, 16]);
        assert_eq!(m.get("left_leg").unwrap().cubes[0].tex_offs, [16, 48]);
        assert_eq!(m.get("right_leg").unwrap().origin, [-1.9, 12.0, 0.0]);
        // Couches externes : gonflées de 0.25 (CubeDeformation.extend(0.25F)).
        for (name, tex, origin) in [
            ("left_sleeve", [48, 48], [5.0, 2.0, 0.0]),
            ("right_sleeve", [40, 32], [-5.0, 2.0, 0.0]),
            ("left_pants", [0, 48], [1.9, 12.0, 0.0]),
            ("right_pants", [0, 32], [-1.9, 12.0, 0.0]),
        ] {
            let part = m.get(name).unwrap();
            assert_eq!(part.cubes[0].tex_offs, tex);
            assert_eq!(part.cubes[0].inflate, 0.25, "{}", name);
            assert_eq!(part.origin, origin, "{}", name);
        }
        let jacket = m.get("jacket").unwrap();
        assert_eq!(jacket.cubes[0].tex_offs, [16, 32]);
        assert_eq!(jacket.cubes[0].inflate, 0.25);
        // Total récursif : 16 cubes (4 tête + 2 oreilles + corps + 2 bras +
        // 2 jambes + 2 manches + 2 pantalons + veste).
        fn count(part: &ModelPart) -> usize {
            part.cubes.len() + part.children.iter().map(|(_, c)| count(c)).sum::<usize>()
        }
        assert_eq!(count(&m), 16);
    }

    /// Taille canonique du layer.
    #[test]
    fn texture_piglin() {
        assert_eq!(tex_size(), [64, 64]);
    }

    /// `ZombifiedPiglin` : bras tendus de zombie (`animateZombieArms`), étau
    /// neutre `-π/2.25`, et pincement des jambes Vanilla en radians (0.005).
    #[test]
    fn zombified_piglin_bras_tendus_et_jambes_non_ecartees() {
        let idle = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        let ra = part_rotation_zombified("right_arm", [0.0; 3], &idle, false, 0.0);
        let la = part_rotation_zombified("left_arm", [0.0; 3], &idle, false, 0.0);
        assert!((ra[0] + PI / 2.25).abs() < 1e-5, "bras droit x = {}", ra[0]);
        assert!((la[0] + PI / 2.25).abs() < 1e-5, "bras gauche x = {}", la[0]);
        assert!((ra[1] + 0.1).abs() < 1e-5);
        assert!((la[1] - 0.1).abs() < 1e-5);
        assert!((ra[2] - 0.1).abs() < 1e-5);
        assert!((la[2] + 0.1).abs() < 1e-5);
        // Manches = copie des bras (`copyFrom`).
        assert_eq!(
            part_rotation_zombified("right_sleeve", [0.0; 3], &idle, false, 0.0),
            ra
        );
        assert_eq!(
            part_rotation_zombified("left_sleeve", [0.0; 3], &idle, false, 0.0),
            la
        );
        // Colère : `isAggressive = true` → -π/1.5.
        let aggro = part_rotation_zombified("right_arm", [0.0; 3], &idle, true, 0.0);
        assert!((aggro[0] + PI / 1.5).abs() < 1e-5);
        // Jambes au repos : pincement 0.005 rad (≈ 0.29°), pas 16°.
        let rl = part_rotation("right_leg", [0.0; 3], &idle);
        assert_eq!(rl[1], 0.005);
        assert_eq!(rl[2], 0.005);
        assert!(rl[1].abs() < 0.01, "jambe droite écartée : {}", rl[1]);
    }

    /// Marche humanoïde + oreilles : amplitudes et copie pantalons/manches/veste.
    #[test]
    fn animation_piglin_marche_et_oreilles() {
        let p = AnimParams {
            limb_swing: 0.5,
            limb_swing_amount: 1.0,
            head_yaw: 200.0,
            head_pitch: -10.0,
        };
        // `limbSwing × 0.6662 = π` : cos(π + π) = 1 (bras droit), cos(π) = −1 (bras gauche).
        let ra = part_rotation("right_arm", [0.0; 3], &p);
        let la = part_rotation("left_arm", [0.0; 3], &p);
        assert!((ra[0] - 1.0).abs() < 1e-5, "bras droit = {}", ra[0]);
        assert!((la[0] - (-1.0)).abs() < 1e-5, "bras gauche = {}", la[0]);
        // Jambes opposées, pincées de 0.005 rad (y/z).
        let rl = part_rotation("right_leg", [0.0; 3], &p);
        let ll = part_rotation("left_leg", [0.0; 3], &p);
        assert!((rl[0] - (-LEG_SWING)).abs() < 1e-5);
        assert!((ll[0] - LEG_SWING).abs() < 1e-5);
        assert_eq!(rl[1], LEG_YAW_RAD);
        assert_eq!(ll[1], -LEG_YAW_RAD);
        // Tête/chapeau : même pose (copyFrom).
        let head = part_rotation("head", [0.0; 3], &p);
        assert_eq!(part_rotation("hat", [0.0; 3], &p), head);
        assert!((head[0] - (-10.0f32).to_radians()).abs() < 1e-6);
        assert!((head[1] - p.head_yaw.to_radians()).abs() < 1e-6);
        // Couches externes : copie exacte (copyFrom).
        assert_eq!(part_rotation("left_sleeve", [0.0; 3], &p), la);
        assert_eq!(part_rotation("right_sleeve", [0.0; 3], &p), ra);
        assert_eq!(part_rotation("left_pants", [0.0; 3], &p), ll);
        assert_eq!(part_rotation("right_pants", [0.0; 3], &p), rl);
        assert_eq!(part_rotation("jacket", [0.0; 3], &p), [0.0; 3]);
        // Oreilles : bornes Vanilla `|zRot ∓ π/6| ≤ 0.08 + amount × 0.4`.
        for amount in [0.0, 0.5, 1.0] {
            let p = AnimParams {
                limb_swing_amount: amount,
                ..p
            };
            let le = part_rotation("left_ear", [0.0; 3], &p);
            let re = part_rotation("right_ear", [0.0; 3], &p);
            let bound = 0.08 + amount * 0.4 + 1e-5;
            assert!(
                (le[2] + PI / 6.0).abs() <= bound,
                "oreille gauche = {}",
                le[2]
            );
            assert!(
                (re[2] - PI / 6.0).abs() <= bound,
                "oreille droite = {}",
                re[2]
            );
        }
    }
}
