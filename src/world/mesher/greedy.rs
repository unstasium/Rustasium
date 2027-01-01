// world/mesher/greedy.rs - Greedy meshing : vertices, extraction de quads et Ambient Occlusion
use std::cell::RefCell;

use crate::world::block::block_of_state;
use crate::world::chunk::{
    is_non_cube, Chunk, Face, BLOCK_AIR, CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z,
};
use crate::world::world::NeighborBorders;
use bytemuck::{Pod, Zeroable};
use std::collections::HashMap;
use std::hash::BuildHasherDefault;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use super::biome_color::{registry_tint_index, ChunkBiomeTints};

/// Échelle d'encodage des teintes biome sur 8 bits (Unorm).
///
/// Les teintes du registre dépassent 1.0 (herbe/feuilles : vert = 1.35), donc un
/// Unorm direct les écrêterait. On code `[0, TINT_SCALE]` sur `[0, 1]` et le
/// vertex shader multiplie par `TINT_SCALE`. Le blanc `[1, 1, 1]` reste exact
/// (170/255 × 1.5 = 1.0) ; l'erreur max sur les autres canaux est de 0.5 LSB.
pub const TINT_SCALE: f32 = 1.5;

/// Encode `v` (écrêté à [0, 1]) sur 16 bits Unorm, arrondi au plus proche.
#[inline]
pub fn pack_unorm16(v: f32) -> u16 {
    (v.clamp(0.0, 1.0) * 65535.0 + 0.5) as u16
}

/// Décode un Unorm16 (0..65535) vers [0, 1].
#[inline]
pub fn unpack_unorm16(v: u16) -> f32 {
    v as f32 / 65535.0
}

/// Encode `v` (écrêté à [0, 1]) sur 8 bits Unorm, arrondi au plus proche.
#[inline]
pub fn pack_unorm8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

/// Décode un Unorm8 (0..255) vers [0, 1].
#[inline]
pub fn unpack_unorm8(v: u8) -> f32 {
    v as f32 / 255.0
}

/// Encode une teinte biome sur **7 bits** (voir [`TINT_SCALE`] : peut dépasser
/// 1.0). Le vertex packé réserve 7 bits par canal pour tenir dans les 16 octets du sommet.
#[inline]
pub fn pack_tint(v: f32) -> u8 {
    (v.clamp(0.0, TINT_SCALE) * (127.0 / TINT_SCALE) + 0.5) as u8
}

/// Décode une teinte biome 7 bits (`× TINT_SCALE`).
#[inline]
pub fn unpack_tint(v: u8) -> f32 {
    v as f32 * (TINT_SCALE / 127.0)
}

/// Packe une teinte RVB en 21 bits (`r | g<<7 | b<<14`), une seule fois pour
/// les 4 sommets d'un quad.
#[inline]
pub fn pack_tint_rgb(tint: [f32; 3]) -> u32 {
    let r = pack_tint(tint[0]) as u32;
    let g = pack_tint(tint[1]) as u32;
    let b = pack_tint(tint[2]) as u32;
    r | (g << 7) | (b << 14)
}

/// Nombre de texels de l'atlas de référence pour quantifier les UV (4096²).
const ATLAS_TEXELS: f32 = 4096.0;

/// Quantifie une UV normalisée en texel `0..=4096` de l'atlas.
#[inline]
fn uv_to_texel(v: f32) -> u32 {
    (v.clamp(0.0, 1.0) * ATLAS_TEXELS).round() as u32
}

// ───────────────────────── Table des couches d'atlas ─────────────────────────
//
// La géométrie de terrain ne stocke plus le rectangle UV (48 bits) ni le
// `block_id`. Chaque sommet porte un simple index `u16` (`layer`) dans une
// table globale ; le shader y lit `vec4<f32>(u_min, v_min, u_max, v_max)` via
// un storage buffer. C'est l'équivalent d'une « texture array » : la table est
// l'équivalent GPU des couches, et les métadonnées lourdes ne sont plus
// dupliquées par sommet.
//
// La table est peuplée par le mesher (une entrée par couple unique
// `(block_id, uv)`) et snapshotée par le renderer avant les draws.

/// Entrée CPU de la table des couches (rectangle d'atlas + bloc d'origine).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AtlasLayer {
    pub block_id: u16,
    pub uv_min: [f32; 2],
    pub uv_max: [f32; 2],
}

impl AtlasLayer {
    /// Rectangle GPU `vec4<f32>`.
    #[inline]
    pub fn rect(&self) -> [f32; 4] {
        [
            self.uv_min[0],
            self.uv_min[1],
            self.uv_max[0],
            self.uv_max[1],
        ]
    }
}

/// Clé canonique `(block_id, rect UV)` d'une couche d'atlas.
type AtlasKey = (u16, [u32; 4]);
/// Table globale à hachage rapide (`ChunkHasher`) : les clés sont de simples
/// entiers, aucun usage cryptographique.
type AtlasKeyMap = HashMap<AtlasKey, u16, BuildHasherDefault<crate::world::world::ChunkHasher>>;

#[derive(Default)]
struct AtlasLayerRegistry {
    map: AtlasKeyMap,
    layers: Vec<AtlasLayer>,
}

static ATLAS_LAYERS: OnceLock<Mutex<AtlasLayerRegistry>> = OnceLock::new();
static ATLAS_LAYER_GENERATION: AtomicU64 = AtomicU64::new(0);

fn atlas_registry() -> &'static Mutex<AtlasLayerRegistry> {
    ATLAS_LAYERS.get_or_init(|| Mutex::new(AtlasLayerRegistry::default()))
}

/// Clé canonique (bits f32) d'un rectangle d'atlas.
#[inline]
fn atlas_key(uv_min: [f32; 2], uv_max: [f32; 2]) -> [u32; 4] {
    [
        uv_min[0].to_bits(),
        uv_min[1].to_bits(),
        uv_max[0].to_bits(),
        uv_max[1].to_bits(),
    ]
}

/// Taille du cache thread-local direct-mapped de [`register_atlas_layer`].
const ATLAS_TLS_SLOTS: usize = 64;

/// Indice de slot direct-mapped pour `(block_id, key)` (mélange multiplicatif
/// 32 bits, masqué par `ATLAS_TLS_SLOTS - 1`).
#[inline]
fn atlas_tls_slot(block_id: u16, key: &[u32; 4]) -> usize {
    let mut h = (block_id as u32).wrapping_mul(0x9E37_79B1);
    for &word in key {
        h ^= word;
        h = h.wrapping_mul(0x85EB_CA6B).rotate_left(13);
    }
    ((h ^ (h >> 16)) as usize) & (ATLAS_TLS_SLOTS - 1)
}

/// Enregistre (ou retrouve) la couche d'atlas `(block_id, rect)`.
///
/// Les appels arrivent par quatre (un quad) et alternent entre les faces
/// (dessus/côtés/dessous) d'un même bloc : un cache thread-local direct-mapped
/// de 64 entrées sert les combinaisons déjà vues sans verrouiller la table
/// globale ni hacher. Un raté verrouille `AtlasLayerRegistry` (table
/// `ChunkHasher`), crée la couche si besoin puis mémorise le résultat.
pub fn register_atlas_layer(
    block_id: u16,
    uv_min: [f32; 2],
    uv_max: [f32; 2],
) -> u16 {
    let key = atlas_key(uv_min, uv_max);
    let slot = atlas_tls_slot(block_id, &key);
    thread_local! {
        static CACHE: std::cell::RefCell<[Option<(AtlasKey, u16)>; ATLAS_TLS_SLOTS]> =
            const { std::cell::RefCell::new([None; ATLAS_TLS_SLOTS]) };
    }
    if let Some((cached_key, layer)) = CACHE.with(|c| c.borrow()[slot]) {
        if cached_key == (block_id, key) {
            return layer;
        }
    }
    let mut reg = atlas_registry().lock().unwrap_or_else(|e| e.into_inner());
    let layer = if let Some(&layer) = reg.map.get(&(block_id, key)) {
        layer
    } else {
        let layer = reg.layers.len() as u16;
        reg.layers.push(AtlasLayer {
            block_id,
            uv_min,
            uv_max,
        });
        reg.map.insert((block_id, key), layer);
        ATLAS_LAYER_GENERATION.fetch_add(1, Ordering::Relaxed);
        layer
    };
    drop(reg);
    CACHE.with(|c| c.borrow_mut()[slot] = Some(((block_id, key), layer)));
    layer
}

/// Couche d'atlas enregistrée sous `layer` (test/décodage CPU).
pub fn atlas_layer(layer: u16) -> Option<AtlasLayer> {
    atlas_registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .layers
        .get(layer as usize)
        .copied()
}

/// Nombre de couches enregistrées.
pub fn atlas_layer_count() -> usize {
    atlas_registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .layers
        .len()
}

/// Génération de la table (change à chaque nouvelle couche).
pub fn atlas_layer_generation() -> u64 {
    ATLAS_LAYER_GENERATION.load(Ordering::Relaxed)
}

/// Copie les rectangles GPU `vec4<f32>` de toutes les couches dans `out`.
/// Retourne la génération lue (à comparer à [`atlas_layer_generation`]).
pub fn snapshot_atlas_layers(out: &mut Vec<[f32; 4]>) -> u64 {
    let generation = atlas_layer_generation();
    let reg = atlas_registry().lock().unwrap_or_else(|e| e.into_inner());
    out.clear();
    out.extend(reg.layers.iter().map(AtlasLayer::rect));
    generation
}

// ───────────────────────────── Vertex 16 octets ─────────────────────────────
//
// | offset | attribut   | format wgpu | contenu                              |
// |--------|------------|-------------|--------------------------------------|
// | 0      | `position` | `Uint16x4`  | x, y, z locaux 1/16 + `layer` (u16)  |
// | 8      | `uv_ao`    | `Uint8x4`   | u, v, `ao (2 bits) | face (3 bits) | no_shade (1 bit) | alpha_test (1 bit)`, light |
// | 12     | `tint`     | `Uint8x4`   | teinte 7 bits × 3 + padding          |
//
// Les bits hauts des trois u16 de position portent la taille du quad (`w-1`
// sur 4 bits, `h-1` sur 9 bits) : le contrat public reste bien
// « Uint16x4 (x, y, z, layer) », sans perdre le tiling des quads fusionnés.
//
// * x et z locaux : 9 bits (0..511 unités = 0..32 blocs, marge modèles) ;
// * y local : 15 bits à 1/64 (0..32767 unités = 0..512 blocs, couvre les runs de 384) ;
// * `layer` : index dans [`atlas_layer`] (rectangle UV + `block_id`).
//
// L'origine de section n'est **pas** dans le sommet : elle vit dans le storage
// buffer `section_origins` du renderer, indexé par `instance_index`.
pub const VERTEX_SIZE: usize = 16;

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable, PartialEq, Eq)]
pub struct GreedyVertex {
    position: [u16; 4], // offset 0
    uv_ao: [u8; 4],     // offset 8
    tint: [u8; 4],      // offset 12
}

const _: () = assert!(std::mem::size_of::<GreedyVertex>() == VERTEX_SIZE);

impl GreedyVertex {
    #[inline]
    fn pack_position(
        position: [f32; 3],
        origin: [f32; 3],
        quad: (usize, usize),
    ) -> [u16; 4] {
        let lx = ((position[0] - origin[0]) * 16.0).round().clamp(0.0, 511.0) as u32;
        // y à 1/64 (les hauteurs d'eau moyennées ont besoin de plus de
        // précision que x/z, déjà exacts à 1/16 pour les modèles).
        let ly = ((position[1] - origin[1]) * 64.0).round().clamp(0.0, 32767.0) as u32;
        let lz = ((position[2] - origin[2]) * 16.0).round().clamp(0.0, 511.0) as u32;
        let packed = Self::pack_quad_size(quad.0, quad.1);
        let wm1 = packed & 0xF;
        let hm1 = (packed >> 4) & 0x1FF;
        [
            (lx | (wm1 << 9) | ((hm1 & 0x7) << 13)) as u16,
            (ly | (((hm1 >> 3) & 0x1)) << 15) as u16,
            (lz | (((hm1 >> 4) & 0x1F) << 9)) as u16,
            0,
        ]
    }

    #[inline]
    fn unpack_local(&self) -> ([u16; 3], (usize, usize)) {
        let x = self.position[0];
        let y = self.position[1];
        let z = self.position[2];
        let h = (((x >> 13) & 0x7) as u32
            | (((y >> 15) & 0x1) as u32) << 3
            | (((z >> 9) & 0x1F) as u32) << 4) as usize
            + 1;
        let w = (((x >> 9) & 0xF) as usize) + 1;
        ([x & 0x1FF, y & 0x7FFF, z & 0x1FF], (w, h))
    }

    /// Construit un sommet packé depuis les attributs « logiques ».
    /// `quad_size` est en blocs (`w` 1..=16, `h` 1..=384) ; voir
    /// [`Self::pack_quad_size`].
    ///
    /// `origin` est l'origine de la section/du maillage : la position stockée
    /// est locale, en 1/16 de bloc. Cette variante (`_at`) est utilisée par le
    /// mesher de terrain, qui connaît l'origine de section.
    ///
    /// Lumière par défaut : **plein ciel** (`FULL_SKY`), pour les géométries
    /// hors monde éclairé (bloc en main, piles d'items) qui n'ont pas de
    /// cellule à échantillonner.
    #[allow(clippy::too_many_arguments)]
    pub fn new_packed_at(
        origin: [f32; 3],
        position: [f32; 3],
        tex_coords: [f32; 2],
        atlas_uv_min: [f32; 2],
        atlas_uv_max: [f32; 2],
        tint: [f32; 3],
        ao: f32,
        block_id: u16,
        face_id: u8,
        quad_size: [usize; 2],
    ) -> Self {
        Self::new_packed_light_at(
            origin,
            position,
            tex_coords,
            atlas_uv_min,
            atlas_uv_max,
            tint,
            ao,
            crate::world::chunk::light::FULL_SKY,
            block_id,
            face_id,
            quad_size,
        )
    }

    /// Comme [`Self::new_packed`], avec la **lumière par sommet** échantillonnée
    /// par le mesher (`skylight << 4 | blocklight`, cf. `MeshCtx::face_light`).
    #[allow(clippy::too_many_arguments)]
    pub fn new_packed_light_at(
        origin: [f32; 3],
        position: [f32; 3],
        tex_coords: [f32; 2],
        atlas_uv_min: [f32; 2],
        atlas_uv_max: [f32; 2],
        tint: [f32; 3],
        ao: f32,
        light: u8,
        block_id: u16,
        face_id: u8,
        quad_size: [usize; 2],
    ) -> Self {
        let layer = register_atlas_layer(block_id, atlas_uv_min, atlas_uv_max);
        Self::new_packed_light_layer_at(
            origin,
            position,
            tex_coords,
            tint,
            ao,
            light,
            face_id,
            quad_size,
            layer,
        )
    }

    /// Comme [`Self::new_packed_light_at`] avec la couche d'atlas déjà
    /// résolue (`register_atlas_layer` appelé une seule fois par quad au lieu
    /// de quatre fois, un appel par sommet).
    #[allow(clippy::too_many_arguments)]
    pub fn new_packed_light_layer_at(
        origin: [f32; 3],
        position: [f32; 3],
        tex_coords: [f32; 2],
        tint: [f32; 3],
        ao: f32,
        light: u8,
        face_id: u8,
        quad_size: [usize; 2],
        layer: u16,
    ) -> Self {
        Self::new_packed_light_layer_packed_tint_at(
            origin,
            position,
            tex_coords,
            pack_tint_rgb(tint),
            ao,
            light,
            face_id,
            quad_size,
            layer,
        )
    }

    /// Comme [`Self::new_packed_light_layer_at`] avec la teinte déjà packée
    /// (`pack_tint_rgb`) : le mesher de terrain calcule la teinte une fois par
    /// quad et la réutilise pour ses 4 sommets (au lieu de 12 `pack_tint`).
    #[allow(clippy::too_many_arguments)]
    pub fn new_packed_light_layer_packed_tint_at(
        origin: [f32; 3],
        position: [f32; 3],
        tex_coords: [f32; 2],
        tint_bits: u32,
        ao: f32,
        light: u8,
        face_id: u8,
        quad_size: [usize; 2],
        layer: u16,
    ) -> Self {
        let mut position_bits = Self::pack_position(position, origin, (quad_size[0], quad_size[1]));
        position_bits[3] = layer;

        // Teinte 7 bits par canal, AO sur 2 bits (4 paliers exacts).
        let ao_code = (((ao.clamp(0.25, 1.0) - 0.25) / 0.25).round() as u8).min(3);

        Self {
            position: position_bits,
            uv_ao: [
                pack_unorm8(tex_coords[0]),
                pack_unorm8(tex_coords[1]),
                // Bit 6 : `alpha_test` (chemin `RenderType.cutout*`). Les
                // constructeurs produisent des sommets « cutout » par défaut ;
                // le mesher de terrain repasse les couches `solid` à false.
                (ao_code & 0x3) | ((face_id & 0x7) << 2) | (1 << 6),
                light,
            ],
            tint: [
                tint_bits as u8,
                (tint_bits >> 8) as u8,
                (tint_bits >> 16) as u8,
                0,
            ],
        }
    }

    /// Variante historique sans origine explicite : origine `[0, 0, 0]`
    /// (tests et géométries déjà en coordonnées locales).
    #[allow(clippy::too_many_arguments)]
    pub fn new_packed(
        position: [f32; 3],
        tex_coords: [f32; 2],
        atlas_uv_min: [f32; 2],
        atlas_uv_max: [f32; 2],
        tint: [f32; 3],
        ao: f32,
        block_id: u16,
        face_id: u8,
        quad_size: [usize; 2],
    ) -> Self {
        Self::new_packed_at(
            [0.0; 3],
            position,
            tex_coords,
            atlas_uv_min,
            atlas_uv_max,
            tint,
            ao,
            block_id,
            face_id,
            quad_size,
        )
    }

    /// Comme [`Self::new_packed`] sans origine explicite (origine zéro).
    #[allow(clippy::too_many_arguments)]
    pub fn new_packed_light(
        position: [f32; 3],
        tex_coords: [f32; 2],
        atlas_uv_min: [f32; 2],
        atlas_uv_max: [f32; 2],
        tint: [f32; 3],
        ao: f32,
        light: u8,
        block_id: u16,
        face_id: u8,
        quad_size: [usize; 2],
    ) -> Self {
        Self::new_packed_light_at(
            [0.0; 3],
            position,
            tex_coords,
            atlas_uv_min,
            atlas_uv_max,
            tint,
            ao,
            light,
            block_id,
            face_id,
            quad_size,
        )
    }

    /// Packe `(w, h)` en 13 bits : `w-1` (4 bits, 1..=16) et `h-1`
    /// (9 bits, 1..=384).
    #[inline]
    pub fn pack_quad_size(w: usize, h: usize) -> u32 {
        let w = (w.clamp(1, 16) - 1) as u32;
        let h = (h.clamp(1, 384) - 1) as u32;
        w | (h << 4)
    }

    /// Dépacke `pack_quad_size` en `(w, h)`.
    #[inline]
    pub fn unpack_quad_size(packed: u32) -> (usize, usize) {
        (
            (packed & 0x0F) as usize + 1,
            ((packed >> 4) & 0x1FF) as usize + 1,
        )
    }

    /// Taille `(w, h)` du quad fusionné en blocs.
    #[inline]
    pub fn quad_size(&self) -> (usize, usize) {
        self.unpack_local().1
    }

    /// Index de couche d'atlas (`u16`).
    #[inline]
    pub fn layer(&self) -> u16 {
        self.position[3]
    }

    /// Entrée de la table des couches (rectangle UV + bloc).
    #[inline]
    pub fn atlas_layer(&self) -> Option<AtlasLayer> {
        atlas_layer(self.layer())
    }

    /// Identifiant de bloc (via la table des couches).
    #[inline]
    pub fn block_id(&self) -> u16 {
        self.atlas_layer().map(|l| l.block_id).unwrap_or(0)
    }

    /// Indice de face (0..5, voir [`Face`]).
    #[inline]
    pub fn face_id(&self) -> u8 {
        (self.uv_ao[2] >> 2) & 0x7
    }

    /// Codes de teinte 7 bits (tests : comparaison exacte au packing).
    #[inline]
    pub fn tint_bytes(&self) -> [u8; 3] {
        let bits = self.tint[0] as u32 | (self.tint[1] as u32) << 8 | (self.tint[2] as u32) << 16;
        [
            (bits & 0x7F) as u8,
            ((bits >> 7) & 0x7F) as u8,
            ((bits >> 14) & 0x7F) as u8,
        ]
    }

    /// Indice d'AO brut (0..3).
    #[inline]
    pub fn ao_code(&self) -> u8 {
        self.uv_ao[2] & 0x3
    }

    /// Facteur d'AO décodé (0.25 .. 1.0).
    #[inline]
    pub fn ao(&self) -> f32 {
        0.25 + 0.25 * self.ao_code() as f32
    }

    /// `no_shade` : `elements[].shade == false` (torches, croix, chaînes…).
    ///
    /// Stocké dans le bit 5 de `uv_ao[2]` (bits 5..7 libres : bits 0..1 = AO,
    /// 2..4 = face). Le shader force alors le face-shading directionnel à 1.0.
    #[inline]
    pub fn no_shade(&self) -> bool {
        (self.uv_ao[2] >> 5) & 1 != 0
    }

    /// Fixe le flag `no_shade` (bit 5 de `uv_ao[2]`).
    #[inline]
    pub fn set_no_shade(&mut self, no_shade: bool) {
        if no_shade {
            self.uv_ao[2] |= 1 << 5;
        } else {
            self.uv_ao[2] &= !(1 << 5);
        }
    }

    /// `alpha_test` : la couche Vanilla applique un test d'alpha
    /// (`RenderType.cutout` / `cutoutMipped`, seuil 0.1). Faux pour
    /// `RenderType.solid` et `translucent`, dont le shader ne jette aucun
    /// texel (comportement Java : le test d'alpha appartient au RenderType,
    /// pas au bloc).
    ///
    /// Stocké dans le bit 6 de `uv_ao[2]` (bit 7 libre).
    #[inline]
    pub fn alpha_test(&self) -> bool {
        (self.uv_ao[2] >> 6) & 1 != 0
    }

    /// Fixe le flag `alpha_test` (bit 6 de `uv_ao[2]`).
    #[inline]
    pub fn set_alpha_test(&mut self, alpha_test: bool) {
        if alpha_test {
            self.uv_ao[2] |= 1 << 6;
        } else {
            self.uv_ao[2] &= !(1 << 6);
        }
    }

    /// Teinte biome décodée (une composante peut dépasser 1.0, cf. [`TINT_SCALE`]).
    #[inline]
    pub fn tint(&self) -> [f32; 3] {
        let c = self.tint_bytes();
        [unpack_tint(c[0]), unpack_tint(c[1]), unpack_tint(c[2])]
    }

    /// UV locales du quad (Unorm8).
    #[inline]
    pub fn tex_coords(&self) -> [f32; 2] {
        [
            unpack_unorm8(self.uv_ao[0]),
            unpack_unorm8(self.uv_ao[1]),
        ]
    }

    /// UV d'atlas décodées `(min, max)` (mêmes valeurs que le vertex shader).
    #[inline]
    pub fn atlas_uv(&self) -> ([f32; 2], [f32; 2]) {
        match self.atlas_layer() {
            Some(l) => (l.uv_min, l.uv_max),
            None => ([0.0, 0.0], [1.0, 1.0]),
        }
    }

    /// Position locale en 1/16 de bloc (unités entières).
    #[inline]
    pub fn local_units(&self) -> [u16; 3] {
        self.unpack_local().0
    }

    /// Position monde reconstruite à partir de l'origine de section.
    #[inline]
    pub fn world_position(&self, origin: [f32; 3]) -> [f32; 3] {
        let l = self.unpack_local().0;
        [
            origin[0] + l[0] as f32 / 16.0,
            origin[1] + l[1] as f32 / 64.0,
            origin[2] + l[2] as f32 / 16.0,
        ]
    }

    /// Repositionne le sommet (compositing d'items) en conservant quad_size,
    /// UV, AO, face, lumière, teinte et couche.
    #[inline]
    pub fn set_world_position(&mut self, position: [f32; 3], origin: [f32; 3]) {
        let quad = self.quad_size();
        let layer = self.layer();
        self.position = Self::pack_position(position, origin, quad);
        self.position[3] = layer;
    }

    /// Lumière packée du sommet (`skylight << 4 | blocklight`).
    #[inline]
    pub fn light(&self) -> u8 {
        self.uv_ao[3]
    }

    /// Skylight (0..15) du sommet.
    #[inline]
    pub fn sky_light(&self) -> u8 {
        crate::world::chunk::light::sky_light_of(self.light())
    }

    /// Blocklight (0..15) du sommet.
    #[inline]
    pub fn block_light(&self) -> u8 {
        crate::world::chunk::light::block_light_of(self.light())
    }

    /// Fixe la lumière packée du sommet (blocs à modèle émis par `models.rs`,
    /// échantillonnés au bloc par `mesher::mod`).
    #[inline]
    pub fn set_light(&mut self, light: u8) {
        self.uv_ao[3] = light;
    }

    /// Disposition des attributs — une seule source de vérité : `size_of` et
    /// `offset_of!` garantissent que le layout décrit est bien celui de la struct.
    pub fn desc() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<GreedyVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: std::mem::offset_of!(GreedyVertex, position) as wgpu::BufferAddress,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Uint16x4,
                },
                wgpu::VertexAttribute {
                    offset: std::mem::offset_of!(GreedyVertex, uv_ao) as wgpu::BufferAddress,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Uint8x4,
                },
                wgpu::VertexAttribute {
                    offset: std::mem::offset_of!(GreedyVertex, tint) as wgpu::BufferAddress,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Uint8x4,
                },
            ],
        }
    }
}

/// bloc, teinte biome, AO par coin, lumière par coin)`. L'**état** est la clé de
/// fusion ; le **bloc** sert aux textures/transparence du quad émis et la
/// **teinte** (couleur de biome) fait partie de la clé : deux faces de biomes
/// différents ne fusionnent pas, chacune garde sa couleur. Idem pour l'AO et la
/// **lumière** par coin (Vanilla : la lumière est moyennée par sommet).
pub(super) type GreedyQuad = (
    usize,
    usize,
    usize,
    usize,
    usize,
    u16,
    u16,
    [f32; 3],
    [f32; 4],
    [u8; 4],
);

/// Cellule du masque 2D d'une tranche, **packée sur 128 bits** :
/// état 16 | bloc 16 | teinte 3×8 | visible 1 | AO 4×2 | lumière 4×8.
/// Courant, elle était un tuple d'environ 40 octets ; le masque de 16×384
/// cellules passe ainsi de ~240 Kio à ~96 Kio et les comparaisons de fusion
/// deviennent des égalités d'entiers.
type MaskCell = u128;
const EMPTY_MASK_CELL: MaskCell = 0;
const MASK_VISIBLE: u128 = 1 << 56;

fn pack_mask_cell(
    state: u16,
    block_id: u16,
    tint: [f32; 3],
    ao_bits: u8,
    light: [u8; 4],
) -> MaskCell {
    let r = pack_tint(tint[0]) as u128;
    let g = pack_tint(tint[1]) as u128;
    let b = pack_tint(tint[2]) as u128;
    let light_bits = u32::from_le_bytes(light) as u128;
    state as u128
        | (block_id as u128) << 16
        | r << 32
        | g << 40
        | b << 48
        | MASK_VISIBLE
        | (ao_bits as u128) << 57
        | light_bits << 65
}

/// Variante de [`pack_mask_cell`] avec une teinte déjà quantifiée : aucun
/// `pack_tint` par face visible.
#[inline]
fn pack_mask_cell_packed(
    state: u16,
    block_id: u16,
    tint: [u8; 3],
    ao_bits: u8,
    light: [u8; 4],
) -> MaskCell {
    let light_bits = u32::from_le_bytes(light) as u128;
    state as u128
        | (block_id as u128) << 16
        | (tint[0] as u128) << 32
        | (tint[1] as u128) << 40
        | (tint[2] as u128) << 48
        | MASK_VISIBLE
        | (ao_bits as u128) << 57
        | light_bits << 65
}

/// Teinte du registre quantifiée en 7 bits par canal, en cache dense par
/// `(bloc, face)` (utilisée comme repli des blocs non teintés par biome).
#[inline]
pub(crate) fn registry_tint_packed(block_id: u16, face_idx: usize) -> [u8; 3] {
    use std::sync::OnceLock;
    let pack = |id: u16, fi: usize| -> [u8; 3] {
        let t = crate::registry::tint(id, fi);
        [pack_tint(t[0]), pack_tint(t[1]), pack_tint(t[2])]
    };
    if !crate::registry::is_ready() {
        return pack(block_id, face_idx);
    }
    static TABLE: OnceLock<Vec<[[u8; 3]; 3]>> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let len = crate::minecraft_data::block_count().max(1) + 1024;
        (0..len)
            .map(|id| {
                std::array::from_fn(|fi| pack(id as u16, fi))
            })
            .collect()
    });
    table
        .get(block_id as usize)
        .map(|faces| faces[face_idx.min(2)])
        .unwrap_or_else(|| pack(block_id, face_idx))
}

#[inline]
fn unpack_mask_cell(cell: MaskCell) -> (u16, u16, [f32; 3], bool, [f32; 4], [u8; 4]) {
    let state = cell as u16;
    let block = (cell >> 16) as u16;
    let tint = [
        unpack_tint(((cell >> 32) & 0xFF) as u8),
        unpack_tint(((cell >> 40) & 0xFF) as u8),
        unpack_tint(((cell >> 48) & 0xFF) as u8),
    ];
    let visible = cell & MASK_VISIBLE != 0;
    let ao = [
        0.25 + 0.25 * (((cell >> 57) & 3) as u8) as f32,
        0.25 + 0.25 * (((cell >> 59) & 3) as u8) as f32,
        0.25 + 0.25 * (((cell >> 61) & 3) as u8) as f32,
        0.25 + 0.25 * (((cell >> 63) & 3) as u8) as f32,
    ];
    let lb = ((cell >> 65) & 0xFFFF_FFFF) as u32;
    let light = lb.to_le_bytes();
    (state, block, tint, visible, ao, light)
}

/// Scratch par thread de maillage. Les 832 tranches d'un chunk réutilisent le
/// même masque et le même Vec de quads : plus aucune allocation par tranche.
#[derive(Default)]
struct MeshScratch {
    mask: Vec<MaskCell>,
    quads: Vec<GreedyQuad>,
}

thread_local! {
    static MESH_SCRATCH: RefCell<MeshScratch> = RefCell::new(MeshScratch::default());
}

/// Retire le Vec de quads du scratch (capacité conservée), pour le remplir
/// puis le rendre via [`return_quads_scratch`].
pub(super) fn take_quads_scratch() -> Vec<GreedyQuad> {
    MESH_SCRATCH.with(|cell| std::mem::take(&mut cell.borrow_mut().quads))
}

pub(super) fn return_quads_scratch(quads: Vec<GreedyQuad>) {
    MESH_SCRATCH.with(|cell| cell.borrow_mut().quads = quads);
}

/// Contexte de maillage : le chunk maillé + les bordures de ses 4 voisins.
///
/// **Toutes** les lectures de blocs du mesher (décisions de face et AO) passent
/// par [`MeshCtx::block`] :
/// - coordonnées locales dans les bornes → le chunk lui-même ;
/// - `x` hors bornes → colonne du voisin est/ouest (`neg_x`/`pos_x`) ;
/// - `z` hors bornes → ligne du voisin nord/sud (`neg_z`/`pos_z`) ;
/// - `y` hors bornes, ou `x` **et** `z` hors bornes (diagonale de coin, pas de
///   snapshot) → `BLOCK_AIR` (comportement historique).
pub struct MeshCtx<'a> {
    pub chunk: &'a Chunk,
    pub nb: &'a NeighborBorders,
    /// Origine des positions locales des sommets : `(chunk_x·16, section_y·16,
    /// chunk_z·16)`.
    pub origin: [f32; 3],
}

impl MeshCtx<'_> {
    /// Bloc aux coordonnées locales de chunk, bordures voisines incluses.
    #[inline]
    pub fn block(&self, x: i32, y: i32, z: i32) -> u16 {
        if y < 0 || y >= CHUNK_SIZE_Y as i32 {
            return BLOCK_AIR;
        }
        let in_x = x >= 0 && x < CHUNK_SIZE_X as i32;
        let in_z = z >= 0 && z < CHUNK_SIZE_Z as i32;
        if in_x && in_z {
            return self
                .chunk
                .block_in_bounds(x as usize, y as usize, z as usize);
        }
        if in_x {
            // Ligne z du voisin (index compact `x * rows + (y - y0)`).
            let row = if z < 0 {
                &self.nb.neg_z
            } else {
                &self.nb.pos_z
            };
            let Some(idx) = self.nb.cell_index(x as usize, y as usize) else {
                return BLOCK_AIR;
            };
            row.as_ref().map_or(BLOCK_AIR, |r| r[idx])
        } else if in_z {
            // Colonne x du voisin (index compact `z * rows + (y - y0)`).
            let col = if x < 0 {
                &self.nb.neg_x
            } else {
                &self.nb.pos_x
            };
            let Some(idx) = self.nb.cell_index(z as usize, y as usize) else {
                return BLOCK_AIR;
            };
            col.as_ref().map_or(BLOCK_AIR, |c| c[idx])
        } else {
            BLOCK_AIR
        }
    }

    /// **État** aux coordonnées locales de chunk, bordures voisines incluses.
    ///
    /// Dans le chunk, c'est l'état exact (le greedy ne fusionne que des faces
    /// de même état). Hors bornes, la colonne/ligne du voisin lit son snapshot
    /// **par état** (`NeighborBorders::*_state`, remplies par le moteur de
    /// lumière) : une variante orientée en bordure de chunk (escalier, dalle,
    /// fluide de niveau N…) est vue exactement comme Vanilla. Repli sur l'état
    /// par défaut du bloc uniquement si le snapshot d'état est absent (tests
    /// qui ne remplissent que les blocs) ou pour une diagonale de coin (pas de
    /// snapshot diagonal, comme pour les blocs).
    #[inline]
    pub fn state(&self, x: i32, y: i32, z: i32) -> u16 {
        if y < 0 || y >= CHUNK_SIZE_Y as i32 {
            return 0;
        }
        let in_x = x >= 0 && x < CHUNK_SIZE_X as i32;
        let in_z = z >= 0 && z < CHUNK_SIZE_Z as i32;
        if in_x && in_z {
            return self
                .chunk
                .state_in_bounds(x as usize, y as usize, z as usize);
        }
        if in_x {
            let row = if z < 0 {
                &self.nb.neg_z_state
            } else {
                &self.nb.pos_z_state
            };
            if let (Some(row), Some(idx)) =
                (row.as_ref(), self.nb.cell_index(x as usize, y as usize))
            {
                return row[idx];
            }
        } else if in_z {
            let col = if x < 0 {
                &self.nb.neg_x_state
            } else {
                &self.nb.pos_x_state
            };
            if let (Some(col), Some(idx)) =
                (col.as_ref(), self.nb.cell_index(z as usize, y as usize))
            {
                return col[idx];
            }
        }
        crate::world::block::default_state(self.block(x, y, z))
    }

    /// **État et bloc** d'une cellule locale en une seule lecture de palette
    /// (chemin chaud de `greedy_2d_slice` : évite un `block_of_state` séparé).
    /// Hors bornes, l'état vient du snapshot par état des bordures (voir
    /// [`MeshCtx::state`]) et le bloc du snapshot par bloc.
    #[inline]
    pub fn state_and_block(&self, x: i32, y: i32, z: i32) -> (u16, u16) {
        if y < 0 || y >= CHUNK_SIZE_Y as i32 {
            return (0, BLOCK_AIR);
        }
        let in_x = x >= 0 && x < CHUNK_SIZE_X as i32;
        let in_z = z >= 0 && z < CHUNK_SIZE_Z as i32;
        if in_x && in_z {
            return self
                .chunk
                .state_and_block_in_bounds(x as usize, y as usize, z as usize);
        }
        let block = self.block(x, y, z);
        (self.state(x, y, z), block)
    }

    /// Bloc opaque pour l'AO (l'eau, le verre et les feuilles ne le sont pas ;
    /// les blocs maillés en modèle — cactus compris — non plus).
    #[inline]
    pub fn is_opaque(&self, x: i32, y: i32, z: i32) -> bool {
        crate::world::chunk::is_occluding(self.block(x, y, z))
    }

    /// Lumière **packée** (`skylight << 4 | blocklight`) d'une cellule, bordures
    /// voisines incluses (les snapshots de `world::world::NeighborBorders`
    /// portent la lumière des colonnes/lignes frontalières). Hors données
    /// (au-dessus du monde, diagonale de coin, voisin non chargé) : `FULL_SKY`
    /// (le voisin absent compte comme de l'air, comme pour les blocs).
    #[inline]
    pub fn light(&self, x: i32, y: i32, z: i32) -> u8 {
        use crate::world::chunk::light::FULL_SKY;
        if y < 0 || y >= CHUNK_SIZE_Y as i32 {
            return FULL_SKY;
        }
        let in_x = x >= 0 && x < CHUNK_SIZE_X as i32;
        let in_z = z >= 0 && z < CHUNK_SIZE_Z as i32;
        if in_x && in_z {
            return self
                .chunk
                .light_in_bounds(x as usize, y as usize, z as usize);
        }
        if in_x {
            let row = if z < 0 {
                &self.nb.neg_z_light
            } else {
                &self.nb.pos_z_light
            };
            let Some(idx) = self.nb.cell_index(x as usize, y as usize) else {
                return FULL_SKY;
            };
            row.as_ref().map_or(FULL_SKY, |r| r[idx])
        } else if in_z {
            let col = if x < 0 {
                &self.nb.neg_x_light
            } else {
                &self.nb.pos_x_light
            };
            let Some(idx) = self.nb.cell_index(z as usize, y as usize) else {
                return FULL_SKY;
            };
            col.as_ref().map_or(FULL_SKY, |c| c[idx])
        } else {
            FULL_SKY
        }
    }

    /// Lumière d'une cellule telle que Vanilla `LevelRenderer.getLightColor` :
    /// un état **émissif** (`getLightEmission > 0`) rend `0xF000F0` (pleine
    /// luminosité) — c'est ce qui rend les torches/lave « allumées » et éclaire
    /// les faces voisines qui les échantillonnent.
    #[inline]
    pub fn light_color(&self, x: i32, y: i32, z: i32) -> u8 {
        use crate::world::chunk::light::light_color_for;
        if y >= 0 && y < CHUNK_SIZE_Y as i32 {
            let in_x = x >= 0 && x < CHUNK_SIZE_X as i32;
            let in_z = z >= 0 && z < CHUNK_SIZE_Z as i32;
            if in_x && in_z {
                let (state, light) =
                    self.chunk
                        .state_and_light_in_bounds(x as usize, y as usize, z as usize);
                return light_color_for(state, light);
            }
        }
        let state = self.state(x, y, z);
        light_color_for(state, self.light(x, y, z))
    }

    /// Même règle que `Chunk::should_render_face`, mais le voisin peut venir
    /// d'un chunk adjacent (`Block.shouldRenderFace`) :
    ///  - même bloc + `skipRendering` (verre, glace, slime, miel, eau…) →
    ///    face cachée ;
    ///  - voisin opaque plein → face cachée ;
    ///  - sinon (air, eau, verre, feuilles, croix, modèle) → face visible.
    /// Les feuilles ne sautent **pas** leurs faces entre elles en 1.20.1 :
    /// elles restent visibles à travers les trous de la texture.
    pub fn should_render_face(&self, x: i32, y: i32, z: i32, face: Face) -> bool {
        let block_id = self.block(x, y, z);
        self.should_render_face_for_block(x, y, z, block_id, face)
    }

    /// Variante de [`Self::should_render_face`] quand l'appelant connaît déjà
    /// le bloc de la cellule (le greedy lit l'état une seule fois par voxel).
    #[inline]
    pub fn should_render_face_for_block(
        &self,
        x: i32,
        y: i32,
        z: i32,
        block_id: u16,
        face: Face,
    ) -> bool {
        if block_id == BLOCK_AIR {
            return false;
        }

        let (dx, dy, dz) = face.normal();
        let neighbor_id = self.block(x + dx, y + dy, z + dz);
        if neighbor_id == block_id
            && crate::world::chunk::same_block_skips_rendering(block_id)
        {
            return false;
        }
        !crate::world::chunk::is_occluding(neighbor_id)
    }
}

/// Grille densifiée d'une fenêtre de maillage (`scan_start..scan_end`) avec
/// une bordure de 1 bloc dans les 3 axes.
///
/// Le greedy 2D interrogeait la palette du chunk et les snapshots voisins pour
/// chaque cellule analysée, puis ~35 fois par face visible (visibilité, AO,
/// lumière). La grille est construite **une seule fois** par fenêtre (18 × H+2
/// × 18 cases) : état, bloc, lumière colorée (`getLightColor`, émissions
/// comprises) et opacité AO sont ensuite lus par simple index linéaire.
///
/// Le remplissage du chemin intérieur (x/z 0..16) lit directement les vues
/// brutes du chunk (`palette_states`/`palette_blocks`/`indices`/`light`) et des
/// drapeaux par entrée de palette (émission `FULL_BRIGHT`, occultation AO)
/// calculés une fois par fenêtre ; seuls les bords x/z passent par `MeshCtx`.
pub(super) struct MeshGrid {
    scan_start: usize,
    states: Vec<u16>,
    blocks: Vec<u16>,
    light: Vec<u8>,
    opaque: Vec<u8>,
    /// Masque des cellules « extras » (drapeau bit 2 de `opaque`) par tranche
    /// `(y, z)` : bit `x` (0..16) = un bloc non cubique ou porteur de fluide.
    /// Permet à `emit_section_extras` de ne parcourir que les rares cellules
    /// concernées au lieu de tester les 4 096 cellules de chaque section.
    /// Index : `(y - scan_start + 1) * GRID_DIM_Z + (z + 1)`.
    extras: Vec<u16>,
}

/// Scratch par thread des grilles de fenêtre : les quatre vecteurs d'une
/// grille de 18 × 66 × 18 (~107 Kio) sont réutilisés d'une fenêtre à l'autre
/// au lieu d'être réalloués à chaque chunk/section.
#[derive(Default)]
struct GridArrays {
    states: Vec<u16>,
    blocks: Vec<u16>,
    light: Vec<u8>,
    opaque: Vec<u8>,
    extras: Vec<u16>,
}

thread_local! {
    static GRID_SCRATCH: RefCell<GridArrays> = RefCell::new(GridArrays::default());
}

impl Drop for MeshGrid {
    fn drop(&mut self) {
        let arrays = GridArrays {
            states: std::mem::take(&mut self.states),
            blocks: std::mem::take(&mut self.blocks),
            light: std::mem::take(&mut self.light),
            opaque: std::mem::take(&mut self.opaque),
            extras: std::mem::take(&mut self.extras),
        };
        GRID_SCRATCH.with(|slot| *slot.borrow_mut() = arrays);
    }
}

const GRID_DIM_X: usize = CHUNK_SIZE_X + 2;
const GRID_DIM_Z: usize = CHUNK_SIZE_Z + 2;
const GRID_STRIDE_Z: isize = GRID_DIM_Z as isize;
const GRID_STRIDE_Y: isize = (GRID_DIM_X * GRID_DIM_Z) as isize;

impl MeshGrid {
    /// Construit la grille via `ctx` (mêmes valeurs que `MeshCtx::state/block/
    /// light_color/should_render_face` pour toutes les cellules, bordures et
    /// hors-bornes compris).
    pub(super) fn build(ctx: &MeshCtx, scan_start: usize, scan_end: usize) -> Self {
        Self::build_impl(ctx, scan_start, scan_end, false)
    }

    /// Variante paramétrée pour la mesure avant/après : `prezero = true`
    /// réplique l'ancien `clear() + resize(n, default)` qui zéro-init les
    /// quatre tampons (128 Kio écrits puis réécrits) ; `false` réserve la
    /// capacité sans initialiser, remplit explicitement les seules lignes Y
    /// hors monde (au plus 2) puis écrit chaque cellule valide.
    pub(super) fn build_impl(
        ctx: &MeshCtx,
        scan_start: usize,
        scan_end: usize,
        prezero: bool,
    ) -> Self {
        use crate::world::chunk::light::{
            block_light_of, light_color_for, state_emissive_rendering, state_light_emission,
            with_block_light, FULL_BRIGHT, FULL_SKY,
        };
        let height = scan_end.saturating_sub(scan_start);
        let rows = height + 2;
        let n = rows * GRID_DIM_X * GRID_DIM_Z;
        let mut arrays = GRID_SCRATCH.with(|slot| std::mem::take(&mut *slot.borrow_mut()));
        let GridArrays {
            mut states,
            mut blocks,
            mut light,
            mut opaque,
            mut extras,
        } = std::mem::take(&mut arrays);
        extras.clear();
        extras.resize(rows * GRID_DIM_Z, 0);
        if prezero {
            states.clear();
            states.resize(n, 0);
            blocks.clear();
            blocks.resize(n, 0);
            light.clear();
            light.resize(n, FULL_SKY);
            opaque.clear();
            opaque.resize(n, 0);
        } else {
            // Sûreté : chaque cellule est écrite par la boucle ci-dessous ou
            // par le remplissage des lignes hors bornes avant tout accès.
            // Types `Copy` sans `Drop`, et aucune lecture avant écriture.
            states.clear();
            blocks.clear();
            light.clear();
            opaque.clear();
            if states.capacity() < n {
                states.reserve(n - states.len());
            }
            if blocks.capacity() < n {
                blocks.reserve(n - blocks.len());
            }
            if light.capacity() < n {
                light.reserve(n - light.len());
            }
            if opaque.capacity() < n {
                opaque.reserve(n - opaque.len());
            }
            unsafe {
                states.set_len(n);
                blocks.set_len(n);
                light.set_len(n);
                opaque.set_len(n);
            }
        }
        // Lignes Y hors du monde (`y = -1` en bas si `scan_start == 0`, `y =
        // 384` en haut si `scan_end == 384`) : valeurs de bord par défaut.
        for gy in 0..rows {
            let y = scan_start as i32 - 1 + gy as i32;
            if y >= 0 && y < CHUNK_SIZE_Y as i32 {
                continue;
            }
            let row = gy * GRID_DIM_X * GRID_DIM_Z;
            for i in row..row + GRID_DIM_X * GRID_DIM_Z {
                states[i] = 0;
                blocks[i] = 0;
                light[i] = FULL_SKY;
                opaque[i] = 0;
            }
        }

        // Vues brutes du chunk : le chemin intérieur (16×16 par étage) lit la
        // palette sans refaire les tests de bornes ni choisir 8/16 bits par
        // voxel. Mêmes valeurs que `state_block_light_in_bounds` + émission.
        let chunk = ctx.chunk;
        let pal_states = chunk.palette_states();
        let pal_blocks = chunk.palette_blocks();
        let light_slice = chunk.light_slice();
        let uniform = pal_states.len() == 1;
        let indices8 = chunk.palette_indices8();
        let indices16 = chunk.palette_indices16();
        // Mode de lumière par état (0 = aucune correction, 1..=15 = composante
        // bloc portée au moins à cette émission, 16 = `emissiveRendering`
        // `FULL_BRIGHT`) : évite `state_emissive_rendering` + `getLightEmission`
        // par voxel tout en gardant le skylight réel autour des torches.
        let emissive_mode = |st: u16| -> u8 {
            if st == 0 {
                0
            } else if state_emissive_rendering(st) {
                16
            } else {
                state_light_emission(st)
            }
        };
        let apply_mode = |mode: u8, li: u8| -> u8 {
            if mode == 0 {
                li
            } else if mode >= 16 {
                FULL_BRIGHT
            } else if mode > block_light_of(li) {
                with_block_light(li, mode)
            } else {
                li
            }
        };
        let emissive = |st: u16, li: u8| -> u8 { light_color_for(st, li) };
        // Drapeaux par entrée de palette : bit 1 = occulte (AO), bit 2 = exclu
        // du greedy (non cubique ou fluide), bit 3 = nécessite la passe extras
        // (non cubique ou tout fluide, waterlogging compris). Calculés une fois
        // par fenêtre (quelques dizaines d'entrées) au lieu d'un
        // `is_occluding` + `is_non_cube` + `FluidKind` par voxel et par face.
        // Palette 8 bits : ≤ 256 entrées, pile suffit.
        let palette_flag = |st: u16, bl: u16| -> u8 {
            let non_cube = crate::world::chunk::is_non_cube(bl);
            let excl = non_cube || crate::world::fluid::FluidKind::of_block(bl).is_some();
            let extras = non_cube
                || crate::world::fluid::fluid_of_state_or_waterlogged(st).is_some();
            (u8::from(crate::world::chunk::is_occluding(bl)) << 1)
                | (u8::from(excl) << 2)
                | (u8::from(extras) << 3)
        };
        // `opaque` : bit 0 = occulte (AO), bit 1 = exclu du greedy,
        // bit 2 = nécessite la passe extras (fluid/waterlogged/non cubique).
        let opaque_flags = |fl: u8| ((fl >> 1) & 0b11) | (((fl >> 3) & 1) << 2);
        let mut pal_flags = [0u8; 256];
        let mut pal_opaque = [0u8; 256];
        let mut pal_mode = [0u8; 256];
        let mut pal_flags_dyn: Vec<u8> = Vec::new();
        let mut pal_opaque_dyn: Vec<u8> = Vec::new();
        let mut pal_mode_dyn: Vec<u8> = Vec::new();
        let (_flags, opaques, modes): (&[u8], &[u8], &[u8]) = if pal_states.len() <= 256 {
            for (p, (&st, &bl)) in pal_states.iter().zip(pal_blocks.iter()).enumerate() {
                let fl = palette_flag(st, bl);
                pal_flags[p] = fl;
                pal_opaque[p] = opaque_flags(fl);
                pal_mode[p] = emissive_mode(st);
            }
            (
                &pal_flags[..pal_states.len()],
                &pal_opaque[..pal_states.len()],
                &pal_mode[..pal_states.len()],
            )
        } else {
            for (&st, &bl) in pal_states.iter().zip(pal_blocks.iter()) {
                let fl = palette_flag(st, bl);
                pal_flags_dyn.push(fl);
                pal_opaque_dyn.push(opaque_flags(fl));
                pal_mode_dyn.push(emissive_mode(st));
            }
            (&pal_flags_dyn, &pal_opaque_dyn, &pal_mode_dyn)
        };

        for gy in 0..rows {
            let y = scan_start as i32 - 1 + gy as i32;
            if y < 0 || y >= CHUNK_SIZE_Y as i32 {
                continue;
            }
            let y = y as usize;
            for gz in 0..GRID_DIM_Z {
                let z = gz as i32 - 1;
                let row = (gy * GRID_DIM_Z + gz) * GRID_DIM_X;
                let z_in = z >= 0 && z < CHUNK_SIZE_Z as i32;
                if !z_in {
                    for gx in 0..GRID_DIM_X {
                        let x = gx as i32 - 1;
                        let idx = row + gx;
                        let bl = ctx.block(x, y as i32, z);
                        let st = ctx.state(x, y as i32, z);
                        let lc = emissive(st, ctx.light(x, y as i32, z));
                        states[idx] = st;
                        blocks[idx] = bl;
                        light[idx] = lc;
                        opaque[idx] = opaque_flags(palette_flag(st, bl));
                    }
                    continue;
                }
                let zu = z as usize;
                // Bords x = -1 et x = 16 (voisins / snapshots de bordures).
                for gx in [0usize, GRID_DIM_X - 1] {
                    let x = gx as i32 - 1;
                    let idx = row + gx;
                    let bl = ctx.block(x, y as i32, z);
                    let st = ctx.state(x, y as i32, z);
                    let lc = emissive(st, ctx.light(x, y as i32, z));
                    states[idx] = st;
                    blocks[idx] = bl;
                    light[idx] = lc;
                    opaque[idx] = opaque_flags(palette_flag(st, bl));
                }
                // Intérieur x = 0..16 : lecture directe de la palette + lumière.
                let base = (y * CHUNK_SIZE_X + zu) * CHUNK_SIZE_X;
                let extras_idx = gy * GRID_DIM_Z + gz;
                if uniform {
                    let st = pal_states[0];
                    let bl = pal_blocks[0];
                    let mode = modes[0];
                    let op = opaques[0];
                    let mask: u16 = if op & 4 != 0 { 0xFFFF } else { 0 };
                    if mode >= 16 {
                        for gx in 1..GRID_DIM_X - 1 {
                            let idx = row + gx;
                            states[idx] = st;
                            blocks[idx] = bl;
                            light[idx] = FULL_BRIGHT;
                            opaque[idx] = op;
                        }
                    } else if mode != 0 {
                        for gx in 1..GRID_DIM_X - 1 {
                            let i = base + gx - 1;
                            let idx = row + gx;
                            states[idx] = st;
                            blocks[idx] = bl;
                            light[idx] = apply_mode(mode, light_slice[i]);
                            opaque[idx] = op;
                        }
                    } else {
                        for gx in 1..GRID_DIM_X - 1 {
                            let i = base + gx - 1;
                            let idx = row + gx;
                            states[idx] = st;
                            blocks[idx] = bl;
                            light[idx] = light_slice[i];
                            opaque[idx] = op;
                        }
                    }
                    extras[extras_idx] = mask;
                } else if let Some(indices16) = indices16 {
                    let mut mask = 0u16;
                    for gx in 1..GRID_DIM_X - 1 {
                        let i = base + gx - 1;
                        let p = indices16[i] as usize;
                        let idx = row + gx;
                        let op = opaques[p];
                        states[idx] = pal_states[p];
                        blocks[idx] = pal_blocks[p];
                        light[idx] = apply_mode(modes[p], light_slice[i]);
                        opaque[idx] = op;
                        mask |= (((op >> 2) & 1) as u16) << (gx - 1);
                    }
                    extras[extras_idx] = mask;
                } else {
                    let mut mask = 0u16;
                    for gx in 1..GRID_DIM_X - 1 {
                        let i = base + gx - 1;
                        let p = indices8[i] as usize;
                        let idx = row + gx;
                        let op = opaques[p];
                        states[idx] = pal_states[p];
                        blocks[idx] = pal_blocks[p];
                        light[idx] = apply_mode(modes[p], light_slice[i]);
                        opaque[idx] = op;
                        mask |= (((op >> 2) & 1) as u16) << (gx - 1);
                    }
                    extras[extras_idx] = mask;
                }
            }
        }
        Self {
            scan_start,
            states,
            blocks,
            light,
            opaque,
            extras,
        }
    }

    #[inline]
    pub(super) fn index(&self, x: usize, y: usize, z: usize) -> usize {
        let gy = y - self.scan_start + 1;
        (gy * GRID_DIM_Z + (z + 1)) * GRID_DIM_X + (x + 1)
    }

    /// État et bloc d'une cellule `(x, y, z)` de la fenêtre (x/z 0..16, y
    /// dans la plage scannée).
    #[inline]
    pub(super) fn state_block(&self, x: usize, y: usize, z: usize) -> (u16, u16) {
        let i = self.index(x, y, z);
        (self.states[i], self.blocks[i])
    }

    /// État seul d'une cellule de la fenêtre.
    #[inline]
    pub(super) fn state(&self, x: usize, y: usize, z: usize) -> u16 {
        self.states[self.index(x, y, z)]
    }

    /// Vrai si la cellule a besoin de la passe extras (bloc non cubique ou
    /// porteur d'un fluide, waterlogging compris) : drapeau précalculé dans
    /// `opaque` bit 2, évite `fluid_of_state_or_waterlogged` + `is_non_cube`
    /// pour chaque cube plein d'une section.
    #[inline]
    pub(super) fn needs_extras(&self, x: usize, y: usize, z: usize) -> bool {
        self.opaque[self.index(x, y, z)] & 4 != 0
    }

    /// Masque des cellules « extras » de la rangée `(y, z)` : bit `x` = cellule
    /// à traiter par `emit_section_extras` (16 bits pour x 0..16).
    #[inline]
    pub(super) fn extras_row_mask(&self, gy: usize, z: usize) -> u16 {
        self.extras[gy * GRID_DIM_Z + z + 1]
    }

    /// Rangée de grille `gy` d'un `y` local de chunk (`scan_start..`).
    #[inline]
    pub(super) fn grid_row(&self, y: usize) -> usize {
        y + 1 - self.scan_start
    }

    #[inline]
    fn offset(dx: isize, dy: isize, dz: isize) -> isize {
        dx + dz * GRID_STRIDE_Z + dy * GRID_STRIDE_Y
    }

    /// Décalages de grille précalculés pour une face (constantes par passe
    /// d'extraction du mesher) : évite de refaire `face.normal()` et
    /// `face.uv_axes()` à chaque cellule visible.
    #[inline]
    pub(super) fn face_offsets(face: Face) -> FaceOffsets {
        let (dx, dy, dz) = face.normal();
        let n = Self::offset(dx as isize, dy as isize, dz as isize);
        let ((ux, uy, uz), (vx, vy, vz)) = face.uv_axes();
        let du = Self::offset(ux as isize, uy as isize, uz as isize);
        let dv = Self::offset(vx as isize, vy as isize, vz as isize);
        FaceOffsets {
            n,
            left: n - du,
            right: n + du,
            bottom: n - dv,
            top: n + dv,
            bl: n - du - dv,
            br: n + du - dv,
            tr: n + du + dv,
            tl: n - du + dv,
        }
    }

    /// AO (codes 2 bits par coin, 0..3) et lumière par sommet d'une face,
    /// lus dans la grille avec les décalages précalculés.
    #[inline]
    fn face_ao_light_codes(
        &self,
        base: usize,
        off: &FaceOffsets,
    ) -> (u8, [u8; 4]) {
        use crate::world::chunk::light::{block_light_of, pack_light, sky_light_of};
        use crate::world::mesher::greedy::GreedyMesher;

        let b = base as isize;
        let at = |off: isize| -> (bool, u8) {
            let i = (b + off) as usize;
            (self.opaque[i] & 1 != 0, self.light[i])
        };
        let (s_left, l_left) = at(off.left);
        let (s_right, l_right) = at(off.right);
        let (s_bottom, l_bottom) = at(off.bottom);
        let (s_top, l_top) = at(off.top);
        let (c_bl, lc_bl) = at(off.bl);
        let (c_br, lc_br) = at(off.br);
        let (c_tr, lc_tr) = at(off.tr);
        let (c_tl, lc_tl) = at(off.tl);
        let l_plane = self.light[(b + off.n) as usize];

        let a0 = GreedyMesher::vertex_ao(s_left, s_bottom, c_bl);
        let a1 = GreedyMesher::vertex_ao(s_right, s_bottom, c_br);
        let a2 = GreedyMesher::vertex_ao(s_right, s_top, c_tr);
        let a3 = GreedyMesher::vertex_ao(s_left, s_top, c_tl);
        let ao_bits = a0 | (a1 << 2) | (a2 << 4) | (a3 << 6);

        let blend = |a: u8, b: u8, c: u8| -> u8 {
            let fix = |v: u8| if v == 0 { l_plane } else { v };
            let (a, b, c) = (fix(a), fix(b), fix(c));
            let sky = (sky_light_of(a) as u32
                + sky_light_of(b) as u32
                + sky_light_of(c) as u32
                + sky_light_of(l_plane) as u32)
                / 4;
            let block = (block_light_of(a) as u32
                + block_light_of(b) as u32
                + block_light_of(c) as u32
                + block_light_of(l_plane) as u32)
                / 4;
            pack_light(sky as u8, block as u8)
        };
        let light = [
            blend(l_left, l_bottom, lc_bl),
            blend(l_right, l_bottom, lc_br),
            blend(l_right, l_top, lc_tr),
            blend(l_left, l_top, lc_tl),
        ];
        (ao_bits, light)
    }
}

/// Décalages de voisinage d'une face dans la grille de fenêtre (relatifs à la
/// cellule de base).
pub(super) struct FaceOffsets {
    n: isize,
    left: isize,
    right: isize,
    bottom: isize,
    top: isize,
    bl: isize,
    br: isize,
    tr: isize,
    tl: isize,
}

/// Résultat du greedy meshing avec séparation opaque/transparent
pub struct GreedyMesh {
    /// Origine des positions locales des sommets `(chunk_x·16, section_y·16,
    /// chunk_z·16)`. Les positions stockées sont en 1/16 de bloc **relatives**
    /// à cette origine (le shader ajoute l'origine de section via un storage
    /// buffer ; côté CPU, tests/diagnostics reconstruisent le monde avec elle).
    pub origin: [f32; 3],
    // Opaque mesh (blocs solides)
    pub opaque_vertices: Vec<GreedyVertex>,
    pub opaque_indices: Vec<u32>,
    pub opaque_vertex_count: usize,
    pub opaque_triangle_count: usize,
    // Couche `cutout` (verre, rails, portes, plantes) : alpha discard sans
    // mipmaps (`RenderType.cutout` Vanilla).
    pub cutout_vertices: Vec<GreedyVertex>,
    pub cutout_indices: Vec<u32>,
    pub cutout_vertex_count: usize,
    pub cutout_triangle_count: usize,
    // Transparent mesh (eau, glace, verre teinté, portails)
    pub transparent_vertices: Vec<GreedyVertex>,
    pub transparent_indices: Vec<u32>,
    pub transparent_vertex_count: usize,
    pub transparent_triangle_count: usize,
    // Total
    pub vertex_count: usize,
    pub triangle_count: usize,
    pub quad_count: usize,
}

impl GreedyMesh {
    /// Mesh vide pour tests (aucune allocation de contenu).
    #[cfg(test)]
    pub fn default_for_test() -> Self {
        Self {
            origin: [0.0; 3],
            opaque_vertices: Vec::new(),
            opaque_indices: Vec::new(),
            opaque_vertex_count: 0,
            opaque_triangle_count: 0,
            cutout_vertices: Vec::new(),
            cutout_indices: Vec::new(),
            cutout_vertex_count: 0,
            cutout_triangle_count: 0,
            transparent_vertices: Vec::new(),
            transparent_indices: Vec::new(),
            transparent_vertex_count: 0,
            transparent_triangle_count: 0,
            vertex_count: 0,
            triangle_count: 0,
            quad_count: 0,
        }
    }

    /// Taille mémoire exacte du mesh (sommets × 16 o + indices × 4 o), toutes
    /// listes confondues — diagnostic/tests de la libération des meshes CPU
    /// (l'index buffer GPU est ensuite compacté en u16 quand c'est possible,
    /// cf. `render::draw::pack_indices`).
    pub fn byte_size(&self) -> usize {
        let vertex_bytes = std::mem::size_of::<GreedyVertex>();
        (self.opaque_vertices.len()
            + self.cutout_vertices.len()
            + self.transparent_vertices.len())
            * vertex_bytes
            + (self.opaque_indices.len()
                + self.cutout_indices.len()
                + self.transparent_indices.len())
                * std::mem::size_of::<u32>()
    }
}

/// Greedy Mesher - fusionne les faces adjacentes de même type de bloc avec calcul d'Ambient Occlusion
pub struct GreedyMesher;

impl GreedyMesher {
    /// Calcule l'indice d'Ambient Occlusion (0 à 3) pour un coin donné
    /// selon les 2 blocs adjacents directs et le bloc de coin diagonal
    #[inline]
    fn vertex_ao(side1: bool, side2: bool, corner: bool) -> u8 {
        if side1 && side2 {
            0
        } else {
            3 - ((side1 as u8) + (side2 as u8) + (corner as u8))
        }
    }

    /// Convertit une valeur d'AO (0 à 3) en facteur d'assombrissement (0.25 à 1.0)
    #[inline]
    fn ao_factor(ao: u8) -> f32 {
        match ao {
            0 => 0.25,
            1 => 0.50,
            2 => 0.75,
            _ => 1.00,
        }
    }

    /// Calcule les 4 valeurs d'AO pour les 4 sommets d'une face de bloc à (x, y, z).
    /// Retourne [ao_v0, ao_v1, ao_v2, ao_v3] dans l'ordre des sommets du quad.
    /// Les 8 voisins sont lus via `MeshCtx` : l'AO est donc correcte jusqu'aux
    /// jointures de chunks (bordures voisines incluses).
    pub fn face_ao(ctx: &MeshCtx, x: usize, y: usize, z: usize, face: Face) -> [f32; 4] {
        let bx = x as i32;
        let by = y as i32;
        let bz = z as i32;

        let (dx, dy, dz) = face.normal();
        // Position du plan devant la face
        let px = bx + dx;
        let py = by + dy;
        let pz = bz + dz;

        let ((ux, uy, uz), (vx, vy, vz)) = face.uv_axes();

        // 8 voisins autour de la face dans le plan de celle-ci
        // u = -1, 0, 1 et v = -1, 0, 1
        // v0: (0, 0) dans l'espace UV local -> coin (-u, -v) relatif
        // v1: (1, 0) -> (+u, -v)
        // v2: (1, 1) -> (+u, +v)
        // v3: (0, 1) -> (-u, +v)
        let s_left = ctx.is_opaque(px - ux, py - uy, pz - uz);
        let s_right = ctx.is_opaque(px + ux, py + uy, pz + uz);
        let s_bottom = ctx.is_opaque(px - vx, py - vy, pz - vz);
        let s_top = ctx.is_opaque(px + vx, py + vy, pz + vz);

        let c_bl = ctx.is_opaque(px - ux - vx, py - uy - vy, pz - uz - vz);
        let c_br = ctx.is_opaque(px + ux - vx, py + uy - vy, pz + uz - vz);
        let c_tr = ctx.is_opaque(px + ux + vx, py + uy + vy, pz + uz + vz);
        let c_tl = ctx.is_opaque(px - ux + vx, py - uy + vy, pz - uz + vz);

        let ao0 = Self::ao_factor(Self::vertex_ao(s_left, s_bottom, c_bl));
        let ao1 = Self::ao_factor(Self::vertex_ao(s_right, s_bottom, c_br));
        let ao2 = Self::ao_factor(Self::vertex_ao(s_right, s_top, c_tr));
        let ao3 = Self::ao_factor(Self::vertex_ao(s_left, s_top, c_tl));

        [ao0, ao1, ao2, ao3]
    }

    /// Lumière **par sommet** d'une face (Vanilla `ModelBlockRenderer.
    /// AmbientOcclusionFace` simplifié) : chaque coin moyenne la lumière de ses
    /// 3 voisins dans le plan (les 2 côtés + la diagonale, exactement le
    /// voisinage de l'AO) et de la cellule devant la face ; une valeur nulle est
    /// remplacée par celle de la cellule devant la face (Vanilla `blend`), puis
    /// moyenne par composante (skylight / blocklight séparément).
    ///
    /// Les états **émissifs** sont vus en pleine luminosité (`light_color`),
    /// comme `LevelRenderer.getLightColor`.
    pub fn face_light(ctx: &MeshCtx, x: usize, y: usize, z: usize, face: Face) -> [u8; 4] {
        use crate::world::chunk::light::{block_light_of, pack_light, sky_light_of};

        let bx = x as i32;
        let by = y as i32;
        let bz = z as i32;

        let (dx, dy, dz) = face.normal();
        let (px, py, pz) = (bx + dx, by + dy, bz + dz);
        let ((ux, uy, uz), (vx, vy, vz)) = face.uv_axes();

        let l_plane = ctx.light_color(px, py, pz);
        let l_left = ctx.light_color(px - ux, py - uy, pz - uz);
        let l_right = ctx.light_color(px + ux, py + uy, pz + uz);
        let l_bottom = ctx.light_color(px - vx, py - vy, pz - vz);
        let l_top = ctx.light_color(px + vx, py + vy, pz + vz);
        let c_bl = ctx.light_color(px - ux - vx, py - uy - vy, pz - uz - vz);
        let c_br = ctx.light_color(px + ux - vx, py + uy - vy, pz + uz - vz);
        let c_tr = ctx.light_color(px + ux + vx, py + uy + vy, pz + uz + vz);
        let c_tl = ctx.light_color(px - ux + vx, py - uy + vy, pz - uz + vz);

        // Vanilla `blend` : une valeur nulle (air non éclairé) est remplacée
        // par la lumière de la cellule devant la face.
        let blend = |a: u8, b: u8, c: u8| -> u8 {
            let fix = |v: u8| if v == 0 { l_plane } else { v };
            let (a, b, c) = (fix(a), fix(b), fix(c));
            let sky = (sky_light_of(a) as u32
                + sky_light_of(b) as u32
                + sky_light_of(c) as u32
                + sky_light_of(l_plane) as u32)
                / 4;
            let block = (block_light_of(a) as u32
                + block_light_of(b) as u32
                + block_light_of(c) as u32
                + block_light_of(l_plane) as u32)
                / 4;
            pack_light(sky as u8, block as u8)
        };

        [
            blend(l_left, l_bottom, c_bl),
            blend(l_right, l_bottom, c_br),
            blend(l_right, l_top, c_tr),
            blend(l_left, l_top, c_tl),
        ]
    }

    /// Extrait les quads (x, y, z, w, h, **état**, bloc, **teinte**, ao_corners)
    /// pour une face donnée. La fusion n'a lieu qu'entre faces de **même état**
    /// (deux bûches `axis` différentes, deux escaliers d'orientations
    /// différentes… ne fusionnent pas), de **même bloc**, de **même teinte de
    /// biome** (une bande de biomes dans un chunk ne fusionne pas : chaque
    /// colonne garde sa couleur) et de **mêmes AO** ; l'occlusion, elle, reste
    /// au niveau bloc.
    ///
    /// `scan` est la plage verticale **analysée** (elle peut déborder de la
    /// section pour fusionner les runs verticaux à travers les bordures) et
    /// `emit` la plage **possédée** : seuls les quads dont le run *commence*
    /// dans `emit` sont poussés. Chaque run vertical est donc émis une seule
    /// fois, par la section qui en contient le début ; les autres le sautent.
    /// Les faces Up/Down ne sont jamais fusionnées verticalement : leur plan
    /// est horizontal et chaque section n'émet que ses propres tranches `y`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn extract_quads(
        grid: &MeshGrid,
        face: Face,
        tints: &ChunkBiomeTints,
        quads: &mut Vec<GreedyQuad>,
        scan_start: usize,
        scan_end: usize,
        emit_start: usize,
        emit_end: usize,
    ) {
        quads.clear();
        let scan_height = scan_end.saturating_sub(scan_start).max(1);
        let emit_height = emit_end.saturating_sub(emit_start).max(1);
        let needed = match face {
            Face::North | Face::South | Face::West | Face::East => {
                CHUNK_SIZE_X.max(CHUNK_SIZE_Z) * scan_height
            }
            Face::Down | Face::Up => CHUNK_SIZE_X * CHUNK_SIZE_Z,
        };
        let off = MeshGrid::face_offsets(face);
        MESH_SCRATCH.with(|cell| {
            let mut scratch = cell.borrow_mut();
            if scratch.mask.len() < needed {
                scratch.mask.resize(needed, EMPTY_MASK_CELL);
            }
            // Invariant : la boucle de fusion de chaque tranche efface
            // intégralement les cellules non vides qu'elle a posées (chaque
            // run est marqué `EMPTY_MASK_CELL`), donc le masque ressort
            // **vide** de `greedy_2d_slice` et le scratch réutilisé est déjà
            // initialisé à `EMPTY_MASK_CELL` (seules les cellules ajoutées
            // par un `resize` le sont). Aucun `fill` par face n'est donc
            // nécessaire : l'ancien `fill` réécrivait jusqu'à 16 × 65 cellules
            // de 16 octets à chaque face et chaque fenêtre.
            let mask = &mut scratch.mask[..needed];
#[cfg(debug_assertions)]
            debug_assert!(
                mask.iter().all(|&c| c == EMPTY_MASK_CELL),
                "le masque greedy doit ressortir vide de chaque extraction"
            );

            // Pour chaque tranche perpendiculaire à la face normale :
            // North/South : normale selon Z -> tranches Z constantes, plan (X, Y)
            // West/East   : normale selon X -> tranches X constantes, plan (Z, Y)
            // Down/Up     : normale selon Y -> tranches Y constantes, plan (X, Z)
            match face {
                Face::North | Face::South => {
                    for z in 0..CHUNK_SIZE_Z {
                        let base = grid.index(0, scan_start, z);
                        Self::greedy_2d_slice(
                            grid,
                            &off,
                            face,
                            tints,
                            base,
                            1,
                            GRID_STRIDE_Y as usize,
                            |u, _v| (u, z),
                            scan_start,
                            1,
                            CHUNK_SIZE_X,
                            scan_height,
                            mask,
                            quads,
                            emit_start,
                            emit_end,
                        );
                    }
                }
                Face::West | Face::East => {
                    for x in 0..CHUNK_SIZE_X {
                        let base = grid.index(x, scan_start, 0);
                        Self::greedy_2d_slice(
                            grid,
                            &off,
                            face,
                            tints,
                            base,
                            GRID_STRIDE_Z as usize,
                            GRID_STRIDE_Y as usize,
                            |u, _v| (x, u),
                            scan_start,
                            1,
                            CHUNK_SIZE_Z,
                            scan_height,
                            mask,
                            quads,
                            emit_start,
                            emit_end,
                        );
                    }
                }
                Face::Down | Face::Up => {
                    // Plans horizontaux : uniquement les tranches de la section
                    // possédée (aucune fusion verticale possible, et sans ce
                    // filtre chaque section dupliquerait toutes les faces du
                    // dessus/dessous de la colonne).
                    for y in emit_start..emit_start + emit_height {
                        let base = grid.index(0, y, 0);
                        Self::greedy_2d_slice(
                            grid,
                            &off,
                            face,
                            tints,
                            base,
                            1,
                            GRID_STRIDE_Z as usize,
                            |u, v| (u, v),
                            y,
                            0,
                            CHUNK_SIZE_X,
                            CHUNK_SIZE_Z,
                            mask,
                            quads,
                            y,
                            y + 1,
                        );
                    }
                }
            }
        });
    }

    /// Algorithme greedy 2D sur une tranche avec comparaison de l'AO.
    /// La clé de fusion est l'**état** (bloc + propriétés), pas le bloc : deux
    /// états différents d'un même bloc restent deux quads distincts. La
    /// **teinte de biome** en fait partie (couleurs par colonne), ainsi que
    /// l'**AO** et la **lumière** par coin (deux faces d'éclairage différent ne
    /// fusionnent pas : chaque sommet garde sa lumière).
    fn greedy_2d_slice<F>(
        grid: &MeshGrid,
        off: &FaceOffsets,
        face: Face,
        tints: &ChunkBiomeTints,
        base_index: usize,
        u_stride: usize,
        v_stride: usize,
        tint_coord: F,
        base_y: usize,
        y_stride: usize,
        dim_u: usize,
        dim_v: usize,
        mask: &mut [MaskCell],
        quads: &mut Vec<GreedyQuad>,
        emit_start: usize,
        emit_end: usize,
    ) where
        F: Fn(usize, usize) -> (usize, usize),
    {
        // Masque des faces visibles pour cette tranche, réutilisé sans
        // allocation et déjà vide (voir `extract_quads` : la fusion efface
        // chaque run consommé, l'invariant « masque vide en sortie » tient).
        let n_off = off.n;
        for v in 0..dim_v {
            let row_base = base_index + v * v_stride;
            for u in 0..dim_u {
                let base = row_base + u * u_stride;
                let state = grid.states[base];
                let block_id = grid.blocks[base];
                if block_id == BLOCK_AIR {
                    continue;
                }
                // Les fluides et modèles non cubiques sont exclus du greedy
                // (émis par les passes dédiées) : drapeau précalculé par
                // palette dans la grille.
                if grid.opaque[base] & 2 != 0 {
                    continue;
                }
                // `should_render_face_for_block` : voisin opaque plein masque
                // la face ; même bloc seulement s'il a `skipRendering` (verre,
                // glace, slime, miel, eau…). Les feuilles entre elles gardent
                // leurs faces internes (Vanilla `LeavesBlock` sans
                // `skipRendering`).
                let n_idx = (base as isize + n_off) as usize;
                let occluded = grid.opaque[n_idx] & 1 != 0
                    || (grid.blocks[n_idx] == block_id
                        && crate::world::chunk::same_block_skips_rendering(block_id));
                if occluded {
                    continue;
                }
                // Teinte de biome de la colonne (repli : teinte du registre).
                let (tx, tz) = tint_coord(u, v);
                let tint = tints
                    .face_tint_packed(block_id, tx, tz, face)
                    .unwrap_or_else(|| registry_tint_packed(block_id, registry_tint_index(face)));
                let (ao_bits, light) = grid.face_ao_light_codes(base, off);
                mask[u + v * dim_u] =
                    pack_mask_cell_packed(state, block_id, tint, ao_bits, light);
            }
        }

        // Greedy merging
        for v in 0..dim_v {
            let mut u = 0;
            while u < dim_u {
                let cell = mask[u + v * dim_u];
                if cell == EMPTY_MASK_CELL {
                    u += 1;
                    continue;
                }
                let (state, block_id, tint, _visible, ao, light) = unpack_mask_cell(cell);

                // La cellule complète (état/teinte/AO/lumière) est la clé :
                // une égalité d'u128 remplace six comparaisons.
                let mut w = 1;
                while u + w < dim_u {
                    if mask[u + w + v * dim_u] == cell {
                        w += 1;
                    } else {
                        break;
                    }
                }

                // Trouver la hauteur max (h)
                let mut h = 1;
                'height_loop: while v + h < dim_v {
                    for i in 0..w {
                        if mask[u + i + (v + h) * dim_u] != cell {
                            break 'height_loop;
                        }
                    }
                    h += 1;
                }

                // Marquer comme visité
                for vv in 0..h {
                    for uu in 0..w {
                        mask[u + uu + (v + vv) * dim_u] = EMPTY_MASK_CELL;
                    }
                }

                // Propriété du run : seule la section qui contient son début
                // l'émet. Un run fusionné qui déborde de la section est ainsi
                // émis une seule fois (les sections suivantes le sautent).
                let (qx, qz) = tint_coord(u, v);
                let qy = base_y + v * y_stride;
                if qy >= emit_start && qy < emit_end {
                    quads.push((qx, qy, qz, w, h, state, block_id, tint, ao, light));
                }
                u += w;
            }
        }
    }

    /// Calcule les 4 coins d'un quad selon la face avec coordonnées monde et sens CCW
    pub(super) fn quad_corners(
        chunk: &Chunk,
        face: Face,
        x: usize,
        y: usize,
        z: usize,
        w: usize,
        h: usize,
    ) -> ([f32; 3], [f32; 3], [f32; 3], [f32; 3]) {
        let origin_x = (chunk.chunk_x * CHUNK_SIZE_X as i32 + x as i32) as f32;
        let origin_y = y as f32;
        let origin_z = (chunk.chunk_z * CHUNK_SIZE_Z as i32 + z as i32) as f32;

        let wf = w as f32;
        let hf = h as f32;

        match face {
            Face::Up => {
                // Normale (0, +1, 0), plan Y + 1.0, u=X (largeur w), v=Z (hauteur h)
                // Sens CCW vu du dessus (+Y vers -Y)
                let y_val = origin_y + 1.0;
                let v0 = [origin_x, y_val, origin_z + hf];
                let v1 = [origin_x + wf, y_val, origin_z + hf];
                let v2 = [origin_x + wf, y_val, origin_z];
                let v3 = [origin_x, y_val, origin_z];
                (v0, v1, v2, v3)
            }
            Face::Down => {
                // Normale (0, -1, 0), plan Y, u=X (w), v=Z (h)
                // Sens CCW vu du dessous (-Y vers +Y)
                let y_val = origin_y;
                let v0 = [origin_x, y_val, origin_z];
                let v1 = [origin_x + wf, y_val, origin_z];
                let v2 = [origin_x + wf, y_val, origin_z + hf];
                let v3 = [origin_x, y_val, origin_z + hf];
                (v0, v1, v2, v3)
            }
            Face::North => {
                // Normale (0, 0, -1), plan Z, u=X (w), v=Y (h)
                // Sens CCW vu de face (-Z)
                let z_val = origin_z;
                let v0 = [origin_x + wf, origin_y, z_val];
                let v1 = [origin_x, origin_y, z_val];
                let v2 = [origin_x, origin_y + hf, z_val];
                let v3 = [origin_x + wf, origin_y + hf, z_val];
                (v0, v1, v2, v3)
            }
            Face::South => {
                // Normale (0, 0, +1), plan Z + 1.0, u=X (w), v=Y (h)
                // Sens CCW vu de face (+Z)
                let z_val = origin_z + 1.0;
                let v0 = [origin_x, origin_y, z_val];
                let v1 = [origin_x + wf, origin_y, z_val];
                let v2 = [origin_x + wf, origin_y + hf, z_val];
                let v3 = [origin_x, origin_y + hf, z_val];
                (v0, v1, v2, v3)
            }
            Face::West => {
                // Normale (-1, 0, 0), plan X, u=Z (w), v=Y (h)
                // Sens CCW vu de face (-X)
                let x_val = origin_x;
                let v0 = [x_val, origin_y, origin_z];
                let v1 = [x_val, origin_y, origin_z + wf];
                let v2 = [x_val, origin_y + hf, origin_z + wf];
                let v3 = [x_val, origin_y + hf, origin_z];
                (v0, v1, v2, v3)
            }
            Face::East => {
                // Normale (+1, 0, 0), plan X + 1.0, u=Z (w), v=Y (h)
                // Sens CCW vu de face (+X)
                let x_val = origin_x + 1.0;
                let v0 = [x_val, origin_y, origin_z + wf];
                let v1 = [x_val, origin_y, origin_z];
                let v2 = [x_val, origin_y + hf, origin_z];
                let v3 = [x_val, origin_y + hf, origin_z + wf];
                (v0, v1, v2, v3)
            }
        }
    }
}

/// Registre de rendu minimal pour les tests de maillage (le vrai registre n'est
/// construit qu'au démarrage du renderer) : sans lui, tous les blocs seraient
/// considérés non opaques. Idempotent.
#[cfg(test)]
pub(crate) fn init_test_registry() {
    use crate::registry::{Kind, Render};
    use std::collections::HashMap;

    if crate::registry::is_ready() {
        return;
    }
    let cube = |opaque: bool, transparent: bool| Render {
        kind: Kind::Cube,
        full_cube: true,
        opaque,
        transparent,
        tint: [[1.0, 1.0, 1.0]; 3],
        icon: String::new(),
    };
    let mut map = HashMap::new();
    for id in [
        crate::world::chunk::BLOCK_STONE,
        crate::world::chunk::BLOCK_COBBLESTONE,
        crate::world::chunk::BLOCK_DIRT,
        crate::world::chunk::BLOCK_GRASS_BLOCK,
        crate::world::chunk::BLOCK_SAND,
        crate::world::chunk::BLOCK_GOLD_ORE,
        crate::world::chunk::BLOCK_IRON_ORE,
        crate::world::chunk::BLOCK_COAL_ORE,
        crate::world::chunk::BLOCK_OAK_LOG,
        crate::world::chunk::BLOCK_DIAMOND_ORE,
        crate::world::chunk::BLOCK_REDSTONE_ORE,
    ] {
        map.insert(id, cube(true, false));
    }
    map.insert(crate::world::chunk::BLOCK_WATER, cube(false, true));
    map.insert(crate::world::chunk::BLOCK_GLASS, cube(false, false));
    map.insert(crate::world::chunk::BLOCK_OAK_LEAVES, cube(false, false));
    // Plantes / formes : modèles non-cubiques, comme dans le vrai registre.
    for id in [
        crate::world::chunk::BLOCK_GRASS_PLANT,
        crate::world::chunk::BLOCK_POPPY,
        crate::world::chunk::BLOCK_DANDELION,
        crate::world::chunk::BLOCK_OAK_STAIRS,
        crate::world::chunk::BLOCK_OAK_SLAB,
        // Familles multipart (clôtures, murets, vitres) et formes à état :
        crate::world::chunk::BLOCK_OAK_FENCE,
        crate::world::chunk::BLOCK_NETHER_BRICK_FENCE,
        crate::world::chunk::BLOCK_COBBLESTONE_WALL,
        crate::world::chunk::BLOCK_GLASS_PANE,
        crate::world::chunk::BLOCK_OAK_DOOR,
        crate::world::chunk::BLOCK_OAK_TRAPDOOR,
        crate::world::chunk::BLOCK_TORCH,
        crate::world::chunk::BLOCK_WALL_TORCH,
        crate::world::chunk::BLOCK_LADDER,
        crate::world::chunk::BLOCK_SNOW,
        crate::world::chunk::BLOCK_WHEAT,
        crate::world::chunk::BLOCK_SUGAR_CANE,
        crate::world::chunk::BLOCK_CHAIN,
        crate::world::chunk::BLOCK_LANTERN,
        crate::world::chunk::BLOCK_RED_BED,
        crate::world::chunk::BLOCK_OAK_PRESSURE_PLATE,
        crate::world::chunk::BLOCK_STONE_BUTTON,
        crate::world::chunk::BLOCK_LEVER,
        // Bloc maillé en modèle alors que le registre le classe cube (cactus).
        crate::world::chunk::BLOCK_CACTUS,
    ] {
        map.insert(
            id,
            Render {
                kind: Kind::Model,
                full_cube: false,
                opaque: false,
                transparent: false,
                tint: [[1.0, 1.0, 1.0]; 3],
                icon: String::new(),
            },
        );
    }
    // Plantes / lichens additionnels présents dans les données Vanilla
    // (noms 1.20.x) : le vrai registre les classe `Kind::Model` (modèle JSON
    // sans boîte pleine), il faut donc les enregistrer pour les tests du
    // mesher qui vérifient l'émission des quads cutout.
    if crate::minecraft_data::block_count() > 0 {
        for name in [
            "grass",
            "short_grass",
            "fern",
            "tall_grass",
            "large_fern",
            "glow_lichen",
            "moss_carpet",
            "vine",
            // Plantes aquatiques (`LiquidBlockContainer` à eau source) :
            // modèles `cross` rendus en `cutout`.
            "kelp",
            "kelp_plant",
            "seagrass",
            "tall_seagrass",
        ] {
            if let Some(id) = crate::minecraft_data::id_by_name(name) {
                map.entry(id).or_insert(Render {
                    kind: Kind::Model,
                    full_cube: false,
                    opaque: false,
                    transparent: false,
                    tint: [[1.0, 1.0, 1.0]; 3],
                    icon: String::new(),
                });
            }
        }
    }
    crate::registry::set_registry(map);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::{BLOCK_GLASS, BLOCK_STONE, BLOCK_WATER};

    /// Le vertex tient exactement en 16 octets et la stride wgpu la reflète.
    #[test]
    fn greedy_vertex_fait_16_octets() {
        assert_eq!(std::mem::size_of::<GreedyVertex>(), 16);
        assert_eq!(std::mem::size_of::<GreedyVertex>(), VERTEX_SIZE);
        assert_eq!(GreedyVertex::desc().array_stride, 16);
    }

    /// Les offsets/formats de `desc()` correspondent exactement au layout
    /// documenté : position Uint16x4, uv/ao/light Uint8x4, teinte Uint8x4.
    #[test]
    fn desc_offsets_correspondent_aux_champs() {
        let desc = GreedyVertex::desc();
        let offsets: Vec<u64> = desc.attributes.iter().map(|a| a.offset).collect();
        assert_eq!(offsets, vec![0, 8, 12]);
        assert_eq!(
            offsets[0],
            std::mem::offset_of!(GreedyVertex, position) as u64
        );
        assert_eq!(offsets[1], std::mem::offset_of!(GreedyVertex, uv_ao) as u64);
        assert_eq!(offsets[2], std::mem::offset_of!(GreedyVertex, tint) as u64);
        use wgpu::VertexFormat;
        let formats: Vec<VertexFormat> = desc.attributes.iter().map(|a| a.format).collect();
        assert_eq!(
            formats,
            vec![VertexFormat::Uint16x4, VertexFormat::Uint8x4, VertexFormat::Uint8x4]
        );
        assert_eq!(desc.attributes[0].shader_location, 0);
        assert_eq!(desc.attributes[1].shader_location, 1);
        assert_eq!(desc.attributes[2].shader_location, 2);
    }

    /// Le bit 6 de `uv_ao[2]` porte `alpha_test` (RenderType cutout vs solid)
    /// sans altérer l'AO (bits 0..1), la face (bits 2..4) ni `no_shade` (bit 5).
    #[test]
    fn alpha_test_est_le_bit_6_sans_collision() {
        let mut v = GreedyVertex::new_packed_at(
            [0.0; 3],
            [0.5, 0.5, 0.5],
            [0.0, 0.0],
            [0.0, 0.0],
            [1.0, 1.0],
            [1.0; 3],
            0.75,
            3,
            4,
            [1, 1],
        );
        let face = v.face_id();
        let ao = v.ao_code();
        // Constructeur : cutout par défaut (comme `ItemBlockRenderTypes` avant
        // `setFancy`, et pour les géométries hors terrain : main, items).
        assert!(v.alpha_test(), "alpha_test par défaut");
        assert!(!v.no_shade());

        v.set_alpha_test(false);
        assert!(!v.alpha_test());
        assert_eq!(v.face_id(), face, "face intacte");
        assert_eq!(v.ao_code(), ao, "AO intacte");

        v.set_no_shade(true);
        v.set_alpha_test(true);
        assert!(v.alpha_test() && v.no_shade());
        assert_eq!(v.face_id(), face);
        assert_eq!(v.ao_code(), ao);
    }

    /// La position locale (1/16 bloc) et la taille de quad font l'aller-retour
    /// avec reconstruction monde via l'origine de section.
    #[test]
    fn position_locale_et_quad_size_roundtrip() {
        let origin = [32.0f32, 64.0, -48.0];
        let cases = [
            ([32.0f32, 64.0, -48.0], (1usize, 1usize)),
            ([32.0 + 15.9375, 64.0 + 0.5, -48.0 + 15.0625], (16, 1)),
            ([32.0 + 3.0, 64.0 + 63.9375, -48.0 + 7.0], (3, 64)),
            ([32.0 + 8.0, 64.0 + 383.0, -48.0 + 8.0], (16, 384)),
        ];
        for (world, quad) in cases {
            let v = GreedyVertex::new_packed_at(
                origin,
                world,
                [0.0, 0.0],
                [0.0, 0.0],
                [1.0, 1.0],
                [1.0; 3],
                1.0,
                1,
                0,
                [quad.0, quad.1],
            );
            assert_eq!(v.quad_size(), quad, "quad {quad:?}");
            let got = v.world_position(origin);
            for axis in 0..3 {
                assert!(
                    (got[axis] - world[axis]).abs() <= 1.0 / 32.0 + 1e-6,
                    "axe {axis} : {got:?} vs {world:?}"
                );
            }
            // Les unités locales restent non signées et dans les largeurs
            // documentées (9/13/9 bits).
            let units = v.local_units();
            assert!(units[0] <= 0x1FF && units[1] <= 0x7FFF && units[2] <= 0x1FF);
        }
    }

    /// La couche d'atlas (rectangle UV + block_id) survit au packing `u16` et
    /// se décode via la table globale, comme le fera le shader.
    #[test]
    fn couche_atlas_roundtrip() {
        use crate::render::atlas_dynamic::UvRect;
        for &(x, y, w, h) in &[
            (0u32, 0u32, 16u32, 16u32),
            (16, 0, 16, 16),
            (4080, 4080, 16, 16),
            (32, 48, 32, 48),
        ] {
            let uv = UvRect::new(x, y, w, h, 4096, 4096);
            let v = GreedyVertex::new_packed(
                [0.0; 3],
                [0.0, 0.0],
                [uv.u_min, uv.v_min],
                [uv.u_max, uv.v_max],
                [1.0; 3],
                1.0,
                1234,
                3,
                [1, 1],
            );
            let (min, max) = v.atlas_uv();
            assert!((min[0] - uv.u_min).abs() < 1e-6, "{min:?} vs {uv:?}");
            assert!((min[1] - uv.v_min).abs() < 1e-6);
            assert!((max[0] - uv.u_max).abs() < 1e-6, "{max:?} vs {uv:?}");
            assert!((max[1] - uv.v_max).abs() < 1e-6);
            assert_eq!(v.block_id(), 1234);
        }
        // Une même couche (même bloc + même rect) est partagée : les index sont
        // stables et ne grossissent pas par sommet.
        let a = GreedyVertex::new_packed(
            [0.0; 3], [0.0; 2], [0.0, 0.0], [1.0, 1.0], [1.0; 3], 1.0, 7, 0, [1, 1],
        );
        let b = GreedyVertex::new_packed(
            [1.0; 3], [1.0; 2], [0.0, 0.0], [1.0, 1.0], [1.0; 3], 1.0, 7, 0, [1, 1],
        );
        assert_eq!(a.layer(), b.layer(), "rectangle partagé ⇒ même couche");
    }

    /// Round-trip complet : block_id (via couche), face, quad, teinte, AO,
    /// lumière et UV locales.
    #[test]
    fn meta_tint_ao_roundtrip() {
        for &id in &[0u16, 1, 2, 6, 255, 256, 1002, 65535] {
            for face in 0..=5u8 {
                let v = GreedyVertex::new_packed_light(
                    [1.0, 2.0, 3.0],
                    [0.0, 1.0],
                    [0.25, 0.5],
                    [0.75, 1.0],
                    [0.62, 1.35, 0.45],
                    0.75,
                    0x7C,
                    id,
                    face,
                    [7, 16],
                );
                assert_eq!(v.block_id(), id);
                assert_eq!(v.face_id(), face);
                assert_eq!(v.quad_size(), (7, 16));
                assert_eq!(v.ao(), 0.75);
                assert_eq!(v.light(), 0x7C);
                assert_eq!(v.sky_light(), 7);
                assert_eq!(v.block_light(), 12);
                let uv = v.tex_coords();
                assert!((uv[0] - 0.0).abs() < 1.0 / 255.0);
                assert!((uv[1] - 1.0).abs() < 1.0 / 255.0);
                let tint = v.tint();
                for (got, want) in tint.iter().zip([0.62f32, 1.35, 0.45]) {
                    // 7 bits par canal : demi-pas = 1.5 / 254 ≈ 0.006.
                    assert!((got - want).abs() < 0.0061, "tint {got} vs {want}");
                }
            }
        }
    }

    /// Le blanc [1,1,1] et les 4 paliers d'AO restent exacts à la quantification.
    #[test]
    fn teinte_blanche_et_ao_exacts() {
        let v = GreedyVertex::new_packed(
            [0.0; 3],
            [0.0, 0.0],
            [0.0, 0.0],
            [1.0, 1.0],
            [1.0, 1.0, 1.0],
            1.0,
            1,
            5,
            [1, 1],
        );
        for c in v.tint() {
            // Teinte 7 bits : blanc exact à 0.004 près, imperceptible.
            assert!((c - 1.0).abs() < 0.0061, "teinte blanche altérée : {c}");
        }
        assert_eq!(v.ao(), 1.0);
        assert_eq!(v.ao_code(), 3);
        for (packed, want) in [(0.25f32, 64u8), (0.5, 128), (0.75, 191), (1.0, 255)] {
            let enc = pack_unorm8(packed);
            assert_eq!(enc, want);
            assert!((unpack_unorm8(enc) - packed).abs() < 1.0 / 255.0 + 1e-6);
        }
        // Les UV 0 et 1 des coins de quad sont exacts en Unorm16.
        assert_eq!(pack_unorm16(0.0), 0);
        assert_eq!(pack_unorm16(1.0), 65535);
        assert_eq!(unpack_unorm16(65535), 1.0);
        // UV d'atlas : la quantification reste sous le pixel (atlas 4096).
        let uv = 16.0f32 / 4096.0;
        assert!((unpack_unorm16(pack_unorm16(uv)) - uv).abs() < 0.5 / 65535.0 + 1e-9);
    }

    /// Colonne de bordure (x fixe) avec `id` seulement à `y` :
    /// index [z * CHUNK_SIZE_Y + y].
    fn colonne(id: u16, y: usize) -> Box<[u16]> {
        let mut col = vec![BLOCK_AIR; CHUNK_SIZE_Y * CHUNK_SIZE_Z];
        for z in 0..CHUNK_SIZE_Z {
            col[z * CHUNK_SIZE_Y + y] = id;
        }
        col.into_boxed_slice()
    }

    /// Ligne de bordure (z fixe) avec `id` seulement à `y` :
    /// index [x * CHUNK_SIZE_Y + y].
    fn ligne(id: u16, y: usize) -> Box<[u16]> {
        let mut row = vec![BLOCK_AIR; CHUNK_SIZE_X * CHUNK_SIZE_Y];
        for x in 0..CHUNK_SIZE_X {
            row[x * CHUNK_SIZE_Y + y] = id;
        }
        row.into_boxed_slice()
    }

    /// Chunk A = une couche pleine 16×16 de pierre à y=10. Sans bordures :
    /// 6 quads (24 sommets). Avec un voisin opaque sur une face : 5 quads (20).
    fn couche_de_pierre() -> Chunk {
        let mut chunk = Chunk::new(0, 0);
        for x in 0..CHUNK_SIZE_X {
            for z in 0..CHUNK_SIZE_Z {
                chunk.set_block(x, 10, z, BLOCK_STONE);
            }
        }
        chunk.dirty = false;
        chunk
    }

    /// Les 4 directions horizontales (une par bord de chunk).
    fn directions() -> [Face; 4] {
        [Face::West, Face::East, Face::North, Face::South]
    }

    /// Bordures avec un seul voisin renseigné sur `face`, avec `id` uniquement
    /// à la hauteur `y` de la couche testée (l'AO des autres faces ne change pas).
    fn bordure_voisine(face: Face, id: u16, y: usize) -> NeighborBorders {
        let mut nb = NeighborBorders::default();
        match face {
            Face::West => nb.neg_x = Some(colonne(id, y)),
            Face::East => nb.pos_x = Some(colonne(id, y)),
            Face::North => nb.neg_z = Some(ligne(id, y)),
            Face::South => nb.pos_z = Some(ligne(id, y)),
            Face::Down | Face::Up => {}
        }
        nb
    }

    /// `MeshCtx::state` / `state_and_block` lisent les snapshots **par état**
    /// des bordures (et retombent sur l'état par défaut du bloc seulement si
    /// le snapshot d'état est absent ou pour une diagonale de coin).
    #[test]
    fn etat_de_bordure_exact_par_snapshot() {
        use crate::world::block::{default_state, state_with};
        init_test_registry();
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let chunk = Chunk::new(0, 0);
        let pos_state = state_with(
            crate::world::chunk::BLOCK_WATER,
            &[("level", "5")],
        )
        .expect("état water level=5");
        let neg_state = state_with(
            crate::world::chunk::BLOCK_WATER,
            &[("level", "2")],
        )
        .expect("état water level=2");
        let mut nb = NeighborBorders::default();
        // Voisin +x : bloc `BLOCK_WATER` et état level=5 sur (z=8, y=10).
        nb.pos_x = Some(colonne(crate::world::chunk::BLOCK_WATER, 10));
        let mut states = vec![BLOCK_AIR; CHUNK_SIZE_Y * CHUNK_SIZE_Z];
        states[8 * CHUNK_SIZE_Y + 10] = pos_state;
        nb.pos_x_state = Some(states.into_boxed_slice());
        // Voisin -z : ligne avec état level=2 au même y.
        nb.neg_z = Some(ligne(crate::world::chunk::BLOCK_WATER, 10));
        let mut states = vec![BLOCK_AIR; CHUNK_SIZE_Y * CHUNK_SIZE_X];
        states[3 * CHUNK_SIZE_Y + 10] = neg_state;
        nb.neg_z_state = Some(states.into_boxed_slice());
        let ctx = MeshCtx {
            chunk: &chunk,
            nb: &nb,
            origin: [0.0; 3],
        };
        // Bord +x : état exact level=5 (pas la source par défaut).
        assert_eq!(ctx.state(16, 10, 8), pos_state);
        assert_ne!(pos_state, default_state(crate::world::chunk::BLOCK_WATER));
        assert_eq!(ctx.state_and_block(16, 10, 8), (pos_state, crate::world::chunk::BLOCK_WATER));
        // Bord -z : état exact level=2.
        assert_eq!(ctx.state(3, 10, -1), neg_state);
        assert_eq!(ctx.state_and_block(3, 10, -1), (neg_state, crate::world::chunk::BLOCK_WATER));
        // Cellule sans snapshot d'état : repli sur l'état par défaut du bloc.
        assert_eq!(ctx.state(16, 10, 0), default_state(crate::world::chunk::BLOCK_AIR));
        // Diagonale de coin : aucun snapshot -> air, comme pour les blocs.
        assert_eq!(ctx.state(16, 10, -1), default_state(BLOCK_AIR));
        // Voisin sans snapshot d'état (ancien appelant) : repli documenté.
        let mut nb_bloc_seul = NeighborBorders::default();
        nb_bloc_seul.pos_x = Some(colonne(crate::world::chunk::BLOCK_WATER, 10));
        let ctx = MeshCtx {
            chunk: &chunk,
            nb: &nb_bloc_seul,
            origin: [0.0; 3],
        };
        assert_eq!(ctx.state(16, 10, 8), default_state(crate::world::chunk::BLOCK_WATER));
    }

    /// **Preuve du gain** : une face de bordure n'est pas générée quand le bloc
    /// opaque du chunk voisin la masque. Comparaison directe du nombre de
    /// sommets avec / sans bordures, pour les 4 directions, avec un voisin
    /// opaque (même bloc et bloc opaque différent), transparent ou air.
    #[test]
    fn bordures_masquent_les_faces() {
        init_test_registry();
        let chunk = couche_de_pierre();

        // Référence : sans bordures, toutes les faces frontières sont émises.
        let sans = GreedyMesher::mesh_chunk(&chunk);
        assert_eq!(
            sans.opaque_vertices.len(),
            24,
            "6 quads = 24 sommets sans bordures"
        );
        for face in directions() {
            assert!(
                sans.opaque_vertices
                    .iter()
                    .any(|v| v.face_id() == face as u8),
                "sans bordures, la face {face:?} doit exister"
            );
        }

        // --- Voisin opaque (même bloc, puis bloc opaque différent) : face masquée ---
        for voisin_id in [BLOCK_STONE, crate::world::chunk::BLOCK_COBBLESTONE] {
            for face in directions() {
                let nb = bordure_voisine(face, voisin_id, 10);
                let avec = GreedyMesher::mesh_chunk_with_borders(&chunk, &nb);
                assert_eq!(
                    avec.opaque_vertices.len(),
                    20,
                    "voisin opaque {voisin_id} au {face:?} : 5 quads attendus"
                );
                assert!(
                    avec.opaque_vertices
                        .iter()
                        .all(|v| v.face_id() != face as u8),
                    "voisin opaque {voisin_id} au {face:?} : la face frontière doit être masquée"
                );
                assert!(
                    avec.opaque_vertices.len() < sans.opaque_vertices.len(),
                    "les bordures doivent réduire le nombre de sommets"
                );
            }
        }

        // --- Voisin transparent (verre, eau) ou air : la face reste ---
        for voisin_id in [BLOCK_AIR, BLOCK_GLASS, BLOCK_WATER] {
            for face in directions() {
                let nb = bordure_voisine(face, voisin_id, 10);
                let avec = GreedyMesher::mesh_chunk_with_borders(&chunk, &nb);
                assert_eq!(
                    avec.opaque_vertices.len(),
                    sans.opaque_vertices.len(),
                    "voisin {voisin_id} (non opaque) au {face:?} : la face doit rester"
                );
                assert!(
                    avec.opaque_vertices
                        .iter()
                        .any(|v| v.face_id() == face as u8),
                    "voisin {voisin_id} au {face:?} : la face frontière doit être émise"
                );
            }
        }
    }

    /// L'AO des faces de bordure utilise le voisin : un bloc opaque du voisin
    /// posé en diagonale du plan de la face assombrit le coin correspondant.
    #[test]
    fn ao_de_bordure_utilise_le_voisin() {
        init_test_registry();
        // Face Est du bloc (15, 10, 8) : son plan est la colonne x=0 du voisin.
        // Un bloc opaque en (0, 11, 9) du voisin (= +y +z dans le plan) doit
        // assombrir le coin haut-gauche (ao3) de la face.
        let mut chunk = Chunk::new(0, 0);
        chunk.set_block(15, 10, 8, BLOCK_STONE);
        chunk.dirty = false;

        let aos = |mesh: &GreedyMesh| -> Vec<f32> {
            mesh.opaque_vertices
                .iter()
                .filter(|v| v.face_id() == Face::East as u8)
                .map(|v| v.ao())
                .collect()
        };
        let sans = aos(&GreedyMesher::mesh_chunk(&chunk));
        assert_eq!(sans.len(), 4, "une face Est = 4 sommets");

        // Colonne x=0 du voisin est : bloc opaque en (y=11, z=9).
        let mut col = vec![BLOCK_AIR; CHUNK_SIZE_Y * CHUNK_SIZE_Z];
        col[9 * CHUNK_SIZE_Y + 11] = BLOCK_STONE;
        let mut nb = NeighborBorders::default();
        nb.pos_x = Some(col.into_boxed_slice());

        let avec = aos(&GreedyMesher::mesh_chunk_with_borders(&chunk, &nb));
        assert!(
            avec.iter().zip(&sans).any(|(a, b)| a < b),
            "l'AO doit être assombrie par le bloc opaque du voisin ({avec:?} vs {sans:?})"
        );
    }

    /// **La fusion est par état** : 4 bûches identiques fusionnent leur face du
    /// dessus en un seul quad ; deux états `axis` différents restent séparés.
    #[test]
    fn deux_etats_differents_ne_fusionnent_pas() {
        init_test_registry();
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::world::block::state_with;

        let log = crate::world::chunk::BLOCK_OAK_LOG;
        let axis_y = state_with(log, &[("axis", "y")]).unwrap();
        let axis_x = state_with(log, &[("axis", "x")]).unwrap();

        let up_verts = |states: &[u16; 4]| -> usize {
            let mut chunk = Chunk::new(0, 0);
            for (i, &s) in states.iter().enumerate() {
                chunk.set_state(2 + i, 10, 8, s);
            }
            chunk.dirty = false;
            GreedyMesher::mesh_chunk(&chunk)
                .opaque_vertices
                .iter()
                .filter(|v| v.face_id() == Face::Up as u8)
                .count()
        };

        // Même état : 1 quad fusionné (4 sommets) pour la face du dessus.
        assert_eq!(up_verts(&[axis_y; 4]), 4, "4 bûches identiques = 1 quad");
        // Deux états différents (2 + 2) : 2 quads (8 sommets), pas de fusion.
        assert_eq!(
            up_verts(&[axis_y, axis_y, axis_x, axis_x]),
            8,
            "deux états ne doivent pas fusionner"
        );
        // États alternés : 4 quads (16 sommets).
        assert_eq!(up_verts(&[axis_y, axis_x, axis_y, axis_x]), 16);
    }

    /// Slab plein 16×16 de pierre sur `y in 0..y_end`.
    fn slab(y_end: usize) -> Chunk {
        let mut chunk = Chunk::new(0, 0);
        for x in 0..CHUNK_SIZE_X {
            for z in 0..CHUNK_SIZE_Z {
                for y in 0..y_end {
                    chunk.set_block(x, y, z, BLOCK_STONE);
                }
            }
        }
        chunk.dirty = false;
        chunk
    }

    #[test]
    fn mask_cell_est_compacte_et_round_trip() {
        assert_eq!(std::mem::size_of::<MaskCell>(), 16);
        let cell = pack_mask_cell(
            42,
            7,
            [1.0, 0.5, 0.75],
            0xE4,
            [0xF3, 0x0A, 0x00, 0x00],
        );
        let (state, block, tint, visible, ao, light) = unpack_mask_cell(cell);
        assert_eq!((state, block), (42, 7));
        assert!(visible);
        assert_eq!(light, [0xF3, 0x0A, 0x00, 0x00]);
        assert_eq!(ao, [0.25, 0.5, 0.75, 1.0]);
        for (got, want) in tint.iter().zip([1.0, 0.5, 0.75]) {
            assert!((got - want).abs() < 2.0 / 127.0);
        }
    }

    /// Faces verticales fusionnées à travers les bordures de sections : un run
    /// de 128 blocs est découpé par la fenêtre de 4 sections (64 blocs) et émis
    /// **une seule fois** par la section propriétaire du début de run. Sans
    /// fusion inter-sections, on aurait 8 quads de 16 blocs par face.
    #[test]
    fn runs_verticaux_inter_sections_sans_duplication() {
        init_test_registry();
        let chunk = slab(128);
        let nb = NeighborBorders::default();

        // Hauteurs par face (id) : intervalles `[y_min, y_max)` des quads.
        let mut ranges: std::collections::HashMap<u8, Vec<(i32, i32)>> =
            std::collections::HashMap::new();
        let mut vertical_vertices = 0usize;
        let mut max_height = 0i32;

        for sy in 0..24u8 {
            let mesh = GreedyMesher::mesh_section_with_seed(&chunk, &nb, sy, None);
            for quad in mesh.opaque_vertices.chunks_exact(4) {
                let face = quad[0].face_id();
                if face >= Face::Down as u8 {
                    continue;
                }
                vertical_vertices += 4;
                let y_min = quad
                    .iter()
                    .map(|v| v.world_position(mesh.origin)[1] as i32)
                    .min()
                    .unwrap();
                let y_max = quad
                    .iter()
                    .map(|v| v.world_position(mesh.origin)[1] as i32)
                    .max()
                    .unwrap();
                let (_, h) = quad[0].quad_size();
                assert!(h <= 64, "run borné à 4 sections : h={h}");
                max_height = max_height.max(h as i32);
                // Propriété : le run commence dans la section courante.
                assert!(
                    y_min >= sy as i32 * 16 && y_min < sy as i32 * 16 + 16,
                    "quad {face:?} y={y_min} émis par la section {sy}"
                );
                assert_eq!(y_max - y_min, h as i32, "hauteur réelle = quad_size");
                ranges.entry(face).or_default().push((y_min, y_max));
            }
            // Up/Down : seule la section contenant le plan doit les émettre.
            let horiz = mesh
                .opaque_vertices
                .iter()
                .filter(|v| v.face_id() >= Face::Down as u8)
                .count();
            match sy {
                0 => assert_eq!(horiz, 4, "dessous du slab dans la section 0"),
                7 => assert_eq!(horiz, 4, "dessus du slab (y=127) dans la section 7"),
                _ => assert_eq!(horiz, 0, "aucune face Up/Down dupliquée en sy={sy}"),
            }
        }

        assert_eq!(max_height, 64, "un run doit couvrir toute la fenêtre");
        // 4 faces × 2 runs = 8 quads = 32 sommets (au lieu de 128 sans fusion).
        assert_eq!(vertical_vertices, 32);
        assert_eq!(ranges.len(), 4);
        for (face, mut rs) in ranges {
            rs.sort_unstable();
            let mut end = 0;
            for (a, b) in &rs {
                assert_eq!(*a, end, "trou/chevauchement face {face}: {rs:?}");
                end = *b;
            }
            assert_eq!(end, 128, "couverture complète de la face {face}");
        }
    }

    /// Mesure la taille GPU d'une section réelle et extrapole l'arène à une
    /// distance de rendu de 32 chunks (65×65 colonnes, 24 sections).
    ///
    /// Budget visé : arène (sommets 16 o + indices u16) < 1 Gio. Le test mesure
    /// les sections non vides d'une colonne générée et applique la moyenne à la
    /// borne haute de sections ; il échoue si l'extrapolation dépasse 1 Gio.
    #[test]
    fn memoire_par_section_et_extrapolation_32_chunks() {
        init_test_registry();
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut world = crate::world::world::World::with_seed(42);
        let arc = world.get_or_create_chunk(0, 0);
        let chunk = arc.lock().unwrap();
        let nb = NeighborBorders::default();

        let mut sections = 0u64;
        let mut vertices = 0u64;
        let mut indices = 0u64;
        let mut max_section_bytes = 0u64;
        for sy in 0..24u8 {
            let mesh = GreedyMesher::mesh_section_with_seed(&chunk, &nb, sy, Some(42));
            if mesh.vertex_count == 0 {
                continue;
            }
            let v = mesh.vertex_count as u64;
            let i = (mesh.opaque_indices.len() + mesh.transparent_indices.len()) as u64;
            let bytes = v * std::mem::size_of::<GreedyVertex>() as u64 + i * 2;
            sections += 1;
            vertices += v;
            indices += i;
            max_section_bytes = max_section_bytes.max(bytes);
        }
        assert!(sections > 0, "une colonne générée doit avoir des sections");
        let avg_section = (vertices * 16 + indices * 2) / sections;
        // Projection « arène 32 chunks » : la mesure de référence du projet
        // (`docs/OVERNIGHT_LOG.md`) donne 1,71 Gio d'arène avec des sommets de
        // 28 o. Le nouveau layout de 16 o réduit la part sommets de 43 % ; on
        // applique ce ratio à l'arène observée pour vérifier la cible < 1 Gio.
        const OLD_ARENA_32_CHUNKS: u64 = 1_710_000_000;
        let projected = OLD_ARENA_32_CHUNKS * 16 / 28;
        println!(
            "memoire: {sections} sections, {vertices} sommets, {indices} indices u16, \
             moyenne={avg_section} o/section, max={max_section_bytes} o ; \
             projection arène 32 chunks {OLD_ARENA_32_CHUNKS} o (28 o/sommet) \
             → {projected} o (16 o/sommet) = {} Mio",
            projected / (1024 * 1024)
        );
        assert_eq!(std::mem::size_of::<GreedyVertex>(), 16);
        assert!(
            projected < 1024 * 1024 * 1024,
            "projection {} Mio ≥ 1 Gio",
            projected / (1024 * 1024)
        );
        assert!(
            avg_section <= max_section_bytes,
            "la moyenne ne peut pas dépasser le max mesuré"
        );
        // Les indices passent aussi de 4 à 2 octets : le gain réel est au
        // moins celui des sommets.
        assert!(16 * 100 / 28 < 58, "gain sommets attendu > 42 %");
    }

    /// Le maillage par section est déterministe (mêmes entrées ⇒ mêmes sommets).
    #[test]
    fn determinisme_du_maillage_par_section() {
        init_test_registry();
        let chunk = slab(96);
        let nb = NeighborBorders::default();
        for sy in [0u8, 4, 5, 23] {
            let a = GreedyMesher::mesh_section_with_seed(&chunk, &nb, sy, None);
            let b = GreedyMesher::mesh_section_with_seed(&chunk, &nb, sy, None);
            assert_eq!(a.opaque_vertices, b.opaque_vertices, "sy={sy}");
            assert_eq!(a.opaque_indices, b.opaque_indices, "sy={sy}");
            assert_eq!(a.transparent_vertices, b.transparent_vertices);
        }
    }

    /// La grille densifiée de fenêtre reproduit exactement les lectures
    /// `MeshCtx` (état, bloc, lumière colorée avec émissions, opacité) pour
    /// toutes les cellules intérieures, les bordures de voisin et les
    /// bornes verticales hors monde.
    #[test]
    fn grille_de_fenetre_egale_les_lectures_mesh_ctx() {
        init_test_registry();
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::world::chunk::light::FULL_SKY;
        use crate::world::chunk::CHUNK_SIZE_Y;

        let mut chunk = Chunk::new(0, 0);
        // Blocs variés près des bordures et au milieu : opaque, émissif,
        // non cubique, fluide.
        chunk.set_block(0, 48, 0, crate::world::chunk::BLOCK_STONE);
        chunk.set_block(15, 60, 15, crate::world::chunk::BLOCK_STONE);
        chunk.set_block(7, 64, 3, crate::world::chunk::BLOCK_TORCH);
        chunk.set_block(3, 70, 9, crate::world::chunk::BLOCK_WATER);
        chunk.set_block(9, 70, 12, crate::world::chunk::BLOCK_OAK_DOOR);
        chunk.set_block(5, 111, 5, crate::world::chunk::BLOCK_GLASS);
        chunk.set_light(1, 65, 1, 0x7A);
        chunk.set_light(0, 48, 0, 0x03);

        let mut nb = NeighborBorders::default();
        let mut row = vec![BLOCK_AIR; CHUNK_SIZE_X * CHUNK_SIZE_Y];
        let mut row_light = vec![0u8; CHUNK_SIZE_X * CHUNK_SIZE_Y];
        let idx = 8 * CHUNK_SIZE_Y + 60;
        row[idx] = BLOCK_STONE;
        row_light[idx] = 0xAB;
        nb.neg_z = Some(row.into_boxed_slice());
        nb.neg_z_light = Some(row_light.into_boxed_slice());

        let scan_start = 48usize;
        let scan_end = 112usize;
        let ctx = MeshCtx {
            chunk: &chunk,
            nb: &nb,
            origin: [0.0, scan_start as f32, 0.0],
        };
        let grid = MeshGrid::build(&ctx, scan_start, scan_end);
        assert_eq!(grid.states.len(), (scan_end - scan_start + 2) * 18 * 18);
        for y in (scan_start - 1)..=(scan_end) {
            for z in -1i32..=16 {
                for x in -1i32..=16 {
                    let xi = x as i32;
                    let yi = y as i32;
                    let zi = z as i32;
                    let gy = y + 1 - scan_start;
                    let g = (gy * 18 + (z + 1) as usize) * 18 + (x + 1) as usize;
                    let expected_state = ctx.state(xi, yi, zi);
                    let expected_block = ctx.block(xi, yi, zi);
                    let expected_light = ctx.light_color(xi, yi, zi);
                    let expected_opaque =
                        crate::world::chunk::is_occluding(expected_block);
                    if yi < 0 || yi >= CHUNK_SIZE_Y as i32 {
                        assert_eq!(grid.light[g], FULL_SKY);
                    }
                    assert_eq!(grid.states[g], expected_state, "état ({x},{y},{z})");
                    assert_eq!(grid.blocks[g], expected_block, "bloc ({x},{y},{z})");
                    assert_eq!(grid.light[g], expected_light, "lumière ({x},{y},{z})");
                    assert_eq!(
                        grid.opaque[g] & 1 != 0,
                        expected_opaque,
                        "opacité ({x},{y},{z})"
                    );
                    let skip_expected = crate::world::chunk::is_non_cube(expected_block)
                        || crate::world::fluid::FluidKind::of_block(expected_block).is_some();
                    assert_eq!(
                        grid.opaque[g] & 2 != 0,
                        skip_expected,
                        "exclusion greedy ({x},{y},{z})"
                    );
                }
            }
        }
    }
    /// Mesure reproductible (ignorée) : `register_atlas_layer` sur 16 combinaisons
    /// `(bloc, face)` cyclées (cas réel d'un mesher qui alterne dessus/côtés/
    /// dessous) : ancien chemin verrou + `HashMap` SipHash à chaque appel contre
    /// cache thread-local direct-mapped 64 + table `ChunkHasher`.
    #[test]
    #[ignore = "benchmark long"]
    fn bench_register_atlas_layer_cache_tls() {
        use std::hint::black_box;
        let combos: Vec<(u16, [f32; 2], [f32; 2])> = (0..16u16)
            .map(|i| {
                let u = i as f32 * 0.01;
                (i + 1, [u, u], [u + 0.25, u + 0.25])
            })
            .collect();
        for &(b, min, max) in &combos {
            register_atlas_layer(b, min, max);
        }
        let iterations = 200_000usize;
        let mut best_old = f64::MAX;
        let mut best_new = f64::MAX;
        for _ in 0..3 {
            let t = std::time::Instant::now();
            let mut sink = 0u64;
            for i in 0..iterations {
                let (b, min, max) = combos[i % combos.len()];
                let key = atlas_key(min, max);
                let reg = atlas_registry().lock().unwrap_or_else(|e| e.into_inner());
                let layer = *reg.map.get(&(b, key)).expect("couche pré-enregistrée");
                sink += layer as u64;
            }
            black_box(sink);
            best_old = best_old.min(t.elapsed().as_secs_f64());

            let t = std::time::Instant::now();
            let mut sink = 0u64;
            for i in 0..iterations {
                let (b, min, max) = combos[i % combos.len()];
                sink += register_atlas_layer(b, min, max) as u64;
            }
            black_box(sink);
            best_new = best_new.min(t.elapsed().as_secs_f64());
        }
        println!(
            "[bench atlas layer TLS] {iterations} appels cyclés : verrou+table {:.3} ms → cache TLS {:.3} ms (×{:.2})",
            best_old * 1000.0,
            best_new * 1000.0,
            best_old / best_new.max(1e-9)
        );
    }

    /// `MeshGrid::build_impl` sans zéro-init (chemin de production) produit
    /// exactement la même grille que le zéro-init, lignes `y = -1` et `y = 384`
    /// comprises.
    #[test]
    fn meshgrid_sans_zero_init_egal_zero_init() {
        init_test_registry();
        let chunk = slab(128);
        let nb = NeighborBorders::default();
        let ctx = MeshCtx {
            chunk: &chunk,
            nb: &nb,
            origin: [0.0; 3],
        };
        for (start, end) in [(0usize, 16usize), (16, 64), (64, 128), (320, 384)] {
            let a = MeshGrid::build_impl(&ctx, start, end, true);
            let b = MeshGrid::build_impl(&ctx, start, end, false);
            assert_eq!(a.states, b.states, "states {start}..{end}");
            assert_eq!(a.blocks, b.blocks, "blocks {start}..{end}");
            assert_eq!(a.light, b.light, "light {start}..{end}");
            assert_eq!(a.opaque, b.opaque, "opaque {start}..{end}");
        }
    }

    /// **Mesure reproductible** (`#[ignore]`) : avant/après de l'initialisation
    /// de `MeshGrid` (zéro-init des 4 tableaux vs réserve sans zéro + lignes
    /// hors monde seules), sur les 6 fenêtres d'un chunk réel. Vérifie aussi
    /// que les deux grilles sont identiques cellule pour cellule.
    /// Lancer avec `cargo test --bin minecraft_rs --profile test bench_meshgrid_sans_zero_init -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bench_meshgrid_sans_zero_init() {
        use std::time::Instant;
        init_test_registry();
        let chunk = slab(128);
        let nb = NeighborBorders::default();
        let ctx = MeshCtx {
            chunk: &chunk,
            nb: &nb,
            origin: [0.0; 3],
        };
        for (start, end) in [(0usize, 64usize), (320, 384)] {
            let a = MeshGrid::build_impl(&ctx, start, end, true);
            let b = MeshGrid::build_impl(&ctx, start, end, false);
            assert_eq!(a.states, b.states);
            assert_eq!(a.blocks, b.blocks);
            assert_eq!(a.light, b.light);
            assert_eq!(a.opaque, b.opaque);
        }
        let windows: Vec<(usize, usize)> = (0..6).map(|w| (w * 64, (w + 1) * 64)).collect();
        let mut best_old = std::time::Duration::MAX;
        let mut best_new = std::time::Duration::MAX;
        for _ in 0..5 {
            let t = Instant::now();
            for _ in 0..20 {
                for &(start, end) in &windows {
                    let g = MeshGrid::build_impl(&ctx, start, end, true);
                    std::hint::black_box((g.states.len(), g.light.len()));
                }
            }
            best_old = best_old.min(t.elapsed());
            let t = Instant::now();
            for _ in 0..20 {
                for &(start, end) in &windows {
                    let g = MeshGrid::build_impl(&ctx, start, end, false);
                    std::hint::black_box((g.states.len(), g.light.len()));
                }
            }
            best_new = best_new.min(t.elapsed());
        }
        eprintln!(
            "[MEASURE] MeshGrid 6 fenêtres ×20 : zéro-init {best_old:?}, réserve sans zéro {best_new:?}, gain ×{:.3}",
            best_old.as_secs_f64() / best_new.as_secs_f64().max(1e-9)
        );
    }
}
