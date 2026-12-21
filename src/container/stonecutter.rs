// container/stonecutter.rs - Logique pure du tailleur de pierre.
//
// Portage simplifié de `StonecutterMenu` (Minecraft Java 1.20.1) :
//   · un emplacement d'entrée ;
//   · une liste de recettes de taille de pierre correspondant à l'entrée
//     (`RecipeType.STONECUTTING`), issue du registre Vanilla ;
//   · une recette sélectionnée et un résultat ;
//   · chaque fabrication consomme un seul item d'entrée.
//
// Aucune UI : la liste est fournie par `minecraft_data::stonecutting_result`
// dans l'ordre déterministe du registre (`source` alphabétique).

use crate::inventory::ItemStack;
use crate::minecraft_data::stonecutting_result;

/// État complet d'un tailleur de pierre.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StonecutterState {
    /// Item placé dans l'emplacement d'entrée.
    pub input: ItemStack,
    /// Sorties possibles pour `input`, dans l'ordre du registre.
    pub recipes: Vec<ItemStack>,
    /// Index de la recette sélectionnée.
    pub selected: usize,
}

impl Default for StonecutterState {
    fn default() -> Self {
        Self::new()
    }
}

impl StonecutterState {
    /// Tailleur vide.
    pub fn new() -> Self {
        Self {
            input: ItemStack::EMPTY,
            recipes: Vec::new(),
            selected: 0,
        }
    }

    /// Tailleur avec une entrée et sa liste de recettes.
    pub fn with_input(input: ItemStack) -> Self {
        let mut state = Self::new();
        state.set_input(input);
        state
    }

    /// Change l'entrée et recalcule la liste ; la sélection revient à 0.
    pub fn set_input(&mut self, input: ItemStack) {
        self.input = input;
        self.refresh();
    }

    /// Recalcule la liste de recettes pour l'entrée courante.
    pub fn refresh(&mut self) {
        self.recipes = recipes_for(self.input);
        if self.selected >= self.recipes.len() {
            self.selected = 0;
        }
    }

    /// Nombre de recettes disponibles.
    pub fn recipe_count(&self) -> usize {
        self.recipes.len()
    }

    /// Sélectionne la recette `index` ; `false` si l'index est hors bornes.
    pub fn select(&mut self, index: usize) -> bool {
        if index < self.recipes.len() {
            self.selected = index;
            true
        } else {
            false
        }
    }

    /// Pile de résultat de la recette sélectionnée, sans consommation.
    pub fn result(&self) -> Option<ItemStack> {
        self.recipes.get(self.selected).copied()
    }

    /// Vrai si une entrée et une recette sélectionnée sont présentes.
    pub fn can_craft(&self) -> bool {
        !self.input.is_empty() && self.result().is_some()
    }

    /// Fabrique la recette sélectionnée.
    ///
    /// Consomme un item d'entrée ; si l'entrée est vidée, la liste de recettes
    /// est également vidée. Retourne le résultat produit.
    pub fn craft(&mut self) -> Option<ItemStack> {
        if !self.can_craft() {
            return None;
        }
        let result = self.result()?;
        self.input.count -= 1;
        if self.input.count == 0 {
            self.input = ItemStack::EMPTY;
            self.recipes.clear();
            self.selected = 0;
        }
        Some(result)
    }
}

/// Toutes les sorties de la taille de pierre pour `input`.
pub fn recipes_for(input: ItemStack) -> Vec<ItemStack> {
    if input.is_empty() {
        Vec::new()
    } else {
        stonecutting_result(input).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> bool {
        crate::minecraft_data::init()
    }

    fn item(name: &str, count: u8) -> ItemStack {
        crate::minecraft_data::item_id_by_name(name)
            .and_then(|id| u16::try_from(id).ok())
            .map(|id| ItemStack::new_item(id, count))
            .unwrap_or(ItemStack::EMPTY)
    }

    fn name_of(stack: ItemStack) -> Option<&'static str> {
        if stack.item {
            crate::minecraft_data::item_name_by_id(stack.id as u32)
        } else {
            Some(crate::minecraft_data::block_name(stack.id))
        }
    }

    #[test]
    fn stone_lists_its_stonecutting_recipes() {
        if !data() {
            return;
        }
        let state = StonecutterState::with_input(item("stone", 1));
        assert!(state.recipe_count() > 0);
        assert!(state
            .recipes
            .iter()
            .any(|r| name_of(*r) == Some("stone_slab")));
        assert!(state
            .recipes
            .iter()
            .any(|r| name_of(*r) == Some("stone_stairs")));
    }

    #[test]
    fn selecting_a_recipe_changes_the_result() {
        if !data() {
            return;
        }
        let mut state = StonecutterState::with_input(item("stone", 1));
        let slab = state
            .recipes
            .iter()
            .position(|r| name_of(*r) == Some("stone_slab"))
            .expect("dalle");
        assert!(state.select(slab));
        assert_eq!(name_of(state.result().unwrap()), Some("stone_slab"));
        assert_eq!(state.result().unwrap().count, 2, "dalle : 2 par pierre");

        let stairs = state
            .recipes
            .iter()
            .position(|r| name_of(*r) == Some("stone_stairs"))
            .expect("escaliers");
        assert!(state.select(stairs));
        assert_eq!(name_of(state.result().unwrap()), Some("stone_stairs"));
        assert!(!state.select(usize::MAX), "index invalide refusé");
    }

    #[test]
    fn craft_consumes_one_input_and_clears_when_empty() {
        if !data() {
            return;
        }
        let mut state = StonecutterState::with_input(item("stone", 2));
        let slab = state
            .recipes
            .iter()
            .position(|r| name_of(*r) == Some("stone_slab"))
            .expect("dalle");
        assert!(state.select(slab));
        let result = state.craft().expect("fabrication");
        assert_eq!(name_of(result), Some("stone_slab"));
        assert_eq!(state.input.count, 1);
        assert_eq!(state.recipe_count(), 7);

        assert!(state.craft().is_some());
        assert!(state.input.is_empty());
        assert!(state.recipes.is_empty());
        assert_eq!(state.result(), None);
        assert!(!state.can_craft());
        assert_eq!(state.craft(), None);
    }

    #[test]
    fn invalid_input_has_no_recipes() {
        if !data() {
            return;
        }
        let state = StonecutterState::with_input(item("diamond_sword", 1));
        assert!(state.recipes.is_empty());
        assert_eq!(state.result(), None);
        let empty = StonecutterState::with_input(ItemStack::EMPTY);
        assert!(empty.recipes.is_empty());
    }
}
