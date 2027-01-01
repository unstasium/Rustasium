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
//   · **orientation** (`HopperBlock.FACING`) : `down` (défaut) ou les quatre
//     horizontales ; la poussée va uniquement dans `facing` (un hopper ne
//     pousse jamais latéralement quand il regarde vers le bas) ;
//   · **alimentation redstone** (`HopperBlock.ENABLED`) : `neighborChanged`
//     met à jour `enabled` sur le signal reçu (`redstone::simple::
//     hopper_neighbor_update`) ; un hopper désactivé ne transfère pas (le
//     compteur de cooldown continue de décroître, `tryMoveItems` Vanilla) ;
//     `HopperState.powered` reste la copie runtime de `!enabled` ;
//   · aspiration : conteneur **au-dessus** (`pos.above()`), sinon un
//     conteneur-entité (wagonnet à coffre/entonnoir/fourneau dont l'AABB
//     intersecte le cube `[x, x+1]×[y+1, y+2]×[z, z+1]`, tirage
//     `level.random`), sinon les `ItemEntity` dont l'AABB intersecte
//     `Hopper.SUCK` (bloc au-dessus et partie haute du bloc ;
//     `HopperBlockEntity.suckInItems` / `getContainerAt`) ;
//   · faces d'un **fourneau** cible respectées (`getSlotsForFace`) : par le
//     haut → slot entrée, par les côtés → slot carburant, par le bas (ou en
//     aspiration) → slot résultat ;
//   · `entityInside` d'un item dans la forme SUCK : approché par
//     `suck_item_entities` au tick du hopper (le hopper aspire aussi un item
//     posé sur son bord haut) ; le transfert ne se fait pas si un conteneur
//     au-dessus existe (comportement exact de `suckInItems`).
//   · wagonnet-entonnoir (`MinecartHopper`) : `hopper_minecart_suck` aspire
//     depuis le conteneur de bloc au-dessus (un exemplaire/tick) ou les
//     `ItemEntity` de l'AABB gonflée de 0.25 ; `Minecart.enabled` est piloté
//     par les rails activateurs (`activateMinecart`).
//
// Écarts restants documentés :
//   · `entityInside` d'un item dans la forme SUCK (`tryMoveItems` avec
//     `addItem(hopper, itemEntity)` sans test de conteneur au-dessus) est
//     simulé au tick du hopper, après l'échec de `pushItemsTick` : il aspire
//     donc aussi un item posé dans la forme SUCK même quand un conteneur vide
//     (ou plein/incompatible) se trouve au-dessus, et pose le cooldown 8.
//     Écart d'ordre : Vanilla déclenche `entityInside` au tick de l'entité,
//     après le tick du block entity (même tick de jeu, délai < 1 tick côté
//     moteur) ;
//   · un alambic au-dessus ou devant est reconnu via l'état de bloc et la
//     table `container::brewing` (hors registre générique) : faces Vanilla
//     (`getSlotsForFace`), transfert d'un exemplaire par cycle, tag `Potion`
//     et données personnalisées (`CustomPotionEffects`/`Color`) conservés sur
//     les fioles, `ItemMeta` de l'ingrédient/carburant propagé par les
//     transferts, bouteille de verre vide acceptée/extraite dans les fioles ;
//   · le wagonnet-entonnoir sans monde (`hopper_minecart_suck`) ne résout pas
//     la moitié partenaire d'un double coffre ; l'app utilise
//     `hopper_minecart_suck_with_world` qui la résout ; un alambic au-dessus
//     du wagonnet est reconnu avec le monde (`state_at` + faces).


use super::{BlockEntity, Pos};
use crate::inventory::{ItemStack, MAX_STACK};
use crate::minecraft_data::ItemMeta;
use crate::world::world::{PosMap, World};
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

impl Direction {
    /// Lit la valeur textuelle d'une propriété `facing` (`HopperBlock.FACING`
    /// n'accepte que `down`/`north`/`south`/`west`/`east`).
    pub fn from_facing_name(name: &str) -> Option<Self> {
        Some(match name {
            "down" => Direction::Down,
            "north" => Direction::North,
            "south" => Direction::South,
            "west" => Direction::West,
            "east" => Direction::East,
            _ => return None,
        })
    }

    /// Valeur textuelle de `facing`.
    pub fn facing_name(self) -> &'static str {
        match self {
            Direction::Down => "down",
            Direction::Up => "up",
            Direction::North => "north",
            Direction::South => "south",
            Direction::West => "west",
            Direction::East => "east",
        }
    }

    /// Direction opposée (`Direction.getOpposite`).
    pub fn opposite(self) -> Self {
        match self {
            Direction::Down => Direction::Up,
            Direction::Up => Direction::Down,
            Direction::North => Direction::South,
            Direction::South => Direction::North,
            Direction::West => Direction::East,
            Direction::East => Direction::West,
        }
    }
}

/// Ancien ordre multi-directions conservé pour compatibilité de source ; la
/// poussée Vanilla n'utilise que `HopperBlock.FACING` (voir `eject_items`).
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
    /// Bloc désactivé par la redstone (`ENABLED = false`, copie de l'état de
    /// bloc lue au tick quand le monde est disponible).
    pub powered: bool,
    /// `HopperBlock.FACING` : direction de sortie. En jeu, toujours relu sur
    /// l'état de bloc (`tick_with_world`) ; ce champ sert de repli hors monde
    /// (tests) et d'indication de rendu/outillage.
    pub facing: Direction,
}

impl Default for HopperState {
    fn default() -> Self {
        Self {
            slots: [ItemStack::EMPTY; HOPPER_SLOTS],
            cooldown: 0,
            powered: false,
            facing: Direction::Down,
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
    pub fn tick(&mut self, pos: Pos, neighbors: &mut PosMap<BlockEntity>) {
        self.tick_with_world(pos, neighbors, None);
    }

    /// Variante avec accès au **monde** : la cible en **bas** peut être un
    /// composteur (`ComposterBlock.getContainer` n'est pas un block entity) ;
    /// l'état de bloc fournit `facing` et `enabled` (redstone). Sans monde
    /// (`None`), `facing`/`powered` de l'état servent de repli.
    pub fn tick_with_world(
        &mut self,
        pos: Pos,
        neighbors: &mut PosMap<BlockEntity>,
        world: Option<&mut World>,
    ) {
        self.tick_with_world_items(pos, neighbors, world, None);
    }

    /// Variante complète : monde (facing/enabled, composteur) et entités
    /// `ItemEntity` éligibles à l'aspiration (`Hopper.SUCK`).
    pub fn tick_with_world_items(
        &mut self,
        pos: Pos,
        neighbors: &mut PosMap<BlockEntity>,
        world: Option<&mut World>,
        items: Option<&mut Vec<crate::entity::ItemEntity>>,
    ) {
        self.tick_with_world_items_carts(pos, neighbors, world, items, None);
    }

    /// Variante complète avec les wagonnets-conteneurs du monde
    /// (`HopperBlockEntity.getContainerAt` : entité `Container` au-dessus).
    pub fn tick_with_world_items_carts(
        &mut self,
        pos: Pos,
        neighbors: &mut PosMap<BlockEntity>,
        mut world: Option<&mut World>,
        mut items: Option<&mut Vec<crate::entity::ItemEntity>>,
        mut carts: Option<&mut Vec<crate::world::vehicle::Minecart>>,
    ) {
        // `HopperBlock` : `facing`/`enabled` vivent dans l'état de bloc.
        if let Some(w) = world.as_deref() {
            if crate::world::block::is_installed() {
                let state = w.get_state_world(pos.0, pos.1, pos.2);
                if let Some(facing) = crate::world::block::property(state, "facing")
                    .and_then(Direction::from_facing_name)
                {
                    self.facing = facing;
                }
                if let Some(enabled) = crate::world::block::property(state, "enabled") {
                    self.powered = enabled == "false";
                }
            }
        }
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
            changed = self.eject_items(pos, neighbors, world.as_deref_mut());
        }
        if !self.is_full() {
            changed |= self.suck_in_items(
                pos,
                neighbors,
                items.as_deref_mut(),
                carts.as_deref_mut(),
                world.as_deref_mut(),
            );
        }
        // `HopperBlockEntity.entityInside` : un item qui intersecte la forme
        // SUCK déclenche `tryMoveItems(..., () -> addItem(hopper, item))` sans
        // consulter de conteneur au-dessus. Le tick du block entity vient
        // d'échouer (`changed == false`, cooldown 0, hopper non alimenté) :
        // on tente `addItem` sur un item éligible ; le premier succès pose le
        // cooldown de 8 ticks comme Vanilla.
        if !changed && !self.is_full() {
            if let Some(items) = items.as_deref_mut() {
                changed = self.entity_inside_items(pos, items);
            }
        }
        if changed {
            self.cooldown = HOPPER_MOVE_SPEED;
        }
    }

    /// `ejectItems` : pousse **un** item du premier slot non vide vers le
    /// conteneur situé dans la direction `facing` (`getAttachedContainer`).
    fn eject_items(
        &mut self,
        pos: Pos,
        neighbors: &mut PosMap<BlockEntity>,
        mut world: Option<&mut World>,
    ) -> bool {
        // Métadonnées NBT de la source et de chaque cible (nom, enchantements,
        // lore, `CustomModelData`…) : elles suivent l'item transféré.
        let source_metas = crate::container::block_entity_meta_at(pos).unwrap_or_default();
        let dir = self.facing;
        // Face du **bas** : un composteur n'est pas un block entity ; sa
        // prise (`ComposterBlock.InputContainer`) n'accepte que par le
        // dessus (`Direction.UP` côté composteur), donc uniquement quand
        // le hopper regarde vers le bas.
        if dir == Direction::Down {
            if let Some(w) = world.as_deref_mut() {
                if self.eject_to_composter(pos, w) {
                    return true;
                }
            }
        }
        let target_pos = offset(pos, dir);
        let target_is_brewing = world.as_deref().is_some_and(|w| {
            crate::container::brewing::is_brewing_stand_block(
                w.get_block_world(target_pos.0, target_pos.1, target_pos.2),
            )
        });
        if target_is_brewing {
            return self.eject_to_brewing_stand(pos, target_pos, dir, &source_metas);
        }
        let Some(key) = resolve_pos(neighbors, offset(pos, dir)) else {
            return false;
        };
        let target_metas = crate::container::block_entity_meta_at(key).unwrap_or_default();
        let source_metas_for_target = source_metas.clone();
        let Some(target) = neighbors.get_mut(&key) else {
            return false;
        };
        for slot in 0..HOPPER_SLOTS {
            if self.slots[slot].is_empty() {
                continue;
            }
            let stack = self.slots[slot];
            let meta = source_metas_for_target.get(slot).and_then(|m| m.as_ref());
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
        false
    }

    /// Pousse **un** item dans l'alambic situé dans la direction `facing`
    /// (`BrewingStandBlockEntity` est un `WorldlyContainer` hors registre
    /// générique) : face du dessus = ingrédient seul, face du bas = fioles +
    /// ingrédient, faces latérales = fioles + carburant (ordre Venilla des
    /// `getSlotsForFace`).
    fn eject_to_brewing_stand(
        &mut self,
        pos: Pos,
        target_pos: Pos,
        dir: Direction,
        source_metas: &[Option<ItemMeta>],
    ) -> bool {
        use crate::container::brewing;
        let slots: &[usize] = match dir {
            // Le hopper du dessus accède à la face haute : ingrédient (slot 3).
            Direction::Down => &brewing::SLOTS_FOR_UP,
            // Le hopper du dessous accède à la face basse.
            Direction::Up => &brewing::SLOTS_FOR_DOWN,
            Direction::North | Direction::South | Direction::West | Direction::East => {
                &brewing::SLOTS_FOR_SIDES
            }
        };
        let mut state = brewing::state_at(target_pos).unwrap_or_default();
        for slot in 0..HOPPER_SLOTS {
            if self.slots[slot].is_empty() {
                continue;
            }
            let one = ItemStack { count: 1, ..self.slots[slot] };
            let meta = source_metas
                .get(slot)
                .and_then(|m| m.as_ref())
                .cloned()
                .or_else(|| {
                    crate::world::block_entity::raw_item_meta_at(pos, slot)
                        .map(|tag| ItemMeta::from_nbt(&tag))
                });
            if brewing::insert_item_into_slots(&mut state, slots, one, meta.as_ref()) {
                self.slots[slot].count -= 1;
                if self.slots[slot].count == 0 {
                    self.slots[slot] = ItemStack::EMPTY;
                    crate::world::block_entity::clear_item_meta_slot(pos, slot);
                }
                brewing::store_state(target_pos, state);
                return true;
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

    /// `suckInItems` : aspire **un** item du conteneur au-dessus ; s'il n'y a
    /// aucun conteneur au-dessus, asperse les `ItemEntity` de la forme SUCK.
    fn suck_in_items(
        &mut self,
        pos: Pos,
        neighbors: &mut PosMap<BlockEntity>,
        items: Option<&mut Vec<crate::entity::ItemEntity>>,
        carts: Option<&mut Vec<crate::world::vehicle::Minecart>>,
        world: Option<&mut World>,
    ) -> bool {
        // Alambic au-dessus : état hors registre générique mais `Container`
        // (`BrewingStandBlockEntity`) prioritaire sur le wagonnet et les items.
        let above = offset(pos, Direction::Up);
        let above_is_brewing = world.as_deref().is_some_and(|w| {
            crate::container::brewing::is_brewing_stand_block(
                w.get_block_world(above.0, above.1, above.2),
            )
        });
        if above_is_brewing {
            return self.suck_from_brewing_above(pos, above);
        }
        // `getContainerAt` ne retient le block entity que s'il implémente
        // `Container` (`ChestBlockEntity`, `HopperBlockEntity`, fourneau,
        // tonneau, distributeur/goutteur, boîte de shulker, juke-box,
        // bibliothèque sculptée). Un block entity non conteneur (panneau,
        // générateur, cloche, table d'enchantement…) laisse `container ==
        // null` : on retombe alors sur le wagonnet conteneur puis les items.
        let key = resolve_pos(neighbors, offset(pos, Direction::Up)).filter(|key| {
            neighbors
                .get(key)
                .is_some_and(is_hopper_container_block_entity)
        });
        let Some(key) = key else {
            // `getContainerAt` : aucun block entity conteneur au-dessus →
            // cherche une entité `Container` (wagonnet coffre/entonnoir/
            // fourneau) dans le cube `[x,x+1]×[y+1,y+2]×[z,z+1]`. Dès qu'un
            // conteneur-entité existe, Vanilla ne retombe pas sur les
            // `ItemEntity` (`container != null`).
            if let Some(carts) = carts {
                if let Some(transferred) =
                    self.suck_from_cart_above(pos, carts, world)
                {
                    return transferred;
                }
            }
            return match items {
                Some(items) => self.suck_item_entities(pos, items),
                None => false,
            };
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

impl HopperState {
    /// `suckInItems` depuis un alambic au-dessus : `getSlotsForFace(DOWN)` =
    /// fioles 0..2 puis ingrédient 3 (`canTakeItemThroughFace(3)` = bouteille
    /// de verre uniquement). Un exemplaire par transfert, métadonnée `Potion`
    /// de la fiole conservée dans la table du hopper.
    fn suck_from_brewing_above(&mut self, pos: Pos, above: Pos) -> bool {
        use crate::container::brewing;
        let Some(mut state) = brewing::state_at(above) else {
            return false;
        };
        let target_metas =
            crate::container::block_entity_meta_at(pos).unwrap_or_default();
        for &slot in &brewing::SLOTS_FOR_DOWN {
            let stack = state.slot_stack(slot);
            if stack.is_empty() {
                continue;
            }
            if slot == brewing::SLOT_INGREDIENT
                && crate::container::furnace::stack_name(stack) != Some("glass_bottle")
            {
                continue;
            }
            let meta = state.slot_meta(slot);
            let Some((target_slot, fresh)) =
                self.brewing_target_slot(stack, meta.as_ref(), &target_metas, pos)
            else {
                continue;
            };
            let Some((one, taken_meta)) = brewing::take_item_from_slot(&mut state, slot)
            else {
                continue;
            };
            if fresh {
                self.slots[target_slot] = one;
                store_hopper_meta(pos, target_slot, taken_meta);
            } else {
                self.slots[target_slot].count += one.count;
            }
            brewing::store_state(above, state);
            return true;
        }
        false
    }

    /// Cherche un emplacement du hopper pour l'item venu de l'alambic en
    /// respectant la taille maximale de pile (`Potion` non empilable) et les
    /// métadonnées (`isSameItemSameTags`).
    fn brewing_target_slot(
        &self,
        stack: ItemStack,
        meta: Option<&ItemMeta>,
        target_metas: &[Option<ItemMeta>],
        pos: Pos,
    ) -> Option<(usize, bool)> {
        for i in 0..HOPPER_SLOTS {
            let s = self.slots[i];
            if s.is_empty() {
                return Some((i, true));
            }
            if s.same_kind(stack)
                && s.count < s.max_stack()
                && tags_match(meta, None, target_metas, pos, i)
            {
                return Some((i, false));
            }
        }
        None
    }

    /// `HopperBlockEntity.getContainerAt` (branche entité) depuis
    /// `suckInItems` : cherche un wagonnet-conteneur (`chest_minecart`,
    /// `hopper_minecart`, `furnace_minecart`) dont l'AABB `0,98 × 0,7`
    /// intersecte le cube `[x, x+1] × [y+1, y+2] × [z, z+1]` au-dessus du
    /// hopper. Plusieurs candidats sont tirés avec `level.random`
    /// (`World::fluid_rng` comme aléa de simulation). Retourne `None` si aucun
    /// conteneur-entité (repli `ItemEntity`), sinon `Some(transféré)` (même
    /// faux : Vanilla ne cherche pas les items au sol quand un conteneur
    /// existe).
    fn suck_from_cart_above(
        &mut self,
        pos: Pos,
        carts: &mut Vec<crate::world::vehicle::Minecart>,
        world: Option<&mut World>,
    ) -> Option<bool> {
        use crate::world::vehicle::MinecartKind;
        let min_x = pos.0 as f32;
        let max_x = pos.0 as f32 + 1.0;
        let min_y = pos.1 as f32 + 1.0;
        let max_y = pos.1 as f32 + 2.0;
        let min_z = pos.2 as f32;
        let max_z = pos.2 as f32 + 1.0;
        let mut eligible: Vec<usize> = Vec::new();
        for (i, cart) in carts.iter().enumerate() {
            if !matches!(
                cart.kind,
                MinecartKind::Chest | MinecartKind::Hopper | MinecartKind::Furnace
            ) {
                continue;
            }
            let (cmin_x, cmax_x) = (cart.position.x - 0.49, cart.position.x + 0.49);
            let (cmin_y, cmax_y) = (cart.position.y, cart.position.y + 0.7);
            let (cmin_z, cmax_z) = (cart.position.z - 0.49, cart.position.z + 0.49);
            if cmin_x >= max_x
                || cmax_x <= min_x
                || cmin_y >= max_y
                || cmax_y <= min_y
                || cmin_z >= max_z
                || cmax_z <= min_z
            {
                continue;
            }
            eligible.push(i);
        }
        if eligible.is_empty() {
            return None;
        }
        let chosen = if eligible.len() == 1 {
            0
        } else {
            let mut rng = world.as_deref().map(|w| w.fluid_rng).unwrap_or(0);
            let pick =
                crate::entity::rand_int(&mut rng, eligible.len() as u32) as usize;
            if let Some(w) = world {
                w.fluid_rng = rng;
            }
            pick.min(eligible.len() - 1)
        };
        let cart = &mut carts[eligible[chosen]];
        let target_metas =
            crate::container::block_entity_meta_at(pos).unwrap_or_default();
        for slot in 0..cart.inventory.len() {
            let stack = cart.inventory[slot];
            if stack.is_empty() {
                continue;
            }
            let meta = cart.inventory_meta.get(slot).cloned().flatten();
            let raw = cart.inventory_raw.get(slot).cloned().flatten();
            if !can_insert(
                &self.slots,
                stack,
                meta.as_ref(),
                raw.as_ref(),
                &target_metas,
                pos,
            ) {
                continue;
            }
            let Some((target_slot, fresh)) = insert_into_slots(
                &mut self.slots,
                stack,
                meta.as_ref(),
                raw.as_ref(),
                &target_metas,
                pos,
                0,
            ) else {
                continue;
            };
            cart.inventory[slot].count -= 1;
            if cart.inventory[slot].count == 0 {
                cart.inventory[slot] = ItemStack::EMPTY;
                if let Some(m) = cart.inventory_meta.get_mut(slot) {
                    *m = None;
                }
                if let Some(r) = cart.inventory_raw.get_mut(slot) {
                    *r = None;
                }
            }
            if fresh {
                crate::world::block_entity::clear_item_meta_slot(pos, target_slot);
                if let Some(meta) = meta {
                    let mut metas = target_metas.clone();
                    if metas.len() <= target_slot {
                        metas.resize(target_slot + 1, None);
                    }
                    metas[target_slot] = Some(meta);
                    crate::container::store_block_entity_meta(pos, metas);
                }
                if let Some(raw) = raw {
                    crate::world::block_entity::set_raw_item_meta(pos, target_slot, raw);
                }
            }
            return Some(true);
        }
        Some(false)
    }
}

/// Vrai si l'AABB d'une entité intersecte la forme `Hopper.SUCK` du bloc à
/// `pos` : `INSIDE = (2,11,2)-(14,16,14)/16` ∪ `ABOVE = (0,16,0)-(16,32,16)/16`
/// (coordonnées locales 0..1, `Hopper.java:9-11`). Une intersection de volume
/// strictement positif est requise (`Shapes.joinIsNotEmpty(..., AND)`).
pub fn hopper_suck_shape_intersects(pos: Pos, aabb: &crate::physics::Aabb) -> bool {
    let px = pos.0 as f32;
    let py = pos.1 as f32;
    let pz = pos.2 as f32;
    let inside = aabb.max.x > px + 2.0 / 16.0
        && aabb.min.x < px + 14.0 / 16.0
        && aabb.max.y > py + 11.0 / 16.0
        && aabb.min.y < py + 1.0
        && aabb.max.z > pz + 2.0 / 16.0
        && aabb.min.z < pz + 14.0 / 16.0;
    let above = aabb.max.x > px
        && aabb.min.x < px + 1.0
        && aabb.max.y > py + 1.0
        && aabb.min.y < py + 2.0
        && aabb.max.z > pz
        && aabb.min.z < pz + 1.0;
    inside || above
}

impl HopperState {
    /// `addItem(hopper, itemEntity)` : verse la pile de `item` dans les slots
    /// du hopper (premier slot vide borné à `MAX_STACK`, puis fusion par item
    /// + métadonnées `isSameItemSameTags`), conserve les métadonnées du slot
    /// et retourne vrai si au moins un exemplaire a été transféré.
    fn add_item_entity(
        &mut self,
        pos: Pos,
        metas: &mut Vec<Option<ItemMeta>>,
        item: &mut crate::entity::ItemEntity,
    ) -> bool {
        let stack = crate::inventory::pickup_stack(
            item.item_id,
            item.block_id,
            item.count.min(u8::MAX as u32),
        );
        if stack.is_empty() {
            return false;
        }
        let mut remaining = item.count;
        let mut changed = false;
        let meta = item.meta.as_ref();
        for slot in 0..HOPPER_SLOTS {
            if remaining == 0 {
                break;
            }
            if self.slots[slot].is_empty() {
                // `addItem` remplit le premier slot vide avec toute la pile
                // (bornée à `getMaxStackSize`).
                let moved = remaining.min(MAX_STACK as u32);
                if moved > 0 {
                    self.slots[slot] = ItemStack { count: moved as u8, ..stack };
                    crate::world::block_entity::clear_item_meta_slot(pos, slot);
                    if metas.len() <= slot {
                        metas.resize(slot + 1, None);
                    }
                    metas[slot] = meta.cloned();
                    crate::container::store_block_entity_meta(pos, metas.clone());
                    remaining -= moved;
                    changed = true;
                }
            } else if self.slots[slot].same_kind(stack)
                && self.slots[slot].count < MAX_STACK
                && tags_match(meta, None, metas, pos, slot)
            {
                let space = (MAX_STACK - self.slots[slot].count) as u32;
                let moved = remaining.min(space);
                if moved > 0 {
                    self.slots[slot].count += moved as u8;
                    remaining -= moved;
                    changed = true;
                }
            }
        }
        if remaining < item.count {
            item.count = remaining;
        }
        changed
    }

    /// `HopperBlockEntity.entityInside` : un `ItemEntity` dont l'AABB
    /// intersecte la forme SUCK déclenche `addItem(hopper, item)` (sans test du
    /// conteneur au-dessus) ; le premier item absorbé pose le cooldown.
    fn entity_inside_items(
        &mut self,
        pos: Pos,
        items: &mut Vec<crate::entity::ItemEntity>,
    ) -> bool {
        let target_metas = crate::container::block_entity_meta_at(pos).unwrap_or_default();
        let mut metas = target_metas;
        for item in items.iter_mut() {
            if item.count == 0 {
                continue;
            }
            let aabb = item.aabb();
            if !hopper_suck_shape_intersects(pos, &aabb) {
                continue;
            }
            if self.add_item_entity(pos, &mut metas, item) {
                items.retain(|it| it.count > 0);
                return true;
            }
        }
        false
    }

    /// `HopperBlockEntity.suckInItems` + `addItem(hopper, itemEntity)` : tente
    /// d'absorber les piles au sol dont l'AABB intersecte `Hopper.SUCK`
    /// (`(2,11,2)-(14,16,14)/16` ∪ `(0,16,0)-(16,32,16)/16`), en fusionnant
    /// par item + métadonnées (`isSameItemSameTags`). Retourne `true` si au
    /// moins un exemplaire a été transféré.
    fn suck_item_entities(
        &mut self,
        pos: Pos,
        items: &mut Vec<crate::entity::ItemEntity>,
    ) -> bool {
        if items.is_empty() {
            return false;
        }
        let target_metas = crate::container::block_entity_meta_at(pos).unwrap_or_default();
        let mut metas = target_metas;
        let mut changed = false;
        for item in items.iter_mut() {
            if item.count == 0 {
                continue;
            }
            let aabb = item.aabb();
            if !hopper_suck_shape_intersects(pos, &aabb) {
                continue;
            }
            changed |= self.add_item_entity(pos, &mut metas, item);
        }
        if changed {
            // Les piles vidées par l'aspiration sont retirées comme `discard`.
            items.retain(|it| it.count > 0);
        }
        changed
    }
}

/// `MinecartHopper.suckInItems` depuis un alambic au-dessus : prélève un
/// exemplaire (`getSlotsForFace(DOWN)`, ingrédient bloqué sauf bouteille de
/// verre) et l'insère dans le wagonnet en conservant le tag `Potion`.
fn minecart_hopper_suck_from_brewing(
    cart: &mut crate::world::vehicle::Minecart,
    above: Pos,
) -> bool {
    use crate::container::brewing;
    let Some(mut state) = brewing::state_at(above) else {
        return false;
    };
    for &slot in &brewing::SLOTS_FOR_DOWN {
        let stack = state.slot_stack(slot);
        if stack.is_empty() {
            continue;
        }
        if slot == brewing::SLOT_INGREDIENT
            && crate::container::furnace::stack_name(stack) != Some("glass_bottle")
        {
            continue;
        }
        let meta = state.slot_meta(slot);
        let mut target: Option<(usize, bool)> = None;
        for i in 0..cart.inventory.len() {
            let s = cart.inventory[i];
            if s.is_empty() {
                target = Some((i, true));
                break;
            }
            if s.same_kind(stack)
                && s.count < s.max_stack()
                && cart.inventory_meta.get(i).and_then(|m| m.as_ref()).cloned() == meta
                && cart
                    .inventory_raw
                    .get(i)
                    .and_then(|r| r.as_ref())
                    .is_none()
            {
                target = Some((i, false));
                break;
            }
        }
        let Some((target_slot, fresh)) = target else {
            continue;
        };
        let Some((one, taken_meta)) = brewing::take_item_from_slot(&mut state, slot) else {
            continue;
        };
        if fresh {
            cart.inventory[target_slot] = one;
            if target_slot >= cart.inventory_meta.len() {
                cart.inventory_meta.resize(target_slot + 1, None);
            }
            cart.inventory_meta[target_slot] = taken_meta;
            if target_slot >= cart.inventory_raw.len() {
                cart.inventory_raw.resize(target_slot + 1, None);
            }
            cart.inventory_raw[target_slot] = None;
        } else {
            cart.inventory[target_slot].count += one.count;
        }
        brewing::store_state(above, state);
        return true;
    }
    false
}

/// `MinecartHopper.suckInItems` : wagonnet-entonnoir (`5` slots).
///
/// · `enabled == false` (rail activateur alimenté) : inerte ;
/// · conteneur au-dessus (bloc à `floor(y + 1.5)`), sinon `ItemEntity` de
///   l'AABB du wagonnet gonflée de `0.25` en X/Z (`getBoundingBox().inflate`) ;
/// · un seul exemplaire est aspiré du conteneur par tick ; une pile entière
///   d'`ItemEntity` est absorbée (fusion par item + métadonnées, `addItem`).
/// Le wagonnet n'éjecte pas automatiquement vers le bas (Vanilla : c'est au
/// hopper situé dessous d'aspirer son conteneur).
pub fn hopper_minecart_suck(
    cart: &mut crate::world::vehicle::Minecart,
    items: &mut Vec<crate::entity::ItemEntity>,
) -> bool {
    hopper_minecart_suck_with_world(cart, items, None)
}

/// Variante avec accès au monde : résout la moitié partenaire d'un coffre
/// double au-dessus (`ChestBlock.getContainer` → état canonique 54 slots),
/// comme le hopper de bloc. Sans monde, le comportement historique ne voit
/// que la clé `above` (simple ou moitié canonique).
pub fn hopper_minecart_suck_with_world(
    cart: &mut crate::world::vehicle::Minecart,
    items: &mut Vec<crate::entity::ItemEntity>,
    world: Option<&World>,
) -> bool {
    use crate::world::vehicle::MinecartKind;
    if cart.kind != MinecartKind::Hopper
        || !cart.enabled
        || cart.inventory.len() != HOPPER_SLOTS
    {
        return false;
    }
    // ── Conteneur au-dessus (`HopperBlockEntity.getSourceContainer`) ────────
    let above = (
        cart.position.x.floor() as i32,
        (cart.position.y + 1.5).floor() as i32,
        cart.position.z.floor() as i32,
    );
    // Alambic au-dessus : `BrewingStandBlockEntity` est un `WorldlyContainer`
    // hors registre générique, prioritaire sur les items au sol.
    if world.is_some_and(|w| {
        crate::container::brewing::is_brewing_stand_block(
            w.get_block_world(above.0, above.1, above.2),
        )
    }) {
        return minecart_hopper_suck_from_brewing(cart, above);
    }
    let partner = world.and_then(|w| {
        let block = w.get_block_world(above.0, above.1, above.2);
        if !crate::world::block_entity::chest::is_chest_block(block) {
            return None;
        }
        crate::world::block_entity::chest::find_partner(above, |x, y, z| {
            w.get_block_world(x, y, z)
        })
    });
    let is_chest = world.is_some_and(|w| {
        crate::world::block_entity::chest::is_chest_block(
            w.get_block_world(above.0, above.1, above.2),
        )
    });
    let meta_key = if is_chest {
        crate::world::block_entity::chest::canonical_pos(above, partner)
    } else {
        above
    };
    let taken = if is_chest {
        Some(crate::world::block_entity::take_chest(above, partner))
            .filter(|state| world.is_some())
            .map(BlockEntity::Chest)
    } else {
        crate::world::block_entity::take(above)
    };
    if let Some(mut source) = taken {
        let source_metas =
            crate::container::block_entity_meta_at(meta_key).unwrap_or_default();
        let mut transferred = false;
        if let Some(slot) = first_takeable_slot(&source) {
            let stack = source.slots()[slot];
            let meta = match &source {
                BlockEntity::Jukebox(j) => j.meta.clone(),
                _ => source_metas.get(slot).and_then(|m| m.as_ref()).cloned(),
            };
            let raw = crate::world::block_entity::raw_item_meta_at(meta_key, slot);
            if can_insert_cart(cart, stack, meta.as_ref(), raw.as_ref()) {
                let Some(one) = take_one(&mut source, slot) else {
                    if is_chest {
                        if let BlockEntity::Chest(state) = source {
                            crate::world::block_entity::store_chest(above, partner, state);
                        }
                    } else {
                        crate::world::block_entity::store(above, source);
                    }
                    return false;
                };
                if let Some((cart_slot, fresh)) =
                    insert_cart_item(cart, one, meta.as_ref(), raw.as_ref())
                {
                    if fresh {
                        cart.inventory_meta[cart_slot] = meta;
                        cart.inventory_raw[cart_slot] = raw.clone();
                    }
                    if source.slots()[slot].is_empty() {
                        crate::world::block_entity::clear_item_meta_slot(meta_key, slot);
                    }
                    transferred = true;
                }
            }
        }
        if is_chest {
            if let BlockEntity::Chest(state) = source {
                crate::world::block_entity::store_chest(above, partner, state);
            }
        } else {
            crate::world::block_entity::store(above, source);
        }
        if transferred {
            return true;
        }
    }
    // ── ItemEntities dans l'AABB gonflée (0.25 en X/Z) ─────────────────────
    if items.is_empty() {
        return false;
    }
    let inflate = 0.25_f32;
    let hw = 0.98_f32 * 0.5 + inflate;
    let min_x = cart.position.x - hw;
    let max_x = cart.position.x + hw;
    let min_z = cart.position.z - hw;
    let max_z = cart.position.z + hw;
    let min_y = cart.position.y;
    let max_y = cart.position.y + 0.7;
    let mut changed = false;
    for item in items.iter_mut() {
        if item.count == 0 {
            continue;
        }
        let aabb = item.aabb();
        if aabb.max.x <= min_x
            || aabb.min.x >= max_x
            || aabb.max.y <= min_y
            || aabb.min.y >= max_y
            || aabb.max.z <= min_z
            || aabb.min.z >= max_z
        {
            continue;
        }
        let stack = crate::inventory::pickup_stack(
            item.item_id,
            item.block_id,
            item.count.min(u8::MAX as u32),
        );
        if stack.is_empty() {
            continue;
        }
        let mut remaining = item.count;
        for slot in 0..HOPPER_SLOTS {
            if remaining == 0 {
                break;
            }
            if cart.inventory[slot].is_empty() {
                let moved = remaining.min(MAX_STACK as u32);
                cart.inventory[slot] = ItemStack { count: moved as u8, ..stack };
                cart.inventory_meta[slot] = item.meta.clone();
                cart.inventory_raw[slot] = None;
                remaining -= moved;
                changed = true;
            } else if cart.inventory[slot].same_kind(stack)
                && cart.inventory[slot].count < MAX_STACK
                && cart.inventory_meta[slot].as_ref() == item.meta.as_ref()
                && cart.inventory_raw[slot].is_none()
            {
                let space = (MAX_STACK - cart.inventory[slot].count) as u32;
                let moved = remaining.min(space);
                if moved > 0 {
                    cart.inventory[slot].count += moved as u8;
                    remaining -= moved;
                    changed = true;
                }
            }
        }
        if remaining < item.count {
            item.count = remaining;
        }
    }
    if changed {
        items.retain(|it| it.count > 0);
    }
    changed
}

/// Peut-on insérer un exemplaire de `stack` dans le wagonnet-entonnoir
/// (`tryMoveInItem`, métadonnées comparées comme `isSameItemSameTags`) ?
fn can_insert_cart(
    cart: &crate::world::vehicle::Minecart,
    stack: ItemStack,
    meta: Option<&ItemMeta>,
    raw: Option<&Tag>,
) -> bool {
    (0..HOPPER_SLOTS).any(|slot| {
        cart.inventory[slot].is_empty()
            || (cart.inventory[slot].same_kind(stack)
                && cart.inventory[slot].count < MAX_STACK
                && cart.inventory_meta[slot].as_ref() == meta
                && cart.inventory_raw[slot].as_ref() == raw)
    })
}

/// Insère **un** exemplaire dans le wagonnet ; `(slot, slot vide créé ?)`.
fn insert_cart_item(
    cart: &mut crate::world::vehicle::Minecart,
    stack: ItemStack,
    meta: Option<&ItemMeta>,
    raw: Option<&Tag>,
) -> Option<(usize, bool)> {
    for slot in 0..HOPPER_SLOTS {
        if cart.inventory[slot].is_empty() {
            cart.inventory[slot] = ItemStack { count: 1, ..stack };
            cart.inventory_meta[slot] = meta.cloned();
            cart.inventory_raw[slot] = raw.cloned();
            return Some((slot, true));
        }
        if cart.inventory[slot].same_kind(stack)
            && cart.inventory[slot].count < MAX_STACK
            && cart.inventory_meta[slot].as_ref() == meta
            && cart.inventory_raw[slot].as_ref() == raw
        {
            cart.inventory[slot].count += 1;
            return Some((slot, false));
        }
    }
    None
}

/// Écrit une métadonnée dans un emplacement du hopper (ou l'efface).
fn store_hopper_meta(pos: Pos, slot: usize, meta: Option<ItemMeta>) {
    if let Some(meta) = meta {
        let mut metas = crate::container::block_entity_meta_at(pos).unwrap_or_default();
        if metas.len() <= slot {
            metas.resize(slot + 1, None);
        }
        metas[slot] = Some(meta);
        crate::container::store_block_entity_meta(pos, metas);
    } else {
        crate::world::block_entity::clear_item_meta_slot(pos, slot);
    }
}

/// Position de l'état cible : la position elle-même, ou la **clé canonique**
/// d'un double coffre adjacent sur l'axe X (l'état du couple y est stocké).
/// Block entity implémentant `Container` en Vanilla 1.20.1
/// (`HopperBlockEntity.getContainerAt` : `blockentity instanceof Container`).
fn is_hopper_container_block_entity(be: &BlockEntity) -> bool {
    matches!(
        be,
        BlockEntity::Chest(_)
            | BlockEntity::Hopper(_)
            | BlockEntity::Furnace(_)
            | BlockEntity::Barrel(_)
            | BlockEntity::Dispenser(_)
            | BlockEntity::ShulkerBox(_)
            | BlockEntity::Jukebox(_)
            | BlockEntity::ChiseledBookShelf(_)
    )
}

fn resolve_pos(neighbors: &PosMap<BlockEntity>, pos: Pos) -> Option<Pos> {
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
        // Lit, comparateur, détecteur de lumière, portail de l'End : pas des
        // conteneurs en 1.20.1.
        BlockEntity::Bed(_)
        | BlockEntity::Comparator(_)
        | BlockEntity::DaylightDetector(_)
        | BlockEntity::EndPortal(_) => None,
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
        // Lit, comparateur, détecteur de lumière, portail de l'End : aucun
        // slot de conteneur.
        BlockEntity::Bed(_)
        | BlockEntity::Comparator(_)
        | BlockEntity::DaylightDetector(_)
        | BlockEntity::EndPortal(_) => None,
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
    fn world(entries: Vec<(Pos, BlockEntity)>) -> PosMap<BlockEntity> {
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

    fn chest_stack(map: &PosMap<BlockEntity>, pos: Pos, slot: usize) -> ItemStack {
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

    /// `HopperBlock.FACING` : la poussée va uniquement dans la direction
    /// `facing` ; un hopper `down` ne pousse pas latéralement quand le bas
    /// refuse (`getAttachedContainer`).
    #[test]
    fn facing_controls_push_direction_only() {
        let pos = (0, 64, 0);
        let below = (0, 63, 0);
        let north = (0, 64, -1);
        let south = (0, 64, 1);
        let west = (-1, 64, 0);
        let east = (1, 64, 0);

        // facing=down et aucun conteneur en bas : rien ne part sur les côtés.
        let mut map = world(vec![
            (north, chest(&[], false)),
            (south, chest(&[], false)),
        ]);
        let mut h = HopperState::default();
        h.slots[0] = ItemStack::new(BLOCK_STONE, 1);
        h.tick(pos, &mut map);
        assert_eq!(chest_stack(&map, north, 0).count, 0);
        assert_eq!(chest_stack(&map, south, 0).count, 0);
        assert_eq!(h.slots[0].count, 1);

        // facing=north pousse au nord, pas en bas ni ailleurs.
        let mut map = world(vec![
            (below, chest(&[], false)),
            (north, chest(&[], false)),
            (east, chest(&[], false)),
        ]);
        let mut h = HopperState::default();
        h.facing = Direction::North;
        h.slots[0] = ItemStack::new(BLOCK_STONE, 2);
        h.tick(pos, &mut map);
        assert_eq!(chest_stack(&map, north, 0).count, 1);
        assert_eq!(chest_stack(&map, below, 0).count, 0);
        assert_eq!(chest_stack(&map, east, 0).count, 0);
        assert_eq!(h.slots[0].count, 1);

        // facing=east pousse à l'est.
        let mut map = world(vec![(east, chest(&[], false)), (west, chest(&[], false))]);
        let mut h = HopperState::default();
        h.facing = Direction::East;
        h.slots[0] = ItemStack::new(BLOCK_STONE, 1);
        h.tick(pos, &mut map);
        assert_eq!(chest_stack(&map, east, 0).count, 1);
        assert_eq!(chest_stack(&map, west, 0).count, 0);
    }

    /// `facing` et `enabled` sont relus sur l'état de bloc du monde
    /// (`HopperBlock`), le cooldown continue de décroître quand désactivé.
    #[test]
    fn world_state_supplies_facing_and_enabled() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::world::block::{default_state, state_with};
        use crate::world::chunk::Chunk;
        use crate::world::world::World;
        use std::sync::{Arc, Mutex};

        let pos = (8, 64, 8);
        let north = (8, 64, 7);
        let mut w = World::with_seed(1);
        w
            .chunks
            .insert((0, 0), Arc::new(Mutex::new(Chunk::new(0, 0))));
        let hopper_id = crate::minecraft_data::id_by_name("hopper").expect("hopper");
        let state = state_with(hopper_id, &[("facing", "north"), ("enabled", "true")]).unwrap();
        w.set_state_world(pos.0, pos.1, pos.2, state);
        let mut map = world(vec![(north, chest(&[], false))]);
        let mut h = HopperState::default();
        h.slots[0] = ItemStack::new(BLOCK_STONE, 1);
        h.tick_with_world(pos, &mut map, Some(&mut w));
        assert_eq!(h.facing, Direction::North);
        assert_eq!(chest_stack(&map, north, 0).count, 1);

        // `enabled=false` : aucun transfert, cooldown décrémenté.
        let disabled = state_with(hopper_id, &[("facing", "north"), ("enabled", "false")]).unwrap();
        w.set_state_world(pos.0, pos.1, pos.2, disabled);
        let mut h = HopperState::default();
        h.slots[0] = ItemStack::new(BLOCK_STONE, 1);
        h.cooldown = 3;
        if let Some(BlockEntity::Chest(c)) = map.get_mut(&north) {
            c.slots[0] = ItemStack::EMPTY;
        }
        h.tick_with_world(pos, &mut map, Some(&mut w));
        assert!(h.powered);
        assert_eq!(h.slots[0].count, 1);
        assert_eq!(h.cooldown, 2);
        let _ = default_state(hopper_id);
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

    /// `HopperBlockEntity.suckInItems` : sans conteneur au-dessus, le hopper
    /// aspire les `ItemEntity` dont l'AABB intersecte `Hopper.SUCK` (bloc
    /// au-dessus + partie haute du bloc), en conservant les métadonnées.
    #[test]
    fn sucks_item_entities_in_suck_shape() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::entity::ItemEntity;
        use crate::minecraft_data::ItemMeta;

        let pos = (0, 64, 0);
        let mut map = PosMap::default();
        let item_id = crate::minecraft_data::item_id_u16("diamond").expect("diamond");
        let mut rng = 7u32;
        let mut item = ItemEntity::spawn_item(item_id, item_id, 2, 0, 65, 0, &mut rng);
        item.position = cgmath::Vector3::new(0.5, 65.0, 0.5);
        item.meta = Some(ItemMeta {
            custom_name: Some("Étoile".to_string()),
            ..ItemMeta::default()
        });
        // Un item trop haut (y=67) reste au sol.
        let mut far = ItemEntity::spawn_item(item_id, item_id, 1, 0, 67, 0, &mut rng);
        far.position = cgmath::Vector3::new(0.5, 67.0, 0.5);
        let mut items = vec![item, far];

        let mut h = HopperState::default();
        h.tick_with_world_items(pos, &mut map, None, Some(&mut items));
        assert_eq!(items.len(), 1, "l'item hors forme SUCK reste");
        assert_eq!(items[0].count, 1);
        assert_eq!(h.slots[0].id, item_id);
        assert_eq!(h.slots[0].count, 2);
        assert_eq!(
            super::super::item_meta_at(pos, 0).and_then(|m| m.custom_name.clone()),
            Some("Étoile".to_string())
        );
        assert_eq!(h.cooldown, HOPPER_MOVE_SPEED);

        super::super::clear_item_meta(pos);
    }

    /// `HopperBlockEntity.getContainerAt` branche entité : un hopper de bloc
    /// aspire depuis un wagonnet-conteneur (coffre/entonnoir/fourneau) placé
    /// au-dessus, mais le block entity conteneur garde la priorité.
    #[test]
    fn sucks_from_container_minecart_above() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::world::vehicle::{Minecart, MinecartKind};
        let pos = (0, 64, 0);
        let mut map = PosMap::default();
        let mut cart = Minecart::new(MinecartKind::Chest, cgmath::Vector3::new(0.5, 65.0, 0.5));
        cart.inventory[2] = ItemStack::new(BLOCK_STONE, 3);
        let mut carts = vec![cart];
        let mut h = HopperState::default();
        h.tick_with_world_items_carts(pos, &mut map, None, None, Some(&mut carts));
        assert_eq!(h.slots[0], ItemStack::new(BLOCK_STONE, 1));
        assert_eq!(carts[0].inventory[2].count, 2, "un exemplaire prélevé");
        assert_eq!(h.cooldown, HOPPER_MOVE_SPEED);

        // Hors du cube au-dessus (x trop loin) : rien.
        let mut cart = Minecart::new(MinecartKind::Chest, cgmath::Vector3::new(2.5, 65.0, 0.5));
        cart.inventory[0] = ItemStack::new(BLOCK_STONE, 5);
        let mut carts = vec![cart];
        let mut h = HopperState::default();
        h.tick_with_world_items_carts(pos, &mut map, None, None, Some(&mut carts));
        assert!(h.slots[0].is_empty());
        assert_eq!(carts[0].inventory[0].count, 5);

        // Wagonnet fourneau (3 slots) accepté aussi.
        let mut cart = Minecart::new(MinecartKind::Furnace, cgmath::Vector3::new(0.5, 65.0, 0.5));
        cart.inventory[1] = ItemStack::new(BLOCK_STONE, 2);
        let mut carts = vec![cart];
        let mut h = HopperState::default();
        h.tick_with_world_items_carts(pos, &mut map, None, None, Some(&mut carts));
        assert_eq!(h.slots[0], ItemStack::new(BLOCK_STONE, 1));

        // Un block entity conteneur au-dessus (coffre) reste prioritaire.
        let above = (0, 65, 0);
        let mut map = world(vec![(above, chest(&[(
            0,
            ItemStack::new(BLOCK_IRON_ORE, 2),
        )], false))]);
        let mut cart = Minecart::new(MinecartKind::Chest, cgmath::Vector3::new(0.5, 65.0, 0.5));
        cart.inventory[0] = ItemStack::new(BLOCK_STONE, 4);
        let mut carts = vec![cart];
        let mut h = HopperState::default();
        h.tick_with_world_items_carts(pos, &mut map, None, None, Some(&mut carts));
        assert_eq!(h.slots[0], ItemStack::new(BLOCK_IRON_ORE, 1));
        assert_eq!(carts[0].inventory[0].count, 4, "wagonnet non touché");
    }

    /// Un block entity **non conteneur** au-dessus (panneau, générateur…) ne
    /// bloque pas l'aspiration : `getContainerAt` renvoie `null` et
    /// `suckInItems` retombe sur les `ItemEntity` de `Hopper.SUCK`.
    #[test]
    fn non_container_block_entity_above_falls_back_to_items() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::entity::ItemEntity;
        let pos = (0, 64, 0);
        let above = (0, 65, 0);
        let mut map = world(vec![(above, BlockEntity::EnchantingTable(Default::default()))]);
        let mut rng = 3u32;
        let item_id = crate::minecraft_data::item_id_u16("coal").expect("coal");
        let mut item = ItemEntity::spawn_item(item_id, item_id, 1, 0, 65, 0, &mut rng);
        item.position = cgmath::Vector3::new(0.5, 65.0, 0.5);
        let mut items = vec![item];
        let mut h = HopperState::default();
        h.tick_with_world_items(pos, &mut map, None, Some(&mut items));
        assert!(items.is_empty(), "item aspiré malgré le block entity non conteneur");
        assert_eq!(h.slots[0].id, item_id);
        assert_eq!(h.slots[0].count, 1);
    }

    /// Un item posé dans la forme SUCK est aspiré par `entityInside` même si
    /// un conteneur (vide) se trouve au-dessus : `suckInItems` échoue sur la
    /// branche conteneur, puis `entityInside` verse l'item dans le hopper et
    /// pose le cooldown de 8 ticks (`tryMoveItems`).
    #[test]
    fn entity_inside_sucks_item_with_container_above() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::entity::ItemEntity;

        let pos = (0, 64, 0);
        let above = (0, 65, 0);
        let mut map = world(vec![(above, chest(&[], false))]);
        let mut rng = 3u32;
        let item_id = crate::minecraft_data::item_id_u16("coal").expect("coal");
        let mut item = ItemEntity::spawn_item(item_id, item_id, 1, 0, 65, 0, &mut rng);
        item.position = cgmath::Vector3::new(0.5, 65.0, 0.5);
        let mut items = vec![item];
        let mut h = HopperState::default();
        h.tick_with_world_items(pos, &mut map, None, Some(&mut items));
        assert!(items.is_empty(), "item aspiré par entityInside");
        assert_eq!(h.slots[0].id, item_id);
        assert_eq!(h.slots[0].count, 1);
        assert_eq!(h.cooldown, HOPPER_MOVE_SPEED);
    }

    /// La forme SUCK est l'union exacte des deux boîtes (`INSIDE` et `ABOVE`) :
    /// un item dans le coin de la boîte englobante (`y` dans 11/16..1, `x`
    /// hors 2/16..14/16) n'intersecte pas la forme et n'est pas aspiré.
    #[test]
    fn suck_shape_exacte_et_coin_hors_forme() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::entity::ItemEntity;

        let pos = (0, 64, 0);
        let mut map = PosMap::default();
        let mut rng = 5u32;
        let item_id = crate::minecraft_data::item_id_u16("coal").expect("coal");
        // Item large de 0.25 centré en x=0.0 (x ∈ -0.125..0.125) : il touche le
        // bord de la boîte INSIDE (x ≥ 0.125) seulement à la limite, donc pas
        // d'intersection de volume ; idem z.
        let mut item = ItemEntity::spawn_item(item_id, item_id, 1, 0, 64, 0, &mut rng);
        item.position = cgmath::Vector3::new(-0.02, 64.7, 0.5);
        let mut items = vec![item];
        let mut h = HopperState::default();
        h.tick_with_world_items(pos, &mut map, None, Some(&mut items));
        assert_eq!(items.len(), 1, "coin hors forme SUCK non aspiré");
        assert!(h.is_empty());
        assert_eq!(h.cooldown, 0);

        // Dans la boîte INSIDE (x=0.5, y=0.75) : aspiré.
        let mut item = ItemEntity::spawn_item(item_id, item_id, 1, 0, 64, 0, &mut rng);
        item.position = cgmath::Vector3::new(0.5, 64.7, 0.5);
        let mut items = vec![item];
        h.tick_with_world_items(pos, &mut map, None, Some(&mut items));
        assert!(items.is_empty());
        assert_eq!(h.slots[0].count, 1);
    }

    /// `MinecartHopper.suckInItems` avec monde : un double coffre au-dessus
    /// est résolu par la clé canonique du couple, même quand le wagonnet se
    /// trouve sous la moitié est (non canonique).
    #[test]
    fn minecart_hopper_resolves_double_chest_partner() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::world::vehicle::{Minecart, MinecartKind};
        use crate::world::world::World;
        use cgmath::Vector3;

        let mut w = World::new();
        w.get_or_create_chunk(-1, 0);
        w.get_or_create_chunk(0, 0);
        let chest_id = crate::world::block_entity::chest::chest_block_id();
        w.set_block_world(-1, 65, 0, chest_id);
        w.set_block_world(0, 65, 0, chest_id);
        // État double stocké à la clé canonique (-1) : item dans la moitié est
        // (slot 27 + 3).
        let mut state = crate::world::block_entity::ChestState::double();
        state.slots[30] = ItemStack::new(BLOCK_IRON_ORE, 2);
        crate::world::block_entity::store_chest((-1, 65, 0), Some((0, 65, 0)), state);
        let mut cart = Minecart::new(MinecartKind::Hopper, Vector3::new(0.5, 64.0, 0.5));
        let mut items = Vec::new();
        assert!(hopper_minecart_suck_with_world(&mut cart, &mut items, Some(&w)));
        assert_eq!(cart.inventory[0], ItemStack::new(BLOCK_IRON_ORE, 1));
        let after = crate::world::block_entity::take_chest((0, 65, 0), Some((-1, 65, 0)));
        assert_eq!(after.slots[30].count, 1, "un seul exemplaire prélevé");
        crate::world::block_entity::clear_registry();
    }

    /// `MinecartHopper.suckInItems` : pile d'`ItemEntity` absorbée dans les
    /// 5 slots, métadonnées conservées ; inerte si `enabled == false`.
    #[test]
    fn minecart_hopper_sucks_item_entities() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::entity::ItemEntity;
        use crate::minecraft_data::ItemMeta;
        use crate::world::vehicle::{Minecart, MinecartKind};
        use cgmath::Vector3;

        let mut cart = Minecart::new(MinecartKind::Hopper, Vector3::new(0.5, 64.0, 0.5));
        let item_id = crate::minecraft_data::item_id_u16("diamond").expect("diamond");
        let mut rng = 11u32;
        let mut item = ItemEntity::spawn_item(item_id, item_id, 3, 0, 64, 0, &mut rng);
        item.position = Vector3::new(0.6, 64.1, 0.4);
        item.meta = Some(ItemMeta {
            custom_name: Some("Sac".to_string()),
            ..ItemMeta::default()
        });
        let mut items = vec![item];
        assert!(hopper_minecart_suck(&mut cart, &mut items));
        assert!(items.is_empty(), "pile entièrement absorbée");
        assert_eq!(cart.inventory[0].id, item_id);
        assert_eq!(cart.inventory[0].count, 3);
        assert_eq!(
            cart.inventory_meta[0].as_ref().and_then(|m| m.custom_name.clone()),
            Some("Sac".to_string())
        );

        // Un item trop loin n'est pas aspiré.
        let mut far = ItemEntity::spawn_item(item_id, item_id, 1, 0, 64, 0, &mut rng);
        far.position = Vector3::new(2.0, 64.1, 0.5);
        let mut items = vec![far];
        let mut cart = Minecart::new(MinecartKind::Hopper, Vector3::new(0.5, 64.0, 0.5));
        assert!(!hopper_minecart_suck(&mut cart, &mut items));
        assert_eq!(items.len(), 1);

        // Désactivé (rail activateur alimenté) : aucune aspiration.
        cart.enabled = false;
        let mut near = ItemEntity::spawn_item(item_id, item_id, 1, 0, 64, 0, &mut rng);
        near.position = Vector3::new(0.6, 64.1, 0.4);
        let mut items = vec![near];
        assert!(!hopper_minecart_suck(&mut cart, &mut items));
        assert_eq!(items.len(), 1);
    }

    /// `MinecartHopper.suckInItems` : un exemplaire par tick depuis le
    /// conteneur de bloc au-dessus (`getSourceContainer`).
    #[test]
    fn minecart_hopper_sucks_from_container_above() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::world::vehicle::{Minecart, MinecartKind};
        use cgmath::Vector3;

        let _guard = super::super::test_lock();
        let pos = (700, 64, 700);
        let above = (700, 65, 700);
        crate::container::clear_block_entity_meta(above);
        let mut chest = super::super::ChestState::single();
        chest.slots[0] = ItemStack::new(BLOCK_STONE, 2);
        super::super::store(above, BlockEntity::Chest(chest));
        crate::container::store_block_entity_meta(above, vec![Some(crate::minecraft_data::ItemMeta {
            custom_name: Some("Coffre".to_string()),
            ..crate::minecraft_data::ItemMeta::default()
        })]);

        let mut cart = Minecart::new(MinecartKind::Hopper, Vector3::new(700.5, 64.0, 700.5));
        let mut items = Vec::new();
        assert!(hopper_minecart_suck(&mut cart, &mut items));
        assert_eq!(cart.inventory[0], ItemStack::new(BLOCK_STONE, 1));
        assert_eq!(
            cart.inventory_meta[0].as_ref().and_then(|m| m.custom_name.clone()),
            Some("Coffre".to_string())
        );
        match super::super::get(above) {
            Some(BlockEntity::Chest(c)) => assert_eq!(c.slots[0].count, 1),
            _ => panic!("coffre attendu"),
        }
        // Deuxième tick : le second exemplaire est aspiré.
        assert!(hopper_minecart_suck(&mut cart, &mut items));
        assert_eq!(cart.inventory[0], ItemStack::new(BLOCK_STONE, 2));
        match super::super::take(above) {
            Some(BlockEntity::Chest(c)) => assert!(c.slots[0].is_empty()),
            _ => panic!("coffre attendu"),
        }
        crate::container::clear_block_entity_meta(above);
        let _ = pos;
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

        // Hopper latéral (facing=east vers le fourneau à l'est) : la pierre
        // est refusée (pas un carburant), les planches sont acceptées dans
        // le slot carburant.
        let mut map = world(vec![(fpos, BlockEntity::Furnace(FurnaceState::default()))]);
        let mut h = HopperState::default();
        h.facing = Direction::East;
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
    /// Alambic ↔ hopper : faces Vanilla (`getSlotsForFace`), conversions
    /// fioles ↔ piles avec tag `Potion`, ingrédient non aspiré par le bas.
    #[test]
    fn hopper_pousse_et_aspire_l_alambic_avec_potion() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::container::brewing::{self, BrewedPotion, PotionForm, PotionKind, PotionVariant};
        use crate::world::chunk::Chunk;
        use crate::world::world::World;
        use std::sync::{Arc, Mutex};

        let pos = (2, 64, 2);
        let stand = (2, 63, 2);
        let side_pos = (1, 63, 2);
        let below_pos = (2, 62, 2);
        brewing::clear_state(stand);
        let mut world = World::with_seed(7);
        world
            .chunks
            .insert((0, 0), Arc::new(Mutex::new(Chunk::new(0, 0))));
        let stand_id = crate::minecraft_data::id_by_name("brewing_stand").expect("brewing_stand");
        world.set_block_world(stand.0, stand.1, stand.2, stand_id);
        let mut map: PosMap<BlockEntity> = PosMap::default();
        let item_id = |name: &str| crate::minecraft_data::item_id_u16(name).expect(name);

        // Dessus → uniquement l'ingrédient (slot 3) : la verrue nether passe.
        let wart = item_id("nether_wart");
        let mut top = HopperState::default();
        top.slots[0] = ItemStack::new_item(wart, 2);
        top.tick_with_world(pos, &mut map, Some(&mut world));
        let st = brewing::state_at(stand).expect("état alambic");
        assert_eq!(st.ingredient, ItemStack::new_item(wart, 1));
        assert_eq!(top.slots[0].count, 1);

        // Dessus → une potion est refusée (pas d'ingrédient).
        let potion_id = item_id("potion");
        crate::world::block_entity::clear_item_meta_slot(pos, 0);
        top.cooldown = 0;
        top.slots[0] = ItemStack::new_item(potion_id, 1);
        let mut meta = ItemMeta::default();
        meta.potion = Some("minecraft:swiftness".to_string());
        crate::container::store_block_entity_meta(pos, vec![Some(meta.clone())]);
        top.tick_with_world(pos, &mut map, Some(&mut world));
        assert_eq!(top.slots[0], ItemStack::new_item(potion_id, 1));
        assert!(brewing::state_at(stand).unwrap().bottle(0).is_none());

        // Côté → fiole 0 accepte la potion avec son tag `Potion`.
        crate::world::block_entity::clear_item_meta_slot(pos, 0);
        let mut side = HopperState::default();
        side.facing = Direction::East;
        side.slots[0] = ItemStack::new_item(potion_id, 1);
        let mut long_meta = ItemMeta::default();
        long_meta.potion = Some("minecraft:long_swiftness".to_string());
        crate::container::store_block_entity_meta(side_pos, vec![Some(long_meta)]);
        side.tick_with_world(side_pos, &mut map, Some(&mut world));
        assert!(side.slots[0].is_empty());
        assert_eq!(
            brewing::state_at(stand).unwrap().bottle(0),
            Some(BrewedPotion {
                kind: PotionKind::Swiftness,
                variant: PotionVariant::Long,
                form: PotionForm::Drink,
            })
        );
        crate::world::block_entity::clear_item_meta_slot(side_pos, 0);

        // Côté → carburant dans le slot 4.
        let blaze = item_id("blaze_powder");
        let mut fuel_hopper = HopperState::default();
        fuel_hopper.facing = Direction::East;
        fuel_hopper.slots[0] = ItemStack::new_item(blaze, 2);
        fuel_hopper.tick_with_world(side_pos, &mut map, Some(&mut world));
        assert_eq!(brewing::state_at(stand).unwrap().fuel, ItemStack::new_item(blaze, 1));

        // Dessous → aspiration fiole 0 avec métadonnée, ingrédient bloqué.
        let mut bottom = HopperState::default();
        bottom.tick_with_world(below_pos, &mut map, Some(&mut world));
        assert_eq!(bottom.slots[0], ItemStack::new_item(potion_id, 1));
        let hopper_meta = crate::container::block_entity_meta_at(below_pos)
            .and_then(|m| m.into_iter().next().flatten())
            .and_then(|m| m.potion);
        assert_eq!(hopper_meta.as_deref(), Some("minecraft:long_swiftness"));
        let st = brewing::state_at(stand).unwrap();
        assert!(st.bottle(0).is_none());
        assert_eq!(st.ingredient, ItemStack::new_item(wart, 1));
        bottom.cooldown = 0;
        bottom.tick_with_world(below_pos, &mut map, Some(&mut world));
        assert!(bottom.slots[1].is_empty(), "ingrédient non aspiré par le bas");
        assert_eq!(brewing::state_at(stand).unwrap().ingredient, ItemStack::new_item(wart, 1));

        brewing::clear_state(stand);
        crate::world::block_entity::clear_item_meta(pos);
        crate::world::block_entity::clear_item_meta(side_pos);
        crate::world::block_entity::clear_item_meta(below_pos);
    }

    /// Wagonnet-entonnoir sous un alambic : prélève la fiole et son tag
    /// `Potion` ; un ingrédient n'est pas prélevé (slot 3 = bouteille vide).
    #[test]
    fn wagonnet_entonnoir_aspire_l_alambic() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::container::brewing::{self, BrewedPotion, PotionForm, PotionKind, PotionVariant};
        use crate::world::chunk::Chunk;
        use crate::world::vehicle::{Minecart, MinecartKind};
        use crate::world::world::World;
        use cgmath::Vector3;
        use std::sync::{Arc, Mutex};

        let stand = (2, 63, 2);
        brewing::clear_state(stand);
        let mut world = World::with_seed(8);
        world
            .chunks
            .insert((0, 0), Arc::new(Mutex::new(Chunk::new(0, 0))));
        let stand_id = crate::minecraft_data::id_by_name("brewing_stand").expect("brewing_stand");
        world.set_block_world(stand.0, stand.1, stand.2, stand_id);
        let mut st = brewing::BrewingState::new();
        st.set_bottle(
            0,
            Some(BrewedPotion {
                kind: PotionKind::Swiftness,
                variant: PotionVariant::Strong,
                form: PotionForm::Drink,
            }),
        );
        let wart = crate::minecraft_data::item_id_u16("nether_wart").unwrap();
        st.set_ingredient(ItemStack::new_item(wart, 1));
        brewing::store_state(stand, st);

        let mut cart = Minecart::new(MinecartKind::Hopper, Vector3::new(2.5, 62.0, 2.5));
        let mut items = Vec::new();
        assert!(hopper_minecart_suck_with_world(&mut cart, &mut items, Some(&world)));
        let potion_id = crate::minecraft_data::item_id_u16("potion").unwrap();
        assert_eq!(cart.inventory[0], ItemStack::new_item(potion_id, 1));
        assert_eq!(
            cart.inventory_meta[0]
                .as_ref()
                .and_then(|m| m.potion.as_deref()),
            Some("minecraft:strong_swiftness")
        );
        let st = brewing::state_at(stand).unwrap();
        assert!(st.bottle(0).is_none());
        assert_eq!(st.ingredient, ItemStack::new_item(wart, 1));

        // Plus rien d'aspirable (ingrédient bloqué) : l'ingrédient reste.
        let mut cart2 = Minecart::new(MinecartKind::Hopper, Vector3::new(2.5, 62.0, 2.5));
        assert!(!hopper_minecart_suck_with_world(&mut cart2, &mut items, Some(&world)));
        assert_eq!(brewing::state_at(stand).unwrap().ingredient, ItemStack::new_item(wart, 1));
        brewing::clear_state(stand);
    }

}
