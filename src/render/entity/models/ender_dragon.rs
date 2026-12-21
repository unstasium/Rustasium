// render/entity/models/ender_dragon.rs - Famille `EnderDragonRenderer.DragonModel`
// (Java 1.20.1).
//
// MCP: `net.minecraft.client.renderer.entity.EnderDragonRenderer.createBodyLayer`
// (`LayerDefinitions.ENDER_DRAGON`, `LayerDefinition.create(mesh, 256, 256)`) :
//
//   head              pivot ZERO — 6 cubes :
//     upperlip  (176, 44) box(-6, -1, -24, 12, 5, 16)
//     upperhead (112, 30) box(-8, -8, -10, 16, 16, 16)
//     scale     (0, 0) mirroir box(-5, -12, -4, 2, 4, 6)   + box(3, -12, -4, 2, 4, 6)
//     nostril   (112, 0) mirroir box(-5, -3, -22, 2, 2, 4) + box(3, -3, -22, 2, 2, 4)
//   jaw        (176, 65) box(-6, 0, -16, 12, 4, 16)   pivot (0, 4, −8)
//   neck       (192, 104) box(-5, -5, -5, 10, 10, 10) + (48, 0) box(-1, -9, -3, 2, 4, 6)
//              pivot ZERO
//   body       (0, 0) box(-12, 0, -16, 24, 24, 64)
//              + (220, 53) box(-1, -6, −10|10|30, 2, 6, 12) × 3   pivot (0, 4, 8)
//   left_wing  (112, 88) mirroir box(0, -4, -4, 56, 8, 8)
//              + (0, 88) mirroir box(0, 0, 2, 56, 0, 56)          pivot (12, 5, 2)
//   left_wing_tip  (112, 136) mirroir box(0, -2, -2, 56, 4, 4)
//                  + (0, 144) mirroir box(0, 0, 2, 56, 0, 56)     pivot (56, 0, 0)
//   left_front_leg     (112, 104) box(-4, -4, -4, 8, 24, 8)     pivot (12, 20, 2)
//   left_front_leg_tip (226, 138) box(-3, -1, -3, 6, 24, 6)     pivot (0, 20, −1)
//   left_front_foot    (144, 104) box(-4, 0, -12, 8, 4, 16)     pivot (0, 23, 0)
//   left_hind_leg      (0, 0) box(-8, -4, -8, 16, 32, 16)       pivot (16, 16, 42)
//   left_hind_leg_tip  (196, 0) box(-6, -2, 0, 12, 32, 12)      pivot (0, 32, −4)
//   left_hind_foot     (112, 0) box(-9, 0, -20, 18, 6, 24)      pivot (0, 31, 4)
//   right_* : mêmes boîtes non mirroitées, pivots en x opposés
//             (aile −12, pointe −56, pattes −12/−16).
//
// Écart documenté : les peaux d'ailes Java utilisent `texOffs(-56, 88)` /
// `texOffs(-56, 144)` (u négatif) ; `Cube::tex_offs` est `[u32; 2]`, donc la
// valeur ramenée dans la texture (0) est utilisée — la face DOWN (visible)
// échantillonne alors [56, 112] au lieu de [0, 56] (membrane).
//
// `DragonModel.setupAnim` est **vide** : toute l'animation du dragon
// (ailes/battement/cou/queue/mâchoire) est faite dans `renderToBuffer` à partir
// de l'état de l'entité (`oFlapTime`, `getLatencyPos`, …), hors de
// l'interface `AnimParams` → `part_rotation` rend la pose de repos.
use super::{apply_pose, AnimParams};
use crate::render::entity::model::ModelPart;

/// `EnderDragonRenderer.createBodyLayer()`.
pub fn build() -> ModelPart {
    // Aile gauche : `CubeListBuilder.create().mirror()` — le mirroir s'applique
    // aux deux boîtes (os + peau) ; aile droite sans mirroir.
    let left_wing = ModelPart::new([12.0, 5.0, 2.0])
        .add_box_mirrored([112, 88], [0.0, -4.0, -4.0], [56.0, 8.0, 8.0])
        .add_box_mirrored([0, 88], [0.0, 0.0, 2.0], [56.0, 0.0, 56.0])
        .child(
            "left_wing_tip",
            ModelPart::new([56.0, 0.0, 0.0])
                .add_box_mirrored([112, 136], [0.0, -2.0, -2.0], [56.0, 4.0, 4.0])
                .add_box_mirrored([0, 144], [0.0, 0.0, 2.0], [56.0, 0.0, 56.0]),
        );
    let right_wing = ModelPart::new([-12.0, 5.0, 2.0])
        .add_box([112, 88], [-56.0, -4.0, -4.0], [56.0, 8.0, 8.0])
        .add_box([0, 88], [-56.0, 0.0, 2.0], [56.0, 0.0, 56.0])
        .child(
            "right_wing_tip",
            ModelPart::new([-56.0, 0.0, 0.0])
                .add_box([112, 136], [-56.0, -2.0, -2.0], [56.0, 4.0, 4.0])
                .add_box([0, 144], [-56.0, 0.0, 2.0], [56.0, 0.0, 56.0]),
        );
    let front_leg = |side: &str, x: f32| {
        ModelPart::new([x, 20.0, 2.0])
            .add_box([112, 104], [-4.0, -4.0, -4.0], [8.0, 24.0, 8.0])
            .child(
                &format!("{}_front_leg_tip", side),
                ModelPart::new([0.0, 20.0, -1.0])
                    .add_box([226, 138], [-3.0, -1.0, -3.0], [6.0, 24.0, 6.0])
                    .child(
                        &format!("{}_front_foot", side),
                        ModelPart::new([0.0, 23.0, 0.0]).add_box(
                            [144, 104],
                            [-4.0, 0.0, -12.0],
                            [8.0, 4.0, 16.0],
                        ),
                    ),
            )
    };
    let hind_leg = |side: &str, x: f32| {
        ModelPart::new([x, 16.0, 42.0])
            .add_box([0, 0], [-8.0, -4.0, -8.0], [16.0, 32.0, 16.0])
            .child(
                &format!("{}_hind_leg_tip", side),
                ModelPart::new([0.0, 32.0, -4.0])
                    .add_box([196, 0], [-6.0, -2.0, 0.0], [12.0, 32.0, 12.0])
                    .child(
                        &format!("{}_hind_foot", side),
                        ModelPart::new([0.0, 31.0, 4.0]).add_box(
                            [112, 0],
                            [-9.0, 0.0, -20.0],
                            [18.0, 6.0, 24.0],
                        ),
                    ),
            )
    };
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "head",
            ModelPart::new([0.0, 0.0, 0.0])
                .add_box([176, 44], [-6.0, -1.0, -24.0], [12.0, 5.0, 16.0])
                .add_box([112, 30], [-8.0, -8.0, -10.0], [16.0, 16.0, 16.0])
                .add_box_mirrored([0, 0], [-5.0, -12.0, -4.0], [2.0, 4.0, 6.0])
                .add_box_mirrored([112, 0], [-5.0, -3.0, -22.0], [2.0, 2.0, 4.0])
                .add_box_mirrored([0, 0], [3.0, -12.0, -4.0], [2.0, 4.0, 6.0])
                .add_box_mirrored([112, 0], [3.0, -3.0, -22.0], [2.0, 2.0, 4.0])
                .child(
                    "jaw",
                    ModelPart::new([0.0, 4.0, -8.0]).add_box(
                        [176, 65],
                        [-6.0, 0.0, -16.0],
                        [12.0, 4.0, 16.0],
                    ),
                ),
        )
        .child(
            "neck",
            ModelPart::new([0.0, 0.0, 0.0])
                .add_box([192, 104], [-5.0, -5.0, -5.0], [10.0, 10.0, 10.0])
                .add_box([48, 0], [-1.0, -9.0, -3.0], [2.0, 4.0, 6.0]),
        )
        .child(
            "body",
            ModelPart::new([0.0, 4.0, 8.0])
                .add_box([0, 0], [-12.0, 0.0, -16.0], [24.0, 24.0, 64.0])
                .add_box([220, 53], [-1.0, -6.0, -10.0], [2.0, 6.0, 12.0])
                .add_box([220, 53], [-1.0, -6.0, 10.0], [2.0, 6.0, 12.0])
                .add_box([220, 53], [-1.0, -6.0, 30.0], [2.0, 6.0, 12.0]),
        )
        .child("left_wing", left_wing)
        .child("left_front_leg", front_leg("left", 12.0))
        .child("right_wing", right_wing)
        .child("right_front_leg", front_leg("right", -12.0))
        .child("left_hind_leg", hind_leg("left", 16.0))
        .child("right_hind_leg", hind_leg("right", -16.0))
}

/// `LayerDefinition.create(mesh, 256, 256)`.
pub fn tex_size() -> [u32; 2] {
    [256, 256]
}

/// Rotation d'une partie : `DragonModel.setupAnim` est vide (animation dans
/// `renderToBuffer`, pilotée par l'état de l'entité) → pose de repos.
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    let _ = (name, p);
    base
}

/// `setupAnim` : applique `part_rotation` aux parties d'un modèle cloné.
pub fn animate(model: &mut ModelPart, p: &AnimParams) {
    apply_pose(model, &|name, base| part_rotation(name, base, p));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 33 cubes et la hiérarchie exacte de `createBodyLayer` (tête → mâchoire,
    /// aile → pointe, pattes → pointe → pied).
    #[test]
    fn boites_dragon_vanilla() {
        let m = build();
        assert_eq!(m.children.len(), 9);
        let head = m.get("head").unwrap();
        assert_eq!(head.cubes.len(), 6);
        assert_eq!(head.cubes[0].tex_offs, [176, 44]);
        assert_eq!(head.cubes[0].min, [-6.0, -1.0, -24.0]);
        assert_eq!(head.cubes[1].tex_offs, [112, 30]);
        assert_eq!(head.cubes[1].max, [8.0, 8.0, 6.0]);
        // Écailles/narines mirroitées (`.mirror()` avant `addBox`).
        for i in [2, 3, 4, 5] {
            assert!(head.cubes[i].mirror, "cube {} mirroité", i);
        }
        assert!(!head.cubes[0].mirror && !head.cubes[1].mirror);
        assert_eq!(head.cubes[4].min, [3.0, -12.0, -4.0]);
        let jaw = head.get("jaw").unwrap();
        assert_eq!(jaw.origin, [0.0, 4.0, -8.0]);
        assert_eq!(jaw.cubes[0].tex_offs, [176, 65]);
        assert_eq!(jaw.cubes[0].max, [6.0, 4.0, 0.0]);
        let neck = m.get("neck").unwrap();
        assert_eq!(neck.origin, [0.0, 0.0, 0.0]);
        assert_eq!(neck.cubes.len(), 2);
        assert_eq!(neck.cubes[0].tex_offs, [192, 104]);
        assert_eq!(neck.cubes[1].tex_offs, [48, 0]);
        let body = m.get("body").unwrap();
        assert_eq!(body.origin, [0.0, 4.0, 8.0]);
        assert_eq!(body.cubes.len(), 4);
        assert_eq!(body.cubes[0].max, [12.0, 24.0, 48.0]);
        assert_eq!(body.cubes[3].min, [-1.0, -6.0, 30.0]);
        // Ailes : pivots, mirroir à gauche seulement, peaux plates (h = 0).
        let lw = m.get("left_wing").unwrap();
        assert_eq!(lw.origin, [12.0, 5.0, 2.0]);
        assert_eq!(lw.cubes.len(), 2);
        assert!(lw.cubes[0].mirror && lw.cubes[1].mirror);
        assert_eq!(lw.cubes[1].max, [56.0, 0.0, 58.0]);
        let lwt = lw.get("left_wing_tip").unwrap();
        assert_eq!(lwt.origin, [56.0, 0.0, 0.0]);
        assert_eq!(lwt.cubes[0].tex_offs, [112, 136]);
        assert!(lwt.cubes[1].mirror);
        let rw = m.get("right_wing").unwrap();
        assert_eq!(rw.origin, [-12.0, 5.0, 2.0]);
        assert!(!rw.cubes[0].mirror && !rw.cubes[1].mirror);
        assert_eq!(rw.cubes[1].min, [-56.0, 0.0, 2.0]);
        assert_eq!(rw.get("right_wing_tip").unwrap().origin, [-56.0, 0.0, 0.0]);
        // Pattes avant : pivot → pointe (0, 20, −1) → pied (0, 23, 0).
        let lfl = m.get("left_front_leg").unwrap();
        assert_eq!(lfl.origin, [12.0, 20.0, 2.0]);
        assert_eq!(lfl.cubes[0].tex_offs, [112, 104]);
        let tip = lfl.get("left_front_leg_tip").unwrap();
        assert_eq!(tip.origin, [0.0, 20.0, -1.0]);
        assert_eq!(tip.cubes[0].tex_offs, [226, 138]);
        let foot = tip.get("left_front_foot").unwrap();
        assert_eq!(foot.origin, [0.0, 23.0, 0.0]);
        assert_eq!(foot.cubes[0].min, [-4.0, 0.0, -12.0]);
        // Pattes arrière : pivot → pointe (0, 32, −4) → pied (0, 31, 4).
        let lhl = m.get("left_hind_leg").unwrap();
        assert_eq!(lhl.origin, [16.0, 16.0, 42.0]);
        assert_eq!(lhl.cubes[0].min, [-8.0, -4.0, -8.0]);
        let tip = lhl.get("left_hind_leg_tip").unwrap();
        assert_eq!(tip.origin, [0.0, 32.0, -4.0]);
        assert_eq!(tip.cubes[0].tex_offs, [196, 0]);
        let foot = tip.get("left_hind_foot").unwrap();
        assert_eq!(foot.origin, [0.0, 31.0, 4.0]);
        assert_eq!(foot.cubes[0].min, [-9.0, 0.0, -20.0]);
        assert_eq!(m.get("right_hind_leg").unwrap().origin, [-16.0, 16.0, 42.0]);
        // 33 cubes au total (6 tête + 1 mâchoire + 2 cou + 4 corps + 20 membres).
        let cubes: usize = count_cubes(&m);
        assert_eq!(cubes, 33);
    }

    fn count_cubes(part: &ModelPart) -> usize {
        part.cubes.len()
            + part
                .children
                .iter()
                .map(|(_, c)| count_cubes(c))
                .sum::<usize>()
    }

    /// Taille canonique du layer.
    #[test]
    fn texture_dragon() {
        assert_eq!(tex_size(), [256, 256]);
    }

    /// `setupAnim` vide : aucune rotation animée, quels que soient les paramètres.
    #[test]
    fn animation_dragon_vide() {
        let p = AnimParams {
            limb_swing: 0.3,
            limb_swing_amount: 0.8,
            head_yaw: 45.0,
            head_pitch: -10.0,
        };
        for name in [
            "head",
            "jaw",
            "neck",
            "body",
            "left_wing",
            "left_wing_tip",
            "left_front_leg",
            "left_front_leg_tip",
            "left_front_foot",
            "left_hind_leg",
            "left_hind_leg_tip",
        ] {
            assert_eq!(part_rotation(name, [0.1, 0.2, 0.3], &p), [0.1, 0.2, 0.3]);
        }
    }
}
