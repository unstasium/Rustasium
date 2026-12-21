// render/entity/models/chested_horse.rs - Famille `ChestedHorseModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.ChestedHorseModel.createBodyLayer()`
// (`LayerDefinitions` : `ModelLayers.DONKEY`/`MULE`, texture 64x64).
//
//   `HorseModel.createBodyMesh(CubeDeformation.NONE)` puis :
//     coffres (sous `body`) : texOffs(26, 21) box(-4, 0, -2, 8, 8, 3)
//       left_chest  pivot (6, -8, 0)  rot y=-90°
//       right_chest pivot (-6, -8, 0) rot y=+90°
//     oreilles **remplacées** (sous `head_parts/head`) : texOffs(0, 12)
//       box(-1, -7, 0, 2, 7, 1) :
//       left_ear  pivot (1.25, -10, 4)  rot (0.2617994, 0, 0.2617994)
//       right_ear pivot (-1.25, -10, 4) rot (0.2617994, 0, -0.2617994)
//
// `setupAnim` = `HorseModel.setupAnim` + bascule de visibilité des coffres
// selon `hasChest()` : portée par [`part_pose_ext`] (`PartPose.visible` via
// `EntityAnimationState::has_chest`) ; le chemin historique les émet toujours.
use super::horse;
use super::{apply_pose, AnimParams};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};

/// `ChestedHorseModel.createBodyLayer()`.
pub fn build() -> ModelPart {
    let mut root = horse::create_body_mesh();

    // Coffres (`texOffs(26, 21)`) : ajoutés sous `body` après la queue/selle.
    if let Some(body) = root.get_mut("body") {
        let chest = |x: f32, rot_y: f32| {
            ModelPart::new([x, -8.0, 0.0])
                .rotated([0.0, rot_y, 0.0])
                .add_box([26, 21], [-4.0, 0.0, -2.0], [8.0, 8.0, 3.0])
        };
        body.set_child("left_chest", chest(6.0, -90.0));
        body.set_child("right_chest", chest(-6.0, 90.0));
    }

    // Oreilles de l'âne/du mulet (`texOffs(0, 12)`) : `addOrReplaceChild` sous
    // `head` remplace les oreilles du cheval (mêmes noms).
    if let Some(head) = root.get_mut("head_parts").and_then(|p| p.get_mut("head")) {
        // `0.2617994F` rad = 15° (`ChestedHorseModel.createBodyLayer`).
        let ear = |x: f32, tilt: f32| {
            ModelPart::new([x, -10.0, 4.0])
                .rotated([15.0, 0.0, tilt])
                .add_box([0, 12], [-1.0, -7.0, 0.0], [2.0, 7.0, 1.0])
        };
        head.set_child("left_ear", ear(1.25, 15.0));
        head.set_child("right_ear", ear(-1.25, -15.0));
    }

    root
}

/// `LayerDefinition.create(mesh, 64, 64)`.
pub fn tex_size() -> [u32; 2] {
    [64, 64]
}

/// `ChestedHorseModel` hérite de `HorseModel.setupAnim` (cas neutre).
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    horse::part_rotation(name, base, p)
}

/// `ChestedHorseModel.setupAnim` : hérite du cheval + visibilité des coffres.
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let mut pose = horse::part_pose_ext(name, base, p, state);
    if name == "left_chest" || name == "right_chest" {
        pose.visible = state.has_chest;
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

    /// Nombre de cubes d'une partie, enfants compris.
    fn cubes(part: &ModelPart) -> usize {
        part.cubes.len() + part.children.iter().map(|(_, c)| cubes(c)).sum::<usize>()
    }

    /// `ChestedHorseModel` : 23 cubes du cheval + 2 coffres = 25.
    #[test]
    fn boites_ane_mulet_vanilla() {
        let m = build();
        assert_eq!(cubes(&m), 25);
        assert_eq!(tex_size(), [64, 64]);

        let body = m.get("body").unwrap();
        let left = body.get("left_chest").unwrap();
        assert_eq!(left.origin, [6.0, -8.0, 0.0]);
        assert_eq!(left.rotation, [0.0, -90.0, 0.0]);
        assert_eq!(left.cubes[0].tex_offs, [26, 21]);
        assert_eq!(left.cubes[0].min, [-4.0, 0.0, -2.0]);
        assert_eq!(left.cubes[0].max, [4.0, 8.0, 1.0]);
        let right = body.get("right_chest").unwrap();
        assert_eq!(right.origin, [-6.0, -8.0, 0.0]);
        assert_eq!(right.rotation, [0.0, 90.0, 0.0]);
        // Coffres ajoutés après la queue et la selle (ordre de rendu Java).
        let noms: Vec<&str> = body.children.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(noms, ["tail", "saddle", "left_chest", "right_chest"]);

        let head = m.get("head_parts").unwrap().get("head").unwrap();
        let left_ear = head.get("left_ear").unwrap();
        assert_eq!(left_ear.origin, [1.25, -10.0, 4.0]);
        assert_eq!(left_ear.rotation, [15.0, 0.0, 15.0]);
        assert_eq!(left_ear.cubes[0].tex_offs, [0, 12]);
        assert_eq!(left_ear.cubes[0].min, [-1.0, -7.0, 0.0]);
        assert_eq!(left_ear.cubes[0].max, [1.0, 0.0, 1.0]);
        let right_ear = head.get("right_ear").unwrap();
        assert_eq!(right_ear.origin, [-1.25, -10.0, 4.0]);
        assert_eq!(right_ear.rotation, [15.0, 0.0, -15.0]);
        // Les oreilles du cheval sont remplacées (2 oreilles, pas 4).
        assert_eq!(
            head.children
                .iter()
                .filter(|(n, _)| n.ends_with("ear"))
                .count(),
            2
        );
    }

    /// `setupAnim` = `HorseModel` : pattes opposées, tête directe à ±20°.
    #[test]
    fn animation_ane_mulet_bornes() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 1.0,
            head_yaw: 100.0,
            head_pitch: 10.0,
        };
        let proche = |a: f32, b: f32| (a - b).abs() < 1e-5;
        assert!(proche(part_rotation("left_hind_leg", [0.0; 3], &p)[0], 0.5));
        assert!(proche(
            part_rotation("right_front_leg", [0.0; 3], &p)[0],
            0.8
        ));
        let hp = part_rotation("head_parts", [0.0; 3], &p);
        assert!(proche(hp[1], 20.0f32.to_radians()));
        // `head_parts.xRot = DEG_30 + tangage + hochement` (amount > 0.2).
        assert!(proche(
            hp[0],
            std::f32::consts::PI / 6.0 + (10.0f32).to_radians() + 0.15
        ));
        // Coffres non animés.
        assert_eq!(
            part_rotation("left_chest", [0.0, -90.0, 0.0], &p),
            [0.0, -90.0, 0.0]
        );
    }

    /// `ChestedHorseModel.setupAnim` : coffres visibles selon `hasChest`.
    #[test]
    fn animation_ane_mulet_coffres() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        let none = EntityAnimationState::default();
        assert!(!part_pose_ext("left_chest", [0.0; 3], &p, &none).visible);
        assert!(!part_pose_ext("right_chest", [0.0; 3], &p, &none).visible);
        let chest = EntityAnimationState {
            has_chest: true,
            ..EntityAnimationState::default()
        };
        assert!(part_pose_ext("left_chest", [0.0, -90.0, 0.0], &p, &chest).visible);
        assert!(part_pose_ext("right_chest", [0.0, 90.0, 0.0], &p, &chest).visible);
        assert_eq!(
            part_pose_ext("left_chest", [0.0, -90.0, 0.0], &p, &chest).rotation,
            [0.0, -90.0, 0.0]
        );
    }
}
