// render/entity/models/sheep.rs - Famille `SheepModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.SheepModel.createBodyLayer()`
// (`LayerDefinitions` : `ModelLayers.SHEEP`, texture 64x32).
//
//   `QuadrupedModel.createBodyMesh(12, CubeDeformation.NONE)` puis tête et
//   corps **remplacés** (`addOrReplaceChild`) :
//     head  texOffs(0, 0)  box(-3, -4, -6, 6, 6, 8)  pivot (0, 6, -8)
//     body  texOffs(28, 8) box(-4, -10, -7, 8, 16, 6) pivot (0, 5, 2) rot x=90°
//   pattes de `createBodyMesh(12)` :
//     texOffs(0, 16) box(-2, 0, -2, 4, 12, 4) :
//       right_hind_leg (-3, 12,  7)   left_hind_leg (3, 12,  7)
//       right_front_leg(-3, 12, -5)   left_front_leg(3, 12, -5)
//
// Les paramètres bébé de `AgeableListModel` sont (false, 8, 4, 2, 2, 24).
//
// `SheepFurModel.createFurLayer()` est une **couche à part** (texture
// `sheep_fur.png`, `ModelLayers.SHEEP_FUR`) rendue par `SheepRenderer`
// par-dessus `SheepModel`. Elle est portée par [`build_fur`] et ajoutée par
// `render::entity::entity_layers_ext` (géométrie propre + teinte de laine) :
//   fur head  texOffs(0, 0)  box(-3,-4,-4, 6,6,6)   +0.6   pivot (0, 6, -8)
//   fur body  texOffs(28, 8) box(-4,-10,-7, 8,16,6) +1.75  pivot (0, 5, 2) rot x=90°
//   fur pattes texOffs(0,16) box(-2,0,-2, 4,6,4) +0.5 (hauteur 6, gonflées),
//     pivots (-3,12,7)/(3,12,7)/(-3,12,-5)/(3,12,-5).
//
// `SheepFurModel` est une couche à part entière : ses pattes diffèrent de
// `SheepModel` (hauteur 6 au lieu de 12, gonflement 0.5).
//
// `setupAnim` = `QuadrupedModel.setupAnim` ; `prepareMobModel` anime en plus
// `head.y`/`head.xRot` pendant que le mouton broute (`getHeadEatPositionScale`,
// `getHeadEatAngleScale`) — porté par [`part_pose_ext`] via
// `EntityAnimationState::eat_animation_ticks`.
use super::quadruped;
use super::{apply_pose, AnimParams};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::PI;

/// `SheepModel.createBodyLayer()` : `createBodyMesh(12)` avec la tête et le
/// corps du mouton.
pub fn build() -> ModelPart {
    let mut root = quadruped::create_body_mesh(12.0);
    root.set_child(
        "head",
        ModelPart::new([0.0, 6.0, -8.0]).add_box([0, 0], [-3.0, -4.0, -6.0], [6.0, 6.0, 8.0]),
    );
    root.set_child(
        "body",
        ModelPart::new([0.0, 5.0, 2.0])
            .rotated([90.0, 0.0, 0.0])
            .add_box([28, 8], [-4.0, -10.0, -7.0], [8.0, 16.0, 6.0]),
    );
    root
}

/// `SheepFurModel.createFurLayer()` : tête `+0.6`, corps `+1.75`, pattes
/// propres (hauteur 6) gonflées de `0.5`, comme Java.
pub fn build_fur() -> ModelPart {
    let leg = |origin: [f32; 3]| {
        ModelPart::new(origin).add_box_inflated([0, 16], [-2.0, 0.0, -2.0], [4.0, 6.0, 4.0], 0.5)
    };
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "head",
            ModelPart::new([0.0, 6.0, -8.0]).add_box_inflated(
                [0, 0],
                [-3.0, -4.0, -4.0],
                [6.0, 6.0, 6.0],
                0.6,
            ),
        )
        .child(
            "body",
            ModelPart::new([0.0, 5.0, 2.0])
                .rotated([90.0, 0.0, 0.0])
                .add_box_inflated([28, 8], [-4.0, -10.0, -7.0], [8.0, 16.0, 6.0], 1.75),
        )
        .child("right_hind_leg", leg([-3.0, 12.0, 7.0]))
        .child("left_hind_leg", leg([3.0, 12.0, 7.0]))
        .child("right_front_leg", leg([-3.0, 12.0, -5.0]))
        .child("left_front_leg", leg([3.0, 12.0, -5.0]))
}

/// `LayerDefinition.create(mesh, 64, 32)` (identique à la couche de base).
pub fn tex_size() -> [u32; 2] {
    [64, 32]
}

/// Taille de la texture de laine (`sheep_fur.png`, `LayerDefinitions.SHEEP_FUR`).
pub fn fur_tex_size() -> [u32; 2] {
    [64, 32]
}

/// `SheepModel` hérite de `QuadrupedModel.setupAnim` (pattes opposées + tête).
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    quadruped::part_rotation(name, base, p)
}

/// `setupAnim` : applique `part_rotation` aux parties d'un modèle cloné.
pub fn animate(model: &mut ModelPart, p: &AnimParams) {
    apply_pose(model, &|name, base| part_rotation(name, base, p));
}

/// `Sheep.getHeadEatPositionScale(partialTick)` avec `partialTick = 0`
/// (les mobs ne sont pas interpolés dans ce portage).
///
/// MCP: `Sheep.java:215-223`.
pub fn head_eat_position_scale(eat_ticks: f32) -> f32 {
    if eat_ticks <= 0.0 {
        0.0
    } else if (4.0..=36.0).contains(&eat_ticks) {
        1.0
    } else if eat_ticks < 4.0 {
        eat_ticks / 4.0
    } else {
        -(eat_ticks - 40.0) / 4.0
    }
}

/// `Sheep.getHeadEatAngleScale(partialTick)` avec `partialTick = 0`.
///
/// MCP: `Sheep.java:225-232` :
/// `π/5 + 0.21991149·sin(((tick − 4) − partial) / 32 · 28.7)` pendant
/// `4 < tick ≤ 36`, `π/5` pour `0 < tick ≤ 4` et au-delà de 36, sinon le
/// tangage de l'entité (`getXRot`).
pub fn head_eat_angle(eat_ticks: f32, head_pitch_deg: f32) -> f32 {
    if eat_ticks > 4.0 && eat_ticks <= 36.0 {
        let f = (eat_ticks - 4.0) / 32.0;
        PI / 5.0 + 0.21991149 * (f * 28.7).sin()
    } else if eat_ticks > 0.0 {
        PI / 5.0
    } else {
        head_pitch_deg.to_radians()
    }
}

/// `SheepModel.prepareMobModel`/`setupAnim` avec l'état « mange » :
/// `head.y = 6 + 9·getHeadEatPositionScale` (offset de +9·scale sur le pivot
/// de base) et `head.xRot = getHeadEatAngleScale`.
///
/// MCP: `SheepModel.prepareMobModel` (l.30-34) + `setupAnim` (l.36-39).
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let mut pose = PartPose::rotation_only(part_rotation(name, base, p));
    if name == "head" && state.eat_animation_ticks > 0.0 {
        pose.offset[1] = 9.0 * head_eat_position_scale(state.eat_animation_ticks);
        pose.rotation[0] = head_eat_angle(state.eat_animation_ticks, p.head_pitch);
    }
    pose
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::entity::models::clamp_head_yaw;

    /// Boîtes/pivots exacts de `SheepModel.createBodyLayer` (6 cubes Vanilla).
    #[test]
    fn boites_mouton_vanilla() {
        let s = build();
        let head = s.get("head").unwrap();
        assert_eq!(head.origin, [0.0, 6.0, -8.0]);
        assert_eq!(head.cubes.len(), 1);
        assert_eq!(head.cubes[0].tex_offs, [0, 0]);
        assert_eq!(head.cubes[0].min, [-3.0, -4.0, -6.0]);
        assert_eq!(head.cubes[0].max, [3.0, 2.0, 2.0]);

        let body = s.get("body").unwrap();
        assert_eq!(body.origin, [0.0, 5.0, 2.0]);
        assert_eq!(body.rotation, [90.0, 0.0, 0.0]);
        assert_eq!(body.cubes.len(), 1);
        assert_eq!(body.cubes[0].tex_offs, [28, 8]);
        assert_eq!(body.cubes[0].min, [-4.0, -10.0, -7.0]);
        assert_eq!(body.cubes[0].max, [4.0, 6.0, -1.0]);

        for (name, origin) in [
            ("right_hind_leg", [-3.0, 12.0, 7.0]),
            ("left_hind_leg", [3.0, 12.0, 7.0]),
            ("right_front_leg", [-3.0, 12.0, -5.0]),
            ("left_front_leg", [3.0, 12.0, -5.0]),
        ] {
            let leg = s.get(name).unwrap();
            assert_eq!(leg.origin, origin);
            assert_eq!(leg.cubes[0].tex_offs, [0, 16]);
            assert_eq!(leg.cubes[0].max, [2.0, 12.0, 2.0]);
        }
        assert_eq!(tex_size(), [64, 32]);
    }

    /// `SheepFurModel.createFurLayer` : 6 cubes, tête +0.6, corps +1.75,
    /// **pattes propres** hautes de 6 et gonflées de 0.5 (Java), pivots y=12.
    #[test]
    fn boites_laine_mouton_vanilla() {
        let base = build();
        let fur = build_fur();
        let head = fur.get("head").unwrap();
        assert_eq!(head.origin, [0.0, 6.0, -8.0]);
        assert_eq!(head.cubes[0].tex_offs, [0, 0]);
        assert_eq!(head.cubes[0].min, [-3.0, -4.0, -4.0]);
        assert!((head.cubes[0].inflate - 0.6).abs() < 1e-6);

        let body = fur.get("body").unwrap();
        assert_eq!(body.cubes[0].tex_offs, [28, 8]);
        assert_eq!(body.cubes[0].min, [-4.0, -10.0, -7.0]);
        assert!((body.cubes[0].inflate - 1.75).abs() < 1e-6);
        assert_eq!(body.rotation, [90.0, 0.0, 0.0]);

        // Pattes de laine : boîte `(-2,0,-2, 4,6,4)` gonflée de 0.5, aux
        // pivots de `SheepFurModel` (et non les pattes de 12 de `SheepModel`).
        for (name, origin) in [
            ("right_hind_leg", [-3.0, 12.0, 7.0]),
            ("left_hind_leg", [3.0, 12.0, 7.0]),
            ("right_front_leg", [-3.0, 12.0, -5.0]),
            ("left_front_leg", [3.0, 12.0, -5.0]),
        ] {
            let f = &fur.get(name).unwrap().cubes[0];
            assert_eq!(fur.get(name).unwrap().origin, origin, "{name}");
            assert_eq!(f.tex_offs, [0, 16], "{name}");
            assert_eq!(f.size(), [4.0, 6.0, 4.0], "{name}");
            assert!((f.inflate - 0.5).abs() < 1e-6, "{name}");
        }
        // La peau garde ses pattes hautes de 12, non gonflées.
        let b = &base.get("right_hind_leg").unwrap().cubes[0];
        assert_eq!(b.size(), [4.0, 12.0, 4.0]);
        assert_eq!(b.inflate, 0.0);
        assert_eq!(fur_tex_size(), tex_size());
    }

    /// `Sheep.getHeadEatPositionScale`/`getHeadEatAngleScale` (partial = 0) :
    /// montée 0→4, plateau 4..36, descente 36→40 ; angle π/5 pendant le repas.
    #[test]
    fn mange_les_herbes() {
        assert_eq!(head_eat_position_scale(0.0), 0.0);
        assert!((head_eat_position_scale(2.0) - 0.5).abs() < 1e-6);
        assert_eq!(head_eat_position_scale(4.0), 1.0);
        assert_eq!(head_eat_position_scale(20.0), 1.0);
        assert_eq!(head_eat_position_scale(36.0), 1.0);
        assert!((head_eat_position_scale(38.0) - 0.5).abs() < 1e-6);
        assert_eq!(head_eat_position_scale(40.0), 0.0);

        assert!((head_eat_angle(0.0, -30.0) - (-30.0f32).to_radians()).abs() < 1e-6);
        assert!((head_eat_angle(2.0, 0.0) - PI / 5.0).abs() < 1e-6);
        assert!((head_eat_angle(20.0, 0.0) - PI / 5.0).abs() < 0.22);

        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 0.0,
            head_pitch: -30.0,
        };
        let state = EntityAnimationState {
            eat_animation_ticks: 20.0,
            ..EntityAnimationState::default()
        };
        let head = part_pose_ext("head", [0.0; 3], &p, &state);
        assert_eq!(head.offset[1], 9.0, "head.y = 6 + 9·1");
        assert!((head.rotation[0] - head_eat_angle(20.0, -30.0)).abs() < 1e-6);
        // Hors repas : pose de marche exacte (aucun décalage).
        let idle = part_pose_ext("head", [0.0; 3], &p, &EntityAnimationState::default());
        assert_eq!(idle.offset, [0.0; 3]);
        assert!((idle.rotation[0] - (-30.0f32).to_radians()).abs() < 1e-6);
    }

    /// `QuadrupedModel.setupAnim` : pattes opposées, tête lacet direct.
    #[test]
    fn animation_mouton_bornes() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 1.0,
            head_yaw: 90.0,
            head_pitch: -30.0,
        };
        let head = part_rotation("head", [0.0; 3], &p);
        assert!((head[1] - clamp_head_yaw(90.0).to_radians()).abs() < 1e-5);
        assert!((head[0] - (-30.0f32).to_radians()).abs() < 1e-6);
        // Vanilla ne tourne pas le corps (`QuadrupedModel.setupAnim`).
        assert_eq!(part_rotation("body", [0.0; 3], &p)[1], 0.0);
        // Phase 0 : pattes avant/arrière opposées deux à deux (amplitude 1.4).
        let rh = part_rotation("right_hind_leg", [0.0; 3], &p)[0];
        let lh = part_rotation("left_hind_leg", [0.0; 3], &p)[0];
        assert!((rh - 1.4).abs() < 1e-5);
        assert!((lh + 1.4).abs() < 1e-5);
    }
}
