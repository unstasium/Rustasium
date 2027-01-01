// world/block_entity/shulker_box.rs - Boîtes de shulker
// (`ShulkerBoxBlock` / `ShulkerBoxBlockEntity` / `ShulkerBoxMenu`, Minecraft
// 1.20.1).
//
// Portage :
//   · 17 variantes (`shulker_box` + 16 couleurs `*_shulker_box`) : toutes
//     partagent le type de block entity Java `minecraft:shulker_box` et les
//     **27 slots** (`ShulkerBoxBlockEntity.CONTAINER_SIZE`) ;
//   · `RandomizableContainerBlockEntity` : table de butin optionnelle
//     (`loot_table`, index stable `minecraft_data::loot`), tirée paresseusement
//     à la première ouverture/au premier accès puis effacée (`unpack_loot`),
//     comme les coffres et tonneaux ;
//   · état d'animation serveur (`AnimationStatus` CLOSED/OPENING/OPENED/
//     CLOSING, `progress`/`progressOld`, `openCount`) : `tick` reproduit
//     `ShulkerBoxBlockEntity.updateAnimation` (pas 0.1/tick, 10 ticks pour
//     ouvrir/fermer). Le rendu BER (`ShulkerBoxRenderer`) est branché dans
//     `app/frame.rs` : couleur du bloc, `facing` six directions et
//     interpolation `progressOld`→`progress` dans `render/block_entity.rs` ;
//   · `ShulkerBoxSlot.mayPlace` = `Item.canFitInsideContainerItems()` :
//     aucune boîte de shulker ne peut être rangée dans une boîte de shulker
//     (`can_fit_inside_container`) ; les hoppers appliquent la même règle
//     (`WorldlyContainer.canPlaceItemThroughFace`) ;
//   · sortie analogique : `AbstractContainerMenu.getRedstoneSignalFromContainer`
//     sur les 27 slots, via `block_entity::container_signal_at` ;
//   · casse : `ShulkerBoxBlock.getDrops` (`set_contents`) et
//     `ShulkerBoxBlock.playerWillDestroy` (créatif non vide) déposent **l'item
//     boîte de shulker avec son contenu** dans `BlockEntityTag.Items`, jamais
//     le contenu séparément. Aucune condition Silk Touch en 1.20.1 : la boîte
//     et son contenu tombent toujours ensemble. `App::drop_contents` construit
//     cet item avec `item_meta_from_state` ; le block entity est vidé/oublié ;
//   · pose : `ShulkerBoxBlock.getStateForPlacement` oriente `facing` sur la
//     **face cliquée** (les 6 directions, `placement_state`), et
//     `BlockItem.updateCustomBlockEntityTag` / `setPlacedBy` restaurent
//     `BlockEntityTag.Items` et le nom personnalisé (`apply_item_meta_to_state`) ;
//   · `ShulkerBoxBlock.use` / `canOpen` : refuse d'ouvrir une boîte fermée si
//     la zone balayée par le couvercle (`Shulker.getProgressDeltaAabb` entre
//     progressions 0 et 0.5) intersecte une forme de collision de bloc ; une
//     boîte déjà en cours d'ouverture/fermeture (`animationStatus != CLOSED`)
//     reste ouvrable (`App::open_shulker_box` vérifie `can_open`) ;
//   · `updateAnimation` : chaque tick `OPENING` pousse les entités dont
//     l'AABB intersecte `Shulker.getProgressDeltaAabb(facing, progressOld,
//     progress)` de `(taille + 0.01)` le long de `facing`
//     (`moveCollidedEntities`, via `CollisionPush` + balayage de collision) ;
//     l'arrivée sur `OPENED`/`CLOSED` rejoue `doNeighborUpdates`
//     (`updateNeighbourShapes` des 6 voisins) ;
//   · block entity : kind persisté `"shulker_box"` dans `block_entities.json`
//     (slots + métadonnées latérales comme coffre/tonneau + `loot_table` +
//     `custom_name` + `lock_key`) ; NBT Java `minecraft:shulker_box` dans
//     `java_block_entities` / `java_import` et les templates de structure ;
//   · `BaseContainerBlockEntity.lockKey` (`net.minecraft.world.LockCode`) :
//     `LockCode` (`key: String`, `Lock` en NBT, absent/`""` = `NO_LOCK`) et
//     `BaseContainerBlockEntity.canUnlock` porté par [`LockCode::unlocks_with`]
//     / [`ShulkerBoxState::can_open_with`] (`canOpen` cadenas : spectateur
//     toujours autorisé, sinon la main doit porter un item renommé dont le nom
//     d'affichage est exactement la clé) ;
//   · comparateur, hopper, distributeur : hopper autorisé (sauf boîte de
//     shulker en entrée), distributeur `ShulkerBoxDispenseBehavior` (pose
//     devant, `facing` horizontal si la case sous la cible est vide sinon
//     `up`, contenu de l'item restauré).
//
// Écarts documentés :
//   · poussée du couvercle : appliquée au joueur, aux items, mobs, armor
//     stands, orbes d'XP, projectiles, blocs tombants, bateaux et wagonnets ;
//     les cadres/tableaux (`HangingEntity.move` tue et lâche l'entité) et les
//     entités de boss ne sont pas retirés par la poussée ;
//   · piston : bloc non poussable (déjà dans `redstone::registry` via
//     `is_block_entity_name`) ;
//   · explosion : une boîte détruite passe par la table `blocks/shulker_box`
//     enrichie de `set_contents` (`BlockEntityTag.Items` + nom) et son état est
//     retiré comme les autres block entities ; la boîte ouverte dans une
//     fenêtre non repliée dans le registre garde l'écart général des fenêtres
//     ouvertes lors d'une destruction hors casse joueur ;
//   · cadenas : `BaseContainerBlockEntity.lockKey` (`net.minecraft.world.
//     LockCode`) est porté par `ShulkerBoxState.lock` et ouvert par
//     `App::open_shulker_box` (`can_unlock_at` → `LockCode::unlocks_with`) :
//     refusé sans menu si la clé ne correspond pas au nom personnalisé de
//     l'item en main (spectateur toujours autorisé). Le verrou survit à la
//     sauvegarde native (`extra.lock_key`), aux templates et à l'export Java
//     (`Lock`). Les autres conteneurs utilisent la même table latérale
//     `lock_codes` de `world::block_entity` ; le `BlockEntityTag.Lock` d'un
//     item boîte de shulker est transporté par `ItemMeta::lock`
//     (`item_meta_from_state` à la casse, `apply_item_meta_to_state` à la pose).

use std::sync::{Mutex, OnceLock};

use cgmath::{Point3, Vector3};

use crate::inventory::ItemStack;
use crate::minecraft_data::{BlockEntityItem, ItemMeta};

use super::Pos;

/// Slots d'une boîte de shulker (`ShulkerBoxBlockEntity.CONTAINER_SIZE`).
pub const SHULKER_BOX_SLOTS: usize = 27;

/// `net.minecraft.world.LockCode` (1.20.1) : cadenas d'un conteneur
/// (`BaseContainerBlockEntity.lockKey`), tag NBT `Lock` (chaîne).
///
/// `NO_LOCK` = clé vide. [`LockCode::unlocks_with`] reproduit exactement
/// `LockCode.unlocksWith(ItemStack)` : clé vide → toujours vrai ; sinon l'item
/// doit être non vide, avoir un nom personnalisé (`hasCustomHoverName`) et
/// `getHoverName().getString()` égal à la clé (`item_name` = nom personnalisé
/// de la pile en main, `None` si la pile est vide ou sans nom).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LockCode {
    /// Clé (`LockCode.key`) ; vide = `NO_LOCK`.
    pub key: String,
}

impl LockCode {
    /// `LockCode.NO_LOCK` (`""`).
    pub fn no_lock() -> Self {
        Self { key: String::new() }
    }

    /// `new LockCode(key)`.
    pub fn new(key: impl Into<String>) -> Self {
        Self { key: key.into() }
    }

    /// Vrai si une clé non vide verrouille le conteneur.
    pub fn is_locked(&self) -> bool {
        !self.key.is_empty()
    }

    /// `LockCode.unlocksWith(ItemStack)` : `item_custom_name` est
    /// `Some(hover_name_string)` pour une pile non vide et renommée
    /// (`ItemStack.hasCustomHoverName() && getHoverName().getString()`), `None`
    /// sinon.
    pub fn unlocks_with(&self, item_custom_name: Option<&str>) -> bool {
        if self.key.is_empty() {
            true
        } else {
            item_custom_name.is_some_and(|name| name == self.key)
        }
    }

    /// `LockCode.addToTag(CompoundTag)` : n'écrit `Lock` que si la clé est non
    /// vide.
    pub fn add_to_anvil(&self, tag: &mut mc_anvil::nbt::Tag) {
        if !self.key.is_empty() {
            tag.set(
                "Lock",
                mc_anvil::nbt::Tag::String(self.key.clone()),
            );
        }
    }

    /// `LockCode.fromTag(CompoundTag)` : `Lock` chaîne (type 8) sinon
    /// `NO_LOCK` (une autre étiquette est ignorée).
    pub fn from_anvil(tag: &mc_anvil::nbt::Tag) -> Self {
        match tag.get("Lock") {
            Some(mc_anvil::nbt::Tag::String(key)) => Self::new(key.clone()),
            _ => Self::no_lock(),
        }
    }
}

/// Les 17 variantes Vanilla (ordre `DyeColor` : base/null puis les 16
/// couleurs ; `light_blue`/`light_gray` avant `cyan`).
pub const SHULKER_BOX_NAMES: [&str; 17] = [
    "shulker_box",
    "white_shulker_box",
    "orange_shulker_box",
    "magenta_shulker_box",
    "light_blue_shulker_box",
    "yellow_shulker_box",
    "lime_shulker_box",
    "pink_shulker_box",
    "gray_shulker_box",
    "light_gray_shulker_box",
    "cyan_shulker_box",
    "purple_shulker_box",
    "blue_shulker_box",
    "brown_shulker_box",
    "green_shulker_box",
    "red_shulker_box",
    "black_shulker_box",
];

/// Vrai si l'id de bloc est une des 17 boîtes de shulker.
pub fn is_shulker_box_block(id: u16) -> bool {
    id != 0 && SHULKER_BOX_NAMES.contains(&crate::minecraft_data::block_name(id))
}

/// Id Prismarine de `minecraft:shulker_box` (variante non colorée).
pub fn shulker_box_block_id() -> Option<u16> {
    crate::minecraft_data::id_by_name("shulker_box")
}

/// `ItemStack` → id de bloc de boîte de shulker (`None` si ce n'est pas une
/// boîte de shulker). Gère les piles de bloc et les items qui posent un bloc.
pub fn shulker_box_block_of_stack(stack: ItemStack) -> Option<u16> {
    if stack.is_empty() {
        return None;
    }
    let block = if stack.item {
        crate::minecraft_data::item_block_of(stack.id)
    } else {
        Some(stack.id)
    }?;
    is_shulker_box_block(block).then_some(block)
}

/// `ItemStack.canFitInsideContainerItems()` pour une boîte de shulker
/// (`BlockItem.canFitInsideContainerItems` : faux pour `ShulkerBoxBlock`).
/// Appliqué par `ShulkerBoxSlot.mayPlace` et par les hoppers.
pub fn can_fit_inside_container(stack: ItemStack) -> bool {
    shulker_box_block_of_stack(stack).is_none()
}

/// Vecteur unitaire d'une direction `facing` (`Direction.getStepX/Y/Z`).
fn facing_step(facing: &str) -> (f32, f32, f32) {
    match facing {
        "down" => (0.0, -1.0, 0.0),
        "north" => (0.0, 0.0, -1.0),
        "south" => (0.0, 0.0, 1.0),
        "west" => (-1.0, 0.0, 0.0),
        "east" => (1.0, 0.0, 0.0),
        _ => (0.0, 1.0, 0.0),
    }
}

/// `Shulker.getProgressDeltaAabb(direction, progressOld, progress)` en
/// coordonnées locales du bloc : cube unité `[0,1]^3` étendu vers la
/// direction d'ouverture jusqu'à `max(progressOld, progress)`, puis contracté
/// de `1 + min(progressOld, progress)` côté opposé.
pub fn progress_delta_aabb(
    facing: &str,
    progress_old: f32,
    progress: f32,
) -> crate::physics::collision::Aabb {
    let (sx, sy, sz) = facing_step(facing);
    let d0 = progress_old.max(progress);
    let d1 = progress_old.min(progress);
    let mut aabb = crate::physics::collision::Aabb {
        min: Point3::new(0.0, 0.0, 0.0),
        max: Point3::new(1.0, 1.0, 1.0),
    };
    aabb = aabb.expand_towards(sx * d0, sy * d0, sz * d0);
    let cx = -sx * (1.0 + d1);
    let cy = -sy * (1.0 + d1);
    let cz = -sz * (1.0 + d1);
    if cx < 0.0 {
        aabb.min.x -= cx;
    } else if cx > 0.0 {
        aabb.max.x -= cx;
    }
    if cy < 0.0 {
        aabb.min.y -= cy;
    } else if cy > 0.0 {
        aabb.max.y -= cy;
    }
    if cz < 0.0 {
        aabb.min.z -= cz;
    } else if cz > 0.0 {
        aabb.max.z -= cz;
    }
    aabb
}

/// Poussée d'une boîte en cours d'ouverture
/// (`ShulkerBoxBlockEntity.moveCollidedEntities`) : `region` est la zone
/// balayée par le couvercle ce tick (coordonnées monde) et `delta` le
/// déplacement imposé à chaque entité non-`IGNORE` qui l'intersecte
/// (`(taille de la zone + 0.01)` le long de `facing`).
#[derive(Debug, Clone, Copy)]
pub struct CollisionPush {
    pub region: crate::physics::collision::Aabb,
    pub delta: Vector3<f32>,
}

/// Construit la poussée du couvercle pour un tick d'ouverture.
pub fn move_collided_region(
    pos: Pos,
    facing: &str,
    progress_old: f32,
    progress: f32,
) -> CollisionPush {
    let local = progress_delta_aabb(facing, progress_old, progress);
    let (sx, sy, sz) = facing_step(facing);
    let delta = Vector3::new(
        (local.max.x - local.min.x + 0.01) * sx,
        (local.max.y - local.min.y + 0.01) * sy,
        (local.max.z - local.min.z + 0.01) * sz,
    );
    let region = crate::physics::collision::Aabb {
        min: Point3::new(
            pos.0 as f32 + local.min.x,
            pos.1 as f32 + local.min.y,
            pos.2 as f32 + local.min.z,
        ),
        max: Point3::new(
            pos.0 as f32 + local.max.x,
            pos.1 as f32 + local.max.y,
            pos.2 as f32 + local.max.z,
        ),
    };
    CollisionPush { region, delta }
}

/// `Entity.move(MoverType.SHULKER_BOX, delta)` : déplacement résolu contre les
/// collisions de blocs (et la bordure du monde), sans pas automatique.
pub fn sweep_push(
    world: &crate::world::world::World,
    aabb: &crate::physics::collision::Aabb,
    delta: Vector3<f32>,
) -> Vector3<f32> {
    crate::physics::collision::sweep_movement(world, aabb, delta)
}

fn collision_pushes() -> &'static Mutex<Vec<CollisionPush>> {
    static PUSHES: OnceLock<Mutex<Vec<CollisionPush>>> = OnceLock::new();
    PUSHES.get_or_init(|| Mutex::new(Vec::new()))
}

/// Met en file la poussée d'une boîte ouverte ce tick (appliquée par l'app
/// après le tick des block entities, quand elle voit les entités).
pub fn queue_collision_push(pos: Pos, facing: &str, progress_old: f32, progress: f32) {
    let push = move_collided_region(pos, facing, progress_old, progress);
    if let Ok(mut queue) = collision_pushes().lock() {
        queue.push(push);
    }
}

/// Vide la file de poussées et la retourne.
pub fn take_collision_pushes() -> Vec<CollisionPush> {
    collision_pushes()
        .lock()
        .map(|mut queue| std::mem::take(&mut *queue))
        .unwrap_or_default()
}

/// Vide la file de poussées (changement de monde / registre).
pub fn clear_collision_pushes() {
    if let Ok(mut queue) = collision_pushes().lock() {
        queue.clear();
    }
}

/// `ShulkerBoxBlockEntity.doNeighborUpdates` :
/// `state.updateNeighbourShapes(level, pos, 3)` — rejoue le hook de forme des
/// 6 voisins (les connexions et supports du moteur étant recalculés à la
/// volée, seuls les blocs à hook `block_neighbor_update` peuvent réagir).
pub fn do_neighbor_updates(
    world: &mut crate::world::world::World,
    pos: Pos,
) -> Vec<crate::world::world::ChunkKey> {
    let mut dirty = Vec::new();
    for (dx, dy, dz) in [
        (0, 0, -1),
        (0, 0, 1),
        (-1, 0, 0),
        (1, 0, 0),
        (0, -1, 0),
        (0, 1, 0),
    ] {
        for key in crate::world::block::block_neighbor_update(
            world,
            (pos.0 + dx, pos.1 + dy, pos.2 + dz),
        ) {
            if !dirty.contains(&key) {
                dirty.push(key);
            }
        }
    }
    dirty
}

/// `Level.noCollision(aabb)` pour une boîte : aucune forme de collision de
/// bloc n'intersecte `aabb`. Utilisé par `ShulkerBoxBlock.canOpen`.
fn no_collision(
    world: &crate::world::world::World,
    aabb: &crate::physics::collision::Aabb,
) -> bool {
    use cgmath::Point3;
    let (x0, x1) = (aabb.min.x.floor() as i32, aabb.max.x.floor() as i32);
    let (y0, y1) = (aabb.min.y.floor() as i32, aabb.max.y.floor() as i32);
    let (z0, z1) = (aabb.min.z.floor() as i32, aabb.max.z.floor() as i32);
    for x in x0..=x1 {
        for y in y0..=y1 {
            for z in z0..=z1 {
                for b in crate::physics::collision::block_collision_boxes_for_state_at(
                    world, x, y, z,
                ) {
                    let block = crate::physics::collision::Aabb {
                        min: Point3::new(x as f32 + b[0], y as f32 + b[1], z as f32 + b[2]),
                        max: Point3::new(x as f32 + b[3], y as f32 + b[4], z as f32 + b[5]),
                    };
                    if block.intersects(aabb) {
                        return false;
                    }
                }
            }
        }
    }
    true
}

/// `ShulkerBoxBlock.canOpen(state, level, pos, be)` : une boîte déjà en
/// mouvement reste ouvrable ; sinon la zone balayée par le couvercle entre
/// les progressions `0.0` et `0.5` (contractée de `1e-6`) doit être libre.
pub fn can_open_face(
    world: &crate::world::world::World,
    pos: Pos,
    facing: &str,
) -> bool {
    use cgmath::Point3;
    let local = progress_delta_aabb(facing, 0.0, 0.5);
    let eps = 1.0e-6f32;
    let region = crate::physics::collision::Aabb {
        min: Point3::new(
            pos.0 as f32 + local.min.x + eps,
            pos.1 as f32 + local.min.y + eps,
            pos.2 as f32 + local.min.z + eps,
        ),
        max: Point3::new(
            pos.0 as f32 + local.max.x - eps,
            pos.1 as f32 + local.max.y - eps,
            pos.2 as f32 + local.max.z - eps,
        ),
    };
    no_collision(world, &region)
}

/// Variante [`can_open_face`] lisant `facing` sur l'état du bloc et tenant
/// compte de l'état d'animation du block entity (`isClosed()`).
pub fn can_open(world: &crate::world::world::World, pos: Pos) -> bool {
    if matches!(
        super::get(pos),
        Some(super::BlockEntity::ShulkerBox(s)) if !s.is_closed()
    ) {
        return true;
    }
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let facing = crate::world::block::property(state, "facing").unwrap_or("up");
    can_open_face(world, pos, facing)
}

/// Statut d'animation du couvercle (`ShulkerBoxBlockEntity.AnimationStatus`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnimationStatus {
    Closed,
    Opening,
    Opened,
    Closing,
}

/// Effets d'un tick d'animation (`ShulkerBoxBlockEntity.updateAnimation`) :
/// `move_collided` lance `moveCollidedEntities` (statut `OPENING` avant le
/// tick, transition comprise) ; `neighbor_updates` lance `doNeighborUpdates`
/// à l'arrivée sur `OPENED` ou `CLOSED`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ShulkerTickEvents {
    pub move_collided: bool,
    pub neighbor_updates: bool,
}

/// État d'une boîte de shulker (`ShulkerBoxBlockEntity`).
#[derive(Debug, Clone, PartialEq)]
pub struct ShulkerBoxState {
    pub slots: [ItemStack; SHULKER_BOX_SLOTS],
    /// `RandomizableContainerBlockEntity.lootTable` : index stable de la
    /// table en attente (`minecraft_data::loot`), tirée à la première
    /// ouverture puis effacée ; `None` = boîte ordinaire.
    pub loot_table: Option<u16>,
    /// `RandomizableContainerBlockEntity.lootTableSeed` : graine du tirage
    /// (`0` = RNG du monde ; non nulle → RNG dérivé déterministe, comme
    /// `LootTable.getRandomItems(..., seed)`).
    pub loot_table_seed: i64,
    /// `BaseContainerBlockEntity.CustomName` (`setPlacedBy` / `saveToItem`).
    pub custom_name: Option<String>,
    /// `BaseContainerBlockEntity.lockKey` (`LockCode`, NBT `Lock`).
    pub lock: LockCode,
    /// `openCount` (non persisté en Vanilla).
    pub open_count: i32,
    /// Animation serveur (`updateAnimation`), non persistée en Vanilla.
    pub animation_status: AnimationStatus,
    pub progress: f32,
    pub progress_old: f32,
}

impl Default for ShulkerBoxState {
    fn default() -> Self {
        Self::new()
    }
}

impl ShulkerBoxState {
    /// Boîte vide, fermée, sans table de butin.
    pub fn new() -> Self {
        Self {
            slots: [ItemStack::EMPTY; SHULKER_BOX_SLOTS],
            loot_table: None,
            loot_table_seed: 0,
            custom_name: None,
            lock: LockCode::no_lock(),
            open_count: 0,
            animation_status: AnimationStatus::Closed,
            progress: 0.0,
            progress_old: 0.0,
        }
    }

    /// Alias `single` (symétrie avec `ChestState::single`).
    pub fn single() -> Self {
        Self::new()
    }

    /// Tous les slots sont vides (`Container.isEmpty`, sans déclencher le
    /// tirage de butin ici : l'appelant tire d'abord via `unpack_loot`).
    pub fn is_empty(&self) -> bool {
        self.slots.iter().all(|s| s.is_empty())
    }

    /// Première pile non vide.
    pub fn first_non_empty(&self) -> Option<usize> {
        self.slots.iter().position(|s| !s.is_empty())
    }

    /// Vide les 27 slots et retourne les piles non vides (drop de secours /
    /// `drop_at`).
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

    /// Un tick serveur (20 Hz) : `ShulkerBoxBlockEntity.updateAnimation`.
    /// Retourne les effets monde (poussée des entités, formes voisines) que
    /// l'appelant avec `World` exécute.
    pub fn tick(&mut self) -> ShulkerTickEvents {
        self.progress_old = self.progress;
        let mut events = ShulkerTickEvents::default();
        match self.animation_status {
            AnimationStatus::Closed => {
                self.progress = 0.0;
            }
            AnimationStatus::Opening => {
                self.progress += 0.1;
                if self.progress >= 1.0 {
                    self.animation_status = AnimationStatus::Opened;
                    self.progress = 1.0;
                    events.neighbor_updates = true;
                }
                events.move_collided = true;
            }
            AnimationStatus::Closing => {
                self.progress -= 0.1;
                if self.progress <= 0.0 {
                    self.animation_status = AnimationStatus::Closed;
                    self.progress = 0.0;
                    events.neighbor_updates = true;
                }
            }
            AnimationStatus::Opened => {
                self.progress = 1.0;
            }
        }
        events
    }

    /// `getProgress(partial)` : interpolation linéaire `progressOld`→`progress`.
    pub fn get_progress(&self, partial: f32) -> f32 {
        self.progress_old + (self.progress - self.progress_old) * partial
    }

    /// `isClosed()`.
    pub fn is_closed(&self) -> bool {
        self.animation_status == AnimationStatus::Closed
    }

    /// `BaseContainerBlockEntity.canUnlock(player, lockKey, displayName)` :
    /// un spectateur ouvre toujours ; sinon `lockKey.unlocksWith(mainHand)`.
    /// `main_hand_custom_name` = `Some(nom)` si la pile en main est renommée,
    /// `None` sinon. Côté app, `App::open_shulker_box` vérifie le verrou via
    /// `can_unlock_container_at` (cadenas latéral du registre).
    pub fn can_open_with(&self, spectator: bool, main_hand_custom_name: Option<&str>) -> bool {
        spectator || self.lock.unlocks_with(main_hand_custom_name)
    }

    /// `triggerEvent(1, count)` : met à jour `openCount` et le statut.
    pub fn trigger_event(&mut self, event: i32, param: i32) -> bool {
        if event == 1 {
            self.open_count = param;
            if param == 0 {
                self.animation_status = AnimationStatus::Closing;
            } else if param == 1 {
                self.animation_status = AnimationStatus::Opening;
            }
            true
        } else {
            false
        }
    }

    /// `startOpen(player)` (sans spectateur, filtré par l'appelant).
    pub fn start_open(&mut self) {
        if self.open_count < 0 {
            self.open_count = 0;
        }
        self.open_count += 1;
        self.trigger_event(1, self.open_count);
    }

    /// `stopOpen(player)`.
    pub fn stop_open(&mut self) {
        self.open_count -= 1;
        self.trigger_event(1, self.open_count);
    }

    /// `RandomizableContainerBlockEntity.unpackLootTable` : tire la table en
    /// attente si la boîte est vide, puis l'efface (une seule fois).
    pub fn unpack_loot(&mut self, rng: &mut u32) -> bool {
        self.unpack_loot_with_luck(0.0, rng)
    }

    /// Variante avec la chance du joueur (`RandomizableContainerBlockEntity.
    /// unpackLootTable` : `withLuck(player.getLuck())`).
    pub fn unpack_loot_with_luck(&mut self, luck: f32, rng: &mut u32) -> bool {
        self.unpack_loot_with_luck_at(None, luck, rng)
    }

    /// Variante avec position du block entity : les métadonnées produites par
    /// la table de butin (`ItemMeta` : enchantements, nom, potion, ragoût,
    /// instrument, fumage…) sont écrites dans la table latérale `pos`.
    pub fn unpack_loot_with_luck_at(
        &mut self,
        pos: Option<Pos>,
        luck: f32,
        rng: &mut u32,
    ) -> bool {
        self.unpack_loot_with_luck_at_resolved(pos, luck, rng, None)
    }

    /// Variante complète : `resolver` résout `exploration_map` (monde + cartes).
    pub fn unpack_loot_with_luck_at_resolved(
        &mut self,
        pos: Option<Pos>,
        luck: f32,
        rng: &mut u32,
        resolver: Option<&crate::minecraft_data::loot::ExplorationMapResolver<'_>>,
    ) -> bool {
        let Some(index) = self.loot_table.take() else {
            return false;
        };
        if !self.is_empty() {
            return false;
        }
        let seed = self.loot_table_seed;
        self.loot_table_seed = 0;
        let mut ctx = crate::minecraft_data::loot::LootContext::bare()
            .with_luck(luck)
            .with_meta_functions();
        if let Some(resolver) = resolver {
            ctx = ctx.with_exploration_map(resolver);
        }
        // `withOptionalRandomSeed(seed)` : une graine non nulle crée un RNG
        // dédié sans consommer celui du monde ; 0 garde le RNG ambiant.
        let mut local = if seed != 0 {
            crate::world::block_entity::brushable::seed_to_rng(seed)
        } else {
            *rng
        };
        let drops = crate::minecraft_data::loot::roll_drops_index(index, &ctx, &mut local);
        let metas = crate::minecraft_data::loot::fill_slots_drops(&mut self.slots, drops, &mut local);
        if seed == 0 {
            *rng = local;
        }
        if let Some(pos) = pos {
            crate::container::store_block_entity_meta(pos, metas);
        }
        true
    }

    /// Répartit des piles dans les 27 slots (`LootTable.fill` simplifié :
    /// empilement sur les piles identiques, puis première case vide).
    pub fn fill(&mut self, stacks: Vec<ItemStack>) {
        for stack in stacks {
            if stack.is_empty() {
                continue;
            }
            let mut remaining = stack.count as u32;
            for slot in self.slots.iter_mut() {
                if remaining == 0 {
                    break;
                }
                if slot.same_kind(stack) && slot.count < crate::inventory::MAX_STACK {
                    let space = (crate::inventory::MAX_STACK - slot.count) as u32;
                    let moved = remaining.min(space);
                    slot.count += moved as u8;
                    remaining -= moved;
                }
            }
            let mut stack = stack;
            while remaining > 0 {
                let Some(i) = self.slots.iter().position(|s| s.is_empty()) else {
                    break;
                };
                let moved = remaining.min(crate::inventory::MAX_STACK as u32);
                stack.count = moved as u8;
                self.slots[i] = stack;
                remaining -= moved;
            }
        }
    }
}

// ─────────────────────── Conversion item ↔ contenu ──────────────────────────

/// Identifiant Java complet d'une pile (`minecraft:stone`, `minecraft:bow`).
pub(crate) fn stack_java_id(stack: ItemStack) -> Option<String> {
    if stack.is_empty() {
        return None;
    }
    let name = if stack.item {
        crate::minecraft_data::item_name_by_id(stack.id as u32)?
    } else {
        let name = crate::minecraft_data::block_name(stack.id);
        if name.is_empty() || name == "?" || name == "unknown" {
            return None;
        }
        name
    };
    Some(format!("minecraft:{name}"))
}

/// Pile moteur depuis un identifiant Java (`ItemStack.of`).
pub(crate) fn stack_from_java_id(id: &str, count: u32, damage: i32) -> Option<ItemStack> {
    let count = count.min(127) as u8;
    if count == 0 {
        return None;
    }
    let short = id.strip_prefix("minecraft:").unwrap_or(id);
    let mut stack = if let Some(block) = crate::minecraft_data::id_by_name(short) {
        ItemStack::new(block, count)
    } else {
        let item_id =
            crate::minecraft_data::item_id_by_name(short).and_then(|id| u16::try_from(id).ok())?;
        ItemStack::new_item(item_id, count)
    };
    stack.damage = damage.clamp(0, u16::MAX as i32) as u16;
    Some(stack)
}

/// Construit le `ItemMeta` d'une boîte de shulker à partir de son état et des
/// métadonnées latérales des slots (`BlockEntityTag.Items` + `CustomName`).
///
/// `raw_tag_at(slot)` fournit éventuellement le compound brut connu de la
/// table latérale (`raw_item_meta_at`) : s'il porte le même `id` que la pile,
/// son sous-compound `tag` est conservé comme base des champs inconnus ; un
/// compound sans `id` est traité comme le `tag` imbriqué.
pub fn item_meta_from_state(
    state: &ShulkerBoxState,
    metas: &[Option<ItemMeta>],
    raw_tag_at: impl Fn(usize) -> Option<mc_anvil::nbt::Tag>,
) -> ItemMeta {
    let mut items = Vec::new();
    for (slot, stack) in state.slots.iter().enumerate() {
        if stack.is_empty() {
            continue;
        }
        let Some(id) = stack_java_id(*stack) else {
            continue;
        };
        let meta = metas
            .get(slot)
            .and_then(Option::as_ref)
            .filter(|m| !m.is_empty());
        let damage = meta.map_or(stack.damage as i32, |m| {
            if m.damage != 0 {
                m.damage
            } else {
                stack.damage as i32
            }
        });
        let raw_tag = raw_tag_at(slot).and_then(|raw| {
            let base = match raw.get("id").and_then(|t| t.as_str()) {
                Some(raw_id) => {
                    if raw_id == id {
                        raw.get("tag").cloned()
                    } else {
                        None
                    }
                }
                None => Some(raw),
            }?;
            matches!(&base, mc_anvil::nbt::Tag::Compound(v) if !v.is_empty())
                .then(|| crate::minecraft_data::tag_to_hex(&base))
        });
        items.push(BlockEntityItem {
            slot: slot as i32,
            id,
            count: stack.count.min(127),
            damage,
            meta: meta.cloned().map(Box::new),
            raw_tag,
        });
    }
    ItemMeta {
        custom_name: state.custom_name.clone(),
        block_entity_items: items,
        lock: state
            .lock
            .is_locked()
            .then(|| state.lock.key.clone()),
        ..ItemMeta::default()
    }
}

/// Restaure l'état d'une boîte de shulker depuis le `ItemMeta` de l'item posé
/// (`BlockItem.updateCustomBlockEntityTag` + `setPlacedBy`) :
///   * `BlockEntityTag.Items` → 27 slots + métadonnées (`metas` est
///     remplacée/réalignée à 27 entrées) ;
///   * `CustomName` (`meta.custom_name`, `hasCustomHoverName`) → nom de la
///     boîte (`setPlacedBy`).
pub fn apply_item_meta_to_state(
    meta: Option<&ItemMeta>,
    state: &mut ShulkerBoxState,
    metas: &mut Vec<Option<ItemMeta>>,
) {
    state.slots = [ItemStack::EMPTY; SHULKER_BOX_SLOTS];
    state.loot_table = None;
    state.custom_name = meta.and_then(|m| m.custom_name.clone());
    // `BlockEntity.load` lit `Lock` s'il est présent dans `BlockEntityTag`
    // (`LockCode.fromTag` : clé vide = NO_LOCK, transportée par `ItemMeta`).
    state.lock = meta
        .and_then(|m| m.lock.as_deref())
        .filter(|key| !key.is_empty())
        .map(LockCode::new)
        .unwrap_or_else(LockCode::no_lock);
    *metas = vec![None; SHULKER_BOX_SLOTS];
    let Some(meta) = meta else {
        return;
    };
    for item in &meta.block_entity_items {
        let slot = item.slot;
        if !(0..SHULKER_BOX_SLOTS as i32).contains(&slot) {
            continue;
        }
        let slot = slot as usize;
        let nested_meta = item
            .meta
            .as_deref()
            .filter(|m| !m.is_empty());
        let damage = if item.damage != 0 {
            item.damage
        } else {
            nested_meta.map_or(0, |m| m.damage)
        };
        let Some(stack) = stack_from_java_id(&item.id, item.count as u32, damage) else {
            continue;
        };
        state.slots[slot] = stack;
        metas[slot] = nested_meta.cloned();
    }
}

/// Id Java du block entity pour un bloc de boîte de shulker.
pub fn anvil_id() -> &'static str {
    "minecraft:shulker_box"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    #[test]
    fn dix_sept_variantes_reconnues() {
        data();
        assert_eq!(SHULKER_BOX_NAMES.len(), 17);
        for name in SHULKER_BOX_NAMES {
            let id = crate::minecraft_data::id_by_name(name).unwrap_or_else(|| panic!("{name}"));
            assert!(is_shulker_box_block(id), "{name}");
        }
        // Les 16 lits/colorés voisins ne matchent pas.
        assert!(!is_shulker_box_block(crate::world::chunk::BLOCK_STONE));
        assert!(!is_shulker_box_block(0));
    }

    #[test]
    fn boite_a_27_slots_et_drain() {
        let mut s = ShulkerBoxState::new();
        assert_eq!(s.slots.len(), 27);
        assert!(s.is_empty());
        s.slots[0] = ItemStack::new(1, 64);
        s.slots[26] = ItemStack::new(9, 2);
        assert_eq!(s.first_non_empty(), Some(0));
        assert_eq!(s.drain(), vec![ItemStack::new(1, 64), ItemStack::new(9, 2)]);
        assert!(s.is_empty());
    }

    #[test]
    fn animation_vanilla_10_ticks() {
        let mut s = ShulkerBoxState::new();
        assert!(s.is_closed());
        s.start_open();
        assert_eq!(s.open_count, 1);
        assert_eq!(s.animation_status, AnimationStatus::Opening);
        for _ in 0..10 {
            s.tick();
        }
        assert_eq!(s.animation_status, AnimationStatus::Opened);
        assert_eq!(s.progress, 1.0);
        // `progressOld` = 0.9 au dernier pas d'ouverture : interpolation 0.5 → 0.95.
        assert!((s.get_progress(0.5) - 0.95).abs() < 1e-6);
        s.tick();
        assert!((s.get_progress(0.5) - 1.0).abs() < 1e-6);
        s.stop_open();
        assert_eq!(s.animation_status, AnimationStatus::Closing);
        for _ in 0..10 {
            s.tick();
        }
        assert_eq!(s.animation_status, AnimationStatus::Closed);
        assert_eq!(s.progress, 0.0);
        // Un deuxième spectateur ne déclenche pas une fermeture à 0.
        s.start_open();
        s.start_open();
        s.stop_open();
        assert_eq!(s.animation_status, AnimationStatus::Opening);
        s.stop_open();
        assert_eq!(s.animation_status, AnimationStatus::Closing);
    }

    #[test]
    fn poussee_du_couvercle_region_et_delta() {
        let up = move_collided_region((4, 100, 4), "up", 0.0, 0.1);
        assert!((up.region.min.x - 4.0).abs() < 1e-6);
        assert!((up.region.max.x - 5.0).abs() < 1e-6);
        assert!((up.region.min.y - 101.0).abs() < 1e-5);
        assert!((up.region.max.y - 101.1).abs() < 1e-5);
        assert!((up.region.min.z - 4.0).abs() < 1e-6);
        assert!((up.delta.x).abs() < 1e-6);
        assert!((up.delta.y - 0.11).abs() < 1e-5);
        assert!((up.delta.z).abs() < 1e-6);

        // Direction latérale : la zone balayée sort du bloc à l'est et le
        // déplacement vaut (taille + 0.01) × 1 sur X uniquement.
        let east = move_collided_region((4, 100, 4), "east", 0.0, 0.1);
        assert!((east.region.min.x - 5.0).abs() < 1e-5);
        assert!((east.region.max.x - 5.1).abs() < 1e-5);
        assert!((east.region.min.y - 100.0).abs() < 1e-6);
        assert!((east.region.max.y - 101.0).abs() < 1e-6);
        assert!((east.delta.x - 0.11).abs() < 1e-5);
        assert!((east.delta.y).abs() < 1e-6);
        assert!((east.delta.z).abs() < 1e-6);

        // Progression intermédiaire (0.4 → 0.5) : la zone reste la tranche
        // [1.4, 1.5] au-dessus du bloc, de largeur 0.1.
        let mid = move_collided_region((0, 0, 0), "up", 0.4, 0.5);
        assert!((mid.region.min.y - 1.4).abs() < 1e-5);
        assert!((mid.region.max.y - 1.5).abs() < 1e-5);
        assert!((mid.delta.y - 0.11).abs() < 1e-5);
    }

    #[test]
    fn tick_evenements_poussee_et_formes_voisines() {
        let mut s = ShulkerBoxState::new();
        assert_eq!(s.tick(), ShulkerTickEvents::default());
        s.start_open();
        for step in 0..10 {
            let events = s.tick();
            assert!(events.move_collided, "poussée à chaque tick OPENING ({step})");
            assert_eq!(
                events.neighbor_updates,
                step == 9,
                "formes voisines seulement à l'arrivée sur OPENED"
            );
        }
        assert_eq!(s.animation_status, AnimationStatus::Opened);
        assert_eq!(s.tick(), ShulkerTickEvents::default());
        s.stop_open();
        for step in 0..10 {
            let events = s.tick();
            assert!(!events.move_collided, "pas de poussée en fermeture ({step})");
            assert_eq!(
                events.neighbor_updates,
                step == 9,
                "formes voisines seulement à l'arrivée sur CLOSED"
            );
        }
        assert_eq!(s.animation_status, AnimationStatus::Closed);
    }

    #[test]
    fn boutin_structure_lazy() {
        data();
        let index = crate::minecraft_data::loot::index_of("chests/pillager_outpost").unwrap();
        let mut s = ShulkerBoxState::new();
        s.loot_table = Some(index);
        let mut rng = 7u32;
        assert!(s.unpack_loot(&mut rng));
        assert_eq!(s.loot_table, None);
        assert!(!s.is_empty());
        assert!(!s.unpack_loot(&mut rng));
    }

    #[test]
    fn slot_de_boite_refuse_une_boite_de_shulker() {
        data();
        let shulker = crate::minecraft_data::id_by_name("red_shulker_box").unwrap();
        assert!(!can_fit_inside_container(ItemStack::new(shulker, 1)));
        assert!(can_fit_inside_container(ItemStack::new(
            crate::world::chunk::BLOCK_STONE,
            1
        )));
        assert_eq!(shulker_box_block_of_stack(ItemStack::new(shulker, 1)), Some(shulker));
    }

    #[test]
    fn item_meta_aller_retour_contenu_et_metadonnees() {
        data();
        let stone = crate::world::chunk::BLOCK_STONE;
        let sword =
            crate::minecraft_data::item_id_by_name("diamond_sword").unwrap() as u16;
        let mut state = ShulkerBoxState::new();
        state.custom_name = Some("Réserve".to_string());
        state.slots[2] = ItemStack::new(stone, 12);
        state.slots[5] = ItemStack {
            id: sword,
            count: 1,
            item: true,
            damage: 13,
        };
        let mut meta = ItemMeta::new();
        meta.add("sharpness", 4);
        meta.damage = 13;
        let mut metas = vec![None; SHULKER_BOX_SLOTS];
        metas[5] = Some(meta);

        let item_meta = item_meta_from_state(&state, &metas, |_| None);
        let nbt = item_meta.to_nbt();
        // Forme Java : `BlockEntityTag.Items` (Slot/Count/id/tag).
        let bet = nbt
            .get("BlockEntityTag")
            .and_then(|t| t.as_compound())
            .expect("BlockEntityTag");
        let items = bet
            .iter()
            .find(|(k, _)| k == "Items")
            .and_then(|(_, v)| v.as_list())
            .expect("Items");
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].get("Slot").and_then(|t| t.as_i8()), Some(2));
        assert_eq!(
            items[0].get("id").and_then(|t| t.as_str()),
            Some("minecraft:stone")
        );
        assert_eq!(items[0].get("Count").and_then(|t| t.as_i8()), Some(12));
        // Aller-retour NBT vers ItemMeta.
        let parsed = ItemMeta::from_nbt(&nbt);
        assert_eq!(parsed.custom_name.as_deref(), Some("Réserve"));
        assert_eq!(parsed.block_entity_items.len(), 2);
        assert_eq!(parsed.block_entity_items[1].count, 1);
        assert_eq!(parsed.block_entity_items[1].damage, 13);

        let mut restored = ShulkerBoxState::new();
        let mut restored_metas = Vec::new();
        apply_item_meta_to_state(Some(&parsed), &mut restored, &mut restored_metas);
        assert_eq!(restored.slots[2], ItemStack::new(stone, 12));
        assert_eq!(restored.slots[5].id, sword);
        assert_eq!(restored.slots[5].damage, 13);
        assert_eq!(restored_metas[5].as_ref().map(|m| m.level("sharpness")), Some(4));
        assert_eq!(restored.custom_name.as_deref(), Some("Réserve"));
        // Aucun bloque de shulker dans les slots.
        assert!(restored.slots[0].is_empty());
    }

    #[test]
    fn champ_inconnu_du_tag_imbrique_preserve() {
        use mc_anvil::nbt::Tag;
        let meta = ItemMeta {
            block_entity_items: vec![BlockEntityItem {
                slot: 0,
                id: "minecraft:diamond_sword".to_string(),
                count: 1,
                damage: 0,
                meta: Some(Box::new(ItemMeta {
                    custom_name: Some("Lame".to_string()),
                    ..ItemMeta::default()
                })),
                raw_tag: Some(crate::minecraft_data::tag_to_hex(
                    &Tag::Compound(vec![(
                        "lore".to_string(),
                        Tag::String("gardé".to_string()),
                    )]),
                )),
            }],
            ..ItemMeta::default()
        };
        let nbt = meta.to_nbt();
        let back = ItemMeta::from_nbt(&nbt);
        assert_eq!(back.custom_name, None);
        let item = &back.block_entity_items[0];
        let raw = item
            .raw_tag
            .as_deref()
            .and_then(crate::minecraft_data::hex_to_tag)
            .expect("raw_tag");
        assert_eq!(raw.get("lore").and_then(|t| t.as_str()), Some("gardé"));
        assert_eq!(item.meta.as_deref().and_then(|m| m.custom_name.as_deref()), Some("Lame"));
    }

    /// `LockCode` : `NO_LOCK` ouvre toujours ; une clé exige une pile en main
    /// renommée exactement pareil (`hasCustomHoverName` + `getHoverName`),
    /// spectateur toujours autorisé (`BaseContainerBlockEntity.canUnlock`).
    #[test]
    fn lock_code_unlocks_like_vanilla() {
        let no_lock = LockCode::no_lock();
        assert!(!no_lock.is_locked());
        assert!(no_lock.unlocks_with(None));
        assert!(no_lock.unlocks_with(Some("Clé")));

        let lock = LockCode::new("Clé d'or");
        assert!(lock.is_locked());
        assert!(!lock.unlocks_with(None), "main vide / sans nom : refusé");
        assert!(!lock.unlocks_with(Some("Autre")));
        assert!(lock.unlocks_with(Some("Clé d'or")), "nom exact");

        let mut state = ShulkerBoxState::new();
        state.lock = lock.clone();
        assert!(!state.can_open_with(false, None));
        assert!(!state.can_open_with(false, Some("Mauvais nom")));
        assert!(state.can_open_with(false, Some("Clé d'or")));
        assert!(state.can_open_with(true, None), "spectateur autorisé");

        // NBT `Lock` : écrit seulement si non vide, relu comme chaîne type 8.
        let mut tag = mc_anvil::nbt::Tag::Compound(Vec::new());
        no_lock.add_to_anvil(&mut tag);
        assert!(tag.get("Lock").is_none());
        assert_eq!(LockCode::from_anvil(&tag), no_lock);
        lock.add_to_anvil(&mut tag);
        assert_eq!(
            tag.get("Lock").and_then(|t| t.as_str()),
            Some("Clé d'or")
        );
        assert_eq!(LockCode::from_anvil(&tag), lock);
        let non_string = mc_anvil::nbt::Tag::Compound(vec![(
            "Lock".to_string(),
            mc_anvil::nbt::Tag::Int(7),
        )]);
        assert_eq!(LockCode::from_anvil(&non_string), no_lock);
    }

    /// Persistance du cadenas : `block_entities.json` (`lock_key`) et NBT de
    /// template (`Lock`) survivent au round-trip, et le verrou n'apparaît pas
    /// quand il est vide.
    #[test]
    fn lock_persists_in_saved_json_and_template_nbt() {
        data();
        let mut state = ShulkerBoxState::new();
        state.lock = LockCode::new("Sésame");
        state.custom_name = Some("Coffre secret".to_string());
        state.slots[3] = ItemStack::new(1, 7);
        let be = super::super::BlockEntity::ShulkerBox(state.clone());
        let saved = be.to_saved((10, 64, 20));
        assert_eq!(
            saved.extra.get("lock_key").and_then(|v| v.as_str()),
            Some("Sésame")
        );
        let (pos, back) = super::super::from_saved(&saved).expect("boîte relue");
        assert_eq!(pos, (10, 64, 20));
        match back {
            super::super::BlockEntity::ShulkerBox(s) => {
                assert_eq!(s.lock, state.lock);
                assert_eq!(s.custom_name, state.custom_name);
                assert_eq!(s.slots[3], state.slots[3]);
            }
            other => panic!("boîte attendue, obtenu {other:?}"),
        }

        // NBT Anvil des templates (`structure.rs`).
        let tag = crate::world::block_entity::structure::block_entity_to_nbt(
            (0, 0, 0),
            &super::super::BlockEntity::ShulkerBox(state.clone()),
            shulker_box_block_id().unwrap(),
        )
        .expect("NBT de boîte");
        assert_eq!(
            tag.get("Lock").and_then(|t| t.as_str()),
            Some("Sésame")
        );
        let restored =
            crate::world::block_entity::structure::block_entity_from_nbt(
                (3, 65, 4),
                &tag,
                shulker_box_block_id().unwrap(),
            )
            .expect("block entity relu");
        match restored {
            super::super::BlockEntity::ShulkerBox(s) => {
                assert_eq!(s.lock, LockCode::new("Sésame"));
                assert_eq!(s.custom_name.as_deref(), Some("Coffre secret"));
                assert_eq!(s.slots[3], state.slots[3]);
            }
            other => panic!("boîte attendue, obtenu {other:?}"),
        }

        // Verrou vide : pas de clé JSON ni de tag `Lock`.
        let plain = super::super::BlockEntity::ShulkerBox(ShulkerBoxState::new());
        let saved = plain.to_saved((1, 2, 3));
        assert!(!saved.extra.contains_key("lock_key"));
        let tag = crate::world::block_entity::structure::block_entity_to_nbt(
            (0, 0, 0),
            &plain,
            shulker_box_block_id().unwrap(),
        )
        .expect("NBT de boîte");
        assert!(tag.get("Lock").is_none());
    }

    /// `BlockEntityTag.Lock` transporté par l'item : casse d'une boîte
    /// verrouillée → `ItemMeta::lock`, pose → `ShulkerBoxState.lock`, NBT
    /// aller-retour et effacement quand la clé est retirée.
    #[test]
    fn lock_transporte_par_l_item_shulker() {
        data();
        let mut state = ShulkerBoxState::new();
        state.lock = LockCode::new("Sésame");
        let meta = item_meta_from_state(&state, &[], |_| None);
        assert_eq!(meta.lock.as_deref(), Some("Sésame"));
        let tag = meta.to_nbt();
        let bet = match tag.get("BlockEntityTag") {
            Some(mc_anvil::nbt::Tag::Compound(v)) => v,
            other => panic!("BlockEntityTag attendu : {other:?}"),
        };
        assert_eq!(
            bet.iter().find(|(k, _)| k == "Lock").and_then(|(_, v)| v.as_str()),
            Some("Sésame")
        );
        assert_eq!(
            bet.iter().find(|(k, _)| k == "id").and_then(|(_, v)| v.as_str()),
            Some("minecraft:shulker_box")
        );
        let reread = ItemMeta::from_nbt(&tag);
        assert_eq!(reread.lock.as_deref(), Some("Sésame"));

        let mut placed = ShulkerBoxState::new();
        let mut metas = Vec::new();
        apply_item_meta_to_state(Some(&reread), &mut placed, &mut metas);
        assert_eq!(placed.lock, LockCode::new("Sésame"));

        // Clé retirée : le champ `Lock` disparaît (et l'`id` seul est nettoyé).
        let cleared = ItemMeta::default().to_nbt_preserving(&tag);
        assert!(cleared.get("BlockEntityTag").is_none());

        // Clé vide dans le tag : pas de verrou (NO_LOCK).
        let mut empty_lock = mc_anvil::nbt::Tag::Compound(Vec::new());
        let mut bet = mc_anvil::nbt::Tag::Compound(Vec::new());
        bet.set("Lock", mc_anvil::nbt::Tag::String(String::new()));
        empty_lock.set("BlockEntityTag", bet);
        assert!(ItemMeta::from_nbt(&empty_lock).lock.is_none());
        let mut boxed = ShulkerBoxState::new();
        apply_item_meta_to_state(
            Some(&ItemMeta::from_nbt(&empty_lock)),
            &mut boxed,
            &mut metas,
        );
        assert!(!boxed.lock.is_locked());
    }

}
