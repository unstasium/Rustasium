//! Features de l'End (P8), portées depuis
//! `world/level/levelgen/feature/*.java` (1.20.1) :
//!
//! - `ChorusPlantFeature` + `ChorusFlowerBlock.generatePlant`/
//!   `growTreeRecursive` + `ChorusPlantBlock.getStateForPlacement` (plantes de
//!   chorus des hautes terres : tige, ramifications, fleur `age=5` en pointe) ;
//! - `EndIslandFeature` (petites îles de `end_stone` de `small_end_islands`) ;
//! - `SpikeFeature` (10 piliers d'obsidienne autour de l'île centrale, cage de
//!   barreaux de fer et bedrock au sommet ; l'**entité** cristal de l'Ender
//!   n'est pas simulée) ;
//! - `EndGatewayFeature` (`end_gateway_return` : cadre de bedrock + bloc
//!   `end_gateway` ; la configuration `exit`/`exact` est enregistrée dans le
//!   chunk (`WorldGenRegion::record_end_gateway`) pour créer
//!   `EndGatewayState`, et les helpers purs de `TheEndGatewayBlockEntity`
//!   (`findExitPosition`, `findTallestBlock`,
//!   `findOrCreateValidTeleportPos`, recherche de l'île de l'End, rayon 5/16,
//!   hauteur `above(10)`, position de téléportation) sont portés ci-dessous
//!   sur le trait [`EndGatewayLevel`]).
//!
//! Les positions des piliers viennent de `chunk_gen::end_spikes(graine)`
//! (`SpikeFeature.getSpikesForLevel` : `LegacyRandomSource(seed).nextLong() &
//! 65535` puis `Util.toShuffledList`).

use super::super::blocks::{
    BLOCK_AIR, BLOCK_BEDROCK, BLOCK_CHORUS_FLOWER, BLOCK_CHORUS_PLANT, BLOCK_END_GATEWAY,
    BLOCK_END_STONE, BLOCK_IRON_BARS, BLOCK_OBSIDIAN,
};
use super::super::chunk_gen::{end_spikes, EndSpike};
use super::super::rng::Rng;
use super::{Pos, WorldGenRegion};
use crate::world::block::{block_of_state, default_state, state_with};

/// `ConfiguredFeature(chorus_plant)` (`configured_feature/chorus_plant.json`).
#[derive(Clone, Debug, Default)]
pub struct ChorusPlantConfig {}

/// `EndIslandConfiguration` (`configured_feature/end_island.json` : `{}`).
#[derive(Clone, Debug, Default)]
pub struct EndIslandConfig {}

/// `SpikeConfiguration` (`configured_feature/end_spike.json`).
#[derive(Clone, Debug, Default)]
pub struct EndSpikeConfig {
    pub crystal_invulnerable: bool,
    /// Piliers explicites du datapack ; vide ⇒ piliers de la graine du niveau
    /// (`SpikeFeature.getSpikesForLevel`).
    pub spikes: Vec<EndSpike>,
}

/// `EndGatewayConfiguration` (`configured_feature/end_gateway_*.json`).
#[derive(Clone, Debug, Default)]
pub struct EndGatewayConfig {
    /// `exact` : la sortie est la position donnée (sinon recherche par
    /// `TheEndGatewayBlockEntity.findExitPosition`).
    pub exact: bool,
    /// `exit` : position de sortie à stocker dans le block entity
    /// (`setExitPosition(exit, exact)` — cf. [`Self::exit_block_entity`]).
    pub exit: Option<(i32, i32, i32)>,
}

impl EndGatewayConfig {
    /// `EndGatewayConfiguration.getExit` + `isExitExact` : valeurs à passer à
    /// `TheEndGatewayBlockEntity.setExitPosition` quand l'intégration crée le
    /// block entity `end_gateway` (non simulé au worldgen).
    pub fn exit_block_entity(&self) -> Option<(Pos, bool)> {
        self.exit
            .map(|(x, y, z)| (Pos::new(x, y, z), self.exact))
    }

    /// `EndGatewayConfiguration.knownExit(pos, exact)`.
    pub fn known_exit(pos: Pos, exact: bool) -> Self {
        Self {
            exact,
            exit: Some((pos.x, pos.y, pos.z)),
        }
    }
}

/// Les quatre directions horizontales dans l'ordre de
/// `Direction.Plane.HORIZONTAL` = `{NORTH, EAST, SOUTH, WEST}`.
const HORIZONTAL: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];

/// `Util.getRandom(Direction.Plane.HORIZONTAL.faces, rng)`.
fn random_horizontal(rng: &mut Rng) -> (i32, i32) {
    HORIZONTAL[rng.next_int_bounded(4) as usize]
}

fn is_air(region: &WorldGenRegion, x: i32, y: i32, z: i32) -> bool {
    crate::world::block::is_air_state(region.get_state(x, y, z))
}

fn block_at(region: &WorldGenRegion, x: i32, y: i32, z: i32) -> u16 {
    block_of_state(region.get_state(x, y, z))
}

/// `ChorusPlantBlock.getStateForPlacement(level, pos)` : connexions `down`/
/// `up`/`north`/`east`/`south`/`west` vers les blocs de chorus voisins (et
/// `end_stone` sous le bloc).
fn chorus_plant_state(region: &WorldGenRegion, x: i32, y: i32, z: i32) -> u16 {
    let is_chorus = |block: u16| block == BLOCK_CHORUS_PLANT || block == BLOCK_CHORUS_FLOWER;
    let below = block_at(region, x, y - 1, z);
    let down = is_chorus(below) || below == BLOCK_END_STONE;
    let up = is_chorus(block_at(region, x, y + 1, z));
    let north = is_chorus(block_at(region, x, y, z - 1));
    let east = is_chorus(block_at(region, x + 1, y, z));
    let south = is_chorus(block_at(region, x, y, z + 1));
    let west = is_chorus(block_at(region, x - 1, y, z));
    let b = |v: bool| if v { "true" } else { "false" };
    state_with(
        BLOCK_CHORUS_PLANT,
        &[
            ("down", b(down)),
            ("up", b(up)),
            ("north", b(north)),
            ("east", b(east)),
            ("south", b(south)),
            ("west", b(west)),
        ],
    )
    .unwrap_or_else(|| default_state(BLOCK_CHORUS_PLANT))
}

/// `level.setBlock(pos, ChorusPlantBlock.getStateForPlacement(level, pos), 2)`.
fn set_chorus_plant(region: &mut WorldGenRegion, pos: Pos) {
    let state = chorus_plant_state(region, pos.x, pos.y, pos.z);
    region.set_state(pos.x, pos.y, pos.z, state);
}

/// `ChorusFlowerBlock.defaultBlockState().setValue(AGE, age)`.
fn chorus_flower_state(age: i32) -> u16 {
    let value = age.to_string();
    state_with(BLOCK_CHORUS_FLOWER, &[("age", value.as_str())])
        .unwrap_or_else(|| default_state(BLOCK_CHORUS_FLOWER))
}

/// `ChorusFlowerBlock.allNeighborsEmpty(level, pos, skip)` : les voisins
/// horizontaux autres que `skip` sont de l'air.
fn all_neighbors_empty(region: &WorldGenRegion, pos: Pos, skip: Option<(i32, i32)>) -> bool {
    for dir in HORIZONTAL {
        if Some(dir) == skip {
            continue;
        }
        if !is_air(region, pos.x + dir.0, pos.y, pos.z + dir.1) {
            return false;
        }
    }
    true
}

/// `ChorusPlantFeature.place`.
pub fn place_chorus_plant(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    origin: Pos,
    _config: &ChorusPlantConfig,
) -> bool {
    if !is_air(region, origin.x, origin.y, origin.z)
        || block_at(region, origin.x, origin.y - 1, origin.z) != BLOCK_END_STONE
    {
        return false;
    }
    // `ChorusFlowerBlock.generatePlant(level, pos, random, 8)`.
    set_chorus_plant(region, origin);
    grow_tree_recursive(region, rng, origin, origin, 8, 0);
    true
}

/// `ChorusFlowerBlock.growTreeRecursive(level, pos, random, origin, maxRange, depth)`.
fn grow_tree_recursive(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    pos: Pos,
    origin: Pos,
    max_range: i32,
    depth: i32,
) {
    let mut i = rng.next_int_bounded(4) + 1;
    if depth == 0 {
        i += 1;
    }
    for j in 0..i {
        let p = pos.above(j + 1);
        if !all_neighbors_empty(region, p, None) {
            return;
        }
        set_chorus_plant(region, p);
        set_chorus_plant(region, p.below());
    }
    let mut flag = false;
    if depth < 4 {
        let mut l = rng.next_int_bounded(4);
        if depth == 0 {
            l += 1;
        }
        for _ in 0..l {
            let dir = random_horizontal(rng);
            let p1 = pos.above(i).offset(dir.0, 0, dir.1);
            if (p1.x - origin.x).abs() < max_range
                && (p1.z - origin.z).abs() < max_range
                && is_air(region, p1.x, p1.y, p1.z)
                && is_air(region, p1.x, p1.y - 1, p1.z)
                && all_neighbors_empty(region, p1, Some((-dir.0, -dir.1)))
            {
                flag = true;
                set_chorus_plant(region, p1);
                set_chorus_plant(region, p1.offset(-dir.0, 0, -dir.1));
                grow_tree_recursive(region, rng, p1, origin, max_range, depth + 1);
            }
        }
    }
    if !flag {
        region.set_state(pos.x, pos.y + i, pos.z, chorus_flower_state(5));
    }
}

/// `EndIslandFeature.place` : petite île de `end_stone` (rayon décroissant,
/// décalée vers le bas à chaque couche).
pub fn place_end_island(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    origin: Pos,
    _config: &EndIslandConfig,
) -> bool {
    let end_stone = default_state(BLOCK_END_STONE);
    let mut f: f32 = rng.next_int_bounded(3) as f32 + 4.0;
    let mut dy = 0;
    while f > 0.5 {
        let lo = (-f).floor() as i32;
        let hi = f.ceil() as i32;
        for j in lo..=hi {
            for k in lo..=hi {
                if ((j * j + k * k) as f32) <= (f + 1.0) * (f + 1.0) {
                    region.set_state(origin.x + j, origin.y + dy, origin.z + k, end_stone);
                }
            }
        }
        f -= rng.next_int_bounded(2) as f32 + 0.5;
        dy -= 1;
    }
    true
}

/// `SpikeFeature.place` : place les piliers dont le centre tombe dans le chunk
/// courant (l'origine de la feature est le coin du chunk).
pub fn place_end_spike(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    origin: Pos,
    config: &EndSpikeConfig,
) -> bool {
    let spikes: Vec<EndSpike> = if config.spikes.is_empty() {
        end_spikes(region.generator().seed)
    } else {
        config.spikes.clone()
    };
    for spike in &spikes {
        if spike.is_center_within_chunk(origin.x, origin.z) {
            place_spike(region, rng, spike, config.crystal_invulnerable);
        }
    }
    true
}

/// `SpikeFeature.placeSpike`.
fn place_spike(
    region: &mut WorldGenRegion,
    _rng: &mut Rng,
    spike: &EndSpike,
    _crystal_invulnerable: bool,
) {
    let obsidian = default_state(BLOCK_OBSIDIAN);
    let air = default_state(BLOCK_AIR);
    let i = spike.radius;
    // `betweenClosed((cx - i, minBuildHeight, cz - i), (cx + i, getHeight() + 10, cz + i))` :
    // Vanilla monte jusqu'à `LevelHeightAccessor.getHeight() + 10` (266 dans
    // l'End) ; ici `spike.height + 10` (≤ 113) suffit — au-delà de 128
    // (hauteur du bruit) tout est déjà de l'air et `WorldGenRegion` rejette
    // les écritures hors bornes.
    for y in region.min_y()..=(spike.height + 10) {
        for x in (spike.center_x - i)..=(spike.center_x + i) {
            for z in (spike.center_z - i)..=(spike.center_z + i) {
                let dx = x - spike.center_x;
                let dz = z - spike.center_z;
                let d2 = dx * dx + dz * dz;
                if d2 <= i * i + 1 && y < spike.height {
                    region.set_state(x, y, z, obsidian);
                } else if y > 65 {
                    region.set_state(x, y, z, air);
                }
            }
        }
    }
    if spike.guarded {
        // Cage de barreaux (`SpikeFeature.placeSpike`, `guarded`) : 5×5 sur
        // `height..height+3`, bords et plafond.
        let bars = |north: bool, south: bool, west: bool, east: bool| -> u16 {
            let b = |v: bool| if v { "true" } else { "false" };
            state_with(
                BLOCK_IRON_BARS,
                &[
                    ("north", b(north)),
                    ("south", b(south)),
                    ("west", b(west)),
                    ("east", b(east)),
                ],
            )
            .unwrap_or_else(|| default_state(BLOCK_IRON_BARS))
        };
        for k in -2i32..=2 {
            for l in -2i32..=2 {
                for i1 in 0..=3i32 {
                    let flag = k.abs() == 2;
                    let flag1 = l.abs() == 2;
                    let flag2 = i1 == 3;
                    if !(flag || flag1 || flag2) {
                        continue;
                    }
                    let flag3 = k == -2 || k == 2 || flag2;
                    let flag4 = l == -2 || l == 2 || flag2;
                    let state = bars(
                        flag3 && l != -2,
                        flag3 && l != 2,
                        flag4 && k != -2,
                        flag4 && k != 2,
                    );
                    region.set_state(
                        spike.center_x + k,
                        spike.height + i1,
                        spike.center_z + l,
                        state,
                    );
                }
            }
        }
    }
    // `EndCrystal` non simulé : bedrock au sommet (le cristal s'y poserait).
    region.set_state(
        spike.center_x,
        spike.height,
        spike.center_z,
        default_state(BLOCK_BEDROCK),
    );
}

/// `EndGatewayFeature.place` : cadre de bedrock + bloc `end_gateway` au centre.
pub fn place_end_gateway(
    region: &mut WorldGenRegion,
    _rng: &mut Rng,
    origin: Pos,
    config: &EndGatewayConfig,
) -> bool {
    let gateway = default_state(BLOCK_END_GATEWAY);
    let bedrock = default_state(BLOCK_BEDROCK);
    let air = default_state(BLOCK_AIR);
    for y in (origin.y - 2)..=(origin.y + 2) {
        for x in (origin.x - 1)..=(origin.x + 1) {
            for z in (origin.z - 1)..=(origin.z + 1) {
                let flag = x == origin.x;
                let flag1 = y == origin.y;
                let flag2 = z == origin.z;
                let flag3 = (y - origin.y).abs() == 2;
                let state = if flag && flag1 && flag2 {
                    gateway
                } else if flag1 {
                    air
                } else if flag3 && flag && flag2 {
                    bedrock
                } else if (flag || flag2) && !flag3 {
                    bedrock
                } else {
                    air
                };
                region.set_state(x, y, z, state);
            }
        }
    }
    // `EndGatewayFeature.place` : `endgatewayconfiguration.getExit().ifPresent`
    // → `TheEndGatewayBlockEntity.setExitPosition(exit, isExitExact())`.
    // Le chunk conserve la config jusqu'à l'adoption par `World`.
    region.record_end_gateway(origin, config.exit, config.exact);
    true
}

// ─────────────────────────────────────────────────────────────────────────────
// `TheEndGatewayBlockEntity` : calcul de la position de sortie
// ─────────────────────────────────────────────────────────────────────────────
//
// Port pur des helpers de `block/entity/TheEndGatewayBlockEntity.java` : ils
// ne dépendent que de lectures de blocs/heightmaps (trait [`EndGatewayLevel`])
// et n'écrivent pas dans le monde. L'intégration vit dans
// `world/block_entity/end_gateway.rs` (implémentation du trait sur le niveau
// chargé ; `place_end_island` + `Rng::legacy_seed(end_island_rng_seed(...))`
// si [`ValidTeleportPos::NeedsIsland`] est renvoyé).

/// Accès minimal au niveau nécessité par les helpers de sortie de l'End
/// (`Level` + `LevelChunk` de `TheEndGatewayBlockEntity`). Les coordonnées de
/// blocs sont celles de Vanilla (`y` monde) ; en End, `min_build_height() == 0`
/// et `max_build_height() == 256` (`LevelHeightAccessor`).
pub trait EndGatewayLevel {
    /// `Level.getBlockState(pos)`.
    fn get_state(&self, x: i32, y: i32, z: i32) -> u16;
    /// `Level.getMinBuildHeight()`.
    fn min_build_height(&self) -> i32;
    /// `Level.getMaxBuildHeight()` (exclusif).
    fn max_build_height(&self) -> i32;
    /// `LevelChunk.getHighestFilledSectionIndex() == -1`
    /// (`TheEndGatewayBlockEntity.isChunkEmpty`).
    fn is_chunk_empty(&self, chunk_x: i32, chunk_z: i32) -> bool;
    /// `LevelChunk.getHighestSectionPosition()` : `minBuildHeight` si le chunk
    /// est vide, sinon `sectionY(plus haute section non vide) << 4`.
    fn highest_section_position(&self, chunk_x: i32, chunk_z: i32) -> i32;
    /// `BlockState.isCollisionShapeFullBlock` (approximé par la boîte de
    /// collision pleine du worldgen, cf. `gen::blocks::is_full_cube_block`).
    fn is_collision_shape_full_block(&self, _x: i32, _y: i32, _z: i32, state: u16) -> bool {
        super::super::blocks::is_full_cube_block(block_of_state(state))
    }
}

/// `TheEndGatewayBlockEntity.findTallestBlock(level, pos, radius, allowCenter)`.
///
/// Parcourt `[pos.x-r, pos.x+r] × [pos.z-r, pos.z+r]` (i extérieur, j
/// intérieur), du haut `maxBuildHeight - 1` vers le bas strictement au-dessus
/// du meilleur `y` courant ; retient le premier bloc plein (en ignorant la
/// bedrock sauf si `allow_center`), et le bloc central seulement si
/// `allow_center`. Renvoie `pos` si aucun bloc trouvé.
pub fn find_tallest_block(
    level: &dyn EndGatewayLevel,
    pos: Pos,
    radius: i32,
    include_center: bool,
) -> Pos {
    let bedrock = crate::minecraft_data::id_by_name("bedrock").unwrap_or(u16::MAX);
    let mut best: Option<Pos> = None;
    for i in -radius..=radius {
        for j in -radius..=radius {
            if i != 0 || j != 0 || include_center {
                let mut k = level.max_build_height() - 1;
                let floor = best
                    .map(|b| b.y)
                    .unwrap_or_else(|| level.min_build_height());
                while k > floor {
                    let p = Pos::new(pos.x + i, k, pos.z + j);
                    let state = level.get_state(p.x, p.y, p.z);
                    if level.is_collision_shape_full_block(p.x, p.y, p.z, state)
                        && (include_center
                            || block_of_state(state) != bedrock)
                    {
                        best = Some(p);
                        break;
                    }
                    k -= 1;
                }
            }
        }
    }
    best.unwrap_or(pos)
}

/// `TheEndGatewayBlockEntity.findExitPosition(level, exitPortal)` : cherche le
/// bloc le plus haut dans un rayon de 5 autour de `exitPortal.offset(0, 2, 0)`
/// (centre exclu, bedrock exclue) et renvoie la position au-dessus.
pub fn find_exit_position(level: &dyn EndGatewayLevel, exit_portal: Pos) -> Pos {
    let center = exit_portal.offset(0, 2, 0);
    find_tallest_block(level, center, 5, false).above(1)
}

/// `TheEndGatewayBlockEntity.findExitPortalXZPosTentative` : direction
/// horizontale normalisée depuis `(origin.x, 0, origin.z)`, rayon de départ
/// 1024 blocs, puis balayage des chunks vides le long de cette direction
/// (16 reculs max depuis un chunk non vide, 16 avancées max dans le vide).
/// Renvoie la position `(x, z)` (double, comme `Vec3` Java).
pub fn find_exit_portal_xz_pos_tentative(
    level: &dyn EndGatewayLevel,
    origin: Pos,
) -> (f64, f64) {
    let dx = origin.x as f64;
    let dz = origin.z as f64;
    let len = (dx * dx + dz * dz).sqrt();
    let (nx, nz) = if len < 1.0e-4 {
        (0.0, 0.0)
    } else {
        (dx / len, dz / len)
    };
    let mut x = nx * 1024.0;
    let mut z = nz * 1024.0;
    let chunk_of = |x: f64, z: f64| -> (i32, i32) {
        ((x / 16.0).floor() as i32, (z / 16.0).floor() as i32)
    };
    let mut j = 16;
    while !level.is_chunk_empty(chunk_of(x, z).0, chunk_of(x, z).1) && j > 0 {
        j -= 1;
        x += nx * -16.0;
        z += nz * -16.0;
    }
    let mut k = 16;
    while level.is_chunk_empty(chunk_of(x, z).0, chunk_of(x, z).1) && k > 0 {
        k -= 1;
        x += nx * 16.0;
        z += nz * 16.0;
    }
    (x, z)
}

/// `TheEndGatewayBlockEntity.findValidSpawnInChunk(LevelChunk)` : parcourt
/// `betweenClosed((minX, 30, minZ), (maxX, highestSectionPosition + 15, maxZ))`
/// dans l'ordre Vanilla (x le plus rapide, puis y, puis z), cherche un
/// `end_stone` avec deux blocs non pleins au-dessus, et retient le plus proche
/// du centre `(0, 0, 0)` par distance au centre de bloc (`distToCenterSqr`).
pub fn find_valid_spawn_in_chunk(
    level: &dyn EndGatewayLevel,
    chunk_x: i32,
    chunk_z: i32,
) -> Option<Pos> {
    let end_stone = crate::minecraft_data::id_by_name("end_stone").unwrap_or(u16::MAX);
    let min_x = chunk_x * 16;
    let max_x = min_x + 15;
    let min_z = chunk_z * 16;
    let max_z = min_z + 15;
    let highest = level.highest_section_position(chunk_x, chunk_z) + 16 - 1;
    let y_low = 30.min(highest);
    let y_high = 30.max(highest);
    let mut best: Option<Pos> = None;
    let mut best_dist = 0.0f64;
    for z in min_z..=max_z {
        for y in y_low..=y_high {
            for x in min_x..=max_x {
                let state = level.get_state(x, y, z);
                if block_of_state(state) != end_stone {
                    continue;
                }
                let above = level.get_state(x, y + 1, z);
                let above2 = level.get_state(x, y + 2, z);
                if level.is_collision_shape_full_block(x, y + 1, z, above)
                    || level.is_collision_shape_full_block(x, y + 2, z, above2)
                {
                    continue;
                }
                let dx = x as f64 + 0.5;
                let dy = y as f64 + 0.5;
                let dz = z as f64 + 0.5;
                let dist = dx * dx + dy * dy + dz * dz;
                if best.is_none() || dist < best_dist {
                    best = Some(Pos::new(x, y, z));
                    best_dist = dist;
                }
            }
        }
    }
    best
}

/// `BlockPos.containing(vec31.x + 0.5, 75.0, vec31.z + 0.5)` : origine de
/// l'île de l'End à générer quand aucun bloc de spawn valide n'existe.
pub fn island_origin_from_tentative(x: f64, z: f64) -> Pos {
    Pos::new(
        (x + 0.5).floor() as i32,
        75,
        (z + 0.5).floor() as i32,
    )
}

/// `BlockPos.asLong` 1.20.1 (26 bits x, 12 bits y, 26 bits z) : graine de
/// `RandomSource.create(blockpos.asLong())` pour `EndIslandFeature`.
pub fn end_island_rng_seed(pos: Pos) -> i64 {
    (((pos.x as i64) & 0x3FF_FFFF) << 38)
        | ((pos.y as i64) & 0xFFF)
        | (((pos.z as i64) & 0x3FF_FFFF) << 12)
}

/// Résultat de `TheEndGatewayBlockEntity.findOrCreateValidTeleportPos` sans
/// effet de bord : soit un spawn valide trouvé dans un chunk existant (avec la
/// position finale du plus haut bloc dans un rayon de 16), soit l'origine de
/// l'île à poser (puis rappeler [`find_tallest_block`] avec `radius = 16`,
/// `include_center = true`, exactement comme le fait Java).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValidTeleportPos {
    /// Aucune île à créer : position finale renvoyée par
    /// `findTallestBlock(level, spawn, 16, true)`.
    Found(Pos),
    /// `findValidSpawnInChunk` a échoué : poser `end_island` à cette position
    /// (graine [`end_island_rng_seed`]), puis `find_tallest_block(level, pos,
    /// 16, true)`.
    NeedsIsland(Pos),
}

/// `TheEndGatewayBlockEntity.findOrCreateValidTeleportPos` (partie calcul) :
/// tente la position XZ à 1024 blocs, cherche un spawn `end_stone` dans le
/// chunk trouvé, sinon renvoie l'origine de l'île `(floor(x+0.5), 75,
/// floor(z+0.5))`. Si un spawn existe, applique déjà `findTallestBlock(...,
/// 16, true)`.
pub fn find_or_create_valid_teleport_pos(
    level: &dyn EndGatewayLevel,
    origin: Pos,
) -> ValidTeleportPos {
    let (x, z) = find_exit_portal_xz_pos_tentative(level, origin);
    let cx = (x / 16.0).floor() as i32;
    let cz = (z / 16.0).floor() as i32;
    match find_valid_spawn_in_chunk(level, cx, cz) {
        Some(spawn) => ValidTeleportPos::Found(find_tallest_block(level, spawn, 16, true)),
        None => ValidTeleportPos::NeedsIsland(island_origin_from_tentative(x, z)),
    }
}

/// `TheEndGatewayBlockEntity.teleportEntity` : position finale côté block
/// entity. Si `exact_teleport`, la cible est `exit_portal` tel quel ; sinon
/// `findExitPosition(level, exit_portal)`. Renvoie la position du bloc et la
/// position de téléportation `(x + 0.5, y, z + 0.5)`.
pub fn resolve_gateway_exit(
    level: &dyn EndGatewayLevel,
    exit_portal: Pos,
    exact_teleport: bool,
) -> (Pos, (f64, f64, f64)) {
    let target = if exact_teleport {
        exit_portal
    } else {
        find_exit_position(level, exit_portal)
    };
    (
        target,
        (
            target.x as f64 + 0.5,
            target.y as f64,
            target.z as f64 + 0.5,
        ),
    )
}
