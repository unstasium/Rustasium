// world/block_entity/chiseled_bookshelf.rs - Bibliothèque sculptée
// (`ChiseledBookShelfBlockEntity`, Minecraft 1.20.1).
//
// Portage de `mcp_reborn/.../block/entity/ChiseledBookShelfBlockEntity.java`
// et `ChiseledBookShelfBlock.java` :
//   · **6 slots** (`MAX_BOOKS_IN_STORAGE`), un livre par slot
//     (`getMaxStackSize` = 1) ;
//   · seuls les items du tag `minecraft:bookshelf_books` sont acceptés
//     (`BOOKSHELF_BOOKS` : book, written_book, enchanted_book, writable_book,
//     knowledge_book — `VanillaItemTagsProvider.java:112`) ; `setItem` filtre,
//     `canPlaceItem` exige en plus un slot **vide** (insertion hopper) ;
//   · `last_interacted_slot` (entier, défaut `-1`) : persistant, il alimente la
//     sortie comparateur (`lastInteractedSlot + 1`) ;
//   · `updateState` reporte l'occupation sur les **six propriétés de bloc**
//     `slot_0_occupied` … `slot_5_occupied` (`SLOT_OCCUPIED_PROPERTIES`) ; le
//     maillage multipart dessine alors `chiseled_bookshelf_occupied_slot_*`
//     au lieu des modèles vides ;
//   · `getHitSlot` : moitié haute (`y >= 0.5`) = rangée 0, sinon rangée 1 ;
//     colonnes `x < 0.375`, `x < 0.6875`, sinon — uniquement sur la face
//     `facing` du bloc (`getRelativeHitCoordinatesForBlockFace`).
//
// Aucun `serverTick` : le tick générique est un no-op.

use std::collections::HashMap;

use crate::inventory::ItemStack;
use crate::world::block::{property, state_with_over};
use crate::world::chunk::Face;
use crate::world::world::World;

use super::{BlockEntity, BlockEntityKind, Pos};

/// Slots de la bibliothèque (`MAX_BOOKS_IN_STORAGE`).
pub const SLOT_COUNT: usize = 6;
/// Livres par rangée (`BOOKS_PER_ROW`).
pub const BOOKS_PER_ROW: usize = 3;
/// Propriétés de bloc dans l'ordre des slots (`SLOT_OCCUPIED_PROPERTIES`).
pub const SLOT_OCCUPIED_PROPERTIES: [&str; SLOT_COUNT] = [
    "slot_0_occupied",
    "slot_1_occupied",
    "slot_2_occupied",
    "slot_3_occupied",
    "slot_4_occupied",
    "slot_5_occupied",
];

/// Vrai si l'id de bloc est une bibliothèque sculptée.
pub fn is_block(id: u16) -> bool {
    crate::minecraft_data::block_name(id) == "chiseled_bookshelf"
}

/// Tag Vanilla `ItemTags.BOOKSHELF_BOOKS` (`VanillaItemTagsProvider` 1.20.1).
pub const BOOKSHELF_BOOKS: [&str; 5] = [
    "book",
    "written_book",
    "enchanted_book",
    "writable_book",
    "knowledge_book",
];

/// Vrai si la pile est un livre accepté par la bibliothèque
/// (`ItemStack.is(ItemTags.BOOKSHELF_BOOKS)`).
pub fn is_bookshelf_book(stack: &ItemStack) -> bool {
    if stack.is_empty() || !stack.item {
        return false;
    }
    let Some(name) = crate::minecraft_data::item_name_by_id(stack.id as u32) else {
        return false;
    };
    BOOKSHELF_BOOKS.contains(&name)
}

/// Vrai si le nom d'item (sans namespace) est un `bookshelf_book`.
pub fn is_bookshelf_book_name(name: &str) -> bool {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    BOOKSHELF_BOOKS.contains(&name)
}

/// État d'une bibliothèque sculptée : 6 piles + `last_interacted_slot`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChiseledBookShelfState {
    pub slots: [ItemStack; SLOT_COUNT],
    /// Dernier slot touché (`-1` = aucun, comme Vanilla).
    pub last_interacted_slot: i32,
}

impl Default for ChiseledBookShelfState {
    fn default() -> Self {
        Self::new()
    }
}

impl ChiseledBookShelfState {
    pub fn new() -> Self {
        Self {
            slots: [ItemStack::EMPTY; SLOT_COUNT],
            last_interacted_slot: -1,
        }
    }

    /// Nombre de livres rangés (`count()`).
    pub fn count(&self) -> usize {
        self.slots.iter().filter(|s| !s.is_empty()).count()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.iter().all(|s| s.is_empty())
    }

    /// `Container.getMaxStackSize` : un livre par slot.
    pub fn max_stack_size(&self) -> u8 {
        1
    }

    /// `canPlaceItem` : livre du tag **et** slot vide.
    pub fn can_place_item(&self, slot: usize, stack: &ItemStack) -> bool {
        slot < SLOT_COUNT && is_bookshelf_book(stack) && self.slots[slot].is_empty()
    }

    /// `setItem` : ne fait rien si l'item n'est pas un livre du tag. Vanilla
    /// n'exige pas un slot vide (le hopper, lui, passe par `canPlaceItem`).
    pub fn set_item(&mut self, slot: usize, stack: ItemStack) -> bool {
        if slot >= SLOT_COUNT || !is_bookshelf_book(&stack) {
            return false;
        }
        self.slots[slot] = stack;
        self.last_interacted_slot = slot as i32;
        true
    }

    /// `removeItem(slot, 1)` : retire la pile entière du slot (un livre).
    pub fn remove_item(&mut self, slot: usize) -> ItemStack {
        let Some(target) = self.slots.get_mut(slot) else {
            return ItemStack::EMPTY;
        };
        let stack = std::mem::replace(target, ItemStack::EMPTY);
        if !stack.is_empty() {
            self.last_interacted_slot = slot as i32;
        }
        stack
    }

    /// `removeItemNoUpdate(slot)`.
    pub fn remove_item_no_update(&mut self, slot: usize) -> ItemStack {
        self.slots
            .get_mut(slot)
            .map(|s| std::mem::replace(s, ItemStack::EMPTY))
            .unwrap_or(ItemStack::EMPTY)
    }

    pub fn clear(&mut self) {
        self.slots = [ItemStack::EMPTY; SLOT_COUNT];
    }

    /// Occupation des six slots (`[bool; 6]`), dans l'ordre des propriétés.
    pub fn occupancy(&self) -> [bool; SLOT_COUNT] {
        std::array::from_fn(|i| !self.slots[i].is_empty())
    }

    /// `getAnalogOutputSignal` : `lastInteractedSlot + 1` (0 si `-1`).
    pub fn comparator_signal(&self) -> u8 {
        (self.last_interacted_slot + 1).clamp(0, 15) as u8
    }

    /// Toutes les piles (drop à la casse, `drain`).
    pub fn drain(&mut self) -> Vec<ItemStack> {
        let mut out = Vec::new();
        for slot in self.slots.iter_mut() {
            if !slot.is_empty() {
                out.push(*slot);
                *slot = ItemStack::EMPTY;
            }
        }
        out
    }

    /// Persistance JSON (`block_entities.json`) : `last_interacted_slot`.
    pub fn save_data(&self, data: &mut HashMap<String, i64>) {
        data.insert(
            "last_interacted_slot".to_string(),
            i64::from(self.last_interacted_slot),
        );
    }

    /// Relit `last_interacted_slot` (borné comme l'entier Vanilla).
    pub fn last_interacted_from(data: &HashMap<String, i64>) -> i32 {
        data.get("last_interacted_slot")
            .copied()
            .and_then(|v| i32::try_from(v).ok())
            .unwrap_or(-1)
            .clamp(-1, SLOT_COUNT as i32 - 1)
    }

    /// `ChiseledBookShelfBlockEntity` n'a pas de `serverTick`.
    pub fn tick(&mut self) {}
}

/// Section de colonne de `getSection` (0, 1 ou 2).
fn section(x: f32) -> usize {
    if x < 0.375 {
        0
    } else if x < 0.6875 {
        1
    } else {
        2
    }
}

/// `getHitSlot(Vec2)` : rangée (`y >= 0.5` → 0, sinon 1) + colonne.
pub fn hit_slot_from_coords(x: f32, y: f32) -> usize {
    let row = if y >= 0.5 { 0 } else { 1 };
    section(x) + row * BOOKS_PER_ROW
}

/// Coordonnées relatives sur la face **facing** de la bibliothèque
/// (`getRelativeHitCoordinatesForBlockFace`) ; `None` si la face cliquée n'est
/// pas celle du bloc (haut/bas ou face opposée).
pub fn relative_hit_coords(
    facing: &str,
    face: Face,
    hit_pos: [f32; 3],
    block_pos: Pos,
) -> Option<(f32, f32)> {
    let expected = match facing {
        "north" => Face::North,
        "south" => Face::South,
        "west" => Face::West,
        "east" => Face::East,
        _ => return None,
    };
    if face != expected {
        return None;
    }
    // `hit.location - blockPos.relative(direction)` : sur la face touchée, la
    // coordonnée perpendiculaire vaut 0 ou 1 ; les formules ci-dessous sont
    // celles de Vanilla (`Vec2(1 - d0, d1)`, etc.).
    let dx = hit_pos[0] - block_pos.0 as f32;
    let dy = hit_pos[1] - block_pos.1 as f32;
    let dz = hit_pos[2] - block_pos.2 as f32;
    let x = match face {
        Face::North => 1.0 - dx,
        Face::South => dx,
        Face::West => dz,
        Face::East => 1.0 - dz,
        Face::Up | Face::Down => return None,
    };
    Some((x, dy))
}

/// Slot visé pour un état et un impact (`getHitSlot`) ; `None` si la face
/// cliquée n'est pas la face `facing`.
pub fn hit_slot(
    state: u16,
    face: Face,
    hit_pos: [f32; 3],
    block_pos: Pos,
) -> Option<usize> {
    let facing = property(state, "facing").unwrap_or("north");
    let (x, y) = relative_hit_coords(facing, face, hit_pos, block_pos)?;
    Some(hit_slot_from_coords(x, y))
}

/// État de bloc avec les six propriétés d'occupation forcées.
pub fn state_with_occupancy(state: u16, occupied: [bool; SLOT_COUNT]) -> Option<u16> {
    let props: Vec<(&str, &str)> = SLOT_OCCUPIED_PROPERTIES
        .iter()
        .enumerate()
        .map(|(i, name)| (*name, if occupied[i] { "true" } else { "false" }))
        .collect();
    state_with_over(state, &props)
}

/// `updateState(slot)` : écrit les propriétés `slot_N_occupied` du bloc.
/// Retourne `true` si l'état a changé (le maillage doit être refait).
pub fn update_block_state(world: &mut World, pos: Pos, shelf: &ChiseledBookShelfState) -> bool {
    let current = world.get_state_world(pos.0, pos.1, pos.2);
    let occupied = shelf.occupancy();
    if SLOT_OCCUPIED_PROPERTIES
        .iter()
        .enumerate()
        .all(|(i, name)| property(current, name) == Some(if occupied[i] { "true" } else { "false" }))
    {
        return false;
    }
    let Some(next) = state_with_occupancy(current, occupied) else {
        return false;
    };
    world.set_state_world(pos.0, pos.1, pos.2, next);
    true
}

/// Réaligne l'état de **toutes** les bibliothèques enregistrées (les hoppers
/// modifient les piles sans passer par le monde). À appeler après le tick des
/// block entities ; les sections sales sont ensuite demandées au maillage par
/// l'appelant (`World::take_dirty_sections`).
pub fn sync_block_states(world: &mut World) {
    for pos in super::positions_of(BlockEntityKind::ChiseledBookShelf) {
        let Some(BlockEntity::ChiseledBookShelf(shelf)) = super::get(pos) else {
            continue;
        };
        update_block_state(world, pos, &shelf);
    }
}

/// Une pile de livre tient dans un slot vide sans empilement possible
/// (`HopperBlockEntity.tryMoveInItem` : une unité à la fois).
pub fn insert_from_hopper(
    shelf: &mut ChiseledBookShelfState,
    stack: ItemStack,
) -> Option<usize> {
    if !is_bookshelf_book(&stack) {
        return None;
    }
    let slot = shelf.slots.iter().position(|s| s.is_empty())?;
    shelf.slots[slot] = ItemStack {
        count: 1,
        ..stack
    };
    shelf.last_interacted_slot = slot as i32;
    Some(slot)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::default_state;

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn stack(name: &str) -> ItemStack {
        let id = crate::minecraft_data::item_id_u16(name).unwrap_or_else(|| panic!("{name}"));
        ItemStack {
            id,
            count: 1,
            item: true,
            damage: 0,
        }
    }

    #[test]
    fn six_slots_un_livre_par_slot() {
        data();
        let mut shelf = ChiseledBookShelfState::new();
        assert_eq!(shelf.slots.len(), SLOT_COUNT);
        assert_eq!(shelf.last_interacted_slot, -1);
        assert!(shelf.is_empty());
        assert_eq!(shelf.max_stack_size(), 1);

        assert!(shelf.set_item(2, stack("book")));
        assert_eq!(shelf.last_interacted_slot, 2);
        assert_eq!(shelf.count(), 1);
        assert!(!shelf.can_place_item(2, &stack("book")), "slot occupé");
        assert!(shelf.can_place_item(0, &stack("book")));
        assert!(!shelf.can_place_item(0, &stack("stone")), "pas un livre");
        assert!(!shelf.set_item(0, stack("stone")), "tag bookshelf_books");
        assert!(shelf.is_empty() == false);

        let out = shelf.remove_item(2);
        assert_eq!(out.id, stack("book").id);
        assert!(shelf.is_empty());
        assert_eq!(shelf.last_interacted_slot, 2);
        assert!(shelf.remove_item(2).is_empty());
    }

    #[test]
    fn tag_bookshelf_books_1_20_1() {
        data();
        for name in BOOKSHELF_BOOKS {
            assert!(is_bookshelf_book(&stack(name)), "{name}");
            assert!(is_bookshelf_book_name(&format!("minecraft:{name}")));
        }
        for name in ["stone", "oak_planks", "writable_book_unused"] {
            assert!(!is_bookshelf_book_name(name), "{name}");
        }
    }

    #[test]
    fn hit_slot_vanilla() {
        // `getSection` : 0.2 → 0, 0.5 → 1, 0.9 → 2.
        assert_eq!(section(0.2), 0);
        assert_eq!(section(0.5), 1);
        assert_eq!(section(0.9), 2);
        // Rangée haute = 0, basse = 1 ; slot = colonne + rangée × 3.
        assert_eq!(hit_slot_from_coords(0.1, 0.9), 0);
        assert_eq!(hit_slot_from_coords(0.5, 0.9), 1);
        assert_eq!(hit_slot_from_coords(0.9, 0.9), 2);
        assert_eq!(hit_slot_from_coords(0.1, 0.1), 3);
        assert_eq!(hit_slot_from_coords(0.5, 0.1), 4);
        assert_eq!(hit_slot_from_coords(0.9, 0.1), 5);
        // Exactement 0.5 : `y >= 0.5` → rangée du haut.
        assert_eq!(hit_slot_from_coords(0.5, 0.5), 1);
    }

    #[test]
    fn hit_requires_facing_face_and_maps_coordinates() {
        data();
        let north = default_state(crate::minecraft_data::id_by_name("chiseled_bookshelf").unwrap());
        // Face nord : x = 1 - dx ; un clic à gauche (dx petit) donne x proche 1.
        assert_eq!(
            hit_slot(north, Face::North, [0.1, 64.9, 0.0], (0, 64, 0)),
            Some(2)
        );
        assert_eq!(
            hit_slot(north, Face::North, [0.9, 64.1, 0.0], (0, 64, 0)),
            Some(3)
        );
        // Face du haut : PASS (aucun slot).
        assert_eq!(
            hit_slot(north, Face::Up, [0.5, 65.0, 0.5], (0, 64, 0)),
            None
        );
        // Face opposée : PASS.
        assert_eq!(
            hit_slot(north, Face::South, [0.5, 64.5, 1.0], (0, 64, 0)),
            None
        );
    }

    #[test]
    fn update_state_writes_six_properties() {
        data();
        let id = crate::minecraft_data::id_by_name("chiseled_bookshelf").unwrap();
        let state = default_state(id);
        let mut shelf = ChiseledBookShelfState::new();
        shelf.set_item(0, stack("book"));
        shelf.set_item(5, stack("enchanted_book"));
        let next = state_with_occupancy(state, shelf.occupancy()).expect("état");
        assert_eq!(property(next, "slot_0_occupied"), Some("true"));
        assert_eq!(property(next, "slot_1_occupied"), Some("false"));
        assert_eq!(property(next, "slot_5_occupied"), Some("true"));
        // Toutes les autres propriétés sont conservées.
        assert_eq!(property(next, "facing"), property(state, "facing"));
    }

    /// `updateState` sur un vrai monde : écrit les six propriétés, puis ne
    /// réécrit rien quand l'occupation est déjà exacte (passe de frame).
    #[test]
    fn update_block_state_syncs_world_and_is_idempotent() {
        data();
        let _guard = crate::world::block_entity::test_lock();
        let mut world = crate::world::world::World::with_seed(5);
        let (cx, cz) = (70, 70);
        world.chunks.insert(
            (cx, cz),
            std::sync::Arc::new(std::sync::Mutex::new(
                crate::world::chunk::Chunk::new(cx, cz),
            )),
        );
        let pos = (cx * 16, 64, cz * 16);
        let id = crate::minecraft_data::id_by_name("chiseled_bookshelf").unwrap();
        world.set_block_world(pos.0, pos.1, pos.2, id);
        let mut shelf = ChiseledBookShelfState::new();
        shelf.set_item(2, stack("book"));
        assert!(update_block_state(&mut world, pos, &shelf));
        let state = world.get_state_world(pos.0, pos.1, pos.2);
        assert_eq!(property(state, "slot_2_occupied"), Some("true"));
        assert_eq!(property(state, "slot_0_occupied"), Some("false"));
        assert!(
            !update_block_state(&mut world, pos, &shelf),
            "état déjà aligné : aucun setBlock"
        );
        crate::world::block_entity::forget(pos);
    }

    #[test]
    fn comparator_signal_is_last_slot_plus_one() {
        let mut shelf = ChiseledBookShelfState::new();
        assert_eq!(shelf.comparator_signal(), 0);
        shelf.last_interacted_slot = 0;
        assert_eq!(shelf.comparator_signal(), 1);
        shelf.last_interacted_slot = 5;
        assert_eq!(shelf.comparator_signal(), 6);
        shelf.last_interacted_slot = -1;
        assert_eq!(shelf.comparator_signal(), 0);
    }

    #[test]
    fn hopper_inserts_books_only_in_empty_slots() {
        data();
        let mut shelf = ChiseledBookShelfState::new();
        assert_eq!(insert_from_hopper(&mut shelf, stack("book")), Some(0));
        assert_eq!(shelf.slots[0].count, 1);
        assert_eq!(shelf.last_interacted_slot, 0);
        assert_eq!(insert_from_hopper(&mut shelf, stack("enchanted_book")), Some(1));
        assert_eq!(insert_from_hopper(&mut shelf, stack("stone")), None);
        for _ in 0..4 {
            assert!(insert_from_hopper(&mut shelf, stack("book")).is_some());
        }
        assert_eq!(shelf.count(), 6);
        assert_eq!(insert_from_hopper(&mut shelf, stack("book")), None);
    }
}
