// world/mesher/atlas.rs - Atlas global des blocs et des textures nommées (UVs)
use crate::render::atlas_dynamic::UvRect;
use std::collections::HashMap;
use std::sync::OnceLock;

/// Mapping globale bloc -> UVs par face (top/side/bottom), rempli au démarrage
/// depuis l'atlas dynamique (vraies textures Minecraft).
pub struct BlockAtlas {
    /// block_id -> [top, side, bottom]
    pub faces: HashMap<u16, [UvRect; 3]>,
}

static GLOBAL_BLOCK_ATLAS: OnceLock<BlockAtlas> = OnceLock::new();

/// Définit l'atlas global des blocs (appelé une fois après le chargement des textures)
pub fn set_block_atlas(atlas: BlockAtlas) {
    let _ = GLOBAL_BLOCK_ATLAS.set(atlas);
}

/// Récupère les UVs d'un bloc pour une face ("top"/"side"/"bottom")
pub fn block_atlas_uv(block_id: u16, face_name: &str) -> Option<UvRect> {
    let atlas = GLOBAL_BLOCK_ATLAS.get()?;
    let arr = atlas.faces.get(&block_id)?;
    let idx = match face_name {
        "top" => 0,
        "bottom" => 2,
        _ => 1,
    };
    Some(arr[idx])
}

/// Atlas de textures indexé par nom (utilisé par le parseur de modèles JSON).
static GLOBAL_TEXTURES: OnceLock<HashMap<String, UvRect>> = OnceLock::new();

/// Définit l'atlas de textures global (nom -> UVs), appelé au démarrage.
pub fn set_texture_atlas(map: HashMap<String, UvRect>) {
    let _ = GLOBAL_TEXTURES.set(map);
}

/// Récupère les UVs d'une texture par son nom d'atlas.
pub fn texture_uv(name: &str) -> Option<UvRect> {
    GLOBAL_TEXTURES.get()?.get(name).copied()
}
