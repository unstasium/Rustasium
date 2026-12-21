// container/shield.rs - Décoration de bouclier (`ShieldDecorationRecipe`).
//
// Portage de `net.minecraft.world.item.crafting.ShieldDecorationRecipe`
// (1.20.1) : une recette **spéciale** (sans forme) qui combine exactement une
// bannière et un bouclier **non décoré**. Le résultat est une copie du
// bouclier qui reçoit le `BlockEntityTag` de la bannière (`Patterns`) avec
// `Base` = `DyeColor.getId()` de la couleur de la bannière.
//
//   · `matches` exige : une seule bannière, un seul bouclier, aucun autre
//     item, et `BlockItem.getBlockEntityData(bouclier) == null` ;
//   · `assemble` copie le bouclier (enchantements/nom/durabilité conservés)
//     puis écrit `BlockEntityTag.Patterns` + `Base` ;
//   · `canCraftInDimensions` : grille d'au moins 2 cases (2×2 ou 3×3).
//
// L'identité bannière/bouclier est résolue par nom d'item, comme le registre
// Prismarine (`*_banner`, `shield`).

use crate::inventory::ItemStack;
use crate::minecraft_data::ItemMeta;

/// Nom d'item d'une pile (`item.minecraft` pour les items purs, sinon bloc).
fn item_name(stack: ItemStack) -> &'static str {
    if stack.is_empty() {
        ""
    } else if stack.item {
        crate::minecraft_data::item_name_by_id(stack.id as u32).unwrap_or("")
    } else {
        crate::minecraft_data::block_name(stack.id)
    }
}

/// Vrai si la pile est une bannière (`BannerItem` : `*_banner`).
fn is_banner(stack: ItemStack) -> bool {
    let name = item_name(stack);
    name.ends_with("_banner") || name.ends_with("_wall_banner")
}

/// Vrai si la pile est un bouclier non décoré (`Items.SHIELD` et
/// `BlockItem.getBlockEntityData(stack) == null`). On considère qu'un
/// `BlockEntityTag` connu (`Base` ou `Patterns`) rend le bouclier décoré ;
/// les autres champs NBT de block entity ne sont pas modélisés.
fn is_plain_shield(stack: ItemStack, meta: Option<&ItemMeta>) -> bool {
    item_name(stack) == "shield"
        && meta.map_or(true, |m| m.patterns.is_empty() && m.shield_base.is_none())
}

/// Résultat de [`match_shield_decoration`] : pile (copie du bouclier) + NBT.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShieldDecorationResult {
    pub stack: ItemStack,
    pub meta: ItemMeta,
}

/// `ShieldDecorationRecipe.matches` + `assemble` : renvoie le bouclier décoré
/// si la grille contient exactement une bannière et un bouclier non décoré.
///
/// `metas[i]` est la métadonnée de `grid[i]` (bannière : `Patterns` à
/// recopier). Les cases hors grille sont vides (`None`).
pub fn match_shield_decoration(
    grid: &[Option<ItemStack>; 9],
    metas: &[Option<ItemMeta>; 9],
) -> Option<ShieldDecorationResult> {
    let mut banner: Option<(ItemStack, Option<ItemMeta>)> = None;
    let mut shield: Option<(ItemStack, Option<ItemMeta>)> = None;

    for i in 0..9 {
        let Some(stack) = grid[i] else { continue };
        if stack.is_empty() {
            continue;
        }
        let meta = metas[i].as_ref();
        if is_banner(stack) {
            if banner.is_some() {
                return None;
            }
            banner = Some((stack, meta.cloned()));
        } else if item_name(stack) == "shield" {
            if shield.is_some() || !is_plain_shield(stack, meta) {
                return None;
            }
            shield = Some((stack, meta.cloned()));
        } else {
            // Tout autre item invalide la recette (`return false`).
            return None;
        }
    }

    let (banner, banner_meta) = banner?;
    let (shield, shield_meta) = shield?;
    let base = crate::container::loom::banner_color(item_name(banner))?;

    // `assemble` : copie du bouclier, puis `Base` + `Patterns` de la bannière.
    let mut meta = shield_meta.unwrap_or_default();
    meta.patterns = banner_meta
        .map(|m| m.patterns)
        .unwrap_or_default();
    meta.shield_base = Some(base);
    Some(ShieldDecorationResult { stack: shield, meta })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::minecraft_data::BannerPatternInstance;

    fn item(name: &str) -> ItemStack {
        let id = crate::minecraft_data::item_id_by_name(name)
            .unwrap_or_else(|| panic!("item `{name}` absent"));
        ItemStack::new_item(id as u16, 1)
    }

    fn grid(stacks: &[(usize, ItemStack)]) -> [Option<ItemStack>; 9] {
        let mut grid = [None; 9];
        for (i, stack) in stacks {
            grid[*i] = Some(*stack);
        }
        grid
    }

    #[test]
    fn banniere_et_bouclier_produisent_un_bouclier_decore() {
        if !crate::minecraft_data::init() {
            return;
        }
        let banner = item("red_banner");
        let shield = item("shield");
        let meta = ItemMeta {
            patterns: vec![
                BannerPatternInstance::new("cre", 15),
                BannerPatternInstance::new("bo", 4),
            ],
            ..ItemMeta::default()
        };
        let mut metas = [const { None }; 9];
        metas[0] = Some(meta.clone());
        let result = match_shield_decoration(&grid(&[(0, banner), (4, shield)]), &metas)
            .expect("recette valide");
        assert_eq!(result.stack, shield);
        assert_eq!(result.meta.patterns, meta.patterns);
        assert_eq!(result.meta.shield_base, Some(14), "Base = rouge");
    }

    #[test]
    fn deux_bannieres_ou_deux_boucliers_sont_refuses() {
        if !crate::minecraft_data::init() {
            return;
        }
        let banner = item("red_banner");
        let shield = item("shield");
        assert!(match_shield_decoration(
            &grid(&[(0, banner), (1, banner), (4, shield)]),
            &[const { None }; 9]
        )
        .is_none());
        assert!(match_shield_decoration(
            &grid(&[(0, banner), (1, shield), (4, shield)]),
            &[const { None }; 9]
        )
        .is_none());
    }

    #[test]
    fn bouclier_deja_decore_est_refuse() {
        if !crate::minecraft_data::init() {
            return;
        }
        let banner = item("white_banner");
        // Un bouclier uni sans métadonnée passe ; un bouclier avec `Base` non.
        let shield = item("shield");
        let mut metas = [const { None }; 9];
        metas[1] = Some(ItemMeta {
            shield_base: Some(0),
            ..ItemMeta::default()
        });
        assert!(match_shield_decoration(&grid(&[(0, banner), (1, shield)]), &metas).is_none());
    }

    #[test]
    fn autre_item_est_refuse() {
        if !crate::minecraft_data::init() {
            return;
        }
        let banner = item("red_banner");
        let shield = item("shield");
        let dirt = item("dirt");
        assert!(match_shield_decoration(
            &grid(&[(0, banner), (1, shield), (2, dirt)]),
            &[const { None }; 9]
        )
        .is_none());
    }
}
