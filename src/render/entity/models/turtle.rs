// render/entity/models/turtle.rs - Famille `TurtleModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.TurtleModel` — kinds `ModelKind::Turtle`
// (`LayerDefinition.create(mesh, 128, 64)`).
//
//   `createBodyLayer` (lignes 28-40) :
//     head             texOffs(3, 0)   box(-3, -1, -3, 6, 5, 6)   pivot (0, 19, -10)
//     body (« shell ») texOffs(7, 37)  box(-9.5, 3, -10, 19, 20, 6)
//                      texOffs(31, 1)  box(-5.5, 3, -13, 11, 18, 3) (« belly »)
//                      pivot (0, 11, -10), rotation (90°, 0, 0)
//     egg_belly        texOffs(70, 33) box(-4.5, 3, -14, 9, 18, 1)
//                      pivot (0, 11, -10), rotation (90°, 0, 0)
//     right_hind_leg   texOffs(1, 23)  box(-2, 0, 0, 4, 1, 10)    pivot (-3.5, 22, 11)
//     left_hind_leg    texOffs(1, 12)  box(-2, 0, 0, 4, 1, 10)    pivot (3.5, 22, 11)
//     right_front_leg  texOffs(27, 30) box(-13, 0, -2, 13, 1, 5)  pivot (-5, 21, -4)
//     left_front_leg   texOffs(27, 24) box(0, 0, -2, 13, 1, 5)    pivot (5, 21, -4)
//
// `setupAnim` (lignes 46-73) : `QuadrupedModel.setupAnim` (tête, puis nageoires
// remplacées) ; sur terre (`!isInWater() && onGround()`), les nageoires
// rament avec `cos(limbSwing·5)` (fréquence ×4 et amplitude ×2 si
// `isLayingEgg`) ; `eggBelly.visible = !young && hasEgg`. Porté par
// [`part_pose_ext`] via `EntityAnimationState::{in_water, on_ground,
// turtle_laying_egg, turtle_has_egg, is_baby}` (alimentés par
// `Mob::render_visuals` depuis `TurtleState`) ; les cosinus terrestres
// `cos(limbSwing·5)` utilisent `EntityAnimationState::limb_swing_raw` brut
// non modulo (le chemin historique `part_rotation` reconstruit depuis la
// phase 0..1).
//
// Convention du dépôt : `part_rotation` renvoie les valeurs de `setupAnim` en
// **radians** (angles Java conservés).
use super::{apply_pose, raw_limb_swing, AnimParams};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::{PI, TAU};

/// `TurtleModel.createBodyLayer`.
pub fn build() -> ModelPart {
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "head",
            ModelPart::new([0.0, 19.0, -10.0]).add_box([3, 0], [-3.0, -1.0, -3.0], [6.0, 5.0, 6.0]),
        )
        .child(
            "body",
            ModelPart::new([0.0, 11.0, -10.0])
                .rotated([90.0, 0.0, 0.0])
                .add_box([7, 37], [-9.5, 3.0, -10.0], [19.0, 20.0, 6.0])
                .add_box([31, 1], [-5.5, 3.0, -13.0], [11.0, 18.0, 3.0]),
        )
        .child(
            "egg_belly",
            ModelPart::new([0.0, 11.0, -10.0])
                .rotated([90.0, 0.0, 0.0])
                .add_box([70, 33], [-4.5, 3.0, -14.0], [9.0, 18.0, 1.0]),
        )
        .child(
            "right_hind_leg",
            ModelPart::new([-3.5, 22.0, 11.0]).add_box([1, 23], [-2.0, 0.0, 0.0], [4.0, 1.0, 10.0]),
        )
        .child(
            "left_hind_leg",
            ModelPart::new([3.5, 22.0, 11.0]).add_box([1, 12], [-2.0, 0.0, 0.0], [4.0, 1.0, 10.0]),
        )
        .child(
            "right_front_leg",
            ModelPart::new([-5.0, 21.0, -4.0]).add_box(
                [27, 30],
                [-13.0, 0.0, -2.0],
                [13.0, 1.0, 5.0],
            ),
        )
        .child(
            "left_front_leg",
            ModelPart::new([5.0, 21.0, -4.0]).add_box([27, 24], [0.0, 0.0, -2.0], [13.0, 1.0, 5.0]),
        )
}

/// `LayerDefinition.create(mesh, 128, 64)`.
pub fn tex_size() -> [u32; 2] {
    [128, 64]
}

/// `setupAnim` : tête de `QuadrupedModel` (radians), nageoires arrière en
/// `xRot` (nage) ou `yRot` (marche), nageoires avant en `zRot` (nage) ou
/// `yRot` (marche).
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    // `limbSwing * 0.6662F` → phase du dépôt (`limb_swing` 0..1 = un cycle).
    let phase = p.limb_swing * TAU;
    let amount = p.limb_swing_amount;
    // Nage : `cos(limbSwing·0.6662·0.6)·0.5·amount`.
    let swim = phase * 0.6;
    // Terre : `cos(limbSwing·5)` (fréquence `limbSwing * 5.0F`).
    let paddle = phase * (5.0 / 0.6662);
    let on_land = amount > 0.0;

    match name {
        "head" => [p.head_pitch.to_radians(), p.head_yaw.to_radians(), 0.0],
        "right_hind_leg" => {
            if on_land {
                [0.0, (paddle + PI).cos() * 3.0 * amount, 0.0]
            } else {
                [swim.cos() * 0.5 * amount, 0.0, 0.0]
            }
        }
        "left_hind_leg" => {
            if on_land {
                [0.0, paddle.cos() * 3.0 * amount, 0.0]
            } else {
                [(swim + PI).cos() * 0.5 * amount, 0.0, 0.0]
            }
        }
        "right_front_leg" => {
            if on_land {
                [0.0, (paddle + PI).cos() * 8.0 * amount, 0.0]
            } else {
                [0.0, 0.0, (swim + PI).cos() * 0.5 * amount]
            }
        }
        "left_front_leg" => {
            if on_land {
                [0.0, paddle.cos() * 8.0 * amount, 0.0]
            } else {
                [0.0, 0.0, swim.cos() * 0.5 * amount]
            }
        }
        // `body`, `egg_belly` : non touchés par `setupAnim`.
        _ => base,
    }
}

/// `TurtleModel.setupAnim` complet (nage/terre/ponte + visibilité `egg_belly`).
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let phase = p.limb_swing * TAU;
    let amount = p.limb_swing_amount;
    let swim = phase * 0.6;
    let limb_swing_5 = raw_limb_swing(p, state.limb_swing_raw) * 5.0;
    let mut pose = PartPose::rotation_only(base);

    match name {
        "head" => {
            pose.rotation = [
                p.head_pitch.to_radians(),
                clamp_head_yaw_turtle(p.head_yaw),
                0.0,
            ];
        }
        "right_hind_leg" => {
            if !state.in_water && state.on_ground {
                pose.rotation = [0.0, (limb_swing_5 + PI).cos() * 3.0 * amount, 0.0];
            } else {
                pose.rotation = [swim.cos() * 0.5 * amount, 0.0, 0.0];
            }
        }
        "left_hind_leg" => {
            if !state.in_water && state.on_ground {
                pose.rotation = [0.0, limb_swing_5.cos() * 3.0 * amount, 0.0];
            } else {
                pose.rotation = [(swim + PI).cos() * 0.5 * amount, 0.0, 0.0];
            }
        }
        "right_front_leg" => {
            if !state.in_water && state.on_ground {
                let f = if state.turtle_laying_egg { 4.0 } else { 1.0 };
                let f1 = if state.turtle_laying_egg { 2.0 } else { 1.0 };
                pose.rotation = [
                    0.0,
                    (f * phase * (5.0 / 0.6662) + PI).cos() * 8.0 * amount * f1,
                    0.0,
                ];
            } else {
                pose.rotation = [0.0, 0.0, (swim + PI).cos() * 0.5 * amount];
            }
        }
        "left_front_leg" => {
            if !state.in_water && state.on_ground {
                let f = if state.turtle_laying_egg { 4.0 } else { 1.0 };
                let f1 = if state.turtle_laying_egg { 2.0 } else { 1.0 };
                pose.rotation = [
                    0.0,
                    (f * phase * (5.0 / 0.6662)).cos() * 8.0 * amount * f1,
                    0.0,
                ];
            } else {
                pose.rotation = [0.0, 0.0, swim.cos() * 0.5 * amount];
            }
        }
        "egg_belly" => {
            pose.visible = !state.is_baby && state.turtle_has_egg;
        }
        _ => {}
    }
    pose
}

fn clamp_head_yaw_turtle(yaw: f32) -> f32 {
    super::clamp_head_yaw(yaw).to_radians()
}

/// `setupAnim` : applique `part_rotation` aux parties d'un modèle cloné.
pub fn animate(model: &mut ModelPart, p: &AnimParams) {
    apply_pose(model, &|name, base| part_rotation(name, base, p));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Boîtes et pivots exacts (`TurtleModel` lignes 31-38) : 8 cubes.
    #[test]
    fn boites_tortue_vanilla() {
        let m = build();
        assert_eq!(tex_size(), [128, 64]);
        let head = m.get("head").unwrap();
        assert_eq!(head.origin, [0.0, 19.0, -10.0]);
        assert_eq!(head.cubes[0].tex_offs, [3, 0]);
        assert_eq!(head.cubes[0].min, [-3.0, -1.0, -3.0]);
        assert_eq!(head.cubes[0].max, [3.0, 4.0, 3.0]);

        let body = m.get("body").unwrap();
        assert_eq!(body.origin, [0.0, 11.0, -10.0]);
        assert_eq!(body.rotation, [90.0, 0.0, 0.0]);
        assert_eq!(body.cubes.len(), 2);
        assert_eq!(body.cubes[0].tex_offs, [7, 37]);
        assert_eq!(body.cubes[0].min, [-9.5, 3.0, -10.0]);
        assert_eq!(body.cubes[0].max, [9.5, 23.0, -4.0]);
        assert_eq!(body.cubes[1].tex_offs, [31, 1]);
        assert_eq!(body.cubes[1].min, [-5.5, 3.0, -13.0]);

        let egg = m.get("egg_belly").unwrap();
        assert_eq!(egg.origin, [0.0, 11.0, -10.0]);
        assert_eq!(egg.rotation, [90.0, 0.0, 0.0]);
        assert_eq!(egg.cubes[0].tex_offs, [70, 33]);
        assert_eq!(egg.cubes[0].max, [4.5, 21.0, -13.0]);

        for (name, origin, tex) in [
            ("right_hind_leg", [-3.5, 22.0, 11.0], [1, 23]),
            ("left_hind_leg", [3.5, 22.0, 11.0], [1, 12]),
            ("right_front_leg", [-5.0, 21.0, -4.0], [27, 30]),
            ("left_front_leg", [5.0, 21.0, -4.0], [27, 24]),
        ] {
            let leg = m.get(name).unwrap();
            assert_eq!(leg.origin, origin, "{name}");
            assert_eq!(leg.cubes[0].tex_offs, tex, "{name}");
            assert_eq!(leg.cubes[0].min[1], 0.0);
            assert_eq!(leg.cubes[0].max[1], 1.0);
        }
        assert_eq!(m.get("right_front_leg").unwrap().cubes[0].min[0], -13.0);
        assert_eq!(m.get("left_front_leg").unwrap().cubes[0].min[0], 0.0);
        assert_eq!(m.get("right_hind_leg").unwrap().cubes[0].max[2], 10.0);
    }

    /// Marche terrestre : nageoires en `yRot` (3°/8°), `xRot`/`zRot` remis à 0 ;
    /// tête = lacet/tangage de `QuadrupedModel` (`TurtleModel` lignes 46-70).
    #[test]
    fn nageoires_de_la_tortue() {
        let idle = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 12.0,
            head_pitch: 7.0,
        };
        let head = part_rotation("head", [0.0; 3], &idle);
        assert!((head[0] - 7.0f32.to_radians()).abs() < 1e-6);
        assert!((head[1] - 12.0f32.to_radians()).abs() < 1e-6);

        let walk = AnimParams {
            limb_swing_amount: 1.0,
            ..idle
        };
        // Phase 0 : cos(π)·3 = −3 (arrière droit), cos(0)·3 = 3 (arrière gauche).
        let rh = part_rotation("right_hind_leg", [0.0; 3], &walk);
        assert!((rh[0]).abs() < 1e-6, "xRot terrestre remis à 0");
        assert!((rh[1] + 3.0).abs() < 1e-6);
        let lh = part_rotation("left_hind_leg", [0.0; 3], &walk);
        assert!((lh[1] - 3.0).abs() < 1e-6);
        // Avant : cos(π)·8 = −8 / cos(0)·8 = 8, zRot remis à 0.
        let rf = part_rotation("right_front_leg", [0.0; 3], &walk);
        assert!((rf[1] + 8.0).abs() < 1e-6);
        assert!(rf[2].abs() < 1e-6);
        let lf = part_rotation("left_front_leg", [0.0; 3], &walk);
        assert!((lf[1] - 8.0).abs() < 1e-6);

        // Bornes Vanilla : |yRot| ≤ 8 (avant) et ≤ 3 (arrière) sur un cycle.
        for i in 0..=100 {
            let p = AnimParams {
                limb_swing: i as f32 / 100.0,
                ..walk
            };
            assert!(
                part_rotation("left_front_leg", [0.0; 3], &p)[1].abs() <= 8.0 + 1e-6,
                "nageoire avant hors borne"
            );
            assert!(
                part_rotation("left_hind_leg", [0.0; 3], &p)[1].abs() <= 3.0 + 1e-6,
                "nageoire arrière hors borne"
            );
        }

        // À l'arrêt, les nageoires sont au repos (facteur `amount` nul).
        for name in [
            "right_hind_leg",
            "left_hind_leg",
            "right_front_leg",
            "left_front_leg",
        ] {
            assert_eq!(part_rotation(name, [0.0; 3], &idle), [0.0; 3], "{name}");
        }
    }

    /// `setupAnim` étendu : état d'eau/sol, ponte et `egg_belly.visible`.
    #[test]
    fn animation_tortue_etats() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 1.0,
            head_yaw: 10.0,
            head_pitch: 5.0,
        };
        let land = EntityAnimationState {
            on_ground: true,
            in_water: false,
            ..EntityAnimationState::default()
        };
        let rf = part_pose_ext("right_front_leg", [0.0; 3], &p, &land);
        assert!((rf.rotation[1] + 8.0).abs() < 1e-5);
        assert_eq!(rf.rotation[2], 0.0);
        let lf = part_pose_ext("left_front_leg", [0.0; 3], &p, &land);
        assert!((lf.rotation[1] - 8.0).abs() < 1e-5);
        let rh = part_pose_ext("right_hind_leg", [0.0; 3], &p, &land);
        assert!((rh.rotation[1] + 3.0).abs() < 1e-5);
        assert_eq!(rh.rotation[0], 0.0);

        // Ponte : fréquence ×4, amplitude ×2 pour les pattes avant.
        let laying = EntityAnimationState {
            turtle_laying_egg: true,
            ..land
        };
        let rf = part_pose_ext("right_front_leg", [0.0; 3], &p, &laying);
        assert!((rf.rotation[1] + 16.0).abs() < 1e-5);
        let lf = part_pose_ext("left_front_leg", [0.0; 3], &p, &laying);
        assert!((lf.rotation[1] - 16.0).abs() < 1e-5);
        let rh = part_pose_ext("right_hind_leg", [0.0; 3], &p, &laying);
        assert!((rh.rotation[1] + 3.0).abs() < 1e-5);

        // Dans l'eau : nage (même à on_ground vrai).
        let swim = EntityAnimationState {
            in_water: true,
            on_ground: true,
            ..EntityAnimationState::default()
        };
        let rh = part_pose_ext("right_hind_leg", [0.0; 3], &p, &swim);
        assert!((rh.rotation[0] - 0.5).abs() < 1e-5);
        let lh = part_pose_ext("left_hind_leg", [0.0; 3], &p, &swim);
        assert!((lh.rotation[0] + 0.5).abs() < 1e-5);
        let rf = part_pose_ext("right_front_leg", [0.0; 3], &p, &swim);
        assert!((rf.rotation[2] + 0.5).abs() < 1e-5);
        let lf = part_pose_ext("left_front_leg", [0.0; 3], &p, &swim);
        assert!((lf.rotation[2] - 0.5).abs() < 1e-5);
        let p_idle = AnimParams {
            limb_swing_amount: 0.0,
            ..p
        };
        let rh = part_pose_ext("right_hind_leg", [0.0; 3], &p_idle, &EntityAnimationState::default());
        assert_eq!(rh.rotation, [0.0; 3]);

        // `egg_belly` visible seulement adulte avec œuf.
        assert!(!part_pose_ext("egg_belly", [1.0, 2.0, 3.0], &p, &land).visible);
        assert_eq!(part_pose_ext("egg_belly", [1.0, 2.0, 3.0], &p, &land).rotation, [1.0, 2.0, 3.0]);
        let egg = EntityAnimationState {
            turtle_has_egg: true,
            ..EntityAnimationState::default()
        };
        assert!(part_pose_ext("egg_belly", [0.0; 3], &p, &egg).visible);
        let baby = EntityAnimationState {
            is_baby: true,
            ..egg
        };
        assert!(!part_pose_ext("egg_belly", [0.0; 3], &p, &baby).visible);
    }

    /// `TurtleModel.setupAnim` terrestre : `cos(limbSwing × 5 + π)` avec
    /// `limbSwing` brut non modulo (et non la phase repliée).
    #[test]
    fn tortue_marche_utilise_le_limb_swing_brut() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 1.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        let s = EntityAnimationState {
            limb_swing_raw: 0.1,
            in_water: false,
            on_ground: true,
            ..EntityAnimationState::default()
        };
        let leg = part_pose_ext("right_hind_leg", [0.0; 3], &p, &s);
        let expected = (0.1f32 * 5.0 + PI).cos() * 3.0;
        assert!((leg.rotation[1] - expected).abs() < 1e-5, "{:?}", leg.rotation);
    }

}
