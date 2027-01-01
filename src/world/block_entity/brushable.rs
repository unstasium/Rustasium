// world/block_entity/brushable.rs - Blocs suspects à brosser (`BrushableBlock`,
// `BrushableBlockEntity`, Minecraft 1.20.1).
//
// Portage de `mcp_reborn/.../world/level/block/BrushableBlock.java`,
// `world/level/block/entity/BrushableBlockEntity.java` et `world/item/BrushItem.java` :
//   · blocs `suspicious_sand` / `suspicious_gravel` : propriété de blockstate
//     `dusted` 0..3 (déjà présente dans `blocks.json` Prismarine, défaut 0) ;
//   · état block entity : `brush_count` (0..10), `brush_count_resets_at_tick`,
//     `cooldown_ends_at_tick` (10 ticks), `hit_direction`, `item` (loot tirée
//     au 1er brossage) et `loot_table`/`loot_table_seed` ;
//   · `brush(gameTime, player, face)` : fixe `hit_direction` au 1er appel,
//     repousse le reset de 40 ticks, respecte le cooldown de 10 ticks, tire
//     la loot table au premier brossage accepté, incrémente `brush_count`,
//     met à jour `dusted` (`completion_state` : 0→0, 1..2→1, 3..5→2, ≥6→3) ;
//     au 10e brossage : lâche le contenu puis remplace le bloc par `sand`
//     (`suspicious_sand`) ou `gravel` (`suspicious_gravel`) ;
//   · `checkReset()` (tick planifié) : tous les 40 ticks sans brossage,
//     `brush_count = max(0, brush_count - 2)`, `dusted` recalculé, puis
//     re-planification 4 ticks plus tard tant que `brush_count > 0` ; à 0,
//     `hit_direction` et compteurs remis à zéro ;
//   · `dropContent` : position Vanilla exacte
//     (`blockpos.relative(hitDirection, 1)`, `x/z = +0.5`, `y = +0.625` =
//     centre du bloc voisin + `height/2`), pile `split(nextInt(21) + 10)`,
//     vitesse initiale nulle.
//
// Tables de butin : en 1.20.1 il n'existe **pas** de table par défaut
// `archaeology/suspicious_sand`/`archaeology/suspicious_gravel` ; les blocs
// générés portent `LootTable` dans leur block entity
// (`archaeology/ocean_ruin_warm`, `archaeology/ocean_ruin_cold`,
// `archaeology/desert_pyramid`, `archaeology/desert_well`,
// `archaeology/trail_ruins_common`, `archaeology/trail_ruins_rare`). Un bloc
// posé par le joueur n'a **aucune** table : le brossage ne lâche rien mais
// transforme quand même le bloc (`sand`/`gravel`). Une table inconnue ou
// absente est signalée et donne une pile vide (jamais de panic).
//
// Écarts documentés :
//   · le RNG de tirage du moteur est xorshift32 (`crate::minecraft_data::loot`
//     travaille sur `&mut u32`) alors que Vanilla utilise `RandomSource` (LCG
//     48 bits) : une même `LootTableSeed` donne un résultat **déterministe**
//     dans le moteur mais pas forcément le même item que Java ;
//   · `Player.getLuck()` est transmis par l'app (`App::player_luck()` →
//     `brush_world` → `LootContext::with_luck`) ; `CriteriaTriggers.GENERATE_LOOT`
//     n'est pas déclenché ;
//   · le compteur/cooldown sont transitoires chez Vanilla (`saveAdditional`
//     n'écrit que `LootTable`/`LootTableSeed` ou `item`). La sauvegarde native
//     `block_entities.json` conserve aussi compteurs, `hit_direction` et seed
//     (aucune perte de progression dans un monde moteur) ; l'export Java suit
//     `saveAdditional` pour `LootTable`/`LootTableSeed`/`item` et écrit
//     `hit_direction` **si connu** (champ que `BrushableBlockEntity.load`
//     Vanilla accepte, normalement réservé à la synchronisation réseau) ;
//   · **blocs suspects qui tombent** : `BrushableBlock` implémente `Fallable`
//     (`onPlace`/`updateShape` planifient un tick à 2 ticks ; `tick` appelle
//     `FallingBlockEntity.fall` puis `disableDrop`). Le contrôle de chute est
//     planifié par `block_neighbor_update` (édition voisine) et le placement
//     (`App::place_block`), exécuté par la file `entity::falling_block` : la
//     source devient de l'air, la block entity est oubliée, l'entité conserve
//     `dusted` avec `cancel_drop = true` et se brise à l'atterrissage sans se
//     poser ni lâcher d'item (`onBrokenAfterFall` : son/particules de casse et
//     `GameEvent.BLOCK_DESTROY` côté app).
//   · les événements réseau `getUpdateTag`/`getUpdatePacket` ne s'appliquent
//     pas (moteur solo) ; `levelEvent(3008)` n'a pas de bus générique : l'app
//     joue directement le son de complétion et les particules de casse ;
//   · la sérialisation d'item Anvil (`item_stack_to_anvil/from_anvil`) ne
//     conserve que les champs connus d'`ItemMeta` lorsqu'il n'y a pas de
//     compound brut d'origine ; l'import/export Java repart du NBT brut du
//     block entity pour préserver les champs inconnus de l'item.

use mc_anvil::nbt::Tag;

use crate::inventory::ItemStack;
use crate::minecraft_data::ItemMeta;
use crate::world::block::{block_of_state, default_state, state_with_over};
use crate::world::chunk::Face;
use crate::world::tick::TickPriority;
use crate::world::world::{ChunkKey, World};

use super::{BlockEntity, Pos};

/// `BrushableBlockEntity.BRUSH_COOLDOWN_TICKS`.
pub const BRUSH_COOLDOWN_TICKS: i64 = 10;
/// `BrushableBlockEntity.BRUSH_RESET_TICKS` : délai avant `checkReset`.
pub const BRUSH_RESET_TICKS: i64 = 40;
/// Décrément de `checkReset` (`brushCount = max(0, brushCount - 2)`).
pub const BRUSH_RESET_DECREMENT: i32 = 2;
/// Re-planification de `checkReset` (`gameTime + 4`) tant que `brush_count > 0`.
pub const BRUSH_RESET_STEP_TICKS: i64 = 4;
/// `BrushableBlockEntity.REQUIRED_BRUSHES_TO_BREAK`.
pub const REQUIRED_BRUSHES_TO_BREAK: i32 = 10;
/// `EntityType.ITEM` : largeur (`0.25`) et hauteur (`0.25`) de l'AABB.
pub const ITEM_WIDTH: f64 = 0.25;
pub const ITEM_HEIGHT: f64 = 0.25;
/// `BrushItem.MAX_BRUSH_DISTANCE = sqrt(ServerGamePacketListenerImpl.MAX_INTERACTION_DISTANCE) - 1`
/// avec `MAX_INTERACTION_DISTANCE = 36.0` → `5.0` blocs.
pub const MAX_BRUSH_DISTANCE: f32 = 5.0;

/// Vrai si l'id de bloc est un bloc suspect (`suspicious_sand`/`suspicious_gravel`).
pub fn is_brushable_block(id: u16) -> bool {
    matches!(
        crate::minecraft_data::block_name(id),
        "suspicious_sand" | "suspicious_gravel"
    )
}

/// Vrai si le nom court est `suspicious_sand`/`suspicious_gravel`.
pub fn is_brushable_block_name(name: &str) -> bool {
    matches!(name, "suspicious_sand" | "suspicious_gravel")
}

/// Bloc obtenu après brossage (`BrushableBlock.getTurnsInto`) : `sand` ou
/// `gravel` ; `0` si les données manquent ou pour un autre bloc.
pub fn turns_into_block(id: u16) -> u16 {
    match crate::minecraft_data::block_name(id) {
        "suspicious_sand" => crate::minecraft_data::id_by_name("sand").unwrap_or(0),
        "suspicious_gravel" => crate::minecraft_data::id_by_name("gravel").unwrap_or(0),
        _ => 0,
    }
}

/// `BrushableBlock.getBrushSound` : `item.brush.brushing.sand`/`gravel`, ou
/// générique pour un bloc non suspect (`BrushItem`).
pub fn brush_sound_event(block_id: u16) -> crate::audio::SoundEvent {
    match crate::minecraft_data::block_name(block_id) {
        "suspicious_sand" => crate::audio::SoundEvent::BrushSand,
        "suspicious_gravel" => crate::audio::SoundEvent::BrushGravel,
        _ => crate::audio::SoundEvent::BrushGeneric,
    }
}

/// `BrushableBlock.getBrushCompletedSound` : `item.brush.brushing.sand.complete`
/// ou `.gravel.complete` (événement `levelEvent 3008` côté client Vanilla).
pub fn brush_completed_sound_event(block_id: u16) -> Option<crate::audio::SoundEvent> {
    match crate::minecraft_data::block_name(block_id) {
        "suspicious_sand" => Some(crate::audio::SoundEvent::BrushSandComplete),
        "suspicious_gravel" => Some(crate::audio::SoundEvent::BrushGravelComplete),
        _ => None,
    }
}

/// Ordinal `Direction` Vanilla (`Direction.values()` : DOWN=0, UP=1, NORTH=2,
/// SOUTH=3, WEST=4, EAST=5) — format NBT `hit_direction`.
pub fn direction_ordinal(face: Face) -> u8 {
    match face {
        Face::Down => 0,
        Face::Up => 1,
        Face::North => 2,
        Face::South => 3,
        Face::West => 4,
        Face::East => 5,
    }
}

/// Réciproque de [`direction_ordinal`] (`None` hors 0..=5).
pub fn direction_from_ordinal(ordinal: u8) -> Option<Face> {
    match ordinal {
        0 => Some(Face::Down),
        1 => Some(Face::Up),
        2 => Some(Face::North),
        3 => Some(Face::South),
        4 => Some(Face::West),
        5 => Some(Face::East),
        _ => None,
    }
}

/// Normalise un nom de loot table (`minecraft:` retiré, `\` → `/`), comme
/// `minecraft_data::loot` et l'import Java.
pub fn normalize_loot_table(name: &str) -> String {
    name.strip_prefix("minecraft:")
        .unwrap_or(name)
        .replace('\\', "/")
}

/// Nom de ressource Java d'une table (`minecraft:archaeology/...`, ou
/// namespace custom conservé tel quel).
pub fn loot_table_resource_location(name: &str) -> String {
    let normalized = normalize_loot_table(name);
    if normalized.contains(':') {
        normalized
    } else {
        format!("minecraft:{normalized}")
    }
}

/// `BrushItem.DustParticlesDelta.fromDirection(view, face)` : delta
/// `(xd, yd, zd)` (yd toujours 0) appliqué aux particules de poussière.
pub fn dust_particles_delta(view: [f32; 3], face: Face) -> [f32; 3] {
    match face {
        Face::Down | Face::Up => [view[2], 0.0, -view[0]],
        Face::North => [1.0, 0.0, -0.1],
        Face::South => [-1.0, 0.0, 0.1],
        Face::West => [-0.1, 0.0, -1.0],
        Face::East => [0.1, 0.0, 1.0],
    }
}

/// Transforme une `LootTableSeed` Java en graine xorshift32 (mix 64 bits →
/// 32 bits non nulle). Écart documenté : n'utilise pas le LCG 48 bits de Java.
pub fn seed_to_rng(seed: i64) -> u32 {
    let mut z = (seed as u64) ^ 0x9E37_79B9_7F4A_7C15;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    let mut x = (z ^ (z >> 32)) as u32;
    if x == 0 {
        x = 0x6D2B_79F5;
    }
    x
}

/// État d'un bloc suspect (`BrushableBlockEntity`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrushableState {
    pub brush_count: i32,
    pub brush_count_resets_at_tick: i64,
    pub cooldown_ends_at_tick: i64,
    pub hit_direction: Option<Face>,
    /// Pile en attente (loot tirée au premier brossage ou `item` NBT).
    pub item: ItemStack,
    /// Métadonnées latérales de `item` (comme `Inventory.metas`).
    pub item_meta: Option<ItemMeta>,
    /// `ResourceLocation` normalisée (`archaeology/ocean_ruin_warm`).
    pub loot_table: Option<String>,
    pub loot_table_seed: i64,
}

impl Default for BrushableState {
    fn default() -> Self {
        Self::new()
    }
}

impl BrushableState {
    pub fn new() -> Self {
        Self {
            brush_count: 0,
            brush_count_resets_at_tick: 0,
            cooldown_ends_at_tick: 0,
            hit_direction: None,
            item: ItemStack::EMPTY,
            item_meta: None,
            loot_table: None,
            loot_table_seed: 0,
        }
    }

    /// `BrushableBlockEntity.getCompletionState` : 0 si `brush_count == 0`,
    /// 1 si `< 3`, 2 si `< 6`, sinon 3.
    pub fn completion_state(&self) -> u8 {
        if self.brush_count <= 0 {
            0
        } else if self.brush_count < 3 {
            1
        } else if self.brush_count < 6 {
            2
        } else {
            3
        }
    }

    /// `BrushableBlockEntity.setLootTable`.
    pub fn set_loot_table(&mut self, table: &str, seed: i64) {
        self.loot_table = Some(normalize_loot_table(table));
        self.loot_table_seed = seed;
    }

    /// `BrushableBlockEntity.unpackLootTable` : tire au plus 1 item de la
    /// table (avertit si >1, prend le premier comme Vanilla), stocke la pile
    /// (et ses métadonnées) dans `item`, efface `loot_table`.
    ///
    /// Table inconnue : avertissement et `item` vide. `loot_table_seed` non
    /// nul → RNG dédié dérivé de la graine (déterministe) ; nul → `rng` du
    /// jeu transmis par l'appelant. Retourne vrai si une table était en
    /// attente (même si le tirage est vide).
    pub fn unpack_loot_table(&mut self, luck: f32, rng: &mut u32) -> bool {
        let Some(raw_table) = self.loot_table.clone() else {
            return false;
        };
        let table = normalize_loot_table(&raw_table);
        let drops = if crate::minecraft_data::loot::table_exists(&table) {
            let ctx = crate::minecraft_data::loot::LootContext::bare()
                .with_luck(luck)
                .with_meta_functions();
            if self.loot_table_seed != 0 {
                let mut seeded = seed_to_rng(self.loot_table_seed);
                crate::minecraft_data::loot::roll_drops(&table, &ctx, &mut seeded)
            } else {
                crate::minecraft_data::loot::roll_drops(&table, &ctx, rng)
            }
        } else {
            eprintln!("[BRUSHABLE] table de butin inconnue : {table}");
            Vec::new()
        };
        let drop = if drops.len() > 1 {
            eprintln!(
                "[BRUSHABLE] Expected max 1 loot from loot table {table} got {}",
                drops.len()
            );
            drops.into_iter().next()
        } else {
            drops.into_iter().next()
        };
        match drop {
            Some(drop) => {
                self.item = drop.stack;
                self.item_meta = drop.meta;
            }
            None => {
                self.item = ItemStack::EMPTY;
                self.item_meta = None;
            }
        }
        self.loot_table = None;
        true
    }

    /// `BrushableBlockEntity.brush(gameTime, player, direction)` côté état :
    /// fixe `hit_direction`, repousse `brush_count_resets_at_tick` à +40,
    /// puis si le cooldown de 10 ticks est écoulé : tire la table, incrémente
    /// `brush_count`, signale la complétion à 10.
    pub fn brush(
        &mut self,
        game_time: i64,
        luck: f32,
        rng: &mut u32,
        hit_direction: Face,
    ) -> BrushStep {
        if self.hit_direction.is_none() {
            self.hit_direction = Some(hit_direction);
        }
        self.brush_count_resets_at_tick = game_time + BRUSH_RESET_TICKS;
        let old_dusted = self.completion_state();
        if game_time >= self.cooldown_ends_at_tick {
            self.cooldown_ends_at_tick = game_time + BRUSH_COOLDOWN_TICKS;
            self.unpack_loot_table(luck, rng);
            self.brush_count = self.brush_count.saturating_add(1);
            let completed = self.brush_count >= REQUIRED_BRUSHES_TO_BREAK;
            BrushStep {
                accepted: true,
                completed,
                old_dusted,
                new_dusted: self.completion_state(),
            }
        } else {
            BrushStep {
                accepted: false,
                completed: false,
                old_dusted,
                new_dusted: old_dusted,
            }
        }
    }

    /// `BrushableBlockEntity.dropContent` : lâche la pile en attente à la
    /// position Vanilla (bloc voisin dans `hit_direction`, défaut `UP`) avec
    /// `split(nextInt(21) + 10)` et vide `item`.
    ///
    /// Le tirage `nextInt(21)` n'est consommé que si `item` est non vide (comme
    /// Vanilla). Le vecteur vitesse initial est laissé à zéro par l'appelant
    /// (`ItemEntity.setDeltaMovement(Vec3.ZERO)`).
    pub fn drop_content(&mut self, pos: Pos, rng: &mut u32) -> Option<BrushDrop> {
        let direction = self.hit_direction.unwrap_or(Face::Up);
        let (dx, dy, dz) = direction.normal();
        let blockpos = (pos.0 + dx, pos.1 + dy, pos.2 + dz);
        let d0 = ITEM_WIDTH;
        let d1 = 1.0 - d0;
        let d2 = d0 / 2.0;
        let x = blockpos.0 as f64 + 0.5 * d1 + d2;
        let y = blockpos.1 as f64 + 0.5 + ITEM_HEIGHT / 2.0;
        let z = blockpos.2 as f64 + 0.5 * d1 + d2;

        if self.item.is_empty() || self.item.count == 0 {
            self.item = ItemStack::EMPTY;
            self.item_meta = None;
            return None;
        }
        let amount = 10u8 + crate::entity::rand_int(rng, 21) as u8;
        let count = self.item.count.min(amount);
        if count == 0 {
            return None;
        }
        let mut stack = self.item;
        stack.count = count;
        let meta = self.item_meta.take();
        self.item = ItemStack::EMPTY;
        Some(BrushDrop {
            stack,
            meta,
            x: x as f32,
            y: y as f32,
            z: z as f32,
        })
    }

    /// `BrushableBlockEntity.checkReset` : appelé par le tick planifié de bloc.
    pub fn check_reset(&mut self, game_time: i64) -> ResetStep {
        let mut dusted_before = self.completion_state();
        if self.brush_count != 0 && game_time >= self.brush_count_resets_at_tick {
            dusted_before = self.completion_state();
            self.brush_count = (self.brush_count - BRUSH_RESET_DECREMENT).max(0);
            self.brush_count_resets_at_tick = game_time + BRUSH_RESET_STEP_TICKS;
        }
        let dusted_after = self.completion_state();
        let reschedule_ticks = if self.brush_count == 0 {
            self.hit_direction = None;
            self.brush_count_resets_at_tick = 0;
            self.cooldown_ends_at_tick = 0;
            None
        } else {
            let delay = (self.brush_count_resets_at_tick - game_time).max(0);
            Some(delay.min(u32::MAX as i64) as u32)
        };
        ResetStep {
            dusted_before,
            dusted_after,
            reschedule_ticks,
        }
    }

    /// Convertit la table et la pile en compound Anvil « saveWithId » pour
    /// les templates (`BrushableBlockEntity.saveAdditional`).
    pub fn to_anvil(&self, pos: Pos, id: &str) -> Tag {
        let mut tag = Tag::Compound(vec![
            ("id".to_string(), Tag::String(id.to_string())),
            ("x".to_string(), Tag::Int(pos.0)),
            ("y".to_string(), Tag::Int(pos.1)),
            ("z".to_string(), Tag::Int(pos.2)),
        ]);
        if let Some(table) = &self.loot_table {
            tag.set("LootTable", Tag::String(loot_table_resource_location(table)));
            if self.loot_table_seed != 0 {
                tag.set("LootTableSeed", Tag::Long(self.loot_table_seed));
            }
        } else {
            tag.set(
                "item",
                item_stack_to_anvil(&self.item, self.item_meta.as_ref(), None),
            );
        }
        // `hit_direction` est lu par `BrushableBlockEntity.load` (champ de
        // synchronisation Vanilla) : écrit s'il est connu pour l'aller-retour.
        if let Some(direction) = self.hit_direction {
            tag.set(
                "hit_direction",
                Tag::Int(direction_ordinal(direction) as i32),
            );
        }
        tag
    }
}

/// Résultat d'un appel à [`BrushableState::brush`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BrushStep {
    pub accepted: bool,
    pub completed: bool,
    pub old_dusted: u8,
    pub new_dusted: u8,
}

/// Résultat de [`BrushableState::check_reset`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResetStep {
    pub dusted_before: u8,
    pub dusted_after: u8,
    pub reschedule_ticks: Option<u32>,
}

/// Pile lâchée par [`BrushableState::drop_content`] (position Vanilla exacte).
#[derive(Debug, Clone, PartialEq)]
pub struct BrushDrop {
    pub stack: ItemStack,
    pub meta: Option<ItemMeta>,
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

/// Issue d'un brossage orchestré côté monde ([`brush_world`]).
#[derive(Debug, Clone, PartialEq)]
pub enum BrushOutcome {
    /// Le bloc visé n'est pas `suspicious_sand`/`suspicious_gravel` : aucun
    /// block entity, aucun compteur (le son/dust générique reste à l'appelant).
    NotBrushable,
    /// Cooldown de 10 ticks non écoulé (`hit_direction`/reset mis à jour).
    Rejected,
    /// Brossage accepté et pas encore terminé ; `dusted` a pu changer.
    Progressed {
        old_state: u16,
        new_state: u16,
        old_dusted: u8,
        new_dusted: u8,
    },
    /// 10e brossage : contenu lâché, bloc remplacé par `sand`/`gravel`.
    Completed {
        old_state: u16,
        old_block: u16,
        new_state: u16,
        new_block: u16,
        drop: Option<BrushDrop>,
    },
}

/// `BrushableBlockEntity.brush` côté monde (Appelé par le tick d'utilisation
/// du pinceau) : copie/initialise le block entity, applique [`BrushableState::brush`],
/// met à jour le blockstate `dusted`, planifie le tick de reset (40 ticks) et,
/// au 10e brossage, lâche le contenu puis transforme le bloc en `sand`/`gravel`.
///
/// `hit_direction` est la face cliquée (`BlockHitResult.getDirection()`).
pub fn brush_world(
    world: &mut World,
    pos: Pos,
    hit_direction: Face,
    luck: f32,
    rng: &mut u32,
) -> BrushOutcome {
    let block_state = world.get_state_world(pos.0, pos.1, pos.2);
    let block_id = block_of_state(block_state);
    if !is_brushable_block(block_id) {
        return BrushOutcome::NotBrushable;
    }
    let mut state = match crate::world::block_entity::get(pos) {
        Some(BlockEntity::Brushable(state)) => state,
        _ => BrushableState::new(),
    };
    let now = i64::try_from(world.ticks.now()).unwrap_or(i64::MAX);
    let step = state.brush(now, luck, rng, hit_direction);
    if !step.accepted {
        crate::world::block_entity::store(pos, BlockEntity::Brushable(state));
        return BrushOutcome::Rejected;
    }
    if step.completed {
        let drop = state.drop_content(pos, rng);
        let new_block = turns_into_block(block_id);
        let new_state = if new_block != 0 {
            default_state(new_block)
        } else {
            0
        };
        world.set_state_world(pos.0, pos.1, pos.2, new_state);
        crate::world::block_entity::forget(pos);
        BrushOutcome::Completed {
            old_state: block_state,
            old_block: block_id,
            new_state,
            new_block,
            drop,
        }
    } else {
        let mut new_state = block_state;
        if step.old_dusted != step.new_dusted {
            let value = step.new_dusted.to_string();
            if let Some(updated) = state_with_over(block_state, &[("dusted", value.as_str())]) {
                if updated != block_state {
                    world.set_state_world(pos.0, pos.1, pos.2, updated);
                    new_state = updated;
                }
            }
        }
        crate::world::block_entity::store(pos, BlockEntity::Brushable(state));
        world.schedule_block_tick(
            pos,
            block_id,
            BRUSH_RESET_TICKS as u32,
            TickPriority::Normal,
        );
        BrushOutcome::Progressed {
            old_state: block_state,
            new_state,
            old_dusted: step.old_dusted,
            new_dusted: step.new_dusted,
        }
    }
}

/// `BrushableBlock.tick` (partie `checkReset`) servi par le planificateur de
/// ticks de blocs : met à jour `dusted`, re-planifie le tick suivant et
/// renvoie les chunks modifiés. La partie chute (`FallingBlock.isFree` →
/// `fall` + `disableDrop`) est exécutée par le pipeline `entity::falling_block`
/// (`update_falling_blocks`), planifié par `block_neighbor_update`.
pub fn scheduled_tick(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let block_state = world.get_state_world(pos.0, pos.1, pos.2);
    let block_id = block_of_state(block_state);
    if !is_brushable_block(block_id) {
        return Vec::new();
    }
    let Some(BlockEntity::Brushable(mut state)) = crate::world::block_entity::get(pos) else {
        return Vec::new();
    };
    let now = i64::try_from(world.ticks.now()).unwrap_or(i64::MAX);
    let reset = state.check_reset(now);
    crate::world::block_entity::store(pos, BlockEntity::Brushable(state));
    let mut dirty = Vec::new();
    if reset.dusted_before != reset.dusted_after {
        let value = reset.dusted_after.to_string();
        if let Some(updated) = state_with_over(block_state, &[("dusted", value.as_str())]) {
            if updated != block_state {
                world.set_state_world(pos.0, pos.1, pos.2, updated);
                dirty.push((pos.0.div_euclid(16), pos.2.div_euclid(16)));
            }
        }
    }
    if let Some(delay) = reset.reschedule_ticks {
        world.schedule_block_tick(pos, block_id, delay, TickPriority::Normal);
    }
    dirty
}

/// `ItemStack.save` (1.20.1) en compound Anvil pour le champ `item` d'un
/// `BrushableBlockEntity` : `id`, `Count`, `tag` imbriqué (métadonnées et
/// champs inconnus du compound brut d'origine s'il est fourni et de même id).
pub fn item_stack_to_anvil(
    stack: &ItemStack,
    meta: Option<&ItemMeta>,
    original: Option<&Tag>,
) -> Tag {
    let original_same = original
        .and_then(|t| t.get("id"))
        .and_then(|t| t.as_str())
        .map(|id| id.strip_prefix("minecraft:").unwrap_or(id))
        .zip(stack_name(stack))
        .is_some_and(|(a, b)| a == b);
    let mut item = match original {
        Some(tag) if tag.as_compound().is_some() && original_same => tag.clone(),
        _ => Tag::Compound(Vec::new()),
    };
    item.remove("Slot");
    item.remove("Damage");
    let Some(name) = stack_name(stack) else {
        item.set("id", Tag::String("minecraft:air".to_string()));
        item.set("Count", Tag::Byte(0));
        item.remove("tag");
        return item;
    };
    item.set("id", Tag::String(format!("minecraft:{name}")));
    item.set("Count", Tag::Byte(stack.count.min(127) as i8));
    let base_nested = original
        .and_then(|t| t.get("tag"))
        .filter(|t| t.as_compound().is_some());
    let mut nested = base_nested.cloned().unwrap_or_else(|| Tag::Compound(Vec::new()));
    let damage = meta
        .map(|m| if m.damage != 0 { m.damage } else { stack.damage as i32 })
        .unwrap_or(stack.damage as i32);
    if let Some(meta) = meta {
        let mut normalized = meta.clone();
        normalized.damage = damage;
        normalized.write_to_nbt(&mut nested);
    }
    if damage > 0 {
        nested.set("Damage", Tag::Int(damage));
    } else {
        nested.remove("Damage");
    }
    if matches!(&nested, Tag::Compound(v) if v.is_empty()) {
        item.remove("tag");
    } else {
        item.set("tag", nested);
    }
    item
}

/// Lit un compound `ItemStack` Anvil (`id`, `Count`, `tag`) en pile moteur +
/// métadonnées (`None` si l'id est inconnu du registre). Un `id` air ou
/// `Count <= 0` donne `ItemStack::EMPTY`.
pub fn item_stack_from_anvil(tag: &Tag) -> Option<(ItemStack, Option<ItemMeta>)> {
    let id = tag.get("id")?.as_str()?;
    let short = id.strip_prefix("minecraft:").unwrap_or(id);
    let tag_i32 = |t: &Tag| {
        t.as_i32()
            .or_else(|| t.as_i16().map(i32::from))
            .or_else(|| t.as_i8().map(i32::from))
    };
    let count = tag
        .get("Count")
        .and_then(tag_i32)
        .unwrap_or(1)
        .clamp(0, 127) as u8;
    if count == 0 || short == "air" {
        return Some((ItemStack::EMPTY, None));
    }
    let mut stack = if let Some(block) = crate::minecraft_data::id_by_name(short) {
        ItemStack::new(block, count)
    } else {
        let item = crate::minecraft_data::item_id_by_name(short)?;
        ItemStack::new_item(u16::try_from(item).ok()?, count)
    };
    let meta_tag = tag
        .get("tag")
        .filter(|t| t.as_compound().is_some())
        .unwrap_or(tag);
    let mut meta = ItemMeta::from_nbt(meta_tag);
    if meta.damage == 0 {
        if let Some(damage) = tag.get("Damage").and_then(tag_i32) {
            meta.damage = damage;
        }
    }
    if meta.damage > 0 {
        stack.damage = meta.damage.clamp(0, u16::MAX as i32) as u16;
    }
    let meta = (!meta.is_empty()).then_some(meta);
    Some((stack, meta))
}

fn stack_name(stack: &ItemStack) -> Option<&'static str> {
    if stack.is_empty() {
        return None;
    }
    if stack.item {
        crate::minecraft_data::item_name_by_id(stack.id as u32)
    } else {
        let name = crate::minecraft_data::block_name(stack.id);
        (!name.is_empty() && name != "?").then_some(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inventory::ItemStack;
    use crate::minecraft_data::item_id_by_name;
    use crate::world::block::{default_state, property, state_with_over};
    use crate::world::block_entity::{self, BlockEntity, BlockEntityKind};
    use crate::world::chunk::Chunk;
    use std::sync::{Arc, Mutex};

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn world_with(name: &str, pos: Pos) -> (World, u16) {
        let mut world = World::with_seed(1);
        world
            .chunks
            .insert((0, 0), Arc::new(Mutex::new(Chunk::new(0, 0))));
        let id = crate::minecraft_data::id_by_name(name).expect("bloc");
        world.set_state_world(pos.0, pos.1, pos.2, default_state(id));
        (world, id)
    }

    fn state_of(world: &World, pos: Pos) -> u16 {
        world.get_state_world(pos.0, pos.1, pos.2)
    }

    fn block_entity_at(pos: Pos) -> Option<BrushableState> {
        match block_entity::get(pos) {
            Some(BlockEntity::Brushable(state)) => Some(state),
            _ => None,
        }
    }

    fn item_id(name: &str) -> u16 {
        u16::try_from(item_id_by_name(name).expect("item")).expect("id u16")
    }

    #[test]
    fn identification_des_blocs_et_tables() {
        data();
        let sand_block = crate::minecraft_data::id_by_name("suspicious_sand").unwrap();
        let gravel_block = crate::minecraft_data::id_by_name("suspicious_gravel").unwrap();
        let sand = crate::minecraft_data::id_by_name("sand").unwrap();
        let gravel = crate::minecraft_data::id_by_name("gravel").unwrap();
        assert!(is_brushable_block(sand_block));
        assert!(is_brushable_block(gravel_block));
        assert!(!is_brushable_block(sand));
        assert!(!is_brushable_block(gravel));
        assert_eq!(turns_into_block(sand_block), sand);
        assert_eq!(turns_into_block(gravel_block), gravel);
        assert_eq!(turns_into_block(sand), 0);

        // Propriété `dusted` 0..3 déjà présente dans les données Prismarine.
        let state = default_state(sand_block);
        assert_eq!(property(state, "dusted"), Some("0"));
        let dusted2 = state_with_over(state, &[("dusted", "2")]).unwrap();
        assert_eq!(property(dusted2, "dusted"), Some("2"));
        let dusted3 = state_with_over(state, &[("dusted", "3")]).unwrap();
        assert_eq!(property(dusted3, "dusted"), Some("3"));

        // Tables archaeology réelles du dépôt (pas de table par défaut
        // `archaeology/suspicious_sand` en 1.20.1).
        for name in [
            "archaeology/ocean_ruin_warm",
            "archaeology/ocean_ruin_cold",
            "archaeology/desert_pyramid",
            "archaeology/desert_well",
            "archaeology/trail_ruins_common",
            "archaeology/trail_ruins_rare",
        ] {
            assert!(crate::minecraft_data::loot::table_exists(name), "{name}");
        }
        assert!(!crate::minecraft_data::loot::table_exists(
            "archaeology/suspicious_sand"
        ));

        // Noms de blocs / ordre Direction Vanilla.
        assert!(is_brushable_block_name("suspicious_sand"));
        for face in Face::ALL {
            let ord = direction_ordinal(face);
            assert_eq!(direction_from_ordinal(ord), Some(face));
        }
        assert_eq!(direction_from_ordinal(6), None);
        assert_eq!(loot_table_resource_location("archaeology/ocean_ruin_warm"), "minecraft:archaeology/ocean_ruin_warm");
        assert_eq!(normalize_loot_table("minecraft:archaeology/ocean_ruin_warm"), "archaeology/ocean_ruin_warm");
    }

    #[test]
    fn completion_state_et_progression_de_dusted() {
        data();
        let _guard = block_entity::test_lock();
        block_entity::clear_registry();
        let pos = (8, 300, 8);
        let (mut world, block_id) = world_with("suspicious_sand", pos);
        let mut rng = 0x1234_5678;
        // Premier brossage à t=0, suivants toutes les 10 ticks.
        let expected = [(1, 1u8), (2, 1), (3, 2), (4, 2), (5, 2), (6, 3), (7, 3), (8, 3), (9, 3)];
        for (step, (count, dusted)) in expected.into_iter().enumerate() {
            let target_t = (step as u64) * 10;
            while world.ticks.now() < target_t {
                world.ticks.advance();
            }
            let outcome = brush_world(&mut world, pos, Face::North, 0.0, &mut rng);
            assert!(
                matches!(outcome, BrushOutcome::Progressed { .. }),
                "étape {step} : {outcome:?}"
            );
            let state = block_entity_at(pos).expect("BE conservée");
            assert_eq!(state.brush_count, count, "étape {step}");
            assert_eq!(state.completion_state(), dusted);
            assert_eq!(state.hit_direction, Some(Face::North));
            let dusted_text = dusted.to_string();
            assert_eq!(property(state_of(&world, pos), "dusted"), Some(dusted_text.as_str()));
            // Reset planifié à 40 ticks (dédupliqué par le planificateur).
            assert!(!world.ticks.is_empty());
        }
        // Un clic sur un autre bloc en pleine progression ne tourne pas la
        // direction et ne compte pas (cooldown).
        while world.ticks.now() < 81 {
            world.ticks.advance();
        }
        let rejected = brush_world(&mut world, pos, Face::East, 0.0, &mut rng);
        assert_eq!(rejected, BrushOutcome::Rejected);
        let state = block_entity_at(pos).unwrap();
        assert_eq!(state.brush_count, 9);
        assert_eq!(state.hit_direction, Some(Face::North));
        // Le 10e brossage (cooldown écoulé) termine et transforme en sable.
        while world.ticks.now() < 91 {
            world.ticks.advance();
        }
        let outcome = brush_world(&mut world, pos, Face::North, 0.0, &mut rng);
        match outcome {
            BrushOutcome::Completed {
                old_block,
                new_block,
                new_state,
                drop,
                ..
            } => {
                assert_eq!(old_block, block_id);
                assert_eq!(new_block, turns_into_block(block_id));
                assert_eq!(new_state, default_state(new_block));
                assert!(drop.is_none(), "aucune table/item : rien à lâcher");
            }
            other => panic!("complétion attendue, obtenu {other:?}"),
        }
        assert_eq!(
            crate::world::block::block_of_state(state_of(&world, pos)),
            turns_into_block(block_id),
            "suspicious_sand → sand"
        );
        assert_eq!(property(state_of(&world, pos), "dusted"), None);
        assert!(block_entity_at(pos).is_none());
    }

    /// `checkReset` : décrément de 2, `dusted` recalculé à chaque palier,
    /// re-planification 4 ticks, puis remise à zéro (hit_direction/counters).
    #[test]
    fn reset_planifie_decremente_par_deux_et_remet_a_zero() {
        data();
        let _guard = block_entity::test_lock();
        block_entity::clear_registry();
        let pos = (4, 300, 4);
        let (mut world, block_id) = world_with("suspicious_gravel", pos);
        let mut rng = 99;
        // 5 brossages acceptés (t = 0, 10, 20, 30, 40 sans servir le tick de
        // reset : le planificateur déduplique par (pos, bloc)).
        for i in 0..5u64 {
            while world.ticks.now() < i * 10 {
                world.ticks.advance();
            }
            let step = brush_world(&mut world, pos, Face::Up, 0.0, &mut rng);
            assert!(matches!(step, BrushOutcome::Progressed { .. }));
        }
        let state = block_entity_at(pos).unwrap();
        assert_eq!(state.brush_count, 5);
        assert_eq!(state.completion_state(), 2);
        assert_eq!(
            property(state_of(&world, pos), "dusted"),
            Some("2"),
            "count 5 → dusted=2"
        );
        assert_eq!(state.hit_direction, Some(Face::Up));
        assert_eq!(state.brush_count_resets_at_tick, 80, "40 + 40");

        // Le tick planifié (dû à 40) arrive à t=81 : 5 → 3, dusted reste 2,
        // re-planification à +4 (85).
        while world.ticks.now() < 80 {
            world.ticks.advance();
        }
        world.tick();
        let state = block_entity_at(pos).unwrap();
        assert_eq!(state.brush_count, 3, "5 - 2");
        assert_eq!(
            property(state_of(&world, pos), "dusted"),
            Some("2"),
            "count 3 → dusted=2"
        );
        let now = world.ticks.now() as i64;
        assert_eq!(state.brush_count_resets_at_tick, now + 4);

        // Tick suivant à +4 : 3 → 1, dusted 2 → 1, re-planification +4.
        for _ in 0..4 {
            world.tick();
        }
        let state = block_entity_at(pos).unwrap();
        assert_eq!(state.brush_count, 1);
        assert_eq!(property(state_of(&world, pos), "dusted"), Some("1"));
        let now = world.ticks.now() as i64;
        assert_eq!(state.brush_count_resets_at_tick, now + 4);

        // Dernier palier : 1 → 0, dusted 1 → 0, hit_direction/counters à zéro.
        for _ in 0..4 {
            world.tick();
        }
        let state = block_entity_at(pos).unwrap();
        assert_eq!(state.brush_count, 0);
        assert_eq!(state.completion_state(), 0);
        assert_eq!(property(state_of(&world, pos), "dusted"), Some("0"));
        assert_eq!(state.hit_direction, None);
        assert_eq!(state.brush_count_resets_at_tick, 0);
        assert_eq!(state.cooldown_ends_at_tick, 0);
        assert!(
            world.ticks.is_empty(),
            "plus de tick de reset en attente après count=0"
        );
    }

    #[test]
    fn loot_table_issue_determinee_et_drop_a_la_completion() {
        data();
        let _guard = block_entity::test_lock();
        block_entity::clear_registry();
        let pos = (8, 300, 8);
        let (mut world, block_id) = world_with("suspicious_sand", pos);
        // Graine choisie pour tomber sur un item connu de la table.
        let table = "archaeology/desert_pyramid";
        let mut chosen_seed = None;
        let mut expected_id = None;
        for seed in 1i64..200 {
            let mut probe = seed_to_rng(seed);
            let ctx = crate::minecraft_data::loot::LootContext::bare().with_meta_functions();
            let drops = crate::minecraft_data::loot::roll_drops(table, &ctx, &mut probe);
            if let Some(drop) = drops.first() {
                if drop.stack.id == item_id("diamond") {
                    chosen_seed = Some(seed);
                    expected_id = Some(drop.stack.id);
                    break;
                }
            }
        }
        let seed = chosen_seed.expect("une graine produit diamond");
        let mut state = BrushableState::new();
        state.set_loot_table(table, seed);
        block_entity::store(pos, BlockEntity::Brushable(state));
        let mut rng = 7;
        let step = brush_world(&mut world, pos, Face::East, 0.0, &mut rng);
        assert!(matches!(step, BrushOutcome::Progressed { .. }));
        let state = block_entity_at(pos).unwrap();
        assert_eq!(state.loot_table, None, "table consommée au 1er brossage");
        assert_eq!(state.item.id, expected_id.unwrap());
        assert!(!state.item.is_empty());
        assert_eq!(state.brush_count, 1);

        // 9 brossages supplémentaires espacés de 10 ticks.
        for _ in 0..9 {
            let now = world.ticks.now();
            while world.ticks.now() < now + 10 {
                world.ticks.advance();
            }
            let outcome = brush_world(&mut world, pos, Face::East, 0.0, &mut rng);
            if matches!(outcome, BrushOutcome::Completed { .. }) {
                match outcome {
                    BrushOutcome::Completed {
                        old_block,
                        new_block,
                        drop,
                        ..
                    } => {
                        assert_eq!(old_block, block_id);
                        assert_eq!(new_block, turns_into_block(block_id));
                        let drop = drop.expect("item lâché");
                        assert_eq!(drop.stack.id, expected_id.unwrap());
                        assert_eq!(drop.stack.count, 1);
                        // hit_direction = East : voisin (pos.x+1, y, z),
                        // x/z = +0.5, y = centre + hauteur_item/2 = +0.625.
                        assert!((drop.x - (pos.0 as f32 + 1.5)).abs() < 1e-5);
                        assert!((drop.y - (pos.1 as f32 + 0.625)).abs() < 1e-5);
                        assert!((drop.z - (pos.2 as f32 + 0.5)).abs() < 1e-5);
                    }
                    _ => unreachable!(),
                }
                assert!(block_entity_at(pos).is_none());
                assert_eq!(
                    crate::world::block::block_of_state(state_of(&world, pos)),
                    turns_into_block(block_id)
                );
                return;
            }
        }
        panic!("le 10e brossage doit compléter");
    }

    #[test]
    fn drop_content_split_et_direction_par_defaut() {
        data();
        let pos = (2, 300, -3);
        let mut state = BrushableState::new();
        state.item = ItemStack::new_item(item_id("diamond"), 64);
        state.hit_direction = None;
        let mut rng = 0xDEAD_BEEF;
        let drop = state.drop_content(pos, &mut rng).expect("drop");
        assert!(
            (10..=30).contains(&drop.stack.count),
            "split nextInt(21)+10 borné par 64 : {}",
            drop.stack.count
        );
        assert!(state.item.is_empty(), "pile vidée");
        // Direction par défaut : UP → bloc au-dessus, y = +1 + 0.625, x/z = +0.5.
        assert!((drop.x - 2.5).abs() < 1e-5);
        assert!((drop.y - 301.625).abs() < 1e-5);
        assert!((drop.z - (-2.5)).abs() < 1e-5);
        // Plus de contenu : plus de drop et aucun tirage.
        let drop2 = state.drop_content(pos, &mut rng);
        assert!(drop2.is_none());
    }

    #[test]
    fn table_inconnue_donne_un_item_vide_sans_panic() {
        data();
        let _guard = block_entity::test_lock();
        block_entity::clear_registry();
        let pos = (1, 300, 1);
        let (mut world, block_id) = world_with("suspicious_sand", pos);
        let mut state = BrushableState::new();
        state.set_loot_table("archaeology/table_absente", 0);
        block_entity::store(pos, BlockEntity::Brushable(state));
        let mut rng = 1;
        let outcome = brush_world(&mut world, pos, Face::North, 0.0, &mut rng);
        assert!(matches!(outcome, BrushOutcome::Progressed { .. }));
        let state = block_entity_at(pos).unwrap();
        assert!(state.loot_table.is_none());
        assert!(state.item.is_empty());
        assert_eq!(state.brush_count, 1);
        // Les 9 brossages restants transforment quand même le bloc sans drop.
        for _ in 0..9 {
            let now = world.ticks.now();
            while world.ticks.now() < now + 10 {
                world.ticks.advance();
            }
            let _ = brush_world(&mut world, pos, Face::North, 0.0, &mut rng);
        }
        assert_eq!(
            crate::world::block::block_of_state(state_of(&world, pos)),
            turns_into_block(block_id)
        );
    }

    /// `suspicious_sand`/`suspicious_gravel` sont des `Fallable` (pas des
    /// `FallingBlock`) : `is_falling_block` reste faux mais `is_fallable` et
    /// `can_fall` les acceptent ; `start_fall` retire la source, oublie la
    /// block entity et pose `cancel_drop` en conservant `dusted`.
    #[test]
    fn blocs_suspects_tombent_et_oublient_leur_block_entity() {
        data();
        let _guard = block_entity::test_lock();
        block_entity::clear_registry();
        crate::entity::falling_block::clear_falling_blocks();
        for (i, name) in ["suspicious_sand", "suspicious_gravel"].iter().enumerate() {
            let block = crate::minecraft_data::id_by_name(name).unwrap();
            assert!(
                !crate::entity::falling_block::is_falling_block(block),
                "{name} n'est pas un FallingBlock"
            );
            assert!(crate::entity::falling_block::is_fallable(block));
            let pos = (4 + i as i32, 303, 6);
            let (mut world, _) = world_with(name, pos);
            let state = state_with_over(state_of(&world, pos), &[("dusted", "1")]).unwrap();
            world.set_state_world(pos.0, pos.1, pos.2, state);
            block_entity::store(pos, BlockEntity::Brushable(BrushableState::new()));
            assert!(crate::entity::falling_block::can_fall(
                &world, pos.0, pos.1, pos.2
            ));
            let entity = crate::entity::falling_block::start_fall(&mut world, pos.0, pos.1, pos.2)
                .expect("chute du bloc suspect");
            assert_eq!(entity.block_id, block);
            assert!(entity.cancel_drop, "disableDrop() : se brise à l'atterrissage");
            assert_eq!(property(entity.block_state, "dusted"), Some("1"));
            assert_eq!(world.get_block_world(pos.0, pos.1, pos.2), crate::world::chunk::BLOCK_AIR);
            assert!(block_entity_at(pos).is_none(), "block entity source oubliée");
        }
        block_entity::clear_registry();
        crate::entity::falling_block::clear_falling_blocks();
    }

    #[test]
    fn persistance_native_et_java_champs() {
        data();
        let _guard = block_entity::test_lock();
        block_entity::clear_registry();
        let pos = (6, 300, 9);
        let mut state = BrushableState::new();
        state.loot_table = Some("archaeology/ocean_ruin_warm".to_string());
        state.loot_table_seed = 42;
        state.brush_count = 4;
        state.brush_count_resets_at_tick = 123;
        state.cooldown_ends_at_tick = 99;
        state.hit_direction = Some(Face::West);
        let be = BlockEntity::Brushable(state.clone());
        assert_eq!(be.kind(), BlockEntityKind::Brushable);
        assert_eq!(be.kind().name(), "brushable_block");
        assert_eq!(BlockEntityKind::from_name("brushable_block"), Some(BlockEntityKind::Brushable));
        let suspicious_sand = crate::minecraft_data::id_by_name("suspicious_sand").unwrap();
        assert!(BlockEntityKind::Brushable.matches_block(suspicious_sand));
        assert!(!BlockEntityKind::Brushable.matches_block(crate::minecraft_data::id_by_name("sand").unwrap()));
        let saved = be.to_saved(pos);
        assert_eq!(saved.kind, "brushable_block");
        assert_eq!(saved.data.get("brush_count").copied(), Some(4));
        assert_eq!(saved.data.get("brush_count_resets_at_tick").copied(), Some(123));
        assert_eq!(saved.data.get("cooldown_ends_at_tick").copied(), Some(99));
        assert_eq!(saved.data.get("hit_direction").copied(), Some(4));
        assert_eq!(saved.data.get("loot_table_seed").copied(), Some(42));
        assert_eq!(
            saved.extra.get("loot_table").and_then(|v| v.as_str()),
            Some("archaeology/ocean_ruin_warm")
        );
        let (back_pos, back) = block_entity::from_saved(&saved).unwrap();
        assert_eq!(back_pos, pos);
        assert_eq!(back, be);

        // Variante avec item + métadonnées (même format que Lectern : metas[0]).
        let mut state2 = BrushableState::new();
        state2.item = ItemStack::new_item(item_id("diamond"), 2);
        let mut meta = ItemMeta::default();
        meta.custom_name = Some("Trouvaille".to_string());
        state2.item_meta = Some(meta);
        let saved2 = BlockEntity::Brushable(state2.clone()).to_saved(pos);
        assert_eq!(
            saved2.slots.first().and_then(|s| s.as_ref()).map(|s| s.id),
            Some(item_id("diamond"))
        );
        let (_, back2) = block_entity::from_saved(&saved2).unwrap();
        assert_eq!(back2, BlockEntity::Brushable(state2.clone()));

        // Export Java (saveAdditional) : LootTable + LootTableSeed quand table,
        // sinon `item`.
        let anvil = state.to_anvil(pos, "minecraft:brushable_block");
        assert_eq!(anvil.get("id").and_then(|t| t.as_str()), Some("minecraft:brushable_block"));
        assert_eq!(anvil.get("LootTable").and_then(|t| t.as_str()), Some("minecraft:archaeology/ocean_ruin_warm"));
        assert_eq!(anvil.get("LootTableSeed").and_then(|t| t.as_i64()), Some(42));
        assert!(anvil.get("item").is_none());
        assert_eq!(anvil.get("hit_direction").and_then(|t| t.as_i32()), Some(4));

        let mut state3 = BrushableState::new();
        state3.item = ItemStack::new_item(item_id("emerald"), 1);
        let anvil3 = state3.to_anvil(pos, "minecraft:brushable_block");
        let item = anvil3.get("item").expect("item");
        assert_eq!(item.get("id").and_then(|t| t.as_str()), Some("minecraft:emerald"));
        assert_eq!(item.get("Count").and_then(|t| t.as_i8()), Some(1));
        assert!(anvil3.get("hit_direction").is_none());
        let (parsed, meta) = item_stack_from_anvil(item).unwrap();
        assert_eq!(parsed, state3.item);
        assert!(meta.is_none());

        // Templates : `block_entity_to_nbt` / `block_entity_from_nbt`.
        let template_tag = crate::world::block_entity::structure::block_entity_to_nbt(
            pos,
            &BlockEntity::Brushable(state.clone()),
            suspicious_sand,
        )
        .expect("NBT template brushable");
        assert_eq!(
            template_tag.get("LootTable").and_then(|t| t.as_str()),
            Some("minecraft:archaeology/ocean_ruin_warm")
        );
        let template_back = crate::world::block_entity::structure::block_entity_from_nbt(
            pos,
            &template_tag,
            suspicious_sand,
        )
        .expect("BE depuis template");
        // Les compteurs transitoires ne sont pas dans le NBT Java ; `item`,
        // `LootTable`/seed et `hit_direction` s'il est connu reviennent.
        let mut expected_template = state.clone();
        expected_template.brush_count = 0;
        expected_template.brush_count_resets_at_tick = 0;
        expected_template.cooldown_ends_at_tick = 0;
        assert_eq!(template_back, BlockEntity::Brushable(expected_template));

        // Registre natif complet (`export_all`/`import_all`) avec métadonnées.
        block_entity::clear_registry();
        let native_pos = (777, 300, 777);
        block_entity::store(
            native_pos,
            BlockEntity::Brushable(state2.clone()),
        );
        let exported = block_entity::export_all();
        let saved_native = exported
            .into_iter()
            .find(|s| s.pos == [777, 300, 777])
            .expect("entrée exportée");
        assert!(
            saved_native.metas.first().and_then(|m| m.as_ref()).is_some(),
            "métadonnées d'item natives exportées"
        );
        assert_eq!(block_entity::import_all(&[saved_native]), 1);
        assert_eq!(block_entity::get(native_pos), Some(BlockEntity::Brushable(state2)));
        block_entity::clear_registry();
    }

    #[test]
    fn dust_particles_delta_vanilla() {
        data();
        let view = [0.3, -0.1, -0.4];
        assert_eq!(dust_particles_delta(view, Face::Down), [-0.4, 0.0, -0.3]);
        assert_eq!(dust_particles_delta(view, Face::Up), [-0.4, 0.0, -0.3]);
        assert_eq!(dust_particles_delta(view, Face::North), [1.0, 0.0, -0.1]);
        assert_eq!(dust_particles_delta(view, Face::South), [-1.0, 0.0, 0.1]);
        assert_eq!(dust_particles_delta(view, Face::West), [-0.1, 0.0, -1.0]);
        assert_eq!(dust_particles_delta(view, Face::East), [0.1, 0.0, 1.0]);
    }

    #[test]
    fn sons_de_brossage_vanilla() {
        data();
        let sand_block = crate::minecraft_data::id_by_name("suspicious_sand").unwrap();
        let gravel_block = crate::minecraft_data::id_by_name("suspicious_gravel").unwrap();
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        assert_eq!(
            brush_sound_event(sand_block),
            crate::audio::SoundEvent::BrushSand
        );
        assert_eq!(
            brush_sound_event(gravel_block),
            crate::audio::SoundEvent::BrushGravel
        );
        assert_eq!(
            brush_sound_event(stone),
            crate::audio::SoundEvent::BrushGeneric
        );
        assert_eq!(
            brush_completed_sound_event(sand_block),
            Some(crate::audio::SoundEvent::BrushSandComplete)
        );
        assert_eq!(
            brush_completed_sound_event(gravel_block),
            Some(crate::audio::SoundEvent::BrushGravelComplete)
        );
        assert_eq!(brush_completed_sound_event(stone), None);

        // Spécifications `sounds.json` (volume/pitch effectifs des entrées).
        let sand = brush_sound_event(sand_block).spec();
        assert_eq!(sand.name.to_string(), "item.brush.brushing.sand");
        assert_eq!(sand.files, &["item/brush/brushing_sand1", "item/brush/brushing_sand2", "item/brush/brushing_sand3", "item/brush/brushing_sand4"]);
        assert_eq!((sand.volume, sand.pitch), (0.6, 0.6));
        let gravel = brush_sound_event(gravel_block).spec();
        assert_eq!(gravel.name.to_string(), "item.brush.brushing.gravel");
        assert_eq!((gravel.volume, gravel.pitch), (0.6, 0.6));
        let generic = brush_sound_event(stone).spec();
        assert_eq!(generic.name.to_string(), "item.brush.brushing.generic");
        assert_eq!((generic.volume, generic.pitch), (0.4, 0.8));
        let complete = brush_completed_sound_event(sand_block).unwrap().spec();
        assert_eq!(complete.name.to_string(), "item.brush.brushing.sand.complete");
        assert_eq!(complete.files.len(), 5);
        assert_eq!((complete.volume, complete.pitch), (1.0, 1.0));
        assert_eq!(complete.category, crate::audio::SoundCategory::Player);
        for file in sand.files.iter().chain(gravel.files).chain(generic.files).chain(complete.files) {
            let path = format!("assets/minecraft/sounds/{file}.ogg");
            assert!(std::path::Path::new(&path).is_file(), "asset absent {path}");
        }
        // `SoundType` des blocs suspects : fichiers dédiés `block.suspicious_*`.
        let sand_type = crate::audio::sound_type_for_block(sand_block);
        assert_eq!(sand_type.name, "suspicious_sand");
        assert!(sand_type.break_files.contains(&"block/suspicious_sand/break1"));
        let gravel_type = crate::audio::sound_type_for_block(gravel_block);
        assert_eq!(gravel_type.name, "suspicious_gravel");
        assert!(gravel_type.step_files.contains(&"block/suspicious_gravel/step1"));
    }
}
