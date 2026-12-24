// world/block_entity/ender_chest.rs - Coffre de l'Ender (`EnderChestBlock` /
// `EnderChestBlockEntity` / `EnderChestMenu` / `PlayerEnderChestContainer`,
// Minecraft 1.20.1).
//
// Portage :
//   · Vanilla `EnderChestBlockEntity` **ne stocke aucun item** : il ne porte
//     que `ChestLidController` (animation cliente) et un
//     `ContainerOpenersCounter` (sons `block.ender_chest.open/close`,
//     vibrations `CONTAINER_OPEN/CLOSE`). Ce module ne crée donc **pas** de
//     `BlockEntity` dans le registre (rendu : modèle de bloc `ender_chest`
//     existant ; les hoppers ne voient aucun conteneur) ;
//   · inventaire du joueur : `PlayerEnderChestContainer` = **27 slots**
//     (`EnderItems` dans `playerdata/<uuid>.dat`), indépendant de la position
//     du coffre et conservé entre dimensions. Il est stocké par UUID de joueur
//     dans [`EnderChestRegistry`] (un seul joueur local, `LOCAL_PLAYER_UUID`,
//     pour un monde natif ; UUID Java pour un monde importé) ;
//   · `EnderChestBlock.use` : refuse l'ouverture si le bloc au-dessus est un
//     conducteur de redstone (`isRedstoneConductor` =
//     `isCollisionShapeFullBlock`) ; sinon ouvre `ChestMenu.threeRows` avec le
//     titre `container.enderchest` et la texture `generic_54.png` (comme
//     `ContainerScreen` ; Vanilla n'a pas de PNG GUI dédié au coffre de
//     l'Ender) ; sons `block.ender_chest.open/close` et événements
//     `CONTAINER_OPEN/CLOSE` ;
//   · casse : `Blocks.ENDER_CHEST` exige une pioche correcte
//     (`requiresCorrectToolForDrops` : main nue → rien) ;
//     `loot_tables/blocks/ender_chest.json` (déjà supportée par
//     `minecraft_data::loot`) donne le bloc avec Silk Touch, sinon **8
//     obsidienne** (`explosion_decay` non modélisé dans le moteur de butin,
//     commun aux tables existantes) ; aucun contenu à dropper ;
//   · persistance native : fichier `ender_chest.json` à la racine du monde
//     (format 1, par joueur, `SavedStack` + `SavedItemMeta` comme
//     `block_entities.json`) ; lecture seule des mondes Java (import/export
//     `EnderItems` via `java_player` / `mc_anvil::world::PlayerEdit`) ;
//   · animation du couvercle (`ChestLidController`, `getOpenNess(partial)` /
//     `tickLid`, événement `triggerEvent(1, count)`) : Vanilla la porte sur
//     `EnderChestBlockEntity`, qui n'a ni inventaire ni NBT à persister ; le
//     moteur la tient dans un registre client dédié ([`LID_TABLE`], clé =
//     position), alimenté par `open_ender_chest`/`close_container`
//     (`set_lid_open`) et avancé à 20 Hz par `tick_lids` ; le rendu lit
//     [`lid_open_at`] et injecte une entrée `BlockEntityKind::Chest` variante
//     `Ender` dans `app/frame.rs` ;
//   · particules de portail `EnderChestBlock.animateTick` : formule exacte
//     (`3` particules `PORTAL` par évaluation, `nextInt(2) * 2 - 1`, `±0.25`
//     autour du centre, vitesses `nextFloat() * j`, `(nextFloat() - 0.5) *
//     0.125`, `nextFloat() * k`) portée par [`animate_tick`] et rejouée à
//     chaque tick client par [`client_animate_tick`] (même distribution que
//     `ClientLevel.animateTick` : 667 × 2 positions, rayons 16 puis 32).
//
// Écarts documentés :
//   · pas de `BlockEntityKind::EnderChest` au registre : `EnderChestBlockEntity`
//     ne porte ni items ni NBT ; son état client (couvercle ouvert + compteur
//     d'ouvrants) vit dans [`LID_TABLE`] plutôt que dans le registre persistant
//     (aucune écriture dans `block_entities.json`) ;
//   · `ContainerOpenersCounter.recheckOpeners` (plusieurs joueurs autour du
//     même bloc) est sans objet avec une session locale unique : chaque
//     ouverture/fermeture émet directement le son, l'événement de couvercle et
//     la vibration ;
//   · `client_animate_tick` utilise une suite RNG distincte de
//     `render/particles_ambient.rs` (même balayage et même distribution, mais
//     deux passes séparées — `particles_ambient.rs` est hors du périmètre de ce
//     lot et ne connaît pas `ender_chest`) ;
//   · rendu du couvercle : entrée `BlockEntityKind::Chest` variante `Ender`
//     injectée dans `app/frame.rs` pour chaque couvercle suivi ; le maillage
//     statique du chunk (`block_model::chest_code_model`) continue de dessiner
//     le coffre fermé par-dessus/derrière (même glitch connu que les coffres
//     ordinaires, documenté dans `render/block_entity.rs`) ;
//   · les hoppers ne peuvent ni extraire ni insérer (Vanilla :
//     `EnderChestBlockEntity` n'implémente pas `Container`, donc
//     `HopperBlockEntity.getContainerAt` renvoie `null`) ;
//   · `EnderChestBlock` `WATERLOGGED` : propriété de bloc gérée par les
//     données Prismarine, sans comportement de fluide spécifique ajouté ici.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use mc_anvil::nbt::Tag;
use serde::{Deserialize, Serialize};

use super::chest::ChestLidController;

use crate::inventory::ItemStack;
use crate::minecraft_data::ItemMeta;
use crate::saves::{SavedItemMeta, SavedStack};

use super::shulker_box::{stack_from_java_id, stack_java_id};

/// Slots du coffre de l'Ender (`PlayerEnderChestContainer` : 27).
pub const ENDER_CHEST_SLOTS: usize = 27;
/// UUID du joueur local d'un monde natif (`LOCAL_PLAYER_UUID` des villageois).
pub const LOCAL_PLAYER_UUID: [i32; 4] = [0, 0, 0, 0];
/// Nom du fichier natif à la racine du monde.
pub const ENDER_FILE: &str = "ender_chest.json";

/// Id Prismarine de `minecraft:ender_chest`.
pub fn ender_chest_block_id() -> Option<u16> {
    crate::minecraft_data::id_by_name("ender_chest")
}

/// Vrai si l'id de bloc est `ender_chest`.
pub fn is_ender_chest_block(id: u16) -> bool {
    id != 0 && crate::minecraft_data::block_name(id) == "ender_chest"
}

/// `BlockState.isRedstoneConductor` par défaut
/// (`BlockBehaviour.BlockStateBase.isRedstoneConductor` →
/// `isCollisionShapeFullBlock`).
pub fn is_redstone_conductor(state: u16) -> bool {
    if crate::world::block::block_of_state(state) == 0 {
        return false;
    }
    let boxes = crate::physics::collision::block_collision_boxes_for_state(state);
    boxes.iter().any(|b| {
        b.len() == 6
            && b[0].abs() < 1e-4
            && b[1].abs() < 1e-4
            && b[2].abs() < 1e-4
            && (b[3] - 1.0).abs() < 1e-4
            && (b[4] - 1.0).abs() < 1e-4
            && (b[5] - 1.0).abs() < 1e-4
    })
}

/// `EnderChestBlock.use` : le bloc **au-dessus** du coffre bloque l'ouverture
/// s'il est un conducteur de redstone (`level.getBlockState(blockpos.above())
/// .isRedstoneConductor(...)`).
pub fn blocks_open_at(world: &crate::world::world::World, pos: (i32, i32, i32)) -> bool {
    let above = world.get_state_world(pos.0, pos.1 + 1, pos.2);
    is_redstone_conductor(above)
}

// ──────────────── État client du couvercle (`EnderChestBlockEntity`) ────────

/// Registre client des couvercles de coffres de l'Ender ouverts (ou en cours
/// de fermeture). Vanilla stocke un `ChestLidController` par
/// `EnderChestBlockEntity` ; celui-ci n'ayant aucun état persistant, la table
/// reste hors du registre des block entities.
fn lid_table() -> &'static Mutex<HashMap<(i32, i32, i32), ChestLidController>> {
    static TABLE: OnceLock<Mutex<HashMap<(i32, i32, i32), ChestLidController>>> = OnceLock::new();
    TABLE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// `EnderChestBlockEntity.triggerEvent(1, count)` : `count > 0` demande
/// l'ouverture du couvercle, sinon sa fermeture. Crée l'entrée au besoin.
pub fn trigger_lid_event(pos: (i32, i32, i32), count: i32) -> bool {
    if let Ok(mut table) = lid_table().lock() {
        table.entry(pos).or_default().should_be_open(count > 0);
        true
    } else {
        false
    }
}

/// Raccourci `set_lid_open(pos, open)` (compteur d'ouvrants 1 ou 0 : session
/// locale unique, comme `openersCounter.incrementOpeners`/`decrementOpeners`).
pub fn set_lid_open(pos: (i32, i32, i32), open: bool) {
    trigger_lid_event(pos, if open { 1 } else { 0 });
}

/// Un tick client (20 Hz) : `EnderChestBlockEntity.lidAnimateTick` →
/// `ChestLidController.tickLid` pour chaque couvercle suivi. Les entrées dont
/// le bloc n'est plus un coffre de l'Ender, ou fermées et revenues à zéro,
/// sont retirées.
pub fn tick_lids(world: &crate::world::world::World) {
    let Ok(mut table) = lid_table().lock() else {
        return;
    };
    table.retain(|&pos, lid| {
        if !is_ender_chest_block(world.get_block_world(pos.0, pos.1, pos.2)) {
            return false;
        }
        lid.tick_lid();
        lid.should_be_open || lid.openness > 0.0 || lid.o_openness > 0.0
    });
}

/// Vrai si au moins un couvercle de coffre de l'Ender est suivi (évite de
/// prendre le verrou du monde à chaque tick dans le cas courant).
pub fn has_lids() -> bool {
    lid_table().lock().map(|t| !t.is_empty()).unwrap_or(false)
}

/// `EnderChestBlockEntity.getOpenNess(partialTicks)` : `0.0` si le coffre
/// n'est pas suivi (fermé, ou jamais ouvert).
pub fn lid_open_at(pos: (i32, i32, i32), partial: f32) -> f32 {
    lid_table()
        .lock()
        .ok()
        .and_then(|t| t.get(&pos).map(|lid| lid.get_openness(partial)))
        .unwrap_or(0.0)
}

/// Positions des coffres de l'Ender dont le couvercle est suivi (rendu).
pub fn lid_positions() -> Vec<(i32, i32, i32)> {
    lid_table()
        .lock()
        .map(|t| t.keys().copied().collect())
        .unwrap_or_default()
}

/// Vide la table client (tests / changement de monde).
pub fn clear_lids() {
    if let Ok(mut table) = lid_table().lock() {
        table.clear();
    }
}

// ─────────────────── `EnderChestBlock.animateTick` (particules) ─────────────

/// Une particule `PORTAL` émise par `animateTick` : position et vitesse
/// transmises à `Level.addParticle(ParticleTypes.PORTAL, …)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EnderChestParticle {
    pub position: [f64; 3],
    pub velocity: [f64; 3],
}

/// Nombre d'itérations de `ClientLevel.animateTick` (`for (j = 0; j < 667; ++j)`).
const ANIMATE_ATTEMPTS: usize = 667;
const ANIMATE_RANGE_NEAR: i32 = 16;
const ANIMATE_RANGE_FAR: i32 = 32;

fn anim_next_u32(rng: &mut u32) -> u32 {
    let mut x = *rng | 1;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *rng = x;
    x
}

fn anim_next_int(rng: &mut u32, bound: i32) -> i32 {
    if bound <= 0 {
        return 0;
    }
    (anim_next_u32(rng) % bound as u32) as i32
}

fn anim_next_f32(rng: &mut u32) -> f32 {
    (anim_next_u32(rng) >> 8) as f32 / 16_777_216.0
}

/// `EnderChestBlock.animateTick` : 3 particules `PORTAL` avec
/// `j = nextInt(2) * 2 - 1`, `k = nextInt(2) * 2 - 1`,
/// `d0 = x + 0.5 + 0.25*j`, `d1 = y + nextFloat()`,
/// `d2 = z + 0.5 + 0.25*k`, `d3 = nextFloat() * j`,
/// `d4 = (nextFloat() - 0.5) * 0.125`, `d5 = nextFloat() * k`.
pub fn animate_tick(pos: (i32, i32, i32), rng: &mut u32) -> [EnderChestParticle; 3] {
    let mut out = [EnderChestParticle {
        position: [0.0; 3],
        velocity: [0.0; 3],
    }; 3];
    for particle in &mut out {
        let j = anim_next_int(rng, 2) * 2 - 1;
        let k = anim_next_int(rng, 2) * 2 - 1;
        let d0 = pos.0 as f64 + 0.5 + 0.25 * j as f64;
        let d1 = (pos.1 as f32 + anim_next_f32(rng)) as f64;
        let d2 = pos.2 as f64 + 0.5 + 0.25 * k as f64;
        let d3 = (anim_next_f32(rng) * j as f32) as f64;
        let d4 = (anim_next_f32(rng) as f64 - 0.5) * 0.125;
        let d5 = (anim_next_f32(rng) * k as f32) as f64;
        *particle = EnderChestParticle {
            position: [d0, d1, d2],
            velocity: [d3, d4, d5],
        };
    }
    out
}

/// Balayage `ClientLevel.animateTick` limité à `EnderChestBlock.animateTick`
/// (667 × 2 positions aléatoires, rayons 16 puis 32 autour de la caméra ;
/// distribution triangulaire `base + nextInt(range) - nextInt(range)`).
/// Renvoie les particules à créer par le système de particules.
pub fn client_animate_tick(
    world: &crate::world::world::World,
    camera: [f32; 3],
    rng: &mut u32,
) -> Vec<EnderChestParticle> {
    let base = [
        camera[0].floor() as i32,
        camera[1].floor() as i32,
        camera[2].floor() as i32,
    ];
    let mut out = Vec::new();
    for _ in 0..ANIMATE_ATTEMPTS {
        for range in [ANIMATE_RANGE_NEAR, ANIMATE_RANGE_FAR] {
            let x = base[0] + anim_next_int(rng, range) - anim_next_int(rng, range);
            let y = base[1] + anim_next_int(rng, range) - anim_next_int(rng, range);
            let z = base[2] + anim_next_int(rng, range) - anim_next_int(rng, range);
            let state = world.get_state_world(x, y, z);
            let block = crate::world::block::block_of_state(state);
            if is_ender_chest_block(block) {
                out.extend_from_slice(&animate_tick((x, y, z), rng));
            }
        }
    }
    out
}

/// Inventaire du coffre de l'Ender d'un joueur : 27 slots + métadonnées NBT.
#[derive(Debug, Clone, PartialEq)]
pub struct EnderChestState {
    pub slots: [ItemStack; ENDER_CHEST_SLOTS],
    pub metas: [Option<ItemMeta>; ENDER_CHEST_SLOTS],
    /// Compound `ItemStack` Java complet par slot (`id`, `Count`, `Slot`,
    /// `Damage`, `tag`) : les champs inconnus du `tag` sont préservés à
    /// l'export.
    pub raw: [Option<Tag>; ENDER_CHEST_SLOTS],
}

impl Default for EnderChestState {
    fn default() -> Self {
        Self::new()
    }
}

impl EnderChestState {
    pub fn new() -> Self {
        Self {
            slots: [ItemStack::EMPTY; ENDER_CHEST_SLOTS],
            metas: std::array::from_fn(|_| None),
            raw: std::array::from_fn(|_| None),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.slots.iter().all(|s| s.is_empty())
    }

    /// Réinitialise un slot (le compound brut associé est effacé).
    pub fn clear_slot(&mut self, slot: usize) {
        if slot < ENDER_CHEST_SLOTS {
            self.slots[slot] = ItemStack::EMPTY;
            self.metas[slot] = None;
            self.raw[slot] = None;
        }
    }
}

/// Inventaire du coffre de l'Ender par UUID de joueur.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EnderChestRegistry {
    players: HashMap<[i32; 4], EnderChestState>,
}

impl EnderChestRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) {
        self.players.clear();
    }

    pub fn has_player(&self, uuid: [i32; 4]) -> bool {
        self.players.contains_key(&uuid)
    }

    pub fn player_count(&self) -> usize {
        self.players.len()
    }

    pub fn get(&self, uuid: [i32; 4]) -> Option<&EnderChestState> {
        self.players.get(&uuid)
    }

    pub fn get_mut(&mut self, uuid: [i32; 4]) -> Option<&mut EnderChestState> {
        self.players.get_mut(&uuid)
    }

    pub fn insert(&mut self, uuid: [i32; 4], state: EnderChestState) {
        self.players.insert(uuid, state);
    }

    /// `PlayerEnderChestContainer` d'un joueur : le retire de la table pour
    /// qu'une seule fenêtre ouverte le possède (comme les block entities).
    pub fn take(&mut self, uuid: [i32; 4]) -> EnderChestState {
        self.players.remove(&uuid).unwrap_or_default()
    }

    pub fn store(&mut self, uuid: [i32; 4], state: EnderChestState) {
        self.players.insert(uuid, state);
    }

    pub fn remove(&mut self, uuid: [i32; 4]) -> Option<EnderChestState> {
        self.players.remove(&uuid)
    }

    /// `PlayerEnderChestContainer.fromTag` : importe la liste `EnderItems`
    /// Java (`Slot` 0..26, `id`, `Count`, `tag` imbriqué).
    pub fn import_java_items(
        &mut self,
        uuid: [i32; 4],
        items: &[crate::world::java_item::JavaItemStack],
    ) -> usize {
        let mut state = EnderChestState::new();
        let mut imported = 0usize;
        for item in items {
            let slot = item.slot;
            if !(0..ENDER_CHEST_SLOTS as i32).contains(&slot) {
                continue;
            }
            let slot = slot as usize;
            let Some(stack) = stack_from_java_id(&item.id, item.count, item.damage) else {
                continue;
            };
            let tag_source = item.raw.get("tag").unwrap_or(&item.raw);
            let mut meta = ItemMeta::from_nbt(tag_source);
            if meta.damage == 0 && item.damage > 0 {
                meta.damage = item.damage;
            }
            let mut stack = stack;
            if meta.damage > 0 {
                stack.damage = meta.damage.clamp(0, u16::MAX as i32) as u16;
            }
            state.slots[slot] = stack;
            state.metas[slot] = (!meta.is_empty()).then_some(meta);
            state.raw[slot] = item.raw.get("tag").map(|tag| {
                // On conserve le compound complet `{tag: …}` pour que l'export
                // retrouve le sous-compound brut ; les champs de premier niveau
                // sont réécrits depuis l'état moteur.
                let mut wrapper = Tag::Compound(Vec::new());
                wrapper.set("tag", tag.clone());
                wrapper
            });
            imported += 1;
        }
        self.players.insert(uuid, state);
        imported
    }

    /// Convertit l'inventaire d'un joueur en piles Java (`EnderItems`) pour
    /// l'export Anvil. `None` si ce joueur n'a pas d'état chargé (on préserve
    /// alors le NBT Java d'origine).
    pub fn java_items(&self, uuid: [i32; 4]) -> Option<Vec<mc_anvil::world::PlayerItem>> {
        let state = self.players.get(&uuid)?;
        let mut out = Vec::new();
        for (slot, stack) in state.slots.iter().enumerate() {
            if stack.is_empty() {
                continue;
            }
            let Some(id) = stack_java_id(*stack) else {
                continue;
            };
            let meta = state.metas[slot].as_ref();
            let damage = meta.map_or(stack.damage as i32, |m| {
                if m.damage != 0 {
                    m.damage
                } else {
                    stack.damage as i32
                }
            });
            let mut item = state.raw[slot]
                .clone()
                .filter(|t| t.as_compound().is_some())
                .unwrap_or_else(|| Tag::Compound(Vec::new()));
            item.set("id", Tag::String(id.clone()));
            item.set("Count", Tag::Byte(stack.count.min(127) as i8));
            item.set("Slot", Tag::Byte(slot as i8));
            if damage != 0 {
                item.set("Damage", Tag::Int(damage));
            } else {
                item.remove("Damage");
            }
            if meta.is_some() || damage != 0 {
                let mut tag = item
                    .get("tag")
                    .filter(|t| t.as_compound().is_some())
                    .cloned()
                    .unwrap_or_else(|| Tag::Compound(Vec::new()));
                if let Some(meta) = meta {
                    let mut normalized = meta.clone();
                    normalized.damage = damage;
                    normalized.write_to_nbt(&mut tag);
                }
                if damage != 0 {
                    tag.set("Damage", Tag::Int(damage));
                } else {
                    tag.remove("Damage");
                }
                if matches!(&tag, Tag::Compound(v) if v.is_empty()) {
                    item.remove("tag");
                } else {
                    item.set("tag", tag);
                }
            }
            out.push(mc_anvil::world::PlayerItem {
                slot: slot as i32,
                id,
                count: stack.count as u32,
                damage,
                raw: Some(item),
            });
        }
        Some(out)
    }
}

// ────────────────────────── Persistance native ──────────────────────────────

fn uuid_key(uuid: [i32; 4]) -> String {
    if uuid == LOCAL_PLAYER_UUID {
        "local".to_string()
    } else {
        format!("{}:{}:{}:{}", uuid[0], uuid[1], uuid[2], uuid[3])
    }
}

fn parse_uuid_key(key: &str) -> Option<[i32; 4]> {
    if key == "local" {
        return Some(LOCAL_PLAYER_UUID);
    }
    let parts: Vec<i32> = key
        .split(':')
        .map(|p| p.parse::<i32>().ok())
        .collect::<Option<Vec<_>>>()?;
    (parts.len() == 4).then_some([parts[0], parts[1], parts[2], parts[3]])
}

#[derive(Serialize, Deserialize, Default)]
struct SavedEnderPlayer {
    #[serde(default)]
    slots: Vec<Option<SavedStack>>,
    #[serde(default)]
    metas: Vec<Option<SavedItemMeta>>,
}

impl SavedEnderPlayer {
    /// Métadonnée effective : `slots[i].meta` prioritaire sur `metas[i]`,
    /// réalignée sur `slots[i].damage`.
    fn effective_meta_at(&self, slot: usize) -> Option<SavedItemMeta> {
        crate::saves::effective_saved_meta_at(&self.slots, &self.metas, slot)
    }
}

#[derive(Serialize, Deserialize, Default)]
struct EnderFile {
    #[serde(default = "default_format")]
    format: u32,
    #[serde(default)]
    players: HashMap<String, SavedEnderPlayer>,
}

fn default_format() -> u32 {
    1
}

fn raw_tag_of(raw: Option<&Tag>) -> Option<&Tag> {
    raw.and_then(|t| t.get("tag")).filter(|t| t.as_compound().is_some())
}

fn to_saved_player(state: &EnderChestState) -> SavedEnderPlayer {
    let mut slots = vec![None; ENDER_CHEST_SLOTS];
    let mut metas = vec![None; ENDER_CHEST_SLOTS];
    for (i, stack) in state.slots.iter().enumerate() {
        if stack.is_empty() {
            continue;
        }
        let base = raw_tag_of(state.raw[i].as_ref());
        let mut meta = state.metas[i].clone().unwrap_or_default();
        if meta.damage == 0 && stack.damage != 0 {
            meta.damage = stack.damage as i32;
        }
        let saved_meta = (state.metas[i].is_some() || base.is_some())
            .then(|| SavedItemMeta::from_meta_preserving(&meta, base));
        let mut entry = SavedStack::from_stack_with_meta(
            *stack,
            state.metas[i].as_ref(),
            base,
        );
        if let Some(entry) = entry.as_mut() {
            if let Some(saved_meta) = &saved_meta {
                // Même source pour l'entrée inline et le miroir historique
                // `metas` : elles ne peuvent pas diverger.
                entry.meta = Some(saved_meta.clone());
                let damage = saved_meta.to_meta().damage;
                let damage = if damage != 0 {
                    damage.clamp(0, u16::MAX as i32) as u16
                } else {
                    stack.damage
                };
                entry.damage = (damage != 0).then_some(damage);
            }
        }
        slots[i] = entry;
        metas[i] = saved_meta;
    }
    SavedEnderPlayer { slots, metas }
}

fn from_saved_player(saved: &SavedEnderPlayer) -> EnderChestState {
    let mut state = EnderChestState::new();
    for i in 0..ENDER_CHEST_SLOTS {
        if let Some(Some(s)) = saved.slots.get(i) {
            if s.count > 0 {
                state.slots[i] = s.to_stack();
            }
        }
        // Métadonnée effective : `slots[i].meta` prioritaire sur l'ancienne
        // table `metas[i]`, réalignée sur `slots[i].damage` s'il est présent.
        if let Some(saved_meta) = saved.effective_meta_at(i) {
            let meta = saved_meta.to_meta();
            let raw_tag = saved_meta.raw_tag();
            let inline_damage = saved
                .slots
                .get(i)
                .and_then(|s| s.as_ref())
                .and_then(|s| s.damage);
            if !state.slots[i].is_empty() {
                if let Some(damage) = inline_damage {
                    state.slots[i].damage = damage;
                } else if meta.damage > 0 {
                    state.slots[i].damage =
                        meta.damage.clamp(0, u16::MAX as i32) as u16;
                }
                if !meta.is_empty() {
                    state.metas[i] = Some(meta);
                }
            }
            if let Some(tag) = raw_tag {
                let mut wrapper = Tag::Compound(Vec::new());
                wrapper.set("tag", tag);
                state.raw[i] = Some(wrapper);
            }
        }
    }
    state
}

/// Chemin du fichier natif d'un monde.
pub fn native_path(root: &Path) -> PathBuf {
    root.join(ENDER_FILE)
}

/// Lit `ender_chest.json` (absent/illisible → registre vide, tolérant).
pub fn load_native(root: &Path) -> EnderChestRegistry {
    let mut registry = EnderChestRegistry::new();
    let Ok(text) = std::fs::read_to_string(native_path(root)) else {
        return registry;
    };
    let Ok(file) = serde_json::from_str::<EnderFile>(&text) else {
        return registry;
    };
    for (key, saved) in &file.players {
        let Some(uuid) = parse_uuid_key(key) else {
            continue;
        };
        registry.insert(uuid, from_saved_player(saved));
    }
    registry
}

/// Écrit `ender_chest.json` de façon atomique (tmp → rename).
pub fn write_native(root: &Path, registry: &EnderChestRegistry) -> std::io::Result<()> {
    let mut players = HashMap::new();
    for (uuid, state) in &registry.players {
        players.insert(uuid_key(*uuid), to_saved_player(state));
    }
    let file = EnderFile { format: 1, players };
    let text = serde_json::to_string(&file).map_err(std::io::Error::other)?;
    std::fs::create_dir_all(root)?;
    let path = native_path(root);
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text)?;
    match std::fs::rename(&tmp, &path) {
        Ok(()) => Ok(()),
        Err(e) => {
            if cfg!(windows) && path.exists() {
                let _ = std::fs::remove_file(&path);
                if std::fs::rename(&tmp, &path).is_ok() {
                    return Ok(());
                }
            }
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::java_item::JavaItemStack;

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "mc-ender-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn vingt_sept_slots_par_joueur_sans_partage() {
        data();
        let a = [1, 2, 3, 4];
        let b = [5, 6, 7, 8];
        let mut reg = EnderChestRegistry::new();
        let mut sa = reg.take(a);
        sa.slots[0] = ItemStack::new(crate::world::chunk::BLOCK_STONE, 10);
        reg.store(a, sa);
        let mut sb = reg.take(b);
        sb.slots[0] = ItemStack::new(crate::world::chunk::BLOCK_STONE, 3);
        reg.store(b, sb);
        assert_eq!(reg.get(a).unwrap().slots[0].count, 10);
        assert_eq!(reg.get(b).unwrap().slots[0].count, 3);
        // L'inventaire d'un joueur est le même quel que soit l'endroit : take/store.
        let taken = reg.take(a);
        assert_eq!(taken.slots[0].count, 10);
        assert!(reg.get(a).is_none());
        assert_eq!(reg.get(b).unwrap().slots[0].count, 3);
    }

    #[test]
    fn persistance_native_aller_retour_et_metadonnees() {
        data();
        let dir = temp_dir("native");
        let uuid = [10, 20, 30, 40];
        let mut reg = EnderChestRegistry::new();
        let mut state = EnderChestState::new();
        let sword = crate::minecraft_data::item_id_by_name("diamond_sword").unwrap() as u16;
        state.slots[4] = ItemStack::new(crate::world::chunk::BLOCK_STONE, 7);
        state.slots[9] = ItemStack {
            id: sword,
            count: 1,
            item: true,
            damage: 5,
        };
        let mut meta = ItemMeta::new();
        meta.add("sharpness", 3);
        meta.custom_name = Some("Lame".to_string());
        meta.damage = 5;
        state.metas[9] = Some(meta);
        // Champ NBT inconnu dans le tag Java.
        let mut raw = Tag::Compound(vec![]);
        let mut tag = Tag::Compound(vec![(
            "lore".to_string(),
            Tag::String("gardé".to_string()),
        )]);
        tag.set("Damage", Tag::Int(5));
        raw.set("tag", tag);
        state.raw[9] = Some(raw);
        reg.insert(uuid, state);

        write_native(&dir, &reg).expect("écriture");
        let back = load_native(&dir);
        let restored = back.get(uuid).expect("joueur restauré");
        assert_eq!(restored.slots[4], ItemStack::new(crate::world::chunk::BLOCK_STONE, 7));
        assert_eq!(restored.slots[9].id, sword);
        assert_eq!(restored.slots[9].damage, 5);
        assert_eq!(restored.metas[9].as_ref().unwrap().level("sharpness"), 3);
        assert_eq!(restored.metas[9].as_ref().unwrap().custom_name.as_deref(), Some("Lame"));
        let raw_tag = restored.raw[9]
            .as_ref()
            .and_then(|r| r.get("tag"))
            .expect("tag brut conservé");
        assert_eq!(raw_tag.get("lore").and_then(|t| t.as_str()), Some("gardé"));
        // Fichier absent → registre vide.
        let empty = temp_dir("absent");
        assert!(load_native(&empty).player_count() == 0);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&empty);
    }

    #[test]
    fn import_export_java_ender_items() {
        data();
        let uuid = [9, 8, 7, 6];
        let sword = crate::minecraft_data::item_id_by_name("diamond_sword").unwrap() as u16;
        let raw = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:diamond_sword".into())),
            ("Count".to_string(), Tag::Byte(1)),
            ("Slot".to_string(), Tag::Byte(3)),
            (
                "tag".to_string(),
                Tag::Compound(vec![
                    (
                        "display".to_string(),
                        Tag::Compound(vec![(
                            "Name".to_string(),
                            Tag::String("{\"text\":\"Excalibur\"}".into()),
                        )]),
                    ),
                    ("lore".to_string(), Tag::String("gardé".into())),
                    ("Damage".to_string(), Tag::Int(4)),
                ]),
            ),
        ]);
        let items = vec![
            JavaItemStack {
                slot: 3,
                id: "minecraft:diamond_sword".into(),
                count: 1,
                damage: 0,
                raw,
            },
            JavaItemStack {
                slot: 10,
                id: "minecraft:stone".into(),
                count: 32,
                damage: 0,
                raw: Tag::Compound(vec![
                    ("id".to_string(), Tag::String("minecraft:stone".into())),
                    ("Count".to_string(), Tag::Byte(32)),
                    ("Slot".to_string(), Tag::Byte(10)),
                ]),
            },
        ];
        let mut reg = EnderChestRegistry::new();
        assert_eq!(reg.import_java_items(uuid, &items), 2);
        let state = reg.get(uuid).unwrap();
        assert_eq!(state.slots[3].id, sword);
        assert_eq!(state.slots[3].damage, 4);
        assert_eq!(
            state.metas[3].as_ref().unwrap().custom_name.as_deref(),
            Some("Excalibur")
        );
        assert_eq!(state.slots[10].count, 32);
        let exported = reg.java_items(uuid).unwrap();
        assert_eq!(exported.len(), 2);
        let sword_item = exported.iter().find(|i| i.slot == 3).unwrap();
        assert_eq!(sword_item.id, "minecraft:diamond_sword");
        let raw = sword_item.raw.as_ref().unwrap();
        assert_eq!(raw.get("Slot").and_then(|t| t.as_i8()), Some(3));
        let tag = raw.get("tag").and_then(|t| t.as_compound()).unwrap();
        assert_eq!(
            tag.iter().find(|(k, _)| k == "lore").and_then(|(_, v)| v.as_str()),
            Some("gardé")
        );
        // Pas de fusion entre joueurs.
        assert!(reg.java_items([1, 1, 1, 1]).is_none());
    }

    #[test]
    fn couvercle_lisse_et_suivi_client() {
        data();
        let _guard = crate::world::block_entity::test_lock();
        clear_lids();
        let pos = (12, 70, 4);
        let mut world = crate::world::world::World::with_seed(1);
        world.get_or_create_chunk(0, 0);
        let id = ender_chest_block_id().expect("ender_chest");
        world.set_block_world(pos.0, pos.1, pos.2, id);
        assert!(!has_lids());
        assert_eq!(lid_open_at(pos, 0.0), 0.0);
        assert!(trigger_lid_event(pos, 1));
        assert!(has_lids());
        tick_lids(&world);
        assert!((lid_open_at(pos, 0.0) - 0.0).abs() < 1e-6);
        assert!((lid_open_at(pos, 0.5) - 0.05).abs() < 1e-6);
        assert!((lid_open_at(pos, 1.0) - 0.1).abs() < 1e-6);
        for _ in 0..9 {
            tick_lids(&world);
        }
        assert!((lid_open_at(pos, 1.0) - 1.0).abs() < 1e-6);
        set_lid_open(pos, false);
        for _ in 0..10 {
            tick_lids(&world);
        }
        assert_eq!(lid_open_at(pos, 1.0), 0.0);
        assert!(
            has_lids(),
            "oOpenness=0.1 conservé un tick pour l'interpolation du rendu"
        );
        tick_lids(&world);
        assert!(!has_lids(), "entrée retirée une fois refermée à zéro");
        // Bloc retiré : l'entrée est oubliée au tick suivant.
        set_lid_open(pos, true);
        world.set_block_world(pos.0, pos.1, pos.2, crate::world::chunk::BLOCK_AIR);
        tick_lids(&world);
        assert!(!has_lids());
        clear_lids();
    }

    #[test]
    fn animate_tick_emet_trois_particules_portail() {
        let pos = (10, 64, -3);
        let mut rng = 0x1234_5678u32;
        let particles = animate_tick(pos, &mut rng);
        assert_eq!(particles.len(), 3);
        for p in particles {
            assert!(
                (p.position[0] - 10.0 - 0.25).abs() < 1e-6
                    || (p.position[0] - 10.0 - 0.75).abs() < 1e-6,
                "x = centre ± 0.25"
            );
            assert!(p.position[1] >= 64.0 && p.position[1] < 65.0);
            assert!(
                (p.position[2] + 3.0 - 0.25).abs() < 1e-6
                    || (p.position[2] + 3.0 - 0.75).abs() < 1e-6,
                "z = centre ± 0.25"
            );
            assert!(p.velocity[1] >= -0.0625 && p.velocity[1] <= 0.0625);
        }
        // Déterminisme : même graine → mêmes particules.
        let mut rng2 = 0x1234_5678u32;
        assert_eq!(animate_tick(pos, &mut rng2), particles);
        // Le balayage client ne produit des particules que sur un ender_chest.
        let mut world = crate::world::world::World::with_seed(1);
        world.get_or_create_chunk(0, 0);
        let mut rng = 7u32;
        assert!(client_animate_tick(&world, [8.5, 65.0, 8.5], &mut rng).is_empty());
    }

    #[test]
    fn bloc_conducteur_au_dessus_bloque_l_ouverture() {
        data();
        let stone = crate::world::chunk::BLOCK_STONE;
        assert!(is_redstone_conductor(crate::world::block::default_state(stone)));
        assert!(!is_redstone_conductor(0));
        assert!(!is_redstone_conductor(crate::world::block::default_state(
            crate::world::chunk::BLOCK_AIR
        )));
    }
}
