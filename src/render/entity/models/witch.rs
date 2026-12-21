// render/entity/models/witch.rs - Famille `WitchModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.WitchModel` — kinds `ModelKind::Witch`.
//
// `WitchModel.createBodyLayer()` (64x128) = `VillagerModel.createBodyModel()`
// puis remplacement de la tête (les anciens enfants sont **conservés** par
// `PartDefinition.addOrReplaceChild` : `hat` et `nose` du villageois) :
//   head  texOffs(0, 0)  box(-4, -10, -4, 8, 10, 8)   pivot ZERO
//     hat   texOffs(0, 64) box(0, 0, 0, 10, 2, 10)   pivot (−5, −10.03125, −5)
//       hat_rim texOffs(30, 47) box(-8, -8, -6, 16, 16, 1) (du villageois),
//               pivot ZERO, rotation (−π/2, 0, 0)
//       hat2  texOffs(0, 76) box(0, 0, 0, 7, 4, 7)   pivot (1.75, −4, 2),
//             rotation (−0.05235988, 0, 0.02617994)
//         hat3 texOffs(0, 87) box(0, 0, 0, 4, 4, 4)   pivot (1.75, −4, 2),
//              rotation (−0.10471976, 0, 0.05235988)
//           hat4 texOffs(0, 95) box(0, 0, 0, 1, 2, 1, gonflé 0.25)
//                pivot (1.75, −2, 2),
//                rotation (−0.20943952, 0, 0.10471976)
//     nose  texOffs(24, 0) box(-1, -1, -6, 2, 4, 2)  pivot (0, −2, 0)
//       mole  texOffs(0, 0)  box(0, 3, -6.75, 1, 1, 1, gonflé −0.25)
//             pivot (0, −2, 0)
//   body/jacket/arms/jambes : identiques au villageois.
//   15 cubes.
//
// `WitchModel.setupAnim` = `VillagerModel.setupAnim` puis :
//   `nose.setPos(0, −2, 0)` (position statique) ;
//   `nose.xRot = sin(tickCount · f) · 4.5°`, `nose.zRot = cos(tickCount · f) · 2.5°`
//   avec `f = 0.01 · (id % 10)` ; si `holdingItem` : `nose.setPos(0, 1, −1.5)`
//   et `nose.xRot = −0.9`.
// Porté par [`part_pose_ext`] via `EntityAnimationState::{age_in_ticks,
// witch_nose_tick_factor, has_main_hand_item}` ; le chemin historique
// `part_rotation` garde `tickCount = 0`, `holdingItem = false`.
use super::villager::VILLAGER_LEG_SWING;
use super::{apply_pose, clamp_head_yaw, swing, AnimParams};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::{PI, TAU};

/// `WitchModel.createBodyLayer()` (12 cubes).
pub fn build() -> ModelPart {
    // MCP: WitchModel.createBodyLayer — VillagerModel.createBodyModel + tête sorcière
    let hat_rim = ModelPart::new([0.0, 0.0, 0.0])
        .rotated([(-PI / 2.0).to_degrees(), 0.0, 0.0])
        .add_box([30, 47], [-8.0, -8.0, -6.0], [16.0, 16.0, 1.0]);
    let hat4 = ModelPart::new([1.75, -2.0, 2.0])
        .rotated([
            (-0.20943952f32).to_degrees(),
            0.0,
            0.10471976f32.to_degrees(),
        ])
        .add_box_inflated([0, 95], [0.0, 0.0, 0.0], [1.0, 2.0, 1.0], 0.25);
    let hat3 = ModelPart::new([1.75, -4.0, 2.0])
        .rotated([
            (-0.10471976f32).to_degrees(),
            0.0,
            0.05235988f32.to_degrees(),
        ])
        .add_box([0, 87], [0.0, 0.0, 0.0], [4.0, 4.0, 4.0])
        .child("hat4", hat4);
    let hat2 = ModelPart::new([1.75, -4.0, 2.0])
        .rotated([
            (-0.05235988f32).to_degrees(),
            0.0,
            0.02617994f32.to_degrees(),
        ])
        .add_box([0, 76], [0.0, 0.0, 0.0], [7.0, 4.0, 7.0])
        .child("hat3", hat3);
    let hat = ModelPart::new([-5.0, -10.03125, -5.0])
        .add_box([0, 64], [0.0, 0.0, 0.0], [10.0, 2.0, 10.0])
        .child("hat_rim", hat_rim)
        .child("hat2", hat2);
    let nose = ModelPart::new([0.0, -2.0, 0.0])
        .add_box([24, 0], [-1.0, -1.0, -6.0], [2.0, 4.0, 2.0])
        .child(
            "mole",
            ModelPart::new([0.0, -2.0, 0.0]).add_box_inflated(
                [0, 0],
                [0.0, 3.0, -6.75],
                [1.0, 1.0, 1.0],
                -0.25,
            ),
        );
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "head",
            ModelPart::new([0.0, 0.0, 0.0])
                .add_box([0, 0], [-4.0, -10.0, -4.0], [8.0, 10.0, 8.0])
                .child("hat", hat)
                .child("nose", nose),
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

/// `LayerDefinition.create(mesh, 64, 128)`.
pub fn tex_size() -> [u32; 2] {
    [64, 128]
}

/// Rotation d'une partie (`WitchModel.setupAnim`) : tête directe, jambes
/// `±0.7·amount` (villageois) ; le nez tremble selon `tickCount` (état neutre
/// `tickCount = 0` → `zRot = 2.5°`, `xRot = 0`) ; `hat_rim`/`mole`/chapeaux
/// conservent leur pose statique (hiérarchie).
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    let phase = p.limb_swing * TAU;
    let amount = p.limb_swing_amount;
    let yaw = clamp_head_yaw(p.head_yaw).to_radians();
    let pitch = p.head_pitch.to_radians();

    match name {
        "head" => [pitch, yaw, 0.0],
        "nose" => [0.0, 0.0, 2.5f32.to_radians()],
        "right_leg" => [swing(phase, amount, VILLAGER_LEG_SWING), 0.0, 0.0],
        "left_leg" => [swing(phase + PI, amount, VILLAGER_LEG_SWING), 0.0, 0.0],
        _ => base,
    }
}

/// `WitchModelRendering.setupAnim` complet : villageois + nez (tremblement et
/// objet tenu).
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let mut pose = PartPose::rotation_only(part_rotation(name, base, p));
    match name {
        "head" => {
            // `VillagerModel` : `flag` est faux pour une Witch (pas
            // `AbstractVillager`) → `head.zRot = 0`.
            pose.rotation[2] = 0.0;
        }
        "right_leg" | "left_leg" => pose.rotation[1] = 0.0,
        "nose" => {
            let f = state.witch_nose_tick_factor;
            let t = state.age_in_ticks;
            pose.offset = [0.0; 3];
            pose.rotation = [
                (t * f).sin() * 4.5f32.to_radians(),
                0.0,
                (t * f).cos() * 2.5f32.to_radians(),
            ];
            if state.has_main_hand_item {
                // `nose.setPos(0, 1, -1.5)` (pivot [0, −2, 0]).
                pose.offset = [0.0, 3.0, -1.5];
                pose.rotation[0] = -0.9;
            }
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

    /// Compte récursif des cubes (boîtes imbriquées incluses).
    fn cubes(part: &ModelPart) -> usize {
        part.cubes.len() + part.children.iter().map(|(_, c)| cubes(c)).sum::<usize>()
    }

    /// 15 cubes : tête sorcière (chapeau pointu 4 étages + bord `hat_rim` hérité
    /// du villageois, nez + grain de beauté), corps/veste/bras/jambes du
    /// villageois ; pivots et UV exacts.
    #[test]
    fn boites_witch_vanilla() {
        let w = build();
        assert_eq!(cubes(&w), 15);
        let head = w.get("head").unwrap();
        assert_eq!(head.cubes[0].tex_offs, [0, 0]);
        let hat = head.get("hat").unwrap();
        assert_eq!(hat.origin, [-5.0, -10.03125, -5.0]);
        assert_eq!(hat.cubes[0].tex_offs, [0, 64]);
        assert_eq!(hat.cubes[0].size(), [10.0, 2.0, 10.0]);
        let rim = hat.get("hat_rim").unwrap();
        assert_eq!(rim.cubes[0].tex_offs, [30, 47]);
        assert_eq!(rim.cubes[0].size(), [16.0, 16.0, 1.0]);
        assert!((rim.rotation[0] + 90.0).abs() < 1e-4);
        let hat2 = hat.get("hat2").unwrap();
        assert_eq!(hat2.origin, [1.75, -4.0, 2.0]);
        assert!((hat2.rotation[0] - (-0.05235988f32).to_degrees()).abs() < 1e-4);
        assert!((hat2.rotation[2] - 0.02617994f32.to_degrees()).abs() < 1e-4);
        let hat4 = hat2.get("hat3").unwrap().get("hat4").unwrap();
        assert_eq!(hat4.cubes[0].tex_offs, [0, 95]);
        assert_eq!(hat4.cubes[0].inflate, 0.25);
        assert!((hat4.rotation[0] - (-0.20943952f32).to_degrees()).abs() < 1e-4);
        let nose = head.get("nose").unwrap();
        assert_eq!(nose.origin, [0.0, -2.0, 0.0]);
        let mole = nose.get("mole").unwrap();
        assert_eq!(mole.cubes[0].tex_offs, [0, 0]);
        assert_eq!(mole.cubes[0].min, [0.0, 3.0, -6.75]);
        assert_eq!(mole.cubes[0].inflate, -0.25);
        assert_eq!(w.get("body").unwrap().cubes[0].tex_offs, [16, 20]);
        assert_eq!(
            w.get("body").unwrap().get("jacket").unwrap().cubes[0].inflate,
            0.5
        );
        assert_eq!(w.get("arms").unwrap().cubes.len(), 3);
        assert_eq!(tex_size(), [64, 128]);
    }

    /// Bornes d'animation : jambes ±0.7, tête directe, nez `[0, 0, 2.5°]` à
    /// `tickCount = 0` ; chapeaux statiques.
    #[test]
    fn animation_witch() {
        let p = AnimParams {
            limb_swing: 0.5,
            limb_swing_amount: 1.0,
            head_yaw: 200.0,
            head_pitch: 12.0,
        };
        assert!((part_rotation("right_leg", [0.0; 3], &p)[0] + VILLAGER_LEG_SWING).abs() < 1e-5);
        assert!((part_rotation("left_leg", [0.0; 3], &p)[0] - VILLAGER_LEG_SWING).abs() < 1e-5);
        let head = part_rotation("head", [0.0; 3], &p);
        assert!((head[1] - p.head_yaw.to_radians()).abs() < 1e-3);
        assert!((head[0].to_degrees() - 12.0).abs() < 1e-3);
        let nose = part_rotation("nose", [0.0; 3], &p);
        assert_eq!(nose[0], 0.0);
        assert!((nose[2].to_degrees() - 2.5).abs() < 1e-3);
        // Chapeau pointu et bord : statiques.
        assert_eq!(part_rotation("hat", [0.0; 3], &p), [0.0; 3]);
        assert_eq!(part_rotation("hat2", [0.0; 3], &p), [0.0; 3]);
        assert_eq!(part_rotation("mole", [0.0; 3], &p), [0.0; 3]);
    }

    /// `setupAnim` étendu : tremblement du nez et objet tenu.
    #[test]
    fn animation_witch_nez_et_objet() {
        let p = AnimParams {
            limb_swing: 0.5,
            limb_swing_amount: 1.0,
            head_yaw: 200.0,
            head_pitch: 12.0,
        };
        let s = EntityAnimationState {
            age_in_ticks: 5.0,
            witch_nose_tick_factor: 0.03,
            ..EntityAnimationState::default()
        };
        let nose = part_pose_ext("nose", [0.0; 3], &p, &s);
        assert!((nose.rotation[0] - (0.15f32).sin() * 4.5f32.to_radians()).abs() < 1e-5);
        assert!((nose.rotation[2] - (0.15f32).cos() * 2.5f32.to_radians()).abs() < 1e-5);
        assert_eq!(nose.offset, [0.0; 3]);
        // Objet tenu : position (0, 1, −1.5), xRot = −0.9, zRot conservé.
        let held = EntityAnimationState {
            has_main_hand_item: true,
            ..s
        };
        let nose = part_pose_ext("nose", [0.0; 3], &p, &held);
        assert_eq!(nose.offset, [0.0, 3.0, -1.5]);
        assert_eq!(nose.rotation[0], -0.9);
        assert!((nose.rotation[2] - (0.15f32).cos() * 2.5f32.to_radians()).abs() < 1e-5);
        // Tête : zRot = 0 (pas de flag villageois), lacet/tangage directs.
        let head = part_pose_ext("head", [0.0; 3], &p, &s);
        assert_eq!(head.rotation[2], 0.0);
        assert!((head.rotation[1] - p.head_yaw.to_radians()).abs() < 1e-5);
        // Défaut (âge 0, facteur 0) : zRot = 2.5° comme le chemin historique.
        let zero = part_pose_ext("nose", [0.0; 3], &p, &EntityAnimationState::default());
        assert!((zero.rotation[2] - 2.5f32.to_radians()).abs() < 1e-6);
    }
}
