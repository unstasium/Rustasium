// entity/registry.rs — Registre COMPLET des mobs (Minecraft Java 1.20.1).
//
// Source de vérité : les sources décompilées `mcp_reborn/src/main/java/net/minecraft`
// (`EntityType.java` pour le nom, la catégorie et les dimensions ; la classe du
// mob pour `MAX_HEALTH`/`MOVEMENT_SPEED` et l'XP ; le `*Renderer.java` client
// pour la texture, portée par `ModelKind`). Chaque entrée cite son fichier.
//
// Sont enregistrés les **79 entités dont la classe étend `Mob`** de
// `EntityType.java` (monster/, animal/, ambient/, npc/, boss/ + golems).
//
// L'`ArmorStand` (extension directe de `LivingEntity`, pas de `Mob`) est porté
// hors de ce registre par [`crate::entity::armor_stand`] ; les constantes
// [`ARMOR_STAND_ID`]/[`ARMOR_STAND_WIDTH`]/[`ARMOR_STAND_HEIGHT`] ci-dessous
// rappellent sa fiche `EntityType.java:170`. Les projectiles, véhicules,
// ExperienceOrb, EndCrystal, TNT… restent exclus.
// L'Armadillo (1.21) n'existe PAS en 1.20.1 ; le Camel (1.19.4+) et le Sniffer
// (1.20) SONT présents (`EntityType.java:178,258`).
//
// Chaque `MobKind` porte :
//   - le nom d'entité officiel (`minecraft:zombie`) et son nom affiché
//     (`entity.minecraft.*` de `language.json`, repli anglais en dur) ;
//   - les dimensions de l'AABB Vanilla (`EntityType.getDimensions`, blocs) ;
//   - la vitesse de déplacement : attribut `MOVEMENT_SPEED` Vanilla utilisé
//     **directement en blocs/tick** (0.23 → 4.6 m/s pour le zombie). Choix
//     documenté : le moteur n'a pas le couple accélération/friction de
//     `LivingEntity.travel`, et cette valeur reproduit la vitesse perçue en jeu ;
//   - la vitesse de vol (`Attributes.FLYING_SPEED`, `Attributes.java:11`,
//     défaut 0.4) : surchargée par `Bee` (0.6, Bee.java:526) et `Wither`
//     (0.6, WitherBoss.java:462), `Parrot` déclare 0.4 (Parrot.java:162) ;
//     `Bat`, `Ghast`, `Phantom` et `Vex` gardent le défaut 0.4. Elle est lue
//     par `FlyingMoveControl` quand le mob n'est pas au sol
//     (`speedModifier × FLYING_SPEED`), `MOVEMENT_SPEED` étant utilisé au sol ;
//   - les points de vie maximaux (attribut `MAX_HEALTH`) ;
//   - l'XP de `getExperienceReward()` (bornes `(min, max)` : les animaux
//     rendent `1 + rand(3)` ; les valeurs bébé/spéciales sont documentées) ;
//   - la catégorie de spawn (`MobCategory` : les 8 valeurs Vanilla) ;
//   - le `ModelKind` de rendu (`crate::render::entity`), qui porte la texture.
//
// Reproduction (P5c) : `is_breedable()` = `Animal` + `AgeableMob` Vanilla,
// nourris au **blé** (unique item de nourrissage du moteur, cf. `breeding`) ;
// mule et chevaux squelette/zombie sont stériles en Vanilla (exclus).

use crate::render::entity::ModelKind;

/// Identifiant Java de l'armor stand (`EntityType.ARMOR_STAND`).
pub const ARMOR_STAND_ID: &str = "minecraft:armor_stand";
/// Dimensions `EntityType.ARMOR_STAND` (`sized(0.5F, 1.975F)`).
pub const ARMOR_STAND_WIDTH: f32 = 0.5;
pub const ARMOR_STAND_HEIGHT: f32 = 1.975;

/// Vrai pour `minecraft:armor_stand` (variante du préfixe `minecraft:` admise).
///
/// L'armor stand n'est **pas** un [`MobKind`] : l'import/export le traite
/// comme une entité décorative vivante (`entity::armor_stand`).
pub fn is_armor_stand(name: &str) -> bool {
    name.strip_prefix("minecraft:").unwrap_or(name) == "armor_stand"
}

/// Les mobs implémentés (les 79 `Mob` de 1.20.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MobKind {
    Allay,
    Axolotl,
    Bat,
    Bee,
    Blaze,
    Camel,
    Cat,
    CaveSpider,
    Chicken,
    Cod,
    Cow,
    Creeper,
    Dolphin,
    Donkey,
    Drowned,
    ElderGuardian,
    EnderDragon,
    Enderman,
    Endermite,
    Evoker,
    Fox,
    Frog,
    Ghast,
    Giant,
    GlowSquid,
    Goat,
    Guardian,
    Hoglin,
    Horse,
    Husk,
    Illusioner,
    IronGolem,
    Llama,
    MagmaCube,
    Mooshroom,
    Mule,
    Ocelot,
    Panda,
    Parrot,
    Phantom,
    Pig,
    Piglin,
    PiglinBrute,
    Pillager,
    PolarBear,
    Pufferfish,
    Rabbit,
    Ravager,
    Salmon,
    Sheep,
    Shulker,
    Silverfish,
    Skeleton,
    SkeletonHorse,
    Slime,
    Sniffer,
    SnowGolem,
    Spider,
    Squid,
    Stray,
    Strider,
    Tadpole,
    TraderLlama,
    TropicalFish,
    Turtle,
    Vex,
    Villager,
    Vindicator,
    WanderingTrader,
    Warden,
    Witch,
    Wither,
    WitherSkeleton,
    Wolf,
    Zoglin,
    Zombie,
    ZombieHorse,
    ZombieVillager,
    ZombifiedPiglin,
}

/// Catégorie de spawn Vanilla (`MobCategory.java`) : détermine le plafond
/// d'apparition et les règles de spawn simplifiées (`entity::spawn`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MobCategory {
    Monster,
    Creature,
    Ambient,
    Axolotls,
    UndergroundWaterCreature,
    WaterCreature,
    WaterAmbient,
    Misc,
}

impl MobCategory {
    /// `MobCategory.getMaxInstancesPerChunk()` (Vanilla 1.20.1) : cap simplifié
    /// par joueur du moteur (cf. doc de `entity::spawn`).
    pub const fn max_instances_per_chunk(self) -> i32 {
        match self {
            MobCategory::Monster => 70,
            MobCategory::Creature => 10,
            MobCategory::Ambient => 15,
            MobCategory::Axolotls => 5,
            MobCategory::UndergroundWaterCreature => 5,
            MobCategory::WaterCreature => 5,
            MobCategory::WaterAmbient => 20,
            MobCategory::Misc => -1,
        }
    }

    /// `MobCategory.isFriendly()` (Vanilla).
    pub const fn is_friendly(self) -> bool {
        match self {
            MobCategory::Monster => false,
            _ => true,
        }
    }

    /// `MobCategory.getDespawnDistance()` (Vanilla 1.20.1) : 64 pour les
    /// ambiants aquatiques, 128 pour toutes les autres catégories.
    pub const fn despawn_distance(self) -> i32 {
        match self {
            MobCategory::WaterAmbient => 64,
            _ => 128,
        }
    }

    /// `MobCategory.getNoDespawnDistance()` (Vanilla) : 32 blocs.
    pub const fn no_despawn_distance(self) -> i32 {
        32
    }
}

/// Fiche d'un mob (constante, zéro allocation).
#[derive(Clone, Copy, Debug)]
pub struct MobInfo {
    /// Nom d'entité officiel (`minecraft:zombie`).
    pub name: &'static str,
    /// Nom affiché anglais (repli si `language.json` n'a pas la clé).
    pub display: &'static str,
    /// Largeur de l'AABB (blocs).
    pub width: f32,
    /// Hauteur de l'AABB (blocs).
    pub height: f32,
    /// Vitesse de déplacement en blocs/tick (attribut `MOVEMENT_SPEED`).
    pub speed: f32,
    /// Points de vie maximaux (attribut `MAX_HEALTH`).
    pub max_health: f32,
    /// XP de `getExperienceReward()` (bornes min..=max, cf. doc de module).
    pub xp: (i32, i32),
    /// Catégorie de spawn.
    pub category: MobCategory,
    /// Modèle de rendu correspondant (porte la texture Vanilla).
    pub model: ModelKind,
}

impl MobKind {
    /// Tous les mobs, dans l'ordre du registre (autocomplétion, spawn).
    pub const ALL: [MobKind; 79] = [
        MobKind::Allay,
        MobKind::Axolotl,
        MobKind::Bat,
        MobKind::Bee,
        MobKind::Blaze,
        MobKind::Camel,
        MobKind::Cat,
        MobKind::CaveSpider,
        MobKind::Chicken,
        MobKind::Cod,
        MobKind::Cow,
        MobKind::Creeper,
        MobKind::Dolphin,
        MobKind::Donkey,
        MobKind::Drowned,
        MobKind::ElderGuardian,
        MobKind::EnderDragon,
        MobKind::Enderman,
        MobKind::Endermite,
        MobKind::Evoker,
        MobKind::Fox,
        MobKind::Frog,
        MobKind::Ghast,
        MobKind::Giant,
        MobKind::GlowSquid,
        MobKind::Goat,
        MobKind::Guardian,
        MobKind::Hoglin,
        MobKind::Horse,
        MobKind::Husk,
        MobKind::Illusioner,
        MobKind::IronGolem,
        MobKind::Llama,
        MobKind::MagmaCube,
        MobKind::Mooshroom,
        MobKind::Mule,
        MobKind::Ocelot,
        MobKind::Panda,
        MobKind::Parrot,
        MobKind::Phantom,
        MobKind::Pig,
        MobKind::Piglin,
        MobKind::PiglinBrute,
        MobKind::Pillager,
        MobKind::PolarBear,
        MobKind::Pufferfish,
        MobKind::Rabbit,
        MobKind::Ravager,
        MobKind::Salmon,
        MobKind::Sheep,
        MobKind::Shulker,
        MobKind::Silverfish,
        MobKind::Skeleton,
        MobKind::SkeletonHorse,
        MobKind::Slime,
        MobKind::Sniffer,
        MobKind::SnowGolem,
        MobKind::Spider,
        MobKind::Squid,
        MobKind::Stray,
        MobKind::Strider,
        MobKind::Tadpole,
        MobKind::TraderLlama,
        MobKind::TropicalFish,
        MobKind::Turtle,
        MobKind::Vex,
        MobKind::Villager,
        MobKind::Vindicator,
        MobKind::WanderingTrader,
        MobKind::Warden,
        MobKind::Witch,
        MobKind::Wither,
        MobKind::WitherSkeleton,
        MobKind::Wolf,
        MobKind::Zoglin,
        MobKind::Zombie,
        MobKind::ZombieHorse,
        MobKind::ZombieVillager,
        MobKind::ZombifiedPiglin,
    ];

    /// Fiche complète du mob (sources citées au-dessus de chaque entrée).
    pub const fn info(self) -> MobInfo {
        match self {
            // Allay : MAX_HEALTH 20 = world/entity/animal/allay/Allay.java:122 ; MOVEMENT_SPEED 0.1 = world/entity/animal/allay/Allay.java:122 ; XP Mob.java:284 (xpReward = 0) ; EntityType.java:168 (dimensions, catégorie).
            MobKind::Allay => MobInfo {
                name: "minecraft:allay",
                display: "Allay",
                width: 0.35,
                height: 0.6,
                speed: 0.1,
                max_health: 20.0,
                xp: (0, 0),
                category: MobCategory::Creature,
                model: ModelKind::Allay,
            },
            // Axolotl : MAX_HEALTH 14 = world/entity/animal/axolotl/Axolotl.java:269 ; MOVEMENT_SPEED 1 = world/entity/animal/axolotl/Axolotl.java:269 ; XP Animal.java:119 / WaterAnimal.java:39 (1 + rand(3)) ; EntityType.java:172 (dimensions, catégorie).
            MobKind::Axolotl => MobInfo {
                name: "minecraft:axolotl",
                display: "Axolotl",
                width: 0.75,
                height: 0.42,
                speed: 1.0,
                max_health: 14.0,
                xp: (1, 3),
                category: MobCategory::Axolotls,
                model: ModelKind::Axolotl,
            },
            // Bat : MAX_HEALTH 6 = world/entity/ambient/Bat.java:89 ; MOVEMENT_SPEED = Attributes.java:10 (défaut 0.7), FLYING_SPEED = Attributes.java:11 (défaut 0.4, non surchargé Bat.java:88-90) ; XP Mob.java:284 (xpReward = 0) ; EntityType.java:173 (dimensions, catégorie).
            MobKind::Bat => MobInfo {
                name: "minecraft:bat",
                display: "Bat",
                width: 0.5,
                height: 0.9,
                speed: 0.7,
                max_health: 6.0,
                xp: (0, 0),
                category: MobCategory::Ambient,
                model: ModelKind::Bat,
            },
            // Bee : MAX_HEALTH 10 = world/entity/animal/Bee.java:526 ; FLYING_SPEED 0.6 = Bee.java:526 ; MOVEMENT_SPEED 0.3 = Bee.java:526 ; XP Animal.java:119 / WaterAnimal.java:39 (1 + rand(3)) ; EntityType.java:174 (dimensions, catégorie).
            MobKind::Bee => MobInfo {
                name: "minecraft:bee",
                display: "Bee",
                width: 0.7,
                height: 0.6,
                speed: 0.3,
                max_health: 10.0,
                xp: (1, 3),
                category: MobCategory::Creature,
                model: ModelKind::Bee,
            },
            // Blaze : MAX_HEALTH = Attributes.java:7 (défaut 20) ; MOVEMENT_SPEED 0.23 = world/entity/monster/Blaze.java:53 ; XP Blaze.java:39 ; EntityType.java:175 (dimensions, catégorie).
            MobKind::Blaze => MobInfo {
                name: "minecraft:blaze",
                display: "Blaze",
                width: 0.6,
                height: 1.8,
                speed: 0.23,
                max_health: 20.0,
                xp: (10, 10),
                category: MobCategory::Monster,
                model: ModelKind::Blaze,
            },
            // Camel : MAX_HEALTH 32 = world/entity/animal/camel/Camel.java:103 ; MOVEMENT_SPEED 0.09 = world/entity/animal/camel/Camel.java:103 ; XP Animal.java:119 / WaterAnimal.java:39 (1 + rand(3)) ; EntityType.java:178 (dimensions, catégorie).
            MobKind::Camel => MobInfo {
                name: "minecraft:camel",
                display: "Camel",
                width: 1.7,
                height: 2.375,
                speed: 0.09,
                max_health: 32.0,
                xp: (1, 3),
                category: MobCategory::Creature,
                model: ModelKind::Camel,
            },
            // Cat : MAX_HEALTH 10 = world/entity/animal/Cat.java:228 ; MOVEMENT_SPEED 0.3 = world/entity/animal/Cat.java:228 ; XP Animal.java:119 / WaterAnimal.java:39 (1 + rand(3)) ; EntityType.java:179 (dimensions, catégorie).
            MobKind::Cat => MobInfo {
                name: "minecraft:cat",
                display: "Cat",
                width: 0.6,
                height: 0.7,
                speed: 0.3,
                max_health: 10.0,
                xp: (1, 3),
                category: MobCategory::Creature,
                model: ModelKind::Cat,
            },
            // CaveSpider : MAX_HEALTH 12 = world/entity/monster/CaveSpider.java:27 ; MOVEMENT_SPEED 0.3 = world/entity/monster/Spider.java:87 ; XP Monster.java:32 ; EntityType.java:180 (dimensions, catégorie).
            MobKind::CaveSpider => MobInfo {
                name: "minecraft:cave_spider",
                display: "Cave Spider",
                width: 0.7,
                height: 0.5,
                speed: 0.3,
                max_health: 12.0,
                xp: (5, 5),
                category: MobCategory::Monster,
                model: ModelKind::CaveSpider,
            },
            // Chicken : MAX_HEALTH 4 = world/entity/animal/Chicken.java:70 ; MOVEMENT_SPEED 0.25 = world/entity/animal/Chicken.java:70 ; XP Animal.java:119 / WaterAnimal.java:39 (1 + rand(3)) ; EntityType.java:183 (dimensions, catégorie).
            MobKind::Chicken => MobInfo {
                name: "minecraft:chicken",
                display: "Chicken",
                width: 0.4,
                height: 0.7,
                speed: 0.25,
                max_health: 4.0,
                xp: (1, 3),
                category: MobCategory::Creature,
                model: ModelKind::Chicken,
            },
            // Cod : MAX_HEALTH 3 = world/entity/animal/AbstractFish.java:47 ; MOVEMENT_SPEED = Attributes.java:10 (défaut 0.7) ; XP Animal.java:119 / WaterAnimal.java:39 (1 + rand(3)) ; EntityType.java:184 (dimensions, catégorie).
            MobKind::Cod => MobInfo {
                name: "minecraft:cod",
                display: "Cod",
                width: 0.5,
                height: 0.3,
                speed: 0.7,
                max_health: 3.0,
                xp: (1, 3),
                category: MobCategory::WaterAmbient,
                model: ModelKind::Cod,
            },
            // Cow : MAX_HEALTH 10 = world/entity/animal/Cow.java:51 ; MOVEMENT_SPEED 0.2 = world/entity/animal/Cow.java:51 ; XP Animal.java:119 / WaterAnimal.java:39 (1 + rand(3)) ; EntityType.java:186 (dimensions, catégorie).
            MobKind::Cow => MobInfo {
                name: "minecraft:cow",
                display: "Cow",
                width: 0.9,
                height: 1.4,
                speed: 0.2,
                max_health: 10.0,
                xp: (1, 3),
                category: MobCategory::Creature,
                model: ModelKind::Cow,
            },
            // Creeper : MAX_HEALTH = Attributes.java:7 (défaut 20) ; MOVEMENT_SPEED 0.25 = world/entity/monster/Creeper.java:72 ; XP Monster.java:32 ; EntityType.java:187 (dimensions, catégorie).
            MobKind::Creeper => MobInfo {
                name: "minecraft:creeper",
                display: "Creeper",
                width: 0.6,
                height: 1.7,
                speed: 0.25,
                max_health: 20.0,
                xp: (5, 5),
                category: MobCategory::Monster,
                model: ModelKind::Creeper,
            },
            // Dolphin : MAX_HEALTH 10 = world/entity/animal/Dolphin.java:163 ; MOVEMENT_SPEED 1.2 = world/entity/animal/Dolphin.java:163 ; XP Animal.java:119 / WaterAnimal.java:39 (1 + rand(3)) ; EntityType.java:188 (dimensions, catégorie).
            MobKind::Dolphin => MobInfo {
                name: "minecraft:dolphin",
                display: "Dolphin",
                width: 0.9,
                height: 0.6,
                speed: 1.2,
                max_health: 10.0,
                xp: (1, 3),
                category: MobCategory::WaterCreature,
                model: ModelKind::Dolphin,
            },
            // Donkey : MAX_HEALTH 53 = world/entity/animal/horse/AbstractHorse.java:407 ; MOVEMENT_SPEED 0.175 = world/entity/animal/horse/AbstractChestedHorse.java:41 ; XP Animal.java:119 / WaterAnimal.java:39 (1 + rand(3)) ; EntityType.java:189 (dimensions, catégorie).
            MobKind::Donkey => MobInfo {
                name: "minecraft:donkey",
                display: "Donkey",
                width: 1.3964844,
                height: 1.5,
                speed: 0.175,
                max_health: 53.0,
                xp: (1, 3),
                category: MobCategory::Creature,
                model: ModelKind::Donkey,
            },
            // Drowned : MAX_HEALTH = Attributes.java:7 (défaut 20) ; MOVEMENT_SPEED 0.23 = world/entity/monster/Zombie.java:115 ; XP Monster.java:32 (bébé ×2,5, Zombie.java:159) ; EntityType.java:191 (dimensions, catégorie).
            MobKind::Drowned => MobInfo {
                name: "minecraft:drowned",
                display: "Drowned",
                width: 0.6,
                height: 1.95,
                speed: 0.23,
                max_health: 20.0,
                xp: (5, 5),
                category: MobCategory::Monster,
                model: ModelKind::Drowned,
            },
            // ElderGuardian : MAX_HEALTH 80 = world/entity/monster/ElderGuardian.java:36 ; MOVEMENT_SPEED 0.3 = world/entity/monster/ElderGuardian.java:36 ; XP Guardian.java:67 (héritée) ; EntityType.java:193 (dimensions, catégorie).
            MobKind::ElderGuardian => MobInfo {
                name: "minecraft:elder_guardian",
                display: "Elder Guardian",
                width: 1.9975,
                height: 1.9975,
                speed: 0.3,
                max_health: 80.0,
                xp: (10, 10),
                category: MobCategory::Monster,
                model: ModelKind::ElderGuardian,
            },
            // EnderDragon : MAX_HEALTH 200 = world/entity/boss/enderdragon/EnderDragon.java:120 ; MOVEMENT_SPEED = Attributes.java:10 (défaut 0.7) ; XP EnderDragon.java:527 ; EntityType.java:195 (dimensions, catégorie).
            MobKind::EnderDragon => MobInfo {
                name: "minecraft:ender_dragon",
                display: "Ender Dragon",
                width: 16.0,
                height: 8.0,
                speed: 0.7,
                max_health: 200.0,
                xp: (12000, 12000),
                category: MobCategory::Monster,
                model: ModelKind::EnderDragon,
            },
            // Enderman : MAX_HEALTH 40 = world/entity/monster/EnderMan.java:109 ; MOVEMENT_SPEED 0.3 = world/entity/monster/EnderMan.java:109 ; XP Monster.java:32 ; EntityType.java:197 (dimensions, catégorie).
            MobKind::Enderman => MobInfo {
                name: "minecraft:enderman",
                display: "Enderman",
                width: 0.6,
                height: 2.9,
                speed: 0.3,
                max_health: 40.0,
                xp: (5, 5),
                category: MobCategory::Monster,
                model: ModelKind::Enderman,
            },
            // Endermite : MAX_HEALTH 8 = world/entity/monster/Endermite.java:56 ; MOVEMENT_SPEED 0.25 = world/entity/monster/Endermite.java:56 ; XP Endermite.java:37 ; EntityType.java:198 (dimensions, catégorie).
            MobKind::Endermite => MobInfo {
                name: "minecraft:endermite",
                display: "Endermite",
                width: 0.4,
                height: 0.3,
                speed: 0.25,
                max_health: 8.0,
                xp: (3, 3),
                category: MobCategory::Monster,
                model: ModelKind::Endermite,
            },
            // Evoker : MAX_HEALTH 24 = world/entity/monster/Evoker.java:68 ; MOVEMENT_SPEED 0.5 = world/entity/monster/Evoker.java:68 ; XP Evoker.java:47 ; EntityType.java:199 (dimensions, catégorie).
            MobKind::Evoker => MobInfo {
                name: "minecraft:evoker",
                display: "Evoker",
                width: 0.6,
                height: 1.95,
                speed: 0.5,
                max_health: 24.0,
                xp: (10, 10),
                category: MobCategory::Monster,
                model: ModelKind::Evoker,
            },
            // Fox : MAX_HEALTH 10 = world/entity/animal/Fox.java:277 ; MOVEMENT_SPEED 0.3 = world/entity/animal/Fox.java:277 ; XP Animal.java:119 / WaterAnimal.java:39 (1 + rand(3)) ; EntityType.java:206 (dimensions, catégorie).
            MobKind::Fox => MobInfo {
                name: "minecraft:fox",
                display: "Fox",
                width: 0.6,
                height: 0.7,
                speed: 0.3,
                max_health: 10.0,
                xp: (1, 3),
                category: MobCategory::Creature,
                model: ModelKind::Fox,
            },
            // Frog : MAX_HEALTH 10 = world/entity/animal/frog/Frog.java:245 ; MOVEMENT_SPEED 1 = world/entity/animal/frog/Frog.java:245 ; XP Animal.java:119 / WaterAnimal.java:39 (1 + rand(3)) ; EntityType.java:207 (dimensions, catégorie).
            MobKind::Frog => MobInfo {
                name: "minecraft:frog",
                display: "Frog",
                width: 0.5,
                height: 0.5,
                speed: 1.0,
                max_health: 10.0,
                xp: (1, 3),
                category: MobCategory::Creature,
                model: ModelKind::Frog,
            },
            // Ghast : MAX_HEALTH 10 = world/entity/monster/Ghast.java:93 ; MOVEMENT_SPEED = Attributes.java:10 (défaut 0.7), FLYING_SPEED = Attributes.java:11 (défaut 0.4, non surchargé Ghast.java:92-94) ; XP Monster.java:32 ; EntityType.java:209 (dimensions, catégorie).
            MobKind::Ghast => MobInfo {
                name: "minecraft:ghast",
                display: "Ghast",
                width: 4.0,
                height: 4.0,
                speed: 0.7,
                max_health: 10.0,
                xp: (5, 5),
                category: MobCategory::Monster,
                model: ModelKind::Ghast,
            },
            // Giant : MAX_HEALTH 100 = world/entity/monster/Giant.java:22 ; MOVEMENT_SPEED 0.5 = world/entity/monster/Giant.java:22 ; XP Monster.java:32 ; EntityType.java:210 (dimensions, catégorie).
            MobKind::Giant => MobInfo {
                name: "minecraft:giant",
                display: "Giant",
                width: 3.6,
                height: 12.0,
                speed: 0.5,
                max_health: 100.0,
                xp: (5, 5),
                category: MobCategory::Monster,
                model: ModelKind::Zombie,
            },
            // GlowSquid : MAX_HEALTH 10 = world/entity/animal/Squid.java:57 ; MOVEMENT_SPEED = Attributes.java:10 (défaut 0.7) ; XP Animal.java:119 / WaterAnimal.java:39 (1 + rand(3)) ; EntityType.java:212 (dimensions, catégorie).
            MobKind::GlowSquid => MobInfo {
                name: "minecraft:glow_squid",
                display: "Glow Squid",
                width: 0.8,
                height: 0.8,
                speed: 0.7,
                max_health: 10.0,
                xp: (1, 3),
                category: MobCategory::UndergroundWaterCreature,
                model: ModelKind::GlowSquid,
            },
            // Goat : MAX_HEALTH 10 = world/entity/animal/goat/Goat.java:93 ; MOVEMENT_SPEED 0.2 = world/entity/animal/goat/Goat.java:93 ; XP Animal.java:119 / WaterAnimal.java:39 (1 + rand(3)) ; EntityType.java:213 (dimensions, catégorie).
            MobKind::Goat => MobInfo {
                name: "minecraft:goat",
                display: "Goat",
                width: 0.9,
                height: 1.3,
                speed: 0.2,
                max_health: 10.0,
                xp: (1, 3),
                category: MobCategory::Creature,
                model: ModelKind::Goat,
            },
            // Guardian : MAX_HEALTH 30 = world/entity/monster/Guardian.java:89 ; MOVEMENT_SPEED 0.5 = world/entity/monster/Guardian.java:89 ; XP Guardian.java:67 ; EntityType.java:214 (dimensions, catégorie).
            MobKind::Guardian => MobInfo {
                name: "minecraft:guardian",
                display: "Guardian",
                width: 0.85,
                height: 0.85,
                speed: 0.5,
                max_health: 30.0,
                xp: (10, 10),
                category: MobCategory::Monster,
                model: ModelKind::Guardian,
            },
            // Hoglin : MAX_HEALTH 40 = world/entity/monster/hoglin/Hoglin.java:75 ; MOVEMENT_SPEED 0.3 = world/entity/monster/hoglin/Hoglin.java:75 ; XP Hoglin.java:67 (bébé 3, l.149) ; EntityType.java:215 (dimensions, catégorie).
            MobKind::Hoglin => MobInfo {
                name: "minecraft:hoglin",
                display: "Hoglin",
                width: 1.3964844,
                height: 1.4,
                speed: 0.3,
                max_health: 40.0,
                xp: (5, 5),
                category: MobCategory::Monster,
                model: ModelKind::Hoglin,
            },
            // Horse : MAX_HEALTH 53 = world/entity/animal/horse/AbstractHorse.java:407 ; MOVEMENT_SPEED 0.225 = world/entity/animal/horse/AbstractHorse.java:407 ; XP Animal.java:119 / WaterAnimal.java:39 (1 + rand(3)) ; EntityType.java:217 (dimensions, catégorie).
            MobKind::Horse => MobInfo {
                name: "minecraft:horse",
                display: "Horse",
                width: 1.3964844,
                height: 1.6,
                speed: 0.225,
                max_health: 53.0,
                xp: (1, 3),
                category: MobCategory::Creature,
                model: ModelKind::Horse,
            },
            // Husk : MAX_HEALTH = Attributes.java:7 (défaut 20) ; MOVEMENT_SPEED 0.23 = world/entity/monster/Zombie.java:115 ; XP Monster.java:32 (bébé ×2,5, Zombie.java:159) ; EntityType.java:218 (dimensions, catégorie).
            MobKind::Husk => MobInfo {
                name: "minecraft:husk",
                display: "Husk",
                width: 0.6,
                height: 1.95,
                speed: 0.23,
                max_health: 20.0,
                xp: (5, 5),
                category: MobCategory::Monster,
                model: ModelKind::Husk,
            },
            // Illusioner : MAX_HEALTH 32 = world/entity/monster/Illusioner.java:78 ; MOVEMENT_SPEED 0.5 = world/entity/monster/Illusioner.java:78 ; XP Monster.java:32 ; EntityType.java:219 (dimensions, catégorie).
            MobKind::Illusioner => MobInfo {
                name: "minecraft:illusioner",
                display: "Illusioner",
                width: 0.6,
                height: 1.95,
                speed: 0.5,
                max_health: 32.0,
                xp: (5, 5),
                category: MobCategory::Monster,
                model: ModelKind::Illusioner,
            },
            // IronGolem : MAX_HEALTH 100 = world/entity/animal/IronGolem.java:90 ; MOVEMENT_SPEED 0.25 = world/entity/animal/IronGolem.java:90 ; XP Mob.java:284 (xpReward = 0) ; EntityType.java:221 (dimensions, catégorie).
            MobKind::IronGolem => MobInfo {
                name: "minecraft:iron_golem",
                display: "Iron Golem",
                width: 1.4,
                height: 2.7,
                speed: 0.25,
                max_health: 100.0,
                xp: (0, 0),
                category: MobCategory::Misc,
                model: ModelKind::IronGolem,
            },
            // Llama : MAX_HEALTH 53 = world/entity/animal/horse/AbstractHorse.java:407 ; MOVEMENT_SPEED 0.175 = world/entity/animal/horse/AbstractChestedHorse.java:41 ; XP Animal.java:119 / WaterAnimal.java:39 (1 + rand(3)) ; EntityType.java:228 (dimensions, catégorie).
            MobKind::Llama => MobInfo {
                name: "minecraft:llama",
                display: "Llama",
                width: 0.9,
                height: 1.87,
                speed: 0.175,
                max_health: 53.0,
                xp: (1, 3),
                category: MobCategory::Creature,
                model: ModelKind::Llama,
            },
            // MagmaCube : MAX_HEALTH 16 = world/entity/monster/Slime.java:82 ; MOVEMENT_SPEED 0.6 = world/entity/monster/Slime.java:83 ; taille 4 (dimensions EntityType) : PV = taille², vitesse = 0.2 + 0.1×taille (Slime.setSize) ; XP Slime.java:89 (taille 4) ; EntityType.java:230 (dimensions, catégorie).
            MobKind::MagmaCube => MobInfo {
                name: "minecraft:magma_cube",
                display: "Magma Cube",
                width: 2.04,
                height: 2.04,
                speed: 0.6,
                max_health: 16.0,
                xp: (4, 4),
                category: MobCategory::Monster,
                model: ModelKind::MagmaCube,
            },
            // Mooshroom : MAX_HEALTH 10 = world/entity/animal/Cow.java:51 ; MOVEMENT_SPEED 0.2 = world/entity/animal/Cow.java:51 ; XP Animal.java:119 / WaterAnimal.java:39 (1 + rand(3)) ; EntityType.java:233 (dimensions, catégorie).
            MobKind::Mooshroom => MobInfo {
                name: "minecraft:mooshroom",
                display: "Mooshroom",
                width: 0.9,
                height: 1.4,
                speed: 0.2,
                max_health: 10.0,
                xp: (1, 3),
                category: MobCategory::Creature,
                model: ModelKind::Mooshroom,
            },
            // Mule : MAX_HEALTH 53 = world/entity/animal/horse/AbstractHorse.java:407 ; MOVEMENT_SPEED 0.175 = world/entity/animal/horse/AbstractChestedHorse.java:41 ; XP Animal.java:119 / WaterAnimal.java:39 (1 + rand(3)) ; EntityType.java:234 (dimensions, catégorie).
            MobKind::Mule => MobInfo {
                name: "minecraft:mule",
                display: "Mule",
                width: 1.3964844,
                height: 1.6,
                speed: 0.175,
                max_health: 53.0,
                xp: (1, 3),
                category: MobCategory::Creature,
                model: ModelKind::Mule,
            },
            // Ocelot : MAX_HEALTH 10 = world/entity/animal/Ocelot.java:130 ; MOVEMENT_SPEED 0.3 = world/entity/animal/Ocelot.java:130 ; XP Animal.java:119 / WaterAnimal.java:39 (1 + rand(3)) ; EntityType.java:235 (dimensions, catégorie).
            MobKind::Ocelot => MobInfo {
                name: "minecraft:ocelot",
                display: "Ocelot",
                width: 0.6,
                height: 0.7,
                speed: 0.3,
                max_health: 10.0,
                xp: (1, 3),
                category: MobCategory::Creature,
                model: ModelKind::Ocelot,
            },
            // Panda : MAX_HEALTH = Attributes.java:7 (défaut 20) ; MOVEMENT_SPEED 0.15 = world/entity/animal/Panda.java:278 ; XP Animal.java:119 / WaterAnimal.java:39 (1 + rand(3)) ; EntityType.java:237 (dimensions, catégorie).
            MobKind::Panda => MobInfo {
                name: "minecraft:panda",
                display: "Panda",
                width: 1.3,
                height: 1.25,
                speed: 0.15,
                max_health: 20.0,
                xp: (1, 3),
                category: MobCategory::Creature,
                model: ModelKind::Panda,
            },
            // Parrot : MAX_HEALTH 6 = world/entity/animal/Parrot.java:162 ; FLYING_SPEED 0.4 = Parrot.java:162 ; MOVEMENT_SPEED 0.2 = Parrot.java:162 ; XP Animal.java:119 / WaterAnimal.java:39 (1 + rand(3)) ; EntityType.java:238 (dimensions, catégorie).
            MobKind::Parrot => MobInfo {
                name: "minecraft:parrot",
                display: "Parrot",
                width: 0.5,
                height: 0.9,
                speed: 0.2,
                max_health: 6.0,
                xp: (1, 3),
                category: MobCategory::Creature,
                model: ModelKind::Parrot,
            },
            // Phantom : MAX_HEALTH = Attributes.java:7 (défaut 20) ; MOVEMENT_SPEED = Attributes.java:10 (défaut 0.7), FLYING_SPEED = Attributes.java:11 (défaut 0.4, non surchargé) ; XP Monster.java:32 ; EntityType.java:239 (dimensions, catégorie).
            MobKind::Phantom => MobInfo {
                name: "minecraft:phantom",
                display: "Phantom",
                width: 0.9,
                height: 0.5,
                speed: 0.7,
                max_health: 20.0,
                xp: (5, 5),
                category: MobCategory::Monster,
                model: ModelKind::Phantom,
            },
            // Pig : MAX_HEALTH 10 = world/entity/animal/Pig.java:73 ; MOVEMENT_SPEED 0.25 = world/entity/animal/Pig.java:73 ; XP Animal.java:119 / WaterAnimal.java:39 (1 + rand(3)) ; EntityType.java:240 (dimensions, catégorie).
            MobKind::Pig => MobInfo {
                name: "minecraft:pig",
                display: "Pig",
                width: 0.9,
                height: 0.9,
                speed: 0.25,
                max_health: 10.0,
                xp: (1, 3),
                category: MobCategory::Creature,
                model: ModelKind::Pig,
            },
            // Piglin : MAX_HEALTH 16 = world/entity/monster/piglin/Piglin.java:146 ; MOVEMENT_SPEED 0.35 = world/entity/monster/piglin/Piglin.java:146 ; XP Monster.java:32 ; EntityType.java:241 (dimensions, catégorie).
            MobKind::Piglin => MobInfo {
                name: "minecraft:piglin",
                display: "Piglin",
                width: 0.6,
                height: 1.95,
                speed: 0.35,
                max_health: 16.0,
                xp: (5, 5),
                category: MobCategory::Monster,
                model: ModelKind::Piglin,
            },
            // PiglinBrute : MAX_HEALTH 50 = world/entity/monster/piglin/PiglinBrute.java:45 ; MOVEMENT_SPEED 0.35 = world/entity/monster/piglin/PiglinBrute.java:45 ; XP PiglinBrute.java:41 ; EntityType.java:242 (dimensions, catégorie).
            MobKind::PiglinBrute => MobInfo {
                name: "minecraft:piglin_brute",
                display: "Piglin Brute",
                width: 0.6,
                height: 1.95,
                speed: 0.35,
                max_health: 50.0,
                xp: (20, 20),
                category: MobCategory::Monster,
                model: ModelKind::PiglinBrute,
            },
            // Pillager : MAX_HEALTH 24 = world/entity/monster/Pillager.java:80 ; MOVEMENT_SPEED 0.35 = world/entity/monster/Pillager.java:80 ; XP Monster.java:32 ; EntityType.java:243 (dimensions, catégorie).
            MobKind::Pillager => MobInfo {
                name: "minecraft:pillager",
                display: "Pillager",
                width: 0.6,
                height: 1.95,
                speed: 0.35,
                max_health: 24.0,
                xp: (5, 5),
                category: MobCategory::Monster,
                model: ModelKind::Pillager,
            },
            // PolarBear : MAX_HEALTH 30 = world/entity/animal/PolarBear.java:94 ; MOVEMENT_SPEED 0.25 = world/entity/animal/PolarBear.java:94 ; XP Animal.java:119 / WaterAnimal.java:39 (1 + rand(3)) ; EntityType.java:244 (dimensions, catégorie).
            MobKind::PolarBear => MobInfo {
                name: "minecraft:polar_bear",
                display: "Polar Bear",
                width: 1.4,
                height: 1.4,
                speed: 0.25,
                max_health: 30.0,
                xp: (1, 3),
                category: MobCategory::Creature,
                model: ModelKind::PolarBear,
            },
            // Pufferfish : MAX_HEALTH 3 = world/entity/animal/AbstractFish.java:47 ; MOVEMENT_SPEED = Attributes.java:10 (défaut 0.7) ; XP Animal.java:119 / WaterAnimal.java:39 (1 + rand(3)) ; EntityType.java:246 (dimensions, catégorie).
            MobKind::Pufferfish => MobInfo {
                name: "minecraft:pufferfish",
                display: "Pufferfish",
                width: 0.7,
                height: 0.7,
                speed: 0.7,
                max_health: 3.0,
                xp: (1, 3),
                category: MobCategory::WaterAmbient,
                model: ModelKind::Pufferfish,
            },
            // Rabbit : MAX_HEALTH 3 = world/entity/animal/Rabbit.java:263 ; MOVEMENT_SPEED 0.3 = world/entity/animal/Rabbit.java:263 ; XP Animal.java:119 / WaterAnimal.java:39 (1 + rand(3)) ; EntityType.java:247 (dimensions, catégorie).
            MobKind::Rabbit => MobInfo {
                name: "minecraft:rabbit",
                display: "Rabbit",
                width: 0.4,
                height: 0.5,
                speed: 0.3,
                max_health: 3.0,
                xp: (1, 3),
                category: MobCategory::Creature,
                model: ModelKind::Rabbit,
            },
            // Ravager : MAX_HEALTH 100 = world/entity/monster/Ravager.java:90 ; MOVEMENT_SPEED 0.3 = world/entity/monster/Ravager.java:90 ; XP Ravager.java:61 ; EntityType.java:248 (dimensions, catégorie).
            MobKind::Ravager => MobInfo {
                name: "minecraft:ravager",
                display: "Ravager",
                width: 1.95,
                height: 2.2,
                speed: 0.3,
                max_health: 100.0,
                xp: (20, 20),
                category: MobCategory::Monster,
                model: ModelKind::Ravager,
            },
            // Salmon : MAX_HEALTH 3 = world/entity/animal/AbstractFish.java:47 ; MOVEMENT_SPEED = Attributes.java:10 (défaut 0.7) ; XP Animal.java:119 / WaterAnimal.java:39 (1 + rand(3)) ; EntityType.java:249 (dimensions, catégorie).
            MobKind::Salmon => MobInfo {
                name: "minecraft:salmon",
                display: "Salmon",
                width: 0.7,
                height: 0.4,
                speed: 0.7,
                max_health: 3.0,
                xp: (1, 3),
                category: MobCategory::WaterAmbient,
                model: ModelKind::Salmon,
            },
            // Sheep : MAX_HEALTH 8 = world/entity/animal/Sheep.java:136 ; MOVEMENT_SPEED 0.23 = world/entity/animal/Sheep.java:136 ; XP Animal.java:119 / WaterAnimal.java:39 (1 + rand(3)) ; EntityType.java:250 (dimensions, catégorie).
            MobKind::Sheep => MobInfo {
                name: "minecraft:sheep",
                display: "Sheep",
                width: 0.9,
                height: 1.3,
                speed: 0.23,
                max_health: 8.0,
                xp: (1, 3),
                category: MobCategory::Creature,
                model: ModelKind::Sheep,
            },
            // Shulker : MAX_HEALTH 30 = world/entity/monster/Shulker.java:136 ; MOVEMENT_SPEED = Attributes.java:10 (défaut 0.7) ; XP Monster.java:32 ; EntityType.java:251 (dimensions, catégorie).
            MobKind::Shulker => MobInfo {
                name: "minecraft:shulker",
                display: "Shulker",
                width: 1.0,
                height: 1.0,
                speed: 0.7,
                max_health: 30.0,
                xp: (5, 5),
                category: MobCategory::Monster,
                model: ModelKind::Shulker,
            },
            // Silverfish : MAX_HEALTH 8 = world/entity/monster/Silverfish.java:64 ; MOVEMENT_SPEED 0.25 = world/entity/monster/Silverfish.java:64 ; XP Monster.java:32 ; EntityType.java:253 (dimensions, catégorie).
            MobKind::Silverfish => MobInfo {
                name: "minecraft:silverfish",
                display: "Silverfish",
                width: 0.4,
                height: 0.3,
                speed: 0.25,
                max_health: 8.0,
                xp: (5, 5),
                category: MobCategory::Monster,
                model: ModelKind::Silverfish,
            },
            // Skeleton : MAX_HEALTH = Attributes.java:7 (défaut 20) ; MOVEMENT_SPEED 0.25 = world/entity/monster/AbstractSkeleton.java:82 ; XP Monster.java:32 ; EntityType.java:254 (dimensions, catégorie).
            MobKind::Skeleton => MobInfo {
                name: "minecraft:skeleton",
                display: "Skeleton",
                width: 0.6,
                height: 1.99,
                speed: 0.25,
                max_health: 20.0,
                xp: (5, 5),
                category: MobCategory::Monster,
                model: ModelKind::Skeleton,
            },
            // SkeletonHorse : MAX_HEALTH 15 = world/entity/animal/horse/SkeletonHorse.java:32 ; MOVEMENT_SPEED 0.2 = world/entity/animal/horse/SkeletonHorse.java:32 ; XP Animal.java:119 / WaterAnimal.java:39 (1 + rand(3)) ; EntityType.java:255 (dimensions, catégorie).
            MobKind::SkeletonHorse => MobInfo {
                name: "minecraft:skeleton_horse",
                display: "Skeleton Horse",
                width: 1.3964844,
                height: 1.6,
                speed: 0.2,
                max_health: 15.0,
                xp: (1, 3),
                category: MobCategory::Creature,
                model: ModelKind::SkeletonHorse,
            },
            // Slime : MAX_HEALTH 16 = world/entity/monster/Slime.java:82 ; MOVEMENT_SPEED 0.6 = world/entity/monster/Slime.java:83 ; taille 4 (dimensions EntityType) : PV = taille², vitesse = 0.2 + 0.1×taille (Slime.setSize) ; XP Slime.java:89 (taille 4) ; EntityType.java:256 (dimensions, catégorie).
            MobKind::Slime => MobInfo {
                name: "minecraft:slime",
                display: "Slime",
                width: 2.04,
                height: 2.04,
                speed: 0.6,
                max_health: 16.0,
                xp: (4, 4),
                category: MobCategory::Monster,
                model: ModelKind::Slime,
            },
            // Sniffer : MAX_HEALTH 14 = world/entity/animal/sniffer/Sniffer.java:77 ; MOVEMENT_SPEED 0.1 = world/entity/animal/sniffer/Sniffer.java:77 ; XP Animal.java:119 / WaterAnimal.java:39 (1 + rand(3)) ; EntityType.java:258 (dimensions, catégorie).
            MobKind::Sniffer => MobInfo {
                name: "minecraft:sniffer",
                display: "Sniffer",
                width: 1.9,
                height: 1.75,
                speed: 0.1,
                max_health: 14.0,
                xp: (1, 3),
                category: MobCategory::Creature,
                model: ModelKind::Sniffer,
            },
            // SnowGolem : MAX_HEALTH 4 = world/entity/animal/SnowGolem.java:63 ; MOVEMENT_SPEED 0.2 = world/entity/animal/SnowGolem.java:63 ; XP Mob.java:284 (xpReward = 0) ; EntityType.java:259 (dimensions, catégorie).
            MobKind::SnowGolem => MobInfo {
                name: "minecraft:snow_golem",
                display: "Snow Golem",
                width: 0.7,
                height: 1.9,
                speed: 0.2,
                max_health: 4.0,
                xp: (0, 0),
                category: MobCategory::Misc,
                model: ModelKind::SnowGolem,
            },
            // Spider : MAX_HEALTH 16 = world/entity/monster/Spider.java:87 ; MOVEMENT_SPEED 0.3 = world/entity/monster/Spider.java:87 ; XP Monster.java:32 ; EntityType.java:263 (dimensions, catégorie).
            MobKind::Spider => MobInfo {
                name: "minecraft:spider",
                display: "Spider",
                width: 1.4,
                height: 0.9,
                speed: 0.3,
                max_health: 16.0,
                xp: (5, 5),
                category: MobCategory::Monster,
                model: ModelKind::Spider,
            },
            // Squid : MAX_HEALTH 10 = world/entity/animal/Squid.java:57 ; MOVEMENT_SPEED = Attributes.java:10 (défaut 0.7) ; XP Animal.java:119 / WaterAnimal.java:39 (1 + rand(3)) ; EntityType.java:264 (dimensions, catégorie).
            MobKind::Squid => MobInfo {
                name: "minecraft:squid",
                display: "Squid",
                width: 0.8,
                height: 0.8,
                speed: 0.7,
                max_health: 10.0,
                xp: (1, 3),
                category: MobCategory::WaterCreature,
                model: ModelKind::Squid,
            },
            // Stray : MAX_HEALTH = Attributes.java:7 (défaut 20) ; MOVEMENT_SPEED 0.25 = world/entity/monster/AbstractSkeleton.java:82 ; XP Monster.java:32 ; EntityType.java:265 (dimensions, catégorie).
            MobKind::Stray => MobInfo {
                name: "minecraft:stray",
                display: "Stray",
                width: 0.6,
                height: 1.99,
                speed: 0.25,
                max_health: 20.0,
                xp: (5, 5),
                category: MobCategory::Monster,
                model: ModelKind::Stray,
            },
            // Strider : MAX_HEALTH = Attributes.java:7 (défaut 20) ; MOVEMENT_SPEED 0.175 = world/entity/monster/Strider.java:337 ; XP Animal.java:119 / WaterAnimal.java:39 (1 + rand(3)) ; EntityType.java:266 (dimensions, catégorie).
            MobKind::Strider => MobInfo {
                name: "minecraft:strider",
                display: "Strider",
                width: 0.9,
                height: 1.7,
                speed: 0.175,
                max_health: 20.0,
                xp: (1, 3),
                category: MobCategory::Creature,
                model: ModelKind::Strider,
            },
            // Tadpole : MAX_HEALTH 6 = world/entity/animal/frog/Tadpole.java:84 ; MOVEMENT_SPEED 1 = world/entity/animal/frog/Tadpole.java:84 ; XP Animal.java:119 / WaterAnimal.java:39 (1 + rand(3)) ; EntityType.java:267 (dimensions, catégorie).
            MobKind::Tadpole => MobInfo {
                name: "minecraft:tadpole",
                display: "Tadpole",
                width: 0.4,
                height: 0.3,
                speed: 1.0,
                max_health: 6.0,
                xp: (1, 3),
                category: MobCategory::Creature,
                model: ModelKind::Tadpole,
            },
            // TraderLlama : MAX_HEALTH 53 = world/entity/animal/horse/AbstractHorse.java:407 ; MOVEMENT_SPEED 0.175 = world/entity/animal/horse/AbstractChestedHorse.java:41 ; XP Animal.java:119 / WaterAnimal.java:39 (1 + rand(3)) ; EntityType.java:271 (dimensions, catégorie).
            MobKind::TraderLlama => MobInfo {
                name: "minecraft:trader_llama",
                display: "Trader Llama",
                width: 0.9,
                height: 1.87,
                speed: 0.175,
                max_health: 53.0,
                xp: (1, 3),
                category: MobCategory::Creature,
                model: ModelKind::Llama,
            },
            // TropicalFish : MAX_HEALTH 3 = world/entity/animal/AbstractFish.java:47 ; MOVEMENT_SPEED = Attributes.java:10 (défaut 0.7) ; XP Animal.java:119 / WaterAnimal.java:39 (1 + rand(3)) ; EntityType.java:273 (dimensions, catégorie).
            MobKind::TropicalFish => MobInfo {
                name: "minecraft:tropical_fish",
                display: "Tropical Fish",
                width: 0.5,
                height: 0.4,
                speed: 0.7,
                max_health: 3.0,
                xp: (1, 3),
                category: MobCategory::WaterAmbient,
                model: ModelKind::TropicalFish,
            },
            // Turtle : MAX_HEALTH 30 = world/entity/animal/Turtle.java:192 ; MOVEMENT_SPEED 0.25 = world/entity/animal/Turtle.java:192 ; XP Animal.java:119 / WaterAnimal.java:39 (1 + rand(3)) ; EntityType.java:274 (dimensions, catégorie).
            MobKind::Turtle => MobInfo {
                name: "minecraft:turtle",
                display: "Turtle",
                width: 1.2,
                height: 0.4,
                speed: 0.25,
                max_health: 30.0,
                xp: (1, 3),
                category: MobCategory::Creature,
                model: ModelKind::Turtle,
            },
            // Vex : MAX_HEALTH 14 = world/entity/monster/Vex.java:102 ; MOVEMENT_SPEED = Attributes.java:10 (défaut 0.7), FLYING_SPEED = Attributes.java:11 (défaut 0.4, non surchargé Vex.java:101-103) ; XP Vex.java:61 ; EntityType.java:275 (dimensions, catégorie).
            MobKind::Vex => MobInfo {
                name: "minecraft:vex",
                display: "Vex",
                width: 0.4,
                height: 0.8,
                speed: 0.7,
                max_health: 14.0,
                xp: (3, 3),
                category: MobCategory::Monster,
                model: ModelKind::Vex,
            },
            // Villager : MAX_HEALTH = Attributes.java:7 (défaut 20) ; MOVEMENT_SPEED 0.5 = world/entity/npc/Villager.java:200 ; XP Mob.java:284 (xpReward = 0) ; EntityType.java:276 (dimensions, catégorie).
            MobKind::Villager => MobInfo {
                name: "minecraft:villager",
                display: "Villager",
                width: 0.6,
                height: 1.95,
                speed: 0.5,
                max_health: 20.0,
                xp: (0, 0),
                category: MobCategory::Misc,
                model: ModelKind::Villager,
            },
            // Vindicator : MAX_HEALTH 24 = world/entity/monster/Vindicator.java:88 ; MOVEMENT_SPEED 0.35 = world/entity/monster/Vindicator.java:88 ; XP Monster.java:32 ; EntityType.java:277 (dimensions, catégorie).
            MobKind::Vindicator => MobInfo {
                name: "minecraft:vindicator",
                display: "Vindicator",
                width: 0.6,
                height: 1.95,
                speed: 0.35,
                max_health: 24.0,
                xp: (5, 5),
                category: MobCategory::Monster,
                model: ModelKind::Vindicator,
            },
            // WanderingTrader : MAX_HEALTH = Attributes.java:7 (défaut 20) ; MOVEMENT_SPEED = Attributes.java:10 (défaut 0.7) ; XP Mob.java:284 (xpReward = 0) ; EntityType.java:278 (dimensions, catégorie).
            MobKind::WanderingTrader => MobInfo {
                name: "minecraft:wandering_trader",
                display: "Wandering Trader",
                width: 0.6,
                height: 1.95,
                speed: 0.7,
                max_health: 20.0,
                xp: (0, 0),
                category: MobCategory::Creature,
                model: ModelKind::WanderingTrader,
            },
            // Warden : MAX_HEALTH 500 = world/entity/monster/warden/Warden.java:167 ; MOVEMENT_SPEED 0.3 = world/entity/monster/warden/Warden.java:167 ; XP Monster.java:32 ; EntityType.java:279 (dimensions, catégorie).
            MobKind::Warden => MobInfo {
                name: "minecraft:warden",
                display: "Warden",
                width: 0.9,
                height: 2.9,
                speed: 0.3,
                max_health: 500.0,
                xp: (5, 5),
                category: MobCategory::Monster,
                model: ModelKind::Warden,
            },
            // Witch : MAX_HEALTH 26 = world/entity/monster/Witch.java:99 ; MOVEMENT_SPEED 0.25 = world/entity/monster/Witch.java:99 ; XP Monster.java:32 ; EntityType.java:280 (dimensions, catégorie).
            MobKind::Witch => MobInfo {
                name: "minecraft:witch",
                display: "Witch",
                width: 0.6,
                height: 1.95,
                speed: 0.25,
                max_health: 26.0,
                xp: (5, 5),
                category: MobCategory::Monster,
                model: ModelKind::Witch,
            },
            // Wither : MAX_HEALTH 300 = world/entity/boss/wither/WitherBoss.java:462 ; FLYING_SPEED 0.6 = WitherBoss.java:462 ; MOVEMENT_SPEED 0.6 = WitherBoss.java:462 ; XP WitherBoss.java:81 ; EntityType.java:281 (dimensions, catégorie).
            MobKind::Wither => MobInfo {
                name: "minecraft:wither",
                display: "Wither",
                width: 0.9,
                height: 3.5,
                speed: 0.6,
                max_health: 300.0,
                xp: (50, 50),
                category: MobCategory::Monster,
                model: ModelKind::Wither,
            },
            // WitherSkeleton : MAX_HEALTH = Attributes.java:7 (défaut 20) ; MOVEMENT_SPEED 0.25 = world/entity/monster/AbstractSkeleton.java:82 ; XP Monster.java:32 ; EntityType.java:282 (dimensions, catégorie).
            MobKind::WitherSkeleton => MobInfo {
                name: "minecraft:wither_skeleton",
                display: "Wither Skeleton",
                width: 0.7,
                height: 2.4,
                speed: 0.25,
                max_health: 20.0,
                xp: (5, 5),
                category: MobCategory::Monster,
                model: ModelKind::WitherSkeleton,
            },
            // Wolf : MAX_HEALTH 8 = world/entity/animal/Wolf.java:123 ; MOVEMENT_SPEED 0.3 = world/entity/animal/Wolf.java:123 ; XP Animal.java:119 / WaterAnimal.java:39 (1 + rand(3)) ; EntityType.java:284 (dimensions, catégorie).
            MobKind::Wolf => MobInfo {
                name: "minecraft:wolf",
                display: "Wolf",
                width: 0.6,
                height: 0.85,
                speed: 0.3,
                max_health: 8.0,
                xp: (1, 3),
                category: MobCategory::Creature,
                model: ModelKind::Wolf,
            },
            // Zoglin : MAX_HEALTH 40 = world/entity/monster/Zoglin.java:120 ; MOVEMENT_SPEED 0.3 = world/entity/monster/Zoglin.java:120 ; XP Monster.java:32 ; EntityType.java:285 (dimensions, catégorie).
            MobKind::Zoglin => MobInfo {
                name: "minecraft:zoglin",
                display: "Zoglin",
                width: 1.3964844,
                height: 1.4,
                speed: 0.3,
                max_health: 40.0,
                xp: (5, 5),
                category: MobCategory::Monster,
                model: ModelKind::Zoglin,
            },
            // Zombie : MAX_HEALTH = Attributes.java:7 (défaut 20) ; MOVEMENT_SPEED 0.23 = world/entity/monster/Zombie.java:115 ; XP Monster.java:32 (bébé ×2,5, Zombie.java:159) ; EntityType.java:286 (dimensions, catégorie).
            MobKind::Zombie => MobInfo {
                name: "minecraft:zombie",
                display: "Zombie",
                width: 0.6,
                height: 1.95,
                speed: 0.23,
                max_health: 20.0,
                xp: (5, 5),
                category: MobCategory::Monster,
                model: ModelKind::Zombie,
            },
            // ZombieHorse : MAX_HEALTH 15 = world/entity/animal/horse/ZombieHorse.java:25 ; MOVEMENT_SPEED 0.2 = world/entity/animal/horse/ZombieHorse.java:25 ; XP Animal.java:119 / WaterAnimal.java:39 (1 + rand(3)) ; EntityType.java:287 (dimensions, catégorie).
            MobKind::ZombieHorse => MobInfo {
                name: "minecraft:zombie_horse",
                display: "Zombie Horse",
                width: 1.3964844,
                height: 1.6,
                speed: 0.2,
                max_health: 15.0,
                xp: (1, 3),
                category: MobCategory::Creature,
                model: ModelKind::ZombieHorse,
            },
            // ZombieVillager : MAX_HEALTH = Attributes.java:7 (défaut 20) ; MOVEMENT_SPEED 0.23 = world/entity/monster/Zombie.java:115 ; XP Monster.java:32 (bébé ×2,5, Zombie.java:159) ; EntityType.java:288 (dimensions, catégorie).
            MobKind::ZombieVillager => MobInfo {
                name: "minecraft:zombie_villager",
                display: "Zombie Villager",
                width: 0.6,
                height: 1.95,
                speed: 0.23,
                max_health: 20.0,
                xp: (5, 5),
                category: MobCategory::Monster,
                model: ModelKind::ZombieVillager,
            },
            // ZombifiedPiglin : MAX_HEALTH = Attributes.java:7 (défaut 20) ; MOVEMENT_SPEED 0.23 = world/entity/monster/ZombifiedPiglin.java:80 ; XP Monster.java:32 (bébé ×2,5, Zombie.java:159) ; EntityType.java:289 (dimensions, catégorie).
            MobKind::ZombifiedPiglin => MobInfo {
                name: "minecraft:zombified_piglin",
                display: "Zombified Piglin",
                width: 0.6,
                height: 1.95,
                speed: 0.23,
                max_health: 20.0,
                xp: (5, 5),
                category: MobCategory::Monster,
                model: ModelKind::ZombifiedPiglin,
            },
        }
    }

    /// Résout un nom d'entité (`minecraft:zombie`, `zombie`, `ZOMBIE`) —
    /// équivalent `EntityType.byString` pour les entités implémentées.
    /// `None` = entité inconnue (message Vanilla `commands.summon.failed`).
    pub fn from_name(name: &str) -> Option<MobKind> {
        let path = name.strip_prefix("minecraft:").unwrap_or(name);
        match path.to_ascii_lowercase().as_str() {
            "allay" => Some(MobKind::Allay),
            "axolotl" => Some(MobKind::Axolotl),
            "bat" => Some(MobKind::Bat),
            "bee" => Some(MobKind::Bee),
            "blaze" => Some(MobKind::Blaze),
            "camel" => Some(MobKind::Camel),
            "cat" => Some(MobKind::Cat),
            "cave_spider" => Some(MobKind::CaveSpider),
            "chicken" => Some(MobKind::Chicken),
            "cod" => Some(MobKind::Cod),
            "cow" => Some(MobKind::Cow),
            "creeper" => Some(MobKind::Creeper),
            "dolphin" => Some(MobKind::Dolphin),
            "donkey" => Some(MobKind::Donkey),
            "drowned" => Some(MobKind::Drowned),
            "elder_guardian" => Some(MobKind::ElderGuardian),
            "ender_dragon" => Some(MobKind::EnderDragon),
            "enderman" => Some(MobKind::Enderman),
            "endermite" => Some(MobKind::Endermite),
            "evoker" => Some(MobKind::Evoker),
            "fox" => Some(MobKind::Fox),
            "frog" => Some(MobKind::Frog),
            "ghast" => Some(MobKind::Ghast),
            "giant" => Some(MobKind::Giant),
            "glow_squid" => Some(MobKind::GlowSquid),
            "goat" => Some(MobKind::Goat),
            "guardian" => Some(MobKind::Guardian),
            "hoglin" => Some(MobKind::Hoglin),
            "horse" => Some(MobKind::Horse),
            "husk" => Some(MobKind::Husk),
            "illusioner" => Some(MobKind::Illusioner),
            "iron_golem" => Some(MobKind::IronGolem),
            "llama" => Some(MobKind::Llama),
            "magma_cube" => Some(MobKind::MagmaCube),
            "mooshroom" => Some(MobKind::Mooshroom),
            "mule" => Some(MobKind::Mule),
            "ocelot" => Some(MobKind::Ocelot),
            "panda" => Some(MobKind::Panda),
            "parrot" => Some(MobKind::Parrot),
            "phantom" => Some(MobKind::Phantom),
            "pig" => Some(MobKind::Pig),
            "piglin" => Some(MobKind::Piglin),
            "piglin_brute" => Some(MobKind::PiglinBrute),
            "pillager" => Some(MobKind::Pillager),
            "polar_bear" => Some(MobKind::PolarBear),
            "pufferfish" => Some(MobKind::Pufferfish),
            "rabbit" => Some(MobKind::Rabbit),
            "ravager" => Some(MobKind::Ravager),
            "salmon" => Some(MobKind::Salmon),
            "sheep" => Some(MobKind::Sheep),
            "shulker" => Some(MobKind::Shulker),
            "silverfish" => Some(MobKind::Silverfish),
            "skeleton" => Some(MobKind::Skeleton),
            "skeleton_horse" => Some(MobKind::SkeletonHorse),
            "slime" => Some(MobKind::Slime),
            "sniffer" => Some(MobKind::Sniffer),
            "snow_golem" => Some(MobKind::SnowGolem),
            "spider" => Some(MobKind::Spider),
            "squid" => Some(MobKind::Squid),
            "stray" => Some(MobKind::Stray),
            "strider" => Some(MobKind::Strider),
            "tadpole" => Some(MobKind::Tadpole),
            "trader_llama" => Some(MobKind::TraderLlama),
            "tropical_fish" => Some(MobKind::TropicalFish),
            "turtle" => Some(MobKind::Turtle),
            "vex" => Some(MobKind::Vex),
            "villager" => Some(MobKind::Villager),
            "vindicator" => Some(MobKind::Vindicator),
            "wandering_trader" => Some(MobKind::WanderingTrader),
            "warden" => Some(MobKind::Warden),
            "witch" => Some(MobKind::Witch),
            "wither" => Some(MobKind::Wither),
            "wither_skeleton" => Some(MobKind::WitherSkeleton),
            "wolf" => Some(MobKind::Wolf),
            "zoglin" => Some(MobKind::Zoglin),
            "zombie" => Some(MobKind::Zombie),
            "zombie_horse" => Some(MobKind::ZombieHorse),
            "zombie_villager" => Some(MobKind::ZombieVillager),
            "zombified_piglin" => Some(MobKind::ZombifiedPiglin),
            _ => None,
        }
    }

    /// Nom d'entité officiel (`minecraft:zombie`).
    pub fn name(self) -> &'static str {
        self.info().name
    }

    /// Chemin sans namespace (`zombie`).
    pub fn path(self) -> &'static str {
        self.info()
            .name
            .strip_prefix("minecraft:")
            .unwrap_or(self.info().name)
    }

    /// Nom affiché (`entity.minecraft.zombie` → « Zombie »), repli en dur.
    pub fn display_name(self) -> String {
        let key = format!("entity.minecraft.{}", self.path());
        let s = crate::minecraft_data::lang(&key);
        if s.is_empty() {
            self.info().display.to_string()
        } else {
            s.to_string()
        }
    }

    pub fn width(self) -> f32 {
        self.info().width
    }

    pub fn height(self) -> f32 {
        self.info().height
    }

    /// Vitesse de déplacement en blocs/tick (cf. doc de module).
    pub fn speed(self) -> f32 {
        self.info().speed
    }

    /// `Attributes.FLYING_SPEED` (attribut `generic.flying_speed`,
    /// `Attributes.java:11` : défaut 0.4) — utilisé par `FlyingMoveControl`
    /// hors du sol (`speedModifier × FLYING_SPEED`).
    ///
    /// Surcharges relevées dans `createAttributes` :
    ///   - `Bee` : 0.6 (`Bee.java:526`) ;
    ///   - `WitherBoss` : 0.6 (`WitherBoss.java:462`) ;
    ///   - `Parrot` : 0.4 (`Parrot.java:162`, identique au défaut) ;
    ///   - `Bat`, `Ghast`, `Phantom`, `Vex` ne surchargent pas l'attribut
    ///     (`createAttributes` sans `FLYING_SPEED`) → défaut 0.4.
    pub fn flying_speed(self) -> f32 {
        match self {
            MobKind::Bee | MobKind::Wither => 0.6,
            _ => 0.4,
        }
    }

    pub fn max_health(self) -> f32 {
        self.info().max_health
    }

    /// XP de `getExperienceReward()` (bornes min..=max).
    ///
    /// Vanilla tire un entier dans `[min, max]` (ex. `Animal` :
    /// `1 + rand(3)`) ; ce couple de bornes reste la source de vérité de la
    /// table (cf. [`MobKind::xp_points`] pour la valeur créditée sans orbe).
    pub fn xp(self) -> (i32, i32) {
        self.info().xp
    }

    /// XP créditée à la mort du mob, **sans orbe** (`Mob.getExperienceReward`,
    /// `Mob.xpReward` : `Monster` 5, `Blaze`/`Evoker`/`Guardian` 10,
    /// `PiglinBrute`/`Ravager` 20, `Wither` 50, dragon 12000, animaux
    /// `1 + rand(3)`, `Allay`/`Bat`/golems/villageois 0).
    ///
    /// Valeur **déterministe** : borne haute de [`MobKind::xp`] — le tirage
    /// Vanilla `[min, max]` arrivera avec les orbes d'XP (`ExperienceOrb`), qui
    /// portent chacun une valeur roulée. Tant que les orbes ne sont pas câblés,
    /// créditer directement la borne haute évite un RNG dans le registre et
    /// rend les tests reproductibles.
    pub fn xp_points(self) -> i32 {
        self.info().xp.1
    }

    /// Idem [`MobKind::xp_points`], avec la **taille** pour slime/magma cube :
    /// `Slime.setSize` fixe `xpReward = size` (`Slime.java:89`), donc 1, 2 ou 4
    /// au spawn (`finalizeSpawn`), et jusqu'à 127 pour un slime importé.
    /// Les autres mobs ignorent `size`.
    pub fn xp_points_sized(self, size: i32) -> i32 {
        if matches!(self, MobKind::Slime | MobKind::MagmaCube) {
            size.max(0)
        } else {
            self.xp_points()
        }
    }

    pub fn category(self) -> MobCategory {
        self.info().category
    }

    pub fn model(self) -> ModelKind {
        self.info().model
    }

    /// Monstre (attaquant le joueur) ou non (`MobCategory.MONSTER`).
    pub fn is_monster(self) -> bool {
        self.category() == MobCategory::Monster
    }

    /// Boss (`EnderDragon`, `Wither`) : jamais d'apparition naturelle.
    pub fn is_boss(self) -> bool {
        matches!(self, MobKind::EnderDragon | MobKind::Wither)
    }

    /// `AgeableMob` côté Java 1.20.1 : espèces dont `setBaby` passe par
    /// `AgeableMob.setAge` et dont les bébés grandissent (`aiStep`). Les
    /// autres bébés (zombies, piglins, hoglin/zoglin) restent bébés.
    pub const fn is_ageable(self) -> bool {
        matches!(
            self,
            MobKind::Axolotl
                | MobKind::Bee
                | MobKind::Camel
                | MobKind::Cat
                | MobKind::Chicken
                | MobKind::Cow
                | MobKind::Donkey
                | MobKind::Fox
                | MobKind::Frog
                | MobKind::Goat
                | MobKind::Hoglin
                | MobKind::Horse
                | MobKind::Llama
                | MobKind::Mooshroom
                | MobKind::Ocelot
                | MobKind::Panda
                | MobKind::Parrot
                | MobKind::Pig
                | MobKind::PolarBear
                | MobKind::Rabbit
                | MobKind::Sheep
                | MobKind::Sniffer
                | MobKind::Strider
                | MobKind::TraderLlama
                | MobKind::Turtle
                | MobKind::Wolf
        )
    }

    /// Instance de `Zombie` (ou sous-classe) côté Java 1.20.1 :
    /// `Drowned`, `Husk`, `ZombieVillager`, `ZombifiedPiglin` (Giant n'hérite
    /// pas de `Zombie`). Sert notamment à `TurtleEggBlock.fallOn` (les zombies
    /// n'écrasent pas les œufs en tombant).
    pub fn is_zombie(self) -> bool {
        matches!(
            self,
            MobKind::Zombie
                | MobKind::Drowned
                | MobKind::Husk
                | MobKind::ZombieVillager
                | MobKind::ZombifiedPiglin
        )
    }

    /// Apparition naturelle du moteur (spawn au sol, cf. `entity::spawn`) :
    /// monstres et créatures Vanilla, **hors boss** et hors mobs qui
    /// n'apparaissent jamais naturellement en 1.20.1 (`Giant`, `Illusioner`).
    /// Les catégories aquatiques/ambiantes/misc ne sont pas gérées par le
    /// spawn au sol du moteur.
    pub fn spawns_naturally(self) -> bool {
        match self.category() {
            MobCategory::Monster => {
                !self.is_boss() && !matches!(self, MobKind::Giant | MobKind::Illusioner)
            }
            MobCategory::Creature => true,
            _ => false,
        }
    }

    /// Créature reproductible (P5c) : `Animal` + `AgeableMob` Vanilla, nourrie
    /// au **blé** (unique item de nourrissage du moteur, cf. `breeding`).
    /// La mule et les chevaux squelette/zombie sont stériles en Vanilla.
    pub fn is_breedable(self) -> bool {
        matches!(
            self,
            MobKind::Axolotl
                | MobKind::Bee
                | MobKind::Camel
                | MobKind::Cat
                | MobKind::Chicken
                | MobKind::Cow
                | MobKind::Donkey
                | MobKind::Fox
                | MobKind::Frog
                | MobKind::Goat
                | MobKind::Hoglin
                | MobKind::Horse
                | MobKind::Llama
                | MobKind::Mooshroom
                | MobKind::Ocelot
                | MobKind::Panda
                | MobKind::Parrot
                | MobKind::Pig
                | MobKind::PolarBear
                | MobKind::Rabbit
                | MobKind::Sheep
                | MobKind::Sniffer
                | MobKind::Strider
                | MobKind::TraderLlama
                | MobKind::Turtle
                | MobKind::Wolf
        )
    }

    /// `LivingEntity.canBreatheUnderwater()` (1.20.1) : `getMobType() ==
    /// UNDEAD` par défaut, surchargé à `true` par `WaterAnimal` (poissons,
    /// calmars, têtards…), `Guardian`/`ElderGuardian`, `Axolotl`, `Turtle`
    /// et `Frog` ; `Dolphin` étend `WaterAnimal` mais renvoie `false`
    /// (`Dolphin.canBreatheUnderwater`, Dolphin.java:89 — le dauphin peut se
    /// noyer et `increaseAirSupply` le remplit d'un coup hors de l'eau).
    ///
    /// Sources : `LivingEntity.java:315-317`, `WaterAnimal.java:23-25`,
    /// `Guardian.java:102-104`, `Axolotl.java:196-198`,
    /// `Turtle.java:199-201`, `Frog.java:150-152`, `Dolphin.java:89-91`,
    /// `getMobType()` de `Zombie`, `AbstractSkeleton`, `Phantom`, `Zoglin`,
    /// `WitherBoss`, `SkeletonHorse`, `ZombieHorse`.
    pub fn can_breathe_underwater(self) -> bool {
        matches!(
            self,
            // `MobType.UNDEAD`.
            MobKind::Zombie
                | MobKind::Husk
                | MobKind::Drowned
                | MobKind::ZombieVillager
                | MobKind::ZombifiedPiglin
                | MobKind::Skeleton
                | MobKind::Stray
                | MobKind::WitherSkeleton
                | MobKind::SkeletonHorse
                | MobKind::ZombieHorse
                | MobKind::Phantom
                | MobKind::Zoglin
                | MobKind::Wither
                // Surcharges `canBreatheUnderwater() → true`.
                | MobKind::Axolotl
                | MobKind::Cod
                | MobKind::ElderGuardian
                | MobKind::Frog
                | MobKind::GlowSquid
                | MobKind::Guardian
                | MobKind::Pufferfish
                | MobKind::Salmon
                | MobKind::Squid
                | MobKind::Tadpole
                | MobKind::TropicalFish
                | MobKind::Turtle
        )
    }

    /// `Entity.getMaxAirSupply()` (Entity.java:2222, défaut 300) avec les
    /// surcharges `Axolotl` (6000, Axolotl.java:176-178) et `Dolphin` (4800,
    /// Dolphin.java:180-182).
    pub fn max_air_supply(self) -> i32 {
        match self {
            MobKind::Axolotl => 6000,
            MobKind::Dolphin => 4800,
            _ => 300,
        }
    }

    /// `WaterAnimal` (poissons, calmars, têtards) : `baseTick` appelé depuis
    /// `WaterAnimal.baseTick` suivi de `handleAirSupply`, qui asphyxie hors
    /// de l'eau (`WaterAnimal.java:43-60`). `Dolphin` étend `WaterAnimal`
    /// mais surcharge `handleAirSupply` en no-op (`Dolphin.java:93-94`).
    pub fn is_water_animal(self) -> bool {
        matches!(
            self,
            MobKind::Cod
                | MobKind::GlowSquid
                | MobKind::Pufferfish
                | MobKind::Salmon
                | MobKind::Squid
                | MobKind::Tadpole
                | MobKind::TropicalFish
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_name_accepte_namespace_et_casse() {
        assert_eq!(
            MobKind::from_name("minecraft:zombie"),
            Some(MobKind::Zombie)
        );
        assert_eq!(MobKind::from_name("zombie"), Some(MobKind::Zombie));
        assert_eq!(MobKind::from_name("COW"), Some(MobKind::Cow));
        assert_eq!(MobKind::from_name("minecraft:pig"), Some(MobKind::Pig));
        assert_eq!(MobKind::from_name("sheep"), Some(MobKind::Sheep));
        assert_eq!(
            MobKind::from_name("minecraft:spider"),
            Some(MobKind::Spider)
        );
        assert_eq!(MobKind::from_name("enderman"), Some(MobKind::Enderman));
        assert_eq!(MobKind::from_name("CHICKEN"), Some(MobKind::Chicken));
        assert_eq!(
            MobKind::from_name("minecraft:rabbit"),
            Some(MobKind::Rabbit)
        );
        // Registre complet 1.20.1 (EntityType.java).
        assert_eq!(
            MobKind::from_name("elder_guardian"),
            Some(MobKind::ElderGuardian)
        );
        assert_eq!(
            MobKind::from_name("minecraft:ender_dragon"),
            Some(MobKind::EnderDragon)
        );
        assert_eq!(MobKind::from_name("mooshroom"), Some(MobKind::Mooshroom));
        assert_eq!(
            MobKind::from_name("zombified_piglin"),
            Some(MobKind::ZombifiedPiglin)
        );
        assert_eq!(MobKind::from_name("snow_golem"), Some(MobKind::SnowGolem));
        assert_eq!(
            MobKind::from_name("trader_llama"),
            Some(MobKind::TraderLlama)
        );
        assert_eq!(MobKind::from_name("camel"), Some(MobKind::Camel));
        assert_eq!(MobKind::from_name("sniffer"), Some(MobKind::Sniffer));
        // Pas d'Armadillo en 1.20.1 (1.21) : seule vérité, EntityType.java.
        assert_eq!(MobKind::from_name("armadillo"), None);
        assert_eq!(MobKind::from_name("dragon"), None);
        assert_eq!(MobKind::from_name("minecraft:item"), None);
    }

    #[test]
    fn registre_complet_79_mobs() {
        // 79 entités dont la classe étend `Mob` dans EntityType.java 1.20.1.
        assert_eq!(MobKind::ALL.len(), 79);
        let mut names: Vec<&str> = MobKind::ALL.iter().map(|k| k.name()).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), 79, "noms officiels uniques");
        assert!(MobKind::ALL
            .iter()
            .all(|k| k.name().starts_with("minecraft:")));
        // Chaque mob est joignable par `from_name` (équivalent EntityType.byString).
        for kind in MobKind::ALL {
            assert_eq!(MobKind::from_name(kind.name()), Some(kind), "{:?}", kind);
            assert_eq!(MobKind::from_name(kind.path()), Some(kind), "{:?}", kind);
        }
    }

    #[test]
    fn dimensions_et_categories_vanilla() {
        // Dimensions demandées par l'étape (AABB Vanilla).
        assert_eq!(
            (MobKind::Zombie.width(), MobKind::Zombie.height()),
            (0.6, 1.95)
        );
        assert_eq!((MobKind::Cow.width(), MobKind::Cow.height()), (0.9, 1.4));
        assert_eq!((MobKind::Pig.width(), MobKind::Pig.height()), (0.9, 0.9));
        assert_eq!(
            (MobKind::Sheep.width(), MobKind::Sheep.height()),
            (0.9, 1.3)
        );
        assert_eq!(
            (MobKind::Creeper.width(), MobKind::Creeper.height()),
            (0.6, 1.7)
        );
        assert_eq!(
            (MobKind::Skeleton.width(), MobKind::Skeleton.height()),
            (0.6, 1.99)
        );
        assert_eq!(
            (MobKind::Spider.width(), MobKind::Spider.height()),
            (1.4, 0.9)
        );
        assert_eq!(
            (MobKind::Enderman.width(), MobKind::Enderman.height()),
            (0.6, 2.9)
        );
        assert_eq!(
            (MobKind::Chicken.width(), MobKind::Chicken.height()),
            (0.4, 0.7)
        );
        assert_eq!(
            (MobKind::Rabbit.width(), MobKind::Rabbit.height()),
            (0.4, 0.5)
        );
        // Dimensions Vanilla ponctuelles du registre complet (EntityType.java).
        assert_eq!(
            (MobKind::EnderDragon.width(), MobKind::EnderDragon.height()),
            (16.0, 8.0)
        );
        assert_eq!(
            (MobKind::Wither.width(), MobKind::Wither.height()),
            (0.9, 3.5)
        );
        assert_eq!(
            (MobKind::Warden.width(), MobKind::Warden.height()),
            (0.9, 2.9)
        );
        assert_eq!(
            (MobKind::Ghast.width(), MobKind::Ghast.height()),
            (4.0, 4.0)
        );
        assert_eq!(
            (MobKind::Camel.width(), MobKind::Camel.height()),
            (1.7, 2.375)
        );
        assert_eq!(
            (MobKind::Sniffer.width(), MobKind::Sniffer.height()),
            (1.9, 1.75)
        );
        assert_eq!(
            (MobKind::Tadpole.width(), MobKind::Tadpole.height()),
            (0.4, 0.3)
        );
        assert_eq!(
            (
                MobKind::WitherSkeleton.width(),
                MobKind::WitherSkeleton.height()
            ),
            (0.7, 2.4)
        );

        // Catégories Vanilla (MobCategory.java) : les 8 valeurs.
        assert!(MobKind::Zombie.is_monster());
        assert!(MobKind::Skeleton.is_monster());
        assert!(MobKind::Creeper.is_monster());
        assert!(MobKind::Spider.is_monster());
        assert!(MobKind::Enderman.is_monster());
        assert!(!MobKind::Cow.is_monster());
        assert_eq!(MobKind::Bat.category(), MobCategory::Ambient);
        assert_eq!(MobKind::Axolotl.category(), MobCategory::Axolotls);
        assert_eq!(
            MobKind::GlowSquid.category(),
            MobCategory::UndergroundWaterCreature
        );
        assert_eq!(MobKind::Dolphin.category(), MobCategory::WaterCreature);
        assert_eq!(MobKind::Cod.category(), MobCategory::WaterAmbient);
        assert_eq!(MobKind::Villager.category(), MobCategory::Misc);
        assert_eq!(MobKind::IronGolem.category(), MobCategory::Misc);
        assert_eq!(MobKind::EnderDragon.category(), MobCategory::Monster);

        // PV et vitesses Vanilla ponctuels (classe du mob, cf. info()).
        assert_eq!(MobKind::Zombie.max_health(), 20.0);
        assert_eq!(MobKind::Sheep.max_health(), 8.0);
        assert_eq!(MobKind::Spider.max_health(), 16.0);
        assert_eq!(MobKind::Enderman.max_health(), 40.0);
        assert_eq!(MobKind::Chicken.max_health(), 4.0);
        assert_eq!(MobKind::Rabbit.max_health(), 3.0);
        assert_eq!(MobKind::Warden.max_health(), 500.0);
        assert_eq!(MobKind::Wither.max_health(), 300.0);
        assert_eq!(MobKind::EnderDragon.max_health(), 200.0);
        assert_eq!(MobKind::IronGolem.max_health(), 100.0);
        assert_eq!(MobKind::Ravager.max_health(), 100.0);
        assert_eq!(MobKind::ElderGuardian.max_health(), 80.0);
        assert_eq!(MobKind::Hoglin.max_health(), 40.0);
        assert_eq!(MobKind::WitherSkeleton.max_health(), 20.0);
        assert_eq!(MobKind::Zombie.speed(), 0.23);
        assert_eq!(MobKind::Skeleton.speed(), 0.25);
        assert_eq!(MobKind::Cow.speed(), 0.2);
        assert_eq!(MobKind::Pig.speed(), 0.25);
        assert_eq!(MobKind::Sheep.speed(), 0.23);
        assert_eq!(MobKind::Warden.speed(), 0.3);
        assert_eq!(MobKind::Wither.speed(), 0.6);
        assert_eq!(MobKind::Camel.speed(), 0.09);
        assert_eq!(MobKind::Piglin.speed(), 0.35);
        assert_eq!(MobKind::Strider.speed(), 0.175);

        // XP (getExperienceReward) : bornes Vanilla.
        assert_eq!(MobKind::Zombie.xp(), (5, 5));
        assert_eq!(MobKind::Cow.xp(), (1, 3));
        assert_eq!(MobKind::Wither.xp(), (50, 50));
        assert_eq!(MobKind::EnderDragon.xp(), (12000, 12000));
        assert_eq!(MobKind::Blaze.xp(), (10, 10));
        assert_eq!(MobKind::Vex.xp(), (3, 3));
        assert_eq!(MobKind::Allay.xp(), (0, 0));
        assert_eq!(MobKind::Villager.xp(), (0, 0));

        // XP créditée sans orbe : borne haute (animaux 3) et taille des slimes.
        assert_eq!(MobKind::Zombie.xp_points(), 5);
        assert_eq!(MobKind::Skeleton.xp_points(), 5);
        assert_eq!(MobKind::Creeper.xp_points(), 5);
        assert_eq!(MobKind::Spider.xp_points(), 5);
        assert_eq!(MobKind::Enderman.xp_points(), 5);
        assert_eq!(MobKind::WitherSkeleton.xp_points(), 5);
        assert_eq!(MobKind::Piglin.xp_points(), 5);
        assert_eq!(MobKind::Hoglin.xp_points(), 5);
        assert_eq!(MobKind::Blaze.xp_points(), 10);
        assert_eq!(MobKind::Evoker.xp_points(), 10);
        assert_eq!(MobKind::ElderGuardian.xp_points(), 10);
        assert_eq!(MobKind::Witch.xp_points(), 5);
        assert_eq!(MobKind::PiglinBrute.xp_points(), 20);
        assert_eq!(MobKind::Ravager.xp_points(), 20);
        assert_eq!(MobKind::Cow.xp_points(), 3, "1 + rand(3) : borne haute");
        assert_eq!(MobKind::Chicken.xp_points(), 3);
        assert_eq!(MobKind::Wither.xp_points(), 50);
        assert_eq!(MobKind::EnderDragon.xp_points(), 12_000);
        assert_eq!(MobKind::Villager.xp_points(), 0);
        assert_eq!(MobKind::WanderingTrader.xp_points(), 0);
        assert_eq!(MobKind::IronGolem.xp_points(), 0);
        assert_eq!(MobKind::Allay.xp_points(), 0);
        // Slime/magma cube : `xpReward = size` (Slime.java:89).
        assert_eq!(MobKind::Slime.xp_points_sized(1), 1);
        assert_eq!(MobKind::Slime.xp_points_sized(4), 4);
        assert_eq!(MobKind::MagmaCube.xp_points_sized(2), 2);
        assert_eq!(MobKind::Zombie.xp_points_sized(4), 5, "size ignorée");

        // Reproductibles (P5c) : animaux AgeableMob ; stériles exclus.
        assert!(MobKind::Cow.is_breedable());
        assert!(MobKind::Pig.is_breedable());
        assert!(MobKind::Sheep.is_breedable());
        assert!(MobKind::Chicken.is_breedable());
        assert!(MobKind::Rabbit.is_breedable());
        assert!(MobKind::Wolf.is_breedable());
        assert!(MobKind::Goat.is_breedable());
        assert!(!MobKind::Zombie.is_breedable());
        assert!(!MobKind::Spider.is_breedable());
        assert!(!MobKind::Enderman.is_breedable());
        assert!(!MobKind::Mule.is_breedable());
        assert!(!MobKind::SkeletonHorse.is_breedable());
        assert!(!MobKind::Villager.is_breedable());

        // Spawn naturel : boss et MISC exclus ; catégories au sol uniquement.
        assert!(MobKind::Zombie.spawns_naturally());
        assert!(MobKind::Cow.spawns_naturally());
        assert!(!MobKind::EnderDragon.spawns_naturally());
        assert!(!MobKind::Wither.spawns_naturally());
        assert!(!MobKind::Villager.spawns_naturally());
        assert!(!MobKind::Bat.spawns_naturally());
        assert!(!MobKind::Squid.spawns_naturally());
        assert!(MobKind::EnderDragon.is_boss() && MobKind::Wither.is_boss());
        assert!(!MobKind::Cow.is_boss());
    }

    #[test]
    fn armor_stand_hors_registre_mob() {
        assert!(is_armor_stand("minecraft:armor_stand"));
        assert!(is_armor_stand("armor_stand"));
        assert!(!is_armor_stand("minecraft:zombie"));
        assert!(MobKind::from_name(ARMOR_STAND_ID).is_none());
        assert_eq!((ARMOR_STAND_WIDTH, ARMOR_STAND_HEIGHT), (0.5, 1.975));
    }

    /// `LivingEntity.canBreatheUnderwater`, `getMaxAirSupply` et
    /// `WaterAnimal` : valeurs Vanilla 1.20.1 par espèce.
    #[test]
    fn air_supply_et_apnee_par_espece() {
        for kind in MobKind::ALL {
            let expected_max = match kind {
                MobKind::Axolotl => 6000,
                MobKind::Dolphin => 4800,
                _ => 300,
            };
            assert_eq!(kind.max_air_supply(), expected_max, "{kind:?}");
        }
        // Mort-vivants (`MobType.UNDEAD`) : pas de noyade.
        for kind in [
            MobKind::Zombie,
            MobKind::Husk,
            MobKind::Drowned,
            MobKind::ZombieVillager,
            MobKind::ZombifiedPiglin,
            MobKind::Skeleton,
            MobKind::Stray,
            MobKind::WitherSkeleton,
            MobKind::SkeletonHorse,
            MobKind::ZombieHorse,
            MobKind::Phantom,
            MobKind::Zoglin,
            MobKind::Wither,
        ] {
            assert!(kind.can_breathe_underwater(), "mort-vivant {kind:?}");
        }
        // Créatures aquatiques et surcharges `true`.
        for kind in [
            MobKind::Axolotl,
            MobKind::Cod,
            MobKind::ElderGuardian,
            MobKind::Frog,
            MobKind::GlowSquid,
            MobKind::Guardian,
            MobKind::Pufferfish,
            MobKind::Salmon,
            MobKind::Squid,
            MobKind::Tadpole,
            MobKind::TropicalFish,
            MobKind::Turtle,
        ] {
            assert!(kind.can_breathe_underwater(), "{kind:?}");
        }
        // Dauphin : étend WaterAnimal mais `canBreatheUnderwater = false`.
        assert!(!MobKind::Dolphin.can_breathe_underwater());
        assert!(!MobKind::Dolphin.is_water_animal());
        // Terrestres : apnée normale.
        for kind in [
            MobKind::Cow,
            MobKind::Pig,
            MobKind::Sheep,
            MobKind::Villager,
            MobKind::IronGolem,
            MobKind::Blaze,
            MobKind::Enderman,
        ] {
            assert!(!kind.can_breathe_underwater(), "{kind:?}");
        }
        // `WaterAnimal` : poissons, calmars, têtard (asphyxie hors de l'eau).
        for kind in [
            MobKind::Cod,
            MobKind::GlowSquid,
            MobKind::Pufferfish,
            MobKind::Salmon,
            MobKind::Squid,
            MobKind::Tadpole,
            MobKind::TropicalFish,
        ] {
            assert!(kind.is_water_animal(), "{kind:?}");
        }
        for kind in [
            MobKind::Dolphin,
            MobKind::Axolotl,
            MobKind::Turtle,
            MobKind::Guardian,
            MobKind::Frog,
        ] {
            assert!(!kind.is_water_animal(), "{kind:?}");
        }
    }

    #[test]
    fn display_name_utilise_lang_ou_repli() {
        // `minecraft_data` peut ne pas être chargé : le repli anglais reste
        // toujours disponible et c'est aussi ce que renvoie `language.json`.
        assert_eq!(MobKind::Zombie.display_name(), "Zombie");
        assert_eq!(MobKind::Cow.display_name(), "Cow");
        assert_eq!(MobKind::Pig.display_name(), "Pig");
        assert_eq!(MobKind::ZombifiedPiglin.display_name(), "Zombified Piglin");
        assert_eq!(MobKind::ElderGuardian.display_name(), "Elder Guardian");
    }
}
