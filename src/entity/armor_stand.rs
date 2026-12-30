// entity/armor_stand.rs — Portage monde de `ArmorStand` (Minecraft Java 1.20.1).
//
// Source : `world/entity/decoration/ArmorStand.java`, `world/item/ArmorStandItem.java`,
// `world/entity/EntityType.java:170` (`sized(0.5F, 1.975F)`).
//
// L'armor stand n'est **pas** un `Mob` (il étend `LivingEntity`) : il vit donc
// hors du registre des 79 mobs, dans sa propre liste (`WorldsUi::armor_stands`).
// Ce module ne contient que l'état monde testable sans GPU :
//   - flags `invisible`/`small`/`showArms`/`noBasePlate`/`marker` + `disabledSlots` ;
//   - poses des 6 parties (`Rotations`, degrés) avec les valeurs par défaut Vanilla ;
//   - équipement 4 slots d'armure + 2 mains (ordre `ArmorItems`/`HandItems`),
//     avec `ItemMeta` et compound brut conservés par emplacement
//     (`swap_equipped_item`, `set_equipped_item`) ;
//   - `interactAt` : équiper/déséquiper (règles `getClickedSlot`/`swapItem`) ;
//   - gravité + collision (`LivingEntity.travel`, pas de marche : `setMaxUpStep(0)`) ;
//   - `hurt` simplifié (créatif → destruction immédiate ; survie → 2e coup en
//     5 ticks → destruction + drops).
//
// Le rendu correspondant vit dans `render::entity::armor_stand` ; la conversion
// NBT Java/natif dans `world::java_entity`. Coordonnées moteur : Y 0..383,
// `min_y = -64`.

use cgmath::Vector3;

use crate::entity::mob::{EquippedItem, EquippedItems};
use crate::inventory::ItemStack;
use crate::physics;
use crate::physics::collision::sweep_movement;
use crate::world::world::World;

/// `ArmorStand.WOBBLE_TIME` : durée de l'oscillation après un coup (ticks).
pub const WOBBLE_TIME: i32 = 5;
/// `EntityType.ARMOR_STAND.sized(0.5F, 1.975F)`.
pub const WIDTH: f32 = 0.5;
pub const HEIGHT: f32 = 1.975;
/// `ArmorStand.FEET_OFFSET`/`CHEST_OFFSET`/`LEGS_OFFSET`/`HEAD_OFFSET`.
pub const FEET_OFFSET: f32 = 0.1;
pub const CHEST_OFFSET: f32 = 0.9;
pub const LEGS_OFFSET: f32 = 0.4;
pub const HEAD_OFFSET: f32 = 1.6;
/// `ArmorStand.DISABLE_TAKING_OFFSET` / `DISABLE_PUTTING_OFFSET`.
pub const DISABLE_TAKING_OFFSET: i32 = 8;
pub const DISABLE_PUTTING_OFFSET: i32 = 16;
/// `CLIENT_FLAG_*` (octet synchronisé `DATA_CLIENT_FLAGS`).
pub const CLIENT_FLAG_SMALL: u8 = 1;
pub const CLIENT_FLAG_SHOW_ARMS: u8 = 4;
pub const CLIENT_FLAG_NO_BASEPLATE: u8 = 8;
pub const CLIENT_FLAG_MARKER: u8 = 16;

/// `ArmorStand` : 6 parties dans l'ordre `Pose` NBT.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PosePart {
    Head,
    Body,
    LeftArm,
    RightArm,
    LeftLeg,
    RightLeg,
}

impl PosePart {
    /// Ordre de `ArmorStand.readPose`/`writePose`.
    pub const ALL: [PosePart; 6] = [
        PosePart::Head,
        PosePart::Body,
        PosePart::LeftArm,
        PosePart::RightArm,
        PosePart::LeftLeg,
        PosePart::RightLeg,
    ];

    /// Clé NBT (`Pose.Head`, `Pose.Body`, …).
    pub fn nbt_key(self) -> &'static str {
        match self {
            PosePart::Head => "Head",
            PosePart::Body => "Body",
            PosePart::LeftArm => "LeftArm",
            PosePart::RightArm => "RightArm",
            PosePart::LeftLeg => "LeftLeg",
            PosePart::RightLeg => "RightLeg",
        }
    }
}

/// `Rotations` (3 angles en **degrés**, ordre XYZ de `setupAnim`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rotations {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Rotations {
    pub const ZERO: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };

    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    /// Angles en radians (rendu `ArmorStandArmorModel.setupAnim`).
    pub fn radians(self) -> [f32; 3] {
        [
            self.x.to_radians(),
            self.y.to_radians(),
            self.z.to_radians(),
        ]
    }
}

impl Default for Rotations {
    fn default() -> Self {
        Self::ZERO
    }
}

/// Poses par défaut exactes (`ArmorStand.java:49-54`).
pub const DEFAULT_HEAD_POSE: Rotations = Rotations::new(0.0, 0.0, 0.0);
pub const DEFAULT_BODY_POSE: Rotations = Rotations::new(0.0, 0.0, 0.0);
pub const DEFAULT_LEFT_ARM_POSE: Rotations = Rotations::new(-10.0, 0.0, -10.0);
pub const DEFAULT_RIGHT_ARM_POSE: Rotations = Rotations::new(-15.0, 0.0, 10.0);
pub const DEFAULT_LEFT_LEG_POSE: Rotations = Rotations::new(-1.0, 0.0, -1.0);
pub const DEFAULT_RIGHT_LEG_POSE: Rotations = Rotations::new(1.0, 0.0, 1.0);

/// Emplacement d'équipement cliquable, avec l'indice Vanilla
/// (`EquipmentSlot.getFilterFlag`) utilisé par `DisabledSlots`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EquipSlot {
    MainHand,
    OffHand,
    Feet,
    Legs,
    Chest,
    Head,
}

impl EquipSlot {
    pub const ALL: [EquipSlot; 6] = [
        EquipSlot::MainHand,
        EquipSlot::OffHand,
        EquipSlot::Feet,
        EquipSlot::Legs,
        EquipSlot::Chest,
        EquipSlot::Head,
    ];

    /// `EquipmentSlot.getFilterFlag()` (main 0, off 5, pieds 1, jambes 2,
    /// torse 3, tête 4).
    pub fn filter_flag(self) -> i32 {
        match self {
            EquipSlot::MainHand => 0,
            EquipSlot::OffHand => 5,
            EquipSlot::Feet => 1,
            EquipSlot::Legs => 2,
            EquipSlot::Chest => 3,
            EquipSlot::Head => 4,
        }
    }

    pub fn is_hand(self) -> bool {
        matches!(self, EquipSlot::MainHand | EquipSlot::OffHand)
    }

    /// Indice dans `ArmorItems` (pieds → tête).
    pub fn armor_index(self) -> Option<usize> {
        match self {
            EquipSlot::Feet => Some(0),
            EquipSlot::Legs => Some(1),
            EquipSlot::Chest => Some(2),
            EquipSlot::Head => Some(3),
            _ => None,
        }
    }

    /// Indice dans `HandItems` (main → secondaire).
    pub fn hand_index(self) -> Option<usize> {
        match self {
            EquipSlot::MainHand => Some(0),
            EquipSlot::OffHand => Some(1),
            _ => None,
        }
    }
}

/// Un armor stand (état monde).
#[derive(Clone, Debug, PartialEq)]
pub struct ArmorStand {
    /// Pieds de l'entité (Y moteur).
    pub position: Vector3<f32>,
    /// `Entity.xo/yo/zo` : position au tick précédent (rendu interpolé).
    pub prev_position: Vector3<f32>,
    pub velocity: Vector3<f32>,
    /// Lacet **moteur** (0 = +X) ; Java = `yaw - 90`.
    pub yaw: f32,
    pub yaw_prev: f32,
    pub pitch: f32,
    pub on_ground: bool,
    /// `Entity.NoGravity`.
    pub no_gravity: bool,
    pub health: f32,
    pub invisible: bool,
    pub small: bool,
    pub show_arms: bool,
    pub no_base_plate: bool,
    pub marker: bool,
    /// `DisabledSlots` (bits `filterFlag`, `+8` retrait, `+16` dépôt).
    pub disabled_slots: i32,
    /// Ticks restants de la fenêtre de « second coup » (`lastHit`) et de
    /// l'oscillation de rendu (`WOBBLE_TIME`).
    pub hit_ticks: i32,
    pub uuid: Option<[i32; 4]>,
    pub poses: [Rotations; 6],
    /// `ArmorItems` (pieds, jambes, torse, tête) puis `HandItems` (main, off).
    pub equipment: EquippedItems,
    /// `Entity.hasCustomName()` (`CustomName` NBT / nom de l'item posé par un
    /// distributeur ou un joueur). `None` = nom par défaut de l'entité.
    pub custom_name: Option<String>,
}

impl ArmorStand {
    /// Crée un stand avec les poses et flags Vanilla par défaut.
    pub fn new(position: Vector3<f32>, yaw: f32, uuid: Option<[i32; 4]>) -> Self {
        Self {
            position,
            prev_position: position,
            velocity: Vector3::new(0.0, 0.0, 0.0),
            yaw,
            yaw_prev: yaw,
            pitch: 0.0,
            on_ground: false,
            no_gravity: false,
            health: 20.0,
            invisible: false,
            small: false,
            show_arms: false,
            no_base_plate: false,
            marker: false,
            disabled_slots: 0,
            hit_ticks: 0,
            uuid,
            poses: [
                DEFAULT_HEAD_POSE,
                DEFAULT_BODY_POSE,
                DEFAULT_LEFT_ARM_POSE,
                DEFAULT_RIGHT_ARM_POSE,
                DEFAULT_LEFT_LEG_POSE,
                DEFAULT_RIGHT_LEG_POSE,
            ],
            equipment: EquippedItems::default(),
            custom_name: None,
        }
    }

    /// Identifiant Java (`ArmorStand.getType()`).
    pub fn entity_id(&self) -> &'static str {
        "minecraft:armor_stand"
    }

    pub fn pose(&self, part: PosePart) -> Rotations {
        self.poses[part as usize]
    }

    pub fn set_pose(&mut self, part: PosePart, pose: Rotations) {
        self.poses[part as usize] = pose;
    }

    /// Largeur/hauteur courantes (`getDimensionsMarker`).
    pub fn dimensions(&self) -> (f32, f32) {
        if self.marker {
            (0.0, 0.0)
        } else if self.small {
            (WIDTH * 0.5, HEIGHT * 0.5)
        } else {
            (WIDTH, HEIGHT)
        }
    }

    /// `AABB` centrée sur `position` (pieds au sol).
    pub fn aabb(&self) -> crate::physics::collision::Aabb {
        let (width, height) = self.dimensions();
        let half = width * 0.5;
        crate::physics::collision::Aabb {
            min: cgmath::Point3::new(
                self.position.x - half,
                self.position.y,
                self.position.z - half,
            ),
            max: cgmath::Point3::new(
                self.position.x + half,
                self.position.y + height,
                self.position.z + half,
            ),
        }
    }

    /// `hasPhysics()` : `!marker && !noGravity`.
    pub fn has_physics(&self) -> bool {
        !self.marker && !self.no_gravity
    }

    /// Octet `DATA_CLIENT_FLAGS` (bits `CLIENT_FLAG_*`).
    pub fn client_flags(&self) -> u8 {
        (if self.small { CLIENT_FLAG_SMALL } else { 0 })
            | (if self.show_arms {
                CLIENT_FLAG_SHOW_ARMS
            } else {
                0
            })
            | (if self.no_base_plate {
                CLIENT_FLAG_NO_BASEPLATE
            } else {
                0
            })
            | (if self.marker { CLIENT_FLAG_MARKER } else { 0 })
    }

    /// `isDisabled(slot)` : flag `filterFlag`, ou main sans `ShowArms`.
    pub fn is_disabled(&self, slot: EquipSlot) -> bool {
        (self.disabled_slots & (1 << slot.filter_flag())) != 0
            || (slot.is_hand() && !self.show_arms)
    }

    /// `getItemBySlot`.
    pub fn item(&self, slot: EquipSlot) -> &EquippedItem {
        match slot {
            EquipSlot::MainHand => &self.equipment.main_hand,
            EquipSlot::OffHand => &self.equipment.off_hand,
            EquipSlot::Feet => &self.equipment.feet,
            EquipSlot::Legs => &self.equipment.legs,
            EquipSlot::Chest => &self.equipment.chest,
            EquipSlot::Head => &self.equipment.head,
        }
    }

    fn item_mut(&mut self, slot: EquipSlot) -> &mut EquippedItem {
        match slot {
            EquipSlot::MainHand => &mut self.equipment.main_hand,
            EquipSlot::OffHand => &mut self.equipment.off_hand,
            EquipSlot::Feet => &mut self.equipment.feet,
            EquipSlot::Legs => &mut self.equipment.legs,
            EquipSlot::Chest => &mut self.equipment.chest,
            EquipSlot::Head => &mut self.equipment.head,
        }
    }

    /// `hasItemInSlot` (un item Java inconnu conserve son NBT et compte).
    pub fn has_item_in_slot(&self, slot: EquipSlot) -> bool {
        !self.item(slot).is_empty()
    }

    /// `setItemSlot` (les métadonnées typées de la pile sont celles du
    /// `ItemStack` ; `raw`/`meta` Java précédents sont invalidés).
    pub fn set_item(&mut self, slot: EquipSlot, stack: ItemStack) {
        let item = self.item_mut(slot);
        item.stack = stack;
        item.raw = None;
        item.meta = None;
    }

    /// `setItemSlot` avec `EquippedItem` complet : conserve `ItemMeta` (nom,
    /// enchantements/reflet, ornementation `Trim`, teinte cuir) et le compound
    /// brut éventuel de la pile déposée sur le stand.
    pub fn set_equipped_item(&mut self, slot: EquipSlot, item: EquippedItem) {
        *self.item_mut(slot) = item;
    }

    /// `ArmorStand.getClickedSlot` : emplacement désigné par la hauteur locale
    /// du clic (`offset_y` depuis les pieds).
    pub fn clicked_slot(&self, offset_y: f32) -> EquipSlot {
        let small = self.small;
        let y = if small { offset_y * 2.0 } else { offset_y };
        let mut slot = EquipSlot::MainHand;
        if y >= FEET_OFFSET
            && y < FEET_OFFSET + if small { 0.8 } else { 0.45 }
            && self.has_item_in_slot(EquipSlot::Feet)
        {
            slot = EquipSlot::Feet;
        } else if y >= CHEST_OFFSET + if small { 0.3 } else { 0.0 }
            && y < CHEST_OFFSET + if small { 1.0 } else { 0.7 }
            && self.has_item_in_slot(EquipSlot::Chest)
        {
            slot = EquipSlot::Chest;
        } else if y >= LEGS_OFFSET
            && y < LEGS_OFFSET + if small { 1.0 } else { 0.8 }
            && self.has_item_in_slot(EquipSlot::Legs)
        {
            slot = EquipSlot::Legs;
        } else if y >= HEAD_OFFSET && self.has_item_in_slot(EquipSlot::Head) {
            slot = EquipSlot::Head;
        } else if !self.has_item_in_slot(EquipSlot::MainHand)
            && self.has_item_in_slot(EquipSlot::OffHand)
        {
            slot = EquipSlot::OffHand;
        }
        slot
    }

    /// `swapItem` : applique l'échange avec la main du joueur.
    ///
    /// Retourne la **nouvelle pile tenue** (celle qui remplace la main du
    /// joueur), ou `None` si l'opération est refusée (slot désactivé, retrait
    /// interdit, pile > 1 sur un slot occupé).
    ///
    /// - créatif + slot vide : copie à 1, la main du joueur est inchangée ;
    /// - pile tenue > 1 : un seul item est déposé, la pile diminue de 1 ;
    /// - sinon : échange standard (le slot reçoit la main, la main reçoit
    ///   l'ancien contenu).
    pub fn swap_item(
        &mut self,
        slot: EquipSlot,
        held: ItemStack,
        creative: bool,
    ) -> Option<ItemStack> {
        let held = EquippedItem {
            stack: held,
            ..EquippedItem::default()
        };
        self.swap_equipped_item(slot, held, creative)
            .map(|item| item.stack)
    }

    /// `swapItem` avec métadonnées : la pile déposée sur le stand conserve son
    /// `ItemMeta` (ornementation `Trim`, reflet, teinte cuir, nom) et son
    /// compound brut ; la pile retirée est renvoyée avec les siens
    /// (`EquippedItem`). Mêmes règles que [`ArmorStand::swap_item`] :
    /// créatif sur slot vide → copie à 1 et main inchangée ; pile > 1 → un seul
    /// exemplaire déposé, la pile rendue garde `meta`/`raw` ; sinon échange.
    pub fn swap_equipped_item(
        &mut self,
        slot: EquipSlot,
        held: EquippedItem,
        creative: bool,
    ) -> Option<EquippedItem> {
        let current = self.item(slot).clone();
        if !self.item(slot).is_empty()
            && (self.disabled_slots & (1 << (slot.filter_flag() + DISABLE_TAKING_OFFSET))) != 0
        {
            return None;
        }
        if self.item(slot).is_empty()
            && (self.disabled_slots & (1 << (slot.filter_flag() + DISABLE_PUTTING_OFFSET))) != 0
        {
            return None;
        }
        let held_empty = held.stack.is_empty() && held.raw.is_none();
        if creative && self.item(slot).is_empty() && !held_empty {
            self.set_equipped_item(
                slot,
                EquippedItem {
                    stack: ItemStack {
                        count: 1,
                        ..held.stack
                    },
                    ..held.clone()
                },
            );
            return Some(held);
        }
        if held.stack.count > 1 {
            if !self.item(slot).is_empty() {
                return None;
            }
            self.set_equipped_item(
                slot,
                EquippedItem {
                    stack: ItemStack {
                        count: 1,
                        ..held.stack
                    },
                    ..held.clone()
                },
            );
            return Some(EquippedItem {
                stack: ItemStack {
                    count: held.stack.count - 1,
                    ..held.stack
                },
                ..held
            });
        }
        self.set_equipped_item(slot, held);
        Some(current)
    }

    /// `ArmorStandItem` : yaw de pose (multiple de 45°, `Mth.wrapDegrees(player - 180)`).
    pub fn placement_yaw(player_yaw: f32) -> f32 {
        let wrapped = (player_yaw - 180.0).rem_euclid(360.0);
        ((wrapped + 22.5) / 45.0).floor() * 45.0
    }

    /// Tick : décompte de la fenêtre de coup + gravité/collision.
    ///
    /// `LivingEntity.travel` sans IA ni marche (`setMaxUpStep(0)`) : seule la
    /// chute est simulée, avec le balayage de collision Vanilla du moteur.
    pub fn tick(&mut self, world: &World) {
        // `ClientLevel.tickNonPassenger` → `Entity.setOldPosAndRot`.
        self.prev_position = self.position;
        self.yaw_prev = self.yaw;
        if self.hit_ticks > 0 {
            self.hit_ticks -= 1;
        }
        if !self.has_physics() {
            return;
        }
        self.velocity.y = (self.velocity.y - physics::GRAVITY) * physics::VERTICAL_DRAG;
        if self.velocity.y < physics::TERMINAL_VELOCITY {
            self.velocity.y = physics::TERMINAL_VELOCITY;
        }
        let aabb = self.aabb();
        let moved = sweep_movement(world, &aabb, self.velocity);
        self.position += moved;
        let falling = self.velocity.y < 0.0;
        self.on_ground = falling && moved.y > self.velocity.y + 1.0e-4;
        if (moved.x - self.velocity.x).abs() > 1.0e-4 {
            self.velocity.x = 0.0;
        }
        if (moved.z - self.velocity.z).abs() > 1.0e-4 {
            self.velocity.z = 0.0;
        }
        if (moved.y - self.velocity.y).abs() > 1.0e-4 {
            self.velocity.y = 0.0;
        }
    }

    /// `hurt` simplifié : un coup hors créatif fait osciller le stand et arme
    /// la fenêtre de 5 ticks ; un second coup dans cette fenêtre le détruit.
    /// Retourne `true` si le stand doit être retiré.
    pub fn hurt(&mut self, creative: bool) -> bool {
        if creative {
            return true;
        }
        if self.hit_ticks > 0 {
            true
        } else {
            self.hit_ticks = WOBBLE_TIME;
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stand() -> ArmorStand {
        ArmorStand::new(Vector3::new(0.0, 64.0, 0.0), 90.0, None)
    }

    #[test]
    fn poses_par_defaut_vanilla() {
        let s = stand();
        assert_eq!(s.pose(PosePart::Head), Rotations::ZERO);
        assert_eq!(s.pose(PosePart::LeftArm), Rotations::new(-10.0, 0.0, -10.0));
        assert_eq!(s.pose(PosePart::RightArm), Rotations::new(-15.0, 0.0, 10.0));
        assert_eq!(s.pose(PosePart::LeftLeg), Rotations::new(-1.0, 0.0, -1.0));
        assert_eq!(s.pose(PosePart::RightLeg), Rotations::new(1.0, 0.0, 1.0));
    }

    #[test]
    fn flags_client_vanilla() {
        let mut s = stand();
        assert_eq!(s.client_flags(), 0);
        s.small = true;
        s.show_arms = true;
        s.no_base_plate = true;
        s.marker = true;
        assert_eq!(
            s.client_flags(),
            CLIENT_FLAG_SMALL
                | CLIENT_FLAG_SHOW_ARMS
                | CLIENT_FLAG_NO_BASEPLATE
                | CLIENT_FLAG_MARKER
        );
    }

    #[test]
    fn dimensions_marker_et_bebe() {
        let mut s = stand();
        assert_eq!(s.dimensions(), (0.5, 1.975));
        s.small = true;
        assert_eq!(s.dimensions(), (0.25, 0.9875));
        s.marker = true;
        assert_eq!(s.dimensions(), (0.0, 0.0));
    }

    #[test]
    fn slots_desactives_et_mains_sans_bras() {
        let mut s = stand();
        // Main désactivée tant que ShowArms est faux.
        assert!(s.is_disabled(EquipSlot::MainHand));
        s.show_arms = true;
        assert!(!s.is_disabled(EquipSlot::MainHand));
        // Retrait de la tête interdit.
        s.disabled_slots = 1 << (EquipSlot::Head.filter_flag() + DISABLE_TAKING_OFFSET);
        let item = ItemStack::new_item(1, 1);
        s.set_item(EquipSlot::Head, item);
        assert!(s
            .swap_item(EquipSlot::Head, ItemStack::EMPTY, false)
            .is_none());
        // Dépôt de bottes interdit.
        s.disabled_slots = 1 << (EquipSlot::Feet.filter_flag() + DISABLE_PUTTING_OFFSET);
        assert!(s
            .swap_item(EquipSlot::Feet, ItemStack::new_item(2, 1), false)
            .is_none());
    }

    #[test]
    fn swap_remplace_la_main_et_rend_l_ancien_item() {
        let mut s = stand();
        s.show_arms = true;
        let a = ItemStack::new_item(1, 1);
        let b = ItemStack::new_item(2, 1);
        assert_eq!(
            s.swap_item(EquipSlot::MainHand, a, false),
            Some(ItemStack::EMPTY)
        );
        assert_eq!(s.item(EquipSlot::MainHand).stack, a);
        assert_eq!(s.swap_item(EquipSlot::MainHand, b, false), Some(a));
        assert_eq!(s.item(EquipSlot::MainHand).stack, b);
    }

    #[test]
    fn swap_pile_multiple_depose_un_seul_item() {
        let mut s = stand();
        s.show_arms = true;
        let held = ItemStack::new_item(3, 5);
        let new_held = s.swap_item(EquipSlot::MainHand, held, false).unwrap();
        assert_eq!(new_held.count, 4);
        assert_eq!(s.item(EquipSlot::MainHand).stack.count, 1);
        // Slot occupé : refuse une pile > 1.
        assert!(s.swap_item(EquipSlot::MainHand, held, false).is_none());
    }

    #[test]
    fn swap_creatif_ne_consomme_pas_la_main() {
        let mut s = stand();
        s.show_arms = true;
        let held = ItemStack::new_item(4, 64);
        assert_eq!(s.swap_item(EquipSlot::MainHand, held, true), Some(held));
        assert_eq!(s.item(EquipSlot::MainHand).stack.count, 1);
    }

    #[test]
    fn clic_hauteur_choisit_le_slot_occupe() {
        let mut s = stand();
        let head = ItemStack::new_item(5, 1);
        s.set_item(EquipSlot::Head, head);
        assert_eq!(s.clicked_slot(1.7), EquipSlot::Head);
        // Tête vide : plus d'emplacement d'armure occupé → main par défaut.
        s.set_item(EquipSlot::Head, ItemStack::EMPTY);
        assert_eq!(s.clicked_slot(1.7), EquipSlot::MainHand);
        // Seuils `small` : d0 est doublé.
        s.small = true;
        s.set_item(EquipSlot::Feet, ItemStack::new_item(6, 1));
        assert_eq!(s.clicked_slot(0.06), EquipSlot::Feet);
        assert_eq!(s.clicked_slot(0.3), EquipSlot::Feet);
        assert_eq!(s.clicked_slot(0.75), EquipSlot::MainHand);
    }

    /// `swap_equipped_item` conserve `ItemMeta`/`raw` dans les deux sens
    /// (dépôt d'une pièce ornée sur le stand, puis récupération).
    #[test]
    fn swap_equipped_conserve_meta_et_raw() {
        let mut s = stand();
        let helmet = ItemStack::new_item(1, 1);
        let mut meta = crate::minecraft_data::ItemMeta::new();
        meta.add("protection", 4);
        meta.trim = Some(crate::minecraft_data::ArmorTrim {
            pattern: "minecraft:coast".into(),
            material: "minecraft:gold".into(),
        });
        let raw = mc_anvil::nbt::Tag::Compound(vec![(
            "tag".to_string(),
            mc_anvil::nbt::Tag::Int(7),
        )]);
        let held = EquippedItem {
            stack: helmet,
            meta: Some(meta.clone()),
            raw: Some(raw.clone()),
            drop_chance: 0.085,
        };
        let back = s
            .swap_equipped_item(EquipSlot::Head, held.clone(), false)
            .expect("échange");
        assert!(back.stack.is_empty() && back.meta.is_none());
        let stored = s.item(EquipSlot::Head);
        assert_eq!(stored.stack, helmet);
        assert_eq!(stored.meta.as_ref(), Some(&meta));
        assert_eq!(stored.raw.as_ref(), Some(&raw));

        // Pile > 1 : un exemplaire déposé, la pile rendue garde meta et raw.
        let mut s2 = stand();
        let second = EquippedItem {
            stack: ItemStack::new_item(2, 5),
            meta: Some(meta.clone()),
            raw: Some(raw.clone()),
            drop_chance: 0.085,
        };
        let rest = s2
            .swap_equipped_item(EquipSlot::Head, second.clone(), false)
            .expect("dépôt partiel");
        assert_eq!(rest.stack.count, 4);
        assert_eq!(rest.meta, second.meta);
        assert_eq!(rest.raw, second.raw);
        assert_eq!(s2.item(EquipSlot::Head).stack.count, 1);
        assert_eq!(s2.item(EquipSlot::Head).meta, second.meta);
        // Slot occupé : refuse une pile > 1.
        assert!(s2
            .swap_equipped_item(EquipSlot::Head, second, false)
            .is_none());
    }

    #[test]
    fn yaw_de_pose_est_multiple_de_45() {
        assert_eq!(ArmorStand::placement_yaw(0.0), 180.0);
        assert_eq!(ArmorStand::placement_yaw(90.0), 270.0);
        assert_eq!(ArmorStand::placement_yaw(180.0), 0.0);
        assert_eq!(ArmorStand::placement_yaw(200.0), 0.0);
        assert_eq!(ArmorStand::placement_yaw(225.0), 45.0);
    }

    #[test]
    fn deuxieme_coup_dans_la_fenetre_detruit() {
        let mut s = stand();
        assert!(!s.hurt(false));
        assert_eq!(s.hit_ticks, WOBBLE_TIME);
        assert!(s.hurt(false));
        let mut s = stand();
        assert!(!s.hurt(false));
        for _ in 0..=WOBBLE_TIME {
            s.hit_ticks -= 1;
        }
        assert!(!s.hurt(false), "après 5 ticks, le premier coup recommence");
    }
}
