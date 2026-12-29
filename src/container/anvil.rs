// container/anvil.rs - Logique pure de l'enclume.
//
// Portage fidèle de `AnvilMenu.createResult` / `onTake` (Minecraft Java
// 1.20.1) :
//   · deux entrées (gauche = item de base, droite = second item, matériau ou
//     livre enchanté) ;
//   · réparation avec un matériau (`Item.isValidRepairItem` : outils par
//     tier, armures par matériau, élytre, bouclier) : jusqu'à `maxDamage/4`
//     par exemplaire, plusieurs exemplaires consommés ensemble, coût 1 par
//     exemplaire (`repairItemCountCost` conservé à droite après la prise) ;
//   · combinaison de deux items identiques endommageables (durabilités +
//     12 % du max, coût +2 si les dégâts diminuent) ou application d'un
//     livre enchanté (`StoredEnchantments`) sur tout item compatible ;
//   · fusion des enchantements : même niveau → +1 plafonné, sinon max ;
//     compatibilité avec le type d'item (`canEnchant`, ignorant en créatif et
//     sur un livre), incompatibilités entre enchantements (+1 chacune), coût
//     `poids de rareté × niveau` (1/2/4/8, divisé par 2 et au moins 1 pour un
//     livre), `i = 40` si la pile de gauche > 1 ;
//   · renommage : coût 1 si le nom change, retrait d'un nom personnalisé avec
//     un champ vide (`resetHoverName`), 50 caractères max ; un renommage seul
//     n'augmente pas `RepairCost` et son coût est plafonné à 39 ;
//   · pénalité de travaux antérieurs (`RepairCost` stocké, +1) sur les deux
//     entrées, `calculateIncreasedRepairCost` sauf renommage seul ;
//   · blocage Vanilla « trop cher » au-delà de 39 niveaux (sauf créatif).
//
// L'`ItemStack` du moteur reste `Copy` : le nom, les enchantements, le
// compteur de réparations, le trim, l'incassable et tous les autres champs
// de [`ItemMeta`] sont conservés dans [`AnvilItem::meta`], resynchronisé à
// chaque modification et reporté sur la pile rendue. Aucune UI, aucun texte,
// aucune dépendance au rendu.
//
// Écarts documentés :
//   · `AnvilMenu.createResult` vide l'emplacement de résultat quand le coût
//     dépasse 39 en survie ; ici `AnvilState` garde le résultat calculé (avec
//     son `xp_cost`) et `can_take` refuse la prise, afin que l'écran puisse
//     afficher le coût (rouge) comme `AnvilScreen.renderLabels` ;
//   · `AnvilMenu.itemName == null` (champ jamais édité) : le modèle Rust
//     utilise `name: None` pour « aucune modification » ; l'écran Vanilla
//     initialise le champ au nom affiché de l'item, ce qui équivaut à
//     `Some(nom_courant)` (sans coût). `Some("")`/blanc retire le nom ;
//   · `SharedConstants.filterText` est approché par le filtrage des
//     caractères de contrôle et la borne de 50 caractères ;
//   · l'usure de l'enclume à la prise (`12 %`, `AnvilBlock.damage`) et les
//     sons 1029/1030 sont câblés dans
//     `app::containers::finish_container_action` ; la chute d'enclume
//     (`AnvilBlock.falling`/`onLand`/`onBrokenAfterFall`) est câblée dans
//     `entity::falling_block` et `app::gameplay::update_falling_blocks`
//     (blessures `setHurtsEntities(2, 40)`, usure à l'impact, sons 1031/1029).

use crate::inventory::ItemStack;
use crate::minecraft_data::{
    are_compatible, can_enchant, enchantment, max_level, ArmorTrim, ItemMeta,
};

use super::enchanting::EnchantmentInstance;

/// Coût maximal autorisé en survie (Vanilla : « Too Expensive! » à 40).
pub const MAX_SURVIVAL_COST: i32 = 39;
/// `AnvilMenu.MAX_NAME_LENGTH` : longueur maximale du champ de renommage.
pub const MAX_NAME_LENGTH: usize = 50;
/// `AnvilMenu.onTake` : probabilité d'usure de l'enclume en survie (`0.12F`).
pub const ANVIL_DEGRADE_CHANCE: f32 = 0.12;

/// Résultat de `AnvilBlock.damage(state)` pour la casse par usage
/// (`AnvilMenu.onTake`) ou par chute.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnvilDamage {
    /// Le bloc n'est pas une enclume (`AnvilBlock.damage` renvoie `null`).
    NotAnvil,
    /// `anvil` → `chipped_anvil` (même `facing`).
    Chipped,
    /// `chipped_anvil` → `damaged_anvil` (même `facing`).
    Damaged,
    /// `damaged_anvil` → détruit (`removeBlock` + `levelEvent 1029`).
    Broken,
}

/// Nom du bloc suivant après usure, ou `None` pour destruction.
impl AnvilDamage {
    pub fn next_block(self) -> Option<&'static str> {
        match self {
            AnvilDamage::Chipped => Some("chipped_anvil"),
            AnvilDamage::Damaged => Some("damaged_anvil"),
            AnvilDamage::NotAnvil | AnvilDamage::Broken => None,
        }
    }
}

/// `AnvilBlock.damage(BlockState)` : transition d'usure selon le nom du bloc.
pub fn damage_anvil(block_name: &str) -> AnvilDamage {
    match block_name {
        "anvil" => AnvilDamage::Chipped,
        "chipped_anvil" => AnvilDamage::Damaged,
        "damaged_anvil" => AnvilDamage::Broken,
        _ => AnvilDamage::NotAnvil,
    }
}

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

    /// Resynchronise `meta` depuis les champs historiques en conservant tous
    /// les autres champs NBT de l'item (trim, incassable, teinte, carte,
    /// champs inconnus…) : l'enclume ne modifie que nom, enchantements,
    /// dégâts et `RepairCost`.
    fn rebuild_meta(&mut self) {
        let mut meta = self.meta.clone();
        meta.custom_name = self.name.clone();
        meta.damage = self.stack.damage as i32;
        meta.repair_cost = self.repair_count as i32;
        meta.enchantments = self
            .enchantments
            .iter()
            .map(|e| crate::minecraft_data::EnchantmentInstance::new(&e.id, e.level))
            .collect();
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
        let id = short_enchant(id);
        self.enchantments
            .iter()
            .find(|e| short_enchant(&e.id) == id)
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
    /// `AnvilMenu.repairItemCountCost` : nombre de matériaux consommés dans
    /// l'emplacement de droite (`0` = l'emplacement est vidé en entier).
    pub repair_item_count: u32,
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
    ///
    /// `AnvilMenu.setItemName` → `validateName` : un nom de plus de
    /// [`MAX_NAME_LENGTH`] caractères est refusé (l'ancien texte est
    /// conservé), et les caractères de contrôle sont filtrés.
    pub fn set_name(&mut self, name: Option<String>) {
        let name = name.map(|name| {
            name.chars()
                .filter(|c| !c.is_control())
                .collect::<String>()
        });
        if let Some(name) = &name {
            if name.chars().count() > MAX_NAME_LENGTH {
                return;
            }
        }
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

    /// Prend le résultat : débite `levels` (sauf créatif), vide l'emplacement
    /// de gauche, consomme `repair_item_count` exemplaires de droite pour une
    /// réparation avec matériau ou vide tout l'emplacement sinon
    /// (`AnvilMenu.onTake`), puis recalcule.
    pub fn take(&mut self, levels: &mut i32) -> Option<AnvilResult> {
        if !self.can_take(*levels) {
            return None;
        }
        let result = self.result.clone()?;
        if !self.creative {
            *levels -= result.xp_cost;
        }
        // `AnvilMenu.onTake` : `inputSlots.setItem(0, ItemStack.EMPTY)`.
        self.left = None;
        if result.repair_item_count > 0 {
            if let Some(right) = &mut self.right {
                let consumed = result.repair_item_count.min(right.stack.count as u32);
                if (right.stack.count as u32) > consumed {
                    right.stack.count -= consumed as u8;
                } else {
                    self.right = None;
                }
            }
        } else {
            self.right = None;
        }
        self.name = None;
        self.refresh();
        Some(result)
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
    let left_name = item_name(left.stack)?;
    let right_name = right.and_then(|r| item_name(r.stack));

    // `AnvilMenu.createResult` : `j` = pénalités de travaux antérieurs,
    // `i` = coût des opérations, `k` = coût du renommage seul (0 ou 1).
    let mut j = prior_work_penalty(left.repair_count);
    let mut i: i32 = 0;
    let mut k: i32 = 0;
    let mut repaired = false;
    let mut combined_branch = false;
    let mut repair_item_count: u32 = 0;
    let mut out = left.clone();

    if let Some(right) = right {
        j = j.saturating_add(prior_work_penalty(right.repair_count));
        // `flag` : livre enchanté non vide (`StoredEnchantments` unifiés dans
        // `enchantments` côté moteur).
        let flag = right_name == Some("enchanted_book") && !right.enchantments.is_empty();

        if left.stack.is_damageable() && is_repair_material(left.stack, right.stack) {
            let max = left.stack.max_damage() as u32;
            let mut l2 = (left.stack.damage as u32).min(max / 4);
            if l2 == 0 {
                return None;
            }
            let mut i3: u32 = 0;
            while l2 > 0 && i3 < right.stack.count as u32 {
                let damage = out.stack.damage as u32;
                out.stack.damage = damage.saturating_sub(l2) as u16;
                i += 1;
                i3 += 1;
                l2 = (out.stack.damage as u32).min(max / 4);
            }
            repair_item_count = i3;
            repaired = true;
        } else {
            // `!flag && (!itemstack1.is(itemstack2.getItem()) ||
            // !itemstack1.isDamageableItem())` → aucun résultat.
            if !flag && (!left.stack.same_kind(right.stack) || !left.stack.is_damageable()) {
                return None;
            }
            combined_branch = true;
            if left.stack.is_damageable() && !flag {
                let max = left.stack.max_damage() as u32;
                if max > 0 {
                    let remain_left = max.saturating_sub(left.stack.damage as u32);
                    let remain_right = max.saturating_sub(right.stack.damage as u32);
                    let bonus = max * 12 / 100;
                    let total = remain_left
                        .saturating_add(remain_right)
                        .saturating_add(bonus);
                    let l1 = max.saturating_sub(total);
                    if l1 < left.stack.damage as u32 {
                        out.stack.damage = l1 as u16;
                        i += 2;
                    }
                }
            }

            // Fusion des enchantements de droite (`EnchantmentHelper.
            // getEnchantments(itemstack2)`), avec compatibilités, plafond de
            // niveau et coût `rarityWeight × niveau` (÷2 livre enchanté).
            let mut map: Vec<EnchantmentInstance> = left.enchantments.clone();
            let mut flag2 = false;
            let mut flag3 = false;
            for inc in &right.enchantments {
                let id = short_enchant(&inc.id).to_string();
                let inc_level = inc.level.max(1);
                let existing = map
                    .iter()
                    .find(|e| short_enchant(&e.id) == id)
                    .map_or(0, |e| e.level);
                let mut j2 = if existing == inc_level {
                    inc_level + 1
                } else {
                    inc_level.max(existing)
                };
                // `enchantment.canEnchant(itemstack)` ; en créatif ou sur un
                // livre enchanté la compatibilité d'item est ignorée.
                let mut flag1 = can_enchant(left_name, &id);
                if left_name == "enchanted_book" {
                    flag1 = true;
                }
                for other in &map {
                    if short_enchant(&other.id) != id
                        && !are_compatible(&id, &other.id)
                    {
                        flag1 = false;
                        i += 1;
                    }
                }
                if !flag1 {
                    flag3 = true;
                } else {
                    flag2 = true;
                    let max = max_level(&id);
                    if max > 0 && j2 > max {
                        j2 = max;
                    }
                    if let Some(slot) = map.iter_mut().find(|e| short_enchant(&e.id) == id) {
                        slot.level = j2;
                    } else {
                        map.push(EnchantmentInstance::new(&id, j2));
                    }
                    let mut k3 = enchantment(&id).map(|e| e.anvil_cost).unwrap_or(1).max(1);
                    if flag {
                        k3 = (k3 / 2).max(1);
                    }
                    i = i.saturating_add(k3.saturating_mul(j2));
                    if left.stack.count > 1 {
                        i = 40;
                    }
                }
            }
            if flag3 && !flag2 {
                return None;
            }
            out.enchantments = map;
        }
    }

    // Renommage (`AnvilMenu.createResult`) : un nom non blanc différent du nom
    // affiché est appliqué ; un champ vide retire un nom personnalisé existant
    // (`resetHoverName`, coût 1). `rename = None` laisse le nom inchangé.
    let current_name = left.name.as_deref().unwrap_or("");
    match rename {
        Some(new_name) if !new_name.trim().is_empty() => {
            if new_name != current_name {
                out.name = Some(new_name.to_string());
                k = 1;
                i += 1;
            }
        }
        Some(_) if left.name.is_some() => {
            out.name = None;
            k = 1;
            i += 1;
        }
        _ => {}
    }

    if i <= 0 {
        return None;
    }

    let base_cost = j.saturating_add(i);
    // `if (k == i && k > 0 && this.cost.get() >= 40) this.cost.set(39)` :
    // un renommage seul reste toujours possible.
    let xp_cost = if k == i && k > 0 && base_cost >= 40 {
        39
    } else {
        base_cost
    };

    // `calculateIncreasedRepairCost` sur la base max des deux entrées, sauf
    // pour un renommage seul (`k == i`, `k > 0`) qui conserve la pénalité.
    let base_repair = left
        .repair_count
        .max(right.map_or(0, |r| r.repair_count));
    out.repair_count = if k != i || k == 0 {
        base_repair.saturating_mul(2).saturating_add(1)
    } else {
        base_repair
    };
    out.rebuild_meta();
    Some(AnvilResult {
        item: out,
        xp_cost,
        repaired,
        // `combined` signale une fusion de deux items (hors matériau).
        combined: combined_branch && !repaired,
        repair_item_count,
    })
}

fn short_enchant(id: &str) -> &str {
    id.strip_prefix("minecraft:").unwrap_or(id)
}

/// `AnvilMenu` : poids de rareté (`Rarity` → 1, 2, 4, 8), identique au coût
/// `anvil_cost` dérivé du poids du registre (`enchant.rs`).
fn enchantment_cost(id: &str) -> i32 {
    enchantment(id).map_or(1, |e| e.anvil_cost.max(1))
}

/// Vrai si `material` répare `item` (`Item.isValidRepairItem`) :
///   - `TieredItem` : `Tiers.X.getRepairIngredient()` ;
///   - `ArmorItem` : `ArmorMaterials.X.getRepairIngredient()` ;
///   - `ElytraItem` : `PHANTOM_MEMBRANE` ;
///   - `ShieldItem` : `#minecraft:planks`.
pub fn is_repair_material(item: ItemStack, material: ItemStack) -> bool {
    if !item.is_damageable() || material.is_empty() {
        return false;
    }
    let (Some(item_name), Some(material_name)) = (item_name(item), item_name(material)) else {
        return false;
    };
    let planks = material_name.ends_with("_planks");
    if item_name == "elytra" {
        return material_name == "phantom_membrane";
    }
    if item_name == "shield" {
        return planks;
    }
    // Outils et épées (`TieredItem` : `<tier>_<type>`).
    if crate::inventory::tool_info(item).is_some() {
        let tier = item_name.split('_').next().unwrap_or(item_name);
        return match tier {
            "wooden" => planks,
            "stone" => matches!(
                material_name,
                "cobblestone" | "cobbled_deepslate" | "blackstone"
            ),
            "iron" => material_name == "iron_ingot",
            "golden" => material_name == "gold_ingot",
            "diamond" => material_name == "diamond",
            "netherite" => material_name == "netherite_ingot",
            _ => false,
        };
    }
    // Pièces d'armure (`ArmorItem` : `<material>_helmet|chestplate|…`).
    if crate::inventory::armor_info(item).is_some() {
        let material_prefix = item_name
            .strip_suffix("_helmet")
            .or_else(|| item_name.strip_suffix("_chestplate"))
            .or_else(|| item_name.strip_suffix("_leggings"))
            .or_else(|| item_name.strip_suffix("_boots"))
            .unwrap_or("");
        return match material_prefix {
            "leather" => material_name == "leather",
            "chainmail" | "iron" => material_name == "iron_ingot",
            "golden" => material_name == "gold_ingot",
            "diamond" => material_name == "diamond",
            "netherite" => material_name == "netherite_ingot",
            // Prismarine nomme l'écaille « scute » ; Java `turtle_scute`.
            "turtle" => matches!(material_name, "scute" | "turtle_scute"),
            _ => false,
        };
    }
    false
}

fn item_name(stack: ItemStack) -> Option<&'static str> {
    if stack.is_empty() {
        return None;
    }
    if stack.item {
        crate::minecraft_data::item_name_by_id(stack.id as u32)
    } else {
        let name = crate::minecraft_data::block_name(stack.id);
        (!name.is_empty() && name != "?").then_some(name)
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
    fn usure_de_l_enclume_et_transitions_vanilla() {
        assert_eq!(damage_anvil("anvil"), AnvilDamage::Chipped);
        assert_eq!(damage_anvil("chipped_anvil"), AnvilDamage::Damaged);
        assert_eq!(damage_anvil("damaged_anvil"), AnvilDamage::Broken);
        assert_eq!(damage_anvil("stone"), AnvilDamage::NotAnvil);
        assert_eq!(AnvilDamage::Chipped.next_block(), Some("chipped_anvil"));
        assert_eq!(AnvilDamage::Broken.next_block(), None);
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
        // `k == i && k > 0` : un renommage seul n'augmente pas `RepairCost`.
        assert_eq!(result.item.repair_count, 2);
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
        // Durabilité combinée : `i += 2` ; sharpness COMMON (poids 1) au
        // niveau 3 : `i += 1 × 3` ; `j = 0` → 5 (`AnvilMenu.createResult`).
        assert_eq!(result.xp_cost, 5);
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
        // Réparation avec matériau : `j = 40`, `i = 1` → 41 (> 39).
        state.set_left(AnvilItem::new(damaged("diamond_sword", 400)).with_repair_count(40));
        state.set_right_stack(item("diamond", 1));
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
    fn renommage_seul_est_plafonne_a_39_et_vide_retire_le_nom() {
        if !data() {
            return;
        }
        // `k == i` : un renommage seul au-dessus de 39 est ramené à 39.
        let mut state = AnvilState::new();
        state.set_left(AnvilItem::new(item("diamond_sword", 1)).with_repair_count(40));
        state.set_name(Some("Encore possible".to_string()));
        let result = state.result().expect("renommage plafonné");
        assert_eq!(result.xp_cost, 39);

        // Un champ vide (`Some("")`) retire un nom personnalisé au coût de 1.
        let mut state = AnvilState::new();
        state.set_left(AnvilItem::new(item("diamond_sword", 1)).with_name("Ancien"));
        state.set_name(Some("   ".to_string()));
        let result = state.result().expect("retrait du nom");
        assert_eq!(result.item.name, None);
        assert_eq!(result.xp_cost, 1);
        // Un nom non blanc identique au nom courant ne coûte rien.
        let mut state = AnvilState::new();
        state.set_left(AnvilItem::new(item("diamond_sword", 1)).with_name("Ancien"));
        state.set_name(Some("Ancien".to_string()));
        assert!(state.result().is_none());
        // Longueur > 50 refusée (`validateName`).
        let mut state = AnvilState::new();
        state.set_left(AnvilItem::new(item("diamond_sword", 1)));
        let long = "a".repeat(MAX_NAME_LENGTH + 1);
        state.set_name(Some(long));
        assert_eq!(state.name, None);
    }

    #[test]
    fn livre_enchanté_applique_ses_enchantements_avec_cout_divise() {
        if !data() {
            return;
        }
        let mut book = AnvilItem::new(item("enchanted_book", 1));
        book = book.with_enchantment("sharpness", 2);
        let mut state = AnvilState::new();
        state.set_left_stack(item("diamond_sword", 1));
        state.set_right(book);
        let result = state.result().expect("livre appliqué à l'épée");
        assert!(!result.repaired);
        assert!(result.combined);
        assert_eq!(result.item.enchantment_level("sharpness"), 2);
        // COMMON 1, halved for book → max(1, 0) = 1 ; niveau 2 → coût 2.
        assert_eq!(result.xp_cost, 2);

        // Enchantement incompatible avec le type d'item → aucun résultat.
        let mut book = AnvilItem::new(item("enchanted_book", 1));
        book = book.with_enchantment("sharpness", 2);
        let mut state = AnvilState::new();
        state.set_left_stack(item("diamond_chestplate", 1));
        state.set_right(book);
        assert!(state.result().is_none(), "sharpness refuse sur plastron");

        // Rareté rare (anvil_cost 4) : halved → 2 par niveau pour un livre.
        let mut book = AnvilItem::new(item("enchanted_book", 1));
        book = book.with_enchantment("mending", 1);
        let mut state = AnvilState::new();
        state.set_left_stack(item("diamond_chestplate", 1));
        state.set_right(book);
        let result = state.result().expect("mending livre");
        assert_eq!(result.item.enchantment_level("mending"), 1);
        // mending est rare (anvil_cost 4) : livre → 2 × niveau 1 = 2.
        assert_eq!(result.xp_cost, 2);
    }

    #[test]
    fn livre_enchanté_incompatibilités_et_penalites() {
        if !data() {
            return;
        }
        // Épée sharpness 1 + livre fire_aspect (incompatible ? non) et
        // sharpness 1 + livre smite (incompatible avec sharpness).
        let mut left = AnvilItem::new(item("diamond_sword", 1)).with_enchantment("sharpness", 1);
        let mut book = AnvilItem::new(item("enchanted_book", 1)).with_enchantment("smite", 1);
        left = left.with_enchantment("unbreaking", 1);
        book = book.with_enchantment("unbreaking", 1);
        let mut state = AnvilState::new();
        state.set_left(left);
        state.set_right(book);
        let result = state.result().expect("smite refusé mais unbreaking passe");
        assert_eq!(result.item.enchantment_level("sharpness"), 1);
        assert_eq!(result.item.enchantment_level("smite"), 0);
        assert_eq!(result.item.enchantment_level("unbreaking"), 2);
        // incompatibilité smite/sharpness : +1 ; unbreaking livre (anvil_cost
        // 2/2=1) × niveau 2 = 2 → total 3.
        assert_eq!(result.xp_cost, 3);

        // Un livre dont tous les enchantements sont incompatibles : vide.
        let left = AnvilItem::new(item("diamond_sword", 1)).with_enchantment("sharpness", 1);
        let book = AnvilItem::new(item("enchanted_book", 1)).with_enchantment("smite", 1);
        let mut state = AnvilState::new();
        state.set_left(left);
        state.set_right(book);
        assert!(state.result().is_none());
    }

    #[test]
    fn take_laisse_les_materiaux_non_consumes_et_preserve_les_champs_meta() {
        if !data() {
            return;
        }
        // 400 dégâts → 2 diamants nécessaires sur une pile de 5 : il en reste 3.
        let mut state = AnvilState::new();
        let mut left = AnvilItem::new(damaged("diamond_sword", 400));
        left.meta.display_color = Some(0x123456);
        state.set_left(left);
        state.set_right_stack(item("diamond", 5));
        let result = state.result().expect("réparation").clone();
        assert_eq!(result.repair_item_count, 2);
        let mut levels = 10;
        state.take(&mut levels).expect("prise");
        assert_eq!(levels, 8);
        assert!(state.left.is_none());
        assert_eq!(state.right.as_ref().unwrap().stack.count, 3);
        let out = result.item;
        assert_eq!(
            out.meta().display_color,
            Some(0x123456),
            "les champs ItemMeta hors nom/enchantements sont préservés"
        );

        // Après prise avec un livre : l'emplacement de droite est vidé.
        let mut state = AnvilState::new();
        state.set_left_stack(item("diamond_sword", 1));
        let mut book = AnvilItem::new(item("enchanted_book", 1));
        book = book.with_enchantment("sharpness", 1);
        state.set_right(book);
        let mut levels = 10;
        let result = state.take(&mut levels).expect("livre");
        assert!(state.right.is_none());
        assert_eq!(result.repair_item_count, 0);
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
