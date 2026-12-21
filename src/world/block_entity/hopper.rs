// world/block_entity/hopper.rs - Hopper (`HopperBlockEntity`, Minecraft 1.20.1).
//
// Traduction de `pushItemsTick` / `tryMoveItems` / `ejectItems` /
// `suckInItems` :
//   · **5 slots** (`HOPPER_CONTAINER_SIZE`) ;
//   · un transfert toutes les **8 ticks** (`MOVE_ITEM_SPEED`) : le compteur
//     `cooldown` est décrémenté à chaque tick, le transfert a lieu quand il
//     retombe à 0 ;
//   · à chaque transfert : **pousse d'abord** un item (si le hopper n'est pas
//     vide), **puis aspire** depuis le conteneur au-dessus (si le hopper n'est
//     pas plein) — l'ordre Vanilla de `tryMoveItems` ;
//   · poussée : vers le **bas** (facing par défaut `HopperBlock.FACING = DOWN`,
//     l'orientation n'est pas modélisée), puis — **extension moteur
//     documentée** — les latérales dans l'ordre `Direction` de Vanilla
//     (NORD, SUD, OUEST, EST) quand le bas refuse ;
//   · aspiration : uniquement depuis le bloc **au-dessus** (`pos.above()`) ;
//   · faces d'un **fourneau** cible respectées (`getSlotsForFace`) : par le
//     haut → slot entrée, par les côtés → slot carburant, par le bas (ou en
//     aspiration) → slot résultat ;
//   · `powered` (redstone) : pas de redstone dans ce moteur, le hopper n'est
//     **jamais** alimenté (défaut `false`, testable en forçant le champ).

use std::collections::HashMap;

use super::{BlockEntity, Pos};
use crate::inventory::{ItemStack, MAX_STACK};
use crate::minecraft_data::ItemMeta;
use crate::world::world::World;
use mc_anvil::nbt::Tag;

/// Slots d'un hopper (`HopperBlockEntity.HOPPER_CONTAINER_SIZE`).
pub const HOPPER_SLOTS: usize = 5;
/// Un transfert toutes les 8 ticks (`HopperBlockEntity.MOVE_ITEM_SPEED`).
pub const HOPPER_MOVE_SPEED: i32 = 8;

/// Id Prismarine de `minecraft:hopper` (repli documenté : index de
/// `blocks.json` 1.20).
pub fn hopper_block_id() -> u16 {
    crate::minecraft_data::id_by_name("hopper").unwrap_or(418)
}

/// Vrai si l'id de bloc est un hopper.
pub fn is_hopper_block(id: u16) -> bool {
    id == hopper_block_id()
}

/// Face de transfert (ordre de l'enum Vanilla `Direction` : bas, haut, nord,
/// sud, ouest, est).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Down,
    Up,
    North,
    South,
    West,
    East,
}

/// Ordre des cibles de poussée : **bas**, puis les latérales (extension moteur,
/// cf. l'en-tête du module).
pub const PUSH_ORDER: [Direction; 5] = [
    Direction::Down,
    Direction::North,
    Direction::South,
    Direction::West,
    Direction::East,
];

/// Position voisine dans une direction (`BlockPos.relative`).
pub fn offset(pos: Pos, dir: Direction) -> Pos {
    match dir {
        Direction::Down => (pos.0, pos.1 - 1, pos.2),
        Direction::Up => (pos.0, pos.1 + 1, pos.2),
        Direction::North => (pos.0, pos.1, pos.2 - 1),
        Direction::South => (pos.0, pos.1, pos.2 + 1),
        Direction::West => (pos.0 - 1, pos.1, pos.2),
        Direction::East => (pos.0 + 1, pos.1, pos.2),
    }
}

/// État d'un hopper : 5 slots + les deux valeurs persistées de Vanilla
/// (`TransferCooldown`, `HopperBlock.ENABLED` inversé).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HopperState {
    pub slots: [ItemStack; HOPPER_SLOTS],
    /// Ticks restants avant le prochain transfert (`TransferCooldown`).
    pub cooldown: i32,
    /// Bloc désactivé par la redstone (`ENABLED = false`). Pas de redstone
    /// dans ce moteur : toujours `false` en jeu.
    pub powered: bool,
}

impl Default for HopperState {
    fn default() -> Self {
        Self {
            slots: [ItemStack::EMPTY; HOPPER_SLOTS],
            cooldown: 0,
            powered: false,
        }
    }
}

impl HopperState {
    /// Tous les slots sont vides (`Container.isEmpty`).
    pub fn is_empty(&self) -> bool {
        self.slots.iter().all(|s| s.is_empty())
    }

    /// Tous les slots sont pleins (`inventoryFull` : aucun slot avec de la
    /// place).
    pub fn is_full(&self) -> bool {
        self.slots.iter().all(|s| s.count >= MAX_STACK)
    }

    /// Un tick de hopper (20 Hz) — `HopperBlockEntity.pushItemsTick`.
    ///
    /// `pos` : position du bloc ; `neighbors` : les **autres** block entities
    /// (le hopper lui-même n'y est pas). Les transferts modifient `neighbors`
    /// (poussée/aspiration), comme le monde Vanilla.
    pub fn tick(&mut self, pos: Pos, neighbors: &mut HashMap<Pos, BlockEntity>) {
        self.tick_with_world(pos, neighbors, None);
    }

    /// Variante avec accès au **monde** : la cible en **bas** peut être un
    /// composteur (`ComposterBlock.getContainer` n'est pas un block entity).
    /// Sans monde (`None`), le comportement est identique à [`Self::tick`].
    pub fn tick_with_world(
        &mut self,
        pos: Pos,
        neighbors: &mut HashMap<Pos, BlockEntity>,
        world: Option<&mut World>,
    ) {
        // `cooldownTime--` puis test : le transfert a lieu quand le compteur
        // retombe à 0 (soit toutes les 8 ticks après un transfert réussi).
        if self.cooldown > 0 {
            self.cooldown -= 1;
            if self.cooldown > 0 {
                return;
            }
        }
        // `HopperBlock.ENABLED` : un hopper alimenté ne transfère pas (le
        // compteur continue de se décrémenter, comme Vanilla).
        if self.powered {
            return;
        }

        let mut changed = false;
        if !self.is_empty() {
            changed = self.eject_items(pos, neighbors, world);
        }
        if !self.is_full() {
            changed |= self.suck_in_items(pos, neighbors);
        }
        if changed {
            self.cooldown = HOPPER_MOVE_SPEED;
        }
    }

    /// `ejectItems` : pousse **un** item du premier slot non vide vers la
    /// première cible qui l'accepte (bas, puis latérales).
    fn eject_items(
        &mut self,
        pos: Pos,
        neighbors: &mut HashMap<Pos, BlockEntity>,
        mut world: Option<&mut World>,
    ) -> bool {
        // Métadonnées NBT de la source et de chaque cible (nom, enchantements,
        // lore, `CustomModelData`…) : elles suivent l'item transféré.
        let source_metas = crate::container::block_entity_meta_at(pos).unwrap_or_default();
        for dir in PUSH_ORDER {
            // Face du **bas** : un composteur n'est pas un block entity ; sa
            // prise (`ComposterBlock.InputContainer`) n'accepte que par le
            // dessus (`Direction.UP` côté composteur), donc uniquement quand
            // le hopper est au-dessus.
            if dir == Direction::Down {
                if let Some(w) = world.as_deref_mut() {
                    if self.eject_to_composter(pos, w) {
                        return true;
                    }
                }
            }
            let Some(key) = resolve_pos(neighbors, offset(pos, dir)) else {
                continue;
            };
            let target_metas = crate::container::block_entity_meta_at(key).unwrap_or_default();
            let Some(target) = neighbors.get_mut(&key) else {
                continue;
            };
            for slot in 0..HOPPER_SLOTS {
                if self.slots[slot].is_empty() {
                    continue;
                }
                let stack = self.slots[slot];
                let meta = source_metas.get(slot).and_then(|m| m.as_ref());
                let raw = crate::world::block_entity::raw_item_meta_at(pos, slot);
                if let Some((target_slot, fresh)) =
                    insert_one(target, stack, dir, meta, raw.as_ref(), &target_metas, key)
                {
                    if fresh {
                        // Le slot cible était vide : la métadonnée y est copiée
                        // avant que la source ne perde éventuellement son item.
                        crate::world::block_entity::copy_item_meta(pos, slot, key, target_slot);
                    }
                    self.slots[slot].count -= 1;
                    if self.slots[slot].count == 0 {
                        self.slots[slot] = ItemStack::EMPTY;
                        crate::world::block_entity::clear_item_meta_slot(pos, slot);
                    }
                    return true;
                }
            }
        }
        false
    }

    /// Pousse **un** item compostable vers le composteur situé juste en bas
    /// (`ComposterBlock.InputContainer` : niveau < 7 et objet compostable).
    /// L'item est retiré du hopper dès que le conteneur l'accepte, même quand
    /// le tirage de montée échoue (`setChanged` retire le slot 0).
    fn eject_to_composter(&mut self, pos: Pos, world: &mut World) -> bool {
        if !crate::world::block::is_installed() {
            return false;
        }
        let target = offset(pos, Direction::Down);
        let state = world.get_state_world(target.0, target.1, target.2);
        let block = crate::world::block::block_of_state(state);
        if !crate::world::block::composter::is_composter(block) {
            return false;
        }
        // PRNG du monde (même source que la simulation des fluides).
        let mut rng = world.fluid_rng;
        for slot in 0..HOPPER_SLOTS {
            let stack = self.slots[slot];
            if stack.is_empty() {
                continue;
            }
            let Some(item) = crate::container::furnace::stack_name(stack) else {
                continue;
            };
            if crate::world::block::composter::insert_item(world, target, item, &mut rng) {
                world.fluid_rng = rng;
                self.slots[slot].count -= 1;
                if self.slots[slot].count == 0 {
                    self.slots[slot] = ItemStack::EMPTY;
                    crate::world::block_entity::clear_item_meta_slot(pos, slot);
                }
                return true;
            }
        }
        world.fluid_rng = rng;
        false
    }

    /// `suckInItems` : aspire **un** item du conteneur au-dessus.
    fn suck_in_items(&mut self, pos: Pos, neighbors: &mut HashMap<Pos, BlockEntity>) -> bool {
        let Some(key) = resolve_pos(neighbors, offset(pos, Direction::Up)) else {
            return false;
        };
        let source_metas = crate::container::block_entity_meta_at(key).unwrap_or_default();
        let target_metas = crate::container::block_entity_meta_at(pos).unwrap_or_default();
        let (slot, stack, meta, raw, source_empty) = {
            let Some(source) = neighbors.get_mut(&key) else {
                return false;
            };
            let Some(slot) = first_takeable_slot(source) else {
                return false;
            };
            let stack = source.slots()[slot];
            let meta = match source {
                BlockEntity::Jukebox(j) => j.meta.clone(),
                _ => source_metas.get(slot).and_then(|m| m.as_ref()).cloned(),
            };
            let raw = crate::world::block_entity::raw_item_meta_at(key, slot);
            if !can_insert(
                &self.slots,
                stack,
                meta.as_ref(),
                raw.as_ref(),
                &target_metas,
                pos,
            ) {
                return false;
            }
            let taken = take_one(source, slot);
            debug_assert!(taken.is_some(), "slot non vide vérifié avant");
            (slot, stack, meta, raw, source.slots()[slot].is_empty())
        };
        // `can_insert` a validé exactement le même prédicat : l'insertion ne
        // peut pas échouer (l'item aspiré ne serait jamais perdu).
        let (target_slot, fresh) = insert_into_slots(
            &mut self.slots,
            stack,
            meta.as_ref(),
            raw.as_ref(),
            &target_metas,
            pos,
            0,
        )
        .expect("can_insert a validé un slot");
        if fresh {
            crate::world::block_entity::copy_item_meta(key, slot, pos, target_slot);
            // Juke-box : la métadonnée du disque vit dans l'état du block
            // entity (pas forcément dans la table latérale source) ; on la
            // recopie dans la table latérale de la cible si besoin.
            let target_has_meta = crate::container::block_entity_meta_at(pos)
                .and_then(|v| v.get(target_slot).cloned().flatten())
                .is_some();
            if !target_has_meta {
                if let Some(meta) = meta {
                    let mut metas = crate::container::block_entity_meta_at(pos).unwrap_or_default();
                    if metas.len() <= target_slot {
                        metas.resize(target_slot + 1, None);
                    }
                    metas[target_slot] = Some(meta);
                    crate::container::store_block_entity_meta(pos, metas);
                }
            }
        }
        if source_empty {
            crate::world::block_entity::clear_item_meta_slot(key, slot);
        }
        true
    }
}

/// Position de l'état cible : la position elle-même, ou la **clé canonique**
/// d'un double coffre adjacent sur l'axe X (l'état du couple y est stocké).
fn resolve_pos(neighbors: &HashMap<Pos, BlockEntity>, pos: Pos) -> Option<Pos> {
    if neighbors.contains_key(&pos) {
        return Some(pos);
    }
    for dx in [-1i32, 1] {
        let n = (pos.0 + dx, pos.1, pos.2);
        if matches!(neighbors.get(&n), Some(BlockEntity::Chest(_))) {
            return Some(n);
        }
    }
    None
}

/// Premier slot d'où un hopper peut **prendre** (`canTakeItemThroughFace` du
/// côté bas : le fourneau ne laisse que son résultat). Le tonneau est un
/// `Container` de 27 slots comme le coffre (`BarrelBlockEntity`) ; panneau,
/// générateur et feu de camp ne sont pas des `Container` Vanilla (aucun
/// transfert).
fn first_takeable_slot(target: &BlockEntity) -> Option<usize> {
    match target {
        BlockEntity::Chest(c) => (0..c.slot_count()).find(|&i| !c.slots[i].is_empty()),
        BlockEntity::Hopper(h) => (0..HOPPER_SLOTS).find(|&i| !h.slots[i].is_empty()),
        BlockEntity::Furnace(f) => {
            if f.slots[crate::container::SLOT_RESULT].is_empty() {
                None
            } else {
                Some(crate::container::SLOT_RESULT)
            }
        }
        BlockEntity::Barrel(b) => {
            (0..crate::world::block_entity::BARREL_SLOTS).find(|&i| !b.slots[i].is_empty())
        }
        // Distributeur/goutteur : `Container` 9 slots comme le tonneau.
        BlockEntity::Dispenser(d) => {
            (0..crate::world::block_entity::DISPENSER_SLOTS).find(|&i| !d.slots[i].is_empty())
        }
        // Bibliothèque sculptée : `Container` à 6 slots, un livre par slot
        // (`canTakeItemThroughFace` n'est pas restreint).
        BlockEntity::ChiseledBookShelf(s) => {
            (0..crate::world::block_entity::BOOKSHELF_SLOTS).find(|&i| !s.slots[i].is_empty())
        }
        BlockEntity::Sign(_) | BlockEntity::Spawner(_) | BlockEntity::Campfire(_) => None,
        BlockEntity::DecoratedPot(_) => None,
        BlockEntity::Beacon(_) => None,
        BlockEntity::Conduit(_) => None,
        BlockEntity::Banner(_) => None,
        BlockEntity::Structure(_) => None,
        BlockEntity::SculkSensor(_) | BlockEntity::SculkShrieker(_) | BlockEntity::SculkCatalyst(_) => None,
        // Le bureau de lecture n'est pas un conteneur à hopper en Vanilla.
        BlockEntity::Lectern(_) => None,
        // `ShulkerBoxBlockEntity` est un `WorldlyContainer` : les 27 slots sont
        // accessibles par toutes les faces (`canTakeItemThroughFace` = true).
        BlockEntity::ShulkerBox(s) => {
            (0..crate::world::block_entity::SHULKER_BOX_SLOTS).find(|&i| !s.slots[i].is_empty())
        }
        // Bloc suspect : pas un conteneur pour hopper.
        BlockEntity::Brushable(_) => None,
        // Crâne/tête : pas un conteneur.
        BlockEntity::Skull(_) => None,
        // Juke-box : `ContainerSingleItem`, un disque dans le slot 0.
        BlockEntity::Jukebox(j) => (!j.item.is_empty()).then_some(0),
        // Cloche : pas un conteneur.
        BlockEntity::Bell(_) => None,
        // Table d'enchantement : pas un conteneur pour hopper.
        BlockEntity::EnchantingTable(_) => None,
        // Bloc jigsaw : pas un conteneur.
        BlockEntity::Jigsaw(_) => None,
    }
}

/// Insère **un** exemplaire de `stack` dans `target` selon la face d'où vient
/// le hopper (`FurnaceBlockEntity.canPlaceItem` + `getSlotsForFace`).
fn insert_one(
    target: &mut BlockEntity,
    stack: ItemStack,
    face: Direction,
    source_meta: Option<&ItemMeta>,
    source_raw: Option<&Tag>,
    target_metas: &[Option<ItemMeta>],
    target_pos: Pos,
) -> Option<(usize, bool)> {
    match target {
        BlockEntity::Chest(c) => {
            let n = c.slot_count();
            insert_into_slots(
                &mut c.slots[..n],
                stack,
                source_meta,
                source_raw,
                target_metas,
                target_pos,
                0,
            )
        }
        BlockEntity::Hopper(h) => insert_into_slots(
            &mut h.slots,
            stack,
            source_meta,
            source_raw,
            target_metas,
            target_pos,
            0,
        ),
        BlockEntity::Furnace(f) => match face {
            // Face du dessus (`getSlotsForFace(UP)` = {0}) : n'importe quel item
            // (`canPlaceItem(0)` = true).
            Direction::Down => insert_into_slots(
                &mut f.slots[..1],
                stack,
                source_meta,
                source_raw,
                target_metas,
                target_pos,
                0,
            ),
            // Faces latérales (`getSlotsForFace(side)` = {1}) : carburant ou
            // seau vide uniquement (`FurnaceFuelSlot.mayPlace`).
            Direction::North | Direction::South | Direction::West | Direction::East => {
                if crate::container::furnace::fuel_slot_accepts(stack) {
                    insert_into_slots(
                        &mut f.slots[1..2],
                        stack,
                        source_meta,
                        source_raw,
                        target_metas,
                        target_pos,
                        1,
                    )
                } else {
                    None
                }
            }
            Direction::Up => None,
        },
        // Le tonneau accepte tout (`BarrelBlockEntity` : aucun `mayPlace`
        // spécifique).
        BlockEntity::Barrel(b) => insert_into_slots(
            &mut b.slots,
            stack,
            source_meta,
            source_raw,
            target_metas,
            target_pos,
            0,
        ),
        // Distributeur/goutteur : `Container` 9 slots, aucune restriction.
        BlockEntity::Dispenser(d) => insert_into_slots(
            &mut d.slots,
            stack,
            source_meta,
            source_raw,
            target_metas,
            target_pos,
            0,
        ),
        // `ChiseledBookShelfBlockEntity.canPlaceItem` : livre du tag et slot
        // vide ; `getMaxStackSize` = 1, jamais d'empilement.
        BlockEntity::ChiseledBookShelf(s) => {
            crate::world::block_entity::chiseled_bookshelf::insert_from_hopper(s, stack)
                .map(|slot| (slot, true))
        }
        BlockEntity::DecoratedPot(_) => None,
        BlockEntity::Sign(_) | BlockEntity::Spawner(_) | BlockEntity::Campfire(_) => None,
        BlockEntity::Beacon(_) => None,
        BlockEntity::Conduit(_) => None,
        BlockEntity::Banner(_) => None,
        BlockEntity::Structure(_) => None,
        BlockEntity::SculkSensor(_) | BlockEntity::SculkShrieker(_) | BlockEntity::SculkCatalyst(_) => None,
        // Le bureau de lecture n'accepte aucun item de hopper (`canPlaceItem`
        // de `bookAccess` renvoie toujours faux).
        BlockEntity::Lectern(_) => None,
        // `ShulkerBoxBlockEntity.canPlaceItemThroughFace` :
        // `!(item instanceof BlockItem bi && bi.getBlock() instanceof
        // ShulkerBoxBlock)` — toute autre pile est acceptée.
        BlockEntity::ShulkerBox(s) => {
            if !crate::world::block_entity::shulker_box::can_fit_inside_container(stack) {
                return None;
            }
            insert_into_slots(
                &mut s.slots,
                stack,
                source_meta,
                source_raw,
                target_metas,
                target_pos,
                0,
            )
        }
        // Bloc suspect : aucun slot de conteneur.
        BlockEntity::Brushable(_) => None,
        // Crâne/tête : aucun slot de conteneur.
        BlockEntity::Skull(_) => None,
        // Cloche : aucun slot de conteneur.
        BlockEntity::Bell(_) => None,
        // Table d'enchantement : aucun slot de conteneur.
        BlockEntity::EnchantingTable(_) => None,
        // Bloc jigsaw : aucun slot de conteneur.
        BlockEntity::Jigsaw(_) => None,
        // Juke-box : `ContainerSingleItem.canPlaceItem` accepte un disque de
        // musique quand le slot est vide ; l'insertion démarre la lecture.
        BlockEntity::Jukebox(j) => {
            if !j.item.is_empty()
                || crate::world::block_entity::jukebox::disc_info_stack(stack).is_none()
            {
                return None;
            }
            let mut slots = [j.item];
            let (_, fresh) = insert_into_slots(
                &mut slots,
                stack,
                source_meta,
                source_raw,
                target_metas,
                target_pos,
                0,
            )?;
            j.item = slots[0];
            j.meta = source_meta.cloned();
            j.start_playing();
            Some((0, fresh))
        }
    }
}

/// `tryMoveInItem` : empile sur une pile **de même item et de mêmes
/// métadonnées**, sinon première case vide. Retourne `(index global du slot,
/// slot vide créé ?)`.
///
/// La comparaison des métadonnées évite de fusionner un item enchanté/renommé
/// avec un item nu (Vanilla `isSameItemSameTags`) : les deux NBT resteraient
/// inconciliables et l'un serait perdu.
fn insert_into_slots(
    slots: &mut [ItemStack],
    stack: ItemStack,
    source_meta: Option<&ItemMeta>,
    source_raw: Option<&Tag>,
    target_metas: &[Option<ItemMeta>],
    target_pos: Pos,
    base: usize,
) -> Option<(usize, bool)> {
    if stack.is_empty() {
        return None;
    }
    for (i, s) in slots.iter_mut().enumerate() {
        let index = base + i;
        if s.is_empty() {
            *s = ItemStack { count: 1, ..stack };
            return Some((index, true));
        }
        if s.same_kind(stack)
            && s.count < MAX_STACK
            && tags_match(source_meta, source_raw, target_metas, target_pos, index)
        {
            s.count += 1;
            return Some((index, false));
        }
    }
    None
}

/// Deux piles peuvent-elles fusionner ? Vanilla compare le compound NBT
/// complet (`isSameItemSameTags`) : on compare `ItemMeta` **et** le compound
/// brut, pour ne jamais perdre une `lore`/`CustomModelData` différente.
fn tags_match(
    source_meta: Option<&ItemMeta>,
    source_raw: Option<&Tag>,
    target_metas: &[Option<ItemMeta>],
    target_pos: Pos,
    index: usize,
) -> bool {
    let target_meta = target_metas.get(index).and_then(|m| m.as_ref());
    if source_meta != target_meta {
        return false;
    }
    let target_raw = crate::world::block_entity::raw_item_meta_at(target_pos, index);
    source_raw == target_raw.as_ref()
}

/// Le hopper peut-il accueillir `stack` (avant de le retirer de la source) ?
fn can_insert(
    slots: &[ItemStack],
    stack: ItemStack,
    source_meta: Option<&ItemMeta>,
    source_raw: Option<&Tag>,
    target_metas: &[Option<ItemMeta>],
    target_pos: Pos,
) -> bool {
    slots.iter().enumerate().any(|(i, s)| {
        s.is_empty()
            || (s.same_kind(stack)
                && s.count < MAX_STACK
                && tags_match(source_meta, source_raw, target_metas, target_pos, i))
    })
}

/// Retire **un** exemplaire du slot (la pile vidée redevient `EMPTY`).
fn take_one(target: &mut BlockEntity, slot: usize) -> Option<ItemStack> {
    let s = target.slots_mut().get_mut(slot)?;
    if s.is_empty() {
        return None;
    }
    let one = ItemStack { count: 1, ..*s };
    s.count -= 1;
    if s.count == 0 {
        *s = ItemStack::EMPTY;
    }
    // `ChiseledBookShelfBlockEntity.removeItem` met à jour
    // `lastInteractedSlot` (sortie comparateur).
    if let BlockEntity::ChiseledBookShelf(shelf) = target {
        shelf.last_interacted_slot = slot as i32;
    }
    // `JukeboxBlockEntity.removeItem` : arrête la lecture et vide le disque.
    if let BlockEntity::Jukebox(j) = target {
        if j.item.is_empty() {
            j.meta = None;
            j.stop_playing();
        }
    }
    Some(one)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::{BLOCK_IRON_ORE, BLOCK_OAK_PLANKS, BLOCK_STONE};

    /// Petit monde local : positions → block entities (comme le registre).
    fn world(entries: Vec<(Pos, BlockEntity)>) -> HashMap<Pos, BlockEntity> {
        entries.into_iter().collect()
    }

    fn chest(slots: &[(usize, ItemStack)], double: bool) -> BlockEntity {
        let mut c = if double {
            super::super::ChestState::double()
        } else {
            super::super::ChestState::single()
        };
        for (i, s) in slots {
            c.slots[*i] = *s;
        }
        BlockEntity::Chest(c)
    }

    fn chest_stack(map: &HashMap<Pos, BlockEntity>, pos: Pos, slot: usize) -> ItemStack {
        match map.get(&pos) {
            Some(BlockEntity::Chest(c)) => c.slots[slot],
            _ => panic!("coffre attendu en {pos:?}"),
        }
    }

    /// Timing Vanilla : premier transfert immédiat (cooldown initial 0), puis
    /// un transfert toutes les **8 ticks** exactement.
    #[test]
    fn transfers_every_8_ticks() {
        let pos = (0, 64, 0);
        let below = (0, 63, 0);
        let mut map = world(vec![(below, chest(&[], false))]);
        let mut h = HopperState::default();
        h.slots[0] = ItemStack::new(BLOCK_STONE, 3);

        // Tick 1 : transfert immédiat.
        h.tick(pos, &mut map);
        assert_eq!(chest_stack(&map, below, 0).count, 1);
        assert_eq!(h.slots[0].count, 2);
        assert_eq!(h.cooldown, HOPPER_MOVE_SPEED);

        // Ticks 2..8 : rien (le compteur passe de 7 à 1).
        for _ in 0..7 {
            h.tick(pos, &mut map);
        }
        assert_eq!(
            chest_stack(&map, below, 0).count,
            1,
            "pas de transfert avant 8 ticks"
        );

        // Tick 9 : deuxième transfert.
        h.tick(pos, &mut map);
        assert_eq!(chest_stack(&map, below, 0).count, 2);
        assert_eq!(h.slots[0].count, 1);

        // Ticks 10..16 : rien ; tick 17 : troisième.
        for _ in 0..7 {
            h.tick(pos, &mut map);
        }
        assert_eq!(chest_stack(&map, below, 0).count, 2);
        h.tick(pos, &mut map);
        assert_eq!(chest_stack(&map, below, 0).count, 3);
        assert!(h.is_empty());
    }

    /// Ordre Vanilla de `tryMoveItems` : **pousse d'abord**, puis évalue
    /// `inventoryFull` — un hopper plein qui pousse peut donc aspirer dans le
    /// même cycle (le conteneur du haut perd un item).
    #[test]
    fn pushes_then_sucks_in_the_same_cycle() {
        let pos = (0, 64, 0);
        let above = (0, 65, 0);
        let below = (0, 63, 0);
        let mut map = world(vec![
            (above, chest(&[(0, ItemStack::new(BLOCK_STONE, 64))], false)),
            (below, chest(&[], false)),
        ]);
        let mut h = HopperState::default();
        for s in h.slots.iter_mut() {
            *s = ItemStack::new(BLOCK_STONE, MAX_STACK);
        }

        h.tick(pos, &mut map);
        // Poussé : 1 pierre en bas. Aspiré : 1 pierre du haut (le hopper
        // n'était plus plein après la poussée).
        assert_eq!(chest_stack(&map, below, 0).count, 1);
        assert_eq!(chest_stack(&map, above, 0).count, 63);
        let total: u32 = h.slots.iter().map(|s| s.count as u32).sum();
        assert_eq!(total, 5 * MAX_STACK as u32, "le hopper reste plein");
    }

    /// La poussée essaie le **bas** d'abord, puis les latérales dans l'ordre
    /// NORD, SUD, OUEST, EST.
    #[test]
    fn push_prefers_down_then_laterals_in_order() {
        let pos = (0, 64, 0);
        let north = (0, 64, -1);
        let south = (0, 64, 1);
        let west = (-1, 64, 0);
        let east = (1, 64, 0);

        // Nord et ouest disponibles → le nord gagne.
        let mut map = world(vec![(north, chest(&[], false)), (west, chest(&[], false))]);
        let mut h = HopperState::default();
        h.slots[0] = ItemStack::new(BLOCK_STONE, 1);
        h.tick(pos, &mut map);
        assert_eq!(chest_stack(&map, north, 0).count, 1);
        assert_eq!(chest_stack(&map, west, 0).count, 0);

        // Ouest et est seulement → l'ouest gagne.
        let mut map = world(vec![(west, chest(&[], false)), (east, chest(&[], false))]);
        let mut h = HopperState::default();
        h.slots[0] = ItemStack::new(BLOCK_STONE, 1);
        h.tick(pos, &mut map);
        assert_eq!(chest_stack(&map, west, 0).count, 1);
        assert_eq!(chest_stack(&map, east, 0).count, 0);
    }

    /// Le bas est prioritaire : si un conteneur sous le hopper accepte, rien
    /// ne part latéralement.
    #[test]
    fn down_beats_laterals() {
        let pos = (0, 64, 0);
        let below = (0, 63, 0);
        let north = (0, 64, -1);
        let mut map = world(vec![(below, chest(&[], false)), (north, chest(&[], false))]);
        let mut h = HopperState::default();
        h.slots[0] = ItemStack::new(BLOCK_STONE, 2);
        h.tick(pos, &mut map);
        assert_eq!(chest_stack(&map, below, 0).count, 1);
        assert_eq!(chest_stack(&map, north, 0).count, 0);
    }

    /// Aspiration : uniquement depuis le conteneur **au-dessus**, et seulement
    /// si le hopper n'est pas plein.
    #[test]
    fn sucks_from_above_only() {
        let pos = (0, 64, 0);
        let above = (0, 65, 0);
        let mut map = world(vec![(
            above,
            chest(&[(0, ItemStack::new(BLOCK_STONE, 3))], false),
        )]);
        let mut h = HopperState::default();
        h.tick(pos, &mut map);
        assert_eq!(h.slots[0], ItemStack::new(BLOCK_STONE, 1));
        assert_eq!(chest_stack(&map, above, 0).count, 2);

        // Hopper plein : plus d'aspiration (mais rien à pousser non plus).
        let mut h = HopperState::default();
        for s in h.slots.iter_mut() {
            *s = ItemStack::new(BLOCK_STONE, MAX_STACK);
        }
        let before = chest_stack(&map, above, 0).count;
        h.tick(pos, &mut map);
        assert_eq!(chest_stack(&map, above, 0).count, before, "hopper plein");
    }

    /// Un hopper alimenté (`powered`) ne transfère pas.
    #[test]
    fn powered_hopper_does_not_transfer() {
        let pos = (0, 64, 0);
        let below = (0, 63, 0);
        let mut map = world(vec![(below, chest(&[], false))]);
        let mut h = HopperState::default();
        h.slots[0] = ItemStack::new(BLOCK_STONE, 1);
        h.powered = true;
        for _ in 0..20 {
            h.tick(pos, &mut map);
        }
        assert_eq!(chest_stack(&map, below, 0).count, 0);
        assert_eq!(h.slots[0].count, 1);
        assert_eq!(h.cooldown, 0, "pas de transfert → pas de recharge");

        // Désalimenté : transfert au tick suivant.
        h.powered = false;
        h.tick(pos, &mut map);
        assert_eq!(chest_stack(&map, below, 0).count, 1);
    }

    /// Faces du **fourneau** cible : le haut alimente l'entrée, les côtés le
    /// carburant, et l'aspiration ne prend que le résultat.
    #[test]
    fn furnace_faces_are_respected() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::container::furnace::FurnaceState;
        let fpos = (0, 64, 0);

        // Hopper au-dessus du fourneau : la pierre (non fondable) entre quand
        // même dans le slot entrée (canPlaceItem(0) = true).
        let mut map = world(vec![(fpos, BlockEntity::Furnace(FurnaceState::default()))]);
        let mut h = HopperState::default();
        h.slots[0] = ItemStack::new(BLOCK_STONE, 1);
        h.tick((0, 65, 0), &mut map);
        match map.get(&fpos) {
            Some(BlockEntity::Furnace(f)) => assert_eq!(f.slots[0].count, 1),
            _ => panic!("fourneau attendu"),
        }

        // Hopper latéral : la pierre est refusée (pas un carburant), les
        // planches sont acceptées dans le slot carburant.
        let mut map = world(vec![(fpos, BlockEntity::Furnace(FurnaceState::default()))]);
        let mut h = HopperState::default();
        h.slots[0] = ItemStack::new(BLOCK_STONE, 1);
        h.tick((-1, 64, 0), &mut map);
        match map.get(&fpos) {
            Some(BlockEntity::Furnace(f)) => assert!(f.slots[1].is_empty(), "pierre refusée"),
            _ => panic!("fourneau attendu"),
        }
        h.slots[0] = ItemStack::new(BLOCK_OAK_PLANKS, 1);
        h.tick((-1, 64, 0), &mut map);
        match map.get(&fpos) {
            Some(BlockEntity::Furnace(f)) => {
                assert_eq!(f.slots[1].count, 1, "planches = carburant")
            }
            _ => panic!("fourneau attendu"),
        }

        // Hopper sous le fourneau : aspire le **résultat** (face DOWN), pas
        // l'entrée.
        let mut f = FurnaceState::default();
        f.slots[crate::container::SLOT_INPUT] = ItemStack::new(BLOCK_IRON_ORE, 1);
        f.slots[crate::container::SLOT_RESULT] = ItemStack::new(BLOCK_STONE, 1);
        let mut map = world(vec![(fpos, BlockEntity::Furnace(f))]);
        let mut h = HopperState::default();
        h.tick((0, 63, 0), &mut map);
        assert_eq!(h.slots[0].id, BLOCK_STONE, "résultat aspiré");
        assert_eq!(h.slots[0].count, 1);
        match map.get(&fpos) {
            Some(BlockEntity::Furnace(f)) => {
                assert!(f.slots[crate::container::SLOT_RESULT].is_empty());
                assert_eq!(
                    f.slots[crate::container::SLOT_INPUT].count,
                    1,
                    "l'entrée reste"
                );
            }
            _ => panic!("fourneau attendu"),
        }
    }

    /// Un double coffre est trouvé via sa **clé canonique** (moitié ouest) :
    /// le hopper au-dessus de la moitié est la voit quand même.
    #[test]
    fn double_chest_is_resolved_by_canonical_key() {
        let west = (0, 64, 0);
        let east = (1, 64, 0);
        let mut map = world(vec![(west, chest(&[], true))]);
        // Le hopper est au-dessus de la moitié EST : l'état vit à l'ouest.
        let mut h = HopperState::default();
        h.slots[0] = ItemStack::new(BLOCK_STONE, 1);
        h.tick((east.0, east.1 + 1, east.2), &mut map);
        assert_eq!(
            chest_stack(&map, west, 0).count,
            1,
            "poussé dans la moitié ouest"
        );
    }

    /// Hopper → hopper : poussée puis aspiration d'un item par cycle.
    #[test]
    fn hopper_to_hopper() {
        let top = (0, 65, 0);
        let bottom = (0, 64, 0);
        let mut top_h = HopperState::default();
        top_h.slots[0] = ItemStack::new(BLOCK_STONE, 2);
        let mut map = world(vec![(top, BlockEntity::Hopper(top_h))]);
        let mut bottom_h = HopperState::default();

        bottom_h.tick(bottom, &mut map);
        assert_eq!(
            bottom_h.slots[0].count, 1,
            "aspiré depuis le hopper du haut"
        );
        match map.get(&top) {
            Some(BlockEntity::Hopper(h)) => assert_eq!(h.slots[0].count, 1),
            _ => panic!("hopper attendu"),
        }
    }

    /// **Tonneau** : `Container` 27 slots comme le coffre — le hopper y pousse
    /// et y aspire (`HopperBlockEntity.getSourceContainer`).
    #[test]
    fn hopper_transfers_to_and_from_barrel() {
        use crate::world::block_entity::BarrelState;
        let bpos = (0, 64, 0);
        // Poussée depuis le dessus.
        let mut map = world(vec![(bpos, BlockEntity::Barrel(BarrelState::single()))]);
        let mut h = HopperState::default();
        h.slots[0] = ItemStack::new(BLOCK_STONE, 2);
        h.tick((0, 65, 0), &mut map);
        match map.get(&bpos) {
            Some(BlockEntity::Barrel(b)) => {
                assert_eq!(b.slots[0].count, 1, "poussé dans le tonneau")
            }
            _ => panic!("tonneau attendu"),
        }
        // Aspiration depuis le dessous.
        let mut b = BarrelState::single();
        b.slots[3] = ItemStack::new(BLOCK_OAK_PLANKS, 1);
        let mut map = world(vec![(bpos, BlockEntity::Barrel(b))]);
        let mut h = HopperState::default();
        h.tick((0, 63, 0), &mut map);
        assert_eq!(h.slots[0].id, BLOCK_OAK_PLANKS, "aspiré du tonneau");
        assert_eq!(h.slots[0].count, 1);
        match map.get(&bpos) {
            Some(BlockEntity::Barrel(b)) => assert!(b.slots[3].is_empty()),
            _ => panic!("tonneau attendu"),
        }
    }

    /// Poussée hopper → coffre : la métadonnée NBT (nom, enchantement) et le
    /// compound brut (`CustomModelData`, lore inconnue) suivent l'item.
    #[test]
    fn push_preserves_item_meta_and_raw_nbt() {
        use crate::minecraft_data::{EnchantmentInstance, ItemMeta};
        use mc_anvil::nbt::Tag;

        let pos = (60, 64, 60);
        let below = (60, 63, 60);
        let meta = ItemMeta {
            enchantments: vec![EnchantmentInstance::new("sharpness", 3)],
            custom_name: Some("Relique".to_string()),
            ..ItemMeta::default()
        };
        crate::container::store_block_entity_meta(pos, vec![Some(meta.clone())]);
        super::super::set_raw_item_meta(
            pos,
            0,
            Tag::Compound(vec![("CustomModelData".to_string(), Tag::Int(7))]),
        );

        let mut map = world(vec![(below, chest(&[], false))]);
        let mut h = HopperState::default();
        h.slots[0] = ItemStack::new(BLOCK_STONE, 1);
        h.tick(pos, &mut map);

        assert_eq!(chest_stack(&map, below, 0).count, 1);
        assert_eq!(
            super::super::item_meta_at(below, 0),
            Some(meta),
            "enchantement + nom conservés"
        );
        let raw = super::super::raw_item_meta_at(below, 0).expect("compound brut transféré");
        assert_eq!(raw.get("CustomModelData").and_then(|t| t.as_i32()), Some(7));
        assert!(
            super::super::item_meta_at(pos, 0).is_none(),
            "la source vidée perd sa métadonnée"
        );
        assert!(super::super::raw_item_meta_at(pos, 0).is_none());

        super::super::clear_item_meta(pos);
        super::super::clear_item_meta(below);
    }

    /// Deux items de même id mais de `CustomModelData` différent **ne
    /// fusionnent pas** (Vanilla `isSameItemSameTags`) : aucun NBT n'est perdu.
    #[test]
    fn push_does_not_merge_different_raw_nbt() {
        use mc_anvil::nbt::Tag;
        let pos = (62, 64, 62);
        let below = (62, 63, 62);
        let tag =
            |value: i32| Tag::Compound(vec![("CustomModelData".to_string(), Tag::Int(value))]);
        super::super::set_raw_item_meta(pos, 0, tag(7));
        super::super::set_raw_item_meta(below, 0, tag(9));

        let mut map = world(vec![(
            below,
            chest(&[(0, ItemStack::new(BLOCK_STONE, 1))], false),
        )]);
        let mut h = HopperState::default();
        h.slots[0] = ItemStack::new(BLOCK_STONE, 1);
        h.tick(pos, &mut map);

        assert_eq!(chest_stack(&map, below, 0).count, 1, "pas de fusion");
        assert_eq!(chest_stack(&map, below, 1).count, 1, "nouveau slot");
        assert_eq!(
            super::super::raw_item_meta_at(below, 0)
                .and_then(|t| t.get("CustomModelData").and_then(|v| v.as_i32())),
            Some(9),
            "NBT de la cible intact"
        );
        assert_eq!(
            super::super::raw_item_meta_at(below, 1)
                .and_then(|t| t.get("CustomModelData").and_then(|v| v.as_i32())),
            Some(7),
            "NBT source transféré"
        );

        super::super::clear_item_meta(pos);
        super::super::clear_item_meta(below);
    }

    /// Aspiration coffre → hopper : la métadonnée suit l'item ; le coffre la
    /// garde tant qu'il reste des exemplaires, la perd quand le slot se vide.
    #[test]
    fn suck_preserves_item_meta() {
        use crate::minecraft_data::ItemMeta;

        let pos = (61, 64, 61);
        let above = (61, 65, 61);
        let meta = ItemMeta {
            custom_name: Some("Aspirée".to_string()),
            ..ItemMeta::default()
        };
        crate::container::store_block_entity_meta(above, vec![None, None, Some(meta.clone())]);

        // Deux exemplaires : le hopper en prend un, le coffre garde la méta.
        let mut map = world(vec![(
            above,
            chest(&[(2, ItemStack::new(BLOCK_STONE, 2))], false),
        )]);
        let mut h = HopperState::default();
        h.tick(pos, &mut map);
        assert_eq!(h.slots[0].count, 1);
        assert_eq!(super::super::item_meta_at(pos, 0), Some(meta.clone()));
        assert_eq!(chest_stack(&map, above, 2).count, 1);
        assert_eq!(
            super::super::item_meta_at(above, 2),
            Some(meta.clone()),
            "la source non vide conserve sa métadonnée"
        );

        // Dernier exemplaire : la source est vidée et sa métadonnée effacée.
        let mut map = world(vec![(
            above,
            chest(&[(2, ItemStack::new(BLOCK_STONE, 1))], false),
        )]);
        let mut h = HopperState::default();
        h.tick(pos, &mut map);
        assert_eq!(h.slots[0].count, 1);
        assert_eq!(super::super::item_meta_at(pos, 0), Some(meta));
        assert_eq!(chest_stack(&map, above, 2).count, 0);
        assert!(super::super::item_meta_at(above, 2).is_none());

        super::super::clear_item_meta(pos);
        super::super::clear_item_meta(above);
    }

    /// Bibliothèque sculptée : le hopper n'insère que des livres, un par slot
    /// vide (`canPlaceItem`/`getMaxStackSize`), et aspire les livres déjà
    /// rangés (`canTakeItem` par défaut).
    #[test]
    fn hopper_transfers_books_with_chiseled_bookshelf() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let book = ItemStack::new_item(
            crate::minecraft_data::item_id_u16("book").expect("book"),
            1,
        );

        // Insertion : hopper au-dessus, bibliothèque vide en dessous.
        let pos = (600, 64, 600);
        let below = (600, 63, 600);
        let mut map = world(vec![(
            below,
            BlockEntity::ChiseledBookShelf(super::super::ChiseledBookShelfState::new()),
        )]);
        let mut h = HopperState::default();
        h.slots[0] = book;
        h.tick(pos, &mut map);
        let Some(BlockEntity::ChiseledBookShelf(shelf)) = map.get(&below) else {
            panic!("bibliothèque attendue");
        };
        assert_eq!(shelf.slots[0].count, 1, "un livre inséré");
        assert_eq!(shelf.last_interacted_slot, 0);
        assert!(h.slots[0].is_empty(), "un exemplaire transféré");

        // Aspiration : bibliothèque au-dessus, hopper vide en dessous.
        let hopper_pos = (601, 64, 600);
        let above = (601, 65, 600);
        let mut shelf = super::super::ChiseledBookShelfState::new();
        assert!(shelf.set_item(4, book));
        let mut map = world(vec![(above, BlockEntity::ChiseledBookShelf(shelf))]);
        let mut h = HopperState::default();
        h.tick(hopper_pos, &mut map);
        assert_eq!(h.slots[0].count, 1, "livre aspiré");
        let Some(BlockEntity::ChiseledBookShelf(shelf)) = map.get(&above) else {
            panic!("bibliothèque attendue");
        };
        assert!(shelf.slots[4].is_empty());
    }

    /// Juke-box (`ContainerSingleItem`) : un hopper au-dessus pousse un disque
    /// et démarre la lecture ; un hopper en dessous aspire le disque et arrête
    /// la lecture.
    #[test]
    fn jukebox_pousse_et_extrait_le_disque() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        crate::container::clear_all_block_entity_meta();
        let disc_id = crate::minecraft_data::item_id_by_name("music_disc_cat")
            .and_then(|id| u16::try_from(id).ok())
            .expect("disque cat");
        let disc = ItemStack::new_item(disc_id, 1);

        // Poussée : hopper (0,65,0) → juke-box (0,64,0).
        let hopper = (0, 65, 0);
        let juke = (0, 64, 0);
        let mut map = world(vec![(
            juke,
            BlockEntity::Jukebox(super::super::JukeboxState::new()),
        )]);
        let mut h = HopperState::default();
        h.slots[0] = disc;
        h.tick(hopper, &mut map);
        assert!(h.slots[0].is_empty(), "disque transféré");
        match map.get(&juke) {
            Some(BlockEntity::Jukebox(j)) => {
                assert_eq!(j.item.id, disc_id);
                assert!(j.is_record_playing());
                assert_eq!(
                    j.pending_effects,
                    vec![
                        crate::world::block_entity::jukebox::JukeboxEffect::Start {
                            item_id: disc_id
                        }
                    ]
                );
            }
            other => panic!("juke-box attendu, obtenu {other:?}"),
        }

        // Aspiration : juke-box (0,65,0) → hopper (0,64,0).
        let juke = (0, 65, 0);
        let hopper = (0, 64, 0);
        let mut state = super::super::JukeboxState::new();
        assert!(state.set_record(disc, None));
        state.pending_effects.clear();
        let mut map = world(vec![(juke, BlockEntity::Jukebox(state))]);
        let mut h = HopperState::default();
        h.tick(hopper, &mut map);
        assert_eq!(h.slots[0].id, disc_id, "disque aspiré");
        match map.get(&juke) {
            Some(BlockEntity::Jukebox(j)) => {
                assert!(j.item.is_empty());
                assert!(!j.is_record_playing());
                assert!(j
                    .pending_effects
                    .contains(&crate::world::block_entity::jukebox::JukeboxEffect::Stop));
            }
            other => panic!("juke-box attendu, obtenu {other:?}"),
        }
        crate::container::clear_all_block_entity_meta();
    }
}
