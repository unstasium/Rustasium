// render/entity/baby.rs - Proportions bébé Vanilla 1.20.1.
//
// Portage de `AgeableListModel.renderToBuffer`, `AgeableHierarchicalModel`
// (`SnifferModel`) et des `renderToBuffer` bébé explicites (`CamelModel`,
// `RabbitModel`, `LlamaModel`). Chaque modèle Java enregistre ses paramètres
// dans son constructeur (`super(...)`) ; les valeurs ci-dessous sont recopiées
// telles quelles, sans table inventée :
//
//   AgeableListModel(scaleHead, yHead, zHead, babyHeadScale, babyBodyScale,
//                    bodyYOffset)
//     tête  : `S(1.5 / babyHeadScale)` si `scaleHead`, puis
//             `T(0, yHead / 16, zHead / 16)` ;
//     corps : `S(1 / babyBodyScale)` puis `T(0, bodyYOffset / 16, 0)`.
//
//   AgeableHierarchicalModel(youngScaleFactor, bodyYOffset)
//     racine : `S(youngScaleFactor)` puis `T(0, bodyYOffset / 16, 0)`.
//
// Les groupes listent les parties **racines** exactes rendues par
// `headParts()`/`bodyParts()` : les enfants imbriqués (cornes, oreilles,
// `real_head`…) héritent naturellement de la transformation de leur parent,
// comme dans `ModelPart.render`.
//
// `EntityRenderData::scale` porte l'échelle d'âge/espèce (0.5 pour un bébé,
// `1.0` adulte, `taille` slime, `6.0` géant) mais **pas** l'échelle globale du
// renderer pour un bébé : `LivingEntityRenderer.render` n'applique aucune
// échelle globale 0.5 aux `AgeableListModel` (les proportions bébé sont les
// groupes `renderToBuffer` ci-dessus). Seuls `VillagerRenderer` et
// `StriderRenderer` appellent `scale(0.5)` sur un bébé ; voir
// [`renderer_baby_scale`]. Le groupe est donc appliqué tel quel
// (`pre_scale = cible`, `pre_offset = offset`) après
// `S(-1,-1,1) · scale(renderer) · T(0, -1.5, 0)`, exactement comme Java.
use super::model::PartPose;
use super::ModelKind;

/// Transformation d'un groupe de parties, dans l'espace du modèle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BabyPartTransform {
    /// Échelle Java du groupe (`PoseStack.scale`).
    pub scale: [f32; 3],
    /// Translation Java du groupe en unités modèle (`PoseStack.translate` × 16).
    pub offset: [f32; 3],
}

/// Groupe de parties partageant une transformation bébé.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BabyGroup {
    /// Parties racines concernées (`headParts()`/`bodyParts()` Java).
    pub parts: &'static [&'static str],
    pub scale: [f32; 3],
    pub offset: [f32; 3],
}

const fn group(parts: &'static [&'static str], scale: f32, offset: [f32; 3]) -> BabyGroup {
    BabyGroup {
        parts,
        scale: [scale; 3],
        offset,
    }
}

const fn group_xyz(
    parts: &'static [&'static str],
    scale: [f32; 3],
    offset: [f32; 3],
) -> BabyGroup {
    BabyGroup {
        parts,
        scale,
        offset,
    }
}

// ---------------------------------------------------------------------------
// `QuadrupedModel` : corps commun (body + quatre pattes).
// ---------------------------------------------------------------------------
const BODY_QUADRUPED_PARTS: &[&str] = &[
    "body",
    "right_hind_leg",
    "left_hind_leg",
    "right_front_leg",
    "left_front_leg",
];

/// `QuadrupedModel` par défaut : `1 / 2 = 0.5`, `T(0, 24/16, 0)`.
const BODY_QUADRUPED: BabyGroup = group(BODY_QUADRUPED_PARTS, 0.5, [0.0, 24.0, 0.0]);
const HEAD_QUADRUPED_PARTS: &[&str] = &["head"];

// Paramètres des constructeurs Java (`super(...)`).
// CowModel : (false, 10, 4, 2, 2, 24)
const COW_GROUPS: &[BabyGroup] = &[
    group(HEAD_QUADRUPED_PARTS, 1.0, [0.0, 10.0, 4.0]),
    BODY_QUADRUPED,
];
// PigModel : (false, 4, 4, 2, 2, 24)
const PIG_GROUPS: &[BabyGroup] = &[
    group(HEAD_QUADRUPED_PARTS, 1.0, [0.0, 4.0, 4.0]),
    BODY_QUADRUPED,
];
// SheepModel : (false, 8, 4, 2, 2, 24)
const SHEEP_GROUPS: &[BabyGroup] = &[
    group(HEAD_QUADRUPED_PARTS, 1.0, [0.0, 8.0, 4.0]),
    BODY_QUADRUPED,
];
// GoatModel : (true, 19, 1, 2.5, 2, 24)
const GOAT_GROUPS: &[BabyGroup] = &[
    group(HEAD_QUADRUPED_PARTS, 1.5 / 2.5, [0.0, 19.0, 1.0]),
    BODY_QUADRUPED,
];
// PolarBearModel : (true, 16, 4, 2.25, 2, 24)
const POLAR_BEAR_GROUPS: &[BabyGroup] = &[
    group(HEAD_QUADRUPED_PARTS, 1.5 / 2.25, [0.0, 16.0, 4.0]),
    BODY_QUADRUPED,
];
// PandaModel : (true, 23, 4.8, 2.7, 3.0, 49)
const PANDA_GROUPS: &[BabyGroup] = &[
    group(HEAD_QUADRUPED_PARTS, 1.5 / 2.7, [0.0, 23.0, 4.8]),
    group(BODY_QUADRUPED_PARTS, 1.0 / 3.0, [0.0, 49.0, 0.0]),
];
// HoglinModel : (true, 8, 6, 1.9, 2.0, 24)
const HOGLIN_GROUPS: &[BabyGroup] = &[
    group(HEAD_QUADRUPED_PARTS, 1.5 / 1.9, [0.0, 8.0, 6.0]),
    BODY_QUADRUPED,
];

// ---------------------------------------------------------------------------
// `OcelotModel` / `CatModel` : (true, 10, 4) ; corps = pattes + deux queues.
// ---------------------------------------------------------------------------
const OCELOT_BODY_PARTS: &[&str] = &[
    "body",
    "left_hind_leg",
    "right_hind_leg",
    "left_front_leg",
    "right_front_leg",
    "tail1",
    "tail2",
];
const OCELOT_GROUPS: &[BabyGroup] = &[
    group(HEAD_QUADRUPED_PARTS, 1.5 / 2.0, [0.0, 10.0, 4.0]),
    group(OCELOT_BODY_PARTS, 0.5, [0.0, 24.0, 0.0]),
];

// ---------------------------------------------------------------------------
// `FoxModel` : (true, 8, 3.35).
// ---------------------------------------------------------------------------
const FOX_GROUPS: &[BabyGroup] = &[
    group(HEAD_QUADRUPED_PARTS, 1.5 / 2.0, [0.0, 8.0, 3.35]),
    BODY_QUADRUPED,
];

// ---------------------------------------------------------------------------
// `WolfModel` : `ColorableAgeableListModel` → `AgeableListModel()` implicite
// (false, 5, 2, 2, 2, 24). Corps = body, upper_body, pattes, tail.
// ---------------------------------------------------------------------------
const WOLF_BODY_PARTS: &[&str] = &[
    "body",
    "upper_body",
    "right_hind_leg",
    "left_hind_leg",
    "right_front_leg",
    "left_front_leg",
    "tail",
];
const WOLF_GROUPS: &[BabyGroup] = &[
    group(HEAD_QUADRUPED_PARTS, 1.0, [0.0, 5.0, 2.0]),
    group(WOLF_BODY_PARTS, 0.5, [0.0, 24.0, 0.0]),
];

// ---------------------------------------------------------------------------
// `ChickenModel` : `AgeableListModel()` implicite (false, 5, 2).
// ---------------------------------------------------------------------------
const CHICKEN_HEAD_PARTS: &[&str] = &["head", "beak", "red_thing"];
const CHICKEN_BODY_PARTS: &[&str] = &[
    "body",
    "right_leg",
    "left_leg",
    "right_wing",
    "left_wing",
];
const CHICKEN_GROUPS: &[BabyGroup] = &[
    group(CHICKEN_HEAD_PARTS, 1.0, [0.0, 5.0, 2.0]),
    group(CHICKEN_BODY_PARTS, 0.5, [0.0, 24.0, 0.0]),
];

// ---------------------------------------------------------------------------
// `HumanoidModel` : (true, 16, 0, 2, 2, 24). `hat` appartient à `bodyParts`.
// ---------------------------------------------------------------------------
const HUMANOID_BODY_PARTS: &[&str] = &[
    "body",
    "right_arm",
    "left_arm",
    "right_leg",
    "left_leg",
    "hat",
];
const HUMANOID_GROUPS: &[BabyGroup] = &[
    group(HEAD_QUADRUPED_PARTS, 1.5 / 2.0, [0.0, 16.0, 0.0]),
    group(HUMANOID_BODY_PARTS, 0.5, [0.0, 24.0, 0.0]),
];

// ---------------------------------------------------------------------------
// `HorseModel` : (true, 16.2, 1.36, 2.7272, 2.0, 20.0).
// `ChestedHorseModel` hérite du même constructeur.
// ---------------------------------------------------------------------------
const HORSE_HEAD_PARTS: &[&str] = &["head_parts"];
const HORSE_BODY_PARTS: &[&str] = &[
    "body",
    "right_hind_leg",
    "left_hind_leg",
    "right_front_leg",
    "left_front_leg",
    "right_hind_baby_leg",
    "left_hind_baby_leg",
    "right_front_baby_leg",
    "left_front_baby_leg",
];
const HORSE_GROUPS: &[BabyGroup] = &[
    group(HORSE_HEAD_PARTS, 1.5 / 2.7272, [0.0, 16.2, 1.36]),
    group(HORSE_BODY_PARTS, 0.5, [0.0, 20.0, 0.0]),
];

// ---------------------------------------------------------------------------
// `TurtleModel` : (true, 120, 0, 9, 6, 120). `egg_belly` est un `bodyPart`.
// ---------------------------------------------------------------------------
const TURTLE_BODY_PARTS: &[&str] = &[
    "body",
    "right_hind_leg",
    "left_hind_leg",
    "right_front_leg",
    "left_front_leg",
    "egg_belly",
];
const TURTLE_GROUPS: &[BabyGroup] = &[
    group(HEAD_QUADRUPED_PARTS, 1.5 / 9.0, [0.0, 120.0, 0.0]),
    group(TURTLE_BODY_PARTS, 1.0 / 6.0, [0.0, 120.0, 0.0]),
];

// ---------------------------------------------------------------------------
// `AxolotlModel` : (true, 8, 3.35) ; `headParts()` vide, `bodyParts()`=[body].
// ---------------------------------------------------------------------------
const AXOLOTL_BODY_PARTS: &[&str] = &["body"];
const AXOLOTL_GROUPS: &[BabyGroup] =
    &[group(AXOLOTL_BODY_PARTS, 0.5, [0.0, 24.0, 0.0])];

// ---------------------------------------------------------------------------
// `BeeModel` : (false, 24, 0) ; `headParts()` vide, `bodyParts()`=[bone].
// ---------------------------------------------------------------------------
const BEE_BODY_PARTS: &[&str] = &["bone"];
const BEE_GROUPS: &[BabyGroup] = &[group(BEE_BODY_PARTS, 0.5, [0.0, 24.0, 0.0])];

// ---------------------------------------------------------------------------
// `TadpoleModel` : (true, 8, 3.35) ; `headParts()`=[root], `bodyParts()`=[tail].
// Le root Rust est nommé `""` ; `tail` est son enfant (rendu une seconde fois
// par `bodyParts()`, comme Vanilla).
// ---------------------------------------------------------------------------
const TADPOLE_HEAD_PARTS: &[&str] = &[""];
const TADPOLE_BODY_PARTS: &[&str] = &["tail"];
const TADPOLE_GROUPS: &[BabyGroup] = &[
    group(TADPOLE_HEAD_PARTS, 1.5 / 2.0, [0.0, 8.0, 3.35]),
    group(TADPOLE_BODY_PARTS, 0.5, [0.0, 24.0, 0.0]),
];

// ---------------------------------------------------------------------------
// Transformations explicites (hors `AgeableListModel`).
// ---------------------------------------------------------------------------

// `RabbitModel.renderToBuffer` : tête 0.56666666 / T(0, 1.375, 0.125) blocs ;
// corps 0.4 / T(0, 2.25, 0) blocs. Le scale adulte (0.6) reste hors périmètre.
const RABBIT_HEAD_PARTS: &[&str] = &["head", "left_ear", "right_ear", "nose"];
const RABBIT_BODY_PARTS: &[&str] = &[
    "left_hind_foot",
    "right_hind_foot",
    "left_haunch",
    "right_haunch",
    "body",
    "left_front_leg",
    "right_front_leg",
    "tail",
];
const RABBIT_GROUPS: &[BabyGroup] = &[
    group(RABBIT_HEAD_PARTS, 0.56666666, [0.0, 22.0, 2.0]),
    group(RABBIT_BODY_PARTS, 0.4, [0.0, 36.0, 0.0]),
];

// `LlamaModel.renderToBuffer` : trois groupes non uniformes.
const LLAMA_HEAD_PARTS: &[&str] = &["head"];
const LLAMA_BODY_PARTS: &[&str] = &["body"];
const LLAMA_LIMB_PARTS: &[&str] = &[
    "right_hind_leg",
    "left_hind_leg",
    "right_front_leg",
    "left_front_leg",
    "right_chest",
    "left_chest",
];
const LLAMA_GROUPS: &[BabyGroup] = &[
    group_xyz(
        LLAMA_HEAD_PARTS,
        [0.71428573, 0.64935064, 0.7936508],
        [0.0, 21.0, 3.52],
    ),
    group_xyz(
        LLAMA_BODY_PARTS,
        [0.625, 0.45454544, 0.45454544],
        [0.0, 33.0, 0.0],
    ),
    group_xyz(
        LLAMA_LIMB_PARTS,
        [0.45454544, 0.41322312, 0.45454544],
        [0.0, 33.0, 0.0],
    ),
];

// `CamelModel.renderToBuffer` : S(0.45) puis T(0, 1.834375, 0) blocs
// (= 29.35 unités), appliqué à tout le root.
const CAMEL_ROOT_PARTS: &[&str] = &[
    "body",
    "left_hind_leg",
    "right_hind_leg",
    "left_front_leg",
    "right_front_leg",
];
const CAMEL_GROUPS: &[BabyGroup] =
    &[group(CAMEL_ROOT_PARTS, 0.45, [0.0, 29.35, 0.0])];

// `SnifferModel` (`AgeableHierarchicalModel`) : S(0.5) puis T(0, 1.5, 0) blocs
// (= 24 unités), appliqué au child `root`.
const SNIFFER_ROOT_PARTS: &[&str] = &["root"];
const SNIFFER_GROUPS: &[BabyGroup] =
    &[group(SNIFFER_ROOT_PARTS, 0.5, [0.0, 24.0, 0.0])];

/// Groupes bébé enregistrés pour un modèle. `None` : aucune transformation
/// bébé dans le modèle Java (le renderer éventuel garde son échelle globale).
pub fn groups(kind: ModelKind) -> Option<&'static [BabyGroup]> {
    Some(match kind {
        // Quadrupèdes / `AgeableListModel`.
        ModelKind::Cow | ModelKind::Mooshroom => COW_GROUPS,
        ModelKind::Pig => PIG_GROUPS,
        ModelKind::Sheep => SHEEP_GROUPS,
        ModelKind::Goat => GOAT_GROUPS,
        ModelKind::PolarBear => POLAR_BEAR_GROUPS,
        ModelKind::Panda => PANDA_GROUPS,
        ModelKind::Hoglin | ModelKind::Zoglin => HOGLIN_GROUPS,
        ModelKind::Ocelot | ModelKind::Cat => OCELOT_GROUPS,
        ModelKind::Fox => FOX_GROUPS,
        ModelKind::Wolf => WOLF_GROUPS,
        ModelKind::Chicken => CHICKEN_GROUPS,
        // Humanoïdes (`HumanoidModel`).
        ModelKind::Zombie
        | ModelKind::Husk
        | ModelKind::Drowned
        | ModelKind::Skeleton
        | ModelKind::Stray
        | ModelKind::WitherSkeleton
        | ModelKind::ZombieVillager
        | ModelKind::Piglin
        | ModelKind::PiglinBrute
        | ModelKind::ZombifiedPiglin => HUMANOID_GROUPS,
        // Équidés.
        ModelKind::Horse
        | ModelKind::SkeletonHorse
        | ModelKind::ZombieHorse
        | ModelKind::Donkey
        | ModelKind::Mule => HORSE_GROUPS,
        ModelKind::Turtle => TURTLE_GROUPS,
        ModelKind::Axolotl => AXOLOTL_GROUPS,
        ModelKind::Bee => BEE_GROUPS,
        ModelKind::Tadpole => TADPOLE_GROUPS,
        ModelKind::Rabbit => RABBIT_GROUPS,
        ModelKind::Llama => LLAMA_GROUPS,
        ModelKind::Camel => CAMEL_GROUPS,
        ModelKind::Sniffer => SNIFFER_GROUPS,
        _ => return None,
    })
}

/// Transformation bébé d'une partie racine, si elle appartient à un groupe.
pub fn part_transform(kind: ModelKind, part_name: &str) -> Option<BabyPartTransform> {
    groups(kind)?
        .iter()
        .find(|group| group.parts.contains(&part_name))
        .map(|group| BabyPartTransform {
            scale: group.scale,
            offset: group.offset,
        })
}

/// Vrai si `scale` porte le facteur d'âge bébé `0.5` de
/// `EntityRenderData::scale`. (Les échelles d'espèce adultes — taille de
/// slime, géant `6.0` — ne sont jamais confondues avec un bébé.)
pub fn is_baby(scale: f32) -> bool {
    (scale - 0.5).abs() < 1e-6
}

/// Échelle globale appliquée par `XxxRenderer.scale` à un bébé (en plus de
/// `renderer_scale`). Vanilla n'a que deux renderers qui mettent un bébé à
/// l'échelle 0.5 :
///   - `VillagerRenderer.scale` : `f = 0.9375F; if (isBaby()) f *= 0.5F;`
///     (`VillagerRenderer.java:29-38`) ;
///   - `StriderRenderer.scale` : `if (isBaby()) scale(0.5F, 0.5F, 0.5F);`
///     (`StriderRenderer.java:26-33`).
/// Tous les autres bébés tiennent leur échelle des groupes
/// `AgeableListModel`/`AgeableHierarchicalModel`/`renderToBuffer` ci-dessus
/// (`TurtleRenderer` bébé ne réduit que `shadowRadius`, `WanderingTraderRenderer`
/// ignore `isBaby()`, `Parrot`/`Frog` renvoient `isBaby() == false`).
pub fn renderer_baby_scale(kind: ModelKind) -> f32 {
    match kind {
        ModelKind::Villager | ModelKind::Strider => 0.5,
        _ => 1.0,
    }
}

/// Applique la transformation bébé à `pose` : `PoseStack.scale` puis
/// `PoseStack.translate` du groupe, dans l'espace du modèle Java (aucune
/// normalisation par une échelle globale 0.5 qui n'existe pas dans
/// `LivingEntityRenderer.render`).
pub fn apply(kind: ModelKind, part_name: &str, baby: bool, pose: &mut PartPose) {
    if !baby {
        return;
    }
    let Some(transform) = part_transform(kind, part_name) else {
        return;
    };
    pose.pre_scale = transform.scale;
    pose.pre_offset = transform.offset;
}

/// Facteur d'échelle locale d'une partie bébé (`pre_scale` Java).
pub fn part_scale(kind: ModelKind, part_name: &str, scale: f32) -> [f32; 3] {
    if !is_baby(scale) {
        return [1.0; 3];
    }
    match part_transform(kind, part_name) {
        Some(transform) => transform.scale,
        None => [1.0; 3],
    }
}

/// Échelle d'âge/espèce portée par `EntityRenderData::scale` (inchangée).
pub fn global_scale(scale: f32) -> f32 {
    scale
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::entity::model::PartPose;

    fn assert_group(kind: ModelKind, part: &str, scale: [f32; 3], offset: [f32; 3]) {
        let t = part_transform(kind, part).expect("groupe bébé");
        for i in 0..3 {
            assert!(
                (t.scale[i] - scale[i]).abs() < 1e-6,
                "{kind:?}/{part} scale[{i}] = {} ≠ {}",
                t.scale[i],
                scale[i]
            );
            assert!(
                (t.offset[i] - offset[i]).abs() < 1e-6,
                "{kind:?}/{part} offset[{i}] = {} ≠ {}",
                t.offset[i],
                offset[i]
            );
        }
    }

    /// Valeurs Java des `super(...)` d'`AgeableListModel` par famille.
    #[test]
    fn quadrupedes_parametres_java() {
        assert_group(ModelKind::Cow, "head", [1.0; 3], [0.0, 10.0, 4.0]);
        assert_group(ModelKind::Cow, "body", [0.5; 3], [0.0, 24.0, 0.0]);
        assert_group(ModelKind::Pig, "head", [1.0; 3], [0.0, 4.0, 4.0]);
        assert_group(ModelKind::Sheep, "head", [1.0; 3], [0.0, 8.0, 4.0]);
        assert_group(ModelKind::Goat, "head", [0.6; 3], [0.0, 19.0, 1.0]);
        assert_group(
            ModelKind::PolarBear,
            "head",
            [1.5 / 2.25; 3],
            [0.0, 16.0, 4.0],
        );
        assert_group(
            ModelKind::Panda,
            "head",
            [1.5 / 2.7; 3],
            [0.0, 23.0, 4.8],
        );
        assert_group(ModelKind::Panda, "body", [1.0 / 3.0; 3], [0.0, 49.0, 0.0]);
        assert_group(
            ModelKind::Hoglin,
            "head",
            [1.5 / 1.9; 3],
            [0.0, 8.0, 6.0],
        );
        assert_group(ModelKind::Ocelot, "head", [0.75; 3], [0.0, 10.0, 4.0]);
        assert_group(ModelKind::Cat, "tail1", [0.5; 3], [0.0, 24.0, 0.0]);
        assert_group(ModelKind::Fox, "head", [0.75; 3], [0.0, 8.0, 3.35]);
        assert_group(ModelKind::Wolf, "head", [1.0; 3], [0.0, 5.0, 2.0]);
        assert_group(ModelKind::Wolf, "upper_body", [0.5; 3], [0.0, 24.0, 0.0]);
        assert_group(ModelKind::Chicken, "beak", [1.0; 3], [0.0, 5.0, 2.0]);
        assert_group(ModelKind::Chicken, "left_wing", [0.5; 3], [0.0, 24.0, 0.0]);
        assert_group(ModelKind::Turtle, "head", [1.5 / 9.0; 3], [0.0, 120.0, 0.0]);
        assert_group(
            ModelKind::Turtle,
            "egg_belly",
            [1.0 / 6.0; 3],
            [0.0, 120.0, 0.0],
        );
    }

    /// Humanoïdes : tête 0.75 / T(0, 16, 0), corps 0.5 / T(0, 24, 0).
    #[test]
    fn humanoides_parametres_java() {
        for kind in [
            ModelKind::Zombie,
            ModelKind::Husk,
            ModelKind::Drowned,
            ModelKind::Skeleton,
            ModelKind::Stray,
            ModelKind::WitherSkeleton,
            ModelKind::ZombieVillager,
            ModelKind::Piglin,
            ModelKind::PiglinBrute,
            ModelKind::ZombifiedPiglin,
        ] {
            assert_group(kind, "head", [0.75; 3], [0.0, 16.0, 0.0]);
            assert_group(kind, "body", [0.5; 3], [0.0, 24.0, 0.0]);
            assert_group(kind, "hat", [0.5; 3], [0.0, 24.0, 0.0]);
        }
    }

    /// Chevaux et transformations explicites.
    #[test]
    fn chevaux_et_transformations_explicites() {
        assert_group(
            ModelKind::Horse,
            "head_parts",
            [1.5 / 2.7272; 3],
            [0.0, 16.2, 1.36],
        );
        assert_group(ModelKind::Horse, "body", [0.5; 3], [0.0, 20.0, 0.0]);
        assert_group(ModelKind::Donkey, "head_parts", [1.5 / 2.7272; 3], [0.0, 16.2, 1.36]);

        assert_group(
            ModelKind::Rabbit,
            "head",
            [0.56666666; 3],
            [0.0, 22.0, 2.0],
        );
        assert_group(ModelKind::Rabbit, "body", [0.4; 3], [0.0, 36.0, 0.0]);

        assert_group(
            ModelKind::Llama,
            "head",
            [0.71428573, 0.64935064, 0.7936508],
            [0.0, 21.0, 3.52],
        );
        assert_group(
            ModelKind::Llama,
            "body",
            [0.625, 0.45454544, 0.45454544],
            [0.0, 33.0, 0.0],
        );
        assert_group(
            ModelKind::Llama,
            "left_chest",
            [0.45454544, 0.41322312, 0.45454544],
            [0.0, 33.0, 0.0],
        );

        assert_group(ModelKind::Camel, "body", [0.45; 3], [0.0, 29.35, 0.0]);
        assert_group(ModelKind::Sniffer, "root", [0.5; 3], [0.0, 24.0, 0.0]);
        assert_group(ModelKind::Axolotl, "body", [0.5; 3], [0.0, 24.0, 0.0]);
        assert_group(ModelKind::Bee, "bone", [0.5; 3], [0.0, 24.0, 0.0]);
        assert_group(ModelKind::Tadpole, "", [0.75; 3], [0.0, 8.0, 3.35]);
        assert_group(ModelKind::Tadpole, "tail", [0.5; 3], [0.0, 24.0, 0.0]);
    }

    /// Modèles sans transformation bébé enregistrée : aucune valeur inventée.
    #[test]
    fn modeles_sans_transformation_bebe() {
        for kind in [
            ModelKind::Villager,
            ModelKind::WanderingTrader,
            ModelKind::Parrot,
            ModelKind::Frog,
            ModelKind::Strider,
            ModelKind::Creeper,
            ModelKind::Slime,
        ] {
            assert!(groups(kind).is_none(), "{kind:?}");
        }
    }

    /// La matrice effective (`S(-1,-1,1) · T(0,-1.5,0) · local_transform_pose`)
    /// reproduit exactement `S(-1,-1,1) · T(0,-1.5,0) · S(cible) · T(offset) ·
    /// T(pivot)` de Java (aucune échelle globale 0.5 pour un bébé
    /// `AgeableListModel`).
    #[test]
    fn matrice_groupe_equivalente_java() {
        use crate::render::entity::model::ModelPart;
        use cgmath::{Matrix4, Transform};

        let origin = [1.5, 2.0, -3.0];
        let part = ModelPart::new(origin);
        // `LivingEntityRenderer.render` pour un bébé sans `scale` renderer :
        // `scale(-1,-1,1)` puis `translate(0, -1.5, 0)`.
        let global = Matrix4::from_nonuniform_scale(-1.0_f32, -1.0, 1.0)
            * Matrix4::from_translation(cgmath::vec3(0.0, -24.0 / 16.0, 0.0));

        let pivot = Matrix4::from_translation(cgmath::vec3(
            origin[0] / 16.0,
            origin[1] / 16.0,
            origin[2] / 16.0,
        ));

        let mut head = PartPose::IDENTITY;
        apply(ModelKind::Cow, "head", true, &mut head);
        let total = global * part.local_transform_pose(Matrix4::from_scale(1.0), head);
        // CowModel : (false, 10, 4, 2, 2, 24) → tête `S(1)` ·
        // `T(0, 10/16, 4/16)`.
        let expected = global
            * Matrix4::from_translation(cgmath::vec3(0.0, 10.0 / 16.0, 4.0 / 16.0))
            * pivot;
        for p in [
            cgmath::Point3::new(0.0_f32, 0.0, 0.0),
            cgmath::Point3::new(1.0, -2.0, 3.5),
        ] {
            let a = total.transform_point(p);
            let b = expected.transform_point(p);
            assert!((a.x - b.x).abs() < 1e-6 && (a.y - b.y).abs() < 1e-6);
            assert!((a.z - b.z).abs() < 1e-6);
        }

        let mut body = PartPose::IDENTITY;
        apply(ModelKind::Cow, "body", true, &mut body);
        let total = global * part.local_transform_pose(Matrix4::from_scale(1.0), body);
        // Corps : `S(0.5)` · `T(0, 24/16, 0)`.
        let expected = global
            * Matrix4::from_scale(0.5_f32)
            * Matrix4::from_translation(cgmath::vec3(0.0, 24.0 / 16.0, 0.0))
            * pivot;
        let a = total.transform_point(cgmath::Point3::new(1.0_f32, -2.0, 3.5));
        let b = expected.transform_point(cgmath::Point3::new(1.0_f32, -2.0, 3.5));
        assert!((a.x - b.x).abs() < 1e-6 && (a.y - b.y).abs() < 1e-6);
        assert!((a.z - b.z).abs() < 1e-6);
    }

    /// L'application transmet les valeurs Java telles quelles (sans division
    /// par 0.5) et l'adulte n'est pas modifié.
    #[test]
    fn application_et_non_regression_adulte() {
        let mut baby = PartPose::IDENTITY;
        apply(ModelKind::Zombie, "head", true, &mut baby);
        // `HumanoidModel` : `(true, 16, 0, 2, 2, 24)`, `scaleHead` →
        // `1.5 / 2 = 0.75`, puis `T(0, 16/16, 0)`.
        assert_eq!(baby.pre_scale, [0.75; 3]);
        assert_eq!(baby.pre_offset, [0.0, 16.0, 0.0]);

        let mut adult = PartPose::IDENTITY;
        apply(ModelKind::Zombie, "head", false, &mut adult);
        assert_eq!(adult, PartPose::IDENTITY);

        // Partie non listée (enfant imbriqué) : la transformation vient du
        // parent, pas d'un second facteur.
        let mut nested = PartPose::IDENTITY;
        apply(ModelKind::Zombie, "real_head", true, &mut nested);
        assert_eq!(nested, PartPose::IDENTITY);

        // Échelles globales bébé des renderers (`VillagerRenderer`,
        // `StriderRenderer`) : 0.5 ; aucun autre modèle n'en a.
        assert_eq!(renderer_baby_scale(ModelKind::Villager), 0.5);
        assert_eq!(renderer_baby_scale(ModelKind::Strider), 0.5);
        assert_eq!(renderer_baby_scale(ModelKind::WanderingTrader), 1.0);
        assert_eq!(renderer_baby_scale(ModelKind::Turtle), 1.0);
        assert_eq!(renderer_baby_scale(ModelKind::Cow), 1.0);
        assert!(is_baby(0.5));
        assert!(!is_baby(1.0));
        assert!(!is_baby(4.0));
        assert!(!is_baby(6.0));
    }
}
