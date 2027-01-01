// render/entity/models/mod.rs - Un fichier par classe de modèle Vanilla.
//
// **Registre complet 1.20.1** : chaque `ModelKind` (une texture Vanilla) est
// rattaché à une **famille** — un module `models/<snake_case>.rs` par classe
// Java (`// MCP: XxxModel.java`) ; les kinds qui partagent la même classe sont
// dédupliqués (`Zombie`/`Husk` → `zombie.rs`, `Piglin`/`PiglinBrute`/
// `ZombifiedPiglin` → `piglin.rs`, `Illusioner`/`Evoker`/`Vindicator`/
// `Pillager` → `illager.rs`, …). Chaque famille expose :
//   - `build() -> ModelPart` : géométrie (provisoirement le builder porté le
//     plus proche, commentaire `// MCP: …` conservé) ;
//   - `tex_size() -> [u32; 2]` : taille canonique du `LayerDefinition.create`
//     de la classe ;
//   - `part_rotation()` : rotation d'une partie (`setupAnim`, sans mutation) ;
//   - `animate(model, p)` : `setupAnim` appliqué à un modèle cloné.
//
// `build(kind)` dispatche **par famille** : les vagues suivantes remplissent un
// fichier par famille sans toucher ce module. `tex_size(kind)`/`texture_path`
// restent la vérité UV (maximum entre le PNG réel et la taille canonique,
// cf. `texture.rs`) ; `builder()`/`BuilderKind` restent exposés pour
// `ModelKind::builder` mais ne sont plus la voie principale.

pub mod allay;
pub mod animation_defs;
pub mod axolotl;
pub mod bat;
pub mod bee;
pub mod blaze;
pub mod boat;
pub mod camel;
pub mod cape;
pub mod cat;
pub mod chested_horse;
pub mod chicken;
pub mod cod;
pub mod cow;
pub mod creeper;
pub mod dolphin;
pub mod drowned;
pub mod elytra;
pub mod ender_dragon;
pub mod enderman;
pub mod endermite;
pub mod fox;
pub mod frog;
pub mod ghast;
pub mod goat;
pub mod guardian;
pub mod hoglin;
pub mod horse;
pub mod humanoid;
pub mod illager;
pub mod iron_golem;
pub mod lava_slime;
pub mod llama;
pub mod minecart;
pub mod ocelot;
pub mod panda;
pub mod parrot;
pub mod phantom;
pub mod pig;
pub mod piglin;
pub mod polar_bear;
pub mod pufferfish_big;
pub mod pufferfish_mid;
pub mod pufferfish_small;
pub mod quadruped;
pub mod rabbit;
pub mod ravager;
pub mod salmon;
pub mod sheep;
pub mod shield;
pub mod shulker;
pub mod silverfish;
pub mod skeleton;
pub mod slime;
pub mod sniffer;
pub mod snow_golem;
pub mod spider;
pub mod squid;
pub mod strider;
pub mod tadpole;
pub mod tropical_fish_a;
pub mod turtle;
pub mod vex;
pub mod villager;
pub mod warden;
pub mod witch;
pub mod wither_boss;
pub mod wolf;
pub mod zombie;
pub mod zombie_villager;

use super::model::ModelPart;
use super::EntityRenderData;
use super::ModelKind;
use std::f32::consts::PI;
use std::sync::OnceLock;

/// Écrêtage du lacet de tête (degrés) appliqué au modèle.

/// Amplitude Vanilla des jambes : `1.4F * limbSwingAmount`.
pub const LEG_SWING: f32 = 1.4;
/// Amplitude Vanilla des bras humanoïdes : `2.0F * 0.5F * limbSwingAmount`.
pub const ARM_SWING: f32 = 1.0;
/// Léger pincement des jambes humanoïdes Vanilla (`HumanoidModel` :
/// `rightLeg.yRot/zRot = 0.005F`, `leftLeg = -0.005F`). Les rotations animées
/// sont exprimées en **radians** (comme `setupAnim` Java) : l'ancien
/// `0.005.to_degrees() ≈ 0.286` passé tel quel faisait 16° d'écartement.
pub const LEG_YAW_RAD: f32 = 0.005;
/// Bras tendus du zombie : `-π / 2.25` (non agressif).
pub const ZOMBIE_ARM_X: f32 = -PI / 2.25;

/// `LivingEntityRenderer` passe `yHeadRot − yBodyRot` tel quel aux
/// `setupAnim` : aucun écrêtage générique (seuls les modèles qui le font
/// explicitement, comme `HorseModel`, appliquent leur propre limite).
pub fn clamp_head_yaw(yaw: f32) -> f32 {
    yaw
}

/// Oscillation de marche Vanilla : `cos(phase) * amplitude * amount`.
pub fn swing(phase: f32, amount: f32, amplitude: f32) -> f32 {
    phase.cos() * amplitude * amount
}

/// Paramètres d'un `setupAnim` : sous-ensemble d'`EntityRenderData` utilisé par
/// les familles (`limb_swing` est la phase 0..1 d'un cycle complet).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnimParams {
    /// Phase de marche 0..1 (un cycle complet = deux pas).
    pub limb_swing: f32,
    /// Amplitude de marche 0..1.
    pub limb_swing_amount: f32,
    /// Lacet de tête en degrés, relatif au corps.
    pub head_yaw: f32,
    /// Tangage de la tête en degrés.
    pub head_pitch: f32,
}

impl From<&EntityRenderData> for AnimParams {
    fn from(data: &EntityRenderData) -> Self {
        Self {
            limb_swing: data.limb_swing,
            limb_swing_amount: data.limb_swing_amount,
            head_yaw: data.head_yaw,
            head_pitch: data.head_pitch,
        }
    }
}

/// `limbSwing` Vanilla brut (`WalkAnimationState.position(partialTick)` non
/// modulo) porté par `EntityAnimationState::limb_swing_raw` ; repli sur la
/// phase 0..1 (`limb_swing · 2π / 0.6662`, modulo un cycle) pour les appels
/// historiques sans état (`part_rotation`, tests).
pub fn raw_limb_swing(p: &AnimParams, raw: f32) -> f32 {
    if raw == 0.0 && p.limb_swing != 0.0 {
        p.limb_swing * std::f32::consts::TAU / 0.6662
    } else {
        raw
    }
}

/// `AxolotlModel.saveAnimationValues` pour une frame de rendu : calcule les
/// rotations à mémoriser côté entité (`LerpingModel.getModelRotationValues`)
/// depuis les données de rendu et l'état d'animation courant (qui porte la
/// mémoire de la frame précédente). `None` pour un autre modèle.
pub fn axolotl_save_rotation_values(
    data: &EntityRenderData,
    state: &super::EntityAnimationState,
) -> Option<super::AxolotlRotationValues> {
    if data.model != ModelKind::Axolotl {
        return None;
    }
    let p = AnimParams::from(data);
    Some(axolotl::save_rotation_values(&p, state))
}

/// Applique `pose` aux rotations de toutes les parties d'un modèle cloné,
/// exactement comme `ModelPart::render_posed` (racine nommée `""`).
pub fn apply_pose(model: &mut ModelPart, pose: &dyn Fn(&str, [f32; 3]) -> [f32; 3]) {
    apply_pose_named(model, "", pose);
}

fn apply_pose_named(model: &mut ModelPart, name: &str, pose: &dyn Fn(&str, [f32; 3]) -> [f32; 3]) {
    // `ModelPart.rotation` reste en degrés (builder) ; `pose` travaille en
    // radians, comme `HumanoidModel.setupAnim`.
    let radians = model.rotation.map(f32::to_radians);
    model.rotation = pose(name, radians).map(f32::to_degrees);
    for (child_name, child) in &mut model.children {
        apply_pose_named(child, child_name, pose);
    }
}

/// Builder géométrique porté (réutilisé par les familles en attendant leurs
/// silhouettes exactes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuilderKind {
    Zombie,
    Skeleton,
    Creeper,
    Cow,
    Pig,
    Sheep,
}

/// Builder provisoire d'une famille — commentaire `// MCP: …` à côté de chaque
/// mappage (classe Java réelle). Conservé pour `ModelKind::builder` ; la voie
/// principale est `family()`/`build()`.
pub fn builder(kind: ModelKind) -> BuilderKind {
    match kind {
        // MCP: ZombieModel.java — famille zombie
        ModelKind::Zombie => BuilderKind::Zombie,
        ModelKind::Husk => BuilderKind::Zombie,
        // MCP: SkeletonModel.java — famille skeleton
        ModelKind::Skeleton => BuilderKind::Skeleton,
        ModelKind::Stray => BuilderKind::Skeleton,
        ModelKind::WitherSkeleton => BuilderKind::Skeleton,
        // MCP: CreeperModel.java — famille creeper
        ModelKind::Creeper => BuilderKind::Creeper,
        // MCP: CowModel.java — famille cow
        ModelKind::Cow => BuilderKind::Cow,
        ModelKind::Mooshroom => BuilderKind::Cow,
        // MCP: PigModel.java — famille pig
        ModelKind::Pig => BuilderKind::Pig,
        // MCP: SheepModel.java — famille sheep
        ModelKind::Sheep => BuilderKind::Sheep,
        // MCP: SpiderModel.java — famille spider
        ModelKind::Spider => BuilderKind::Creeper,
        ModelKind::CaveSpider => BuilderKind::Creeper,
        // MCP: EndermanModel.java — famille enderman
        ModelKind::Enderman => BuilderKind::Skeleton,
        // MCP: ChickenModel.java — famille chicken
        ModelKind::Chicken => BuilderKind::Pig,
        // MCP: RabbitModel.java — famille rabbit
        ModelKind::Rabbit => BuilderKind::Pig,
        // MCP: WolfModel.java — famille wolf
        ModelKind::Wolf => BuilderKind::Sheep,
        // MCP: FoxModel.java — famille fox
        ModelKind::Fox => BuilderKind::Sheep,
        // MCP: CatModel.java — famille cat
        ModelKind::Cat => BuilderKind::Sheep,
        // MCP: OcelotModel.java — famille ocelot
        ModelKind::Ocelot => BuilderKind::Sheep,
        // MCP: VillagerModel.java — famille villager
        ModelKind::Villager => BuilderKind::Skeleton,
        ModelKind::WanderingTrader => BuilderKind::Skeleton,
        // MCP: IronGolemModel.java — famille iron_golem
        ModelKind::IronGolem => BuilderKind::Skeleton,
        // MCP: SnowGolemModel.java — famille snow_golem
        ModelKind::SnowGolem => BuilderKind::Skeleton,
        // MCP: SlimeModel.java — famille slime
        ModelKind::Slime => BuilderKind::Creeper,
        // MCP: LavaSlimeModel.java — famille lava_slime
        ModelKind::MagmaCube => BuilderKind::Creeper,
        // MCP: BatModel.java — famille bat
        ModelKind::Bat => BuilderKind::Creeper,
        // MCP: SquidModel.java — famille squid
        ModelKind::Squid => BuilderKind::Creeper,
        ModelKind::GlowSquid => BuilderKind::Creeper,
        // MCP: CodModel.java — famille cod
        ModelKind::Cod => BuilderKind::Pig,
        // MCP: SalmonModel.java — famille salmon
        ModelKind::Salmon => BuilderKind::Pig,
        // MCP: PufferfishBigModel.java — famille pufferfish_big
        ModelKind::Pufferfish => BuilderKind::Pig,
        // MCP: TropicalFishModelA.java — famille tropical_fish_a
        ModelKind::TropicalFish => BuilderKind::Pig,
        // MCP: HorseModel.java — famille horse
        ModelKind::Horse => BuilderKind::Cow,
        ModelKind::SkeletonHorse => BuilderKind::Cow,
        ModelKind::ZombieHorse => BuilderKind::Cow,
        // MCP: ChestedHorseModel.java — famille chested_horse
        ModelKind::Donkey => BuilderKind::Cow,
        ModelKind::Mule => BuilderKind::Cow,
        // MCP: LlamaModel.java — famille llama
        ModelKind::Llama => BuilderKind::Cow,
        // MCP: GhastModel.java — famille ghast
        ModelKind::Ghast => BuilderKind::Creeper,
        // MCP: BlazeModel.java — famille blaze
        ModelKind::Blaze => BuilderKind::Creeper,
        // MCP: PhantomModel.java — famille phantom
        ModelKind::Phantom => BuilderKind::Creeper,
        // MCP: GuardianModel.java — famille guardian
        ModelKind::Guardian => BuilderKind::Creeper,
        ModelKind::ElderGuardian => BuilderKind::Creeper,
        // MCP: HoglinModel.java — famille hoglin
        ModelKind::Hoglin => BuilderKind::Cow,
        ModelKind::Zoglin => BuilderKind::Cow,
        // MCP: PiglinModel.java — famille piglin
        ModelKind::Piglin => BuilderKind::Skeleton,
        ModelKind::PiglinBrute => BuilderKind::Skeleton,
        ModelKind::ZombifiedPiglin => BuilderKind::Skeleton,
        // MCP: StriderModel.java — famille strider
        ModelKind::Strider => BuilderKind::Cow,
        // MCP: TadpoleModel.java — famille tadpole
        ModelKind::Tadpole => BuilderKind::Pig,
        // MCP: AllayModel.java — famille allay
        ModelKind::Allay => BuilderKind::Skeleton,
        // MCP: BeeModel.java — famille bee
        ModelKind::Bee => BuilderKind::Creeper,
        // MCP: AxolotlModel.java — famille axolotl
        ModelKind::Axolotl => BuilderKind::Sheep,
        // MCP: GoatModel.java — famille goat
        ModelKind::Goat => BuilderKind::Cow,
        // MCP: PandaModel.java — famille panda
        ModelKind::Panda => BuilderKind::Sheep,
        // MCP: ParrotModel.java — famille parrot
        ModelKind::Parrot => BuilderKind::Pig,
        // MCP: PolarBearModel.java — famille polar_bear
        ModelKind::PolarBear => BuilderKind::Cow,
        // MCP: DolphinModel.java — famille dolphin
        ModelKind::Dolphin => BuilderKind::Pig,
        // MCP: TurtleModel.java — famille turtle
        ModelKind::Turtle => BuilderKind::Cow,
        // MCP: FrogModel.java — famille frog
        ModelKind::Frog => BuilderKind::Creeper,
        // MCP: WardenModel.java — famille warden
        ModelKind::Warden => BuilderKind::Skeleton,
        // MCP: EnderDragonRenderer.DragonModel — famille ender_dragon
        ModelKind::EnderDragon => BuilderKind::Creeper,
        // MCP: WitherBossModel.java — famille wither_boss
        ModelKind::Wither => BuilderKind::Skeleton,
        // MCP: SilverfishModel.java — famille silverfish
        ModelKind::Silverfish => BuilderKind::Creeper,
        // MCP: EndermiteModel.java — famille endermite
        ModelKind::Endermite => BuilderKind::Creeper,
        // MCP: VexModel.java — famille vex
        ModelKind::Vex => BuilderKind::Skeleton,
        // MCP: IllagerModel.java — famille illager
        ModelKind::Illusioner => BuilderKind::Skeleton,
        ModelKind::Evoker => BuilderKind::Skeleton,
        ModelKind::Vindicator => BuilderKind::Skeleton,
        ModelKind::Pillager => BuilderKind::Skeleton,
        // MCP: RavagerModel.java — famille ravager
        ModelKind::Ravager => BuilderKind::Cow,
        // MCP: WitchModel.java — famille witch
        ModelKind::Witch => BuilderKind::Skeleton,
        // MCP: ShulkerModel.java — famille shulker
        ModelKind::Shulker => BuilderKind::Creeper,
        // MCP: DrownedModel.java — famille drowned
        ModelKind::Drowned => BuilderKind::Zombie,
        // MCP: ZombieVillagerModel.java — famille zombie_villager
        ModelKind::ZombieVillager => BuilderKind::Zombie,
        // MCP: CamelModel.java — famille camel
        ModelKind::Camel => BuilderKind::Cow,
        // MCP: SnifferModel.java — famille sniffer
        ModelKind::Sniffer => BuilderKind::Cow,
    }
}

/// Construit le modèle d'une famille (`fn build() -> ModelPart` de chaque
/// module `models/<famille>.rs`) : dispatch **par famille**.
pub fn build(kind: ModelKind) -> ModelPart {
    match kind {
        ModelKind::Zombie | ModelKind::Husk => zombie::build(),
        ModelKind::Skeleton | ModelKind::Stray | ModelKind::WitherSkeleton => skeleton::build(),
        ModelKind::Creeper => creeper::build(),
        ModelKind::Cow | ModelKind::Mooshroom => cow::build(),
        ModelKind::Pig => pig::build(),
        ModelKind::Sheep => sheep::build(),
        ModelKind::Spider | ModelKind::CaveSpider => spider::build(),
        ModelKind::Enderman => enderman::build(),
        ModelKind::Chicken => chicken::build(),
        ModelKind::Rabbit => rabbit::build(),
        ModelKind::Wolf => wolf::build(),
        ModelKind::Fox => fox::build(),
        ModelKind::Cat => cat::build(),
        ModelKind::Ocelot => ocelot::build(),
        ModelKind::Villager | ModelKind::WanderingTrader => villager::build(),
        ModelKind::IronGolem => iron_golem::build(),
        ModelKind::SnowGolem => snow_golem::build(),
        ModelKind::Slime => slime::build(),
        ModelKind::MagmaCube => lava_slime::build(),
        ModelKind::Bat => bat::build(),
        ModelKind::Squid | ModelKind::GlowSquid => squid::build(),
        ModelKind::Cod => cod::build(),
        ModelKind::Salmon => salmon::build(),
        ModelKind::Pufferfish => pufferfish_big::build(),
        ModelKind::TropicalFish => tropical_fish_a::build(),
        ModelKind::Horse | ModelKind::SkeletonHorse | ModelKind::ZombieHorse => horse::build(),
        ModelKind::Donkey | ModelKind::Mule => chested_horse::build(),
        ModelKind::Llama => llama::build(),
        ModelKind::Ghast => ghast::build(),
        ModelKind::Blaze => blaze::build(),
        ModelKind::Phantom => phantom::build(),
        ModelKind::Guardian | ModelKind::ElderGuardian => guardian::build(),
        ModelKind::Hoglin | ModelKind::Zoglin => hoglin::build(),
        ModelKind::Piglin | ModelKind::PiglinBrute | ModelKind::ZombifiedPiglin => piglin::build(),
        ModelKind::Strider => strider::build(),
        ModelKind::Tadpole => tadpole::build(),
        ModelKind::Allay => allay::build(),
        ModelKind::Bee => bee::build(),
        ModelKind::Axolotl => axolotl::build(),
        ModelKind::Goat => goat::build(),
        ModelKind::Panda => panda::build(),
        ModelKind::Parrot => parrot::build(),
        ModelKind::PolarBear => polar_bear::build(),
        ModelKind::Dolphin => dolphin::build(),
        ModelKind::Turtle => turtle::build(),
        ModelKind::Frog => frog::build(),
        ModelKind::Warden => warden::build(),
        ModelKind::EnderDragon => ender_dragon::build(),
        ModelKind::Wither => wither_boss::build(),
        ModelKind::Silverfish => silverfish::build(),
        ModelKind::Endermite => endermite::build(),
        ModelKind::Vex => vex::build(),
        ModelKind::Illusioner | ModelKind::Evoker | ModelKind::Vindicator | ModelKind::Pillager => {
            illager::build()
        }
        ModelKind::Ravager => ravager::build(),
        ModelKind::Witch => witch::build(),
        ModelKind::Shulker => shulker::build(),
        ModelKind::Drowned => drowned::build(),
        ModelKind::ZombieVillager => zombie_villager::build(),
        ModelKind::Camel => camel::build(),
        ModelKind::Sniffer => sniffer::build(),
    }
}

/// Famille d'un `ModelKind` : module source `models/<name>.rs` et taille
/// canonique de la classe Java (`LayerDefinition.create`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Family {
    /// Nom du module `models/<name>.rs`.
    pub name: &'static str,
    /// Taille canonique du `LayerDefinition.create` de la classe.
    pub tex_size: [u32; 2],
}

/// Table `ModelKind` → famille (module + taille canonique).
pub fn family(kind: ModelKind) -> Family {
    let (name, tex_size) = match kind {
        ModelKind::Zombie | ModelKind::Husk => ("zombie", zombie::tex_size()),
        ModelKind::Skeleton | ModelKind::Stray | ModelKind::WitherSkeleton => {
            ("skeleton", skeleton::tex_size())
        }
        ModelKind::Creeper => ("creeper", creeper::tex_size()),
        ModelKind::Cow | ModelKind::Mooshroom => ("cow", cow::tex_size()),
        ModelKind::Pig => ("pig", pig::tex_size()),
        ModelKind::Sheep => ("sheep", sheep::tex_size()),
        ModelKind::Spider | ModelKind::CaveSpider => ("spider", spider::tex_size()),
        ModelKind::Enderman => ("enderman", enderman::tex_size()),
        ModelKind::Chicken => ("chicken", chicken::tex_size()),
        ModelKind::Rabbit => ("rabbit", rabbit::tex_size()),
        ModelKind::Wolf => ("wolf", wolf::tex_size()),
        ModelKind::Fox => ("fox", fox::tex_size()),
        ModelKind::Cat => ("cat", cat::tex_size()),
        ModelKind::Ocelot => ("ocelot", ocelot::tex_size()),
        ModelKind::Villager | ModelKind::WanderingTrader => ("villager", villager::tex_size()),
        ModelKind::IronGolem => ("iron_golem", iron_golem::tex_size()),
        ModelKind::SnowGolem => ("snow_golem", snow_golem::tex_size()),
        ModelKind::Slime => ("slime", slime::tex_size()),
        ModelKind::MagmaCube => ("lava_slime", lava_slime::tex_size()),
        ModelKind::Bat => ("bat", bat::tex_size()),
        ModelKind::Squid | ModelKind::GlowSquid => ("squid", squid::tex_size()),
        ModelKind::Cod => ("cod", cod::tex_size()),
        ModelKind::Salmon => ("salmon", salmon::tex_size()),
        ModelKind::Pufferfish => ("pufferfish_big", pufferfish_big::tex_size()),
        ModelKind::TropicalFish => ("tropical_fish_a", tropical_fish_a::tex_size()),
        ModelKind::Horse | ModelKind::SkeletonHorse | ModelKind::ZombieHorse => {
            ("horse", horse::tex_size())
        }
        ModelKind::Donkey | ModelKind::Mule => ("chested_horse", chested_horse::tex_size()),
        ModelKind::Llama => ("llama", llama::tex_size()),
        ModelKind::Ghast => ("ghast", ghast::tex_size()),
        ModelKind::Blaze => ("blaze", blaze::tex_size()),
        ModelKind::Phantom => ("phantom", phantom::tex_size()),
        ModelKind::Guardian | ModelKind::ElderGuardian => ("guardian", guardian::tex_size()),
        ModelKind::Hoglin | ModelKind::Zoglin => ("hoglin", hoglin::tex_size()),
        ModelKind::Piglin | ModelKind::PiglinBrute | ModelKind::ZombifiedPiglin => {
            ("piglin", piglin::tex_size())
        }
        ModelKind::Strider => ("strider", strider::tex_size()),
        ModelKind::Tadpole => ("tadpole", tadpole::tex_size()),
        ModelKind::Allay => ("allay", allay::tex_size()),
        ModelKind::Bee => ("bee", bee::tex_size()),
        ModelKind::Axolotl => ("axolotl", axolotl::tex_size()),
        ModelKind::Goat => ("goat", goat::tex_size()),
        ModelKind::Panda => ("panda", panda::tex_size()),
        ModelKind::Parrot => ("parrot", parrot::tex_size()),
        ModelKind::PolarBear => ("polar_bear", polar_bear::tex_size()),
        ModelKind::Dolphin => ("dolphin", dolphin::tex_size()),
        ModelKind::Turtle => ("turtle", turtle::tex_size()),
        ModelKind::Frog => ("frog", frog::tex_size()),
        ModelKind::Warden => ("warden", warden::tex_size()),
        ModelKind::EnderDragon => ("ender_dragon", ender_dragon::tex_size()),
        ModelKind::Wither => ("wither_boss", wither_boss::tex_size()),
        ModelKind::Silverfish => ("silverfish", silverfish::tex_size()),
        ModelKind::Endermite => ("endermite", endermite::tex_size()),
        ModelKind::Vex => ("vex", vex::tex_size()),
        ModelKind::Illusioner | ModelKind::Evoker | ModelKind::Vindicator | ModelKind::Pillager => {
            ("illager", illager::tex_size())
        }
        ModelKind::Ravager => ("ravager", ravager::tex_size()),
        ModelKind::Witch => ("witch", witch::tex_size()),
        ModelKind::Shulker => ("shulker", shulker::tex_size()),
        ModelKind::Drowned => ("drowned", drowned::tex_size()),
        ModelKind::ZombieVillager => ("zombie_villager", zombie_villager::tex_size()),
        ModelKind::Camel => ("camel", camel::tex_size()),
        ModelKind::Sniffer => ("sniffer", sniffer::tex_size()),
    };
    Family { name, tex_size }
}

/// Modèle partagé d'une famille, construit une seule fois.
///
/// Les animations ne modifient jamais le modèle : `animate::pose` fournit les
/// rotations au rendu (`ModelPart::render_posed`), donc partager la même
/// instance entre toutes les entités est sûr et sans allocation.
pub fn template(kind: ModelKind) -> &'static ModelPart {
    static TEMPLATES: OnceLock<[ModelPart; ModelKind::COUNT]> = OnceLock::new();
    &TEMPLATES.get_or_init(|| ModelKind::ALL.map(build))[kind.index()]
}

/// Modèle du poisson-globe moyen (`PufferfishMidModel`, `PUFFERFISH_MEDIUM`) :
/// état `puff_state == 1`.
pub fn pufferfish_mid_template() -> &'static ModelPart {
    static MID: OnceLock<ModelPart> = OnceLock::new();
    MID.get_or_init(pufferfish_mid::build)
}

/// Modèle du poisson-globe petit (`PufferfishSmallModel`, `PUFFERFISH_SMALL`) :
/// état `puff_state == 0`.
pub fn pufferfish_small_template() -> &'static ModelPart {
    static SMALL: OnceLock<ModelPart> = OnceLock::new();
    SMALL.get_or_init(pufferfish_small::build)
}

/// Modèle partagé de la couche de laine du mouton
/// (`SheepFurModel.createFurLayer`, `ModelLayers.SHEEP_FUR`).
///
/// Vanilla rend cette couche **par-dessus** `SheepModel` avec sa propre
/// géométrie gonflée ; `render::entity::entity_layers_ext` l'ajoute quand le
/// mouton n'est pas tondu (`EntityVariant::Sheep { sheared: false, .. }`).
pub fn sheep_fur_template() -> &'static ModelPart {
    static FUR: OnceLock<ModelPart> = OnceLock::new();
    FUR.get_or_init(sheep::build_fur)
}

/// Modèle de la couche externe du noyé (`DrownedOuterLayer`,
/// `LayerDefinitions.DROWNED_OUTER_LAYER` : `DrownedModel.createBodyLayer(new
/// CubeDeformation(0.25F))`, texture `drowned_outer_layer.png` 64×64).
pub fn drowned_outer_template() -> &'static ModelPart {
    static OUTER: OnceLock<ModelPart> = OnceLock::new();
    OUTER.get_or_init(drowned::build_outer)
}

/// Taille de texture de la couche de laine (`LayerDefinitions.SHEEP_FUR`).
pub fn sheep_fur_tex_size() -> [u32; 2] {
    sheep::fur_tex_size()
}

/// Modèle de la couche d'habits du stray (`StrayClothingLayer`,
/// `LayerDefinitions.STRAY_OUTER_LAYER` : `HumanoidModel.createMesh(new
/// CubeDeformation(0.25F), 0.0F)`, texture `stray_overlay.png` 64×32).
pub fn stray_outer_template() -> &'static ModelPart {
    static OUTER: OnceLock<ModelPart> = OnceLock::new();
    OUTER.get_or_init(|| humanoid::create_mesh(0.25, 0.0))
}

/// Taille de texture de la couche d'habits du stray (`LayerDefinitions`
/// `LayerDefinition.create(..., 64, 32)`).
pub fn stray_outer_tex_size() -> [u32; 2] {
    [64, 32]
}

/// Modèle de la couche armure de cheval
/// (`LayerDefinitions.HORSE_ARMOR` : `HorseModel.createBodyMesh(0.1)`).
pub fn horse_armor_template() -> &'static ModelPart {
    static ARMOR: OnceLock<ModelPart> = OnceLock::new();
    ARMOR.get_or_init(horse::build_armor)
}

/// Taille de texture de l'armure de cheval (`HORSE_ARMOR`, PNG 64x64).
pub fn horse_armor_tex_size() -> [u32; 2] {
    horse::tex_size()
}

/// Modèle du décor de lama (`LayerDefinitions.LLAMA_DECOR` :
/// `LlamaModel.createBodyLayer(0.5)`).
pub fn llama_decor_template() -> &'static ModelPart {
    static DECOR: OnceLock<ModelPart> = OnceLock::new();
    DECOR.get_or_init(llama::build_decor)
}

/// Taille de texture du décor de lama (`LLAMA_DECOR`, PNG 128x64).
pub fn llama_decor_tex_size() -> [u32; 2] {
    llama::tex_size()
}

/// Modèle de la couche d'armure du Wither (`WitherArmorLayer` /
/// `LayerDefinitions.WITHER_ARMOR` : `WitherBossModel.createBodyLayer(
/// CubeDeformation(0.5F))`, même chose que
/// `LayerDefinitions.INNER_ARMOR_DEFORMATION`).
pub fn wither_armor_template() -> &'static ModelPart {
    static ARMOR: OnceLock<ModelPart> = OnceLock::new();
    ARMOR.get_or_init(|| wither_boss::build_deformed(0.5))
}

/// Taille de texture de l'armure du Wither (`WITHER_ARMOR`, PNG 64x64).
pub fn wither_armor_tex_size() -> [u32; 2] {
    wither_boss::tex_size()
}

/// Taille de texture utilisée pour les UV (`LayerDefinition.create(mesh, w, h)`) :
/// maximum entre le PNG réel et la taille canonique du builder réutilisé.
pub fn tex_size(kind: ModelKind) -> [u32; 2] {
    match kind {
        ModelKind::Zombie => [64, 64],
        ModelKind::Skeleton => [64, 32],
        ModelKind::Creeper => [64, 32],
        ModelKind::Cow => [64, 32],
        ModelKind::Pig => [64, 32],
        ModelKind::Sheep => [64, 32],
        ModelKind::Spider => [64, 32],
        ModelKind::CaveSpider => [64, 32],
        ModelKind::Enderman => [64, 32],
        ModelKind::Chicken => [64, 32],
        ModelKind::Rabbit => [64, 32],
        ModelKind::Wolf => [64, 32],
        ModelKind::Fox => [48, 32],
        ModelKind::Cat => [64, 32],
        ModelKind::Ocelot => [64, 32],
        ModelKind::Villager => [64, 64],
        ModelKind::WanderingTrader => [64, 64],
        ModelKind::IronGolem => [128, 128],
        ModelKind::SnowGolem => [64, 64],
        ModelKind::Slime => [64, 32],
        ModelKind::MagmaCube => [64, 32],
        ModelKind::Bat => [64, 64],
        ModelKind::Squid => [64, 32],
        ModelKind::GlowSquid => [64, 32],
        ModelKind::Cod => [32, 32],
        ModelKind::Salmon => [32, 32],
        ModelKind::Pufferfish => [32, 32],
        ModelKind::TropicalFish => [32, 32],
        ModelKind::Horse => [64, 64],
        ModelKind::Donkey => [64, 64],
        ModelKind::Mule => [64, 64],
        ModelKind::SkeletonHorse => [64, 64],
        ModelKind::ZombieHorse => [64, 64],
        ModelKind::Llama => [128, 64],
        ModelKind::Ghast => [64, 32],
        ModelKind::Blaze => [64, 32],
        ModelKind::Phantom => [64, 64],
        ModelKind::Guardian => [64, 64],
        ModelKind::ElderGuardian => [64, 64],
        ModelKind::Hoglin => [128, 64],
        ModelKind::Zoglin => [128, 64],
        ModelKind::Piglin => [64, 64],
        ModelKind::PiglinBrute => [64, 64],
        ModelKind::ZombifiedPiglin => [64, 64],
        ModelKind::Strider => [64, 128],
        ModelKind::Tadpole => [16, 16],
        ModelKind::Allay => [32, 32],
        ModelKind::Bee => [64, 64],
        ModelKind::Axolotl => [64, 64],
        ModelKind::Goat => [64, 64],
        ModelKind::Panda => [64, 64],
        ModelKind::Parrot => [32, 32],
        ModelKind::PolarBear => [128, 64],
        ModelKind::Dolphin => [64, 64],
        ModelKind::Turtle => [128, 64],
        ModelKind::Frog => [48, 48],
        ModelKind::Warden => [128, 128],
        ModelKind::EnderDragon => [256, 256],
        ModelKind::Wither => [64, 64],
        ModelKind::Silverfish => [64, 32],
        ModelKind::Endermite => [64, 32],
        ModelKind::Vex => [32, 32],
        ModelKind::Illusioner => [64, 64],
        ModelKind::Evoker => [64, 64],
        ModelKind::Vindicator => [64, 64],
        ModelKind::Pillager => [64, 64],
        ModelKind::Ravager => [128, 128],
        ModelKind::Witch => [64, 128],
        ModelKind::Shulker => [64, 64],
        ModelKind::Drowned => [64, 64],
        ModelKind::Husk => [64, 64],
        ModelKind::Stray => [64, 32],
        ModelKind::WitherSkeleton => [64, 32],
        ModelKind::ZombieVillager => [64, 64],
        ModelKind::Camel => [128, 128],
        ModelKind::Sniffer => [192, 192],
        ModelKind::Mooshroom => [64, 32],
    }
}

/// Chemin de la texture Vanilla, relatif à `./assets` (PNG du `*Renderer.java`).
pub fn texture_path(kind: ModelKind) -> &'static str {
    match kind {
        ModelKind::Zombie => "minecraft/textures/entity/zombie/zombie.png",
        ModelKind::Skeleton => "minecraft/textures/entity/skeleton/skeleton.png",
        ModelKind::Creeper => "minecraft/textures/entity/creeper/creeper.png",
        ModelKind::Cow => "minecraft/textures/entity/cow/cow.png",
        ModelKind::Pig => "minecraft/textures/entity/pig/pig.png",
        ModelKind::Sheep => "minecraft/textures/entity/sheep/sheep.png",
        ModelKind::Spider => "minecraft/textures/entity/spider/spider.png",
        ModelKind::CaveSpider => "minecraft/textures/entity/spider/cave_spider.png",
        ModelKind::Enderman => "minecraft/textures/entity/enderman/enderman.png",
        ModelKind::Chicken => "minecraft/textures/entity/chicken.png",
        ModelKind::Rabbit => "minecraft/textures/entity/rabbit/brown.png",
        ModelKind::Wolf => "minecraft/textures/entity/wolf/wolf.png",
        ModelKind::Fox => "minecraft/textures/entity/fox/fox.png",
        ModelKind::Cat => "minecraft/textures/entity/cat/black.png",
        ModelKind::Ocelot => "minecraft/textures/entity/cat/ocelot.png",
        ModelKind::Villager => "minecraft/textures/entity/villager/villager.png",
        ModelKind::WanderingTrader => "minecraft/textures/entity/wandering_trader.png",
        ModelKind::IronGolem => "minecraft/textures/entity/iron_golem/iron_golem.png",
        ModelKind::SnowGolem => "minecraft/textures/entity/snow_golem.png",
        ModelKind::Slime => "minecraft/textures/entity/slime/slime.png",
        ModelKind::MagmaCube => "minecraft/textures/entity/slime/magmacube.png",
        ModelKind::Bat => "minecraft/textures/entity/bat.png",
        ModelKind::Squid => "minecraft/textures/entity/squid/squid.png",
        ModelKind::GlowSquid => "minecraft/textures/entity/squid/glow_squid.png",
        ModelKind::Cod => "minecraft/textures/entity/fish/cod.png",
        ModelKind::Salmon => "minecraft/textures/entity/fish/salmon.png",
        ModelKind::Pufferfish => "minecraft/textures/entity/fish/pufferfish.png",
        ModelKind::TropicalFish => "minecraft/textures/entity/fish/tropical_a.png",
        ModelKind::Horse => "minecraft/textures/entity/horse/horse_white.png",
        ModelKind::Donkey => "minecraft/textures/entity/horse/donkey.png",
        ModelKind::Mule => "minecraft/textures/entity/horse/mule.png",
        ModelKind::SkeletonHorse => "minecraft/textures/entity/horse/horse_skeleton.png",
        ModelKind::ZombieHorse => "minecraft/textures/entity/horse/horse_zombie.png",
        ModelKind::Llama => "minecraft/textures/entity/llama/creamy.png",
        ModelKind::Ghast => "minecraft/textures/entity/ghast/ghast.png",
        ModelKind::Blaze => "minecraft/textures/entity/blaze.png",
        ModelKind::Phantom => "minecraft/textures/entity/phantom.png",
        ModelKind::Guardian => "minecraft/textures/entity/guardian.png",
        ModelKind::ElderGuardian => "minecraft/textures/entity/guardian_elder.png",
        ModelKind::Hoglin => "minecraft/textures/entity/hoglin/hoglin.png",
        ModelKind::Zoglin => "minecraft/textures/entity/hoglin/zoglin.png",
        ModelKind::Piglin => "minecraft/textures/entity/piglin/piglin.png",
        ModelKind::PiglinBrute => "minecraft/textures/entity/piglin/piglin_brute.png",
        ModelKind::ZombifiedPiglin => "minecraft/textures/entity/piglin/zombified_piglin.png",
        ModelKind::Strider => "minecraft/textures/entity/strider/strider.png",
        ModelKind::Tadpole => "minecraft/textures/entity/tadpole/tadpole.png",
        ModelKind::Allay => "minecraft/textures/entity/allay/allay.png",
        ModelKind::Bee => "minecraft/textures/entity/bee/bee.png",
        ModelKind::Axolotl => "minecraft/textures/entity/axolotl/axolotl_lucy.png",
        ModelKind::Goat => "minecraft/textures/entity/goat/goat.png",
        ModelKind::Panda => "minecraft/textures/entity/panda/panda.png",
        ModelKind::Parrot => "minecraft/textures/entity/parrot/parrot_red_blue.png",
        ModelKind::PolarBear => "minecraft/textures/entity/bear/polarbear.png",
        ModelKind::Dolphin => "minecraft/textures/entity/dolphin.png",
        ModelKind::Turtle => "minecraft/textures/entity/turtle/big_sea_turtle.png",
        ModelKind::Frog => "minecraft/textures/entity/frog/temperate_frog.png",
        ModelKind::Warden => "minecraft/textures/entity/warden/warden.png",
        ModelKind::EnderDragon => "minecraft/textures/entity/enderdragon/dragon.png",
        ModelKind::Wither => "minecraft/textures/entity/wither/wither.png",
        ModelKind::Silverfish => "minecraft/textures/entity/silverfish.png",
        ModelKind::Endermite => "minecraft/textures/entity/endermite.png",
        ModelKind::Vex => "minecraft/textures/entity/illager/vex.png",
        ModelKind::Illusioner => "minecraft/textures/entity/illager/illusioner.png",
        ModelKind::Evoker => "minecraft/textures/entity/illager/evoker.png",
        ModelKind::Vindicator => "minecraft/textures/entity/illager/vindicator.png",
        ModelKind::Pillager => "minecraft/textures/entity/illager/pillager.png",
        ModelKind::Ravager => "minecraft/textures/entity/illager/ravager.png",
        ModelKind::Witch => "minecraft/textures/entity/witch.png",
        ModelKind::Shulker => "minecraft/textures/entity/shulker/shulker.png",
        ModelKind::Drowned => "minecraft/textures/entity/zombie/drowned.png",
        ModelKind::Husk => "minecraft/textures/entity/zombie/husk.png",
        ModelKind::Stray => "minecraft/textures/entity/skeleton/stray.png",
        ModelKind::WitherSkeleton => "minecraft/textures/entity/skeleton/wither_skeleton.png",
        ModelKind::ZombieVillager => {
            "minecraft/textures/entity/zombie_villager/zombie_villager.png"
        }
        ModelKind::Camel => "minecraft/textures/entity/camel/camel.png",
        ModelKind::Sniffer => "minecraft/textures/entity/sniffer/sniffer.png",
        ModelKind::Mooshroom => "minecraft/textures/entity/cow/red_mooshroom.png",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::entity::model::Face;

    /// Chaque famille expose une texture et un modèle non vide ; la taille de
    /// texture est au moins celle du builder réutilisé (UV sûrs).
    #[test]
    fn familles_completes() {
        assert_eq!(ModelKind::ALL.len(), ModelKind::COUNT);
        for kind in ModelKind::ALL {
            let model = build(kind);
            assert!(
                !model.children.is_empty(),
                "{:?} doit avoir des parties",
                kind
            );
            let cubes = count_cubes(&model);
            assert!(cubes > 0, "{:?} doit avoir des cubes", kind);
            let tex = tex_size(kind);
            assert!(
                tex[0] >= 16 && tex[1] >= 16,
                "{:?} : texture {}x{}",
                kind,
                tex[0],
                tex[1]
            );
            assert!(!texture_path(kind).is_empty());
            assert!(texture_path(kind).ends_with(".png"));
        }
    }

    /// Nombre total de cubes d'un modèle, **récursivement** (certaines
    /// familles Java ont une racine vide → bone intermédiaire : Bee, Warden,
    /// Sniffer…).
    fn count_cubes(part: &ModelPart) -> usize {
        part.cubes.len()
            + part
                .children
                .iter()
                .map(|(_, c)| count_cubes(c))
                .sum::<usize>()
    }

    /// Parcourt récursivement toutes les parties d'un modèle.
    fn for_each_part<'a>(part: &'a ModelPart, f: &mut dyn FnMut(&'a str, &'a ModelPart)) {
        for (name, child) in &part.children {
            f(name, child);
            for_each_part(child, f);
        }
    }

    /// La taille canonique doit **égaler** le PNG réel : sinon les UV
    /// normalisés (texels / `tex_size`) échantillonnent au mauvais endroit
    /// (régression allay/vex : texture 32×32 redimensionnée en 64×64 au
    /// chargement → UV à l'échelle 1/2).
    #[test]
    fn tex_size_correspond_au_png_reel() {
        for kind in ModelKind::ALL {
            let path = format!("assets/{}", texture_path(kind));
            let Ok(data) = std::fs::read(&path) else {
                continue;
            };
            assert!(data.len() >= 24, "{} : PNG tronqué", path);
            let w = u32::from_be_bytes([data[16], data[17], data[18], data[19]]);
            let h = u32::from_be_bytes([data[20], data[21], data[22], data[23]]);
            assert_eq!(
                tex_size(kind),
                [w, h],
                "{:?} : tex_size ≠ dimensions du PNG ({})",
                kind,
                path
            );
        }
    }

    /// Les UV de tous les cubes tiennent dans la texture de leur famille.
    ///
    /// Les **boîtes plates** (nageoires, lames : une dimension nulle) sont
    /// ignorées : l'unwrap Vanilla de leur face arrière coïncidente sort de la
    /// texture (quad jamais visible, émis tel quel par Java).
    #[test]
    fn uv_dans_la_texture() {
        for kind in ModelKind::ALL {
            let model = build(kind);
            let tex = tex_size(kind);
            for_each_part(&model, &mut |name, part| {
                for cube in &part.cubes {
                    let [w, h, d] = cube.size();
                    if w == 0.0 || h == 0.0 || d == 0.0 {
                        continue;
                    }
                    for face in Face::ALL {
                        let (min, max) = cube.face_uv_rect(face, tex);
                        assert!(
                            min[0] >= -1e-6
                                && min[1] >= -1e-6
                                && max[0] <= 1.0 + 1e-6
                                && max[1] <= 1.0 + 1e-6,
                            "{:?}/{} : UV hors texture {:?} → {:?}",
                            kind,
                            name,
                            min,
                            max
                        );
                    }
                }
            });
        }
    }

    /// Chaque `ModelKind` a une famille dédiée (module `models/<nom>.rs`), une
    /// texture non vide et une taille canonique qui tient dans `tex_size(kind)`.
    #[test]
    fn chaque_kind_a_une_famille_et_une_texture() {
        for kind in ModelKind::ALL {
            let famille = family(kind);
            assert!(!famille.name.is_empty(), "{:?} : famille vide", kind);
            assert!(
                famille.tex_size[0] > 0 && famille.tex_size[1] > 0,
                "{:?} : taille canonique {}x{}",
                kind,
                famille.tex_size[0],
                famille.tex_size[1]
            );
            let tex = tex_size(kind);
            assert!(
                tex[0] >= famille.tex_size[0] && tex[1] >= famille.tex_size[1],
                "{:?} : UV {}x{} < canonique {}x{}",
                kind,
                tex[0],
                tex[1],
                famille.tex_size[0],
                famille.tex_size[1]
            );
            assert!(!texture_path(kind).is_empty(), "{:?} : texture vide", kind);
            assert!(
                texture_path(kind).ends_with(".png"),
                "{:?} : texture non PNG",
                kind
            );
        }
    }
}
