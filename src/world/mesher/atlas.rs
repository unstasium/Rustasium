// world/mesher/atlas.rs - Atlas global des blocs et des textures nommées (UVs)
use crate::render::atlas_dynamic::{UvMap, UvRect};
use std::collections::HashMap;
use std::sync::OnceLock;

/// Mapping globale bloc -> UVs par face (top/side/bottom), rempli au démarrage
/// depuis l'atlas dynamique (vraies textures Minecraft).
pub struct BlockAtlas {
    /// block_id -> [top, side, bottom]
    pub faces: HashMap<u16, [UvRect; 3]>,
}

static GLOBAL_BLOCK_ATLAS: OnceLock<BlockAtlas> = OnceLock::new();

/// Table dense `block_id -> [top, side, bottom]` construite en même temps que
/// l'atlas : le mesher interroge les UV une fois par quad, un accès direct
/// remplace le hachage `HashMap` (SipHash) sur ce chemin chaud.
static GLOBAL_BLOCK_FACES: OnceLock<Vec<[Option<UvRect>; 3]>> = OnceLock::new();

/// Définit l'atlas global des blocs (appelé une fois après le chargement des textures)
pub fn set_block_atlas(atlas: BlockAtlas) {
    let max_id = atlas.faces.keys().copied().max();
    let dense = match max_id {
        Some(max) => {
            let mut table = vec![[None; 3]; max as usize + 1];
            for (&id, arr) in &atlas.faces {
                table[id as usize] = [Some(arr[0]), Some(arr[1]), Some(arr[2])];
            }
            table
        }
        None => Vec::new(),
    };
    let _ = GLOBAL_BLOCK_FACES.set(dense);
    let _ = GLOBAL_BLOCK_ATLAS.set(atlas);
}

/// Récupère les UVs d'un bloc pour une face ("top"/"side"/"bottom")
pub fn block_atlas_uv(block_id: u16, face_name: &str) -> Option<UvRect> {
    let idx = match face_name {
        "top" => 0,
        "bottom" => 2,
        _ => 1,
    };
    if let Some(dense) = GLOBAL_BLOCK_FACES.get() {
        return dense.get(block_id as usize).and_then(|faces| faces[idx]);
    }
    let atlas = GLOBAL_BLOCK_ATLAS.get()?;
    let arr = atlas.faces.get(&block_id)?;
    Some(arr[idx])
}

/// Atlas de textures indexé par nom (utilisé par le parseur de modèles JSON).
static GLOBAL_TEXTURES: OnceLock<UvMap> = OnceLock::new();

/// Définit l'atlas de textures global (nom -> UVs), appelé au démarrage.
pub fn set_texture_atlas(map: UvMap) {
    let _ = GLOBAL_TEXTURES.set(map);
}

/// Récupère les UVs d'une texture par son nom d'atlas.
pub fn texture_uv(name: &str) -> Option<UvRect> {
    GLOBAL_TEXTURES.get()?.get(name).copied()
}

/// Vrai si l'atlas de textures nommées est installé (les caches qui dépendent
/// de ses UV ne mémorisent un résultat que dans ce cas : un `None` obtenu
/// avant l'installation ne doit pas rester figé).
#[inline]
pub(crate) fn texture_atlas_ready() -> bool {
    GLOBAL_TEXTURES.get().is_some()
}
