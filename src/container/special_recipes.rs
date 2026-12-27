// container/special_recipes.rs — Recettes spéciales d'artisanat Vanilla
// (`CustomRecipe`, Minecraft Java 1.20.1).
//
// Portage fidèle des recettes spéciales enregistrées dans
// `RecipeManager`/`RecipeSerializer` (1.20.1), hors bouclier, ragoût suspect
// et pot décoré qui ont déjà leurs modules dédiés :
//   · `ArmorDyeRecipe` (`DyeableLeatherItem.dyeArmor`) ;
//   · `BannerDuplicateRecipe` (copie une bannière à motifs, bannière unie
//     consommée, la bannière à motifs reste dans la grille) ;
//   · `BookCloningRecipe` (1 livre écrit + N livres vierges → N copies,
//     génération + 1, le livre écrit reste dans la grille) ;
//   · `FireworkRocketRecipe` (`Fireworks.Flight` = poudre, explosions des
//     étoiles dans l'ordre de la grille, résultat ×3) ;
//   · `FireworkStarRecipe` (forme + traînée + scintillement + teintures) ;
//   · `FireworkStarFadeRecipe` (étoile + teintures → `FadeColors`) ;
//   · `MapCloningRecipe` (carte remplie + N cartes vierges → N + 1 copies) ;
//   · `MapExtendingRecipe` (couronne de 8 papiers autour d'une carte remplie,
//     échelle < 4 et carte non d'exploration → `map_scale_direction = 1`) ;
//   · `RepairItemRecipe` (deux outils/armures identiques non empilés →
//     durabilité `a + b + 5 %`, seules les malédictions sont conservées) ;
//   · `ShulkerBoxColoring` (boîte de shulker + teinture → boîte colorée,
//     tag recopié) ;
//   · `TippedArrowRecipe` (8 flèches autour d'une potion persistante →
//     8 flèches imprégnées : `Potion` + `CustomPotionEffects`).
//
// Les recettes sont testées dans l'ordre de `RecipeManager` (toutes ont une
// grille disjointe, l'ordre n'a donc pas d'ambiguïté) et ne s'appliquent que si
// `canCraftInDimensions` est respecté pour `dim × dim` (2×2 ou 3×3).
//
// Écarts documentés :
//   · `ItemStack.getTag` est modélisé par `ItemMeta` (champs connus) : les
//     tags bruts inconnus d'une pile ne sont pas recopiés par ces recettes
//     (même limite que les autres recettes spéciales du moteur) ;
//   · `ResultSlot.onTake` ajoute un reste non empilable à l'inventaire du
//     joueur : `Container::consume_craft_ingredients` le fait via l'inventaire,
//     et un inventaire plein perdrait ce reste (aucune chute au sol depuis ce
//     module pur).

use crate::container::loom::{banner_color, dye_color, dye_name};
use crate::inventory::ItemStack;
use crate::minecraft_data::{
    FireworkExplosion, FireworkShape, Fireworks, ItemMeta,
};

/// Résultat d'une recette spéciale : pile, NBT du résultat, restes rendus dans
/// la grille (`getRemainingItems`) et identifiant de la recette Vanilla
/// (`<id>.json`, pour `RecipeCraftedTrigger`).
#[derive(Debug, Clone, PartialEq)]
pub struct SpecialCraft {
    pub stack: ItemStack,
    pub meta: Option<ItemMeta>,
    /// `(case de grille, pile restante, NBT restant)` — `ResultSlot.onTake`.
    pub remaining: Vec<(usize, ItemStack, Option<ItemMeta>)>,
    /// Fichier Vanilla d'origine (`minecraft:repair_item.json`…).
    pub source: &'static str,
}

/// `Item.Properties.craftRemainder(...)` (1.20.1, `Items.java`) : objet rendu
/// dans la case après consommation d'un ingrédient de recette ordinaire.
/// Seuls cinq items Vanilla en portent un : les seaux d'eau/de lave/lait →
/// seau vide, la bouteille de miel et le souffle du dragon → bouteille vide.
pub fn crafting_remainder(stack: ItemStack) -> Option<ItemStack> {
    let name = stack_name(stack)?;
    let remainder = match name {
        "water_bucket" | "lava_bucket" | "milk_bucket" => "bucket",
        "honey_bottle" | "dragon_breath" => "glass_bottle",
        _ => return None,
    };
    item_stack(remainder, 1)
}

/// Nom court d'une pile (item pur ou bloc), ou `None` si vide/inconnu.
pub fn stack_name(stack: ItemStack) -> Option<&'static str> {
    if stack.is_empty() {
        return None;
    }
    if stack.item {
        crate::minecraft_data::item_name_by_id(stack.id as u32)
    } else {
        let name = crate::minecraft_data::block_name(stack.id);
        (!name.is_empty()).then_some(name)
    }
}

fn item_stack(name: &str, count: u8) -> Option<ItemStack> {
    let id = crate::minecraft_data::item_id_u16(name)?;
    Some(ItemStack::new_item(id, count))
}

/// `DyeColor.getTextureDiffuseColors` (hex 0xRRGGBB de `DyeColor.java`) :
/// table exacte des 16 teintures, utilisée par `dyeArmor` (division flottante
/// comme Java) et `FireworkStarRecipe`.
const DYE_DIFFUSE_HEX: [u32; 16] = [
    0xF9FFFE, 0xF9801D, 0xC74EBD, 0x3AB3DA, 0xFED83D, 0x80C71F, 0xF38BAA,
    0x474F52, 0x9D9D97, 0x169C9C, 0x8932B8, 0x3C44AA, 0x835432, 0x5E7C16,
    0xB02E26, 0x1D1D21,
];

/// `DyeColor.getFireworkColor` (champ `fireworkColor` de `DyeColor.java`).
const DYE_FIREWORK_COLOR: [i32; 16] = [
    15790320, 15435844, 12801229, 6719955, 14602026, 4312372, 14188952,
    4408131, 11250603, 2651799, 8073150, 2437522, 5320730, 3887386,
    11743532, 1973019,
];

/// `DyeColor.getTextureDiffuseColors()` → composantes `(int)(f × 255)` comme
/// `DyeableLeatherItem.dyeArmor` (troncature flottante exacte).
fn dye_diffuse_bytes(color: u8) -> [i32; 3] {
    let hex = DYE_DIFFUSE_HEX
        .get(usize::from(color))
        .copied()
        .unwrap_or(DYE_DIFFUSE_HEX[0]);
    let f = |shift: u32| -> i32 {
        let c = ((hex >> shift) & 0xFF) as f32 / 255.0;
        (c * 255.0) as i32
    };
    [f(16), f(8), f(0)]
}

/// `Items.*` : pièce d'armure en cuir teignable (`DyeableArmorItem` +
/// `DyeableHorseArmorItem`).
fn is_dyeable_leather(name: &str) -> bool {
    matches!(
        name,
        "leather_helmet"
            | "leather_chestplate"
            | "leather_leggings"
            | "leather_boots"
            | "leather_horse_armor"
    )
}

fn is_dye(name: &str) -> bool {
    dye_color(name).is_some()
}

fn is_banner_item(name: &str) -> bool {
    name.ends_with("_banner")
}

/// `ArmorDyeRecipe` + `DyeableLeatherItem.dyeArmor`.
fn armor_dye(
    cells: &[Option<ItemStack>; 9],
    metas: &[Option<ItemMeta>; 9],
) -> Option<SpecialCraft> {
    let mut armor: Option<(ItemStack, Option<ItemMeta>)> = None;
    let mut dyes: Vec<u8> = Vec::new();
    for i in 0..9 {
        let Some(stack) = cells[i] else { continue };
        if stack.is_empty() {
            continue;
        }
        let name = stack_name(stack)?;
        if is_dyeable_leather(name) {
            if armor.is_some() {
                return None;
            }
            armor = Some((stack, metas[i].clone()));
        } else if let Some(color) = dye_color(name) {
            dyes.push(color);
        } else {
            return None;
        }
    }
    let (armor_stack, armor_meta) = armor?;
    if dyes.is_empty() {
        return None;
    }
    // `DyeableLeatherItem.dyeArmor` : couleur existante (si `display.color`),
    // puis chaque teinture ; moyenne pondérée par le canal max.
    let mut aint = [0i32; 3];
    let mut i = 0i32;
    let mut j = 0i32;
    let mut meta = armor_meta.clone().unwrap_or_default();
    if let Some(k) = meta.display_color {
        let f = [
            ((k >> 16) & 255) as f32 / 255.0,
            ((k >> 8) & 255) as f32 / 255.0,
            (k & 255) as f32 / 255.0,
        ];
        i += (f[0].max(f[1]).max(f[2]) * 255.0) as i32;
        aint[0] += (f[0] * 255.0) as i32;
        aint[1] += (f[1] * 255.0) as i32;
        aint[2] += (f[2] * 255.0) as i32;
        j += 1;
    }
    for color in dyes {
        let rgb = dye_diffuse_bytes(color);
        i += rgb[0].max(rgb[1]).max(rgb[2]);
        aint[0] += rgb[0];
        aint[1] += rgb[1];
        aint[2] += rgb[2];
        j += 1;
    }
    let mut j1 = aint[0] / j;
    let mut k1 = aint[1] / j;
    let mut l1 = aint[2] / j;
    let f3 = i as f32 / j as f32;
    let f4 = j1.max(k1).max(l1) as f32;
    j1 = (j1 as f32 * f3 / f4) as i32;
    k1 = (k1 as f32 * f3 / f4) as i32;
    l1 = (l1 as f32 * f3 / f4) as i32;
    let j2 = ((j1 << 8) + k1) << 8;
    meta.display_color = Some(j2 + l1);
    let stack = ItemStack {
        count: 1,
        ..armor_stack
    };
    Some(SpecialCraft {
        stack,
        meta: Some(meta),
        remaining: Vec::new(),
        source: "minecraft:armor_dye.json",
    })
}

/// `BannerDuplicateRecipe` (2×2 ou 3×3).
fn banner_duplicate(
    cells: &[Option<ItemStack>; 9],
    metas: &[Option<ItemMeta>; 9],
) -> Option<SpecialCraft> {
    let mut base_color: Option<u8> = None;
    let mut patterned: Option<(usize, ItemStack, Option<ItemMeta>)> = None;
    let mut blank = false;
    for i in 0..9 {
        let Some(stack) = cells[i] else { continue };
        if stack.is_empty() {
            continue;
        }
        let name = stack_name(stack)?;
        if !is_banner_item(name) {
            return None;
        }
        let color = banner_color(name)?;
        match base_color {
            None => base_color = Some(color),
            Some(c) if c != color => return None,
            _ => {}
        }
        let patterns = metas[i].as_ref().map_or(0, |m| m.patterns.len());
        if patterns > 6 {
            return None;
        }
        if patterns > 0 {
            if patterned.is_some() {
                return None;
            }
            patterned = Some((i, stack, metas[i].clone()));
        } else {
            if blank {
                return None;
            }
            blank = true;
        }
    }
    let (idx, stack, meta) = patterned?;
    if !blank {
        return None;
    }
    let result_stack = ItemStack {
        count: 1,
        ..stack
    };
    Some(SpecialCraft {
        stack: result_stack,
        meta: meta.clone(),
        remaining: vec![(idx, result_stack, meta)],
        source: "minecraft:banner_duplicate.json",
    })
}

/// `BookCloningRecipe` (établi 3×3 uniquement).
fn book_cloning(
    cells: &[Option<ItemStack>; 9],
    metas: &[Option<ItemMeta>; 9],
    dim: usize,
) -> Option<SpecialCraft> {
    if dim < 3 {
        return None;
    }
    let mut written: Option<(usize, ItemStack, Option<ItemMeta>)> = None;
    let mut writables = 0usize;
    for i in 0..9 {
        let Some(stack) = cells[i] else { continue };
        if stack.is_empty() {
            continue;
        }
        match stack_name(stack)? {
            "written_book" => {
                if written.is_some() {
                    return None;
                }
                written = Some((i, stack, metas[i].clone()));
            }
            "writable_book" => writables += 1,
            _ => return None,
        }
    }
    let (idx, stack, meta) = written?;
    if writables == 0 {
        return None;
    }
    let src = meta.clone().unwrap_or_default();
    // `itemstack.hasTag()` + `WrittenBookItem.getGeneration(stack) < 2`.
    if src.is_empty() || src.book_generation >= 2 {
        return None;
    }
    let mut out_meta = src.clone();
    out_meta.book_generation = src.book_generation + 1;
    let out_stack = item_stack("written_book", writables as u8)?;
    let remaining_stack = ItemStack {
        count: 1,
        ..stack
    };
    Some(SpecialCraft {
        stack: out_stack,
        meta: Some(out_meta),
        remaining: vec![(idx, remaining_stack, meta)],
        source: "minecraft:book_cloning.json",
    })
}

/// `FireworkRocketRecipe`.
fn firework_rocket(
    cells: &[Option<ItemStack>; 9],
    metas: &[Option<ItemMeta>; 9],
) -> Option<SpecialCraft> {
    let mut paper = false;
    let mut gunpowder = 0u8;
    let mut explosions: Vec<FireworkExplosion> = Vec::new();
    for i in 0..9 {
        let Some(stack) = cells[i] else { continue };
        if stack.is_empty() {
            continue;
        }
        match stack_name(stack)? {
            "paper" => {
                if paper {
                    return None;
                }
                paper = true;
            }
            "gunpowder" => {
                gunpowder += 1;
                if gunpowder > 3 {
                    return None;
                }
            }
            "firework_star" => {
                if let Some(e) = metas[i].as_ref().and_then(|m| m.firework_explosion.clone()) {
                    explosions.push(e);
                }
            }
            _ => return None,
        }
    }
    if !paper || gunpowder == 0 {
        return None;
    }
    let out = item_stack("firework_rocket", 3)?;
    Some(SpecialCraft {
        stack: out,
        meta: Some(ItemMeta {
            fireworks: Some(Fireworks::new(gunpowder as i8, explosions)),
            ..ItemMeta::default()
        }),
        remaining: Vec::new(),
        source: "minecraft:firework_rocket.json",
    })
}

/// `SHAPE_BY_ITEM` de `FireworkStarRecipe`.
fn firework_shape_for(name: &str) -> Option<FireworkShape> {
    Some(match name {
        "fire_charge" => FireworkShape::LargeBall,
        "feather" => FireworkShape::Burst,
        "gold_nugget" => FireworkShape::Star,
        "skeleton_skull" | "wither_skeleton_skull" | "creeper_head" | "player_head"
        | "dragon_head" | "zombie_head" | "piglin_head" => FireworkShape::Creeper,
        _ => return None,
    })
}

/// `FireworkStarRecipe`.
fn firework_star(
    cells: &[Option<ItemStack>; 9],
) -> Option<SpecialCraft> {
    let mut gunpowder = false;
    let mut dye_seen = false;
    let mut shape_seen = false;
    let mut shape = FireworkShape::SmallBall;
    let mut trail = false;
    let mut flicker = false;
    let mut colors: Vec<i32> = Vec::new();
    for i in 0..9 {
        let Some(stack) = cells[i] else { continue };
        if stack.is_empty() {
            continue;
        }
        let name = stack_name(stack)?;
        if let Some(s) = firework_shape_for(name) {
            if shape_seen {
                return None;
            }
            shape_seen = true;
            shape = s;
        } else if name == "glowstone_dust" {
            if flicker {
                return None;
            }
            flicker = true;
        } else if name == "diamond" {
            if trail {
                return None;
            }
            trail = true;
        } else if name == "gunpowder" {
            if gunpowder {
                return None;
            }
            gunpowder = true;
        } else if let Some(color) = dye_color(name) {
            dye_seen = true;
            colors.push(DYE_FIREWORK_COLOR[usize::from(color)]);
        } else {
            return None;
        }
    }
    if !gunpowder || !dye_seen {
        return None;
    }
    let out = item_stack("firework_star", 1)?;
    Some(SpecialCraft {
        stack: out,
        meta: Some(ItemMeta {
            firework_explosion: Some(FireworkExplosion::new(
                shape,
                colors,
                Vec::new(),
                trail,
                flicker,
            )),
            ..ItemMeta::default()
        }),
        remaining: Vec::new(),
        source: "minecraft:firework_star.json",
    })
}

/// `FireworkStarFadeRecipe`.
fn firework_star_fade(
    cells: &[Option<ItemStack>; 9],
    metas: &[Option<ItemMeta>; 9],
) -> Option<SpecialCraft> {
    let mut star: Option<(ItemStack, Option<ItemMeta>)> = None;
    let mut colors: Vec<i32> = Vec::new();
    for i in 0..9 {
        let Some(stack) = cells[i] else { continue };
        if stack.is_empty() {
            continue;
        }
        let name = stack_name(stack)?;
        if let Some(color) = dye_color(name) {
            colors.push(DYE_FIREWORK_COLOR[usize::from(color)]);
        } else if name == "firework_star" {
            if star.is_some() {
                return None;
            }
            star = Some((stack, metas[i].clone()));
        } else {
            return None;
        }
    }
    let (star_stack, star_meta) = star?;
    if colors.is_empty() {
        return None;
    }
    let mut meta = star_meta.clone().unwrap_or_default();
    let mut explosion = meta.firework_explosion.clone().unwrap_or_default();
    explosion.fade_colors = colors;
    meta.firework_explosion = Some(explosion);
    Some(SpecialCraft {
        stack: ItemStack {
            count: 1,
            ..star_stack
        },
        meta: Some(meta),
        remaining: Vec::new(),
        source: "minecraft:firework_star_fade.json",
    })
}

/// `MapCloningRecipe` (établi 3×3 uniquement).
fn map_cloning(
    cells: &[Option<ItemStack>; 9],
    metas: &[Option<ItemMeta>; 9],
    dim: usize,
) -> Option<SpecialCraft> {
    if dim < 3 {
        return None;
    }
    let mut filled: Option<(ItemStack, Option<ItemMeta>)> = None;
    let mut empty = 0usize;
    for i in 0..9 {
        let Some(stack) = cells[i] else { continue };
        if stack.is_empty() {
            continue;
        }
        match stack_name(stack)? {
            "filled_map" => {
                if filled.is_some() {
                    return None;
                }
                filled = Some((stack, metas[i].clone()));
            }
            "map" => empty += 1,
            _ => return None,
        }
    }
    let (stack, meta) = filled?;
    if empty == 0 {
        return None;
    }
    Some(SpecialCraft {
        stack: ItemStack {
            count: (empty + 1) as u8,
            ..stack
        },
        meta,
        remaining: Vec::new(),
        source: "minecraft:map_cloning.json",
    })
}

/// `MapExtendingRecipe` : couronne de 8 papiers + carte remplie au centre.
fn map_extending(
    cells: &[Option<ItemStack>; 9],
    metas: &[Option<ItemMeta>; 9],
    dim: usize,
) -> Option<SpecialCraft> {
    if dim != 3 {
        return None;
    }
    for i in 0..9 {
        let Some(stack) = cells[i] else { return None };
        if stack.is_empty() {
            return None;
        }
        let name = stack_name(stack)?;
        if i == 4 {
            if name != "filled_map" {
                return None;
            }
        } else if name != "paper" {
            return None;
        }
    }
    let center = cells[4]?;
    let meta = metas[4].clone()?;
    let id = meta.map_id?;
    // `MapItem.getSavedData` + `!isExplorationMap()` + `scale < 4`.
    let ok = crate::world::map::with_registry(|r| {
        r.get(id).is_some_and(|d| {
            d.scale < 4
                && !d.decorations.values().any(|dec| {
                    matches!(
                        dec.kind,
                        crate::world::map::MapDecorationType::Mansion
                            | crate::world::map::MapDecorationType::Monument
                    )
                })
        })
    });
    if !ok {
        return None;
    }
    let mut out_meta = meta;
    out_meta.map_scale_direction = 1;
    Some(SpecialCraft {
        stack: ItemStack {
            count: 1,
            ..center
        },
        meta: Some(out_meta),
        remaining: Vec::new(),
        source: "minecraft:map_extending.json",
    })
}

/// `RepairItemRecipe` : deux outils/armures identiques, compteur 1.
fn repair_item(
    cells: &[Option<ItemStack>; 9],
    metas: &[Option<ItemMeta>; 9],
) -> Option<SpecialCraft> {
    let mut items: Vec<(ItemStack, Option<ItemMeta>)> = Vec::new();
    for i in 0..9 {
        let Some(stack) = cells[i] else { continue };
        if stack.is_empty() {
            continue;
        }
        items.push((stack, metas[i].clone()));
    }
    if items.len() != 2 {
        return None;
    }
    let (a, a_meta) = &items[0];
    let (b, b_meta) = &items[1];
    if !a.same_kind(*b) || a.count != 1 || b.count != 1 || !a.is_damageable() {
        return None;
    }
    let max = a.max_damage() as i32;
    let j = max - a.damage as i32;
    let k = max - b.damage as i32;
    let l = j + k + max * 5 / 100;
    let i1 = (max - l).max(0);
    let mut curses: Vec<crate::minecraft_data::EnchantmentInstance> = Vec::new();
    let am = a_meta.as_ref();
    let bm = b_meta.as_ref();
    for curse in ["binding_curse", "vanishing_curse"] {
        let level = am.map_or(0, |m| m.level(curse)).max(bm.map_or(0, |m| m.level(curse)));
        if level > 0 {
            curses.push(crate::minecraft_data::EnchantmentInstance::new(curse, level));
        }
    }
    let meta = ItemMeta {
        enchantments: curses,
        damage: i1,
        ..ItemMeta::default()
    };
    Some(SpecialCraft {
        stack: ItemStack {
            count: 1,
            damage: i1 as u16,
            ..*a
        },
        meta: Some(meta),
        remaining: Vec::new(),
        source: "minecraft:repair_item.json",
    })
}

/// `ShulkerBoxColoring` : une boîte de shulker + une teinture.
fn shulker_box_coloring(
    cells: &[Option<ItemStack>; 9],
    metas: &[Option<ItemMeta>; 9],
) -> Option<SpecialCraft> {
    let mut shulker: Option<(ItemStack, Option<ItemMeta>)> = None;
    let mut dye: Option<u8> = None;
    for i in 0..9 {
        let Some(stack) = cells[i] else { continue };
        if stack.is_empty() {
            continue;
        }
        if crate::world::block_entity::shulker_box::shulker_box_block_of_stack(stack).is_some() {
            if shulker.is_some() {
                return None;
            }
            shulker = Some((stack, metas[i].clone()));
        } else if let Some(color) = stack_name(stack).and_then(dye_color) {
            if dye.is_some() {
                return None;
            }
            dye = Some(color);
        } else {
            return None;
        }
    }
    let (shulker_stack, shulker_meta) = shulker?;
    let color = dye?;
    let name = format!("{}_shulker_box", dye_name(color));
    let stack = if shulker_stack.item {
        let id = crate::minecraft_data::item_id_u16(&name)?;
        ItemStack::new_item(id, 1)
    } else {
        let id = crate::minecraft_data::id_by_name(&name)?;
        ItemStack::new(id, 1)
    };
    let meta = shulker_meta.filter(|m| !m.is_empty());
    Some(SpecialCraft {
        stack,
        meta,
        remaining: Vec::new(),
        source: "minecraft:shulker_box_coloring.json",
    })
}

/// `TippedArrowRecipe` : grille 3×3 exacte, 8 flèches + potion persistante.
fn tipped_arrow(
    cells: &[Option<ItemStack>; 9],
    metas: &[Option<ItemMeta>; 9],
    dim: usize,
) -> Option<SpecialCraft> {
    if dim != 3 {
        return None;
    }
    for i in 0..9 {
        let Some(stack) = cells[i] else { return None };
        if stack.is_empty() {
            return None;
        }
        let name = stack_name(stack)?;
        if i == 4 {
            if name != "lingering_potion" {
                return None;
            }
        } else if name != "arrow" {
            return None;
        }
    }
    let src = metas[4].clone().unwrap_or_default();
    let out = item_stack("tipped_arrow", 8)?;
    Some(SpecialCraft {
        stack: out,
        meta: Some(ItemMeta {
            potion: src.potion,
            custom_potion_effects: src.custom_potion_effects,
            ..ItemMeta::default()
        }),
        remaining: Vec::new(),
        source: "minecraft:tipped_arrow.json",
    })
}

/// Évalue les recettes spéciales (ordre de `RecipeManager`) sur la grille
/// `cells` (index `row * 3 + col`) et les métadonnées `metas` associées.
pub fn match_special_recipe(
    cells: &[Option<ItemStack>; 9],
    metas: &[Option<ItemMeta>; 9],
    dim: usize,
) -> Option<SpecialCraft> {
    if dim < 2 {
        return None;
    }
    if let Some(c) = armor_dye(cells, metas) {
        return Some(c);
    }
    if let Some(c) = banner_duplicate(cells, metas) {
        return Some(c);
    }
    if let Some(c) = book_cloning(cells, metas, dim) {
        return Some(c);
    }
    if let Some(c) = firework_rocket(cells, metas) {
        return Some(c);
    }
    if let Some(c) = firework_star(cells) {
        return Some(c);
    }
    if let Some(c) = firework_star_fade(cells, metas) {
        return Some(c);
    }
    if let Some(c) = map_cloning(cells, metas, dim) {
        return Some(c);
    }
    if let Some(c) = map_extending(cells, metas, dim) {
        return Some(c);
    }
    if let Some(c) = repair_item(cells, metas) {
        return Some(c);
    }
    if let Some(c) = shulker_box_coloring(cells, metas) {
        return Some(c);
    }
    if let Some(c) = tipped_arrow(cells, metas, dim) {
        return Some(c);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::minecraft_data::BannerPatternInstance;

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn stack(name: &str, count: u8) -> ItemStack {
        let id = crate::minecraft_data::item_id_u16(name)
            .unwrap_or_else(|| panic!("item `{name}` absent"));
        ItemStack::new_item(id, count)
    }

    fn cells_of(items: &[(usize, ItemStack)]) -> [Option<ItemStack>; 9] {
        let mut cells = [None; 9];
        for &(i, s) in items {
            cells[i] = Some(s);
        }
        cells
    }

    fn no_metas() -> [Option<ItemMeta>; 9] {
        std::array::from_fn(|_| None)
    }

    #[test]
    fn teinture_armure_couleurs_vanilla() {
        data();
        // Une seule teinture rouge : couleur diffuse exacte du rouge.
        let cells = cells_of(&[(0, stack("leather_chestplate", 1)), (1, stack("red_dye", 1))]);
        let craft = match_special_recipe(&cells, &no_metas(), 2).expect("teinture");
        assert_eq!(craft.source, "minecraft:armor_dye.json");
        assert_eq!(
            craft.meta.as_ref().unwrap().display_color,
            Some(11_546_150)
        );
        assert_eq!(craft.stack.count, 1);

        // Rouge + jaune : `dye_armor_color(&[14, 4]) = 0xD78331`.
        let cells = cells_of(&[
            (0, stack("leather_boots", 1)),
            (1, stack("red_dye", 1)),
            (4, stack("yellow_dye", 1)),
        ]);
        let craft = match_special_recipe(&cells, &no_metas(), 2).unwrap();
        assert_eq!(
            craft.meta.as_ref().unwrap().display_color,
            Some(0xD78331)
        );

        // Couleur existante conservée dans le mélange (base + teinture).
        let mut metas = no_metas();
        metas[0] = Some(ItemMeta {
            display_color: Some(0x3AB3DA),
            ..ItemMeta::default()
        });
        let cells = cells_of(&[(0, stack("leather_helmet", 1)), (1, stack("red_dye", 1))]);
        let craft = match_special_recipe(&cells, &metas, 2).unwrap();
        let color = craft.meta.as_ref().unwrap().display_color.unwrap();
        assert_ne!(color, 11_546_150, "l'ancienne couleur entre dans la moyenne");
        assert_ne!(color, 0x3AB3DA);

        // Deux armures ou aucune teinture : refusé (tissu de laine, etc.).
        let cells = cells_of(&[
            (0, stack("leather_helmet", 1)),
            (1, stack("leather_boots", 1)),
            (4, stack("red_dye", 1)),
        ]);
        assert!(match_special_recipe(&cells, &no_metas(), 3).is_none());
        let cells = cells_of(&[(0, stack("leather_helmet", 1))]);
        assert!(match_special_recipe(&cells, &no_metas(), 2).is_none());
    }

    #[test]
    fn duplication_banniere_rend_la_banniere_a_motifs() {
        data();
        let mut metas = no_metas();
        metas[0] = Some(ItemMeta {
            patterns: vec![BannerPatternInstance::new("cre", 15)],
            ..ItemMeta::default()
        });
        let cells = cells_of(&[(0, stack("red_banner", 1)), (1, stack("red_banner", 1))]);
        let craft = match_special_recipe(&cells, &metas, 2).expect("duplication");
        assert_eq!(craft.source, "minecraft:banner_duplicate.json");
        assert_eq!(stack_name(craft.stack), Some("red_banner"));
        assert_eq!(craft.meta.as_ref().unwrap().patterns.len(), 1);
        assert_eq!(craft.remaining.len(), 1);
        assert_eq!(craft.remaining[0].0, 0, "la bannière à motifs reste");
        assert_eq!(stack_name(craft.remaining[0].1), Some("red_banner"));

        // Couleurs différentes refusées.
        let cells = cells_of(&[(0, stack("red_banner", 1)), (1, stack("blue_banner", 1))]);
        assert!(match_special_recipe(&cells, &metas, 2).is_none());

        // Plus de 6 motifs refusé.
        metas[0].as_mut().unwrap().patterns = (0..7)
            .map(|_| BannerPatternInstance::new("cre", 15))
            .collect();
        let cells = cells_of(&[(0, stack("red_banner", 1)), (1, stack("red_banner", 1))]);
        assert!(match_special_recipe(&cells, &metas, 2).is_none());
    }

    #[test]
    fn copie_de_livre_ecrit_generation_et_reste() {
        data();
        let mut metas = no_metas();
        metas[0] = Some(ItemMeta {
            book_title: Some("Journal".into()),
            book_author: Some("Steve".into()),
            book_pages: vec!["page 1".into()],
            book_generation: 0,
            book_resolved: true,
            ..ItemMeta::default()
        });
        let cells = cells_of(&[
            (0, stack("written_book", 1)),
            (1, stack("writable_book", 1)),
            (2, stack("writable_book", 1)),
        ]);
        // Grille 2×2 : `canCraftInDimensions(3,3)` faux.
        assert!(match_special_recipe(&cells, &metas, 2).is_none());
        let craft = match_special_recipe(&cells, &metas, 3).expect("copie de livre");
        assert_eq!(craft.source, "minecraft:book_cloning.json");
        assert_eq!(craft.stack.count, 2);
        let meta = craft.meta.as_ref().unwrap();
        assert_eq!(meta.book_generation, 1);
        assert_eq!(meta.book_title.as_deref(), Some("Journal"));
        assert_eq!(meta.book_resolved, true);
        assert_eq!(craft.remaining.len(), 1);
        assert_eq!(craft.remaining[0].0, 0);

        // Génération 2 : copie impossible (`< 2`).
        metas[0].as_mut().unwrap().book_generation = 2;
        assert!(match_special_recipe(&cells, &metas, 3).is_none());
        // Livre écrit sans tag (`hasTag` faux).
        metas[0] = None;
        assert!(match_special_recipe(&cells, &metas, 3).is_none());
    }

    #[test]
    fn fuses_etoiles_et_trainees_de_feu_artifice() {
        data();
        // Étoile : poudre + 2 teintures + plume + diamant + poussière lumineuse.
        let cells = cells_of(&[
            (0, stack("gunpowder", 1)),
            (1, stack("red_dye", 1)),
            (2, stack("yellow_dye", 1)),
            (3, stack("feather", 1)),
            (4, stack("diamond", 1)),
            (5, stack("glowstone_dust", 1)),
        ]);
        let star = match_special_recipe(&cells, &no_metas(), 3).expect("étoile");
        assert_eq!(star.source, "minecraft:firework_star.json");
        let exp = star.meta.as_ref().unwrap().firework_explosion.clone().unwrap();
        assert_eq!(exp.shape(), FireworkShape::Burst);
        assert_eq!(exp.colors, vec![11_743_532, 14_602_026]);
        assert!(exp.trail && exp.flicker);
        assert!(exp.fade_colors.is_empty());

        // Sans poudre ou sans teinture : refusé ; deux formes : refusé.
        let cells = cells_of(&[(0, stack("red_dye", 1)), (1, stack("feather", 1))]);
        assert!(match_special_recipe(&cells, &no_metas(), 2).is_none());
        let cells = cells_of(&[
            (0, stack("gunpowder", 1)),
            (1, stack("red_dye", 1)),
            (2, stack("feather", 1)),
            (3, stack("gold_nugget", 1)),
        ]);
        assert!(match_special_recipe(&cells, &no_metas(), 2).is_none());

        // Traînée : étoile + teintures → FadeColors, reste conservé.
        let mut metas = no_metas();
        metas[0] = Some(ItemMeta {
            firework_explosion: Some(exp.clone()),
            ..ItemMeta::default()
        });
        let cells = cells_of(&[
            (0, stack("firework_star", 1)),
            (1, stack("blue_dye", 1)),
            (2, stack("white_dye", 1)),
        ]);
        let fade = match_special_recipe(&cells, &metas, 2).expect("traînée");
        assert_eq!(fade.source, "minecraft:firework_star_fade.json");
        let out = fade.meta.as_ref().unwrap().firework_explosion.clone().unwrap();
        assert_eq!(out.shape(), FireworkShape::Burst);
        assert_eq!(out.colors, exp.colors);
        assert_eq!(out.fade_colors, vec![2_437_522, 15_790_320]);

        // Fusée : papier + 2 poudres + 1 étoile → 3 fusées, Flight=2.
        let mut rocket_metas = no_metas();
        rocket_metas[4] = Some(ItemMeta {
            firework_explosion: Some(exp.clone()),
            ..ItemMeta::default()
        });
        let cells = cells_of(&[
            (0, stack("paper", 1)),
            (1, stack("gunpowder", 1)),
            (2, stack("gunpowder", 1)),
            (4, stack("firework_star", 1)),
        ]);
        let rocket = match_special_recipe(&cells, &rocket_metas, 3).expect("fusée");
        assert_eq!(rocket.source, "minecraft:firework_rocket.json");
        assert_eq!(rocket.stack.count, 3);
        let fw = rocket.meta.as_ref().unwrap().fireworks.clone().unwrap();
        assert_eq!(fw.flight, 2);
        assert_eq!(fw.explosions.len(), 1);
        assert_eq!(fw.explosions[0].shape(), FireworkShape::Burst);

        // 4 poudres ou 2 papiers : refusé.
        let cells = cells_of(&[
            (0, stack("paper", 1)),
            (1, stack("gunpowder", 1)),
            (2, stack("gunpowder", 1)),
            (3, stack("gunpowder", 1)),
            (4, stack("gunpowder", 1)),
        ]);
        assert!(match_special_recipe(&cells, &no_metas(), 3).is_none());
    }

    #[test]
    fn cartes_copie_et_extension_3x3() {
        data();
        let mut metas = no_metas();
        metas[0] = Some(ItemMeta::with_map_id(4242));
        let cells = cells_of(&[
            (0, stack("filled_map", 1)),
            (1, stack("map", 1)),
            (2, stack("map", 1)),
        ]);
        assert!(match_special_recipe(&cells, &metas, 2).is_none(), "3×3 requis");
        let clone = match_special_recipe(&cells, &metas, 3).expect("copie de carte");
        assert_eq!(clone.source, "minecraft:map_cloning.json");
        assert_eq!(clone.stack.count, 3);
        assert_eq!(clone.meta.as_ref().unwrap().map_id, Some(4242));

        // Extension : couronne de papier + carte échelle 1.
        let id = 9101;
        crate::world::map::with_registry(|r| {
            let mut d = crate::world::map::MapItemSavedData::default();
            d.scale = 1;
            r.insert(id, d);
        });
        let mut metas_ext = no_metas();
        metas_ext[4] = Some(ItemMeta::with_map_id(id));
        let mut cells_ext = [None; 9];
        for i in 0..9 {
            cells_ext[i] = Some(if i == 4 {
                stack("filled_map", 1)
            } else {
                stack("paper", 1)
            });
        }
        let ext = match_special_recipe(&cells_ext, &metas_ext, 3).expect("extension");
        assert_eq!(ext.source, "minecraft:map_extending.json");
        assert_eq!(ext.meta.as_ref().unwrap().map_scale_direction, 1);
        assert_eq!(ext.stack.count, 1);

        // Échelle 4 refusée, carte d'exploration refusée.
        crate::world::map::with_registry(|r| {
            let mut d = crate::world::map::MapItemSavedData::default();
            d.scale = 4;
            r.insert(id, d);
        });
        assert!(match_special_recipe(&cells_ext, &metas_ext, 3).is_none());
        crate::world::map::with_registry(|r| {
            let mut d = crate::world::map::MapItemSavedData::default();
            d.scale = 1;
            d.decorations.insert(
                "mansion".into(),
                crate::world::map::MapDecoration {
                    kind: crate::world::map::MapDecorationType::Mansion,
                    x: 0,
                    y: 0,
                    rot: 0,
                    name: None,
                },
            );
            r.insert(id, d);
        });
        assert!(match_special_recipe(&cells_ext, &metas_ext, 3).is_none());
    }

    #[test]
    fn reparation_outils_maledictions_et_durabilite() {
        data();
        let sword = stack("diamond_sword", 1);
        let max = sword.max_damage() as i32;
        let a = ItemStack {
            damage: 1000,
            ..sword
        };
        let b = ItemStack {
            damage: 1200,
            ..sword
        };
        let mut metas = no_metas();
        metas[0] = Some(ItemMeta {
            enchantments: vec![
                crate::minecraft_data::EnchantmentInstance::new("binding_curse", 1),
                crate::minecraft_data::EnchantmentInstance::new("sharpness", 5),
            ],
            ..ItemMeta::default()
        });
        metas[1] = Some(ItemMeta {
            enchantments: vec![
                crate::minecraft_data::EnchantmentInstance::new("binding_curse", 2),
                crate::minecraft_data::EnchantmentInstance::new("vanishing_curse", 1),
                crate::minecraft_data::EnchantmentInstance::new("unbreaking", 3),
            ],
            ..ItemMeta::default()
        });
        let cells = cells_of(&[(0, a), (1, b)]);
        let craft = match_special_recipe(&cells, &metas, 2).expect("réparation");
        assert_eq!(craft.source, "minecraft:repair_item.json");
        let expected_damage = max - ((max - 1000) + (max - 1200) + max * 5 / 100);
        assert_eq!(craft.stack.damage as i32, expected_damage.max(0));
        let meta = craft.meta.as_ref().unwrap();
        assert_eq!(meta.damage, expected_damage.max(0));
        assert_eq!(meta.level("binding_curse"), 2, "max des deux niveaux");
        assert_eq!(meta.level("vanishing_curse"), 1);
        assert_eq!(meta.level("sharpness"), 0, "enchantements non maudits retirés");
        assert_eq!(meta.level("unbreaking"), 0);

        // Compteurs > 1 ou objets non durables refusés.
        let cells = cells_of(&[(0, stack("diamond_sword", 2)), (1, sword)]);
        assert!(match_special_recipe(&cells, &no_metas(), 2).is_none());
        let cells = cells_of(&[(0, stack("diamond", 1)), (1, stack("diamond", 1))]);
        assert!(match_special_recipe(&cells, &no_metas(), 2).is_none());
    }

    #[test]
    fn coloration_boite_shulker_et_fleches_impreignees() {
        data();
        let shulker_id = crate::minecraft_data::id_by_name("shulker_box").unwrap();
        let shulker = ItemStack::new(shulker_id, 1);
        let mut metas = no_metas();
        metas[0] = Some(ItemMeta {
            custom_name: Some("Boîte".into()),
            lock: Some("secret".into()),
            ..ItemMeta::default()
        });
        let cells = cells_of(&[(0, shulker), (1, stack("red_dye", 1))]);
        let craft = match_special_recipe(&cells, &metas, 2).expect("coloration");
        assert_eq!(craft.source, "minecraft:shulker_box_coloring.json");
        assert_eq!(
            stack_name(craft.stack),
            Some("red_shulker_box")
        );
        let out_meta = craft.meta.as_ref().unwrap();
        assert_eq!(out_meta.custom_name.as_deref(), Some("Boîte"));
        assert_eq!(out_meta.lock.as_deref(), Some("secret"));

        // Flèches imprégnées : 8 flèches + potion persistante au centre.
        let mut metas = no_metas();
        metas[4] = Some(ItemMeta {
            potion: Some("swiftness".into()),
            custom_potion_effects: vec![
                crate::minecraft_data::PotionEffectInstance::new(1, 200, 1, false, true),
            ],
            custom_potion_color: Some(0x123456),
            ..ItemMeta::default()
        });
        let mut cells = [None; 9];
        for i in 0..9 {
            cells[i] = Some(if i == 4 {
                stack("lingering_potion", 1)
            } else {
                stack("arrow", 1)
            });
        }
        assert!(match_special_recipe(&cells, &metas, 2).is_none(), "3×3 exact");
        let craft = match_special_recipe(&cells, &metas, 3).expect("flèches");
        assert_eq!(craft.source, "minecraft:tipped_arrow.json");
        assert_eq!(stack_name(craft.stack), Some("tipped_arrow"));
        assert_eq!(craft.stack.count, 8);
        let meta = craft.meta.as_ref().unwrap();
        assert_eq!(meta.potion.as_deref(), Some("swiftness"));
        assert_eq!(meta.custom_potion_effects.len(), 1);
        assert_eq!(meta.custom_potion_color, None, "couleur non recopiée");

        // Une flèche manquante : refusé.
        cells[0] = None;
        assert!(match_special_recipe(&cells, &metas, 3).is_none());
    }
}
