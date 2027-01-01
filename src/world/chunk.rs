// world/chunk.rs - Structure de Chunk Vanilla 16x384x16 avec palette compacte
//
// Le chunk stocke des **IDs d'états de blocs** (`u16`, cf. `world::block`) :
// un état = un bloc + ses propriétés (`facing`, `half`, `axis`, `level`…).
// Les IDs d'états Prismarine sont globaux et contigus (~24 000 en 1.20.1) et
// tiennent dans un `u16` — le format de stockage est donc inchangé.
// L'API `get_block`/`set_block` reste au niveau **bloc** (conversion via le
// registre) pour ne rien casser chez les appelants existants.
//
// Mémoire par chunk :
//   AVANT : Box<[u16; 16*384*16]> = 98 304 entrées * 2 octets = 192 Kio (196 608 octets)
//           pour un tas de chunks typique (dizaines de chunks), c'était le poste dominant.
//   APRÈS : stockage palette + indices bit-packés
//           - indices   : 98 304 entrées * 1 octet = 96 Kio (1 octet par voxel)
//           - palette   : 2 octets par valeur distincte présente (typiquement < 20 blocs
//                         dans un chunk vanilla-like, soit < 40 octets)
//           - HashMap<u16, u8> valeur -> index de palette (recherche O(1) au set_state)
//           Soit ~96 Kio + palette par chunk : environ 50 % d'économie.
//   FALLBACK : si un chunk dépasse 256 valeurs distinctes, bascule automatique
//           (sans panic) vers des indices 16 bits (`indices16`), soit ~192 Kio
//           comme avant. La palette reste alors partagée par tous les voxels.
use crate::render::atlas::UvRect;
use crate::world::block::{block_of_state, default_state, is_air_state};
use crate::world::gen::biome::BiomeId;
use std::collections::HashMap;
use std::fmt;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// Nombre de `Chunk` vivants portant au moins une surcharge `/fillbiome`
/// (`biome_overrides` non vide). Permet à `World::biome_override_at_quart`
/// d'éviter un verrou de chunk par interrogation de biome quand aucune
/// surcharge n'existe (cas courant) : simple lecture atomique.
static BIOME_OVERRIDE_CHUNKS: AtomicUsize = AtomicUsize::new(0);

/// Vrai si au moins un chunk vivant (toutes dimensions/threads confondus)
/// porte une surcharge de biome. Faux ⇒ `biome_override_at_quart` renvoie
/// toujours `None` sans verrouiller de chunk.
#[inline]
pub(crate) fn any_biome_overrides_present() -> bool {
    BIOME_OVERRIDE_CHUNKS.load(Ordering::Relaxed) != 0
}

// Moteur de lumière (`world/light.rs`) : déclaré depuis `chunk.rs` (son
// stockage) avec `#[path]`, pour ne pas toucher `world/mod.rs` (hors
// périmètre) — chemin public : `crate::world::chunk::light`.
#[path = "light.rs"]
pub mod light;

use self::light::{light_props_differ, FULL_SKY};

/// Dimensions Vanilla d'un chunk
pub const CHUNK_SIZE_X: usize = 16;
pub const CHUNK_SIZE_Y: usize = 384; // 1.20.1: -64 à 319 = 384 blocs de hauteur
pub const CHUNK_SIZE_Z: usize = 16;

/// Nombre de voxels par chunk (98 304)
const VOXEL_COUNT: usize = CHUNK_SIZE_X * CHUNK_SIZE_Y * CHUNK_SIZE_Z;

/// Hasher rapide (style FxHash) pour les tables `état → index de palette`
/// (`u16`) : remplace SipHash sur le chemin chaud de `Chunk::set_state` /
/// `from_states` (génération worldgen, décoration, éditions).
#[derive(Default)]
pub struct StateHasher {
    hash: u64,
}

impl StateHasher {
    #[inline]
    fn add(&mut self, value: u64) {
        self.hash = (self.hash.rotate_left(5) ^ value)
            .wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

impl Hasher for StateHasher {
    #[inline]
    fn finish(&self) -> u64 {
        let mut h = self.hash;
        h ^= h >> 33;
        h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
        h ^ (h >> 33)
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.add(u64::from(b));
        }
    }

    #[inline]
    fn write_u16(&mut self, value: u16) {
        self.add(u64::from(value));
    }

    #[inline]
    fn write_usize(&mut self, value: usize) {
        self.add(value as u64);
    }
}

/// Table `u16 → u8` (palette 8 bits) à hasher rapide.
type PaletteIndex8 = HashMap<u16, u8, BuildHasherDefault<StateHasher>>;

/// Taille du cache direct-mappé `état → index` du chemin `set_at` (8 bits).
/// La palette ne fait qu'ajouter des entrées (index stables), donc une entrée
/// valide reste valide jusqu'à la reconstruction complète de la palette.
const PALETTE_CACHE_SLOTS: usize = 64;
const PALETTE_CACHE_MASK: usize = PALETTE_CACHE_SLOTS - 1;

#[inline]
fn palette_cache_slot(state: u16) -> usize {
    ((state as u32).wrapping_mul(0x9E37_79B1) >> 26) as usize & PALETTE_CACHE_MASK
}
/// Table `u16 → u16` (palette 16 bits) à hasher rapide.
type PaletteIndex16 = HashMap<u16, u16, BuildHasherDefault<StateHasher>>;

/// IDs officiels de blocs (Prismarine / minecraft-data = index de blocks.json)
pub const BLOCK_AIR: u16 = 0;
pub const BLOCK_STONE: u16 = 1;
pub const BLOCK_GRASS_BLOCK: u16 = 8;
pub const BLOCK_DIRT: u16 = 9;
pub const BLOCK_COBBLESTONE: u16 = 12;
pub const BLOCK_OAK_PLANKS: u16 = 13;
pub const BLOCK_WATER: u16 = 32;
pub const BLOCK_LAVA: u16 = 33;
/// `minecraft:obsidian` (état unique).
pub const BLOCK_OBSIDIAN: u16 = 170;
pub const BLOCK_SAND: u16 = 34;
pub const BLOCK_GOLD_ORE: u16 = 39;
pub const BLOCK_IRON_ORE: u16 = 41;
pub const BLOCK_COAL_ORE: u16 = 43;
pub const BLOCK_OAK_LOG: u16 = 46;
pub const BLOCK_OAK_LEAVES: u16 = 82;
pub const BLOCK_GLASS: u16 = 94;
pub const BLOCK_GRASS_PLANT: u16 = 123; // herbe haute (cross-model)
pub const BLOCK_DANDELION: u16 = 147; // pissenlit
pub const BLOCK_POPPY: u16 = 149; // coquelicot
pub const BLOCK_TORCH: u16 = 171; // torche (sol)
pub const BLOCK_WALL_TORCH: u16 = 172; // torche murale (facing)
pub const BLOCK_OAK_STAIRS: u16 = 176;
pub const BLOCK_DIAMOND_ORE: u16 = 179;
pub const BLOCK_CRAFTING_TABLE: u16 = 182;
pub const BLOCK_WHEAT: u16 = 183; // cultures (age 0..7, cross)
pub const BLOCK_FURNACE: u16 = 185;
/// `minecraft:smoker` et `minecraft:blast_furnace` (états `facing` + `lit`),
/// variantes de fourneau (`SmokerBlock` / `BlastFurnaceBlock`).
pub const BLOCK_SMOKER: u16 = 775;
pub const BLOCK_BLAST_FURNACE: u16 = 776;
pub const BLOCK_OAK_DOOR: u16 = 195; // porte (half/facing/open/hinge)
pub const BLOCK_LADDER: u16 = 196; // échelle (facing)
pub const BLOCK_OAK_PRESSURE_PLATE: u16 = 233;
pub const BLOCK_STONE_BUTTON: u16 = 246;
pub const BLOCK_LEVER: u16 = 230;
pub const BLOCK_REDSTONE_ORE: u16 = 242;
pub const BLOCK_SNOW: u16 = 247; // couche de neige (layers 1..8)
pub const BLOCK_SNOW_BLOCK: u16 = 249;
pub const BLOCK_CACTUS: u16 = 250;
pub const BLOCK_SUGAR_CANE: u16 = 252;
pub const BLOCK_OAK_FENCE: u16 = 254;
pub const BLOCK_OAK_TRAPDOOR: u16 = 285;
pub const BLOCK_CHAIN: u16 = 310;
pub const BLOCK_GLASS_PANE: u16 = 311;
pub const BLOCK_NETHER_BRICK_FENCE: u16 = 326;
pub const BLOCK_COBBLESTONE_WALL: u16 = 353;
pub const BLOCK_RED_BED: u16 = 117;
pub const BLOCK_OAK_SLAB: u16 = 539;
pub const BLOCK_LANTERN: u16 = 784;
/// `minecraft:redstone_lamp` (état `lit`) — émission 15 allumée (Vanilla
/// `litBlockEmission(15)`), 0 éteinte.
pub const BLOCK_REDSTONE_LAMP: u16 = 339;

/// Nom (technique) d'un bloc, depuis les données officielles.
pub fn block_name(id: u16) -> &'static str {
    crate::minecraft_data::block_name(id)
}

/// Blocs dont le **modèle JSON** doit être maillé explicitement alors que le
/// registre les classe « cube » : leur modèle contient une boîte pleine (cœur
/// 16³) **et** des boîtes plus petites qui font la forme réelle (cactus, large
/// de 15/16). Le registre ne cherche que la boîte pleine ; sans cette table, le
/// cactus serait rendu comme un cube plein.
pub const MODEL_MESHED_CUBES: &[u16] = &[BLOCK_CACTUS];

/// Tables denses par bloc (`modèle non cubique`, `croix`) : `is_non_cube`/
/// `is_cross` sont interrogés pour chaque cellule non-air du mesher (greedy +
/// extras) et dans la pose/casse ; le repli registre refait sinon deux
/// `OnceLock` et une recherche de boîtes par appel.
static NON_CUBE_TABLE: std::sync::OnceLock<Box<[bool]>> = std::sync::OnceLock::new();
static CROSS_TABLE: std::sync::OnceLock<Box<[bool]>> = std::sync::OnceLock::new();

/// Le bloc a-t-il un modèle non-cubique (escalier, dalle, croix, clôture…) ?
#[inline]
pub fn is_non_cube(id: u16) -> bool {
    if let Some(table) = NON_CUBE_TABLE.get() {
        return table.get(id as usize).copied().unwrap_or(false);
    }
    let count = crate::minecraft_data::block_count();
    if count == 0 || !crate::registry::is_ready() {
        return crate::registry::has_model(id) || MODEL_MESHED_CUBES.contains(&id);
    }
    let table = NON_CUBE_TABLE.get_or_init(|| {
        (0..count)
            .map(|b| {
                let b = b as u16;
                crate::registry::has_model(b) || MODEL_MESHED_CUBES.contains(&b)
            })
            .collect()
    });
    table.get(id as usize).copied().unwrap_or(false)
}

/// Le bloc est-il un cube plein (remplit toute la cellule) ?
#[inline]
pub fn is_full_cube(id: u16) -> bool {
    crate::registry::is_full_cube(id)
}

/// Table dense `bloc -> occulte ?` (un octet par bloc) : `is_occluding` est
/// appelé 8 fois par face visible du mesher (AO) et pour chaque voisin de
/// face ; sans cache, deux `OnceLock` (`DENSE`) et un parcours de tranche à
/// chaque appel.
static OCCLUDING_TABLE: std::sync::OnceLock<Box<[bool]>> = std::sync::OnceLock::new();

/// Le bloc **occulte-t-il** les faces voisines (et l'AO) ? Les blocs maillés en
/// modèle — cactus compris — ne sont pas pleins : ils n'occultent rien.
#[inline]
pub fn is_occluding(id: u16) -> bool {
    if let Some(table) = OCCLUDING_TABLE.get() {
        return table.get(id as usize).copied().unwrap_or(false);
    }
    let count = crate::minecraft_data::block_count();
    // Ne jamais figer la table avant l'installation du registre de rendu :
    // sans lui `is_opaque` répondrait `false` pour tous les blocs.
    if count == 0 || !crate::registry::is_ready() {
        return crate::registry::is_opaque(id) && !MODEL_MESHED_CUBES.contains(&id);
    }
    let table = OCCLUDING_TABLE.get_or_init(|| {
        (0..count)
            .map(|b| {
                let b = b as u16;
                crate::registry::is_opaque(b) && !MODEL_MESHED_CUBES.contains(&b)
            })
            .collect()
    });
    table.get(id as usize).copied().unwrap_or(false)
}

/// Le bloc est-il en alpha-cutout (feuilles, croix, verre) ?
#[inline]
pub fn is_cutout(id: u16) -> bool {
    crate::registry::is_cutout(id)
}

/// Le bloc est-il un modèle "croix" (herbe/fleur : modèle sans collision) ?
#[inline]
pub fn is_cross(id: u16) -> bool {
    if let Some(table) = CROSS_TABLE.get() {
        return table.get(id as usize).copied().unwrap_or(false);
    }
    let count = crate::minecraft_data::block_count();
    if count == 0 || !crate::registry::is_ready() {
        return is_non_cube(id)
            && crate::minecraft_data::collision_boxes(id)
                .map(|b| b.is_empty())
                .unwrap_or(false);
    }
    // La table `NON_CUBE_TABLE` est construite avant `CROSS_TABLE` (même
    // prérequis : registre de rendu + données Prismarine installés).
    let table = CROSS_TABLE.get_or_init(|| {
        (0..count)
            .map(|b| {
                let b = b as u16;
                is_non_cube(b)
                    && crate::minecraft_data::collision_boxes(b)
                        .map(|boxes| boxes.is_empty())
                        .unwrap_or(false)
            })
            .collect()
    });
    table.get(id as usize).copied().unwrap_or(false)
}

/// `BlockState.skipRendering(neighbor, dir)` quand le voisin est **le même
/// bloc** : seuls `HalfTransparentBlock` (verre, glace, glace bleue, slime,
/// miel), `PowderSnowBlock`, `MangroveRootsBlock` (axes Y) et les fluides
/// sautent leurs faces internes. Les **feuilles** n'ont pas cette règle en
/// 1.20.1 (`LeavesBlock` n'override pas `skipRendering`) : leurs faces entre
/// deux blocs de feuilles sont rendues, sinon la canopée apparaît creuse en
/// mode Fancy (`cutout_mipped`) vu à travers les trous de la texture.
#[inline]
pub fn same_block_skips_rendering(id: u16) -> bool {
    if let Some(table) = SAME_BLOCK_SKIP_TABLE.get() {
        return table.get(id as usize).copied().unwrap_or(false);
    }
    let count = crate::minecraft_data::block_count();
    if count == 0 {
        return same_block_skips_rendering_name(crate::minecraft_data::block_name(id));
    }
    let table = SAME_BLOCK_SKIP_TABLE.get_or_init(|| {
        (0..count)
            .map(|b| same_block_skips_rendering_name(crate::minecraft_data::block_name(b as u16)))
            .collect()
    });
    table
        .get(id as usize)
        .copied()
        .unwrap_or_else(|| same_block_skips_rendering_name(crate::minecraft_data::block_name(id)))
}

#[inline]
fn same_block_skips_rendering_name(name: &str) -> bool {
    matches!(
        name,
        "glass"
            | "tinted_glass"
            | "ice"
            | "frosted_ice"
            | "blue_ice"
            | "slime_block"
            | "honey_block"
            | "powder_snow"
            | "mangrove_roots"
            | "water"
            | "lava"
    ) || name.ends_with("_stained_glass")
}

static SAME_BLOCK_SKIP_TABLE: std::sync::OnceLock<Box<[bool]>> = std::sync::OnceLock::new();

/// Face direction pour le greedy meshing
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Face {
    North, // -Z
    South, // +Z
    West,  // -X
    East,  // +X
    Down,  // -Y
    Up,    // +Y
}

impl Face {
    pub const ALL: [Face; 6] = [
        Face::North,
        Face::South,
        Face::West,
        Face::East,
        Face::Down,
        Face::Up,
    ];

    pub fn normal(&self) -> (i32, i32, i32) {
        match self {
            Face::North => (0, 0, -1),
            Face::South => (0, 0, 1),
            Face::West => (-1, 0, 0),
            Face::East => (1, 0, 0),
            Face::Down => (0, -1, 0),
            Face::Up => (0, 1, 0),
        }
    }

    /// Retourne les axes locaux (u, v) pour le mapping UV sur cette face
    pub fn uv_axes(&self) -> ((i32, i32, i32), (i32, i32, i32)) {
        match self {
            Face::North => ((1, 0, 0), (0, 1, 0)),  // u=+X, v=+Y
            Face::South => ((-1, 0, 0), (0, 1, 0)), // u=-X, v=+Y
            Face::West => ((0, 0, 1), (0, 1, 0)),   // u=+Z, v=+Y
            Face::East => ((0, 0, -1), (0, 1, 0)),  // u=-Z, v=+Y
            Face::Down => ((1, 0, 0), (0, 0, -1)),  // u=+X, v=-Z
            Face::Up => ((1, 0, 0), (0, 0, 1)),     // u=+X, v=+Z
        }
    }
}

/// Chunk de blocs 16x384x16 avec stockage compact (palette + indices 8 bits,
/// fallback 16 bits au-delà de 256 valeurs distinctes).
///
/// Les valeurs stockées sont des **IDs d'états** (`world::block`) ; l'état
/// d'air (`BLOCK_AIR` = 0) est toujours en index 0 de la palette.
pub struct Chunk {
    /// États présents dans le chunk ; l'index 0 est toujours l'état d'air
    /// (`BLOCK_AIR` = 0 dans les données Prismarine), ce qui rend le
    /// remplissage initial (indices à 0) trivial.
    palette: Vec<u16>,
    /// ID de **bloc** de chaque entrée de `palette` (cache parallèle) : le
    /// mesher et la lumière lisent le bloc sans repasser par `block_of_state`
    /// (une recherche de registre par appel de voxel).
    palette_blocks: Vec<u16>,
    /// état -> index de palette (mode 8 bits, recherche O(1))
    palette_index: PaletteIndex8,
    /// 1 octet par voxel : index dans `palette` (mode 8 bits, palette <= 256)
    indices: Vec<u8>,
    /// Fallback 16 bits, activé si la palette dépasse 256 valeurs distinctes
    /// (les valeurs référencées restent des index dans `palette`).
    indices16: Option<Vec<u16>>,
    /// état -> index de palette (mode 16 bits)
    palette_index16: PaletteIndex16,
    /// Cache direct-mappé `(état, index)` du chemin d'écriture 8 bits : évite
    /// le hachage `palette_index` quand les écritures alternent entre quelques
    /// états (worldgen, décoration, constructions). `palette_cache_valid` porte
    /// un bit par slot (264 octets par chunk, ~0,27 % du stockage d'un chunk).
    palette_cache_states: [u16; PALETTE_CACHE_SLOTS],
    palette_cache_indices: [u16; PALETTE_CACHE_SLOTS],
    palette_cache_valid: u64,

    /// **Lumière** par voxel, 1 octet par bloc : `skylight << 4 | blocklight`
    /// (deux nibbles comme Vanilla, cf. `world::light`). Indexé comme les
    /// voxels (`(y*16 + z)*16 + x`). Non persistée (`saves.json` ne stocke que
    /// les états) : elle est recalculée au chargement/chargement de chunk
    /// (`World::flush_light`) et mise à jour à chaque édition.
    light: Box<[u8]>,
    /// Révision des octets de lumière : incrémentée à chaque écriture de
    /// lumière (`set_light*`/`reset_light`). Le cache disque `light.bin`
    /// réutilise le blob compressé d'un chunk dont la révision n'a pas changé
    /// (sauvegarde incrémentale, cf. `saves::LightCacheWriter`).
    light_revision: u64,
    /// Bit `sy` à 1 si la section 16³ contient au moins un bloc non-air.
    /// Évite de scanner 98 304 voxels pour trouver les sections vides.
    section_non_air: u32,
    /// Nombre exact de blocs non-air par section 16³ (`0..=4096`) : permet à
    /// `set_state` de retirer le bit `section_non_air` quand le dernier bloc
    /// d'une section est remplacé par de l'air, sans rescanner les 4 096
    /// voxels. Sans ce compteur, une section vidée restait marquée non vide à
    /// vie (re-maillée, scannée par la LOD et `highest_non_air_y`).
    section_non_air_counts: [u16; 32],
    /// Cache paresseux par section de `LevelChunkSection.isRandomlyTicking`
    /// (`maybeHas`), indexé par `slot` (0 = blocs réagissant aux random ticks,
    /// 1 = cultures seules pour `World::tick_crops`) : bit `sy` de `known` à 1
    /// si la section a été analysée, bit `sy` de `candidates` à 1 si elle
    /// contient au moins un bloc candidat. Invalidé pour la section touchée à
    /// chaque `set_state` ; un chunk neuf/importé part avec `known = 0` et
    /// calcule chaque section à la demande (4 096 indices, palette pré-filtrée).
    rt_section_known: [u32; 2],
    rt_section_candidates: [u32; 2],
    /// Cache du pré-filtre de palette des random ticks (`maybeHas` au niveau
    /// du chunk) : la palette étant en ajout seul, la longueur `known_len`
    /// suffit à valider le résultat `found` (bit 0 = candidats random ticks,
    /// bit 1 = cultures) sans rescanner la palette à chaque tick.
    rt_palette_len: usize,
    rt_palette_found: u8,
    /// La lumière du chunk a-t-elle déjà été **calculée** (`flush_light`) ?
    /// `false` = la valeur par défaut (`FULL_SKY`) n'est qu'un provisoire.
    light_init: bool,
    /// Une écriture hors moteur de lumière (`Chunk::set_state` direct :
    /// worldgen, décoration, aplatissement superflat…) a changé les propriétés
    /// de lumière : le chunk doit être **entièrement recalculé** au prochain
    /// `World::flush_light`.
    light_stale: bool,

    /// Position du chunk en coordonnées de chunk (pas de blocs)
    pub chunk_x: i32,
    pub chunk_z: i32,

    /// `ChunkAccess.inhabitedTime` : ticks passés avec un joueur à portée
    /// d'apparition (< 128 blocs du centre du chunk). Alimente
    /// `Level.getCurrentDifficultyAt` (`DifficultyInstance`) et la clé NBT
    /// `InhabitedTime` (export Anvil). Importé depuis le NBT Java.
    inhabited_time: i64,

    /// Indique si le mesh doit être régénéré
    pub dirty: bool,

    /// Données Java **brutes** préservées lors d'un import Anvil (block
    /// entities, ticks, heightmaps, biomes…). `None` pour un chunk natif.
    pub java: Option<Box<crate::world::java_chunk::JavaChunkData>>,

    /// Sections de biomes Anvil décodées une seule fois à l'import
    /// (`java_biomes::parse_biomes`), partagées par `Arc` avec le mesher
    /// (mélange `biomeBlendRadius` entre chunks Java voisins). `None` pour un
    /// chunk natif ou sans biomes.
    java_biomes: Option<Arc<Vec<crate::world::java_biomes::JavaBiomeSection>>>,

    /// Spawns d'entités de structures (sorcière/chat, illagers, shulkers,
    /// gardiens…) produits avec ce chunk, en coordonnées monde moteur (`y`
    /// local 0..384). Vidés par `World::collect_structure_spawns` à
    /// l'insertion pour être instanciés par l'app.
    pub structure_entity_spawns: Vec<((i32, i32, i32), &'static str)>,
    /// Objets de structures (élytre des cités de l'End) à instancier.
    pub structure_item_spawns: Vec<((i32, i32, i32), &'static str, &'static str)>,
    /// Entités de templates de structures (villageois, animaux, piglins…) et
    /// wagonnets de butin, en coordonnées monde moteur (`y` local 0..384),
    /// produites avec ce chunk ; vidées par `World::collect_structure_spawns`
    /// pour être instanciées par l'app.
    pub structure_template_entity_spawns:
        Vec<crate::world::gen::structure::StructureEntitySpawn>,
    /// Configurations de passerelles de l'End posées par `EndGatewayFeature`
    /// pendant la décoration : `(origine Vanilla x/y/z, exit, exact)`. Le
    /// `World` les adopte dans `World::end_gateways` après la décoration
    /// (`end_gateway::adopt_pending_gateways`). Vide pour un chunk natif/Java
    /// sans feature `end_gateway`.
    pub pending_end_gateways: Vec<((i32, i32, i32), Option<(i32, i32, i32)>, bool)>,

    /// Cache des positions locales `(x, y, z)` des blocs de chaudron
    /// (`CauldronBlock` n'a pas de block entity). Calculé paresseusement par
    /// [`Chunk::cauldron_positions`] et invalidé par `set_state` dès qu'un
    /// chaudron est posé ou retiré. `None` tant qu'aucune précipitation n'a
    /// eu lieu dans le chunk.
    cauldron_cache: Option<Vec<(u16, u16, u16)>>,

    /// Cache des positions locales des blocs `end_portal`/`end_gateway`
    /// (`(x, y, z, kind)` avec `kind` 0 = portail, 1 = passerelle). Le rendu
    /// des portails de l'End (`app::frame::build_end_portal_render_data`) le
    /// consulte à chaque frame au lieu de balayer 98 304 voxels par chunk.
    /// Invalidé par `set_state` quand un portail/passerelle est posé ou retiré.
    portal_cache: Option<Vec<(u16, u16, u16, u8)>>,

    /// Surcharges de biomes par cellule quart 4×4×4 (`/fillbiome`,
    /// `LevelChunk.fillBiomesFromNoise`). Index local = `(qy * 4 + qz) * 4 +
    /// qx` avec `qx`/`qz` dans `0..4` et `qy` dans `0..96` (y moteur / 4).
    /// Une cellule absente reprend le biome du générateur worldgen ; vide
    /// par défaut (aucune allocation par chunk).
    pub(crate) biome_overrides: HashMap<usize, BiomeId, BuildHasherDefault<StateHasher>>,
}

impl Chunk {
    pub fn new(chunk_x: i32, chunk_z: i32) -> Self {
        // Tous les voxels sont de l'air : indices à 0, palette = [air]
        let mut palette = Vec::with_capacity(32);
        palette.push(BLOCK_AIR);
        let mut palette_blocks = Vec::with_capacity(32);
        palette_blocks.push(BLOCK_AIR);
        let mut palette_index = PaletteIndex8::with_capacity_and_hasher(32, Default::default());
        palette_index.insert(BLOCK_AIR, 0u8);
        Self {
            palette,
            palette_blocks,
            palette_index,
            indices: vec![0u8; VOXEL_COUNT],
            indices16: None,
            palette_index16: PaletteIndex16::default(),
            palette_cache_states: [0; PALETTE_CACHE_SLOTS],
            palette_cache_indices: [0; PALETTE_CACHE_SLOTS],
            palette_cache_valid: 0,
            // Provisoire : plein ciel (un chunk non encore éclairé reste
            // lisible plutôt que noir) ; `light_init = false` force le
            // recalcul au premier `flush_light`.
            light: vec![FULL_SKY; VOXEL_COUNT].into_boxed_slice(),
            light_revision: 0,
            section_non_air: 0,
            section_non_air_counts: [0; 32],
            rt_section_known: [0; 2],
            rt_section_candidates: [0; 2],
            rt_palette_len: usize::MAX,
            rt_palette_found: 0,
            light_init: false,
            light_stale: false,
            chunk_x,
            chunk_z,
            inhabited_time: 0,
            dirty: true,
            java: None,
            java_biomes: None,
            cauldron_cache: None,
            portal_cache: None,
            structure_entity_spawns: Vec::new(),
            structure_item_spawns: Vec::new(),
            structure_template_entity_spawns: Vec::new(),
            pending_end_gateways: Vec::new(),
            biome_overrides: HashMap::default(),
        }
    }

    /// Construit un chunk complet depuis un tableau d'**états** (index =
    /// `(y*16 + z)*16 + x`, y moteur `0..383`).
    ///
    /// Utilisé par l'import Anvil (`world::java`) : la palette et les indices
    /// sont construits en une passe, sans 98 304 appels à `set_state`.
    /// L'état d'air est toujours à l'index 0 de la palette (invariant du
    /// stockage) ; la lumière est initialisée à zéro et doit être importée
    /// séparément (`set_light_all` + `mark_light_initialized`).
    pub fn from_states(chunk_x: i32, chunk_z: i32, states: &[u16]) -> Self {
        assert_eq!(
            states.len(),
            VOXEL_COUNT,
            "Chunk::from_states : {} états au lieu de {VOXEL_COUNT}",
            states.len()
        );

        // Passe unique : table dense `état -> index` réutilisée par thread
        // (génération estampillée sur 16 bits) au lieu d'un `HashMap` par
        // voxel — ~98 304 divisions/hachages supprimées par chunk.
        struct StateLookup {
            slots: Vec<u32>,
            generation: u16,
        }
        thread_local! {
            static LOOKUP: std::cell::RefCell<StateLookup> = std::cell::RefCell::new(
                StateLookup { slots: vec![0u32; 1 << 16], generation: 0 }
            );
        }
        LOOKUP.with(|cell| {
            let mut lookup = cell.borrow_mut();
            let generation = if lookup.generation == u16::MAX {
                lookup.slots.fill(0);
                1u16
            } else {
                lookup.generation + 1
            };
            lookup.generation = generation;
            let gen_tag = (generation as u32) << 16;
            let slots = &mut lookup.slots;

            let mut palette: Vec<u16> = Vec::with_capacity(32);
            let mut palette_blocks: Vec<u16> = Vec::with_capacity(32);
            palette.push(BLOCK_AIR);
            palette_blocks.push(crate::world::block::block_of_state(BLOCK_AIR));
            slots[BLOCK_AIR as usize] = gen_tag;
            let mut indices = vec![0u8; VOXEL_COUNT];
            let mut indices16: Option<Vec<u16>> = None;
            let mut section_non_air = 0u32;
            let mut section_non_air_counts = [0u16; 32];
            // Même définition que `replace_states_from_slice` : toute propriété
            // de lumière (filtre/émission) non aérienne rend la lumière périmée.
            let mut light_stale = false;
            for (sy, count) in section_non_air_counts
                .iter_mut()
                .enumerate()
                .take(VOXEL_COUNT / 4096)
            {
                let base = sy * 4096;
                let mut non_air = 0u16;
                let mut any = false;
                for i in base..base + 4096 {
                    let state = states[i];
                    let mut entry = slots[state as usize];
                    let idx = if entry >> 16 == generation as u32 {
                        (entry & 0xFFFF) as u16
                    } else {
                        let idx = palette.len() as u16;
                        palette.push(state);
                        if !light_stale
                            && state != BLOCK_AIR
                            && light::light_props_differ(BLOCK_AIR, state)
                        {
                            light_stale = true;
                        }
                        let block = crate::world::block::block_of_state(state);
                        palette_blocks.push(block);
                        entry = gen_tag | idx as u32;
                        slots[state as usize] = entry;
                        // Dépassement de la palette 8 bits : bascule vers des
                        // indices 16 bits en conservant le préfixe déjà écrit.
                        if indices16.is_none() && palette.len() > u8::MAX as usize + 1 {
                            let mut v = vec![0u16; VOXEL_COUNT];
                            for (slot, &old) in v.iter_mut().zip(indices[..i].iter()) {
                                *slot = old as u16;
                            }
                            indices16 = Some(v);
                            indices = Vec::new();
                        }
                        idx
                    };
                    if let Some(v) = indices16.as_mut() {
                        v[i] = idx;
                    } else {
                        indices[i] = idx as u8;
                    }
                    if palette_blocks[idx as usize] != 0 {
                        non_air = non_air.saturating_add(1);
                        any = true;
                    }
                }
                *count = non_air;
                if any {
                    section_non_air |= 1u32 << sy;
                }
            }
            let use16 = indices16.is_some();
            let (palette_index, palette_index16) = if use16 {
                let table: PaletteIndex16 = palette
                    .iter()
                    .enumerate()
                    .map(|(i, &state)| (state, i as u16))
                    .collect();
                (PaletteIndex8::default(), table)
            } else {
                let table: PaletteIndex8 = palette
                    .iter()
                    .enumerate()
                    .map(|(i, &state)| (state, i as u8))
                    .collect();
                (table, PaletteIndex16::default())
            };

            Self {
                palette,
                palette_blocks,
                palette_index,
                indices,
                indices16,
                palette_index16,
                palette_cache_states: [0; PALETTE_CACHE_SLOTS],
                palette_cache_indices: [0; PALETTE_CACHE_SLOTS],
                palette_cache_valid: 0,
                section_non_air,
                section_non_air_counts,
                rt_section_known: [0; 2],
                rt_section_candidates: [0; 2],
                rt_palette_len: usize::MAX,
                rt_palette_found: 0,
                light: vec![0u8; VOXEL_COUNT].into_boxed_slice(),
                light_revision: 0,
                light_init: false,
                light_stale,
                chunk_x,
                chunk_z,
                inhabited_time: 0,
                dirty: true,
                java: None,
                java_biomes: None,
                cauldron_cache: None,
                portal_cache: None,
                structure_entity_spawns: Vec::new(),
                structure_item_spawns: Vec::new(),
                structure_template_entity_spawns: Vec::new(),
                pending_end_gateways: Vec::new(),
                biome_overrides: HashMap::default(),
            }
        })
    }

    /// Remplace **tous** les états du chunk depuis un tableau d'index linéaire
    /// (`Chunk::index`, longueur `VOXEL_COUNT`), en reconstruisant palette,
    /// indices et compteurs de section en une seule passe.
    ///
    /// Utilisé par le remplissage worldgen initial (`fill_from_noise`) pour
    /// éviter un `set_state` par voxel. L'ancien contenu est supposé être de
    /// l'air (chunk neuf) : `light_stale` est recalculé comme si chaque case
    /// non-air était écrite sur de l'air (`light_props_differ(0, state)`).
    pub fn replace_states_from_slice(&mut self, states: &[u16]) {
        assert_eq!(
            states.len(),
            VOXEL_COUNT,
            "Chunk::replace_states_from_slice : {} états au lieu de {VOXEL_COUNT}",
            states.len()
        );
        // Même table dense réutilisée par thread que `from_states`.
        struct StateLookup {
            slots: Vec<u32>,
            generation: u16,
        }
        thread_local! {
            static LOOKUP: std::cell::RefCell<StateLookup> = std::cell::RefCell::new(
                StateLookup { slots: vec![0u32; 1 << 16], generation: 0 }
            );
        }
        LOOKUP.with(|cell| {
            let mut lookup = cell.borrow_mut();
            let generation = if lookup.generation == u16::MAX {
                lookup.slots.fill(0);
                1u16
            } else {
                lookup.generation + 1
            };
            lookup.generation = generation;
            let gen_tag = (generation as u32) << 16;
            let slots = &mut lookup.slots;

            let mut palette: Vec<u16> = Vec::with_capacity(32);
            let mut palette_blocks: Vec<u16> = Vec::with_capacity(32);
            palette.push(BLOCK_AIR);
            palette_blocks.push(crate::world::block::block_of_state(BLOCK_AIR));
            slots[BLOCK_AIR as usize] = gen_tag;
            let mut indices = vec![0u8; VOXEL_COUNT];
            let mut indices16: Option<Vec<u16>> = None;
            let mut section_non_air = 0u32;
            let mut section_non_air_counts = [0u16; 32];
            let light_stale = self.light_stale
                || states
                    .iter()
                    .any(|&s| s != 0 && light_props_differ(0, s));
            for (sy, count) in section_non_air_counts
                .iter_mut()
                .enumerate()
                .take(VOXEL_COUNT / 4096)
            {
                let base = sy * 4096;
                let mut non_air = 0u16;
                let mut any = false;
                for i in base..base + 4096 {
                    let state = states[i];
                    if state == 0 {
                        continue;
                    }
                    let mut entry = slots[state as usize];
                    let idx = if entry >> 16 == generation as u32 {
                        (entry & 0xFFFF) as u16
                    } else {
                        let idx = palette.len() as u16;
                        palette.push(state);
                        let block = crate::world::block::block_of_state(state);
                        palette_blocks.push(block);
                        entry = gen_tag | idx as u32;
                        slots[state as usize] = entry;
                        if indices16.is_none() && palette.len() > u8::MAX as usize + 1 {
                            let mut v = vec![0u16; VOXEL_COUNT];
                            for (slot, &old) in v.iter_mut().zip(indices[..i].iter()) {
                                *slot = old as u16;
                            }
                            indices16 = Some(v);
                            indices = Vec::new();
                        }
                        idx
                    };
                    if let Some(v) = indices16.as_mut() {
                        v[i] = idx;
                    } else {
                        indices[i] = idx as u8;
                    }
                    if palette_blocks[idx as usize] != 0 {
                        non_air = non_air.saturating_add(1);
                        any = true;
                    }
                }
                *count = non_air;
                if any {
                    section_non_air |= 1u32 << sy;
                }
            }
            let use16 = indices16.is_some();
            let (palette_index, palette_index16) = if use16 {
                let table: PaletteIndex16 = palette
                    .iter()
                    .enumerate()
                    .map(|(i, &state)| (state, i as u16))
                    .collect();
                (PaletteIndex8::default(), table)
            } else {
                let table: PaletteIndex8 = palette
                    .iter()
                    .enumerate()
                    .map(|(i, &state)| (state, i as u8))
                    .collect();
                (table, PaletteIndex16::default())
            };
            self.palette = palette;
            self.palette_blocks = palette_blocks;
            self.palette_index = palette_index;
            self.palette_index16 = palette_index16;
            self.palette_cache_valid = 0;
            self.indices = indices;
            self.indices16 = indices16;
            self.section_non_air = section_non_air;
            self.section_non_air_counts = section_non_air_counts;
            self.rt_section_known = [0; 2];
            self.rt_section_candidates = [0; 2];
            self.rt_palette_len = usize::MAX;
            self.rt_palette_found = 0;
            self.light_stale = light_stale;
            self.dirty = true;
            self.cauldron_cache = None;
            self.portal_cache = None;
        });
    }

    /// Surcharge de biome d'une cellule quart **locale** (`qx`/`qz` dans
    /// `0..4`, `qy` dans `0..96`).
    #[inline]
    pub fn biome_override_local(&self, qx: usize, qy: usize, qz: usize) -> Option<BiomeId> {
        // Cas courant (aucun `/fillbiome` sur ce chunk) : éviter le hachage
        // d'une table vide à chaque interrogation de biome.
        if self.biome_overrides.is_empty() || qx >= 4 || qz >= 4 || qy >= CHUNK_SIZE_Y / 4 {
            return None;
        }
        self.biome_overrides
            .get(&((qy * 4 + qz) * 4 + qx))
            .copied()
    }

    /// Pose (ou retire avec `None`) la surcharge d'une cellule quart locale.
    /// Renvoie `true` si l'état a changé.
    pub fn set_biome_override_local(
        &mut self,
        qx: usize,
        qy: usize,
        qz: usize,
        biome: Option<BiomeId>,
    ) -> bool {
        if qx >= 4 || qz >= 4 || qy >= CHUNK_SIZE_Y / 4 {
            return false;
        }
        let idx = (qy * 4 + qz) * 4 + qx;
        let was_empty = self.biome_overrides.is_empty();
        let changed = match biome {
            Some(id) => {
                if self.biome_overrides.get(&idx) == Some(&id) {
                    false
                } else {
                    self.biome_overrides.insert(idx, id);
                    true
                }
            }
            None => self.biome_overrides.remove(&idx).is_some(),
        };
        if was_empty != self.biome_overrides.is_empty() {
            if self.biome_overrides.is_empty() {
                BIOME_OVERRIDE_CHUNKS.fetch_sub(1, Ordering::Relaxed);
            } else {
                BIOME_OVERRIDE_CHUNKS.fetch_add(1, Ordering::Relaxed);
            }
        }
        changed
    }

    /// Surcharge de biome à une position **monde** (coordonnées moteur),
    /// `None` si la cellule n'appartient pas à ce chunk ou n'est pas surchargée.
    #[inline]
    pub fn biome_override_world(&self, wx: i32, wy: i32, wz: i32) -> Option<BiomeId> {
        if wy < 0 || wy >= CHUNK_SIZE_Y as i32 {
            return None;
        }
        let qx = wx.div_euclid(4);
        let qz = wz.div_euclid(4);
        if qx.div_euclid(4) != self.chunk_x || qz.div_euclid(4) != self.chunk_z {
            return None;
        }
        self.biome_override_local(
            qx.rem_euclid(4) as usize,
            (wy / 4) as usize,
            qz.rem_euclid(4) as usize,
        )
    }

    /// Le chunk porte-t-il au moins une surcharge de biome (`/fillbiome`) ?
    #[inline]
    pub fn has_biome_overrides(&self) -> bool {
        !self.biome_overrides.is_empty()
    }

    // Compteur global des chunks surchargés : voir `BIOME_OVERRIDE_CHUNKS`.
    // `Chunk` n'est pas `Clone` ; le décrément suit exactement la destruction
    // du dernier propriétaire (Arc) pour garder le compteur exact.

    /// Surcharge de biome d'une cellule quart **globale** `(qx, qy, qz)` en
    /// coordonnées moteur (`qy` = y local / 4), `None` si hors de ce chunk.
    #[inline]
    pub fn biome_override_quart_global(&self, qx: i32, qy: i32, qz: i32) -> Option<BiomeId> {
        if qy < 0 || qy >= (CHUNK_SIZE_Y / 4) as i32 {
            return None;
        }
        if qx.div_euclid(4) != self.chunk_x || qz.div_euclid(4) != self.chunk_z {
            return None;
        }
        self.biome_override_local(
            qx.rem_euclid(4) as usize,
            qy as usize,
            qz.rem_euclid(4) as usize,
        )
    }

    /// Données Java brutes (si le chunk vient d'Anvil).
    pub fn java_data(&self) -> Option<&crate::world::java_chunk::JavaChunkData> {
        self.java.as_deref()
    }

    /// Attache les données brutes d'un chunk Java importé (et reprend son
    /// `InhabitedTime` comme `ChunkSerializer.read`).
    pub fn set_java_data(&mut self, data: crate::world::java_chunk::JavaChunkData) {
        self.inhabited_time = data.inhabited_time;
        let sections = crate::world::java_biomes::parse_biomes(&data);
        self.java_biomes = (!sections.is_empty()).then(|| Arc::new(sections));
        self.java = Some(Box::new(data));
    }

    /// Sections de biomes décodées du chunk Java (partagées, sans recopie) :
    /// lues par [`crate::world::mesher::GreedyMesher`] pour teinter les blocs
    /// et mélanger les biomes entre chunks importés voisins.
    pub fn java_biome_sections(
        &self,
    ) -> Option<Arc<Vec<crate::world::java_biomes::JavaBiomeSection>>> {
        self.java_biomes.clone()
    }

    /// `ChunkAccess.getInhabitedTime()` (ticks).
    #[inline]
    pub fn inhabited_time(&self) -> i64 {
        self.inhabited_time
    }

    /// `ChunkAccess.setInhabitedTime(long)`.
    #[inline]
    pub fn set_inhabited_time(&mut self, ticks: i64) {
        self.inhabited_time = ticks;
    }

    /// `ChunkAccess.incrementInhabitedTime(long)`.
    #[inline]
    pub fn increment_inhabited_time(&mut self, delta: i64) {
        self.inhabited_time = self.inhabited_time.saturating_add(delta);
    }

    /// Convertit coordonnées locales (0-15, 0-383, 0-15) en index linéaire
    #[inline]
    pub(crate) fn index(x: usize, y: usize, z: usize) -> usize {
        (y * CHUNK_SIZE_X + z) * CHUNK_SIZE_X + x
    }

    /// Convertit index linéaire en coordonnées locales (inverse de `index`)
    #[inline]
    fn coords(index: usize) -> (usize, usize, usize) {
        let x = index % CHUNK_SIZE_X;
        let yz = index / CHUNK_SIZE_X;
        let z = yz % CHUNK_SIZE_Z;
        let y = yz / CHUNK_SIZE_Z;
        (x, y, z)
    }

    /// État et bloc d'un index linéaire en une seule lecture d'index
    /// (chemin de `set_state` : évite de relire `indices[i]` deux fois).
    #[inline]
    fn get_state_block_by_index(&self, i: usize) -> (u16, u16) {
        if self.palette.len() == 1 {
            return (self.palette[0], self.palette_blocks[0]);
        }
        let idx = match &self.indices16 {
            Some(indices16) => indices16[i] as usize,
            None => self.indices[i] as usize,
        };
        (self.palette[idx], self.palette_blocks[idx])
    }

    /// Lecture d'un état de voxel par index linéaire (via la palette)
    #[inline]
    fn get_at(&self, i: usize) -> u16 {
        // Section homogène (palette à une seule entrée, ex. air/stone plein) :
        // inutile d'aller lire l'index.
        if self.palette.len() == 1 {
            return self.palette[0];
        }
        match &self.indices16 {
            Some(indices16) => self.palette[indices16[i] as usize],
            None => self.palette[self.indices[i] as usize],
        }
    }

    /// Écriture d'un état de voxel par index linéaire (gère palette et bascule
    /// 16 bits). Renvoie l'ID de **bloc** de l'état écrit (`palette_blocks`),
    /// ce qui évite un `block_of_state` redondant dans `set_state`.
    fn set_at(&mut self, i: usize, state: u16) -> u16 {
        if self.indices16.is_some() {
            let (idx, block) = self.index16_or_insert(state);
            self.indices16.as_mut().unwrap()[i] = idx;
            return block;
        }

        let slot = palette_cache_slot(state);
        if self.palette_cache_valid & (1u64 << slot) != 0
            && self.palette_cache_states[slot] == state
        {
            let idx = self.palette_cache_indices[slot];
            self.indices[i] = idx as u8;
            return self.palette_blocks[idx as usize];
        }
        if let Some(&idx) = self.palette_index.get(&state) {
            self.indices[i] = idx;
            self.palette_cache_states[slot] = state;
            self.palette_cache_indices[slot] = idx as u16;
            self.palette_cache_valid |= 1u64 << slot;
            self.palette_blocks[idx as usize]
        } else if self.palette.len() <= u8::MAX as usize {
            // Nouvelle valeur : on l'ajoute à la palette (256 entrées max en 8 bits)
            let idx = self.palette.len() as u8;
            let block = crate::world::block::block_of_state(state);
            self.palette.push(state);
            self.palette_blocks.push(block);
            self.palette_index.insert(state, idx);
            self.palette_cache_states[slot] = state;
            self.palette_cache_indices[slot] = idx as u16;
            self.palette_cache_valid |= 1u64 << slot;
            self.indices[i] = idx;
            block
        } else {
            // Palette pleine : bascule automatique en 16 bits puis ré-écriture
            self.expand_to_16bit();
            self.set_at(i, state)
        }
    }

    /// Index de palette d'un état en mode 16 bits, en l'insérant si besoin.
    /// Renvoie `(index, block_id)`.
    fn index16_or_insert(&mut self, state: u16) -> (u16, u16) {
        if let Some(&idx) = self.palette_index16.get(&state) {
            return (idx, self.palette_blocks[idx as usize]);
        }
        // Une palette ne peut pas dépasser 65 536 valeurs distinctes (u16),
        // donc cet index tient toujours dans un u16.
        let idx = self.palette.len() as u16;
        let block = crate::world::block::block_of_state(state);
        self.palette.push(state);
        self.palette_blocks.push(block);
        self.palette_index16.insert(state, idx);
        (idx, block)
    }

    /// Bascule vers des indices 16 bits (> 256 valeurs distinctes).
    /// Les valeurs existantes sont préservées à l'identique.
    fn expand_to_16bit(&mut self) {
        let indices16: Vec<u16> = self.indices.iter().map(|&idx| idx as u16).collect();
        self.indices16 = Some(indices16);
        self.palette_index16 = self
            .palette
            .iter()
            .enumerate()
            .map(|(i, &value)| (value, i as u16))
            .collect();
        // Libère le stockage 8 bits devenu inutile
        self.indices = Vec::new();
        self.palette_index = PaletteIndex8::default();
        self.palette_cache_valid = 0;
    }

    /// Obtient l'**état** à une position locale (avec bounds checking).
    /// Hors bornes → 0, l'état d'air (`BLOCK_AIR` dans les données Prismarine).
    #[inline]
    /// Une section verticale (16³) est-elle entièrement d'air ? Utilisé pour
    /// ne pas allouer ni mailler les sections vides.
    pub fn section_is_empty(&self, sy: usize) -> bool {
        sy < 32 && self.section_non_air & (1u32 << sy) == 0
    }

    /// La section `sy` contient-elle au moins un bloc de `sorted_block_ids`
    /// (liste triée) ? Équivalent paresseux et mémorisé de
    /// `LevelChunkSection.isRandomlyTicking` (`maybeHas` sur la palette de la
    /// section) : `slot` 0 = candidats aux random ticks, 1 = cultures seules.
    ///
    /// La première interrogation d'une section scanne ses 4 096 indices avec
    /// une table `palette -> bool` (≤ 256 entrées en mode 8 bits) ; les
    /// suivantes sont O(1). `set_state` invalide la section modifiée.
    pub fn section_has_candidates(
        &mut self,
        sy: usize,
        slot: usize,
        sorted_block_ids: &[u16],
    ) -> bool {
        if sy >= 32 || slot >= 2 || sorted_block_ids.is_empty() {
            return false;
        }
        let bit = 1u32 << sy;
        if self.rt_section_known[slot] & bit != 0 {
            return self.rt_section_candidates[slot] & bit != 0;
        }
        let mut found = false;
        if self.section_non_air & bit != 0 {
            // Table `palette -> bool` sur pile quand la palette tient dans
            // 256 entrées (cas courant), sinon sur tas ; aucune allocation
            // dans le chemin chaud.
            let mut stack = [false; 256];
            let heap: Vec<bool>;
            let n = self.palette.len();
            let pal_ok: &[bool] = if n <= stack.len() {
                for (i, &state) in self.palette.iter().enumerate() {
                    stack[i] =
                        sorted_block_ids.binary_search(&block_of_state(state)).is_ok();
                }
                &stack[..n]
            } else {
                heap = self
                    .palette
                    .iter()
                    .map(|&state| {
                        sorted_block_ids
                            .binary_search(&block_of_state(state))
                            .is_ok()
                    })
                    .collect();
                &heap
            };
            let start = sy * 4096;
            let end = start + 4096;
            found = match &self.indices16 {
                Some(indices16) => indices16[start..end]
                    .iter()
                    .any(|&idx| pal_ok[idx as usize]),
                None => self.indices[start..end]
                    .iter()
                    .any(|&idx| pal_ok[idx as usize]),
            };
        }
        self.rt_section_known[slot] |= bit;
        if found {
            self.rt_section_candidates[slot] |= bit;
        } else {
            self.rt_section_candidates[slot] &= !bit;
        }
        found
    }

    /// Coordonnée `y` locale du **plus haut bloc non-air** de la colonne
    /// `(x, z)` (premier bloc non-air en partant du haut, comme le heightmap
    /// `WORLD_SURFACE`), ou `None` si la colonne est vide.
    ///
    /// Le parcours saute les sections 16³ entièrement vides via
    /// `section_non_air` : équivalent exact de `(0..CHUNK_SIZE_Y).rev().find(
    /// |&y| chunk.get_block(x, y, z) != BLOCK_AIR)` mais sans balayer les
    /// ~15 sections d'air au-dessus du terrain (teintes de biome, LOD).
    /// Coordonnée `y` locale la plus haute de la colonne `(x, z)` dont
    /// l'**état** satisfait `pred`, en sautant les sections 16³ entièrement
    /// vides (`section_is_empty`).
    ///
    /// Utilisé par les heightmaps à prédicat (`MOTION_BLOCKING` de la météo et
    /// des éclairs) pour éviter de balayer les ~300 blocs d'air au-dessus du
    /// relief à chaque échantillon.
    pub fn highest_state_y_where<F: FnMut(u16) -> bool>(
        &self,
        x: usize,
        z: usize,
        mut pred: F,
    ) -> Option<usize> {
        if x >= CHUNK_SIZE_X || z >= CHUNK_SIZE_Z {
            return None;
        }
        for sy in (0..CHUNK_SIZE_Y / 16).rev() {
            if self.section_is_empty(sy) {
                continue;
            }
            let base = sy * 16;
            for y in (base..base + 16).rev() {
                if pred(self.get_state(x, y, z)) {
                    return Some(y);
                }
            }
        }
        None
    }

    pub fn highest_non_air_y(&self, x: usize, z: usize) -> Option<usize> {
        if x >= CHUNK_SIZE_X || z >= CHUNK_SIZE_Z {
            return None;
        }
        for sy in (0..CHUNK_SIZE_Y / 16).rev() {
            if self.section_is_empty(sy) {
                continue;
            }
            let base = sy * 16;
            for y in (base..base + 16).rev() {
                if self.get_block(x, y, z) != BLOCK_AIR {
                    return Some(y);
                }
            }
        }
        None
    }

    /// Coordonnée `y` locale du bloc **bloquant le mouvement** le plus haut
    /// d'une colonne (`Heightmap.Types.MOTION_BLOCKING` : solide ou fluide,
    /// les plantes/neige fine non solides sont ignorées), ou `None` si la
    /// colonne n'a aucun bloc.
    ///
    /// Les sections 16³ vides au-dessus du terrain sont sautées via
    /// `section_non_air` : équivalent exact de la boucle descendante sur
    /// `0..CHUNK_SIZE_Y` utilisée par `ice_and_snow_tick`, sans balayer les
    /// ~300 blocs d'air au-dessus du relief à chaque échantillon pluvieux.
    pub fn highest_motion_blocking_y(&self, x: usize, z: usize) -> Option<usize> {
        if x >= CHUNK_SIZE_X || z >= CHUNK_SIZE_Z {
            return None;
        }
        for sy in (0..CHUNK_SIZE_Y / 16).rev() {
            if self.section_is_empty(sy) {
                continue;
            }
            let base = sy * 16;
            for y in (base..base + 16).rev() {
                let b = self.get_block(x, y, z);
                if b == BLOCK_AIR {
                    continue;
                }
                let solid = crate::minecraft_data::collision_boxes(b)
                    .map(|boxes| !boxes.is_empty())
                    .unwrap_or(false);
                if solid || crate::minecraft_data::is_fluid(b) {
                    return Some(y);
                }
            }
        }
        None
    }

    pub fn get_state(&self, x: usize, y: usize, z: usize) -> u16 {
        if x >= CHUNK_SIZE_X || y >= CHUNK_SIZE_Y || z >= CHUNK_SIZE_Z {
            return 0;
        }
        self.get_at(Self::index(x, y, z))
    }

    /// Définit l'**état** à une position locale.
    /// Renvoie `true` si l'écriture a eu lieu (position dans les bornes).
    ///
    /// Si les **propriétés de lumière** de l'état changent (filtre ou
    /// émission, cf. `world::light::light_props_differ`), le chunk est marqué
    /// `light_stale` : l'appelant qui n'est pas le moteur de lumière (worldgen,
    /// décoration, `Chunk::set_state` direct) déclenche ainsi un recalcul
    /// complet au prochain `World::flush_light` ; le moteur, lui, fait une mise
    /// à jour incrémentale et lève le drapeau.
    #[inline]
    pub fn set_state(&mut self, x: usize, y: usize, z: usize, state: u16) -> bool {
        if x < CHUNK_SIZE_X && y < CHUNK_SIZE_Y && z < CHUNK_SIZE_Z {
            let i = Self::index(x, y, z);
            let (old, old_block) = self.get_state_block_by_index(i);
            if old != state {
                let new_block = self.set_at(i, state);
                if self.cauldron_cache.is_some()
                    && (crate::world::block::cauldron::is_cauldron(old_block)
                        || crate::world::block::cauldron::is_cauldron(new_block))
                {
                    self.cauldron_cache = None;
                }
                if self.portal_cache.is_some() {
                    let portal = crate::world::block::portal::end_portal_block_id();
                    let gateway = crate::world::block::portal::end_gateway_block_id();
                    if old_block == portal
                        || old_block == gateway
                        || new_block == portal
                        || new_block == gateway
                    {
                        self.portal_cache = None;
                    }
                }
                let sy = i / (16 * 16 * 16);
                let old_non_air = old_block != 0;
                let new_non_air = new_block != 0;
                if old_non_air != new_non_air {
                    let count = &mut self.section_non_air_counts[sy];
                    if new_non_air {
                        *count = count.saturating_add(1);
                        self.section_non_air |= 1u32 << sy;
                    } else {
                        *count = count.saturating_sub(1);
                        if *count == 0 {
                            self.section_non_air &= !(1u32 << sy);
                        }
                    }
                }
                let section_bit = !(1u32 << sy);
                self.rt_section_known[0] &= section_bit;
                self.rt_section_known[1] &= section_bit;
                // Dès que le chunk est marqué « lumière périmée », le recalcul
                // complet à venir prendra tout en charge : inutile de relire
                // filtre/émission de chaque état écrit (worldgen, chargement,
                // démolition en masse) tant que `light_stale` reste vrai.
                if !self.light_stale && light_props_differ(old, state) {
                    self.light_stale = true;
                }
            }
            self.dirty = true;
            true
        } else {
            false
        }
    }

    /// Obtient le **bloc** à une position locale (niveau bloc, bounds checking).
    #[inline]
    pub fn get_block(&self, x: usize, y: usize, z: usize) -> u16 {
        if x >= CHUNK_SIZE_X || y >= CHUNK_SIZE_Y || z >= CHUNK_SIZE_Z {
            return BLOCK_AIR;
        }
        self.get_block_at(Self::index(x, y, z))
    }

    /// État d'une position locale **déjà validée** par l'appelant (pas de
    /// rebouclage de bornes : chemin chaud du mesher).
    #[inline]
    pub(crate) fn state_in_bounds(&self, x: usize, y: usize, z: usize) -> u16 {
        debug_assert!(x < CHUNK_SIZE_X && y < CHUNK_SIZE_Y && z < CHUNK_SIZE_Z);
        self.get_at(Self::index(x, y, z))
    }

    /// État d'un **index linéaire** déjà validé (`0..VOXEL_COUNT`) : chemin
    /// chaud des balayages groupés (`World::fill_states_box`) qui parcourent
    /// une ligne en incrémentant l'index (pas de multiplication ni de bornes
    /// par voxel).
    #[inline]
    pub(crate) fn state_at_index_in_bounds(&self, i: usize) -> u16 {
        debug_assert!(i < VOXEL_COUNT);
        self.get_at(i)
    }

    /// Bloc d'une position locale **déjà validée** (`palette_blocks`).
    #[inline]
    pub(crate) fn block_in_bounds(&self, x: usize, y: usize, z: usize) -> u16 {
        debug_assert!(x < CHUNK_SIZE_X && y < CHUNK_SIZE_Y && z < CHUNK_SIZE_Z);
        self.get_block_at(Self::index(x, y, z))
    }

    /// État + bloc d'une position locale **déjà validée**.
    #[inline]
    pub(crate) fn state_and_block_in_bounds(
        &self,
        x: usize,
        y: usize,
        z: usize,
    ) -> (u16, u16) {
        debug_assert!(x < CHUNK_SIZE_X && y < CHUNK_SIZE_Y && z < CHUNK_SIZE_Z);
        let i = Self::index(x, y, z);
        if self.palette.len() == 1 {
            return (self.palette[0], self.palette_blocks[0]);
        }
        let idx = match &self.indices16 {
            Some(indices16) => indices16[i] as usize,
            None => self.indices[i] as usize,
        };
        (self.palette[idx], self.palette_blocks[idx])
    }

    /// État, bloc et lumière d'une position locale **déjà validée** en un seul
    /// calcul d'index (chemin chaud du mesher : AO + lumière par coin).
    #[inline]
    pub(crate) fn state_block_light_in_bounds(
        &self,
        x: usize,
        y: usize,
        z: usize,
    ) -> (u16, u16, u8) {
        debug_assert!(x < CHUNK_SIZE_X && y < CHUNK_SIZE_Y && z < CHUNK_SIZE_Z);
        self.state_block_light_at_index(Self::index(x, y, z))
    }

    /// État et lumière d'un **index linéaire** déjà validé (chemin chaud du
    /// BFS de lumière : pas de lecture de `palette_blocks` inutile).
    #[inline]
    pub(crate) fn state_and_light_at_index(&self, i: usize) -> (u16, u8) {
        debug_assert!(i < VOXEL_COUNT);
        if self.palette.len() == 1 {
            return (self.palette[0], self.light[i]);
        }
        let idx = match &self.indices16 {
            Some(indices16) => indices16[i] as usize,
            None => self.indices[i] as usize,
        };
        (self.palette[idx], self.light[i])
    }

    /// État, bloc et lumière d'un **index linéaire** déjà validé.
    #[inline]
    pub(crate) fn state_block_light_at_index(&self, i: usize) -> (u16, u16, u8) {
        debug_assert!(i < VOXEL_COUNT);
        if self.palette.len() == 1 {
            return (self.palette[0], self.palette_blocks[0], self.light[i]);
        }
        let idx = match &self.indices16 {
            Some(indices16) => indices16[i] as usize,
            None => self.indices[i] as usize,
        };
        (self.palette[idx], self.palette_blocks[idx], self.light[i])
    }

    /// État et lumière d'une position locale **déjà validée**.
    #[inline]
    pub(crate) fn state_and_light_in_bounds(
        &self,
        x: usize,
        y: usize,
        z: usize,
    ) -> (u16, u8) {
        debug_assert!(x < CHUNK_SIZE_X && y < CHUNK_SIZE_Y && z < CHUNK_SIZE_Z);
        let i = Self::index(x, y, z);
        if self.palette.len() == 1 {
            return (self.palette[0], self.light[i]);
        }
        let idx = match &self.indices16 {
            Some(indices16) => indices16[i] as usize,
            None => self.indices[i] as usize,
        };
        (self.palette[idx], self.light[i])
    }

    /// Lumière d'une position locale **déjà validée**.
    #[inline]
    pub(crate) fn light_in_bounds(&self, x: usize, y: usize, z: usize) -> u8 {
        debug_assert!(x < CHUNK_SIZE_X && y < CHUNK_SIZE_Y && z < CHUNK_SIZE_Z);
        self.light[Self::index(x, y, z)]
    }

    /// Écriture de la lumière d'une position locale **déjà validée** (chemin
    /// chaud du BFS de lumière incrémental : pas de rebouclage de bornes ni de
    /// second calcul d'index).
    #[inline]
    pub(crate) fn set_light_in_bounds(
        &mut self,
        x: usize,
        y: usize,
        z: usize,
        value: u8,
    ) {
        debug_assert!(x < CHUNK_SIZE_X && y < CHUNK_SIZE_Y && z < CHUNK_SIZE_Z);
        self.light[Self::index(x, y, z)] = value;
        self.light_revision = self.light_revision.wrapping_add(1);
    }

    /// Bloc d'un index linéaire (via le cache de palette), air hors bornes.
    #[inline]
    fn get_block_at(&self, i: usize) -> u16 {
        if self.palette_blocks.len() == 1 {
            return self.palette_blocks[0];
        }
        match &self.indices16 {
            Some(indices16) => self.palette_blocks[indices16[i] as usize],
            None => self.palette_blocks[self.indices[i] as usize],
        }
    }

    /// **État et bloc** d'un voxel local en une seule lecture de palette
    /// (chemin chaud du mesher : évite un `block_of_state` séparé).
    #[inline]
    pub fn get_state_and_block(&self, x: usize, y: usize, z: usize) -> (u16, u16) {
        if x >= CHUNK_SIZE_X || y >= CHUNK_SIZE_Y || z >= CHUNK_SIZE_Z {
            return (0, BLOCK_AIR);
        }
        let i = Self::index(x, y, z);
        if self.palette.len() == 1 {
            return (self.palette[0], self.palette_blocks[0]);
        }
        let idx = match &self.indices16 {
            Some(indices16) => indices16[i] as usize,
            None => self.indices[i] as usize,
        };
        (self.palette[idx], self.palette_blocks[idx])
    }

    /// Définit le **bloc** à une position locale : écrit son état par défaut.
    #[inline]
    pub fn set_block(&mut self, x: usize, y: usize, z: usize, block_id: u16) {
        self.set_state(x, y, z, default_state(block_id));
    }

    /// Obtient l'état en coordonnées monde
    pub fn get_state_world(&self, wx: i32, wy: i32, wz: i32) -> u16 {
        let lx = wx - self.chunk_x * CHUNK_SIZE_X as i32;
        let lz = wz - self.chunk_z * CHUNK_SIZE_Z as i32;
        if lx < 0
            || lx >= CHUNK_SIZE_X as i32
            || lz < 0
            || lz >= CHUNK_SIZE_Z as i32
            || wy < 0
            || wy >= CHUNK_SIZE_Y as i32
        {
            return 0;
        }
        self.get_state(lx as usize, wy as usize, lz as usize)
    }

    /// Définit l'état en coordonnées monde
    pub fn set_state_world(&mut self, wx: i32, wy: i32, wz: i32, state: u16) {
        let lx = wx - self.chunk_x * CHUNK_SIZE_X as i32;
        let lz = wz - self.chunk_z * CHUNK_SIZE_Z as i32;
        if lx >= 0
            && lx < CHUNK_SIZE_X as i32
            && lz >= 0
            && lz < CHUNK_SIZE_Z as i32
            && wy >= 0
            && wy < CHUNK_SIZE_Y as i32
        {
            self.set_state(lx as usize, wy as usize, lz as usize, state);
        }
    }

    /// Obtient le bloc en coordonnées monde
    pub fn get_block_world(&self, wx: i32, wy: i32, wz: i32) -> u16 {
        let lx = wx - self.chunk_x * CHUNK_SIZE_X as i32;
        let lz = wz - self.chunk_z * CHUNK_SIZE_Z as i32;
        if lx < 0
            || lx >= CHUNK_SIZE_X as i32
            || lz < 0
            || lz >= CHUNK_SIZE_Z as i32
            || wy < 0
            || wy >= CHUNK_SIZE_Y as i32
        {
            return BLOCK_AIR;
        }
        self.get_block(lx as usize, wy as usize, lz as usize)
    }

    /// Définit le bloc en coordonnées monde
    pub fn set_block_world(&mut self, wx: i32, wy: i32, wz: i32, block_id: u16) {
        let lx = wx - self.chunk_x * CHUNK_SIZE_X as i32;
        let lz = wz - self.chunk_z * CHUNK_SIZE_Z as i32;
        if lx >= 0
            && lx < CHUNK_SIZE_X as i32
            && lz >= 0
            && lz < CHUNK_SIZE_Z as i32
            && wy >= 0
            && wy < CHUNK_SIZE_Y as i32
        {
            self.set_block(lx as usize, wy as usize, lz as usize, block_id);
        }
    }

    // ─────────────────────────── Lumière ───────────────────────────
    //
    // Une valeur `u8` par voxel : `skylight << 4 | blocklight` (deux nibbles,
    // comme les `DataLayer` Vanilla). Voir `world::light` pour le moteur.

    /// Lumière packée à une position locale. Hors bornes : `FULL_SKY`
    /// (au-dessus du monde) — même convention que le mesher.
    #[inline]
    pub fn get_light(&self, x: usize, y: usize, z: usize) -> u8 {
        if x >= CHUNK_SIZE_X || y >= CHUNK_SIZE_Y || z >= CHUNK_SIZE_Z {
            return FULL_SKY;
        }
        self.light[Self::index(x, y, z)]
    }

    /// Définit la lumière packée à une position locale (`false` hors bornes).
    #[inline]
    pub fn set_light(&mut self, x: usize, y: usize, z: usize, value: u8) -> bool {
        if x < CHUNK_SIZE_X && y < CHUNK_SIZE_Y && z < CHUNK_SIZE_Z {
            self.light[Self::index(x, y, z)] = value;
            self.light_revision = self.light_revision.wrapping_add(1);
            true
        } else {
            false
        }
    }

    /// Lumière packée par index linéaire (index = `(y*16 + z)*16 + x`).
    #[inline]
    pub fn light_at_index(&self, i: usize) -> u8 {
        if i < VOXEL_COUNT {
            self.light[i]
        } else {
            FULL_SKY
        }
    }

    /// Écriture de la lumière par index linéaire.
    #[inline]
    pub fn set_light_at_index(&mut self, i: usize, value: u8) {
        if i < VOXEL_COUNT {
            self.light[i] = value;
            self.light_revision = self.light_revision.wrapping_add(1);
        }
    }

    /// Écriture de la lumière par index linéaire **déjà validé** (chemin chaud
    /// du BFS de lumière incrémental).
    #[inline]
    pub(crate) fn set_light_at_index_in_bounds(&mut self, i: usize, value: u8) {
        debug_assert!(i < VOXEL_COUNT);
        self.light[i] = value;
        self.light_revision = self.light_revision.wrapping_add(1);
    }

    /// Skylight (nibble haut) à une position locale.
    #[inline]
    pub fn sky_light(&self, x: usize, y: usize, z: usize) -> u8 {
        self.get_light(x, y, z) >> 4
    }

    /// Blocklight (nibble bas) à une position locale.
    #[inline]
    pub fn block_light(&self, x: usize, y: usize, z: usize) -> u8 {
        self.get_light(x, y, z) & 0x0F
    }

    /// La lumière du chunk a-t-elle été calculée au moins une fois ?
    #[inline]
    pub fn light_init(&self) -> bool {
        self.light_init
    }

    /// Le chunk doit-il être entièrement recalculé (écriture hors moteur) ?
    #[inline]
    pub fn light_stale(&self) -> bool {
        self.light_stale
    }

    /// Marque le chunk comme à recalculer (utilisé par le moteur de lumière
    /// après une mise à jour incrémentale complète, ou par les appelants qui
    /// écrivent des blocs hors `World`).
    #[inline]
    pub fn mark_light_stale(&mut self) {
        self.light_stale = true;
    }

    /// Lève le drapeau `light_stale` (mise à jour incrémentale effectuée).
    #[inline]
    pub fn clear_light_stale(&mut self) {
        self.light_stale = false;
    }

    /// Marque la lumière comme calculée (`World::flush_light`).
    #[inline]
    pub fn mark_light_initialized(&mut self) {
        self.light_init = true;
        self.light_stale = false;
    }

    /// Vue brute sur les 98 304 octets de lumière (moteur de lumière).
    #[inline]
    pub fn light_slice(&self) -> &[u8] {
        &self.light
    }

    /// Révision des octets de lumière (voir `saves::LightCacheWriter`).
    #[inline]
    pub fn light_revision(&self) -> u64 {
        self.light_revision
    }

    /// Restaure la révision de lumière depuis le cache disque, après
    /// [`Chunk::set_light_all`], pour que la sauvegarde suivante réutilise le
    /// blob compressé inchangé.
    pub(crate) fn restore_light_revision(&mut self, revision: u64) {
        self.light_revision = revision;
    }

    /// Remplace toute la lumière du chunk (recalcul complet).
    pub fn set_light_all(&mut self, light: &[u8]) {
        debug_assert_eq!(light.len(), VOXEL_COUNT);
        self.light.copy_from_slice(&light[..VOXEL_COUNT]);
        self.light_revision = self.light_revision.wrapping_add(1);
    }

    /// Remet la lumière à zéro (base d'un recalcul complet).
    pub fn reset_light(&mut self) {
        self.light.fill(0);
        self.light_revision = self.light_revision.wrapping_add(1);
    }

    /// États de la palette (index de palette → état).
    #[inline]
    pub fn palette_states(&self) -> &[u16] {
        &self.palette
    }

    /// Bloc de chaque entrée de palette (miroir de `palette_states`, chemin
    /// chaud du mesher qui lit état + bloc sans repasser par la palette).
    #[inline]
    pub(crate) fn palette_blocks(&self) -> &[u16] {
        &self.palette_blocks
    }

    /// Indices de palette 8 bits (octet par voxel, mode courant).
    #[inline]
    pub(crate) fn palette_indices8(&self) -> &[u8] {
        &self.indices
    }

    /// Indices de palette 16 bits quand la palette a débordé 256 entrées.
    #[inline]
    pub(crate) fn palette_indices16(&self) -> Option<&[u16]> {
        self.indices16.as_deref()
    }

    /// Index de palette d'un voxel par index linéaire (chemin rapide du moteur
    /// de lumière : les propriétés sont précalculées par palette).
    #[inline]
    pub fn palette_index_at(&self, i: usize) -> usize {
        match &self.indices16 {
            Some(indices16) => indices16[i] as usize,
            None => self.indices[i] as usize,
        }
    }

    /// Remplit le filtre de lumière par voxel et la liste des sources
    /// émettrices à partir de la table `palette -> (filtre, émission)`
    /// (chemin de `prepare_focus`). Le choix `indices`/`indices16` est fait
    /// une seule fois pour tout le chunk au lieu d'un test par voxel.
    pub fn fill_light_filter_and_emitted(
        &self,
        palette_filter_emission: &[(u8, u8)],
        filter: &mut [u8],
        emitted: &mut Vec<(u32, u8)>,
    ) {
        debug_assert_eq!(filter.len(), VOXEL_COUNT);
        match &self.indices16 {
            Some(indices16) => {
                for (i, (&pi, slot)) in indices16.iter().zip(filter.iter_mut()).enumerate() {
                    let (f, e) = palette_filter_emission[pi as usize];
                    *slot = f;
                    if e != 0 {
                        emitted.push((i as u32, e));
                    }
                }
            }
            None => {
                for (i, (&pi, slot)) in self.indices.iter().zip(filter.iter_mut()).enumerate() {
                    let (f, e) = palette_filter_emission[pi as usize];
                    *slot = f;
                    if e != 0 {
                        emitted.push((i as u32, e));
                    }
                }
            }
        }
    }

    /// Remplit le chunk avec un terrain basique Vanilla-like
    pub fn generate_basic_terrain(&mut self) {
        // Y=0 à Y=60 : Stone
        // Y=61 à Y=63 : Dirt
        // Y=64 : Grass Block
        // Y>64 : Air

        for x in 0..CHUNK_SIZE_X {
            for z in 0..CHUNK_SIZE_Z {
                for y in 0..=60 {
                    self.set_block(x, y, z, BLOCK_STONE);
                }
                for y in 61..=63 {
                    self.set_block(x, y, z, BLOCK_DIRT);
                }
                self.set_block(x, 64, z, BLOCK_GRASS_BLOCK);
            }
        }
        self.dirty = true;
    }

    /// Itère sur tous les blocs non-air avec callback (niveau **bloc** : les
    /// états d'un même bloc sont fusionnés en son ID de bloc).
    pub fn for_each_block<F>(&self, mut f: F)
    where
        F: FnMut(usize, usize, usize, u16),
    {
        for i in 0..VOXEL_COUNT {
            let state = self.get_at(i);
            if !is_air_state(state) {
                let (x, y, z) = Self::coords(i);
                f(x, y, z, block_of_state(state));
            }
        }
    }

    /// Lecture d'un **bloc** par index linéaire (index = (y*16 + z)*16 + x).
    /// Remplace l'ancien accès direct `chunk.blocks[i]` ; renvoie l'air hors bornes.
    #[inline]
    pub fn block_at_index(&self, i: usize) -> u16 {
        if i < VOXEL_COUNT {
            self.get_block_at(i)
        } else {
            BLOCK_AIR
        }
    }

    /// Lecture d'un **état** par index linéaire (index = (y*16 + z)*16 + x).
    /// Renvoie l'état d'air (0) hors bornes.
    #[inline]
    pub fn state_at_index(&self, i: usize) -> u16 {
        if i < VOXEL_COUNT {
            self.get_at(i)
        } else {
            0
        }
    }

    /// Nombre de blocs non-air du chunk (remplace l'ancien parcours de `blocks`).
    pub fn non_air_count(&self) -> usize {
        match &self.indices16 {
            Some(indices16) => indices16
                .iter()
                .filter(|&&idx| !is_air_state(self.palette[idx as usize]))
                .count(),
            None => self
                .indices
                .iter()
                .filter(|&&idx| !is_air_state(self.palette[idx as usize]))
                .count(),
        }
    }

    /// Le chunk contient-il au moins un **état** du bloc `block_id` ?
    ///
    /// Test O(palette) (≤ 256 entrées) : pré-filtre bon marché pour éviter un
    /// parcours des 98 304 voxels (tick des cultures, recherches de blocs…).
    #[inline]
    pub fn contains_block(&self, block_id: u16) -> bool {
        self.palette_blocks.contains(&block_id)
    }

    /// Vrai si la palette contient l'un des blocs de `block_ids` (`palette_blocks`
    /// est lue directement, sans repasser par `block_of_state`).
    #[inline]
    pub fn contains_any_block_ids(&self, block_ids: &[u16]) -> bool {
        if block_ids.is_empty() {
            return false;
        }
        self.palette_blocks
            .iter()
            .any(|block| block_ids.contains(block))
    }

    /// Positions locales `(x, y, z)` de tous les blocs de chaudron du chunk.
    ///
    /// Le résultat est **mis en cache** (les chaudrons n'ont pas de block
    /// entity) et invalidé par `set_state` quand un chaudron est posé ou
    /// retiré. Le premier calcul filtre la palette puis ne parcourt que les
    /// sections 16³ non vides ; les ticks de pluie suivants sont O(nombre de
    /// chaudrons) au lieu de scanner 98 304 voxels par chunk et par tick.
    pub fn cauldron_positions(&mut self) -> &[(u16, u16, u16)] {
        if self.cauldron_cache.is_none() {
            let ids = crate::world::block::cauldron::block_ids();
            let mut out: Vec<(u16, u16, u16)> = Vec::new();
            // Pré-filtre par palette : un chunk sans chaudron dans sa palette
            // (cas majoritaire) évite le balayage complet des sections.
            let has_cauldron_in_palette =
                !ids.is_empty() && self.palette_blocks.iter().any(|block| ids.contains(block));
            if has_cauldron_in_palette && self.section_non_air != 0 {
                let pal_ok: Vec<bool> = self
                    .palette_blocks
                    .iter()
                    .map(|block| ids.contains(block))
                    .collect();
                for sy in 0..(CHUNK_SIZE_Y / 16) {
                    if self.section_non_air & (1u32 << sy) == 0 {
                        continue;
                    }
                    let start = sy * 4096;
                    let end = start + 4096;
                    match &self.indices16 {
                        Some(indices16) => {
                            for i in start..end {
                                if pal_ok[indices16[i] as usize] {
                                    let x = i % 16;
                                    let yz = i / 16;
                                    out.push((x as u16, (yz / 16) as u16, (yz % 16) as u16));
                                }
                            }
                        }
                        None => {
                            for i in start..end {
                                if pal_ok[self.indices[i] as usize] {
                                    let x = i % 16;
                                    let yz = i / 16;
                                    out.push((x as u16, (yz / 16) as u16, (yz % 16) as u16));
                                }
                            }
                        }
                    }
                }
            }
            self.cauldron_cache = Some(out);
        }
        self.cauldron_cache.as_deref().unwrap_or(&[])
    }

    /// Positions locales `(x, y, z, kind)` des blocs `end_portal` (`kind = 0`)
    /// et `end_gateway` (`kind = 1`), mises en cache et invalidées par
    /// [`Chunk::set_state`] quand l'un de ces blocs est posé ou retiré.
    ///
    /// Même principe que [`Chunk::cauldron_positions`] : pré-filtre par palette
    /// puis balayage des seules sections non vides au premier appel, O(1)
    /// ensuite pour `build_end_portal_render_data` à chaque frame.
    pub fn portal_positions(&mut self) -> &[(u16, u16, u16, u8)] {
        if self.portal_cache.is_none() {
            let portal = crate::world::block::portal::end_portal_block_id();
            let gateway = crate::world::block::portal::end_gateway_block_id();
            let mut out: Vec<(u16, u16, u16, u8)> = Vec::new();
            let has_any = self.palette_blocks.iter().any(|&b| b == portal || b == gateway);
            if has_any && self.section_non_air != 0 {
                let pal_kind: Vec<u8> = self
                    .palette_blocks
                    .iter()
                    .map(|&b| {
                        if b == portal {
                            1
                        } else if b == gateway {
                            2
                        } else {
                            0
                        }
                    })
                    .collect();
                for sy in 0..(CHUNK_SIZE_Y / 16) {
                    if self.section_non_air & (1u32 << sy) == 0 {
                        continue;
                    }
                    let start = sy * 4096;
                    let end = start + 4096;
                    match &self.indices16 {
                        Some(indices16) => {
                            for i in start..end {
                                let k = pal_kind[indices16[i] as usize];
                                if k != 0 {
                                    let x = i % 16;
                                    let yz = i / 16;
                                    out.push((
                                        x as u16,
                                        (yz / 16) as u16,
                                        (yz % 16) as u16,
                                        k - 1,
                                    ));
                                }
                            }
                        }
                        None => {
                            for i in start..end {
                                let k = pal_kind[self.indices[i] as usize];
                                if k != 0 {
                                    let x = i % 16;
                                    let yz = i / 16;
                                    out.push((
                                        x as u16,
                                        (yz / 16) as u16,
                                        (yz % 16) as u16,
                                        k - 1,
                                    ));
                                }
                            }
                        }
                    }
                }
            }
            self.portal_cache = Some(out);
        }
        self.portal_cache.as_deref().unwrap_or(&[])
    }

    /// Pré-filtre par palette pour une **liste triée** d'IDs de blocs
    /// (`LevelChunkSection.maybeHas` sur plusieurs blocs) : un seul parcours
    /// de la palette avec recherche binaire par entrée, au lieu d'un parcours
    /// complet de la palette pour chaque bloc candidat.
    #[inline]
    pub fn contains_any_block_sorted(&self, sorted_block_ids: &[u16]) -> bool {
        if sorted_block_ids.is_empty() {
            return false;
        }
        self.palette.iter().any(|&state| {
            sorted_block_ids
                .binary_search(&block_of_state(state))
                .is_ok()
        })
    }

    /// Variante **mémorisée par chunk** de [`Self::contains_any_block_sorted`]
    /// pour les random ticks (`slot` : 0 = candidats random ticks, 1 =
    /// cultures). La palette du chunk étant en ajout seul, le résultat n'est
    /// recalculé que quand sa longueur change : un chunk sans bloc candidat
    /// reste un O(1) par tick au lieu de reparcourir sa palette.
    pub fn has_random_tick_candidates(
        &mut self,
        slot: usize,
        sorted_block_ids: &[u16],
    ) -> bool {
        if slot >= 2 || sorted_block_ids.is_empty() {
            return false;
        }
        let n = self.palette.len();
        if self.rt_palette_len != n {
            self.rt_palette_len = n;
            self.rt_palette_found = 0;
        }
        let bit = 1u8 << slot;
        if self.rt_palette_found & (bit << 4) == 0 {
            let found = self.palette.iter().any(|&state| {
                sorted_block_ids
                    .binary_search(&block_of_state(state))
                    .is_ok()
            });
            let known = self.rt_palette_found & !(bit << 4);
            self.rt_palette_found = if found {
                known | bit | (bit << 4)
            } else {
                known | (bit << 4)
            };
        }
        self.rt_palette_found & bit != 0
    }

    /// Vérifie si un bloc est solide (possède une boîte de collision)
    #[inline]
    pub fn is_solid(block_id: u16) -> bool {
        crate::minecraft_data::collision_boxes(block_id)
            .map(|b| !b.is_empty())
            .unwrap_or(false)
    }

    /// Vérifie si un bloc est transparent (eau, lave) → passe transparente
    #[inline]
    pub fn is_transparent(block_id: u16) -> bool {
        crate::minecraft_data::is_fluid(block_id)
    }

    /// Vérifie si une face doit être rendue (voisin est air ou hors chunk).
    ///
    /// Comparaison au niveau **bloc** : deux états d'un même bloc s'occultent
    /// mutuellement (pas encore de culling par état).
    pub fn should_render_face(&self, x: usize, y: usize, z: usize, face: Face) -> bool {
        let block_id = self.get_block(x, y, z);
        if block_id == BLOCK_AIR {
            return false;
        }

        let (dx, dy, dz) = face.normal();
        let nx = x as i32 + dx;
        let ny = y as i32 + dy;
        let nz = z as i32 + dz;

        // Hors limites du chunk = face visible (le chunk voisin gérera sa propre bordure)
        if nx < 0
            || nx >= CHUNK_SIZE_X as i32
            || ny < 0
            || ny >= CHUNK_SIZE_Y as i32
            || nz < 0
            || nz >= CHUNK_SIZE_Z as i32
        {
            return true;
        }

        let neighbor_id = self.get_block(nx as usize, ny as usize, nz as usize);

        // Règle de culling (`Block.shouldRenderFace`) :
        //  - même bloc           → face cachée seulement si `skipRendering`
        //                          (verre/glace/slime/miel/eau…), **pas** pour
        //                          les feuilles ;
        //  - voisin opaque plein → face cachée (il l'occulte) ;
        //  - sinon (air, eau, feuilles, croix, modèle) → face visible.
        if neighbor_id == block_id && same_block_skips_rendering(block_id) {
            return false;
        }
        if is_occluding(neighbor_id) {
            return false;
        }
        true
    }

    /// Nombre total de blocs dans le chunk
    pub const fn block_count() -> usize {
        CHUNK_SIZE_X * CHUNK_SIZE_Y * CHUNK_SIZE_Z
    }

    /// Copie rapide d'une **colonne** `x` du chunk (blocs + états + lumière
    /// packée) pour les bordures de voisins du mesher.
    ///
    /// Les tableaux de sortie sont **compacts** sur la fenêtre verticale
    /// `y ∈ y0..y1` : `rows = y1 - y0`, longueur `16 × rows`, index
    /// `[z * rows + (y - y0)]` (voir `NeighborBorders::cell_index`). Une copie
    /// complète (`y0 = 0`, `y1 = 384`) garde exactement l'ancienne disposition
    /// `[z * 384 + y]` ; une bande de section ne réserve plus que ~1/6 de la
    /// mémoire. Un chunk à palette constante remplit sans lire d'indices.
    #[inline]
    pub(crate) fn copy_border_column(
        &self,
        x: usize,
        y0: usize,
        y1: usize,
        blocks: &mut [u16],
        states: &mut [u16],
        light: &mut [u8],
    ) {
        let y1 = y1.min(CHUNK_SIZE_Y);
        if y0 >= y1 || x >= CHUNK_SIZE_X {
            return;
        }
        let rows = y1 - y0;
        debug_assert_eq!(blocks.len(), rows * CHUNK_SIZE_Z);
        debug_assert_eq!(states.len(), rows * CHUNK_SIZE_Z);
        debug_assert_eq!(light.len(), rows * CHUNK_SIZE_Z);
        let pal = &self.palette_blocks;
        let spal = &self.palette;
        if pal.len() == 1 {
            let value = pal[0];
            let svalue = spal[0];
            for y in y0..y1 {
                let dy = y - y0;
                for z in 0..CHUNK_SIZE_Z {
                    let dst = z * rows + dy;
                    let src = (y * CHUNK_SIZE_X + z) * CHUNK_SIZE_X + x;
                    blocks[dst] = value;
                    states[dst] = svalue;
                    light[dst] = self.light[src];
                }
            }
        } else if let Some(indices16) = &self.indices16 {
            for y in y0..y1 {
                let dy = y - y0;
                for z in 0..CHUNK_SIZE_Z {
                    let dst = z * rows + dy;
                    let src = (y * CHUNK_SIZE_X + z) * CHUNK_SIZE_X + x;
                    let pi = indices16[src] as usize;
                    blocks[dst] = pal[pi];
                    states[dst] = spal[pi];
                    light[dst] = self.light[src];
                }
            }
        } else {
            for y in y0..y1 {
                let dy = y - y0;
                for z in 0..CHUNK_SIZE_Z {
                    let dst = z * rows + dy;
                    let src = (y * CHUNK_SIZE_X + z) * CHUNK_SIZE_X + x;
                    let pi = self.indices[src] as usize;
                    blocks[dst] = pal[pi];
                    states[dst] = spal[pi];
                    light[dst] = self.light[src];
                }
            }
        }
    }

    /// Idem [`Self::copy_border_column`] pour une **ligne** `z` : index compact
    /// `[x * rows + (y - y0)]`.
    #[inline]
    pub(crate) fn copy_border_row(
        &self,
        z: usize,
        y0: usize,
        y1: usize,
        blocks: &mut [u16],
        states: &mut [u16],
        light: &mut [u8],
    ) {
        let y1 = y1.min(CHUNK_SIZE_Y);
        if y0 >= y1 || z >= CHUNK_SIZE_Z {
            return;
        }
        let rows = y1 - y0;
        debug_assert_eq!(blocks.len(), rows * CHUNK_SIZE_X);
        debug_assert_eq!(states.len(), rows * CHUNK_SIZE_X);
        debug_assert_eq!(light.len(), rows * CHUNK_SIZE_X);
        let pal = &self.palette_blocks;
        let spal = &self.palette;
        if pal.len() == 1 {
            let value = pal[0];
            let svalue = spal[0];
            for y in y0..y1 {
                let dy = y - y0;
                for x in 0..CHUNK_SIZE_X {
                    let dst = x * rows + dy;
                    let src = (y * CHUNK_SIZE_X + z) * CHUNK_SIZE_X + x;
                    blocks[dst] = value;
                    states[dst] = svalue;
                    light[dst] = self.light[src];
                }
            }
        } else if let Some(indices16) = &self.indices16 {
            for y in y0..y1 {
                let dy = y - y0;
                for x in 0..CHUNK_SIZE_X {
                    let dst = x * rows + dy;
                    let src = (y * CHUNK_SIZE_X + z) * CHUNK_SIZE_X + x;
                    let pi = indices16[src] as usize;
                    blocks[dst] = pal[pi];
                    states[dst] = spal[pi];
                    light[dst] = self.light[src];
                }
            }
        } else {
            for y in y0..y1 {
                let dy = y - y0;
                for x in 0..CHUNK_SIZE_X {
                    let dst = x * rows + dy;
                    let src = (y * CHUNK_SIZE_X + z) * CHUNK_SIZE_X + x;
                    let pi = self.indices[src] as usize;
                    blocks[dst] = pal[pi];
                    states[dst] = spal[pi];
                    light[dst] = self.light[src];
                }
            }
        }
    }

    pub fn get_atlas_uvs(&self, block_id: u16, face_name: &str) -> UvRect {
        // Mapping statique des UVs basé sur l'ordre dans l'atlas
        // L'atlas est généré dans l'ordre: dirt, grass_top, grass_side, stone, water
        // Grille 2x2 + 1: (0,0)=dirt, (16,0)=grass_top, (0,16)=grass_side, (16,16)=stone, (0,32)=water
        let (atlas_x, atlas_y) = match (block_id, face_name) {
            (1, _) => (0, 0),        // Dirt - toutes faces
            (2, "top") => (16, 0),   // Grass top
            (2, "side") => (0, 16),  // Grass side
            (2, "bottom") => (0, 0), // Grass bottom = dirt
            (3, _) => (16, 16),      // Stone - toutes faces
            (4, _) => (0, 32),       // Water - toutes faces
            _ => (0, 0),             // Fallback
        };

        UvRect::new(atlas_x, atlas_y, 32, 48)
    }
}

impl fmt::Debug for Chunk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Chunk")
            .field("position", &format!("({}, {})", self.chunk_x, self.chunk_z))
            .field("non_air_blocks", &self.non_air_count())
            .field("dirty", &self.dirty)
            .finish()
    }
}

impl Drop for Chunk {
    fn drop(&mut self) {
        if !self.biome_overrides.is_empty() {
            // Compteur saturant : un éventuel déséquilibre de test ne doit
            // jamais faire déborder le compteur global (au pire on retombe
            // sur le chemin lent avec verrou, toujours correct).
            let _ = BIOME_OVERRIDE_CHUNKS.try_update(
                Ordering::Relaxed,
                Ordering::Relaxed,
                |n| n.checked_sub(1),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Round-trip set_block/get_block sur les 98 304 voxels.
    #[test]
    fn palette_round_trip_all_voxels() {
        let ids = [
            BLOCK_STONE,
            BLOCK_AIR,
            BLOCK_DIRT,
            BLOCK_GRASS_BLOCK,
            BLOCK_WATER,
        ];
        let mut chunk = Chunk::new(0, 0);

        for i in 0..Chunk::block_count() {
            let (x, y, z) = Chunk::coords(i);
            chunk.set_block(x, y, z, ids[i % ids.len()]);
        }
        for i in 0..Chunk::block_count() {
            let (x, y, z) = Chunk::coords(i);
            let expected = ids[i % ids.len()];
            assert_eq!(chunk.get_block(x, y, z), expected, "get_block en {i}");
            assert_eq!(chunk.block_at_index(i), expected, "block_at_index en {i}");
        }

        // Deuxième passe : tout en pierre, puis vérification complète
        for i in 0..Chunk::block_count() {
            let (x, y, z) = Chunk::coords(i);
            chunk.set_block(x, y, z, BLOCK_STONE);
        }
        for i in 0..Chunk::block_count() {
            let (x, y, z) = Chunk::coords(i);
            assert_eq!(chunk.get_block(x, y, z), BLOCK_STONE);
        }
        assert_eq!(chunk.non_air_count(), Chunk::block_count());
        assert!(
            chunk.indices16.is_none(),
            "5 valeurs distinctes doivent tenir en 8 bits"
        );
    }

    /// La bascule > 256 valeurs distinctes préserve toutes les valeurs.
    #[test]
    fn palette_fallback_beyond_256_values() {
        let mut chunk = Chunk::new(0, 0);
        // La palette démarre avec l'air (index 0) : 255 valeurs ajoutées = 256 entrées,
        // la 256e valeur distincte supplémentaire force la bascule 16 bits.
        let max_8bit = 255u16;
        for v in 1..=max_8bit {
            let (x, y, z) = Chunk::coords(v as usize);
            chunk.set_block(x, y, z, v);
        }
        assert!(
            chunk.indices16.is_none(),
            "256 entrées de palette = encore en 8 bits"
        );

        let trigger = max_8bit + 1;
        let (x, y, z) = Chunk::coords(trigger as usize);
        chunk.set_block(x, y, z, trigger);
        assert!(
            chunk.indices16.is_some(),
            "257e valeur distincte = bascule 16 bits"
        );
        assert_eq!(chunk.palette.len(), 257);

        // Toutes les valeurs écrites avant la bascule sont préservées
        for v in 1..=trigger {
            let (x, y, z) = Chunk::coords(v as usize);
            assert_eq!(chunk.get_block(x, y, z), v);
        }
        assert_eq!(chunk.block_at_index(0), BLOCK_AIR);

        // Le chunk reste pleinement fonctionnel après la bascule
        let (x, y, z) = Chunk::coords(1000);
        chunk.set_block(x, y, z, BLOCK_OAK_STAIRS);
        assert_eq!(chunk.get_block(x, y, z), BLOCK_OAK_STAIRS);
        chunk.set_block(x, y, z, BLOCK_AIR);
        assert_eq!(chunk.get_block(x, y, z), BLOCK_AIR);
        assert_eq!(chunk.non_air_count(), trigger as usize);

        // Encore plus de valeurs distinctes : aucun panic
        for v in (trigger + 1)..=(trigger + 500) {
            let (x, y, z) = Chunk::coords(v as usize);
            chunk.set_block(x, y, z, v);
        }
        // palette = air (index 0) + les 756 valeurs distinctes 1..=756
        assert_eq!(chunk.palette.len(), 1 + 756);
        let (x, y, z) = Chunk::coords(756);
        assert_eq!(chunk.get_block(x, y, z), 756);
    }

    /// `from_states` construit palette + indices en une passe (import Anvil).
    #[test]
    fn from_states_builds_palette_and_16bit() {
        let stone = default_state(BLOCK_STONE);
        let mut states = vec![BLOCK_AIR; VOXEL_COUNT];
        states[0] = stone;
        states[1] = stone;
        states[2] = default_state(BLOCK_DIRT);
        let chunk = Chunk::from_states(2, 3, &states);
        assert_eq!((chunk.chunk_x, chunk.chunk_z), (2, 3));
        assert_eq!(chunk.palette[0], BLOCK_AIR);
        assert_eq!(chunk.get_state(0, 0, 0), stone);
        assert_eq!(chunk.get_state(1, 0, 0), stone);
        assert_eq!(chunk.get_state(2, 0, 0), default_state(BLOCK_DIRT));
        assert_eq!(chunk.get_state(3, 0, 0), BLOCK_AIR);
        assert!(chunk.indices16.is_none());

        // > 256 états distincts → bascule automatique en 16 bits.
        let mut many = vec![BLOCK_AIR; VOXEL_COUNT];
        for (i, slot) in many.iter_mut().take(300).enumerate() {
            *slot = 1000 + i as u16;
        }
        let chunk = Chunk::from_states(0, 0, &many);
        assert!(chunk.indices16.is_some());
        let (x, y, z) = Chunk::coords(299);
        assert_eq!(chunk.get_state(x, y, z), 1299);
    }

    /// La lumière importée est stockée telle quelle et marquée initialisée.
    #[test]
    fn imported_light_is_stored_and_marked_initialized() {
        let mut chunk = Chunk::from_states(0, 0, &vec![BLOCK_AIR; VOXEL_COUNT]);
        let mut light = vec![0u8; VOXEL_COUNT];
        light[Chunk::index(1, 2, 3)] = (15 << 4) | 7;
        chunk.set_light_all(&light);
        chunk.mark_light_initialized();
        assert_eq!(chunk.get_light(1, 2, 3), (15 << 4) | 7);
        assert_eq!(chunk.sky_light(1, 2, 3), 15);
        assert_eq!(chunk.block_light(1, 2, 3), 7);
        assert!(chunk.light_init());
        assert!(!chunk.light_stale());
    }

    /// Le drapeau `dirty` est posé par set_block et préservé sinon.
    #[test]
    fn dirty_flag_is_preserved_and_set() {
        let mut chunk = Chunk::new(0, 0);
        assert!(chunk.dirty, "un chunk neuf est sale");

        chunk.dirty = false;
        chunk.set_block(0, 0, 0, BLOCK_STONE);
        assert!(chunk.dirty, "set_block doit salir le chunk");

        chunk.dirty = false;
        assert_eq!(chunk.get_block(0, 0, 0), BLOCK_STONE);
        assert!(!chunk.dirty, "get_block ne doit pas salir le chunk");

        chunk.dirty = false;
        chunk.set_block(999, 0, 0, BLOCK_STONE); // hors bornes : ignoré
        assert!(!chunk.dirty, "set_block hors bornes ne doit rien changer");
        assert_eq!(chunk.get_block(999, 0, 0), BLOCK_AIR);

        chunk.dirty = false;
        chunk.generate_basic_terrain();
        assert!(chunk.dirty, "generate_basic_terrain doit salir le chunk");
    }

    /// Les indices occupent au plus 1 octet par voxel (et bien ≤ l'ancien u16/voxel).
    #[test]
    fn packed_indices_use_one_byte_per_voxel() {
        let mut chunk = Chunk::new(0, 0);
        chunk.generate_basic_terrain();

        assert!(
            chunk.indices16.is_none(),
            "le terrain basique tient en 8 bits"
        );
        assert_eq!(
            chunk.indices.len(),
            Chunk::block_count(),
            "1 slot par voxel"
        );

        let packed_bytes = chunk.indices.len() * std::mem::size_of::<u8>();
        let old_bytes = Chunk::block_count() * std::mem::size_of::<u16>();
        assert!(packed_bytes <= Chunk::block_count(), "≤ 1 octet/voxel");
        assert!(
            packed_bytes * 2 <= old_bytes,
            "au moins 2x plus compact que u16/voxel"
        );
    }

    /// Palette : air en index 0, valeurs uniques, et index cohérents.
    #[test]
    fn palette_is_unique_and_air_is_index_zero() {
        let mut chunk = Chunk::new(0, 0);
        let values = [
            BLOCK_STONE,
            BLOCK_DIRT,
            BLOCK_STONE,
            BLOCK_AIR,
            BLOCK_GRASS_BLOCK,
        ];
        for (i, id) in values.iter().copied().enumerate() {
            let (x, y, z) = Chunk::coords(i);
            chunk.set_block(x, y, z, id);
        }

        assert_eq!(chunk.palette[0], BLOCK_AIR);
        let mut unique = chunk.palette.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(
            unique.len(),
            chunk.palette.len(),
            "aucun doublon dans la palette"
        );

        if chunk.indices16.is_none() {
            for (idx, &value) in chunk.palette.iter().enumerate() {
                assert_eq!(chunk.palette_index.get(&value), Some(&(idx as u8)));
            }
        } else {
            for (idx, &value) in chunk.palette.iter().enumerate() {
                assert_eq!(chunk.palette_index16.get(&value), Some(&(idx as u16)));
            }
        }
    }

    /// `for_each_block` et `non_air_count` sont cohérents avec le contenu.
    #[test]
    fn highest_non_air_y_egale_le_balayage_naif() {
        let mut chunk = Chunk::new(0, 0);
        assert_eq!(chunk.highest_non_air_y(0, 0), None, "chunk vide");
        chunk.set_block(3, 5, 7, BLOCK_STONE);
        chunk.set_block(3, 300, 7, BLOCK_DIRT);
        chunk.set_block(4, 383, 15, BLOCK_GRASS_BLOCK);
        // L'air posé au-dessus (section 23) ne doit pas masquer le terrain.
        chunk.set_block(3, 320, 7, BLOCK_AIR);
        assert_eq!(chunk.highest_non_air_y(3, 7), Some(300));
        assert_eq!(chunk.highest_non_air_y(4, 15), Some(383));
        assert_eq!(chunk.highest_non_air_y(3, 8), None);
        assert_eq!(chunk.highest_non_air_y(16, 0), None, "hors bornes");
        // Équivalence avec le balayage historique sur toutes les colonnes.
        for x in 0..CHUNK_SIZE_X {
            for z in 0..CHUNK_SIZE_Z {
                let naive = (0..CHUNK_SIZE_Y)
                    .rev()
                    .find(|&y| chunk.get_block(x, y, z) != BLOCK_AIR);
                assert_eq!(chunk.highest_non_air_y(x, z), naive, "colonne ({x},{z})");
            }
        }
    }

    /// `section_non_air` est remis à zéro quand le dernier bloc non-air
    /// d'une section est retiré (compteur par section), y compris après un
    /// remplacement multi-blocs et un aller-retour `set_block`/`BLOCK_AIR`.
    #[test]
    fn section_videe_retrouve_section_is_empty() {
        let mut chunk = Chunk::new(0, 0);
        assert!(chunk.section_is_empty(5));
        chunk.set_block(2, 80, 3, BLOCK_STONE);
        assert!(!chunk.section_is_empty(5), "80 = section 5");
        chunk.set_block(2, 80, 3, BLOCK_AIR);
        assert!(chunk.section_is_empty(5), "dernier bloc retiré");
        assert_eq!(chunk.highest_non_air_y(2, 3), None);

        // Plusieurs blocs dans deux sections : seule la section vidée le devient.
        chunk.set_block(0, 64, 0, BLOCK_STONE);
        chunk.set_block(1, 64, 0, BLOCK_STONE);
        chunk.set_block(0, 200, 0, BLOCK_DIRT);
        chunk.set_block(0, 64, 0, BLOCK_AIR);
        assert!(!chunk.section_is_empty(4), "il reste un bloc en section 4");
        chunk.set_block(1, 64, 0, BLOCK_AIR);
        assert!(chunk.section_is_empty(4));
        assert!(!chunk.section_is_empty(12), "200 = section 12");
        assert_eq!(chunk.highest_non_air_y(0, 0), Some(200));

        // `from_states` initialise les compteurs (retrait → section vide).
        let mut states = vec![0u16; VOXEL_COUNT];
        states[Chunk::index(1, 90, 1)] = crate::world::block::default_state(BLOCK_STONE);
        let mut rebuilt = Chunk::from_states(0, 0, &states);
        assert!(!rebuilt.section_is_empty(5));
        rebuilt.set_block(1, 90, 1, BLOCK_AIR);
        assert!(rebuilt.section_is_empty(5));
    }

    #[test]
    fn for_each_block_matches_non_air_count() {
        let mut chunk = Chunk::new(0, 0);
        chunk.set_block(1, 2, 3, BLOCK_STONE);
        chunk.set_block(15, 383, 15, BLOCK_GRASS_BLOCK);
        chunk.set_block(0, 0, 0, BLOCK_WATER);

        let mut seen = Vec::new();
        chunk.for_each_block(|x, y, z, id| seen.push((x, y, z, id)));
        seen.sort_unstable();

        assert_eq!(
            seen,
            vec![
                (0, 0, 0, BLOCK_WATER),
                (1, 2, 3, BLOCK_STONE),
                (15, 383, 15, BLOCK_GRASS_BLOCK)
            ]
        );
        assert_eq!(chunk.non_air_count(), 3);

        let debug = format!("{:?}", chunk);
        assert!(debug.contains("non_air_blocks"));
        assert!(debug.contains("3"));
    }

    /// Round-trip **état** sur les 98 304 voxels : `get_state`/`state_at_index`
    /// rendent l'état écrit, `get_block` rend son bloc.
    #[test]
    fn state_round_trip_all_voxels() {
        // États réels Prismarine : air, eau level=0, bûche axis=y, escalier
        // par défaut, dalle par défaut, dernier état des données.
        let states = [0u16, 80, 131, 2885, 11024, 24134];
        let mut chunk = Chunk::new(0, 0);

        for i in 0..Chunk::block_count() {
            let (x, y, z) = Chunk::coords(i);
            assert!(chunk.set_state(x, y, z, states[i % states.len()]));
        }
        for i in 0..Chunk::block_count() {
            let (x, y, z) = Chunk::coords(i);
            let expected = states[i % states.len()];
            assert_eq!(chunk.get_state(x, y, z), expected, "get_state en {i}");
            assert_eq!(chunk.state_at_index(i), expected, "state_at_index en {i}");
            assert_eq!(
                chunk.get_block(x, y, z),
                block_of_state(expected),
                "get_block en {i}"
            );
            assert_eq!(chunk.block_at_index(i), block_of_state(expected));
        }
        assert!(
            chunk.indices16.is_none(),
            "6 états distincts tiennent en 8 bits"
        );

        // Hors bornes : état d'air, écriture refusée, dirty inchangé.
        chunk.dirty = false;
        assert_eq!(chunk.get_state(999, 0, 0), 0);
        assert_eq!(chunk.state_at_index(Chunk::block_count()), 0);
        assert!(!chunk.set_state(999, 0, 0, 2885));
        assert!(!chunk.dirty, "set_state hors bornes ne doit rien changer");
    }

    /// `set_block` écrit l'état **par défaut** du bloc et `get_block` le relit.
    #[test]
    fn set_block_stores_default_state() {
        let mut chunk = Chunk::new(0, 0);
        chunk.set_block(1, 2, 3, BLOCK_OAK_STAIRS);
        assert_eq!(chunk.get_state(1, 2, 3), default_state(BLOCK_OAK_STAIRS));
        assert_eq!(chunk.get_block(1, 2, 3), BLOCK_OAK_STAIRS);

        // Écraser par un état explicite puis revenir au bloc : l'état par
        // défaut est réécrit.
        let other = default_state(BLOCK_STONE);
        chunk.set_state(1, 2, 3, other);
        assert_eq!(chunk.get_state(1, 2, 3), other);
        assert_eq!(chunk.get_block(1, 2, 3), BLOCK_STONE);
        chunk.set_block(1, 2, 3, BLOCK_OAK_STAIRS);
        assert_eq!(chunk.get_state(1, 2, 3), default_state(BLOCK_OAK_STAIRS));
    }

    /// La bascule > 256 **états** distincts préserve tous les états (le format
    /// 16 bits est inchangé).
    #[test]
    fn state_fallback_beyond_256_values() {
        let mut chunk = Chunk::new(0, 0);
        for v in 1..=255u16 {
            let (x, y, z) = Chunk::coords(v as usize);
            chunk.set_state(x, y, z, v);
        }
        assert!(
            chunk.indices16.is_none(),
            "256 entrées de palette = encore en 8 bits"
        );

        let trigger = 256u16;
        let (x, y, z) = Chunk::coords(trigger as usize);
        chunk.set_state(x, y, z, trigger);
        assert!(
            chunk.indices16.is_some(),
            "257e état distinct = bascule 16 bits"
        );
        assert_eq!(chunk.palette.len(), 257);

        for v in 1..=trigger {
            let (x, y, z) = Chunk::coords(v as usize);
            assert_eq!(chunk.get_state(x, y, z), v);
            assert_eq!(chunk.state_at_index(v as usize), v);
        }
        assert_eq!(chunk.state_at_index(0), 0);

        // Encore plus d'états distincts : aucun panic, tout est préservé.
        for v in (trigger + 1)..=756u16 {
            let (x, y, z) = Chunk::coords(v as usize);
            chunk.set_state(x, y, z, v);
        }
        assert_eq!(chunk.palette.len(), 1 + 756);
        let (x, y, z) = Chunk::coords(756);
        assert_eq!(chunk.get_state(x, y, z), 756);
        assert_eq!(chunk.get_block(x, y, z), block_of_state(756));
        assert_eq!(chunk.non_air_count(), 756);
    }

    /// **Mesure reproductible** (`#[ignore]`) : coût de `from_states` (98 304
    /// états, ~20 valeurs distinctes) et de `set_state` sur un chunk réel
    /// (édition d'une section complète, palette déjà peuplée).
    /// `cargo test --bin minecraft_rs --profile test bench_palette_chunk -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_palette_chunk() {
        let states_in: Vec<u16> = (0..VOXEL_COUNT)
            .map(|i| match i % 20 {
                0 => BLOCK_AIR,
                1 => BLOCK_STONE,
                2 => BLOCK_DIRT,
                3 => BLOCK_GRASS_BLOCK,
                4 => BLOCK_WATER,
                5 => BLOCK_SAND,
                6 => BLOCK_OAK_LOG,
                7 => BLOCK_OAK_LEAVES,
                8 => default_state(BLOCK_OAK_STAIRS),
                9 => default_state(BLOCK_OAK_SLAB),
                n => 200 + n as u16,
            })
            .collect();
        let iterations = 50usize;
        let t = std::time::Instant::now();
        let mut acc = 0u64;
        for _ in 0..iterations {
            let chunk = Chunk::from_states(0, 0, &states_in);
            acc = acc.wrapping_add(chunk.non_air_count() as u64);
        }
        let from = t.elapsed();
        let mut chunk = Chunk::from_states(0, 0, &states_in);
        let t = std::time::Instant::now();
        for round in 0..iterations {
            for i in 0..4096usize {
                let x = i % 16;
                let z = (i / 16) % 16;
                let y = (i / 256) % 16;
                let state = states_in[(i + round) % states_in.len()];
                if chunk.set_state(x, y, z, state) {
                    acc = acc.wrapping_add(1);
                }
            }
        }
        let edits = t.elapsed();
        println!(
            "[PALETTE-CHUNK] {} from_states : {:.2} ms/op ; {} édititions set_state : {:.2} ms ({:.1} ns/édition), acc={acc}",
            iterations,
            from.as_secs_f64() * 1000.0 / iterations as f64,
            iterations * 4096,
            edits.as_secs_f64() * 1000.0,
            edits.as_secs_f64() * 1e9 / (iterations * 4096) as f64,
        );
    }

    /// `replace_states_from_slice` reconstruit exactement les mêmes états,
    /// compteurs de section et palette que `from_states` (y compris le
    /// basculement 16 bits au-delà de 256 états distincts).
    #[test]
    fn replace_states_from_slice_equivaut_a_from_states() {
        // Données chargées : le drapeau `light_stale` dépend des propriétés
        // de lumière des états (filtre/émission), il doit être identique quelle
        // que soit l'initialisation globale de la suite parallèle.
        let _ = crate::minecraft_data::init();
        let mut states = vec![0u16; VOXEL_COUNT];
        for (i, slot) in states.iter_mut().enumerate() {
            if i % 7 == 0 {
                continue;
            }
            let sy = i / 4096;
            let local = i % 4096;
            *slot = if i % 997 == 0 {
                // Plus de 256 états distincts pour exercer le mode 16 bits.
                (300 + (i % 400)) as u16
            } else {
                (1 + sy * 3 + (local % 5)) as u16
            };
        }
        let reference = Chunk::from_states(0, 0, &states);
        let mut chunk = Chunk::new(0, 0);
        chunk.replace_states_from_slice(&states);
        assert_eq!(chunk.non_air_count(), reference.non_air_count());
        for sy in 0..(VOXEL_COUNT / 4096) {
            assert_eq!(chunk.section_is_empty(sy), reference.section_is_empty(sy), "section {sy}");
        }
        for i in 0..VOXEL_COUNT {
            let x = i % 16;
            let z = (i / 16) % 16;
            let y = i / 256;
            assert_eq!(chunk.get_state(x, y, z), states[i], "voxel {i}");
            assert_eq!(chunk.get_block(x, y, z), reference.get_block(x, y, z), "bloc {i}");
        }
        // Même indicateur de lumière périmée que la construction de référence.
        assert_eq!(chunk.light_stale, reference.light_stale);
        let air = vec![0u16; VOXEL_COUNT];
        chunk.replace_states_from_slice(&air);
        assert_eq!(chunk.non_air_count(), 0);
        for sy in 0..(VOXEL_COUNT / 4096) {
            assert!(chunk.section_is_empty(sy));
        }
    }


    /// Le cache direct-mappé `état -> index` de `set_at` reste cohérent après
    /// collisions (plus de 64 états écrits en boucle), bascule 8→16 bits et
    /// reconstruction complète de la palette (`replace_states_from_slice`).
    #[test]
    fn cache_palette_direct_mappe_et_reconstruction() {
        let mut chunk = Chunk::new(0, 0);
        for round in 0..4u16 {
            for i in 0..4096usize {
                let x = i % 16;
                let z = (i / 16) % 16;
                let y = (i / 256) % 16;
                let state = 10 + ((i as u16 + round * 17) % 90);
                assert!(chunk.set_state(x, y, z, state));
            }
        }
        for i in 0..4096usize {
            let x = i % 16;
            let z = (i / 16) % 16;
            let y = (i / 256) % 16;
            let state = 10 + ((i as u16 + 3 * 17) % 90);
            assert_eq!(chunk.get_state(x, y, z), state);
            assert_eq!(chunk.get_block(x, y, z), block_of_state(state));
        }
        // Reconstruction complète : la palette change, le cache doit repartir.
        let states: Vec<u16> = (0..VOXEL_COUNT)
            .map(|i| match i % 5 {
                0 => 0,
                1 => 1,
                2 => 2,
                3 => 3,
                _ => 4,
            })
            .collect();
        chunk.replace_states_from_slice(&states);
        for i in 0..VOXEL_COUNT {
            assert_eq!(chunk.state_at_index(i), states[i]);
        }
        // Nouvelle écriture après reconstruction (état jamais vu par l'ancien cache).
        assert!(chunk.set_state(3, 4, 5, 777));
        assert_eq!(chunk.get_state(3, 4, 5), 777);
        assert_eq!(chunk.get_block(3, 4, 5), block_of_state(777));
    }

    /// Cache `portal_positions` : positions et nature exactes de
    /// `end_portal`/`end_gateway`, invalidé par `set_state` à la pose comme au
    /// retrait (sans rescanner 98 304 voxels à chaque frame).
    #[test]
    fn cache_portails_invalide_par_set_state() {
        let _ = crate::minecraft_data::init();
        let portal_id = crate::world::block::portal::end_portal_block_id();
        let gateway_id = crate::world::block::portal::end_gateway_block_id();
        let portal = crate::world::block::default_state(portal_id);
        let gateway = crate::world::block::default_state(gateway_id);
        let mut chunk = Chunk::new(0, 0);
        assert!(chunk.portal_positions().is_empty());
        assert!(chunk.set_state(2, 70, 3, portal));
        assert!(chunk.set_state(15, 5, 15, gateway));
        let positions = chunk.portal_positions().to_vec();
        assert_eq!(
            positions,
            vec![(15, 5, 15, 1), (2, 70, 3, 0)],
            "ordre d'index (y croissant) : passerelle y=5 puis portail y=70"
        );
        // Lecture répétée : cache chaud, même résultat.
        assert_eq!(chunk.portal_positions(), positions.as_slice());
        // Retrait du portail : le cache est invalidé et ne garde que la passerelle.
        assert!(chunk.set_state(2, 70, 3, 0));
        assert_eq!(chunk.portal_positions(), &[(15, 5, 15, 1)]);
        // Ajout d'un portail dans une section vierge : invalidation aussi.
        assert!(chunk.set_state(7, 200, 9, portal));
        assert_eq!(chunk.portal_positions(), &[(15, 5, 15, 1), (7, 200, 9, 0)]);
        // Retrait de tout : cache vide.
        assert!(chunk.set_state(15, 5, 15, 0));
        assert!(chunk.set_state(7, 200, 9, 0));
        assert!(chunk.portal_positions().is_empty());
    }

}
