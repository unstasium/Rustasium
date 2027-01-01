// world/block_entity/mod.rs - Block entities génériques (coffre, hopper,
// fourneau, panneau, tonneau, générateur, feu de camp), Minecraft 1.20.1.
//
// Vanilla conserve les `BlockEntity` d'un monde dans le `Level`, indexées par
// position. Ce moteur reprend le modèle : **un registre global par position**
// (`HashMap<(x,y,z), BlockEntity>`), alimenté par les blocs du monde.
// L'état d'un conteneur **ouvert** vit dans son `Container` (menu) et fait
// l'aller-retour avec le registre à l'ouverture/fermeture (`take`/`store`).
//
// Contenu :
//   · `BlockEntity` : enum des neuf types (`Chest`, `Hopper`, `Furnace`,
//     `Sign`, `Barrel`, `Spawner`, `Campfire`, `Dispenser`/`Dropper`) — le fourneau existant
//     (`container::furnace::FurnaceState`) y est **intégré** : ses anciennes
//     fonctions `take_state`/`store_state`/`tick_all`/… délèguent ici (une
//     seule table, un seul tick) ;
//   · `tick_all` (un pas de 20 Hz) et `tick_frame(dt)` (horloge 20 Hz bornée à
//     5 pas, partagée avec `container::furnace`) ;
//   · persistance : `export_all`/`import_all` échangent des
//     [`crate::saves::SavedBlockEntity`] avec `block_entities.json`
//     (`saves::write_block_entities`/`load_block_entities`) ;
//   · coffres/tonneaux : `ChestState` porte `ChestLidController` (lissage du
//     couvercle à 0,1/tick, événement `triggerEvent(1, count)`) et
//     `EnderChestBlockEntity` son état client/particules dans `ender_chest` ;
//   · coffres doubles : l'état du couple vit à la position **canonique** (la
//     plus à l'ouest) ; `take_chest`/`store_chest`/`drop_at` la résolvent ;
//   · coffres/tonneaux de **structures** : la table de butin posée au worldgen
//     (carte d'attente `pending_loot`, partagée) est transférée dans
//     `ChestState.loot_table` / `BarrelState.loot_table` à la première
//     ouverture puis tirée (`unpack_loot`, paresseux comme
//     `RandomizableContainerBlockEntity`) ; `to_saved` la persiste en index
//     stable dans `block_entities.json` ;
//   · panneaux droits/muraux (`sign`) et suspendus (`hanging_sign`,
//     `HangingSignBlockEntity`) : 4 lignes avant/arrière, couleur, glow et
//     cirage, édités par l'écran de saisie (`App::open_sign_editor`) — le
//     **rendu** du texte est dans `render/block_entity.rs` (données :
//     `app/frame.rs`, `sign::state_at`, `sign::is_hanging_sign_block`) ;
//   · générateurs (`spawner`) : `BaseSpawner` pose une vague dans l'état que
//     l'app retire (`drain_spawner_waves`) puis convertit en mobs
//     (`App::tick_block_entity_step`) ;
//   · feux de camp (`campfire`) : cuisson 600 ticks, items cuits accumulés dans
//     l'état et drainés par l'app (`drain_campfire_drops`) ;
//   · distributeurs/goutteurs (`dispenser`) : 9 slots, comportements d'items
//     (`DispenseItemBehavior`), déclenchés par la redstone
//     (`redstone::dispense` → `dispenser::dispense_from`) ; les items éjectés
//     sont drainés par l'app (`dispenser::take_dispensed_items`) ;
//   · bannières (`banner`) : couleur de base + `Patterns` repris de
//     `BlockEntityTag` à la pose, rendus couche par couche (le NBT de l'item
//     reste dans `ItemMeta`) ;
//   · TNT (`tnt`) : `PrimedTnt` amorcés (registre de module), servis par la
//     phase TNT de `world::tick` ; l'explosion (`explosion`) détruit les blocs,
//     collecte les drops (`explosion::take_explosion_drops`) et publie les
//     dégâts d'entités (`explosion::take_pending_entity_damage`) ;
//   · comparateurs : `container_signal_at` fournit la sortie analogique
//     Vanilla des conteneurs (`AbstractContainerMenu.getRedstoneSignalFromContainer`)
//     au noyau redstone (`redstone::ContainerSignal` sur `WorldRedstone`) ;
//   · bibliothèque sculptée (`chiseled_bookshelf`) : 6 slots d'un livre,
//     `last_interacted_slot`, propriétés de bloc `slot_N_occupied` et
//     comparateur `last + 1` (`ChiseledBookShelfBlockEntity`) ;
//   · pot décoré (`decorated_pot`) : quatre sherds `back`/`left`/`right`/
//     `front`, NBT `sherds` (`DecoratedPotBlockEntity`) ;
//   · blocs suspects (`brushable`) : `suspicious_sand`/`suspicious_gravel`,
//     compteurs de brossage, `dusted`, loot table `archaeology/*` en attente
//     et transformation en `sand`/`gravel` (`BrushableBlockEntity`) ;
//   · crânes et têtes (`skull`) : 7 types sol/muraux, `SkullOwner`,
//     `note_block_sound`, orientation, motif du Wither et animation cliente
//     dragon/piglin (`SkullBlockEntity.animation`, tick 20 Hz) ;
//   · juke-box (`jukebox`) : disque unique, lecture/minuterie, effets audio
//     différés, comparateur et transferts hopper ;
//   · cloche (`bell`) : attachement, balancement, résonance avec raiders
//     (`Glowing`) et rendu BER ;
//   · table d'enchantement (`enchanting_table`) : livre animé et nom ;
//   · bloc jigsaw (`jigsaw`) : `name`, `target`, `pool`, `final_state` et
//     `joint` (NBT, persistance native, import/export Java et templates) ;
//   · passerelles de l'End (`end_gateway`) : `EndGatewayState` dans la carte
//     du monde `World::end_gateways` (`age`, cooldown, `exitPortal`,
//     `exactTeleport`), persistée dans `block_entities.json`.

pub mod banner;
pub mod barrel;
pub mod bed;
pub mod beacon;
pub mod beehive;
pub mod bell;
pub mod brushable;
pub mod campfire;
pub mod chest;
pub mod comparator;
pub mod chiseled_bookshelf;
pub mod conduit;
pub mod decorated_pot;
pub mod dispenser;
pub mod enchanting_table;
pub mod end_gateway;
pub mod ender_chest;
pub mod explosion;
pub mod hopper;
pub mod jigsaw;
pub mod jukebox;
pub mod lectern;
pub mod markers;
pub mod pending_loot;
pub mod sculk_catalyst;
pub mod sculk_sensor;
pub mod sculk_shrieker;
pub mod shulker_box;
pub mod sign;
pub mod skull;
pub mod spawner;
pub mod structure;
pub mod tnt;

pub use crate::container::furnace::FurnaceState;
pub use banner::{BannerState, MAX_PATTERNS as BANNER_MAX_PATTERNS};
pub use bed::BedState;
pub use comparator::ComparatorState;
pub use markers::{DaylightDetectorState, EndPortalState};
pub use barrel::{BarrelState, BARREL_SLOTS};
pub use beacon::BeaconState;
pub use bell::BellState;
pub use brushable::BrushableState;
pub use campfire::{CampfireState, CAMPFIRE_COOK_TIME, CAMPFIRE_SLOTS};
pub use chest::{chest_block_id, ChestState, CHEST_SLOTS, DOUBLE_CHEST_SLOTS};
pub use chiseled_bookshelf::{ChiseledBookShelfState, SLOT_COUNT as BOOKSHELF_SLOTS};
pub use conduit::{ConduitState, CONDUIT_POWER_EFFECT};
pub use decorated_pot::Decorations as PotDecorations;
pub use dispenser::{DispenserState, DISPENSER_SLOTS};
pub use enchanting_table::EnchantingTableState;
pub use end_gateway::EndGatewayState;
pub use hopper::{HopperState, HOPPER_MOVE_SPEED, HOPPER_SLOTS};
pub use jigsaw::{JigsawJoint, JigsawState};
pub use jukebox::JukeboxState;
pub use lectern::LecternState;
pub use pending_loot::{
    clear_pending_chest_loot, pending_chest_loot, pending_chest_loot_count,
    pending_chest_loot_entry, pending_entries_in_chunk, set_pending_chest_loot,
    set_pending_chest_loot_with_seed, take_pending_chest_loot,
    take_pending_chest_loot_entry, PendingLoot,
};
pub use sign::{SignState, MAX_LINE_CHARS, SIGN_LINES};
pub use shulker_box::{LockCode, ShulkerBoxState, SHULKER_BOX_SLOTS};
pub use skull::SkullState;
pub use spawner::{SpawnWave, SpawnerState};
pub use structure::{StructureMode, StructureState};

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use crate::world::chunk::{CHUNK_SIZE_X, CHUNK_SIZE_Z};
use crate::world::world::{PosMap, PosSet};

use crate::inventory::ItemStack;
use crate::minecraft_data::ItemMeta;
use crate::saves::{SavedBlockEntity, SavedStack};

/// Position de bloc du moteur.
pub type Pos = (i32, i32, i32);

/// Type d'un block entity (pour l'élagage par le bloc du monde et la
/// persistance).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BlockEntityKind {
    Chest,
    Hopper,
    Furnace,
    Sign,
    /// Panneau suspendu (`HangingSignBlockEntity`, `minecraft:hanging_sign`) :
    /// même état `SignState` (champ `hanging = true`).
    HangingSign,
    Barrel,
    Spawner,
    Campfire,
    Dispenser,
    Dropper,
    Beacon,
    Conduit,
    Banner,
    Structure,
    /// Capteur sculk (`SculkSensorBlockEntity`) : `last_vibration_frequency`,
    /// compteurs de phase et vibration en cours.
    SculkSensor,
    /// Hurleur sculk (`SculkShriekerBlockEntity`) : `warning_level`, cooldown,
    /// compteur de hurlement et écoute des vibrations.
    SculkShrieker,
    /// Catalyseur sculk (`SculkCatalystBlockEntity`) : curseurs de propagation
    /// du `SculkSpreader` (aucun champ `bloom`, porté par l'état de bloc).
    SculkCatalyst,
    /// Bibliothèque sculptée (`ChiseledBookShelfBlockEntity`) : 6 livres.
    ChiseledBookShelf,
    /// Pot décoré (`DecoratedPotBlockEntity`) : quatre sherds.
    DecoratedPot,
    /// Bureau de lecture (`LecternBlockEntity`) : livre posé + page.
    Lectern,
    /// Boîte de shulker (`ShulkerBoxBlockEntity`) : 27 slots, table de butin,
    /// nom et animation de couvercle.
    ShulkerBox,
    /// Bloc suspect à brosser (`BrushableBlockEntity`) : compteurs de
    /// brossage, loot table en attente, item et `hit_direction`.
    Brushable,
    /// Crâne ou tête (`SkullBlockEntity`, type Java `minecraft:skull`) :
    /// profil `SkullOwner` et `note_block_sound`.
    Skull,
    /// Juke-box (`JukeboxBlockEntity`, `ContainerSingleItem`) : un disque et
    /// compteurs de lecture.
    Jukebox,
    /// Cloche (`BellBlockEntity`) : balancement et résonance.
    Bell,
    /// Table d'enchantement (`EnchantmentTableBlockEntity`) : livre animé et
    /// nom personnalisé.
    EnchantingTable,
    /// Bloc jigsaw (`JigsawBlockEntity`) : nom, cible, pool, état final et
    /// articulation.
    Jigsaw,
    /// Lit (`BedBlockEntity`) : couleur `DyeColor` (aucun champ NBT Vanilla).
    Bed,
    /// Comparateur (`ComparatorBlockEntity`) : `OutputSignal` (Int).
    Comparator,
    /// Détecteur de lumière du jour (`DaylightDetectorBlockEntity`) : marqueur
    /// sans champ persistant.
    DaylightDetector,
    /// Portail de l'End (`TheEndPortalBlockEntity`) : marqueur sans champ
    /// persistant (`shouldRenderFace` d'axe Y).
    EndPortal,
}

impl BlockEntityKind {
    /// Nombre de variantes de l'énumération (index dense du registre).
    pub const COUNT: usize = BlockEntityKind::EndPortal as usize + 1;

    /// Index dense `0..COUNT` pour les tables indexées par type.
    #[inline]
    pub fn index(self) -> usize {
        self as usize
    }

    /// Réciproque de [`Self::index`] (tables denses parcourues par index).
    #[inline]
    pub fn from_index(index: usize) -> Self {
        debug_assert!(index < Self::COUNT);
        // Sûr : l'énumération est sans champ et ses variantes couvrent
        // exactement `0..COUNT` dans l'ordre de déclaration.
        unsafe { std::mem::transmute::<u8, BlockEntityKind>(index as u8) }
    }

    /// Nom persisté (`block_entities.json`).
    pub fn name(self) -> &'static str {
        match self {
            BlockEntityKind::Chest => "chest",
            BlockEntityKind::Hopper => "hopper",
            BlockEntityKind::Furnace => "furnace",
            BlockEntityKind::Sign => "sign",
            BlockEntityKind::HangingSign => "hanging_sign",
            BlockEntityKind::Barrel => "barrel",
            BlockEntityKind::Spawner => "spawner",
            BlockEntityKind::Campfire => "campfire",
            BlockEntityKind::Dispenser => "dispenser",
            BlockEntityKind::Dropper => "dropper",
            BlockEntityKind::Beacon => "beacon",
            BlockEntityKind::Conduit => "conduit",
            BlockEntityKind::Banner => "banner",
            BlockEntityKind::Structure => "structure_block",
            BlockEntityKind::SculkSensor => "sculk_sensor",
            BlockEntityKind::SculkShrieker => "sculk_shrieker",
            BlockEntityKind::SculkCatalyst => "sculk_catalyst",
            BlockEntityKind::ChiseledBookShelf => "chiseled_bookshelf",
            BlockEntityKind::DecoratedPot => "decorated_pot",
            BlockEntityKind::Lectern => "lectern",
            BlockEntityKind::ShulkerBox => "shulker_box",
            BlockEntityKind::Brushable => "brushable_block",
            BlockEntityKind::Skull => "skull",
            BlockEntityKind::Jukebox => "jukebox",
            BlockEntityKind::Bell => "bell",
            BlockEntityKind::EnchantingTable => "enchanting_table",
            BlockEntityKind::Jigsaw => "jigsaw",
            BlockEntityKind::Bed => "bed",
            BlockEntityKind::Comparator => "comparator",
            BlockEntityKind::DaylightDetector => "daylight_detector",
            BlockEntityKind::EndPortal => "end_portal",
        }
    }

    /// Type depuis son nom persisté (`None` si inconnu → entrée ignorée).
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "chest" => Some(BlockEntityKind::Chest),
            "hopper" => Some(BlockEntityKind::Hopper),
            "furnace" => Some(BlockEntityKind::Furnace),
            "sign" => Some(BlockEntityKind::Sign),
            "hanging_sign" => Some(BlockEntityKind::HangingSign),
            "barrel" => Some(BlockEntityKind::Barrel),
            "spawner" => Some(BlockEntityKind::Spawner),
            "campfire" => Some(BlockEntityKind::Campfire),
            "dispenser" => Some(BlockEntityKind::Dispenser),
            "dropper" => Some(BlockEntityKind::Dropper),
            "beacon" => Some(BlockEntityKind::Beacon),
            "conduit" => Some(BlockEntityKind::Conduit),
            "banner" => Some(BlockEntityKind::Banner),
            "structure_block" => Some(BlockEntityKind::Structure),
            "sculk_sensor" => Some(BlockEntityKind::SculkSensor),
            "sculk_shrieker" => Some(BlockEntityKind::SculkShrieker),
            "sculk_catalyst" => Some(BlockEntityKind::SculkCatalyst),
            "chiseled_bookshelf" => Some(BlockEntityKind::ChiseledBookShelf),
            "decorated_pot" => Some(BlockEntityKind::DecoratedPot),
            "lectern" => Some(BlockEntityKind::Lectern),
            "shulker_box" => Some(BlockEntityKind::ShulkerBox),
            "brushable_block" => Some(BlockEntityKind::Brushable),
            "skull" => Some(BlockEntityKind::Skull),
            "jukebox" => Some(BlockEntityKind::Jukebox),
            "bell" => Some(BlockEntityKind::Bell),
            "enchanting_table" => Some(BlockEntityKind::EnchantingTable),
            "jigsaw" => Some(BlockEntityKind::Jigsaw),
            "bed" => Some(BlockEntityKind::Bed),
            "comparator" => Some(BlockEntityKind::Comparator),
            "daylight_detector" => Some(BlockEntityKind::DaylightDetector),
            "end_portal" => Some(BlockEntityKind::EndPortal),
            _ => None,
        }
    }

    /// Le bloc du monde à cette position correspond-il encore à ce type ?
    /// (élagage : le bloc a disparu ou a changé). Remplace l'ancien
    /// `block_id()` : le panneau couvre **toutes** les essences et le feu de
    /// camp deux blocs (`campfire`/`soul_campfire`), un id unique ne suffit
    /// plus.
    pub fn matches_block(self, id: u16) -> bool {
        match self {
            BlockEntityKind::Chest => chest::is_chest_block(id),
            BlockEntityKind::Hopper => hopper::is_hopper_block(id),
            BlockEntityKind::Furnace => crate::container::furnace::is_furnace_block(id),
            BlockEntityKind::Sign => sign::is_sign_block(id),
            BlockEntityKind::HangingSign => sign::is_hanging_sign_block(id),
            BlockEntityKind::Barrel => barrel::is_barrel_block(id),
            BlockEntityKind::Spawner => spawner::is_spawner_block(id),
            BlockEntityKind::Campfire => campfire::is_campfire_block(id),
            BlockEntityKind::Dispenser => dispenser::is_dispenser_block(id),
            BlockEntityKind::Dropper => dispenser::is_dropper_block(id),
            BlockEntityKind::Beacon => beacon::is_beacon_block(id),
            BlockEntityKind::Conduit => conduit::is_conduit_block(id),
            BlockEntityKind::Banner => banner::is_banner_block(id),
            BlockEntityKind::Structure => structure::StructureState::is_structure_block(id),
            BlockEntityKind::SculkSensor => sculk_sensor::is_any_sensor_block(id),
            BlockEntityKind::SculkShrieker => sculk_shrieker::is_shrieker_block(id),
            BlockEntityKind::SculkCatalyst => sculk_catalyst::is_catalyst_block(id),
            BlockEntityKind::ChiseledBookShelf => chiseled_bookshelf::is_block(id),
            BlockEntityKind::DecoratedPot => decorated_pot::is_block(id),
            BlockEntityKind::Lectern => lectern::is_block(id),
            BlockEntityKind::ShulkerBox => shulker_box::is_shulker_box_block(id),
            BlockEntityKind::Brushable => brushable::is_brushable_block(id),
            BlockEntityKind::Skull => skull::is_skull_block(id),
            BlockEntityKind::Jukebox => jukebox::is_jukebox_block(id),
            BlockEntityKind::Bell => bell::is_bell_block(id),
            BlockEntityKind::EnchantingTable => {
                enchanting_table::is_enchanting_table_block(id)
            }
            BlockEntityKind::Jigsaw => jigsaw::is_jigsaw_block(id),
            BlockEntityKind::Bed => bed::is_bed_block(id),
            BlockEntityKind::Comparator => comparator::is_comparator_block(id),
            BlockEntityKind::DaylightDetector => markers::is_daylight_detector_block(id),
            BlockEntityKind::EndPortal => markers::is_end_portal_block(id),
        }
    }

    /// Vrai si ce type a un `serverTick` (utilisé par les tests/diagnostics).
    pub fn has_server_tick(self) -> bool {
        matches!(
            self,
            BlockEntityKind::Hopper
                | BlockEntityKind::Furnace
                | BlockEntityKind::Spawner
                | BlockEntityKind::Campfire
                | BlockEntityKind::Beacon
                | BlockEntityKind::Conduit
                | BlockEntityKind::SculkSensor
                | BlockEntityKind::SculkShrieker
                | BlockEntityKind::SculkCatalyst
                | BlockEntityKind::ShulkerBox
                | BlockEntityKind::Jukebox
                | BlockEntityKind::Bell
        )
    }
}

/// Un block entity du monde, avec son état (slots + compteurs).
///
/// `Clone` et non `Copy` : `SignState` porte des `String` (lignes de texte) et
/// `SpawnerState` une vague en attente ; pas de `Eq` : une vague porte des
/// positions `f32`.
#[derive(Debug, Clone, PartialEq)]
pub enum BlockEntity {
    Chest(ChestState),
    Hopper(HopperState),
    Furnace(FurnaceState),
    Sign(SignState),
    Barrel(BarrelState),
    Spawner(SpawnerState),
    Campfire(CampfireState),
    /// Distributeur **ou** goutteur (`DispenserState.dropper` tranche).
    Dispenser(DispenserState),
    /// Balise (`BeaconBlockEntity`) : niveau de pyramide + effets choisis.
    Beacon(BeaconState),
    /// Conduit (`ConduitBlockEntity`) : structure, cible et compteurs.
    Conduit(ConduitState),
    /// Bannière (`BannerBlockEntity`) : couleur de base + motifs de l'item.
    Banner(BannerState),
    /// Bloc de structure (`StructureBlockEntity`) : mode, nom, offset/taille,
    /// rotation/miroir, metadata/auteur.
    Structure(StructureState),
    /// Capteur sculk / capteur calibré (`SculkSensorBlockEntity`).
    SculkSensor(sculk_sensor::SculkSensorState),
    /// Hurleur sculk (`SculkShriekerBlockEntity`).
    SculkShrieker(sculk_shrieker::SculkShriekerState),
    /// Catalyseur sculk (`SculkCatalystBlockEntity`) : spreader et curseurs.
    SculkCatalyst(sculk_catalyst::SculkCatalystState),
    /// Bibliothèque sculptée (`ChiseledBookShelfBlockEntity`).
    ChiseledBookShelf(ChiseledBookShelfState),
    /// Pot décoré (`DecoratedPotBlockEntity`) : quatre sherds.
    DecoratedPot(decorated_pot::Decorations),
    /// Bureau de lecture (`LecternBlockEntity`) : livre + page courante.
    Lectern(LecternState),
    /// Boîte de shulker (`ShulkerBoxBlockEntity`) : 27 slots + butin + nom +
    /// animation.
    ShulkerBox(ShulkerBoxState),
    /// Bloc suspect (`BrushableBlockEntity`) : brossage et loot en attente.
    Brushable(BrushableState),
    /// Crâne ou tête (`SkullBlockEntity`) : profil propriétaire et son de note.
    Skull(SkullState),
    /// Juke-box (`JukeboxBlockEntity`) : disque, lecture et compteurs.
    Jukebox(JukeboxState),
    /// Cloche (`BellBlockEntity`) : balancement et résonance.
    Bell(BellState),
    /// Table d'enchantement (`EnchantmentTableBlockEntity`).
    EnchantingTable(EnchantingTableState),
    /// Bloc jigsaw (`JigsawBlockEntity`).
    Jigsaw(JigsawState),
    /// Lit (`BedBlockEntity`).
    Bed(BedState),
    /// Comparateur (`ComparatorBlockEntity`).
    Comparator(ComparatorState),
    /// Détecteur de lumière du jour (`DaylightDetectorBlockEntity`).
    DaylightDetector(DaylightDetectorState),
    /// Portail de l'End (`TheEndPortalBlockEntity`).
    EndPortal(EndPortalState),
}

impl BlockEntity {
    pub fn kind(&self) -> BlockEntityKind {
        match self {
            BlockEntity::Chest(_) => BlockEntityKind::Chest,
            BlockEntity::Hopper(_) => BlockEntityKind::Hopper,
            BlockEntity::Furnace(_) => BlockEntityKind::Furnace,
            BlockEntity::Sign(s) => {
                if s.hanging {
                    BlockEntityKind::HangingSign
                } else {
                    BlockEntityKind::Sign
                }
            }
            BlockEntity::Barrel(_) => BlockEntityKind::Barrel,
            BlockEntity::Spawner(_) => BlockEntityKind::Spawner,
            BlockEntity::Campfire(_) => BlockEntityKind::Campfire,
            BlockEntity::Dispenser(d) => {
                if d.dropper {
                    BlockEntityKind::Dropper
                } else {
                    BlockEntityKind::Dispenser
                }
            }
            BlockEntity::Beacon(_) => BlockEntityKind::Beacon,
            BlockEntity::Conduit(_) => BlockEntityKind::Conduit,
            BlockEntity::Banner(_) => BlockEntityKind::Banner,
            BlockEntity::Structure(_) => BlockEntityKind::Structure,
            BlockEntity::SculkSensor(_) => BlockEntityKind::SculkSensor,
            BlockEntity::SculkShrieker(_) => BlockEntityKind::SculkShrieker,
            BlockEntity::SculkCatalyst(_) => BlockEntityKind::SculkCatalyst,
            BlockEntity::ChiseledBookShelf(_) => BlockEntityKind::ChiseledBookShelf,
            BlockEntity::DecoratedPot(_) => BlockEntityKind::DecoratedPot,
            BlockEntity::Lectern(_) => BlockEntityKind::Lectern,
            BlockEntity::ShulkerBox(_) => BlockEntityKind::ShulkerBox,
            BlockEntity::Brushable(_) => BlockEntityKind::Brushable,
            BlockEntity::Skull(_) => BlockEntityKind::Skull,
            BlockEntity::Jukebox(_) => BlockEntityKind::Jukebox,
            BlockEntity::Bell(_) => BlockEntityKind::Bell,
            BlockEntity::EnchantingTable(_) => BlockEntityKind::EnchantingTable,
            BlockEntity::Jigsaw(_) => BlockEntityKind::Jigsaw,
            BlockEntity::Bed(_) => BlockEntityKind::Bed,
            BlockEntity::Comparator(_) => BlockEntityKind::Comparator,
            BlockEntity::DaylightDetector(_) => BlockEntityKind::DaylightDetector,
            BlockEntity::EndPortal(_) => BlockEntityKind::EndPortal,
        }
    }

    /// Slots accessibles (27/54 pour un coffre, 5 pour un hopper, 3 pour un
    /// fourneau, 27 pour un tonneau, 4 pour un feu de camp, 9 pour un
    /// distributeur/goutteur ; aucun pour un panneau ou un générateur).
    pub fn slots(&self) -> &[ItemStack] {
        match self {
            BlockEntity::Chest(c) => &c.slots[..c.slot_count()],
            BlockEntity::Hopper(h) => &h.slots,
            BlockEntity::Furnace(f) => &f.slots,
            BlockEntity::Sign(_) => &[],
            BlockEntity::Barrel(b) => &b.slots,
            BlockEntity::Spawner(_) => &[],
            BlockEntity::Campfire(c) => &c.slots,
            BlockEntity::Dispenser(d) => &d.slots,
            BlockEntity::Beacon(_) => &[],
            BlockEntity::Conduit(_) => &[],
            BlockEntity::Banner(_) => &[],
            BlockEntity::Structure(_) => &[],
            BlockEntity::SculkSensor(_) => &[],
            BlockEntity::SculkShrieker(_) => &[],
            BlockEntity::SculkCatalyst(_) => &[],
            BlockEntity::ChiseledBookShelf(s) => &s.slots,
            BlockEntity::DecoratedPot(_) => &[],
            BlockEntity::Lectern(l) => std::slice::from_ref(&l.book),
            BlockEntity::ShulkerBox(s) => &s.slots,
            BlockEntity::Brushable(b) => std::slice::from_ref(&b.item),
            BlockEntity::Skull(_) => &[],
            BlockEntity::Jukebox(j) => std::slice::from_ref(&j.item),
            BlockEntity::Bell(_) => &[],
            BlockEntity::EnchantingTable(_) => &[],
            BlockEntity::Jigsaw(_) => &[],
            BlockEntity::Bed(_) => &[],
            BlockEntity::Comparator(_) => &[],
            BlockEntity::DaylightDetector(_) => &[],
            BlockEntity::EndPortal(_) => &[],
        }
    }

    pub fn slots_mut(&mut self) -> &mut [ItemStack] {
        match self {
            BlockEntity::Chest(c) => {
                let n = c.slot_count();
                &mut c.slots[..n]
            }
            BlockEntity::Hopper(h) => &mut h.slots,
            BlockEntity::Furnace(f) => &mut f.slots,
            BlockEntity::Sign(_) => &mut [],
            BlockEntity::Barrel(b) => &mut b.slots,
            BlockEntity::Spawner(_) => &mut [],
            BlockEntity::Campfire(c) => &mut c.slots,
            BlockEntity::Dispenser(d) => &mut d.slots,
            BlockEntity::Beacon(_) => &mut [],
            BlockEntity::Conduit(_) => &mut [],
            BlockEntity::Banner(_) => &mut [],
            BlockEntity::Structure(_) => &mut [],
            BlockEntity::SculkSensor(_) => &mut [],
            BlockEntity::SculkShrieker(_) => &mut [],
            BlockEntity::SculkCatalyst(_) => &mut [],
            BlockEntity::ChiseledBookShelf(s) => &mut s.slots,
            BlockEntity::DecoratedPot(_) => &mut [],
            BlockEntity::Lectern(l) => std::slice::from_mut(&mut l.book),
            BlockEntity::ShulkerBox(s) => &mut s.slots,
            BlockEntity::Brushable(b) => std::slice::from_mut(&mut b.item),
            BlockEntity::Skull(_) => &mut [],
            BlockEntity::Jukebox(j) => std::slice::from_mut(&mut j.item),
            BlockEntity::Bell(_) => &mut [],
            BlockEntity::EnchantingTable(_) => &mut [],
            BlockEntity::Jigsaw(_) => &mut [],
            BlockEntity::Bed(_) => &mut [],
            BlockEntity::Comparator(_) => &mut [],
            BlockEntity::DaylightDetector(_) => &mut [],
            BlockEntity::EndPortal(_) => &mut [],
        }
    }

    pub fn is_empty(&self) -> bool {
        self.slots().iter().all(|s| s.is_empty())
    }

    /// Un tick de 20 Hz, selon le type (`serverTick` Vanilla) :
    /// coffre/tonneau/panneau = aucun, hopper = `pushItemsTick`,
    /// fourneau = cuisson, générateur = `BaseSpawner.serverTick`,
    /// feu de camp = `cookTick`/`cooldownTick` selon `lit`.
    ///
    /// `neighbors` : les **autres** block entities du registre (le hopper y
    /// pousse/aspire) ; `self` n'y est pas.
    pub fn tick(&mut self, pos: Pos, neighbors: &mut PosMap<BlockEntity>) {
        self.tick_with_world(pos, neighbors, None);
    }

    /// Variante de [`Self::tick`] avec accès au monde : les hoppers peuvent
    /// pousser dans un **composteur** en dessous (bloc sans block entity).
    pub fn tick_with_world(
        &mut self,
        pos: Pos,
        neighbors: &mut PosMap<BlockEntity>,
        world: Option<&mut crate::world::world::World>,
    ) {
        self.tick_with_world_items(pos, neighbors, world, None);
    }

    /// Variante de [`Self::tick_with_world`] exposant aussi les entités item
    /// (aspiration par les hoppers, `HopperBlockEntity.suckInItems`).
    pub fn tick_with_world_items(
        &mut self,
        pos: Pos,
        neighbors: &mut PosMap<BlockEntity>,
        world: Option<&mut crate::world::world::World>,
        items: Option<&mut Vec<crate::entity::ItemEntity>>,
    ) {
        self.tick_with_world_items_carts(pos, neighbors, world, items, None);
    }

    /// Variante complète : entités item et wagonnets-conteneurs
    /// (`HopperBlockEntity.getContainerAt` → entité `Container` au-dessus).
    pub fn tick_with_world_items_carts(
        &mut self,
        pos: Pos,
        neighbors: &mut PosMap<BlockEntity>,
        mut world: Option<&mut crate::world::world::World>,
        items: Option<&mut Vec<crate::entity::ItemEntity>>,
        carts: Option<&mut Vec<crate::world::vehicle::Minecart>>,
    ) {
        match self {
            BlockEntity::Chest(c) => c.tick(),
            BlockEntity::Hopper(h) => {
                h.tick_with_world_items_carts(pos, neighbors, world, items, carts)
            }
            BlockEntity::Furnace(f) => f.tick(),
            BlockEntity::Sign(_) => {} // `SignBlockEntity.tick` : éditeur seulement
            BlockEntity::Barrel(b) => b.tick(),
            BlockEntity::Spawner(s) => {
                // Le spawner lit la position du joueur et l'aléa globaux
                // (contexte posé par l'app avant `tick_all`).
                let player = spawner::player_position();
                spawner::with_rng(|rng| s.tick(pos, player, rng));
            }
            BlockEntity::Campfire(c) => {
                let cooked = c.tick(pos);
                if cooked > 0 {
                    if let Some(w) = world.as_deref_mut() {
                        let state = w.get_state_world(pos.0, pos.1, pos.2);
                        // `GameEvent.Context.of(state)` : aucun sourceEntity,
                        // état du feu de camp affecté (sendBlockUpdated +
                        // gameEvent BLOCK_CHANGE dans `cookTick` Vanilla).
                        let center = [
                            pos.0 as f64 + 0.5,
                            pos.1 as f64 + 0.5,
                            pos.2 as f64 + 0.5,
                        ];
                        for _ in 0..cooked {
                            crate::world::game_event::emit(
                                w,
                                crate::world::game_event::GameEvent::BlockChange,
                                center,
                                crate::world::game_event::GameEventContext::new(
                                    false,
                                    Some(state),
                                ),
                            );
                        }
                    }
                }
            }
            BlockEntity::Dispenser(d) => d.tick(),
            // `BeaconBlockEntity.tick` a besoin du monde (pyramide, faisceau,
            // joueurs) : la partie monde est dans `App::tick_beacons` ; ici on
            // ne fait qu'avancer le compteur d'effets.
            BlockEntity::Beacon(b) => {
                if b.effect_timer > 0 {
                    b.effect_timer -= 1;
                }
            }
            // `ConduitBlockEntity.serverTick` a besoin du monde (structure,
            // joueurs, mobs) : la passe est dans `App::tick_conduits`, qui
            // avance aussi `tick_count`.
            BlockEntity::Conduit(_) => {}
            // `BannerBlockEntity` n'a pas de `serverTick`.
            BlockEntity::Banner(_) => {}
            // `StructureBlockEntity` n'a pas de `serverTick` (le mode SAVE/LOAD
            // est déclenché par `use` ou un front redstone).
            BlockEntity::Structure(_) => {}
            // Capteur/hurleur : le tick monde est dans `sculk_sensor` /
            // `sculk_shrieker` (il a besoin du `World`, pas du registre).
            BlockEntity::SculkSensor(_) => {}
            BlockEntity::SculkShrieker(_) => {}
            // Catalyseur : tick monde dans `sculk_catalyst::tick_world`.
            BlockEntity::SculkCatalyst(_) => {}
            // `ChiseledBookShelfBlockEntity`/`DecoratedPotBlockEntity` :
            // aucun `serverTick` en 1.20.1.
            BlockEntity::ChiseledBookShelf(_) => {}
            BlockEntity::DecoratedPot(_) => {}
            // `LecternBlockEntity` : aucun `serverTick` (l'impulsion `powered`
            // est un tick de **bloc** planifié par `world::block::lectern`).
            BlockEntity::Lectern(_) => {}
            BlockEntity::ShulkerBox(s) => {
                let events = s.tick();
                if let Some(world) = world {
                    let state = world.get_state_world(pos.0, pos.1, pos.2);
                    let block = crate::world::block::block_of_state(state);
                    if shulker_box::is_shulker_box_block(block) {
                        if events.move_collided {
                            let facing = crate::world::block::property(state, "facing")
                                .unwrap_or("up")
                                .to_string();
                            shulker_box::queue_collision_push(
                                pos,
                                &facing,
                                s.progress_old,
                                s.progress,
                            );
                        }
                        if events.neighbor_updates {
                            shulker_box::do_neighbor_updates(world, pos);
                        }
                    }
                }
            }
            // `BrushableBlockEntity` : aucun `serverTick` (brossage piloté par
            // le tick d'utilisation du pinceau + tick de bloc `checkReset`).
            BlockEntity::Brushable(_) => {}
            // `SkullBlockEntity` : aucun tick serveur 1.20.1 (l'animation
            // dragon/piglin est purement cliente, tickée par `skull::tick_animations`).
            BlockEntity::Skull(_) => {}
            // `JukeboxBlockEntity.playRecordTick` : fin de morceau et
            // événement de lecture toutes les 20 ticks.
            BlockEntity::Jukebox(j) => j.tick(),
            // `BellBlockEntity.tick` : partie animation (la résonance est
            // pilotée par `App::tick_bells`, qui voit les raiders).
            BlockEntity::Bell(b) => b.tick_animation(),
            // `EnchantmentTableBlockEntity` : ticker client uniquement
            // (`App::tick_enchanting_tables` a la position du joueur).
            BlockEntity::EnchantingTable(_) => {}
            // `JigsawBlockEntity` : aucun `serverTick` en 1.20.1.
            BlockEntity::Jigsaw(_) => {}
            // `BedBlockEntity`/`ComparatorBlockEntity`/
            // `DaylightDetectorBlockEntity`/`TheEndPortalBlockEntity` : aucun
            // `serverTick` en 1.20.1 (le comparateur est piloté par les ticks
            // de bloc redstone).
            BlockEntity::Bed(_) => {}
            BlockEntity::Comparator(_) => {}
            BlockEntity::DaylightDetector(_) => {}
            BlockEntity::EndPortal(_) => {}
        }
    }

    /// Vide tous les slots et retourne les piles non vides (drop du contenu).
    pub fn drain(&mut self) -> Vec<ItemStack> {
        match self {
            BlockEntity::Chest(c) => c.drain(),
            BlockEntity::Hopper(h) => drain_slots(&mut h.slots),
            BlockEntity::Furnace(f) => drain_slots(&mut f.slots),
            BlockEntity::Sign(_) => Vec::new(),
            BlockEntity::Barrel(b) => b.drain(),
            BlockEntity::Spawner(_) => Vec::new(),
            BlockEntity::Campfire(c) => c.drain(),
            BlockEntity::Dispenser(d) => d.drain(),
            BlockEntity::Beacon(_) => Vec::new(),
            BlockEntity::Conduit(_) => Vec::new(),
            BlockEntity::Banner(_) => Vec::new(),
            BlockEntity::Structure(_) => Vec::new(),
            BlockEntity::SculkSensor(_) => Vec::new(),
            BlockEntity::SculkShrieker(_) => Vec::new(),
            BlockEntity::SculkCatalyst(_) => Vec::new(),
            BlockEntity::ChiseledBookShelf(s) => s.drain(),
            BlockEntity::DecoratedPot(_) => Vec::new(),
            // `LecternBlock.onRemove` : le livre posé tombe (la pile et ses
            // métadonnées sont récupérées par l'appelant avant `drop_at`).
            BlockEntity::Lectern(l) => {
                if l.book.is_empty() {
                    l.clear();
                    Vec::new()
                } else {
                    let book = std::mem::replace(&mut l.book, ItemStack::EMPTY);
                    l.meta = None;
                    l.page = 0;
                    vec![book]
                }
            }
            BlockEntity::ShulkerBox(s) => s.drain(),
            // Le contenu en attente d'un bloc suspect ne tombe **pas** à la
            // casse (seul `drop_content` au 10e brossage le lâche).
            BlockEntity::Brushable(_) => Vec::new(),
            BlockEntity::Skull(_) => Vec::new(),
            BlockEntity::Jukebox(j) => match j.take_record() {
                Some((item, _)) => vec![item],
                None => Vec::new(),
            },
            BlockEntity::Bell(_) => Vec::new(),
            BlockEntity::EnchantingTable(_) => Vec::new(),
            BlockEntity::Jigsaw(_) => Vec::new(),
            BlockEntity::Bed(_) => Vec::new(),
            BlockEntity::Comparator(_) => Vec::new(),
            BlockEntity::DaylightDetector(_) => Vec::new(),
            BlockEntity::EndPortal(_) => Vec::new(),
        }
    }

    /// Vide tous les slots et retourne les piles avec leurs métadonnées
    /// latérales (`container::take_block_entity_meta(pos)`), pour la casse et
    /// les explosions (`Block.popResource` conserve le NBT des piles).
    pub fn drain_with_meta(&mut self, pos: Pos) -> Vec<(ItemStack, Option<ItemMeta>)> {
        let mut metas = crate::container::take_block_entity_meta(pos).unwrap_or_default();
        match self {
            BlockEntity::Chest(c) => {
                let n = c.slot_count();
                drain_slots_with_meta(&mut c.slots[..n], &mut metas)
            }
            BlockEntity::Hopper(h) => drain_slots_with_meta(&mut h.slots, &mut metas),
            BlockEntity::Furnace(f) => drain_slots_with_meta(&mut f.slots, &mut metas),
            BlockEntity::Barrel(b) => drain_slots_with_meta(&mut b.slots, &mut metas),
            BlockEntity::Dispenser(d) => drain_slots_with_meta(&mut d.slots, &mut metas),
            BlockEntity::ShulkerBox(s) => drain_slots_with_meta(&mut s.slots, &mut metas),
            BlockEntity::ChiseledBookShelf(s) => drain_slots_with_meta(&mut s.slots, &mut metas),
            BlockEntity::Campfire(c) => c.drain().into_iter().map(|s| (s, None)).collect(),
            BlockEntity::Lectern(l) => {
                let meta = l.meta.take();
                if l.book.is_empty() {
                    l.clear();
                    Vec::new()
                } else {
                    let book = std::mem::replace(&mut l.book, ItemStack::EMPTY);
                    l.page = 0;
                    vec![(book, meta)]
                }
            }
            _ => self.drain().into_iter().map(|s| (s, None)).collect(),
        }
    }

    /// Sérialise l'état (`block_entities.json`).
    pub fn to_saved(&self, pos: Pos) -> SavedBlockEntity {
        let mut data: HashMap<String, i64> = HashMap::new();
        let mut extra: HashMap<String, serde_json::Value> = HashMap::new();
        let mut metas: Vec<Option<crate::saves::SavedItemMeta>> = Vec::new();
        let slots = match self {
            BlockEntity::Chest(c) => {
                data.insert("double".to_string(), c.double as i64);
                // Table de butin en attente : index stable
                // (`minecraft_data::loot::table_name` pour décoder).
                if let Some(index) = c.loot_table {
                    data.insert("loot_table".to_string(), index as i64);
                }
                if c.loot_table_seed != 0 {
                    data.insert("loot_table_seed".to_string(), c.loot_table_seed);
                }
                slots_to_saved(&c.slots)
            }
            BlockEntity::Hopper(h) => {
                data.insert("cooldown".to_string(), h.cooldown as i64);
                data.insert("powered".to_string(), h.powered as i64);
                slots_to_saved(&h.slots)
            }
            BlockEntity::Furnace(f) => {
                // Variante persistée (`furnace` / `smoker` / `blast_furnace`) :
                // le kind d'entrée reste `"furnace"` (une seule table de block
                // entities de fourneau, rétro-compatible avec les sauvegardes).
                data.insert("furnace_kind".to_string(), f.kind.index());
                data.insert("lit_time".to_string(), f.lit_time as i64);
                data.insert("lit_duration".to_string(), f.lit_duration as i64);
                data.insert("cooking_progress".to_string(), f.cooking_progress as i64);
                data.insert(
                    "cooking_total_time".to_string(),
                    f.cooking_total_time as i64,
                );
                data.insert("stored_xp_milli".to_string(), f.stored_xp_milli as i64);
                slots_to_saved(&f.slots)
            }
            BlockEntity::Sign(s) => {
                sign::save_text(s, &mut data);
                sign::save_clicks(s, &mut extra);
                Vec::new()
            }
            BlockEntity::Barrel(b) => {
                if let Some(index) = b.loot_table {
                    data.insert("loot_table".to_string(), index as i64);
                }
                if b.loot_table_seed != 0 {
                    data.insert("loot_table_seed".to_string(), b.loot_table_seed);
                }
                slots_to_saved(&b.slots)
            }
            BlockEntity::Spawner(s) => {
                spawner::save_data(s, &mut data);
                Vec::new()
            }
            BlockEntity::Campfire(c) => {
                campfire::save_data(c, &mut data);
                slots_to_saved(&c.slots)
            }
            BlockEntity::Dispenser(d) => {
                if let Some(index) = d.loot_table {
                    data.insert("loot_table".to_string(), index as i64);
                }
                if d.loot_table_seed != 0 {
                    data.insert("loot_table_seed".to_string(), d.loot_table_seed);
                }
                slots_to_saved(&d.slots)
            }
            BlockEntity::Beacon(b) => {
                beacon::save_data(b, &mut data);
                Vec::new()
            }
            BlockEntity::Conduit(c) => {
                conduit::save_data(c, &mut data);
                Vec::new()
            }
            BlockEntity::Banner(b) => {
                b.save_data(&mut data, &mut extra);
                Vec::new()
            }
            BlockEntity::Structure(s) => {
                s.save_data(&mut data, &mut extra);
                Vec::new()
            }
            BlockEntity::SculkSensor(s) => {
                s.save_data(&mut data);
                Vec::new()
            }
            BlockEntity::SculkShrieker(s) => {
                s.save_data(&mut data);
                Vec::new()
            }
            BlockEntity::SculkCatalyst(s) => {
                s.save_data(&mut data, &mut extra);
                Vec::new()
            }
            BlockEntity::ChiseledBookShelf(s) => {
                s.save_data(&mut data);
                slots_to_saved(&s.slots)
            }
            BlockEntity::DecoratedPot(p) => {
                extra.insert(
                    decorated_pot::TAG_SHERDS.to_string(),
                    p.to_saved_extra(),
                );
                Vec::new()
            }
            // Bureau de lecture : livre dans le slot 0 + page dans `data` ;
            // les métadonnées du livre (pages, titre, auteur…) sont écrites
            // dans `metas[0]` depuis l'état lui-même (la table latérale n'est
            // pas utilisée pour ce type).
            BlockEntity::Lectern(l) => {
                data.insert("page".to_string(), l.page as i64);
                let raw = raw_item_meta_at(pos, 0);
                let entries = vec![SavedStack::from_stack_with_meta(
                    l.book,
                    l.meta.as_ref(),
                    raw.as_ref(),
                )];
                if let Some(meta) = entries
                    .first()
                    .and_then(|entry| entry.as_ref())
                    .and_then(|stack| stack.meta.clone())
                {
                    metas = vec![Some(meta)];
                }
                entries
            }
            BlockEntity::ShulkerBox(s) => {
                if let Some(index) = s.loot_table {
                    data.insert("loot_table".to_string(), index as i64);
                }
                if s.loot_table_seed != 0 {
                    data.insert("loot_table_seed".to_string(), s.loot_table_seed);
                }
                if let Some(name) = &s.custom_name {
                    extra.insert(
                        "custom_name".to_string(),
                        serde_json::Value::String(name.clone()),
                    );
                }
                slots_to_saved(&s.slots)
            }
            BlockEntity::Brushable(b) => {
                data.insert("brush_count".to_string(), b.brush_count as i64);
                data.insert(
                    "brush_count_resets_at_tick".to_string(),
                    b.brush_count_resets_at_tick,
                );
                data.insert(
                    "cooldown_ends_at_tick".to_string(),
                    b.cooldown_ends_at_tick,
                );
                if let Some(direction) = b.hit_direction {
                    data.insert(
                        "hit_direction".to_string(),
                        brushable::direction_ordinal(direction) as i64,
                    );
                }
                if let Some(table) = &b.loot_table {
                    extra.insert(
                        "loot_table".to_string(),
                        serde_json::Value::String(table.clone()),
                    );
                    data.insert("loot_table_seed".to_string(), b.loot_table_seed);
                }
                let raw = raw_item_meta_at(pos, 0);
                let entries = vec![SavedStack::from_stack_with_meta(
                    b.item,
                    b.item_meta.as_ref(),
                    raw.as_ref(),
                )];
                if let Some(meta) = entries
                    .first()
                    .and_then(|entry| entry.as_ref())
                    .and_then(|stack| stack.meta.clone())
                {
                    metas = vec![Some(meta)];
                }
                entries
            }
            BlockEntity::Skull(s) => {
                if let Some(owner) = &s.owner {
                    extra.insert(
                        "skull_owner".to_string(),
                        serde_json::Value::String(crate::minecraft_data::tag_to_hex(owner)),
                    );
                }
                if let Some(sound) = &s.note_block_sound {
                    extra.insert(
                        "note_block_sound".to_string(),
                        serde_json::Value::String(sound.clone()),
                    );
                }
                Vec::new()
            }
            BlockEntity::Jukebox(j) => {
                j.save_data(&mut data);
                let raw = raw_item_meta_at(pos, 0);
                let entries = vec![SavedStack::from_stack_with_meta(
                    j.item,
                    j.meta.as_ref(),
                    raw.as_ref(),
                )];
                if let Some(meta) = entries
                    .first()
                    .and_then(|entry| entry.as_ref())
                    .and_then(|stack| stack.meta.clone())
                {
                    metas = vec![Some(meta)];
                }
                entries
            }
            BlockEntity::Bell(_) => Vec::new(),
            BlockEntity::EnchantingTable(e) => {
                e.save_data(&mut extra);
                Vec::new()
            }
            BlockEntity::Jigsaw(j) => {
                j.save_data(&mut extra);
                Vec::new()
            }
            BlockEntity::Bed(b) => {
                b.save_data(&mut data);
                Vec::new()
            }
            BlockEntity::Comparator(c) => {
                c.save_data(&mut data);
                Vec::new()
            }
            BlockEntity::DaylightDetector(_) => Vec::new(),
            BlockEntity::EndPortal(_) => Vec::new(),
        };
        let mut saved = SavedBlockEntity {
            pos: [pos.0 as i64, pos.1 as i64, pos.2 as i64],
            kind: self.kind().name().to_string(),
            slots,
            data,
            metas,
            extra,
        };
        // `BaseContainerBlockEntity.lockKey` : `ShulkerBoxState.lock` pour la
        // boîte de shulker, table latérale pour les autres conteneurs.
        if let Some(lock) = lock_code_of_be(pos, self) {
            saved.extra.insert(
                "lock_key".to_string(),
                serde_json::Value::String(lock.key.clone()),
            );
        }
        saved
    }
}

// ─────────────────────── Accesseurs de rendu (lecture seule) ────────────────
//
// `ChestLidController` est porté par `ChestState` (`ChestBlockEntity` :
// `chestLidController` + `openersCounter`), avancé par `ChestState::tick` à
// 20 Hz et lu par le rendu via `lid_open_at(partial)`.
impl ChestState {
    /// Ouverture courante du couvercle (`ChestLidController.openness`, 0..1).
    pub fn lid_open(&self) -> f32 {
        self.lid.openness
    }
}

// `SignText` Vanilla porte `color` et `has_glowing_text` par face ; le moteur
// les stocke désormais dans `SignState` (persistés dans `block_entities.json`
// et lus/écrits dans le NBT Anvil). Ces accesseurs sont **lecture seule** pour
// le rendu (`SignRenderer`).
impl SignState {
    /// Couleur du texte **avant** (`front_text.color`).
    pub fn text_color(&self) -> [f32; 4] {
        sign::color_rgba(&self.front_color)
    }

    /// Texte lumineux **avant** (`front_text.has_glowing_text`).
    pub fn is_glowing(&self) -> bool {
        self.front_glowing
    }

    /// Couleur du texte **arrière** (`back_text.color`).
    pub fn back_text_color(&self) -> [f32; 4] {
        sign::color_rgba(&self.back_color)
    }

    /// Texte lumineux **arrière** (`back_text.has_glowing_text`).
    pub fn is_back_glowing(&self) -> bool {
        self.back_glowing
    }

    /// Nom Vanilla de la couleur avant (`black`, `red`…).
    pub fn front_color_name(&self) -> &str {
        &self.front_color
    }

    /// Nom Vanilla de la couleur arrière.
    pub fn back_color_name(&self) -> &str {
        &self.back_color
    }
}

/// Ouverture du couvercle d'un coffre au registre (`None` si aucun coffre à
/// cette position). Accesseur de rendu, lecture seule.
pub fn chest_lid_open(pos: Pos) -> Option<f32> {
    match get(pos) {
        Some(BlockEntity::Chest(c)) => Some(c.lid_open()),
        _ => None,
    }
}

/// Désérialise une entrée (`None` si le type est inconnu, la position hors
/// bornes i32, ou les slots illisibles — jamais d'erreur bloquante).
pub fn from_saved(saved: &SavedBlockEntity) -> Option<(Pos, BlockEntity)> {
    let kind = BlockEntityKind::from_name(&saved.kind)?;
    let pos = (
        i32::try_from(saved.pos[0]).ok()?,
        i32::try_from(saved.pos[1]).ok()?,
        i32::try_from(saved.pos[2]).ok()?,
    );
    let counter = |key: &str, default: i64| saved.data.get(key).copied().unwrap_or(default) as i32;
    // Index de table validé contre le registre chargé : un index orphelin
    // (données d'une autre version) est ignoré.
    let loot_table = saved
        .data
        .get("loot_table")
        .and_then(|&v| u16::try_from(v).ok())
        .filter(|&i| crate::minecraft_data::loot::table_name(i).is_some());
    let loot_table_seed = saved.data.get("loot_table_seed").copied().unwrap_or(0);
    let be = match kind {
        BlockEntityKind::Chest => {
            let mut c = ChestState::single();
            c.double = counter("double", 0) != 0;
            c.loot_table = loot_table;
            c.loot_table_seed = if c.loot_table.is_some() { loot_table_seed } else { 0 };
            apply_saved_slots(&mut c.slots, &saved.slots);
            BlockEntity::Chest(c)
        }
        BlockEntityKind::Hopper => {
            let mut h = HopperState::default();
            apply_saved_slots(&mut h.slots, &saved.slots);
            h.cooldown = counter("cooldown", 0);
            h.powered = counter("powered", 0) != 0;
            BlockEntity::Hopper(h)
        }
        BlockEntityKind::Furnace => {
            let kind = saved
                .data
                .get("furnace_kind")
                .and_then(|&v| crate::container::furnace::FurnaceKind::from_index(v))
                .unwrap_or_default();
            let mut f = FurnaceState::new(kind);
            apply_saved_slots(&mut f.slots, &saved.slots);
            f.lit_time = counter("lit_time", 0);
            f.lit_duration = counter("lit_duration", 0);
            f.cooking_progress = counter("cooking_progress", 0);
            f.cooking_total_time = counter("cooking_total_time", kind.default_cook_time() as i64);
            f.stored_xp_milli = saved
                .data
                .get("stored_xp_milli")
                .and_then(|&v| u32::try_from(v).ok())
                .unwrap_or(0);
            BlockEntity::Furnace(f)
        }
        BlockEntityKind::Sign => {
            let mut state = sign::load_text(&saved.data);
            sign::load_clicks(&mut state, &saved.extra);
            BlockEntity::Sign(state)
        }
        BlockEntityKind::HangingSign => {
            let mut state = sign::load_text(&saved.data);
            state.hanging = true;
            sign::load_clicks(&mut state, &saved.extra);
            BlockEntity::Sign(state)
        }
        BlockEntityKind::Barrel => {
            let mut b = BarrelState::single();
            b.loot_table = loot_table;
            b.loot_table_seed = if b.loot_table.is_some() { loot_table_seed } else { 0 };
            apply_saved_slots(&mut b.slots, &saved.slots);
            BlockEntity::Barrel(b)
        }
        BlockEntityKind::Spawner => BlockEntity::Spawner(spawner::load_data(&saved.data)),
        BlockEntityKind::Campfire => {
            let mut c = campfire::load_data(&saved.data);
            apply_saved_slots(&mut c.slots, &saved.slots);
            BlockEntity::Campfire(c)
        }
        BlockEntityKind::Dispenser | BlockEntityKind::Dropper => {
            let mut d = DispenserState::new(kind == BlockEntityKind::Dropper);
            d.loot_table = loot_table;
            d.loot_table_seed = if d.loot_table.is_some() { loot_table_seed } else { 0 };
            apply_saved_slots(&mut d.slots, &saved.slots);
            BlockEntity::Dispenser(d)
        }
        BlockEntityKind::Beacon => BlockEntity::Beacon(beacon::load_data(&saved.data)),
        BlockEntityKind::Conduit => BlockEntity::Conduit(conduit::load_data(&saved.data)),
        BlockEntityKind::Banner => {
            BlockEntity::Banner(banner::BannerState::load_data(&saved.data, &saved.extra))
        }
        BlockEntityKind::Structure => {
            BlockEntity::Structure(structure::StructureState::load_data(
                &saved.data,
                &saved.extra,
            ))
        }
        BlockEntityKind::SculkSensor => {
            BlockEntity::SculkSensor(sculk_sensor::SculkSensorState::load_data(&saved.data))
        }
        BlockEntityKind::SculkShrieker => {
            BlockEntity::SculkShrieker(sculk_shrieker::SculkShriekerState::load_data(&saved.data))
        }
        BlockEntityKind::SculkCatalyst => {
            BlockEntity::SculkCatalyst(sculk_catalyst::SculkCatalystState::load_data(
                &saved.data,
                &saved.extra,
            ))
        }
        BlockEntityKind::ChiseledBookShelf => {
            let mut s = ChiseledBookShelfState::new();
            apply_saved_slots(&mut s.slots, &saved.slots);
            s.last_interacted_slot = ChiseledBookShelfState::last_interacted_from(&saved.data);
            BlockEntity::ChiseledBookShelf(s)
        }
        BlockEntityKind::DecoratedPot => {
            BlockEntity::DecoratedPot(decorated_pot::Decorations::from_saved_extra(&saved.extra))
        }
        BlockEntityKind::Lectern => {
            let mut state = LecternState::new();
            apply_saved_slots(std::slice::from_mut(&mut state.book), &saved.slots);
            if state.book.is_empty() {
                state.clear();
            } else {
                state.meta = saved
                    .effective_meta_at(0)
                    .map(|m| m.to_meta());
                state.page = counter("page", 0);
                // `LecternBlockEntity.load` : `Mth.clamp(Page, 0, pageCount - 1)`.
                state.page = state.clamp_page(state.page);
            }
            BlockEntity::Lectern(state)
        }
        BlockEntityKind::ShulkerBox => {
            let mut state = ShulkerBoxState::new();
            state.loot_table = loot_table;
            state.loot_table_seed = if state.loot_table.is_some() { loot_table_seed } else { 0 };
            state.custom_name = saved
                .extra
                .get("custom_name")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            state.lock = saved
                .extra
                .get("lock_key")
                .and_then(|v| v.as_str())
                .map(shulker_box::LockCode::new)
                .unwrap_or_else(shulker_box::LockCode::no_lock);
            apply_saved_slots(&mut state.slots, &saved.slots);
            BlockEntity::ShulkerBox(state)
        }
        BlockEntityKind::Brushable => {
            let mut state = BrushableState::new();
            state.brush_count = counter("brush_count", 0);
            state.brush_count_resets_at_tick = saved
                .data
                .get("brush_count_resets_at_tick")
                .copied()
                .unwrap_or(0);
            state.cooldown_ends_at_tick =
                saved.data.get("cooldown_ends_at_tick").copied().unwrap_or(0);
            state.hit_direction = saved
                .data
                .get("hit_direction")
                .and_then(|&v| u8::try_from(v).ok())
                .and_then(brushable::direction_from_ordinal);
            state.loot_table = saved
                .extra
                .get("loot_table")
                .and_then(|v| v.as_str())
                .map(brushable::normalize_loot_table);
            state.loot_table_seed = saved.data.get("loot_table_seed").copied().unwrap_or(0);
            apply_saved_slots(std::slice::from_mut(&mut state.item), &saved.slots);
            if state.item.is_empty() {
                state.item_meta = None;
            } else {
                state.item_meta = saved
                    .effective_meta_at(0)
                    .map(|m| m.to_meta());
            }
            BlockEntity::Brushable(state)
        }
        BlockEntityKind::Skull => {
            let mut state = SkullState::new();
            state.owner = saved
                .extra
                .get("skull_owner")
                .and_then(|v| v.as_str())
                .and_then(crate::minecraft_data::hex_to_tag)
                .filter(|tag| matches!(tag, mc_anvil::nbt::Tag::Compound(_)));
            state.note_block_sound = saved
                .extra
                .get("note_block_sound")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            BlockEntity::Skull(state)
        }
        BlockEntityKind::Jukebox => {
            let mut state = JukeboxState::new();
            apply_saved_slots(std::slice::from_mut(&mut state.item), &saved.slots);
            if state.item.is_empty() {
                state.item = ItemStack::EMPTY;
            } else {
                state.item.count = 1;
            }
            state.meta = if state.item.is_empty() {
                None
            } else {
                saved
                    .effective_meta_at(0)
                    .map(|m| m.to_meta())
            };
            state.load_data(&saved.data);
            BlockEntity::Jukebox(state)
        }
        BlockEntityKind::Bell => BlockEntity::Bell(BellState::new()),
        BlockEntityKind::EnchantingTable => BlockEntity::EnchantingTable(
            EnchantingTableState::load_data(&saved.extra),
        ),
        BlockEntityKind::Jigsaw => {
            BlockEntity::Jigsaw(JigsawState::load_data(&saved.extra))
        }
        BlockEntityKind::Bed => BlockEntity::Bed(BedState::load_data(&saved.data)),
        BlockEntityKind::Comparator => {
            BlockEntity::Comparator(ComparatorState::load_data(&saved.data))
        }
        BlockEntityKind::DaylightDetector => {
            BlockEntity::DaylightDetector(DaylightDetectorState::new())
        }
        BlockEntityKind::EndPortal => BlockEntity::EndPortal(EndPortalState::new()),
    };
    let mut be = be;
    // Verrou `Lock` : `ShulkerBoxState.lock` est relu par sa branche ; les
    // autres conteneurs le rangent dans la table latérale par position.
    clear_lock_code(pos);
    if !matches!(be, BlockEntity::ShulkerBox(_)) {
        store_lock_key(
            pos,
            saved.extra.get("lock_key").and_then(|v| v.as_str()),
        );
    }
    // Durabilité : `slots[i].damage` prioritaire, sinon métadonnée inline
    // (`slots[i].meta`), sinon ancienne table `saved.metas[i]`.
    for (i, slot) in be.slots_mut().iter_mut().enumerate() {
        if slot.is_empty() {
            continue;
        }
        if let Some(damage) = saved.inline_stack(i).and_then(|s| s.damage) {
            slot.damage = damage;
        } else if let Some(meta) = saved.effective_meta_at(i) {
            let damage = meta.to_meta().damage.clamp(0, u16::MAX as i32) as u16;
            if damage != 0 {
                slot.damage = damage;
            }
        }
    }
    Some((pos, be))
}

// ─────────────────────────── Sérialisation des slots ─────────────────────────

/// Slots → entrées de sauvegarde (`None` = slot vide ; l'index du tableau est
/// l'index du slot). La durabilité est reprise dans `SavedStack.damage` ; les
/// métadonnées (`meta`) sont jointes par `export_all` depuis la table latérale.
fn slots_to_saved(slots: &[ItemStack]) -> Vec<Option<SavedStack>> {
    slots.iter().map(|s| SavedStack::from_stack(*s)).collect()
}

/// Entrées de sauvegarde → slots (slots absents/vides = `EMPTY`). La
/// durabilité (`damage` inline ou via `meta`) et les métadonnées inline sont
/// déjà portées par [`SavedStack::to_stack`].
fn apply_saved_slots(slots: &mut [ItemStack], saved: &[Option<SavedStack>]) {
    for (i, slot) in slots.iter_mut().enumerate() {
        *slot = match saved.get(i).and_then(|s| s.as_ref()) {
            Some(s) if s.count > 0 => s.to_stack(),
            _ => ItemStack::EMPTY,
        };
    }
}

/// Vide une tranche de slots en associant chaque pile à ses métadonnées
/// latérales (`metas` de même longueur, vidée au passage).
fn drain_slots_with_meta(
    slots: &mut [ItemStack],
    metas: &mut Vec<Option<ItemMeta>>,
) -> Vec<(ItemStack, Option<ItemMeta>)> {
    let mut out = Vec::new();
    for (i, slot) in slots.iter_mut().enumerate() {
        if !slot.is_empty() {
            let meta = metas.get_mut(i).and_then(|m| m.take());
            out.push((*slot, meta));
            *slot = ItemStack::EMPTY;
        }
    }
    out
}

/// Vide une tranche de slots et retourne les piles non vides.
fn drain_slots(slots: &mut [ItemStack]) -> Vec<ItemStack> {
    let mut out = Vec::new();
    for slot in slots.iter_mut() {
        if !slot.is_empty() {
            out.push(*slot);
            *slot = ItemStack::EMPTY;
        }
    }
    out
}

// ─────────────────── Sortie analogique des conteneurs (comparateurs) ─────────

/// `AbstractContainerMenu.getRedstoneSignalFromContainer` : signal 0-15 d'un
/// conteneur selon son remplissage — `floor(remplissage × 14) + (non vide ? 1 : 0)`,
/// chaque pile comptant `count / min(64, taille de pile)`.
pub(crate) fn signal_from_slots(slots: &[ItemStack]) -> u8 {
    if slots.is_empty() {
        return 0;
    }
    let mut fill = 0.0f32;
    let mut non_empty = 0u32;
    for stack in slots {
        if stack.is_empty() {
            continue;
        }
        let max = stack.max_stack().min(crate::inventory::MAX_STACK) as f32;
        if max <= 0.0 {
            continue;
        }
        fill += stack.count as f32 / max;
        non_empty += 1;
    }
    fill /= slots.len() as f32;
    let signal = (fill * 14.0).floor() as i32 + if non_empty > 0 { 1 } else { 0 };
    signal.clamp(0, 15) as u8
}

/// Compagnon d'un coffre à `pos` (voisin sur l'axe X) — même résolution que
/// `App::chest_partner`.
fn chest_partner_at(world: &crate::world::world::World, pos: Pos) -> Option<Pos> {
    for dx in [-1i32, 1] {
        let n = (pos.0 + dx, pos.1, pos.2);
        if chest::is_chest_block(world.get_block_world(n.0, n.1, n.2)) {
            return Some(n);
        }
    }
    None
}

/// Sortie analogique du conteneur à `pos` (`ContainerSignal` du noyau
/// redstone) : `Some(0..=15)` pour les conteneurs Vanilla à sortie comparateur
/// (coffre simple/double, tonneau, hopper, fourneau/fumoir/haut fourneau,
/// distributeur, goutteur), `None` sinon.
///
/// Un conteneur **jamais ouvert** (aucun état au registre) est vide : `Some(0)`.
/// Un coffre double est résolu par sa clé canonique (état du couple).
///
/// Note : un conteneur dont la fenêtre est **ouverte** vit dans son `Container`
/// (menu) — l'app le replie dans le registre avant le tick de monde
/// (`App::flush_open_block_entity`) ; entre deux replis, le comparateur le voit
/// vide (même limitation que les hoppers, cf. `App::tick_block_entity_step`).
pub fn container_signal_at(world: &crate::world::world::World, pos: Pos) -> Option<u8> {
    let block = world.get_block_world(pos.0, pos.1, pos.2);
    // `ChiseledBookShelfBlock.getAnalogOutputSignal` : `lastInteractedSlot + 1`,
    // indépendamment du remplissage (0 sans interaction).
    if chiseled_bookshelf::is_block(block) {
        return Some(match get(pos) {
            Some(BlockEntity::ChiseledBookShelf(s)) => s.comparator_signal(),
            _ => 0,
        });
    }
    if chest::is_chest_block(block) {
        let partner = chest_partner_at(world, pos);
        for key in chest_keys(pos, partner) {
            if let Some(BlockEntity::Chest(c)) = get(key) {
                return Some(signal_from_slots(&c.slots[..c.slot_count()]));
            }
        }
        return Some(0);
    }
    if barrel::is_barrel_block(block) {
        return Some(match get(pos) {
            Some(BlockEntity::Barrel(b)) => signal_from_slots(&b.slots),
            _ => 0,
        });
    }
    if hopper::is_hopper_block(block) {
        return Some(match get(pos) {
            Some(BlockEntity::Hopper(h)) => signal_from_slots(&h.slots),
            _ => 0,
        });
    }
    if crate::container::furnace::is_furnace_block(block) {
        return Some(match get(pos) {
            Some(BlockEntity::Furnace(f)) => signal_from_slots(&f.slots),
            _ => 0,
        });
    }
    if dispenser::is_dispenser_block(block) || dispenser::is_dropper_block(block) {
        return Some(match get(pos) {
            Some(BlockEntity::Dispenser(d)) => signal_from_slots(&d.slots),
            _ => 0,
        });
    }
    if shulker_box::is_shulker_box_block(block) {
        // `ShulkerBoxBlock.getAnalogOutputSignal` →
        // `AbstractContainerMenu.getRedstoneSignalFromContainer` sur les 27 slots.
        return Some(match get(pos) {
            Some(BlockEntity::ShulkerBox(s)) => signal_from_slots(&s.slots),
            _ => 0,
        });
    }
    if jukebox::is_jukebox_block(block) {
        // `JukeboxBlock.getAnalogOutputSignal` : sortie du disque (`RecordItem.
        // getAnalogOutput`), 0 sans disque.
        return Some(match get(pos) {
            Some(BlockEntity::Jukebox(j)) => j.analog_output(),
            _ => 0,
        });
    }
    if crate::minecraft_data::block_name(block) == "brewing_stand" {
        // `BrewingStandBlock.getAnalogOutputSignal` :
        // `AbstractContainerMenu.getRedstoneSignalFromContainer` sur les 5
        // slots (3 fioles, ingrédient, carburant).
        let mut slots = [ItemStack::EMPTY; 5];
        if let Some(state) = crate::container::brewing::state_at(pos) {
            for i in 0..3 {
                slots[i] = state.slot_stack(i);
            }
            slots[3] = state.ingredient;
            slots[4] = state.fuel;
        }
        return Some(signal_from_slots(&slots));
    }
    // `SculkSensorBlock.getAnalogOutputSignal` : dernière fréquence en phase
    // active (comparateur).
    if let Some(signal) = sculk_sensor::analog_output(world, pos) {
        return Some(signal);
    }
    None
}

// ────────────────────────── Registre (par position) ─────────────────────────

/// Type lu par le snapshot de rendu (`app/frame.rs` →
/// `build_block_entity_render_data_partial_into`). Les autres types
/// (fourneau, hopper, tonneau, distributeur, bloc de commande, capteurs
/// sculk, ruche…) ne sont pas dessinés par la passe block entity : leur
/// mutation de valeur ne doit pas invalider le snapshot partagé.
#[inline]
pub fn render_visible_kind(kind: BlockEntityKind) -> bool {
    matches!(
        kind,
        BlockEntityKind::Chest
            | BlockEntityKind::Sign
            | BlockEntityKind::HangingSign
            | BlockEntityKind::Campfire
            | BlockEntityKind::Spawner
            | BlockEntityKind::Beacon
            | BlockEntityKind::Conduit
            | BlockEntityKind::Banner
            | BlockEntityKind::Structure
            | BlockEntityKind::Skull
            | BlockEntityKind::DecoratedPot
            | BlockEntityKind::Bell
            | BlockEntityKind::EnchantingTable
            | BlockEntityKind::ShulkerBox
            | BlockEntityKind::Lectern
            | BlockEntityKind::Brushable
    )
}

/// Tous les types lus par la passe block entity de `app/frame.rs`
/// (`render_visible_kind`). Le snapshot partagé ne parcourt que ces index du
/// registre : les milliers de fourneaux/hoppers/tonneaux/panneaux de
/// commande… ne sont ni parcourus ni clonés à chaque invalidation.
pub const RENDER_VISIBLE_KINDS: [BlockEntityKind; 16] = [
    BlockEntityKind::Chest,
    BlockEntityKind::Sign,
    BlockEntityKind::HangingSign,
    BlockEntityKind::Campfire,
    BlockEntityKind::Spawner,
    BlockEntityKind::Beacon,
    BlockEntityKind::Conduit,
    BlockEntityKind::Banner,
    BlockEntityKind::Structure,
    BlockEntityKind::Skull,
    BlockEntityKind::DecoratedPot,
    BlockEntityKind::Bell,
    BlockEntityKind::EnchantingTable,
    BlockEntityKind::ShulkerBox,
    BlockEntityKind::Lectern,
    BlockEntityKind::Brushable,
];

/// Registre des block entities avec estampilles de mutation par position.
///
/// `tick_filtered` copie hors verrou uniquement les entités à ticker (et les
/// conteneurs nécessaires aux hoppers), puis ne réécrit une entrée que si sa
/// version n'a pas changé entre-temps (`store`/`take` concurrent). Une version
/// est incrémentée à chaque `insert`, `remove`, `get_mut` et `clear` ; sans
/// changement concurrent, l'écriture est inconditionnelle (une seule copie au
/// lieu de deux clones complets du registre par tick).
struct Registry {
    entries: PosMap<BlockEntity>,
    versions: PosMap<u64>,
    /// Index `type → positions` tenu à jour par `insert`/`remove`/`clear` :
    /// `positions_of` et `tick_filtered` ne parcourent plus tout le registre
    /// (des milliers de panneaux sans tick) pour trouver un type.
    by_kind: Vec<PosSet>,
    /// Compteur monotone des versions par position (propriété `versions`).
    epoch: u64,
    /// Compteur d'invalidation du **snapshot de rendu** : seuls les types
    /// réellement lus par le rendu (`render_visible_kind`) et les changements
    /// de présence l'incrémentent. Les mutations de valeur des fourneaux,
    /// hoppers, tonneaux, distributeurs… (cuisson/cooldown à chaque tick)
    /// n'invalident donc plus le cache et ne clonent plus tous les panneaux.
    render_epoch: u64,
}

impl Registry {
    fn new() -> Self {
        Self {
            entries: PosMap::default(),
            versions: PosMap::default(),
            by_kind: (0..BlockEntityKind::COUNT).map(|_| PosSet::default()).collect(),
            epoch: 0,
            render_epoch: 0,
        }
    }

    #[inline]
    fn version(&self, pos: Pos) -> u64 {
        self.versions.get(&pos).copied().unwrap_or(0)
    }

    #[inline]
    fn touch(&mut self, pos: Pos) {
        self.epoch = self.epoch.wrapping_add(1);
        if self.epoch == 0 {
            self.epoch = 1;
        }
        self.versions.insert(pos, self.epoch);
    }

    #[inline]
    fn bump_render_epoch(&mut self) {
        self.render_epoch = self.render_epoch.wrapping_add(1);
        if self.render_epoch == 0 {
            self.render_epoch = 1;
        }
    }

    fn index_add(&mut self, pos: Pos, kind: BlockEntityKind) {
        self.by_kind[kind.index()].insert(pos);
    }

    fn index_remove(&mut self, pos: Pos, kind: BlockEntityKind) {
        self.by_kind[kind.index()].remove(&pos);
    }

    fn positions_of_kind(&self, kind: BlockEntityKind) -> Vec<Pos> {
        self.by_kind[kind.index()].iter().copied().collect()
    }

    /// Insère seulement si l'entité diffère de l'entrée présente : un tick
    /// sans changement ne bump ni la version ni l'`epoch`. Une mutation de
    /// **valeur** d'un type non rendu (fourneau, hopper, tonneau, distributeur,
    /// bloc de commande…) n'invalide pas non plus le snapshot de rendu : seul
    /// un changement de type/présence ou une mutation d'un type lu par le
    /// rendu (`render_visible_kind`) incrémente `render_epoch`.
    fn insert_if_changed(&mut self, pos: Pos, be: BlockEntity) -> bool {
        let Some(old) = self.entries.get(&pos) else {
            self.insert(pos, be);
            return true;
        };
        if old == &be {
            return false;
        }
        let old_kind = old.kind();
        let new_kind = be.kind();
        let bump_render = old_kind != new_kind || render_visible_kind(old_kind);
        self.touch(pos);
        let old = self.entries.insert(pos, be);
        if old_kind != new_kind {
            self.index_remove(pos, old_kind);
            self.index_add(pos, new_kind);
        }
        if bump_render {
            self.bump_render_epoch();
        }
        let _ = old;
        true
    }

    fn insert(&mut self, pos: Pos, be: BlockEntity) -> Option<BlockEntity> {
        self.touch(pos);
        self.bump_render_epoch();
        let kind = be.kind();
        let old = self.entries.insert(pos, be);
        match old.as_ref().map(BlockEntity::kind) {
            Some(old_kind) if old_kind != kind => {
                self.index_remove(pos, old_kind);
                self.index_add(pos, kind);
            }
            Some(_) => {}
            None => self.index_add(pos, kind),
        }
        old
    }

    fn remove(&mut self, pos: Pos) -> Option<BlockEntity> {
        let old = self.entries.remove(&pos);
        if let Some(be) = old.as_ref() {
            let kind = be.kind();
            self.index_remove(pos, kind);
            self.touch(pos);
            self.bump_render_epoch();
        }
        old
    }

    fn get_mut(&mut self, pos: Pos) -> Option<&mut BlockEntity> {
        let visible = match self.entries.get(&pos) {
            Some(be) => render_visible_kind(be.kind()),
            None => return None,
        };
        self.touch(pos);
        if visible {
            self.bump_render_epoch();
        }
        self.entries.get_mut(&pos)
    }

    fn clear(&mut self) {
        if !self.entries.is_empty() {
            self.entries.clear();
            for set in &mut self.by_kind {
                set.clear();
            }
            self.versions.clear();
            self.epoch = self.epoch.wrapping_add(1);
            if self.epoch == 0 {
                self.epoch = 1;
            }
            self.bump_render_epoch();
        }
    }

    fn replace_all(&mut self, map: PosMap<BlockEntity>) {
        self.clear();
        for (pos, be) in map {
            self.insert(pos, be);
        }
    }
}

fn registry() -> &'static Mutex<Registry> {
    static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(Registry::new()))
}

/// Compounds NBT bruts des métadonnées d'item importées d'un
/// `block_entities.json` natif. Ils servent de base à
/// `ItemMeta::to_nbt_preserving` au moment de la sauvegarde : les champs
/// inconnus (`lore`, attributs, `CustomModelData`…) ne sont donc jamais perdus
/// par un chargement → sauvegarde. vidé par [`clear_registry`]/[`forget`].
fn raw_item_metas() -> &'static Mutex<PosMap<Vec<Option<mc_anvil::nbt::Tag>>>> {
    static RAW_METAS: OnceLock<Mutex<PosMap<Vec<Option<mc_anvil::nbt::Tag>>>>> =
        OnceLock::new();
    RAW_METAS.get_or_init(|| Mutex::new(PosMap::default()))
}

// ─────────────── Verrous `LockCode` (`BaseContainerBlockEntity.lockKey`) ──────
//
// `ShulkerBoxState` porte son `LockCode` dans son état (il n'est pas `Copy`).
// Les autres conteneurs (`ChestState`, `BarrelState`, `HopperState`,
// `FurnaceState`, `DispenserState`, `BeaconState`, alambic) restent `Copy` et
// gardent leur verrou dans une table latérale par position, comme les
// métadonnées d'item. Persistance : `SavedBlockEntity.extra["lock_key"]`
// (`LockCode.key`, absent/vide = `NO_LOCK`).
fn lock_codes() -> &'static Mutex<PosMap<shulker_box::LockCode>> {
    static LOCKS: OnceLock<Mutex<PosMap<shulker_box::LockCode>>> = OnceLock::new();
    LOCKS.get_or_init(|| Mutex::new(PosMap::default()))
}

/// `LockCode` de la table latérale pour `pos` (`None` si absent/vide).
pub fn side_lock_code(pos: Pos) -> Option<shulker_box::LockCode> {
    lock_codes()
        .lock()
        .ok()
        .and_then(|map| map.get(&pos).cloned())
        .filter(shulker_box::LockCode::is_locked)
}

/// Enregistre (ou efface si vide) le `LockCode` latéral d'une position.
pub fn store_lock_code(pos: Pos, lock: shulker_box::LockCode) {
    if let Ok(mut map) = lock_codes().lock() {
        if lock.is_locked() {
            map.insert(pos, lock);
        } else {
            map.remove(&pos);
        }
    }
}

/// Enregistre une clé `Lock` brute (`None`/vide = `NO_LOCK`).
pub fn store_lock_key(pos: Pos, key: Option<&str>) {
    match key.filter(|key| !key.is_empty()) {
        Some(key) => store_lock_code(pos, shulker_box::LockCode::new(key)),
        None => clear_lock_code(pos),
    }
}

/// Oublie le verrou latéral d'une position.
pub fn clear_lock_code(pos: Pos) {
    if let Ok(mut map) = lock_codes().lock() {
        map.remove(&pos);
    }
}

/// Vide tous les verrous latéraux (changement de monde / registre).
pub fn clear_all_lock_codes() {
    if let Ok(mut map) = lock_codes().lock() {
        map.clear();
    }
}

/// `LockCode` d'un état runtime : champ `ShulkerBoxState.lock` pour une boîte
/// de shulker, table latérale par position pour les autres conteneurs.
pub fn lock_code_of_be(pos: Pos, be: &BlockEntity) -> Option<shulker_box::LockCode> {
    match be {
        BlockEntity::ShulkerBox(s) => {
            s.lock.is_locked().then(|| s.lock.clone())
        }
        _ => side_lock_code(pos),
    }
}

/// `LockCode` runtime d'un block entity à `pos` : champ `ShulkerBoxState.lock`
/// pour une boîte de shulker, table latérale pour les autres conteneurs.
pub fn lock_code_at(pos: Pos) -> Option<shulker_box::LockCode> {
    match get(pos) {
        Some(be) => lock_code_of_be(pos, &be),
        None => side_lock_code(pos),
    }
}

/// `BaseContainerBlockEntity.canUnlock` : spectateur toujours autorisé, sinon
/// clé vide (pas de verrou) ou nom personnalisé de l'item en main égal à la
/// clé (`LockCode::unlocks_with`).
pub fn can_unlock_at(
    pos: Pos,
    spectator: bool,
    main_hand_custom_name: Option<&str>,
) -> bool {
    match lock_code_at(pos) {
        Some(lock) => spectator || lock.unlocks_with(main_hand_custom_name),
        None => true,
    }
}

// ───── Noms personnalisés des conteneurs (`BaseContainerBlockEntity.name`) ───
//
// `ChestState`, `BarrelState`, `HopperState`, `FurnaceState`, `DispenserState`,
// `BeaconState` et l'alambic restent `Copy` : leur `CustomName` vit dans une
// table latérale par position (comme `LockCode`). Persistance :
// `SavedBlockEntity.extra["custom_name"]` ; le NBT Java (`CustomName`) est
// lu/écrit par `app::java_import` et `block_entity::structure` (templates et
// `/data`). La boîte de shulker et la table d'enchantement portent leur nom
// dans leur propre état.
fn container_custom_names() -> &'static Mutex<PosMap<String>> {
    static NAMES: OnceLock<Mutex<PosMap<String>>> = OnceLock::new();
    NAMES.get_or_init(|| Mutex::new(PosMap::default()))
}

/// `CustomName` latéral d'un conteneur (`BaseContainerBlockEntity.getName`),
/// `None` si absent ou vide.
pub fn container_custom_name(pos: Pos) -> Option<String> {
    container_custom_names()
        .lock()
        .ok()
        .and_then(|map| map.get(&pos).cloned())
        .filter(|name| !name.is_empty())
}

/// Enregistre (ou efface si `None`/vide) le `CustomName` latéral d'un
/// conteneur.
pub fn store_container_custom_name(pos: Pos, name: Option<&str>) {
    if let Ok(mut map) = container_custom_names().lock() {
        match name.filter(|name| !name.is_empty()) {
            Some(name) => {
                map.insert(pos, name.to_string());
            }
            None => {
                map.remove(&pos);
            }
        }
    }
}

/// Oublie le `CustomName` latéral d'une position.
pub fn clear_container_custom_name(pos: Pos) {
    if let Ok(mut map) = container_custom_names().lock() {
        map.remove(&pos);
    }
}

/// Vide tous les noms latéraux (changement de monde / registre).
pub fn clear_all_container_custom_names() {
    if let Ok(mut map) = container_custom_names().lock() {
        map.clear();
    }
}

/// Bloc dont le block entity Vanilla porte un `LockCode`
/// (`BaseContainerBlockEntity.lockKey`) : tous les conteneurs de base et la
/// balise (`BeaconBlockEntity`, 1.20.1). La boîte de shulker est exclue : son
/// verrou vit dans `ShulkerBoxState.lock`, pas dans la table latérale.
pub fn is_lockable_container_block(id: u16) -> bool {
    matches!(
        crate::minecraft_data::block_name(id),
        "chest"
            | "trapped_chest"
            | "barrel"
            | "hopper"
            | "furnace"
            | "blast_furnace"
            | "smoker"
            | "dispenser"
            | "dropper"
            | "brewing_stand"
            | "beacon"
    )
}

impl BlockEntity {
    /// `LockCode` porté par l'état runtime (`ShulkerBoxState.lock`) ; les
    /// autres conteneurs passent par [`lock_code_at`] (table par position).
    pub fn lock_code(&self) -> Option<shulker_box::LockCode> {
        match self {
            BlockEntity::ShulkerBox(s) => {
                s.lock.is_locked().then(|| s.lock.clone())
            }
            _ => None,
        }
    }
}

/// Reprend l'état sauvegardé d'une position (`None` si absent).
pub fn take(pos: Pos) -> Option<BlockEntity> {
    let out = registry().lock().ok().and_then(|mut map| map.remove(pos));
    if out.is_some() {
        unmark_owner(pos);
    }
    out
}

/// Copie l'état sauvegardé d'une position (`None` si absent). Lecture seule —
/// hooks de rendu (`sign::front_lines_at`) et diagnostics : ne jamais `take`
/// l'état pour l'observer.
pub fn get(pos: Pos) -> Option<BlockEntity> {
    registry()
        .lock()
        .ok()
        .and_then(|map| map.entries.get(&pos).cloned())
}

/// Exécute `f` sur l'état sauvegardé d'une position, **sous verrou** (aucun
/// aller-retour `take`/`store` : un `tick_all` concurrent ne peut pas
/// ressusciter une entrée retirée). `None` si la position est absente.
pub fn with_entity_mut<R>(pos: Pos, f: impl FnOnce(&mut BlockEntity) -> R) -> Option<R> {
    let mut map = registry().lock().ok()?;
    map.get_mut(pos).map(f)
}

/// Sauvegarde l'état d'un block entity à sa position.
pub fn store(pos: Pos, be: BlockEntity) {
    if let Ok(mut map) = registry().lock() {
        map.insert(pos, be);
    }
    mark_owner(pos);
}

/// Oublie les métadonnées d'item d'une position (registre des menus + compounds
/// NBT bruts conservés pour l'export natif).
pub fn clear_item_meta(pos: Pos) {
    if let Ok(mut raw) = raw_item_metas().lock() {
        raw.remove(&pos);
    }
    crate::container::clear_block_entity_meta(pos);
}

/// Métadonnée d'un slot (`None` si le slot n'est pas dans la table latérale).
pub fn item_meta_at(pos: Pos, slot: usize) -> Option<ItemMeta> {
    crate::container::block_entity_meta_at(pos)?
        .get(slot)?
        .clone()
}

/// Copie la métadonnée (et le compound NBT brut qui la complète) d'un slot
/// source vers un slot cible. Appelé par les transferts de hopper quand un
/// item est placé dans un slot **vide** : l'item transféré garde ainsi son nom,
/// ses enchantements, son `CustomModelData` et tous les champs inconnus.
pub fn copy_item_meta(from: Pos, from_slot: usize, to: Pos, to_slot: usize) {
    if from == to && from_slot == to_slot {
        return;
    }
    // Le slot cible est vide : on écrit la valeur source **même si elle est
    // vide**, pour ne jamais laisser une métadonnée périmée sur ce slot.
    let meta = item_meta_at(from, from_slot);
    let mut metas = crate::container::block_entity_meta_at(to).unwrap_or_default();
    if metas.len() <= to_slot {
        metas.resize(to_slot + 1, None);
    }
    metas[to_slot] = meta;
    crate::container::store_block_entity_meta(to, metas);

    let raw = raw_item_metas().lock().ok().and_then(|t| {
        t.get(&from)
            .and_then(|v| v.get(from_slot))
            .cloned()
            .flatten()
    });
    if let Ok(mut table) = raw_item_metas().lock() {
        let slots = table.entry(to).or_default();
        if slots.len() <= to_slot {
            slots.resize(to_slot + 1, None);
        }
        slots[to_slot] = raw;
    }
}

/// Installe un compound NBT brut (`tag` imbriqué) pour un slot (transfert
/// hopper, import Java ou sauvegarde native chargée).
pub fn set_raw_item_meta(pos: Pos, slot: usize, tag: mc_anvil::nbt::Tag) {
    if let Ok(mut table) = raw_item_metas().lock() {
        let slots = table.entry(pos).or_default();
        if slots.len() <= slot {
            slots.resize(slot + 1, None);
        }
        slots[slot] = Some(tag);
    }
}

/// Compound NBT brut d'un slot (champs inconnus importés de Java).
pub fn raw_item_meta_at(pos: Pos, slot: usize) -> Option<mc_anvil::nbt::Tag> {
    raw_item_metas()
        .lock()
        .ok()
        .and_then(|t| t.get(&pos).and_then(|v| v.get(slot)).cloned().flatten())
}

/// Oublie la métadonnée d'un slot (la pile source est vidée par le transfert).
pub fn clear_item_meta_slot(pos: Pos, slot: usize) {
    if let Some(mut metas) = crate::container::block_entity_meta_at(pos) {
        if slot < metas.len() {
            metas[slot] = None;
            crate::container::store_block_entity_meta(pos, metas);
        }
    }
    if let Ok(mut table) = raw_item_metas().lock() {
        if let Some(slots) = table.get_mut(&pos) {
            if slot < slots.len() {
                slots[slot] = None;
            }
        }
    }
}

/// Oublie un block entity (bloc cassé / chunk déchargé) — true s'il existait.
/// Les métadonnées d'item latérales (`ItemMeta` brut + registre des menus)
/// sont oubliées avec lui : aucun item fantôme ne revit après la casse.
pub fn forget(pos: Pos) -> bool {
    clear_item_meta(pos);
    clear_lock_code(pos);
    clear_container_custom_name(pos);
    spawner::remove_client_spin(pos);
    crate::container::brewing::clear_state(pos);
    let removed = registry()
        .lock()
        .map(|mut map| map.remove(pos).is_some())
        .unwrap_or(false);
    unmark_owner(pos);
    removed
}

/// Oublie plusieurs positions avec **un seul verrou** du registre (mêmes
/// nettoyages latéraux que [`forget`] pour chacune). Renvoie le nombre
/// d'entrées effectivement retirées.
pub fn forget_many(positions: &[Pos]) -> usize {
    if positions.is_empty() {
        return 0;
    }
    for &pos in positions {
        clear_item_meta(pos);
        clear_lock_code(pos);
        clear_container_custom_name(pos);
        spawner::remove_client_spin(pos);
        crate::container::brewing::clear_state(pos);
    }
    let mut removed = 0usize;
    if let Ok(mut map) = registry().lock() {
        for &pos in positions {
            if map.remove(pos).is_some() {
                removed += 1;
            }
        }
    }
    for &pos in positions {
        unmark_owner(pos);
    }
    removed
}

/// Vrai si un block entity est sauvegardé à cette position.
pub fn is_registered(pos: Pos) -> bool {
    registry()
        .lock()
        .map(|map| map.entries.contains_key(&pos))
        .unwrap_or(false)
}

/// Estampille de mutation courante d'une position (0 si absente). Réservé aux
/// tests : vérifie qu'un tick sans changement n'incrémente pas la version.
#[cfg(test)]
pub(crate) fn version_at(pos: Pos) -> u64 {
    registry()
        .lock()
        .map(|map| map.entries.get(&pos).map(|_| map.version(pos)).unwrap_or(0))
        .unwrap_or(0)
}

/// Type du block entity sauvegardé à cette position.
pub fn kind_at(pos: Pos) -> Option<BlockEntityKind> {
    registry()
        .lock()
        .ok()
        .and_then(|map| map.entries.get(&pos).map(|be| be.kind()))
}

/// Positions des block entities sauvegardés.
pub fn registered_positions() -> Vec<Pos> {
    registry()
        .lock()
        .map(|map| map.entries.keys().copied().collect())
        .unwrap_or_default()
}

/// Couples `(position, type)` de tout le registre, sous un seul verrou.
/// Utilisé par l'élagage (`app::containers`) : évite un `kind_at` (verrou
/// global) par position.
pub fn registered_entries() -> Vec<(Pos, BlockEntityKind)> {
    registry()
        .lock()
        .map(|map| {
            map.entries
                .iter()
                .map(|(&pos, be)| (pos, be.kind()))
                .collect()
        })
        .unwrap_or_default()
}

/// **Snapshot lecture seule** du registre : positions et états **clonés**,
/// triés par position (rendu déterministe). Ne retire jamais d'entrée du
/// registre — un `take` serait destructeur pour le jeu. Un verrou empoisonné
/// donne une liste vide (jamais de panic).
pub fn snapshot_all() -> Vec<(Pos, BlockEntity)> {
    let Ok(guard) = registry().lock() else {
        return Vec::new();
    };
    let mut out: Vec<(Pos, BlockEntity)> = guard
        .entries
        .iter()
        .map(|(&pos, be)| (pos, be.clone()))
        .collect();
    out.sort_by_key(|(pos, _)| *pos);
    out
}

/// Cache du snapshot de rendu partagé, indexé sur `render_epoch` du registre.
struct SnapshotCache {
    epoch: Option<u64>,
    data: std::sync::Arc<Vec<(Pos, BlockEntity)>>,
}

fn snapshot_cache() -> &'static Mutex<SnapshotCache> {
    static CACHE: OnceLock<Mutex<SnapshotCache>> = OnceLock::new();
    CACHE.get_or_init(|| {
        Mutex::new(SnapshotCache {
            epoch: None,
            data: std::sync::Arc::new(Vec::new()),
        })
    })
}

/// Comme [`snapshot_all`], mais **partage** la copie triée entre les frames
/// tant que le registre n'a pas changé visuellement (`Registry::render_epoch`,
/// incrémenté par `insert`/`remove`/`clear`, par une mutation d'un type rendu
/// et par un changement de type/présence ; les mutations de valeur des
/// fourneaux/hoppers/tonneaux/distributeurs ne l'invalident pas). Le rendu
/// (`app/frame.rs`) évite ainsi de cloner tous les panneaux/coffres et de
/// retrier à chaque frame, même avec des fourneaux ou hoppers actifs ; un
/// `Arc` est renvoyé (clone O(1) sur cache chaud). En cas de changement,
/// l'instantané est reconstruit sous le verrou du registre (ordre
/// registre → cache, jamais l'inverse).
///
/// Le snapshot ne contient **que** les types lus par le rendu
/// (`RENDER_VISIBLE_KINDS`) : il est construit en parcourant l'index par type
/// plutôt que tout le registre, ce qui évite de cloner/trier les fourneaux,
/// hoppers, tonneaux, distributeurs… à chaque invalidation. `snapshot_all`
/// reste la lecture complète et fraîche (tous types, non partagée).
pub fn snapshot_all_shared() -> std::sync::Arc<Vec<(Pos, BlockEntity)>> {
    let Ok(reg) = registry().lock() else {
        return std::sync::Arc::new(Vec::new());
    };
    let epoch = reg.render_epoch;
    if let Ok(cache) = snapshot_cache().lock() {
        if cache.epoch == Some(epoch) {
            return cache.data.clone();
        }
    }
    let mut out: Vec<(Pos, BlockEntity)> = Vec::new();
    for kind in RENDER_VISIBLE_KINDS {
        let positions = &reg.by_kind[kind.index()];
        out.reserve(positions.len());
        for &pos in positions.iter() {
            if let Some(be) = reg.entries.get(&pos) {
                out.push((pos, be.clone()));
            }
        }
    }
    out.sort_by_key(|(pos, _)| *pos);
    let arc = std::sync::Arc::new(out);
    if let Ok(mut cache) = snapshot_cache().lock() {
        cache.epoch = Some(epoch);
        cache.data = arc.clone();
    }
    arc
}

/// Positions sauvegardées d'un type donné.
pub fn positions_of(kind: BlockEntityKind) -> Vec<Pos> {
    registry()
        .lock()
        .map(|map| map.positions_of_kind(kind))
        .unwrap_or_default()
}

/// Nombre de block entities sauvegardés (tests).
pub fn registered_count() -> usize {
    registry().lock().map(|map| map.entries.len()).unwrap_or(0)
}

/// Vide le registre (tests / chargement de monde).
pub fn clear_registry() {
    if let Ok(mut map) = registry().lock() {
        map.clear();
    }
    if let Ok(mut raw) = raw_item_metas().lock() {
        raw.clear();
    }
    clear_all_lock_codes();
    clear_all_container_custom_names();
    spawner::clear_client_spins();
    crate::container::brewing::clear_all_states();
    shulker_box::clear_collision_pushes();
    beehive::clear_all();
    #[cfg(test)]
    if let Ok(mut owners) = owners().lock() {
        owners.clear();
    }
}

/// Verrou **des tests** partagé par les modules qui manipulent le registre
/// global et ses effets différés (`app::containers` : `tick_all`, drain des
/// feux de camp/générateurs). Évite qu'un test parallèle draine les effets
/// d'un autre.
#[cfg(test)]
pub fn test_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|p| p.into_inner())
}

/// Propriétaire (thread de test) de chaque entrée du registre global.
///
/// La suite tourne en parallèle : les tests de conteneurs/mobs et les tests
/// d'export partagent ce registre. Sans isolation, une BE posée par un test
/// peut être exportée par un autre, dans une région absente. En test,
/// `export_all` ne voit donc que les entrées du thread courant.
#[cfg(test)]
fn owners() -> &'static Mutex<PosMap<std::thread::ThreadId>> {
    static OWNERS: OnceLock<Mutex<PosMap<std::thread::ThreadId>>> = OnceLock::new();
    OWNERS.get_or_init(|| Mutex::new(PosMap::default()))
}

fn mark_owner(pos: Pos) {
    #[cfg(test)]
    if let Ok(mut owners) = owners().lock() {
        owners.insert(pos, std::thread::current().id());
    }
}

fn unmark_owner(pos: Pos) {
    #[cfg(test)]
    if let Ok(mut owners) = owners().lock() {
        owners.remove(&pos);
    }
}

/// Oublie tous les block entities d'un type — retourne le nombre retiré.
pub fn forget_kind(kind: BlockEntityKind) -> usize {
    let Ok(mut map) = registry().lock() else {
        return 0;
    };
    let keys: Vec<Pos> = map.positions_of_kind(kind);
    for key in &keys {
        map.remove(*key);
        if kind == BlockEntityKind::Spawner {
            spawner::remove_client_spin(*key);
        }
    }
    keys.len()
}

// ─────────────────────────────── Tick ────────────────────────────────────────

/// Un pas de 20 Hz pour **tous** les block entities sauvegardés (ceux qui ne
/// sont pas ouverts).
///
/// Les états sont copiés hors verrou avant le tick : un hopper peut alors
/// pousser/aspirer chez ses voisins (carte locale) sans re-verrouiller le
/// registre. Seules les entrées encore présentes sont réécrites (un `take`
/// concurrent ne ressuscite pas).
pub fn tick_all() {
    tick_filtered(None, None, None, None);
    // Alambics fermés : leur état n'est pas un `BlockEntity` de l'enum (il
    // porte des potions typées), mais ils avancent au même rythme 20 Hz. Un
    // alambic **ouvert** a été retiré de la table (`take_state`) et est tické
    // par son menu : jamais deux fois.
    crate::container::brewing::tick_states();
}

/// Comme [`tick_all`], avec le **monde** pour les transferts hopper →
/// composteur (`ComposterBlock.InputContainer`).
pub fn tick_all_with_world(world: &mut crate::world::world::World) {
    tick_all_with_world_items(world, None);
}

/// Comme [`tick_all_with_world`], en exposant les entités item du monde pour
/// l'aspiration des hoppers (`HopperBlockEntity.suckInItems`).
pub fn tick_all_with_world_items(
    world: &mut crate::world::world::World,
    items: Option<&mut Vec<crate::entity::ItemEntity>>,
) {
    tick_all_with_world_items_and_carts(world, items, None);
}

/// Variante complète : expose aussi les wagonnets-conteneurs (coffre,
/// entonnoir, fourneau) pour l'aspiration par un hopper de bloc au-dessus
/// duquel ils se trouvent (`HopperBlockEntity.getContainerAt`).
pub fn tick_all_with_world_items_and_carts(
    world: &mut crate::world::world::World,
    items: Option<&mut Vec<crate::entity::ItemEntity>>,
    carts: Option<&mut Vec<crate::world::vehicle::Minecart>>,
) {
    // File des poussées de shulker : seule la boîte tickée ce pas y écrit,
    // l'app la draine aussitôt après.
    crate::world::block_entity::shulker_box::clear_collision_pushes();
    tick_filtered(None, Some(world), items, carts);
    crate::container::brewing::tick_states();
}

/// Un pas de 20 Hz pour les block entities d'**un seul type** (ex. les
/// fourneaux pour l'API historique `container::furnace::tick_all`). Les
/// transferts de hopper voient tout le registre.
pub fn tick_kind(kind: BlockEntityKind) {
    tick_filtered(Some(kind), None, None, None);
}

/// Tick commun : `only = None` → tout le registre.
/// Types dont `BlockEntity::tick_with_world_items_carts` effectue un vrai
/// travail (mutation d'état) : les autres variantes n'ont pas de `serverTick`
/// serveur en 1.20.1 (panneaux, bannières, crânes, structure, sculpté…).
fn block_entity_needs_tick(kind: BlockEntityKind) -> bool {
    matches!(
        kind,
        BlockEntityKind::Chest
            | BlockEntityKind::Hopper
            | BlockEntityKind::Furnace
            | BlockEntityKind::Spawner
            | BlockEntityKind::Campfire
            | BlockEntityKind::Beacon
            | BlockEntityKind::ShulkerBox
            | BlockEntityKind::Jukebox
            | BlockEntityKind::Bell
    )
}

/// Vrai si le `tick` de cette entité ne modifierait rien à l'état courant
/// (`ChestLidController.tickLid` au repos, `BellBlock.tickAnimation` sans
/// balancement) : inutile de la cloner hors verrou et de la réécrire.
fn block_entity_tick_noop(be: &BlockEntity) -> bool {
    match be {
        BlockEntity::Chest(c) => {
            !c.lid.should_be_open && c.lid.openness == 0.0 && c.lid.o_openness == 0.0
        }
        BlockEntity::Bell(b) => !b.shaking && b.ticks == 0,
        _ => false,
    }
}

/// Conteneurs que `HopperBlockEntity.tick` lit/modifie via la carte voisine
/// (`getContainerAt`, `is_hopper_container_block_entity`) : seuls ceux-ci
/// doivent figurer dans la carte de travail quand un hopper tick.
/// Type de conteneur que `HopperBlockEntity.tick` lit/modifie via la carte
/// voisine (`getContainerAt`, `is_hopper_container_block_entity`) : seuls
/// ceux-ci doivent figurer dans la carte de travail quand un hopper tick
/// (interrogé par type sur l'index `by_kind` du registre).
fn is_hopper_container_kind(kind: BlockEntityKind) -> bool {
    matches!(
        kind,
        BlockEntityKind::Chest
            | BlockEntityKind::Hopper
            | BlockEntityKind::Furnace
            | BlockEntityKind::Barrel
            | BlockEntityKind::Dispenser
            | BlockEntityKind::ShulkerBox
            | BlockEntityKind::Jukebox
            | BlockEntityKind::ChiseledBookShelf
    )
}

fn tick_filtered(
    only: Option<BlockEntityKind>,
    mut world: Option<&mut crate::world::world::World>,
    mut items: Option<&mut Vec<crate::entity::ItemEntity>>,
    mut carts: Option<&mut Vec<crate::world::vehicle::Minecart>>,
) {
    // Copie hors verrou des seules entités utiles :
    //   · les entités sélectionnées qui ont un tick serveur réel ;
    //   · si un hopper tick, les conteneurs voisins qu'il peut lire/modifier.
    // Les panneaux/bannières/crânes (très nombreux, sans tick serveur) ne sont
    // plus clonés du tout ; chaque entité active n'est clonée qu'une fois (et
    // non deux fois tout le registre). La version par position permet de ne
    // réécrire que les entrées inchangées depuis la copie : un `store`/`take`
    // concurrent (fermeture de fenêtre, test parallèle) n'est jamais écrasé
    // par un état périmé.
    let (mut map, versions, keys): (PosMap<BlockEntity>, PosMap<u64>, Vec<Pos>) = {
        let Ok(reg) = registry().lock() else {
            return;
        };
        // Fidélité Vanilla : un `BlockEntity` hors des chunks **chargés** ne
        // tique pas (`ServerLevel.tickBlockEntities` n'itère que les chunks
        // « ticking »). Le registre étant global au moteur, un fourneau ou un
        // hopper situé dans un chunk déchargé continuait sinon à cuire/transférer
        // indéfiniment, et chaque tick clonait son état pour rien. Le filtre ne
        // s'applique que si le monde a au moins un chunk chargé (les tests purs
        // avec un `World` vide gardent le comportement historique sans chunks).
        let filter_world: Option<&crate::world::world::World> = world
            .as_deref()
            .filter(|w| !w.chunks.is_empty());
        let chunk_loaded = |pos: Pos| -> bool {
            let Some(w) = filter_world else { return true };
            let key = (
                pos.0.div_euclid(CHUNK_SIZE_X as i32),
                pos.2.div_euclid(CHUNK_SIZE_Z as i32),
            );
            w.chunks.contains_key(&key)
        };
        let any_hopper = only.map_or(true, |k| k == BlockEntityKind::Hopper)
            && !reg.by_kind[BlockEntityKind::Hopper.index()].is_empty();
        // Un hopper ne lit/modifie que les conteneurs des 6 cases voisines
        // (`getContainerAt` en dessous / dans `facing`), avec la résolution
        // double coffre `resolve_pos` à ±1 en X : inutile de cloner les
        // centaines de conteneurs lointains quand un seul hopper tick.
        let hopper_reach: PosSet = if any_hopper {
            let mut set = PosSet::default();
            for &p in &reg.by_kind[BlockEntityKind::Hopper.index()] {
                if !chunk_loaded(p) {
                    continue;
                }
                for (dx, dy, dz) in [
                    (1, 0, 0),
                    (-1, 0, 0),
                    (0, 1, 0),
                    (0, -1, 0),
                    (0, 0, 1),
                    (0, 0, -1),
                ] {
                    let q = (p.0 + dx, p.1 + dy, p.2 + dz);
                    set.insert(q);
                    set.insert((q.0 - 1, q.1, q.2));
                    set.insert((q.0 + 1, q.1, q.2));
                }
            }
            set
        } else {
            PosSet::default()
        };
        let mut map: PosMap<BlockEntity> = PosMap::default();
        let mut versions: PosMap<u64> = PosMap::default();
        let mut keys = Vec::new();
        let mut take_pos = |pos: Pos,
                            selected_tick: bool,
                            neighbor: bool,
                            map: &mut PosMap<BlockEntity>,
                            versions: &mut PosMap<u64>,
                            keys: &mut Vec<Pos>| {
            if !chunk_loaded(pos) {
                return;
            }
            let neighbor = neighbor && hopper_reach.contains(&pos);
            if !selected_tick && !neighbor {
                return;
            }
            let Some(be) = reg.entries.get(&pos) else {
                return;
            };
            let selected_tick = selected_tick && !block_entity_tick_noop(be);
            if !selected_tick && !neighbor {
                return;
            }
            if selected_tick {
                keys.push(pos);
            }
            versions.insert(pos, reg.version(pos));
            map.insert(pos, be.clone());
        };
        match only {
            Some(k) => {
                let positions = &reg.by_kind[k.index()];
                let selected_tick = block_entity_needs_tick(k);
                let neighbor = any_hopper && is_hopper_container_kind(k);
                for &pos in positions {
                    take_pos(pos, selected_tick, neighbor, &mut map, &mut versions, &mut keys);
                }
            }
            None => {
                // Ordre déterministe par variante (l'ancien `HashMap` itérait
                // dans un ordre arbitraire) ; chaque type n'est visité que s'il
                // a des positions et qu'il est utile au tick.
                for index in 0..BlockEntityKind::COUNT {
                    let positions = &reg.by_kind[index];
                    if positions.is_empty() {
                        continue;
                    }
                    let kind = BlockEntityKind::from_index(index);
                    let selected_tick = block_entity_needs_tick(kind);
                    let neighbor = any_hopper && is_hopper_container_kind(kind);
                    if !selected_tick && !neighbor {
                        continue;
                    }
                    for &pos in positions {
                        take_pos(
                            pos,
                            selected_tick,
                            neighbor,
                            &mut map,
                            &mut versions,
                            &mut keys,
                        );
                    }
                }
            }
        }
        (map, versions, keys)
    };
    if keys.is_empty() {
        return;
    }
    for pos in keys {
        let Some(mut be) = map.remove(&pos) else {
            continue;
        };
        be.tick_with_world_items_carts(
            pos,
            &mut map,
            world.as_deref_mut(),
            items.as_deref_mut(),
            carts.as_deref_mut(),
        );
        map.insert(pos, be);
    }
    if let Ok(mut guard) = registry().lock() {
        for (pos, be) in map {
            if versions.get(&pos) == Some(&guard.version(pos)) {
                guard.insert_if_changed(pos, be);
            }
        }
    }
}

/// Accumulateur de l'horloge « par frame » ([`tick_frame`]).
fn clock_accumulator() -> &'static Mutex<f32> {
    static CLOCK: OnceLock<Mutex<f32>> = OnceLock::new();
    CLOCK.get_or_init(|| Mutex::new(0.0))
}

/// Ajoute `dt` (secondes réelles) à l'horloge des block entities et retourne le
/// nombre de ticks (20 Hz) à simuler, borné à 5 comme la boucle de physique.
/// Permet de faire cuire/transférer même quand la boucle de ticks du monde est
/// gelée par un écran de conteneur (`App::tick_block_entities_frame`).
pub fn advance_clock(dt: f32) -> i32 {
    let Ok(mut acc) = clock_accumulator().lock() else {
        return 0;
    };
    *acc += dt.max(0.0);
    let mut steps = 0;
    while *acc >= crate::physics::TICK_SECONDS && steps < 5 {
        *acc -= crate::physics::TICK_SECONDS;
        steps += 1;
    }
    steps
}

/// Remet l'horloge par frame à zéro (changement de monde / tests).
pub fn reset_clock() {
    if let Ok(mut acc) = clock_accumulator().lock() {
        *acc = 0.0;
    }
}

/// Ticks 20 Hz dus à `dt` secondes réelles, puis [`tick_all`] pour chaque pas.
pub fn tick_frame(dt: f32) {
    let steps = advance_clock(dt);
    for _ in 0..steps {
        tick_all();
    }
}

// ─────────────────── Effets différés du tick (drainés par l'app) ─────────────

/// Items cuits par les feux de camp depuis le dernier appel
/// (`Containers.dropItemStack`), triés par position : l'app crée les entités
/// d'items au centre du bloc (`App::tick_block_entity_step`).
pub fn drain_campfire_drops() -> Vec<(Pos, ItemStack)> {
    let mut out = Vec::new();
    for pos in positions_of(BlockEntityKind::Campfire) {
        with_entity_mut(pos, |be| {
            if let BlockEntity::Campfire(c) = be {
                for stack in c.take_pending_drops() {
                    out.push((pos, stack));
                }
            }
        });
    }
    out
}

/// Effets en attente des juke-box (début/arrêt de lecture, événement de
/// lecture) : l'app les traite dans `apply_block_entity_effects`.
pub fn drain_jukebox_effects() -> Vec<(Pos, jukebox::JukeboxEffect)> {
    let mut out = Vec::new();
    for pos in positions_of(BlockEntityKind::Jukebox) {
        with_entity_mut(pos, |be| {
            if let BlockEntity::Jukebox(j) = be {
                for effect in j.take_pending_effects() {
                    out.push((pos, effect));
                }
            }
        });
    }
    out
}

/// Vagues de spawner en attente de validation par l'app (`BaseSpawner` : les
/// positions sont tirées par le tick, l'app teste `noCollision` + le plafond
/// d'entités proches puis rappelle `spawner::complete_wave`).
pub fn drain_spawner_waves() -> Vec<spawner::SpawnWave> {
    let mut out = Vec::new();
    for pos in positions_of(BlockEntityKind::Spawner) {
        with_entity_mut(pos, |be| {
            if let BlockEntity::Spawner(s) = be {
                if let Some(wave) = s.take_pending_wave() {
                    out.push(wave);
                }
            }
        });
    }
    out
}

// ──────────────────────────── Coffres (couples) ──────────────────────────────

/// Clés candidates pour un coffre : la position canonique du couple, puis la
/// position ouverte et son éventuelle moitié (sans doublon).
fn chest_keys(pos: Pos, partner: Option<Pos>) -> Vec<Pos> {
    let mut keys = Vec::with_capacity(3);
    let mut push = |k: Pos| {
        if !keys.contains(&k) {
            keys.push(k);
        }
    };
    push(chest::canonical_pos(pos, partner));
    push(pos);
    if let Some(p) = partner {
        push(p);
    }
    keys
}

/// Positions candidates d'une table de butin en attente pour un coffre : la
/// clé canonique du couple, puis la position ouverte et son éventuelle moitié.
/// La première table trouvée est **consommée** (comme `setLootTable` : une
/// seule fois par coffre).
fn take_pending_loot(pos: Pos, partner: Option<Pos>) -> Option<PendingLoot> {
    for key in chest_keys(pos, partner) {
        if let Some(entry) = pending_loot::take_pending_chest_loot_entry(key) {
            return Some(entry);
        }
    }
    None
}

/// Recopie une entrée de butin en attente (table + graine) dans un état.
fn apply_pending_loot(table: &mut Option<u16>, seed: &mut i64, entry: Option<PendingLoot>) {
    if let Some(entry) = entry {
        *table = Some(entry.table);
        *seed = entry.seed;
    }
}

/// Empile `stack` dans `slots` (piles identiques d'abord, puis cases vides).
/// Utilisé pour **fusionner** deux moitiés de coffre en un état de 54 slots
/// sans perdre de pile quand les deux moitiés ont chacune leur état simple.
fn merge_stack_into(slots: &mut [ItemStack], stack: ItemStack) {
    if stack.is_empty() {
        return;
    }
    let mut remaining = stack.count as u32;
    for slot in slots.iter_mut() {
        if remaining == 0 {
            return;
        }
        if slot.same_kind(stack) && slot.count < crate::inventory::MAX_STACK {
            let space = (crate::inventory::MAX_STACK - slot.count) as u32;
            let moved = remaining.min(space);
            slot.count += moved as u8;
            remaining -= moved;
        }
    }
    let mut stack = stack;
    while remaining > 0 {
        let Some(slot) = (0..slots.len()).find(|&i| slots[i].is_empty()) else {
            break;
        };
        let moved = remaining.min(crate::inventory::MAX_STACK as u32);
        stack.count = moved as u8;
        slots[slot] = stack;
        remaining -= moved;
    }
}

fn merge_slots_into(target: &mut [ItemStack], source: &[ItemStack]) {
    for stack in source {
        merge_stack_into(target, *stack);
    }
}

/// Fusionne `source` dans `target` en **conservant les index de slots** (une
/// moitié de coffre garde ses 27 cases à la même place ; seuls les conflits
/// ou débordements retombent dans `merge_stack_into`). Utilisé pour combiner
/// deux moitiés simples ou un état double avec une autre moitié comme le font
/// les deux `ChestBlockEntity` Vanilla.
fn merge_slots_at_same_indices(target: &mut [ItemStack], source: &[ItemStack]) {
    for (i, stack) in source.iter().enumerate() {
        if stack.is_empty() || i >= target.len() {
            continue;
        }
        if target[i].is_empty() {
            target[i] = *stack;
        } else {
            merge_stack_into(target, *stack);
        }
    }
}

/// Fusionne les états trouvés pour les deux moitiés d'un coffre : les états
/// **doubles** portent déjà 54 slots (moitié ouest en tête, comme
/// `CompoundContainer`), un état **simple** occupe sa moitié (0..27 à l'ouest,
/// 27..54 à l'est) selon la position de sa clé.
fn combine_chest_states(canonical: Pos, double: bool, states: &[(Pos, ChestState)]) -> ChestState {
    let base = states.iter().position(|(_, c)| c.double);
    let mut out = match base {
        Some(i) => states[i].1,
        None if double => ChestState::double(),
        None => ChestState::single(),
    };
    out.double = double || out.double;
    if out.loot_table.is_none() {
        if let Some((_, c)) = states.iter().find(|(_, c)| c.loot_table.is_some()) {
            out.loot_table = c.loot_table;
            out.loot_table_seed = c.loot_table_seed;
        }
    }
    for (i, (key, state)) in states.iter().enumerate() {
        if Some(i) == base {
            continue;
        }
        if state.double {
            merge_slots_at_same_indices(&mut out.slots, &state.slots[..DOUBLE_CHEST_SLOTS]);
        } else {
            let offset = if key.0 == canonical.0 { 0 } else { CHEST_SLOTS };
            let end = offset + CHEST_SLOTS;
            merge_slots_at_same_indices(
                &mut out.slots[offset..end],
                &state.slots[..CHEST_SLOTS],
            );
        }
    }
    out
}

/// Métadonnées NBT des 54 slots après fusion des deux moitiés. Les métas d'un
/// état simple sont décalées vers sa moitié (ouest 0..27, est 27..54).
fn combine_chest_meta(canonical: Pos, states: &[(Pos, ChestState)]) -> Vec<Option<ItemMeta>> {
    let mut metas: Vec<Option<ItemMeta>> = vec![None; DOUBLE_CHEST_SLOTS];
    for (key, state) in states {
        let Some(source) = crate::container::block_entity_meta_at(*key) else {
            continue;
        };
        let global = state.double || source.len() >= DOUBLE_CHEST_SLOTS;
        let offset = if global || key.0 == canonical.0 {
            0
        } else {
            CHEST_SLOTS
        };
        let count = if global {
            DOUBLE_CHEST_SLOTS
        } else {
            CHEST_SLOTS
        };
        for i in 0..count.min(source.len()).min(DOUBLE_CHEST_SLOTS - offset) {
            if metas[offset + i].is_none() {
                metas[offset + i] = source[i].clone();
            }
        }
    }
    metas
}

/// Reprend l'état d'un coffre à `pos` (couple `partner` résolu par le monde) :
/// cherche la clé canonique, puis les positions du couple (coffre simple
/// enregistré avant la pose du voisin).
///
/// Les états **séparés** des deux moitiés (chacune ouverte avant la pose de
/// l'autre, ou import Java) sont fusionnés en un seul état de 54 slots : la
/// moitié ouest en tête, la moitié est ensuite. Aucun contenu n'est perdu.
///
/// Un coffre de **structure** jamais ouvert n'a pas d'état enregistré : la
/// table de butin en attente (posée au worldgen) est transférée dans l'état
/// retourné ; le tirage lui-même est paresseux ([`ChestState::unpack_loot`],
/// appelé par `open_chest`).
pub fn take_chest(pos: Pos, partner: Option<Pos>) -> ChestState {
    let mut found: Vec<(Pos, ChestState)> = Vec::new();
    if let Ok(mut map) = registry().lock() {
        for key in chest_keys(pos, partner) {
            if let Some(BlockEntity::Chest(c)) = map.remove(key) {
                found.push((key, c));
            }
        }
    }
    for (key, _) in &found {
        unmark_owner(*key);
    }
    if found.is_empty() {
        let mut state = ChestState::single();
        let entry = take_pending_loot(pos, partner);
        apply_pending_loot(&mut state.loot_table, &mut state.loot_table_seed, entry);
        return state;
    }
    let canonical = chest::canonical_pos(pos, partner);
    let mut state = combine_chest_states(canonical, partner.is_some(), &found);
    if state.loot_table.is_none() {
        let entry = take_pending_loot(pos, partner);
        apply_pending_loot(&mut state.loot_table, &mut state.loot_table_seed, entry);
    }
    // Les métadonnées suivent la même fusion ; la clé canonique porte les 54
    // entrées pour la fenêtre ouverte comme pour le rendu.
    if partner.is_some() {
        let metas = combine_chest_meta(canonical, &found);
        for (key, _) in &found {
            crate::container::clear_block_entity_meta(*key);
        }
        crate::container::store_block_entity_meta(canonical, metas);
    }
    state
}

/// Sauvegarde un coffre à la clé **canonique** du couple (les deux moitiés
/// pointent dessus) ; les anciennes clés éventuelles sont retirées.
pub fn store_chest(pos: Pos, partner: Option<Pos>, state: ChestState) {
    let key = chest::canonical_pos(pos, partner);
    if let Ok(mut map) = registry().lock() {
        for k in chest_keys(pos, partner) {
            map.remove(k);
        }
        map.insert(key, BlockEntity::Chest(state));
    }
    for k in chest_keys(pos, partner) {
        unmark_owner(k);
    }
    mark_owner(key);
}

/// Casse d'une moitié de coffre : ne droppe **que** les 27 slots de la moitié
/// cassée, conserve les 27 slots de l'autre moitié (qui redevient un coffre
/// simple) et décale ses métadonnées NBT. `None` si aucune moitié n'est
/// enregistrée (coffre de structure jamais ouvert).
///
/// Vanilla : chaque `ChestBlockEntity` porte ses propres 27 slots ; casser une
/// moitié laisse l'autre intacte. Le moteur stocke l'état fusionné de 54 slots
/// à la clé canonique, d'où cette séparation explicite ici.
fn drop_chest_pair(pos: Pos, partner: Pos, rng: &mut u32) -> Option<Vec<(ItemStack, Option<ItemMeta>)>> {
    let canonical = chest::canonical_pos(pos, Some(partner));
    let mut found: Vec<(Pos, ChestState)> = Vec::new();
    if let Ok(mut map) = registry().lock() {
        for key in chest_keys(pos, Some(partner)) {
            if let Some(BlockEntity::Chest(c)) = map.remove(key) {
                found.push((key, c));
            }
        }
    }
    if found.is_empty() {
        return None;
    }
    for (key, _) in &found {
        unmark_owner(*key);
    }
    let mut combined = combine_chest_states(canonical, true, &found);
    if combined.loot_table.is_none() {
        let entry = take_pending_loot(pos, Some(partner));
        apply_pending_loot(&mut combined.loot_table, &mut combined.loot_table_seed, entry);
    }
    let broken_west = pos.0 <= partner.0;
    let (drop_start, keep_start) = if broken_west {
        (0, CHEST_SLOTS)
    } else {
        (CHEST_SLOTS, 0)
    };
    let metas = combine_chest_meta(canonical, &found);
    let mut dropped = Vec::new();
    for i in 0..CHEST_SLOTS {
        let slot = &combined.slots[drop_start + i];
        if !slot.is_empty() {
            dropped.push((*slot, metas[drop_start + i].clone()));
        }
    }
    for (key, _) in &found {
        clear_item_meta(*key);
    }
    // L'autre moitié survit : coffre simple, contenu décalé à l'index 0.
    let mut remaining = ChestState::single();
    remaining.loot_table = combined.loot_table;
    remaining.loot_table_seed = combined.loot_table_seed;
    remaining.slots[..CHEST_SLOTS]
        .copy_from_slice(&combined.slots[keep_start..keep_start + CHEST_SLOTS]);
    if !remaining.is_empty() || remaining.loot_table.is_some() {
        let remaining_metas: Vec<Option<ItemMeta>> = metas[keep_start..keep_start + CHEST_SLOTS]
            .iter()
            .cloned()
            .collect();
        crate::container::store_block_entity_meta(partner, remaining_metas);
        store_chest(partner, None, remaining);
    }
    let _ = rng; // le tirage de butin n'est pas consommé par la séparation
    Some(dropped)
}

/// Retire le block entity de `pos` et retourne son contenu (drop à la casse).
///
/// **Coffre** : casser une moitié d'un couple ne droppe que ses 27 slots et
/// laisse l'autre moitié intacte ([`drop_chest_pair`]) ; un coffre simple
/// droppe ses 27 slots. Tous types : un hopper, un fourneau, un tonneau ou un
/// feu de camp cassé droppe aussi ses slots ; un feu de camp ajoute les items
/// cuits en attente (`CampfireState::drain`).
///
/// Un coffre de structure jamais ouvert n'a pas d'état enregistré : sa table
/// en attente est tirée ici (`unpack_loot`) avant le drop, comme
/// `ChestBlock.playerDestroy` → `unpackLootTable`. Un **tonneau** de structure
/// (même carte d'attente) suit le même chemin.
pub fn drop_at(pos: Pos, partner: Option<Pos>, rng: &mut u32) -> Vec<ItemStack> {
    drop_at_with_meta(pos, partner, rng)
        .into_iter()
        .map(|(stack, _)| stack)
        .collect()
}

/// Variante de [`drop_at`] conservant les métadonnées NBT de chaque pile
/// (`ItemMeta` : enchantements, noms, potions, ragoût, instrument…).
pub fn drop_at_with_meta(
    pos: Pos,
    partner: Option<Pos>,
    rng: &mut u32,
) -> Vec<(ItemStack, Option<ItemMeta>)> {
    // Le bloc cassé perd son verrou et son `CustomName` (une moitié
    // survivante de double coffre garde les siens, libérés par son propre
    // `pos`).
    clear_lock_code(pos);
    clear_container_custom_name(pos);
    // Alambic : fioles (piles de potion), ingrédient et carburant tombent avec
    // le bloc. Un alambic à couple de coffres n'existe pas : la liste est vide
    // dans les branches coffre ci-dessous.
    let mut brewing_drops = Vec::new();
    if let Some(mut state) = crate::container::brewing::take_state(pos) {
        brewing_drops = state.drain_with_meta();
    }
    if let Some(partner) = partner {
        if let Some(dropped) = drop_chest_pair(pos, partner, rng) {
            return dropped;
        }
        // Aucune moitié enregistrée : coffre de structure jamais ouvert. La
        // table en attente est tirée maintenant puis jetée.
        clear_item_meta(pos);
        clear_item_meta(partner);
        let mut state = ChestState::single();
        let entry = take_pending_loot(pos, Some(partner));
        apply_pending_loot(&mut state.loot_table, &mut state.loot_table_seed, entry);
        state.unpack_loot_with_luck_at(Some(pos), 0.0, rng);
        let mut metas = crate::container::take_block_entity_meta(pos).unwrap_or_default();
        let mut dropped = drain_slots_with_meta(&mut state.slots, &mut metas);
        crate::container::clear_block_entity_meta(pos);
        dropped.append(&mut brewing_drops);
        return dropped;
    }
    let removed = registry().lock().ok().and_then(|mut map| map.remove(pos));
    if let Some(mut be) = removed {
        // Les métadonnées existantes restent dans la table latérale : la
        // table de butin éventuelle les complète via `unpack_loot_..._at`,
        // puis `drain_with_meta` les associe aux piles.
        if let BlockEntity::Chest(c) = &mut be {
            let entry = if c.loot_table.is_none() { take_pending_loot(pos, None) } else { None };
            apply_pending_loot(&mut c.loot_table, &mut c.loot_table_seed, entry);
            c.unpack_loot_with_luck_at(Some(pos), 0.0, rng);
        }
        if let BlockEntity::Barrel(b) = &mut be {
            let entry = if b.loot_table.is_none() { take_pending_loot(pos, None) } else { None };
            apply_pending_loot(&mut b.loot_table, &mut b.loot_table_seed, entry);
            b.unpack_loot_with_luck_at(Some(pos), 0.0, rng);
        }
        if let BlockEntity::Dispenser(d) = &mut be {
            // Consomme toujours l'attente de structure pour éviter qu'une
            // table déjà portée par l'état ne laisse un doublon réutilisable.
            let pending = take_pending_loot(pos, None);
            if d.loot_table.is_none() {
                apply_pending_loot(&mut d.loot_table, &mut d.loot_table_seed, pending);
            }
            d.unpack_loot_with_luck_at(Some(pos), 0.0, rng);
        }
        if let BlockEntity::ShulkerBox(s) = &mut be {
            let entry = if s.loot_table.is_none() { take_pending_loot(pos, None) } else { None };
            apply_pending_loot(&mut s.loot_table, &mut s.loot_table_seed, entry);
            s.unpack_loot_with_luck_at(Some(pos), 0.0, rng);
        }
        // `drain_with_meta` inclut les items cuits en attente d'un feu de camp
        // (`CampfireState.drain`).
        let mut dropped = be.drain_with_meta(pos);
        clear_item_meta(pos);
        dropped.append(&mut brewing_drops);
        return dropped;
    }
    // Coffre (ou tonneau) de structure **jamais ouvert** (aucun état au
    // registre) : la table en attente est tirée maintenant, puis le contenu est
    // jeté. Les deux conteneurs partagent la carte position→table : le tirage
    // est identique quel que soit le type du bloc cassé.
    clear_item_meta(pos);
    let mut state = ChestState::single();
    let entry = take_pending_loot(pos, None);
    apply_pending_loot(&mut state.loot_table, &mut state.loot_table_seed, entry);
    state.unpack_loot_with_luck_at(Some(pos), 0.0, rng);
    let mut metas = crate::container::take_block_entity_meta(pos).unwrap_or_default();
    let mut dropped = drain_slots_with_meta(&mut state.slots, &mut metas);
    crate::container::clear_block_entity_meta(pos);
    dropped.append(&mut brewing_drops);
    dropped
}

// ───────────────────────────── Persistance ───────────────────────────────────

/// Exporte tout le registre en entrées sérialisables, triées par position
/// (fichier stable). Les métadonnées d'item (`ItemMeta` : enchantements, nom,
/// dégâts, trim, incassable) sont jointes par slot ; le compound NBT brut
/// importé sert de base pour préserver les champs inconnus.
pub fn export_all() -> Vec<SavedBlockEntity> {
    let Ok(guard) = registry().lock() else {
        return Vec::new();
    };
    // Copie des compounds bruts : aucun verrou de table n'est tenu pendant
    // `to_saved` (qui peut relire la table brute pour lectern/brushable/jukebox).
    let raw_map: PosMap<Vec<Option<mc_anvil::nbt::Tag>>> = raw_item_metas()
        .lock()
        .map(|raw| raw.clone())
        .unwrap_or_default();
    let mut positions: Vec<Pos> = guard.entries.keys().copied().collect();
    positions.sort();
    let mut out: Vec<SavedBlockEntity> = positions
        .into_iter()
        .filter_map(|pos| {
            #[cfg(test)]
            if owners()
                .lock()
                .ok()
                .and_then(|o| o.get(&pos).copied())
                .is_some_and(|owner| owner != std::thread::current().id())
            {
                return None;
            }
            let be = guard.entries.get(&pos)?;
            let mut saved = be.to_saved(pos);
            let metas = crate::container::block_entity_meta_at(pos);
            let raw_slots = raw_map.get(&pos);
            // Le bureau de lecture, le bloc suspect et le juke-box portent leurs
            // métadonnées dans leur propre état (écrites par `to_saved`) : la
            // table latérale ne doit pas les écraser.
            if let Some(metas) = metas.filter(|_| {
                saved.kind != "lectern"
                    && saved.kind != "brushable_block"
                    && saved.kind != "jukebox"
            }) {
                let len = metas.len().max(raw_slots.map(|r| r.len()).unwrap_or(0));
                saved.metas = (0..len)
                    .map(|i| {
                        let meta = metas.get(i).and_then(|m| m.as_ref());
                        let base = raw_slots
                            .and_then(|r| r.get(i))
                            .and_then(|t| t.as_ref())
                            .filter(|t| t.as_compound().is_some());
                        if meta.is_none() && base.is_none() {
                            return None;
                        }
                        let stack_damage = saved
                            .slots
                            .get(i)
                            .and_then(|s| s.as_ref())
                            .and_then(|s| s.damage)
                            .unwrap_or(0);
                        let mut normalized = meta.cloned().unwrap_or_default();
                        if normalized.damage == 0 && stack_damage != 0 {
                            normalized.damage = stack_damage as i32;
                        }
                        Some(crate::saves::SavedItemMeta::from_meta_preserving(
                            &normalized,
                            base,
                        ))
                    })
                    .collect();
                // Copie inline dans chaque `SavedStack` : source de vérité du
                // nouveau format, `saved.metas` restant le miroir ancien.
                for (i, meta) in saved.metas.iter().enumerate() {
                    let Some(meta) = meta else { continue };
                    let Some(Some(stack)) = saved.slots.get_mut(i) else {
                        continue;
                    };
                    stack.meta = Some(meta.clone());
                    let damage = meta.to_meta().damage.clamp(0, u16::MAX as i32) as u16;
                    if damage != 0 {
                        stack.damage = Some(damage);
                    }
                }
            }
            Some(saved)
        })
        .collect();
    // Alambics : type propre (`brewing_stand`), persisté dans le même fichier
    // pour que le rechargement restaure progression, carburant et fioles.
    out.extend(crate::container::brewing::export_states());
    // `BaseContainerBlockEntity.saveAdditional` : `CustomName` des conteneurs
    // dont l'état runtime est `Copy` (table latérale par position).
    for saved in out.iter_mut() {
        if is_nameable_container_kind(&saved.kind) {
            let pos = (
                saved.pos[0] as i32,
                saved.pos[1] as i32,
                saved.pos[2] as i32,
            );
            if let Some(name) = container_custom_name(pos) {
                saved.extra.insert(
                    "custom_name".to_string(),
                    serde_json::Value::String(name),
                );
            }
        }
    }
    out.sort_by_key(|saved| saved.pos);
    out
}

/// Types persistés dont le `CustomName` vit dans la table latérale
/// (`BaseContainerBlockEntity` + alambic).
fn is_nameable_container_kind(kind: &str) -> bool {
    matches!(
        kind,
        "chest"
            | "barrel"
            | "hopper"
            | "furnace"
            | "dispenser"
            | "dropper"
            | "beacon"
            | "brewing_stand"
            | "brewing"
    )
}

/// Remplace le registre par les entrées fournies (`block_entities.json`) —
/// retourne le nombre d'entrées restaurées. Les entrées inconnues ou
/// illisibles sont ignorées (jamais d'erreur). Les métadonnées d'item sont
/// restaurées dans la table latérale (`container::store_block_entity_meta`) ;
/// leur compound NBT brut est conservé pour un futur export.
pub fn import_all(list: &[SavedBlockEntity]) -> usize {
    let mut restored = 0;
    let mut map: PosMap<BlockEntity> = PosMap::default();
    let mut raws: PosMap<Vec<Option<mc_anvil::nbt::Tag>>> = PosMap::default();
    // Le monde chargé remplace l'état précédent : aucune métadonnée orpheline
    // (positions d'une autre dimension/monde) ne doit subsister.
    crate::container::clear_all_block_entity_meta();
    crate::container::brewing::clear_all_states();
    clear_all_lock_codes();
    clear_all_container_custom_names();
    for saved in list {
        if is_nameable_container_kind(&saved.kind) {
            let pos = (
                saved.pos[0] as i32,
                saved.pos[1] as i32,
                saved.pos[2] as i32,
            );
            store_container_custom_name(
                pos,
                saved.extra.get("custom_name").and_then(|v| v.as_str()),
            );
        }
        if saved.kind == "brewing_stand" || saved.kind == "brewing" {
            if crate::container::brewing::import_states(std::slice::from_ref(saved)) == 1 {
                restored += 1;
            }
            continue;
        }
        let Some((pos, be)) = from_saved(saved) else {
            continue;
        };
        let len = saved.slots.len().max(saved.metas.len());
        let effective: Vec<Option<crate::saves::SavedItemMeta>> = (0..len)
            .map(|i| saved.effective_meta_at(i))
            .collect();
        if effective.iter().any(Option::is_some) {
            // Table latérale `ItemMeta` : métadonnée inline prioritaire sur
            // l'ancienne table `metas` (cf. `SavedBlockEntity`). Lectern,
            // brushable et jukebox portent leurs métadonnées dans leur propre
            // état ; seule la table brute par slot leur est utile.
            if saved.kind != "lectern"
                && saved.kind != "brushable_block"
                && saved.kind != "jukebox"
            {
                let metas: Vec<Option<crate::minecraft_data::ItemMeta>> = effective
                    .iter()
                    .map(|m| {
                        let meta = m.as_ref()?.to_meta();
                        (!meta.is_empty()).then_some(meta)
                    })
                    .collect();
                crate::container::store_block_entity_meta(pos, metas);
            }
            raws.insert(
                pos,
                effective
                    .iter()
                    .map(|m| m.as_ref().and_then(crate::saves::SavedItemMeta::raw_tag))
                    .collect(),
            );
        }
        map.insert(pos, be);
        restored += 1;
    }
    if let Ok(mut guard) = registry().lock() {
        guard.replace_all(map);
    }
    for saved in list {
        if let Some((pos, _)) = from_saved(saved) {
            mark_owner(pos);
        }
    }
    if let Ok(mut raw) = raw_item_metas().lock() {
        raw.clear();
        raw.extend(raws);
    }
    restored
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inventory::MAX_STACK;
    use crate::world::chunk::{BLOCK_IRON_ORE, BLOCK_OAK_PLANKS, BLOCK_SAND, BLOCK_STONE};
    use crate::world::world::World;
    use mc_anvil::nbt::Tag;

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    #[test]
    fn registry_round_trip_all_types() {
        // Positions uniques : le registre est global (tests parallèles).
        let chest_pos = (100, 64, -20);
        let hopper_pos = (101, 64, -20);
        let furnace_pos = (102, 64, -20);

        let mut c = ChestState::double();
        c.slots[0] = ItemStack::new(BLOCK_STONE, 5);
        store(chest_pos, BlockEntity::Chest(c));

        let mut h = HopperState::default();
        h.slots[3] = ItemStack::new(BLOCK_STONE, 1);
        h.cooldown = 4;
        store(hopper_pos, BlockEntity::Hopper(h));

        store(furnace_pos, BlockEntity::Furnace(FurnaceState::default()));

        assert_eq!(kind_at(chest_pos), Some(BlockEntityKind::Chest));
        assert_eq!(kind_at(hopper_pos), Some(BlockEntityKind::Hopper));
        assert_eq!(kind_at(furnace_pos), Some(BlockEntityKind::Furnace));

        match take(hopper_pos) {
            Some(BlockEntity::Hopper(h)) => {
                assert_eq!(h.slots[3].count, 1);
                assert_eq!(h.cooldown, 4);
            }
            other => panic!("hopper attendu, obtenu {other:?}"),
        }
        assert!(!is_registered(hopper_pos));

        // `positions_of` filtre par type.
        assert!(positions_of(BlockEntityKind::Chest).contains(&chest_pos));
        assert!(!positions_of(BlockEntityKind::Chest).contains(&furnace_pos));

        assert!(forget(chest_pos));
        assert!(forget(furnace_pos));
        assert!(!forget(chest_pos));
    }

    #[test]
    fn chest_pair_shares_canonical_state() {
        let west = (200, 64, 0);
        let east = (201, 64, 0);
        let mut c = ChestState::double();
        c.slots[30] = ItemStack::new(BLOCK_STONE, 9);
        store_chest(east, Some(west), c);
        // L'état vit à la clé canonique (ouest).
        assert!(is_registered(west));
        assert!(!is_registered(east));
        // Ouverture de la moitié est : retrouve l'état du couple.
        let state = take_chest(east, Some(west));
        assert_eq!(state.slots[30].count, 9);
        assert!(state.double);
        store_chest(east, Some(west), state);
        // Drop depuis la moitié est : contenu complet.
        let mut rng = 1;
        let dropped = drop_at(east, Some(west), &mut rng);
        assert_eq!(dropped.len(), 1);
        assert_eq!(dropped[0].count, 9);
        assert!(!is_registered(west) && !is_registered(east));
    }

    /// Deux moitiés ouvertes **séparément** (chacune avec son état simple)
    /// sont fusionnées à l'ouverture : ouest en 0..27, est en 27..54, sans
    /// perdre de pile.
    #[test]
    fn take_chest_merges_two_single_half_states() {
        let west = (210, 64, 0);
        let east = (211, 64, 0);
        let mut w = ChestState::single();
        w.slots[0] = ItemStack::new(BLOCK_STONE, 5);
        w.slots[26] = ItemStack::new(BLOCK_OAK_PLANKS, 2);
        let mut e = ChestState::single();
        e.slots[0] = ItemStack::new(BLOCK_IRON_ORE, 3);
        e.slots[26] = ItemStack::new(BLOCK_SAND, 7);
        store_chest(west, None, w);
        store_chest(east, None, e);

        // Ouverture par la moitié est : l'état fusionné vit à l'ouest.
        let merged = take_chest(east, Some(west));
        assert!(merged.double);
        assert_eq!(merged.slot_count(), DOUBLE_CHEST_SLOTS);
        assert_eq!(merged.slots[0].count, 5, "moitié ouest conservée");
        assert!(
            merged.slots[..CHEST_SLOTS]
                .iter()
                .any(|s| s.id == BLOCK_OAK_PLANKS && s.count == 2),
            "seconde pile ouest conservée"
        );
        assert!(
            merged.slots[CHEST_SLOTS..]
                .iter()
                .any(|s| s.id == BLOCK_IRON_ORE && s.count == 3),
            "moitié est décalée après 27"
        );
        assert!(merged.slots[CHEST_SLOTS..]
            .iter()
            .any(|s| s.id == BLOCK_SAND && s.count == 7));
        assert!(
            merged.slots[..CHEST_SLOTS]
                .iter()
                .all(|s| s.id != BLOCK_IRON_ORE),
            "aucune pile de l'est dans la moitié ouest"
        );
        store_chest(east, Some(west), merged);
        assert!(is_registered(west));
        assert!(!is_registered(east));
        forget(west);
    }

    /// Casser une moitié de double coffre ne droppe que **ses** 27 slots ;
    /// l'autre moitié reste en place et redevient un coffre simple.
    #[test]
    fn drop_at_splits_double_chest_and_keeps_other_half() {
        // Casse de la moitié est : l'ouest survit.
        let west = (220, 64, 0);
        let east = (221, 64, 0);
        let mut c = ChestState::double();
        c.slots[0] = ItemStack::new(BLOCK_STONE, 4); // ouest
        c.slots[27] = ItemStack::new(BLOCK_IRON_ORE, 6); // est
        c.slots[53] = ItemStack::new(BLOCK_SAND, 2); // est
        store_chest(west, Some(east), c);
        let mut rng = 1;
        let dropped = drop_at(east, Some(west), &mut rng);
        assert_eq!(dropped.len(), 2, "seuls les slots de l'est tombent");
        assert!(dropped
            .iter()
            .any(|s| s.id == BLOCK_IRON_ORE && s.count == 6));
        assert!(dropped.iter().any(|s| s.id == BLOCK_SAND && s.count == 2));
        assert!(!dropped.iter().any(|s| s.id == BLOCK_STONE));
        match get(west) {
            Some(BlockEntity::Chest(c)) => {
                assert!(!c.double, "l'ouest redevient simple");
                assert_eq!(c.slots[0].id, BLOCK_STONE);
                assert_eq!(c.slots[0].count, 4, "contenu ouest conservé");
                assert!(c.slots[27].is_empty());
            }
            other => panic!("coffre ouest attendu, obtenu {other:?}"),
        }
        forget(west);

        // Casse de la moitié ouest : l'est survit, son contenu est décalé.
        let west = (230, 64, 0);
        let east = (231, 64, 0);
        let mut c = ChestState::double();
        c.slots[0] = ItemStack::new(BLOCK_STONE, 4); // ouest
        c.slots[27] = ItemStack::new(BLOCK_IRON_ORE, 6); // est
        store_chest(west, Some(east), c);
        let dropped = drop_at(west, Some(east), &mut rng);
        assert_eq!(dropped.len(), 1);
        assert_eq!((dropped[0].id, dropped[0].count), (BLOCK_STONE, 4));
        match get(east) {
            Some(BlockEntity::Chest(c)) => {
                assert!(!c.double);
                assert_eq!(c.slots[0].id, BLOCK_IRON_ORE);
                assert_eq!(c.slots[0].count, 6, "contenu est décalé en 0");
                assert!(c.slots[27].is_empty());
            }
            other => panic!("coffre est attendu, obtenu {other:?}"),
        }
        forget(east);
    }

    #[test]
    fn drop_at_ignores_other_kinds() {
        let pos = (300, 64, 0);
        let neighbor = (301, 64, 0);
        let mut h = HopperState::default();
        h.slots[0] = ItemStack::new(BLOCK_STONE, 3);
        store(neighbor, BlockEntity::Hopper(h));
        let mut rng = 1;
        // Un hopper **voisin** ne doit pas être vidé par le drop d'une position
        // (seuls les coffres sont résolus latéralement).
        assert!(drop_at(pos, None, &mut rng).is_empty(), "aucun coffre ici");
        assert!(is_registered(neighbor), "le hopper voisin est conservé");

        // À sa propre position, un hopper cassé droppe bien ses slots.
        let dropped = drop_at(neighbor, None, &mut rng);
        assert_eq!(dropped.len(), 1);
        assert_eq!(dropped[0].count, 3);
        assert!(!is_registered(neighbor));
    }

    /// `to_saved` → `from_saved` : contenu et compteurs conservés, pour les
    /// trois types ; type inconnu ignoré.
    #[test]
    fn saved_round_trip_preserves_state() {
        let mut c = ChestState::double();
        c.slots[2] = ItemStack::new(BLOCK_STONE, 12);
        let saved = BlockEntity::Chest(c).to_saved((1, 2, 3));
        assert_eq!(saved.pos, [1, 2, 3]);
        assert_eq!(saved.kind, "chest");
        let (pos, back) = from_saved(&saved).unwrap();
        assert_eq!(pos, (1, 2, 3));
        assert_eq!(back, BlockEntity::Chest(c));

        let mut h = HopperState::default();
        h.slots[4] = ItemStack::new(BLOCK_STONE, 1);
        h.cooldown = 7;
        h.powered = true;
        let saved = BlockEntity::Hopper(h).to_saved((-4, 70, 9));
        let (_, back) = from_saved(&saved).unwrap();
        assert_eq!(back, BlockEntity::Hopper(h), "cooldown/powered conservés");

        let mut f = FurnaceState::default();
        f.slots[0] = ItemStack::new(BLOCK_IRON_ORE, 2);
        f.lit_time = 55;
        f.lit_duration = 1600;
        f.cooking_progress = 120;
        f.stored_xp_milli = 700;
        let saved = BlockEntity::Furnace(f).to_saved((7, 64, 7));
        assert_eq!(
            saved.data.get("stored_xp_milli").copied(),
            Some(700),
            "XP de fonte persistée"
        );
        let (_, back) = from_saved(&saved).unwrap();
        assert_eq!(back, BlockEntity::Furnace(f));

        // Variantes : le type (`furnace_kind`) fait l'aller-retour avec les
        // compteurs et les slots, la durée de cuisson par défaut suit la
        // variante (100 ticks au fumoir / haut-fourneau).
        for kind in [
            crate::container::furnace::FurnaceKind::Smoker,
            crate::container::furnace::FurnaceKind::BlastFurnace,
        ] {
            let mut variant = crate::container::furnace::FurnaceState::new(kind);
            variant.slots[0] = ItemStack::new(BLOCK_IRON_ORE, 3);
            variant.lit_time = 120;
            variant.lit_duration = kind.default_cook_time();
            variant.cooking_progress = 37;
            variant.stored_xp_milli = 700;
            let saved = BlockEntity::Furnace(variant).to_saved((8, 64, 8));
            assert_eq!(
                saved.kind, "furnace",
                "une seule table de block entities fourneau"
            );
            assert_eq!(
                saved.data.get("furnace_kind").copied(),
                Some(kind.index()),
                "variante persistée"
            );
            let (_, back) = from_saved(&saved).unwrap();
            assert_eq!(back, BlockEntity::Furnace(variant));

            // Ancienne sauvegarde sans `furnace_kind` : repli fourneau (200).
            let mut legacy = saved.clone();
            legacy.data.remove("furnace_kind");
            legacy.data.remove("cooking_total_time");
            match from_saved(&legacy).unwrap().1 {
                BlockEntity::Furnace(f) => {
                    assert_eq!(
                        f.kind,
                        crate::container::furnace::FurnaceKind::Furnace
                    );
                    assert_eq!(f.cooking_total_time, 200);
                }
                other => panic!("fourneau attendu, obtenu {other:?}"),
            }
        }

        // Type inconnu / position hors i32 → ignorés sans erreur.
        let mut unknown = saved.clone();
        unknown.kind = "unknown_be".to_string();
        assert!(from_saved(&unknown).is_none());
        let mut far = saved;
        far.pos = [i64::MAX, 0, 0];
        assert!(from_saved(&far).is_none());
    }

    /// Un pas de `tick_all` transfère hopper → coffre du bas et cuit le
    /// fourneau, sur le **registre global** (positions uniques au test).
    #[test]
    fn tick_all_ticks_hoppers_and_furnaces() {
        data();
        let hopper_pos = (400, 64, 0);
        let chest_pos = (400, 63, 0);
        let furnace_pos = (401, 64, 0);

        let mut h = HopperState::default();
        h.slots[0] = ItemStack::new(BLOCK_STONE, 1);
        store(hopper_pos, BlockEntity::Hopper(h));
        store(chest_pos, BlockEntity::Chest(ChestState::single()));
        store(furnace_pos, BlockEntity::Furnace(FurnaceState::default()));

        tick_all();

        match take(chest_pos) {
            Some(BlockEntity::Chest(c)) => assert_eq!(c.slots[0].count, 1),
            other => panic!("coffre attendu, obtenu {other:?}"),
        }
        // Le fourneau vide ne cuit pas : état inchangé (non-régression).
        match take(furnace_pos) {
            Some(BlockEntity::Furnace(f)) => {
                assert!(!f.is_lit());
                assert_eq!(f.cooking_progress, 0);
            }
            other => panic!("fourneau attendu, obtenu {other:?}"),
        }
        forget(hopper_pos);
    }

    /// `tick_all` copie au tick les entités actives (et les conteneurs
    /// voisins d'un hopper) sans perdre les entités sans tick serveur
    /// (panneaux…) ni casser les transferts hopper → coffre.
    #[test]
    fn tick_all_preserve_les_panneaux_et_transfert_hopper() {
        data();
        let hopper_pos = (410, 64, 0);
        let chest_pos = (410, 63, 0);
        let sign_pos = (411, 64, 0);
        let shelf_pos = (409, 64, 0);
        let mut h = HopperState::default();
        h.slots[0] = ItemStack::new(BLOCK_STONE, 1);
        store(hopper_pos, BlockEntity::Hopper(h));
        store(chest_pos, BlockEntity::Chest(ChestState::single()));
        let mut sign = crate::world::block_entity::sign::SignState::default();
        sign.front[0] = "ligne".to_string();
        store(sign_pos, BlockEntity::Sign(sign.clone()));
        store(
            shelf_pos,
            BlockEntity::ChiseledBookShelf(Default::default()),
        );

        tick_all();

        match take(chest_pos) {
            Some(BlockEntity::Chest(c)) => assert_eq!(c.slots[0].count, 1),
            other => panic!("coffre attendu, obtenu {other:?}"),
        }
        match take(sign_pos) {
            Some(BlockEntity::Sign(back)) => assert_eq!(back, sign),
            other => panic!("panneau conservé attendu, obtenu {other:?}"),
        }
        assert!(kind_at(shelf_pos) == Some(BlockEntityKind::ChiseledBookShelf));
        forget(hopper_pos);
        forget(shelf_pos);
    }

    /// Le fourneau sauvegardé dans le registre générique cuit bien via
    /// `tick_all` (intégration du fourneau existant).
    #[test]
    fn tick_all_cooks_registered_furnace() {
        data();
        let pos = (402, 64, 0);
        let mut f = FurnaceState::default();
        f.slots[crate::container::SLOT_INPUT] = ItemStack::new(BLOCK_IRON_ORE, 1);
        f.slots[crate::container::SLOT_FUEL] =
            ItemStack::new(crate::world::chunk::BLOCK_OAK_PLANKS, 1);
        store(pos, BlockEntity::Furnace(f));
        for _ in 0..200 {
            tick_all();
        }
        match take(pos) {
            Some(BlockEntity::Furnace(f)) => {
                let ingot = crate::minecraft_data::item_id_by_name("iron_ingot").unwrap() as u16;
                assert_eq!(f.slots[crate::container::SLOT_RESULT].id, ingot);
                assert_eq!(f.slots[crate::container::SLOT_RESULT].count, 1);
            }
            other => panic!("fourneau attendu, obtenu {other:?}"),
        }
    }

    /// Le fourneau sauvegardé cuit via le registre **générique** : `take_state`
    /// de `container::furnace` retrouve le même état (une seule table).
    #[test]
    fn furnace_state_is_shared_with_container_furnace() {
        let pos = (403, 64, 0);
        let mut f = FurnaceState::default();
        f.lit_time = 42;
        crate::container::furnace::store_state(pos, f);
        assert!(crate::container::furnace::is_registered(pos));
        assert_eq!(kind_at(pos), Some(BlockEntityKind::Furnace));
        let back = crate::container::furnace::take_state(pos);
        assert_eq!(back.lit_time, 42);
        assert!(!crate::container::furnace::is_registered(pos));
    }

    #[test]
    fn hopper_is_full_only_when_all_slots_are_max() {
        let mut h = HopperState::default();
        assert!(h.is_empty());
        assert!(!h.is_full());
        for s in h.slots.iter_mut() {
            *s = ItemStack::new(BLOCK_STONE, MAX_STACK);
        }
        assert!(h.is_full());
        h.slots[2].count = MAX_STACK - 1;
        assert!(!h.is_full());
    }

    // ──────────────── Tables de butin des coffres de structures ──────────────

    /// Coffre de structure : la table mise en attente est transférée à la
    /// **première ouverture** (`take_chest`), tirée une seule fois
    /// (`unpack_loot`, `LootTable.fill` : piles découpées/mélangées sur 27
    /// slots au plus) puis
    /// effacée ; rouvrir ne retire rien.
    #[test]
    fn structure_chest_loot_is_lazy_and_unpacked_once() {
        data();
        // Position unique au test (cartes globaux : registre + attente).
        let pos = (900, 64, 900);
        let index = crate::minecraft_data::loot::index_of("chests/desert_pyramid").expect("table");
        set_pending_chest_loot(pos, "chests/desert_pyramid");
        assert_eq!(pending_chest_loot(pos), Some(index), "table en attente");
        assert!(!is_registered(pos), "aucun block entity avant l'ouverture");

        // Ouverture : table transférée dans l'état, contenu **pas encore tiré**.
        let mut state = take_chest(pos, None);
        assert_eq!(state.loot_table, Some(index));
        assert!(state.is_empty());
        assert_eq!(pending_chest_loot(pos), None, "attente consommée");

        // Tirage paresseux : remplit le coffre puis efface la table.
        let mut rng = 0x1234_5678u32;
        assert!(state.unpack_loot(&mut rng));
        assert_eq!(state.loot_table, None);
        let filled = (0..CHEST_SLOTS)
            .filter(|&i| !state.slots[i].is_empty())
            .count();
        // Vanilla `shuffleAndSplitItems` découpe les piles > 1 tant qu'il
        // reste des cases libres : un coffre simple ne remplit que 0..27.
        assert!((1..=CHEST_SLOTS).contains(&filled), "pyramide : piles ({filled})");
        assert!(
            state.slots[CHEST_SLOTS..].iter().all(|s| s.is_empty()),
            "aucun butin hors des 27 slots accessibles"
        );
        let snapshot = state;
        store_chest(pos, None, state);

        // Réouverture : plus de table, contenu inchangé.
        let mut back = take_chest(pos, None);
        assert_eq!(back.loot_table, None);
        assert_eq!(back.slots, snapshot.slots);
        assert!(!back.unpack_loot(&mut rng), "aucun second tirage");
        forget(pos);
    }

    /// Les métadonnées de butin (`set_name`, potions, enchantements…) sont
    /// écrites dans la table latérale du coffre à l'ouverture et rendues avec
    /// les piles à la casse (`drop_at_with_meta`) ; les métadonnées déjà
    /// présentes d'un coffre normal survivent aussi à la casse.
    #[test]
    fn butin_et_casse_conservent_les_metadonnees_des_piles() {
        data();
        let pos = (912, 64, 912);
        let index =
            crate::minecraft_data::loot::index_of("chests/shipwreck_map").expect("table");
        let mut state = ChestState::single();
        state.loot_table = Some(index);
        let mut rng = 0x5A5Au32;
        assert!(state.unpack_loot_with_luck_at(Some(pos), 0.0, &mut rng));
        let metas = crate::container::block_entity_meta_at(pos).expect("métas de butin");
        assert_eq!(metas.len(), state.slots.len());
        let slot = (0..state.slots.len())
            .find(|&i| metas.get(i).and_then(|m| m.as_ref()).is_some())
            .expect("une pile à métadonnées");
        let expected = metas[slot]
            .as_ref()
            .and_then(|m| m.custom_name.clone())
            .expect("nom de la carte");
        assert!(!expected.is_empty());
        store_chest(pos, None, state);
        let drops = drop_at_with_meta(pos, None, &mut rng);
        assert!(!drops.is_empty());
        assert!(
            drops.iter().any(|(_, meta)| meta
                .as_ref()
                .and_then(|m| m.custom_name.as_deref())
                == Some(expected.as_str())),
            "nom conservé dans le drop"
        );
        forget(pos);
        clear_item_meta(pos);

        // Coffre ordinaire : une pile nommée garde son nom à la casse.
        let pos2 = (913, 64, 912);
        let mut chest = ChestState::single();
        chest.slots[0] = ItemStack::new(BLOCK_STONE, 3);
        let mut metas = vec![None; chest.slots.len()];
        metas[0] = Some(ItemMeta {
            custom_name: Some("Caillou".to_string()),
            ..Default::default()
        });
        crate::container::store_block_entity_meta(pos2, metas);
        store_chest(pos2, None, chest);
        let drops = drop_at_with_meta(pos2, None, &mut rng);
        assert_eq!(drops.len(), 1);
        assert_eq!(drops[0].0, ItemStack::new(BLOCK_STONE, 3));
        assert_eq!(
            drops[0].1.as_ref().and_then(|m| m.custom_name.as_deref()),
            Some("Caillou")
        );
        forget(pos2);
    }

    /// Coffre de structure **jamais ouvert** puis cassé : `drop_at` tire la
    /// table en attente et jette le contenu (bateau : ≥ 5 piles, les pools
    /// 1 et 2 garantissent 3 + 2 tirages d'items).
    #[test]
    fn structure_chest_drop_rolls_pending_loot() {
        data();
        let pos = (910, 64, 910);
        set_pending_chest_loot(pos, "chests/shipwreck_treasure");
        assert!(pending_chest_loot(pos).is_some());
        let mut rng = 7u32;
        let dropped = drop_at(pos, None, &mut rng);
        // Les piles de même item sont fusionnées (`fill`) : la table de
        // l'épave garantit au moins 3 + 2 items sur les pools 1 et 2.
        let total: u32 = dropped.iter().map(|s| s.count as u32).sum();
        assert!(total >= 5, "butin de l'épave ({total} items)");
        assert!(dropped.iter().all(|s| !s.is_empty()));
        assert_eq!(pending_chest_loot(pos), None, "table consommée au drop");
        assert!(!is_registered(pos));
        // Position sans table : rien.
        assert!(drop_at((911, 64, 910), None, &mut rng).is_empty());
    }

    /// Persistance : `to_saved` écrit l'index de table dans `data`
    /// (`block_entities.json` ne porte que des entiers) ; `from_saved` le
    /// relit, et ignore un index orphelin (données d'une autre version).
    #[test]
    fn saved_chest_persists_loot_table_index() {
        data();
        let index = crate::minecraft_data::loot::index_of("chests/desert_pyramid").expect("table");
        let mut c = ChestState::single();
        c.loot_table = Some(index);
        let saved = BlockEntity::Chest(c).to_saved((3, 65, 7));
        assert_eq!(saved.data.get("loot_table").copied(), Some(index as i64));

        // Aller-retour JSON (`block_entities.json`) : table conservée.
        let json = serde_json::to_string(&saved).unwrap();
        assert!(json.contains("\"loot_table\""), "{json}");
        let back: crate::saves::SavedBlockEntity = serde_json::from_str(&json).unwrap();
        let (_, be) = from_saved(&back).unwrap();
        assert_eq!(be, BlockEntity::Chest(c));

        // Index orphelin → ignoré (aucune table posée).
        let mut orphan = saved;
        orphan.data.insert("loot_table".to_string(), 60_000);
        match from_saved(&orphan).unwrap().1 {
            BlockEntity::Chest(c) => assert_eq!(c.loot_table, None),
            other => panic!("coffre attendu, obtenu {other:?}"),
        }
    }

    /// Graine de butin : `LootTableSeed` persiste, se transfère depuis la
    /// carte d'attente et rend le tirage déterministe sans consommer le RNG
    /// du monde (Vanilla `withOptionalRandomSeed`).
    #[test]
    fn loot_table_seed_persiste_transfere_et_rend_le_tirage_deterministe() {
        let _guard = test_lock();
        data();
        let index = crate::minecraft_data::loot::index_of("chests/desert_pyramid").expect("table");
        let seed = 0x1234_5678_9ABC_DEF0i64;
        let mut c = ChestState::single();
        c.loot_table = Some(index);
        c.loot_table_seed = seed;
        let saved = BlockEntity::Chest(c).to_saved((0, 64, 9001));
        assert_eq!(saved.data.get("loot_table").copied(), Some(index as i64));
        assert_eq!(saved.data.get("loot_table_seed").copied(), Some(seed));
        let json = serde_json::to_string(&saved).unwrap();
        let back: crate::saves::SavedBlockEntity = serde_json::from_str(&json).unwrap();
        let (_, be) = from_saved(&back).unwrap();
        assert_eq!(be, BlockEntity::Chest(c));

        // Même graine + RNG ambiant différent ⇒ même contenu ; RNG intact.
        let unpack = |world_rng_seed: u32| {
            let mut state = c;
            let mut rng = world_rng_seed;
            assert!(state.unpack_loot(&mut rng));
            (state.slots, state.loot_table, state.loot_table_seed, rng)
        };
        let (slots_a, table_a, seed_a, rng_a) = unpack(11);
        let (slots_b, table_b, seed_b, rng_b) = unpack(99);
        assert_eq!(slots_a, slots_b, "tirage identique malgré un RNG monde différent");
        assert_eq!((table_a, seed_a), (None, 0));
        assert_eq!((rng_a, rng_b), (11, 99), "le RNG du monde n'est pas consommé");
        assert!(slots_a.iter().any(|s| !s.is_empty()));

        // Transfert depuis `pending_loot` (coffre de structure ou template).
        let pos = (9002, 64, 9002);
        set_pending_chest_loot_with_seed(pos, "chests/desert_pyramid", seed);
        let state = take_chest(pos, None);
        assert_eq!(state.loot_table, Some(index));
        assert_eq!(state.loot_table_seed, seed);
        assert_eq!(pending_chest_loot(pos), None);
    }

    // ─────────────── Panneaux, tonneaux, spawners, feux de camp ──────────────

    /// Registre : les quatre nouveaux types s'enregistrent, se listent par
    /// `positions_of` et s'oublient comme les anciens.
    #[test]
    fn registry_round_trip_new_kinds() {
        let sign_pos = (103, 64, -20);
        let barrel_pos = (104, 64, -20);
        let spawner_pos = (105, 64, -20);
        let campfire_pos = (106, 64, -20);

        let mut s = SignState::default();
        s.set_line(true, 0, "salut");
        store(sign_pos, BlockEntity::Sign(s));
        store(barrel_pos, BlockEntity::Barrel(BarrelState::single()));
        let mut sp = SpawnerState::default();
        sp.set_entity(crate::entity::registry::MobKind::CaveSpider);
        store(spawner_pos, BlockEntity::Spawner(sp));
        store(
            campfire_pos,
            BlockEntity::Campfire(CampfireState::new(false)),
        );

        assert_eq!(kind_at(sign_pos), Some(BlockEntityKind::Sign));
        assert_eq!(kind_at(barrel_pos), Some(BlockEntityKind::Barrel));
        assert_eq!(kind_at(spawner_pos), Some(BlockEntityKind::Spawner));
        assert_eq!(kind_at(campfire_pos), Some(BlockEntityKind::Campfire));

        assert!(positions_of(BlockEntityKind::Sign).contains(&sign_pos));
        assert!(positions_of(BlockEntityKind::Barrel).contains(&barrel_pos));
        assert!(positions_of(BlockEntityKind::Spawner).contains(&spawner_pos));
        assert!(positions_of(BlockEntityKind::Campfire).contains(&campfire_pos));

        // `get` (lecture seule, pour le rendu) ne retire pas l'état.
        match get(sign_pos) {
            Some(BlockEntity::Sign(s)) => assert_eq!(s.front[0], "salut"),
            other => panic!("panneau attendu, obtenu {other:?}"),
        }
        assert!(is_registered(sign_pos));

        match take(campfire_pos) {
            Some(BlockEntity::Campfire(c)) => assert!(!c.is_lit()),
            other => panic!("feu de camp attendu, obtenu {other:?}"),
        }
        assert!(forget(sign_pos));
        assert!(forget(barrel_pos));
        assert!(forget(spawner_pos));
        assert!(!forget(campfire_pos), "déjà repris par `take`");
    }

    /// Persistance : panneau (texte unicode), tonneau (table), générateur
    /// (entité + compteurs) et feu de camp (slots + progression + `lit`)
    /// survivent à `to_saved` → JSON → `from_saved`.
    #[test]
    fn saved_round_trip_new_kinds() {
        data();
        // Panneau : 4 lignes avant/arrière, texte unicode, cirage.
        let mut s = SignState::default();
        s.set_line(true, 0, "éàç û");
        s.set_line(false, 2, "dos");
        s.waxed = true;
        let saved = BlockEntity::Sign(s.clone()).to_saved((20, 64, 20));
        assert_eq!(saved.kind, "sign");
        assert!(saved.slots.is_empty(), "un panneau n'a pas de slots");
        let json = serde_json::to_string(&saved).unwrap();
        let back: crate::saves::SavedBlockEntity = serde_json::from_str(&json).unwrap();
        let (pos, be) = from_saved(&back).unwrap();
        assert_eq!(pos, (20, 64, 20));
        assert_eq!(be, BlockEntity::Sign(s));

        // Tonneau : 27 slots + index de table.
        let index =
            crate::minecraft_data::loot::index_of("chests/pillager_outpost").expect("table");
        let mut b = BarrelState::single();
        b.slots[3] = ItemStack::new(BLOCK_STONE, 4);
        b.loot_table = Some(index);
        let saved = BlockEntity::Barrel(b).to_saved((21, 64, 20));
        assert_eq!(saved.kind, "barrel");
        let (_, be) = from_saved(&saved).unwrap();
        assert_eq!(be, BlockEntity::Barrel(b));

        // Générateur : entité (index stable) + délais.
        let mut sp = SpawnerState::default();
        sp.set_entity(crate::entity::registry::MobKind::CaveSpider);
        sp.spawn_delay = 17;
        let saved = BlockEntity::Spawner(sp.clone()).to_saved((22, 64, 20));
        assert_eq!(saved.kind, "spawner");
        assert_eq!(
            saved.data.get("entity").copied(),
            Some(spawner::entity_index(
                crate::entity::registry::MobKind::CaveSpider
            ))
        );
        let (_, be) = from_saved(&saved).unwrap();
        assert_eq!(be, BlockEntity::Spawner(sp));

        // Feu de camp : slots + compteurs + `lit`.
        let mut c = CampfireState::new(false);
        c.slots[0] = ItemStack::new(BLOCK_STONE, 1);
        c.cooking_progress[0] = 42;
        c.cooking_time[0] = CAMPFIRE_COOK_TIME;
        let saved = BlockEntity::Campfire(c.clone()).to_saved((23, 64, 20));
        assert_eq!(saved.kind, "campfire");
        let (_, be) = from_saved(&saved).unwrap();
        assert_eq!(be, BlockEntity::Campfire(c));

        // Type inconnu → ignoré.
        let mut unknown = saved;
        unknown.kind = "unknown_block_entity".to_string();
        assert!(from_saved(&unknown).is_none());
    }

    /// Tonneau de structure **jamais ouvert** puis cassé : la table en attente
    /// (même carte que les coffres) est tirée au drop ; un tonneau enregistré
    /// avec contenu droppe ses 27 slots.
    #[test]
    fn drop_at_rolls_barrel_loot_and_slots() {
        data();
        // Jamais ouvert : table en attente.
        let pos = (920, 64, 920);
        set_pending_chest_loot(pos, "chests/pillager_outpost");
        let mut rng = 0xDEAD_BEEFu32;
        let dropped = drop_at(pos, None, &mut rng);
        assert!(!dropped.is_empty(), "butin de l'avant-poste");
        assert_eq!(pending_chest_loot(pos), None, "table consommée");
        assert!(!is_registered(pos));

        // Enregistré : les slots tombent.
        let pos2 = (921, 64, 920);
        let mut b = BarrelState::single();
        b.slots[0] = ItemStack::new(BLOCK_STONE, 3);
        b.slots[26] = ItemStack::new(BLOCK_OAK_PLANKS, 1);
        store(pos2, BlockEntity::Barrel(b));
        let dropped = drop_at(pos2, None, &mut rng);
        assert_eq!(dropped.len(), 2);
        assert!(!is_registered(pos2));
    }

    /// Feu de camp cassé : slots **et** items cuits en attente tombent
    /// (`CampfireState::drain`).
    #[test]
    fn drop_at_drops_campfire_slots_and_pending_cooked_items() {
        let pos = (930, 64, 930);
        let mut c = CampfireState::new(true);
        c.slots[1] = ItemStack::new(BLOCK_STONE, 1);
        c.pending_drops.push(ItemStack::new(BLOCK_OAK_PLANKS, 2));
        store(pos, BlockEntity::Campfire(c));
        let mut rng = 1u32;
        let dropped = drop_at(pos, None, &mut rng);
        assert_eq!(dropped.len(), 2, "slot + item cuit en attente");
        assert!(!is_registered(pos));
    }

    /// **Régression** : sans partenaire, le drop d'une position quelconque ne
    /// vide **jamais** un coffre voisin (l'ancien sondage latéral le faisait
    /// pour tout type de block entity cassé).
    #[test]
    fn drop_at_without_partner_never_drains_neighbor_chest() {
        let pos = (940, 64, 940);
        let neighbor = (941, 64, 940);
        let mut c = ChestState::single();
        c.slots[0] = ItemStack::new(BLOCK_STONE, 5);
        store(neighbor, BlockEntity::Chest(c));
        let mut rng = 1u32;
        assert!(drop_at(pos, None, &mut rng).is_empty(), "rien ici");
        assert!(is_registered(neighbor), "le coffre voisin est conservé");
        forget(neighbor);

        // Avec partenaire (vraie paire), l'état est bien résolu.
        let mut pair = ChestState::double();
        pair.slots[0] = ItemStack::new(BLOCK_STONE, 5);
        store_chest(pos, Some(neighbor), pair);
        let dropped = drop_at(pos, Some(neighbor), &mut rng);
        assert_eq!(dropped.len(), 1);
        assert_eq!(dropped[0].count, 5);
        assert!(!is_registered(neighbor));
    }

    /// `drain_spawner_waves` / `drain_campfire_drops` : les effets différés du
    /// tick sont bien extraits du registre (l'app les convertit ensuite).
    #[test]
    fn drain_helpers_extract_pending_effects() {
        // Sérialisé avec `app::containers` : un `tick_block_entity_step`
        // parallèle drainerait ces effets.
        let _guard = test_lock();
        let spawner_pos = (950, 64, 950);
        let campfire_pos = (951, 64, 950);
        // Vague forgée à la main (le tick la pose ; ici on teste le drain).
        let mut sp = SpawnerState::default();
        sp.set_entity(crate::entity::registry::MobKind::CaveSpider);
        sp.spawn_delay = 0;
        let mut rng = crate::world::gen::rng::LegacyRandomSource::new(7);
        sp.tick(spawner_pos, Some([950.5, 64.5, 950.5]), &mut rng);
        store(spawner_pos, BlockEntity::Spawner(sp));
        let waves = drain_spawner_waves();
        let wave = waves
            .iter()
            .find(|w| w.pos == spawner_pos)
            .expect("vague drainée");
        assert_eq!(wave.kind, crate::entity::registry::MobKind::CaveSpider);
        assert!(drain_spawner_waves().is_empty(), "drainée une seule fois");

        let mut c = CampfireState::new(true);
        c.pending_drops.push(ItemStack::new(BLOCK_STONE, 1));
        store(campfire_pos, BlockEntity::Campfire(c));
        let drops = drain_campfire_drops();
        assert!(drops
            .iter()
            .any(|(p, s)| *p == campfire_pos && s.count == 1));
        assert!(drain_campfire_drops().is_empty(), "drainée une seule fois");

        forget(spawner_pos);
        forget(campfire_pos);
    }

    // ──────────────── Distributeurs / goutteurs (9 slots) ────────────────────

    /// Registre + persistance : les distributeurs et goutteurs s'enregistrent,
    /// se distinguent par leur type et survivent à l'aller-retour JSON.
    #[test]
    fn registry_round_trip_dispenser_and_dropper() {
        let _guard = test_lock();
        data();
        let disp_pos = (110, 64, -20);
        let drop_pos = (111, 64, -20);
        let mut d = DispenserState::new(false);
        d.slots[2] = ItemStack::new(BLOCK_STONE, 9);
        store(disp_pos, BlockEntity::Dispenser(d));
        let mut g = DispenserState::new(true);
        g.slots[8] = ItemStack::new(BLOCK_OAK_PLANKS, 1);
        store(drop_pos, BlockEntity::Dispenser(g));

        assert_eq!(kind_at(disp_pos), Some(BlockEntityKind::Dispenser));
        assert_eq!(kind_at(drop_pos), Some(BlockEntityKind::Dropper));
        assert_eq!(BlockEntityKind::Dispenser.name(), "dispenser");
        assert_eq!(BlockEntityKind::Dropper.name(), "dropper");
        assert_eq!(
            BlockEntityKind::from_name("dispenser"),
            Some(BlockEntityKind::Dispenser)
        );
        assert_eq!(
            BlockEntityKind::from_name("dropper"),
            Some(BlockEntityKind::Dropper)
        );
        assert!(!BlockEntityKind::Dispenser.has_server_tick());

        // `slots()` expose les 9 slots ; `drain` vide.
        match get(disp_pos) {
            Some(be) => {
                assert_eq!(be.slots().len(), DISPENSER_SLOTS);
                assert_eq!(be.slots()[2].count, 9);
            }
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }

        // Aller-retour JSON (`block_entities.json`).
        let saved = get(drop_pos).unwrap().to_saved(drop_pos);
        assert_eq!(saved.kind, "dropper");
        let json = serde_json::to_string(&saved).unwrap();
        let back: crate::saves::SavedBlockEntity = serde_json::from_str(&json).unwrap();
        let (pos, be) = from_saved(&back).unwrap();
        assert_eq!(pos, drop_pos);
        match be {
            BlockEntity::Dispenser(d) => {
                assert!(d.dropper, "le goutteur reste un goutteur");
                assert_eq!(d.slots[8].id, BLOCK_OAK_PLANKS);
            }
            other => panic!("goutteur attendu, obtenu {other:?}"),
        }

        // Table de butin persistée (index stable) et relue.
        let index = crate::minecraft_data::loot::index_of("chests/desert_pyramid").expect("table");
        let mut looted = DispenserState::new(false);
        looted.loot_table = Some(index);
        let saved = BlockEntity::Dispenser(looted).to_saved((112, 64, -20));
        assert_eq!(saved.data.get("loot_table").copied(), Some(index as i64));
        match from_saved(&saved).unwrap().1 {
            BlockEntity::Dispenser(d) => assert_eq!(d.loot_table, Some(index)),
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }

        assert!(forget(disp_pos));
        assert!(forget(drop_pos));
    }

    /// Bibliothèque sculptée + pot décoré : registre, JSON et drop.
    #[test]
    fn registry_round_trip_chiseled_bookshelf_and_pot() {
        let _guard = test_lock();
        data();
        let shelf_pos = (120, 64, -20);
        let pot_pos = (121, 64, -20);
        let book = ItemStack::new_item(
            crate::minecraft_data::item_id_u16("book").expect("book"),
            1,
        );
        let enchanted = ItemStack::new_item(
            crate::minecraft_data::item_id_u16("enchanted_book").expect("enchanted_book"),
            1,
        );
        let mut shelf = ChiseledBookShelfState::new();
        assert!(shelf.set_item(0, book));
        assert!(shelf.set_item(5, enchanted));
        store(shelf_pos, BlockEntity::ChiseledBookShelf(shelf));

        assert_eq!(
            kind_at(shelf_pos),
            Some(BlockEntityKind::ChiseledBookShelf)
        );
        assert_eq!(
            BlockEntityKind::from_name("chiseled_bookshelf"),
            Some(BlockEntityKind::ChiseledBookShelf)
        );
        assert!(!BlockEntityKind::ChiseledBookShelf.has_server_tick());
        assert_eq!(get(shelf_pos).unwrap().slots().len(), BOOKSHELF_SLOTS);
        assert!(get(shelf_pos)
            .unwrap()
            .slots()
            .iter()
            .any(|s| !s.is_empty()));

        let saved = get(shelf_pos).unwrap().to_saved(shelf_pos);
        assert_eq!(saved.kind, "chiseled_bookshelf");
        assert_eq!(
            saved.data.get("last_interacted_slot").copied(),
            Some(5)
        );
        let json = serde_json::to_string(&saved).unwrap();
        let back: crate::saves::SavedBlockEntity = serde_json::from_str(&json).unwrap();
        let (pos, be) = from_saved(&back).unwrap();
        assert_eq!(pos, shelf_pos);
        match be {
            BlockEntity::ChiseledBookShelf(s) => {
                assert_eq!(s.count(), 2);
                assert!(!s.slots[0].is_empty());
                assert!(!s.slots[5].is_empty());
                assert_eq!(s.last_interacted_slot, 5);
                assert_eq!(s.comparator_signal(), 6);
            }
            other => panic!("bibliothèque attendue, obtenu {other:?}"),
        }

        // Casse : `drop_at` rend les deux livres et oublie l'état.
        let mut rng = 1u32;
        let dropped = drop_at(shelf_pos, None, &mut rng);
        assert_eq!(dropped.len(), 2, "un livre par slot");
        assert!(!is_registered(shelf_pos));

        // Pot décoré : NBT `sherds` (ordre back, left, right, front).
        let pot = PotDecorations {
            back: "heart_pottery_sherd".into(),
            left: "brick".into(),
            right: "skull_pottery_sherd".into(),
            front: "snort_pottery_sherd".into(),
        };
        store(pot_pos, BlockEntity::DecoratedPot(pot.clone()));
        assert_eq!(kind_at(pot_pos), Some(BlockEntityKind::DecoratedPot));
        assert!(!BlockEntityKind::DecoratedPot.has_server_tick());
        assert!(get(pot_pos).unwrap().slots().is_empty());
        let saved = get(pot_pos).unwrap().to_saved(pot_pos);
        assert_eq!(saved.kind, "decorated_pot");
        assert_eq!(
            saved.extra.get(decorated_pot::TAG_SHERDS),
            Some(&pot.to_saved_extra())
        );
        let json = serde_json::to_string(&saved).unwrap();
        let back: crate::saves::SavedBlockEntity = serde_json::from_str(&json).unwrap();
        let (pos, be) = from_saved(&back).unwrap();
        assert_eq!(pos, pot_pos);
        assert_eq!(be, BlockEntity::DecoratedPot(pot));

        // `drop_at` d'un pot ne jette aucun contenu (pas d'inventaire 1.20.1).
        let mut rng = 1u32;
        assert!(drop_at(pot_pos, None, &mut rng).is_empty());
    }

    /// Casse d'un distributeur : `drop_at` rend ses 9 slots.
    #[test]
    fn drop_at_drops_dispenser_contents() {
        let pos = (960, 64, 960);
        let mut d = DispenserState::new(false);
        d.slots[0] = ItemStack::new(BLOCK_STONE, 4);
        d.slots[8] = ItemStack::new(BLOCK_OAK_PLANKS, 2);
        store(pos, BlockEntity::Dispenser(d));
        let mut rng = 1u32;
        let dropped = drop_at(pos, None, &mut rng);
        assert_eq!(dropped.len(), 2, "les deux piles tombent");
        assert!(!is_registered(pos));
    }

    /// Casse d'un distributeur de structure jamais ouvert : la table en
    /// attente est tirée au drop puis consommée (pas de second tirage), et une
    /// table déjà portée par l'état n'est pas complétée par l'attente.
    #[test]
    fn drop_at_unpacks_dispenser_loot_once() {
        data();
        let _guard = test_lock();
        let pos = (961, 64, 960);
        set_pending_chest_loot(pos, "chests/desert_pyramid");
        let mut d = DispenserState::new(false);
        store(pos, BlockEntity::Dispenser(d));
        let mut rng = 0x1234_5678u32;
        let dropped = drop_at(pos, None, &mut rng);
        assert!(!dropped.is_empty(), "butin tiré à la casse");
        assert_eq!(pending_chest_loot(pos), None, "attente consommée");
        assert!(!is_registered(pos));
        assert!(
            drop_at(pos, None, &mut rng).is_empty(),
            "aucun second tirage"
        );

        // État du registre déjà porteur d'une table + attente résiduelle :
        // l'attente est consommée sans écraser la table de l'état.
        let index = crate::minecraft_data::loot::index_of("chests/desert_pyramid")
            .expect("table");
        let pos2 = (962, 64, 960);
        let mut d = DispenserState::new(false);
        d.loot_table = Some(index);
        store(pos2, BlockEntity::Dispenser(d));
        set_pending_chest_loot(pos2, "chests/desert_pyramid");
        let dropped = drop_at(pos2, None, &mut rng);
        assert!(!dropped.is_empty());
        assert_eq!(pending_chest_loot(pos2), None);
    }

    // ─────────── Comparateurs : sortie analogique des conteneurs ─────────────

    /// `getRedstoneSignalFromContainer` : 0 conteneur vide, 1 à 15 selon le
    /// remplissage, 15 plein — pour chaque famille de conteneurs.
    #[test]
    fn container_signals_match_vanilla_formula() {
        data();
        let _guard = test_lock();
        let mut world = World::with_seed(3);
        // Positions de test dans le chunk (62, 62) : le registre global est
        // partagé par les tests parallèles, les positions restent uniques.
        world.chunks.insert(
            (62, 62),
            std::sync::Arc::new(std::sync::Mutex::new(crate::world::chunk::Chunk::new(
                62, 62,
            ))),
        );

        let stone = BLOCK_STONE;

        // Coffre simple (27 slots) : vide → 0 ; 1 pierre → 1 ; plein → 15.
        let chest_pos = (992, 64, 1000);
        world.set_block_world(
            chest_pos.0,
            chest_pos.1,
            chest_pos.2,
            crate::minecraft_data::id_by_name("chest").unwrap(),
        );
        assert_eq!(
            container_signal_at(&world, chest_pos),
            Some(0),
            "coffre vide"
        );
        let mut c = ChestState::single();
        c.slots[0] = ItemStack::new(stone, 1);
        store(chest_pos, BlockEntity::Chest(c));
        assert_eq!(container_signal_at(&world, chest_pos), Some(1), "1 item");
        let mut full = ChestState::single();
        for s in full.slots.iter_mut() {
            *s = ItemStack::new(stone, MAX_STACK);
        }
        store(chest_pos, BlockEntity::Chest(full));
        assert_eq!(
            container_signal_at(&world, chest_pos),
            Some(15),
            "coffre plein"
        );

        // Coffre double : l'état vit à la clé canonique (moitié ouest).
        let west = (994, 64, 1000);
        let east = (995, 64, 1000);
        world.set_block_world(
            west.0,
            west.1,
            west.2,
            crate::minecraft_data::id_by_name("chest").unwrap(),
        );
        world.set_block_world(
            east.0,
            east.1,
            east.2,
            crate::minecraft_data::id_by_name("chest").unwrap(),
        );
        let mut d = ChestState::double();
        d.slots[53] = ItemStack::new(stone, MAX_STACK);
        store_chest(west, Some(east), d);
        let signal_west = container_signal_at(&world, west);
        let signal_east = container_signal_at(&world, east);
        assert!(
            signal_west.is_some() && signal_west == signal_east,
            "les deux moitiés lisent le couple"
        );

        // Hopper (5 slots) : 1 item → 1 ; plein → 15.
        let hopper_pos = (996, 64, 1000);
        world.set_block_world(
            hopper_pos.0,
            hopper_pos.1,
            hopper_pos.2,
            crate::minecraft_data::id_by_name("hopper").unwrap(),
        );
        assert_eq!(
            container_signal_at(&world, hopper_pos),
            Some(0),
            "hopper vide (jamais ouvert)"
        );
        let mut h = HopperState::default();
        h.slots[0] = ItemStack::new(stone, 1);
        store(hopper_pos, BlockEntity::Hopper(h));
        assert_eq!(container_signal_at(&world, hopper_pos), Some(1));
        let mut h = HopperState::default();
        for s in h.slots.iter_mut() {
            *s = ItemStack::new(stone, MAX_STACK);
        }
        store(hopper_pos, BlockEntity::Hopper(h));
        assert_eq!(
            container_signal_at(&world, hopper_pos),
            Some(15),
            "hopper plein"
        );

        // Fourneau (3 slots) : 1 minerai → 1.
        let furnace_pos = (997, 64, 1000);
        world.set_block_world(
            furnace_pos.0,
            furnace_pos.1,
            furnace_pos.2,
            crate::minecraft_data::id_by_name("furnace").unwrap(),
        );
        let mut f = FurnaceState::default();
        f.slots[crate::container::SLOT_INPUT] = ItemStack::new(BLOCK_IRON_ORE, 1);
        store(furnace_pos, BlockEntity::Furnace(f));
        assert_eq!(container_signal_at(&world, furnace_pos), Some(1));

        // Distributeur et goutteur : même formule.
        let disp_pos = (998, 64, 1000);
        world.set_block_world(
            disp_pos.0,
            disp_pos.1,
            disp_pos.2,
            crate::minecraft_data::id_by_name("dispenser").unwrap(),
        );
        assert_eq!(
            container_signal_at(&world, disp_pos),
            Some(0),
            "distributeur vide"
        );
        let mut d = DispenserState::new(false);
        for s in d.slots.iter_mut() {
            *s = ItemStack::new(stone, MAX_STACK);
        }
        store(disp_pos, BlockEntity::Dispenser(d));
        assert_eq!(
            container_signal_at(&world, disp_pos),
            Some(15),
            "distributeur plein"
        );
        let drop_pos = (999, 64, 1000);
        world.set_block_world(
            drop_pos.0,
            drop_pos.1,
            drop_pos.2,
            crate::minecraft_data::id_by_name("dropper").unwrap(),
        );
        let mut g = DispenserState::new(true);
        g.slots[4] = ItemStack::new(stone, 32);
        store(drop_pos, BlockEntity::Dispenser(g));
        // 1 pile à 32/64 sur 9 slots : floor(0.0555 × 14) + 1 = 1.
        assert_eq!(container_signal_at(&world, drop_pos), Some(1));

        // Bloc non conteneur : `None` (aucune sortie comparateur).
        let stone_pos = (1000, 64, 1000);
        world.set_block_world(stone_pos.0, stone_pos.1, stone_pos.2, BLOCK_STONE);
        assert_eq!(container_signal_at(&world, stone_pos), None);

        // Bibliothèque sculptée : `lastInteractedSlot + 1` (pas la formule de
        // remplissage). Un livre au slot 3 → 4, même avec 1/6 d'occupation.
        let shelf_pos = (1001, 64, 1000);
        world.set_block_world(
            shelf_pos.0,
            shelf_pos.1,
            shelf_pos.2,
            crate::minecraft_data::id_by_name("chiseled_bookshelf").unwrap(),
        );
        assert_eq!(container_signal_at(&world, shelf_pos), Some(0));
        let mut shelf = ChiseledBookShelfState::new();
        assert!(shelf.set_item(
            3,
            ItemStack::new_item(crate::minecraft_data::item_id_u16("book").unwrap(), 1)
        ));
        store(shelf_pos, BlockEntity::ChiseledBookShelf(shelf));
        assert_eq!(container_signal_at(&world, shelf_pos), Some(4));

        for pos in [
            chest_pos,
            west,
            east,
            hopper_pos,
            furnace_pos,
            disp_pos,
            drop_pos,
            shelf_pos,
        ] {
            forget(pos);
        }
    }

    /// Formule exacte : 1 pile de 32 dans un conteneur de 9 slots →
    /// `floor((32/64)/9 × 14) + 1 = floor(0.777) + 1 = 1`.
    #[test]
    fn container_signal_formula_is_exact() {
        let mut nine = [ItemStack::EMPTY; 9];
        nine[0] = ItemStack::new(1, 32);
        assert_eq!(signal_from_slots(&nine), 1);
        // 9 slots pleins à 64 → 14 + 1 = 15.
        assert_eq!(signal_from_slots(&[ItemStack::new(1, 64); 9]), 15);
        // Un seul item (1/64 sur 9 slots) → 1.
        let mut one = [ItemStack::EMPTY; 9];
        one[0] = ItemStack::new(1, 1);
        assert_eq!(signal_from_slots(&one), 1);
        // 4 slots pleins sur 9 : (4/9 × 14) = 6.22 → 6 + 1 = 7.
        let mut four = [ItemStack::EMPTY; 9];
        for slot in four.iter_mut().take(4) {
            *slot = ItemStack::new(1, 64);
        }
        assert_eq!(signal_from_slots(&four), 7);
        // Un conteneur d'un seul slot à moitié plein : 0.5 × 14 = 7 → 7 + 1 = 8.
        assert_eq!(signal_from_slots(&[ItemStack::new(1, 32)]), 8);
        assert_eq!(signal_from_slots(&[]), 0);
        assert_eq!(signal_from_slots(&[ItemStack::EMPTY]), 0);
    }

    // ───────────────── Snapshot et accesseurs de rendu ──────────────────────

    /// `snapshot_all` retourne une copie triée sans retirer l'état du registre
    /// (lecture seule pour le rendu) ; un registre vide donne une liste vide.
    #[test]
    fn snapshot_all_shared_voit_les_mutations_triees() {
        let p0 = (100_000, 64, 0);
        let p1 = (100_001, 64, 0);
        forget(p0);
        forget(p1);
        store(p1, BlockEntity::Sign(sign::SignState::default()));
        store(p0, BlockEntity::Sign(sign::SignState::default()));
        let snap = snapshot_all_shared();
        let i0 = snap.iter().position(|(p, _)| *p == p0);
        let i1 = snap.iter().position(|(p, _)| *p == p1);
        assert!(i0.is_some() && i1.is_some(), "les deux panneaux sont présents");
        assert!(i0.unwrap() < i1.unwrap(), "instantané trié par position");
        // Une mutation en place (`with_entity_mut` → `get_mut` → `touch`)
        // produit un nouvel instantané qui reflète la nouvelle valeur.
        let changed = with_entity_mut(p0, |be| {
            if let BlockEntity::Sign(s) = be {
                s.set_line(true, 0, "modifie");
                true
            } else {
                false
            }
        });
        assert_eq!(changed, Some(true));
        let snap2 = snapshot_all_shared();
        let updated = snap2
            .iter()
            .find(|(p, _)| *p == p0)
            .and_then(|(_, be)| match be {
                BlockEntity::Sign(s) => Some(s.front[0] == "modifie"),
                _ => None,
            });
        assert_eq!(updated, Some(true));
        forget(p0);
        forget(p1);
    }

    /// Le snapshot de rendu partagé n'est pas invalidé par les mutations de
    /// valeur des types non rendus (fourneau qui cuit à chaque tick), mais
    /// l'est immédiatement par une mutation d'un type rendu (panneau).
    #[test]
    fn snapshot_partage_ignore_mutation_fourneau_mais_pas_panneau() {
        let _guard = test_lock();
        data();
        clear_registry();
        let sign_pos = (100_100, 64, 0);
        let furnace_pos = (100_101, 64, 0);
        store(sign_pos, BlockEntity::Sign(sign::SignState::default()));
        let mut furnace = FurnaceState::default();
        let raw_iron = crate::minecraft_data::item_id_u16("raw_iron").expect("raw_iron");
        let coal = crate::minecraft_data::item_id_u16("coal").expect("coal");
        furnace.slots[crate::container::furnace::SLOT_INPUT] =
            ItemStack::new_item(raw_iron, 1);
        furnace.slots[crate::container::furnace::SLOT_FUEL] = ItemStack::new_item(coal, 1);
        store(furnace_pos, BlockEntity::Furnace(furnace));

        let snap0 = snapshot_all_shared();
        for _ in 0..3 {
            tick_all();
        }
        let changed = with_entity_mut(furnace_pos, |be| match be {
            BlockEntity::Furnace(f) => f.cooking_progress > 0 || f.lit_time > 0,
            _ => false,
        });
        assert_eq!(changed, Some(true), "le fourneau a bien avancé");
        let snap1 = snapshot_all_shared();
        assert!(
            std::sync::Arc::ptr_eq(&snap0, &snap1),
            "les mutations du fourneau ne doivent pas invalider le snapshot de rendu"
        );

        let changed = with_entity_mut(sign_pos, |be| match be {
            BlockEntity::Sign(s) => {
                s.set_line(true, 0, "modifie");
                true
            }
            _ => false,
        });
        assert_eq!(changed, Some(true));
        let snap2 = snapshot_all_shared();
        assert!(
            !std::sync::Arc::ptr_eq(&snap0, &snap2),
            "un panneau modifié doit invalider le snapshot"
        );
        let updated = snap2.iter().find(|(p, _)| *p == sign_pos).and_then(|(_, be)| match be {
            BlockEntity::Sign(s) => Some(s.front[0] == "modifie"),
            _ => None,
        });
        assert_eq!(updated, Some(true));
        clear_registry();
    }

    /// Le snapshot de rendu ne contient que les types lus par la passe block
    /// entity (`RENDER_VISIBLE_KINDS`) : les fourneaux/hoppers restent dans le
    /// registre complet mais ne sont ni exposés ni clonés dans le snapshot
    /// partagé ; un bloc suspect (brossable) y figure et sa mutation de
    /// brossage invalide le cache (le rendu de l'item dépassant est mis à
    /// jour).
    #[test]
    fn snapshot_partage_filtre_les_types_non_rendus_et_suit_le_brossage() {
        let _guard = test_lock();
        data();
        clear_registry();
        let sign_pos = (100_200, 64, 0);
        let furnace_pos = (100_201, 64, 0);
        let brushable_pos = (100_202, 64, 0);
        store(sign_pos, BlockEntity::Sign(sign::SignState::default()));
        store(furnace_pos, BlockEntity::Furnace(FurnaceState::default()));
        store(brushable_pos, BlockEntity::Brushable(brushable::BrushableState::new()));

        let snap0 = snapshot_all_shared();
        assert!(snap0.iter().any(|(p, _)| *p == sign_pos), "panneau rendu présent");
        assert!(
            snap0.iter().any(|(p, _)| *p == brushable_pos),
            "bloc suspect rendu présent"
        );
        assert!(
            !snap0.iter().any(|(p, _)| *p == furnace_pos),
            "fourneau non rendu absent du snapshot partagé"
        );
        assert_eq!(snap0.len(), 2);

        // Brossage : mutation de valeur du bloc suspect → nouvel instantané.
        let changed = with_entity_mut(brushable_pos, |be| match be {
            BlockEntity::Brushable(b) => {
                b.brush_count = 3;
                true
            }
            _ => false,
        });
        assert_eq!(changed, Some(true));
        let snap1 = snapshot_all_shared();
        assert!(
            !std::sync::Arc::ptr_eq(&snap0, &snap1),
            "le brossage d'un bloc suspect invalide le snapshot de rendu"
        );
        let dusted = snap1
            .iter()
            .find(|(p, _)| *p == brushable_pos)
            .and_then(|(_, be)| match be {
                BlockEntity::Brushable(b) => Some(b.completion_state()),
                _ => None,
            });
        assert_eq!(dusted, Some(2), "état de brossage mis à jour (3 brossages → 2)");

        // La lecture complète reste exhaustive (tous types).
        assert_eq!(snapshot_all().len(), 3);
        clear_registry();
    }

    /// **Mesure reproductible** (`#[ignore]`) : reconstruction du snapshot de
    /// rendu après une mutation visuelle, avec 2 000 fourneaux/hoppers non
    /// rendus + 100 panneaux. Avant : parcours et clone de tout le registre.
    /// Après : parcours du seul index `RENDER_VISIBLE_KINDS`.
    /// `cargo test --bin minecraft_rs --profile test bench_snapshot_filtre_types_rendus -- --ignored --nocapture --test-threads=1`
    #[test]
    #[ignore]
    fn bench_snapshot_filtre_types_rendus() {
        data();
        clear_registry();
        for i in 0..2000 {
            store((i, 64, 0), BlockEntity::Furnace(FurnaceState::default()));
        }
        for i in 0..100 {
            store(
                (i, 65, 0),
                BlockEntity::Sign(sign::SignState::default()),
            );
        }
        let sign_pos = (0, 65, 0);
        let iterations = 200usize;
        // Référence « ancien coût » : clone + tri de tout le registre
        // (4 200 entrées) après forçage de l'epoch.
        let mut best_old = f64::INFINITY;
        let mut best_new = f64::INFINITY;
        let mut sink = 0usize;
        for _ in 0..5 {
            let start = std::time::Instant::now();
            for n in 0..iterations {
                let reg = registry().lock().unwrap();
                let mut out: Vec<(Pos, BlockEntity)> = reg
                    .entries
                    .iter()
                    .map(|(&pos, be)| (pos, be.clone()))
                    .collect();
                out.sort_by_key(|(pos, _)| *pos);
                sink += out.len();
                drop(reg);
                let _ = n;
                // Forcer l'invalidation du cache partagé pour mesurer une
                // reconstruction complète à chaque itération.
                if let Ok(mut cache) = snapshot_cache().lock() {
                    cache.epoch = None;
                }
            }
            best_old = best_old.min(start.elapsed().as_secs_f64() * 1000.0);
        }
        for _ in 0..5 {
            let start = std::time::Instant::now();
            for _ in 0..iterations {
                // Mutation visuelle du panneau : bump `render_epoch`.
                with_entity_mut(sign_pos, |be| {
                    if let BlockEntity::Sign(s) = be {
                        s.front_glowing = !s.front_glowing;
                        true
                    } else {
                        false
                    }
                });
                let snap = snapshot_all_shared();
                sink += snap.len();
            }
            best_new = best_new.min(start.elapsed().as_secs_f64() * 1000.0);
        }
        std::hint::black_box(sink);
        println!(
            "[SNAPSHOT-FILTRE] {iterations} reconstructions (2000 fourneaux + 100 panneaux) : ancien parcours complet {best_old:.3} ms, index types rendus {best_new:.3} ms (×{:.1})",
            best_old / best_new.max(1e-9)
        );
        clear_registry();
    }

    /// Mesure reproductible : 2000 panneaux + 10 fourneaux actifs, `tick_all`
    /// + snapshot à chaque itération. Compare le clone complet systématique
    /// (`snapshot_all`) au cache partagé insensible aux fourneaux.
    /// `cargo test --bin minecraft_rs --profile test bench_snapshot_fourneau_actif -- --ignored --nocapture --test-threads=1`
    #[test]
    #[ignore]
    fn bench_snapshot_fourneau_actif() {
        data();
        clear_registry();
        for i in 0..2000 {
            store(
                (i, 64, 0),
                BlockEntity::Sign(sign::SignState::default()),
            );
        }
        let raw_iron = crate::minecraft_data::item_id_u16("raw_iron").expect("raw_iron");
        let coal = crate::minecraft_data::item_id_u16("coal").expect("coal");
        for i in 0..10 {
            let mut f = FurnaceState::default();
            f.slots[crate::container::furnace::SLOT_INPUT] =
                ItemStack::new_item(raw_iron, 64);
            f.slots[crate::container::furnace::SLOT_FUEL] =
                ItemStack::new_item(coal, 64);
            store((i, 63, 0), BlockEntity::Furnace(f));
        }
        tick_all();
        let iterations = 100usize;
        let mut acc = 0usize;
        let t0 = std::time::Instant::now();
        for _ in 0..iterations {
            tick_all();
            acc += snapshot_all().len();
        }
        let old_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let t1 = std::time::Instant::now();
        for _ in 0..iterations {
            tick_all();
            let snap = snapshot_all_shared();
            acc += snap.len();
        }
        let new_ms = t1.elapsed().as_secs_f64() * 1000.0;
        std::hint::black_box(acc);
        println!(
            "[SNAPSHOT-FOURNEAU] {iterations} itérations (2000 panneaux + 10 fourneaux actifs) : clone systématique {old_ms:.2} ms, cache partagé + tick_all {new_ms:.2} ms ({:.3} ms/iteration)",
            new_ms / iterations as f64
        );
        clear_registry();
    }

    /// Avant/après du snapshot de rendu pour 2000 panneaux (60 frames,
    /// registre inchangé) : `snapshot_all` clone les 2000 états + trie à
    /// chaque frame ; `snapshot_all_shared` réutilise l'`Arc` après la
    /// première frame.
    /// Lancer avec
    /// `cargo test --bin minecraft_rs --profile test bench_snapshot_all_partage -- --ignored --nocapture`.
    #[test]
    #[ignore = "benchmark long"]
    fn bench_snapshot_all_partage() {
        use std::time::Instant;
        clear_registry();
        for i in 0..2000 {
            store(
                (i, 64, 0),
                BlockEntity::Sign(sign::SignState::default()),
            );
        }
        let frames = 60usize;
        let mut sink = 0usize;
        let start = Instant::now();
        for _ in 0..frames {
            let snap = snapshot_all();
            sink += snap.len();
        }
        let before = start.elapsed();
        let start = Instant::now();
        for _ in 0..frames {
            let snap = snapshot_all_shared();
            sink += snap.len();
        }
        let after = start.elapsed();
        eprintln!(
            "[SNAPSHOT] {frames} frames × 2000 panneaux : avant {:.3} ms, après {:.3} ms (×{:.1}), sink={sink}",
            before.as_secs_f64() * 1e3,
            after.as_secs_f64() * 1e3,
            before.as_secs_f64() / after.as_secs_f64().max(1e-9),
        );
        clear_registry();
    }

    #[test]
    fn snapshot_all_is_read_only_sorted_and_empty_safe() {
        let _guard = test_lock();
        clear_registry();
        assert!(snapshot_all().is_empty(), "registre vide : aucun op");

        let a = (1200, 64, 0);
        let b = (1199, 64, 0);
        store(a, BlockEntity::Chest(ChestState::single()));
        store(b, BlockEntity::Sign(SignState::default()));

        let snap = snapshot_all();
        assert_eq!(snap.len(), 2);
        assert_eq!(snap[0].0, b, "tri par position");
        assert_eq!(snap[1].0, a);
        assert!(
            is_registered(a) && is_registered(b),
            "snapshot non destructif"
        );
        assert_eq!(kind_at(a), Some(BlockEntityKind::Chest));
        assert_eq!(kind_at(b), Some(BlockEntityKind::Sign));

        forget(a);
        forget(b);
    }

    /// Le couvercle n'a pas d'état serveur : l'accesseur retourne `0.0` pour
    /// un coffre, `None` pour les autres positions — sans `take`.
    #[test]
    fn chest_lid_open_accessor_is_closed_and_non_destructive() {
        let _guard = test_lock();
        clear_registry();
        let pos = (1201, 64, 0);
        store(pos, BlockEntity::Chest(ChestState::single()));
        assert_eq!(chest_lid_open(pos), Some(0.0));
        assert!(is_registered(pos), "l'accesseur ne retire pas l'état");
        assert_eq!(chest_lid_open((1202, 64, 0)), None);
        forget(pos);
    }

    /// Couleur/glow : défauts Vanilla (`black`, non lumineux), puis valeurs
    /// explicites exposées au rendu.
    #[test]
    fn sign_render_accessors_default_to_vanilla_black() {
        let mut s = SignState::default();
        s.set_line(true, 0, "salut");
        assert_eq!(s.text_color(), [0.0, 0.0, 0.0, 1.0]);
        assert!(!s.is_glowing());
        assert_eq!(s.front_color_name(), "black");

        s.front_color = "red".into();
        s.front_glowing = true;
        s.back_color = "blue".into();
        s.back_glowing = true;
        assert_eq!(s.text_color(), sign::color_rgba("red"));
        assert!(s.is_glowing());
        assert_eq!(s.back_text_color(), sign::color_rgba("blue"));
        assert!(s.is_back_glowing());
    }

    /// Sauvegarde native d'un coffre contenant un item enchanté : les
    /// métadonnées (`ItemMeta`) suivent `block_entities.json` et reviennent
    /// intactes après import, y compris les champs NBT inconnus.
    #[test]
    fn native_block_entities_preserve_item_meta() {
        data();
        let _guard = test_lock();
        clear_registry();
        crate::container::clear_all_block_entity_meta();
        let pos = (1301, 64, 0);
        let sword = crate::minecraft_data::item_id_by_name("diamond_sword").unwrap() as u16;

        let mut chest = ChestState::single();
        chest.slots[0] = ItemStack {
            id: sword,
            count: 1,
            item: true,
            damage: 7,
        };
        store(pos, BlockEntity::Chest(chest));

        let mut meta = crate::minecraft_data::ItemMeta::new();
        assert!(meta.add("sharpness", 5));
        meta.damage = 7;
        meta.custom_name = Some("Lame".to_string());
        let mut metas: Vec<Option<crate::minecraft_data::ItemMeta>> =
            vec![None; ChestState::single().slots.len()];
        metas[0] = Some(meta);

        // Champ NBT inconnu (`lore`) : il doit survivre au cycle
        // import → export (c'est le compound brut qui sert de base).
        let base = mc_anvil::nbt::Tag::Compound(vec![(
            "lore".to_string(),
            Tag::String("gardé".to_string()),
        )]);
        let saved_meta = crate::saves::SavedItemMeta::from_meta_preserving(
            &metas[0].clone().unwrap(),
            Some(&base),
        );
        let entry = SavedBlockEntity {
            pos: [pos.0 as i64, pos.1 as i64, pos.2 as i64],
            kind: "chest".into(),
            slots: vec![Some(SavedStack {
                id: sword,
                count: 1,
                item: true,
                damage: None,
                meta: None,
            })],
            data: HashMap::new(),
            metas: vec![Some(saved_meta)],
            extra: HashMap::new(),
        };
        // `entry` a été construite avec un NBT qui contient le champ inconnu.
        assert!(entry.metas[0]
            .as_ref()
            .and_then(|m| m.raw_tag())
            .is_some_and(|t| t.get("lore").and_then(Tag::as_str) == Some("gardé")));

        import_all(std::slice::from_ref(&entry));
        // Le `ItemMeta` latéral est restauré (enchantement + nom + dégâts).
        let restored = crate::container::block_entity_meta_at(pos).expect("métadonnées");
        let restored = restored[0].as_ref().expect("slot 0");
        assert_eq!(restored.level("sharpness"), 5);
        assert_eq!(restored.custom_name.as_deref(), Some("Lame"));
        assert_eq!(restored.damage, 7);
        // ... et l'item porte ses dégâts.
        match get(pos) {
            Some(BlockEntity::Chest(c)) => assert_eq!(c.slots[0].damage, 7),
            other => panic!("coffre attendu, obtenu {other:?}"),
        }

        // Sauvegarde (JSON natif) puis rechargement : rien n'est perdu.
        let exported = export_all();
        let json = serde_json::to_string(&exported).unwrap();
        assert!(json.contains("sharpness"), "{json}");
        let back: Vec<SavedBlockEntity> = serde_json::from_str(&json).unwrap();
        assert_eq!(back, exported);
        import_all(&back);
        let again = export_all();
        let meta = again[0].metas[0].as_ref().expect("meta réexportée");
        assert_eq!(meta.enchantments, vec![("sharpness".to_string(), 5)]);
        assert_eq!(meta.damage, 7);
        assert_eq!(
            meta.raw_tag()
                .and_then(|t| t.get("lore").and_then(Tag::as_str).map(str::to_string)),
            Some("gardé".to_string()),
            "champ NBT inconnu préservé"
        );

        // Casse du bloc : les métadonnées sont oubliées.
        forget(pos);
        assert!(crate::container::block_entity_meta_at(pos).is_none());
        assert!(export_all().is_empty());
    }

    /// Format inline `SavedStack.meta`/`damage` prioritaire sur l'ancienne
    /// table `SavedBlockEntity.metas` ; l'export remplit les deux vues de
    /// façon cohérente (miroir legacy compris).
    #[test]
    fn saved_stack_inline_meta_prioritaire_et_export_miroir() {
        data();
        let _guard = test_lock();
        clear_registry();
        crate::container::clear_all_block_entity_meta();
        let pos = (1302, 64, 0);
        let sword = crate::minecraft_data::item_id_by_name("diamond_sword").unwrap() as u16;

        let mut inline = crate::minecraft_data::ItemMeta::new();
        assert!(inline.add("sharpness", 4));
        inline.custom_name = Some("Inline".into());
        inline.damage = 9;
        let mut legacy = crate::minecraft_data::ItemMeta::new();
        assert!(legacy.add("unbreaking", 1));
        legacy.custom_name = Some("Legacy".into());
        legacy.damage = 3;

        let entry = SavedBlockEntity {
            pos: [pos.0 as i64, pos.1 as i64, pos.2 as i64],
            kind: "chest".into(),
            slots: vec![Some(SavedStack {
                id: sword,
                count: 1,
                item: true,
                damage: Some(17),
                meta: Some(crate::saves::SavedItemMeta::from_meta(&inline)),
            })],
            data: HashMap::new(),
            metas: vec![Some(crate::saves::SavedItemMeta::from_meta(&legacy))],
            extra: HashMap::new(),
        };
        assert_eq!(import_all(&[entry]), 1);
        match get(pos) {
            Some(BlockEntity::Chest(c)) => assert_eq!(c.slots[0].damage, 17),
            other => panic!("coffre attendu, obtenu {other:?}"),
        }
        let side = crate::container::block_entity_meta_at(pos).expect("meta latérale");
        let side_meta = side[0].as_ref().expect("meta slot 0");
        assert_eq!(side_meta.custom_name.as_deref(), Some("Inline"));
        assert_eq!(side_meta.level("sharpness"), 4);
        assert_eq!(side_meta.level("unbreaking"), 0);
        assert_eq!(side_meta.damage, 17);

        let exported = export_all();
        let chest = exported
            .iter()
            .find(|e| e.pos == [pos.0 as i64, pos.1 as i64, pos.2 as i64])
            .expect("coffre exporté");
        let slot = chest.slots[0].as_ref().expect("slot inline");
        assert_eq!(slot.damage, Some(17));
        assert_eq!(
            slot.meta.as_ref().unwrap().custom_name.as_deref(),
            Some("Inline")
        );
        // Le miroir legacy ne garde pas l'ancienne source incohérente.
        assert_eq!(
            chest.metas[0].as_ref().unwrap().custom_name.as_deref(),
            Some("Inline")
        );
        assert_eq!(chest.metas[0].as_ref().unwrap().damage, 17);

        let json = serde_json::to_string(&exported).unwrap();
        let back: Vec<SavedBlockEntity> = serde_json::from_str(&json).unwrap();
        assert_eq!(import_all(&back), 1);
        match get(pos) {
            Some(BlockEntity::Chest(c)) => assert_eq!(c.slots[0].damage, 17),
            other => panic!("coffre attendu, obtenu {other:?}"),
        }
        forget(pos);
        crate::container::clear_all_block_entity_meta();
    }

    /// `LockCode` : persistance `extra.lock_key` (JSON), restauration de la
    /// table latérale par `from_saved`/`import_all`, effacement sur `forget`,
    /// et `can_unlock_at` fidèle à `BaseContainerBlockEntity.canUnlock`.
    #[test]
    fn lock_key_persists_and_unlock_semantics() {
        data();
        let _guard = test_lock();
        clear_registry();
        crate::container::clear_all_block_entity_meta();
        crate::container::brewing::clear_all_states();

        let pos = (1303, 64, 0);
        store(pos, BlockEntity::Chest(ChestState::single()));
        store_lock_code(pos, LockCode::new("code"));
        let saved = get(pos).unwrap().to_saved(pos);
        assert_eq!(
            saved.extra.get("lock_key").and_then(|v| v.as_str()),
            Some("code")
        );
        let json = serde_json::to_string(&saved).unwrap();
        let back: SavedBlockEntity = serde_json::from_str(&json).unwrap();
        clear_lock_code(pos);
        assert!(lock_code_at(pos).is_none());
        assert_eq!(import_all(&[back]), 1);
        assert_eq!(lock_code_at(pos), Some(LockCode::new("code")));
        assert!(!can_unlock_at(pos, false, None));
        assert!(!can_unlock_at(pos, false, Some("autre")));
        assert!(can_unlock_at(pos, false, Some("code")));
        assert!(can_unlock_at(pos, true, None), "spectateur toujours autorisé");

        // Une sauvegarde sans verrou efface un verrou résiduel à la position.
        store_lock_code(pos, LockCode::new("périmé"));
        let mut plain = BlockEntity::Chest(ChestState::single()).to_saved(pos);
        plain.extra.remove("lock_key");
        assert!(plain.extra.get("lock_key").is_none());
        let _ = from_saved(&plain).unwrap();
        assert!(lock_code_at(pos).is_none());
        assert!(can_unlock_at(pos, false, None), "sans verrou : ouvert");

        // Boîte de shulker : le verrou vit dans l'état et survit au JSON.
        let shulker_pos = (1304, 64, 0);
        let mut shulker = shulker_box::ShulkerBoxState::new();
        shulker.lock = LockCode::new("boîte");
        let saved = BlockEntity::ShulkerBox(shulker).to_saved(shulker_pos);
        assert_eq!(
            saved.extra.get("lock_key").and_then(|v| v.as_str()),
            Some("boîte")
        );
        let back: SavedBlockEntity = serde_json::from_str(&serde_json::to_string(&saved).unwrap())
            .unwrap();
        assert_eq!(import_all(&[back]), 1);
        assert_eq!(lock_code_at(shulker_pos), Some(LockCode::new("boîte")));
        assert!(!can_unlock_at(shulker_pos, false, None));
        assert!(can_unlock_at(shulker_pos, false, Some("boîte")));
        forget(shulker_pos);
        assert!(lock_code_at(shulker_pos).is_none());

        store_lock_code(pos, LockCode::new("code2"));
        forget(pos);
        assert!(lock_code_at(pos).is_none());
    }

    /// Panneau : couleur et glow (avant/arrière) survivent au format natif, et
    /// l'Anvil les relit/écrit sans perdre les champs inconnus.
    #[test]
    fn sign_color_and_glow_round_trip() {
        let mut s = SignState::default();
        s.set_line(true, 0, "couleur");
        s.set_line(false, 1, "dos");
        s.front_color = "red".into();
        s.front_glowing = true;
        s.back_color = "blue".into();
        s.back_glowing = true;
        s.waxed = true;
        let saved = BlockEntity::Sign(s.clone()).to_saved((30, 64, 30));
        let json = serde_json::to_string(&saved).unwrap();
        let back: SavedBlockEntity = serde_json::from_str(&json).unwrap();
        assert_eq!(from_saved(&back).unwrap().1, BlockEntity::Sign(s.clone()));

        let anvil = sign::to_anvil(None, &s, 30, 0, 30);
        let front = anvil.get("front_text").unwrap();
        assert_eq!(front.get("color").and_then(Tag::as_str), Some("red"));
        assert_eq!(front.get("has_glowing_text").and_then(Tag::as_i8), Some(1));
        let read = sign::from_anvil(&anvil);
        assert_eq!(read, s, "couleur/glow relus depuis le NBT Java");

        // Couleur modifiée après import : le NBT brut garde ses champs inconnus.
        let raw = sign::to_anvil(None, &SignState::default(), 1, 2, 3);
        let raw = match raw {
            Tag::Compound(mut entries) => {
                entries.push(("UnknownSign".to_string(), Tag::String("gardé".into())));
                Tag::Compound(entries)
            }
            other => other,
        };
        let edited = sign::to_anvil(Some(&raw), &s, 1, 2, 3);
        assert_eq!(
            edited.get("UnknownSign").and_then(Tag::as_str),
            Some("gardé")
        );
        assert_eq!(
            edited
                .get("front_text")
                .and_then(|t| t.get("color"))
                .and_then(Tag::as_str),
            Some("red")
        );
    }

    /// Alambic : import/export dans `block_entities.json` et drop du contenu à
    /// la casse (fioles de potion + ingrédient + carburant).
    #[test]
    fn brewing_stand_import_export_and_drop() {
        data();
        let _guard = test_lock();
        let pos = (71, 64, -7);
        let mut state = crate::container::brewing::BrewingState::new();
        state.set_bottle(0, Some(crate::container::brewing::BrewedPotion::water()));
        state.set_bottle(
            2,
            Some(crate::container::brewing::BrewedPotion::new(
                crate::container::brewing::PotionKind::Strength,
            )),
        );
        state.set_ingredient(ItemStack::new_item(
            crate::minecraft_data::item_id_by_name("blaze_powder").unwrap() as u16,
            1,
        ));
        state.set_fuel(ItemStack::new_item(
            crate::minecraft_data::item_id_by_name("nether_wart").unwrap() as u16,
            2,
        ));
        state.brew_time = 42;
        state.fuel_uses = 5;
        let saved = state.to_saved(pos);

        assert_eq!(import_all(&[saved.clone()]), 1);
        assert_eq!(
            crate::container::brewing::state_at(pos),
            Some(state),
            "état identique après import"
        );
        let exported = export_all();
        assert!(
            exported.iter().any(|s| s == &saved),
            "entrée alambic réexportée à l'identique"
        );

        let mut rng = 1;
        let dropped = drop_at(pos, None, &mut rng);
        assert_eq!(dropped.len(), 4, "2 fioles + ingrédient + carburant");
        assert!(
            dropped
                .iter()
                .any(|s| s.id == crate::minecraft_data::item_id_by_name("potion").unwrap() as u16),
            "au moins une fiole droppée"
        );
        assert!(crate::container::brewing::state_at(pos).is_none());
        clear_registry();
    }

    /// Bannière : pose (motifs de l'item), export/import et pile restituée.
    #[test]
    fn banner_place_export_import_roundtrip() {
        data();
        let _guard = test_lock();
        let pos = (73, 64, -9);
        let block = crate::minecraft_data::id_by_name("red_banner").unwrap();
        let meta = ItemMeta {
            patterns: vec![
                crate::minecraft_data::BannerPatternInstance::new("cre", 14),
                crate::minecraft_data::BannerPatternInstance::new("bo", 1),
            ],
            ..ItemMeta::default()
        };
        banner::place_at(pos, block, Some(&meta));
        let state = banner::state_at(pos).expect("bannière enregistrée");
        assert_eq!(state.base_color, 14);
        assert_eq!(state.patterns, meta.patterns);

        let saved = get(pos).unwrap().to_saved(pos);
        assert_eq!(saved.kind, "banner");
        assert_eq!(saved.data.get("base_color"), Some(&14));
        assert_eq!(import_all(&[saved.clone()]), 1);
        assert_eq!(banner::state_at(pos), Some(state));
        let exported = export_all();
        assert!(exported.iter().any(|s| s == &saved));
        // La pile rendue porte `BlockEntityTag.Patterns`.
        let item = match get(pos).unwrap() {
            BlockEntity::Banner(b) => b.item_meta(),
            _ => panic!("bannière attendue"),
        };
        assert_eq!(ItemMeta::from_nbt(&item.to_nbt()), meta);
        clear_registry();
    }

    /// Bureau de lecture : `to_saved` / `from_saved` conservent le livre, ses
    /// métadonnées (pages, titre, auteur), la page courante et le type ; la
    /// table latérale des métadonnées n'est pas utilisée pour ce type ;
    /// `drop_at` rend le livre posé.
    #[test]
    fn lectern_export_import_et_drop_du_livre() {
        data();
        let _guard = test_lock();
        clear_registry();
        let pos = (77, 64, -11);
        let written = crate::minecraft_data::item_id_by_name("written_book").unwrap() as u16;
        let meta = ItemMeta {
            book_pages: vec![
                "{\"text\":\"Page 1\"}".to_string(),
                "{\"text\":\"Page 2\"}".to_string(),
            ],
            book_title: Some("Journal".to_string()),
            book_author: Some("Alex".to_string()),
            ..ItemMeta::default()
        };
        let mut state = LecternState::with_book(ItemStack::new_item(written, 1), Some(meta.clone()));
        state.page = 1;
        store(pos, BlockEntity::Lectern(state.clone()));
        let saved = get(pos).unwrap().to_saved(pos);
        assert_eq!(saved.kind, "lectern");
        assert_eq!(saved.data.get("page"), Some(&1));
        assert_eq!(saved.slots.len(), 1);
        assert_eq!(saved.metas.len(), 1);

        // Aller-retour JSON + registre : état identique, sans table latérale.
        let json = serde_json::to_string(&saved).unwrap();
        let back: SavedBlockEntity = serde_json::from_str(&json).unwrap();
        assert_eq!(import_all(&[back.clone()]), 1);
        assert_eq!(get(pos), Some(BlockEntity::Lectern(state.clone())));
        assert!(
            crate::container::block_entity_meta_at(pos).is_none(),
            "pas de métadonnées latérales pour un lectern"
        );
        let exported = export_all();
        assert_eq!(exported.len(), 1);
        assert_eq!(exported[0].kind, "lectern");
        assert_eq!(exported[0].metas.len(), 1);
        match from_saved(&exported[0]).unwrap().1 {
            BlockEntity::Lectern(l) => {
                assert_eq!(l.meta, Some(meta.clone()));
                assert_eq!(l.page, 1);
            }
            other => panic!("lectern attendu, obtenu {other:?}"),
        }

        // Page hors bornes à la relecture : bornée à la dernière page.
        let mut out_of_range = saved.clone();
        out_of_range.data.insert("page".to_string(), 99);
        match from_saved(&out_of_range).unwrap().1 {
            BlockEntity::Lectern(l) => assert_eq!(l.page, 1),
            other => panic!("lectern attendu, obtenu {other:?}"),
        }

        // Casse : `drop_at` rend le livre du bureau (et oublie l'état).
        let mut rng = 5u32;
        let dropped = drop_at(pos, None, &mut rng);
        assert_eq!(dropped.len(), 1);
        assert_eq!(dropped[0].id, written);
        assert_eq!(dropped[0].count, 1);
        assert!(!is_registered(pos));
        // Bureau vide : aucun drop.
        let mut rng = 6u32;
        assert!(drop_at(pos, None, &mut rng).is_empty());
        clear_registry();
    }

    /// Panneau suspendu : type distinct `hanging_sign`, `matches_block` sur
    /// les blocs suspendus uniquement, et persistance `block_entities.json`
    /// avec texte/couleur/glow/cirage conservés.
    #[test]
    fn hanging_sign_kind_matches_and_persists() {
        data();
        let mut s = SignState::default();
        s.hanging = true;
        s.set_line(true, 0, "Suspendu");
        s.set_line(false, 2, "Dos");
        s.front_color = "red".into();
        s.front_glowing = true;
        s.back_color = "blue".into();
        s.back_glowing = true;
        s.waxed = true;
        let be = BlockEntity::Sign(s.clone());
        assert_eq!(be.kind(), BlockEntityKind::HangingSign);
        assert_eq!(BlockEntityKind::HangingSign.name(), "hanging_sign");
        assert_eq!(
            BlockEntityKind::from_name("hanging_sign"),
            Some(BlockEntityKind::HangingSign)
        );
        let ceiling = crate::minecraft_data::id_by_name("oak_hanging_sign").unwrap();
        let wall = crate::minecraft_data::id_by_name("oak_wall_hanging_sign").unwrap();
        let sign = crate::minecraft_data::id_by_name("oak_sign").unwrap();
        assert!(BlockEntityKind::HangingSign.matches_block(ceiling));
        assert!(BlockEntityKind::HangingSign.matches_block(wall));
        assert!(!BlockEntityKind::HangingSign.matches_block(sign));
        assert!(!BlockEntityKind::HangingSign.matches_block(BLOCK_STONE));
        assert!(BlockEntityKind::Sign.matches_block(sign));
        assert!(!BlockEntityKind::Sign.matches_block(ceiling));
        assert!(!BlockEntityKind::HangingSign.has_server_tick());

        let saved = be.to_saved((311, 64, 311));
        assert_eq!(saved.kind, "hanging_sign");
        assert!(saved.slots.is_empty());
        let json = serde_json::to_string(&saved).unwrap();
        let back: SavedBlockEntity = serde_json::from_str(&json).unwrap();
        let (pos, restored) = from_saved(&back).unwrap();
        assert_eq!(pos, (311, 64, 311));
        assert_eq!(restored, be);
        match restored {
            BlockEntity::Sign(state) => {
                assert!(state.hanging);
                assert!(state.waxed);
                assert_eq!(state.front_color, "red");
                assert!(state.front_glowing);
                assert_eq!(state.back_color, "blue");
                assert!(state.back_glowing);
            }
            other => panic!("panneau suspendu attendu, obtenu {other:?}"),
        }

        // Ancien format `sign` (sans champ hanging) : panneau droit.
        let mut legacy = saved;
        legacy.kind = "sign".into();
        match from_saved(&legacy).unwrap().1 {
            BlockEntity::Sign(state) => assert!(!state.hanging),
            other => panic!("panneau droit attendu, obtenu {other:?}"),
        }

        // Registre : `positions_of(HangingSign)` distingue des panneaux droits.
        let pos_h = (311, 64, 311);
        let pos_s = (312, 64, 311);
        store(pos_h, BlockEntity::Sign(s.clone()));
        store(pos_s, BlockEntity::Sign(SignState::default()));
        assert!(positions_of(BlockEntityKind::HangingSign).contains(&pos_h));
        assert!(!positions_of(BlockEntityKind::HangingSign).contains(&pos_s));
        assert!(positions_of(BlockEntityKind::Sign).contains(&pos_s));
        assert_eq!(kind_at(pos_h), Some(BlockEntityKind::HangingSign));
        assert_eq!(kind_at(pos_s), Some(BlockEntityKind::Sign));
        forget(pos_h);
        forget(pos_s);
    }

    /// Crâne : type `skull`, `SkullOwner` + `note_block_sound` persistés en
    /// JSON natif (hex NBT pour le profil), et `matches_block` couvre sol/mur.
    #[test]
    fn skull_native_save_load_et_kind() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let owner = mc_anvil::nbt::Tag::Compound(vec![(
            "Name".to_string(),
            mc_anvil::nbt::Tag::String("Steve".to_string()),
        )]);
        let be = BlockEntity::Skull(SkullState {
            owner: Some(owner.clone()),
            note_block_sound: Some("minecraft:entity.piglin.ambient".to_string()),
        });
        assert_eq!(be.kind(), BlockEntityKind::Skull);
        assert!(!BlockEntityKind::Skull.has_server_tick());
        let skull = crate::minecraft_data::id_by_name("player_head").unwrap();
        let wall = crate::minecraft_data::id_by_name("player_wall_head").unwrap();
        assert!(BlockEntityKind::Skull.matches_block(skull));
        assert!(BlockEntityKind::Skull.matches_block(wall));
        assert!(!BlockEntityKind::Skull.matches_block(BLOCK_STONE));

        let saved = be.to_saved((5, 100, 7));
        assert_eq!(saved.kind, "skull");
        assert!(saved.slots.is_empty());
        assert_eq!(
            saved.extra.get("note_block_sound").and_then(|v| v.as_str()),
            Some("minecraft:entity.piglin.ambient")
        );
        let json = serde_json::to_string(&saved).unwrap();
        let back: SavedBlockEntity = serde_json::from_str(&json).unwrap();
        let (pos, restored) = from_saved(&back).unwrap();
        assert_eq!(pos, (5, 100, 7));
        assert_eq!(restored, be);
        match restored {
            BlockEntity::Skull(state) => {
                assert_eq!(state.owner, Some(owner));
                assert_eq!(
                    state.note_block_sound.as_deref(),
                    Some("minecraft:entity.piglin.ambient")
                );
            }
            other => panic!("crâne attendu, obtenu {other:?}"),
        }

        let p = (5, 100, 7);
        store(p, be);
        assert!(positions_of(BlockEntityKind::Skull).contains(&p));
        forget(p);
    }

    /// Juke-box : persistance native du disque (`slots` + `metas` du disque) et
    /// des compteurs (`is_playing`, `record_started_tick`, `tick_count`).
    #[test]
    fn jukebox_native_save_load_et_kind() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let disc = crate::minecraft_data::item_id_by_name("music_disc_11")
            .and_then(|id| u16::try_from(id).ok())
            .unwrap();
        let mut meta = ItemMeta::new();
        meta.custom_name = Some("Disque sauvé".into());
        let mut state = JukeboxState::new();
        assert!(state.set_record(ItemStack::new_item(disc, 1), Some(meta)));
        state.record_started_tick = 12;
        state.tick_count = 100;
        state.is_playing = false;
        state.pending_effects.clear();
        let be = BlockEntity::Jukebox(state);
        assert_eq!(be.kind(), BlockEntityKind::Jukebox);
        assert!(BlockEntityKind::Jukebox.has_server_tick());
        let jukebox = crate::minecraft_data::id_by_name("jukebox").unwrap();
        assert!(BlockEntityKind::Jukebox.matches_block(jukebox));
        assert!(!BlockEntityKind::Jukebox.matches_block(BLOCK_STONE));

        let saved = be.to_saved((9, 64, 3));
        assert_eq!(saved.kind, "jukebox");
        assert_eq!(saved.data.get("tick_count").copied(), Some(100));
        assert_eq!(saved.data.get("is_playing").copied(), Some(0));
        let json = serde_json::to_string(&saved).unwrap();
        let back: SavedBlockEntity = serde_json::from_str(&json).unwrap();
        let (pos, restored) = from_saved(&back).unwrap();
        assert_eq!(pos, (9, 64, 3));
        match restored {
            BlockEntity::Jukebox(j) => {
                assert_eq!(j.item.id, disc);
                assert_eq!(j.item.count, 1);
                assert!(!j.is_playing);
                assert_eq!(j.record_started_tick, 12);
                assert_eq!(j.tick_count, 100);
                assert_eq!(
                    j.meta.and_then(|m| m.custom_name),
                    Some("Disque sauvé".to_string())
                );
            }
            other => panic!("juke-box attendu, obtenu {other:?}"),
        }
        let p = (9, 64, 3);
        store(p, be);
        assert!(positions_of(BlockEntityKind::Jukebox).contains(&p));
        forget(p);
    }

    /// Un tick sans changement ne réécrit pas l'entrée : la version par
    /// position (et donc l'epoch du snapshot de rendu) reste stable. Une
    /// mutation réelle la bump bien.
    #[test]
    fn tick_sans_changement_ne_bumpe_pas_la_version() {
        data();
        let pos = (771_771, 64, 771_771);
        store(pos, BlockEntity::Furnace(FurnaceState::default()));
        let v0 = version_at(pos);
        tick_all();
        let v1 = version_at(pos);
        assert_eq!(v0, v1, "tick stable : entrée inchangée, version intacte");
        with_entity_mut(pos, |be| {
            if let BlockEntity::Furnace(f) = be {
                f.cooking_progress = 7;
            }
        });
        assert_ne!(version_at(pos), v1, "mutation réelle : version bumpée");
        forget(pos);
    }

    /// **Mesure reproductible** (`#[ignore]`) : le snapshot de rendu partagé
    /// reste en cache après des ticks stables (epoch inchangée), au lieu de
    /// cloner/trier tout le registre à chaque tick. Compare `snapshot_all`
    /// (ancien coût systématique) à `snapshot_all_shared` après `tick_all`.
    /// `cargo test --bin minecraft_rs --profile test bench_snapshot_partage_apres_tick -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_snapshot_partage_apres_tick() {
        data();
        clear_registry();
        for i in 0..2000 {
            store(
                (i, 64, 0),
                BlockEntity::Sign(crate::world::block_entity::sign::SignState::default()),
            );
        }
        for i in 0..40 {
            store(
                (i, 63, 0),
                BlockEntity::Chest(chest::ChestState::single()),
            );
        }
        tick_all();
        let iterations = 100usize;
        let t0 = std::time::Instant::now();
        let mut acc = 0usize;
        for _ in 0..iterations {
            acc += snapshot_all().len();
        }
        let old_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let t1 = std::time::Instant::now();
        for _ in 0..iterations {
            tick_all();
            let snap = snapshot_all_shared();
            acc += snap.len();
        }
        let new_ms = t1.elapsed().as_secs_f64() * 1000.0;
        std::hint::black_box(acc);
        println!(
            "[SNAPSHOT-BE] {iterations} itérations (2040 BE) : clone systématique {old_ms:.2} ms,              cache partagé + tick_all {new_ms:.2} ms ({:.3} ms/iteration)",
            new_ms / iterations as f64
        );
        clear_registry();
    }

    /// **Mesure reproductible** (`#[ignore]`) : coût de `tick_all` avec un gros
    /// registre de block entities sans tick serveur (panneaux) mêlés à quelques
    /// conteneurs actifs. Avant l'optimisation, le registre entier était cloné
    /// deux fois par tick ; après, seules les entités réellement tickées (et
    /// les conteneurs voisins d'un hopper) sont copiées une fois.
    /// `cargo test --bin minecraft_rs --profile test bench_tick_registre_signes -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_tick_registre_signes() {
        data();
        clear_registry();
        for i in 0..2000 {
            store(
                (i, 64, 0),
                BlockEntity::Sign(crate::world::block_entity::sign::SignState::default()),
            );
        }
        for i in 0..40 {
            store(
                (i, 63, 0),
                BlockEntity::Chest(crate::world::block_entity::chest::ChestState::single()),
            );
        }
        let mut best = std::time::Duration::MAX;
        for _ in 0..3 {
            let t = std::time::Instant::now();
            for _ in 0..100 {
                tick_all();
            }
            let elapsed = t.elapsed();
            if elapsed < best {
                best = elapsed;
            }
        }
        println!(
            "bench tick_all (2000 panneaux + 40 coffres, 100 ticks) : {:.2} ms/tick",
            best.as_secs_f64() * 1000.0 / 100.0
        );
        clear_registry();
    }

    /// L'index `by_kind` du registre reste cohérent quand une position change
    /// de type (`store` remplace), est oubliée ou que le registre est vidé.
    #[test]
    fn index_par_type_coherent_apres_mutations() {
        clear_registry();
        let pos = (7000, 64, 7000);
        let pos2 = (7001, 64, 7000);
        store(pos, BlockEntity::Sign(sign::SignState::default()));
        store(
            pos2,
            BlockEntity::Chest(chest::ChestState::single()),
        );
        assert_eq!(positions_of(BlockEntityKind::Sign), vec![pos]);
        assert!(positions_of(BlockEntityKind::Chest).contains(&pos2));
        // Remplacement par un autre type à la même position.
        store(pos, BlockEntity::Chest(chest::ChestState::single()));
        assert!(positions_of(BlockEntityKind::Sign).is_empty());
        assert_eq!(positions_of(BlockEntityKind::Chest).len(), 2);
        // `forget` retire de l'index.
        assert!(forget(pos));
        assert_eq!(positions_of(BlockEntityKind::Chest), vec![pos2]);
        // `forget_kind` retire tout un type sans toucher les autres.
        store(pos, BlockEntity::Sign(sign::SignState::default()));
        assert_eq!(forget_kind(BlockEntityKind::Sign), 1);
        assert!(positions_of(BlockEntityKind::Sign).is_empty());
        assert_eq!(positions_of(BlockEntityKind::Chest), vec![pos2]);
        // `clear_registry` vide l'index.
        clear_registry();
        assert!(positions_of(BlockEntityKind::Chest).is_empty());
    }

    /// **Mesure reproductible** (`#[ignore]`) : coût de `positions_of` avec un
    /// gros registre mêlant panneaux (sans tick) et quelques conteneurs.
    /// `cargo test --bin minecraft_rs --profile test bench_positions_of_registre -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_positions_of_registre() {
        data();
        clear_registry();
        for i in 0..2000 {
            store(
                (i, 64, 0),
                BlockEntity::Sign(crate::world::block_entity::sign::SignState::default()),
            );
        }
        for i in 0..40 {
            store(
                (i, 63, 0),
                BlockEntity::Chest(crate::world::block_entity::chest::ChestState::single()),
            );
        }
        let mut best = std::time::Duration::MAX;
        let mut acc = 0usize;
        for _ in 0..3 {
            let t = std::time::Instant::now();
            for _ in 0..1000 {
                let v = positions_of(BlockEntityKind::Chest);
                acc += v.len();
                let v = positions_of(BlockEntityKind::Sign);
                acc += v.len();
            }
            let elapsed = t.elapsed();
            if elapsed < best {
                best = elapsed;
            }
        }
        println!(
            "bench positions_of (2000 panneaux + 40 coffres, 2000 appels) : {:.3} ms/appel, acc={acc}",
            best.as_secs_f64() * 1000.0 / 2000.0
        );
        clear_registry();
    }

    /// Le filtrage du tick ne change pas les comportements : un coffre
    /// ouvert anime son couvercle, un hopper pousse toujours dans un coffre
    /// double voisin (résolution `resolve_pos` à ±1 en X) et dans un tonneau
    /// adjacent, tandis qu'un coffre au repos reste intact.
    #[test]
    fn tick_all_filtre_garde_couvercle_et_voisinage_hopper() {
        use crate::inventory::ItemStack;
        let _guard = test_lock();
        data();
        clear_registry();
        // Coffre ouvert : le couvercle doit s'animer au tick.
        store(
            (0, 64, 0),
            BlockEntity::Chest(crate::world::block_entity::chest::ChestState::single()),
        );
        with_entity_mut((0, 64, 0), |be| {
            if let BlockEntity::Chest(c) = be {
                c.lid.should_be_open(true);
            }
        });
        // Coffre au repos : doit rester à 0.
        store(
            (10, 64, 0),
            BlockEntity::Chest(crate::world::block_entity::chest::ChestState::single()),
        );
        tick_all();
        match get((0, 64, 0)) {
            Some(BlockEntity::Chest(c)) => {
                assert!((c.lid.openness - 0.1).abs() < 1e-6, "couvercle {}", c.lid.openness);
                assert!(c.lid.should_be_open);
            }
            other => panic!("coffre attendu : {other:?}"),
        }
        match get((10, 64, 0)) {
            Some(BlockEntity::Chest(c)) => {
                assert_eq!(c.lid.openness, 0.0);
                assert_eq!(c.lid.o_openness, 0.0);
            }
            other => panic!("coffre attendu : {other:?}"),
        }
        // Hopper face à l'est (case (1,64,0) vide) vers un coffre double en
        // (2,64,0) : la résolution `resolve_pos` doit toujours le trouver.
        let diamond = crate::minecraft_data::item_id_by_name("diamond").unwrap() as u16;
        let mut h = crate::world::block_entity::hopper::HopperState::default();
        h.facing = crate::world::block_entity::hopper::Direction::East;
        h.slots[0] = ItemStack::new_item(diamond, 3);
        store((100, 64, 0), BlockEntity::Hopper(h));
        store(
            (102, 64, 0),
            BlockEntity::Chest(crate::world::block_entity::chest::ChestState::double()),
        );
        tick_all();
        match get((102, 64, 0)) {
            Some(BlockEntity::Chest(c)) => {
                assert_eq!(c.slots[0].id, diamond, "item poussé dans le coffre double");
                assert_eq!(c.slots[0].count, 1, "un item par transfert");
            }
            other => panic!("coffre attendu : {other:?}"),
        }
        // Hopper poussant dans un tonneau adjacent (cloné comme voisin même
        // s'il n'est plus tické).
        store(
            (102, 64, 0),
            BlockEntity::Chest(crate::world::block_entity::chest::ChestState::single()),
        );
        let mut h2 = crate::world::block_entity::hopper::HopperState::default();
        h2.facing = crate::world::block_entity::hopper::Direction::East;
        h2.slots[0] = ItemStack::new_item(diamond, 2);
        store((200, 64, 0), BlockEntity::Hopper(h2));
        store(
            (201, 64, 0),
            BlockEntity::Barrel(crate::world::block_entity::barrel::BarrelState::single()),
        );
        tick_all();
        match get((201, 64, 0)) {
            Some(BlockEntity::Barrel(b)) => {
                assert_eq!(b.slots[0].id, diamond);
                assert_eq!(b.slots[0].count, 1, "un item par transfert");
            }
            other => panic!("tonneau attendu : {other:?}"),
        }
        clear_registry();
    }

    /// **Mesure reproductible** (`#[ignore]`) : `tick_all` avec un seul
    /// hopper, 400 coffres inactifs, 300 tonneaux et 1000 panneaux (grande
    /// base) — clones inutiles des conteneurs non adjacents et des coffres au
    /// repos contre filtrage par voisinage du hopper et repos du couvercle.
    /// `cargo test --bin minecraft_rs --profile test bench_tick_grande_base -- --ignored --nocapture --test-threads=1`
    #[test]
    #[ignore]
    fn bench_tick_grande_base() {
        data();
        clear_registry();
        for i in 0..1000 {
            store(
                (i, 64, 0),
                BlockEntity::Sign(crate::world::block_entity::sign::SignState::default()),
            );
        }
        for i in 0..400 {
            store(
                (i, 63, 0),
                BlockEntity::Chest(crate::world::block_entity::chest::ChestState::single()),
            );
        }
        for i in 0..300 {
            store(
                (i, 62, 0),
                BlockEntity::Barrel(crate::world::block_entity::barrel::BarrelState::single()),
            );
        }
        // Un hopper adjacent à un seul coffre (les 399 autres sont lointains).
        store(
            (1000, 64, 0),
            BlockEntity::Hopper(crate::world::block_entity::hopper::HopperState::default()),
        );
        store(
            (1001, 64, 0),
            BlockEntity::Chest(crate::world::block_entity::chest::ChestState::single()),
        );
        let mut best = std::time::Duration::MAX;
        for _ in 0..5 {
            let t = std::time::Instant::now();
            for _ in 0..100 {
                tick_all();
            }
            best = best.min(t.elapsed());
        }
        println!(
            "bench tick_all grande base (1 hopper + 401 coffres + 300 tonneaux + 1000 panneaux, 100 ticks) : {:.3} ms/tick",
            best.as_secs_f64() * 1000.0 / 100.0
        );
        clear_registry();
    }

    /// **Mesure reproductible** (`#[ignore]`) : hachage des cartes de
    /// positions du registre (`Pos → BlockEntity` / `versions`) et des tables
    /// latérales, SipHash par défaut contre `ChunkHasher` (`PosMap`).
    /// Insertion de 2000 positions puis 200 000 recherches/mises à jour.
    /// `cargo test --bin minecraft_rs --profile test bench_pos_map_hachage_rapide -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_pos_map_hachage_rapide() {
        const COUNT: usize = 2000;
        const LOOKUPS: usize = 200_000;
        let run_siphash = || -> usize {
            let mut map: HashMap<Pos, u64> = HashMap::new();
            for i in 0..COUNT as i32 {
                map.insert((i * 7 % 512, 64 + (i % 96), i / 512), i as u64);
            }
            let mut acc = 0usize;
            for k in 0..LOOKUPS {
                let pos = ((k % 512) as i32 * 7 % 512, 64 + (k % 96) as i32, 0);
                if let Some(&v) = map.get(&pos) {
                    acc = acc.wrapping_add(v as usize);
                }
                map.insert(pos, k as u64);
            }
            std::hint::black_box(acc)
        };
        let run_fast = || -> usize {
            let mut map: PosMap<u64> = PosMap::default();
            for i in 0..COUNT as i32 {
                map.insert((i * 7 % 512, 64 + (i % 96), i / 512), i as u64);
            }
            let mut acc = 0usize;
            for k in 0..LOOKUPS {
                let pos = ((k % 512) as i32 * 7 % 512, 64 + (k % 96) as i32, 0);
                if let Some(&v) = map.get(&pos) {
                    acc = acc.wrapping_add(v as usize);
                }
                map.insert(pos, k as u64);
            }
            std::hint::black_box(acc)
        };
        let _ = (run_siphash(), run_fast());
        let mut old = f64::MAX;
        let mut new = f64::MAX;
        for _ in 0..5 {
            let t = std::time::Instant::now();
            let a = run_siphash();
            old = old.min(t.elapsed().as_secs_f64() * 1000.0);
            let t = std::time::Instant::now();
            let b = run_fast();
            new = new.min(t.elapsed().as_secs_f64() * 1000.0);
            std::hint::black_box((a, b));
        }
        println!(
            "pos map : SipHash {old:.2} ms → ChunkHasher {new:.2} ms (×{:.2})",
            old / new.max(1e-9)
        );
        assert!(new < old);
    }

    /// `BaseContainerBlockEntity.CustomName` : table latérale par position,
    /// persistée en `block_entities.json` (`extra.custom_name`), relue par
    /// `import_all`, écrite/lue en NBT de structure (`/data`, templates) et
    /// effacée par `forget`/`clear_registry`. Couvre aussi l'alambic.
    #[test]
    fn nom_personnalise_conteneur_persistance_et_structure() {
        data();
        clear_registry();
        let pos = (701, 64, 701);
        store(
            pos,
            BlockEntity::Chest(crate::world::block_entity::chest::ChestState::single()),
        );
        store_container_custom_name(pos, Some("Coffre du port"));
        assert_eq!(container_custom_name(pos).as_deref(), Some("Coffre du port"));

        // Sauvegarde native : `extra.custom_name`.
        let exported = export_all();
        let saved = exported
            .iter()
            .find(|e| e.pos == [701, 64, 701])
            .expect("entrée exportée");
        assert_eq!(
            saved.extra.get("custom_name").and_then(|v| v.as_str()),
            Some("Coffre du port")
        );
        // Rechargement : la table latérale est restaurée.
        clear_registry();
        assert_eq!(container_custom_name(pos), None, "clear_registry vide");
        import_all(&[saved.clone()]);
        assert_eq!(container_custom_name(pos).as_deref(), Some("Coffre du port"));

        // NBT de structure / `/data` : `CustomName` en composant JSON 1.20.
        let chest_id = crate::minecraft_data::id_by_name("chest").unwrap();
        let be = get(pos).expect("coffre");
        let tag = structure::block_entity_to_nbt(pos, &be, chest_id).expect("NBT");
        assert_eq!(
            tag.get("CustomName").and_then(|t| t.as_str()),
            Some("{\"text\":\"Coffre du port\"}")
        );
        clear_container_custom_name(pos);
        let restored = structure::block_entity_from_nbt(pos, &tag, chest_id).expect("coffre relu");
        assert!(matches!(restored, BlockEntity::Chest(_)));
        assert_eq!(container_custom_name(pos).as_deref(), Some("Coffre du port"));

        // Effacement : `forget` retire aussi le nom latéral.
        assert!(forget(pos));
        assert_eq!(container_custom_name(pos), None);

        // Alambic : même persistance (`brewing_stand` dans export_all).
        let brew_pos = (702, 64, 701);
        crate::container::brewing::store_state(
            brew_pos,
            crate::container::brewing::BrewingState::new(),
        );
        store_container_custom_name(brew_pos, Some("Alambic du labo"));
        let exported = export_all();
        let saved = exported
            .iter()
            .find(|e| e.pos == [702, 64, 701])
            .expect("alambic exporté");
        assert_eq!(saved.kind, "brewing_stand");
        assert_eq!(
            saved.extra.get("custom_name").and_then(|v| v.as_str()),
            Some("Alambic du labo")
        );
        clear_registry();
        import_all(&[saved.clone()]);
        assert_eq!(
            container_custom_name(brew_pos).as_deref(),
            Some("Alambic du labo")
        );
        clear_registry();
    }


    /// L'index dense `kind.index()/from_index` couvre les 29 variantes sans
    /// collision et `positions_of` reste cohérent après insertion, changement
    /// de type et retrait d'une position.
    #[test]
    fn index_dense_des_types_et_positions() {
        data();
        let _guard = test_lock();
        let mut names = std::collections::HashSet::new();
        for index in 0..BlockEntityKind::COUNT {
            let kind = BlockEntityKind::from_index(index);
            assert_eq!(kind.index(), index);
            assert!(names.insert(kind.name()), "nom unique : {}", kind.name());
        }
        assert_eq!(names.len(), BlockEntityKind::COUNT);
        assert_eq!(BlockEntityKind::COUNT, 31);

        let pos_a = (9100, 64, 9100);
        let pos_b = (9101, 64, 9100);
        let _ = forget(pos_a);
        let _ = forget(pos_b);
        assert!(!positions_of(BlockEntityKind::Furnace).contains(&pos_a));
        store(pos_a, BlockEntity::Chest(ChestState::single()));
        store(pos_b, BlockEntity::Hopper(HopperState::default()));
        assert!(positions_of(BlockEntityKind::Chest).contains(&pos_a));
        assert!(positions_of(BlockEntityKind::Hopper).contains(&pos_b));

        // Même position, type différent : l'ancien index est retiré.
        store(pos_a, BlockEntity::Furnace(Default::default()));
        assert!(!positions_of(BlockEntityKind::Chest).contains(&pos_a));
        assert!(positions_of(BlockEntityKind::Furnace).contains(&pos_a));

        assert!(forget(pos_b));
        assert!(!positions_of(BlockEntityKind::Hopper).contains(&pos_b));
        let _ = forget(pos_a);
    }

    /// Block entities jadis ignorées par l'import/export : lit, comparateur,
    /// détecteur de lumière du jour et portail de l'End. Vérifie les noms
    /// persistés, l'appariement aux blocs, la sauvegarde native (aller-retour
    /// JSON) et la conversion Anvil.
    #[test]
    fn block_entities_lit_comparateur_daylight_end_portal() {
        data();
        let _guard = test_lock();
        clear_registry();

        let red_bed = crate::minecraft_data::id_by_name("red_bed").unwrap();
        let comparator = crate::minecraft_data::id_by_name("comparator").unwrap();
        let detector = crate::minecraft_data::id_by_name("daylight_detector").unwrap();
        let portal = crate::minecraft_data::id_by_name("end_portal").unwrap();

        assert!(BlockEntityKind::Bed.matches_block(red_bed));
        assert!(BlockEntityKind::Comparator.matches_block(comparator));
        assert!(BlockEntityKind::DaylightDetector.matches_block(detector));
        assert!(BlockEntityKind::EndPortal.matches_block(portal));
        assert!(!BlockEntityKind::Bed.matches_block(comparator));

        for (kind, name) in [
            (BlockEntityKind::Bed, "bed"),
            (BlockEntityKind::Comparator, "comparator"),
            (BlockEntityKind::DaylightDetector, "daylight_detector"),
            (BlockEntityKind::EndPortal, "end_portal"),
        ] {
            assert_eq!(kind.name(), name);
            assert_eq!(BlockEntityKind::from_name(name), Some(kind));
        }

        // Aller-retour natif (`block_entities.json`).
        let bed = BlockEntity::Bed(BedState::new(14));
        let comp_state = {
            let mut c = ComparatorState::new();
            c.set_output_signal(9);
            c
        };
        let comp = BlockEntity::Comparator(comp_state);
        let det = BlockEntity::DaylightDetector(DaylightDetectorState::new());
        let endp = BlockEntity::EndPortal(EndPortalState::new());
        for (i, be) in [bed, comp, det, endp].into_iter().enumerate() {
            let pos = (9200 + i as i32, 64, 9200);
            let saved = be.to_saved(pos);
            let (back_pos, back) = from_saved(&saved).expect("relecture");
            assert_eq!(back_pos, pos);
            assert_eq!(back, be);
        }

        // Anvil : champs propres et conservation des inconnus.
        let mut comp_state = ComparatorState::new();
        comp_state.set_output_signal(12);
        let tag = ComparatorState::to_anvil(None, &comp_state, 1, 70, 2);
        assert_eq!(tag.get("id").and_then(|t| t.as_str()), Some("minecraft:comparator"));
        assert_eq!(tag.get("OutputSignal"), Some(&mc_anvil::nbt::Tag::Int(12)));
        let bed_tag = BedState::to_anvil(None, 1, 70, 2);
        assert_eq!(bed_tag.get("id").and_then(|t| t.as_str()), Some("minecraft:bed"));
        assert!(bed_tag.get("color").is_none(), "BedBlockEntity n'écrit aucun champ");
        let det_tag = DaylightDetectorState::to_anvil(None, 1, 70, 2);
        assert_eq!(
            det_tag.get("id").and_then(|t| t.as_str()),
            Some("minecraft:daylight_detector")
        );
        let end_tag = EndPortalState::to_anvil(None, 1, 70, 2);
        assert_eq!(end_tag.get("id").and_then(|t| t.as_str()), Some("minecraft:end_portal"));
    }

    /// **Mesure reproductible** (`#[ignore]`) : 200 000 recherches dans la
    /// carte de travail du tick (`PosMap`, 64 positions) : `HashMap` SipHash
    /// par défaut contre `ChunkHasher`.
    /// `cargo test ... bench_carte_travail_tick_hachage -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bench_carte_travail_tick_hachage() {
        use std::collections::HashMap;
        use std::time::Instant;
        let keys: Vec<Pos> = (0..64i32)
            .map(|i| ((i % 8) * 3, 60 + i % 12, (i / 8) * 5))
            .collect();
        let old: HashMap<Pos, u64> = keys.iter().enumerate().map(|(i, &p)| (p, i as u64)).collect();
        let new: PosMap<u64> = keys.iter().enumerate().map(|(i, &p)| (p, i as u64)).collect();
        const N: usize = 200_000;
        let mut best_old = f64::MAX;
        let mut best_new = f64::MAX;
        for _ in 0..3 {
            let t = Instant::now();
            for i in 0..N {
                std::hint::black_box(old.get(&keys[i & 63]));
            }
            best_old = best_old.min(t.elapsed().as_secs_f64() * 1000.0);
            let t = Instant::now();
            for i in 0..N {
                std::hint::black_box(new.get(&keys[i & 63]));
            }
            best_new = best_new.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        eprintln!(
            "[bench carte de travail tick] {N} recherches : SipHash {best_old:.3} ms → ChunkHasher {best_new:.3} ms (×{:.2})",
            best_old / best_new.max(1e-9)
        );
        assert!(best_new < best_old);
    }

    /// Fidélité Vanilla (`ServerLevel.tickBlockEntities`) : un block entity
    /// situé dans un chunk **déchargé** ne tique pas. Le registre global les
    /// conserve (persistance des éditions), mais un hopper/fourneau hors zone
    /// chargée n'avance plus et n'est plus cloné à chaque tick.
    #[test]
    fn tick_avec_monde_ignore_les_block_entities_hors_chunks_charges() {
        data();
        let _guard = test_lock();
        clear_registry();
        let mut world = World::with_seed(17);
        world.chunks.insert(
            (0, 0),
            std::sync::Arc::new(Mutex::new(crate::world::chunk::Chunk::new(0, 0))),
        );
        // Paire chargée (chunk 0,0) et paire déchargée (chunk 25,0).
        let loaded_hopper = (4, 64, 4);
        let loaded_chest = (4, 63, 4);
        let far_hopper = (404, 64, 4);
        let far_chest = (404, 63, 4);
        for (hopper_pos, chest_pos) in [
            (loaded_hopper, loaded_chest),
            (far_hopper, far_chest),
        ] {
            let mut h = HopperState::default();
            h.slots[0] = ItemStack::new(BLOCK_STONE, 1);
            store(hopper_pos, BlockEntity::Hopper(h));
            store(chest_pos, BlockEntity::Chest(ChestState::single()));
        }

        tick_all_with_world(&mut world);

        match take(loaded_chest) {
            Some(BlockEntity::Chest(c)) => {
                assert_eq!(c.slots[0].count, 1, "hopper chargé transféré");
            }
            other => panic!("coffre chargé attendu, obtenu {other:?}"),
        }
        match get(far_chest) {
            Some(BlockEntity::Chest(c)) => {
                assert!(c.slots[0].is_empty(), "coffre déchargé intact");
            }
            other => panic!("coffre déchargé attendu, obtenu {other:?}"),
        }
        match get(far_hopper) {
            Some(BlockEntity::Hopper(h)) => {
                assert_eq!(h.slots[0].count, 1, "hopper déchargé n'a pas poussé");
            }
            other => panic!("hopper déchargé attendu, obtenu {other:?}"),
        }
        clear_registry();
    }

    /// **Mesure reproductible** (`#[ignore]`) : 400 hoppers hors chunk chargé,
    /// 2 000 ticks : ancien `tick_all` (clone tout le registre) contre le tick
    /// filtré par chunks chargés.
    /// `cargo test ... bench_tick_filtre_chunks_decharges -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bench_tick_filtre_chunks_decharges() {
        data();
        let _guard = test_lock();
        clear_registry();
        let mut world = World::with_seed(23);
        world.chunks.insert(
            (0, 0),
            std::sync::Arc::new(Mutex::new(crate::world::chunk::Chunk::new(0, 0))),
        );
        for i in 0..400i32 {
            let pos = (400 + i * 2, 64, 400);
            store(pos, BlockEntity::Hopper(HopperState::default()));
        }
        const N: usize = 2000;
        let mut best_old = f64::MAX;
        let mut best_new = f64::MAX;
        for _ in 0..3 {
            let t = std::time::Instant::now();
            for _ in 0..N {
                tick_all();
            }
            best_old = best_old.min(t.elapsed().as_secs_f64() * 1000.0);
            let t = std::time::Instant::now();
            for _ in 0..N {
                tick_all_with_world(&mut world);
            }
            best_new = best_new.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        eprintln!(
            "[BENCH] tick 400 hoppers déchargés × {N} : sans filtre {best_old:.1} ms vs filtré {best_new:.1} ms (×{:.1})",
            best_old / best_new.max(1e-9)
        );
        assert!(best_new < best_old);
        clear_registry();
    }

}
