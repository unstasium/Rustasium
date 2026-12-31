// render/entity/models/wither_boss.rs - Famille `WitherBossModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.WitherBossModel.createBodyLayer(NONE)`
// (`LayerDefinitions.WITHER`, `LayerDefinition.create(mesh, 64, 64)`) :
//
//   shoulders   texOffs(0, 16) box(-10, 3.9, -0.5, 20, 3, 3)   pivot ZERO
//   ribcage     texOffs(0, 22)  box(0, 0, 0, 3, 10, 3)          pivot (−2, 6.9, −0.5), rot x=0.20420352
//               texOffs(24, 22) box(-4, 1.5, 0.5, 11, 2, 2)     (× 3 : côtes à y = 1.5, 4, 6.5)
//   tail        texOffs(12, 22) box(0, 0, 0, 3, 6, 3)           pivot (−2, 6.9+cos(0.20420352)×10,
//                                                                        −0.5+sin(0.20420352)×10),
//                                                               rot x=0.83252203
//   center_head texOffs(0, 0)   box(-4, -4, -4, 8, 8, 8)        pivot ZERO
//   right_head  texOffs(32, 0)  box(-4, -4, -4, 6, 6, 6)        pivot (−8, 4, 0)
//   left_head   texOffs(32, 0)  box(-4, -4, -4, 6, 6, 6)        pivot (10, 4, 0)
//
// `setupAnim` : la cage thoracique et la queue respirent selon l'âge
// (`f = cos(age × 0.1)` → `xRot = (0.065 + 0.05 f) π` et
// `(0.265 + 0.1 f) π`, position de la queue recalculée) ; la tête centrale
// suit `headYaw`/`headPitch`. Les têtes latérales sont réglées par
// `prepareMobModel` (`wither_head_yaw/pitch`). Porté par [`part_pose_ext`] via
// `EntityAnimationState::{age_in_ticks, wither_head_yaw, wither_head_pitch}`.
use super::{apply_pose, clamp_head_yaw, AnimParams};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::PI;

/// `Mth.cos` : `(float)Math.cos((double)value)`.
fn mth_cos(v: f32) -> f32 {
    (v as f64).cos() as f32
}

/// `Mth.sin` : `(float)Math.sin((double)value)`.
fn mth_sin(v: f32) -> f32 {
    (v as f64).sin() as f32
}

/// `WitherBossModel.createBodyLayer(CubeDeformation.NONE)`.
pub fn build() -> ModelPart {
    build_deformed(0.0)
}

/// `WitherBossModel.createBodyLayer(CubeDeformation(grow))` :
/// `LayerDefinitions.WITHER` (0.0) et `LayerDefinitions.WITHER_ARMOR`
/// (`INNER_ARMOR_DEFORMATION` = 0.5, couche `WitherArmorLayer`).
pub fn build_deformed(deform: f32) -> ModelPart {
    let grow = deform;
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "shoulders",
            ModelPart::new([0.0, 0.0, 0.0]).add_box_inflated(
                [0, 16],
                [-10.0, 3.9, -0.5],
                [20.0, 3.0, 3.0],
                grow,
            ),
        )
        .child(
            "ribcage",
            ModelPart::new([-2.0, 6.9, -0.5])
                .rotated([0.20420352f32.to_degrees(), 0.0, 0.0])
                .add_box_inflated([0, 22], [0.0, 0.0, 0.0], [3.0, 10.0, 3.0], grow)
                .add_box_inflated([24, 22], [-4.0, 1.5, 0.5], [11.0, 2.0, 2.0], grow)
                .add_box_inflated([24, 22], [-4.0, 4.0, 0.5], [11.0, 2.0, 2.0], grow)
                .add_box_inflated([24, 22], [-4.0, 6.5, 0.5], [11.0, 2.0, 2.0], grow),
        )
        .child(
            "tail",
            ModelPart::new([
                -2.0,
                6.9 + mth_cos(0.20420352) * 10.0,
                -0.5 + mth_sin(0.20420352) * 10.0,
            ])
            .rotated([0.83252203f32.to_degrees(), 0.0, 0.0])
            .add_box_inflated([12, 22], [0.0, 0.0, 0.0], [3.0, 6.0, 3.0], grow),
        )
        .child(
            "center_head",
            ModelPart::new([0.0, 0.0, 0.0]).add_box_inflated(
                [0, 0],
                [-4.0, -4.0, -4.0],
                [8.0, 8.0, 8.0],
                grow,
            ),
        )
        .child(
            "right_head",
            ModelPart::new([-8.0, 4.0, 0.0]).add_box_inflated(
                [32, 0],
                [-4.0, -4.0, -4.0],
                [6.0, 6.0, 6.0],
                grow,
            ),
        )
        .child(
            "left_head",
            ModelPart::new([10.0, 4.0, 0.0]).add_box_inflated(
                [32, 0],
                [-4.0, -4.0, -4.0],
                [6.0, 6.0, 6.0],
                grow,
            ),
        )
}

/// `LayerDefinition.create(mesh, 64, 64)`.
pub fn tex_size() -> [u32; 2] {
    [64, 64]
}

/// Rotation d'une partie (`WitherBossModel.setupAnim`) : la tête centrale suit
/// `headYaw`/`headPitch` ; cage et queue dépendent de l'âge → pose de repos.
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    match name {
        "center_head" => [
            p.head_pitch.to_radians(),
            clamp_head_yaw(p.head_yaw).to_radians(),
            0.0,
        ],
        _ => base,
    }
}

/// `WitherBossModel.prepareMobModel` + `setupAnim` complets.
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let mut pose = PartPose::rotation_only(part_rotation(name, base, p));
    let f = (state.age_in_ticks * 0.1).cos();
    match name {
        "ribcage" => {
            pose.rotation[0] = (0.065 + 0.05 * f) * PI;
        }
        "tail" => {
            let rib_rot = (0.065 + 0.05 * f) * PI;
            let base_off = 0.20420352f32;
            pose.offset = [
                0.0,
                (rib_rot.cos() - base_off.cos()) * 10.0,
                (rib_rot.sin() - base_off.sin()) * 10.0,
            ];
            pose.rotation[0] = (0.265 + 0.1 * f) * PI;
        }
        "right_head" => {
            pose.rotation = [
                state.wither_head_pitch[0].to_radians(),
                state.wither_head_yaw[0].to_radians(),
                0.0,
            ];
        }
        "left_head" => {
            pose.rotation = [
                state.wither_head_pitch[1].to_radians(),
                state.wither_head_yaw[1].to_radians(),
                0.0,
            ];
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

    /// 9 cubes : épaules, 4 de cage, queue, 3 têtes — pivots exacts.
    #[test]
    fn boites_wither_vanilla() {
        let m = build();
        assert_eq!(m.children.len(), 6);
        assert_eq!(m.get("shoulders").unwrap().cubes.len(), 1);
        assert_eq!(m.get("shoulders").unwrap().cubes[0].min, [-10.0, 3.9, -0.5]);
        assert_eq!(m.get("shoulders").unwrap().cubes[0].max, [10.0, 6.9, 2.5]);
        let ribcage = m.get("ribcage").unwrap();
        assert_eq!(ribcage.origin, [-2.0, 6.9, -0.5]);
        assert_eq!(ribcage.cubes.len(), 4);
        assert!((ribcage.rotation[0] - 0.20420352f32.to_degrees()).abs() < 1e-5);
        assert_eq!(ribcage.cubes[0].tex_offs, [0, 22]);
        assert_eq!(ribcage.cubes[1].min, [-4.0, 1.5, 0.5]);
        assert_eq!(ribcage.cubes[3].min, [-4.0, 6.5, 0.5]);
        let tail = m.get("tail").unwrap();
        assert!((tail.origin[0] - (-2.0)).abs() < 1e-5);
        assert!(
            (tail.origin[1] - 16.692228).abs() < 1e-4,
            "y = {}",
            tail.origin[1]
        );
        assert!(
            (tail.origin[2] - 1.5278729).abs() < 1e-4,
            "z = {}",
            tail.origin[2]
        );
        assert!((tail.rotation[0] - 0.83252203f32.to_degrees()).abs() < 1e-5);
        assert_eq!(tail.cubes[0].max, [3.0, 6.0, 3.0]);
        assert_eq!(m.get("center_head").unwrap().cubes.len(), 1);
        assert_eq!(m.get("center_head").unwrap().cubes[0].max, [4.0, 4.0, 4.0]);
        assert_eq!(m.get("right_head").unwrap().origin, [-8.0, 4.0, 0.0]);
        assert_eq!(m.get("left_head").unwrap().origin, [10.0, 4.0, 0.0]);
        assert_eq!(m.get("right_head").unwrap().cubes[0].tex_offs, [32, 0]);
    }

    /// Taille canonique du layer.
    #[test]
    fn texture_wither() {
        assert_eq!(tex_size(), [64, 64]);
    }

    /// Tête centrale (chemin historique) : lacet/tangage exacts ; cage/queue
    /// au repos. L'âge est couvert par `animation_wither_age_et_tetes`.
    #[test]
    fn animation_wither_tete_centrale() {
        let p = AnimParams {
            limb_swing: 0.3,
            limb_swing_amount: 0.8,
            head_yaw: 200.0,
            head_pitch: 12.0,
        };
        let head = part_rotation("center_head", [0.0; 3], &p);
        assert!((head[0] - 12.0f32.to_radians()).abs() < 1e-6);
        assert!((head[1] - p.head_yaw.to_radians()).abs() < 1e-6);
        // Cage : borne Vanilla de la respiration à l'âge 0 : (0.065 + 0.05 × 1) π
        // = 0.115 π ≈ 0.3613 rad ; au repos la pose PartPose (0.20420352 rad) reste
        // dans [0.015π, 0.115π].
        let rib = part_rotation("ribcage", [0.20420352f32.to_degrees(), 0.0, 0.0], &p);
        let rib_rad = rib[0].to_radians();
        assert!(rib_rad >= 0.015 * std::f32::consts::PI && rib_rad <= 0.115 * std::f32::consts::PI);
        // Queue : (0.265 + 0.1 × 1) π = 0.365 π max, pose PartPose 0.83252203 rad
        // (≈ 0.265 π) dans [0.165π, 0.365π].
        let tail = part_rotation("tail", [0.83252203f32.to_degrees(), 0.0, 0.0], &p);
        let tail_rad = tail[0].to_radians();
        assert!(
            tail_rad >= 0.165 * std::f32::consts::PI && tail_rad <= 0.365 * std::f32::consts::PI
        );
    }

    /// `setupAnim`/`prepareMobModel` étendus : respiration par âge, têtes
    /// latérales.
    #[test]
    fn animation_wither_age_et_tetes() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        // Âge 0 : f = 1 → ribcage = 0.115π, queue = 0.365π.
        let s = EntityAnimationState::default();
        let rib = part_pose_ext("ribcage", [0.20420352f32.to_degrees(), 0.0, 0.0], &p, &s);
        assert!((rib.rotation[0] - 0.115 * PI).abs() < 1e-5);
        let tail = part_pose_ext("tail", [0.83252203f32.to_degrees(), 0.0, 0.0], &p, &s);
        assert!((tail.rotation[0] - 0.365 * PI).abs() < 1e-5);
        let base_off = 0.20420352f32;
        assert!((tail.offset[1] - (rib.rotation[0].cos() - base_off.cos()) * 10.0).abs() < 1e-4);
        assert!((tail.offset[2] - (rib.rotation[0].sin() - base_off.sin()) * 10.0).abs() < 1e-4);
        assert_eq!(tail.offset[0], 0.0);

        // Âge π/0.1 tel que cos(age·0.1) = 0 : ribcage = 0.065π.
        let s = EntityAnimationState {
            age_in_ticks: std::f32::consts::FRAC_PI_2 / 0.1,
            ..EntityAnimationState::default()
        };
        let rib = part_pose_ext("ribcage", [0.0; 3], &p, &s);
        assert!((rib.rotation[0] - 0.065 * PI).abs() < 1e-4);
        let tail = part_pose_ext("tail", [0.0; 3], &p, &s);
        assert!((tail.rotation[0] - 0.265 * PI).abs() < 1e-4);

        // Têtes latérales : lacet/tangage de `prepareMobModel`.
        let s = EntityAnimationState {
            wither_head_yaw: [20.0, -30.0],
            wither_head_pitch: [5.0, -10.0],
            ..EntityAnimationState::default()
        };
        let rh = part_pose_ext("right_head", [0.0; 3], &p, &s);
        assert!((rh.rotation[0] - 5.0f32.to_radians()).abs() < 1e-5);
        assert!((rh.rotation[1] - 20.0f32.to_radians()).abs() < 1e-5);
        let lh = part_pose_ext("left_head", [0.0; 3], &p, &s);
        assert!((lh.rotation[0] + 10.0f32.to_radians()).abs() < 1e-5);
        assert!((lh.rotation[1] + 30.0f32.to_radians()).abs() < 1e-5);
    }
}
