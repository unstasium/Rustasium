// world/block_entity/sculk_catalyst.rs — Catalyseur sculk (Minecraft 1.20.1).
//
// Port de :
//   · `net.minecraft.world.level.block.SculkCatalystBlock` : propriété
//     `bloom` (`PULSE`), tick planifié de 8 ticks qui la remet à `false` ;
//   · `.../block/entity/SculkCatalystBlockEntity` : `serverTick`
//     (`SculkSpreader.updateCursors(..., true)`), `CatalystListener`
//     (`GameEventListener` sur `ENTITY_DIE`, rayon 8, `DeliveryMode.BY_DISTANCE`,
//     consommation de l'XP de la `LivingEntity` mourante via
//     `wasExperienceConsumed`/`skipDropExperience`, `bloom` : `bloom=true`,
//     tick planifié à 8, 2 particules `SCULK_SOUL`, son
//     `block.sculk_catalyst.bloom` volume 2 pitch 0.6..1.0) ;
//   · `net.minecraft.world.level.block.SculkSpreader` : rayons/charges
//     (`createLevelSpreader` = `false, sculk_replaceable, 10, 4, 10, 5`),
//     32 curseurs max, 1000 de charge max, fusion des curseurs d'une même
//     position, `ChargeCursor` (pos, charge, `update_delay`, `decay_delay`,
//     `facings`), déplacement vers un voisin `sculk`/`sculk_vein` non obstrué ;
//   · `.../block/SculkBehaviour`, `SculkBlock` (dégradation, pousse d'un
//     capteur/hurleur au-dessus quand `canPlaceGrowth`, récompense de charge,
//     pénalité de distance), `SculkVeinBlock` (veines `MultifaceBlock`,
//     `attemptPlaceSculk` convertit un bloc du tag `sculk_replaceable` en
//     `sculk`, `onDischarged` retire les faces touchant un `sculk`,
//     `hasSubstrateAccess`) et `MultifaceSpreader`/`SculkVeinSpreaderConfig` ;
//   · `GameEventDispatcher`/`EuclideanGameEventListenerRegistry` : portée
//     euclidienne de 8 blocs autour du centre du catalyseur, livraison
//     immédiate triée par distance, sans occlusion ni filtre d'accroupissement
//     (le catalyseur est un `GameEventListener` brut, pas un `VibrationSystem`).
//
// Persistance : `SculkCatalystBlockEntity.saveAdditional` n'écrit que la liste
// `cursors` du `SculkSpreader` (aucun champ `bloom` : il appartient à l'état de
// bloc). La liste est conservée dans `block_entities.json` (`extra.cursors`,
// objets `{pos, charge, decay_delay, update_delay, facings}`) et dans le NBT
// Java (`cursors`, `pos` en `IntArray` `[x,y,z]`, `facings` en liste de noms)
// avec le décalage d'ordonnée du moteur (`y_java = y_moteur - 64`).
//
// Écarts documentés :
//   · pas de `GameEventListener` enregistré par section : comme le capteur et
//     le hurleur sculk, les catalyseurs sont découverts à l'émission
//     (`catalysts_in_range`) et leurs block entities sont créés/lus
//     paresseusement (cache `World::sculk_catalysts` + registre global) ; le
//     catalyseur sans curseur ni tick n'a pas d'entrée persistée tant qu'aucun
//     événement ne l'a touché ;
//   · `CriteriaTriggers.KILL_MOB_NEAR_SCULK_CATALYST` (advancement « It
//     Spreads ») : ce module sans entités publie la position du catalyseur
//     qui a fleuri dans `EmitOutcome::catalyst_bloom` ; l'app déclenche
//     l'advancement depuis `app::mobs` quand la victime a été tuée par le
//     joueur (`Mob::hurt_by_player`, approximation de
//     `getLastHurtByMob() instanceof ServerPlayer`) ;
//   · `levelEvent(3006, …)` (`sculk_charge` pour `facings` présents,
//     `sculk_charge_pop` à charge éteinte) est mis en file dans
//     `World::pending_sculk_charge_events` (`SculkChargeEvent` : `pos`,
//     `value`, `full_block` calculé à l'émission) et drainé par `app/frame.rs`
//     (`ParticleSystem::spawn_sculk_charge_event`, son local
//     `block.sculk.charge`) ; les sons de bloom/spread et les particules
//     `SCULK_SOUL` du bloom sont émis via les files de `World` et drainés par
//     `app/frame.rs` ;
//   · `getFluidState` est approché par `world::fluid` (`water`/`lava` +
//     `waterlogged`) ; `isFaceSturdy`/`canAttachTo` utilisent les boîtes de
//     collision (même approximation que `world/gen/feature/sculk.rs`) ;
//   · l'aléa du monde est le PRNG xorshift `World::random_tick_rng` (partagé
//     avec les random ticks et les hurleurs), déterministe par graine ;
//   · `SculkCatalystBlock.spawnAfterBreak` (5 XP) n'est pas branché ici : le
//     minage de blocs gère déjà l'XP par table (`block_mining_xp`), qui ne
//     liste pas encore le catalyseur (écart de butin/XP hors périmètre).
use std::collections::HashMap;

use mc_anvil::nbt::Tag;

use crate::world::block::{
    block_of_state, default_state, property, state_with, state_with_over,
};
use crate::world::block_entity::{self, BlockEntity, BlockEntityKind};
use crate::world::block_model::is_face_full;
use crate::world::chunk::{
    Face, BLOCK_AIR, BLOCK_WATER, CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z,
};
use crate::world::fluid::{self, FluidKind};
use crate::world::game_event::{GameEvent, GameEventEntity};
use crate::world::gen::tags;
use crate::world::world::{ChunkKey, World};

/// Position de bloc du moteur.
pub type Pos = (i32, i32, i32);

/// `SculkCatalystBlockEntity.CatalystListener.getListenerRadius`.
pub const LISTENER_RANGE: i32 = 8;
/// `SculkCatalystBlockEntity.CatalystListener.PULSE_TICKS`.
pub const PULSE_TICKS: i32 = 8;
/// `SculkSpreader.MAX_CURSORS`.
pub const MAX_CURSORS: usize = 32;
/// `SculkSpreader.MAX_CHARGE`.
pub const MAX_CHARGE: i32 = 1000;
/// `SculkSpreader.MAX_DECAY_FACTOR`.
pub const MAX_DECAY_FACTOR: f32 = 0.5;
/// `SculkSpreader.SHRIEKER_PLACEMENT_RATE`.
pub const SHRIEKER_PLACEMENT_RATE: i32 = 11;

/// Paramètres du spreader de niveau (`SculkSpreader.createLevelSpreader`).
pub const LEVEL_GROWTH_SPAWN_COST: i32 = 10;
pub const LEVEL_NO_GROWTH_RADIUS: i32 = 4;
pub const LEVEL_CHARGE_DECAY_RATE: i32 = 10;
pub const LEVEL_ADDITIONAL_DECAY_RATE: i32 = 5;
/// Paramètres du spreader de génération (`createWorldGenSpreader`).
pub const WORLD_GEN_GROWTH_SPAWN_COST: i32 = 50;
pub const WORLD_GEN_NO_GROWTH_RADIUS: i32 = 1;
pub const WORLD_GEN_CHARGE_DECAY_RATE: i32 = 5;
pub const WORLD_GEN_ADDITIONAL_DECAY_RATE: i32 = 10;

/// Tag des blocs remplaçables par le spreader de niveau
/// (`BlockTags.SCULK_REPLACEABLE`).
pub const SCULK_REPLACEABLE_TAG: &str = "minecraft:sculk_replaceable";
/// Tag des blocs remplaçables par le spreader de génération
/// (`BlockTags.SCULK_REPLACEABLE_WORLD_GEN`).
pub const SCULK_REPLACEABLE_WORLD_GEN_TAG: &str = "minecraft:sculk_replaceable_world_gen";

/// Clé NBT/JSON de la liste des curseurs (`SculkSpreader.save`).
pub const KEY_CURSORS: &str = "cursors";

/// Sons `sounds.json` utilisés par le catalyseur.
pub const SOUND_BLOOM: &str = "block.sculk_catalyst.bloom";
pub const SOUND_SPREAD: &str = "block.sculk.spread";
pub const SOUND_SENSOR_PLACE: &str = "block.sculk_sensor.place";
pub const SOUND_SHRIEKER_PLACE: &str = "block.sculk_shrieker.place";

// ─────────────────────────── Directions ─────────────────────────────────────

/// Les six directions, dans l'ordre de l'énumération Java `Direction`
/// (`DOWN, UP, NORTH, SOUTH, WEST, EAST`) : l'ordre compte pour les tirages
/// de mélange et la sérialisation des `facings` (`EnumSet`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Dir {
    Down,
    Up,
    North,
    South,
    West,
    East,
}

impl Dir {
    /// `Direction.values()`.
    pub const ALL: [Dir; 6] = [
        Dir::Down,
        Dir::Up,
        Dir::North,
        Dir::South,
        Dir::West,
        Dir::East,
    ];

    pub fn index(self) -> usize {
        match self {
            Dir::Down => 0,
            Dir::Up => 1,
            Dir::North => 2,
            Dir::South => 3,
            Dir::West => 4,
            Dir::East => 5,
        }
    }

    /// `Vec3i` du pas (`Direction.getStepX/Y/Z`).
    pub fn step(self) -> (i32, i32, i32) {
        match self {
            Dir::Down => (0, -1, 0),
            Dir::Up => (0, 1, 0),
            Dir::North => (0, 0, -1),
            Dir::South => (0, 0, 1),
            Dir::West => (-1, 0, 0),
            Dir::East => (1, 0, 0),
        }
    }

    pub fn opposite(self) -> Dir {
        match self {
            Dir::Down => Dir::Up,
            Dir::Up => Dir::Down,
            Dir::North => Dir::South,
            Dir::South => Dir::North,
            Dir::West => Dir::East,
            Dir::East => Dir::West,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Dir::Down => "down",
            Dir::Up => "up",
            Dir::North => "north",
            Dir::South => "south",
            Dir::West => "west",
            Dir::East => "east",
        }
    }

    pub fn from_name(name: &str) -> Option<Dir> {
        match name {
            "down" => Some(Dir::Down),
            "up" => Some(Dir::Up),
            "north" => Some(Dir::North),
            "south" => Some(Dir::South),
            "west" => Some(Dir::West),
            "east" => Some(Dir::East),
            _ => None,
        }
    }

    /// Axe de la direction (`0` = Y, `1` = Z, `2` = X ; seule l'égalité
    /// d'axe compte).
    pub fn axis(self) -> u8 {
        match self {
            Dir::Down | Dir::Up => 0,
            Dir::North | Dir::South => 1,
            Dir::West | Dir::East => 2,
        }
    }

    pub fn face(self) -> Face {
        match self {
            Dir::Down => Face::Down,
            Dir::Up => Face::Up,
            Dir::North => Face::North,
            Dir::South => Face::South,
            Dir::West => Face::West,
            Dir::East => Face::East,
        }
    }
}

// ─────────────────────────── Effets différés ────────────────────────────────

/// Son du catalyseur (bloom, spread, pose de pousse sculk) à jouer par l'app.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CatalystEffect {
    pub pos: Pos,
    pub sound: &'static str,
    pub volume: f32,
    pub pitch: f32,
}

/// Particule `SCULK_SOUL` du bloom (`sendParticles(..., 2, 0.2, 0.0, 0.2,
/// 0.0)`) : deux entrées par bloom, position exacte `(x+0.5, y+1.15, z+0.5)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CatalystBloomParticle {
    pub pos: [f32; 3],
}

/// Événement `levelEvent(3006, pos, value)` émis par
/// `SculkSpreader.updateCursors` (particules `sculk_charge`/`sculk_charge_pop`
/// et son local `block.sculk.charge`). `full_block` est
/// `level.getBlockState(pos).isCollisionShapeFullBlock` (seule la valeur 0
/// l'utilise : 40 pops rayon 0.45 au lieu de 20 rayon 0.25).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SculkChargeEvent {
    pub pos: Pos,
    pub value: i32,
    pub full_block: bool,
}

// ─────────────────────────── Aides blocs ────────────────────────────────────

fn block_id(name: &str) -> u16 {
    crate::minecraft_data::id_by_name(name).unwrap_or(0)
}

fn block_state(name: &str) -> u16 {
    default_state(block_id(name))
}

fn block_name(state: u16) -> &'static str {
    crate::minecraft_data::block_name(block_of_state(state))
}

fn add(pos: Pos, step: (i32, i32, i32)) -> Pos {
    (pos.0 + step.0, pos.1 + step.1, pos.2 + step.2)
}

fn sub(pos: Pos, step: (i32, i32, i32)) -> Pos {
    (pos.0 - step.0, pos.1 - step.1, pos.2 - step.2)
}

fn manhattan(a: Pos, b: Pos) -> i32 {
    (a.0 - b.0).abs() + (a.1 - b.1).abs() + (a.2 - b.2).abs()
}

fn squared_distance_i(a: Pos, b: Pos) -> f64 {
    let dx = (a.0 - b.0) as f64;
    let dy = (a.1 - b.1) as f64;
    let dz = (a.2 - b.2) as f64;
    dx * dx + dy * dy + dz * dz
}

/// `BlockPos.closerThan(Vec3i, double)` : distance euclidienne stricte.
fn closer_than(a: Pos, b: Pos, distance: f64) -> bool {
    squared_distance_i(a, b) < distance * distance
}

fn chunk_key(pos: Pos) -> ChunkKey {
    (
        pos.0.div_euclid(CHUNK_SIZE_X as i32),
        pos.2.div_euclid(CHUNK_SIZE_Z as i32),
    )
}

fn chunk_loaded(world: &World, pos: Pos) -> bool {
    world
        .get_chunk(
            pos.0.div_euclid(CHUNK_SIZE_X as i32),
            pos.2.div_euclid(CHUNK_SIZE_Z as i32),
        )
        .is_some()
}

fn get_state(world: &World, pos: Pos) -> u16 {
    if pos.1 < 0 || pos.1 >= CHUNK_SIZE_Y as i32 {
        return 0;
    }
    world.get_state_world(pos.0, pos.1, pos.2)
}

/// `World.setBlock` : `flag3 = true` → `setBlock(..., 3)` (notifie le
/// voisinage et la redstone), `false` → `setBlock(..., 2)` (clients/maillage
/// seulement). Renvoie `false` si l'état est inchangé ou hors monde.
fn write_block(
    world: &mut World,
    dirty: &mut Vec<ChunkKey>,
    pos: Pos,
    state: u16,
    flag3: bool,
) -> bool {
    if pos.1 < 0 || pos.1 >= CHUNK_SIZE_Y as i32 {
        return false;
    }
    let current = world.get_state_world(pos.0, pos.1, pos.2);
    if current == state {
        return false;
    }
    if flag3 {
        if !chunk_loaded(world, pos) {
            return false;
        }
        world.set_state_world(pos.0, pos.1, pos.2, state);
    } else if !world.set_state_world_no_update(pos.0, pos.1, pos.2, state) {
        return false;
    }
    let key = chunk_key(pos);
    if !dirty.contains(&key) {
        dirty.push(key);
    }
    true
}

fn push_sound(world: &mut World, pos: Pos, sound: &'static str, volume: f32, pitch: f32) {
    world.pending_sculk_catalyst_effects.push(CatalystEffect {
        pos,
        sound,
        volume,
        pitch,
    });
}

fn is_sculk_block(state: u16) -> bool {
    block_name(state) == "sculk"
}

fn is_sculk_vein(state: u16) -> bool {
    block_name(state) == "sculk_vein"
}

/// `BlockTags.FIRE`.
fn is_fire(state: u16) -> bool {
    matches!(block_name(state), "fire" | "soul_fire")
}

/// État fluide non vide (`water`/`lava` ou `waterlogged=true`).
fn has_fluid(state: u16) -> bool {
    fluid::fluid_of_state_or_waterlogged(state).is_some()
}

fn is_water_fluid_state(state: u16) -> bool {
    fluid::fluid_of_state_or_waterlogged(state) == Some(FluidKind::Water)
}

fn has_non_water_fluid(state: u16) -> bool {
    matches!(
        fluid::fluid_of_state_or_waterlogged(state),
        Some(kind) if kind != FluidKind::Water
    )
}

/// `FluidState.isSourceOfType(Fluids.WATER)` pour un état de bloc.
fn is_water_source_state(state: u16) -> bool {
    match block_name(state) {
        "water" => property(state, "level").map(|l| l == "0").unwrap_or(true),
        // Ces blocs portent toujours une source d'eau Vanilla.
        "seagrass" | "tall_seagrass" | "kelp" | "kelp_plant" | "bubble_column" => true,
        _ => property(state, "waterlogged") == Some("true"),
    }
}

/// `BlockState.canBeReplaced()` (matériau/bloc remplaçable).
fn can_be_replaced(state: u16) -> bool {
    tags::is_replaceable(block_of_state(state))
        || crate::world::block::is_air_state(state)
        || is_sculk_vein(state)
}

/// `MultifaceBlock.hasFace`.
fn has_face(state: u16, dir: Dir) -> bool {
    property(state, dir.name()) == Some("true")
}

fn has_any_face(state: u16) -> bool {
    Dir::ALL.iter().any(|d| has_face(state, *d))
}

/// `MultifaceBlock.availableFaces` : ensemble des faces actives d'une veine
/// (vide pour un bloc qui n'est pas un `MultifaceBlock`, comme `sculk`).
fn available_faces(state: u16) -> Vec<Dir> {
    if !is_sculk_vein(state) {
        return Vec::new();
    }
    Dir::ALL
        .iter()
        .copied()
        .filter(|d| has_face(state, *d))
        .collect()
}

/// `MultifaceBlock.pack(Collection<Direction>)`.
fn pack_facings(facings: &[Dir]) -> i32 {
    let mut bits = 0i32;
    for dir in facings {
        bits |= 1 << dir.index();
    }
    bits
}

fn set_face(state: u16, dir: Dir, value: bool) -> Option<u16> {
    let text = if value { "true" } else { "false" };
    state_with_over(state, &[(dir.name(), text)])
}

/// `Block.isFaceFull(collision, face)` au voisinage monde (formes connectées
/// des barrières/murets incluses).
fn is_full_face_at(world: &World, pos: Pos, dir: Dir) -> bool {
    let boxes = crate::physics::collision::block_collision_boxes_for_state_at(
        world, pos.0, pos.1, pos.2,
    );
    is_face_full(boxes, dir.face())
}

/// `BlockState.isFaceSturdy(level, pos, dir)` (approximation par la forme de
/// collision, comme le reste du moteur).
fn is_face_sturdy(world: &World, pos: Pos, dir: Dir) -> bool {
    is_full_face_at(world, pos, dir)
}

/// `MultifaceBlock.canAttachTo(level, direction, neighborPos, state)` : la
/// face du voisin tournée vers la veine est pleine.
fn can_attach_to(world: &World, dir: Dir, neighbor_pos: Pos) -> bool {
    is_full_face_at(world, neighbor_pos, dir.opposite())
}

/// `BlockState.isCollisionShapeFullBlock` (forme de collision = cube unité,
/// au sens de `Shapes.block()`).
fn collision_shape_full_block(world: &World, pos: Pos) -> bool {
    let boxes = crate::physics::collision::block_collision_boxes_for_state_at(
        world, pos.0, pos.1, pos.2,
    );
    const EPS: f32 = 1.0e-4;
    boxes.len() == 1
        && boxes[0][0].abs() <= EPS
        && boxes[0][1].abs() <= EPS
        && boxes[0][2].abs() <= EPS
        && (boxes[0][3] - 1.0).abs() <= EPS
        && (boxes[0][4] - 1.0).abs() <= EPS
        && (boxes[0][5] - 1.0).abs() <= EPS
}

// ─────────────────────────── Multiface / veines ─────────────────────────────

/// `MultifaceSpreader.SpreadType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpreadType {
    SamePosition,
    SamePlane,
    WrapAround,
}

/// `MultifaceSpreader.DEFAULT_SPREAD_ORDER`.
pub const DEFAULT_SPREAD_TYPES: [SpreadType; 3] = [
    SpreadType::SamePosition,
    SpreadType::SamePlane,
    SpreadType::WrapAround,
];

/// `MultifaceSpreader.SpreadPos`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpreadPos {
    pub pos: Pos,
    pub face: Dir,
}

impl SpreadType {
    /// `SpreadType.getSpreadPos(pos, toward, face)` (arguments dans l'ordre de
    /// l'appel Java : `p_221617_` = direction visée, `p_221616_` = face source).
    pub fn get_spread_pos(self, pos: Pos, toward: Dir, face: Dir) -> SpreadPos {
        match self {
            SpreadType::SamePosition => SpreadPos {
                pos,
                face: toward,
            },
            SpreadType::SamePlane => SpreadPos {
                pos: add(pos, toward.step()),
                face,
            },
            SpreadType::WrapAround => SpreadPos {
                pos: add(add(pos, toward.step()), face.step()),
                face: toward.opposite(),
            },
        }
    }
}

/// `SculkVeinBlock.SculkVeinSpreaderConfig.isOtherBlockValidAsSource` :
/// tout bloc qui n'est pas une veine sculk peut servir de source.
fn is_other_block_valid_as_source(state: u16) -> bool {
    !is_sculk_vein(state)
}

fn can_spread_from(state: u16, dir: Dir) -> bool {
    is_other_block_valid_as_source(state) || has_face(state, dir)
}

/// `SculkVeinBlock.SculkVeinSpreaderConfig.stateCanBeReplaced`.
fn vein_state_can_be_replaced(
    world: &World,
    source_pos: Pos,
    target_pos: Pos,
    face: Dir,
    target_state: u16,
) -> bool {
    let neighbor = get_state(world, add(target_pos, face.step()));
    let neighbor_name = block_name(neighbor);
    if !matches!(neighbor_name, "sculk" | "sculk_catalyst" | "moving_piston") {
        if manhattan(source_pos, target_pos) == 2 {
            let behind = sub(source_pos, face.step());
            if is_face_sturdy(world, behind, face) {
                return false;
            }
        }
        if has_non_water_fluid(target_state) {
            return false;
        }
        if is_fire(target_state) {
            return false;
        }
        return can_be_replaced(target_state) || vein_super_state_can_be_replaced(target_state);
    }
    false
}

/// `MultifaceSpreader.DefaultSpreaderConfig.stateCanBeReplaced` :
/// `isAir() || is(sculk_vein) || (is(water) && fluidState.isSource())`.
fn vein_super_state_can_be_replaced(state: u16) -> bool {
    crate::world::block::is_air_state(state)
        || is_sculk_vein(state)
        || (block_name(state) == "water" && is_water_source_state(state))
}

/// `MultifaceBlock.isValidStateForPlacement`.
fn vein_is_valid_state_for_placement(
    world: &World,
    existing: u16,
    pos: Pos,
    face: Dir,
) -> bool {
    if is_sculk_vein(existing) && has_face(existing, face) {
        return false;
    }
    can_attach_to(world, face, add(pos, face.step()))
}

/// `MultifaceBlock.getStateForPlacement` pour `sculk_vein`.
fn vein_get_state_for_placement(
    world: &World,
    existing: u16,
    pos: Pos,
    face: Dir,
) -> Option<u16> {
    if !vein_is_valid_state_for_placement(world, existing, pos, face) {
        return None;
    }
    let mut base = if is_sculk_vein(existing) {
        existing
    } else if is_water_source_state(existing) {
        let default_vein = block_state("sculk_vein");
        state_with_over(default_vein, &[("waterlogged", "true")]).unwrap_or(default_vein)
    } else {
        block_state("sculk_vein")
    };
    base = set_face(base, face, true)?;
    Some(base)
}

/// `SculkVeinSpreaderConfig.canSpreadInto`.
fn vein_can_spread_into(world: &World, source_pos: Pos, spread: SpreadPos) -> bool {
    let target_state = get_state(world, spread.pos);
    vein_state_can_be_replaced(
        world,
        source_pos,
        spread.pos,
        spread.face,
        target_state,
    ) && vein_is_valid_state_for_placement(world, target_state, spread.pos, spread.face)
}

/// `MultifaceSpreader.getSpreadFromFaceTowardDirection`.
fn get_spread_from_face_toward_direction(
    world: &World,
    state: u16,
    pos: Pos,
    face: Dir,
    toward: Dir,
    spread_types: &[SpreadType],
) -> Option<SpreadPos> {
    if toward.axis() == face.axis() {
        return None;
    }
    if is_other_block_valid_as_source(state) || (has_face(state, face) && !has_face(state, toward))
    {
        for spread_type in spread_types {
            let spread = spread_type.get_spread_pos(pos, toward, face);
            if vein_can_spread_into(world, pos, spread) {
                return Some(spread);
            }
        }
    }
    None
}

/// `MultifaceSpreader.spreadToFace`.
fn spread_to_face(
    world: &mut World,
    dirty: &mut Vec<ChunkKey>,
    spread: SpreadPos,
) -> bool {
    let target_state = get_state(world, spread.pos);
    let Some(new_state) = vein_get_state_for_placement(
        world,
        target_state,
        spread.pos,
        spread.face,
    ) else {
        return false;
    };
    // `markForPostProcessing` du worldgen : sans objet ici.
    write_block(world, dirty, spread.pos, new_state, false)
}

/// `MultifaceSpreader.spreadFromFaceTowardDirection`.
fn spread_from_face_toward_direction(
    world: &mut World,
    dirty: &mut Vec<ChunkKey>,
    state: u16,
    pos: Pos,
    face: Dir,
    toward: Dir,
    spread_types: &[SpreadType],
) -> Option<SpreadPos> {
    let spread =
        get_spread_from_face_toward_direction(world, state, pos, face, toward, spread_types)?;
    if spread_to_face(world, dirty, spread) {
        Some(spread)
    } else {
        None
    }
}

/// `MultifaceSpreader.spreadFromFaceTowardAllDirections`.
fn spread_from_face_toward_all_directions(
    world: &mut World,
    dirty: &mut Vec<ChunkKey>,
    state: u16,
    pos: Pos,
    face: Dir,
    spread_types: &[SpreadType],
) -> usize {
    let mut count = 0;
    for toward in Dir::ALL {
        if spread_from_face_toward_direction(
            world,
            dirty,
            state,
            pos,
            face,
            toward,
            spread_types,
        )
        .is_some()
        {
            count += 1;
        }
    }
    count
}

/// `MultifaceSpreader.spreadAll` : renvoie le nombre de placements réussis.
fn vein_spread_all(
    world: &mut World,
    dirty: &mut Vec<ChunkKey>,
    state: u16,
    pos: Pos,
    spread_types: &[SpreadType],
) -> usize {
    let mut count = 0;
    for face in Dir::ALL {
        if can_spread_from(state, face) {
            count += spread_from_face_toward_all_directions(
                world,
                dirty,
                state,
                pos,
                face,
                spread_types,
            );
        }
    }
    count
}

/// `SculkVeinBlock.regrow` : reconstruit une veine sur les faces données.
fn vein_regrow(
    world: &mut World,
    dirty: &mut Vec<ChunkKey>,
    pos: Pos,
    state: u16,
    facings: &[Dir],
) -> bool {
    let mut vein = block_state("sculk_vein");
    let mut flag = false;
    for &direction in facings {
        let neighbor = add(pos, direction.step());
        if can_attach_to(world, direction, neighbor) {
            if let Some(next) = set_face(vein, direction, true) {
                vein = next;
            }
            flag = true;
        }
    }
    if !flag {
        return false;
    }
    if has_fluid(state) {
        if let Some(next) = state_with_over(vein, &[("waterlogged", "true")]) {
            vein = next;
        }
    }
    let _ = write_block(world, dirty, pos, vein, true);
    true
}

/// `SculkVeinBlock.onDischarged` : retire les faces collées à un bloc
/// `sculk`, puis remplace la veine sans face par de l'air ou de l'eau.
fn vein_on_discharged(
    world: &mut World,
    dirty: &mut Vec<ChunkKey>,
    mut state: u16,
    pos: Pos,
) {
    if !is_sculk_vein(state) {
        return;
    }
    for direction in Dir::ALL {
        if has_face(state, direction) {
            let neighbor = add(pos, direction.step());
            if is_sculk_block(get_state(world, neighbor)) {
                if let Some(next) = set_face(state, direction, false) {
                    state = next;
                }
            }
        }
    }
    if !has_any_face(state) {
        state = if has_fluid(state) {
            default_state(BLOCK_WATER)
        } else {
            default_state(BLOCK_AIR)
        };
    }
    let _ = write_block(world, dirty, pos, state, true);
}

/// `SculkVeinBlock.hasSubstrateAccess`.
fn has_substrate_access(world: &World, state: u16, pos: Pos) -> bool {
    if !is_sculk_vein(state) {
        return false;
    }
    for direction in Dir::ALL {
        if has_face(state, direction)
            && tags::is_in_tag(
                SCULK_REPLACEABLE_TAG,
                block_of_state(get_state(world, add(pos, direction.step()))),
            )
        {
            return true;
        }
    }
    false
}

// ─────────────────────────── PRNG déterministe ──────────────────────────────

fn next_u32(world: &mut World) -> u32 {
    let mut x = world.random_tick_rng | 1;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    world.random_tick_rng = x;
    x
}

/// `RandomSource.nextInt(bound)` (même générateur xorshift que le moteur).
fn next_int(world: &mut World, bound: i32) -> i32 {
    if bound <= 0 {
        return 0;
    }
    (next_u32(world) as i32 & i32::MAX) % bound
}

fn next_f32(world: &mut World) -> f32 {
    (next_u32(world) >> 8) as f32 / 16_777_216.0
}

/// `Util.shuffle` sur les six directions (`Direction.allShuffled`).
fn shuffled_dirs(world: &mut World) -> [Dir; 6] {
    let mut list = Dir::ALL;
    for j in (2..=6usize).rev() {
        let k = next_int(world, j as i32) as usize;
        list.swap(j - 1, k);
    }
    list
}

/// `Util.shuffledCopy(NON_CORNER_NEIGHBOURS, random)`.
fn shuffled_non_corner_offsets(world: &mut World) -> Vec<(i32, i32, i32)> {
    let mut offsets = Vec::with_capacity(18);
    // `BlockPos.betweenClosed` : x le plus rapide, puis y, puis z.
    for z in -1..=1 {
        for y in -1..=1 {
            for x in -1..=1 {
                if (x == 0 || y == 0 || z == 0) && !(x == 0 && y == 0 && z == 0) {
                    offsets.push((x, y, z));
                }
            }
        }
    }
    let len = offsets.len();
    for j in (2..=len).rev() {
        let k = next_int(world, j as i32) as usize;
        offsets.swap(j - 1, k);
    }
    offsets
}

// ─────────────────────────── SculkSpreader ───────────────────────────────────

/// Paramètres immuables d'un `SculkSpreader` (copiés pendant la mise à jour
/// des curseurs pour éviter les emprunts partagés).
#[derive(Debug, Clone, Copy)]
struct SpreaderConfig {
    is_world_generation: bool,
    replaceable_tag: &'static str,
    growth_spawn_cost: i32,
    no_growth_radius: i32,
    charge_decay_rate: i32,
    additional_decay_rate: i32,
}

/// Un curseur de charge (`SculkSpreader.ChargeCursor`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChargeCursor {
    pub pos: Pos,
    pub charge: i32,
    pub update_delay: i32,
    pub decay_delay: i32,
    /// Faces du bloc porteur si c'est une veine sculk (`facings` NBT).
    pub facings: Option<Vec<Dir>>,
}

impl ChargeCursor {
    /// `new ChargeCursor(pos, charge)` : `decay_delay = 1`,
    /// `update_delay = 0`, `facings = null`.
    pub fn new(pos: Pos, charge: i32) -> Self {
        Self {
            pos,
            charge,
            update_delay: 0,
            decay_delay: 1,
            facings: None,
        }
    }

    /// `ChargeCursor.mergeWith` : additionne la charge et garde le plus petit
    /// délai de mise à jour.
    pub fn merge_with(&mut self, other: &mut ChargeCursor) {
        self.charge += other.charge;
        other.charge = 0;
        self.update_delay = self.update_delay.min(other.update_delay);
    }

    /// `ChargeCursor.shouldUpdate`.
    fn should_update(&self, world: &World, catalyst_pos: Pos, is_world_gen: bool) -> bool {
        if self.charge <= 0 {
            return false;
        }
        if is_world_gen {
            return true;
        }
        chunk_loaded(world, catalyst_pos)
    }
}

/// `net.minecraft.world.level.block.SculkSpreader` (spreader de catalyseur ou
/// de génération de patch sculk).
#[derive(Debug, Clone, PartialEq)]
pub struct SculkSpreader {
    pub is_world_generation: bool,
    pub replaceable_tag: &'static str,
    pub growth_spawn_cost: i32,
    pub no_growth_radius: i32,
    pub charge_decay_rate: i32,
    pub additional_decay_rate: i32,
    pub cursors: Vec<ChargeCursor>,
}

impl SculkSpreader {
    pub fn new(
        is_world_generation: bool,
        replaceable_tag: &'static str,
        growth_spawn_cost: i32,
        no_growth_radius: i32,
        charge_decay_rate: i32,
        additional_decay_rate: i32,
    ) -> Self {
        Self {
            is_world_generation,
            replaceable_tag,
            growth_spawn_cost,
            no_growth_radius,
            charge_decay_rate,
            additional_decay_rate,
            cursors: Vec::new(),
        }
    }

    /// `SculkSpreader.createLevelSpreader` : celui du catalyseur.
    pub fn create_level_spreader() -> Self {
        Self::new(
            false,
            SCULK_REPLACEABLE_TAG,
            LEVEL_GROWTH_SPAWN_COST,
            LEVEL_NO_GROWTH_RADIUS,
            LEVEL_CHARGE_DECAY_RATE,
            LEVEL_ADDITIONAL_DECAY_RATE,
        )
    }

    /// `SculkSpreader.createWorldGenSpreader`.
    pub fn create_world_gen_spreader() -> Self {
        Self::new(
            true,
            SCULK_REPLACEABLE_WORLD_GEN_TAG,
            WORLD_GEN_GROWTH_SPAWN_COST,
            WORLD_GEN_NO_GROWTH_RADIUS,
            WORLD_GEN_CHARGE_DECAY_RATE,
            WORLD_GEN_ADDITIONAL_DECAY_RATE,
        )
    }

    fn config(&self) -> SpreaderConfig {
        SpreaderConfig {
            is_world_generation: self.is_world_generation,
            replaceable_tag: self.replaceable_tag,
            growth_spawn_cost: self.growth_spawn_cost,
            no_growth_radius: self.no_growth_radius,
            charge_decay_rate: self.charge_decay_rate,
            additional_decay_rate: self.additional_decay_rate,
        }
    }

    pub fn is_world_generation(&self) -> bool {
        self.is_world_generation
    }

    pub fn replaceable_blocks(&self) -> &'static str {
        self.replaceable_tag
    }

    pub fn clear(&mut self) {
        self.cursors.clear();
    }

    /// `SculkSpreader.addCursors` : découpe la charge en curseurs de 1000 max.
    pub fn add_cursors(&mut self, pos: Pos, mut charge: i32) {
        while charge > 0 {
            let amount = charge.min(MAX_CHARGE);
            self.add_cursor(ChargeCursor::new(pos, amount));
            charge -= amount;
        }
    }

    /// `SculkSpreader.addCursor` : plafonné à 32 curseurs.
    pub fn add_cursor(&mut self, cursor: ChargeCursor) {
        if self.cursors.len() < MAX_CURSORS {
            self.cursors.push(cursor);
        }
    }

    /// `SculkSpreader.updateCursors` : met à jour chaque curseur, émet les
    /// particules virtuelles (non rendues, cf. en-tête), fusionne les curseurs
    /// d'une même position (hors worldgen) et compacte la liste.
    pub fn update_cursors(
        &mut self,
        world: &mut World,
        catalyst_pos: Pos,
        should_convert: bool,
    ) -> Vec<ChunkKey> {
        let mut dirty: Vec<ChunkKey> = Vec::new();
        if self.cursors.is_empty() {
            return dirty;
        }
        let cfg = self.config();
        let old = std::mem::take(&mut self.cursors);
        let mut out: Vec<ChargeCursor> = Vec::new();
        let mut by_pos: HashMap<Pos, usize> = HashMap::new();
        let mut totals: HashMap<Pos, i32> = HashMap::new();

        for mut cursor in old {
            update_cursor(&mut cursor, world, catalyst_pos, &mut dirty, &cfg, should_convert);
            if cursor.charge <= 0 {
                // `levelEvent(3006, cursor.pos, 0)` : particules
                // `sculk_charge_pop`.
                let full_block = collision_shape_full_block(world, cursor.pos);
                world.pending_sculk_charge_events.push(SculkChargeEvent {
                    pos: cursor.pos,
                    value: 0,
                    full_block,
                });
                continue;
            }
            *totals.entry(cursor.pos).or_insert(0) += cursor.charge;
            if let Some(&idx) = by_pos.get(&cursor.pos) {
                let existing = &mut out[idx];
                if !self.is_world_generation
                    && cursor.charge + existing.charge <= MAX_CHARGE
                {
                    existing.merge_with(&mut cursor);
                } else {
                    let new_charge = cursor.charge;
                    let new_idx = out.len();
                    out.push(cursor);
                    if new_charge < out[idx].charge {
                        by_pos.insert(out[new_idx].pos, new_idx);
                    }
                }
            } else {
                let idx = out.len();
                by_pos.insert(cursor.pos, idx);
                out.push(cursor);
            }
        }

        // `levelEvent(3006, pos, (i << 6) + pack(facings))` : particules
        // `sculk_charge`. Ordre trié par position (déterministe ; la
        // `Object2IntOpenHashMap` Java n'a pas d'ordre contractuel).
        let mut total_entries: Vec<(Pos, i32)> = totals.into_iter().collect();
        total_entries.sort_unstable_by_key(|(p, _)| *p);
        for (pos, k) in total_entries {
            if k <= 0 {
                continue;
            }
            let Some(&idx) = by_pos.get(&pos) else {
                continue;
            };
            let Some(facings) = out[idx].facings.as_deref() else {
                continue;
            };
            let i = ((1.0 + k as f64).ln() / 2.3f64) as i32 + 1;
            let value = (i << 6) + pack_facings(facings);
            world.pending_sculk_charge_events.push(SculkChargeEvent {
                pos,
                value,
                full_block: false,
            });
        }
        self.cursors = out;
        dirty
    }

    /// `SculkSpreader.save` : liste NBT `cursors`. `y_offset` est le delta
    /// ordonnée moteur → Java (`-64` : le moteur place la mer à y=64).
    pub fn save_nbt(&self, tag: &mut Tag, y_offset: i32) {
        let items = self
            .cursors
            .iter()
            .map(|cursor| cursor_to_nbt(cursor, y_offset))
            .collect();
        tag.set(
            KEY_CURSORS,
            Tag::List {
                elem_type: 10,
                items,
            },
        );
    }

    /// `SculkSpreader.load` : relit `cursors` (au plus 32 entrées). `y_offset`
    /// est le même delta moteur → Java (`-64`) : les positions Java sont
    /// converties en coordonnées moteur (`y_moteur = y_java + 64`).
    pub fn load_nbt(&mut self, tag: &Tag, y_offset: i32) {
        let Some(Tag::List { items, .. }) = tag.get(KEY_CURSORS) else {
            return;
        };
        self.cursors.clear();
        for item in items.iter().take(MAX_CURSORS) {
            if let Some(cursor) = cursor_from_nbt(item, y_offset) {
                self.add_cursor(cursor);
            }
        }
    }
}

// ─────────────────────────── Comportements ──────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Behavior {
    Default,
    Sculk,
    Vein,
}

fn behavior_of(state: u16) -> Behavior {
    match block_name(state) {
        "sculk" => Behavior::Sculk,
        "sculk_vein" => Behavior::Vein,
        _ => Behavior::Default,
    }
}

fn can_change_block_state_on_spread(behavior: Behavior) -> bool {
    !matches!(behavior, Behavior::Sculk)
}

fn update_decay_delay(behavior: Behavior, decay_delay: i32) -> i32 {
    match behavior {
        Behavior::Default => (decay_delay - 1).max(0),
        Behavior::Sculk | Behavior::Vein => 1,
    }
}

/// `SculkBehaviour.getSculkSpreadDelay` (1 pour tous les comportements).
fn sculk_spread_delay(_behavior: Behavior) -> i32 {
    1
}

/// `SculkBlock.attemptUseCharge`.
fn sculk_attempt_use_charge(
    cursor: &mut ChargeCursor,
    world: &mut World,
    dirty: &mut Vec<ChunkKey>,
    catalyst_pos: Pos,
    cfg: &SpreaderConfig,
) -> i32 {
    let charge = cursor.charge;
    if charge == 0 || next_int(world, cfg.charge_decay_rate) != 0 {
        return charge;
    }
    let pos = cursor.pos;
    let flag = closer_than(pos, catalyst_pos, cfg.no_growth_radius as f64);
    if !flag && can_place_growth(world, pos) {
        let cost = cfg.growth_spawn_cost;
        if next_int(world, cost) < charge {
            let above = (pos.0, pos.1 + 1, pos.2);
            let growth = random_growth_state(world, above, cfg.is_world_generation);
            let sound = if block_name(growth) == "sculk_shrieker" {
                SOUND_SHRIEKER_PLACE
            } else {
                SOUND_SENSOR_PLACE
            };
            write_block(world, dirty, above, growth, true);
            push_sound(world, pos, sound, 1.0, 1.0);
        }
        (charge - cost).max(0)
    } else if next_int(world, cfg.additional_decay_rate) != 0 {
        charge
    } else if flag {
        charge - 1
    } else {
        charge - decay_penalty(cfg, pos, catalyst_pos, charge)
    }
}

/// `SculkBlock.getDecayPenalty`.
fn decay_penalty(cfg: &SpreaderConfig, cursor_pos: Pos, catalyst_pos: Pos, charge: i32) -> i32 {
    let radius = cfg.no_growth_radius;
    let f = (squared_distance_i(cursor_pos, catalyst_pos).sqrt() as f32 - radius as f32).powi(2);
    let j = (24 - radius) as f32;
    let j = j * j;
    let f1 = (f / j).min(1.0);
    ((charge as f32 * f1 * 0.5) as i32).max(1)
}

/// `SculkBlock.canPlaceGrowth` : air/eau au-dessus et au plus 2
/// capteurs/hurleurs dans le cube `(-4..=4, 0..=2, -4..=4)`.
fn can_place_growth(world: &World, pos: Pos) -> bool {
    let above = (pos.0, pos.1 + 1, pos.2);
    let above_state = get_state(world, above);
    let allowed = crate::world::block::is_air_state(above_state)
        || (block_name(above_state) == "water"
            && fluid::fluid_of_state(above_state) == Some(FluidKind::Water));
    if !allowed {
        return false;
    }
    let mut count = 0;
    for y in pos.1..=pos.1 + 2 {
        for z in pos.2 - 4..=pos.2 + 4 {
            for x in pos.0 - 4..=pos.0 + 4 {
                let state = get_state(world, (x, y, z));
                if matches!(block_name(state), "sculk_sensor" | "sculk_shrieker") {
                    count += 1;
                    if count > 2 {
                        return false;
                    }
                }
            }
        }
    }
    true
}

/// `SculkBlock.getRandomGrowthState` : 1/11 hurleur (`can_summon` selon
/// worldgen), sinon capteur ; `waterlogged=true` si le fluide est présent.
fn random_growth_state(world: &mut World, pos: Pos, world_gen: bool) -> u16 {
    let mut state = if next_int(world, SHRIEKER_PLACEMENT_RATE) == 0 {
        let can_summon = if world_gen { "true" } else { "false" };
        state_with(
            block_id("sculk_shrieker"),
            &[("can_summon", can_summon)],
        )
        .unwrap_or_else(|| block_state("sculk_shrieker"))
    } else {
        block_state("sculk_sensor")
    };
    if property(state, "waterlogged").is_some() && has_fluid(get_state(world, pos)) {
        if let Some(next) = state_with_over(state, &[("waterlogged", "true")]) {
            state = next;
        }
    }
    state
}

/// `SculkVeinBlock.attemptPlaceSculk` : convertit un voisin du tag
/// `replaceableBlocks` en `sculk`, étend les veines depuis ce nouveau bloc et
/// nettoie les veines voisines.
fn vein_attempt_place_sculk(
    world: &mut World,
    dirty: &mut Vec<ChunkKey>,
    pos: Pos,
    cfg: &SpreaderConfig,
) -> bool {
    let state = get_state(world, pos);
    for direction in shuffled_dirs(world) {
        if !has_face(state, direction) {
            continue;
        }
        let neighbor = add(pos, direction.step());
        let neighbor_state = get_state(world, neighbor);
        if tags::is_in_tag(cfg.replaceable_tag, block_of_state(neighbor_state)) {
            let sculk = block_state("sculk");
            write_block(world, dirty, neighbor, sculk, true);
            // `SculkVeinBlock.attemptPlaceSculk` :
            // `Block.pushEntitiesUp(blockstate1, sculk, level, blockpos)`.
            crate::world::block::push_entities_up(
                world,
                neighbor,
                neighbor_state,
                sculk,
            );
            push_sound(world, neighbor, SOUND_SPREAD, 1.0, 1.0);
            let _ = vein_spread_all(world, dirty, sculk, neighbor, &DEFAULT_SPREAD_TYPES);
            let opposite = direction.opposite();
            for direction2 in Dir::ALL {
                if direction2 == opposite {
                    continue;
                }
                let neighbor2 = add(neighbor, direction2.step());
                let state2 = get_state(world, neighbor2);
                if is_sculk_vein(state2) {
                    vein_on_discharged(world, dirty, state2, neighbor2);
                }
            }
            return true;
        }
    }
    false
}

/// `SculkVeinBlock.attemptUseCharge`.
fn vein_attempt_use_charge(
    cursor: &mut ChargeCursor,
    world: &mut World,
    dirty: &mut Vec<ChunkKey>,
    cfg: &SpreaderConfig,
    should_convert: bool,
) -> i32 {
    if should_convert && vein_attempt_place_sculk(world, dirty, cursor.pos, cfg) {
        return cursor.charge - 1;
    }
    if next_int(world, cfg.charge_decay_rate) == 0 {
        (cursor.charge as f32 * MAX_DECAY_FACTOR).floor() as i32
    } else {
        cursor.charge
    }
}

fn attempt_use_charge(
    behavior: Behavior,
    cursor: &mut ChargeCursor,
    world: &mut World,
    dirty: &mut Vec<ChunkKey>,
    catalyst_pos: Pos,
    cfg: &SpreaderConfig,
    should_convert: bool,
) -> i32 {
    match behavior {
        Behavior::Default => {
            if cursor.decay_delay > 0 {
                cursor.charge
            } else {
                0
            }
        }
        Behavior::Sculk => sculk_attempt_use_charge(cursor, world, dirty, catalyst_pos, cfg),
        Behavior::Vein => {
            vein_attempt_use_charge(cursor, world, dirty, cfg, should_convert)
        }
    }
}

fn on_discharged(
    world: &mut World,
    dirty: &mut Vec<ChunkKey>,
    behavior: Behavior,
    state: u16,
    pos: Pos,
) {
    if behavior == Behavior::Vein {
        vein_on_discharged(world, dirty, state, pos);
    }
}

/// `SculkBehaviour.attemptSpreadVein` (dispatch `SculkBlock`, `SculkVeinBlock`
/// et comportement par défaut).
fn attempt_spread_vein(
    behavior: Behavior,
    world: &mut World,
    dirty: &mut Vec<ChunkKey>,
    state: u16,
    pos: Pos,
    facings: Option<&[Dir]>,
    cfg: &SpreaderConfig,
) -> bool {
    match behavior {
        Behavior::Sculk | Behavior::Vein => {
            vein_spread_all(world, dirty, state, pos, &DEFAULT_SPREAD_TYPES) > 0
        }
        Behavior::Default => match facings {
            None => {
                // `sameSpaceSpreader` : `SpreadType.SAME_POSITION` seul.
                vein_spread_all(world, dirty, state, pos, &[SpreadType::SamePosition]) > 0
            }
            Some(faces) if !faces.is_empty() => {
                if !crate::world::block::is_air_state(state) && !is_water_fluid_state(state) {
                    false
                } else {
                    vein_regrow(world, dirty, pos, state, faces)
                }
            }
            Some(_) => vein_spread_all(world, dirty, state, pos, &DEFAULT_SPREAD_TYPES) > 0,
        },
    }
}

/// `SculkSpreader.ChargeCursor.update`.
fn update_cursor(
    cursor: &mut ChargeCursor,
    world: &mut World,
    catalyst_pos: Pos,
    dirty: &mut Vec<ChunkKey>,
    cfg: &SpreaderConfig,
    should_convert: bool,
) {
    if !cursor.should_update(world, catalyst_pos, cfg.is_world_generation) {
        return;
    }
    if cursor.update_delay > 0 {
        cursor.update_delay -= 1;
        return;
    }

    let mut state = get_state(world, cursor.pos);
    let mut behavior = behavior_of(state);
    if should_convert
        && attempt_spread_vein(
            behavior,
            world,
            dirty,
            state,
            cursor.pos,
            cursor.facings.as_deref(),
            cfg,
        )
    {
        if can_change_block_state_on_spread(behavior) {
            state = get_state(world, cursor.pos);
            behavior = behavior_of(state);
        }
        push_sound(world, cursor.pos, SOUND_SPREAD, 1.0, 1.0);
    }

    cursor.charge = attempt_use_charge(
        behavior,
        cursor,
        world,
        dirty,
        catalyst_pos,
        cfg,
        should_convert,
    );
    if cursor.charge <= 0 {
        on_discharged(world, dirty, behavior, state, cursor.pos);
    } else {
        if let Some(next) = get_valid_movement_pos(world, cursor.pos) {
            on_discharged(world, dirty, behavior, state, cursor.pos);
            cursor.pos = next;
            if cfg.is_world_generation
                && !closer_than(
                    cursor.pos,
                    (catalyst_pos.0, cursor.pos.1, catalyst_pos.2),
                    15.0,
                )
            {
                cursor.charge = 0;
                return;
            }
            state = get_state(world, cursor.pos);
        }
        if matches!(behavior_of(state), Behavior::Sculk | Behavior::Vein) {
            cursor.facings = Some(available_faces(state));
        }
        cursor.decay_delay = update_decay_delay(behavior, cursor.decay_delay);
        cursor.update_delay = sculk_spread_delay(behavior);
    }
}

/// `SculkSpreader.ChargeCursor.getMovementUnobstructed` / `isMovementUnobstructed`.
fn is_movement_unobstructed(world: &World, pos: Pos, target: Pos) -> bool {
    if manhattan(pos, target) == 1 {
        return true;
    }
    let diff = (target.0 - pos.0, target.1 - pos.1, target.2 - pos.2);
    let dir_x = if diff.0 < 0 { Dir::West } else { Dir::East };
    let dir_y = if diff.1 < 0 { Dir::Down } else { Dir::Up };
    let dir_z = if diff.2 < 0 { Dir::North } else { Dir::South };
    if diff.0 == 0 {
        is_unobstructed(world, pos, dir_y) || is_unobstructed(world, pos, dir_z)
    } else if diff.1 == 0 {
        is_unobstructed(world, pos, dir_x) || is_unobstructed(world, pos, dir_z)
    } else {
        is_unobstructed(world, pos, dir_x) || is_unobstructed(world, pos, dir_y)
    }
}

/// `ChargeCursor.isUnobstructed`.
fn is_unobstructed(world: &World, pos: Pos, dir: Dir) -> bool {
    let neighbor = add(pos, dir.step());
    !is_face_sturdy(world, neighbor, dir.opposite())
}

/// `ChargeCursor.getValidMovementPos` : voisin (non diagonal) porteur de
/// `sculk`/`sculk_vein`, mouvement non obstrué, préférence pour une veine
/// ayant accès à un substrat remplaçable.
fn get_valid_movement_pos(world: &mut World, pos: Pos) -> Option<Pos> {
    let offsets = shuffled_non_corner_offsets(world);
    let mut result = pos;
    for (dx, dy, dz) in offsets {
        let candidate = (pos.0 + dx, pos.1 + dy, pos.2 + dz);
        let state = get_state(world, candidate);
        if matches!(behavior_of(state), Behavior::Sculk | Behavior::Vein)
            && is_movement_unobstructed(world, pos, candidate)
        {
            result = candidate;
            if has_substrate_access(world, state, candidate) {
                break;
            }
        }
    }
    if result == pos {
        None
    } else {
        Some(result)
    }
}

// ─────────────────────────── Block entity & événements ──────────────────────

/// État persisté du catalyseur : uniquement le spreader (`cursors`), comme
/// `SculkCatalystBlockEntity.saveAdditional`/`load`.
#[derive(Debug, Clone, PartialEq)]
pub struct SculkCatalystState {
    pub spreader: SculkSpreader,
}

impl Default for SculkCatalystState {
    fn default() -> Self {
        Self {
            spreader: SculkSpreader::create_level_spreader(),
        }
    }
}

impl SculkCatalystState {
    /// Champs `block_entities.json` : les curseurs vivent dans `extra.cursors`
    /// (le format `data` est limité aux entiers).
    pub fn save_data(
        &self,
        _data: &mut HashMap<String, i64>,
        extra: &mut HashMap<String, serde_json::Value>,
    ) {
        let items = self
            .spreader
            .cursors
            .iter()
            .map(cursor_to_json)
            .collect();
        extra.insert(
            KEY_CURSORS.to_string(),
            serde_json::Value::Array(items),
        );
    }

    /// Relit `extra.cursors` (absent ou invalide → spreader de niveau vide).
    pub fn load_data(
        _data: &HashMap<String, i64>,
        extra: &HashMap<String, serde_json::Value>,
    ) -> Self {
        let mut state = SculkCatalystState::default();
        if let Some(serde_json::Value::Array(items)) = extra.get(KEY_CURSORS) {
            for item in items.iter().take(MAX_CURSORS) {
                if let Some(cursor) = cursor_from_json(item) {
                    state.spreader.add_cursor(cursor);
                }
            }
        }
        state
    }

    /// Sérialisation NBT du block entity (`cursors`, delta y `-64` moteur →
    /// Java).
    pub fn save_nbt(&self, tag: &mut Tag, y_offset: i32) {
        self.spreader.save_nbt(tag, y_offset);
    }

    /// Lecture NBT (`cursors`, delta y `-64` moteur → Java : `y_java - (-64)`
    /// redonne l'ordonnée moteur).
    pub fn load_nbt(&mut self, tag: &Tag, y_offset: i32) {
        self.spreader.load_nbt(tag, y_offset);
    }
}

fn cursor_to_json(cursor: &ChargeCursor) -> serde_json::Value {
    let mut map = serde_json::Map::new();
    map.insert(
        "pos".to_string(),
        serde_json::json!([cursor.pos.0, cursor.pos.1, cursor.pos.2]),
    );
    map.insert(
        "charge".to_string(),
        serde_json::json!(cursor.charge.clamp(0, MAX_CHARGE)),
    );
    map.insert(
        "decay_delay".to_string(),
        serde_json::json!(cursor.decay_delay.clamp(0, 1)),
    );
    map.insert(
        "update_delay".to_string(),
        serde_json::json!(cursor.update_delay.max(0)),
    );
    if let Some(facings) = &cursor.facings {
        map.insert(
            "facings".to_string(),
            serde_json::Value::Array(
                facings
                    .iter()
                    .map(|dir| serde_json::Value::String(dir.name().to_string()))
                    .collect(),
            ),
        );
    }
    serde_json::Value::Object(map)
}

fn cursor_from_json(value: &serde_json::Value) -> Option<ChargeCursor> {
    let pos = value.get("pos")?.as_array()?;
    if pos.len() != 3 {
        return None;
    }
    let coord = |i: usize| -> Option<i32> {
        let v = pos.get(i)?.as_i64()?;
        i32::try_from(v).ok()
    };
    let cursor_pos = (coord(0)?, coord(1)?, coord(2)?);
    let charge = value
        .get("charge")
        .and_then(|v| v.as_i64())
        .unwrap_or(0)
        .clamp(0, MAX_CHARGE as i64) as i32;
    let decay_delay = value
        .get("decay_delay")
        .and_then(|v| v.as_i64())
        .unwrap_or(1)
        .clamp(0, 1) as i32;
    let update_delay = value
        .get("update_delay")
        .and_then(|v| v.as_i64())
        .unwrap_or(0)
        .clamp(0, i32::MAX as i64) as i32;
    let facings = match value.get("facings") {
        Some(serde_json::Value::Array(items)) => {
            let mut faces: Vec<Dir> = items
                .iter()
                .filter_map(|v| v.as_str())
                .filter_map(Dir::from_name)
                .collect();
            faces.sort_by_key(|d| d.index());
            faces.dedup();
            Some(faces)
        }
        _ => None,
    };
    Some(ChargeCursor {
        pos: cursor_pos,
        charge,
        update_delay,
        decay_delay,
        facings,
    })
}

fn tag_i32(tag: &Tag) -> Option<i32> {
    tag.as_i32()
        .or_else(|| tag.as_i16().map(i32::from))
        .or_else(|| tag.as_i8().map(i32::from))
}

fn cursor_to_nbt(cursor: &ChargeCursor, y_offset: i32) -> Tag {
    let mut entries = vec![
        (
            "pos".to_string(),
            Tag::IntArray(vec![
                cursor.pos.0,
                cursor.pos.1 + y_offset,
                cursor.pos.2,
            ]),
        ),
        (
            "charge".to_string(),
            Tag::Int(cursor.charge.clamp(0, MAX_CHARGE)),
        ),
        (
            "decay_delay".to_string(),
            Tag::Int(cursor.decay_delay.clamp(0, 1)),
        ),
        (
            "update_delay".to_string(),
            Tag::Int(cursor.update_delay.max(0)),
        ),
    ];
    if let Some(facings) = &cursor.facings {
        entries.push((
            "facings".to_string(),
            Tag::List {
                elem_type: 8,
                items: facings
                    .iter()
                    .map(|dir| Tag::String(dir.name().to_string()))
                    .collect(),
            },
        ));
    }
    Tag::Compound(entries)
}

fn cursor_from_nbt(tag: &Tag, y_offset: i32) -> Option<ChargeCursor> {
    let pos_tag = tag.get("pos")?;
    let (x, y, z) = match pos_tag {
        Tag::IntArray(values) if values.len() == 3 => (values[0], values[1], values[2]),
        _ => return None,
    };
    let pos = (x, y - y_offset, z);
    let charge = tag
        .get("charge")
        .and_then(tag_i32)
        .unwrap_or(0)
        .clamp(0, MAX_CHARGE);
    let decay_delay = tag
        .get("decay_delay")
        .and_then(tag_i32)
        .unwrap_or(1)
        .clamp(0, 1);
    let update_delay = tag
        .get("update_delay")
        .and_then(tag_i32)
        .unwrap_or(0)
        .max(0);
    let facings = match tag.get("facings") {
        Some(Tag::List { items, .. }) => {
            let mut faces: Vec<Dir> = items
                .iter()
                .filter_map(|t| t.as_str())
                .filter_map(Dir::from_name)
                .collect();
            faces.sort_by_key(|d| d.index());
            faces.dedup();
            Some(faces)
        }
        _ => None,
    };
    Some(ChargeCursor {
        pos,
        charge,
        update_delay,
        decay_delay,
        facings,
    })
}

/// Vrai si l'id de bloc est `minecraft:sculk_catalyst`.
pub fn is_catalyst_block(id: u16) -> bool {
    crate::minecraft_data::block_name(id) == "sculk_catalyst"
}

/// État de bloc d'un catalyseur (`bloom` booléen).
pub fn catalyst_state(bloom: bool) -> Option<u16> {
    let block = crate::minecraft_data::id_by_name("sculk_catalyst")?;
    let value = if bloom { "true" } else { "false" };
    state_with(block, &[("bloom", value)])
}

/// Vrai si l'état de bloc porte `bloom=true`.
pub fn is_bloom(state: u16) -> bool {
    property(state, "bloom") == Some("true")
}

/// Catalyseurs dans le rayon `radius` autour de `source` (union des chunks
/// chargés, triée et dédoublonnée).
pub fn catalysts_in_range(world: &World, source: [f64; 3], radius: f64) -> Vec<Pos> {
    if !(radius.is_finite() && radius >= 0.0) {
        return Vec::new();
    }
    let min_x = (source[0] - radius).floor() as i32;
    let max_x = (source[0] + radius).floor() as i32;
    let min_y = ((source[1] - radius).floor() as i32).max(0);
    let max_y = ((source[1] + radius).floor() as i32).min(CHUNK_SIZE_Y as i32 - 1);
    let min_z = (source[2] - radius).floor() as i32;
    let max_z = (source[2] + radius).floor() as i32;
    if min_y > max_y {
        return Vec::new();
    }
    let cx0 = min_x.div_euclid(CHUNK_SIZE_X as i32);
    let cx1 = max_x.div_euclid(CHUNK_SIZE_X as i32);
    let cz0 = min_z.div_euclid(CHUNK_SIZE_Z as i32);
    let cz1 = max_z.div_euclid(CHUNK_SIZE_Z as i32);
    let mut out = Vec::new();
    for cx in cx0..=cx1 {
        for cz in cz0..=cz1 {
            let Some(arc) = world.get_chunk(cx, cz) else {
                continue;
            };
            let Ok(chunk) = arc.lock() else {
                continue;
            };
            let x0 = min_x.max(cx * CHUNK_SIZE_X as i32);
            let x1 = max_x.min(cx * CHUNK_SIZE_X as i32 + CHUNK_SIZE_X as i32 - 1);
            let z0 = min_z.max(cz * CHUNK_SIZE_Z as i32);
            let z1 = max_z.min(cz * CHUNK_SIZE_Z as i32 + CHUNK_SIZE_Z as i32 - 1);
            for x in x0..=x1 {
                for z in z0..=z1 {
                    for y in min_y..=max_y {
                        let state = chunk.get_state_world(x, y, z);
                        if is_catalyst_block(block_of_state(state)) {
                            out.push((x, y, z));
                        }
                    }
                }
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// Centre d'un bloc (`BlockPositionSource`).
pub fn center(pos: Pos) -> [f64; 3] {
    [pos.0 as f64 + 0.5, pos.1 as f64 + 0.5, pos.2 as f64 + 0.5]
}

/// État mutable d'un catalyseur, adopté depuis le block entity persisté (ou
/// le cache du monde) à défaut.
pub fn ensure_state(world: &mut World, pos: Pos) -> &mut SculkCatalystState {
    if !world.sculk_catalysts.contains_key(&pos) {
        if let Some(BlockEntity::SculkCatalyst(state)) = block_entity::get(pos) {
            world.sculk_catalysts.insert(pos, state);
        }
    }
    world.sculk_catalysts.entry(pos).or_default()
}

/// Renvoie l'état adopté et `true` s'il venait du registre persisté.
fn adopt_state(world: &World, pos: Pos) -> (SculkCatalystState, bool) {
    match block_entity::get(pos) {
        Some(BlockEntity::SculkCatalyst(state)) => (state, true),
        _ => (
            world
                .sculk_catalysts
                .get(&pos)
                .cloned()
                .unwrap_or_default(),
            false,
        ),
    }
}

fn store_state(pos: Pos, state: &SculkCatalystState) {
    block_entity::store(
        pos,
        BlockEntity::SculkCatalyst(state.clone()),
    );
}

/// `CatalystListener.handleGameEvent` : sur `ENTITY_DIE` d'une entité
/// vivante dans le rayon 8, consomme son XP (si `shouldDropExperience` et
/// `experienceReward > 0`) en curseurs, marque l'expérience consommée et fait
/// fleurir le catalyseur. Renvoie `true` si l'événement a été pris en charge
/// (y compris quand l'expérience était déjà consommée par un autre
/// catalyseur).
pub fn handle_game_event(
    world: &mut World,
    pos: Pos,
    event: GameEvent,
    source: [f64; 3],
    entity: &mut GameEventEntity,
) -> bool {
    if event != GameEvent::EntityDie {
        return false;
    }
    if !entity.is_living {
        return false;
    }
    if entity.was_experience_consumed {
        return true;
    }
    if entity.should_drop_experience && entity.experience_reward > 0 {
        let cursor_pos = (
            source[0].floor() as i32,
            (source[1] + 0.5).floor() as i32,
            source[2].floor() as i32,
        );
        let state = ensure_state(world, pos);
        state
            .spreader
            .add_cursors(cursor_pos, entity.experience_reward);
        let snapshot = state.clone();
        store_state(pos, &snapshot);
        // `tryAwardItSpreadsAdvancement` : advancement non déclenché ici
        // (cf. en-tête).
    }
    entity.was_experience_consumed = true;
    bloom(world, pos);
    true
}

/// `CatalystListener.bloom` : `bloom=true`, tick planifié à 8 ticks vers le
/// bloc catalyseur, 2 particules `SCULK_SOUL` à `(x+0.5, y+1.15, z+0.5)` et
/// son `block.sculk_catalyst.bloom` (2.0, 0.6..1.0).
pub fn bloom(world: &mut World, pos: Pos) {
    let state = get_state(world, pos);
    let block = block_of_state(state);
    if !is_catalyst_block(block) {
        return;
    }
    if let Some(next) = state_with_over(state, &[("bloom", "true")]) {
        world.set_state_world(pos.0, pos.1, pos.2, next);
    }
    world.schedule_block_tick(
        pos,
        block,
        PULSE_TICKS as u32,
        crate::world::tick::TickPriority::Normal,
    );
    let particle_pos = [
        pos.0 as f32 + 0.5,
        pos.1 as f32 + 1.15,
        pos.2 as f32 + 0.5,
    ];
    for _ in 0..2 {
        world
            .pending_sculk_catalyst_particles
            .push(CatalystBloomParticle { pos: particle_pos });
    }
    let pitch = 0.6 + next_f32(world) * 0.4;
    push_sound(world, pos, SOUND_BLOOM, 2.0, pitch);
}

/// `SculkCatalystBlock.tick` (tick planifié à 8 ticks) : remet `bloom=false`.
pub fn scheduled_tick(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut dirty = Vec::new();
    let state = get_state(world, pos);
    if is_catalyst_block(block_of_state(state)) && is_bloom(state) {
        if let Some(next) = state_with_over(state, &[("bloom", "false")]) {
            write_block(world, &mut dirty, pos, next, true);
        }
    }
    dirty
}

/// `SculkCatalystBlockEntity.serverTick` : `updateCursors(..., true)`.
pub fn server_tick(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let (mut state, registered) = adopt_state(world, pos);
    let before = state.clone();
    let dirty = state.spreader.update_cursors(world, pos, true);
    if !registered || state != before {
        store_state(pos, &state);
    }
    world.sculk_catalysts.insert(pos, state);
    dirty
}

/// **Un pas de tick** des catalyseurs : élague les blocs remplacés et avance
/// les curseurs de chaque catalyseur chargé. Renvoie les chunks modifiés.
pub fn tick_world(world: &mut World) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let mut positions: Vec<Pos> = world.sculk_catalysts.keys().copied().collect();
    // Fusion O(n log n) : `extend` puis `sort`/`dedup` au lieu d'un
    // `Vec::contains` linéaire par entrée du registre.
    positions.extend(block_entity::positions_of(BlockEntityKind::SculkCatalyst));
    positions.sort_unstable();
    positions.dedup();

    for pos in positions {
        if !chunk_loaded(world, pos) {
            // Chunk déchargé : l'état persisté reste intact.
            continue;
        }
        let state = get_state(world, pos);
        if !is_catalyst_block(block_of_state(state)) {
            world.sculk_catalysts.remove(&pos);
            block_entity::forget(pos);
            continue;
        }
        for key in server_tick(world, pos) {
            if !dirty.contains(&key) {
                dirty.push(key);
            }
        }
    }
    dirty
}

impl World {
    /// Draine les sons des catalyseurs (`block.sculk_catalyst.bloom`,
    /// `block.sculk.spread`, poses de pousses sculk).
    pub fn take_sculk_catalyst_effects(&mut self) -> Vec<CatalystEffect> {
        std::mem::take(&mut self.pending_sculk_catalyst_effects)
    }

    /// Draine les particules `SCULK_SOUL` des blooms.
    pub fn take_sculk_catalyst_particles(&mut self) -> Vec<CatalystBloomParticle> {
        std::mem::take(&mut self.pending_sculk_catalyst_particles)
    }

    /// Draine les événements `levelEvent(3006)` du `SculkSpreader`.
    pub fn take_sculk_charge_events(&mut self) -> Vec<SculkChargeEvent> {
        std::mem::take(&mut self.pending_sculk_charge_events)
    }
}

/// Installe un catalyseur neuf (`bloom=false`) et son état (utilisé par les
/// tests et une pose explicite).
pub fn install(world: &mut World, pos: Pos) -> bool {
    let Some(state) = catalyst_state(false) else {
        return false;
    };
    if !world.set_state_world_no_update(pos.0, pos.1, pos.2, state) {
        return false;
    }
    let catalyst = SculkCatalystState::default();
    store_state(pos, &catalyst);
    world.sculk_catalysts.insert(pos, catalyst);
    true
}

/// État d'un catalyseur (lecture seule, cache du monde).
pub fn state_at(world: &World, pos: Pos) -> Option<&SculkCatalystState> {
    world.sculk_catalysts.get(&pos)
}

/// Table position → état (tests/diagnostics).
pub fn states(world: &World) -> &crate::world::world::PosMap<SculkCatalystState> {
    &world.sculk_catalysts
}

/// Oublie l'état d'un catalyseur (bloc cassé/remplacé).
pub fn forget(world: &mut World, pos: Pos) -> bool {
    block_entity::forget(pos);
    world.sculk_catalysts.remove(&pos).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::saves::SavedBlockEntity;
    use crate::world::block::default_state;
    use crate::world::game_event::{self, GameEventContext};
    use crate::world::world::World;

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn test_world() -> World {
        data();
        let mut world = World::with_seed(42);
        world.set_random_tick_speed(0);
        for cx in -1..=2 {
            for cz in -1..=1 {
                world.get_or_create_chunk(cx, cz);
            }
        }
        world
    }

    fn block_default(name: &str) -> u16 {
        let id = crate::minecraft_data::id_by_name(name).expect("bloc inconnu");
        default_state(id)
    }

    fn set_named(world: &mut World, pos: Pos, name: &str) {
        let state = block_default(name);
        world.set_state_world(pos.0, pos.1, pos.2, state);
    }

    fn name_at(world: &World, pos: Pos) -> &'static str {
        block_name(get_state(world, pos))
    }

    fn total_charge(state: &SculkCatalystState) -> i32 {
        state.spreader.cursors.iter().map(|c| c.charge).sum()
    }

    /// État de bloc, registre, persistance JSON et NBT Java du catalyseur.
    #[test]
    fn block_entity_persistence_and_nbt_round_trip() {
        data();
        let catalyst_id = crate::minecraft_data::id_by_name("sculk_catalyst").unwrap();
        assert!(is_catalyst_block(catalyst_id));
        assert!(!is_catalyst_block(crate::minecraft_data::id_by_name("sculk").unwrap()));
        let default = default_state(catalyst_id);
        assert_eq!(property(default, "bloom"), Some("false"), "bloom=false par défaut");
        assert!(!is_bloom(default));
        let bright = catalyst_state(true).expect("état bloom=true");
        assert!(is_bloom(bright));
        assert_eq!(property(bright, "bloom"), Some("true"));

        assert_eq!(
            BlockEntityKind::from_name("sculk_catalyst"),
            Some(BlockEntityKind::SculkCatalyst)
        );
        assert_eq!(BlockEntityKind::SculkCatalyst.name(), "sculk_catalyst");
        assert!(BlockEntityKind::SculkCatalyst.matches_block(catalyst_id));
        assert!(!BlockEntityKind::SculkCatalyst.matches_block(
            crate::minecraft_data::id_by_name("sculk").unwrap()
        ));
        assert!(BlockEntityKind::SculkCatalyst.has_server_tick());

        let pos = (40, 100, 5);
        let mut world = test_world();
        assert!(install(&mut world, pos));
        assert_eq!(
            block_entity::kind_at(pos),
            Some(BlockEntityKind::SculkCatalyst)
        );
        assert_eq!(block_entity::get(pos).unwrap().slots().len(), 0);

        let mut state = SculkCatalystState::default();
        state.spreader.add_cursors((41, 101, 7), 1200);
        assert_eq!(state.spreader.cursors.len(), 2);
        state.spreader.cursors[0].update_delay = 2;
        state.spreader.cursors[0].decay_delay = 0;
        state.spreader.cursors[0].facings = Some(vec![Dir::Down, Dir::East]);

        let be = BlockEntity::SculkCatalyst(state.clone());
        let saved = be.to_saved((41, 101, 7));
        assert_eq!(saved.kind, "sculk_catalyst");
        assert!(saved.slots.is_empty());
        let json = serde_json::to_string(&saved).unwrap();
        let back: SavedBlockEntity = serde_json::from_str(&json).unwrap();
        let (saved_pos, restored) = block_entity::from_saved(&back).expect("relu");
        assert_eq!(saved_pos, (41, 101, 7));
        assert_eq!(restored, be, "cursés/persistance JSON identiques");

        // NBT Java : `cursors` en liste de compounds, `pos` en IntArray et
        // ordonnée Java = moteur - 64.
        let mut tag = Tag::Compound(vec![(
            "id".to_string(),
            Tag::String("minecraft:sculk_catalyst".to_string()),
        )]);
        state.save_nbt(&mut tag, -64);
        let items = tag.get(KEY_CURSORS).and_then(|t| t.as_list()).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(
            items[0].get("pos"),
            Some(&Tag::IntArray(vec![41, 101 - 64, 7]))
        );
        assert_eq!(
            items[0].get("facings").and_then(|t| t.as_list()).map(|l| l.len()),
            Some(2)
        );
        let mut loaded = SculkCatalystState::default();
        loaded.load_nbt(&tag, -64);
        assert_eq!(loaded.spreader.cursors, state.spreader.cursors);

        // Cursseurs invalides / hors bornes : bornés par le codec.
        let bad = Tag::Compound(vec![(
            KEY_CURSORS.to_string(),
            Tag::List {
                elem_type: 10,
                items: vec![
                    Tag::Compound(vec![
                        ("pos".to_string(), Tag::IntArray(vec![1, 2, 3])),
                        ("charge".to_string(), Tag::Int(5000)),
                        ("decay_delay".to_string(), Tag::Int(9)),
                        ("update_delay".to_string(), Tag::Int(-4)),
                    ]),
                    Tag::Compound(vec![("charge".to_string(), Tag::Int(10))]),
                ],
            },
        )]);
        let mut limited = SculkCatalystState::default();
        limited.load_nbt(&bad, -64);
        assert_eq!(limited.spreader.cursors.len(), 1, "entrée sans pos ignorée");
        let c = &limited.spreader.cursors[0];
        assert_eq!(c.pos, (1, 2 + 64, 3));
        assert_eq!(c.charge, MAX_CHARGE);
        assert_eq!(c.decay_delay, 1);
        assert_eq!(c.update_delay, 0);
        assert!(c.facings.is_none());

        forget(&mut world, pos);
    }

    /// `addCursors` découpe en blocs de 1000 et plafonne à 32 curseurs ;
    /// `mergeWith` additionne charge et délai minimal.
    #[test]
    fn spreader_cursor_limits_and_merge() {
        let mut spreader = SculkSpreader::create_level_spreader();
        spreader.add_cursors((1, 2, 3), 2500);
        let charges: Vec<i32> = spreader.cursors.iter().map(|c| c.charge).collect();
        assert_eq!(charges, vec![1000, 1000, 500]);
        for _ in 0..40 {
            spreader.add_cursors((4, 5, 6), 10);
        }
        assert_eq!(spreader.cursors.len(), MAX_CURSORS, "32 curseurs maximum");

        let mut a = ChargeCursor::new((1, 2, 3), 300);
        a.update_delay = 3;
        let mut b = ChargeCursor::new((1, 2, 3), 50);
        b.update_delay = 1;
        a.merge_with(&mut b);
        assert_eq!(a.charge, 350);
        assert_eq!(a.update_delay, 1);
        assert_eq!(b.charge, 0);
    }

    /// `ENTITY_DIE` dans le rayon 8 : le catalyseur consomme l'XP, crée un
    /// curseur, passe `bloom=true` (avec son/particules) puis revient à
    /// `bloom=false` après les 8 ticks planifiés.
    #[test]
    fn entity_die_blooms_and_consumes_experience_then_resets() {
        let mut world = test_world();
        let pos = (41, 100, 5);
        assert!(install(&mut world, pos));
        // Source à (43.5, 100.0, 5.5) : centre catalyseur (40.5, 100.5, 5.5),
        // distance 3 ; position du curseur = floor((43.5, 100.5, 5.5)).
        let source = [43.5, 100.0, 5.5];
        let entity = GameEventEntity::living(Some("cow"), false, true, 15);
        let outcome = game_event::emit_detailed(
            &mut world,
            GameEvent::EntityDie,
            source,
            GameEventContext::default().with_entity(entity),
        );
        assert_eq!(outcome.accepted, 1);
        assert!(outcome.experience_consumed, "XP consommée par le catalyseur");
        let state = get_state(&world, pos);
        assert!(is_bloom(state), "bloom=true après l'événement");
        let effects = world.take_sculk_catalyst_effects();
        let bloom = effects
            .iter()
            .find(|e| e.sound == SOUND_BLOOM)
            .expect("son de bloom");
        assert_eq!(bloom.pos, pos);
        assert_eq!(bloom.volume, 2.0);
        assert!((0.6..=1.0).contains(&bloom.pitch));
        let particles = world.take_sculk_catalyst_particles();
        assert_eq!(particles.len(), 2, "2 particules SCULK_SOUL");
        assert_eq!(particles[0].pos, [41.5, 101.15, 5.5]);
        assert!(world.take_sculk_catalyst_effects().is_empty(), "drainé");
        assert!(world.take_sculk_catalyst_particles().is_empty(), "drainé");

        let stored = block_entity::get(pos).expect("block entity");
        let BlockEntity::SculkCatalyst(st) = stored else {
            panic!("block entity catalyseur attendu");
        };
        assert_eq!(st.spreader.cursors.len(), 1);
        assert_eq!(st.spreader.cursors[0].charge, 15);
        assert_eq!(st.spreader.cursors[0].pos, (43, 100, 5));

        // Tick planifié `SculkCatalystBlock.tick` : 8 ticks.
        for _ in 0..7 {
            world.tick();
        }
        assert!(is_bloom(get_state(&world, pos)), "encore en bloom à 7 ticks");
        world.tick();
        assert!(
            !is_bloom(get_state(&world, pos)),
            "bloom=false après 8 ticks"
        );
        // Un tick planifié sur un catalyseur déjà éteint ne change rien.
        assert!(scheduled_tick(&mut world, pos).is_empty());
        forget(&mut world, pos);
    }

    #[test]
    fn entity_die_outside_radius_non_living_and_already_consumed() {
        let mut world = test_world();
        let pos = (42, 100, 5);
        assert!(install(&mut world, pos));
        let entity = GameEventEntity::living(Some("zombie"), false, true, 20);

        // Hors rayon : centre catalyseur (42.5, 100.5, 5.5), source à 8.5.
        let outside = [42.5, 100.5, 14.0];
        let outcome = game_event::emit_detailed(
            &mut world,
            GameEvent::EntityDie,
            outside,
            GameEventContext::default().with_entity(entity),
        );
        assert_eq!(outcome.accepted, 0);
        assert!(!outcome.experience_consumed);
        assert!(!is_bloom(get_state(&world, pos)));
        assert!(ensure_state(&mut world, pos).spreader.cursors.is_empty());

        // Limite exacte incluse : 8 blocs du centre.
        let edge = [50.5, 100.5, 5.5];
        let outcome = game_event::emit_detailed(
            &mut world,
            GameEvent::EntityDie,
            edge,
            GameEventContext::default().with_entity(entity),
        );
        assert_eq!(outcome.accepted, 1, "distance 8 incluse");
        assert!(outcome.experience_consumed);
        assert!(is_bloom(get_state(&world, pos)));
        // Reset manuel pour les scénarios suivants.
        let off = catalyst_state(false).unwrap();
        world.set_state_world(pos.0, pos.1, pos.2, off);
        let state = ensure_state(&mut world, pos);
        state.spreader.clear();
        let snapshot = state.clone();
        store_state(pos, &snapshot);

        // Entité non vivante (`is_living=false`) : ignorée.
        let dead_orb = GameEventEntity {
            kind: Some("experience_orb"),
            is_living: false,
            is_player: false,
            should_drop_experience: true,
            experience_reward: 99,
            was_experience_consumed: false,
        };
        let outcome = game_event::emit_detailed(
            &mut world,
            GameEvent::EntityDie,
            [43.5, 100.5, 5.5],
            GameEventContext::default().with_entity(dead_orb),
        );
        assert_eq!(outcome.accepted, 0);
        assert!(!outcome.experience_consumed);
        assert!(!is_bloom(get_state(&world, pos)));

        // Contexte sans entité source : ignoré.
        let outcome = game_event::emit_detailed(
            &mut world,
            GameEvent::EntityDie,
            [43.5, 100.5, 5.5],
            GameEventContext::default(),
        );
        assert_eq!(outcome.accepted, 0);
        assert!(!outcome.experience_consumed);

        // Événement autre que `ENTITY_DIE` : aucun effet catalyseur.
        let outcome = game_event::emit_detailed(
            &mut world,
            GameEvent::EntityDamage,
            [43.5, 100.5, 5.5],
            GameEventContext::default().with_entity(entity),
        );
        assert!(!outcome.experience_consumed);
        assert!(!is_bloom(get_state(&world, pos)));
        assert!(state_at(&world, pos).unwrap().spreader.cursors.is_empty());

        // Expérience déjà consommée : accepté (true Vanilla) mais ni bloom ni
        // nouveau curseur.
        let mut consumed = entity;
        consumed.was_experience_consumed = true;
        let outcome = game_event::emit_detailed(
            &mut world,
            GameEvent::EntityDie,
            [43.5, 100.5, 5.5],
            GameEventContext::default().with_entity(consumed),
        );
        assert_eq!(outcome.accepted, 1);
        assert!(!outcome.experience_consumed, "déjà consommée avant l'émission");
        assert!(!is_bloom(get_state(&world, pos)));
        assert!(state_at(&world, pos).unwrap().spreader.cursors.is_empty());
        forget(&mut world, pos);
    }

    /// Deux catalyseurs à portée : le plus proche consomme l'XP et bloom, le
    /// second voit `wasExperienceConsumed` et ne fait rien.
    #[test]
    fn nearest_catalyst_consumes_alone() {
        let mut world = test_world();
        let far = (43, 100, 5);
        let near = (46, 100, 5);
        assert!(install(&mut world, far));
        assert!(install(&mut world, near));
        // Source (45.5, 100.5, 5.5) : distance 1 au catalyseur `near`
        // (centre 46.5) et 2 au `far` (centre 43.5).
        let entity = GameEventEntity::living(Some("pig"), false, true, 12);
        let outcome = game_event::emit_detailed(
            &mut world,
            GameEvent::EntityDie,
            [45.5, 100.5, 5.5],
            GameEventContext::default().with_entity(entity),
        );
        assert_eq!(outcome.accepted, 2, "les deux auditeurs répondent");
        assert!(outcome.experience_consumed);
        assert!(is_bloom(get_state(&world, near)));
        assert!(!is_bloom(get_state(&world, far)));
        assert_eq!(total_charge(state_at(&world, near).unwrap()), 12);
        assert_eq!(total_charge(state_at(&world, far).unwrap()), 0);
        forget(&mut world, near);
        forget(&mut world, far);
    }

    /// Le joueur est une `LivingEntity` : le catalyseur le traite comme un
    /// mob (consommation + bloom).
    #[test]
    fn player_die_counts_as_living_entity() {
        let mut world = test_world();
        let pos = (40, 101, 5);
        assert!(install(&mut world, pos));
        let player = GameEventEntity::living(Some("player"), true, true, 70);
        let outcome = game_event::emit_detailed(
            &mut world,
            GameEvent::EntityDie,
            [43.5, 100.5, 5.5],
            GameEventContext::default().with_entity(player),
        );
        assert_eq!(outcome.accepted, 1);
        assert!(outcome.experience_consumed);
        assert!(is_bloom(get_state(&world, pos)));
        assert_eq!(total_charge(state_at(&world, pos).unwrap()), 70);
        forget(&mut world, pos);
    }

    /// Tags `sculk_replaceable` et conversion d'un voisin par une veine :
    /// terre/herbe/pierre → sculk ; bois/eau/air ne deviennent jamais `sculk`.
    #[test]
    fn vein_conversion_follows_sculk_replaceable_tag() {
        let mut world = test_world();
        let vein_id = crate::minecraft_data::id_by_name("sculk_vein").unwrap();
        let vein_pos = (40, 100, 5);
        let neighbor = (40, 99, 5);
        let vein_state =
            state_with(vein_id, &[("down", "true")]).expect("veine down=true");
        let spreader = SculkSpreader::create_level_spreader();
        let cfg = spreader.config();

        for (material, expected) in [
            ("dirt", true),
            ("grass_block", true),
            ("stone", true),
            ("oak_log", false),
            ("water", false),
            ("air", false),
        ] {
            world.set_state_world(vein_pos.0, vein_pos.1, vein_pos.2, vein_state);
            set_named(&mut world, neighbor, material);
            world.random_tick_rng = 0x1234_5678;
            let mut dirty = Vec::new();
            let converted =
                vein_attempt_place_sculk(&mut world, &mut dirty, vein_pos, &cfg);
            assert_eq!(converted, expected, "matériau {material}");
            if expected {
                assert_eq!(name_at(&world, neighbor), "sculk");
                assert!(!dirty.is_empty(), "chunk marqué modifié");
            } else {
                assert_ne!(name_at(&world, neighbor), "sculk");
            }
        }

        // Substrat : une veine n'a accès à un substrat que si un voisin de
        // face appartient au tag `sculk_replaceable`.
        set_named(&mut world, neighbor, "dirt");
        assert!(has_substrate_access(&world, vein_state, vein_pos));
        set_named(&mut world, neighbor, "oak_log");
        assert!(!has_substrate_access(&world, vein_state, vein_pos));
    }

    /// Aides `MultifaceBlock`/`SculkVeinBlock` : pose d'une face attachée,
    /// refus sans support ou face déjà présente, waterlogging, décharge d'une
    /// veine adjacente à du sculk (air ou eau si waterloggée).
    #[test]
    fn vein_placement_and_discharge_helpers() {
        let mut world = test_world();
        let pos = (40, 100, 5);
        let below = (40, 99, 5);
        set_named(&mut world, pos, "air");
        set_named(&mut world, below, "stone");
        let air = block_default("air");
        let placed =
            vein_get_state_for_placement(&world, air, pos, Dir::Down).expect("veine posable");
        assert_eq!(property(placed, "down"), Some("true"));
        assert_eq!(property(placed, "waterlogged"), Some("false"));
        // Face déjà présente : refus.
        assert!(vein_get_state_for_placement(&world, placed, pos, Dir::Down).is_none());
        // Support absent (voisin vide) : refus.
        set_named(&mut world, below, "air");
        assert!(vein_get_state_for_placement(&world, air, pos, Dir::Down).is_none());
        // Eau source : veine waterlogged.
        set_named(&mut world, below, "stone");
        set_named(&mut world, pos, "water");
        let water = get_state(&world, pos);
        let wet = vein_get_state_for_placement(&world, water, pos, Dir::Down).unwrap();
        assert_eq!(property(wet, "waterlogged"), Some("true"));
        assert_eq!(property(wet, "down"), Some("true"));

        // `onDischarged` : la face tournée vers un sculk tombe ; sans face
        // restante la veine devient air (ou eau si waterlogged).
        set_named(&mut world, below, "sculk");
        let mut dirty = Vec::new();
        set_state_world_raw(&mut world, pos, placed);
        vein_on_discharged(&mut world, &mut dirty, placed, pos);
        assert_eq!(name_at(&world, pos), "air");
        let wet_down = state_with(
            crate::minecraft_data::id_by_name("sculk_vein").unwrap(),
            &[("down", "true"), ("waterlogged", "true")],
        )
        .unwrap();
        set_state_world_raw(&mut world, pos, wet_down);
        let mut dirty = Vec::new();
        vein_on_discharged(&mut world, &mut dirty, wet_down, pos);
        assert_eq!(name_at(&world, pos), "water");
    }

    fn set_state_world_raw(world: &mut World, pos: Pos, state: u16) {
        world.set_state_world(pos.0, pos.1, pos.2, state);
    }

    /// `SculkBlock` : pousse de capteur/hurleur au-dessus, plafond de deux
    /// pousses dans le cube 9×3×9, et refus si le dessus n'est ni air ni eau.
    #[test]
    fn growth_placement_rules() {
        let mut world = test_world();
        let pos = (40, 100, 5);
        set_named(&mut world, pos, "sculk");
        set_named(&mut world, (40, 101, 5), "air");
        assert!(can_place_growth(&world, pos));
        set_named(&mut world, (40, 101, 5), "oak_log");
        assert!(!can_place_growth(&world, pos));
        set_named(&mut world, (40, 101, 5), "water");
        assert!(can_place_growth(&world, pos), "eau autorisée pour la pousse");

        // Deux capteurs/hurleurs tolérés, un troisième refuse la pousse.
        set_named(&mut world, (42, 101, 5), "sculk_sensor");
        assert!(can_place_growth(&world, pos));
        set_named(&mut world, (43, 101, 5), "sculk_shrieker");
        assert!(can_place_growth(&world, pos));
        set_named(&mut world, (44, 101, 5), "sculk_sensor");
        assert!(!can_place_growth(&world, pos), "plus de deux pousses");

        // Tirage de pousse : toujours capteur ou hurleur, waterlogged dans
        // l'eau, `can_summon=false` hors worldgen.
        for seed in 1..=64u32 {
            world.random_tick_rng = seed | 1;
            let state = random_growth_state(&mut world, (40, 101, 5), false);
            let name = block_name(state);
            assert!(matches!(name, "sculk_sensor" | "sculk_shrieker"), "{name}");
            if name == "sculk_shrieker" {
                assert_eq!(property(state, "can_summon"), Some("false"));
            }
            assert_eq!(
                property(state, "waterlogged"),
                Some("true"),
                "pousse dans l'eau waterloggée"
            );
        }
    }

    /// Propagation complète : un curseur sur une veine/terre se propage en
    /// `sculk`/veines selon le tag, sans jamais convertir air/eau/bois en
    /// `sculk`, avec charge décroissante et arrêt.
    #[test]
    fn spreader_converts_region_and_stops() {
        let mut world = test_world();
        // Sol remplaçable dans la région x 36..=44, z 1..=9 (chunk 2,0).
        for x in 36..=44 {
            for z in 1..=9 {
                set_named(&mut world, (x, 99, z), "dirt");
                set_named(&mut world, (x, 100, z), "air");
                set_named(&mut world, (x, 101, z), "air");
            }
        }
        // Non remplaçables : bois, eau, air.
        set_named(&mut world, (42, 99, 5), "oak_log");
        set_named(&mut world, (43, 100, 5), "water");
        set_named(&mut world, (44, 100, 5), "air");

        // Catalyseur à 5 blocs du curseur (hors `noGrowthRadius` = 4).
        let catalyst = (40, 105, 5);
        assert!(install(&mut world, catalyst));
        // Mort au-dessus du sol : curseur à (40, 100, 5) dans l'air.
        let entity = GameEventEntity::living(Some("cow"), false, true, 80);
        let outcome = game_event::emit_detailed(
            &mut world,
            GameEvent::EntityDie,
            [40.5, 100.0, 5.5],
            GameEventContext::default().with_entity(entity),
        );
        assert!(outcome.experience_consumed);
        assert_eq!(total_charge(state_at(&world, catalyst).unwrap()), 80);

        let mut previous = total_charge(state_at(&world, catalyst).unwrap());
        let mut became_sculk = false;
        for _ in 0..1200 {
            world.tick();
            let charge = state_at(&world, catalyst)
                .map(total_charge)
                .unwrap_or(0);
            assert!(charge <= previous, "la charge ne réaugmente jamais");
            previous = charge;
            if (36..=44).any(|x| {
                (1..=9).any(|z| name_at(&world, (x, 99, z)) == "sculk")
            }) {
                became_sculk = true;
            }
            if charge == 0 {
                break;
            }
        }
        assert!(became_sculk, "au moins un bloc remplaçable converti en sculk");
        assert_eq!(previous, 0, "les curseurs s'éteignent");
        assert_eq!(name_at(&world, (42, 99, 5)), "oak_log", "bois intact");
        assert_ne!(name_at(&world, (43, 100, 5)), "sculk", "eau pas en sculk");
        assert_ne!(name_at(&world, (44, 100, 5)), "sculk", "air pas en sculk");
        // Aucun sculk hors de la région proche.
        for x in 32..=47 {
            for z in 0..=15 {
                let state = get_state(&world, (x, 99, z));
                if block_name(state) == "sculk" {
                    assert!((36..=44).contains(&x) && (1..=9).contains(&z));
                }
            }
        }
        // Curseurs éteints : des ticks supplémentaires ne changent plus rien.
        let snapshot: Vec<u16> = (36..=44)
            .flat_map(|x| (1..=9).map(move |z| (x, z)))
            .flat_map(|(x, z)| [get_state(&world, (x, 99, z)), get_state(&world, (x, 100, z))])
            .collect();
        for _ in 0..20 {
            world.tick();
        }
        let after: Vec<u16> = (36..=44)
            .flat_map(|x| (1..=9).map(move |z| (x, z)))
            .flat_map(|(x, z)| [get_state(&world, (x, 99, z)), get_state(&world, (x, 100, z))])
            .collect();
        assert_eq!(snapshot, after, "idempotent une fois les curseurs éteints");
        forget(&mut world, catalyst);
    }

    /// Déterminisme : deux mondes identiques (même graine, même entrée)
    /// produisent exactement les mêmes blocs et le même état de catalyseur.
    #[test]
    fn spreader_is_deterministic() {
        fn run() -> (Vec<u16>, Vec<(Pos, i32, i32, i32, Option<Vec<Dir>>)>) {
            let mut world = test_world();
            for x in 36..=44 {
                for z in 1..=9 {
                    set_named(&mut world, (x, 99, z), "dirt");
                    set_named(&mut world, (x, 100, z), "air");
                }
            }
            let catalyst = (40, 106, 5);
            assert!(install(&mut world, catalyst));
            let entity = GameEventEntity::living(Some("cow"), false, true, 80);
            game_event::emit_detailed(
                &mut world,
                GameEvent::EntityDie,
                [40.5, 100.0, 5.5],
                GameEventContext::default().with_entity(entity),
            );
            for _ in 0..60 {
                world.tick();
            }
            let mut states = Vec::new();
            for x in 36..=44 {
                for z in 1..=9 {
                    states.push(get_state(&world, (x, 99, z)));
                    states.push(get_state(&world, (x, 100, z)));
                }
            }
            let cursors = state_at(&world, catalyst)
                .map(|s| {
                    s.spreader
                        .cursors
                        .iter()
                        .map(|c| (c.pos, c.charge, c.update_delay, c.decay_delay, c.facings.clone()))
                        .collect()
                })
                .unwrap_or_default();
            forget(&mut world, catalyst);
            (states, cursors)
        }
        assert_eq!(run(), run());
    }

    /// Courbe de décroissance : une charge seule finit toujours par s'arrêter,
    /// sans boucle ni croissance illimitée.
    #[test]
    fn spreader_charge_decays_to_zero() {
        let mut world = test_world();
        let catalyst = (40, 110, 5);
        // Le curseur est hors du rayon sans pousse (4) du catalyseur : le
        // dessus en air permet la pousse d'un capteur/hurleur qui consomme
        // `growthSpawnCost` (10), ou la pénalité de distance.
        set_named(&mut world, (40, 99, 5), "stone");
        set_named(&mut world, (40, 100, 5), "sculk");
        let mut spreader = SculkSpreader::create_level_spreader();
        spreader.add_cursors((40, 100, 5), 25);
        let mut last = 25;
        let mut steps = 0;
        while !spreader.cursors.is_empty() && steps < 5000 {
            spreader.update_cursors(&mut world, catalyst, true);
            let charge: i32 = spreader.cursors.iter().map(|c| c.charge).sum();
            assert!(charge <= last, "charge strictement décroissante ou stable");
            last = charge;
            steps += 1;
        }
        assert!(spreader.cursors.is_empty(), "curseur éteint après {steps} pas");
        assert!(steps < 5000, "arrêt borné");
    }

    /// Non-régression : capteurs et hurleurs sculk reçoivent toujours
    /// `ENTITY_DIE` (fréquence 15) en même temps que le catalyseur ; un autre
    /// événement de vibration n'active pas le catalyseur.
    #[test]
    fn sensor_and_shrieker_still_receive_events_with_catalyst() {
        let mut world = test_world();
        let catalyst = (40, 102, 5);
        let sensor = (43, 102, 5);
        let shrieker = (40, 102, 9);
        assert!(install(&mut world, catalyst));
        assert!(crate::world::block_entity::sculk_sensor::install(
            &mut world, sensor
        ));
        assert!(crate::world::block_entity::sculk_shrieker::install(
            &mut world, shrieker, true
        ));

        // `ENTITY_DIE` : catalyseur + capteur + hurleur.
        let entity = GameEventEntity::living(Some("cow"), false, true, 10);
        let outcome = game_event::emit_detailed(
            &mut world,
            GameEvent::EntityDie,
            [40.5, 102.0, 5.5],
            GameEventContext::default().with_entity(entity),
        );
        assert_eq!(outcome.accepted, 3, "capteur, hurleur et catalyseur");
        assert!(outcome.experience_consumed);
        assert!(is_bloom(get_state(&world, catalyst)));
        assert!(world.sculk_sensors[&sensor]
            .selector
            .candidate()
            .is_some());
        assert!(world.sculk_shriekers[&shrieker]
            .selector
            .candidate()
            .is_some());

        // Extinction manuelle du catalyseur, puis `STEP` : le capteur reçoit,
        // le catalyseur ne bloom pas.
        world.set_state_world(
            catalyst.0,
            catalyst.1,
            catalyst.2,
            catalyst_state(false).unwrap(),
        );
        let accepted = game_event::emit(
            &mut world,
            GameEvent::Step,
            [40.5, 102.0, 5.5],
            GameEventContext::default(),
        );
        assert!(accepted >= 2, "capteur et hurleur écoutent toute vibration");
        assert!(!is_bloom(get_state(&world, catalyst)));
        // Les ticks continuent d'animer capteur/hurleur sans panic.
        for _ in 0..5 {
            world.tick();
        }
        forget(&mut world, catalyst);
        crate::world::block_entity::sculk_sensor::forget(&mut world, sensor);
        crate::world::block_entity::sculk_shrieker::forget(&mut world, shrieker);
    }

    /// `SculkSpreader.updateCursors` émet `levelEvent(3006)` :
    /// pop (valeur 0, `full_block` lu sur le bloc) à charge éteinte, et
    /// charge `(i << 6) | pack(facings)` pour un curseur survivant.
    #[test]
    fn level_event_3006_emis_par_le_spreader() {
        let mut world = test_world();
        let catalyst = (40, 100, 5);
        // Curseur éteint sur pierre pleine : valeur 0, full_block = true.
        set_named(&mut world, (40, 101, 5), "stone");
        let mut spreader = SculkSpreader::create_level_spreader();
        spreader.cursors.push(ChargeCursor {
            pos: (40, 101, 5),
            charge: 1,
            update_delay: 0,
            decay_delay: 0,
            facings: None,
        });
        spreader.update_cursors(&mut world, catalyst, true);
        let events = world.take_sculk_charge_events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].pos, (40, 101, 5));
        assert_eq!(events[0].value, 0);
        assert!(events[0].full_block, "pierre = forme de collision pleine");

        // Curseur survivant sur une veine : événement (i << 6) | facings.
        let vein = crate::minecraft_data::id_by_name("sculk_vein").unwrap();
        let vein_state = crate::world::block::state_with(
            vein,
            &[
                ("down", "true"),
                ("east", "true"),
                ("north", "false"),
                ("south", "false"),
                ("west", "false"),
                ("up", "false"),
            ],
        )
        .unwrap();
        let vpos = (41, 101, 5);
        world.set_state_world_no_update(vpos.0, vpos.1, vpos.2, vein_state);
        set_named(&mut world, (41, 100, 5), "stone");
        let mut spreader = SculkSpreader::create_level_spreader();
        spreader.cursors.push(ChargeCursor {
            pos: vpos,
            charge: 120,
            update_delay: 0,
            decay_delay: 5,
            facings: Some(vec![Dir::Down, Dir::East]),
        });
        spreader.update_cursors(&mut world, catalyst, true);
        let events = world.take_sculk_charge_events();
        let ev = events
            .iter()
            .find(|e| e.value > 0)
            .unwrap_or_else(|| panic!("événement 3006 de charge attendu : {events:?}"));
        let k = ev.value >> 6;
        assert!(k >= 1, "k > 0 pour une charge survivante : {}", ev.value);
        let expected_i = ((1.0 + 120.0f64).ln() / 2.3f64) as i32 + 1;
        assert!(k <= expected_i, "k = {k} ≤ i = {expected_i}");
        // `pack(facings)` occupe les 6 bits bas (masque de faces non vide).
        assert!(ev.value & 63 != 0, "facings packés : {}", ev.value & 63);
        assert!(!ev.full_block);
    }
}
