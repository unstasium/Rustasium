// render/entity/models/shulker.rs - Famille `ShulkerModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.ShulkerModel` — kinds `ModelKind::Shulker`.
//
//   lid  texOffs(0, 0)  16x12x16 à (-8, -16, -8)  pivot (0, 24, 0)
//   base texOffs(0, 28) 16x8x16  à (-8, -8, -8)    pivot (0, 24, 0)
//   head texOffs(0, 52) 6x6x6    à (-3, 0, -3)     pivot (0, 12, 0)
// `LayerDefinition.create(mesh, 64, 64)`.
//
// `parts()` Vanilla rend `base` puis `lid` ; `head` est rendu par la couche
// `ShulkerHeadLayer` (`getHead()`) — ici enfant du même arbre, rendu après.
//
// `setupAnim` porté :
//   - tête : `head.xRot = tangage`, `head.yRot = (yHeadRot - 180 - yBodyRot)` ;
//     le framework fournit `head_yaw = yHeadRot - yBodyRot` (enveloppé ±180) →
//     `(head_yaw - 180°)`. Pas d'écrêtage dans le modèle (`getMaxHeadYRot()`
//     du shulker vaut 180).
//   - `lid` : `setPos(0, 16 + sin(f1) * 8 + f3, 0)` et `yRot` selon
//     `getClientPeekAmount` (ouverture) — portés par [`part_pose_ext`] via
//     `EntityAnimationState::shulker_peek`.
use super::{apply_pose, AnimParams};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::PI;

/// `ShulkerModel.createBodyLayer()`.
pub fn build() -> ModelPart {
    ModelPart::new([0.0, 0.0, 0.0])
        // `parts()` : `base` puis `lid` (ordre de rendu Vanilla).
        .child(
            "base",
            ModelPart::new([0.0, 24.0, 0.0]).add_box(
                [0, 28],
                [-8.0, -8.0, -8.0],
                [16.0, 8.0, 16.0],
            ),
        )
        .child(
            "lid",
            ModelPart::new([0.0, 24.0, 0.0]).add_box(
                [0, 0],
                [-8.0, -16.0, -8.0],
                [16.0, 12.0, 16.0],
            ),
        )
        // Rendu par `ShulkerHeadLayer` en Vanilla.
        .child(
            "head",
            ModelPart::new([0.0, 12.0, 0.0]).add_box([0, 52], [-3.0, 0.0, -3.0], [6.0, 6.0, 6.0]),
        )
}

/// `LayerDefinition.create(mesh, 64, 64)`.
pub fn tex_size() -> [u32; 2] {
    [64, 64]
}

/// Rotation d'une partie (`ShulkerModel.setupAnim`), à partir de la rotation
/// initiale du modèle (`base`).
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    match name {
        // `this.head.xRot = p_103740_ * (PI/180)` ;
        // `this.head.yRot = (yHeadRot - 180 - yBodyRot) * (PI/180)`.
        "head" => [
            p.head_pitch.to_radians(),
            (p.head_yaw - 180.0).to_radians(),
            0.0,
        ],
        // `lid` : position + rotation dépendantes de l'ouverture (`getClientPeekAmount`) ;
        // `base` : immobile.
        _ => base,
    }
}

/// `setupAnim` : applique `part_rotation` aux parties d'un modèle cloné.
pub fn animate(model: &mut ModelPart, p: &AnimParams) {
    apply_pose(model, &|name, base| part_rotation(name, base, p));
}

/// `ShulkerModel.setupAnim` avec l'ouverture (`getClientPeekAmount`).
///
/// MCP: `ShulkerModel.java:40-57` :
/// `f1 = (0.5 + peek)·π`, `f2 = −1 + sin(f1)`,
/// `f3 = f1 > π ? sin(age·0.1)·0.7 : 0` ;
/// `lid.setPos(0, 16 + sin(f1)·8 + f3, 0)` ;
/// `lid.yRot = peek > 0.3 ? f2⁴·π·0.125 : 0`.
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let mut pose = PartPose::rotation_only(part_rotation(name, base, p));
    if name == "lid" {
        let peek = state.shulker_peek;
        let f1 = (0.5 + peek) * PI;
        let f2 = -1.0 + f1.sin();
        let f3 = if f1 > PI {
            (state.age_in_ticks * 0.1).sin() * 0.7
        } else {
            0.0
        };
        // `setPos` absolu (pivot de base y = 24) → décalage en unités modèle.
        pose.offset[1] = 16.0 + f1.sin() * 8.0 + f3 - 24.0;
        pose.rotation[1] = if peek > 0.3 {
            f2 * f2 * f2 * f2 * PI * 0.125
        } else {
            0.0
        };
    }
    pose
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Coquille 16x12x16 + base 16x8x16 + tête 6x6x6 aux pivots Vanilla.
    #[test]
    fn boites_shulker_vanilla() {
        let m = build();
        assert_eq!(m.children.len(), 3);
        let lid = &m.get("lid").unwrap();
        assert_eq!(lid.origin, [0.0, 24.0, 0.0]);
        assert_eq!(lid.cubes[0].tex_offs, [0, 0]);
        assert_eq!(lid.cubes[0].min, [-8.0, -16.0, -8.0]);
        assert_eq!(lid.cubes[0].max, [8.0, -4.0, 8.0]);
        let base = &m.get("base").unwrap();
        assert_eq!(base.origin, [0.0, 24.0, 0.0]);
        assert_eq!(base.cubes[0].tex_offs, [0, 28]);
        assert_eq!(base.cubes[0].min, [-8.0, -8.0, -8.0]);
        assert_eq!(base.cubes[0].max, [8.0, 0.0, 8.0]);
        let head = &m.get("head").unwrap();
        assert_eq!(head.origin, [0.0, 12.0, 0.0]);
        assert_eq!(head.cubes[0].tex_offs, [0, 52]);
        assert_eq!(head.cubes[0].min, [-3.0, 0.0, -3.0]);
        assert_eq!(head.cubes[0].max, [3.0, 6.0, 3.0]);
    }

    /// `getClientPeekAmount` : ouverture nulle → lid au repos (y = 24) ;
    /// ouverture 0.75 → `f1 = 1.25π`, lid levé de `sin(f1)·8`, `yRot` non nul
    /// (peek > 0.3).
    #[test]
    fn ouverture_lid_shulker() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        let closed = part_pose_ext("lid", [0.0; 3], &p, &EntityAnimationState::default());
        assert_eq!(closed.offset, [0.0; 3]);
        assert_eq!(closed.rotation[1], 0.0);

        let open = EntityAnimationState {
            shulker_peek: 0.75,
            age_in_ticks: 10.0,
            ..EntityAnimationState::default()
        };
        let f1 = (0.5 + 0.75) * PI;
        let f2 = -1.0 + f1.sin();
        let f3 = (10.0f32 * 0.1).sin() * 0.7; // f1 > π
        let lid = part_pose_ext("lid", [0.0; 3], &p, &open);
        assert!((lid.offset[1] - (16.0 + f1.sin() * 8.0 + f3 - 24.0)).abs() < 1e-6);
        assert!((lid.rotation[1] - f2.powi(4) * PI * 0.125).abs() < 1e-6);
    }

    /// `setupAnim` : tête = tangage + `(yHeadRot - 180 - yBodyRot)` ; le lacet
    /// relatif va jusqu'à ±180 (`getMaxHeadYRot() = 180`), sans écrêtage.
    #[test]
    fn setup_anim_shulker_tete() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 45.0,
            head_pitch: -30.0,
        };
        let head = part_rotation("head", [0.0; 3], &p);
        assert!(
            (head[0].to_degrees() - (-30.0)).abs() < 1e-4,
            "x = {}",
            head[0]
        );
        assert!(
            (head[1].to_degrees() - (-135.0)).abs() < 1e-4,
            "y = {}",
            head[1]
        );
        // Bornes Vanilla : `yHeadRot - yBodyRot` ∈ [-180, 180].
        let max = AnimParams {
            head_yaw: 180.0,
            ..p
        };
        assert!(part_rotation("head", [0.0; 3], &max)[1].to_degrees().abs() < 1e-3);
        let min = AnimParams {
            head_yaw: -180.0,
            ..p
        };
        assert!((part_rotation("head", [0.0; 3], &min)[1].to_degrees() + 360.0).abs() < 1e-3);
        // Lid fermé / base : rotation du modèle conservée.
        assert_eq!(part_rotation("lid", [0.0; 3], &p), [0.0; 3]);
        assert_eq!(part_rotation("base", [0.0; 3], &p), [0.0; 3]);
    }

    /// `LayerDefinition.create(mesh, 64, 64)`.
    #[test]
    fn texture_shulker_64x64() {
        assert_eq!(tex_size(), [64, 64]);
    }
}
