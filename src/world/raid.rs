// raid.rs - Portage fidèle des raids de village (Vanilla 1.20.1).
//
// Référence : `net/minecraft/world/entity/raid/Raid.java`, `Raids.java`,
// `Raider.java`, `net/minecraft/server/level/ServerLevel.java` (`raids`).
//
// Ce module reste **pur** : ni entité, ni IA, ni rendu, ni sauvegarde. Il décrit
// l'état d'un raid, la composition exacte de ses vagues, ses transitions et les
// effets `Bad Omen` / `Hero of the Village`.
//
// ## Composition (reprise exacte de `Raid.RaiderType`)
//
// `Raid.RaiderType.VALUES`, dans l'ordre de spawn :
//
// | type       | `spawnsPerWaveBeforeBonus` (index 0..7)      |
// |------------|----------------------------------------------|
// | VINDICATOR | `[0, 0, 2, 0, 1, 4, 2, 5]`                  |
// | EVOKER     | `[0, 0, 0, 0, 0, 1, 1, 2]`                  |
// | PILLAGER   | `[0, 4, 3, 3, 4, 4, 4, 2]`                  |
// | WITCH      | `[0, 0, 0, 0, 3, 0, 0, 1]`                  |
// | RAVAGER    | `[0, 0, 0, 1, 0, 1, 0, 2]`                  |
//
// Nombre de groupes : `getNumGroups(difficulty)` = EASY 3, NORMAL 5, HARD 7,
// PEACEFUL 0. La vague bonus (`BadOmenLevel > 1`) s'ajoute après ces groupes et
// réutilise la ligne `numGroups` du tableau (`getDefaultNumSpawns(..., true)`).
//
// `getPotentialBonusSpawns` :
// - WITCH : 0 si EASY, vague <= 2 ou vague == 4 ; sinon 0..=1 ;
// - PILLAGER / VINDICATOR : EASY `nextInt(2)` puis `nextInt(i+1)`,
//   NORMAL 0..=1, HARD 0..=2 ;
// - RAVAGER : 0..=1 uniquement sur la vague bonus et hors EASY ;
// - EVOKER : jamais de bonus.
//
// Les cavaliers de ravager (`spawnGroup`) sont ajoutés à la vague 5 (pillager)
// ou aux vagues >= 7 (evoker puis vindicators), indépendamment de la difficulté
// courante (constantes `getNumGroups(NORMAL)` / `getNumGroups(HARD)`).
//
// ## Déroulement
//
// - `begin()` arme le raid et démarre le **pré-raid** de
//   `DEFAULT_PRE_RAID_TICKS` (300 ticks, `P0 = PRE_RAID_TICKS`) avant la
//   première vague, comme le constructeur Vanilla (`raidCooldownTicks = 300`)
//   et `Raid.tick` (décrément chaque tick, barre de boss qui se remplit de 0 à
//   1). C'est le chemin utilisé par le jeu (`App::tick_raids`) et la
//   sauvegarde (`PreRaidTicks`). `start()` reste une commodité de
//   test/administration qui saute le pré-raid et fait apparaître la vague 1
//   immédiatement.
// - Entre deux vagues : `WAVE_DELAY_TICKS` (300 ticks), barre de boss qui se
//   remplit pendant l'attente.
// - Victoire : après la dernière vague, `POST_RAID_TICKS` (40 ticks) puis
//   `RaidStatus::Victory` (les héros reçoivent l'effet).
// - Défaite : quand le centre n'est plus un village (`Raid.tick` : centre
//   déplacé vers une section de village proche dans un cube de ±2 sections,
//   sinon `LOSS` si des groupes sont apparus, `stop` sinon). Les raiders sont
//   placés sur une colonne valide (`WORLD_SURFACE`, chunks chargés,
//   `isSpawnPositionOk`) via [`RaidWorld`]. `on_villager_killed` reste une
//   commodité de test/administration.
// - Terminé (victoire/défaite) : le raid reste `CELEBRATION_TICKS` (600 ticks)
//   dans le gestionnaire pendant la célébration (`Raid.tick`, barre visible),
//   puis `stop()` le marque arrêté et `RaidManager::remove_finished` le retire.
//
// ## Santé des raiders et commande `/raid check`
//
// `Raid.total_health()` cumule les PV maximaux des raiders de chaque vague
// (`Raid.totalHealth`) et `health_of_living_raiders()` somme ceux des raiders
// encore vivants. Écart documenté : l'état pur du raid ne suit pas les dégâts
// subis par les entités mobiles ; la santé rapportée correspond aux PV pleins
// des raiders listés. `RaidManager::nearby_raid` reproduit
// `Raids.getNearbyRaid` (raid actif le plus proche à moins de 96 blocs en 3D,
// `< VALID_RAID_RADIUS_SQR`), en complément de `raid_at` (chunk exact).
//
// ## Aléa
//
// Vanilla utilise deux sources : `Raid.random` (composition) et
// `level.random` (positions). On reproduit cette séparation avec deux flux
// splitmix64 déterministes dérivés de la graine du raid : mêmes entrées ⇒
// mêmes vagues, mêmes positions.

use std::collections::HashMap;
use std::f32::consts::PI;

use crate::minecraft_data::{BannerPatternInstance, ItemMeta};
use crate::world::gen::feature::Pos;
use crate::world::gen::rng::mix_stafford13;

/// Niveau maximal de `Bad Omen` / `Hero of the Village`.
pub const MAX_BAD_OMEN_LEVEL: u8 = 5;
/// Nombre maximal de groupes d'un raid (HARD = 7, hors vague bonus).
pub const MAX_RAID_GROUPS: u32 = 7;
/// Nombre maximal de vagues, vague bonus comprise.
pub const MAX_RAID_WAVES: u32 = 8;
/// Délai entre la fin d'une vague et le spawn de la suivante (ticks).
pub const WAVE_DELAY_TICKS: u32 = 300;
/// `Raid.DEFAULT_PRE_RAID_TICKS` : délai avant la première vague.
pub const PRE_RAID_TICKS: u32 = 300;
/// `Raid.RAID_TIMEOUT_TICKS` : arrêt automatique du raid.
pub const RAID_TIMEOUT_TICKS: u32 = 48_000;
/// `Raid.POST_RAID_TICK_LIMIT` : délai avant de déclarer la victoire.
pub const POST_RAID_TICKS: u32 = 40;
/// `Raid.MAX_CELEBRATION_TICKS` : durée d'affichage de la barre finale.
pub const CELEBRATION_TICKS: u32 = 600;
/// Durée de l'effet `Bad Omen` (ticks, 100 min).
pub const BAD_OMEN_DURATION_TICKS: u32 = 120_000;
/// `Raid.HERO_OF_THE_VILLAGE_DURATION` (ticks, 40 min).
pub const HERO_DURATION_TICKS: u32 = 48_000;
/// `Raid.VILLAGE_RADIUS_BUFFER`.
pub const VILLAGE_RADIUS_BUFFER: i32 = 16;
/// `Raid.VALID_RAID_RADIUS_SQR` (96²).
pub const VALID_RAID_RADIUS_SQR: i32 = 9_216;
/// `Raid.RAID_REMOVAL_THRESHOLD_SQR` (112²).
pub const RAID_REMOVAL_THRESHOLD_SQR: i32 = 12_544;
/// `Raid.getMaxBadOmenLevel`.
pub const MAX_BAD_OMEN_AMPLIFIER: i32 = 4;

/// Facteur de rayon de `Raid.findRandomSpawnPos` (`32.0F * i`).
pub const SPAWN_BASE_RADIUS: f32 = 32.0;
/// `Raid.NUM_SPAWN_ATTEMPTS`.
pub const NUM_SPAWN_ATTEMPTS: u32 = 3;

/// Identifiants d'entités illager utilisés dans [`RaidSpawn::kind`].
pub const PILLAGER: &str = "minecraft:pillager";
/// Vindicator.
pub const VINDICATOR: &str = "minecraft:vindicator";
/// Evoker.
pub const EVOKER: &str = "minecraft:evoker";
/// Ravager.
pub const RAVAGER: &str = "minecraft:ravager";
/// Witch.
pub const WITCH: &str = "minecraft:witch";

/// Cadeaux documentaires offerts par les villageois sous Héros du village.
pub const HERO_GIFTS: &[&str] = &[
    "minecraft:emerald",
    "minecraft:bread",
    "minecraft:book",
    "minecraft:iron_sword",
    "minecraft:arrow",
];

/// Difficulté Vanilla (`net.minecraft.world.Difficulty`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Difficulty {
    /// Paisible : aucun raid (`getNumGroups` = 0).
    Peaceful,
    /// Facile : 3 groupes.
    Easy,
    /// Normale : 5 groupes.
    Normal,
    /// Difficile : 7 groupes.
    Hard,
}

impl Difficulty {
    /// Convertit l'index de sauvegarde/options (`0..=3`).
    pub const fn from_u8(value: u8) -> Self {
        match value {
            0 => Self::Peaceful,
            1 => Self::Easy,
            3 => Self::Hard,
            _ => Self::Normal,
        }
    }

    /// Index Vanilla (`Difficulty.ordinal()`).
    pub const fn index(self) -> u8 {
        match self {
            Self::Peaceful => 0,
            Self::Easy => 1,
            Self::Normal => 2,
            Self::Hard => 3,
        }
    }

    /// `Raid.getNumGroups(Difficulty)`.
    pub const fn get_num_groups(self) -> u32 {
        match self {
            Self::Peaceful => 0,
            Self::Easy => 3,
            Self::Normal => 5,
            Self::Hard => 7,
        }
    }
}

/// État d'un raid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RaidStatus {
    /// Raid en cours (vagues restantes ou illagers vivants).
    Ongoing,
    /// Toutes les vagues ont été éliminées.
    Victory,
    /// Le village est perdu.
    Loss,
}

impl RaidStatus {
    /// Vrai si le raid est terminé (victoire ou défaite).
    pub fn is_finished(self) -> bool {
        !matches!(self, RaidStatus::Ongoing)
    }

    /// Nom persisté (compatible `SavedRaid::status_name`).
    pub const fn name(self) -> &'static str {
        match self {
            Self::Ongoing => "ongoing",
            Self::Victory => "victory",
            Self::Loss => "loss",
        }
    }
}

/// `Raid.RaiderType` : type, table de spawn par vague, ordre de `VALUES`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RaiderType {
    /// Vindicator.
    Vindicator,
    /// Evoker.
    Evoker,
    /// Pillager.
    Pillager,
    /// Witch.
    Witch,
    /// Ravager.
    Ravager,
}

impl RaiderType {
    /// `Raid.RaiderType.VALUES` (ordre de spawn).
    pub const VALUES: [RaiderType; 5] = [
        RaiderType::Vindicator,
        RaiderType::Evoker,
        RaiderType::Pillager,
        RaiderType::Witch,
        RaiderType::Ravager,
    ];

    /// `entityType` sous forme d'identifiant.
    pub const fn kind(self) -> &'static str {
        match self {
            Self::Vindicator => VINDICATOR,
            Self::Evoker => EVOKER,
            Self::Pillager => PILLAGER,
            Self::Witch => WITCH,
            Self::Ravager => RAVAGER,
        }
    }

    /// `spawnsPerWaveBeforeBonus` (index 0 = inutilisé).
    pub const fn spawns_per_wave(self) -> [u32; 8] {
        match self {
            Self::Vindicator => [0, 0, 2, 0, 1, 4, 2, 5],
            Self::Evoker => [0, 0, 0, 0, 0, 1, 1, 2],
            Self::Pillager => [0, 4, 3, 3, 4, 4, 4, 2],
            Self::Witch => [0, 0, 0, 0, 3, 0, 0, 1],
            Self::Ravager => [0, 0, 0, 1, 0, 1, 0, 2],
        }
    }

    /// `Raider.canBeLeader()` : vrai pour tous les illagers de raid.
    pub const fn can_be_leader(self) -> bool {
        true
    }
}

/// Identifiant de l'item bannière utilisé par le capitaine. En 1.20.1 il
/// n'existe **pas** d'item `minecraft:ominous_banner` : Vanilla part d'une
/// `WHITE_BANNER` et y ajoute les motifs (`Raid.getLeaderBannerInstance`).
pub const OMINOUS_BANNER_ITEM: &str = "minecraft:white_banner";

/// Nombre de motifs de la bannière funeste (`Raid.getLeaderBannerInstance`).
pub const OMINOUS_BANNER_PATTERN_COUNT: usize = 8;

/// `ItemStack.TooltipPart.ADDITIONAL.getMask()` (`1 << 5`) : Vanilla masque
/// cette section via `hideTooltipPart(ADDITIONAL)` (et non
/// `HIDE_POTION_EFFECTS`). Écrit dans `HideFlags`.
pub const OMINOUS_BANNER_HIDE_FLAGS: i32 = 1 << 5;

/// Motifs de la bannière funeste, dans l'ordre de `Raid.getLeaderBannerInstance`
/// (1.20.1) : `(hashname BannerPattern, DyeColor.getId())`.
pub const OMINOUS_BANNER_PATTERNS: [(&str, u8); OMINOUS_BANNER_PATTERN_COUNT] = [
    ("mr", 9),  // RHOMBUS_MIDDLE, CYAN
    ("bs", 8),  // STRIPE_BOTTOM, LIGHT_GRAY
    ("cs", 7),  // STRIPE_CENTER, GRAY
    ("bo", 8),  // BORDER, LIGHT_GRAY
    ("ms", 15), // STRIPE_MIDDLE, BLACK
    ("hh", 8),  // HALF_HORIZONTAL, LIGHT_GRAY
    ("mc", 8),  // CIRCLE_MIDDLE, LIGHT_GRAY
    ("bo", 15), // BORDER, BLACK
];

/// Construit les métadonnées de la bannière funeste du capitaine
/// (`Raid.getLeaderBannerInstance`) : `BlockEntityTag.Patterns` + `HideFlags`.
pub fn ominous_banner_meta() -> ItemMeta {
    ItemMeta {
        patterns: OMINOUS_BANNER_PATTERNS
            .iter()
            .map(|(pattern, color)| BannerPatternInstance::new(pattern, *color))
            .collect(),
        hide_flags: OMINOUS_BANNER_HIDE_FLAGS,
        ..ItemMeta::default()
    }
}

/// Vrai si `meta` porte exactement les motifs et `HideFlags` de la bannière
/// funeste (comparaison utilisée par `Raider.ALLOWED_ITEMS`).
pub fn is_ominous_banner_meta(meta: &ItemMeta) -> bool {
    meta.hide_flags == OMINOUS_BANNER_HIDE_FLAGS
        && meta.patterns.len() == OMINOUS_BANNER_PATTERN_COUNT
        && meta
            .patterns
            .iter()
            .zip(OMINOUS_BANNER_PATTERNS.iter())
            .all(|(instance, (pattern, color))| {
                instance.pattern == *pattern && instance.color == *color
            })
}

/// Un illager à faire apparaître.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RaidSpawn {
    /// Identifiant d'entité (`minecraft:pillager`, …).
    pub kind: String,
    /// Position de bloc de spawn.
    pub pos: Pos,
    /// Numéro de vague (1-based).
    pub wave: u32,
    /// Capitaine de la vague (`Raid.setLeader` : bannière funeste en tête).
    /// Exactement un capitaine par groupe, comme `Raid.spawnGroup`.
    pub captain: bool,
}

/// Une vague de raid, renvoyée par [`Raid::spawn_wave`] / [`Raid::tick`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RaidWave {
    /// Numéro de vague (1-based).
    pub wave: u32,
    /// Nombre total de vagues du raid.
    pub total_waves: u32,
    /// Illagers à créer, dans l'ordre déterministe de `RaiderType.VALUES`.
    pub spawns: Vec<RaidSpawn>,
    /// Cavaliers de ravager (`Raid.spawnGroup` : `startRiding`). Ils occupent
    /// la même position de bloc que leur monture et sont comptés dans le raid.
    pub passengers: Vec<RaidSpawn>,
    /// Vrai pour la vague bonus (`BadOmenLevel > 1`).
    pub bonus_wave: bool,
}

impl RaidWave {
    /// Nombre d'illagers de la vague (cavaliers compris).
    pub fn len(&self) -> usize {
        self.spawns.len() + self.passengers.len()
    }

    /// Vrai si la vague ne contient aucun illager (jamais le cas en pratique).
    pub fn is_empty(&self) -> bool {
        self.spawns.is_empty() && self.passengers.is_empty()
    }

    /// Vrai s'il s'agit de la dernière vague.
    pub fn is_last(&self) -> bool {
        self.wave >= self.total_waves
    }

    /// Tous les illagers, cavaliers compris.
    pub fn all_spawns(&self) -> impl Iterator<Item = &RaidSpawn> {
        self.spawns.iter().chain(self.passengers.iter())
    }
}

/// Barre de boss d'un raid (`ServerBossEvent`).
///
/// `BossBarColor.RED` / `BossBarOverlay.NOTCHED_10` sont exposés comme chaînes
/// pour que l'application puisse les traduire sans dépendre de l'UI.
#[derive(Debug, Clone, PartialEq)]
pub struct RaidBossBar {
    /// Nom affiché (`event.minecraft.raid[...]`).
    pub name: String,
    /// Progression `0.0..=1.0`.
    pub progress: f32,
    /// Visibilité (`BossEvent.setVisible`).
    pub visible: bool,
    /// Couleur Vanilla (`red`).
    pub color: &'static str,
    /// Surcharge Vanilla (`notched_10`).
    pub overlay: &'static str,
}

/// Texte de la barre de raid.
pub const RAID_BAR_NAME: &str = "Raid";
/// Texte de victoire.
pub const RAID_BAR_VICTORY: &str = "Raid - Victory";
/// Texte de défaite.
pub const RAID_BAR_DEFEAT: &str = "Raid - Defeat";
/// Couleur `BossBarColor.RED`.
pub const RAID_BAR_COLOR: &str = "red";
/// Surcharge `BossBarOverlay.NOTCHED_10`.
pub const RAID_BAR_OVERLAY: &str = "notched_10";

/// Générateur déterministe (splitmix64) reproduisant `RandomSource` pour la
/// composition et les positions. Vanilla utilise deux flux distincts ; le raid
/// en maintient deux, dérivés de la graine.
#[derive(Debug, Clone, PartialEq, Eq)]
struct RaidRng {
    state: u64,
}

impl RaidRng {
    fn new(seed: u64) -> Self {
        Self {
            state: seed ^ 0x9E37_79B9_7F4A_7C15,
        }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        mix_stafford13(self.state)
    }

    /// `RandomSource.nextInt(bound)` (0..bound), 0 si `bound <= 0`.
    fn next_i32(&mut self, bound: i32) -> i32 {
        if bound <= 0 {
            0
        } else {
            ((self.next_u64() >> 33) % bound as u64) as i32
        }
    }

    /// `RandomSource.nextFloat()` dans `[0, 1)`.
    fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) / ((1u32 << 24) as f32)
    }
}

/// Raid d'un village.
///
/// Le champ [`Raid::spawned`] contient les illagers **encore vivants** : ils y
/// sont ajoutés par [`Raid::spawn_wave`] et retirés par
/// [`Raid::on_illager_killed`]. L'application n'a donc pas à maintenir une
/// seconde liste, mais reste libre d'ignorer ce champ si elle suit ses entités.

/// Contexte monde consulté par le tick d'un raid (Vanilla `ServerLevel` :
/// `getHeight(WORLD_SURFACE)`, `hasChunksAt`, `isSpawnPositionOk`,
/// `isVillage`, `moveRaidCenterToNearbyVillageSection`).
///
/// Le module reste pur : les tests sans monde utilisent [`PureRaidWorld`]
/// (hauteur du centre, village toujours présent, aucun déplacement).
pub trait RaidWorld {
    /// Hauteur de spawn valide pour une colonne `(x, z)` (`WORLD_SURFACE` +
    /// chunks chargés + `isSpawnPositionOk`), ou `None`.
    fn raid_spawn_y(&self, x: i32, z: i32) -> Option<i32>;
    /// `ServerLevel.isVillage(BlockPos)`.
    fn is_village(&self, pos: Pos) -> bool;
    /// `Raid.moveRaidCenterToNearbyVillageSection` : centre de section d'un
    /// village dans `SectionPos.cube(center, 2)`, le plus proche.
    fn nearby_village_section_center(&self, center: Pos) -> Option<Pos>;
}

/// Monde factice des appels purs (`Raid::spawn_wave`, `Raid::tick`,
/// `Raid::start`) : hauteur du centre, aucune perte faute de village.
struct PureRaidWorld {
    center_y: i32,
}

impl RaidWorld for PureRaidWorld {
    fn raid_spawn_y(&self, _x: i32, _z: i32) -> Option<i32> {
        Some(self.center_y)
    }
    fn is_village(&self, _pos: Pos) -> bool {
        true
    }
    fn nearby_village_section_center(&self, _center: Pos) -> Option<Pos> {
        None
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Raid {
    /// Centre du village (position de bloc, généralement la cloche).
    pub center: Pos,
    /// Niveau de Bad Omen ayant déclenché le raid (0 = non déclenchable).
    pub bad_omen_level: u8,
    /// Nombre de groupes déjà fait apparaître (0 avant [`Raid::start`]).
    pub wave: u32,
    /// Ticks écoulés depuis le début du raid.
    pub ticks: u32,
    /// État courant.
    pub status: RaidStatus,
    /// Identifiants (UUID tronqués en `u64`) des joueurs devenus héros.
    pub heroes: Vec<u64>,
    /// Illagers encore vivants.
    pub spawned: Vec<RaidSpawn>,
    difficulty: Difficulty,
    num_groups: u32,
    seed: u64,
    started: bool,
    stopped: bool,
    /// `Raid.raidCooldownTicks` : ticks restants avant la prochaine vague
    /// (pré-raid initial de 300 ticks, puis 300 ticks entre deux vagues).
    pre_raid_ticks: u32,
    post_raid_ticks: u32,
    celebration_ticks: u32,
    /// Taille de la vague courante (cavaliers compris), pour la barre.
    wave_size: u32,
    /// `Raid.totalHealth` : somme des PV maximaux des raiders apparus (les PV
    /// courants des entités sont suivis côté application ; voir
    /// [`Raid::health_of_living_raiders`]).
    total_health: f32,
    /// Victoire/défaite déjà annoncée à l'application (transitoire : un raid
    /// terminé reste 600 ticks dans le gestionnaire, comme `Raid.tick` côté
    /// Vanilla, mais son événement n'est émis qu'une fois).
    finished_announced: bool,
    composition_rng: RaidRng,
    position_rng: RaidRng,
}

impl Raid {
    /// Crée un raid inactif en difficulté **Normale** (compatibilité de l'API
    /// existante ; utiliser [`Raid::new_with_difficulty`] pour le monde réel).
    pub fn new(center: Pos, bad_omen_level: u8, seed: u64) -> Self {
        Self::new_with_difficulty(center, bad_omen_level, Difficulty::Normal, seed)
    }

    /// Crée un raid inactif pour une difficulté donnée. Appeler
    /// [`Raid::start`] pour lancer la vague 1.
    ///
    /// `bad_omen_level` est borné à `0..=5`. Un niveau 0 ne peut pas démarrer.
    pub fn new_with_difficulty(
        center: Pos,
        bad_omen_level: u8,
        difficulty: Difficulty,
        seed: u64,
    ) -> Self {
        let level = bad_omen_level.min(MAX_BAD_OMEN_LEVEL);
        Self {
            center,
            bad_omen_level: level,
            wave: 0,
            ticks: 0,
            status: RaidStatus::Ongoing,
            heroes: Vec::new(),
            spawned: Vec::new(),
            difficulty,
            num_groups: difficulty.get_num_groups(),
            seed,
            started: false,
            stopped: false,
            pre_raid_ticks: PRE_RAID_TICKS,
            post_raid_ticks: 0,
            celebration_ticks: 0,
            wave_size: 0,
            total_health: 0.0,
            finished_announced: false,
            composition_rng: RaidRng::new(seed),
            position_rng: RaidRng::new(seed ^ 0x5DEECE66D),
        }
    }

    /// Crée un raid depuis un effet [`BadOmen`] (difficulté Normale).
    pub fn from_bad_omen(center: Pos, omen: BadOmen, seed: u64) -> Self {
        Self::new(center, omen.level, seed)
    }

    /// Crée un raid depuis un effet [`BadOmen`] pour une difficulté donnée.
    pub fn from_bad_omen_with_difficulty(
        center: Pos,
        omen: BadOmen,
        difficulty: Difficulty,
        seed: u64,
    ) -> Self {
        Self::new_with_difficulty(center, omen.level, difficulty, seed)
    }

    /// Graine déterministe du raid.
    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// Vrai si [`Raid::start`] a déjà été appelé.
    pub fn started(&self) -> bool {
        self.started
    }

    /// Difficulté du raid (fixée à la création, comme `numGroups`).
    pub fn difficulty(&self) -> Difficulty {
        self.difficulty
    }

    /// `Raid.getEnchantOdds()` (Raid.java:780-791) : probabilité qu'un
    /// pillager ou vindicator reçoive son équipement de raid enchanté
    /// (`applyRaidBuffs`), selon le niveau de Bad Omen du raid.
    pub fn enchant_odds(&self) -> f32 {
        Self::enchant_odds_for_level(self.bad_omen_level)
    }

    /// Table `getEnchantOdds` pour un niveau de Bad Omen (1..=5).
    pub fn enchant_odds_for_level(bad_omen_level: u8) -> f32 {
        match bad_omen_level {
            2 => 0.1,
            3 => 0.25,
            4 => 0.5,
            5 => 0.75,
            _ => 0.0,
        }
    }

    /// `Raid.numGroups`.
    pub fn num_groups(&self) -> u32 {
        self.num_groups
    }

    /// Vrai si une vague bonus suit les groupes normaux (`BadOmenLevel > 1`).
    pub fn has_bonus_wave(&self) -> bool {
        self.bad_omen_level > 1
    }

    /// Nombre total de vagues : `numGroups + (BadOmenLevel > 1 ? 1 : 0)`.
    pub fn total_waves(&self) -> u32 {
        if self.bad_omen_level == 0 || self.difficulty == Difficulty::Peaceful {
            return 0;
        }
        self.num_groups + u32::from(self.has_bonus_wave())
    }

    /// Ajuste la difficulté (restauration depuis une sauvegarde qui ne la
    /// stocke pas). Les groupes déjà apparus ne sont pas modifiés.
    pub fn set_difficulty(&mut self, difficulty: Difficulty) {
        self.difficulty = difficulty;
        self.num_groups = difficulty.get_num_groups();
    }

    /// Chunk du centre du village (clé de [`RaidManager`]).
    pub fn chunk(&self) -> (i32, i32) {
        chunk_key(self.center)
    }

    /// Nombre d'illagers encore vivants.
    pub fn alive(&self) -> usize {
        self.spawned.len()
    }

    /// Vrai si le raid a été arrêté (`Raid.stop`).
    pub fn is_stopped(&self) -> bool {
        self.stopped
    }

    /// Vrai si le raid est actif (`!isStopped`, Vanilla `isActive`).
    pub fn is_active(&self) -> bool {
        !self.stopped
    }

    /// Vrai si le raid est terminé (victoire/défaite).
    pub fn is_over(&self) -> bool {
        self.status.is_finished()
    }

    /// `Raid.isVictory`.
    pub fn is_victory(&self) -> bool {
        self.status == RaidStatus::Victory
    }

    /// `Raid.isLoss`.
    pub fn is_loss(&self) -> bool {
        self.status == RaidStatus::Loss
    }

    /// `Raid.getGroupsSpawned`.
    pub fn groups_spawned(&self) -> u32 {
        self.wave
    }

    /// `Raid.getBadOmenLevel`.
    pub fn bad_omen_level(&self) -> u8 {
        self.bad_omen_level
    }

    /// `Raid.getMaxBadOmenLevel` (constante Vanilla 5).
    pub fn max_bad_omen_level(&self) -> u8 {
        MAX_BAD_OMEN_LEVEL
    }

    /// `Raid.setBadOmenLevel` (la commande `/raid setomen` borne à
    /// `max_bad_omen_level` avant l'appel).
    pub fn set_bad_omen_level(&mut self, level: u8) {
        self.bad_omen_level = level.min(MAX_BAD_OMEN_LEVEL);
    }

    /// `Raid.getTotalRaidersAlive` : raiders encore listés comme vivants.
    pub fn total_raiders_alive(&self) -> usize {
        self.spawned.len()
    }

    /// `Raid.getHealthOfLivingRaiders` : somme des PV **maximaux** des raiders
    /// vivants. Écart documenté : les dégâts subis par les entités mobiles ne
    /// sont pas suivis dans l'état pur du raid, la valeur est donc plafonnée
    /// aux PV pleins (suffisante pour `/raid check` et la barre de progression
    /// tant que les raiders sont intacts).
    pub fn health_of_living_raiders(&self) -> f32 {
        self.spawned
            .iter()
            .filter_map(|spawn| {
                crate::entity::registry::MobKind::from_name(&spawn.kind)
                    .map(|kind| kind.info().max_health)
            })
            .fold(0.0f32, |acc, hp| acc + hp)
    }

    /// `Raid.getTotalHealth` : PV maximaux cumulés des raiders apparus depuis
    /// le début du raid. Après restauration (champ non persisté), retombe sur
    /// les raiders vivants.
    pub fn total_health(&self) -> f32 {
        let alive = self.health_of_living_raiders();
        if self.total_health > 0.0 {
            self.total_health.max(alive)
        } else {
            alive
        }
    }

    /// Vrai si la vague courante est terminée et attend la suivante.
    pub fn waiting_for_next_wave(&self) -> bool {
        self.started
            && !self.stopped
            && self.status == RaidStatus::Ongoing
            && self.spawned.is_empty()
            && self.wave < self.total_waves()
    }

    /// Ticks restants avant la prochaine vague, si une attente est en cours
    /// (pré-raid initial ou délai entre deux vagues).
    pub fn next_wave_ticks(&self) -> Option<u32> {
        (self.started
            && !self.stopped
            && self.status == RaidStatus::Ongoing
            && self.spawned.is_empty()
            && self.has_more_waves()
            && self.pre_raid_ticks > 0)
            .then_some(self.pre_raid_ticks)
    }

    /// `Raid.raidCooldownTicks` : ticks restants de pré-raid ou d'entre-vagues.
    pub fn pre_raid_ticks(&self) -> u32 {
        self.pre_raid_ticks
    }

    /// Restaure le compteur de pré-raid/entre-vagues (sauvegarde).
    pub fn set_pre_raid_ticks(&mut self, ticks: u32) {
        self.pre_raid_ticks = ticks;
    }

    /// `Raid.isBetweenWaves` : première vague apparue, tous les raiders morts
    /// et délai entre vagues en cours.
    pub fn is_between_waves(&self) -> bool {
        self.started
            && !self.stopped
            && self.status == RaidStatus::Ongoing
            && self.wave > 0
            && self.spawned.is_empty()
            && self.pre_raid_ticks > 0
    }

    /// `Raid.hasFirstWaveSpawned`.
    pub fn has_first_wave_spawned(&self) -> bool {
        self.wave > 0
    }

    /// `Raid.hasMoreWaves`.
    pub fn has_more_waves(&self) -> bool {
        self.wave < self.total_waves()
    }

    /// `Raid` créé puis activé : arme le raid et démarre le **pré-raid** de
    /// [`PRE_RAID_TICKS`] ticks avant la vague 1 (chemin fidèle Vanilla).
    ///
    /// Renvoie `false` si le niveau de Bad Omen est 0 ou la difficulté
    /// paisible. Un raid déjà terminé est réinitialisé (`ticks`, `wave`,
    /// `heroes`, `spawned`, RNG de composition/position).
    pub fn begin(&mut self) -> bool {
        if self.bad_omen_level == 0 || self.total_waves() == 0 {
            return false;
        }
        self.started = true;
        self.stopped = false;
        self.status = RaidStatus::Ongoing;
        self.wave = 0;
        self.ticks = 0;
        self.heroes.clear();
        self.spawned.clear();
        self.pre_raid_ticks = PRE_RAID_TICKS;
        self.post_raid_ticks = 0;
        self.celebration_ticks = 0;
        self.wave_size = 0;
        self.finished_announced = false;
        self.composition_rng = RaidRng::new(self.seed);
        self.position_rng = RaidRng::new(self.seed ^ 0x5DEECE66D);
        true
    }

    /// Démarre le raid et fait apparaître la vague 1 **immédiatement**
    /// (commodité tests/administration : saute le pré-raid de 300 ticks).
    ///
    /// Le chemin de jeu fidèle est [`Raid::begin`] puis [`Raid::tick`].
    /// Renvoie `None` si le niveau de Bad Omen est 0 ou la difficulté
    /// paisible.
    pub fn start(&mut self) -> Option<RaidWave> {
        let world = PureRaidWorld {
            center_y: self.center.y,
        };
        self.start_in(&world)
    }

    /// [`Raid::start`] avec contexte monde (résolution du point de spawn).
    pub fn start_in(&mut self, world: &dyn RaidWorld) -> Option<RaidWave> {
        if !self.begin() {
            return None;
        }
        self.pre_raid_ticks = 0;
        self.spawn_wave_in(world)
    }

    /// Fait apparaître la prochaine vague sans attendre le délai.
    ///
    /// Renvoie `None` si le raid n'est pas en cours, n'a pas démarré, si des
    /// illagers sont encore vivants ou si toutes les vagues ont déjà été fait
    /// apparaître. Utile aux tests et aux commandes d'administration ; le
    /// chemin normal est [`Raid::tick`].
    pub fn spawn_wave(&mut self) -> Option<RaidWave> {
        let world = PureRaidWorld {
            center_y: self.center.y,
        };
        self.spawn_wave_in(&world)
    }

    /// [`Raid::spawn_wave`] avec résolution du point de spawn dans le monde.
    ///
    /// `Raid.spawnWave` : jusqu'à 4 tentatives (`findRandomSpawnPos(k, 20)`,
    /// `k = 0..=3`) ; si aucune colonne valide n'existe, `stop()`.
    pub fn spawn_wave_in(&mut self, world: &dyn RaidWorld) -> Option<RaidWave> {
        if !self.started
            || self.stopped
            || self.status != RaidStatus::Ongoing
            || !self.spawned.is_empty()
        {
            return None;
        }
        let total = self.total_waves();
        if self.wave >= total {
            return None;
        }

        let wave_no = self.wave + 1;
        let bonus_wave = self.wave == self.num_groups && self.has_bonus_wave();
        let mut spawn_pos = None;
        for attempt in 0..=3u32 {
            if let Some(pos) = self.find_random_spawn_pos_in(attempt, 20, world) {
                spawn_pos = Some(pos);
                break;
            }
        }
        let Some(spawn_pos) = spawn_pos else {
            self.stop();
            return None;
        };
        let mut spawns = Vec::new();
        let mut passengers = Vec::new();
        let mut captain_assigned = false;
        let mut ravager_index = 0u32;

        // `Raid.spawnGroup` : parcourt `RaiderType.VALUES`, calcule le nombre
        // par défaut puis les spawns bonus, et crée les raiders dans cet ordre.
        for raider_type in RaiderType::VALUES {
            let default = self.default_num_spawns(raider_type, wave_no, bonus_wave);
            let bonus = self.get_potential_bonus_spawns(raider_type, wave_no, bonus_wave);
            let count = default + bonus;

            for _ in 0..count {
                let captain = !captain_assigned && raider_type.can_be_leader();
                if captain {
                    captain_assigned = true;
                }
                spawns.push(RaidSpawn {
                    kind: raider_type.kind().to_string(),
                    pos: spawn_pos,
                    wave: wave_no,
                    captain,
                });

                // `Raid.spawnGroup` : cavaliers de ravager. La condition porte
                // sur le numéro de groupe, pas sur la difficulté courante.
                if raider_type == RaiderType::Ravager {
                    let rider_kind = if wave_no == Difficulty::Normal.get_num_groups() {
                        Some(PILLAGER)
                    } else if wave_no >= Difficulty::Hard.get_num_groups() {
                        if ravager_index == 0 {
                            Some(EVOKER)
                        } else {
                            Some(VINDICATOR)
                        }
                    } else {
                        None
                    };
                    ravager_index += 1;
                    if let Some(kind) = rider_kind {
                        passengers.push(RaidSpawn {
                            kind: kind.to_string(),
                            pos: spawn_pos,
                            wave: wave_no,
                            captain: false,
                        });
                    }
                }
            }
        }

        let wave_health: f32 = spawns
            .iter()
            .chain(passengers.iter())
            .filter_map(|spawn| {
                crate::entity::registry::MobKind::from_name(&spawn.kind)
                    .map(|kind| kind.info().max_health)
            })
            .fold(0.0f32, |acc, hp| acc + hp);
        self.total_health += wave_health;
        self.spawned.extend(spawns.iter().cloned());
        self.spawned.extend(passengers.iter().cloned());
        self.wave = wave_no;
        self.pre_raid_ticks = 0;
        self.post_raid_ticks = 0;
        self.wave_size = (spawns.len() + passengers.len()) as u32;
        Some(RaidWave {
            wave: wave_no,
            total_waves: total,
            spawns,
            passengers,
            bonus_wave,
        })
    }

    /// Avance le raid d'un tick.
    ///
    /// - compte le temps écoulé (`ticks`) et applique le timeout 48 000 ticks ;
    /// - arrête le raid en difficulté paisible ;
    /// - pendant l'attente, remplit la barre de boss puis fait apparaître la
    ///   vague suivante après [`WAVE_DELAY_TICKS`] ;
    /// - après la dernière vague, attend [`POST_RAID_TICKS`] puis passe en
    ///   [`RaidStatus::Victory`] ;
    /// - pendant la célébration, arrête le raid après [`CELEBRATION_TICKS`].
    ///
    /// Renvoie la vague éventuellement créée.
    pub fn tick(&mut self) -> Option<RaidWave> {
        let world = PureRaidWorld {
            center_y: self.center.y,
        };
        self.tick_in(&world)
    }

    /// [`Raid::tick`] avec contexte monde : déplacement du centre vers un
    /// village proche, défaite/arrêt hors village et spawn sur colonne valide.
    pub fn tick_in(&mut self, world: &dyn RaidWorld) -> Option<RaidWave> {
        if self.stopped {
            return None;
        }
        if self.status.is_finished() {
            self.celebration_ticks = self.celebration_ticks.saturating_add(1);
            if self.celebration_ticks >= CELEBRATION_TICKS {
                self.stop();
            }
            return None;
        }
        if !self.started {
            return None;
        }
        if self.difficulty == Difficulty::Peaceful {
            self.stop();
            return None;
        }

        // `Raid.tick` : hors village, rapprocher le centre d'une section de
        // village dans un cube de ±2 sections ; s'il n'y en a toujours pas,
        // défaite si des groupes sont apparus, arrêt sinon.
        if !world.is_village(self.center) {
            if let Some(center) = world.nearby_village_section_center(self.center) {
                self.center = center;
            }
        }
        if !world.is_village(self.center) {
            if self.wave > 0 {
                self.status = RaidStatus::Loss;
            } else {
                self.stop();
            }
            return None;
        }

        self.ticks = self.ticks.saturating_add(1);
        if self.ticks >= RAID_TIMEOUT_TICKS {
            self.stop();
            return None;
        }

        // Pré-raid initial puis délai entre deux vagues
        // (`Raid.raidCooldownTicks` : décrémenté tant que `i == 0` et qu'il
        // reste des vagues ; la vague apparaît le tick où le compteur tombe à
        // 0, comme `shouldSpawnGroup`).
        if self.spawned.is_empty() && self.has_more_waves() {
            if self.pre_raid_ticks > 0 {
                self.pre_raid_ticks -= 1;
            }
            if self.pre_raid_ticks == 0 {
                if let Some(wave) = self.spawn_wave_in(world) {
                    return Some(wave);
                }
            }
            return None;
        }

        // Victoire : dernière vague tuée puis 40 ticks (`POST_RAID_TICK_LIMIT`).
        if self.spawned.is_empty() && !self.has_more_waves() {
            if self.post_raid_ticks < POST_RAID_TICKS {
                self.post_raid_ticks += 1;
            }
            if self.post_raid_ticks >= POST_RAID_TICKS {
                self.finish(RaidStatus::Victory);
            }
        }
        None
    }

    /// `Raid.joinRaid(group, raider, null, true)` déclenché par
    /// `PathfindToRaidGoal.recruitNearby` : ajoute un raider déjà présent dans
    /// le monde au raid actif, dans le groupe `groupsSpawned` (vague
    /// courante). Retourne `false` si le raid n'est pas actif.
    pub fn join_raider(&mut self, kind: &str, pos: Pos) -> bool {
        if self.status != RaidStatus::Ongoing || self.stopped {
            return false;
        }
        self.spawned.push(RaidSpawn {
            kind: kind.to_string(),
            pos,
            wave: self.wave,
            captain: false,
        });
        true
    }

    /// Notifie la mort d'un illager du raid (n'importe lequel).
    ///
    /// Retire un élément de [`Raid::spawned`]. La victoire est déclarée par
    /// [`Raid::tick`] après [`POST_RAID_TICKS`]. Renvoie `true` si le raid
    /// vient de se terminer.
    pub fn on_illager_killed(&mut self) -> bool {
        self.remove_illager(|_| true)
    }

    /// Notifie la mort d'un illager d'un type donné.
    pub fn on_illager_killed_of(&mut self, kind: &str) -> bool {
        self.remove_illager(|spawn| spawn.kind == kind)
    }

    /// Notifie la mort d'un villageois.
    ///
    /// **Écart applicatif documenté** : Vanilla ne passe pas en `LOSS` à
    /// chaque villageois tué, mais quand le centre du raid n'est plus un
    /// village (`Raid.tick`). Le moteur Rust n'expose pas encore `isVillage`,
    /// donc l'application conserve cette approximation historique.
    ///
    /// Renvoie `true` si le raid était en cours et vient de passer en
    /// [`RaidStatus::Loss`].
    pub fn on_villager_killed(&mut self) -> bool {
        if !self.started || self.stopped || self.status != RaidStatus::Ongoing {
            return false;
        }
        self.finish(RaidStatus::Loss)
    }

    /// `Raid.stop` : désactive le raid (retiré par le gestionnaire) et masque
    /// la barre de boss.
    pub fn stop(&mut self) {
        self.stopped = true;
    }

    /// Vrai si la fin du raid (victoire/défaite) a déjà été annoncée.
    pub fn is_finished_announced(&self) -> bool {
        self.finished_announced
    }

    /// Marque la fin du raid comme annoncée (évite de rejouer l'événement à
    /// chaque tick de célébration ou après rechargement d'une sauvegarde).
    pub fn mark_finished_announced(&mut self) {
        self.finished_announced = true;
    }

    /// Termine le raid avec `status` (Victory ou Loss).
    ///
    /// Renvoie `false` si le raid était déjà terminé ou si `status` est
    /// [`RaidStatus::Ongoing`]. Les illagers déjà apparus restent listés dans
    /// [`Raid::spawned`] pour que l'appelant puisse les nettoyer.
    pub fn finish(&mut self, status: RaidStatus) -> bool {
        if status == RaidStatus::Ongoing || self.status != RaidStatus::Ongoing {
            return false;
        }
        self.status = status;
        true
    }

    /// Ajoute un joueur à la liste des héros (idempotent).
    ///
    /// Vanilla (`Raider.die`) ajoute le joueur qui tue n'importe quel raider.
    pub fn add_hero(&mut self, player: u64) -> bool {
        if self.status != RaidStatus::Ongoing || self.stopped || self.heroes.contains(&player) {
            return false;
        }
        self.heroes.push(player);
        true
    }

    /// Récompense Héros du village, uniquement après une victoire.
    pub fn hero_reward(&self) -> Option<HeroReward> {
        if self.status != RaidStatus::Victory {
            return None;
        }
        hero_reward(self.bad_omen_level)
    }

    /// Récompense pour chaque héros enregistré (vide si pas de victoire).
    pub fn hero_rewards(&self) -> Vec<(u64, HeroReward)> {
        match self.hero_reward() {
            Some(reward) => self
                .heroes
                .iter()
                .map(|player| (*player, reward.clone()))
                .collect(),
            None => Vec::new(),
        }
    }

    /// Barre de boss courante (`ServerBossEvent`).
    pub fn boss_bar(&self) -> RaidBossBar {
        let active = !self.stopped;
        let (name, progress) = match self.status {
            RaidStatus::Victory => (RAID_BAR_VICTORY.to_string(), 0.0),
            RaidStatus::Loss => (RAID_BAR_DEFEAT.to_string(), 0.0),
            RaidStatus::Ongoing => {
                if self.spawned.is_empty() && self.has_more_waves() && self.pre_raid_ticks > 0 {
                    let done = WAVE_DELAY_TICKS.saturating_sub(self.pre_raid_ticks);
                    (
                        RAID_BAR_NAME.to_string(),
                        (done as f32 / WAVE_DELAY_TICKS as f32).clamp(0.0, 1.0),
                    )
                } else if self.spawned.len() <= 2 && !self.spawned.is_empty() {
                    (
                        format!("{RAID_BAR_NAME} - {} raiders remaining", self.spawned.len()),
                        self.progress(),
                    )
                } else {
                    (RAID_BAR_NAME.to_string(), self.progress())
                }
            }
        };
        RaidBossBar {
            name,
            progress,
            visible: active,
            color: RAID_BAR_COLOR,
            overlay: RAID_BAR_OVERLAY,
        }
    }

    /// Progression de la vague courante (`alive / wave_size`).
    pub fn progress(&self) -> f32 {
        if self.wave_size == 0 {
            0.0
        } else {
            (self.spawned.len() as f32 / self.wave_size as f32).clamp(0.0, 1.0)
        }
    }

    /// `Raid.getDefaultNumSpawns` : ligne `numGroups` pour la vague bonus,
    /// sinon numéro de vague.
    fn default_num_spawns(&self, raider_type: RaiderType, wave: u32, bonus_wave: bool) -> u32 {
        let index = if bonus_wave { self.num_groups } else { wave } as usize;
        raider_type
            .spawns_per_wave()
            .get(index)
            .copied()
            .unwrap_or(0)
    }

    /// `Raid.getPotentialBonusSpawns` (tableaux/probabilités exacts).
    fn get_potential_bonus_spawns(
        &mut self,
        raider_type: RaiderType,
        wave: u32,
        bonus_wave: bool,
    ) -> u32 {
        let difficulty = self.difficulty;
        let easy = difficulty == Difficulty::Easy;
        let normal = difficulty == Difficulty::Normal;

        let bound = match raider_type {
            RaiderType::Witch => {
                if easy || wave <= 2 || wave == 4 {
                    return 0;
                }
                1
            }
            RaiderType::Pillager | RaiderType::Vindicator => {
                if easy {
                    // `i = random.nextInt(2)` puis `nextInt(i + 1)` : deux tirages.
                    self.composition_rng.next_i32(2)
                } else if normal {
                    1
                } else {
                    2
                }
            }
            RaiderType::Ravager => {
                if !easy && bonus_wave {
                    1
                } else {
                    0
                }
            }
            RaiderType::Evoker => return 0,
        };

        if bound > 0 {
            self.composition_rng.next_i32(bound + 1) as u32
        } else {
            0
        }
    }

    /// `Raid.findRandomSpawnPos` : angle aléatoire, rayon `32 * i` où
    /// `i = 2` (tentative 0), `1` (tentative 1), `0` (tentative 2), `-1`
    /// (tentative 3), plus un jitter `nextInt(5)` sur X et Z. Chaque candidat
    /// est résolu par le monde (`WORLD_SURFACE`, chunks chargés,
    /// `isSpawnPositionOk`) ; en tentatives 0/1 la position ne doit pas être
    /// dans un village (`!isVillage(blockpos) || attempt >= 2`).
    fn find_random_spawn_pos_in(
        &mut self,
        attempt: u32,
        tries: u32,
        world: &dyn RaidWorld,
    ) -> Option<Pos> {
        let factor = if attempt == 0 {
            2.0
        } else {
            2.0 - attempt as f32
        };
        for _ in 0..tries {
            let angle = self.position_rng.next_f32() * (PI * 2.0);
            let dx = (angle.cos() * SPAWN_BASE_RADIUS * factor).floor() as i32
                + self.position_rng.next_i32(5);
            let dz = (angle.sin() * SPAWN_BASE_RADIUS * factor).floor() as i32
                + self.position_rng.next_i32(5);
            let x = self.center.x.saturating_add(dx);
            let z = self.center.z.saturating_add(dz);
            if let Some(y) = world.raid_spawn_y(x, z) {
                let pos = Pos::new(x, y, z);
                if attempt >= 2 || !world.is_village(pos) {
                    return Some(pos);
                }
            }
        }
        None
    }

    fn remove_illager<F>(&mut self, mut predicate: F) -> bool
    where
        F: FnMut(&RaidSpawn) -> bool,
    {
        if !self.started || self.stopped || self.status != RaidStatus::Ongoing {
            return false;
        }
        let Some(index) = self.spawned.iter().position(|spawn| predicate(spawn)) else {
            return false;
        };
        self.spawned.remove(index);

        if self.spawned.is_empty() && self.has_more_waves() {
            self.pre_raid_ticks = WAVE_DELAY_TICKS;
        }
        false
    }
}

/// Nombre total de vagues pour un niveau de Bad Omen en difficulté Normale.
///
/// `numGroups(NORMAL) = 5` plus une vague bonus si `niveau > 1`.
pub fn total_waves_for(bad_omen_level: u8) -> u32 {
    let level = bad_omen_level.min(MAX_BAD_OMEN_LEVEL);
    if level == 0 {
        0
    } else {
        Difficulty::Normal.get_num_groups() + u32::from(level > 1)
    }
}

/// Effet `Bad Omen` pur (niveau `1..=5`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BadOmen {
    /// Niveau de l'effet (1 = Bad Omen I).
    pub level: u8,
}

impl BadOmen {
    /// Crée un Bad Omen valide, ou `None` si `level` vaut 0.
    pub fn new(level: u8) -> Option<Self> {
        if (1..=MAX_BAD_OMEN_LEVEL).contains(&level) {
            Some(Self { level })
        } else {
            None
        }
    }

    /// Bad Omen d'un capitaine de raid (niveau I).
    pub fn from_captain() -> Self {
        Self { level: 1 }
    }

    /// Bad Omen obtenu en buvant une bouteille funeste (niveau borné).
    pub fn from_ominous_bottle(level: u8) -> Self {
        Self {
            level: level.clamp(1, MAX_BAD_OMEN_LEVEL),
        }
    }

    /// Bad Omen appliqué quand un joueur tue un capitaine (`Raider.die`) :
    /// l'amplificateur existant est **additionné** à 1, puis borné à `0..=4`
    /// (`Mth.clamp(i, 0, 4)`), d'où un niveau `amplifier + 1` dans `1..=5`.
    pub fn from_captain_kill(existing_amplifier: Option<i32>) -> Self {
        let mut amplifier = match existing_amplifier {
            Some(current) => 1i32.saturating_add(current),
            None => 0,
        };
        amplifier = amplifier.clamp(0, MAX_BAD_OMEN_AMPLIFIER);
        Self {
            level: (amplifier + 1) as u8,
        }
    }

    /// Amplificateur de l'effet (`MobEffectInstance.getAmplifier`) : niveau − 1.
    pub fn amplifier(self) -> i32 {
        i32::from(self.level) - 1
    }

    /// Empile un nouveau niveau avec l'existant (le plus fort gagne, plafonné).
    pub fn stack(self, incoming: u8) -> Self {
        Self {
            level: self.level.max(incoming).min(MAX_BAD_OMEN_LEVEL),
        }
    }

    /// Durée restante standard de l'effet (ticks).
    pub fn duration_ticks(self) -> u32 {
        BAD_OMEN_DURATION_TICKS
    }

    /// Entre dans un village : crée le raid correspondant, non démarré.
    pub fn trigger(self, center: Pos, seed: u64) -> Raid {
        Raid::from_bad_omen(center, self, seed)
    }

    /// Variante avec difficulté explicite.
    pub fn trigger_with_difficulty(
        self,
        center: Pos,
        difficulty: Difficulty,
        seed: u64,
    ) -> Raid {
        Raid::from_bad_omen_with_difficulty(center, self, difficulty, seed)
    }
}

/// Empile `incoming` dans `current` (0 = absent) et renvoie le niveau résultant.
pub fn apply_bad_omen(current: &mut u8, incoming: u8) -> u8 {
    *current = (*current).max(incoming).min(MAX_BAD_OMEN_LEVEL);
    *current
}

/// `Raid.absorbBadOmen` : ajoute `amplifier + 1` au niveau du raid, borné à
/// `0..=5`, puis renvoie le nouveau niveau.
pub fn absorb_bad_omen_level(current: u8, amplifier: i32) -> u8 {
    (current as i32 + amplifier + 1).clamp(0, MAX_BAD_OMEN_LEVEL as i32) as u8
}

/// Effet `Hero of the Village` pur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HeroOfTheVillage {
    /// Niveau de l'effet (1 = Héros I).
    pub level: u8,
    /// Ticks restants.
    pub remaining_ticks: u32,
}

impl HeroOfTheVillage {
    /// Crée l'effet (durée [`HERO_DURATION_TICKS`]) ou `None` si `level == 0`.
    pub fn new(level: u8) -> Option<Self> {
        if level == 0 {
            return None;
        }
        Some(Self {
            level: level.min(MAX_BAD_OMEN_LEVEL),
            remaining_ticks: HERO_DURATION_TICKS,
        })
    }

    /// Amplificateur Vanilla : `badOmenLevel - 1`.
    pub fn amplifier(self) -> i32 {
        i32::from(self.level) - 1
    }

    /// Avance l'effet. Renvoie `true` tant qu'il est encore actif.
    pub fn tick(&mut self, ticks: u32) -> bool {
        self.remaining_ticks = self.remaining_ticks.saturating_sub(ticks);
        self.remaining_ticks > 0
    }

    /// Vrai si l'effet est expiré.
    pub fn expired(self) -> bool {
        self.remaining_ticks == 0
    }

    /// Remise marchande associée (fraction, 0.0 si expiré).
    pub fn discount(self) -> f32 {
        if self.expired() {
            0.0
        } else {
            discount_for(self.level)
        }
    }

    /// Récompense correspondante.
    pub fn reward(self) -> HeroReward {
        HeroReward {
            level: self.level,
            duration_ticks: HERO_DURATION_TICKS,
            discount: self.discount(),
            gifts: HERO_GIFTS.to_vec(),
        }
    }
}

/// Récompense pure d'une victoire de raid.
#[derive(Debug, Clone, PartialEq)]
pub struct HeroReward {
    /// Niveau de Héros du village (= niveau de Bad Omen).
    pub level: u8,
    /// Durée de l'effet (ticks).
    pub duration_ticks: u32,
    /// Remise marchande (fraction de 0.30 à 0.55).
    pub discount: f32,
    /// Cadeaux documentaires que les villageois peuvent jeter.
    pub gifts: Vec<&'static str>,
}

impl HeroReward {
    /// Vrai si la remise est plafonnée.
    pub fn is_max_discount(&self) -> bool {
        self.discount >= 0.55
    }

    /// Amplificateur Vanilla (`badOmenLevel - 1`).
    pub fn amplifier(&self) -> i32 {
        i32::from(self.level) - 1
    }
}

/// Remise Héros pour un niveau : `0.30 + 0.0625 × (niveau - 1)`, plafonnée à
/// 0.55. Renvoie 0.0 pour un niveau 0.
pub fn discount_for(level: u8) -> f32 {
    if level == 0 {
        return 0.0;
    }
    let level = level.min(MAX_BAD_OMEN_LEVEL);
    (0.30 + 0.0625 * (level - 1) as f32).min(0.55)
}

/// Construit la récompense Héros pour un niveau de Bad Omen (0 ⇒ `None`).
pub fn hero_reward(bad_omen_level: u8) -> Option<HeroReward> {
    if bad_omen_level == 0 {
        return None;
    }
    let level = bad_omen_level.min(MAX_BAD_OMEN_LEVEL);
    Some(HeroReward {
        level,
        duration_ticks: HERO_DURATION_TICKS,
        discount: discount_for(level),
        gifts: HERO_GIFTS.to_vec(),
    })
}

/// Clé de chunk d'un centre de village (`x >> 4`, `z >> 4`).
pub const fn chunk_key(center: Pos) -> (i32, i32) {
    (center.x >> 4, center.z >> 4)
}

/// Gestionnaire de raids, indexé par chunk du centre de village.
///
/// Deux villages dans le même chunk partagent volontairement la même entrée
/// (cas rarissime) ; c'est la granularité utilisée par Vanilla pour retrouver
/// un raid à partir d'une position. Aucune sérialisation : l'application décide
/// quand persister ou non.
#[derive(Debug, Clone, Default)]
pub struct RaidManager {
    raids: HashMap<(i32, i32), Raid>,
}

impl RaidManager {
    /// Crée un gestionnaire vide.
    pub fn new() -> Self {
        Self::default()
    }

    /// Nombre de raids (actifs ou terminés) encore enregistrés.
    pub fn len(&self) -> usize {
        self.raids.len()
    }

    /// Vrai si aucun raid n'est enregistré.
    pub fn is_empty(&self) -> bool {
        self.raids.is_empty()
    }

    /// Nombre de raids encore en cours.
    pub fn active_count(&self) -> usize {
        self.raids
            .values()
            .filter(|raid| raid.status == RaidStatus::Ongoing && !raid.is_stopped())
            .count()
    }

    /// Itère sur tous les raids en cours.
    pub fn active(&self) -> impl Iterator<Item = &Raid> {
        self.raids
            .values()
            .filter(|raid| raid.status == RaidStatus::Ongoing && !raid.is_stopped())
    }

    /// Raid couvrant la position (même chunk que le centre), quel que soit son
    /// état.
    pub fn raid_at(&self, pos: Pos) -> Option<&Raid> {
        self.raids.get(&chunk_key(pos))
    }

    /// Variante mutable de [`RaidManager::raid_at`].
    pub fn raid_at_mut(&mut self, pos: Pos) -> Option<&mut Raid> {
        self.raids.get_mut(&chunk_key(pos))
    }

    /// `Raids.getNearbyRaid(pos, 9216)` : raid actif le plus proche à moins de
    /// 96 blocs (distance 3D au carré, `< VALID_RAID_RADIUS_SQR`), sinon `None`.
    /// `RaidManager::raid_at` reste la recherche exacte par chunk.
    pub fn nearby_raid(&self, pos: Pos) -> Option<&Raid> {
        let mut best: Option<&Raid> = None;
        let mut best_d2 = VALID_RAID_RADIUS_SQR as f64;
        for raid in self.raids.values() {
            if !raid.is_active() {
                continue;
            }
            let c = raid.center;
            let dx = (c.x - pos.x) as f64;
            let dy = (c.y - pos.y) as f64;
            let dz = (c.z - pos.z) as f64;
            let d2 = dx * dx + dy * dy + dz * dz;
            if d2 < best_d2 {
                best_d2 = d2;
                best = Some(raid);
            }
        }
        best
    }

    /// Variante mutable de [`RaidManager::nearby_raid`].
    pub fn nearby_raid_mut(&mut self, pos: Pos) -> Option<&mut Raid> {
        let key = self
            .raids
            .values()
            .filter(|raid| raid.is_active())
            .filter_map(|raid| {
                let c = raid.center;
                let dx = (c.x - pos.x) as f64;
                let dy = (c.y - pos.y) as f64;
                let dz = (c.z - pos.z) as f64;
                let d2 = dx * dx + dy * dy + dz * dz;
                (d2 < VALID_RAID_RADIUS_SQR as f64).then_some((chunk_key(c), d2))
            })
            .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(key, _)| key)?;
        self.raids.get_mut(&key)
    }

    /// Démarre un raid en difficulté **Normale** (compatibilité).
    pub fn start_raid(&mut self, center: Pos, bad_omen_level: u8, seed: u64) -> Option<RaidWave> {
        self.start_raid_with_difficulty(center, bad_omen_level, Difficulty::Normal, seed)
    }

    /// Arme un raid fidèle Vanilla : pré-raid de 300 ticks avant la vague 1
    /// (la vague est produite plus tard par [`RaidManager::tick_all`]).
    ///
    /// Renvoie le nombre total de vagues, ou `None` si le niveau est 0, si la
    /// difficulté est paisible ou si un raid est déjà actif dans le chunk.
    pub fn begin_raid_with_difficulty(
        &mut self,
        center: Pos,
        bad_omen_level: u8,
        difficulty: Difficulty,
        seed: u64,
    ) -> Option<u32> {
        let key = chunk_key(center);
        if self
            .raids
            .get(&key)
            .is_some_and(|raid| raid.status == RaidStatus::Ongoing && !raid.is_stopped())
        {
            return None;
        }
        let mut raid = Raid::new_with_difficulty(center, bad_omen_level, difficulty, seed);
        if !raid.begin() {
            return None;
        }
        let total = raid.total_waves();
        self.raids.insert(key, raid);
        Some(total)
    }

    /// Variante [`BadOmen`] de [`RaidManager::begin_raid_with_difficulty`].
    pub fn begin_from_bad_omen_with_difficulty(
        &mut self,
        center: Pos,
        omen: BadOmen,
        difficulty: Difficulty,
        seed: u64,
    ) -> Option<u32> {
        self.begin_raid_with_difficulty(center, omen.level, difficulty, seed)
    }

    /// Démarre un raid avec la difficulté du monde (vague 1 immédiate,
    /// commodité tests/administration ; le chemin de jeu est
    /// [`RaidManager::begin_raid_with_difficulty`]).
    ///
    /// Renvoie la vague 1, ou `None` si le niveau est 0, si la difficulté est
    /// paisible ou si un raid est déjà actif dans le chunk.
    pub fn start_raid_with_difficulty(
        &mut self,
        center: Pos,
        bad_omen_level: u8,
        difficulty: Difficulty,
        seed: u64,
    ) -> Option<RaidWave> {
        let world = PureRaidWorld {
            center_y: center.y,
        };
        self.start_raid_with_difficulty_in(center, bad_omen_level, difficulty, seed, &world)
    }

    /// [`RaidManager::start_raid_with_difficulty`] avec contexte monde : la
    /// vague 1 est placée sur une colonne valide (`Raid::start_in`).
    pub fn start_raid_with_difficulty_in(
        &mut self,
        center: Pos,
        bad_omen_level: u8,
        difficulty: Difficulty,
        seed: u64,
        world: &dyn RaidWorld,
    ) -> Option<RaidWave> {
        let key = chunk_key(center);
        if self
            .raids
            .get(&key)
            .is_some_and(|raid| raid.status == RaidStatus::Ongoing && !raid.is_stopped())
        {
            return None;
        }
        let mut raid = Raid::new_with_difficulty(center, bad_omen_level, difficulty, seed);
        let wave = raid.start_in(world)?;
        self.raids.insert(key, raid);
        Some(wave)
    }

    /// Démarre un raid depuis un [`BadOmen`] (difficulté Normale).
    pub fn start_from_bad_omen(
        &mut self,
        center: Pos,
        omen: BadOmen,
        seed: u64,
    ) -> Option<RaidWave> {
        self.start_raid(center, omen.level, seed)
    }

    /// Démarre un raid depuis un [`BadOmen`] avec la difficulté du monde.
    pub fn start_from_bad_omen_with_difficulty(
        &mut self,
        center: Pos,
        omen: BadOmen,
        difficulty: Difficulty,
        seed: u64,
    ) -> Option<RaidWave> {
        self.start_raid_with_difficulty(center, omen.level, difficulty, seed)
    }

    /// Avance tous les raids d'un tick et renvoie les vagues apparues.
    ///
    /// Le résultat est trié par centre pour être indépendant de l'ordre du
    /// `HashMap` (donc déterministe).
    pub fn tick_all(&mut self) -> Vec<(Pos, RaidWave)> {
        let mut waves = Vec::new();
        for raid in self.raids.values_mut() {
            if let Some(wave) = raid.tick() {
                waves.push((raid.center, wave));
            }
        }
        waves.sort_by_key(|(center, _)| (center.x, center.y, center.z));
        waves
    }

    /// [`RaidManager::tick_all`] avec contexte monde. Si
    /// `moveRaidCenterToNearbyVillageSection` déplace le centre vers un autre
    /// chunk, le raid est réindexé sous le chunk de son nouveau centre.
    pub fn tick_all_in(&mut self, world: &dyn RaidWorld) -> Vec<(Pos, RaidWave)> {
        let keys: Vec<(i32, i32)> = self.raids.keys().copied().collect();
        let mut waves = Vec::new();
        for key in keys {
            let Some(raid) = self.raids.get_mut(&key) else {
                continue;
            };
            let wave = raid.tick_in(world);
            let center = raid.center;
            let new_key = chunk_key(center);
            if new_key != key {
                if let Some(raid) = self.raids.remove(&key) {
                    self.raids.insert(new_key, raid);
                }
            }
            if let Some(wave) = wave {
                waves.push((center, wave));
            }
        }
        waves.sort_by_key(|(center, _)| (center.x, center.y, center.z));
        waves
    }

    /// `RaidManager::join_raider` sur le raid actif couvrant `center`
    /// (`PathfindToRaidGoal.recruitNearby`).
    pub fn join_raider_at(&mut self, center: Pos, kind: &str, pos: Pos) -> bool {
        self.raids
            .get_mut(&chunk_key(center))
            .is_some_and(|raid| raid.join_raider(kind, pos))
    }

    /// Relaie la mort d'un illager au raid du chunk. `true` si victoire.
    pub fn on_illager_killed_at(&mut self, pos: Pos) -> bool {
        self.raids
            .get_mut(&chunk_key(pos))
            .is_some_and(|raid| raid.on_illager_killed())
    }

    /// Relaie la mort d'un villageois au raid du chunk. `true` si défaite.
    pub fn on_villager_killed_at(&mut self, pos: Pos) -> bool {
        self.raids
            .get_mut(&chunk_key(pos))
            .is_some_and(|raid| raid.on_villager_killed())
    }

    /// `Raids.tick` + `GameRules.RULE_DISABLE_RAIDS` : arrête tous les raids.
    pub fn stop_all(&mut self) {
        for raid in self.raids.values_mut() {
            raid.stop();
        }
    }

    /// Applique la difficulté du monde aux raids restaurés (la sauvegarde ne
    /// persiste pas la difficulté, qui est une propriété du niveau).
    pub fn set_difficulty_all(&mut self, difficulty: Difficulty) {
        for raid in self.raids.values_mut() {
            raid.set_difficulty(difficulty);
        }
    }

    /// Retire les raids **arrêtés** et renvoie leur nombre.
    ///
    /// Un raid terminé (victoire/défaite) n'est pas retiré immédiatement :
    /// `Raids.tick`/`Raid.tick` le conservent 600 ticks (`CELEBRATION_TICKS`)
    /// pendant la célébration, puis `stop()` le marque arrêté.
    pub fn remove_finished(&mut self) -> usize {
        let before = self.raids.len();
        self.raids.retain(|_, raid| !raid.is_stopped());
        before - self.raids.len()
    }

    /// Accès direct à la table (lecture seule), pour l'intégration/sauvegarde.
    pub fn raids(&self) -> &HashMap<(i32, i32), Raid> {
        &self.raids
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn center() -> Pos {
        Pos::new(0, 64, 0)
    }

    fn started_raid(level: u8, seed: u64) -> Raid {
        let mut raid = Raid::new(center(), level, seed);
        raid.start().expect("un raid de niveau > 0 démarre");
        raid
    }

    fn started_with(level: u8, difficulty: Difficulty, seed: u64) -> Raid {
        let mut raid = Raid::new_with_difficulty(center(), level, difficulty, seed);
        raid.start().expect("un raid démarre");
        raid
    }

    fn kill_all_alive(raid: &mut Raid) -> bool {
        let mut ended = false;
        while !raid.spawned.is_empty() {
            ended |= raid.on_illager_killed();
        }
        ended
    }

    fn force_next_wave(raid: &mut Raid) -> RaidWave {
        for _ in 0..=WAVE_DELAY_TICKS {
            if let Some(wave) = raid.tick() {
                return wave;
            }
        }
        panic!("la vague suivante aurait dû apparaître");
    }

    /// Compte les raiders principaux (hors cavaliers de ravager).
    fn count(wave: &RaidWave, kind: &str) -> u32 {
        wave.spawns.iter().filter(|s| s.kind == kind).count() as u32
    }

    /// Tua la vague courante, avance les 40 ticks de post-raid et renvoie le
    /// statut final.
    fn clear_and_tick(raid: &mut Raid) -> RaidWave {
        kill_all_alive(raid);
        force_next_wave(raid)
    }

    /// Kille les vagues jusqu'à `target` (incluse) et renvoie la dernière.
    fn advance_to_wave(raid: &mut Raid, target: u32) -> RaidWave {
        let mut last = None;
        while raid.wave < target {
            kill_all_alive(raid);
            last = Some(force_next_wave(raid));
        }
        last.expect("la vague cible a été atteinte")
    }

    #[test]
    fn wave_count_follows_difficulty_and_bonus() {
        assert_eq!(Difficulty::Peaceful.get_num_groups(), 0);
        assert_eq!(Difficulty::Easy.get_num_groups(), 3);
        assert_eq!(Difficulty::Normal.get_num_groups(), 5);
        assert_eq!(Difficulty::Hard.get_num_groups(), 7);

        assert_eq!(started_with(1, Difficulty::Easy, 1).total_waves(), 3);
        assert_eq!(started_with(1, Difficulty::Normal, 1).total_waves(), 5);
        assert_eq!(started_with(1, Difficulty::Hard, 1).total_waves(), 7);
        // `BadOmenLevel > 1` ajoute une vague bonus.
        assert_eq!(started_with(2, Difficulty::Easy, 1).total_waves(), 4);
        assert_eq!(started_with(5, Difficulty::Normal, 1).total_waves(), 6);
        assert_eq!(started_with(5, Difficulty::Hard, 1).total_waves(), 8);

        let peaceful = Raid::new_with_difficulty(center(), 3, Difficulty::Peaceful, 1);
        assert_eq!(peaceful.total_waves(), 0);
        let mut peaceful = peaceful;
        assert!(peaceful.start().is_none(), "aucun raid en paisible");
    }

    #[test]
    fn easy_composition_matches_java_probabilities() {
        // Vague 1 EASY : VINDICATOR 0..=1, PILLAGER 0..=1, rien d'autre.
        let mut raid = started_with(1, Difficulty::Easy, 0xE1);
        let wave1 = raid.spawned_wave();
        assert_eq!(raid.wave, 1);
        // Base PILLAGER 4 (index 1) + bonus EASY 0..=1.
        assert!((4..=5).contains(&count(&wave1, PILLAGER)));
        assert!(count(&wave1, VINDICATOR) <= 1);
        for kind in [EVOKER, WITCH, RAVAGER] {
            assert_eq!(count(&wave1, kind), 0);
        }

        // Vague 2 : base VINDICATOR 2 / PILLAGER 3 + bonus EASY 0..=1.
        kill_all_alive(&mut raid);
        let wave2 = force_next_wave(&mut raid);
        assert!((2..=3).contains(&count(&wave2, VINDICATOR)));
        assert!((3..=4).contains(&count(&wave2, PILLAGER)));

        // Vague 3 : base PILLAGER 3 / RAVAGER 1 (pas de witch en EASY).
        kill_all_alive(&mut raid);
        let wave3 = force_next_wave(&mut raid);
        assert!((3..=4).contains(&count(&wave3, PILLAGER)));
        assert_eq!(count(&wave3, RAVAGER), 1);
        assert_eq!(count(&wave3, WITCH), 0);
        assert!(wave3.is_last());
    }

    #[test]
    fn normal_composition_has_fixed_bonus_raiders() {
        let mut raid = started_with(1, Difficulty::Normal, 0x1234);
        let wave1 = raid.spawned_wave();
        // NORMAL vague 1 : PILLAGER 4 + bonus 1, VINDICATOR 0 + bonus 1.
        assert_eq!(count(&wave1, PILLAGER), 5);
        assert_eq!(count(&wave1, VINDICATOR), 1);
        assert_eq!(count(&wave1, EVOKER), 0);
        assert_eq!(count(&wave1, WITCH), 0);
        assert_eq!(count(&wave1, RAVAGER), 0);

        // Vague 5 (index 5) : VINDICATOR 4, EVOKER 1, PILLAGER 4, RAVAGER 1,
        // plus bonus NORMAL (0..=1 vindicator/pillager, witch 0..=1).
        for expected in 2..=4 {
            let wave = clear_and_tick(&mut raid);
            assert_eq!(wave.wave, expected);
        }
        kill_all_alive(&mut raid);
        let wave5 = force_next_wave(&mut raid);
        assert_eq!(wave5.wave, 5);
        assert!((4..=5).contains(&count(&wave5, VINDICATOR)));
        assert_eq!(count(&wave5, EVOKER), 1);
        assert!((4..=5).contains(&count(&wave5, PILLAGER)));
        assert_eq!(count(&wave5, RAVAGER), 1);
        assert!(count(&wave5, WITCH) <= 1);

        kill_all_alive(&mut raid);
        for _ in 0..POST_RAID_TICKS {
            raid.tick();
        }
        assert_eq!(raid.status, RaidStatus::Victory);
    }

    #[test]
    fn hard_composition_matches_java_table() {
        let mut raid = started_with(1, Difficulty::Hard, 0x2A4D);
        let wave1 = raid.spawned_wave();
        // HARD vague 1 : base PILLAGER 4 + bonus 0..=2, VINDICATOR 0..=2.
        assert!((4..=6).contains(&count(&wave1, PILLAGER)));
        assert!(count(&wave1, VINDICATOR) <= 2);
        for kind in [EVOKER, WITCH, RAVAGER] {
            assert_eq!(count(&wave1, kind), 0);
        }

        // Vague 7 (index 7) : VINDICATOR 5, EVOKER 2, PILLAGER 2, WITCH 1,
        // RAVAGER 2, + bonus HARD 0..=2 / witch 0..=1.
        for expected in 2..=6 {
            let wave = clear_and_tick(&mut raid);
            assert_eq!(wave.wave, expected);
        }
        kill_all_alive(&mut raid);
        let wave7 = force_next_wave(&mut raid);
        assert_eq!(wave7.wave, 7);
        assert!((5..=7).contains(&count(&wave7, VINDICATOR)));
        assert_eq!(count(&wave7, EVOKER), 2);
        assert!((2..=4).contains(&count(&wave7, PILLAGER)));
        // Base WITCH 1 + bonus HARD 0..=1 (vague 7 hors 2/4).
        assert!((1..=2).contains(&count(&wave7, WITCH)));
        assert_eq!(count(&wave7, RAVAGER), 2);
        // Cavaliers : vague >= 7 → evoker puis vindicator par ravager.
        assert_eq!(wave7.passengers.len(), 2);
        assert_eq!(wave7.passengers[0].kind, EVOKER);
        assert_eq!(wave7.passengers[1].kind, VINDICATOR);

        kill_all_alive(&mut raid);
        for _ in 0..POST_RAID_TICKS {
            raid.tick();
        }
        assert_eq!(raid.status, RaidStatus::Victory);
    }

    #[test]
    fn bonus_wave_reuses_last_group_row_and_bonus_raiders() {
        // NORMAL + Bad Omen V : vague 6 = ligne `numGroups` (index 5) +
        // bonus NORMAL (pillager/vindicator 0..=1, witch 0..=1, ravager 0..=1).
        let mut raid = started_with(5, Difficulty::Normal, 0xB0);
        assert_eq!(raid.total_waves(), 6);
        let bonus = advance_to_wave(&mut raid, 6);
        assert_eq!(bonus.wave, 6);
        assert!(bonus.bonus_wave);
        assert!((4..=5).contains(&count(&bonus, VINDICATOR)));
        assert_eq!(count(&bonus, EVOKER), 1);
        assert!((4..=5).contains(&count(&bonus, PILLAGER)));
        assert!(count(&bonus, WITCH) <= 1);
        assert!((1..=2).contains(&count(&bonus, RAVAGER)));
        assert!(bonus.passengers.is_empty(), "vague 6 NORMAL : aucun cavalier");

        // HARD + Bad Omen V : vague 8 = ligne `numGroups` (index 7) + bonus
        // HARD, ravager bonus et cavaliers evoker/vindicator.
        let mut raid = started_with(5, Difficulty::Hard, 0xB0);
        assert_eq!(raid.total_waves(), 8);
        let bonus = advance_to_wave(&mut raid, 8);
        assert_eq!(bonus.wave, 8);
        assert!(bonus.bonus_wave);
        assert!((5..=7).contains(&count(&bonus, VINDICATOR)));
        assert_eq!(count(&bonus, EVOKER), 2);
        assert!((2..=4).contains(&count(&bonus, PILLAGER)));
        assert!((1..=2).contains(&count(&bonus, WITCH)));
        assert!((2..=3).contains(&count(&bonus, RAVAGER)));
        assert_eq!(bonus.passengers.len() as u32, count(&bonus, RAVAGER));
    }

    #[test]
    fn ravager_riders_follow_wave_number() {
        // Vague 5 NORMAL : un pillager par ravager (base 1 ravager vague 5).
        let mut raid = started_with(1, Difficulty::Normal, 7);
        let mut wave5 = None;
        for _ in 1..5 {
            wave5 = Some(clear_and_tick(&mut raid));
        }
        let wave5 = wave5.expect("vague 5 atteinte");
        let ravagers = count(&wave5, RAVAGER);
        assert_eq!(wave5.passengers.len() as u32, ravagers);
        assert!(wave5.passengers.iter().all(|p| p.kind == PILLAGER));

        // HARD vague 7 : evoker puis vindicator, pour chaque ravager.
        let mut raid = started_with(1, Difficulty::Hard, 7);
        let wave7 = loop {
            let wave = clear_and_tick(&mut raid);
            if wave.wave == 7 {
                break wave;
            }
        };
        let ravagers = count(&wave7, RAVAGER);
        assert_eq!(wave7.passengers.len() as u32, ravagers);
        if ravagers > 0 {
            assert_eq!(wave7.passengers[0].kind, EVOKER);
        }
        if ravagers > 1 {
            assert_eq!(wave7.passengers[1].kind, VINDICATOR);
        }
    }

    #[test]
    fn wave_composition_is_deterministic_for_a_seed() {
        let a = started_with(5, Difficulty::Hard, 0xDEAD_BEEF);
        let b = started_with(5, Difficulty::Hard, 0xDEAD_BEEF);
        assert_eq!(a.spawned, b.spawned);
        assert_eq!(a.boss_bar(), b.boss_bar());

        let c = started_with(5, Difficulty::Hard, 0xDEAD_BEF0);
        assert_ne!(a.spawned, c.spawned, "une autre graine change les tirages");
    }

    #[test]
    fn spawn_positions_match_find_random_spawn_pos() {
        let raid = started_with(5, Difficulty::Easy, 0xABCD);
        // `spawnGroup` place tous les raiders du groupe sur le même bloc.
        let first = raid.spawned[0].pos;
        assert!(raid.spawned.iter().all(|spawn| spawn.pos == first));
        // Tentative 0 : rayon 64, jitter nextInt(5), donc |dx|,|dz| <= 68.
        let dx = (first.x - center().x).abs();
        let dz = (first.z - center().z).abs();
        assert!(dx <= 68, "dx = {dx}");
        assert!(dz <= 68, "dz = {dz}");
        assert_eq!(first.y, center().y);
    }

    #[test]
    fn victory_after_all_waves_and_hero_reward() {
        let mut raid = started_with(2, Difficulty::Easy, 42);
        assert_eq!(raid.total_waves(), 4);
        assert!(raid.add_hero(7));
        assert!(!raid.add_hero(7), "héros idempotent");

        for expected in 2..=3 {
            let wave = clear_and_tick(&mut raid);
            assert_eq!(wave.wave, expected);
        }
        kill_all_alive(&mut raid);
        let wave4 = force_next_wave(&mut raid);
        assert_eq!(wave4.wave, 4);
        kill_all_alive(&mut raid);
        assert!(raid.spawned.is_empty());
        assert_eq!(raid.status, RaidStatus::Ongoing, "victoire différée de 40 ticks");
        for _ in 0..POST_RAID_TICKS {
            raid.tick();
        }
        assert_eq!(raid.status, RaidStatus::Victory);
        assert_eq!(raid.boss_bar().name, RAID_BAR_VICTORY);
        let rewards = raid.hero_rewards();
        assert_eq!(rewards.len(), 1);
        assert_eq!(rewards[0].0, 7);
        assert_eq!(rewards[0].1.level, 2);
        assert_eq!(rewards[0].1.amplifier(), 1);
        assert_eq!(rewards[0].1.duration_ticks, HERO_DURATION_TICKS);
    }

    #[test]
    fn villager_death_is_loss_and_blocks_spawning() {
        let mut raid = started_with(3, Difficulty::Normal, 44);
        assert!(raid.on_villager_killed());
        assert_eq!(raid.status, RaidStatus::Loss);
        assert_eq!(raid.boss_bar().name, RAID_BAR_DEFEAT);
        assert!(!raid.on_villager_killed(), "défaite déjà enregistrée");
        assert!(raid.tick().is_none());
        assert!(raid.spawn_wave().is_none());
        assert!(!raid.on_illager_killed());
        assert!(!raid.finish(RaidStatus::Victory));
    }

    #[test]
    fn celebration_stops_the_raid() {
        let mut raid = started_with(1, Difficulty::Easy, 55);
        assert!(raid.finish(RaidStatus::Victory));
        assert!(raid.is_active());
        for _ in 0..CELEBRATION_TICKS {
            raid.tick();
        }
        assert!(raid.is_stopped());
        assert!(!raid.is_active());
        assert!(!raid.boss_bar().visible);
    }

    #[test]
    fn timeout_and_peaceful_stop_the_raid() {
        let mut raid = started_with(1, Difficulty::Easy, 66);
        for _ in 0..RAID_TIMEOUT_TICKS {
            raid.tick();
        }
        assert!(raid.is_stopped());

        let mut raid = started_with(1, Difficulty::Easy, 67);
        raid.set_difficulty(Difficulty::Peaceful);
        raid.tick();
        assert!(raid.is_stopped());
    }

    #[test]
    fn boss_bar_reflects_wave_lifecycle() {
        let mut raid = started_with(2, Difficulty::Normal, 77);
        let bar = raid.boss_bar();
        assert_eq!(bar.color, "red");
        assert_eq!(bar.overlay, "notched_10");
        assert!(bar.visible);
        assert_eq!(bar.progress, 1.0);

        // Un raider tué fait baisser la barre.
        raid.on_illager_killed();
        assert!(raid.boss_bar().progress < 1.0);

        // Vague vidée : la barre se remplit pendant les 300 ticks d'attente.
        kill_all_alive(&mut raid);
        let waiting = raid.boss_bar().progress;
        for _ in 0..150 {
            raid.tick();
        }
        assert!(raid.boss_bar().progress > waiting);
    }

    #[test]
    fn bad_omen_stacking_trigger_and_absorption() {
        assert_eq!(BadOmen::new(0), None);
        assert_eq!(BadOmen::new(6), None);
        assert_eq!(BadOmen::from_ominous_bottle(9).level, 5);
        assert_eq!(BadOmen::from_captain().level, 1);
        assert_eq!(BadOmen::new(1).unwrap().stack(4).level, 4);
        assert_eq!(BadOmen::new(4).unwrap().stack(2).level, 4);

        // `Raid.absorbBadOmen` : niveau += amplifier + 1, borné à 5.
        assert_eq!(absorb_bad_omen_level(0, 0), 1);
        assert_eq!(absorb_bad_omen_level(1, 1), 3);
        assert_eq!(absorb_bad_omen_level(4, 3), 5);
        assert_eq!(absorb_bad_omen_level(0, 9), 5);

        let raid = BadOmen::new(3)
            .unwrap()
            .trigger_with_difficulty(center(), Difficulty::Hard, 88);
        assert_eq!(raid.bad_omen_level, 3);
        assert_eq!(raid.total_waves(), 8);
        assert!(!raid.started());
        assert_eq!(raid.status, RaidStatus::Ongoing);
    }

    #[test]
    fn hero_reward_and_effect_lifetime() {
        assert!(hero_reward(0).is_none());
        let low = hero_reward(1).unwrap();
        assert_eq!(low.duration_ticks, HERO_DURATION_TICKS);
        assert!((low.discount - 0.30).abs() < f32::EPSILON);
        assert!(!low.is_max_discount());
        assert_eq!(low.amplifier(), 0);

        let high = hero_reward(5).unwrap();
        assert!(high.discount > low.discount);
        assert!(high.discount <= 0.55);
        assert!(high.is_max_discount());
        assert_eq!(high.amplifier(), 4);
        assert_eq!(hero_reward(9).unwrap().level, 5);

        let mut effect = HeroOfTheVillage::new(2).unwrap();
        assert_eq!(effect.amplifier(), 1);
        assert!(!effect.expired());
        assert!(effect.tick(HERO_DURATION_TICKS - 1));
        assert_eq!(effect.remaining_ticks, 1);
        assert!(!effect.tick(1));
        assert!(effect.expired());
        assert_eq!(effect.discount(), 0.0);
        assert!(HeroOfTheVillage::new(0).is_none());
    }

    #[test]
    fn manager_keys_by_chunk_and_tracks_lifecycle() {
        let mut manager = RaidManager::new();
        assert!(manager.is_empty());
        assert!(manager.start_raid(center(), 0, 1).is_none());

        let origin = Pos::new(0, 64, 0);
        let first = manager
            .start_raid_with_difficulty(origin, 2, Difficulty::Normal, 5)
            .expect("raid lancé");
        assert_eq!(first.wave, 1);
        assert_eq!(first.total_waves, 6);
        assert_eq!(manager.len(), 1);
        assert_eq!(manager.active_count(), 1);

        // Même chunk : refusé tant que le raid est en cours.
        assert!(manager
            .start_raid_with_difficulty(Pos::new(8, 70, 8), 1, Difficulty::Hard, 6)
            .is_none());

        let raid = manager.raid_at(Pos::new(3, 80, 15)).unwrap();
        assert_eq!(raid.center, origin);
        assert!(manager.raid_at(Pos::new(16, 64, 0)).is_none());

        while !manager.raid_at(origin).unwrap().spawned.is_empty() {
            manager.on_illager_killed_at(origin);
        }
        assert!(manager.tick_all().is_empty(), "délai pas écoulé");
        for _ in 0..WAVE_DELAY_TICKS {
            let waves = manager.tick_all();
            if !waves.is_empty() {
                assert_eq!(waves[0].0, origin);
                assert_eq!(waves[0].1.wave, 2);
                break;
            }
        }
        assert!(manager.raid_at(origin).unwrap().wave >= 2);

        assert!(manager.on_villager_killed_at(origin));
        assert_eq!(
            manager.raid_at(origin).unwrap().status,
            RaidStatus::Loss
        );
        assert_eq!(manager.active_count(), 0);
        // Le raid en défaite reste 600 ticks (célébration Vanilla) avant stop.
        assert_eq!(manager.remove_finished(), 0);
        assert!(!manager.is_empty());
        for _ in 0..(CELEBRATION_TICKS - 1) {
            manager.tick_all();
        }
        assert!(!manager.raid_at(origin).unwrap().is_stopped());
        assert_eq!(manager.remove_finished(), 0);
        manager.tick_all();
        assert!(manager.raid_at(origin).unwrap().is_stopped());
        assert_eq!(manager.remove_finished(), 1);
        assert!(manager.is_empty());
        assert!(!manager.on_villager_killed_at(origin));
        assert!(!manager.on_illager_killed_at(origin));
    }

    #[test]
    fn manager_tick_all_is_sorted_and_deterministic() {
        let mut manager = RaidManager::new();
        let a = Pos::new(100, 64, 100);
        let b = Pos::new(-100, 64, -100);
        manager.start_raid_with_difficulty(a, 1, Difficulty::Easy, 10);
        manager.start_raid_with_difficulty(b, 1, Difficulty::Easy, 20);
        assert_eq!(manager.active_count(), 2);

        let centers: Vec<Pos> = manager.active().map(|raid| raid.center).collect();
        for center in &centers {
            while !manager.raid_at(*center).unwrap().spawned.is_empty() {
                manager.on_illager_killed_at(*center);
            }
        }

        let mut waves = Vec::new();
        for _ in 0..=WAVE_DELAY_TICKS {
            waves = manager.tick_all();
            if !waves.is_empty() {
                break;
            }
        }
        assert!(!waves.is_empty(), "les deux vagues suivantes apparaissent");
        assert!(waves.windows(2).all(|pair| {
            let (a, _) = &pair[0];
            let (b, _) = &pair[1];
            (a.x, a.y, a.z) <= (b.x, b.y, b.z)
        }));
        assert!(waves.iter().all(|(_, wave)| wave.wave == 2));
    }

    #[test]
    fn manager_stop_all_and_difficulty_restore() {
        let mut manager = RaidManager::new();
        let center = Pos::new(0, 64, 0);
        manager.start_raid_with_difficulty(center, 1, Difficulty::Easy, 5);
        manager.set_difficulty_all(Difficulty::Hard);
        assert_eq!(manager.raid_at(center).unwrap().difficulty(), Difficulty::Hard);
        assert_eq!(manager.raid_at(center).unwrap().num_groups(), 7);
        manager.stop_all();
        assert_eq!(manager.active_count(), 0);
        assert_eq!(manager.remove_finished(), 1);
    }

    #[test]
    fn ominous_banner_patterns_and_hide_flags_match_vanilla() {
        let meta = ominous_banner_meta();
        assert_eq!(meta.patterns.len(), OMINOUS_BANNER_PATTERN_COUNT);
        assert_eq!(meta.patterns.len(), 8, "Raid.getLeaderBannerInstance");
        assert_eq!(
            meta.patterns
                .iter()
                .map(|p| (p.pattern.as_str(), p.color))
                .collect::<Vec<_>>(),
            vec![
                ("mr", 9),
                ("bs", 8),
                ("cs", 7),
                ("bo", 8),
                ("ms", 15),
                ("hh", 8),
                ("mc", 8),
                ("bo", 15),
            ]
        );
        assert_eq!(meta.hide_flags, 32);
        assert!(is_ominous_banner_meta(&meta));
        assert!(!is_ominous_banner_meta(&ItemMeta::default()));
        assert_eq!(OMINOUS_BANNER_ITEM, "minecraft:white_banner");
    }

    #[test]
    fn bad_omen_from_captain_kill_stacks_and_clamps() {
        assert_eq!(BadOmen::from_captain_kill(None).level, 1);
        assert_eq!(BadOmen::from_captain_kill(None).amplifier(), 0);
        assert_eq!(BadOmen::from_captain_kill(Some(0)).level, 2);
        assert_eq!(BadOmen::from_captain_kill(Some(1)).level, 3);
        assert_eq!(BadOmen::from_captain_kill(Some(2)).level, 4);
        assert_eq!(BadOmen::from_captain_kill(Some(3)).level, 5);
        assert_eq!(BadOmen::from_captain_kill(Some(4)).level, 5);
        assert_eq!(BadOmen::from_captain_kill(Some(99)).level, 5);
        assert_eq!(
            BadOmen::from_captain_kill(None).duration_ticks(),
            BAD_OMEN_DURATION_TICKS
        );
    }

    #[test]
    fn each_wave_has_exactly_one_captain_in_raider_type_order() {
        for difficulty in [Difficulty::Easy, Difficulty::Normal, Difficulty::Hard] {
            let mut raid = started_with(3, difficulty, 0xBEEF);
            let mut wave_no = 1u32;
            loop {
                let current = raid.spawned_wave();
                let captains: Vec<&RaidSpawn> =
                    current.spawns.iter().filter(|spawn| spawn.captain).collect();
                assert_eq!(captains.len(), 1, "un chef par groupe (vague {wave_no})");
                let captain = captains[0];
                let expected = RaiderType::VALUES
                    .into_iter()
                    .find(|kind| current.spawns.iter().any(|s| s.kind == kind.kind()))
                    .expect("toute vague contient au moins un raider");
                assert_eq!(captain.kind, expected.kind());
                if wave_no >= raid.total_waves() {
                    break;
                }
                wave_no += 1;
                kill_all_alive(&mut raid);
                force_next_wave(&mut raid);
            }
        }
    }

    #[test]
    fn exact_composition_for_a_fixed_seed() {
        // Graine de référence 0x5EED : les tirages `nextInt` donnent ces
        // compositions exactes, conformes à `RaiderType` et `getPotentialBonusSpawns`.
        let expected = [
            // (difficulté, vague 1, vague 2, vague 3) en
            // (VINDICATOR, EVOKER, PILLAGER, WITCH, RAVAGER).
            (Difficulty::Easy, [0, 0, 4, 0, 0], [2, 0, 4, 0, 0], [0, 0, 3, 0, 1]),
            (Difficulty::Normal, [0, 0, 5, 0, 0], [2, 0, 3, 0, 0], [1, 0, 4, 0, 1]),
            (Difficulty::Hard, [0, 0, 4, 0, 0], [3, 0, 3, 0, 0], [0, 0, 5, 0, 1]),
        ];
        for (difficulty, w1, w2, w3) in expected {
            let mut raid = started_with(1, difficulty, 0x5EED);
            for (wave_no, want) in [(1, w1), (2, w2), (3, w3)] {
                let wave = raid.spawned_wave();
                let got = [
                    count(&wave, VINDICATOR),
                    count(&wave, EVOKER),
                    count(&wave, PILLAGER),
                    count(&wave, WITCH),
                    count(&wave, RAVAGER),
                ];
                assert_eq!(got, want, "{difficulty:?} vague {wave_no}");
                if wave_no < 3 {
                    kill_all_alive(&mut raid);
                    force_next_wave(&mut raid);
                }
            }
        }
    }

    #[test]
    fn pre_raid_delay_300_ticks_and_boss_bar() {
        let mut raid = Raid::new(center(), 1, 0x5EED);
        assert!(!raid.started());
        assert!(raid.begin());
        assert!(raid.started(), "raid armé");
        assert_eq!(raid.pre_raid_ticks(), PRE_RAID_TICKS);
        assert!(raid.spawned.is_empty());
        assert_eq!(raid.boss_bar().name, RAID_BAR_NAME);
        assert_eq!(raid.boss_bar().progress, 0.0);
        assert_eq!(raid.next_wave_ticks(), Some(PRE_RAID_TICKS));
        assert!(!raid.is_between_waves(), "pas de première vague encore");
        // Les 299 premiers ticks ne font apparaître personne ; la barre se
        // remplit progressivement (300 - cooldown) / 300.
        for i in 1..PRE_RAID_TICKS {
            assert!(raid.tick().is_none(), "tick {i}");
            assert!(raid.spawned.is_empty());
            let expected = i as f32 / PRE_RAID_TICKS as f32;
            assert!(
                (raid.boss_bar().progress - expected).abs() < 1e-5,
                "progression tick {i}: {}",
                raid.boss_bar().progress
            );
        }
        let wave = raid.tick().expect("vague 1 au 300e tick");
        assert_eq!(wave.wave, 1);
        assert_eq!(raid.wave, 1);
        assert_eq!(raid.pre_raid_ticks(), 0);
        assert!(raid.has_first_wave_spawned());
        assert_eq!(raid.ticks, PRE_RAID_TICKS);
        assert_eq!(raid.next_wave_ticks(), None);
        assert!(!raid.spawned.is_empty());
    }

    #[test]
    fn manager_begin_delays_first_wave_until_tick_300() {
        let mut manager = RaidManager::new();
        let center = center();
        assert_eq!(
            manager.begin_raid_with_difficulty(center, 2, Difficulty::Normal, 11),
            Some(6),
            "5 groupes + vague bonus"
        );
        assert_eq!(manager.active_count(), 1);
        assert!(manager
            .begin_raid_with_difficulty(center, 1, Difficulty::Normal, 12)
            .is_none(),
            "même chunk refusé");
        for _ in 0..PRE_RAID_TICKS - 1 {
            assert!(manager.tick_all().is_empty());
        }
        let waves = manager.tick_all();
        assert_eq!(waves.len(), 1);
        assert_eq!(waves[0].0, center);
        assert_eq!(waves[0].1.wave, 1);
        assert_eq!(waves[0].1.total_waves, 6);
    }

    #[test]
    fn extreme_values_do_not_panic() {
        let mut raid = Raid::new(
            Pos::new(i32::MAX, i32::MIN, i32::MAX),
            255,
            u64::MAX,
        );
        assert_eq!(raid.bad_omen_level, MAX_BAD_OMEN_LEVEL);
        let wave = raid.start().unwrap();
        assert!(!wave.spawns.is_empty());
        assert_eq!(raid.wave, 1);
        for _ in 0..10_000 {
            raid.tick();
        }
        assert_eq!(raid.status, RaidStatus::Ongoing);
        raid.on_villager_killed();
        assert_eq!(raid.status, RaidStatus::Loss);
        assert!(raid.start().is_some(), "start réinitialise un raid terminé");
        assert_eq!(raid.status, RaidStatus::Ongoing);
        assert_eq!(raid.wave, 1);
    }

    #[test]
    fn enchant_odds_suit_le_niveau_de_bad_omen() {
        // `Raid.getEnchantOdds` : 0 pour 0/1, 0.1 pour 2, 0.25 pour 3,
        // 0.5 pour 4, 0.75 pour 5.
        assert_eq!(Raid::enchant_odds_for_level(0), 0.0);
        assert_eq!(Raid::enchant_odds_for_level(1), 0.0);
        assert_eq!(Raid::enchant_odds_for_level(2), 0.1);
        assert_eq!(Raid::enchant_odds_for_level(3), 0.25);
        assert_eq!(Raid::enchant_odds_for_level(4), 0.5);
        assert_eq!(Raid::enchant_odds_for_level(5), 0.75);
        for level in 1..=5u8 {
            let raid = Raid::new(Pos::new(0, 64, 0), level, 7);
            assert_eq!(raid.enchant_odds(), Raid::enchant_odds_for_level(level));
        }
    }

    /// Monde factice pour `RaidWorld` : hauteur fixe ou nulle par colonne,
    /// village à un centre donné, déplacement optionnel vers un autre centre.
    struct FakeRaiderWorld {
        y: Option<i32>,
        village: Option<Pos>,
        moved_center: Option<Pos>,
        spawn_calls: std::cell::Cell<usize>,
        fail_first: usize,
    }

    impl RaidWorld for FakeRaiderWorld {
        fn raid_spawn_y(&self, _x: i32, _z: i32) -> Option<i32> {
            let call = self.spawn_calls.get() + 1;
            self.spawn_calls.set(call);
            if call <= self.fail_first {
                None
            } else {
                self.y
            }
        }
        fn is_village(&self, pos: Pos) -> bool {
            self.village == Some(pos)
        }
        fn nearby_village_section_center(&self, _center: Pos) -> Option<Pos> {
            self.moved_center
        }
    }

    #[test]
    fn spawn_wave_in_utilise_la_hauteur_du_monde_et_echoue_proprement() {
        let center = Pos::new(0, 64, 0);
        // Hauteur fournie par le monde : les raiders sont placés à y=73.
        let world = FakeRaiderWorld {
            y: Some(73),
            village: None,
            moved_center: None,
            spawn_calls: std::cell::Cell::new(0),
            fail_first: 0,
        };
        let mut raid = Raid::new(center, 1, 42);
        let wave = raid.start_in(&world).expect("vague 1");
        assert!(!wave.spawns.is_empty());
        assert!(wave.spawns.iter().all(|s| s.pos.y == 73));
        assert!(wave.passengers.iter().all(|s| s.pos.y == 73));

        // Aucune colonne valide après 4 × 20 essais : le raid s'arrête.
        let blocking = FakeRaiderWorld {
            y: Some(73),
            village: None,
            moved_center: None,
            spawn_calls: std::cell::Cell::new(0),
            fail_first: 10_000,
        };
        let mut raid = Raid::new(center, 1, 42);
        assert!(raid.start_in(&blocking).is_none());
        assert!(raid.is_stopped());

        // Échecs initiaux : le tirage de repli avance dans le RNG position.
        let retry = FakeRaiderWorld {
            y: Some(80),
            village: None,
            moved_center: None,
            spawn_calls: std::cell::Cell::new(0),
            fail_first: 3,
        };
        let mut raid = Raid::new(center, 1, 42);
        let wave = raid.start_in(&retry).expect("vague après rejets");
        assert!(wave.spawns.iter().all(|s| s.pos.y == 80));
        assert_eq!(retry.spawn_calls.get(), 4);
    }

    #[test]
    fn tick_in_deplace_vers_village_et_perd_hors_village() {
        let center = Pos::new(0, 64, 0);
        let moved = Pos::new(24, 72, 24);
        // Centre hors village : déplacé vers la section de village proche.
        let world = FakeRaiderWorld {
            y: Some(72),
            village: Some(moved),
            moved_center: Some(moved),
            spawn_calls: std::cell::Cell::new(0),
            fail_first: 0,
        };
        let mut raid = Raid::new(center, 1, 7);
        assert!(raid.begin());
        raid.tick_in(&world);
        assert_eq!(raid.center, moved);
        assert_eq!(raid.status, RaidStatus::Ongoing);

        // Plus aucun village : avant toute vague le raid s'arrête.
        let empty = FakeRaiderWorld {
            y: Some(64),
            village: None,
            moved_center: None,
            spawn_calls: std::cell::Cell::new(0),
            fail_first: 0,
        };
        let mut raid = Raid::new(center, 1, 7);
        assert!(raid.start_in(&FakeRaiderWorld {
            y: Some(64),
            village: Some(center),
            moved_center: None,
            spawn_calls: std::cell::Cell::new(0),
            fail_first: 0,
        }).is_some());
        assert!(raid.is_stopped() == false);
        raid.tick_in(&empty);
        assert_eq!(raid.status, RaidStatus::Loss, "groupes déjà apparus → défaite");

        let mut fresh = Raid::new(center, 1, 7);
        assert!(fresh.begin());
        fresh.tick_in(&empty);
        assert!(fresh.is_stopped());
        assert_eq!(fresh.status, RaidStatus::Ongoing);
    }

    /// `PathfindToRaidGoal.recruitNearby` → `Raid.joinRaid(group, raider,
    /// null, true)` : un raider vivant rejoint le raid actif (compté dans
    /// `spawned`), mais jamais un raid absent.
    #[test]
    fn join_raider_ajoute_un_raider_au_raid_actif() {
        let mut manager = RaidManager::new();
        let center = Pos::new(0, 64, 0);
        assert!(
            manager
                .begin_raid_with_difficulty(center, 1, Difficulty::Normal, 5)
                .is_some()
        );
        assert!(manager.join_raider_at(
            center,
            "minecraft:pillager",
            Pos::new(3, 64, 4)
        ));
        let raid = manager.raid_at(center).expect("raid présent");
        assert_eq!(raid.alive(), 1);
        assert_eq!(raid.spawned[0].kind, "minecraft:pillager");
        assert_eq!(raid.spawned[0].pos, Pos::new(3, 64, 4));
        assert!(!raid.spawned[0].captain);
        assert!(!manager.join_raider_at(
            Pos::new(999, 64, 999),
            "minecraft:pillager",
            Pos::new(0, 64, 0)
        ));
    }
}

#[cfg(test)]
impl Raid {
    /// Vague courante sous forme de [`RaidWave`] (tests uniquement).
    fn spawned_wave(&self) -> RaidWave {
        RaidWave {
            wave: self.wave,
            total_waves: self.total_waves(),
            spawns: self
                .spawned
                .iter()
                .filter(|spawn| spawn.wave == self.wave)
                .cloned()
                .collect(),
            passengers: Vec::new(),
            bonus_wave: false,
        }
    }
}

#[cfg(test)]
mod raid_nearby_tests {
    use super::*;

    /// `Raids.getNearbyRaid` : raid actif le plus proche dans 96 blocs,
    /// arrêté ignoré.
    #[test]
    fn raid_proche_dans_96_blocs() {
        let mut manager = RaidManager::new();
        manager
            .begin_raid_with_difficulty(Pos::new(0, 64, 0), 2, Difficulty::Normal, 7)
            .unwrap();
        assert!(manager.nearby_raid(Pos::new(40, 64, 0)).is_some());
        assert!(manager.nearby_raid(Pos::new(95, 64, 0)).is_some());
        assert!(manager.nearby_raid(Pos::new(97, 64, 0)).is_none());
        // La distance inclut Y (`BlockPos.distSqr`).
        assert!(manager.nearby_raid(Pos::new(0, 160, 0)).is_none());
        manager.nearby_raid_mut(Pos::new(0, 64, 0)).unwrap().stop();
        assert!(manager.nearby_raid(Pos::new(0, 64, 0)).is_none());
    }
}
