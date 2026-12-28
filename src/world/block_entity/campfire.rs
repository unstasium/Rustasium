// world/block_entity/campfire.rs - Feu de camp (`CampfireBlockEntity`,
// Minecraft 1.20.1).
//
// Portage de `CampfireBlockEntity` (mcp_reborn/.../block/entity/CampfireBlockEntity.java)
// + `CampfireBlock` :
//   · **4 slots** de cuisson (`NUM_SLOTS`) ; `cookTick` : chaque item non vide
//     voit `cookingProgress[i]++` ; à `cookingProgress[i] >= cookingTime[i]`,
//     le résultat (`RecipeType.CAMPFIRE_COOKING`, 600 ticks —
//     `CookingKind::Campfire` du registre existant, `campfire_result`) est
//     **lâché au sol** (`Containers.dropItemStack`) et le slot vidé. Sans
//     recette, l'item est lâché tel quel (`orElse(itemstack)`).
//   · éteint : `cooldownTick` fait redescendre la progression de 2/tick
//     (`BURN_COOL_SPEED`) sans jamais cuire ;
//   · `placeFood` : clic droit avec un aliment **cookable** (`CampfireBlock.use`
//     → `getCookableRecipe` : il faut un slot libre) pose 1 exemplaire,
//     `cookingTime` = 600 ;
//   · `lit` est une propriété de **blockstate** (`CampfireBlock.LIT`) : l'état
//     du block entity la **mirroir** (le tick du registre n'a pas le monde sous
//     la main) ; `use_block` (pelle → `CampfireBlock.dowse`, briquet → rallumage)
//     la met à jour avec l'état du bloc.
//
// `Containers.dropItemStack` est appelé par le tick **sans accès à l'app** : les
// piles cuites s'accumulent dans `pending_drops` (jamais persistées, comme le
// drop immédiat Vanilla), drainées après `tick_all` par
// `App::tick_block_entity_step` (`block_entity::drain_campfire_drops`) qui crée
// les entités d'items au centre du bloc. La casse du bloc les inclut aussi
// (`CampfireState::drain`).
//
// Comportements de `CampfireBlock` portés ici (au-delà de la cuisson) :
//   · **`entityInside`** (CampfireBlock.java:84-90) : `hurt(inFire,
//     fireDamage)` pour une entité **vivante** sans bottes Frost Walker
//     (`EnchantmentHelper.hasFrostWalker`), seulement si `LIT` — 1,0 dégât
//     pour `campfire`, 2,0 pour `soul_campfire` (`Blocks.java:903-904`).
//     **Pas de `setRemainingFireTicks`** : contrairement à
//     `BaseFireBlock.entityInside` (l.111-121), le feu de camp blesse sans
//     **mettre** le feu (vérifié sur la source 1.20.1) ; l'invulnérabilité
//     (créatif/spectateur, fenêtre de `hurt`), l'immunité au feu
//     (`isInvulnerableTo` + tag `IS_FIRE`) et Fire Resistance sont laissées
//     à la couche `hurt` de l'appelant ;
//   · **waterlogging** (`CampfireBlock.placeLiquid`, l.161-178) : l'eau posée
//     sur un feu de camp encore sec le waterlogue **et** l'éteint
//     (`waterlogged=true, lit=false`) avec `dowse()` du block entity et le son
//     `entity.generic.extinguish_fire` (1,0/1,0) si le feu était allumé ;
//     `getStateForPlacement` (l.104-109) pose `waterlogged=true, lit=false`
//     dans l'eau, `canLight` (l.253-257) refuse le rallumage d'un feu
//     waterloggé ; retirer l'eau ne rallume pas (`SimpleWaterloggedBlock.
//     pickupBlock` ne touche pas `lit`) ;
//   · **extinction à la pelle** (`ShovelItem.useOn`, ShovelItem.java:41-58) :
//     `is_shovel` (`ToolKind::Shovel`) sur un feu allumé, face != `DOWN` →
//     `dowse`, `lit=false`, `GameEvent.BLOCK_CHANGE`, usure 1 de l'outil et
//     `levelEvent(1009, 0)` → son `block.fire.extinguish` (0,5 / 2,6 ± 0,8) ;
//     les items posés **restent** (la cuisson refroidit de 2/tick) ;
//   · **fumée** : `CampfireBlock.makeParticles` (l.188-196) et les deux
//     boucles de `CampfireBlockEntity.particleTick` (l.85-109) : colonne
//     principale (11 %, 2-3 particules `CAMPFIRE_*_SMOKE`) + les **4 colonnes
//     de cuisson** (`cooking_smoke_column`, 20 % par slot occupé, 4
//     particules `SMOKE`) — soit 5 colonnes de fumée, émises par
//     `render/particles_ambient.rs` ; `animateTick` (crépitement 1/10,
//     particule de lave 1/5) y est aussi porté.
//
// `updateShape` (l.111-117) : `SIGNAL_FIRE` est recalculé quand le bloc en
// dessous devient du foin ([`neighbor_update`], branché par
// `world::block::block_neighbor_update`) ; `scheduleTick` de l'eau reste géré
// par le moteur de fluides. `onProjectileHit` (l.180-186) : un projectile en
// feu rallume un feu de camp éteint non waterloggé ([`on_projectile_hit`],
// appelé par `app::mobs::update_projectiles` sur l'impact bloc).
//
// Événements de jeu : `placeFood` et chaque aliment cuit émettent
// `GameEvent.BLOCK_CHANGE` (Vanilla `CampfireBlockEntity.placeFood` l.159 et
// `cookTick` l.57) — le premier par `App::use_campfire`, le second par
// `BlockEntity::tick_with_world_items_carts` (contexte sans entité, état du
// feu de camp comme `Context.of(state)`). La statistique
// `Stats.INTERACT_WITH_CAMPFIRE` est incrémentée par `App::use_campfire` après
// un `placeFood` réussi (l.73). `ThrownPotion.dowseFire` est porté
// par `app::mobs::douse_fire_at` (feu, bougies, feux de camp). Les sons
// `block.campfire.dowse` et `block.campfire.light` **n'existent pas** en
// 1.20.1 (seul `block.campfire.crackle` est enregistré,
// `SoundEvents.java:220`) : les sons Vanilla réels sont
// `block.fire.extinguish` (pelle, `levelEvent(1009, 0)`),
// `entity.generic.extinguish_fire` (eau) et les sons d'allumage des items
// (`item.flintandsteel.use` / `item.firecharge.use`).

use std::sync::Mutex;

use crate::inventory::ItemStack;
use crate::world::block::{block_of_state, default_state, edit_world, property, state_with, state_with_over};
use crate::world::world::{ChunkKey, World};

use super::Pos;

/// Slots de cuisson (`CampfireBlockEntity.NUM_SLOTS`).
pub const CAMPFIRE_SLOTS: usize = 4;
/// Durée de cuisson (`CookingKind::Campfire` : 600 ticks = 30 s).
pub const CAMPFIRE_COOK_TIME: i32 = 600;
/// Refroidissement hors cuisson (`BURN_COOL_SPEED`).
pub const BURN_COOL_SPEED: i32 = 2;

/// Vrai si l'id de bloc est un feu de camp (`campfire` ou `soul_campfire` :
/// même `CampfireBlockEntity`).
pub fn is_campfire_block(id: u16) -> bool {
    matches!(
        crate::minecraft_data::block_name(id),
        "campfire" | "soul_campfire"
    )
}

/// Id Prismarine de `minecraft:campfire` (`None` si données non chargées).
pub fn campfire_block_id() -> Option<u16> {
    crate::minecraft_data::id_by_name("campfire")
}

/// État d'un feu de camp : 4 slots + progression/durée par slot + `lit`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CampfireState {
    pub slots: [ItemStack; CAMPFIRE_SLOTS],
    /// `CookingTimes` : progression en ticks (décroît de 2/tick si éteint).
    pub cooking_progress: [i32; CAMPFIRE_SLOTS],
    /// `CookingTotalTimes` : durée de la recette posée (600).
    pub cooking_time: [i32; CAMPFIRE_SLOTS],
    /// Miroir de la propriété de bloc `lit` (`CampfireBlock.LIT`) : le tick
    /// choisit `cookTick` (allumé) ou `cooldownTick` (éteint).
    pub lit: bool,
    /// Items cuits en attente du drop au sol (`Containers.dropItemStack`),
    /// drainés par l'app après le tick. **Non persistés** (Vanilla droppe
    /// immédiatement) — documenté.
    pub(crate) pending_drops: Vec<ItemStack>,
}

impl Default for CampfireState {
    fn default() -> Self {
        Self::new(true)
    }
}

impl CampfireState {
    /// Feu de camp avec l'état `lit` du bloc (propriété `lit` à la pose).
    pub fn new(lit: bool) -> Self {
        Self {
            slots: [ItemStack::EMPTY; CAMPFIRE_SLOTS],
            cooking_progress: [0; CAMPFIRE_SLOTS],
            cooking_time: [0; CAMPFIRE_SLOTS],
            lit,
            pending_drops: Vec::new(),
        }
    }

    pub fn is_lit(&self) -> bool {
        self.lit
    }

    /// `CampfireBlock.dowse` : éteint (l'appelant met aussi le blockstate
    /// `lit=false`).
    pub fn dowse(&mut self) {
        self.lit = false;
    }

    /// `CampfireBlock.canLight` + `FlintAndSteelItem` : rallume.
    pub fn light(&mut self) {
        self.lit = true;
    }

    /// Retire et retourne les piles cuites en attente de drop.
    pub fn take_pending_drops(&mut self) -> Vec<ItemStack> {
        std::mem::take(&mut self.pending_drops)
    }

    /// Nombre de piles cuites en attente (diagnostic / tests).
    pub fn pending_drop_count(&self) -> usize {
        self.pending_drops.len()
    }

    /// Vide les 4 slots **et** les items cuits en attente et retourne les piles
    /// (drop à la casse, `CampfireBlock.onRemove` → `Containers.dropContents`).
    pub fn drain(&mut self) -> Vec<ItemStack> {
        let mut out = std::mem::take(&mut self.pending_drops);
        for slot in self.slots.iter_mut() {
            if !slot.is_empty() {
                out.push(*slot);
                *slot = ItemStack::EMPTY;
            }
        }
        out
    }

    /// `CampfireBlockEntity.getCookableRecipe` : recette de cuisson de `stack`
    /// si au moins un slot est libre — retourne la pile produite.
    pub fn get_cookable_recipe(&self, stack: ItemStack) -> Option<ItemStack> {
        if self.slots.iter().all(|s| !s.is_empty()) {
            return None;
        }
        crate::minecraft_data::campfire_result(stack).map(|(out, _)| out)
    }

    /// `CampfireBlockEntity.placeFood` : pose **1 exemplaire** dans le premier
    /// slot libre, `cookingTime = time` (600), progression remise à 0.
    /// `false` si le feu est plein.
    pub fn place_food(&mut self, stack: ItemStack, time: i32) -> bool {
        if stack.is_empty() {
            return false;
        }
        for i in 0..CAMPFIRE_SLOTS {
            if self.slots[i].is_empty() {
                self.cooking_time[i] = time;
                self.cooking_progress[i] = 0;
                self.slots[i] = ItemStack { count: 1, ..stack };
                return true;
            }
        }
        false
    }

    /// Un tick serveur (`getTicker` : `cookTick` si `LIT`, sinon
    /// `cooldownTick`). Retourne le nombre d'aliments arrivés à cuisson ce
    /// tick : l'appelant émet un `GameEvent.BLOCK_CHANGE` par aliment cuit
    /// (`CampfireBlockEntity.cookTick` l.57).
    pub fn tick(&mut self, _pos: Pos) -> usize {
        if self.lit {
            self.cook_tick()
        } else {
            self.cooldown_tick();
            0
        }
    }

    /// `CampfireBlockEntity.cookTick` : incrémente puis, à échéance, met le
    /// résultat en file de drop (`Containers.dropItemStack`) et vide le slot.
    /// Renvoie le nombre de slots terminés ce tick.
    fn cook_tick(&mut self) -> usize {
        let mut cooked = 0usize;
        for i in 0..CAMPFIRE_SLOTS {
            if self.slots[i].is_empty() {
                continue;
            }
            self.cooking_progress[i] += 1;
            if self.cooking_progress[i] >= self.cooking_time[i] {
                let item = self.slots[i];
                let result = crate::minecraft_data::campfire_result(item)
                    .map(|(out, _)| out)
                    .unwrap_or(item);
                if !result.is_empty() {
                    self.pending_drops.push(result);
                }
                self.slots[i] = ItemStack::EMPTY;
                cooked += 1;
            }
        }
        cooked
    }

    /// `CampfireBlockEntity.cooldownTick` : `clamp(progress − 2, 0, time)`,
    /// y compris après cuisson (Vanilla itère tous les slots).
    fn cooldown_tick(&mut self) {
        for i in 0..CAMPFIRE_SLOTS {
            if self.cooking_progress[i] > 0 {
                self.cooking_progress[i] =
                    (self.cooking_progress[i] - BURN_COOL_SPEED).clamp(0, self.cooking_time[i]);
            }
        }
    }
}

// ─────────────────────────── Bloc (`CampfireBlock`) ───────────────────────────

/// Dégâts `in_fire` du feu de camp (`Blocks.java:903` :
/// `new CampfireBlock(true, 1, …)`).
pub const CAMPFIRE_FIRE_DAMAGE: f32 = 1.0;
/// Dégâts `in_fire` du feu de camp des âmes (`Blocks.java:904` : 2).
pub const SOUL_CAMPFIRE_FIRE_DAMAGE: f32 = 2.0;

/// `CampfireBlock.fireDamage` : 1,0 pour `campfire`, 2,0 pour `soul_campfire`.
pub fn fire_damage_of(block: u16) -> f32 {
    if crate::minecraft_data::block_name(block) == "soul_campfire" {
        SOUL_CAMPFIRE_FIRE_DAMAGE
    } else {
        CAMPFIRE_FIRE_DAMAGE
    }
}

/// `CampfireBlock.isLitCampfire` (l.216-218) : feu de camp avec `LIT` vrai.
pub fn is_lit_state(state: u16) -> bool {
    is_campfire_block(block_of_state(state)) && property(state, "lit") == Some("true")
}

/// `CampfireBlock.entityInside` (CampfireBlock.java:84-90) : dégâts `in_fire`
/// d'un feu de camp **allumé** pour une entité vivante sans bottes Frost
/// Walker ; `None` sinon (feu éteint, entité non vivante, Frost Walker).
///
/// Le Java n'appelle **pas** `setRemainingFireTicks` : contrairement à
/// `BaseFireBlock.entityInside` (l.111-121), le feu de camp blesse sans
/// mettre le feu. L'invulnérabilité, l'immunité au feu (source `IS_FIRE` :
/// `Entity.isInvulnerableTo`) et Fire Resistance sont appliquées par la couche
/// `hurt` de l'appelant.
pub fn entity_inside_burn(state: u16, is_living: bool, has_frost_walker: bool) -> Option<f32> {
    if !is_living || has_frost_walker || !is_lit_state(state) {
        return None;
    }
    Some(fire_damage_of(block_of_state(state)))
}

/// `CampfireBlock.canLight` (l.253-257) : feu de camp **non waterloggé** et
/// éteint (`FlintAndSteelItem`/`FireChargeItem`/`DispenseItemBehavior`).
pub fn can_light(state: u16) -> bool {
    if !is_campfire_block(block_of_state(state)) {
        return false;
    }
    property(state, "waterlogged") == Some("false") && property(state, "lit") == Some("false")
}

/// `CampfireBlock.updateShape` (l.111-117) pour un changement du bloc du
/// dessous : `signal_fire = isSmokeSource(below)` (`hay_block`). Appliqué par
/// `world::block::block_neighbor_update` ; renvoie les chunks à re-mailler.
pub fn neighbor_update(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if !is_campfire_block(block_of_state(state)) {
        return Vec::new();
    }
    let below = world.get_block_world(pos.0, pos.1 - 1, pos.2);
    let hay = crate::minecraft_data::block_name(below) == "hay_block";
    let wanted = if hay { "true" } else { "false" };
    if property(state, "signal_fire") == Some(wanted) {
        return Vec::new();
    }
    let Some(next) = state_with_over(state, &[("signal_fire", wanted)]) else {
        return Vec::new();
    };
    let mut dirty = Vec::new();
    edit_world(world, pos, next, &mut dirty);
    dirty
}

/// `CampfireBlock.onProjectileHit` (l.180-186) : un projectile **en feu** qui
/// peut interagir rallume le feu de camp **éteint** et **non waterloggé**
/// (`setBlock(..., 11)` → `lit=true` + `dowse` inverse côté block entity,
/// [`CampfireState::light`]). Retourne `true` si le feu a été rallumé.
pub fn on_projectile_hit(
    world: &mut World,
    pos: Pos,
    is_on_fire: bool,
    may_interact: bool,
) -> bool {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if !is_on_fire || !may_interact {
        return false;
    }
    if !is_campfire_block(block_of_state(state))
        || property(state, "lit") == Some("true")
        || property(state, "waterlogged") == Some("true")
    {
        return false;
    }
    let Some(next) = state_with_over(state, &[("lit", "true")]) else {
        return false;
    };
    world.set_state_world(pos.0, pos.1, pos.2, next);
    let mut campfire = match crate::world::block_entity::take(pos) {
        Some(crate::world::block_entity::BlockEntity::Campfire(c)) => c,
        Some(other) => {
            crate::world::block_entity::store(pos, other);
            CampfireState::new(false)
        }
        None => CampfireState::new(false),
    };
    campfire.light();
    crate::world::block_entity::store(
        pos,
        crate::world::block_entity::BlockEntity::Campfire(campfire),
    );
    true
}

/// `CampfireBlock.getStateForPlacement` (l.104-109) : `facing` = direction du
/// joueur (`BlockPlaceContext.getHorizontalDirection()`, **sans**
/// `getOpposite()` — contrairement aux fourneaux/coffres), `waterlogged` si la
/// case contient de l'eau, `lit = !waterlogged`, `signal_fire` si le bloc en
/// dessous est un foin (`isSmokeSource`).
pub fn state_for_placement(block: u16, facing: &str, in_water: bool, below_is_hay: bool) -> u16 {
    state_with(
        block,
        &[
            ("facing", facing),
            ("waterlogged", if in_water { "true" } else { "false" }),
            ("lit", if in_water { "false" } else { "true" }),
            ("signal_fire", if below_is_hay { "true" } else { "false" }),
        ],
    )
    .unwrap_or_else(|| default_state(block))
}

/// `CampfireBlock.placeLiquid` (l.161-178) : l'eau posée sur un feu de camp
/// encore sec donne `(waterlogged=true, lit=false)` ; `was_lit` indique s'il
/// faut jouer le son d'extinction et lancer les particules de `dowse`.
/// `None` si le bloc n'est pas un feu de camp **non waterloggé** (un bloc
/// déjà mouillé refuse le fluide, comme `placeLiquid`).
pub fn place_liquid(state: u16) -> Option<(u16, bool)> {
    if !is_campfire_block(block_of_state(state)) || property(state, "waterlogged") != Some("false")
    {
        return None;
    }
    let was_lit = property(state, "lit") == Some("true");
    let next = state_with_over(state, &[("waterlogged", "true"), ("lit", "false")])?;
    Some((next, was_lit))
}

/// Sons d'extinction par l'eau en attente (`entity.generic.extinguish_fire`) :
/// le tick de fluides et la pose au seau n'ont pas accès à l'audio — drainés
/// par `App::apply_block_entity_effects` (même patron que `pending_drops`).
static PENDING_DOWSE_SOUNDS: Mutex<Vec<Pos>> = Mutex::new(Vec::new());

/// Retire et retourne les positions d'extinction à sonoriser (l'eau).
pub fn take_dowse_sound_positions() -> Vec<Pos> {
    std::mem::take(&mut *PENDING_DOWSE_SOUNDS.lock().unwrap_or_else(|e| e.into_inner()))
}

/// `CampfireBlock.placeLiquid` appliqué au monde : état
/// (`waterlogged=true, lit=false`), `dowse()` du block entity et son
/// d'extinction en file si le feu était allumé. Retourne `Some(was_lit)` si
/// le feu de camp a bien été waterloggé — branché par
/// `waterlog::set_waterlogged`.
pub fn apply_water_placement(world: &mut World, pos: Pos, dirty: &mut Vec<ChunkKey>) -> Option<bool> {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let (next, was_lit) = place_liquid(state)?;
    edit_world(world, pos, next, dirty);
    let mut campfire = match crate::world::block_entity::take(pos) {
        Some(crate::world::block_entity::BlockEntity::Campfire(c)) => c,
        Some(other) => {
            crate::world::block_entity::store(pos, other);
            CampfireState::new(was_lit)
        }
        None => CampfireState::new(was_lit),
    };
    campfire.dowse();
    crate::world::block_entity::store(
        pos,
        crate::world::block_entity::BlockEntity::Campfire(campfire),
    );
    if was_lit {
        PENDING_DOWSE_SOUNDS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(pos);
    }
    Some(was_lit)
}

/// Vrai si la pile est une **pelle** (`ShovelItem` : `<tier>_shovel` →
/// `ToolKind::Shovel`) : c'est l'item qui déclenche la branche
/// `ShovelItem.useOn` (ShovelItem.java:41-48) d'extinction du feu de camp.
pub fn is_shovel(stack: ItemStack) -> bool {
    crate::inventory::tool_info(stack)
        .is_some_and(|tool| tool.kind == crate::inventory::ToolKind::Shovel)
}

/// Offset (relatif à l'origine du bloc) de la colonne de fumée d'un slot de
/// cuisson (`CampfireBlockEntity.particleTick`, 2ᵉ boucle, l.93-107) :
/// `Direction.from2DDataValue(floorMod(slot + facing.get2DDataValue(), 4))`
/// puis `0,5 − step × 0,3125 + step(horaire) × 0,3125` sur X/Z, `0,5` sur Y.
/// `None` si le bloc n'a pas de propriété `facing` horizontale.
pub fn cooking_smoke_column(state: u16, slot: usize) -> Option<[f32; 3]> {
    // `Direction.get2DDataValue` (Direction.java:25-31) : sud=0, ouest=1,
    // nord=2, est=3 ; `from2DDataValue` itère dans cet ordre (l.383-385).
    let facing = match property(state, "facing")? {
        "south" => 0,
        "west" => 1,
        "north" => 2,
        "east" => 3,
        _ => return None,
    };
    let direction = (slot + facing) % 4;
    let (step_x, step_z) = match direction {
        0 => (0, 1),  // SOUTH
        1 => (-1, 0), // WEST
        2 => (0, -1), // NORTH
        _ => (1, 0),  // EAST
    };
    // `Direction.getClockWise` (l.216-234) : nord→est, sud→ouest,
    // ouest→nord, est→sud.
    let (cw_x, cw_z) = match direction {
        0 => (-1, 0), // SOUTH → WEST
        1 => (0, -1), // WEST → NORTH
        2 => (1, 0),  // NORTH → EAST
        _ => (0, 1),  // EAST → SOUTH
    };
    Some([
        0.5 - step_x as f32 * 0.3125 + cw_x as f32 * 0.3125,
        0.5,
        0.5 - step_z as f32 * 0.3125 + cw_z as f32 * 0.3125,
    ])
}

// ─────────────────────────── Persistance (i64) ───────────────────────────────

/// Écrit les compteurs dans `data` (`to_saved` ; les slots passent par
/// `slots_to_saved`, les drops en attente ne sont pas persistés).
pub fn save_data(state: &CampfireState, data: &mut std::collections::HashMap<String, i64>) {
    data.insert("lit".to_string(), state.lit as i64);
    for i in 0..CAMPFIRE_SLOTS {
        data.insert(format!("progress_{i}"), state.cooking_progress[i] as i64);
        data.insert(format!("time_{i}"), state.cooking_time[i] as i64);
    }
}

/// Relit l'état depuis `data` (`from_saved`).
pub fn load_data(data: &std::collections::HashMap<String, i64>) -> CampfireState {
    let mut state = CampfireState::default();
    state.lit = data.get("lit").copied().unwrap_or(1) != 0;
    for i in 0..CAMPFIRE_SLOTS {
        state.cooking_progress[i] = data.get(&format!("progress_{i}")).copied().unwrap_or(0) as i32;
        state.cooking_time[i] = data.get(&format!("time_{i}")).copied().unwrap_or(0) as i32;
    }
    state
}

// ─────────────────────────── Sérialisation Anvil ────────────────────────────

/// Sérialise un feu de camp au format `CampfireBlockEntity` 1.20.1.
///
/// `original` (NBT brut, `id` `minecraft:campfire`/`minecraft:soul_campfire`)
/// est réutilisé quand il correspond : champs inconnus conservés et piles
/// inchangées gardées **telles quelles** (enchantements, nom, `Damage`…).
/// `Items`, `CookingTimes` et `CookingTotalTimes` reflètent l'état moteur.
/// `default_id` n'est utilisé que pour un feu de camp créé par le moteur.
pub fn to_anvil(
    original: Option<&mc_anvil::nbt::Tag>,
    state: &CampfireState,
    default_id: &str,
    x: i32,
    y: i32,
    z: i32,
) -> mc_anvil::nbt::Tag {
    use mc_anvil::nbt::{Tag, Tag::*};

    let original_id = original
        .and_then(|tag| tag.get("id"))
        .and_then(Tag::as_str)
        .filter(|id| matches!(*id, "minecraft:campfire" | "minecraft:soul_campfire"));
    let id = original_id.unwrap_or(default_id);
    let mut tag = if original_id.is_some() {
        original.cloned().unwrap_or_else(|| Compound(Vec::new()))
    } else {
        Compound(Vec::new())
    };
    tag.set("id", String(id.to_string()));
    tag.set("x", Int(x));
    tag.set("y", Int(y));
    tag.set("z", Int(z));

    let raw_items = original
        .and_then(|tag| tag.get("Items"))
        .and_then(Tag::as_list)
        .map(|list| list.to_vec())
        .unwrap_or_default();
    let mut items = Vec::new();
    for (slot, stack) in state.slots.iter().enumerate() {
        if stack.is_empty() {
            continue;
        }
        let Some(name) = stack_name(stack) else {
            continue;
        };
        let java_id = format!("minecraft:{name}");
        // Pile inchangée au même slot : conserver son compound brut.
        if let Some(raw) = raw_items.iter().find(|item| {
            item.get("Slot").and_then(tag_i32) == Some(slot as i32)
                && item.get("id").and_then(Tag::as_str) == Some(java_id.as_str())
        }) {
            items.push(raw.clone());
            continue;
        }
        let mut entries = vec![
            ("Slot".to_string(), Byte(slot as i8)),
            ("id".to_string(), String(java_id)),
            ("Count".to_string(), Byte(stack.count.min(127) as i8)),
        ];
        if stack.damage != 0 {
            entries.push(("Damage".to_string(), Int(stack.damage as i32)));
        }
        items.push(Compound(entries));
    }
    tag.set(
        "Items",
        List {
            elem_type: 10,
            items,
        },
    );
    tag.set(
        "CookingTimes",
        List {
            elem_type: 3,
            items: state
                .cooking_progress
                .iter()
                .map(|value| Int(*value))
                .collect(),
        },
    );
    tag.set(
        "CookingTotalTimes",
        List {
            elem_type: 3,
            items: state.cooking_time.iter().map(|value| Int(*value)).collect(),
        },
    );
    tag
}

fn stack_name(stack: &ItemStack) -> Option<&'static str> {
    if stack.item {
        crate::minecraft_data::item_name_by_id(stack.id as u32)
    } else {
        let name = crate::minecraft_data::block_name(stack.id);
        (!name.is_empty() && name != "?").then_some(name)
    }
}

/// Entier NBT acceptant `Byte`/`Short`/`Int` (Vanilla écrit `Slot` en `Byte`).
fn tag_i32(tag: &mc_anvil::nbt::Tag) -> Option<i32> {
    use mc_anvil::nbt::Tag;
    match tag {
        Tag::Byte(v) => Some(i32::from(*v)),
        Tag::Short(v) => Some(i32::from(*v)),
        Tag::Int(v) => Some(*v),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn item(name: &str, count: u8) -> ItemStack {
        ItemStack::new_item(crate::minecraft_data::item_id_u16(name).expect(name), count)
    }

    /// Cuisson en **600 ticks** : le résultat sort en file de drop (jamais dans
    /// le slot) et le slot est vidé.
    #[test]
    fn cooks_in_600_ticks_and_drops_the_result() {
        data();
        let pos = (2000, 64, 2000);
        let mut c = CampfireState::new(true);
        assert!(c.place_food(item("beef", 1), CAMPFIRE_COOK_TIME));
        assert_eq!(
            c.slots[0].id,
            crate::minecraft_data::item_id_u16("beef").unwrap()
        );
        assert_eq!(c.cooking_time[0], 600);
        for _ in 0..599 {
            c.tick(pos);
        }
        assert_eq!(c.cooking_progress[0], 599);
        assert_eq!(c.pending_drop_count(), 0, "rien avant le 600e tick");
        c.tick(pos);
        assert!(c.slots[0].is_empty(), "slot vidé après cuisson");
        let dropped = c.take_pending_drops();
        assert_eq!(dropped.len(), 1);
        let cooked = crate::minecraft_data::item_id_u16("cooked_beef").unwrap();
        assert_eq!(dropped[0].id, cooked, "bœuf → bœuf cuit (campfire_cooking)");
        assert!(dropped[0].item);
        assert_eq!(dropped[0].count, 1);
        assert_eq!(c.pending_drop_count(), 0, "file vidée par le drain");
    }

    /// Éteint : la progression **refroidit** de 2/tick, sans cuire.
    #[test]
    fn unlit_campfire_cools_instead_of_cooking() {
        data();
        let pos = (2100, 64, 2100);
        let mut c = CampfireState::new(true);
        assert!(c.place_food(item("beef", 1), CAMPFIRE_COOK_TIME));
        for _ in 0..10 {
            c.tick(pos);
        }
        assert_eq!(c.cooking_progress[0], 10);
        c.dowse();
        assert!(!c.is_lit());
        c.tick(pos);
        assert_eq!(c.cooking_progress[0], 8, "−2 par tick");
        for _ in 0..100 {
            c.tick(pos);
        }
        assert_eq!(c.cooking_progress[0], 0, "borné à 0");
        assert_eq!(
            c.slots[0].id,
            crate::minecraft_data::item_id_u16("beef").unwrap()
        );
        assert_eq!(c.pending_drop_count(), 0, "aucune cuisson éteint");
        c.light();
        for _ in 0..600 {
            c.tick(pos);
        }
        assert!(c.slots[0].is_empty());
        assert_eq!(c.take_pending_drops().len(), 1);
    }

    /// `placeFood` : 4 slots au plus, `getCookableRecipe` refuse quand plein
    /// ou sans recette.
    #[test]
    fn place_food_fills_four_slots_only() {
        data();
        let beef = item("beef", 3);
        let mut c = CampfireState::new(true);
        assert!(c.get_cookable_recipe(beef).is_some(), "bœuf cookable");
        for i in 0..4 {
            assert!(c.place_food(beef, CAMPFIRE_COOK_TIME), "slot {i}");
            assert_eq!(c.slots[i].count, 1, "1 exemplaire posé");
        }
        assert!(!c.place_food(beef, CAMPFIRE_COOK_TIME), "feu plein");
        assert!(
            c.get_cookable_recipe(beef).is_none(),
            "plein → plus de recette"
        );
        // La pierre n'est pas une recette de feu de camp.
        assert!(c.get_cookable_recipe(ItemStack::new(1, 1)).is_none());
    }

    /// Vanilla `orElse(itemstack)` : un item **sans recette** posé par NBT
    /// (impossible via `use`) cuit et retombe tel quel.
    #[test]
    fn item_without_recipe_drops_itself() {
        let pos = (2200, 64, 2200);
        let mut c = CampfireState::new(true);
        assert!(c.place_food(ItemStack::new(1, 1), 10));
        for _ in 0..10 {
            c.tick(pos);
        }
        assert_eq!(c.take_pending_drops(), vec![ItemStack::new(1, 1)]);
    }

    #[test]
    fn campfire_block_predicate_and_drain() {
        data();
        assert!(is_campfire_block(
            crate::minecraft_data::id_by_name("campfire").unwrap()
        ));
        assert!(is_campfire_block(
            crate::minecraft_data::id_by_name("soul_campfire").unwrap()
        ));
        assert!(!is_campfire_block(crate::world::chunk::BLOCK_FURNACE));
        assert_eq!(
            campfire_block_id(),
            crate::minecraft_data::id_by_name("campfire")
        );

        let mut c = CampfireState::new(true);
        c.slots[1] = item("beef", 1);
        c.slots[3] = ItemStack::new(1, 2);
        c.pending_drops.push(item("cooked_beef", 1));
        let dropped = c.drain();
        assert_eq!(dropped.len(), 3, "slots + items cuits en attente");
        assert!(c.slots.iter().all(|s| s.is_empty()));
        assert_eq!(c.pending_drop_count(), 0);
    }

    #[test]
    fn persistence_round_trip() {
        data();
        let mut c = CampfireState::new(false);
        c.slots[0] = item("beef", 1);
        c.cooking_progress[0] = 123;
        c.cooking_time[0] = 600;
        let mut data = std::collections::HashMap::new();
        save_data(&c, &mut data);
        let back = load_data(&data);
        assert!(!back.lit);
        assert_eq!(back.cooking_progress[0], 123);
        assert_eq!(back.cooking_time[0], 600);
        // `data` vide → défauts (allumé, comme le blockstate par défaut).
        assert_eq!(
            load_data(&std::collections::HashMap::new()),
            CampfireState::default()
        );
    }

    fn raw_campfire() -> mc_anvil::nbt::Tag {
        use mc_anvil::nbt::Tag;
        Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:soul_campfire".into()),
            ),
            ("x".to_string(), Tag::Int(10)),
            ("y".to_string(), Tag::Int(64)),
            ("z".to_string(), Tag::Int(-3)),
            (
                "Items".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![Tag::Compound(vec![
                        ("Slot".to_string(), Tag::Byte(0)),
                        ("id".to_string(), Tag::String("minecraft:beef".into())),
                        ("Count".to_string(), Tag::Byte(1)),
                        ("CustomName".to_string(), Tag::String("brut".into())),
                    ])],
                },
            ),
            (
                "CookingTimes".to_string(),
                Tag::List {
                    elem_type: 3,
                    items: vec![Tag::Int(5), Tag::Int(0), Tag::Int(0), Tag::Int(0)],
                },
            ),
            (
                "CookingTotalTimes".to_string(),
                Tag::List {
                    elem_type: 3,
                    items: vec![Tag::Int(600), Tag::Int(0), Tag::Int(0), Tag::Int(0)],
                },
            ),
            ("UnknownField".to_string(), Tag::String("gardé".into())),
        ])
    }

    /// Pile inchangée : compound brut conservé ; les compteurs reflètent
    /// l'état moteur et l'id source (`soul_campfire`) est préservé.
    #[test]
    fn campfire_serializer_preserves_raw_items_and_id() {
        data();
        let raw = raw_campfire();
        let mut state = CampfireState::new(true);
        state.slots[0] = item("beef", 1);
        state.cooking_progress = [42, 0, 0, 0];
        state.cooking_time = [600, 0, 0, 0];

        let out = to_anvil(Some(&raw), &state, "minecraft:campfire", 10, 64, -3);
        assert_eq!(
            out.get("id").and_then(mc_anvil::nbt::Tag::as_str),
            Some("minecraft:soul_campfire")
        );
        assert_eq!(
            out.get("UnknownField").and_then(mc_anvil::nbt::Tag::as_str),
            Some("gardé")
        );
        let items = out
            .get("Items")
            .and_then(mc_anvil::nbt::Tag::as_list)
            .unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(
            items[0]
                .get("CustomName")
                .and_then(mc_anvil::nbt::Tag::as_str),
            Some("brut"),
            "compound d'item brut conservé"
        );
        let times = out
            .get("CookingTimes")
            .and_then(mc_anvil::nbt::Tag::as_list)
            .unwrap();
        assert_eq!(times[0].as_i32(), Some(42), "progression moteur réécrite");
        let totals = out
            .get("CookingTotalTimes")
            .and_then(mc_anvil::nbt::Tag::as_list)
            .unwrap();
        assert_eq!(totals[0].as_i32(), Some(600));
    }

    /// Feu de camp créé par le moteur : template Vanilla complet.
    #[test]
    fn campfire_serializer_creates_minimal_template() {
        data();
        let mut state = CampfireState::new(true);
        state.slots[1] = item("beef", 1);
        state.cooking_progress[1] = 7;
        state.cooking_time[1] = 600;
        let out = to_anvil(None, &state, "minecraft:campfire", 1, 2, 3);
        assert_eq!(
            out.get("id").and_then(mc_anvil::nbt::Tag::as_str),
            Some("minecraft:campfire")
        );
        let items = out
            .get("Items")
            .and_then(mc_anvil::nbt::Tag::as_list)
            .unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(
            items[0].get("Slot").and_then(mc_anvil::nbt::Tag::as_i8),
            Some(1)
        );
        assert_eq!(
            items[0].get("id").and_then(mc_anvil::nbt::Tag::as_str),
            Some("minecraft:beef")
        );
    }

    // ─────────────────────── Bloc (`CampfireBlock`) ──────────────────────────

    fn state_of(name: &str) -> u16 {
        let block = crate::minecraft_data::id_by_name(name).unwrap();
        state_for_placement(block, "north", false, false)
    }

    /// `CampfireBlock.entityInside` : 1,0 (`campfire`) / 2,0 (`soul_campfire`)
    /// dégâts `in_fire` si allumé + vivant sans Frost Walker, rien sinon.
    #[test]
    fn entity_inside_burn_selon_lit_vivant_et_frost_walker() {
        data();
        let lit = state_of("campfire");
        let soul_lit = state_of("soul_campfire");
        let unlit = state_with_over(lit, &[("lit", "false")]).unwrap();
        assert_eq!(entity_inside_burn(lit, true, false), Some(CAMPFIRE_FIRE_DAMAGE));
        assert_eq!(
            entity_inside_burn(soul_lit, true, false),
            Some(SOUL_CAMPFIRE_FIRE_DAMAGE)
        );
        assert_eq!(entity_inside_burn(unlit, true, false), None, "feu éteint");
        assert_eq!(entity_inside_burn(lit, false, false), None, "non vivant");
        assert_eq!(entity_inside_burn(lit, true, true), None, "Frost Walker");
        // Un bloc qui n'est pas un feu de camp ne brûle pas (même allumé).
        let lit_furnace =
            state_with_over(default_state(crate::world::chunk::BLOCK_FURNACE), &[("lit", "true")])
                .unwrap();
        assert_eq!(entity_inside_burn(lit_furnace, true, false), None);
        // Aucun embrasement : `CampfireBlock.entityInside` n'appelle pas
        // `setRemainingFireTicks` (contrairement à `BaseFireBlock`).
        assert_eq!(fire_damage_of(crate::minecraft_data::id_by_name("campfire").unwrap()), 1.0);
        assert_eq!(
            fire_damage_of(crate::minecraft_data::id_by_name("soul_campfire").unwrap()),
            2.0
        );
    }

    /// `ShovelItem.useOn` : seules les pelles (`ToolKind::Shovel`) éteignent le
    /// feu de camp, et `dowse` conserve les items posés et les drops en
    /// attente (la cuisson refroidit ensuite, jamais vidée par l'extinction).
    #[test]
    fn extinction_a_la_pelle_tool_kind_shovel_conserve_items_et_drops() {
        data();
        for name in [
            "wooden_shovel",
            "stone_shovel",
            "iron_shovel",
            "golden_shovel",
            "diamond_shovel",
            "netherite_shovel",
        ] {
            assert!(is_shovel(item(name, 1)), "{name} est une pelle");
        }
        for name in [
            "iron_pickaxe",
            "iron_axe",
            "iron_hoe",
            "iron_sword",
            "flint_and_steel",
            "beef",
        ] {
            assert!(!is_shovel(item(name, 1)), "{name} n'est pas une pelle");
        }
        assert!(
            !is_shovel(ItemStack::new(1, 1)),
            "une pile de bloc n'est pas une pelle"
        );

        let pos = (2300, 64, 2300);
        let mut c = CampfireState::new(true);
        assert!(c.place_food(item("beef", 1), CAMPFIRE_COOK_TIME));
        for _ in 0..10 {
            c.tick(pos);
        }
        c.pending_drops.push(item("cooked_beef", 1));
        c.dowse();
        assert!(!c.is_lit(), "`CampfireBlock.dowse` + `lit=false`");
        assert_eq!(
            c.slots[0].id,
            crate::minecraft_data::item_id_u16("beef").unwrap(),
            "l'item posé est conservé"
        );
        assert_eq!(c.cooking_progress[0], 10, "progression conservée");
        assert_eq!(c.pending_drop_count(), 1, "drop cuit conservé");
        c.tick(pos);
        assert_eq!(c.cooking_progress[0], 8, "refroidissement de 2/tick");
    }

    fn empty_world(seed: u32) -> World {
        let mut world = World::with_seed(seed);
        world
            .chunks
            .insert((0, 0), std::sync::Arc::new(Mutex::new(crate::world::chunk::Chunk::new(0, 0))));
        world
    }

    /// `CampfireBlock.placeLiquid` : l'eau waterlogue **et** éteint le feu de
    /// camp (`waterlogged=true, lit=false`), éteint le block entity miroir et
    /// met le son d'extinction en file ; le rallumage est refusé tant que le
    /// feu est waterloggé (`canLight`) et redevient possible après retrait de
    /// l'eau.
    #[test]
    fn extinction_par_eau_waterlogue_eteint_conserve_et_bloque_le_rallumage() {
        data();
        let _guard = crate::world::block_entity::test_lock();
        let mut world = empty_world(21);
        let pos = (8, 300, 8);
        let state = state_for_placement(campfire_block_id().unwrap(), "north", false, false);
        world.set_state_world(pos.0, pos.1, pos.2, state);
        let mut c = CampfireState::new(true);
        assert!(c.place_food(item("beef", 1), CAMPFIRE_COOK_TIME));
        for _ in 0..10 {
            c.tick(pos);
        }
        crate::world::block_entity::store(pos, crate::world::block_entity::BlockEntity::Campfire(c));

        // Entrée réelle : `waterlog::set_waterlogged` → `placeLiquid`.
        let dirty = crate::world::block::waterlog::set_waterlogged(&mut world, pos, true);
        assert_eq!(take_dowse_sound_positions(), vec![pos]);
        assert!(!dirty.is_empty(), "chunk marqué sale");
        let wet = world.get_state_world(pos.0, pos.1, pos.2);
        assert_eq!(property(wet, "waterlogged"), Some("true"));
        assert_eq!(property(wet, "lit"), Some("false"));
        match crate::world::block_entity::get(pos) {
            Some(crate::world::block_entity::BlockEntity::Campfire(c)) => {
                assert!(!c.is_lit(), "block entity éteint (`dowse`)");
                assert_eq!(
                    c.slots[0].id,
                    crate::minecraft_data::item_id_u16("beef").unwrap(),
                    "l'item cuit est conservé"
                );
                assert_eq!(c.cooking_progress[0], 10, "progression conservée");
            }
            other => panic!("feu de camp attendu, obtenu {other:?}"),
        }
        // Une eau supplémentaire ne change plus rien (`placeLiquid` refuse).
        assert!(crate::world::block::waterlog::set_waterlogged(&mut world, pos, true).is_empty());
        assert!(take_dowse_sound_positions().is_empty(), "pas de second son");
        // `canLight` refuse tant que le feu est waterloggé.
        assert!(!can_light(world.get_state_world(pos.0, pos.1, pos.2)));
        // Retrait de l'eau (`pickupBlock` : `lit` reste faux) → rallumable ;
        // après `light()`, la cuisson reprend (relumage).
        let drained =
            state_with_over(wet, &[("waterlogged", "false")]).unwrap();
        world.set_state_world(pos.0, pos.1, pos.2, drained);
        assert!(can_light(drained), "rallumable une fois sec");
        if let Some(crate::world::block_entity::BlockEntity::Campfire(mut c)) =
            crate::world::block_entity::take(pos)
        {
            c.light();
            for _ in 0..600 {
                c.tick(pos);
            }
            assert!(c.slots[0].is_empty(), "recuite après rallumage");
            assert_eq!(c.take_pending_drops().len(), 1);
        } else {
            panic!("feu de camp attendu");
        }
        crate::world::block_entity::forget(pos);
    }

    /// `CampfireBlock.placeLiquid` sur un feu déjà éteint : waterlogging sans
    /// son (`was_lit` faux).
    #[test]
    fn extinction_par_eau_d_un_feu_deja_eteint_sans_son() {
        data();
        let _guard = crate::world::block_entity::test_lock();
        let mut world = empty_world(22);
        let pos = (8, 300, 8);
        let state = state_for_placement(campfire_block_id().unwrap(), "north", true, false);
        world.set_state_world(pos.0, pos.1, pos.2, state);
        assert_eq!(property(state, "lit"), Some("false"), "posé dans l'eau");
        let dirty = crate::world::block::waterlog::set_waterlogged(&mut world, pos, true);
        assert!(dirty.is_empty(), "déjà waterloggé : rien à faire");
        assert!(take_dowse_sound_positions().is_empty(), "aucun son");
        crate::world::block_entity::forget(pos);
    }

    /// `getStateForPlacement` : dans l'eau → `waterlogged=true, lit=false` ;
    /// `signal_fire` si le bloc en dessous est du foin ; `facing` = direction
    /// du joueur (**sans** `getOpposite()`).
    #[test]
    fn pose_dans_leau_eteint_le_feu_et_signal_fire_sur_foin() {
        data();
        let campfire = campfire_block_id().unwrap();
        let wet = state_for_placement(campfire, "east", true, true);
        assert_eq!(property(wet, "facing"), Some("east"));
        assert_eq!(property(wet, "waterlogged"), Some("true"));
        assert_eq!(property(wet, "lit"), Some("false"));
        assert_eq!(property(wet, "signal_fire"), Some("true"));
        let dry = state_for_placement(campfire, "north", false, false);
        assert_eq!(property(dry, "facing"), Some("north"));
        assert_eq!(property(dry, "waterlogged"), Some("false"));
        assert_eq!(property(dry, "lit"), Some("true"), "posé hors de l'eau");
        assert_eq!(property(dry, "signal_fire"), Some("false"));
    }

    /// Colonnes de fumée de cuisson (`CampfireBlockEntity.particleTick`,
    /// 2ᵉ boucle) : les 4 slots donnent les 4 extrémités des bûches, à
    /// `0,3125` du centre, et tournent avec le `facing`.
    #[test]
    fn colonnes_de_fumee_des_quatre_slots_tournent_avec_le_facing() {
        data();
        let north = state_of("campfire");
        assert_eq!(
            (0..4)
                .map(|slot| cooking_smoke_column(north, slot))
                .collect::<Vec<_>>(),
            vec![
                Some([0.8125, 0.5, 0.8125]),
                Some([0.1875, 0.5, 0.8125]),
                Some([0.1875, 0.5, 0.1875]),
                Some([0.8125, 0.5, 0.1875]),
            ],
            "facing=north"
        );
        let east = state_for_placement(campfire_block_id().unwrap(), "east", false, false);
        assert_eq!(
            cooking_smoke_column(east, 0),
            cooking_smoke_column(north, 1),
            "facing=east : rotation d'un cran"
        );
        assert_eq!(cooking_smoke_column(east, 3), cooking_smoke_column(north, 0));
        // Bloc sans `facing` horizontal : pas de colonne.
        assert_eq!(
            cooking_smoke_column(default_state(crate::minecraft_data::id_by_name("stone").unwrap()), 0),
            None
        );
    }

    /// `CampfireBlock.updateShape` : `signal_fire` suit la présence de foin
    /// sous le feu de camp quand le voisin du dessous change.
    #[test]
    fn signal_fire_suit_le_foin_dessous() {
        data();
        let _guard = crate::world::block_entity::test_lock();
        let mut world = empty_world(27);
        let pos = (8, 300, 8);
        let campfire = campfire_block_id().unwrap();
        let hay = crate::minecraft_data::id_by_name("hay_block").unwrap();
        let state = state_for_placement(campfire, "north", false, false);
        world.set_state_world(pos.0, pos.1, pos.2, state);
        // L'édition du voisin du dessous passe par `queue_neighbor_update`
        // (traitement immédiat hors tick) → `block_neighbor_update` → `updateShape`.
        world.set_block_world(pos.0, pos.1 - 1, pos.2, hay);
        assert_eq!(
            property(world.get_state_world(pos.0, pos.1, pos.2), "signal_fire"),
            Some("true")
        );
        world.set_block_world(pos.0, pos.1 - 1, pos.2, crate::world::chunk::BLOCK_STONE);
        assert_eq!(
            property(world.get_state_world(pos.0, pos.1, pos.2), "signal_fire"),
            Some("false")
        );
    }

    /// `CampfireBlock.onProjectileHit` : un projectile en feu rallume un feu
    /// éteint non waterloggé ; un projectile non en feu, un feu déjà allumé,
    /// un feu waterloggé ou `mayInteract=false` ne changent rien.
    #[test]
    fn projectile_en_feu_rallume_un_feu_eteint() {
        data();
        let _guard = crate::world::block_entity::test_lock();
        let mut world = empty_world(28);
        let pos = (8, 300, 8);
        let campfire = campfire_block_id().unwrap();
        let dry_unlit = state_with_over(
            state_for_placement(campfire, "north", false, false),
            &[("lit", "false")],
        )
        .unwrap();
        world.set_state_world(pos.0, pos.1, pos.2, dry_unlit);
        crate::world::block_entity::store(
            pos,
            crate::world::block_entity::BlockEntity::Campfire(CampfireState::new(false)),
        );
        assert!(!on_projectile_hit(&mut world, pos, false, true));
        assert!(!on_projectile_hit(&mut world, pos, true, false));
        assert!(on_projectile_hit(&mut world, pos, true, true));
        assert_eq!(property(world.get_state_world(pos.0, pos.1, pos.2), "lit"), Some("true"));
        match crate::world::block_entity::get(pos) {
            Some(crate::world::block_entity::BlockEntity::Campfire(c)) => {
                assert!(c.is_lit())
            }
            other => panic!("feu de camp attendu, obtenu {other:?}"),
        }
        // Feu déjà allumé : pas de nouvelle action.
        assert!(!on_projectile_hit(&mut world, pos, true, true));
        // Waterloggé : refusé même éteint.
        let wet = state_with_over(dry_unlit, &[("waterlogged", "true")]).unwrap();
        world.set_state_world(pos.0, pos.1, pos.2, wet);
        assert!(!on_projectile_hit(&mut world, pos, true, true));
        crate::world::block_entity::forget(pos);
    }
    /// `CampfireBlockEntity.cookTick` : `tick` retourne le nombre d'aliments
    /// terminés (0 avant échéance, 1 par slot cuit) ; avec le monde,
    /// `tick_all_with_world` émet un `GameEvent.BLOCK_CHANGE` par aliment cuit.
    #[test]
    fn cuisson_retourne_le_nombre_cuit_et_emet_block_change() {
        data();
        let _guard = crate::world::block_entity::test_lock();
        let pos = (11, 300, 11);
        let mut state = CampfireState::new(true);
        assert_eq!(state.tick(pos), 0, "rien sans aliment");
        assert!(state.place_food(item("beef", 1), 2));
        assert_eq!(state.tick(pos), 0, "progression 1/2");
        assert_eq!(state.tick(pos), 1, "aliment cuit au 2e tick");
        assert_eq!(state.tick(pos), 0, "slot vide ensuite");

        // Même chose via le tick avec monde : événement BLOCK_CHANGE (fréquence
        // 11, vibration journalisée) au centre du feu de camp.
        let mut world = empty_world(29);
        let campfire = campfire_block_id().unwrap();
        world.set_block_world(pos.0, pos.1, pos.2, campfire);
        let mut state = CampfireState::new(true);
        assert!(state.place_food(item("porkchop", 1), 1));
        crate::world::block_entity::store(
            pos,
            crate::world::block_entity::BlockEntity::Campfire(state),
        );
        world.vibration_log.clear();
        crate::world::block_entity::tick_all_with_world(&mut world);
        let events: Vec<_> = world
            .vibration_log
            .iter()
            .filter(|(_, ev, src)| {
                *ev == crate::world::game_event::GameEvent::BlockChange
                    && src[0].floor() as i32 == pos.0
                    && src[1].floor() as i32 == pos.1
                    && src[2].floor() as i32 == pos.2
            })
            .collect();
        assert_eq!(events.len(), 1, "un BLOCK_CHANGE par aliment cuit");
        let dropped: Vec<_> = crate::world::block_entity::drain_campfire_drops()
            .into_iter()
            .filter(|(p, _)| *p == pos)
            .collect();
        assert_eq!(dropped.len(), 1, "porc cuit déposé");
        crate::world::block_entity::forget(pos);
    }
}
