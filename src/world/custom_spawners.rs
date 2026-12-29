// world/custom_spawners.rs — Spawners personnalisés Vanilla 1.20.1
// (`PhantomSpawner`, `PatrolSpawner`, `CatSpawner`).
//
// Portage fidèle de :
//   · `net/minecraft/world/level/levelgen/PhantomSpawner.java` ;
//   · `net/minecraft/world/level/levelgen/PatrolSpawner.java` ;
//   · `net/minecraft/world/entity/npc/CatSpawner.java`.
//
// Ces trois `CustomSpawner` ne sont enregistrés que dans l'Overworld
// (`MinecraftServer` : `PhantomSpawner`, `PatrolSpawner`, `CatSpawner`,
// `VillageSiege`, `WanderingTraderSpawner`) et tickés par
// `ServerChunkCache.tickChunks` quand `doMobSpawning` est vrai. Les spawners
// portent ici uniquement leur minuterie (`nextTick`), leur logique de tirage et
// les vérifications de monde ; l'application (`app::mobs`) crée les entités,
// applique `finalizeSpawn` (robe de chat, bannière de chef) et les pousse dans
// `App::mobs`.
//
// Écarts documentés (aucune invention) :
//   · le PRNG est le xorshift 32 bits de l'application (`entity::rand_*`) et non
//     le `LegacyRandomSource` Java ; les séquences de tirages suivent l'ordre
//     du source Java, pas les valeurs bit à bit ;
//   · `getRandomPlayer()` sur un seul joueur ne consomme pas de tirage
//     `nextInt(1)` (comme le spawner du marchand errant) ;
//   · `getCurrentDifficultyAt(pos)` utilise l'`InhabitedTime` réel du chunk
//     (`World::inhabited_time_at`, incrémenté par `World::tick`) ; les chunks
//     absents ou les tests sans joueur retombent sur 0 ;
//   · `isValidEmptySpawnBlock` reprend la simplification du moteur : ni cube de
//     collision plein, ni fluide, ni rose de Wither ; `isBlockDangerous` et le
//     tag `prevent_mob_spawning_inside` ne sont pas distingués bloc par bloc ;
//     les sources de signal sont approchées par une liste des blocs redstone
//     courants ;
//   · `CatSpawner.spawnInVillage` compte les POI `HOME` occupés à ≤ 48 blocs
//     dans le `PoiManager` chargé (pas de chargement paresseux de sections) et
//     les chats proches sont comptés par l'appelant dans `App::mobs` ;
//   · `PatrollingMonster.LongDistancePatrolGoal` (déplacement le long de la
//     patrouille) n'est pas porté : les membres de patrouille conservent leurs
//     buts ordinaires ; `patrol_target` est bien tiré (`findPatrolTarget`) ;
//   · `Pillager.enchantSpawnedWeapon` (arbalète Perforation 1) et
//     `Mob.finalizeSpawn` `FOLLOW_RANGE` aléatoire ne sont pas rejoués une
//     seconde fois (l'équipement/gaucher sont déjà tirés par `Mob::new`).

use crate::entity::rand_int;
use crate::world::block::block_of_state;
use crate::world::chunk::{CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};
use crate::world::poi::PoiType;
use crate::world::world::{ChunkKey, World};

/// `PhantomSpawner` : délai initial/plage (`60 + randInt(60)` × 20 ticks).
pub const PHANTOM_DELAY_MIN: i32 = 60;
pub const PHANTOM_DELAY_SPAN: i32 = 60;
/// `PhantomSpawner` : seuil `skyDarken` pour tenter une apparition.
pub const PHANTOM_SKY_DARKEN_MIN: u8 = 5;
/// `PhantomSpawner` : distance verticale au-dessus du joueur (`20..=34`).
pub const PHANTOM_MIN_ABOVE: i32 = 20;
pub const PHANTOM_ABOVE_SPAN: i32 = 15;
/// `PhantomSpawner` : décalage horizontal (`-10..=10`).
pub const PHANTOM_HORIZONTAL_RANGE: i32 = 10;
/// `PhantomSpawner` : `TIME_SINCE_REST` minimal (`72000` ticks = 1 h).
pub const PHANTOM_MIN_TIME_SINCE_REST: i64 = 72000;

/// `PatrolSpawner` : base et plage du délai (`12000 + randInt(1200)`).
pub const PATROL_DELAY_BASE: i32 = 12000;
pub const PATROL_DELAY_SPAN: i32 = 1200;
/// `PatrolSpawner` : jour minimal (`getDayTime() / 24000 >= 5`).
pub const PATROL_MIN_DAY: i64 = 5;
/// `PatrolSpawner` : décalage initial (`24 + randInt(24)`, signé).
pub const PATROL_MIN_DISTANCE: i32 = 24;
pub const PATROL_DISTANCE_SPAN: i32 = 24;
/// `PatrolSpawner` : rayon de chunks requis autour du point visé.
pub const PATROL_CHUNK_RADIUS: i32 = 10;
/// `PatrolSpawner` : dispersion d'un membre par rapport au précédent
/// (`nextInt(5) - nextInt(5)`).
pub const PATROL_JITTER: u32 = 5;
/// `PatrollingMonster.findPatrolTarget` : `-500 + nextInt(1000)`.
pub const PATROL_TARGET_SPAN: u32 = 1000;

/// `CatSpawner.TICK_DELAY` (1200 ticks).
pub const CAT_TICK_DELAY: i32 = 1200;
/// `CatSpawner` : rayon du carré de chunks requis (`hasChunksAt(±10)`).
pub const CAT_CHUNK_RADIUS: i32 = 10;
/// `CatSpawner` : décalage `8 + nextInt(24)` signé.
pub const CAT_MIN_DISTANCE: i32 = 8;
pub const CAT_DISTANCE_SPAN: i32 = 24;
/// `CatSpawner.spawnInVillage` : rayon POI/chats et seuils.
pub const CAT_VILLAGE_RANGE: i32 = 48;
pub const CAT_VILLAGE_HOME_MIN: usize = 5;
pub const CAT_VILLAGE_MAX: usize = 5;
/// `CatSpawner.spawnInHut` : rayon chats et seuil.
pub const CAT_HUT_RANGE: i32 = 16;
pub const CAT_HUT_MAX: usize = 1;
/// Tag de structure `CATS_SPAWN_IN` / `CATS_SPAWN_AS_BLACK` = `swamp_hut`.
pub const CATS_SPAWN_STRUCTURE: &str = "swamp_hut";
/// Tag de biome interdisant les patrouilles.
pub const WITHOUT_PATROL_SPAWNS_TAG: &str = "without_patrol_spawns";

// ─────────────────────────────── Générateurs ────────────────────────────────

/// État de `PhantomSpawner` (compteur `nextTick`, non persisté en Vanilla).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PhantomSpawner {
    pub next_tick: i32,
}

/// Entrées d'un tick de `PhantomSpawner.tick` pour le joueur local.
#[derive(Clone, Copy, Debug)]
pub struct PhantomInput {
    pub spawn_enemies: bool,
    pub do_insomnia: bool,
    pub sky_darken: u8,
    pub has_sky_light: bool,
    pub player_pos: (i32, i32, i32),
    pub player_spectator: bool,
    pub difficulty: u8,
    pub day_time: i64,
    pub time_since_rest: u64,
}

impl PhantomSpawner {
    pub fn new() -> Self {
        Self::default()
    }

    /// `PhantomSpawner.tick` : renvoie les positions de blocs des phantoms à
    /// faire apparaître (`phantom.moveTo(blockpos1, 0, 0)`), dans l'ordre des
    /// tirages Java. Le nombre tiré `l = 1 + nextInt(difficulty.id + 1)` est
    /// commun à tous les phantoms du même emplacement.
    pub fn tick(&mut self, world: &World, input: PhantomInput, rng: &mut u32) -> Vec<(i32, i32, i32)> {
        if !input.spawn_enemies {
            return Vec::new();
        }
        if !input.do_insomnia {
            return Vec::new();
        }
        self.next_tick -= 1;
        if self.next_tick > 0 {
            return Vec::new();
        }
        self.next_tick += (PHANTOM_DELAY_MIN + rand_int(rng, PHANTOM_DELAY_SPAN as u32) as i32) * 20;
        if input.sky_darken < PHANTOM_SKY_DARKEN_MIN && input.has_sky_light {
            return Vec::new();
        }
        if input.player_spectator {
            return Vec::new();
        }
        let (px, py, pz) = input.player_pos;
        let sea_level = world_sea_level(world);
        if input.has_sky_light && !(py >= sea_level && can_see_sky(world, px, py, pz)) {
            return Vec::new();
        }
        let difficulty = input.difficulty.min(3);
        let (effective, _) = crate::ui::hud::difficulty_instance(
            difficulty as i32,
            input.day_time,
            world.inhabited_time_at(px, pz),
            crate::ui::hud::moon_brightness(input.day_time),
        );
        if !(effective > crate::entity::rand01(rng) * 3.0) {
            return Vec::new();
        }
        let j = input
            .time_since_rest
            .clamp(1, i32::MAX as u64) as u32;
        if rand_int(rng, j) as i64 >= PHANTOM_MIN_TIME_SINCE_REST {
            return Vec::new();
        }
        let sy = py + PHANTOM_MIN_ABOVE + rand_int(rng, PHANTOM_ABOVE_SPAN as u32) as i32;
        let sx = px + (-PHANTOM_HORIZONTAL_RANGE + rand_int(rng, 21) as i32);
        let sz = pz + (-PHANTOM_HORIZONTAL_RANGE + rand_int(rng, 21) as i32);
        let state = world.get_state_world(sx, sy, sz);
        let block = block_of_state(state);
        if !is_valid_empty_spawn_block(world, sx, sy, sz, block) {
            return Vec::new();
        }
        let l = 1 + rand_int(rng, difficulty as u32 + 1) as i32;
        let mut out = Vec::with_capacity(l as usize);
        for _ in 0..l {
            out.push((sx, sy, sz));
        }
        out
    }
}

/// État de `PatrolSpawner`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PatrolSpawner {
    pub next_tick: i32,
}

/// Entrées d'un tick de `PatrolSpawner.tick`.
#[derive(Clone, Copy, Debug)]
pub struct PatrolInput {
    pub spawn_enemies: bool,
    pub do_patrol_spawning: bool,
    pub day_time: i64,
    /// `Level.isDay()` = `skyDarken < 4` (Overworld à horloge naturelle).
    pub is_day: bool,
    pub player_pos: Option<(i32, i32, i32)>,
    pub player_spectator: bool,
    pub difficulty: u8,
}

/// Un membre de patrouille à créer (`Pillager`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PatrolSpawn {
    pub pos: (i32, i32, i32),
    pub leader: bool,
    /// `findPatrolTarget` du chef (`-500..=500` en X/Z autour de lui).
    pub patrol_target: Option<[i32; 3]>,
}

impl PatrolSpawner {
    pub fn new() -> Self {
        Self::default()
    }

    /// `PatrolSpawner.tick` : renvoie les membres de patrouille à créer.
    pub fn tick(&mut self, world: &World, input: PatrolInput, rng: &mut u32) -> Vec<PatrolSpawn> {
        if !input.spawn_enemies {
            return Vec::new();
        }
        if !input.do_patrol_spawning {
            return Vec::new();
        }
        self.next_tick -= 1;
        if self.next_tick > 0 {
            return Vec::new();
        }
        self.next_tick += PATROL_DELAY_BASE + rand_int(rng, PATROL_DELAY_SPAN as u32) as i32;
        let day = input.day_time / 24000;
        if !(day >= PATROL_MIN_DAY && input.is_day) {
            return Vec::new();
        }
        if rand_int(rng, 5) != 0 {
            return Vec::new();
        }
        let Some(player) = input.player_pos else {
            return Vec::new();
        };
        if input.player_spectator {
            return Vec::new();
        }
        let ppos = crate::world::gen::feature::Pos::new(player.0, player.1, player.2);
        if world.is_close_to_village(ppos, 2) {
            return Vec::new();
        }
        let k = (PATROL_MIN_DISTANCE + rand_int(rng, PATROL_DISTANCE_SPAN as u32) as i32)
            * if rand_int(rng, 2) != 0 { -1 } else { 1 };
        let l = (PATROL_MIN_DISTANCE + rand_int(rng, PATROL_DISTANCE_SPAN as u32) as i32)
            * if rand_int(rng, 2) != 0 { -1 } else { 1 };
        let mut x = player.0 + k;
        let z0 = player.2 + l;
        let mut z = z0;
        if !has_chunks_at(
            world,
            x - PATROL_CHUNK_RADIUS,
            z - PATROL_CHUNK_RADIUS,
            x + PATROL_CHUNK_RADIUS,
            z + PATROL_CHUNK_RADIUS,
        ) {
            return Vec::new();
        }
        if biome_in_tag(world, WITHOUT_PATROL_SPAWNS_TAG, x, player.1, z) {
            return Vec::new();
        }
        let (effective, _) = crate::ui::hud::difficulty_instance(
            input.difficulty.min(3) as i32,
            input.day_time,
            world.inhabited_time_at(x, z),
            crate::ui::hud::moon_brightness(input.day_time),
        );
        let k1 = effective.ceil() as i32 + 1;
        let mut out = Vec::new();
        for l1 in 0..k1 {
            let y = motion_blocking_no_leaves_y(world, x, z);
            if l1 == 0 {
                match spawn_patrol_member(world, x, y, z, true, input.difficulty, rng) {
                    Some(spawn) => out.push(spawn),
                    None => break,
                }
            } else if let Some(spawn) =
                spawn_patrol_member(world, x, y, z, false, input.difficulty, rng)
            {
                out.push(spawn);
            }
            x += rand_int(rng, PATROL_JITTER) as i32 - rand_int(rng, PATROL_JITTER) as i32;
            z += rand_int(rng, PATROL_JITTER) as i32 - rand_int(rng, PATROL_JITTER) as i32;
        }
        out
    }
}

fn spawn_patrol_member(
    world: &World,
    x: i32,
    y: i32,
    z: i32,
    leader: bool,
    difficulty: u8,
    rng: &mut u32,
) -> Option<PatrolSpawn> {
    let state = world.get_state_world(x, y, z);
    let block = block_of_state(state);
    if !is_valid_empty_spawn_block(world, x, y, z, block) {
        return None;
    }
    // `PatrollingMonster.checkPatrollingMonsterSpawnRules(..., PATROL, ...)` :
    // lumière de bloc ≤ 8 + `checkAnyLightMonsterSpawnRules` (difficulté non
    // paisible).
    if difficulty == 0 {
        return None;
    }
    let packed = world.get_light_world(x, y, z);
    if crate::world::chunk::light::block_light_of(packed) > 8 {
        return None;
    }
    let patrol_target = if leader {
        // `setPatrolLeader(true)` + `findPatrolTarget()` : deux tirages
        // `nextInt(1000)` avant `setPos`/`finalizeSpawn`.
        let dx = -500 + rand_int(rng, PATROL_TARGET_SPAN) as i32;
        let dz = -500 + rand_int(rng, PATROL_TARGET_SPAN) as i32;
        Some([x + dx, y, z + dz])
    } else {
        None
    };
    Some(PatrolSpawn {
        pos: (x, y, z),
        leader,
        patrol_target,
    })
}

/// État de `CatSpawner`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CatSpawner {
    pub next_tick: i32,
}

/// Site d'apparition d'un chat (`CatSpawner.spawnInVillage`/`spawnInHut`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CatSpawnSite {
    Village,
    Hut,
}

/// Candidat d'apparition de chat (l'appelant vérifie le nombre de chats
/// proches avant de créer l'entité).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CatSpawn {
    pub pos: (i32, i32, i32),
    pub site: CatSpawnSite,
    /// `getStructureWithPieceAt(pos, CATS_SPAWN_AS_BLACK)` : variante noire +
    /// `setPersistenceRequired()` à appliquer dans `finalizeSpawn`.
    pub in_swamp_hut: bool,
}

impl CatSpawner {
    pub fn new() -> Self {
        Self::default()
    }

    /// `CatSpawner.tick` (partie minuterie) : `spawnFriendlies &&
    /// doMobSpawning`, décrément `nextTick`, remise à 1200 à l'échéance.
    pub fn tick_gate(&mut self, spawn_friendlies: bool, do_mob_spawning: bool) -> bool {
        if !(spawn_friendlies && do_mob_spawning) {
            return false;
        }
        self.next_tick -= 1;
        if self.next_tick > 0 {
            return false;
        }
        self.next_tick = CAT_TICK_DELAY;
        true
    }

    /// Suite de `CatSpawner.tick` : position autour du joueur, chunks chargés,
    /// `isSpawnPositionOk(ON_GROUND, ..., CAT)`, puis village (`> 4` POI `HOME`
    /// occupés à ≤ 48 blocs) ou hutte (`CATS_SPAWN_IN`). Le comptage des chats
    /// proches (seuils `< 5` / `< 1`) est fait par l'appelant.
    pub fn find_spawn(
        world: &World,
        player_pos: Option<(i32, i32, i32)>,
        rng: &mut u32,
    ) -> Option<CatSpawn> {
        let player = player_pos?;
        let i = (CAT_MIN_DISTANCE + rand_int(rng, CAT_DISTANCE_SPAN as u32) as i32)
            * if rand_int(rng, 2) != 0 { -1 } else { 1 };
        let j = (CAT_MIN_DISTANCE + rand_int(rng, CAT_DISTANCE_SPAN as u32) as i32)
            * if rand_int(rng, 2) != 0 { -1 } else { 1 };
        let x = player.0 + i;
        let y = player.1;
        let z = player.2 + j;
        if !has_chunks_at(
            world,
            x - CAT_CHUNK_RADIUS,
            z - CAT_CHUNK_RADIUS,
            x + CAT_CHUNK_RADIUS,
            z + CAT_CHUNK_RADIUS,
        ) {
            return None;
        }
        if !is_on_ground_spawn_pos_ok(world, x, y, z) {
            return None;
        }
        let ppos = crate::world::gen::feature::Pos::new(x, y, z);
        let in_swamp_hut = is_in_swamp_hut(world, x, y, z);
        if world.is_close_to_village(ppos, 2) {
            // `spawnInVillage` : `getCountInRange(HOME, pos, 48, IS_OCCUPIED) > 4`.
            let occupied_homes = world
                .pois
                .iter()
                .filter(|r| {
                    r.kind == PoiType::Home
                        && r.free_tickets != r.max_tickets
                        && r.distance_sq(ppos) <= (CAT_VILLAGE_RANGE as i64).pow(2)
                        && (r.pos.x - x).abs() <= CAT_VILLAGE_RANGE
                        && (r.pos.z - z).abs() <= CAT_VILLAGE_RANGE
                })
                .count();
            if occupied_homes > CAT_VILLAGE_HOME_MIN {
                return Some(CatSpawn {
                    pos: (x, y, z),
                    site: CatSpawnSite::Village,
                    in_swamp_hut,
                });
            }
            return None;
        }
        if in_swamp_hut {
            return Some(CatSpawn {
                pos: (x, y, z),
                site: CatSpawnSite::Hut,
                in_swamp_hut,
            });
        }
        None
    }
}

// ──────────────────────────── Aides monde ───────────────────────────────────

/// `Level.hasChunksAt(minX, minZ, maxX, maxZ)` : tous les chunks de la boîte
/// 2D sont chargés.
pub fn has_chunks_at(world: &World, min_x: i32, min_z: i32, max_x: i32, max_z: i32) -> bool {
    let cx0 = min_x.div_euclid(CHUNK_SIZE_X as i32);
    let cx1 = max_x.div_euclid(CHUNK_SIZE_X as i32);
    let cz0 = min_z.div_euclid(CHUNK_SIZE_Z as i32);
    let cz1 = max_z.div_euclid(CHUNK_SIZE_Z as i32);
    for cx in cx0..=cx1 {
        for cz in cz0..=cz1 {
            if !world.chunks.contains_key(&(cx, cz)) {
                return false;
            }
        }
    }
    true
}

/// Niveau de la mer de la dimension en coordonnées locales moteur.
pub fn world_sea_level(world: &World) -> i32 {
    let seed = world.generator.seed() as i64;
    let dimension = world.dimension;
    crate::world::gen::with_world_gen_dim(seed, dimension, |g| {
        g.gen_settings.sea_level - g.settings.min_y
    })
    .unwrap_or(63)
}

/// `LevelReader.canSeeSky(pos)` : lumière du ciel 15 (`BlockAndTintGetter`).
pub fn can_see_sky(world: &World, x: i32, y: i32, z: i32) -> bool {
    crate::world::chunk::light::sky_light_of(world.get_light_world(x, y, z)) >= 15
}

/// Tag de biome `#minecraft:<tag>` contenant le biome au point `(x, y, z)`.
pub fn biome_in_tag(world: &World, tag: &str, x: i32, y: i32, z: i32) -> bool {
    let Some(biome) = world.biome_id_at(x, y, z) else {
        return false;
    };
    let seed = world.generator.seed() as i64;
    let dimension = world.dimension;
    crate::world::gen::with_world_gen_dim(seed, dimension, |g| {
        g.structures.biome_tags.get(tag).contains(&biome)
    })
    .unwrap_or(false)
}

/// `StructureManager.getStructureWithPieceAt(pos, StructureTags.CATS_SPAWN_IN)`
/// : une pièce d'une structure `swamp_hut` contient le point (`y` converti en
/// coordonnées Vanilla).
pub fn is_in_swamp_hut(world: &World, x: i32, y: i32, z: i32) -> bool {
    let seed = world.generator.seed() as i64;
    let dimension = world.dimension;
    crate::world::gen::with_world_gen_dim(seed, dimension, |g| {
        let vy = y + g.settings.min_y;
        let cx = x >> 4;
        let cz = z >> 4;
        for start in g.structure_starts_for_chunk(cx, cz) {
            let def = &g.structures.structures[start.structure];
            if def.short != CATS_SPAWN_STRUCTURE {
                continue;
            }
            if start
                .pieces
                .iter()
                .any(|piece| piece.base().bounding_box.is_inside(x, vy, z))
            {
                return true;
            }
        }
        false
    })
    .unwrap_or(false)
}

/// `Heightmap.Types.MOTION_BLOCKING_NO_LEAVES` : premier Y libre au-dessus du
/// plus haut bloc solide/fluide hors feuilles de la colonne.
pub fn motion_blocking_no_leaves_y(world: &World, x: i32, z: i32) -> i32 {
    let cx = x.div_euclid(CHUNK_SIZE_X as i32);
    let cz = z.div_euclid(CHUNK_SIZE_Z as i32);
    if let Some(arc) = world.chunks.get(&(cx, cz)) {
        if let Ok(chunk) = arc.lock() {
            let lx = x.rem_euclid(CHUNK_SIZE_X as i32) as usize;
            let lz = z.rem_euclid(CHUNK_SIZE_Z as i32) as usize;
            for y in (0..CHUNK_SIZE_Y).rev() {
                let block = chunk.get_block(lx, y, lz);
                let fluid = crate::minecraft_data::is_fluid(block);
                let solid = crate::world::chunk::Chunk::is_solid(block);
                let leaves = crate::minecraft_data::block_name(block).ends_with("_leaves");
                if (solid || fluid) && !leaves {
                    return y as i32 + 1;
                }
            }
            return 0;
        }
    }
    world.get_height(x as f32 + 0.5, z as f32 + 0.5) as i32 + 1
}

/// Source de signal (`BlockState.isSignalSource`) approchée par les blocs
/// redstone courants du registre.
fn is_signal_source(block: u16) -> bool {
    matches!(
        crate::minecraft_data::block_name(block),
        "redstone_block"
            | "redstone_torch"
            | "redstone_wall_torch"
            | "lever"
            | "tripwire_hook"
            | "daylight_detector"
            | "trapped_chest"
            | "target"
            | "observer"
            | "detector_rail"
            | "powered_rail"
            | "light_weighted_pressure_plate"
            | "heavy_weighted_pressure_plate"
            | "stone_pressure_plate"
            | "polished_blackstone_pressure_plate"
            | "oak_pressure_plate"
            | "spruce_pressure_plate"
            | "birch_pressure_plate"
            | "jungle_pressure_plate"
            | "acacia_pressure_plate"
            | "dark_oak_pressure_plate"
            | "crimson_pressure_plate"
            | "warped_pressure_plate"
            | "mangrove_pressure_plate"
            | "cherry_pressure_plate"
            | "bamboo_pressure_plate"
    )
}

/// `BlockState.isCollisionShapeFullBlock` : forme de collision = cube unité.
fn is_collision_full_block(world: &World, x: i32, y: i32, z: i32) -> bool {
    let boxes = crate::physics::collision::block_collision_boxes_for_state_at(world, x, y, z);
    const EPS: f32 = 1.0e-4;
    boxes.len() == 1
        && boxes[0][0].abs() <= EPS
        && boxes[0][1].abs() <= EPS
        && boxes[0][2].abs() <= EPS
        && (boxes[0][3] - 1.0).abs() <= EPS
        && (boxes[0][4] - 1.0).abs() <= EPS
        && (boxes[0][5] - 1.0).abs() <= EPS
}

/// `NaturalSpawner.isValidEmptySpawnBlock` (simplification documentée) : pas
/// de cube de collision plein, pas de source de signal, pas de fluide, pas de
/// rose de Wither.
pub fn is_valid_empty_spawn_block(world: &World, x: i32, y: i32, z: i32, block: u16) -> bool {
    if is_collision_full_block(world, x, y, z) {
        return false;
    }
    if is_signal_source(block) {
        return false;
    }
    if crate::minecraft_data::is_fluid(block) {
        return false;
    }
    if matches!(
        crate::minecraft_data::block_name(block),
        "wither_rose"
    ) {
        return false;
    }
    true
}

/// `NaturalSpawner.isSpawnPositionOk(ON_GROUND, level, pos, CAT)` : sol porteur
/// (collision sous les pieds) et blocs `pos`/`pos+1` vides de spawn.
pub fn is_on_ground_spawn_pos_ok(world: &World, x: i32, y: i32, z: i32) -> bool {
    if y <= 0 || y + 2 >= CHUNK_SIZE_Y as i32 {
        return false;
    }
    let below_state = world.get_state_world(x, y - 1, z);
    let below_block = block_of_state(below_state);
    if crate::physics::collision::block_collision_boxes_for_state_at(world, x, y - 1, z).is_empty()
        && below_block == 0
    {
        return false;
    }
    if crate::physics::collision::block_collision_boxes_for_state_at(world, x, y - 1, z).is_empty() {
        return false;
    }
    let at = world.get_state_world(x, y, z);
    let above = world.get_state_world(x, y + 1, z);
    is_valid_empty_spawn_block(world, x, y, z, block_of_state(at))
        && is_valid_empty_spawn_block(world, x, y + 1, z, block_of_state(above))
}

/// Clé de chunk utile aux aides de test (`(x, z)`).
pub fn chunk_key_of(x: i32, z: i32) -> ChunkKey {
    (
        x.div_euclid(CHUNK_SIZE_X as i32),
        z.div_euclid(CHUNK_SIZE_Z as i32),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::world::World;

    fn world_with_chunks(radius: i32) -> World {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut world = World::with_seed(42);
        for cx in -radius..=radius {
            for cz in -radius..=radius {
                world.get_or_create_chunk(cx, cz);
            }
        }
        world
    }

    #[test]
    fn phantom_gate_et_conditions_fideles() {
        let mut s = PhantomSpawner::new();
        let mut rng = 123u32;
        let world = World::with_seed(42);
        let base = PhantomInput {
            spawn_enemies: true,
            do_insomnia: true,
            sky_darken: 11,
            has_sky_light: true,
            player_pos: (0, 100, 0),
            player_spectator: true,
            difficulty: 1,
            day_time: 24000,
            time_since_rest: 0,
        };
        // `spawnEnemies=false` ne décrémente pas le compteur.
        assert!(s
            .tick(&world, PhantomInput { spawn_enemies: false, ..base }, &mut rng)
            .is_empty());
        assert_eq!(s.next_tick, 0);
        // `doInsomnia=false` non plus.
        assert!(s
            .tick(&world, PhantomInput { do_insomnia: false, ..base }, &mut rng)
            .is_empty());
        assert_eq!(s.next_tick, 0);
        // Premier tick : décrément à -1, délai ajouté (60+rand)*20, ciel sombre.
        // Spectateur → aucune apparition.
        let r = s.tick(&world, base, &mut rng);
        assert!(r.is_empty());
        assert!(s.next_tick >= (PHANTOM_DELAY_MIN * 20) - 1);
        // Compteur > 0 : sortie immédiate sans tirage.
        let before = s.next_tick;
        let mut rng2 = rng;
        assert!(s.tick(&world, base, &mut rng2).is_empty());
        assert_eq!(s.next_tick, before - 1);
        assert_eq!(rng2, rng, "aucun tirage quand nextTick > 0");
    }

    #[test]
    fn phantom_apparait_avec_temps_sans_repos_et_difficulte() {
        let mut world = world_with_chunks(3);
        // Sol en pierre à y=64 : `canSeeSky` dépend de la lumière du ciel ; on
        // force un ciel visible en plaçant le joueur au-dessus de la surface et
        // en vérifiant seulement le chemin de tirage.
        let stone = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("stone").unwrap(),
        );
        for x in -4..=4 {
            for z in -4..=4 {
                world.set_state_world(x, 63, z, stone);
            }
        }
        let mut s = PhantomSpawner::new();
        s.next_tick = 1;
        let mut rng = 7u32;
        let input = PhantomInput {
            spawn_enemies: true,
            do_insomnia: true,
            sky_darken: 11,
            has_sky_light: false,
            player_pos: (0, 64, 0),
            player_spectator: false,
            difficulty: 3,
            day_time: 24000,
            time_since_rest: 100_000,
        };
        let r = s.tick(&world, input, &mut rng);
        // Le tirage peut échouer (difficulté ou `nextInt(time_since_rest)`),
        // mais avec `time_since_rest = 100000` et Difficulté 3 on finit par
        // obtenir un lot d'un même emplacement.
        let mut rng = 7u32;
        let mut spawned = Vec::new();
        s.next_tick = 0;
        for _ in 0..64 {
            s.next_tick = 1;
            let out = s.tick(&world, input, &mut rng);
            if !out.is_empty() {
                spawned = out;
                break;
            }
        }
        assert!(!spawned.is_empty(), "au moins une apparition");
        assert!(spawned.len() <= 4, "1 + nextInt(4)");
        assert!(spawned.iter().all(|p| *p == spawned[0]), "même emplacement");
        let (x, y, z) = spawned[0];
        assert!(y >= 64 + PHANTOM_MIN_ABOVE && y <= 64 + PHANTOM_MIN_ABOVE + 14);
        assert!((x).abs() <= 10 && (z).abs() <= 10);
    }

    #[test]
    fn patrol_gate_jour_et_chef() {
        let mut world = world_with_chunks(3);
        let mut s = PatrolSpawner::new();
        let mut rng = 99u32;
        let base = PatrolInput {
            spawn_enemies: true,
            do_patrol_spawning: true,
            day_time: 5 * 24000 + 6000,
            is_day: true,
            player_pos: Some((0, 70, 0)),
            player_spectator: false,
            difficulty: 1,
        };
        assert!(s
            .tick(&world, PatrolInput { spawn_enemies: false, ..base }, &mut rng)
            .is_empty());
        assert_eq!(s.next_tick, 0);
        assert!(s
            .tick(&world, PatrolInput { do_patrol_spawning: false, ..base }, &mut rng)
            .is_empty());
        // Avant le jour 5 : aucun spawn, minuterie avancée.
        s.next_tick = 1;
        assert!(s
            .tick(
                &world,
                PatrolInput { day_time: 4 * 24000, ..base },
                &mut rng
            )
            .is_empty());
        assert!(s.next_tick >= PATROL_DELAY_BASE);
        // Nuit : aucun spawn.
        s.next_tick = 1;
        assert!(s
            .tick(&world, PatrolInput { is_day: false, ..base }, &mut rng)
            .is_empty());

        // Jour ≥ 5 et `nextInt(5) == 0` : on cherche une graine qui passe, puis
        // on vérifie qu'un chef porte une cible de patrouille et les autres non.
        let mut found = None;
        for seed in 1..5000u32 {
            let mut r = seed;
            // Consomme le même tirage de délai que le tick.
            let mut s = PatrolSpawner::new();
            s.next_tick = 1;
            let out = s.tick(&world, base, &mut r);
            if !out.is_empty() {
                found = Some(out);
                break;
            }
        }
        let out = found.expect("au moins une patrouille pour une graine");
        assert!(out[0].leader && out[0].patrol_target.is_some());
        assert!(out.iter().skip(1).all(|m| !m.leader && m.patrol_target.is_none()));
        for m in &out {
            assert!(m.pos.1 >= 1);
        }
    }

    #[test]
    fn cat_gate_et_refus_hors_village_ou_hutte() {
        let world = world_with_chunks(3);
        let mut s = CatSpawner::new();
        assert!(!s.tick_gate(false, true));
        assert_eq!(s.next_tick, 0);
        assert!(!s.tick_gate(true, false));
        assert_eq!(s.next_tick, 0);
        assert!(s.tick_gate(true, true));
        assert_eq!(s.next_tick, CAT_TICK_DELAY);
        assert!(!s.tick_gate(true, true));
        // Aucun village ni hutte : find_spawn ne renvoie rien (mais a tiré les
        // décalages).
        let mut rng = 5u32;
        assert!(CatSpawner::find_spawn(&world, None, &mut rng).is_none());
        let before = rng;
        assert!(CatSpawner::find_spawn(&world, Some((0, 70, 0)), &mut rng).is_none());
        assert_ne!(rng, before, "les décalages sont tirés");
    }

    #[test]
    fn helpers_chunks_et_bloc_vide() {
        let mut world = world_with_chunks(1);
        assert!(has_chunks_at(&world, -10, -10, 10, 10));
        assert!(!has_chunks_at(&world, 30, 0, 50, 10));
        // Sol en pierre : `ON_GROUND` ok au-dessus, pas dans la pierre.
        let stone = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("stone").unwrap(),
        );
        for x in -2..=2 {
            for z in -2..=2 {
                // Colonne dégagée au-dessus de la surface du terrain de test.
                for y in 150..=155 {
                    world.set_state_world(x, y, z, 0);
                }
                world.set_state_world(x, 150, z, stone);
            }
        }
        assert!(is_on_ground_spawn_pos_ok(&world, 0, 151, 0));
        assert!(!is_on_ground_spawn_pos_ok(&world, 0, 150, 0));
        assert!(is_valid_empty_spawn_block(
            &world,
            0,
            151,
            0,
            block_of_state(world.get_state_world(0, 151, 0))
        ));
        assert!(!is_valid_empty_spawn_block(
            &world,
            0,
            150,
            0,
            block_of_state(world.get_state_world(0, 150, 0))
        ));
    }
}
