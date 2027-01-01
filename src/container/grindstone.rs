// container/grindstone.rs - Logique pure de la meule.
//
// Portage fidèle de `GrindstoneMenu` (Minecraft Java 1.20.1) :
//   · deux entrées (0 = item, 1 = second item) et un résultat dérivé (2) ;
//   · réparation de deux items identiques endommageables
//     (`k + l + maxDamage * 5 / 100`) ;
//   · fusion des enchantements des deux entrées ;
//   · retrait de **tous les enchantements non maudits** du résultat ;
//   · conservation des malédictions (`binding_curse`, `vanishing_curse`) et
//     d'un éventuel nom personnalisé ;
//   · une livre enchantée sans malédiction redevient une livre simple ;
//   · expérience gagnée à la prise : `i1 = ceil(total / 2)` puis
//     `i1 + random.nextInt(i1)` (`GrindstoneMenu.getExperienceAmount`) ; le
//     tirage est effectué par l'App au drainage (`Container::pending_xp_rolls`)
//     pour garder la meule pure et sans RNG.
//
// `ItemStack` reste `Copy` : les enchantements/dégâts/noms vivent dans
// `ItemMeta`, stockée à côté de chaque entrée et du résultat.

use crate::inventory::ItemStack;
use crate::minecraft_data::ItemMeta;

/// Indices Vanilla (`GrindstoneMenu.INPUT_SLOT` / `ADDITIONAL_SLOT` /
/// `RESULT_SLOT`).
pub const INPUT_SLOT: usize = 0;
pub const ADDITIONAL_SLOT: usize = 1;
pub const RESULT_SLOT: usize = 2;

/// Malédictions Vanilla 1.20.1 (`Enchantment.isCurse`).
pub const CURSES: [&str; 2] = ["binding_curse", "vanishing_curse"];

/// État de la meule : deux entrées + résultat dérivé.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrindstoneState {
    pub input: ItemStack,
    pub input_meta: Option<ItemMeta>,
    pub additional: ItemStack,
    pub additional_meta: Option<ItemMeta>,
    pub result: ItemStack,
    pub result_meta: Option<ItemMeta>,
    /// Expérience de base `i1 = ceil(total / 2)` de `getExperienceAmount` ;
    /// le bonus `nextInt(i1)` est tiré à la prise par l'App.
    pub xp: i32,
}

impl Default for GrindstoneState {
    fn default() -> Self {
        Self::new()
    }
}

impl GrindstoneState {
    pub fn new() -> Self {
        Self {
            input: ItemStack::EMPTY,
            input_meta: None,
            additional: ItemStack::EMPTY,
            additional_meta: None,
            result: ItemStack::EMPTY,
            result_meta: None,
            xp: 0,
        }
    }

    /// Écrit une entrée (`0` ou `1`) avec ses métadonnées, puis recalcule.
    pub fn set_slot(&mut self, slot: usize, stack: ItemStack, meta: Option<ItemMeta>) {
        if slot == INPUT_SLOT {
            self.input = stack;
            self.input_meta = meta;
        } else if slot == ADDITIONAL_SLOT {
            self.additional = stack;
            self.additional_meta = meta;
        }
        self.refresh();
    }

    /// Pile d'une entrée (`0`/`1`).
    pub fn slot_stack(&self, slot: usize) -> ItemStack {
        match slot {
            INPUT_SLOT => self.input,
            ADDITIONAL_SLOT => self.additional,
            _ => ItemStack::EMPTY,
        }
    }

    pub fn slot_meta(&self, slot: usize) -> Option<&ItemMeta> {
        match slot {
            INPUT_SLOT => self.input_meta.as_ref(),
            ADDITIONAL_SLOT => self.additional_meta.as_ref(),
            _ => None,
        }
    }

    /// `GrindstoneMenu.createResult`.
    pub fn refresh(&mut self) {
        self.result = ItemStack::EMPTY;
        self.result_meta = None;
        self.xp = 0;

        let a = self.input;
        let b = self.additional;
        let flag = !a.is_empty() || !b.is_empty();
        let flag1 = !a.is_empty() && !b.is_empty();
        if !flag {
            return;
        }
        let a_meta = self.input_meta.clone().unwrap_or_default();
        let b_meta = self.additional_meta.clone().unwrap_or_default();
        let flag2 = (!a.is_empty() && !is_enchanted_book(a) && !is_enchanted(&a_meta))
            || (!b.is_empty() && !is_enchanted_book(b) && !is_enchanted(&b_meta));
        if a.count > 1 || b.count > 1 || (!flag1 && flag2) {
            return;
        }

        let mut count = 1u8;
        let mut damage = 0u16;
        let mut merged = a;
        let mut merged_meta = a_meta.clone();

        if flag1 {
            if !a.same_kind(b) {
                return;
            }
            let max = a.max_damage() as i32;
            let k = max - a.damage as i32;
            let l = max - b.damage as i32;
            let repaired = k + l + max * 5 / 100;
            damage = (max - repaired).max(0) as u16;
            merged_meta = merge_enchantments(&a, &a_meta, &b_meta);
            merged = a;
            // `ItemStack.matches(itemstack, itemstack1)` : même item, même
            // compte et mêmes métadonnées (pour deux items non endommageables).
            if !merged.is_damageable() {
                if !stack_matches(a, &a_meta, b, &b_meta) {
                    return;
                }
                count = 2;
            }
        } else {
            let first = !a.is_empty();
            damage = if first { a.damage } else { b.damage };
            merged = if first { a } else { b };
            merged_meta = if first {
                a_meta.clone()
            } else {
                b_meta.clone()
            };
        }

        let (result, meta) = remove_non_curses(merged, &merged_meta, damage, count);
        self.result = result;
        self.result_meta = meta;
        self.xp = experience_amount(&a_meta, &b_meta);
    }

    /// `ResultSlot.onTake` : les deux entrées sont vidées et l'expérience est
    /// créditée. Renvoie `(pile, métadonnées, xp)`.
    pub fn take(&mut self) -> Option<(ItemStack, Option<ItemMeta>, i32)> {
        if self.result.is_empty() {
            return None;
        }
        let out = (self.result, self.result_meta.clone(), self.xp);
        self.input = ItemStack::EMPTY;
        self.input_meta = None;
        self.additional = ItemStack::EMPTY;
        self.additional_meta = None;
        self.result = ItemStack::EMPTY;
        self.result_meta = None;
        self.xp = 0;
        Some(out)
    }
}

/// Vrai si la pile porte au moins un enchantement (`ItemStack.isEnchanted`).
pub fn is_enchanted(meta: &ItemMeta) -> bool {
    !meta.enchantments.is_empty()
}

fn is_enchanted_book(stack: ItemStack) -> bool {
    item_name(stack) == Some("enchanted_book")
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

fn is_curse(id: &str) -> bool {
    let id = id.strip_prefix("minecraft:").unwrap_or(id);
    CURSES.contains(&id)
}

/// `GrindstoneMenu.mergeEnchants` : copie de la première entrée, puis ajout
/// des enchantements de la seconde absents de la première (les malédictions ne
/// sont ajoutées que si elles manquent ; Vanilla appelle `enchant` qui remplace
/// la même clé).
fn merge_enchantments(
    first: &ItemStack,
    first_meta: &ItemMeta,
    second_meta: &ItemMeta,
) -> ItemMeta {
    let mut out = first_meta.clone();
    out.damage = first.damage as i32;
    for enchantment in &second_meta.enchantments {
        if !is_curse(&enchantment.id) || out.level(&enchantment.id) == 0 {
            // Remplace un éventuel niveau existant (comme `ItemStack.enchant`).
            if let Some(slot) = out
                .enchantments
                .iter_mut()
                .find(|e| e.id.eq_ignore_ascii_case(&enchantment.id))
            {
                slot.level = enchantment.level;
            } else {
                out.enchantments.push(enchantment.clone());
            }
        }
    }
    out
}

/// `GrindstoneMenu.removeNonCurses` : garde les malédictions, remet la
/// durabilité, efface la pénalité de travail puis la réapplique par
/// malédiction (`2 * base + 1`).
fn remove_non_curses(
    base: ItemStack,
    base_meta: &ItemMeta,
    damage: u16,
    count: u8,
) -> (ItemStack, Option<ItemMeta>) {
    let mut stack = base;
    stack.count = count;
    stack.damage = damage;

    let curses: Vec<_> = base_meta
        .enchantments
        .iter()
        .filter(|e| is_curse(&e.id))
        .cloned()
        .collect();

    let mut meta = ItemMeta {
        enchantments: curses,
        custom_name: base_meta.custom_name.clone(),
        lore: base_meta.lore.clone(),
        display_color: base_meta.display_color,
        damage: damage as i32,
        repair_cost: 0,
        trim: base_meta.trim.clone(),
        unbreakable: base_meta.unbreakable,
        hide_flags: base_meta.hide_flags,
        map_id: base_meta.map_id,
        map_scale_direction: base_meta.map_scale_direction,
        map_to_lock: base_meta.map_to_lock,
        patterns: base_meta.patterns.clone(),
        shield_base: base_meta.shield_base,
        // La meule retire les enchantements : les projectiles chargés d'une
        // arbalète ne survivent pas (`Charged`/`ChargedProjectiles` remis à
        // zéro, comme une pile réinitialisée).
        charged: false,
        charged_projectiles: Vec::new(),
        // La meule ne touche pas au NBT `Fireworks`/`Explosion` (items non
        // enchantables) : les conserver évite de perdre le tag.
        fireworks: base_meta.fireworks.clone(),
        firework_explosion: base_meta.firework_explosion.clone(),
        potion: base_meta.potion.clone(),
        custom_potion_effects: base_meta.custom_potion_effects.clone(),
        custom_potion_color: base_meta.custom_potion_color,
        stew_effects: base_meta.stew_effects.clone(),
        // Livres : la meule ne traite pas ces items, mais on conserve les
        // champs pour un aller-retour sans perte.
        book_pages: base_meta.book_pages.clone(),
        book_title: base_meta.book_title.clone(),
        book_author: base_meta.book_author.clone(),
        book_generation: base_meta.book_generation,
        book_resolved: base_meta.book_resolved,
        block_entity_items: base_meta.block_entity_items.clone(),
        block_entity_record: base_meta.block_entity_record.clone(),
        block_entity_book: base_meta.block_entity_book.clone(),
        bundle_items: base_meta.bundle_items.clone(),
        skull_owner_nbt: base_meta.skull_owner_nbt.clone(),
        note_block_sound: base_meta.note_block_sound.clone(),
        sherds: base_meta.sherds.clone(),
        lock: base_meta.lock.clone(),
        bucket_tag: base_meta.bucket_tag.clone(),
        instrument: base_meta.instrument.clone(),
        // Tags de boussole magnétisée (`CompassItem`) : hors enchantements,
        // conservés par `GrindstoneMenu.removeNonCurses` (copie du tag).
        lodestone_pos: base_meta.lodestone_pos,
        lodestone_dimension: base_meta.lodestone_dimension.clone(),
        lodestone_tracked: base_meta.lodestone_tracked,
        // Variantes NBT `EntityTag`/`BlockStateTag` : hors enchantements,
        // conservées par la copie du tag dans `GrindstoneMenu.removeNonCurses`.
        painting_variant: base_meta.painting_variant.clone(),
        entity_tag_nbt: base_meta.entity_tag_nbt.clone(),
        beehive_bees_nbt: base_meta.beehive_bees_nbt.clone(),
        beehive_honey_level: base_meta.beehive_honey_level,
        block_state_level: base_meta.block_state_level,
        debug_properties: base_meta.debug_properties.clone(),
    };
    // `AnvilMenu.calculateIncreasedRepairCost` : base * 2 + 1, appliqué une
    // fois par malédiction (la base est relue après chaque écriture).
    for _ in 0..meta.enchantments.len() {
        meta.repair_cost = meta.repair_cost.saturating_mul(2).saturating_add(1);
    }

    // Une livre enchantée sans malédiction redevient une livre simple, en
    // conservant son nom personnalisé.
    if is_enchanted_book(stack) && meta.enchantments.is_empty() {
        if let Some(id) = crate::minecraft_data::item_id_u16("book") {
            stack = ItemStack::new_item(id, count);
            stack.damage = 0;
            meta.damage = 0;
        }
    }

    if meta.is_empty() {
        (stack, None)
    } else {
        (stack, Some(meta))
    }
}

/// `ItemStack.matches` : même item, même compte, même durabilité et mêmes
/// métadonnées (nom, enchantements, trim, incassable).
fn stack_matches(a: ItemStack, a_meta: &ItemMeta, b: ItemStack, b_meta: &ItemMeta) -> bool {
    a.same_kind(b) && a.count == b.count && a.damage == b.damage && a_meta == b_meta
}

/// Partie déterministe de `getExperienceAmount` : somme des `getMinCost` des
/// enchantements non maudits (coût propre au registre, cf.
/// `minecraft_data::min_cost`), divisée par deux et arrondie au supérieur.
///
/// Vanilla ajoute `random.nextInt(i1)` orbes à la prise ; la meule reste pure
/// et expose `i1` (`xp`), l'App tire le bonus via `Container::pending_xp_rolls`.
fn experience_amount(first: &ItemMeta, second: &ItemMeta) -> i32 {
    let mut total = 0;
    for meta in [first, second] {
        for enchantment in &meta.enchantments {
            if !is_curse(&enchantment.id) {
                total += crate::minecraft_data::min_cost(
                    &enchantment.id,
                    enchantment.level.max(1),
                );
            }
        }
    }
    if total > 0 {
        (total + 1) / 2
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::minecraft_data::EnchantmentInstance;

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn item(name: &str, count: u8) -> ItemStack {
        let id = crate::minecraft_data::item_id_u16(name)
            .unwrap_or_else(|| panic!("item `{name}` absent"));
        ItemStack::new_item(id, count)
    }

    fn meta(enchantments: &[(&str, i32)]) -> ItemMeta {
        let mut meta = ItemMeta::default();
        for (id, level) in enchantments {
            meta.enchantments.push(EnchantmentInstance::new(id, *level));
        }
        meta
    }

    #[test]
    fn reparation_de_deux_items_identiques() {
        data();
        let mut state = GrindstoneState::new();
        let mut a = item("iron_sword", 1);
        a.damage = 100;
        let mut b = item("iron_sword", 1);
        b.damage = 50;
        state.set_slot(0, a, Some(meta(&[("sharpness", 3)])));
        state.set_slot(1, b, Some(meta(&[("unbreaking", 2), ("binding_curse", 1)])));

        // 150 + 200 + 250 * 5 / 100 = 362 → durabilité pleine (0 dégât).
        assert_eq!(state.result, item("iron_sword", 1));
        assert_eq!(state.result.damage, 0);
        // Les enchantements non maudits sont retirés, la malédiction reste.
        let result_meta = state.result_meta.expect("métadonnées du résultat");
        assert_eq!(result_meta.enchantments.len(), 1);
        assert_eq!(result_meta.enchantments[0].id, "binding_curse");
        assert_eq!(result_meta.repair_cost, 1, "2 * 0 + 1 par malédiction");
    }

    #[test]
    fn livre_enchantée_sans_malediction_redevient_livre() {
        data();
        let mut state = GrindstoneState::new();
        state.set_slot(
            0,
            item("enchanted_book", 1),
            Some(meta(&[("mending", 1), ("unbreaking", 2)])),
        );
        assert_eq!(state.result, item("book", 1));
        assert!(state.result_meta.is_none());
        assert!(state.xp > 0);
    }

    #[test]
    fn livre_enchantée_avec_malediction_reste_livre_enchantée() {
        data();
        let mut state = GrindstoneState::new();
        state.set_slot(
            0,
            item("enchanted_book", 1),
            Some(meta(&[("vanishing_curse", 1), ("mending", 1)])),
        );
        assert_eq!(state.result, item("enchanted_book", 1));
        let result_meta = state.result_meta.expect("métadonnées");
        assert_eq!(result_meta.enchantments.len(), 1);
        assert_eq!(result_meta.enchantments[0].id, "vanishing_curse");
    }

    #[test]
    fn deux_livres_enchantees_identiques_donnent_deux_livres() {
        data();
        let mut state = GrindstoneState::new();
        let enchantments = meta(&[("mending", 1)]);
        let book = item("enchanted_book", 1);
        state.set_slot(0, book, Some(enchantments.clone()));
        state.set_slot(1, book, Some(enchantments));
        // `removeNonCurses` : une livre enchantée sans malédiction redevient
        // une livre simple, avec le compte fusionné (2).
        assert_eq!(state.result, item("book", 2));
        assert!(state.result_meta.is_none());
    }

    #[test]
    fn pile_multiple_refusee() {
        data();
        let mut state = GrindstoneState::new();
        state.set_slot(0, item("iron_sword", 2), None);
        assert!(state.result.is_empty());
    }

    #[test]
    fn prise_vide_les_deux_entrees_et_credite_xp() {
        data();
        let mut state = GrindstoneState::new();
        let mut a = item("iron_sword", 1);
        a.damage = 10;
        state.set_slot(0, a, Some(meta(&[("sharpness", 1)])));
        let mut b = item("iron_sword", 1);
        b.damage = 20;
        state.set_slot(1, b, None);
        let xp = state.xp;
        assert!(xp > 0);
        let (out, _, taken_xp) = state.take().expect("résultat");
        assert_eq!(out, item("iron_sword", 1));
        assert_eq!(taken_xp, xp);
        assert!(state.input.is_empty() && state.additional.is_empty());
        assert!(state.result.is_empty());
        assert!(state.take().is_none());
    }
}
