// render/entity/models/slime.rs - Famille `SlimeModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.SlimeModel` — kinds `ModelKind::Slime`.
//
// Deux couches Vanilla réunies dans un seul arbre (le framework rend une seule
// passe par famille, sans couche translucide) :
//   - couche **intérieure** (`createInnerBodyLayer`, modèle principal du
//     `SlimeRenderer`) : `cube` texOffs(0, 16) 6x6x6 à (-3, 17, -3) + yeux +
//     bouche ;
//   - couche **extérieure** (`createOuterBodyLayer`, rendue par
//     `SlimeOuterLayer` en `entityTranslucent`) : `outer_cube` texOffs(0, 0)
//     8x8x8 à (-4, 16, -4).
// `LayerDefinition.create(mesh, 64, 32)` pour les deux couches.
//
// `setupAnim` est vide : aucune rotation. La taille variable du slime et le
// `squish` sont appliqués par `SlimeRenderer.scale` (hors modèle) ; le
// `prepareMobModel` de `SlimeOuterLayer` ne fait que copier l'état.
use super::{apply_pose, AnimParams};
use crate::render::entity::model::ModelPart;

/// `SlimeModel.createInnerBodyLayer()` + `createOuterBodyLayer()` (64x32).
pub fn build() -> ModelPart {
    ModelPart::new([0.0, 0.0, 0.0])
        // Couche intérieure (`createInnerBodyLayer`).
        .child(
            "cube",
            ModelPart::new([0.0, 0.0, 0.0]).add_box([0, 16], [-3.0, 17.0, -3.0], [6.0, 6.0, 6.0]),
        )
        .child(
            "right_eye",
            ModelPart::new([0.0, 0.0, 0.0]).add_box([32, 0], [-3.25, 18.0, -3.5], [2.0, 2.0, 2.0]),
        )
        .child(
            "left_eye",
            ModelPart::new([0.0, 0.0, 0.0]).add_box([32, 4], [1.25, 18.0, -3.5], [2.0, 2.0, 2.0]),
        )
        .child(
            "mouth",
            ModelPart::new([0.0, 0.0, 0.0]).add_box([32, 8], [0.0, 21.0, -3.5], [1.0, 1.0, 1.0]),
        )
        // Couche extérieure (`createOuterBodyLayer`, SlimeOuterLayer).
        .child(
            "outer_cube",
            ModelPart::new([0.0, 0.0, 0.0]).add_box([0, 0], [-4.0, 16.0, -4.0], [8.0, 8.0, 8.0]),
        )
}

/// `LayerDefinition.create(mesh, 64, 32)` (les deux couches).
pub fn tex_size() -> [u32; 2] {
    [64, 32]
}

/// `SlimeModel.setupAnim` : vide — la rotation du modèle est conservée.
pub fn part_rotation(_name: &str, base: [f32; 3], _p: &AnimParams) -> [f32; 3] {
    base
}

/// `setupAnim` : applique `part_rotation` aux parties d'un modèle cloné.
pub fn animate(model: &mut ModelPart, p: &AnimParams) {
    apply_pose(model, &|name, base| part_rotation(name, base, p));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Boîtes des deux couches : 5 cubes Vanilla (4 intérieurs + 1 extérieur).
    #[test]
    fn boites_slime_vanilla() {
        let m = build();
        assert_eq!(m.children.len(), 5);
        let cube = |part: &str| m.get(part).unwrap().cubes[0].clone();
        // Couche intérieure.
        assert_eq!(cube("cube").tex_offs, [0, 16]);
        assert_eq!(cube("cube").min, [-3.0, 17.0, -3.0]);
        assert_eq!(cube("cube").max, [3.0, 23.0, 3.0]);
        assert_eq!(cube("right_eye").tex_offs, [32, 0]);
        assert_eq!(cube("right_eye").min, [-3.25, 18.0, -3.5]);
        assert_eq!(cube("right_eye").max, [-1.25, 20.0, -1.5]);
        assert_eq!(cube("left_eye").tex_offs, [32, 4]);
        assert_eq!(cube("left_eye").min, [1.25, 18.0, -3.5]);
        assert_eq!(cube("left_eye").max, [3.25, 20.0, -1.5]);
        assert_eq!(cube("mouth").tex_offs, [32, 8]);
        assert_eq!(cube("mouth").min, [0.0, 21.0, -3.5]);
        assert_eq!(cube("mouth").max, [1.0, 22.0, -2.5]);
        // Couche extérieure (`createOuterBodyLayer`).
        assert_eq!(cube("outer_cube").tex_offs, [0, 0]);
        assert_eq!(cube("outer_cube").min, [-4.0, 16.0, -4.0]);
        assert_eq!(cube("outer_cube").max, [4.0, 24.0, 4.0]);
    }

    /// Tous les pivots sont `PartPose.ZERO` (les cubes portent les offsets y).
    #[test]
    fn pivots_nuls_slime() {
        for (name, part) in &build().children {
            assert_eq!(part.origin, [0.0, 0.0, 0.0], "{}", name);
            assert_eq!(part.rotation, [0.0, 0.0, 0.0], "{}", name);
        }
    }

    /// `setupAnim` vide : aucune rotation ne change, quels que soient les
    /// paramètres.
    #[test]
    fn setup_anim_vide_slime() {
        let p = AnimParams {
            limb_swing: 0.4,
            limb_swing_amount: 0.9,
            head_yaw: 40.0,
            head_pitch: -20.0,
        };
        let m = build();
        for (name, part) in &m.children {
            assert_eq!(part_rotation(name, part.rotation, &p), part.rotation);
        }
        let mut clone = m.clone();
        animate(&mut clone, &p);
        assert_eq!(clone, m);
    }

    /// `LayerDefinition.create(mesh, 64, 32)`.
    #[test]
    fn texture_slime_64x32() {
        assert_eq!(tex_size(), [64, 32]);
    }
}
