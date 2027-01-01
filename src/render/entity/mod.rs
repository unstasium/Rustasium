// render/entity/mod.rs - Entités articulées (modèles Vanilla 1.20.1).
//
// Portage de `net.minecraft.client.model` :
//   - `geom/ModelPart.java`                                  → `model.rs`
//   - `HumanoidModel`/`ZombieModel`/`SkeletonModel`          → `models/humanoid.rs`
//   - `CreeperModel`                                         → `models/creeper.rs`
//   - `QuadrupedModel`/`CowModel`/`PigModel`/`SheepModel`    → `models/quadruped.rs`
//   - `AnimationUtils` + `setupAnim`                         → `animate.rs`
//   - textures `assets/minecraft/textures/entity/**`         → `texture.rs`
//   - `entity.wgsl` : sommet monde + UV + teinte, fragment échantillonnant la
//     texture du modèle (une texture et un bind group par `ModelKind`).
//
// **Registre COMPLET des familles 1.20.1** : chaque mob du registre a son
// `ModelKind` (texture Vanilla exacte, chemin du `*Renderer.java` client) et
// sa géométrie portée dans `models/<famille>.rs` (`// MCP: XxxModel.java`).
// `models::builder` reste l'ancien chemin de secours pour l'aperçu ; le rendu
// principal passe par `models::build(kind)` et `animate.rs`.
//
// Couches : `entity_layers_ext` empile la couche de base, les overlays de
// variante puis l'équipement. Trois overlays ont une géométrie propre :
// la laine du mouton (`SheepFurModel`), l'armure de cheval (`HORSE_ARMOR`,
// +0.1) et le décor de lama (`LLAMA_DECOR`, +0.5).
//
// Interface gelée pour `app/**` et `entity/**` : `ModelKind`, `EntityRenderData`
// et `Renderer::set_entities`.
pub mod animate;
pub mod animation;
pub mod armor_stand;
pub mod baby;
pub mod decoration;
pub mod equipment;
pub mod glint;
pub mod guardian_beam;
pub mod held;
pub mod leash;
pub mod model;
pub mod models;
pub mod projectile;
pub mod stuck;
pub mod texture;
pub mod variants;
pub mod vehicle;

use bytemuck::{Pod, Zeroable};

use crate::render::atlas_dynamic::FastStringMap;

pub use animation::{
    AxolotlRotationValues, EntityAnimationState, HumanoidArmPose, IllagerArmPose, PiglinArmPose,
    WardenRenderPose,
};
pub use baby::{BabyGroup, BabyPartTransform};
pub use equipment::{EntityEquipment, EntityLayer, HeldItem};
pub use variants::{EntityVariant, EntityVisualData};

/// Famille de modèle articulé (une texture Vanilla par famille).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ModelKind {
    Zombie,
    Skeleton,
    Creeper,
    Cow,
    Pig,
    Sheep,
    Spider,
    CaveSpider,
    Enderman,
    Chicken,
    Rabbit,
    Wolf,
    Fox,
    Cat,
    Ocelot,
    Villager,
    WanderingTrader,
    IronGolem,
    SnowGolem,
    Slime,
    MagmaCube,
    Bat,
    Squid,
    GlowSquid,
    Cod,
    Salmon,
    Pufferfish,
    TropicalFish,
    Horse,
    Donkey,
    Mule,
    SkeletonHorse,
    ZombieHorse,
    Llama,
    Ghast,
    Blaze,
    Phantom,
    Guardian,
    ElderGuardian,
    Hoglin,
    Zoglin,
    Piglin,
    PiglinBrute,
    ZombifiedPiglin,
    Strider,
    Tadpole,
    Allay,
    Bee,
    Axolotl,
    Goat,
    Panda,
    Parrot,
    PolarBear,
    Dolphin,
    Turtle,
    Frog,
    Warden,
    EnderDragon,
    Wither,
    Silverfish,
    Endermite,
    Vex,
    Illusioner,
    Evoker,
    Vindicator,
    Pillager,
    Ravager,
    Witch,
    Shulker,
    Drowned,
    Husk,
    Stray,
    WitherSkeleton,
    ZombieVillager,
    Camel,
    Sniffer,
    Mooshroom,
}

impl ModelKind {
    /// Nombre de familles (taille des tables indexées par `index()`).
    pub const COUNT: usize = 77;

    /// Toutes les familles, dans l'ordre des `index()` (et des bind groups).
    pub const ALL: [ModelKind; Self::COUNT] = [
        ModelKind::Zombie,
        ModelKind::Skeleton,
        ModelKind::Creeper,
        ModelKind::Cow,
        ModelKind::Pig,
        ModelKind::Sheep,
        ModelKind::Spider,
        ModelKind::CaveSpider,
        ModelKind::Enderman,
        ModelKind::Chicken,
        ModelKind::Rabbit,
        ModelKind::Wolf,
        ModelKind::Fox,
        ModelKind::Cat,
        ModelKind::Ocelot,
        ModelKind::Villager,
        ModelKind::WanderingTrader,
        ModelKind::IronGolem,
        ModelKind::SnowGolem,
        ModelKind::Slime,
        ModelKind::MagmaCube,
        ModelKind::Bat,
        ModelKind::Squid,
        ModelKind::GlowSquid,
        ModelKind::Cod,
        ModelKind::Salmon,
        ModelKind::Pufferfish,
        ModelKind::TropicalFish,
        ModelKind::Horse,
        ModelKind::Donkey,
        ModelKind::Mule,
        ModelKind::SkeletonHorse,
        ModelKind::ZombieHorse,
        ModelKind::Llama,
        ModelKind::Ghast,
        ModelKind::Blaze,
        ModelKind::Phantom,
        ModelKind::Guardian,
        ModelKind::ElderGuardian,
        ModelKind::Hoglin,
        ModelKind::Zoglin,
        ModelKind::Piglin,
        ModelKind::PiglinBrute,
        ModelKind::ZombifiedPiglin,
        ModelKind::Strider,
        ModelKind::Tadpole,
        ModelKind::Allay,
        ModelKind::Bee,
        ModelKind::Axolotl,
        ModelKind::Goat,
        ModelKind::Panda,
        ModelKind::Parrot,
        ModelKind::PolarBear,
        ModelKind::Dolphin,
        ModelKind::Turtle,
        ModelKind::Frog,
        ModelKind::Warden,
        ModelKind::EnderDragon,
        ModelKind::Wither,
        ModelKind::Silverfish,
        ModelKind::Endermite,
        ModelKind::Vex,
        ModelKind::Illusioner,
        ModelKind::Evoker,
        ModelKind::Vindicator,
        ModelKind::Pillager,
        ModelKind::Ravager,
        ModelKind::Witch,
        ModelKind::Shulker,
        ModelKind::Drowned,
        ModelKind::Husk,
        ModelKind::Stray,
        ModelKind::WitherSkeleton,
        ModelKind::ZombieVillager,
        ModelKind::Camel,
        ModelKind::Sniffer,
        ModelKind::Mooshroom,
    ];

    /// Index de la famille (bind group, modèle partagé).
    pub fn index(self) -> usize {
        match self {
            ModelKind::Zombie => 0,
            ModelKind::Skeleton => 1,
            ModelKind::Creeper => 2,
            ModelKind::Cow => 3,
            ModelKind::Pig => 4,
            ModelKind::Sheep => 5,
            ModelKind::Spider => 6,
            ModelKind::CaveSpider => 7,
            ModelKind::Enderman => 8,
            ModelKind::Chicken => 9,
            ModelKind::Rabbit => 10,
            ModelKind::Wolf => 11,
            ModelKind::Fox => 12,
            ModelKind::Cat => 13,
            ModelKind::Ocelot => 14,
            ModelKind::Villager => 15,
            ModelKind::WanderingTrader => 16,
            ModelKind::IronGolem => 17,
            ModelKind::SnowGolem => 18,
            ModelKind::Slime => 19,
            ModelKind::MagmaCube => 20,
            ModelKind::Bat => 21,
            ModelKind::Squid => 22,
            ModelKind::GlowSquid => 23,
            ModelKind::Cod => 24,
            ModelKind::Salmon => 25,
            ModelKind::Pufferfish => 26,
            ModelKind::TropicalFish => 27,
            ModelKind::Horse => 28,
            ModelKind::Donkey => 29,
            ModelKind::Mule => 30,
            ModelKind::SkeletonHorse => 31,
            ModelKind::ZombieHorse => 32,
            ModelKind::Llama => 33,
            ModelKind::Ghast => 34,
            ModelKind::Blaze => 35,
            ModelKind::Phantom => 36,
            ModelKind::Guardian => 37,
            ModelKind::ElderGuardian => 38,
            ModelKind::Hoglin => 39,
            ModelKind::Zoglin => 40,
            ModelKind::Piglin => 41,
            ModelKind::PiglinBrute => 42,
            ModelKind::ZombifiedPiglin => 43,
            ModelKind::Strider => 44,
            ModelKind::Tadpole => 45,
            ModelKind::Allay => 46,
            ModelKind::Bee => 47,
            ModelKind::Axolotl => 48,
            ModelKind::Goat => 49,
            ModelKind::Panda => 50,
            ModelKind::Parrot => 51,
            ModelKind::PolarBear => 52,
            ModelKind::Dolphin => 53,
            ModelKind::Turtle => 54,
            ModelKind::Frog => 55,
            ModelKind::Warden => 56,
            ModelKind::EnderDragon => 57,
            ModelKind::Wither => 58,
            ModelKind::Silverfish => 59,
            ModelKind::Endermite => 60,
            ModelKind::Vex => 61,
            ModelKind::Illusioner => 62,
            ModelKind::Evoker => 63,
            ModelKind::Vindicator => 64,
            ModelKind::Pillager => 65,
            ModelKind::Ravager => 66,
            ModelKind::Witch => 67,
            ModelKind::Shulker => 68,
            ModelKind::Drowned => 69,
            ModelKind::Husk => 70,
            ModelKind::Stray => 71,
            ModelKind::WitherSkeleton => 72,
            ModelKind::ZombieVillager => 73,
            ModelKind::Camel => 74,
            ModelKind::Sniffer => 75,
            ModelKind::Mooshroom => 76,
        }
    }

    /// Builder géométrique provisoire de la famille (`models::builder`).
    pub fn builder(self) -> models::BuilderKind {
        models::builder(self)
    }

    /// Chemin de la texture Vanilla, relatif à `./assets`.
    pub fn texture_path(self) -> &'static str {
        models::texture_path(self)
    }

    /// Couleur de repli (texture absente) : teinte unie du modèle, documentée
    /// pour que le pipeline reste fonctionnel sans le JAR Vanilla.
    pub fn fallback_color(self) -> [u8; 4] {
        match self {
            ModelKind::Zombie => [62, 105, 45, 255],
            ModelKind::Skeleton => [188, 188, 188, 255],
            ModelKind::Creeper => [90, 175, 80, 255],
            ModelKind::Cow => [68, 54, 38, 255],
            ModelKind::Pig => [240, 150, 145, 255],
            ModelKind::Sheep => [225, 225, 225, 255],
            ModelKind::Spider => [40, 30, 30, 255],
            ModelKind::CaveSpider => [30, 45, 90, 255],
            ModelKind::Enderman => [16, 16, 20, 255],
            ModelKind::Chicken => [225, 225, 225, 255],
            ModelKind::Rabbit => [140, 105, 80, 255],
            ModelKind::Wolf => [200, 200, 200, 255],
            ModelKind::Fox => [200, 110, 50, 255],
            ModelKind::Cat => [220, 180, 140, 255],
            ModelKind::Ocelot => [220, 170, 90, 255],
            ModelKind::Villager => [150, 110, 80, 255],
            ModelKind::WanderingTrader => [80, 100, 140, 255],
            ModelKind::IronGolem => [190, 180, 160, 255],
            ModelKind::SnowGolem => [240, 240, 240, 255],
            ModelKind::Slime => [100, 190, 100, 255],
            ModelKind::MagmaCube => [80, 40, 20, 255],
            ModelKind::Bat => [60, 50, 45, 255],
            ModelKind::Squid => [50, 60, 100, 255],
            ModelKind::GlowSquid => [60, 200, 190, 255],
            ModelKind::Cod => [180, 150, 120, 255],
            ModelKind::Salmon => [200, 110, 90, 255],
            ModelKind::Pufferfish => [220, 190, 90, 255],
            ModelKind::TropicalFish => [230, 150, 60, 255],
            ModelKind::Horse => [150, 110, 70, 255],
            ModelKind::Donkey => [130, 110, 90, 255],
            ModelKind::Mule => [110, 90, 70, 255],
            ModelKind::SkeletonHorse => [200, 200, 190, 255],
            ModelKind::ZombieHorse => [90, 140, 90, 255],
            ModelKind::Llama => [220, 200, 170, 255],
            ModelKind::Ghast => [240, 240, 240, 255],
            ModelKind::Blaze => [220, 180, 60, 255],
            ModelKind::Phantom => [40, 60, 90, 255],
            ModelKind::Guardian => [80, 140, 130, 255],
            ModelKind::ElderGuardian => [90, 150, 140, 255],
            ModelKind::Hoglin => [200, 140, 120, 255],
            ModelKind::Zoglin => [180, 120, 110, 255],
            ModelKind::Piglin => [190, 140, 120, 255],
            ModelKind::PiglinBrute => [170, 120, 100, 255],
            ModelKind::ZombifiedPiglin => [110, 160, 110, 255],
            ModelKind::Strider => [180, 80, 80, 255],
            ModelKind::Tadpole => [90, 70, 50, 255],
            ModelKind::Allay => [90, 150, 220, 255],
            ModelKind::Bee => [220, 180, 60, 255],
            ModelKind::Axolotl => [230, 150, 190, 255],
            ModelKind::Goat => [190, 180, 160, 255],
            ModelKind::Panda => [230, 230, 230, 255],
            ModelKind::Parrot => [200, 60, 60, 255],
            ModelKind::PolarBear => [230, 230, 220, 255],
            ModelKind::Dolphin => [130, 150, 180, 255],
            ModelKind::Turtle => [90, 140, 90, 255],
            ModelKind::Frog => [110, 160, 80, 255],
            ModelKind::Warden => [40, 80, 90, 255],
            ModelKind::EnderDragon => [20, 20, 30, 255],
            ModelKind::Wither => [50, 50, 55, 255],
            ModelKind::Silverfish => [140, 140, 150, 255],
            ModelKind::Endermite => [90, 60, 110, 255],
            ModelKind::Vex => [120, 160, 190, 255],
            ModelKind::Illusioner => [150, 180, 200, 255],
            ModelKind::Evoker => [140, 130, 120, 255],
            ModelKind::Vindicator => [130, 130, 130, 255],
            ModelKind::Pillager => [120, 120, 120, 255],
            ModelKind::Ravager => [100, 80, 70, 255],
            ModelKind::Witch => [60, 50, 60, 255],
            ModelKind::Shulker => [160, 120, 160, 255],
            ModelKind::Drowned => [70, 140, 120, 255],
            ModelKind::Husk => [140, 120, 80, 255],
            ModelKind::Stray => [180, 190, 200, 255],
            ModelKind::WitherSkeleton => [40, 40, 45, 255],
            ModelKind::ZombieVillager => [110, 150, 110, 255],
            ModelKind::Camel => [220, 190, 130, 255],
            ModelKind::Sniffer => [180, 90, 80, 255],
            ModelKind::Mooshroom => [150, 60, 60, 255],
        }
    }
}

/// Données de rendu d'une entité articulée (interface gelée pour `app/**`).
///
/// Les données optionnelles ajoutées dans cette vague (variante de texture,
/// équipement, état d'animation, proportions bébé) vivent dans
/// [`EntityVisualData`] : l'interface historique garde exactement les mêmes
/// champs, donc les littéraux de `entity/mob.rs`/`app/frame.rs` compilent sans
/// modification. L'app branchera `Renderer::set_entities` sur
/// [`entity_layers_ext`] et remplira `EntityVisualData` quand elle le pourra.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EntityRenderData {
    /// Famille de modèle.
    pub model: ModelKind,
    /// Pieds de l'entité (le modèle repose exactement dessus).
    pub position: [f32; 3],
    /// Lacet du corps en degrés (0 = +Z comme Vanilla).
    pub yaw: f32,
    /// Lacet de la tête en degrés, relatif au corps.
    pub head_yaw: f32,
    /// Tangage de la tête en degrés.
    pub head_pitch: f32,
    /// Phase de marche 0..1 (un cycle complet = deux pas).
    pub limb_swing: f32,
    /// Amplitude de marche 0..1.
    pub limb_swing_amount: f32,
    /// Échelle d'âge / d'espèce de base (1.0 adulte, 0.5 bébé, 6.0 géant).
    pub scale: f32,
    /// Échelle par axe du renderer Vanilla (`XxxRenderer.scale`, appliquée
    /// après `scale(-1, -1, 1)` et avant `translate(0, -1.501, 0)`), ex.
    /// villageois/illagers/sorcière `0.9375`, husk `1.0625`, ours polaire et
    /// wither squelette `1.2`, ghast `4.5`, chauve-souris `0.35`, slime
    /// `[f3, 1/f3, f3]`. `[1.0; 3]` par défaut (aucune échelle renderer).
    pub renderer_scale: [f32; 3],
}

/// Sommet d'un modèle d'entité : position **monde**, UV de la texture et teinte.
#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Pod, Zeroable)]
pub struct EntityVertex {
    pub position: [f32; 3], // offset 0
    pub uv: [f32; 2],       // offset 12
    pub tint: [f32; 4],     // offset 20 (blanc ; flash de dégâts Vanilla)
    /// `[block_light, sky_light]` 0..15 (lightmap `LightTexture`).
    pub light: [f32; 2], // offset 36
}

impl EntityVertex {
    /// Disposition des attributs (`offset_of!` garantit le layout décrit).
    pub fn desc() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<EntityVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: std::mem::offset_of!(EntityVertex, position) as wgpu::BufferAddress,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: std::mem::offset_of!(EntityVertex, uv) as wgpu::BufferAddress,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: std::mem::offset_of!(EntityVertex, tint) as wgpu::BufferAddress,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: std::mem::offset_of!(EntityVertex, light) as wgpu::BufferAddress,
                    shader_location: 3,
                    format: wgpu::VertexFormat::Float32x2,
                },
            ],
        }
    }
}

/// `EnderDragonRenderer.DRAGON_EXPLODING_LOCATION` : texture blanche de la
/// passe alpha de mort (`RenderType.dragonExplosionAlpha`).
pub const DRAGON_EXPLODING_TEXTURE: &str =
    "minecraft/textures/entity/enderdragon/dragon_exploding.png";

/// Géométrie d'une entité : modèle + animation (`setupAnim`) + transformation
/// monde. Chemin historique sans `EntityVisualData` (variantes/équipement) :
/// rotations `animate::pose` seules, mais proportions bébé
/// (`baby::apply` : `S(cible)·T(offset)` Java) comprises. Pure, testable sans
/// GPU.
pub fn entity_vertices(data: &EntityRenderData) -> (Vec<EntityVertex>, Vec<u32>) {
    let model = models::template(data.model);
    if data.model == ModelKind::EnderDragon {
        // `DragonModel.renderToBuffer` : animation complète (couleur/queue/
        // ailes) même hors `EntityVisualData` (échantillons par défaut).
        let transform = models::ender_dragon::render_world_transform(data, None);
        let mut vertices = Vec::new();
        models::ender_dragon::render_animated(
            model,
            models::tex_size(data.model),
            transform,
            None,
            &mut vertices,
        );
        let indices = model::quad_indices(vertices.len());
        return (vertices, indices);
    }
    let transform = model::world_transform(data);
    let baby = baby::is_baby(data.scale);
    let pose = |name: &str, base: [f32; 3]| {
        let mut p = model::PartPose::rotation_only(animate::part_rotation(data, name, base));
        baby::apply(data.model, name, baby, &mut p);
        p
    };
    model::model_vertices_ext(model, models::tex_size(data.model), transform, &pose)
}

/// Source WGSL de la silhouette lumineuse (`Glowing`, pass dédié).
pub const ENTITY_GLOW_WGSL: &str = include_str!("entity_glow.wgsl");

/// Source WGSL des couches émissives (`WardenEmissiveLayer`).
pub const ENTITY_EMISSIVE_WGSL: &str = include_str!("entity_emissive.wgsl");

/// Source WGSL des couches « énergie swirl » (`EnergySwirlLayer`).
pub const ENTITY_SWIRL_WGSL: &str = include_str!("energy_swirl.wgsl");

/// Source WGSL de la passe `RenderType.dragonExplosionAlpha`
/// (`dragon_exploding.png` en mort).
pub const ENTITY_ALPHA_WGSL: &str = include_str!("entity_alpha.wgsl");

/// Source WGSL de la passe `RenderType.entityDecal` (corps du dragon en mort).
pub const ENTITY_DECAL_WGSL: &str = include_str!("entity_decal.wgsl");

/// Décalage UV de `EnergySwirlLayer.render` pour `f = tickCount + partialTick` :
/// `x = xOffset(f) % 1`, `y = f × 0,01 % 1` (Java `float` modulo, même
/// signe que le dividende ; le sampler `Repeat` boucle de toute façon).
///
/// `xOffset` : creeper `f × 0,01` (`CreeperPowerLayer`), wither
/// `cos(f × 0,02) × 3` (`WitherArmorLayer`).
pub fn energy_swirl_uv_offset(model: ModelKind, f: f32) -> [f32; 2] {
    let x = match model {
        ModelKind::Creeper => f * 0.01,
        ModelKind::Wither => (f * 0.02).cos() * 3.0,
        _ => 0.0,
    };
    [x % 1.0, (f * 0.01) % 1.0]
}

/// Décale les UV d'une couche (`TextureMat` translation de `EnergySwirlLayer`).
pub fn shift_uv(vertices: &mut [EntityVertex], du: f32, dv: f32) {
    for vertex in vertices {
        vertex.uv[0] += du;
        vertex.uv[1] += dv;
    }
}

/// Multiplie la teinte de tous les sommets par `tint` (couleur de couche
/// `RenderLayer.renderToBuffer` : laine teintée, alpha des pulsations Warden,
/// `(0,5, 0,5, 0,5, 1)` d'`EnergySwirlLayer`). Les sommets des couches sont
/// **pré-teintés** ; `EntityLayer::tint` reste la métadonnée de couche.
pub fn multiply_tint(vertices: &mut [EntityVertex], tint: [f32; 4]) {
    // Teinte blanche = aucune modification : la quasi-totalité des modèles
    // n'a pas de teinte de variante. Évite un parcours mémoire de tous les
    // sommets à chaque couche.
    if tint == [1.0, 1.0, 1.0, 1.0] {
        return;
    }
    for vertex in vertices {
        for k in 0..4 {
            vertex.tint[k] *= tint[k];
        }
    }
}

/// Bascule de mort Vanilla, en degrés autour de l'axe Z local de l'entité.
///
/// `LivingEntityRenderer.setupRotations` (l. 184-191) :
/// `f = ((deathTime + partialTick - 1) / 20) * 1.6`, `f = sqrt(f)` borné à 1,
/// puis `mulPose(Axis.ZP.rotationDegrees(f * getFlipDegrees()))` — `90°` par
/// défaut (`LivingEntityRenderer.getFlipDegrees`, l. 213-215). `death_time`
/// est ici en **ticks** ; le `partialTick` n'est pas encore interpolé pour les
/// mobs (`EntityRenderData` ne porte que la pose du tick).
pub fn death_tilt_degrees(death_time: f32) -> f32 {
    let f = (((death_time - 1.0) / 20.0) * 1.6).max(0.0).sqrt().min(1.0);
    f * 90.0
}

/// Matrice monde de la bascule de mort, appliquée autour des **pieds** de
/// l'entité et de l'axe `Ry(yaw) * +Z` (l'ordre `T · Ry · Rz · S · T0` de
/// `LivingEntityRenderer.render`/`setupRotations`).
fn death_tilt_transform(
    data: &EntityRenderData,
    death_time: f32,
) -> Option<cgmath::Matrix4<f32>> {
    let degrees = death_tilt_degrees(death_time);
    if degrees <= 0.0 {
        return None;
    }
    let yaw = (180.0 - data.yaw).to_radians();
    let axis = cgmath::Vector3::new(yaw.sin(), 0.0, yaw.cos());
    let pos = cgmath::Vector3::new(data.position[0], data.position[1], data.position[2]);
    Some(
        cgmath::Matrix4::from_translation(pos)
            * cgmath::Matrix4::from_axis_angle(axis, cgmath::Rad(degrees.to_radians()))
            * cgmath::Matrix4::from_translation(-pos),
    )
}

/// `PandaRenderer.setupRotations` (1.20.1) : transformations de pose du
/// panda (roulade, assise, allongé sur le dos, tremblement effrayé).
///
/// Renvoie la matrice monde équivalente à la pose `PandaRenderer` placée
/// après le yaw de l'entité (`T(pos) · Ry(yaw) · M_local · Ry(−yaw) · T(−pos)`)
/// pour des sommets déjà en espace monde. `None` si toutes les quantités
/// sont nulles.
fn panda_render_transform(
    data: &EntityRenderData,
    st: &EntityAnimationState,
) -> Option<cgmath::Matrix4<f32>> {
    use cgmath::{Matrix4, Rad, Vector3};
    let baby = data.scale < 0.999;
    let xrot = data.head_pitch;
    let mut local = Matrix4::identity();
    let mut any = false;
    let mut t = |m: &mut Matrix4<f32>, y: f32| {
        *m = *m * Matrix4::from_translation(Vector3::new(0.0, y, 0.0));
    };
    let mut rx = |m: &mut Matrix4<f32>, deg: f32| {
        *m = *m * Matrix4::from_angle_x(Rad(deg.to_radians()));
    };

    // Roulade (`rollCounter > 0`) : `getAngle` interpole entre les paliers
    // tous les 7 ticks ; `f1` = 0,3 (bébé) / 0,8.
    let i = st.panda_roll_counter;
    if i > 0 && i < 32 {
        let j = i + 1;
        let f1 = if baby { 0.3 } else { 0.8 };
        let get_angle = |fi: f32, fj: f32, jj: i32, threshold: i32| -> f32 {
            if jj < threshold {
                fi + (fj - fi) * st.partial_tick
            } else {
                fi
            }
        };
        if i < 8 {
            let f3 = 90.0 * i as f32 / 7.0;
            let f4 = 90.0 * j as f32 / 7.0;
            let f2 = get_angle(f3, f4, j, 8);
            t(&mut local, (f1 + 0.2) * (f2 / 90.0));
            rx(&mut local, -f2);
            any = true;
        } else if i < 16 {
            let f13 = (i as f32 - 8.0) / 7.0;
            let f16 = 90.0 + 90.0 * f13;
            let f5 = 90.0 + 90.0 * (j as f32 - 8.0) / 7.0;
            let f10 = get_angle(f16, f5, j, 16);
            t(&mut local, f1 + 0.2 + (f1 - 0.2) * (f10 - 90.0) / 90.0);
            rx(&mut local, -f10);
            any = true;
        } else if i < 24 {
            let f14 = (i as f32 - 16.0) / 7.0;
            let f17 = 180.0 + 90.0 * f14;
            let f19 = 180.0 + 90.0 * (j as f32 - 16.0) / 7.0;
            let f11 = get_angle(f17, f19, j, 24);
            t(&mut local, f1 + f1 * (270.0 - f11) / 90.0);
            rx(&mut local, -f11);
            any = true;
        } else {
            let f15 = (i as f32 - 24.0) / 7.0;
            let f18 = 270.0 + 90.0 * f15;
            let f20 = 270.0 + 90.0 * (j as f32 - 24.0) / 7.0;
            let f12 = get_angle(f18, f20, j, 32);
            t(&mut local, f1 * ((360.0 - f12) / 90.0));
            rx(&mut local, -f12);
            any = true;
        }
    }

    // Assise : `getSitAmount(partialTick)`.
    let sit = st.panda_sit_amount;
    if sit > 0.0 {
        t(&mut local, 0.8 * sit);
        rx(&mut local, xrot + (xrot + 90.0 - xrot) * sit);
        t(&mut local, -1.0 * sit);
        if st.panda_scared {
            let tick = st.age_in_ticks.floor();
            let f7 = (tick * 1.25).cos() * std::f32::consts::PI * 0.05;
            local = local * Matrix4::from_angle_y(Rad(f7.to_radians()));
            if baby {
                t(&mut local, 0.8);
                local = local * Matrix4::from_translation(Vector3::new(0.0, 0.0, 0.55));
            }
        }
        any = true;
    }

    // Allongé sur le dos : `getLieOnBackAmount(partialTick)`.
    let lie = st.panda_lie_on_back_amount;
    if lie > 0.0 {
        let f9 = if baby { 0.5 } else { 1.3 };
        t(&mut local, f9 * lie);
        rx(&mut local, xrot + (xrot + 180.0 - xrot) * lie);
        any = true;
    }

    if !any {
        return None;
    }
    use cgmath::SquareMatrix;
    let yaw = (180.0 - data.yaw).to_radians();
    let r = Matrix4::from_angle_y(Rad(yaw));
    let r_inv = r.invert().unwrap_or_else(Matrix4::identity);
    let pos = Vector3::new(data.position[0], data.position[1], data.position[2]);
    let to = Matrix4::from_translation(pos);
    let from = Matrix4::from_translation(-pos);
    Some(to * r * local * r_inv * from)
}

/// Couche `IronGolemCrackinessLayer` (`IronGolem.Crackiness` : 0 = HIGH,
/// 1 = MEDIUM, 2 = LOW, 3 = NONE). `None` pour un golem intact.
pub fn iron_golem_crack_texture(crackiness: u8) -> Option<&'static str> {
    Some(match crackiness {
        0 => "minecraft/textures/entity/iron_golem/iron_golem_crackiness_high.png",
        1 => "minecraft/textures/entity/iron_golem/iron_golem_crackiness_medium.png",
        2 => "minecraft/textures/entity/iron_golem/iron_golem_crackiness_low.png",
        _ => return None,
    })
}

/// `WitherBossRenderer.getTextureLocation` : la texture d'invulnérabilité
/// (`wither_invulnerable.png`) clignote pendant `Invul` ticks de naissance
/// (`Invul > 0 && (Invul > 80 || Invul / 5 % 2 != 1)`).
pub fn wither_uses_invulnerable_texture(invulnerable_ticks: i32) -> bool {
    invulnerable_ticks > 0
        && (invulnerable_ticks > 80 || invulnerable_ticks / 5 % 2 != 1)
}

/// Couches étendues d'une entité : modèle de base (variante de texture),
/// overlay de variante (laine, profession, motif…) et équipement (armures,
/// objets tenus). Chaque couche porte sa texture ; l'app peut les lier dans
/// l'ordre retourné (base puis overlays puis équipement).
///
/// Les variantes/états sont optionnels : `EntityVisualData::default()` produit
/// exactement la couche de base historique de `entity_vertices`.
pub fn entity_layers_ext(data: &EntityRenderData, visuals: &EntityVisualData) -> Vec<EntityLayer> {
    let mut layers = Vec::new();
    visit_entity_layers(
        data,
        visuals,
        |texture_path, tint, item_atlas, emissive, energy_swirl, explosion, decal, vertices, indices| {
            layers.push(EntityLayer {
                texture_path: texture_path.to_string(),
                tint,
                vertices: vertices.to_vec(),
                indices: indices.to_vec(),
                item_atlas,
                emissive,
                energy_swirl,
                explosion,
                decal,
            });
        },
    );
    layers
}

/// État préparé d'une entité (après `setupRotations`/tremblement) : données
/// transformées, matrice monde, taille de texture, transformation panda et
/// identité de la couche de base.
struct PreparedEntity {
    data: EntityRenderData,
    transform: cgmath::Matrix4<f32>,
    tex_size: [u32; 2],
    panda_transform: Option<cgmath::Matrix4<f32>>,
    base_path: &'static str,
    base_tint: [f32; 4],
}

fn prepare_entity(data: &EntityRenderData, visuals: &EntityVisualData) -> PreparedEntity {
    // `LivingEntityRenderer.setupRotations` : `isShaking`
    // (`Entity.isFullyFrozen`, ou `ZombieVillager.isConverting`, ou
    // `Strider.isSuffocating`) ajoute `cos(tickCount × 3,25) × π × 0,4`
    // degrés au lacet du corps ; la tête garde son orientation absolue.
    let mut shaken = *data;
    let shaking = visuals.animation.shaking
        || (data.model == ModelKind::Strider && visuals.animation.strider_suffocating);
    if shaking {
        let shake = ((visuals.animation.age_in_ticks * 3.25).cos()
            * std::f32::consts::PI
            * 0.4) as f32;
        shaken.yaw += shake;
        shaken.head_yaw -= shake;
    }
    // `LivingEntityRenderer.render` l.80-84 : tête en bas → `xRot` et le lacet
    // relatif de la tête sont multipliés par −1 avant `setupAnim`.
    if visuals.upside_down {
        shaken.head_pitch = -shaken.head_pitch;
        shaken.head_yaw = -shaken.head_yaw;
    }
    let transform = if shaken.model == ModelKind::EnderDragon {
        // `EnderDragonRenderer.render` : transformée propre (pas de
        // `LivingEntityRenderer.setupRotations`), voir
        // `models::ender_dragon::render_world_transform`.
        models::ender_dragon::render_world_transform(&shaken, visuals.dragon.as_deref())
    } else if visuals.upside_down {
        model::world_transform_upside_down(&shaken, visuals.upside_down_height)
    } else {
        model::world_transform(&shaken)
    };
    let tex_size = models::tex_size(shaken.model);
    let panda_transform = if shaken.model == ModelKind::Panda {
        panda_render_transform(&shaken, &visuals.animation)
    } else {
        None
    };
    let base_path = if shaken.model == ModelKind::Wither
        && wither_uses_invulnerable_texture(visuals.animation.wither_invulnerable_ticks)
    {
        "minecraft/textures/entity/wither/wither_invulnerable.png"
    } else if shaken.model == ModelKind::Strider
        && visuals.animation.strider_suffocating
    {
        // `StriderRenderer.getTextureLocation` : `strider_cold.png` quand
        // `Strider.isSuffocating()`.
        "minecraft/textures/entity/strider/strider_cold.png"
    } else if visuals.variant.matches_kind(shaken.model) {
        // Renard endormi : texture `*_sleep.png` dédiée.
        if visuals.animation.sleeping {
            if let EntityVariant::Fox(fox) = visuals.variant {
                fox.sleep_texture_path()
            } else {
                visuals.texture_path(shaken.model)
            }
        } else {
            visuals.texture_path(shaken.model)
        }
    } else {
        shaken.model.texture_path()
    };
    let base_tint = if visuals.variant.matches_kind(shaken.model) {
        visuals.variant.tint()
    } else {
        variants::NO_TINT
    };
    PreparedEntity {
        data: shaken,
        transform,
        tex_size,
        panda_transform,
        base_path,
        base_tint,
    }
}

/// Rend la géométrie de base préparée dans des tampons réutilisables (sommets
/// + indices ajoutés à partir de leur longueur courante), puis lui applique les
/// transformations visuelles finales.
fn render_base_geometry(
    prepared: &PreparedEntity,
    visuals: &EntityVisualData,
    out_vertices: &mut Vec<EntityVertex>,
    out_indices: &mut Vec<u32>,
) {
    let model = base_model_template(prepared.data.model, visuals);
    let pose = animation::pose_ext(&prepared.data, &visuals.animation);
    let start = out_vertices.len();
    if prepared.data.model == ModelKind::EnderDragon {
        models::ender_dragon::render_animated(
            model,
            prepared.tex_size,
            prepared.transform,
            visuals.dragon.as_deref(),
            out_vertices,
        );
        model::append_quad_indices(start, out_vertices.len(), out_indices);
    } else {
        model::render_posed_extended_indices(
            model,
            prepared.tex_size,
            prepared.transform,
            &pose,
            out_vertices,
            out_indices,
        );
    }
    multiply_tint(&mut out_vertices[start..], prepared.base_tint);
    apply_visual_transforms(
        &mut out_vertices[start..],
        &prepared.data,
        visuals,
        prepared.panda_transform.as_ref(),
    );
}

/// Couche de base d'une entité : `(sommets, indices)` neufs.
fn base_entity_geometry(
    data: &EntityRenderData,
    visuals: &EntityVisualData,
) -> (Vec<EntityVertex>, Vec<u32>) {
    let prepared = prepare_entity(data, visuals);
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    render_base_geometry(&prepared, visuals, &mut vertices, &mut indices);
    (vertices, indices)
}

/// Applique les transformations finales communes à toutes les couches, dans
/// l'ordre Vanilla : transformation panda, lumière d'entité, bascule de mort,
/// overlay rouge de dégâts puis `render_transform` (entité affichée d'un block
/// entity).
fn apply_visual_transforms(
    vertices: &mut [EntityVertex],
    data: &EntityRenderData,
    visuals: &EntityVisualData,
    panda_transform: Option<&cgmath::Matrix4<f32>>,
) {
    if let Some(m) = panda_transform {
        use cgmath::Transform as _;
        for v in vertices.iter_mut() {
            let p = m.transform_point(cgmath::Point3::new(
                v.position[0],
                v.position[1],
                v.position[2],
            ));
            v.position = [p.x, p.y, p.z];
        }
    }
    let light = visuals.light.map(|packed| {
        (
            crate::world::chunk::light::block_light_of(packed) as f32,
            crate::world::chunk::light::sky_light_of(packed) as f32,
        )
    });
    // `EnderDragonRenderer` étend `EntityRenderer` (pas de bascule de mort
    // `LivingEntityRenderer.setupRotations`).
    let tilt = if data.model == ModelKind::EnderDragon {
        None
    } else {
        death_tilt_transform(data, visuals.animation.death_time * 20.0)
    };
    const RED_OVERLAY_FACTOR: f32 = 1.0 - 178.0 / 255.0;
    // `LivingEntityRenderer.getOverlayCoords` : overlay rouge si
    // `hurtTime > 0 || deathTime > 0` (entiers). `damage_overlay` porte cette
    // condition exacte depuis `Mob::render_visuals_at` ; les valeurs
    // fractionnaires restent acceptées pour les appelants directs/tests qui
    // ne renseignent que `hurt_time`/`death_time`.
    // `EnderDragonRenderer.render` ne passe que `OverlayTexture.pack(0.0F,
    // dragon.hurtTime > 0)` : la mort (`dragonDeathTime > 0`) n'ajoute pas
    // l'overlay rouge au corps/decal.
    let damage = if data.model == ModelKind::EnderDragon {
        visuals
            .dragon
            .as_ref()
            .map_or(visuals.animation.hurt_time > 0.0, |state| state.hurt_overlay)
    } else {
        visuals.animation.damage_overlay
            || visuals.animation.hurt_time > 0.0
            || visuals.animation.death_time > 0.0
    };
    let offset = visuals.render_offset;
    let has_offset = offset != [0.0; 3];
    let render_transform = visuals.render_transform;
    // Cas courant (pas de bascule de mort ni de transformation block entity) :
    // lumière, overlay rouge et offset sont appliqués en **un seul parcours**
    // des sommets au lieu de trois.
    if tilt.is_none() && render_transform.is_none() {
        if light.is_none() && !damage && !has_offset {
            return;
        }
        for v in vertices.iter_mut() {
            if let Some((block, sky)) = light {
                v.light = [block, sky];
            }
            if damage {
                v.tint[1] *= RED_OVERLAY_FACTOR;
                v.tint[2] *= RED_OVERLAY_FACTOR;
            }
            if has_offset {
                v.position[0] += offset[0];
                v.position[1] += offset[1];
                v.position[2] += offset[2];
            }
        }
        return;
    }
    for v in vertices.iter_mut() {
        if let Some((block, sky)) = light {
            v.light = [block, sky];
        }
        if damage {
            v.tint[1] *= RED_OVERLAY_FACTOR;
            v.tint[2] *= RED_OVERLAY_FACTOR;
        }
        if has_offset {
            v.position[0] += offset[0];
            v.position[1] += offset[1];
            v.position[2] += offset[2];
        }
        if let Some(tilt) = &tilt {
            use cgmath::Transform as _;
            let p = tilt.transform_point(cgmath::Point3::new(
                v.position[0],
                v.position[1],
                v.position[2],
            ));
            v.position = [p.x, p.y, p.z];
        }
        if let Some(m) = render_transform {
            let p = m
                * cgmath::Vector4::new(
                    v.position[0],
                    v.position[1],
                    v.position[2],
                    1.0,
                );
            v.position = [p.x, p.y, p.z];
        }
    }
}

/// Modèle de base selon le type (le poisson-globe dépend de `puffState`).
fn base_model_template(
    model: ModelKind,
    visuals: &EntityVisualData,
) -> &'static model::ModelPart {
    if model == ModelKind::Pufferfish {
        match visuals.animation.puffer_puff_state {
            0 => models::pufferfish_small_template(),
            1 => models::pufferfish_mid_template(),
            _ => models::template(ModelKind::Pufferfish),
        }
    } else {
        models::template(model)
    }
}

/// Énumère les couches finalisées d'une entité dans l'ordre de rendu, en
/// passant des emprunts aux géométries (la couche de base transformée est
/// réutilisée telle quelle par les overlays qui partagent sa géométrie : aucun
/// clone intermédiaire). Les tampons `base_*` et `temp_*` sont réutilisés
/// d'une entité à l'autre par les appelants en lot.
#[allow(clippy::too_many_arguments)]
fn visit_entity_layers_scratch<F>(
    data: &EntityRenderData,
    visuals: &EntityVisualData,
    base_v: &mut Vec<EntityVertex>,
    base_i: &mut Vec<u32>,
    temp_v: &mut Vec<EntityVertex>,
    temp_i: &mut Vec<u32>,
    mut emit: F,
) where
    F: FnMut(&str, [f32; 4], bool, bool, bool, bool, bool, &[EntityVertex], &[u32]),
{
    let prepared = prepare_entity(data, visuals);
    let d = &prepared.data;
    let pose = animation::pose_ext(d, &visuals.animation);
    base_v.clear();
    base_i.clear();
    render_base_geometry(&prepared, visuals, base_v, base_i);

    // `EnderDragonRenderer.render` : quand `dragonDeathTime > 0`, le corps
    // n'utilise plus `RENDER_TYPE` mais deux passes :
    //   1. `RenderType.dragonExplosionAlpha` (`dragon_exploding.png`,
    //      `OverlayTexture.NO_OVERLAY`, vert alpha = `dragonDeathTime / 200`) ;
    //   2. `DECAL` (`RenderType.entityDecal`, texture du dragon, overlay rouge
    //      seulement si `hurtTime > 0`) ;
    // suivies de la passe `EYES` commune. Sinon le corps normal est émis.
    let dragon_death_time = if d.model == ModelKind::EnderDragon {
        visuals
            .dragon
            .as_ref()
            .map(|state| state.death_time)
            .unwrap_or(0)
    } else {
        0
    };
    if d.model == ModelKind::EnderDragon && dragon_death_time > 0 {
        let f2 = dragon_death_time as f32 / 200.0;
        temp_v.clear();
        temp_v.extend_from_slice(base_v);
        multiply_tint(temp_v, [1.0, 1.0, 1.0, f2]);
        emit(
            DRAGON_EXPLODING_TEXTURE,
            [1.0, 1.0, 1.0, f2],
            false,
            false,
            false,
            true,
            false,
            temp_v,
            base_i,
        );
        emit(
            prepared.base_path,
            prepared.base_tint,
            false,
            false,
            false,
            false,
            true,
            base_v,
            base_i,
        );
    } else {
        emit(
            prepared.base_path,
            prepared.base_tint,
            false,
            false,
            false,
            false,
            false,
            base_v,
            base_i,
        );
    }

    // `WardenRenderer` : cinq `WardenEmissiveLayer` après le modèle de base
    // (`entityTranslucentEmissive`, sans éclairage, alpha de `tint[3]`) :
    //   - `warden_bioluminescent_layer.png` (tête, bras, jambes) alpha 1 ;
    //   - `warden_pulsating_spots_1/2.png` (corps, tête, bras, jambes)
    //     `max(0, cos(ageTicks × 0,045 [+ π]) × 0,25)` ;
    //   - `warden.png` sur les seuls tentacules, alpha `getTendrilAnimation` ;
    //   - `warden_heart.png` sur le corps, alpha `getHeartAnimation`.
    if d.model == ModelKind::Warden {
        let age = visuals.animation.age_in_ticks;
        let spots = |phase: f32| {
            ((age * 0.045 + phase).cos().max(0.0) * 0.25).clamp(0.0, 1.0)
        };
        let spots_parts: &[&str] = &[
            "body",
            "head",
            "left_arm",
            "right_arm",
            "left_leg",
            "right_leg",
        ];
        let layers: [(&str, f32, &[&str]); 5] = [
            (
                "minecraft/textures/entity/warden/warden_bioluminescent_layer.png",
                1.0,
                &["head", "left_arm", "right_arm", "left_leg", "right_leg"],
            ),
            (
                "minecraft/textures/entity/warden/warden_pulsating_spots_1.png",
                spots(0.0),
                spots_parts,
            ),
            (
                "minecraft/textures/entity/warden/warden_pulsating_spots_2.png",
                spots(std::f32::consts::PI),
                spots_parts,
            ),
            (
                "minecraft/textures/entity/warden/warden.png",
                visuals.animation.warden_tendril_animation.clamp(0.0, 1.0),
                &["left_tendril", "right_tendril"],
            ),
            (
                "minecraft/textures/entity/warden/warden_heart.png",
                visuals.animation.warden_heart_animation.clamp(0.0, 1.0),
                &["body"],
            ),
        ];
        for (path, alpha, parts) in layers {
            temp_v.clear();
            temp_i.clear();
            model::render_posed_parts_indices(
                models::template(ModelKind::Warden),
                prepared.tex_size,
                prepared.transform,
                &pose,
                parts,
                temp_v,
                temp_i,
            );
            apply_visual_transforms(temp_v, d, visuals, prepared.panda_transform.as_ref());
            multiply_tint(temp_v, [1.0, 1.0, 1.0, alpha]);
            emit(
                path,
                [1.0, 1.0, 1.0, alpha],
                false,
                true,
                false,
                false,
                false,
                temp_v,
                temp_i,
            );
        }
    }

    // `SaddleLayer` (`PigRenderer.java:18-20`, `StriderRenderer.java:24`) :
    // même modèle que l'entité, texture `pig_saddle.png`/`strider_saddle.png`
    // dès que `Saddleable.isSaddled()`.
    if visuals.animation.saddled {
        let saddle_path = match d.model {
            ModelKind::Pig => Some("minecraft/textures/entity/pig/pig_saddle.png"),
            ModelKind::Strider => Some("minecraft/textures/entity/strider/strider_saddle.png"),
            _ => None,
        };
        if let Some(path) = saddle_path {
            emit(path, variants::NO_TINT, false, false, false, false, false, base_v, base_i);
        }
    }

    // `EyesLayer` (`EndermanRenderer`, `PhantomRenderer`, `SpiderRenderer` /
    // `CaveSpiderRenderer`) : seconde passe `RenderType.eyes` émissive avec la
    // géométrie de base et la texture d'yeux.
    if d.model == ModelKind::Enderman {
        emit(
            "minecraft/textures/entity/enderman/enderman_eyes.png",
            variants::NO_TINT,
            false,
            true,
            false,
            false,
            false,
            base_v,
            base_i,
        );
    }
    if d.model == ModelKind::EnderDragon {
        // `EnderDragonRenderer.render` : passe `EYES` (`dragon_eyes.png`,
        // `RenderType.eyes` émissif) après le corps, même géométrie animée.
        emit(
            "minecraft/textures/entity/enderdragon/dragon_eyes.png",
            variants::NO_TINT,
            false,
            true,
            false,
            false,
            false,
            base_v,
            base_i,
        );
    }
    if d.model == ModelKind::Phantom {
        emit(
            "minecraft/textures/entity/phantom_eyes.png",
            variants::NO_TINT,
            false,
            true,
            false,
            false,
            false,
            base_v,
            base_i,
        );
    }
    if matches!(d.model, ModelKind::Spider | ModelKind::CaveSpider) {
        emit(
            "minecraft/textures/entity/spider_eyes.png",
            variants::NO_TINT,
            false,
            true,
            false,
            false,
            false,
            base_v,
            base_i,
        );
    }

    // `CreeperPowerLayer` (`CreeperRenderer.java:29-33`) : un creeper chargé
    // superpose `creeper_armor.png` (`EnergySwirlLayer`, décalage UV
    // `f × 0,01` en x et y avec `f = tickCount + partialTick`, couleur
    // `(0,5, 0,5, 0,5, 1)`), rendu par `RenderType.energySwirl` (shader
    // `energy_swirl.wgsl` : additif, sans lightmap, UV décalées + sampler
    // `Repeat`).
    const ENERGY_SWIRL_TINT: [f32; 4] = [0.5, 0.5, 0.5, 1.0];
    if d.model == ModelKind::Creeper && visuals.animation.creeper_powered {
        let [du, dv] = energy_swirl_uv_offset(ModelKind::Creeper, visuals.animation.age_in_ticks);
        temp_v.clear();
        temp_v.extend_from_slice(base_v);
        multiply_tint(temp_v, ENERGY_SWIRL_TINT);
        shift_uv(temp_v, du, dv);
        emit(
            "minecraft/textures/entity/creeper/creeper_armor.png",
            ENERGY_SWIRL_TINT,
            false,
            false,
            true,
            false,
            false,
            temp_v,
            base_i,
        );
    }

    // `WitherArmorLayer` (`WitherBossRenderer.java:24-26`,
    // `EnergySwirlLayer` sur `ModelLayers.WITHER_ARMOR` : géométrie gonflée de
    // 0,5, texture `wither_armor.png`, couleur `(0,5, 0,5, 0,5, 1)`) dès que
    // `WitherBoss.isPowered()` (`health <= maxHealth / 2`). Décalage UV
    // `x = cos(f × 0,02) × 3`, `y = f × 0,01` (`WitherArmorLayer.xOffset`).
    if d.model == ModelKind::Wither && visuals.animation.wither_powered {
        temp_v.clear();
        temp_i.clear();
        model::render_posed_extended_indices(
            models::wither_armor_template(),
            models::wither_armor_tex_size(),
            prepared.transform,
            &pose,
            temp_v,
            temp_i,
        );
        apply_visual_transforms(
            temp_v,
            d,
            visuals,
            prepared.panda_transform.as_ref(),
        );
        let [du, dv] = energy_swirl_uv_offset(ModelKind::Wither, visuals.animation.age_in_ticks);
        multiply_tint(temp_v, ENERGY_SWIRL_TINT);
        shift_uv(temp_v, du, dv);
        emit(
            "minecraft/textures/entity/wither/wither_armor.png",
            ENERGY_SWIRL_TINT,
            false,
            false,
            true,
            false,
            false,
            temp_v,
            temp_i,
        );
    }

    for (path, tint) in visuals.overlays(d.model) {
        // `SheepFurLayer` : un mouton `jeb_` remplace la teinte statique par
        // la couleur arc-en-ciel interpolée (`EntityVisualData::sheep_fur_tint`).
        let tint = if path == variants::SheepColor::fur_texture() {
            visuals.sheep_fur_tint.unwrap_or(tint)
        } else {
            tint
        };
        // Trois couches ont leur **propre géométrie** (comme les
        // `RenderLayer`/`ModelLayers` Vanilla) :
        //   - laine du mouton (`SheepFurModel`, 0.6/1.75/0.5) ;
        //   - armure de cheval (`HORSE_ARMOR` = `createBodyMesh(0.1)`) ;
        //   - décor de lama (`LLAMA_DECOR` = `createBodyLayer(0.5)`).
        // Les autres overlays (collier, marques, profession…) réutilisent la
        // géométrie de base, comme les `RenderLayer` Vanilla concernés.
        let own_geometry = if path == variants::SheepColor::fur_texture() {
            Some((
                models::sheep_fur_template(),
                models::sheep_fur_tex_size(),
            ))
        } else if path.starts_with("minecraft/textures/entity/horse/armor/") {
            Some((
                models::horse_armor_template(),
                models::horse_armor_tex_size(),
            ))
        } else if path.starts_with("minecraft/textures/entity/llama/decor/") {
            Some((
                models::llama_decor_template(),
                models::llama_decor_tex_size(),
            ))
        } else {
            None
        };
        if let Some((model, tex_size)) = own_geometry {
            temp_v.clear();
            temp_i.clear();
            model::render_posed_extended_indices(
                model,
                tex_size,
                prepared.transform,
                &pose,
                temp_v,
                temp_i,
            );
            apply_visual_transforms(
                temp_v,
                d,
                visuals,
                prepared.panda_transform.as_ref(),
            );
            multiply_tint(temp_v, tint);
            emit(path, tint, false, false, false, false, false, temp_v, temp_i);
        } else {
            temp_v.clear();
            temp_v.extend_from_slice(base_v);
            multiply_tint(temp_v, tint);
            emit(path, tint, false, false, false, false, false, temp_v, base_i);
        }
    }

    // `IronGolemCrackinessLayer` : couche de fissures selon
    // `IronGolem.getCrackiness()` (même géométrie que le golem de base,
    // texture `iron_golem_crackiness_{high,medium,low}.png`).
    if d.model == ModelKind::IronGolem {
        if let Some(path) = iron_golem_crack_texture(visuals.animation.iron_golem_crackiness) {
            emit(path, variants::NO_TINT, false, false, false, false, false, base_v, base_i);
        }
    }

    let eq = &visuals.equipment;
    if eq.has_armor()
        || eq.has_items()
        || eq.elytra
        || eq.head_skull.is_some()
        || eq.head_item.is_some()
    {
        for mut layer in equipment::equipment_layers_with_animation(
            d,
            eq,
            &visuals.animation,
        ) {
            apply_visual_transforms(
                &mut layer.vertices,
                d,
                visuals,
                prepared.panda_transform.as_ref(),
            );
            emit(
                &layer.texture_path,
                layer.tint,
                layer.item_atlas,
                layer.emissive,
                false,
                false,
                false,
                &layer.vertices,
                &layer.indices,
            );
        }
    }

    // Couches d'objets portés spécifiques (renard, panda, sorcière,
    // villageois/marchand, dauphin), après l'équipement comme les `RenderLayer`
    // Vanilla.
    for mut layer in held::special_held_layers(d, visuals) {
        apply_visual_transforms(
            &mut layer.vertices,
            d,
            visuals,
            prepared.panda_transform.as_ref(),
        );
        emit(
            &layer.texture_path,
            layer.tint,
            layer.item_atlas,
            layer.emissive,
            false,
            false,
            false,
            &layer.vertices,
            &layer.indices,
        );
    }

    // `DrownedOuterLayer` (`DrownedRenderer.java:22-24`) : seconde passe avec
    // le modèle gonflé `CubeDeformation(0.25F)` et
    // `drowned_outer_layer.png`, après l'équipement comme dans
    // `AbstractZombieRenderer` (`HumanoidArmorLayer` puis outer layer).
    if d.model == ModelKind::Drowned {
        temp_v.clear();
        temp_i.clear();
        model::render_posed_extended_indices(
            models::drowned_outer_template(),
            prepared.tex_size,
            prepared.transform,
            &pose,
            temp_v,
            temp_i,
        );
        apply_visual_transforms(
            temp_v,
            d,
            visuals,
            prepared.panda_transform.as_ref(),
        );
        emit(
            "minecraft/textures/entity/zombie/drowned_outer_layer.png",
            variants::NO_TINT,
            false,
            false,
            false,
            false,
            false,
            temp_v,
            temp_i,
        );
    }

    // `StrayClothingLayer` (`StrayRenderer.java:16`) : couche d'habits
    // (`stray_overlay.png`) sur `HumanoidModel.createMesh(CubeDeformation(
    // 0.25), 0)`, texture 64×32, ajoutée après l'armure/les objets tenus ;
    // la pose reste celle du squelette (`SkeletonModel.setupAnim`).
    if d.model == ModelKind::Stray {
        temp_v.clear();
        temp_i.clear();
        model::render_posed_extended_indices(
            models::stray_outer_template(),
            models::stray_outer_tex_size(),
            prepared.transform,
            &pose,
            temp_v,
            temp_i,
        );
        apply_visual_transforms(
            temp_v,
            d,
            visuals,
            prepared.panda_transform.as_ref(),
        );
        emit(
            "minecraft/textures/entity/skeleton/stray_overlay.png",
            variants::NO_TINT,
            false,
            false,
            false,
            false,
            false,
            temp_v,
            temp_i,
        );
    }
}

/// Variante sans tampons externes de [`visit_entity_layers_scratch`].
fn visit_entity_layers<F>(
    data: &EntityRenderData,
    visuals: &EntityVisualData,
    mut emit: F,
) where
    F: FnMut(&str, [f32; 4], bool, bool, bool, bool, bool, &[EntityVertex], &[u32]),
{
    let mut base_v = Vec::new();
    let mut base_i = Vec::new();
    let mut temp_v = Vec::new();
    let mut temp_i = Vec::new();
    visit_entity_layers_scratch(
        data,
        visuals,
        &mut base_v,
        &mut base_i,
        &mut temp_v,
        &mut temp_i,
        |path, tint, item_atlas, emissive, energy_swirl, explosion, decal, vertices, indices| {
            emit(
                path,
                tint,
                item_atlas,
                emissive,
                energy_swirl,
                explosion,
                decal,
                vertices,
                indices,
            );
        },
    );
}

/// Une plage de dessin GPU dont toutes les couches partagent la même texture.
///
/// Les sommets d'une plage sont contigus (`first_vertex..first_vertex +
/// vertex_count`) et les indices aussi : le renderer peut lier **une** texture
/// par plage et dessiner `first_index..first_index + index_count`. Les couches
/// `item_atlas` utilisent une clé d'atlas GUI (objet tenu) : le renderer remappe
/// leurs UV dans la région avant l'upload.
#[derive(Clone, Debug, PartialEq)]
pub struct EntityTextureBatch {
    /// Chemin `assets/` de la texture, ou clé d'atlas GUI si `item_atlas`.
    pub texture_path: String,
    /// `true` pour une icône d'atlas (`HeldItem::icon_key`).
    pub item_atlas: bool,
    /// `true` pour les couches émissives (`WardenEmissiveLayer`) : pipeline
    /// translucide émissif dédié (sans éclairage, alpha de `tint[3]`).
    pub emissive: bool,
    /// `true` pour les couches « énergie swirl » (`CreeperPowerLayer`,
    /// `WitherArmorLayer`, `RenderType.energySwirl`) : pipeline additif sans
    /// culling, UV décalées côté CPU et sampler `Repeat`.
    pub energy_swirl: bool,
    /// `true` pour `RenderType.dragonExplosionAlpha` (passe alpha de mort).
    pub explosion: bool,
    /// `true` pour `RenderType.entityDecal` (passe decal de mort).
    pub decal: bool,
    pub first_vertex: u32,
    pub vertex_count: u32,
    pub first_index: u32,
    pub index_count: u32,
}

/// Regroupe des couches par texture (première apparition = ordre stable) et
/// concatène leur géométrie. Pur, sans GPU : testable et utilisé à la fois par
/// le chemin entités et par l'aperçu du joueur.
///
/// Le groupement évite un bind group par entité : un cheval + ses marques +
/// son armure, ou 10 chats Jellie, ne changent la texture qu'une fois par
/// chemin distinct.
pub fn batch_entity_layers(
    layers: Vec<EntityLayer>,
) -> (Vec<EntityVertex>, Vec<u32>, Vec<EntityTextureBatch>) {
    // Regroupement sans allocation par couche : les lots uniques sont peu
    // nombreux (une entité = 1..4 textures), une recherche linéaire sur les
    // clés déjà vues évite un `HashMap` + deux clones de `String` par couche.
    let mut order: Vec<(String, bool, bool, bool, bool, bool)> = Vec::new();
    let mut groups: Vec<Vec<EntityLayer>> = Vec::new();
    for layer in layers {
        let found = order.iter().position(|(path, atlas, emissive, swirl, explosion, decal)| {
            *atlas == layer.item_atlas
                && *emissive == layer.emissive
                && *swirl == layer.energy_swirl
                && *explosion == layer.explosion
                && *decal == layer.decal
                && path == &layer.texture_path
        });
        let index = match found {
            Some(index) => index,
            None => {
                order.push((
                    layer.texture_path.clone(),
                    layer.item_atlas,
                    layer.emissive,
                    layer.energy_swirl,
                    layer.explosion,
                    layer.decal,
                ));
                groups.push(Vec::new());
                groups.len() - 1
            }
        };
        groups[index].push(layer);
    }

    let mut vertices: Vec<EntityVertex> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    let mut batches: Vec<EntityTextureBatch> = Vec::with_capacity(order.len());
    for (key, group) in order.into_iter().zip(groups) {
        let first_vertex = vertices.len() as u32;
        let first_index = indices.len() as u32;
        for layer in group {
            let base = vertices.len() as u32;
            vertices.extend(layer.vertices);
            indices.extend(layer.indices.into_iter().map(|i| i + base));
        }
        let vertex_count = vertices.len() as u32 - first_vertex;
        let index_count = indices.len() as u32 - first_index;
        if vertex_count > 0 && index_count > 0 {
            batches.push(EntityTextureBatch {
                texture_path: key.0,
                item_atlas: key.1,
                emissive: key.2,
                energy_swirl: key.3,
                explosion: key.4,
                decal: key.5,
                first_vertex,
                vertex_count,
                first_index,
                index_count,
            });
        }
    }
    (vertices, indices, batches)
}

/// Métadonnées d'une couche dans le slab avant regroupement par texture.
#[derive(Clone, Copy)]
struct LayerMeta {
    first_vertex: usize,
    vertex_count: u32,
    first_index: usize,
    index_count: u32,
}

/// Tampons réutilisables de [`entity_layer_batches_into`]/[`EntityBatchScratch::build`] :
/// conservent leurs capacités d'une frame à l'autre (slab, clés, sorties,
/// tampons de génération par modèle) au lieu de réallouer à chaque
/// reconstruction des lots d'entités.
#[derive(Default)]
pub struct EntityBatchScratch {
    slab_v: Vec<EntityVertex>,
    slab_i: Vec<u32>,
    keys: Vec<(String, bool, bool, bool, bool, bool)>,
    lookup_opaque: FastStringMap<usize>,
    lookup_atlas: FastStringMap<usize>,
    lookup_emissive_opaque: FastStringMap<usize>,
    lookup_emissive_atlas: FastStringMap<usize>,
    lookup_swirl: FastStringMap<usize>,
    lookup_explosion: FastStringMap<usize>,
    lookup_decal: FastStringMap<usize>,
    by_key: Vec<Vec<LayerMeta>>,
    base_v: Vec<EntityVertex>,
    base_i: Vec<u32>,
    temp_v: Vec<EntityVertex>,
    temp_i: Vec<u32>,
    pub vertices: Vec<EntityVertex>,
    pub indices: Vec<u32>,
    pub batches: Vec<EntityTextureBatch>,
}

impl EntityBatchScratch {
    /// Reconstruit les lots groupés par texture dans ce scratch (les tampons
    /// de sortie sont vidés puis réutilisés).
    pub fn build(&mut self, entities: &[EntityRenderData], visuals: &[EntityVisualData]) {
        self.build_filtered(entities, visuals, None, false);
    }

    /// Variante indexée : ne tesselle que les entités listées par `indices`
    /// (culling sans recopier `EntityRenderData`/`EntityVisualData`, gros
    /// structs, dans un scratch intermédiaire à chaque frame).
    pub fn build_indices(
        &mut self,
        entities: &[EntityRenderData],
        visuals: &[EntityVisualData],
        indices: &[usize],
    ) {
        self.build_filtered(entities, visuals, Some(indices), false);
    }

    /// Variante « silhouette lumineuse » (`Glowing`) : ne garde que les
    /// entités dont `visual.glowing` est `Some(rgb)` et force la teinte de
    /// chaque sommet à cette couleur d'équipe (le shader `entity_glow.wgsl`
    /// n'utilise la texture que pour l'alpha-cutout).
    pub fn build_glowing(&mut self, entities: &[EntityRenderData], visuals: &[EntityVisualData]) {
        self.build_filtered(entities, visuals, None, true);
    }

    /// Variante indexée de [`Self::build_glowing`].
    pub fn build_glowing_indices(
        &mut self,
        entities: &[EntityRenderData],
        visuals: &[EntityVisualData],
        indices: &[usize],
    ) {
        self.build_filtered(entities, visuals, Some(indices), true);
    }

    fn build_filtered(
        &mut self,
        entities: &[EntityRenderData],
        visuals: &[EntityVisualData],
        indices: Option<&[usize]>,
        glow_only: bool,
    ) {
        self.slab_v.clear();
        self.slab_i.clear();
        self.keys.clear();
        self.lookup_opaque.clear();
        self.lookup_atlas.clear();
        self.lookup_emissive_opaque.clear();
        self.lookup_emissive_atlas.clear();
        self.lookup_swirl.clear();
        self.lookup_explosion.clear();
        self.lookup_decal.clear();
        for list in &mut self.by_key {
            list.clear();
        }
        self.vertices.clear();
        self.indices.clear();
        self.batches.clear();
        self.base_v.clear();
        self.base_i.clear();
        self.temp_v.clear();
        self.temp_i.clear();

        let count = indices.map_or(entities.len(), |list| list.len());
        let estimate_v = count.saturating_mul(256);
        self.slab_v.reserve(estimate_v);
        self.slab_i.reserve(estimate_v * 3 / 2);

        let Self {
            slab_v,
            slab_i,
            keys,
            lookup_opaque,
            lookup_atlas,
            lookup_emissive_opaque,
            lookup_emissive_atlas,
            lookup_swirl,
            lookup_explosion,
            lookup_decal,
            by_key,
            base_v,
            base_i,
            temp_v,
            temp_i,
            ..
        } = self;
        let default_visual = EntityVisualData::default();
        for slot in 0..count {
            let index = indices.map_or(slot, |list| list[slot]);
            let Some(data) = entities.get(index) else {
                continue;
            };
            let visual = visuals.get(index).unwrap_or(&default_visual);
            if glow_only && visual.glowing.is_none() {
                continue;
            }
            visit_entity_layers_scratch(
                data,
                visual,
                base_v,
                base_i,
                temp_v,
                temp_i,
                |path, _tint, item_atlas, emissive, energy_swirl, explosion, decal, vertices, indices| {
                    if vertices.is_empty() || indices.is_empty() {
                        return;
                    }
                    let map = if explosion {
                        &mut *lookup_explosion
                    } else if decal {
                        &mut *lookup_decal
                    } else if energy_swirl {
                        &mut *lookup_swirl
                    } else {
                        match (item_atlas, emissive) {
                            (false, false) => &mut *lookup_opaque,
                            (true, false) => &mut *lookup_atlas,
                            (false, true) => &mut *lookup_emissive_opaque,
                            (true, true) => &mut *lookup_emissive_atlas,
                        }
                    };
                    let key_index = match map.get(path) {
                        Some(&found) => found,
                        None => {
                            let id = keys.len();
                            keys.push((path.to_string(), item_atlas, emissive, energy_swirl, explosion, decal));
                            if id >= by_key.len() {
                                by_key.push(Vec::new());
                            }
                            map.insert(path.to_string(), id);
                            id
                        }
                    };
                    let first_vertex = slab_v.len();
                    let first_index = slab_i.len();
                    slab_v.extend_from_slice(vertices);
                    if glow_only {
                        if let Some(color) = visual.glowing {
                            for vertex in &mut slab_v[first_vertex..] {
                                vertex.tint = [color[0], color[1], color[2], 1.0];
                            }
                        }
                    }
                    slab_i.extend_from_slice(indices);
                    by_key[key_index].push(LayerMeta {
                        first_vertex,
                        vertex_count: vertices.len() as u32,
                        first_index,
                        index_count: indices.len() as u32,
                    });
                },
            );
        }

        self.by_key.truncate(self.keys.len());
        let Self {
            slab_v,
            slab_i,
            keys,
            by_key,
            vertices,
            indices,
            batches,
            ..
        } = self;
        vertices.reserve(slab_v.len());
        indices.reserve(slab_i.len());
        batches.reserve(keys.len());
        for (key_index, (texture_path, item_atlas, emissive, energy_swirl, explosion, decal)) in
            keys.drain(..).enumerate()
        {
            let first_vertex = vertices.len() as u32;
            let first_index = indices.len() as u32;
            for meta in &by_key[key_index] {
                let out_base = vertices.len() as u32;
                vertices.extend_from_slice(
                    &slab_v[meta.first_vertex..meta.first_vertex + meta.vertex_count as usize],
                );
                indices.extend(
                    slab_i[meta.first_index..meta.first_index + meta.index_count as usize]
                        .iter()
                        .map(|&i| i + out_base),
                );
            }
            let vertex_count = vertices.len() as u32 - first_vertex;
            let index_count = indices.len() as u32 - first_index;
            if vertex_count > 0 && index_count > 0 {
                batches.push(EntityTextureBatch {
                    texture_path,
                    item_atlas,
                    emissive,
                    energy_swirl,
                    explosion,
                    decal,
                    first_vertex,
                    vertex_count,
                    first_index,
                    index_count,
                });
            }
        }
    }
}

/// Toutes les couches de toutes les entités, **groupées par texture**.
///
/// Remplace le groupement historique par `ModelKind` : les variantes (chat,
/// cheval, mouton, villageois…), les overlays et l'équipement sont réellement
/// dessinés, chaque plage portant son chemin de texture.
pub fn entity_layer_batches(
    entities: &[EntityRenderData],
    visuals: &[EntityVisualData],
) -> (Vec<EntityVertex>, Vec<u32>, Vec<EntityTextureBatch>) {
    let mut scratch = EntityBatchScratch::default();
    scratch.build(entities, visuals);
    (scratch.vertices, scratch.indices, scratch.batches)
}

/// Variante réutilisant un [`EntityBatchScratch`] (chemin chaud du renderer).
pub fn entity_layer_batches_into<'a>(
    scratch: &'a mut EntityBatchScratch,
    entities: &[EntityRenderData],
    visuals: &[EntityVisualData],
) -> (
    &'a [EntityVertex],
    &'a [u32],
    &'a [EntityTextureBatch],
) {
    scratch.build(entities, visuals);
    (&scratch.vertices, &scratch.indices, &scratch.batches)
}

/// Géométrie étendue concaténée (toutes couches confondues). Pratique pour
/// les tests et pour un renderer mono-texture ; l'app doit préférer
/// [`entity_layers_ext`] pour lier une texture par couche.
pub fn entity_vertices_ext(
    data: &EntityRenderData,
    visuals: &EntityVisualData,
) -> (Vec<EntityVertex>, Vec<u32>) {
    base_entity_geometry(data, visuals)
}

/// Géométrie de toutes les entités, **groupée par `ModelKind`** : les entités
/// d'une même famille sont contiguës dans les buffers pour qu'un seul bind
/// group (texture) suffise par famille.
///
/// Retourne `(sommets, indices, plages)` avec `plages[k] = (premier index,
/// nombre d'index)` pour `ModelKind::ALL[k]` (`(0, 0)` = rien à dessiner).
pub fn entities_vertices(
    entities: &[EntityRenderData],
) -> (Vec<EntityVertex>, Vec<u32>, [(u32, u32); ModelKind::COUNT]) {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let mut ranges = [(0u32, 0u32); ModelKind::COUNT];

    for kind in ModelKind::ALL {
        let first = indices.len() as u32;
        for data in entities.iter().filter(|e| e.model == kind) {
            let (v, i) = entity_vertices(data);
            let base = vertices.len() as u32;
            vertices.extend_from_slice(&v);
            indices.extend(i.iter().map(|index| index + base));
        }
        ranges[kind.index()] = if indices.len() as u32 == first {
            (0, 0)
        } else {
            (first, indices.len() as u32 - first)
        };
    }
    (vertices, indices, ranges)
}

/// Variante étendue de [`entities_vertices`] : applique `EntityVisualData`
/// (animation, variante) **couche de base uniquement**, groupée par
/// `ModelKind` comme le chemin historique. Le GPU lie actuellement une texture
/// par famille (`entity_bind_groups`) : les couches overlay/équipement restent
/// donc des hooks (voir [`entity_layers_ext`]) et ne sont pas concaténées ici.
///
/// `EntityVisualData::default()` produit exactement les mêmes sommets/indices
/// que [`entities_vertices`].
pub fn entities_vertices_ext(
    entities: &[EntityRenderData],
    visuals: &[EntityVisualData],
) -> (Vec<EntityVertex>, Vec<u32>, [(u32, u32); ModelKind::COUNT]) {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let mut ranges = [(0u32, 0u32); ModelKind::COUNT];
    let mut base_v = Vec::new();
    let mut base_i = Vec::new();

    for kind in ModelKind::ALL {
        let first = indices.len() as u32;
        let default_visual = EntityVisualData::default();
        for (index, data) in entities.iter().enumerate().filter(|(_, e)| e.model == kind) {
            let visual = visuals.get(index).unwrap_or(&default_visual);
            let prepared = prepare_entity(data, visual);
            base_v.clear();
            base_i.clear();
            render_base_geometry(&prepared, visual, &mut base_v, &mut base_i);
            let base = vertices.len() as u32;
            vertices.extend_from_slice(&base_v);
            indices.extend(base_i.iter().map(|i| i + base));
        }
        ranges[kind.index()] = if indices.len() as u32 == first {
            (0, 0)
        } else {
            (first, indices.len() as u32 - first)
        };
    }
    (vertices, indices, ranges)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::entity::model::UNITS_PER_BLOCK;
    use cgmath::Transform;

    fn data(model: ModelKind) -> EntityRenderData {
        EntityRenderData {
            renderer_scale: [1.0; 3],
            model,
            position: [0.0; 3],
            yaw: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            scale: 1.0,
        }
    }

    /// Nombre de sommets/indices **constant et attendu** par builder : chaque
    /// cube émet 6 faces × 4 sommets (24) et 36 indices.
    #[test]
    fn nombre_de_sommets_par_modele() {
        // (modèle, builder, cubes) — cubes = boîtes Vanilla portées.
        let attendu = [
            (ModelKind::Zombie, 7),
            (ModelKind::Skeleton, 7),
            (ModelKind::Creeper, 6),
            (ModelKind::Cow, 9),
            (ModelKind::Pig, 7),
            (ModelKind::Sheep, 6),
            (ModelKind::Spider, 11),
            (ModelKind::CaveSpider, 11),
            (ModelKind::Enderman, 7),
            (ModelKind::Chicken, 8),
            (ModelKind::Rabbit, 12),
            (ModelKind::Wolf, 11),
            (ModelKind::Fox, 10),
            (ModelKind::Cat, 11),
            (ModelKind::Ocelot, 11),
            (ModelKind::Villager, 11),
            (ModelKind::WanderingTrader, 11),
            (ModelKind::IronGolem, 8),
            (ModelKind::SnowGolem, 5),
            (ModelKind::Slime, 5),
            (ModelKind::MagmaCube, 9),
            (ModelKind::Bat, 9),
            (ModelKind::Squid, 9),
            (ModelKind::GlowSquid, 9),
            (ModelKind::Cod, 7),
            (ModelKind::Salmon, 8),
            (ModelKind::Pufferfish, 13),
            (ModelKind::TropicalFish, 5),
            (ModelKind::Horse, 23),
            (ModelKind::Donkey, 25),
            (ModelKind::Mule, 25),
            (ModelKind::SkeletonHorse, 23),
            (ModelKind::ZombieHorse, 23),
            (ModelKind::Llama, 11),
            (ModelKind::Ghast, 10),
            (ModelKind::Blaze, 13),
            (ModelKind::Phantom, 8),
            (ModelKind::Guardian, 22),
            (ModelKind::ElderGuardian, 22),
            (ModelKind::Hoglin, 11),
            (ModelKind::Zoglin, 11),
            (ModelKind::Piglin, 16),
            (ModelKind::PiglinBrute, 16),
            (ModelKind::ZombifiedPiglin, 16),
            (ModelKind::Strider, 9),
            (ModelKind::Tadpole, 2),
            (ModelKind::Allay, 7),
            (ModelKind::Bee, 9),
            (ModelKind::Axolotl, 11),
            (ModelKind::Goat, 12),
            (ModelKind::Panda, 9),
            (ModelKind::Parrot, 11),
            (ModelKind::PolarBear, 10),
            (ModelKind::Dolphin, 8),
            (ModelKind::Turtle, 8),
            (ModelKind::Frog, 16),
            (ModelKind::Warden, 10),
            (ModelKind::EnderDragon, 65),
            (ModelKind::Wither, 9),
            (ModelKind::Silverfish, 10),
            (ModelKind::Endermite, 4),
            (ModelKind::Vex, 7),
            (ModelKind::Illusioner, 12),
            (ModelKind::Evoker, 12),
            (ModelKind::Vindicator, 12),
            (ModelKind::Pillager, 12),
            (ModelKind::Ravager, 12),
            (ModelKind::Witch, 15),
            (ModelKind::Shulker, 3),
            (ModelKind::Drowned, 7),
            (ModelKind::Husk, 7),
            (ModelKind::Stray, 7),
            (ModelKind::WitherSkeleton, 7),
            (ModelKind::ZombieVillager, 10),
            (ModelKind::Camel, 23),
            (ModelKind::Sniffer, 15),
            (ModelKind::Mooshroom, 9),
        ];
        for (kind, cubes) in attendu {
            let (v, i) = entity_vertices(&data(kind));
            assert_eq!(v.len(), cubes * 24, "{:?} : sommets", kind);
            assert_eq!(i.len(), cubes * 36, "{:?} : indices", kind);
            assert!(i.iter().all(|&k| (k as usize) < v.len()));
        }
        // Valeurs exactes des six familles historiques (référence P5a/P5b).
        assert_eq!(entity_vertices(&data(ModelKind::Zombie)).0.len(), 168);
        assert_eq!(entity_vertices(&data(ModelKind::Skeleton)).0.len(), 168);
        assert_eq!(entity_vertices(&data(ModelKind::Creeper)).0.len(), 144);
        assert_eq!(entity_vertices(&data(ModelKind::Cow)).0.len(), 216);
        assert_eq!(entity_vertices(&data(ModelKind::Pig)).0.len(), 168);
        assert_eq!(entity_vertices(&data(ModelKind::Sheep)).0.len(), 144);
    }

    /// Le nombre de sommets ne dépend pas de la pose (même modèle).
    #[test]
    fn nombre_de_sommets_independant_de_la_pose() {
        let idle = entity_vertices(&data(ModelKind::Cow)).0.len();
        let marche = entity_vertices(&EntityRenderData {
            limb_swing: 0.37,
            limb_swing_amount: 1.0,
            head_yaw: 42.0,
            head_pitch: -12.0,
            scale: 0.5,
            ..data(ModelKind::Cow)
        })
        .0
        .len();
        assert_eq!(idle, marche);
    }

    /// Le zombie repose sur ses pieds : hauteur 2 blocs, tête au-dessus du corps,
    /// bébé (échelle 0.5) deux fois plus petit.
    #[test]
    fn zombie_pieds_sur_la_position_et_tete_au_dessus() {
        let d = EntityRenderData {
            position: [10.0, 64.0, -3.0],
            ..data(ModelKind::Zombie)
        };
        let (v, _) = entity_vertices(&d);
        let (min_y, max_y) = bounds(&v, 1);
        // Les jambes sont légèrement pincées (0.005 rad, Vanilla) : les pieds
        // s'écartent de ~0.013 bloc de la position (inclinaison correcte).
        assert!((min_y - 64.0).abs() < 0.02, "pieds : {}", min_y);
        // 2 blocs de haut ; le chapeau (gonflé de 0.5 unité modèle) dépasse d'un rien.
        assert!(
            max_y >= 66.0 && max_y <= 66.0 + 0.5 / UNITS_PER_BLOCK + 1e-4,
            "sommet : {}",
            max_y
        );

        // La tête (partie "head") est au-dessus du corps : le sommet des cubes
        // de tête est plus haut que celui des cubes de corps.
        let model = models::template(ModelKind::Zombie);
        let head = model.get("head").unwrap();
        let body = model.get("body").unwrap();
        let head_top = cube_max_world_y(head, &d);
        let body_top = cube_max_world_y(body, &d);
        assert!(
            head_top > body_top,
            "tête {} > corps {}",
            head_top,
            body_top
        );
        // Tête : 1.5..2.0 blocs au-dessus des pieds (y = −8..0 en unités modèle).
        assert!((head_top - (64.0 + 2.0)).abs() < 1e-4);
        assert!((body_top - (64.0 + 1.5)).abs() < 1e-4);

        // Bébé : `HumanoidModel` (`AgeableListModel`) tête `S(0.75)` ·
        // `T(0, 16/16, 0)`, corps/chapeau `S(0.5)` · `T(0, 24/16, 0)` sous le
        // `S(-1,-1,1)·T(0,-1.5,0)` commun. Pieds toujours sur la position ;
        // sommet de tête : `(-8/16 + 1.0) * 0.75` → `1.5 - 0.375 = 1.125` bloc
        // au-dessus des pieds (le chapeau du groupe corps culmine à
        // `1.5 - (0.5/16 + 1.5)*0.5 = 0.734375`).
        let baby = EntityRenderData { scale: 0.5, ..d };
        let (v, _) = entity_vertices(&baby);
        let (min_y, max_y) = bounds(&v, 1);
        assert!((min_y - 64.0).abs() < 0.02, "pieds bébé : {min_y}");
        let sommet = 64.0 + 1.125;
        assert!((max_y - sommet).abs() < 1e-3, "bébé : {}", max_y);
    }

    /// Toutes les familles rendues restent près de la position de l'entité :
    /// une translation de modèle erronée (ex. +1,5 bloc de la racine appliqué
    /// deux fois) rendrait le mob invisible sous le sol ou dans le ciel.
    #[test]
    fn tous_les_modeles_restent_autour_de_leur_position() {
        let base = EntityRenderData {
            position: [10.0, 64.0, -3.0],
            ..data(ModelKind::Zombie)
        };
        for model in ModelKind::ALL {
            let d = EntityRenderData { model, ..base };
            let (v, _) = entity_vertices(&d);
            assert!(!v.is_empty(), "{model:?} : aucun sommet");
            let (min_x, max_x) = bounds(&v, 0);
            let (min_y, max_y) = bounds(&v, 1);
            let (min_z, max_z) = bounds(&v, 2);
            for value in [min_x, max_x, min_y, max_y, min_z, max_z] {
                assert!(value.is_finite(), "{model:?} : coordonnée non finie");
            }
            assert!(
                (max_x - min_x) < 40.0 && (max_z - min_z) < 40.0,
                "{model:?} : largeur démesurée"
            );
            assert!(
                min_y > 60.0 && max_y < 84.0,
                "{model:?} : hauteur hors du monde autour des pieds ({min_y}..{max_y})"
            );
            assert!(
                max_y - min_y > 0.05,
                "{model:?} : modèle dégénéré ({min_y}..{max_y})"
            );
        }
    }

    /// Sommets d'une partie aux bornes monde (via la transformation du modèle).
    fn cube_max_world_y(
        part: &crate::render::entity::model::ModelPart,
        d: &EntityRenderData,
    ) -> f32 {
        let transform = crate::render::entity::model::world_transform(d);
        let m = part.local_transform(transform);
        let cube = &part.cubes[0];
        let mut max = f32::NEG_INFINITY;
        for face in crate::render::entity::model::Face::ALL {
            for (p, _) in cube.face_vertices(face, [64, 64]) {
                // Les sommets sont en unités modèle : division par 16 comme `Cube::emit`.
                let w = m.transform_point(cgmath::Point3::new(
                    p[0] / UNITS_PER_BLOCK,
                    p[1] / UNITS_PER_BLOCK,
                    p[2] / UNITS_PER_BLOCK,
                ));
                max = max.max(w.y);
            }
        }
        max
    }

    fn bounds(v: &[EntityVertex], axis: usize) -> (f32, f32) {
        v.iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(min, max), s| {
                (min.min(s.position[axis]), max.max(s.position[axis]))
            })
    }

    /// Le groupement par famille place les entités contiguës : les plages
    /// couvrent tous les indices, dans l'ordre de `ModelKind::ALL`.
    #[test]
    fn groupement_par_famille() {
        let entities = [
            EntityRenderData {
                model: ModelKind::Cow,
                position: [1.0, 0.0, 0.0],
                ..data(ModelKind::Cow)
            },
            EntityRenderData {
                model: ModelKind::Zombie,
                position: [0.0, 0.0, 0.0],
                ..data(ModelKind::Zombie)
            },
            EntityRenderData {
                model: ModelKind::Cow,
                position: [2.0, 0.0, 0.0],
                ..data(ModelKind::Cow)
            },
        ];
        let (v, i, ranges) = entities_vertices(&entities);
        // 2 vaches + 1 zombie.
        assert_eq!(v.len(), 2 * 216 + 168);
        assert_eq!(i.len(), 2 * 324 + 252);
        // Ordre de `ModelKind::ALL` : le zombie d'abord, puis les vaches.
        assert_eq!(ranges[ModelKind::Zombie.index()], (0, 252));
        assert_eq!(ranges[ModelKind::Cow.index()], (252, 648));
        assert_eq!(ranges[ModelKind::Pig.index()], (0, 0));
        // Aucun index hors bornes et pas de trou entre les plages.
        assert!(i.iter().all(|&k| (k as usize) < v.len()));
        let total: u32 = ranges.iter().map(|r| r.1).sum();
        assert_eq!(total as usize, i.len());
        // Les deux vaches sont à des positions différentes (contiguës).
        let (first, count) = ranges[ModelKind::Cow.index()];
        let cow_x: Vec<f32> = i[first as usize..(first + count) as usize]
            .iter()
            .map(|&k| v[k as usize].position[0])
            .collect();
        assert!(cow_x.iter().cloned().fold(f32::INFINITY, f32::min) < 1.5);
        assert!(cow_x.iter().cloned().fold(f32::NEG_INFINITY, f32::max) < 2.5);
    }

    /// L'unité modèle vaut 1/16 bloc : un cube de 16 unités fait 1 bloc.
    #[test]
    fn unite_modele_16_par_bloc() {
        assert_eq!(UNITS_PER_BLOCK, 16.0);
        let d = data(ModelKind::Creeper);
        let (v, _) = entity_vertices(&d);
        // Le creeper fait 1.625 bloc de haut : pattes 6 + corps 12 + tête 8
        // (pivot de tête à y = 6, boîte −8..0) = 26 unités.
        let (min_y, max_y) = bounds(&v, 1);
        assert!(min_y.abs() < 1e-4);
        assert!(
            (max_y - 26.0 / UNITS_PER_BLOCK).abs() < 1e-4,
            "creeper : {}",
            max_y
        );
    }

    /// Chaque `ModelKind` a une texture et une couleur de repli documentées.
    #[test]
    fn textures_et_replis() {
        assert_eq!(ModelKind::ALL.len(), ModelKind::COUNT);
        for kind in ModelKind::ALL {
            assert!(kind
                .texture_path()
                .starts_with("minecraft/textures/entity/"));
            assert!(kind.texture_path().ends_with(".png"));
            let c = kind.fallback_color();
            assert_eq!(c[3], 255, "{:?} : repli opaque", kind);
            assert_eq!(kind.index(), ModelKind::ALL[kind.index()].index());
        }
        assert_eq!(
            ModelKind::Zombie.texture_path(),
            models::humanoid::ZOMBIE_TEXTURE
        );
        assert_eq!(
            ModelKind::Sheep.texture_path(),
            models::quadruped::SHEEP_TEXTURE
        );
    }

    /// Familles dont le `setupAnim` Vanilla est **non neutre au repos** :
    /// le chemin étendu applique désormais la pose par défaut exacte de Java
    /// (`ageInTicks = 0`, `limbSwing = 0`), alors que le chemin historique
    /// test-only garde la pose de construction du mesh.
    ///
    /// - `SnowGolem`, `Horse`/`SkeletonHorse`/`ZombieHorse`,
    ///   `Donkey`/`Mule`, `Llama`, `Hoglin`/`Zoglin` : rotations de repos des
    ///   pattes/tête/cou posées par `setupAnim` ;
    /// - `Ghast`, `Phantom`, `Silverfish`, `Endermite` : oscillation d'âge
    ///   (`sin/cos(age)`) non nulle à `age = 0` ;
    /// - `Guardian`/`ElderGuardian` : épines rétractées (`spikesAnimation = 0`)
    ///   et œil orienté au repos ;
    /// - `Piglin`/`PiglinBrute` : oreilles (`±0.08` d'oscillation à l'arrêt) ;
    /// - `Strider`, `Bee`, `Turtle`, `Frog`, `Warden`, `Wither`, `Camel` :
    ///   `setupAnim`/keyframes Vanilla non neutres au repos ;
    /// - `Illusioner`/`Evoker`/`Vindicator`/`Pillager` : `hat.visible = false`
    ///   par défaut dans `IllagerModel` (seul `IllusionerRenderer` le réaffiche) ;
    /// - `Ravager` : cou de repos (`neck.xRot`) posé par `setupAnim`.
    fn defaut_vanilla_non_neutre(kind: ModelKind) -> bool {
        matches!(
            kind,
            ModelKind::SnowGolem
                | ModelKind::Horse
                | ModelKind::Donkey
                | ModelKind::Mule
                | ModelKind::SkeletonHorse
                | ModelKind::ZombieHorse
                | ModelKind::Llama
                | ModelKind::Ghast
                | ModelKind::Phantom
                | ModelKind::Guardian
                | ModelKind::ElderGuardian
                | ModelKind::Hoglin
                | ModelKind::Zoglin
                | ModelKind::Piglin
                | ModelKind::PiglinBrute
                | ModelKind::Strider
                | ModelKind::Bee
                | ModelKind::Turtle
                | ModelKind::Frog
                | ModelKind::Warden
                | ModelKind::Wither
                | ModelKind::Silverfish
                | ModelKind::Endermite
                | ModelKind::Illusioner
                | ModelKind::Evoker
                | ModelKind::Vindicator
                | ModelKind::Pillager
                | ModelKind::Ravager
                | ModelKind::Camel
        )
    }

    /// Le chemin étendu par défaut reproduit la géométrie historique pour
    /// toutes les familles dont le repos Vanilla est neutre. L'Enderman est
    /// exclu ici : sa couche de base est identique (cf. test groupé) mais
    /// `entity_vertices_ext` concatène aussi la couche `enderman_eyes.png`.
    #[test]
    fn chemin_etendu_par_defaut_identique() {
        for kind in ModelKind::ALL {
            if defaut_vanilla_non_neutre(kind)
                || kind == ModelKind::Enderman
                || kind == ModelKind::Drowned
            {
                continue;
            }
            let d = data(kind);
            let (old_v, old_i) = entity_vertices(&d);
            let (new_v, new_i) = entity_vertices_ext(&d, &EntityVisualData::default());
            assert_eq!(old_v, new_v, "{:?} : sommets", kind);
            assert_eq!(old_i, new_i, "{:?} : indices", kind);
        }
    }

    /// Le chemin groupé étendu, avec les visuels par défaut, reproduit la
    /// géométrie historique (sommets, indices et plages) pour les familles à
    /// repos neutre ; `entities_vertices_ext` ne concatène que la couche de
    /// base, l'Enderman y reste donc identique malgré sa couche d'yeux.
    #[test]
    fn chemin_etendu_groupe_par_defaut_identique() {
        for kind in ModelKind::ALL {
            if defaut_vanilla_non_neutre(kind) || kind == ModelKind::Drowned {
                continue;
            }
            let d = data(kind);
            let (old_v, old_i, old_ranges) = entities_vertices(&[d]);
            let (new_v, new_i, new_ranges) =
                entities_vertices_ext(&[d], &[EntityVisualData::default()]);
            assert_eq!(old_v, new_v, "{:?} : sommets", kind);
            assert_eq!(old_i, new_i, "{:?} : indices", kind);
            assert_eq!(old_ranges, new_ranges, "{:?} : plages", kind);
        }
    }

    /// Variantes + équipement produisent des couches avec les bonnes textures.
    #[test]
    fn couches_variantes_et_equipement() {
        use crate::render::entity::equipment::{ArmorMaterial, ArmorPiece, ArmorSlot, HeldItem};
        use crate::render::entity::variants::{EntityVariant, SheepColor};

        let sheep = data(ModelKind::Sheep);
        let visuals = EntityVisualData {
            variant: EntityVariant::Sheep {
                color: SheepColor::Red,
                sheared: false,
            },
            ..EntityVisualData::default()
        };
        let layers = entity_layers_ext(&sheep, &visuals);
        assert_eq!(
            layers[0].texture_path,
            "minecraft/textures/entity/sheep/sheep.png"
        );
        assert_eq!(
            layers[1].texture_path,
            "minecraft/textures/entity/sheep/sheep_fur.png"
        );
        assert_eq!(layers[0].tint, variants::NO_TINT, "peau non teintée");
        assert_eq!(layers[1].tint, SheepColor::Red.sheep_fur_tint());
        // La couche de laine a la géométrie de `SheepFurModel` (tête +0.6,
        // corps +1.75, pattes de hauteur 6 gonflées de 0.5) : elle déborde
        // latéralement la peau (le corps gonflé est plus large).
        assert_ne!(
            layers[0].vertices, layers[1].vertices,
            "laine = géométrie gonflée, pas la peau"
        );
        let width = |v: &[EntityVertex]| {
            v.iter()
                .map(|v| v.position[0])
                .fold(f32::NEG_INFINITY, f32::max)
                - v.iter()
                    .map(|v| v.position[0])
                    .fold(f32::INFINITY, f32::min)
        };
        assert!(
            width(&layers[1].vertices) > width(&layers[0].vertices),
            "la toison déborde la peau en largeur"
        );
        for layer in &layers {
            assert!(layer
                .indices
                .iter()
                .all(|&i| (i as usize) < layer.vertices.len()));
        }

        // Mouton `jeb_` : la teinte dynamique remplace la teinte statique de la
        // seule couche de laine, la peau reste non teintée.
        let rainbow = EntityVisualData {
            sheep_fur_tint: Some([0.1, 0.2, 0.3, 1.0]),
            ..visuals
        };
        let rainbow_layers = entity_layers_ext(&sheep, &rainbow);
        assert_eq!(rainbow_layers.len(), 2);
        assert_eq!(rainbow_layers[0].tint, variants::NO_TINT);
        assert_eq!(rainbow_layers[1].tint, [0.1, 0.2, 0.3, 1.0]);

        // Mouton tondu : une seule couche (pas de `sheep_fur`).
        let sheared = EntityVisualData {
            variant: EntityVariant::Sheep {
                color: SheepColor::Red,
                sheared: true,
            },
            ..EntityVisualData::default()
        };
        let layers = entity_layers_ext(&sheep, &sheared);
        assert_eq!(layers.len(), 1);
        assert_eq!(
            layers[0].texture_path,
            "minecraft/textures/entity/sheep/sheep.png"
        );

        let zombie = data(ModelKind::Zombie);
        let visuals = EntityVisualData {
            equipment: EntityEquipment {
                helmet: Some(ArmorPiece::new(ArmorMaterial::Diamond, ArmorSlot::Helmet)),
                main_hand: HeldItem { item_id: 1, foil: false, ..HeldItem::default() },
                ..EntityEquipment::default()
            },
            ..EntityVisualData::default()
        };
        let layers = entity_layers_ext(&zombie, &visuals);
        assert_eq!(layers.len(), 3, "base + casque + objet tenu");
        assert_eq!(
            layers[1].texture_path,
            "minecraft/textures/models/armor/diamond_layer_1.png"
        );
        assert!(layers[2].item_atlas);
    }

    /// Bébé : proportions Java (`HumanoidModel` tête 0.75, corps/chapeau 0.5).
    #[test]
    fn bebe_echelle_globale() {
        let baby = EntityRenderData {
            scale: 0.5,
            ..data(ModelKind::Zombie)
        };
        let (v, _) = entity_vertices_ext(&baby, &EntityVisualData::default());
        let adult = data(ModelKind::Zombie);
        let (a, _) = entity_vertices(&adult);
        // Largeur de la tête (autour de x = 0, au-dessus du corps).
        let head_width = |verts: &[EntityVertex]| {
            let ys: Vec<f32> = verts.iter().map(|s| s.position[1]).collect();
            let (min_y, max_y) = (
                ys.iter().cloned().fold(f32::INFINITY, f32::min),
                ys.iter().cloned().fold(f32::NEG_INFINITY, f32::max),
            );
            let seuil = min_y + (max_y - min_y) * 0.8;
            let xs: Vec<f32> = verts
                .iter()
                .filter(|s| s.position[1] >= seuil)
                .map(|s| s.position[0])
                .collect();
            xs.iter().cloned().fold(f32::NEG_INFINITY, f32::max)
                - xs.iter().cloned().fold(f32::INFINITY, f32::min)
        };
        // `HumanoidModel` : crâne bébé 0.75, chapeau (dans `bodyParts`) 0.5.
        // La largeur maximale du haut vaut 8·0.75 = 6 contre 9 pour le chapeau
        // adulte gonflé (+0.5), soit exactement 2/3.
        let ratio = head_width(&v) / head_width(&a);
        assert!(
            (ratio - 2.0 / 3.0).abs() < 1e-4,
            "ratio tête bébé = {}",
            ratio
        );
    }

    /// Bébés : la chaîne Java `LivingEntityRenderer.render` +
    /// `AgeableListModel.renderToBuffer` / `renderToBuffer` explicites
    /// (`S(-1,-1,1)·T(0,-1.5,0)·S(cible)·T(offset)`, sans échelle globale 0.5
    /// pour ces modèles) laisse les pieds au niveau de `position.y` — ancienne
    /// régression : l'échelle globale 0.5 inexistante multipliait
    /// `T(0,-1.5,0)` et enterrait les bébés de 0.75 bloc.
    #[test]
    fn bebes_pieds_au_niveau_de_la_position_bornes_java() {
        // (modèle, min_y attendu − position.y, max_y attendu − position.y).
        // Les valeurs sont les bornes exactes des groupes Java :
        //  - mouton/vache/cochon/poulet : groupe corps `S(0.5)·T(24/16,0)`,
        //    pattes à y = 24 unités → pieds à 0 ; tête du mouton
        //    `T(0, 8/16, 4/16)` → sommet `1.5 − (8 + 4)/16 = 0.875` ;
        //  - tortue : `S(1/6)·T(120/16,0)` (corps), `S(1.5/9)` (tête) ;
        //  - villageois : `VillagerRenderer.scale` `0.9375 × 0.5` ;
        //  - zombie : `HumanoidModel` tête `S(0.75)·T(16/16,0)`, corps
        //    `S(0.5)·T(24/16,0)` → sommet tête 1.125 ;
        //  - chameau : `S(0.45)·T(29.35/16,0)` ;
        //  - sniffer : `AgeableHierarchicalModel` `S(0.5)·T(24/16,0)`.
        let attendu: [(ModelKind, f32, f32); 9] = [
            (ModelKind::Sheep, 0.0, 0.875),
            (ModelKind::Cow, 0.0, 0.9375),
            (ModelKind::Pig, 0.0, 0.75),
            (ModelKind::Chicken, 0.0, 0.625),
            (ModelKind::Turtle, 0.0, 0.09375),
            (ModelKind::Villager, 0.0, 1.0784375),
            (ModelKind::Zombie, -0.00031, 1.125),
            (ModelKind::Camel, -0.00047, 1.23702),
            (ModelKind::Sniffer, -0.00938, 1.04688),
        ];
        for (kind, min_attendu, max_attendu) in attendu {
            let d = EntityRenderData {
                scale: 0.5,
                position: [0.0, 64.0, 0.0],
                ..data(kind)
            };
            let (v, _) = entity_vertices_ext(&d, &EntityVisualData::default());
            let (min_y, max_y) = bounds(&v, 1);
            let (min_rel, max_rel) = (min_y - 64.0, max_y - 64.0);
            assert!(
                (min_rel - min_attendu).abs() < 2e-3,
                "{kind:?} : pieds {min_rel} ≠ {min_attendu} (enterré de {:.3})",
                64.0 - min_y
            );
            assert!(
                (max_rel - max_attendu).abs() < 2e-3,
                "{kind:?} : sommet {max_rel} ≠ {max_attendu}"
            );
            // Aucun bébé ne doit être enfoncé dans le sol (≥ 0.75 bloc sous
            // la position avant correction).
            assert!(
                min_rel > -0.06,
                "{kind:?} : bébé enfoncé ({min_rel:.3} bloc)"
            );
        }

        // Mouton : tête au-dessus du corps (le sommet des cubes de tête reste
        // à 0.875 bloc au-dessus des pieds, comme `S(1)·T(8/16, 4/16)`).
        let sheep = EntityRenderData {
            scale: 0.5,
            position: [0.0, 64.0, 0.0],
            ..data(ModelKind::Sheep)
        };
        let (v, _) = entity_vertices_ext(&sheep, &EntityVisualData::default());
        let (min_y, max_y) = bounds(&v, 1);
        assert!((min_y - 64.0).abs() < 1e-4, "pieds mouton bébé {min_y}");
        assert!(
            (max_y - (64.0 + 0.875)).abs() < 1e-4,
            "tête mouton bébé {max_y}"
        );
    }

    /// Les couches variantes sont regroupées par texture : un mouton rouge
    /// produit deux plages (base + laine), et l'équipement d'un zombie une plage
    /// d'armure + une plage d'atlas d'objet tenu.
    #[test]
    fn couches_regroupees_par_texture() {
        use crate::render::entity::equipment::{ArmorMaterial, ArmorPiece, ArmorSlot, HeldItem};
        use crate::render::entity::variants::{EntityVariant, SheepColor};

        let sheep = EntityRenderData {
            model: ModelKind::Sheep,
            ..data(ModelKind::Sheep)
        };
        let cat = EntityRenderData {
            model: ModelKind::Cat,
            position: [1.0, 0.0, 0.0],
            ..data(ModelKind::Cat)
        };
        let visuals = [
            EntityVisualData {
                variant: EntityVariant::Sheep {
                    color: SheepColor::Red,
                    sheared: false,
                },
                ..EntityVisualData::default()
            },
            EntityVisualData {
                variant: EntityVariant::Cat {
                    variant: crate::render::entity::variants::CatVariant::Jellie,
                    collar: Some(crate::render::entity::variants::SheepColor::Red),
                },
                ..EntityVisualData::default()
            },
        ];
        let (v, i, batches) = entity_layer_batches(&[sheep, cat], &visuals);
        assert!(batches.len() >= 4, "base + laine + chat + collier");
        let paths: Vec<&str> = batches.iter().map(|b| b.texture_path.as_str()).collect();
        assert!(paths.contains(&"minecraft/textures/entity/sheep/sheep.png"));
        assert!(paths.contains(&"minecraft/textures/entity/sheep/sheep_fur.png"));
        assert!(paths.contains(&"minecraft/textures/entity/cat/jellie.png"));
        // Chaque plage couvre des sommets contigus et des indices valides.
        for b in &batches {
            assert!(b.vertex_count > 0 && b.index_count > 0);
            let end = (b.first_vertex + b.vertex_count) as usize;
            assert!(end <= v.len());
            let idx = &i[b.first_index as usize..(b.first_index + b.index_count) as usize];
            assert!(idx.iter().all(|&k| (k as usize) < v.len()));
        }

        let zombie = data(ModelKind::Zombie);
        let armed = EntityVisualData {
            equipment: EntityEquipment {
                helmet: Some(ArmorPiece::new(ArmorMaterial::Diamond, ArmorSlot::Helmet)),
                main_hand: HeldItem { item_id: 1, foil: false, ..HeldItem::default() },
                ..EntityEquipment::default()
            },
            ..EntityVisualData::default()
        };
        let (_, _, batches) = entity_layer_batches(&[zombie], &[armed]);
        let armor = batches
            .iter()
            .find(|b| b.texture_path.ends_with("diamond_layer_1.png"))
            .expect("couche d'armure");
        assert!(!armor.item_atlas);
        let held = batches
            .iter()
            .find(|b| b.item_atlas)
            .expect("objet tenu dans l'atlas");
        assert!(!held.texture_path.is_empty());
    }

    /// Les visuels par défaut produisent la géométrie historique plage par
    /// plage pour les familles à repos neutre ; l'Enderman ajoute sa couche
    /// d'yeux (deux passes, même géométrie de base), les familles à
    /// `setupAnim` Vanilla non neutre sont couvertes par leurs tests dédiés.
    #[test]
    fn plages_par_defaut_identiques() {
        for kind in ModelKind::ALL {
            if defaut_vanilla_non_neutre(kind) {
                continue;
            }
            let d = data(kind);
            let (old_v, old_i) = entity_vertices(&d);
            let (v, i, batches) = entity_layer_batches(&[d], &[EntityVisualData::default()]);
            if let Some(eyes) = match kind {
                ModelKind::Enderman => Some("minecraft/textures/entity/enderman/enderman_eyes.png"),
                ModelKind::Phantom => Some("minecraft/textures/entity/phantom_eyes.png"),
                ModelKind::Spider | ModelKind::CaveSpider => {
                    Some("minecraft/textures/entity/spider_eyes.png")
                }
                ModelKind::EnderDragon => {
                    Some("minecraft/textures/entity/enderdragon/dragon_eyes.png")
                }
                _ => None,
            } {
                let layers = entity_layers_ext(&d, &EntityVisualData::default());
                assert_eq!(layers.len(), 2, "{kind:?} : base + yeux");
                assert_eq!(layers[0].texture_path, kind.texture_path());
                assert_eq!(layers[1].texture_path, eyes);
                assert!(layers[1].emissive, "EyesLayer émissif");
                for layer in &layers {
                    assert_eq!(layer.vertices, old_v, "{kind:?} : sommets de base");
                    assert_eq!(layer.indices, old_i, "{kind:?} : indices de base");
                }
                assert_eq!(batches.len(), 2, "{kind:?} : deux plages");
                assert_eq!(batches[0].index_count as usize, old_i.len());
                assert_eq!(batches[1].index_count as usize, old_i.len());
                assert_eq!(v.len(), old_v.len() * 2);
                assert_eq!(i.len(), old_i.len() * 2);
                continue;
            }
            if kind == ModelKind::Stray {
                let layers = entity_layers_ext(&d, &EntityVisualData::default());
                assert_eq!(layers.len(), 2, "Stray : base + habits");
                assert_eq!(
                    layers[1].texture_path,
                    "minecraft/textures/entity/skeleton/stray_overlay.png"
                );
                assert_eq!(layers[1].indices.len(), old_i.len(), "7 cubes");
                assert_ne!(
                    layers[1].vertices, old_v,
                    "habit : HumanoidModel gonflé 0.25"
                );
                assert_eq!(batches.len(), 2, "Stray : deux plages");
                continue;
            }
            if kind == ModelKind::SnowGolem {
                let layers = entity_layers_ext(&d, &EntityVisualData::default());
                assert_eq!(layers.len(), 4, "golem de neige : base + 3 textures de citrouille");
                assert_eq!(layers[0].texture_path, kind.texture_path());
                let paths: Vec<&str> = batches.iter().map(|b| b.texture_path.as_str()).collect();
                assert!(paths.contains(&"minecraft_textures_block_carved_pumpkin"));
                assert!(paths.contains(&"minecraft_textures_block_pumpkin_side"));
                assert!(paths.contains(&"minecraft_textures_block_pumpkin_top"));
                continue;
            }
            if kind == ModelKind::Drowned {
                let layers = entity_layers_ext(&d, &EntityVisualData::default());
                assert_eq!(layers.len(), 2, "Drowned : base + outer layer");
                assert_eq!(layers[0].texture_path, kind.texture_path());
                assert_eq!(
                    layers[1].texture_path,
                    "minecraft/textures/entity/zombie/drowned_outer_layer.png"
                );
                assert_eq!(layers[0].vertices, old_v, "Drowned : base");
                assert_eq!(layers[1].indices.len(), old_i.len(), "7 cubes gonflés");
                assert_ne!(
                    layers[1].vertices, old_v,
                    "outer layer : géométrie CubeDeformation(0.25)"
                );
                assert_eq!(batches.len(), 2, "Drowned : deux plages");
                assert_eq!(v.len(), old_v.len() * 2);
                assert_eq!(i.len(), old_i.len() * 2);
                continue;
            }
            assert_eq!(v, old_v, "{:?} : sommets", kind);
            assert_eq!(i, old_i, "{:?} : indices", kind);
            assert_eq!(batches.len(), 1, "{:?} : une texture", kind);
            assert_eq!(batches[0].texture_path, kind.texture_path());
            assert_eq!(batches[0].index_count as usize, old_i.len());
        }
    }

    /// `WitherArmorLayer` + clignotement `wither_invulnerable.png` :
    /// énergie swirl à ≤ 50 % PV (géométrie gonflée 0,5, teinte 0,5), et
    /// texture d'invulnérabilité selon `Invul / 5 % 2` (seuil 80).
    #[test]
    fn couche_armure_et_texture_invulnerable_du_wither() {
        let base = data(ModelKind::Wither);
        let plain = entity_layers_ext(&base, &EntityVisualData::default());
        assert_eq!(plain.len(), 1);
        assert_eq!(
            plain[0].texture_path,
            "minecraft/textures/entity/wither/wither.png"
        );

        let mut visuals = EntityVisualData::default();
        visuals.animation.wither_powered = true;
        let armored = entity_layers_ext(&base, &visuals);
        assert_eq!(armored.len(), 2);
        assert_eq!(
            armored[1].texture_path,
            "minecraft/textures/entity/wither/wither_armor.png"
        );
        assert_eq!(armored[1].tint, [0.5, 0.5, 0.5, 1.0]);
        assert_ne!(armored[1].vertices, armored[0].vertices, "CubeDeformation(0.5)");
        assert_eq!(armored[1].indices.len(), armored[0].indices.len());

        for (ticks, invulnerable) in [
            (0, false),
            (100, true),
            (81, true),
            (80, true),
            (75, false),
            (70, true),
            (65, false),
            (60, true),
            (10, true),
            (5, false),
        ] {
            assert_eq!(
                wither_uses_invulnerable_texture(ticks),
                invulnerable,
                "Invul = {ticks}"
            );
        }
        let mut invuln = EntityVisualData::default();
        invuln.animation.wither_invulnerable_ticks = 100;
        let layers = entity_layers_ext(&base, &invuln);
        assert_eq!(
            layers[0].texture_path,
            "minecraft/textures/entity/wither/wither_invulnerable.png"
        );
    }

    /// `EnergySwirlLayer` : décalage UV Vanilla et lots `energy_swirl`
    /// (creeper chargé → `creeper_armor.png`, Wither ≤ 50 % PV →
    /// `wither_armor.png`), teinte 0,5 et UV décalées de `(xOffset(f), f·0,01)`.
    #[test]
    fn couche_energy_swirl_creeper_et_wither() {
        let [cx, cy] = energy_swirl_uv_offset(ModelKind::Creeper, 150.0);
        assert!((cx - 0.5).abs() < 1e-5 && (cy - 0.5).abs() < 1e-5);
        let [wx, wy] = energy_swirl_uv_offset(ModelKind::Wither, 100.0);
        assert!((wx - (2.0f32.cos() * 3.0 % 1.0)).abs() < 1e-5);
        assert!(wy.abs() < 1e-5, "100 × 0,01 = 1 → modulo 0");
        let [wx2, _] = energy_swirl_uv_offset(ModelKind::Wither, 25.0);
        assert!((wx2 - (0.5f32.cos() * 3.0 % 1.0)).abs() < 1e-5);
        assert_eq!(energy_swirl_uv_offset(ModelKind::Pig, 12.5), [0.0, 0.125]);

        let wrap = |d: f32| {
            let r = d.rem_euclid(1.0);
            r.min(1.0 - r)
        };

        // Creeper chargé à f = 150 → décalage (0,5, 0,5).
        let creeper = data(ModelKind::Creeper);
        let mut cv = EntityVisualData::default();
        cv.animation.age_in_ticks = 150.0;
        cv.animation.creeper_powered = true;
        let (verts, _idx, batches) = entity_layer_batches(&[creeper], &[cv]);
        let base = batches
            .iter()
            .find(|b| b.texture_path.ends_with("/creeper/creeper.png"))
            .expect("couche de base");
        let swirl = batches
            .iter()
            .find(|b| b.energy_swirl)
            .expect("lot energy swirl");
        assert_eq!(
            swirl.texture_path,
            "minecraft/textures/entity/creeper/creeper_armor.png"
        );
        assert!(!swirl.emissive);
        let bs = base.first_vertex as usize;
        let ss = swirl.first_vertex as usize;
        assert_eq!(base.vertex_count, swirl.vertex_count);
        for i in 0..swirl.vertex_count as usize {
            let b = verts[bs + i];
            let s = verts[ss + i];
            assert_eq!(s.tint, [0.5, 0.5, 0.5, 1.0]);
            assert!(wrap(s.uv[0] - b.uv[0] - 0.5) < 1e-4);
            assert!(wrap(s.uv[1] - b.uv[1] - 0.5) < 1e-4);
        }

        // Wither à f = 25,2 : décalage x = cos(0,504)×3, y = 0,252.
        let wither = data(ModelKind::Wither);
        let mut wv = EntityVisualData::default();
        wv.animation.age_in_ticks = 25.2;
        wv.animation.wither_powered = true;
        let [wdx, wdy] = energy_swirl_uv_offset(ModelKind::Wither, 25.2);
        let (verts, _idx, batches) = entity_layer_batches(&[wither], &[wv]);
        let base = batches
            .iter()
            .find(|b| b.texture_path.ends_with("/wither/wither.png"))
            .expect("couche de base");
        let swirl = batches
            .iter()
            .find(|b| b.energy_swirl)
            .expect("lot energy swirl");
        assert_eq!(
            swirl.texture_path,
            "minecraft/textures/entity/wither/wither_armor.png"
        );
        let bs = base.first_vertex as usize;
        let ss = swirl.first_vertex as usize;
        assert_eq!(base.vertex_count, swirl.vertex_count);
        for i in 0..swirl.vertex_count as usize {
            let b = verts[bs + i];
            let s = verts[ss + i];
            assert_eq!(s.tint, [0.5, 0.5, 0.5, 1.0]);
            assert!(wrap(s.uv[0] - b.uv[0] - wdx) < 1e-4);
            assert!(wrap(s.uv[1] - b.uv[1] - wdy) < 1e-4);
        }
        // Sans `isPowered`, aucune couche swirl.
        let plain: Vec<_> = batches.iter().filter(|b| b.energy_swirl).collect();
        assert_eq!(plain.len(), 1);
    }

    /// Les teintes de couche (`RenderLayer.renderToBuffer`) sont désormais
    /// appliquées aux sommets des lots : laine de mouton colorée (texte gris
    /// teinté) et alpha pulsé des couches émissives du Warden.
    #[test]
    fn teintes_des_couches_appliquees_aux_sommets() {
        use crate::render::entity::variants::{EntityVariant, SheepColor};
        let sheep = data(ModelKind::Sheep);
        let red = SheepColor::Red.sheep_fur_tint();
        let visuals = EntityVisualData {
            variant: EntityVariant::Sheep {
                color: SheepColor::Red,
                sheared: false,
            },
            ..EntityVisualData::default()
        };
        let (verts, _, batches) = entity_layer_batches(&[sheep], &[visuals]);
        let fur = batches
            .iter()
            .find(|b| b.texture_path.ends_with("sheep_fur.png"))
            .expect("laine");
        let start = fur.first_vertex as usize;
        let end = start + fur.vertex_count as usize;
        assert!(end > start);
        assert!(
            verts[start..end].iter().all(|v| v.tint == red),
            "laine rouge teintée comme RenderLayer"
        );
        let base = batches
            .iter()
            .find(|b| !b.energy_swirl && !b.emissive && b.texture_path.ends_with("sheep.png"))
            .expect("base mouton");
        let bstart = base.first_vertex as usize;
        let bend = bstart + base.vertex_count as usize;
        assert!(verts[bstart..bend].iter().all(|v| v.tint == variants::NO_TINT));

        let warden = data(ModelKind::Warden);
        let mut wv = EntityVisualData::default();
        wv.animation.warden_tendril_animation = 0.5;
        let (verts, _, batches) = entity_layer_batches(&[warden], &[wv]);
        let tendrils = batches
            .iter()
            .find(|b| {
                b.emissive
                    && b.texture_path
                        .ends_with("entity/warden/warden.png")
            })
            .expect("couche tentacules émissive");
        let start = tendrils.first_vertex as usize;
        let end = start + tendrils.vertex_count as usize;
        assert!(verts[start..end]
            .iter()
            .all(|v| (v.tint[3] - 0.5).abs() < 1e-5));
    }

    /// Couches de rendu manquantes : `PhantomEyesLayer`/`SpiderEyesLayer`
    /// émissives (`RenderType.eyes`) et `StrayClothingLayer`
    /// (`stray_overlay.png` sur `HumanoidModel` gonflé 0.25).
    #[test]
    fn couches_yeux_emissives_et_habits_stray() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        for (kind, eyes) in [
            (ModelKind::Phantom, "minecraft/textures/entity/phantom_eyes.png"),
            (ModelKind::Spider, "minecraft/textures/entity/spider_eyes.png"),
            (ModelKind::CaveSpider, "minecraft/textures/entity/spider_eyes.png"),
            (ModelKind::Enderman, "minecraft/textures/entity/enderman/enderman_eyes.png"),
            (ModelKind::EnderDragon, "minecraft/textures/entity/enderdragon/dragon_eyes.png"),
        ] {
            let layers = entity_layers_ext(&data(kind), &EntityVisualData::default());
            assert_eq!(layers.len(), 2, "{kind:?}");
            assert_eq!(layers[1].texture_path, eyes);
            assert!(layers[1].emissive);
            assert!(!layers[0].emissive);
        }
        let stray = entity_layers_ext(&data(ModelKind::Stray), &EntityVisualData::default());
        assert_eq!(stray.len(), 2);
        assert_eq!(
            stray[1].texture_path,
            "minecraft/textures/entity/skeleton/stray_overlay.png"
        );
        assert!(!stray[1].emissive);
        assert_ne!(stray[1].vertices, stray[0].vertices);
        assert_eq!(stray[1].indices.len(), stray[0].indices.len());
    }

    /// Une variante dont la texture n'existe pas reste une simple chaîne de
    /// chemin : la génération CPU ne panique jamais (le repli est fait à
    /// l'upload GPU, cf. `entity::texture`).
    #[test]
    fn variante_texture_absente_ne_panique_pas() {
        use crate::render::entity::variants::{
            VillagerLevel, VillagerProfession, VillagerType, VillagerVariant,
        };
        let d = data(ModelKind::Villager);
        let visuals = EntityVisualData {
            variant: EntityVariant::Villager(VillagerVariant {
                kind: VillagerType::Snow,
                profession: VillagerProfession::Weaponsmith,
                level: VillagerLevel::Master,
            }),
            ..EntityVisualData::default()
        };
        let (v, i, batches) = entity_layer_batches(&[d], &[visuals]);
        assert!(!v.is_empty() && !i.is_empty());
        assert_eq!(batches.len(), 4, "base + type + profession + niveau");
    }

    /// Bascule de mort : `setupRotations` donne `0°` à `deathTime` 0/1,
    /// `sqrt(((t−1)/20)·1.6)·90°` ensuite, bornée à 90° (`getFlipDegrees`).
    #[test]
    fn bascule_de_mort_formule_vanilla() {
        assert_eq!(death_tilt_degrees(0.0), 0.0);
        assert_eq!(death_tilt_degrees(1.0), 0.0);
        let at5 = death_tilt_degrees(5.0);
        assert!((at5 - 90.0 * 0.32f32.sqrt()).abs() < 1e-5, "5 ticks = {at5}");
        assert!((death_tilt_degrees(20.0) - 90.0).abs() < 1e-5);
        assert_eq!(death_tilt_degrees(40.0), 90.0, "borné à 90°");
    }

    /// La bascule traverse `entity_layers_ext` : à la fin de la mort, le
    /// zombie couché n'a plus de hauteur verticale (rotation autour des pieds).
    #[test]
    fn bascule_de_mort_traverse_les_couches() {
        let d = data(ModelKind::Zombie);
        let (debout, _) = entity_vertices_ext(&d, &EntityVisualData::default());
        let max_y = |v: &[EntityVertex]| {
            v.iter().fold(f32::MIN, |m, s| m.max(s.position[1]))
        };
        assert!(max_y(&debout) > 1.5, "zombie debout ≈ 2 blocs");

        let visuals = EntityVisualData {
            animation: EntityAnimationState {
                death_time: 1.0, // 20 ticks
                ..EntityAnimationState::default()
            },
            ..EntityVisualData::default()
        };
        let (couche, _) = entity_vertices_ext(&d, &visuals);
        // Couché, la hauteur restante est l'épaisseur du modèle (≈ 0.5 bloc),
        // plus la hauteur debout (≈ 2 blocs).
        assert!(
            max_y(&couche) < 0.6,
            "couché : max y = {} (debout : {})",
            max_y(&couche),
            max_y(&debout)
        );
    }

    /// `PufferfishRenderer` : le modèle dépend de `getPuffState()` —
    /// 0 = `PufferfishSmallModel` (6 boîtes), 1 = `PufferfishMidModel`
    /// (11 boîtes), 2 = `PufferfishBigModel` (13 boîtes), même texture
    /// `fish/pufferfish.png` ; la pose étendue anime `right_fin`/`left_fin`
    /// (petit) ou `right_blue_fin`/`left_blue_fin` (moyen/grand).
    #[test]
    fn pufferfish_model_selon_etat_de_gonflement() {
        let d = data(ModelKind::Pufferfish);
        let render = |state: i32| {
            let visuals = EntityVisualData {
                animation: EntityAnimationState {
                    puffer_puff_state: state,
                    age_in_ticks: 5.0,
                    ..EntityAnimationState::default()
                },
                ..EntityVisualData::default()
            };
            entity_layers_ext(&d, &visuals)
        };
        for (state, cubes) in [(0i32, 6usize), (1, 11), (2, 13)] {
            let layers = render(state);
            assert_eq!(layers.len(), 1);
            assert_eq!(layers[0].vertices.len(), cubes * 24, "état {state}");
            assert_eq!(layers[0].indices.len(), cubes * 36, "état {state}");
            assert_eq!(
                layers[0].texture_path,
                "minecraft/textures/entity/fish/pufferfish.png"
            );
        }
        assert_ne!(
            render(0)[0].vertices,
            render(1)[0].vertices,
            "les états 0 et 1 utilisent des géométries distinctes"
        );
        // Rotation des nageoires à `ageInTicks = 5` :
        // `-0.2 + 0.4·sin(1.0)` ≈ 0.1366 rad, appliquée aux noms du modèle.
        let p = crate::render::entity::animation::part_pose_ext(
            &d,
            &EntityAnimationState {
                puffer_puff_state: 0,
                age_in_ticks: 5.0,
                ..EntityAnimationState::default()
            },
            "right_fin",
            [0.0; 3],
        );
        assert!((p.rotation[2] - (-0.2 + 0.4 * 1.0f32.sin())).abs() < 1e-5);
        let m = crate::render::entity::animation::part_pose_ext(
            &d,
            &EntityAnimationState {
                puffer_puff_state: 1,
                age_in_ticks: 5.0,
                ..EntityAnimationState::default()
            },
            "left_blue_fin",
            [0.0; 3],
        );
        assert!((m.rotation[2] - (0.2 - 0.4 * 1.0f32.sin())).abs() < 1e-5);
    }

    /// Overlay rouge de dégâts (`hurtTime > 0 || deathTime > 0`) : G/B sont
    /// multipliés par `1 − 178/255`, comme la teinte joueur.
    #[test]
    fn teinte_de_degats_appliquee_aux_mobs() {
        let d = data(ModelKind::Zombie);
        let factor = 1.0 - 178.0 / 255.0;
        for (hurt, death) in [(1.0, 0.0), (0.0, 1.0)] {
            let visuals = EntityVisualData {
                animation: EntityAnimationState {
                    hurt_time: hurt,
                    death_time: death,
                    ..EntityAnimationState::default()
                },
                ..EntityVisualData::default()
            };
            let (v, _) = entity_vertices_ext(&d, &visuals);
            assert!(!v.is_empty());
            assert!(
                v.iter()
                    .all(|s| (s.tint[1] - factor).abs() < 1e-6
                        && (s.tint[2] - factor).abs() < 1e-6),
                "hurt={hurt} death={death} : teinte rouge"
            );
        }
        // Sans dégât : aucune modification (non-régression).
        let (sain, _) = entity_vertices_ext(&d, &EntityVisualData::default());
        assert!(sain.iter().all(|s| s.tint == [1.0; 4]));
    }

    /// Les UV de chaque famille tombent sur la texture Vanilla : au moins la
    /// moitié des quads échantillonne un texel opaque (un modèle invisible
    /// échantillonnerait uniquement les zones transparentes de sa texture).
    #[test]
    fn textures_des_modeles_alignees() {
        let root = std::path::Path::new("./assets");
        for kind in ModelKind::ALL {
            let img = image::open(root.join(kind.texture_path()))
                .unwrap_or_else(|e| panic!("{kind:?}: {e}"))
                .to_rgba8();
            let (w, h) = img.dimensions();
            let (v, _) = entity_vertices_ext(&data(kind), &EntityVisualData::default());
            let mut opaque = 0usize;
            let mut quads = 0usize;
            for quad in v.chunks_exact(4) {
                quads += 1;
                let mut visible = false;
                for p in quad {
                    // Centre + coins rentrés : un quad « plein » peut avoir un
                    // centre transparent (trou de texture), l'inverse aussi.
                    for (du, dv) in [
                        (0.0, 0.0),
                        (0.25, 0.25),
                        (-0.25, 0.25),
                        (0.25, -0.25),
                        (-0.25, -0.25),
                    ] {
                        let u = (p.uv[0] + du).clamp(0.0, 0.999);
                        let vv = (p.uv[1] + dv).clamp(0.0, 0.999);
                        let x = (u * w as f32) as u32;
                        let y = (vv * h as f32) as u32;
                        if img.get_pixel(x, y)[3] > 25 {
                            visible = true;
                        }
                    }
                }
                if visible {
                    opaque += 1;
                }
            }
            let ratio = opaque as f32 / quads.max(1) as f32;
            assert!(
                ratio > 0.5,
                "{kind:?} : seulement {opaque}/{quads} quads opaques — modèle et texture désalignés"
            );
        }
    }
    /// `PandaRenderer.setupRotations` : assise et roulade transforment les
    /// sommets, l'état neutre reste identique.
    #[test]
    fn panda_setup_rotations_assise_et_roulade() {
        let data = EntityRenderData {
               renderer_scale: [1.0; 3],
            model: ModelKind::Panda,
            position: [0.0; 3],
            yaw: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            scale: 1.0,
        };
        let base = entity_layers_ext(&data, &EntityVisualData::default());
        let base_v = &base[0].vertices;
        let mut sit_vis = EntityVisualData::default();
        sit_vis.animation.panda_sit_amount = 1.0;
        let sit = entity_layers_ext(&data, &sit_vis);
        assert!(
            base_v
                .iter()
                .zip(sit[0].vertices.iter())
                .any(|(a, b)| (a.position[1] - b.position[1]).abs() > 1e-3),
            "l'assise déplace le panda"
        );
        let mut roll_vis = EntityVisualData::default();
        roll_vis.animation.panda_roll_counter = 8;
        let roll = entity_layers_ext(&data, &roll_vis);
        assert!(
            base_v
                .iter()
                .zip(roll[0].vertices.iter())
                .any(|(a, b)| (a.position[1] - b.position[1]).abs() > 1e-3),
            "la roulade tourne le panda"
        );
    }


    /// `SaddleLayer` cochon/strider et `StriderRenderer` froid : couleur du
    /// strider quand `isSuffocating()`, tremblement de `setupRotations`, et
    /// couche de selle superposée seulement si `saddled`.
    #[test]
    fn couches_selle_pig_strider_et_texture_froide() {
        let data = |model| EntityRenderData {
                renderer_scale: [1.0; 3],
            model,
            position: [0.0; 3],
            yaw: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            scale: 1.0,
        };
        let pig = data(ModelKind::Pig);
        let plain = entity_layers_ext(&pig, &EntityVisualData::default());
        assert_eq!(plain.len(), 1);
        let mut vis = EntityVisualData::default();
        vis.animation.saddled = true;
        let saddled = entity_layers_ext(&pig, &vis);
        assert_eq!(saddled.len(), 2, "base + selle");
        assert_eq!(
            saddled[1].texture_path,
            "minecraft/textures/entity/pig/pig_saddle.png"
        );

        let strider = data(ModelKind::Strider);
        let mut cold = EntityVisualData::default();
        cold.animation.saddled = true;
        cold.animation.strider_suffocating = true;
        let cold_layers = entity_layers_ext(&strider, &cold);
        assert_eq!(
            cold_layers[0].texture_path,
            "minecraft/textures/entity/strider/strider_cold.png"
        );
        assert_eq!(
            cold_layers[1].texture_path,
            "minecraft/textures/entity/strider/strider_saddle.png"
        );
        // `isShaking` : le lacet du corps est décalé de cos(ticks × 3,25)·π·0,4.
        let warm = entity_layers_ext(&strider, &EntityVisualData::default());
        assert_ne!(
            cold_layers[0].vertices[0].position,
            warm[0].vertices[0].position
        );

        // `LivingEntityRenderer.isShaking` générique (`isFullyFrozen`, ou
        // conversion du zombie-villageois) : même tremblement sur tout modèle.
        let cow = data(ModelKind::Cow);
        let still = entity_layers_ext(&cow, &EntityVisualData::default());
        let mut frozen = EntityVisualData::default();
        frozen.animation.shaking = true;
        frozen.animation.age_in_ticks = 3.0;
        let shaken = entity_layers_ext(&cow, &frozen);
        assert!(
            still[0]
                .vertices
                .iter()
                .zip(shaken[0].vertices.iter())
                .any(|(a, b)| (a.position[0] - b.position[0]).abs() > 1e-3
                    || (a.position[2] - b.position[2]).abs() > 1e-3),
            "tout mob gelé tremble"
        );
    }

    /// `IronGolemCrackinessLayer` : la couche de fissures suit la santé du
    /// golem (HIGH < 25 %, MEDIUM, LOW ≥ 50 %, NONE ≥ 75 %), avec la même
    /// géométrie que le modèle et la texture Vanilla dédiée.
    #[test]
    fn couche_fissures_golem_de_fer() {
        let golem = data(ModelKind::IronGolem);
        let intact = EntityVisualData::default();
        let base = entity_layers_ext(&golem, &intact);
        assert!(
            base.iter()
                .all(|l| !l.texture_path.contains("crackiness")),
            "golem intact sans couche de fissures"
        );
        for (crack, name) in [
            (0u8, "iron_golem_crackiness_high.png"),
            (1, "iron_golem_crackiness_medium.png"),
            (2, "iron_golem_crackiness_low.png"),
        ] {
            let mut visuals = EntityVisualData::default();
            visuals.animation.iron_golem_crackiness = crack;
            let layers = entity_layers_ext(&golem, &visuals);
            let layer = layers
                .iter()
                .find(|l| l.texture_path.ends_with(name))
                .unwrap_or_else(|| panic!("couche {name} attendue"));
            assert_eq!(
                layer.texture_path,
                format!("minecraft/textures/entity/iron_golem/{name}")
            );
            assert_eq!(layer.vertices.len(), base[0].vertices.len());
            assert!(!layer.item_atlas);
        }
        assert_eq!(iron_golem_crack_texture(3), None);
        // Seuil de santé : `IronGolem.Crackiness.byFraction`.
        assert_eq!(crate::entity::mob::iron_golem_crackiness(20.0, 100.0), 0);
        assert_eq!(crate::entity::mob::iron_golem_crackiness(30.0, 100.0), 1);
        assert_eq!(crate::entity::mob::iron_golem_crackiness(60.0, 100.0), 2);
        assert_eq!(crate::entity::mob::iron_golem_crackiness(80.0, 100.0), 3);
    }

    /// Le chemin rapide `entity_layer_batches` (couche de base partagée sans
    /// clone, groupement direct) produit exactement les mêmes sommets, indices
    /// et plages que la référence `entity_layers_ext` + `batch_entity_layers`,
    /// pour toutes les familles et des variantes/équipements/animations variés.
    #[test]
    fn chemin_rapide_batches_identique_a_la_reference() {
        use crate::render::entity::equipment::{
            ArmorMaterial, ArmorPiece, ArmorSlot, EntityEquipment,
        };
        use crate::render::entity::variants::{
            EntityVariant, LlamaColor, LlamaDecor, SheepColor, VillagerLevel, VillagerProfession,
            VillagerType, VillagerVariant,
        };
        let mut entities = Vec::new();
        let mut visuals = Vec::new();
        for (i, &kind) in ModelKind::ALL.iter().enumerate() {
            let mut d = data(kind);
            d.position = [i as f32 * 2.0, 64.0, i as f32];
            d.yaw = (i as f32 * 23.0) % 360.0;
            d.head_yaw = 15.0;
            d.head_pitch = -10.0;
            d.limb_swing = 0.4;
            d.limb_swing_amount = 0.7;
            let mut v = EntityVisualData::default();
            v.light = Some(0xA5);
            v.animation.age_in_ticks = (i % 7) as f32;
            v.animation.hurt_time = if i % 2 == 0 { 0.5 } else { 0.0 };
            v.animation.death_time = if i % 5 == 0 { 0.3 } else { 0.0 };
            v.animation.panda_sit_amount = 0.4;
            v.animation.panda_roll_amount = 0.2;
            v.animation.saddled = matches!(kind, ModelKind::Pig | ModelKind::Strider);
            v.animation.creeper_powered = kind == ModelKind::Creeper && i % 2 == 0;
            match kind {
                ModelKind::Sheep => {
                    v.variant = EntityVariant::Sheep {
                        color: SheepColor::Blue,
                        sheared: i % 2 == 0,
                    };
                }
                ModelKind::Horse => {
                    v.variant = EntityVariant::Horse {
                        color: Default::default(),
                        marking: Default::default(),
                        armor: Some(crate::render::entity::variants::HorseArmor::Diamond),
                    };
                }
                ModelKind::Llama => {
                    v.variant = EntityVariant::Llama {
                        color: LlamaColor::White,
                        decor: LlamaDecor::Carpet(SheepColor::Blue),
                    };
                }
                ModelKind::Villager => {
                    v.variant = EntityVariant::Villager(VillagerVariant {
                        kind: VillagerType::Plains,
                        profession: VillagerProfession::Librarian,
                        level: VillagerLevel::Expert,
                    });
                }
                ModelKind::Pufferfish => {
                    v.animation.puffer_puff_state = (i % 3) as i32;
                }
                _ => {}
            }
            if crate::render::entity::equipment::supports_armor(kind) || kind == ModelKind::Zombie {
                v.equipment = EntityEquipment {
                    helmet: Some(ArmorPiece::new(ArmorMaterial::Iron, ArmorSlot::Helmet)),
                    chestplate: Some(ArmorPiece::new(
                        ArmorMaterial::Diamond,
                        ArmorSlot::Chestplate,
                    )),
                    ..Default::default()
                };
            }
            entities.push(d);
            visuals.push(v);
        }
        let (fast_v, fast_i, fast_b) = entity_layer_batches(&entities, &visuals);
        let mut layers = Vec::new();
        for (d, v) in entities.iter().zip(visuals.iter()) {
            layers.extend(entity_layers_ext(d, v));
        }
        let (ref_v, ref_i, ref_b) = batch_entity_layers(layers);
        assert_eq!(fast_b, ref_b, "plages par texture");
        assert_eq!(fast_v, ref_v, "sommets");
        assert_eq!(fast_i, ref_i, "indices");
    }

    /// `EntityBatchScratch` réutilisé sur des listes différentes (plus
    /// petite, avec variantes, puis vide) redonne exactement le résultat de
    /// l'appel sans allocation et ne laisse aucun lot résiduel.
    #[test]
    fn scratch_reutilise_equivaut_aux_lots_sans_allocation() {
        use crate::render::entity::variants::SheepColor;
        let a = data(ModelKind::Zombie);
        let b = data(ModelKind::Sheep);
        let sheep = EntityVisualData {
            variant: EntityVariant::Sheep {
                color: SheepColor::White,
                sheared: false,
            },
            ..Default::default()
        };
        let mut scratch = EntityBatchScratch::default();
        for (entities, visuals) in [
            (vec![a.clone(), b.clone()], vec![EntityVisualData::default(), sheep.clone()]),
            (vec![b.clone()], vec![sheep.clone()]),
            (vec![a.clone(), a.clone()], vec![EntityVisualData::default(); 2]),
        ] {
            let (rv, ri, rb) = entity_layer_batches(&entities, &visuals);
            let (v, i, b) = entity_layer_batches_into(&mut scratch, &entities, &visuals);
            assert_eq!(v, &rv[..]);
            assert_eq!(i, &ri[..]);
            assert_eq!(b.len(), rb.len());
            for (x, y) in b.iter().zip(rb.iter()) {
                assert_eq!(x.texture_path, y.texture_path);
                assert_eq!(x.item_atlas, y.item_atlas);
                assert_eq!(x.first_vertex, y.first_vertex);
                assert_eq!(x.vertex_count, y.vertex_count);
                assert_eq!(x.first_index, y.first_index);
                assert_eq!(x.index_count, y.index_count);
            }
        }
        let empty_e: Vec<EntityRenderData> = Vec::new();
        let empty_v: Vec<EntityVisualData> = Vec::new();
        let (v, i, b) = entity_layer_batches_into(&mut scratch, &empty_e, &empty_v);
        assert!(v.is_empty() && i.is_empty() && b.is_empty());
    }

    /// Mesure reproductible de `entity_layer_batches` sur 200 entités variées
    /// (familles, variantes, équipement, animation). Ignoré par défaut :
    /// `cargo test --bin minecraft_rs --profile test -- --ignored --nocapture bench_entity_layer_batches`.
    #[test]
    #[ignore]
    fn bench_entity_layer_batches_200() {
        use crate::render::entity::equipment::{
            ArmorMaterial, ArmorPiece, ArmorSlot, EntityEquipment,
        };
        use crate::render::entity::variants::{EntityVariant, SheepColor};
        let models = [
            ModelKind::Zombie,
            ModelKind::Cow,
            ModelKind::Sheep,
            ModelKind::Enderman,
            ModelKind::Drowned,
            ModelKind::Horse,
            ModelKind::IronGolem,
            ModelKind::Villager,
            ModelKind::Creeper,
            ModelKind::Spider,
            ModelKind::Pig,
            ModelKind::Wolf,
            ModelKind::Rabbit,
            ModelKind::Chicken,
            ModelKind::Skeleton,
        ];
        let mut entities = Vec::with_capacity(200);
        let mut visuals = Vec::with_capacity(200);
        for i in 0..200usize {
            let model = models[i % models.len()];
            let mut d = data(model);
            d.position = [(i % 20) as f32, 64.0, (i / 20) as f32];
            d.yaw = (i as f32 * 17.0) % 360.0;
            d.head_yaw = ((i * 31) % 90) as f32 - 45.0;
            d.head_pitch = ((i * 13) % 60) as f32 - 30.0;
            d.limb_swing = (i as f32 * 0.3).sin();
            d.limb_swing_amount = 0.8;
            let mut v = EntityVisualData::default();
            v.light = Some(((i % 16) as u8) << 4 | 15);
            v.animation.age_in_ticks = i as f32;
            v.animation.attack_ticks = (i % 5) as f32 * 0.2;
            v.animation.hurt_time = if i % 7 == 0 { 0.5 } else { 0.0 };
            v.animation.death_time = if i % 11 == 0 { 0.4 } else { 0.0 };
            if model == ModelKind::Sheep {
                v.variant = EntityVariant::Sheep {
                    color: SheepColor::ALL[i % SheepColor::ALL.len()],
                    sheared: i % 3 == 0,
                };
            }
            if model == ModelKind::Horse {
                v.variant = EntityVariant::Horse {
                    color: Default::default(),
                    marking: Default::default(),
                    armor: Some(crate::render::entity::variants::HorseArmor::Iron),
                };
            }
            if i % 4 == 0 {
                v.equipment = EntityEquipment {
                    helmet: Some(ArmorPiece::new(ArmorMaterial::Iron, ArmorSlot::Helmet)),
                    chestplate: Some(ArmorPiece::new(ArmorMaterial::Diamond, ArmorSlot::Chestplate)),
                    leggings: Some(ArmorPiece::new(ArmorMaterial::Gold, ArmorSlot::Leggings)),
                    boots: Some(ArmorPiece::new(ArmorMaterial::Leather, ArmorSlot::Boots)),
                    ..Default::default()
                };
            }
            if model == ModelKind::Enderman || model == ModelKind::Creeper {
                v.animation.age_in_ticks = 3.0;
            }
            entities.push(d);
            visuals.push(v);
        }
        // Échauffement.
        let (wv, wi, wb) = entity_layer_batches(&entities, &visuals);
        assert!(!wv.is_empty() && !wi.is_empty() && !wb.is_empty());
        let mut best = f64::INFINITY;
        let mut best_reuse = f64::INFINITY;
        let iterations = 20;
        for _trial in 0..5 {
            let start = std::time::Instant::now();
            for _ in 0..iterations {
                let (v, i, b) = entity_layer_batches(&entities, &visuals);
                std::hint::black_box((&v, &i, &b));
            }
            let ms = start.elapsed().as_secs_f64() * 1000.0 / iterations as f64;
            best = best.min(ms);

            let mut scratch = EntityBatchScratch::default();
            scratch.build(&entities, &visuals);
            let start = std::time::Instant::now();
            for _ in 0..iterations {
                let (v, i, b) = entity_layer_batches_into(&mut scratch, &entities, &visuals);
                std::hint::black_box((v, i, b));
            }
            let ms = start.elapsed().as_secs_f64() * 1000.0 / iterations as f64;
            best_reuse = best_reuse.min(ms);
        }
        println!(
            "bench_entity_layer_batches_200 : allocation {:.3} ms/appel, scratch réutilisé {:.3} ms/appel ({} sommets/appel)",
            best,
            best_reuse,
            wv.len()
        );
    }

    /// `EntityVisualData::render_transform` applique la matrice monde finale à
    /// toutes les couches après `world_transform` (cas `SpawnerRenderer`).
    #[test]
    fn render_transform_applique_echelle_et_translation() {
        use cgmath::{Matrix4, Vector3};
        let d = data(ModelKind::Zombie);
        let (v0, _) = entity_vertices_ext(&d, &EntityVisualData::default());
        let m = Matrix4::from_translation(Vector3::new(10.0, 64.0, 20.0))
            * Matrix4::from_scale(0.5f32);
        let vis = EntityVisualData {
            render_transform: Some(m),
            ..Default::default()
        };
        let (v1, _) = entity_vertices_ext(&d, &vis);
        assert_eq!(v0.len(), v1.len());
        for (a, b) in v0.iter().zip(v1.iter()) {
            assert!((b.position[0] - (a.position[0] * 0.5 + 10.0)).abs() < 1e-4);
            assert!((b.position[1] - (a.position[1] * 0.5 + 64.0)).abs() < 1e-4);
            assert!((b.position[2] - (a.position[2] * 0.5 + 20.0)).abs() < 1e-4);
        }
    }

    /// `EntityVisualData::render_offset` (Enderman « creepy ») : translation
    /// monde appliquée à toutes les couches, sans être tournée/échelle par
    /// `world_transform`.
    #[test]
    fn render_offset_enderman_creepy_translation_monde() {
        let d = data(ModelKind::Enderman);
        let (v0, _) = entity_vertices_ext(&d, &EntityVisualData::default());
        let vis = EntityVisualData {
            render_offset: [0.015, 0.0, -0.025],
            ..Default::default()
        };
        let (v1, _) = entity_vertices_ext(&d, &vis);
        assert_eq!(v0.len(), v1.len());
        for (a, b) in v0.iter().zip(v1.iter()) {
            assert!((b.position[0] - (a.position[0] + 0.015)).abs() < 1e-4);
            assert!((b.position[1] - a.position[1]).abs() < 1e-5);
            assert!((b.position[2] - (a.position[2] - 0.025)).abs() < 1e-4);
        }
        // Nul : aucune modification (comparaison bit à bit des positions).
        let plain = EntityVisualData::default();
        assert_eq!(plain.render_offset, [0.0; 3]);
        let (v2, _) = entity_vertices_ext(&d, &plain);
        assert_eq!(v0, v2);
    }

    /// `LivingEntityRenderer.isEntityUpsideDown` : `Dinnerbone`/`Grumm`
    /// inverse le tangage et le lacet relatif de la tête et retourne le modèle
    /// autour de `getBbHeight() + 0.1` (`setupRotations`).
    #[test]
    fn entite_retournee_dinnerbone_et_grumm() {
        let base = EntityRenderData {
            model: ModelKind::Zombie,
            position: [0.0, 0.0, 0.0],
            yaw: 0.0,
            head_yaw: 25.0,
            head_pitch: 15.0,
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            scale: 1.0,
            renderer_scale: [1.0; 3],
        };
        let visuals = EntityVisualData {
            upside_down: true,
            upside_down_height: 1.95,
            ..EntityVisualData::default()
        };
        let prepared = prepare_entity(&base, &visuals);
        assert_eq!(prepared.data.head_yaw, -25.0);
        assert_eq!(prepared.data.head_pitch, -15.0);
        let normal = prepare_entity(&base, &EntityVisualData::default());
        assert_eq!(normal.data.head_yaw, 25.0);
        assert_ne!(normal.transform, prepared.transform);

        // Base neutre (sans rotation de tête) : `Rz(π)` après `S(−1,−1,1)`
        // correspond à `y' = h + 0,1 − y` et `x' = −x` par rapport au rendu
        // normal, sur chaque sommet du modèle dans le même ordre.
        let neutral = EntityRenderData {
            head_yaw: 0.0,
            head_pitch: 0.0,
            ..base
        };
        let (v_norm, _) = base_entity_geometry(&neutral, &EntityVisualData::default());
        let (v_up, _) = base_entity_geometry(
            &neutral,
            &EntityVisualData {
                upside_down: true,
                upside_down_height: 1.95,
                ..EntityVisualData::default()
            },
        );
        assert_eq!(v_norm.len(), v_up.len());
        for (n, u) in v_norm.iter().zip(v_up.iter()) {
            assert!(
                (u.position[1] - (1.95 + 0.1 - n.position[1])).abs() < 1e-4,
                "y normal {} → retourné {}",
                n.position[1],
                u.position[1]
            );
            assert!(
                (u.position[0] + n.position[0]).abs() < 1e-4,
                "x normal {} → retourné {}",
                n.position[0],
                u.position[0]
            );
        }
    }

    fn couche_test(texture: &str, atlas: bool, seed: u32) -> EntityLayer {
        EntityLayer {
            texture_path: texture.to_string(),
            tint: [1.0, 1.0, 1.0, 1.0],
            vertices: vec![
                EntityVertex {
                    position: [seed as f32, 0.0, 0.0],
                    uv: [0.0, 0.0],
                    tint: [1.0, 1.0, 1.0, 1.0],
                    light: [0.0, 0.0],
                },
                EntityVertex {
                    position: [seed as f32 + 1.0, 1.0, 0.0],
                    uv: [1.0, 1.0],
                    tint: [1.0, 1.0, 1.0, 1.0],
                    light: [0.0, 0.0],
                },
            ],
            indices: vec![0, 1, 0],
            item_atlas: atlas,
            emissive: false,
            energy_swirl: false,
            explosion: false,
            decal: false,
        }
    }

    /// Le regroupement par texture conserve l'ordre de première apparition et
    /// la concaténation exacte des sommets/indices de chaque lot, y compris
    /// quand deux clés de même chemin diffèrent par `item_atlas`.
    #[test]
    fn groupement_couches_entites_ordre_et_contenu() {
        let layers = vec![
            couche_test("a.png", false, 1),
            couche_test("b.png", false, 2),
            couche_test("a.png", false, 3),
            couche_test("a.png", true, 4),
            couche_test("b.png", false, 5),
        ];
        let (vertices, indices, batches) = batch_entity_layers(layers);
        let paths: Vec<(&str, bool, u32)> = batches
            .iter()
            .map(|b| (b.texture_path.as_str(), b.item_atlas, b.vertex_count))
            .collect();
        assert_eq!(
            paths,
            vec![("a.png", false, 4), ("b.png", false, 4), ("a.png", true, 2)]
        );
        assert_eq!(vertices.len(), 10);
        assert_eq!(indices.len(), 15);
        assert_eq!(batches.iter().map(|b| b.index_count).sum::<u32>(), 15);
    }

    /// **Mesure reproductible** (`#[ignore]`) : regroupement de 300 couches
    /// (12 textures distinctes, 100 itérations) : ancien `HashMap` SipHash
    /// avec clone de clé par couche contre regroupement linéaire actuel.
    /// `cargo test ... bench_groupement_couches_entites -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bench_groupement_couches_entites() {
        use std::collections::HashMap;
        use std::time::Instant;
        let names: Vec<String> = (0..12).map(|i| format!("minecraft/textures/entity/e{i}.png")).collect();
        let layers: Vec<EntityLayer> = (0..300u32)
            .map(|i| couche_test(&names[(i % 12) as usize], i % 7 == 0, i))
            .collect();
        let iterations = 100usize;
        let old = || {
            let mut order: Vec<(String, bool, bool)> = Vec::new();
            let mut grouped: HashMap<(String, bool, bool), Vec<EntityLayer>> = HashMap::new();
            for layer in layers.iter().cloned() {
                let key = (layer.texture_path.clone(), layer.item_atlas, layer.emissive);
                if !grouped.contains_key(&key) {
                    order.push(key.clone());
                }
                grouped.entry(key).or_default().push(layer);
            }
            let mut vertices: Vec<EntityVertex> = Vec::new();
            let mut indices: Vec<u32> = Vec::new();
            let mut batches: Vec<EntityTextureBatch> = Vec::with_capacity(order.len());
            for key in order {
                let Some(group) = grouped.remove(&key) else { continue };
                let first_vertex = vertices.len() as u32;
                let first_index = indices.len() as u32;
                for layer in group {
                    let base = vertices.len() as u32;
                    vertices.extend(layer.vertices);
                    indices.extend(layer.indices.into_iter().map(|i| i + base));
                }
                batches.push(EntityTextureBatch {
                    texture_path: key.0,
                    item_atlas: key.1,
                    emissive: key.2,
                    energy_swirl: false,
                    explosion: false,
                    decal: false,
                    first_vertex,
                    vertex_count: vertices.len() as u32 - first_vertex,
                    first_index,
                    index_count: indices.len() as u32 - first_index,
                });
            }
            (vertices, indices, batches)
        };
        let (ov, oi, ob) = old();
        let mut best_old = f64::MAX;
        let mut best_new = f64::MAX;
        for _ in 0..3 {
            let t = Instant::now();
            for _ in 0..iterations {
                let r = old();
                assert_eq!(r.0.len(), ov.len());
                std::hint::black_box(r);
            }
            best_old = best_old.min(t.elapsed().as_secs_f64() * 1000.0 / iterations as f64);
            let t = Instant::now();
            for _ in 0..iterations {
                let r = batch_entity_layers(layers.clone());
                assert_eq!(r.0.len(), ov.len());
                assert_eq!(r.1.len(), oi.len());
                assert_eq!(r.2.len(), ob.len());
                std::hint::black_box(r);
            }
            best_new = best_new.min(t.elapsed().as_secs_f64() * 1000.0 / iterations as f64);
        }
        eprintln!(
            "[bench groupement couches] 300 couches/12 textures : HashMap SipHash {best_old:.3} ms → linéaire {best_new:.3} ms (×{:.2})",
            best_old / best_new.max(1e-9)
        );
    }
    /// `EntityBatchScratch::build_glowing` : seules les entités lumineuses
    /// (`Glowing`) sont émises, avec la teinte forcée à la couleur d'équipe ;
    /// sans entité lumineuse le tampon reste vide.
    #[test]
    fn lots_silhouette_lumineuse_filtrent_et_teintent() {
        let cow = data(ModelKind::Cow);
        let pig = data(ModelKind::Pig);
        let mut cow_v = EntityVisualData::default();
        cow_v.glowing = Some([1.0, 0.2, 0.3]);
        let pig_v = EntityVisualData::default();

        let mut scratch = EntityBatchScratch::default();
        scratch.build_glowing(
            &[cow, pig],
            &[cow_v.clone(), pig_v.clone()],
        );
        assert!(!scratch.vertices.is_empty());
        assert!(!scratch.batches.is_empty());
        assert!(scratch
            .vertices
            .iter()
            .all(|v| v.tint == [1.0, 0.2, 0.3, 1.0]));
        let reference: usize = entity_layers_ext(&cow, &cow_v)
            .iter()
            .map(|layer| layer.vertices.len())
            .sum();
        assert_eq!(scratch.vertices.len(), reference, "seule la vache lumineuse");

        // Deux couleurs distinctes dans le même tampon.
        let mut pig_glow = pig_v.clone();
        pig_glow.glowing = Some([0.0, 1.0, 0.0]);
        scratch.build_glowing(&[cow, pig], &[cow_v.clone(), pig_glow]);
        assert!(scratch
            .vertices
            .iter()
            .any(|v| v.tint == [1.0, 0.2, 0.3, 1.0]));
        assert!(scratch
            .vertices
            .iter()
            .any(|v| v.tint == [0.0, 1.0, 0.0, 1.0]));

        // Aucune entité lumineuse : lots vides.
        let mut cow_v_none = cow_v;
        cow_v_none.glowing = None;
        scratch.build_glowing(&[cow, pig], &[cow_v_none, pig_v]);
        assert!(scratch.vertices.is_empty());
        assert!(scratch.indices.is_empty());
        assert!(scratch.batches.is_empty());
    }

    /// `WardenRenderer` : cinq couches émissives (`WardenEmissiveLayer`) après
    /// le modèle de base, parties sélectionnées et alpha Vanilla exacts
    /// (`max(0, cos(age × 0,045 [+ π]) × 0,25)`, tentacules, cœur).
    #[test]
    fn couches_emissives_warden_textures_alpha_et_parties() {
        let warden = data(ModelKind::Warden);
        let mut visuals = EntityVisualData::default();
        visuals.animation.age_in_ticks = 0.0;
        visuals.animation.warden_tendril_animation = 0.4;
        visuals.animation.warden_heart_animation = 0.2;
        let layers = entity_layers_ext(&warden, &visuals);
        assert_eq!(layers.len(), 6, "base + 5 couches émissives");
        assert!(!layers[0].emissive);
        assert_eq!(layers[0].vertices.len(), 10 * 24, "10 cubes Warden");
        let expected = [
            (
                "minecraft/textures/entity/warden/warden_bioluminescent_layer.png",
                1.0f32,
                5 * 24,
            ),
            (
                "minecraft/textures/entity/warden/warden_pulsating_spots_1.png",
                0.25,
                6 * 24,
            ),
            (
                "minecraft/textures/entity/warden/warden_pulsating_spots_2.png",
                0.0,
                6 * 24,
            ),
            (
                "minecraft/textures/entity/warden/warden.png",
                0.4,
                2 * 24,
            ),
            (
                "minecraft/textures/entity/warden/warden_heart.png",
                0.2,
                1 * 24,
            ),
        ];
        for (index, (path, alpha, vertices)) in expected.iter().enumerate() {
            let layer = &layers[index + 1];
            assert!(layer.emissive, "couche {index} émissive");
            assert_eq!(layer.texture_path, *path);
            assert_eq!(layer.tint, [1.0, 1.0, 1.0, *alpha]);
            assert_eq!(layer.vertices.len(), *vertices, "parties de {path}");
            assert_eq!(layer.indices.len(), *vertices / 4 * 6);
        }
        // Phase inversée un quart de période plus tard : les deux pulsations
        // échangent leur intensité.
        visuals.animation.age_in_ticks = std::f32::consts::PI / 0.045;
        let swapped = entity_layers_ext(&warden, &visuals);
        assert!((swapped[2].tint[3] - 0.0).abs() < 1e-5);
        assert!((swapped[3].tint[3] - 0.25).abs() < 1e-5);

        // Le groupement sépare la base `warden.png` opaque des tentacules
        // émissifs qui réutilisent la même texture.
        let (_, _, batches) = entity_layer_batches(&[warden], &[visuals]);
        let warden_batches: Vec<_> = batches
            .iter()
            .filter(|b| b.texture_path == "minecraft/textures/entity/warden/warden.png")
            .collect();
        assert_eq!(warden_batches.len(), 2);
        assert!(warden_batches.iter().any(|b| !b.emissive));
        assert!(warden_batches.iter().any(|b| b.emissive));
    }

    /// `build_indices` limité à un sous-ensemble produit exactement les mêmes
    /// lots que `build` sur les entités filtrées (culling par indices sans
    /// recopier les gros `EntityVisualData`).
    #[test]
    fn build_indices_equivaut_a_build_sur_le_sous_ensemble() {
        let kinds = [ModelKind::Zombie, ModelKind::Cow, ModelKind::Villager];
        let mut entities = Vec::new();
        let mut visuals = Vec::new();
        for (i, kind) in kinds.iter().enumerate() {
            let mut d = data(*kind);
            d.position = [i as f32 * 2.0, 64.0, -(i as f32)];
            let mut v = EntityVisualData::default();
            v.animation.age_in_ticks = i as f32 * 3.0;
            v.light = Some(((i as u8) + 1) * 16 + 7);
            entities.push(d);
            visuals.push(v);
        }
        let selected = [2usize, 0usize];
        let mut indexed = EntityBatchScratch::default();
        indexed.build_indices(&entities, &visuals, &selected);
        let picked_e = vec![entities[2].clone(), entities[0].clone()];
        let picked_v = vec![visuals[2].clone(), visuals[0].clone()];
        let mut direct = EntityBatchScratch::default();
        direct.build(&picked_e, &picked_v);
        assert_eq!(indexed.vertices, direct.vertices);
        assert_eq!(indexed.indices, direct.indices);
        assert_eq!(indexed.batches.len(), direct.batches.len());
        for (a, b) in indexed.batches.iter().zip(direct.batches.iter()) {
            assert_eq!(a.texture_path, b.texture_path);
            assert_eq!(a.first_vertex, b.first_vertex);
            assert_eq!(a.vertex_count, b.vertex_count);
            assert_eq!(a.first_index, b.first_index);
            assert_eq!(a.index_count, b.index_count);
        }
    }

}
