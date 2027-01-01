// world/light.rs - Moteur de lumière (skylight + blocklight) Vanilla 1.20.1
//
// **Vérité** : `mcp_reborn` (`LevelLightEngine`, `LightEngine`, `SkyLightEngine`,
// `BlockLightEngine`, `ChunkSkyLightSources`, `ModelBlockRenderer.
// AmbientOcclusionFace`). Ce module en est une transcription simplifiée mais
// fidèle sur les points qui comptent :
//
//   - **Stockage** : un octet par voxel dans `Chunk::light`
//     (`skylight << 4 | blocklight`), deux nibbles comme les `DataLayer`
//     Vanilla. `saves` stocke les états *et* un cache de lumière
//     (`light.bin`, zlib, invalidé par empreinte des états/level) : au
//     chargement le BFS n'est refait que pour les chunks absents du cache.
//   - **Skylight** : 15 du haut de colonne jusqu'au **premier bloc occultant**
//     (`getLightBlock != 0`, Vanilla `ChunkSkyLightSources.lowestSourceY`),
//     0 en dessous ; la diffusion horizontale/verticale reprend ensuite par BFS
//     (atténuation `niveau - max(1, filtre)` comme `LightEngine.getOpacity`).
//   - **Blocklight** : sources = `getLightEmission` de l'état (table
//     `blocks.json` `emitLight` corrigée par les `lightLevel(...)` de
//     `Blocks.java` 1.20.1 : `litBlockEmission` fourneau 13 / lampe 15 /
//     minerai de redstone 9 / torche de redstone 7 / feux de camp 15 et 10 /
//     gâteaux-bougies 3, bougies `3 × candles` si allumées, bloc `light`
//     `level`, lichen lumineux `7` si au moins une face, lianes des cavernes
//     `14` si baies, ancre de réapparition `floor(charges × 15 / 4)`, bernicle
//     `3 + 3 × pickles` si immergé), diffusion BFS d'atténuation 1 (par
//     filtre).
//   - **Mises à jour** : `set_state_world` fait une mise à jour **incrémentale**
//     (retrait BFS de la lumière dérivée + re-diffusion), jamais un recalcul
//     complet ; le recalcul complet est réservé au chargement/décoration/
//     écritures hors `World` (drapeau `Chunk::light_stale`).
//
// Simplifications documentées (assumées) :
//   - pas de files `enqueue` différées : le BFS est exécuté immédiatement
//     (borné par l'atténuation ≤ 15 blocs autour de chaque changement) ;
//   - la forme exacte des blocs (`useShapeForLightOcclusion`) n'est pas
//     évaluée en général : le filtre est celui du **bloc** (`filterLight` de
//     `blocks.json` : 0/1/15), corrigé pour les états dont la forme d'occlusion
//     est un cube plein (`isSolidRender` de `BlockBehaviour.getLightBlock`) :
//     dalles `type=double` et `snow[layers=8]` filtrent 15, les demi-dalles et
//     la neige fine laissent passer (les escaliers/dalles simples gardent leur
//     table) ;
//   - les bordures inter-chunks portent **bloc + état** (`NeighborBorders`
//     `*_state`) : le filtre est lu par état (`state_light_filter`), plus de
//     repli sur le seul bloc ;
//   - un recalcul complet de chunk propage ses écritures de bordure vers les
//     voisins **déjà chargés** (seconde passe sur toutes les clés chargées
//     ayant reçu une écriture, pas seulement celles de la file) ; si le chunk
//     recalculé était déjà éclairé (écriture directe, décoration), ses 4
//     voisins chargés sont réinclus dans la même passe pour propager aussi
//     les baisses (source retirée en bordure).
use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};

use rayon::prelude::*;

use crate::world::block::{block_of_state, property};
use crate::world::chunk::{
    BLOCK_BLAST_FURNACE, BLOCK_FURNACE, BLOCK_REDSTONE_LAMP, BLOCK_SMOKER, CHUNK_SIZE_X,
    CHUNK_SIZE_Y, CHUNK_SIZE_Z,
};
use crate::world::world::{ChunkKey, ChunkSet, NeighborBorders, World};

/// Niveau de lumière maximal (Vanilla `LightEngine.MAX_LEVEL`).
pub const LIGHT_MAX: u8 = 15;
/// Lumière par défaut d'une cellule **hors** données : plein ciel (au-dessus du
/// monde, ou voisin de chunk non chargé — comportement historique du mesher :
/// un voisin absent compte comme de l'air).
pub const FULL_SKY: u8 = LIGHT_MAX << 4;
/// Pleine luminosité (ciel + blocs), comme le `0xF000F0` de Vanilla.
pub const FULL_BRIGHT: u8 = (LIGHT_MAX << 4) | LIGHT_MAX;

/// Packe `(skylight, blocklight)` en un octet (nibbles).
#[inline]
pub fn pack_light(sky: u8, block: u8) -> u8 {
    ((sky & LIGHT_MAX) << 4) | (block & LIGHT_MAX)
}

/// Nibble **skylight** d'une valeur packée.
#[inline]
pub fn sky_light_of(packed: u8) -> u8 {
    packed >> 4
}

/// Nibble **blocklight** d'une valeur packée.
#[inline]
pub fn block_light_of(packed: u8) -> u8 {
    packed & LIGHT_MAX
}

/// Remplace le nibble skylight d'une valeur packée.
#[inline]
pub fn with_sky_light(packed: u8, sky: u8) -> u8 {
    (packed & LIGHT_MAX) | ((sky & LIGHT_MAX) << 4)
}

/// Remplace le nibble blocklight d'une valeur packée.
#[inline]
pub fn with_block_light(packed: u8, block: u8) -> u8 {
    (packed & (LIGHT_MAX << 4)) | (block & LIGHT_MAX)
}

// ─────────────────────── Propriétés de lumière des états ────────────────────

/// Filtre de lumière d'un **bloc** (Vanilla `getLightBlock`, 0..15) : depuis
/// `blocks.json` (`filterLight`, 0/1/15) ; repli registre (bloc occultant → 15)
/// tant que les données Prismarine ne sont pas chargées.
pub fn block_light_filter(block_id: u16) -> u8 {
    match crate::minecraft_data::block_by_id(block_id) {
        Some(info) => (info.filter_light as u8).min(LIGHT_MAX),
        None => {
            if crate::world::chunk::is_occluding(block_id) {
                LIGHT_MAX
            } else {
                0
            }
        }
    }
}

/// Émission de lumière d'un **bloc** (Vanilla `getLightEmission`, 0..15),
/// depuis `blocks.json` (`emitLight`) — l'état par défaut du bloc.
pub fn block_light_emission(block_id: u16) -> u8 {
    crate::minecraft_data::block_by_id(block_id)
        .map(|info| (info.emit_light as u8).min(LIGHT_MAX))
        .unwrap_or(0)
}

/// Tables denses par **état** : `(filtre, émission)` précalculés une fois
/// pour tous les états connus du registre (`state_count()`). Le mesher appelle
/// `state_light_emission` pour chaque cellule voisine de chaque face : sans ce
/// cache, chaque appel relisait `block_of_state`, `block_by_id` et — pour les
/// fourneaux/lampe — la propriété `lit`. Si le registre n'est pas installé
/// (données absentes, tests anciens), on retombe sur le calcul direct.
static STATE_LIGHT_TABLES: std::sync::OnceLock<Vec<(u8, u8)>> = std::sync::OnceLock::new();

#[inline]
pub(crate) fn state_light_tables() -> Option<&'static [(u8, u8)]> {
    state_light_tables_inner()
}

#[inline]
fn state_light_tables_inner() -> Option<&'static [(u8, u8)]> {
    // Chemin rapide : une fois la table construite (registre installé une
    // seule fois), un seul `OnceLock::get` suffit — sans relire `REGISTRY`
    // ni recompter les états à chaque appel (AO/lumière du mesher).
    if let Some(table) = STATE_LIGHT_TABLES.get() {
        return Some(table.as_slice());
    }
    let count = crate::world::block::state_count();
    if count == 0 {
        return None;
    }
    let table = STATE_LIGHT_TABLES.get_or_init(|| {
        (0..count)
            .map(|state| {
                let s = state as u16;
                let block = block_of_state(s);
                let filter_base = block_light_filter(block);
                let filter = state_light_filter_for(block, s, filter_base);
                let base = block_light_emission(block);
                let emission = state_light_emission_for(block, s, base);
                (filter, emission)
            })
            .collect()
    });
    if table.len() == count {
        Some(table)
    } else {
        None
    }
}

/// Filtre de lumière d'un état depuis une table déjà résolue par l'appelant
/// (chemin chaud du BFS : un seul `OnceLock::get` par boucle au lieu d'un par
/// cellule voisine).
#[inline]
fn table_light_filter(table: Option<&[(u8, u8)]>, state: u16) -> u8 {
    match table.and_then(|t| t.get(state as usize)) {
        Some(&(filter, _)) => filter,
        None => state_light_filter(state),
    }
}

/// Émission de lumière d'un état depuis une table déjà résolue.
#[inline]
fn table_light_emission(table: Option<&[(u8, u8)]>, state: u16) -> u8 {
    match table.and_then(|t| t.get(state as usize)) {
        Some(&(_, emission)) => emission,
        None => state_light_emission(state),
    }
}

/// Filtre de lumière d'un **état** (Vanilla `BlockState.getLightBlock`) :
/// table par bloc (`blocks.json`), corrigée des états dont la forme d'occlusion
/// est un cube plein (`BlockBehaviour.getLightBlock` : `isSolidRender → 15`).
/// Concerne en 1.20.1 les **dalles doubles** (`*_slab[type=double]`, cube
/// plein) et la **neige pleine** (`snow[layers=8]`), qui laissent sinon passer
/// la lumière comme une dalle/une fine couche.
#[inline]
pub fn state_light_filter(state: u16) -> u8 {
    if let Some(t) = state_light_tables() {
        if let Some(&(filter, _)) = t.get(state as usize) {
            return filter;
        }
    }
    let block = block_of_state(state);
    let base = block_light_filter(block);
    state_light_filter_for(block, state, base)
}

/// Filtre par état : `Blocks.java`/`BlockBehaviour.getLightBlock` avec les
/// états pleins des blocs à forme variable (dalles doubles, neige 8 couches).
#[inline]
fn state_light_filter_for(block: u16, state: u16, base: u8) -> u8 {
    if base == LIGHT_MAX {
        return base;
    }
    let name = crate::minecraft_data::block_name(block);
    match name {
        "snow" => {
            let layers = property(state, "layers")
                .and_then(|v| v.parse::<u8>().ok())
                .unwrap_or(1);
            if layers >= 8 {
                LIGHT_MAX
            } else {
                base
            }
        }
        _ if name.ends_with("_slab") => {
            if property(state, "type") == Some("double") {
                LIGHT_MAX
            } else {
                base
            }
        }
        _ => base,
    }
}

/// Émission de lumière d'un **état** (Vanilla `BlockState.getLightEmission`) :
/// table par bloc (`blocks.json`, état par défaut) corrigée par les émissions
/// variables par état de 1.20.1 (`Blocks.java`). `Prismarine` ne donne que
/// l'émission de l'état par défaut : sans ce correctif, une bougie allumée
/// n'éclairait pas, un feu de camp éteint éclairait encore, le lichen lumineux
/// était sombre et le bloc `light` émettait toujours 15.
#[inline]
pub fn state_light_emission(state: u16) -> u8 {
    if let Some(t) = state_light_tables() {
        if let Some(&(_, emission)) = t.get(state as usize) {
            return emission;
        }
    }
    let block = block_of_state(state);
    let base = block_light_emission(block);
    state_light_emission_for(block, state, base)
}

/// Émissions dépendant de l'état, port exact des `lightLevel(...)` de
/// `Blocks.java` (1.20.1) qui ne figurent pas dans `blocks.json` :
///
/// · `litBlockEmission` : `furnace`/`smoker`/`blast_furnace` 13,
///   `redstone_lamp` 15, `redstone_ore`/`deepslate_redstone_ore` 9,
///   `redstone_torch`/`redstone_wall_torch` 7, `campfire` 15,
///   `soul_campfire` 10, `*_candle_cake` 3 ;
/// · `CandleBlock.LIGHT_EMISSION` : `lit ? 3 × candles : 0` (17 bougies) ;
/// · `LightBlock.LIGHT_EMISSION` : `level` (0..15) ;
/// · `GlowLichenBlock.emission(7)` : `hasAnyFace ? 7 : 0` ;
/// · `CaveVines.emission(14)` : `berries ? 14 : 0` ;
/// · `RespawnAnchorBlock.getScaledChargeLevel(state, 15)` :
///   `floor(charges / 4 × 15)` (0, 3, 7, 11, 15) ;
/// · `SeaPickleBlock` : `isDead (non waterlogged) ? 0 : 3 + 3 × pickles`.
///
/// Chemin chaud : appelé une seule fois par état à la construction de la table
/// dense ; le repli hors registre reste correct pour les tests.
#[inline]
fn state_light_emission_for(block: u16, state: u16, base: u8) -> u8 {
    match block {
        BLOCK_FURNACE | BLOCK_SMOKER | BLOCK_BLAST_FURNACE => {
            return if property(state, "lit") == Some("true") {
                base.max(13)
            } else {
                base
            };
        }
        BLOCK_REDSTONE_LAMP => {
            return if property(state, "lit") == Some("true") {
                base.max(15)
            } else {
                base
            };
        }
        _ => {}
    }
    let name = crate::minecraft_data::block_name(block);
    let lit_value = |value: u8| -> u8 {
        if property(state, "lit") == Some("true") {
            value
        } else {
            0
        }
    };
    match name {
        "redstone_ore" | "deepslate_redstone_ore" => lit_value(9),
        "redstone_torch" | "redstone_wall_torch" => lit_value(7),
        "campfire" => lit_value(15),
        "soul_campfire" => lit_value(10),
        "candle_cake" => lit_value(3),
        "light" => property(state, "level")
            .and_then(|v| v.parse::<u8>().ok())
            .unwrap_or(15)
            .min(LIGHT_MAX),
        "glow_lichen" => {
            let any = ["down", "up", "north", "south", "east", "west"]
                .iter()
                .any(|face| property(state, face) == Some("true"));
            if any {
                7
            } else {
                0
            }
        }
        "cave_vines" | "cave_vines_plant" => {
            if property(state, "berries") == Some("true") {
                14
            } else {
                0
            }
        }
        "respawn_anchor" => {
            let charges = property(state, "charges")
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(0)
                .min(4);
            ((charges * 15) / 4) as u8
        }
        "sea_pickle" => {
            if property(state, "waterlogged") == Some("true") {
                let pickles = property(state, "pickles")
                    .and_then(|v| v.parse::<u8>().ok())
                    .unwrap_or(1)
                    .clamp(1, 4);
                3 + 3 * pickles
            } else {
                0
            }
        }
        _ if name == "candle" || name.ends_with("_candle") => {
            if property(state, "lit") == Some("true") {
                let candles = property(state, "candles")
                    .and_then(|v| v.parse::<u8>().ok())
                    .unwrap_or(1)
                    .clamp(1, 4);
                3 * candles
            } else {
                0
            }
        }
        _ if name.ends_with("_candle_cake") => lit_value(3),
        _ => base,
    }
}

/// Table dense par état de `BlockState.emissiveRendering` (0/1), construite
/// une fois comme [`STATE_LIGHT_TABLES`].
static STATE_EMISSIVE_TABLE: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();

/// `BlockState.emissiveRendering(BlockGetter, BlockPos)` (1.20.1) : rend le
/// `0xF000F0` Vanilla (`LevelRenderer.getLightColor`) indépendamment de la
/// lumière stockée. Seuls `magma_block` (`Blocks.java:716`,
/// `emissiveRendering(Blocks::always)`) et les capteurs sculk en phase
/// `active` (`Blocks.java:1046`) l'activent. Les autres émetteurs (torche,
/// glowstone, lave, fourneau…) ne sont **pas** `emissiveRendering` : leur
/// éclairage garde la composante ciel réelle (nuit/grotte) et leur lumière de
/// bloc est seulement clampée à leur émission (`LevelRenderer.getLightColor`).
#[inline]
pub fn state_emissive_rendering(state: u16) -> bool {
    if let Some(table) = STATE_EMISSIVE_TABLE.get() {
        if let Some(&v) = table.get(state as usize) {
            return v != 0;
        }
    }
    let count = crate::world::block::state_count();
    if count > 0 {
        let table = STATE_EMISSIVE_TABLE.get_or_init(|| {
            (0..count)
                .map(|s| u8::from(compute_state_emissive_rendering(s as u16)))
                .collect()
        });
        if table.len() == count {
            if let Some(&v) = table.get(state as usize) {
                return v != 0;
            }
        }
    }
    compute_state_emissive_rendering(state)
}

fn compute_state_emissive_rendering(state: u16) -> bool {
    if state == 0 {
        return false;
    }
    let block = block_of_state(state);
    match crate::minecraft_data::block_name(block) {
        "magma_block" => true,
        "sculk_sensor" | "calibrated_sculk_sensor" => {
            property(state, "sculk_sensor_phase") == Some("active")
        }
        _ => false,
    }
}

/// `LevelRenderer.getLightColor(level, state, pos)` pour une cellule :
/// - `emissiveRendering` → `FULL_BRIGHT` (`0xF000F0`) ;
/// - sinon lumière stockée, avec la composante bloc portée au moins à
///   `state.getLightEmission()` (Vanilla `if (j < k) j = k`), sans toucher au
///   skylight : une torche dans une grotte garde sky=0 (lumière chaude) et ne
///   devient jamais « plein jour ».
#[inline]
pub fn light_color_for(state: u16, light: u8) -> u8 {
    if state == 0 {
        return light;
    }
    if state_emissive_rendering(state) {
        return FULL_BRIGHT;
    }
    let emission = state_light_emission(state);
    if emission > block_light_of(light) {
        with_block_light(light, emission)
    } else {
        light
    }
}

/// Deux états ont-ils des **propriétés de lumière** différentes ? (Vanilla
/// `LightEngine.hasDifferentLightProperties` : `getLightBlock` ou
/// `getLightEmission` changent.)
///
/// Chemin chaud de chaque `set_state` : une seule lecture de la table dense
/// `(filtre, émission)` pour les deux états (au lieu de quatre appels
/// `state_light_filter`/`state_light_emission`, chacun relisant le `OnceLock`).
#[inline]
pub fn light_props_differ(old_state: u16, new_state: u16) -> bool {
    if old_state == new_state {
        return false;
    }
    if let Some(table) = state_light_tables() {
        if let (Some(&old), Some(&new)) = (
            table.get(old_state as usize),
            table.get(new_state as usize),
        ) {
            return old != new;
        }
    }
    state_light_filter(old_state) != state_light_filter(new_state)
        || state_light_emission(old_state) != state_light_emission(new_state)
}

// ─────────────────────────── Moteur de propagation ──────────────────────────

/// Les deux couches Vanilla (`SkyLightEngine` / `BlockLightEngine`).
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum Layer {
    Sky,
    Block,
}

/// Résultat d'une passe de recalcul parallèle.
#[derive(Default)]
struct LightPass {
    /// Chunks dont la lumière a changé (à re-mailler).
    touched: ChunkSet,
    /// Chunks ayant reçu une écriture de bordure pendant la passe (candidats
    /// à la seconde passe).
    received: ChunkSet,
}

thread_local! {
    /// Cache `light.bin` chargé par la session, consommé par le prochain
    /// `flush_light` (même thread que le chargement du monde). Volontairement
    /// local au thread : deux chargements concurrents (tests) ne se marchent
    /// pas dessus.
    static PENDING_LIGHT_CACHE: RefCell<Option<crate::saves::LightCache>> =
        const { RefCell::new(None) };
}

/// Installe un cache de lumière pour le prochain flush du thread courant.
pub fn install_light_cache(cache: crate::saves::LightCache) {
    PENDING_LIGHT_CACHE.with(|slot| {
        *slot.borrow_mut() = Some(cache);
    });
}

/// Jette un éventuel cache non consommé (ex. flush sans chunk en attente).
pub fn clear_light_cache() {
    PENDING_LIGHT_CACHE.with(|slot| {
        *slot.borrow_mut() = None;
    });
}

fn take_light_cache() -> Option<crate::saves::LightCache> {
    PENDING_LIGHT_CACHE.with(|slot| slot.borrow_mut().take())
}

/// Les 6 directions de propagation (Vanilla `PROPAGATION_DIRECTIONS`).
const DIRS: [(i32, i32, i32); 6] = [
    (0, -1, 0),
    (0, 1, 0),
    (0, 0, -1),
    (0, 0, 1),
    (-1, 0, 0),
    (1, 0, 0),
];

/// Clé de chunk d'une position monde (division euclidienne).
///
/// `CHUNK_SIZE_X`/`Z` valent 16 : la division euclidienne par une puissance de
/// deux est un décalage arithmétique (mêmes résultats pour les coordonnées
/// négatives, `div_euclid(16) == x >> 4`).
#[inline]
fn chunk_key_of(x: i32, z: i32) -> ChunkKey {
    (x >> 4, z >> 4)
}

/// Coordonnées locales (0..16) d'une position monde (`rem_euclid(16) == x & 15`).
#[inline]
fn local_coords(x: i32, z: i32) -> (usize, usize) {
    ((x & 15) as usize, (z & 15) as usize)
}

/// État **autonome** d'un recalcul complet de chunk, sans aucune référence au
/// `World` : la préparation copie la palette (filtre/émission par voxel) et
/// les 4 bordures voisines, puis le calcul BFS tourne entièrement dans ce
/// buffer. Les écritures vers les chunks voisins sont **enregistrées** dans
/// `writes` et appliquées plus tard, sur le thread principal : c'est ce qui
/// permet de paralléliser sans verrou ni ordre non déterministe.
struct FocusGrid {
    key: ChunkKey,
    sky_enabled: bool,
    light: Box<[u8]>,
    filter: Box<[u8]>,
    /// `(filtre, émission)` par index de palette (tampon du pool).
    palette: Vec<(u8, u8)>,
    /// Sources de blocklight du chunk : `(index linéaire, émission)` — seules
    /// les cellules émettrices sont conservées (~quelques dizaines) au lieu
    /// d'un tableau d'émission par voxel (98 Kio et un scan complet évités).
    emitted: Vec<(u32, u8)>,
    nb: NeighborBorders,
    /// `(chunk voisin, index local dans ce chunk, couche, niveau)`.
    writes: Vec<(ChunkKey, usize, Layer, u8)>,
    /// Graines skylight du recalcul (tampon du pool : aucune allocation par
    /// chunk après le premier flush).
    sky_seeds: Vec<(i32, i32, i32, u8)>,
    /// Graines blocklight du recalcul (tampon du pool).
    block_seeds: Vec<(i32, i32, i32, u8)>,
    /// Graines « pull » skylight des bordures voisines (tampon du pool).
    pull_sky: Vec<(i32, i32, i32, u8)>,
    /// Graines « pull » blocklight des bordures voisines (tampon du pool).
    pull_block: Vec<(i32, i32, i32, u8)>,
    /// File BFS de `increase` (tampon du pool) : cellules empaquetées
    /// `(y << 14) | ((lz + 1) << 9) | ((lx + 1) << 4) | niveau` (coordonnées
    /// locales relatives au focus, `-1..=16` pour les graines de bordure).
    queue: Vec<u32>,
}

/// Tampons réutilisables d'une préparation `FocusGrid` à l'autre (pool
/// thread-local borné) : évite d'allouer 2 × 98 Kio + les listes par chunk à
/// chaque flush de lumière (streaming : 4 chunks par lot, 8 par frame).
struct FocusBuffers {
    light: Box<[u8]>,
    filter: Box<[u8]>,
    /// `(filtre, émission)` par index de palette du chunk préparé.
    palette: Vec<(u8, u8)>,
    emitted: Vec<(u32, u8)>,
    writes: Vec<(ChunkKey, usize, Layer, u8)>,
    /// Bordures des 4 voisins : `NeighborBorders` conserve ses tableaux
    /// `Box<[_]>` d'un focus au suivant (même fenêtre complète 0..384 → aucune
    /// allocation après le premier chunk du pool).
    nb: NeighborBorders,
    /// Tampons des graines et de la file BFS, conservés d'un chunk au suivant.
    sky_seeds: Vec<(i32, i32, i32, u8)>,
    block_seeds: Vec<(i32, i32, i32, u8)>,
    pull_sky: Vec<(i32, i32, i32, u8)>,
    pull_block: Vec<(i32, i32, i32, u8)>,
    queue: Vec<u32>,
}

/// Plafond du pool thread-local (`16 × ~196 Kio` ≈ 3,1 Mio).
const FOCUS_BUFFER_POOL_CAP: usize = 16;

thread_local! {
    static FOCUS_BUFFER_POOL: std::cell::RefCell<Vec<FocusBuffers>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

fn take_focus_buffers(count: usize) -> FocusBuffers {
    let reused = FOCUS_BUFFER_POOL.with(|pool| pool.borrow_mut().pop());
    match reused {
        Some(mut buffers) => {
            if buffers.light.len() != count {
                buffers.light = vec![0u8; count].into_boxed_slice();
            } else {
                buffers.light.fill(0);
            }
            if buffers.filter.len() != count {
                buffers.filter = vec![0u8; count].into_boxed_slice();
            }
            buffers.palette.clear();
            buffers.emitted.clear();
            buffers.writes.clear();
            buffers.sky_seeds.clear();
            buffers.block_seeds.clear();
            buffers.pull_sky.clear();
            buffers.pull_block.clear();
            buffers.queue.clear();
            buffers
        }
        None => FocusBuffers {
            light: vec![0u8; count].into_boxed_slice(),
            filter: vec![0u8; count].into_boxed_slice(),
            palette: Vec::new(),
            emitted: Vec::new(),
            writes: Vec::new(),
            nb: NeighborBorders::full_window(0, CHUNK_SIZE_Y),
            sky_seeds: Vec::new(),
            block_seeds: Vec::new(),
            pull_sky: Vec::new(),
            pull_block: Vec::new(),
            queue: Vec::new(),
        },
    }
}

fn recycle_focus_buffers(mut buffers: FocusBuffers) {
    buffers.palette.clear();
    buffers.emitted.clear();
    buffers.writes.clear();
    buffers.sky_seeds.clear();
    buffers.block_seeds.clear();
    buffers.pull_sky.clear();
    buffers.pull_block.clear();
    buffers.queue.clear();
    FOCUS_BUFFER_POOL.with(|pool| {
        let mut pool = pool.borrow_mut();
        if pool.len() < FOCUS_BUFFER_POOL_CAP {
            pool.push(buffers);
        }
    });
}

/// Issue de la propagation d'un niveau vers une cellule voisine (`increase`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SpreadStep {
    /// Cellule hors monde, chunk absent, filtre/plafond ou niveau déjà ≥.
    Blocked,
    /// Niveau écrit, mais ≤ 1 : pas de nouvelle propagation.
    Done,
    /// Niveau > 1 écrit : la cellule voisine doit propager à son tour.
    Propagate,
}

/// Tampons réutilisables d'une édition incrémentale de lumière à l'autre
/// (pool thread-local d'un seul exemplaire) : évite d'allouer la table des
/// chunks touchés, les files BFS et les listes de graines à chaque pose/casse
/// de bloc ou tick aléatoire.
#[derive(Default)]
struct LightScratch {
    /// Chunks touchés : à re-mailler (vidé au recyclage).
    touched: ChunkSet,
    /// File BFS principale (`increase`/`decrease`).
    queue: VecDeque<(i32, i32, i32, u8)>,
    /// File locale du lot par chunk : `(index linéaire dans le chunk, niveau)`.
    local: VecDeque<(u32, u8)>,
    /// Cellules de bordure différées hors verrou.
    boundary: Vec<(i32, i32, i32, u8)>,
    /// Graines d'augmentation collectées par `decrease`.
    increases: Vec<(i32, i32, i32, u8)>,
    /// Graines de retrait de `update_sky_column`.
    decreases: Vec<(i32, i32, i32, u8)>,
    /// Graines d'augmentation de `update_sky_column`.
    sky_seeds: Vec<(i32, i32, i32, u8)>,
    /// Graines « pull » de `update_light_on_edit`.
    pull_seeds: Vec<(i32, i32, i32, u8)>,
    /// Chunks touchés transmis au monde après libération de la grille.
    touched_out: Vec<ChunkKey>,
}

thread_local! {
    static LIGHT_SCRATCH: RefCell<LightScratch> = RefCell::new(LightScratch::default());
}

/// Accès « grille » **incrémental** à la lumière du monde : lit/écrit une
/// cellule en verrouillant **un chunk à la fois** (même invariant anti-
/// interblocage que `World::neighbor_borders` : jamais deux verrous de chunk
/// simultanés).
struct LightGrid<'w> {
    world: &'w World,
    /// Tampons réutilisés (issus du pool thread-local, rendus à la fin).
    scratch: LightScratch,
    /// Cache des verrous de chunks pour la durée d'une édition : le BFS lit et
    /// écrit des milliers de cellules dans la même poignée de chunks voisins ;
    /// mémoriser `&Mutex<Chunk>` (la table `World::chunks` est immuable pendant
    /// `update_light_on_edit`) évite un hachage SipHash par accès. Entrées
    /// négatives mémorisées aussi (`None` = chunk absent, ne peut pas changer
    /// pendant l'édition). Cache **en tableau fixe** : une édition touche au
    /// plus les 3×3 chunks voisins du rayon de lumière (15), et au-delà le
    /// repli consulte directement `World::chunks` sans allouer.
    chunk_cache: [Option<(ChunkKey, Option<&'w std::sync::Mutex<crate::world::chunk::Chunk>>)>;
        LIGHT_CHUNK_CACHE_CAP],
    chunk_cache_len: usize,
}

/// Taille du cache local de verrous de chunks (`3×3` voisins + marge).
const LIGHT_CHUNK_CACHE_CAP: usize = 16;

impl<'w> LightGrid<'w> {
    fn new(world: &'w World, scratch: LightScratch) -> Self {
        Self {
            world,
            scratch,
            chunk_cache: [None; LIGHT_CHUNK_CACHE_CAP],
            chunk_cache_len: 0,
        }
    }

    /// Rend les tampons au pool ; remplit `touched_out` des chunks touchés.
    fn into_scratch(mut self) -> LightScratch {
        self.scratch.touched_out.clear();
        self.scratch.touched_out.extend(self.scratch.touched.drain());
        self.scratch
    }

    /// Verrou du chunk `key`, mémorisé dans le cache local de l'édition.
    #[inline]
    fn chunk_lock(
        &mut self,
        key: ChunkKey,
    ) -> Option<&'w std::sync::Mutex<crate::world::chunk::Chunk>> {
        for i in 0..self.chunk_cache_len {
            if let Some((k, slot)) = self.chunk_cache[i] {
                if k == key {
                    return slot;
                }
            }
        }
        let slot = self.world.chunks.get(&key).map(|arc| arc.as_ref());
        if self.chunk_cache_len < LIGHT_CHUNK_CACHE_CAP {
            self.chunk_cache[self.chunk_cache_len] = Some((key, slot));
            self.chunk_cache_len += 1;
        }
        slot
    }

    /// Verrou bref en **lecture** sur le chunk contenant `(x, z)`.
    fn with_chunk<R>(
        &mut self,
        key: ChunkKey,
        f: impl FnOnce(&crate::world::chunk::Chunk) -> R,
    ) -> Option<R> {
        let mutex = self.chunk_lock(key)?;
        let chunk = mutex.lock().ok()?;
        Some(f(&chunk))
    }

    /// Verrou bref en **écriture** sur le chunk contenant `(x, z)`.
    fn with_chunk_mut<R>(
        &mut self,
        key: ChunkKey,
        f: impl FnOnce(&mut crate::world::chunk::Chunk) -> R,
    ) -> Option<R> {
        let mutex = self.chunk_lock(key)?;
        let mut chunk = mutex.lock().ok()?;
        Some(f(&mut chunk))
    }

    /// Filtre de lumière d'une cellule (`None` = pas de propagation possible :
    /// hors monde, chunk non chargé).
    fn filter_at(&mut self, x: i32, y: i32, z: i32) -> Option<u8> {
        if y < 0 || y >= CHUNK_SIZE_Y as i32 {
            return None;
        }
        let (lx, lz) = local_coords(x, z);
        self.with_chunk(chunk_key_of(x, z), |c| {
            state_light_filter(c.get_state(lx, y as usize, lz))
        })
    }

    /// Émission de lumière d'une cellule (pour re-allumer une source retirée
    /// par un `decrease`).
    fn emission_at(&mut self, x: i32, y: i32, z: i32) -> u8 {
        if y < 0 || y >= CHUNK_SIZE_Y as i32 {
            return 0;
        }
        let (lx, lz) = local_coords(x, z);
        self.with_chunk(chunk_key_of(x, z), |c| {
            state_light_emission(c.get_state(lx, y as usize, lz))
        })
        .unwrap_or(0)
    }

    /// Niveau d'une couche dans une cellule (0 hors données).
    fn get(&mut self, x: i32, y: i32, z: i32, layer: Layer) -> u8 {
        if y < 0 || y >= CHUNK_SIZE_Y as i32 {
            return 0;
        }
        let (lx, lz) = local_coords(x, z);
        self.with_chunk(chunk_key_of(x, z), |c| {
            let l = c.get_light(lx, y as usize, lz);
            match layer {
                Layer::Sky => sky_light_of(l),
                Layer::Block => block_light_of(l),
            }
        })
        .unwrap_or(0)
    }

    /// Écrit une couche d'une cellule sous verrou bref ; les chunks touchés
    /// sont tracés pour le re-maillage.
    ///
    /// Renvoie `false` si l'écriture n'a pas eu lieu (chunk non chargé) : la
    /// propagation BFS **ne doit pas** ré-empiler ces cellules, sinon elle
    /// tourne à l'infini dans le vide (get = 0, set = no-op → re-push sans fin).
    fn set(&mut self, x: i32, y: i32, z: i32, layer: Layer, value: u8) -> bool {
        if y < 0 || y >= CHUNK_SIZE_Y as i32 {
            return false;
        }
        let key = chunk_key_of(x, z);
        let (lx, lz) = local_coords(x, z);
        let mut wrote = false;
        self.with_chunk_mut(key, |c| {
            let cur = c.get_light(lx, y as usize, lz);
            let new = match layer {
                Layer::Sky => with_sky_light(cur, value),
                Layer::Block => with_block_light(cur, value),
            };
            if new != cur && c.set_light(lx, y as usize, lz, new) {
                wrote = true;
            }
        });
        if wrote {
            self.scratch.touched.insert(key);
        }
        wrote
    }

    /// Diffuse un niveau vers une cellule voisine en **un seul verrou** de
    /// chunk : filtre (`block_light_filter`), niveau courant et écriture sont
    /// lus/écrits sous le même verrou (l'ancien chemin verrouillait trois fois
    /// la même cellule : `filter_at` + `get` + `set`).
    ///
    /// Même règle Vanilla que `LightGrid::increase` : `nouveau = niveau -
    /// max(1, filtre)` ; refus si cellule hors monde / chunk non chargé, si
    /// `new == 0`, ou si `new <=` niveau courant. Retourne `(issue, niveau
    /// écrit)` pour propager sans relire la cellule.
    fn spread_cell(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        layer: Layer,
        level: u8,
    ) -> (SpreadStep, u8) {
        if y < 0 || y >= CHUNK_SIZE_Y as i32 {
            return (SpreadStep::Blocked, 0);
        }
        let key = chunk_key_of(x, z);
        let Some(mutex) = self.chunk_lock(key) else {
            return (SpreadStep::Blocked, 0);
        };
        let (lx, lz) = local_coords(x, z);
        let table = state_light_tables();
        let new = {
            let Ok(mut chunk) = mutex.lock() else {
                return (SpreadStep::Blocked, 0);
            };
            let (state, cur) = chunk.state_and_light_in_bounds(lx, y as usize, lz);
            let filter = table_light_filter(table, state);
            let new = level.saturating_sub(filter.max(1));
            if new == 0 {
                return (SpreadStep::Blocked, 0);
            }
            let cur_n = match layer {
                Layer::Sky => sky_light_of(cur),
                Layer::Block => block_light_of(cur),
            };
            if new <= cur_n {
                return (SpreadStep::Blocked, 0);
            }
            let next = match layer {
                Layer::Sky => with_sky_light(cur, new),
                Layer::Block => with_block_light(cur, new),
            };
            if next == cur {
                return (SpreadStep::Blocked, 0);
            }
            chunk.set_light_in_bounds(lx, y as usize, lz, next);
            new
        };
        self.scratch.touched.insert(key);
        if new > 1 {
            (SpreadStep::Propagate, new)
        } else {
            (SpreadStep::Done, new)
        }
    }

    /// Diffusion d'augmentation (Vanilla `LightEngine.propagateIncrease`) :
    /// `nouveau = niveau - max(1, filtre)` dans les 6 directions.
    ///
    /// **Lot par chunk** : une torche (niveau 14) touche des milliers de
    /// cellules, dont l'écrasante majorité dans le même chunk que la source.
    /// L'ancien chemin verrouillait le mutex du chunk à chaque voisin
    /// (`spread_cell`). Ici, les voisins du chunk courant sont diffusés sous
    /// **un seul verrou** (lecture du filtre, lumière et écriture en accès
    /// direct) ; seuls les voisins de bordure passent encore par
    /// [`LightGrid::spread_cell`], après libération du verrou courant (jamais
    /// deux verrous de chunk tenus simultanément). Le résultat final est le
    /// même point fixe maximal que le BFS Vanilla.
    fn increase(&mut self, layer: Layer, seeds: &[(i32, i32, i32, u8)]) {
        let mut queue = std::mem::take(&mut self.scratch.queue);
        queue.clear();
        queue.extend(seeds.iter().copied());
        let mut local = std::mem::take(&mut self.scratch.local);
        let mut boundary = std::mem::take(&mut self.scratch.boundary);
        let table = state_light_tables();
        while let Some((sx, sy, sz, slevel)) = queue.pop_front() {
            if slevel <= 1 {
                continue;
            }
            let key = chunk_key_of(sx, sz);
            let Some(mutex) = self.chunk_lock(key) else {
                continue;
            };
            local.clear();
            boundary.clear();
            let mut wrote_chunk = false;
            {
                let Ok(mut chunk) = mutex.lock() else {
                    continue;
                };
                let (lx0, lz0) = local_coords(sx, sz);
                local.push_back((crate::world::chunk::Chunk::index(lx0, sy as usize, lz0) as u32, slevel));
                while let Some((idx, level)) = local.pop_front() {
                    if level <= 1 {
                        continue;
                    }
                    // La file locale porte l'index linéaire dans le chunk :
                    // les 6 voisins intérieurs se déduisent par un décalage
                    // d'index (±1, ±16, ±256) sans relire ni recalculer les
                    // coordonnées ni refaire de bornage de tableau.
                    let i = idx as i32;
                    let lx0 = i & 15;
                    let lz0 = (i >> 4) & 15;
                    let y = i >> 8;
                    for (dx, dy, dz) in DIRS {
                        let ny = y + dy;
                        if ny < 0 || ny >= CHUNK_SIZE_Y as i32 {
                            continue;
                        }
                        let nlx = lx0 + dx;
                        let nlz = lz0 + dz;
                        if nlx < 0
                            || nlx >= CHUNK_SIZE_X as i32
                            || nlz < 0
                            || nlz >= CHUNK_SIZE_Z as i32
                        {
                            let wx = key.0 * CHUNK_SIZE_X as i32 + lx0;
                            let wz = key.1 * CHUNK_SIZE_Z as i32 + lz0;
                            boundary.push((wx + dx, ny, wz + dz, level));
                            continue;
                        }
                        let ni = (ny * 256 + nlz * 16 + nlx) as usize;
                        let (state, cur) = chunk.state_and_light_at_index(ni);
                        let filter = table_light_filter(table, state);
                        let new = level.saturating_sub(filter.max(1));
                        if new == 0 {
                            continue;
                        }
                        let cur_n = match layer {
                            Layer::Sky => sky_light_of(cur),
                            Layer::Block => block_light_of(cur),
                        };
                        if new <= cur_n {
                            continue;
                        }
                        let next = match layer {
                            Layer::Sky => with_sky_light(cur, new),
                            Layer::Block => with_block_light(cur, new),
                        };
                        chunk.set_light_at_index_in_bounds(ni, next);
                        wrote_chunk = true;
                        if new > 1 {
                            local.push_back((ni as u32, new));
                        }
                    }
                }
            }
            if wrote_chunk {
                self.scratch.touched.insert(key);
            }
            for (nx, ny, nz, level) in boundary.drain(..) {
                if let (SpreadStep::Propagate, new) =
                    self.spread_cell(nx, ny, nz, layer, level)
                {
                    queue.push_back((nx, ny, nz, new));
                }
            }
        }
        self.scratch.queue = queue;
        self.scratch.local = local;
        self.scratch.boundary = boundary;
    }

    /// Après retrait, une cellule **source** se rallume à sa propre émission
    /// (Vanilla `BlockLightEngine.propagateDecrease` : `if (l > 0)
    /// enqueueIncrease(increaseLightFromEmission(l, ...))`).
    fn restore_emission(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        layer: Layer,
        increases: &mut Vec<(i32, i32, i32, u8)>,
    ) {
        if layer != Layer::Block {
            return;
        }
        let e = self.emission_at(x, y, z);
        if e > 0 {
            self.set(x, y, z, layer, e);
            increases.push((x, y, z, e));
        }
    }

    /// Traite un voisin lors d'un `decrease` en **un seul verrou** : lit le
    /// niveau, l'éteint s'il est inférieur au niveau qui se retire (puis
    /// restaure une éventuelle émission de bloc), sinon l'ajoute aux graines
    /// d'augmentation. Retourne le niveau retiré (à remettre en file) ou
    /// `None`.
    fn decrease_neighbor(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        layer: Layer,
        level: u8,
        increases: &mut Vec<(i32, i32, i32, u8)>,
    ) -> Option<u8> {
        if y < 0 || y >= CHUNK_SIZE_Y as i32 {
            return None;
        }
        let key = chunk_key_of(x, z);
        let Some(mutex) = self.chunk_lock(key) else {
            return None;
        };
        let (lx, lz) = local_coords(x, z);
        let mut cleared = None;
        let mut kept = 0u8;
        let mut emitted = 0u8;
        let table = state_light_tables();
        {
            let Ok(mut chunk) = mutex.lock() else {
                return None;
            };
            let (state, cur) = chunk.state_and_light_in_bounds(lx, y as usize, lz);
            let nl = match layer {
                Layer::Sky => sky_light_of(cur),
                Layer::Block => block_light_of(cur),
            };
            if nl == 0 {
                return None;
            }
            if nl < level {
                let next = match layer {
                    Layer::Sky => with_sky_light(cur, 0),
                    Layer::Block => with_block_light(cur, 0),
                };
                chunk.set_light_in_bounds(lx, y as usize, lz, next);
                if layer == Layer::Block {
                    // `restore_emission` : une source de bloc se rallume à sa
                    // propre émission sous le même verrou.
                    emitted = table_light_emission(table, state);
                    if emitted > 0 {
                        let restored = with_block_light(next, emitted);
                        chunk.set_light_in_bounds(lx, y as usize, lz, restored);
                    }
                }
                cleared = Some(nl);
            } else {
                kept = nl;
            }
        }
        if let Some(nl) = cleared {
            self.scratch.touched.insert(key);
            if emitted > 0 {
                increases.push((x, y, z, emitted));
            }
            Some(nl)
        } else {
            // Voisin resté plus clair : graine d'augmentation (même branche
            // `else` que `decrease` sur les deux couches).
            if kept > 0 {
                increases.push((x, y, z, kept));
            }
            None
        }
    }

    /// Retrait de lumière (Vanilla `LightEngine.propagateDecrease`) : retire la
    /// descendance des cellules en tête (niveau stocké avant retrait) et
    /// re-diffuse depuis les voisins restés plus forts.
    ///
    /// Même **lot par chunk** que [`LightGrid::increase`] : les voisins du
    /// chunk courant sont éteints sous un seul verrou (émission de bloc
    /// restaurée dans le même verrou), les cellules de bordure passant par
    /// [`LightGrid::decrease_neighbor`] après libération du verrou.
    fn decrease(&mut self, layer: Layer, seeds: &[(i32, i32, i32, u8)]) {
        let mut queue = std::mem::take(&mut self.scratch.queue);
        queue.clear();
        let mut increases = std::mem::take(&mut self.scratch.increases);
        increases.clear();
        for &(x, y, z, level) in seeds {
            if level == 0 {
                continue;
            }
            if !self.set(x, y, z, layer, 0) {
                continue;
            }
            queue.push_back((x, y, z, level));
            self.restore_emission(x, y, z, layer, &mut increases);
        }
        let mut local = std::mem::take(&mut self.scratch.local);
        let mut boundary = std::mem::take(&mut self.scratch.boundary);
        let table = state_light_tables();
        while let Some((sx, sy, sz, slevel)) = queue.pop_front() {
            if slevel == 0 {
                continue;
            }
            let key = chunk_key_of(sx, sz);
            let Some(mutex) = self.chunk_lock(key) else {
                continue;
            };
            local.clear();
            boundary.clear();
            let mut wrote_chunk = false;
            {
                let Ok(mut chunk) = mutex.lock() else {
                    continue;
                };
                let (lx0, lz0) = local_coords(sx, sz);
                local.push_back((crate::world::chunk::Chunk::index(lx0, sy as usize, lz0) as u32, slevel));
                while let Some((idx, level)) = local.pop_front() {
                    let i = idx as i32;
                    let lx0 = i & 15;
                    let lz0 = (i >> 4) & 15;
                    let y = i >> 8;
                    for (dx, dy, dz) in DIRS {
                        let ny = y + dy;
                        if ny < 0 || ny >= CHUNK_SIZE_Y as i32 {
                            continue;
                        }
                        let nlx = lx0 + dx;
                        let nlz = lz0 + dz;
                        if nlx < 0
                            || nlx >= CHUNK_SIZE_X as i32
                            || nlz < 0
                            || nlz >= CHUNK_SIZE_Z as i32
                        {
                            let wx = key.0 * CHUNK_SIZE_X as i32 + lx0;
                            let wz = key.1 * CHUNK_SIZE_Z as i32 + lz0;
                            boundary.push((wx + dx, ny, wz + dz, level));
                            continue;
                        }
                        let ni = (ny * 256 + nlz * 16 + nlx) as usize;
                        let (state, cur) = chunk.state_and_light_at_index(ni);
                        let nl = match layer {
                            Layer::Sky => sky_light_of(cur),
                            Layer::Block => block_light_of(cur),
                        };
                        if nl == 0 {
                            continue;
                        }
                        if nl < level {
                            let next = match layer {
                                Layer::Sky => with_sky_light(cur, 0),
                                Layer::Block => with_block_light(cur, 0),
                            };
                            chunk.set_light_at_index_in_bounds(ni, next);
                            let mut emitted = 0u8;
                            if layer == Layer::Block {
                                // `restore_emission` sous le même verrou.
                                emitted = table_light_emission(table, state);
                                if emitted > 0 {
                                    let restored = with_block_light(next, emitted);
                                    chunk.set_light_at_index_in_bounds(ni, restored);
                                }
                            }
                            wrote_chunk = true;
                            if emitted > 0 {
                                let wx = key.0 * CHUNK_SIZE_X as i32 + lx0 + dx;
                                let wz = key.1 * CHUNK_SIZE_Z as i32 + lz0 + dz;
                                increases.push((wx, ny, wz, emitted));
                            }
                            local.push_back((ni as u32, nl));
                        } else if nl > 0 {
                            // Voisin resté plus clair : graine d'augmentation.
                            let wx = key.0 * CHUNK_SIZE_X as i32 + lx0 + dx;
                            let wz = key.1 * CHUNK_SIZE_Z as i32 + lz0 + dz;
                            increases.push((wx, ny, wz, nl));
                        }
                    }
                }
            }
            if wrote_chunk {
                self.scratch.touched.insert(key);
            }
            for (nx, ny, nz, level) in boundary.drain(..) {
                if let Some(nl) =
                    self.decrease_neighbor(nx, ny, nz, layer, level, &mut increases)
                {
                    queue.push_back((nx, ny, nz, nl));
                }
            }
        }
        self.scratch.queue = queue;
        self.scratch.local = local;
        self.scratch.boundary = boundary;
        self.increase(layer, &increases);
        increases.clear();
        self.scratch.increases = increases;
    }

    /// Rescan d'une **colonne de ciel** après un changement d'opacité à
    /// `(x, edited_y, z)` (Vanilla `SkyLightEngine.checkNode` →
    /// `updateSourcesInColumn`) : 15 du haut jusqu'au premier bloc occultant,
    /// retrait des 15 devenus occultés (+ re-diffusion), puis diffusion des
    /// nouveaux 15.
    fn update_sky_column(&mut self, x: i32, edited_y: i32, z: i32) {
        // La colonne entière appartient au même chunk (x/z fixes) : un seul
        // verrou remplace les ~3 verrous par voxel de `filter_at`/`get`/`set`
        // (≈ 700 à 1 100 verrous par édition en plein ciel sur 384 blocs).
        let key = chunk_key_of(x, z);
        let Some(mutex) = self.chunk_lock(key) else {
            return;
        };
        let (lx, lz) = local_coords(x, z);
        let mut run_bottom = 0i32;
        let mut decreases = std::mem::take(&mut self.scratch.decreases);
        decreases.clear();
        let mut increases = std::mem::take(&mut self.scratch.sky_seeds);
        increases.clear();
        let mut wrote = false;
        let table = state_light_tables();
        {
            let Ok(mut chunk) = mutex.lock() else {
                return;
            };
            // Pas de bloc occultant dans la colonne → ciel jusqu'en bas (0).
            for y in (0..CHUNK_SIZE_Y as i32).rev() {
                let state = chunk.state_in_bounds(lx, y as usize, lz);
                let filter = table_light_filter(table, state);
                if filter != 0 {
                    run_bottom = y + 1;
                    break;
                }
            }
            for y in run_bottom..CHUNK_SIZE_Y as i32 {
                let cur = chunk.light_in_bounds(lx, y as usize, lz);
                if sky_light_of(cur) != LIGHT_MAX {
                    let next = with_sky_light(cur, LIGHT_MAX);
                    chunk.set_light_in_bounds(lx, y as usize, lz, next);
                    wrote = true;
                    increases.push((x, y, z, LIGHT_MAX));
                }
            }
            for y in 0..run_bottom {
                let l = sky_light_of(chunk.light_in_bounds(lx, y as usize, lz));
                // Les 15 de l'ancienne colonne sont retirés ; la cellule éditée
                // l'est aussi si elle porte une lumière dérivée (Vanilla
                // `checkNode` : `setStoredLevel(0)` + `enqueueDecrease`).
                if l == LIGHT_MAX || (y == edited_y && l > 0) {
                    decreases.push((x, y, z, l));
                }
            }
        }
        if wrote {
            self.scratch.touched.insert(key);
        }
        self.decrease(Layer::Sky, &decreases);
        self.increase(Layer::Sky, &increases);
        decreases.clear();
        self.scratch.decreases = decreases;
        increases.clear();
        self.scratch.sky_seeds = increases;
    }
}

impl FocusGrid {
    /// Index linéaire d'une cellule **du chunk focus** (`None` si hors focus).
    #[inline]
    fn local_index(&self, x: i32, y: i32, z: i32) -> Option<usize> {
        if y < 0 || y >= CHUNK_SIZE_Y as i32 {
            return None;
        }
        let lx = x - self.key.0 * CHUNK_SIZE_X as i32;
        let lz = z - self.key.1 * CHUNK_SIZE_Z as i32;
        if lx < 0 || lx >= CHUNK_SIZE_X as i32 || lz < 0 || lz >= CHUNK_SIZE_Z as i32 {
            return None;
        }
        Some((y as usize * CHUNK_SIZE_X + lz as usize) * CHUNK_SIZE_X + lx as usize)
    }

    /// `(bloc, état, lumière)` d'une cellule d'une **bordure voisine** du focus
    /// (indexation de `NeighborBorders` : colonnes `[z*384+y]`, lignes
    /// `[x*384+y]`). `None` = pas de données (diagonale de coin, voisin non
    /// chargé, hors monde).
    fn border_cell(&self, x: i32, y: i32, z: i32) -> Option<(u16, Option<u16>, u8)> {
        if y < 0 || y >= CHUNK_SIZE_Y as i32 {
            return None;
        }
        let lx = x - self.key.0 * CHUNK_SIZE_X as i32;
        let lz = z - self.key.1 * CHUNK_SIZE_Z as i32;
        let yi = y as usize;
        let (blocks, states, lights, idx) =
            if lz >= 0 && lz < CHUNK_SIZE_Z as i32 && (lx == -1 || lx == CHUNK_SIZE_X as i32) {
                let idx = self.nb.cell_index(lz as usize, yi)?;
                if lx < 0 {
                    (&self.nb.neg_x, &self.nb.neg_x_state, &self.nb.neg_x_light, idx)
                } else {
                    (&self.nb.pos_x, &self.nb.pos_x_state, &self.nb.pos_x_light, idx)
                }
            } else if lx >= 0 && lx < CHUNK_SIZE_X as i32 && (lz == -1 || lz == CHUNK_SIZE_Z as i32)
            {
                let idx = self.nb.cell_index(lx as usize, yi)?;
                if lz < 0 {
                    (&self.nb.neg_z, &self.nb.neg_z_state, &self.nb.neg_z_light, idx)
                } else {
                    (&self.nb.pos_z, &self.nb.pos_z_state, &self.nb.pos_z_light, idx)
                }
            } else {
                return None;
            };
        let block = blocks.as_ref()?[idx];
        let state = states.as_ref().map(|s| s[idx]);
        let light = lights.as_ref().map_or(0, |l| l[idx]);
        Some((block, state, light))
    }

    /// Filtre de lumière d'une cellule (`None` = pas de propagation possible).
    fn filter_at(&self, x: i32, y: i32, z: i32) -> Option<u8> {
        if y < 0 || y >= CHUNK_SIZE_Y as i32 {
            return None;
        }
        if let Some(i) = self.local_index(x, y, z) {
            return Some(self.filter[i]);
        }
        if let Some((block, state, _)) = self.border_cell(x, y, z) {
            return Some(match state {
                Some(s) => state_light_filter(s),
                None => block_light_filter(block),
            });
        }
        None // diagonale de coin / voisin absent : pas d'échange
    }

    /// Niveau d'une couche dans une cellule (0 hors données).
    fn get(&mut self, x: i32, y: i32, z: i32, layer: Layer) -> u8 {
        if let Some(i) = self.local_index(x, y, z) {
            let l = self.light[i];
            return match layer {
                Layer::Sky => sky_light_of(l),
                Layer::Block => block_light_of(l),
            };
        }
        if let Some((_, _, light)) = self.border_cell(x, y, z) {
            return match layer {
                Layer::Sky => sky_light_of(light),
                Layer::Block => block_light_of(light),
            };
        }
        0
    }

    /// Écrit une couche : buffer local pour le focus, **enregistrement** pour
    /// une cellule de bordure (appliqué après le calcul, hors rayon).
    fn set(&mut self, x: i32, y: i32, z: i32, layer: Layer, value: u8) -> bool {
        if y < 0 || y >= CHUNK_SIZE_Y as i32 {
            return false;
        }
        if let Some(i) = self.local_index(x, y, z) {
            self.light[i] = match layer {
                Layer::Sky => with_sky_light(self.light[i], value),
                Layer::Block => with_block_light(self.light[i], value),
            };
            return true;
        }
        if self.border_cell(x, y, z).is_none() {
            return false; // diagonale de coin : pas de données d'échange
        }
        let (lx, lz) = local_coords(x, z);
        let idx = (y as usize * CHUNK_SIZE_X + lz) * CHUNK_SIZE_X + lx;
        self.writes.push((chunk_key_of(x, z), idx, layer, value));
        true
    }

    /// Diffusion d'augmentation (Vanilla `LightEngine.propagateIncrease`) :
    /// `nouveau = niveau - max(1, filtre)` dans les 6 directions.
    fn increase(&mut self, layer: Layer, seeds: &[(i32, i32, i32, u8)]) {
        // Empaquetage : 4 bits de niveau, 5 bits par coordonnée relative
        // (`lx + 1`/`lz + 1`, 0..=17), 9 bits de `y` (0..384). La file reste
        // contiguë (`Vec` + tête) au lieu de `VecDeque` de tuples 16 o.
        #[inline(always)]
        fn pack(lx: i32, y: i32, lz: i32, level: u8) -> u32 {
            (level & 0x0F) as u32
                | (((lx + 1) as u32) << 4)
                | (((lz + 1) as u32) << 9)
                | ((y as u32) << 14)
        }
        let mut queue = std::mem::take(&mut self.queue);
        queue.clear();
        let base_x = self.key.0 * CHUNK_SIZE_X as i32;
        let base_z = self.key.1 * CHUNK_SIZE_Z as i32;
        for &(x, y, z, level) in seeds {
            queue.push(pack(x - base_x, y, z - base_z, level));
        }
        let height = CHUNK_SIZE_Y as i32;
        let size = CHUNK_SIZE_X as i32;
        let mut head = 0usize;
        while head < queue.len() {
            let packed = queue[head];
            head += 1;
            let level = (packed & 0x0F) as u8;
            if level <= 1 {
                continue;
            }
            let lx0 = ((packed >> 4) & 0x1F) as i32 - 1;
            let lz0 = ((packed >> 9) & 0x1F) as i32 - 1;
            let y = (packed >> 14) as i32;
            for (dx, dy, dz) in DIRS {
                let lx = lx0 + dx;
                let ny = y + dy;
                let lz = lz0 + dz;
                if ny < 0 || ny >= height {
                    continue;
                }
                if lx >= 0 && lx < size && lz >= 0 && lz < size {
                    // Chemin chaud : voisin dans le chunk focus, accès direct
                    // au tampon sans passer par `filter_at`/`get`/`set`.
                    let idx = (ny as usize * CHUNK_SIZE_X + lz as usize) * CHUNK_SIZE_X
                        + lx as usize;
                    let filter = self.filter[idx];
                    let new = level.saturating_sub(filter.max(1));
                    if new == 0 {
                        continue;
                    }
                    let cur = self.light[idx];
                    let cur_n = match layer {
                        Layer::Sky => sky_light_of(cur),
                        Layer::Block => block_light_of(cur),
                    };
                    if new <= cur_n {
                        continue;
                    }
                    self.light[idx] = match layer {
                        Layer::Sky => with_sky_light(cur, new),
                        Layer::Block => with_block_light(cur, new),
                    };
                    if new > 1 {
                        queue.push(pack(lx, ny, lz, new));
                    }
                    continue;
                }
                // Cellule de bordure (hors focus) : terminale. On enregistre
                // l'écriture vers le voisin sans poursuivre le BFS dans son
                // plan — `get` y lit un instantané figé, donc les cycles de la
                // bordure feraient exploser la file.
                let nx = base_x + lx;
                let nz = base_z + lz;
                let Some(filter) = self.filter_at(nx, ny, nz) else {
                    continue;
                };
                let new = level.saturating_sub(filter.max(1));
                if new == 0 || new <= self.get(nx, ny, nz, layer) {
                    continue;
                }
                let _ = self.set(nx, ny, nz, layer, new);
            }
        }
        queue.clear();
        self.queue = queue;
    }

    /// **Recalcul complet du chunk focus** (Vanilla
    /// `SkyLightEngine.propagateLightSources` + `BlockLightEngine.
    /// propagateLightSources`) : colonnes de ciel, sources de blocklight,
    /// apport des bordures voisines, puis diffusion BFS.
    fn compute_focus(&mut self) {
        let mut sky_seeds = std::mem::take(&mut self.sky_seeds);
        sky_seeds.clear();
        let (cx, cz) = self.key;

        // 1) Skylight : colonnes. `run_bottom[x][z]` = plus bas y de la colonne
        //    encore « source » (15 du haut jusqu'au premier bloc occultant).
        if self.sky_enabled {
            let mut run_bottom = [[CHUNK_SIZE_Y as i32; CHUNK_SIZE_Z]; CHUNK_SIZE_X];
            for x in 0..CHUNK_SIZE_X {
                for z in 0..CHUNK_SIZE_Z {
                    // Pas de bloc occultant → ciel 15 jusqu'en bas (0), pas 384.
                    // La descente remplit la colonne au passage : une seule
                    // boucle au lieu de deux (recherche de `rb` puis lumière).
                    let mut rb = 0i32;
                    for y in (0..CHUNK_SIZE_Y as i32).rev() {
                        let i = (y as usize * CHUNK_SIZE_X + z) * CHUNK_SIZE_X + x;
                        if self.filter[i] != 0 {
                            rb = y + 1;
                            break;
                        }
                        self.light[i] = with_sky_light(self.light[i], LIGHT_MAX);
                    }
                    run_bottom[x][z] = rb;
                }
            }
            // Graines : bas de colonne, cellules dont une colonne voisine est
            // plus courte (Vanilla `j4 < i4`), bordures de chunk (le voisin est
            // peut-être plus sombre).
            for x in 0..CHUNK_SIZE_X {
                for z in 0..CHUNK_SIZE_Z {
                    let rb = run_bottom[x][z];
                    if rb >= CHUNK_SIZE_Y as i32 {
                        continue;
                    }
                    for y in rb..CHUNK_SIZE_Y as i32 {
                        let mut seed = y == rb;
                        if !seed {
                            for (dx, dz) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)] {
                                let nx = x as i32 + dx;
                                let nz = z as i32 + dz;
                                if nx >= 0
                                    && nx < CHUNK_SIZE_X as i32
                                    && nz >= 0
                                    && nz < CHUNK_SIZE_Z as i32
                                {
                                    if run_bottom[nx as usize][nz as usize] > y {
                                        seed = true;
                                        break;
                                    }
                                } else {
                                    let wx = cx * CHUNK_SIZE_X as i32 + nx;
                                    let wz = cz * CHUNK_SIZE_Z as i32 + nz;
                                    if let Some((_, _, l)) = self.border_cell(wx, y, wz) {
                                        if sky_light_of(l) < LIGHT_MAX {
                                            seed = true;
                                            break;
                                        }
                                    }
                                }
                            }
                        }
                        if seed {
                            sky_seeds.push((
                                cx * CHUNK_SIZE_X as i32 + x as i32,
                                y,
                                cz * CHUNK_SIZE_Z as i32 + z as i32,
                                LIGHT_MAX,
                            ));
                        }
                    }
                }
            }
        }

        // 2) Blocklight : sources (émission > 0) collectées à la préparation.
        let mut block_seeds = std::mem::take(&mut self.block_seeds);
        block_seeds.clear();
        for &(i, e) in &self.emitted {
            let i = i as usize;
            self.light[i] = with_block_light(self.light[i], e);
            let x = i % CHUNK_SIZE_X;
            let z = (i / CHUNK_SIZE_X) % CHUNK_SIZE_Z;
            let y = i / (CHUNK_SIZE_X * CHUNK_SIZE_Z);
            block_seeds.push((
                cx * CHUNK_SIZE_X as i32 + x as i32,
                y as i32,
                cz * CHUNK_SIZE_Z as i32 + z as i32,
                e,
            ));
        }

        // 3) Apport des bordures voisines : toute cellule voisine plus claire
        //    que la nôtre peut diffuser chez nous (re-check des sections de
        //    bordure, Vanilla `queueSectionData`/`retainData` côté client).
        {
            let mut pull_sky = std::mem::take(&mut self.pull_sky);
            pull_sky.clear();
            let mut pull_block = std::mem::take(&mut self.pull_block);
            pull_block.clear();
            let mut push_side =
                |lights: &Option<Box<[u8]>>,
                 our_index: &dyn Fn(usize, usize) -> usize,
                 world_pos: &dyn Fn(usize, usize) -> (i32, i32, i32)| {
                    let Some(lights) = lights else { return };
                    for a in 0..CHUNK_SIZE_X {
                        for y in 0..CHUNK_SIZE_Y {
                            let idx = a * CHUNK_SIZE_Y + y;
                            let l = lights[idx];
                            if l <= 1 {
                                continue;
                            }
                            let our = self.light[our_index(a, y)];
                            let (sky_l, block_l) = (sky_light_of(l), block_light_of(l));
                            let (px, py, pz) = world_pos(a, y);
                            if sky_l > sky_light_of(our) {
                                pull_sky.push((px, py, pz, sky_l));
                            }
                            if block_l > block_light_of(our) {
                                pull_block.push((px, py, pz, block_l));
                            }
                        }
                    }
                };
            // Colonnes voisines : index `[z * 384 + y]`, notre cellule à x=0/15.
            push_side(
                &self.nb.neg_x_light,
                &|a, y| (y * CHUNK_SIZE_X + a) * CHUNK_SIZE_X,
                &|a, y| {
                    (
                        cx * CHUNK_SIZE_X as i32 - 1,
                        y as i32,
                        cz * CHUNK_SIZE_Z as i32 + a as i32,
                    )
                },
            );
            push_side(
                &self.nb.pos_x_light,
                &|a, y| (y * CHUNK_SIZE_X + a) * CHUNK_SIZE_X + CHUNK_SIZE_X - 1,
                &|a, y| {
                    (
                        (cx + 1) * CHUNK_SIZE_X as i32,
                        y as i32,
                        cz * CHUNK_SIZE_Z as i32 + a as i32,
                    )
                },
            );
            // Lignes voisines : index `[x * 384 + y]`, notre cellule à z=0/15.
            push_side(
                &self.nb.neg_z_light,
                &|a, y| (y * CHUNK_SIZE_X) * CHUNK_SIZE_X + a,
                &|a, y| {
                    (
                        cx * CHUNK_SIZE_X as i32 + a as i32,
                        y as i32,
                        cz * CHUNK_SIZE_Z as i32 - 1,
                    )
                },
            );
            push_side(
                &self.nb.pos_z_light,
                &|a, y| (y * CHUNK_SIZE_X + CHUNK_SIZE_Z - 1) * CHUNK_SIZE_X + a,
                &|a, y| {
                    (
                        cx * CHUNK_SIZE_X as i32 + a as i32,
                        y as i32,
                        (cz + 1) * CHUNK_SIZE_Z as i32,
                    )
                },
            );
            sky_seeds.extend_from_slice(&pull_sky);
            block_seeds.extend_from_slice(&pull_block);
            self.pull_sky = pull_sky;
            self.pull_block = pull_block;
        }

        // 4) Diffusion (les deux couches, comme `LevelLightEngine` :
        //    blocklight puis skylight).
        self.increase(Layer::Block, &block_seeds);
        self.increase(Layer::Sky, &sky_seeds);
        self.sky_seeds = sky_seeds;
        self.block_seeds = block_seeds;
    }
}

// ─────────────────────────── Intégration au monde ───────────────────────────

/// Budget **moteur** du flush de lumière du chemin chaud, en nombre de chunks.
///
/// Ce n'est pas une valeur de gameplay : c'est la borne du travail de lumière
/// accepté sur le thread principal par frame quand le streaming est actif
/// (`World::chunk_budget = Some`). Les chunks non traités restent dans
/// `light_pending` et sont éclairés aux frames suivantes : la lumière finale
/// est exactement la même, seule sa latence change. Huit chunks représentent
/// deux lots de calcul parallèle (`LIGHT_FLUSH_BATCH`), assez pour suivre
/// l'insertion asynchrone (2 chunks/frame) tout en laissant ~1 ms au reste de
/// la frame à 144 Hz.
pub const ENGINE_LIGHT_FLUSH_MAX_CHUNKS: usize = 8;

/// Budget **temps** (ms) associé : vérifié **entre deux lots** de
/// [`LIGHT_FLUSH_BATCH`] chunks. Le premier lot est toujours traité (progression
/// garantie) ; les suivants s'arrêtent dès le dépassement. Un lot de 4 chunks
/// garde la parallélisation rayon des BFS tout en bornant la latence.
pub const ENGINE_LIGHT_FLUSH_MAX_MS: f32 = 2.0;

/// Taille d'un lot du flush de lumière budgété (voir
/// [`ENGINE_LIGHT_FLUSH_MAX_MS`]). Distinct de la taille des lots de
/// `compute_light_pass` (256) qui, elle, borne uniquement la mémoire.
const LIGHT_FLUSH_BATCH: usize = 4;

/// Budget effectif d'un flush de lumière (chemin chaud uniquement).
#[derive(Copy, Clone, Debug, PartialEq)]
struct LightFlushBudget {
    max_chunks: usize,
    max_ms: Option<f32>,
}

impl World {
    /// Budget effectif : explicite s'il est configuré, sinon limites moteur en
    /// mode streaming, sinon aucun budget (flush complet historique).
    fn effective_light_flush_budget(&self) -> Option<LightFlushBudget> {
        let explicit =
            self.light_flush_budget_chunks.is_some() || self.light_flush_budget_ms.is_some();
        if explicit {
            return Some(LightFlushBudget {
                max_chunks: self.light_flush_budget_chunks.unwrap_or(usize::MAX).max(1),
                max_ms: self
                    .light_flush_budget_ms
                    .filter(|ms| ms.is_finite() && *ms >= 0.0),
            });
        }
        if self.chunk_budget.is_some() {
            return Some(LightFlushBudget {
                max_chunks: ENGINE_LIGHT_FLUSH_MAX_CHUNKS,
                max_ms: Some(ENGINE_LIGHT_FLUSH_MAX_MS),
            });
        }
        None
    }
}

impl World {
    /// Vrai si le chunk `key` est chargé et attend un recalcul de lumière.
    fn chunk_light_pending(&self, key: ChunkKey) -> bool {
        self.chunks
            .get(&key)
            .and_then(|arc| arc.lock().ok())
            .map_or(false, |chunk| !chunk.light_init() || chunk.light_stale())
    }

    /// Chunks dont la lumière doit être (re)calculée (`light_init == false` ou
    /// `light_stale`), triés (déterminisme).
    ///
    /// **Scan complet** : API publique et filet de sécurité pour les écrivains
    /// directs (tests, session). Le chemin chaud (`update_around_player`,
    /// `neighbor_borders`) utilise [`World::flush_light_tracked`], qui ne
    /// verrouille que les clés connues.
    pub fn light_pending_chunks(&self) -> Vec<ChunkKey> {
        let mut keys: Vec<ChunkKey> = self
            .chunks
            .keys()
            .copied()
            .filter(|&key| self.chunk_light_pending(key))
            .collect();
        keys.sort_unstable();
        keys
    }

    /// Traite une liste de chunks en attente.
    ///
    /// **Parallélisation sûre (deux passes, type red-black Jacobi)** : les
    /// chunks en attente sont d'abord remis à zéro, puis calculés **en
    /// parallèle** (rayon) à partir d'un instantané de leurs 4 bordures. Le
    /// calcul d'un chunk est autonome : les écritures vers les voisins sont
    /// mises en file dans `FocusGrid::writes` puis appliquées sur ce thread,
    /// un verrou de chunk à la fois, dans l'ordre trié des clés (aucune course,
    /// résultat déterministe). Une seconde passe recalcule uniquement les
    /// chunks ayant reçu de la lumière d'un voisin pendant la première : la
    /// portée maximale de la lumière (15 blocs < 16 = largeur d'un chunk)
    /// garantit alors l'exactitude inter-chunks, sans passe supplémentaire.
    fn flush_light_pending(&mut self, pending: Vec<ChunkKey>) -> usize {
        self.flush_light_pending_budgeted(pending, None, true)
    }

    /// Implémentation commune avec budget optionnel.
    ///
    /// `complete_list` indique que `pending` couvre **toute** la file de
    /// lumière (flush complet ou `flush_light_tracked`) : on peut alors vider
    /// `light_pending` quand tout est traité. `flush_light_near` passe `false`
    /// (seule une région 3×3 est traitée : le reste de la file doit survivre).
    ///
    /// Budget : les chunks sont traités par lots de [`LIGHT_FLUSH_BATCH`] ; le
    /// budget temps est vérifié **avant** chaque lot après le premier, le budget
    /// nombre avant de constituer la liste. Les clés non traitées retournent
    /// dans `light_pending` sans perte : un appel ultérieur les éclairera. Pour
    /// un chunk donné, la passe complète (remise à zéro + deux passes BFS) est
    /// toujours exécutée : un chunk éclairé l'est exactement comme sans budget.
    fn flush_light_pending_budgeted(
        &mut self,
        pending: Vec<ChunkKey>,
        budget: Option<LightFlushBudget>,
        complete_list: bool,
    ) -> usize {
        if pending.is_empty() {
            // Un flush local (`flush_light_near`) ne possède qu'une région 3×3 :
            // une liste vide ne signifie pas que **toute** la file est traitée.
            if complete_list {
                self.finish_light_sync();
            }
            return 0;
        }
        let started = std::time::Instant::now();
        let mut pending = pending;
        // Cache `light.bin` : les chunks restaurés ne sont ni remis à zéro ni
        // recalculés (la validité de l'empreinte a été vérifiée au chargement).
        let (restored, restored_keys) = self.restore_light_from_cache(&mut pending);
        if pending.is_empty() {
            for key in &restored_keys {
                self.light_pending.remove(key);
            }
            if complete_list && self.light_pending.is_empty() {
                self.finish_light_sync();
            } else {
                self.light_dirty =
                    !self.light_pending.is_empty() || self.light_scan_needed;
            }
            return restored;
        }
        let sky_enabled = self.dimension.has_skylight();

        // Recalcul d'un chunk **déjà éclairé** (écriture directe, décoration,
        // aplatissement) : ses voisins chargés peuvent contenir de la lumière
        // dérivée de son ancien état ; on les remet dans la même passe pour que
        // les baisses (source retirée en bordure) se propagent aussi, et pas
        // seulement les augmentations. Un chunk jamais éclairé (chargement
        // initial, budget progressif) n'étale pas la file à ses voisins.
        let mut expanded = pending;
        {
            let mut in_list: ChunkSet = expanded.iter().copied().collect();
            let stale_initialized: Vec<ChunkKey> = expanded
                .iter()
                .copied()
                .filter(|&key| {
                    self.chunks
                        .get(&key)
                        .and_then(|arc| arc.lock().ok())
                        .map(|c| c.light_init())
                        .unwrap_or(false)
                })
                .collect();
            for key in stale_initialized {
                for (dx, dz) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)] {
                    let nk = (key.0 + dx, key.1 + dz);
                    if self.chunks.contains_key(&nk) && in_list.insert(nk) {
                        expanded.push(nk);
                    }
                }
            }
            expanded.sort_unstable();
        }
        let mut pending = expanded;

        let Some(budget) = budget else {
            for &key in &pending {
                if let Some(arc) = self.chunks.get(&key).cloned() {
                    if let Ok(mut chunk) = arc.lock() {
                        chunk.reset_light();
                    }
                }
            }
            let first = self.compute_light_pass(&pending, sky_enabled);
            // Seconde passe : les chunks qui ont reçu une écriture de bordure
            // pendant la première (qu'ils soient dans `pending` ou voisins
            // déjà chargés) peuvent avoir manqué la lumière d'un voisin. Inclure
            // les voisins hors `pending` propage aussi les augmentations vers
            // leur intérieur (une source en bordure de chunk recalculé).
            let second = self.received_loaded_keys(&first.received);
            if !second.is_empty() {
                self.compute_light_pass(&second, sky_enabled);
            }
            self.finish_light_sync();
            return restored + pending.len();
        };

        // Liste bornée par le nombre de chunks. `pending` est trié : on garde
        // les plus petites clés (ordre déterministe) et on diffère le reste.
        let cap = budget.max_chunks.min(pending.len());
        let mut deferred: Vec<ChunkKey> = pending.split_off(cap);
        let mut processed: Vec<ChunkKey> = Vec::with_capacity(pending.len());
        let mut idx = 0usize;
        while idx < pending.len() {
            if idx > 0 {
                if let Some(max_ms) = budget.max_ms {
                    if started.elapsed().as_secs_f32() * 1000.0 >= max_ms {
                        break;
                    }
                }
            }
            let end = (idx + LIGHT_FLUSH_BATCH).min(pending.len());
            let batch = &pending[idx..end];
            for &key in batch {
                if let Some(arc) = self.chunks.get(&key).cloned() {
                    if let Ok(mut chunk) = arc.lock() {
                        chunk.reset_light();
                    }
                }
            }
            let first = self.compute_light_pass(batch, sky_enabled);
            let second = self.received_loaded_keys(&first.received);
            if !second.is_empty() {
                self.compute_light_pass(&second, sky_enabled);
            }
            processed.extend_from_slice(batch);
            idx = end;
        }
        // Le reliquat de la liste bornée rejoint celui au-delà du plafond.
        deferred.extend_from_slice(&pending[idx..]);

        // Retire de la file ce qui a été éclairé (y compris restauré par le
        // cache) et réinsère le reliquat, qui reste en attente.
        for key in processed.iter().chain(restored_keys.iter()) {
            self.light_pending.remove(key);
        }
        for key in &deferred {
            self.light_pending.insert(*key);
        }
        self.light_scan_needed = false;
        self.light_known_len = self.chunks.len();
        if complete_list && self.light_pending.is_empty() {
            self.finish_light_sync();
        } else {
            self.light_dirty = !self.light_pending.is_empty() || self.light_scan_needed;
        }
        restored + processed.len()
    }

    /// Clés des chunks chargés ayant reçu une écriture de bordure, triées
    /// (ordre déterministe, comme le premier passage).
    fn received_loaded_keys(&self, received: &ChunkSet) -> Vec<ChunkKey> {
        let mut keys: Vec<ChunkKey> = received
            .iter()
            .copied()
            .filter(|key| self.chunks.contains_key(key))
            .collect();
        keys.sort_unstable();
        keys
    }

    fn compute_light_pass(&mut self, keys: &[ChunkKey], sky_enabled: bool) -> LightPass {
        // Lots bornés : un `FocusGrid` pèse ~2×98 Kio (lumière + filtre) plus
        // la liste des sources ; calculer 6 000 chunks d'un coup coûterait
        // ~1,5 Gio. Les lots sont traités séquentiellement, le BFS interne
        // restant parallèle.
        const BATCH: usize = 256;
        let mut pass = LightPass::default();
        for batch in keys.chunks(BATCH) {
            // 1) Préparation séquentielle : palette + instantané des bordures
            //    (verrous brefs, un chunk à la fois).
            let grids: Vec<FocusGrid> = batch
                .iter()
                .filter_map(|&key| self.prepare_focus(key, sky_enabled))
                .collect();
            // 2) Calcul BFS parallèle, entièrement hors verrous du monde.
            let grids: Vec<FocusGrid> = grids
                .into_par_iter()
                .map(|mut grid| {
                    grid.compute_focus();
                    grid
                })
                .collect();
            // 3) Application déterministe : buffers des chunks calculés
            //    d'abord, puis écritures de bordure (max par couche). Le lot
            //    suivant voit ainsi les bordures déjà mises à jour.
            for grid in &grids {
                let Some(arc) = self.chunks.get(&grid.key).cloned() else {
                    continue;
                };
                let Ok(mut chunk) = arc.lock() else { continue };
                if chunk.light_slice() != &grid.light[..] {
                    chunk.set_light_all(&grid.light);
                    pass.touched.insert(grid.key);
                }
                chunk.mark_light_initialized();
            }
            for grid in &grids {
                for &(key, idx, layer, value) in &grid.writes {
                    let Some(arc) = self.chunks.get(&key).cloned() else {
                        continue;
                    };
                    let Ok(mut chunk) = arc.lock() else { continue };
                    let cur = chunk.light_at_index(idx);
                    let new = match layer {
                        Layer::Sky => with_sky_light(cur, value),
                        Layer::Block => with_block_light(cur, value),
                    };
                    if new != cur {
                        chunk.set_light_at_index(idx, new);
                        pass.touched.insert(key);
                        pass.received.insert(key);
                    }
                }
            }
            // Restitue les tampons du lot au pool (aucune allocation au lot
            // suivant ni au flush suivant).
            for grid in grids {
                recycle_focus_buffers(FocusBuffers {
                    light: grid.light,
                    filter: grid.filter,
                    palette: grid.palette,
                    emitted: grid.emitted,
                    writes: grid.writes,
                    nb: grid.nb,
                    sky_seeds: grid.sky_seeds,
                    block_seeds: grid.block_seeds,
                    pull_sky: grid.pull_sky,
                    pull_block: grid.pull_block,
                    queue: grid.queue,
                });
            }
        }
        for key in pass.touched.iter() {
            self.touch_chunk_dirty(*key);
            // Une lumière modifiée change l'éclairage des faces du mesh : sans
            // re-demande, les sections déjà maillées gardaient l'ancienne
            // lumière jusqu'à une édition. `prepare_changed_sections` ne salit
            // que les sections déjà maillées (les nouvelles le seront par la
            // file de décoration/le balayage, déjà à jour).
            let _ = self.prepare_changed_sections(*key);
        }
        pass
    }

    /// Prépare le recalcul autonome de `key` : propriétés de lumière par voxel
    /// (palette) + copie des 4 bordures. Aucun verrou n'est tenu en sortie.
    fn prepare_focus(&self, key: ChunkKey, sky_enabled: bool) -> Option<FocusGrid> {
        let arc = self.chunks.get(&key)?.clone();
        let count = crate::world::chunk::Chunk::block_count();
        let mut buffers = take_focus_buffers(count);
        {
            let chunk = arc.lock().ok()?;
            let states = chunk.palette_states();
            buffers.palette.clear();
            buffers.palette.extend(
                states
                    .iter()
                    .map(|&s| (state_light_filter(s), state_light_emission(s))),
            );
            chunk.fill_light_filter_and_emitted(
                &buffers.palette,
                &mut buffers.filter,
                &mut buffers.emitted,
            );
        }
        self.neighbor_borders_raw_into(key, &mut buffers.nb);
        Some(FocusGrid {
            key,
            sky_enabled,
            light: buffers.light,
            filter: buffers.filter,
            palette: buffers.palette,
            emitted: buffers.emitted,
            nb: buffers.nb,
            writes: buffers.writes,
            sky_seeds: buffers.sky_seeds,
            block_seeds: buffers.block_seeds,
            pull_sky: buffers.pull_sky,
            pull_block: buffers.pull_block,
            queue: buffers.queue,
        })
    }

    /// Applique le cache de lumière en attente (installé au chargement) aux
    /// chunks de `pending` qu'il contient. Renvoie `(nombre restauré, clés
    /// restaurées)` : les clés sont retirées de `pending` et doivent aussi
    /// sortir de `light_pending`.
    fn restore_light_from_cache(&mut self, pending: &mut Vec<ChunkKey>) -> (usize, Vec<ChunkKey>) {
        let Some(cache) = take_light_cache() else {
            return (0, Vec::new());
        };
        let mut restored_keys: Vec<ChunkKey> = Vec::new();
        pending.retain(|&key| {
            let Some((data, revision)) = cache.chunk_with_revision(key) else {
                return true;
            };
            let Some(arc) = self.chunks.get(&key).cloned() else {
                return true;
            };
            let Ok(mut chunk) = arc.lock() else {
                return true;
            };
            chunk.set_light_all(&data);
            chunk.restore_light_revision(revision);
            chunk.mark_light_initialized();
            restored_keys.push(key);
            false
        });
        (restored_keys.len(), restored_keys)
    }

    /// Écrit le cache de lumière `light.bin` d'une dimension à partir des
    /// chunks **chargés et initialisés** (atomique tmp + rename).
    ///
    /// **Incrémental** : le cache précédent est relu sans validation
    /// d'empreinte ; un chunk dont la révision de lumière
    /// (`Chunk::light_revision`) n'a pas changé depuis l'écriture précédente
    /// réutilise son blob zlib tel quel (aucune recompression), même si
    /// d'autres chunks ou les états du monde ont changé. Seuls les chunks
    /// réellement modifiés (ou nouveaux) sont recompressés.
    pub fn write_light_cache(
        &self,
        dir: &str,
        dim: crate::world::gen::dimension::Dimension,
        fingerprint: u64,
    ) -> Option<usize> {
        let previous = crate::saves::load_light_cache_unchecked(dir, dim);
        let mut writer = crate::saves::LightCacheWriter::new(fingerprint);
        let mut keys: Vec<ChunkKey> = self.chunks.keys().copied().collect();
        keys.sort_unstable();
        for key in keys {
            let Some(arc) = self.chunks.get(&key).cloned() else {
                continue;
            };
            let Ok(chunk) = arc.lock() else { continue };
            if !chunk.light_init() || chunk.light_stale() {
                continue;
            }
            let revision = chunk.light_revision();
            if let Some((reused_rev, comp)) = previous
                .as_ref()
                .and_then(|cache| cache.compressed_chunk(key))
            {
                if reused_rev == revision {
                    writer.add_precompressed(key, comp, revision);
                    continue;
                }
            }
            writer.add_with_revision(key, chunk.light_slice(), revision);
        }
        let _reused = writer.reused();
        writer
            .write_at(&crate::saves::dimension_path(dir, dim))
            .ok()
    }

    /// Clôt un flush : plus rien en attente, file suivie vidée et resynchronisée
    /// sur le nombre de chunks courant.
    fn finish_light_sync(&mut self) {
        clear_light_cache();
        self.light_dirty = false;
        self.light_scan_needed = false;
        self.light_pending.clear();
        self.light_known_len = self.chunks.len();
    }

    /// Traite les chunks en attente de lumière : recalcul complet (colonnes de
    /// ciel + sources + diffusion) puis re-maillage des chunks dont la lumière
    /// a changé. Appelé au chargement (`World::update_around_player`), avant
    /// chaque copie de bordures (`World::neighbor_borders` : un maillage ne
    /// voit jamais une lumière périmée) et après la décoration.
    ///
    /// Version **scan complet** (comportement historique) : utilisée au
    /// chargement, par les tests et par les écrivains directs. Le jeu passe
    /// par [`World::flush_light_tracked`].
    pub fn flush_light(&mut self) -> usize {
        self.light_full_scans += 1;
        let pending = self.light_pending_chunks();
        self.flush_light_pending(pending)
    }

    /// Version **suivie** du flush (chemin chaud) : ne verrouille que les
    /// chunks de la file `light_pending`, sans scan de tous les chunks.
    ///
    /// Un scan complet n'a lieu que si :
    /// - `light_scan_needed` est armé (un écrivain direct a signalé une
    ///   modification via [`World::mark_light_dirty`]) ;
    /// - `chunks.len()` ne correspond plus au compte suivi (insertion directe
    ///   `chunks.insert` hors des points de passage : session, tests).
    ///
    /// Flush **local** pour un chunk dont on va copier les bordures : traite au
    /// plus les 9 chunks de sa région 3×3 au lieu de toute la file. Évite qu'un
    /// gros lot de chunks streamés ne bloque le verrou du monde pendant le
    /// calcul de lumière de centaines de colonnes (FPS 10–30 en déplacement).
    ///
    /// En mode streaming (`chunk_budget = Some`), un état non synchronisé
    /// (insertion directe, écrivain externe) **ne déclenche pas** de scan
    /// complet : cet appel vient du coordinateur de l'`AsyncMesher`, qui tient
    /// le verrou du monde et bloquerait la frame. La réconciliation est faite
    /// par le thread principal dans `update_around_player`.
    pub(crate) fn flush_light_near(&mut self, key: ChunkKey) -> usize {
        let synced = !self.light_scan_needed && self.light_known_len == self.chunks.len();
        if !synced {
            if self.chunk_budget.is_some() {
                return 0;
            }
            return self.flush_light_tracked();
        }
        if !self.light_dirty {
            return 0;
        }
        let mut keys: Vec<ChunkKey> = (-1..=1)
            .flat_map(|dx| (-1..=1).map(move |dz| (key.0 + dx, key.1 + dz)))
            .filter(|k| self.light_pending.contains(k) && self.chunk_light_pending(*k))
            .collect();
        keys.sort_unstable();
        // Le chunk dont on copie les bordures passe en tête : si le budget
        // tronque la région 3×3 (9 clés > budget moteur de 8), son propre mesh
        // voit une lumière à jour ; le voisin différé déclenchera un re-mesh
        // par `touch_chunk_dirty` dès son éclairage.
        if let Some(position) = keys.iter().position(|&k| k == key) {
            keys.swap(0, position);
        }
        let budget = self.effective_light_flush_budget();
        self.flush_light_pending_budgeted(keys, budget, false)
    }

    /// Version **suivie** du flush (chemin chaud) : ne verrouille que les
    /// chunks de la file `light_pending`, sans scan de tous les chunks.
    ///
    /// Un scan complet n'a lieu que si :
    /// - `light_scan_needed` est armé (un écrivain direct a signalé une
    ///   modification via [`World::mark_light_dirty`]) ;
    /// - `chunks.len()` ne correspond plus au compte suivi (insertion directe
    ///   `chunks.insert` hors des points de passage : session, tests).
    ///
    /// En mode streaming (`chunk_budget = Some`), le nombre de chunks traités
    /// par appel est borné par les budgets moteur
    /// ([`ENGINE_LIGHT_FLUSH_MAX_CHUNKS`], [`ENGINE_LIGHT_FLUSH_MAX_MS`]) :
    /// le reliquat reste en file et est éclairé aux frames suivantes.
    ///
    /// Renvoie le nombre de chunks recalculés (0 si rien à faire, O(1)).
    pub(crate) fn flush_light_tracked(&mut self) -> usize {
        let synced = !self.light_scan_needed && self.light_known_len == self.chunks.len();
        if !self.light_dirty && synced {
            return 0;
        }
        let pending: Vec<ChunkKey> = if synced {
            let mut keys: Vec<ChunkKey> = self
                .light_pending
                .iter()
                .copied()
                .filter(|&key| self.chunk_light_pending(key))
                .collect();
            // Priorité au joueur, comme le `ChunkTaskPriorityQueueSorter` de
            // Vanilla : le budget par frame éclaire d'abord les chunks qui
            // vont entrer dans le champ, pas la couronne arrière. Ordre
            // déterministe (distance² puis clé).
            if let Some(center) = self.streaming_center() {
                crate::world::streaming::sort_by_distance(&mut keys, center);
            } else {
                keys.sort_unstable();
            }
            keys
        } else {
            // Réconciliation unique (insertion directe ou écrivain externe) :
            // même résultat que l'ancien flush systématique. La file suivie est
            // remplacée par l'état réel : aucune clé fantôme ne peut y rester
            // (un déchargement direct, hors `update_around_player`, ne notifie
            // pas `light_pending`).
            self.light_full_scans += 1;
            self.light_scan_needed = false;
            let mut pending = self.light_pending_chunks();
            if let Some(center) = self.streaming_center() {
                crate::world::streaming::sort_by_distance(&mut pending, center);
            }
            self.light_pending.clear();
            pending
        };
        let budget = self.effective_light_flush_budget();
        self.flush_light_pending_budgeted(pending, budget, true)
    }

    /// Mise à jour **incrémentale** après l'écriture d'un état à `(x, y, z)`
    /// (Vanilla `LevelLightEngine.checkBlock` → `checkNode` des deux moteurs) :
    /// retrait BFS de la lumière dérivée, re-diffusion, et rescan de la colonne
    /// de ciel si le filtre a changé. Jamais de recalcul complet.
    pub fn update_light_on_edit(&mut self, x: i32, y: i32, z: i32, old_state: u16, new_state: u16) {
        if !light_props_differ(old_state, new_state) {
            return;
        }
        let sky_enabled = self.dimension.has_skylight();
        let old_filter = state_light_filter(old_state);
        let new_filter = state_light_filter(new_state);
        let new_emission = state_light_emission(new_state);
        let scratch = LIGHT_SCRATCH.with(|cell| std::mem::take(&mut *cell.borrow_mut()));
        let mut grid = LightGrid::new(self, scratch);

        // Blocklight (Vanilla `BlockLightEngine.checkNode`).
        let cur = grid.get(x, y, z, Layer::Block);
        if new_emission < cur {
            grid.decrease(Layer::Block, &[(x, y, z, cur)]);
        } else {
            // « Pull » : la lumière des voisins revient dans la cellule
            // (bloc devenu moins occultant), Vanilla `PULL_LIGHT_IN_ENTRY`.
            let mut seeds = std::mem::take(&mut grid.scratch.pull_seeds);
            seeds.clear();
            for (dx, dy, dz) in DIRS {
                let l = grid.get(x + dx, y + dy, z + dz, Layer::Block);
                if l > 0 {
                    seeds.push((x + dx, y + dy, z + dz, l));
                }
            }
            grid.increase(Layer::Block, &seeds);
            seeds.clear();
            grid.scratch.pull_seeds = seeds;
        }
        if new_emission > 0 {
            let level = grid.get(x, y, z, Layer::Block).max(new_emission);
            grid.set(x, y, z, Layer::Block, level);
            grid.increase(Layer::Block, &[(x, y, z, level)]);
        }

        // Skylight : la colonne est rescannée si l'opacité a changé (Vanilla
        // `SkyLightEngine.checkNode` → `updateSourcesInColumn`).
        if sky_enabled && old_filter != new_filter {
            grid.update_sky_column(x, y, z);
        }

        let mut scratch = grid.into_scratch();
        for k in scratch.touched_out.drain(..) {
            self.touch_chunk_dirty(k);
        }
        LIGHT_SCRATCH.with(|cell| *cell.borrow_mut() = scratch);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::{BLOCK_AIR, BLOCK_GLASS, BLOCK_STONE, BLOCK_TORCH};
    use crate::world::world::World;

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        crate::world::mesher::greedy::init_test_registry();
    }

    /// Chunk **vide** (sans terrain généré) : les scénarios de lumière sont
    /// construits à la main (torche en l'air, plafond percé…). Avec
    /// `get_or_create_chunk`, le worldgen remplit le chunk et les blocs posés à
    /// y=50/100 se retrouvent enterrés (lumière bloquée → attentes fausses).
    fn empty_chunk(
        world: &mut World,
        cx: i32,
        cz: i32,
    ) -> std::sync::Arc<std::sync::Mutex<crate::world::chunk::Chunk>> {
        let arc = std::sync::Arc::new(std::sync::Mutex::new(crate::world::chunk::Chunk::new(
            cx, cz,
        )));
        world.chunks.insert((cx, cz), arc.clone());
        arc
    }

    /// Les tables denses par état (filtre, émission) donnent exactement le
    /// calcul direct de `BlockState.getLightBlock`/`getLightEmission`, y
    /// compris les états `lit=true` des fourneaux et de la lampe de redstone.
    #[test]
    fn tables_denses_filtre_emission_par_etat() {
        data();
        use crate::world::block::{default_state, state_with};
        let lit_furnace =
            state_with(BLOCK_FURNACE, &[("lit", "true")]).expect("état fourneau allumé");
        let unlit_furnace =
            state_with(BLOCK_FURNACE, &[("lit", "false")]).expect("état fourneau éteint");
        let lit_lamp =
            state_with(BLOCK_REDSTONE_LAMP, &[("lit", "true")]).expect("lampe allumée");
        let unlit_lamp =
            state_with(BLOCK_REDSTONE_LAMP, &[("lit", "false")]).expect("lampe éteinte");
        for state in [
            0,
            default_state(BLOCK_STONE),
            default_state(BLOCK_GLASS),
            default_state(BLOCK_TORCH),
            default_state(BLOCK_FURNACE),
            unlit_furnace,
            lit_furnace,
            unlit_lamp,
            lit_lamp,
        ] {
            let block = block_of_state(state);
            let base = block_light_emission(block);
            let direct_emission = match block {
                BLOCK_FURNACE | BLOCK_SMOKER | BLOCK_BLAST_FURNACE => {
                    if property(state, "lit") == Some("true") {
                        base.max(13)
                    } else {
                        base
                    }
                }
                BLOCK_REDSTONE_LAMP => {
                    if property(state, "lit") == Some("true") {
                        base.max(15)
                    } else {
                        base
                    }
                }
                _ => base,
            };
            assert_eq!(
                state_light_emission(state),
                direct_emission,
                "émission de l'état {state}"
            );
            assert_eq!(
                state_light_filter(state),
                block_light_filter(block),
                "filtre de l'état {state}"
            );
        }
        assert!(state_light_emission(lit_furnace) >= 13);
        assert!(state_light_emission(lit_lamp) >= 15);
        assert!(state_light_emission(unlit_lamp) < 15);
    }

    /// Colonne ouverte : 15 du haut jusqu'au sol ; sous une dalle pleine : 0 ;
    /// le verre (filtre 0) laisse la colonne à 15.
    #[test]
    fn skylight_colonne_sous_bloc_et_verre() {
        data();
        let mut world = World::with_seed(1);
        let arc = empty_chunk(&mut world, 0, 0);
        {
            let mut chunk = arc.lock().unwrap();
            for x in 0..CHUNK_SIZE_X {
                for z in 0..CHUNK_SIZE_Z {
                    chunk.set_block(x, 100, z, BLOCK_STONE);
                }
            }
        }
        world.flush_light();
        {
            let chunk = arc.lock().unwrap();
            // Au-dessus : plein ciel.
            assert_eq!(chunk.sky_light(0, 383, 0), 15);
            assert_eq!(chunk.sky_light(0, 101, 0), 15);
            // Le bloc occultant lui-même : 0.
            assert_eq!(chunk.sky_light(0, 100, 0), 0);
            // Sous la **dalle pleine** (aucune ouverture dans le chunk) : 0.
            assert_eq!(chunk.sky_light(0, 99, 0), 0);
            assert_eq!(chunk.sky_light(15, 0, 15), 0);
        }
        // Verre (filtre 0) et trou dans la dalle : la colonne reste ouverte.
        {
            let mut chunk = arc.lock().unwrap();
            chunk.set_block(4, 100, 4, BLOCK_GLASS);
            chunk.set_block(5, 100, 5, BLOCK_AIR);
        }
        world.flush_light();
        let chunk = arc.lock().unwrap();
        assert_eq!(chunk.sky_light(4, 100, 4), 15);
        assert_eq!(chunk.sky_light(4, 50, 4), 15);
        assert_eq!(chunk.sky_light(5, 50, 5), 15);
    }

    /// Diffusion horizontale : le ciel s'étale sous un plafond avec une
    /// atténuation de 1 par bloc (Vanilla `SkyLightEngine.propagateIncrease`).
    #[test]
    fn skylight_diffusion_horizontale_sous_plafond() {
        data();
        let mut world = World::with_seed(2);
        let arc = empty_chunk(&mut world, 0, 0);
        {
            let mut chunk = arc.lock().unwrap();
            for x in 0..CHUNK_SIZE_X {
                for z in 0..CHUNK_SIZE_Z {
                    chunk.set_block(x, 100, z, BLOCK_STONE);
                }
            }
            chunk.set_block(8, 100, 8, BLOCK_AIR); // trou d'un bloc
        }
        world.flush_light();
        let chunk = arc.lock().unwrap();
        // La colonne du trou est ouverte de bout en bout.
        assert_eq!(chunk.sky_light(8, 99, 8), 15);
        // Diffusion sous le plafond : 14, 13, … à chaque pas horizontal.
        assert_eq!(chunk.sky_light(7, 99, 8), 14);
        assert_eq!(chunk.sky_light(6, 99, 8), 13);
        assert_eq!(chunk.sky_light(0, 99, 8), 7);
        // Le plafond lui-même reste sombre (bloc occultant).
        assert_eq!(chunk.sky_light(7, 100, 8), 0);
        // Diagonale : propagation par pas de 1 dans les 6 directions
        // (Manhattan, pas Chebyshev) → 2 pas = 13, 4 pas = 11.
        assert_eq!(chunk.sky_light(7, 99, 7), 13);
        assert_eq!(chunk.sky_light(6, 99, 6), 11);
    }

    /// Blocklight : une torche (émission 14) éclaire à 14 blocs, atténuation 1
    /// par bloc (Vanilla `BlockLightEngine`).
    #[test]
    fn blocklight_torche_rayon_14() {
        data();
        let mut world = World::with_seed(3);
        let arc = empty_chunk(&mut world, 0, 0);
        {
            let mut chunk = arc.lock().unwrap();
            chunk.set_block(0, 50, 8, BLOCK_TORCH);
        }
        world.flush_light();
        let chunk = arc.lock().unwrap();
        assert_eq!(chunk.block_light(0, 50, 8), 14, "émission de la torche");
        assert_eq!(chunk.block_light(1, 50, 8), 13);
        assert_eq!(chunk.block_light(13, 50, 8), 1);
        assert_eq!(
            chunk.block_light(14, 50, 8),
            0,
            "rayon 14 : éteint à 14 blocs"
        );
        // Le skylight de la torche n'est pas affecté (plein ciel au-dessus).
        assert_eq!(chunk.sky_light(0, 51, 8), 15);
        assert_eq!(chunk.block_light(0, 64, 8), 0);
    }

    /// Émission par état : fourneau/fumoir/haut-fourneau `lit=true` → 13,
    /// lampe de redstone `lit=true` → 15 (Vanilla `litBlockEmission`), éteints → 0.
    #[test]
    fn emission_par_etat_fourneau_et_lampe() {
        data();
        use crate::world::block::state_with;
        for block in [BLOCK_FURNACE, BLOCK_SMOKER, BLOCK_BLAST_FURNACE] {
            let off = crate::world::block::default_state(block);
            let on = state_with(block, &[("lit", "true")]).unwrap();
            assert_eq!(state_light_emission(off), 0);
            assert_eq!(state_light_emission(on), 13);
        }
        let lamp_off = crate::world::block::default_state(BLOCK_REDSTONE_LAMP);
        let lamp_on = state_with(BLOCK_REDSTONE_LAMP, &[("lit", "true")]).unwrap();
        assert_eq!(state_light_emission(lamp_off), 0);
        assert_eq!(state_light_emission(lamp_on), 15);
        // Table par bloc : lave 15, lanterne 15, torche 14, magma 3.
        use crate::world::chunk::{BLOCK_LANTERN, BLOCK_LAVA};
        assert_eq!(block_light_emission(BLOCK_LAVA), 15);
        assert_eq!(block_light_emission(BLOCK_LANTERN), 15);
        assert_eq!(block_light_emission(BLOCK_TORCH), 14);
        assert_eq!(block_light_emission(607), 3); // magma_block
                                                  // Filtres : pierre 15, eau 1, verre 0, air 0.
        assert_eq!(block_light_filter(BLOCK_STONE), 15);
        assert_eq!(block_light_filter(crate::world::chunk::BLOCK_WATER), 1);
        assert_eq!(block_light_filter(BLOCK_GLASS), 0);
        assert_eq!(block_light_filter(BLOCK_AIR), 0);
    }

    /// Émissions de lumière dépendant de l'état hors fourneau/lampe : port
    /// exact des `lightLevel(...)` de `Blocks.java` 1.20.1 (bougies, bloc
    /// `light`, lichen lumineux, lianes des cavernes, feux de camp, ancre de
    /// réapparition, bernicles, torches/minerais de redstone, gâteaux-bougies).
    #[test]
    fn emission_par_etat_vanilla_1_20_1() {
        data();
        use crate::world::block::{block_of_state, default_state, state_with};
        let id = |name: &str| crate::minecraft_data::id_by_name(name).expect(name);
        let st = |name: &str, props: &[(&str, &str)]| -> u16 {
            let state = state_with(id(name), props).unwrap_or_else(|| panic!("{name} {props:?}"));
            assert_eq!(
                crate::minecraft_data::block_name(block_of_state(state)),
                name.to_string(),
            );
            state
        };

        // `litBlockEmission(...)`.
        assert_eq!(state_light_emission(st("redstone_ore", &[("lit", "true")])), 9);
        assert_eq!(state_light_emission(st("redstone_ore", &[("lit", "false")])), 0);
        assert_eq!(
            state_light_emission(st("deepslate_redstone_ore", &[("lit", "true")])),
            9
        );
        assert_eq!(state_light_emission(st("redstone_torch", &[("lit", "true")])), 7);
        assert_eq!(state_light_emission(st("redstone_torch", &[("lit", "false")])), 0);
        assert_eq!(
            state_light_emission(st("redstone_wall_torch", &[("lit", "false")])),
            0
        );
        assert_eq!(state_light_emission(st("campfire", &[("lit", "true")])), 15);
        assert_eq!(state_light_emission(st("campfire", &[("lit", "false")])), 0);
        assert_eq!(state_light_emission(st("soul_campfire", &[("lit", "true")])), 10);
        assert_eq!(state_light_emission(st("soul_campfire", &[("lit", "false")])), 0);
        assert_eq!(state_light_emission(st("candle_cake", &[("lit", "true")])), 3);
        assert_eq!(state_light_emission(st("candle_cake", &[("lit", "false")])), 0);
        assert_eq!(state_light_emission(st("red_candle_cake", &[("lit", "true")])), 3);

        // `CandleBlock.LIGHT_EMISSION = lit ? 3 × candles : 0` (17 bougies).
        for name in ["candle", "white_candle", "light_blue_candle", "red_candle", "black_candle"] {
            for n in 1..=4u8 {
                let n_s = n.to_string();
                let lit = st(name, &[("lit", "true"), ("candles", &n_s)]);
                let unlit = st(name, &[("lit", "false"), ("candles", &n_s)]);
                assert_eq!(state_light_emission(lit), 3 * n, "{name} lit {n}");
                assert_eq!(state_light_emission(unlit), 0, "{name} éteint {n}");
            }
        }

        // `LightBlock.LIGHT_EMISSION = level`.
        for level in 0..=15u8 {
            let l = level.to_string();
            assert_eq!(
                state_light_emission(st("light", &[("level", &l)])),
                level,
                "light level={level}"
            );
        }

        // `GlowLichenBlock.emission(7)` : au moins une face.
        assert_eq!(state_light_emission(st("glow_lichen", &[("north", "true")])), 7);
        assert_eq!(state_light_emission(st("glow_lichen", &[("down", "true")])), 7);
        let glaucome_no_faces = st(
            "glow_lichen",
            &[
                ("down", "false"),
                ("up", "false"),
                ("north", "false"),
                ("south", "false"),
                ("east", "false"),
                ("west", "false"),
            ],
        );
        assert_eq!(state_light_emission(glaucome_no_faces), 0);

        // `CaveVines.emission(14)` : baies présentes.
        assert_eq!(state_light_emission(st("cave_vines", &[("berries", "true")])), 14);
        assert_eq!(state_light_emission(st("cave_vines", &[("berries", "false")])), 0);
        assert_eq!(
            state_light_emission(st("cave_vines_plant", &[("berries", "true")])),
            14
        );
        assert_eq!(
            state_light_emission(st("cave_vines_plant", &[("berries", "false")])),
            0
        );

        // `RespawnAnchorBlock.getScaledChargeLevel(state, 15)`.
        for (charges, expected) in [(0u8, 0u8), (1, 3), (2, 7), (3, 11), (4, 15)] {
            let c = charges.to_string();
            assert_eq!(
                state_light_emission(st("respawn_anchor", &[("charges", &c)])),
                expected,
                "respawn_anchor charges={charges}"
            );
        }

        // `SeaPickleBlock` : immergé `3 + 3 × pickles`, mort (hors eau) 0.
        for pickles in 1..=4u8 {
            let p = pickles.to_string();
            assert_eq!(
                state_light_emission(st(
                    "sea_pickle",
                    &[("waterlogged", "true"), ("pickles", &p)]
                )),
                3 + 3 * pickles
            );
            assert_eq!(
                state_light_emission(st(
                    "sea_pickle",
                    &[("waterlogged", "false"), ("pickles", &p)]
                )),
                0
            );
        }

        // Blocs sans propriété de lumière variable : la valeur par bloc reste.
        assert_eq!(
            state_light_emission(default_state(id("torch"))),
            block_light_emission(id("torch"))
        );
        assert_eq!(
            state_light_emission(default_state(id("glowstone"))),
            15
        );
    }

    /// Filtre de lumière par état : une dalle double est un cube plein
    /// (filtre 15, la lumière ne traverse plus), contrairement aux demi-dalles ;
    /// la neige à 8 couches est pleine (15), les couches 1..7 laissent passer.
    #[test]
    fn filtre_par_etat_dalles_doubles_et_neige_pleine() {
        data();
        use crate::world::block::{default_state, state_with};
        use crate::world::chunk::{BLOCK_OAK_SLAB, BLOCK_SNOW};

        let slab = default_state(BLOCK_OAK_SLAB);
        let single_bottom = state_with(BLOCK_OAK_SLAB, &[("type", "bottom")]).unwrap();
        let single_top = state_with(BLOCK_OAK_SLAB, &[("type", "top")]).unwrap();
        let double = state_with(BLOCK_OAK_SLAB, &[("type", "double")]).unwrap();
        assert_eq!(slab, single_bottom);
        assert_eq!(state_light_filter(single_bottom), 0);
        assert_eq!(state_light_filter(single_top), 0);
        assert_eq!(state_light_filter(double), 15);
        assert!(light_props_differ(single_bottom, double));
        assert!(!light_props_differ(single_bottom, single_top));

        for layer in 1..=8u8 {
            let l = layer.to_string();
            let state = state_with(BLOCK_SNOW, &[("layers", &l)]).unwrap();
            let expected = if layer == 8 { 15 } else { 0 };
            assert_eq!(state_light_filter(state), expected, "snow layers={layer}");
        }
        // Une autre dalle (pierre) suit la même règle.
        let stone_slab = crate::minecraft_data::id_by_name("stone_slab").unwrap();
        assert_eq!(
            state_light_filter(state_with(stone_slab, &[("type", "double")]).unwrap()),
            15
        );
        assert_eq!(
            state_light_filter(state_with(stone_slab, &[("type", "bottom")]).unwrap()),
            0
        );

        // Propagation réelle : un plafond complet de dalles doubles bloque le
        // ciel dans tout le chunk, un plafond de dalles simples le laisse
        // passer (deux chunks séparés pour éviter la diffusion latérale).
        let ceiling_test = |state: u16, seed: u32| -> u8 {
            let mut world = World::with_seed(seed);
            let arc = empty_chunk(&mut world, 0, 0);
            {
                let mut chunk = arc.lock().unwrap();
                for x in 0..16 {
                    for z in 0..16 {
                        chunk.set_state(x, 100, z, state);
                    }
                }
            }
            world.flush_light();
            let light = arc.lock().unwrap().sky_light(3, 99, 8);
            light
        };
        assert_eq!(ceiling_test(double, 12), 0, "dalle double : ciel bloqué");
        assert_eq!(
            ceiling_test(single_bottom, 14),
            15,
            "dalle simple : le ciel traverse"
        );
        let snow8 = state_with(BLOCK_SNOW, &[("layers", "8")]).unwrap();
        let snow7 = state_with(BLOCK_SNOW, &[("layers", "7")]).unwrap();
        assert_eq!(ceiling_test(snow8, 13), 0, "neige 8 couches bloquante");
        assert_eq!(ceiling_test(snow7, 15), 15, "neige 7 couches ouverte");
    }

    /// Propagation réelle des émissions par état : bougie allumée à 3, bloc
    /// `light` level=5 à 5, changement d'état allumé/éteint incrémental.
    #[test]
    fn propagation_et_mise_a_jour_des_emissions_par_etat() {
        data();
        use crate::world::block::{default_state, state_with};
        let candle = crate::minecraft_data::id_by_name("candle").unwrap();
        let light = crate::minecraft_data::id_by_name("light").unwrap();
        let campfire = crate::minecraft_data::id_by_name("campfire").unwrap();

        let lit_candle = state_with(candle, &[("lit", "true"), ("candles", "1")]).unwrap();
        let unlit_candle = state_with(candle, &[("lit", "false"), ("candles", "1")]).unwrap();
        assert!(light_props_differ(lit_candle, unlit_candle));

        let mut world = World::with_seed(11);
        let arc = empty_chunk(&mut world, 0, 0);
        world.set_state_world(4, 50, 8, lit_candle);
        world.set_state_world(8, 50, 8, state_with(light, &[("level", "5")]).unwrap());
        world.set_state_world(12, 50, 12, state_with(campfire, &[("lit", "false")]).unwrap());
        world.flush_light();
        {
            let chunk = arc.lock().unwrap();
            assert_eq!(chunk.block_light(4, 50, 8), 3, "bougie allumée");
            assert_eq!(chunk.block_light(3, 50, 8), 2);
            assert_eq!(chunk.block_light(1, 50, 8), 0);
            assert_eq!(chunk.block_light(8, 50, 8), 5, "bloc light level=5");
            assert_eq!(chunk.block_light(9, 50, 8), 4);
            assert_eq!(chunk.block_light(12, 50, 12), 0, "feu de camp éteint");
        }

        // Éteindre la bougie par mise à jour incrémentale retire sa lumière
        // (il ne reste à x=4 que la traîne du bloc `light` à 4 blocs : 5−4=1).
        world.set_state_world(4, 50, 8, unlit_candle);
        {
            let chunk = arc.lock().unwrap();
            assert_eq!(chunk.block_light(4, 50, 8), 1);
            assert_eq!(chunk.block_light(3, 50, 8), 0);
        }
        // Le bloc `light` peut changer de niveau en place.
        world.set_state_world(8, 50, 8, default_state(light));
        {
            let chunk = arc.lock().unwrap();
            assert_eq!(chunk.block_light(8, 50, 8), 15);
            assert_eq!(chunk.block_light(9, 50, 8), 14);
        }
    }

    /// Pose/casse **incrémentale** d'une torche (sans recalcul complet) :
    /// la source s'allume puis s'éteint, avec la bonne propagation.
    #[test]
    fn pose_et_casse_de_torche_mise_a_jour_incrementale() {
        data();
        let mut world = World::with_seed(4);
        let arc = empty_chunk(&mut world, 0, 0);
        world.flush_light();
        assert_eq!(arc.lock().unwrap().block_light(8, 50, 8), 0);

        // Pose : émission 14 + diffusion immédiate (aucun flush).
        world.set_block_world(8, 50, 8, BLOCK_TORCH);
        {
            let chunk = arc.lock().unwrap();
            assert!(chunk.light_init(), "le chunk reste initialisé");
            assert_eq!(chunk.block_light(8, 50, 8), 14);
            assert_eq!(chunk.block_light(8 + 5, 50, 8), 9);
            assert_eq!(chunk.block_light(8 + 14, 50, 8), 0);
        }
        assert_eq!(
            world.light_pending_chunks(),
            Vec::new(),
            "pas de recalcul en attente"
        );

        // Casse : la lumière dérivée est retirée (le ciel reste).
        world.set_block_world(8, 50, 8, BLOCK_AIR);
        {
            let chunk = arc.lock().unwrap();
            assert_eq!(chunk.block_light(8, 50, 8), 0);
            assert_eq!(chunk.block_light(8 + 5, 50, 8), 0);
            assert_eq!(chunk.sky_light(8, 50, 8), 15, "plein ciel retrouvé");
        }
    }

    /// Les tampons de l'édition incrémentale sont rendus au pool
    /// thread-local vides (aucun état résiduel d'un monde/édition à l'autre) et
    /// conservent leur capacité d'un appel à l'autre.
    #[test]
    fn edition_incrementale_recycle_les_tampons() {
        data();
        let mut world = World::with_seed(41);
        empty_chunk(&mut world, 0, 0);
        world.flush_light();
        world.set_block_world(8, 50, 8, BLOCK_TORCH);
        world.set_block_world(8, 50, 8, BLOCK_AIR);
        // Édition de colonne de ciel : exerce `decreases`/`sky_seeds` et le
        // retrait BFS.
        {
            use crate::world::block::default_state;
            use crate::world::chunk::BLOCK_STONE;
            world.set_block_world(4, 64, 4, default_state(BLOCK_STONE));
            world.set_block_world(4, 64, 4, BLOCK_AIR);
        }
        LIGHT_SCRATCH.with(|cell| {
            let s = cell.borrow();
            assert!(s.touched.is_empty(), "chunks touchés rendus vides");
            assert!(s.touched_out.is_empty(), "sortie vidée");
            assert!(s.queue.is_empty());
            assert!(s.local.is_empty());
            assert!(s.boundary.is_empty());
            assert!(s.increases.is_empty());
            assert!(s.decreases.is_empty());
            assert!(s.sky_seeds.is_empty());
            assert!(s.pull_seeds.is_empty());
            assert!(s.queue.capacity() > 0, "capacité de file conservée");
            assert!(s.local.capacity() > 0, "capacité locale conservée");
            assert!(s.boundary.capacity() > 0, "capacité de bordure conservée");
        });
    }

    /// Le flush complet rend ses tampons (palette, graines, file BFS) au pool
    /// thread-local, vides, et les réutilise au flush suivant sans croissance
    /// du pool.
    #[test]
    fn flush_complet_recycle_les_tampons() {
        data();
        FOCUS_BUFFER_POOL.with(|pool| pool.borrow_mut().clear());
        let mut world = World::with_seed(42);
        empty_chunk(&mut world, 0, 0);
        empty_chunk(&mut world, 1, 0);
        world.flush_light();
        let first_len = FOCUS_BUFFER_POOL.with(|pool| {
            let pool = pool.borrow();
            assert!(pool.len() >= 2, "tampons des 2 chunks rendus au pool");
            for b in pool.iter() {
                assert!(b.palette.is_empty());
                assert!(b.emitted.is_empty());
                assert!(b.writes.is_empty());
                assert!(b.sky_seeds.is_empty());
                assert!(b.block_seeds.is_empty());
                assert!(b.pull_sky.is_empty());
                assert!(b.pull_block.is_empty());
                assert!(b.queue.is_empty());
            }
            assert!(
                pool.iter().any(|b| b.sky_seeds.capacity() > 0),
                "capacité des graines ciel conservée"
            );
            pool.len()
        });
        // Second flush : mêmes tampons réutilisés, pool borné.
        {
            let arc = world.get_chunk(0, 0).unwrap();
            let mut chunk = arc.lock().unwrap();
            chunk.reset_light();
            chunk.mark_light_stale();
        }
        world.flush_light();
        let second_len = FOCUS_BUFFER_POOL.with(|pool| pool.borrow().len());
        assert!(second_len <= first_len.max(FOCUS_BUFFER_POOL_CAP));
        assert!(second_len <= FOCUS_BUFFER_POOL_CAP);
        FOCUS_BUFFER_POOL.with(|pool| pool.borrow_mut().clear());
    }

    /// Édition de la **colonne de ciel** : poser un bloc occultant éteint la
    /// colonne en dessous (diffusion comprise), le retirer la rallume.
    #[test]
    fn colonne_de_ciel_pose_et_casse() {
        data();
        let mut world = World::with_seed(5);
        let arc = empty_chunk(&mut world, 0, 0);
        world.flush_light();
        {
            let chunk = arc.lock().unwrap();
            assert_eq!(chunk.sky_light(8, 100, 8), 15);
            assert_eq!(chunk.sky_light(8, 0, 8), 15);
        }
        // Dalle **pleine** (recalcul complet) : la colonne s'arrête, tout le
        // dessous s'éteint (un seul bloc ne suffirait pas : la lumière
        // contourne par diffusion horizontale).
        {
            let mut chunk = arc.lock().unwrap();
            for x in 0..CHUNK_SIZE_X {
                for z in 0..CHUNK_SIZE_Z {
                    chunk.set_block(x, 100, z, BLOCK_STONE);
                }
            }
        }
        world.flush_light();
        {
            let chunk = arc.lock().unwrap();
            assert_eq!(chunk.sky_light(8, 100, 8), 0);
            assert_eq!(chunk.sky_light(8, 99, 8), 0);
            assert_eq!(chunk.sky_light(8, 0, 8), 0);
            assert_eq!(
                chunk.sky_light(8, 101, 8),
                15,
                "au-dessus : toujours ouvert"
            );
        }
        // Casse **d'un bloc** (mise à jour incrémentale) : la colonne du trou
        // est rétablie jusqu'en bas.
        world.set_block_world(8, 100, 8, BLOCK_AIR);
        {
            let chunk = arc.lock().unwrap();
            assert_eq!(chunk.sky_light(8, 100, 8), 15);
            assert_eq!(chunk.sky_light(8, 99, 8), 15);
            assert_eq!(chunk.sky_light(8, 0, 8), 15);
        }
    }

    /// Le skylight **traverse** un bloc de verre posé dans une colonne ouverte
    /// (filtre 0) et s'atténue sous l'eau (filtre 1).
    #[test]
    fn skylight_verre_et_eau() {
        data();
        use crate::world::chunk::BLOCK_WATER;
        let mut world = World::with_seed(6);
        let arc = empty_chunk(&mut world, 0, 0);
        {
            let mut chunk = arc.lock().unwrap();
            for x in 0..CHUNK_SIZE_X {
                for z in 0..CHUNK_SIZE_Z {
                    chunk.set_block(x, 100, z, BLOCK_STONE);
                }
            }
            // Puits : verre en (2, 100, 2), eau en (4, 100, 4) et (4, 99, 4).
            chunk.set_block(2, 100, 2, BLOCK_GLASS);
            chunk.set_block(4, 100, 4, BLOCK_WATER);
            chunk.set_block(4, 99, 4, BLOCK_WATER);
        }
        world.flush_light();
        let chunk = arc.lock().unwrap();
        assert_eq!(chunk.sky_light(2, 100, 2), 15, "verre : colonne intacte");
        assert_eq!(chunk.sky_light(2, 99, 2), 15);
        assert_eq!(chunk.sky_light(4, 100, 4), 14, "eau : atténuation 1");
        assert_eq!(chunk.sky_light(4, 99, 4), 13);
    }

    /// Le Nether (pas de skylight) : aucune lumière de ciel, blocklight intact.
    #[test]
    fn dimension_sans_skylight() {
        data();
        use crate::world::gen::dimension::Dimension;
        let mut world = World::with_seed_and_dimension(7, Dimension::Nether);
        let arc = empty_chunk(&mut world, 0, 0);
        world.flush_light();
        {
            let mut chunk = arc.lock().unwrap();
            chunk.set_block(8, 60, 8, BLOCK_TORCH);
        }
        world.flush_light();
        let chunk = arc.lock().unwrap();
        assert_eq!(
            chunk.sky_light(8, 61, 8),
            0,
            "the_nether : has_skylight = false"
        );
        assert_eq!(chunk.block_light(8, 60, 8), 14);
        assert_eq!(chunk.block_light(9, 60, 8), 13);
    }

    /// Diffusion **inter-chunks** : une torche en bordure de chunk éclaire le
    /// chunk voisin (bordures de lumière + push du BFS).
    #[test]
    fn blocklight_inter_chunks() {
        data();
        let mut world = World::with_seed(8);
        let a = empty_chunk(&mut world, 0, 0);
        let b = empty_chunk(&mut world, 1, 0);
        world.flush_light();
        // Torche à x=15 du chunk A (voisine de x=0 du chunk B).
        world.set_block_world(15, 50, 8, BLOCK_TORCH);
        {
            let ca = a.lock().unwrap();
            let cb = b.lock().unwrap();
            assert_eq!(ca.block_light(15, 50, 8), 14);
            assert_eq!(cb.block_light(0, 50, 8), 13, "le voisin reçoit 13");
            assert_eq!(cb.block_light(5, 50, 8), 8);
            assert_eq!(cb.block_light(0, 50, 8 + 13), 0);
        }
        // Casse : la lumière du voisin est retirée aussi.
        world.set_block_world(15, 50, 8, BLOCK_AIR);
        {
            let cb = b.lock().unwrap();
            assert_eq!(cb.block_light(0, 50, 8), 0);
            assert_eq!(cb.block_light(5, 50, 8), 0);
        }
    }

    /// Un chunk neuf (lumière provisoire plein ciel) est bien recalculé :
    /// `light_pending_chunks` le liste tant que `flush_light` n'a pas tourné.
    #[test]
    fn flush_light_initialise_les_chunks_neufs() {
        data();
        let mut world = World::with_seed(9);
        let arc = empty_chunk(&mut world, 0, 0);
        {
            let mut chunk = arc.lock().unwrap();
            for x in 0..CHUNK_SIZE_X {
                for z in 0..CHUNK_SIZE_Z {
                    for y in 0..80 {
                        chunk.set_block(x, y, z, BLOCK_STONE);
                    }
                }
            }
        }
        assert_eq!(world.light_pending_chunks(), vec![(0, 0)]);
        assert_eq!(world.flush_light(), 1);
        assert!(world.light_pending_chunks().is_empty());
        let chunk = arc.lock().unwrap();
        assert!(chunk.light_init());
        assert_eq!(chunk.sky_light(8, 79, 8), 0, "sous 80 blocs de pierre");
        assert_eq!(chunk.sky_light(8, 80, 8), 15);
    }

    /// Une écriture directe (`Chunk::set_state`, worldgen/décoration) marque le
    /// chunk `light_stale` → recalcul complet au flush suivant.
    #[test]
    fn ecriture_directe_marque_stale() {
        data();
        let mut world = World::with_seed(10);
        let arc = empty_chunk(&mut world, 0, 0);
        world.flush_light();
        assert!(world.light_pending_chunks().is_empty());
        // Écriture directe : pose d'un plafond (le chunk n'est plus à jour).
        {
            let mut chunk = arc.lock().unwrap();
            for x in 0..CHUNK_SIZE_X {
                for z in 0..CHUNK_SIZE_Z {
                    chunk.set_block(x, 100, z, BLOCK_STONE);
                }
            }
            assert!(chunk.light_stale());
        }
        assert_eq!(world.light_pending_chunks(), vec![(0, 0)]);
        world.flush_light();
        let chunk = arc.lock().unwrap();
        assert!(!chunk.light_stale());
        assert_eq!(chunk.sky_light(8, 99, 8), 0);
        // Une écriture **sans** effet sur la lumière ne marque pas stale.
        drop(chunk);
        world.flush_light();
        let water =
            crate::world::block::state_with(crate::world::chunk::BLOCK_WATER, &[("level", "3")])
                .unwrap();
        let water2 =
            crate::world::block::state_with(crate::world::chunk::BLOCK_WATER, &[("level", "5")])
                .unwrap();
        // L'air → eau change le filtre : stale, puis recalcul complet.
        {
            let mut chunk = arc.lock().unwrap();
            chunk.set_state(8, 200, 8, water);
        }
        world.flush_light();
        {
            let mut chunk = arc.lock().unwrap();
            chunk.set_state(8, 200, 8, water2);
            assert!(
                !chunk.light_stale(),
                "deux états d'eau : même filtre/émission"
            );
        }
    }

    /// **Deux passes parallèles** : une torche dans un chunk voisin, les deux
    /// chunks étant recalculés dans le même flush, éclaire bien le premier
    /// (la passe 1 voit le voisin remis à zéro, la passe 2 récupère sa lumière).
    #[test]
    fn flush_parallele_propage_entre_chunks() {
        data();
        let mut world = World::with_seed(11);
        let a = empty_chunk(&mut world, 0, 0);
        let b = empty_chunk(&mut world, 1, 0);
        {
            let mut cb = b.lock().unwrap();
            cb.set_block(0, 50, 8, BLOCK_TORCH); // x monde 16, bord de B
        }
        world.flush_light();
        {
            let ca = a.lock().unwrap();
            assert_eq!(ca.block_light(15, 50, 8), 13, "voisin immédiat");
            assert_eq!(ca.block_light(10, 50, 8), 8, "propagation dans A");
            assert_eq!(ca.block_light(0, 50, 8), 0, "portée 14");
        }
        assert!(world.light_pending_chunks().is_empty());
    }

    /// Une source allumée **en bordure** d'un chunk recalculé (fourneau
    /// `lit=true` posé par écriture directe, sans passer par l'édition
    /// incrémentale) propage son blocklight dans l'intérieur du chunk voisin
    /// déjà chargé : la seconde passe inclut le voisin qui a reçu l'écriture.
    #[test]
    fn recalcul_bordure_eclaire_le_voisin_charge() {
        data();
        use crate::world::block::state_with;
        let mut world = World::with_seed(21);
        let a = empty_chunk(&mut world, 0, 0);
        let b = empty_chunk(&mut world, 1, 0);
        world.flush_light();
        // Écriture directe dans B à x local 0 (monde 16), juste à côté de A.
        let lit = state_with(BLOCK_FURNACE, &[("lit", "true")]).unwrap();
        {
            let mut cb = b.lock().unwrap();
            cb.set_state(0, 50, 8, lit);
        }
        world.flush_light();
        {
            let ca = a.lock().unwrap();
            assert_eq!(ca.block_light(15, 50, 8), 12, "bordure de A éclairée");
            assert_eq!(ca.block_light(10, 50, 8), 7, "propagation dans A");
            assert_eq!(ca.block_light(5, 50, 8), 2);
            assert_eq!(ca.block_light(0, 50, 8), 0);
        }
        {
            let cb = b.lock().unwrap();
            assert_eq!(cb.block_light(0, 50, 8), 13, "émission du fourneau");
            assert_eq!(cb.block_light(1, 50, 8), 12);
        }
        // Casse directe : le fourneau redevient éteint, stale → recalcul de B
        // qui doit retirer la lumière du voisin (écriture de bordure à 0).
        {
            let mut cb = b.lock().unwrap();
            cb.set_state(0, 50, 8, crate::world::block::default_state(BLOCK_FURNACE));
        }
        world.flush_light();
        assert_eq!(a.lock().unwrap().block_light(15, 50, 8), 0);
        assert_eq!(a.lock().unwrap().block_light(10, 50, 8), 0);
        assert!(world.light_pending_chunks().is_empty());
    }

    /// Cache `light.bin` : la lumière calculée est restaurée sans BFS au flush
    /// suivant (chunk remis à zéro + `light_stale`), et le cache est consommé.
    #[test]
    fn cache_light_restaure_sans_recalcul() {
        data();
        let mut world = World::with_seed(12);
        let arc = empty_chunk(&mut world, 0, 0);
        {
            let mut chunk = arc.lock().unwrap();
            for x in 0..CHUNK_SIZE_X {
                for z in 0..CHUNK_SIZE_Z {
                    chunk.set_block(x, 100, z, BLOCK_STONE);
                }
            }
            chunk.set_block(8, 100, 8, BLOCK_AIR); // trou → diffusion sous plafond
        }
        world.flush_light();
        let expected = arc.lock().unwrap().light_slice().to_vec();

        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let base =
            std::env::temp_dir().join(format!("mc_light_cache_{}_{nanos}", std::process::id()));
        let fp = crate::saves::light_cache_fingerprint(12, 0, true, world.dimension, &[]);
        let mut writer = crate::saves::LightCacheWriter::new(fp);
        writer.add((0, 0), &expected);
        writer.write_at(&base).unwrap();
        let cache = crate::saves::load_light_cache_at(&base, fp).expect("cache valide");
        assert_eq!(cache.chunk((0, 0)).unwrap(), expected);

        // Chunk sali artificiellement : seul le cache peut retrouver la lumière.
        {
            let mut chunk = arc.lock().unwrap();
            chunk.reset_light();
            chunk.mark_light_stale();
        }
        install_light_cache(cache);
        world.flush_light();
        {
            let chunk = arc.lock().unwrap();
            assert_eq!(chunk.light_slice(), &expected[..]);
            assert!(chunk.light_init());
            assert!(!chunk.light_stale());
        }
        assert!(world.light_pending_chunks().is_empty());
        let _ = std::fs::remove_dir_all(&base);
    }

    /// **Budget de lumière** : le flush chaud ne traite qu'un nombre borné de
    /// chunks par appel, sans jamais laisser un chunk à moitié éclairé. Le
    /// reliquat reste dans `light_pending` et progresse aux appels suivants
    /// jusqu'à l'état identique au flush complet.
    #[test]
    fn light_flush_budget_finishes_progressively() {
        data();
        let mut world = World::with_seed(40);
        let mut arcs = Vec::new();
        for cx in 0..6 {
            arcs.push(empty_chunk(&mut world, cx, 0));
        }
        world.set_light_flush_budget(Some(2), None);

        let first = world.flush_light_tracked();
        assert_eq!(first, 2, "deux chunks maximum par appel");
        assert!(world.light_dirty, "du travail reste en attente");
        assert!(!world.light_pending.is_empty());
        let initialized = arcs
            .iter()
            .filter(|arc| arc.lock().unwrap().light_init())
            .count();
        assert_eq!(initialized, 2, "les autres ne sont pas à moitié éclairés");

        // Les appels suivants progressent et finissent par tout éclairer.
        let mut total = first;
        for _ in 0..8 {
            total += world.flush_light_tracked();
        }
        assert_eq!(total, arcs.len(), "chaque chunk est éclairé une seule fois");
        assert!(!world.light_dirty);
        assert!(world.light_pending.is_empty());
        assert!(world.light_pending_chunks().is_empty());
        for arc in &arcs {
            assert!(arc.lock().unwrap().light_init());
        }
    }

    /// Budget **temps** : même avec un budget nul, le premier lot est toujours
    /// traité (progression garantie) puis l'appel rend la main. Le reliquat est
    /// éclairé sans perte.
    #[test]
    fn light_flush_time_budget_makes_progress() {
        data();
        let mut world = World::with_seed(41);
        for cx in 0..6 {
            empty_chunk(&mut world, cx, 0);
        }
        world.set_light_flush_budget(None, Some(0.0));

        let first = world.flush_light_tracked();
        assert!(
            first >= LIGHT_FLUSH_BATCH,
            "le premier lot est toujours traité ({first})"
        );
        assert!(first < 6, "le budget temps arrête l'appel ({first})");
        let mut total = first;
        for _ in 0..8 {
            total += world.flush_light_tracked();
        }
        assert_eq!(total, 6);
        assert!(world.light_pending_chunks().is_empty());
    }

    /// `light_props_differ` via la table combinée donne exactement le calcul
    /// de référence (`state_light_filter`/`state_light_emission` séparés) sur
    /// tous les états du registre et des paires ciblées.
    #[test]
    fn light_props_differ_equivaut_au_calcul_direct() {
        data();
        let count = crate::world::block::state_count().max(1) as u16;
        let old_ref = |a: u16, b: u16| -> bool {
            a != b
                && (state_light_filter(a) != state_light_filter(b)
                    || state_light_emission(a) != state_light_emission(b))
        };
        // Tous les états contre l'air et leur état par défaut, plus un
        // balayage régulier de paires (couvre dalles, neige, bougies, feu…).
        let air = 0u16;
        for state in 0..count {
            assert_eq!(
                light_props_differ(air, state),
                old_ref(air, state),
                "paire (air, {state})"
            );
            assert_eq!(
                light_props_differ(state, state),
                false,
                "état identique {state}"
            );
        }
        let mut x = 0x1234_5678u32;
        for _ in 0..20_000 {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let a = (x >> 16) as u16 % count;
            let b = (x & 0xFFFF) as u16 % count;
            assert_eq!(light_props_differ(a, b), old_ref(a, b), "paire ({a}, {b})");
        }
        // Hors registre : repli identique.
        assert_eq!(light_props_differ(u16::MAX, u16::MAX), false);
        assert_eq!(
            light_props_differ(u16::MAX, air),
            old_ref(u16::MAX, air)
        );
    }

    /// Maison fermée 5×5×4 en plein jour : aucun skylight ne doit fuiter à
    /// l'intérieur (murs + toit + sol en pierre, filtre 15). Seul un trou dans
    /// le toit laisse entrer le ciel.
    #[test]
    fn maison_5x5x4_fermee_skylight_nul_a_l_interieur() {
        data();
        let mut world = World::with_seed(21);
        let arc = empty_chunk(&mut world, 0, 0);
        {
            let mut chunk = arc.lock().unwrap();
            // Coque extérieure x,z ∈ [5,9] : sol y=64, murs y=65..68, toit y=69.
            for x in 5..=9 {
                for z in 5..=9 {
                    chunk.set_block(x, 64, z, BLOCK_STONE);
                    chunk.set_block(x, 69, z, BLOCK_STONE);
                    if x == 5 || x == 9 || z == 5 || z == 9 {
                        for y in 65..=68 {
                            chunk.set_block(x, y, z, BLOCK_STONE);
                        }
                    }
                }
            }
        }
        world.flush_light();
        {
            let chunk = arc.lock().unwrap();
            assert_eq!(chunk.sky_light(7, 70, 7), 15, "ciel au-dessus du toit");
            assert_eq!(chunk.sky_light(15, 65, 15), 15, "air extérieur");
            for y in 65..=68 {
                for z in 6..=8 {
                    for x in 6..=8 {
                        assert_eq!(
                            chunk.sky_light(x, y, z),
                            0,
                            "intérieur ({x},{y},{z}) doit être sombre"
                        );
                    }
                }
            }
        }
        // Trou d'un bloc dans le toit : la colonne ouverte redescend à 15 et
        // la lumière diffuse latéralement avec une atténuation de 1/bloc
        // (mise à jour incrémentale de colonne de ciel).
        world.set_block_world(7, 69, 7, BLOCK_AIR);
        let chunk = arc.lock().unwrap();
        assert_eq!(chunk.sky_light(7, 68, 7), 15, "colonne sous le trou");
        assert_eq!(chunk.sky_light(6, 68, 7), 14, "diffusion atténuée");
        assert_eq!(chunk.sky_light(7, 68, 6), 14, "diffusion atténuée");
    }

    /// Torche dans une pièce fermée : éclairage bloc 14 qui décroît de 1 par
    /// bloc, sans aucun skylight ; la casse retire toute la lumière dérivée.
    #[test]
    fn piece_fermee_torche_eclaire_14_sans_skylight() {
        data();
        let mut world = World::with_seed(22);
        let arc = empty_chunk(&mut world, 0, 0);
        {
            let mut chunk = arc.lock().unwrap();
            for x in 5..=9 {
                for z in 5..=9 {
                    chunk.set_block(x, 64, z, BLOCK_STONE);
                    chunk.set_block(x, 69, z, BLOCK_STONE);
                    if x == 5 || x == 9 || z == 5 || z == 9 {
                        for y in 65..=68 {
                            chunk.set_block(x, y, z, BLOCK_STONE);
                        }
                    }
                }
            }
        }
        world.flush_light();
        {
            let chunk = arc.lock().unwrap();
            assert_eq!(chunk.sky_light(7, 65, 7), 0, "pièce sombre avant torche");
            assert_eq!(chunk.block_light(7, 65, 7), 0);
        }
        world.set_block_world(7, 65, 7, BLOCK_TORCH);
        {
            let chunk = arc.lock().unwrap();
            assert_eq!(chunk.block_light(7, 65, 7), 14, "torche = 14");
            assert_eq!(chunk.block_light(8, 65, 7), 13, "un bloc = 13");
            assert_eq!(chunk.block_light(7, 65, 8), 13, "un bloc = 13");
            assert_eq!(chunk.block_light(8, 65, 8), 12, "deux pas = 12");
            assert_eq!(chunk.sky_light(7, 65, 7), 0, "toujours aucun skylight");
        }
        world.set_block_world(7, 65, 7, BLOCK_AIR);
        {
            let chunk = arc.lock().unwrap();
            assert_eq!(chunk.block_light(7, 65, 7), 0, "torche retirée");
            assert_eq!(chunk.block_light(8, 65, 7), 0, "descendance retirée");
            assert_eq!(chunk.block_light(8, 65, 8), 0);
        }
    }

    /// Fourneau éteint → 0 ; allumé → 13 (Vanilla `litBlockEmission(13)`),
    /// propagation à 12 au voisin, extinction incrémentale → 0.
    #[test]
    fn fourneau_eteint_zero_allume_13_propagation() {
        data();
        use crate::world::block::state_with;
        let furnace = crate::minecraft_data::id_by_name("furnace").unwrap();
        let off = state_with(furnace, &[("lit", "false")]).unwrap();
        let on = state_with(furnace, &[("lit", "true")]).unwrap();
        assert_eq!(state_light_emission(off), 0);
        assert_eq!(state_light_emission(on), 13);

        let mut world = World::with_seed(23);
        let arc = empty_chunk(&mut world, 0, 0);
        // Source en x=2 : le rayon de 13 tient dans le chunk (0..15).
        world.set_state_world(2, 50, 8, off);
        world.flush_light();
        {
            let chunk = arc.lock().unwrap();
            assert_eq!(chunk.block_light(2, 50, 8), 0, "fourneau éteint");
            assert_eq!(chunk.block_light(3, 50, 8), 0);
        }
        world.set_state_world(2, 50, 8, on);
        {
            let chunk = arc.lock().unwrap();
            assert_eq!(chunk.block_light(2, 50, 8), 13, "fourneau allumé");
            assert_eq!(chunk.block_light(3, 50, 8), 12, "propagation");
            assert_eq!(chunk.block_light(14, 50, 8), 1, "fin du rayon 13");
            assert_eq!(chunk.block_light(15, 50, 8), 0, "hors rayon");
        }
        world.set_state_world(2, 50, 8, off);
        {
            let chunk = arc.lock().unwrap();
            assert_eq!(chunk.block_light(2, 50, 8), 0);
            assert_eq!(chunk.block_light(3, 50, 8), 0);
        }
    }

    /// Minerai de redstone éteint → 0, allumé → 9 ; lichen lumineux sans face
    /// → 0, avec une face → 7. Aucun autre bloc n'est allumé par la pose.
    #[test]
    fn minerai_redstone_et_lichen_sans_face_n_emettent_pas() {
        data();
        use crate::world::block::state_with;
        let id = |name: &str| crate::minecraft_data::id_by_name(name).expect(name);
        let ore_off = state_with(id("redstone_ore"), &[("lit", "false")]).unwrap();
        let ore_on = state_with(id("redstone_ore"), &[("lit", "true")]).unwrap();
        assert_eq!(state_light_emission(ore_off), 0);
        assert_eq!(state_light_emission(ore_on), 9);

        let lichen = id("glow_lichen");
        let no_faces = state_with(
            lichen,
            &[
                ("down", "false"),
                ("up", "false"),
                ("north", "false"),
                ("south", "false"),
                ("east", "false"),
                ("west", "false"),
            ],
        )
        .unwrap();
        let north = state_with(lichen, &[("north", "true")]).unwrap();
        assert_eq!(state_light_emission(no_faces), 0);
        assert_eq!(state_light_emission(north), 7);

        let mut world = World::with_seed(24);
        let arc = empty_chunk(&mut world, 0, 0);
        // Support plein au nord du lichen (face `north=true`) pour que les
        // neighbor updates ne le cassent pas ; hors du rayon de nos mesures.
        world.set_state_world(12, 50, 7, BLOCK_STONE);
        world.set_state_world(4, 50, 8, ore_off);
        world.set_state_world(12, 50, 8, no_faces);
        world.flush_light();
        {
            let chunk = arc.lock().unwrap();
            assert_eq!(chunk.block_light(4, 50, 8), 0, "minerai éteint");
            assert_eq!(chunk.block_light(5, 50, 8), 0);
            assert_eq!(chunk.block_light(12, 50, 8), 0, "lichen sans face");
            assert_eq!(chunk.block_light(13, 50, 8), 0);
        }
        world.set_state_world(4, 50, 8, ore_on);
        world.set_state_world(12, 50, 8, north);
        {
            let chunk = arc.lock().unwrap();
            assert_eq!(chunk.block_light(4, 50, 8), 9, "minerai allumé");
            assert_eq!(chunk.block_light(5, 50, 8), 8);
            assert_eq!(chunk.block_light(12, 50, 8), 7, "lichen face nord");
            assert_eq!(chunk.block_light(13, 50, 8), 6);
        }
        world.set_state_world(4, 50, 8, ore_off);
        world.set_state_world(12, 50, 8, no_faces);
        {
            let chunk = arc.lock().unwrap();
            assert_eq!(chunk.block_light(4, 50, 8), 0);
            assert_eq!(chunk.block_light(12, 50, 8), 0);
            assert_eq!(chunk.block_light(13, 50, 8), 0);
        }
    }

    /// `LevelRenderer.getLightColor` : seuls `magma_block` et les capteurs
    /// sculk `active` sont `emissiveRendering` (0xF000F0). Une torche ou un
    /// fourneau allumé gardent le skylight réel (nuit/grotte) et clampaient
    /// seulement leur composante bloc à leur émission : sinon une torche dans
    /// une grotte éclairait les blocs voisins comme en plein jour.
    #[test]
    fn light_color_respecte_emissive_rendering_et_le_skylight() {
        data();
        use crate::world::block::{default_state, state_with};
        let id = |name: &str| crate::minecraft_data::id_by_name(name).expect(name);
        let torch = default_state(id("torch"));
        let lit_furnace = state_with(BLOCK_FURNACE, &[("lit", "true")]).unwrap();
        let magma = default_state(id("magma_block"));
        let sensor = id("sculk_sensor");
        let active = state_with(sensor, &[("sculk_sensor_phase", "active")]).unwrap();
        let inactive = state_with(sensor, &[("sculk_sensor_phase", "inactive")]).unwrap();

        // Torche dans une grotte (sky = 0) : la composante ciel reste 0.
        assert_eq!(
            light_color_for(torch, pack_light(0, 14)),
            pack_light(0, 14)
        );
        // Lumière stockée sous l'émission (bordure non éclairée) : clamp bloc.
        assert_eq!(
            light_color_for(torch, pack_light(7, 3)),
            pack_light(7, 14)
        );
        assert_eq!(
            light_color_for(lit_furnace, pack_light(0, 0)),
            pack_light(0, 13)
        );
        // La nuit (sky = 4) n'est pas écrasée par le FULL_BRIGHT.
        assert_eq!(
            light_color_for(torch, pack_light(4, 12)),
            pack_light(4, 14)
        );
        // Bloc non émetteur : lumière inchangée.
        let stone = default_state(BLOCK_STONE);
        assert_eq!(
            light_color_for(stone, pack_light(9, 5)),
            pack_light(9, 5)
        );
        // `emissiveRendering` : magma toujours, capteur sculk actif seulement.
        assert_eq!(
            light_color_for(magma, pack_light(0, 3)),
            FULL_BRIGHT
        );
        assert_eq!(light_color_for(active, pack_light(0, 1)), FULL_BRIGHT);
        assert_eq!(
            light_color_for(inactive, pack_light(0, 1)),
            pack_light(0, 1)
        );
    }

    /// Toit continu sur **deux chunks** : le skylight 0 sous le toit ne fuite
    /// pas par la bordure ; un trou dans le chunk gauche diffuse latéralement
    /// au niveau 99 jusqu'au chunk voisin (atténuation 1/bloc), sans jamais
    /// traverser le toit.
    #[test]
    fn skylight_sous_toit_sur_deux_chunks_et_diffusion_de_bordure() {
        data();
        let mut world = World::with_seed(25);
        let left = empty_chunk(&mut world, 0, 0);
        let right = empty_chunk(&mut world, 1, 0);
        for arc in [&left, &right] {
            let mut chunk = arc.lock().unwrap();
            for x in 0..CHUNK_SIZE_X {
                for z in 0..CHUNK_SIZE_Z {
                    chunk.set_block(x, 100, z, BLOCK_STONE);
                }
            }
        }
        world.flush_light();
        {
            let l = left.lock().unwrap();
            let r = right.lock().unwrap();
            assert_eq!(l.sky_light(8, 101, 8), 15, "ciel au-dessus du toit");
            assert_eq!(l.sky_light(15, 99, 8), 0, "bord est du chunk gauche");
            assert_eq!(r.sky_light(0, 99, 8), 0, "bord ouest du chunk droit");
            assert_eq!(r.sky_light(8, 99, 8), 0, "intérieur du chunk droit");
        }
        // Trou au-dessus du chunk gauche : diffusion horizontale sous le toit
        // jusqu'au chunk droit (15 − distance).
        world.set_block_world(8, 100, 8, BLOCK_AIR);
        let l = left.lock().unwrap();
        let r = right.lock().unwrap();
        assert_eq!(l.sky_light(8, 99, 8), 15, "colonne sous le trou");
        assert_eq!(l.sky_light(15, 99, 8), 8, "bord gauche (15−7)");
        assert_eq!(r.sky_light(0, 99, 8), 7, "bord droit voisin (15−8)");
        assert_eq!(r.sky_light(15, 99, 8), 0, "hors du rayon de 15");
        assert_eq!(r.sky_light(0, 100, 8), 0, "le toit reste sombre");
    }

    /// **Mesure reproductible** (`#[ignore]`) : 1 000 000 de paires d'états
    /// pour `light_props_differ`, ancien chemin (4 lectures table/OnceLock) vs
    /// table combinée en une lecture. Lancer avec
    /// `cargo test --bin minecraft_rs --profile test bench_light_props_differ -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bench_light_props_differ() {
        data();
        let count = crate::world::block::state_count().max(1) as u16;
        let mut pairs = Vec::with_capacity(200_000);
        let mut x = 0x9E37_79B9u32;
        for _ in 0..200_000 {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let a = (x >> 16) as u16 % count;
            let b = (x & 0xFFFF) as u16 % count;
            pairs.push((a, b));
        }
        let old = |pairs: &[(u16, u16)]| -> usize {
            let mut acc = 0usize;
            for &(a, b) in pairs {
                if a != b
                    && (state_light_filter(a) != state_light_filter(b)
                        || state_light_emission(a) != state_light_emission(b))
                {
                    acc += 1;
                }
            }
            acc
        };
        let new = |pairs: &[(u16, u16)]| -> usize {
            let table = state_light_tables().unwrap();
            let mut acc = 0usize;
            for &(a, b) in pairs {
                if a != b {
                    if let (Some(&ea), Some(&eb)) =
                        (table.get(a as usize), table.get(b as usize))
                    {
                        if ea != eb {
                            acc += 1;
                        }
                    } else if state_light_filter(a) != state_light_filter(b)
                        || state_light_emission(a) != state_light_emission(b)
                    {
                        acc += 1;
                    }
                }
            }
            acc
        };
        // Échauffement + contrôle d'équivalence (les compteurs coïncident).
        assert_eq!(old(&pairs), new(&pairs));
        let mut best_old = f64::MAX;
        let mut best_new = f64::MAX;
        for _ in 0..3 {
            let t = std::time::Instant::now();
            let a = old(&pairs);
            best_old = best_old.min(t.elapsed().as_secs_f64() * 1000.0);
            let t = std::time::Instant::now();
            let b = new(&pairs);
            best_new = best_new.min(t.elapsed().as_secs_f64() * 1000.0);
            std::hint::black_box((a, b));
        }
        eprintln!(
            "[MEASURE] light_props_differ 200 000 paires : ancien {best_old:.3} ms → table combinée {best_new:.3} ms (×{:.2})",
            best_old / best_new.max(1e-9)
        );
    }

    /// **Mesure reproductible** (`#[ignore]` : dépend de la machine) du coût
    /// d'une édition incrémentale de lumière : allumage/extinction répétés
    /// d'une torche au centre d'une région 3×3 de chunks déjà éclairés
    /// (diffusion du blocklight sur les 4 voisins). Lancer avec
    /// `cargo test --bin minecraft_rs --profile test bench_incremental_torch_toggle -- --ignored --nocapture`.
    #[test]
    #[ignore = "mesure manuelle"]
    fn bench_incremental_torch_toggle() {
        use crate::world::block::default_state;
        use crate::world::chunk::BLOCK_TORCH;
        use std::time::Instant;
        data();
        let mut world = World::with_seed(77);
        for cx in -1..=1 {
            for cz in -1..=1 {
                empty_chunk(&mut world, cx, cz);
            }
        }
        world.flush_light();
        let torch = default_state(BLOCK_TORCH);
        let (x, y, z) = (8, 100, 8);
        // Échauffement (premier parcours du cache, allocation des files).
        world.set_state_world_no_update(x, y, z, torch);
        world.set_state_world_no_update(x, y, z, BLOCK_AIR);
        let rounds = 500;
        // Meilleur de 5 passes : la machine est partagée, la médiane d'un
        // seul passage varie trop pour comparer avant/après.
        let mut best = std::time::Duration::MAX;
        for _ in 0..5 {
            let start = Instant::now();
            for _ in 0..rounds {
                assert!(world.set_state_world_no_update(x, y, z, torch));
                assert!(world.set_state_world_no_update(x, y, z, BLOCK_AIR));
            }
            best = best.min(start.elapsed());
        }
        // Vérifie que l'état final est bien sans lumière résiduelle.
        let chunk = world.get_chunk(0, 0).unwrap();
        let chunk = chunk.lock().unwrap();
        assert_eq!(chunk.block_light(8, 100, 8), 0);
        eprintln!(
            "[MEASURE] édition lumière incrémentale : {} allers-retours torche en {:?} ({:.3} ms/aller-retour)",
            rounds,
            best,
            best.as_secs_f64() * 1000.0 / rounds as f64
        );
    }

    /// **Mesure reproductible** (`#[ignore]` : dépend de la machine) du coût
    /// d'une édition de bloc modifiant une **colonne de ciel** (pose puis
    /// casse d'un bloc de pierre dans une colonne ouverte, cas le plus fréquent
    /// en construction) sur une région 3×3 déjà éclairée. Lancer avec
    /// `cargo test --bin minecraft_rs --profile test bench_incremental_sky_edit -- --ignored --nocapture`.
    #[test]
    #[ignore = "mesure manuelle"]
    fn bench_incremental_sky_edit() {
        use crate::world::block::default_state;
        use crate::world::chunk::BLOCK_STONE;
        use std::time::Instant;
        data();
        let mut world = World::with_seed(78);
        for cx in -1..=1 {
            for cz in -1..=1 {
                empty_chunk(&mut world, cx, cz);
            }
        }
        world.flush_light();
        let stone = default_state(BLOCK_STONE);
        let (x, y, z) = (8, 64, 8);
        // Échauffement.
        world.set_state_world_no_update(x, y, z, stone);
        world.set_state_world_no_update(x, y, z, BLOCK_AIR);
        let rounds = 500;
        let mut best = std::time::Duration::MAX;
        for _ in 0..5 {
            let start = Instant::now();
            for _ in 0..rounds {
                assert!(world.set_state_world_no_update(x, y, z, stone));
                assert!(world.set_state_world_no_update(x, y, z, BLOCK_AIR));
            }
            best = best.min(start.elapsed());
        }
        let chunk = world.get_chunk(0, 0).unwrap();
        let chunk = chunk.lock().unwrap();
        assert_eq!(chunk.sky_light(8, 63, 8), 15, "colonne rétablie");
        assert_eq!(chunk.sky_light(8, 100, 8), 15);
        eprintln!(
            "[MEASURE] édition lumière incrémentale : {} allers-retours colonne de ciel en {:?} ({:.3} ms/aller-retour)",
            rounds,
            best,
            best.as_secs_f64() * 1000.0 / rounds as f64
        );
    }
    /// **Mesure reproductible** (`#[ignore]` : dépend de la machine) du coût
    /// d'un flush complet de lumière sur une région 8×8 (64 chunks) : prépare
    /// les grilles autonomes (palette, bordures), calcule les BFS en parallèle
    /// puis applique. Lancer avec
    /// `cargo test --bin minecraft_rs --profile test bench_light_flush_chunks -- --ignored --nocapture`.
    #[test]
    #[ignore = "mesure manuelle"]
    fn bench_light_flush_chunks() {
        use crate::world::chunk::{BLOCK_DIRT, BLOCK_GRASS_BLOCK, BLOCK_STONE};
        use std::time::Instant;
        data();
        let mut world = World::with_seed(79);
        let mut arcs = Vec::new();
        for cx in 0..8 {
            for cz in 0..8 {
                let arc = empty_chunk(&mut world, cx, cz);
                {
                    let mut chunk = arc.lock().unwrap();
                    for x in 0..CHUNK_SIZE_X {
                        for z in 0..CHUNK_SIZE_Z {
                            chunk.set_block(x, 60, z, BLOCK_STONE);
                            chunk.set_block(x, 61, z, BLOCK_STONE);
                            chunk.set_block(x, 62, z, BLOCK_DIRT);
                            chunk.set_block(x, 63, z, BLOCK_GRASS_BLOCK);
                            if (x + z) % 7 == 0 {
                                chunk.set_block(x, 63, z, BLOCK_AIR);
                            }
                        }
                    }
                }
                arcs.push(arc);
            }
        }
        world.flush_light();
        // Échauffement des tables d'états.
        for arc in &arcs {
            let mut c = arc.lock().unwrap();
            c.reset_light();
            c.mark_light_stale();
        }
        world.flush_light();
        let rounds = 5usize;
        let mut best = std::time::Duration::MAX;
        for _ in 0..rounds {
            for arc in &arcs {
                let mut c = arc.lock().unwrap();
                c.reset_light();
                c.mark_light_stale();
            }
            let t = Instant::now();
            world.flush_light();
            best = best.min(t.elapsed());
        }
        eprintln!(
            "[MEASURE] flush lumière 64 chunks : meilleur {:?} ({:.3} ms/chunk)",
            best,
            best.as_secs_f64() * 1000.0 / arcs.len() as f64
        );
    }

    /// Les raccourcis binaires (`>> 4`, `& 15`) du BFS de lumière restent
    /// équivalents à `div_euclid`/`rem_euclid` pour toutes les coordonnées,
    /// y compris négatives.
    #[test]
    fn cles_et_coordonnees_locales_binaires_equivalentes() {
        for x in -64i32..=64 {
            for z in -64i32..=64 {
                let key = chunk_key_of(x, z);
                assert_eq!(
                    key,
                    (
                        x.div_euclid(CHUNK_SIZE_X as i32),
                        z.div_euclid(CHUNK_SIZE_Z as i32)
                    )
                );
                let local = local_coords(x, z);
                assert_eq!(
                    local,
                    (
                        x.rem_euclid(CHUNK_SIZE_X as i32) as usize,
                        z.rem_euclid(CHUNK_SIZE_Z as i32) as usize
                    )
                );
            }
        }
    }
}
