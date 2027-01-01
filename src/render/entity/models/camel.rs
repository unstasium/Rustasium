// render/entity/models/camel.rs - Famille `CamelModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.CamelModel` — kinds `ModelKind::Camel`
// (`LayerDefinition.create(mesh, 128, 128)`).
//
//   `createBodyLayer` (lignes 40-58), `CubeDeformation(0.1F)` :
//     body          texOffs(0, 25)   box(-7.5, -12, -23.5, 15, 12, 27)  pivot (0, 4, 9.5)
//     hump          texOffs(74, 0)   box(-4.5, -5, -5.5, 9, 5, 11)      pivot (0, -12, -10)
//     tail          texOffs(122, 0)  box(-1.5, 0, 0, 3, 14, 0)          pivot (0, -9, 3.5)
//     head          texOffs(60, 24)  box(-3.5, -7, -15, 7, 8, 19)
//                   texOffs(21, 0)   box(-3.5, -21, -15, 7, 14, 7)
//                   texOffs(50, 0)   box(-2.5, -21, -21, 5, 5, 6)       pivot (0, -3, -19.5)
//     left_ear      texOffs(45, 0)   box(-0.5, 0.5, -1, 3, 1, 2)        pivot (3, -21, -9.5)
//     right_ear     texOffs(67, 0)   box(-2.5, 0.5, -1, 3, 1, 2)        pivot (-3, -21, -9.5)
//     reins         texOffs(98, 42)  box(3.51, -18, -17, 0, 7, 15)
//                   texOffs(84, 57)  box(-3.5, -18, -2, 7, 7, 0)
//                   texOffs(98, 42)  box(-3.51, -18, -17, 0, 7, 15)      pivot (0, 0, 0)
//     bridle        texOffs(60, 87)  box(-3.5, -7, -15, 7, 8, 19) gonflé 0.1
//                   texOffs(21, 64)  box(-3.5, -21, -15, 7, 14, 7) gonflé 0.1
//                   texOffs(50, 64)  box(-2.5, -21, -21, 5, 5, 6) gonflé 0.1
//                   texOffs(74, 70)  box(2.5, -19, -18, 1, 2, 2)
//                   texOffs(74, 70)  box(-3.5, -19, -18, 1, 2, 2) miroir
//     saddle        texOffs(74, 64)  box(-4.5, -17, -15.5, 9, 5, 11) gonflé 0.1
//                   texOffs(92, 114) box(-3.5, -20, -15.5, 7, 3, 11) gonflé 0.1
//                   texOffs(0, 89)   box(-7.5, -12, -23.5, 15, 12, 27) gonflé 0.1
//     pattes        texOffs(58/94/0/0, 16/16/0/26) box(-2.5, 2, -2.5, 5, 21, 5) :
//                   left_hind (4.9, 1, 9.5)  right_hind (-4.9, 1, 9.5)
//                   left_front (4.9, 1, -10.5) right_front (-4.9, 1, -10.5)
//
// `setupAnim` (lignes 60-97) :
//   - `applyHeadRotation` : lacet écrêté ±30°, tangage −25°..45° (+ relèvement
//     `45·(jumpCooldown − partial)/55` borné −25..70 si `getJumpCooldown() > 0`) ;
//   - `animateWalk(CAMEL_WALK, limbSwing, limbSwingAmount, 2.0, 2.5)` : toutes
//     les canaux (rotation/position) via `KeyframeAnimations` ; la phase 0..1
//     perd le nombre de cycles écoulés (écart hérité) ;
//   - animations d'état (`CAMEL_SIT`, `CAMEL_SIT_POSE`, `CAMEL_STANDUP`,
//     `CAMEL_IDLE`, `CAMEL_DASH`) portées par [`part_pose_ext`] via
//     `EntityAnimationState::{camel_sit_ticks, camel_sit_pose_ticks,
//     camel_standup_ticks, camel_idle_ticks, camel_dash_ticks}` (ticks écoulés,
//     `Option` = `AnimationState.isStarted`) ;
//   - `toggleInvisibleParts` (selle/bride visibles si `saddled`, rênes si
//     `vehicle && saddled`) porté par `PartPose.visible`.
// Le chemin historique `part_rotation` reste `CAMEL_WALK` (rotations seules).
//
// `limbSwing` brut (non modulo) : `EntityAnimationState::limb_swing_raw`
// alimenté par `Mob::render_visuals_at` ; `animateWalk` calcule ainsi
// `(long)(limbSwing × 50 × speed)` ms modulo la durée, exactement comme
// `HierarchicalModel.animateWalk`. Le chemin historique sans état
// (`part_rotation`) reconstruit `limb_swing × 2π / 0.6662` modulo un cycle.
// Les ticks d'état camel, `saddled`/`vehicle` viennent de `Mob::render_visuals`
// (le RNG client de l'idle est un flux dédié dans `CamelState`).
//
// Convention du dépôt : `part_rotation` renvoie les valeurs de `setupAnim` en
// **radians** (angles Java conservés).
use super::{apply_pose, animation_defs as anim, raw_limb_swing, AnimParams};
use crate::render::entity::animation::{sample_bone, AnimationDef, EntityAnimationState};
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::TAU;

/// Un keyframe de rotation : timestamp (secondes), `degreeVec` (degrés) et
/// interpolation appliquée au segment **suivant** (`KeyframeAnimations.animate`
/// échantillonne avec `keyframe1.interpolation()`, le keyframe d'arrivée).
#[derive(Clone, Copy)]
struct Keyframe {
    t: f32,
    v: [f32; 3],
    catmullrom: bool,
}

const WALK_LENGTH: f32 = 1.5;
const WALK_SPEED: f32 = 2.0;
const WALK_SCALE: f32 = 2.5;

const CAMEL_WALK_ROOT: [Keyframe; 3] = [
    Keyframe {
        t: 0.0,
        v: [0.0, 0.0, 2.5],
        catmullrom: true,
    },
    Keyframe {
        t: 1.0,
        v: [0.0, 0.0, -2.5],
        catmullrom: true,
    },
    Keyframe {
        t: 1.5,
        v: [0.0, 0.0, 2.5],
        catmullrom: true,
    },
];
const CAMEL_WALK_HEAD: [Keyframe; 5] = [
    Keyframe {
        t: 0.0,
        v: [2.5, 0.0, 0.0],
        catmullrom: true,
    },
    Keyframe {
        t: 0.375,
        v: [-2.5, 0.0, 0.0],
        catmullrom: true,
    },
    Keyframe {
        t: 0.75,
        v: [2.5, 0.0, 0.0],
        catmullrom: true,
    },
    Keyframe {
        t: 1.125,
        v: [-2.5, 0.0, 0.0],
        catmullrom: true,
    },
    Keyframe {
        t: 1.5,
        v: [2.5, 0.0, 0.0],
        catmullrom: true,
    },
];
const CAMEL_WALK_RIGHT_FRONT_LEG: [Keyframe; 3] = [
    Keyframe {
        t: 0.0,
        v: [22.5, 0.0, 0.0],
        catmullrom: true,
    },
    Keyframe {
        t: 0.75,
        v: [-22.5, 0.0, 0.0],
        catmullrom: true,
    },
    Keyframe {
        t: 1.5,
        v: [22.5, 0.0, 0.0],
        catmullrom: true,
    },
];
const CAMEL_WALK_LEFT_FRONT_LEG: [Keyframe; 3] = [
    Keyframe {
        t: 0.0,
        v: [-22.5, 0.0, 0.0],
        catmullrom: true,
    },
    Keyframe {
        t: 0.75,
        v: [22.5, 0.0, 0.0],
        catmullrom: true,
    },
    Keyframe {
        t: 1.5,
        v: [-22.5, 0.0, 0.0],
        catmullrom: true,
    },
];
const CAMEL_WALK_LEFT_HIND_LEG: [Keyframe; 4] = [
    Keyframe {
        t: 0.0,
        v: [-20.4, 0.0, 0.0],
        catmullrom: true,
    },
    Keyframe {
        t: 0.75,
        v: [22.5, 0.0, 0.0],
        catmullrom: true,
    },
    Keyframe {
        t: 1.375,
        v: [-22.5, 0.0, 0.0],
        catmullrom: false,
    },
    Keyframe {
        t: 1.5,
        v: [-20.4, 0.0, 0.0],
        catmullrom: false,
    },
];
const CAMEL_WALK_RIGHT_HIND_LEG: [Keyframe; 3] = [
    Keyframe {
        t: 0.0,
        v: [22.5, 0.0, 0.0],
        catmullrom: true,
    },
    Keyframe {
        t: 0.625,
        v: [-22.5, 0.0, 0.0],
        catmullrom: true,
    },
    Keyframe {
        t: 1.5,
        v: [22.5, 0.0, 0.0],
        catmullrom: true,
    },
];
const CAMEL_WALK_LEFT_EAR: [Keyframe; 5] = [
    Keyframe {
        t: 0.0,
        v: [0.0, 0.0, 0.0],
        catmullrom: true,
    },
    Keyframe {
        t: 0.375,
        v: [0.0, 0.0, -22.5],
        catmullrom: true,
    },
    Keyframe {
        t: 0.75,
        v: [0.0, 0.0, 0.0],
        catmullrom: true,
    },
    Keyframe {
        t: 1.125,
        v: [0.0, 0.0, -22.5],
        catmullrom: true,
    },
    Keyframe {
        t: 1.5,
        v: [0.0, 0.0, 0.0],
        catmullrom: true,
    },
];
const CAMEL_WALK_RIGHT_EAR: [Keyframe; 5] = [
    Keyframe {
        t: 0.0,
        v: [0.0, 0.0, 0.0],
        catmullrom: true,
    },
    Keyframe {
        t: 0.375,
        v: [0.0, 0.0, 22.5],
        catmullrom: true,
    },
    Keyframe {
        t: 0.75,
        v: [0.0, 0.0, 0.0],
        catmullrom: true,
    },
    Keyframe {
        t: 1.125,
        v: [0.0, 0.0, 22.5],
        catmullrom: true,
    },
    Keyframe {
        t: 1.5,
        v: [0.0, 0.0, 0.0],
        catmullrom: true,
    },
];
const CAMEL_WALK_TAIL: [Keyframe; 3] = [
    Keyframe {
        t: 0.0,
        v: [15.94102, -8.42106, 20.94102],
        catmullrom: true,
    },
    Keyframe {
        t: 0.75,
        v: [15.94102, 8.42106, -20.94102],
        catmullrom: true,
    },
    Keyframe {
        t: 1.5,
        v: [15.94102, -8.42106, 20.94102],
        catmullrom: true,
    },
];

/// `Mth.catmullrom(delta, p0, p1, p2, p3)`.
fn catmullrom(delta: f32, p0: f32, p1: f32, p2: f32, p3: f32) -> f32 {
    0.5 * (2.0 * p1
        + (p2 - p0) * delta
        + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * delta * delta
        + (3.0 * p1 - p0 - 3.0 * p2 + p3) * delta * delta * delta)
}

/// `KeyframeAnimations.animate` : échantillonne une chaîne à `t` (secondes),
/// multiplie par `scale` (`animateWalk`) et convertit `degreeVec` en radians.
fn sample(kfs: &[Keyframe], t: f32, scale: f32) -> [f32; 3] {
    // `Mth.binarySearch(0, len, f <= kf[i].timestamp) - 1`, borné à ≥ 0.
    let insertion = kfs.iter().position(|k| t <= k.t).unwrap_or(kfs.len());
    let i = insertion.saturating_sub(1);
    let j = (i + 1).min(kfs.len() - 1);
    let (k0, k1) = (&kfs[i], &kfs[j]);
    let f2 = if j != i {
        ((t - k0.t) / (k1.t - k0.t)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mut out = [0.0f32; 3];
    for c in 0..3 {
        let v = if k1.catmullrom {
            catmullrom(
                f2,
                kfs[i.saturating_sub(1)].v[c],
                k0.v[c],
                k1.v[c],
                kfs[(j + 1).min(kfs.len() - 1)].v[c],
            )
        } else {
            k0.v[c] + (k1.v[c] - k0.v[c]) * f2
        };
        out[c] = v * scale;
    }
    [
        out[0].to_radians(),
        out[1].to_radians(),
        out[2].to_radians(),
    ]
}

/// `HierarchicalModel.animateWalk` : `i = (long)(limbSwing · 50 · speed)` ms,
/// temps `i/1000` s modulo la durée (définitions en boucle). `limbSwing` brut
/// vient de `EntityAnimationState::limb_swing_raw` (position non modulo) ; le
/// chemin `part_rotation` sans état le reconstruit depuis la phase 0..1.
fn walk_elapsed(p: &AnimParams, state: &EntityAnimationState, speed: f32, length: f32) -> f32 {
    let limb_swing = raw_limb_swing(p, state.limb_swing_raw);
    let ms = (limb_swing * 50.0 * speed) as i64;
    (ms as f32 / 1000.0) % length
}

/// `CamelModel.createBodyLayer`.
pub fn build() -> ModelPart {
    let leg = |origin: [f32; 3], tex: [i32; 2]| {
        ModelPart::new(origin).add_box(tex, [-2.5, 2.0, -2.5], [5.0, 21.0, 5.0])
    };

    let head = ModelPart::new([0.0, -3.0, -19.5])
        .add_box([60, 24], [-3.5, -7.0, -15.0], [7.0, 8.0, 19.0])
        .add_box([21, 0], [-3.5, -21.0, -15.0], [7.0, 14.0, 7.0])
        .add_box([50, 0], [-2.5, -21.0, -21.0], [5.0, 5.0, 6.0])
        .child(
            "left_ear",
            ModelPart::new([3.0, -21.0, -9.5]).add_box([45, 0], [-0.5, 0.5, -1.0], [3.0, 1.0, 2.0]),
        )
        .child(
            "right_ear",
            ModelPart::new([-3.0, -21.0, -9.5]).add_box(
                [67, 0],
                [-2.5, 0.5, -1.0],
                [3.0, 1.0, 2.0],
            ),
        )
        .child(
            "reins",
            ModelPart::new([0.0, 0.0, 0.0])
                .add_box([98, 42], [3.51, -18.0, -17.0], [0.0, 7.0, 15.0])
                .add_box([84, 57], [-3.5, -18.0, -2.0], [7.0, 7.0, 0.0])
                .add_box([98, 42], [-3.51, -18.0, -17.0], [0.0, 7.0, 15.0]),
        )
        .child(
            "bridle",
            ModelPart::new([0.0, 0.0, 0.0])
                .add_box_inflated([60, 87], [-3.5, -7.0, -15.0], [7.0, 8.0, 19.0], 0.1)
                .add_box_inflated([21, 64], [-3.5, -21.0, -15.0], [7.0, 14.0, 7.0], 0.1)
                .add_box_inflated([50, 64], [-2.5, -21.0, -21.0], [5.0, 5.0, 6.0], 0.1)
                .add_box([74, 70], [2.5, -19.0, -18.0], [1.0, 2.0, 2.0])
                .add_box_mirrored([74, 70], [-3.5, -19.0, -18.0], [1.0, 2.0, 2.0]),
        );

    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "body",
            ModelPart::new([0.0, 4.0, 9.5])
                .add_box([0, 25], [-7.5, -12.0, -23.5], [15.0, 12.0, 27.0])
                .child(
                    "hump",
                    ModelPart::new([0.0, -12.0, -10.0]).add_box(
                        [74, 0],
                        [-4.5, -5.0, -5.5],
                        [9.0, 5.0, 11.0],
                    ),
                )
                .child(
                    "tail",
                    ModelPart::new([0.0, -9.0, 3.5]).add_box(
                        [122, 0],
                        [-1.5, 0.0, 0.0],
                        [3.0, 14.0, 0.0],
                    ),
                )
                .child("head", head)
                .child(
                    "saddle",
                    ModelPart::new([0.0, 0.0, 0.0])
                        .add_box_inflated([74, 64], [-4.5, -17.0, -15.5], [9.0, 5.0, 11.0], 0.1)
                        .add_box_inflated([92, 114], [-3.5, -20.0, -15.5], [7.0, 3.0, 11.0], 0.1)
                        .add_box_inflated([0, 89], [-7.5, -12.0, -23.5], [15.0, 12.0, 27.0], 0.1),
                ),
        )
        .child("left_hind_leg", leg([4.9, 1.0, 9.5], [58, 16]))
        .child("right_hind_leg", leg([-4.9, 1.0, 9.5], [94, 16]))
        .child("left_front_leg", leg([4.9, 1.0, -10.5], [0, 0]))
        .child("right_front_leg", leg([-4.9, 1.0, -10.5], [0, 26]))
}

/// `LayerDefinition.create(mesh, 128, 128)`.
pub fn tex_size() -> [u32; 2] {
    [128, 128]
}

/// `setupAnim` : `applyHeadRotation` (lacet ±30°, tangage −25°..45°) puis
/// `animateWalk(CAMEL_WALK)` ; la racine Java (« root ») est la racine du
/// modèle, nommée `""` par `apply_pose`.
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    let state = EntityAnimationState {
        limb_swing_raw: p.limb_swing * TAU / 0.6662,
        ..EntityAnimationState::default()
    };
    let t = walk_elapsed(p, &state, WALK_SPEED, WALK_LENGTH);
    let scale = (p.limb_swing_amount * WALK_SCALE).min(1.0);
    let walk = |kfs: &[Keyframe]| sample(kfs, t, scale);

    match name {
        // `getAnyDescendantWithName("root")` renvoie la racine du modèle.
        "" => walk(&CAMEL_WALK_ROOT),
        "head" => {
            // `applyHeadRotation` : bornes Vanilla (degrés → radians), puis
            // `offsetRotation` de `animateWalk` (ajout).
            let yaw = p.head_yaw.clamp(-30.0, 30.0).to_radians();
            let pitch = p.head_pitch.clamp(-25.0, 45.0).to_radians();
            let w = walk(&CAMEL_WALK_HEAD);
            [pitch + w[0], yaw, 0.0]
        }
        "right_front_leg" => walk(&CAMEL_WALK_RIGHT_FRONT_LEG),
        "left_front_leg" => walk(&CAMEL_WALK_LEFT_FRONT_LEG),
        "right_hind_leg" => walk(&CAMEL_WALK_RIGHT_HIND_LEG),
        "left_hind_leg" => walk(&CAMEL_WALK_LEFT_HIND_LEG),
        "left_ear" => walk(&CAMEL_WALK_LEFT_EAR),
        "right_ear" => walk(&CAMEL_WALK_RIGHT_EAR),
        "tail" => walk(&CAMEL_WALK_TAIL),
        // `hump`, `body`, `saddle`, `reins`, `bridle` : non animés par
        // `CAMEL_WALK` (les animations d'état ne sont pas exposées).
        _ => base,
    }
}

/// Applique un `AnimationDef` à la pose de la partie `name` (mappe la racine
/// Java `"root"` sur la partie vide `""`).
fn apply_def(
    pose: &mut PartPose,
    name: &str,
    def: &AnimationDef,
    seconds: f32,
    weight: f32,
    looping: bool,
) {
    let bone = if name.is_empty() { "root" } else { name };
    let mut t = seconds;
    if looping && def.length > 0.0 {
        t %= def.length;
    }
    let offset = sample_bone(def, bone, t);
    for i in 0..3 {
        pose.rotation[i] += offset.rotation[i] * weight;
        pose.offset[i] += offset.position[i] * weight;
        pose.scale[i] += offset.scale[i] * weight;
    }
}

/// `CamelModel.setupAnim` complet (tête, visibilités, marche et états).
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let mut pose = PartPose::rotation_only(base);

    // `applyHeadRotation`.
    if name == "head" {
        let yaw = p.head_yaw.clamp(-30.0, 30.0).to_radians();
        let mut pitch_deg = p.head_pitch.clamp(-25.0, 45.0);
        if state.camel_jump_cooldown > 0.0 {
            let f = state.partial_tick;
            let f1 = 45.0 * (state.camel_jump_cooldown - f) / 55.0;
            pitch_deg = (pitch_deg + f1).clamp(-25.0, 70.0);
        }
        pose.rotation = [pitch_deg.to_radians(), yaw, base[2]];
    }

    // `toggleInvisibleParts`.
    match name {
        "saddle" | "bridle" => pose.visible = state.saddled,
        "reins" => pose.visible = state.vehicle && state.saddled,
        _ => {}
    }

    // `animateWalk(CAMEL_WALK, ..., 2.0, 2.5)`.
    let walk_t = walk_elapsed(p, state, WALK_SPEED, WALK_LENGTH);
    let walk_weight = (p.limb_swing_amount * WALK_SCALE).min(1.0);
    apply_def(&mut pose, name, &anim::CAMEL_WALK, walk_t, walk_weight, false);

    // `animate(state, def, age)` : ordre Java.
    let apply_opt = |pose: &mut PartPose, ticks: Option<f32>, def: &AnimationDef, looping: bool| {
        if let Some(ticks) = ticks {
            apply_def(pose, name, def, ticks / 20.0, 1.0, looping);
        }
    };
    apply_opt(&mut pose, state.camel_sit_ticks, &anim::CAMEL_SIT, false);
    apply_opt(&mut pose, state.camel_sit_pose_ticks, &anim::CAMEL_SIT_POSE, false);
    apply_opt(&mut pose, state.camel_standup_ticks, &anim::CAMEL_STANDUP, false);
    apply_opt(&mut pose, state.camel_idle_ticks, &anim::CAMEL_IDLE, false);
    apply_opt(&mut pose, state.camel_dash_ticks, &anim::CAMEL_DASH, true);

    pose
}

/// `setupAnim` : applique `part_rotation` aux parties d'un modèle cloné.
pub fn animate(model: &mut ModelPart, p: &AnimParams) {
    apply_pose(model, &|name, base| part_rotation(name, base, p));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(part: &ModelPart) -> usize {
        part.cubes.len() + part.children.iter().map(|(_, c)| count(c)).sum::<usize>()
    }

    /// Boîtes, pivots, gonflements et miroir exacts (`CamelModel` lignes 44-56) :
    /// 23 cubes.
    #[test]
    fn boites_chameau_vanilla() {
        let m = build();
        assert_eq!(tex_size(), [128, 128]);

        let body = m.get("body").unwrap();
        assert_eq!(body.origin, [0.0, 4.0, 9.5]);
        assert_eq!(body.cubes[0].tex_offs, [0, 25]);
        assert_eq!(body.cubes[0].min, [-7.5, -12.0, -23.5]);
        assert_eq!(body.cubes[0].max, [7.5, 0.0, 3.5]);

        let hump = body.get("hump").unwrap();
        assert_eq!(hump.origin, [0.0, -12.0, -10.0]);
        assert_eq!(hump.cubes[0].tex_offs, [74, 0]);
        assert_eq!(hump.cubes[0].max, [4.5, 0.0, 5.5]);

        let tail = body.get("tail").unwrap();
        assert_eq!(tail.origin, [0.0, -9.0, 3.5]);
        assert_eq!(tail.cubes[0].tex_offs, [122, 0]);
        assert_eq!(tail.cubes[0].max, [1.5, 14.0, 0.0]);

        let head = body.get("head").unwrap();
        assert_eq!(head.origin, [0.0, -3.0, -19.5]);
        assert_eq!(head.cubes.len(), 3);
        assert_eq!(head.cubes[0].tex_offs, [60, 24]);
        assert_eq!(head.cubes[0].min, [-3.5, -7.0, -15.0]);
        assert_eq!(head.cubes[1].tex_offs, [21, 0]);
        assert_eq!(head.cubes[1].min, [-3.5, -21.0, -15.0]);
        assert_eq!(head.cubes[2].tex_offs, [50, 0]);
        assert_eq!(head.cubes[2].max, [2.5, -16.0, -15.0]);

        let left_ear = head.get("left_ear").unwrap();
        assert_eq!(left_ear.origin, [3.0, -21.0, -9.5]);
        assert_eq!(left_ear.cubes[0].tex_offs, [45, 0]);
        assert_eq!(left_ear.cubes[0].max, [2.5, 1.5, 1.0]);
        let right_ear = head.get("right_ear").unwrap();
        assert_eq!(right_ear.origin, [-3.0, -21.0, -9.5]);
        assert_eq!(right_ear.cubes[0].tex_offs, [67, 0]);
        assert_eq!(right_ear.cubes[0].min, [-2.5, 0.5, -1.0]);

        // Selle : 3 cubes gonflés de 0.1, dans `body`.
        let saddle = body.get("saddle").unwrap();
        assert_eq!(saddle.cubes.len(), 3);
        assert_eq!(saddle.cubes[0].tex_offs, [74, 64]);
        assert_eq!(saddle.cubes[1].tex_offs, [92, 114]);
        assert_eq!(saddle.cubes[2].tex_offs, [0, 89]);
        for c in &saddle.cubes {
            assert!((c.inflate - 0.1).abs() < 1e-6);
        }

        // Rênes : 3 cubes plats (0 de largeur/profondeur).
        let reins = head.get("reins").unwrap();
        assert_eq!(reins.cubes.len(), 3);
        assert_eq!(reins.cubes[0].tex_offs, [98, 42]);
        assert_eq!(reins.cubes[0].size(), [0.0, 7.0, 15.0]);
        assert_eq!(reins.cubes[1].tex_offs, [84, 57]);
        assert_eq!(reins.cubes[1].size(), [7.0, 7.0, 0.0]);
        assert_eq!(reins.cubes[2].min, [-3.51, -18.0, -17.0]);

        // Bride : 5 cubes (3 gonflés + 1 paire de boucles, dernière miroitée).
        let bridle = head.get("bridle").unwrap();
        assert_eq!(bridle.cubes.len(), 5);
        for c in &bridle.cubes[..3] {
            assert!((c.inflate - 0.1).abs() < 1e-6);
        }
        assert_eq!(bridle.cubes[3].tex_offs, [74, 70]);
        assert!(!bridle.cubes[3].mirror);
        assert_eq!(bridle.cubes[4].tex_offs, [74, 70]);
        assert!(bridle.cubes[4].mirror);

        for (name, origin, tex) in [
            ("left_hind_leg", [4.9, 1.0, 9.5], [58, 16]),
            ("right_hind_leg", [-4.9, 1.0, 9.5], [94, 16]),
            ("left_front_leg", [4.9, 1.0, -10.5], [0, 0]),
            ("right_front_leg", [-4.9, 1.0, -10.5], [0, 26]),
        ] {
            let leg = m.get(name).unwrap();
            assert_eq!(leg.origin, origin, "{name}");
            assert_eq!(leg.cubes[0].tex_offs, tex, "{name}");
            assert_eq!(leg.cubes[0].min, [-2.5, 2.0, -2.5]);
            assert_eq!(leg.cubes[0].max, [2.5, 23.0, 2.5]);
        }

        assert_eq!(count(&m), 23);
    }

    /// `applyHeadRotation` : bornes Vanilla ; `animateWalk` : keyframes de
    /// `CAMEL_WALK` (rotation) à `t = 0`, facteur `min(amount·2.5, 1)`.
    #[test]
    fn cou_et_marche_du_chameau() {
        let idle = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        // Lacet écrêté ±30°, tangage −25°..45° (`applyHeadRotation`).
        let look = AnimParams {
            head_yaw: 100.0,
            head_pitch: -100.0,
            ..idle
        };
        let head = part_rotation("head", [0.0; 3], &look);
        assert!((head[1] - 30.0f32.to_radians()).abs() < 1e-6);
        assert!((head[0] + 25.0f32.to_radians()).abs() < 1e-6);
        let look = AnimParams {
            head_yaw: -100.0,
            head_pitch: 100.0,
            ..idle
        };
        let head = part_rotation("head", [0.0; 3], &look);
        assert!((head[1] + 30.0f32.to_radians()).abs() < 1e-6);
        assert!((head[0] - 45.0f32.to_radians()).abs() < 1e-6);

        // Marche à `t = 0` (limb_swing = 0), amplitude pleine : keyframes 0.
        let walk = AnimParams {
            limb_swing_amount: 1.0,
            ..idle
        };
        assert!(
            (part_rotation("", [0.0; 3], &walk)[2] - 2.5f32.to_radians()).abs() < 1e-6,
            "racine : z = 2.5°"
        );
        assert!(
            (part_rotation("right_front_leg", [0.0; 3], &walk)[0] - 22.5f32.to_radians()).abs()
                < 1e-6
        );
        assert!(
            (part_rotation("left_front_leg", [0.0; 3], &walk)[0] + 22.5f32.to_radians()).abs()
                < 1e-6
        );
        assert!(
            (part_rotation("right_hind_leg", [0.0; 3], &walk)[0] - 22.5f32.to_radians()).abs()
                < 1e-6
        );
        assert!(
            (part_rotation("left_hind_leg", [0.0; 3], &walk)[0] + 20.4f32.to_radians()).abs()
                < 1e-6
        );
        let tail = part_rotation("tail", [0.0; 3], &walk);
        assert!((tail[0] - 15.94102f32.to_radians()).abs() < 1e-6);
        assert!((tail[1] + 8.42106f32.to_radians()).abs() < 1e-6);
        assert!((tail[2] - 20.94102f32.to_radians()).abs() < 1e-6);
        // La tête ajoute le keyframe de marche au tangage écrêté.
        let head = part_rotation("head", [0.0; 3], &walk);
        assert!((head[0] - 2.5f32.to_radians()).abs() < 1e-6);
        // Oreilles : keyframe 0 (nulles).
        assert!(part_rotation("left_ear", [0.0; 3], &walk)[2].abs() < 1e-6);

        // Facteur d'échelle : amount 0.2 → 0.5 ; amount 0 → repos.
        let half = AnimParams {
            limb_swing_amount: 0.2,
            ..idle
        };
        assert!(
            (part_rotation("right_front_leg", [0.0; 3], &half)[0] - 11.25f32.to_radians()).abs()
                < 1e-6
        );
        assert_eq!(part_rotation("right_front_leg", [0.0; 3], &idle), [0.0; 3]);
        assert_eq!(part_rotation("tail", [0.0; 3], &idle), [0.0; 3]);

        // Bornes Vanilla sur un cycle : |x| ≤ 22.5° (pattes, marge
        // Catmull-Rom de la marche : 22.5025° au maximum), racine ≤ 2.5°.
        for i in 0..=100 {
            let p = AnimParams {
                limb_swing: i as f32 / 100.0,
                ..walk
            };
            for leg in [
                "right_front_leg",
                "left_front_leg",
                "right_hind_leg",
                "left_hind_leg",
            ] {
                assert!(
                    part_rotation(leg, [0.0; 3], &p)[0].abs() <= 22.5f32.to_radians() + 1e-3,
                    "{leg} hors borne"
                );
            }
            assert!(part_rotation("", [0.0; 3], &p)[2].abs() <= 2.5f32.to_radians() + 1e-5);
        }
    }

    /// `setupAnim` étendu : visibilités, tête/cooldown et animations d'état.
    #[test]
    fn animation_chameau_etats() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        // Visibilités selle/bride/rênes.
        let def = EntityAnimationState::default();
        assert!(!part_pose_ext("saddle", [0.0; 3], &p, &def).visible);
        assert!(!part_pose_ext("bridle", [0.0; 3], &p, &def).visible);
        assert!(!part_pose_ext("reins", [0.0; 3], &p, &def).visible);
        let saddled = EntityAnimationState {
            saddled: true,
            ..def
        };
        assert!(part_pose_ext("saddle", [0.0; 3], &p, &saddled).visible);
        assert!(part_pose_ext("bridle", [0.0; 3], &p, &saddled).visible);
        assert!(!part_pose_ext("reins", [0.0; 3], &p, &saddled).visible);
        let riding = EntityAnimationState {
            vehicle: true,
            ..saddled
        };
        assert!(part_pose_ext("reins", [0.0; 3], &p, &riding).visible);
        assert!(part_pose_ext("body", [0.0; 3], &p, &def).visible);

        // Tête : écrêtage + cooldown de saut.
        let look = AnimParams {
            head_yaw: 100.0,
            head_pitch: -100.0,
            ..p
        };
        let head = part_pose_ext("head", [0.0; 3], &look, &def);
        assert!((head.rotation[1] - 30.0f32.to_radians()).abs() < 1e-5);
        assert!((head.rotation[0] + 25.0f32.to_radians()).abs() < 1e-5);
        let jump = EntityAnimationState {
            camel_jump_cooldown: 55.0,
            partial_tick: 0.0,
            ..def
        };
        let head = part_pose_ext("head", [0.0; 3], &look, &jump);
        // -25 + 45×55/55 = 20°.
        assert!((head.rotation[0] - 20.0f32.to_radians()).abs() < 1e-5);

        // CAMEL_SIT à 1.3 s (26 ticks) : body xRot = 30°, offset z = 1.
        let sit = EntityAnimationState {
            camel_sit_ticks: Some(26.0),
            ..def
        };
        let body = part_pose_ext("body", [0.0; 3], &p, &sit);
        assert!((body.rotation[0] - 30.0f32.to_radians()).abs() < 1e-5);
        assert_eq!(body.offset, [0.0, 0.0, 1.0]);

        // CAMEL_IDLE à 0 s : queue xRot = 5°.
        let idle = EntityAnimationState {
            camel_idle_ticks: Some(0.0),
            ..def
        };
        let tail = part_pose_ext("tail", [0.0; 3], &p, &idle);
        assert!((tail.rotation[0] - 5.0f32.to_radians()).abs() < 1e-5);

        // CAMEL_DASH (bouclant) à 0 s : body xRot = 5°, queue 67.5°.
        let dash = EntityAnimationState {
            camel_dash_ticks: Some(0.0),
            ..def
        };
        let body = part_pose_ext("body", [0.0; 3], &p, &dash);
        assert!((body.rotation[0] - 5.0f32.to_radians()).abs() < 1e-5);
        let tail = part_pose_ext("tail", [0.0; 3], &p, &dash);
        assert!((tail.rotation[0] - 67.5f32.to_radians()).abs() < 1e-5);
        // Bouclage : 0.5 s plus tard retombe sur 0.
        let dash_loop = EntityAnimationState {
            camel_dash_ticks: Some(10.0),
            ..def
        };
        let tail = part_pose_ext("tail", [0.0; 3], &p, &dash_loop);
        assert!((tail.rotation[0] - 67.5f32.to_radians()).abs() < 1e-4);
    }

    /// `animateWalk` : `(long)(limbSwing × 50 × speed)` ms modulo la durée ;
    /// deux `limbSwing` de même phase mais de cycles différents donnent des
    /// temps distincts (CamelModel / HierarchicalModel.animateWalk).
    #[test]
    fn camel_walk_elapsed_utilise_le_limb_swing_brut() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 1.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        let raw = 3.5f32;
        let s1 = EntityAnimationState {
            limb_swing_raw: raw,
            ..EntityAnimationState::default()
        };
        let cycle = TAU / 0.6662;
        let s2 = EntityAnimationState {
            limb_swing_raw: raw + cycle,
            ..EntityAnimationState::default()
        };
        let expected = ((raw * 50.0 * WALK_SPEED) as i64 as f32 / 1000.0) % WALK_LENGTH;
        assert!((walk_elapsed(&p, &s1, WALK_SPEED, WALK_LENGTH) - expected).abs() < 1e-6);
        assert!(
            (walk_elapsed(&p, &s2, WALK_SPEED, WALK_LENGTH) - expected).abs() > 1e-3,
            "un cycle de plus doit décaler le temps de marche"
        );
        // Même phase 0..1 (p.limb_swing = 0) mais cycles différents : poses
        // de patte différentes.
        let a = part_pose_ext("right_front_leg", [0.0; 3], &p, &s1);
        let b = part_pose_ext("right_front_leg", [0.0; 3], &p, &s2);
        assert_ne!(a.rotation, b.rotation);
    }

}
