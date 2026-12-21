// render/entity/models/ghast.rs - Famille `GhastModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.GhastModel.createBodyLayer`
// (`LayerDefinitions.GHAST`, `LayerDefinition.create(mesh, 64, 32)`) :
//
//   body       texOffs(0, 0) box(-8, -8, -8, 16, 16, 16)  pivot (0, 17.6, 0)
//   tentacleN  texOffs(0, 0) box(-1, 0, -1, 2, j, 2)       pivot (f, 24.6, f1)
//     f  = (((N % 3) − (N / 3 % 2) × 0.5 + 0.25) / 2 × 2 − 1) × 5
//     f1 = ((N / 3) / 2 × 2 − 1) × 5
//     j  = RandomSource.create(1660L).nextInt(7) + 8 (LegacyRandomSource Java)
//          → [8, 13, 9, 11, 11, 10, 12, 9, 12] pour N = 0..8.
//
// `setupAnim` : `tentacleN.xRot = 0.2 × sin(ageInTicks × 0.3 + N) + 0.4` —
// porté par [`part_pose_ext`] via `EntityAnimationState::age_in_ticks` ; le
// chemin historique `part_rotation` sans âge garde la pose de repos.
use super::{apply_pose, AnimParams};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};

/// Nombre de tentacules (`GhastModel` : `new ModelPart[9]`).
pub const TENTACLE_COUNT: usize = 9;

/// Longueurs exactes `j = nextInt(7) + 8` du `LegacyRandomSource(1660L)` Java.
pub const TENTACLE_LENGTHS: [f32; TENTACLE_COUNT] =
    [8.0, 13.0, 9.0, 11.0, 11.0, 10.0, 12.0, 9.0, 12.0];

/// `LegacyRandomSource` Java (48 bits, LCG `seed × 0x5DEECE66D + 0xB`).
///
/// Port de `net.minecraft.world.level.levelgen.LegacyRandomSource` :
/// `setSeed` mélange la graine (`seed ^ 0x5DEECE66D`), `next(bits)` avance le
/// LCG et rend les `bits` de poids fort ; `nextInt(bound)` rejette la valeur
/// hors plage (`i − i % bound + bound − 1 < 0`).
struct JavaRandom {
    seed: u64,
}

impl JavaRandom {
    fn new(seed: i64) -> Self {
        Self {
            seed: ((seed as u64) ^ 0x5DEECE66D) & ((1 << 48) - 1),
        }
    }

    fn next(&mut self, bits: u32) -> i32 {
        self.seed = self.seed.wrapping_mul(0x5DEECE66D).wrapping_add(0xB) & ((1 << 48) - 1);
        (self.seed >> (48 - bits)) as i32
    }

    fn next_int(&mut self, bound: i32) -> i32 {
        loop {
            let i = self.next(31);
            let j = i % bound;
            if i - j + (bound - 1) >= 0 {
                return j;
            }
        }
    }
}

/// `GhastModel.createBodyLayer()`.
pub fn build() -> ModelPart {
    let mut rng = JavaRandom::new(1660);
    let mut root = ModelPart::new([0.0, 0.0, 0.0]).child(
        "body",
        ModelPart::new([0.0, 17.6, 0.0]).add_box([0, 0], [-8.0, -8.0, -8.0], [16.0, 16.0, 16.0]),
    );
    for i in 0..TENTACLE_COUNT {
        let f = ((i % 3) as f32 - ((i / 3) % 2) as f32 * 0.5 + 0.25) / 2.0 * 2.0 - 1.0;
        let f1 = (i / 3) as f32 / 2.0 * 2.0 - 1.0;
        let len = (rng.next_int(7) + 8) as f32;
        debug_assert_eq!(len, TENTACLE_LENGTHS[i]);
        root = root.child(
            &format!("tentacle{}", i),
            ModelPart::new([f * 5.0, 24.6, f1 * 5.0]).add_box(
                [0, 0],
                [-1.0, 0.0, -1.0],
                [2.0, len, 2.0],
            ),
        );
    }
    root
}

/// `LayerDefinition.create(mesh, 64, 32)`.
pub fn tex_size() -> [u32; 2] {
    [64, 32]
}

/// Rotation d'une partie (chemin historique `GhastModel.setupAnim` sans âge) :
/// `xRot` des tentacules dépend de l'âge (`sin(age × 0.3 + N) × 0.2 + 0.4`) ;
/// `AnimParams` n'a pas d'âge → pose de repos (`base`). La version complète
/// avec l'âge est portée par [`part_pose_ext`].
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    let _ = (name, p);
    base
}

/// `GhastModel.setupAnim` : `tentacleN.xRot = 0.2 sin(age × 0.3 + N) + 0.4`.
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    _p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let mut pose = PartPose::rotation_only(base);
    if let Some(i) = name
        .strip_prefix("tentacle")
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|i| *i < TENTACLE_COUNT)
    {
        pose.rotation[0] =
            0.2 * (state.age_in_ticks * 0.3 + i as f32).sin() + 0.4;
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

    /// 1 corps + 9 tentacules (10 cubes), longueurs exactes du RNG Java 1660L.
    #[test]
    fn boites_ghast_vanilla() {
        let m = build();
        assert_eq!(m.children.len(), 1 + TENTACLE_COUNT);
        assert_eq!(m.get("body").unwrap().cubes.len(), 1);
        assert_eq!(m.get("body").unwrap().origin, [0.0, 17.6, 0.0]);
        assert_eq!(m.get("body").unwrap().cubes[0].min, [-8.0, -8.0, -8.0]);
        assert_eq!(m.get("body").unwrap().cubes[0].max, [8.0, 8.0, 8.0]);
        assert_eq!(m.get("body").unwrap().cubes[0].tex_offs, [0, 0]);
        for (i, len) in TENTACLE_LENGTHS.iter().enumerate() {
            let t = m.get(&format!("tentacle{}", i)).unwrap();
            assert_eq!(t.cubes.len(), 1);
            assert_eq!(t.cubes[0].min, [-1.0, 0.0, -1.0]);
            assert_eq!(t.cubes[0].max, [1.0, *len, 1.0]);
            assert_eq!(t.cubes[0].tex_offs, [0, 0]);
        }
        // Pivots Vanilla : colonnes f ∈ {−3.75, 1.25, 6.25}, rangées f1 ∈ {−5, 0, 5}.
        assert_eq!(m.get("tentacle0").unwrap().origin, [-3.75, 24.6, -5.0]);
        assert_eq!(m.get("tentacle1").unwrap().origin, [1.25, 24.6, -5.0]);
        assert_eq!(m.get("tentacle2").unwrap().origin, [6.25, 24.6, -5.0]);
        assert_eq!(m.get("tentacle3").unwrap().origin, [-6.25, 24.6, 0.0]);
        assert_eq!(m.get("tentacle8").unwrap().origin, [6.25, 24.6, 5.0]);
    }

    /// Taille canonique du layer.
    #[test]
    fn texture_ghast() {
        assert_eq!(tex_size(), [64, 32]);
    }

    /// Le RNG Java doit rendre exactement les longueurs Vanilla (rejet compris).
    #[test]
    fn rng_java_1660() {
        let mut rng = JavaRandom::new(1660);
        let lens: Vec<f32> = (0..TENTACLE_COUNT)
            .map(|_| (rng.next_int(7) + 8) as f32)
            .collect();
        assert_eq!(lens, TENTACLE_LENGTHS);
    }

    /// `setupAnim` dépend de l'âge : pose de repos bornée (aucune rotation).
    #[test]
    fn animation_ghast_au_repos() {
        let m = build();
        for i in 0..TENTACLE_COUNT {
            let name = format!("tentacle{}", i);
            let r = part_rotation(
                &name,
                [0.0; 3],
                &super::AnimParams {
                    limb_swing: 0.3,
                    limb_swing_amount: 0.8,
                    head_yaw: 45.0,
                    head_pitch: -10.0,
                },
            );
            assert_eq!(r, [0.0; 3]);
        }
        // `animate` reste cohérent avec `part_rotation` (aucune mutation).
        let mut clone = m.clone();
        animate(
            &mut clone,
            &AnimParams {
                limb_swing: 0.3,
                limb_swing_amount: 0.8,
                head_yaw: 45.0,
                head_pitch: -10.0,
            },
        );
        for ((_, avant), (_, apres)) in m.children.iter().zip(&clone.children) {
            assert_eq!(avant.rotation, apres.rotation);
        }
    }

    /// `setupAnim` étendu : tentacules animés par l'âge.
    #[test]
    fn animation_ghast_age() {
        let p = AnimParams {
            limb_swing: 0.3,
            limb_swing_amount: 0.8,
            head_yaw: 45.0,
            head_pitch: -10.0,
        };
        let s = EntityAnimationState {
            age_in_ticks: 2.0,
            ..EntityAnimationState::default()
        };
        for i in 0..TENTACLE_COUNT {
            let pose = part_pose_ext(&format!("tentacle{}", i), [0.0; 3], &p, &s);
            let expected = 0.2 * (2.0f32 * 0.3 + i as f32).sin() + 0.4;
            assert!((pose.rotation[0] - expected).abs() < 1e-5, "tentacle{}", i);
            assert_eq!(pose.rotation[1], 0.0);
        }
        // Corps inchangé.
        assert_eq!(part_pose_ext("body", [0.0; 3], &p, &s).rotation, [0.0; 3]);
        // Repos (âge 0) : 0.2 sin(i) + 0.4.
        let idle = part_pose_ext("tentacle1", [0.0; 3], &p, &EntityAnimationState::default());
        assert!((idle.rotation[0] - (0.2 * 1.0f32.sin() + 0.4)).abs() < 1e-5);
    }
}
