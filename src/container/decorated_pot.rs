// container/decorated_pot.rs — Recette spéciale du pot décoré
// (`DecoratedPotRecipe`, Minecraft Java 1.20.1).
//
// Recette **3×3 uniquement** (`canCraftInDimensions(w, h)` : `w == 3 && h == 3`) :
// les quatre cases en croix (index 1, 3, 5, 7 de la grille, soit haut-milieu,
// milieu-gauche, milieu-droite, bas-milieu) doivent chacune contenir un item du
// tag `#minecraft:decorated_pot_ingredients` (brique ou fragment de poterie
// `#minecraft:decorated_pot_sherds`) ; les cinq autres cases (0, 2, 4, 6, 8)
// doivent être vides.
//
// Le résultat est un `decorated_pot` dont `BlockEntityTag.sherds` reçoit les
// quatre ingrédients dans l'ordre `Decorations(back, left, right, front)` =
// grille `(1, 3, 5, 7)` (`DecoratedPotBlockEntity.Decorations.save` écrit les
// clés de registre préfixées `minecraft:`). Le pot posé reprend ces sherds via
// `DecoratedPotBlockEntity.setFromItem` (câblé par `app::gameplay`).

use crate::inventory::ItemStack;
use crate::minecraft_data::ItemMeta;

/// Résultat de la recette spéciale : pile + métadonnées `sherds`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecoratedPotCraft {
    pub stack: ItemStack,
    pub meta: ItemMeta,
}

/// `DecoratedPotRecipe.matches` : renvoie `true` si la grille 3×3 correspond
/// (croix d'ingrédients `#decorated_pot_ingredients`, reste vide).
pub fn matches(cells: &[Option<ItemStack>; 9], dim: usize) -> bool {
    if dim != 3 {
        return false;
    }
    let Some(ingredients) = crate::minecraft_data::tag_items("decorated_pot_ingredients")
    else {
        return false;
    };
    for (i, cell) in cells.iter().enumerate() {
        let stack = cell.unwrap_or(ItemStack::EMPTY);
        if matches!(i, 1 | 3 | 5 | 7) {
            let Some(item_id) = crate::minecraft_data::stack_item_id(stack) else {
                return false;
            };
            if !ingredients.contains(&item_id) {
                return false;
            }
        } else if !stack.is_empty() {
            return false;
        }
    }
    true
}

/// `DecoratedPotRecipe.assemble` : pot décoré avec `sherds` dans l'ordre
/// `back, left, right, front` (cases 1, 3, 5, 7).
pub fn match_decorated_pot(
    cells: &[Option<ItemStack>; 9],
    dim: usize,
) -> Option<DecoratedPotCraft> {
    if !matches(cells, dim) {
        return None;
    }
    let item_id = crate::minecraft_data::item_id_by_name("decorated_pot")?;
    let item_id = u16::try_from(item_id).ok()?;
    let mut sherds = [String::new(), String::new(), String::new(), String::new()];
    for (slot, idx) in [1usize, 3, 5, 7].into_iter().enumerate() {
        let stack = cells[idx].unwrap_or(ItemStack::EMPTY);
        let id = crate::minecraft_data::stack_item_id(stack)?;
        let name = crate::minecraft_data::item_name_by_id(id)?;
        sherds[slot] = if name.contains(':') {
            name.to_string()
        } else {
            format!("minecraft:{name}")
        };
    }
    Some(DecoratedPotCraft {
        stack: ItemStack::new_item(item_id, 1),
        meta: ItemMeta {
            sherds: Some(sherds),
            ..ItemMeta::default()
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn item(name: &str) -> Option<ItemStack> {
        let id = crate::minecraft_data::item_id_by_name(name)? as u16;
        Some(ItemStack::new_item(id, 1))
    }

    fn grid(
        top: Option<ItemStack>,
        left: Option<ItemStack>,
        right: Option<ItemStack>,
        bottom: Option<ItemStack>,
    ) -> [Option<ItemStack>; 9] {
        let mut cells = [None; 9];
        cells[1] = top;
        cells[3] = left;
        cells[5] = right;
        cells[7] = bottom;
        cells
    }

    #[test]
    fn croix_de_sherds_et_briques_produit_un_pot_decore() {
        data();
        let cells = grid(
            item("heart_pottery_sherd"),
            item("brick"),
            item("skull_pottery_sherd"),
            item("brick"),
        );
        let craft = match_decorated_pot(&cells, 3).expect("pot décoré");
        assert_eq!(
            crate::minecraft_data::item_name_by_id(craft.stack.id as u32),
            Some("decorated_pot")
        );
        assert_eq!(craft.stack.count, 1);
        assert_eq!(
            craft.meta.sherds,
            Some([
                "minecraft:heart_pottery_sherd".to_string(),
                "minecraft:brick".to_string(),
                "minecraft:skull_pottery_sherd".to_string(),
                "minecraft:brick".to_string(),
            ]),
            "ordre back, left, right, front = cases 1, 3, 5, 7"
        );
    }

    #[test]
    fn refus_hors_3x3_case_occupee_ou_ingredient_invalide() {
        data();
        let valid = grid(
            item("heart_pottery_sherd"),
            item("brick"),
            item("brick"),
            item("brick"),
        );
        assert!(match_decorated_pot(&valid, 3).is_some());
        assert!(match_decorated_pot(&valid, 2).is_none(), "3×3 uniquement");

        let mut extra = valid;
        extra[4] = item("brick");
        assert!(match_decorated_pot(&extra, 3).is_none(), "centre non vide");

        let mut wrong = valid;
        wrong[1] = item("stick");
        assert!(match_decorated_pot(&wrong, 3).is_none(), "item hors tag");

        let mut empty = valid;
        empty[7] = None;
        assert!(match_decorated_pot(&empty, 3).is_none(), "croix incomplète");
    }
}
