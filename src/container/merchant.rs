// container/merchant.rs - Logique du commerce de villageois.
//
// Portage de `MerchantMenu` / `MerchantResultSlot` (Minecraft Java 1.20.1) :
//   · deux paiements (achat + second achat optionnel) et un résultat ;
//   · sélection d'une offre parmi la liste (`MerchantScreen` : 7 offres
//     visibles, défilement au-delà) ;
//   · résultats dérivés (`MerchantContainer.updateSellItem`) : le résultat
//     n'apparaît que si le paiement est complet et l'offre non épuisée ;
//   · consommation des paiements, `uses++`, XP du villageois et montée de
//     niveau (`Merchant.notifyTrade`) ;
//   · restock (`Merchant.restock`) remettant les compteurs à zéro.
//
// La logique reste pure (hors `Inventory` pour l'auto-remplissage et le retour
// des paiements). L'écran vit dans `ui::container` et le câblage dans
// `app::containers`.

use crate::entity::villager::VillagerState;
use crate::inventory::{Inventory, ItemStack};
use crate::minecraft_data::{ItemMeta, TradeOffer};
use std::sync::{Mutex, OnceLock};

/// Dernier état de villageois rendu par une fermeture de fenêtre. Permet à
/// l'appelant (IA/mobs, hors périmètre) de récupérer les `uses`/XP mis à jour
/// sans ajouter de champ à `App`.
static CLOSED_VILLAGER: OnceLock<Mutex<Option<VillagerState>>> = OnceLock::new();

fn closed_villager_slot() -> &'static Mutex<Option<VillagerState>> {
    CLOSED_VILLAGER.get_or_init(|| Mutex::new(None))
}

/// Mémorise l'état d'un villageois à la fermeture de son écran de commerce.
pub fn store_closed_villager(state: VillagerState) {
    if let Ok(mut slot) = closed_villager_slot().lock() {
        *slot = Some(state);
    }
}

/// Récupère (et efface) le dernier état de villageois fermé.
pub fn take_closed_villager() -> Option<VillagerState> {
    closed_villager_slot()
        .lock()
        .ok()
        .and_then(|mut slot| slot.take())
}

/// Nombre d'offres visibles dans la liste (`MerchantScreen.NUMBER_OF_OFFER_BUTTONS`).
pub const VISIBLE_TRADES: usize = 7;
/// Hauteur d'une ligne d'offre (`TRADE_BUTTON_HEIGHT`).
pub const TRADE_ROW_HEIGHT: f32 = 20.0;
/// Largeur d'une ligne d'offre (`TRADE_BUTTON_WIDTH`).
pub const TRADE_ROW_WIDTH: f32 = 88.0;
/// Origine de la liste (`TRADE_BUTTON_X`, première ligne à `y = 18`).
pub const TRADE_LIST_X: f32 = 5.0;
pub const TRADE_LIST_Y: f32 = 18.0;
/// Piste et curseur de défilement (`SCROLL_BAR_*`).
pub const SCROLLBAR_X: f32 = 94.0;
pub const SCROLLBAR_Y: f32 = 18.0;
pub const SCROLLBAR_WIDTH: f32 = 6.0;
pub const SCROLLBAR_HEIGHT: f32 = 27.0;
pub const SCROLLBAR_TRACK_HEIGHT: f32 = 139.0;
/// Barre d'XP du marchand (`PROGRESS_BAR_X/Y`, 102×5).
pub const XP_BAR_X: f32 = 136.0;
pub const XP_BAR_Y: f32 = 16.0;
pub const XP_BAR_WIDTH: f32 = 102.0;
pub const XP_BAR_HEIGHT: f32 = 5.0;
/// Texture Vanilla 1.20.1 (`villager2.png` ; anciennement `merchant.png`).
pub const MERCHANT_TEXTURE: &str = "minecraft_textures_gui_container_villager2";

/// État commercial d'une fenêtre de villageois.
#[derive(Debug, Clone)]
pub struct MerchantState {
    /// Villageois dont les offres sont affichées (uses, XP, niveau).
    pub villager: VillagerState,
    /// Offre sélectionnée (`shopItem`), index dans `villager.offers`.
    pub selected: usize,
    /// Première offre visible (`scrollOff`).
    pub scroll: usize,
    /// Paiement 1 (`PAYMENT1_SLOT`).
    pub input1: ItemStack,
    /// Métadonnées NBT du paiement 1.
    pub input1_meta: Option<ItemMeta>,
    /// Paiement 2 (`PAYMENT2_SLOT`, optionnel).
    pub input2: ItemStack,
    /// Métadonnées NBT du paiement 2.
    pub input2_meta: Option<ItemMeta>,
}

impl MerchantState {
    /// Fenêtre ouverte sur les offres du villageois ; la première offre est
    /// sélectionnée comme `MerchantScreen.init` (`shopItem = 0`).
    pub fn new(villager: VillagerState) -> Self {
        let player = villager.player_uuid;
        Self::new_for_player(villager, player)
    }

    /// Variante avec le joueur qui ouvre le commerce (`Villager.startTrading`
    /// → `updateSpecialPrices(player)`).
    pub fn new_for_player(
        mut villager: VillagerState,
        player: crate::entity::villager::GossipTarget,
    ) -> Self {
        villager.set_player_uuid(player);
        let mut state = Self {
            villager,
            selected: 0,
            scroll: 0,
            input1: ItemStack::EMPTY,
            input1_meta: None,
            input2: ItemStack::EMPTY,
            input2_meta: None,
        };
        // `Villager.startTrading` → `updateSpecialPrices` (remise de réputation).
        state.villager.update_special_prices();
        state.refresh();
        state
    }

    pub fn offers(&self) -> &[TradeOffer] {
        &self.villager.offers
    }

    pub fn offer_count(&self) -> usize {
        self.villager.offers.len()
    }

    /// Offre `index` si elle existe.
    pub fn offer(&self, index: usize) -> Option<&TradeOffer> {
        self.villager.offers.get(index)
    }

    /// Offre sélectionnée.
    pub fn selected_offer(&self) -> Option<&TradeOffer> {
        self.offer(self.selected)
    }

    /// Index de la dernière offre sélectionnable.
    pub fn max_scroll(&self) -> usize {
        self.offer_count().saturating_sub(VISIBLE_TRADES)
    }

    /// Compteur d'utilisations restantes de l'offre `index`.
    pub fn remaining_uses(&self, index: usize) -> u32 {
        self.villager.remaining_uses(index)
    }

    /// L'offre `index` est-elle épuisée (`MerchantOffer.isOutOfStock`) ?
    pub fn is_out_of_stock(&self, index: usize) -> bool {
        self.offer(index).is_some() && self.remaining_uses(index) == 0
    }

    /// Prix effectif du premier paiement (`MerchantOffer.getModifiedCost`).
    pub fn cost1(&self, index: usize) -> ItemStack {
        let Some(offer) = self.offer(index) else {
            return ItemStack::EMPTY;
        };
        ItemStack {
            count: offer.modified_buy_count(),
            ..offer.buy
        }
    }

    /// Second paiement (`MerchantOffer.getCostB`), non modifié par le prix.
    pub fn cost2(&self, index: usize) -> ItemStack {
        self.offer(index)
            .and_then(|offer| offer.buy2)
            .unwrap_or(ItemStack::EMPTY)
    }

    /// Résultat de l'offre sélectionnée, si le paiement est complet et l'offre
    /// encore disponible (`MerchantContainer.updateSellItem`).
    pub fn result(&self) -> Option<ItemStack> {
        self.trade_result(self.selected)
    }

    /// Résultat de l'offre `index` pour les paiements actuellement placés.
    pub fn trade_result(&self, index: usize) -> Option<ItemStack> {
        let offer = self.offer(index)?;
        if self.remaining_uses(index) == 0 || offer.sell.is_empty() {
            return None;
        }
        let cost1 = ItemStack {
            count: offer.modified_buy_count(),
            ..offer.buy
        };
        if !stack_satisfies(self.input1, cost1) {
            return None;
        }
        match offer.buy2 {
            Some(buy2) => {
                if !stack_satisfies(self.input2, buy2) {
                    return None;
                }
            }
            None => {
                if !self.input2.is_empty() {
                    return None;
                }
            }
        }
        Some(offer.sell)
    }

    /// Vrai si le résultat peut être pris (paiement complet, stock restant).
    pub fn can_trade(&self) -> bool {
        self.result().is_some()
    }

    /// Recalcule/borne l'état après un changement d'offres (niveau, restock).
    pub fn refresh(&mut self) {
        if self.villager.offers.is_empty() {
            self.selected = 0;
        } else if self.selected >= self.villager.offers.len() {
            self.selected = self.villager.offers.len() - 1;
        }
        if self.villager.uses.len() != self.villager.offers.len() {
            self.villager.uses.resize(self.villager.offers.len(), 0);
        }
        self.scroll = self.scroll.min(self.max_scroll());
    }

    /// Sélectionne l'offre `index` (sans toucher aux paiements).
    pub fn select(&mut self, index: usize) -> bool {
        if index >= self.offer_count() {
            return false;
        }
        self.selected = index;
        if index < self.scroll {
            self.scroll = index;
        } else if index >= self.scroll + VISIBLE_TRADES {
            self.scroll = index + 1 - VISIBLE_TRADES;
        }
        true
    }

    /// Sélectionne une offre et remplit les paiements depuis l'inventaire
    /// (`MerchantScreen.postButtonClick` → `MerchantMenu.tryMoveItems`) :
    /// les anciens paiements retournent d'abord au joueur, puis les quantités
    /// requises sont prélevées (partiellement si l'inventaire manque d'items).
    pub fn select_and_fill(&mut self, index: usize, inv: &mut Inventory) -> bool {
        if index >= self.offer_count() {
            return false;
        }
        self.return_inputs(inv);
        self.selected = index;
        self.fill_from_inventory(inv);
        true
    }

    /// Prélevé les paiements requis dans l'inventaire (slots 0..36, comme
    /// `MerchantMenu.tryMoveItems` qui ignore l'armure et l'off-hand).
    pub fn fill_from_inventory(&mut self, inv: &mut Inventory) {
        let Some(offer) = self.selected_offer().copied() else {
            return;
        };
        if !self.input1.is_empty() {
            // Un paiement déjà présent (placement manuel) est conservé.
        } else {
            let cost = ItemStack {
                count: offer.modified_buy_count(),
                ..offer.buy
            };
            let (stack, meta) = take_from_inventory(inv, cost);
            self.input1 = stack;
            self.input1_meta = meta;
        }
        if let Some(buy2) = offer.buy2 {
            if self.input2.is_empty() {
                let (stack, meta) = take_from_inventory(inv, buy2);
                self.input2 = stack;
                self.input2_meta = meta;
            }
        }
    }

    /// Change le premier paiement (clic dans le slot, tests).
    pub fn set_input1(&mut self, stack: ItemStack) {
        self.input1 = stack;
    }

    /// Change le second paiement.
    pub fn set_input2(&mut self, stack: ItemStack) {
        self.input2 = stack;
    }

    /// Prend le résultat : consomme les paiements, incrémente `uses`, crédite
    /// l'XP et tente la montée de niveau (`MerchantResultSlot.onTake`).
    /// Retourne la pile vendue, ou `None` si le paiement est incomplet.
    pub fn take_result(&mut self) -> Option<ItemStack> {
        let index = self.selected;
        let offer = *self.offer(index)?;
        let out = self.trade_result(index)?;
        let cost1 = ItemStack {
            count: offer.modified_buy_count(),
            ..offer.buy
        };
        consume(&mut self.input1, cost1.count);
        if let Some(buy2) = offer.buy2 {
            consume(&mut self.input2, buy2.count);
        }
        if self.input1.is_empty() {
            self.input1_meta = None;
        }
        if self.input2.is_empty() {
            self.input2_meta = None;
        }
        // `MerchantMenu.notifyTrade` : uses++, XP, niveau ; les offres du
        // nouveau niveau s'ajoutent aux offres existantes.
        self.villager.apply_trade(index)?;
        self.refresh();
        Some(out)
    }

    /// Applique un échange sans passer par le curseur (shift-clic) ; le
    /// résultat est renvoyé à l'appelant, qui l'a déjà déposé dans
    /// l'inventaire. Même consommation que [`Self::take_result`].
    pub fn consume_trade(&mut self) -> Option<ItemStack> {
        self.take_result()
    }

    /// Restock : toutes les offres redeviennent disponibles
    /// (`Merchant.restock`). Le résultat est recalculé.
    pub fn restock(&mut self) {
        self.villager.restock();
        self.refresh();
    }

    /// Défile la liste de `delta` lignes (molette / barre).
    pub fn scroll_by(&mut self, delta: i32) -> bool {
        let before = self.scroll;
        let max = self.max_scroll() as i32;
        self.scroll = (self.scroll as i32 + delta).clamp(0, max) as usize;
        before != self.scroll
    }

    /// Place le défilement sur une fraction 0..1 de la piste.
    pub fn scroll_to_fraction(&mut self, fraction: f32) -> bool {
        let before = self.scroll;
        let max = self.max_scroll();
        self.scroll = ((fraction.clamp(0.0, 1.0) * max as f32).round() as usize).min(max);
        before != self.scroll
    }

    /// Rend les paiements au joueur (fermeture / changement d'offre).
    pub fn return_inputs(&mut self, inv: &mut Inventory) {
        let _ = self.return_inputs_remainder(inv);
    }

    /// Comme [`MerchantState::return_inputs`], mais retourne les piles que
    /// l'inventaire plein n'a pas pu reprendre (l'appelant les jette au sol).
    pub fn return_inputs_remainder(
        &mut self,
        inv: &mut Inventory,
    ) -> Vec<(ItemStack, Option<crate::minecraft_data::ItemMeta>)> {
        let mut overflow = Vec::new();
        for (stack, meta) in [
            (self.input1, self.input1_meta.take()),
            (self.input2, self.input2_meta.take()),
        ] {
            if stack.is_empty() {
                continue;
            }
            let leftover = inv.add_stack_with_meta_remainder(stack, meta.clone());
            if !leftover.is_empty() {
                overflow.push((leftover, meta));
            }
        }
        self.input1 = ItemStack::EMPTY;
        self.input2 = ItemStack::EMPTY;
        overflow
    }

    /// Nombre d'offres visibles à partir de `scroll`.
    pub fn visible_count(&self) -> usize {
        self.offer_count()
            .saturating_sub(self.scroll)
            .min(VISIBLE_TRADES)
    }
}

impl crate::container::Container {
    /// État commercial ouvert, s'il y en a un.
    pub fn merchant_state(&self) -> Option<&MerchantState> {
        self.merchant.as_ref()
    }

    /// État commercial mutable (tests / intégration).
    pub fn merchant_state_mut(&mut self) -> Option<&mut MerchantState> {
        self.merchant.as_mut()
    }

    /// Villageois de la fenêtre ouverte (pour l'appelant qui doit récupérer
    /// les `uses`/XP mis à jour).
    pub fn villager_state(&self) -> Option<&VillagerState> {
        self.merchant.as_ref().map(|m| &m.villager)
    }

    /// Copie l'état du villageois de la fenêtre (l'appelant le réinstalle
    /// dans `Mob.villager`). Les paiements restent dans la fenêtre et sont
    /// rendus à la fermeture.
    pub fn take_villager_state(&mut self) -> Option<VillagerState> {
        self.merchant.as_mut().map(|m| m.villager.clone())
    }

    /// Clic sur une ligne d'offre, un paiement ou le résultat.
    pub fn merchant_click(
        &mut self,
        slot: crate::container::SlotRef,
        right: bool,
        inv: &mut Inventory,
    ) {
        use crate::container::SlotRef;
        match slot {
            SlotRef::VillagerOffer(i) => {
                if let Some(merchant) = &mut self.merchant {
                    let _ = merchant.select_and_fill(i, inv);
                }
            }
            SlotRef::VillagerInput(i) if i < 2 => {
                let Some(merchant) = &mut self.merchant else {
                    return;
                };
                let mut stack = if i == 0 {
                    merchant.input1
                } else {
                    merchant.input2
                };
                crate::container::click_slot(&mut stack, &mut self.cursor, right);
                if i == 0 {
                    merchant.input1 = stack;
                    if stack.is_empty() {
                        merchant.input1_meta = None;
                    }
                } else {
                    merchant.input2 = stack;
                    if stack.is_empty() {
                        merchant.input2_meta = None;
                    }
                }
                merchant.refresh();
            }
            SlotRef::VillagerResult => {
                if right {
                    return;
                }
                let Some(merchant) = &mut self.merchant else {
                    return;
                };
                let Some(out) = merchant.result() else {
                    return;
                };
                let can_hold = self.cursor.is_empty()
                    || (self.cursor.same_kind(out)
                        && self.cursor.count as u32 + out.count as u32
                            <= self.cursor.max_stack() as u32);
                if !can_hold {
                    return;
                }
                let Some(sold) = merchant.take_result() else {
                    return;
                };
                if self.cursor.is_empty() {
                    self.cursor = sold;
                } else {
                    self.cursor.count = (self.cursor.count as u32 + sold.count as u32)
                        .min(sold.max_stack() as u32) as u8;
                }
            }
            _ => {}
        }
    }

    /// Sélectionne l'offre `index` et remplit les paiements depuis
    /// l'inventaire (`MerchantScreen.postButtonClick`).
    pub fn select_merchant_offer(&mut self, index: usize, inv: &mut Inventory) -> bool {
        self.merchant
            .as_mut()
            .is_some_and(|m| m.select_and_fill(index, inv))
    }

    /// Molette sur la liste des offres ; `true` si le défilement a bougé.
    pub fn merchant_scroll_by(&mut self, delta: i32) -> bool {
        self.merchant.as_mut().is_some_and(|m| m.scroll_by(delta))
    }

    /// Restock du villageois (appelé par l'app quand l'horloge de restock du
    /// mob arrive à échéance, ou depuis l'écran).
    pub fn restock_trades(&mut self) -> bool {
        self.merchant.as_mut().is_some_and(|m| {
            m.restock();
            true
        })
    }

    /// Shift-clic (`quickMoveStack`) d'une fenêtre de villageois :
    ///   · résultat → inventaire (consomme l'offre si tout est transféré) ;
    ///   · paiement → inventaire ;
    ///   · inventaire → sac/hotbar (comme Vanilla, pas d'auto-remplissage).
    pub fn quick_move_merchant(
        &mut self,
        slot: crate::container::SlotRef,
        _from: usize,
        inv: &mut Inventory,
    ) {
        use crate::container::SlotRef;
        let Some(merchant) = &mut self.merchant else {
            return;
        };
        match slot {
            SlotRef::VillagerResult => {
                let Some(out) = merchant.result() else {
                    return;
                };
                // Transfert complet exigé : le résultat est dérivé, un ajout
                // partiel dupliquerait des items.
                let mut probe = inv.clone();
                if probe.add_stack_remainder(out).is_empty() {
                    *inv = probe;
                    let _ = merchant.take_result();
                }
            }
            SlotRef::VillagerInput(i) if i < 2 => {
                let (stack, meta) = if i == 0 {
                    (merchant.input1, merchant.input1_meta.take())
                } else {
                    (merchant.input2, merchant.input2_meta.take())
                };
                if stack.is_empty() {
                    return;
                }
                let mut probe = inv.clone();
                if probe.add_stack_with_meta(stack, meta.clone()) {
                    *inv = probe;
                    if i == 0 {
                        merchant.input1 = ItemStack::EMPTY;
                    } else {
                        merchant.input2 = ItemStack::EMPTY;
                    }
                } else if i == 0 {
                    merchant.input1_meta = meta;
                } else {
                    merchant.input2_meta = meta;
                }
                merchant.refresh();
            }
            SlotRef::Player(i) => {
                let stack = inv.slots.get(i).copied().unwrap_or(ItemStack::EMPTY);
                if stack.is_empty() {
                    return;
                }
                // Sac ↔ hotbar (`MerchantMenu.quickMoveStack`), sans passer
                // par les slots de paiement.
                let target_is_hotbar = i >= 9 && i < 36;
                let (start, end) = if target_is_hotbar { (0, 9) } else { (9, 36) };
                let mut best: Option<usize> = None;
                for j in start..end {
                    let s = inv.slots[j];
                    if s.same_kind(stack) && s.count < s.max_stack().max(1) {
                        best = Some(j);
                        break;
                    }
                }
                if best.is_none() {
                    best = (start..end).find(|j| inv.slots[*j].is_empty());
                }
                if let Some(j) = best {
                    let dest = inv.slots[j];
                    if dest.is_empty() {
                        inv.slots[j] = stack;
                        inv.slots[i] = ItemStack::EMPTY;
                    } else {
                        let space = dest.max_stack().max(1) - dest.count;
                        let moved = space.min(stack.count);
                        inv.slots[j].count += moved;
                        inv.slots[i].count -= moved;
                        if inv.slots[i].count == 0 {
                            inv.slots[i] = ItemStack::EMPTY;
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

/// `ItemStack` portant `wanted.count` du même item que `wanted` ; une pile
/// vide satisfait toujours une demande vide.
fn stack_satisfies(stack: ItemStack, wanted: ItemStack) -> bool {
    if wanted.is_empty() || wanted.count == 0 {
        return true;
    }
    !stack.is_empty() && stack.same_kind(wanted) && stack.count >= wanted.count
}

/// Retire `count` exemplaires de `stack` ; la pile redevient vide à zéro.
fn consume(stack: &mut ItemStack, count: u8) {
    if stack.is_empty() || count == 0 {
        return;
    }
    stack.count = stack.count.saturating_sub(count);
    if stack.count == 0 {
        *stack = ItemStack::EMPTY;
    }
}

/// Prélève jusqu'à `wanted.count` exemplaires dans l'inventaire (sac + hotbar),
/// en conservant les métadonnées de la première pile entièrement consommée.
pub fn take_from_inventory(
    inv: &mut Inventory,
    wanted: ItemStack,
) -> (ItemStack, Option<ItemMeta>) {
    if wanted.is_empty() || wanted.count == 0 {
        return (ItemStack::EMPTY, None);
    }
    let mut taken = 0u8;
    let mut meta = None;
    for i in 0..crate::inventory::HOTBAR_SIZE + crate::inventory::INVENTORY_MAIN_SIZE {
        if taken >= wanted.count {
            break;
        }
        let slot = inv.slots[i];
        if slot.is_empty() || !slot.same_kind(wanted) {
            continue;
        }
        let need = wanted.count - taken;
        let moved = need.min(slot.count);
        inv.slots[i].count -= moved;
        taken += moved;
        if inv.slots[i].count == 0 {
            inv.slots[i] = ItemStack::EMPTY;
            if meta.is_none() {
                meta = inv.meta(i).cloned();
            }
            inv.set_meta(i, None);
        }
    }
    let stack = if taken == 0 {
        ItemStack::EMPTY
    } else {
        ItemStack {
            count: taken,
            ..wanted
        }
    };
    (stack, meta)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::minecraft_data::Profession;

    fn data() -> bool {
        crate::minecraft_data::init()
    }

    fn item(name: &str, count: u8) -> ItemStack {
        crate::minecraft_data::item_id_by_name(name)
            .and_then(|id| u16::try_from(id).ok())
            .map(|id| ItemStack::new_item(id, count))
            .unwrap_or(ItemStack::EMPTY)
    }

    fn farmer() -> MerchantState {
        MerchantState::new(VillagerState::new(Profession::Farmer, 7))
    }

    #[test]
    fn selecting_a_trade_and_paying_produces_the_result() {
        if !data() {
            return;
        }
        let mut m = farmer();
        assert!(m.offer_count() > 0);
        assert!(m.select(0));
        let offer = *m.selected_offer().unwrap();
        m.input1 = ItemStack {
            count: offer.modified_buy_count(),
            ..offer.buy
        };
        if let Some(buy2) = offer.buy2 {
            m.input2 = buy2;
        }
        assert_eq!(m.result(), Some(offer.sell));
    }

    #[test]
    fn taking_result_consumes_inputs_and_increments_uses_and_xp() {
        if !data() {
            return;
        }
        let mut m = farmer();
        let offer = *m.selected_offer().unwrap();
        let before_xp = m.villager.xp();
        // Un exemplaire en trop doit rester dans le slot après l'échange.
        m.input1 = ItemStack {
            count: offer.modified_buy_count().saturating_add(1),
            ..offer.buy
        };
        if let Some(buy2) = offer.buy2 {
            m.input2 = ItemStack {
                count: buy2.count.saturating_add(1),
                ..buy2
            };
        }
        let sold = m.take_result().expect("échange");
        assert_eq!(sold, offer.sell);
        assert_eq!(m.remaining_uses(0), offer.max_uses - 1);
        assert_eq!(m.villager.xp(), before_xp + offer.xp);
        assert_eq!(m.input1.count, 1);
        if let Some(buy2) = offer.buy2 {
            assert_eq!(m.input2.count, 1);
        }
    }

    #[test]
    fn out_of_stock_has_no_result_and_restock_restores_it() {
        if !data() {
            return;
        }
        let mut m = farmer();
        // Offre de test sans XP : pas de montée de niveau qui ajouterait des
        // offres avant l'épuisement (`VillagerState.apply_trade`).
        let mut offer = *m.selected_offer().unwrap();
        offer.xp = 0;
        offer.max_uses = 2;
        m.villager.offers[0] = offer;
        m.villager.uses[0] = 0;
        m.input1 = ItemStack {
            count: offer.modified_buy_count(),
            ..offer.buy
        };
        if let Some(buy2) = offer.buy2 {
            m.input2 = buy2;
        }
        for _ in 0..offer.max_uses {
            let _ = m.take_result();
            m.input1 = ItemStack {
                count: offer.modified_buy_count(),
                ..offer.buy
            };
            if let Some(buy2) = offer.buy2 {
                m.input2 = buy2;
            }
        }
        assert!(m.is_out_of_stock(0));
        assert_eq!(m.result(), None);
        m.restock();
        assert!(!m.is_out_of_stock(0));
        // `Villager.restock` met d'abord à jour la demande : le prix effectif
        // peut augmenter, il faut donc régler le nouveau coût (`getCostA`).
        m.input1 = m.cost1(0);
        assert_eq!(m.result(), Some(offer.sell));
    }

    #[test]
    fn scrolling_is_bounded_to_seven_visible_rows() {
        if !data() {
            return;
        }
        // Une offre de paysan dépasse rarement 7 lignes : on duplique pour
        // tester la géométrie de défilement.
        let mut m = farmer();
        while m.villager.offers.len() <= VISIBLE_TRADES {
            let o = m.villager.offers[0];
            m.villager.offers.push(o);
            m.villager.uses.push(0);
        }
        assert_eq!(m.max_scroll(), m.offer_count() - VISIBLE_TRADES);
        assert!(m.scroll_by(1));
        assert_eq!(m.scroll, 1);
        assert!(m.select(m.offer_count() - 1));
        assert_eq!(m.scroll, m.max_scroll());
        assert!(m.scroll_by(99) == false);
        assert_eq!(m.scroll, m.max_scroll());
    }

    /// `MerchantState::new_for_player` applique la réputation des potins
    /// (positive = remise, négative = majoration).
    #[test]
    fn reputation_gossip_appliquee_aux_prix() {
        if !data() {
            return;
        }
        let player = [12, 34, 56, 78];
        let mut villager = VillagerState::new(Profession::Librarian, 21);
        villager.gossips.add(
            player,
            crate::entity::villager::GossipType::MajorPositive,
            100,
        );
        let base = villager.offers[0].cost_a_count();
        let m = MerchantState::new_for_player(villager.clone(), player);
        assert!(m.villager.offers[0].special_price < 0);
        assert!(m.villager.offers[0].cost_a_count() < base);
        // Un autre joueur ne bénéficie pas de ces potins.
        let other = MerchantState::new_for_player(villager, [0, 0, 0, 1]);
        assert_eq!(other.villager.offers[0].special_price, 0);
    }
}
