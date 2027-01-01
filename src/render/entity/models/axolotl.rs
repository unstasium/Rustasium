// render/entity/models/axolotl.rs - Famille `AxolotlModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.AxolotlModel.createBodyLayer`
// (`LayerDefinitions.AXOLOTL`, texture 64x64) — kinds `ModelKind::Axolotl`.
//
//   body(0,20,5) texOffs(0,11)+texOffs(2,17)
//     head(0,0,-9) texOffs(0,1) inflate 0.001
//       top_gills(0,-3,-1)  texOffs(3,37)  inflate 0.001
//       left_gills(-4,0,-1) texOffs(0,40)  inflate 0.001
//       right_gills(4,0,-1) texOffs(11,40) inflate 0.001
//     right_hind_leg(-3.5,1,-1)  texOffs(2,13) box(-2,0,0, 3,5,0) inflate 0.001
//     left_hind_leg(3.5,1,-1)    texOffs(2,13) box(-1,0,0, 3,5,0) inflate 0.001
//     right_front_leg(-3.5,1,-8) texOffs(2,13) box(-2,0,0, 3,5,0) inflate 0.001
//     left_front_leg(3.5,1,-8)   texOffs(2,13) box(-1,0,0, 3,5,0) inflate 0.001
//     tail(0,0,1) texOffs(2,19) box(0,-3,0, 0,5,12)
//
// 11 boîtes (branchies et queue incluses — portage géométrie).
//
// `AxolotlModel.setupAnim` (l.77-104) est une **machine à états** : valeurs
// initiales (`setupInitialAnimationValues`, l.128-157) puis cibles lerpées
// (`Mth.rotLerp`, facteur 0.05/0.1/0.2) selon `isPlayingDead()` /
// `isInWaterOrBubble()` / `onGround()` et le `flag` de mouvement, avec
// décalages de position (`body.y`) et mémoire par entité
// (`getModelRotationValues`). Porté intégralement par [`part_pose_ext`] via
// `EntityAnimationState` (`axolotl_playing_dead`, `in_water`, `on_ground`,
// `axolotl_turning` + `limb_swing_amount`, `age_in_ticks` et
// `axolotl_rotation_values`). Les rotations finales à mémoriser pour le tick
// suivant sont exposées par [`save_rotation_values`].
//
// Le chemin historique `part_rotation` reste la valeur initiale sans état
// (`body = (headPitch, headYaw, 0)`, autres parties à `base`).
//
// Écarts documentés : aucun sur le modèle ni sur la mémoire cliente
// (`LerpingModel.getModelRotationValues`) : `Mob::render_visuals` fournit
// `isPlayingDead`/`in_water`/`on_ground`/rotation changée et la mémoire
// `Mob::axolotl_render_values`, que l'app met à jour à chaque frame rendue
// via `axolotl_save_rotation_values`.
use super::{apply_pose, clamp_head_yaw, AnimParams};
use crate::render::entity::animation::{AxolotlRotationValues, EntityAnimationState};
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};

/// `AxolotlModel.createBodyLayer` : corps (2 boîtes) + tête/branchies +
/// 4 pattes + queue = 11 boîtes.
pub fn build() -> ModelPart {
    let leg_right = |origin: [f32; 3]| {
        ModelPart::new(origin).add_box_inflated([2, 13], [-2.0, 0.0, 0.0], [3.0, 5.0, 0.0], 0.001)
    };
    let leg_left = |origin: [f32; 3]| {
        ModelPart::new(origin).add_box_inflated([2, 13], [-1.0, 0.0, 0.0], [3.0, 5.0, 0.0], 0.001)
    };
    ModelPart::new([0.0, 0.0, 0.0]).child(
        "body",
        ModelPart::new([0.0, 20.0, 5.0])
            .add_box([0, 11], [-4.0, -2.0, -9.0], [8.0, 4.0, 10.0])
            .add_box([2, 17], [0.0, -3.0, -8.0], [0.0, 5.0, 9.0])
            .child(
                "head",
                ModelPart::new([0.0, 0.0, -9.0])
                    .add_box_inflated([0, 1], [-4.0, -3.0, -5.0], [8.0, 5.0, 5.0], 0.001)
                    .child(
                        "top_gills",
                        ModelPart::new([0.0, -3.0, -1.0]).add_box_inflated(
                            [3, 37],
                            [-4.0, -3.0, 0.0],
                            [8.0, 3.0, 0.0],
                            0.001,
                        ),
                    )
                    .child(
                        "left_gills",
                        ModelPart::new([-4.0, 0.0, -1.0]).add_box_inflated(
                            [0, 40],
                            [-3.0, -5.0, 0.0],
                            [3.0, 7.0, 0.0],
                            0.001,
                        ),
                    )
                    .child(
                        "right_gills",
                        ModelPart::new([4.0, 0.0, -1.0]).add_box_inflated(
                            [11, 40],
                            [0.0, -5.0, 0.0],
                            [3.0, 7.0, 0.0],
                            0.001,
                        ),
                    ),
            )
            .child("right_hind_leg", leg_right([-3.5, 1.0, -1.0]))
            .child("left_hind_leg", leg_left([3.5, 1.0, -1.0]))
            .child("right_front_leg", leg_right([-3.5, 1.0, -8.0]))
            .child("left_front_leg", leg_left([3.5, 1.0, -8.0]))
            .child(
                "tail",
                ModelPart::new([0.0, 0.0, 1.0]).add_box(
                    [2, 19],
                    [0.0, -3.0, 0.0],
                    [0.0, 5.0, 12.0],
                ),
            ),
    )
}

/// `LayerDefinition.create(mesh, 64, 64)`.
pub fn tex_size() -> [u32; 2] {
    [64, 64]
}

/// Rotation d'une partie (chemin historique `AxolotlModel.setupAnim` sans
/// état), à partir de la rotation initiale du modèle (`base`).
///
/// Ne porte que la valeur initiale Vanilla `body.setRotation(headPitch,
/// netHeadYaw, 0)` (`setupInitialAnimationValues`, l.134) ; la machine à
/// états complète est dans [`part_pose_ext`].
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    match name {
        "body" => [
            p.head_pitch.to_radians(),
            clamp_head_yaw(p.head_yaw).to_radians(),
            base[2],
        ],
        _ => base,
    }
}

/// `setupAnim` : applique `part_rotation` aux parties d'un modèle cloné.
pub fn animate(model: &mut ModelPart, p: &AnimParams) {
    apply_pose(model, &|name, base| part_rotation(name, base, p));
}

/// `Mth.wrapDegrees(float)`.
fn wrap_degrees(mut value: f32) -> f32 {
    value %= 360.0;
    if value >= 180.0 {
        value -= 360.0;
    }
    if value < -180.0 {
        value += 360.0;
    }
    value
}

/// `Mth.rotLerp(factor, start, end)` (`Mth.java:526-528`).
fn rot_lerp(factor: f32, start: f32, end: f32) -> f32 {
    start + factor * wrap_degrees(end - start)
}

/// `AxolotlModel.lerpPart` : cible les 3 axes avec un facteur de lerp.
fn lerp_part(old: [f32; 3], target: [f32; 3], factor: f32) -> [f32; 3] {
    [
        rot_lerp(factor, old[0], target[0]),
        rot_lerp(factor, old[1], target[1]),
        rot_lerp(factor, old[2], target[2]),
    ]
}

#[derive(Clone, Copy, Debug)]
struct Pose {
    body: [f32; 3],
    head: [f32; 3],
    right_hind_leg: [f32; 3],
    left_hind_leg: [f32; 3],
    right_front_leg: [f32; 3],
    left_front_leg: [f32; 3],
    tail: [f32; 3],
    top_gills: [f32; 3],
    left_gills: [f32; 3],
    right_gills: [f32; 3],
    /// `body.y` final (position du pivot, base 20.0 dans le mesh).
    body_y: f32,
}

impl Pose {
    fn initial(p: &AnimParams, previous: Option<AxolotlRotationValues>) -> Self {
        if let Some(v) = previous {
            return Self {
                body: v.body,
                head: v.head,
                right_hind_leg: v.right_hind_leg,
                left_hind_leg: v.left_hind_leg,
                right_front_leg: v.right_front_leg,
                left_front_leg: v.left_front_leg,
                tail: v.tail,
                top_gills: v.top_gills,
                left_gills: v.left_gills,
                right_gills: v.right_gills,
                body_y: 20.0,
            };
        }
        Self {
            body: [
                p.head_pitch.to_radians(),
                clamp_head_yaw(p.head_yaw).to_radians(),
                0.0,
            ],
            head: [0.0; 3],
            right_hind_leg: [0.0; 3],
            left_hind_leg: [0.0; 3],
            right_front_leg: [0.0; 3],
            left_front_leg: [0.0; 3],
            tail: [0.0; 3],
            top_gills: [0.0; 3],
            left_gills: [0.0; 3],
            right_gills: [0.0; 3],
            body_y: 20.0,
        }
    }

    fn rotations(&self) -> AxolotlRotationValues {
        AxolotlRotationValues {
            body: self.body,
            head: self.head,
            right_hind_leg: self.right_hind_leg,
            left_hind_leg: self.left_hind_leg,
            right_front_leg: self.right_front_leg,
            left_front_leg: self.left_front_leg,
            tail: self.tail,
            top_gills: self.top_gills,
            left_gills: self.left_gills,
            right_gills: self.right_gills,
        }
    }

    /// `AxolotlModel.applyMirrorLegRotations` (`lerpPart` à partir des
    /// rotations gauches déjà mises à jour).
    fn apply_mirror_leg_rotations(&mut self) {
        let hind = self.left_hind_leg;
        self.right_hind_leg =
            lerp_part(self.right_hind_leg, [hind[0], -hind[1], -hind[2]], 0.05);
        let front = self.left_front_leg;
        self.right_front_leg =
            lerp_part(self.right_front_leg, [front[0], -front[1], -front[2]], 0.05);
    }

    fn setup_lay_still_on_ground(&mut self, age: f32, yaw_deg: f32) {
        let f = age * 0.09;
        let f1 = f.sin();
        let f2 = f.cos();
        let f3 = f1 * f1 - 2.0 * f1;
        let f4 = f2 * f2 - 3.0 * f1;
        self.head = lerp_part(self.head, [-0.09 * f3, 0.0, -0.2], 0.05);
        self.tail[1] = rot_lerp(0.05, self.tail[1], -0.1 + 0.1 * f3);
        self.top_gills[0] = rot_lerp(0.05, self.top_gills[0], 0.6 + 0.05 * f4);
        self.left_gills[1] = rot_lerp(0.05, self.left_gills[1], -self.top_gills[0]);
        self.right_gills[1] = rot_lerp(0.05, self.right_gills[1], -self.left_gills[1]);
        self.left_hind_leg = lerp_part(self.left_hind_leg, [1.1, 1.0, 0.0], 0.05);
        self.left_front_leg = lerp_part(self.left_front_leg, [0.8, 2.3, -0.5], 0.05);
        self.apply_mirror_leg_rotations();
        self.body[0] = rot_lerp(0.2, self.body[0], 0.0);
        self.body[1] = rot_lerp(0.05, self.body[1], yaw_deg.to_radians());
        self.body[2] = rot_lerp(0.05, self.body[2], 0.0);
    }

    fn setup_ground_crawling(&mut self, age: f32, yaw_deg: f32) {
        let f = age * 0.11;
        let f1 = f.cos();
        let f2 = (f1 * f1 - 2.0 * f1) / 5.0;
        let f3 = 0.7 * f1;
        self.head = lerp_part(self.head, [0.0, 0.09 * f1, 0.0], 0.05);
        self.tail[1] = rot_lerp(0.05, self.tail[1], self.head[1]);
        self.top_gills[0] =
            rot_lerp(0.05, self.top_gills[0], 0.6 - 0.08 * (f1 * f1 + 2.0 * f.sin()));
        self.left_gills[1] = rot_lerp(0.05, self.left_gills[1], -self.top_gills[0]);
        self.right_gills[1] = rot_lerp(0.05, self.right_gills[1], -self.left_gills[1]);
        self.left_hind_leg =
            lerp_part(self.left_hind_leg, [0.9424779, 1.5 - f2, -0.1], 0.05);
        self.left_front_leg = lerp_part(
            self.left_front_leg,
            [1.0995574, FRAC_PI_2 - f3, 0.0],
            0.05,
        );
        let hind_x = self.left_hind_leg[0];
        self.right_hind_leg =
            lerp_part(self.right_hind_leg, [hind_x, -1.0 - f2, 0.0], 0.05);
        let front_x = self.left_front_leg[0];
        self.right_front_leg =
            lerp_part(self.right_front_leg, [front_x, -FRAC_PI_2 - f3, 0.0], 0.05);
        self.body[0] = rot_lerp(0.2, self.body[0], 0.0);
        self.body[1] = rot_lerp(0.05, self.body[1], yaw_deg.to_radians());
        self.body[2] = rot_lerp(0.05, self.body[2], 0.0);
    }

    fn setup_water_hovering(&mut self, age: f32) {
        let f = age * 0.075;
        let f1 = f.cos();
        let f2 = f.sin() * 0.15;
        self.body[0] = rot_lerp(0.05, self.body[0], -0.15 + 0.075 * f1);
        self.body_y -= f2;
        self.head[0] = rot_lerp(0.05, self.head[0], -self.body[0]);
        self.top_gills[0] = rot_lerp(0.05, self.top_gills[0], 0.2 * f1);
        self.left_gills[1] = rot_lerp(0.05, self.left_gills[1], -0.3 * f1 - 0.19);
        self.right_gills[1] = rot_lerp(0.05, self.right_gills[1], -self.left_gills[1]);
        self.left_hind_leg = lerp_part(
            self.left_hind_leg,
            [2.3561945 - f1 * 0.11, 0.47123894, 1.7278761],
            0.05,
        );
        self.left_front_leg = lerp_part(
            self.left_front_leg,
            [FRAC_PI_4 - f1 * 0.2, 2.042035, 0.0],
            0.05,
        );
        self.apply_mirror_leg_rotations();
        self.tail[1] = rot_lerp(0.05, self.tail[1], 0.5 * f1);
        self.head[1] = rot_lerp(0.05, self.head[1], 0.0);
        self.head[2] = rot_lerp(0.05, self.head[2], 0.0);
    }

    fn setup_swimming(&mut self, age: f32, pitch_deg: f32) {
        let f = age * 0.33;
        let f1 = f.sin();
        let f2 = f.cos();
        let f3 = 0.13 * f1;
        self.body[0] = rot_lerp(
            0.1,
            self.body[0],
            pitch_deg.to_radians() + f3,
        );
        self.head[0] = -f3 * 1.8;
        self.body_y -= 0.45 * f2;
        self.top_gills[0] = rot_lerp(0.05, self.top_gills[0], -0.5 * f1 - 0.8);
        self.left_gills[1] = rot_lerp(0.05, self.left_gills[1], 0.3 * f1 + 0.9);
        self.right_gills[1] = rot_lerp(0.05, self.right_gills[1], -self.left_gills[1]);
        self.tail[1] = rot_lerp(0.05, self.tail[1], 0.3 * (f * 0.9).cos());
        self.left_hind_leg =
            lerp_part(self.left_hind_leg, [1.8849558, -0.4 * f1, FRAC_PI_2], 0.05);
        self.left_front_leg = lerp_part(
            self.left_front_leg,
            [1.8849558, -0.2 * f2 - 0.1, FRAC_PI_2],
            0.05,
        );
        self.apply_mirror_leg_rotations();
        self.head[1] = rot_lerp(0.05, self.head[1], 0.0);
        self.head[2] = rot_lerp(0.05, self.head[2], 0.0);
    }

    fn setup_play_dead(&mut self, yaw_deg: f32) {
        self.left_hind_leg =
            lerp_part(self.left_hind_leg, [1.4137167, 1.0995574, FRAC_PI_4], 0.05);
        self.left_front_leg =
            lerp_part(self.left_front_leg, [FRAC_PI_4, 2.042035, 0.0], 0.05);
        self.body[0] = rot_lerp(0.05, self.body[0], -0.15);
        self.body[2] = rot_lerp(0.05, self.body[2], 0.35);
        self.apply_mirror_leg_rotations();
        self.body[1] = rot_lerp(0.05, self.body[1], yaw_deg.to_radians());
        self.head = lerp_part(self.head, [0.0; 3], 0.05);
        self.tail[1] = rot_lerp(0.05, self.tail[1], 0.0);
        self.top_gills = lerp_part(self.top_gills, [0.0; 3], 0.05);
        self.left_gills = lerp_part(self.left_gills, [0.0; 3], 0.05);
        self.right_gills = lerp_part(self.right_gills, [0.0; 3], 0.05);
    }
}

/// `AxolotlModel.setupAnim` complet pour l'état et la mémoire fournis.
fn setup_pose(p: &AnimParams, state: &EntityAnimationState) -> Pose {
    let mut pose = Pose::initial(p, state.axolotl_rotation_values);
    let yaw_deg = clamp_head_yaw(p.head_yaw);
    let flag = p.limb_swing_amount > 1.0e-5 || state.axolotl_turning;
    if state.axolotl_playing_dead {
        pose.setup_play_dead(yaw_deg);
    } else if state.in_water {
        if flag {
            pose.setup_swimming(state.age_in_ticks, p.head_pitch);
        } else {
            pose.setup_water_hovering(state.age_in_ticks);
        }
    } else if state.on_ground {
        if flag {
            pose.setup_ground_crawling(state.age_in_ticks, yaw_deg);
        } else {
            pose.setup_lay_still_on_ground(state.age_in_ticks, yaw_deg);
        }
    }
    pose
}

/// `AxolotlModel.setupAnim` étendu : machine à états, lerps et translation
/// `body.y`. `EntityAnimationState::axolotl_rotation_values` porte les
/// rotations du tick précédent (`None` = première frame).
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let pose = setup_pose(p, state);
    let rotation = match name {
        "body" => Some(pose.body),
        "head" => Some(pose.head),
        "right_hind_leg" => Some(pose.right_hind_leg),
        "left_hind_leg" => Some(pose.left_hind_leg),
        "right_front_leg" => Some(pose.right_front_leg),
        "left_front_leg" => Some(pose.left_front_leg),
        "tail" => Some(pose.tail),
        "top_gills" => Some(pose.top_gills),
        "left_gills" => Some(pose.left_gills),
        "right_gills" => Some(pose.right_gills),
        _ => None,
    };
    let mut out = PartPose::rotation_only(rotation.unwrap_or(base));
    if name == "body" {
        out.offset[1] = pose.body_y - 20.0;
    }
    out
}

/// `AxolotlModel.saveAnimationValues` : rotations finales à réinjecter dans
/// `EntityAnimationState::axolotl_rotation_values` pour le tick suivant
/// (mémoire `LerpingModel.getModelRotationValues`).
pub fn save_rotation_values(
    p: &AnimParams,
    state: &EntityAnimationState,
) -> AxolotlRotationValues {
    setup_pose(p, state).rotations()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cubes_rec(part: &ModelPart) -> usize {
        part.cubes.len()
            + part
                .children
                .iter()
                .map(|(_, c)| cubes_rec(c))
                .sum::<usize>()
    }

    /// 11 boîtes, pivots des branchies/pattes/queue et gonflement 0.001.
    #[test]
    fn boites_axolotl_vanilla() {
        let m = build();
        assert_eq!(m.children.len(), 1, "corps unique enfant de la racine");
        assert_eq!(cubes_rec(&m), 11, "11 boîtes Vanilla");

        let body = m.get("body").unwrap();
        assert_eq!(body.origin, [0.0, 20.0, 5.0]);
        assert_eq!(body.cubes.len(), 2);
        assert_eq!(body.cubes[0].tex_offs, [0, 11]);
        assert_eq!(body.cubes[0].min, [-4.0, -2.0, -9.0]);
        assert_eq!(body.cubes[0].max, [4.0, 2.0, 1.0]);
        assert_eq!(body.cubes[1].tex_offs, [2, 17]);
        assert_eq!(body.cubes[1].size(), [0.0, 5.0, 9.0]);

        let head = body.get("head").unwrap();
        assert_eq!(head.origin, [0.0, 0.0, -9.0]);
        assert_eq!(head.cubes[0].tex_offs, [0, 1]);
        assert!((head.cubes[0].inflate - 0.001).abs() < 1e-9);

        let top = head.get("top_gills").unwrap();
        assert_eq!(top.origin, [0.0, -3.0, -1.0]);
        assert_eq!(top.cubes[0].tex_offs, [3, 37]);
        assert_eq!(top.cubes[0].size(), [8.0, 3.0, 0.0]);
        let left = head.get("left_gills").unwrap();
        assert_eq!(left.origin, [-4.0, 0.0, -1.0]);
        assert_eq!(left.cubes[0].tex_offs, [0, 40]);
        assert_eq!(left.cubes[0].size(), [3.0, 7.0, 0.0]);
        let right = head.get("right_gills").unwrap();
        assert_eq!(right.origin, [4.0, 0.0, -1.0]);
        assert_eq!(right.cubes[0].tex_offs, [11, 40]);

        assert_eq!(
            body.get("right_hind_leg").unwrap().origin,
            [-3.5, 1.0, -1.0]
        );
        assert_eq!(body.get("left_hind_leg").unwrap().origin, [3.5, 1.0, -1.0]);
        assert_eq!(
            body.get("right_front_leg").unwrap().origin,
            [-3.5, 1.0, -8.0]
        );
        assert_eq!(body.get("left_front_leg").unwrap().origin, [3.5, 1.0, -8.0]);
        assert_eq!(
            body.get("right_hind_leg").unwrap().cubes[0].min,
            [-2.0, 0.0, 0.0]
        );
        assert_eq!(
            body.get("left_hind_leg").unwrap().cubes[0].min,
            [-1.0, 0.0, 0.0]
        );
        assert_eq!(
            body.get("right_hind_leg").unwrap().cubes[0].tex_offs,
            [2, 13]
        );

        let tail = body.get("tail").unwrap();
        assert_eq!(tail.origin, [0.0, 0.0, 1.0]);
        assert_eq!(tail.cubes[0].tex_offs, [2, 19]);
        assert_eq!(tail.cubes[0].size(), [0.0, 5.0, 12.0]);
    }

    /// `LayerDefinition.create(mesh, 64, 64)`.
    #[test]
    fn texture_64x64() {
        assert_eq!(tex_size(), [64, 64]);
    }

    /// Valeurs initiales : corps orienté par le regard, autres parties au repos.
    #[test]
    fn animation_valeurs_initiales() {
        let p = AnimParams {
            limb_swing: 0.3,
            limb_swing_amount: 0.8,
            head_yaw: 45.0,
            head_pitch: -10.0,
        };
        let body = part_rotation("body", [0.0; 3], &p);
        assert!((body[0] - (-10.0f32).to_radians()).abs() < 1e-6);
        assert!((body[1] - 45.0f32.to_radians()).abs() < 1e-6);
        assert_eq!(part_rotation("tail", [0.0; 3], &p), [0.0; 3]);
        assert_eq!(
            part_rotation("top_gills", [0.1, 0.2, 0.3], &p),
            [0.1, 0.2, 0.3]
        );
        let mut m = build();
        animate(&mut m, &p);
        let posed = m.get("body").unwrap();
        assert!((posed.rotation[0] + 10.0).abs() < 1e-6);
    }

    fn anim_params(yaw: f32, pitch: f32, amount: f32) -> AnimParams {
        AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: amount,
            head_yaw: yaw,
            head_pitch: pitch,
        }
    }

    /// Première frame hors eau/sol : valeurs initiales exactes, aucune
    /// translation ; le corps garde `body = (headPitch, headYaw, 0)`.
    #[test]
    fn setup_anim_premiere_frame() {
        let p = anim_params(30.0, -10.0, 0.0);
        let state = EntityAnimationState::default();
        let body = part_pose_ext("body", [0.0; 3], &p, &state);
        assert!((body.rotation[0] - (-10.0f32).to_radians()).abs() < 1e-6);
        assert!((body.rotation[1] - 30.0f32.to_radians()).abs() < 1e-6);
        assert_eq!(body.rotation[2], 0.0);
        assert_eq!(body.offset, [0.0; 3]);
        for name in [
            "head",
            "right_hind_leg",
            "left_hind_leg",
            "right_front_leg",
            "left_front_leg",
            "tail",
            "top_gills",
            "left_gills",
            "right_gills",
        ] {
            assert_eq!(
                part_pose_ext(name, [0.0; 3], &p, &state).rotation,
                [0.0; 3],
                "{name}"
            );
        }
        assert_eq!(
            save_rotation_values(&p, &state),
            AxolotlRotationValues {
                body: [(-10.0f32).to_radians(), 30.0f32.to_radians(), 0.0],
                ..AxolotlRotationValues::default()
            }
        );
    }

    /// Mort simulée : cibles lerpées à 0.05 depuis la mémoire précédente,
    /// jambes gauches puis miroir droit (sur les valeurs gauchES mises à jour),
    /// `body.yAw = netHeadYaw`.
    #[test]
    fn setup_anim_play_dead_lerp_et_memoire() {
        let p = anim_params(20.0, 15.0, 0.0);
        let prev = AxolotlRotationValues {
            body: [1.0, 2.0, 3.0],
            head: [0.8, -0.4, 0.2],
            left_hind_leg: [0.5, 0.2, 0.1],
            right_hind_leg: [-0.3, 0.4, -0.2],
            left_front_leg: [-0.6, 0.1, 0.3],
            right_front_leg: [0.2, -0.5, 0.4],
            tail: [0.1, 0.7, -0.1],
            top_gills: [0.3, -0.2, 0.4],
            left_gills: [-0.4, 0.5, 0.2],
            right_gills: [0.6, -0.7, -0.3],
        };
        let state = EntityAnimationState {
            axolotl_playing_dead: true,
            axolotl_rotation_values: Some(prev),
            ..EntityAnimationState::default()
        };
        let lerp = |old: f32, target: f32| old + 0.05 * (target - old);
        // `wrapDegrees` est neutre pour ces écarts (< 180).
        let yaw = 20.0f32.to_radians();
        let body = part_pose_ext("body", [0.0; 3], &p, &state);
        assert!((body.rotation[0] - lerp(1.0, -0.15)).abs() < 1e-6);
        assert!((body.rotation[1] - lerp(2.0, yaw)).abs() < 1e-6);
        assert!((body.rotation[2] - lerp(3.0, 0.35)).abs() < 1e-6);
        assert_eq!(body.offset, [0.0; 3], "la mort simulée ne déplace pas body.y");

        let lh_target = [1.4137167, 1.0995574, FRAC_PI_4];
        let lh: [f32; 3] = std::array::from_fn(|i| lerp(prev.left_hind_leg[i], lh_target[i]));
        let rh_expect: [f32; 3] =
            std::array::from_fn(|i| lerp(prev.right_hind_leg[i], [lh[0], -lh[1], -lh[2]][i]));
        let lf_target = [FRAC_PI_4, 2.042035, 0.0];
        let lf: [f32; 3] = std::array::from_fn(|i| lerp(prev.left_front_leg[i], lf_target[i]));
        let rf_expect: [f32; 3] =
            std::array::from_fn(|i| lerp(prev.right_front_leg[i], [lf[0], -lf[1], -lf[2]][i]));
        for (name, expected) in [
            ("left_hind_leg", lh),
            ("right_hind_leg", rh_expect),
            ("left_front_leg", lf),
            ("right_front_leg", rf_expect),
        ] {
            let got = part_pose_ext(name, [0.0; 3], &p, &state).rotation;
            for i in 0..3 {
                assert!((got[i] - expected[i]).abs() < 1e-6, "{name}[{i}] : {got:?}");
            }
        }
        let head = part_pose_ext("head", [0.0; 3], &p, &state);
        assert_eq!(head.rotation, lerp_part(prev.head, [0.0; 3], 0.05));
        let tail = part_pose_ext("tail", [0.0; 3], &p, &state);
        assert!((tail.rotation[1] - lerp(0.7, 0.0)).abs() < 1e-6);
        assert_eq!(tail.rotation[0], 0.1);
        assert_eq!(tail.rotation[2], -0.1);
        let gills = part_pose_ext("left_gills", [0.0; 3], &p, &state);
        assert_eq!(gills.rotation, lerp_part(prev.left_gills, [0.0; 3], 0.05));

        // Le helper de sauvegarde rend exactement les rotations de toutes les
        // parties (cohérence `ModelPart::getRotationVector`).
        let saved = save_rotation_values(&p, &state);
        assert_eq!(saved.body, body.rotation);
        assert_eq!(saved.head, head.rotation);
        assert_eq!(saved.left_hind_leg, lh);
        assert_eq!(saved.right_front_leg, rf_expect);
    }

    /// Vol stationnaire dans l'eau : `body.xRot` lerpé, `body.y -= sin*.15`,
    /// `head.xRot = -body.xRot` (après lerp), branchies miroir, pattes
    /// miroir ; vérifie aussi la position `body.y` (offset `PartPose`).
    #[test]
    fn setup_anim_water_hovering_et_offset_body() {
        let age = PI / (2.0 * 0.075); // f = π/2 : sin = 1, cos = 0
        let p = anim_params(0.0, 0.0, 0.0);
        let state = EntityAnimationState {
            in_water: true,
            age_in_ticks: age,
            ..EntityAnimationState::default()
        };
        let body = part_pose_ext("body", [0.0; 3], &p, &state);
        let target = -0.15f32; // f1 = cos(π/2) = 0
        assert!((body.rotation[0] - 0.05 * target).abs() < 1e-5);
        assert!((body.offset[1] + 0.15).abs() < 1e-5, "offset = {:?}", body.offset);
        assert_eq!(body.offset[0], 0.0);
        let head = part_pose_ext("head", [0.0; 3], &p, &state);
        assert!((head.rotation[0] - 0.05 * (-body.rotation[0])).abs() < 1e-6);
        let top = part_pose_ext("top_gills", [0.0; 3], &p, &state);
        assert!(top.rotation[0].abs() < 1e-5);
        let left = part_pose_ext("left_gills", [0.0; 3], &p, &state);
        assert!((left.rotation[1] - 0.05 * (-0.19)).abs() < 1e-6);
        let right = part_pose_ext("right_gills", [0.0; 3], &p, &state);
        assert!((right.rotation[1] + 0.05 * left.rotation[1]).abs() < 1e-7);
        let hind = part_pose_ext("left_hind_leg", [0.0; 3], &p, &state);
        assert!((hind.rotation[0] - 0.05 * 2.3561945).abs() < 1e-5);
        assert!((hind.rotation[1] - 0.05 * 0.47123894).abs() < 1e-5);
        assert!((hind.rotation[2] - 0.05 * 1.7278761).abs() < 1e-5);
        let rind = part_pose_ext("right_hind_leg", [0.0; 3], &p, &state);
        assert!((rind.rotation[1] + 0.05 * hind.rotation[1]).abs() < 1e-7);
        assert!((rind.rotation[2] + 0.05 * hind.rotation[2]).abs() < 1e-7);
        let tail = part_pose_ext("tail", [0.0; 3], &p, &state);
        assert!(tail.rotation[1].abs() < 1e-5);
    }

    /// Nage : `flag = limbSwingAmount > 1e-5`, `body.xRot` facteur 0.1,
    /// `head.xRot = -f3*1.8` **assigné directement** (non lerpé), `body.y`
    /// décalé de `-0.45 cos`, pattes à `PI/2`.
    #[test]
    fn setup_anim_swimming_head_direct_et_flag() {
        let p = anim_params(0.0, 10.0, 0.5); // flag via limbSwingAmount
        let prev = AxolotlRotationValues {
            body: [0.0, 0.0, 0.0],
            head: [1.0, 0.7, -0.5],
            ..AxolotlRotationValues::default()
        };
        let state = EntityAnimationState {
            in_water: true,
            age_in_ticks: 0.0, // f = 0 : sin = 0, cos = 1, f3 = 0
            axolotl_rotation_values: Some(prev),
            ..EntityAnimationState::default()
        };
        let body = part_pose_ext("body", [0.0; 3], &p, &state);
        let pitch = 10.0f32.to_radians();
        assert!((body.rotation[0] - 0.1 * pitch).abs() < 1e-6);
        assert!((body.offset[1] + 0.45).abs() < 1e-6);
        let head = part_pose_ext("head", [0.0; 3], &p, &state);
        assert_eq!(head.rotation[0], 0.0, "head.xRot assigné directement");
        assert!((head.rotation[1] - 0.7 * 0.95).abs() < 1e-6);
        assert!((head.rotation[2] + 0.5 * 0.95).abs() < 1e-6);
        let hind = part_pose_ext("left_hind_leg", [0.0; 3], &p, &state);
        assert!((hind.rotation[0] - 0.05 * 1.8849558).abs() < 1e-6);
        assert_eq!(hind.rotation[1], 0.0);
        assert!((hind.rotation[2] - 0.05 * FRAC_PI_2).abs() < 1e-6);
        let front = part_pose_ext("left_front_leg", [0.0; 3], &p, &state);
        assert!((front.rotation[1] - 0.05 * (-0.3)).abs() < 1e-6);
        // `axolotl_turning` seul déclenche aussi la branche nage.
        let turning = EntityAnimationState {
            in_water: true,
            axolotl_turning: true,
            ..EntityAnimationState::default()
        };
        let p_idle = anim_params(0.0, 0.0, 0.0);
        let turning_body = part_pose_ext("body", [0.0; 3], &p_idle, &turning);
        let hovering = EntityAnimationState {
            in_water: true,
            age_in_ticks: 0.0,
            ..EntityAnimationState::default()
        };
        let hovering_body = part_pose_ext("body", [0.0; 3], &p_idle, &hovering);
        // À age = 0 : nage → `body.y -= 0.45*cos(0)` ; vol → `sin(0) = 0`.
        assert!((turning_body.offset[1] + 0.45).abs() < 1e-6);
        assert_eq!(hovering_body.offset[1], 0.0);
    }

    /// Au sol : immobile (`setupLayStillOnGroundAnimation`, `body.xRot`
    /// facteur 0.2) vs en mouvement (`setupGroundCrawlingAnimation`, cibles
    /// des pattes et `rightHind.yRot = -1 - f2`).
    #[test]
    fn setup_anim_sol_immobile_et_reptation() {
        let p = anim_params(12.0, 0.0, 0.0);
        let still = EntityAnimationState {
            on_ground: true,
            age_in_ticks: 0.0,
            ..EntityAnimationState::default()
        };
        let body = part_pose_ext("body", [0.0; 3], &p, &still);
        assert_eq!(body.rotation[0], 0.0);
        // Première frame : `body.yRot` part déjà de `netHeadYaw` (valeur
        // initiale) et la cible est la même → reste `netHeadYaw`.
        assert!((body.rotation[1] - 12.0f32.to_radians()).abs() < 1e-6);
        let head = part_pose_ext("head", [0.0; 3], &p, &still);
        // f = 0 : f1 = 0, f2 = 1, f3 = 0, f4 = 1.
        assert!((head.rotation[0] - 0.0).abs() < 1e-6);
        assert_eq!(head.rotation[1], 0.0);
        assert!((head.rotation[2] - 0.05 * -0.2).abs() < 1e-6);
        let top = part_pose_ext("top_gills", [0.0; 3], &p, &still);
        assert!((top.rotation[0] - 0.05 * 0.65).abs() < 1e-6);
        let left = part_pose_ext("left_gills", [0.0; 3], &p, &still);
        assert!((left.rotation[1] + 0.05 * top.rotation[0]).abs() < 1e-7);
        let hind = part_pose_ext("left_hind_leg", [0.0; 3], &p, &still);
        assert!((hind.rotation[0] - 0.05 * 1.1).abs() < 1e-6);
        assert!((hind.rotation[1] - 0.05 * 1.0).abs() < 1e-6);
        let rind = part_pose_ext("right_hind_leg", [0.0; 3], &p, &still);
        assert!((rind.rotation[0] - 0.05 * hind.rotation[0]).abs() < 1e-7);
        assert!((rind.rotation[1] + 0.05 * hind.rotation[1]).abs() < 1e-7);

        // Reptation : f = 0 → f1 = 1, f2 = (1 - 2)/5 = -0.2, f3 = 0.7.
        let crawl = EntityAnimationState {
            on_ground: true,
            axolotl_turning: true,
            age_in_ticks: 0.0,
            ..EntityAnimationState::default()
        };
        let head_c = part_pose_ext("head", [0.0; 3], &p, &crawl);
        assert!((head_c.rotation[1] - 0.05 * 0.09).abs() < 1e-6);
        let tail_c = part_pose_ext("tail", [0.0; 3], &p, &crawl);
        assert!((tail_c.rotation[1] - 0.05 * head_c.rotation[1]).abs() < 1e-7);
        let top_c = part_pose_ext("top_gills", [0.0; 3], &p, &crawl);
        // 0.6 - 0.08*(1 + 0) = 0.52
        assert!((top_c.rotation[0] - 0.05 * 0.52).abs() < 1e-6);
        let lh = part_pose_ext("left_hind_leg", [0.0; 3], &p, &crawl);
        assert!((lh.rotation[0] - 0.05 * 0.9424779).abs() < 1e-6);
        assert!((lh.rotation[1] - 0.05 * 1.7).abs() < 1e-6);
        assert!((lh.rotation[2] - 0.05 * -0.1).abs() < 1e-6);
        let rh = part_pose_ext("right_hind_leg", [0.0; 3], &p, &crawl);
        assert!((rh.rotation[0] - 0.05 * lh.rotation[0]).abs() < 1e-7);
        assert!((rh.rotation[1] - 0.05 * -0.8).abs() < 1e-6);
        assert_eq!(rh.rotation[2], 0.0);
        let lf = part_pose_ext("left_front_leg", [0.0; 3], &p, &crawl);
        assert!((lf.rotation[1] - 0.05 * (FRAC_PI_2 - 0.7)).abs() < 1e-6);
        let rf = part_pose_ext("right_front_leg", [0.0; 3], &p, &crawl);
        assert!((rf.rotation[0] - 0.05 * lf.rotation[0]).abs() < 1e-7);
        assert!((rf.rotation[1] - 0.05 * (-FRAC_PI_2 - 0.7)).abs() < 1e-6);
    }

    /// Le dispatch `animation::part_pose_ext` route bien `ModelKind::Axolotl`
    /// vers la machine à états (et non vers le chemin générique).
    #[test]
    fn dispatch_animation_axolotl() {
        use crate::render::entity::animation::part_pose_ext as dispatch;
        use crate::render::entity::{EntityRenderData, ModelKind};
        let data = EntityRenderData {
               renderer_scale: [1.0; 3],
            model: ModelKind::Axolotl,
            position: [0.0; 3],
            yaw: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            scale: 1.0,
        };
        let p = AnimParams::from(&data);
        let state = EntityAnimationState {
            in_water: true,
            axolotl_turning: true, // flag → branche nage
            age_in_ticks: 0.0,
            ..EntityAnimationState::default()
        };
        let via_dispatch = dispatch(&data, &state, "body", [0.0; 3]);
        let direct = part_pose_ext("body", [0.0; 3], &p, &state);
        assert_eq!(via_dispatch, direct);
        assert!((via_dispatch.offset[1] + 0.45).abs() < 1e-6);
    }

    /// La mémoire sauvegardée au tick N rapproche la frame N+1 vers la cible :
    /// `old + 0.05*(target - old)` (convergence 9.75 % après deux frames pour
    /// le facteur 0.05).
    #[test]
    fn setup_anim_memoire_converge_vers_cible() {
        let p = anim_params(0.0, 0.0, 0.0);
        let age = PI / (2.0 * 0.075); // cible body.xRot = -0.15, body.y -= 0.15
        let mut state = EntityAnimationState {
            in_water: true,
            age_in_ticks: age,
            ..EntityAnimationState::default()
        };
        let first = save_rotation_values(&p, &state);
        let expected_target = -0.15f32;
        assert!((first.body[0] - 0.05 * expected_target).abs() < 1e-5);
        state.axolotl_rotation_values = Some(first);
        let second = save_rotation_values(&p, &state);
        let expected = first.body[0]
            + 0.05 * (expected_target - first.body[0]);
        assert!((second.body[0] - expected).abs() < 1e-5);
        assert!(
            (second.body[0] - expected_target).abs()
                < (first.body[0] - expected_target).abs(),
            "la mémoire rapproche de la cible"
        );
        let body = part_pose_ext("body", [0.0; 3], &p, &state);
        // L'offset `body.y` n'est pas mémorisé : il est recalculé à chaque
        // frame depuis la base 20.
        assert!((body.offset[1] + 0.15).abs() < 1e-5);
    }


    /// Helper public `axolotl_save_rotation_values` : lit les données de
    /// rendu (`AnimParams`), applique `setupAnim` avec la mémoire fournie et
    /// renvoie les rotations à réinjecter dans `Mob::axolotl_render_values`.
    #[test]
    fn helper_rendu_sauvegarde_la_memoire_axolotl() {
        use super::super::axolotl_save_rotation_values;
        use crate::render::entity::{EntityRenderData, ModelKind};
        let data = EntityRenderData {
            renderer_scale: [1.0; 3],
            model: ModelKind::Axolotl,
            position: [0.0; 3],
            yaw: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            scale: 1.0,
        };
        let mut state = EntityAnimationState {
            in_water: true,
            age_in_ticks: 0.0,
            ..EntityAnimationState::default()
        };
        let first = axolotl_save_rotation_values(&data, &state).expect("axolotl");
        state.axolotl_rotation_values = Some(first);
        let second = axolotl_save_rotation_values(&data, &state).expect("axolotl");
        assert_ne!(first, second, "la mémoire est relue à la frame suivante");
        let other = EntityRenderData { model: ModelKind::Cow, ..data };
        assert!(axolotl_save_rotation_values(&other, &state).is_none());
    }
}
