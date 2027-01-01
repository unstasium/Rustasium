// entity/villager.rs — Villageois jouables : métiers, échanges et IA de base.
//
// Ce module branche les **fondations pures** de `minecraft_data::trades`
// (professions, niveaux, offres) et `world::poi` (lits, établis, cloche) sur
// l'entité [`Mob`] existante. Aucune UI, aucun écran de commerce : la proximité
// du joueur fait seulement **regarder** le villageois (le branchement d'un
// écran se fera au-dessus de [`VillagerState::offers`]).
//
// ## Modèle
//
// `Mob.villager: Option<VillagerState>` — les autres espèces gardent
// exactement le comportement de `mob.rs` (`None`). L'état porte :
//   - [`VillagerData`] (profession, niveau, XP) de `minecraft_data::trades` ;
//   - l'inventaire `SimpleContainer(8)` (`AbstractVillager.inventory`),
//     utilisé par `WorkAtComposter`, `HarvestFarmland`, `UseBonemeal`,
//     `TradeWithVillager` (lecture NBT `Inventory`, export hors périmètre) ;
//   - les `TradeOffer` du niveau courant et le compteur d'utilisations
//     (`MerchantOffer.uses`), avec [`VillagerState::apply_trade`] (XP,
//     `updateMerchantTimer` 40 ticks, potin `TRADE` différé, sons yes/no),
//     [`VillagerState::tick_merchant`], [`VillagerState::restock`] et
//     [`VillagerState::level_up`] ;
//   - les réservations POI (maison / établi potentiel / cloche) et le métier
//     `Profession::None` (assignation par `AssignProfessionFromJobSite`,
//     `ResetProfession`, `YieldJobSite`) ;
//   - la mémoire d'IA minimale (cible, regard, pause, activité, nuit, raid).
//
// ## IA (sans `Brain` Vanilla, automatisation documentée)
//
// `Villager.registerBrainGoals` installe `Schedule.VILLAGER_DEFAULT` et les
// packages de `VillagerGoalPackages` (core/work/meet/rest/idle/panic/pre-raid/
// raid/hide) dans un `Brain`. Le moteur n'a pas de `Brain` : les mêmes buts
// sont automatisés dans `run_brain` (et, pour les comportements qui voient
// les autres mobs, dans une passe inter-villageois appelée par
// `app::mobs::update_mobs`), avec les **mêmes horaires, portées, vitesses et
// intervalles** que Java. Priorités effectives par tick :
//   1. **panique** : `HURT_BY` (100 ticks) ou `NEAREST_HOSTILE`
//      (`VillagerHostilesSensor`) → fuite à 0.75× la vitesse de base, cible à
//      l'opposé de la menace ≤ 6 blocs (`SetWalkTargetAwayFrom`), sinon
//      errance bornée 2×2 (`VillageBoundRandomStroll(f, 2, 2)`) ;
//   2. **commerce** : `LookAndFollowTradingPlayerSink` — joueur qui a le menu
//      ouvert à ≤ 4 blocs → suit (vitesse 0.5, arrêt à 2) et le regarde ;
//   3. **raid** (`SetRaidStatus` : activités `PRE_RAID`/`RAID` /
//      `VillagerActivity::PreRaid`/`Raid`) : `RingBell` 5 % à ≤ 3 blocs,
//      marche vers la cloche 0.75, `MoveToSkySeeingSpot`/errance 0.55,
//      `LocateHidingPlace(24, 0.7, 1)`, `CelebrateVillagersSurvivedRaid`
//      (son `entity.villager.celebrate` 1/100, feu d'artifice 1/200 aux yeux
//      du villageois si ciel visible) ;
//   4. **HIDE** (`ReactToBell` + `SetHiddenState(15, 3)` +
//      `LocateHidingPlace(32, 0.625, 2)`) : `HEARD_BELL_TIME` sans raid →
//      activité `Hide`, lit à ≤ 32 blocs, compteur d'incrément à ≤ 3 blocs,
//      sortie à `heard + 300 <= now` ou après 300 ticks ;
//   5. **social** : cible `Socialize` posée par `villager_social_tick`
//      (`TradeWithVillager`/`InteractWith`, arrêt à 2) ; packages MEET/PLAY
//      inter-mobs : `SocializeAtBell` (1/100, cloche < 4, approche 0.3 arrêt
//      1) et `PlayTagWithOtherKids` (bébés, 1/10, poursuite 0.6 / fuite
//      `LandRandomPos(20, 8)` dans le village, repli `VillageBoundRandomStroll`) ;
//   6. **item voulu** (`GoToWantedItem`) : `NEAREST_VISIBLE_WANTED_ITEM` à
//      ≤ 4 blocs et aucune cible → regarde et marche à 0.5 ;
//   7. **POI / profession** : `ValidateNearbyPoi` (16 blocs),
//      `ResetProfession` (sans établi, XP 0, niveau 1), `AcquirePoi` (48 blocs,
//      délais 20 + nextInt(20) ; `POTENTIAL_JOB_SITE` pour `Profession::None`),
//      `GoToPotentialJobSite` (Idle/Work/Play), `AssignProfessionFromJobSite`
//      (≤ 2 blocs ou `AssignProfessionWhenSpawned`), `SecondaryPoiSensor`
//      (40 ticks, farmland 9×5×9) ;
//   8. **emploi du temps** (`Schedule.getActivityAt(dayTime % 24000)`) :
//      REST 12000..10, IDLE 10..2000, WORK 2000..9000, MEET 9000..11000,
//      IDLE 11000..12000 (bébés : PLAY 3000..6000 et 10000..12000) ; WORK sans
//      établi et MEET sans cloche retombent sur IDLE.
//
// Passe inter-mobs (`villager_social_tick`, appelée par `app::mobs` chaque
// tick car `Mob::tick_ctx` ne passe pas les autres mobs) :
//   - `YieldJobSite.create(0.5F)` : `yield_potential_job_site_to` cède un
//     `POTENTIAL_JOB_SITE` au villageois du bon métier à ≤ 16 blocs ;
//   - `TradeWithVillager` (packages MEET/IDLE) : approche mutuelle 0.5
//     (`Socialize`, portée 8, arrêt 2), puis `trade_with_villager` (potins,
//     moitié de nourriture en excès, blé > 32 pour un fermier, objets
//     demandés par l'autre métier) ; `INTERACTION_TARGET` posé par
//     `SocializeAtBell`/`PlayTagWithOtherKids` est respecté et validé
//     (cible villageoise vivante et visible) ;
//   - `SocializeAtBell` (MEET) et `PlayTagWithOtherKids` (PLAY des bébés)
//     tournent dans la même passe (le tick d'un mob ne voit pas les autres),
//     avec le capteur `VillagerBabiesSensor` reconstruit à la volée (AABB
//     gonflée de 16 + ligne de vue) ; `StrollToPoiList` (`SECONDARY_JOB_SITE`,
//     tirage d'un POI secondaire, établi à < 6 blocs, 0.5 arrêt 1, compteur
//     +100 ticks) tourne dans le package WORK de `run_brain`.
//   - `NearestItemSensor` (`assign_villager_wanted_items`) et
//     `InventoryCarrier.pickUpItem` (`villager_pickup_items`, AABB gonflée
//     (1, 0, 1), `mobGriefing` requis) tournent aussi dans `app::mobs`.
//
// Package WORK : `WorkAtPoi` (contrôle 300 ticks / 50 % à ≤ 1.73 blocs,
// `LAST_WORKED_AT_POI`, `workSound`, `shouldRestock` : 2 restocks/jour,
// 2400 ticks d'écart) ; le fermier exécute `WorkAtComposter` (pain 3 blé → 1
// pain plafonné à 36 pains ; compostage de `WHEAT_SEEDS`/`BEETROOT_SEEDS`,
// 20 insertions max, seuil `k - 10`, récolte du niveau 8, `levelEvent 1500`
// dans `World::pending_composter_fills`) ; `HarvestFarmland` (3×3×3 autour du
// villageois, culture mûre ou air sur farmland, butin `blocks/<culture>`,
// replantation d'une graine `#villager_plantable_seeds`, son
// `item.crop.plant`, durée 200 ticks, cooldowns 40/20) ; `UseBonemeal`
// (tous les 10 ticks, cooldown de session 160, cible non mûre 3×3×3,
// `growCrops` +2..=5 / betterave ÷3 / fleur de torche 1, consommation,
// `item.bone_meal.use`, `levelEvent 1505` → particules `HAPPY_VILLAGER`,
// cycle 40, durée 80). `StrollAroundPoi` (0.4, 8×6, 180 ticks) et
// `StrollToPoi` (0.4, 80 ticks) animent l'établi et la cloche.
// `ShowTradesToPlayer` (item en main du joueur correspondant à `buy`/`buy2`
// d'une offre non épuisée, résultats en main, cycle 40 ticks, lookTime 900/40)
// et `GiveGiftToHero` (héros visible ≤ 16 blocs, `timeUntilNextGift`,
// approche à 5 blocs, lancer après 20 ticks, tables
// `gameplay/hero_of_the_village/<métier>_gift`, cooldown 600..=6600) tournent
// dans WORK/MEET/IDLE. `updateSpecialPrices` cumule réputation et remise
// `Héros du Village` (`0.3 + 0.0625 × amplifier`, minimum 1). L'ambiance suit
// `Mob.baseTick` (`nextInt(1000) < ambientSoundTime++`, reset à -80) :
// `entity.villager.ambient` ou `entity.villager.trade`, rien en dormant.
//
// ## Écarts documentés
//
//   - pas de `Brain` : le `RunOne` du package WORK reste approximé par un
//     ordre fixe (récolte, poudre d'os, établi, strolling ; poids 2/4/5/7/...
//     non tirés au sort) ; `SocializeAtBell`, `PlayTagWithOtherKids`,
//     `StrollToPoiList`, `InteractWith` villageois/chats (IDLE et repli PLAY),
//     `SetWalkTargetFromLookTarget` et `JumpOnBed` sont portés ; le `RunOne`
//     IDLE/PLAY fait un tirage pondéré (`behavior_rng`, poids Vanilla) dans
//     l'ordre fixe des candidats au lieu du `ShufflingList` permuté par
//     `random.nextFloat()`, `InteractWith` ne réessaie pas les candidats dans
//     un ordre mélangé et `NearestBedSensor` parcourt les POI `HOME` à la
//     demande (sans cache par lots/canReach A*) ; l'ordre du `RunOne` PLAY
//     exact reste donc approximé ; pas de `VillageManager`/sections ni de
//     capteur `GolemSensor` (golem géré par `app::mobs`) ; `isVillage` de
//     `PlayTagWithOtherKids` est approximé par
//     un POI de village occupé dans la section courante ou une section
//     adjacente (pas de `DistanceTracker`), `LandRandomPos.getPos` par un
//     tirage 10×10 avec stabilité/eau/malus (sans `GoalUtils.mobRestricted`),
//     les égalités de `checkHowManyChasersEachFriendHas` sont départagées
//     par uid et `EntityTracker` est actualisé à la passe sociale ;
//   - `VillagerMakeLove` est porté par la passe inter-mobs
//     `villager_breeding_tick` (`app::mobs` après `villager_social_tick`) :
//     appariement `InteractWith` (IDLE, 8 blocs, ligne de vue), regard/marche
//     mutuels 0.5, `birthTimestamp = now + 275 + nextInt(50)`, cœurs 1/35
//     (événement 12), `eatAndDigestFood` et naissance au lit `HOME` libre
//     ≤ 48 blocs (réservé à l'enfant, sinon événement 13 colère) ; type de
//     l'enfant 50 % biome / 25 %/25 % parents, profession `None`, âge −24000,
//     parents `setAge(6000)`. Écarts : `canReach` du lit approché par la
//     présence du POI (`PoiManager.take` sans pathfinding), `targetIsValid`
//     par ligne de vue du moteur, `BREED_TARGET` non persisté (comme le
//     codec Vanilla absent) ;
//   - `TradeWithVillager`/`YieldJobSite` sont appelés par la passe
//     `villager_social_tick` d'`app::mobs` (le tick d'un mob ne voit pas les
//     autres) et non dans `run_brain` monomob ; `yield_potential_job_site_to`
//     approxime `canReachPos` par la présence du POI ; `app::mobs` conserve
//     en plus `share_villager_gossip` échantillonné à 1 Hz ;
//   - `AcquirePoi` : `PoiManager` ne distingue pas les types de POI par
//     profession (`JobSite` générique), la joignabilité est approchée par la
//     présence du POI, et `JitteredLinearRetry` par position est réduit au
//     délai global 20 + nextInt(20) ;
//   - `HIDE` : `HEARD_BELL_TIME` est posé par `hear_bells` quand une cloche
//     est `shaking && ticks <= 1` (au lieu de l'événement de bloc
//     `triggerEvent(1)`), avec le throttle 60 ticks de `lastRingTimestamp` ;
//     `LocateHidingPlace` approxime `PoiManager.getRandom` par un tirage
//     parmi les POI `Home` à ≤ 24/32 blocs ;
//     `MoveToSkySeeingSpot.hasNoBlocksAbove` est approché par
//     `World::get_height` ; le ciblage joueur-villageois `SortByNearestAndDistance`/
//     `InteractWith` exact (RunOne IDLE) est remplacé par une paire la plus
//     proche à ≤ 8 blocs ;
//   - `CelebrateVillagersSurvivedRaid` : le feu d'artifice 1/200 est publié
//     dans `pending_fireworks` puis créé côté `app::mobs` via
//     `Projectile::firework_placed` (propriétaire `Player` faute de variante
//     mob ; durée de vie `Flight` identique) ; le déclenchement du son n'est
//     pas conditionné à `hasNoBlocksAbove` (seul le feu d'artifice l'est) ;
//   - `sync_app_context` (appel unique dans `app::mobs`) fournit l'effet
//     Héros du Village, l'item en main du joueur et l'état de raid ; sans
//     cette synchronisation ces comportements restent inertes ;
//   - les sons de bloc (`block.composter.empty`, `item.crop.plant`,
//     `item.bone_meal.use`) passent par `Mob.pending_mob_sounds` (position du
//     villageois) et les objets jetés/lâchés par la file générique
//     `AiState::pending_barter_drops` (drainée par l'app, sans vélocité de
//     lancer) ; le ramassage `WANTED_ITEMS`/`requestedItems` est porté par
//     `villager_pickup_items` (`pick_up_item`) mais l'inventaire villageois
//     (`Vec<ItemStack>`) ne conserve pas les métadonnées NBT d'un
//     `ItemEntity` ramassé ; les particules `HAPPY_VILLAGER` (`event 14` :
//     commerce, promotion de métier, acquisition HOME/MEETING) et
//     `levelEvent 1505` sont émises via `VillagerState::pending_particles`
//     (drainées par `app::mobs`), l'événement 42 (`SPLASH` du raid) et les
//     événements 12/13 (`HEART`/`ANGRY_VILLAGER`) : `AngryAroundSelf` est
//     déclenché à la blessure par le joueur (`setLastHurtByMob`), et
//     `VillagerMakeLove` émet cœurs (`HeartAroundSelf`, événement 12) et
//     colère (`AngryAroundSelf`, événement 13) via `pending_particle_events` ;
//     `Inventory` est relu du NBT Java mais `world/java_entity.rs` (hors
//     périmètre) ne le réécrit pas à l'export ;
//   - `VillagerActivity` porte maintenant `PreRaid`/`Raid`/`Hide` (sérialisés
//     dans `saves.rs`), le reste de l'activité courante reste diagnostique.
//
// La réputation suit `GossipContainer` (potins par UUID de joueur, décroissance
// quotidienne, partage entre villageois et remise de prix). La conversion
// zombie-villageois (guérison) est portée par [`ZombieVillagerConversion`] et
// [`VillagerState::from_conversion`] : pomme dorée + faiblesse, progression
// `1..=15`/tick (barreaux/lits), transfert de `VillagerData`/potins/XP et
// événement `ZOMBIE_VILLAGER_CURED`. Les offres Java (`Offers.Recipes`) sont
// relues et réécrites fidèlement ; les tags d'item et les champs inconnus sont
// conservés bruts (`VillagerState::offer_raw`).
//
// Rendu de la conversion : Vanilla 1.20.1 n'a **aucune particule dédiée**.
// `ZombieVillager.startConverting` ne fait que `broadcastEntityEvent(16)` →
// `entity.zombie_villager.cure` ; l'effet visuel est le tremblement du
// `ZombieVillagerRenderer` (`isShaking()`), qui n'est pas porté par le moteur
// de rendu. Aucune particule n'est donc inventée ici (écart documenté).
//
// Le sommeil est porté par l'état (`sleeping`, `BedBlock.OCCUPIED`) ; le
// moteur ne pose pas la pose `Pose.SLEEPING` dans le modèle, le rendu utilise
// `EntityAnimation::sleeping` (`render_data`). `night` reste poussé par l'app
// (`world_time`) et `day_time` alimente le `Schedule` ; le module reste pur et
// testable sans horloge globale.

use cgmath::{InnerSpace, Vector3};

use crate::entity::effect::ActiveEffect;
use crate::entity::mob::{yaw_between, Mob};
use crate::entity::registry::MobKind;
use crate::entity::sleep::{self, BlockPos as SleepPos};
use crate::inventory::ItemStack;
use crate::minecraft_data::{
    merchant_offers_to_nbt, parse_merchant_offers, trades_added_at_level, trades_for,
    trades_for_type, wandering_trader_trades, Profession, TradeOffer, VillagerData,
};
use crate::physics::PlayerPhysics;
use crate::world::chunk::Face;
use crate::world::gen::feature::Pos;
use crate::world::poi::{PoiError, PoiManager, PoiType};
use crate::world::world::World;
use mc_anvil::nbt::Tag;
use std::collections::{BTreeMap, HashMap};

// ───────────────────────────────────────────────────────────────────────────
// Potins (`GossipContainer` / `GossipType`, Java 1.20.1)
// ───────────────────────────────────────────────────────────────────────────

/// UUID Java d'une cible de potin, tel qu'écrit dans le NBT (`IntArray` de 4).
pub type GossipTarget = [i32; 4];

/// Cible utilisée quand aucun joueur Java n'est disponible (monde natif).
/// Tous les potins du joueur local se rangent sous cette clé stable.
pub const LOCAL_PLAYER_UUID: GossipTarget = [0, 0, 0, 0];

/// `GossipContainer.DISCARD_THRESHOLD` : une valeur < 2 est oubliée.
pub const DISCARD_THRESHOLD: i32 = 2;

/// Intervalle de décroissance des potins (ticks) : `Villager.maybeDecayGossip`
/// utilise `lastGossipDecayTime + 24000L`.
pub const GOSSIP_DECAY_TICKS: i64 = 24_000;
/// Délai minimal entre deux partages de potins (ticks) : `Villager.gossip`
/// exige `lastGossipTime + 1200L`.
pub const GOSSIP_TRANSFER_COOLDOWN_TICKS: i64 = 1_200;
/// Nombre de potins échangés lors d'un partage (`transferFrom(..., 10)`).
pub const GOSSIP_TRANSFER_COUNT: usize = 10;
/// Rayon d'écoute des villageois témoins d'un meurtre (approximation de
/// `NEAREST_VISIBLE_LIVING_ENTITIES`, rayon 16 blocs).
pub const GOSSIP_WITNESS_RADIUS: f32 = 16.0;

/// `GossipType` : poids, borne et décroissances par type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum GossipType {
    MajorNegative,
    MinorNegative,
    MinorPositive,
    MajorPositive,
    Trading,
}

impl GossipType {
    /// Ordre de déclaration Java (`GossipType.values()`).
    pub const ALL: [GossipType; 5] = [
        GossipType::MajorNegative,
        GossipType::MinorNegative,
        GossipType::MinorPositive,
        GossipType::MajorPositive,
        GossipType::Trading,
    ];

    /// `GossipType.id` (`getSerializedName`).
    pub fn id(self) -> &'static str {
        match self {
            GossipType::MajorNegative => "major_negative",
            GossipType::MinorNegative => "minor_negative",
            GossipType::MinorPositive => "minor_positive",
            GossipType::MajorPositive => "major_positive",
            GossipType::Trading => "trading",
        }
    }

    /// Lecture du nom sérialisé (NBT `Type`).
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.id() == id)
    }

    /// `GossipType.weight` : multiplicateur de la valeur dans la réputation.
    pub fn weight(self) -> i32 {
        match self {
            GossipType::MajorNegative => -5,
            GossipType::MinorNegative => -1,
            GossipType::MinorPositive => 1,
            GossipType::MajorPositive => 5,
            GossipType::Trading => 1,
        }
    }

    /// `GossipType.max` : borne supérieure de la valeur stockée.
    pub fn max(self) -> i32 {
        match self {
            GossipType::MajorNegative => 100,
            GossipType::MinorNegative => 200,
            GossipType::MinorPositive => 200,
            GossipType::MajorPositive => 100,
            GossipType::Trading => 25,
        }
    }

    /// `GossipType.decayPerDay`.
    pub fn decay_per_day(self) -> i32 {
        match self {
            GossipType::MajorNegative => 10,
            GossipType::MinorNegative => 20,
            GossipType::MinorPositive => 1,
            GossipType::MajorPositive => 0,
            GossipType::Trading => 2,
        }
    }

    /// `GossipType.decayPerTransfer`.
    pub fn decay_per_transfer(self) -> i32 {
        match self {
            GossipType::MajorNegative => 10,
            GossipType::MinorNegative => 20,
            GossipType::MinorPositive => 5,
            GossipType::MajorPositive => 100,
            GossipType::Trading => 20,
        }
    }
}

/// `GossipType.REPUTATION_CHANGE_PER_EVENT`.
pub const REPUTATION_CHANGE_PER_EVENT: i32 = 25;
/// `GossipType.REPUTATION_CHANGE_PER_EVERLASTING_MEMORY`.
pub const REPUTATION_CHANGE_PER_EVERLASTING_MEMORY: i32 = 20;
/// `GossipType.REPUTATION_CHANGE_PER_TRADE`.
pub const REPUTATION_CHANGE_PER_TRADE: i32 = 2;

/// `ReputationEventType` : événements qui alimentent les potins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReputationEvent {
    ZombieVillagerCured,
    GolemKilled,
    VillagerHurt,
    VillagerKilled,
    Trade,
}

impl ReputationEvent {
    /// Identifiant Java (`ReputationEventType.toString`).
    pub fn id(self) -> &'static str {
        match self {
            ReputationEvent::ZombieVillagerCured => "zombie_villager_cured",
            ReputationEvent::GolemKilled => "golem_killed",
            ReputationEvent::VillagerHurt => "villager_hurt",
            ReputationEvent::VillagerKilled => "villager_killed",
            ReputationEvent::Trade => "trade",
        }
    }
}

/// Un potin déballé (`GossipContainer.GossipEntry`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GossipEntry {
    pub target: GossipTarget,
    pub kind: GossipType,
    pub value: i32,
}

impl GossipEntry {
    /// `GossipEntry.weightedValue` : `value * type.weight`.
    pub fn weighted_value(self) -> i32 {
        self.value * self.kind.weight()
    }
}

/// `GossipContainer.EntityGossips` : valeurs par type pour une cible.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EntityGossips {
    pub entries: BTreeMap<GossipType, i32>,
}

impl EntityGossips {
    /// `EntityGossips.weightedValue(Predicate<GossipType>)`.
    pub fn weighted_value<F: Fn(GossipType) -> bool>(&self, predicate: F) -> i32 {
        self.entries
            .iter()
            .filter(|(kind, _)| predicate(**kind))
            .map(|(kind, value)| value * kind.weight())
            .sum()
    }

    /// `EntityGossips.unpack(UUID)`.
    pub fn unpack(&self, target: GossipTarget) -> Vec<GossipEntry> {
        self.entries
            .iter()
            .map(|(kind, value)| GossipEntry {
                target,
                kind: *kind,
                value: *value,
            })
            .collect()
    }

    /// `EntityGossips.decay` : retire `decayPerDay`, supprime sous le seuil.
    pub fn decay(&mut self) {
        self.entries.retain(|kind, value| {
            *value -= kind.decay_per_day();
            *value >= DISCARD_THRESHOLD
        });
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// `EntityGossips.makeSureValueIsntTooLowOrTooHigh`.
    pub fn clamp(&mut self, kind: GossipType) {
        if let Some(value) = self.entries.get(&kind).copied() {
            if value > kind.max() {
                self.entries.insert(kind, kind.max());
            }
            if value < DISCARD_THRESHOLD {
                self.entries.remove(&kind);
            }
        }
    }

    pub fn remove(&mut self, kind: GossipType) {
        self.entries.remove(&kind);
    }

    fn merge_for_transfer(&mut self, kind: GossipType, value: i32) {
        let merged = self
            .entries
            .get(&kind)
            .copied()
            .map_or(value, |old| old.max(value));
        self.entries.insert(kind, merged);
    }
}

/// `GossipContainer` : potins par UUID de joueur.
///
/// Le conteneur est déterministe (`BTreeMap`) et sérialisable en NBT
/// (`Gossips` : liste de `{ Target: IntArray, Type: String, Value: Int }`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GossipContainer {
    gossips: BTreeMap<GossipTarget, EntityGossips>,
}

impl GossipContainer {
    pub fn new() -> Self {
        Self::default()
    }

    /// `GossipContainer.getGossipEntries` (diagnostic/tests).
    pub fn entries(&self) -> &BTreeMap<GossipTarget, EntityGossips> {
        &self.gossips
    }

    /// `GossipContainer.decay` : applique la décroissance puis oublie les
    /// cibles devenues vides.
    pub fn decay(&mut self) {
        self.gossips.retain(|_, gossips| {
            gossips.decay();
            !gossips.is_empty()
        });
    }

    /// Tous les potins déballés, ordre stable (cible puis type).
    pub fn unpack(&self) -> Vec<GossipEntry> {
        self.gossips
            .iter()
            .flat_map(|(target, gossips)| gossips.unpack(*target))
            .collect()
    }

    /// `GossipContainer.selectGossipsForTransfer` : tirage pondéré par
    /// `abs(weightedValue)`, au plus `count` potins distincts.
    pub fn select_gossips_for_transfer(&self, rng: &mut u32, count: usize) -> Vec<GossipEntry> {
        let list = self.unpack();
        if list.is_empty() {
            return Vec::new();
        }
        let mut cumulative = Vec::with_capacity(list.len());
        let mut total = 0i32;
        for entry in &list {
            total += entry.weighted_value().abs();
            cumulative.push(total - 1);
        }
        if total <= 0 {
            return Vec::new();
        }
        let mut selected: Vec<GossipEntry> = Vec::new();
        for _ in 0..count {
            let k = crate::entity::rand_int(rng, total as u32) as i32;
            // `Arrays.binarySearch` : index exact, sinon point d'insertion.
            let index = cumulative.partition_point(|&upper| upper < k);
            let entry = list[index.min(list.len() - 1)];
            if !selected
                .iter()
                .any(|e| e.target == entry.target && e.kind == entry.kind)
            {
                selected.push(entry);
            }
        }
        selected
    }

    fn get_or_create(&mut self, target: GossipTarget) -> &mut EntityGossips {
        self.gossips.entry(target).or_default()
    }

    /// `GossipContainer.transferFrom` : copie au plus `count` potins de
    /// `other`, avec `decayPerTransfer` et fusion `max`.
    pub fn transfer_from(&mut self, other: &GossipContainer, rng: &mut u32, count: usize) {
        for entry in other.select_gossips_for_transfer(rng, count) {
            let value = entry.value - entry.kind.decay_per_transfer();
            if value >= DISCARD_THRESHOLD {
                self.get_or_create(entry.target)
                    .merge_for_transfer(entry.kind, value);
            }
        }
    }

    /// `GossipContainer.getReputation(UUID, Predicate)`.
    pub fn get_reputation<F: Fn(GossipType) -> bool>(
        &self,
        target: &GossipTarget,
        predicate: F,
    ) -> i32 {
        self.gossips
            .get(target)
            .map_or(0, |gossips| gossips.weighted_value(predicate))
    }

    /// Réputation totale d'une cible (tous types), comme
    /// `Villager.getPlayerReputation`.
    pub fn get_total_reputation(&self, target: &GossipTarget) -> i32 {
        self.get_reputation(target, |_| true)
    }

    /// `GossipContainer.getCountForType` (filtre sur `value * weight`).
    pub fn get_count_for_type<F: Fn(f64) -> bool>(&self, kind: GossipType, predicate: F) -> usize {
        self.gossips
            .values()
            .filter(|gossips| {
                let value = gossips.entries.get(&kind).copied().unwrap_or(0);
                predicate((value * kind.weight()) as f64)
            })
            .count()
    }

    /// `GossipContainer.add(UUID, type, value)` : fusion additive bornée par
    /// `max`, puis oubli sous le seuil. La cible vide est retirée.
    pub fn add(&mut self, target: GossipTarget, kind: GossipType, value: i32) {
        {
            let gossips = self.get_or_create(target);
            let merged = match gossips.entries.get(&kind).copied() {
                Some(old) => {
                    let sum = old + value;
                    if sum > kind.max() {
                        old.max(kind.max())
                    } else {
                        sum
                    }
                }
                None => value,
            };
            gossips.entries.insert(kind, merged);
            gossips.clamp(kind);
        }
        if self
            .gossips
            .get(&target)
            .is_some_and(EntityGossips::is_empty)
        {
            self.gossips.remove(&target);
        }
    }

    /// `GossipContainer.remove(UUID, type, amount)`.
    pub fn remove(&mut self, target: GossipTarget, kind: GossipType, amount: i32) {
        self.add(target, kind, -amount);
    }

    /// `GossipContainer.remove(UUID, type)`.
    pub fn remove_type(&mut self, target: GossipTarget, kind: GossipType) {
        if let Some(gossips) = self.gossips.get_mut(&target) {
            gossips.remove(kind);
            if gossips.is_empty() {
                self.gossips.remove(&target);
            }
        }
    }

    /// `GossipContainer.remove(type)` : retire un type chez toutes les cibles.
    pub fn remove_all_of_type(&mut self, kind: GossipType) {
        self.gossips.retain(|_, gossips| {
            gossips.remove(kind);
            !gossips.is_empty()
        });
    }

    /// `GossipContainer.store(DynamicOps)` → tag `Gossips` Java.
    pub fn store(&self) -> Tag {
        let items = self
            .unpack()
            .into_iter()
            .map(|entry| {
                Tag::Compound(vec![
                    ("Target".to_string(), Tag::IntArray(entry.target.to_vec())),
                    ("Type".to_string(), Tag::String(entry.kind.id().to_string())),
                    ("Value".to_string(), Tag::Int(entry.value)),
                ])
            })
            .collect();
        Tag::List {
            elem_type: 10,
            items,
        }
    }

    /// `GossipContainer.update(Dynamic)` : relit la liste `Gossips`.
    pub fn update(&mut self, tag: &Tag) {
        let Some(items) = tag.as_list() else {
            return;
        };
        for item in items {
            let target = item.get("Target").and_then(|tag| match tag {
                Tag::IntArray(arr) => <[i32; 4]>::try_from(arr.as_slice()).ok(),
                _ => None,
            });
            let kind = item
                .get("Type")
                .and_then(Tag::as_str)
                .and_then(GossipType::from_id);
            let value = item.get("Value").and_then(Tag::as_i32);
            if let (Some(target), Some(kind), Some(value)) = (target, kind, value) {
                // `ExtraCodecs.POSITIVE_INT` : la valeur NBT doit être > 0.
                if value > 0 {
                    self.get_or_create(target).entries.insert(kind, value);
                }
            }
        }
    }
}

// ───────────────────────────────────────────────────────────────────────────
// Guérison des villageois zombies (`ZombieVillager`, Java 1.20.1)
// ───────────────────────────────────────────────────────────────────────────

/// `ZombieVillager.VILLAGER_CONVERSION_WAIT_MIN` (ticks).
pub const VILLAGER_CONVERSION_WAIT_MIN: i32 = 3_600;
/// `ZombieVillager.VILLAGER_CONVERSION_WAIT_MAX` (ticks).
pub const VILLAGER_CONVERSION_WAIT_MAX: i32 = 6_000;
/// Rayon de recherche des blocs « spéciaux » (`SPECIAL_BLOCK_RADIUS`).
pub const CONVERSION_SPECIAL_BLOCK_RADIUS: i32 = 4;
/// Nombre maximal de blocs spéciaux comptés (`MAX_SPECIAL_BLOCKS_COUNT`).
pub const CONVERSION_MAX_SPECIAL_BLOCKS: i32 = 14;
/// Chance qu'un bloc spécial ajoute un point de progression
/// (`getConversionProgress`, `random.nextFloat() < 0.3F`).
pub const CONVERSION_SPECIAL_BLOCK_CHANCE: f32 = 0.3;
/// Chance par tick d'effectuer la recherche de blocs spéciaux
/// (`random.nextFloat() < 0.01F`).
pub const CONVERSION_SPECIAL_BLOCK_SCAN_CHANCE: f32 = 0.01;
/// Progression minimale par tick (`getConversionProgress` : `i = 1`).
pub const CONVERSION_PROGRESS_MIN: i32 = 1;

/// État de guérison d'un villageois zombie (`ZombieVillager`).
///
/// Porte `villagerConversionTime`, `conversionStarter`, `gossips`,
/// `tradeOffers`, `villagerXp` et les champs `VillagerData` utiles pour
/// reconstruire le villageois final. Le booléen `converting` correspond à
/// `DATA_CONVERTING_ID` : il reste vrai même quand `conversion_time` atteint 0
/// avant la fin du tick.
#[derive(Clone, Debug, PartialEq)]
pub struct ZombieVillagerConversion {
    /// `isConverting()` (`DATA_CONVERTING_ID`).
    pub converting: bool,
    /// `villagerConversionTime` : ticks restants.
    pub conversion_time: i32,
    /// `conversionStarter` : joueur qui a lancé la guérison.
    pub conversion_starter: Option<GossipTarget>,
    /// `Gossips` brut du zombie (`Tag` liste), transféré au villageois.
    pub gossips: Option<Tag>,
    /// `Offers` brut du zombie (`CompoundTag`), conservé pour l'export Java.
    /// Le moteur régénère les offres ; le compound reste la source Java.
    pub trade_offers: Option<Tag>,
    /// `villagerXp` (séparé de `VillagerData.level`).
    pub villager_xp: i32,
    /// `VillagerData.type` (`plains`, `desert`, …).
    pub villager_type: String,
    /// `VillagerData.profession` ; `Profession` du moteur (pas de `none`).
    pub profession: Profession,
    /// `VillagerData.level` (1..5).
    pub level: u8,
}

impl Default for ZombieVillagerConversion {
    fn default() -> Self {
        Self {
            converting: false,
            conversion_time: -1,
            conversion_starter: None,
            gossips: None,
            trade_offers: None,
            villager_xp: 0,
            villager_type: DEFAULT_VILLAGER_TYPE.to_string(),
            // `defineSynchedData` Vanilla : `VillagerData(PLAINS, NONE, 1)`.
            profession: Profession::None,
            level: 1,
        }
    }
}

impl ZombieVillagerConversion {
    /// Données initiales d'un zombie villageois généré : le moteur tire une
    /// profession au hasard parmi les 14 métiers (hors `none`, pour conserver
    /// des offres après guérison ; `Default` vaut `none` comme Vanilla).
    pub fn new_random(rng: &mut u32) -> Self {
        let pool: Vec<Profession> = Profession::ALL
            .into_iter()
            .filter(|p| *p != Profession::None)
            .collect();
        let index = crate::entity::rand_int(rng, pool.len() as u32) as usize;
        Self {
            profession: pool[index.min(pool.len() - 1)],
            ..Self::default()
        }
    }

    /// `isConverting()`.
    pub fn is_converting(&self) -> bool {
        self.converting
    }

    /// `startConverting(UUID, int)` : mémorise le lanceur et la durée.
    pub fn start(&mut self, starter: Option<GossipTarget>, duration: i32) {
        self.conversion_starter = starter;
        self.conversion_time = duration.max(0);
        self.converting = true;
    }

    /// `getConversionProgress` : 1 point de base, plus jusqu'à 14 points si le
    /// tirage à 1 % trouve des barreaux de fer ou des lits dans un cube de 9³
    /// autour du zombie (rayon 4, 30 % par bloc, plafond 14 blocs).
    pub fn conversion_progress(
        &mut self,
        world: &World,
        position: Vector3<f32>,
        rng: &mut u32,
    ) -> i32 {
        let mut progress = CONVERSION_PROGRESS_MIN;
        if crate::entity::rand01(rng) < CONVERSION_SPECIAL_BLOCK_SCAN_CHANCE {
            let mut special = 0;
            // Java `(int)this.getX()` tronque vers zéro (pas `floor`).
            let (cx, cy, cz) = (position.x as i32, position.y as i32, position.z as i32);
            'scan: for x in
                (cx - CONVERSION_SPECIAL_BLOCK_RADIUS)..(cx + CONVERSION_SPECIAL_BLOCK_RADIUS)
            {
                for y in
                    (cy - CONVERSION_SPECIAL_BLOCK_RADIUS)..(cy + CONVERSION_SPECIAL_BLOCK_RADIUS)
                {
                    for z in (cz - CONVERSION_SPECIAL_BLOCK_RADIUS)
                        ..(cz + CONVERSION_SPECIAL_BLOCK_RADIUS)
                    {
                        if special >= CONVERSION_MAX_SPECIAL_BLOCKS {
                            break 'scan;
                        }
                        let id = world.get_block_world(x, y, z);
                        let name = crate::minecraft_data::block_name(id);
                        if name == "iron_bars" || name.ends_with("_bed") {
                            if crate::entity::rand01(rng) < CONVERSION_SPECIAL_BLOCK_CHANCE {
                                progress += 1;
                            }
                            special += 1;
                        }
                    }
                }
            }
        }
        progress
    }
}

/// Portée d'interaction (blocs) : `AbstractVillager`/`Merchant` Vanilla
/// utilisent 3 blocs pour ouvrir le commerce (le moteur garde la sélection
/// dans `app::mobs::interact_nearest_villager`).
pub const TRADE_RANGE: f32 = 3.0;
/// `LookAndFollowTradingPlayerSink.checkExtraStartConditions` :
/// `distanceToSqr(tradingPlayer) <= 16.0` (4 blocs).
pub const TRADE_FOLLOW_DISTANCE_SQ: f32 = 16.0;
/// `LookAndFollowTradingPlayerSink` : `WalkTarget(player, speed, 2)`.
pub const TRADE_STOP_DISTANCE: f32 = 2.0;
/// `WorkAtPoi.DISTANCE` : `BlockPos.closerToCenterThan(position, 1.73)`.
pub const WORK_DISTANCE: f64 = 1.73;
/// `WorkAtPoi.CHECK_COOLDOWN` (ticks).
pub const WORK_CHECK_COOLDOWN: i64 = 300;
/// `StrollAroundPoi` : `MIN_TIME_BETWEEN_STROLLS` = 180 ticks, cible
/// `LandRandomPos.getPos(mob, 8, 6)`.
pub const STROLL_AROUND_POI_INTERVAL: i64 = 180;
pub const STROLL_AROUND_POI_RANGE: f32 = 8.0;
pub const STROLL_AROUND_POI_Y: i32 = 6;
/// `StrollToPoi.create(JOB_SITE, 0.4F, 1, 10)` : intervalle de 80 ticks et
/// rayon de 10 blocs.
pub const STROLL_TO_POI_INTERVAL: i64 = 80;
pub const STROLL_TO_POI_MAX_DISTANCE: f64 = 10.0;
/// `SetWalkTargetFromBlockMemory.create(JOB_SITE, 0.5F, 9, 100, 1200)`.
pub const JOB_CLOSE_ENOUGH: i32 = 9;
pub const JOB_MAX_DISTANCE: i32 = 100;
pub const JOB_WALK_TIMEOUT: i32 = 1200;
/// `SetWalkTargetFromBlockMemory.create(HOME, 0.5F, 1, 150, 1200)`.
pub const HOME_CLOSE_ENOUGH: i32 = 1;
pub const HOME_MAX_DISTANCE: i32 = 150;
pub const HOME_WALK_TIMEOUT: i32 = 1200;
/// `SetWalkTargetFromBlockMemory.create(MEETING_POINT, 0.5F, 6, 100, 200)`.
pub const MEET_CLOSE_ENOUGH: i32 = 6;
pub const MEET_MAX_DISTANCE: i32 = 100;
pub const MEET_WALK_TIMEOUT: i32 = 200;
/// `StrollAroundPoi.create(MEETING_POINT, 0.4F, 40)` : le villageois doit
/// rester à ≤ 40 blocs de la cloche pour flâner.
pub const MEET_STROLL_RADIUS: f64 = 40.0;
/// `SocializeAtBell` : `nextInt(100) == 0`, cloche à < 4 blocs, cible
/// villageoise visible à ≤ 32 (distance²), approche 0.3 arrêt 1.
pub const SOCIALIZE_AT_BELL_CHANCE: u32 = 100;
pub const SOCIALIZE_AT_BELL_BELL_RANGE_SQ: f64 = 16.0;
pub const SOCIALIZE_AT_BELL_TARGET_RANGE_SQ: f64 = 32.0;
pub const SOCIALIZE_AT_BELL_SPEED: f32 = 0.3;
pub const SOCIALIZE_AT_BELL_STOP_DISTANCE: f32 = 1.0;
/// `StrollToPoiList.create(SECONDARY_JOB_SITE, 0.5F, 1, 6, JOB_SITE)` :
/// tirage d'un POI secondaire, établi à < 6 blocs (centre), intervalle 100.
pub const STROLL_TO_POI_LIST_SPEED: f32 = ACTIVITY_SPEED_MODIFIER;
pub const STROLL_TO_POI_LIST_STOP_DISTANCE: i32 = 1;
pub const STROLL_TO_POI_LIST_JOB_DISTANCE: f64 = 6.0;
pub const STROLL_TO_POI_LIST_INTERVAL: i64 = 100;
/// `PlayTagWithOtherKids` : 1/10 par tick, fuite `LandRandomPos(20, 8)`,
/// poursuite 0.6 arrêt 1, au plus 5 poursuivants par cible.
pub const PLAY_TAG_CHANCE: u32 = 10;
pub const PLAY_TAG_FLEE_XZ: f32 = 20.0;
pub const PLAY_TAG_FLEE_Y: i32 = 8;
pub const PLAY_TAG_SPEED: f32 = 0.6;
pub const PLAY_TAG_STOP_DISTANCE: f32 = 1.0;
pub const PLAY_TAG_MAX_CHASERS: u32 = 5;
/// `NearestLivingEntitySensor` (`VillagerBabiesSensor`) : AABB gonflée de 16.
pub const VILLAGER_SENSOR_RANGE: f32 = 16.0;
/// `VillageBoundRandomStroll` : `MAX_XZ_DIST` 10, `MAX_Y_DIST` 7.
pub const WANDER_RADIUS: f32 = 10.0;
pub const WANDER_Y: i32 = 7;
/// `DoNothing(30, 60)` : `30 + random.nextInt(60 + 1 - 30)`.
pub const WANDER_PAUSE_MIN: i32 = 30;
pub const WANDER_PAUSE_SPAN: u32 = 31;
/// `DefaultRandomPos.getPos` : 10 tentatives.
pub const WANDER_TRIES: u32 = 10;
/// Garde anti-blocage du moteur (Vanilla n'a pas de timeout sur
/// `WalkTarget` : le comportement est simplement réévalué).
pub const WANDER_TIMEOUT: i32 = 200;
/// `VillagerGoalPackages.STROLL_SPEED_MODIFIER` (0.4) : vitesse de base 0.5
/// → 0.2 bloc/tick.
pub const STROLL_SPEED_MODIFIER: f32 = 0.4;
/// Vitesse passée aux packages REST/WORK/IDLE/MEET (`get*Package(..., 0.5F)`).
pub const ACTIVITY_SPEED_MODIFIER: f32 = 0.5;
/// `getPanicPackage` : `f = p_24603_ * 1.5F` avec `p_24603_ = 0.5F` → 0.75.
pub const PANIC_SPEED_MULTIPLIER: f32 = 0.75;
/// `SetWalkTargetAwayFrom` (panique) : cible à ≤ 6 blocs de la menace,
/// `LandRandomPos.getPosAway(mob, 16, 7, away)` et 10 essais.
pub const PANIC_FLEE_DISTANCE: f64 = 6.0;
pub const PANIC_FLEE_RANGE: f32 = 16.0;
pub const PANIC_FLEE_Y: i32 = 7;
pub const PANIC_FLEE_TRIES: u32 = 10;
/// `VillageBoundRandomStroll.create(f, 2, 2)` (panique sans fuite possible).
pub const PANIC_STROLL_RANGE: f32 = 2.0;
pub const PANIC_STROLL_Y: i32 = 2;
/// `SleepInBed` : démarrage à ≤ 2,0 blocs du centre, maintien à ≤ 1,14 et
/// `y > bedY + 0.4`.
pub const SLEEP_START_DISTANCE: f64 = 2.0;
pub const SLEEP_STAY_DISTANCE: f64 = 1.14;
pub const SLEEP_MIN_HEIGHT_ABOVE_BED: f64 = 0.4;
/// `SleepInBed.COOLDOWN_AFTER_BEING_WOKEN` = 40 ticks.
pub const SLEEP_COOLDOWN_AFTER_WAKE: i64 = 40;
/// `SleepInBed` refuse de se rendormir 100 ticks après `LAST_WOKEN`.
pub const WAKE_COOLDOWN: i64 = 100;
/// `Villager.golemSpawnConditionsMet` : `LAST_SLEPT` date de moins de 24000
/// ticks pour qu'un villageois consente à la création d'un golem de fer.
pub const GOLEM_SLEEP_MEMORY_TICKS: i64 = 24_000;
/// `GolemSensor.MEMORY_TIME_TO_LIVE` = 600 ticks.
pub const GOLEM_DETECTED_MEMORY_TICKS: i64 = 600;
/// `GolemSensor.GOLEM_SCAN_RATE` = 200 ticks.
pub const GOLEM_SENSOR_SCAN_RATE: i64 = 200;
/// `AcquirePoi.SCAN_RANGE` = 48 et `ValidateNearbyPoi.MAX_DISTANCE` = 16.
pub const POI_SCAN_RANGE: f64 = 48.0;
pub const POI_VALIDATE_RANGE: f64 = 16.0;
/// `AcquirePoi.JitteredLinearRetry` : intervalle 20 + `nextInt(20)`.
pub const POI_RETRY_BASE: i64 = 20;
pub const POI_RETRY_JITTER: u32 = 20;
/// `Mob.getAmbientSoundInterval` = 80 ticks.
pub const AMBIENT_SOUND_INTERVAL: i32 = 80;
/// `Schedule.VILLAGER_DEFAULT` / `VILLAGER_BABY` (`changeActivityAt`).
pub const SCHEDULE_IDLE_START: i64 = 10;
pub const SCHEDULE_WORK_START: i64 = 2_000;
pub const SCHEDULE_MEET_START: i64 = 9_000;
pub const SCHEDULE_EVENING_IDLE_START: i64 = 11_000;
pub const SCHEDULE_REST_START: i64 = 12_000;
pub const SCHEDULE_BABY_PLAY_START: i64 = 3_000;
pub const SCHEDULE_BABY_IDLE_START: i64 = 6_000;
pub const SCHEDULE_BABY_PLAY_AGAIN_START: i64 = 10_000;
/// `Brain.SCHEDULE_UPDATE_DELAY` = 20 ticks.
pub const SCHEDULE_UPDATE_DELAY: i64 = 20;
/// `Schedule` fait 24000 ticks.
pub const DAY_LENGTH: i64 = 24_000;

// ─────────────────────── Inventaire & comportements (1.20.1) ────────────────

/// `AbstractVillager.VILLAGER_INVENTORY_SIZE`.
pub const VILLAGER_INVENTORY_SIZE: usize = 8;
/// `Villager.BREEDING_FOOD_THRESHOLD`.
pub const BREEDING_FOOD_THRESHOLD: i32 = 12;
/// `Villager.FOOD_POINTS` : pain 4, pomme de terre/carotte/betterave 1.
pub const FOOD_POINTS: [(&str, i32); 4] = [
    ("bread", 4),
    ("potato", 1),
    ("carrot", 1),
    ("beetroot", 1),
];
/// `Villager.WANTED_ITEMS` (`WANTED_ITEMS`).
pub const WANTED_ITEMS: [&str; 9] = [
    "bread",
    "potato",
    "carrot",
    "wheat",
    "wheat_seeds",
    "beetroot",
    "beetroot_seeds",
    "torchflower_seeds",
    "pitcher_pod",
];
/// `VillagerProfession.FARMER.requestedItems()`.
pub const FARMER_REQUESTED_ITEMS: [&str; 4] =
    ["wheat", "wheat_seeds", "beetroot_seeds", "bone_meal"];
/// `ItemTags.VILLAGER_PLANTABLE_SEEDS` (1.20.1).
pub const VILLAGER_PLANTABLE_SEEDS: [&str; 6] = [
    "wheat_seeds",
    "potato",
    "carrot",
    "beetroot_seeds",
    "torchflower_seeds",
    "pitcher_pod",
];
/// `Villager.TRADES_PER_LEVEL`.
pub const TRADES_PER_LEVEL: usize = 2;
/// `Villager.rewardTradeXp` : `updateMerchantTimer = 40`.
pub const MERCHANT_LEVEL_UP_DELAY: i32 = 40;
/// `Villager.customServerAiStep` : `new MobEffectInstance(REGENERATION, 200, 0)`.
pub const MERCHANT_LEVEL_UP_REGEN_TICKS: i32 = 200;
/// `VillagerProfession.FARMER.secondaryPoi()` : `Blocks.FARMLAND`.
pub const SECONDARY_POI_SCAN_RATE: i64 = 40;
pub const SECONDARY_POI_RADIUS_XZ: i32 = 4;
pub const SECONDARY_POI_RADIUS_Y: i32 = 2;

/// `WorkAtComposter.COMPOSTABLE_ITEMS`.
pub const COMPOSTABLE_ITEMS: [&str; 2] = ["wheat_seeds", "beetroot_seeds"];
/// `WorkAtComposter.compostItems` : `int i = 20;` et seuil `k1 - 10`.
pub const COMPOSTER_MAX_INSERTIONS: i32 = 20;
pub const COMPOSTER_SEED_THRESHOLD: i32 = 10;
/// `WorkAtComposter.makeBread` : pain ≤ 36, 3 blé → 1 pain, max 3 pains.
pub const COMPOSTER_BREAD_LIMIT: i32 = 36;
pub const BREAD_WHEAT_COST: i32 = 3;
pub const BREAD_MAX_CRAFTS: i32 = 3;
/// `ComposterBlock.MAX_LEVEL` / `READY`.
pub const COMPOSTER_MAX_LEVEL: u8 = 7;
pub const COMPOSTER_READY_LEVEL: u8 = 8;

/// `HarvestFarmland` : durée 200 ticks, vitesse 0.5, portée 1 bloc.
pub const HARVEST_DURATION: i32 = 200;
pub const HARVEST_SPEED_MODIFIER: f32 = 0.5;
pub const HARVEST_RADIUS: i32 = 1;
pub const HARVEST_STOP_COOLDOWN: i64 = 40;
pub const HARVEST_RETRY_COOLDOWN: i64 = 20;
pub const HARVEST_WORK_DISTANCE: f64 = 1.0;
/// `UseBonemeal` : durée 80 ticks, cooldown de session 160, cycle 40.
pub const BONEMEAL_DURATION: i32 = 80;
pub const BONEMEAL_SESSION_COOLDOWN: i64 = 160;
pub const BONEMEAL_CYCLE_TICKS: i64 = 40;
pub const BONEMEAL_START_TICK_MOD: i32 = 10;
pub const BONEMEAL_WORK_DISTANCE: f64 = 1.0;
/// `BoneMealItem.growCrop` : `getBonemealAgeIncrease` `nextInt(2, 5)`.
pub const BONEMEAL_AGE_MIN: u32 = 2;
pub const BONEMEAL_AGE_SPAN: u32 = 4;

/// `ShowTradesToPlayer` : `MAX_LOOK_TIME`, `STARTING_LOOK_TIME`, cycle 40.
pub const SHOW_TRADES_MAX_LOOK_TIME: i32 = 900;
pub const SHOW_TRADES_START_LOOK_TIME: i32 = 40;
pub const SHOW_TRADES_CYCLE_TICKS: i32 = 40;
/// `ShowTradesToPlayer.checkExtraStartConditions` : `distanceToSqr <= 17.0`.
pub const SHOW_TRADES_DISTANCE_SQ: f64 = 17.0;
/// `SetLookAndInteract.create(EntityType.PLAYER, 4)`.
pub const LOOK_AND_INTERACT_RANGE: i32 = 4;
/// `HandDropChances` : 0.085F (vanilla) / 0.0F (objet affiché).
pub const DEFAULT_HAND_DROP_CHANCE: f32 = 0.085;
/// `GiveGiftToHero` : distances, délais et vitesse.
pub const GIFT_THROW_DISTANCE: i32 = 5;
pub const GIFT_MIN_TIME: i32 = 600;
pub const GIFT_TIME_SPAN: u32 = 6_001;
pub const GIFT_HEAD_TURN_DELAY: i64 = 20;
pub const GIFT_SPEED_MODIFIER: f32 = 0.5;
pub const GIFT_STOP_DISTANCE: i32 = 5;
/// `PlayerSensor` : joueur visible à ≤ 16 blocs.
pub const PLAYER_SENSOR_DISTANCE: f64 = 16.0;
/// `TradeWithVillager` : `INTERACT_DIST_SQR = 5`, portée d'interaction 8.
pub const TRADE_WITH_VILLAGER_DISTANCE_SQ: f64 = 5.0;
pub const VILLAGER_INTERACT_DISTANCE: i32 = 8;
/// `VillagerCalmDown.SAFE_DISTANCE_FROM_DANGER` (carré).
pub const PANIC_SAFE_DISTANCE_SQ: f64 = 36.0;
/// `AssignProfessionFromJobSite` : `closerToCenterThan(position, 2.0)`.
pub const ASSIGN_PROFESSION_DISTANCE: f64 = 2.0;
/// `GoToPotentialJobSite` : `TICKS_UNTIL_TIMEOUT = 1200`.
pub const POTENTIAL_JOB_WALK_TIMEOUT: i32 = 1200;
/// `Raid` : `SetRaidStatus`/`ResetRaidStatus` tirent 1/20 par tick.
pub const RAID_STATUS_UPDATE_MOD: u32 = 20;
/// `RingBell.BELL_RING_CHANCE` = 0.95 et `RING_BELL_FROM_DISTANCE = 3`.
pub const RING_BELL_DISTANCE: i32 = 3;
pub const RING_BELL_CHANCE: f32 = 0.95;
/// `BellBlockEntity.HEAR_BELL_RADIUS` / `updateEntities` : 32 blocs, et
/// intervalle minimal `lastRingTimestamp + 60`.
pub const BELL_HEAR_RADIUS: f64 = 32.0;
pub const BELL_RING_COOLDOWN_TICKS: i64 = 60;
/// `SetHiddenState.create(15, 3)` : `HIDE_TIMEOUT = 300` ticks, durée max
/// `15 × 20 = 300` ticks, distance d'incrément 3 blocs.
pub const HIDE_TIMEOUT_TICKS: i64 = 300;
pub const HIDE_MAX_TICKS: i32 = 300;
pub const HIDE_INCREMENT_DISTANCE: f64 = 3.0;
/// `LocateHidingPlace.create(32, 0.5F × 1.25F, 2)` (package HIDE).
pub const HIDE_LOCATE_RADIUS: f64 = 32.0;
pub const HIDE_SPEED_MODIFIER: f32 = 0.625;
pub const HIDE_STOP_DISTANCE: f64 = 2.0;
/// `LocateHidingPlace.create(24, 0.5F × 1.4F, 1)` (package RAID).
pub const RAID_HIDE_RADIUS: f64 = 24.0;
pub const RAID_HIDE_SPEED_MODIFIER: f32 = 0.7;
pub const RAID_HIDE_STOP_DISTANCE: f64 = 1.0;
/// `NearestItemSensor` : rayon XZ 32, Y 16, distance 32.
pub const WANTED_ITEM_SENSOR_XZ: f32 = 32.0;
pub const WANTED_ITEM_SENSOR_Y: f32 = 16.0;
pub const WANTED_ITEM_SENSOR_DISTANCE: f64 = 32.0;
/// `GoToWantedItem.create(0.5F, false, 4)`.
pub const GO_TO_WANTED_ITEM_DISTANCE: f64 = 4.0;
pub const GO_TO_WANTED_ITEM_SPEED: f32 = 0.5;
/// `CelebrateVillagersSurvivedRaid.tick` : 1/100 son, 1/200 feu d'artifice.
pub const CELEBRATE_SOUND_MOD: u32 = 100;
pub const CELEBRATE_FIREWORK_MOD: u32 = 200;
/// `DyeColor.getFireworkColor` (1.20.1, index = `getId()`).
pub const DYE_FIREWORK_COLORS: [i32; 16] = [
    15_790_320, 15_435_844, 12_801_229, 6_719_955, 14_602_026, 4_312_372, 14_188_952,
    4_408_131, 11_250_603, 2_651_799, 8_073_150, 2_437_522, 5_320_730, 3_887_386,
    11_743_532, 1_973_019,
];
/// `VillagerGoalPackages` : `TradeWithVillager` / `InteractWith` portée 8,
/// arrêt 2, vitesse 0.5.
pub const VILLAGER_SOCIAL_RANGE: f32 = 8.0;
pub const VILLAGER_SOCIAL_STOP_DISTANCE: f32 = 2.0;
/// `InteractWith.of(..., 8, ...)` : portée² de sélection (8 blocs), vitesse
/// 0.5 et arrêt 2.
pub const INTERACT_WITH_RANGE_SQ: f32 = 64.0;
pub const INTERACT_WITH_SPEED: f32 = 0.5;
/// `SetWalkTargetFromLookTarget.create(0.5F, 2)`.
pub const LOOK_TARGET_SPEED: f32 = 0.5;
pub const LOOK_TARGET_STOP_DISTANCE: f32 = 2.0;
/// `JumpOnBed` : 100 ticks pour rejoindre le lit, 3..=6 sauts, cooldown 5.
pub const BED_JUMP_REACH_TICKS: i32 = 100;
pub const BED_JUMP_MIN_JUMPS: u32 = 3;
pub const BED_JUMP_JUMPS_SPAN: u32 = 4;
pub const BED_JUMP_COOLDOWN: i32 = 5;
pub const BED_JUMP_SPEED: f32 = 0.5;
/// `NearestBedSensor` : rayon de recherche du POI `HOME` (48 blocs).
pub const NEAREST_BED_RANGE: f64 = 48.0;
/// `DoNothing(20, 40)` du package PLAY (30, 60 pour IDLE).
pub const PLAY_DO_NOTHING_MIN: i32 = 20;
pub const PLAY_DO_NOTHING_SPAN: u32 = 21;
/// `YieldJobSite` : `NEAREST_LIVING_ENTITIES` (rayon 16) et portée de cession.
pub const YIELD_JOB_SITE_RANGE: f32 = 16.0;

/// Activité courante (diagnostic/tests, pas de sérialisation).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VillagerActivity {
    Idle,
    Wander,
    GoToBed,
    GoToWork,
    Restock,
    Panic,
    Trade,
    /// `Activity.PRE_RAID` (`SetRaidStatus` avant la première vague).
    PreRaid,
    /// `Activity.RAID` (`SetRaidStatus` pendant le raid / victoire).
    Raid,
    /// `Activity.HIDE` (`ReactToBell` + package HIDE).
    Hide,
}

/// `net.minecraft.world.entity.schedule.Activity` réduit au sous-ensemble
/// utilisé par `Schedule.VILLAGER_DEFAULT` et `Schedule.VILLAGER_BABY`.
///
/// `MEET` correspond à la socialisation à la cloche (9 000–11 000), `PLAY`
/// au package des bébés (`VillagerGoalPackages.getPlayPackage`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VillagerSchedule {
    Work,
    Meet,
    Idle,
    Rest,
    Play,
}

impl VillagerSchedule {
    /// `Schedule.getActivityAt(dayTime % 24000)` pour `VILLAGER_DEFAULT` et
    /// `VILLAGER_BABY`.
    ///
    /// `ScheduleBuilder.build` pose une keyframe `1` à chaque transition et
    /// `0` aux mêmes instants sur les autres timelines ; `Timeline.getValueAt`
    /// renvoie la dernière keyframe ≤ temps, donc l'activité est un escalier.
    /// Avant la première transition (`0..10`) la dernière keyframe de REST
    /// vaut 1 : les villageois dorment jusqu'à `dayTime = 10`.
    pub fn at(day_time: i64, baby: bool) -> Self {
        let t = day_time.rem_euclid(DAY_LENGTH);
        if t < SCHEDULE_IDLE_START || t >= SCHEDULE_REST_START {
            return Self::Rest;
        }
        if baby {
            return match t {
                SCHEDULE_IDLE_START..SCHEDULE_BABY_PLAY_START => Self::Idle,
                SCHEDULE_BABY_PLAY_START..SCHEDULE_BABY_IDLE_START => Self::Play,
                SCHEDULE_BABY_IDLE_START..SCHEDULE_BABY_PLAY_AGAIN_START => Self::Idle,
                SCHEDULE_BABY_PLAY_AGAIN_START..SCHEDULE_REST_START => Self::Play,
                _ => Self::Rest,
            };
        }
        match t {
            SCHEDULE_IDLE_START..SCHEDULE_WORK_START => Self::Idle,
            SCHEDULE_WORK_START..SCHEDULE_MEET_START => Self::Work,
            SCHEDULE_MEET_START..SCHEDULE_EVENING_IDLE_START => Self::Meet,
            SCHEDULE_EVENING_IDLE_START..SCHEDULE_REST_START => Self::Idle,
            _ => Self::Rest,
        }
    }

    /// Nom Java de l'activité (`Activity`), pour les diagnostics.
    pub fn id(self) -> &'static str {
        match self {
            Self::Work => "work",
            Self::Meet => "meet",
            Self::Idle => "idle",
            Self::Rest => "rest",
            Self::Play => "play",
        }
    }

    /// Une activité n'est sélectionnable que si ses prérequis Vanilla sont
    /// présents : `WORK` exige un `JOB_SITE`, `MEET` un `MEETING_POINT`.
    /// `Villager.registerBrainGoals` utilise `addActivityWithConditions` ;
    /// sinon `Brain.setActiveActivityIfPossible` retombe sur `IDLE`.
    fn available(self, state: &VillagerState, baby: bool) -> Self {
        match self {
            Self::Work if state.job_site.is_none() => Self::Idle,
            Self::Meet if state.meeting.is_none() => Self::Idle,
            Self::Play if !baby => Self::Idle,
            other => other,
        }
    }
}

/// Destination de marche courante (mémoire `WALK_TARGET`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VillagerMoveGoal {
    None,
    Home,
    JobSite,
    Meeting,
    Player,
    Random,
    Flee,
    PotentialJobSite,
    Farmland,
    Bonemeal,
    /// `TradeWithVillager` / `InteractWith` (villageois à villageois).
    Socialize,
    /// `GoToWantedItem` (`NEAREST_VISIBLE_WANTED_ITEM`).
    WantedItem,
    /// `LocateHidingPlace` (package HIDE ou RAID).
    Hide,
    /// `VillagerMakeLove` (`lockGazeAndWalkToEachOther`, vitesse 0.5).
    Breeding,
    /// `SocializeAtBell` (approche 0.3, arrêt 1).
    SocializeBell,
    /// `PlayTagWithOtherKids` (poursuite 0.6, arrêt 1).
    Play,
    /// `PlayTagWithOtherKids` (fuite `LandRandomPos`, 0.6, arrêt 1).
    PlayFlee,
    /// `StrollToPoiList` (`SECONDARY_JOB_SITE`, vitesse 0.5, arrêt 1).
    SecondaryJobSite,
    /// `SetWalkTargetFromLookTarget` (vitesse 0.5, arrêt 2).
    LookTarget,
    /// `JumpOnBed` (vitesse 0.5, arrêt 0).
    BedJump,
}

/// Type de particule de villageois différée vers l'app (`HAPPY_VILLAGER`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VillagerParticleKind {
    HappyVillager,
    /// `ParticleTypes.HEART` (événement 12).
    Heart,
    /// `ParticleTypes.ANGRY_VILLAGER` (événement 13).
    AngryVillager,
}

/// Une particule concrète à émettre par l'app (position + vélocité).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VillagerParticle {
    pub kind: VillagerParticleKind,
    pub position: Vector3<f32>,
    pub velocity: Vector3<f32>,
}

/// Événement de particules émis par un helper sans accès au mob/`rng`
/// (résolu en fin de `run_brain` en particules concrètes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VillagerParticleEvent {
    /// `broadcastEntityEvent(14)` → `AbstractVillager.addParticlesAroundSelf`
    /// (5 `HAPPY_VILLAGER` autour du mob).
    HappyAroundSelf,
    /// `broadcastEntityEvent(12)` (5 `HEART`, `VillagerMakeLove`).
    HeartAroundSelf,
    /// `broadcastEntityEvent(13)` (5 `ANGRY_VILLAGER`, villageois blessé par
    /// le joueur / `setLastHurtByMob`).
    AngryAroundSelf,
    /// `levelEvent(1505, pos, data)` → `BoneMealItem.addGrowthParticles`.
    BoneMealGrowth { pos: Pos, data: i32 },
}

/// Feu d'artifice `CelebrateVillagersSurvivedRaid` en attente de création
/// (`FireworkRocketEntity` construit par l'app à partir de `Fireworks`).
#[derive(Clone, Debug, PartialEq)]
pub struct VillagerFirework {
    pub position: Vector3<f32>,
    pub fireworks: crate::minecraft_data::Fireworks,
}

/// `ShowTradesToPlayer` : état du comportement d'affichage des échanges.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShowTradesState {
    /// `INTERACTION_TARGET` (joueur à ≤ 4 blocs).
    pub interaction_target: bool,
    /// Comportement actif (`canStillUse`).
    pub active: bool,
    /// `ShowTradesToPlayer.playerItemStack` (dernier item en main observé).
    pub player_item_stack: Option<ItemStack>,
    /// `displayItems` : résultats des offres dont le coût correspond.
    pub display_items: Vec<ItemStack>,
    /// `cycleCounter`.
    pub cycle_counter: i32,
    /// `displayIndex`.
    pub display_index: usize,
    /// `lookTime`.
    pub look_time: i32,
}

/// `GiveGiftToHero` : état du comportement de cadeau au héros.
#[derive(Clone, Debug, PartialEq)]
pub struct GiveGiftToHeroState {
    /// `timeUntilNextGift` (décrémenté quand un héros est visible).
    pub time_until_next_gift: i32,
    /// `giftGivenDuringThisRun`.
    pub gift_given_during_this_run: bool,
    /// `timeSinceStart`.
    pub time_since_start: i64,
    /// Le comportement est en cours (`INTERACTION_TARGET` posé).
    pub active: bool,
}

impl Default for GiveGiftToHeroState {
    fn default() -> Self {
        Self {
            // `GiveGiftToHero.timeUntilNextGift = 600`.
            time_until_next_gift: GIFT_MIN_TIME,
            gift_given_during_this_run: false,
            time_since_start: 0,
            active: false,
        }
    }
}

/// `HarvestFarmland` : état du comportement de récolte.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HarvestFarmlandState {
    /// `aboveFarmlandPos`.
    pub above_farmland_pos: Option<Pos>,
    /// `nextOkStartTime` (horloge de jeu).
    pub next_ok_start_time: i64,
    /// `timeWorkedSoFar`.
    pub time_worked_so_far: i32,
    /// `validFarmlandAroundVillager`.
    pub valid_farmland: Vec<Pos>,
    /// Le comportement est actif.
    pub active: bool,
}

/// `UseBonemeal` : état du comportement de poudre d'os.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UseBonemealState {
    /// `cropPos`.
    pub crop_pos: Option<Pos>,
    /// `nextWorkCycleTime` (horloge de jeu).
    pub next_work_cycle_time: i64,
    /// `lastBonemealingSession` (`Mob.tickCount`).
    pub last_bonemealing_session: i64,
    /// `timeWorkedSoFar`.
    pub time_worked_so_far: i32,
    /// Le comportement est actif.
    pub active: bool,
}

/// Activité de raid choisie par `SetRaidStatus` (sous-ensemble des activités
/// `PRE_RAID` / `RAID` du Brain).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VillagerRaidActivity {
    PreRaid,
    Raid,
}

/// Mémoire de raid synchronisée depuis `RaidManager` (l'app fournit l'état du
/// raid couvrant le villageois via [`sync_app_context`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VillagerRaidMemory {
    /// Activité raid par défaut (`SetRaidStatus`), `None` = emploi du temps.
    pub activity: Option<VillagerRaidActivity>,
    /// `Raid.isVictory()` : déclenche `CelebrateVillagersSurvivedRaid`.
    pub victory: bool,
    /// `Raid.isActive() && !isOver()` : `LocateHidingPlace` du package RAID.
    pub active: bool,
}

/// État complet d'un villageois (métier + commerce + mémoire d'IA).
#[derive(Clone, Debug)]
pub struct VillagerState {
    /// Profession, niveau et XP (`minecraft_data::trades`).
    pub data: VillagerData,
    /// Graine déterministe des prix (`trades_for`).
    pub seed: u64,
    /// Offres du niveau courant, indexées comme `uses`.
    pub offers: Vec<TradeOffer>,
    /// Utilisations par offre (`MerchantOffer.uses`).
    pub uses: Vec<u32>,
    /// Compound NBT d'origine de chaque offre (`Offers.Recipes[i]`), aligné sur
    /// `offers`. `None` pour une offre générée par le moteur : l'export
    /// réutilise alors le compound brut (tags d'item, champs inconnus) au lieu
    /// de l'écraser.
    pub offer_raw: Vec<Option<Tag>>,
    /// `Villager.lastRestockGameTime` (`LastRestock`).
    pub last_restock_game_time: i64,
    /// `Villager.numberOfRestocksToday` (`RestocksToday`).
    pub number_of_restocks_today: i32,
    /// `Villager.lastRestockCheckDayTime`.
    pub last_restock_check_day_time: i64,
    /// Lit / maison réservé (`PoiType::Home`).
    pub home: Option<Pos>,
    /// Établi réservé (`PoiType::JobSite`).
    pub job_site: Option<Pos>,
    /// Cloche de village réservée (`PoiType::Meeting`), informationnelle.
    pub meeting: Option<Pos>,
    /// Centre de l'errance (position de spawn ou centre du village).
    pub anchor: Vector3<f32>,
    /// Activité du dernier tick.
    pub activity: VillagerActivity,
    /// `Brain` : activité d'emploi du temps courante (`VILLAGER_DEFAULT`).
    pub schedule: VillagerSchedule,
    /// `Brain.lastScheduleUpdate` : dernière mise à jour de l'emploi du temps.
    pub last_schedule_update: i64,
    /// Cible de marche courante (monde).
    pub target: Option<Vector3<f32>>,
    /// Ticks restants avant d'abandonner `target`.
    pub target_ticks: i32,
    /// Nature de `target` (mémoire `WALK_TARGET`).
    pub move_goal: VillagerMoveGoal,
    /// Multiplicateur de vitesse associé à `target`.
    pub target_speed: f32,
    /// Pause d'errance restante (ticks).
    pub wander_pause: i32,
    /// Nuit poussée par l'app (`world_time`).
    pub night: bool,
    /// `Level.getDayTime() % 24000`, poussé par l'app (`Schedule`).
    pub day_time: i64,
    /// Le villageois est au lit (immobile).
    pub sleeping: bool,
    /// `MemoryModuleType.LAST_WOKEN` : dernier réveil (ticks de jeu).
    pub last_woken: i64,
    /// `MemoryModuleType.LAST_SLEPT` : endormissement (`Villager.startSleeping`),
    /// `None` tant que le villageois n'a jamais dormi.
    pub last_slept: Option<i64>,
    /// `MemoryModuleType.GOLEM_DETECTED_RECENTLY` : expiration (ticks de jeu)
    /// posée par `GolemSensor.golemDetected` (600 ticks).
    pub golem_detected_until: i64,
    /// Prochaine sonde `GolemSensor` (cadence 200 ticks, `GolemSensor`).
    pub next_golem_scan: i64,
    /// `SleepInBed.nextOkStartTime` : réveil → 40 ticks avant de se rendormir.
    pub next_sleep_time: i64,
    /// Le joueur commerce avec ce villageois (`TradingPlayer` non nul).
    pub trading: bool,
    /// `MemoryModuleType.NEAREST_HOSTILE` (position), alimentée par
    /// [`assign_hostiles`] avant les ticks.
    pub hostile: Option<Vector3<f32>>,
    /// `WorkAtPoi.lastCheck`.
    pub last_work_check: i64,
    /// `MemoryModuleType.LAST_WORKED_AT_POI`.
    pub last_worked_at_poi: i64,
    /// `StrollAroundPoi` (établi) : dernier flânage.
    pub last_job_stroll: i64,
    /// `StrollToPoi` (établi) : dernière cible de marche vers l'établi.
    pub last_stroll_to_job: i64,
    /// `StrollToPoiList` : tick avant lequel on ne re-tire pas de POI
    /// secondaire (`MutableLong` Vanilla, `now > last`).
    pub last_stroll_to_secondary: i64,
    /// `StrollAroundPoi` (cloche) : dernier flânage.
    pub last_meet_stroll: i64,
    /// `Mob.ambientSoundTime` (`getAmbientSoundInterval` = 80).
    pub ambient_sound_time: i32,
    /// `AcquirePoi.JitteredLinearRetry` (un compteur par mémoire POI).
    pub next_home_scan: i64,
    pub next_job_scan: i64,
    pub next_meeting_scan: i64,
    /// Biome d'origine (informatif, utilisé par le spawn).
    pub biome: Option<String>,
    /// `VillagerData.type` Vanilla (`plains`, `desert`, `taiga`…) : détermine
    /// l'apparence. Lu à l'import, réécrit à l'export Java.
    pub villager_type: String,
    /// Potins par joueur (`Villager.gossips`) : réputation réelle utilisée par
    /// `update_special_prices` et sérialisée dans `Gossips`.
    pub gossips: GossipContainer,
    /// Joueur pris en compte pour les prix (`Villager.getPlayerReputation`).
    /// Monde natif : [`LOCAL_PLAYER_UUID`] ; monde Java : UUID importé.
    pub player_uuid: GossipTarget,
    /// `Villager.lastGossipDecayTime` (ticks de jeu).
    pub last_gossip_decay_time: i64,
    /// `Villager.lastGossipTime` (ticks de jeu).
    pub last_gossip_time: i64,
    /// Horloge de jeu locale au villageois (ticks). Sert à la décroissance
    /// quotidienne (`maybeDecayGossip`).
    pub game_time: i64,
    /// `AbstractVillager.inventory` (`SimpleContainer(8)`).
    pub inventory: Vec<ItemStack>,
    /// `Villager.updateMerchantTimer` : montée de niveau différée de 40 ticks.
    pub update_merchant_timer: i32,
    /// `Villager.increaseProfessionLevelOnUpdate`.
    pub increase_profession_level_on_update: bool,
    /// `Villager.lastTradedPlayer` : potin `TRADE` appliqué au tick suivant.
    pub last_traded_player: Option<GossipTarget>,
    /// Sons `entity.villager.*` à jouer par le mob (`yes`, `no`, `celebrate`).
    pub pending_sounds: Vec<&'static str>,
    /// Effets à appliquer au mob (régénération après montée de niveau).
    pub pending_effects: Vec<ActiveEffect>,
    /// Objets à déposer au sol (débordement d'inventaire, récoltes, cadeaux).
    pub pending_drops: Vec<ItemStack>,
    /// `GiveGiftToHero`.
    pub gift: GiveGiftToHeroState,
    /// `ShowTradesToPlayer`.
    pub show_trades: ShowTradesState,
    /// Item en main du joueur (`Player.getMainHandItem`), synchronisé par l'app.
    pub player_main_hand: ItemStack,
    /// Amplificateur de `MobEffects.HERO_OF_THE_VILLAGE` du joueur, `Some` si
    /// l'effet est actif (`Villager.updateSpecialPrices`, `GiveGiftToHero`).
    pub hero_of_the_village: Option<i32>,
    /// `HarvestFarmland`.
    pub harvest: HarvestFarmlandState,
    /// `UseBonemeal`.
    pub bonemeal: UseBonemealState,
    /// `SecondaryPoiSensor` : `SECONDARY_JOB_SITE` (terres agricoles).
    pub secondary_job_site: Vec<Pos>,
    /// `Villager.assignProfessionWhenSpawned`.
    pub assign_profession_when_spawned: bool,
    /// `MemoryModuleType.POTENTIAL_JOB_SITE` (bloc de travail réservé en
    /// attente d'assignation de profession à ≤ 2 blocs).
    pub potential_job_site: Option<Pos>,
    /// État de raid courant (synchronisé par l'app).
    pub raid: VillagerRaidMemory,
    /// `HEARD_BELL_TIME` : tick de jeu du dernier tintement entendu
    /// (`BellBlockEntity.updateEntities`). Effacé par `SetHiddenState`.
    pub heard_bell_time: Option<i64>,
    /// Compteur local de `SetHiddenState.create(15, 3)`.
    pub hide_ticks: i32,
    /// `MemoryModuleType.HIDING_PLACE` (package HIDE et RAID).
    pub hiding_place: Option<Pos>,
    /// `MemoryModuleType.NEAREST_VISIBLE_WANTED_ITEM` (position de l'entité
    /// item la plus proche visible, `NearestItemSensor`).
    pub wanted_item: Option<Vector3<f32>>,
    /// Événements de particules à résoudre en fin de tick (`broadcastEntityEvent(14)`,
    /// `levelEvent(1505)`).
    pub pending_particle_events: Vec<VillagerParticleEvent>,
    /// Particules concrètes à drainer par l'app (`ParticleKind::HappyVillager`).
    pub pending_particles: Vec<VillagerParticle>,
    /// Feux d'artifice de `CelebrateVillagersSurvivedRaid` à créer par l'app.
    pub pending_fireworks: Vec<VillagerFirework>,
    /// `Villager.foodLevel` (NBT `FoodLevel`, octet) : points de nourriture
    /// digérés hors inventaire (`Villager.eatUntilFull`/`digestFood`).
    pub food_level: i32,
    /// `MemoryModuleType.BREED_TARGET` (non persistée en NBT, sans codec
    /// Vanilla) : uid stable du partenaire de `VillagerMakeLove`.
    pub breed_target: Option<u64>,
    /// `MemoryModuleType.INTERACTION_TARGET` : uid stable de la cible
    /// d'interaction (`SocializeAtBell`, `PlayTagWithOtherKids`).
    pub interaction_target: Option<u64>,
    /// `VillagerMakeLove.birthTimestamp` : tick de naissance si le
    /// comportement est en cours (`None` = arrêté).
    pub breed_birth_time: Option<i64>,
    /// `MemoryModuleType.LOOK_TARGET` : point de visée (appliqué au yaw du
    /// mob en fin de tick d'IA).
    pub look_target: Option<Vector3<f32>>,
    /// PRNG dédié au `RunOne`/`ShufflingList` du Brain (séparé du RNG du mob
    /// comme `ShufflingList.random` en Vanilla) : choix pondérés des
    /// comportements IDLE/PLAY, `DoNothing`, tirage des sauts sur lit.
    pub behavior_rng: u32,
    /// `JumpOnBed.targetBed` : lit ciblé tant que le comportement est actif.
    pub bed_jump_target: Option<Pos>,
    /// `JumpOnBed.remainingTimeToReachBed`.
    pub bed_jump_time: i32,
    /// `JumpOnBed.remainingJumps`.
    pub bed_jump_remaining: i32,
    /// `JumpOnBed.remainingCooldownUntilNextJump`.
    pub bed_jump_cooldown: i32,
    /// `JumpControl.jump()` demandé par un comportement inter-mobs : posé
    /// dans `Mob.ai.jump` au prochain `run_brain` (après le reset du saut).
    pub jump_requested: bool,
}

impl VillagerState {
    /// Nouveau villageois de niveau 1 avec ses offres déterministes.
    pub fn new(profession: Profession, seed: u64) -> Self {
        let data = VillagerData::new(profession);
        let offers = trades_for_type(profession, data.level, seed, DEFAULT_VILLAGER_TYPE);
        let uses = vec![0; offers.len()];
        let offer_raw = vec![None; offers.len()];
        Self {
            data,
            seed,
            offers,
            uses,
            offer_raw,
            last_restock_game_time: 0,
            number_of_restocks_today: 0,
            last_restock_check_day_time: 0,
            home: None,
            job_site: None,
            meeting: None,
            anchor: Vector3::new(0.0, 0.0, 0.0),
            activity: VillagerActivity::Idle,
            schedule: VillagerSchedule::Idle,
            last_schedule_update: -9_999,
            target: None,
            target_ticks: 0,
            move_goal: VillagerMoveGoal::None,
            target_speed: ACTIVITY_SPEED_MODIFIER,
            wander_pause: 0,
            night: false,
            day_time: 0,
            sleeping: false,
            last_woken: 0,
            last_slept: None,
            golem_detected_until: 0,
            next_golem_scan: 0,
            next_sleep_time: 0,
            trading: false,
            hostile: None,
            last_work_check: 0,
            last_worked_at_poi: 0,
            last_job_stroll: 0,
            last_stroll_to_job: 0,
            last_stroll_to_secondary: 0,
            last_meet_stroll: 0,
            ambient_sound_time: 0,
            next_home_scan: 0,
            next_job_scan: 0,
            next_meeting_scan: 0,
            biome: None,
            villager_type: DEFAULT_VILLAGER_TYPE.to_string(),
            gossips: GossipContainer::new(),
            player_uuid: LOCAL_PLAYER_UUID,
            last_gossip_decay_time: 0,
            last_gossip_time: 0,
            game_time: 0,
            inventory: vec![ItemStack::EMPTY; VILLAGER_INVENTORY_SIZE],
            update_merchant_timer: 0,
            increase_profession_level_on_update: false,
            last_traded_player: None,
            pending_sounds: Vec::new(),
            pending_effects: Vec::new(),
            pending_drops: Vec::new(),
            gift: GiveGiftToHeroState::default(),
            show_trades: ShowTradesState::default(),
            player_main_hand: ItemStack::EMPTY,
            hero_of_the_village: None,
            harvest: HarvestFarmlandState::default(),
            bonemeal: UseBonemealState::default(),
            secondary_job_site: Vec::new(),
            assign_profession_when_spawned: false,
            potential_job_site: None,
            raid: VillagerRaidMemory::default(),
            heard_bell_time: None,
            hide_ticks: 0,
            hiding_place: None,
            wanted_item: None,
            pending_particle_events: Vec::new(),
            pending_particles: Vec::new(),
            pending_fireworks: Vec::new(),
            food_level: 0,
            breed_target: None,
            breed_birth_time: None,
            interaction_target: None,
            look_target: None,
            behavior_rng: (seed as u32) ^ 0x9E37_79B9,
            bed_jump_target: None,
            bed_jump_time: 0,
            bed_jump_remaining: 0,
            bed_jump_cooldown: 0,
            jump_requested: false,
        }
    }

    /// Drains les particules `HAPPY_VILLAGER` résolues ce tick (app).
    pub fn take_pending_particles(&mut self) -> Vec<VillagerParticle> {
        std::mem::take(&mut self.pending_particles)
    }

    /// Drains les feux d'artifice de célébration de raid (app).
    pub fn take_pending_fireworks(&mut self) -> Vec<VillagerFirework> {
        std::mem::take(&mut self.pending_fireworks)
    }

    /// `wantsToPickUp(ItemStack)` : objets acceptés par l'inventaire
    /// villageois (`WANTED_ITEMS` + `requestedItems` du métier) et place
    /// disponible dans `SimpleContainer`.
    pub fn wants_to_pick_up(&self, stack: ItemStack) -> bool {
        if stack.is_empty() {
            return false;
        }
        let Some(name) = crate::container::furnace::stack_name(stack) else {
            return false;
        };
        let wanted = WANTED_ITEMS.contains(&name) || self
            .profession()
            .requested_items()
            .contains(&name);
        wanted && self.can_add_item(stack)
    }

    /// `SimpleContainer.canAddItem`.
    pub fn can_add_item(&self, stack: ItemStack) -> bool {
        if stack.is_empty() {
            return true;
        }
        let max = stack.max_stack().max(1);
        self.inventory.iter().any(|slot| {
            slot.is_empty() || (slot.same_kind(stack) && slot.count < max)
        })
    }

    /// `SimpleContainer.addItem` : remplit d'abord les piles existantes du
    /// même type, puis les emplacements vides ; retourne le reliquat.
    pub fn add_item(&mut self, stack: ItemStack) -> ItemStack {
        if stack.is_empty() {
            return ItemStack::EMPTY;
        }
        let max = stack.max_stack().max(1);
        let mut remaining = stack;
        for slot in self.inventory.iter_mut() {
            if remaining.is_empty() {
                break;
            }
            if !slot.is_empty() && slot.same_kind(remaining) && slot.count < max {
                let moved = (max - slot.count).min(remaining.count);
                slot.count += moved;
                remaining.count -= moved;
            }
        }
        for slot in self.inventory.iter_mut() {
            if remaining.is_empty() {
                break;
            }
            if slot.is_empty() {
                let moved = remaining.count.min(max);
                *slot = ItemStack {
                    count: moved,
                    ..remaining
                };
                remaining.count -= moved;
            }
        }
        if remaining.count == 0 {
            ItemStack::EMPTY
        } else {
            remaining
        }
    }

    /// `SimpleContainer.removeItemType` : retire jusqu'à `count` exemplaires
    /// en parcourant les slots de la fin vers le début.
    pub fn remove_item_type(&mut self, name: &str, count: i32) -> i32 {
        let mut removed = 0i32;
        if count <= 0 {
            return 0;
        }
        for slot in self.inventory.iter_mut().rev() {
            if removed >= count {
                break;
            }
            if !stack_is_named(*slot, name) {
                continue;
            }
            let take = (count - removed).min(slot.count as i32);
            slot.count -= take as u8;
            removed += take;
            if slot.count == 0 {
                *slot = ItemStack::EMPTY;
            }
        }
        removed
    }

    /// `SimpleContainer.countItem`.
    pub fn count_item(&self, name: &str) -> i32 {
        self.inventory
            .iter()
            .filter(|slot| stack_is_named(**slot, name))
            .map(|slot| slot.count as i32)
            .sum()
    }

    /// `Villager.wantsToPickUp` + `InventoryCarrier.pickUpItem` : range la
    /// pile (ou partie) dans l'inventaire ; renvoie le reliquat non rangé.
    pub fn pick_up_item(&mut self, stack: ItemStack) -> ItemStack {
        if !self.wants_to_pick_up(stack) {
            return stack;
        }
        self.add_item(stack)
    }

    /// `Villager.spawnAtLocation(ItemStack, offset)` : met la pile en attente
    /// de dépôt au sol (vidée par le tick de l'IA/app).
    pub fn spawn_at_location(&mut self, stack: ItemStack) {
        if !stack.is_empty() {
            self.pending_drops.push(stack);
        }
    }

    /// `Villager.countFoodPointsInInventory`.
    pub fn count_food_points_in_inventory(&self) -> i32 {
        FOOD_POINTS
            .iter()
            .map(|(name, points)| self.count_item(name) * points)
            .sum()
    }

    /// `Villager.hasExcessFood` : ≥ 24 points de nourriture.
    pub fn has_excess_food(&self) -> bool {
        self.count_food_points_in_inventory() >= 24
    }

    /// `Villager.wantsMoreFood` : < 12 points de nourriture.
    pub fn wants_more_food(&self) -> bool {
        self.count_food_points_in_inventory() < BREEDING_FOOD_THRESHOLD
    }

    /// `Villager.canBreed` : `foodLevel + countFoodPointsInInventory() >= 12`
    /// et pas endormi (l'âge/cooldown est porté par `Mob::get_age() == 0`).
    pub fn can_breed_food(&self) -> bool {
        self.food_level + self.count_food_points_in_inventory()
            >= BREEDING_FOOD_THRESHOLD
            && !self.sleeping
    }

    /// `Villager.eatUntilFull` : puise dans l'inventaire (ordre des slots,
    /// nombre d'exemplaires) jusqu'à `foodLevel >= 12` ;
    /// `FOOD_POINTS` = pain 4, pomme de terre/carotte/betterave 1.
    pub fn eat_until_full(&mut self) {
        if self.food_level >= BREEDING_FOOD_THRESHOLD
            || self.count_food_points_in_inventory() == 0
        {
            return;
        }
        for i in 0..self.inventory.len() {
            let stack = self.inventory[i];
            if stack.is_empty() {
                continue;
            }
            let Some(name) = crate::container::furnace::stack_name(stack) else {
                continue;
            };
            let Some(points) = FOOD_POINTS
                .iter()
                .find_map(|&(food, p)| (food == name).then_some(p))
            else {
                continue;
            };
            let count = i32::from(stack.count);
            for _ in 0..count {
                self.food_level += points;
                let slot = &mut self.inventory[i];
                slot.count = slot.count.saturating_sub(1);
                if slot.count == 0 {
                    *slot = ItemStack::EMPTY;
                }
                if self.food_level >= BREEDING_FOOD_THRESHOLD {
                    return;
                }
            }
        }
    }

    /// `Villager.digestFood(food)` : retranche `food` du niveau de nourriture.
    pub fn digest_food(&mut self, food: i32) {
        self.food_level -= food;
    }

    /// `Villager.eatAndDigestFood` : mange jusqu'à satiété puis digère 12
    /// points (appelé par les deux parents à la naissance, même si aucun lit
    /// n'est disponible).
    pub fn eat_and_digest_food(&mut self) {
        self.eat_until_full();
        self.digest_food(BREEDING_FOOD_THRESHOLD);
    }

    /// `Villager.hasFarmSeeds` : au moins une graine plantable.
    pub fn has_farm_seeds(&self) -> bool {
        self.inventory
            .iter()
            .any(|slot| {
                !slot.is_empty()
                    && crate::container::furnace::stack_name(*slot)
                        .is_some_and(|name| VILLAGER_PLANTABLE_SEEDS.contains(&name))
            })
    }

    /// `Villager.setVillagerData` : un changement de métier remet `offers` à
    /// `null` → `updateTrades` régénère les offres du niveau courant.
    pub fn set_profession(&mut self, profession: Profession) {
        if self.data.profession == profession {
            return;
        }
        self.data.profession = profession;
        // `Villager.setVillagerData` : `offers = null` → `getOffers` régénère
        // les offres du niveau courant. `refreshBrain` (`copyWithoutBehaviors`)
        // conserve les mémoires (`WALK_TARGET`, etc.).
        self.offers = trades_for_type(
            profession,
            self.data.level,
            self.seed,
            &self.villager_type,
        );
        self.uses = vec![0; self.offers.len()];
        self.offer_raw = vec![None; self.offers.len()];
    }

    /// `Villager.playCelebrateSound` (`entity.villager.celebrate`).
    pub fn play_celebrate_sound(&mut self) {
        self.pending_sounds.push("entity.villager.celebrate");
    }

    /// `AbstractVillager.notifyTradeUpdated(ItemStack)` : joue
    /// `entity.villager.yes` (résultat présent) ou `entity.villager.no`,
    /// espacé de `ambientSoundInterval - 20` ticks.
    pub fn notify_trade_updated(&mut self, result_present: bool) {
        if self.ambient_sound_time > -AMBIENT_SOUND_INTERVAL + 20 {
            self.ambient_sound_time = -AMBIENT_SOUND_INTERVAL;
            self.pending_sounds.push(if result_present {
                "entity.villager.yes"
            } else {
                "entity.villager.no"
            });
        }
    }

    /// `Villager.customServerAiStep` (partie commerce) : décompte
    /// `updateMerchantTimer`, monte le niveau à échéance puis applique
    /// Régénération 200 ticks ; consomme `lastTradedPlayer` (potin `TRADE`).
    pub fn tick_merchant(&mut self) {
        if !self.trading && self.update_merchant_timer > 0 {
            self.update_merchant_timer -= 1;
            if self.update_merchant_timer <= 0 {
                if self.increase_profession_level_on_update {
                    let _ = self.level_up();
                    self.increase_profession_level_on_update = false;
                }
                self.pending_effects.push(ActiveEffect {
                    id: "minecraft:regeneration".to_string(),
                    amplifier: 0,
                    duration: MERCHANT_LEVEL_UP_REGEN_TICKS,
                    ambient: false,
                    show_particles: true,
                    show_icon: true,
                });
            }
        }
        if let Some(player) = self.last_traded_player.take() {
            self.on_reputation_event(ReputationEvent::Trade, player);
            // `Villager.customServerAiStep` : `broadcastEntityEvent(this, 14)`
            // → `HAPPY_VILLAGER`.
            self.pending_particle_events
                .push(VillagerParticleEvent::HappyAroundSelf);
        }
    }

    /// `Villager.shouldIncreaseLevel`.
    pub fn should_increase_level(&self) -> bool {
        VillagerData::xp_to_next_level(self.data.level)
            .is_some_and(|threshold| self.data.xp >= threshold)
    }

    /// `Villager.playWorkSound` + `useWorkstation` de `WorkAtComposter`
    /// (fermier) : pain puis compostage lorsque l'établi est un composteur.
    pub fn use_workstation(&mut self, world: &mut World, rng: &mut u32) {
        if self.profession() != Profession::Farmer {
            return;
        }
        let Some(job) = self.job_site else {
            return;
        };
        let state = world.get_state_world(job.x, job.y, job.z);
        let name = crate::minecraft_data::block_name(crate::world::block::block_of_state(state));
        if name != "composter" {
            return;
        }
        self.make_bread();
        self.compost_items(world, rng, job, state);
    }

    /// `WorkAtComposter.makeBread` : si pain ≤ 36, convertit jusqu'à 3 fois
    /// (3 blé → 1 pain) ; le surplus est lâché au sol (`spawnAtLocation`).
    pub fn make_bread(&mut self) {
        if self.count_item("bread") > COMPOSTER_BREAD_LIMIT {
            return;
        }
        let wheat = self.count_item("wheat");
        let breads = BREAD_MAX_CRAFTS.min(wheat / BREAD_WHEAT_COST);
        if breads == 0 {
            return;
        }
        self.remove_item_type("wheat", breads * BREAD_WHEAT_COST);
        let stack = named_stack("bread", breads as u8);
        let remainder = self.add_item(stack);
        if !remainder.is_empty() {
            self.spawn_at_location(remainder);
        }
    }

    /// `WorkAtComposter.compostItems` : vide d'abord le composteur prêt
    /// (niveau 8 → 0 + bone meal au sol), puis insère jusqu'à 20 graines
    /// (`WHEAT_SEEDS`/`BEETROOT_SEEDS`) en respectant la formule Vanilla
    /// `min(min(k1 - 10, i), j1)` et s'arrête au niveau 7. Un unique
    /// `levelEvent(1500)` est émis dans `World::pending_composter_fills`.
    pub fn compost_items(
        &mut self,
        world: &mut World,
        rng: &mut u32,
        job: Pos,
        initial_state: u16,
    ) {
        let mut block_state = initial_state;
        if crate::world::block::composter::level(block_state) == Some(COMPOSTER_READY_LEVEL) {
            if crate::world::block::composter::harvest(world, (job.x, job.y, job.z)) {
                self.spawn_at_location(named_stack("bone_meal", 1));
                self.pending_sounds.push("block.composter.empty");
            }
            // `compostItems` réaffecte `p_24796_` au résultat d'`extractProduce`
            // (niveau 0) : le `levelEvent(1500)` compare à cet état.
            block_state = world.get_state_world(job.x, job.y, job.z);
        }
        let baseline_state = block_state;

        let mut budget = COMPOSTER_MAX_INSERTIONS;
        let mut counts = [0i32; COMPOSTABLE_ITEMS.len()];
        let size = self.inventory.len();
        let mut final_state = block_state;

        'outer: for l in (0..size).rev() {
            // `for (int l = k - 1; l >= 0 && i > 0; --l)` : `i` est le budget.
            if budget <= 0 {
                break;
            }
            let stack = self.inventory[l];
            if stack.is_empty() {
                continue;
            }
            let Some(name) = crate::container::furnace::stack_name(stack) else {
                continue;
            };
            let Some(item_index) = COMPOSTABLE_ITEMS.iter().position(|n| *n == name) else {
                continue;
            };
            let count = stack.count as i32;
            let total = counts[item_index] + count;
            counts[item_index] = total;
            let insert = ((total - COMPOSTER_SEED_THRESHOLD).min(budget)).min(count);
            if insert > 0 {
                budget -= insert;
                for _ in 0..insert {
                    let use_result = crate::world::block::composter::use_item(
                        world,
                        (job.x, job.y, job.z),
                        name,
                        rng,
                    );
                    if matches!(
                        use_result,
                        crate::world::block::composter::ComposterUse::Consumed { .. }
                    ) {
                        let slot = &mut self.inventory[l];
                        slot.count = slot.count.saturating_sub(1);
                        if slot.count == 0 {
                            *slot = ItemStack::EMPTY;
                        }
                    }
                    final_state = world.get_state_world(job.x, job.y, job.z);
                    if crate::world::block::composter::level(final_state)
                        == Some(COMPOSTER_MAX_LEVEL)
                    {
                        world.pending_composter_fills.push((
                            (job.x, job.y, job.z),
                            final_state != baseline_state,
                        ));
                        return;
                    }
                    if matches!(
                        use_result,
                        crate::world::block::composter::ComposterUse::Pass
                    ) {
                        break 'outer;
                    }
                }
            }
        }
        world
            .pending_composter_fills
            .push(((job.x, job.y, job.z), final_state != baseline_state));
    }

    /// Villageois issu de la guérison d'un zombie
    /// (`ZombieVillager.finishConversion`) : profession/type/niveau/XP
    /// conservés, potins du zombie transférés puis événement
    /// `ZOMBIE_VILLAGER_CURED` appliqué au joueur guérisseur.
    ///
    /// `from_conversion` ne reçoit pas le compound `Offers` du zombie : les
    /// offres sont régénérées de façon déterministe (profession/niveau/graine).
    /// Le zombie conserve son `Offers` brut jusqu'à l'export, et le villageois
    /// final les réécrit depuis son état (`offer_raw`).
    pub fn from_conversion(
        profession: Profession,
        villager_type: &str,
        level: u8,
        villager_xp: i32,
        gossips: Option<&Tag>,
        starter: Option<GossipTarget>,
        seed: u64,
    ) -> Self {
        let mut state = VillagerState::new(profession, seed);
        state.villager_type = villager_type.to_string();
        state.data.level = level.clamp(1, crate::minecraft_data::MAX_VILLAGER_LEVEL as u8);
        state.data.xp = villager_xp.max(0) as u32;
        state.offers = trades_for_type(profession, state.data.level, seed, &state.villager_type);
        state.uses = vec![0; state.offers.len()];
        state.offer_raw = vec![None; state.offers.len()];
        if let Some(tag) = gossips {
            state.gossips.update(tag);
        }
        if let Some(player) = starter {
            state.set_player_uuid(player);
            state.on_reputation_event(ReputationEvent::ZombieVillagerCured, player);
        }
        state
    }

    pub fn profession(&self) -> Profession {
        self.data.profession
    }

    pub fn level(&self) -> u8 {
        self.data.level
    }

    pub fn xp(&self) -> u32 {
        self.data.xp
    }

    /// Offres du niveau courant (recopiées depuis `minecraft_data`).
    pub fn offers(&self) -> &[TradeOffer] {
        &self.offers
    }

    /// `AbstractVillager.readAdditionalSaveData` : remplace entièrement les
    /// offres par `Offers.Recipes` (aucune fusion avec une génération
    /// antérieure). Chaque compound d'origine est conservé pour l'export.
    pub fn load_offers_nbt(&mut self, offers: &Tag) {
        self.offers.clear();
        self.uses.clear();
        self.offer_raw.clear();
        for entry in parse_merchant_offers(offers) {
            self.offers.push(entry.offer);
            self.uses.push(entry.uses);
            self.offer_raw.push(Some(entry.raw));
        }
    }

    /// Utilisations restantes de l'offre `index` (`max_uses - uses`).
    pub fn remaining_uses(&self, index: usize) -> u32 {
        self.offers
            .get(index)
            .zip(self.uses.get(index))
            .map(|(offer, used)| offer.max_uses.saturating_sub(*used))
            .unwrap_or(0)
    }

    /// Offres encore disponibles (index + offre), sans allocation.
    pub fn available_offers(&self) -> impl Iterator<Item = (usize, &TradeOffer)> {
        self.offers
            .iter()
            .enumerate()
            .filter(move |(i, _)| self.remaining_uses(*i) > 0)
    }

    /// `Villager.restock` : met à jour la demande, remet les utilisations à
    /// zéro, mémorise `lastRestockGameTime` et incrémente le quota du jour.
    pub fn restock(&mut self) {
        self.restock_at(self.game_time);
    }

    /// [`VillagerState::restock`] avec l'horloge de jeu fournie par l'app.
    pub fn restock_at(&mut self, game_time: i64) {
        for (offer, used) in self.offers.iter_mut().zip(self.uses.iter()) {
            offer.update_demand(*used);
        }
        for used in &mut self.uses {
            *used = 0;
        }
        self.last_restock_game_time = game_time;
        self.number_of_restocks_today += 1;
    }

    /// `Villager.needsToRestock` : au moins une offre est épuisée.
    pub fn needs_to_restock(&self) -> bool {
        self.offers
            .iter()
            .enumerate()
            .any(|(i, _)| self.remaining_uses(i) == 0)
    }

    /// `Villager.allowedToRestock` : premier restock du jour, ou second après
    /// 2400 ticks.
    fn allowed_to_restock(&self, game_time: i64) -> bool {
        self.number_of_restocks_today == 0
            || (self.number_of_restocks_today < 2
                && game_time > self.last_restock_game_time + 2_400)
    }

    /// `Villager.shouldRestock` : réinitialise le quota au changement de jour
    /// ou après 12000 ticks, puis exige `allowedToRestock && needsToRestock`.
    pub fn should_restock(&mut self, day_time: i64, game_time: i64) -> bool {
        let mut reset = game_time > self.last_restock_game_time + 12_000;
        if self.last_restock_check_day_time > 0 {
            let previous_day = self.last_restock_check_day_time / DAY_LENGTH;
            let current_day = day_time / DAY_LENGTH;
            reset |= current_day > previous_day;
        }
        self.last_restock_check_day_time = day_time;
        if reset {
            self.last_restock_game_time = game_time;
            self.reset_number_of_restocks();
        }
        self.allowed_to_restock(game_time) && self.needs_to_restock()
    }

    /// `Villager.resetNumberOfRestocks` → `catchUpDemand`.
    fn reset_number_of_restocks(&mut self) {
        self.catch_up_demand();
        self.number_of_restocks_today = 0;
    }

    /// `Villager.catchUpDemand` : rattrape jusqu'à 2 restocks manqués.
    fn catch_up_demand(&mut self) {
        let pending = 2 - self.number_of_restocks_today;
        if pending > 0 {
            for used in &mut self.uses {
                *used = 0;
            }
        }
        for _ in 0..pending.max(0) {
            for (offer, used) in self.offers.iter_mut().zip(self.uses.iter()) {
                offer.update_demand(*used);
            }
        }
    }

    /// `Villager.getPlayerReputation` : réputation pondérée du joueur, tous
    /// potins confondus.
    pub fn get_player_reputation(&self, player: GossipTarget) -> i32 {
        self.gossips.get_total_reputation(&player)
    }

    /// Réputation du joueur courant (`player_uuid`).
    pub fn current_player_reputation(&self) -> i32 {
        self.get_player_reputation(self.player_uuid)
    }

    /// Change le joueur de référence (interaction, import Java).
    pub fn set_player_uuid(&mut self, player: GossipTarget) {
        self.player_uuid = player;
    }

    /// `Villager.onReputationEventFrom` : ajoute les potins de l'événement.
    pub fn on_reputation_event(&mut self, event: ReputationEvent, player: GossipTarget) {
        match event {
            ReputationEvent::ZombieVillagerCured => {
                self.gossips.add(
                    player,
                    GossipType::MajorPositive,
                    REPUTATION_CHANGE_PER_EVERLASTING_MEMORY,
                );
                self.gossips.add(
                    player,
                    GossipType::MinorPositive,
                    REPUTATION_CHANGE_PER_EVENT,
                );
            }
            ReputationEvent::Trade => {
                self.gossips
                    .add(player, GossipType::Trading, REPUTATION_CHANGE_PER_TRADE);
            }
            ReputationEvent::VillagerHurt => {
                self.gossips.add(
                    player,
                    GossipType::MinorNegative,
                    REPUTATION_CHANGE_PER_EVENT,
                );
            }
            ReputationEvent::VillagerKilled => {
                self.gossips.add(
                    player,
                    GossipType::MajorNegative,
                    REPUTATION_CHANGE_PER_EVENT,
                );
            }
            // `Villager.onReputationEventFrom` n'ajoute aucun potin pour
            // `GOLEM_KILLED` (le golem a son propre handler).
            ReputationEvent::GolemKilled => {}
        }
    }

    /// `Villager.maybeDecayGossip` : une décroissance par 24000 ticks.
    pub fn maybe_decay_gossip(&mut self) {
        if self.last_gossip_decay_time == 0 {
            self.last_gossip_decay_time = self.game_time;
        } else if self.game_time >= self.last_gossip_decay_time + GOSSIP_DECAY_TICKS {
            self.gossips.decay();
            self.last_gossip_decay_time = self.game_time;
        }
    }

    /// `Villager.wantsToSpawnGolem(gameTime)` : conditions de sommeil
    /// (`golemSpawnConditionsMet` : `gameTime - LAST_SLEPT < 24000`) et pas
    /// de golem détecté récemment (`GolemSensor`, mémoire 600 ticks).
    pub fn wants_to_spawn_golem(&self) -> bool {
        let Some(last_slept) = self.last_slept else {
            return false;
        };
        if !(self.game_time - last_slept < GOLEM_SLEEP_MEMORY_TICKS) {
            return false;
        }
        self.game_time >= self.golem_detected_until
    }

    /// `GolemSensor.golemDetected` : mémoire `GOLEM_DETECTED_RECENTLY` de 600
    /// ticks (`setMemoryWithExpiry`).
    pub fn mark_golem_detected(&mut self) {
        self.golem_detected_until = self.game_time + GOLEM_DETECTED_MEMORY_TICKS;
    }

    /// `GolemSensor.tick` (cadence 200 ticks) avec le test
    /// `checkForNearbyGolem` : dès qu'un golem de fer est dans la boîte
    /// gonflée `(16, 16, 16)` de la `NearestLivingEntitySensor`, la mémoire
    /// `GOLEM_DETECTED_RECENTLY` est rafraîchie.
    pub fn tick_golem_sensor(&mut self, position: Vector3<f32>, golems: &[Vector3<f32>]) {
        if self.game_time < self.next_golem_scan {
            return;
        }
        self.next_golem_scan = self.game_time + GOLEM_SENSOR_SCAN_RATE;
        let seen = golems.iter().any(|g| {
            (g.x - position.x).abs() <= 16.0
                && (g.y - position.y).abs() <= 16.0
                && (g.z - position.z).abs() <= 16.0
        });
        if seen {
            self.mark_golem_detected();
        }
    }

    /// Avance l'horloge locale d'un tick et applique la décroissance.
    pub fn tick_gossip(&mut self) {
        self.game_time = self.game_time.saturating_add(1);
        self.maybe_decay_gossip();
    }

    /// `Villager.gossip` : partage jusqu'à 10 potins avec `other`, au plus
    /// toutes les 1200 ticks pour les deux villageois.
    pub fn gossip(&mut self, other: &mut VillagerState, rng: &mut u32, game_time: i64) {
        let self_ready = game_time < self.last_gossip_time
            || game_time >= self.last_gossip_time + GOSSIP_TRANSFER_COOLDOWN_TICKS;
        let other_ready = game_time < other.last_gossip_time
            || game_time >= other.last_gossip_time + GOSSIP_TRANSFER_COOLDOWN_TICKS;
        if self_ready && other_ready {
            self.gossips
                .transfer_from(&other.gossips, rng, GOSSIP_TRANSFER_COUNT);
            self.last_gossip_time = game_time;
            other.last_gossip_time = game_time;
        }
    }

    /// `Villager.updateSpecialPrices` : la réputation accorde une remise de
    /// `floor(reputation * priceMultiplier)` par offre, et
    /// `MobEffects.HERO_OF_THE_VILLAGE` une remise supplémentaire de
    /// `max(floor((0.3 + 0.0625 × amplifier) × baseCostA.count), 1)`.
    pub fn update_special_prices(&mut self) {
        let reputation = self.current_player_reputation();
        if reputation != 0 {
            for offer in &mut self.offers {
                let discount = (reputation as f32 * offer.price_multiplier).floor() as i32;
                offer.add_special_price(-discount);
            }
        }
        if let Some(amplifier) = self.hero_of_the_village {
            let factor = 0.3_f64 + 0.0625_f64 * amplifier as f64;
            for offer in &mut self.offers {
                let base = offer.buy.count as i32;
                let discount = (factor * base as f64).floor() as i32;
                offer.add_special_price(-discount.max(1));
            }
        }
    }

    /// `Villager.resetSpecialPrices` (fin du commerce) : efface les remises.
    pub fn reset_special_prices(&mut self) {
        for offer in &mut self.offers {
            offer.reset_special_price();
        }
    }

    /// Monte d'un niveau si l'XP cumulée suffit, puis ajoute les offres du
    /// nouveau niveau (`Villager.increaseMerchantCareer` → `updateTrades`).
    /// Les utilisations déjà consommées sont conservées (`resetUses` n'est
    /// appelé qu'au restock). Retourne `true` si le niveau a changé.
    pub fn level_up(&mut self) -> bool {
        if !self.data.level_up() {
            return false;
        }
        // `Villager.updateTrades` ajoute **seulement** les offres du nouveau
        // niveau aux offres existantes (une offre Java importée n'est jamais
        // remplacée par une offre régénérée).
        let added = trades_added_at_level(
            self.data.profession,
            self.data.level,
            self.seed,
            &self.villager_type,
        );
        let count = added.len();
        self.offers.extend(added);
        self.uses.extend(std::iter::repeat(0).take(count));
        self.offer_raw.extend(std::iter::repeat(None).take(count));
        true
    }

    /// `AbstractVillager.notifyTrade` + `Villager.rewardTradeXp` : consomme
    /// une utilisation, crédite l'XP de `TradeOffer::xp`, mémorise
    /// `lastTradedPlayer` (potin `TRADE` au tick suivant), arme
    /// `updateMerchantTimer = 40` si le seuil de niveau est atteint, et remet
    /// `ambientSoundTime` à `-getAmbientSoundInterval()`. Retourne les gains
    /// d'XP (`Some(xp)`) ou `None` si l'offre est épuisée / hors bornes.
    pub fn apply_trade(&mut self, index: usize) -> Option<u32> {
        let offer = *self.offers.get(index)?;
        if self.remaining_uses(index) == 0 {
            return None;
        }
        self.uses[index] = self.uses[index].saturating_add(1);
        // `AbstractVillager.notifyTradeUpdated` (résultat valide → yes, au plus
        // une fois par intervalle d'ambiance moins 20 ticks).
        self.notify_trade_updated(true);
        // `AbstractVillager.notifyTrade` : `ambientSoundTime = -getAmbientSoundInterval()`.
        self.ambient_sound_time = -AMBIENT_SOUND_INTERVAL;
        // `Villager.rewardTradeXp`.
        self.data.xp = self.data.xp.saturating_add(offer.xp);
        self.last_traded_player = Some(self.player_uuid);
        if self.should_increase_level() {
            self.update_merchant_timer = MERCHANT_LEVEL_UP_DELAY;
            self.increase_profession_level_on_update = true;
        }
        Some(offer.xp)
    }

    /// `Villager.shouldRestock` + `restock` en une passe (utilisé par l'app
    /// hors tick).
    pub fn restock_if_needed(&mut self, day_time: i64, game_time: i64) -> bool {
        if self.should_restock(day_time, game_time) {
            self.restock_at(game_time);
            true
        } else {
            false
        }
    }
}

/// Réserve le lit / l'établi / la cloche les plus proches encore libres dans
/// `AcquirePoi.SCAN_RANGE` (48 blocs). Retourne le nombre de nouvelles
/// réservations. Les erreurs POI sont silencieuses (position inconnue, plus de
/// ticket, hors portée) : le villageois garde `None` et réessaiera via
/// [`acquire_missing_pois`].
pub fn acquire_pois(state: &mut VillagerState, from: Pos, poi: &mut PoiManager) -> usize {
    let mut acquired = 0;
    let had_home = state.home.is_some();
    let had_meeting = state.meeting.is_some();
    // `VillagerProfession.NITWIT` : `heldJobSite`/`acquirableJobSite` valent
    // `PoiType.NONE`, donc aucun établi.
    let wants_job = state.profession() != Profession::Nitwit;
    let mut claim = |current: &mut Option<Pos>, kind: PoiType, poi: &mut PoiManager| {
        if current.is_some() {
            return;
        }
        if let Some(record) = poi.nearest_free_within(from, kind, POI_SCAN_RANGE).copied() {
            if poi.reserve(record.pos).is_ok() {
                *current = Some(record.pos);
            }
        }
    };
    claim(&mut state.home, PoiType::Home, poi);
    if wants_job {
        if state.profession() == Profession::None {
            claim(&mut state.potential_job_site, PoiType::JobSite, poi);
        } else {
            claim(&mut state.job_site, PoiType::JobSite, poi);
        }
    }
    claim(&mut state.meeting, PoiType::Meeting, poi);
    if state.home.is_some() {
        acquired += 1;
    }
    if state.job_site.is_some() || state.potential_job_site.is_some() {
        acquired += 1;
    }
    if state.meeting.is_some() {
        acquired += 1;
    }
    // `VillageBoundRandomStroll` s'ancre sur la cloche du village ; le moteur
    // n'a pas de `VillageManager`, la cloche sert de centre d'errance.
    if let Some(meeting) = state.meeting {
        state.anchor.x = meeting.x as f32 + 0.5;
        state.anchor.z = meeting.z as f32 + 0.5;
    }
    // `AcquirePoi` HOME/MEETING : `Optional.of((byte)14)` → entité heureuse.
    if (!had_home && state.home.is_some()) || (!had_meeting && state.meeting.is_some()) {
        state
            .pending_particle_events
            .push(VillagerParticleEvent::HappyAroundSelf);
    }
    acquired
}

/// Libère les réservations POI du villageois (désépawn, mort, conversion).
/// Les tickets déjà libres sont ignorés ; retourne le nombre libéré.
pub fn release_pois(state: &mut VillagerState, poi: &mut PoiManager) -> usize {
    let mut released = 0;
    for slot in [
        &mut state.home,
        &mut state.job_site,
        &mut state.potential_job_site,
        &mut state.meeting,
    ] {
        if let Some(pos) = slot.take() {
            if !matches!(poi.release(pos), Err(PoiError::UnknownPoi(_))) {
                released += 1;
            }
        }
    }
    released
}

/// Position bloc d'une position monde (pieds).
pub fn block_pos(pos: Vector3<f32>) -> Pos {
    Pos::new(
        pos.x.floor() as i32,
        pos.y.floor() as i32,
        pos.z.floor() as i32,
    )
}

fn pos_vec(pos: Pos) -> Vector3<f32> {
    // Centre du bloc, à la hauteur des pieds.
    Vector3::new(pos.x as f32 + 0.5, pos.y as f32, pos.z as f32 + 0.5)
}

/// Pile d'item pur par nom court (piles vides si l'item est inconnu).
fn named_stack(name: &str, count: u8) -> ItemStack {
    crate::minecraft_data::item_id_u16(name)
        .map(|id| ItemStack::new_item(id, count))
        .unwrap_or(ItemStack::EMPTY)
}

/// Vrai si `stack` porte l'item `name` (item pur ou bloc homonyme).
fn stack_is_named(stack: ItemStack, name: &str) -> bool {
    !stack.is_empty() && crate::container::furnace::stack_name(stack) == Some(name)
}

impl Profession {
    /// `VillagerProfession.requestedItems()` (1.20.1 : seul le fermier en a).
    pub fn requested_items(self) -> &'static [&'static str] {
        match self {
            Profession::Farmer => &FARMER_REQUESTED_ITEMS,
            _ => &[],
        }
    }

    /// `VillagerProfession.secondaryPoi()` (1.20.1 : fermier → farmland).
    pub fn secondary_poi_blocks(self) -> &'static [&'static str] {
        match self {
            Profession::Farmer => &["farmland"],
            _ => &[],
        }
    }
}

/// `PoiTypes` : bloc d'établi → profession (`AssignProfessionFromJobSite`).
pub fn profession_for_job_site(block_name: &str) -> Option<Profession> {
    Some(match block_name {
        "blast_furnace" => Profession::Armorer,
        "smoker" => Profession::Butcher,
        "cartography_table" => Profession::Cartographer,
        "brewing_stand" => Profession::Cleric,
        "composter" => Profession::Farmer,
        "barrel" => Profession::Fisherman,
        "fletching_table" => Profession::Fletcher,
        "cauldron" | "water_cauldron" | "lava_cauldron" | "powder_snow_cauldron" => {
            Profession::Leatherworker
        }
        "lectern" => Profession::Librarian,
        "stonecutter" => Profession::Mason,
        "loom" => Profession::Shepherd,
        "smithing_table" => Profession::Toolsmith,
        "grindstone" => Profession::Weaponsmith,
        _ => return None,
    })
}

/// Nom du bloc posé par une graine plantable (`BlockItem.getBlock`).
pub fn crop_block_for_seed(seed_name: &str) -> Option<&'static str> {
    Some(match seed_name {
        "wheat_seeds" => "wheat",
        "beetroot_seeds" => "beetroots",
        "carrot" => "carrots",
        "potato" => "potatoes",
        "torchflower_seeds" => "torchflower_crop",
        "pitcher_pod" => "pitcher_crop",
        _ => return None,
    })
}

/// Âge maximal d'une culture `CropBlock` de 1.20.1 : blé/carottes/pommes de
/// terre 7, betteraves 3, fleur de torche 2. `None` si le bloc n'est pas un
/// `CropBlock` (les tiges de citrouille/melon sont des `StemBlock`).
pub fn crop_age_info(block_name: &str) -> Option<u32> {
    match block_name {
        "wheat" | "carrots" | "potatoes" => Some(7),
        "beetroots" => Some(3),
        "torchflower_crop" => Some(2),
        _ => None,
    }
}

/// `CropBlock.getBonemealAgeIncrease` (1.20.1) : `Mth.nextInt(random, 2, 5)`
/// (2..=5), divisé par 3 pour les betteraves, 1 pour la fleur de torche.
pub fn bonemeal_age_increase(block_name: &str, rng: &mut u32) -> u32 {
    let base = BONEMEAL_AGE_MIN + crate::entity::rand_int(rng, BONEMEAL_AGE_SPAN);
    match block_name {
        "beetroots" => base / 3,
        "torchflower_crop" => 1,
        _ => base,
    }
}

/// Âge d'une culture (`property age`).
fn crop_age_of(state: u16) -> u32 {
    crate::world::block::property(state, "age")
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(0)
}

/// `CropBlock.isMaxAge`.
fn crop_is_max_age(state: u16) -> bool {
    let name = crate::minecraft_data::block_name(crate::world::block::block_of_state(state));
    crop_age_info(name).is_some_and(|max| crop_age_of(state) >= max)
}

/// `BoneMealItem.growCrop` pour les cultures `CropBlock` : vérifie
/// `isValidBonemealTarget` (âge < max), applique `performBonemeal`
/// (`growCrops` : âge + incrément borné à l'âge max), et renvoie `true` si la
/// poudre d'os est consommée (comme Vanilla). `torchflower_crop` à l'âge 2
/// devient le bloc `torchflower` (`TorchflowerCropBlock.getStateForAge`).
pub fn grow_crop_bonemeal(world: &mut World, pos: Pos, rng: &mut u32) -> bool {
    let state = world.get_state_world(pos.x, pos.y, pos.z);
    let block = crate::world::block::block_of_state(state);
    let name = crate::minecraft_data::block_name(block);
    let Some(max_age) = crop_age_info(name) else {
        return false;
    };
    let age = crop_age_of(state);
    if age >= max_age {
        return false;
    }
    let next_age = (age + bonemeal_age_increase(name, rng)).min(max_age);
    let next_state = if name == "torchflower_crop" && next_age == 2 {
        crate::minecraft_data::id_by_name("torchflower")
            .map(crate::world::block::default_state)
    } else {
        let age_text = next_age.to_string();
        crate::world::block::state_with(block, &[("age", age_text.as_str())])
    };
    if let Some(next_state) = next_state {
        world.set_state_world(pos.x, pos.y, pos.z, next_state);
        crate::world::game_event::emit(
            world,
            crate::world::game_event::GameEvent::BlockChange,
            [pos.x as f64 + 0.5, pos.y as f64 + 0.5, pos.z as f64 + 0.5],
            crate::world::game_event::GameEventContext::new(false, Some(next_state)),
        );
    }
    // `BonemealableBlock.isBonemealSuccess` : toujours vrai pour `CropBlock`.
    true
}

fn horizontal_dist(a: Vector3<f32>, b: Vector3<f32>) -> f32 {
    let dx = a.x - b.x;
    let dz = a.z - b.z;
    (dx * dx + dz * dz).sqrt()
}

/// `BlockPos.distManhattan(BlockPos)` : somme des |Δx| + |Δy| + |Δz|.
fn block_manhattan(a: Pos, b: Pos) -> i32 {
    (a.x - b.x).abs() + (a.y - b.y).abs() + (a.z - b.z).abs()
}

/// `BlockPos.distToCenterSqr(Vec3)` : distance au **centre** du bloc.
fn center_dist_sq(pos: Pos, from: Vector3<f32>) -> f32 {
    let cx = pos.x as f32 + 0.5;
    let cy = pos.y as f32 + 0.5;
    let cz = pos.z as f32 + 0.5;
    let dx = from.x - cx;
    let dy = from.y - cy;
    let dz = from.z - cz;
    dx * dx + dy * dy + dz * dz
}

fn pos_dist_sq(a: Pos, b: Pos) -> f64 {
    let dx = (a.x as i64) - (b.x as i64);
    let dy = (a.y as i64) - (b.y as i64);
    let dz = (a.z as i64) - (b.z as i64);
    (dx * dx + dy * dy + dz * dz) as f64
}

/// Tête du lit et orientation (`BedBlock.PART`/`FACING`).
///
/// Les POI de village enregistrent chaque moitié du lit en `Home`
/// (`world::world::village_poi_type`) alors que Vanilla ne pose le POI que sur
/// la tête : on normalise ici pour `BedBlock.OCCUPIED`.
fn bed_head(world: &World, pos: Pos) -> Option<(SleepPos, Face)> {
    let bp = SleepPos::new(pos.x, pos.y, pos.z);
    if !sleep::is_bed(world, bp) {
        return None;
    }
    let facing = sleep::bed_facing(world, bp)?;
    let state = world.get_state_world(pos.x, pos.y, pos.z);
    let head = if crate::world::block::property(state, "part") == Some("foot") {
        let (dx, dz) = sleep::face_step(facing);
        SleepPos::new(bp.x + dx, bp.y, bp.z + dz)
    } else {
        bp
    };
    Some((head, facing))
}

fn bed_occupied(world: &World, pos: Pos) -> bool {
    let Some((head, _)) = bed_head(world, pos) else {
        return false;
    };
    let state = world.get_state_world(head.x, head.y, head.z);
    crate::world::block::property(state, "occupied") == Some("true")
}

/// `LivingEntity.startSleeping` : `setPosToBed` (centre du bloc, y + 0.6875).
fn bed_sleep_position(world: &World, pos: Pos) -> Option<Vector3<f32>> {
    let (head, _) = bed_head(world, pos)?;
    Some(Vector3::new(
        head.x as f32 + 0.5,
        head.y as f32 + 0.6875,
        head.z as f32 + 0.5,
    ))
}

/// `ValidateNearbyPoi` : à ≤ 16 blocs, oublie un POI disparu/occupé.
///
/// Le moteur n'a pas de `PoiManager.getType` par profession : on valide le
/// type générique et le bloc. Un POI posé à la main sans enregistrement
/// (`state.home` de test/import) est conservé tant que le bloc est plausible.
fn validate_pois(state: &mut VillagerState, world: &mut World, from: Vector3<f32>) {
    let from_block = block_pos(from);
    let mut clear_home = false;
    if let Some(home) = state.home {
        if pos_dist_sq(from_block, home) <= POI_VALIDATE_RANGE * POI_VALIDATE_RANGE {
            let record = world.pois.get(home).copied();
            let is_bed = bed_head(world, home).is_some();
            let occupied = bed_occupied(world, home) && !state.sleeping;
            if (record.is_some() && !is_bed) || occupied {
                clear_home = true;
            }
        }
    }
    if clear_home {
        if let Some(home) = state.home {
            let _ = world.pois.release(home);
        }
        state.home = None;
        if state.sleeping {
            wake_villager(state, world);
        }
    }

    let mut clear_job = false;
    if let Some(job) = state.job_site {
        if pos_dist_sq(from_block, job) <= POI_VALIDATE_RANGE * POI_VALIDATE_RANGE {
            if let Some(record) = world.pois.get(job) {
                if record.kind != PoiType::JobSite {
                    clear_job = true;
                }
            }
            let block = world.get_block_world(job.x, job.y, job.z);
            if world.pois.get(job).is_some()
                && crate::world::world::village_poi_type_for_block(block)
                    != Some(PoiType::JobSite)
            {
                clear_job = true;
            }
        }
    }
    if clear_job {
        if let Some(job) = state.job_site {
            let _ = world.pois.release(job);
        }
        state.job_site = None;
    }

    // `ValidateNearbyPoi(acquirableJobSite, POTENTIAL_JOB_SITE)`.
    let mut clear_potential = false;
    if let Some(job) = state.potential_job_site {
        if pos_dist_sq(from_block, job) <= POI_VALIDATE_RANGE * POI_VALIDATE_RANGE {
            if let Some(record) = world.pois.get(job) {
                if record.kind != PoiType::JobSite {
                    clear_potential = true;
                }
            }
            let block = world.get_block_world(job.x, job.y, job.z);
            if world.pois.get(job).is_some()
                && crate::world::world::village_poi_type_for_block(block)
                    != Some(PoiType::JobSite)
            {
                clear_potential = true;
            }
        }
    }
    if clear_potential {
        if let Some(job) = state.potential_job_site {
            let _ = world.pois.release(job);
        }
        state.potential_job_site = None;
    }

    let mut clear_meeting = false;
    if let Some(meeting) = state.meeting {
        if pos_dist_sq(from_block, meeting) <= POI_VALIDATE_RANGE * POI_VALIDATE_RANGE {
            let block = world.get_block_world(meeting.x, meeting.y, meeting.z);
            if world.pois.get(meeting).is_some()
                && crate::world::world::village_poi_type_for_block(block)
                    != Some(PoiType::Meeting)
            {
                clear_meeting = true;
            }
        }
    }
    if clear_meeting {
        if let Some(meeting) = state.meeting {
            let _ = world.pois.release(meeting);
        }
        state.meeting = None;
    }
}

/// `AcquirePoi.JitteredLinearRetry` : premier délai 0..20, puis
/// `20 + nextInt(20)` ticks entre deux scans.
fn poi_scan_due(slot: &mut i64, game_time: i64, rng: &mut u32) -> bool {
    if *slot == 0 {
        *slot = game_time + crate::entity::rand_int(rng, POI_RETRY_JITTER) as i64;
        return false;
    }
    if game_time < *slot {
        return false;
    }
    *slot = game_time + POI_RETRY_BASE + crate::entity::rand_int(rng, POI_RETRY_JITTER) as i64;
    true
}

/// `AcquirePoi` (scan 48 blocs) pour les mémoires manquantes. Les POI de
/// village sont déjà réservés au spawn par [`acquire_pois`] ; cette passe
/// couvre l'import Java, la perte d'un POI et les villages chargés après coup.
fn acquire_missing_pois(
    state: &mut VillagerState,
    world: &mut World,
    from: Vector3<f32>,
    baby: bool,
    rng: &mut u32,
) {
    let from_block = block_pos(from);
    if state.home.is_none() && poi_scan_due(&mut state.next_home_scan, state.game_time, rng) {
        if let Some(record) = world
            .pois
            .nearest_free_within(from_block, PoiType::Home, POI_SCAN_RANGE)
            .copied()
        {
            if world.pois.reserve(record.pos).is_ok() {
                state.home = Some(record.pos);
                state
                    .pending_particle_events
                    .push(VillagerParticleEvent::HappyAroundSelf);
            }
        }
    }
    // `AcquirePoi` job/meeting : `onlyIfAdult` = true. Un villageois sans
    // métier (`None`) réserve d'abord un `POTENTIAL_JOB_SITE` (promu par
    // `AssignProfessionFromJobSite` à ≤ 2 blocs) ; un professionnel reçoit
    // directement `JOB_SITE` (écart : pas de type de POI par profession).
    if !baby && state.profession() != Profession::Nitwit {
        let needs_job = if state.profession() == Profession::None {
            state.potential_job_site.is_none() && state.job_site.is_none()
        } else {
            state.job_site.is_none()
        };
        if needs_job && poi_scan_due(&mut state.next_job_scan, state.game_time, rng) {
            if let Some(record) = world
                .pois
                .nearest_free_within(from_block, PoiType::JobSite, POI_SCAN_RANGE)
                .copied()
            {
                if world.pois.reserve(record.pos).is_ok() {
                    if state.profession() == Profession::None {
                        state.potential_job_site = Some(record.pos);
                    } else {
                        state.job_site = Some(record.pos);
                    }
                }
            }
        }
    }
    if !baby
        && state.meeting.is_none()
        && poi_scan_due(&mut state.next_meeting_scan, state.game_time, rng)
    {
        if let Some(record) = world
            .pois
            .nearest_free_within(from_block, PoiType::Meeting, POI_SCAN_RANGE)
            .copied()
        {
            if world.pois.reserve(record.pos).is_ok() {
                state.meeting = Some(record.pos);
                state.anchor.x = record.pos.x as f32 + 0.5;
                state.anchor.z = record.pos.z as f32 + 0.5;
                state
                    .pending_particle_events
                    .push(VillagerParticleEvent::HappyAroundSelf);
            }
        }
    }
}

/// `Brain.updateActivityFromSchedule` (throttle 20 ticks) + conditions
/// d'activité (`WORK` sans établi → `IDLE`).
fn update_schedule(state: &mut VillagerState, baby: bool, night: bool) {
    if state.game_time - state.last_schedule_update <= SCHEDULE_UPDATE_DELAY {
        return;
    }
    state.last_schedule_update = state.game_time;
    let wanted = if night {
        VillagerSchedule::Rest
    } else {
        VillagerSchedule::at(state.day_time, baby)
    };
    let wanted = wanted.available(state, baby);
    if wanted != state.schedule {
        state.schedule = wanted;
        state.target = None;
        state.move_goal = VillagerMoveGoal::None;
        state.target_ticks = 0;
        state.wander_pause = 0;
        state.look_target = None;
    }
}

/// Pose une cible de marche (`WalkTarget`). Une cible fixe n'est pas
/// recréée chaque tick (comportement `OneShot` + `absent(WALK_TARGET)`) ;
/// une cible mobile (joueur) est rafraîchie.
fn set_move(
    state: &mut VillagerState,
    goal: VillagerMoveGoal,
    target: Vector3<f32>,
    speed: f32,
    timeout: i32,
) {
    let changed = state.move_goal != goal
        || state
            .target
            .map_or(true, |old| horizontal_dist(old, target) > 0.5);
    if changed {
        state.target = Some(target);
        state.target_ticks = timeout.max(1);
        state.move_goal = goal;
        state.target_speed = speed;
    }
}

fn clear_move(state: &mut VillagerState) {
    state.target = None;
    state.target_ticks = 0;
    state.move_goal = VillagerMoveGoal::None;
    state.look_target = None;
}

/// `WakeUp` / `LivingEntity.stopSleeping` : libère `BedBlock.OCCUPIED`, mémorise
/// `LAST_WOKEN` et arme le cooldown de 40 ticks.
fn wake_villager(state: &mut VillagerState, world: &mut World) {
    if let Some(home) = state.home {
        if let Some((head, facing)) = bed_head(world, home) {
            sleep::set_bed_occupied(world, head, facing, false);
        }
    }
    state.sleeping = false;
    state.last_woken = state.game_time;
    state.next_sleep_time = state.game_time + SLEEP_COOLDOWN_AFTER_WAKE;
}

/// `SleepInBed.checkExtraStartConditions` + `startSleeping`.
fn try_sleep(
    state: &mut VillagerState,
    world: &mut World,
    from: Vector3<f32>,
) -> Option<Vector3<f32>> {
    let home = state.home?;
    let distance_sq = center_dist_sq(home, from) as f64;
    if distance_sq >= SLEEP_START_DISTANCE * SLEEP_START_DISTANCE {
        return None;
    }
    let elapsed = state.game_time - state.last_woken;
    if state.last_woken > 0 && elapsed > 0 && elapsed < WAKE_COOLDOWN {
        return None;
    }
    if state.game_time <= state.next_sleep_time {
        return None;
    }
    if bed_occupied(world, home) {
        return None;
    }
    let (head, facing) = bed_head(world, home)?;
    sleep::set_bed_occupied(world, head, facing, true);
    state.sleeping = true;
    state.last_slept = Some(state.game_time);
    state.last_woken = 0;
    clear_move(state);
    bed_sleep_position(world, home)
}

/// Expire une cible (`WalkTarget` non atteinte) : libère le POI concerné,
/// comme `SetWalkTargetFromBlockMemory` après `CANT_REACH_WALK_TARGET_SINCE`
/// (1200 ticks).
fn expire_move(state: &mut VillagerState, world: &mut World) {
    if state.target.is_none() || state.target_ticks > 0 {
        return;
    }
    match state.move_goal {
        VillagerMoveGoal::Home => {
            if let Some(home) = state.home.take() {
                let _ = world.pois.release(home);
            }
        }
        VillagerMoveGoal::JobSite => {
            if let Some(job) = state.job_site.take() {
                let _ = world.pois.release(job);
            }
        }
        VillagerMoveGoal::Meeting => {
            if let Some(meeting) = state.meeting.take() {
                let _ = world.pois.release(meeting);
            }
        }
        VillagerMoveGoal::PotentialJobSite => {
            // `GoToPotentialJobSite.stop` : libère le ticket et efface la mémoire.
            if let Some(job) = state.potential_job_site.take() {
                let _ = world.pois.release(job);
            }
        }
        _ => {}
    }
    clear_move(state);
}

/// `VillagerProfession.workSound` (Vanilla 1.20.1).
pub fn work_sound(profession: Profession) -> Option<&'static str> {
    Some(match profession {
        Profession::Armorer => "entity.villager.work_armorer",
        Profession::Butcher => "entity.villager.work_butcher",
        Profession::Cartographer => "entity.villager.work_cartographer",
        Profession::Cleric => "entity.villager.work_cleric",
        Profession::Farmer => "entity.villager.work_farmer",
        Profession::Fisherman => "entity.villager.work_fisherman",
        Profession::Fletcher => "entity.villager.work_fletcher",
        Profession::Leatherworker => "entity.villager.work_leatherworker",
        Profession::Librarian => "entity.villager.work_librarian",
        Profession::Mason => "entity.villager.work_mason",
        Profession::Shepherd => "entity.villager.work_shepherd",
        Profession::Toolsmith => "entity.villager.work_toolsmith",
        Profession::Weaponsmith => "entity.villager.work_weaponsmith",
        Profession::Nitwit | Profession::None => return None,
    })
}

/// Distance d'alerte de `VillagerHostilesSensor.ACCEPTABLE_DISTANCE_FROM_HOSTILES`.
pub fn hostile_sensor_range(kind: MobKind) -> Option<f32> {
    Some(match kind {
        MobKind::Drowned
        | MobKind::Husk
        | MobKind::Zombie
        | MobKind::ZombieVillager
        | MobKind::Vex => 8.0,
        MobKind::Evoker | MobKind::Illusioner | MobKind::Ravager => 12.0,
        MobKind::Pillager => 15.0,
        MobKind::Vindicator | MobKind::Zoglin => 10.0,
        _ => return None,
    })
}

/// `VillagerHostilesSensor` : pour chaque villageois, le monstre hostile le
/// plus proche **visible** dans son rayon d'alerte (16 blocs + ligne de vue
/// via `NearestVisibleLivingEntities`). Le capteur Vanilla scanne toutes les
/// 20 ticks ; cette passe est appelée par [`crate::app::mobs::update_mobs`]
/// avant les ticks et rafraîchit la mémoire `NEAREST_HOSTILE`.
pub fn assign_hostiles(mobs: &mut [Mob], world: &World) {
    let hostiles: Vec<(Vector3<f32>, Vector3<f32>, f32)> = mobs
        .iter()
        .filter(|m| !m.is_dead() && hostile_sensor_range(m.kind).is_some())
        .filter_map(|m| {
            hostile_sensor_range(m.kind).map(|range| (m.position, m.eye_position(), range))
        })
        .collect();
    for mob in mobs.iter_mut() {
        if mob.is_dead() || mob.villager.is_none() {
            continue;
        }
        // `Sensor` par défaut : scan toutes les 20 ticks.
        if mob.age_ticks.rem_euclid(20) != 0 {
            continue;
        }
        let eye = mob.eye_position();
        let Some(state) = mob.villager.as_mut() else {
            continue;
        };
        let mut best: Option<(f32, Vector3<f32>)> = None;
        for (pos, target_eye, range) in &hostiles {
            let d2 = (*pos - mob.position).magnitude2();
            if d2 > *range * *range {
                continue;
            }
            if !crate::entity::ai::behaviors::has_line_of_sight(world, eye, *target_eye) {
                continue;
            }
            if best.map_or(true, |(bd, _)| d2 < bd) {
                best = Some((d2, *pos));
            }
        }
        state.hostile = best.map(|(_, pos)| pos);
    }
}

/// Choisit une profession de village pour un biome (table simplifiée de
/// `VillagerType`/`VillagerProfession`). Déterministe pour un même biome.
pub fn profession_for_biome(biome: Option<&str>) -> Profession {
    match biome.unwrap_or("plains") {
        "desert" | "badlands" | "eroded_badlands" => Profession::Mason,
        "savanna" | "savanna_plateau" | "windswept_savanna" => Profession::Armorer,
        "taiga" | "snowy_taiga" | "old_growth_pine_taiga" | "old_growth_spruce_taiga" => {
            Profession::Leatherworker
        }
        "snowy_plains" | "snowy_beach" | "ice_spikes" | "grove" => Profession::Shepherd,
        "swamp" | "mangrove_swamp" => Profession::Fisherman,
        "jungle" | "sparse_jungle" | "bamboo_jungle" => Profession::Cleric,
        _ => Profession::Farmer,
    }
}

/// PRNG xorshift local (même famille que `entity::rand01`) pour dériver la
/// graine de prix sans toucher au RNG global de l'app.
pub(crate) fn mix_seed(rng: &mut u32) -> u64 {
    let a = crate::entity::rand_int(rng, u32::MAX);
    let b = crate::entity::rand_int(rng, u32::MAX);
    ((a as u64) << 32) | b as u64
}

/// Fait apparaître un villageois à `pos` (pieds).
///
/// * `profession` : métier initial ; `biome` sert au champ informatif
///   [`VillagerState::biome`] (et au choix de métier via
///   [`profession_for_biome`] quand on veut un tirage de village) ;
/// * `rng` : PRNG de l'appelant (déterministe) ;
/// * l'ancre d'errance est la position de spawn ; aucun POI n'est réservé
///   (utiliser [`acquire_pois`] avec le `PoiManager` du village).
pub fn spawn_villager(
    profession: Profession,
    biome: Option<&str>,
    pos: Vector3<f32>,
    rng: &mut u32,
) -> Mob {
    spawn_villager_kind(MobKind::Villager, profession, biome, pos, rng)
}

/// Variante explicite pour un `MobKind` (Villager ou WanderingTrader) : les
/// autres espèces retournent un mob normal, sans état villageois.
pub fn spawn_villager_kind(
    kind: MobKind,
    profession: Profession,
    biome: Option<&str>,
    pos: Vector3<f32>,
    rng: &mut u32,
) -> Mob {
    let mut mob = Mob::new(kind, pos, rng);
    if matches!(kind, MobKind::Villager | MobKind::WanderingTrader) {
        let seed = mix_seed(rng);
        let mut state = VillagerState::new(profession, seed);
        state.anchor = pos;
        state.biome = biome.map(str::to_string);
        state.villager_type = villager_type_for_biome(biome).to_string();
        if kind == MobKind::WanderingTrader {
            // `WanderingTrader.updateTrades` : 5 + 1 offres, sans progression.
            state.offers = wandering_trader_trades(seed);
        } else {
            state.offers =
                trades_for_type(profession, state.data.level, seed, &state.villager_type);
        }
        state.uses = vec![0; state.offers.len()];
        state.offer_raw = vec![None; state.offers.len()];
        mob.villager = Some(state);
    }
    mob
}

/// Type (`VillagerData.type`) par défaut : biome de plaine Vanilla.
pub const DEFAULT_VILLAGER_TYPE: &str = "plains";

/// `VillagerData.type` Vanilla (table `VillagerType`) pour un biome. Les
/// biomes non listés retombent sur `plains`.
pub fn villager_type_for_biome(biome: Option<&str>) -> &'static str {
    match biome.unwrap_or("plains") {
        "desert" | "badlands" | "eroded_badlands" => "desert",
        "savanna" | "savanna_plateau" | "windswept_savanna" => "savanna",
        "taiga" | "snowy_taiga" | "old_growth_pine_taiga" | "old_growth_spruce_taiga" => "taiga",
        "snowy_plains" | "snowy_beach" | "ice_spikes" | "grove" => "snowy",
        "swamp" | "mangrove_swamp" => "swamp",
        "jungle" | "sparse_jungle" | "bamboo_jungle" => "jungle",
        _ => DEFAULT_VILLAGER_TYPE,
    }
}

/// Reconstruit l'état villageois d'une entité Java importée depuis son NBT
/// (`VillagerData: { type, profession, level }` + `Xp` à la racine, cf.
/// `Villager.addAdditionalSaveData`). Les champs absents retombent sur
/// `plains`/`Profession::None`, niveau 1, XP 0 (défauts de `VillagerData.CODEC`) ;
/// `VillagerData.xp` est accepté en repli des mondes produits par le moteur.
/// `Inventory` (8 slots, `InventoryCarrier`) et `AssignProfessionWhenSpawned`
/// sont relus. Le NBT brut n'est pas modifié (aucun changement de format de
/// sauvegarde).
pub fn state_from_java(
    raw: &mc_anvil::nbt::Tag,
    pos: Vector3<f32>,
    rng: &mut u32,
) -> VillagerState {
    let data = raw.get("VillagerData");
    let profession = data
        .and_then(|d| d.get("profession"))
        .and_then(|t| t.as_str())
        .map(|s| s.strip_prefix("minecraft:").unwrap_or(s))
        .and_then(Profession::from_id)
        .unwrap_or(Profession::None);
    let mut state = VillagerState::new(profession, mix_seed(rng));
    state.villager_type = data
        .and_then(|d| d.get("type"))
        .and_then(|t| t.as_str())
        .map(|s| s.strip_prefix("minecraft:").unwrap_or(s).to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_VILLAGER_TYPE.to_string());
    if let Some(level) = data.and_then(|d| d.get("level")).and_then(|t| t.as_i32()) {
        state.data.level = (level.clamp(1, crate::minecraft_data::MAX_VILLAGER_LEVEL as i32)) as u8;
    }
    // Vanilla 1.20.1 écrit `Xp` à la racine ; `VillagerData.xp` reste lu pour
    // les NBT produits par le moteur.
    let xp = raw
        .get("Xp")
        .and_then(|t| t.as_i32())
        .or_else(|| data.and_then(|d| d.get("xp")).and_then(|t| t.as_i32()));
    if let Some(xp) = xp {
        state.data.xp = xp.max(0) as u32;
    }
    // `Villager.readAdditionalSaveData` : `Gossips` + `LastGossipDecay`.
    if let Some(gossips) = raw.get("Gossips") {
        state.gossips.update(gossips);
    }
    if let Some(decay) = raw.get("LastGossipDecay").and_then(Tag::as_i64) {
        state.last_gossip_decay_time = decay;
        state.game_time = decay;
    }
    // `Villager.readAdditionalSaveData` : LastRestock / RestocksToday.
    if let Some(last) = raw.get("LastRestock").and_then(Tag::as_i64) {
        state.last_restock_game_time = last;
    }
    if let Some(restocks) = raw.get("RestocksToday").and_then(Tag::as_i32) {
        state.number_of_restocks_today = restocks;
    }
    // `Villager.addAdditionalSaveData` : `putByte("FoodLevel", ...)` ;
    // `readAdditionalSaveData` : `getByte("FoodLevel")`.
    if let Some(food) = raw.get("FoodLevel").and_then(|tag| match tag {
        Tag::Byte(v) => Some(i32::from(*v)),
        Tag::Short(v) => Some(i32::from(*v)),
        Tag::Int(v) => Some(*v),
        _ => None,
    }) {
        state.food_level = food;
    }
    if let Some(flag) = raw.get("AssignProfessionWhenSpawned").and_then(|tag| match tag {
        // `CompoundTag.getBoolean` accepte un octet (ou tout entier NBT).
        Tag::Byte(v) => Some(*v != 0),
        Tag::Short(v) => Some(*v != 0),
        Tag::Int(v) => Some(*v != 0),
        Tag::Long(v) => Some(*v != 0),
        _ => None,
    }) {
        state.assign_profession_when_spawned = flag;
    }
    // `AbstractVillager.readAdditionalSaveData` → `InventoryCarrier.readInventoryFromTag` :
    // `Inventory` = liste de compounds `ItemStack.save` (`Slot` ignoré par
    // `SimpleContainer.fromTag`, l'ordre de la liste fait foi).
    if let Some(items) = raw.get("Inventory").and_then(Tag::as_list) {
        state.inventory = vec![ItemStack::EMPTY; VILLAGER_INVENTORY_SIZE];
        for item in items {
            let stack = crate::minecraft_data::item_stack_from_nbt(item);
            if !stack.is_empty() {
                let _ = state.add_item(stack);
            }
        }
    }
    // Monde Java mono-joueur : les potins ne visent en pratique que le joueur
    // importé. À défaut d'UUID fourni par l'app, on adopte l'unique cible.
    if state.gossips.entries().len() == 1 {
        if let Some(target) = state.gossips.entries().keys().next().copied() {
            state.player_uuid = target;
        }
    }
    // `Villager.readAdditionalSaveData` / `AbstractVillager.readAdditionalSaveData` :
    // `Offers` présent ⇒ les recettes réelles remplacent toute régénération.
    // `Offers` absent ⇒ villageois sans échange enregistré : génération
    // déterministe (comportement historique du moteur).
    if let Some(offers) = raw.get("Offers") {
        state.load_offers_nbt(offers);
    } else {
        state.offers = trades_for_type(
            state.data.profession,
            state.data.level,
            state.seed,
            &state.villager_type,
        );
        state.uses = vec![0; state.offers.len()];
        state.offer_raw = vec![None; state.offers.len()];
    }
    state.anchor = pos;
    state
}

// ───────────────────── Capteurs & comportements (1.20.1) ────────────────────

/// `SecondaryPoiSensor.doTick` : scanne un parallélépipède `(-4..=4, -2..=2,
/// -4..=4)` autour de `blockPosition()` et renvoie les positions des blocs
/// `profession.secondaryPoi()` (terres agricoles pour le fermier). Le capteur
/// Vanilla tourne toutes les 40 ticks et remplit `SECONDARY_JOB_SITE`.
pub fn scan_secondary_pois(
    world: &World,
    position: Vector3<f32>,
    profession: Profession,
) -> Vec<Pos> {
    let blocks = profession.secondary_poi_blocks();
    if blocks.is_empty() {
        return Vec::new();
    }
    let base = block_pos(position);
    let mut out = Vec::new();
    for dy in -SECONDARY_POI_RADIUS_Y..=SECONDARY_POI_RADIUS_Y {
        for dx in -SECONDARY_POI_RADIUS_XZ..=SECONDARY_POI_RADIUS_XZ {
            for dz in -SECONDARY_POI_RADIUS_XZ..=SECONDARY_POI_RADIUS_XZ {
                let pos = Pos::new(base.x + dx, base.y + dy, base.z + dz);
                let name = crate::minecraft_data::block_name(world.get_block_world(
                    pos.x, pos.y, pos.z,
                ));
                if blocks.contains(&name) {
                    out.push(pos);
                }
            }
        }
    }
    out
}

/// Passe du capteur `SecondaryPoiSensor` (cadence 40 ticks).
fn update_secondary_poi_sensor(
    state: &mut VillagerState,
    world: &World,
    position: Vector3<f32>,
) {
    if state.game_time.rem_euclid(SECONDARY_POI_SCAN_RATE) != 0 {
        return;
    }
    state.secondary_job_site = scan_secondary_pois(world, position, state.profession());
}

/// `AssignProfessionFromJobSite` : déplace `POTENTIAL_JOB_SITE` vers
/// `JOB_SITE` à ≤ 2 blocs du centre du bloc (ou immédiatement si
/// `AssignProfessionWhenSpawned`), puis, si la profession vaut `None`, la
/// déduit du bloc d'établi (`PoiTypes` → `VillagerProfession`). Retourne
/// `true` si le potentiel a été promu.
pub fn assign_profession_from_job_site(
    state: &mut VillagerState,
    world: &World,
    position: Vector3<f32>,
) -> bool {
    let Some(global) = state.potential_job_site else {
        return false;
    };
    let close = (center_dist_sq(global, position) as f64)
        < ASSIGN_PROFESSION_DISTANCE * ASSIGN_PROFESSION_DISTANCE;
    if !close && !state.assign_profession_when_spawned {
        return false;
    }
    state.potential_job_site = None;
    state.job_site = Some(global);
    // `ServerLevel.broadcastEntityEvent(villager, 14)` : particules
    // `HAPPY_VILLAGER` (résolues en fin de tick de `run_brain`).
    state
        .pending_particle_events
        .push(VillagerParticleEvent::HappyAroundSelf);
    if state.profession() == Profession::None {
        let block = world.get_block_world(global.x, global.y, global.z);
        let name = crate::minecraft_data::block_name(block);
        if let Some(profession) = profession_for_job_site(name) {
            state.set_profession(profession);
        }
    }
    true
}

/// `ResetProfession` : sans `JOB_SITE`, un villageois de profession ni `None`
/// ni `Nitwit`, d'XP 0 et de niveau ≤ 1 redevient `None` (ses offres sont
/// effacées par `setVillagerData`).
pub fn reset_profession_if_needed(state: &mut VillagerState) -> bool {
    if state.job_site.is_some() {
        return false;
    }
    let profession = state.profession();
    if matches!(profession, Profession::None | Profession::Nitwit) {
        return false;
    }
    if state.data.xp != 0 || state.data.level > 1 {
        return false;
    }
    state.set_profession(Profession::None);
    true
}

/// `YieldJobSite` : un villageois `None` avec `POTENTIAL_JOB_SITE` cède son
/// bloc de travail à un autre villageois dont le métier correspond au type de
/// POI et qui n'a pas encore de `POTENTIAL_JOB_SITE`. Le second reçoit la
/// cible de marche et le `POTENTIAL_JOB_SITE` ; le premier efface ses
/// mémoires. `canReachPos` est approché par la présence du POI et la portée
/// de 48 blocs (le moteur n'a pas de profil de navigation par type de POI).
pub fn yield_potential_job_site_to(
    state: &mut VillagerState,
    other: &mut VillagerState,
    world: &World,
) -> bool {
    if state.profession() != Profession::None || state.potential_job_site.is_none() {
        return false;
    }
    let Some(global) = state.potential_job_site else {
        return false;
    };
    let record = world.pois.get(global);
    if record.map_or(true, |r| r.kind != PoiType::JobSite) {
        return true;
    }
    let block = world.get_block_world(global.x, global.y, global.z);
    let block_name = crate::minecraft_data::block_name(block);
    let Some(poi_profession) = profession_for_job_site(block_name) else {
        return true;
    };
    // `canReachPos` : le moteur n'a pas de profil de navigation par type de
    // POI ; la présence du POI (vérifiée ci-dessus) tient lieu de joignabilité.
    let wants = other.potential_job_site.is_none()
        && other.profession() == poi_profession
        && match other.job_site {
            None => true,
            Some(job) => job == global,
        };
    if !wants {
        return true;
    }
    clear_move(state);
    state.potential_job_site = None;
    if other.job_site.is_none() {
        other.move_goal = VillagerMoveGoal::PotentialJobSite;
        other.target = Some(pos_vec(global));
        other.target_ticks = POTENTIAL_JOB_WALK_TIMEOUT;
        other.target_speed = ACTIVITY_SPEED_MODIFIER;
        other.look_target = Some(pos_vec(global));
        other.potential_job_site = Some(global);
    }
    true
}

/// `RingBell.create` : 5 % des ticks (`random.nextFloat() > 0.95F`), si la
/// cloche (`MEETING_POINT`) est à ≤ 3 blocs et que le bloc est une cloche,
/// la fait sonner (`bell::ring_at` + `pending_bells`). Retourne `true` si la
/// cloche a tinté.
fn try_ring_bell(
    state: &mut VillagerState,
    world: &mut World,
    position: Vector3<f32>,
    rng: &mut u32,
) -> bool {
    if crate::entity::rand01(rng) <= RING_BELL_CHANCE {
        return false;
    }
    let Some(meeting) = state.meeting else {
        return false;
    };
    let from = block_pos(position);
    let d2 = pos_dist_sq(from, meeting);
    if d2 >= (RING_BELL_DISTANCE * RING_BELL_DISTANCE) as f64 {
        return false;
    }
    let block_state = world.get_state_world(meeting.x, meeting.y, meeting.z);
    let name = crate::minecraft_data::block_name(
        crate::world::block::block_of_state(block_state),
    );
    if name != "bell" {
        return false;
    }
    // `BellBlock.attemptToRing(..., null)` : direction = `facing` de l'état.
    let face = match crate::world::block::property(block_state, "facing") {
        Some("south") => Face::South,
        Some("west") => Face::West,
        Some("east") => Face::East,
        _ => Face::North,
    };
    crate::world::block_entity::bell::ring_at(world, (meeting.x, meeting.y, meeting.z), face);
    world.pending_bells.push((meeting.x, meeting.y, meeting.z));
    // `BellBlockEntity.updateEntities` : HEARD_BELL_TIME pour les entités à
    // ≤ 32 blocs (soi-même inclus), au plus une fois par 60 ticks.
    let now = state.game_time;
    if state
        .heard_bell_time
        .map_or(true, |last| now - last >= BELL_RING_COOLDOWN_TICKS)
    {
        state.heard_bell_time = Some(now);
    }
    true
}

/// `MoveToSkySeeingSpot.hasNoBlocksAbove` approché : colonne dégagée jusqu'à
/// la hauteur du ciel (`World::get_height`).
fn has_no_blocks_above(world: &World, position: Vector3<f32>) -> bool {
    let bx = position.x.floor() as i32;
    let bz = position.z.floor() as i32;
    let ground = world.get_height(bx as f32 + 0.5, bz as f32 + 0.5);
    position.y >= ground as f32
}

/// `MoveToSkySeeingSpot.getOutdoorPosition` : 10 essais dans un offset
/// aléatoire `(-10..=10, -3..=3, -10..=10)` jusqu'à une colonne sans bloc
/// au-dessus. Retourne le centre bas du bloc.
fn outdoor_position(
    world: &World,
    position: Vector3<f32>,
    rng: &mut u32,
) -> Option<Vector3<f32>> {
    let base = block_pos(position);
    for _ in 0..10 {
        let dx = crate::entity::rand_int(rng, 21) as i32 - 10;
        let dy = crate::entity::rand_int(rng, 7) as i32 - 3;
        let dz = crate::entity::rand_int(rng, 21) as i32 - 10;
        let candidate = Pos::new(base.x + dx, base.y + dy, base.z + dz);
        let center = Vector3::new(
            candidate.x as f32 + 0.5,
            candidate.y as f32,
            candidate.z as f32 + 0.5,
        );
        if world.get_height(center.x, center.z) <= candidate.y {
            return Some(center);
        }
    }
    None
}

/// `LocateHidingPlace.create(radius, speed, stopDistance)` : cherche un POI
/// `Home` à ≤ `stop_distance` blocs (occupation quelconque), sinon un `Home`
/// aléatoire dans `search_radius` blocs, sinon `HOME` du villageois. Pose
/// `HIDING_PLACE` et une cible de marche si le lieu est plus loin que
/// `stop_distance`.
fn locate_hiding_place(
    state: &mut VillagerState,
    world: &World,
    position: Vector3<f32>,
    rng: &mut u32,
    search_radius: f64,
    speed: f32,
    stop_distance: f64,
) {
    if state.target.is_some() {
        return;
    }
    let from = block_pos(position);
    let homes: Vec<Pos> = world
        .pois
        .iter()
        .filter(|r| r.kind == PoiType::Home)
        .map(|r| r.pos)
        .collect();
    // `find(HOME, ..., pos, stop+1, ANY).filter(closerToCenterThan(pos, stop))`.
    let mut near: Option<Pos> = None;
    let mut near_dist = f64::INFINITY;
    for p in &homes {
        let d_sq = center_dist_sq(*p, position) as f64;
        if d_sq < stop_distance * stop_distance {
            let key = pos_dist_sq(from, *p);
            if key < near_dist || (key == near_dist && near.map_or(true, |n| *p < n)) {
                near = Some(*p);
                near_dist = key;
            }
        }
    }
    let random_home = if near.is_none() {
        let within: Vec<Pos> = homes
            .iter()
            .copied()
            .filter(|p| pos_dist_sq(from, *p) <= search_radius * search_radius)
            .collect();
        if within.is_empty() {
            None
        } else {
            Some(within[crate::entity::rand_int(rng, within.len() as u32) as usize])
        }
    } else {
        None
    };
    if let Some(place) = near.or(random_home).or(state.home) {
        state.hiding_place = Some(place);
        state.look_target = Some(pos_vec(place));
        let close = (center_dist_sq(place, position) as f64) < stop_distance * stop_distance;
        if !close {
            set_move(
                state,
                VillagerMoveGoal::Hide,
                pos_vec(place),
                speed,
                WANDER_TIMEOUT,
            );
        }
    }
}

/// `CelebrateVillagersSurvivedRaid.getFirework(dye, flight)` : fusée
/// `Fireworks{Flight, Explosions:[{Type:BURST, Colors:[dye.getFireworkColor]}]}`.
pub fn celebration_firework(dye_id: u8, flight: i8) -> crate::minecraft_data::Fireworks {
    let color = DYE_FIREWORK_COLORS[usize::from(dye_id.min(15))];
    let explosion = crate::minecraft_data::FireworkExplosion::new(
        crate::minecraft_data::FireworkShape::Burst,
        vec![color],
        Vec::new(),
        false,
        false,
    );
    crate::minecraft_data::Fireworks::new(flight, vec![explosion])
}

/// Package RAID (`VillagerGoalPackages.getRaidPackage`) :
///   - raid victorieux : `CelebrateVillagersSurvivedRaid` (son 1/100, feu
///     d'artifice 1/200 si ciel visible) + `MoveToSkySeeingSpot` /
///     `VillageBoundRandomStroll` ;
///   - raid actif : `LocateHidingPlace(24, 0.7, 1)`.
fn tick_raid_package(
    state: &mut VillagerState,
    world: &mut World,
    position: Vector3<f32>,
    width: f32,
    height: f32,
    rng: &mut u32,
) {
    let memory = state.raid;
    if memory.victory {
        if crate::entity::rand_int(rng, CELEBRATE_SOUND_MOD) == 0 {
            state.play_celebrate_sound();
        }
        // `CelebrateVillagersSurvivedRaid.tick` : `nextInt(200) == 0` puis
        // `hasNoBlocksAbove` avant de créer la `FireworkRocketEntity`.
        if crate::entity::rand_int(rng, CELEBRATE_FIREWORK_MOD) == 0
            && has_no_blocks_above(world, position)
        {
            let dye = crate::entity::rand_int(rng, 16) as u8;
            let flight = crate::entity::rand_int(rng, 3) as i8;
            let eye_y = position.y + height * 0.85;
            state.pending_fireworks.push(VillagerFirework {
                position: Vector3::new(position.x, eye_y, position.z),
                fireworks: celebration_firework(dye, flight),
            });
        }
        if !has_no_blocks_above(world, position) && state.target.is_none() {
            if let Some(outdoor) = outdoor_position(world, position, rng) {
                set_move(
                    state,
                    VillagerMoveGoal::Random,
                    outdoor,
                    ACTIVITY_SPEED_MODIFIER,
                    WANDER_TIMEOUT,
                );
                return;
            }
        }
        if state.target.is_none() {
            // `TriggerGate.triggerOneShuffled` : `MoveToSkySeeingSpot` poids 5,
            // `VillageBoundRandomStroll(0.5 * 1.1)` poids 2.
            let roll = crate::entity::rand_int(rng, 7);
            if roll < 5 {
                if let Some(outdoor) = outdoor_position(world, position, rng) {
                    set_move(
                        state,
                        VillagerMoveGoal::Random,
                        outdoor,
                        ACTIVITY_SPEED_MODIFIER,
                        WANDER_TIMEOUT,
                    );
                }
            } else {
                let target = crate::entity::ai::behaviors::pick_random_target(
                    world,
                    position,
                    width,
                    height,
                    rng,
                    WANDER_RADIUS,
                    0.0,
                    WANDER_Y,
                    WANDER_TRIES,
                    false,
                );
                if let Some(target) = target {
                    set_move(
                        state,
                        VillagerMoveGoal::Random,
                        target,
                        ACTIVITY_SPEED_MODIFIER * 1.1,
                        WANDER_TIMEOUT,
                    );
                }
            }
        }
        return;
    }
    match memory.activity {
        Some(VillagerRaidActivity::PreRaid) => {
            // `getPreRaidPackage` : RingBell, puis TriggerGate 6/8 vers la
            // cloche (0.5 * 1.5 = 0.75, arrêt à 2, timeout 150) / 2/8 errance
            // (0.75).
            try_ring_bell(state, world, position, rng);
            if state.target.is_none() {
                let roll = crate::entity::rand_int(rng, 8);
                if roll < 6 {
                    if let Some(meeting) = state.meeting {
                        set_move(
                            state,
                            VillagerMoveGoal::Meeting,
                            pos_vec(meeting),
                            0.75,
                            150,
                        );
                    }
                } else {
                    let target = crate::entity::ai::behaviors::pick_random_target(
                        world,
                        position,
                        width,
                        height,
                        rng,
                        WANDER_RADIUS,
                        0.0,
                        WANDER_Y,
                        WANDER_TRIES,
                        false,
                    );
                    if let Some(target) = target {
                        set_move(
                            state,
                            VillagerMoveGoal::Random,
                            target,
                            0.75,
                            WANDER_TIMEOUT,
                        );
                    }
                }
            }
        }
        Some(VillagerRaidActivity::Raid) => {
            if memory.active {
                locate_hiding_place(
                    state,
                    world,
                    position,
                    rng,
                    RAID_HIDE_RADIUS,
                    RAID_HIDE_SPEED_MODIFIER,
                    RAID_HIDE_STOP_DISTANCE,
                );
            }
        }
        None => {}
    }
}

/// `ReactToBell.create` : si `HEARD_BELL_TIME` est présent et qu'aucun raid
/// ne couvre le villageois, tente de passer à l'activité `HIDE`. Retourne
/// `true` si l'activité `Hide` est demandée.
pub fn react_to_bell(state: &mut VillagerState, raid_present: bool) -> bool {
    if state.heard_bell_time.is_none() || raid_present {
        return false;
    }
    state.activity = VillagerActivity::Hide;
    true
}

/// `SetHiddenState.create(15, 3)` : tant que `HIDING_PLACE` et
/// `HEARD_BELL_TIME` sont présents, incrémente `hide_ticks` quand le
/// villageois est à ≤ 3 blocs du lieu ; sort (efface les deux mémoires et
/// remet le compteur à 0) quand `hide_ticks > 300` ou
/// `heard + 300 <= now`. Retourne `true` si le villageois reste caché.
pub fn tick_set_hidden_state(state: &mut VillagerState, position: Vector3<f32>) -> bool {
    let Some(heard) = state.heard_bell_time else {
        state.hiding_place = None;
        state.hide_ticks = 0;
        return false;
    };
    let Some(place) = state.hiding_place else {
        return true;
    };
    let timed_out = heard + HIDE_TIMEOUT_TICKS <= state.game_time;
    if state.hide_ticks <= HIDE_MAX_TICKS && !timed_out {
        let close = (center_dist_sq(place, position) as f64)
            < HIDE_INCREMENT_DISTANCE * HIDE_INCREMENT_DISTANCE;
        if close {
            state.hide_ticks += 1;
        }
        return true;
    }
    state.heard_bell_time = None;
    state.hiding_place = None;
    state.hide_ticks = 0;
    false
}

/// Package HIDE (`VillagerGoalPackages.getHidePackage`) :
/// `SetHiddenState.create(15, 3)` puis
/// `LocateHidingPlace.create(32, 0.5 * 1.25, 2)`.
fn tick_hide_package(
    state: &mut VillagerState,
    world: &World,
    position: Vector3<f32>,
    rng: &mut u32,
) -> bool {
    if !tick_set_hidden_state(state, position) {
        return false;
    }
    state.activity = VillagerActivity::Hide;
    if let Some(place) = state.hiding_place {
        let close = (center_dist_sq(place, position) as f64)
            < HIDE_STOP_DISTANCE * HIDE_STOP_DISTANCE;
        if close && state.move_goal == VillagerMoveGoal::Hide {
            clear_move(state);
        }
    }
    if state.target.is_none() {
        locate_hiding_place(
            state,
            world,
            position,
            rng,
            HIDE_LOCATE_RADIUS,
            HIDE_SPEED_MODIFIER,
            HIDE_STOP_DISTANCE,
        );
    }
    true
}

/// `HarvestFarmland.validPos` : culture `CropBlock` à l'âge maximal, ou air
/// au-dessus d'une terre agricole (`FarmBlock`).
fn valid_harvest_pos(world: &World, pos: Pos) -> bool {
    let state = world.get_state_world(pos.x, pos.y, pos.z);
    let block = crate::world::block::block_of_state(state);
    let name = crate::minecraft_data::block_name(block);
    let below = world.get_state_world(pos.x, pos.y - 1, pos.z);
    let below_name = crate::minecraft_data::block_name(
        crate::world::block::block_of_state(below),
    );
    if crop_age_info(name).is_some() {
        crop_is_max_age(state)
    } else {
        crate::world::block::is_air_state(state) && below_name == "farmland"
    }
}

/// `HarvestFarmland.getValidFarmland` : tirage uniforme parmi les positions
/// valides (consomme le PRNG même pour un unique élément, comme
/// `nextInt(size)`).
fn pick_valid_farmland(state: &mut VillagerState, rng: &mut u32) -> Option<Pos> {
    if state.harvest.valid_farmland.is_empty() {
        return None;
    }
    let index = crate::entity::rand_int(rng, state.harvest.valid_farmland.len() as u32) as usize;
    state
        .harvest
        .valid_farmland
        .get(index.min(state.harvest.valid_farmland.len() - 1))
        .copied()
}

/// `HarvestFarmland.checkExtraStartConditions` + `start` + `tick` +
/// `canStillUse` + `stop` (1.20.1). Retourne `true` si le comportement est
/// actif à l'issue du tick (le package WORK est alors suspendu, comme le
/// `RunOne` du Brain).
fn tick_harvest_farmland(
    state: &mut VillagerState,
    world: &mut World,
    position: Vector3<f32>,
    mob_griefing: bool,
    rng: &mut u32,
) -> bool {
    let now = state.game_time;
    if state.harvest.active {
        if state.harvest.time_worked_so_far >= HARVEST_DURATION {
            // `stop` : erase LOOK/WALK, timeWorkedSoFar=0, nextOkStartTime=now+40.
            if state.move_goal == VillagerMoveGoal::Farmland {
                clear_move(state);
            }
            state.look_target = None;
            state.harvest.time_worked_so_far = 0;
            state.harvest.next_ok_start_time = now + HARVEST_STOP_COOLDOWN;
            state.harvest.active = false;
            return false;
        }
        let above = state.harvest.above_farmland_pos;
        let within = above
            .map(|p| (center_dist_sq(p, position) as f64) < HARVEST_WORK_DISTANCE * HARVEST_WORK_DISTANCE)
            .unwrap_or(true);
        if above.is_none() || within {
            if let Some(pos) = above {
                if now > state.harvest.next_ok_start_time {
                    let blockstate = world.get_state_world(pos.x, pos.y, pos.z);
                    let block = crate::world::block::block_of_state(blockstate);
                    let name = crate::minecraft_data::block_name(block);
                    let below = world.get_state_world(pos.x, pos.y - 1, pos.z);
                    let below_name = crate::minecraft_data::block_name(
                        crate::world::block::block_of_state(below),
                    );
                    if crop_age_info(name).is_some() && crop_is_max_age(blockstate) {
                        // `Level.destroyBlock(pos, true, villager)`.
                        destroy_crop_block(state, world, pos, blockstate, rng);
                    }
                    if crate::world::block::is_air_state(blockstate)
                        && below_name == "farmland"
                        && state.has_farm_seeds()
                    {
                        let size = state.inventory.len();
                        for i in 0..size {
                            let stack = state.inventory[i];
                            if stack.is_empty() {
                                continue;
                            }
                            let Some(item_name) = crate::container::furnace::stack_name(stack)
                            else {
                                continue;
                            };
                            if !VILLAGER_PLANTABLE_SEEDS.contains(&item_name) {
                                continue;
                            }
                            let Some(block_name) = crop_block_for_seed(item_name) else {
                                continue;
                            };
                            let Some(block_id) = crate::minecraft_data::id_by_name(block_name)
                            else {
                                continue;
                            };
                            let placed = crate::world::block::default_state(block_id);
                            world.set_state_world(pos.x, pos.y, pos.z, placed);
                            crate::world::game_event::emit(
                                world,
                                crate::world::game_event::GameEvent::BlockPlace,
                                [pos.x as f64 + 0.5, pos.y as f64 + 0.5, pos.z as f64 + 0.5],
                                crate::world::game_event::GameEventContext::new(
                                    false,
                                    Some(placed),
                                ),
                            );
                            // `SoundEvents.CROP_PLANTED` = `item.crop.plant`.
                            state.pending_sounds.push("item.crop.plant");
                            let slot = &mut state.inventory[i];
                            slot.count = slot.count.saturating_sub(1);
                            if slot.count == 0 {
                                *slot = ItemStack::EMPTY;
                            }
                            break;
                        }
                    }
                    if crop_age_info(name).is_some() && !crop_is_max_age(blockstate) {
                        state.harvest.valid_farmland.retain(|p| *p != pos);
                        let next = pick_valid_farmland(state, rng);
                        state.harvest.above_farmland_pos = next;
                        if let Some(next) = next {
                            state.harvest.next_ok_start_time = now + HARVEST_RETRY_COOLDOWN;
                            set_move(
                                state,
                                VillagerMoveGoal::Farmland,
                                pos_vec(next),
                                HARVEST_SPEED_MODIFIER,
                                WANDER_TIMEOUT,
                            );
                            state.look_target = Some(pos_vec(next));
                        }
                    }
                }
            }
            state.harvest.time_worked_so_far += 1;
        }
        return true;
    }

    // `checkExtraStartConditions`.
    if !mob_griefing || state.profession() != Profession::Farmer {
        return false;
    }
    if state.secondary_job_site.is_empty() {
        return false;
    }
    // `VALUE_ABSENT(LOOK_TARGET / WALK_TARGET)` : pas de cible en cours.
    if state.target.is_some() || state.look_target.is_some() {
        return false;
    }
    let base = block_pos(position);
    state.harvest.valid_farmland.clear();
    for dy in -HARVEST_RADIUS..=HARVEST_RADIUS {
        for dx in -HARVEST_RADIUS..=HARVEST_RADIUS {
            for dz in -HARVEST_RADIUS..=HARVEST_RADIUS {
                let p = Pos::new(base.x + dx, base.y + dy, base.z + dz);
                if valid_harvest_pos(world, p) {
                    state.harvest.valid_farmland.push(p);
                }
            }
        }
    }
    let picked = pick_valid_farmland(state, rng);
    state.harvest.above_farmland_pos = picked;
    if picked.is_none() {
        return false;
    }
    state.harvest.active = true;
    state.harvest.time_worked_so_far = 0;
    // `start` : mémoire LOOK/WALK si `now > nextOkStartTime`.
    if now > state.harvest.next_ok_start_time {
        if let Some(above) = picked {
            state.look_target = Some(pos_vec(above));
            set_move(
                state,
                VillagerMoveGoal::Farmland,
                pos_vec(above),
                HARVEST_SPEED_MODIFIER,
                WANDER_TIMEOUT,
            );
        }
    }
    true
}

/// `Level.destroyBlock(pos, true, villager)` pour une culture : pose l'air,
/// tire `Block.dropResources` (table de butin `blocks/<culture>` sinon repli
/// Prismarine `minecraft_data::drops`) vers `pending_drops`, et émet
/// `GameEvent.BLOCK_DESTROY`.
fn destroy_crop_block(
    state: &mut VillagerState,
    world: &mut World,
    pos: Pos,
    blockstate: u16,
    rng: &mut u32,
) {
    let block = crate::world::block::block_of_state(blockstate);
    let name = crate::minecraft_data::block_name(block);
    let drops: Vec<ItemStack> = if crate::minecraft_data::loot::has_block_table(name) {
        let ctx = crate::minecraft_data::loot::LootContext::with_state(blockstate);
        crate::minecraft_data::loot::roll_block_drops(name, &ctx, rng)
            .into_iter()
            .map(|d| d.stack)
            .collect()
    } else {
        let mut out = Vec::new();
        for d in crate::minecraft_data::drops(block) {
            if crate::entity::rand01(rng) > d.chance {
                continue;
            }
            let span = d.max.saturating_sub(d.min);
            let extra = if span > 0 {
                ((crate::entity::rand01(rng) * (span + 1) as f32) as u32).min(span)
            } else {
                0
            };
            let count = (d.min + extra).min(crate::inventory::MAX_STACK as u32) as u8;
            if count == 0 {
                continue;
            }
            if let Some(b) = crate::minecraft_data::id_by_name(&d.item) {
                out.push(ItemStack::new(b, count));
            } else if let Some(i) = crate::minecraft_data::item_id_by_name(&d.item)
                .and_then(|i| u16::try_from(i).ok())
            {
                out.push(ItemStack::new_item(i, count));
            }
        }
        out
    };
    for drop in drops {
        state.spawn_at_location(drop);
    }
    world.set_state_world(pos.x, pos.y, pos.z, crate::world::chunk::BLOCK_AIR);
    crate::world::game_event::emit(
        world,
        crate::world::game_event::GameEvent::BlockDestroy,
        [pos.x as f64 + 0.5, pos.y as f64 + 0.5, pos.z as f64 + 0.5],
        crate::world::game_event::GameEventContext::new(false, Some(blockstate)),
    );
}

/// `HarvestFarmland.stop` : efface les cibles, remet `timeWorkedSoFar` à 0 et
/// arme `nextOkStartTime = now + 40`.
fn stop_harvest_farmland(state: &mut VillagerState, now: i64) {
    if !state.harvest.active {
        return;
    }
    if state.move_goal == VillagerMoveGoal::Farmland {
        clear_move(state);
    }
    state.look_target = None;
    state.harvest.time_worked_so_far = 0;
    state.harvest.next_ok_start_time = now + HARVEST_STOP_COOLDOWN;
    state.harvest.active = false;
}

/// `UseBonemeal.stop` : main vide et `lastBonemealingSession = tickCount`.
fn stop_use_bonemeal(state: &mut VillagerState, tick_count: i32) {
    if !state.bonemeal.active {
        return;
    }
    if state.move_goal == VillagerMoveGoal::Bonemeal {
        clear_move(state);
    }
    state.look_target = None;
    state.bonemeal.last_bonemealing_session = tick_count as i64;
    state.bonemeal.active = false;
}

/// `UseBonemeal.pickNextTarget` : scanne `(-1..=1)^3` autour de
/// `blockPosition` pour une culture `CropBlock` non mûre et en choisit une
/// par réservoir (`random.nextInt(i) == 0`).
fn pick_bonemeal_target(
    world: &World,
    position: Vector3<f32>,
    rng: &mut u32,
) -> Option<Pos> {
    let base = block_pos(position);
    let mut chosen: Option<Pos> = None;
    let mut count = 0u32;
    for dy in -1..=1 {
        for dx in -1..=1 {
            for dz in -1..=1 {
                let p = Pos::new(base.x + dx, base.y + dy, base.z + dz);
                let state = world.get_state_world(p.x, p.y, p.z);
                let block = crate::world::block::block_of_state(state);
                let name = crate::minecraft_data::block_name(block);
                if crop_age_info(name).is_some() && !crop_is_max_age(state) {
                    count += 1;
                    if crate::entity::rand_int(rng, count) == 0 {
                        chosen = Some(p);
                    }
                }
            }
        }
    }
    chosen
}

/// `UseBonemeal.setCurrentCropAsTarget` : LOOK_TARGET + WALK_TARGET(0.5, 1).
fn set_bonemeal_target(state: &mut VillagerState, crop: Pos) {
    state.look_target = Some(pos_vec(crop));
    set_move(
        state,
        VillagerMoveGoal::Bonemeal,
        pos_vec(crop),
        0.5,
        WANDER_TIMEOUT,
    );
}

/// `UseBonemeal` (1.20.1) : état `checkExtraStartConditions` / `start` /
/// `tick` / `canStillUse` / `stop`. `tick_count` correspond à
/// `Mob.tickCount` (`mob.age_ticks`). Retourne `true` si actif.
fn tick_use_bonemeal(
    state: &mut VillagerState,
    world: &mut World,
    position: Vector3<f32>,
    tick_count: i32,
    rng: &mut u32,
) -> bool {
    let now = state.game_time;
    if state.bonemeal.active {
        if state.bonemeal.time_worked_so_far >= BONEMEAL_DURATION
            || state.bonemeal.crop_pos.is_none()
        {
            // `stop` : main hand vidée (par le tick), lastBonemealingSession.
            if state.move_goal == VillagerMoveGoal::Bonemeal {
                clear_move(state);
            }
            state.look_target = None;
            state.bonemeal.last_bonemealing_session = tick_count as i64;
            state.bonemeal.active = false;
            return false;
        }
        let crop = state.bonemeal.crop_pos.unwrap();
        let within = (center_dist_sq(crop, position) as f64)
            < BONEMEAL_WORK_DISTANCE * BONEMEAL_WORK_DISTANCE;
        if now >= state.bonemeal.next_work_cycle_time && within {
            let mut found_slot = None;
            for (i, slot) in state.inventory.iter().enumerate() {
                if stack_is_named(*slot, "bone_meal") {
                    found_slot = Some(i);
                    break;
                }
            }
            if let Some(slot_index) = found_slot {
                if grow_crop_bonemeal(world, crop, rng) {
                    // `levelEvent(1505, pos, 0)` : `item.bone_meal.use`.
                    state.pending_sounds.push("item.bone_meal.use");
                    state.pending_particle_events.push(
                        VillagerParticleEvent::BoneMealGrowth { pos: crop, data: 0 },
                    );
                    let slot = &mut state.inventory[slot_index];
                    slot.count = slot.count.saturating_sub(1);
                    if slot.count == 0 {
                        *slot = ItemStack::EMPTY;
                    }
                    state.bonemeal.crop_pos = pick_bonemeal_target(world, position, rng);
                    if let Some(next) = state.bonemeal.crop_pos {
                        set_bonemeal_target(state, next);
                    }
                    state.bonemeal.next_work_cycle_time = now + BONEMEAL_CYCLE_TICKS;
                }
            }
            state.bonemeal.time_worked_so_far += 1;
        }
        return true;
    }

    // `checkExtraStartConditions`.
    if tick_count.rem_euclid(BONEMEAL_START_TICK_MOD) != 0 {
        return false;
    }
    if state.bonemeal.last_bonemealing_session != 0
        && state.bonemeal.last_bonemealing_session + BONEMEAL_SESSION_COOLDOWN
            > tick_count as i64
    {
        return false;
    }
    if state.count_item("bone_meal") <= 0 {
        return false;
    }
    let crop = pick_bonemeal_target(world, position, rng);
    state.bonemeal.crop_pos = crop;
    let Some(crop) = crop else {
        return false;
    };
    // `start`.
    state.bonemeal.active = true;
    state.bonemeal.time_worked_so_far = 0;
    state.bonemeal.next_work_cycle_time = now;
    set_bonemeal_target(state, crop);
    true
}

/// `ShowTradesToPlayer` (1.20.1) : `SetLookAndInteract(PLAYER, 4)` remplit
/// `INTERACTION_TARGET` (joueur à ≤ 4 blocs) ; le comportement affiche en
/// main le résultat des offres disponibles dont le coût correspond à l'item
/// tenu par le joueur, fait défiler toutes les 40 ticks et rend la main vide
/// après expiration de `lookTime` (900 si correspondance, sinon 40).
fn tick_show_trades(
    state: &mut VillagerState,
    equipment: &mut crate::entity::mob::EquippedItems,
    position: Vector3<f32>,
    player_pos: Option<Vector3<f32>>,
) {
    let Some(player_pos) = player_pos else {
        if state.show_trades.active
            || state.show_trades.interaction_target
            || state.show_trades.player_item_stack.is_some()
        {
            stop_show_trades(state, equipment);
        }
        return;
    };
    let dist_sq = (player_pos - position).magnitude2() as f64;
    // `SetLookAndInteract` (absent(INTERACTION_TARGET)) : joueur à ≤ 4 blocs.
    if !state.show_trades.interaction_target
        && dist_sq <= (LOOK_AND_INTERACT_RANGE * LOOK_AND_INTERACT_RANGE) as f64
    {
        state.show_trades.interaction_target = true;
    }
    if !state.show_trades.interaction_target {
        if state.show_trades.active {
            stop_show_trades(state, equipment);
        }
        return;
    }
    // `canStillUse` : `checkExtraStartConditions` && lookTime > 0 &&
    // INTERACTION_TARGET présent. Si le comportement n'est pas actif, sa
    // condition de démarrage est la même (`checkExtraStartConditions`).
    let can_use = dist_sq <= SHOW_TRADES_DISTANCE_SQ && state.show_trades.interaction_target;
    if state.show_trades.active {
        if !can_use || state.show_trades.look_time <= 0 {
            stop_show_trades(state, equipment);
            return;
        }
    } else if can_use {
        // `start`.
        state.show_trades.active = true;
        state.show_trades.cycle_counter = 0;
        state.show_trades.display_index = 0;
        state.show_trades.look_time = SHOW_TRADES_START_LOOK_TIME;
    } else {
        return;
    }

    // `tick` : regarde le joueur (`EntityTracker(player, true)`).
    state.look_target = Some(player_pos);
    // `findItemsToDisplay`.
    let held = state.player_main_hand;
    let changed = match state.show_trades.player_item_stack {
        None => true,
        Some(prev) => !(prev.same_kind(held) && prev.is_empty() == held.is_empty()),
    };
    if changed {
        state.show_trades.player_item_stack = Some(held);
        state.show_trades.display_items.clear();
        if !held.is_empty() {
            for (index, offer) in state.offers.iter().enumerate() {
                if state.remaining_uses(index) == 0 {
                    continue;
                }
                let matches = offer.buy.same_kind(held)
                    || offer.buy2.is_some_and(|b| b.same_kind(held));
                if matches {
                    state.show_trades.display_items.push(offer.sell);
                }
            }
            if !state.show_trades.display_items.is_empty() {
                state.show_trades.look_time = SHOW_TRADES_MAX_LOOK_TIME;
                display_as_held_item(
                    equipment,
                    state.show_trades.display_items[0],
                );
            }
        }
    }
    if !state.show_trades.display_items.is_empty() {
        // `displayCyclingItems`.
        if state.show_trades.display_items.len() >= 2 {
            state.show_trades.cycle_counter += 1;
            if state.show_trades.cycle_counter >= SHOW_TRADES_CYCLE_TICKS {
                state.show_trades.cycle_counter = 0;
                let len = state.show_trades.display_items.len();
                state.show_trades.display_index =
                    (state.show_trades.display_index + 1) % len;
                let item = state.show_trades.display_items
                    [state.show_trades.display_index.min(len - 1)];
                display_as_held_item(equipment, item);
            }
        }
    } else {
        clear_held_item(equipment);
        state.show_trades.look_time = state.show_trades.look_time.min(SHOW_TRADES_START_LOOK_TIME);
    }
    state.show_trades.look_time -= 1;
}

fn stop_show_trades(
    state: &mut VillagerState,
    equipment: &mut crate::entity::mob::EquippedItems,
) {
    state.show_trades.interaction_target = false;
    state.show_trades.active = false;
    state.show_trades.player_item_stack = None;
    state.show_trades.display_items.clear();
    clear_held_item(equipment);
}

fn display_as_held_item(
    equipment: &mut crate::entity::mob::EquippedItems,
    stack: ItemStack,
) {
    equipment.main_hand.stack = stack;
    equipment.main_hand.meta = None;
    equipment.main_hand.raw = None;
    equipment.main_hand.drop_chance = 0.0;
}

fn clear_held_item(equipment: &mut crate::entity::mob::EquippedItems) {
    equipment.main_hand.stack = ItemStack::EMPTY;
    equipment.main_hand.meta = None;
    equipment.main_hand.raw = None;
    equipment.main_hand.drop_chance = DEFAULT_HAND_DROP_CHANCE;
}

/// `GiveGiftToHero` : noms des tables de butin `gifts` par métier. `None`
/// pour `None`/`Nitwit` (loot `wheat_seeds` par défaut).
pub fn hero_gift_loot_table(profession: Profession) -> Option<&'static str> {
    Some(match profession {
        Profession::Armorer => "gameplay/hero_of_the_village/armorer_gift",
        Profession::Butcher => "gameplay/hero_of_the_village/butcher_gift",
        Profession::Cartographer => "gameplay/hero_of_the_village/cartographer_gift",
        Profession::Cleric => "gameplay/hero_of_the_village/cleric_gift",
        Profession::Farmer => "gameplay/hero_of_the_village/farmer_gift",
        Profession::Fisherman => "gameplay/hero_of_the_village/fisherman_gift",
        Profession::Fletcher => "gameplay/hero_of_the_village/fletcher_gift",
        Profession::Leatherworker => "gameplay/hero_of_the_village/leatherworker_gift",
        Profession::Librarian => "gameplay/hero_of_the_village/librarian_gift",
        Profession::Mason => "gameplay/hero_of_the_village/mason_gift",
        Profession::Shepherd => "gameplay/hero_of_the_village/shepherd_gift",
        Profession::Toolsmith => "gameplay/hero_of_the_village/toolsmith_gift",
        Profession::Weaponsmith => "gameplay/hero_of_the_village/weaponsmith_gift",
        Profession::None | Profession::Nitwit => return None,
    })
}

/// `GiveGiftToHero.getItemToThrow` : bébé → coquelicot ; métier dans `GIFTS`
/// → table `gameplay/hero_of_the_village/<métier>_gift` ; sinon graines de
/// blé.
pub fn hero_gift_items(
    state: &VillagerState,
    baby: bool,
    rng: &mut u32,
) -> Vec<ItemStack> {
    if baby {
        return vec![named_stack("poppy", 1)];
    }
    if let Some(table) = hero_gift_loot_table(state.profession()) {
        return crate::minecraft_data::loot::roll(table, rng);
    }
    vec![named_stack("wheat_seeds", 1)]
}

fn stop_give_gift(state: &mut VillagerState, rng: &mut u32) {
    state.gift.time_until_next_gift =
        GIFT_MIN_TIME + crate::entity::rand_int(rng, GIFT_TIME_SPAN) as i32;
    state.gift.active = false;
    state.gift.gift_given_during_this_run = false;
    if state.move_goal == VillagerMoveGoal::Player {
        clear_move(state);
    }
    state.look_target = None;
}

/// `GiveGiftToHero` (1.20.1) : quand un joueur avec `HERO_OF_THE_VILLAGE`
/// est visible à ≤ 16 blocs (ligne de vue), attend `timeUntilNextGift`, le
/// regarde, s'approche à moins de 5 blocs (arrêt 5, vitesse 0.5), puis après
/// 20 ticks jette les items de la table de cadeaux. `NEAREST_VISIBLE_PLAYER`
/// est approché par `player_pos` + `hero_amp` (l'app fournit l'effet).
fn tick_give_gift_to_hero(
    state: &mut VillagerState,
    world: &World,
    position: Vector3<f32>,
    player_pos: Option<Vector3<f32>>,
    hero_amp: Option<i32>,
    baby: bool,
    now: i64,
    rng: &mut u32,
) {
    let visible = match (hero_amp, player_pos) {
        (Some(_), Some(p)) => {
            let d2 = (p - position).magnitude2() as f64;
            d2 <= PLAYER_SENSOR_DISTANCE * PLAYER_SENSOR_DISTANCE
                && crate::entity::ai::behaviors::has_line_of_sight(
                    world,
                    position + Vector3::new(0.0, 1.62, 0.0),
                    p + Vector3::new(0.0, 1.62, 0.0),
                )
        }
        _ => false,
    };
    if !visible {
        if state.gift.active {
            stop_give_gift(state, rng);
        }
        return;
    }
    let player = player_pos.unwrap();
    if state.gift.active {
        if state.gift.gift_given_during_this_run {
            stop_give_gift(state, rng);
            return;
        }
        // `tick` : regarde le héros.
        state.look_target = Some(player);
        let a = block_pos(position);
        let b = block_pos(player);
        let dist_sq = pos_dist_sq(a, b);
        if dist_sq < (GIFT_THROW_DISTANCE * GIFT_THROW_DISTANCE) as f64 {
            if now - state.gift.time_since_start > GIFT_HEAD_TURN_DELAY {
                let items = hero_gift_items(state, baby, rng);
                for stack in items {
                    state.spawn_at_location(stack);
                }
                state.gift.gift_given_during_this_run = true;
            }
        } else {
            set_move(
                state,
                VillagerMoveGoal::Player,
                player,
                GIFT_SPEED_MODIFIER,
                WANDER_TIMEOUT,
            );
            state.look_target = Some(player);
        }
        return;
    }
    // `checkExtraStartConditions`.
    if state.gift.time_until_next_gift > 0 {
        state.gift.time_until_next_gift -= 1;
        return;
    }
    // `start`.
    state.gift.gift_given_during_this_run = false;
    state.gift.time_since_start = now;
    state.gift.active = true;
    state.look_target = Some(player);
}

/// `TradeWithVillager.figureOutWhatIAmWillingToTrade` : objets demandés par
/// l'autre métier que le sien ne demande pas.
pub fn willing_to_trade_items(from: &VillagerState, to: &VillagerState) -> Vec<&'static str> {
    let mine = from.profession().requested_items();
    to.profession()
        .requested_items()
        .iter()
        .copied()
        .filter(|item| !mine.contains(item))
        .collect()
}

/// `TradeWithVillager.throwHalfStack` : trouve le premier slot contenant un
/// item autorisé avec `count > maxStack/2` (jette `count/2`) ou `count > 24`
/// (jette `count - 24`), le retire et le jette vers `target`.
fn throw_half_stack(
    state: &mut VillagerState,
    names: &[&str],
    target: Vector3<f32>,
) -> Option<ItemStack> {
    let _ = target;
    let size = state.inventory.len();
    let mut thrown = None;
    for i in 0..size {
        let stack = state.inventory[i];
        if stack.is_empty() {
            continue;
        }
        let Some(name) = crate::container::furnace::stack_name(stack) else {
            continue;
        };
        if !names.contains(&name) {
            continue;
        }
        let max = stack.max_stack().max(1) as i32;
        let count = stack.count as i32;
        let take = if count > max / 2 {
            count / 2
        } else if count > 24 {
            count - 24
        } else {
            continue;
        };
        let slot = &mut state.inventory[i];
        slot.count = (count - take) as u8;
        if slot.count == 0 {
            *slot = ItemStack::EMPTY;
        }
        thrown = Some(ItemStack {
            count: take as u8,
            ..stack
        });
        break;
    }
    if let Some(stack) = thrown {
        // `BehaviorUtils.throwItem(villager, stack, other.position())` : le
        // moteur dépose la pile au sol via `pending_drops` (pas de vélocité).
        state.spawn_at_location(stack);
    }
    thrown
}

/// `TradeWithVillager.tick` (1.20.1) : à ≤ `sqrt(5)` blocs d'un autre
/// villageois, partage les potins (`Villager.gossip`), donne la moitié d'une
/// pile de nourriture si excès (fermier ou autre affamé), donne la moitié du
/// blé si l'autre est fermier et qu'on en a plus de 32, puis donne la moitié
/// des objets que l'autre demande. Retourne `true` si l'échange a eu lieu.
pub fn trade_with_villager(
    state: &mut VillagerState,
    other: &mut VillagerState,
    state_pos: Vector3<f32>,
    other_pos: Vector3<f32>,
    rng: &mut u32,
    game_time: i64,
) -> bool {
    // `if (!(villager.distanceToSqr(other) > 5.0D))`.
    if ((other_pos - state_pos).magnitude2() as f64) > TRADE_WITH_VILLAGER_DISTANCE_SQ {
        return false;
    }
    // `BehaviorUtils.lockGazeAndWalkToEachOther(villager, 0.5F)`.
    state.look_target = Some(other_pos);
    other.look_target = Some(state_pos);
    if (other_pos - state_pos).magnitude() > TRADE_STOP_DISTANCE {
        set_move(
            state,
            VillagerMoveGoal::Socialize,
            other_pos,
            ACTIVITY_SPEED_MODIFIER,
            WANDER_TIMEOUT,
        );
        set_move(
            other,
            VillagerMoveGoal::Socialize,
            state_pos,
            ACTIVITY_SPEED_MODIFIER,
            WANDER_TIMEOUT,
        );
    }
    state.gossip(other, rng, game_time);
    let food_names: Vec<&str> = FOOD_POINTS.iter().map(|(n, _)| *n).collect();
    if state.has_excess_food()
        && (state.profession() == Profession::Farmer || other.wants_more_food())
    {
        let _ = throw_half_stack(state, &food_names, other_pos);
    }
    if other.profession() == Profession::Farmer && state.count_item("wheat") > 32 {
        let _ = throw_half_stack(state, &["wheat"], other_pos);
    }
    let trades = willing_to_trade_items(state, other);
    if !trades.is_empty() {
        let has_any = trades.iter().any(|item| state.count_item(item) > 0);
        if has_any {
            let _ = throw_half_stack(state, &trades, other_pos);
        }
    }
    true
}

/// `RaidManager` → mémoire de raid d'un villageois (`SetRaidStatus` /
/// `ResetRaidStatus`) : `None` sans raid (ou raid arrêté/en défaite) ;
/// `victory` si `Raid.isVictory()` ; sinon `RAID` si la première vague est
/// apparue et qu'on n'est pas entre deux vagues, `PRE_RAID` sinon.
pub fn raid_memory_at(
    raids: &crate::world::raid::RaidManager,
    position: Vector3<f32>,
) -> Option<VillagerRaidMemory> {
    let pos = block_pos(position);
    let raid = raids.raid_at(pos)?;
    if raid.is_stopped() || raid.is_loss() {
        return None;
    }
    if raid.is_victory() {
        return Some(VillagerRaidMemory {
            activity: Some(VillagerRaidActivity::Raid),
            victory: true,
            active: false,
        });
    }
    let first_wave = raid.groups_spawned() > 0;
    let between = raid.waiting_for_next_wave();
    let activity = if first_wave && !between {
        VillagerRaidActivity::Raid
    } else {
        VillagerRaidActivity::PreRaid
    };
    Some(VillagerRaidMemory {
        activity: Some(activity),
        victory: false,
        active: raid.is_active() && !raid.is_over(),
    })
}

/// Contexte fourni par l'app à chaque tick villageois (une ligne de
/// `app::mobs::update_mobs`) : effet Héros du Village du joueur, item en main,
/// et raid couvrant le villageois.
pub fn sync_app_context(
    state: &mut VillagerState,
    hero_of_village: Option<crate::world::raid::HeroOfTheVillage>,
    held_stack: ItemStack,
    raids: &crate::world::raid::RaidManager,
    position: Vector3<f32>,
) {
    state.hero_of_the_village = hero_of_village
        .filter(|hero| !hero.expired())
        .map(|hero| hero.amplifier());
    state.player_main_hand = held_stack;
    state.raid = raid_memory_at(raids, position).unwrap_or_default();
}

/// Tirage de village : profession selon le biome + position autour de
/// `center` (rayon `radius`). Utilisé par [`crate::app::mobs`] /
/// l'agent structures via `spawn_village_villagers`.
pub fn spawn_village_villager(
    center: Vector3<f32>,
    radius: f32,
    biome: Option<&str>,
    profession: Option<Profession>,
    rng: &mut u32,
) -> Mob {
    let profession = profession.unwrap_or_else(|| profession_for_biome(biome));
    let angle = crate::entity::rand01(rng) * std::f32::consts::TAU;
    let dist = 1.0 + crate::entity::rand01(rng) * radius.max(0.0);
    let pos = Vector3::new(
        center.x + angle.cos() * dist,
        center.y,
        center.z + angle.sin() * dist,
    );
    spawn_villager(profession, biome, pos, rng)
}

/// Générateur gaussien local (Box-Muller, équivalent distributif de
/// `RandomSource.nextGaussian`, sans cache inter-appels).
fn next_gaussian(rng: &mut u32) -> f32 {
    let u1 = crate::entity::rand01(rng).max(f32::MIN_POSITIVE);
    let u2 = crate::entity::rand01(rng);
    (-2.0 * u1.ln()).sqrt() * (std::f32::consts::TAU * u2).cos()
}

/// `AbstractVillager.addParticlesAroundSelf` : 5 particules du type demandé
/// dans l'AABB du villageois, `getRandomY() + 1.0`, vitesse gaussienne 0.02.
fn push_around_self(
    state: &mut VillagerState,
    kind: VillagerParticleKind,
    position: Vector3<f32>,
    width: f32,
    height: f32,
    rng: &mut u32,
) {
    for _ in 0..5 {
        let vx = next_gaussian(rng) * 0.02;
        let vy = next_gaussian(rng) * 0.02;
        let vz = next_gaussian(rng) * 0.02;
        let x = position.x + width * (2.0 * crate::entity::rand01(rng) - 1.0);
        let y = position.y + height * crate::entity::rand01(rng) + 1.0;
        let z = position.z + width * (2.0 * crate::entity::rand01(rng) - 1.0);
        state.pending_particles.push(VillagerParticle {
            kind,
            position: Vector3::new(x, y, z),
            velocity: Vector3::new(vx, vy, vz),
        });
    }
}

/// `BoneMealItem.addGrowthParticles(level, pos, data)` (`levelEvent 1505`) :
/// particules `HAPPY_VILLAGER` autour du bloc (×3 et rayon 3 pour l'eau ou un
/// bloc solide plein ; le centre du bloc reçoit une particule supplémentaire).
fn resolve_bone_meal_growth_particles(
    state: &mut VillagerState,
    world: &World,
    pos: Pos,
    data: i32,
    rng: &mut u32,
) {
    let mut count = if data == 0 { 15 } else { data };
    let block_state = world.get_state_world(pos.x, pos.y, pos.z);
    if crate::world::block::is_air_state(block_state) {
        return;
    }
    let block = crate::world::block::block_of_state(block_state);
    let name = crate::minecraft_data::block_name(block);
    let mut target = pos;
    let (mut d0, d1): (f64, f64);
    if name == "water" {
        count *= 3;
        d0 = 3.0;
        d1 = 1.0;
    } else if crate::registry::is_full_cube(block) {
        // `blockstate.isSolidRender(...)` : approximate par cube plein.
        target.y += 1;
        count *= 3;
        d0 = 3.0;
        d1 = 1.0;
    } else {
        d0 = 0.5;
        d1 = crate::physics::collision::block_collision_boxes_for_state(block_state)
            .iter()
            .map(|b| f64::from(b[4]))
            .fold(0.0f64, f64::max);
    }
    state.pending_particles.push(VillagerParticle {
        kind: VillagerParticleKind::HappyVillager,
        position: Vector3::new(
            target.x as f32 + 0.5,
            target.y as f32 + 0.5,
            target.z as f32 + 0.5,
        ),
        velocity: Vector3::new(0.0, 0.0, 0.0),
    });
    for _ in 0..count {
        let vx = next_gaussian(rng) as f64 * 0.02;
        let vy = next_gaussian(rng) as f64 * 0.02;
        let vz = next_gaussian(rng) as f64 * 0.02;
        let d5 = 0.5 - d0;
        let pxx = f64::from(target.x) + d5 + f64::from(crate::entity::rand01(rng)) * d0 * 2.0;
        let pyy = f64::from(target.y) + f64::from(crate::entity::rand01(rng)) * d1;
        let pzz = f64::from(target.z) + d5 + f64::from(crate::entity::rand01(rng)) * d0 * 2.0;
        let below = world.get_block_world(
            pxx.floor() as i32,
            pyy.floor() as i32 - 1,
            pzz.floor() as i32,
        );
        if below != crate::world::chunk::BLOCK_AIR {
            state.pending_particles.push(VillagerParticle {
                kind: VillagerParticleKind::HappyVillager,
                position: Vector3::new(pxx as f32, pyy as f32, pzz as f32),
                velocity: Vector3::new(vx as f32, vy as f32, vz as f32),
            });
        }
    }
}

/// Résout les événements de particules différés en particules concrètes.
fn resolve_villager_particle_events(
    state: &mut VillagerState,
    world: &World,
    position: Vector3<f32>,
    width: f32,
    height: f32,
    rng: &mut u32,
) {
    let events = std::mem::take(&mut state.pending_particle_events);
    for event in events {
        match event {
            VillagerParticleEvent::HappyAroundSelf => {
                push_around_self(
                    state,
                    VillagerParticleKind::HappyVillager,
                    position,
                    width,
                    height,
                    rng,
                );
            }
            VillagerParticleEvent::HeartAroundSelf => {
                push_around_self(
                    state,
                    VillagerParticleKind::Heart,
                    position,
                    width,
                    height,
                    rng,
                );
            }
            VillagerParticleEvent::AngryAroundSelf => {
                push_around_self(
                    state,
                    VillagerParticleKind::AngryVillager,
                    position,
                    width,
                    height,
                    rng,
                );
            }
            VillagerParticleEvent::BoneMealGrowth { pos, data } => {
                resolve_bone_meal_growth_particles(state, world, pos, data, rng);
            }
        }
    }
}

/// `BellBlockEntity.updateEntities` côté villageois : une cloche qui vient de
/// tinter (`shaking` et `ticks <= 1`) pose `HEARD_BELL_TIME = game_time` sur
/// les villageois à ≤ 32 blocs (au plus une fois par 60 ticks). Retourne le
/// nombre de villageois marqués.
pub fn hear_bells(mobs: &mut [Mob], world: &World) -> usize {
    use crate::world::block_entity::{self, BlockEntity, BlockEntityKind};
    let positions = block_entity::positions_of(BlockEntityKind::Bell);
    let mut ringing: Vec<Vector3<f32>> = Vec::new();
    for pos in positions {
        // Le registre des block entities est global au processus : ignorer une
        // cloche enregistrée dans un autre monde (ou un bloc devenu autre
        // chose) pour ne faire entendre que les cloches réellement présentes
        // dans ce `World`.
        let state = world.get_state_world(pos.0, pos.1, pos.2);
        if !crate::world::block_entity::bell::is_bell_block(
            crate::world::block::block_of_state(state),
        ) {
            continue;
        }
        if let Some(BlockEntity::Bell(b)) = block_entity::get(pos) {
            if b.shaking && b.ticks <= 1 {
                ringing.push(Vector3::new(
                    pos.0 as f32 + 0.5,
                    pos.1 as f32 + 0.5,
                    pos.2 as f32 + 0.5,
                ));
            }
        }
    }
    if ringing.is_empty() {
        return 0;
    }
    let _ = world;
    let mut marked = 0;
    for mob in mobs.iter_mut() {
        if mob.villager.is_none() || mob.is_dead() || mob.discarded {
            continue;
        }
        let Some(state) = mob.villager.as_mut() else {
            continue;
        };
        let near = ringing.iter().any(|bell| {
            (mob.position - *bell).magnitude2() as f64 <= BELL_HEAR_RADIUS * BELL_HEAR_RADIUS
        });
        if near
            && state
                .heard_bell_time
                .map_or(true, |last| state.game_time - last >= BELL_RING_COOLDOWN_TICKS)
        {
            state.heard_bell_time = Some(state.game_time);
            marked += 1;
        }
    }
    marked
}

/// `NearestItemSensor.doTick` pour les villageois : item le plus proche
/// (`WANTED_ITEMS` ou `requestedItems` du métier) dans l'AABB gonflée de
/// `(32, 16, 32)`, à ≤ 32 blocs, avec ligne de vue. Écrit
/// `VillagerState::wanted_item`.
pub fn assign_villager_wanted_items(
    mobs: &mut [Mob],
    items: &[crate::entity::ItemEntity],
    world: &World,
) {
    for mob in mobs.iter_mut() {
        if mob.villager.is_none() {
            continue;
        }
        if mob.is_dead() || mob.discarded {
            if let Some(state) = mob.villager.as_mut() {
                state.wanted_item = None;
            }
            continue;
        }
        let eye = mob.eye_position();
        let mob_pos = mob.position;
        let bb = mob.aabb();
        let Some(state) = mob.villager.as_mut() else {
            continue;
        };
        state.wanted_item = None;
        let min_x = bb.min.x - WANTED_ITEM_SENSOR_XZ;
        let max_x = bb.max.x + WANTED_ITEM_SENSOR_XZ;
        let min_y = bb.min.y - WANTED_ITEM_SENSOR_Y;
        let max_y = bb.max.y + WANTED_ITEM_SENSOR_Y;
        let min_z = bb.min.z - WANTED_ITEM_SENSOR_XZ;
        let max_z = bb.max.z + WANTED_ITEM_SENSOR_XZ;
        let mut best: Option<(f32, Vector3<f32>)> = None;
        for item in items {
            if item.item_id == 0 || item.count == 0 {
                continue;
            }
            let ib = item.aabb();
            if ib.max.x < min_x
                || ib.min.x > max_x
                || ib.max.y < min_y
                || ib.min.y > max_y
                || ib.max.z < min_z
                || ib.min.z > max_z
            {
                continue;
            }
            let stack = crate::inventory::pickup_stack(
                item.item_id,
                item.block_id,
                item.count,
            );
            if !state.wants_to_pick_up(stack) {
                continue;
            }
            let d2 = (item.position - mob_pos).magnitude2();
            if f64::from(d2) > WANTED_ITEM_SENSOR_DISTANCE * WANTED_ITEM_SENSOR_DISTANCE {
                continue;
            }
            if best.is_some_and(|(bd, _)| d2 >= bd) {
                continue;
            }
            let target = item.position + Vector3::new(0.0, 0.125, 0.0);
            if crate::entity::ai::behaviors::has_line_of_sight(world, eye, target) {
                best = Some((d2, item.position));
            }
        }
        state.wanted_item = best.map(|(_, pos)| pos);
    }
}

/// Passe de ramassage villageoise (`Mob.aiStep` → `InventoryCarrier.pickUpItem`
/// pour `Villager.wantsToPickUp`) : AABB gonflée de `(1, 0, 1)`, items sans
/// `pickupDelay`, `mobGriefing` requis, `SimpleContainer(8)` de l'état.
/// Retourne le nombre d'items ramassés.
pub fn villager_pickup_items(
    mobs: &mut [Mob],
    items: &mut Vec<crate::entity::ItemEntity>,
    mob_griefing: bool,
) -> usize {
    villager_pickup_items_with_events(mobs, items, mob_griefing).0
}

/// Variante de [`villager_pickup_items`] qui renvoie aussi les événements
/// `LivingEntity.onItemPickup` (`InventoryCarrier.pickUpItem`) pour les piles
/// jetées par le joueur : `(index du mob, pile d'origine, méta)` dans l'ordre
/// des ramassages, consommés par `App::advancement_mob_picked_up_thrown_item`.
pub fn villager_pickup_items_with_events(
    mobs: &mut [Mob],
    items: &mut Vec<crate::entity::ItemEntity>,
    mob_griefing: bool,
) -> (
    usize,
    Vec<(
        usize,
        crate::inventory::ItemStack,
        Option<crate::minecraft_data::ItemMeta>,
    )>,
) {
    let mut pickup_events = Vec::new();
    if !mob_griefing || items.is_empty() {
        return (0, pickup_events);
    }
    let mut picked = 0usize;
    for (mob_index, mob) in mobs.iter_mut().enumerate() {
        if mob.villager.is_none() || mob.is_dead() || mob.discarded {
            continue;
        }
        let bb = mob.aabb();
        let reach = crate::physics::Aabb {
            min: cgmath::Point3::new(bb.min.x - 1.0, bb.min.y, bb.min.z - 1.0),
            max: cgmath::Point3::new(bb.max.x + 1.0, bb.max.y, bb.max.z + 1.0),
        };
        let Some(state) = mob.villager.as_mut() else {
            continue;
        };
        for item in items.iter_mut() {
            if item.count == 0 || item.pickup_delay > 0 || item.item_id == 0 {
                continue;
            }
            if !reach.intersects(&item.aabb()) {
                continue;
            }
            let stack = crate::inventory::pickup_stack(item.item_id, item.block_id, item.count);
            if stack.is_empty() || !state.wants_to_pick_up(stack) {
                continue;
            }
            let total = u32::from(stack.count);
            let left = state.pick_up_item(stack);
            let taken = total.saturating_sub(u32::from(left.count));
            if taken > 0 {
                if item.owner == Some(crate::entity::ItemOwner::Player) {
                    // `InventoryCarrier.pickUpItem` : `onItemPickup` avant
                    // `addItem`, pile entière d'origine.
                    pickup_events.push((mob_index, stack, item.meta.clone()));
                }
                item.count = item.count.saturating_sub(taken);
                picked += taken as usize;
            }
        }
    }
    if picked > 0 {
        items.retain(|item| item.count > 0);
    }
    (picked, pickup_events)
}

/// Éligibilité d'un villageois aux packages MEET/IDLE pour
/// `TradeWithVillager` / `InteractWith` (adultes, sans panique/raid/HIDE,
/// sans cible de marche étrangère).
fn social_eligible(mob: &Mob) -> bool {
    mob.kind == MobKind::Villager
        && !mob.baby
        && !mob.is_dead()
        && !mob.discarded
        && mob.villager.as_ref().is_some_and(|s| {
            matches!(s.schedule, VillagerSchedule::Idle | VillagerSchedule::Meet)
                && s.raid.activity.is_none()
                && s.heard_bell_time.is_none()
                && !s.sleeping
                && !s.trading
                && !matches!(
                    s.activity,
                    VillagerActivity::Panic
                        | VillagerActivity::Trade
                        | VillagerActivity::Hide
                )
                && (s.target.is_none() || s.move_goal == VillagerMoveGoal::Socialize)
        })
}

/// Indices des villageois d'un ensemble de mobs, dans l'ordre croissant des
/// indices (même ordre que le balayage historique `0..mobs.len()`).
///
/// Les passes inter-villageois (`villager_social_tick`,
/// `villager_breeding_tick`, `share_villager_gossip`, `tick_village_golems`)
/// ne parcourent plus tous les mobs pour chaque villageois : avec beaucoup
/// d'animaux/monstres autour d'un village, les paires et recherches de cible
/// coûtaient O(villageois × mobs) par tick. L'ordre croissant et les filtres
/// internes restent strictement identiques, donc les mêmes paires sont
/// traitées dans le même ordre et les tirages RNG sont inchangés.
fn villager_indices(mobs: &[Mob]) -> Vec<usize> {
    mobs.iter()
        .enumerate()
        .filter(|(_, mob)| mob.kind == MobKind::Villager)
        .map(|(i, _)| i)
        .collect()
}

/// Indices des chats, dans l'ordre croissant des indices.
fn cat_indices(mobs: &[Mob]) -> Vec<usize> {
    mobs.iter()
        .enumerate()
        .filter(|(_, mob)| mob.kind == MobKind::Cat)
        .map(|(i, _)| i)
        .collect()
}

/// Première occurrence de chaque `Mob::uid` (indices croissants) : équivalent
/// exact de `mobs.iter().position(|m| m.uid == uid)` sans balayage linéaire
/// répété pour chaque villageois en reproduction/socialisation.
fn first_uid_indices(mobs: &[Mob]) -> HashMap<u64, usize> {
    let mut map = HashMap::with_capacity(mobs.len());
    for (i, mob) in mobs.iter().enumerate() {
        map.entry(mob.uid).or_insert(i);
    }
    map
}

/// Un villageois `target` est-il dans le champ du capteur
/// `NearestLivingEntitySensor` (AABB gonflée de 16) et visible (ligne de
/// vue des yeux) du villageois `observer` ?
fn villager_visible(world: &World, observer: &Mob, target: &Mob, range: f32) -> bool {
    if observer.uid == target.uid {
        return false;
    }
    let dx = (target.position.x - observer.position.x).abs();
    let dz = (target.position.z - observer.position.z).abs();
    let dy = (target.position.y - observer.position.y).abs();
    let hx = range + (observer.width() + target.width()) * 0.5;
    let hy = range + observer.height() + target.height();
    if dx > hx || dz > hx || dy > hy {
        return false;
    }
    crate::entity::ai::behaviors::has_line_of_sight(
        world,
        observer.eye_position(),
        target.eye_position(),
    )
}

/// Package PLAY actif pour `PlayTagWithOtherKids` (bébé villageois vivant,
/// emploi du temps PLAY, hors panique/raid/HIDE/commerce).
fn play_active(mob: &Mob) -> bool {
    mob.kind == MobKind::Villager
        && mob.baby
        && !mob.is_dead()
        && !mob.discarded
        && mob.villager.as_ref().is_some_and(|s| {
            s.schedule == VillagerSchedule::Play
                && !s.sleeping
                && !s.trading
                && s.raid.activity.is_none()
                && s.heard_bell_time.is_none()
                && !matches!(
                    s.activity,
                    VillagerActivity::Panic | VillagerActivity::Trade | VillagerActivity::Hide
                )
        })
}

/// `SocializeAtBell` : adulte en activité MEET avec cloche, sans cible
/// d'interaction, hors panique/raid/HIDE/commerce.
fn bell_social_eligible(mob: &Mob) -> bool {
    mob.kind == MobKind::Villager
        && !mob.baby
        && !mob.is_dead()
        && !mob.discarded
        && mob.villager.as_ref().is_some_and(|s| {
            s.schedule == VillagerSchedule::Meet
                && s.meeting.is_some()
                && s.interaction_target.is_none()
                && !s.sleeping
                && !s.trading
                && s.raid.activity.is_none()
                && s.heard_bell_time.is_none()
                && !matches!(
                    s.activity,
                    VillagerActivity::Panic | VillagerActivity::Trade | VillagerActivity::Hide
                )
        })
}

/// `ServerLevel.isVillage(BlockPos)` (`sectionsToVillage <= 1`) : délégué à
/// `World::is_village_at` (POI de village occupés, distance de Manhattan en
/// sections 16³) — corrige l'ancienne boîte en coordonnées de blocs qui
/// comptait à tort les sections négatives et les sections diagonales.
fn is_close_to_village(world: &World, pos: Vector3<f32>) -> bool {
    world.is_village_at(Pos::new(
        pos.x.floor() as i32,
        pos.y.floor() as i32,
        pos.z.floor() as i32,
    ))
}

/// `LandRandomPos.getPos(mob, xz, y)` simplifié : jusqu'à 10 candidats
/// (`DefaultRandomPos`), remontée hors sol (`movePosUpOutOfSolid`), rejet de
/// l'eau, de la lave/du feu (`hasMalus`) et d'une destination instable
/// (bloc du dessous non solide). Écart : `GoalUtils.isRestricted` n'est pas
/// évalué (pas de bordure de village dans le moteur).
fn land_random_pos(
    world: &World,
    from: Vector3<f32>,
    rng: &mut u32,
    xz: f32,
    y: i32,
) -> Option<Vector3<f32>> {
    let min_y = world.dimension.min_y();
    let max_y = world.dimension.min_y() + world.dimension.height();
    for _ in 0..10 {
        let cand = crate::entity::ai::behaviors::random_candidate(from, rng, xz, 0.0, y);
        let bx = cand.x.floor() as i32;
        let bz = cand.z.floor() as i32;
        let mut by = cand.y.floor() as i32;
        if by < min_y || by >= max_y {
            continue;
        }
        while by < max_y
            && crate::world::chunk::Chunk::is_solid(world.get_block_world(bx, by, bz))
        {
            by += 1;
        }
        if by >= max_y {
            continue;
        }
        let feet = world.get_block_world(bx, by, bz);
        let above = world.get_block_world(bx, by + 1, bz);
        let below = world.get_block_world(bx, by - 1, bz);
        use crate::world::chunk::{BLOCK_LAVA, BLOCK_WATER};
        if feet == BLOCK_WATER
            || above == BLOCK_WATER
            || below == BLOCK_WATER
            || feet == BLOCK_LAVA
            || above == BLOCK_LAVA
            || below == BLOCK_LAVA
        {
            continue;
        }
        let malus = |id: u16| {
            let name = crate::minecraft_data::block_name(id);
            name == "fire" || name == "soul_fire"
        };
        if malus(feet) || malus(above) {
            continue;
        }
        if !crate::world::chunk::Chunk::is_solid(below) {
            continue; // destination instable (`isNotStable`)
        }
        return Some(Vector3::new(
            bx as f32 + 0.5,
            by as f32,
            bz as f32 + 0.5,
        ));
    }
    None
}

/// Vérifie `INTERACTION_TARGET` : cible vivante et visible
/// (`BehaviorUtils.targetIsValid`). Pour une cible villageoise, la ligne de
/// vue du senseur (`NearestLivingEntitySensor`, 16 blocs) est exigée (fin de
/// `TradeWithVillager`/`SocializeAtBell`) ; une cible chat (`InteractWith`
/// `EntityType.CAT`) reste valide tant qu'elle est vivante et chargée
/// (`EntityTracker` la suit après le démarrage du comportement).
fn validate_social_interaction_targets(
    mobs: &mut [Mob],
    world: &World,
    villagers: &[usize],
) {
    // Sans cible d'interaction à valider, rien à faire (évite la table d'UID).
    let has_target = villagers.iter().any(|&i| {
        mobs[i]
            .villager
            .as_ref()
            .is_some_and(|s| s.interaction_target.is_some())
    });
    if !has_target {
        return;
    }
    let uid_map = first_uid_indices(mobs);
    for &i in villagers {
        let Some(uid) = mobs[i]
            .villager
            .as_ref()
            .and_then(|s| s.interaction_target)
        else {
            continue;
        };
        let valid = uid_map.get(&uid).is_some_and(|&j| {
            j != i
                && !mobs[j].is_dead()
                && !mobs[j].discarded
                && mob_chunk_loaded(world, &mobs[j])
                && match mobs[j].kind {
                    MobKind::Villager => {
                        villager_visible(world, &mobs[i], &mobs[j], VILLAGER_SENSOR_RANGE)
                    }
                    MobKind::Cat => true,
                    _ => false,
                }
        });
        if !valid {
            if let Some(state) = mobs[i].villager.as_mut() {
                state.interaction_target = None;
            }
        }
    }
    // `EntityTracker` : la cible d'interaction (chat, ou villageois hors
    // paire commerciale) continue d'être suivie à sa position courante.
    for &i in villagers {
        let Some(state) = mobs[i].villager.as_ref() else {
            continue;
        };
        if state.move_goal != VillagerMoveGoal::Socialize {
            continue;
        }
        let Some(uid) = state.interaction_target else {
            continue;
        };
        let Some(&j) = uid_map.get(&uid) else {
            continue;
        };
        if j == i {
            continue;
        }
        if mobs[j].kind == MobKind::Cat || state.target.is_none() {
            let pos = mobs[j].position;
            if let Some(state) = mobs[i].villager.as_mut() {
                state.target = Some(pos);
                state.target_ticks = state.target_ticks.max(1);
                state.look_target = Some(pos);
            }
        }
    }
}

// ── `InteractWith`, `SetWalkTargetFromLookTarget`, `JumpOnBed` ──────────────

/// Vrai si le bloc à `pos` appartient à `BlockTags.BEDS` (tous les lits).
fn bed_block_at(world: &World, pos: Pos) -> bool {
    if pos.y < world.dimension.min_y() {
        return false;
    }
    let state = world.get_state_world(pos.x, pos.y, pos.z);
    let block = crate::world::block::block_of_state(state);
    let name = crate::minecraft_data::block_name(block);
    name == "bed" || name.ends_with("_bed")
}

/// `JumpOnBed.onOrOverBed` : lit au bloc des pieds ou juste en dessous.
fn on_or_over_bed(world: &World, position: Vector3<f32>) -> bool {
    let p = block_pos(position);
    bed_block_at(world, p) || bed_block_at(world, Pos::new(p.x, p.y - 1, p.z))
}

/// `JumpOnBed.onBedSurface` : lit exactement au bloc des pieds.
fn on_bed_surface(world: &World, position: Vector3<f32>) -> bool {
    bed_block_at(world, block_pos(position))
}

/// `NearestBedSensor` simplifié : POI `HOME` le plus proche à ≤ 48 blocs dont
/// le bloc est bien un lit (occupation quelconque, `Occupancy.ANY`). Écart
/// documenté : le `canReach` du chemin A* et le cache par lots de 5 POI/40
/// ticks ne sont pas reproduits (le parcours se fait à la demande).
fn find_nearest_bed(world: &World, from: Pos) -> Option<Pos> {
    let mut best: Option<(f64, Pos)> = None;
    for record in world.pois.iter() {
        if record.kind != PoiType::Home || !bed_block_at(world, record.pos) {
            continue;
        }
        let d2 = pos_dist_sq(from, record.pos);
        if d2 > NEAREST_BED_RANGE * NEAREST_BED_RANGE {
            continue;
        }
        let better = match best {
            None => true,
            Some((bd, bp)) => d2 < bd || (d2 == bd && record.pos < bp),
        };
        if better {
            best = Some((d2, record.pos));
        }
    }
    best.map(|(_, p)| p)
}

/// `JumpOnBed.stop` : efface l'état du comportement.
fn stop_bed_jump(state: &mut VillagerState) {
    state.bed_jump_target = None;
    state.bed_jump_time = 0;
    state.bed_jump_remaining = 0;
    state.bed_jump_cooldown = 0;
}

/// `JumpOnBed.start` : mémorise le lit, 100 ticks pour l'atteindre, 3..=6
/// sauts et marche 0.5 vers le lit.
fn start_bed_jump(mob: &mut Mob, bed: Pos) -> bool {
    let Some(state) = mob.villager.as_mut() else {
        return false;
    };
    state.bed_jump_target = Some(bed);
    state.bed_jump_time = BED_JUMP_REACH_TICKS;
    let mut rng = state.behavior_rng;
    let jumps = BED_JUMP_MIN_JUMPS + crate::entity::rand_int(&mut rng, BED_JUMP_JUMPS_SPAN);
    state.behavior_rng = rng;
    state.bed_jump_remaining = jumps as i32;
    state.bed_jump_cooldown = 0;
    set_move(
        state,
        VillagerMoveGoal::BedJump,
        pos_vec(bed),
        BED_JUMP_SPEED,
        POTENTIAL_JOB_WALK_TIMEOUT,
    );
    true
}

/// `JumpOnBed.tick` / `canStillUse` pour un bébé dont un saut sur lit est
/// actif. Retourne `true` tant que le comportement continue.
fn tick_bed_jump(mob: &mut Mob, world: &World) -> bool {
    let position = mob.position;
    let baby = mob.baby;
    let Some(state) = mob.villager.as_ref() else {
        return false;
    };
    let Some(bed) = state.bed_jump_target else {
        return false;
    };
    let on_or_over = on_or_over_bed(world, position);
    let tired_walking = !on_or_over && state.bed_jump_time <= 0;
    let tired_jumping = on_or_over && state.bed_jump_remaining <= 0;
    let still_valid = baby && bed_block_at(world, bed) && !tired_walking && !tired_jumping;
    let Some(state) = mob.villager.as_mut() else {
        return false;
    };
    if !still_valid {
        stop_bed_jump(state);
        return false;
    }
    if !on_or_over {
        state.bed_jump_time -= 1;
    } else if state.bed_jump_cooldown > 0 {
        state.bed_jump_cooldown -= 1;
    } else if on_bed_surface(world, position) {
        state.jump_requested = true;
        state.bed_jump_remaining -= 1;
        state.bed_jump_cooldown = BED_JUMP_COOLDOWN;
    }
    let clear = on_or_over && state.move_goal == VillagerMoveGoal::BedJump;
    if clear {
        clear_move(state);
    }
    true
}

/// `InteractWith.of(type, 8, ..., INTERACTION_TARGET, 0.5, 2)` : entité vivante
/// visible la plus proche du type demandé (`Villager` ou `Cat`) à ≤ 8 blocs.
fn nearest_visible_type(
    mobs: &[Mob],
    i: usize,
    world: &World,
    candidates: &[usize],
) -> Option<usize> {
    let me = &mobs[i];
    let mut best: Option<(usize, f32)> = None;
    for &j in candidates {
        let other = &mobs[j];
        if i == j
            || other.is_dead()
            || other.discarded
            || !mob_chunk_loaded(world, other)
        {
            continue;
        }
        let d2 = (other.position - me.position).magnitude2();
        if d2 > INTERACT_WITH_RANGE_SQ {
            continue;
        }
        if best.is_some_and(|(_, bd)| d2 >= bd) {
            continue;
        }
        if villager_visible(world, me, other, VILLAGER_SENSOR_RANGE) {
            best = Some((j, d2));
        }
    }
    best.map(|(j, _)| j)
}

/// Pose `INTERACTION_TARGET`, `LOOK_TARGET` et `WALK_TARGET` (0.5, arrêt 2)
/// vers `target` (`InteractWith`).
fn apply_interact_with(mobs: &mut [Mob], i: usize, j: usize) {
    let pos = mobs[j].position;
    let uid = mobs[j].uid;
    if let Some(state) = mobs[i].villager.as_mut() {
        state.interaction_target = Some(uid);
        state.look_target = Some(pos);
        set_move(
            state,
            VillagerMoveGoal::Socialize,
            pos,
            INTERACT_WITH_SPEED,
            WANDER_TIMEOUT,
        );
    }
}

/// Actions du `RunOne` IDLE/PLAY (poids Vanilla).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IdleAction {
    InteractVillager(usize),
    InteractCat(usize),
    InteractBreedVillager,
    Stroll,
    LookTarget,
    JumpOnBed(Pos),
    DoNothing,
}

/// Vrai si le villageois est dans l'activité IDLE du `RunOne` (hors commerce,
/// raid, HIDE, sommeil, panique).
fn idle_run_one_eligible(mob: &Mob) -> bool {
    mob.kind == MobKind::Villager
        && !mob.is_dead()
        && !mob.discarded
        && mob.villager.as_ref().is_some_and(|s| {
            s.schedule == VillagerSchedule::Idle
                && !s.sleeping
                && !s.trading
                && s.raid.activity.is_none()
                && s.heard_bell_time.is_none()
                && !matches!(
                    s.activity,
                    VillagerActivity::Panic | VillagerActivity::Trade | VillagerActivity::Hide
                )
        })
}

/// `RunOne` IDLE/PLAY (approximation pondérée documentée du `ShufflingList`
/// Vanilla) : à `WALK_TARGET` absent, tire parmi `InteractWith` villageois
/// (poids 2), `InteractWith` chat (1), reproduction (1, IDLE adulte),
/// `VillageBoundRandomStroll` (1), `SetWalkTargetFromLookTarget` (1),
/// `JumpOnBed` (1 IDLE / 2 PLAY) et `DoNothing` (1 IDLE / 2 PLAY). Les choix
/// indisponibles sont exclus avant le tirage ; le PRNG est `behavior_rng`
/// (équivalent `ShufflingList.random` séparé du RNG du mob). Un `JumpOnBed`
/// actif est tické en priorité (enfant `RUN_ONE` en cours).
fn run_one_idle_or_play(
    mobs: &mut [Mob],
    i: usize,
    world: &World,
    play_pkg: bool,
    villagers: &[usize],
    cats: &[usize],
) {
    if mobs[i].kind != MobKind::Villager || mobs[i].is_dead() || mobs[i].discarded {
        return;
    }
    let baby = mobs[i].baby;
    // `JumpOnBed` en cours : il reste actif jusqu'à `stop`.
    let jump_active = mobs[i]
        .villager
        .as_ref()
        .is_some_and(|s| s.bed_jump_target.is_some());
    if jump_active {
        if !baby {
            if let Some(s) = mobs[i].villager.as_mut() {
                stop_bed_jump(s);
            }
        } else if tick_bed_jump(&mut mobs[i], world) {
            return;
        }
    }
    let Some(state) = mobs[i].villager.as_ref() else {
        return;
    };
    if state.target.is_some() || state.wander_pause > 0 || state.sleeping || state.trading {
        return;
    }
    if play_pkg {
        if !baby
            || state.schedule != VillagerSchedule::Play
            || state.raid.activity.is_some()
            || state.heard_bell_time.is_some()
            || matches!(
                state.activity,
                VillagerActivity::Panic | VillagerActivity::Trade | VillagerActivity::Hide
            )
        {
            return;
        }
    } else if !idle_run_one_eligible(&mobs[i]) {
        return;
    }
    let look = state.look_target;
    let anchor = state.anchor;

    let mut actions: Vec<(IdleAction, u32)> = Vec::with_capacity(7);
    if let Some(j) = nearest_visible_type(mobs, i, world, villagers) {
        actions.push((IdleAction::InteractVillager(j), 2));
    }
    if let Some(j) = nearest_visible_type(mobs, i, world, cats) {
        actions.push((IdleAction::InteractCat(j), 1));
    }
    if !play_pkg && !baby && villager_breed_start_eligible(&mobs[i]) {
        let has_partner = villagers.iter().copied().any(|j| {
            j != i
                && mobs[j].uid != mobs[i].uid
                && (mobs[j].position - mobs[i].position).magnitude2()
                    <= INTERACT_WITH_RANGE_SQ
                && villager_breed_pair_valid(mobs, i, j, world)
        });
        if has_partner {
            actions.push((IdleAction::InteractBreedVillager, 1));
        }
    }
    actions.push((IdleAction::Stroll, 1));
    if look.is_some() {
        actions.push((IdleAction::LookTarget, 1));
    }
    if baby {
        if let Some(bed) = find_nearest_bed(world, block_pos(mobs[i].position)) {
            actions.push((IdleAction::JumpOnBed(bed), if play_pkg { 2 } else { 1 }));
        }
    }
    actions.push((IdleAction::DoNothing, if play_pkg { 2 } else { 1 }));

    let total: u32 = actions.iter().map(|(_, w)| *w).sum();
    let state = mobs[i].villager.as_mut().expect("villageois");
    let mut rng = state.behavior_rng;
    let mut roll = crate::entity::rand_int(&mut rng, total.max(1));
    state.behavior_rng = rng;
    let mut chosen = IdleAction::DoNothing;
    for (action, weight) in &actions {
        if roll < *weight {
            chosen = *action;
            break;
        }
        roll -= *weight;
    }
    match chosen {
        IdleAction::InteractVillager(j) | IdleAction::InteractCat(j) => {
            apply_interact_with(mobs, i, j);
        }
        IdleAction::InteractBreedVillager => {
            // `VillagerMakeLove` est apparié par `villager_breeding_tick`
            // juste après la passe sociale ; ne pose aucun `WALK_TARGET`.
        }
        IdleAction::Stroll => {
            let pos = mobs[i].position;
            let width = mobs[i].width();
            let height = mobs[i].height();
            let mut pick_rng = mobs[i].rng;
            let picked = crate::entity::ai::behaviors::pick_random_target(
                world,
                pos,
                width,
                height,
                &mut pick_rng,
                WANDER_RADIUS,
                0.0,
                WANDER_Y,
                WANDER_TRIES,
                false,
            );
            mobs[i].rng = pick_rng;
            let picked = picked.map(|mut t| {
                let d = Vector3::new(t.x - anchor.x, 0.0, t.z - anchor.z);
                if d.magnitude() > WANDER_RADIUS {
                    let clamped = anchor + d.normalize() * WANDER_RADIUS;
                    t.x = clamped.x;
                    t.z = clamped.z;
                }
                t
            });
            let state = mobs[i].villager.as_mut().expect("villageois");
            match picked {
                Some(t) => set_move(
                    state,
                    VillagerMoveGoal::Random,
                    t,
                    ACTIVITY_SPEED_MODIFIER,
                    WANDER_TIMEOUT,
                ),
                None => {
                    let mut rng = state.behavior_rng;
                    let (min, span) = if play_pkg {
                        (PLAY_DO_NOTHING_MIN, PLAY_DO_NOTHING_SPAN)
                    } else {
                        (WANDER_PAUSE_MIN, WANDER_PAUSE_SPAN)
                    };
                    state.wander_pause = min + crate::entity::rand_int(&mut rng, span) as i32;
                    state.behavior_rng = rng;
                }
            }
        }
        IdleAction::LookTarget => {
            if let Some(target) = look {
                if let Some(state) = mobs[i].villager.as_mut() {
                    set_move(
                        state,
                        VillagerMoveGoal::LookTarget,
                        target,
                        LOOK_TARGET_SPEED,
                        WANDER_TIMEOUT,
                    );
                }
            }
        }
        IdleAction::JumpOnBed(bed) => {
            start_bed_jump(&mut mobs[i], bed);
        }
        IdleAction::DoNothing => {
            let state = mobs[i].villager.as_mut().expect("villageois");
            let mut rng = state.behavior_rng;
            let (min, span) = if play_pkg {
                (PLAY_DO_NOTHING_MIN, PLAY_DO_NOTHING_SPAN)
            } else {
                (WANDER_PAUSE_MIN, WANDER_PAUSE_SPAN)
            };
            state.wander_pause = min + crate::entity::rand_int(&mut rng, span) as i32;
            state.behavior_rng = rng;
        }
    }
}

/// `PlayTagWithOtherKids` (package PLAY des bébés villageois) et repli
/// `RunOne` quand `VISIBLE_VILLAGER_BABIES` est vide :
///   - `EntityTracker` : une cible de poursuite (`Play`) suit le bébé visé ;
///   - 1/10 par tick, sans `WALK_TARGET` : si un bébé visible me poursuit
///     (`INTERACTION_TARGET == moi`), fuite vers un `LandRandomPos(20, 8)`
///     dans le village (10 essais) ; sinon poursuite d'un bébé chassé par
///     1..=5 amis, sinon du premier bébé visible (vitesse 0.6, arrêt 1) ;
///   - sans bébé visible : repli `VillageBoundRandomStroll` (0.5, 10, 7)
///     borné à l'ancre et `DoNothing` (`wander_pause`), comme le `RunOne`.
/// En repli (`VISIBLE_VILLAGER_BABIES` vide), `run_one_idle_or_play` porte le
/// `RunOne` PLAY : `InteractWith` villageois/chat, `VillageBoundRandomStroll`,
/// `SetWalkTargetFromLookTarget`, `JumpOnBed` et `DoNothing`.
/// Écarts documentés : le tirage pondéré suit l'ordre fixe des candidats (pas
/// de `ShufflingList` permuté), le tri des cibles chassées départage les
/// égalités par uid (HashMap Java non déterministe).
fn tick_baby_play(
    mobs: &mut [Mob],
    world: &World,
    villagers: &[usize],
    cats: &[usize],
) {
    let n = mobs.len();
    if n == 0 {
        return;
    }
    // Cas courant d'un village sans bébé en activité PLAY : aucune des trois
    // sections ci-dessous n'a d'effet, on évite les allocations par tick
    // (`uids`/`targets`/`positions`/`visible` sur tous les mobs du monde).
    let any_play = villagers.iter().any(|&i| {
        play_active(&mobs[i])
            || mobs[i].villager.as_ref().is_some_and(|s| {
                s.move_goal == VillagerMoveGoal::Play && s.target.is_some()
            })
    });
    if !any_play {
        return;
    }
    // 1) `EntityTracker` : actualise la position de la cible poursuivie.
    let uid_map = first_uid_indices(mobs);
    for &i in villagers {
        let following = mobs[i].villager.as_ref().is_some_and(|s| {
            s.move_goal == VillagerMoveGoal::Play && s.target.is_some()
        });
        if !following {
            continue;
        }
        let Some(uid_t) = mobs[i]
            .villager
            .as_ref()
            .and_then(|s| s.interaction_target)
        else {
            continue; // fuite sans cible d'interaction
        };
        let found = uid_map.get(&uid_t).copied().filter(|&j| {
            j != i
                && mobs[j].kind == MobKind::Villager
                && mobs[j].baby
                && !mobs[j].is_dead()
                && !mobs[j].discarded
        });
        if let Some(j) = found {
            let p = mobs[j].position;
            if let Some(state) = mobs[i].villager.as_mut() {
                state.target = Some(p);
                state.target_ticks = state.target_ticks.max(1);
                state.look_target = Some(p);
            }
        } else if let Some(state) = mobs[i].villager.as_mut() {
            clear_move(state);
            state.interaction_target = None;
        }
    }
    let uids: Vec<u64> = mobs.iter().map(|m| m.uid).collect();
    let targets: Vec<Option<u64>> = mobs
        .iter()
        .map(|m| m.villager.as_ref().and_then(|s| s.interaction_target))
        .collect();
    let positions: Vec<Vector3<f32>> = mobs.iter().map(|m| m.position).collect();
    // 2) `VillagerBabiesSensor` : bébés villageois visibles (triés par distance).
    let mut visible: Vec<Vec<usize>> = vec![Vec::new(); n];
    for &i in villagers {
        if !play_active(&mobs[i]) {
            continue;
        }
        let mut list: Vec<(usize, f32)> = Vec::new();
        for &j in villagers {
            if i == j
                || !mobs[j].baby
                || mobs[j].is_dead()
                || mobs[j].discarded
                || !mob_chunk_loaded(world, &mobs[j])
            {
                continue;
            }
            if villager_visible(world, &mobs[i], &mobs[j], VILLAGER_SENSOR_RANGE) {
                let d2 = (positions[j] - positions[i]).magnitude2();
                list.push((j, d2));
            }
        }
        list.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
        visible[i] = list.into_iter().map(|(j, _)| j).collect();
    }
    // 3) Comportement (`absent(WALK_TARGET)` puis 1/10).
    for &i in villagers {
        if !play_active(&mobs[i]) {
            continue;
        }
        let list = visible[i].clone();
        // `JumpOnBed` (RunOne de repli) en cours : il est tické même avec un
        // `WALK_TARGET` (marche vers le lit). Il n'existe que lorsque
        // `VISIBLE_VILLAGER_BABIES` est vide (condition d'entrée du RunOne).
        let jump_active = mobs[i]
            .villager
            .as_ref()
            .is_some_and(|s| s.bed_jump_target.is_some());
        if jump_active {
            if !list.is_empty() {
                if let Some(state) = mobs[i].villager.as_mut() {
                    stop_bed_jump(state);
                }
            } else {
                run_one_idle_or_play(mobs, i, world, true, villagers, cats);
                continue;
            }
        }
        let no_walk = mobs[i]
            .villager
            .as_ref()
            .is_some_and(|s| s.target.is_none());
        if !no_walk {
            continue;
        }
        if list.is_empty() {
            // `VISIBLE_VILLAGER_BABIES` absent (liste vide effacée par
            // `Brain.setMemoryInternal`) : PlayTag ne s'exécute pas, le
            // `RunOne` de repli prend la main (`InteractWith`,
            // `VillageBoundRandomStroll`, `SetWalkTargetFromLookTarget`,
            // `JumpOnBed`, `DoNothing`) — aucun tirage 1/10.
            run_one_idle_or_play(mobs, i, world, true, villagers, cats);
            continue;
        }
        let mut rng = mobs[i].rng;
        let roll = crate::entity::rand_int(&mut rng, PLAY_TAG_CHANCE);
        mobs[i].rng = rng;
        if roll != 0 {
            continue;
        }
        // `isFriendChasingMe` : un bébé visible a `INTERACTION_TARGET == moi`.
        let chased_by_friend = list
            .iter()
            .copied()
            .find(|&j| targets[j] == Some(uids[i]));
        if chased_by_friend.is_some() {
            let pos = positions[i];
            let width = mobs[i].width();
            let height = mobs[i].height();
            let mut rng = mobs[i].rng;
            let mut flee = None;
            for _ in 0..10 {
                if let Some(cand) =
                    land_random_pos(world, pos, &mut rng, PLAY_TAG_FLEE_XZ, PLAY_TAG_FLEE_Y)
                {
                    if is_close_to_village(world, cand) {
                        flee = Some(cand);
                        break;
                    }
                }
            }
            mobs[i].rng = rng;
            if let (Some(target), Some(state)) = (flee, mobs[i].villager.as_mut()) {
                set_move(
                    state,
                    VillagerMoveGoal::PlayFlee,
                    target,
                    PLAY_TAG_SPEED,
                    WANDER_TIMEOUT,
                );
            }
            continue;
        }
        // `findSomeoneBeingChased` : compte les poursuivants de chaque cible.
        let mut counts: Vec<(u64, u32)> = Vec::new();
        for &j in &list {
            if let Some(t) = targets[j] {
                if let Some(e) = counts.iter_mut().find(|(u, _)| *u == t) {
                    e.1 += 1;
                } else {
                    counts.push((t, 1));
                }
            }
        }
        counts.sort_by_key(|&(uid, c)| (c, uid));
        let chased_uid = counts
            .iter()
            .find(|(_, c)| *c > 0 && *c <= PLAY_TAG_MAX_CHASERS)
            .map(|(u, _)| *u);
        let target_idx = chased_uid
            .and_then(|uid| {
                (0..n).find(|&k| {
                    k != i
                        && uids[k] == uid
                        && mobs[k].kind == MobKind::Villager
                        && mobs[k].baby
                        && !mobs[k].is_dead()
                        && !mobs[k].discarded
                })
            })
            .or_else(|| list.first().copied());
        if let Some(k) = target_idx {
            let target_pos = positions[k];
            let target_uid = uids[k];
            if let Some(state) = mobs[i].villager.as_mut() {
                state.interaction_target = Some(target_uid);
                state.look_target = Some(target_pos);
                set_move(
                    state,
                    VillagerMoveGoal::Play,
                    target_pos,
                    PLAY_TAG_SPEED,
                    WANDER_TIMEOUT,
                );
            }
        }
    }
}

/// `SocializeAtBell` (package MEET) : 1/100 par tick, cloche à moins de 4
/// blocs (`closerToCenterThan`), au moins un villageois visible, et cible la
/// villageoise visible la plus proche à distance² ≤ 32 : pose
/// `INTERACTION_TARGET`, `LOOK_TARGET` et `WALK_TARGET` (0.3, arrêt 1).
fn tick_socialize_at_bell(mobs: &mut [Mob], world: &World, villagers: &[usize]) {
    for &i in villagers {
        if !bell_social_eligible(&mobs[i]) {
            continue;
        }
        let Some(meeting) = mobs[i].villager.as_ref().and_then(|s| s.meeting) else {
            continue;
        };
        let pos_i = mobs[i].position;
        if f64::from(center_dist_sq(meeting, pos_i)) >= SOCIALIZE_AT_BELL_BELL_RANGE_SQ {
            continue;
        }
        let mut rng = mobs[i].rng;
        let roll = crate::entity::rand_int(&mut rng, SOCIALIZE_AT_BELL_CHANCE);
        mobs[i].rng = rng;
        if roll != 0 {
            continue;
        }
        let mut any_visible = false;
        let mut best: Option<(usize, f32)> = None;
        for &j in villagers {
            if i == j
                || mobs[j].is_dead()
                || mobs[j].discarded
                || !mob_chunk_loaded(world, &mobs[j])
            {
                continue;
            }
            if !villager_visible(world, &mobs[i], &mobs[j], VILLAGER_SENSOR_RANGE) {
                continue;
            }
            any_visible = true;
            let d2 = (mobs[j].position - pos_i).magnitude2();
            if f64::from(d2) <= SOCIALIZE_AT_BELL_TARGET_RANGE_SQ
                && best.map_or(true, |(_, bd)| d2 < bd)
            {
                best = Some((j, d2));
            }
        }
        if !any_visible {
            continue;
        }
        let Some((j, _)) = best else {
            continue;
        };
        let target_pos = mobs[j].position;
        let uid = mobs[j].uid;
        if let Some(state) = mobs[i].villager.as_mut() {
            state.interaction_target = Some(uid);
            state.look_target = Some(target_pos);
            set_move(
                state,
                VillagerMoveGoal::SocializeBell,
                target_pos,
                SOCIALIZE_AT_BELL_SPEED,
                WANDER_TIMEOUT,
            );
        }
    }
}

/// Passe inter-villageois exécutée par `app::mobs::update_mobs` (le tick d'un
/// mob ne voit pas les autres) :
///   - `YieldJobSite.create(0.5F)` : un villageois `None` avec
///     `POTENTIAL_JOB_SITE` cède son bloc au villageois du bon métier à
///     ≤ 16 blocs (`yield_potential_job_site_to`) ;
///   - `TradeWithVillager` (MEET/IDLE, `InteractWith` portée 8) :
///     approche mutuelle à 0.5 (`Socialize`) au-delà de `sqrt(5)` blocs, puis
///     `trade_with_villager` (potins, partage de nourriture/objets).
pub fn villager_social_tick(mobs: &mut [Mob], world: &World, rng: &mut u32) {
    let villagers = villager_indices(mobs);
    let cats = cat_indices(mobs);
    // `JumpOnBed` actif n'est valide que dans les packages IDLE/PLAY d'un
    // bébé éveillé, hors panique/raid/HIDE/commerce ; sinon `stop`.
    for mob in mobs.iter_mut() {
        let stop = mob.villager.as_ref().is_some_and(|s| {
            s.bed_jump_target.is_some()
                && (!mob.baby
                    || mob.is_dead()
                    || mob.discarded
                    || s.sleeping
                    || s.trading
                    || s.raid.activity.is_some()
                    || s.heard_bell_time.is_some()
                    || !matches!(s.schedule, VillagerSchedule::Idle | VillagerSchedule::Play)
                    || matches!(
                        s.activity,
                        VillagerActivity::Panic
                            | VillagerActivity::Trade
                            | VillagerActivity::Hide
                    ))
        });
        if stop {
            if let Some(state) = mob.villager.as_mut() {
                stop_bed_jump(state);
            }
        }
    }
    // Validation d'`INTERACTION_TARGET` puis packages MEET/PLAY inter-mobs.
    validate_social_interaction_targets(mobs, world, &villagers);
    tick_baby_play(mobs, world, &villagers, &cats);
    tick_socialize_at_bell(mobs, world, &villagers);
    // YieldJobSite
    for &i in &villagers {
        if mobs[i].baby
            || mobs[i].is_dead()
            || mobs[i].discarded
        {
            continue;
        }
        let needs_yield = mobs[i].villager.as_ref().is_some_and(|s| {
            s.profession() == Profession::None
                && s.potential_job_site.is_some()
                && s.job_site.is_none()
        });
        if !needs_yield {
            continue;
        }
        for &j in &villagers {
            if i == j
                || mobs[j].baby
                || mobs[j].is_dead()
                || mobs[j].discarded
                || mobs[j].villager.is_none()
            {
                continue;
            }
            if (mobs[j].position - mobs[i].position).magnitude2()
                > YIELD_JOB_SITE_RANGE * YIELD_JOB_SITE_RANGE
            {
                continue;
            }
            let cleared = if i < j {
                let (a, b) = mobs.split_at_mut(j);
                if let (Some(si), Some(sj)) =
                    (a[i].villager.as_mut(), b[0].villager.as_mut())
                {
                    yield_potential_job_site_to(si, sj, world);
                    si.potential_job_site.is_none()
                } else {
                    false
                }
            } else {
                let (a, b) = mobs.split_at_mut(i);
                if let (Some(sj), Some(si)) =
                    (a[j].villager.as_mut(), b[0].villager.as_mut())
                {
                    yield_potential_job_site_to(si, sj, world);
                    si.potential_job_site.is_none()
                } else {
                    false
                }
            };
            if cleared {
                break;
            }
        }
    }
    // TradeWithVillager (paires uniques i < j) : seuls les villageois
    // socialement éligibles sont comparés (liste croissante → même ordre).
    let eligible: Vec<usize> = villagers
        .iter()
        .copied()
        .filter(|&i| social_eligible(&mobs[i]))
        .collect();
    for (a, &i) in eligible.iter().enumerate() {
        let pos_i = mobs[i].position;
        let game_time = mobs[i]
            .villager
            .as_ref()
            .map_or(0, |s| s.game_time);
        let want_i = mobs[i]
            .villager
            .as_ref()
            .and_then(|s| s.interaction_target);
        let mut partner: Option<(usize, f32)> = None;
        for &j in &eligible[(a + 1)..] {
            // `TradeWithVillager` : `INTERACTION_TARGET` présent impose la
            // cible (`targetIsValid`), sinon la paire est la plus proche.
            if want_i.is_some_and(|u| mobs[j].uid != u) {
                continue;
            }
            let want_j = mobs[j]
                .villager
                .as_ref()
                .and_then(|s| s.interaction_target);
            if want_j.is_some_and(|u| mobs[i].uid != u) {
                continue;
            }
            let d2 = (mobs[j].position - pos_i).magnitude2();
            if d2 <= VILLAGER_SOCIAL_RANGE * VILLAGER_SOCIAL_RANGE
                && partner.map_or(true, |(_, bd)| d2 < bd)
            {
                partner = Some((j, d2));
            }
        }
        let Some((j, d2)) = partner else {
            continue;
        };
        let pos_j = mobs[j].position;
        let (a, b) = mobs.split_at_mut(j);
        let (Some(si), Some(sj)) = (a[i].villager.as_mut(), b[0].villager.as_mut())
        else {
            continue;
        };
        if f64::from(d2) <= TRADE_WITH_VILLAGER_DISTANCE_SQ {
            let _ = trade_with_villager(si, sj, pos_i, pos_j, rng, game_time);
        } else {
            // `InteractWith` + `TradeWithVillager.start` :
            // lockGazeAndWalkToEachOther(0.5F), arrêt à 2.
            si.look_target = Some(pos_j);
            sj.look_target = Some(pos_i);
            set_move(
                si,
                VillagerMoveGoal::Socialize,
                pos_j,
                0.5,
                WANDER_TIMEOUT,
            );
            set_move(
                sj,
                VillagerMoveGoal::Socialize,
                pos_i,
                0.5,
                WANDER_TIMEOUT,
            );
        }
    }
    // `RunOne` des packages IDLE (adultes et bébés) : `InteractWith`
    // villageois/chat, `SetWalkTargetFromLookTarget`, `JumpOnBed`,
    // `VillageBoundRandomStroll` et `DoNothing` (priorité 2, après que
    // `TradeWithVillager` a pu poser sa propre cible).
    for &i in &villagers {
        run_one_idle_or_play(mobs, i, world, false, &villagers, &cats);
    }
}

/// `VillagerMakeLove.INTERACT_DIST_SQR` : distance² (5 blocs) sous laquelle
/// les parents se regardent/marchent et peuvent donner naissance.
pub const VILLAGER_BREED_INTERACT_DIST_SQR: f32 = 5.0;
/// `InteractWith.of(VILLAGER, 8, ...)` : portée de recherche du partenaire.
pub const VILLAGER_BREED_RANGE: f32 = 8.0;
/// `VillagerMakeLove.start` : `birthTimestamp = now + 275 + nextInt(50)`.
pub const VILLAGER_BREED_DELAY_MIN: i64 = 275;
pub const VILLAGER_BREED_DELAY_JITTER: i64 = 50;
/// `this.birthTimestamp` : tick courant de la naissance (arrêt ensuite).
pub const VILLAGER_BREED_MOVE_TIMEOUT: i32 = 400;
/// `VillagerMakeLove.takeVacantBed(..., 48)` et `AcquirePoi.SCAN_RANGE`.
pub const VILLAGER_BREED_BED_RANGE: f64 = 48.0;

/// `Villager.canBreed` + `AgeableMob.getAge() == 0` (adulte sans cooldown) et
/// entité vivante.
fn villager_can_breed(mob: &Mob) -> bool {
    mob.kind == MobKind::Villager
        && !mob.baby
        && mob.breed_cooldown == 0
        && !mob.is_dead()
        && !mob.discarded
        && mob.villager.as_ref().is_some_and(|s| s.can_breed_food())
}

/// Chunk chargé (comme la boucle de tick d'`app::mobs`, pour ne pas faire
/// se reproduire des villageois hors simulation).
fn mob_chunk_loaded(world: &World, mob: &Mob) -> bool {
    let cx = (mob.position.x.floor() as i32).div_euclid(crate::world::chunk::CHUNK_SIZE_X as i32);
    let cz = (mob.position.z.floor() as i32).div_euclid(crate::world::chunk::CHUNK_SIZE_Z as i32);
    world.get_chunk(cx, cz).is_some()
}

/// Package IDLE actif pour `InteractWith`/`VillagerMakeLove` : emploi du
/// temps IDLE, hors commerce/panique/raid/HIDE, sans `WALK_TARGET` (pour
/// `InteractWith` seulement).
fn villager_breed_idle_active(mob: &Mob) -> bool {
    mob.villager.as_ref().is_some_and(|s| {
        s.schedule == VillagerSchedule::Idle
            && !s.trading
            && s.raid.activity.is_none()
            && s.heard_bell_time.is_none()
            && !matches!(
                s.activity,
                VillagerActivity::Panic | VillagerActivity::Trade | VillagerActivity::Hide
            )
    })
}

/// `InteractWith` (package IDLE) : éligible pour choisir une cible
/// `BREED_TARGET` ce tick.
fn villager_breed_start_eligible(mob: &Mob) -> bool {
    villager_can_breed(mob)
        && villager_breed_idle_active(mob)
        && mob.villager.as_ref().is_some_and(|s| s.target.is_none())
}

/// `VillagerMakeLove.isBreedingPossible` : cible vivante, visible (≤ 16
/// blocs, ligne de vue du senseur `NearestLivingEntitySensor`), les deux
/// partenaires `canBreed()`. Le `canReach` du lit est approché par la
/// présence du POI `HOME` libre (cf. `AcquirePoi`).
fn villager_breed_pair_valid(mobs: &[Mob], i: usize, j: usize, world: &World) -> bool {
    if i == j || j >= mobs.len() {
        return false;
    }
    if !villager_can_breed(&mobs[i]) || !villager_can_breed(&mobs[j]) {
        return false;
    }
    // Senseur `NearestLivingEntitySensor` : AABB gonflée de 16 blocs.
    let dist_sq = (mobs[j].position - mobs[i].position).magnitude2();
    if dist_sq > 16.0 * 16.0 {
        return false;
    }
    crate::entity::ai::behaviors::has_line_of_sight(
        world,
        mobs[i].eye_position(),
        mobs[j].eye_position(),
    )
}

fn two_mobs_mut(mobs: &mut [Mob], i: usize, j: usize) -> (&mut Mob, &mut Mob) {
    if i < j {
        let (a, b) = mobs.split_at_mut(j);
        (&mut a[i], &mut b[0])
    } else {
        let (a, b) = mobs.split_at_mut(i);
        (&mut b[0], &mut a[j])
    }
}

/// Clé de biome courte (`desert`, `taiga`…) au point, pour
/// `Villager.getBreedOffspring` (50 % biome du parent, 25 %/25 % types des
/// parents). `None` si le worldgen de la dimension n'est pas disponible.
fn villager_biome_key_at(world: &World, pos: Vector3<f32>) -> Option<String> {
    let seed = world.generator.seed() as i64;
    let dim = world.dimension;
    let x = pos.x.floor() as i32;
    let y = pos.y.floor() as i32;
    let z = pos.z.floor() as i32;
    crate::world::gen::with_world_gen_dim(seed, dim, |g| {
        let key = g.biome_key_at(x, y + g.settings.min_y, z);
        key.strip_prefix("minecraft:").unwrap_or(key).to_string()
    })
}

/// Passe inter-villageois de reproduction (`VillagerMakeLove`, package IDLE)
/// appelée par `app::mobs::update_mobs` après `villager_social_tick` (le tick
/// d'un mob ne voit pas les autres). Retourne le nombre de naissances.
///
/// Déroulement fidèle à Vanilla :
///   1. `InteractWith.of(VILLAGER, 8, canBreed, canBreed, BREED_TARGET,
///      0.5, 2)` : un villageois IDLE libre choisit le villageois `canBreed`
///      visible le plus proche ≤ 8 blocs (`breed_target` = uid) ;
///   2. `VillagerMakeLove` : au démarrage, `lockGazeAndWalkToEachOther(0.5)`
///      et `birthTimestamp = gameTime + 275 + nextInt(50)` (broadcast 18) ;
///      tant que `now <= birthTimestamp` et que la paire reste valide, à
///      ≤ `sqrt(5)` blocs les deux se regardent/marchent (0.5), 1/35 par tick
///      émet `broadcastEntityEvent(12)` (5 cœurs) ; à l'échéance les deux
///      `eatAndDigestFood()` puis `tryToGiveBirth` ;
///   3. naissance : lit `HOME` libre le plus proche ≤ 48 blocs (réservé,
///      affecté à `HOME` du bébé) ; sinon événement 13 (5 `ANGRY_VILLAGER`)
///      aux deux parents. Sinon `getBreedOffspring` (type : 50 % biome du
///      parent, 25 % type du parent, 25 % type du partenaire), profession
///      `None`, âge `-24000`, position du parent, `Age` des parents `6000`
///      (cooldown), événement 12 (cœurs) sur le bébé.
///
/// Écarts documentés : pas de `Brain` (les priorités `RunOne` ne sont pas
/// tirées ; la passe tourne après `run_brain`), `canReach` du lit approché
/// par la présence du POI, `targetIsValid` utilise la ligne de vue du moteur.
pub fn villager_breeding_tick(
    mobs: &mut [Mob],
    world: &mut World,
    spawned: &mut Vec<Mob>,
    _rng: &mut u32,
) -> usize {
    let villagers = villager_indices(mobs);
    let uid_map = first_uid_indices(mobs);
    let mut born = 0usize;
    for &i in &villagers {
        if mobs[i].villager.is_none()
            || mobs[i].is_dead()
            || mobs[i].discarded
            || !mob_chunk_loaded(world, &mobs[i])
        {
            continue;
        }
        let game_time = mobs[i].villager.as_ref().map_or(0, |s| s.game_time);
        let target = mobs[i].villager.as_ref().and_then(|s| s.breed_target);
        let birth_time = mobs[i].villager.as_ref().and_then(|s| s.breed_birth_time);
        match (target, birth_time) {
            (Some(uid), Some(bt)) => {
                // `canStillUse` : `now <= birthTimestamp` et paire valide.
                let j = uid_map.get(&uid).copied();
                let valid = j.is_some_and(|j| {
                    j != i
                        && mob_chunk_loaded(world, &mobs[j])
                        && villager_breed_pair_valid(mobs, i, j, world)
                });
                if !valid || game_time > bt {
                    let state = mobs[i].villager.as_mut().unwrap();
                    state.breed_target = None;
                    state.breed_birth_time = None;
                    continue;
                }
                let j = j.unwrap();
                let d2 = (mobs[j].position - mobs[i].position).magnitude2();
                if d2 > VILLAGER_BREED_INTERACT_DIST_SQR {
                    // `tick` ne fait rien au-delà de `sqrt(5)` (le
                    // comportement reste actif jusqu'à l'échéance).
                    continue;
                }
                let pos_i = mobs[i].position;
                let pos_j = mobs[j].position;
                {
                    let (a, b) = two_mobs_mut(mobs, i, j);
                    if let Some(si) = a.villager.as_mut() {
                        si.look_target = Some(pos_j);
                        set_move(
                            si,
                            VillagerMoveGoal::Breeding,
                            pos_j,
                            0.5,
                            VILLAGER_BREED_MOVE_TIMEOUT,
                        );
                    }
                    if let Some(sj) = b.villager.as_mut() {
                        sj.look_target = Some(pos_i);
                        set_move(
                            sj,
                            VillagerMoveGoal::Breeding,
                            pos_i,
                            0.5,
                            VILLAGER_BREED_MOVE_TIMEOUT,
                        );
                    }
                }
                if game_time >= bt {
                    // Les deux parents mangent et digèrent avant de tenter
                    // la naissance (même sans lit libre).
                    {
                        let (a, b) = two_mobs_mut(mobs, i, j);
                        if let Some(si) = a.villager.as_mut() {
                            si.eat_and_digest_food();
                        }
                        if let Some(sj) = b.villager.as_mut() {
                            sj.eat_and_digest_food();
                        }
                    }
                    // `takeVacantBed` : POI HOME libre le plus proche ≤ 48.
                    let from = block_pos(mobs[i].position);
                    let bed = world
                        .pois
                        .nearest_free_within(from, PoiType::Home, VILLAGER_BREED_BED_RANGE)
                        .map(|record| record.pos);
                    let reserved = bed.is_some_and(|pos| world.pois.reserve(pos).is_ok());
                    let Some(bed) = bed.filter(|_| reserved) else {
                        let (a, b) = two_mobs_mut(mobs, i, j);
                        if let Some(si) = a.villager.as_mut() {
                            si.pending_particle_events
                                .push(VillagerParticleEvent::AngryAroundSelf);
                        }
                        if let Some(sj) = b.villager.as_mut() {
                            sj.pending_particle_events
                                .push(VillagerParticleEvent::AngryAroundSelf);
                        }
                        // Le comportement s'arrêtera au tick suivant
                        // (`now > birthTimestamp`).
                        continue;
                    };
                    let mut rng_i = mobs[i].rng;
                    let d0 = f64::from(crate::entity::rand01(&mut rng_i));
                    let biome = if d0 < 0.5 {
                        villager_biome_key_at(world, mobs[i].position)
                    } else {
                        None
                    };
                    let type_i = mobs[i]
                        .villager
                        .as_ref()
                        .map(|s| s.villager_type.clone())
                        .unwrap_or_else(|| DEFAULT_VILLAGER_TYPE.to_string());
                    let type_j = mobs[j]
                        .villager
                        .as_ref()
                        .map(|s| s.villager_type.clone())
                        .unwrap_or_else(|| DEFAULT_VILLAGER_TYPE.to_string());
                    let child_type = if d0 < 0.5 {
                        villager_type_for_biome(biome.as_deref()).to_string()
                    } else if d0 < 0.75 {
                        type_i
                    } else {
                        type_j
                    };
                    let child_pos = mobs[i].position;
                    let mut baby = spawn_villager(
                        Profession::None,
                        biome.as_deref(),
                        child_pos,
                        &mut rng_i,
                    );
                    mobs[i].rng = rng_i;
                    if let Some(bs) = baby.villager.as_mut() {
                        bs.villager_type = child_type;
                        bs.offers = trades_for_type(
                            Profession::None,
                            bs.data.level,
                            bs.seed,
                            &bs.villager_type,
                        );
                        bs.uses = vec![0; bs.offers.len()];
                        bs.offer_raw = vec![None; bs.offers.len()];
                        bs.home = Some(bed);
                        bs.pending_particle_events
                            .push(VillagerParticleEvent::HeartAroundSelf);
                    }
                    // `villager.setAge(-24000)` ; `moveTo(..., 0.0F, 0.0F)`.
                    baby.set_age(-24000);
                    baby.yaw = 0.0;
                    baby.prev_yaw = 0.0;
                    baby.head_yaw = 0.0;
                    baby.prev_head_yaw = 0.0;
                    baby.head_pitch = 0.0;
                    baby.prev_head_pitch = 0.0;
                    {
                        let (a, b) = two_mobs_mut(mobs, i, j);
                        a.set_age(6000);
                        b.set_age(6000);
                        // `stop` du comportement : efface `BREED_TARGET`
                        // (les parents ne peuvent plus se reproduire).
                        if let Some(si) = a.villager.as_mut() {
                            si.breed_target = None;
                            si.breed_birth_time = None;
                        }
                        if let Some(sj) = b.villager.as_mut() {
                            sj.breed_target = None;
                            sj.breed_birth_time = None;
                        }
                    }
                    spawned.push(baby);
                    born += 1;
                } else {
                    // `else if (getRandom().nextInt(35) == 0)` → événement 12
                    // (5 cœurs) sur les deux partenaires.
                    let mut rng_i = mobs[i].rng;
                    let hearts = crate::entity::rand_int(&mut rng_i, 35) == 0;
                    mobs[i].rng = rng_i;
                    if hearts {
                        let (a, b) = two_mobs_mut(mobs, i, j);
                        if let Some(si) = a.villager.as_mut() {
                            si.pending_particle_events
                                .push(VillagerParticleEvent::HeartAroundSelf);
                        }
                        if let Some(sj) = b.villager.as_mut() {
                            sj.pending_particle_events
                                .push(VillagerParticleEvent::HeartAroundSelf);
                        }
                    }
                }
            }
            (Some(uid), None) => {
                // Cible posée, comportement pas encore démarré :
                // `checkExtraStartConditions` = `isBreedingPossible` (et
                // package IDLE actif).
                let j = uid_map.get(&uid).copied();
                let valid = j.is_some_and(|j| {
                    j != i
                        && mob_chunk_loaded(world, &mobs[j])
                        && villager_breed_pair_valid(mobs, i, j, world)
                });
                if !valid || !villager_breed_idle_active(&mobs[i]) {
                    let state = mobs[i].villager.as_mut().unwrap();
                    state.breed_target = None;
                    continue;
                }
                let j = j.unwrap();
                let mut rng_i = mobs[i].rng;
                let delay = VILLAGER_BREED_DELAY_MIN
                    + i64::from(crate::entity::rand_int(
                        &mut rng_i,
                        VILLAGER_BREED_DELAY_JITTER as u32,
                    ));
                mobs[i].rng = rng_i;
                let pos_i = mobs[i].position;
                let pos_j = mobs[j].position;
                let (a, b) = two_mobs_mut(mobs, i, j);
                if let Some(si) = a.villager.as_mut() {
                    si.breed_birth_time = Some(game_time + delay);
                    si.look_target = Some(pos_j);
                    set_move(
                        si,
                        VillagerMoveGoal::Breeding,
                        pos_j,
                        0.5,
                        VILLAGER_BREED_MOVE_TIMEOUT,
                    );
                }
                if let Some(sj) = b.villager.as_mut() {
                    sj.look_target = Some(pos_i);
                    set_move(
                        sj,
                        VillagerMoveGoal::Breeding,
                        pos_i,
                        0.5,
                        VILLAGER_BREED_MOVE_TIMEOUT,
                    );
                }
            }
            (None, Some(_)) => {
                // `BREED_TARGET` absent : le comportement ne peut pas courir.
                if let Some(s) = mobs[i].villager.as_mut() {
                    s.breed_birth_time = None;
                }
            }
            (None, None) => {
                // `InteractWith` (IDLE) : choisit le villageois `canBreed`
                // visible le plus proche dans 8 blocs. Le partenaire n'a pas
                // besoin d'être IDLE (predicate `AgeableMob::canBreed`), et
                // `findClosest` prend le plus proche de la liste triée.
                if !villager_breed_start_eligible(&mobs[i]) {
                    continue;
                }
                let eye = mobs[i].eye_position();
                let pos_i = mobs[i].position;
                let mut best: Option<(usize, f32)> = None;
                for &j in &villagers {
                    if j == i
                        || !villager_can_breed(&mobs[j])
                        || !mob_chunk_loaded(world, &mobs[j])
                    {
                        continue;
                    }
                    let d2 = (mobs[j].position - pos_i).magnitude2();
                    if d2 > VILLAGER_BREED_RANGE * VILLAGER_BREED_RANGE {
                        continue;
                    }
                    if best.is_some_and(|(_, bd)| d2 >= bd) {
                        continue;
                    }
                    if crate::entity::ai::behaviors::has_line_of_sight(
                        world,
                        eye,
                        mobs[j].eye_position(),
                    ) {
                        best = Some((j, d2));
                    }
                }
                if let Some((j, _)) = best {
                    let uid = mobs[j].uid;
                    let mut rng_i = mobs[i].rng;
                    let delay = VILLAGER_BREED_DELAY_MIN
                        + i64::from(crate::entity::rand_int(
                            &mut rng_i,
                            VILLAGER_BREED_DELAY_JITTER as u32,
                        ));
                    mobs[i].rng = rng_i;
                    // Priorité 2 (`InteractWith`) puis priorité 3
                    // (`VillagerMakeLove`) : le comportement démarre le même
                    // tick (`start` pose `birthTimestamp` et fait se regarder
                    // et marcher les deux à 0.5).
                    let pos_i = mobs[i].position;
                    let pos_j = mobs[j].position;
                    let (a, b) = two_mobs_mut(mobs, i, j);
                    if let Some(si) = a.villager.as_mut() {
                        si.breed_target = Some(uid);
                        si.breed_birth_time = Some(game_time + delay);
                        si.look_target = Some(pos_j);
                        set_move(
                            si,
                            VillagerMoveGoal::Breeding,
                            pos_j,
                            0.5,
                            VILLAGER_BREED_MOVE_TIMEOUT,
                        );
                    }
                    if let Some(sj) = b.villager.as_mut() {
                        sj.look_target = Some(pos_i);
                        set_move(
                            sj,
                            VillagerMoveGoal::Breeding,
                            pos_i,
                            0.5,
                            VILLAGER_BREED_MOVE_TIMEOUT,
                        );
                    }
                }
            }
        }
    }
    born
}

/// `GoToWantedItem.create(0.5F, false, 4)` : si `NEAREST_VISIBLE_WANTED_ITEM`
/// est à ≤ 4 blocs et qu'aucune `WALK_TARGET` n'est posée, regarde et marche
/// vers l'item (vitesse 0.5). Retourne `true` si le comportement occupe le
/// tick.
fn tick_go_to_wanted_item(state: &mut VillagerState, position: Vector3<f32>) -> bool {
    let Some(item_pos) = state.wanted_item else {
        if state.move_goal == VillagerMoveGoal::WantedItem {
            clear_move(state);
        }
        return false;
    };
    if state.move_goal == VillagerMoveGoal::WantedItem && state.target.is_some() {
        set_move(
            state,
            VillagerMoveGoal::WantedItem,
            item_pos,
            GO_TO_WANTED_ITEM_SPEED,
            WANDER_TIMEOUT,
        );
        return true;
    }
    if state.target.is_none()
        && f64::from((item_pos - position).magnitude2())
            <= GO_TO_WANTED_ITEM_DISTANCE * GO_TO_WANTED_ITEM_DISTANCE
    {
        state.look_target = Some(item_pos);
        set_move(
            state,
            VillagerMoveGoal::WantedItem,
            item_pos,
            GO_TO_WANTED_ITEM_SPEED,
            WANDER_TIMEOUT,
        );
        return true;
    }
    false
}

/// `StrollToPoiList.create(SECONDARY_JOB_SITE, 0.5F, 1, 6, JOB_SITE)` :
/// tire un POI secondaire même si le compteur n'a pas expiré (comme le
/// `nextInt` Java), exige l'établi à moins de 6 blocs du centre et ne pose
/// une cible que lorsque `game_time > last_stroll_to_secondary` (puis +100).
fn tick_stroll_to_poi_list(
    state: &mut VillagerState,
    position: Vector3<f32>,
    rng: &mut u32,
) -> bool {
    let Some(job) = state.job_site else {
        return false;
    };
    if state.secondary_job_site.is_empty() {
        return false;
    }
    let idx = crate::entity::rand_int(rng, state.secondary_job_site.len() as u32) as usize;
    let Some(&target) = state.secondary_job_site.get(idx) else {
        return false;
    };
    let close_job = (center_dist_sq(job, position) as f64)
        < STROLL_TO_POI_LIST_JOB_DISTANCE * STROLL_TO_POI_LIST_JOB_DISTANCE;
    if !close_job {
        return false;
    }
    if state.game_time > state.last_stroll_to_secondary {
        state.last_stroll_to_secondary = state.game_time + STROLL_TO_POI_LIST_INTERVAL;
        set_move(
            state,
            VillagerMoveGoal::SecondaryJobSite,
            pos_vec(target),
            STROLL_TO_POI_LIST_SPEED,
            WANDER_TIMEOUT,
        );
    }
    true
}

/// Tick d'IA villageoise, appelé par `Mob::tick_ctx` pour tout mob dont
/// `villager` est `Some`. Pose `mob.ai.desired` / `mob.yaw` ; la physique et
/// le regard restent ceux de `mob.rs`.
pub(crate) fn run_brain(mob: &mut Mob, world: &mut World, player: Option<&PlayerPhysics>) {
    if mob.villager.is_none() {
        return;
    }
    let player_pos = player.map(|p| Vector3::new(p.position.x, p.position.y, p.position.z));
    let (width, height) = (mob.width(), mob.height());
    let in_water = mob.in_water(world);

    {
        let Some(state) = mob.villager.as_mut() else {
            return;
        };
        // Horloges.
        state.tick_gossip();
        // `Villager.customServerAiStep` : minuterie marchande, montée de
        // niveau différée et potin `TRADE` du joueur dernier servi.
        state.tick_merchant();
        if state.wander_pause > 0 {
            state.wander_pause -= 1;
        }
        if state.target_ticks > 0 {
            state.target_ticks -= 1;
        }

        // Capteurs / POI (`ValidateNearbyPoi`, `AcquirePoi`,
        // `AssignProfessionFromJobSite`, `ResetProfession`,
        // `SecondaryPoiSensor`). Le marchand ambulant n'a pas les mémoires
        // HOME/JOB_SITE villageoises.
        if mob.kind == MobKind::Villager {
            validate_pois(state, world, mob.position);
            reset_profession_if_needed(state);
            acquire_missing_pois(state, world, mob.position, mob.baby, &mut mob.rng);
            assign_profession_from_job_site(state, world, mob.position);
            update_secondary_poi_sensor(state, world, mob.position);
        }
        update_schedule(state, mob.baby, state.night);
        expire_move(state, world);

        // `WakeUp` : hors REST, un villageois endormi se réveille.
        if state.sleeping && state.schedule != VillagerSchedule::Rest {
            wake_villager(state, world);
        }

        let was_panicking = state.activity == VillagerActivity::Panic;
        let hurt = mob.ai.panic_ticks > 0;
        let panicking = hurt || state.hostile.is_some();
        let threat = state.hostile.or(if hurt { player_pos } else { None });

        // `VillagerCalmDown` : hors HURT_BY/NEAREST_HOSTILE, retour à
        // l'emploi du temps et abandon de la cible de fuite.
        if !panicking && was_panicking {
            clear_move(state);
        }
        // `LookAndFollowTradingPlayerSink.checkExtraStartConditions`.
        let trading_here = state.trading
            && !in_water
            && player_pos
                .map(|p| (p - mob.position).magnitude2() <= TRADE_FOLLOW_DISTANCE_SQ)
                .unwrap_or(false);
        // Fin du commerce (`stop` du comportement) : efface la cible de suivi.
        if !trading_here && !panicking && state.activity == VillagerActivity::Trade {
            clear_move(state);
        }

        // Sortie du package WORK (PANIC, commerce ou autre activité) :
        // `stop` de HarvestFarmland / UseBonemeal (cooldowns, main vide).
        if (panicking || trading_here || state.schedule != VillagerSchedule::Work)
            && (state.harvest.active || state.bonemeal.active)
        {
            let now = state.game_time;
            if state.harvest.active {
                stop_harvest_farmland(state, now);
            }
            if state.bonemeal.active {
                let holding_bone_meal =
                    stack_is_named(mob.equipment.main_hand.stack, "bone_meal");
                stop_use_bonemeal(state, mob.age_ticks);
                if holding_bone_meal {
                    mob.equipment.main_hand.stack = ItemStack::EMPTY;
                }
            }
        }

        // `VillagerPanicTrigger` : PANIC tant que HURT_BY (100 ticks) ou
        // NEAREST_HOSTILE. Le package fuit à 0.75× la vitesse de base.
        if panicking {
            if state.sleeping {
                wake_villager(state, world);
            }
            state.activity = VillagerActivity::Panic;
            if !was_panicking {
                clear_move(state);
            }
            if let Some(away) = threat {
                let distance_sq = (mob.position - away).magnitude2() as f64;
                if distance_sq <= PANIC_FLEE_DISTANCE * PANIC_FLEE_DISTANCE {
                    if state.move_goal != VillagerMoveGoal::Flee {
                        let mut rng = mob.rng;
                        let target = crate::entity::ai::behaviors::pick_random_target_away(
                            world,
                            mob.position,
                            away,
                            width,
                            height,
                            &mut rng,
                            PANIC_FLEE_RANGE,
                            PANIC_FLEE_Y,
                            PANIC_FLEE_TRIES,
                            false,
                        );
                        mob.rng = rng;
                        match target {
                            Some(target) => set_move(
                                state,
                                VillagerMoveGoal::Flee,
                                target,
                                PANIC_SPEED_MULTIPLIER,
                                WANDER_TIMEOUT,
                            ),
                            None => clear_move(state),
                        }
                    }
                } else if state.target.is_none() {
                    // `VillageBoundRandomStroll.create(f, 2, 2)`.
                    let mut rng = mob.rng;
                    let target = crate::entity::ai::behaviors::pick_random_target(
                        world,
                        mob.position,
                        width,
                        height,
                        &mut rng,
                        PANIC_STROLL_RANGE,
                        0.0,
                        PANIC_STROLL_Y,
                        WANDER_TRIES,
                        false,
                    );
                    mob.rng = rng;
                    if let Some(target) = target {
                        set_move(
                            state,
                            VillagerMoveGoal::Random,
                            target,
                            PANIC_SPEED_MULTIPLIER,
                            WANDER_TIMEOUT,
                        );
                    }
                }
            } else if state.target.is_none() {
                let mut rng = mob.rng;
                let target = crate::entity::ai::behaviors::pick_random_target(
                    world,
                    mob.position,
                    width,
                    height,
                    &mut rng,
                    PANIC_STROLL_RANGE,
                    0.0,
                    PANIC_STROLL_Y,
                    WANDER_TRIES,
                    false,
                );
                mob.rng = rng;
                if let Some(target) = target {
                    set_move(
                        state,
                        VillagerMoveGoal::Random,
                        target,
                        PANIC_SPEED_MULTIPLIER,
                        WANDER_TIMEOUT,
                    );
                }
            }
        }
        // `LookAndFollowTradingPlayerSink` (priorité 3) : suit le joueur qui
        // commerce (≤ 4 blocs), s'arrête à 2 et le regarde.
        else if trading_here {
            let player_pos = player_pos.unwrap();
            state.activity = VillagerActivity::Trade;
            if state.sleeping {
                wake_villager(state, world);
            }
            let distance = (player_pos - mob.position).magnitude();
            if distance > TRADE_STOP_DISTANCE {
                set_move(
                    state,
                    VillagerMoveGoal::Player,
                    player_pos,
                    ACTIVITY_SPEED_MODIFIER,
                    WANDER_TIMEOUT,
                );
            } else {
                clear_move(state);
            }
            mob.yaw = yaw_between(mob.position, player_pos);
        // Activité de raid (`PRE_RAID`/`RAID` de `SetRaidStatus`).
        } else if state.raid.activity.is_some() {
            state.activity = match state.raid.activity {
                Some(VillagerRaidActivity::PreRaid) => VillagerActivity::PreRaid,
                Some(VillagerRaidActivity::Raid) => VillagerActivity::Raid,
                None => VillagerActivity::Wander,
            };
            tick_raid_package(state, world, mob.position, width, height, &mut mob.rng);
        // `ReactToBell` + package `HIDE` (CORE : HEARD_BELL_TIME sans raid).
        } else if react_to_bell(state, false) {
            if tick_hide_package(state, world, mob.position, &mut mob.rng) {
                if state.sleeping {
                    wake_villager(state, world);
                }
            }
        // `TradeWithVillager` / `InteractWith` : approche mutuelle ou arrêt
        // à 2 blocs (`Socialize`), la passe inter-mobs gère potins/partage.
        } else if matches!(
            state.move_goal,
            VillagerMoveGoal::Socialize
                | VillagerMoveGoal::SocializeBell
                | VillagerMoveGoal::Play
                | VillagerMoveGoal::PlayFlee
        ) && state.target.is_some()
        {
            let stop = if state.move_goal == VillagerMoveGoal::Socialize {
                VILLAGER_SOCIAL_STOP_DISTANCE
            } else {
                1.0
            };
            if state
                .target
                .is_some_and(|t| horizontal_dist(mob.position, t) < stop)
            {
                // Arrivé : `MoveToTargetSink` efface WALK_TARGET (la mémoire
                // INTERACTION_TARGET éventuelle est conservée, comme Java).
                clear_move(state);
            }
        // `GoToWantedItem` (core, priorité 5) : approche l'item voulu à ≤ 4.
        } else if tick_go_to_wanted_item(state, mob.position) {
            if state.sleeping {
                wake_villager(state, world);
            }
        // `GoToPotentialJobSite` (core, priorité 7) : marche vers le bloc de
        // travail réservé tant qu'il n'est pas promu par
        // `AssignProfessionFromJobSite` (activités IDLE/WORK/PLAY).
        } else if state.potential_job_site.is_some()
            && !mob.baby
            && state.raid.activity.is_none()
            && matches!(
                state.schedule,
                VillagerSchedule::Work | VillagerSchedule::Idle | VillagerSchedule::Play
            )
        {
            let pot = state.potential_job_site.unwrap();
            state.activity = if state.schedule == VillagerSchedule::Work {
                VillagerActivity::GoToWork
            } else {
                VillagerActivity::Wander
            };
            state.look_target = Some(pos_vec(pot));
            set_move(
                state,
                VillagerMoveGoal::PotentialJobSite,
                pos_vec(pot),
                ACTIVITY_SPEED_MODIFIER,
                POTENTIAL_JOB_WALK_TIMEOUT,
            );
        } else {
            match state.schedule {
                // `getRestPackage` : SetWalkTargetFromBlockMemory(HOME, 0.5,
                // 1, 150, 1200), SleepInBed, sinon errance intérieure.
                VillagerSchedule::Rest => {
                    state.activity = VillagerActivity::GoToBed;
                    if state.sleeping {
                        clear_move(state);
                    } else if let Some(home) = state.home {
                        let manhattan = block_manhattan(block_pos(mob.position), home);
                        if manhattan > HOME_MAX_DISTANCE {
                            if let Some(home) = state.home.take() {
                                let _ = world.pois.release(home);
                            }
                            clear_move(state);
                        } else if let Some(sleep_pos) = try_sleep(state, world, mob.position) {
                            mob.position = sleep_pos;
                            mob.velocity = Vector3::new(0.0, 0.0, 0.0);
                            mob.ai.desired = Vector3::new(0.0, 0.0, 0.0);
                            mob.ai.jump = false;
                            mob.ai.nav.stop();
                        } else if manhattan > HOME_CLOSE_ENOUGH {
                            set_move(
                                state,
                                VillagerMoveGoal::Home,
                                pos_vec(home),
                                ACTIVITY_SPEED_MODIFIER,
                                HOME_WALK_TIMEOUT,
                            );
                        } else {
                            clear_move(state);
                        }
                    } else {
                        // Pas de lit : `InsideBrownianWalk` / `GoToClosestVillage`
                        // (le moteur n'a pas de `VillageManager` : errance
                        // bornée autour de l'ancre, rayon 10/7).
                        state.activity = VillagerActivity::Wander;
                        if state.target.is_none() && state.wander_pause == 0 {
                            let mut rng = mob.rng;
                            let target = crate::entity::ai::behaviors::pick_random_target(
                                world,
                                mob.position,
                                width,
                                height,
                                &mut rng,
                                WANDER_RADIUS,
                                0.0,
                                WANDER_Y,
                                WANDER_TRIES,
                                false,
                            );
                            mob.rng = rng;
                            let target = target.map(|mut target| {
                                let d = Vector3::new(
                                    target.x - state.anchor.x,
                                    0.0,
                                    target.z - state.anchor.z,
                                );
                                if d.magnitude() > WANDER_RADIUS {
                                    let clamped = state.anchor + d.normalize() * WANDER_RADIUS;
                                    target.x = clamped.x;
                                    target.z = clamped.z;
                                }
                                target
                            });
                            if let Some(target) = target {
                                set_move(
                                    state,
                                    VillagerMoveGoal::Random,
                                    target,
                                    ACTIVITY_SPEED_MODIFIER,
                                    WANDER_TIMEOUT,
                                );
                            } else {
                                state.wander_pause = WANDER_PAUSE_MIN
                                    + crate::entity::rand_int(&mut mob.rng, WANDER_PAUSE_SPAN)
                                        as i32;
                            }
                        }
                    }
                }
                // `getWorkPackage` : WorkAtPoi / StrollAroundPoi(0.4, 4) /
                // StrollToPoi(0.4, 1, 10) / SetWalkTargetFromBlockMemory
                // (JOB_SITE, 0.5, 9, 100, 1200).
                VillagerSchedule::Work => {
                    state.activity = VillagerActivity::GoToWork;
                    // `RunOne` du package WORK : HarvestFarmland (fermier
                    // poids 2, autres 5) et UseBonemeal (fermier 4, autres 7)
                    // remplacent les autres comportements tant qu'ils sont
                    // actifs. Le tirage pondéré du `RunOne` est remplacé par un
                    // ordre fixe récolte puis poudre d'os (écart documenté).
                    let harvest_active = tick_harvest_farmland(
                        state,
                        world,
                        mob.position,
                        mob.mob_griefing,
                        &mut mob.rng,
                    );
                    let mut farming_active = harvest_active;
                    if !harvest_active {
                        let was_bonemeal = state.bonemeal.active;
                        let bonemeal_active = tick_use_bonemeal(
                            state,
                            world,
                            mob.position,
                            mob.age_ticks,
                            &mut mob.rng,
                        );
                        farming_active |= bonemeal_active;
                        if state.bonemeal.active {
                            // `setItemSlot(MAINHAND, new ItemStack(BONE_MEAL))`.
                            mob.equipment.main_hand.stack = named_stack("bone_meal", 1);
                            mob.equipment.hand_drop_chances[0] = DEFAULT_HAND_DROP_CHANCE;
                        } else if was_bonemeal {
                            // `stop` : `setItemSlot(MAINHAND, ItemStack.EMPTY)`.
                            if stack_is_named(mob.equipment.main_hand.stack, "bone_meal") {
                                mob.equipment.main_hand.stack = ItemStack::EMPTY;
                            }
                        }
                    }
                    if !farming_active {
                    if let Some(job) = state.job_site {
                        let from = block_pos(mob.position);
                        let manhattan = block_manhattan(from, job);
                        // `WorkAtPoi.checkExtraStartConditions` : le cooldown
                        // de 300 ticks et le tirage 1/2 sont consommés avant le
                        // test de distance (le `lastCheck` est mémorisé).
                        let now = state.game_time;
                        let work_check = now - state.last_work_check >= WORK_CHECK_COOLDOWN
                            && crate::entity::rand_int(&mut mob.rng, 2) == 0;
                        if work_check {
                            state.last_work_check = now;
                        }
                        if manhattan > JOB_MAX_DISTANCE {
                            if let Some(job) = state.job_site.take() {
                                let _ = world.pois.release(job);
                            }
                            clear_move(state);
                        } else if (center_dist_sq(job, mob.position) as f64)
                            < WORK_DISTANCE * WORK_DISTANCE
                        {
                            if state.move_goal == VillagerMoveGoal::JobSite {
                                clear_move(state);
                            }
                            if work_check {
                                state.last_worked_at_poi = now;
                                state.look_target = Some(pos_vec(job));
                                if let Some(sound) = work_sound(state.profession()) {
                                    mob.pending_mob_sounds.push((sound, 1.0));
                                }
                                // `WorkAtPoi.start` → `useWorkstation` (fermier :
                                // `WorkAtComposter` pain + compostage).
                                state.use_workstation(world, &mut mob.rng);
                                let day_time = state.day_time;
                                if state.should_restock(day_time, now) {
                                    state.restock_at(now);
                                    state.activity = VillagerActivity::Restock;
                                }
                            }
                            mob.yaw = yaw_between(mob.position, pos_vec(job));
                            if now - state.last_job_stroll >= STROLL_AROUND_POI_INTERVAL {
                                state.last_job_stroll = now;
                                let mut rng = mob.rng;
                                let target = crate::entity::ai::behaviors::pick_random_target(
                                    world,
                                    mob.position,
                                    width,
                                    height,
                                    &mut rng,
                                    STROLL_AROUND_POI_RANGE,
                                    0.0,
                                    STROLL_AROUND_POI_Y,
                                    WANDER_TRIES,
                                    false,
                                );
                                mob.rng = rng;
                                if let Some(target) = target {
                                    set_move(
                                        state,
                                        VillagerMoveGoal::Random,
                                        target,
                                        STROLL_SPEED_MODIFIER,
                                        WANDER_TIMEOUT,
                                    );
                                }
                            }
                        } else if manhattan > JOB_CLOSE_ENOUGH {
                            set_move(
                                state,
                                VillagerMoveGoal::JobSite,
                                pos_vec(job),
                                ACTIVITY_SPEED_MODIFIER,
                                JOB_WALK_TIMEOUT,
                            );
                        } else if (center_dist_sq(job, mob.position) as f64).sqrt()
                            <= STROLL_TO_POI_MAX_DISTANCE
                            && state.game_time - state.last_stroll_to_job >= STROLL_TO_POI_INTERVAL
                        {
                            state.last_stroll_to_job = state.game_time;
                            set_move(
                                state,
                                VillagerMoveGoal::JobSite,
                                pos_vec(job),
                                STROLL_SPEED_MODIFIER,
                                WANDER_TIMEOUT,
                            );
                        } else if tick_stroll_to_poi_list(state, mob.position, &mut mob.rng) {
                            // `StrollToPoiList` du `RunOne` WORK (priorité 5) :
                            // cible un POI secondaire (terre agricole) quand
                            // l'établi est à moins de 6 blocs.
                        } else if state.move_goal != VillagerMoveGoal::JobSite
                            && state.move_goal != VillagerMoveGoal::Random
                        {
                            clear_move(state);
                        }
                    }
                    }
                }
                // `getMeetPackage` : SetWalkTargetFromBlockMemory(MEETING,
                // 0.5, 6, 100, 200) puis StrollAroundPoi(0.4, 40).
                VillagerSchedule::Meet => {
                    state.activity = VillagerActivity::Wander;
                    if let Some(meeting) = state.meeting {
                        let from = block_pos(mob.position);
                        let manhattan = block_manhattan(from, meeting);
                        if manhattan > MEET_MAX_DISTANCE {
                            if let Some(meeting) = state.meeting.take() {
                                let _ = world.pois.release(meeting);
                            }
                            clear_move(state);
                        } else if manhattan > MEET_CLOSE_ENOUGH {
                            set_move(
                                state,
                                VillagerMoveGoal::Meeting,
                                pos_vec(meeting),
                                ACTIVITY_SPEED_MODIFIER,
                                MEET_WALK_TIMEOUT,
                            );
                        } else {
                            if state.move_goal == VillagerMoveGoal::Meeting {
                                clear_move(state);
                            }
                            if (center_dist_sq(meeting, mob.position) as f64).sqrt()
                                <= MEET_STROLL_RADIUS
                                && state.game_time - state.last_meet_stroll
                                    >= STROLL_AROUND_POI_INTERVAL
                            {
                                state.last_meet_stroll = state.game_time;
                                let mut rng = mob.rng;
                                let target = crate::entity::ai::behaviors::pick_random_target(
                                    world,
                                    mob.position,
                                    width,
                                    height,
                                    &mut rng,
                                    STROLL_AROUND_POI_RANGE,
                                    0.0,
                                    STROLL_AROUND_POI_Y,
                                    WANDER_TRIES,
                                    false,
                                );
                                mob.rng = rng;
                                if let Some(target) = target {
                                    set_move(
                                        state,
                                        VillagerMoveGoal::Random,
                                        target,
                                        STROLL_SPEED_MODIFIER,
                                        WANDER_TIMEOUT,
                                    );
                                }
                            } else if state.target.is_none() {
                                mob.yaw = yaw_between(mob.position, pos_vec(meeting));
                            }
                        }
                    }
                }
                // `getIdlePackage` : VillageBoundRandomStroll (0.5, 10, 7)
                // et DoNothing(30, 60).
                VillagerSchedule::Idle => {
                    state.activity = if state.wander_pause > 0 {
                        VillagerActivity::Idle
                    } else {
                        VillagerActivity::Wander
                    };
                    if state.target.is_none() && state.wander_pause == 0 {
                        let mut rng = mob.rng;
                        let target = crate::entity::ai::behaviors::pick_random_target(
                            world,
                            mob.position,
                            width,
                            height,
                            &mut rng,
                            WANDER_RADIUS,
                            0.0,
                            WANDER_Y,
                            WANDER_TRIES,
                            false,
                        );
                        mob.rng = rng;
                        let target = target.map(|mut target| {
                            let d = Vector3::new(
                                target.x - state.anchor.x,
                                0.0,
                                target.z - state.anchor.z,
                            );
                            if d.magnitude() > WANDER_RADIUS {
                                let clamped = state.anchor + d.normalize() * WANDER_RADIUS;
                                target.x = clamped.x;
                                target.z = clamped.z;
                            }
                            target
                        });
                        match target {
                            Some(target) => set_move(
                                state,
                                VillagerMoveGoal::Random,
                                target,
                                ACTIVITY_SPEED_MODIFIER,
                                WANDER_TIMEOUT,
                            ),
                            None => {
                                state.wander_pause = WANDER_PAUSE_MIN
                                    + crate::entity::rand_int(&mut mob.rng, WANDER_PAUSE_SPAN)
                                        as i32
                            }
                        }
                    }
                }
                // `getPlayPackage` : PlayTagWithOtherKids (priorité 5, 1/10
                // par tick) ou, quand `VISIBLE_VILLAGER_BABIES` est absent
                // (liste vide), le `RunOne` de repli (errance bornée ici,
                // géré par `villager_social_tick` pour voir les autres bébés).
                VillagerSchedule::Play => {
                    state.activity = if state.wander_pause > 0 {
                        VillagerActivity::Idle
                    } else {
                        VillagerActivity::Wander
                    };
                }
            }
        }

        // `ShowTradesToPlayer` et `GiveGiftToHero` (packages WORK/MEET/IDLE).
        let interaction_package = state.raid.activity.is_none()
            && matches!(
                state.schedule,
                VillagerSchedule::Work | VillagerSchedule::Meet | VillagerSchedule::Idle
            );
        if interaction_package && !state.sleeping && !mob.baby {
            tick_show_trades(state, &mut mob.equipment, mob.position, player_pos);
        } else if state.show_trades.active || state.show_trades.interaction_target {
            stop_show_trades(state, &mut mob.equipment);
        }
        if interaction_package && !state.sleeping {
            let hero = state.hero_of_the_village;
            let now = state.game_time;
            tick_give_gift_to_hero(
                state,
                world,
                mob.position,
                player_pos,
                hero,
                mob.baby,
                now,
                &mut mob.rng,
            );
        } else if state.gift.active {
            stop_give_gift(state, &mut mob.rng);
        }

        // `Mob.baseTick` : `random.nextInt(1000) < ambientSoundTime++`, puis
        // remise à `-getAmbientSoundInterval()` (80). `Villager.getAmbientSound`
        // renvoie `VILLAGER_TRADE` en commerce et rien en dormant ;
        // `WanderingTrader` a ses propres sons.
        let roll = crate::entity::rand_int(&mut mob.rng, 1000) as i32;
        let ambient = state.ambient_sound_time;
        state.ambient_sound_time = ambient.saturating_add(1);
        if roll < ambient {
            state.ambient_sound_time = -AMBIENT_SOUND_INTERVAL;
            if !state.sleeping {
                let sound = match (mob.kind, state.trading) {
                    (MobKind::WanderingTrader, true) => "entity.wandering_trader.trade",
                    (MobKind::WanderingTrader, false) => "entity.wandering_trader.ambient",
                    (_, true) => "entity.villager.trade",
                    (_, false) => "entity.villager.ambient",
                };
                mob.pending_mob_sounds.push((sound, 1.0));
            }
        }
    }

    // Résout les événements de particules différés (`HAPPY_VILLAGER` 14,
    // `levelEvent 1505`) en particules concrètes pour l'app.
    {
        let mob_position = mob.position;
        let has_events = mob
            .villager
            .as_ref()
            .is_some_and(|state| !state.pending_particle_events.is_empty());
        if has_events {
            let mut rng = mob.rng;
            if let Some(state) = mob.villager.as_mut() {
                resolve_villager_particle_events(
                    state,
                    world,
                    mob_position,
                    width,
                    height,
                    &mut rng,
                );
            }
            mob.rng = rng;
        }
    }

    // Vide les files d'effets/sons/objets de l'état villageois :
    //   - sons : `Mob.pending_mob_sounds` (positionnés au mob ; les sons de
    //     bloc sont donc approximés à la position du villageois) ;
    //   - effets : `Mob.add_effect` (Régénération après montée de niveau) ;
    //   - objets : file de dépôt au sol drainée par `app::mobs` pour tous les
    //     mobs (`Mob::take_pending_barter_drops`) — le villageois n'a pas de
    //     ramassage d'`ItemEntity` dans le moteur.
    let (sounds, effects, drops, look_target) = {
        let Some(state) = mob.villager.as_mut() else {
            return;
        };
        state.assign_profession_when_spawned = false;
        (
            std::mem::take(&mut state.pending_sounds),
            std::mem::take(&mut state.pending_effects),
            std::mem::take(&mut state.pending_drops),
            state.look_target,
        )
    };
    for sound in sounds {
        mob.pending_mob_sounds.push((sound, 1.0));
    }
    for effect in effects {
        mob.add_effect(effect);
    }
    mob.ai.pending_barter_drops.extend(drops);
    if let Some(look) = look_target {
        mob.yaw = yaw_between(mob.position, look);
    }

    let (target, goal, speed_mult, jump_requested) = {
        let Some(state) = mob.villager.as_mut() else {
            return;
        };
        let jump = state.jump_requested;
        state.jump_requested = false;
        (state.target, state.move_goal, state.target_speed, jump)
    };
    let Some(target) = target else {
        mob.ai.desired = Vector3::new(0.0, 0.0, 0.0);
        // `JumpControl.jump()` différé par un comportement inter-mobs
        // (`JumpOnBed`) : posé après le reset du saut sans cible.
        mob.ai.jump = jump_requested;
        return;
    };
    let speed = mob.kind.speed() * speed_mult;
    if !mob.follow_target(world, target, speed) {
        // `VillagerOpenDoorGoal` : la cible est derrière une porte fermée →
        // ouvre-la avant la poursuite directe (le chemin A* la voit fermée).
        mob.try_open_door(world, target);
        mob.steer_directly(target, speed);
    }
    if jump_requested {
        mob.ai.jump = true;
    }
    // Arrivé sur une cible : libère la cible (et arme `DoNothing` pour une
    // errance). `StrollToPoiList` s'arrête à 1 bloc (`WalkTarget` stop 1).
    let reach = match goal {
        VillagerMoveGoal::SecondaryJobSite => STROLL_TO_POI_LIST_STOP_DISTANCE as f32,
        VillagerMoveGoal::LookTarget => LOOK_TARGET_STOP_DISTANCE,
        VillagerMoveGoal::Random
        | VillagerMoveGoal::Flee
        | VillagerMoveGoal::WantedItem
        | VillagerMoveGoal::PlayFlee => 0.6,
        _ => 0.0,
    };
    if reach > 0.0 && horizontal_dist(mob.position, target) < reach {
        if let Some(state) = mob.villager.as_mut() {
            clear_move(state);
            if goal == VillagerMoveGoal::Random {
                state.wander_pause = WANDER_PAUSE_MIN
                    + crate::entity::rand_int(&mut mob.rng, WANDER_PAUSE_SPAN) as i32;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::BLOCK_STONE;

    fn data() -> bool {
        crate::minecraft_data::init()
    }

    fn stack_of(name: &str, count: u8) -> crate::inventory::ItemStack {
        let id = crate::minecraft_data::item_id_u16(name).expect("item Vanilla");
        crate::inventory::ItemStack::new_item(id, count)
    }

    fn flat_world() -> World {
        let mut world = World::new();
        for cx in -1..=1 {
            for cz in -1..=1 {
                world.get_or_create_chunk(cx, cz);
            }
        }
        for x in -16..=32 {
            for z in -16..=32 {
                world.set_block_world(x, 64, z, BLOCK_STONE);
                for y in 65..=70 {
                    world.set_block_world(x, y, z, 0);
                }
            }
        }
        world
    }

    fn pos(x: i32, y: i32, z: i32) -> Pos {
        Pos::new(x, y, z)
    }

    /// Offres déterministes, niveau 1, profession/XP cohérents.
    #[test]
    fn trades_et_niveaux_deterministes() {
        data();
        let a = VillagerState::new(Profession::Farmer, 0xDEAD_BEEF);
        let b = VillagerState::new(Profession::Farmer, 0xDEAD_BEEF);
        assert_eq!(a.offers(), b.offers());
        assert_eq!(
            a.offers(),
            trades_for(Profession::Farmer, 1, 0xDEAD_BEEF).as_slice()
        );
        assert_eq!(a.profession(), Profession::Farmer);
        assert_eq!(a.level(), 1);
        assert_eq!(a.xp(), 0);
        assert!(a.offers().iter().all(|o| o.max_uses > 0));

        // Nitwit : aucune offre.
        let nitwit = VillagerState::new(Profession::Nitwit, 7);
        assert!(nitwit.offers().is_empty());
        assert_eq!(nitwit.available_offers().count(), 0);

        // XP cumulée -> niveau : `rewardTradeXp` arme `updateMerchantTimer = 40`
        // et `increaseMerchantCareer` s'applique 40 ticks plus tard
        // (`Villager.customServerAiStep`), pas immédiatement après l'échange.
        let mut v = VillagerState::new(Profession::Farmer, 9);
        let mut applied = 0;
        while v.level() == 1 && applied < 100 {
            if v.remaining_uses(0) == 0 {
                v.restock_at(v.game_time + 2_401);
            }
            assert!(v.apply_trade(0).is_some());
            for _ in 0..MERCHANT_LEVEL_UP_DELAY {
                v.tick_merchant();
            }
            applied += 1;
        }
        assert!(v.level() >= 2, "xp={} niveau={}", v.xp(), v.level());
        assert_eq!(
            v.offers(),
            trades_for(Profession::Farmer, v.level(), 9).as_slice()
        );
    }

    /// Restock remet les compteurs à zéro et relance l'horloge.
    #[test]
    fn restock_reinitialise_les_utilisations() {
        data();
        let mut v = VillagerState::new(Profession::Librarian, 3);
        let before = v.remaining_uses(0);
        assert!(v.apply_trade(0).is_some());
        assert!(v.remaining_uses(0) < before);
        let demand_before = v.offers[0].demand;
        let max_uses = v.offers[0].max_uses as i32;
        v.restock();
        assert_eq!(v.remaining_uses(0), before);
        assert_eq!(v.last_restock_game_time, v.game_time);
        assert_eq!(v.number_of_restocks_today, 1);
        // `Villager.restock` appelle `updateDemand` avant `resetUses` :
        // demand + uses - (maxUses - uses), avec uses = 1.
        assert_eq!(v.offers[0].demand, demand_before + 1 - (max_uses - 1));
    }

    /// `Villager.shouldRestock` : quota de 2 restocks/jour, second après
    /// 2400 ticks, remise à zéro au changement de jour.
    #[test]
    fn should_restock_quotidien() {
        data();
        let mut v = VillagerState::new(Profession::Librarian, 3);
        // Toutes les offres sont disponibles : aucun restock nécessaire.
        assert!(!v.should_restock(0, 1_000));
        // Épuise une offre.
        v.uses[0] = v.offers[0].max_uses;
        assert!(v.needs_to_restock());
        assert!(v.should_restock(2_000, 1_001));
        v.restock_at(1_001);
        assert_eq!(v.number_of_restocks_today, 1);
        assert!(!v.should_restock(2_000, 2_000), "second restock trop tôt");
        v.uses[0] = v.offers[0].max_uses;
        assert!(v.should_restock(2_000, 1_001 + 2_401));
        v.restock_at(1_001 + 2_401);
        assert_eq!(v.number_of_restocks_today, 2);
        v.uses[0] = v.offers[0].max_uses;
        assert!(!v.should_restock(2_000, 15_000), "quota de deux atteint");
        // Nouveau jour : `catchUpDemand` remet le quota à zéro.
        v.uses[0] = v.offers[0].max_uses;
        assert!(v.should_restock(DAY_LENGTH, 24_000));
        assert_eq!(v.number_of_restocks_today, 0);
    }

    /// `increaseMerchantCareer` ajoute les offres du nouveau niveau sans
    /// effacer les utilisations déjà consommées des offres précédentes.
    #[test]
    fn montee_de_niveau_ajoute_des_offres_sans_reset_des_uses() {
        data();
        let mut v = VillagerState::new(Profession::Farmer, 0xABCD);
        let level1_len = v.offers.len();
        assert_eq!(level1_len, 2);
        // Une utilisation sur la première offre.
        assert!(v.apply_trade(0).is_some());
        assert_eq!(v.uses[0], 1);
        // Monte au niveau 2 par l'XP cumulée (seuil 10).
        v.data.xp = 10;
        assert!(v.level_up());
        assert_eq!(v.level(), 2);
        assert!(v.offers.len() > level1_len);
        assert_eq!(v.uses[0], 1, "uses du niveau 1 conservés");
        assert_eq!(v.offers[0], trades_for(Profession::Farmer, 2, 0xABCD)[0]);
    }

    /// `updateSpecialPrices` applique la remise de réputation puis
    /// `resetSpecialPrices` l'efface (pas de cumul à la réouverture).
    #[test]
    fn remise_de_reputation_appliquee_et_effacee() {
        data();
        let mut v = VillagerState::new(Profession::Librarian, 3);
        let base = v.offers[0].cost_a_count();
        let player = [1, 2, 3, 4];
        v.set_player_uuid(player);
        v.gossips.add(player, GossipType::MajorPositive, 2);
        // 2 × poids 5 = 10 → floor(10 × 0.05) = 0 pour la 1re offre d'un
        // bibliothécaire ; on ajoute assez de potins pour une remise visible.
        v.gossips.add(player, GossipType::MinorPositive, 25);
        assert_eq!(v.current_player_reputation(), 35);
        v.update_special_prices();
        assert!(v.offers[0].special_price < 0);
        assert!(v.offers[0].cost_a_count() < base);
        v.reset_special_prices();
        assert_eq!(v.offers[0].special_price, 0);
        assert_eq!(v.offers[0].cost_a_count(), base);
    }

    /// Valeurs exactes de `GossipType` (poids, bornes, décroissances).
    #[test]
    fn gossip_type_valeurs_vanilla() {
        let expected = [
            (GossipType::MajorNegative, "major_negative", -5, 100, 10, 10),
            (GossipType::MinorNegative, "minor_negative", -1, 200, 20, 20),
            (GossipType::MinorPositive, "minor_positive", 1, 200, 1, 5),
            (GossipType::MajorPositive, "major_positive", 5, 100, 0, 100),
            (GossipType::Trading, "trading", 1, 25, 2, 20),
        ];
        assert_eq!(GossipType::ALL.len(), expected.len());
        for (kind, id, weight, max, decay_day, decay_transfer) in expected {
            assert_eq!(kind.id(), id);
            assert_eq!(GossipType::from_id(id), Some(kind));
            assert_eq!(kind.weight(), weight);
            assert_eq!(kind.max(), max);
            assert_eq!(kind.decay_per_day(), decay_day);
            assert_eq!(kind.decay_per_transfer(), decay_transfer);
        }
        assert_eq!(REPUTATION_CHANGE_PER_EVENT, 25);
        assert_eq!(REPUTATION_CHANGE_PER_EVERLASTING_MEMORY, 20);
        assert_eq!(REPUTATION_CHANGE_PER_TRADE, 2);
    }

    /// Ajout : fusion additive, borne `max`, seuil de rejet 2, réputation
    /// pondérée et décroissance quotidienne.
    #[test]
    fn gossip_ajout_bornes_et_decroissance() {
        let mut g = GossipContainer::new();
        let player = [7, 8, 9, 10];
        g.add(player, GossipType::MajorNegative, 25);
        g.add(player, GossipType::MajorNegative, 25);
        assert_eq!(g.get_total_reputation(&player), -250);
        // Borne : 60 + 100 → max 100 (pas 160).
        g.add(player, GossipType::MajorNegative, 100);
        assert_eq!(
            g.entries()[&player].entries[&GossipType::MajorNegative],
            100
        );
        // Sous le seuil 2 : la valeur disparaît.
        g.add(player, GossipType::MinorPositive, 1);
        assert!(!g.entries()[&player]
            .entries
            .contains_key(&GossipType::MinorPositive));
        // Décroissance : major negative 100 - 10 = 90 ; trading 2 - 2 = 0 → oubli.
        g.add(player, GossipType::Trading, 2);
        g.decay();
        assert_eq!(g.entries()[&player].entries[&GossipType::MajorNegative], 90);
        assert!(!g.entries()[&player]
            .entries
            .contains_key(&GossipType::Trading));
        // Une cible vide est retirée.
        g.remove_all_of_type(GossipType::MajorNegative);
        assert!(g.entries().is_empty());
    }

    /// `transferFrom` : sélection pondérée déterministe et fusion `max` après
    /// `decayPerTransfer`.
    #[test]
    fn gossip_partage_deterministe() {
        let player = [3, 1, 4, 1];
        let mut source = GossipContainer::new();
        source.add(player, GossipType::MajorPositive, 20);
        source.add(player, GossipType::MinorPositive, 10);

        let mut a = GossipContainer::new();
        let mut rng_a = 0x1234_5678u32;
        a.transfer_from(&source, &mut rng_a, 10);
        let mut b = GossipContainer::new();
        let mut rng_b = 0x1234_5678u32;
        b.transfer_from(&source, &mut rng_b, 10);
        assert_eq!(a, b, "même graine ⇒ même partage");
        // Major positive : transfert interdit (20 - 100 < 2) ; minor positive
        // 10 - 5 = 5.
        assert!(!a.entries()[&player]
            .entries
            .contains_key(&GossipType::MajorPositive));
        assert_eq!(a.entries()[&player].entries[&GossipType::MinorPositive], 5);
        // Un second transfert ne descend pas en dessous de la valeur existante.
        a.transfer_from(&source, &mut rng_a, 10);
        assert_eq!(a.entries()[&player].entries[&GossipType::MinorPositive], 5);
    }

    /// `Gossips` : aller-retour NBT exact (Target/Type/Value).
    #[test]
    fn gossip_nbt_aller_retour() {
        let mut g = GossipContainer::new();
        let p1 = [1, -2, 3, -4];
        let p2 = [5, 6, 7, 8];
        g.add(p1, GossipType::MajorNegative, 25);
        g.add(p1, GossipType::Trading, 4);
        g.add(p2, GossipType::MajorPositive, 20);
        let tag = g.store();
        let mut restored = GossipContainer::new();
        restored.update(&tag);
        assert_eq!(restored, g);
        // Une valeur <= 0 est refusée par `ExtraCodecs.POSITIVE_INT`.
        let filtered = Tag::List {
            elem_type: 10,
            items: vec![Tag::Compound(vec![
                ("Target".to_string(), Tag::IntArray(p1.to_vec())),
                (
                    "Type".to_string(),
                    Tag::String(GossipType::Trading.id().to_string()),
                ),
                ("Value".to_string(), Tag::Int(0)),
            ])],
        };
        let mut empty = GossipContainer::new();
        empty.update(&filtered);
        assert!(empty.entries().is_empty());
    }

    /// Événements : guérison, commerce, coup et meurtre (Java
    /// `Villager.onReputationEventFrom`).
    #[test]
    fn gossip_evenements_reputation() {
        let mut v = VillagerState::new(Profession::Farmer, 1);
        let player = [9, 9, 9, 9];
        v.on_reputation_event(ReputationEvent::ZombieVillagerCured, player);
        assert_eq!(v.get_player_reputation(player), 20 * 5 + 25);
        v.on_reputation_event(ReputationEvent::Trade, player);
        assert_eq!(v.get_player_reputation(player), 20 * 5 + 25 + 2);
        v.on_reputation_event(ReputationEvent::VillagerHurt, player);
        assert_eq!(v.get_player_reputation(player), 20 * 5 + 25 + 2 - 25);
        v.on_reputation_event(ReputationEvent::VillagerKilled, player);
        assert_eq!(v.get_player_reputation(player), 20 * 5 + 25 + 2 - 25 - 125);
        // `GOLEM_KILLED` ne change rien.
        let before = v.get_player_reputation(player);
        v.on_reputation_event(ReputationEvent::GolemKilled, player);
        assert_eq!(v.get_player_reputation(player), before);
    }

    /// Le commerce ajoute `TRADING +2` au joueur courant.
    #[test]
    fn trade_ajoute_potin_trading() {
        data();
        let mut v = VillagerState::new(Profession::Farmer, 5);
        let player = [4, 4, 4, 4];
        v.set_player_uuid(player);
        assert_eq!(v.get_player_reputation(player), 0);
        assert!(v.apply_trade(0).is_some());
        // `rewardTradeXp` mémorise `lastTradedPlayer` ; `onReputationEvent(TRADE)`
        // est appliqué au tick suivant (`customServerAiStep`).
        assert_eq!(v.get_player_reputation(player), 0);
        assert_eq!(v.last_traded_player, Some(player));
        v.tick_merchant();
        assert_eq!(v.get_player_reputation(player), 2);
        assert_eq!(v.last_traded_player, None);
    }

    /// Partage entre deux villageois : cooldown 1200 ticks et transfert.
    #[test]
    fn gossip_partage_entre_villageois() {
        let player = [2, 2, 2, 2];
        let mut a = VillagerState::new(Profession::Farmer, 1);
        let mut b = VillagerState::new(Profession::Farmer, 2);
        b.gossips.add(player, GossipType::MinorPositive, 10);
        let mut rng = 42u32;
        // `lastGossipTime` part de 0 : premier partage possible à 1200 ticks
        // (`gameTime >= lastGossipTime + 1200`).
        a.gossip(&mut b, &mut rng, 1_200);
        assert_eq!(a.get_player_reputation(player), 5);
        assert_eq!(a.last_gossip_time, 1_200);
        assert_eq!(b.last_gossip_time, 1_200);
        // Cooldown : rien avant 2400.
        a.gossip(&mut b, &mut rng, 2_000);
        assert_eq!(a.get_player_reputation(player), 5);
        // Nouveau partage à 2400 : fusion max, pas de cumul.
        a.gossip(&mut b, &mut rng, 2_400);
        assert_eq!(a.get_player_reputation(player), 5);
    }

    /// `maybeDecayGossip` : premier tick mémorisé, décroissance à +24000.
    #[test]
    fn gossip_decroissance_quotidienne() {
        let mut v = VillagerState::new(Profession::Farmer, 1);
        let player = [6, 6, 6, 6];
        v.gossips.add(player, GossipType::MinorPositive, 25);
        v.game_time = 500;
        v.maybe_decay_gossip();
        assert_eq!(v.last_gossip_decay_time, 500);
        assert_eq!(v.get_player_reputation(player), 25);
        v.game_time = 500 + GOSSIP_DECAY_TICKS - 1;
        v.maybe_decay_gossip();
        assert_eq!(v.get_player_reputation(player), 25);
        v.game_time = 500 + GOSSIP_DECAY_TICKS;
        v.maybe_decay_gossip();
        // minor_positive : 25 - 1 = 24.
        assert_eq!(v.get_player_reputation(player), 24);
        assert_eq!(v.last_gossip_decay_time, 500 + GOSSIP_DECAY_TICKS);
    }

    /// `state_from_java` relit `Gossips` / `LastGossipDecay` et adopte l'unique
    /// cible comme joueur courant (monde Java mono-joueur).
    #[test]
    fn gossip_state_from_java() {
        data();
        let player = [11, 22, 33, 44];
        let raw = Tag::Compound(vec![
            (
                "Gossips".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![Tag::Compound(vec![
                        ("Target".to_string(), Tag::IntArray(player.to_vec())),
                        (
                            "Type".to_string(),
                            Tag::String(GossipType::MajorPositive.id().to_string()),
                        ),
                        ("Value".to_string(), Tag::Int(20)),
                    ])],
                },
            ),
            ("LastGossipDecay".to_string(), Tag::Long(24_000)),
        ]);
        let mut rng = 7u32;
        let state = state_from_java(&raw, Vector3::new(0.0, 64.0, 0.0), &mut rng);
        assert_eq!(state.player_uuid, player);
        assert_eq!(state.current_player_reputation(), 100);
        assert_eq!(state.last_gossip_decay_time, 24_000);
        assert_eq!(state.game_time, 24_000);
    }

    /// `Villager.updateSpecialPrices` utilise la réputation des potins.
    #[test]
    fn prix_refletent_la_reputation_reelle() {
        data();
        let player = [8, 8, 8, 8];
        let mut v = VillagerState::new(Profession::Librarian, 11);
        v.set_player_uuid(player);
        v.gossips.add(player, GossipType::MajorPositive, 100);
        // 100 × 5 = 500 → remise énorme bornée par `cost_a_count` à 1.
        v.update_special_prices();
        assert_eq!(v.offers[0].cost_a_count(), 1);
        v.reset_special_prices();
        // Réputation négative : majoration (on retire le potin positif).
        let base = v.offers[0].cost_a_count();
        v.gossips.remove_all_of_type(GossipType::MajorPositive);
        v.gossips.add(player, GossipType::MajorNegative, 100);
        v.update_special_prices();
        assert!(v.offers[0].cost_a_count() > base);
        v.reset_special_prices();
    }

    /// Réservation puis libération des tickets POI (lit, établi, cloche).
    #[test]
    fn reservation_et_liberation_poi() {
        let mut m = PoiManager::new();
        let home = pos(2, 64, 2);
        let job = pos(6, 64, 2);
        let bell = pos(0, 64, 0);
        m.add_default(home, PoiType::Home).unwrap();
        m.add_default(job, PoiType::JobSite).unwrap();
        m.add_default(bell, PoiType::Meeting).unwrap();

        let mut v = VillagerState::new(Profession::Farmer, 1);
        let n = acquire_pois(&mut v, pos(3, 64, 3), &mut m);
        assert_eq!(n, 3);
        assert_eq!(v.home, Some(home));
        assert_eq!(v.job_site, Some(job));
        assert_eq!(v.meeting, Some(bell));
        assert_eq!(m.get(home).unwrap().free_tickets, 0);
        assert_eq!(m.get(job).unwrap().free_tickets, 0);

        // Un second villageois ne peut pas prendre un lit/établi plein ; la
        // cloche (32 tickets) reste disponible.
        let mut w = VillagerState::new(Profession::Mason, 2);
        assert_eq!(acquire_pois(&mut w, pos(3, 64, 3), &mut m), 1);
        assert!(w.home.is_none() && w.job_site.is_none());
        assert_eq!(w.meeting, Some(bell));
        assert_eq!(release_pois(&mut w, &mut m), 1);

        assert_eq!(release_pois(&mut v, &mut m), 3);
        assert_eq!(v.home, None);
        assert_eq!(m.get(home).unwrap().free_tickets, 1);
        // Libération idempotente.
        assert_eq!(release_pois(&mut v, &mut m), 0);
    }

    /// L'IA d'errance reste bornée autour de l'ancre et ne panique pas.
    #[test]
    fn ia_errance_bornee_sans_panique() {
        let mut world = flat_world();
        let mut rng = 0x1234_5678;
        let anchor = Vector3::new(8.5, 65.0, 8.5);
        let mut mob = spawn_villager(Profession::Farmer, Some("plains"), anchor, &mut rng);
        assert!(mob.villager.is_some());
        for _ in 0..600 {
            mob.tick(&mut world, None);
            let d = horizontal_dist(mob.position, anchor);
            assert!(
                d <= WANDER_RADIUS + 1.5,
                "villageois sorti de l'errance : d={d}"
            );
        }
        assert!(mob.health > 0.0);
        assert_eq!(mob.ai.panic_ticks, 0);
    }

    /// Nuit + lit : le villageois rejoint la maison et s'endort ; commerce :
    /// il s'arrête et regarde le joueur.
    #[test]
    fn lit_et_commerce() {
        let mut world = flat_world();
        let mut rng = 99u32;
        let mut mob = spawn_villager(
            Profession::Farmer,
            Some("plains"),
            Vector3::new(8.5, 65.0, 8.5),
            &mut rng,
        );
        // Lit Vanilla : pied en (12,65,8), tête en (12,65,7) (facing=north).
        let bed = crate::minecraft_data::id_by_name("red_bed").expect("lit");
        let foot = crate::world::block::state_with(
            bed,
            &[("part", "foot"), ("facing", "north"), ("occupied", "false")],
        )
        .unwrap();
        let head = crate::world::block::state_with(
            bed,
            &[("part", "head"), ("facing", "north"), ("occupied", "false")],
        )
        .unwrap();
        world.set_state_world(12, 65, 8, foot);
        world.set_state_world(12, 65, 7, head);
        let home = pos(12, 65, 8);
        world.pois.add_default(home, PoiType::Home).unwrap();
        world.pois.reserve(home).unwrap();
        {
            let state = mob.villager.as_mut().unwrap();
            state.home = Some(home);
            state.night = true;
            state.day_time = SCHEDULE_REST_START;
        }
        for _ in 0..400 {
            mob.tick(&mut world, None);
            if mob.villager.as_ref().unwrap().sleeping {
                break;
            }
        }
        assert!(mob.villager.as_ref().unwrap().sleeping, "doit s'endormir");
        assert_eq!(
            crate::world::block::property(world.get_state_world(12, 65, 7), "occupied"),
            Some("true"),
            "lit marqué occupé"
        );

        // Commerce : joueur à 1 bloc -> activité Trade, vitesse nulle.
        let player = PlayerPhysics::new(cgmath::Point3::new(
            mob.position.x + 1.0,
            mob.position.y,
            mob.position.z,
        ));
        {
            let state = mob.villager.as_mut().unwrap();
            state.night = false;
            state.day_time = 6_000;
            state.trading = true;
        }
        mob.tick(&mut world, Some(&player));
        let v = mob.villager.as_ref().unwrap();
        assert_eq!(v.activity, VillagerActivity::Trade);
        assert!(mob.ai.desired.magnitude2() < 1.0e-6);
        assert!(!v.sleeping, "réveillé hors REST");
        assert_eq!(
            crate::world::block::property(world.get_state_world(12, 65, 7), "occupied"),
            Some("false"),
            "lit libéré au réveil"
        );
    }

    /// `Schedule.VILLAGER_DEFAULT` / `VILLAGER_BABY` : escaliers exacts
    /// (`changeActivityAt`).
    #[test]
    fn schedule_vanilla_par_heure() {
        assert_eq!(VillagerSchedule::at(0, false), VillagerSchedule::Rest);
        assert_eq!(VillagerSchedule::at(9, false), VillagerSchedule::Rest);
        assert_eq!(VillagerSchedule::at(10, false), VillagerSchedule::Idle);
        assert_eq!(VillagerSchedule::at(1_999, false), VillagerSchedule::Idle);
        assert_eq!(VillagerSchedule::at(2_000, false), VillagerSchedule::Work);
        assert_eq!(VillagerSchedule::at(8_999, false), VillagerSchedule::Work);
        assert_eq!(VillagerSchedule::at(9_000, false), VillagerSchedule::Meet);
        assert_eq!(VillagerSchedule::at(10_999, false), VillagerSchedule::Meet);
        assert_eq!(VillagerSchedule::at(11_000, false), VillagerSchedule::Idle);
        assert_eq!(VillagerSchedule::at(11_999, false), VillagerSchedule::Idle);
        assert_eq!(VillagerSchedule::at(12_000, false), VillagerSchedule::Rest);
        assert_eq!(VillagerSchedule::at(23_999, false), VillagerSchedule::Rest);
        assert_eq!(VillagerSchedule::at(24_000, false), VillagerSchedule::Rest);

        // Bébés : IDLE 10..3000, PLAY 3000..6000, IDLE 6000..10000,
        // PLAY 10000..12000, REST ensuite.
        assert_eq!(VillagerSchedule::at(2_999, true), VillagerSchedule::Idle);
        assert_eq!(VillagerSchedule::at(3_000, true), VillagerSchedule::Play);
        assert_eq!(VillagerSchedule::at(6_000, true), VillagerSchedule::Idle);
        assert_eq!(VillagerSchedule::at(10_000, true), VillagerSchedule::Play);
        assert_eq!(VillagerSchedule::at(12_000, true), VillagerSchedule::Rest);
    }

    /// `updateActivityFromSchedule` : WORK sans établi et MEET sans cloche
    /// retombent sur IDLE (`addActivityWithConditions`).
    #[test]
    fn schedule_conditions_activite() {
        let mut v = VillagerState::new(Profession::Farmer, 1);
        v.day_time = 3_000;
        update_schedule(&mut v, false, false);
        assert_eq!(v.schedule, VillagerSchedule::Idle, "pas d'établi");
        v.job_site = Some(pos(3, 64, 3));
        v.game_time += 1_000;
        update_schedule(&mut v, false, false);
        assert_eq!(v.schedule, VillagerSchedule::Work);
        v.day_time = 10_000;
        v.game_time += 1_000;
        update_schedule(&mut v, false, false);
        assert_eq!(v.schedule, VillagerSchedule::Idle, "pas de cloche");
        v.meeting = Some(pos(0, 64, 0));
        v.game_time += 1_000;
        update_schedule(&mut v, false, false);
        assert_eq!(v.schedule, VillagerSchedule::Meet);
        v.night = true;
        v.game_time += 1_000;
        update_schedule(&mut v, false, true);
        assert_eq!(v.schedule, VillagerSchedule::Rest);
    }

    /// `getMeetPackage` : la cloche (9 000–11 000) attire le villageois à
    /// moins de 6 blocs (`SetWalkTargetFromBlockMemory`).
    #[test]
    fn meet_rejoint_la_cloche() {
        let mut world = flat_world();
        let mut rng = 0x5151;
        let mut mob = spawn_villager(
            Profession::Farmer,
            Some("plains"),
            Vector3::new(8.5, 65.0, 8.5),
            &mut rng,
        );
        let meeting = pos(18, 65, 8);
        {
            let state = mob.villager.as_mut().unwrap();
            state.meeting = Some(meeting);
            state.day_time = 10_000;
        }
        let start = horizontal_dist(mob.position, pos_vec(meeting));
        for _ in 0..600 {
            mob.tick(&mut world, None);
        }
        let end = horizontal_dist(mob.position, pos_vec(meeting));
        assert!(
            end < start - 2.0,
            "doit se rapprocher de la cloche : {start} → {end}"
        );
        assert!(
            end <= MEET_CLOSE_ENOUGH as f32 + 2.0,
            "reste près de la cloche : {end}"
        );
    }

    /// `VillagerHostilesSensor` : un zombie visible dans le rayon d'alerte
    /// remplit `NEAREST_HOSTILE` (et déclenche PANIC au tick suivant).
    #[test]
    fn capteur_hostile_remplit_la_memoire() {
        let mut world = flat_world();
        let mut rng = 0x1234;
        let villager = spawn_villager(
            Profession::Farmer,
            Some("plains"),
            Vector3::new(8.5, 65.0, 8.5),
            &mut rng,
        );
        let zombie = Mob::new(MobKind::Zombie, Vector3::new(13.5, 65.0, 8.5), &mut rng);
        let mut mobs = vec![villager, zombie];
        assign_hostiles(&mut mobs, &world);
        assert_eq!(
            mobs[0].villager.as_ref().unwrap().hostile,
            Some(Vector3::new(13.5, 65.0, 8.5))
        );
        assert!(mobs[1].villager.is_none());
        // Le tick suivant passe en PANIC.
        mobs[0].tick(&mut world, None);
        assert_eq!(
            mobs[0].villager.as_ref().unwrap().activity,
            VillagerActivity::Panic
        );
    }

    /// `ValidateNearbyPoi` : un établi dont le bloc a disparu libère le ticket
    /// et la mémoire ; `AcquirePoi` en retrouve un autre dans 48 blocs.
    #[test]
    fn poi_valides_et_reacquis() {
        data();
        let mut world = flat_world();
        let mut rng = 5u32;
        let mut mob = spawn_villager(
            Profession::Farmer,
            Some("plains"),
            Vector3::new(8.5, 65.0, 8.5),
            &mut rng,
        );
        let old_job = pos(10, 65, 8);
        let new_job = pos(14, 65, 8);
        world.pois.add_default(old_job, PoiType::JobSite).unwrap();
        world.pois.reserve(old_job).unwrap();
        {
            let state = mob.villager.as_mut().unwrap();
            state.job_site = Some(old_job);
            state.day_time = 3_000;
            state.game_time = 1_000;
        }
        validate_pois(mob.villager.as_mut().unwrap(), &mut world, mob.position);
        assert_eq!(
            mob.villager.as_ref().unwrap().job_site,
            None,
            "POI sans bloc de travail oublié"
        );
        assert_eq!(world.pois.get(old_job).unwrap().free_tickets, 1);
        // Le bloc a disparu : le `PoiManager` du monde retire aussi l'entrée
        // (`PoiManager.checkConsistencyWithBlocks`).
        world.pois.remove(old_job);
        // `ResetProfession` : sans établi, XP 0 et niveau 1, le fermier
        // redevient `None` ; `AcquirePoi` retrouve l'établi voisin comme
        // `POTENTIAL_JOB_SITE` après les délais 20 + nextInt(20)
        // (`JitteredLinearRetry`), `GoToPotentialJobSite` l'approche puis
        // `AssignProfessionFromJobSite` le promeut à ≤ 2 blocs.
        world.set_block_world(
            new_job.x,
            new_job.y,
            new_job.z,
            crate::minecraft_data::id_by_name("composter").expect("composteur"),
        );
        world.pois.add_default(new_job, PoiType::JobSite).unwrap();
        let mut reassigned = false;
        for _ in 0..600 {
            mob.tick(&mut world, None);
            if mob.villager.as_ref().unwrap().job_site == Some(new_job) {
                reassigned = true;
                break;
            }
        }
        let state = mob.villager.as_ref().unwrap();
        assert!(reassigned, "établi réacquis : {:?}", state.job_site);
        assert_eq!(state.job_site, Some(new_job));
        assert_eq!(
            state.profession(),
            Profession::Farmer,
            "profession réassignée depuis le composteur"
        );
        assert!(!state.offers.is_empty(), "offres régénérées");
        assert_eq!(world.pois.get(new_job).unwrap().free_tickets, 0);
    }

    /// Panique (`VillagerPanicTrigger` + `SetWalkTargetAwayFrom`) : fuite à
    /// 0.75× la vitesse, cible à l'opposé du monstre.
    #[test]
    fn panique_fuit_le_monstre() {
        let mut world = flat_world();
        let mut rng = 0xCAFE;
        let anchor = Vector3::new(8.5, 65.0, 8.5);
        let mut mob = spawn_villager(Profession::Farmer, Some("plains"), anchor, &mut rng);
        let zombie = anchor + Vector3::new(2.0, 0.0, 0.0);
        {
            let state = mob.villager.as_mut().unwrap();
            state.day_time = 6_000;
            state.hostile = Some(zombie);
        }
        for _ in 0..80 {
            mob.tick(&mut world, None);
            assert_eq!(
                mob.villager.as_ref().unwrap().activity,
                VillagerActivity::Panic
            );
        }
        let p = mob.position;
        assert!(
            horizontal_dist(p, zombie) > horizontal_dist(anchor, zombie),
            "doit s'éloigner du monstre"
        );
        let state = mob.villager.as_ref().unwrap();
        assert!((state.target_speed - PANIC_SPEED_MULTIPLIER).abs() < 1.0e-6);
    }

    /// `WorkAtPoi` : contrôle toutes les 300 ticks (50 %), son de métier et
    /// restock au POI (`shouldRestock`).
    #[test]
    fn travail_au_poi_son_et_restock() {
        data();
        let mut world = flat_world();
        let mut rng = 0xBEEF;
        let mut mob = spawn_villager(
            Profession::Librarian,
            Some("plains"),
            Vector3::new(8.5, 65.0, 8.5),
            &mut rng,
        );
        let job = pos(9, 65, 8);
        world.pois.add_default(job, PoiType::JobSite).unwrap();
        world.pois.reserve(job).unwrap();
        world.set_block_world(
            9,
            65,
            8,
            crate::minecraft_data::id_by_name("lectern").unwrap(),
        );
        {
            let state = mob.villager.as_mut().unwrap();
            state.job_site = Some(job);
            state.day_time = 3_000;
            state.game_time = 1_000;
            state.last_work_check = -1_000;
            let max_uses = state.offers[0].max_uses;
            state.uses[0] = max_uses;
        }
        let mut worked = false;
        for _ in 0..40 {
            mob.tick(&mut world, None);
            if mob
                .villager
                .as_ref()
                .is_some_and(|state| state.number_of_restocks_today > 0)
            {
                worked = true;
                break;
            }
        }
        // Le son de travail peut être émis avant le restock : on vérifie les
        // deux traces.
        let sounds = mob.take_pending_mob_sounds();
        assert!(
            worked
                || sounds
                    .iter()
                    .any(|(s, _)| *s == "entity.villager.work_librarian"),
            "WorkAtPoi doit jouer le son du métier"
        );
        if worked {
            let state = mob.villager.as_ref().unwrap();
            assert_eq!(state.uses[0], 0, "restock remet les usages à zéro");
        }
    }

    /// `Mob.baseTick` : l'ambiance est silencieuse en dormant et devient
    /// `entity.villager.trade` en commerce.
    #[test]
    fn ambiance_villageoise() {
        let mut world = flat_world();
        let mut rng = 123u32;
        let mut mob = spawn_villager(
            Profession::Farmer,
            Some("plains"),
            Vector3::new(8.5, 65.0, 8.5),
            &mut rng,
        );
        {
            let state = mob.villager.as_mut().unwrap();
            state.day_time = 12_000;
            state.night = true;
            state.sleeping = true;
            state.ambient_sound_time = 1_000;
        }
        mob.tick(&mut world, None);
        assert!(
            !mob.take_pending_mob_sounds()
                .iter()
                .any(|(s, _)| s.starts_with("entity.villager.")),
            "aucun son d'ambiance en dormant"
        );
        let player = PlayerPhysics::new(cgmath::Point3::new(
            mob.position.x + 1.0,
            mob.position.y,
            mob.position.z,
        ));
        {
            let state = mob.villager.as_mut().unwrap();
            state.day_time = 6_000;
            state.night = false;
            state.sleeping = false;
            state.trading = true;
            state.ambient_sound_time = 1_000;
        }
        mob.tick(&mut world, Some(&player));
        assert!(
            mob.take_pending_mob_sounds()
                .iter()
                .any(|(s, _)| *s == "entity.villager.trade"),
            "son de commerce"
        );
    }

    /// Le helper de spawn propage profession, biome, ancre et XP initial.
    #[test]
    fn spawn_helper_profession_et_ancre() {
        data();
        let mut rng = 42u32;
        let p = Vector3::new(1.5, 70.0, 2.5);
        let a = spawn_villager(Profession::Librarian, Some("plains"), p, &mut rng);
        let a_state = a.villager.expect("état villageois");
        assert_eq!(a.kind, MobKind::Villager);
        assert_eq!(a_state.profession(), Profession::Librarian);
        assert_eq!(a_state.biome.as_deref(), Some("plains"));
        assert_eq!(a_state.anchor, p);
        assert_eq!(a_state.level(), 1);
        assert!(!a_state.offers().is_empty());

        // Tirage de village : profession du biome, position dans le rayon.
        let mut rng = 7u32;
        let v = spawn_village_villager(
            Vector3::new(0.0, 64.0, 0.0),
            4.0,
            Some("desert"),
            None,
            &mut rng,
        );
        let state = v.villager.as_ref().unwrap();
        assert_eq!(state.profession(), Profession::Mason);
        assert!(horizontal_dist(v.position, Vector3::new(0.0, 64.0, 0.0)) <= 5.0);
    }

    /// `profession_for_biome` est stable et couvre les biomes connus.
    #[test]
    fn professions_par_biome() {
        assert_eq!(profession_for_biome(Some("desert")), Profession::Mason);
        assert_eq!(profession_for_biome(Some("plains")), Profession::Farmer);
        assert_eq!(profession_for_biome(None), Profession::Farmer);
        assert_eq!(profession_for_biome(Some("swamp")), Profession::Fisherman);
    }

    /// `getConversionProgress` : progression déterministe, bornée `1..=15`,
    /// accélérée par les lits/barreaux dans le cube de rayon 4.
    #[test]
    fn progression_conversion_bornee_et_blocs_speciaux() {
        data();
        let mut world = flat_world();
        let anchor = Vector3::new(8.5, 65.0, 8.5);

        // Sans bloc spécial, la progression reste 1 (le scan à 1 % ne trouve
        // rien à ajouter).
        for seed in [1u32, 2, 3, 0xDEAD_BEEF] {
            let mut state = ZombieVillagerConversion::default();
            let mut rng = seed;
            let p = state.conversion_progress(&world, anchor, &mut rng);
            assert_eq!(p, CONVERSION_PROGRESS_MIN, "seed={seed}");
        }

        // Déterministe : même graine + même monde → même résultat.
        let bed = crate::minecraft_data::id_by_name("red_bed").expect("lit");
        for x in 5..=12 {
            for z in 5..=12 {
                world.set_block_world(x, 65, z, bed);
            }
        }
        let mut first = 0u32;
        let mut second = 0u32;
        let a = ZombieVillagerConversion::default().conversion_progress(&world, anchor, &mut first);
        let b =
            ZombieVillagerConversion::default().conversion_progress(&world, anchor, &mut second);
        assert_eq!(a, b, "même graine → même progression");
        assert!((CONVERSION_PROGRESS_MIN..=15).contains(&a));

        // Un tirage parmi 20 000 graines finit par déclencher le scan et à
        // dépasser 1 avec 64 lits présents.
        let mut found = false;
        for seed in 0..20_000u32 {
            let mut rng = seed;
            let p =
                ZombieVillagerConversion::default().conversion_progress(&world, anchor, &mut rng);
            assert!(
                (CONVERSION_PROGRESS_MIN..=15).contains(&p),
                "seed={seed} p={p}"
            );
            if p > CONVERSION_PROGRESS_MIN {
                found = true;
                break;
            }
        }
        assert!(found, "les lits doivent accélérer la guérison");
    }

    /// `startConverting` + `finishConversion` : timer, effets, transfert de
    /// `VillagerData`/XP, potin `ZOMBIE_VILLAGER_CURED`, déterminisme.
    #[test]
    fn conversion_fin_transfere_profession_et_reputation() {
        data();
        let player = [1, 2, 3, 4];
        let mut world = flat_world();
        let anchor = Vector3::new(8.5, 65.0, 8.5);

        let build = |seed: u32| {
            let mut rng = seed;
            let mut mob = Mob::new(MobKind::ZombieVillager, anchor, &mut rng);
            let conversion = mob.zombie_conversion.as_mut().expect("conversion");
            conversion.profession = Profession::Librarian;
            conversion.villager_type = "taiga".to_string();
            conversion.level = 3;
            conversion.villager_xp = 77;
            mob.add_effect(crate::entity::effect::ActiveEffect {
                id: "minecraft:weakness".to_string(),
                amplifier: 0,
                duration: 1800,
                ambient: false,
                show_particles: true,
                show_icon: true,
            });
            mob
        };

        let mut a = build(0x1234_5678);
        assert!(!a.is_converting());
        assert!(a.has_effect("minecraft:weakness"));
        assert!(a.start_converting(Some(player), 10, 2));
        assert!(a.is_converting());
        assert!(!a.has_effect("minecraft:weakness"), "faiblesse retirée");
        assert!(a.has_effect("minecraft:strength"), "force appliquée");
        let conversion = a.zombie_conversion.as_ref().unwrap();
        assert_eq!(conversion.conversion_time, 10);
        assert_eq!(conversion.conversion_starter, Some(player));

        for _ in 0..20 {
            a.tick(&mut world, None);
            if a.kind == MobKind::Villager {
                break;
            }
        }
        assert_eq!(a.kind, MobKind::Villager, "conversion terminée");
        assert!(a.take_pending_villager_converted());
        let state = a.villager.as_ref().expect("villageois");
        assert_eq!(state.profession(), Profession::Librarian);
        assert_eq!(state.villager_type, "taiga");
        assert_eq!(state.level(), 3);
        assert_eq!(state.xp(), 77);
        assert_eq!(state.get_player_reputation(player), 20 * 5 + 25);
        assert!(a.has_effect("minecraft:nausea"), "nausée de fin");
        assert!(!a.has_effect("minecraft:strength"));
        assert!(a.zombie_conversion.is_none());

        // Même graine initiale → même villageois (offres/potins identiques).
        let mut b = build(0x1234_5678);
        b.start_converting(Some(player), 10, 2);
        for _ in 0..20 {
            b.tick(&mut world, None);
            if b.kind == MobKind::Villager {
                break;
            }
        }
        let state_b = b.villager.as_ref().unwrap();
        assert_eq!(state.offers(), state_b.offers());
        assert_eq!(state.gossips, state_b.gossips);
    }

    /// Recette `Offers.Recipes[i]` minimale pour les tests NBT.
    fn java_recipe(uses: i32, special: i32, demand: i32) -> Tag {
        let stack = |name: &str, count: i8, tag: Tag| {
            Tag::Compound(vec![
                ("id".to_string(), Tag::String(format!("minecraft:{name}"))),
                ("Count".to_string(), Tag::Byte(count)),
                ("tag".to_string(), tag),
            ])
        };
        Tag::Compound(vec![
            (
                "buy".to_string(),
                stack(
                    "emerald",
                    3,
                    Tag::Compound(vec![(
                        "CustomBuy".to_string(),
                        Tag::String("gardé".to_string()),
                    )]),
                ),
            ),
            (
                "sell".to_string(),
                stack(
                    "enchanted_book",
                    1,
                    Tag::Compound(vec![
                        ("Damage".to_string(), Tag::Int(4)),
                        (
                            "Enchantments".to_string(),
                            Tag::List {
                                elem_type: 10,
                                items: vec![Tag::Compound(vec![
                                    (
                                        "id".to_string(),
                                        Tag::String("minecraft:mending".to_string()),
                                    ),
                                    ("lvl".to_string(), Tag::Short(1)),
                                ])],
                            },
                        ),
                    ]),
                ),
            ),
            ("buyB".to_string(), stack("book", 1, Tag::Compound(vec![]))),
            ("uses".to_string(), Tag::Int(uses)),
            ("maxUses".to_string(), Tag::Int(12)),
            ("rewardExp".to_string(), Tag::Byte(0)),
            ("xp".to_string(), Tag::Int(5)),
            ("priceMultiplier".to_string(), Tag::Float(0.05)),
            ("specialPrice".to_string(), Tag::Int(special)),
            ("demand".to_string(), Tag::Int(demand)),
            (
                "FutureField".to_string(),
                Tag::String("inconnu".to_string()),
            ),
        ])
    }

    fn java_offers(recipes: Vec<Tag>) -> Tag {
        Tag::Compound(vec![(
            "Recipes".to_string(),
            Tag::List {
                elem_type: 10,
                items: recipes,
            },
        )])
    }

    /// `state_from_java` relit les offres réelles (`Offers.Recipes`) au lieu de
    /// les régénérer, avec `uses`, `demand` et `specialPrice`.
    #[test]
    fn state_from_java_relit_les_offres_reelles() {
        data();
        let raw = Tag::Compound(vec![
            (
                "VillagerData".to_string(),
                Tag::Compound(vec![
                    (
                        "type".to_string(),
                        Tag::String("minecraft:plains".to_string()),
                    ),
                    (
                        "profession".to_string(),
                        Tag::String("minecraft:librarian".to_string()),
                    ),
                    ("level".to_string(), Tag::Int(2)),
                ]),
            ),
            ("Xp".to_string(), Tag::Int(10)),
            (
                "Offers".to_string(),
                java_offers(vec![java_recipe(2, -3, 7)]),
            ),
        ]);
        let mut rng = 9u32;
        let state = state_from_java(&raw, Vector3::new(0.0, 64.0, 0.0), &mut rng);
        assert_eq!(state.offers.len(), 1, "aucune régénération");
        assert_eq!(state.uses, vec![2]);
        assert!(matches!(state.offer_raw.as_slice(), [Some(_)]));
        let offer = state.offers[0];
        assert_eq!(offer.buy, stack_of("emerald", 3));
        let mut expected_sell = stack_of("enchanted_book", 1);
        expected_sell.damage = 4;
        assert_eq!(offer.sell, expected_sell);
        assert_eq!(offer.buy2, Some(stack_of("book", 1)));
        assert_eq!(offer.max_uses, 12);
        assert_eq!(offer.xp, 5);
        assert!(!offer.reward_exp);
        assert!((offer.price_multiplier - 0.05).abs() < 1.0e-9);
        assert_eq!(offer.special_price, -3);
        assert_eq!(offer.demand, 7);
        assert_eq!(offer.buy.damage, 0, "Damage est dans le tag de sell");
        // La durabilité du tag de `sell` remonte dans la pile moteur.
        assert_eq!(offer.sell.damage, 4);
    }

    /// Une montée de niveau ajoute les offres du nouveau niveau **sans**
    /// remplacer les offres Java importées.
    #[test]
    fn montee_de_niveau_apres_import_ajoute_sans_remplacer() {
        data();
        let raw = Tag::Compound(vec![
            (
                "VillagerData".to_string(),
                Tag::Compound(vec![
                    (
                        "profession".to_string(),
                        Tag::String("minecraft:farmer".to_string()),
                    ),
                    ("level".to_string(), Tag::Int(1)),
                ]),
            ),
            ("Xp".to_string(), Tag::Int(10)),
            (
                "Offers".to_string(),
                java_offers(vec![java_recipe(1, 0, 0), java_recipe(0, -1, 2)]),
            ),
        ]);
        let mut rng = 3u32;
        let mut state = state_from_java(&raw, Vector3::new(0.0, 64.0, 0.0), &mut rng);
        let imported = state.offers.clone();
        let imported_raw = state.offer_raw.clone();
        assert_eq!(imported.len(), 2);
        assert!(state.level_up());
        assert_eq!(state.level(), 2);
        assert_eq!(&state.offers[..imported.len()], imported.as_slice());
        assert_eq!(&state.offer_raw[..imported.len()], imported_raw.as_slice());
        let added = trades_added_at_level(Profession::Farmer, 2, state.seed, "plains");
        assert_eq!(&state.offers[imported.len()..], added.as_slice());
        assert_eq!(state.uses.len(), state.offers.len());
        assert_eq!(state.offer_raw.len(), state.offers.len());
        assert_eq!(state.uses[0], 1, "uses importés conservés");
    }

    /// Même NBT importé ⇒ même état (déterminisme) ; `Offers` exporté est
    /// stable et conserve les champs inconnus.
    #[test]
    fn offres_import_export_deterministes_sans_perte() {
        data();
        let offers = java_offers(vec![java_recipe(2, -3, 7)]);
        let raw = Tag::Compound(vec![
            (
                "VillagerData".to_string(),
                Tag::Compound(vec![
                    (
                        "profession".to_string(),
                        Tag::String("minecraft:librarian".to_string()),
                    ),
                    ("level".to_string(), Tag::Int(1)),
                ]),
            ),
            ("Offers".to_string(), offers.clone()),
        ]);
        let mut rng_a = 11u32;
        let a = state_from_java(&raw, Vector3::new(0.0, 64.0, 0.0), &mut rng_a);
        let mut rng_b = 11u32;
        let b = state_from_java(&raw, Vector3::new(0.0, 64.0, 0.0), &mut rng_b);
        assert_eq!(a.offers, b.offers);
        assert_eq!(a.uses, b.uses);
        let out_a = merchant_offers_to_nbt(&a.offers, &a.uses, &a.offer_raw);
        let out_b = merchant_offers_to_nbt(&b.offers, &b.uses, &b.offer_raw);
        assert_eq!(out_a, out_b, "même entrée ⇒ même sortie");
        // Aucun champ inconnu perdu (recette et tag d'item).
        let recipe = out_a.get("Recipes").and_then(Tag::as_list).unwrap()[0].clone();
        assert_eq!(
            recipe.get("FutureField").and_then(Tag::as_str),
            Some("inconnu")
        );
        assert_eq!(
            recipe
                .get("buy")
                .and_then(|t| t.get("tag"))
                .and_then(|t| t.get("CustomBuy"))
                .and_then(Tag::as_str),
            Some("gardé")
        );
        assert_eq!(
            recipe
                .get("sell")
                .and_then(|t| t.get("tag"))
                .and_then(|t| t.get("Enchantments"))
                .and_then(Tag::as_list)
                .map(|list| list.len()),
            Some(1)
        );
        // `uses`/`specialPrice`/`demand` réécrits depuis l'état moteur.
        assert_eq!(recipe.get("uses").and_then(Tag::as_i32), Some(2));
        assert_eq!(recipe.get("specialPrice").and_then(Tag::as_i32), Some(-3));
        assert_eq!(recipe.get("demand").and_then(Tag::as_i32), Some(7));
        // Relecture : même offres et mêmes uses.
        let reparsed = parse_merchant_offers(&out_a);
        assert_eq!(reparsed.len(), a.offers.len());
        assert_eq!(reparsed[0].offer, a.offers[0]);
        assert_eq!(reparsed[0].uses, a.uses[0]);
    }

    // ─────────────────── Tests des comportements portés ────────────────────

    fn named_state(name: &str) -> u16 {
        let id = crate::minecraft_data::id_by_name(name).expect("bloc Vanilla");
        crate::world::block::default_state(id)
    }

    fn named_state_with(name: &str, props: &[(&str, &str)]) -> u16 {
        let id = crate::minecraft_data::id_by_name(name).expect("bloc Vanilla");
        crate::world::block::state_with(id, props).expect("état Vanilla")
    }

    fn job_site(world: &mut World, p: Pos, block: &str) {
        let id = crate::minecraft_data::id_by_name(block).expect("bloc établi");
        world.set_block_world(p.x, p.y, p.z, id);
        world.pois.add_default(p, PoiType::JobSite).unwrap();
        world.pois.reserve(p).unwrap();
    }

    /// `WorkAtComposter.makeBread` : 3 blé → 1 pain (max 3), plafond pain ≤ 36.
    #[test]
    fn work_at_composter_pain_et_compostage() {
        data();
        // 7 blé → 2 pains (6 blé consommés), reste 1 blé.
        let mut v = VillagerState::new(Profession::Farmer, 1);
        v.inventory[0] = stack_of("wheat", 7);
        v.make_bread();
        assert_eq!(v.count_item("wheat"), 1);
        assert_eq!(v.count_item("bread"), 2);

        // Exactement 36 pains : la condition Java `<= 36` autorise encore.
        let mut v = VillagerState::new(Profession::Farmer, 2);
        v.inventory[0] = stack_of("bread", 36);
        v.inventory[1] = stack_of("wheat", 3);
        v.make_bread();
        assert_eq!(v.count_item("bread"), 37);
        assert_eq!(v.count_item("wheat"), 0);

        // 37 pains : aucun pain fabriqué.
        let mut v = VillagerState::new(Profession::Farmer, 3);
        v.inventory[0] = stack_of("bread", 37);
        v.inventory[1] = stack_of("wheat", 9);
        v.make_bread();
        assert_eq!(v.count_item("bread"), 37);
        assert_eq!(v.count_item("wheat"), 9);

        // Compostage : 12 graines de blé dans un seul slot → formule
        // `min(min(k1 - 10, i), j1)` = 2 graines seulement.
        let mut world = flat_world();
        let job = pos(9, 65, 8);
        let initial = named_state_with("composter", &[("level", "0")]);
        world.set_state_world(job.x, job.y, job.z, initial);
        let mut v = VillagerState::new(Profession::Farmer, 4);
        v.job_site = Some(job);
        v.inventory[0] = stack_of("wheat_seeds", 12);
        v.inventory[7] = stack_of("beetroot_seeds", 5);
        let mut rng = 0x1234u32;
        v.compost_items(&mut world, &mut rng, job, initial);
        assert_eq!(v.count_item("wheat_seeds"), 10, "2 graines insérées");
        assert_eq!(v.count_item("beetroot_seeds"), 5, "sous le seuil de 10");
        let level = crate::world::block::composter::level(
            world.get_state_world(job.x, job.y, job.z),
        )
        .unwrap();
        assert!((1..=2).contains(&level), "niveau après 2 insertions : {level}");
        let fills = world.take_composter_fills();
        assert_eq!(fills.len(), 1, "un seul levelEvent(1500)");
        assert_eq!(fills[0].0, (job.x, job.y, job.z));
        assert!(fills[0].1, "succès : niveau changé");

        // Niveau 8 : `extractProduce` vide le composteur (bone meal au sol,
        // son `block.composter.empty`), puis événement 1500 échec sans graines.
        let mut v = VillagerState::new(Profession::Farmer, 5);
        v.job_site = Some(job);
        world.set_state_world(
            job.x,
            job.y,
            job.z,
            named_state_with("composter", &[("level", "8")]),
        );
        let ready = world.get_state_world(job.x, job.y, job.z);
        v.compost_items(&mut world, &mut rng, job, ready);
        assert_eq!(
            crate::world::block::composter::level(world.get_state_world(job.x, job.y, job.z)),
            Some(0)
        );
        assert!(v
            .pending_drops
            .iter()
            .any(|s| stack_is_named(*s, "bone_meal")));
        assert!(v.pending_sounds.contains(&"block.composter.empty"));
        let fills = world.take_composter_fills();
        assert_eq!(fills.len(), 1);
        assert!(!fills[0].1, "extractProduce n'est pas un remplissage");
    }

    /// Intégration `run_brain` : `WorkAtPoi.start` → `useWorkstation` du
    /// fermier sur un composteur (pain fabriqué, son de métier).
    #[test]
    fn work_at_composter_via_brain() {
        data();
        let mut world = flat_world();
        let mut rng = 0x4242u32;
        let mut mob = spawn_villager(
            Profession::Farmer,
            Some("plains"),
            Vector3::new(8.5, 65.0, 8.5),
            &mut rng,
        );
        let job = pos(9, 65, 8);
        job_site(&mut world, job, "composter");
        {
            let state = mob.villager.as_mut().unwrap();
            state.job_site = Some(job);
            state.day_time = 3_000;
            state.game_time = 1_001;
            state.last_work_check = -1_000;
            state.inventory[0] = stack_of("wheat", 3);
        }
        let mut crafted = false;
        for _ in 0..120 {
            mob.tick(&mut world, None);
            if mob
                .villager
                .as_ref()
                .is_some_and(|s| s.count_item("bread") > 0)
            {
                crafted = true;
                break;
            }
        }
        assert!(crafted, "le fermier doit fabriquer du pain au composteur");
        let state = mob.villager.as_ref().unwrap();
        assert_eq!(state.count_item("wheat"), 0);
        assert_eq!(state.count_item("bread"), 1);
        assert_eq!(state.activity, VillagerActivity::GoToWork);
        let sounds = mob.take_pending_mob_sounds();
        assert!(
            sounds.iter().any(|(s, _)| *s == "entity.villager.work_farmer"),
            "son de travail fermier"
        );
    }

    /// `HarvestFarmland` : récolte une culture mûre (butin au sol), puis
    /// replante la graine du slot d'inventaire et joue `item.crop.plant`.
    #[test]
    fn harvest_farmland_recolte_et_replante() {
        data();
        let mut world = flat_world();
        let mut rng = 0x5151u32;
        let mut mob = spawn_villager(
            Profession::Farmer,
            Some("plains"),
            Vector3::new(8.5, 65.0, 8.5),
            &mut rng,
        );
        let crop_pos = pos(8, 65, 8);
        world.set_block_world(8, 64, 8, crate::minecraft_data::id_by_name("farmland").unwrap());
        world.set_state_world(
            crop_pos.x,
            crop_pos.y,
            crop_pos.z,
            named_state_with("wheat", &[("age", "7")]),
        );
        let job = pos(12, 65, 8);
        job_site(&mut world, job, "composter");
        let secondary =
            scan_secondary_pois(&world, Vector3::new(8.5, 65.0, 8.5), Profession::Farmer);
        assert!(secondary.contains(&pos(8, 64, 8)));
        {
            let state = mob.villager.as_mut().unwrap();
            state.job_site = Some(job);
            state.secondary_job_site = secondary;
            state.day_time = 3_000;
            state.game_time = 1_001;
            state.inventory[0] = stack_of("wheat_seeds", 1);
        }
        let mut planted = false;
        let mut drops = Vec::new();
        let mut sounds = Vec::new();
        for _ in 0..10 {
            mob.tick(&mut world, None);
            drops.extend(mob.take_pending_barter_drops());
            sounds.extend(mob.take_pending_mob_sounds());
            let state = world.get_state_world(8, 65, 8);
            let name = crate::minecraft_data::block_name(
                crate::world::block::block_of_state(state),
            );
            if name == "wheat"
                && crate::world::block::property(state, "age") == Some("0")
            {
                planted = true;
                break;
            }
        }
        assert!(planted, "la graine doit être replantée (blé âge 0)");
        let state = mob.villager.as_ref().unwrap();
        assert_eq!(state.count_item("wheat_seeds"), 0, "graine consommée");
        assert!(state.harvest.active, "comportement toujours actif (durée 200)");
        assert!(
            !drops.is_empty(),
            "la récolte doit produire du butin (blé/graines)"
        );
        assert!(
            drops
                .iter()
                .all(|s| stacks_name_is(*s, "wheat") || stacks_name_is(*s, "wheat_seeds")),
            "butin de blé uniquement : {drops:?}"
        );
        assert!(
            sounds.iter().any(|(s, _)| *s == "item.crop.plant"),
            "son de plantation item.crop.plant"
        );
    }

    fn stacks_name_is(stack: ItemStack, name: &str) -> bool {
        stack_is_named(stack, name)
    }

    /// `UseBonemeal` : cible une culture non mûre à ≤ 1 bloc, consomme une
    /// poudre d'os, joue `item.bone_meal.use`, la main porte la poudre d'os.
    #[test]
    fn use_bonemeal_pousse_et_consomme() {
        data();
        let mut world = flat_world();
        let mut rng = 0x7171u32;
        let mut mob = spawn_villager(
            Profession::Farmer,
            Some("plains"),
            Vector3::new(8.5, 65.0, 8.5),
            &mut rng,
        );
        world.set_block_world(8, 64, 8, crate::minecraft_data::id_by_name("farmland").unwrap());
        world.set_state_world(8, 65, 8, named_state("wheat"));
        let job = pos(12, 65, 8);
        job_site(&mut world, job, "composter");
        {
            let state = mob.villager.as_mut().unwrap();
            state.job_site = Some(job);
            state.day_time = 3_000;
            state.game_time = 1_001;
            state.inventory[0] = stack_of("bone_meal", 2);
        }
        mob.age_ticks = 9;
        // Premier tick : `tickCount % 10 == 0` (âge 10) démarre le comportement.
        mob.tick(&mut world, None);
        assert!(mob.villager.as_ref().unwrap().bonemeal.active);
        assert!(stack_is_named(mob.equipment.main_hand.stack, "bone_meal"));
        // Second tick : la poudre d'os fait pousser la culture.
        mob.tick(&mut world, None);
        let state = mob.villager.as_ref().unwrap();
        let crop = world.get_state_world(8, 65, 8);
        let age = crate::world::block::property(crop, "age")
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap();
        assert!((2..=5).contains(&age), "âge après poudre d'os : {age}");
        assert_eq!(state.count_item("bone_meal"), 1);
        let sounds = mob.take_pending_mob_sounds();
        assert!(
            sounds.iter().any(|(s, _)| *s == "item.bone_meal.use"),
            "son item.bone_meal.use"
        );
        assert!(stack_is_named(mob.equipment.main_hand.stack, "bone_meal"));
        // Une culture mûre n'est pas une cible valide de poudre d'os.
        world.set_state_world(
            8,
            65,
            8,
            named_state_with("wheat", &[("age", "7")]),
        );
        let mut rng2 = 7u32;
        assert!(!grow_crop_bonemeal(&mut world, pos(8, 65, 8), &mut rng2));
    }

    /// `ShowTradesToPlayer` : affiche en main le résultat des offres dont le
    /// coût correspond à l'item du joueur, cycle toutes les 40 ticks, puis
    /// rend la main vide et vide la cible quand le joueur s'éloigne.
    #[test]
    fn show_trades_to_player_affiche_et_cycle() {
        data();
        let mut world = flat_world();
        let mut rng = 0x1234u32;
        let mut mob = spawn_villager(
            Profession::Farmer,
            Some("plains"),
            Vector3::new(8.5, 65.0, 8.5),
            &mut rng,
        );
        let job = pos(12, 65, 8);
        job_site(&mut world, job, "composter");
        {
            let state = mob.villager.as_mut().unwrap();
            state.job_site = Some(job);
            state.day_time = 500; // IDLE
            state.game_time = 1_001;
            state.wander_pause = 10_000;
            state.offers = vec![
                TradeOffer::new(
                    stack_of("wheat", 20),
                    None,
                    stack_of("emerald", 1),
                    16,
                    2,
                    0.05,
                ),
                TradeOffer::new(
                    stack_of("wheat", 20),
                    None,
                    stack_of("bread", 1),
                    16,
                    2,
                    0.05,
                ),
            ];
            state.uses = vec![0, 0];
            state.offer_raw = vec![None, None];
            state.player_main_hand = stack_of("wheat", 1);
        }
        let player = PlayerPhysics::new(cgmath::Point3::new(9.5, 65.0, 8.5));
        mob.tick(&mut world, Some(&player));
        {
            let state = mob.villager.as_ref().unwrap();
            assert!(state.show_trades.active);
            assert_eq!(state.show_trades.display_items.len(), 2);
            assert_eq!(state.show_trades.display_index, 0);
            assert_eq!(state.show_trades.look_time, SHOW_TRADES_MAX_LOOK_TIME - 1);
        }
        assert_eq!(mob.equipment.main_hand.stack, stack_of("emerald", 1));
        assert_eq!(mob.equipment.main_hand.drop_chance, 0.0);
        // Cycle : 39 ticks plus le tick courant → 40 → index 1 (bread).
        for _ in 0..40 {
            mob.tick(&mut world, Some(&player));
        }
        let state = mob.villager.as_ref().unwrap();
        assert_eq!(state.show_trades.display_index, 1);
        assert_eq!(mob.equipment.main_hand.stack, stack_of("bread", 1));

        // Item tenu sans correspondance : main vidée, lookTime borné à 40.
        {
            let state = mob.villager.as_mut().unwrap();
            state.player_main_hand = stack_of("dirt", 1);
        }
        mob.tick(&mut world, Some(&player));
        let state = mob.villager.as_ref().unwrap();
        assert!(state.show_trades.display_items.is_empty());
        assert!(mob.equipment.main_hand.stack.is_empty());
        assert_eq!(mob.equipment.main_hand.drop_chance, DEFAULT_HAND_DROP_CHANCE);

        // Joueur éloigné (> sqrt(17)) : stop, main vide, cible effacée.
        let far = PlayerPhysics::new(cgmath::Point3::new(30.5, 65.0, 8.5));
        mob.tick(&mut world, Some(&far));
        let state = mob.villager.as_ref().unwrap();
        assert!(!state.show_trades.active);
        assert!(!state.show_trades.interaction_target);
        assert!(mob.equipment.main_hand.stack.is_empty());
    }

    /// `GiveGiftToHero` : attend `timeUntilNextGift`, jette la table de
    /// butin `gameplay/hero_of_the_village/farmer_gift` après 20 ticks puis
    /// arme un cooldown 600..=6600 ; aucun cadeau sans l'effet Héros.
    #[test]
    fn give_gift_to_hero_cadeau_et_cooldown() {
        data();
        let mut world = flat_world();
        let mut rng = 0x8888u32;
        let mut mob = spawn_villager(
            Profession::Farmer,
            Some("plains"),
            Vector3::new(8.5, 65.0, 8.5),
            &mut rng,
        );
        let job = pos(12, 65, 8);
        job_site(&mut world, job, "composter");
        {
            let state = mob.villager.as_mut().unwrap();
            state.job_site = Some(job);
            state.day_time = 500; // IDLE (package avec GiveGiftToHero)
            state.game_time = 1_001;
            state.wander_pause = 10_000;
            state.hero_of_the_village = Some(0);
            state.gift.time_until_next_gift = 0;
        }
        let player = PlayerPhysics::new(cgmath::Point3::new(10.5, 65.0, 8.5));
        mob.tick(&mut world, Some(&player));
        {
            let state = mob.villager.as_ref().unwrap();
            assert!(state.gift.active, "cadeau démarré");
            assert!(!state.gift.gift_given_during_this_run);
        }
        let mut drops = Vec::new();
        for _ in 0..30 {
            mob.tick(&mut world, Some(&player));
            drops.extend(mob.take_pending_barter_drops());
            if mob
                .villager
                .as_ref()
                .is_some_and(|s| s.gift.gift_given_during_this_run)
            {
                break;
            }
        }
        assert!(
            mob.villager
                .as_ref()
                .unwrap()
                .gift
                .gift_given_during_this_run,
            "cadeau jeté après 20 ticks"
        );
        assert!(!drops.is_empty(), "au moins un item de la table farmer_gift");
        assert!(
            drops.iter().all(|s| {
                stacks_name_is(*s, "bread")
                    || stacks_name_is(*s, "pumpkin_pie")
                    || stacks_name_is(*s, "cookie")
            }),
            "butin farmer_gift : {drops:?}"
        );
        // Tick suivant : `canStillUse` faux → stop → cooldown 600..=6600.
        mob.tick(&mut world, Some(&player));
        let state = mob.villager.as_ref().unwrap();
        assert!(!state.gift.active);
        assert!(
            (GIFT_MIN_TIME..=GIFT_MIN_TIME + GIFT_TIME_SPAN as i32)
                .contains(&state.gift.time_until_next_gift),
            "cooldown {}",
            state.gift.time_until_next_gift
        );

        // Sans effet Héros : rien (et le compteur n'est pas décrémenté).
        let mut mob2 = spawn_villager(
            Profession::Farmer,
            Some("plains"),
            Vector3::new(8.5, 65.0, 8.5),
            &mut rng,
        );
        {
            let state = mob2.villager.as_mut().unwrap();
            state.job_site = Some(job);
            state.day_time = 500;
            state.game_time = 1_001;
            state.wander_pause = 10_000;
            state.gift.time_until_next_gift = 5;
        }
        for _ in 0..5 {
            mob2.tick(&mut world, Some(&player));
        }
        let state = mob2.villager.as_ref().unwrap();
        assert!(!state.gift.active);
        assert_eq!(state.gift.time_until_next_gift, 5);
        assert!(mob2.take_pending_barter_drops().is_empty());

        // Tables par défaut : bébé → coquelicot, sans métier → graines de blé.
        let mut rng2 = 3u32;
        let baby = hero_gift_items(&VillagerState::new(Profession::Farmer, 1), true, &mut rng2);
        assert_eq!(baby, vec![stack_of("poppy", 1)]);
        let none = hero_gift_items(&VillagerState::new(Profession::None, 1), false, &mut rng2);
        assert_eq!(none, vec![stack_of("wheat_seeds", 1)]);
        let nitwit = hero_gift_items(&VillagerState::new(Profession::Nitwit, 1), false, &mut rng2);
        assert_eq!(nitwit, vec![stack_of("wheat_seeds", 1)]);
    }

    /// `Villager.updateSpecialPrices` : remise Héros du Village par offre
    /// (`0.3 + 0.0625 × amplifier`, minimum 1), cumulée avec la réputation.
    #[test]
    fn remise_hero_du_village() {
        data();
        let mut v = VillagerState::new(Profession::Librarian, 3);
        v.offers = vec![
            TradeOffer::new(
                stack_of("emerald", 10),
                None,
                stack_of("book", 1),
                12,
                5,
                0.05,
            ),
            TradeOffer::new(
                stack_of("emerald", 4),
                None,
                stack_of("book", 1),
                12,
                5,
                0.05,
            ),
        ];
        v.uses = vec![0; 2];
        v.offer_raw = vec![None; 2];
        v.hero_of_the_village = Some(0); // Héros I
        v.update_special_prices();
        assert_eq!(v.offers[0].special_price, -3, "floor(0.3 × 10) = 3");
        assert_eq!(v.offers[1].special_price, -1, "floor(0.3 × 4) = 1");
        assert_eq!(v.offers[0].cost_a_count(), 7);
        assert_eq!(v.offers[1].cost_a_count(), 3);
        v.reset_special_prices();

        // Héros II : 0.3625 × 10 = 3.625 → 3 ; 0.3625 × 4 = 1.45 → 1.
        v.hero_of_the_village = Some(1);
        v.update_special_prices();
        assert_eq!(v.offers[0].special_price, -3);
        assert_eq!(v.offers[1].special_price, -1);
        v.reset_special_prices();

        // Cumul avec la réputation (25 × 0.05 = 1) et minimum 1 garanti
        // même pour un achat d'1 émeraude.
        let player = [7, 7, 7, 7];
        v.set_player_uuid(player);
        v.gossips.add(player, GossipType::MinorPositive, 25);
        v.hero_of_the_village = Some(0);
        v.update_special_prices();
        assert_eq!(v.offers[0].special_price, -4);
        assert_eq!(v.offers[1].special_price, -2);
        v.reset_special_prices();
        assert_eq!(v.offers[0].special_price, 0);
    }

    /// Commerce : `rewardTradeXp` diffère la montée de niveau de 40 ticks
    /// (`updateMerchantTimer`), Régénération 200 ticks ensuite, potin `TRADE`
    /// au tick suivant, pause pendant le commerce, sons yes/no.
    #[test]
    fn commerce_montee_differee_et_sons() {
        data();
        let mut v = VillagerState::new(Profession::Farmer, 0x77);
        v.offers = vec![TradeOffer::new(
            stack_of("wheat", 20),
            None,
            stack_of("emerald", 1),
            4,
            2,
            0.05,
        )];
        v.uses = vec![0];
        v.offer_raw = vec![None];
        v.data.xp = 9;
        assert_eq!(v.apply_trade(0), Some(2));
        assert_eq!(v.xp(), 11);
        assert_eq!(v.level(), 1, "montée différée de 40 ticks");
        assert_eq!(v.update_merchant_timer, MERCHANT_LEVEL_UP_DELAY);
        assert!(v.increase_profession_level_on_update);
        assert_eq!(v.ambient_sound_time, -AMBIENT_SOUND_INTERVAL);
        assert!(
            v.pending_sounds.contains(&"entity.villager.yes"),
            "son d'échange accepté"
        );
        for _ in 0..MERCHANT_LEVEL_UP_DELAY - 1 {
            v.tick_merchant();
        }
        assert_eq!(v.level(), 1);
        assert!(v.pending_effects.is_empty());
        v.tick_merchant();
        assert_eq!(v.level(), 2);
        assert_eq!(
            v.offers.len(),
            1 + trades_added_at_level(Profession::Farmer, 2, 0x77, "plains").len()
        );
        assert!(!v.increase_profession_level_on_update);
        let regen = v
            .pending_effects
            .iter()
            .find(|e| e.id == "minecraft:regeneration")
            .expect("Régénération appliquée à la montée de niveau");
        assert_eq!(regen.amplifier, 0);
        assert_eq!(regen.duration, MERCHANT_LEVEL_UP_REGEN_TICKS);

        // Pendant le commerce (`isTrading`), la minuterie est en pause.
        let mut v = VillagerState::new(Profession::Farmer, 0x78);
        v.offers[0].xp = 20;
        v.data.xp = 0;
        assert!(v.apply_trade(0).is_some());
        assert!(v.should_increase_level());
        v.trading = true;
        for _ in 0..50 {
            v.tick_merchant();
        }
        assert_eq!(v.level(), 1);
        assert_eq!(v.update_merchant_timer, MERCHANT_LEVEL_UP_DELAY);
        v.trading = false;
        for _ in 0..MERCHANT_LEVEL_UP_DELAY {
            v.tick_merchant();
        }
        assert_eq!(v.level(), 2);

        // `notifyTradeUpdated` : YES puis NO espacés par la fenêtre d'ambiance.
        let mut v = VillagerState::new(Profession::Farmer, 0x79);
        v.ambient_sound_time = 0;
        v.notify_trade_updated(true);
        assert_eq!(v.pending_sounds, vec!["entity.villager.yes"]);
        assert_eq!(v.ambient_sound_time, -AMBIENT_SOUND_INTERVAL);
        v.notify_trade_updated(false);
        assert_eq!(v.pending_sounds.len(), 1, "throttle ambiance - 20 ticks");
        v.ambient_sound_time = 0;
        v.notify_trade_updated(false);
        assert_eq!(v.pending_sounds.last(), Some(&"entity.villager.no"));
    }

    /// `AbstractVillager.inventory` (`SimpleContainer(8)`) : dépôt, retrait
    /// depuis la fin, `pickUpItem` filtré, points de nourriture, et lecture
    /// NBT `Inventory` (`InventoryCarrier.readInventoryFromTag`).
    #[test]
    fn inventaire_villageois_et_nbt() {
        data();
        let mut v = VillagerState::new(Profession::Farmer, 1);
        assert_eq!(v.inventory.len(), VILLAGER_INVENTORY_SIZE);
        let rem = v.add_item(stack_of("wheat_seeds", 10));
        assert!(rem.is_empty());
        let rem = v.add_item(stack_of("wheat_seeds", 60));
        assert!(rem.is_empty());
        assert_eq!(v.inventory[0], stack_of("wheat_seeds", 64));
        assert_eq!(v.inventory[1], stack_of("wheat_seeds", 6));
        assert_eq!(v.count_item("wheat_seeds"), 70);
        // `SimpleContainer.removeItemType` parcourt de la fin vers le début.
        assert_eq!(v.remove_item_type("wheat_seeds", 5), 5);
        assert_eq!(v.inventory[1], stack_of("wheat_seeds", 1));
        assert_eq!(v.count_item("wheat_seeds"), 65);

        // `wantsToPickUp` : `WANTED_ITEMS` + `requestedItems` du métier.
        let dirt = stack_of("dirt", 1);
        assert_eq!(v.pick_up_item(dirt), dirt, "terre refusée");
        let bread = stack_of("bread", 5);
        assert!(v.pick_up_item(bread).is_empty(), "pain accepté");
        let mut armorer = VillagerState::new(Profession::Armorer, 2);
        assert!(!armorer.wants_to_pick_up(stack_of("bone_meal", 1)));
        assert!(v.wants_to_pick_up(stack_of("bone_meal", 1)));
        assert!(v.wants_to_pick_up(stack_of("wheat", 1)));

        // Points de nourriture : pain 4, seuils 12 / 24.
        let mut food = VillagerState::new(Profession::Farmer, 3);
        food.inventory[0] = stack_of("bread", 5); // 20 points
        assert_eq!(food.count_food_points_in_inventory(), 20);
        assert!(!food.has_excess_food());
        assert!(!food.wants_more_food());
        food.inventory[1] = stack_of("bread", 1); // 24
        assert!(food.has_excess_food());
        let mut hungry = VillagerState::new(Profession::Farmer, 4);
        hungry.inventory[0] = stack_of("carrot", 11);
        assert!(hungry.wants_more_food());
        assert!(!hungry.has_excess_food());

        // Graines plantables (`ItemTags.VILLAGER_PLANTABLE_SEEDS`).
        let mut seeds = VillagerState::new(Profession::Farmer, 5);
        assert!(!seeds.has_farm_seeds());
        seeds.inventory[0] = stack_of("torchflower_seeds", 1);
        assert!(seeds.has_farm_seeds());
        seeds.inventory[0] = stack_of("dirt", 1);
        assert!(!seeds.has_farm_seeds());

        // `state_from_java` relit `Inventory` et `AssignProfessionWhenSpawned`.
        let raw = Tag::Compound(vec![
            (
                "Inventory".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![
                        Tag::Compound(vec![
                            ("Slot".to_string(), Tag::Byte(0)),
                            ("id".to_string(), Tag::String("minecraft:bread".to_string())),
                            ("Count".to_string(), Tag::Byte(5)),
                        ]),
                        Tag::Compound(vec![
                            ("Slot".to_string(), Tag::Byte(1)),
                            (
                                "id".to_string(),
                                Tag::String("minecraft:wheat_seeds".to_string()),
                            ),
                            ("Count".to_string(), Tag::Byte(12)),
                        ]),
                    ],
                },
            ),
            (
                "AssignProfessionWhenSpawned".to_string(),
                Tag::Byte(1),
            ),
        ]);
        let mut rng = 1u32;
        let parsed = state_from_java(&raw, Vector3::new(0.0, 64.0, 0.0), &mut rng);
        assert_eq!(parsed.profession(), Profession::None, "défaut Vanilla none");
        assert!(parsed.assign_profession_when_spawned);
        assert_eq!(parsed.count_item("bread"), 5);
        assert_eq!(parsed.count_item("wheat_seeds"), 12);
    }

    /// `Profession::None`, `AssignProfessionFromJobSite`, `ResetProfession`,
    /// `YieldJobSite` et `PoiTypes` → métier.
    #[test]
    fn profession_none_assign_reset_yield() {
        data();
        assert_eq!(profession_for_job_site("composter"), Some(Profession::Farmer));
        assert_eq!(profession_for_job_site("lectern"), Some(Profession::Librarian));
        assert_eq!(profession_for_job_site("blast_furnace"), Some(Profession::Armorer));
        assert_eq!(profession_for_job_site("stonecutter"), Some(Profession::Mason));
        assert_eq!(profession_for_job_site("bell"), None);
        assert_eq!(
            profession_for_job_site("water_cauldron"),
            Some(Profession::Leatherworker)
        );

        // Un villageois `None` acquiert un `POTENTIAL_JOB_SITE`, pas `JOB_SITE`.
        let mut world = flat_world();
        let home = pos(2, 65, 2);
        let job = pos(6, 65, 6);
        let bell = pos(0, 65, 0);
        world.pois.add_default(home, PoiType::Home).unwrap();
        world.pois.add_default(job, PoiType::JobSite).unwrap();
        world.pois.add_default(bell, PoiType::Meeting).unwrap();
        let mut v = VillagerState::new(Profession::None, 7);
        assert!(v.offers.is_empty());
        assert_eq!(acquire_pois(&mut v, pos(3, 65, 3), &mut world.pois), 3);
        assert_eq!(v.home, Some(home));
        assert_eq!(v.potential_job_site, Some(job));
        assert_eq!(v.job_site, None);
        assert_eq!(v.meeting, Some(bell));
        world.set_block_world(job.x, job.y, job.z, crate::minecraft_data::id_by_name("composter").unwrap());
        // Trop loin (> 2.0) : pas encore promu.
        assert!(!assign_profession_from_job_site(&mut v, &world, Vector3::new(0.5, 65.0, 0.5)));
        assert_eq!(v.profession(), Profession::None);
        // À portée : potentiel → JOB_SITE, métier déduit du composteur.
        assert!(assign_profession_from_job_site(&mut v, &world, pos_vec(job)));
        assert_eq!(v.job_site, Some(job));
        assert_eq!(v.potential_job_site, None);
        assert_eq!(v.profession(), Profession::Farmer);
        assert!(!v.offers.is_empty(), "offres régénérées par setVillagerData");

        // `assignProfessionWhenSpawned` : promotion immédiate même à distance.
        let mut far = VillagerState::new(Profession::None, 8);
        let lectern = pos(10, 65, 10);
        world.set_block_world(
            lectern.x,
            lectern.y,
            lectern.z,
            crate::minecraft_data::id_by_name("lectern").unwrap(),
        );
        far.potential_job_site = Some(lectern);
        far.assign_profession_when_spawned = true;
        assert!(assign_profession_from_job_site(
            &mut far,
            &world,
            Vector3::new(0.5, 65.0, 0.5)
        ));
        assert_eq!(far.profession(), Profession::Librarian);
        assert_eq!(far.job_site, Some(lectern));

        // `ResetProfession` : sans `JOB_SITE`, XP 0, niveau 1 → `None`.
        let mut r = VillagerState::new(Profession::Farmer, 9);
        assert!(reset_profession_if_needed(&mut r));
        assert_eq!(r.profession(), Profession::None);
        assert!(r.offers.is_empty());
        let mut xp_farmer = VillagerState::new(Profession::Farmer, 10);
        xp_farmer.data.xp = 1;
        assert!(!reset_profession_if_needed(&mut xp_farmer));
        assert_eq!(xp_farmer.profession(), Profession::Farmer);
        let mut with_job = VillagerState::new(Profession::Farmer, 11);
        with_job.job_site = Some(job);
        assert!(!reset_profession_if_needed(&mut with_job));

        // `YieldJobSite` : le villageois `None` cède son potentiel à un
        // villageois du bon métier sans potentiel.
        let mut yielder = VillagerState::new(Profession::None, 12);
        yielder.potential_job_site = Some(job);
        let mut taker = VillagerState::new(Profession::Farmer, 13);
        assert!(yield_potential_job_site_to(
            &mut yielder,
            &mut taker,
            &world
        ));
        assert_eq!(yielder.potential_job_site, None);
        assert_eq!(taker.potential_job_site, Some(job));
        assert_eq!(taker.move_goal, VillagerMoveGoal::PotentialJobSite);
        assert_eq!(taker.target, Some(pos_vec(job)));
        // Mauvais métier : rien n'est cédé.
        let mut yielder = VillagerState::new(Profession::None, 14);
        yielder.potential_job_site = Some(job);
        let mut librarian = VillagerState::new(Profession::Librarian, 15);
        assert!(yield_potential_job_site_to(
            &mut yielder,
            &mut librarian,
            &world
        ));
        assert_eq!(yielder.potential_job_site, Some(job));
        assert_eq!(librarian.potential_job_site, None);

        // `release_pois` libère aussi le `POTENTIAL_JOB_SITE`.
        let mut releaser = VillagerState::new(Profession::None, 16);
        let pjob = pos(20, 65, 20);
        world.pois.add_default(pjob, PoiType::JobSite).unwrap();
        world.pois.reserve(pjob).unwrap();
        releaser.potential_job_site = Some(pjob);
        assert_eq!(release_pois(&mut releaser, &mut world.pois), 1);
        assert_eq!(world.pois.get(pjob).unwrap().free_tickets, 1);
    }

    /// `TradeWithVillager` : partage de potins, moitié de nourriture en excès
    /// (fermier ou autre affamé), moitié du blé (> 32) pour un fermier, et
    /// objets demandés par l'autre métier.
    #[test]
    fn trade_with_villager_partage() {
        let player = [5, 5, 5, 5];
        let pos_a = Vector3::new(8.5, 65.0, 8.5);
        let pos_b = Vector3::new(9.5, 65.0, 8.5);
        let mut a = VillagerState::new(Profession::Farmer, 1);
        let mut b = VillagerState::new(Profession::Farmer, 2);
        a.inventory[0] = stack_of("bread", 64);
        a.inventory[1] = stack_of("wheat", 40);
        b.gossips.add(player, GossipType::MinorPositive, 10);
        let mut rng = 77u32;
        assert!(trade_with_villager(
            &mut a, &mut b, pos_a, pos_b, &mut rng, 1_200
        ));
        assert_eq!(a.get_player_reputation(player), 5, "potin partagé");
        // Pain 64 → moitié 32 jetée ; blé 40 → 20 jetés (count > 32).
        assert_eq!(a.inventory[0], stack_of("bread", 32));
        assert_eq!(a.inventory[1], stack_of("wheat", 20));
        assert_eq!(a.pending_drops.len(), 2);
        assert!(a.pending_drops.contains(&stack_of("bread", 32)));
        assert!(a.pending_drops.contains(&stack_of("wheat", 20)));

        // > sqrt(5) : pas d'échange.
        let mut far_b = VillagerState::new(Profession::Farmer, 3);
        let mut a2 = VillagerState::new(Profession::Farmer, 4);
        a2.inventory[0] = stack_of("bread", 64);
        assert!(!trade_with_villager(
            &mut a2,
            &mut far_b,
            pos_a,
            Vector3::new(12.5, 65.0, 8.5),
            &mut rng,
            1_200
        ));
        assert!(a2.pending_drops.is_empty());

        // Un boucher donne 6 poudres d'os (30 → 24, règle count > 24) au
        // fermier qui les demande (`requestedItems`).
        let mut butcher = VillagerState::new(Profession::Butcher, 5);
        let mut farmer = VillagerState::new(Profession::Farmer, 6);
        butcher.inventory[0] = stack_of("bone_meal", 30);
        assert!(willing_to_trade_items(&butcher, &farmer).contains(&"bone_meal"));
        assert!(trade_with_villager(
            &mut butcher,
            &mut farmer,
            pos_a,
            pos_b,
            &mut rng,
            1_200
        ));
        assert_eq!(butcher.inventory[0], stack_of("bone_meal", 24));
        assert!(butcher
            .pending_drops
            .contains(&stack_of("bone_meal", 6)));
    }

    /// `sync_app_context` + états de raid : pré-raid (cloche), célébration
    /// (`entity.villager.celebrate`) et mémoire `RaidManager`.
    #[test]
    fn raid_pre_raid_celebration_et_contexte() {
        data();
        let mut world = flat_world();
        // `sync_app_context` : effet héros, item en main, aucun raid.
        let raids = crate::world::raid::RaidManager::new();
        let mut state = VillagerState::new(Profession::Farmer, 1);
        sync_app_context(
            &mut state,
            crate::world::raid::HeroOfTheVillage::new(2),
            stack_of("wheat", 1),
            &raids,
            Vector3::new(8.5, 65.0, 8.5),
        );
        assert_eq!(state.hero_of_the_village, Some(1));
        assert_eq!(state.player_main_hand, stack_of("wheat", 1));
        assert_eq!(state.raid.activity, None);
        let expired = crate::world::raid::HeroOfTheVillage {
            level: 1,
            remaining_ticks: 0,
        };
        sync_app_context(
            &mut state,
            Some(expired),
            ItemStack::EMPTY,
            &raids,
            Vector3::new(8.5, 65.0, 8.5),
        );
        assert_eq!(state.hero_of_the_village, None);

        // Pré-raid : cloche à ≤ 3 blocs, `random.nextFloat() > 0.95F` la fait
        // sonner ; la cible de marche rejoint la cloche (speed 0.75).
        let mut rng = 0xCAFEu32;
        let mut mob = spawn_villager(
            Profession::Farmer,
            Some("plains"),
            Vector3::new(8.5, 65.0, 8.5),
            &mut rng,
        );
        let job = pos(14, 65, 8);
        job_site(&mut world, job, "composter");
        let bell = pos(9, 65, 8);
        world.set_block_world(bell.x, bell.y, bell.z, crate::minecraft_data::id_by_name("bell").unwrap());
        {
            let state = mob.villager.as_mut().unwrap();
            state.job_site = Some(job);
            state.meeting = Some(bell);
            state.day_time = 500;
            state.game_time = 1_001;
            state.raid = VillagerRaidMemory {
                activity: Some(VillagerRaidActivity::PreRaid),
                victory: false,
                active: true,
            };
        }
        let mut rang = false;
        for _ in 0..400 {
            mob.tick(&mut world, None);
            if !world.pending_bells.is_empty() {
                rang = true;
                break;
            }
        }
        assert!(rang, "RingBell doit sonner la cloche en pré-raid");
        assert_eq!(world.pending_bells[0], (bell.x, bell.y, bell.z));

        // Victoire : 1/100 par tick joue `entity.villager.celebrate`.
        let mut rng = 0xBEEFu32;
        let mut mob = spawn_villager(
            Profession::Farmer,
            Some("plains"),
            Vector3::new(8.5, 65.0, 8.5),
            &mut rng,
        );
        {
            let state = mob.villager.as_mut().unwrap();
            state.job_site = Some(job);
            state.day_time = 500;
            state.game_time = 1_001;
            state.raid = VillagerRaidMemory {
                activity: Some(VillagerRaidActivity::Raid),
                victory: true,
                active: false,
            };
        }
        let mut celebrated = false;
        for _ in 0..2_000 {
            mob.tick(&mut world, None);
            if mob
                .take_pending_mob_sounds()
                .iter()
                .any(|(s, _)| *s == "entity.villager.celebrate")
            {
                celebrated = true;
                break;
            }
        }
        assert!(celebrated, "son de célébration de raid");

        // `raid_memory_at` : raid démarré dans le chunk → PRE_RAID/RAID.
        let mut manager = crate::world::raid::RaidManager::new();
        let center = pos(8, 64, 8);
        assert!(manager
            .start_raid_with_difficulty(
                center,
                1,
                crate::world::raid::Difficulty::Normal,
                42
            )
            .is_some());
        let memory = raid_memory_at(&manager, Vector3::new(8.5, 64.0, 8.5))
            .expect("raid dans le chunk");
        assert!(matches!(
            memory.activity,
            Some(VillagerRaidActivity::Raid) | Some(VillagerRaidActivity::PreRaid)
        ));
        assert!(!memory.victory);
        assert!(raid_memory_at(&manager, Vector3::new(1_000.5, 64.0, 1_000.5)).is_none());
    }

    /// `VillagerCalmDown` : la panique retombe dès que `HURT_BY` et
    /// `NEAREST_HOSTILE` sont absents.
    #[test]
    fn calm_down_apres_panique() {
        let mut world = flat_world();
        let mut rng = 0x1111u32;
        let mut mob = spawn_villager(
            Profession::Farmer,
            Some("plains"),
            Vector3::new(8.5, 65.0, 8.5),
            &mut rng,
        );
        mob.villager.as_mut().unwrap().day_time = 500;
        mob.ai.panic_ticks = 5;
        mob.tick(&mut world, None);
        assert_eq!(
            mob.villager.as_ref().unwrap().activity,
            VillagerActivity::Panic
        );
        for _ in 0..10 {
            mob.tick(&mut world, None);
        }
        assert_eq!(mob.ai.panic_ticks, 0);
        let state = mob.villager.as_ref().unwrap();
        assert_ne!(state.activity, VillagerActivity::Panic);
        assert_eq!(state.schedule, VillagerSchedule::Idle);
    }

    /// `ReactToBell` / `SetHiddenState` / package HIDE : un villageois qui
    /// entend la cloche sans raid passe en activité `Hide`, choisit un lit
    /// (`LocateHidingPlace(32, 0.625, 2)`), puis sort après 300 ticks.
    #[test]
    fn react_to_bell_et_hide() {
        data();
        let mut world = flat_world();
        let home = pos(10, 65, 10);
        world.pois.add_default(home, PoiType::Home).unwrap();
        let mut state = VillagerState::new(Profession::Farmer, 77);
        state.heard_bell_time = Some(10);
        assert!(react_to_bell(&mut state, false));
        assert_eq!(state.activity, VillagerActivity::Hide);
        // Avec un raid, ReactToBell ne bascule pas en HIDE.
        let mut raided = VillagerState::new(Profession::Farmer, 78);
        raided.heard_bell_time = Some(10);
        assert!(!react_to_bell(&mut raided, true));
        // `SetHiddenState` : timeout `heard + 300 <= now`.
        let mut timed = VillagerState::new(Profession::Farmer, 79);
        timed.heard_bell_time = Some(0);
        timed.hiding_place = Some(home);
        timed.game_time = HIDE_TIMEOUT_TICKS;
        assert!(!tick_set_hidden_state(&mut timed, Vector3::new(10.5, 65.0, 10.5)));
        assert_eq!(timed.heard_bell_time, None);
        assert_eq!(timed.hiding_place, None);
        // Proximité < 3 blocs : compteur incrémenté.
        let mut near = VillagerState::new(Profession::Farmer, 80);
        near.heard_bell_time = Some(100);
        near.hiding_place = Some(home);
        near.game_time = 100;
        assert!(tick_set_hidden_state(&mut near, Vector3::new(10.5, 65.0, 10.5)));
        assert_eq!(near.hide_ticks, 1);

        // Intégration `run_brain` : cloche entendue → HIDE, lit choisi.
        let mut rng = 0x2468u32;
        let mut mob = spawn_villager(
            Profession::Farmer,
            Some("plains"),
            Vector3::new(8.5, 65.0, 8.5),
            &mut rng,
        );
        {
            let state = mob.villager.as_mut().unwrap();
            state.day_time = 500;
            state.game_time = 100;
            state.heard_bell_time = Some(100);
        }
        mob.tick(&mut world, None);
        {
            let state = mob.villager.as_ref().unwrap();
            assert_eq!(state.activity, VillagerActivity::Hide);
            assert_eq!(state.hiding_place, Some(home));
            assert_eq!(state.move_goal, VillagerMoveGoal::Hide);
            assert!(state.target.is_some());
        }
        // Rapproché du lit : `SetHiddenState` compte puis efface au-delà de
        // 300 ticks et `run_brain` revient à l'emploi du temps.
        mob.position = Vector3::new(10.5, 65.0, 10.5);
        {
            let state = mob.villager.as_mut().unwrap();
            clear_move(state);
        }
        for _ in 0..HIDE_MAX_TICKS + 5 {
            mob.tick(&mut world, None);
        }
        let state = mob.villager.as_ref().unwrap();
        assert_eq!(state.heard_bell_time, None);
        assert_eq!(state.hiding_place, None);
        assert_ne!(state.activity, VillagerActivity::Hide);
    }

    /// `CelebrateVillagersSurvivedRaid` : son 1/100 et feu d'artifice 1/200
    /// (couleur `DyeColor.getFireworkColor`, `Flight = nextInt(3)`, forme
    /// `BURST`), activités raid `PreRaid`/`Raid`.
    #[test]
    fn celebration_firework_et_activites_raid() {
        data();
        let fw = celebration_firework(14, 2);
        assert_eq!(fw.flight, 2);
        assert_eq!(fw.explosions.len(), 1);
        assert_eq!(fw.explosions[0].shape(), crate::minecraft_data::FireworkShape::Burst);
        assert_eq!(fw.explosions[0].colors, vec![DYE_FIREWORK_COLORS[14]]);

        let mut world = flat_world();
        let mut rng = 0x1357u32;
        let mut mob = spawn_villager(
            Profession::Farmer,
            Some("plains"),
            Vector3::new(8.5, 120.0, 8.5),
            &mut rng,
        );
        mob.no_gravity = true;
        let ground = world.get_height(8.5, 8.5);
        mob.position = Vector3::new(8.5, (ground + 10).max(120) as f32, 8.5);
        assert!(
            has_no_blocks_above(&world, mob.position),
            "ciel visible (ground={ground}, pos={:?})",
            mob.position
        );
        {
            let state = mob.villager.as_mut().unwrap();
            state.day_time = 500;
            state.game_time = 1_001;
            state.raid = VillagerRaidMemory {
                activity: Some(VillagerRaidActivity::Raid),
                victory: true,
                active: false,
            };
        }
        let mut celebrated = false;
        let mut firework = None;
        let sky_y = mob.position.y;
        for _ in 0..4_000 {
            // Le moteur n'applique pas `noGravity` à la physique générique :
            // on maintient le villageois en l'air pour le test de ciel visible.
            mob.position = Vector3::new(8.5, sky_y, 8.5);
            mob.velocity = Vector3::new(0.0, 0.0, 0.0);
            mob.tick(&mut world, None);
            if mob
                .take_pending_mob_sounds()
                .iter()
                .any(|(s, _)| *s == "entity.villager.celebrate")
            {
                celebrated = true;
            }
            if let Some(state) = mob.villager.as_mut() {
                let list = state.take_pending_fireworks();
                if let Some(f) = list.into_iter().next() {
                    firework = Some(f);
                }
            }
            if celebrated && firework.is_some() {
                break;
            }
        }
        assert!(celebrated, "son de célébration 1/100");
        let firework = firework.expect("feu d'artifice 1/200");
        assert!((0..=2).contains(&firework.fireworks.flight));
        let exp = &firework.fireworks.explosions[0];
        assert_eq!(exp.shape(), crate::minecraft_data::FireworkShape::Burst);
        assert_eq!(exp.colors.len(), 1);
        assert!(DYE_FIREWORK_COLORS.contains(&exp.colors[0]));
        assert!(firework.position.y > 120.0, "lancé aux yeux du villageois");
        assert_eq!(
            mob.villager.as_ref().unwrap().activity,
            VillagerActivity::Raid
        );

        // Activités PRE_RAID / RAID.
        let mut pre = mob.villager.as_ref().unwrap().clone();
        pre.raid = VillagerRaidMemory {
            activity: Some(VillagerRaidActivity::PreRaid),
            victory: false,
            active: true,
        };
        let mut mob2 = spawn_villager(
            Profession::Farmer,
            Some("plains"),
            Vector3::new(8.5, 120.0, 8.5),
            &mut rng,
        );
        mob2.no_gravity = true;
        mob2.villager = Some(pre);
        mob2.villager.as_mut().unwrap().day_time = 500;
        mob2.tick(&mut world, None);
        assert_eq!(
            mob2.villager.as_ref().unwrap().activity,
            VillagerActivity::PreRaid
        );
    }

    /// `TradeWithVillager` et `YieldJobSite` (passe inter-mobs de
    /// `app::mobs::update_mobs`) : partage entre villageois proches, approche
    /// à 8 blocs, cession d'un `POTENTIAL_JOB_SITE`.
    #[test]
    fn social_pass_trade_with_villager_et_yield_job_site() {
        data();
        let mut world = flat_world();
        let mut rng = 0x4444u32;
        let mut a = spawn_villager(
            Profession::Farmer,
            Some("plains"),
            Vector3::new(8.5, 65.0, 8.5),
            &mut rng,
        );
        let mut b = spawn_villager(
            Profession::Farmer,
            Some("plains"),
            Vector3::new(9.5, 65.0, 8.5),
            &mut rng,
        );
        for m in [&mut a, &mut b] {
            let state = m.villager.as_mut().unwrap();
            state.schedule = VillagerSchedule::Idle;
            state.activity = VillagerActivity::Idle;
            state.day_time = 500;
            state.game_time = 1_200;
            state.target = None;
            state.move_goal = VillagerMoveGoal::None;
        }
        a.villager.as_mut().unwrap().inventory[0] = stack_of("bread", 64);
        b.villager
            .as_mut()
            .unwrap()
            .gossips
            .add(LOCAL_PLAYER_UUID, GossipType::MinorPositive, 10);
        let mut mobs = vec![a, b];
        villager_social_tick(&mut mobs, &world, &mut rng);
        let a_state = mobs[0].villager.as_ref().unwrap();
        assert_eq!(a_state.count_item("bread"), 32, "moitié jetée");
        assert!(a_state
            .pending_drops
            .iter()
            .any(|s| stack_is_named(*s, "bread") && s.count == 32));
        assert_eq!(a_state.current_player_reputation(), 5, "potins partagés");

        // Distance 6 (≤ 8, > sqrt 5) : approche mutuelle (`Socialize` 0.5).
        let mut near = mobs;
        near[0].position = Vector3::new(8.5, 65.0, 8.5);
        near[1].position = Vector3::new(14.5, 65.0, 8.5);
        for m in near.iter_mut() {
            let state = m.villager.as_mut().unwrap();
            state.pending_drops.clear();
            state.target = None;
            state.move_goal = VillagerMoveGoal::None;
            state.activity = VillagerActivity::Idle;
            state.schedule = VillagerSchedule::Idle;
        }
        villager_social_tick(&mut near, &world, &mut rng);
        assert_eq!(
            near[0].villager.as_ref().unwrap().move_goal,
            VillagerMoveGoal::Socialize
        );
        assert_eq!(
            near[1].villager.as_ref().unwrap().move_goal,
            VillagerMoveGoal::Socialize
        );
        assert_eq!(
            near[0].villager.as_ref().unwrap().target,
            Some(near[1].position)
        );

        // `YieldJobSite` : le villageois `None` cède son potentiel au fermier.
        let job = pos(12, 65, 12);
        job_site(&mut world, job, "composter");
        let mut yielder = spawn_villager(
            Profession::None,
            Some("plains"),
            Vector3::new(8.5, 65.0, 8.5),
            &mut rng,
        );
        let mut taker = spawn_villager(
            Profession::Farmer,
            Some("plains"),
            Vector3::new(9.5, 65.0, 8.5),
            &mut rng,
        );
        yielder.villager.as_mut().unwrap().potential_job_site = Some(job);
        taker.villager.as_mut().unwrap().job_site = None;
        let mut mobs = vec![yielder, taker];
        villager_social_tick(&mut mobs, &world, &mut rng);
        assert_eq!(mobs[0].villager.as_ref().unwrap().potential_job_site, None);
        let taker_state = mobs[1].villager.as_ref().unwrap();
        assert_eq!(taker_state.potential_job_site, Some(job));
        assert_eq!(taker_state.move_goal, VillagerMoveGoal::PotentialJobSite);
        assert_eq!(taker_state.target, Some(pos_vec(job)));
    }

    /// `villager_pickup_items_with_events` : un item jeté par le joueur
    /// (`owner == Player`) produit un événement `onItemPickup` (index du
    /// villageois, pile entière d'origine, méta) ; un drop naturel ou un
    /// villageois hors portée n'en produit pas.
    #[test]
    fn pickup_villageois_emet_evenement_pour_item_jete_par_joueur() {
        data();
        let mut rng = 0x7777u32;
        let mut mob = spawn_villager(
            Profession::Farmer,
            Some("plains"),
            Vector3::new(8.5, 65.0, 8.5),
            &mut rng,
        );
        let bread_id = crate::minecraft_data::item_id_u16("bread").unwrap();
        let mut item = crate::entity::ItemEntity::spawn_item(bread_id, bread_id, 3, 8, 65, 8, &mut rng);
        item.position = Vector3::new(8.8, 65.0, 8.5);
        item.pickup_delay = 0;
        item.owner = Some(crate::entity::ItemOwner::Player);
        let mut items = vec![item];
        let mut mobs = vec![mob];
        let (picked, events) = villager_pickup_items_with_events(&mut mobs, &mut items, true);
        assert_eq!(picked, 3);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].0, 0);
        assert_eq!(events[0].1.id, bread_id);
        assert_eq!(events[0].1.count, 3, "pile d'origine avant addItem");
        // Drop naturel : aucun événement.
        let mut item2 = crate::entity::ItemEntity::spawn_item(bread_id, bread_id, 2, 8, 65, 8, &mut rng);
        item2.position = Vector3::new(8.8, 65.0, 8.5);
        item2.pickup_delay = 0;
        let mut items = vec![item2];
        let (picked, events) = villager_pickup_items_with_events(&mut mobs, &mut items, true);
        assert_eq!(picked, 2);
        assert!(events.is_empty(), "sans expéditeur joueur, pas de trigger");
        mob = mobs.remove(0);
        let _ = mob;
    }

    /// `NearestItemSensor` + `GoToWantedItem` + ramassage villageois
    /// (`WANTED_ITEMS` / `requestedItems`, `mobGriefing` requis).
    #[test]
    fn wanted_item_sensor_go_to_et_pickup() {
        data();
        let mut world = flat_world();
        let mut rng = 0x5555u32;
        let mut mob = spawn_villager(
            Profession::Farmer,
            Some("plains"),
            Vector3::new(8.5, 65.0, 8.5),
            &mut rng,
        );
        {
            let state = mob.villager.as_mut().unwrap();
            state.schedule = VillagerSchedule::Idle;
            state.day_time = 500;
            state.game_time = 100;
            state.target = None;
            state.move_goal = VillagerMoveGoal::None;
        }
        let bread_id = crate::minecraft_data::item_id_u16("bread").unwrap();
        let mut item = crate::entity::ItemEntity::spawn_item(
            bread_id,
            bread_id,
            3,
            9,
            65,
            8,
            &mut rng,
        );
        item.position = Vector3::new(11.0, 65.0, 8.5);
        item.velocity = Vector3::new(0.0, 0.0, 0.0);
        item.pickup_delay = 0;
        let mut items = vec![item];
        let mut mobs = vec![mob];
        assign_villager_wanted_items(&mut mobs, &items, &world);
        assert_eq!(
            mobs[0].villager.as_ref().unwrap().wanted_item,
            Some(items[0].position)
        );
        // GoToWantedItem : distance ≤ 4 et pas de cible → marche 0.5.
        mobs[0].tick(&mut world, None);
        {
            let state = mobs[0].villager.as_ref().unwrap();
            assert_eq!(state.move_goal, VillagerMoveGoal::WantedItem);
            assert_eq!(state.target_speed, GO_TO_WANTED_ITEM_SPEED);
            assert_eq!(state.target, Some(items[0].position));
        }
        // Ramassage au contact : AABB gonflée de (1, 0, 1).
        items[0].position = Vector3::new(8.8, 65.0, 8.5);
        let picked = villager_pickup_items(&mut mobs, &mut items, true);
        assert_eq!(picked, 3);
        assert!(items.is_empty());
        let state = mobs[0].villager.as_ref().unwrap();
        assert_eq!(state.count_item("bread"), 3);

        // `mobGriefing` false : aucun ramassage.
        let mut item2 = crate::entity::ItemEntity::spawn_item(
            bread_id,
            bread_id,
            2,
            8,
            65,
            8,
            &mut rng,
        );
        item2.position = Vector3::new(8.7, 65.0, 8.5);
        item2.pickup_delay = 0;
        let mut items = vec![item2];
        assert_eq!(villager_pickup_items(&mut mobs, &mut items, false), 0);
        assert_eq!(items.len(), 1);
        // Un item non voulu (terre) est ignoré.
        let dirt = stack_of("dirt", 1);
        assert!(!mobs[0]
            .villager
            .as_ref()
            .unwrap()
            .wants_to_pick_up(dirt));
        assert_eq!(villager_pickup_items(&mut mobs, &mut items, true), 2);
        assert!(items.is_empty());
        assert_eq!(mobs[0].villager.as_ref().unwrap().count_item("bread"), 5);
    }

    /// Particules `HAPPY_VILLAGER` : événement 14 (commerce, promotion de
    /// métier) résolu en 5 particules autour du mob, et `levelEvent 1505`
    /// (`BoneMealItem.addGrowthParticles`) autour du bloc de culture.
    #[test]
    fn particules_happy_villager_et_level_event_1505() {
        data();
        let mut world = flat_world();
        let mut v = VillagerState::new(Profession::Farmer, 1);
        let player = [4, 5, 6, 7];
        v.set_player_uuid(player);
        assert!(v.apply_trade(0).is_some());
        v.tick_merchant();
        assert!(v
            .pending_particle_events
            .contains(&VillagerParticleEvent::HappyAroundSelf));
        assert_eq!(v.current_player_reputation(), 2);

        // Promotion de métier (`AssignProfessionFromJobSite`) → événement 14.
        let lectern = pos(6, 65, 6);
        world.set_block_world(
            lectern.x,
            lectern.y,
            lectern.z,
            crate::minecraft_data::id_by_name("lectern").unwrap(),
        );
        let mut none = VillagerState::new(Profession::None, 2);
        none.potential_job_site = Some(lectern);
        none.assign_profession_when_spawned = true;
        assert!(assign_profession_from_job_site(
            &mut none,
            &world,
            Vector3::new(0.5, 65.0, 0.5)
        ));
        assert!(none
            .pending_particle_events
            .contains(&VillagerParticleEvent::HappyAroundSelf));

        // Résolution dans `run_brain` : 5 particules autour du villageois.
        let mut rng = 0x6666u32;
        let mut mob = spawn_villager(
            Profession::Farmer,
            Some("plains"),
            Vector3::new(8.5, 65.0, 8.5),
            &mut rng,
        );
        {
            let state = mob.villager.as_mut().unwrap();
            state.day_time = 500;
            state.wander_pause = 10_000;
            state
                .pending_particle_events
                .push(VillagerParticleEvent::HappyAroundSelf);
            state.pending_particle_events.push(
                VillagerParticleEvent::BoneMealGrowth {
                    pos: pos(8, 65, 8),
                    data: 0,
                },
            );
        }
        world.set_block_world(
            8,
            64,
            8,
            crate::minecraft_data::id_by_name("farmland").unwrap(),
        );
        world.set_block_world(
            8,
            65,
            8,
            crate::minecraft_data::id_by_name("wheat").unwrap(),
        );
        let state_id = world.get_state_world(8, 65, 8);
        assert_eq!(
            crate::minecraft_data::block_name(crate::world::block::block_of_state(state_id)),
            "wheat",
            "bloc de culture posé (state={state_id})"
        );
        assert!(!crate::world::block::is_air_state(state_id));
        mob.tick(&mut world, None);
        let particles = mob.villager.as_mut().unwrap().take_pending_particles();
        assert!(
            particles.len() >= 5 + 1 + 5,
            "5 autour + croissance + ... (len={})",
            particles.len()
        );
        assert!(particles
            .iter()
            .all(|p| p.kind == VillagerParticleKind::HappyVillager));
        let around: Vec<_> = particles
            .iter()
            .filter(|p| p.position.y > 65.8 && p.position.y < 68.0)
            .collect();
        assert!(around.len() >= 5, "particules autour du villageois");
        assert!(
            particles
                .iter()
                .any(|p| (p.position - Vector3::new(8.5, 65.5, 8.5)).magnitude() < 0.01),
            "particule centrale de levelEvent 1505 au centre du bloc"
        );
    }

    /// `BellBlockEntity.updateEntities` : une cloche qui tinte marque
    /// `HEARD_BELL_TIME` pour les villageois à ≤ 32 blocs (throttle 60 ticks).
    #[test]
    fn cloche_entendue_pose_heard_bell_time() {
        data();
        let bell_pos = (300, 100, 300);
        crate::world::block_entity::store(
            bell_pos,
            crate::world::block_entity::BlockEntity::Bell(
                crate::world::block_entity::bell::BellState {
                    shaking: true,
                    ticks: 0,
                    ..Default::default()
                },
            ),
        );
        let mut world = flat_world();
        // Bloc cloche réel dans le monde (`hear_bells` ignore un block entity
        // global dont le bloc correspondant n'est pas une cloche).
        world.get_or_create_chunk(18, 18);
        let bell_id = crate::minecraft_data::id_by_name("bell").unwrap();
        world.set_block_world(bell_pos.0, bell_pos.1, bell_pos.2, bell_id);
        let mut rng = 0x8888u32;
        let mut mob = spawn_villager(
            Profession::Farmer,
            Some("plains"),
            Vector3::new(300.5, 100.0, 300.5),
            &mut rng,
        );
        mob.villager.as_mut().unwrap().game_time = 50;
        let mut mobs = vec![mob];
        assert_eq!(hear_bells(&mut mobs, &world), 1);
        let state = mobs[0].villager.as_ref().unwrap();
        assert_eq!(state.heard_bell_time, Some(50));
        let mut cloned = mobs[0].villager.clone().unwrap();
        assert!(react_to_bell(&mut cloned, false));
        // Throttle 60 ticks : un second tintement immédiat ne remarque rien.
        mobs[0].villager.as_mut().unwrap().game_time = 60;
        assert_eq!(hear_bells(&mut mobs, &world), 0);
        assert_eq!(mobs[0].villager.as_ref().unwrap().heard_bell_time, Some(50));
        let _ = crate::world::block_entity::take(bell_pos);
    }

    /// `Villager.setLastHurtByMob` : blessé vivant par le joueur →
    /// `AngryAroundSelf` (5 `ANGRY_VILLAGER` résolues au tick suivant).
    #[test]
    fn villageois_blesse_par_joueur_emet_angry_villager() {
        data();
        let mut rng = 21u32;
        let mut mob = spawn_villager(
            Profession::Farmer,
            Some("plains"),
            Vector3::new(8.5, 65.0, 8.5),
            &mut rng,
        );
        let _ = mob.villager.as_mut().unwrap().take_pending_particles();
        mob.villager.as_mut().unwrap().pending_particle_events.clear();
        // Dégâts de joueur (aucune armure sur le villageois par défaut).
        assert!(mob.hurt_kind(1.0, crate::entity::mob::DamageKind::Player));
        assert!(mob
            .villager
            .as_ref()
            .unwrap()
            .pending_particle_events
            .contains(&VillagerParticleEvent::AngryAroundSelf));
        // Résolution au tick d'IA : 5 particules ANGRY_VILLAGER.
        let world = flat_world();
        resolve_villager_particle_events(
            mob.villager.as_mut().unwrap(),
            &world,
            mob.position,
            0.6,
            1.95,
            &mut rng,
        );
        let particles = mob.villager.as_mut().unwrap().take_pending_particles();
        assert_eq!(
            particles
                .iter()
                .filter(|p| p.kind == VillagerParticleKind::AngryVillager)
                .count(),
            5
        );
        // Un dégât générique (feu) ne déclenche pas l'événement 13.
        let mut other = spawn_villager(
            Profession::Farmer,
            Some("plains"),
            Vector3::new(8.5, 65.0, 8.5),
            &mut rng,
        );
        other.villager.as_mut().unwrap().pending_particle_events.clear();
        assert!(other.hurt_kind(1.0, crate::entity::mob::DamageKind::Generic));
        assert!(!other
            .villager
            .as_ref()
            .unwrap()
            .pending_particle_events
            .contains(&VillagerParticleEvent::AngryAroundSelf));
    }

    /// `Villager.canBreed`/`eatUntilFull`/`digestFood` : seuil 12 points
    /// (`FOOD_POINTS` pain 4, carotte 1), consommation complète des piles
    /// entamées, échec endormi.
    #[test]
    fn nourriture_can_breed_eat_and_digest_food() {
        data();
        let mut s = VillagerState::new(Profession::Farmer, 1);
        s.inventory[0] = stack_of("bread", 4);
        assert_eq!(s.count_food_points_in_inventory(), 16);
        assert!(s.can_breed_food());
        s.eat_and_digest_food();
        assert_eq!(s.food_level, 0, "mange 3 pains (12) puis digère 12");
        assert_eq!(s.count_item("bread"), 1, "le 4e pain reste");
        assert!(!s.can_breed_food());

        s.food_level = 5;
        s.inventory[0] = stack_of("carrot", 7);
        assert_eq!(s.count_food_points_in_inventory(), 7);
        assert!(s.can_breed_food(), "5 + 7 = 12");
        s.eat_and_digest_food();
        assert_eq!(s.food_level, 0);
        assert_eq!(s.count_item("carrot"), 0, "les 7 carottes consommées");
        assert!(!s.can_breed_food());

        s.food_level = 12;
        s.sleeping = true;
        assert!(!s.can_breed_food(), "endormi : cannot breed");
        s.sleeping = false;
        assert!(s.can_breed_food());
    }

    fn prepare_breeder(mob: &mut Mob, t: i64) {
        let state = mob.villager.as_mut().expect("villageois");
        state.schedule = VillagerSchedule::Idle;
        state.activity = VillagerActivity::Idle;
        state.day_time = 500;
        state.game_time = t;
        state.trading = false;
        state.sleeping = false;
        state.target = None;
        state.move_goal = VillagerMoveGoal::None;
        state.heard_bell_time = None;
        state.hostile = None;
        state.inventory = vec![ItemStack::EMPTY; VILLAGER_INVENTORY_SIZE];
        state.inventory[0] = stack_of("bread", 3);
        state.food_level = 0;
    }

    /// `VillagerMakeLove` : deux adultes IDLE avec 12 points de nourriture
    /// s'apparient, se regardent, émettent des cœurs, mangent puis donnent
    /// naissance à un bébé (profession None, âge −24000, HOME = lit réservé),
    /// parents `setAge(6000)`.
    #[test]
    fn make_love_naissance_au_lit_et_cooldown() {
        data();
        let mut world = flat_world();
        let mut rng = 0x5151_2026u32;
        let bed = pos(6, 65, 8);
        world.pois.add_default(bed, PoiType::Home).unwrap();
        let mut a = spawn_villager(
            Profession::Farmer,
            Some("taiga"),
            Vector3::new(8.5, 65.0, 8.5),
            &mut rng,
        );
        let mut b = spawn_villager(
            Profession::Farmer,
            Some("taiga"),
            Vector3::new(9.5, 65.0, 8.5),
            &mut rng,
        );
        prepare_breeder(&mut a, 1000);
        prepare_breeder(&mut b, 1000);
        let mut mobs = vec![a, b];
        let mut spawned = Vec::new();
        let mut born = 0usize;
        let mut birth_tick = 0i64;
        let mut saw_heart = false;
        let mut t = 1000i64;
        while t < 1400 && born == 0 {
            for m in mobs.iter_mut() {
                m.villager.as_mut().unwrap().game_time = t;
            }
            born += villager_breeding_tick(&mut mobs, &mut world, &mut spawned, &mut rng);
            if born > 0 {
                birth_tick = t;
            } else {
                for m in mobs.iter() {
                    let s = m.villager.as_ref().unwrap();
                    if s.pending_particle_events
                        .contains(&VillagerParticleEvent::HeartAroundSelf)
                    {
                        saw_heart = true;
                    }
                }
            }
            t += 1;
        }
        assert_eq!(born, 1, "une naissance");
        assert_eq!(spawned.len(), 1);
        let delay = birth_tick - 1000;
        assert!(
            (VILLAGER_BREED_DELAY_MIN
                ..VILLAGER_BREED_DELAY_MIN + VILLAGER_BREED_DELAY_JITTER)
                .contains(&delay),
            "délai Vanilla 275..324, obtenu {delay}"
        );
        assert!(saw_heart, "cœurs 1/35 pendant l'attente");
        let baby = &spawned[0];
        assert_eq!(baby.kind, MobKind::Villager);
        assert!(baby.baby);
        assert_eq!(baby.baby_age, 24_000);
        assert_eq!(baby.position, Vector3::new(8.5, 65.0, 8.5));
        assert_eq!(baby.yaw, 0.0);
        let bs = baby.villager.as_ref().expect("état du bébé");
        assert_eq!(bs.profession(), Profession::None);
        assert_eq!(bs.home, Some(bed));
        assert!(
            bs.pending_particle_events
                .contains(&VillagerParticleEvent::HeartAroundSelf),
            "événement 12 sur le bébé"
        );
        assert!(
            ["taiga", "plains", "snowy", "desert", "savanna", "swamp", "jungle"]
                .contains(&bs.villager_type.as_str()),
            "type {}",
            bs.villager_type
        );
        for m in mobs.iter() {
            assert!(!m.baby);
            assert_eq!(m.breed_cooldown, 6000, "setAge(6000)");
            let s = m.villager.as_ref().unwrap();
            assert_eq!(s.count_item("bread"), 0, "3 pains consommés");
            assert_eq!(s.food_level, 0);
            assert!(s.breed_target.is_none());
            assert!(s.breed_birth_time.is_none());
        }
        assert_eq!(
            world.pois.get(bed).unwrap().free_tickets,
            0,
            "lit réservé à l'enfant"
        );
    }

    /// Sans lit `HOME` libre à ≤ 48 blocs : événement 13 (`AngryAroundSelf`)
    /// sur les deux parents, pas de bébé, nourriture tout de même consommée,
    /// pas de cooldown de reproduction.
    #[test]
    fn make_love_sans_lit_angry_et_faim_consommee() {
        data();
        let mut world = flat_world();
        let mut rng = 0x8888u32;
        let mut a = spawn_villager(
            Profession::Farmer,
            Some("plains"),
            Vector3::new(8.5, 65.0, 8.5),
            &mut rng,
        );
        let mut b = spawn_villager(
            Profession::Farmer,
            Some("plains"),
            Vector3::new(9.5, 65.0, 8.5),
            &mut rng,
        );
        prepare_breeder(&mut a, 500);
        prepare_breeder(&mut b, 500);
        let mut mobs = vec![a, b];
        let mut spawned = Vec::new();
        let mut t = 500i64;
        let mut saw_angry = false;
        while t < 900 && !saw_angry {
            for m in mobs.iter_mut() {
                m.villager.as_mut().unwrap().game_time = t;
            }
            let born = villager_breeding_tick(&mut mobs, &mut world, &mut spawned, &mut rng);
            assert_eq!(born, 0);
            saw_angry = mobs.iter().all(|m| {
                m.villager
                    .as_ref()
                    .unwrap()
                    .pending_particle_events
                    .contains(&VillagerParticleEvent::AngryAroundSelf)
            });
            t += 1;
        }
        assert!(saw_angry, "événement 13 sur les deux parents");
        assert!(spawned.is_empty());
        for m in mobs.iter() {
            assert_eq!(m.breed_cooldown, 0, "pas de setAge(6000) sans naissance");
            let s = m.villager.as_ref().unwrap();
            assert_eq!(s.count_item("bread"), 0);
            assert_eq!(s.food_level, 0);
        }
        assert_eq!(world.pois.len(), 0);
    }

    /// Seed dont le premier tirage `rand_int(rng, modulus)` vaut `wanted`.
    fn seed_for_roll(modulus: u32, wanted: u32) -> u32 {
        let mut seed = 0u32;
        loop {
            let mut x = seed;
            if crate::entity::rand_int(&mut x, modulus) == wanted {
                return seed;
            }
            seed = seed.wrapping_add(1);
        }
    }

    /// `SocializeAtBell` (package MEET) : 1/100, cloche à < 4 blocs, cible
    /// villageoise visible à ≤ √32 → `INTERACTION_TARGET`, `LOOK_TARGET` et
    /// marche 0.3 (arrêt 1). Un lancer non nul ne fait rien.
    #[test]
    fn socialize_at_bell_approche_un_villageois_visible() {
        data();
        let mut world = flat_world();
        let mut rng = 0x9090u32;
        let meeting = pos(10, 65, 8);
        world.pois.add_default(meeting, PoiType::Meeting).unwrap();
        let mut adult = spawn_villager(
            Profession::Farmer,
            Some("plains"),
            Vector3::new(8.5, 65.0, 8.5),
            &mut rng,
        );
        let mut baby = spawn_villager(
            Profession::Farmer,
            Some("plains"),
            Vector3::new(9.5, 65.0, 9.5),
            &mut rng,
        );
        baby.set_age(-24000);
        {
            let state = adult.villager.as_mut().unwrap();
            state.schedule = VillagerSchedule::Meet;
            state.meeting = Some(meeting);
            state.activity = VillagerActivity::Idle;
            state.day_time = 10_000;
            state.game_time = 500;
        }
        adult.rng = seed_for_roll(SOCIALIZE_AT_BELL_CHANCE, 0);
        let mut mobs = vec![adult, baby];
        villager_social_tick(&mut mobs, &world, &mut rng);
        let state = mobs[0].villager.as_ref().unwrap();
        assert_eq!(state.interaction_target, Some(mobs[1].uid));
        assert_eq!(state.move_goal, VillagerMoveGoal::SocializeBell);
        assert!((state.target_speed - SOCIALIZE_AT_BELL_SPEED).abs() < 1e-6);
        let target = state.target.expect("cible de marche");
        assert!((target - mobs[1].position).magnitude2() < 1e-6);
        assert_eq!(state.look_target, Some(mobs[1].position));

        // Tirage non nul : aucun effet.
        mobs[0].villager.as_mut().unwrap().interaction_target = None;
        mobs[0].villager.as_mut().unwrap().target = None;
        mobs[0].villager.as_mut().unwrap().move_goal = VillagerMoveGoal::None;
        mobs[0].rng = seed_for_roll(SOCIALIZE_AT_BELL_CHANCE, 1);
        villager_social_tick(&mut mobs, &world, &mut rng);
        let state = mobs[0].villager.as_ref().unwrap();
        assert_eq!(state.interaction_target, None);
        assert_eq!(state.move_goal, VillagerMoveGoal::None);

        // Cloche trop lointaine (> 4 blocs) : le tirage n'est même pas fait.
        mobs[0].position = Vector3::new(20.5, 65.0, 20.5);
        mobs[0].rng = seed_for_roll(SOCIALIZE_AT_BELL_CHANCE, 0);
        villager_social_tick(&mut mobs, &world, &mut rng);
        assert_eq!(
            mobs[0].villager.as_ref().unwrap().interaction_target,
            None
        );
    }

    /// `StrollToPoiList` (package WORK) : tire un `SECONDARY_JOB_SITE` quand
    /// l'établi est à < 6 blocs, pose une marche 0.5 (arrêt 1) et arme le
    /// compteur à +100 ticks (`game_time > last`).
    #[test]
    fn stroll_to_poi_list_tire_un_poi_secondaire() {
        data();
        let mut world = flat_world();
        let mut rng = 0x6161u32;
        let mut mob = spawn_villager(
            Profession::Farmer,
            Some("plains"),
            Vector3::new(8.5, 65.0, 8.5),
            &mut rng,
        );
        let job = pos(12, 65, 8);
        job_site(&mut world, job, "composter");
        let secondary = vec![pos(5, 64, 5), pos(6, 64, 5)];
        {
            let state = mob.villager.as_mut().unwrap();
            state.job_site = Some(job);
            state.schedule = VillagerSchedule::Work;
            state.activity = VillagerActivity::GoToWork;
            state.day_time = 3_000;
            state.game_time = 1_001;
            state.last_schedule_update = 1_001;
            state.last_work_check = 1_001;
            state.last_stroll_to_job = 1_001;
            state.last_stroll_to_secondary = 0;
            state.secondary_job_site = secondary.clone();
        }
        mob.age_ticks = 1;
        run_brain(&mut mob, &mut world, None);
        let state = mob.villager.as_ref().unwrap();
        assert_eq!(state.move_goal, VillagerMoveGoal::SecondaryJobSite);
        assert!((state.target_speed - STROLL_TO_POI_LIST_SPEED).abs() < 1e-6);
        let target = state.target.expect("cible secondaire");
        assert!(
            secondary.iter().any(|p| (pos_vec(*p) - target).magnitude2() < 1e-6),
            "cible parmi SECONDARY_JOB_SITE : {target:?}"
        );
        assert_eq!(
            state.last_stroll_to_secondary,
            state.game_time + STROLL_TO_POI_LIST_INTERVAL
        );
    }

    /// `PlayTagWithOtherKids` (package PLAY des bébés) : poursuite (1/10),
    /// fuite `LandRandomPos` dans le village quand un bébé visible me
    /// poursuit, et repli errance quand aucun bébé n'est visible.
    #[test]
    fn play_tag_poursuite_fuite_et_repli() {
        data();
        let mut world = flat_world();
        // POI de village occupé (`isVillage` = section adjacente à un POI).
        let center = pos(10, 65, 8);
        world.pois.add_default(center, PoiType::Meeting).unwrap();
        world.pois.reserve(center).unwrap();
        let mut rng = 0x6565u32;
        let mut a = spawn_villager(
            Profession::None,
            Some("plains"),
            Vector3::new(8.5, 65.0, 8.5),
            &mut rng,
        );
        let mut b = spawn_villager(
            Profession::None,
            Some("plains"),
            Vector3::new(11.5, 65.0, 8.5),
            &mut rng,
        );
        for m in [&mut a, &mut b] {
            m.set_age(-24000);
            let state = m.villager.as_mut().unwrap();
            state.schedule = VillagerSchedule::Play;
            state.activity = VillagerActivity::Idle;
            state.day_time = 3_000;
            state.game_time = 100;
            state.target = None;
            state.move_goal = VillagerMoveGoal::None;
            state.interaction_target = None;
        }
        a.rng = seed_for_roll(PLAY_TAG_CHANCE, 0);
        b.rng = seed_for_roll(PLAY_TAG_CHANCE, 1);
        let uid_a = a.uid;
        let uid_b = b.uid;
        let pos_b = b.position;
        let mut mobs = vec![a, b];
        villager_social_tick(&mut mobs, &world, &mut rng);
        {
            let state = mobs[0].villager.as_ref().unwrap();
            assert_eq!(state.interaction_target, Some(uid_b));
            assert_eq!(state.move_goal, VillagerMoveGoal::Play);
            assert_eq!(state.target, Some(pos_b));
            assert_eq!(state.look_target, Some(pos_b));
            assert!((state.target_speed - PLAY_TAG_SPEED).abs() < 1e-6);
            assert!(
                mobs[1].villager.as_ref().unwrap().target.is_none(),
                "lancer ≠ 0 : le second bébé ne fait rien"
            );
        }

        // Fuite : B poursuit A (`B.INTERACTION_TARGET == A`) → A fuit vers une
        // position de village (`LandRandomPos(20, 8)`), lancer de A = 0.
        for m in mobs.iter_mut() {
            let state = m.villager.as_mut().unwrap();
            state.target = None;
            state.move_goal = VillagerMoveGoal::None;
            state.interaction_target = None;
            state.wander_pause = 0;
        }
        mobs[1].villager.as_mut().unwrap().interaction_target = Some(uid_a);
        mobs[0].rng = seed_for_roll(PLAY_TAG_CHANCE, 0);
        villager_social_tick(&mut mobs, &world, &mut rng);
        {
            let state = mobs[0].villager.as_ref().unwrap();
            assert_eq!(state.move_goal, VillagerMoveGoal::PlayFlee);
            assert!(
                state.target.is_some(),
                "cible de fuite dans le village"
            );
            assert!((state.target_speed - PLAY_TAG_SPEED).abs() < 1e-6);
        }

        // Repli sans bébé visible : errance bornée 0.5 (sans tirage 1/10).
        let mut solo = spawn_villager(
            Profession::None,
            Some("plains"),
            Vector3::new(8.5, 65.0, 8.5),
            &mut rng,
        );
        solo.set_age(-24000);
        {
            let state = solo.villager.as_mut().unwrap();
            state.schedule = VillagerSchedule::Play;
            state.activity = VillagerActivity::Idle;
            state.day_time = 3_000;
            state.game_time = 100;
            state.target = None;
            state.move_goal = VillagerMoveGoal::None;
            // Tirage pondéré du repli RunOne : 3 actions (`Stroll` 1,
            // `DoNothing` 2) → forcer le tirage 0 (`Stroll` → `Random`), sans
            // dépendre de la séquence RNG de `spawn_villager`.
            state.behavior_rng = seed_for_roll(3, 0);
        }
        let mut mobs = vec![solo];
        villager_social_tick(&mut mobs, &world, &mut rng);
        let state = mobs[0].villager.as_ref().unwrap();
        assert_eq!(state.move_goal, VillagerMoveGoal::Random);
        assert!((state.target_speed - ACTIVITY_SPEED_MODIFIER).abs() < 1e-6);
        assert!(state.target.is_some());
    }

    /// `InteractWith` (package IDLE) : un villageois choisit le chat visible le
    /// plus proche à ≤ 8 blocs (`INTERACTION_TARGET`, `LOOK_TARGET`,
    /// `WALK_TARGET` 0.5 arrêt 2) et l'`EntityTracker` suit le chat quand il
    /// se déplace ; un bébé IDLE cible de même un villageois visible.
    #[test]
    fn interact_with_villageois_et_chat() {
        data();
        let mut world = flat_world();
        let mut rng = 0x2323u32;
        let mut adult = spawn_villager(
            Profession::Farmer,
            Some("plains"),
            Vector3::new(8.5, 65.0, 8.5),
            &mut rng,
        );
        {
            let state = adult.villager.as_mut().unwrap();
            state.schedule = VillagerSchedule::Idle;
            state.activity = VillagerActivity::Idle;
            state.day_time = 500;
            state.game_time = 100;
            state.target = None;
            state.move_goal = VillagerMoveGoal::None;
        }
        let cat = Mob::new(MobKind::Cat, Vector3::new(11.5, 65.0, 8.5), &mut rng);
        let cat_uid = cat.uid;
        let cat_pos = cat.position;
        let mut mobs = vec![adult, cat];
        // Aucun autre villageois visible : actions Chat (1), Stroll (1),
        // DoNothing (1) ; tirage 0 → InteractWith(CAT).
        mobs[0].villager.as_mut().unwrap().behavior_rng = seed_for_roll(3, 0);
        villager_social_tick(&mut mobs, &world, &mut rng);
        {
            let state = mobs[0].villager.as_ref().unwrap();
            assert_eq!(state.interaction_target, Some(cat_uid));
            assert_eq!(state.look_target, Some(cat_pos));
            assert_eq!(state.move_goal, VillagerMoveGoal::Socialize);
            assert_eq!(state.target, Some(cat_pos));
            assert!((state.target_speed - INTERACT_WITH_SPEED).abs() < 1e-6);
        }
        // `EntityTracker` : le chat bouge, la cible de marche suit.
        let moved = Vector3::new(12.5, 65.0, 9.5);
        mobs[1].position = moved;
        villager_social_tick(&mut mobs, &world, &mut rng);
        {
            let state = mobs[0].villager.as_ref().unwrap();
            assert_eq!(state.target, Some(moved));
            assert_eq!(state.look_target, Some(moved));
        }
        // Chat supprimé : `INTERACTION_TARGET` effacé.
        mobs[1].discarded = true;
        villager_social_tick(&mut mobs, &world, &mut rng);
        assert_eq!(mobs[0].villager.as_ref().unwrap().interaction_target, None);

        // Bébé IDLE face à un adulte (l'adulte n'est pas apparié : schedule
        // différent) : actions Villageois (2), Stroll (1), DoNothing (1),
        // tirage 0 ou 1 → InteractWith(VILLAGER).
        let mut baby = spawn_villager(
            Profession::None,
            Some("plains"),
            Vector3::new(8.5, 65.0, 8.5),
            &mut rng,
        );
        baby.set_age(-24000);
        {
            let state = baby.villager.as_mut().unwrap();
            state.schedule = VillagerSchedule::Idle;
            state.activity = VillagerActivity::Idle;
            state.day_time = 500;
            state.game_time = 100;
            state.target = None;
            state.move_goal = VillagerMoveGoal::None;
            state.behavior_rng = seed_for_roll(4, 1);
        }
        let mut holder = spawn_villager(
            Profession::Farmer,
            Some("plains"),
            Vector3::new(10.5, 65.0, 8.5),
            &mut rng,
        );
        {
            let state = holder.villager.as_mut().unwrap();
            state.schedule = VillagerSchedule::Work;
            state.activity = VillagerActivity::GoToWork;
            state.day_time = 500;
            state.game_time = 100;
        }
        let holder_uid = holder.uid;
        let holder_pos = holder.position;
        let mut mobs = vec![baby, holder];
        villager_social_tick(&mut mobs, &world, &mut rng);
        {
            let state = mobs[0].villager.as_ref().unwrap();
            assert_eq!(state.interaction_target, Some(holder_uid));
            assert_eq!(state.look_target, Some(holder_pos));
            assert_eq!(state.target, Some(holder_pos));
            assert_eq!(state.move_goal, VillagerMoveGoal::Socialize);
        }
    }

    /// `SetWalkTargetFromLookTarget` (IDLE) : sans `WALK_TARGET` et avec
    /// `LOOK_TARGET`, pose une marche 0.5 arrêt 2 vers la cible du regard.
    #[test]
    fn set_walk_target_from_look_target() {
        data();
        let mut world = flat_world();
        let mut rng = 0x7777u32;
        let mut mob = spawn_villager(
            Profession::Farmer,
            Some("plains"),
            Vector3::new(8.5, 65.0, 8.5),
            &mut rng,
        );
        let look = Vector3::new(12.5, 65.0, 8.5);
        {
            let state = mob.villager.as_mut().unwrap();
            state.schedule = VillagerSchedule::Idle;
            state.activity = VillagerActivity::Idle;
            state.day_time = 500;
            state.game_time = 100;
            state.target = None;
            state.move_goal = VillagerMoveGoal::None;
            state.look_target = Some(look);
            // Actions Stroll (1), LookTarget (1), DoNothing (1) : tirage 1.
            state.behavior_rng = seed_for_roll(3, 1);
        }
        let mut mobs = vec![mob];
        villager_social_tick(&mut mobs, &world, &mut rng);
        {
            let state = mobs[0].villager.as_ref().unwrap();
            assert_eq!(state.move_goal, VillagerMoveGoal::LookTarget);
            assert_eq!(state.target, Some(look));
            assert!((state.target_speed - LOOK_TARGET_SPEED).abs() < 1e-6);
        }
        // Arrivée à < 2 blocs : `MoveToTargetSink` efface la cible.
        mobs[0].position = Vector3::new(11.0, 65.0, 8.5);
        let mut world_mut = world;
        {
            let state = mobs[0].villager.as_mut().unwrap();
            state.last_schedule_update = state.game_time;
        }
        run_brain(&mut mobs[0], &mut world_mut, None);
        assert_eq!(mobs[0].villager.as_ref().unwrap().target, None);
    }

    /// `JumpOnBed` (package IDLE) : un bébé avec un lit `HOME` à ≤ 48 blocs
    /// démarre le comportement (100 ticks pour rejoindre, 3..=6 sauts), saute
    /// sur la surface du lit toutes les 5 ticks via `jump_requested` consommé
    /// par `run_brain`, et s'arrête après le dernier saut.
    #[test]
    fn jump_on_bed_bebe_saute_et_sarrete() {
        data();
        let mut world = flat_world();
        let mut rng = 0x4242u32;
        let bed_id = crate::minecraft_data::id_by_name("red_bed").expect("lit");
        let bed_state = crate::world::block::default_state(bed_id);
        let bed = pos(10, 65, 10);
        world.set_block_world(bed.x, bed.y, bed.z, bed_id);
        world.pois.add_default(bed, PoiType::Home).unwrap();
        let _ = bed_state;
        let mut baby = spawn_villager(
            Profession::None,
            Some("plains"),
            Vector3::new(8.5, 65.0, 8.5),
            &mut rng,
        );
        baby.set_age(-24000);
        {
            let state = baby.villager.as_mut().unwrap();
            state.schedule = VillagerSchedule::Idle;
            state.activity = VillagerActivity::Idle;
            state.day_time = 500;
            state.game_time = 100;
            state.target = None;
            state.move_goal = VillagerMoveGoal::None;
            // Actions Stroll (1), JumpOnBed (1), DoNothing (1) : tirage 1.
            state.behavior_rng = seed_for_roll(3, 1);
        }
        let mut mobs = vec![baby];
        villager_social_tick(&mut mobs, &world, &mut rng);
        {
            let state = mobs[0].villager.as_ref().unwrap();
            assert_eq!(state.bed_jump_target, Some(bed));
            assert_eq!(state.bed_jump_time, BED_JUMP_REACH_TICKS);
            assert!(
                (BED_JUMP_MIN_JUMPS as i32
                    ..(BED_JUMP_MIN_JUMPS + BED_JUMP_JUMPS_SPAN) as i32)
                    .contains(&state.bed_jump_remaining),
                "sauts 3..=6 : {}",
                state.bed_jump_remaining
            );
            assert_eq!(state.move_goal, VillagerMoveGoal::BedJump);
            assert_eq!(state.target, Some(pos_vec(bed)));
        }
        // En marche vers le lit : `remainingTimeToReachBed` décrémente.
        let before = mobs[0].villager.as_ref().unwrap().bed_jump_time;
        villager_social_tick(&mut mobs, &world, &mut rng);
        assert_eq!(
            mobs[0].villager.as_ref().unwrap().bed_jump_time,
            before - 1
        );
        // Sur le lit : saut demandé (une seule fois toutes les 5 ticks).
        mobs[0].position = Vector3::new(bed.x as f32 + 0.5, bed.y as f32, bed.z as f32 + 0.5);
        let jumps_before = mobs[0].villager.as_ref().unwrap().bed_jump_remaining;
        villager_social_tick(&mut mobs, &world, &mut rng);
        {
            let state = mobs[0].villager.as_ref().unwrap();
            assert!(state.jump_requested, "saut demandé sur la surface du lit");
            assert_eq!(state.bed_jump_remaining, jumps_before - 1);
            assert_eq!(state.bed_jump_cooldown, BED_JUMP_COOLDOWN);
            assert_eq!(state.target, None, "WALK_TARGET effacé sur le lit");
        }
        // `run_brain` consomme `jump_requested` même sans cible de marche.
        {
            let state = mobs[0].villager.as_mut().unwrap();
            state.wander_pause = 5;
            state.last_schedule_update = state.game_time;
        }
        mobs[0].ai.jump = false;
        run_brain(&mut mobs[0], &mut world, None);
        assert!(mobs[0].ai.jump, "JumpControl.jump transmis à la physique");
        assert!(!mobs[0].villager.as_ref().unwrap().jump_requested);

        // Cooldown 5 ticks puis sauts restants jusqu'à l'arrêt.
        let mut guard = 0;
        while mobs[0]
            .villager
            .as_ref()
            .unwrap()
            .bed_jump_target
            .is_some()
            && guard < 50
        {
            for _ in 0..BED_JUMP_COOLDOWN {
                villager_social_tick(&mut mobs, &world, &mut rng);
            }
            guard += 1;
        }
        assert!(
            mobs[0].villager.as_ref().unwrap().bed_jump_target.is_none(),
            "JumpOnBed s'arrête après les sauts"
        );
        assert_eq!(mobs[0].villager.as_ref().unwrap().bed_jump_remaining, 0);
    }
    /// `Villager.wantsToSpawnGolem` (sommeil < 24000 ticks) et `GolemSensor`
    /// (mémoire 600 ticks, sonde 200 ticks).
    #[test]
    fn villageois_veut_un_golem_selon_sommeil_et_capteur() {
        let mut state = VillagerState::new(Profession::Farmer, 1);
        assert!(!state.wants_to_spawn_golem(), "jamais dormi : refus");
        state.game_time = 1_000;
        state.last_slept = Some(1_000);
        assert!(state.wants_to_spawn_golem());
        state.game_time = 1_000 + GOLEM_SLEEP_MEMORY_TICKS - 1;
        assert!(state.wants_to_spawn_golem(), "borne 23999 ticks");
        state.game_time = 1_000 + GOLEM_SLEEP_MEMORY_TICKS;
        assert!(!state.wants_to_spawn_golem(), "24000 ticks : sommeil expiré");
        state.last_slept = Some(state.game_time);
        let pos = Vector3::new(0.0, 64.0, 0.0);
        state.tick_golem_sensor(pos, &[Vector3::new(8.0, 64.0, 0.0)]);
        assert!(!state.wants_to_spawn_golem(), "golem détecté à 8 blocs");
        state.game_time += GOLEM_DETECTED_MEMORY_TICKS - 1;
        assert!(!state.wants_to_spawn_golem(), "mémoire encore active");
        state.game_time += 1;
        assert!(state.wants_to_spawn_golem(), "mémoire de 600 ticks expirée");
        // Sonde à cadence 200 : un golem apparu avant l'échéance n'est pas vu.
        state.next_golem_scan = state.game_time + 200;
        state.tick_golem_sensor(pos, &[Vector3::new(8.0, 64.0, 0.0)]);
        assert!(state.wants_to_spawn_golem(), "pas de scan avant 200 ticks");
    }

    /// **Non-régression** : la passe sociale inter-villageois ne dépend pas
    /// des mobs non villageois (listes d'indices) : mêmes décisions avec ou
    /// sans une foule de zombies insérée entre/autour des villageois.
    #[test]
    fn passe_sociale_independante_des_non_villageois() {
        data();
        let world = flat_world();
        let build = |with_crowd: bool| {
            let mut vrng = 0x00C0_FFEEu32;
            let mut a = spawn_villager(
                Profession::Farmer,
                Some("plains"),
                Vector3::new(8.5, 65.0, 8.5),
                &mut vrng,
            );
            let mut b = spawn_villager(
                Profession::Farmer,
                Some("plains"),
                Vector3::new(9.5, 65.0, 8.5),
                &mut vrng,
            );
            for (m, uid) in [(&mut a, 101u64), (&mut b, 102u64)] {
                m.uid = uid;
                let state = m.villager.as_mut().unwrap();
                state.schedule = VillagerSchedule::Idle;
                state.activity = VillagerActivity::Idle;
                state.day_time = 500;
                state.game_time = 1_200;
                state.target = None;
                state.move_goal = VillagerMoveGoal::None;
            }
            a.villager.as_mut().unwrap().inventory[0] = stack_of("bread", 64);
            let mut mobs = Vec::new();
            if with_crowd {
                let mut zrng = 0x2222_3333u32;
                for i in 0..200 {
                    let mut z = Mob::new(
                        MobKind::Zombie,
                        Vector3::new(8.0 + (i % 20) as f32 * 0.2, 65.0, 8.5),
                        &mut zrng,
                    );
                    z.uid = 10_000 + i as u64;
                    mobs.push(z);
                    if i == 100 {
                        mobs.push(a.clone());
                    }
                }
                if mobs.len() < 201 {
                    mobs.push(a.clone());
                }
                mobs.push(b.clone());
            } else {
                mobs.push(a.clone());
                mobs.push(b.clone());
            }
            mobs
        };
        let snap = |mobs: &[Mob]| -> Vec<(
            Option<u64>,
            Option<Vector3<f32>>,
            i32,
            usize,
            usize,
        )> {
            mobs.iter()
                .filter(|m| m.kind == MobKind::Villager)
                .map(|m| {
                    let s = m.villager.as_ref().unwrap();
                    (
                        s.interaction_target,
                        s.target,
                        s.move_goal as i32,
                        s.pending_drops.len(),
                        s.count_item("bread") as usize,
                    )
                })
                .collect()
        };
        let mut without = build(false);
        let mut with = build(true);
        let mut rng_a = 0x1357_9BDFu32;
        let mut rng_b = 0x1357_9BDFu32;
        villager_social_tick(&mut without, &world, &mut rng_a);
        villager_social_tick(&mut with, &world, &mut rng_b);
        assert_eq!(snap(&without), snap(&with), "mêmes décisions villageoises");
        assert_eq!(rng_a, rng_b, "même consommation RNG");
    }

    /// **Mesure reproductible** (`#[ignore]` : dépend de la machine) : coût du
    /// balayage des paires `TradeWithVillager` (48 villageois + 2 048 zombies)
    /// avant (tous les mobs) et après (liste d'indices villageois), et durée
    /// par tick de `villager_social_tick` sur cet ensemble.
    /// `cargo test --bin minecraft_rs --profile test bench_passes_sociales_index_villageois -- --ignored --nocapture --test-threads=1`
    #[test]
    #[ignore]
    fn bench_passes_sociales_index_villageois() {
        data();
        let world = flat_world();
        let mut rng = 0xABCD_1234u32;
        let mut mobs = Vec::new();
        for i in 0..48 {
            let mut m = spawn_villager(
                Profession::Farmer,
                Some("plains"),
                Vector3::new(2.0 + (i % 12) as f32, 65.0, 2.0 + (i / 12) as f32 * 2.0),
                &mut rng,
            );
            let state = m.villager.as_mut().unwrap();
            state.schedule = VillagerSchedule::Idle;
            state.activity = VillagerActivity::Idle;
            state.day_time = 500;
            state.game_time = 1_200;
            state.target = None;
            state.move_goal = VillagerMoveGoal::None;
            mobs.push(m);
        }
        for i in 0..2048 {
            mobs.push(Mob::new(
                MobKind::Zombie,
                Vector3::new(
                    1.0 + (i % 64) as f32 * 0.4,
                    65.0,
                    1.0 + (i / 64) as f32 * 0.4,
                ),
                &mut rng,
            ));
        }
        let rounds = 100usize;
        let mut acc = 0usize;
        let t = std::time::Instant::now();
        for _ in 0..rounds {
            for i in 0..mobs.len() {
                if !social_eligible(&mobs[i]) {
                    continue;
                }
                for j in (i + 1)..mobs.len() {
                    if !social_eligible(&mobs[j]) {
                        continue;
                    }
                    if (mobs[j].position - mobs[i].position).magnitude2() <= 64.0 {
                        acc += 1;
                    }
                }
            }
        }
        let old_ms = t.elapsed().as_secs_f64() * 1000.0 / rounds as f64;
        let t = std::time::Instant::now();
        for _ in 0..rounds {
            let villagers = villager_indices(&mobs);
            let eligible: Vec<usize> = villagers
                .iter()
                .copied()
                .filter(|&i| social_eligible(&mobs[i]))
                .collect();
            for (a, &i) in eligible.iter().enumerate() {
                for &j in &eligible[(a + 1)..] {
                    if (mobs[j].position - mobs[i].position).magnitude2() <= 64.0 {
                        acc += 1;
                    }
                }
            }
        }
        let new_ms = t.elapsed().as_secs_f64() * 1000.0 / rounds as f64;
        let t = std::time::Instant::now();
        for _ in 0..rounds {
            let mut r = 0x55AA_1234u32;
            villager_social_tick(&mut mobs, &world, &mut r);
        }
        let tick_ms = t.elapsed().as_secs_f64() * 1000.0 / rounds as f64;
        eprintln!(
            "[SOCIAL-INDEX] 48 villageois + 2048 zombies : balayage paires {old_ms:.4} ms → liste {new_ms:.4} ms (×{:.1}), passe complète {tick_ms:.4} ms/tick (acc={acc})",
            old_ms / new_ms.max(1e-9)
        );
        assert!(new_ms < old_ms);
    }
}
