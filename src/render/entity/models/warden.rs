// render/entity/models/warden.rs - Famille `WardenModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.WardenModel.createBodyLayer`
// (`LayerDefinitions.WARDEN`, `LayerDefinition.create(mesh, 128, 128)`) :
//
//   bone         pivot (0, 24, 0) — squelette sans cube
//   body         texOffs(0, 0)   box(-9, -13, -4, 18, 21, 11)  pivot (0, −21, 0)
//   right_ribcage texOffs(90, 11) box(-2, -11, -0.1, 9, 21, 0) pivot (−7, −2, −4)
//   left_ribcage  texOffs(90, 11) mirroir box(-7, -11, -0.1, 9, 21, 0) pivot (7, −2, −4)
//   head         texOffs(0, 32)  box(-8, -16, -5, 16, 16, 10)  pivot (0, −13, 0)
//   right_tendril texOffs(52, 32) box(-16, -13, 0, 16, 16, 0)  pivot (−8, −12, 0)
//   left_tendril  texOffs(58, 0)  box(0, -13, 0, 16, 16, 0)    pivot (8, −12, 0)
//   right_arm    texOffs(44, 50) box(-4, 0, -4, 8, 28, 8)      pivot (−13, −13, 1)
//   left_arm     texOffs(0, 58)  box(-4, 0, -4, 8, 28, 8)      pivot (13, −13, 1)
//   right_leg    texOffs(76, 48) box(-3.1, 0, -3, 6, 13, 6)    pivot (−5.9, −13, 0)
//   left_leg     texOffs(76, 76) box(-2.9, 0, -3, 6, 13, 6)    pivot (5.9, −13, 0)
//
// `setupAnim` : regard (`head.xRot = pitch`, `yRot = yaw`) puis marche
// (`animateWalk`, `limbSwing × 0.8662`), respiration (`animateIdlePose`),
// tentacules (`animateTendrils`) et animations keyframées (`WARDEN_*`).
//
// `part_rotation` reste le chemin historique marche/regard (utilisé par
// `entity_vertices`) ; le rendu étendu passe par `part_pose_ext`, qui ajoute
// l'âge, les tentacules, les positions et les keyframes via le lecteur
// `animation::sample_bone` (`KeyframeAnimations.animate`).
//
// Animations d'état (`WardenAnimation`, 1.20.1) : `WARDEN_DIG` 5.0 s (100 t),
// `WARDEN_ROAR` 4.2 s (84 t), `WARDEN_SNIFF` 4.16 s (83.2 t), `WARDEN_ATTACK`
// 0.3333 s (6.67 t), `WARDEN_SONIC_BOOM` 3.0 s (60 t), `WARDEN_EMERGE` 6.68 s
// (133.6 t). Les timestamps sont ceux du Java (secondes) et l'avancement vient
// de `WardenState` (`pose_ticks`, `attack_animation`).
use super::{apply_pose, clamp_head_yaw, AnimParams};
use crate::render::entity::animation::{
    sample_bone, AnimationChannel, AnimationDef, ChannelTarget, EntityAnimationState, Interpolation,
    Keyframe, WardenRenderPose,
};
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// Conversion phase projet 0..1 → `limbSwing` Vanilla (`limbSwing × 0.6662`).
const LIMB_SWING: f32 = TAU / 0.6662;

/// `WardenModel.createBodyLayer()`.
pub fn build() -> ModelPart {
    ModelPart::new([0.0, 0.0, 0.0]).child(
        "bone",
        ModelPart::new([0.0, 24.0, 0.0])
            .child(
                "body",
                ModelPart::new([0.0, -21.0, 0.0])
                    .add_box([0, 0], [-9.0, -13.0, -4.0], [18.0, 21.0, 11.0])
                    .child(
                        "right_ribcage",
                        ModelPart::new([-7.0, -2.0, -4.0]).add_box(
                            [90, 11],
                            [-2.0, -11.0, -0.1],
                            [9.0, 21.0, 0.0],
                        ),
                    )
                    .child(
                        "left_ribcage",
                        ModelPart::new([7.0, -2.0, -4.0]).add_box_mirrored(
                            [90, 11],
                            [-7.0, -11.0, -0.1],
                            [9.0, 21.0, 0.0],
                        ),
                    )
                    .child(
                        "head",
                        ModelPart::new([0.0, -13.0, 0.0])
                            .add_box([0, 32], [-8.0, -16.0, -5.0], [16.0, 16.0, 10.0])
                            .child(
                                "right_tendril",
                                ModelPart::new([-8.0, -12.0, 0.0]).add_box(
                                    [52, 32],
                                    [-16.0, -13.0, 0.0],
                                    [16.0, 16.0, 0.0],
                                ),
                            )
                            .child(
                                "left_tendril",
                                ModelPart::new([8.0, -12.0, 0.0]).add_box(
                                    [58, 0],
                                    [0.0, -13.0, 0.0],
                                    [16.0, 16.0, 0.0],
                                ),
                            ),
                    )
                    .child(
                        "right_arm",
                        ModelPart::new([-13.0, -13.0, 1.0]).add_box(
                            [44, 50],
                            [-4.0, 0.0, -4.0],
                            [8.0, 28.0, 8.0],
                        ),
                    )
                    .child(
                        "left_arm",
                        ModelPart::new([13.0, -13.0, 1.0]).add_box(
                            [0, 58],
                            [-4.0, 0.0, -4.0],
                            [8.0, 28.0, 8.0],
                        ),
                    ),
            )
            .child(
                "right_leg",
                ModelPart::new([-5.9, -13.0, 0.0]).add_box(
                    [76, 48],
                    [-3.1, 0.0, -3.0],
                    [6.0, 13.0, 6.0],
                ),
            )
            .child(
                "left_leg",
                ModelPart::new([5.9, -13.0, 0.0]).add_box(
                    [76, 76],
                    [-2.9, 0.0, -3.0],
                    [6.0, 13.0, 6.0],
                ),
            ),
    )
}

/// `LayerDefinition.create(mesh, 128, 128)`.
pub fn tex_size() -> [u32; 2] {
    [128, 128]
}

/// Rotation d'une partie (chemin historique `WardenModel.setupAnim` :
/// `animateHeadLookTarget` puis `animateWalk`). La respiration, les tentacules
/// et les animations clés dépendent de l'âge et de l'état de l'entité : ils
/// sont portés par [`part_pose_ext`].
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    let limb = p.limb_swing * LIMB_SWING; // `limbSwing` Vanilla
                                          // `animateWalk` : `f = min(0.5, 3 × limbSwingAmount)` ; `f4 = min(0.35, f)`.
    let f = (3.0 * p.limb_swing_amount).min(0.5);
    let f4 = f.min(0.35);
    let f1 = limb * 0.8662; // `limbSwing × 0.8662`
    let f2 = f1.cos();
    let f3 = f1.sin();
    let yaw = clamp_head_yaw(p.head_yaw).to_radians();
    let pitch = p.head_pitch.to_radians();

    match name {
        // `head.xRot = pitch` (regard) puis `+= 1.2 cos(f1 + π/2) f4` (marche) ;
        // `head.zRot += 0.3 f3 f` ; `head.yRot = yaw`.
        "head" => [pitch + 1.2 * (f1 + FRAC_PI_2).cos() * f4, yaw, 0.3 * f3 * f],
        // `body.zRot = 0.1 f3 f` ; `body.xRot = f2 f4` (affectations de marche).
        "body" => [f2 * f4, 0.0, 0.1 * f3 * f],
        // `leftLeg.xRot = f2 f` ; `rightLeg.xRot = cos(f1 + π) f`.
        "left_leg" => [f2 * f, 0.0, 0.0],
        "right_leg" => [(f1 + PI).cos() * f, 0.0, 0.0],
        // `leftArm.xRot = −0.8 f2 f` ; `rightArm.xRot = −0.8 f3 f` (zRot remis à 0).
        "left_arm" => [-(0.8 * f2 * f), 0.0, 0.0],
        "right_arm" => [-(0.8 * f3 * f), 0.0, 0.0],
        _ => base,
    }
}

/// Applique les canaux keyframés d'une animation à la pose d'un os.
fn apply_animation(animation: &AnimationDef, seconds: f32, name: &str, pose: &mut PartPose) {
    let offset = sample_bone(animation, name, seconds);
    for i in 0..3 {
        pose.rotation[i] += offset.rotation[i];
        pose.offset[i] += offset.position[i];
    }
}

/// `WardenModel.setupAnim` complet : regard, marche, respiration
/// (`animateIdlePose`), tentacules (`animateTendrils`) puis animations
/// keyframées `WARDEN_*` (`HierarchicalModel.animate` +
/// `KeyframeAnimations.animate`).
///
/// Ordre Vanilla : `resetPose` → `animateHeadLookTarget` → `animateWalk` →
/// `animateIdlePose` → `animateTendrils` → `WARDEN_ATTACK` →
/// `WARDEN_SONIC_BOOM` → `WARDEN_DIG` → `WARDEN_ROAR` → `WARDEN_SNIFF`.
/// `WARDEN_EMERGE` est portée comme les autres poses (`HierarchicalModel.animate`).
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let mut rotation = part_rotation(name, base, p);

    // `animateIdlePose(ageInTicks)` : `f = age × 0.1`.
    let idle = state.age_in_ticks * 0.1;
    let (idle_sin, idle_cos) = idle.sin_cos();
    // `animateTendrils(ageInTicks, partialTick)` : `f = getTendrilAnimation ×
    // cos(age × 2.25) × π × 0.1`, assigné (pas ajouté) aux deux tentacules.
    let tendril = state.warden_tendril_animation
        * (state.age_in_ticks * 2.25).cos()
        * PI
        * 0.1;
    match name {
        "head" => {
            rotation[0] += 0.06 * idle_sin;
            rotation[2] += 0.06 * idle_cos;
        }
        "body" => {
            rotation[0] += 0.025 * idle_cos;
            rotation[2] += 0.025 * idle_sin;
        }
        "left_tendril" => rotation[0] = tendril,
        "right_tendril" => rotation[0] = -tendril,
        _ => {}
    }

    let mut pose = PartPose::rotation_only(rotation);

    // `WARDEN_ATTACK` : état démarré par l'événement 4 (`doHurtTarget`) ; il
    // n'est jamais arrêté et reste sur sa dernière keyframe (pose neutre).
    apply_animation(
        &WARDEN_ATTACK,
        state.warden_attack_ticks / 20.0,
        name,
        &mut pose,
    );

    // Animation de la pose courante (`AnimationState` démarré au changement de
    // pose, `accumulatedTime` en ms → secondes).
    let active = match state.warden_pose {
        WardenRenderPose::Standing => None,
        // `WARDEN_EMERGE` : même lecture keyframée que les autres poses.
        WardenRenderPose::Emerging => Some(&WARDEN_EMERGE),
        WardenRenderPose::Digging => Some(&WARDEN_DIG),
        WardenRenderPose::Roaring => Some(&WARDEN_ROAR),
        WardenRenderPose::Sniffing => Some(&WARDEN_SNIFF),
        WardenRenderPose::SonicBoom => Some(&WARDEN_SONIC_BOOM),
    };
    if let Some(animation) = active {
        apply_animation(
            animation,
            state.warden_pose_ticks / 20.0,
            name,
            &mut pose,
        );
    }
    pose
}

/// `setupAnim` : applique `part_rotation` aux parties d'un modèle cloné.
pub fn animate(model: &mut ModelPart, p: &AnimParams) {
    apply_pose(model, &|name, base| part_rotation(name, base, p));
}

// ── `WardenAnimation` (1.20.1) ────────────────────────────────────────────
//
// MCP: `net.minecraft.client.animation.definitions.WardenAnimation`. Keyframes
// recopiés à l'identique (timestamps en secondes, valeurs `degreeVec`/`posVec`
// brutes, interpolation de chaque keyframe). `WARDEN_ROAR` contient les canaux
// `right_ear`/`left_ear`, absents de `WardenModel.createBodyLayer` : le lecteur
// les ignore comme `getAnyDescendantWithName` (aucun descendant trouvé).
// `WARDEN_EMERGE` (6.68 s) est recopiée telle quelle depuis
// `WardenAnimation.java` (16 canaux).

pub static WARDEN_EMERGE: AnimationDef = AnimationDef {
    length: 6.68,
    channels: &[
        AnimationChannel {
            bone: "body",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.52, value: [0.0, 0.0, -22.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.2, value: [0.0, 0.0, -7.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.68, value: [0.0, 0.0, 10.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.8, value: [0.0, 0.0, 10.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.28, value: [0.0, 0.0, 10.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.88, value: [0.0, 0.0, 10.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.76, value: [25.0, 0.0, -7.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.92, value: [35.0, 0.0, -7.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.08, value: [25.0, 0.0, -7.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.44, value: [47.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.56, value: [47.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.68, value: [47.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 5.0, value: [70.0, 0.0, 2.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 5.8, value: [70.0, 0.0, 2.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 6.64, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "body",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, -63.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.52, value: [0.0, -56.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.2, value: [0.0, -32.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.68, value: [0.0, -32.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.8, value: [0.0, -32.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.28, value: [0.0, -32.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.88, value: [0.0, -32.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.16, value: [0.0, -27.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.76, value: [0.0, -14.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.92, value: [0.0, -11.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.08, value: [0.0, -14.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.44, value: [0.0, -6.0, -3.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.56, value: [0.0, -4.0, -3.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.68, value: [0.0, -6.0, -3.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 5.0, value: [0.0, -3.0, -4.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 5.8, value: [0.0, -3.0, -4.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 6.64, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "head",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.52, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.92, value: [0.74, 0.0, -40.38], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.16, value: [-67.5, 0.0, -2.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.24, value: [-67.5, 0.0, -2.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.32, value: [-47.5, 0.0, -2.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.4, value: [-67.5, 0.0, -2.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.68, value: [-67.5, 0.0, 15.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.76, value: [-67.5, 0.0, -5.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.84, value: [-52.5, 0.0, -5.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.92, value: [-67.5, 0.0, -5.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.64, value: [-17.5, 0.0, -10.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.76, value: [70.0, 0.0, 12.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.04, value: [70.0, 0.0, 12.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.12, value: [80.0, 0.0, 12.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.24, value: [70.0, 0.0, 12.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 5.0, value: [77.5, 0.0, -2.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 6.64, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "head",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.52, value: [-8.0, -11.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.92, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.24, value: [0.0, 0.47, -0.95], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.32, value: [0.0, 0.47, -0.95], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.4, value: [0.0, 0.47, -0.95], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.68, value: [0.0, 1.0, -2.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.76, value: [0.0, 1.0, -2.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.84, value: [0.0, 1.0, -2.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.92, value: [0.0, 1.0, -2.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.64, value: [0.0, -2.0, -2.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.76, value: [0.0, -4.0, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.04, value: [0.0, -1.0, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.12, value: [0.0, -1.0, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.24, value: [0.0, -1.0, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 5.0, value: [0.0, -1.0, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 6.64, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_ear",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.52, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.28, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.88, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.36, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.56, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 5.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 5.8, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 6.64, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_ear",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.52, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.28, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.88, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.36, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.56, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 5.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 5.8, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 6.64, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_ear",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.52, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.28, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.88, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.36, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.56, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 5.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 5.8, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 6.64, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_ear",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.52, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.28, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.88, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.36, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.56, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 5.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 5.8, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 6.64, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_arm",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.52, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.2, value: [-152.5, 2.5, 7.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.68, value: [-180.0, 12.5, -10.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.8, value: [-90.0, 12.5, -10.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.28, value: [-90.0, 12.5, -10.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.88, value: [-90.0, 12.5, -10.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.08, value: [-95.0, 12.5, -10.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.24, value: [-83.93, 3.93, 5.71], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.36, value: [-80.0, 7.5, 17.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.76, value: [-67.5, 2.5, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.08, value: [-67.5, 2.5, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.44, value: [-55.0, 2.5, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.56, value: [-60.0, 2.5, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.68, value: [-55.0, 2.5, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 5.0, value: [-67.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 5.56, value: [-50.45, 0.0, 2.69], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 6.08, value: [-62.72, 0.0, 4.3], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 6.64, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_arm",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.52, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.2, value: [0.0, -21.0, 9.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.68, value: [2.0, -2.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.8, value: [2.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.28, value: [2.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.88, value: [2.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.08, value: [2.0, -2.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.24, value: [2.0, 2.71, 3.86], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.36, value: [2.0, 1.0, 5.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.76, value: [2.0, 3.0, 3.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.08, value: [2.0, 3.0, 3.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.44, value: [2.67, 4.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.56, value: [2.67, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.68, value: [2.67, 4.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 5.0, value: [0.67, 3.0, 4.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 6.64, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_arm",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.12, value: [-167.5, -17.5, -7.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.6, value: [-167.5, -17.5, -7.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.88, value: [-175.0, -17.5, 15.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.16, value: [-190.0, -17.5, 5.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.28, value: [-90.0, -5.0, 5.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.68, value: [-90.0, -17.5, -12.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.8, value: [-90.0, -17.5, -12.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.28, value: [-90.0, -17.5, -12.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.88, value: [-90.0, -17.5, -12.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.04, value: [-81.29, -10.64, -14.21], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.16, value: [-83.5, -5.5, -15.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.76, value: [-62.5, -7.5, 5.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.92, value: [-58.75, -3.75, 5.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.08, value: [-55.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.44, value: [-52.5, 0.0, 5.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.56, value: [-50.0, 0.0, 5.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.68, value: [-52.5, 0.0, 5.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 5.0, value: [-72.5, -2.5, 5.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 5.56, value: [-57.5, -4.54, 2.99], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 6.08, value: [-70.99, -5.77, 1.78], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 6.64, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_arm",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.12, value: [0.0, -8.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.6, value: [0.0, -8.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.88, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.2, value: [-2.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.68, value: [-4.0, 3.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.8, value: [-4.0, 3.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.28, value: [-4.0, 3.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.88, value: [-4.0, 3.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.04, value: [-3.23, 5.7, 4.97], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.16, value: [-1.49, 2.22, 5.25], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.76, value: [-1.14, 1.71, 1.86], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.92, value: [-1.14, 1.21, 3.86], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.08, value: [-1.14, 2.71, 4.86], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.44, value: [-1.0, 1.0, 3.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.56, value: [0.0, 1.0, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.68, value: [0.0, 1.0, 3.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 5.0, value: [-2.0, 0.0, 4.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 6.64, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.52, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.28, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.88, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.36, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.32, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.48, value: [55.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.6, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 5.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 5.8, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 6.64, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, -63.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.52, value: [0.0, -56.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.2, value: [0.0, -32.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.68, value: [0.0, -32.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.8, value: [0.0, -32.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.28, value: [0.0, -32.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.88, value: [0.0, -32.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.36, value: [0.0, -22.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.76, value: [0.0, -12.28, 2.48], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.92, value: [0.0, -9.28, 2.48], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.08, value: [0.0, -12.28, 2.48], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.32, value: [0.0, -4.14, 4.14], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.48, value: [0.0, -0.57, -8.43], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.6, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 5.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 5.8, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 6.64, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.52, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.28, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.88, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.36, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.84, value: [20.0, 0.0, -17.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.68, value: [20.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.84, value: [10.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 5.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 5.8, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 6.64, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, -63.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.52, value: [0.0, -56.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.2, value: [0.0, -32.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.68, value: [0.0, -32.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.8, value: [0.0, -32.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.28, value: [0.0, -32.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.88, value: [0.0, -32.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.36, value: [0.0, -22.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.84, value: [-4.0, 2.0, -7.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.0, value: [-4.0, 0.0, -5.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.68, value: [-4.0, 0.0, -9.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.84, value: [-2.0, 2.0, -3.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 5.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 5.8, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 6.64, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
    ],
};

pub static WARDEN_DIG: AnimationDef = AnimationDef {
    length: 5.0,
    channels: &[
        AnimationChannel {
            bone: "body",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.25, value: [4.13441, 0.94736, 1.2694], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.5, value: [50.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.7083, value: [54.45407, -13.53935, -18.14183], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.0417, value: [59.46442, -10.8885, 35.7954], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.3333, value: [82.28261, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.625, value: [53.23606, 10.04715, -29.72932], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.2083, value: [-17.71739, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.5417, value: [112.28261, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.6667, value: [116.06889, 5.11581, -24.50117], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.8333, value: [121.56244, -4.17248, 19.57737], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.0417, value: [138.5689, 5.11581, -24.50117], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.25, value: [144.06244, -4.17248, 19.57737], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.375, value: [147.28261, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.625, value: [147.28261, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.875, value: [134.36221, 8.81113, -8.90172], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.0417, value: [132.05966, -8.35927, 9.70506], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.25, value: [134.36221, 8.81113, -8.90172], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.5, value: [147.5, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "body",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.5, value: [0.0, -16.48454, -6.5784], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.7083, value: [0.0, -16.48454, -6.5784], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.0417, value: [0.0, -16.97, -7.11], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.625, value: [0.0, -13.97, -7.11], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.2083, value: [0.0, -11.48454, -0.5784], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.5417, value: [0.0, -16.48454, -6.5784], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.6667, value: [0.0, -20.27, -5.42], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.375, value: [0.0, -21.48454, -5.5784], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.0417, value: [0.0, -22.48454, -5.5784], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.5, value: [0.0, -40.0, -8.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "head",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.6667, value: [12.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.2083, value: [12.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.75, value: [45.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.375, value: [-22.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.5417, value: [67.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.375, value: [67.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "head",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.375, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_arm",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.5, value: [-101.8036, -21.29587, 30.61478], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.7083, value: [-101.8036, -21.29587, 30.61478], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.0, value: [48.7585, -17.61941, 9.9865], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.1667, value: [48.7585, -17.61941, 9.9865], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.4583, value: [-101.8036, -21.29587, 30.61478], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.75, value: [-89.04994, -4.19657, -1.47845], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.2083, value: [-158.30728, 3.7152, -1.52352], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.5417, value: [-89.04994, -4.19657, -1.47845], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.375, value: [-120.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_arm",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.7083, value: [2.22, 0.0, 0.86], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.0, value: [3.12, 0.0, 4.29], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.2083, value: [1.0, 0.0, 4.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.375, value: [0.0, 0.0, 4.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_arm",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.2917, value: [-63.89288, -0.52011, 2.09491], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.5, value: [-63.89288, -0.52011, 2.09491], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.7083, value: [-62.87857, 15.15061, 9.97445], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.9167, value: [-86.93642, 17.45026, 4.05284], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.1667, value: [-86.93642, 17.45026, 4.05284], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.4583, value: [-86.93642, 17.45026, 4.05284], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.6667, value: [63.0984, 8.83573, -8.71284], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.8333, value: [35.5984, 8.83573, -8.71284], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.2083, value: [-153.27473, -0.02953, 3.5235], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.5417, value: [-87.07754, -0.02625, 3.132], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.375, value: [-120.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_arm",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.5, value: [-0.28, 5.0, 10.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.7083, value: [-1.51, 4.35, 4.33], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.9167, value: [-0.6, 3.61, 4.63], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.1667, value: [-0.6, 3.61, 0.63], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.6667, value: [-2.85, -0.1, 3.33], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.2083, value: [-1.0, 0.0, 4.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.375, value: [0.0, 0.0, 4.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.5, value: [113.27, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.7083, value: [113.27, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.3333, value: [113.27, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.5833, value: [182.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.8333, value: [120.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.0833, value: [182.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.2917, value: [120.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.5, value: [90.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.5, value: [0.0, -13.98, -2.37], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.7083, value: [0.0, -13.98, -2.37], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.3333, value: [0.0, -13.98, -2.37], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.5833, value: [0.0, -7.0, -3.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.8333, value: [0.0, -9.0, -3.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.0833, value: [0.0, -16.71, -3.69], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.2917, value: [0.0, -28.0, -5.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.5, value: [114.98, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.7083, value: [114.98, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.3333, value: [114.98, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.5833, value: [90.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.8333, value: [172.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.0833, value: [90.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.2917, value: [197.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.5, value: [90.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.5, value: [0.0, -14.01, -2.35], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.7083, value: [0.0, -14.01, -2.35], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.3333, value: [0.0, -14.01, -2.35], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.5833, value: [0.0, -5.0, -4.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.8333, value: [0.0, -7.0, -4.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.0833, value: [0.0, -15.5, -3.76], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.2917, value: [0.0, -28.0, -5.0], interpolation: Interpolation::Linear },
            ],
        },
    ],
};

pub static WARDEN_ROAR: AnimationDef = AnimationDef {
    length: 4.2,
    channels: &[
        AnimationChannel {
            bone: "body",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.24, value: [-25.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.6, value: [32.5, 0.0, -7.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.84, value: [38.33, 0.0, 2.99], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.08, value: [40.97, 0.0, -4.3], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.36, value: [44.41, 0.0, 6.29], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.0, value: [47.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.2, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "body",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.24, value: [0.0, -1.0, 3.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.6, value: [0.0, -3.0, -6.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.0, value: [0.0, -3.0, -6.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.2, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "head",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.24, value: [-32.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.6, value: [-32.5, 0.0, -27.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.8, value: [-32.5, 0.0, 26.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.04, value: [-32.5, 0.0, -27.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.44, value: [-32.5, 0.0, 26.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.84, value: [-5.0, 0.0, -12.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.2, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "head",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.24, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.6, value: [0.0, -2.0, -6.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.2, value: [0.0, -2.0, -6.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.48, value: [0.0, -2.0, -6.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.2, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_ear",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.24, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.76, value: [0.0, 0.0, -10.85], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.08, value: [0.0, 0.0, 12.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.4, value: [0.0, 0.0, -10.85], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.72, value: [0.0, 0.0, 12.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.0, value: [0.0, 0.0, -10.85], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.2, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_ear",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.24, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.76, value: [0.0, 0.0, -15.85], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.08, value: [0.0, 0.0, 12.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.4, value: [0.0, 0.0, -15.85], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.72, value: [0.0, 0.0, 12.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.0, value: [0.0, 0.0, -15.85], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.2, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_arm",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.72, value: [-120.0, 0.0, -20.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.24, value: [-77.5, 3.75, 15.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.48, value: [67.5, -32.5, 20.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.48, value: [37.5, -32.5, 25.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.88, value: [27.6, -17.1, 32.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.2, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_arm",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.72, value: [3.0, -2.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.48, value: [4.0, -2.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.48, value: [4.0, -2.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.2, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_arm",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.72, value: [-125.0, 0.0, 20.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.24, value: [-76.25, -17.5, -7.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.48, value: [62.5, 42.5, -12.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.48, value: [37.5, 27.5, -27.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.88, value: [25.0, 18.4, -30.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.2, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_arm",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.72, value: [-3.0, -2.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.48, value: [-4.0, -2.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.48, value: [-4.0, -2.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.2, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
    ],
};

pub static WARDEN_SNIFF: AnimationDef = AnimationDef {
    length: 4.16,
    channels: &[
        AnimationChannel {
            bone: "body",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.56, value: [17.5, 32.5, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.96, value: [0.0, 32.5, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.2, value: [10.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.8, value: [10.0, -30.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.32, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "head",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.68, value: [0.0, 40.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.96, value: [-22.5, 40.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.24, value: [0.0, 20.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.52, value: [-35.0, 20.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.76, value: [0.0, 20.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.28, value: [0.0, -20.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.88, value: [0.0, -20.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.32, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_arm",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.96, value: [17.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.2, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.76, value: [-15.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.32, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_arm",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.96, value: [-15.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.2, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.76, value: [17.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.32, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
    ],
};

pub static WARDEN_ATTACK: AnimationDef = AnimationDef {
    length: 0.33333,
    channels: &[
        AnimationChannel {
            bone: "body",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.0417, value: [-22.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.2083, value: [22.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.3333, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "body",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.0417, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.2083, value: [0.0, -1.0, -2.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.3333, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "head",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.0417, value: [22.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.25, value: [-30.17493, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.3333, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "head",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.0417, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.25, value: [0.0, -2.0, -2.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.3333, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_arm",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.0417, value: [-120.36119, 40.78947, -20.94102], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.1667, value: [-90.0, -45.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.3333, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_arm",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.0417, value: [4.0, 0.0, 5.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.1667, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.3333, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_arm",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.0417, value: [-120.36119, -40.78947, 20.94102], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.1667, value: [-61.1632, 42.85882, 11.52421], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.3333, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_arm",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.0417, value: [-4.0, 0.0, 5.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.1667, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.3333, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
    ],
};

pub static WARDEN_SONIC_BOOM: AnimationDef = AnimationDef {
    length: 3.0,
    channels: &[
        AnimationChannel {
            bone: "body",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.0833, value: [47.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.625, value: [55.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.9167, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.0, value: [-32.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.4583, value: [-32.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.7083, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.875, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "body",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.0833, value: [0.0, -3.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.625, value: [0.0, -4.0, -1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.9167, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.7083, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.875, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_ribcage",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.5417, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.7917, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.875, value: [0.0, 125.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.5, value: [0.0, 125.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.6667, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_ribcage",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.5417, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.7917, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.875, value: [0.0, -125.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.5, value: [0.0, -125.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.6667, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "head",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.0, value: [67.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.75, value: [80.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.9167, value: [-45.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.5, value: [-45.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.7083, value: [-45.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.875, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "head",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.9167, value: [0.0, 0.0, -3.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.5, value: [0.0, 0.0, -3.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.7083, value: [0.0, 0.0, -3.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.875, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_arm",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.875, value: [-42.28659, -32.69813, -5.00825], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.1667, value: [-29.83757, -35.39626, -45.28089], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.3333, value: [-29.83757, -35.39626, -45.28089], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.6667, value: [-72.28659, -32.69813, -5.00825], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.8333, value: [35.26439, -30.0, 35.26439], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.9167, value: [73.75484, -13.0931, 19.20518], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.5, value: [73.75484, -13.0931, 19.20518], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.75, value: [58.20713, -21.1064, 28.7261], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_arm",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.8333, value: [3.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.75, value: [3.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_arm",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.875, value: [-33.80694, 32.31058, 6.87997], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.1667, value: [-17.87827, 34.62115, 49.02433], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.3333, value: [-17.87827, 34.62115, 49.02433], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.6667, value: [-51.30694, 32.31058, 6.87997], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.8333, value: [35.26439, 30.0, -35.26439], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.9167, value: [73.75484, 13.0931, -19.20518], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.5, value: [73.75484, 13.0931, -19.20518], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.75, value: [58.20713, 21.1064, -28.7261], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_arm",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.8333, value: [-3.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.75, value: [-3.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
    ],
};

#[cfg(test)]
mod tests {
    use super::*;

    /// 10 cubes : corps, 2 côtes, tête, 2 tentacules, 2 bras, 2 jambes.
    #[test]
    fn boites_warden_vanilla() {
        let m = build();
        let bone = m.get("bone").unwrap();
        assert_eq!(bone.origin, [0.0, 24.0, 0.0]);
        assert!(bone.cubes.is_empty());
        let body = bone.get("body").unwrap();
        assert_eq!(body.origin, [0.0, -21.0, 0.0]);
        assert_eq!(body.cubes[0].min, [-9.0, -13.0, -4.0]);
        assert_eq!(body.cubes[0].max, [9.0, 8.0, 7.0]);
        assert_eq!(body.cubes[0].tex_offs, [0, 0]);
        let rr = body.get("right_ribcage").unwrap();
        assert_eq!(rr.origin, [-7.0, -2.0, -4.0]);
        assert_eq!(rr.cubes[0].tex_offs, [90, 11]);
        assert_eq!(rr.cubes[0].min, [-2.0, -11.0, -0.1]);
        assert_eq!(rr.cubes[0].max, [7.0, 10.0, -0.1]);
        assert!(!rr.cubes[0].mirror);
        let lr = body.get("left_ribcage").unwrap();
        assert_eq!(lr.origin, [7.0, -2.0, -4.0]);
        assert!(lr.cubes[0].mirror, "côte gauche : CubeListBuilder.mirror()");
        assert_eq!(lr.cubes[0].min, [-7.0, -11.0, -0.1]);
        let head = body.get("head").unwrap();
        assert_eq!(head.origin, [0.0, -13.0, 0.0]);
        assert_eq!(head.cubes[0].min, [-8.0, -16.0, -5.0]);
        assert_eq!(head.cubes[0].max, [8.0, 0.0, 5.0]);
        let rt = head.get("right_tendril").unwrap();
        assert_eq!(rt.origin, [-8.0, -12.0, 0.0]);
        assert_eq!(rt.cubes[0].tex_offs, [52, 32]);
        assert_eq!(rt.cubes[0].max, [0.0, 3.0, 0.0]);
        let lt = head.get("left_tendril").unwrap();
        assert_eq!(lt.origin, [8.0, -12.0, 0.0]);
        assert_eq!(lt.cubes[0].tex_offs, [58, 0]);
        assert_eq!(lt.cubes[0].min, [0.0, -13.0, 0.0]);
        let ra = body.get("right_arm").unwrap();
        assert_eq!(ra.origin, [-13.0, -13.0, 1.0]);
        assert_eq!(ra.cubes[0].tex_offs, [44, 50]);
        assert_eq!(ra.cubes[0].max, [4.0, 28.0, 4.0]);
        let la = body.get("left_arm").unwrap();
        assert_eq!(la.origin, [13.0, -13.0, 1.0]);
        assert_eq!(la.cubes[0].tex_offs, [0, 58]);
        let rleg = bone.get("right_leg").unwrap();
        assert_eq!(rleg.origin, [-5.9, -13.0, 0.0]);
        assert_eq!(rleg.cubes[0].min, [-3.1, 0.0, -3.0]);
        assert_eq!(rleg.cubes[0].tex_offs, [76, 48]);
        let lleg = bone.get("left_leg").unwrap();
        assert_eq!(lleg.origin, [5.9, -13.0, 0.0]);
        assert_eq!(lleg.cubes[0].min, [-2.9, 0.0, -3.0]);
        assert_eq!(lleg.cubes[0].tex_offs, [76, 76]);
    }

    /// Taille canonique du layer.
    #[test]
    fn texture_warden() {
        assert_eq!(tex_size(), [128, 128]);
    }

    /// Marche : amplitudes Vanilla (`f = min(0.5, 3 × amount)`) et regard.
    #[test]
    fn animation_warden_marche() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 1.0,
            head_yaw: 200.0,
            head_pitch: -10.0,
        };
        // `limbSwing = 0` : f1 = 0 → f2 = 1, f3 = 0 ; f = 0.5, f4 = 0.35.
        let head = part_rotation("head", [0.0; 3], &p);
        assert!(
            (head[0] - (-10.0f32.to_radians())).abs() < 1e-6,
            "x = {}",
            head[0]
        );
        assert!((head[1] - p.head_yaw.to_radians()).abs() < 1e-6);
        assert_eq!(head[2], 0.0);
        let body = part_rotation("body", [0.0; 3], &p);
        assert!((body[0] - 0.35).abs() < 1e-5, "corps x = {}", body[0]);
        assert_eq!(body[2], 0.0);
        let ll = part_rotation("left_leg", [0.0; 3], &p);
        let rl = part_rotation("right_leg", [0.0; 3], &p);
        assert!((ll[0] - 0.5).abs() < 1e-5);
        assert!((rl[0] - (-0.5)).abs() < 1e-5);
        let la = part_rotation("left_arm", [0.0; 3], &p);
        let ra = part_rotation("right_arm", [0.0; 3], &p);
        assert!((la[0] - (-0.4)).abs() < 1e-5);
        assert!((ra[0] - 0.0).abs() < 1e-5, "bras droit : f3 = 0");
        // Bornes Vanilla : |xRot| ≤ 1.2 × 0.35 (tête), 1.0 × 0.35 (corps),
        // 0.5 (jambes), 0.8 × 0.5 (bras) sur tout le cycle.
        for step in 0..8 {
            let p = AnimParams {
                limb_swing: step as f32 / 8.0,
                ..p
            };
            let head = part_rotation("head", [0.0; 3], &p);
            assert!((head[0] + 10.0f32.to_radians()).abs() <= 1.2 * 0.35 + 1e-5);
            let body = part_rotation("body", [0.0; 3], &p);
            assert!(body[0].abs() <= 0.35 + 1e-5 && body[2].abs() <= 0.05 + 1e-5);
            let leg = part_rotation("left_leg", [0.0; 3], &p);
            assert!(leg[0].abs() <= 0.5 + 1e-5);
            let arm = part_rotation("left_arm", [0.0; 3], &p);
            assert!(arm[0].abs() <= 0.4 + 1e-5);
        }
        // Au repos (amount = 0) : aucune rotation ajoutée.
        let idle = AnimParams {
            limb_swing_amount: 0.0,
            ..p
        };
        for name in [
            "head",
            "body",
            "left_leg",
            "right_leg",
            "left_arm",
            "right_arm",
        ] {
            let r = part_rotation(name, [0.1, 0.2, 0.3], &idle);
            if name == "head" {
                assert!((r[0] - (-10.0f32.to_radians())).abs() < 1e-6);
            } else {
                assert!(r[0].abs() < 1e-6, "{} : {}", name, r[0]);
            }
        }
    }

    fn params() -> AnimParams {
        AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        }
    }

    fn state(pose: WardenRenderPose, ticks: f32) -> EntityAnimationState {
        EntityAnimationState {
            warden_pose: pose,
            warden_pose_ticks: ticks,
            ..EntityAnimationState::default()
        }
    }

    fn assert_deg(actual: [f32; 3], expected: [f32; 3], context: &str) {
        for i in 0..3 {
            assert!(
                (actual[i] - expected[i]).abs() < 1e-4,
                "{context} axe {i} : {} != {}",
                actual[i],
                expected[i]
            );
        }
    }

    /// Keyframes aux timestamps exacts (valeurs Java recopiées).
    #[test]
    fn keyframes_aux_timestamps_exacts() {
        // WARDEN_SNIFF : body à 0.56 s = (17.5°, 32.5°, 0°).
        assert_deg(
            sample_bone(&WARDEN_SNIFF, "body", 0.56).rotation,
            [17.5f32.to_radians(), 32.5f32.to_radians(), 0.0],
            "sniff body 0.56",
        );
        // WARDEN_ATTACK : body à 0.0417 s = −22.5°.
        assert_deg(
            sample_bone(&WARDEN_ATTACK, "body", 0.0417).rotation,
            [-22.5f32.to_radians(), 0.0, 0.0],
            "attack body 0.0417",
        );
        // WARDEN_SONIC_BOOM : côte droite à 1.875 s = 125° en Y.
        assert_deg(
            sample_bone(&WARDEN_SONIC_BOOM, "right_ribcage", 1.875).rotation,
            [0.0, 125.0f32.to_radians(), 0.0],
            "sonic right_ribcage 1.875",
        );
        // WARDEN_DIG : position `posVec(0, −16.48454, −6.5784)` à 0.5 s →
        // offset Y **positif** (posVec renverse Y).
        let dig = sample_bone(&WARDEN_DIG, "body", 0.5);
        assert!((dig.position[1] - 16.48454).abs() < 1e-4);
        assert!((dig.position[2] + 6.5784).abs() < 1e-4);
        // Avant la première keyframe et après la dernière : valeurs des bornes.
        assert_deg(
            sample_bone(&WARDEN_ROAR, "body", -1.0).rotation,
            [0.0; 3],
            "avant la première keyframe",
        );
        assert_deg(
            sample_bone(&WARDEN_ROAR, "body", 99.0).rotation,
            [0.0; 3],
            "après la dernière keyframe",
        );
    }

    /// Transitions : la pose choisit l'animation ; `Standing` n'ajoute rien.
    #[test]
    fn transitions_de_pose() {
        let p = params();
        let standing = part_pose_ext("body", [0.0; 3], &p, &state(WardenRenderPose::Standing, 10.0));
        assert_eq!(standing.offset, [0.0; 3], "aucune position hors pose");
        let digging = state(WardenRenderPose::Digging, 10.0); // 0.5 s
        let body = part_pose_ext("body", [0.0; 3], &p, &digging);
        // Rotation marche/repos (0) + idle age 0 (0.025) + keyframe 50°.
        assert!(
            (body.rotation[0] - (0.025 + 50.0f32.to_radians())).abs() < 1e-4,
            "corps x = {}",
            body.rotation[0]
        );
        assert!((body.offset[1] - 16.48454).abs() < 1e-4);
        assert!((body.offset[2] + 6.5784).abs() < 1e-4);
        // Les jambes de WARDEN_DIG sont animées (113.27° à 0.5 s).
        let leg = part_pose_ext(
            "right_leg",
            [0.0; 3],
            &p,
            &state(WardenRenderPose::Digging, 10.0),
        );
        assert!((leg.rotation[0] - 113.27f32.to_radians()).abs() < 1e-4);
        // Pose SonicBoom inactive tant que `Standing`.
        assert_eq!(
            part_pose_ext(
                "right_ribcage",
                [0.0; 3],
                &p,
                &state(WardenRenderPose::Standing, 37.5)
            )
            .rotation,
            [0.0; 3]
        );
    }

    /// Attaque : `WARDEN_ATTACK` indexée sur le temps écoulé depuis l'événement,
    /// puis dernière keyframe neutre (l'état Vanilla n'est jamais arrêté).
    #[test]
    fn attaque_keyframe_et_fin_neutre() {
        let p = params();
        let mut attack = EntityAnimationState {
            warden_attack_ticks: 0.0417 * 20.0,
            ..EntityAnimationState::default()
        };
        let body = part_pose_ext("body", [0.0; 3], &p, &attack);
        assert!(
            (body.rotation[0] - (0.025 - 22.5f32.to_radians())).abs() < 1e-4,
            "corps attaque x = {}",
            body.rotation[0]
        );
        // 18 ticks après l'événement : au-delà de 0.3333 s → pose neutre.
        attack.warden_attack_ticks = 18.0;
        let fin = part_pose_ext("body", [0.0; 3], &p, &attack);
        assert!((fin.rotation[0] - 0.025).abs() < 1e-6);
        assert_eq!(fin.offset, [0.0; 3]);
    }

    /// Tentacules : `getTendrilAnimation × cos(age × 2.25) × π × 0.1`, signe
    /// opposé gauche/droite (assignation, pas ajout).
    #[test]
    fn tentacules_animation() {
        let p = params();
        let mut s = EntityAnimationState {
            warden_tendril_animation: 1.0,
            age_in_ticks: 0.0,
            ..EntityAnimationState::default()
        };
        let expected = PI * 0.1;
        let left = part_pose_ext("left_tendril", [0.0; 3], &p, &s);
        let right = part_pose_ext("right_tendril", [0.0; 3], &p, &s);
        assert!((left.rotation[0] - expected).abs() < 1e-6);
        assert!((right.rotation[0] + expected).abs() < 1e-6);
        // À mi-course (`tendrilAnimation = 0`) : tentacules au repos.
        s.warden_tendril_animation = 0.0;
        assert_eq!(
            part_pose_ext("left_tendril", [0.0; 3], &p, &s).rotation,
            [0.0; 3]
        );
    }

    /// Non-régression marche/regard : la pose étendue conserve exactement les
    /// rotations de `part_rotation` (plus `animateIdlePose`), et `yRot` de tête
    /// reste le regard.
    #[test]
    fn marche_et_regard_non_regression() {
        let p = AnimParams {
            limb_swing: 0.3,
            limb_swing_amount: 0.8,
            head_yaw: 45.0,
            head_pitch: -10.0,
        };
        let s = EntityAnimationState {
            age_in_ticks: 10.0,
            ..EntityAnimationState::default()
        };
        let (idle_sin, idle_cos) = (10.0f32 * 0.1).sin_cos();
        for name in [
            "head",
            "body",
            "left_leg",
            "right_leg",
            "left_arm",
            "right_arm",
        ] {
            let base = part_rotation(name, [0.0; 3], &p);
            let posed = part_pose_ext(name, [0.0; 3], &p, &s).rotation;
            let (dx, dz) = match name {
                "head" => (0.06 * idle_sin, 0.06 * idle_cos),
                "body" => (0.025 * idle_cos, 0.025 * idle_sin),
                _ => (0.0, 0.0),
            };
            assert!((posed[0] - (base[0] + dx)).abs() < 1e-5, "{name} x");
            assert!((posed[1] - base[1]).abs() < 1e-5, "{name} y");
            assert!((posed[2] - (base[2] + dz)).abs() < 1e-5, "{name} z");
        }
        let head = part_pose_ext("head", [0.0; 3], &p, &s);
        assert!((head.rotation[1] - 45.0f32.to_radians()).abs() < 1e-6);
    }

    /// `WARDEN_EMERGE` (6.68 s) : keyframes Vanilla lues comme les autres poses
    /// (à 0.52 s : corps `zRot = −22.5°`, `posVec y = −56` → `offset.y = +56`).
    #[test]
    fn emergence_warden_keyframes() {
        let s = EntityAnimationState {
            warden_pose: WardenRenderPose::Emerging,
            warden_pose_ticks: 0.52 * 20.0,
            ..EntityAnimationState::default()
        };
        let body = part_pose_ext("body", [0.0; 3], &AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        }, &s);
        assert!((body.rotation[2] - (-22.5f32).to_radians()).abs() < 1e-4);
        assert!((body.offset[1] - 56.0).abs() < 1e-3, "offset = {:?}", body.offset);
        assert_eq!(WARDEN_EMERGE.length, 6.68);
        assert_eq!(WARDEN_EMERGE.channels.len(), 16);
    }

    /// Les canaux `right_ear`/`left_ear` de `WARDEN_ROAR` n'ont aucun os dans
    /// `createBodyLayer` : `getAnyDescendantWithName` ne trouve rien et le
    /// lecteur n'est donc jamais appelé pour eux au rendu.
    #[test]
    fn canaux_oreilles_ignores() {
        fn contient(part: &ModelPart, name: &str) -> bool {
            part.children
                .iter()
                .any(|(n, child)| n == name || contient(child, name))
        }
        let model = build();
        assert!(!contient(&model, "right_ear"));
        assert!(!contient(&model, "left_ear"));
        // Le canal existe bien dans les données mais aucun os ne le consomme.
        assert!(WARDEN_ROAR
            .channels
            .iter()
            .any(|c| c.bone == "right_ear"));
    }
}
