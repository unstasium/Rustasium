//! Port de `world/level/levelgen/carver/*` (1.20.1) : `WorldCarver`,
//! `CaveWorldCarver`, `CanyonWorldCarver`, `CarvingMask`, `ConfiguredWorldCarver`
//! et `NoiseBasedChunkGenerator.applyCarvers`.
//!
//! Ordre Vanilla (cf. `ChunkStatus`) : `NOISE` → `SURFACE` → **`CARVERS`** →
//! `FEATURES`. `apply_carvers` parcourt les **17×17 chunks** autour du chunk
//! courant (±8, comme Java), rejoue `setLargeFeatureSeed(seed + l, cx, cz)`
//! puis `isStartChunk` pour chaque carver configuré du biome du chunk voisin ;
//! les systèmes dont le point de départ tombe dans un voisin creusent la partie
//! qui recouvre **le chunk courant uniquement** (`carveEllipsoid` borne les
//! écritures au chunk passé), exactement comme Vanilla.
//!
//! Les configs (`configured_carver/cave.json`, `cave_extra_underground.json`,
//! `canyon.json`) sont parsées, pas recodées : probabilité, `y`/`yScale`,
//! rayons, `floor_level`, `lava_level`, tag `replaceable`, forme des canyons.

use std::collections::HashMap;
use std::path::Path;

use serde_json::Value;

use super::block_predicate::resolve_block_name;
use super::blocks::{is_fluid_block, BLOCK_DIRT, BLOCK_GRASS_BLOCK, BLOCK_LAVA, BLOCK_MYCELIUM};
use super::chunk_gen::{Anchor, Heightmaps, OverworldGenerator};
use super::density::Point;
use super::mth;
use super::noise_chunk::NoiseChunk;
use super::rng::{LegacyRandomSource, Rng};
use super::tags;
use super::value_providers::{
    parse_float_provider, parse_height_provider, FloatProvider, HeightProvider, WorldGenContext,
};
use crate::world::block::{block_of_state, default_state};
use crate::world::chunk::{Chunk, CHUNK_SIZE_X};

/// `CarvingMask` : `BitSet` indexé `(x & 15) | (z & 15) << 4 | (y - minY) << 8`.
#[derive(Clone, Debug)]
pub struct CarvingMask {
    min_y: i32,
    height: i32,
    bits: Vec<u64>,
}

impl CarvingMask {
    /// `new CarvingMask(genDepth, minY)`.
    pub fn new(min_y: i32, height: i32) -> Self {
        let count = (256 * height as usize).div_ceil(64);
        Self {
            min_y,
            height,
            bits: vec![0u64; count],
        }
    }

    #[inline]
    fn index(x: i32, y: i32, z: i32) -> usize {
        ((x & 15) | ((z & 15) << 4) | (y << 8)) as usize
    }

    /// `CarvingMask.set(x, y, z)`.
    pub fn set(&mut self, x: i32, y: i32, z: i32) {
        if y < self.min_y || y >= self.min_y + self.height {
            return;
        }
        let idx = Self::index(x, y - self.min_y, z);
        self.bits[idx >> 6] |= 1u64 << (idx & 63);
    }

    /// `CarvingMask.get(x, y, z)`.
    pub fn get(&self, x: i32, y: i32, z: i32) -> bool {
        if y < self.min_y || y >= self.min_y + self.height {
            return false;
        }
        let idx = Self::index(x, y - self.min_y, z);
        self.bits[idx >> 6] & (1u64 << (idx & 63)) != 0
    }

    /// `CarvingMask.stream(ChunkPos)` : positions absolues marquées.
    pub fn stream(&self, chunk_x: i32, chunk_z: i32) -> Vec<(i32, i32, i32)> {
        let mut out = Vec::new();
        for (word_index, word) in self.bits.iter().enumerate() {
            let mut word = *word;
            while word != 0 {
                let bit = word.trailing_zeros();
                word &= word - 1;
                let idx = word_index * 64 + bit as usize;
                let x = (idx & 15) as i32;
                let z = ((idx >> 4) & 15) as i32;
                let y = (idx >> 8) as i32 + self.min_y;
                out.push((chunk_x * 16 + x, y, chunk_z * 16 + z));
            }
        }
        out
    }
}

/// `CaveCarverConfiguration` (champs utiles).
#[derive(Clone, Debug)]
pub struct CaveConfig {
    pub horizontal_radius_multiplier: FloatProvider,
    pub vertical_radius_multiplier: FloatProvider,
    pub floor_level: FloatProvider,
}

/// `CanyonCarverConfiguration.CanyonShapeConfiguration`.
#[derive(Clone, Debug)]
pub struct CanyonShape {
    pub distance_factor: FloatProvider,
    pub thickness: FloatProvider,
    pub width_smoothness: i32,
    pub horizontal_radius_factor: FloatProvider,
    pub vertical_radius_default_factor: f32,
    pub vertical_radius_center_factor: f32,
}

/// `CanyonCarverConfiguration`.
#[derive(Clone, Debug)]
pub struct CanyonConfig {
    pub vertical_rotation: FloatProvider,
    pub shape: CanyonShape,
}

/// Type de carver (`BuiltInRegistries.CARVER`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CarverKind {
    Cave,
    Canyon,
}

/// `ConfiguredWorldCarver` : carver + `CarverConfiguration`.
#[derive(Clone, Debug)]
pub struct ConfiguredCarver {
    pub name: String,
    pub kind: CarverKind,
    pub probability: f32,
    pub y: HeightProvider,
    pub y_scale: FloatProvider,
    pub lava_level: Anchor,
    /// Blocs remplaçables (`replaceable` : tag `overworld_carver_replaceables`).
    pub replaceable: Vec<u16>,
    pub cave: Option<CaveConfig>,
    pub canyon: Option<CanyonConfig>,
}

impl ConfiguredCarver {
    /// Parse un `configured_carver/<nom>.json`.
    pub fn load(root: &Path, name: &str) -> Result<Self, String> {
        let path = root.join("configured_carver").join(format!("{name}.json"));
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("lecture impossible de {} : {}", path.display(), e))?;
        let json: Value = serde_json::from_str(&text)
            .map_err(|e| format!("JSON invalide dans {} : {}", path.display(), e))?;
        Self::parse(name, &json)
    }

    /// Parse le JSON d'un carver configuré.
    pub fn parse(name: &str, json: &Value) -> Result<Self, String> {
        let ty = json
            .get("type")
            .and_then(|t| t.as_str())
            .ok_or("carver sans type")?;
        let short = ty.strip_prefix("minecraft:").unwrap_or(ty);
        let config = json.get("config").ok_or("carver sans config")?;
        let get = |field: &str| -> Result<&Value, String> {
            config
                .get(field)
                .ok_or_else(|| format!("carver {name} : champ {field} manquant"))
        };
        let probability = get("probability")?
            .as_f64()
            .ok_or("probability non numérique")? as f32;
        let y = parse_height_provider(get("y")?)?;
        let y_scale = parse_float_provider(get("yScale")?)?;
        let lava_level = super::chunk_gen::parse_anchor(config.get("lava_level"));
        let replaceable = match config.get("replaceable").and_then(|v| v.as_str()) {
            Some(tag) if tag.starts_with('#') => tags::tag_blocks(tag),
            Some(name) => vec![resolve_block_name(name)?],
            None => tags::tag_blocks("minecraft:overworld_carver_replaceables"),
        };
        let (kind, cave, canyon) = match short {
            "cave" | "nether_cave" => (
                CarverKind::Cave,
                Some(CaveConfig {
                    horizontal_radius_multiplier: parse_float_provider(get(
                        "horizontal_radius_multiplier",
                    )?)?,
                    vertical_radius_multiplier: parse_float_provider(get(
                        "vertical_radius_multiplier",
                    )?)?,
                    floor_level: parse_float_provider(get("floor_level")?)?,
                }),
                None,
            ),
            "canyon" => {
                let shape = get("shape")?;
                let shape = CanyonShape {
                    distance_factor: parse_float_provider(
                        shape
                            .get("distance_factor")
                            .ok_or("shape.distance_factor")?,
                    )?,
                    thickness: parse_float_provider(
                        shape.get("thickness").ok_or("shape.thickness")?,
                    )?,
                    width_smoothness: shape
                        .get("width_smoothness")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(3) as i32,
                    horizontal_radius_factor: parse_float_provider(
                        shape
                            .get("horizontal_radius_factor")
                            .ok_or("shape.horizontal_radius_factor")?,
                    )?,
                    vertical_radius_default_factor: shape
                        .get("vertical_radius_default_factor")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(1.0) as f32,
                    vertical_radius_center_factor: shape
                        .get("vertical_radius_center_factor")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.0) as f32,
                };
                (
                    CarverKind::Canyon,
                    None,
                    Some(CanyonConfig {
                        vertical_rotation: parse_float_provider(get("vertical_rotation")?)?,
                        shape,
                    }),
                )
            }
            other => return Err(format!("carver non supporté : {other}")),
        };
        Ok(Self {
            name: name.to_string(),
            kind,
            probability,
            y,
            y_scale,
            lava_level,
            replaceable,
            cave,
            canyon,
        })
    }

    /// `ConfiguredWorldCarver.isStartChunk(random)`.
    pub fn is_start_chunk(&self, rng: &mut Rng) -> bool {
        rng.next_float() <= self.probability
    }

    /// `ConfiguredWorldCarver.carve(...)`.
    #[allow(clippy::too_many_arguments)]
    pub fn carve(
        &self,
        generator: &OverworldGenerator,
        chunk: &mut Chunk,
        nc: &NoiseChunk,
        rng: &mut Rng,
        ctx: &WorldGenContext,
        heightmaps: &mut Heightmaps,
        chunk_pos: (i32, i32),
        mask: &mut CarvingMask,
    ) {
        match self.kind {
            CarverKind::Cave => {
                self.carve_cave(generator, chunk, nc, rng, ctx, heightmaps, chunk_pos, mask)
            }
            CarverKind::Canyon => {
                self.carve_canyon(generator, chunk, nc, rng, ctx, heightmaps, chunk_pos, mask)
            }
        }
    }

    /// `WorldCarver.getRange()`.
    fn range(&self) -> i32 {
        4
    }

    /// `WorldCarver.canReplaceBlock(config, state)`.
    fn can_replace(&self, state: u16) -> bool {
        self.replaceable.contains(&block_of_state(state))
    }

    /// `WorldCarver.getCarveState(ctx, config, pos, aquifer)`.
    fn get_carve_state(
        &self,
        nc: &NoiseChunk,
        ctx: &WorldGenContext,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<u16> {
        if y <= ctx.resolve(self.lava_level) {
            return Some(default_state(BLOCK_LAVA));
        }
        nc.aquifer
            .compute_substance(Point { x, y, z }, 0.0)
            .map(default_state)
    }

    /// `WorldCarver.carveBlock` (écriture dans `chunk`).
    #[allow(clippy::too_many_arguments)]
    fn carve_block(
        &self,
        generator: &OverworldGenerator,
        chunk: &mut Chunk,
        nc: &NoiseChunk,
        ctx: &WorldGenContext,
        heightmaps: &mut Heightmaps,
        lx: i32,
        y: i32,
        lz: i32,
        was_grass: &mut bool,
    ) -> bool {
        let ly = (y - generator.settings.min_y) as usize;
        let state = chunk.get_state(lx as usize, ly, lz as usize);
        let block = block_of_state(state);
        if block == BLOCK_GRASS_BLOCK || block == BLOCK_MYCELIUM {
            *was_grass = true;
        }
        if !self.can_replace(state) {
            return false;
        }
        let world_x = chunk.chunk_x * CHUNK_SIZE_X as i32 + lx;
        let world_z = chunk.chunk_z * CHUNK_SIZE_X as i32 + lz;
        let Some(carve_state) = self.get_carve_state(nc, ctx, world_x, y, world_z) else {
            return false;
        };
        chunk.set_state(lx as usize, ly, lz as usize, carve_state);
        heightmaps.update(chunk, lx as usize, y, lz as usize);
        if *was_grass {
            // `WorldCarver.carveBlock` : si un bloc au-dessus était de l'herbe,
            // la terre juste en dessous reçoit le matériau de surface du biome.
            let below_y = y - 1;
            let below_ly = (below_y - generator.settings.min_y) as usize;
            let below = chunk.get_state(lx as usize, below_ly, lz as usize);
            if block_of_state(below) == BLOCK_DIRT {
                let water = is_fluid_block(block_of_state(carve_state));
                if let Some(top) = super::surface::top_material(
                    generator,
                    &generator.surface_rule,
                    heightmaps,
                    nc,
                    world_x,
                    below_y,
                    world_z,
                    water,
                ) {
                    chunk.set_state(lx as usize, below_ly, lz as usize, top);
                    heightmaps.update(chunk, lx as usize, below_y, lz as usize);
                }
            }
        }
        true
    }

    /// `WorldCarver.carveEllipsoid`.
    #[allow(clippy::too_many_arguments)]
    fn carve_ellipsoid(
        &self,
        generator: &OverworldGenerator,
        chunk: &mut Chunk,
        nc: &NoiseChunk,
        ctx: &WorldGenContext,
        heightmaps: &mut Heightmaps,
        center_x: f64,
        center_y: f64,
        center_z: f64,
        h_radius: f64,
        v_radius: f64,
        mask: &mut CarvingMask,
        should_skip: &dyn Fn(f64, f64, f64, i32) -> bool,
    ) -> bool {
        let chunk_min_x = chunk.chunk_x * CHUNK_SIZE_X as i32;
        let chunk_min_z = chunk.chunk_z * CHUNK_SIZE_X as i32;
        let middle_x = (chunk_min_x + 8) as f64;
        let middle_z = (chunk_min_z + 8) as f64;
        let d2 = 16.0 + h_radius * 2.0;
        if (center_x - middle_x).abs() > d2 || (center_z - middle_z).abs() > d2 {
            return false;
        }
        let i = chunk_min_x;
        let j = chunk_min_z;
        let k = (mth::floor(center_x - h_radius) - i - 1).max(0);
        let l = (mth::floor(center_x + h_radius) - i).min(15);
        let min_gen_y = generator.settings.min_y;
        let i1 = (mth::floor(center_y - v_radius) - 1).max(min_gen_y + 1);
        let j1 = 7;
        let k1 = (mth::floor(center_y + v_radius) + 1)
            .min(min_gen_y + generator.settings.height - 1 - j1);
        let l1 = (mth::floor(center_z - h_radius) - j - 1).max(0);
        let i2 = (mth::floor(center_z + h_radius) - j).min(15);
        let mut flag = false;
        for j2 in k..=l {
            let k2 = chunk_min_x + j2;
            let d3 = (k2 as f64 + 0.5 - center_x) / h_radius;
            for l2 in l1..=i2 {
                let i3 = chunk_min_z + l2;
                let d4 = (i3 as f64 + 0.5 - center_z) / h_radius;
                if d3 * d3 + d4 * d4 >= 1.0 {
                    continue;
                }
                let mut was_grass = false;
                let mut j3 = k1;
                while j3 > i1 {
                    let d5 = (j3 as f64 - 0.5 - center_y) / v_radius;
                    if !should_skip(d3, d5, d4, j3) && !mask.get(j2, j3, l2) {
                        mask.set(j2, j3, l2);
                        flag |= self.carve_block(
                            generator,
                            chunk,
                            nc,
                            ctx,
                            heightmaps,
                            j2,
                            j3,
                            l2,
                            &mut was_grass,
                        );
                    }
                    j3 -= 1;
                }
            }
        }
        flag
    }

    /// `WorldCarver.canReach`.
    fn can_reach(
        chunk_pos: (i32, i32),
        x: f64,
        z: f64,
        from_index: i32,
        to_index: i32,
        thickness: f32,
    ) -> bool {
        let d0 = (chunk_pos.0 * 16 + 8) as f64;
        let d1 = (chunk_pos.1 * 16 + 8) as f64;
        let d2 = x - d0;
        let d3 = z - d1;
        let d4 = (to_index - from_index) as f64;
        let d5 = (thickness + 2.0 + 16.0) as f64;
        d2 * d2 + d3 * d3 - d4 * d4 <= d5 * d5
    }

    /// `CaveWorldCarver.carve`.
    #[allow(clippy::too_many_arguments)]
    fn carve_cave(
        &self,
        generator: &OverworldGenerator,
        chunk: &mut Chunk,
        nc: &NoiseChunk,
        rng: &mut Rng,
        ctx: &WorldGenContext,
        heightmaps: &mut Heightmaps,
        chunk_pos: (i32, i32),
        mask: &mut CarvingMask,
    ) {
        let cave = self.cave.as_ref().expect("config cave");
        let i = (self.range() * 2 - 1) * 16;
        let inner = rng.next_int_bounded(15);
        let middle = rng.next_int_bounded(inner + 1);
        let j = rng.next_int_bounded(middle + 1);
        for _ in 0..j {
            let d0 = (chunk_pos.0 * 16 + rng.next_int_bounded(16)) as f64;
            let d1 = self.y.sample(rng, ctx) as f64;
            let d2 = (chunk_pos.1 * 16 + rng.next_int_bounded(16)) as f64;
            let d3 = cave.horizontal_radius_multiplier.sample(rng) as f64;
            let d4 = cave.vertical_radius_multiplier.sample(rng) as f64;
            let d5 = cave.floor_level.sample(rng) as f64;
            let should_skip =
                move |a: f64, b: f64, c: f64, _y: i32| b <= d5 || a * a + b * b + c * c >= 1.0;
            let mut l = 1;
            if rng.next_int_bounded(4) == 0 {
                let d6 = self.y_scale.sample(rng) as f64;
                let f1 = 1.0 + rng.next_float() * 6.0;
                self.create_room(
                    generator,
                    chunk,
                    nc,
                    ctx,
                    heightmaps,
                    d0,
                    d1,
                    d2,
                    f1,
                    d6,
                    mask,
                    &should_skip,
                );
                l += rng.next_int_bounded(4);
            }
            for _ in 0..l {
                let f = rng.next_float() * std::f32::consts::TAU;
                let f3 = (rng.next_float() - 0.5) / 4.0;
                let f2 = self.get_thickness(rng);
                let i1 = i - rng.next_int_bounded(i / 4);
                let seed = rng.next_long();
                self.create_tunnel(
                    generator,
                    chunk,
                    nc,
                    ctx,
                    heightmaps,
                    seed,
                    d0,
                    d1,
                    d2,
                    d3,
                    d4,
                    f2,
                    f,
                    f3,
                    0,
                    i1,
                    1.0,
                    mask,
                    &should_skip,
                );
            }
        }
    }

    /// `CaveWorldCarver.getThickness`.
    fn get_thickness(&self, rng: &mut Rng) -> f32 {
        let mut f = rng.next_float() * 2.0 + rng.next_float();
        if rng.next_int_bounded(10) == 0 {
            f *= rng.next_float() * rng.next_float() * 3.0 + 1.0;
        }
        f
    }

    /// `CaveWorldCarver.createRoom`.
    #[allow(clippy::too_many_arguments)]
    fn create_room(
        &self,
        generator: &OverworldGenerator,
        chunk: &mut Chunk,
        nc: &NoiseChunk,
        ctx: &WorldGenContext,
        heightmaps: &mut Heightmaps,
        x: f64,
        y: f64,
        z: f64,
        radius: f32,
        y_scale: f64,
        mask: &mut CarvingMask,
        should_skip: &dyn Fn(f64, f64, f64, i32) -> bool,
    ) {
        // `1.5 + Mth.sin((float)Math.PI / 2F) * radius` (= 1.5 + radius).
        let d0 = 1.5 + (mth::sin(std::f32::consts::FRAC_PI_2) * radius) as f64;
        let d1 = d0 * y_scale;
        self.carve_ellipsoid(
            generator,
            chunk,
            nc,
            ctx,
            heightmaps,
            x + 1.0,
            y,
            z,
            d0,
            d1,
            mask,
            should_skip,
        );
    }

    /// `CaveWorldCarver.createTunnel` (récursif).
    #[allow(clippy::too_many_arguments)]
    fn create_tunnel(
        &self,
        generator: &OverworldGenerator,
        chunk: &mut Chunk,
        nc: &NoiseChunk,
        ctx: &WorldGenContext,
        heightmaps: &mut Heightmaps,
        seed: i64,
        mut x: f64,
        mut y: f64,
        mut z: f64,
        horizontal_radius: f64,
        vertical_radius: f64,
        thickness: f32,
        mut yaw: f32,
        mut pitch: f32,
        from_index: i32,
        to_index: i32,
        y_scale: f64,
        mask: &mut CarvingMask,
        should_skip: &dyn Fn(f64, f64, f64, i32) -> bool,
    ) {
        let mut randomsource = Rng::legacy_seed(seed);
        let i = randomsource.next_int_bounded(to_index / 2) + to_index / 4;
        let flag = randomsource.next_int_bounded(6) == 0;
        let mut f = 0.0f32;
        let mut f1 = 0.0f32;
        let mut j = from_index;
        while j < to_index {
            let d0 = 1.5
                + (mth::sin(std::f32::consts::PI * j as f32 / to_index as f32) * thickness) as f64;
            let d1 = d0 * y_scale;
            let f2 = mth::cos(pitch);
            x += (mth::cos(yaw) * f2) as f64;
            y += mth::sin(pitch) as f64;
            z += (mth::sin(yaw) * f2) as f64;
            pitch *= if flag { 0.92 } else { 0.7 };
            pitch += f1 * 0.1;
            yaw += f * 0.1;
            f1 *= 0.9;
            f *= 0.75;
            f1 += (randomsource.next_float() - randomsource.next_float())
                * randomsource.next_float()
                * 2.0;
            f += (randomsource.next_float() - randomsource.next_float())
                * randomsource.next_float()
                * 4.0;
            if j == i && thickness > 1.0 {
                // Java évalue les arguments de gauche à droite : `nextLong`
                // puis `nextFloat` pour chacun des deux embranchements.
                let seed1 = randomsource.next_long();
                let r1 = randomsource.next_float() * 0.5 + 0.5;
                let seed2 = randomsource.next_long();
                let r2 = randomsource.next_float() * 0.5 + 0.5;
                self.create_tunnel(
                    generator,
                    chunk,
                    nc,
                    ctx,
                    heightmaps,
                    seed1,
                    x,
                    y,
                    z,
                    horizontal_radius,
                    vertical_radius,
                    r1,
                    yaw - std::f32::consts::FRAC_PI_2,
                    pitch / 3.0,
                    j,
                    to_index,
                    1.0,
                    mask,
                    should_skip,
                );
                self.create_tunnel(
                    generator,
                    chunk,
                    nc,
                    ctx,
                    heightmaps,
                    seed2,
                    x,
                    y,
                    z,
                    horizontal_radius,
                    vertical_radius,
                    r2,
                    yaw + std::f32::consts::FRAC_PI_2,
                    pitch / 3.0,
                    j,
                    to_index,
                    1.0,
                    mask,
                    should_skip,
                );
                return;
            }
            if randomsource.next_int_bounded(4) != 0 {
                if !Self::can_reach((chunk.chunk_x, chunk.chunk_z), x, z, j, to_index, thickness) {
                    return;
                }
                self.carve_ellipsoid(
                    generator,
                    chunk,
                    nc,
                    ctx,
                    heightmaps,
                    x,
                    y,
                    z,
                    d0 * horizontal_radius,
                    d1 * vertical_radius,
                    mask,
                    should_skip,
                );
            }
            j += 1;
        }
    }

    /// `CanyonWorldCarver.carve`.
    #[allow(clippy::too_many_arguments)]
    fn carve_canyon(
        &self,
        generator: &OverworldGenerator,
        chunk: &mut Chunk,
        nc: &NoiseChunk,
        rng: &mut Rng,
        ctx: &WorldGenContext,
        heightmaps: &mut Heightmaps,
        chunk_pos: (i32, i32),
        mask: &mut CarvingMask,
    ) {
        let canyon = self.canyon.as_ref().expect("config canyon");
        let i = (self.range() * 2 - 1) * 16;
        let d0 = (chunk_pos.0 * 16 + rng.next_int_bounded(16)) as f64;
        let j = self.y.sample(rng, ctx);
        let d1 = (chunk_pos.1 * 16 + rng.next_int_bounded(16)) as f64;
        let f = rng.next_float() * std::f32::consts::TAU;
        let f1 = canyon.vertical_rotation.sample(rng);
        let d2 = self.y_scale.sample(rng) as f64;
        let f2 = canyon.shape.thickness.sample(rng);
        let k = (i as f32 * canyon.shape.distance_factor.sample(rng)) as i32;
        let seed = rng.next_long();
        self.do_carve_canyon(
            generator, chunk, nc, ctx, heightmaps, seed, d0, j as f64, d1, f2, f, f1, 0, k, d2,
            mask,
        );
    }

    /// `CanyonWorldCarver.doCarve`.
    #[allow(clippy::too_many_arguments)]
    fn do_carve_canyon(
        &self,
        generator: &OverworldGenerator,
        chunk: &mut Chunk,
        nc: &NoiseChunk,
        ctx: &WorldGenContext,
        heightmaps: &mut Heightmaps,
        seed: i64,
        mut x: f64,
        mut y: f64,
        mut z: f64,
        thickness: f32,
        mut yaw: f32,
        mut pitch: f32,
        from_index: i32,
        to_index: i32,
        y_scale: f64,
        mask: &mut CarvingMask,
    ) {
        let canyon = self.canyon.as_ref().expect("config canyon");
        let mut randomsource = Rng::legacy_seed(seed);
        let afloat = self.init_width_factors(ctx, canyon, &mut randomsource);
        let mut f = 0.0f32;
        let mut f1 = 0.0f32;
        for i in from_index..to_index {
            let d0 = 1.5
                + (mth::sin(i as f32 * std::f32::consts::PI / to_index as f32) * thickness) as f64;
            let mut d1 = d0 * y_scale;
            let d0 = d0
                * canyon
                    .shape
                    .horizontal_radius_factor
                    .sample(&mut randomsource) as f64;
            d1 = self.update_vertical_radius(
                canyon,
                &mut randomsource,
                d1,
                to_index as f32,
                i as f32,
            );
            let f2 = mth::cos(pitch);
            let f3 = mth::sin(pitch);
            x += (mth::cos(yaw) * f2) as f64;
            y += f3 as f64;
            z += (mth::sin(yaw) * f2) as f64;
            pitch *= 0.7;
            pitch += f1 * 0.05;
            yaw += f * 0.05;
            f1 *= 0.8;
            f *= 0.5;
            f1 += (randomsource.next_float() - randomsource.next_float())
                * randomsource.next_float()
                * 2.0;
            f += (randomsource.next_float() - randomsource.next_float())
                * randomsource.next_float()
                * 4.0;
            if randomsource.next_int_bounded(4) != 0 {
                if !Self::can_reach((chunk.chunk_x, chunk.chunk_z), x, z, i, to_index, thickness) {
                    return;
                }
                let width_factors = afloat.clone();
                let skip = move |a: f64, b: f64, c: f64, y_pos: i32| {
                    let index = (y_pos - ctx.min_y - 1).max(0) as usize;
                    let w = width_factors.get(index).copied().unwrap_or(1.0) as f64;
                    (a * a + c * c) * w + b * b / 6.0 >= 1.0
                };
                self.carve_ellipsoid(
                    generator, chunk, nc, ctx, heightmaps, x, y, z, d0, d1, mask, &skip,
                );
            }
        }
    }

    /// `CanyonWorldCarver.initWidthFactors`.
    fn init_width_factors(
        &self,
        ctx: &WorldGenContext,
        canyon: &CanyonConfig,
        rng: &mut Rng,
    ) -> Vec<f32> {
        let i = ctx.height as usize;
        let mut afloat = vec![0.0f32; i];
        let mut f = 1.0f32;
        for (j, slot) in afloat.iter_mut().enumerate() {
            if j == 0 || rng.next_int_bounded(canyon.shape.width_smoothness) == 0 {
                f = 1.0 + rng.next_float() * rng.next_float();
            }
            *slot = f * f;
        }
        afloat
    }

    /// `CanyonWorldCarver.updateVerticalRadius`.
    fn update_vertical_radius(
        &self,
        canyon: &CanyonConfig,
        rng: &mut Rng,
        vertical_radius: f64,
        to_index: f32,
        index: f32,
    ) -> f64 {
        let f = 1.0 - mth::abs_f(0.5 - index / to_index) * 2.0;
        let f1 = canyon.shape.vertical_radius_default_factor
            + canyon.shape.vertical_radius_center_factor * f;
        // `Mth.randomBetween(random, 0.75F, 1.0F)`.
        f1 as f64 * vertical_radius * (0.75 + rng.next_float() * 0.25) as f64
    }
}

/// Registre des carvers configurés.
///
/// Les listes par biome sont résolues en **index** au chargement du générateur
/// (`OverworldGenerator::carver_lists`), ce qui remplace les recherches
/// `HashMap<String, _>` répétées pour chaque biome des 17×17 chunks voisins de
/// `apply_carvers` par un accès direct `Vec[index]`. `by_name` reste disponible
/// pour les appelants qui partent d'un nom de registre.
#[derive(Default)]
pub struct CarverRegistry {
    carvers: Vec<ConfiguredCarver>,
    by_name: HashMap<String, usize, std::hash::BuildHasherDefault<crate::world::world::ChunkHasher>>,
}

impl CarverRegistry {
    /// Charge `configured_carver/<nom>.json` pour les noms donnés.
    pub fn load(root: &Path, names: &[&str]) -> Result<Self, String> {
        let mut carvers = Vec::with_capacity(names.len());
        let mut by_name = HashMap::default();
        for name in names {
            let carver = ConfiguredCarver::load(root, name)?;
            let index = carvers.len();
            by_name.insert(format!("minecraft:{name}"), index);
            carvers.push(carver);
        }
        Ok(Self { carvers, by_name })
    }

    /// Carver par nom de registre (`minecraft:cave`, …).
    pub fn get(&self, name: &str) -> Option<&ConfiguredCarver> {
        self.by_name
            .get(name)
            .and_then(|&index| self.carvers.get(index))
    }

    /// Index d'un carver par nom de registre (pour résoudre les listes par
    /// biome une seule fois).
    #[inline]
    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.by_name.get(name).copied()
    }

    /// Carver par index résolu (`carver_lists`).
    #[inline]
    pub fn get_by_index(&self, index: usize) -> Option<&ConfiguredCarver> {
        self.carvers.get(index)
    }

    pub fn len(&self) -> usize {
        self.carvers.len()
    }
}

/// `NoiseBasedChunkGenerator.applyCarvers(region, worldSeed, …, chunk, AIR)`.
///
/// Les 289 chunks voisins (±8) sont parcourus ; pour chaque carver du biome du
/// voisin, `setLargeFeatureSeed(seed + l, cx, cz)` puis `isStartChunk`, et si le
/// carver démarre, le système est creusé dans `chunk` (borné au chunk courant).
pub fn apply_carvers(
    generator: &OverworldGenerator,
    chunk: &mut Chunk,
    nc: &NoiseChunk,
    world_seed: i64,
) -> CarvingMask {
    let settings = generator.settings;
    // Les heightmaps pré-features sont primées (comme Java à la fin de NOISE)
    // et mises à jour par les écritures de `carveBlock` (`ProtoChunk.setBlockState`).
    let mut heightmaps = Heightmaps::prime(chunk, settings.min_y);
    apply_carvers_with_heightmaps(generator, chunk, nc, world_seed, &mut heightmaps)
}

/// Variante de [`apply_carvers`] réutilisant les heightmaps déjà maintenues
/// par les passes NOISE et SURFACE (`Heightmap.primeHeightmaps` à la fin de
/// NOISE puis `setBlockState` de SURFACE, qui met à jour les six cartes) :
/// identiques bit à bit à un `Heightmaps::prime` refait sur le chunk courant,
/// sans le second balayage complet des 256 colonnes.
pub fn apply_carvers_with_heightmaps(
    generator: &OverworldGenerator,
    chunk: &mut Chunk,
    nc: &NoiseChunk,
    world_seed: i64,
    heightmaps: &mut Heightmaps,
) -> CarvingMask {
    let settings = generator.settings;
    let ctx = WorldGenContext {
        min_y: settings.min_y,
        height: settings.height,
    };
    let mut mask = CarvingMask::new(settings.min_y, settings.height);
    let chunk_pos = (chunk.chunk_x, chunk.chunk_z);
    let mut rng = Rng::legacy_seed(0);
    for j in -8..=8 {
        for k in -8..=8 {
            let cx = chunk_pos.0 + j;
            let cz = chunk_pos.1 + k;
            let min_x = cx * 16;
            let min_z = cz * 16;
            // `biome_at_quart_cached` : mêmes valeurs que `biome_at_quart`,
            // cache thread-local mutualisé avec surface/décoration (les 17×17
            // quarts voisins se recoupent d'un chunk à l'autre).
            let biome = generator.biome_at_quart_cached(min_x >> 2, 0, min_z >> 2);
            let carvers = generator.carvers_of_biome(biome);
            let mut l = 0i64;
            for &carver_index in carvers {
                let Some(carver) = generator.carvers.get_by_index(carver_index) else {
                    continue;
                };
                // `WorldgenRandom.setLargeFeatureSeed(seed + l, cx, cz)`.
                let feature_seed = world_seed.wrapping_add(l);
                rng.set_seed(feature_seed);
                let i = rng.next_long();
                let jj = rng.next_long();
                let seed =
                    (cx as i64).wrapping_mul(i) ^ (cz as i64).wrapping_mul(jj) ^ feature_seed;
                rng.set_seed(seed);
                if carver.is_start_chunk(&mut rng) {
                    carver.carve(
                        generator,
                        chunk,
                        nc,
                        &mut rng,
                        &ctx,
                        heightmaps,
                        (cx, cz),
                        &mut mask,
                    );
                }
                l += 1;
            }
        }
    }
    mask
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsing_carver_configs() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let root = Path::new(super::super::router::DEFAULT_DATA_ROOT);
        for name in ["cave", "cave_extra_underground", "canyon"] {
            let carver = ConfiguredCarver::load(root, name).expect("carver");
            assert!(carver.probability > 0.0 && carver.probability < 1.0);
            assert!(!carver.replaceable.is_empty(), "tag replaceable vide");
            match name {
                "canyon" => assert!(carver.canyon.is_some()),
                _ => assert!(carver.cave.is_some()),
            }
        }
    }

    #[test]
    fn carver_registry_index_et_get_par_nom() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let root = Path::new(super::super::router::DEFAULT_DATA_ROOT);
        let names = ["cave", "cave_extra_underground", "canyon"];
        let reg = CarverRegistry::load(root, &names).expect("carvers");
        assert_eq!(reg.len(), names.len());
        for (i, name) in names.iter().enumerate() {
            let key = format!("minecraft:{name}");
            assert_eq!(reg.index_of(&key), Some(i));
            let by_name = reg.get(&key).expect("get par nom");
            let by_idx = reg.get_by_index(i).expect("get par index");
            assert_eq!(by_name.name, *name);
            assert_eq!(by_name.name, by_idx.name);
            assert_eq!(by_name.probability.to_bits(), by_idx.probability.to_bits());
        }
        assert_eq!(reg.index_of("minecraft:absent"), None);
        assert!(reg.get_by_index(names.len()).is_none());
    }

    /// **Mesure reproductible** (`#[ignore]`) : 1 000 000 de résolutions de
    /// carver par biome (motif `apply_carvers` : 17×17 voisins × 2 carvers) —
    /// ancienne table `HashMap<String, usize>` SipHash contre index résolus.
    #[test]
    #[ignore]
    fn bench_carver_lookup_name_vs_index() {
        let names = [
            "minecraft:cave".to_string(),
            "minecraft:cave_extra_underground".to_string(),
            "minecraft:canyon".to_string(),
        ];
        let mut old: HashMap<String, usize> = HashMap::new();
        for (i, n) in names.iter().enumerate() {
            old.insert(n.clone(), i);
        }
        let indices = [0usize, 1usize];
        let lookups = 289 * 2 * 2000usize;
        let t0 = std::time::Instant::now();
        let mut acc = 0usize;
        for i in 0..lookups {
            let name = &names[i % 2];
            acc += old.get(name).copied().unwrap_or(0);
        }
        let old_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let t1 = std::time::Instant::now();
        let mut acc2 = 0usize;
        for i in 0..lookups {
            acc2 += indices[i % 2];
        }
        let new_ms = t1.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(acc, acc2);
        println!(
            "[CARVER-LOOKUP-BENCH] {lookups} résolutions : HashMap SipHash {old_ms:.2} ms, index résolu {new_ms:.2} ms, gain ×{:.2}",
            old_ms / new_ms.max(1e-9)
        );
    }

    #[test]
    fn carving_mask_round_trip() {
        let mut mask = CarvingMask::new(-64, 384);
        assert!(!mask.get(3, 10, 4));
        mask.set(3, 10, 4);
        assert!(mask.get(3, 10, 4));
        assert!(!mask.get(4, 10, 4));
        let stream = mask.stream(2, -3);
        assert_eq!(stream, vec![(2 * 16 + 3, 10, -3 * 16 + 4)]);
    }
}
