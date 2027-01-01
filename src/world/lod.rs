// world/lod.rs — Couche LOD (niveau de détail) pour le rendu lointain.
//
// Objectif : permettre au moteur de dessiner un terrain **au-delà** de la
// distance de rendu pleine résolution (style Distant Horizons / Bobbie) sans
// générer ni mailler 98 304 voxels par colonne. Chaque colonne 16×16 est
// échantillonnée sur une grille grossière (`stride` = 1, 2, 4, 8 ou 16 blocs),
// puis convertie en un mesh de relief :
//
//   - une **face supérieure** par cellule (sol opaque le plus haut, ou
//     surface d'eau/lave si un fluide surmonte le sol), fusionnée en rectangles
//     gloutons quand hauteur *et* couleur sont identiques ;
//   - des **flancs verticaux** sur les ruptures de hauteur entre cellules
//     (falaises), fusionnés le long des arêtes ;
//   - une **jupe** (`LOD_SKIRT_DEPTH`) sur le pourtour de la colonne pour
//     masquer les fissures entre deux colonnes LOD voisines de hauteurs
//     différentes.
//
// La couleur d'une cellule utilise la couleur de carte Vanilla
// (`world::map::map_color_of_state` + `MapColor.Brightness`), remplacée par
// la teinte de biome Vanilla (`ChunkBiomeTints`/`BiomeColors`) pour les
// blocs teintés de la surface (dessus d'herbe, feuilles, eau, nénuphar), avec
// un ombrage par orientation (dessus 1,0 ; flancs N/S 0,8 ; flancs E/O 0,65).
// Le maillage est **pur et déterministe** (aucun accès GPU), donc exécutable
// dans les workers de streaming en arrière-plan : seule la lecture du
// `Chunk` est nécessaire, le cache `LodStore` borne la mémoire côté thread
// principal.
// Les colonnes lointaines (sans chunk chargé) sont générées par
// `world::lod_worker` sur des threads dédiés puis mises en cache dans
// `LodStore` avant téléversement.
//
// Parité 1:1 : la résolution pleine (`LodSettings::stride_at` renvoie `None`)
// reste le maillage habituel par section 16³ (`render`/`AsyncMesher`) ; la LOD
// ne prend le relais qu'au-delà de `near_radius`, puis passe à 2×, 4× et 8×.
//
// Rendu : la couche GPU `render::lod_render` consomme ce module (buffers
// `LodVertex`/indices par colonne, pipeline wgpu, origines en storage buffer,
// culling frustum + brouillard, budget de constructions par frame).
//
// Écarts documentés (aucune invention) :
//   - le maillage échantillonne le **centre** de chaque cellule (pas de
//     moyenne sur l'empreinte) ; la surface retenue est le premier bloc
//     solide depuis le haut : opaque, **feuilles/lianes** (canopée, teintée
//     du feuillage du biome) ou **couche de neige/poudreuse** (hauteur
//     `layers / 8`, non teintée), hors eau/lave prises comme fluides. Les
//     plantes, vitres et clôtures restent ignorées (le sol en dessous est
//     retenu) ;
//   - la teinte de biome s'applique comme **couleur pleine** du bloc teinté
//     (herbe/feuillage/eau/nénuphar, `BlockColors`) : la luminance moyenne de
//     la texture Vanilla n'est pas multipliée (pas d'atlas dans les workers),
//     et un bloc teinté sur ses côtés (feuilles, eau) réutilise la teinte du
//     dessus pour ses flancs ; sans graine ni surcharge `/fillbiome`
//     (worldgen indisponible), la couleur de carte reste le repli ;
//   - le relief du dessous (grottes, surplombs) n'est pas représenté : la LOD
//     est une coque de surface vue de loin ;
//   - l'éclairage est échantillonné en **un point par cellule** (air au-dessus
//     de la surface, `sky << 4 | block`) et appliqué par la lightmap côté
//     shader (`lod.wgsl`), au lieu d'une lumière par sommet du mesher complet ;
//     les flancs d'une cellule réutilisent la lumière de sa surface ;
//   - au-delà des chunks chargés, `build_worldgen_column_lod` échantillonne le
//     worldgen (hauteur de surface + biome, sans générer le chunk) pour les
//     colonnes lointaines : la palette de surface y est approchée par biome
//     (herbe/sable/neige/pierre, **herbe et eau teintées par le biome** comme
//     les chunks chargés, eau pour toute colonne Overworld sous le niveau de
//     la mer (biome quelconque, comme l'aquifère global) ; Nether :
//     netherrack et lave sous le niveau de la mer
//     de lave), le toit de bedrock du Nether (`5` dernières couches) est
//     ignoré pour exposer le terrain réel, et les structures/features (dont
//     la canopée des forêts lointaines) ne sont pas représentées ;
//   - la coordonnée `y` d'un mesh LOD est l'index local du chunk (0..384,
//     convention du mesher pleine résolution), sans décalage `min_y`.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};

use crate::world::block::{block_of_state, default_state, property};
use crate::world::chunk::{
    Chunk, Face, BLOCK_GRASS_BLOCK, BLOCK_LAVA, BLOCK_SAND, BLOCK_SNOW_BLOCK, BLOCK_STONE,
    BLOCK_WATER, CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z,
};
use crate::world::map::{calculate_rgb_color, map_color_of_state, Brightness};
use crate::world::mesher::biome_color::{
    grass_color_of, water_color_of, ChunkBiomeTints,
};
use crate::world::world::{ChunkKey, ChunkValueMap, World};

/// Profondeur de la jupe de bord d'une colonne LOD, en blocs.
pub const LOD_SKIRT_DEPTH: f32 = 16.0;

/// Stride maximal (une cellule = la colonne entière 16×16).
pub const LOD_MAX_STRIDE: u8 = 16;

/// Budget mémoire par défaut du cache LOD (64 Mio).
pub const DEFAULT_LOD_MEMORY_BUDGET: usize = 64 * 1024 * 1024;

/// Seuil de comparaison de hauteurs (évite les flancs de bruit flottant).
const HEIGHT_EPS: f32 = 0.001;

/// Niveaux de résolution LOD : `stride` blocs par cellule (diviseur de 16).
///
/// Une valeur `None` de [`LodSettings::stride_at`] signifie « pas de LOD » :
/// la colonne est rendue par le maillage pleine résolution habituel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LodSettings {
    /// Active la sélection LOD (faux = toujours pleine résolution).
    pub enabled: bool,
    /// Rayon (en chunks, distance de Chebyshev) rendu en pleine résolution.
    pub near_radius: i32,
    /// Fin de la bande stride 2×.
    pub mid_radius: i32,
    /// Fin de la bande stride 4×.
    pub far_radius: i32,
    /// Fin de la bande stride 8× (au-delà : plus de LOD).
    pub max_radius: i32,
    /// Budget mémoire du cache (`LodStore`).
    pub memory_budget_bytes: usize,
}

impl Default for LodSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            near_radius: 16,
            mid_radius: 48,
            far_radius: 96,
            max_radius: 192,
            memory_budget_bytes: DEFAULT_LOD_MEMORY_BUDGET,
        }
    }
}

impl LodSettings {
    /// Normalise les rayons pour garantir `0 ≤ near ≤ mid ≤ far ≤ max`.
    pub fn sanitized(mut self) -> Self {
        self.near_radius = self.near_radius.max(0);
        self.mid_radius = self.mid_radius.max(self.near_radius);
        self.far_radius = self.far_radius.max(self.mid_radius);
        self.max_radius = self.max_radius.max(self.far_radius);
        self
    }

    /// Stride LOD pour une colonne à `(dx, dz)` chunks du centre.
    ///
    /// `None` = pleine résolution (dans `near_radius`, ou hors `max_radius`,
    /// ou LOD désactivée). Sinon `Some(2 | 4 | 8)`.
    pub fn stride_at(&self, dx: i32, dz: i32) -> Option<u8> {
        if !self.enabled {
            return None;
        }
        let s = self.sanitized();
        let d = dx.abs().max(dz.abs());
        if d <= s.near_radius || d > s.max_radius {
            None
        } else if d <= s.mid_radius {
            Some(2)
        } else if d <= s.far_radius {
            Some(4)
        } else {
            Some(8)
        }
    }

    /// Stride pour une clé de colonne relative à `center`.
    pub fn stride_for_key(&self, center: ChunkKey, key: ChunkKey) -> Option<u8> {
        self.stride_at(key.0 - center.0, key.1 - center.1)
    }
}

/// Normalise un stride arbitraire en puissance de deux dans `1..=16`.
#[inline]
pub fn normalize_stride(stride: u8) -> u8 {
    stride.clamp(1, LOD_MAX_STRIDE).next_power_of_two().min(LOD_MAX_STRIDE)
}

/// Sommet LOD compact (16 octets) : position locale à la colonne
/// (`x`, `z` dans `0..=16`, `y` en coordonnée monde), couleur RGB de carte
/// (`color[0..3]`) et lumière packée Vanilla dans l'octet alpha
/// (`sky << 4 | block`, `color[3]`). Le shader `lod.wgsl` décode cet octet et
/// échantillonne la lightmap (jour/nuit, pluie, torches/lave), comme les
/// sommets `GreedyVertex` du mesher complet.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct LodVertex {
    pub position: [f32; 3],
    /// `[r, g, b, lumière_packée]` (alpha = `sky << 4 | block`).
    pub color: [u8; 4],
}

/// Nombre d'octets d'un sommet LOD (layout GPU compact).
pub const LOD_VERTEX_BYTES: usize = std::mem::size_of::<LodVertex>();
const _: () = assert!(LOD_VERTEX_BYTES == 16);

/// Mesh LOD d'une colonne 16×16.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LodMesh {
    /// Sommets (coordonnées locales à la colonne, `y` monde).
    pub vertices: Vec<LodVertex>,
    /// Indices de triangles (listes de 3, deux triangles par quad).
    pub indices: Vec<u32>,
    /// Résolution utilisée (1, 2, 4, 8 ou 16 blocs par cellule).
    pub stride: u8,
    /// Révision de la colonne source au moment de l'extraction.
    pub revision: u64,
    /// Borne verticale basse des sommets (coordonnée monde).
    pub min_y: f32,
    /// Borne verticale haute des sommets (coordonnée monde).
    pub max_y: f32,
}

impl LodMesh {
    /// Nombre de quads (deux triangles chacun).
    pub fn quad_count(&self) -> usize {
        self.indices.len() / 6
    }

    /// Nombre de triangles.
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    /// Vrai si le mesh ne contient aucune géométrie.
    pub fn is_empty(&self) -> bool {
        self.indices.is_empty() || self.vertices.is_empty()
    }

    /// Empreinte mémoire CPU du mesh (sommets + indices + en-tête), calculée
    /// sur la **capacité** allouée des `Vec` : le budget du cache reflète la
    /// mémoire réellement retenue par une colonne.
    pub fn byte_size(&self) -> usize {
        std::mem::size_of::<LodMesh>()
            + self.vertices.capacity() * LOD_VERTEX_BYTES
            + self.indices.capacity() * std::mem::size_of::<u32>()
    }
}

#[derive(Clone, Copy, Debug)]
struct LodCell {
    /// Altitude de la surface visible (dessus du bloc de sol, ou surface du
    /// fluide à `y + 0.875`).
    top_y: f32,
    /// Couleur RVB de la surface (couleur de carte du bloc, sans ombrage).
    rgb: [u8; 3],
    /// Lumière packée échantillonnée (`sky << 4 | block`).
    light: u8,
}

/// Tampons réutilisés par thread pour la construction des colonnes LOD
/// (grille de cellules, masque de fusion, points et hauteurs worldgen).
/// Le mesh final garde son propre `Vec` déplacé (pas de copie) et compacté
/// une seule fois par `shrink_to_fit`, comme avant.
/// Mur vertical candidat précalculé : `(top_y, bottom_y, rgb ombré, lumière)`.
type LodWall = (f32, f32, [u8; 3], u8);

#[derive(Default)]
struct LodScratch {
    grid: Vec<Option<LodCell>>,
    used: Vec<bool>,
    walls: Vec<Option<LodWall>>,
    points: Vec<(i32, i32)>,
    heights: Vec<i32>,
    height_cells: Vec<Vec<crate::world::gen::chunk_gen::HeightBatchedPending>>,
}

thread_local! {
    static LOD_SCRATCH: std::cell::RefCell<LodScratch> =
        std::cell::RefCell::new(LodScratch::default());
}

/// Emprunte le scratch du thread (et le restitue après `f`).
fn with_lod_scratch<R>(f: impl FnOnce(&mut LodScratch) -> R) -> R {
    let mut scratch = LOD_SCRATCH.with(|cell| std::mem::take(&mut *cell.borrow_mut()));
    let result = f(&mut scratch);
    LOD_SCRATCH.with(|cell| *cell.borrow_mut() = scratch);
    result
}

/// Découpe un moteur de maillage en quads orientés.
struct MeshBuilder {
    vertices: Vec<LodVertex>,
    indices: Vec<u32>,
    min_y: f32,
    max_y: f32,
}

impl MeshBuilder {
    /// Indice de capacité dimensionné sur le nombre de cellules `cells` :
    /// au pire un quad supérieur par cellule (4 sommets, 6 indices), les
    /// flancs fusionnés en ajoutent peu. L'ancien `cells * 16` sommets
    /// réservait 4 quads par cellule (96 Kio pour une colonne plate stride 1).
    fn new(cells: usize) -> Self {
        Self {
            vertices: Vec::with_capacity(cells * 4),
            indices: Vec::with_capacity(cells * 6),
            min_y: f32::INFINITY,
            max_y: f32::NEG_INFINITY,
        }
    }

    fn quad(&mut self, quad: [LodVertex; 4]) {
        let base = self.vertices.len() as u32;
        for v in &quad {
            self.min_y = self.min_y.min(v.position[1]);
            self.max_y = self.max_y.max(v.position[1]);
        }
        self.vertices.extend_from_slice(&quad);
        self.indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    fn finish(mut self, stride: u8, revision: u64) -> LodMesh {
        let (min_y, max_y) = if self.vertices.is_empty() {
            (0.0, 0.0)
        } else {
            (self.min_y, self.max_y)
        };
        // Compacte avant la mise en cache : les terrains plats/fusionnés
        // n'ont que quelques quads et ne doivent pas retenir la capacité
        // pré-réservée dans `LodStore`.
        self.vertices.shrink_to_fit();
        self.indices.shrink_to_fit();
        LodMesh {
            vertices: self.vertices,
            indices: self.indices,
            stride,
            revision,
            min_y,
            max_y,
        }
    }
}

#[inline]
fn shade(rgb: [u8; 3], factor: f32) -> [u8; 3] {
    [
        (rgb[0] as f32 * factor).round().clamp(0.0, 255.0) as u8,
        (rgb[1] as f32 * factor).round().clamp(0.0, 255.0) as u8,
        (rgb[2] as f32 * factor).round().clamp(0.0, 255.0) as u8,
    ]
}

/// Couleur RVB `MapColor` d'un état (repli gris neutre si non coloré).
fn state_rgb_slow(state: u16) -> [u8; 3] {
    let argb = calculate_rgb_color(map_color_of_state(state), Brightness::Normal);
    if argb & 0x00FF_FFFF == 0 {
        return [128, 128, 128];
    }
    [
        (argb & 0xFF) as u8,
        ((argb >> 8) & 0xFF) as u8,
        ((argb >> 16) & 0xFF) as u8,
    ]
}

/// Table dense `état → couleur RVB` (3 octets par état, ~72 Kio pour les
/// ~24 000 états 1.20.1). Le maillage LOD échantillonne une couleur par cellule
/// (et `distant_surface_cell` par colonne lointaine) ; sans cache, chaque appel
/// refaisait `block_of_state` + `map_color_of_state` (`OnceLock` + recherche de
/// propriété `axis`/`part` pour journaux/lits) + `calculate_rgb_color`. Table
/// construite une fois depuis [`state_rgb_slow`], donc bit à bit identique.
static STATE_RGB_TABLE: std::sync::OnceLock<Box<[[u8; 3]]>> =
    std::sync::OnceLock::new();

/// Couleur RVB `MapColor` d'un état (repli gris neutre si non coloré).
#[inline]
fn state_rgb(state: u16) -> [u8; 3] {
    if crate::world::block::is_installed() {
        let table = STATE_RGB_TABLE.get_or_init(|| {
            (0..crate::world::block::state_count())
                .map(|s| state_rgb_slow(s as u16))
                .collect()
        });
        if let Some(&rgb) = table.get(state as usize) {
            return rgb;
        }
    }
    state_rgb_slow(state)
}

/// Classe spéciale de surface LOD (blocs non opaques mais visibles de loin).
const LOD_SURFACE_NONE: u8 = 0;
/// Feuilles/lianes : canopée des forêts, teintée par le feuillage du biome.
const LOD_SURFACE_LEAVES: u8 = 1;
/// Couche de neige (`snow`, épaisseur `layers / 8`) ou poudreuse pleine.
const LOD_SURFACE_SNOW: u8 = 2;

/// Classification LOD d'un bloc (table dense, construite une fois).
///
/// Vanilla laisse passer ces blocs non opaques à travers `is_opaque`, mais ils
/// forment la surface visible en forêt (feuilles) et en biome enneigé (couche
/// de neige, poudreuse) : les ignorer faisait apparaître l'herbe du sol sous
/// les arbres et les couches de neige.
fn lod_surface_class(id: u16) -> u8 {
    static TABLE: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    if crate::minecraft_data::block_count() == 0 {
        return LOD_SURFACE_NONE;
    }
    let table = TABLE.get_or_init(|| {
        (0..crate::minecraft_data::block_count())
            .map(|id| {
                let name = crate::minecraft_data::block_name(id as u16);
                if name == "vine" || name.ends_with("_leaves") {
                    LOD_SURFACE_LEAVES
                } else if name == "snow" || name == "powder_snow" {
                    LOD_SURFACE_SNOW
                } else {
                    LOD_SURFACE_NONE
                }
            })
            .collect()
    });
    table.get(id as usize).copied().unwrap_or(LOD_SURFACE_NONE)
}

/// Classification dense d'un bloc pour [`sample_cell`] (table `u16 → u8`
/// construite une fois) : évite `registry::is_opaque` + `lod_surface_class`
/// + `block_of_state` à chaque voxel balayé d'une colonne LOD.
const LOD_BLOCK_AIR: u8 = 0;
const LOD_BLOCK_WATER: u8 = 1;
const LOD_BLOCK_LAVA: u8 = 2;
const LOD_BLOCK_SOLID: u8 = 3;
const LOD_BLOCK_LEAVES: u8 = 4;
const LOD_BLOCK_SNOW: u8 = 5;
const LOD_BLOCK_SKIP: u8 = 6;

/// Classification d'un bloc seul (repli sans données / hors table).
fn lod_block_class_slow(id: u16) -> u8 {
    if id == 0 {
        return LOD_BLOCK_AIR;
    }
    if id == BLOCK_WATER {
        return LOD_BLOCK_WATER;
    }
    if id == BLOCK_LAVA {
        return LOD_BLOCK_LAVA;
    }
    let class = lod_surface_class(id);
    if class == LOD_SURFACE_LEAVES {
        return LOD_BLOCK_LEAVES;
    }
    if class == LOD_SURFACE_SNOW {
        return LOD_BLOCK_SNOW;
    }
    if crate::registry::is_opaque(id) {
        LOD_BLOCK_SOLID
    } else {
        LOD_BLOCK_SKIP
    }
}

static LOD_BLOCK_CLASS_TABLE: std::sync::OnceLock<Box<[u8]>> =
    std::sync::OnceLock::new();

#[inline]
fn lod_block_class(id: u16) -> u8 {
    if crate::minecraft_data::block_count() > 0 {
        let table = LOD_BLOCK_CLASS_TABLE.get_or_init(|| {
            (0..crate::minecraft_data::block_count())
                .map(|i| lod_block_class_slow(i as u16))
                .collect()
        });
        if let Some(&class) = table.get(id as usize) {
            return class;
        }
    }
    lod_block_class_slow(id)
}

/// `SnowLayerBlock` : `layers / 8` blocs (`layers` 1..=8) ; `powder_snow`
/// remplit le bloc.
fn snow_surface_height(state: u16, id: u16) -> f32 {
    if crate::minecraft_data::block_name(id) == "powder_snow" {
        return 1.0;
    }
    let layers = property(state, "layers")
        .and_then(|v| v.parse::<u8>().ok())
        .unwrap_or(1)
        .clamp(1, 8);
    layers as f32 / 8.0
}

/// Couleur RVB d'une surface de bloc : teinte de biome Vanilla
/// (`BlockColors`/`BiomeColors`, via [`ChunkBiomeTints::face_tint`]) pour les
/// blocs teintés (herbe, feuillage, eau, nénuphar), sinon `MapColor`.
fn tinted_surface_rgb(
    state: u16,
    tints: Option<&ChunkBiomeTints>,
    lx: usize,
    lz: usize,
) -> [u8; 3] {
    let id = block_of_state(state);
    if let Some(tint) = tints.and_then(|t| t.face_tint(id, lx, lz, Face::Up)) {
        return [
            (tint[0] * 255.0).round().clamp(0.0, 255.0) as u8,
            (tint[1] * 255.0).round().clamp(0.0, 255.0) as u8,
            (tint[2] * 255.0).round().clamp(0.0, 255.0) as u8,
        ];
    }
    state_rgb(state)
}

/// Échantillonne une cellule de `stride × stride` au centre de son empreinte.
///
/// Surface retenue (premier bloc solide rencontré du haut) : bloc opaque,
/// canopée de feuilles/lianes, couche de neige ou poudreuse ; une eau/lave
/// au-dessus prend la surface du fluide (`y + 0,875`), comme avant. Les
/// plantes, vitres et clôtures restent ignorées.
fn sample_cell(
    chunk: &Chunk,
    lx: usize,
    lz: usize,
    max_y_exclusive: usize,
    tints: Option<&ChunkBiomeTints>,
) -> Option<LodCell> {
    // `(y, état, bloc, classe)` du premier solide vu du haut.
    let mut solid: Option<(usize, u16, u16, u8)> = None;
    let mut fluid: Option<(usize, u16)> = None;
    let top = max_y_exclusive.min(CHUNK_SIZE_Y);
    // Parcours des sections 16³ de haut en bas : `section_non_air` permet de
    // sauter d'un coup les sections entièrement vides (la grande majorité au-
    // dessus du terrain). Sans ce filtre, chaque échantillon parcourait les
    // 384 blocs de la colonne, y compris les ~15 sections d'air au-dessus du
    // sol. Sémantique identique : premier bloc solide du haut, premier fluide
    // rencontré au-dessus.
    const SECTION: usize = 16;
    let sections = top.div_ceil(SECTION);
    'sections: for sy in (0..sections).rev() {
        if chunk.section_is_empty(sy) {
            continue;
        }
        let start = sy * SECTION;
        let end = ((sy + 1) * SECTION).min(top);
        for yi in (start..end).rev() {
            // Chemin chaud : coordonnées déjà validées (`lx/lz < 16`,
            // `yi < top <= 384`), lecture groupée état + bloc et table dense.
            let (state, id) = chunk.state_and_block_in_bounds(lx, yi, lz);
            match lod_block_class(id) {
                LOD_BLOCK_AIR | LOD_BLOCK_SKIP => {}
                LOD_BLOCK_WATER | LOD_BLOCK_LAVA => {
                    if fluid.is_none() {
                        fluid = Some((yi, state));
                    }
                }
                class => {
                    let surface_class = match class {
                        LOD_BLOCK_LEAVES => LOD_SURFACE_LEAVES,
                        LOD_BLOCK_SNOW => LOD_SURFACE_SNOW,
                        _ => LOD_SURFACE_NONE,
                    };
                    solid = Some((yi, state, id, surface_class));
                    break 'sections;
                }
            }
        }
    }
    let light_at = |y: usize| -> u8 {
        if y < CHUNK_SIZE_Y {
            chunk.light_in_bounds(lx, y, lz)
        } else {
            crate::world::chunk::light::FULL_SKY
        }
    };
    let (solid_y, solid_state, solid_id, class) = solid?;
    if let Some((fluid_y, fluid_state)) = fluid {
        if fluid_y > solid_y {
            let y = fluid_y as f32 + 0.875;
            let light = light_at(fluid_y + 1);
            return Some(LodCell {
                top_y: y,
                rgb: tinted_surface_rgb(fluid_state, tints, lx, lz),
                light,
            });
        }
    }
    let light = light_at(solid_y + 1);
    let (top_y, rgb) = if class == LOD_SURFACE_SNOW {
        (
            solid_y as f32 + snow_surface_height(solid_state, solid_id),
            state_rgb(solid_state),
        )
    } else {
        (
            solid_y as f32 + 1.0,
            tinted_surface_rgb(solid_state, tints, lx, lz),
        )
    };
    Some(LodCell { top_y, rgb, light })
}

#[inline]
fn cell_key(cell: &LodCell) -> u64 {
    (cell.top_y.to_bits() as u64) << 32
        | (cell.light as u64) << 24
        | (cell.rgb[0] as u64) << 16
        | (cell.rgb[1] as u64) << 8
        | cell.rgb[2] as u64
}

/// Construit le mesh LOD d'une colonne 16×16 à partir de sa grille grossière
/// (`n × n` cellules, index `gx + gz * n`).
fn build_mesh_from_grid(
    grid: &[Option<LodCell>],
    n: usize,
    s: usize,
    stride: u8,
    revision: u64,
    used: &mut Vec<bool>,
    walls: &mut Vec<Option<LodWall>>,
) -> LodMesh {
    let at = |gx: usize, gz: usize| -> Option<LodCell> { grid[gx + gz * n] };

    let mut builder = MeshBuilder::new(n * n);

    // 2) Faces supérieures : fusion gloutonne en rectangles (même hauteur et
    //    même couleur RVB).
    used.clear();
    used.resize(n * n, false);
    for gz in 0..n {
        for gx in 0..n {
            if used[gx + gz * n] {
                continue;
            }
            let Some(cell) = at(gx, gz) else { continue };
            let key = cell_key(&cell);
            // Largeur maximale le long de x.
            let mut w = 1;
            while gx + w < n
                && !used[gx + w + gz * n]
                && at(gx + w, gz).is_some_and(|c| cell_key(&c) == key)
            {
                w += 1;
            }
            // Hauteur maximale le long de z pour toute la largeur.
            let mut h = 1;
            'rows: while gz + h < n {
                for ix in gx..gx + w {
                    if used[ix + (gz + h) * n]
                        || at(ix, gz + h).is_none_or(|c| cell_key(&c) != key)
                    {
                        break 'rows;
                    }
                }
                h += 1;
            }
            for iz in gz..gz + h {
                for ix in gx..gx + w {
                    used[ix + iz * n] = true;
                }
            }
            let x0 = (gx * s) as f32;
            let x1 = ((gx + w) * s) as f32;
            let z0 = (gz * s) as f32;
            let z1 = ((gz + h) * s) as f32;
            let y = cell.top_y;
            let color = [cell.rgb[0], cell.rgb[1], cell.rgb[2], cell.light];
            let v = |x: f32, z: f32| LodVertex {
                position: [x, y, z],
                color,
            };
            // Ordre horaire vu du dessus : normale +Y (CCW depuis +Y).
            builder.quad([v(x0, z0), v(x0, z1), v(x1, z1), v(x1, z0)]);
        }
    }

    // 3) Flancs : pour chaque arête de cellule, si la cellule voisine est plus
    //    basse (ou absente / hors grille → jupe de bord), émettre un mur et le
    //    fusionner avec le voisin le long de l'arête.
    //    Direction (dx, dz) et facteur d'ombrage.
    let dirs: [(i32, i32, f32); 4] = [
        (0, -1, 0.80), // Nord
        (0, 1, 0.80),  // Sud
        (-1, 0, 0.65), // Ouest
        (1, 0, 0.65),  // Est
    ];

    // Mur vertical candidat : `(top_y, bottom_y, rgb ombré, lumière)`.
    let wall_for = |gx: usize, gz: usize, dx: i32, dz: i32, shade_f: f32| -> Option<LodWall> {
        let cell = at(gx, gz)?;
        let nx = gx as i32 + dx;
        let nz = gz as i32 + dz;
        let inside = nx >= 0 && nx < n as i32 && nz >= 0 && nz < n as i32;
        let neighbor_y = if inside {
            match at(nx as usize, nz as usize) {
                Some(nc) => nc.top_y,
                None => cell.top_y - LOD_SKIRT_DEPTH,
            }
        } else {
            cell.top_y - LOD_SKIRT_DEPTH
        };
        if neighbor_y >= cell.top_y - HEIGHT_EPS {
            return None;
        }
        Some((cell.top_y, neighbor_y, shade(cell.rgb, shade_f), cell.light))
    };

    let wall_key = |w: &LodWall| -> u64 {
        (w.0.to_bits() as u64) << 32
            ^ (w.1.to_bits() as u64).rotate_left(17)
            ^ ((w.2[0] as u64) << 16)
            ^ ((w.2[1] as u64) << 8)
            ^ (w.2[2] as u64)
            ^ ((w.3 as u64) << 40)
    };

    walls.clear();
    walls.resize(n * n, None);
    for (dx, dz, shade_f) in dirs {
        // Précalcul unique des murs candidats de la direction : la fusion
        // gloutonne relisait sinon `wall_for` (accès option + ombrage) à
        // chaque comparaison de bordure.
        for gz in 0..n {
            for gx in 0..n {
                walls[gx + gz * n] = wall_for(gx, gz, dx, dz, shade_f);
            }
        }
        if dx == 0 {
            // Murs dont le plan est z constant : balayer les rangées z, et
            // fusionner le long de x.
            for gz in 0..n {
                let plane_z = if dz < 0 { (gz * s) as f32 } else { ((gz + 1) * s) as f32 };
                let mut gx = 0;
                while gx < n {
                    let Some(w0) = walls[gx + gz * n] else {
                        gx += 1;
                        continue;
                    };
                    let k = wall_key(&w0);
                    let mut w = 1;
                    while gx + w < n
                        && walls[gx + w + gz * n]
                            .is_some_and(|ww| wall_key(&ww) == k)
                    {
                        w += 1;
                    }
                    let x0 = (gx * s) as f32;
                    let x1 = ((gx + w) * s) as f32;
                    let (top, bottom, rgb, light) = w0;
                    let color = [rgb[0], rgb[1], rgb[2], light];
                    let v = |x: f32, y: f32| LodVertex {
                        position: [x, y, plane_z],
                        color,
                    };
                    if dz < 0 {
                        // Face -Z (Nord), normale -Z.
                        builder.quad([
                            v(x0, bottom),
                            v(x0, top),
                            v(x1, top),
                            v(x1, bottom),
                        ]);
                    } else {
                        // Face +Z (Sud), normale +Z.
                        builder.quad([
                            v(x0, bottom),
                            v(x1, bottom),
                            v(x1, top),
                            v(x0, top),
                        ]);
                    }
                    gx += w;
                }
            }
        } else {
            // Murs dont le plan est x constant : balayer les colonnes x, et
            // fusionner le long de z.
            for gx in 0..n {
                let plane_x = if dx < 0 { (gx * s) as f32 } else { ((gx + 1) * s) as f32 };
                let mut gz = 0;
                while gz < n {
                    let Some(w0) = walls[gx + gz * n] else {
                        gz += 1;
                        continue;
                    };
                    let k = wall_key(&w0);
                    let mut w = 1;
                    while gz + w < n
                        && walls[gx + (gz + w) * n]
                            .is_some_and(|ww| wall_key(&ww) == k)
                    {
                        w += 1;
                    }
                    let z0 = (gz * s) as f32;
                    let z1 = ((gz + w) * s) as f32;
                    let (top, bottom, rgb, light) = w0;
                    let color = [rgb[0], rgb[1], rgb[2], light];
                    let v = |z: f32, y: f32| LodVertex {
                        position: [plane_x, y, z],
                        color,
                    };
                    if dx < 0 {
                        // Face -X (Ouest), normale -X : ordre inversé par
                        // rapport à la face Est pour rester CCW vu de -X.
                        builder.quad([
                            v(z1, bottom),
                            v(z1, top),
                            v(z0, top),
                            v(z0, bottom),
                        ]);
                    } else {
                        // Face +X (Est), normale +X.
                        builder.quad([
                            v(z0, bottom),
                            v(z0, top),
                            v(z1, top),
                            v(z1, bottom),
                        ]);
                    }
                    gz += w;
                }
            }
        }
    }

    builder.finish(stride, revision)
}

/// Construit le mesh LOD d'une colonne 16×16 chargée.
///
/// Les coordonnées `y` des sommets sont directement les indices locaux du
/// chunk (`0..384`), comme le mesher pleine résolution : `top_y` vaut
/// `index_du_bloc + 1` pour un sol ou `index_du_fluide + 0,875` pour une
/// surface d'eau/lave. `stride` est normalisé (voir [`normalize_stride`]) ;
/// `revision` est recopié dans le mesh pour la validation du cache.
pub fn build_column_lod(chunk: &Chunk, stride: u8, revision: u64) -> LodMesh {
    build_column_lod_with_seed(chunk, stride, revision, None)
}

/// Variante avec graine explicite pour les teintes de biome (`None` = pas de
/// worldgen : seules les palettes Anvil des chunks importés et les constantes
/// Vanilla teintent, le reste garde la couleur de carte).
pub fn build_column_lod_with_seed(
    chunk: &Chunk,
    stride: u8,
    revision: u64,
    seed: Option<i64>,
) -> LodMesh {
    build_column_lod_for_dimension_seed(
        chunk,
        stride,
        revision,
        crate::world::gen::dimension::Dimension::Overworld,
        seed,
    )
}

/// Variante par dimension : le Nether ignore son toit de bedrock (`5`
/// dernières couches, `bedrock_roof`) pour échantillonner le terrain réel.
pub fn build_column_lod_for_dimension(
    chunk: &Chunk,
    stride: u8,
    revision: u64,
    dimension: crate::world::gen::dimension::Dimension,
) -> LodMesh {
    let seed = crate::world::mesher::world_seed().map(|s| s as i64);
    build_column_lod_for_dimension_seed(chunk, stride, revision, dimension, seed)
}

/// Variante par dimension avec graine de teinte explicite.
pub fn build_column_lod_for_dimension_seed(
    chunk: &Chunk,
    stride: u8,
    revision: u64,
    dimension: crate::world::gen::dimension::Dimension,
    seed: Option<i64>,
) -> LodMesh {
    use crate::world::gen::dimension::Dimension;
    let stride = normalize_stride(stride);
    let s = stride as usize;
    let n = CHUNK_SIZE_X / s; // = 16 / stride (1, 2, 4, 8 ou 16)
    let max_y_exclusive = if dimension == Dimension::Nether {
        (Dimension::Nether.height() - 5).max(0) as usize
    } else {
        CHUNK_SIZE_Y
    };
    // Teintes de biome (`ClientLevel.calculateBlockTint`) : les chunks Java
    // lisent leur palette Anvil dans `ChunkBiomeTints`, les chunks natifs la
    // graine du monde (celle du mesher si non fournie explicitement).
    let tints = ChunkBiomeTints::new(chunk, seed);

    // 1) Grille grossière : top surface par cellule (grille/masque/tampons
    //    de maillage réutilisés par thread).
    with_lod_scratch(|scratch| {
        let center_off = if s == 1 { 0 } else { s / 2 };
        scratch.grid.clear();
        scratch.grid.resize(n * n, None);
        for gz in 0..n {
            for gx in 0..n {
                let lx = (gx * s + center_off).min(CHUNK_SIZE_X - 1);
                let lz = (gz * s + center_off).min(CHUNK_SIZE_Z - 1);
                scratch.grid[gx + gz * n] =
                    sample_cell(chunk, lx, lz, max_y_exclusive, Some(&tints));
            }
        }
        let LodScratch { grid, used, walls, .. } = scratch;
        build_mesh_from_grid(grid, n, s, stride, revision, used, walls)
    })
}

/// Matière de surface lointaine d'un biome par dimension (0 = Overworld,
/// 1 = Nether, 2 = End), à partir de sa clé de registre.
fn distant_material_for_key(
    dimension: crate::world::gen::dimension::Dimension,
    biome_key: &str,
) -> u16 {
    use crate::world::gen::dimension::Dimension;
    match dimension {
        Dimension::End => crate::minecraft_data::id_by_name("end_stone").unwrap_or(BLOCK_STONE),
        Dimension::Nether => {
            crate::minecraft_data::id_by_name("netherrack").unwrap_or(BLOCK_STONE)
        }
        Dimension::Overworld => {
            let short = biome_key.strip_prefix("minecraft:").unwrap_or(biome_key);
            let lower = short.to_ascii_lowercase();
            if lower.contains("desert")
                || lower.contains("beach")
                || lower.contains("badlands")
                || lower.contains("dunes")
            {
                if lower.contains("badlands") {
                    crate::minecraft_data::id_by_name("terracotta").unwrap_or(BLOCK_STONE)
                } else {
                    BLOCK_SAND
                }
            } else if lower.contains("snowy")
                || lower.contains("frozen")
                || lower.contains("ice")
                || lower.contains("snow")
                || lower.contains("grove")
                || lower.contains("jagged_peaks")
            {
                BLOCK_SNOW_BLOCK
            } else if lower.contains("peaks") || lower.contains("stony") {
                BLOCK_STONE
            } else if lower.contains("mushroom") {
                crate::minecraft_data::id_by_name("mycelium").unwrap_or(BLOCK_GRASS_BLOCK)
            } else {
                BLOCK_GRASS_BLOCK
            }
        }
    }
}

/// Table dense `[biome_id][dimension] → id de bloc de surface` construite
/// une fois : `distant_surface_cell` est appelé pour chaque cellule d'une
/// colonne lointaine (64 à stride 2) et refaisait sinon `to_ascii_lowercase`
/// (allocation) + une dizaine de `contains` + `id_by_name` par cellule.
fn distant_material_table() -> &'static [[u16; 3]] {
    use crate::world::gen::dimension::Dimension;
    static TABLE: std::sync::OnceLock<Vec<[u16; 3]>> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let Ok(reg) = crate::world::gen::biome::biome_registry() else {
            return Vec::new();
        };
        (0..reg.len())
            .map(|i| {
                let id = crate::world::gen::biome::BiomeId(i as u16);
                let key = crate::world::gen::biome::biome_key(id);
                [
                    distant_material_for_key(Dimension::Overworld, key),
                    distant_material_for_key(Dimension::Nether, key),
                    distant_material_for_key(Dimension::End, key),
                ]
            })
            .collect()
    })
}

#[inline]
fn distant_material_for_id(
    dimension: crate::world::gen::dimension::Dimension,
    biome_id: crate::world::gen::biome::BiomeId,
) -> u16 {
    use crate::world::gen::dimension::Dimension;
    let dim_idx = match dimension {
        Dimension::Overworld => 0,
        Dimension::Nether => 1,
        Dimension::End => 2,
    };
    if let Some(row) = distant_material_table().get(biome_id.0 as usize) {
        return row[dim_idx];
    }
    distant_material_for_key(dimension, crate::world::gen::biome::biome_key(biome_id))
}

/// Cellule LOD lointaine à partir de la hauteur de worldgen et du biome.
///
/// `top_local` est l'index local du bloc de surface (premier non-air depuis le
/// haut, `base_height - 1 - min_y`) ; `sea_local` = `to_local_y(sea_level)`.
/// Toute colonne Overworld dont le sommet (`WORLD_SURFACE_WG`, eau comprise)
/// est sous le niveau de la mer devient une surface d'eau teintée par le
/// biome, pas seulement les biomes océan/rivière. La palette de sol suit le biome
/// (sable pour désert/plage, neige pour les biomes enneigés, pierre pour les
/// pics, mycelium pour champignon, herbe sinon, end_stone dans l'End), comme
/// approximation documentée de la règle de surface Vanilla.
fn distant_surface_cell(
    dimension: crate::world::gen::dimension::Dimension,
    biome_key: &str,
    biome: Option<&'static crate::world::gen::biome::Biome>,
    wx: i32,
    wz: i32,
    top_local: i32,
    sea_local: i32,
) -> LodCell {
    let state_id = distant_material_for_key(dimension, biome_key);
    distant_surface_cell_with_material(
        dimension, state_id, biome, wx, wz, top_local, sea_local,
    )
}

/// Variante interne avec la matière de surface déjà résolue par la table
/// dense `biome_id → bloc` (chemin chaud de [`build_worldgen_column_lod`]).
fn distant_surface_cell_with_material(
    dimension: crate::world::gen::dimension::Dimension,
    state_id: u16,
    biome: Option<&'static crate::world::gen::biome::Biome>,
    wx: i32,
    wz: i32,
    top_local: i32,
    sea_local: i32,
) -> LodCell {
    use crate::world::gen::dimension::Dimension;
    // Teinte de biome Vanilla pour l'eau et l'herbe (comme le mesher) ;
    // sans biome résolu ou sans colormap, repli sur la couleur de carte.
    let tinted = |state: u16, tint: Option<u32>| -> [u8; 3] {
        match tint {
            Some(rgb) => [
                ((rgb >> 16) & 0xFF) as u8,
                ((rgb >> 8) & 0xFF) as u8,
                (rgb & 0xFF) as u8,
            ],
            None => state_rgb(state),
        }
    };
    if dimension == Dimension::Overworld && top_local < sea_local {
        // `WORLD_SURFACE_WG` inclut déjà l'eau : sous le niveau de la mer,
        // `top_local` est le sommet de la colonne d'eau (l'aquifère global
        // remplit toute colonne Overworld sous `sea_level`, quel que soit le
        // biome — pas seulement les biomes océan/rivière).
        let water = default_state(BLOCK_WATER);
        return LodCell {
            top_y: top_local as f32 + 0.875,
            rgb: tinted(water, biome.map(water_color_of)),
            light: crate::world::chunk::light::FULL_SKY,
        };
    }
    if dimension == Dimension::Nether && top_local < sea_local {
        return LodCell {
            top_y: top_local as f32 + 0.875,
            rgb: state_rgb(default_state(BLOCK_LAVA)),
            light: crate::world::chunk::light::FULL_SKY,
        };
    }
    let state = default_state(state_id);
    let grass = if state_id == BLOCK_GRASS_BLOCK {
        biome.and_then(|b| grass_color_of(b, wx, wz))
    } else {
        None
    };
    LodCell {
        top_y: top_local as f32 + 1.0,
        rgb: tinted(state, grass),
        // Colonne non chargée : plein ciel (la lightmap applique jour/nuit).
        light: crate::world::chunk::light::FULL_SKY,
    }
}

/// Construit le mesh LOD d'une colonne **non chargée** directement depuis le
/// worldgen (hauteurs de surface + biome), sans générer le chunk complet.
///
/// Renvoie `None` si le générateur n'est pas disponible ou pour le Nether
/// (toit de bedrock plat). Le maillage produit est identique à celui d'une
/// colonne chargée pour une même grille de surface, au bruit près des
/// structures/features non simulées.
pub fn build_worldgen_column_lod(
    seed: i64,
    dimension: crate::world::gen::dimension::Dimension,
    key: ChunkKey,
    stride: u8,
    revision: u64,
) -> Option<LodMesh> {
    build_worldgen_column_lod_cancelled(seed, dimension, key, stride, revision, &|| false)
}

/// Variante coopérativement annulable de [`build_worldgen_column_lod`] :
/// `cancelled` est consulté avant et pendant l'échantillonnage des hauteurs
/// (`column_base_heights_batched_cancelled`), entre les points de biome et
/// avant le maillage. Dès qu'il renvoie `true`, le calcul s'arrête et renvoie
/// `None` (résultat « annulé » indistinct d'un générateur indisponible ; le
/// pool de workers décide de le jeter d'après son jeton).
pub fn build_worldgen_column_lod_cancelled(
    seed: i64,
    dimension: crate::world::gen::dimension::Dimension,
    key: ChunkKey,
    stride: u8,
    revision: u64,
    cancelled: &dyn Fn() -> bool,
) -> Option<LodMesh> {
    use crate::world::gen::dimension::Dimension;
    let stride = normalize_stride(stride);
    if cancelled() {
        return None;
    }
    let s = stride as usize;
    let n = CHUNK_SIZE_X / s;
    let center_off = if s == 1 { 0 } else { s / 2 };
    let min_block_x = key.0 * CHUNK_SIZE_X as i32;
    let min_block_z = key.1 * CHUNK_SIZE_Z as i32;
    with_lod_scratch(|scratch| {
        let built = crate::world::gen::with_world_gen_dim(
            seed,
            dimension,
            |g| -> Option<()> {
                if cancelled() {
                    return None;
                }
                let LodScratch {
                    grid,
                    points,
                    heights,
                    height_cells,
                    ..
                } = scratch;
                let sea_local = g.dimension.to_local_y(g.gen_settings.sea_level);
                let top_exclusive = g.lod_top_y_exclusive();
                // Coordonnées des points d'échantillonnage (centre de cellule).
                points.clear();
                points.reserve(n * n);
                for gz in 0..n {
                    for gx in 0..n {
                        let lx = (gx * s + center_off).min(CHUNK_SIZE_X - 1);
                        let lz = (gz * s + center_off).min(CHUNK_SIZE_Z - 1);
                        points.push((min_block_x + lx as i32, min_block_z + lz as i32));
                    }
                }
                // Un seul `NoiseChunk` pour toute la colonne jusqu'à stride 4
                // (×2,5 à ×10 mesuré) ; au-delà (4 ou 16 points), les colonnes
                // ponctuelles restent moins coûteuses.
                if stride <= 4 {
                    if !g.column_base_heights_batched_cancelled_into_cells(
                        min_block_x,
                        min_block_z,
                        points,
                        Some(top_exclusive),
                        heights,
                        height_cells,
                        cancelled,
                    ) {
                        return None;
                    }
                } else if top_exclusive < g.settings.min_y + g.settings.height {
                    heights.clear();
                    heights.reserve(points.len());
                    for &(wx, wz) in points.iter() {
                        if cancelled() {
                            return None;
                        }
                        heights.push(g.base_height_below(wx, wz, top_exclusive));
                    }
                } else {
                    heights.clear();
                    heights.reserve(points.len());
                    for &(wx, wz) in points.iter() {
                        if cancelled() {
                            return None;
                        }
                        heights.push(g.base_height(wx, wz));
                    }
                }
                grid.clear();
                grid.resize(n * n, None);
                for (index, &(wx, wz)) in points.iter().enumerate() {
                    if cancelled() {
                        return None;
                    }
                    let base_y = heights[index];
                    let top_local = base_y - 1 - g.settings.min_y;
                    let vanilla_y = base_y - 1;
                    // `biome_at(x, y, z)` = `biome_at_quart(x >> 2, y >> 2,
                    // z >> 2)` : même valeur, mais le cache thread-local
                    // partage les quarts entre cellules et colonnes voisines.
                    let biome_id =
                        g.biome_at_quart_cached(wx >> 2, vanilla_y >> 2, wz >> 2);
                    let biome = crate::world::gen::biome::biome(biome_id);
                    let material = distant_material_for_id(dimension, biome_id);
                    grid[index] = Some(distant_surface_cell_with_material(
                        dimension, material, biome, wx, wz, top_local, sea_local,
                    ));
                }
                Some(())
            },
        )
        .flatten();
        if built.is_none() || cancelled() {
            return None;
        }
        let LodScratch { grid, used, walls, .. } = scratch;
        Some(build_mesh_from_grid(grid, n, s, stride, revision, used, walls))
    })
}

/// Entrée du cache LOD : mesh partagé + révision + horodatage LRU.
struct LodStoreEntry {
    mesh: Arc<LodMesh>,
    revision: u64,
    last_used: u64,
    bytes: usize,
}

/// Cache mémoire borné des meshes LOD (LRU), indexé par colonne.
///
/// Le cache ne reconstruit rien : l'appelant fournit le mesh déjà calculé (sur
/// un worker) et peut l'invalider en changeant la révision. Quand le budget
/// est dépassé, l'entrée la moins récemment utilisée est évincée.
pub struct LodStore {
    entries: ChunkValueMap<LodStoreEntry>,
    /// Ordre LRU exact `(last_used, clé)` : `pop_first()` donne la victime en
    /// O(log n), sans parcours ni tri de tous les meshes à l'éviction.
    lru: BTreeMap<(u64, ChunkKey), ()>,
    bytes: usize,
    budget_bytes: usize,
    clock: u64,
    pub hits: u64,
    pub misses: u64,
    pub evictions: u64,
}

impl Default for LodStore {
    fn default() -> Self {
        Self::new(DEFAULT_LOD_MEMORY_BUDGET)
    }
}

impl LodStore {
    pub fn new(budget_bytes: usize) -> Self {
        Self {
            entries: ChunkValueMap::default(),
            lru: BTreeMap::new(),
            bytes: 0,
            budget_bytes,
            clock: 0,
            hits: 0,
            misses: 0,
            evictions: 0,
        }
    }

    /// Budget mémoire courant (octets).
    pub fn budget_bytes(&self) -> usize {
        self.budget_bytes
    }

    /// Mémoire effectivement occupée par les meshes (octets).
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// Nombre de colonnes en cache.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Change le budget et évince immédiatement le surplus.
    pub fn set_budget(&mut self, budget_bytes: usize) {
        self.budget_bytes = budget_bytes;
        self.evict_until_fit(0);
    }

    /// Récupère le mesh d'une colonne si sa révision est à jour.
    ///
    /// Une révision différente est un `miss` (l'entrée obsolète est retirée).
    pub fn get(&mut self, key: ChunkKey, revision: u64) -> Option<Arc<LodMesh>> {
        self.clock = self.clock.wrapping_add(1);
        let clock = self.clock;
        let refreshed = match self.entries.get_mut(&key) {
            Some(e) if e.revision == revision => {
                let old_stamp = e.last_used;
                e.last_used = clock;
                Some((old_stamp, Arc::clone(&e.mesh)))
            }
            Some(_) => {
                self.remove(key);
                None
            }
            None => None,
        };
        match refreshed {
            Some((old_stamp, mesh)) => {
                // Déplace l'entrée en tête de l'ordre LRU (O(log n)).
                self.lru.remove(&(old_stamp, key));
                self.lru.insert((clock, key), ());
                self.hits += 1;
                Some(mesh)
            }
            None => {
                self.misses += 1;
                None
            }
        }
    }

    /// Insère (ou remplace) le mesh d'une colonne. Retourne `false` si le mesh
    /// seul dépasse le budget (il n'est alors pas mis en cache).
    pub fn insert(&mut self, key: ChunkKey, revision: u64, mesh: LodMesh) -> bool {
        let bytes = mesh.byte_size();
        self.remove(key);
        if bytes > self.budget_bytes {
            return false;
        }
        self.evict_until_fit(bytes);
        if self.bytes + bytes > self.budget_bytes {
            return false;
        }
        self.clock = self.clock.wrapping_add(1);
        let stamp = self.clock;
        self.entries.insert(
            key,
            LodStoreEntry {
                mesh: Arc::new(mesh),
                revision,
                last_used: stamp,
                bytes,
            },
        );
        self.lru.insert((stamp, key), ());
        self.bytes += bytes;
        true
    }

    /// Retire une colonne (déchargement ou invalidation).
    pub fn remove(&mut self, key: ChunkKey) -> bool {
        if let Some(e) = self.entries.remove(&key) {
            self.lru.remove(&(e.last_used, key));
            self.bytes = self.bytes.saturating_sub(e.bytes);
            true
        } else {
            false
        }
    }

    /// Oublie les meshes des colonnes hors du carré `radius` autour de
    /// `center` (même découpage que le streaming).
    ///
    /// `HashMap::retain` en place : aucune allocation de `Vec` par frame quand
    /// rien n'est hors rayon (appelé à chaque `LodLayer::sync`, même au repos)
    /// ni même lors d'un déplacement (les octets sont recomptés au fil de
    /// l'élagage).
    pub fn prune_outside(&mut self, center: ChunkKey, radius: i32) {
        let r = radius.max(0) as i64;
        let mut removed_bytes = 0usize;
        let entries = &mut self.entries;
        let lru = &mut self.lru;
        entries.retain(|&(x, z), entry| {
            let dx = (x as i64 - center.0 as i64).abs();
            let dz = (z as i64 - center.1 as i64).abs();
            let keep = dx.max(dz) <= r;
            if !keep {
                removed_bytes += entry.bytes;
                lru.remove(&(entry.last_used, (x, z)));
            }
            keep
        });
        self.bytes = self.bytes.saturating_sub(removed_bytes);
    }

    /// Vide le cache.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.lru.clear();
        self.bytes = 0;
    }

    fn evict_until_fit(&mut self, extra: usize) {
        if self.bytes + extra <= self.budget_bytes {
            return;
        }
        // Ordre LRU maintenu par `self.lru` : chaque victime est retirée en
        // O(log n) (`pop_first`), sans reparcourir ni retrier la table à
        // chaque insertion à cache plein. `insert` a déjà retiré la clé
        // éventuellement remplacée avant d'appeler cette méthode.
        while self.bytes + extra > self.budget_bytes {
            let Some(((_, key), _)) = self.lru.pop_first() else {
                break;
            };
            if let Some(e) = self.entries.remove(&key) {
                self.bytes = self.bytes.saturating_sub(e.bytes);
                self.evictions += 1;
            }
        }
    }
}

impl World {
    /// Extrait le mesh LOD d'une colonne **déjà chargée** du monde courant.
    ///
    /// Ne génère aucun chunk et ne verrouille que la colonne demandée. Renvoie
    /// `None` si la colonne n'est pas chargée. Utilisable depuis un worker de
    /// streaming (le `World` est partagé par `Arc`).
    pub fn build_lod_column(
        &self,
        key: ChunkKey,
        stride: u8,
        revision: u64,
    ) -> Option<LodMesh> {
        let arc = self.chunks.get(&key)?;
        let chunk = arc.lock().unwrap_or_else(|e| e.into_inner());
        Some(build_column_lod_for_dimension_seed(
            &chunk,
            stride,
            revision,
            self.dimension,
            Some(self.generator.seed() as i64),
        ))
    }
}

/// État par défaut d'un bloc donné par son identifiant (utilitaire tests).
#[doc(hidden)]
pub fn default_state_of(id: u16) -> u16 {
    default_state(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::{
        BLOCK_DIRT, BLOCK_GRASS_BLOCK, BLOCK_SAND, BLOCK_SNOW, BLOCK_STONE,
    };

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        crate::world::mesher::greedy::init_test_registry();
    }

    /// Écrit un bloc à l'index local `y` (convention du mesher/rendu).
    fn put(chunk: &mut Chunk, x: usize, y: i32, z: usize, id: u16) {
        chunk.set_block(x, y as usize, z, id);
    }

    fn flat_chunk(y: i32, id: u16) -> Chunk {
        let mut chunk = Chunk::new(0, 0);
        for x in 0..16 {
            for z in 0..16 {
                put(&mut chunk, x, y, z, id);
            }
        }
        chunk
    }

    /// Compte les quads horizontaux (4 sommets à la même altitude).
    fn top_quads(mesh: &LodMesh) -> usize {
        mesh.indices
            .chunks_exact(6)
            .filter(|idx| {
                let base = idx[0] as usize;
                let q = &mesh.vertices[base..base + 4];
                let y = q[0].position[1];
                q.iter().all(|v| (v.position[1] - y).abs() < 1e-4)
            })
            .count()
    }

    /// Compte les quads verticaux (sommets bas et haut).
    fn side_quads(mesh: &LodMesh) -> usize {
        mesh.indices
            .chunks_exact(6)
            .filter(|idx| {
                let base = idx[0] as usize;
                let q = &mesh.vertices[base..base + 4];
                let min_y = q.iter().map(|v| v.position[1]).fold(f32::INFINITY, f32::min);
                let max_y = q.iter().map(|v| v.position[1]).fold(f32::NEG_INFINITY, f32::max);
                (max_y - min_y).abs() > 1e-4
            })
            .count()
    }

    #[test]
    fn selection_de_resolution_par_bandes_de_distance() {
        data();
        let s = LodSettings::default();
        assert_eq!(s.stride_at(0, 0), None, "centre en pleine résolution");
        assert_eq!(s.stride_at(16, -16), None, "near_radius inclus");
        assert_eq!(s.stride_at(17, 0), Some(2));
        assert_eq!(s.stride_at(0, 48), Some(2));
        assert_eq!(s.stride_at(-49, 3), Some(4));
        assert_eq!(s.stride_at(96, 0), Some(4));
        assert_eq!(s.stride_at(97, 0), Some(8));
        assert_eq!(s.stride_at(192, 192), Some(8));
        assert_eq!(s.stride_at(193, 0), None, "au-delà : pas de LOD");

        let disabled = LodSettings {
            enabled: false,
            ..Default::default()
        };
        assert_eq!(disabled.stride_at(50, 0), None);

        // Rayons incohérents normalisés dans l'ordre.
        let bad = LodSettings {
            enabled: true,
            near_radius: 10,
            mid_radius: 4,
            far_radius: 2,
            max_radius: 1,
            ..Default::default()
        }
        .sanitized();
        assert_eq!(bad.near_radius, 10);
        assert_eq!(bad.mid_radius, 10);
        assert_eq!(bad.far_radius, 10);
        assert_eq!(bad.max_radius, 10);
        assert_eq!(bad.stride_at(11, 0), None);
    }

    #[test]
    fn maillage_plat_grosseur_et_bornes() {
        data();
        let chunk = flat_chunk(64, BLOCK_GRASS_BLOCK);
        let mesh = build_column_lod(&chunk, 4, 7);
        assert_eq!(mesh.stride, 4);
        assert_eq!(mesh.revision, 7);
        assert_eq!(top_quads(&mesh), 1, "un sol plat fusionne en un seul quad");
        let color = &mesh.vertices[0].color;
        let expected = state_rgb(default_state(BLOCK_GRASS_BLOCK));
        assert_eq!(&color[..3], &expected);
        // Colonne par défaut du Chunk : plein ciel (`FULL_SKY` = 0xF0).
        assert_eq!(color[3], crate::world::chunk::light::FULL_SKY);
        // Le dessus est à y = 65 (dessus du bloc 64).
        for v in &mesh.vertices {
            assert!(v.position[0] >= 0.0 && v.position[0] <= 16.0);
            assert!(v.position[2] >= 0.0 && v.position[2] <= 16.0);
        }
        assert!(mesh.vertices.iter().any(|v| (v.position[1] - 65.0).abs() < 1e-4));
        // Jupe de bord : 4 flancs, altitude basse 65 - 16 = 49.
        assert_eq!(side_quads(&mesh), 4, "quatre jupes fusionnées par côté");
        assert!((mesh.min_y - (65.0 - LOD_SKIRT_DEPTH)).abs() < 1e-4);
        assert!((mesh.max_y - 65.0).abs() < 1e-4);
        assert_eq!(
            mesh.byte_size(),
            std::mem::size_of::<LodMesh>()
                + mesh.vertices.capacity() * LOD_VERTEX_BYTES
                + mesh.indices.capacity() * 4
        );
        // Colonne plate : 5 quads (60 sommets, 30 indices) et pas de capacité
        // creuse héritée de l'ancien sur-dimensionnement.
        assert!(
            mesh.vertices.capacity() <= 120 && mesh.indices.capacity() <= 80,
            "capacités compactes : {} sommets, {} indices",
            mesh.vertices.capacity(),
            mesh.indices.capacity()
        );
    }

    #[test]
    fn resolution_grossiere_reduit_le_nombre_de_quads() {
        data();
        for (stride, expected_top) in [(1u8, 256usize), (2, 64), (4, 16), (8, 4), (16, 1)] {
            let s = stride as usize;
            let mut chunk = Chunk::new(0, 0);
            for x in 0..16 {
                for z in 0..16 {
                    let checker = ((x / s) + (z / s)) % 2;
                    let y = 60 + 4 * checker as i32;
                    put(&mut chunk, x, y, z, BLOCK_STONE);
                }
            }
            let mesh = build_column_lod(&chunk, stride, 1);
            assert_eq!(mesh.stride, stride);
            assert_eq!(
                top_quads(&mesh),
                expected_top,
                "stride {stride} : damier sans fusion possible"
            );
            assert!(side_quads(&mesh) > 0, "les ruptures de hauteur ont des flancs");
        }
    }

    #[test]
    fn falaise_et_flancs_fusionnes() {
        data();
        let mut chunk = Chunk::new(0, 0);
        for x in 0..16 {
            for z in 0..16 {
                let y = if x < 8 { 60 } else { 64 };
                put(&mut chunk, x, y, z, BLOCK_STONE);
            }
        }
        let mesh = build_column_lod(&chunk, 4, 1);
        // La falaise est au plan x = 8, de y = 61 (dessus voisin) à 65 (dessus
        // de la cellule haute) ; les deux cellules le long de z fusionnent.
        let mut cliff = 0;
        for idx in mesh.indices.chunks_exact(6) {
            let base = idx[0] as usize;
            let q = &mesh.vertices[base..base + 4];
            if q.iter().all(|v| (v.position[0] - 8.0).abs() < 1e-4) {
                let ys: Vec<f32> = q.iter().map(|v| v.position[1]).collect();
                if ys.iter().any(|y| (y - 65.0).abs() < 1e-4)
                    && ys.iter().any(|y| (y - 61.0).abs() < 1e-4)
                {
                    cliff += 1;
                }
            }
        }
        assert_eq!(cliff, 1, "une seule face fusionnée le long de z");
    }

    #[test]
    fn normales_flancs_toutes_orientees_vers_exterieur() {
        data();
        // Colonne centrale surélevée (stride 4) : les quatre flancs intérieurs
        // et les quatre jupes de bord doivent tous avoir une normale sortante
        // pour ne pas être éliminés par le back-face culling.
        let mut chunk = Chunk::new(0, 0);
        for x in 0..16 {
            for z in 0..16 {
                let y = if (4..12).contains(&x) && (4..12).contains(&z) { 68 } else { 64 };
                put(&mut chunk, x, y, z, BLOCK_STONE);
            }
        }
        let mesh = build_column_lod(&chunk, 4, 1);
        let mut west_jupes = 0usize;
        let mut checked = 0usize;
        for idx in mesh.indices.chunks_exact(6) {
            let base = idx[0] as usize;
            let p: Vec<[f32; 3]> = mesh.vertices[base..base + 4]
                .iter()
                .map(|v| v.position)
                .collect();
            let min_y = p.iter().map(|v| v[1]).fold(f32::INFINITY, f32::min);
            let max_y = p.iter().map(|v| v[1]).fold(f32::NEG_INFINITY, f32::max);
            if (max_y - min_y).abs() <= 1e-4 {
                continue;
            }
            let a = [p[1][0] - p[0][0], p[1][1] - p[0][1], p[1][2] - p[0][2]];
            let b = [p[2][0] - p[0][0], p[2][1] - p[0][1], p[2][2] - p[0][2]];
            let n = [
                a[1] * b[2] - a[2] * b[1],
                a[2] * b[0] - a[0] * b[2],
                a[0] * b[1] - a[1] * b[0],
            ];
            let all_x_same = p.iter().all(|v| (v[0] - p[0][0]).abs() < 1e-4);
            let all_z_same = p.iter().all(|v| (v[2] - p[0][2]).abs() < 1e-4);
            // Cellules surélevées (centres 6 et 10) : jupes aux bords
            // (0/16) et falaises aux plans 4 et 12. Une normale doit pointer
            // vers le côté bas (extérieur de la bosse).
            if all_x_same {
                let plane_x = p[0][0];
                if (plane_x - 0.0).abs() < 1e-3 {
                    assert!(n[0] < 0.0, "jupe Ouest (x=0) doit regarder -X, n={n:?}");
                    west_jupes += 1;
                    checked += 1;
                } else if (plane_x - 16.0).abs() < 1e-3 {
                    assert!(n[0] > 0.0, "jupe Est (x=16) doit regarder +X, n={n:?}");
                    checked += 1;
                } else if (plane_x - 4.0).abs() < 1e-3 {
                    assert!(n[0] < 0.0, "falaise Ouest x=4 doit regarder -X, n={n:?}");
                    checked += 1;
                } else if (plane_x - 12.0).abs() < 1e-3 {
                    assert!(n[0] > 0.0, "falaise Est x=12 doit regarder +X, n={n:?}");
                    checked += 1;
                }
            } else if all_z_same {
                let plane_z = p[0][2];
                if (plane_z - 0.0).abs() < 1e-3 {
                    assert!(n[2] < 0.0, "jupe Nord (z=0) doit regarder -Z, n={n:?}");
                    checked += 1;
                } else if (plane_z - 16.0).abs() < 1e-3 {
                    assert!(n[2] > 0.0, "jupe Sud (z=16) doit regarder +Z, n={n:?}");
                    checked += 1;
                } else if (plane_z - 4.0).abs() < 1e-3 {
                    assert!(n[2] < 0.0, "falaise Nord z=4 doit regarder -Z, n={n:?}");
                    checked += 1;
                } else if (plane_z - 12.0).abs() < 1e-3 {
                    assert!(n[2] > 0.0, "falaise Sud z=12 doit regarder +Z, n={n:?}");
                    checked += 1;
                }
            }
        }
        assert_eq!(west_jupes, 1, "jupe Ouest présente et orientée -X");
        assert!(checked >= 8, "flancs vérifiés : {checked}");
    }

    #[test]
    fn eau_au_dessus_du_sol_et_couleur_de_carte() {
        data();
        let mut chunk = Chunk::new(0, 0);
        for x in 0..16 {
            for z in 0..16 {
                put(&mut chunk, x, 63, z, BLOCK_GRASS_BLOCK);
                for y in 64..=66 {
                    put(&mut chunk, x, y, z, BLOCK_WATER);
                }
            }
        }
        let mesh = build_column_lod(&chunk, 4, 1);
        assert_eq!(top_quads(&mesh), 1);
        let expected_y = 66.0 + 0.875;
        let water = state_rgb(default_state(BLOCK_WATER));
        let quad = mesh
            .indices
            .chunks_exact(6)
            .map(|idx| {
                let base = idx[0] as usize;
                &mesh.vertices[base..base + 4]
            })
            .find(|q| q.iter().all(|v| (v.position[1] - expected_y).abs() < 1e-4))
            .expect("surface d'eau");
        assert_eq!(&quad[0].color[..3], &water);
    }

    #[test]
    fn lumiere_echantillonnee_packee_et_non_fusionnee() {
        data();
        // Un seul voxel d'air de lumière choisie au-dessus du sol : la LOD
        // doit la lire (pas de lumière inventée) et la stocker dans l'alpha.
        let mut chunk = flat_chunk(64, BLOCK_STONE);
        chunk.set_light(8, 65, 8, (12 << 4) | 7);
        let mesh = build_column_lod(&chunk, 16, 1);
        assert_eq!(mesh.vertices[0].color[3], (12 << 4) | 7);

        // Deux cellules de stride 8 avec des lumières différentes ne doivent
        // pas fusionner en un seul quad (sinon une lumière écraserait l'autre).
        let mut chunk = flat_chunk(64, BLOCK_STONE);
        for x in 0..16 {
            for z in 0..16 {
                chunk.set_light(x, 65, z, 0x00);
            }
        }
        chunk.set_light(4, 65, 4, (15 << 4) | 0);
        let mesh = build_column_lod(&chunk, 8, 1);
        // Trois cellules sombres forment un L (deux rectangles gloutons) +
        // une cellule claire = 3 quads, aucune fusion entre lumières.
        assert_eq!(top_quads(&mesh), 3, "cellules éclairées séparément");
        assert!(mesh
            .vertices
            .iter()
            .any(|v| v.color[3] == (15 << 4)));
        assert!(mesh.vertices.iter().any(|v| v.color[3] == 0));
    }

    #[test]
    fn cache_lod_lru_budget_et_invalidation() {
        let make_mesh = |revision: u64| LodMesh {
            vertices: vec![
                LodVertex {
                    position: [0.0; 3],
                    color: [0; 4],
                };
                100
            ],
            indices: vec![0; 100],
            stride: 4,
            revision,
            min_y: 0.0,
            max_y: 0.0,
        };
        let one = make_mesh(1).byte_size();
        let mut store = LodStore::new(one * 2 + 100);
        assert!(store.insert((0, 0), 1, make_mesh(1)));
        assert!(store.insert((1, 0), 1, make_mesh(1)));
        assert_eq!(store.len(), 2);
        assert_eq!(store.bytes(), one * 2);

        // `get` rafraîchit (0,0) : l'entrée (1,0) devient la plus ancienne.
        assert!(store.get((0, 0), 1).is_some());
        assert_eq!(store.hits, 1);
        assert!(store.insert((2, 0), 1, make_mesh(1)));
        assert_eq!(store.len(), 2);
        assert_eq!(store.evictions, 1);
        assert!(store.get((1, 0), 1).is_none(), "(1,0) évincée (LRU)");
        assert_eq!(store.misses, 1);
        assert!(store.get((0, 0), 1).is_some());
        assert!(store.get((2, 0), 1).is_some());

        // Révision obsolète : miss et purge de l'entrée.
        assert!(store.get((0, 0), 2).is_none());
        assert!(!store.contains_key_for_test((0, 0)));

        // Mesh plus gros que le budget : refusé, cache intact.
        let huge = LodMesh {
            vertices: vec![
                LodVertex {
                    position: [0.0; 3],
                    color: [0; 4],
                };
                5000
            ],
            ..Default::default()
        };
        assert!(!store.insert((3, 0), 1, huge));
        assert!(store.get((2, 0), 1).is_some());

        // Élagage au-delà du rayon : seules les colonnes proches restent.
        store.clear();
        assert!(store.insert((0, 0), 1, make_mesh(1)));
        assert!(store.insert((5, 5), 1, make_mesh(1)));
        store.prune_outside((0, 0), 4);
        assert!(store.get((5, 5), 1).is_none());
        assert!(store.get((0, 0), 1).is_some());
        store.set_budget(0);
        assert!(store.is_empty());
        assert_eq!(store.bytes(), 0);
    }

    /// Éviction en masse (`set_budget`) : tri LRU unique, les colonnes les
    /// plus récemment utilisées survivent, l'empreinte reste sous le budget.
    #[test]
    fn eviction_en_masse_garde_les_plus_recentes() {
        let mesh = || LodMesh {
            vertices: vec![
                LodVertex {
                    position: [0.0; 3],
                    color: [0; 4],
                };
                10
            ],
            indices: vec![0; 12],
            stride: 4,
            revision: 1,
            min_y: 0.0,
            max_y: 0.0,
        };
        let one = mesh().byte_size();
        let mut store = LodStore::new(one * 500);
        for i in 0..200i32 {
            assert!(store.insert((i, 0), 1, mesh()));
        }
        assert_eq!(store.len(), 200);
        // Rafraîchit les 10 dernières (les plus récentes avant la baisse).
        for i in 190..200i32 {
            assert!(store.get((i, 0), 1).is_some());
        }
        // Budget pour 10 colonnes : seules les 10 plus récentes restent.
        store.set_budget(one * 10 + std::mem::size_of::<LodMesh>() * 10);
        let remaining = store.len();
        assert!(remaining >= 10 && remaining <= 12, "restant : {remaining}");
        assert!(store.bytes() <= store.budget_bytes());
        for i in 190..200i32 {
            assert!(
                store.get((i, 0), 1).is_some(),
                "colonne récente ({i},0) conservée"
            );
        }
        assert!(store.get((0, 0), 1).is_none(), "colonne ancienne évincée");
    }

    /// L'index LRU (`BTreeMap`) reste exactement synchronisé avec `entries`
    /// après `get` (rafraîchissement), remplacement, retrait, élagage et
    /// changement de budget : chaque éviction choisit la même victime qu'un
    /// modèle de référence (liste d'ancienneté).
    #[test]
    fn lru_index_synchronise_avec_les_entrees() {
        let mesh = || LodMesh {
            vertices: vec![
                LodVertex {
                    position: [0.0; 3],
                    color: [0; 4],
                };
                10
            ],
            indices: vec![0; 12],
            stride: 4,
            revision: 1,
            min_y: 0.0,
            max_y: 0.0,
        };
        let one = mesh().byte_size();
        // Capacité exactement 6 entrées (`byte_size` du mesh seul).
        let mut store = LodStore::new(one * 6);
        let mut order: Vec<ChunkKey> = Vec::new();
        for i in 0..6i32 {
            let key = (i, 0);
            assert!(store.insert(key, 1, mesh()));
            order.retain(|&k| k != key);
            order.push(key);
        }
        assert_eq!(store.len(), 6);
        assert_eq!(store.lru.len(), store.entries.len());
        // `get` sur (1,0) et (3,0) les remet en tête : (0,0) devient la LRU.
        for key in [(1, 0), (3, 0)] {
            assert!(store.get(key, 1).is_some());
            order.retain(|&k| k != key);
            order.push(key);
        }
        // Remplacement d'une clé existante : pas d'éviction, ordre mis à jour.
        assert!(store.insert((1, 0), 1, mesh()));
        order.retain(|&k| k != (1, 0));
        order.push((1, 0));
        assert_eq!(store.len(), 6);
        assert_eq!(store.evictions, 0);
        // Insertion à plein : la victime est l'élément le plus ancien (0,0).
        assert!(store.insert((99, 0), 1, mesh()));
        order.push((99, 0));
        let victim = order.remove(0);
        assert_eq!(victim, (0, 0));
        assert!(store.get(victim, 1).is_none(), "victime LRU {victim:?}");
        assert_eq!(store.len(), 6);
        assert_eq!(store.lru.len(), store.entries.len());
        // Retrait explicite + élagage hors rayon + budget 0.
        let kept = store.entries.keys().copied().next().unwrap();
        assert!(store.remove(kept));
        order.retain(|&k| k != kept);
        assert_eq!(store.lru.len(), store.entries.len());
        store.prune_outside((3, 0), 0);
        assert!(store.lru.iter().all(|(&(_, k), _)| k == (3, 0)));
        assert_eq!(store.lru.len(), store.entries.len());
        store.set_budget(0);
        assert!(store.lru.is_empty());
        assert!(store.entries.is_empty());
    }

    /// **Mesure reproductible** (`#[ignore]`) : insertion à cache plein (le cas
    /// qui stresse l'éviction LRU) et accès `get` chauds.
    /// `cargo test --bin minecraft_rs --profile test bench_lod_store_eviction -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bench_lod_store_eviction() {
        let make_mesh = || LodMesh {
            vertices: vec![
                LodVertex {
                    position: [0.0; 3],
                    color: [0; 4],
                };
                10
            ],
            indices: vec![0; 12],
            stride: 4,
            revision: 1,
            min_y: 0.0,
            max_y: 0.0,
        };
        let one = make_mesh().byte_size();
        // Capacité ~1024 colonnes (les octets comptent aussi le `LodMesh`).
        let capacity = 1024usize;
        let mut store = LodStore::new(one * capacity + std::mem::size_of::<LodMesh>() * capacity);
        let start = std::time::Instant::now();
        for i in 0..capacity as i32 {
            assert!(store.insert((i, 0), 1, make_mesh()));
        }
        let fill_ms = start.elapsed().as_secs_f64() * 1000.0;
        let start = std::time::Instant::now();
        // 2048 insertions à cache plein : 2048 évictions LRU.
        for i in capacity as i32..(capacity as i32 + 2048) {
            assert!(store.insert((i, 0), 1, make_mesh()));
        }
        let churn_ms = start.elapsed().as_secs_f64() * 1000.0;
        let start = std::time::Instant::now();
        for i in capacity as i32 + 2048 - capacity as i32..capacity as i32 + 2048 {
            assert!(store.get((i, 0), 1).is_some());
        }
        let get_ms = start.elapsed().as_secs_f64() * 1000.0;
        println!(
            "LodStore: remplissage {capacity} = {fill_ms:.3} ms ; 2048 remplacements à plein = {churn_ms:.3} ms ; {capacity} get = {get_ms:.3} ms (len={}, evictions={})",
            store.len(),
            store.evictions
        );
    }

    /// Accès de test sans exposer `contains_key` dans l'API publique.
    impl LodStore {
        fn contains_key_for_test(&self, key: ChunkKey) -> bool {
            self.entries.contains_key(&key)
        }
    }

    #[test]
    fn world_build_lod_column_sur_chunk_charge() {
        data();
        let mut world = World::with_seed(42);
        assert!(world.build_lod_column((0, 0), 4, 1).is_none(), "non chargée");
        let arc = world.get_or_create_chunk(0, 0);
        {
            let mut chunk = arc.lock().unwrap();
            for x in 0..16 {
                for z in 0..16 {
                    put(&mut chunk, x, 128, z, BLOCK_GRASS_BLOCK);
                }
            }
        }
        let mesh = world
            .build_lod_column((0, 0), 4, 9)
            .expect("colonne chargée");
        assert_eq!(mesh.stride, 4);
        assert_eq!(mesh.revision, 9);
        assert!(mesh.quad_count() > 0);
        // Alignement vertical : le dessus LOD coïncide avec le bloc local 128
        // (y = 129) comme le mesh pleine résolution, sans décalage min_y.
        assert!(mesh.max_y >= 129.0 - 1e-4, "max_y = {}", mesh.max_y);
        let top_quads_y = mesh
            .vertices
            .iter()
            .filter(|v| (v.position[1] - 129.0).abs() < 1e-4)
            .count();
        assert!(top_quads_y > 0, "dessus du bloc local 128 à y = 129");
    }

    #[test]
    fn lod_alignee_sur_le_mesher_pleine_resolution() {
        data();
        let mut world = World::with_seed(42);
        let arc = world.get_or_create_chunk(0, 0);
        {
            let mut chunk = arc.lock().unwrap();
            let local_y = world.dimension.to_local_y(64);
            for x in 0..16 {
                for z in 0..16 {
                    put(&mut chunk, x, local_y, z, BLOCK_STONE);
                }
            }
        }
        let full = world.build_lod_column((0, 0), 1, 1).expect("stride 1");
        let coarse = world.build_lod_column((0, 0), 8, 1).expect("stride 8");
        let expected_top = world.dimension.to_local_y(64) as f32 + 1.0;
        assert!((full.max_y - expected_top).abs() < 1e-4);
        assert!((coarse.max_y - expected_top).abs() < 1e-4);
    }

    #[test]
    fn hauteurs_batch_identiques_au_ponctuel_et_toit_nether_ignore() {
        data();
        use crate::world::gen::dimension::Dimension;
        for dimension in [Dimension::Overworld, Dimension::End, Dimension::Nether] {
            crate::world::gen::with_world_gen_dim(42, dimension, |g| {
                let top = g.lod_top_y_exclusive();
                let points: Vec<(i32, i32)> = (0..4)
                    .flat_map(|gz| (0..4).map(move |gx| (gx * 4 + 2, gz * 4 + 2)))
                    .collect();
                let batched = g.column_base_heights_batched(0, 0, &points, Some(top));
                for (index, &(x, z)) in points.iter().enumerate() {
                    let expected = g.base_height_below(x, z, top);
                    assert_eq!(
                        batched[index], expected,
                        "{dimension:?} ({x},{z}) batch != ponctuel"
                    );
                    if dimension == Dimension::Nether {
                        assert!(
                            batched[index] <= 123,
                            "le toit de bedrock Nether est ignoré (y={})",
                            batched[index]
                        );
                    }
                }
            })
            .expect("générateur");
        }
        // Un chunk Nether chargé échantillonne aussi sous le toit.
        let mut chunk = Chunk::new(0, 0);
        for x in 0..16 {
            for z in 0..16 {
                put(&mut chunk, x, 120, z, BLOCK_STONE);
                put(&mut chunk, x, 127, z, crate::world::gen::blocks::BLOCK_BEDROCK);
            }
        }
        let mesh = build_column_lod_for_dimension(&chunk, 8, 1, Dimension::Nether);
        assert!((mesh.max_y - 121.0).abs() < 1e-4, "sol sous le toit : {}", mesh.max_y);
    }

    #[test]
    fn worldgen_lod_lointain_et_palette_biome() {
        data();
        use crate::world::gen::biome;
        use crate::world::gen::dimension::Dimension;
        let biome_of = |key: &str| {
            let reg = biome::biome_registry().expect("registre de biomes");
            biome::biome(reg.id(key).expect("biome")).expect("biome")
        };
        let rgb_of = |color: u32| [((color >> 16) & 0xFF) as u8, ((color >> 8) & 0xFF) as u8, (color & 0xFF) as u8];
        let ocean = biome_of("minecraft:deep_ocean");
        let plains = biome_of("minecraft:plains");
        let desert_b = biome_of("minecraft:desert");
        let snowy = biome_of("minecraft:snowy_plains");
        // Cellule aquatique sous le niveau de la mer → eau à +0,875, teintée
        // par la couleur d'eau du biome (`Biome.getWaterColor`).
        let sea = Dimension::Overworld.to_local_y(63);
        let water = distant_surface_cell(
            Dimension::Overworld,
            "minecraft:deep_ocean",
            Some(ocean),
            3,
            -2,
            sea - 12,
            sea,
        );
        assert!((water.top_y - (sea as f32 - 12.0 + 0.875)).abs() < 1e-4);
        assert_eq!(water.rgb, rgb_of(water_color_of(ocean)));
        // Biome sec au-dessus de la mer → herbe teintée par le biome.
        let grass = distant_surface_cell(
            Dimension::Overworld,
            "minecraft:plains",
            Some(plains),
            3,
            -2,
            sea + 4,
            sea,
        );
        assert_eq!(grass.rgb, rgb_of(grass_color_of(plains, 3, -2).unwrap()));
        let desert = distant_surface_cell(
            Dimension::Overworld,
            "minecraft:desert",
            Some(desert_b),
            3,
            -2,
            sea + 4,
            sea,
        );
        assert_eq!(desert.rgb, state_rgb(default_state(BLOCK_SAND)));
        let snow = distant_surface_cell(
            Dimension::Overworld,
            "minecraft:snowy_plains",
            Some(snowy),
            3,
            -2,
            sea + 4,
            sea,
        );
        assert_eq!(snow.rgb, state_rgb(default_state(BLOCK_SNOW_BLOCK)));
        // Sans biome résolu (données absentes) : repli sur la couleur de carte.
        let fallback = distant_surface_cell(
            Dimension::Overworld,
            "minecraft:plains",
            None,
            3,
            -2,
            sea + 4,
            sea,
        );
        assert_eq!(fallback.rgb, state_rgb(default_state(BLOCK_GRASS_BLOCK)));
        // Biome sec sous le niveau de la mer : l'aquifère global remplit
        // quand même la colonne d'eau (même surface que les chunks réels).
        let flooded = distant_surface_cell(
            Dimension::Overworld,
            "minecraft:plains",
            Some(plains),
            3,
            -2,
            sea - 3,
            sea,
        );
        assert!((flooded.top_y - (sea as f32 - 3.0 + 0.875)).abs() < 1e-4);
        assert_eq!(flooded.rgb, rgb_of(water_color_of(plains)));

        // Colonne lointaine réelle générée sans chunk : déterministe et bornée.
        let mesh = build_worldgen_column_lod(42, Dimension::Overworld, (3, -2), 8, 1)
            .expect("worldgen disponible");
        assert_eq!(mesh.stride, 8);
        assert_eq!(mesh.revision, 1);
        assert!(!mesh.is_empty());
        assert!(mesh.min_y >= 0.0 && mesh.max_y <= 384.0, "y dans le monde");
        let again = build_worldgen_column_lod(42, Dimension::Overworld, (3, -2), 8, 1).unwrap();
        assert_eq!(mesh, again, "déterministe");
        // Le Nether est désormais maillé en LOD lointain sous son toit de
        // bedrock (terrain + lave), au lieu de renvoyer `None`.
        let nether = build_worldgen_column_lod(42, Dimension::Nether, (0, 0), 8, 1)
            .expect("LOD lointain du Nether");
        assert_eq!(nether.stride, 8);
        assert!(!nether.indices.is_empty(), "maillage non vide");
        let max_y = nether.max_y;
        assert!(max_y <= 123.0, "toit de bedrock ignoré (max_y {max_y})");
    }

    #[test]
    fn worldgen_lod_annulation_cooperative() {
        data();
        use crate::world::gen::dimension::Dimension;
        // Jeton déjà levé : aucun calcul, `None` immédiat.
        let none = build_worldgen_column_lod_cancelled(
            42,
            Dimension::Overworld,
            (3, -2),
            8,
            1,
            &|| true,
        );
        assert!(none.is_none(), "annulé avant de commencer");

        // Annulation en cours de route (après quelques points) : le calcul
        // s'arrête et ne renvoie pas de mesh partiel.
        let calls = std::cell::Cell::new(0usize);
        let partial = build_worldgen_column_lod_cancelled(
            42,
            Dimension::Overworld,
            (3, -2),
            8,
            1,
            &|| {
                let n = calls.get() + 1;
                calls.set(n);
                n > 6
            },
        );
        assert!(partial.is_none(), "annulé pendant l'échantillonnage");
        assert!(calls.get() <= 10, "arrêt rapide ({} contrôles)", calls.get());

        // Sans annulation : identique bit à bit à la version historique.
        let normal = build_worldgen_column_lod(42, Dimension::Overworld, (3, -2), 8, 1)
            .expect("worldgen");
        let live = build_worldgen_column_lod_cancelled(
            42,
            Dimension::Overworld,
            (3, -2),
            8,
            1,
            &|| false,
        )
        .expect("non annulé");
        assert_eq!(live, normal);

        // Même chose pour stride 1 (hauteurs batchées avec points de contrôle)
        // et pour le chemin hauteurs ponctuelles (stride > 4).
        for stride in [1u8, 16] {
            let cancelled = build_worldgen_column_lod_cancelled(
                42,
                Dimension::Overworld,
                (0, 0),
                stride,
                2,
                &|| true,
            );
            assert!(cancelled.is_none(), "stride {stride} annulé");
            let live = build_worldgen_column_lod_cancelled(
                42,
                Dimension::Overworld,
                (0, 0),
                stride,
                2,
                &|| false,
            )
            .expect("stride non annulé");
            assert_eq!(
                live,
                build_worldgen_column_lod(42, Dimension::Overworld, (0, 0), stride, 2)
                    .expect("référence")
            );
        }
    }

    /// Teinte de biome, canopée de feuilles, couche de neige et eau sur une
    /// colonne chargée (override `/fillbiome` pour un biome déterministe).
    #[test]
    fn teinte_biome_canopee_et_couche_de_neige_lod() {
        data();
        use crate::world::gen::biome;
        let reg = biome::biome_registry().expect("registre de biomes");
        let warm = reg.id("minecraft:warm_ocean").expect("warm_ocean");
        let jungle = reg.id("minecraft:jungle").expect("jungle");
        let biome_of = |id| biome::biome(id).expect("biome");
        let rgb_of = |color: u32| [((color >> 16) & 0xFF) as u8, ((color >> 8) & 0xFF) as u8, (color & 0xFF) as u8];

        // Herbe teintée par le biome (override sur les quarts de la surface).
        let mut chunk = flat_chunk(64, BLOCK_GRASS_BLOCK);
        for qx in 0..4 {
            for qz in 0..4 {
                assert!(chunk.set_biome_override_local(qx, 16, qz, Some(jungle)));
            }
        }
        let mesh = build_column_lod_with_seed(&chunk, 4, 1, None);
        let expected_grass = rgb_of(grass_color_of(biome_of(jungle), 0, 0).unwrap());
        assert_eq!(&mesh.vertices[0].color[..3], &expected_grass);
        assert_ne!(expected_grass, state_rgb(default_state(BLOCK_GRASS_BLOCK)));

        // Feuilles au-dessus de l'herbe : la canopée masque le sol et prend la
        // teinte de feuillage du biome.
        let leaves_id = crate::minecraft_data::id_by_name("oak_leaves").expect("oak_leaves");
        for x in 0..16 {
            for z in 0..16 {
                put(&mut chunk, x, 68, z, leaves_id);
            }
        }
        for qx in 0..4 {
            for qz in 0..4 {
                assert!(chunk.set_biome_override_local(qx, 17, qz, Some(jungle)));
            }
        }
        let mesh = build_column_lod_with_seed(&chunk, 4, 1, None);
        assert!(mesh.max_y >= 69.0 - 1e-4, "canopée à y = 69");
        let expected_foliage = rgb_of(
            crate::world::mesher::biome_color::foliage_color_of(biome_of(jungle)).unwrap(),
        );
        let map_leaves = state_rgb(default_state(leaves_id));
        assert_ne!(expected_foliage, map_leaves);
        let top_faces: Vec<&[LodVertex]> = mesh
            .indices
            .chunks_exact(6)
            .filter_map(|idx| {
                let base = idx[0] as usize;
                let q = &mesh.vertices[base..base + 4];
                q.iter()
                    .all(|v| (v.position[1] - 69.0).abs() < 1e-4)
                    .then_some(q)
            })
            .collect();
        assert!(!top_faces.is_empty());
        // Cellule (2,2) : ses 5×5 voisines sont dans le chunk surchargé ⇒
        // teinte de feuillage uniforme (les cellules de bord, dont le mélange
        // déborde sur les chunks voisins sans graine, gardent la carte).
        let interior = top_faces
            .iter()
            .find(|q| q.iter().any(|v| v.position[0] == 0.0 && v.position[2] == 0.0))
            .expect("quad de la cellule (2,2)");
        assert!(interior
            .iter()
            .all(|v| &v.color[..3] == &expected_foliage));
        assert!(top_faces.iter().all(|q| {
            q.iter().all(|v| {
                &v.color[..3] == &expected_foliage || &v.color[..3] == &map_leaves
            })
        }));

        // Eau : couleur d'eau du biome (`warm_ocean` 0x43D5EE).
        let mut chunk = Chunk::new(0, 0);
        for x in 0..16 {
            for z in 0..16 {
                put(&mut chunk, x, 60, z, BLOCK_STONE);
                put(&mut chunk, x, 64, z, BLOCK_WATER);
            }
        }
        for qx in 0..4 {
            for qz in 0..4 {
                assert!(chunk.set_biome_override_local(qx, 16, qz, Some(warm)));
            }
        }
        let mesh = build_column_lod_with_seed(&chunk, 4, 1, None);
        let expected_water = rgb_of(water_color_of(biome_of(warm)));
        let water_top = mesh
            .vertices
            .iter()
            .find(|v| (v.position[1] - 64.875).abs() < 1e-4)
            .expect("surface d'eau");
        assert_eq!(&water_top.color[..3], &expected_water);
        assert_eq!(expected_water, [0x43, 0xD5, 0xEE]);

        // Couche de neige (`layers=4` → 0,5 bloc au-dessus du bloc 65).
        let snow_id = crate::minecraft_data::id_by_name("snow").expect("snow");
        let snow_state = crate::world::block::state_with(snow_id, &[("layers", "4")])
            .expect("état snow[layer=4]");
        let mut chunk = flat_chunk(64, BLOCK_GRASS_BLOCK);
        for x in 0..16 {
            for z in 0..16 {
                assert!(chunk.set_state(x, 65, z, snow_state));
            }
        }
        let mesh = build_column_lod_with_seed(&chunk, 4, 1, None);
        assert!((mesh.max_y - 65.5).abs() < 1e-4, "neige à 65,5 (max {})", mesh.max_y);
        assert_eq!(
            &mesh.vertices[0].color[..3],
            &state_rgb(snow_state),
            "neige non teintée par le biome"
        );
    }

    /// L'échantillonnage saute les sections vides sans changer la surface
    /// retenue : terrain bas (section 0..1), terrain haut (section 18) et
    /// fluide posé au-dessus du sol.
    #[test]
    fn echantillonnage_saute_les_sections_vides() {
        data();
        use crate::world::chunk::BLOCK_WATER;
        let low = flat_chunk(20, BLOCK_STONE);
        let mesh = build_column_lod(&low, 4, 1);
        assert!((mesh.max_y - 21.0).abs() < 1e-4, "surface basse : {}", mesh.max_y);

        let mut pool = flat_chunk(20, BLOCK_STONE);
        for x in 0..16 {
            for z in 0..16 {
                put(&mut pool, x, 21, z, BLOCK_WATER);
            }
        }
        let mesh = build_column_lod(&pool, 4, 1);
        assert!(
            (mesh.max_y - 21.875).abs() < 1e-4,
            "eau au-dessus du sol : {}",
            mesh.max_y
        );

        let high = flat_chunk(300, BLOCK_STONE);
        let mesh = build_column_lod(&high, 4, 1);
        assert!((mesh.max_y - 301.0).abs() < 1e-4, "surface haute : {}", mesh.max_y);
    }

    /// **Bench (ignoré)** : coût et taille d'un mesh LOD vs colonne complète.
    /// `cargo test -p minecraft_rs lod_benchmark -- --ignored --nocapture`
    /// **Bench (ignoré)** : coût des hauteurs worldgen LOD par colonne,
    /// batch (1 `NoiseChunk`/colonne) vs ponctuel, stride 1/2/4/8. Lancer avec
    /// `cargo test --bin minecraft_rs --profile test bench_lod_hauteurs -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bench_lod_hauteurs_batch_vs_ponctuel() {
        data();
        use crate::world::gen::dimension::Dimension;
        crate::world::gen::with_world_gen_dim(42, Dimension::Overworld, |g| {
            for stride in [1u8, 2, 4, 8] {
                let s = stride as usize;
                let n = 16 / s;
                let center_off = if s == 1 { 0 } else { s / 2 };
                let points: Vec<(i32, i32)> = (0..n)
                    .flat_map(|gz| {
                        (0..n).map(move |gx| {
                            (
                                (gx * s + center_off) as i32,
                                (gz * s + center_off) as i32,
                            )
                        })
                    })
                    .collect();
                let top = g.lod_top_y_exclusive();
                let iterations = if stride <= 2 { 4 } else { 12 };
                let t0 = std::time::Instant::now();
                for _ in 0..iterations {
                    let _ = g.column_base_heights_batched(0, 0, &points, Some(top));
                }
                let batch_ms = t0.elapsed().as_secs_f64() * 1000.0 / iterations as f64;
                let t1 = std::time::Instant::now();
                for _ in 0..iterations {
                    let _: Vec<i32> = points
                        .iter()
                        .map(|&(x, z)| g.base_height_below(x, z, top))
                        .collect();
                }
                let single_ms = t1.elapsed().as_secs_f64() * 1000.0 / iterations as f64;
                println!(
                    "[LOD-HEIGHTS] stride {stride} ({} points) : ponctuel {single_ms:.3} ms, batch {batch_ms:.3} ms, gain ×{:.2}",
                    points.len(),
                    single_ms / batch_ms.max(1e-6)
                );
            }
        })
        .expect("générateur");
    }

    /// **Bench (ignoré)** : hauteurs worldgen LOD réutilisant les paquets par
    /// cellule (`_into_cells`) contre la variante qui réalloue `cells` et le
    /// résultat à chaque colonne. Lancer avec
    /// `cargo test --bin minecraft_rs --profile test bench_lod_hauteurs_reutilisees -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bench_lod_hauteurs_reutilisees() {
        data();
        use crate::world::gen::dimension::Dimension;
        crate::world::gen::with_world_gen_dim(42, Dimension::Overworld, |g| {
            for stride in [1u8, 2, 4, 8] {
                let s = stride as usize;
                let n = 16 / s;
                let center_off = if s == 1 { 0 } else { s / 2 };
                let points: Vec<(i32, i32)> = (0..n)
                    .flat_map(|gz| {
                        (0..n).map(move |gx| {
                            (
                                (gx * s + center_off) as i32,
                                (gz * s + center_off) as i32,
                            )
                        })
                    })
                    .collect();
                let top = g.lod_top_y_exclusive();
                let iterations = if stride <= 2 { 6 } else { 20 };
                let start = std::time::Instant::now();
                for _ in 0..iterations {
                    let out = g
                        .column_base_heights_batched_cancelled(
                            0, 0, &points, Some(top), &|| false,
                        )
                        .expect("hauteurs");
                    std::hint::black_box(out);
                }
                let alloc_ms = start.elapsed().as_secs_f64() * 1000.0 / iterations as f64;
                let mut result = Vec::new();
                let mut cells = Vec::new();
                let mut reused_ms = f64::INFINITY;
                for _ in 0..3 {
                    let start = std::time::Instant::now();
                    for _ in 0..iterations {
                        assert!(g.column_base_heights_batched_cancelled_into_cells(
                            0, 0, &points, Some(top), &mut result, &mut cells, &|| false,
                        ));
                        std::hint::black_box(&result);
                    }
                    reused_ms = reused_ms.min(
                        start.elapsed().as_secs_f64() * 1000.0 / iterations as f64,
                    );
                }
                let reference = g
                    .column_base_heights_batched_cancelled(
                        0, 0, &points, Some(top), &|| false,
                    )
                    .expect("hauteurs");
                assert_eq!(result, reference);
                println!(
                    "[LOD-HEIGHTS-REUSE] stride {stride} ({} points) : alloc {alloc_ms:.3} ms, réutilisé {reused_ms:.3} ms, ×{:.2}",
                    points.len(),
                    alloc_ms / reused_ms.max(1e-6)
                );
            }
        })
        .expect("générateur");
    }

    #[test]
    #[ignore]
    fn lod_benchmark() {
        data();
        let mut world = World::with_seed(42);
        let arc = world.get_or_create_chunk(0, 0);
        let chunk = arc.lock().unwrap();
        let t0 = std::time::Instant::now();
        let full = crate::world::mesher::GreedyMesher::mesh_chunk_with_seed(
            &chunk,
            &Default::default(),
            Some(42),
        );
        let full_ms = t0.elapsed().as_secs_f64() * 1000.0;
        println!(
            "colonnes pleine résolution : {} sommets en {:.2} ms",
            full.vertex_count, full_ms
        );
        for stride in [2u8, 4, 8, 16] {
            let t = std::time::Instant::now();
            let mesh = build_column_lod(&chunk, stride, 1);
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            println!(
                "LOD stride {stride:2} : {:4} quads, {:5} octets en {:.3} ms",
                mesh.quad_count(),
                mesh.byte_size(),
                ms
            );
        }
    }

    /// **Bench (ignoré)** : coût de `build_column_lod` sur un chunk réaliste
    /// (terrain aux sections basses, grande plage d'air au-dessus) pour les
    /// strides 2/4/8/16. Mesure reproductible avant/après l'optimisation par
    /// sections non vides. Lancer avec
    /// `cargo test --bin minecraft_rs --profile test bench_lod_colonne_terrain -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bench_lod_colonne_terrain() {
        data();
        let mut chunk = Chunk::new(0, 0);
        for y in 0..64 {
            for x in 0..16 {
                for z in 0..16 {
                    let id = if (x as i32 * 7 + z as i32 * 13 + y as i32 * 3) % 97 == 0 {
                        BLOCK_GRASS_BLOCK
                    } else {
                        BLOCK_STONE
                    };
                    chunk.set_block(x, y, z, id);
                }
            }
        }
        for x in 0..16 {
            for z in 0..16 {
                chunk.set_block(x, 64, z, BLOCK_GRASS_BLOCK);
            }
        }
        let mut results = Vec::new();
        for stride in [2u8, 4, 8, 16] {
            let iterations = 40;
            let mut best = std::time::Duration::MAX;
            let mut quads = 0usize;
            for _ in 0..iterations {
                let t = std::time::Instant::now();
                let mesh = build_column_lod(&chunk, stride, 1);
                let elapsed = t.elapsed();
                quads = mesh.quad_count();
                std::hint::black_box(mesh.byte_size());
                if elapsed < best {
                    best = elapsed;
                }
            }
            results.push((stride, best, quads));
            println!(
                "[LOD-TERRAIN] stride {stride:2} : {quads:4} quads, meilleur {:.3} ms",
                best.as_secs_f64() * 1000.0
            );
        }
        assert!(results.iter().all(|(_, _, q)| *q > 0));
    }

    /// **Bench (ignoré)** : coût de `build_column_lod` sur une colonne
    /// accidentée et colorée (reliefs, falaises, blocs variés) : beaucoup de
    /// quads et de murs, scénario où les allocations du maillage LOD pèsent.
    /// Lancer avec
    /// `cargo test --bin minecraft_rs --profile test bench_lod_colonne_accidentee -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bench_lod_colonne_accidentee() {
        data();
        let ids = [
            BLOCK_GRASS_BLOCK,
            BLOCK_STONE,
            BLOCK_DIRT,
            BLOCK_SAND,
            BLOCK_SNOW,
            crate::minecraft_data::id_by_name("terracotta").unwrap_or(BLOCK_STONE),
            crate::minecraft_data::id_by_name("oak_leaves").unwrap_or(BLOCK_STONE),
        ];
        let mut chunk = Chunk::new(0, 0);
        for x in 0..16usize {
            for z in 0..16usize {
                let h = 40
                    + ((x * 17 + z * 29 + x * z) % 23)
                    + if (x + z) % 5 == 0 { 12 } else { 0 };
                for y in 0..h.min(120) {
                    let id = if y == h - 1 {
                        ids[(x * 3 + z * 5) % ids.len()]
                    } else {
                        BLOCK_STONE
                    };
                    chunk.set_block(x, y, z, id);
                }
            }
        }
        for stride in [1u8, 2, 4, 8, 16] {
            let iterations = if stride <= 2 { 120 } else { 400 };
            let mut best = std::time::Duration::MAX;
            let mut quads = 0usize;
            for _ in 0..iterations {
                let t = std::time::Instant::now();
                let mesh = build_column_lod(&chunk, stride, 1);
                let elapsed = t.elapsed();
                quads = mesh.quad_count();
                std::hint::black_box(mesh.byte_size());
                if elapsed < best {
                    best = elapsed;
                }
            }
            println!(
                "[LOD-ACCIDENTE] stride {stride:2} : {quads:4} quads, meilleur {:.4} ms",
                best.as_secs_f64() * 1000.0
            );
            assert!(quads > 0);
        }
    }

    /// La table dense `state → RGB` (LOD) est bit à bit identique au calcul
    /// direct pour tous les états installés (journaux selon l'axe, lits selon
    /// `part`, blocs colorés, air).
    #[test]
    fn table_rgb_lod_identique_au_calcul_direct() {
        data();
        for state in 0..crate::world::block::state_count() as u16 {
            assert_eq!(
                state_rgb(state),
                state_rgb_slow(state),
                "couleur LOD de l'état {state}"
            );
        }
        assert_eq!(state_rgb(u16::MAX), state_rgb_slow(u16::MAX));
    }

    /// **Mesure reproductible** (`#[ignore]`) : 100 000 résolutions
    /// `state_rgb` sur un mélange d'états (air, pierre, herbe, sable, neige,
    /// journaux orientés, lits tête/pied) — calcul direct vs table dense.
    /// `cargo test --bin minecraft_rs --profile test bench_lod_state_rgb -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_lod_state_rgb() {
        data();
        let id = |name: &str| crate::minecraft_data::id_by_name(name).unwrap();
        let mut states: Vec<u16> = vec![
            0,
            default_state(BLOCK_STONE),
            default_state(BLOCK_GRASS_BLOCK),
            default_state(BLOCK_SAND),
            default_state(BLOCK_SNOW_BLOCK),
            crate::world::block::state_with(id("oak_log"), &[("axis", "x")]).unwrap(),
            crate::world::block::state_with(id("oak_log"), &[("axis", "y")]).unwrap(),
            crate::world::block::state_with(id("white_bed"), &[("part", "head")]).unwrap(),
            crate::world::block::state_with(id("white_bed"), &[("part", "foot")]).unwrap(),
        ];
        // Complète avec des états répartis sur tout le registre.
        for i in 0..55u16 {
            states.push((i * 437) % crate::world::block::state_count() as u16);
        }
        let n = 100_000usize;
        let mut acc_slow = [0u64; 3];
        let mut acc_fast = [0u64; 3];
        let mut best_slow = f64::MAX;
        let mut best_fast = f64::MAX;
        for _ in 0..5 {
            let t = std::time::Instant::now();
            for i in 0..n {
                let rgb = state_rgb_slow(states[i % states.len()]);
                acc_slow[0] += rgb[0] as u64;
                acc_slow[1] += rgb[1] as u64;
                acc_slow[2] += rgb[2] as u64;
            }
            best_slow = best_slow.min(t.elapsed().as_secs_f64() * 1000.0);
            let t = std::time::Instant::now();
            for i in 0..n {
                let rgb = state_rgb(states[i % states.len()]);
                acc_fast[0] += rgb[0] as u64;
                acc_fast[1] += rgb[1] as u64;
                acc_fast[2] += rgb[2] as u64;
            }
            best_fast = best_fast.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        assert_eq!(acc_slow, acc_fast);
        println!(
            "[LOD-RGB] {n} résolutions : direct {best_slow:.3} ms → table dense {best_fast:.3} ms (×{:.2})",
            best_slow / best_fast.max(1e-9)
        );
    }

    /// **Mesure reproductible** (`#[ignore]`) : coût complet d'une colonne
    /// LOD **lointaine** (`build_worldgen_column_lod` : hauteurs + biomes +
    /// palette de surface + maillage) sur 9 colonnes d'un patch 3×3, strides
    /// 2 et 4. `cargo test --bin minecraft_rs --profile test
    /// bench_lod_colonne_lointaine -- --ignored --nocapture --test-threads=1`.
    #[test]
    #[ignore]
    fn bench_lod_colonne_lointaine() {
        data();
        use crate::world::gen::dimension::Dimension;
        for stride in [2u8, 4] {
            let iterations = if stride == 2 { 4 } else { 10 };
            let mut best = f64::MAX;
            let mut quads = 0usize;
            for _ in 0..iterations {
                let t = std::time::Instant::now();
                let mut acc = 0usize;
                for cz in -1..=1 {
                    for cx in -1..=1 {
                        let mesh = build_worldgen_column_lod(
                            42,
                            Dimension::Overworld,
                            (cx, cz),
                            stride,
                            1,
                        )
                        .expect("colonne lointaine");
                        acc += mesh.quad_count();
                    }
                }
                best = best.min(t.elapsed().as_secs_f64() * 1000.0);
                quads = acc;
            }
            println!(
                "[LOD-LOINTAIN] stride {stride} : 9 colonnes ({quads} quads) en {best:.3} ms ({:.3} ms/colonne)",
                best / 9.0
            );
        }
    }
}
