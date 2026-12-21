// render/entity/models/villager.rs - Famille `VillagerModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.VillagerModel` — kinds `ModelKind::Villager`,
// `ModelKind::WanderingTrader`.
//
// `VillagerModel.createBodyModel()` (`LayerDefinition.create(mesh, 64, 64)`) :
//   head  texOffs(0, 0)  box(-4, -10, -4, 8, 10, 8)   pivot ZERO
//     hat   texOffs(32, 0)  box(-4, -10, -4, 8, 10, 8, gonflé 0.51) pivot ZERO
//       hat_rim texOffs(30, 47) box(-8, -8, -6, 16, 16, 1) pivot ZERO,
//               rotation (−π/2, 0, 0)
//     nose  texOffs(24, 0)  box(-1, -1, -6, 2, 4, 2)  pivot (0, −2, 0)
//   body  texOffs(16, 20) box(-4, 0, -3, 8, 12, 6)    pivot ZERO
//     jacket texOffs(0, 38) box(-4, 0, -3, 8, 20, 6, gonflé 0.5) pivot ZERO
//   arms  texOffs(44, 22) box(-8, -2, -2, 4, 8, 4)
//         texOffs(44, 22) box(4, -2, -2, 4, 8, 4) mirroir
//         texOffs(40, 38) box(-4, 2, -2, 8, 4, 4)    pivot (0, 3, −1),
//         rotation (−0.75, 0, 0)
//   right_leg texOffs(0, 22) box(-2, 0, -2, 4, 12, 4) pivot (−2, 12, 0)
//   left_leg  idem mirroir,                           pivot (2, 12, 0)
//   11 cubes.
//
// `VillagerModel.setupAnim` : tête (lacet/tangage), `head.zRot = 0.3·sin(0.45·
// age)` et `head.xRot = 0.4` si `AbstractVillager.getUnhappyCounter() > 0`
// (porté par [`part_pose_ext`] via `EntityAnimationState::
// villager_unhappy_counter`), sinon `head.zRot = 0` ; jambes
// `cos(limbSwing·0.6662) · 1.4 · amount · 0.5` (amplitude 0.7), `yRot = 0`.
// Le chapeau et le nez sont des **enfants** de la tête (suivent la hiérarchie,
// pas de copie explicite comme `HumanoidModel`).
// Le lacet de tête est lacet direct (convention du portage, cf.
// `models::clamp_head_yaw`).
use super::{apply_pose, clamp_head_yaw, swing, AnimParams};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::{PI, TAU};

/// Amplitude des jambes du villageois : `1.4F * 0.5F`.
pub const VILLAGER_LEG_SWING: f32 = 0.7;

/// `VillagerModel.createBodyModel()` (11 cubes).
pub fn build() -> ModelPart {
    // MCP: VillagerModel.createBodyModel
    let hat_rim = ModelPart::new([0.0, 0.0, 0.0])
        .rotated([(-PI / 2.0).to_degrees(), 0.0, 0.0])
        .add_box([30, 47], [-8.0, -8.0, -6.0], [16.0, 16.0, 1.0]);
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "head",
            ModelPart::new([0.0, 0.0, 0.0])
                .add_box([0, 0], [-4.0, -10.0, -4.0], [8.0, 10.0, 8.0])
                .child(
                    "hat",
                    ModelPart::new([0.0, 0.0, 0.0])
                        .add_box_inflated([32, 0], [-4.0, -10.0, -4.0], [8.0, 10.0, 8.0], 0.51)
                        .child("hat_rim", hat_rim),
                )
                .child(
                    "nose",
                    ModelPart::new([0.0, -2.0, 0.0]).add_box(
                        [24, 0],
                        [-1.0, -1.0, -6.0],
                        [2.0, 4.0, 2.0],
                    ),
                ),
        )
        .child(
            "body",
            ModelPart::new([0.0, 0.0, 0.0])
                .add_box([16, 20], [-4.0, 0.0, -3.0], [8.0, 12.0, 6.0])
                .child(
                    "jacket",
                    ModelPart::new([0.0, 0.0, 0.0]).add_box_inflated(
                        [0, 38],
                        [-4.0, 0.0, -3.0],
                        [8.0, 20.0, 6.0],
                        0.5,
                    ),
                ),
        )
        .child(
            "arms",
            ModelPart::new([0.0, 3.0, -1.0])
                .rotated([(-0.75f32).to_degrees(), 0.0, 0.0])
                .add_box([44, 22], [-8.0, -2.0, -2.0], [4.0, 8.0, 4.0])
                .add_box_mirrored([44, 22], [4.0, -2.0, -2.0], [4.0, 8.0, 4.0])
                .add_box([40, 38], [-4.0, 2.0, -2.0], [8.0, 4.0, 4.0]),
        )
        .child(
            "right_leg",
            ModelPart::new([-2.0, 12.0, 0.0]).add_box([0, 22], [-2.0, 0.0, -2.0], [4.0, 12.0, 4.0]),
        )
        .child(
            "left_leg",
            ModelPart::new([2.0, 12.0, 0.0]).add_box_mirrored(
                [0, 22],
                [-2.0, 0.0, -2.0],
                [4.0, 12.0, 4.0],
            ),
        )
}

/// `LayerDefinition.create(mesh, 64, 64)`.
pub fn tex_size() -> [u32; 2] {
    [64, 64]
}

/// Rotation d'une partie (`VillagerModel.setupAnim`), à partir de la rotation
/// initiale du modèle (`base`) — le chapeau/nez gardent leur pose statique
/// (enfants de la tête).
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    let phase = p.limb_swing * TAU;
    let amount = p.limb_swing_amount;
    let yaw = clamp_head_yaw(p.head_yaw).to_radians();
    let pitch = p.head_pitch.to_radians();

    match name {
        "head" => [pitch, yaw, 0.0],
        "right_leg" => [swing(phase, amount, VILLAGER_LEG_SWING), 0.0, 0.0],
        "left_leg" => [swing(phase + PI, amount, VILLAGER_LEG_SWING), 0.0, 0.0],
        _ => base,
    }
}

/// `VillagerModel.setupAnim` complet (tête « malheureuse » + marche).
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let mut pose = PartPose::rotation_only(part_rotation(name, base, p));
    if name == "head" {
        if state.villager_unhappy_counter > 0.0 {
            pose.rotation[0] = 0.4;
            pose.rotation[2] = 0.3 * (0.45 * state.age_in_ticks).sin();
        } else {
            pose.rotation[2] = 0.0;
        }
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

    /// Compte récursif des cubes (boîtes imbriquées incluses).
    fn cubes(part: &ModelPart) -> usize {
        part.cubes.len() + part.children.iter().map(|(_, c)| cubes(c)).sum::<usize>()
    }

    /// 11 cubes, nez/bord de chapeau aux pivots Vanilla, bras croisés
    /// (3 cubes dont un miroir) pivotés de −0.75 rad.
    #[test]
    fn boites_villager_vanilla() {
        let v = build();
        assert_eq!(cubes(&v), 11);
        let head = v.get("head").unwrap();
        assert_eq!(head.cubes[0].tex_offs, [0, 0]);
        assert_eq!(head.cubes[0].min, [-4.0, -10.0, -4.0]);
        let hat = head.get("hat").unwrap();
        assert_eq!(hat.cubes[0].inflate, 0.51);
        let rim = hat.get("hat_rim").unwrap();
        assert_eq!(rim.cubes[0].tex_offs, [30, 47]);
        assert!((rim.rotation[0] + 90.0).abs() < 1e-4);
        let nose = head.get("nose").unwrap();
        assert_eq!(nose.origin, [0.0, -2.0, 0.0]);
        assert_eq!(nose.cubes[0].tex_offs, [24, 0]);
        assert_eq!(nose.cubes[0].min, [-1.0, -1.0, -6.0]);
        let body = v.get("body").unwrap();
        assert_eq!(body.cubes[0].tex_offs, [16, 20]);
        let jacket = body.get("jacket").unwrap();
        assert_eq!(jacket.cubes[0].tex_offs, [0, 38]);
        assert_eq!(jacket.cubes[0].inflate, 0.5);
        let arms = v.get("arms").unwrap();
        assert_eq!(arms.cubes.len(), 3);
        assert_eq!(arms.origin, [0.0, 3.0, -1.0]);
        assert!((arms.rotation[0] - (-0.75f32).to_degrees()).abs() < 1e-4);
        assert!(arms.cubes[1].mirror);
        assert_eq!(arms.cubes[2].tex_offs, [40, 38]);
        assert_eq!(v.get("right_leg").unwrap().origin, [-2.0, 12.0, 0.0]);
        assert_eq!(v.get("left_leg").unwrap().origin, [2.0, 12.0, 0.0]);
        assert_eq!(tex_size(), [64, 64]);
    }

    /// Bornes d'animation : jambes `±0.7·amount` (demi-amplitude Vanilla),
    /// tête lacet direct, chapeau/nez statiques (suivent la tête par
    /// hiérarchie).
    #[test]
    fn animation_villager() {
        let p = AnimParams {
            limb_swing: 0.5,
            limb_swing_amount: 1.0,
            head_yaw: 200.0,
            head_pitch: -20.0,
        };
        assert!((part_rotation("right_leg", [0.0; 3], &p)[0] + VILLAGER_LEG_SWING).abs() < 1e-5);
        assert!((part_rotation("left_leg", [0.0; 3], &p)[0] - VILLAGER_LEG_SWING).abs() < 1e-5);
        let head = part_rotation("head", [0.0; 3], &p);
        assert!((head[1] - p.head_yaw.to_radians()).abs() < 1e-3);
        assert!((head[0].to_degrees() + 20.0).abs() < 1e-3);
        // Enfants : pose statique conservée.
        assert_eq!(part_rotation("hat", [0.0; 3], &p), [0.0; 3]);
        assert_eq!(
            part_rotation("nose", [0.0, -2.0, 0.0], &p),
            [0.0, -2.0, 0.0]
        );
        assert_eq!(
            part_rotation("arms", [(-0.75f32).to_degrees(), 0.0, 0.0], &p)[0],
            (-0.75f32).to_degrees()
        );
    }
}
