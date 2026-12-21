//! Menu de la balise (`net.minecraft.world.inventory.BeaconMenu`, 1.20.1) :
//! un unique slot de paiement (`ItemTags.BEACON_PAYMENT_ITEMS`, pile de 1),
//! trois valeurs de données (`Levels`, `Primary`, `Secondary`) et les boutons
//! d'effets de `BeaconScreen`.
//!
//! Le menu ne touche pas le registre : l'état du block entity est lu à
//! l'ouverture (`App::open_beacon`) et réécrit à la confirmation
//! (`BeaconMenu.updateEffects` → `blockEntityChanged`).

use crate::inventory::ItemStack;
use crate::world::block_entity::Pos;

/// Contenu et sélections de l'écran de balise.
#[derive(Debug, Clone, PartialEq)]
pub struct BeaconMenuState {
    /// Position du bloc de balise ouvert.
    pub pos: Pos,
    /// `BeaconBlockEntity.levels` (0..4), recopié à l'ouverture.
    pub levels: i32,
    /// Slot de paiement (`PaymentSlot`, pile de 1).
    pub payment: ItemStack,
    /// Effet primaire sélectionné à l'écran (`BeaconScreen.primary`).
    pub primary: Option<i32>,
    /// Effet secondaire sélectionné (`BeaconScreen.secondary`).
    pub secondary: Option<i32>,
}

impl BeaconMenuState {
    pub fn new(
        pos: Pos,
        levels: i32,
        primary: Option<i32>,
        secondary: Option<i32>,
    ) -> Self {
        Self {
            pos,
            levels: levels.clamp(0, crate::world::block_entity::beacon::MAX_LEVELS),
            payment: ItemStack::EMPTY,
            primary,
            secondary,
        }
    }

    /// `BeaconMenu.hasPayment` : le slot de paiement est occupé.
    pub fn has_payment(&self) -> bool {
        !self.payment.is_empty()
    }

    /// `PaymentSlot.mayPlace` : tout item du tag de paiement.
    pub fn may_place(&self, stack: ItemStack) -> bool {
        crate::world::block_entity::beacon::is_payment_item(stack)
    }

    /// `PaymentSlot.getMaxStackSize` : 1 (utilisé par `quickMoveStack` et les
    /// transferts).
    pub fn max_stack_size(&self) -> u8 {
        1
    }

    /// Un bouton d'effet est-il actif ? (`tier < levels`, `BeaconPowerButton`)
    pub fn effect_active(&self, tier: usize) -> bool {
        (tier as i32) < self.levels
    }

    /// Bouton « upgrade » visible : un effet primaire est sélectionné
    /// (`BeaconUpgradePowerButton.updateStatus`).
    pub fn upgrade_visible(&self) -> bool {
        self.primary.is_some()
    }

    /// Sélection d'un effet (`BeaconPowerButton.onPress`).
    ///
    /// `row` = index dans `BEACON_EFFECTS` (0..=3 ; 3 = ligne secondaire),
    /// `index` = colonne. Refusé si le tier n'est pas débloqué.
    pub fn select(&mut self, row: usize, index: usize) -> bool {
        let Some(&effect) = crate::world::block_entity::beacon::BEACON_EFFECTS
            .get(row)
            .and_then(|row| row.get(index))
        else {
            return false;
        };
        if !self.effect_active(row) {
            return false;
        }
        if row < 3 {
            self.primary = Some(effect);
        } else {
            self.secondary = Some(effect);
        }
        true
    }

    /// Bouton « upgrade » : le secondaire prend l'effet primaire
    /// (`BeaconUpgradePowerButton` → amplifier II à la confirmation).
    pub fn select_upgrade(&mut self) -> bool {
        if !self.effect_active(3) {
            return false;
        }
        let Some(primary) = self.primary else {
            return false;
        };
        self.secondary = Some(primary);
        true
    }

    /// `BeaconConfirmButton.updateStatus` : paiement présent et effet primaire
    /// choisi.
    pub fn can_confirm(&self) -> bool {
        self.has_payment() && self.primary.is_some()
    }

    /// `BeaconMenu.updateEffects` : consomme **un** lingot et retourne les
    /// effets à écrire dans le block entity.
    pub fn confirm(&mut self) -> Option<(Option<i32>, Option<i32>)> {
        if !self.can_confirm() {
            return None;
        }
        self.payment.count = self.payment.count.saturating_sub(1);
        if self.payment.count == 0 {
            self.payment = ItemStack::EMPTY;
        }
        Some((self.primary, self.secondary))
    }

    /// Retire le paiement restant à la fermeture (`BeaconMenu.removed` :
    /// `paymentSlot.remove(...)` puis chute au sol).
    pub fn take_payment(&mut self) -> ItemStack {
        std::mem::replace(&mut self.payment, ItemStack::EMPTY)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block_entity::beacon::{DAMAGE_BOOST, JUMP, MOVEMENT_SPEED};

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn item(name: &str) -> ItemStack {
        let id = crate::minecraft_data::item_id_u16(name).expect(name);
        ItemStack::new_item(id, 1)
    }

    /// `BeaconMenu` : pile de 1, tag de paiement, confirmation sans paiement
    /// refusée.
    #[test]
    fn payment_slot_accepts_only_single_beacon_payment_items() {
        data();
        let mut menu = BeaconMenuState::new((0, 64, 0), 2, None, None);
        assert!(!menu.has_payment());
        assert!(menu.may_place(item("iron_ingot")));
        assert!(!menu.may_place(item("stone")));
        assert_eq!(menu.max_stack_size(), 1);

        menu.primary = Some(MOVEMENT_SPEED);
        assert!(!menu.can_confirm(), "paiement requis");
        assert_eq!(menu.confirm(), None);
        menu.payment = item("diamond");
        assert!(menu.can_confirm());
        assert_eq!(menu.confirm(), Some((Some(MOVEMENT_SPEED), None)));
        assert!(!menu.has_payment(), "un lingot consommé");

        // Pile de deux : une seule unité consommée par confirmation.
        menu.payment = item("emerald");
        menu.payment.count = 2;
        assert_eq!(menu.confirm(), Some((Some(MOVEMENT_SPEED), None)));
        assert_eq!(menu.payment.count, 1);
        assert!(menu.has_payment());
    }

    /// Boutons : tier débloqué par le niveau de pyramide, ligne 3 =
    /// secondaire, upgrade = primaire en secondaire.
    #[test]
    fn effect_buttons_respect_pyramid_levels() {
        data();
        let mut menu = BeaconMenuState::new((0, 64, 0), 1, None, None);
        assert!(menu.select(0, 0));
        assert_eq!(menu.primary, Some(MOVEMENT_SPEED));
        assert!(!menu.select(1, 0), "tier 1 verrouillé à niveau 1");
        assert!(!menu.select(3, 0), "regen verrouillée à niveau 1");

        menu.levels = 4;
        assert!(menu.select(1, 1));
        assert_eq!(menu.primary, Some(JUMP));
        assert!(menu.select(3, 0));
        assert_eq!(
            menu.secondary,
            Some(crate::world::block_entity::beacon::REGENERATION)
        );
        assert!(menu.select(2, 0));
        assert_eq!(menu.primary, Some(DAMAGE_BOOST));
        assert!(menu.select_upgrade());
        assert_eq!(menu.secondary, Some(DAMAGE_BOOST));
        assert_eq!(menu.confirm(), None, "toujours sans paiement");
    }

    /// Les indices hors table sont refusés sans panique.
    #[test]
    fn invalid_button_indices_are_ignored() {
        let mut menu = BeaconMenuState::new((0, 64, 0), 4, None, None);
        assert!(!menu.select(4, 0));
        assert!(!menu.select(0, 2));
        assert!(menu.select_upgrade() == false, "aucun primaire");
        assert_eq!(menu.take_payment(), ItemStack::EMPTY);
    }
}
