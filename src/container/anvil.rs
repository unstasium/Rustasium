// container/anvil.rs - Logique pure de l'enclume.
//
// Portage simplifié de `AnvilMenu` (Minecraft Java 1.20.1) :
//   · deux entrées (gauche = item de base, droite = second item/matériau) ;
//   · réparation avec un matériau (25 % de durabilité max par matériau) ;
//   · combinaison de deux items identiques (durabilités + 12 % du max) ;
//   · fusion des enchantements (même enchantement : niveau + 1, plafonné) ;
//   · renommage ;
//   · pénalité de travaux antérieurs (`2^n − 1`) et coût en niveaux ;
//   · blocage Vanilla « trop cher » au-delà de 39 niveaux (sauf créatif).
//
// L'`ItemStack` du moteur reste `Copy` : le nom, les enchantements, le
// compteur de réparations, le trim et l'incassable sont conservés dans
// [`AnvilItem::meta`] (`ItemMeta`), resynchronisé à chaque modification et
// reporté sur la pile rendue. Aucune UI, aucun texte, aucune dépendance au
// rendu.

use crate::inventory::ItemStack;
use crate::minecraft_data::{enchantment, max_level, ArmorTrim, ItemMeta};

use super::enchanting::EnchantmentInstance;

/// Coût maximal autorisé en survie (Vanilla : « Too Expensive! » à 40).
pub const MAX_SURVIVAL_COST: i32 = 39;

/// Un item d'enclume : pile + métadonnées absentes d'`ItemStack`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnvilItem {
    /// Pile réelle (id, quantité, durabilité).
    pub stack: ItemStack,
    /// Nom personnalisé (`ItemStack.getHoverName` / tag `display.Name`).
    pub name: Option<String>,
    /// Enchantements portés par l'item.
    pub enchantments: Vec<EnchantmentInstance>,
    /// Nombre de travaux antérieurs (tag `RepairCost`).
    pub repair_count: u32,
    /// Métadonnées NBT complètes (trim, incassable, dégâts) — les champs
    /// `name`/`enchantments`/`repair_count` en sont des vues historiques,
    /// resynchronisées à chaque modification.
    pub meta: ItemMeta,
}

impl AnvilItem {
    /// Item sans métadonnée.
    pub fn new(stack: ItemStack) -> Self {
        Self {
            stack,
            name: None,
            enchantments: Vec::new(),
            repair_count: 0,
            meta: ItemMeta {
                damage: stack.damage as i32,
                ..ItemMeta::default()
            },
        }
    }

    /// Item enrichi depuis une pile + ses métadonnées NBT (slot d'enclume).
    pub fn from_meta(stack: ItemStack, meta: &ItemMeta) -> Self {
        let mut item = Self::new(ItemStack {
            damage: meta.damage.clamp(0, u16::MAX as i32) as u16,
            ..stack
        });
        item.name = meta.custom_name.clone();
        item.enchantments = meta
            .enchantments
            .iter()
            .map(|e| EnchantmentInstance::new(e.id.clone(), e.level))
            .collect();
        item.repair_count = meta.repair_cost.max(0) as u32;
        item.meta = meta.clone();
        item.meta.damage = item.stack.damage as i32;
        item
    }

    /// Métadonnées NBT de l'item.
    pub fn meta(&self) -> &ItemMeta {
        &self.meta
    }

    /// Resynchronise `meta` depuis les champs historiques, en conservant les
    /// champs NBT non modélisés (trim, incassable).
    fn rebuild_meta(&mut self) {
        let mut meta = ItemMeta {
            custom_name: self.name.clone(),
            damage: self.stack.damage as i32,
            repair_cost: self.repair_count as i32,
            trim: self.meta.trim.clone(),
            unbreakable: self.meta.unbreakable,
            ..ItemMeta::default()
        };
        for enchantment in &self.enchantments {
            let _ = meta.add(&enchantment.id, enchantment.level);
        }
        self.meta = meta;
    }

    /// Applique des métadonnées à un item d'enclume existant (clic/dépôt).
    pub fn apply_meta(&mut self, meta: Option<ItemMeta>) {
        let Some(meta) = meta else {
            return;
        };
        self.stack.damage = meta.damage.clamp(0, u16::MAX as i32) as u16;
        self.name = meta.custom_name.clone();
        self.enchantments = meta
            .enchantments
            .iter()
            .map(|e| EnchantmentInstance::new(e.id.clone(), e.level))
            .collect();
        self.repair_count = meta.repair_cost.max(0) as u32;
        self.meta = meta;
    }

    /// Item vide.
    pub fn empty() -> Self {
        Self::new(ItemStack::EMPTY)
    }

    /// Ajoute un nom personnalisé.
    pub fn with_name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self.rebuild_meta();
        self
    }

    /// Ajoute un enchantement.
    pub fn with_enchantment(mut self, id: impl Into<String>, level: i32) -> Self {
        let id = id.into();
        if let Some(existing) = self.enchantments.iter_mut().find(|e| e.id == id) {
            existing.level = existing.level.max(level);
        } else {
            self.enchantments.push(EnchantmentInstance::new(id, level));
        }
        self.rebuild_meta();
        self
    }

    /// Définit le nombre de travaux antérieurs.
    pub fn with_repair_count(mut self, repair_count: u32) -> Self {
        self.repair_count = repair_count;
        self.rebuild_meta();
        self
    }

    /// Vrai si la pile est vide.
    pub fn is_empty(&self) -> bool {
        self.stack.is_empty()
    }

    /// Niveau de l'enchantement `id`, `0` s'il est absent.
    pub fn enchantment_level(&self, id: &str) -> i32 {
        self.enchantments
            .iter()
            .find(|e| e.id == id)
            .map_or(0, |e| e.level)
    }
}

/// Résultat calculé par l'enclume.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnvilResult {
    /// Item produit (nom, enchantements, `repair_count` mis à jour).
    pub item: AnvilItem,
    /// Coût en niveaux d'expérience (Vanilla `AnvilMenu.cost`).
    pub xp_cost: i32,
    /// Vrai si une réparation avec matériau a eu lieu.
    pub repaired: bool,
    /// Vrai si deux items ont été combinés.
    pub combined: bool,
}

/// État complet d'une enclume.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnvilState {
    /// Entrée de gauche (item à modifier).
    pub left: Option<AnvilItem>,
    /// Entrée de droite (second item ou matériau de réparation).
    pub right: Option<AnvilItem>,
    /// Texte de renommage : `None` = champ non modifié.
    pub name: Option<String>,
    /// Mode créatif : coût ignoré (mais calculé).
    pub creative: bool,
    /// Résultat courant.
    pub result: Option<AnvilResult>,
}

impl Default for AnvilState {
    fn default() -> Self {
        Self::new()
    }
}

impl AnvilState {
    /// Enclume vide.
    pub fn new() -> Self {
        Self {
            left: None,
            right: None,
            name: None,
            creative: false,
            result: None,
        }
    }

    /// Change l'entrée de gauche et recalcule.
    pub fn set_left(&mut self, item: AnvilItem) {
        self.left = (!item.is_empty()).then_some(item);
        self.refresh();
    }

    /// Change l'entrée de gauche depuis une pile nue.
    pub fn set_left_stack(&mut self, stack: ItemStack) {
        self.set_left(AnvilItem::new(stack));
    }

    /// Change l'entrée de droite et recalcule.
    pub fn set_right(&mut self, item: AnvilItem) {
        self.right = (!item.is_empty()).then_some(item);
        self.refresh();
    }

    /// Change l'entrée de droite depuis une pile nue.
    pub fn set_right_stack(&mut self, stack: ItemStack) {
        self.set_right(AnvilItem::new(stack));
    }

    /// Change le texte de renommage et recalcule.
    pub fn set_name(&mut self, name: Option<String>) {
        self.name = name;
        self.refresh();
    }

    /// Active/désactive le mode créatif et recalcule.
    pub fn set_creative(&mut self, creative: bool) {
        self.creative = creative;
        self.refresh();
    }

    /// Recalcule le résultat.
    pub fn refresh(&mut self) {
        self.result = compute(
            self.left.as_ref(),
            self.right.as_ref(),
            self.name.as_deref(),
        );
    }

    /// Résultat courant, sans consommation.
    pub fn result(&self) -> Option<&AnvilResult> {
        self.result.as_ref()
    }

    /// Vrai si le résultat peut être retiré avec `levels` niveaux.
    pub fn can_take(&self, levels: i32) -> bool {
        let Some(result) = &self.result else {
            return false;
        };
        if self.creative {
            return true;
        }
        result.xp_cost <= MAX_SURVIVAL_COST && result.xp_cost <= levels
    }

    /// Prend le résultat : débite `levels`, consomme un exemplaire à gauche et
    /// à droite, puis recalcule.
    pub fn take(&mut self, levels: &mut i32) -> Option<AnvilResult> {
        if !self.can_take(*levels) {
            return None;
        }
        let result = self.result.clone()?;
        if !self.creative {
            *levels -= result.xp_cost;
        }
        if let Some(left) = &mut self.left {
            consume_one(&mut left.stack);
        }
        if let Some(right) = &mut self.right {
            consume_one(&mut right.stack);
        }
        if self.left.as_ref().is_some_and(|i| i.is_empty()) {
            self.left = None;
        }
        if self.right.as_ref().is_some_and(|i| i.is_empty()) {
            self.right = None;
        }
        self.name = None;
        self.refresh();
        Some(result)
    }
}

fn consume_one(stack: &mut ItemStack) {
    if stack.count > 1 {
        stack.count -= 1;
    } else {
        *stack = ItemStack::EMPTY;
    }
}

/// `ItemStack.getBaseRepairCost` : valeur NBT `RepairCost` déjà accumulée
/// (`AnvilMenu.calculateIncreasedRepairCost` = `2 × base + 1`, donc 0, 1, 3,
/// 7… après chaque travail). Le coût ajouté par une entrée est cette valeur
/// telle quelle, **pas** `2^n − 1`.
pub fn prior_work_penalty(repair_count: u32) -> i32 {
    repair_count.min(i32::MAX as u32) as i32
}

fn compute(
    left: Option<&AnvilItem>,
    right: Option<&AnvilItem>,
    rename: Option<&str>,
) -> Option<AnvilResult> {
    let left = left.filter(|item| !item.is_empty())?;
    let right = right.filter(|item| !item.is_empty());
    let mut out = left.clone();

    // Pénalité de travaux antérieurs des deux entrées.
    let mut cost = prior_work_penalty(left.repair_count);
    let mut repaired = false;
    let mut combined = false;

    if let Some(right) = right {
        cost += prior_work_penalty(right.repair_count);

        if is_repair_material(left.stack, right.stack) {
            let max = left.stack.max_damage() as u32;
            if left.stack.damage > 0 && max > 0 {
                let per_material = (max / 4).max(1);
                let needed = left.stack.damage as u32;
                let materials = (right.stack.count as u32)
                    .min(needed.div_ceil(per_material))
                    .max(1);
                let repaired_amount = (materials * per_material).min(needed);
                out.stack.damage = (needed - repaired_amount) as u16;
                cost += materials as i32;
                repaired = true;
                combined = true;
            }
        } else if left.stack.same_kind(right.stack) {
            combined = true;
            if left.stack.is_damageable() {
                let max = left.stack.max_damage() as u32;
                if max > 0 {
                    let remain_left = max.saturating_sub(left.stack.damage as u32);
                    let remain_right = max.saturating_sub(right.stack.damage as u32);
                    let bonus = max * 12 / 100;
                    let total = remain_left
                        .saturating_add(remain_right)
                        .saturating_add(bonus)
                        .min(max);
                    out.stack.damage = (max - total) as u16;
                }
            }
            // Fusion des enchantements de droite.
            for enchantment in &right.enchantments {
                let anvil_cost = enchantment_cost(&enchantment.id);
                if let Some(existing) = out.enchantments.iter_mut().find(|e| e.id == enchantment.id)
                {
                    let max = max_level(&enchantment.id).max(1);
                    let new_level = if existing.level == enchantment.level && existing.level < max {
                        existing.level + 1
                    } else {
                        existing.level.max(enchantment.level)
                    };
                    if new_level != existing.level {
                        existing.level = new_level;
                        cost += anvil_cost * enchantment.level;
                    }
                } else {
                    out.enchantments.push(enchantment.clone());
                    cost += anvil_cost * enchantment.level;
                }
            }
            // Le trim et l'incassable de droite sont repris (comme
            // `ItemMeta.combine`).
            if right.meta.trim.is_some() {
                out.meta.trim = right.meta.trim.clone();
            }
            out.meta.unbreakable |= right.meta.unbreakable;
            // Aucun changement réel (même item intact, mêmes enchantements).
            if out.stack.damage == left.stack.damage && out.enchantments == left.enchantments {
                combined = false;
            }
        } else {
            // Items incompatibles : aucun résultat (Vanilla laisse le slot vide).
            return None;
        }
    }

    // Renommage.
    if let Some(new_name) = rename {
        let current = left.name.as_deref().unwrap_or("");
        if new_name != current {
            out.name = if new_name.is_empty() {
                None
            } else {
                Some(new_name.to_string())
            };
            cost += 1;
        }
    }

    let changed = out.stack.damage != left.stack.damage
        || out.name != left.name
        || out.enchantments != left.enchantments
        || out.meta.trim != left.meta.trim
        || out.meta.unbreakable != left.meta.unbreakable
        || combined;
    if !changed {
        return None;
    }

    // `AnvilMenu.calculateIncreasedRepairCost(max(base gauche, base droite))`
    // = `2 × base + 1` (uniquement quand le résultat change réellement).
    out.repair_count = left
        .repair_count
        .max(right.map_or(0, |r| r.repair_count))
        .saturating_mul(2)
        .saturating_add(1);
    out.rebuild_meta();
    Some(AnvilResult {
        item: out,
        xp_cost: cost.max(1),
        repaired,
        combined,
    })
}

fn enchantment_cost(id: &str) -> i32 {
    enchantment(id).map_or(1, |e| e.anvil_cost.max(1))
}

/// Vrai si `material` répare `item` (règles `Item.isValidRepairItem`).
pub fn is_repair_material(item: ItemStack, material: ItemStack) -> bool {
    if !item.is_damageable() {
        return false;
    }
    let (Some(item_name), Some(material_name)) = (item_name(item), item_name(material)) else {
        return false;
    };
    if item_name == "elytra" {
        return material_name == "phantom_membrane";
    }
    if item_name == "shield" {
        return material_name.ends_with("_planks");
    }
    let material_group = item_name.split('_').next().unwrap_or(item_name);
    match material_group {
        "wooden" => material_name.ends_with("_planks"),
        "stone" => {
            matches!(
                material_name,
                "cobblestone" | "cobbled_deepslate" | "blackstone"
            )
        }
        "iron" => material_name == "iron_ingot",
        "golden" => material_name == "gold_ingot",
        "diamond" => material_name == "diamond",
        "netherite" => material_name == "netherite_ingot",
        "leather" => material_name == "leather",
        "chainmail" => material_name == "iron_ingot",
        // Prismarine nomme la écaille « scute » (Vanilla : `turtle_scute`).
        "turtle" => matches!(material_name, "scute" | "turtle_scute"),
        _ => false,
    }
}

fn item_name(stack: ItemStack) -> Option<&'static str> {
    if stack.is_empty() {
        return None;
    }
    if stack.item {
        crate::minecraft_data::item_name_by_id(stack.id as u32)
    } else {
        Some(crate::minecraft_data::block_name(stack.id))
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

    fn damaged(name: &str, damage: u16) -> ItemStack {
        ItemStack {
            damage,
            ..item(name, 1)
        }
    }

    #[test]
    fn prior_work_penalty_is_the_stored_repair_cost() {
        // `getBaseRepairCost` : le tag est déjà `2 × base + 1`.
        assert_eq!(prior_work_penalty(0), 0);
        assert_eq!(prior_work_penalty(1), 1);
        assert_eq!(prior_work_penalty(3), 3);
        assert_eq!(prior_work_penalty(7), 7);
        assert_eq!(prior_work_penalty(u32::MAX), i32::MAX);
    }

    #[test]
    fn rename_only_costs_one_plus_prior_penalty() {
        if !data() {
            return;
        }
        let mut state = AnvilState::new();
        state.set_left(AnvilItem::new(item("diamond_sword", 1)).with_repair_count(2));
        state.set_name(Some("Excalibur".to_string()));
        let result = state.result().expect("renommage");
        assert_eq!(result.item.name.as_deref(), Some("Excalibur"));
        assert_eq!(result.xp_cost, 3, "1 + base 2");
        // `calculateIncreasedRepairCost(2)` = 5.
        assert_eq!(result.item.repair_count, 5);
        assert!(state.can_take(3));
        assert!(!state.can_take(2));
    }

    #[test]
    fn repairing_with_material_restores_a_quarter_per_item() {
        if !data() {
            return;
        }
        let mut state = AnvilState::new();
        // 1561 max → 390 par diamant.
        state.set_left(AnvilItem::new(damaged("diamond_sword", 400)));
        state.set_right_stack(item("diamond", 1));
        let result = state.result().expect("réparation");
        assert!(result.repaired);
        assert_eq!(result.item.stack.damage, 10);
        assert_eq!(result.xp_cost, 1, "un matériau = un niveau");

        let mut state = AnvilState::new();
        state.set_left(AnvilItem::new(damaged("diamond_sword", 400)));
        state.set_right_stack(item("diamond", 2));
        let result = state.result().expect("réparation");
        assert_eq!(result.item.stack.damage, 0, "deux diamants réparent tout");
        assert_eq!(result.xp_cost, 2);
    }

    #[test]
    fn repair_materials_are_checked_per_material() {
        if !data() {
            return;
        }
        let cases = [
            ("wooden_pickaxe", "oak_planks"),
            ("stone_pickaxe", "cobblestone"),
            ("iron_pickaxe", "iron_ingot"),
            ("golden_pickaxe", "gold_ingot"),
            ("diamond_pickaxe", "diamond"),
            ("netherite_pickaxe", "netherite_ingot"),
            ("leather_helmet", "leather"),
            ("chainmail_chestplate", "iron_ingot"),
            ("turtle_helmet", "scute"),
        ];
        for (tool, material) in cases {
            assert!(
                is_repair_material(damaged(tool, 10), item(material, 1)),
                "{tool} doit être réparable avec {material}"
            );
        }
        assert!(!is_repair_material(
            damaged("diamond_sword", 10),
            item("iron_ingot", 1)
        ));
        assert!(!is_repair_material(item("diamond", 1), item("diamond", 1)));
    }

    #[test]
    fn combining_same_items_adds_durability_and_enchantments() {
        if !data() {
            return;
        }
        let mut state = AnvilState::new();
        state.set_left(
            AnvilItem::new(damaged("diamond_sword", 100)).with_enchantment("sharpness", 2),
        );
        state.set_right(
            AnvilItem::new(damaged("diamond_sword", 100)).with_enchantment("sharpness", 2),
        );
        let result = state.result().expect("combinaison");
        assert!(result.combined);
        // 1461 + 1461 + 187 = 3109 borné à 1561 → damage 0.
        assert_eq!(result.item.stack.damage, 0);
        assert_eq!(result.item.enchantment_level("sharpness"), 3);
        assert_eq!(result.xp_cost, 2, "2 × anvil_cost(sharpness) × niveau");
        assert_eq!(
            result.item.repair_count, 1,
            "une opération d'enclume supplémentaire"
        );
    }

    #[test]
    fn enchantment_merge_takes_max_then_increments() {
        if !data() {
            return;
        }
        let mut state = AnvilState::new();
        state.set_left(
            AnvilItem::new(item("diamond_sword", 1))
                .with_enchantment("sharpness", 1)
                .with_enchantment("unbreaking", 2),
        );
        state.set_right(
            AnvilItem::new(item("diamond_sword", 1))
                .with_enchantment("sharpness", 3)
                .with_enchantment("looting", 1),
        );
        let result = state.result().expect("fusion");
        assert_eq!(result.item.enchantment_level("sharpness"), 3, "max");
        assert_eq!(result.item.enchantment_level("unbreaking"), 2, "conservé");
        assert_eq!(result.item.enchantment_level("looting"), 1, "ajouté");
    }

    #[test]
    fn incompatible_and_noop_combinations_have_no_result() {
        if !data() {
            return;
        }
        let mut state = AnvilState::new();
        state.set_left_stack(item("diamond_sword", 1));
        state.set_right_stack(item("stone", 1));
        assert!(state.result().is_none());

        let mut state = AnvilState::new();
        state.set_left_stack(item("diamond_sword", 1));
        state.set_right_stack(item("diamond_sword", 1));
        assert!(
            state.result().is_none(),
            "deux items intacts sans enchantement : rien à faire"
        );
    }

    #[test]
    fn too_expensive_is_blocked_in_survival_but_not_creative() {
        if !data() {
            return;
        }
        let mut state = AnvilState::new();
        state.set_left(AnvilItem::new(item("diamond_sword", 1)).with_repair_count(40));
        state.set_name(Some("Trop cher".to_string()));
        assert!(state.result().is_some());
        assert!(state.result().unwrap().xp_cost > MAX_SURVIVAL_COST);
        assert!(!state.can_take(100));
        assert_eq!(state.take(&mut 100), None);

        state.set_creative(true);
        assert!(state.can_take(0));
        let mut levels = 0;
        assert!(state.take(&mut levels).is_some());
        assert_eq!(levels, 0);
    }

    #[test]
    fn take_deducts_levels_and_consumes_inputs() {
        if !data() {
            return;
        }
        let mut state = AnvilState::new();
        state.set_left(AnvilItem::new(damaged("diamond_sword", 400)));
        state.set_right_stack(item("diamond", 1));
        let mut levels = 10;
        let result = state.take(&mut levels).expect("prise");
        assert_eq!(result.xp_cost, 1);
        assert_eq!(levels, 9);
        assert!(state.left.is_none(), "item de gauche consommé");
        assert!(state.right.is_none(), "matériau consommé");
        assert!(state.result().is_none());
    }
}
