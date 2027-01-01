// world/mesher/biome_color.rs - Couleurs de biome Vanilla 1.20.1 (herbe,
// feuillage, eau) pour la teinte du maillage.
//
// Port fidèle de :
//   - `net.minecraft.world.level.GrassColor` / `FoliageColor` : tables 256×256
//     `assets/minecraft/textures/colormap/{grass,foliage}.png` — les mêmes
//     fichiers que le client Vanilla, chargés une fois (`setColorMap`) ;
//   - `Biome.getGrassColor(x, z)` / `getFoliageColor()` / `getWaterColor()` :
//     override explicite des JSON (`effects.grass_color`, `effects.foliage_color`,
//     `effects.water_color`) sinon table colormap (température/downfall clampés) ;
//   - `BiomeSpecialEffects.GrassColorModifier` : `dark_forest` et `swamp`,
//     ce dernier utilisant `Biome.BIOME_INFO_NOISE` (graine 2345, déjà porté
//     par `gen::biome`) — comme `Biome.getGrassColor` applique le modificateur
//     **après** l'override.
//   - `BiomeColors` / `BlockColors.createDefault()` : groupes de blocs teintés
//     (bloc d'herbe : dessus seulement dans ce moteur, herbe haute/fougères,
//     feuilles, lianes, eau). Les feuilles de sapin/bouleau et le nénuphar sont
//     des constantes Vanilla (`FoliageColor.getEvergreenColor`…), sans biome.
//
// Les couleurs sont stockées en `[0, 1]` (`#RRGGBB / 255`), comme le reste du
// moteur : le vertex shader multiplie directement la texture par cette teinte.
// La quantification `Unorm8 × TINT_SCALE` introduit une erreur ≤ ~0.003.
//
// Biomes des chunks importés :
//   - un chunk portant `JavaChunkData` lit sa **palette Anvil** (section de la
//     surface, quart 4×4×4) au lieu de la génération procédurale : les teintes
//     correspondent au monde Java d'origine, même si la graine du moteur ne
//     reproduit pas ses biomes ;
//   - l'import normalise toutes les dimensions sur `y Java + 64`, donc
//     `y Java = local_y - 64` (cf. `ChunkBiomeTints::java_biome`) ;
//   - `JavaChunkData` ne conserve pas les `Y` bruts des sections : la base est
//     déduite du nombre de sections (24 → -4 Overworld, 16 → 0 Nether/End),
//     l'ancien `i - 4` restant le repli pour les tailles non standard.
//
// Mélange des biomes (`Options.biomeBlendRadius`, 0..7, défaut 2) : port de
// `ClientLevel.calculateBlockTint` (moyenne **uniforme** des (2r+1)² colonnes
// de la grille `Cursor3D`, division entière par canal par (2r+1)² ; rayon 0 =
// biome de la colonne). En 1.20.1 il n'y a **pas** de pondération triangulaire
// ni de poids par distance : c'est le Cursor3D qui parcourt le carré. Le rayon
// est publié par `set_biome_blend_radius` (branché sur `Opt::BiomeBlend` dans
// `App::apply_options`, avec remesh des sections comme
// `levelRenderer.allChanged()`).
//
// Mélange des chunks importés de Java : les sections de biomes Anvil des 3×3
// chunks voisins sont partagées par `Arc` (`JavaBiomeNeighborhood`, cf.
// `Chunk::java_biome_sections` et `World::java_biome_neighborhood`) ; le
// mesher fusionne donc les palettes Java voisines exactement comme le client
// Vanilla (`BiomeManager` lit les chunks chargés autour de la colonne).
//
// Écarts documentés :
//   - lorsque le chunk voisin d'un échantillon n'est pas chargé (bord du rayon
//     de rendu), le mélange d'un chunk Java réutilise le biome de la colonne
//     source pour cet échantillon au lieu de lire un biome absent ;
//   - si les PNG colormap sont absents, les biomes sans override ne peuvent
//     pas être calculés : le mesher retombe sur les teintes du registre
//     (`render::init::tint_for`) ;
//   - une clé de palette Java inconnue du registre retombe sur la génération
//     procédurale (et sur le registre sans graine) ;
//   - un échantillon de la grille non résolu (worldgen indisponible) annule le
//     mélange et renvoie `None` (repli registre), là où Java a toujours un
//     biome.

use std::cell::OnceCell;
use std::sync::atomic::{AtomicI32, Ordering};

/// `Options.biomeBlendRadius` par défaut (0..7, défaut 2) : rayon du mélange
/// (2r+1)² des couleurs de biome (`ClientLevel.calculateBlockTint`).
pub const BIOME_BLEND_RADIUS: i32 = 2;
/// Borne de `OptionInstance.IntRange(0, 7)` (`Options.biomeBlendRadius`).
pub const MAX_BIOME_BLEND_RADIUS: i32 = 7;

static BIOME_BLEND_RADIUS_SETTING: AtomicI32 = AtomicI32::new(BIOME_BLEND_RADIUS);

/// Rayon de mélange courant (`Options.biomeBlendRadius().get()`), 0..=7.
pub fn biome_blend_radius() -> i32 {
    BIOME_BLEND_RADIUS_SETTING.load(Ordering::Relaxed)
}

/// Publie le rayon de mélange (clampé 0..=7) et vide le cache des colonnes
/// natives (les couleurs dépendent du rayon). L'appelant remaile les sections
/// déjà maillées, comme le callback `levelRenderer.allChanged()` de Vanilla.
pub fn set_biome_blend_radius(radius: i32) {
    let radius = radius.clamp(0, MAX_BIOME_BLEND_RADIUS);
    if BIOME_BLEND_RADIUS_SETTING.swap(radius, Ordering::Relaxed) != radius {
        clear_native_column_cache();
    }
}

/// Cache global des colonnes **natives** (graine, x, z, y de surface, rayon) :
/// `ChunkBiomeTints` est recréé par section (24× par chunk) ; sans ce cache le
/// blending (2r+1)² était recalculé à chaque section, ce qui bloquait le
/// premier meshing plusieurs dizaines de secondes.
type NativeColumnKey = (i64, i32, i32, i32, i32);

/// Table du cache de colonnes natives à hachage rapide (`ChunkHasher`) : la
/// clé entière `(graine, x, z, y, rayon)` est relue pour chaque section
/// maillée (24 fois par chunk, 256 colonnes), soit 6 144 recherches par chunk.
type NativeColumnMap = HashMap<
    NativeColumnKey,
    ColumnTint,
    std::hash::BuildHasherDefault<crate::world::world::ChunkHasher>,
>;

/// Cache **par thread** des colonnes natives (comme `BlockTintCache` /
/// `ThreadLocal` de `ClientLevel.calculateBlockTint` côté Vanilla) : le
/// maillage parallèle (rayon) n'a plus de verrou global `Mutex` par colonne
/// (6 144 verrous par chunk). Une génération atomique invalide tous les caches
/// de thread sans les parcourir lors d'un changement de `biomeBlendRadius`.
const NATIVE_COLUMN_CACHE_MAX: usize = 131_072;
static NATIVE_COLUMN_CACHE_GENERATION: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

struct NativeColumnCache {
    generation: u64,
    map: NativeColumnMap,
}

thread_local! {
    static NATIVE_COLUMN_CACHE: std::cell::RefCell<NativeColumnCache> =
        const {
            std::cell::RefCell::new(NativeColumnCache {
                generation: 0,
                map: HashMap::with_hasher(
                    std::hash::BuildHasherDefault::<crate::world::world::ChunkHasher>::new(),
                ),
            })
        };
}

fn clear_native_column_cache() {
    NATIVE_COLUMN_CACHE_GENERATION.fetch_add(1, Ordering::Relaxed);
}

fn native_column_cache_get(key: &NativeColumnKey) -> Option<ColumnTint> {
    let generation = NATIVE_COLUMN_CACHE_GENERATION.load(Ordering::Relaxed);
    NATIVE_COLUMN_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        if cache.generation != generation {
            cache.map.clear();
            cache.generation = generation;
        }
        cache.map.get(key).copied()
    })
}

fn native_column_cache_insert(key: NativeColumnKey, tint: ColumnTint) {
    let generation = NATIVE_COLUMN_CACHE_GENERATION.load(Ordering::Relaxed);
    NATIVE_COLUMN_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        if cache.generation != generation {
            cache.map.clear();
            cache.generation = generation;
        }
        if cache.map.len() >= NATIVE_COLUMN_CACHE_MAX {
            cache.map.clear();
        }
        cache.map.insert(key, tint);
    });
}
use std::collections::HashMap;
use std::sync::OnceLock;

use crate::world::chunk::{Chunk, Face, BLOCK_AIR, CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};
use crate::world::gen::biome::{self, Biome};
use crate::world::java_biomes::{self, JavaBiomeSection, MIN_BUILD_HEIGHT};
use std::sync::Arc;

// ─────────────────────────────────────────────────────────────────────────────
// Constantes Vanilla (référence : BiomeSpecialEffects / FoliageColor)
// ─────────────────────────────────────────────────────────────────────────────

/// `BiomeSpecialEffects` : couleur d'eau par défaut (`water_color` absent).
pub const DEFAULT_WATER_COLOR: u32 = 4_159_204; // 0x3F76E4

/// `GrassColorModifier.SWAMP` : couleur sans le bruit (0x6A7039).
pub const SWAMP_GRASS_COLOR: u32 = 6_975_545;
/// `GrassColorModifier.SWAMP` : couleur des taches (`< -0.1`, 0x4C763C).
pub const SWAMP_GRASS_COLOR_DARK: u32 = 5_011_004;

/// `FoliageColor.getEvergreenColor()` : feuilles de sapin (0x619961).
pub const EVERGREEN_FOLIAGE_COLOR: u32 = 6_396_257;
/// `FoliageColor.getBirchColor()` : feuilles de bouleau (0x80A755).
pub const BIRCH_FOLIAGE_COLOR: u32 = 8_431_445;
/// `BlockColors` : nénuphar (0x208030).
pub const LILY_PAD_COLOR: u32 = 2_129_968;

// ─────────────────────────────────────────────────────────────────────────────
// Tables colormap (`GrassColor.init` / `FoliageColor.init`)
// ─────────────────────────────────────────────────────────────────────────────

/// `GrassColor.pixels` : table 256×256 de `textures/colormap/grass.png`.
static GRASS_MAP: OnceLock<Option<[u32; 65536]>> = OnceLock::new();
/// `FoliageColor.pixels` : table 256×256 de `textures/colormap/foliage.png`.
static FOLIAGE_MAP: OnceLock<Option<[u32; 65536]>> = OnceLock::new();

fn load_colormap(name: &str) -> Option<[u32; 65536]> {
    let path = format!("./assets/minecraft/textures/colormap/{name}.png");
    let img = image::open(&path).ok()?.to_rgba8();
    if img.dimensions() != (256, 256) {
        return None;
    }
    let mut map = [0u32; 65536];
    for (i, px) in img.pixels().enumerate() {
        map[i] = ((px[0] as u32) << 16) | ((px[1] as u32) << 8) | px[2] as u32;
    }
    Some(map)
}

fn grass_map() -> Option<&'static [u32; 65536]> {
    GRASS_MAP.get_or_init(|| load_colormap("grass")).as_ref()
}

fn foliage_map() -> Option<&'static [u32; 65536]> {
    FOLIAGE_MAP
        .get_or_init(|| load_colormap("foliage"))
        .as_ref()
}

/// `GrassColor.get(temperature, downfall)` : indexation de la table
/// (`downfall *= temperature; i = (1 - temperature) * 255; j = (1 - downfall)
/// * 255; k = j << 8 | i`). `None` si la table est absente ou l'index hors
/// bornes (le Java lit alors hors du tableau : ici, refus explicite).
pub fn grass_color_from_table(temperature: f64, downfall: f64) -> Option<u32> {
    table_get(grass_map()?, temperature, downfall)
}

/// `FoliageColor.get(temperature, downfall)` (même formule).
pub fn foliage_color_from_table(temperature: f64, downfall: f64) -> Option<u32> {
    table_get(foliage_map()?, temperature, downfall)
}

fn table_get(map: &[u32; 65536], temperature: f64, downfall: f64) -> Option<u32> {
    let adjusted = downfall * temperature;
    let i = ((1.0 - temperature) * 255.0) as i32;
    let j = ((1.0 - adjusted) * 255.0) as i32;
    let k = (j << 8) | i;
    map.get(k as usize).map(|c| c & 0x00FF_FFFF)
}

// ─────────────────────────────────────────────────────────────────────────────
// Couleurs d'un biome (`Biome.getGrassColor` / `getFoliageColor` / `getWaterColor`)
// ─────────────────────────────────────────────────────────────────────────────

/// Partie de `Biome.getGrassColor` indépendante de la position : override JSON
/// sinon table colormap (température/downfall clampés). Le modificateur
/// (`dark_forest`, `swamp`) est appliqué par
/// [`apply_grass_color_modifier`], comme Java.
pub fn grass_base_color(biome: &Biome) -> Option<u32> {
    match biome.effects.grass_color {
        Some(color) => Some(color),
        None => {
            let t = biome.temperature.clamp(0.0, 1.0) as f64;
            let d = biome.downfall.clamp(0.0, 1.0) as f64;
            grass_color_from_table(t, d)
        }
    }
}

/// `BiomeSpecialEffects.GrassColorModifier.modifyColor(base, x, z)`.
#[inline]
pub fn apply_grass_color_modifier(biome: &Biome, base: u32, x: i32, z: i32) -> u32 {
    match biome.effects.grass_color_modifier.as_deref() {
        Some("dark_forest") => ((base & 0x00FE_FEFE) + 2_634_762) >> 1,
        Some("swamp") => {
            let n =
                biome::biome_info_noise().get_value(x as f64 * 0.0225, z as f64 * 0.0225, false);
            if n < -0.1 {
                SWAMP_GRASS_COLOR_DARK
            } else {
                SWAMP_GRASS_COLOR
            }
        }
        _ => base,
    }
}

/// `Biome.getGrassColor(x, z)` : override JSON sinon table (température et
/// downfall clampés), puis `GrassColorModifier` (`dark_forest`, `swamp`).
/// `None` si le biome n'a pas d'override et que la table colormap manque.
pub fn grass_color_of(biome: &Biome, x: i32, z: i32) -> Option<u32> {
    let base = grass_base_color(biome)?;
    Some(apply_grass_color_modifier(biome, base, x, z))
}

/// `Biome.getFoliageColor()` : override JSON sinon table colormap.
pub fn foliage_color_of(biome: &Biome) -> Option<u32> {
    match biome.effects.foliage_color {
        Some(color) => Some(color),
        None => {
            let t = biome.temperature.clamp(0.0, 1.0) as f64;
            let d = biome.downfall.clamp(0.0, 1.0) as f64;
            foliage_color_from_table(t, d)
        }
    }
}

/// `Biome.getWaterColor()` : couleur du JSON (`effects.water_color`), repli
/// documenté sur `BiomeSpecialEffects` par défaut (bleu-vert) si absente.
pub fn water_color_of(biome: &Biome) -> u32 {
    if biome.effects.water_color == 0 {
        DEFAULT_WATER_COLOR
    } else {
        biome.effects.water_color
    }
}

/// `#RRGGBB` → teinte `[0, 1]` (convention du moteur : `Unorm8` × shader).
#[inline]
pub fn color_tint(color: u32) -> [f32; 3] {
    [
        ((color >> 16) & 0xFF) as f32 / 255.0,
        ((color >> 8) & 0xFF) as f32 / 255.0,
        (color & 0xFF) as f32 / 255.0,
    ]
}

/// `ClientLevel.calculateBlockTint(BlockPos, ColorResolver)` (1.20.1,
/// `ClientLevel.java:722-742`) : moyenne des couleurs de biome sur la grille
/// `Cursor3D` de `(2r+1)²` colonnes autour de `(0, 0)`, division entière par
/// canal par `j = (2r+1)²` ; rayon 0 → une seule colonne.
///
/// `color_at(dx, dz)` est le `ColorResolver.getColor(biome(x+dx, z+dz), x+dx,
/// z+dz)` de Java. En 1.20.1 la moyenne est **uniforme** : `Cursor3D` parcourt
/// le carré sans pondération (pas de poids triangulaire).
pub(crate) fn calculate_block_tint<F>(radius: i32, mut color_at: F) -> Option<u32>
where
    F: FnMut(i32, i32) -> Option<u32>,
{
    let radius = radius.clamp(0, MAX_BIOME_BLEND_RADIUS);
    if radius == 0 {
        return color_at(0, 0);
    }
    let side = radius * 2 + 1;
    let total = (side * side) as u32;
    let mut r = 0u32;
    let mut g = 0u32;
    let mut b = 0u32;
    // `Cursor3D` : x varie le plus vite, puis z (y fixe). L'ordre n'influe pas
    // sur la somme, on garde la boucle dz/dx de Java.
    for dz in -radius..=radius {
        for dx in -radius..=radius {
            let color = color_at(dx, dz)?;
            r += (color >> 16) & 0xFF;
            g += (color >> 8) & 0xFF;
            b += color & 0xFF;
        }
    }
    Some(((r / total) << 16) | ((g / total) << 8) | (b / total))
}

// ─────────────────────────────────────────────────────────────────────────────
// Groupes de blocs teintés (`BlockColors.createDefault`)
// ─────────────────────────────────────────────────────────────────────────────

/// Classe de teinte Vanilla d'un bloc.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TintClass {
    /// Bloc non teinté (la teinte du registre s'applique).
    None,
    /// `grass_block` : le **dessus** seulement (le moteur n'applique pas
    /// l'overlay de côté ; les côtés gardent la teinte du registre).
    GrassTop,
    /// Groupe herbe : herbe haute/fougères/canne/pétales (toutes faces).
    Grass,
    /// Feuilles/lianes teintées par le feuillage du biome.
    Foliage,
    /// `spruce_leaves` : constante 0x619961.
    Evergreen,
    /// `birch_leaves` : constante 0x80A755.
    Birch,
    /// Eau : couleur du biome (toutes faces).
    Water,
    /// `lily_pad` : constante 0x208030.
    LilyPad,
}

/// Classe d'un nom de bloc Prismarine (mêmes blocs que `BlockColors`).
fn classify_block(name: &str) -> TintClass {
    match name {
        "grass_block" => TintClass::GrassTop,
        "grass" | "fern" | "tall_grass" | "large_fern" | "potted_fern" | "sugar_cane"
        | "pink_petals" => TintClass::Grass,
        "spruce_leaves" => TintClass::Evergreen,
        "birch_leaves" => TintClass::Birch,
        "oak_leaves" | "jungle_leaves" | "acacia_leaves" | "dark_oak_leaves"
        | "mangrove_leaves" | "vine" => TintClass::Foliage,
        "water" | "bubble_column" | "water_cauldron" => TintClass::Water,
        "lily_pad" => TintClass::LilyPad,
        _ => TintClass::None,
    }
}

/// Classe de teinte d'un bloc (cache par id, comme `block_has_rotated_variants`).
/// Sans données Prismarine chargées, renvoie `None` sans figer le cache.
#[inline]
pub fn tint_class(block_id: u16) -> TintClass {
    // Table dense construite une fois : `face_tint` est appelé pour chaque
    // face visible candidate du mesher ; un `Mutex<HashMap>` global par appel
    // sérialisait les workers de maillage et dominait le coût.
    static TABLE: OnceLock<Vec<TintClass>> = OnceLock::new();
    if crate::minecraft_data::block_count() == 0 {
        return TintClass::None;
    }
    let table = TABLE.get_or_init(|| {
        (0..crate::minecraft_data::block_count())
            .map(|id| classify_block(crate::minecraft_data::block_name(id as u16)))
            .collect()
    });
    table
        .get(block_id as usize)
        .copied()
        .unwrap_or_else(|| classify_block(crate::minecraft_data::block_name(block_id)))
}

/// Indice de face des teintes du registre (`[top, side, bottom]`), même
/// convention que le maillage greedy.
#[inline]
pub(super) fn registry_tint_index(face: Face) -> usize {
    match face {
        Face::Up => 0,
        Face::Down => 2,
        _ => 1,
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Cache de teintes par chunk (16×16 colonnes)
// ─────────────────────────────────────────────────────────────────────────────

/// Couleurs d'une colonne (biome échantillonné à la surface de la colonne).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColumnTint {
    /// `Biome.getGrassColor` (None si table absente et pas d'override).
    pub grass: Option<[f32; 3]>,
    /// `Biome.getFoliageColor` (None si table absente et pas d'override).
    pub foliage: Option<[f32; 3]>,
    /// `Biome.getWaterColor`.
    pub water: [f32; 3],
    /// Clé Vanilla du biome effectivement résolu (`minecraft:plains`, …).
    pub biome: &'static str,
}

/// Teintes d'une colonne déjà quantifiées sur 7 bits (format du masque/vertex
/// greedy) : évite de repacker les flottants pour chaque face visible.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PackedColumnTint {
    pub grass: Option<[u8; 3]>,
    pub foliage: Option<[u8; 3]>,
    pub water: [u8; 3],
}

/// Quantifie une teinte flottante en 3 octets 7 bits (`greedy::pack_tint`).
#[inline]
pub fn pack_tint_rgb_u8(tint: [f32; 3]) -> [u8; 3] {
    use crate::world::mesher::greedy::pack_tint;
    [pack_tint(tint[0]), pack_tint(tint[1]), pack_tint(tint[2])]
}

/// Teintes de biome d'un chunk, calculées **une fois par colonne** (le biome
/// coûte un échantillonnage `MultiNoise` + recherche floue sur les 8 coins
/// quart : jamais par bloc).
///
/// La colonne est résolue au premier accès (`OnceCell`) avec le biome du
/// **premier bloc non-air en partant du haut** :
///
/// - chunk importé (`chunk.java_data()` présent) : biome lu dans la palette
///   Anvil de la section contenant la surface (données Java = vérité) ;
/// - chunk natif : `worldgen_biome_at_fiddled` converti en y Vanilla
///   (`min_y` du générateur).
///
/// C'est l'équivalent du `BiomeManager.getBiome` du client aux positions de
/// surface.
/// Table de mémo des biomes par colonne, hachage rapide (les 25 échantillons
/// du blending sont relus pour chaque colonne du chunk).
type BiomeMemo = HashMap<
    (i32, i32, i32),
    Option<(biome::BiomeId, &'static Biome)>,
    std::hash::BuildHasherDefault<crate::world::world::ChunkHasher>,
>;

/// Couleurs de base d'un biome (indépendantes de la position : override JSON
/// ou table colormap), mises en cache par `BiomeId` pour une colonne maillée.
/// Le modificateur `swamp` (bruit dépendant de x/z) reste évalué par
/// échantillon ; les autres modificateurs sont constants par biome.
#[derive(Clone, Copy)]
struct BiomeBaseColors {
    grass: Option<u32>,
    foliage: Option<u32>,
    water: u32,
}

/// Sections de biomes Anvil des 3×3 chunks autour de la colonne maillée
/// (index `(dz + 1) * 3 + (dx + 1)` avec `dx`/`dz` dans `-1..=1`).
///
/// Chaque `Arc` est partagé avec le `Chunk` source (`Chunk::java_biome_sections`)
/// : capturer les voisins dans les jobs de l'`AsyncMesher` ne recopie ni ne
/// redécode leurs palettes. Les chunks natifs ou absents ont un emplacement
/// `None`.
#[derive(Clone)]
pub struct JavaBiomeNeighborhood {
    center: (i32, i32),
    slots: [Option<Arc<Vec<JavaBiomeSection>>>; 9],
}

impl JavaBiomeNeighborhood {
    /// Voisinage réduit au chunk lui-même (repli sans accès au monde).
    pub fn single(chunk: &Chunk) -> Self {
        Self::with_center(chunk.chunk_x, chunk.chunk_z, chunk.java_biome_sections())
    }

    /// Voisinage dont seul le chunk central est connu.
    pub fn with_center(
        cx: i32,
        cz: i32,
        center: Option<Arc<Vec<JavaBiomeSection>>>,
    ) -> Self {
        let mut slots: [Option<Arc<Vec<JavaBiomeSection>>>; 9] = std::array::from_fn(|_| None);
        slots[4] = center;
        Self {
            center: (cx, cz),
            slots,
        }
    }

    /// Voisinage complet depuis ses 9 emplacements (`(dz+1)*3 + (dx+1)`).
    pub fn new(
        cx: i32,
        cz: i32,
        slots: [Option<Arc<Vec<JavaBiomeSection>>>; 9],
    ) -> Self {
        Self {
            center: (cx, cz),
            slots,
        }
    }

    fn slot(&self, cx: i32, cz: i32) -> Option<&Arc<Vec<JavaBiomeSection>>> {
        let dx = cx - self.center.0;
        let dz = cz - self.center.1;
        if !(-1..=1).contains(&dx) || !(-1..=1).contains(&dz) {
            return None;
        }
        self.slots[((dz + 1) * 3 + (dx + 1)) as usize].as_ref()
    }

    fn sections_for(&self, cx: i32, cz: i32) -> Option<&[JavaBiomeSection]> {
        self.slot(cx, cz).map(|sections| sections.as_slice())
    }

    fn has_chunk(&self, cx: i32, cz: i32) -> bool {
        self.slot(cx, cz).is_some()
    }
}

/// Biome lu dans une section de biomes Anvil, à la section et au quart
/// contenant `local_y`.
///
/// L'import Anvil du moteur normalise **toutes** les dimensions sur
/// `y local = y Java + 64` (`world::java::import_chunk`), donc
/// `y Java = local_y + MIN_BUILD_HEIGHT` même pour le Nether et l'End.
/// L'index de palette suit l'ordre Vanilla `y`, `z`, `x` d'une section
/// 4×4×4 : `(y * 16 + z * 4 + x)` avec `x`/`z` par quart.
fn java_biome_from_sections(
    sections: &[JavaBiomeSection],
    x: usize,
    z: usize,
    local_y: usize,
) -> Option<(biome::BiomeId, &'static Biome)> {
    let world_y = local_y as i32 + MIN_BUILD_HEIGHT;
    let section_y = world_y.div_euclid(16);
    let section = sections.iter().find(|s| s.section_y == section_y)?;
    let y_in_section = (world_y.rem_euclid(16) / 4) as usize;
    let index = y_in_section * 16 + (z / 4) * 4 + (x / 4);
    let value = *section.values.get(index)?;
    let key = section.palette.get(value as usize)?;
    // Tolère les palettes sans préfixe (données anciennes).
    let registry = biome::biome_registry().ok()?;
    let id = registry
        .id(key)
        .or_else(|| registry.id(&format!("minecraft:{key}")))?;
    registry.biome(id).map(|b| (id, b))
}

pub struct ChunkBiomeTints<'a> {
    chunk: &'a Chunk,
    seed: Option<i64>,
    /// Sections de biomes Java des chunks voisins (centre inclus).
    java_neighborhood: JavaBiomeNeighborhood,
    columns: [OnceCell<Option<ColumnTint>>; CHUNK_SIZE_X * CHUNK_SIZE_Z],
    /// Miroir quantifié de `columns` (cache paresseux par colonne).
    packed_columns: [OnceCell<Option<PackedColumnTint>>; CHUNK_SIZE_X * CHUNK_SIZE_Z],
    /// Mémo des biomes de génération par `(x, y local, z)` : les fenêtres 5×5
    /// des colonnes voisines partagent la majorité de leurs 25 échantillons
    /// (et les trois teintes herbe/feuillage/eau réutilisent le même biome).
    biome_memo: std::cell::RefCell<BiomeMemo>,
    /// Couleurs de base par `BiomeId` (remplies à la demande) : le blending
    /// 5×5 relit le même biome des milliers de fois par chunk ; sans ce cache
    /// chaque échantillon relisait les tables colormap (256 Kio chacune).
    biome_colors: std::cell::RefCell<Vec<Option<BiomeBaseColors>>>,
    /// Générateur résolu une seule fois par chunk maillé (au lieu d'un
    /// `world_gen_rc` par échantillon de biome).
    worldgen: OnceCell<Option<std::rc::Rc<crate::world::gen::chunk_gen::OverworldGenerator>>>,
}

impl<'a> ChunkBiomeTints<'a> {
    /// `seed = None` (aucun monde créé) ⇒ aucune teinte `worldgen` ; un chunk
    /// Java reste toutefois teinté par sa propre palette de biomes.
    pub fn new(chunk: &'a Chunk, seed: Option<i64>) -> Self {
        Self::with_java_neighborhood(chunk, seed, JavaBiomeNeighborhood::single(chunk))
    }

    /// Comme [`Self::new`], avec les palettes Java des huit chunks voisins
    /// (mélange `biomeBlendRadius` fidèle sur les mondes importés).
    pub fn with_java_neighborhood(
        chunk: &'a Chunk,
        seed: Option<i64>,
        java_neighborhood: JavaBiomeNeighborhood,
    ) -> Self {
        Self {
            chunk,
            seed,
            java_neighborhood,
            columns: std::array::from_fn(|_| OnceCell::new()),
            packed_columns: std::array::from_fn(|_| OnceCell::new()),
            biome_memo: std::cell::RefCell::new(BiomeMemo::default()),
            biome_colors: std::cell::RefCell::new(Vec::new()),
            worldgen: OnceCell::new(),
        }
    }

    /// Teintes de la colonne `(x, z)` locales au chunk (cache paresseux).
    pub fn column(&self, x: usize, z: usize) -> Option<&ColumnTint> {
        let (x, z) = (x & (CHUNK_SIZE_X - 1), z & (CHUNK_SIZE_Z - 1));
        self.columns[z * CHUNK_SIZE_X + x]
            .get_or_init(|| self.resolve(x, z))
            .as_ref()
    }

    fn resolve(&self, x: usize, z: usize) -> Option<ColumnTint> {
        // Surface de la colonne = premier bloc non-air en partant du haut
        // (l'eau compte comme un bloc, comme le heightmap `WORLD_SURFACE`).
        let local_y = self.chunk.highest_non_air_y(x, z)?;
        let wx = self.chunk.chunk_x * CHUNK_SIZE_X as i32 + x as i32;
        let wz = self.chunk.chunk_z * CHUNK_SIZE_Z as i32 + z as i32;
        // `ClientLevel.calculateBlockTint` : rayon de mélange de l'option
        // `biomeBlendRadius` (0..7), appliqué aussi aux chunks Java grâce aux
        // palettes Anvil des chunks voisins (`JavaBiomeNeighborhood`).
        let radius = biome_blend_radius();
        // Cache global des colonnes natives (une fois par colonne, pas par
        // section) : la teinte ne dépend que de la graine, de la colonne et du
        // rayon de mélange — sauf si le chunk porte des surcharges `/fillbiome`
        // ou des biomes Java (on saute alors le cache pour refléter le biome
        // courant / la palette importée).
        let native_key = if self.chunk.java_data().is_none() && !self.chunk.has_biome_overrides() {
            self.seed.map(|seed| (seed, wx, wz, local_y as i32, radius))
        } else {
            None
        };
        if let Some(key) = native_key {
            if let Some(tint) = native_column_cache_get(&key) {
                return Some(tint);
            }
        }

        // Données Java prioritaires (palette du chunk ou des voisins) ;
        // génération procédurale en repli.
        let (center_id, biome) = self.column_biome(local_y, wx, wz)?;
        let _ = center_id;
        let java_center = self
            .java_neighborhood
            .has_chunk(self.chunk.chunk_x, self.chunk.chunk_z);

        // `ClientLevel.calculateBlockTint` : moyenne (2r+1)² uniforme des
        // couleurs de biome autour de la colonne, r = `biomeBlendRadius`
        // (défaut 2 → 5×5 ; 0 → colonne seule). Pour un chunk Java, un
        // échantillon dont le chunk voisin n'est pas chargé reprend le biome
        // de la colonne source (pas de trou de teinte en bord de rayon).
        //
        // Les trois résolveurs (herbe, feuillage, eau) partagent le même carré
        // de biomes : un seul parcours de `(2r+1)²` (au lieu de trois) lit
        // chaque biome une seule fois et cumule les trois canaux RVB. Le
        // résultat est identique bit à bit à trois appels indépendants.
        let (grass_color, foliage_color, water_color) = if radius == 0 {
            // Rayon 0 : `getColor(getBiome(pos), x, z)`.
            let base = self.base_colors(center_id, biome);
            (
                base.grass
                    .map(|c| apply_grass_color_modifier(biome, c, wx, wz)),
                base.foliage,
                base.water,
            )
        } else {
            let r = radius.clamp(0, MAX_BIOME_BLEND_RADIUS);
            let side = r * 2 + 1;
            let total = (side * side) as u32;
            let mut grass = (0u32, 0u32, 0u32);
            let mut foliage = (0u32, 0u32, 0u32);
            let mut water = (0u32, 0u32, 0u32);
            let mut grass_ok = true;
            let mut foliage_ok = true;
            let mut water_ok = true;
            for dz in -r..=r {
                for dx in -r..=r {
                    let (px, pz) = (wx + dx, wz + dz);
                    let sample = self.column_biome(local_y, px, pz);
                    let Some((bid, b)) = sample.or(if java_center {
                        Some((center_id, biome))
                    } else {
                        None
                    }) else {
                        grass_ok = false;
                        foliage_ok = false;
                        water_ok = false;
                        continue;
                    };
                    let base = self.base_colors(bid, b);
                    match base
                        .grass
                        .map(|c| apply_grass_color_modifier(b, c, px, pz))
                    {
                        Some(c) => {
                            grass.0 += (c >> 16) & 0xFF;
                            grass.1 += (c >> 8) & 0xFF;
                            grass.2 += c & 0xFF;
                        }
                        None => grass_ok = false,
                    }
                    match base.foliage {
                        Some(c) => {
                            foliage.0 += (c >> 16) & 0xFF;
                            foliage.1 += (c >> 8) & 0xFF;
                            foliage.2 += c & 0xFF;
                        }
                        None => foliage_ok = false,
                    }
                    let c = base.water;
                    water.0 += (c >> 16) & 0xFF;
                    water.1 += (c >> 8) & 0xFF;
                    water.2 += c & 0xFF;
                }
            }
            let avg = |(r, g, b): (u32, u32, u32)| -> u32 {
                ((r / total) << 16) | ((g / total) << 8) | (b / total)
            };
            (
                grass_ok.then(|| avg(grass)),
                foliage_ok.then(|| avg(foliage)),
                if water_ok {
                    avg(water)
                } else {
                    self.base_colors(center_id, biome).water
                },
            )
        };
        let tint = ColumnTint {
            grass: grass_color.map(color_tint),
            foliage: foliage_color.map(color_tint),
            water: color_tint(water_color),
            biome: biome.key,
        };
        if let Some(key) = native_key {
            native_column_cache_insert(key, tint);
        }
        Some(tint)
    }

    /// Biome d'une colonne monde `(wx, wz)` à `local_y` : surcharge
    /// `/fillbiome` du chunk courant, puis palette Anvil du chunk (ou d'un
    /// voisin de la couronne 3×3), puis génération procédurale.
    fn column_biome(
        &self,
        local_y: usize,
        wx: i32,
        wz: i32,
    ) -> Option<(biome::BiomeId, &'static Biome)> {
        let key = (wx, local_y as i32, wz);
        if let Some(cached) = self.biome_memo.borrow().get(&key).copied() {
            return cached;
        }
        let ck = (wx.div_euclid(CHUNK_SIZE_X as i32), wz.div_euclid(CHUNK_SIZE_Z as i32));
        let lx = wx.rem_euclid(CHUNK_SIZE_X as i32) as usize;
        let lz = wz.rem_euclid(CHUNK_SIZE_Z as i32) as usize;
        let resolved = self
            .chunk
            .biome_override_world(wx, local_y as i32, wz)
            .and_then(|id| biome::biome(id).map(|b| (id, b)))
            .or_else(|| {
                self.java_neighborhood
                    .sections_for(ck.0, ck.1)
                    .and_then(|sections| java_biome_from_sections(sections, lx, lz, local_y))
            })
            .or_else(|| self.worldgen_biome(local_y, wx, wz));
        self.biome_memo.borrow_mut().insert(key, resolved);
        resolved
    }

    /// Biome de génération procédurale (chunk natif ou repli Java), surcharges
    /// `/fillbiome` du chunk prioritaires.
    fn worldgen_biome(
        &self,
        local_y: usize,
        wx: i32,
        wz: i32,
    ) -> Option<(biome::BiomeId, &'static Biome)> {
        let key = (wx, local_y as i32, wz);
        if let Some(cached) = self.biome_memo.borrow().get(&key).copied() {
            return cached;
        }
        if let Some(id) = self
            .chunk
            .biome_override_world(wx, local_y as i32, wz)
        {
            let resolved = biome::biome(id).map(|b| (id, b));
            self.biome_memo.borrow_mut().insert(key, resolved);
            return resolved;
        }
        let seed = self.seed?;
        // `biome_at_fiddled` attend un y **Vanilla** (-64..319) ; les chunks du
        // moteur sont indexés de 0 à 383 (`min_y`).
        let gen = self
            .worldgen
            .get_or_init(|| crate::world::gen::world_gen_rc(seed))
            .clone()?;
        let min_y = gen.settings.min_y;
        let biome_id = gen.biome_at_fiddled(wx, local_y as i32 + min_y, wz);
        let resolved = biome::biome(biome_id).map(|b| (biome_id, b));
        self.biome_memo.borrow_mut().insert(key, resolved);
        resolved
    }

    /// Couleurs de base du biome `id` (cache dense par `BiomeId`, étendu à la
    /// demande). `foliage`/`water` sont constantes par biome ; `grass` est la
    /// base avant `GrassColorModifier` (dépendant de la position pour `swamp`).
    #[inline]
    fn base_colors(&self, id: biome::BiomeId, biome: &'static Biome) -> BiomeBaseColors {
        let idx = id.0 as usize;
        if let Some(Some(colors)) = self.biome_colors.borrow().get(idx) {
            return *colors;
        }
        let colors = BiomeBaseColors {
            grass: grass_base_color(biome),
            foliage: foliage_color_of(biome),
            water: water_color_of(biome),
        };
        let mut cache = self.biome_colors.borrow_mut();
        if cache.len() <= idx {
            cache.resize(idx + 1, None);
        }
        cache[idx] = Some(colors);
        colors
    }

    /// Teinte de biome d'une face de bloc, `None` = garder la teinte du
    /// registre (bloc non teinté, colonne sans biome résolu, ou face non
    /// concernée — le dessus du bloc d'herbe).
    pub fn face_tint(&self, block_id: u16, x: usize, z: usize, face: Face) -> Option<[f32; 3]> {
        match tint_class(block_id) {
            TintClass::None => None,
            TintClass::GrassTop if face != Face::Up => None,
            TintClass::GrassTop => self.column(x, z).and_then(|c| c.grass),
            TintClass::Grass => self.column(x, z).and_then(|c| c.grass),
            TintClass::Foliage => self.column(x, z).and_then(|c| c.foliage),
            TintClass::Water => self.column(x, z).map(|c| c.water),
            TintClass::Evergreen => Some(color_tint(EVERGREEN_FOLIAGE_COLOR)),
            TintClass::Birch => Some(color_tint(BIRCH_FOLIAGE_COLOR)),
            TintClass::LilyPad => Some(color_tint(LILY_PAD_COLOR)),
        }
    }

    /// Comme [`Self::face_tint`], mais la teinte de colonne est déjà quantifiée
    /// sur 7 bits (cache `packed_columns`) : chemin chaud du mesher greedy.
    pub fn face_tint_packed(
        &self,
        block_id: u16,
        x: usize,
        z: usize,
        face: Face,
    ) -> Option<[u8; 3]> {
        let packed = |this: &Self| -> Option<PackedColumnTint> {
            let (x, z) = (x & (CHUNK_SIZE_X - 1), z & (CHUNK_SIZE_Z - 1));
            this.packed_columns[z * CHUNK_SIZE_X + x]
                .get_or_init(|| {
                    this.column(x, z).map(|c| PackedColumnTint {
                        grass: c.grass.map(pack_tint_rgb_u8),
                        foliage: c.foliage.map(pack_tint_rgb_u8),
                        water: pack_tint_rgb_u8(c.water),
                    })
                })
                .as_ref()
                .copied()
        };
        match tint_class(block_id) {
            TintClass::None => None,
            TintClass::GrassTop if face != Face::Up => None,
            TintClass::GrassTop => packed(self).and_then(|c| c.grass),
            TintClass::Grass => packed(self).and_then(|c| c.grass),
            TintClass::Foliage => packed(self).and_then(|c| c.foliage),
            TintClass::Water => packed(self).map(|c| c.water),
            TintClass::Evergreen => {
                static C: std::sync::OnceLock<[u8; 3]> = std::sync::OnceLock::new();
                Some(*C.get_or_init(|| pack_tint_rgb_u8(color_tint(EVERGREEN_FOLIAGE_COLOR))))
            }
            TintClass::Birch => {
                static C: std::sync::OnceLock<[u8; 3]> = std::sync::OnceLock::new();
                Some(*C.get_or_init(|| pack_tint_rgb_u8(color_tint(BIRCH_FOLIAGE_COLOR))))
            }
            TintClass::LilyPad => {
                static C: std::sync::OnceLock<[u8; 3]> = std::sync::OnceLock::new();
                Some(*C.get_or_init(|| pack_tint_rgb_u8(color_tint(LILY_PAD_COLOR))))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn biome_of(key: &str) -> &'static Biome {
        let id = biome::biome_registry()
            .expect("registre de biomes")
            .id(key)
            .unwrap_or_else(|| panic!("biome {key}"));
        biome::biome(id).expect("biome")
    }

    /// **Tables colormap Vanilla** : `GrassColor.get` sur `grass.png`, valeurs
    /// attendues des biomes 1.20.1 (température/downfall des JSON).
    #[test]
    fn table_herbe_valeurs_vanilla() {
        // (température, downfall, valeur attendue issue de grass.png Vanilla)
        for (t, d, want) in [
            (0.8, 0.4, 0x91BD59),  // plaines
            (0.95, 0.9, 0x59C93C), // jungle
            (0.7, 0.8, 0x79C05A),  // forêt
            (1.0, 0.0, 0xBFB755),  // désert/savane (2.0/0.0 clampé)
            (0.25, 0.8, 0x86B783), // taïga
            (0.0, 0.5, 0x80B497),  // plaines enneigées
            (0.5, 1.0, 0x7CBD6B),  // `GrassColor.getDefaultColor()`
        ] {
            assert_eq!(
                grass_color_from_table(t, d),
                Some(want),
                "herbe ({t}, {d}) → #{want:06X}"
            );
        }
    }

    /// **Tables colormap Vanilla** : `FoliageColor.get` sur `foliage.png`.
    #[test]
    fn table_feuillage_valeurs_vanilla() {
        for (t, d, want) in [
            (0.8, 0.4, 0x77AB2F),  // plaines
            (0.95, 0.9, 0x30BB0B), // jungle
            (0.7, 0.8, 0x59AE30),  // forêt
            (1.0, 0.0, 0xAEA42A),  // désert/savane
            (0.25, 0.8, 0x68A464), // taïga
            (0.0, 0.5, 0x60A17B),  // plaines enneigées
        ] {
            assert_eq!(
                foliage_color_from_table(t, d),
                Some(want),
                "feuillage ({t}, {d}) → #{want:06X}"
            );
        }
    }

    /// Mélange des biomes (`ClientLevel.calculateBlockTint`) sur un mock
    /// déterministe : rayon 0 = colonne seule, rayon 1 = 3×3, rayon 2 = 5×5,
    /// moyenne **uniforme** avec division entière par (2r+1)².
    #[test]
    fn melange_biomes_rayon_0_1_2_mock() {
        let sample = |dx: i32, dz: i32| -> Option<u32> {
            Some(match (dx, dz) {
                (0, 0) => 0x640000,  // 100, 0, 0
                (1, 0) => 0x00C800,  // 0, 200, 0
                (-1, 0) => 0x000064, // 0, 0, 100
                (0, 1) => 0x646464,  // 100, 100, 100
                (0, -1) => 0xC8C8C8, // 200, 200, 200
                (1, 1) => 0x0A141E,  // 10, 20, 30
                (-1, -1) => 0x28323C, // 40, 50, 60
                (2, 0) => 0x0F1E2D,  // 15, 30, 45
                _ => 0x000000,
            })
        };
        // Rayon 0 : `getBiome(pos)` + `getColor` sans moyenne.
        assert_eq!(calculate_block_tint(0, sample), Some(0x640000));
        // Rayon 1 (3×3) : sommes (450, 570, 490) / 9 = (50, 63, 54).
        assert_eq!(calculate_block_tint(1, sample), Some(0x323F36));
        // Rayon 2 (5×5) : + (15, 30, 45) aux sommes → /25 = (18, 24, 21).
        assert_eq!(calculate_block_tint(2, sample), Some(0x121815));
    }

    /// Rayon borné à 0..=7 (comme `OptionInstance.IntRange(0, 7)`) et
    /// échantillon manquant → pas de mélange (`None`).
    #[test]
    fn melange_biomes_bornes_et_echantillon_manquant() {
        let mut calls = 0usize;
        let center = calculate_block_tint(-3, |_, _| {
            calls += 1;
            Some(0xABCDEF)
        });
        assert_eq!(center, Some(0xABCDEF));
        assert_eq!(calls, 1, "rayon négatif borné à 0");

        let mut calls = 0usize;
        let _ = calculate_block_tint(99, |_, _| {
            calls += 1;
            Some(0x010203)
        });
        assert_eq!(calls, 15 * 15, "rayon > 7 borné à 7 → (2·7+1)² échantillons");

        let missing = calculate_block_tint(1, |dx, dz| {
            if (dx, dz) == (1, -1) {
                None
            } else {
                Some(0xFFFFFF)
            }
        });
        assert_eq!(missing, None);
    }

    /// `Biome.getGrassColor` par biome (JSON 1.20.1) : table + overrides.
    #[test]
    fn couleur_herbe_par_biome() {
        let cases = [
            ("minecraft:plains", 0x91BD59),
            ("minecraft:jungle", 0x59C93C),
            ("minecraft:forest", 0x79C05A),
            ("minecraft:desert", 0xBFB755),
            ("minecraft:savanna", 0xBFB755),
            ("minecraft:taiga", 0x86B783),
            ("minecraft:snowy_plains", 0x80B497),
            // Override explicite du JSON (`effects.grass_color`).
            ("minecraft:badlands", 0x90814D),
            ("minecraft:eroded_badlands", 0x90814D),
            ("minecraft:wooded_badlands", 0x90814D),
            ("minecraft:cherry_grove", 0xB6DB61),
            // Modificateur Vanilla appliqué après le calcul : forêt sombre.
            ("minecraft:dark_forest", 0x507A32),
        ];
        for (key, want) in cases {
            let biome = biome_of(key);
            assert_eq!(
                grass_color_of(biome, 0, 0),
                Some(want),
                "herbe {key} → #{want:06X}"
            );
        }
    }

    /// `GrassColorModifier.SWAMP` : deux valeurs selon `BIOME_INFO_NOISE`
    /// (graine 2345), comme Vanilla — jamais la couleur de la table.
    #[test]
    fn modificateur_marais_deux_valeurs() {
        for key in ["minecraft:swamp", "minecraft:mangrove_swamp"] {
            let biome = biome_of(key);
            let mut seen = std::collections::HashSet::new();
            for x in (0..2048).step_by(37) {
                let c = grass_color_of(biome, x, x / 3).unwrap();
                assert!(
                    c == SWAMP_GRASS_COLOR || c == SWAMP_GRASS_COLOR_DARK,
                    "{key} : #{c:06X} hors des deux couleurs du marais"
                );
                seen.insert(c);
            }
            assert_eq!(seen.len(), 2, "{key} : les deux taches doivent apparaître");
        }
    }

    /// `Biome.getFoliageColor` : overrides (`swamp`, `mangrove_swamp`,
    /// badlands) sinon table.
    #[test]
    fn couleur_feuillage_par_biome() {
        let cases = [
            ("minecraft:plains", 0x77AB2F),
            ("minecraft:forest", 0x59AE30),
            ("minecraft:dark_forest", 0x59AE30),
            ("minecraft:swamp", 0x6A7039),
            ("minecraft:mangrove_swamp", 0x8DB127),
            ("minecraft:badlands", 0x9E814D),
            ("minecraft:cherry_grove", 0xB6DB61),
        ];
        for (key, want) in cases {
            assert_eq!(
                foliage_color_of(biome_of(key)),
                Some(want),
                "feuillage {key} → #{want:06X}"
            );
        }
    }

    /// `Biome.getWaterColor` : les overrides des JSON (océans, marais, …).
    #[test]
    fn couleur_eau_par_biome() {
        assert_eq!(
            water_color_of(biome_of("minecraft:plains")),
            DEFAULT_WATER_COLOR
        );
        assert_eq!(
            water_color_of(biome_of("minecraft:ocean")),
            DEFAULT_WATER_COLOR
        );
        assert_eq!(water_color_of(biome_of("minecraft:warm_ocean")), 0x43D5EE);
        assert_eq!(water_color_of(biome_of("minecraft:frozen_ocean")), 0x3938C9);
        assert_eq!(water_color_of(biome_of("minecraft:swamp")), 0x617B64);
    }

    /// Groupes de blocs `BlockColors` : herbe (dessus seulement pour le bloc
    /// d'herbe), feuillage, constantes sapin/bouleau/nénuphar, eau.
    #[test]
    fn classes_de_teinte_par_bloc() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let id = |name: &str| crate::minecraft_data::id_by_name(name).unwrap();
        assert_eq!(tint_class(id("grass_block")), TintClass::GrassTop);
        assert_eq!(tint_class(id("grass")), TintClass::Grass);
        assert_eq!(tint_class(id("tall_grass")), TintClass::Grass);
        assert_eq!(tint_class(id("fern")), TintClass::Grass);
        assert_eq!(tint_class(id("large_fern")), TintClass::Grass);
        assert_eq!(tint_class(id("sugar_cane")), TintClass::Grass);
        assert_eq!(tint_class(id("oak_leaves")), TintClass::Foliage);
        assert_eq!(tint_class(id("jungle_leaves")), TintClass::Foliage);
        assert_eq!(tint_class(id("vine")), TintClass::Foliage);
        assert_eq!(tint_class(id("spruce_leaves")), TintClass::Evergreen);
        assert_eq!(tint_class(id("birch_leaves")), TintClass::Birch);
        assert_eq!(tint_class(id("water")), TintClass::Water);
        assert_eq!(tint_class(id("lily_pad")), TintClass::LilyPad);
        // Non teintés (textures déjà colorées, comme Vanilla).
        assert_eq!(tint_class(id("cherry_leaves")), TintClass::None);
        assert_eq!(tint_class(id("stone")), TintClass::None);
        // Déterministe (cache).
        assert_eq!(tint_class(id("oak_leaves")), TintClass::Foliage);
    }

    /// Teintes d'une colonne : `ChunkBiomeTints` = couleurs du biome résolu à
    /// la surface, et `None` sans graine (repli registre).
    #[test]
    fn cache_de_colonne_resout_le_biome_de_surface() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut world = crate::world::world::World::with_seed(42);
        let arc = world.get_or_create_chunk(0, 0);
        let chunk = arc.lock().unwrap();

        let tints = ChunkBiomeTints::new(&chunk, Some(42));
        // Surface Vanilla de la colonne (premier bloc non-air).
        let min_y = crate::world::gen::world_gen_rc(42).unwrap().settings.min_y;
        let y = (0..CHUNK_SIZE_Y)
            .rev()
            .find(|&y| chunk.get_block(3, y, 5) != BLOCK_AIR)
            .unwrap();
        let biome = crate::world::gen::worldgen_biome_at_fiddled(42, 3, y as i32 + min_y, 5)
            .and_then(biome::biome)
            .unwrap();
        let col = tints.column(3, 5).expect("colonne résolue");
        // `ClientLevel.calculateBlockTint` : moyenne 5×5 (`biomeBlendRadius`
        // par défaut 2) des couleurs autour de la colonne.
        let avg = |resolver: &dyn Fn(&Biome, i32, i32) -> Option<u32>| -> Option<u32> {
            let mut sums = [0u32; 3];
            let mut n = 0u32;
            for dz in -2..=2i32 {
                for dx in -2..=2i32 {
                    let (x, z) = (3 + dx, 5 + dz);
                    let b = crate::world::gen::worldgen_biome_at_fiddled(
                        42,
                        x,
                        y as i32 + min_y,
                        z,
                    )
                    .and_then(biome::biome)?;
                    let Some(color) = resolver(b, x, z) else {
                        continue;
                    };
                    sums[0] += (color >> 16) & 0xFF;
                    sums[1] += (color >> 8) & 0xFF;
                    sums[2] += color & 0xFF;
                    n += 1;
                }
            }
            (n > 0).then(|| {
                ((sums[0] / n) << 16) | ((sums[1] / n) << 8) | (sums[2] / n)
            })
        };
        let grass = avg(&|b, x, z| grass_color_of(b, x, z)).map(color_tint);
        let foliage = avg(&|b, _, _| foliage_color_of(b)).map(color_tint);
        let water = avg(&|b, _, _| Some(water_color_of(b)))
            .map(color_tint)
            .expect("eau");
        assert_eq!(col.grass, grass);
        assert_eq!(col.foliage, foliage);
        assert_eq!(col.water, water);
        assert_eq!(col.biome, biome.key);

        // Sans graine : aucune teinte de biome (repli registre).
        let none = ChunkBiomeTints::new(&chunk, None);
        assert!(none.column(3, 5).is_none());
        assert_eq!(none.face_tint(BLOCK_AIR, 3, 5, Face::Up), None);
    }

    use std::path::PathBuf;

    use crate::world::gen::dimension::Dimension;
    use crate::world::java::JavaWorld;
    use crate::world::java_chunk::{JavaChunkData, JavaChunkSource};

    fn corpus_dir(name: &str) -> Option<PathBuf> {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("test_worlds")
            .join(name);
        dir.join("level.dat").is_file().then_some(dir)
    }

    /// Données Java du chunk (0,0) d'une région, reconstruites via le chemin de
    /// production `JavaChunkData::from_root`.
    fn java_data_0_0(dir: &std::path::Path, region_rel: &str) -> JavaChunkData {
        let path = mc_anvil::region::region_path(&dir.join(region_rel), 0, 0);
        let region = mc_anvil::region::RegionFile::open(&path).expect("région");
        let record = region.read_chunk(0, 0).expect("lecture").expect("chunk");
        JavaChunkData::from_root(&record.nbt.tag, JavaChunkSource::default())
    }

    fn index_quart(x: usize, z: usize, world_y: i32) -> usize {
        let y = (world_y.rem_euclid(16) / 4) as usize;
        y * 16 + (z / 4) * 4 + (x / 4)
    }

    /// **Chunk Java Overworld** : les teintes viennent de la palette Anvil, pas
    /// de la génération du moteur (ici sans graine, donc `worldgen` impossible).
    #[test]
    fn teintes_biome_java_overworld_utilisent_la_palette() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let Some(dir) = corpus_dir("Minecraft_Rust") else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        let java = JavaWorld::open(&dir).expect("ouverture du monde Java");
        let mut chunk = java
            .load_chunk(0, 0, Dimension::Overworld)
            .expect("chunk (0,0) Overworld");
        chunk.set_java_data(java_data_0_0(&dir, "region"));

        // Sans graine : seule la palette Java peut résoudre une teinte.
        let sections = chunk.java_biome_sections().expect("palette Java décodée");
        let tints = ChunkBiomeTints::new(&chunk, None);
        let radius = biome_blend_radius().clamp(0, MAX_BIOME_BLEND_RADIUS);
        let mut counts: HashMap<&'static str, usize> = HashMap::new();
        let mut resolved = 0usize;
        for x in 0..CHUNK_SIZE_X {
            for z in 0..CHUNK_SIZE_Z {
                let Some(col) = tints.column(x, z) else {
                    continue;
                };
                resolved += 1;
                *counts.entry(col.biome).or_insert(0) += 1;

                let biome = biome_of(col.biome);
                let wx = chunk.chunk_x * CHUNK_SIZE_X as i32 + x as i32;
                let wz = chunk.chunk_z * CHUNK_SIZE_Z as i32 + z as i32;
                // Même mélange (2r+1)² que le mesher : échantillons dans le
                // chunk lus dans la palette Anvil, hors chunk (voisin non
                // chargé dans ce test) repli sur le biome de la colonne.
                let local_y = chunk.highest_non_air_y(x, z).expect("surface");
                let (mut gr, mut gg, mut gb) = (0u32, 0u32, 0u32);
                let (mut fr, mut fg, mut fb) = (0u32, 0u32, 0u32);
                let (mut wr, mut wg, mut wb) = (0u32, 0u32, 0u32);
                let mut total = 0u32;
                for dz in -radius..=radius {
                    for dx in -radius..=radius {
                        let (px, pz) = (x as i32 + dx, z as i32 + dz);
                        let b = if (0..CHUNK_SIZE_X as i32).contains(&px)
                            && (0..CHUNK_SIZE_Z as i32).contains(&pz)
                        {
                            java_biome_from_sections(
                                &sections,
                                px as usize,
                                pz as usize,
                                local_y,
                            )
                            .map(|(_, b)| b)
                            .unwrap_or(biome)
                        } else {
                            biome
                        };
                        let g = grass_color_of(b, wx + dx, wz + dz).expect("herbe");
                        gr += (g >> 16) & 0xFF;
                        gg += (g >> 8) & 0xFF;
                        gb += g & 0xFF;
                        let f = foliage_color_of(b).expect("feuillage");
                        fr += (f >> 16) & 0xFF;
                        fg += (f >> 8) & 0xFF;
                        fb += f & 0xFF;
                        let w = water_color_of(b);
                        wr += (w >> 16) & 0xFF;
                        wg += (w >> 8) & 0xFF;
                        wb += w & 0xFF;
                        total += 1;
                    }
                }
                let avg = |r: u32, g: u32, b: u32| {
                    color_tint(((r / total) << 16) | ((g / total) << 8) | (b / total))
                };
                assert_eq!(col.grass, Some(avg(gr, gg, gb)));
                assert_eq!(col.foliage, Some(avg(fr, fg, fb)));
                assert_eq!(col.water, avg(wr, wg, wb));
            }
        }
        assert!(resolved > 0, "aucune colonne résolue");
        let (dominant, _) = counts
            .into_iter()
            .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(a.0)))
            .expect("biome dominant");
        assert!(
            dominant == "minecraft:frozen_ocean" || dominant == "minecraft:cold_ocean",
            "biome dominant = {dominant}"
        );
    }

    /// **Chunk Java Nether** (corpus multidimensionnel) : le `section_y` déduit
    /// correspond au vrai `sections[].Y` du NBT, et le biome résolu est celui de
    /// la palette à la section de surface — pas une section décalée.
    #[test]
    fn teintes_biome_java_nether_sections_non_decalees() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let Some(dir) = corpus_dir("Minecraft_Rust_Multidim") else {
            eprintln!("corpus multidimensionnel absent — test ignoré");
            return;
        };
        let java = JavaWorld::open(&dir).expect("ouverture du monde Java");
        let Some(chunk) = java.load_chunk(0, 0, Dimension::Nether) else {
            eprintln!("chunk Nether (0,0) absent — test ignoré");
            return;
        };
        let data = java_data_0_0(&dir, "DIM-1/region");
        let raw_sections = data_root_sections(&dir, "DIM-1/region");
        let real = java_biomes::parse_biomes_from_sections(&raw_sections);
        assert!(!real.is_empty(), "sections Nether décodées");
        assert_eq!(real.first().unwrap().section_y, 0, "Nether commence à Y=0");
        assert_eq!(
            real.iter().map(|s| s.section_y).collect::<Vec<_>>(),
            java_biomes::parse_biomes(&data)
                .iter()
                .map(|s| s.section_y)
                .collect::<Vec<_>>(),
            "section_y déduit = Y réel du NBT"
        );

        let tints = ChunkBiomeTints::new(&chunk, None);
        let mut checked = 0usize;
        for x in 0..CHUNK_SIZE_X {
            for z in 0..CHUNK_SIZE_Z {
                let Some(col) = tints.column(x, z) else {
                    continue;
                };
                let local_y = (0..CHUNK_SIZE_Y)
                    .rev()
                    .find(|&y| chunk.get_block(x, y, z) != BLOCK_AIR)
                    .expect("surface");
                let world_y = local_y as i32 + MIN_BUILD_HEIGHT;
                let section = real
                    .iter()
                    .find(|s| s.section_y == world_y.div_euclid(16))
                    .unwrap_or_else(|| {
                        panic!(
                            "section {} absente (y Java {world_y})",
                            world_y.div_euclid(16)
                        )
                    });
                let value = section.values[index_quart(x, z, world_y)] as usize;
                let expected = &section.palette[value];
                assert_eq!(col.biome, expected, "colonne ({x}, {z})");
                checked += 1;
            }
        }
        assert!(checked > 0, "aucune colonne Nether résolue");
    }

    /// **Mesure reproductible** (`#[ignore]`) : résolution à froid des teintes
    /// (5×5 `biomeBlendRadius` par défaut) sur 16 chunks natifs distincts
    /// (256 colonnes chacun). À lancer avec
    /// `cargo test --bin minecraft_rs --profile test bench_teintes_froides_16_chunks -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bench_teintes_froides_16_chunks() {
        use std::time::Instant;
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        clear_native_column_cache();
        // 16 colonnes préparées avec une surface à y=100, coordonnées fraîches.
        let mut chunks = Vec::new();
        for cz in 0..4 {
            for cx in 0..4 {
                let mut chunk = Chunk::new(1000 + cx, 1000 + cz);
                for x in 0..CHUNK_SIZE_X {
                    for z in 0..CHUNK_SIZE_Z {
                        chunk.set_block(x, 100, z, crate::world::gen::blocks::BLOCK_STONE);
                    }
                }
                chunks.push(chunk);
            }
        }
        let t = Instant::now();
        let mut resolved = 0usize;
        for chunk in &chunks {
            let tints = ChunkBiomeTints::new(chunk, Some(42));
            for x in 0..CHUNK_SIZE_X {
                for z in 0..CHUNK_SIZE_Z {
                    if let Some(col) = tints.column(x, z) {
                        std::hint::black_box(col);
                        resolved += 1;
                    }
                }
            }
        }
        let elapsed = t.elapsed();
        println!(
            "bench teintes froides : 16 chunks ({resolved} colonnes) en {elapsed:?} ({:.2} ms/chunk)",
            elapsed.as_secs_f64() * 1000.0 / 16.0
        );
        assert_eq!(resolved, 16 * CHUNK_SIZE_X * CHUNK_SIZE_Z);
    }

    /// Le cache quantifié `face_tint_packed` est bit à bit identique à
    /// `face_tint` suivi de `pack_tint` (chemin chaud du mesher greedy) pour
    /// toutes les classes de teinte, faces et colonnes, y compris au second
    /// appel (cache `packed_columns`).
    #[test]
    fn teinte_packed_egale_teinte_flottante() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut world = crate::world::world::World::with_seed(42);
        let arc = world.get_or_create_chunk(0, 0);
        let chunk = arc.lock().unwrap();
        let tints = ChunkBiomeTints::new(&chunk, Some(42));
        let id = |name: &str| crate::minecraft_data::id_by_name(name).unwrap();
        for name in [
            "grass_block",
            "grass",
            "tall_grass",
            "oak_leaves",
            "spruce_leaves",
            "birch_leaves",
            "water",
            "lily_pad",
            "stone",
        ] {
            let block = id(name);
            for &face in &Face::ALL {
                for &(x, z) in &[(0usize, 0usize), (3, 5), (7, 13), (15, 15)] {
                    let expected = tints
                        .face_tint(block, x, z, face)
                        .map(pack_tint_rgb_u8);
                    for pass in 0..2 {
                        let got = tints.face_tint_packed(block, x, z, face);
                        assert_eq!(
                            got, expected,
                            "{name} face {face:?} colonne ({x},{z}) passe {pass}"
                        );
                    }
                }
            }
        }
    }

    /// Liste brute `sections` du NBT du chunk (0,0) d'une région.
    fn data_root_sections(dir: &std::path::Path, region_rel: &str) -> Vec<mc_anvil::nbt::Tag> {
        let path = mc_anvil::region::region_path(&dir.join(region_rel), 0, 0);
        let region = mc_anvil::region::RegionFile::open(&path).expect("région");
        let record = region.read_chunk(0, 0).expect("lecture").expect("chunk");
        record
            .nbt
            .tag
            .get("sections")
            .and_then(|t| t.as_list())
            .map(|s| s.to_vec())
            .unwrap_or_default()
    }
    /// Mesure reproductible (ignorée) : 2 000 clés de colonnes natives (graine,
    /// x, z, y, rayon) puis 200 000 recherches `get` : SipHash par défaut contre
    /// `ChunkHasher` (`NativeColumnMap`).
    #[test]
    #[ignore = "benchmark long"]
    fn bench_native_column_cache_hachage() {
        let keys: Vec<NativeColumnKey> = (0..2000i32)
            .map(|i| (42i64, i * 16, -(i % 37) * 16, 64 + (i % 80), 2 + (i % 3)))
            .collect();
        let tint = ColumnTint {
            grass: Some([0.3, 0.7, 0.2]),
            foliage: Some([0.2, 0.6, 0.1]),
            water: [0.1, 0.3, 0.8],
            biome: "minecraft:plains",
        };
        let iterations = 200_000usize;
        let mut best_slow = f64::MAX;
        let mut best_fast = f64::MAX;
        for _ in 0..3 {
            let mut slow: HashMap<NativeColumnKey, ColumnTint> = HashMap::new();
            for k in &keys {
                slow.insert(*k, tint);
            }
            let t = std::time::Instant::now();
            let mut acc = 0.0f32;
            for i in 0..iterations {
                let v = slow.get(&keys[i % keys.len()]).expect("clé");
                acc += v.water[0];
            }
            std::hint::black_box(acc);
            best_slow = best_slow.min(t.elapsed().as_secs_f64());

            let mut fast: NativeColumnMap = NativeColumnMap::default();
            for k in &keys {
                fast.insert(*k, tint);
            }
            let t = std::time::Instant::now();
            let mut acc = 0.0f32;
            for i in 0..iterations {
                let v = fast.get(&keys[i % keys.len()]).expect("clé");
                acc += v.water[0];
            }
            std::hint::black_box(acc);
            best_fast = best_fast.min(t.elapsed().as_secs_f64());
        }
        println!(
            "[bench native column cache] {iterations} recherches : SipHash {:.2} ms → ChunkHasher {:.2} ms (×{:.2})",
            best_slow * 1000.0,
            best_fast * 1000.0,
            best_slow / best_fast.max(1e-9)
        );
    }
    /// Chunks Java voisins : le mélange `biomeBlendRadius` lit les palettes
    /// Anvil des chunks de la couronne 3×3 (`JavaBiomeNeighborhood` fourni par
    /// `World::java_biome_neighborhood`), comme `BiomeManager` côté client.
    #[test]
    fn melange_biomes_java_entre_chunks_voisins() {
        use crate::world::java_chunk::JavaChunkData;
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let stone = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("stone").expect("stone"),
        );
        let make = |cx: i32, biome_key: &str| {
            let mut chunk = Chunk::new(cx, 0);
            for z in 0..CHUNK_SIZE_Z {
                for x in 0..CHUNK_SIZE_X {
                    chunk.set_state(x, 100, z, stone);
                }
            }
            // Surface locale y=100 → y Java 36 → section 2.
            let data = JavaChunkData {
                biomes_raw: vec![mc_anvil::nbt::Tag::Compound(vec![(
                    "palette".to_string(),
                    mc_anvil::nbt::Tag::List {
                        elem_type: 8,
                        items: vec![mc_anvil::nbt::Tag::String(biome_key.to_string())],
                    },
                )])],
                biome_section_y: vec![2],
                min_section_y: Some(-4),
                ..JavaChunkData::default()
            };
            chunk.set_java_data(data);
            chunk
        };
        let c0 = make(0, "minecraft:plains");
        let c1 = make(1, "minecraft:desert");
        let mut world = crate::world::world::World::with_seed(1);
        world
            .chunks
            .insert((0, 0), Arc::new(std::sync::Mutex::new(c0)));
        world
            .chunks
            .insert((1, 0), Arc::new(std::sync::Mutex::new(c1)));
        let neighborhood = world.java_biome_neighborhood((0, 0));
        let arc = world.chunks.get(&(0, 0)).unwrap().clone();
        let chunk = arc.lock().unwrap();
        let tints = ChunkBiomeTints::with_java_neighborhood(&chunk, None, neighborhood);
        let radius = biome_blend_radius().clamp(0, MAX_BIOME_BLEND_RADIUS);
        let plains = biome_of("minecraft:plains");
        let desert = biome_of("minecraft:desert");
        // Colonne loin de la frontière : teinte pure du biome local.
        let interior = tints.column(7, 7).expect("colonne intérieure");
        assert_eq!(
            interior.grass,
            grass_color_of(plains, 7, 7).map(color_tint),
            "intérieur sans voisin"
        );
        if radius == 0 {
            return;
        }
        // Colonne x=15, z=7 : la fenêtre (2r+1)² déborde sur le chunk (1,0)
        // au biome désert. La moyenne uniforme est exactement celle des
        // fonctions de couleur Vanilla sur les deux biomes.
        let (mut gr, mut gg, mut gb, mut total) = (0u32, 0u32, 0u32, 0u32);
        for dz in -radius..=radius {
            for dx in -radius..=radius {
                let (px, pz) = (15 + dx, 7 + dz);
                let b = if px >= 16 { desert } else { plains };
                let c = grass_color_of(b, px, pz).expect("couleur herbe");
                gr += (c >> 16) & 0xFF;
                gg += (c >> 8) & 0xFF;
                gb += c & 0xFF;
                total += 1;
            }
        }
        let expected = color_tint(
            ((gr / total) << 16) | ((gg / total) << 8) | (gb / total),
        );
        let edge = tints.column(15, 7).expect("colonne frontière");
        assert_eq!(
            edge.grass,
            Some(expected),
            "mélange Java 5×5 entre plains et desert"
        );
        assert_ne!(
            edge.grass, interior.grass,
            "la frontière est bien mélangée avec le biome voisin"
        );
    }

}

