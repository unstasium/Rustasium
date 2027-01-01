// entity/spawn.rs — Apparition et disparition naturelles des mobs (P5a, P5d).
//
// Port structuré de `NaturalSpawner` (1.20.1) :
//
//   - **caps Vanilla par catégorie** (`MobCategory.getMaxInstancesPerChunk`,
//     `MobCategory.java:7-14`) : 70 monstres, 10 créatures, 15 ambiants,
//     5 axolotls, 5 créatures aquatiques souterraines, 5 créatures aquatiques,
//     20 ambiants aquatiques, `MISC` = −1 → cap 0 ; formule Vanilla exacte
//     `max × chunks spawnables / 289` (`NaturalSpawner.MAGIC_NUMBER`,
//     `SpawnState.canSpawnForCategory`) avec `chunks spawnables` = 289 pour un
//     joueur unique (`FixedPlayerDistanceChunkTracker(8)` : 17×17 chunks) ;
//     `category_counts` = `SpawnState.mobCategoryCounts` (`afterSpawn`,
//     `NaturalSpawner.java:463-482`), qui **exclut** les mobs persistants /
//     `requiresCustomPersistence` (`NaturalSpawner.createState`) ;
//   - **`LocalMobCapCalculator`** (`LocalMobCapCalculator.java`) : plafond local
//     par joueur (`canSpawn` : compteur < `getMaxInstancesPerChunk`) limité
//     aux chunks dont le centre `(cx·16+8, cz·16+8)` est à moins de 128 blocs
//     du joueur (`ChunkMap.euclideanDistanceSquared < 16384`) ; les compteurs
//     initiaux intègrent les mobs existants non persistants et chaque
//     apparition incrémente `addMob(chunk, catégorie)` ;
//   - **algorithme** (`NaturalSpawner.spawnForChunk` → `spawnCategoryForChunk`
//     → `spawnCategoryForPosition`, `NaturalSpawner.java:102-195`) : par cycle
//     (1 s), chaque catégorie de spawn (`SPAWNING_CATEGORIES`, `MISC` exclue)
//     est traitée indépendamment ; une position de départ est tirée par
//     **section 16³** (`getRandomPosWithin`, `NaturalSpawner.java:273-280` :
//     x/z dans une colonne 16×16 à 24-48 blocs du joueur, y uniforme entre le
//     fond et la surface + 1) ; à partir de là, 3 tentatives de marche
//     aléatoire (±6 en x/z), groupe de `SpawnerData.minCount..=maxCount`
//     (`MobSpawnSettings.SpawnerData`), plafond `getMaxSpawnClusterSize`
//     (`Mob.java:819-821`) ; les mobs apparaissent autour de la position de
//     départ, jamais à moins de 24 blocs du joueur (`isRightDistanceToPlayer`,
//     `NaturalSpawner.java:197-205`) ;
//   - **table de spawn par biome** : `Biome.getMobSettings().getMobs(cat)`
//     (`MobSpawnSettings`) lue directement dans `spawners` des JSON
//     `worldgen/biome/*.json` (données `OverworldBiomes`/`NetherBiomes`),
//     avec repli sur une **table de référence par mob** (`spawn_profile`)
//     quand les données worldgen ne sont pas disponibles ;
//   - **table par mob** (`spawn_profile`) : groupe/poids de référence,
//     catégorie de spawn (l'ocelot est dans `monster` du `jungle.json` —
//     quirk Vanilla), placement (`SpawnPlacements.Type`,
//     `SpawnPlacements.java:67-140`), contrainte de lumière, bloc porteur
//     (`*Entity.checkSpawnRules`) et taille de cluster ;
//   - **checkSpawnRules simplifiés** : `placement_ok` (`isSpawnPositionOk`,
//     `NaturalSpawner.java:296-321` : sol porteur + pieds/tête libres + AABB
//     sans collision), `light_rule_ok` (`Monster.java:81-102`,
//     `Animal.java:103-109`, `Bat.java:199-213`, `GlowSquid.java:88-90`,
//     `Husk.java:24-26`, `Stray.java:24-32`), `biome_allows` ;
//   - **désépawn** (`Mob.check_despawn` dans `entity::mob`, appelé avant le
//     tick de chaque mob dans `app::mobs`) : port de `Mob.checkDespawn`
//     (`Mob.java:690-715`) — distance de catégorie (128 blocs, 64 pour les
//     ambiants aquatiques `MobCategory.getDespawnDistance`, `noDespawnDistance`
//     32), `removeWhenFarAway` par espèce (animaux, villageois, golems,
//     allays, shulkers, gardien…), `noActionTime > 600` → tirage 1/800 par
//     tick (PRNG du mob), persistance (`PersistenceRequired`,
//     `requiresCustomPersistence` : passager, enderman porteur de bloc,
//     poisson/axolotl sorti d'un seau, raider en raid), `shouldDespawnInPeaceful`
//     (monstres, ghast, phantom, wither, slimes non nuls ; exceptions Piglin,
//     Hoglin, Shulker, EnderDragon) et surcharges `WitherBoss`/`EnderDragon`.
//     Écarts documentés : les mobs à UUID Java restent protégés (politique
//     d'import), le jockey poulet n'est pas engendré par `Chicken` (déjà
//     géré par `Zombie.finalizeSpawn`) ; les patrouilles sont engendrées par
//     `world::custom_spawners::PatrolSpawner` et `removeWhenFarAway` utilise
//     `Mob::patrolling` comme Vanilla.
//
// Simplifications documentées :
//   - **moteur de lumière réel** : les règles `checkSpawnRules` lisent la
//     lumière packée du chunk (`World::get_light_world` : skylight + blocklight)
//     comme Vanilla (`Monster.isDarkEnoughToSpawn`, `Animal.isBrightEnoughToSpawn`,
//     `Bat.checkBatSpawnRules`, `GlowSquid.checkGlowSquideSpawnRules`,
//     `Husk`/`Stray.checkSpawnRules`). `SpawnEnv` porte la difficulté du monde
//     (Paix → aucun monstre), `Level.skyDarken` (0..11, calculé depuis
//     `world_time` et les niveaux pluie/orage comme `Level.updateSkyBrightness`)
//     et le niveau d'orage (`getThunderLevel(1.0)` > 0,9 → `getMaxLocalRawBrightness(pos, 10)`
//     pour les monstres). Règles de dimension (`DimensionType.MonsterSettings`) :
//     Overworld/End `block_light_limit = 0`, test `uniform 0..=7` ; Nether
//     `block_light_limit = 15`, test constant `7`. Un chunk non chargé rend
//     `FULL_SKY` (contrat de `World::get_light_world`, documenté) ;
//   - **surcharges de structures** (`spawn_overrides`) : `getMobsAt` consulte
//     les starts référencés par le chunk (`structure_starts_for_chunk`) et
//     applique la surcharge de la catégorie (`fortress` monster : blaze,
//     zombified_piglin, wither_skeleton, skeleton, magma_cube ;
//     `monument` guardian ; `pillager_outpost` pillager ; `swamp_hut`
//     cat/witch ; listes vides de `ancient_city`/`monument`) avec
//     `bounding_box = piece` ou `full` (bornes worldgen converties en
//     coordonnées Vanilla). Profils de placement/lumière de secours portés
//     par [`structure_spawn_profile`] (WitherSkeleton, Guardian,
//     ElderGuardian, Pillager, Cat) ; ordre des structures déterministe
//     (ordre des starts) au lieu du `HashMap` Java non ordonné ;
//   - **`mobSpawnCost`** : `spawn_costs` des biomes (`energy_budget`,
//     `charge`) + `PotentialCalculator` de `NaturalSpawner.SpawnState` :
//     charges initiales des mobs existants non persistants, test
//     `énergie <= budget` avant chaque apparition, ajout de la charge après ;
//     `LocalMobCapCalculator` (plafond local par chunk) est porté par
//     [`LocalMobCapCalculator`] et intégré à [`SpawnState`] ;
//   - **règles d'espèce fidèles** : `Slime.checkSlimeSpawnRules` (marais et
//     mangrove la nuit entre y 50 et 70 avec `moonBrightness` et lumière ≤
//     `nextInt(8)` ; chunks slime `seedSlimeChunk(graine, x, z,
//     987234911)` à `y < 40`), `WaterAnimal.checkSurfaceWaterAnimalSpawnRules`
//     (profondeur `sea_level − 13 ..= sea_level`, eau dessous et au-dessus),
//     `TropicalFish.checkTropicalFishSpawnRules` (lush caves à toute hauteur),
//     `Drowned.checkDrownedSpawnRules` (`nextInt(15)` en rivière
//     `#more_frequent_drowned_spawns`, sinon `nextInt(40)` et
//     `y < sea_level − 5`), `Guardian.checkGuardianSpawnRules`
//     (`nextInt(20) == 0` ou ciel caché sous l'eau), `Turtle`
//     (`y < sea_level + 4`), `Ocelot` (`nextInt(3) != 0`) ;
//   - **`finalizeSpawn` naturel** : `SpawnGroupData` par tentative de marche
//     (`AgeableMob.AgeableMobGroupData` : 5 % de bébé à partir du 2ᵉ membre,
//     `RabbitGroupData` 100 %, `Panda` 20 %, `Ocelot`/`PolarBear` 100 %,
//     `Parrot`/`FoxGroupData` sans bébé aléatoire, renard bébé à partir du
//     3ᵉ membre), variantes (lapin par biome, renard, grenouille, perroquet,
//     gènes de panda, couleur de mouton `getRandomSheepColor`), taille des
//     slimes/magma cubes (`Slime.finalizeSpawn` : `nextInt(3)` + bonus de
//     difficulté locale), coquille de nautile du noyé et armes/armures de
//     `apply_spawn_equipment` via `Mob::new` (arc `AbstractSkeleton`,
//     épée en pierre `WitherSkeleton`), `Zombie.finalizeSpawn`
//     (`ZombieGroupData` bébé 5 % partagé, `canPickUpLoot` 55 % × special,
//     `canBreakDoors` 10 % × special, jockeys poulet 5 % sur poule existante
//     ou nouvelle poule avec `IsChickenJockey`) et `Spider.finalizeSpawn`
//     (squelette cavalier 1 %, `SpiderEffectsGroupData` vitesse/force/
//     régénération/invisibilité en Hard 10 % × special, partagé).
//     Équipement et attributs de spawn complétés : `Mob.populateDefaultEquipmentSlots`
//     (armure aléatoire en cuir/or/mailles/fer/diamant, ordre des emplacements
//     `feet`→`head`), arme de `Zombie` (épée/pelle en fer), épée en or de
//     `ZombifiedPiglin`, `Mob.populateDefaultEquipmentEnchantments` (arme puis
//     armure, niveau `5 + special × nextInt(18)`), `Zombie.handleAttributes`
//     (base de renforts, recul `nextDouble × 0,05`, portée ×suivie, chef
//     renforts/santé/portes) et tête d'Halloween (`Zombie`/`AbstractSkeleton`,
//     31/10, 25 %, lanterne 10 %, drop 0). `AbstractSkeleton.finalizeSpawn` est
//     désormais exécuté (armure commune, enchantements, `canPickUpLoot`,
//     Halloween ; `WitherSkeleton` sans armure ni enchantement). Écarts
//     documentés : date d'Halloween en UTC (contre date locale Java) ; UUID
//     des modificateurs d'attributs fixes au lieu d'aléatoires ; `apply_spawn_equipment`
//     de `Mob::new` reste appelé avant `finalizeSpawn` (tirage de l'arme du
//     noyé/arc du squelette à la construction plutôt qu'à la finition).
//   - **règles de biome minimales** (`BiomeRule::Only`, ensembles exacts de
//     clés issues des JSON) ; sans données worldgen le filtre est désactivé ;
//     blocs alternatifs des ours polaires ignorés ; `REDUCED_WATER_AMBIENT_SPAWNS`
//     (98 % de refus en rivière, `NaturalSpawner.java:251-254`) est appliqué ;
//   - **placement aquatique** : l'eau aux pieds et l'absence de « redstone
//     conductor » au-dessus restent vérifiées par `placement_ok` ; les
//     règles de profondeur/eau environnante sont dans `light_check_ok` ;
//   - les tags de blocs Vanilla sont approchés par les blocs disponibles du
//     registre moteur (`GroundRule`) : podzol, terre stérile, mycélium, argile,
//     poudreuse et glace sont absents → replis documentés (`Solid`,
//     `GrassSnow`, `StoneSnow`…) ;
//   - **écarts lumineux documentés** : `Bat.checkBatSpawnRules` ignore le bonus
//     Halloween (`j = 4` fixe) ; `Stray.checkStraySpawnRules` vérifie le ciel
//     au sommet de la colonne de poudreuse au lieu de la position exacte de la
//     boucle Vanilla ; `get_light_world` hors chunk chargé = `FULL_SKY` ;
//   - l'aléatoire vient du RNG du monde (`App::rng`) : cycles déterministes.
//
// Outil de test : `autoplay_mobs` fait apparaître 3 mobs devant le spawn quand
// `MC_AUTOPLAY` est défini (cf. `app`), sans effet hors de ce mode.

use cgmath::{InnerSpace, Point3, Vector3};
use serde_json::Value;

use crate::physics::collision::is_passable;
use crate::world::chunk::{
    Chunk, BLOCK_AIR, BLOCK_DIRT, BLOCK_GRASS_BLOCK, BLOCK_LAVA, BLOCK_SAND, BLOCK_SNOW,
    BLOCK_SNOW_BLOCK, BLOCK_STONE, BLOCK_WATER, CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z,
};
use crate::world::gen::rng::LegacyRandomSource;
use crate::world::gen::biome::Biome;
use crate::world::gen::dimension::Dimension;
use crate::world::world::World;

use super::mob::{Mob, PandaGene};
use super::registry::{MobCategory, MobKind};
use super::{rand01, rand_int};
use crate::render::entity::variants::{
    FoxVariant, ParrotVariant, RabbitVariant, SheepColor,
};
use super::drops::FrogVariant;

/// `Frog.finalizeSpawn` (Frog.java:230-238) : variante selon les tags de
/// biome `spawns_cold_variant_frogs` et `spawns_warm_variant_frogs`, sinon
/// tempérée. Repli statique reprenant exactement les valeurs 1.20.1 des tags
/// (tags imbriqués `#is_end`, `#is_jungle`, `#is_savanna`, `#is_nether`,
/// `#is_badlands` dépliés) quand le générateur n'est pas disponible.
/// `Fox.Type.byBiome` (Fox.java:1388-1390) : `SPAWNS_SNOW_FOXES` (10 biomes
/// 1.20.1) → renard des neiges, sinon renard roux. Repli statique du tag
/// `worldgen/tags/worldgen/biome/spawns_snow_foxes.json` quand le générateur
/// n'est pas disponible.
pub fn fox_variant_for_biome(biome_key: &str) -> FoxVariant {
    const SNOW: &[&str] = &[
        "minecraft:snowy_plains",
        "minecraft:ice_spikes",
        "minecraft:frozen_ocean",
        "minecraft:snowy_taiga",
        "minecraft:frozen_river",
        "minecraft:snowy_beach",
        "minecraft:frozen_peaks",
        "minecraft:jagged_peaks",
        "minecraft:snowy_slopes",
        "minecraft:grove",
    ];
    if SNOW.contains(&biome_key) {
        FoxVariant::Snow
    } else {
        FoxVariant::Red
    }
}

pub fn frog_variant_for_biome(biome_key: &str) -> FrogVariant {
    const COLD: &[&str] = &[
        "minecraft:snowy_plains",
        "minecraft:ice_spikes",
        "minecraft:frozen_peaks",
        "minecraft:jagged_peaks",
        "minecraft:snowy_slopes",
        "minecraft:frozen_ocean",
        "minecraft:deep_frozen_ocean",
        "minecraft:grove",
        "minecraft:deep_dark",
        "minecraft:frozen_river",
        "minecraft:snowy_taiga",
        "minecraft:snowy_beach",
        // #minecraft:is_end
        "minecraft:the_end",
        "minecraft:end_highlands",
        "minecraft:end_midlands",
        "minecraft:small_end_islands",
        "minecraft:end_barrens",
    ];
    const WARM: &[&str] = &[
        "minecraft:desert",
        "minecraft:warm_ocean",
        // #minecraft:is_jungle
        "minecraft:bamboo_jungle",
        "minecraft:jungle",
        "minecraft:sparse_jungle",
        // #minecraft:is_savanna
        "minecraft:savanna",
        "minecraft:savanna_plateau",
        "minecraft:windswept_savanna",
        // #minecraft:is_nether
        "minecraft:nether_wastes",
        "minecraft:soul_sand_valley",
        "minecraft:crimson_forest",
        "minecraft:warped_forest",
        "minecraft:basalt_deltas",
        // #minecraft:is_badlands
        "minecraft:badlands",
        "minecraft:eroded_badlands",
        "minecraft:wooded_badlands",
        "minecraft:mangrove_swamp",
    ];
    if COLD.contains(&biome_key) {
        FrogVariant::Cold
    } else if WARM.contains(&biome_key) {
        FrogVariant::Warm
    } else {
        FrogVariant::Temperate
    }
}

/// Variante de grenouille au point bloc d'un `World` : interroge les tags de
/// biome du générateur (les vrais JSON, tags imbriqués résolus), avec repli
/// sur [`frog_variant_for_biome`] si le générateur n'est pas disponible.
pub fn frog_variant_at_world(world: &World, pos: Vector3<f32>) -> FrogVariant {
    let x = pos.x.floor() as i32;
    let y = pos.y.floor() as i32;
    let z = pos.z.floor() as i32;
    let seed = world.generator.seed() as i64;
    let dim = world.dimension;
    let tagged: Option<FrogVariant> = crate::world::gen::with_world_gen_dim(seed, dim, |g| {
        let id = g.biome_at(x, y + g.settings.min_y, z);
        if g.structures.biome_tags.get("spawns_cold_variant_frogs").contains(&id) {
            Some(FrogVariant::Cold)
        } else if g
            .structures
            .biome_tags
            .get("spawns_warm_variant_frogs")
            .contains(&id)
        {
            Some(FrogVariant::Warm)
        } else {
            Some(FrogVariant::Temperate)
        }
    })
    .flatten();
    if let Some(v) = tagged {
        return v;
    }
    match biome_key_at(world, x, y, z) {
        Some(key) => frog_variant_for_biome(key),
        None => FrogVariant::Temperate,
    }
}

/// `Rabbit.getRandomRabbitVariant` (Rabbit.java:372-382) : `nextInt(100)`
/// puis variante selon les tags de biome `spawns_white_rabbits` (10 biomes
/// enneigés/glacés) et `spawns_gold_rabbits` (`minecraft:desert`).
pub fn rabbit_variant_for_biome(biome_key: &str, rng: &mut u32) -> RabbitVariant {
    const WHITE_RABBIT_BIOMES: &[&str] = &[
        "minecraft:snowy_plains",
        "minecraft:ice_spikes",
        "minecraft:frozen_ocean",
        "minecraft:snowy_taiga",
        "minecraft:frozen_river",
        "minecraft:snowy_beach",
        "minecraft:frozen_peaks",
        "minecraft:jagged_peaks",
        "minecraft:snowy_slopes",
        "minecraft:grove",
    ];
    let i = rand_int(rng, 100);
    if WHITE_RABBIT_BIOMES.contains(&biome_key) {
        if i < 80 {
            RabbitVariant::White
        } else {
            RabbitVariant::WhiteSplotched
        }
    } else if biome_key == "minecraft:desert" {
        RabbitVariant::Gold
    } else if i < 50 {
        RabbitVariant::Brown
    } else if i < 90 {
        RabbitVariant::Salt
    } else {
        RabbitVariant::Black
    }
}

/// Plafond Vanilla : monstres par joueur (70).
pub const MONSTER_CAP_PER_PLAYER: usize = 70;
/// Plafond Vanilla : créatures par joueur (10).
pub const CREATURE_CAP_PER_PLAYER: usize = 10;
/// Plafond Vanilla : ambiants par joueur (15).
pub const AMBIENT_CAP_PER_PLAYER: usize = 15;
/// Plafond Vanilla : axolotls par joueur (5).
pub const AXOLOTL_CAP_PER_PLAYER: usize = 5;
/// Plafond Vanilla : créatures aquatiques souterraines par joueur (5).
pub const UNDERGROUND_WATER_CREATURE_CAP_PER_PLAYER: usize = 5;
/// Plafond Vanilla : créatures aquatiques par joueur (5).
pub const WATER_CREATURE_CAP_PER_PLAYER: usize = 5;
/// Plafond Vanilla : ambiants aquatiques par joueur (20).
pub const WATER_AMBIENT_CAP_PER_PLAYER: usize = 20;
/// Un cycle de spawn par seconde (20 ticks).
pub const SPAWN_INTERVAL_TICKS: i32 = 20;
/// Sections de 16³ tirées par cycle et par catégorie. Vanilla
/// (`NaturalSpawner.spawnForChunk`) tente 3 positions par chunk **et par
/// tick** sur tous les chunks simulés (jusqu'à 289) ; le moteur échantillonne
/// 16 sections par seconde pour rester léger.
pub const SPAWN_ATTEMPTS_PER_CYCLE: u32 = 16;
/// Rayon de spawn minimal autour du joueur (blocs) — Vanilla 24
/// (`isRightDistanceToPlayerAndSpawnPoint` : 576).
pub const SPAWN_MIN_DISTANCE: f32 = 24.0;
/// Rayon de spawn maximal autour du joueur (blocs).
pub const SPAWN_MAX_DISTANCE: f32 = 48.0;
/// Distance de désépawn de référence (`MobCategory.getDespawnDistance` des
/// catégories courantes, 128 blocs) — réutilisée par les projectiles.
pub const DESPAWN_DISTANCE: f32 = 128.0;
/// `NaturalSpawner.MAGIC_NUMBER` (`17²`) : diviseur de la formule
/// `maxInstancesPerChunk × spawnableChunkCount / 289`.
pub const MAGIC_NUMBER: usize = 289;
/// `NaturalSpawner.SPAWN_DISTANCE_BLOCK` : rayon de proximité joueur/chunk
/// pour le spawn et `LocalMobCapCalculator` (`128² = 16384`).
pub const SPAWN_DISTANCE_BLOCK: f64 = 128.0;
/// Rayon de blocs autour du point de spawn du monde où aucune apparition
/// naturelle n'est permise (`isRightDistanceToPlayerAndSpawnPoint`, 24 blocs).
pub const WORLD_SPAWN_EXCLUSION_RADIUS: f64 = 24.0;
/// Nombre de chunks spawnables pour un joueur unique
/// (`DistanceManager.FixedPlayerDistanceChunkTracker(8)` : 17×17).
pub const NATURAL_SPAWN_CHUNK_COUNT: usize = 289;
/// Niveau de la mer en y **local** du moteur : Vanilla 63 + 64 (le moteur
/// indexe les chunks de 0 à 383, `min_y` = −64).
pub const SEA_LEVEL: i32 = 127;

/// Catégories de spawn (`NaturalSpawner.SPAWNING_CATEGORIES` : `MISC` exclue).
pub const SPAWNING_CATEGORIES: [MobCategory; 7] = [
    MobCategory::Monster,
    MobCategory::Creature,
    MobCategory::Ambient,
    MobCategory::Axolotls,
    MobCategory::UndergroundWaterCreature,
    MobCategory::WaterCreature,
    MobCategory::WaterAmbient,
];

/// Les 8 catégories Vanilla (`MobCategory.values()`).
const ALL_CATEGORIES: [MobCategory; 8] = [
    MobCategory::Monster,
    MobCategory::Creature,
    MobCategory::Ambient,
    MobCategory::Axolotls,
    MobCategory::UndergroundWaterCreature,
    MobCategory::WaterCreature,
    MobCategory::WaterAmbient,
    MobCategory::Misc,
];

/// Index d'une catégorie dans les tableaux de comptage.
fn category_index(category: MobCategory) -> usize {
    match category {
        MobCategory::Monster => 0,
        MobCategory::Creature => 1,
        MobCategory::Ambient => 2,
        MobCategory::Axolotls => 3,
        MobCategory::UndergroundWaterCreature => 4,
        MobCategory::WaterCreature => 5,
        MobCategory::WaterAmbient => 6,
        MobCategory::Misc => 7,
    }
}

/// Nom sérialisé d'une catégorie (`MobCategory.getSerializedName`), clé des
/// `spawners` des JSON de biome (`monster`, `water_ambient`…).
pub fn category_name(category: MobCategory) -> &'static str {
    match category {
        MobCategory::Monster => "monster",
        MobCategory::Creature => "creature",
        MobCategory::Ambient => "ambient",
        MobCategory::Axolotls => "axolotls",
        MobCategory::UndergroundWaterCreature => "underground_water_creature",
        MobCategory::WaterCreature => "water_creature",
        MobCategory::WaterAmbient => "water_ambient",
        MobCategory::Misc => "misc",
    }
}

/// Plafond de population d'une catégorie (`MobCategory.getMaxInstancesPerChunk`,
/// `MobCategory.java:7-14` ; `MISC` = −1 → cap 0, jamais de spawn naturel).
pub fn category_cap(category: MobCategory) -> usize {
    match category {
        MobCategory::Monster => MONSTER_CAP_PER_PLAYER,
        MobCategory::Creature => CREATURE_CAP_PER_PLAYER,
        MobCategory::Ambient => AMBIENT_CAP_PER_PLAYER,
        MobCategory::Axolotls => AXOLOTL_CAP_PER_PLAYER,
        MobCategory::UndergroundWaterCreature => UNDERGROUND_WATER_CREATURE_CAP_PER_PLAYER,
        MobCategory::WaterCreature => WATER_CREATURE_CAP_PER_PLAYER,
        MobCategory::WaterAmbient => WATER_AMBIENT_CAP_PER_PLAYER,
        MobCategory::Misc => 0,
    }
}

/// Nombre de mobs vivants d'une catégorie (tous, persistants compris).
pub fn count_category(mobs: &[Mob], category: MobCategory) -> usize {
    mobs.iter()
        .filter(|m| m.kind.category() == category)
        .count()
}

/// Vrai si un mob entre dans les compteurs de spawn Vanilla
/// (`NaturalSpawner.createState` : ni persistant, ni
/// `requiresCustomPersistence`, ni `MISC`).
fn counts_towards_spawn_cap(mob: &Mob) -> bool {
    !(mob.persistence_required || mob.requires_custom_persistence())
        && mob.kind.category() != MobCategory::Misc
}

/// Comptage des 8 catégories (`SpawnState.mobCategoryCounts`) : indexé par
/// [`category_index`], en excluant les mobs persistants et
/// `requiresCustomPersistence` comme `NaturalSpawner.createState`. Le moteur
/// ne conserve pas d'état entre les cycles, les compteurs sont reconstruits à
/// chaque cycle (même résultat).
pub fn category_counts(mobs: &[Mob]) -> [usize; 8] {
    let mut counts = [0usize; 8];
    for mob in mobs {
        if !counts_towards_spawn_cap(mob) {
            continue;
        }
        counts[category_index(mob.kind.category())] += 1;
    }
    counts
}

/// `ChunkMap.euclideanDistanceSquared(ChunkPos, player)` : distance au carré
/// entre le centre du chunk (`cx·16+8, cz·16+8`) et la position du joueur.
pub fn chunk_player_distance_sqr(chunk_x: i32, chunk_z: i32, player: Vector3<f32>) -> f64 {
    let cx = (chunk_x * 16 + 8) as f64;
    let cz = (chunk_z * 16 + 8) as f64;
    let dx = cx - player.x as f64;
    let dz = cz - player.z as f64;
    dx * dx + dz * dz
}

/// `ChunkMap.playerIsCloseEnoughForSpawning` : le joueur est à moins de 128
/// blocs du centre du chunk.
pub fn player_close_enough_for_spawn(chunk_x: i32, chunk_z: i32, player: Vector3<f32>) -> bool {
    chunk_player_distance_sqr(chunk_x, chunk_z, player)
        < SPAWN_DISTANCE_BLOCK * SPAWN_DISTANCE_BLOCK
}

/// `LocalMobCapCalculator` (joueur unique local) : compteurs par catégorie
/// des mobs apparus / existants dans les chunks à moins de 128 blocs du
/// joueur. `canSpawn` refuse une catégorie au plafond
/// `getMaxInstancesPerChunk`, ou un chunk sans joueur proche.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LocalMobCapCalculator {
    counts: [usize; 8],
}

impl LocalMobCapCalculator {
    /// `NaturalSpawner.createState` : compte les mobs existants non
    /// persistants dont le chunk est proche du joueur.
    pub fn new(mobs: &[Mob], player: Vector3<f32>) -> Self {
        let mut calc = Self::default();
        for mob in mobs {
            if !counts_towards_spawn_cap(mob) {
                continue;
            }
            let cx = mob.position.x.floor() as i32 >> 4;
            let cz = mob.position.z.floor() as i32 >> 4;
            calc.add_mob(cx, cz, mob.kind.category(), player);
        }
        calc
    }

    /// `LocalMobCapCalculator.addMob` : n'incrémente que si un joueur est à
    /// proximité du chunk (un seul joueur local ici).
    pub fn add_mob(
        &mut self,
        chunk_x: i32,
        chunk_z: i32,
        category: MobCategory,
        player: Vector3<f32>,
    ) {
        if player_close_enough_for_spawn(chunk_x, chunk_z, player) {
            self.counts[category_index(category)] += 1;
        }
    }

    /// `LocalMobCapCalculator.canSpawn` : vrai si un joueur proche existe et
    /// que son compteur de la catégorie reste sous
    /// `getMaxInstancesPerChunk`.
    pub fn can_spawn(
        &self,
        category: MobCategory,
        chunk_x: i32,
        chunk_z: i32,
        player: Vector3<f32>,
    ) -> bool {
        if !player_close_enough_for_spawn(chunk_x, chunk_z, player) {
            return false;
        }
        let max = category.max_instances_per_chunk();
        if max <= 0 {
            return false;
        }
        self.counts[category_index(category)] < max as usize
    }

    /// Compteur local d'une catégorie (diagnostic/tests).
    pub fn count(&self, category: MobCategory) -> usize {
        self.counts[category_index(category)]
    }
}

/// `NaturalSpawner.SpawnState` : compteurs par catégorie, potentiel de coût
/// de spawn, plafond local et nombre de chunks spawnables.
#[derive(Clone, Debug)]
pub struct SpawnState {
    spawnable_chunk_count: usize,
    counts: [usize; 8],
    local: LocalMobCapCalculator,
}

impl SpawnState {
    /// `NaturalSpawner.createState` : compteurs et charges des mobs existants
    /// non persistants + `LocalMobCapCalculator`.
    pub fn new(mobs: &[Mob], player: Vector3<f32>, spawnable_chunk_count: usize) -> Self {
        Self {
            spawnable_chunk_count,
            counts: category_counts(mobs),
            local: LocalMobCapCalculator::new(mobs, player),
        }
    }

    /// `SpawnState.canSpawnForCategory` : plafond global
    /// `max × spawnableChunkCount / 289` puis plafond local par joueur.
    pub fn can_spawn_for_category(
        &self,
        category: MobCategory,
        chunk_x: i32,
        chunk_z: i32,
        player: Vector3<f32>,
    ) -> bool {
        let max = category.max_instances_per_chunk().max(0) as usize;
        let limit = max * self.spawnable_chunk_count / MAGIC_NUMBER;
        if self.count(category) >= limit {
            return false;
        }
        self.local.can_spawn(category, chunk_x, chunk_z, player)
    }

    /// Plafond global effectif d'une catégorie pour ce cycle.
    pub fn category_limit(&self, category: MobCategory) -> usize {
        let max = category.max_instances_per_chunk().max(0) as usize;
        max * self.spawnable_chunk_count / MAGIC_NUMBER
    }

    /// Compteur global courant d'une catégorie.
    pub fn count(&self, category: MobCategory) -> usize {
        self.counts[category_index(category)]
    }

    /// `SpawnState.afterSpawn` : incrémente le compteur global et local du
    /// chunk d'apparition.
    pub fn after_spawn(
        &mut self,
        category: MobCategory,
        x: i32,
        z: i32,
        player: Vector3<f32>,
    ) {
        if category == MobCategory::Misc {
            return;
        }
        self.counts[category_index(category)] += 1;
        self.local.add_mob(x >> 4, z >> 4, category, player);
    }
}

/// Options d'un cycle de spawn naturel (extensions Vanilla câblées par l'app).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpawnOptions {
    /// Nombre de chunks spawnables pour le plafond global (289 pour un joueur
    /// unique avec `FixedPlayerDistanceChunkTracker(8)`).
    pub spawnable_chunk_count: usize,
    /// Point de spawn du monde (`ServerLevel.getSharedSpawnPos`) : aucune
    /// apparition naturelle à moins de 24 blocs (`closerToCenterThan`).
    pub spawn_origin: Option<[f64; 3]>,
}

impl Default for SpawnOptions {
    fn default() -> Self {
        Self {
            spawnable_chunk_count: NATURAL_SPAWN_CHUNK_COUNT,
            spawn_origin: None,
        }
    }
}

/// `NaturalSpawner.isRightDistanceToPlayerAndSpawnPoint` : distance joueur
/// strictement supérieure à 24 blocs et point hors du rayon de 24 blocs du
/// point de spawn du monde.
pub fn is_right_distance_to_player_and_spawn_point(
    player_dist_sqr: f64,
    pos: (i32, i32, i32),
    spawn_origin: Option<[f64; 3]>,
) -> bool {
    if player_dist_sqr <= (SPAWN_MIN_DISTANCE as f64) * (SPAWN_MIN_DISTANCE as f64) {
        return false;
    }
    if let Some([sx, sy, sz]) = spawn_origin {
        let dx = sx - (pos.0 as f64 + 0.5);
        let dy = sy - pos.1 as f64;
        let dz = sz - (pos.2 as f64 + 0.5);
        if dx * dx + dy * dy + dz * dz < WORLD_SPAWN_EXCLUSION_RADIUS * WORLD_SPAWN_EXCLUSION_RADIUS {
            return false;
        }
    }
    true
}

// ─────────────────────────────────────────────────────────────────────────────
// Table par mob (`SpawnPlacements` + `*Entity.checkSpawnRules`)
// ─────────────────────────────────────────────────────────────────────────────

/// Placement de spawn (`SpawnPlacements.Type`). `NO_RESTRICTIONS` (renard,
/// panda, évocateur…) est replié sur `OnGround` + leur règle de bloc : les
/// seuls mobs `NO_RESTRICTIONS` du spawn naturel (`Fox`, `Panda`) vérifient de
/// toute façon un tag de bloc dans leur prédicat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpawnPlacement {
    /// `ON_GROUND` : sol porteur sous les pieds, pieds/tête libres.
    OnGround,
    /// `IN_WATER` : bloc d'eau aux pieds, pas de solide au-dessus.
    InWater,
    /// `IN_LAVA` : bloc de lave aux pieds (strider).
    InLava,
}

/// Contrainte de lumière Vanilla (`checkSpawnRules`) évaluée sur la lumière
/// réelle du monde (`World::get_light_world`), la difficulté et l'heure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpawnLight {
    /// `Monster.checkMonsterSpawnRules` : sombre (nuit ou hors du ciel).
    Dark,
    /// `Monster.checkAnyLightMonsterSpawnRules` (blaze, piglins, magma cube…).
    Any,
    /// `Animal.checkAnimalSpawnRules` : lumineux (jour + ciel).
    Bright,
    /// `Bat.checkBatSpawnRules` : sous le niveau de la mer et sombre.
    BatDark,
    /// `GlowSquid.checkGlowSquideSpawnRules` : profondeur (mer − 33) et sombre.
    GlowDeep,
    /// `Husk`/`Stray` : monstre sombre + ciel visible.
    DarkSky,
    /// `PatrollingMonster.checkPatrollingMonsterSpawnRules` (pillager) :
    /// difficulté non paisible et lumière de bloc ≤ 8, sans test de ciel.
    Patrolling,
    /// `WaterAnimal.checkSurfaceWaterAnimalSpawnRules` (poissons, calmar,
    /// dauphin) : profondeur `sea_level − 13 ..= sea_level`, eau dessous et
    /// au-dessus.
    WaterSurface,
    /// `TropicalFish.checkTropicalFishSpawnRules` : eau dessous/au-dessus et
    /// `#allows_tropical_fish_spawns_at_any_height` (lush caves) ou
    /// `WaterSurface`.
    TropicalFish,
    /// `Drowned.checkDrownedSpawnRules` : eau dessous, sombre, `nextInt(15)`
    /// en rivière ou `nextInt(40)` + `y < sea_level − 5` ailleurs.
    Drowned,
    /// `Guardian.checkGuardianSpawnRules` : eau dessous, difficulté non
    /// paisible, `nextInt(20) == 0` ou ciel caché sous l'eau.
    Guardian,
    /// `Slime.checkSlimeSpawnRules` : marais/mangrove la nuit entre y 50 et
    /// 70, ou chunks slime à `y < 40` (tirages Vanilla exacts).
    Slime,
    /// `Turtle.checkTurtleSpawnRules` : lumineux et `y < sea_level + 4`.
    TurtleBright,
    /// `Ocelot.checkOcelotSpawnRules` : `nextInt(3) != 0` (monstres seulement).
    Ocelot,
}

/// Blocs porteurs simplifiés : les tags Vanilla sont approchés par les blocs
/// disponibles dans le registre moteur (podzol, terre stérile, mycélium,
/// argile, poudreuse et glace n'y figurent pas).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroundRule {
    /// Tout bloc porteur (`BlockState.isValidSpawn` générique : pierre, terre…).
    Solid,
    /// `BlockTags.ANIMALS_SPAWNABLE_ON` (1.20.1 : bloc d'herbe).
    Grass,
    /// `RABBITS_SPAWNABLE_ON`/`FOXES_SPAWNABLE_ON`/`WOLVES_SPAWNABLE_ON` :
    /// herbe, neige, bloc de neige.
    GrassSnow,
    /// `GOATS_SPAWNABLE_ON` : pierre, neige, bloc de neige.
    StoneSnow,
    /// `FROGS_SPAWNABLE_ON` : herbe, terre.
    GrassDirt,
    /// Tortue : sable (`TurtleEggBlock.onSand`).
    Sand,
}

impl GroundRule {
    /// Vrai si le bloc sous les pieds est porteur pour cette règle.
    fn allows(self, block: u16) -> bool {
        match self {
            GroundRule::Solid => true,
            GroundRule::Grass => block == BLOCK_GRASS_BLOCK,
            GroundRule::GrassSnow => {
                matches!(block, BLOCK_GRASS_BLOCK | BLOCK_SNOW | BLOCK_SNOW_BLOCK)
            }
            GroundRule::StoneSnow => matches!(block, BLOCK_STONE | BLOCK_SNOW | BLOCK_SNOW_BLOCK),
            GroundRule::GrassDirt => matches!(block, BLOCK_GRASS_BLOCK | BLOCK_DIRT),
            GroundRule::Sand => block == BLOCK_SAND,
        }
    }
}

/// Règle de biome minimale. `Only` = ensemble exact de clés (`Biome.getKey`)
/// tiré des `spawners` des JSON de biome ; sans données worldgen le filtre est
/// désactivé (repli documenté).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BiomeRule {
    /// Toutes les clés (le filtre de biome vient de la table du biome).
    Any,
    /// Uniquement ces clés (`minecraft:plains`…).
    Only(&'static [&'static str]),
}

/// Fiche de spawn d'un mob : groupe/poids de référence, placement, lumière,
/// bloc porteur, cluster et biome. `None` (`spawn_profile`) = aucun spawn
/// naturel en Vanilla.
#[derive(Clone, Copy, Debug)]
pub struct SpawnProfile {
    /// `minCount..=maxCount` de référence (`MobSpawnSettings.SpawnerData`).
    pub group: (u8, u8),
    /// Poids de référence (table la plus commune, cf. `BiomeDefaultFeatures`).
    pub weight: u16,
    /// Catégorie de la liste de spawn (l'ocelot est listé en `monster`).
    pub spawn_category: MobCategory,
    /// Placement (`SpawnPlacements.Type`).
    pub placement: SpawnPlacement,
    /// Contrainte de lumière.
    pub light: SpawnLight,
    /// Bloc porteur (`ON_GROUND` seulement).
    pub ground: GroundRule,
    /// `Mob.getMaxSpawnClusterSize` (défaut 4, loup 8, poissons 8, chevaux 6,
    /// ghast 1).
    pub cluster: u8,
    /// Règle de biome minimale.
    pub biome: BiomeRule,
    /// Dimension du spawn naturel.
    pub dimension: Dimension,
}

/// Entrée de table de spawn (`MobSpawnSettings.SpawnerData`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpawnerData {
    pub kind: MobKind,
    pub weight: u32,
    pub min: u8,
    pub max: u8,
}

// Ensembles de biomes exacts (`spawners` des JSON `worldgen/biome/*.json`).
const SNOWY_PLAINS_BIOMES: BiomeRule =
    BiomeRule::Only(&["minecraft:snowy_plains", "minecraft:ice_spikes"]);
const POLAR_BEAR_BIOMES: BiomeRule = BiomeRule::Only(&[
    "minecraft:snowy_plains",
    "minecraft:ice_spikes",
    "minecraft:frozen_ocean",
    "minecraft:deep_frozen_ocean",
]);
const JUNGLE_BIOMES: BiomeRule = BiomeRule::Only(&["minecraft:jungle", "minecraft:bamboo_jungle"]);
const SWAMP_BIOMES: BiomeRule = BiomeRule::Only(&["minecraft:swamp", "minecraft:mangrove_swamp"]);
const HORSE_BIOMES: BiomeRule = BiomeRule::Only(&[
    "minecraft:plains",
    "minecraft:sunflower_plains",
    "minecraft:savanna",
    "minecraft:savanna_plateau",
    "minecraft:windswept_savanna",
]);
const DONKEY_BIOMES: BiomeRule = BiomeRule::Only(&[
    "minecraft:plains",
    "minecraft:sunflower_plains",
    "minecraft:meadow",
    "minecraft:savanna",
    "minecraft:savanna_plateau",
    "minecraft:windswept_savanna",
]);
const LLAMA_BIOMES: BiomeRule = BiomeRule::Only(&[
    "minecraft:savanna_plateau",
    "minecraft:windswept_hills",
    "minecraft:windswept_forest",
    "minecraft:windswept_gravelly_hills",
]);
const FOX_BIOMES: BiomeRule = BiomeRule::Only(&[
    "minecraft:taiga",
    "minecraft:snowy_taiga",
    "minecraft:old_growth_pine_taiga",
    "minecraft:old_growth_spruce_taiga",
    "minecraft:grove",
]);
const WOLF_BIOMES: BiomeRule = BiomeRule::Only(&[
    "minecraft:forest",
    "minecraft:taiga",
    "minecraft:snowy_taiga",
    "minecraft:old_growth_pine_taiga",
    "minecraft:old_growth_spruce_taiga",
    "minecraft:grove",
]);
const GOAT_BIOMES: BiomeRule = BiomeRule::Only(&[
    "minecraft:frozen_peaks",
    "minecraft:jagged_peaks",
    "minecraft:snowy_slopes",
]);
const OCEAN_BIOMES: BiomeRule = BiomeRule::Only(&[
    "minecraft:ocean",
    "minecraft:deep_ocean",
    "minecraft:lukewarm_ocean",
    "minecraft:deep_lukewarm_ocean",
    "minecraft:warm_ocean",
]);
const SQUID_BIOMES: BiomeRule = BiomeRule::Only(&[
    "minecraft:ocean",
    "minecraft:deep_ocean",
    "minecraft:cold_ocean",
    "minecraft:deep_cold_ocean",
    "minecraft:frozen_ocean",
    "minecraft:deep_frozen_ocean",
    "minecraft:lukewarm_ocean",
    "minecraft:deep_lukewarm_ocean",
    "minecraft:warm_ocean",
    "minecraft:river",
    "minecraft:frozen_river",
]);
const COD_BIOMES: BiomeRule = BiomeRule::Only(&[
    "minecraft:cold_ocean",
    "minecraft:deep_cold_ocean",
    "minecraft:deep_lukewarm_ocean",
    "minecraft:deep_ocean",
    "minecraft:lukewarm_ocean",
    "minecraft:ocean",
]);
const SALMON_BIOMES: BiomeRule = BiomeRule::Only(&[
    "minecraft:cold_ocean",
    "minecraft:deep_cold_ocean",
    "minecraft:deep_frozen_ocean",
    "minecraft:frozen_ocean",
    "minecraft:frozen_river",
    "minecraft:river",
]);
const PUFFERFISH_BIOMES: BiomeRule = BiomeRule::Only(&[
    "minecraft:lukewarm_ocean",
    "minecraft:deep_lukewarm_ocean",
    "minecraft:warm_ocean",
]);
const TROPICAL_FISH_BIOMES: BiomeRule = BiomeRule::Only(&[
    "minecraft:lukewarm_ocean",
    "minecraft:deep_lukewarm_ocean",
    "minecraft:warm_ocean",
    "minecraft:lush_caves",
    "minecraft:mangrove_swamp",
]);
const DROWNED_BIOMES: BiomeRule = BiomeRule::Only(&[
    "minecraft:cold_ocean",
    "minecraft:deep_cold_ocean",
    "minecraft:deep_frozen_ocean",
    "minecraft:deep_lukewarm_ocean",
    "minecraft:deep_ocean",
    "minecraft:dripstone_caves",
    "minecraft:frozen_ocean",
    "minecraft:frozen_river",
    "minecraft:lukewarm_ocean",
    "minecraft:ocean",
    "minecraft:river",
    "minecraft:warm_ocean",
]);
const GHAST_BIOMES: BiomeRule = BiomeRule::Only(&[
    "minecraft:basalt_deltas",
    "minecraft:nether_wastes",
    "minecraft:soul_sand_valley",
]);
const MAGMA_CUBE_BIOMES: BiomeRule =
    BiomeRule::Only(&["minecraft:basalt_deltas", "minecraft:nether_wastes"]);
const PIGLIN_BIOMES: BiomeRule =
    BiomeRule::Only(&["minecraft:crimson_forest", "minecraft:nether_wastes"]);
const HOGLIN_BIOMES: BiomeRule = BiomeRule::Only(&["minecraft:crimson_forest"]);
const STRIDER_BIOMES: BiomeRule = BiomeRule::Only(&[
    "minecraft:basalt_deltas",
    "minecraft:crimson_forest",
    "minecraft:nether_wastes",
    "minecraft:soul_sand_valley",
    "minecraft:warped_forest",
]);

// Bases partagées (les entrées surchargent poids/groupe/placement/règles).
const BASE_MONSTER: SpawnProfile = SpawnProfile {
    group: (4, 4),
    weight: 100,
    spawn_category: MobCategory::Monster,
    placement: SpawnPlacement::OnGround,
    light: SpawnLight::Dark,
    ground: GroundRule::Solid,
    cluster: 4,
    biome: BiomeRule::Any,
    dimension: Dimension::Overworld,
};
const BASE_ANIMAL: SpawnProfile = SpawnProfile {
    group: (4, 4),
    weight: 10,
    spawn_category: MobCategory::Creature,
    placement: SpawnPlacement::OnGround,
    light: SpawnLight::Bright,
    ground: GroundRule::Grass,
    cluster: 4,
    biome: BiomeRule::Any,
    dimension: Dimension::Overworld,
};
const BASE_WATER: SpawnProfile = SpawnProfile {
    group: (1, 4),
    weight: 10,
    spawn_category: MobCategory::WaterCreature,
    placement: SpawnPlacement::InWater,
    light: SpawnLight::Any,
    ground: GroundRule::Solid,
    cluster: 4,
    biome: BiomeRule::Any,
    dimension: Dimension::Overworld,
};
const BASE_NETHER: SpawnProfile = SpawnProfile {
    group: (4, 4),
    weight: 100,
    spawn_category: MobCategory::Monster,
    placement: SpawnPlacement::OnGround,
    light: SpawnLight::Any,
    ground: GroundRule::Solid,
    cluster: 4,
    biome: BiomeRule::Any,
    dimension: Dimension::Nether,
};

/// Fiche de spawn d'un mob. `None` = aucun spawn naturel via `NaturalSpawner`
/// en 1.20.1 (boss, structures, invocations, reproduction) — cf. bras `_`.
///
/// Poids et groupes de référence : `BiomeDefaultFeatures` (`farmAnimals`
/// 399-404, `caveSpawns` 406-409, `oceanSpawns` 416-421, `warmOceanSpawns`
/// 423-429, `snowySpawns` 438-444, `desertSpawns` 446-451, `monsters` 460-469,
/// `mooshroomSpawns` 471-474, `baseJungleSpawns` 476-480) et
/// `OverworldBiomes`/`NetherBiomes` (loup, renard, cheval, lama, chèvre,
/// grenouille, tortue, panda, perroquet, axolotl, poulpe, poissons, nether).
pub fn spawn_profile(kind: MobKind) -> Option<SpawnProfile> {
    match kind {
        // ── Monstres de l'Overworld (`commonSpawns` → `monsters(95,5,100)`) ──
        MobKind::Spider => Some(BASE_MONSTER),
        MobKind::Zombie => Some(SpawnProfile {
            weight: 95,
            ..BASE_MONSTER
        }),
        MobKind::ZombieVillager => Some(SpawnProfile {
            group: (1, 1),
            weight: 5,
            ..BASE_MONSTER
        }),
        MobKind::Skeleton => Some(BASE_MONSTER),
        MobKind::Creeper => Some(BASE_MONSTER),
        MobKind::Slime => Some(SpawnProfile {
            light: SpawnLight::Slime,
            ..BASE_MONSTER
        }),
        MobKind::Enderman => Some(SpawnProfile {
            group: (1, 4),
            weight: 10,
            ..BASE_MONSTER
        }),
        MobKind::Witch => Some(SpawnProfile {
            group: (1, 1),
            weight: 5,
            ..BASE_MONSTER
        }),
        // Désert/neige : `Husk.checkHuskSpawnRules`/`Stray.checkStraySpawnRules`
        // (sombre + ciel visible ; poudreuse ignorée).
        MobKind::Husk => Some(SpawnProfile {
            weight: 80,
            light: SpawnLight::DarkSky,
            biome: BiomeRule::Only(&["minecraft:desert"]),
            ..BASE_MONSTER
        }),
        MobKind::Stray => Some(SpawnProfile {
            weight: 80,
            light: SpawnLight::DarkSky,
            biome: SNOWY_PLAINS_BIOMES,
            ..BASE_MONSTER
        }),
        // `Drowned.checkDrownedSpawnRules` : dans l'eau et sombre (les tirages
        // 1/15 et 1/40 de profondeur sont ignorés, simplification).
        MobKind::Drowned => Some(SpawnProfile {
            group: (1, 1),
            weight: 5,
            placement: SpawnPlacement::InWater,
            light: SpawnLight::Drowned,
            biome: DROWNED_BIOMES,
            ..BASE_MONSTER
        }),
        // Ocelot : listé en `monster` dans `jungle.json` (quirk Vanilla),
        // `checkOcelotSpawnRules` = `nextInt(3) != 0` (pas de test de lumière).
        MobKind::Ocelot => Some(SpawnProfile {
            group: (1, 3),
            weight: 2,
            spawn_category: MobCategory::Monster,
            light: SpawnLight::Ocelot,
            biome: JUNGLE_BIOMES,
            ..BASE_ANIMAL
        }),

        // ── Créatures de l'Overworld ──
        MobKind::Sheep => Some(SpawnProfile {
            weight: 12,
            ..BASE_ANIMAL
        }),
        MobKind::Pig => Some(SpawnProfile {
            weight: 10,
            ..BASE_ANIMAL
        }),
        MobKind::Chicken => Some(SpawnProfile {
            weight: 10,
            ..BASE_ANIMAL
        }),
        MobKind::Cow => Some(SpawnProfile {
            weight: 8,
            ..BASE_ANIMAL
        }),
        MobKind::Horse => Some(SpawnProfile {
            group: (2, 6),
            weight: 5,
            cluster: 6,
            biome: HORSE_BIOMES,
            ..BASE_ANIMAL
        }),
        MobKind::Donkey => Some(SpawnProfile {
            group: (1, 3),
            weight: 1,
            cluster: 6,
            biome: DONKEY_BIOMES,
            ..BASE_ANIMAL
        }),
        MobKind::Llama => Some(SpawnProfile {
            group: (4, 6),
            weight: 5,
            cluster: 6,
            biome: LLAMA_BIOMES,
            ..BASE_ANIMAL
        }),
        MobKind::Wolf => Some(SpawnProfile {
            weight: 8,
            cluster: 8,
            ground: GroundRule::GrassSnow,
            biome: WOLF_BIOMES,
            ..BASE_ANIMAL
        }),
        MobKind::Rabbit => Some(SpawnProfile {
            group: (2, 3),
            weight: 4,
            ground: GroundRule::GrassSnow,
            ..BASE_ANIMAL
        }),
        MobKind::Fox => Some(SpawnProfile {
            group: (2, 4),
            weight: 8,
            ground: GroundRule::GrassSnow,
            biome: FOX_BIOMES,
            ..BASE_ANIMAL
        }),
        MobKind::PolarBear => Some(SpawnProfile {
            group: (1, 2),
            weight: 1,
            ground: GroundRule::GrassSnow,
            biome: POLAR_BEAR_BIOMES,
            ..BASE_ANIMAL
        }),
        MobKind::Goat => Some(SpawnProfile {
            group: (1, 3),
            weight: 5,
            ground: GroundRule::StoneSnow,
            biome: GOAT_BIOMES,
            ..BASE_ANIMAL
        }),
        MobKind::Frog => Some(SpawnProfile {
            group: (2, 5),
            weight: 10,
            ground: GroundRule::GrassDirt,
            biome: SWAMP_BIOMES,
            ..BASE_ANIMAL
        }),
        MobKind::Turtle => Some(SpawnProfile {
            group: (2, 5),
            weight: 5,
            light: SpawnLight::TurtleBright,
            ground: GroundRule::Sand,
            biome: BiomeRule::Only(&["minecraft:beach"]),
            ..BASE_ANIMAL
        }),
        // Mycélium absent du registre de blocs du moteur → repli `Solid`.
        MobKind::Mooshroom => Some(SpawnProfile {
            group: (4, 8),
            weight: 8,
            ground: GroundRule::Solid,
            biome: BiomeRule::Only(&["minecraft:mushroom_fields"]),
            ..BASE_ANIMAL
        }),
        MobKind::Panda => Some(SpawnProfile {
            group: (1, 2),
            weight: 1,
            biome: JUNGLE_BIOMES,
            ..BASE_ANIMAL
        }),
        MobKind::Parrot => Some(SpawnProfile {
            group: (1, 2),
            weight: 40,
            biome: JUNGLE_BIOMES,
            ..BASE_ANIMAL
        }),

        // ── Ambiants (`caveSpawns`) ──
        MobKind::Bat => Some(SpawnProfile {
            group: (8, 8),
            weight: 10,
            spawn_category: MobCategory::Ambient,
            light: SpawnLight::BatDark,
            ..BASE_MONSTER
        }),

        // ── Aquatiques (`oceanSpawns`, `warmOceanSpawns`, `caveSpawns`) ──
        MobKind::Squid => Some(SpawnProfile {
            weight: 1,
            light: SpawnLight::WaterSurface,
            biome: SQUID_BIOMES,
            ..BASE_WATER
        }),
        MobKind::Cod => Some(SpawnProfile {
            group: (3, 6),
            weight: 10,
            cluster: 8,
            light: SpawnLight::WaterSurface,
            biome: COD_BIOMES,
            ..BASE_WATER
        }),
        MobKind::Salmon => Some(SpawnProfile {
            group: (1, 5),
            weight: 15,
            cluster: 8,
            light: SpawnLight::WaterSurface,
            biome: SALMON_BIOMES,
            ..BASE_WATER
        }),
        MobKind::Pufferfish => Some(SpawnProfile {
            group: (1, 3),
            weight: 15,
            cluster: 8,
            light: SpawnLight::WaterSurface,
            biome: PUFFERFISH_BIOMES,
            ..BASE_WATER
        }),
        MobKind::TropicalFish => Some(SpawnProfile {
            group: (8, 8),
            weight: 25,
            cluster: 8,
            light: SpawnLight::TropicalFish,
            biome: TROPICAL_FISH_BIOMES,
            ..BASE_WATER
        }),
        MobKind::Dolphin => Some(SpawnProfile {
            group: (1, 2),
            weight: 1,
            light: SpawnLight::WaterSurface,
            biome: OCEAN_BIOMES,
            ..BASE_WATER
        }),
        MobKind::GlowSquid => Some(SpawnProfile {
            group: (4, 6),
            weight: 10,
            spawn_category: MobCategory::UndergroundWaterCreature,
            light: SpawnLight::GlowDeep,
            ..BASE_WATER
        }),
        MobKind::Axolotl => Some(SpawnProfile {
            group: (4, 6),
            weight: 10,
            spawn_category: MobCategory::Axolotls,
            biome: BiomeRule::Only(&["minecraft:lush_caves"]),
            ..BASE_WATER
        }),

        // ── Nether (`NetherBiomes`) ──
        MobKind::Ghast => Some(SpawnProfile {
            weight: 50,
            cluster: 1,
            biome: GHAST_BIOMES,
            ..BASE_NETHER
        }),
        MobKind::ZombifiedPiglin => Some(SpawnProfile {
            weight: 100,
            biome: PIGLIN_BIOMES,
            ..BASE_NETHER
        }),
        MobKind::MagmaCube => Some(SpawnProfile {
            weight: 2,
            biome: MAGMA_CUBE_BIOMES,
            ..BASE_NETHER
        }),
        MobKind::Piglin => Some(SpawnProfile {
            weight: 15,
            biome: PIGLIN_BIOMES,
            ..BASE_NETHER
        }),
        MobKind::Hoglin => Some(SpawnProfile {
            group: (3, 4),
            weight: 9,
            biome: HOGLIN_BIOMES,
            ..BASE_NETHER
        }),
        MobKind::Strider => Some(SpawnProfile {
            group: (1, 2),
            weight: 60,
            spawn_category: MobCategory::Creature,
            placement: SpawnPlacement::InLava,
            biome: STRIDER_BIOMES,
            ..BASE_NETHER
        }),

        // ── Aucun spawn naturel (`NaturalSpawner`) ──
        // Boss : `EnderDragon`, `Wither`. Structures : `Cat` (village/cabane),
        // `Camel` (village du désert), `Guardian`/`ElderGuardian` (monument),
        // `Pillager` (avant-poste/patrouille), `Ravager`/`Evoker`/`Vindicator`/
        // `Illusioner`/`Vex` (raid/manoir), `Shulker` (cité de l'End), `Warden`
        // (deep dark), `Blaze`/`WitherSkeleton` (forteresse), `PiglinBrute`
        // (bastion), `Zoglin` (hoglin converti), `SkeletonHorse`/`ZombieHorse`
        // (pièges), `Silverfish`/`CaveSpider` (spawner de structure),
        // `Endermite` (perle de l'Ender), `Villager`/`WanderingTrader`/
        // `TraderLlama` (village/errance), `IronGolem`/`SnowGolem` (construits),
        // `Allay` (cage d'avant-poste/manoir), `Bee` (nids à la génération),
        // `Phantom` (`PhantomSpawner`), `Sniffer` (œuf), `Tadpole` (têtard),
        // `Mule` (croisement), `Giant` (inutilisé en Vanilla).
        _ => None,
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Génération initiale des créatures avec le chunk
// (`ChunkStatus.SPAWN` → `ChunkGenerator.spawnOriginalMobs` →
// `NaturalSpawner.spawnMobsForChunkGeneration`, 1.20.1)
// ─────────────────────────────────────────────────────────────────────────────

/// Une créature née avec la génération du chunk (`spawnMobsForChunkGeneration`).
///
/// Les positions sont **locales au monde moteur** (`y` 0..383, comme les
/// entités de structures et les spawns de mobs) ; `x`/`z` sont des coordonnées
/// monde. `yaw` est celui tiré par `Entity.moveTo(..., random.nextFloat()*360)`.
/// Les variantes sont déjà résolues avec le flux `finalizeSpawn` (le
/// `ServerLevel.random` de Vanilla) pour que l'app n'ait qu'à construire le
/// `Mob` et appliquer les champs.
#[derive(Clone, Debug, PartialEq)]
pub struct InitialMobSpawn {
    pub kind: MobKind,
    pub position: (f32, f32, f32),
    pub yaw: f32,
    pub baby: bool,
    pub rabbit_variant: Option<RabbitVariant>,
    pub fox_variant: Option<FoxVariant>,
    pub frog_variant: Option<FrogVariant>,
}

/// Bloc d'un chunk en coordonnées **monde** ; hors du chunk, air (contrat
/// `WorldGenRegion` mono-chunk de `ChunkStatus.SPAWN`).
fn chunk_block_at(chunk: &Chunk, min_x: i32, min_z: i32, x: i32, y: i32, z: i32) -> u16 {
    if y < 0 || y >= CHUNK_SIZE_Y as i32 {
        return BLOCK_AIR;
    }
    let lx = x - min_x;
    let lz = z - min_z;
    if !(0..CHUNK_SIZE_X as i32).contains(&lx) || !(0..CHUNK_SIZE_Z as i32).contains(&lz) {
        return BLOCK_AIR;
    }
    chunk.get_block(lx as usize, y as usize, lz as usize)
}

/// `BlockState.isPathfindable(..., LAND)` simplifié : non plein
/// (`!collision_shape_full`), la lave restant non pathfindable
/// (`LiquidBlock.isPathfindable`).
fn pathfindable_land(block: u16) -> bool {
    block != BLOCK_LAVA && is_passable(block)
}

/// `BlockState.isCollisionShapeFullBlock` simplifié pour le heightmap
/// `MOTION_BLOCKING_NO_LEAVES` : solide ou fluide, hors feuilles.
fn is_motion_blocking_no_leaves(block: u16) -> bool {
    let fluid = crate::minecraft_data::is_fluid(block);
    let solid = Chunk::is_solid(block);
    let leaves = crate::minecraft_data::block_name(block).ends_with("_leaves");
    (solid || fluid) && !leaves
}

/// `NaturalSpawner.getTopNonCollidingPos(region, type, x, z)` sur le chunk
/// central. Renvoie une ordonnée **locale** (`y` moteur).
fn chunk_top_non_colliding_pos(
    chunk: &Chunk,
    min_x: i32,
    min_z: i32,
    kind: MobKind,
    dimension: Dimension,
    x: i32,
    z: i32,
) -> i32 {
    // `Heightmap.getFirstAvailable` : premier y libre au-dessus du plus haut
    // bloc `MOTION_BLOCKING_NO_LEAVES` (y local).
    let mut height = 0i32;
    if (0..CHUNK_SIZE_X as i32).contains(&(x - min_x))
        && (0..CHUNK_SIZE_Z as i32).contains(&(z - min_z))
    {
        let lx = (x - min_x) as usize;
        let lz = (z - min_z) as usize;
        for y in (0..CHUNK_SIZE_Y as i32).rev() {
            let block = chunk.get_block(lx, y as usize, lz);
            if is_motion_blocking_no_leaves(block) {
                height = y + 1;
                break;
            }
        }
    }
    let mut y = height;
    // `DimensionType.hasCeiling()` : Nether (le toit de bedrock est ignoré en
    // descendant d'abord jusqu'au premier bloc non-air puis jusqu'au premier
    // bloc non-air sous le toit, comme `NaturalSpawner.getTopNonCollidingPos`).
    if dimension == Dimension::Nether {
        loop {
            y -= 1;
            if y <= 0 || chunk_block_at(chunk, min_x, min_z, x, y, z) != BLOCK_AIR {
                break;
            }
        }
        loop {
            y -= 1;
            if y <= 0 {
                break;
            }
            let block = chunk_block_at(chunk, min_x, min_z, x, y, z);
            if block != BLOCK_AIR {
                break;
            }
        }
        y = y.max(0);
    }
    if spawn_profile(kind).map(|p| p.placement) == Some(SpawnPlacement::OnGround) {
        let below = y - 1;
        if below >= 0 {
            let b = chunk_block_at(chunk, min_x, min_z, x, below, z);
            if pathfindable_land(b) {
                return below;
            }
        }
    }
    y
}

/// `NaturalSpawner.isSpawnPositionOk` + `noCollision` sur le chunk.
fn chunk_spawn_position_ok(
    chunk: &Chunk,
    min_x: i32,
    min_z: i32,
    kind: MobKind,
    x: i32,
    y: i32,
    z: i32,
) -> bool {
    let Some(profile) = spawn_profile(kind) else {
        return false;
    };
    // `LevelReader.getWorldBorder().isWithinBounds` : pas de bordure ici (le
    // monde sans bordure ne restreint rien), bornes verticales seulement.
    if y < 0 || y >= CHUNK_SIZE_Y as i32 {
        return false;
    }
    let block_at = |xx: i32, yy: i32, zz: i32| {
        chunk_block_at(chunk, min_x, min_z, xx, yy, zz)
    };
    let pos_block = block_at(x, y, z);
    match profile.placement {
        SpawnPlacement::OnGround => {
            let below = block_at(x, y - 1, z);
            if is_passable(below) || !profile.ground.allows(below) {
                return false;
            }
            if !is_empty_spawn_block(pos_block) || !is_empty_spawn_block(block_at(x, y + 1, z)) {
                return false;
            }
        }
        SpawnPlacement::InWater => {
            if pos_block != BLOCK_WATER || !is_open_block(block_at(x, y + 1, z)) {
                return false;
            }
        }
        SpawnPlacement::InLava => {
            if pos_block != BLOCK_LAVA || !is_open_block(block_at(x, y + 1, z)) {
                return false;
            }
            // `Strider.checkStriderSpawnRules` : remonter toute la colonne de
            // lave et exiger de l'air au-dessus.
            if kind == MobKind::Strider {
                let mut yy = y + 1;
                while yy < CHUNK_SIZE_Y as i32 && block_at(x, yy, z) == BLOCK_LAVA {
                    yy += 1;
                }
                if block_at(x, yy, z) != BLOCK_AIR {
                    return false;
                }
            }
        }
    }
    // `noCollision(type.getAABB(center))` : AABB du mob à l'intérieur du chunk.
    let half = kind.width() / 2.0;
    let x0 = (x as f32 + 0.5 - half).floor() as i32;
    let x1 = (x as f32 + 0.5 + half).floor() as i32;
    let z0 = (z as f32 + 0.5 - half).floor() as i32;
    let z1 = (z as f32 + 0.5 + half).floor() as i32;
    let y1 = (y as f32 + kind.height() - 1.0e-4).floor() as i32;
    for by in y..=y1 {
        for bx in x0..=x1 {
            for bz in z0..=z1 {
                if !is_open_block(block_at(bx, by, bz)) {
                    return false;
                }
            }
        }
    }
    true
}

/// `WeightedRandomList.getRandom` sur le `LegacyRandomSource` du worldgen.
fn weighted_pick_legacy(rng: &mut LegacyRandomSource, list: &[SpawnerData]) -> Option<SpawnerData> {
    let total: i32 = list.iter().map(|e| e.weight as i32).sum();
    if total <= 0 {
        return None;
    }
    let mut roll = rng.next_int_bounded(total);
    for entry in list {
        let w = entry.weight as i32;
        if roll < w {
            return Some(*entry);
        }
        roll -= w;
    }
    list.last().copied()
}

/// `Rabbit.getRandomRabbitVariant` à partir d'un tirage déjà effectué
/// (`nextInt(100)` du `RandomSource` de finalisation).
fn rabbit_variant_from_roll(biome_key: &str, i: i32) -> RabbitVariant {
    const WHITE_RABBIT_BIOMES: &[&str] = &[
        "minecraft:snowy_plains",
        "minecraft:ice_spikes",
        "minecraft:frozen_ocean",
        "minecraft:snowy_taiga",
        "minecraft:frozen_river",
        "minecraft:snowy_beach",
        "minecraft:frozen_peaks",
        "minecraft:jagged_peaks",
        "minecraft:snowy_slopes",
        "minecraft:grove",
    ];
    if WHITE_RABBIT_BIOMES.contains(&biome_key) {
        if i < 80 {
            RabbitVariant::White
        } else {
            RabbitVariant::WhiteSplotched
        }
    } else if biome_key == "minecraft:desert" {
        RabbitVariant::Gold
    } else if i < 50 {
        RabbitVariant::Brown
    } else if i < 90 {
        RabbitVariant::Salt
    } else {
        RabbitVariant::Black
    }
}

/// `NaturalSpawner.spawnMobsForChunkGeneration(region, biome, chunkPos, random)`
/// — créatures initiales du chunk (`ChunkStatus.SPAWN`).
///
/// Aléa : `WorldgenRandom(new LegacyRandomSource(…))` re-semencé par
/// `setDecorationSeed(seed, minBlockX, minBlockZ)` pour le tirage du groupe,
/// les déplacements `±5` et le lacet ; les tests d'apparition (lumière, blocs,
/// espace libre) et `finalizeSpawn` (bébés 5 %, lapin 100 %, renard, variantes
/// de biome) utilisent un flux séparé comme le `ServerLevel.random` Vanilla.
/// La lumière du sommet est supposée 15 (`checkAnimalSpawnRules` est toujours
/// vrai en surface, les créatures n'apparaissant pas en profondeur) ; les
/// règles de bloc restent celles de [`spawn_profile`] (tags simplifiés déjà
/// documentés).
pub fn initial_mob_spawns_for_chunk(
    chunk: &Chunk,
    seed: i64,
    dimension: Dimension,
    biome: &Biome,
) -> Vec<InitialMobSpawn> {
    let mut out = Vec::new();
    let probability = biome.creature_spawn_probability;
    if !(probability > 0.0) {
        return out;
    }
    let creature = parse_spawners(&biome.spawners, MobCategory::Creature);
    if creature.is_empty() {
        return out;
    }
    let min_x = chunk.chunk_x * CHUNK_SIZE_X as i32;
    let min_z = chunk.chunk_z * CHUNK_SIZE_Z as i32;
    // `WorldgenRandom.setDecorationSeed` sur un LegacyRandomSource (aléa des
    // positions/groupes/lacet, indépendant du flux de finalisation).
    let mut rng = LegacyRandomSource::new(seed);
    let i = rng.next_long() as i64 | 1;
    let j = rng.next_long() as i64 | 1;
    let k = (min_x as i64)
        .wrapping_mul(i)
        .wrapping_add((min_z as i64).wrapping_mul(j))
        ^ seed;
    rng.set_seed(k);
    // Flux `finalizeSpawn` (`ServerLevel.random` en Java) : graine dérivée de
    // `k` pour rester déterministe sans perturber la séquence du worldgen.
    let mut finalize_rng = LegacyRandomSource::new(k ^ 0x5DEECE66D);

    while rng.next_float() < probability {
        let Some(data) = weighted_pick_legacy(&mut rng, &creature) else {
            break;
        };
        let kind = data.kind;
        if spawn_profile(kind).is_none() {
            continue;
        }
        // `minCount + nextInt(1 + maxCount - minCount)`.
        let count = data.min as i32
            + rng.next_int_bounded(1 + (data.max - data.min) as i32);
        let mut l = min_x + rng.next_int_bounded(16);
        let mut m = min_z + rng.next_int_bounded(16);
        let j1 = l;
        let k1 = m;
        // `AgeableMobGroupData` / `RabbitGroupData` / `FoxGroupData`.
        let mut group_size = 0i32;
        let mut rabbit_variant: Option<RabbitVariant> = None;
        let mut fox_variant: Option<FoxVariant> = None;
        for _ in 0..count {
            let mut flag = false;
            for _attempt in 0..4 {
                if flag {
                    break;
                }
                let block_y = chunk_top_non_colliding_pos(
                    chunk, min_x, min_z, kind, dimension, l, m,
                );
                let in_chunk = (min_x..min_x + CHUNK_SIZE_X as i32).contains(&l)
                    && (min_z..min_z + CHUNK_SIZE_Z as i32).contains(&m);
                if in_chunk
                    && chunk_spawn_position_ok(chunk, min_x, min_z, kind, l, block_y, m)
                {
                    // `Mth.clamp(l, minX + width, minX + 16 - width)`.
                    let f = kind.width();
                    let d0 = (l as f32).clamp(
                        min_x as f32 + f,
                        min_x as f32 + 16.0 - f,
                    );
                    let d1 = (m as f32).clamp(
                        min_z as f32 + f,
                        min_z as f32 + 16.0 - f,
                    );
                    let bx = d0.floor() as i32;
                    let bz = d1.floor() as i32;
                    if bx != l || bz != m {
                        if !chunk_spawn_position_ok(
                            chunk, min_x, min_z, kind, bx, block_y, bz,
                        ) {
                            // `continue` Java : saute la mise à jour `±5` de
                            // `l`/`i1` (l'est consommé au tick suivant).
                            continue;
                        }
                    }
                    let yaw = rng.next_float() * 360.0;
                    // `finalizeSpawn` : variantes + âge.
                    let (baby, rabbit, fox, frog) = match kind {
                        MobKind::Rabbit => {
                            let variant = match rabbit_variant {
                                Some(v) => v,
                                None => {
                                    let roll = finalize_rng.next_int_bounded(100);
                                    let v = rabbit_variant_from_roll(biome.key, roll);
                                    rabbit_variant = Some(v);
                                    v
                                }
                            };
                            (group_size > 0, Some(variant), None, None)
                        }
                        MobKind::Fox => {
                            let v = match fox_variant {
                                Some(v) => v,
                                None => {
                                    let v = fox_variant_for_biome(biome.key);
                                    fox_variant = Some(v);
                                    v
                                }
                            };
                            // `FoxGroupData(shouldSpawnBaby=false)` : bébé à
                            // partir du 3ᵉ renard (`groupSize >= 2`).
                            (group_size >= 2, None, Some(v), None)
                        }
                        MobKind::Frog => (
                            group_size > 0 && finalize_rng.next_float() <= 0.05,
                            None,
                            None,
                            Some(frog_variant_for_biome(biome.key)),
                        ),
                        _ => (
                            group_size > 0 && finalize_rng.next_float() <= 0.05,
                            None,
                            None,
                            None,
                        ),
                    };
                    group_size += 1;
                    out.push(InitialMobSpawn {
                        kind,
                        position: (d0, block_y as f32, d1),
                        yaw,
                        baby,
                        rabbit_variant: rabbit,
                        fox_variant: fox,
                        frog_variant: frog,
                    });
                    flag = true;
                }
                l += rng.next_int_bounded(5) - rng.next_int_bounded(5);
                m += rng.next_int_bounded(5) - rng.next_int_bounded(5);
                while l < min_x || l >= min_x + 16 || m < min_z || m >= min_z + 16 {
                    l = j1 + rng.next_int_bounded(5) - rng.next_int_bounded(5);
                    m = k1 + rng.next_int_bounded(5) - rng.next_int_bounded(5);
                }
            }
        }
    }
    out
}

/// Profil de placement/lumière d'un mob qui n'a pas de spawn naturel en
/// biome mais apparaît dans une **surcharge de structure** (`spawn_overrides` :
/// `NetherFortressStructure.FORTRESS_ENEMIES`, `OceanMonument`, `SwampHut`,
/// `PillagerOutpost`…). Reprend `SpawnPlacements` + `checkSpawnRules` Vanilla ;
/// les poids/groupes viennent du JSON de la structure, pas d'ici.
pub fn structure_spawn_profile(kind: MobKind) -> Option<SpawnProfile> {
    let profile = match kind {
        // `SpawnPlacements`: ON_GROUND, `Monster.checkMonsterSpawnRules`.
        MobKind::WitherSkeleton => SpawnProfile {
            group: (5, 5),
            weight: 8,
            spawn_category: MobCategory::Monster,
            placement: SpawnPlacement::OnGround,
            light: SpawnLight::Dark,
            ground: GroundRule::Solid,
            cluster: 4,
            biome: BiomeRule::Any,
            dimension: Dimension::Nether,
        },
        // `Guardian.checkGuardianSpawnRules` : IN_WATER + difficulté non
        // paisible, `nextInt(20) == 0` ou ciel caché sous l'eau.
        MobKind::Guardian | MobKind::ElderGuardian => SpawnProfile {
            group: (2, 4),
            weight: 1,
            spawn_category: MobCategory::Monster,
            placement: SpawnPlacement::InWater,
            light: SpawnLight::Guardian,
            ground: GroundRule::Solid,
            cluster: 4,
            biome: BiomeRule::Any,
            dimension: Dimension::Overworld,
        },
        // `PatrollingMonster.checkPatrollingMonsterSpawnRules`.
        MobKind::Pillager => SpawnProfile {
            group: (1, 1),
            weight: 1,
            spawn_category: MobCategory::Monster,
            placement: SpawnPlacement::OnGround,
            light: SpawnLight::Patrolling,
            ground: GroundRule::Solid,
            cluster: 4,
            biome: BiomeRule::Any,
            dimension: Dimension::Overworld,
        },
        // `Animal.checkAnimalSpawnRules` (chat de hutte des marais).
        MobKind::Cat => SpawnProfile {
            group: (1, 1),
            weight: 1,
            spawn_category: MobCategory::Creature,
            placement: SpawnPlacement::OnGround,
            light: SpawnLight::Bright,
            ground: GroundRule::Grass,
            cluster: 4,
            biome: BiomeRule::Any,
            dimension: Dimension::Overworld,
        },
        _ => return None,
    };
    Some(profile)
}

/// Profil utilisé par `can_spawn_at` (naturel ou surcharge de structure).
fn spawn_rules_profile(kind: MobKind) -> Option<SpawnProfile> {
    spawn_profile(kind).or_else(|| structure_spawn_profile(kind))
}

/// Vrai si la règle de biome autorise la clé donnée.
pub fn biome_allows(rule: BiomeRule, key: &str) -> bool {
    match rule {
        BiomeRule::Any => true,
        BiomeRule::Only(keys) => keys.contains(&key),
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// checkSpawnRules simplifiés (`isSpawnPositionOk` + prédicats des entités)
// ─────────────────────────────────────────────────────────────────────────────

/// Bloc sans collision (`Level.noCollision` : l'eau et la lave n'ont pas de
/// forme de collision) — air, eau, lave, plantes.
fn is_open_block(block: u16) -> bool {
    is_passable(block) || block == BLOCK_LAVA
}

/// `NaturalSpawner.isValidEmptySpawnBlock` simplifié : sans collision pleine
/// et sans fluide (air ou plante ; eau/lave exclues).
fn is_empty_spawn_block(block: u16) -> bool {
    is_passable(block) && block != BLOCK_WATER && block != BLOCK_LAVA
}

/// L'AABB du mob ne doit intersecter aucune forme de collision
/// (`isValidSpawnPostitionForType` : `level.noCollision(type.getAABB(...))`).
fn collision_free(world: &World, kind: MobKind, x: i32, y: i32, z: i32) -> bool {
    let half = kind.width() / 2.0;
    let x0 = (x as f32 + 0.5 - half).floor() as i32;
    let x1 = (x as f32 + 0.5 + half).floor() as i32;
    let z0 = (z as f32 + 0.5 - half).floor() as i32;
    let z1 = (z as f32 + 0.5 + half).floor() as i32;
    let y1 = (y as f32 + kind.height() - 1.0e-4).floor() as i32;
    for by in y..=y1 {
        for bx in x0..=x1 {
            for bz in z0..=z1 {
                if !is_open_block(world.get_block_world(bx, by, bz)) {
                    return false;
                }
            }
        }
    }
    true
}

/// Placement (`isSpawnPositionOk`, `NaturalSpawner.java:296-321`) : sol porteur
/// + pieds/tête libres (`ON_GROUND`), eau/lave aux pieds avec au-dessus
/// traversable, puis AABB sans collision.
pub fn placement_ok(world: &World, kind: MobKind, x: i32, y: i32, z: i32) -> bool {
    let Some(profile) = spawn_profile(kind) else {
        return false;
    };
    match profile.placement {
        SpawnPlacement::OnGround => {
            let below = world.get_block_world(x, y - 1, z);
            if is_passable(below) || !profile.ground.allows(below) {
                return false;
            }
            if !is_empty_spawn_block(world.get_block_world(x, y, z)) {
                return false;
            }
            if !is_empty_spawn_block(world.get_block_world(x, y + 1, z)) {
                return false;
            }
        }
        SpawnPlacement::InWater => {
            if world.get_block_world(x, y, z) != BLOCK_WATER {
                return false;
            }
            if !is_open_block(world.get_block_world(x, y + 1, z)) {
                return false;
            }
        }
        SpawnPlacement::InLava => {
            if world.get_block_world(x, y, z) != BLOCK_LAVA {
                return false;
            }
            if !is_open_block(world.get_block_world(x, y + 1, z)) {
                return false;
            }
        }
    }
    collision_free(world, kind, x, y, z)
}

/// Contexte de tick du `NaturalSpawner` (Vanilla : `ServerLevel`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpawnEnv {
    /// Difficulté du monde (0 Paix, 1 Facile, 2 Normal, 3 Difficile) :
    /// `Monster.checkMonsterSpawnRules`/`checkAnyLightMonsterSpawnRules`
    /// refusent tous les monstres en Paix.
    pub difficulty: u8,
    /// `Level.skyDarken` (0..11) : `(int)((1 − d2·d0·d1) × 11)` de
    /// `Level.updateSkyBrightness` (voir [`sky_darken_for_time`]).
    pub sky_darken: u8,
    /// `Level.getThunderLevel(1.0F)` (déjà multiplié par la pluie) : > 0,9
    /// rend `isThundering()` vrai en Overworld (dimension à ciel).
    pub thunder_level: f32,
    /// `Level.getDayTime()` : phase de lune (`getMoonBrightness`) lue par
    /// `Slime.checkSlimeSpawnRules` et `DifficultyInstance`.
    pub day_time: i64,
}

impl Default for SpawnEnv {
    fn default() -> Self {
        Self {
            difficulty: 2,
            sky_darken: 0,
            thunder_level: 0.0,
            day_time: 0,
        }
    }
}

/// `DimensionType.MonsterSettings` : limite de blocklight et intervalle du
/// tirage `monster_spawn_light_level` (`UniformInt`/`ConstantInt`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MonsterSpawnRules {
    pub block_light_limit: u8,
    pub light_test_min: u8,
    pub light_test_max: u8,
}

/// Règles par dimension (données 1.20.1) : Overworld/End limite 0 et
/// `uniform 0..=7`, Nether limite 15 et constante 7.
pub fn monster_spawn_rules(dimension: Dimension) -> MonsterSpawnRules {
    match dimension {
        Dimension::Nether => MonsterSpawnRules {
            block_light_limit: 15,
            light_test_min: 7,
            light_test_max: 7,
        },
        Dimension::Overworld | Dimension::End => MonsterSpawnRules {
            block_light_limit: 0,
            light_test_min: 0,
            light_test_max: 7,
        },
    }
}

/// `DimensionType.timeOfDay(dayTime)` (0 = midi, 0.5 = minuit).
pub fn dimension_time_of_day(day_time: i64) -> f32 {
    let d0 = ((day_time as f64) / 24000.0 - 0.25).rem_euclid(1.0);
    let d1 = 0.5 - (d0 * std::f64::consts::PI).cos() / 2.0;
    ((d0 * 2.0 + d1) / 3.0) as f32
}

/// `Level.updateSkyBrightness` → `skyDarken` entier 0..11 à partir de
/// `dayTime`, `rainLevel` et `thunderLevel` (valeurs courantes `Level`).
pub fn sky_darken_for_time(day_time: i64, rain_level: f32, thunder_level: f32) -> u8 {
    let d0 = 1.0 - (rain_level.clamp(0.0, 1.0) * 5.0) / 16.0;
    let d1 = 1.0 - (thunder_level.clamp(0.0, 1.0) * 5.0) / 16.0;
    let cos = (dimension_time_of_day(day_time) * std::f32::consts::TAU).cos();
    let d2 = 0.5 + 2.0 * cos.clamp(-0.25, 0.25);
    (((1.0 - d2 * d0 * d1) * 11.0) as u8).min(11)
}

/// `LevelLightEngine.getRawBrightness(pos, subtract)` :
/// `max(block_light, sky_light − subtract)`.
pub fn raw_brightness(packed: u8, subtract: u8) -> u8 {
    let sky = crate::world::chunk::light::sky_light_of(packed);
    let block = crate::world::chunk::light::block_light_of(packed);
    block.max(sky.saturating_sub(subtract))
}

/// `Monster.isDarkEnoughToSpawn` (Monster.java:81-94) avec un flux d'aléa
/// explicite (ordre des tirages Vanilla : `nextInt(32)`, puis éventuel
/// `nextInt(8)` de `UniformInt 0..7`).
pub fn monster_is_dark_enough(
    packed: u8,
    rules: MonsterSpawnRules,
    env: SpawnEnv,
    thundering: bool,
    rng: &mut u32,
) -> bool {
    let sky = crate::world::chunk::light::sky_light_of(packed);
    let block = crate::world::chunk::light::block_light_of(packed);
    if i32::from(sky) > rand_int(rng, 32) as i32 {
        return false;
    }
    if rules.block_light_limit < 15 && block > rules.block_light_limit {
        return false;
    }
    let j = if thundering {
        raw_brightness(packed, 10)
    } else {
        raw_brightness(packed, env.sky_darken)
    };
    let sample = if rules.light_test_min == rules.light_test_max {
        rules.light_test_min
    } else {
        rules.light_test_min
            + rand_int(rng, rules.light_test_max as u32 - rules.light_test_min as u32 + 1) as u8
    };
    j <= sample
}

/// `Animal.isBrightEnoughToSpawn` : `getRawBrightness(pos, 0) > 8`.
pub fn animal_is_bright_enough(packed: u8) -> bool {
    raw_brightness(packed, 0) > 8
}

/// Niveau de la mer et `min_y` du générateur de la dimension du monde, en
/// coordonnées locales moteur (`sea_level_local = sea_level + min_y`) ; repli
/// sur les constantes Overworld 1.20.1 si le générateur est indisponible.
fn world_vertical(world: &World) -> (i32, i32) {
    let seed = world.generator.seed() as i64;
    crate::world::gen::with_world_gen_dim(seed, world.dimension, |g| {
        (
            g.gen_settings.sea_level - g.settings.min_y,
            g.settings.min_y,
        )
    })
    .unwrap_or((SEA_LEVEL, SEA_LEVEL - 63))
}

fn world_sea_level(world: &World) -> i32 {
    world_vertical(world).0
}

/// `WorldgenRandom.seedSlimeChunk(cx, cz, seed, 987234911L)` +
/// `nextInt(10) == 0` (graine du chunk slime, `RandomSource.create` =
/// `LegacyRandomSource`).
pub fn slime_chunk_seed(world_seed: i64, cx: i32, cz: i32) -> i64 {
    // Arithmétique `int` Java (débordement modulo 2³²) avant conversion `long`,
    // comme dans `WorldgenRandom.seedSlimeChunk`.
    let x1 = cx.wrapping_mul(cx).wrapping_mul(4_987_142) as i64;
    let x2 = cx.wrapping_mul(5_947_611) as i64;
    let z1 = (cz.wrapping_mul(cz) as i64).wrapping_mul(4_392_871);
    let z2 = cz.wrapping_mul(389_711) as i64;
    world_seed
        .wrapping_add(x1)
        .wrapping_add(x2)
        .wrapping_add(z1)
        .wrapping_add(z2)
        ^ 987_234_911i64
}

/// Vrai si `(cx, cz)` est un chunk slime pour `world_seed`.
pub fn is_slime_chunk(world_seed: i64, cx: i32, cz: i32) -> bool {
    LegacyRandomSource::new(slime_chunk_seed(world_seed, cx, cz))
        .next_int_bounded(10)
        == 0
}

/// `WaterAnimal.checkSurfaceWaterAnimalSpawnRules` (sans les fluides/blocs
/// déjà résolus) : `y ∈ [sea_level − 13, sea_level]`, eau sous les pieds et
/// au-dessus de la tête.
pub fn water_surface_rule(y: i32, sea_level: i32, below: u16, above: u16) -> bool {
    y >= sea_level - 13 && y <= sea_level && below == BLOCK_WATER && above == BLOCK_WATER
}

/// `TropicalFish.checkTropicalFishSpawnRules` : eau dessous/au-dessus et biome
/// `#allows_tropical_fish_spawns_at_any_height` (`minecraft:lush_caves`) ou
/// règle de surface `WaterAnimal`.
pub fn tropical_fish_rule(
    biome_key: Option<&str>,
    y: i32,
    sea_level: i32,
    below: u16,
    above: u16,
) -> bool {
    below == BLOCK_WATER
        && above == BLOCK_WATER
        && (biome_key == Some("minecraft:lush_caves")
            || water_surface_rule(y, sea_level, below, above))
}

/// `Drowned.checkDrownedSpawnRules` après le test `fluidState(below).is(WATER)`
/// et le calcul de `flag` (difficulté + sombre) : tirage `nextInt(15)` en
/// rivière (`#more_frequent_drowned_spawns`), sinon `nextInt(40)` et
/// `y < sea_level − 5`.
pub fn drowned_rule(
    biome_key: Option<&str>,
    y: i32,
    sea_level: i32,
    flag: bool,
    rng: &mut u32,
) -> bool {
    let river = matches!(
        biome_key,
        Some("minecraft:river" | "minecraft:frozen_river")
    );
    if river {
        rand_int(rng, 15) == 0 && flag
    } else {
        rand_int(rng, 40) == 0 && y < sea_level - 5 && flag
    }
}

/// `Slime.checkSlimeSpawnRules` : branche de surface (marais/mangrove,
/// `y` Vanilla ∈ ]50, 70[, `nextFloat() < 0.5`, `nextFloat() <
/// moon_brightness`, `getMaxLocalRawBrightness <= nextInt(8)`) avec les
/// tirages dans l'ordre Java exact.
pub fn slime_surface_rule(
    biome_key: Option<&str>,
    vanilla_y: i32,
    raw_brightness: u8,
    moon_brightness: f32,
    rng: &mut u32,
) -> bool {
    let swamp = matches!(
        biome_key,
        Some("minecraft:swamp" | "minecraft:mangrove_swamp")
    );
    if swamp
        && vanilla_y > 50
        && vanilla_y < 70
        && rand01(rng) < 0.5
        && rand01(rng) < moon_brightness
    {
        let threshold = rand_int(rng, 8) as u8;
        if raw_brightness <= threshold {
            return true;
        }
    }
    false
}

/// Branche chunk slime de `Slime.checkSlimeSpawnRules` : `nextInt(10) == 0`
/// (toujours tiré après l'échec de la branche de surface), chunk slime et
/// `y` Vanilla `< 40`.
pub fn slime_chunk_rule(
    world_seed: i64,
    cx: i32,
    cz: i32,
    vanilla_y: i32,
    rng: &mut u32,
) -> bool {
    let roll = rand_int(rng, 10) == 0;
    roll && vanilla_y < 40 && is_slime_chunk(world_seed, cx, cz)
}

/// `LevelReader.canSeeSkyFromBelowWater` : ciel visible à `y` ou, sous le
/// niveau de la mer, ciel visible au niveau de la mer puis aucun bloc opaque
/// entre `y` et la surface (liquides exclus).
fn can_see_sky_from_below_water(world: &World, x: i32, y: i32, z: i32, sea_level: i32) -> bool {
    let sky_visible = |yy: i32| {
        crate::world::chunk::light::sky_light_of(world.get_light_world(x, yy, z)) >= 15
    };
    if y >= sea_level {
        return sky_visible(y);
    }
    if !sky_visible(sea_level) {
        return false;
    }
    for yy in ((y + 1)..sea_level).rev() {
        let block = world.get_block_world(x, yy, z);
        if !is_open_block(block) {
            return false;
        }
    }
    true
}

/// Évalue `checkSpawnRules` pour un type de règle de lumière à une position.
fn light_check_ok(
    world: &World,
    profile: &SpawnProfile,
    x: i32,
    y: i32,
    z: i32,
    env: SpawnEnv,
    rng: &mut u32,
) -> bool {
    match profile.light {
        SpawnLight::Any => env.difficulty > 0,
        SpawnLight::Dark => {
            if env.difficulty == 0 {
                return false;
            }
            let packed = world.get_light_world(x, y, z);
            let thundering =
                world.dimension == Dimension::Overworld && env.thunder_level > 0.9;
            monster_is_dark_enough(
                packed,
                monster_spawn_rules(world.dimension),
                env,
                thundering,
                rng,
            )
        }
        SpawnLight::Bright => animal_is_bright_enough(world.get_light_world(x, y, z)),
        SpawnLight::BatDark => {
            if y >= SEA_LEVEL {
                return false;
            }
            let packed = world.get_light_world(x, y, z);
            let i = raw_brightness(packed, env.sky_darken);
            // `else if (random.nextBoolean()) return false;`
            if rand_int(rng, 2) != 0 {
                return false;
            }
            i <= rand_int(rng, 4) as u8
        }
        SpawnLight::GlowDeep => {
            if y > SEA_LEVEL - 33 {
                return false;
            }
            let packed = world.get_light_world(x, y, z);
            raw_brightness(packed, 0) == 0 && world.get_block_world(x, y, z) == BLOCK_WATER
        }
        SpawnLight::DarkSky => {
            if env.difficulty == 0 {
                return false;
            }
            let packed = world.get_light_world(x, y, z);
            let thundering =
                world.dimension == Dimension::Overworld && env.thunder_level > 0.9;
            if !monster_is_dark_enough(
                packed,
                monster_spawn_rules(world.dimension),
                env,
                thundering,
                rng,
            ) {
                return false;
            }
            // `canSeeSky(pos)` : skylight 15 (`BlockAndTintGetter.canSeeSky`).
            crate::world::chunk::light::sky_light_of(packed) >= 15
        }
        SpawnLight::Patrolling => {
            if env.difficulty == 0 {
                return false;
            }
            let packed = world.get_light_world(x, y, z);
            crate::world::chunk::light::block_light_of(packed) <= 8
        }
        SpawnLight::WaterSurface => {
            let sea = world_sea_level(world);
            water_surface_rule(
                y,
                sea,
                world.get_block_world(x, y - 1, z),
                world.get_block_world(x, y + 1, z),
            )
        }
        SpawnLight::TropicalFish => {
            let sea = world_sea_level(world);
            let key = biome_key_at(world, x, y, z);
            tropical_fish_rule(
                key,
                y,
                sea,
                world.get_block_world(x, y - 1, z),
                world.get_block_world(x, y + 1, z),
            )
        }
        SpawnLight::Drowned => {
            if world.get_block_world(x, y - 1, z) != BLOCK_WATER {
                return false;
            }
            if env.difficulty == 0 {
                return false;
            }
            let packed = world.get_light_world(x, y, z);
            let thundering =
                world.dimension == Dimension::Overworld && env.thunder_level > 0.9;
            let dark = monster_is_dark_enough(
                packed,
                monster_spawn_rules(world.dimension),
                env,
                thundering,
                rng,
            );
            let flag = dark && world.get_block_world(x, y, z) == BLOCK_WATER;
            let sea = world_sea_level(world);
            let key = biome_key_at(world, x, y, z);
            drowned_rule(key, y, sea, flag, rng)
        }
        SpawnLight::Guardian => {
            // Ordre Java : `nextInt(20)` est consommé avant le test de
            // difficulté (premier opérande du `&&`).
            let roll = rand_int(rng, 20) == 0;
            let sea = world_sea_level(world);
            if !(roll || !can_see_sky_from_below_water(world, x, y, z, sea)) {
                return false;
            }
            if env.difficulty == 0 {
                return false;
            }
            world.get_block_world(x, y, z) == BLOCK_WATER
                && world.get_block_world(x, y - 1, z) == BLOCK_WATER
        }
        SpawnLight::Slime => {
            if env.difficulty == 0 {
                return false;
            }
            let min_y = world_vertical(world).1;
            let vanilla_y = y + min_y;
            let key = biome_key_at(world, x, y, z);
            let packed = world.get_light_world(x, y, z);
            let raw = raw_brightness(packed, env.sky_darken);
            let moon = crate::ui::hud::moon_brightness(env.day_time);
            if slime_surface_rule(key, vanilla_y, raw, moon, rng) {
                return true;
            }
            let seed = world.generator.seed() as i64;
            let cx = x.div_euclid(CHUNK_SIZE_X as i32);
            let cz = z.div_euclid(CHUNK_SIZE_Z as i32);
            slime_chunk_rule(seed, cx, cz, vanilla_y, rng)
        }
        SpawnLight::TurtleBright => {
            if y >= world_sea_level(world) + 4 {
                return false;
            }
            animal_is_bright_enough(world.get_light_world(x, y, z))
        }
        SpawnLight::Ocelot => {
            if env.difficulty == 0 {
                return false;
            }
            rand_int(rng, 3) != 0
        }
    }
}

/// `Mob.isSunBurnTick` : ciel visible à une position (heightmap
/// `WORLD_SURFACE` moteur). Exposé pour la combustion au soleil des mobs
/// (Phantom).
pub fn sky_visible_at(world: &World, x: i32, y: i32, z: i32) -> bool {
    y >= column_surface(world, x, z)
}

/// Hauteur (y local) du dernier bloc non-air de la colonne, lue dans le chunk
/// chargé : équivalent moteur de la heightmap `WORLD_SURFACE` pour le critère
/// de ciel, sans le coût du bruit worldgen (`World::get_height` ≈ 1,7 ms).
/// Repli worldgen si le chunk n'est pas chargé.
fn column_surface(world: &World, x: i32, z: i32) -> i32 {
    let cx = x.div_euclid(CHUNK_SIZE_X as i32);
    let cz = z.div_euclid(CHUNK_SIZE_Z as i32);
    if let Some(chunk) = world.get_chunk(cx, cz) {
        if let Ok(chunk) = chunk.lock() {
            let lx = x.rem_euclid(CHUNK_SIZE_X as i32) as usize;
            let lz = z.rem_euclid(CHUNK_SIZE_Z as i32) as usize;
            for y in (1..CHUNK_SIZE_Y).rev() {
                if chunk.get_block(lx, y, lz) != BLOCK_AIR {
                    return y as i32;
                }
            }
            return 0;
        }
    }
    world.get_height(x as f32 + 0.5, z as f32 + 0.5)
}

/// Règle de spawn complète pour un mob à une position : placement, lumière
/// (`checkSpawnRules` sur la lumière réelle du monde, la difficulté et
/// l'orage) et biome (si connu). Équivalent de
/// `isValidSpawnPostitionForType` + `isValidPositionForMob`.
pub fn can_spawn_at(
    world: &World,
    kind: MobKind,
    x: i32,
    y: i32,
    z: i32,
    env: SpawnEnv,
    rng: &mut u32,
) -> bool {
    let Some(profile) = spawn_rules_profile(kind) else {
        return false;
    };
    if !placement_ok(world, kind, x, y, z) {
        return false;
    }
    if !light_check_ok(world, &profile, x, y, z, env, rng) {
        return false;
    }
    if let Some(key) = biome_key_at(world, x, y, z) {
        if !biome_allows(profile.biome, key) {
            return false;
        }
    }
    true
}

// ─────────────────────────────────────────────────────────────────────────────
// Table du biome (`Biome.getMobSettings` : `spawners` des JSON)
// ─────────────────────────────────────────────────────────────────────────────

/// Enregistrement de biome au point bloc, si les données worldgen sont
/// chargées. `y` moteur (local) → `y + settings.min_y` Vanilla (le générateur
/// indexe en coordonnées Vanilla, `min_y` = −64 dans l'Overworld).
fn biome_record_at(world: &World, x: i32, y: i32, z: i32) -> Option<&'static Biome> {
    let seed = world.generator.seed() as i64;
    let id = crate::world::gen::with_world_gen_dim(seed, world.dimension, |g| {
        g.biome_at(x, y + g.settings.min_y, z)
    })?;
    crate::world::gen::biome::biome(id)
}

/// Clé de biome (`minecraft:plains`) au point bloc, si connue.
fn biome_key_at(world: &World, x: i32, y: i32, z: i32) -> Option<&'static str> {
    biome_record_at(world, x, y, z).map(|b| b.key)
}

/// Lit `spawners[catégorie]` (`MobSpawnSettings.SpawnerData` : `type`,
/// `weight`, `minCount`, `maxCount`). Les entités non implémentées sont
/// ignorées ; une entrée absente ou vide donne une liste vide (catégorie
/// silencieuse dans ce biome).
fn parse_spawner_list(list: &[Value]) -> Vec<SpawnerData> {
    let mut out = Vec::new();
    for entry in list {
        let Some(kind) = entry
            .get("type")
            .and_then(|v| v.as_str())
            .and_then(MobKind::from_name)
        else {
            continue;
        };
        let weight = entry.get("weight").and_then(|v| v.as_u64()).unwrap_or(1) as u32;
        let min = entry
            .get("minCount")
            .and_then(|v| v.as_u64())
            .unwrap_or(1)
            .clamp(1, u8::MAX as u64) as u8;
        let max = entry
            .get("maxCount")
            .and_then(|v| v.as_u64())
            .unwrap_or(min as u64)
            .clamp(min as u64, u8::MAX as u64) as u8;
        out.push(SpawnerData {
            kind,
            weight,
            min,
            max,
        });
    }
    out
}

fn parse_spawners(spawners: &Value, category: MobCategory) -> Vec<SpawnerData> {
    let Some(list) = spawners
        .get(category_name(category))
        .and_then(|v| v.as_array())
    else {
        return Vec::new();
    };
    parse_spawner_list(list)
}

/// Surcharge `spawn_overrides[catégorie]` d'une structure :
/// `(bounding_box_piece, spawns)`. `bounding_box_piece = true` pour `"piece"`
/// (`structureHasPieceAt`), faux pour `"full"` (boîte du start).
fn parse_spawn_override(
    overrides: &Value,
    category: MobCategory,
) -> Option<(bool, Vec<SpawnerData>)> {
    let entry = overrides.get(category_name(category))?;
    if entry.is_null() {
        return None;
    }
    let piece = entry.get("bounding_box").and_then(|v| v.as_str()) == Some("piece");
    let spawns = entry
        .get("spawns")
        .and_then(|v| v.as_array())
        .map(|list| parse_spawner_list(list))
        .unwrap_or_default();
    Some((piece, spawns))
}

/// `StructureManager.getAllStructuresAt(pos)` + `ChunkGenerator.getMobsAt` :
/// première surcharge de structure qui contient `(x, y, z)` (coordonnées
/// moteur, `y` local converti en `Y` Vanilla pour les boîtes worldgen) pour
/// la catégorie demandée. `Some(vec![])` = catégorie explicitement interdite
/// dans cette structure (cité ancienne, monument…).
fn structure_spawn_override(
    world: &World,
    x: i32,
    y: i32,
    z: i32,
    category: MobCategory,
) -> Option<Vec<SpawnerData>> {
    let seed = world.generator.seed() as i64;
    let dimension = world.dimension;
    crate::world::gen::with_world_gen_dim(seed, dimension, |g| {
        let vy = y + g.settings.min_y;
        let cx = x >> 4;
        let cz = z >> 4;
        for start in g.structure_starts_for_chunk(cx, cz) {
            let def = &g.structures.structures[start.structure];
            let Some((piece_mode, spawns)) =
                parse_spawn_override(&def.spawn_overrides, category)
            else {
                continue;
            };
            let inside = if piece_mode {
                start
                    .pieces
                    .iter()
                    .any(|piece| piece.base().bounding_box.is_inside(x, vy, z))
            } else {
                start.bounding_box.is_inside(x, vy, z)
            };
            if inside {
                return Some(spawns);
            }
        }
        None
    })
    .flatten()
}

// ── `MobSpawnCost` / `PotentialCalculator` (`NaturalSpawner.SpawnState`) ────

/// `MobSpawnSettings.MobSpawnCost` : `(energy_budget, charge)`.
fn biome_mob_spawn_cost(biome: &Biome, kind: MobKind) -> Option<(f64, f64)> {
    let entry = biome.spawn_costs.get(kind.name())?;
    let energy_budget = entry.get("energy_budget")?.as_f64()?;
    let charge = entry.get("charge")?.as_f64()?;
    Some((energy_budget, charge))
}

fn spawn_cost_at(world: &World, kind: MobKind, x: i32, y: i32, z: i32) -> Option<(f64, f64)> {
    let biome = biome_record_at(world, x, y, z)?;
    biome_mob_spawn_cost(biome, kind)
}

/// `PotentialCalculator` + charges accumulées par `NaturalSpawner.SpawnState`
/// pendant un cycle de spawn. Les charges des mobs existants (non persistants)
/// sont initialisées une fois par cycle ; chaque apparition ajoute la sienne.
#[derive(Clone, Debug, Default, PartialEq)]
struct SpawnPotential {
    /// `(x, y, z, charge)` (coordonnées bloc).
    charges: Vec<(i32, i32, i32, f64)>,
}

impl SpawnPotential {
    fn new(mobs: &[Mob], world: &World) -> Self {
        let mut out = Self::default();
        for mob in mobs {
            if mob.persistence_required
                || mob.requires_custom_persistence()
                || mob.kind.category() == MobCategory::Misc
            {
                // `isPersistenceRequired() || requiresCustomPersistence()`.
                continue;
            }
            let x = mob.position.x.floor() as i32;
            let y = mob.position.y.floor() as i32;
            let z = mob.position.z.floor() as i32;
            out.add_charge(world, mob.kind, x, y, z);
        }
        out
    }

    /// `PotentialCalculator.getPotentialEnergyChange(pos, charge)`.
    fn potential_energy_change(&self, x: i32, y: i32, z: i32, charge: f64) -> f64 {
        if charge == 0.0 {
            return 0.0;
        }
        let mut total = 0.0f64;
        for &(cx, cy, cz, c) in &self.charges {
            let dx = (cx - x) as f64;
            let dy = (cy - y) as f64;
            let dz = (cz - z) as f64;
            let dist2 = dx * dx + dy * dy + dz * dz;
            if dist2 == 0.0 {
                return f64::INFINITY;
            }
            total += c / dist2.sqrt();
        }
        total * charge
    }

    fn can_spawn(&self, world: &World, kind: MobKind, x: i32, y: i32, z: i32) -> bool {
        let Some((budget, charge)) = spawn_cost_at(world, kind, x, y, z) else {
            return true;
        };
        self.potential_energy_change(x, y, z, charge) <= budget
    }

    fn add_charge(&mut self, world: &World, kind: MobKind, x: i32, y: i32, z: i32) {
        if let Some((_, charge)) = spawn_cost_at(world, kind, x, y, z) {
            if charge != 0.0 {
                self.charges.push((x, y, z, charge));
            }
        }
    }
}

/// Table de référence (repli sans données worldgen) : les mobs de la catégorie
/// et de la dimension, dans l'ordre du registre.
fn fallback_spawners(category: MobCategory, dimension: Dimension) -> Vec<SpawnerData> {
    MobKind::ALL
        .iter()
        .filter_map(|&kind| {
            let profile = spawn_profile(kind)?;
            if profile.spawn_category != category || profile.dimension != dimension {
                return None;
            }
            Some(SpawnerData {
                kind,
                weight: profile.weight as u32,
                min: profile.group.0,
                max: profile.group.1,
            })
        })
        .collect()
}

/// Liste de spawn d'une catégorie à une position : table du biome (VÉRITÉ
/// `Biome.getMobSettings`), sinon table de référence filtrée par la règle de
/// biome. En rivière, 98 % des `water_ambient` sont refusés
/// (`BiomeTags.REDUCED_WATER_AMBIENT_SPAWNS`, `NaturalSpawner.java:251-254`).
fn spawners_at(
    world: &World,
    x: i32,
    y: i32,
    z: i32,
    category: MobCategory,
    rng: &mut u32,
) -> Vec<SpawnerData> {
    // `ChunkGenerator.getMobsAt` : surcharge de structure prioritaire.
    if let Some(override_list) = structure_spawn_override(world, x, y, z, category) {
        return override_list;
    }
    let record = biome_record_at(world, x, y, z);
    if let Some(biome) = record {
        if !biome.spawners.is_null() {
            if category == MobCategory::WaterAmbient
                && matches!(biome.key, "minecraft:river" | "minecraft:frozen_river")
                && rand01(rng) < 0.98
            {
                return Vec::new();
            }
            return parse_spawners(&biome.spawners, category);
        }
    }
    fallback_spawners(category, world.dimension)
        .into_iter()
        .filter(|entry| {
            record.map_or(true, |biome| {
                spawn_profile(entry.kind).map_or(false, |p| biome_allows(p.biome, biome.key))
            })
        })
        .collect()
}

// ─────────────────────────────────────────────────────────────────────────────
// Algorithme de spawn (`NaturalSpawner.spawnForChunk` → `spawnCategoryForPosition`)
// ─────────────────────────────────────────────────────────────────────────────

/// Taille de groupe tirée (`SpawnerData.minCount + random.nextInt(1 + max −
/// min)`, `NaturalSpawner.java:164`).
pub fn group_size(min: u8, max: u8, rng: &mut u32) -> u32 {
    debug_assert!(min >= 1 && min <= max);
    min as u32 + rand_int(rng, 1 + (max - min) as u32)
}

/// Tirage pondéré (`WeightedRandomList.getRandom` : total puis soustraction).
pub fn weighted_pick(rng: &mut u32, list: &[SpawnerData]) -> Option<SpawnerData> {
    let total: u32 = list.iter().map(|entry| entry.weight).sum();
    if total == 0 {
        return None;
    }
    let mut roll = rand_int(rng, total);
    for entry in list {
        if roll < entry.weight {
            return Some(*entry);
        }
        roll -= entry.weight;
    }
    list.last().copied()
}

/// Position de départ d'une section : `getRandomPosWithin`
/// (`NaturalSpawner.java:273-280`) — x/z d'une colonne (section 16×16
/// implicite) à 24-48 blocs du joueur, y uniforme entre le fond et la
/// surface + 1.
fn random_spawn_pos(world: &World, player: Vector3<f32>, rng: &mut u32) -> (i32, i32, i32) {
    let angle = rand01(rng) * std::f32::consts::TAU;
    let dist = SPAWN_MIN_DISTANCE + rand01(rng) * (SPAWN_MAX_DISTANCE - SPAWN_MIN_DISTANCE);
    let x = (player.x + angle.cos() * dist).floor() as i32;
    let z = (player.z + angle.sin() * dist).floor() as i32;
    let surface = column_surface(world, x, z);
    let span = (surface + 1).max(1) as u32;
    let y = 1 + rand_int(rng, span) as i32;
    (x, y, z)
}

/// `Sheep.getRandomSheepColor` (`Sheep.java:321-334`) : `nextInt(100)` puis
/// `nextInt(500)` dans la branche blanche/rose (toujours consommé).
pub fn random_sheep_color(rng: &mut u32) -> SheepColor {
    let i = rand_int(rng, 100);
    if i < 5 {
        SheepColor::Black
    } else if i < 10 {
        SheepColor::Gray
    } else if i < 15 {
        SheepColor::LightGray
    } else if i < 18 {
        SheepColor::Brown
    } else if rand_int(rng, 500) == 0 {
        SheepColor::Pink
    } else {
        SheepColor::White
    }
}

/// `AgeableMob.AgeableMobGroupData` (et `Rabbit`/`FoxGroupData`) partagé entre
/// les membres d'un même groupe de `spawnCategoryForPosition`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct NaturalGroup {
    should_spawn_baby: bool,
    baby_chance: f32,
    group_size: i32,
    /// Variante partagée par le groupe (lapin / renard).
    variant: Option<NaturalGroupVariant>,
    /// `Zombie.ZombieGroupData.isBaby` : tirage 5 % du premier zombie du
    /// groupe, partagé par les suivants (`canSpawnJockey` toujours vrai).
    zombie_baby: Option<bool>,
    /// `Spider.SpiderEffectsGroupData.effect` (difficulté Hard, partagé).
    spider_effect: Option<&'static str>,
    /// Le groupe d'araignées a déjà tiré ses effets (`SpiderEffectsGroupData`
    /// n'est créé qu'au premier membre).
    spider_effect_rolled: bool,
}

impl Default for NaturalGroup {
    fn default() -> Self {
        Self {
            should_spawn_baby: false,
            baby_chance: 0.05,
            group_size: 0,
            variant: None,
            zombie_baby: None,
            spider_effect: None,
            spider_effect_rolled: false,
        }
    }
}

/// Compagnons créés par `finalizeSpawn` (`Zombie` jockey, squelette
/// d'araignée) et poule existante à marquer comme jockey.
#[derive(Default)]
struct FinalizeExtras {
    companions: Vec<Mob>,
    mark_chicken: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum NaturalGroupVariant {
    Rabbit(RabbitVariant),
    Fox(FoxVariant),
}

/// Date courante UTC `(mois, jour)` pour les décorations d'Halloween
/// (`LocalDate.now()` Vanilla lit la date locale ; le moteur headless utilise
/// UTC pour rester déterministe sur un même instant, écart documenté).
fn current_utc_month_day() -> (u32, u32) {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86_400);
    // `civil_from_days` (Hinnant) : jours depuis 1970-01-01 → (année, mois, jour).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let _ = if m <= 2 { y + 1 } else { y };
    (m as u32, d as u32)
}

/// Mobs `AgeableMob` (animaux et villageois) : le groupe suit
/// `AgeableMob.finalizeSpawn`.
fn is_ageable_kind(kind: MobKind) -> bool {
    kind.is_ageable()
}

/// `NaturalSpawner` → `mob.finalizeSpawn(...)` pour un mob naturellement
/// apparu (1.20.1) : groupe/bébés, variantes, couleur de mouton, gènes de
/// panda, taille des slimes. `group` est `None` au début de chaque tentative
/// de marche (`spawnCategoryForPosition`, variable locale de la boucle `k`).
fn finalize_natural_spawn(
    mob: &mut Mob,
    world: &World,
    env: SpawnEnv,
    group: &mut Option<NaturalGroup>,
    rng: &mut u32,
    existing_chicken: Option<usize>,
    current_index: usize,
) -> FinalizeExtras {
    // `Mob.finalizeSpawn` (Mob.java:1029-1031) : bonus permanent de
    // `FOLLOW_RANGE` (`triangle(0, 0.11485)`, `MULTIPLY_BASE`). Le tirage est
    // fait avant les tirages propres à l'espèce (l'ordre de `super.finalizeSpawn`
    // varie selon les sous-classes Vanilla — écart d'ordre RNG documenté, les
    // valeurs restent dans la distribution Vanilla).
    mob.apply_random_spawn_bonus(rng);
    let mut extras = FinalizeExtras::default();
    let kind = mob.kind;
    let spawn_x = mob.position.x.floor() as i32;
    let spawn_z = mob.position.z.floor() as i32;
    let local_difficulty = |world: &World, x: i32, z: i32| {
        crate::ui::hud::difficulty_instance(
            env.difficulty as i32,
            env.day_time,
            world.inhabited_time_at(x, z),
            crate::ui::hud::moon_brightness(env.day_time),
        )
    };
    if matches!(kind, MobKind::Slime | MobKind::MagmaCube) {
        // `Slime.finalizeSpawn` (Slime.java:298-307).
        let mut i = rand_int(rng, 3) as i32;
        if i < 2 {
            let (_, special) = local_difficulty(world, spawn_x, spawn_z);
            if rand01(rng) < 0.5 * special {
                i += 1;
            }
        }
        let size = 1 << i;
        mob.set_slime_size(size, true);
        return extras;
    }
    if kind == MobKind::Sheep {
        // `Sheep.finalizeSpawn` : `setColor(getRandomSheepColor(random))`.
        mob.variants.sheep_color = Some(random_sheep_color(rng));
    }
    if kind == MobKind::Panda {
        // `Panda.finalizeSpawn` : gènes principal/caché avant `super`.
        let main = PandaGene::get_random(rng);
        let hidden = PandaGene::get_random(rng);
        mob.variants.panda_main_gene = Some(main);
        mob.variants.panda_hidden_gene = Some(hidden);
        mob.health = mob.max_health();
    }
    if kind == MobKind::Parrot {
        // `Parrot.finalizeSpawn` : `Util.getRandom(Variant.values(), random)`.
        let variant = ParrotVariant::ALL[rand_int(rng, ParrotVariant::ALL.len() as u32) as usize];
        mob.variants.parrot = Some(variant);
    }
    if kind == MobKind::Frog {
        // `Frog.finalizeSpawn` : variante selon les tags de biome.
        if let Some(st) = mob.frog.as_mut() {
            st.variant = frog_variant_at_world(world, mob.position);
        }
    }
    if kind.is_zombie() {
        // `Zombie.finalizeSpawn` (Zombie.java:414-463) + `ZombieGroupData`.
        let (_, special) = local_difficulty(world, spawn_x, spawn_z);
        if rand01(rng) < 0.55 * special {
            mob.can_pick_up_loot = true;
        }
        let baby = match group.as_ref().and_then(|g| g.zombie_baby) {
            Some(b) => b,
            None => {
                let b = rand01(rng) < 0.05;
                let g = group.get_or_insert(NaturalGroup {
                    zombie_baby: Some(b),
                    ..NaturalGroup::default()
                });
                g.zombie_baby = Some(b);
                b
            }
        };
        if baby {
            mob.set_baby(true);
            // `canSpawnJockey` (toujours vrai pour `ZombieGroupData`) :
            // 5 % sur une poule existante libre, sinon 5 % de créer une poule.
            if rand01(rng) < 0.05 {
                if let Some(idx) = existing_chicken {
                    mob.ai.riding = Some(idx);
                    extras.mark_chicken = Some(idx);
                }
            } else if rand01(rng) < 0.05 {
                let mut chicken = Mob::new(MobKind::Chicken, mob.position, rng);
                chicken.yaw = mob.yaw;
                chicken.prev_yaw = mob.yaw;
                chicken.head_yaw = mob.yaw;
                chicken.prev_head_yaw = mob.yaw;
                chicken.prev_position = mob.position;
                chicken.chicken_jockey = true;
                mob.ai.riding = Some(current_index + 1);
                extras.companions.push(chicken);
            }
        }
        // `supportsBreakDoorGoal` : `Drowned` renvoie faux (pas de tirage) ;
        // les autres zombies tirent `nextFloat() < f × 0.1`.
        if kind != MobKind::Drowned {
            mob.ai.can_break_doors = rand01(rng) < special * 0.1;
        }
        // `populateDefaultEquipmentSlots` / `populateDefaultEquipmentEnchantments` :
        //   - Zombie/Husk/ZombieVillager (héritent de Zombie) : armure commune
        //     (`Mob.populateDefaultEquipmentSlots`) puis arme de Zombie ;
        //   - Drowned : surcharge sans `super` (arme déjà tirée dans
        //     `Mob::new` via `apply_spawn_equipment`, pas d'armure) ;
        //   - ZombifiedPiglin : surcharge → épée en or systématique, pas d'armure ;
        // tous reçoivent ensuite les enchantements de `Mob`.
        let hard = env.difficulty == 3;
        match kind {
            MobKind::Zombie | MobKind::Husk | MobKind::ZombieVillager => {
                mob.spawn_generic_armor_slots(rng, special, hard);
                mob.spawn_zombie_weapon(rng, hard);
            }
            MobKind::ZombifiedPiglin => {
                if mob.equipment.main_hand.is_empty() {
                    if let Some(id) = crate::minecraft_data::item_id_by_name("golden_sword") {
                        mob.equipment.main_hand.stack =
                            crate::inventory::ItemStack::new_item(id as u16, 1);
                    }
                }
            }
            _ => {}
        }
        mob.spawn_enchant_equipment(rng, special);
        let (month, day) = current_utc_month_day();
        mob.apply_halloween_head(rng, month, day);
        mob.handle_zombie_spawn_attributes(rng, special);
        return extras;
    }
    if matches!(kind, MobKind::Skeleton | MobKind::Stray | MobKind::WitherSkeleton) {
        // `AbstractSkeleton.finalizeSpawn` (l. 134-154) : armure commune + arc
        // (déjà posés dans `Mob::new`), enchantements (sauf WitherSkeleton qui
        // surcharge en vide), ramassage de butin (`nextFloat < 0,55 × special`)
        // et tête d'Halloween. `WitherSkeleton.populateDefaultEquipmentSlots`
        // remplace l'arc par une épée en pierre sans appeler `super` : pas
        // d'armure commune pour lui.
        let (_, special) = local_difficulty(world, spawn_x, spawn_z);
        if kind != MobKind::WitherSkeleton {
            mob.spawn_generic_armor_slots(rng, special, env.difficulty == 3);
        }
        if kind != MobKind::WitherSkeleton {
            mob.spawn_enchant_equipment(rng, special);
        }
        if rand01(rng) < 0.55 * special {
            mob.can_pick_up_loot = true;
        }
        let (month, day) = current_utc_month_day();
        mob.apply_halloween_head(rng, month, day);
        return extras;
    }
    if matches!(kind, MobKind::Spider | MobKind::CaveSpider) {
        // `Spider.finalizeSpawn` (Spider.java:141-168).
        if rand_int(rng, 100) == 0 {
            let mut skeleton = Mob::new(MobKind::Skeleton, mob.position, rng);
            skeleton.yaw = mob.yaw;
            skeleton.prev_yaw = mob.yaw;
            skeleton.head_yaw = mob.yaw;
            skeleton.prev_head_yaw = mob.yaw;
            skeleton.prev_position = mob.position;
            skeleton.ai.riding = Some(current_index);
            // `skeleton.finalizeSpawn(...)` (Spider.java:148) avant le tirage
            // des effets d'araignée et `startRiding`.
            let mut no_group = None;
            finalize_natural_spawn(
                &mut skeleton,
                world,
                env,
                &mut no_group,
                rng,
                None,
                0,
            );
            extras.companions.push(skeleton);
        }
        let rolled = group.as_ref().is_some_and(|g| g.spider_effect_rolled);
        let effect = if !rolled {
            let mut chosen = None;
            if env.difficulty == 3 {
                let (_, special) = local_difficulty(world, spawn_x, spawn_z);
                if rand01(rng) < 0.1 * special {
                    chosen = Some(match rand_int(rng, 5) {
                        0 | 1 => "minecraft:speed",
                        2 => "minecraft:strength",
                        3 => "minecraft:regeneration",
                        _ => "minecraft:invisibility",
                    });
                }
            }
            let g = group.get_or_insert(NaturalGroup {
                spider_effect: chosen,
                ..NaturalGroup::default()
            });
            g.spider_effect = chosen;
            g.spider_effect_rolled = true;
            chosen
        } else {
            group.as_ref().and_then(|g| g.spider_effect)
        };
        if let Some(id) = effect {
            mob.add_effect(crate::entity::effect::ActiveEffect {
                id: id.to_string(),
                amplifier: 0,
                duration: -1,
                ambient: false,
                show_particles: true,
                show_icon: true,
            });
        }
        return extras;
    }
    if !is_ageable_kind(kind) {
        return extras;
    }

    let p = mob.position;
    let (x, y, z) = (p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32);
    let biome_key = biome_key_at(world, x, y, z).unwrap_or("minecraft:plains");

    match kind {
        MobKind::Rabbit => {
            // `Rabbit.finalizeSpawn` : `getRandomRabbitVariant` tire
            // `nextInt(100)` même si le groupe fournit déjà la variante.
            let rolled = rabbit_variant_for_biome(biome_key, rng);
            let variant = match group {
                Some(g) => match g.variant {
                    Some(NaturalGroupVariant::Rabbit(v)) => v,
                    _ => rolled,
                },
                None => rolled,
            };
            let g = group.get_or_insert(NaturalGroup {
                should_spawn_baby: true,
                baby_chance: 1.0,
                group_size: 0,
                variant: None,
                ..NaturalGroup::default()
            });
            g.should_spawn_baby = true;
            g.baby_chance = 1.0;
            g.variant = Some(NaturalGroupVariant::Rabbit(variant));
            mob.variants.rabbit = Some(variant);
            mob.rabbit_refresh_variant_goals();
        }
        MobKind::Fox => {
            // `Fox.finalizeSpawn` : variante du groupe ou du biome ; bébé dès
            // le 3ᵉ renard (`FoxGroupData` `shouldSpawnBaby = false`).
            let biome_variant = fox_variant_for_biome(biome_key);
            let g = group.get_or_insert(NaturalGroup {
                should_spawn_baby: false,
                baby_chance: 0.05,
                group_size: 0,
                variant: None,
                ..NaturalGroup::default()
            });
            let variant = match g.variant {
                Some(NaturalGroupVariant::Fox(v)) => v,
                _ => {
                    g.variant = Some(NaturalGroupVariant::Fox(biome_variant));
                    biome_variant
                }
            };
            mob.variants.fox = Some(variant);
            mob.fox_refresh_target_selector();
            if g.group_size >= 2 {
                mob.set_age(-24000);
            }
            g.should_spawn_baby = false;
        }
        MobKind::Panda => {
            let g = group.get_or_insert(NaturalGroup {
                should_spawn_baby: true,
                baby_chance: 0.2,
                group_size: 0,
                variant: None,
                ..NaturalGroup::default()
            });
            g.baby_chance = 0.2;
        }
        MobKind::Ocelot | MobKind::PolarBear => {
            let g = group.get_or_insert(NaturalGroup {
                should_spawn_baby: true,
                baby_chance: 1.0,
                group_size: 0,
                variant: None,
                ..NaturalGroup::default()
            });
            g.baby_chance = 1.0;
        }
        MobKind::Parrot => {
            let g = group.get_or_insert(NaturalGroup {
                should_spawn_baby: false,
                baby_chance: 0.05,
                group_size: 0,
                variant: None,
                ..NaturalGroup::default()
            });
            g.should_spawn_baby = false;
        }
        _ => {
            group.get_or_insert(NaturalGroup {
                should_spawn_baby: true,
                baby_chance: 0.05,
                group_size: 0,
                variant: None,
                ..NaturalGroup::default()
            });
        }
    }

    if let Some(g) = group {
        // `AgeableMob.finalizeSpawn` : le 1ᵉʳ membre n'est jamais bébé
        // (`groupSize > 0` avant incrément).
        if g.should_spawn_baby
            && g.group_size > 0
            && rand01(rng) <= g.baby_chance
        {
            mob.set_age(-24000);
        }
        g.group_size += 1;
    }
    extras
}

/// `spawnCategoryForPosition` (`NaturalSpawner.java:129-195`) : 3 tentatives de
/// marche aléatoire (±6), type tiré dans la table du biome, groupe de
/// `minCount..=maxCount`, plafonds `getMaxSpawnClusterSize` et par catégorie
/// (`SpawnState` : plafond global `max × chunks / 289`, plafond local par
/// joueur, potentiel de coût, point de spawn du monde).
#[allow(clippy::too_many_arguments)]
fn spawn_category_for_position(
    category: MobCategory,
    mobs: &mut Vec<Mob>,
    world: &World,
    player: Vector3<f32>,
    env: SpawnEnv,
    pos: (i32, i32, i32),
    rng: &mut u32,
    state: &mut SpawnState,
    potential: &mut SpawnPotential,
    options: &SpawnOptions,
) -> usize {
    let (start_x, y, start_z) = pos;
    // `!blockstate.isRedstoneConductor` : le bloc de départ ne doit pas être
    // plein (approximé par « sans collision »).
    if !is_open_block(world.get_block_world(start_x, y, start_z)) {
        return 0;
    }
    // `SpawnState.canSpawnForCategory` au chunk de départ.
    if !state.can_spawn_for_category(category, start_x >> 4, start_z >> 4, player) {
        return 0;
    }
    let mut spawned = 0usize;
    for _ in 0..3 {
        let mut x = start_x;
        let mut z = start_z;
        let mut data: Option<SpawnerData> = None;
        let mut group: Option<NaturalGroup> = None;
        let mut attempts = rand_int(rng, 4) + 1; // Mth.ceil(random.nextFloat() * 4.0F)
        let mut i = 0u32;
        while i < attempts {
            i += 1;
            x += rand_int(rng, 6) as i32 - rand_int(rng, 6) as i32;
            z += rand_int(rng, 6) as i32 - rand_int(rng, 6) as i32;
            let dx = x as f32 + 0.5 - player.x;
            let dy = y as f32 - player.y;
            let dz = z as f32 + 0.5 - player.z;
            let player_dist_sqr = (dx as f64) * (dx as f64)
                + (dy as f64) * (dy as f64)
                + (dz as f64) * (dz as f64);
            if !is_right_distance_to_player_and_spawn_point(
                player_dist_sqr,
                (x, y, z),
                options.spawn_origin,
            ) {
                continue; // trop près du joueur ou du point de spawn du monde
            }
            if data.is_none() {
                let list = spawners_at(world, x, y, z, category, rng);
                match weighted_pick(rng, &list) {
                    Some(entry) => {
                        attempts = group_size(entry.min, entry.max, rng);
                        data = Some(entry);
                    }
                    None => break, // aucun mob de cette catégorie dans ce biome
                }
            }
            let entry = data.expect("données de spawn choisies");
            if !state.can_spawn_for_category(category, x >> 4, z >> 4, player) {
                return spawned; // plafond global ou local (`canSpawnForCategory`)
            }
            // `SpawnState.canSpawn` : budget d'énergie `spawn_costs` du biome.
            if !potential.can_spawn(world, entry.kind, x, y, z) {
                continue;
            }
            if !can_spawn_at(world, entry.kind, x, y, z, env, rng) {
                continue;
            }
            let cluster = spawn_profile(entry.kind).map_or(4, |p| p.cluster) as usize;
            let mut mob = Mob::new(
                entry.kind,
                Vector3::new(x as f32 + 0.5, y as f32, z as f32 + 0.5),
                rng,
            );
            // Poule existante libre dans l'AABB gonflée (5,3,5), comme
            // `getEntitiesOfClass(Chicken.class, ...)` + `ENTITY_NOT_BEING_RIDDEN`
            // (`isAlive && !isVehicle && !isPassenger`).
            let existing_chicken = if mob.kind.is_zombie() {
                let b = mob.aabb();
                let mut found = None;
                for (i, other) in mobs.iter().enumerate() {
                    if other.kind != MobKind::Chicken
                        || !other.is_alive()
                        || other.ai.riding.is_some()
                    {
                        continue;
                    }
                    let ob = other.aabb();
                    let inflated_ok = ob.max.x > b.min.x - 5.0
                        && ob.min.x < b.max.x + 5.0
                        && ob.max.y > b.min.y - 3.0
                        && ob.min.y < b.max.y + 3.0
                        && ob.max.z > b.min.z - 5.0
                        && ob.min.z < b.max.z + 5.0;
                    if !inflated_ok {
                        continue;
                    }
                    let has_passenger = mobs.iter().any(|m| m.ai.riding == Some(i));
                    if !has_passenger {
                        found = Some(i);
                        break;
                    }
                }
                found
            } else {
                None
            };
            let current_index = mobs.len();
            let extras = finalize_natural_spawn(
                &mut mob,
                world,
                env,
                &mut group,
                rng,
                existing_chicken,
                current_index,
            );
            mobs.push(mob);
            if let Some(idx) = extras.mark_chicken {
                if let Some(c) = mobs.get_mut(idx) {
                    c.chicken_jockey = true;
                }
            }
            mobs.extend(extras.companions);
            // `afterSpawn` : mobCategoryCounts + LocalMobCapCalculator.addMob.
            state.after_spawn(category, x, z, player);
            potential.add_charge(world, entry.kind, x, y, z);
            spawned += 1;
            if spawned >= cluster {
                return spawned; // `j >= mob.getMaxSpawnClusterSize()`
            }
        }
    }
    spawned
}

/// `VillageSiege.trySpawn` → `Zombie.finalizeSpawn(..., MobSpawnType.EVENT,
/// null, null)` : applique le `finalizeSpawn` de zombie (groupe de bébé 5 %,
/// jockey, casse-portes, équipement, Halloween, attributs) et renvoie les
/// compagnons éventuels (poule jockey). `current_index` est l'index où le
/// zombie sera poussé dans `App::mobs` ; la poule, si créée, est à
/// `current_index + 1` (le champ `mob.ai.riding` est déjà calé dessus).
pub fn finalize_event_zombie_spawn(
    mob: &mut Mob,
    world: &World,
    env: SpawnEnv,
    rng: &mut u32,
    current_index: usize,
) -> Vec<Mob> {
    let mut group = None;
    let extras = finalize_natural_spawn(
        mob,
        world,
        env,
        &mut group,
        rng,
        None,
        current_index,
    );
    extras.companions
}

/// Un cycle de spawn : pour chaque catégorie de `SPAWNING_CATEGORIES`,
/// `SPAWN_ATTEMPTS_PER_CYCLE` sections autour du joueur (structure
/// `spawnForChunk` → `spawnCategoryForChunk`). `daytime` = `world_time` dans
/// [0, 12000). Retourne le nombre de mobs apparus.
pub fn spawn_tick(
    mobs: &mut Vec<Mob>,
    world: &World,
    player: Vector3<f32>,
    env: SpawnEnv,
    rng: &mut u32,
) -> usize {
    spawn_tick_with_options(mobs, world, player, env, rng, SpawnOptions::default())
}

/// Variante de [`spawn_tick`] avec options Vanilla (point de spawn du monde,
/// nombre de chunks spawnables). L'app transmet `self.spawn_pos` et 289.
pub fn spawn_tick_with_options(
    mobs: &mut Vec<Mob>,
    world: &World,
    player: Vector3<f32>,
    env: SpawnEnv,
    rng: &mut u32,
    options: SpawnOptions,
) -> usize {
    let mut state = SpawnState::new(mobs, player, options.spawnable_chunk_count);
    let mut potential = SpawnPotential::new(mobs, world);
    let mut spawned = 0;
    for category in SPAWNING_CATEGORIES {
        for _ in 0..SPAWN_ATTEMPTS_PER_CYCLE {
            if state.count(category) >= state.category_limit(category) {
                break; // `canSpawnForCategory` global
            }
            let pos = random_spawn_pos(world, player, rng);
            spawned += spawn_category_for_position(
                category,
                mobs,
                world,
                player,
                env,
                pos,
                rng,
                &mut state,
                &mut potential,
                &options,
            );
        }
    }
    spawned
}

/// Cherche une hauteur d'apparition valide : sol porteur en dessous, deux
/// blocs d'air au-dessus (pieds + tête), dans une fenêtre autour de la hauteur
/// de surface du générateur. Utilisé par `autoplay_mobs`.
pub fn ground_y(world: &World, x: i32, z: i32) -> Option<i32> {
    let h = world.get_height(x as f32 + 0.5, z as f32 + 0.5);
    for y in (h - 3..=h + 2).rev() {
        if y <= 1 {
            continue;
        }
        let below = world.get_block_world(x, y - 1, z);
        if is_passable(below) {
            continue; // pas de sol porteur (air, eau, plantes)
        }
        if world.get_block_world(x, y, z) != BLOCK_AIR {
            continue;
        }
        if world.get_block_world(x, y + 1, z) != BLOCK_AIR {
            continue;
        }
        return Some(y);
    }
    None
}

/// Outil de test `MC_AUTOPLAY` : 3 mobs (vache, cochon, zombie) devant le
/// spawn (+X, direction du joueur au yaw 0) pour valider le rendu au
/// démarrage. Sans effet hors `MC_AUTOPLAY` (l'appelant filtre).
pub fn autoplay_mobs(world: &World, origin: Point3<f32>, rng: &mut u32) -> Vec<Mob> {
    const SPECS: [(MobKind, f32, f32); 3] = [
        (MobKind::Cow, 2.5, 0.0),
        (MobKind::Pig, 4.5, 1.5),
        (MobKind::Zombie, 6.5, -1.0),
    ];
    let mut out = Vec::with_capacity(SPECS.len());
    for (kind, dx, dz) in SPECS {
        let x = origin.x + dx;
        let z = origin.z + dz;
        let y = ground_y(world, x.floor() as i32, z.floor() as i32)
            .map(|y| y as f32)
            .unwrap_or(origin.y);
        out.push(Mob::new(kind, Vector3::new(x, y, z), rng));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::{BLOCK_AIR, BLOCK_GRASS_BLOCK, BLOCK_LAVA, BLOCK_WATER};

    /// Monde réel : 7×7 chunks chargés (terrain généré), pour que les
    /// tentatives de spawn (rayon 24-48) tombent dans des chunks chargés.
    fn big_world() -> World {
        let mut world = World::with_seed(31);
        for cx in -3..=3 {
            for cz in -3..=3 {
                world.get_or_create_chunk(cx, cz);
            }
        }
        // Éclairage réel des chunks (`get_light_world`) avant les règles de spawn.
        world.flush_light();
        world
    }

    /// Plateforme pleine à `y = 200` (au-dessus du terrain, herbe + air) sur
    /// tout l'anneau de spawn autour de `(8, 8)`. Hauteur fixe : pas de bruit
    /// worldgen (le critère de ciel lit les blocs chargés).
    fn flat_surface(world: &mut World, block: u16) {
        for x in -40..=56 {
            for z in -40..=56 {
                world.set_block_world(x, 200, z, block);
                world.set_block_world(x, 201, z, BLOCK_AIR);
                world.set_block_world(x, 202, z, BLOCK_AIR);
            }
        }
    }

    /// Caps Vanilla des 8 catégories (`MobCategory.java:7-14`), comptage
    /// (`mobCategoryCounts`) et présence des fiches de spawn.
    #[test]
    fn caps_vanilla_et_profils() {
        assert_eq!(category_cap(MobCategory::Monster), 70);
        assert_eq!(category_cap(MobCategory::Creature), 10);
        assert_eq!(category_cap(MobCategory::Ambient), 15);
        assert_eq!(category_cap(MobCategory::Axolotls), 5);
        assert_eq!(category_cap(MobCategory::UndergroundWaterCreature), 5);
        assert_eq!(category_cap(MobCategory::WaterCreature), 5);
        assert_eq!(category_cap(MobCategory::WaterAmbient), 20);
        assert_eq!(category_cap(MobCategory::Misc), 0);

        // Les 44 mobs à spawn naturel (spawners des JSON 1.20.1) ont une fiche.
        const NATURAL: [MobKind; 44] = [
            MobKind::Axolotl,
            MobKind::Bat,
            MobKind::Chicken,
            MobKind::Cod,
            MobKind::Cow,
            MobKind::Creeper,
            MobKind::Dolphin,
            MobKind::Donkey,
            MobKind::Drowned,
            MobKind::Enderman,
            MobKind::Fox,
            MobKind::Frog,
            MobKind::Ghast,
            MobKind::GlowSquid,
            MobKind::Goat,
            MobKind::Hoglin,
            MobKind::Horse,
            MobKind::Husk,
            MobKind::Llama,
            MobKind::MagmaCube,
            MobKind::Mooshroom,
            MobKind::Ocelot,
            MobKind::Panda,
            MobKind::Parrot,
            MobKind::Pig,
            MobKind::Piglin,
            MobKind::PolarBear,
            MobKind::Pufferfish,
            MobKind::Rabbit,
            MobKind::Salmon,
            MobKind::Sheep,
            MobKind::Skeleton,
            MobKind::Slime,
            MobKind::Spider,
            MobKind::Squid,
            MobKind::Stray,
            MobKind::Strider,
            MobKind::TropicalFish,
            MobKind::Turtle,
            MobKind::Witch,
            MobKind::Wolf,
            MobKind::Zombie,
            MobKind::ZombieVillager,
            MobKind::ZombifiedPiglin,
        ];
        for kind in MobKind::ALL {
            assert_eq!(
                spawn_profile(kind).is_some(),
                NATURAL.contains(&kind),
                "{kind:?}"
            );
        }
        // Boss, structures et invocations : aucun spawn naturel.
        assert!(spawn_profile(MobKind::EnderDragon).is_none());
        assert!(spawn_profile(MobKind::Wither).is_none());
        assert!(spawn_profile(MobKind::Giant).is_none());
        assert!(spawn_profile(MobKind::Cat).is_none());
        assert!(spawn_profile(MobKind::Silverfish).is_none());
        assert!(spawn_profile(MobKind::Villager).is_none());
        assert!(spawn_profile(MobKind::Guardian).is_none());
        assert!(spawn_profile(MobKind::Phantom).is_none());
        assert!(spawn_profile(MobKind::Shulker).is_none());
        assert!(spawn_profile(MobKind::Warden).is_none());
    }

    /// Groupes/poids/clusters de référence par mob (`BiomeDefaultFeatures`).
    #[test]
    fn profils_groupes_poids_et_clusters() {
        let cow = spawn_profile(MobKind::Cow).unwrap();
        assert_eq!((cow.group, cow.weight, cow.cluster), ((4, 4), 8, 4));
        assert_eq!(cow.ground, GroundRule::Grass);
        assert_eq!(cow.light, SpawnLight::Bright);
        assert_eq!(cow.placement, SpawnPlacement::OnGround);
        assert_eq!(cow.spawn_category, MobCategory::Creature);
        assert_eq!(cow.dimension, Dimension::Overworld);

        let sheep = spawn_profile(MobKind::Sheep).unwrap();
        assert_eq!((sheep.group, sheep.weight), ((4, 4), 12));
        let bat = spawn_profile(MobKind::Bat).unwrap();
        assert_eq!(
            (bat.group, bat.weight, bat.light, bat.spawn_category),
            ((8, 8), 10, SpawnLight::BatDark, MobCategory::Ambient)
        );
        let axolotl = spawn_profile(MobKind::Axolotl).unwrap();
        assert_eq!(
            (
                axolotl.group,
                axolotl.weight,
                axolotl.placement,
                axolotl.spawn_category
            ),
            ((4, 6), 10, SpawnPlacement::InWater, MobCategory::Axolotls)
        );
        let glow = spawn_profile(MobKind::GlowSquid).unwrap();
        assert_eq!(
            (glow.group, glow.weight, glow.light, glow.spawn_category),
            (
                (4, 6),
                10,
                SpawnLight::GlowDeep,
                MobCategory::UndergroundWaterCreature
            )
        );
        let strider = spawn_profile(MobKind::Strider).unwrap();
        assert_eq!(
            (
                strider.group,
                strider.weight,
                strider.placement,
                strider.dimension
            ),
            ((1, 2), 60, SpawnPlacement::InLava, Dimension::Nether)
        );
        let ghast = spawn_profile(MobKind::Ghast).unwrap();
        assert_eq!((ghast.weight, ghast.cluster), (50, 1));
        let wolf = spawn_profile(MobKind::Wolf).unwrap();
        assert_eq!((wolf.group, wolf.weight, wolf.cluster), ((4, 4), 8, 8));
        let horse = spawn_profile(MobKind::Horse).unwrap();
        assert_eq!((horse.group, horse.weight, horse.cluster), ((2, 6), 5, 6));
        let cod = spawn_profile(MobKind::Cod).unwrap();
        assert_eq!((cod.group, cod.weight, cod.cluster), ((3, 6), 10, 8));
        let husk = spawn_profile(MobKind::Husk).unwrap();
        assert_eq!((husk.weight, husk.light), (80, SpawnLight::DarkSky));
        // Quirk Vanilla : l'ocelot est listé en `monster` dans `jungle.json`.
        let ocelot = spawn_profile(MobKind::Ocelot).unwrap();
        assert_eq!(ocelot.spawn_category, MobCategory::Monster);
        assert_eq!(ocelot.light, SpawnLight::Ocelot);

        // Invariants de la table.
        for kind in MobKind::ALL {
            if let Some(p) = spawn_profile(kind) {
                assert!(p.group.0 >= 1 && p.group.0 <= p.group.1, "{kind:?}");
                assert!(p.weight >= 1, "{kind:?}");
                assert!(p.cluster >= 1, "{kind:?}");
            }
        }
    }

    /// `ground_y` : sol porteur sous les pieds, air aux pieds et à la tête.
    #[test]
    fn ground_y_trouve_le_sol() {
        let world = big_world();
        let mut found = None;
        for x in 0..16 {
            for z in 0..16 {
                if let Some(y) = ground_y(&world, x, z) {
                    found = Some((x, z, y));
                    break;
                }
            }
            if found.is_some() {
                break;
            }
        }
        let (x, z, y) = found.expect("au moins une colonne doit avoir un sol");
        assert!(!is_passable(world.get_block_world(x, y - 1, z)));
        assert_eq!(world.get_block_world(x, y, z), BLOCK_AIR);
        assert_eq!(world.get_block_world(x, y + 1, z), BLOCK_AIR);
    }

    /// Refus dans l'eau/la lave pour 6 mobs représentatifs : créature et
    /// monstre terrestres (herbe), aquatiques (eau), strider (lave).
    #[test]
    fn refus_dans_leau_et_placement() {
        let mut world = big_world();
        let (x, z) = (8, 8);
        let h = world.get_height(x as f32 + 0.5, z as f32 + 0.5);
        // Colonne témoin : herbe à h, air au-dessus.
        world.set_block_world(x, h, z, BLOCK_GRASS_BLOCK);
        world.set_block_world(x, h + 1, z, BLOCK_AIR);
        world.set_block_world(x, h + 2, z, BLOCK_AIR);
        assert!(
            placement_ok(&world, MobKind::Cow, x, h + 1, z),
            "vache sur herbe"
        );
        assert!(
            placement_ok(&world, MobKind::Zombie, x, h + 1, z),
            "zombie sur sol"
        );
        assert!(
            !placement_ok(&world, MobKind::Squid, x, h + 1, z),
            "squid hors de l'eau"
        );

        // Colonne d'eau : les terrestres sont refusés, les aquatiques acceptés.
        world.set_block_world(x, h, z, BLOCK_WATER);
        world.set_block_world(x, h + 1, z, BLOCK_WATER);
        world.set_block_world(x, h + 2, z, BLOCK_AIR);
        assert!(
            !placement_ok(&world, MobKind::Cow, x, h + 1, z),
            "vache dans l'eau"
        );
        assert!(
            !placement_ok(&world, MobKind::Zombie, x, h + 1, z),
            "zombie dans l'eau"
        );
        assert!(
            placement_ok(&world, MobKind::Squid, x, h + 1, z),
            "squid dans l'eau"
        );
        assert!(
            placement_ok(&world, MobKind::Axolotl, x, h + 1, z),
            "axolotl dans l'eau"
        );
        assert!(
            placement_ok(&world, MobKind::Cod, x, h + 1, z),
            "morue dans l'eau"
        );

        // Colonne de lave : seul le strider y apparaît.
        world.set_block_world(x, h, z, BLOCK_LAVA);
        world.set_block_world(x, h + 1, z, BLOCK_LAVA);
        assert!(
            placement_ok(&world, MobKind::Strider, x, h + 1, z),
            "strider dans la lave"
        );
        assert!(
            !placement_ok(&world, MobKind::Zombie, x, h + 1, z),
            "zombie dans la lave"
        );
        assert!(
            !placement_ok(&world, MobKind::Squid, x, h + 1, z),
            "squid dans la lave"
        );
    }

    /// Lumière Vanilla : raw brightness, skyDarken horaire, règles par
    /// dimension (`Monster.isDarkEnoughToSpawn`), créature (`raw > 8`).
    #[test]
    fn lumiere_jour_nuit_et_profondeur() {
        use crate::world::chunk::light::pack_light;
        // `getRawBrightness` : max(block, sky − soustraction).
        assert_eq!(raw_brightness(pack_light(15, 0), 0), 15);
        assert_eq!(raw_brightness(pack_light(15, 0), 11), 4);
        assert_eq!(raw_brightness(pack_light(15, 0), 10), 5);
        assert_eq!(raw_brightness(pack_light(0, 9), 11), 9);
        // `Level.updateSkyBrightness` : midi 0, minuit 11, pluie au midi > 0.
        assert_eq!(sky_darken_for_time(6000, 0.0, 0.0), 0);
        assert_eq!(sky_darken_for_time(18000, 0.0, 0.0), 11);
        assert!(sky_darken_for_time(6000, 1.0, 0.0) > 0);
        assert_eq!(dimension_time_of_day(6000), 0.0);
        assert!((dimension_time_of_day(18000) - 0.5).abs() < 1e-5);

        // Créature : `getRawBrightness(pos, 0) > 8`.
        assert!(animal_is_bright_enough(pack_light(15, 0)));
        assert!(!animal_is_bright_enough(pack_light(8, 8)));
        assert!(animal_is_bright_enough(pack_light(0, 9)));

        // Monstre Overworld : plein jour à ciel ouvert (ciel 15) toujours refusé.
        let day = SpawnEnv {
            difficulty: 2,
            sky_darken: 0,
            thunder_level: 0.0,
            day_time: 0,
        };
        let night = SpawnEnv {
            sky_darken: 11,
            ..day
        };
        let rules = monster_spawn_rules(Dimension::Overworld);
        let mut rng = 12345u32;
        for _ in 0..64 {
            assert!(!monster_is_dark_enough(
                pack_light(15, 0),
                rules,
                day,
                false,
                &mut rng
            ));
        }
        // Nuit à ciel ouvert : certains tirages passent (ciel 15, raw 4 ≤ 0..7).
        let mut day_night_ok = 0;
        for _ in 0..128 {
            if monster_is_dark_enough(pack_light(15, 0), rules, night, false, &mut rng) {
                day_night_ok += 1;
            }
        }
        assert!(day_night_ok > 0, "des monstres passent la nuit");
        // Torche (blocklight > 0) en Overworld : limite 0 → refus.
        for _ in 0..32 {
            assert!(!monster_is_dark_enough(
                pack_light(0, 1),
                rules,
                night,
                false,
                &mut rng
            ));
        }
        // Nether : limite 15, test constant 7 (aucun tirage de seuil).
        let nether = monster_spawn_rules(Dimension::Nether);
        assert!(monster_is_dark_enough(
            pack_light(0, 7),
            nether,
            night,
            false,
            &mut rng
        ));
        assert!(!monster_is_dark_enough(
            pack_light(0, 8),
            nether,
            night,
            false,
            &mut rng
        ));
        // Orage : `getMaxLocalRawBrightness(pos, 10)` (ciel 15 → raw 5).
        let mut storm_ok = 0;
        for _ in 0..128 {
            if monster_is_dark_enough(pack_light(15, 0), rules, night, true, &mut rng) {
                storm_ok += 1;
            }
        }
        assert!(storm_ok > 0);
        // Paix : aucun monstre (vérifié via `can_spawn_at` ci-dessous).
    }

    /// Intégration monde : `can_spawn_at` combine placement, lumière réelle
    /// (torches/ciel) et biome (jour/nuit, eau profonde pour le calmar lumineux).
    #[test]
    fn can_spawn_at_combine_les_regles() {
        use crate::world::chunk::light::pack_light;
        let mut world = big_world();
        let (x, z) = (8, 8);
        let h = world.get_height(x as f32 + 0.5, z as f32 + 0.5);
        world.set_block_world(x, h, z, BLOCK_GRASS_BLOCK);
        world.set_block_world(x, h + 1, z, BLOCK_AIR);
        world.set_block_world(x, h + 2, z, BLOCK_AIR);
        let day = SpawnEnv::default();
        let night = SpawnEnv {
            sky_darken: 11,
            ..day
        };
        let mut rng = 0x1234_5678u32;
        assert!(can_spawn_at(&world, MobKind::Cow, x, h + 1, z, day, &mut rng));
        // `Animal.isBrightEnoughToSpawn` lit `getRawBrightness(pos, 0)` : sous
        // ciel ouvert la lumière du ciel reste 15 même la nuit (source Vanilla).
        assert!(can_spawn_at(&world, MobKind::Cow, x, h + 1, z, night, &mut rng));
        assert!(!can_spawn_at(&world, MobKind::Zombie, x, h + 1, z, day, &mut rng));
        let mut night_zombie = false;
        for _ in 0..128 {
            if can_spawn_at(&world, MobKind::Zombie, x, h + 1, z, night, &mut rng) {
                night_zombie = true;
                break;
            }
        }
        assert!(night_zombie, "zombie possible la nuit");
        // Difficulté Paix : même dans le noir, aucun monstre.
        let peace = SpawnEnv {
            difficulty: 0,
            sky_darken: 11,
            thunder_level: 0.0,
            day_time: 0,
        };
        for _ in 0..32 {
            assert!(!can_spawn_at(&world, MobKind::Zombie, x, h + 1, z, peace, &mut rng));
        }

        // Eau profonde : `y = min(surface − 1, mer − 33)` (sous le ciel).
        let deep = (h - 1).min(SEA_LEVEL - 33);
        world.set_block_world(x, deep, z, BLOCK_WATER);
        world.set_block_world(x, deep + 1, z, BLOCK_WATER);
        assert!(deep < h);
        assert_eq!(world.get_light_world(x, deep, z), pack_light(0, 0));
        assert!(can_spawn_at(&world, MobKind::GlowSquid, x, deep, z, day, &mut rng));
        assert!(!can_spawn_at(
            &world,
            MobKind::GlowSquid,
            x,
            deep + 1,
            z,
            day,
            &mut rng
        ));
        assert!(
            !can_spawn_at(&world, MobKind::Squid, x, deep, z, day, &mut rng),
            "squid : biome océan/rivière"
        );
        assert!(
            !can_spawn_at(&world, MobKind::Axolotl, x, deep, z, day, &mut rng),
            "axolotl : lush caves"
        );
    }

    /// Règles de biome minimales (ensembles exacts des JSON).
    #[test]
    fn regles_de_biome_minimales() {
        let stray = spawn_profile(MobKind::Stray).unwrap().biome;
        assert!(biome_allows(stray, "minecraft:snowy_plains"));
        assert!(biome_allows(stray, "minecraft:ice_spikes"));
        assert!(!biome_allows(stray, "minecraft:desert"));
        let husk = spawn_profile(MobKind::Husk).unwrap().biome;
        assert!(biome_allows(husk, "minecraft:desert"));
        assert!(!biome_allows(husk, "minecraft:plains"));
        let frog = spawn_profile(MobKind::Frog).unwrap().biome;
        assert!(biome_allows(frog, "minecraft:swamp"));
        assert!(biome_allows(frog, "minecraft:mangrove_swamp"));
        assert!(!biome_allows(frog, "minecraft:jungle"));
        let axolotl = spawn_profile(MobKind::Axolotl).unwrap().biome;
        assert!(biome_allows(axolotl, "minecraft:lush_caves"));
        assert!(!biome_allows(axolotl, "minecraft:plains"));
        let hoglin = spawn_profile(MobKind::Hoglin).unwrap().biome;
        assert!(biome_allows(hoglin, "minecraft:crimson_forest"));
        assert!(!biome_allows(hoglin, "minecraft:nether_wastes"));
        let any = spawn_profile(MobKind::Cow).unwrap().biome;
        assert!(biome_allows(any, "minecraft:whatever"));
    }

    /// Lecture de `MobSpawnSettings.SpawnerData` depuis un JSON de biome.
    #[test]
    fn table_de_spawn_du_biome_lue_dans_le_json() {
        let json: Value = serde_json::from_str(
            r#"{
                "monster": [
                    {"type": "minecraft:zombie", "weight": 95, "minCount": 4, "maxCount": 4},
                    {"type": "minecraft:husk", "weight": 80, "minCount": 4, "maxCount": 4},
                    {"type": "minecraft:armadillo", "weight": 10, "minCount": 1, "maxCount": 2}
                ],
                "creature": []
            }"#,
        )
        .unwrap();
        let monsters = parse_spawners(&json, MobCategory::Monster);
        assert_eq!(monsters.len(), 2, "entité non implémentée ignorée");
        assert_eq!(monsters[0].kind, MobKind::Zombie);
        assert_eq!(
            (monsters[0].weight, monsters[0].min, monsters[0].max),
            (95, 4, 4)
        );
        assert_eq!(monsters[1].kind, MobKind::Husk);
        assert!(parse_spawners(&json, MobCategory::Creature).is_empty());
        assert!(parse_spawners(&json, MobCategory::WaterAmbient).is_empty());
    }

    /// Données réelles du dépôt : `plains` a la vache (8, 4-4) sans axolotl ;
    /// `lush_caves` a l'axolotl (10, 4-6).
    #[test]
    fn table_de_spawn_reelle_par_biome() {
        let registry = crate::world::gen::biome::biome_registry().expect("données worldgen");
        let plains = registry
            .biome(registry.id("minecraft:plains").expect("biome plains"))
            .unwrap();
        let creatures = parse_spawners(&plains.spawners, MobCategory::Creature);
        let cow = creatures
            .iter()
            .find(|e| e.kind == MobKind::Cow)
            .expect("vache des plaines");
        assert_eq!((cow.weight, cow.min, cow.max), (8, 4, 4));
        assert!(parse_spawners(&plains.spawners, MobCategory::Axolotls).is_empty());
        let lush = registry
            .biome(
                registry
                    .id("minecraft:lush_caves")
                    .expect("biome lush_caves"),
            )
            .unwrap();
        let axolotls = parse_spawners(&lush.spawners, MobCategory::Axolotls);
        assert_eq!(axolotls.len(), 1);
        assert_eq!(
            (
                axolotls[0].kind,
                axolotls[0].weight,
                axolotls[0].min,
                axolotls[0].max
            ),
            (MobKind::Axolotl, 10, 4, 6)
        );
    }

    /// Tirages : `group_size` borné (`min + rand(1 + max − min)`), tirage
    /// pondéré proportionnel aux poids.
    #[test]
    fn tirage_pondere_et_taille_de_groupe() {
        let mut rng = 3u32;
        for _ in 0..200 {
            assert_eq!(group_size(4, 4, &mut rng), 4);
            let n = group_size(2, 6, &mut rng);
            assert!((2..=6).contains(&n), "groupe {n}");
            let n = group_size(1, 2, &mut rng);
            assert!((1..=2).contains(&n));
        }
        let list = [
            SpawnerData {
                kind: MobKind::Cow,
                weight: 1,
                min: 1,
                max: 1,
            },
            SpawnerData {
                kind: MobKind::Pig,
                weight: 3,
                min: 1,
                max: 1,
            },
        ];
        let (mut cows, mut pigs) = (0, 0);
        for _ in 0..1000 {
            match weighted_pick(&mut rng, &list).unwrap().kind {
                MobKind::Cow => cows += 1,
                MobKind::Pig => pigs += 1,
                other => panic!("mob inattendu {other:?}"),
            }
        }
        assert_eq!(cows + pigs, 1000);
        assert!(cows > 150 && cows < 350, "≈ 1/4 de vaches : {cows}");
        assert!(weighted_pick(&mut rng, &[]).is_none());
    }

    /// Caps : jamais plus de N mobs par catégorie, même après de nombreux
    /// cycles (alternance jour/nuit) ; les monstres de jour restent sous le
    /// ciel (grottes).
    #[test]
    fn caps_par_categorie_respectes() {
        let mut world = big_world();
        flat_surface(&mut world, BLOCK_GRASS_BLOCK);
        let player = Vector3::new(8.0, 80.0, 8.0);
        let mut mobs: Vec<Mob> = Vec::new();
        let mut rng = 0xC0FFEEu32;
        for cycle in 0..200 {
            let daytime = cycle % 2 == 0;
            let env = SpawnEnv {
                difficulty: 2,
                sky_darken: if daytime { 0 } else { 11 },
                thunder_level: 0.0,
                day_time: 0,
            };
            let before = mobs.len();
            spawn_tick(&mut mobs, &world, player, env, &mut rng);
            for category in ALL_CATEGORIES {
                assert!(
                    count_category(&mobs, category) <= category_cap(category),
                    "cap {:?} dépassé",
                    category
                );
            }
            for mob in &mobs[before..] {
                if mob.kind.category() == MobCategory::Monster {
                    let surface = column_surface(
                        &world,
                        mob.position.x.floor() as i32,
                        mob.position.z.floor() as i32,
                    );
                    assert!(
                        !daytime || mob.position.y < surface as f32,
                        "monstre de jour à ciel ouvert : {:?}",
                        mob.kind
                    );
                }
            }
        }
        assert!(
            count_category(&mobs, MobCategory::Monster) > 0,
            "des monstres apparaissent (grottes ou nuit)"
        );
        // Le biome de spawn (forêt, graine 31) a des créatures : le jour, la
        // plateforme d'herbe doit en produire.
        assert!(
            count_category(&mobs, MobCategory::Creature) > 0,
            "des créatures apparaissent sur l'herbe le jour"
        );
    }

    /// Plafond : une catégorie déjà pleine ne reçoit plus aucun mob.
    #[test]
    fn plafond_bloque_la_categorie() {
        let mut world = big_world();
        flat_surface(&mut world, BLOCK_GRASS_BLOCK);
        let player = Vector3::new(8.0, 80.0, 8.0);
        let mut rng = 7u32;
        let mut mobs: Vec<Mob> = (0..MONSTER_CAP_PER_PLAYER)
            .map(|_| Mob::new(MobKind::Zombie, Vector3::new(0.0, 80.0, 0.0), &mut rng))
            .collect();
        let night = SpawnEnv {
            difficulty: 2,
            sky_darken: 11,
            thunder_level: 0.0,
            day_time: 0,
        };
        for _ in 0..50 {
            spawn_tick(&mut mobs, &world, player, night, &mut rng);
        }
        assert_eq!(
            count_category(&mobs, MobCategory::Monster),
            MONSTER_CAP_PER_PLAYER
        );
    }

    /// `SpawnState.mobCategoryCounts` exclut persistants et
    /// `requiresCustomPersistence` (`NaturalSpawner.createState`).
    #[test]
    fn compteurs_excluent_persistants_et_custom_persistants() {
        use crate::world::chunk::BLOCK_STONE;
        let mut rng = 1234u32;
        let p = Vector3::new(0.0, 64.0, 0.0);
        let mut persistant = Mob::new(MobKind::Cow, p, &mut rng);
        persistant.persistence_required = true;
        let normal = Mob::new(MobKind::Cow, p, &mut rng);
        let mut enderman = Mob::new(MobKind::Enderman, p, &mut rng);
        enderman.set_carried_block(Some(BLOCK_STONE));
        assert!(enderman.requires_custom_persistence());
        let mut cod = Mob::new(MobKind::Cod, p, &mut rng);
        cod.from_bucket = true;
        assert!(cod.requires_custom_persistence());
        let mobs = vec![persistant, normal, enderman, cod];
        let counts = category_counts(&mobs);
        assert_eq!(counts[category_index(MobCategory::Creature)], 1);
        assert_eq!(counts[category_index(MobCategory::Monster)], 0);
        assert_eq!(counts[category_index(MobCategory::WaterCreature)], 0);
        // `count_category` reste le comptage brut (persistants compris).
        assert_eq!(count_category(&mobs, MobCategory::Creature), 2);
    }

    /// `LocalMobCapCalculator` : compteur par joueur des mobs à moins de 128
    /// blocs du centre de chunk ; plafond `getMaxInstancesPerChunk` ; les
    /// mobs lointains ne comptent pas.
    #[test]
    fn local_mob_cap_par_joueur_et_proximite() {
        let player = Vector3::new(8.0, 80.0, 8.0);
        let mut rng = 55u32;
        let proches: Vec<Mob> = (0..10)
            .map(|i| {
                Mob::new(
                    MobKind::Cow,
                    Vector3::new(8.0 + i as f32, 80.0, 8.0),
                    &mut rng,
                )
            })
            .collect();
        let calc = LocalMobCapCalculator::new(&proches, player);
        assert_eq!(calc.count(MobCategory::Creature), 10);
        let chunk = (0, 0);
        assert!(player_close_enough_for_spawn(chunk.0, chunk.1, player));
        // Plafond de la catégorie créature atteint (10) sur tous les chunks
        // proches du joueur.
        assert!(!calc.can_spawn(MobCategory::Creature, 0, 0, player));
        assert!(!calc.can_spawn(MobCategory::Creature, 1, -1, player));
        // Les autres catégories restent disponibles.
        assert!(calc.can_spawn(MobCategory::Monster, 0, 0, player));
        // Un chunk dont le centre est à plus de 128 blocs (chunk 20 : centre
        // x=328, distance 320) n'a pas de joueur proche → refus.
        assert!(!player_close_enough_for_spawn(20, 0, player));
        assert!(!calc.can_spawn(MobCategory::Monster, 20, 0, player));
        // Les mobs lointains ne sont pas comptés à l'initialisation.
        let loin = vec![Mob::new(MobKind::Cow, Vector3::new(300.0, 80.0, 0.0), &mut rng)];
        let calc_loin = LocalMobCapCalculator::new(&loin, player);
        assert_eq!(calc_loin.count(MobCategory::Creature), 0);
        // Add après apparition : le onzième mob incrémente bien le compteur.
        let neufs: Vec<Mob> = (0..9)
            .map(|i| {
                Mob::new(
                    MobKind::Cow,
                    Vector3::new(8.0 + i as f32, 80.0, 8.0),
                    &mut rng,
                )
            })
            .collect();
        let mut calc = LocalMobCapCalculator::new(&neufs, player);
        assert!(calc.can_spawn(MobCategory::Creature, 0, 0, player));
        calc.add_mob(0, 0, MobCategory::Creature, player);
        assert_eq!(calc.count(MobCategory::Creature), 10);
        assert!(!calc.can_spawn(MobCategory::Creature, 0, 0, player));
    }

    /// `SpawnState.canSpawnForCategory` : formule exacte
    /// `max × spawnableChunkCount / 289`.
    #[test]
    fn spawn_state_formule_chunks_spawnables() {
        let player = Vector3::new(8.0, 80.0, 8.0);
        let petit = SpawnState::new(&[], player, 1);
        assert_eq!(petit.category_limit(MobCategory::Monster), 0);
        assert_eq!(petit.category_limit(MobCategory::Creature), 0);
        assert!(!petit.can_spawn_for_category(MobCategory::Creature, 0, 0, player));
        let moyen = SpawnState::new(&[], player, 145);
        assert_eq!(moyen.category_limit(MobCategory::Monster), 35); // 70×145/289
        assert_eq!(moyen.category_limit(MobCategory::Creature), 5); // 1450/289
        assert!(moyen.can_spawn_for_category(MobCategory::Creature, 0, 0, player));
        let complet = SpawnState::new(&[], player, NATURAL_SPAWN_CHUNK_COUNT);
        assert_eq!(complet.category_limit(MobCategory::Monster), MONSTER_CAP_PER_PLAYER);
        assert_eq!(complet.category_limit(MobCategory::Creature), CREATURE_CAP_PER_PLAYER);
    }

    /// Exclusion du rayon de 24 blocs autour du point de spawn du monde
    /// (`isRightDistanceToPlayerAndSpawnPoint`).
    #[test]
    fn distance_joueur_et_point_de_spawn_exclu() {
        let spawn = Some([10.5, 64.0, 10.5]);
        // Trop près du joueur (distance 24 exactement : `<= 576` refusé).
        assert!(!is_right_distance_to_player_and_spawn_point(576.0, (40, 64, 40), None));
        assert!(is_right_distance_to_player_and_spawn_point(576.01, (40, 64, 40), None));
        // Dans le rayon de 24 blocs du point de spawn.
        assert!(!is_right_distance_to_player_and_spawn_point(
            625.0,
            (10, 64, 10),
            spawn
        ));
        assert!(!is_right_distance_to_player_and_spawn_point(
            625.0,
            (30, 64, 10),
            spawn
        )); // 19.5 blocs
        // Hors du rayon de 24 blocs du point de spawn.
        assert!(is_right_distance_to_player_and_spawn_point(
            625.0,
            (40, 64, 10),
            spawn
        )); // 29.5 blocs
    }

    /// Intégration : 10 créatures existantes non persistantes saturent le
    /// plafond local et bloquent les nouvelles créatures ; 10 créatures
    /// persistantes ne comptent pas et laissent le spawn continuer.
    #[test]
    fn plafond_local_integre_et_persistants_ignores() {
        let mut world = big_world();
        flat_surface(&mut world, BLOCK_GRASS_BLOCK);
        let player = Vector3::new(8.0, 80.0, 8.0);
        let env = SpawnEnv {
            difficulty: 2,
            sky_darken: 0,
            thunder_level: 0.0,
            day_time: 0,
        };
        let mut rng = 0xABCDu32;
        let mut mobs: Vec<Mob> = (0..10)
            .map(|i| {
                Mob::new(
                    MobKind::Cow,
                    Vector3::new(8.0 + i as f32, 80.0, 8.0),
                    &mut rng,
                )
            })
            .collect();
        for _ in 0..40 {
            spawn_tick(&mut mobs, &world, player, env, &mut rng);
        }
        assert_eq!(
            count_category(&mobs, MobCategory::Creature),
            10,
            "plafond local de 10 créatures respecté"
        );

        let mut persistants: Vec<Mob> = (0..10)
            .map(|i| {
                let mut m = Mob::new(
                    MobKind::Cow,
                    Vector3::new(8.0 + i as f32, 80.0, 8.0),
                    &mut rng,
                );
                m.persistence_required = true;
                m
            })
            .collect();
        for _ in 0..60 {
            spawn_tick(&mut persistants, &world, player, env, &mut rng);
        }
        assert!(
            count_category(&persistants, MobCategory::Creature) > 10,
            "les créatures persistantes ne saturent pas le plafond"
        );
    }

    /// Déterminisme : même graine de monde + même RNG → mêmes apparitions.
    #[test]
    fn determinisme_du_spawn() {
        let mut world_a = big_world();
        let mut world_b = big_world();
        flat_surface(&mut world_a, BLOCK_GRASS_BLOCK);
        flat_surface(&mut world_b, BLOCK_GRASS_BLOCK);
        let player = Vector3::new(8.0, 80.0, 8.0);
        let run = |world: &World| {
            let mut rng = 0xDEADBEEFu32;
            let mut mobs: Vec<Mob> = Vec::new();
            for cycle in 0..200 {
                let env = SpawnEnv {
                    difficulty: 2,
                    sky_darken: if cycle % 2 == 0 { 0 } else { 11 },
                    thunder_level: 0.0,
                    day_time: 0,
                };
                spawn_tick(&mut mobs, world, player, env, &mut rng);
            }
            mobs.iter()
                .map(|m| (m.kind, m.position.x, m.position.y, m.position.z))
                .collect::<Vec<_>>()
        };
        let a = run(&world_a);
        let b = run(&world_b);
        assert_eq!(a, b, "même graine + même RNG → mêmes apparitions");
        assert!(!a.is_empty(), "au moins un mob apparaît");
    }

    /// Désépawn fidèle `Mob.checkDespawn` : au-delà de la distance de
    /// catégorie (128 blocs) retrait instantané, entre 32 et 128 blocs
    /// seulement après `noActionTime > 600` avec 1/800 par tick ; les animaux
    /// et les villageois ne se désépawnent jamais.
    #[test]
    fn despawn_a_distance() {
        let mut rng = 0xABCDu32;
        let player = Vector3::new(0.0, 64.0, 0.0);
        let mut cow = Mob::new(MobKind::Cow, Vector3::new(200.0, 64.0, 0.0), &mut rng);
        let mut far_zombie = Mob::new(MobKind::Zombie, Vector3::new(130.0, 64.0, 0.0), &mut rng);
        let mut near_zombie = Mob::new(MobKind::Zombie, Vector3::new(100.0, 64.0, 0.0), &mut rng);
        let mut close_zombie = Mob::new(MobKind::Zombie, Vector3::new(20.0, 64.0, 0.0), &mut rng);
        // Au-delà de 128 : retrait instantané ; en dessous : conservé.
        assert!(far_zombie.check_despawn(Some(player), 2));
        assert!(!near_zombie.check_despawn(Some(player), 2));
        assert!(!close_zombie.check_despawn(Some(player), 2));
        assert!(!cow.check_despawn(Some(player), 2), "un animal ne désépawns pas");
        // noActionTime ≤ 600 : pas de tirage aléatoire.
        near_zombie.no_action_time = 600;
        assert!(!near_zombie.check_despawn(Some(player), 2));
        // > 600 : 1/800 par tick, finit par disparaître.
        near_zombie.no_action_time = 7000;
        let mut removed = false;
        for _ in 0..50_000 {
            if near_zombie.check_despawn(Some(player), 2) {
                removed = true;
                break;
            }
        }
        assert!(removed, "le zombie à 100 blocs doit finir par disparaître");
        // À moins de 32 blocs, `noActionTime` est remis à zéro.
        close_zombie.no_action_time = 500;
        assert!(!close_zombie.check_despawn(Some(player), 2));
        assert_eq!(close_zombie.no_action_time, 0);
    }

    /// Paix : les monstres sont retirés, avec les exceptions Vanilla
    /// (`Piglin`, `Hoglin`, `Shulker`, `EnderDragon`, slime taille 0), et le
    /// Wither est retiré en Paix seulement.
    #[test]
    fn despawn_paisible_et_exceptions() {
        let mut rng = 0x9191u32;
        let player = Vector3::new(0.0, 64.0, 0.0);
        let p = Vector3::new(4.0, 64.0, 0.0);
        let mut zombie = Mob::new(MobKind::Zombie, p, &mut rng);
        let mut piglin = Mob::new(MobKind::Piglin, p, &mut rng);
        let mut hoglin = Mob::new(MobKind::Hoglin, p, &mut rng);
        let mut shulker = Mob::new(MobKind::Shulker, p, &mut rng);
        let mut dragon = Mob::new(MobKind::EnderDragon, p, &mut rng);
        let mut slime0 = Mob::new(MobKind::Slime, p, &mut rng);
        slime0.size = 0;
        let mut slime1 = Mob::new(MobKind::Slime, p, &mut rng);
        slime1.size = 1;
        let mut wither = Mob::new(MobKind::Wither, p, &mut rng);
        wither.no_action_time = 900;
        assert!(zombie.check_despawn(Some(player), 0));
        assert!(!piglin.check_despawn(Some(player), 0));
        assert!(!hoglin.check_despawn(Some(player), 0));
        assert!(!shulker.check_despawn(Some(player), 0));
        assert!(!dragon.check_despawn(Some(player), 0));
        assert!(!slime0.check_despawn(Some(player), 0));
        assert!(slime1.check_despawn(Some(player), 0));
        assert!(wither.check_despawn(Some(player), 0));
        // Hors Paix : le Wither ne se désépawns jamais à distance et remet
        // `noActionTime` à zéro.
        let mut wither2 = Mob::new(MobKind::Wither, p, &mut rng);
        wither2.no_action_time = 900;
        assert!(!wither2.check_despawn(Some(player), 2));
        assert_eq!(wither2.no_action_time, 0);
        // Le dragon ignore aussi le désépawn de distance.
        assert!(!dragon.check_despawn(Some(Vector3::new(5000.0, 64.0, 0.0)), 2));
    }

    /// Persistance et surcharges `removeWhenFarAway` : animal, villageois,
    /// chat non apprivoisé après 2400 ticks, poisson sorti d'un seau, raider
    /// en raid, et distance réduite des ambiants aquatiques (64 blocs).
    #[test]
    fn despawn_persistance_et_surcharges() {
        let mut rng = 0x2323u32;
        let player = Vector3::new(0.0, 64.0, 0.0);
        let far = Vector3::new(300.0, 64.0, 0.0);
        let mut villager = Mob::new(MobKind::Villager, far, &mut rng);
        let mut cow = Mob::new(MobKind::Cow, far, &mut rng);
        let mut cat_young = Mob::new(MobKind::Cat, far, &mut rng);
        let mut cat_old = Mob::new(MobKind::Cat, far, &mut rng);
        cat_old.age_ticks = 2401;
        let mut cod_bucket = Mob::new(MobKind::Cod, Vector3::new(70.0, 64.0, 0.0), &mut rng);
        cod_bucket.from_bucket = true;
        let mut cod = Mob::new(MobKind::Cod, Vector3::new(70.0, 64.0, 0.0), &mut rng);
        let mut raid_pillager = Mob::new(MobKind::Pillager, far, &mut rng);
        raid_pillager.raid = true;
        let mut persistent = Mob::new(MobKind::Zombie, far, &mut rng);
        persistent.persistence_required = true;
        assert!(!villager.check_despawn(Some(player), 2));
        assert!(!cow.check_despawn(Some(player), 2));
        assert!(!cat_young.check_despawn(Some(player), 2));
        assert!(cat_old.check_despawn(Some(player), 2));
        // 70 blocs : au-delà des 64 blocs de `WaterAmbient`, mais dans les 128.
        assert!(!cod_bucket.check_despawn(Some(player), 2));
        assert!(cod.check_despawn(Some(player), 2));
        assert!(!raid_pillager.check_despawn(Some(player), 2));
        assert!(!persistent.check_despawn(Some(player), 2));
    }

    /// Les villageois (`removeWhenFarAway` false) sont persistants : jamais
    /// de désépawn, même à 200 blocs.
    #[test]
    fn villageois_ne_despawn_pas() {
        use crate::entity::villager::spawn_villager;
        use crate::minecraft_data::Profession;

        let mut rng = 0x5151u32;
        let villager = spawn_villager(
            Profession::Farmer,
            Some("plains"),
            Vector3::new(200.0, 64.0, 0.0),
            &mut rng,
        );
        let mut mobs = vec![villager];
        let player = Vector3::new(0.0, 64.0, 0.0);
        for _ in 0..1000 {
            for m in &mut mobs {
                m.check_despawn(Some(player), 2);
            }
            mobs.retain(|m| !m.is_discarded());
        }
        assert_eq!(mobs.len(), 1, "un villageois ne désépawn jamais");
        assert!(mobs[0].villager.is_some());
    }

    /// Outil `MC_AUTOPLAY` : 3 mobs (vache, cochon, zombie) au sol devant le
    /// spawn.
    #[test]
    fn autoplay_trois_mobs_devant_le_spawn() {
        let world = big_world();
        let mut rng = 7u32;
        let h = world.get_height(8.5, 8.5) as f32;
        let origin = Point3::new(8.5, h + 1.0, 8.5);
        let mobs = autoplay_mobs(&world, origin, &mut rng);
        assert_eq!(mobs.len(), 3);
        assert_eq!(mobs[0].kind, MobKind::Cow);
        assert_eq!(mobs[1].kind, MobKind::Pig);
        assert_eq!(mobs[2].kind, MobKind::Zombie);
        for m in &mobs {
            assert!(m.position.x > origin.x, "devant le spawn (+X)");
            assert!(
                m.position.y >= h - 3.0 && m.position.y <= h + 4.0,
                "au sol près du spawn : y={} (surface {h})",
                m.position.y
            );
        }
    }

    /// `Frog.finalizeSpawn` : tags `spawns_cold_variant_frogs` /
    /// `spawns_warm_variant_frogs` (tags imbriqués dépliés), tempéré sinon.
    #[test]
    fn variante_grenouille_par_biome() {
        assert_eq!(
            frog_variant_for_biome("minecraft:snowy_plains"),
            FrogVariant::Cold
        );
        assert_eq!(frog_variant_for_biome("minecraft:the_end"), FrogVariant::Cold);
        assert_eq!(frog_variant_for_biome("minecraft:deep_dark"), FrogVariant::Cold);
        assert_eq!(frog_variant_for_biome("minecraft:desert"), FrogVariant::Warm);
        assert_eq!(frog_variant_for_biome("minecraft:jungle"), FrogVariant::Warm);
        assert_eq!(
            frog_variant_for_biome("minecraft:crimson_forest"),
            FrogVariant::Warm
        );
        assert_eq!(
            frog_variant_for_biome("minecraft:mangrove_swamp"),
            FrogVariant::Warm
        );
        assert_eq!(
            frog_variant_for_biome("minecraft:plains"),
            FrogVariant::Temperate
        );
    }

    /// `Rabbit.getRandomRabbitVariant` : biomes neigeux → blancs, désert →
    /// doré, sinon brun/salt/noir (50/40/10).
    #[test]
    fn variante_lapin_par_biome() {
        let mut rng = 0x1234u32;
        for _ in 0..200 {
            let v = rabbit_variant_for_biome("minecraft:snowy_plains", &mut rng);
            assert!(matches!(
                v,
                RabbitVariant::White | RabbitVariant::WhiteSplotched
            ));
            assert_eq!(
                rabbit_variant_for_biome("minecraft:desert", &mut rng),
                RabbitVariant::Gold
            );
            let plains = rabbit_variant_for_biome("minecraft:plains", &mut rng);
            assert!(matches!(
                plains,
                RabbitVariant::Brown | RabbitVariant::Salt | RabbitVariant::Black
            ));
        }
    }

    /// `Fox.Type.byBiome` : tag `spawns_snow_foxes` 1.20.1 (10 biomes) →
    /// renard des neiges, les autres biomes → renard roux.
    #[test]
    fn variante_renard_par_biome() {
        for key in [
            "minecraft:snowy_plains",
            "minecraft:ice_spikes",
            "minecraft:frozen_ocean",
            "minecraft:snowy_taiga",
            "minecraft:frozen_river",
            "minecraft:snowy_beach",
            "minecraft:frozen_peaks",
            "minecraft:jagged_peaks",
            "minecraft:snowy_slopes",
            "minecraft:grove",
        ] {
            assert_eq!(fox_variant_for_biome(key), FoxVariant::Snow, "{key}");
        }
        for key in [
            "minecraft:plains",
            "minecraft:forest",
            "minecraft:taiga",
            "minecraft:desert",
            "minecraft:the_nether",
            "minecraft:the_end",
        ] {
            assert_eq!(fox_variant_for_biome(key), FoxVariant::Red, "{key}");
        }
    }

    /// `spawnMobsForChunkGeneration` : un chunk plat d'herbe (`y=64`) produit
    /// des créatures du biome `plains`, déterministes, posées sur le dessus du
    /// sol, avec groupes/bébés/variantes valides.
    #[test]
    fn creatures_initiales_du_chunk_plaines() {
        assert!(crate::minecraft_data::init(), "données requises");
        let reg = crate::world::gen::biome::biome_registry().expect("registre biomes");
        let plains_id = reg.id("minecraft:plains").expect("plains");
        let plains = crate::world::gen::biome::biome(plains_id).unwrap();
        assert!((plains.creature_spawn_probability - 0.1).abs() < 1e-6);
        let snowy_id = reg.id("minecraft:snowy_plains").unwrap();
        let snowy = crate::world::gen::biome::biome(snowy_id).unwrap();
        assert!((snowy.creature_spawn_probability - 0.07).abs() < 1e-6);

        let grass_state =
            crate::world::block::default_state(crate::world::chunk::BLOCK_GRASS_BLOCK);
        let mut chunk = Chunk::new(3, -2);
        for x in 0..CHUNK_SIZE_X {
            for z in 0..CHUNK_SIZE_Z {
                chunk.set_state(x, 64, z, grass_state);
            }
        }
        // Cherche une graine qui produit au moins un groupe sur ce chunk.
        let mut found = None;
        for seed in 0..500i64 {
            let spawns =
                initial_mob_spawns_for_chunk(&chunk, seed, Dimension::Overworld, plains);
            if !spawns.is_empty() {
                found = Some((seed, spawns));
                break;
            }
        }
        let (seed, spawns) = found.expect("au moins une graine avec créatures");
        let again = initial_mob_spawns_for_chunk(&chunk, seed, Dimension::Overworld, plains);
        assert_eq!(spawns, again, "déterminisme par graine");
        let min_x = 3 * 16;
        let min_z = -2 * 16;
        for s in &spawns {
            assert_eq!(s.position.1, 65.0, "dessus du bloc d'herbe local y=64");
            assert!(
                s.position.0 >= min_x as f32 && s.position.0 < min_x as f32 + 16.0,
                "x dans le chunk : {}",
                s.position.0
            );
            assert!(
                s.position.2 >= min_z as f32 && s.position.2 < min_z as f32 + 16.0,
                "z dans le chunk : {}",
                s.position.2
            );
            let profile = spawn_profile(s.kind).expect("créature du profil");
            assert_eq!(profile.spawn_category, MobCategory::Creature);
            assert!(s.yaw >= 0.0 && s.yaw < 360.0);
            assert!(!s.baby || profile.placement == SpawnPlacement::OnGround);
        }
        // Probabilité nulle (biome vide) : aucune créature.
        let mut empty_biome = plains.clone();
        empty_biome.creature_spawn_probability = 0.0;
        assert!(initial_mob_spawns_for_chunk(
            &chunk,
            seed,
            Dimension::Overworld,
            &empty_biome
        )
        .is_empty());
        // `disable_mob_generation` : vrai pour l'End, faux pour l'Overworld.
        let root = std::path::Path::new(crate::world::gen::router::DEFAULT_DATA_ROOT);
        let end = crate::world::gen::chunk_gen::NoiseGeneratorSettings::load(root, "end")
            .expect("end settings");
        assert!(end.disable_mob_generation);
        let overworld =
            crate::world::gen::chunk_gen::NoiseGeneratorSettings::load(root, "overworld")
                .expect("overworld settings");
        assert!(!overworld.disable_mob_generation);
    }

    /// Surcharges de structure (`spawn_overrides`) : lecture du JSON de la
    /// forteresse (5 mobs) et de la cité ancienne (liste vide = aucun spawn).
    #[test]
    fn surcharges_de_structure_parsee_et_profils_associes() {
        assert!(crate::minecraft_data::init(), "données requises");
        let root = std::path::Path::new(crate::world::gen::router::DEFAULT_DATA_ROOT);
        let load = |name: &str| -> Value {
            let text = std::fs::read_to_string(root.join("structure").join(name))
                .expect("structure JSON");
            serde_json::from_str(&text).expect("JSON structure")
        };
        let fortress = load("fortress.json");
        let overrides = fortress.get("spawn_overrides").unwrap();
        let (piece, spawns) =
            parse_spawn_override(overrides, MobCategory::Monster).expect("monster override");
        assert!(piece, "forteresse : bounding_box = piece");
        assert_eq!(spawns.len(), 5);
        let blaze = spawns.iter().find(|s| s.kind == MobKind::Blaze).unwrap();
        assert_eq!((blaze.weight, blaze.min, blaze.max), (10, 2, 3));
        let wither = spawns
            .iter()
            .find(|s| s.kind == MobKind::WitherSkeleton)
            .unwrap();
        assert_eq!((wither.weight, wither.min, wither.max), (8, 5, 5));
        assert!(parse_spawn_override(overrides, MobCategory::Creature).is_none());

        let ancient = load("ancient_city.json");
        let overrides = ancient.get("spawn_overrides").unwrap();
        let (full, spawns) =
            parse_spawn_override(overrides, MobCategory::Monster).expect("monster override");
        assert!(!full, "cité ancienne : bounding_box = full");
        assert!(spawns.is_empty(), "aucun monstre naturel dans la cité ancienne");

        // Profils de secours pour mobs hors spawn naturel : autorisés par
        // `can_spawn_at` (les tests de `spawn_profile` restent None).
        for kind in [
            MobKind::WitherSkeleton,
            MobKind::Guardian,
            MobKind::Pillager,
            MobKind::Cat,
        ] {
            assert!(spawn_profile(kind).is_none(), "{kind:?} hors spawn naturel");
            assert!(
                structure_spawn_profile(kind).is_some(),
                "{kind:?} profil de structure"
            );
            assert!(spawn_rules_profile(kind).is_some());
        }
        assert!(structure_spawn_profile(MobKind::Warden).is_none());
    }

    /// `MobSpawnSettings.MobSpawnCost` : lecture des `spawn_costs` du biome et
    /// calcul `PotentialCalculator` (charge / distance, infini sur place).
    #[test]
    fn couts_de_spawn_du_biome_et_energie_potentielle() {
        assert!(crate::minecraft_data::init(), "données requises");
        let reg = crate::world::gen::biome::biome_registry().expect("registre biomes");
        let soul = crate::world::gen::biome::biome(reg.id("minecraft:soul_sand_valley").unwrap())
            .unwrap();
        assert_eq!(
            biome_mob_spawn_cost(soul, MobKind::Enderman),
            Some((0.15, 0.7))
        );
        assert_eq!(biome_mob_spawn_cost(soul, MobKind::Cow), None);
        let warped =
            crate::world::gen::biome::biome(reg.id("minecraft:warped_forest").unwrap()).unwrap();
        assert_eq!(
            biome_mob_spawn_cost(warped, MobKind::Enderman),
            Some((0.12, 1.0))
        );
        let plains = crate::world::gen::biome::biome(reg.id("minecraft:plains").unwrap()).unwrap();
        assert_eq!(biome_mob_spawn_cost(plains, MobKind::Zombie), None);

        let potential = SpawnPotential {
            charges: vec![(0, 0, 0, 0.7), (10, 0, 0, 0.7)],
        };
        // Point (3,4,0) : distance 5 et sqrt(65) à (10,0,0).
        let expected = 0.7 * (0.7 / 5.0 + 0.7 / 65f64.sqrt());
        let got = potential.potential_energy_change(3, 4, 0, 0.7);
        assert!((got - expected).abs() < 1e-12, "{got} vs {expected}");
        // Charge nulle : énergie nulle (même sur une charge existante).
        assert_eq!(potential.potential_energy_change(0, 0, 0, 0.0), 0.0);
        // Distance nulle : infini.
        assert!(potential
            .potential_energy_change(0, 0, 0, 0.7)
            .is_infinite());
    }

    /// Intégration : dans une forteresse du Nether (graine 42), la surcharge
    /// `monster` remplace la liste du biome par les ennemis de forteresse.
    #[test]
    fn forteresse_nether_surcharge_les_spawns_du_biome() {
        assert!(crate::minecraft_data::init(), "données requises");
        let seed = 42i64;
        let nether = crate::world::gen::world_gen_rc_dim(seed, Dimension::Nether)
            .expect("générateur Nether");
        let set = *nether
            .structures
            .set_by_short
            .get("nether_complexes")
            .expect("set nether_complexes");
        let spacing = nether.structures.sets[set].placement.spacing().max(1);
        let cells = (80 * 27) / spacing.max(1);
        let mut found = None;
        'outer: for i in -cells..=cells {
            for j in -cells..=cells {
                let (cx, cz) = nether.structures.sets[set].placement.potential_chunk(
                    nether.structures.seed,
                    i * spacing,
                    j * spacing,
                );
                if let Some(start) = nether.structure_start_for_set(set, cx, cz) {
                    if nether.structures.structures[start.structure].short == "fortress" {
                        found = Some(start);
                        break 'outer;
                    }
                }
            }
        }
        let start = found.expect("forteresse graine 42");
        let piece = start
            .pieces
            .iter()
            .find(|p| {
                let b = p.base().bounding_box;
                b.max_x > b.min_x && b.max_y > b.min_y && b.max_z > b.min_z
            })
            .expect("pièce non vide");
        let bbox = piece.base().bounding_box;
        let x = (bbox.min_x + bbox.max_x) / 2;
        let vy = (bbox.min_y + bbox.max_y) / 2;
        let z = (bbox.min_z + bbox.max_z) / 2;
        let world = World::with_seed_and_dimension(seed as u32, Dimension::Nether);
        let local_y = vy - nether.settings.min_y;
        let list = structure_spawn_override(
            &world,
            x,
            local_y,
            z,
            MobCategory::Monster,
        )
        .expect("surcharge de forteresse");
        assert!(list.iter().any(|s| s.kind == MobKind::Blaze));
        assert!(list.iter().any(|s| s.kind == MobKind::WitherSkeleton));
        assert!(list.iter().any(|s| s.kind == MobKind::ZombifiedPiglin));
        // Au-dessus de toutes les pièces (y hors boîtes), pas de surcharge.
        assert!(structure_spawn_override(
            &world,
            x,
            10_000,
            z,
            MobCategory::Monster
        )
        .is_none());
    }

    /// `WorldgenRandom.seedSlimeChunk` : graine et drapeau de chunk slime
    /// (valeurs de référence calculées avec la sémantique `int`/`long` Java).
    #[test]
    fn chunks_slime_graine_et_drapeau() {
        assert_eq!(slime_chunk_seed(42, -3, 1), 993_893_018);
        assert_eq!(slime_chunk_seed(31, -2, 0), 983_752_926);
        assert!(is_slime_chunk(42, -3, 1));
        assert!(!is_slime_chunk(42, 0, 0));
        assert!(is_slime_chunk(31, -2, 0));
        assert!(!is_slime_chunk(31, 0, 0));
        // Grandes coordonnées : le produit `int` Java déborde avant le cast.
        let big = slime_chunk_seed(123456789, 10_000, -20_000);
        assert_eq!(
            big,
            {
                let x = 10_000i32;
                let z = -20_000i32;
                let x1 = x.wrapping_mul(x).wrapping_mul(4_987_142) as i64;
                let x2 = x.wrapping_mul(5_947_611) as i64;
                let z1 = (z.wrapping_mul(z) as i64).wrapping_mul(4_392_871);
                let z2 = z.wrapping_mul(389_711) as i64;
                123456789i64
                    .wrapping_add(x1)
                    .wrapping_add(x2)
                    .wrapping_add(z1)
                    .wrapping_add(z2)
                    ^ 987_234_911i64
            }
        );
    }

    /// Règles pures d'apparition : `WaterAnimal`, poisson tropical, noyé,
    /// slime (surface et chunk) et `nextInt(20)` du gardien.
    #[test]
    fn regles_aquatiques_slime_et_gardien() {
        let sea = SEA_LEVEL;
        assert!(water_surface_rule(sea - 13, sea, BLOCK_WATER, BLOCK_WATER));
        assert!(water_surface_rule(sea, sea, BLOCK_WATER, BLOCK_WATER));
        assert!(!water_surface_rule(sea - 14, sea, BLOCK_WATER, BLOCK_WATER));
        assert!(!water_surface_rule(sea + 1, sea, BLOCK_WATER, BLOCK_WATER));
        assert!(!water_surface_rule(sea, sea, BLOCK_STONE, BLOCK_WATER));
        assert!(!water_surface_rule(sea, sea, BLOCK_WATER, BLOCK_AIR));

        // Poisson tropical : lush caves à toute hauteur, sinon règle de surface.
        assert!(tropical_fish_rule(
            Some("minecraft:lush_caves"),
            20,
            sea,
            BLOCK_WATER,
            BLOCK_WATER
        ));
        assert!(!tropical_fish_rule(
            Some("minecraft:lush_caves"),
            20,
            sea,
            BLOCK_WATER,
            BLOCK_AIR
        ));
        assert!(!tropical_fish_rule(
            Some("minecraft:ocean"),
            20,
            sea,
            BLOCK_WATER,
            BLOCK_WATER
        ));
        assert!(tropical_fish_rule(
            Some("minecraft:lush_caves"),
            sea,
            sea,
            BLOCK_WATER,
            BLOCK_WATER
        ));

        // Noyé : rivière = nextInt(15), sinon nextInt(40) + profondeur −5.
        let mut rng = 123u32;
        let mut check = 123u32;
        let river = drowned_rule(Some("minecraft:river"), sea, sea, true, &mut rng);
        assert_eq!(river, rand_int(&mut check, 15) == 0);
        assert_eq!(rng, check, "un seul tirage bound 15 en rivière");
        let mut check = 123u32;
        let ocean = drowned_rule(Some("minecraft:ocean"), sea, sea, true, &mut rng);
        assert_eq!(ocean, rand_int(&mut check, 40) == 0 && sea < sea - 5);
        // `y < sea_level − 5` requis hors rivière, mais le tirage est consommé.
        let mut rng_shallow = 123u32;
        let mut rng_deep = 123u32;
        assert!(!drowned_rule(Some("minecraft:ocean"), sea, sea, true, &mut rng_shallow));
        let _ = drowned_rule(Some("minecraft:ocean"), sea - 6, sea, true, &mut rng_deep);
        assert_eq!(rng_shallow, rng_deep);
        // `flag` faux : tirage consommé quand même.
        let mut rng_false = 123u32;
        let mut rng_ref = 123u32;
        let _ = drowned_rule(Some("minecraft:river"), sea, sea, false, &mut rng_false);
        let _ = rand_int(&mut rng_ref, 15);
        assert_eq!(rng_false, rng_ref);

        // Slime surface : marais, y Vanilla ∈ ]50, 70[, deux floats puis nextInt(8).
        let mut ok = 0;
        for seed in 1..200u32 {
            let mut r = seed;
            if slime_surface_rule(Some("minecraft:swamp"), 60, 0, 1.0, &mut r) {
                ok += 1;
            }
        }
        assert!(ok > 20, "surface slime possible en marais : {ok}");
        let mut r = 7u32;
        assert!(!slime_surface_rule(Some("minecraft:plains"), 60, 0, 1.0, &mut r));
        assert_eq!(r, 7, "hors marais : aucun tirage");
        let mut r = 7u32;
        assert!(!slime_surface_rule(Some("minecraft:swamp"), 50, 0, 1.0, &mut r));
        assert!(!slime_surface_rule(Some("minecraft:swamp"), 70, 0, 1.0, &mut r));
        assert_eq!(r, 7, "hors bornes y : aucun tirage");
        let mut r = 7u32;
        assert!(!slime_surface_rule(Some("minecraft:swamp"), 60, 0, 0.0, &mut r));
        assert_ne!(r, 7, "lune noire : deux floats consommés");

        // Slime chunk : tirage `nextInt(10)` puis chunk slime et y < 40.
        let mut found = 0u32;
        for s in 1..10_000u32 {
            let mut t = s;
            if rand_int(&mut t, 10) == 0 {
                found = s;
                break;
            }
        }
        assert_ne!(found, 0, "état RNG donnant nextInt(10) == 0");
        let mut t = found;
        assert!(slime_chunk_rule(31, -2, 0, 39, &mut t));
        let mut t = found;
        assert!(!slime_chunk_rule(31, -2, 0, 40, &mut t), "y < 40 exigé");
        let mut t = found;
        assert!(!slime_chunk_rule(31, 0, 0, 39, &mut t), "chunk non slime");
        let mut t = found;
        let _ = slime_chunk_rule(31, 0, 0, 39, &mut t);
        let mut t2 = found;
        let _ = rand_int(&mut t2, 10);
        assert_eq!(t, t2, "tirage consommé même hors chunk slime");
    }

    /// Intégration `can_spawn_at` : slime de chunk à `y < 40` (local 94) dans
    /// un chunk slime accepté, refusé dans un chunk ordinaire ; pony/cod
    /// exigent la surface d'eau.
    #[test]
    fn slime_chunk_integration_et_surface_eau() {
        let mut world = big_world();
        let env = SpawnEnv {
            difficulty: 2,
            sky_darken: 11,
            thunder_level: 0.0,
            day_time: 0,
        };
        // Chunk slime (-2, 0) graine 31 : x local 8 dans le chunk (x = -24).
        let x = -2 * 16 + 8;
        let z = 8;
        let y = 94; // y Vanilla 30 (< 40).
        for wx in (x - 2)..=(x + 2) {
            for wz in (z - 2)..=(z + 2) {
                world.set_block_world(wx, y - 1, wz, BLOCK_STONE);
                world.set_block_world(wx, y, wz, BLOCK_AIR);
                world.set_block_world(wx, y + 1, wz, BLOCK_AIR);
                world.set_block_world(wx, y + 2, wz, BLOCK_AIR);
            }
        }
        let mut hit = false;
        let mut rng = 1u32;
        for _ in 0..200 {
            if can_spawn_at(&world, MobKind::Slime, x, y, z, env, &mut rng) {
                hit = true;
                break;
            }
        }
        assert!(hit, "slime autorisé dans un chunk slime");
        // Chunk (0, 0) non slime : aucun tirage ne passe.
        let x0 = 8;
        for wx in (x0 - 2)..=(x0 + 2) {
            for wz in (z - 2)..=(z + 2) {
                world.set_block_world(wx, y - 1, wz, BLOCK_STONE);
                world.set_block_world(wx, y, wz, BLOCK_AIR);
                world.set_block_world(wx, y + 1, wz, BLOCK_AIR);
                world.set_block_world(wx, y + 2, wz, BLOCK_AIR);
            }
        }
        let mut rng = 1u32;
        for _ in 0..80 {
            assert!(
                !can_spawn_at(&world, MobKind::Slime, x0, y, z, env, &mut rng),
                "chunk ordinaire : pas de slime"
            );
        }
        // Règle de surface d'eau (calmar) : mer locale à 127 en Overworld.
        let sea = world_sea_level(&world);
        let sx = 8;
        for yy in 100..=sea + 2 {
            world.set_block_world(sx, yy, z, BLOCK_WATER);
        }
        let light_rule = |yy: i32| {
            water_surface_rule(
                yy,
                sea,
                world.get_block_world(sx, yy - 1, z),
                world.get_block_world(sx, yy + 1, z),
            )
        };
        assert!(
            light_rule(sea),
            "calmar à la surface: sea={sea} below={} at={} above={}",
            world.get_block_world(sx, sea - 1, z),
            world.get_block_world(sx, sea, z),
            world.get_block_world(sx, sea + 1, z)
        );
        assert!(light_rule(sea - 13), "borne basse −13");
        assert!(!light_rule(sea - 14), "trop profond");
        assert!(!light_rule(sea + 1), "au-dessus de la mer");
    }

    /// `Zombie.finalizeSpawn` restauré : groupe bébé partagé, jockeys
    /// poulet (poule existante marquée ou nouvelle poule compagnon) et
    /// `Spider.finalizeSpawn` (squelette 1 %, effets partagés en Hard).
    #[test]
    fn finalize_spawn_jockeys_et_effets_araignee() {
        let world = big_world();
        let env = SpawnEnv {
            difficulty: 3,
            sky_darken: 11,
            thunder_level: 0.0,
            day_time: 0,
        };
        let pos = Vector3::new(8.0, 200.0, 8.0);
        let mut rng = 0x1357u32;

        // Groupe bébé : `zombie_baby` déjà vrai → tous les zombies bébés.
        let mut group = Some(NaturalGroup {
            zombie_baby: Some(true),
            ..NaturalGroup::default()
        });
        let mut z = Mob::new(MobKind::Zombie, pos, &mut rng);
        let _ = finalize_natural_spawn(&mut z, &world, env, &mut group, &mut rng, None, 0);
        assert!(z.baby, "ZombieGroupData.isBaby → bébé");

        // Groupe adulte : `zombie_baby` faux → jamais bébé.
        let mut group = Some(NaturalGroup {
            zombie_baby: Some(false),
            ..NaturalGroup::default()
        });
        for seed in 1..50u32 {
            let mut z = Mob::new(MobKind::Zombie, pos, &mut rng);
            let mut r = seed;
            let _ = finalize_natural_spawn(&mut z, &world, env, &mut group, &mut r, None, 0);
            assert!(!z.baby, "ZombieGroupData.isBaby=false → adulte");
        }

        // Jockey sur une poule existante (index 7).
        let mut found_existing = false;
        for seed in 1..5000u32 {
            let mut z = Mob::new(MobKind::Zombie, pos, &mut rng);
            let mut g = Some(NaturalGroup {
                zombie_baby: Some(true),
                ..NaturalGroup::default()
            });
            let mut r = seed;
            let extras = finalize_natural_spawn(&mut z, &world, env, &mut g, &mut r, Some(7), 10);
            if extras.mark_chicken == Some(7) {
                assert_eq!(z.ai.riding, Some(7), "le bébé zombie monte la poule");
                assert!(extras.companions.is_empty());
                found_existing = true;
                break;
            }
        }
        assert!(found_existing, "un tirage 5 % de jockey sur poule existante existe");

        // Jockey avec nouvelle poule compagnon : index `current_index + 1`.
        let mut found_new = false;
        for seed in 1..5000u32 {
            let mut z = Mob::new(MobKind::Zombie, pos, &mut rng);
            let mut g = Some(NaturalGroup {
                zombie_baby: Some(true),
                ..NaturalGroup::default()
            });
            let mut r = seed;
            let extras = finalize_natural_spawn(&mut z, &world, env, &mut g, &mut r, None, 10);
            if let Some(chicken) = extras.companions.first() {
                assert_eq!(chicken.kind, MobKind::Chicken);
                assert!(chicken.chicken_jockey, "poule marquée IsChickenJockey");
                assert_eq!(z.ai.riding, Some(11), "bébé zombie monte la poule au-dessus");
                found_new = true;
                break;
            }
        }
        assert!(found_new, "un tirage 5 % de nouvelle poule jockey existe");

        // Araignée : squelette cavalier 1 % (véhicule = current_index).
        let mut found_spider = false;
        for seed in 1..5000u32 {
            let mut sp = Mob::new(MobKind::Spider, pos, &mut rng);
            let mut g: Option<NaturalGroup> = None;
            let mut r = seed;
            let extras = finalize_natural_spawn(&mut sp, &world, env, &mut g, &mut r, None, 5);
            if let Some(skel) = extras.companions.first() {
                assert_eq!(skel.kind, MobKind::Skeleton);
                assert_eq!(skel.ai.riding, Some(5), "squelette monte l'araignée");
                assert!(
                    !skel.equipment.main_hand.stack.is_empty(),
                    "squelette équipé d'un arc (AbstractSkeleton.finalizeSpawn)"
                );
                found_spider = true;
                break;
            }
        }
        assert!(found_spider, "un tirage 1 % de squelette cavalier existe");

        // Effets d'araignée en Hard : tirage partagé, durée infinie.
        let mut effect_id = None;
        for seed in 1..5000u32 {
            let mut sp = Mob::new(MobKind::Spider, pos, &mut rng);
            let mut g: Option<NaturalGroup> = None;
            let mut r = seed;
            let _ = finalize_natural_spawn(&mut sp, &world, env, &mut g, &mut r, None, 0);
            if let Some(id) = g.as_ref().and_then(|g| g.spider_effect) {
                assert!(sp.has_effect(id), "effet {id} appliqué à l'araignée");
                effect_id = Some(id);
                // Deuxième membre : même effet (pas de re-tirage).
                let mut sp2 = Mob::new(MobKind::Spider, pos, &mut rng);
                let mut r2 = 12345u32;
                let _ = finalize_natural_spawn(
                    &mut sp2, &world, env, &mut g, &mut r2, None, 0,
                );
                assert!(sp2.has_effect(id), "effet partagé par le groupe");
                break;
            }
        }
        assert!(effect_id.is_some(), "tirage d'effet Hard (10 % × special) existe");
    }

    /// `finalizeSpawn` naturel : groupes/bébés (`AgeableMobGroupData`,
    /// `RabbitGroupData`, `FoxGroupData`), variantes, couleur de mouton,
    /// gènes de panda et taille des slimes.
    #[test]
    fn finalize_spawn_naturel_groupes_et_variantes() {
        let world = big_world();
        let env = SpawnEnv {
            difficulty: 3,
            sky_darken: 11,
            thunder_level: 0.0,
            day_time: 0,
        };
        let pos = Vector3::new(8.0, 200.0, 8.0);
        let mut rng = 0x1234_5678u32;

        // Lapin : variante partagée, 1ᵉʳ adulte, membres suivants bébés.
        let mut group = None;
        let mut rabbits = Vec::new();
        for _ in 0..3 {
            let mut mob = Mob::new(MobKind::Rabbit, pos, &mut rng);
            finalize_natural_spawn(&mut mob, &world, env, &mut group, &mut rng, None, 0);
            rabbits.push(mob);
        }
        assert!(!rabbits[0].baby, "premier lapin adulte");
        assert!(rabbits[1].baby && rabbits[2].baby, "RabbitGroupData 100 %");
        assert_eq!(rabbits[0].variants.rabbit, rabbits[1].variants.rabbit);
        assert_eq!(rabbits[1].variants.rabbit, rabbits[2].variants.rabbit);

        // Renard : variante partagée, bébé à partir du 3ᵉ membre.
        let mut group = None;
        let mut foxes = Vec::new();
        for _ in 0..3 {
            let mut mob = Mob::new(MobKind::Fox, pos, &mut rng);
            finalize_natural_spawn(&mut mob, &world, env, &mut group, &mut rng, None, 0);
            foxes.push(mob);
        }
        assert!(!foxes[0].baby && !foxes[1].baby, "renards 1-2 adultes");
        assert!(foxes[2].baby, "3ᵉ renard bébé");
        assert_eq!(foxes[0].variants.fox, foxes[2].variants.fox);

        // Poule : 1ᵉʳ adulte, 5 % à partir du 2ᵉ ; on force un RNG bas/haut.
        // Le bonus générique `Random spawn bonus` (`Mob.finalizeSpawn`)
        // consomme deux tirages avant la chance de bébé.
        let seed_after_bonus = |below: bool, threshold: f32| -> u32 {
            let mut s = 1u32;
            loop {
                let mut probe = s;
                let _ = crate::entity::mob::projectile::triangle(&mut probe, 0.0, 0.11485);
                let r = rand01(&mut probe);
                if (below && r <= threshold) || (!below && r > threshold) {
                    return s;
                }
                s = s.wrapping_add(1).max(1);
            }
        };
        let low = seed_after_bonus(true, 0.05);
        let high = seed_after_bonus(false, 0.5);
        let mut group = Some(NaturalGroup {
            should_spawn_baby: true,
            baby_chance: 0.05,
            group_size: 1,
            variant: None,
            ..NaturalGroup::default()
        });
        let mut chick = Mob::new(MobKind::Chicken, pos, &mut rng);
        let mut r = low;
        finalize_natural_spawn(&mut chick, &world, env, &mut group, &mut r, None, 0);
        assert!(chick.baby, "tirage <= 5 % → bébé");
        assert_eq!(group.unwrap().group_size, 2);
        let mut group = Some(NaturalGroup {
            should_spawn_baby: true,
            baby_chance: 0.05,
            group_size: 1,
            variant: None,
            ..NaturalGroup::default()
        });
        let mut chick = Mob::new(MobKind::Chicken, pos, &mut rng);
        let mut r = high;
        finalize_natural_spawn(&mut chick, &world, env, &mut group, &mut r, None, 0);
        assert!(!chick.baby, "tirage > 5 % → adulte");

        // Perroquet : variante tirée, jamais de bébé (`AgeableMobGroupData(false)`).
        let mut group = None;
        let mut r = 7u32;
        let mut parrot = Mob::new(MobKind::Parrot, pos, &mut rng);
        finalize_natural_spawn(&mut parrot, &world, env, &mut group, &mut r, None, 0);
        assert!(parrot.variants.parrot.is_some());
        assert!(!parrot.baby);
        let mut group = group;
        for _ in 0..5 {
            let mut p = Mob::new(MobKind::Parrot, pos, &mut rng);
            finalize_natural_spawn(&mut p, &world, env, &mut group, &mut r, None, 0);
            assert!(!p.baby, "un perroquet n'est jamais bébé au spawn");
        }

        // Panda : gènes tirés, santé recalculée (faible = 10 PV).
        let mut panda = Mob::new(MobKind::Panda, pos, &mut rng);
        let mut group = None;
        let mut r = 42u32;
        finalize_natural_spawn(&mut panda, &world, env, &mut group, &mut r, None, 0);
        let main = panda.variants.panda_main_gene.expect("gène principal");
        let hidden = panda.variants.panda_hidden_gene.expect("gène caché");
        assert_eq!(panda.health, panda.max_health());
        if PandaGene::variant_from_genes(main, hidden) == PandaGene::Weak {
            assert_eq!(panda.health, 10.0);
        }

        // Mouton : couleur toujours posée, distribution des tirages.
        let mut counts = std::collections::HashMap::new();
        let mut r = 12345u32;
        for _ in 0..2000 {
            let c = random_sheep_color(&mut r);
            *counts.entry(c).or_insert(0) += 1;
        }
        assert!(counts.get(&SheepColor::White).copied().unwrap_or(0) > 1400);
        assert!(counts.get(&SheepColor::Black).copied().unwrap_or(0) > 40);
        let mut sheep = Mob::new(MobKind::Sheep, pos, &mut rng);
        let mut group = None;
        finalize_natural_spawn(&mut sheep, &world, env, &mut group, &mut r, None, 0);
        assert!(sheep.variants.sheep_color.is_some());

        // Slime : tailles 1/2/4 issues de `nextInt(3)` + bonus de difficulté.
        let mut sizes = std::collections::HashSet::new();
        let mut r = 99u32;
        for _ in 0..200 {
            let mut slime = Mob::new(MobKind::Slime, pos, &mut r);
            let mut group = None;
            finalize_natural_spawn(&mut slime, &world, env, &mut group, &mut r, None, 0);
            assert!(matches!(slime.size, 1 | 2 | 4), "taille {}", slime.size);
            assert_eq!(slime.health, (slime.size * slime.size) as f32);
            sizes.insert(slime.size);
        }
        assert!(sizes.contains(&1) && sizes.contains(&4));
    }

    /// `Mob.finalizeSpawn` : le modificateur permanent générique
    /// `"Random spawn bonus"` (`triangle(0, 0.11485)`, `MultiplyBase`) est
    /// appliqué à `FOLLOW_RANGE` pour toutes les espèces (absent auparavant).
    #[test]
    fn finalize_spawn_bonus_generique_de_portee_de_poursuite() {
        let world = big_world();
        let env = SpawnEnv {
            difficulty: 2,
            day_time: 1000,
            ..Default::default()
        };
        let pos = Vector3::new(8.5, 200.0, 8.5);
        let attr = crate::entity::attributes::Attribute::FollowRange;
        for kind in [
            MobKind::Sheep,
            MobKind::Cow,
            MobKind::Pig,
            MobKind::Chicken,
        ] {
            let mut distinct = std::collections::HashSet::new();
            for seed in 1..=200u32 {
                let mut rng = seed.wrapping_mul(2_654_435_761).max(1);
                let mut mob = Mob::new(kind, pos, &mut rng);
                let base = mob.attribute_base(attr).expect("FOLLOW_RANGE fourni");
                let mut group = None;
                finalize_natural_spawn(
                    &mut mob, &world, env, &mut group, &mut rng, None, 0,
                );
                let value = mob.attribute_value(attr).expect("valeur");
                let lo = base * (1.0 - 0.11485) - 1e-3;
                let hi = base * (1.0 + 0.11485) + 1e-3;
                assert!(
                    (lo..=hi).contains(&value),
                    "{kind:?} : {value} hors de [{lo}, {hi}] (base {base})"
                );
                distinct.insert(value.to_bits());
            }
            assert!(
                distinct.len() > 20,
                "{kind:?} : le bonus doit varier ({})",
                distinct.len()
            );
        }
    }

    /// `Zombie.handleAttributes`, `Mob.populateDefaultEquipmentSlots` et
    /// `populateDefaultEquipmentEnchantments` : armure/arme aléatoires,
    /// enchantements d'objets, bonus d'attributs (recul, portée, chef) et
    /// particularités Drowned/ZombifiedPiglin, plus `AbstractSkeleton`.
    #[test]
    fn finalize_spawn_zombie_et_squelette_equipement_enchantements_attributs() {
        assert!(crate::minecraft_data::init(), "données requises");
        let world = crate::world::world::World::new();
        let env = SpawnEnv {
            difficulty: 3,
            day_time: 1_000_000,
            ..Default::default()
        };
        let armor_names = |name: &str| {
            name.ends_with("_helmet")
                || name.ends_with("_chestplate")
                || name.ends_with("_leggings")
                || name.ends_with("_boots")
        };
        let mut seen_armor = false;
        let mut seen_sword = false;
        let mut seen_shovel = false;
        let mut seen_leader = false;
        let mut seen_enchant = false;
        for seed in 1..600u32 {
            let mut new_rng = seed;
            let mut z = Mob::new(MobKind::Zombie, Vector3::new(0.5, 64.0, 0.5), &mut new_rng);
            let mut r = seed.wrapping_mul(2_654_435_761).max(1);
            let mut group = None;
            finalize_natural_spawn(&mut z, &world, env, &mut group, &mut r, None, 0);
            let base = z
                .attribute_base(crate::entity::attributes::Attribute::SpawnReinforcements)
                .expect("zombie a SPAWN_REINFORCEMENTS_CHANCE");
            assert!((0.0..0.11).contains(&base), "base renforts {base}");
            let kb = z
                .attribute_value(crate::entity::attributes::Attribute::KnockbackResistance)
                .unwrap();
            assert!((0.0..0.051).contains(&kb), "recul aléatoire {kb}");
            let follow = z
                .attribute_value(crate::entity::attributes::Attribute::FollowRange)
                .unwrap();
            // `FOLLOW_RANGE` 35 × bonus générique de spawn (`±11,485 %`) ×
            // éventuel bonus zombie (`MultiplyTotal` positif).
            assert!(
                follow >= 35.0 * (1.0 - 0.11485) - 1e-3,
                "portée de suivi {follow}"
            );
            for slot in z.equipment.armor_slots() {
                if let Some(name) = crate::entity::mob::stack_identity_name(&slot.stack) {
                    assert!(armor_names(name), "pièce d'armure inattendue : {name}");
                    seen_armor = true;
                }
                if slot
                    .meta
                    .as_ref()
                    .is_some_and(|m| !m.enchantments.is_empty())
                {
                    seen_enchant = true;
                }
            }
            if let Some(name) = crate::entity::mob::stack_identity_name(&z.equipment.main_hand.stack) {
                match name {
                    "iron_sword" => seen_sword = true,
                    "iron_shovel" => seen_shovel = true,
                    _ => {}
                }
                if z.equipment
                    .main_hand
                    .meta
                    .as_ref()
                    .is_some_and(|m| !m.enchantments.is_empty())
                {
                    seen_enchant = true;
                }
            }
            if z.max_health() > 20.0 {
                seen_leader = true;
                // Chef zombie : `setCanBreakDoors(supportsBreakDoorGoal())`.
                assert!(z.ai.can_break_doors, "chef zombie ouvre les portes");
            }
        }
        assert!(seen_armor, "aucune armure tirée sur 600 zombies");
        assert!(seen_sword && seen_shovel, "épée et pelle en fer attendues");
        assert!(seen_leader, "aucun chef zombie (MAX_HEALTH × >1)");
        assert!(seen_enchant, "aucun objet enchanté au spawn");

        // Drowned : surcharge sans armure commune, mais reçoit les enchantements
        // de `Mob` ; ZombifiedPiglin : épée en or et renforts à base 0 sans tirage.
        for seed in 1..80u32 {
            let mut new_rng = seed;
            let mut d = Mob::new(MobKind::Drowned, Vector3::new(0.5, 64.0, 0.5), &mut new_rng);
            let mut r = seed.wrapping_mul(2_654_435_761).max(1);
            let mut group = None;
            finalize_natural_spawn(&mut d, &world, env, &mut group, &mut r, None, 0);
            assert!(
                d.equipment.armor_slots().iter().all(|s| s.is_empty()),
                "Drowned ne porte pas l'armure commune"
            );
            let mut new_rng = seed;
            let mut zp = Mob::new(
                MobKind::ZombifiedPiglin,
                Vector3::new(0.5, 64.0, 0.5),
                &mut new_rng,
            );
            let mut r = seed.wrapping_mul(2_654_435_761).max(1);
            let mut group = None;
            finalize_natural_spawn(&mut zp, &world, env, &mut group, &mut r, None, 0);
            assert_eq!(
                crate::entity::mob::stack_identity_name(&zp.equipment.main_hand.stack),
                Some("golden_sword")
            );
            assert!(zp.equipment.armor_slots().iter().all(|s| s.is_empty()));
            let base = zp
                .attribute_base(crate::entity::attributes::Attribute::SpawnReinforcements)
                .unwrap();
            assert_eq!(base, 0.0, "ZombifiedPiglin : renforts à 0");
        }

        // Squelettes : arc conservé, armure possible ; WitherSkeleton : épée en
        // pierre, jamais d'armure ni d'enchantement.
        let mut skel_armor = false;
        for seed in 1..300u32 {
            let mut new_rng = seed;
            let mut sk = Mob::new(MobKind::Skeleton, Vector3::new(0.5, 64.0, 0.5), &mut new_rng);
            let mut r = seed.wrapping_mul(2_654_435_761).max(1);
            let mut group = None;
            finalize_natural_spawn(&mut sk, &world, env, &mut group, &mut r, None, 0);
            assert_eq!(
                crate::entity::mob::stack_identity_name(&sk.equipment.main_hand.stack),
                Some("bow")
            );
            for slot in sk.equipment.armor_slots() {
                if let Some(name) = crate::entity::mob::stack_identity_name(&slot.stack) {
                    assert!(armor_names(name));
                    skel_armor = true;
                }
            }
            let mut new_rng = seed;
            let mut ws = Mob::new(
                MobKind::WitherSkeleton,
                Vector3::new(0.5, 64.0, 0.5),
                &mut new_rng,
            );
            let mut r = seed.wrapping_mul(2_654_435_761).max(1);
            let mut group = None;
            finalize_natural_spawn(&mut ws, &world, env, &mut group, &mut r, None, 0);
            assert_eq!(
                crate::entity::mob::stack_identity_name(&ws.equipment.main_hand.stack),
                Some("stone_sword")
            );
            assert!(ws.equipment.armor_slots().iter().all(|s| s.is_empty()));
            assert!(ws
                .equipment
                .main_hand
                .meta
                .as_ref()
                .is_none_or(|m| m.enchantments.is_empty()));
        }
        assert!(skel_armor, "armure de squelette jamais tirée");
    }

    /// Hallowe'en : tête vide, 31 octobre, 25 % de citrouille (10 % lanterne)
    /// avec chance de drop d'armure tête 0 ; hors date, aucun tirage.
    #[test]
    fn tete_halloween_conditionnelle_et_sans_tirage_hors_date() {
        assert!(crate::minecraft_data::init(), "données requises");
        let mut seen_pumpkin = false;
        let mut seen_lantern = false;
        for seed in 1..200u32 {
            let mut rng = seed;
            let mut z = Mob::new(MobKind::Zombie, Vector3::new(0.5, 64.0, 0.5), &mut 7);
            let mut r = seed.wrapping_mul(2_654_435_761).max(1);
            z.apply_halloween_head(&mut r, 10, 31);
            if let Some(name) = crate::entity::mob::stack_identity_name(&z.equipment.head.stack) {
                match name {
                    "carved_pumpkin" => seen_pumpkin = true,
                    "jack_o_lantern" => seen_lantern = true,
                    other => panic!("tête inattendue : {other}"),
                }
                assert_eq!(z.equipment.head.drop_chance, 0.0);
                assert_eq!(z.equipment.armor_drop_chances[3], 0.0);
            }
            // Hors date : aucun tirage ni équipement.
            let mut z2 = Mob::new(MobKind::Zombie, Vector3::new(0.5, 64.0, 0.5), &mut 7);
            let mut r2 = 12345u32;
            let before = r2;
            z2.apply_halloween_head(&mut r2, 11, 1);
            assert!(z2.equipment.head.is_empty());
            assert_eq!(r2, before);
        }
        assert!(seen_pumpkin && seen_lantern);
    }

    /// `spawnMobsForChunkGeneration` : sur un chunk plat d'herbe `plains`, la
    /// boucle `while nextFloat() < creature_spawn_probability` (0,1) doit
    /// peupler ~10 % des chunks (0 ou 1 groupe le plus souvent), soit ~0,44
    /// créature par chunk en moyenne, sans emballement ni tirage à
    /// probabilité nulle.
    #[test]
    fn creatures_initiales_frequence_vanilla_bornee() {
        assert!(crate::minecraft_data::init(), "donnees requises");
        let reg = crate::world::gen::biome::biome_registry().expect("registre biomes");
        let plains_id = reg.id("minecraft:plains").expect("plains");
        let plains = crate::world::gen::biome::biome(plains_id).unwrap();
        assert!((plains.creature_spawn_probability - 0.1).abs() < 1e-6);
        let grass_state =
            crate::world::block::default_state(crate::world::chunk::BLOCK_GRASS_BLOCK);
        let mut chunk = Chunk::new(3, -2);
        for x in 0..CHUNK_SIZE_X {
            for z in 0..CHUNK_SIZE_Z {
                chunk.set_state(x, 64, z, grass_state);
            }
        }
        let min_x = 3 * CHUNK_SIZE_X as i32;
        let min_z = -2 * CHUNK_SIZE_Z as i32;
        let allowed = parse_spawners(&plains.spawners, MobCategory::Creature);
        assert!(!allowed.is_empty(), "spawners creature de plains");

        let n = 4000i64;
        let mut non_empty = 0usize;
        let mut total = 0usize;
        let mut max_mobs = 0usize;
        let mut sample: Option<(i64, Vec<InitialMobSpawn>)> = None;
        for seed in 0..n {
            let spawns =
                initial_mob_spawns_for_chunk(&chunk, seed, Dimension::Overworld, &plains);
            if !spawns.is_empty() {
                non_empty += 1;
                if sample.is_none() {
                    sample = Some((seed, spawns.clone()));
                }
            }
            total += spawns.len();
            max_mobs = max_mobs.max(spawns.len());
        }
        let fraction = non_empty as f64 / n as f64;
        let mean = total as f64 / n as f64;
        assert!(
            (0.07..=0.14).contains(&fraction),
            "fraction de chunks peuplés {fraction} ≠ probabilité 0,1"
        );
        assert!(
            (0.25..=0.70).contains(&mean),
            "moyenne créatures/chunk {mean} (Vanilla ≈ 0,44)"
        );
        assert!(
            max_mobs <= 40,
            "emballement du spawn initial : {max_mobs} créatures dans un chunk"
        );

        let (seed, spawns) = sample.expect("au moins une graine peuplée");
        assert_eq!(
            initial_mob_spawns_for_chunk(&chunk, seed, Dimension::Overworld, &plains),
            spawns,
            "déterminisme par graine"
        );
        for s in &spawns {
            assert!(
                allowed.iter().any(|d| d.kind == s.kind),
                "espèce hors spawners.creature de plains : {:?}",
                s.kind
            );
            assert!(
                s.position.0 >= min_x as f32 && s.position.0 < min_x as f32 + 16.0,
                "x dans le chunk : {}",
                s.position.0
            );
            assert!(
                s.position.2 >= min_z as f32 && s.position.2 < min_z as f32 + 16.0,
                "z dans le chunk : {}",
                s.position.2
            );
            assert_eq!(s.position.1, 65.0);
        }

        let mut empty = plains.clone();
        empty.creature_spawn_probability = 0.0;
        for seed in 0..100 {
            assert!(
                initial_mob_spawns_for_chunk(&chunk, seed, Dimension::Overworld, &empty)
                    .is_empty(),
                "probabilité nulle : aucun spawn"
            );
        }
    }

}
