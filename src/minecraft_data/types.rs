// minecraft_data/types.rs - Structures résolues exposées par le module de données.

#[derive(Debug, Clone, Default)]
pub struct BlockInfo {
    pub id: u16,
    pub name: String,
    pub display_name: String,
    pub hardness: f32,
    pub resistance: f32,
    pub diggable: bool,
    pub transparent: bool,
    pub emit_light: u32,
    pub filter_light: u32,
    pub stack_size: u32,
    pub material: String,
    /// Boîtes de collision par état (0..1), dans l'ordre des états.
    pub shapes: Vec<Vec<[f32; 6]>>,
}

/// Entrée de drop d'un bloc.
#[derive(Debug, Clone)]
pub struct DropEntry {
    pub item: String,
    pub chance: f32,
    pub min: u32,
    pub max: u32,
}

/// Une recette Prismarine compacte (result = (item_id, count)).
///
/// Registre **historique** chargé depuis `data/pc/1.20/recipes.json` (façonnées
/// et sans forme uniquement, sans tags). Le registre Vanilla complet — fonte,
/// grillage, fumage, feu de camp, taille de pierre, forge, tags — est exposé par
/// le module [`super::recipes`] (`match_crafting`, `smelting_result`…).
#[derive(Debug, Clone)]
pub enum Recipe {
    Shapeless {
        ingredients: Vec<u32>,
        result: (u32, u32),
    },
    Shaped {
        shape: Vec<Vec<u32>>,
        result: (u32, u32),
    },
}
