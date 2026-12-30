// container/stations.rs - Câblage des stations artisanales Vanilla
// (table d'enchantement, alambic, tailleur de pierre, table de forge,
// enclume, meule, métier à tisser et table de cartographie) sur la logique
// pure de `enchanting.rs`, `brewing.rs`, `stonecutter.rs`, `smithing.rs`,
// `anvil.rs`, `grindstone.rs`, `loom.rs` et `cartography.rs`.
//
// Les slots suivent les `*Menu` Vanilla 1.20.1 :
//   · `EnchantmentMenu`    : item (0), lapis (1), 3 offres (boutons) ;
//   · `BrewingStandMenu`   : 3 fioles (0..3), ingrédient (3), carburant (4) ;
//   · `StonecutterMenu`    : entrée (0), résultat (1), liste de recettes ;
//   · `SmithingMenu`       : modèle (0), base (1), addition (2), résultat (3) ;
//   · `AnvilMenu`          : gauche (0), droite (1), résultat (2) ;
//   · `GrindstoneMenu`     : item (0), second item (1), résultat (2) ;
//   · `LoomMenu`           : bannière (0), teinture (1), motif (2),
//                            résultat (3) + grille de motifs (boutons) ;
//   · `CartographyTableMenu` : carte (0), addition (1), résultat (2).
//
// **Persistance des métadonnées** : ces stations n'ont pas de block entity
// sauvegardé, et à la fermeture leur contenu est rendu au joueur. Les
// enchantements/noms/trims sont portés par la table latérale `ItemMeta`
// (item de la table, entrées d'enclume, base de forge) et suivent la pile
// rendue à l'inventaire — `ItemStack` reste `Copy`.

use super::anvil::{AnvilItem, AnvilResult};
use super::brewing::{self, BrewedPotion};
use super::enchanting::EnchantmentInstance;
use super::smithing::{SmithingOutput, SmithingState};
use super::stonecutter::StonecutterState;
use super::{click_slot, move_item_stack_to, Container, ContainerKind, SlotRef};
use crate::inventory::{Inventory, ItemStack};
use crate::world::block_entity::Pos;

/// Nombre de slots « conteneur » d'une station dans l'ordre du menu.
pub fn station_slot_count(kind: ContainerKind) -> usize {
    match kind {
        ContainerKind::Enchanting => 2,
        ContainerKind::Brewing => 5,
        ContainerKind::Stonecutter => 2,
        ContainerKind::Smithing => 4,
        ContainerKind::Anvil => 3,
        ContainerKind::Grindstone => 3,
        ContainerKind::Loom => 4,
        ContainerKind::CartographyTable => 3,
        _ => 0,
    }
}

impl Container {
    pub fn new_enchanting(pos: Pos) -> Self {
        let mut c = Self::new(ContainerKind::Enchanting);
        c.enchanting_pos = Some(pos);
        c
    }

    pub fn new_brewing(pos: Pos) -> Self {
        let mut c = Self::new(ContainerKind::Brewing);
        c.brewing_pos = Some(pos);
        c.custom_title = crate::world::block_entity::container_custom_name(pos);
        c
    }

    pub fn new_stonecutter(pos: Pos) -> Self {
        let mut c = Self::new(ContainerKind::Stonecutter);
        c.stonecutter_pos = Some(pos);
        c
    }

    pub fn new_smithing(pos: Pos) -> Self {
        let mut c = Self::new(ContainerKind::Smithing);
        c.smithing_pos = Some(pos);
        c
    }

    pub fn new_anvil(pos: Pos) -> Self {
        let mut c = Self::new(ContainerKind::Anvil);
        c.anvil_pos = Some(pos);
        c
    }

    pub fn new_grindstone(pos: Pos) -> Self {
        let mut c = Self::new(ContainerKind::Grindstone);
        c.grindstone_pos = Some(pos);
        c
    }

    pub fn new_loom(pos: Pos) -> Self {
        let mut c = Self::new(ContainerKind::Loom);
        c.loom_pos = Some(pos);
        c
    }

    pub fn new_cartography_table(pos: Pos) -> Self {
        let mut c = Self::new(ContainerKind::CartographyTable);
        c.cartography_pos = Some(pos);
        c
    }

    /// Renseigne le contexte de la table d'enchantement (bibliothèques
    /// comptées dans le monde, niveaux et mode créatif du joueur).
    pub fn set_enchanting_context(&mut self, bookshelves: usize, levels: i32, creative: bool) {
        self.levels = levels;
        self.enchanting.set_levels(levels);
        self.enchanting.set_creative(creative);
        self.enchanting.set_bookshelves(bookshelves);
    }

    /// Pile d'un slot de station (lecture).
    pub fn station_slot_stack(&self, slot: SlotRef) -> ItemStack {
        match slot {
            SlotRef::EnchantItem => self.enchanting.item,
            SlotRef::EnchantLapis => self.enchanting.lapis,
            SlotRef::EnchantOffer(_) => ItemStack::EMPTY,
            SlotRef::Brew(i) if i < 3 => self.brewing.slot_stack(i),
            SlotRef::Brew(3) => self.brewing.ingredient,
            SlotRef::Brew(4) => self.brewing.fuel,
            SlotRef::Brew(_) => ItemStack::EMPTY,
            SlotRef::StonecutterInput => self.stonecutter.input,
            SlotRef::StonecutterResult => self.stonecutter.result().unwrap_or(ItemStack::EMPTY),
            SlotRef::StonecutterRecipe(i) => self
                .stonecutter
                .recipes
                .get(i)
                .copied()
                .unwrap_or(ItemStack::EMPTY),
            SlotRef::Smithing(0) => self.smithing.template,
            SlotRef::Smithing(1) => self.smithing.base,
            SlotRef::Smithing(2) => self.smithing.addition,
            SlotRef::Smithing(3) => self
                .smithing
                .result()
                .map(SmithingOutput::stack)
                .unwrap_or(ItemStack::EMPTY),
            SlotRef::Smithing(_) => ItemStack::EMPTY,
            SlotRef::AnvilLeft => self
                .anvil
                .left
                .as_ref()
                .map(|i| i.stack)
                .unwrap_or(ItemStack::EMPTY),
            SlotRef::AnvilRight => self
                .anvil
                .right
                .as_ref()
                .map(|i| i.stack)
                .unwrap_or(ItemStack::EMPTY),
            SlotRef::AnvilResult => self
                .anvil
                .result()
                .map(|r| r.item.stack)
                .unwrap_or(ItemStack::EMPTY),
            SlotRef::Grindstone(0) => self.grindstone.input,
            SlotRef::Grindstone(1) => self.grindstone.additional,
            SlotRef::Grindstone(_) => self.grindstone.result,
            SlotRef::Loom(0) => self.loom.banner,
            SlotRef::Loom(1) => self.loom.dye,
            SlotRef::Loom(2) => self.loom.pattern,
            SlotRef::Loom(_) => self.loom.result,
            SlotRef::LoomPattern(_) => ItemStack::EMPTY,
            SlotRef::Cartography(0) => self.cartography.map,
            SlotRef::Cartography(1) => self.cartography.additional,
            SlotRef::Cartography(_) => self.cartography.result,
            _ => ItemStack::EMPTY,
        }
    }

    /// `Slot.mayPlace` d'une station.
    pub fn station_may_place(&self, slot: SlotRef, stack: ItemStack) -> bool {
        if stack.is_empty() {
            return false;
        }
        match slot {
            SlotRef::EnchantItem => is_enchantable(stack),
            SlotRef::EnchantLapis => item_name(stack) == Some("lapis_lazuli"),
            SlotRef::EnchantOffer(_) => false,
            SlotRef::Brew(i) if i < 3 => {
                brewing::is_potion(stack) || brewing::is_glass_bottle(stack)
            }
            SlotRef::Brew(3) => brewing::is_ingredient(stack),
            SlotRef::Brew(4) => brewing::is_fuel(stack),
            SlotRef::Brew(_) => false,
            SlotRef::StonecutterInput => !super::stonecutter::recipes_for(stack).is_empty(),
            SlotRef::StonecutterResult | SlotRef::StonecutterRecipe(_) => false,
            SlotRef::Smithing(0..=2) => true,
            SlotRef::Smithing(_) => false,
            SlotRef::AnvilLeft | SlotRef::AnvilRight => true,
            SlotRef::AnvilResult => false,
            // `GrindstoneMenu` : endommageable, livre enchantée ou enchanté
            // (le NBT d'enchantement n'est pas porté par `ItemStack` ; la
            // livre enchantée et les items endommageables couvrent le dépôt
            // direct, le NBT est réconcilié ensuite).
            SlotRef::Grindstone(0..=1) => {
                stack.is_damageable() || item_name(stack) == Some("enchanted_book")
            }
            SlotRef::Grindstone(_) => false,
            SlotRef::Loom(0) => super::loom::is_banner(stack),
            SlotRef::Loom(1) => super::loom::is_dye(stack),
            SlotRef::Loom(2) => super::loom::is_pattern_item(stack),
            SlotRef::Loom(_) | SlotRef::LoomPattern(_) => false,
            SlotRef::Cartography(0) => super::cartography::is_filled_map(stack),
            SlotRef::Cartography(1) => super::cartography::is_additional(stack),
            SlotRef::Cartography(_) => false,
            _ => false,
        }
    }

    /// Écrit une pile dans un slot de station (les slots de résultat sont
    /// dérivés et ignorent l'écriture).
    pub fn station_set_slot(&mut self, slot: SlotRef, stack: ItemStack) {
        match slot {
            SlotRef::EnchantItem => self.enchanting.set_item(stack),
            SlotRef::EnchantLapis => self.enchanting.set_lapis(stack),
            SlotRef::Brew(i) if i < 3 => {
                if stack.is_empty() {
                    self.brewing.clear_slot(i);
                } else if self
                    .brewing
                    .bottle(i)
                    .is_some_and(|current| current.to_stack().same_kind(stack))
                {
                    // Même item potion/splash/lingering : ne pas rétrograder
                    // l'effet en eau lors d'une réécriture de tous les slots
                    // (quick move) ; le tag `Potion` est réconcilié à part.
                } else if brewing::is_glass_bottle(stack) {
                    self.brewing.set_glass_bottle(i, true);
                } else {
                    self.brewing.set_bottle(i, potion_from_stack(stack));
                }
            }
            SlotRef::Brew(3) => self.brewing.set_ingredient(stack),
            SlotRef::Brew(4) => self.brewing.set_fuel(stack),
            SlotRef::StonecutterInput => self.stonecutter.set_input(stack),
            SlotRef::Smithing(0) => {
                self.smithing.template = stack;
                self.smithing.refresh();
            }
            SlotRef::Smithing(1) => {
                self.smithing.base = stack;
                self.smithing.refresh();
            }
            SlotRef::Smithing(2) => {
                self.smithing.addition = stack;
                self.smithing.refresh();
            }
            SlotRef::AnvilLeft => {
                let item = self.anvil_item(true, stack);
                self.anvil.set_left(item);
            }
            SlotRef::AnvilRight => {
                let item = self.anvil_item(false, stack);
                self.anvil.set_right(item);
            }
            SlotRef::Grindstone(i @ 0..=1) => {
                let meta = self
                    .grindstone
                    .slot_stack(i)
                    .same_kind(stack)
                    .then(|| self.grindstone.slot_meta(i).cloned())
                    .flatten();
                self.grindstone.set_slot(i, stack, meta);
            }
            SlotRef::Loom(0) => self.loom.set_slot(0, stack),
            SlotRef::Loom(1) => self.loom.set_slot(1, stack),
            SlotRef::Loom(2) => self.loom.set_slot(2, stack),
            SlotRef::Cartography(0) => self.cartography.set_slot(0, stack),
            SlotRef::Cartography(1) => self.cartography.set_slot(1, stack),
            _ => {}
        }
    }

    /// Clic (`ClickType.PICKUP`) sur un slot de station.
    pub fn station_click(&mut self, slot: SlotRef, right: bool, _inv: &mut Inventory) {
        match slot {
            SlotRef::EnchantOffer(i) => {
                if !right {
                    self.apply_enchantment(i);
                }
            }
            SlotRef::StonecutterRecipe(i) => {
                self.stonecutter.select(i);
            }
            SlotRef::StonecutterResult => {
                if !right {
                    self.take_stonecutter_result();
                }
            }
            SlotRef::Smithing(3) => {
                if !right {
                    self.take_smithing_result();
                }
            }
            SlotRef::AnvilResult => {
                if !right {
                    self.take_anvil_result();
                }
            }
            SlotRef::Grindstone(2) => {
                if !right {
                    self.take_grindstone_result();
                }
            }
            SlotRef::LoomPattern(i) => {
                if !right {
                    self.loom.select(i);
                }
            }
            SlotRef::Loom(3) => {
                if !right {
                    self.take_loom_result();
                }
            }
            SlotRef::Cartography(2) => {
                if !right {
                    self.take_cartography_result();
                }
            }
            _ => {
                let mut s = self.station_slot_stack(slot);
                if !self.cursor.is_empty() && !self.station_may_place(slot, self.cursor) {
                    // `GrindstoneMenu` accepte aussi un item enchanté non
                    // endommageable (`stack.isEnchanted()`) : le NBT est porté
                    // par `cursor_meta`, absent de `ItemStack`.
                    let enchanted = matches!(slot, SlotRef::Grindstone(0..=1))
                        && self
                            .cursor_meta
                            .as_ref()
                            .is_some_and(super::grindstone::is_enchanted);
                    if !enchanted {
                        return;
                    }
                }
                click_slot(&mut s, &mut self.cursor, right);
                self.station_set_slot(slot, s);
            }
        }
    }

    /// Applique une offre d'enchantement (lapis + niveaux), puis régénère les
    /// trois offres (Vanilla incrémente `enchantmentSeed`).
    pub fn apply_enchantment(&mut self, slot: usize) -> Option<Vec<EnchantmentInstance>> {
        let applied = self.enchanting.apply(slot)?;
        self.levels = self.enchanting.levels;
        self.enchanting.seed = self.enchanting.seed.wrapping_add(1);
        self.enchanting.refresh();
        Some(applied)
    }

    /// Prend le résultat du tailleur de pierre (consomme une entrée).
    pub fn take_stonecutter_result(&mut self) -> Option<ItemStack> {
        let result = self.stonecutter.result()?;
        if !self.cursor_can_hold(result) {
            return None;
        }
        let out = self.stonecutter.craft()?;
        self.push_cursor(out);
        Some(out)
    }

    /// Prend le résultat de la table de forge (consomme les trois entrées).
    pub fn take_smithing_result(&mut self) -> Option<SmithingOutput> {
        let stack = self.smithing.result()?.stack();
        if !self.cursor_can_hold(stack) {
            return None;
        }
        let output = self.smithing.take_result()?;
        self.push_cursor(output.stack());
        Some(output)
    }

    /// Prend le résultat de l'enclume : débite les niveaux (`Container::levels`,
    /// miroir de `Experience.level`), sauf en créatif, puis pousse l'item sur le
    /// curseur.
    pub fn take_anvil_result(&mut self) -> Option<AnvilResult> {
        let stack = self.anvil.result()?.item.stack;
        if !self.cursor_can_hold(stack) {
            return None;
        }
        let mut levels = self.levels;
        let result = self.anvil.take(&mut levels)?;
        self.levels = levels;
        self.push_cursor(result.item.stack);
        Some(result)
    }

    /// Prend le résultat de la meule : les deux entrées sont vidées et
    /// l'expérience de base est créditée (`GrindstoneMenu` `onTake`).
    pub fn take_grindstone_result(&mut self) -> Option<ItemStack> {
        if self.grindstone.result.is_empty() || !self.cursor_can_hold(self.grindstone.result) {
            return None;
        }
        let (out, _meta, xp) = self.grindstone.take()?;
        if xp > 0 {
            self.pending_xp += xp;
            self.pending_xp_rolls.push(xp);
        }
        self.push_cursor(out);
        Some(out)
    }

    /// Prend le résultat du métier à tisser : consomme une bannière et une
    /// teinture (pas le motif).
    pub fn take_loom_result(&mut self) -> Option<ItemStack> {
        if self.loom.result.is_empty() || !self.cursor_can_hold(self.loom.result) {
            return None;
        }
        // `BlockItem.setBlockEntityData` : le résultat porte ses motifs.
        let meta = self.loom.result_meta.clone();
        let out = self.loom.take()?;
        self.cursor_meta = meta;
        self.push_cursor(out);
        Some(out)
    }

    /// Prend le résultat de la table de cartographie : consomme une carte et
    /// une addition.
    pub fn take_cartography_result(&mut self) -> Option<ItemStack> {
        if self.cartography.result.is_empty() || !self.cursor_can_hold(self.cartography.result) {
            return None;
        }
        let (out, data) = self.cartography.take()?;
        // `MapItem.storeMapData` : la pile résultat porte l'id de carte réel
        // (nouvelle carte après zoom/verrou, même id pour une copie).
        if let Some(d) = data {
            self.cursor_meta = Some(crate::minecraft_data::ItemMeta::with_map_id(d.id));
        }
        self.push_cursor(out);
        Some(out)
    }

    /// Défilement de la grille de motifs du métier à tisser.
    pub fn loom_scroll(&mut self, delta: f32) -> bool {
        self.kind == ContainerKind::Loom && self.loom.scroll(delta)
    }

    /// Clic sur la piste de défilement du métier à tisser.
    pub fn loom_scroll_to_fraction(&mut self, fraction: f32) -> bool {
        self.kind == ContainerKind::Loom && self.loom.scroll_to_fraction(fraction)
    }

    /// Change le texte de renommage de l'enclume.
    pub fn set_anvil_name(&mut self, name: Option<String>) {
        self.anvil.set_name(name);
    }

    /// Saisie d'un caractère dans le champ de renommage de l'enclume
    /// (`AnvilScreen` → `EditBox.charTyped`), borné à 50 caractères comme
    /// `EditBox.setMaxLength(50)`.
    pub fn anvil_push_char(&mut self, ch: char) -> bool {
        if self.kind != ContainerKind::Anvil || ch.is_control() {
            return false;
        }
        let mut name = self.anvil.name.clone().unwrap_or_default();
        if name.chars().count() >= 50 {
            return false;
        }
        name.push(ch);
        self.anvil.set_name(Some(name));
        true
    }

    /// Retire le dernier caractère du renommage d'enclume (Backspace).
    pub fn anvil_backspace(&mut self) -> bool {
        if self.kind != ContainerKind::Anvil {
            return false;
        }
        let mut name = self.anvil.name.clone().unwrap_or_default();
        if name.pop().is_none() {
            return false;
        }
        self.anvil.set_name(Some(name));
        true
    }

    /// Active/désactive le contournement créatif (enchantement et enclume) et
    /// mémorise le mode créatif du joueur pour `ArmorSlot.mayPickup`.
    pub fn set_station_creative(&mut self, creative: bool) {
        self.player_creative = creative;
        self.anvil.set_creative(creative);
        self.enchanting.set_creative(creative);
    }

    /// Un tick de station : l'alambic avance (400 ticks) ; les autres résultats
    /// (offres d'enchantement, tailleur, forge, enclume) sont recalculés à
    /// partir de l'état courant, ce qui couvre aussi une modification directe
    /// des champs par un appelant.
    pub fn tick_stations(&mut self) {
        match self.kind {
            ContainerKind::Brewing => {
                self.brewing.tick();
            }
            ContainerKind::Enchanting => self.enchanting.refresh(),
            ContainerKind::Stonecutter => self.stonecutter.refresh(),
            ContainerKind::Smithing => self.smithing.refresh(),
            ContainerKind::Anvil => self.anvil.refresh(),
            ContainerKind::Grindstone => self.grindstone.refresh(),
            ContainerKind::Loom => self.loom.refresh(),
            ContainerKind::CartographyTable => self.cartography.refresh(),
            _ => {}
        }
    }

    /// Rend au joueur le contenu de la station (à la fermeture) : aucune
    /// persistance de block entity pour ces stations (format de sauvegarde
    /// inchangé), donc pas de perte d'item.
    pub fn return_station_items(&mut self, inv: &mut Inventory) {
        let _ = self.return_station_items_remainder(inv);
    }

    /// Comme [`Container::return_station_items`], mais retourne les piles que
    /// l'inventaire plein n'a pas pu prendre (l'appelant les jette au sol,
    /// `AbstractContainerMenu.clearContainer` → `placeItemBackInInventory`).
    pub fn return_station_items_remainder(
        &mut self,
        inv: &mut Inventory,
    ) -> Vec<(ItemStack, Option<crate::minecraft_data::ItemMeta>)> {
        let mut stacks: Vec<(ItemStack, Option<crate::minecraft_data::ItemMeta>)> = Vec::new();
        match self.kind {
            ContainerKind::Enchanting => {
                stacks.push((self.enchanting.item, self.enchanting.item_meta.take()));
                stacks.push((self.enchanting.lapis, None));
                self.enchanting.item = ItemStack::EMPTY;
                self.enchanting.lapis = ItemStack::EMPTY;
            }
            ContainerKind::Brewing => {
                for i in 0..3 {
                    if let Some(p) = self.brewing.bottle(i) {
                        stacks.push((p.to_stack(), self.brewing.bottle_meta(i)));
                    } else if self.brewing.glass_bottles.get(i).copied().unwrap_or(false) {
                        stacks.push((brewing::glass_bottle_stack(), None));
                    }
                    self.brewing.clear_slot(i);
                }
                if !self.brewing.ingredient.is_empty() {
                    stacks.push((self.brewing.ingredient, self.brewing.ingredient_meta.take()));
                }
                if !self.brewing.fuel.is_empty() {
                    stacks.push((self.brewing.fuel, self.brewing.fuel_meta.take()));
                }
                self.brewing.ingredient = ItemStack::EMPTY;
                self.brewing.fuel = ItemStack::EMPTY;
            }
            ContainerKind::Stonecutter => {
                stacks.push((self.stonecutter.input, None));
                self.stonecutter = StonecutterState::new();
            }
            ContainerKind::Smithing => {
                stacks.push((self.smithing.template, self.smithing.template_meta.take()));
                stacks.push((self.smithing.base, self.smithing.base_meta.take()));
                stacks.push((self.smithing.addition, self.smithing.addition_meta.take()));
                self.smithing = SmithingState::new();
            }
            ContainerKind::Anvil => {
                if let Some(i) = self.anvil.left.take() {
                    stacks.push((i.stack, Some(i.meta().clone())));
                }
                if let Some(i) = self.anvil.right.take() {
                    stacks.push((i.stack, Some(i.meta().clone())));
                }
                self.anvil.refresh();
            }
            ContainerKind::Villager => {
                if let Some(merchant) = &mut self.merchant {
                    // Les paiements restitués peuvent déborder d'un inventaire
                    // plein : ils sont jetés au sol par l'appelant.
                    return merchant.return_inputs_remainder(inv);
                }
            }
            ContainerKind::Grindstone => {
                // `clearContainer(repairSlots)` : le résultat dérivé n'est pas
                // rendu (il n'est pas un item stocké).
                stacks.push((self.grindstone.input, self.grindstone.input_meta.take()));
                stacks.push((
                    self.grindstone.additional,
                    self.grindstone.additional_meta.take(),
                ));
                self.grindstone = super::grindstone::GrindstoneState::new();
            }
            ContainerKind::Loom => {
                stacks.push((self.loom.banner, self.loom.banner_meta.take()));
                stacks.push((self.loom.dye, None));
                stacks.push((self.loom.pattern, None));
                self.loom = super::loom::LoomState::new();
            }
            ContainerKind::CartographyTable => {
                stacks.push((self.cartography.map, None));
                stacks.push((self.cartography.additional, None));
                self.cartography = super::cartography::CartographyState::new();
            }
            _ => {}
        }
        let mut overflow = Vec::new();
        for (stack, meta) in stacks {
            if stack.is_empty() {
                continue;
            }
            let leftover = inv.add_stack_with_meta_remainder(stack, meta.clone());
            if !leftover.is_empty() {
                overflow.push((leftover, meta));
            }
        }
        overflow
    }

    fn anvil_item(&self, left: bool, stack: ItemStack) -> AnvilItem {
        let current = if left {
            self.anvil.left.as_ref()
        } else {
            self.anvil.right.as_ref()
        };
        match current {
            Some(item) if !stack.is_empty() && item.stack.same_kind(stack) => {
                let mut item = item.clone();
                item.stack = stack;
                item.meta.damage = stack.damage as i32;
                item
            }
            _ => AnvilItem::new(stack),
        }
    }

    fn cursor_can_hold(&self, stack: ItemStack) -> bool {
        stack.is_empty()
            || self.cursor.is_empty()
            || (self.cursor.same_kind(stack)
                && self.cursor.count as u32 + stack.count as u32 <= self.cursor.max_stack() as u32)
    }

    fn push_cursor(&mut self, stack: ItemStack) {
        if self.cursor.is_empty() {
            self.cursor = stack;
        } else {
            self.cursor.count =
                (self.cursor.count as u32 + stack.count as u32).min(stack.max_stack() as u32) as u8;
        }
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

fn is_enchantable(stack: ItemStack) -> bool {
    item_name(stack) == Some("book") || stack.is_damageable()
}

fn potion_from_stack(stack: ItemStack) -> Option<BrewedPotion> {
    BrewedPotion::from_item_meta(stack, None)
}

/// Transfert rapide (shift-clic) d'une station. `stacks` suit [`Container::menu_slots`].
pub fn quick_move_station(
    c: &mut Container,
    from: usize,
    stacks: &mut [ItemStack],
    stack: &mut ItemStack,
) -> bool {
    let order = c.menu_slots();
    let Some(slot) = order.get(from).copied() else {
        return false;
    };
    let n = station_slot_count(c.kind);
    match slot {
        SlotRef::StonecutterResult => {
            let Some(_) = c.stonecutter.result() else {
                return false;
            };
            if !commit_result_move(stacks, stack, n) {
                return false;
            }
            c.stonecutter.craft();
            stacks[0] = c.stonecutter.input;
            true
        }
        SlotRef::Smithing(3) => {
            let Some(output) = c.smithing.result() else {
                return false;
            };
            let mut out = output.stack();
            if !commit_result_move(stacks, &mut out, n) {
                return false;
            }
            if c.smithing.take_result().is_none() {
                return false;
            }
            for i in 0..3 {
                stacks[i] = c.station_slot_stack(SlotRef::Smithing(i));
            }
            true
        }
        SlotRef::AnvilResult => {
            let Some(result) = c.anvil.result() else {
                return false;
            };
            if !c.anvil.can_take(c.levels) {
                return false;
            }
            let mut out = result.item.stack;
            if !commit_result_move(stacks, &mut out, n) {
                return false;
            }
            let mut levels = c.levels;
            let taken = c.anvil.take(&mut levels).is_some();
            if taken {
                c.levels = levels;
                stacks[0] = c.station_slot_stack(SlotRef::AnvilLeft);
                stacks[1] = c.station_slot_stack(SlotRef::AnvilRight);
            }
            taken
        }
        SlotRef::Grindstone(2) => {
            if c.grindstone.result.is_empty() {
                return false;
            }
            let mut out = c.grindstone.result;
            if !commit_result_move(stacks, &mut out, n) {
                return false;
            }
            let Some((_, _, xp)) = c.grindstone.take() else {
                return false;
            };
            if xp > 0 {
                c.pending_xp += xp;
                c.pending_xp_rolls.push(xp);
            }
            stacks[0] = ItemStack::EMPTY;
            stacks[1] = ItemStack::EMPTY;
            stacks[2] = ItemStack::EMPTY;
            true
        }
        SlotRef::Loom(3) => {
            if c.loom.result.is_empty() {
                return false;
            }
            let mut out = c.loom.result;
            if !commit_result_move(stacks, &mut out, n) {
                return false;
            }
            if c.loom.take().is_none() {
                return false;
            }
            for i in 0..4 {
                stacks[i] = c.station_slot_stack(SlotRef::Loom(i));
            }
            true
        }
        SlotRef::Cartography(2) => {
            if c.cartography.result.is_empty() {
                return false;
            }
            let mut out = c.cartography.result;
            if !commit_result_move(stacks, &mut out, n) {
                return false;
            }
            if c.cartography.take().is_none() {
                return false;
            }
            for i in 0..3 {
                stacks[i] = c.station_slot_stack(SlotRef::Cartography(i));
            }
            true
        }
        _ => {
            if from < n {
                move_item_stack_to(stacks, stack, n, n + 36, true)
            } else {
                let (start, end) = station_target_range(c, *stack);
                if start < end && move_item_stack_to(stacks, stack, start, end, false) {
                    return true;
                }
                // Repli Vanilla : sac ↔ hotbar quand aucun slot de station
                // n'accepte l'item (ou est plein).
                if from < n + 27 {
                    move_item_stack_to(stacks, stack, n + 27, n + 36, false)
                } else {
                    move_item_stack_to(stacks, stack, n, n + 27, false)
                }
            }
        }
    }
}

/// Déplace un résultat vers l'inventaire joueur **en totalité** (comme
/// `ResultSlot`), sans toucher l'état si la place manque.
fn commit_result_move(stacks: &mut [ItemStack], stack: &mut ItemStack, n: usize) -> bool {
    let mut trial = stacks.to_vec();
    if !move_item_stack_to(&mut trial, stack, n, n + 36, true) || !stack.is_empty() {
        return false;
    }
    stacks.copy_from_slice(&trial);
    true
}

/// Plage de slots (dans l'ordre du menu) acceptant `stack` depuis l'inventaire.
fn station_target_range(c: &Container, stack: ItemStack) -> (usize, usize) {
    match c.kind {
        ContainerKind::Enchanting => {
            if is_enchantable(stack) {
                (0, 1)
            } else if item_name(stack) == Some("lapis_lazuli") {
                (1, 2)
            } else {
                (0, 0)
            }
        }
        ContainerKind::Brewing => {
            // `BrewingStandMenu.quickMoveStack` : le carburant (poudre de
            // blaze) est testé **avant** les ingrédients (c'est aussi un
            // ingrédient de Force), puis fiole 0..3, ingrédient 3..4.
            if brewing::is_fuel(stack) {
                (4, 5)
            } else if brewing::is_potion(stack) || brewing::is_glass_bottle(stack) {
                (0, 3)
            } else if brewing::is_ingredient(stack) {
                (3, 4)
            } else {
                (0, 0)
            }
        }
        ContainerKind::Stonecutter => {
            if super::stonecutter::recipes_for(stack).is_empty() {
                (0, 0)
            } else {
                (0, 1)
            }
        }
        ContainerKind::Smithing => {
            if item_name(stack).is_some_and(|name| name.contains("smithing_template")) {
                (0, 1)
            } else {
                (1, 3)
            }
        }
        ContainerKind::Anvil => (0, 2),
        ContainerKind::Grindstone => {
            let accepts = c.station_may_place(SlotRef::Grindstone(0), stack)
                || c.station_may_place(SlotRef::Grindstone(1), stack);
            if !accepts {
                (0, 0)
            } else if !c.grindstone.input.is_empty() && !c.grindstone.input.same_kind(stack) {
                (1, 2)
            } else {
                (0, 2)
            }
        }
        ContainerKind::Loom => {
            if super::loom::is_banner(stack) {
                (0, 1)
            } else if super::loom::is_dye(stack) {
                (1, 2)
            } else if super::loom::is_pattern_item(stack) {
                (2, 3)
            } else {
                (0, 0)
            }
        }
        ContainerKind::CartographyTable => {
            if super::cartography::is_filled_map(stack) {
                (0, 1)
            } else if super::cartography::is_additional(stack) {
                (1, 2)
            } else {
                (0, 0)
            }
        }
        _ => (0, 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn item(name: &str, count: u8) -> ItemStack {
        let id = crate::minecraft_data::item_id_u16(name)
            .unwrap_or_else(|| panic!("item `{name}` absent"));
        ItemStack::new_item(id, count)
    }

    #[test]
    fn meule_depot_et_prise() {
        data();
        let mut c = Container::new_grindstone((0, 0, 0));
        let mut inv = Inventory::new();
        let mut a = item("iron_sword", 1);
        a.damage = 80;
        c.cursor = a;
        c.cursor_meta = Some(crate::minecraft_data::ItemMeta {
            enchantments: vec![crate::minecraft_data::EnchantmentInstance::new(
                "sharpness",
                1,
            )],
            ..Default::default()
        });
        c.click(SlotRef::Grindstone(0), false, &mut inv);
        assert_eq!(c.grindstone.input, a);
        assert!(c.grindstone.input_meta.is_some());
        let mut b = item("iron_sword", 1);
        b.damage = 80;
        c.cursor = b;
        c.click(SlotRef::Grindstone(1), false, &mut inv);
        assert_eq!(c.grindstone.additional, b);
        assert!(!c.grindstone.result.is_empty());

        c.click(SlotRef::Grindstone(2), false, &mut inv);
        assert_eq!(c.cursor, item("iron_sword", 1));
        assert!(c.grindstone.input.is_empty());
        assert!(c.grindstone.additional.is_empty());
        assert!(c.take_pending_xp() > 0);
    }

    /// `GrindstoneMenu.getExperienceAmount` : la prise expose la base
    /// `i1 = ceil(total/2)` dans `pending_xp_rolls` pour que l'App tire
    /// `nextInt(i1)` (bonus aléatoire) ; le drainage sans RNG la consomme une
    /// seule fois.
    #[test]
    fn meule_prise_expose_la_base_du_bonus_aleatoire() {
        data();
        let mut c = Container::new_grindstone((0, 0, 0));
        let mut inv = Inventory::new();
        c.cursor = item("diamond_sword", 1);
        c.cursor_meta = Some(crate::minecraft_data::ItemMeta {
            enchantments: vec![
                crate::minecraft_data::EnchantmentInstance::new("sharpness", 3),
                crate::minecraft_data::EnchantmentInstance::new("unbreaking", 2),
            ],
            ..Default::default()
        });
        c.click(SlotRef::Grindstone(0), false, &mut inv);
        c.click(SlotRef::Grindstone(2), false, &mut inv);
        let (base, rolls) = c.take_pending_xp_with_rolls();
        assert!(base > 0, "expérience de meule positive");
        assert_eq!(rolls, vec![base], "une base de bonus par prise");
        assert_eq!(c.take_pending_xp_with_rolls(), (0, Vec::new()));
    }

    #[test]
    fn meule_refuse_un_item_incompatible() {
        data();
        let mut c = Container::new_grindstone((0, 0, 0));
        let mut inv = Inventory::new();
        c.cursor = item("dirt", 1);
        c.click(SlotRef::Grindstone(0), false, &mut inv);
        assert!(c.grindstone.input.is_empty());
        assert_eq!(c.cursor, item("dirt", 1), "curseur intact");
    }

    #[test]
    fn metier_a_tisser_motif_puis_prise() {
        data();
        let mut c = Container::new_loom((0, 0, 0));
        let mut inv = Inventory::new();
        c.cursor = item("white_banner", 1);
        c.click(SlotRef::Loom(0), false, &mut inv);
        c.cursor = item("red_dye", 1);
        c.click(SlotRef::Loom(1), false, &mut inv);
        assert_eq!(
            c.loom.selectable.len(),
            super::super::loom::NO_ITEM_REQUIRED.len()
        );
        c.click(SlotRef::LoomPattern(0), false, &mut inv);
        assert!(!c.loom.result.is_empty());
        c.click(SlotRef::Loom(3), false, &mut inv);
        assert_eq!(c.cursor, item("white_banner", 1));
        assert!(
            c.cursor_meta
                .as_ref()
                .is_some_and(|m| !m.patterns.is_empty()),
            "le résultat porte BlockEntityTag.Patterns"
        );
        assert!(c.loom.dye.is_empty());
    }

    #[test]
    fn cartographie_zoom_puis_prise() {
        data();
        let mut c = Container::new_cartography_table((0, 0, 0));
        let mut inv = Inventory::new();
        c.cursor = item("filled_map", 1);
        c.click(SlotRef::Cartography(0), false, &mut inv);
        c.cursor = item("paper", 1);
        c.click(SlotRef::Cartography(1), false, &mut inv);
        assert_eq!(
            c.cartography.operation,
            super::super::cartography::MapOperation::Zoom
        );
        c.click(SlotRef::Cartography(2), false, &mut inv);
        assert_eq!(c.cursor, item("filled_map", 1));
        assert!(c.cartography.map.is_empty());
    }

    #[test]
    fn fermeture_rend_les_entrees_au_joueur() {
        data();
        let mut c = Container::new_loom((0, 0, 0));
        let mut inv = Inventory::new();
        c.loom.set_slot(0, item("white_banner", 1));
        c.loom.set_slot(1, item("red_dye", 1));
        c.loom.set_slot(2, item("flower_banner_pattern", 1));
        let overflow = c.return_station_items_remainder(&mut inv);
        assert!(overflow.is_empty());
        let count = |stack: ItemStack| {
            inv.slots
                .iter()
                .filter(|s| s.same_kind(stack))
                .map(|s| s.count as u32)
                .sum::<u32>()
        };
        assert_eq!(count(item("white_banner", 1)), 1);
        assert_eq!(count(item("red_dye", 1)), 1);
        assert_eq!(count(item("flower_banner_pattern", 1)), 1);
    }
    /// Alambic via le conteneur : une potion personnalisée déposée au clic
    /// conserve `CustomPotionEffects`/`Color` (visible dans `slot_meta` et au
    /// retrait), l'ingrédient garde son `ItemMeta`, et une bouteille de verre
    /// vide occupe un slot 0..=2 comme en Vanilla.
    #[test]
    fn alambic_potion_personnalisee_verre_et_meta_ingredient() {
        data();
        use crate::container::brewing::{BrewingState, PotionExtras, PotionForm};
        use crate::minecraft_data::PotionEffectInstance;
        let mut c = Container::new_brewing((0, 0, 0));
        let mut inv = Inventory::new();
        let mut meta = crate::minecraft_data::ItemMeta::default();
        meta.potion = Some("minecraft:swiftness".into());
        meta.custom_potion_effects = vec![PotionEffectInstance::new(22, 300, 1, false, true)];
        meta.custom_potion_color = Some(0x11_22_33);

        // Dépôt d'une potion avec NBT personnalisé dans la fiole 0.
        c.cursor = item("potion", 1);
        c.cursor_meta = Some(meta.clone());
        c.click(SlotRef::Brew(0), false, &mut inv);
        assert!(c.cursor.is_empty());
        let bottle = c.brewing.bottle(0).expect("fiole déposée");
        assert_eq!(bottle.form, PotionForm::Drink);
        assert_eq!(c.brewing.bottle_meta(0), Some(meta.clone()));
        assert_eq!(
            c.slot_meta(SlotRef::Brew(0), &inv)
                .and_then(|m| m.custom_potion_color),
            Some(0x11_22_33)
        );

        // Prise : le curseur récupère la potion et son NBT complet.
        c.click(SlotRef::Brew(0), false, &mut inv);
        assert!(c.brewing.bottle(0).is_none());
        assert_eq!(c.cursor, item("potion", 1));
        assert_eq!(
            c.cursor_meta
                .as_ref()
                .and_then(|m| m.custom_potion_color),
            Some(0x11_22_33)
        );
        assert_eq!(
            c.cursor_meta.as_ref().map(|m| m.custom_potion_effects.len()),
            Some(1)
        );

        // Le brassage conserve ces extras.
        c.brewing.set_bottle_with_extras(
            0,
            Some(bottle),
            PotionExtras::from_meta(&meta),
        );
        c.brewing.set_ingredient(item("gunpowder", 1));
        assert!(c.brewing.finish_now());
        assert_eq!(c.brewing.bottle(0).unwrap().form, PotionForm::Splash);
        assert_eq!(c.brewing.bottle_extras(0).custom_color, Some(0x11_22_33));
        let _ = BrewingState::new();

        // Ingrédient : `ItemMeta` conservé au dépôt, à la lecture et au retrait.
        let mut ing_meta = crate::minecraft_data::ItemMeta::default();
        ing_meta.custom_name = Some("Verrue bénie".into());
        c.cursor = item("nether_wart", 1);
        c.cursor_meta = Some(ing_meta.clone());
        c.click(SlotRef::Brew(3), false, &mut inv);
        assert_eq!(c.brewing.ingredient_meta, Some(ing_meta.clone()));
        assert_eq!(c.slot_meta(SlotRef::Brew(3), &inv), Some(ing_meta.clone()));
        c.click(SlotRef::Brew(3), false, &mut inv);
        assert_eq!(c.cursor, item("nether_wart", 1));
        assert_eq!(
            c.cursor_meta.and_then(|m| m.custom_name),
            Some("Verrue bénie".to_string())
        );

        // Bouteille de verre vide acceptée dans une fiole et rendue telle quelle.
        let glass = super::super::brewing::glass_bottle_stack();
        c.cursor = glass;
        c.cursor_meta = None;
        c.click(SlotRef::Brew(1), false, &mut inv);
        assert!(c.brewing.bottle(1).is_none());
        assert_eq!(c.brewing.slot_stack(1), glass);
        c.click(SlotRef::Brew(1), false, &mut inv);
        assert_eq!(c.cursor, glass);
        assert!(c.brewing.slot_stack(1).is_empty());
    }

}
