// registry.rs - Registre universel des blocs (IDs officiels Prismarine)
//
// Le moteur utilise désormais les **IDs officiels de bloc** (0..1002, index de
// `blocks.json`) au lieu d'IDs maison. Pour chaque ID on stocke :
//   - la classification de rendu (cube plein / modèle / air, opaque, transparent)
//   - la teinte biome par face (herbe/feuilles)
//   - la collision (déléguée à `minecraft_data`)
//
// La construction du rendu se fait au démarrage depuis les blockstates + modèles
// JSON extraits (assets/minecraft/blockstates + models).
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

/// Type de géométrie de rendu d'un bloc.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Air,
    /// Cube plein géré par le greedy meshing (textures top/side/bottom).
    Cube,
    /// Modèle JSON (escaliers, dalles, croix, clôtures…) maillé explicitement.
    Model,
}

#[derive(Debug, Clone)]
pub struct Render {
    pub kind: Kind,
    /// Cube plein (remplit toute la cellule) — utile pour l'AO et le culling.
    pub full_cube: bool,
    /// Opaque (occulte les faces voisines) — feuilles/verre = non opaque.
    pub opaque: bool,
    /// Rendu dans la passe transparente (eau, lave).
    pub transparent: bool,
    /// Teinte par face [top, side, bottom].
    pub tint: [[f32; 3]; 3],
    /// Nom de la texture d'atlas de la face du dessus (pour l'icône d'inventaire).
    pub icon: String,
}

static RENDER: OnceLock<HashMap<u16, Render>> = OnceLock::new();

/// Enregistre la classification de rendu (appelé une fois au démarrage).
pub fn set_registry(map: HashMap<u16, Render>) {
    let _ = RENDER.set(map);
}

/// true si le registre a été construit.
pub fn is_ready() -> bool {
    RENDER.get().is_some()
}

#[inline]
pub fn get(id: u16) -> Option<&'static Render> {
    RENDER.get()?.get(&id)
}

#[inline]
pub fn is_full_cube(id: u16) -> bool {
    get(id).map(|r| r.full_cube).unwrap_or(false)
}

#[inline]
pub fn has_model(id: u16) -> bool {
    matches!(get(id).map(|r| r.kind), Some(Kind::Model))
}

#[inline]
pub fn is_opaque(id: u16) -> bool {
    get(id).map(|r| r.opaque).unwrap_or(false)
}

#[inline]
pub fn is_transparent(id: u16) -> bool {
    get(id).map(|r| r.transparent).unwrap_or(false)
}

#[inline]
pub fn is_cutout(id: u16) -> bool {
    match get(id) {
        Some(r) => matches!(r.kind, Kind::Model) || !r.opaque,
        None => false,
    }
}

/// Teinte d'une face (0=top, 1=side, 2=bottom).
#[inline]
pub fn tint(id: u16, face_idx: usize) -> [f32; 3] {
    match get(id) {
        Some(r) => r.tint[face_idx.min(2)],
        None => [1.0, 1.0, 1.0],
    }
}

/// Nom de la texture d'icône (face du dessus) d'un bloc.
pub fn icon(id: u16) -> Option<&'static str> {
    get(id).map(|r| r.icon.as_str())
}

// ─────────────────────────── Couches de rendu ───────────────────────────────
//
// Port partiel de `ItemBlockRenderTypes` (1.20.1) : quatre couches Vanilla,
// avec les règles de nommage qui couvrent les blocs visibles. Les feuilles et
// `grass_block` sont `CutoutMipped` (mips), le verre/rails/portes/plantes sont
// `Cutout` (LOD 0), les fluides/glace/verre teinté/portails sont `Translucent`.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderLayer {
    /// `RenderType.solid` + `cutout_mipped` : pipeline opaque avec mips.
    Solid,
    /// `RenderType.cutout` : alpha discard **sans** mipmaps (LOD 0).
    Cutout,
    /// `RenderType.cutout_mipped` : alpha discard avec mips (même passe que Solid).
    CutoutMipped,
    /// `RenderType.translucent` : blending, passe triée.
    Translucent,
}


/// Couche Vanilla d'un bloc (cache par id).
pub fn block_layer(id: u16) -> RenderLayer {
    static CACHE: OnceLock<Mutex<HashMap<u16, RenderLayer>>> = OnceLock::new();
    if crate::minecraft_data::block_count() == 0 {
        return RenderLayer::Solid;
    }
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(map) = cache.lock() {
        if let Some(&layer) = map.get(&id) {
            return layer;
        }
    }
    let layer = layer_for_name(crate::minecraft_data::block_name(id));
    if let Ok(mut map) = cache.lock() {
        map.insert(id, layer);
    }
    layer
}

/// Couche d'un nom Prismarine (`ItemBlockRenderTypes` + suffixes).
pub fn layer_for_name(name: &str) -> RenderLayer {
    use RenderLayer::*;
    if name == "water" || name == "lava" {
        // Eau/lave : le moteur garde la lave en translucide (la passe fluides
        // existante la rend correctement) — écart Vanilla documenté.
        return Translucent;
    }
    match name {
        // Vanilla `translucent` (ItemBlockRenderTypes.java:273-311).
        "ice" | "tinted_glass" | "slime_block" | "honey_block" | "frosted_ice"
        | "bubble_column" | "nether_portal" | "end_portal" | "end_gateway" => Translucent,
        // Vanilla `cutoutMipped` (26-32).
        "grass_block" | "iron_bars" | "glass_pane" | "tripwire_hook" | "hopper" | "chain"
        | "mangrove_roots" => CutoutMipped,
        // Vanilla `cutout` (43-271) — cas explicites les plus courants.
        "glass" | "cobweb" | "spawner" | "beacon" | "ladder" | "vine" | "glow_lichen"
        | "lily_pad" | "nether_wart" | "brewing_stand" | "cocoa" | "flower_pot"
        | "comparator" | "repeater" | "redstone_wire" | "redstone_torch"
        | "redstone_wall_torch" | "torch" | "wall_torch" | "soul_torch"
        | "soul_wall_torch" | "fire" | "soul_fire" | "campfire" | "soul_campfire"
        | "cactus" | "sugar_cane"
        | "dead_bush" | "seagrass" | "tall_seagrass" | "grass" | "fern"
        | "tall_grass" | "large_fern" | "sunflower" | "lilac" | "rose_bush" | "peony"
        | "wheat" | "carrots" | "potatoes" | "beetroots" | "kelp" | "kelp_plant"
        | "sweet_berry_bush" | "cave_vines" | "cave_vines_plant" | "hanging_roots"
        | "moss_carpet" | "pink_petals" | "big_dripleaf" | "big_dripleaf_stem"
        | "small_dripleaf" | "sculk_vein" | "amethyst_cluster" | "small_amethyst_bud"
        | "medium_amethyst_bud" | "large_amethyst_bud" | "pointed_dripstone" => Cutout,
        n => {
            if n.ends_with("_stained_glass") || n.ends_with("_stained_glass_pane") {
                Translucent
            } else if n.ends_with("_leaves") {
                CutoutMipped
            } else if n.ends_with("_sapling")
                || n.ends_with("_door")
                || n.ends_with("_trapdoor")
                || n.ends_with("_bed")
                || n.ends_with("_rail")
                || n.ends_with("_torch")
                || n.starts_with("potted_")
                || n.contains("coral")
                || n.ends_with("_fungus")
                || n.ends_with("_roots")
                || n.ends_with("_sprouts")
                || n.ends_with("_vines")
                || n.ends_with("_flower")
                || n.ends_with("_tulip")
                || n.ends_with("_orchid")
                || n.ends_with("_bluet")
                || n.ends_with("_daisy")
                || n.ends_with("_bush")
                || n.ends_with("_propagule")
                || n.ends_with("_crop")
            {
                Cutout
            } else {
                Solid
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `ItemBlockRenderTypes.java:230-231` : les flammes du feu de camp sont
    /// un modèle `cutout` (les texels transparents doivent être jetés, sinon
    /// le plan de feu s'affiche comme un carré noir).
    #[test]
    fn campfire_uses_cutout_layer() {
        assert_eq!(layer_for_name("campfire"), RenderLayer::Cutout);
        assert_eq!(layer_for_name("soul_campfire"), RenderLayer::Cutout);
        assert_eq!(layer_for_name("fire"), RenderLayer::Cutout);
        assert_eq!(layer_for_name("magma"), RenderLayer::Solid);
    }
}
