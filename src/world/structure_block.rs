// world/structure_block.rs - Blocs de structure (structure_block, jigsaw, structure_void)
//
// Portage Vanilla 1.20.1 :
//   - StructureBlock : sauvegarde/charge des structures (modes SAVE/LOAD/DATA/CORNER)
//   - JigsawBlock : génération de structures par pièces (villages, bastions, etc.)
//   - StructureVoid : bloc invisible qui ne génère rien (pour les structures)
//
// **Legacy / obsolète (documentation seulement)** : ce module expose les
// structures `StructureBlockData`/`JigsawBlockData` et le registre
// `World::structure_blocks` d'origine, conservés pour compatibilité de
// l'API et des sauvegardes. Le runtime effectif vit ailleurs :
//   - état et écran des blocs de structure :
//     `world::block_entity::structure` + `ui::screens::structure` ;
//   - état, écran et génération des blocs jigsaw :
//     `world::block_entity::jigsaw`, `ui::screens::jigsaw`,
//     `App::generate_jigsaw_from_block` et
//     `world::gen::structure::runtime::generate_jigsaw_in_world` ;
//   - placement des templates (blocs/entités/block entities) :
//     `world::gen::structure::template`.
// Aucun de ces chemins ne lit `StructureBlockRegistry::jigsaw_blocks` :
// `JigsawBlockData` (priority/selection non portées par
// `JigsawBlockEntity` 1.20.1) est conservé pour d'éventuels outils externes.

use crate::world::tick::Pos;
use crate::world::world::World;
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StructureMode {
    Save,
    Load,
    Corner,
    Data,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StructureBlockData {
    pub mode: StructureMode,
    pub name: String, // nom de la structure (ex: "village/plains/houses")
    pub author: String,
    pub metadata: String,
    pub pos: Pos,              // position relative du coin
    pub size: (u32, u32, u32), // taille de la structure
    pub rotation: u8,          // 0=none, 1=90, 2=180, 3=270
    pub mirror: u8,            // 0=none, 1=left_right, 2=front_back
    pub ignore_entities: bool,
    pub show_air: bool,
    pub show_bounding_box: bool,
    pub integrity: f32, // 0.0..1.0
    pub seed: u64,
}

impl Default for StructureBlockData {
    fn default() -> Self {
        Self {
            mode: StructureMode::Data,
            name: String::new(),
            author: String::new(),
            metadata: String::new(),
            pos: (0, 1, 0),
            size: (0, 0, 0),
            rotation: 0,
            mirror: 0,
            ignore_entities: false,
            show_air: false,
            show_bounding_box: false,
            integrity: 1.0,
            seed: 0,
        }
    }
}

/// Jigsaw Block - pour la génération de structures par pièces (villages, etc.)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JigsawBlockData {
    pub name: String,            // nom de la structure cible (pool)
    pub target: String,          // nom du pool cible (ex: "village/plains/houses")
    pub pool: String,            // pool de jigsaw (tags)
    pub final_state: String,     // état final après génération ("minecraft:air")
    pub joint_type: String,      // "rollable" | "aligned"
    pub placement_priority: i32, // priorité de placement
    pub selection_priority: i32, // priorité de sélection
}

impl Default for JigsawBlockData {
    fn default() -> Self {
        Self {
            name: String::new(),
            target: String::new(),
            pool: String::new(),
            final_state: "minecraft:air".to_string(),
            joint_type: "rollable".to_string(),
            placement_priority: 0,
            selection_priority: 0,
        }
    }
}

/// Registre des blocs de structure dans le monde
pub struct StructureBlockRegistry {
    pub structure_blocks: HashMap<Pos, StructureBlockData>,
    pub jigsaw_blocks: HashMap<Pos, JigsawBlockData>,
}

impl Default for StructureBlockRegistry {
    fn default() -> Self {
        Self {
            structure_blocks: HashMap::new(),
            jigsaw_blocks: HashMap::new(),
        }
    }
}

impl StructureBlockRegistry {
    pub fn set_structure_block(&mut self, pos: Pos, data: StructureBlockData) {
        self.structure_blocks.insert(pos, data);
    }

    pub fn get_structure_block(&self, pos: &Pos) -> Option<&StructureBlockData> {
        self.structure_blocks.get(pos)
    }

    pub fn set_jigsaw_block(&mut self, pos: Pos, data: JigsawBlockData) {
        self.jigsaw_blocks.insert(pos, data);
    }

    pub fn get_jigsaw_block(&self, pos: &Pos) -> Option<&JigsawBlockData> {
        self.jigsaw_blocks.get(pos)
    }

    pub fn remove(&mut self, pos: &Pos) {
        self.structure_blocks.remove(pos);
        self.jigsaw_blocks.remove(pos);
    }
}

impl World {
    pub fn init_structure_blocks(&mut self) {
        // Le registre est initialisé par défaut
    }
}
