// container/smithing.rs - Logique pure de la table de forge.
//
// Portage simplifié de `SmithingMenu` (Minecraft Java 1.20.1) :
//   · 3 emplacements : modèle (template), base, addition ;
//   · un résultat : transformation netherite (`smithing_transform`) ou armure
//     décorée (`smithing_trim`) ;
//   · chaque prise consomme un exemplaire de chacun des trois emplacements.
//
// Les recettes proviennent du registre Vanilla
// (`minecraft_data::smithing_transform_result` / `smithing_trim_matches`).
// Le motif et le matériau du trim sont dérivés des noms d'items, faute de NBT
// sur `ItemStack` ; ils sont exposés dans [`SmithingOutput::Trim`] pour le
// câblage futur.

use crate::inventory::ItemStack;
use crate::minecraft_data::{
    smithing_transform_result, smithing_trim_matches, ArmorTrim as MetaArmorTrim, ItemMeta,
};

/// Un motif d'armure appliqué (pattern + matériau).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArmorTrim {
    /// Nom court du motif (`coast`, `sentry`, `dune`…).
    pub pattern: String,
    /// Nom court du matériau (`gold`, `iron`, `diamond`…).
    pub material: String,
}

/// Résultat d'une opération de forge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SmithingOutput {
    /// Transformation statique (netherite) : nouvel item.
    Transform(ItemStack),
    /// Armure décorée : la base est conservée, le trim est ajouté.
    Trim { stack: ItemStack, trim: ArmorTrim },
}

impl SmithingOutput {
    /// Pile produite (base décorée ou résultat de transformation).
    pub fn stack(&self) -> ItemStack {
        match self {
            SmithingOutput::Transform(stack) => *stack,
            SmithingOutput::Trim { stack, .. } => *stack,
        }
    }

    /// Trim appliqué, si l'opération est une décoration.
    pub fn trim(&self) -> Option<&ArmorTrim> {
        match self {
            SmithingOutput::Trim { trim, .. } => Some(trim),
            SmithingOutput::Transform(_) => None,
        }
    }
}

/// État complet d'une table de forge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmithingState {
    /// Modèle (`netherite_upgrade_smithing_template`, trim…).
    pub template: ItemStack,
    /// Métadonnées NBT du modèle.
    pub template_meta: Option<ItemMeta>,
    /// Base (outil/arme/armure).
    pub base: ItemStack,
    /// Métadonnées NBT de la base (enchantements, nom, durabilité).
    pub base_meta: Option<ItemMeta>,
    /// Addition (lingot netherite, matériau de trim…).
    pub addition: ItemStack,
    /// Métadonnées NBT de l'addition.
    pub addition_meta: Option<ItemMeta>,
    /// Résultat calculé, ou `None`.
    pub result: Option<SmithingOutput>,
    /// Métadonnées NBT du résultat (enchantements de la base + trim).
    pub result_meta: Option<ItemMeta>,
}

impl Default for SmithingState {
    fn default() -> Self {
        Self::new()
    }
}

impl SmithingState {
    /// Table vide.
    pub fn new() -> Self {
        Self {
            template: ItemStack::EMPTY,
            template_meta: None,
            base: ItemStack::EMPTY,
            base_meta: None,
            addition: ItemStack::EMPTY,
            addition_meta: None,
            result: None,
            result_meta: None,
        }
    }

    /// Change les trois emplacements et recalcule le résultat.
    pub fn set_slots(&mut self, template: ItemStack, base: ItemStack, addition: ItemStack) {
        self.template = template;
        self.base = base;
        self.addition = addition;
        self.template_meta = None;
        self.base_meta = None;
        self.addition_meta = None;
        self.refresh();
    }

    /// Métadonnées du résultat : la base conserve son NBT (enchantements,
    /// nom, dégâts) ; une décoration y ajoute le `Trim` Vanilla.
    fn compute_result_meta(&self) -> Option<ItemMeta> {
        let output = self.result.as_ref()?;
        let mut meta = self
            .base_meta
            .clone()
            .filter(|_| output.stack().same_kind(self.base))
            .unwrap_or_default();
        meta.damage = output.stack().damage as i32;
        if let SmithingOutput::Trim { trim, .. } = output {
            meta.trim = Some(MetaArmorTrim {
                pattern: with_namespace(&trim.pattern),
                material: with_namespace(&trim.material),
            });
        }
        Some(meta)
    }

    /// Recalcule le résultat à partir des trois emplacements.
    pub fn refresh(&mut self) {
        self.result = compute(self.template, self.base, self.addition);
        self.result_meta = self.compute_result_meta();
    }

    /// Résultat courant, sans consommation.
    pub fn result(&self) -> Option<&SmithingOutput> {
        self.result.as_ref()
    }

    /// Vrai si une opération est possible.
    pub fn can_smith(&self) -> bool {
        self.result.is_some()
    }

    /// Prend le résultat : consomme un exemplaire de chaque emplacement.
    pub fn take_result(&mut self) -> Option<SmithingOutput> {
        let result = self.result.clone()?;
        consume_one(&mut self.template);
        consume_one(&mut self.base);
        consume_one(&mut self.addition);
        self.refresh();
        Some(result)
    }
}

fn compute(template: ItemStack, base: ItemStack, addition: ItemStack) -> Option<SmithingOutput> {
    if template.is_empty() || base.is_empty() || addition.is_empty() {
        return None;
    }
    if let Some(stack) = smithing_transform_result(template, base, addition) {
        return Some(SmithingOutput::Transform(stack));
    }
    if smithing_trim_matches(template, base, addition) {
        let trim = ArmorTrim {
            pattern: trim_pattern(template)?,
            material: trim_material(addition)?,
        };
        // Une décoration conserve l'item de base (quantité 1).
        let stack = ItemStack { count: 1, ..base };
        return Some(SmithingOutput::Trim { stack, trim });
    }
    None
}

fn with_namespace(id: &str) -> String {
    if id.contains(':') {
        id.to_string()
    } else {
        format!("minecraft:{id}")
    }
}

fn consume_one(slot: &mut ItemStack) {
    if slot.count > 1 {
        slot.count -= 1;
    } else {
        *slot = ItemStack::EMPTY;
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

/// `coast_armor_trim_smithing_template` → `coast`.
fn trim_pattern(template: ItemStack) -> Option<String> {
    item_name(template)?
        .strip_suffix("_armor_trim_smithing_template")
        .map(str::to_string)
}

/// `gold_ingot` → `gold`, `redstone` → `redstone`…
fn trim_material(addition: ItemStack) -> Option<String> {
    let name = item_name(addition)?;
    Some(
        match name {
            "gold_ingot" => "gold",
            "iron_ingot" => "iron",
            "copper_ingot" => "copper",
            "netherite_ingot" => "netherite",
            "lapis_lazuli" => "lapis",
            "amethyst_shard" => "amethyst",
            "diamond" => "diamond",
            "emerald" => "emerald",
            "quartz" => "quartz",
            "redstone" => "redstone",
            other => other.strip_suffix("_ingot").unwrap_or(other),
        }
        .to_string(),
    )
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
    fn netherite_upgrade_transforms_the_base() {
        if !data() {
            return;
        }
        let mut state = SmithingState::new();
        state.set_slots(
            item("netherite_upgrade_smithing_template", 1),
            item("diamond_sword", 1),
            item("netherite_ingot", 1),
        );
        let result = state.result().cloned().expect("transformation netherite");
        assert_eq!(name_of(result.stack()), Some("netherite_sword"));
        assert!(result.trim().is_none());
        assert_eq!(state.take_result(), Some(result));
        assert!(state.template.is_empty());
        assert!(state.base.is_empty());
        assert!(state.addition.is_empty());
        assert!(!state.can_smith());
    }

    #[test]
    fn armor_trim_keeps_the_base_and_exposes_pattern_and_material() {
        if !data() {
            return;
        }
        let mut state = SmithingState::new();
        state.set_slots(
            item("coast_armor_trim_smithing_template", 1),
            item("diamond_chestplate", 1),
            item("gold_ingot", 1),
        );
        let result = state.result().expect("trim coast");
        assert_eq!(name_of(result.stack()), Some("diamond_chestplate"));
        assert_eq!(
            result.trim(),
            Some(&ArmorTrim {
                pattern: "coast".to_string(),
                material: "gold".to_string(),
            })
        );
        let output = state.take_result().expect("prise");
        assert_eq!(output.trim().unwrap().pattern, "coast");
        assert!(state.base.is_empty());
    }

    #[test]
    fn trim_materials_are_normalized() {
        if !data() {
            return;
        }
        let cases = [
            ("iron_ingot", "iron"),
            ("netherite_ingot", "netherite"),
            ("redstone", "redstone"),
            ("lapis_lazuli", "lapis"),
            ("amethyst_shard", "amethyst"),
            ("diamond", "diamond"),
        ];
        for (item_name, material) in cases {
            let mut state = SmithingState::new();
            state.set_slots(
                item("sentry_armor_trim_smithing_template", 1),
                item("iron_helmet", 1),
                item(item_name, 1),
            );
            let result = state.result().expect(item_name);
            assert_eq!(result.trim().unwrap().material, material);
        }
    }

    #[test]
    fn invalid_combinations_have_no_result() {
        if !data() {
            return;
        }
        let mut state = SmithingState::new();
        state.set_slots(
            item("netherite_upgrade_smithing_template", 1),
            item("stone", 1),
            item("netherite_ingot", 1),
        );
        assert!(state.result().is_none());
        assert!(!state.can_smith());
        assert_eq!(state.take_result(), None);
    }

    #[test]
    fn multiple_copies_are_consumed_one_at_a_time() {
        if !data() {
            return;
        }
        let mut state = SmithingState::new();
        state.set_slots(
            item("coast_armor_trim_smithing_template", 1),
            item("diamond_boots", 2),
            item("redstone", 1),
        );
        assert!(state.can_smith());
        let _ = state.take_result().unwrap();
        assert_eq!(state.base.count, 1, "une seule paire de bottes consommée");
        assert!(state.template.is_empty());
        assert!(state.addition.is_empty());
        // Plus de modèle : le résultat disparaît.
        assert!(state.result().is_none());
    }
}
