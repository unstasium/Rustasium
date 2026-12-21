// container/suspicious_stew.rs — Recette spéciale du ragoût suspect
// (`SuspiciousStewRecipe` + `SuspiciousEffectHolder`, Minecraft 1.20.1).
//
// La recette est sans forme : exactement un bol, un champignon brun, un
// champignon rouge et une petite fleur (`#minecraft:small_flowers`). La fleur
// choisit l'effet et sa durée (`FlowerBlock` :
// `MobEffect` + secondes × 20, sauf effet instantané où la valeur est déjà en
// ticks — dandelion/blue_orchid Saturation 7, wither_rose Wither 8 s, etc.).
// Le résultat est un `suspicious_stew` portant le tag `Effects`
// (`SuspiciousStewItem.saveMobEffect`).

use crate::inventory::ItemStack;
use crate::minecraft_data::{ItemMeta, StewEffect};

/// Résultat de la recette spéciale : pile + métadonnées `Effects`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StewCraft {
    pub stack: ItemStack,
    pub meta: ItemMeta,
}

/// Nom court d'une pile (item pur ou bloc).
fn stack_name(stack: ItemStack) -> &'static str {
    if stack.is_empty() {
        ""
    } else if stack.item {
        crate::minecraft_data::item_name_by_id(stack.id as u32).unwrap_or("")
    } else {
        crate::minecraft_data::block_name(stack.id)
    }
}

/// `SuspiciousEffectHolder.tryGet(item)` pour les petites fleurs Vanilla
/// (`Blocks.java` : `new FlowerBlock(effect, secondes, …)`).
/// Retourne `(EffectId, EffectDuration en ticks)`.
pub fn flower_stew_effect(name: &str) -> Option<(i32, i32)> {
    // Ids `MobEffects.java` : 23 saturation, 16 night_vision, 12
    // fire_resistance, 15 blindness, 18 weakness, 10 regeneration,
    // 8 jump_boost, 19 poison, 20 wither.
    match name {
        // InstantenousMobEffect : la valeur du constructeur est en ticks (7).
        "dandelion" | "blue_orchid" => Some((23, 7)),
        "poppy" | "torchflower" => Some((16, 5 * 20)),
        "allium" => Some((12, 4 * 20)),
        "azure_bluet" => Some((15, 8 * 20)),
        "red_tulip" | "orange_tulip" | "white_tulip" | "pink_tulip" => {
            Some((18, 9 * 20))
        }
        "oxeye_daisy" => Some((10, 8 * 20)),
        "cornflower" => Some((8, 6 * 20)),
        "lily_of_the_valley" => Some((19, 12 * 20)),
        "wither_rose" => Some((20, 8 * 20)),
        _ => None,
    }
}

/// `SuspiciousStewRecipe.matches` + `assemble` : bol + champignon brun +
/// champignon rouge + une petite fleur, sans doublon ni case en trop.
pub fn match_suspicious_stew(cells: &[Option<ItemStack>; 9]) -> Option<StewCraft> {
    let mut bowl = false;
    let mut brown = false;
    let mut red = false;
    let mut flower: Option<(i32, i32)> = None;
    let mut count = 0usize;
    for stack in cells.iter().flatten().copied() {
        if stack.is_empty() {
            continue;
        }
        count += 1;
        if count > 4 {
            return None;
        }
        match stack_name(stack) {
            "bowl" => {
                if bowl {
                    return None;
                }
                bowl = true;
            }
            "brown_mushroom" => {
                if brown {
                    return None;
                }
                brown = true;
            }
            "red_mushroom" => {
                if red {
                    return None;
                }
                red = true;
            }
            name => {
                if flower.is_some() {
                    return None;
                }
                flower = Some(flower_stew_effect(name)?);
            }
        }
    }
    if !(bowl && brown && red) {
        return None;
    }
    let (effect_id, duration) = flower?;
    let stew = crate::minecraft_data::item_id_by_name("suspicious_stew")
        .and_then(|id| u16::try_from(id).ok())?;
    Some(StewCraft {
        stack: ItemStack::new_item(stew, 1),
        meta: ItemMeta {
            stew_effects: vec![StewEffect {
                effect_id,
                duration,
            }],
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

    fn stack(name: &str) -> ItemStack {
        if let Some(id) = crate::minecraft_data::id_by_name(name) {
            ItemStack::new(id, 1)
        } else {
            let id = crate::minecraft_data::item_id_by_name(name).unwrap() as u16;
            ItemStack::new_item(id, 1)
        }
    }

    #[test]
    fn recette_ragoût_suspect_avec_fleurs_vanilla() {
        data();
        let mut cells: [Option<ItemStack>; 9] = [None; 9];
        cells[0] = Some(stack("bowl"));
        cells[1] = Some(stack("brown_mushroom"));
        cells[2] = Some(stack("red_mushroom"));
        cells[4] = Some(stack("poppy"));
        let craft = match_suspicious_stew(&cells).expect("ragoût au pavot");
        assert_eq!(
            crate::minecraft_data::item_name_by_id(craft.stack.id as u32),
            Some("suspicious_stew")
        );
        assert_eq!(
            craft.meta.stew_effects,
            vec![StewEffect {
                effect_id: 16,
                duration: 100,
            }],
            "pavot : Night Vision 5 s"
        );

        // Toutes les petites fleurs du tag et leurs durées Vanilla.
        let expected = [
            ("dandelion", 23, 7),
            ("blue_orchid", 23, 7),
            ("poppy", 16, 100),
            ("torchflower", 16, 100),
            ("allium", 12, 80),
            ("azure_bluet", 15, 160),
            ("red_tulip", 18, 180),
            ("orange_tulip", 18, 180),
            ("white_tulip", 18, 180),
            ("pink_tulip", 18, 180),
            ("oxeye_daisy", 10, 160),
            ("cornflower", 8, 120),
            ("lily_of_the_valley", 19, 240),
            ("wither_rose", 20, 160),
        ];
        for (flower, id, duration) in expected {
            assert_eq!(
                flower_stew_effect(flower),
                Some((id, duration)),
                "{flower}"
            );
        }

        // Doublons, case en trop ou fleur manquante refusés.
        let mut dup = cells;
        dup[4] = Some(stack("dandelion"));
        dup[5] = Some(stack("dandelion"));
        assert!(match_suspicious_stew(&dup).is_none());
        let mut missing = cells;
        missing[4] = None;
        assert!(match_suspicious_stew(&missing).is_none());
        let mut extra = cells;
        extra[5] = Some(stack("diamond"));
        assert!(match_suspicious_stew(&extra).is_none());
        let mut non_flower = cells;
        non_flower[4] = Some(stack("diamond"));
        assert!(match_suspicious_stew(&non_flower).is_none());
    }
}
