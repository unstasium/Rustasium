//! Équivalent de `NoiseBasedChunkGenerator` (1.20.1) : `fillFromNoise` (densité
//! + aquifères + filons), `getBaseHeight` (`iterateNoiseColumn`), règles de
//! gradient vertical extraites du `surface_rule` et passes SURFACE/CARVERS.
//!
//! Une instance sert **une dimension** (`OverworldGenerator::load_dimension`) :
//! `noise_settings/<preset>.json` (Overworld : min_y -64/hauteur 384/pierre ;
//! Nether P7 : min_y 0/hauteur 128/netherrack, `legacy_random_source`),
//! preset de biomes, carvers, features et structures de ses biomes.

use std::collections::HashMap;
use std::hash::BuildHasherDefault;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use serde_json::Value;

use super::aquifer::GlobalFluidPicker;
use super::biome::{
    biome_registry, parse_parameter_point, target, BiomeId, BiomeSource, ClimateSampler,
    ParameterPoint,
};
use super::blocks::{
    is_fluid_block, surface_block_fallback, BLOCK_AIR, BLOCK_BEDROCK, BLOCK_DEEPSLATE, BLOCK_LAVA,
    BLOCK_STONE, BLOCK_WATER,
};
use super::density::Point;
use super::dimension::{Dimension, WorldPreset};
use super::noise_chunk::NoiseChunk;
use super::rng::{obfuscate_seed, PositionalFactory, RngLike};
use super::router::{NoiseFactory, NoiseRouter, NoiseSettings, DEFAULT_DATA_ROOT};
use super::surface::{build_surface, SurfaceRule, SurfaceSystem};
use crate::world::block::{block_of_state, default_state, is_air_state};
use crate::world::world::ChunkHasher;
use crate::world::chunk::{Chunk, CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};

/// `VerticalAnchor` (résolution du y absolu).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    Absolute(i32),
    AboveBottom(i32),
    BelowTop(i32),
}

impl Anchor {
    /// `VerticalAnchor.resolveY(WorldGenerationContext)`.
    pub fn resolve_y(&self, min_gen_y: i32, gen_depth: i32) -> i32 {
        match self {
            Anchor::Absolute(y) => *y,
            Anchor::AboveBottom(offset) => min_gen_y + offset,
            Anchor::BelowTop(offset) => gen_depth - 1 + min_gen_y - offset,
        }
    }
}

/// Règle `SurfaceRules.verticalGradient` + `result_state` associée.
#[derive(Clone, Debug)]
pub struct VerticalGradientRule {
    pub random_name: String,
    pub true_at_and_below: Anchor,
    pub false_at_and_above: Anchor,
    pub block_name: String,
    /// ID Prismarine résolu du bloc posé par la règle.
    pub block_id: u16,
    /// Règle enveloppée dans un `not` (miroir de `bedrock_roof` du Nether) :
    /// le test est inversé (`!vertical_gradient`).
    pub inverted: bool,
}

impl VerticalGradientRule {
    /// `VerticalGradientConditionSource.test(ctx)` (inversion comprise).
    pub fn test(
        &self,
        random: &PositionalFactory,
        x: i32,
        y: i32,
        z: i32,
        min_y: i32,
        height: i32,
    ) -> bool {
        self.test_lazy(|| random.clone(), x, y, z, min_y, height)
    }

    /// Comme [`Self::test`], mais ne résout la fabrique positionnelle que dans
    /// la bande de transition `i < y < j` où un tirage aléatoire est réellement
    /// consommé (`true` en dessous, `false` au-dessus, sans RNG). Le résultat
    /// et les tirages sont identiques à [`Self::test`].
    #[inline]
    pub fn test_lazy<F: FnOnce() -> PositionalFactory>(
        &self,
        random: F,
        x: i32,
        y: i32,
        z: i32,
        min_y: i32,
        height: i32,
    ) -> bool {
        let i = self.true_at_and_below.resolve_y(min_y, height);
        let j = self.false_at_and_above.resolve_y(min_y, height);
        let value = if y <= i {
            true
        } else if y >= j {
            false
        } else {
            let d0 = mth_map(y as f64, i as f64, j as f64, 1.0, 0.0);
            let factory = random();
            (factory.at(x, y, z).next_float() as f64) < d0
        };
        value != self.inverted
    }
}

/// `NoiseGeneratorSettings` (champs utiles à P2b/P2c/P7).
#[derive(Clone, Debug)]
pub struct NoiseGeneratorSettings {
    pub sea_level: i32,
    pub aquifers_enabled: bool,
    pub ore_veins_enabled: bool,
    pub use_legacy_random_source: bool,
    /// `NoiseGeneratorSettings.disableMobGeneration()` (JSON
    /// `disable_mob_generation`, vrai pour l'End) : coupe
    /// `ChunkGenerator.spawnOriginalMobs` à la génération du chunk.
    pub disable_mob_generation: bool,
    pub default_block: String,
    pub default_fluid: String,
    pub spawn_target: Vec<ParameterPoint>,
    pub bedrock_floor: Option<VerticalGradientRule>,
    /// Toit de bedrock du Nether (`not` + `vertical_gradient` `bedrock_roof`).
    pub bedrock_roof: Option<VerticalGradientRule>,
    pub deepslate: Option<VerticalGradientRule>,
    /// Toutes les règles `vertical_gradient` du `surface_rule` (y compris
    /// inversées), dans l'ordre de l'arbre.
    pub gradient_rules: Vec<VerticalGradientRule>,
    /// Arbre `surface_rule` brut (parsé par `surface::SurfaceRuleParser`).
    pub surface_rule_json: Value,
}

impl NoiseGeneratorSettings {
    /// Charge `noise_settings/<preset>.json`.
    pub fn load(root: &Path, preset: &str) -> Result<Self, String> {
        let path = root.join("noise_settings").join(format!("{}.json", preset));
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("lecture impossible de {} : {}", path.display(), e))?;
        let json: Value = serde_json::from_str(&text)
            .map_err(|e| format!("JSON invalide dans {} : {}", path.display(), e))?;

        let name_of = |field: &str| -> Result<String, String> {
            json.get(field)
                .and_then(|v| v.get("Name"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .ok_or_else(|| format!("{}: champ {} sans Name", path.display(), field))
        };
        let spawn_target = json
            .get("spawn_target")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .map(parse_parameter_point)
                    .collect::<Result<Vec<_>, _>>()
            })
            .transpose()?
            .unwrap_or_default();
        let mut gradient_rules = Vec::new();
        if let Some(rule) = json.get("surface_rule") {
            collect_vertical_gradients(rule, &mut gradient_rules);
        }
        let surface_rule_json = json
            .get("surface_rule")
            .cloned()
            .ok_or("surface_rule manquant")?;
        // IDs résolus une fois (bedrock/deepslate ont des replis connus).
        for rule in &mut gradient_rules {
            rule.block_id = resolve_block(
                &rule.block_name,
                match rule.block_name.as_str() {
                    "minecraft:bedrock" => BLOCK_BEDROCK,
                    "minecraft:deepslate" => BLOCK_DEEPSLATE,
                    _ => BLOCK_STONE,
                },
            );
        }
        Ok(Self {
            sea_level: json
                .get("sea_level")
                .and_then(|v| v.as_i64())
                .ok_or("sea_level manquant")? as i32,
            aquifers_enabled: json
                .get("aquifers_enabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(true),
            ore_veins_enabled: json
                .get("ore_veins_enabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(true),
            use_legacy_random_source: json
                .get("legacy_random_source")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            disable_mob_generation: json
                .get("disable_mob_generation")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            default_block: name_of("default_block")?,
            default_fluid: name_of("default_fluid")?,
            spawn_target,
            bedrock_floor: gradient_rules
                .iter()
                .find(|r| r.block_name == "minecraft:bedrock" && !r.inverted)
                .cloned(),
            bedrock_roof: gradient_rules
                .iter()
                .find(|r| r.block_name == "minecraft:bedrock" && r.inverted)
                .cloned(),
            deepslate: gradient_rules
                .iter()
                .find(|r| r.block_name == "minecraft:deepslate")
                .cloned(),
            gradient_rules,
            surface_rule_json,
        })
    }
}

/// Parcours récursif de `surface_rule` : collecte les conditions
/// `vertical_gradient` dont le `then_run` pose un bloc, y compris celles
/// enveloppées dans un `not` (toit de bedrock du Nether).
fn collect_vertical_gradients(v: &Value, out: &mut Vec<VerticalGradientRule>) {
    collect_vertical_gradients_inner(v, false, out);
}

fn collect_vertical_gradients_inner(
    v: &Value,
    inverted: bool,
    out: &mut Vec<VerticalGradientRule>,
) {
    match v {
        Value::Object(o) => {
            if let (Some(cond), Some(then)) = (o.get("if_true"), o.get("then_run")) {
                try_push_vertical_gradient(cond, then, inverted, out);
            }
            for (_, child) in o {
                collect_vertical_gradients_inner(child, inverted, out);
            }
        }
        Value::Array(a) => {
            for child in a {
                collect_vertical_gradients_inner(child, inverted, out);
            }
        }
        _ => {}
    }
}

/// Ajoute la règle d'une condition `vertical_gradient` (ou de la condition
/// `not` qui l'enveloppe : `bedrock_roof` du Nether) si son `then_run` pose un
/// bloc. Pour un `not`, le bloc vient du `then_run` **extérieur** (celui de la
/// condition `not`).
fn try_push_vertical_gradient(
    cond: &Value,
    then: &Value,
    inverted: bool,
    out: &mut Vec<VerticalGradientRule>,
) {
    match cond.get("type").and_then(|t| t.as_str()) {
        Some("minecraft:vertical_gradient") => {
            let random_name = cond
                .get("random_name")
                .and_then(|t| t.as_str())
                .unwrap_or("minecraft:gradient");
            let block_name = then
                .get("result_state")
                .and_then(|s| s.get("Name"))
                .and_then(|n| n.as_str())
                .unwrap_or("");
            if !block_name.is_empty() {
                out.push(VerticalGradientRule {
                    random_name: random_name.to_string(),
                    true_at_and_below: parse_anchor(cond.get("true_at_and_below")),
                    false_at_and_above: parse_anchor(cond.get("false_at_and_above")),
                    block_name: block_name.to_string(),
                    block_id: 0,
                    inverted,
                });
            }
        }
        Some("minecraft:not") => {
            if let Some(inner) = cond.get("invert") {
                try_push_vertical_gradient(inner, then, !inverted, out);
            }
        }
        _ => {}
    }
}

/// `VerticalAnchor` JSON (`absolute` / `above_bottom` / `below_top`).
pub(crate) fn parse_anchor(v: Option<&Value>) -> Anchor {
    let Some(Value::Object(o)) = v else {
        return Anchor::Absolute(0);
    };
    if let Some(y) = o.get("absolute").and_then(|v| v.as_i64()) {
        Anchor::Absolute(y as i32)
    } else if let Some(offset) = o.get("above_bottom").and_then(|v| v.as_i64()) {
        Anchor::AboveBottom(offset as i32)
    } else if let Some(offset) = o.get("below_top").and_then(|v| v.as_i64()) {
        Anchor::BelowTop(offset as i32)
    } else {
        Anchor::Absolute(0)
    }
}

/// Résout un nom de bloc (`minecraft:stone`) en ID Prismarine, avec repli.
fn resolve_block(name: &str, fallback: u16) -> u16 {
    let short = name.strip_prefix("minecraft:").unwrap_or(name);
    crate::minecraft_data::id_by_name(short).unwrap_or(fallback)
}

/// `Mth.map` (sans clamp).
fn mth_map(v: f64, from: f64, to: f64, from_value: f64, to_value: f64) -> f64 {
    from_value + (v - from) * (to_value - from_value) / (to - from)
}

// ─────────────────────────────────────────────────────────────────────────────
// Heightmaps (P2c) — `Heightmap.Types.WORLD_SURFACE_WG` / `OCEAN_FLOOR_WG`
// ─────────────────────────────────────────────────────────────────────────────

/// Types de heightmap nécessaires au worldgen (cf. `Heightmap.Types`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HeightmapKind {
    /// `WORLD_SURFACE_WG` : premier bloc non-air (`Heightmap.NOT_AIR`).
    WorldSurfaceWg,
    /// `OCEAN_FLOOR_WG` : premier bloc « solide » (`blocksMotion`, les fluides
    /// ne comptent pas).
    OceanFloorWg,
    /// `WORLD_SURFACE` : `NOT_AIR` (post-features).
    WorldSurface,
    /// `OCEAN_FLOOR` : `blocksMotion` (post-features).
    OceanFloor,
    /// `MOTION_BLOCKING` : solide **ou** fluide.
    MotionBlocking,
    /// `MOTION_BLOCKING_NO_LEAVES` : `MOTION_BLOCKING` sans les feuilles.
    MotionBlockingNoLeaves,
}

impl HeightmapKind {
    /// Index du tableau correspondant dans [`Heightmaps`].
    fn index(self) -> usize {
        match self {
            HeightmapKind::WorldSurfaceWg => 0,
            HeightmapKind::OceanFloorWg => 1,
            HeightmapKind::WorldSurface => 2,
            HeightmapKind::OceanFloor => 3,
            HeightmapKind::MotionBlocking => 4,
            HeightmapKind::MotionBlockingNoLeaves => 5,
        }
    }

    /// Prédicat `Heightmap.Types.isOpaque` du type.
    fn is_opaque(self, state: u16) -> bool {
        match self {
            HeightmapKind::WorldSurfaceWg | HeightmapKind::WorldSurface => !is_air_state(state),
            HeightmapKind::OceanFloorWg | HeightmapKind::OceanFloor => {
                is_motion_blocking_state(state)
            }
            HeightmapKind::MotionBlocking => {
                is_motion_blocking_state(state)
                    || is_fluid_block(crate::world::block::block_of_state(state))
            }
            HeightmapKind::MotionBlockingNoLeaves => {
                (is_motion_blocking_state(state)
                    || is_fluid_block(crate::world::block::block_of_state(state)))
                    && !is_leaves_state(state)
            }
        }
    }
}

/// Vrai si l'état est une feuille (`BlockTags.LEAVES`, via le nom Prismarine).
pub(crate) fn is_leaves_state(state: u16) -> bool {
    crate::minecraft_data::block_name(crate::world::block::block_of_state(state))
        .ends_with("_leaves")
}

/// Vrai si l'état « bloque le mouvement » (`BlockStateBase.blocksMotion`).
/// Approximation fidèle au jeu de blocs du terrain : tout sauf air/fluides
/// (repli sans données Prismarine : solide par défaut).
pub(crate) fn is_motion_blocking_state(state: u16) -> bool {
    let block = block_of_state(state);
    if block == BLOCK_AIR || is_fluid_block(block) {
        return false;
    }
    crate::world::chunk::Chunk::is_solid(block) || crate::minecraft_data::block_count() == 0
}

/// Les six heightmaps worldgen d'un chunk (256 colonnes, index `x + z*16`).
///
/// Valeur stockée = `y + 1` du bloc le plus haut vérifiant le prédicat, ou
/// `min_y` si aucun (même convention que `Heightmap` : `getHeight` renvoie
/// `stocké - 1`). Les deux types `_WG` sont primés après NOISE et mis à jour à
/// chaque écriture (comme `ProtoChunk.setBlockState` → `Heightmap.update`) ;
/// les quatre types post-features (`WORLD_SURFACE`, `OCEAN_FLOOR`,
/// `MOTION_BLOCKING`, `MOTION_BLOCKING_NO_LEAVES`) sont primés avant la
/// décoration et mis à jour par les écritures des features.
#[derive(Clone, Debug)]
pub struct Heightmaps {
    min_y: i32,
    /// Un tableau par [`HeightmapKind`] (cf. `HeightmapKind::index`).
    heights: [Box<[i32; 256]>; 6],
}

impl Heightmaps {
    /// `Heightmap.primeHeightmaps(chunk, …)` pour les six types.
    ///
    /// Un seul parcours par colonne : l'état est lu une fois, les prédicats
    /// (`air`, `blocksMotion`, fluide, feuille) sont calculés une fois et
    /// chaque heightmap est rempli tant qu'il ne l'est pas (bitmask).
    pub fn prime(chunk: &Chunk, min_y: i32) -> Self {
        let mut hm = Self {
            min_y,
            heights: std::array::from_fn(|_| Box::new([min_y; 256])),
        };
        // Borne haute serrée : les sections 16³ entièrement vides au-dessus du
        // terrain (`section_non_air`) ne peuvent remplir aucune heightmap.
        // Sans cette borne, `prime` relit ~15 sections d'air (≈ 240 blocs) par
        // colonne, soit ~60 000 états par chunk et ~2 ms pour 9 chunks de
        // décoration. Les heightmaps étant les premières lues par les features
        // (ex. `ore_dirt`), ce coût était payé au milieu de la décoration.
        let top_local_exclusive = (0..CHUNK_SIZE_Y / 16)
            .rev()
            .find(|&sy| !chunk.section_is_empty(sy))
            .map(|sy| ((sy + 1) * 16).min(CHUNK_SIZE_Y))
            .unwrap_or(0);
        if top_local_exclusive == 0 {
            return hm;
        }
        let top_y = min_y + top_local_exclusive as i32;
        for x in 0..CHUNK_SIZE_X {
            for z in 0..CHUNK_SIZE_Z {
                let idx = x + z * CHUNK_SIZE_X;
                // Bits : 0 WORLD_SURFACE_WG, 1 OCEAN_FLOOR_WG, 2 WORLD_SURFACE,
                // 3 OCEAN_FLOOR, 4 MOTION_BLOCKING, 5 MOTION_BLOCKING_NO_LEAVES.
                let mut mask: u8 = 0b11_1111;
                for y in (min_y..top_y).rev() {
                    if mask == 0 {
                        break;
                    }
                    let state = chunk.get_state(x, (y - min_y) as usize, z);
                    let block = crate::world::block::block_of_state(state);
                    let air = crate::world::block::is_air_state(state);
                    let fluid = is_fluid_block(block);
                    let motion = !air && !fluid && Chunk::is_solid(block);
                    let filled = y + 1;
                    if mask & 1 != 0 && !air {
                        hm.heights[0][idx] = filled;
                        mask &= !1;
                    }
                    if mask & 2 != 0 && motion {
                        hm.heights[1][idx] = filled;
                        mask &= !2;
                    }
                    if mask & 4 != 0 && !air {
                        hm.heights[2][idx] = filled;
                        mask &= !4;
                    }
                    if mask & 8 != 0 && motion {
                        hm.heights[3][idx] = filled;
                        mask &= !8;
                    }
                    if motion || fluid {
                        if mask & 16 != 0 {
                            hm.heights[4][idx] = filled;
                            mask &= !16;
                        }
                        if mask & 32 != 0 && !is_leaves_state(state) {
                            hm.heights[5][idx] = filled;
                            mask &= !32;
                        }
                    }
                }
            }
        }
        hm
    }

    /// `ChunkAccess.getHeight(type, x, z)` : `y` du bloc le plus haut, ou
    /// `min_y - 1` si aucun (convention du code P2c : `getHeight - 1`).
    pub fn get(&self, kind: HeightmapKind, x: usize, z: usize) -> i32 {
        let idx = x + z * CHUNK_SIZE_X;
        self.heights[kind.index()][idx] - 1
    }

    /// `ChunkAccess.getHeight(type, x, z)` au sens exact de Vanilla
    /// (`Heightmap.getFirstAvailable + 1`) : premier `y` **disponible**
    /// (au-dessus du bloc le plus haut), ou `min_y` si aucun. C'est la
    /// convention lue par `HeightmapPlacement`/`SeagrassFeature`/…
    pub fn get_first_available(&self, kind: HeightmapKind, x: usize, z: usize) -> i32 {
        let idx = x + z * CHUNK_SIZE_X;
        self.heights[kind.index()][idx]
    }

    /// `LevelHeightAccessor.getMinBuildHeight()` du chunk couvert.
    pub fn min_y(&self) -> i32 {
        self.min_y
    }

    /// `Heightmap.update(x, y, z, state)` pour les six types, après une
    /// écriture à `(x, y, z)` (le chunk porte déjà le nouvel état).
    ///
    /// Les six types sont traités en **un seul passage** : l'état est lu une
    /// fois et les prédicats partagés (`blocksMotion`, fluide, feuilles) sont
    /// calculés une fois, au lieu de refaire `get_state` + prédicats six fois
    /// par écriture de feature. Sémantique identique à six `update_one`.
    pub fn update(&mut self, chunk: &Chunk, x: usize, y: i32, z: usize) {
        if y < self.min_y || y >= self.min_y + CHUNK_SIZE_Y as i32 {
            return;
        }
        let idx = x + z * CHUNK_SIZE_X;
        // Écriture nettement sous le sommet de **toutes** les heightmaps :
        // aucun type ne peut changer (les minerais profonds, très majoritaires,
        // sortent ici avant toute lecture d'état/prédicat).
        let min_first = self
            .heights
            .iter()
            .map(|h| h[idx])
            .min()
            .unwrap_or(self.min_y);
        if y <= min_first - 2 {
            return;
        }
        let state = chunk.get_state(x, (y - self.min_y) as usize, z);
        let air = crate::world::block::is_air_state(state);
        let block = crate::world::block::block_of_state(state);
        let fluid = is_fluid_block(block);
        let blocking =
            !air && !fluid && (Chunk::is_solid(block) || crate::minecraft_data::block_count() == 0);
        let leaves = is_leaves_state(state);
        let opaque = [
            !air,
            blocking,
            !air,
            blocking,
            blocking || fluid,
            (blocking || fluid) && !leaves,
        ];
        let min_y = self.min_y;
        for (kind, &is_opaque) in [
            HeightmapKind::WorldSurfaceWg,
            HeightmapKind::OceanFloorWg,
            HeightmapKind::WorldSurface,
            HeightmapKind::OceanFloor,
            HeightmapKind::MotionBlocking,
            HeightmapKind::MotionBlockingNoLeaves,
        ]
        .iter()
        .zip(opaque.iter())
        {
            let heights = &mut self.heights[kind.index()];
            let first_available = heights[idx];
            if y <= first_available - 2 {
                continue;
            }
            if is_opaque {
                if y >= first_available {
                    heights[idx] = y + 1;
                }
            } else if first_available - 1 == y {
                // Le sommet vient d'être retiré : on rescane vers le bas.
                let mut j = y - 1;
                while j >= min_y {
                    let below = chunk.get_state(x, (j - min_y) as usize, z);
                    if kind.is_opaque(below) {
                        heights[idx] = j + 1;
                        break;
                    }
                    j -= 1;
                }
                if j < min_y {
                    heights[idx] = min_y;
                }
            }
        }
    }
}

/// Nombre maximal de colonnes de biomes quart gardées en cache. Une colonne
/// Overworld = 96 `BiomeId` (≈ 200 octets) ; 131 072 colonnes ≈ 31 Mio, soit la
/// totalité des colonnes d'un préchargement au rayon maximal (40 chunks :
/// 81×81 chunks × 4×4 colonnes quart = 104 976 colonnes). Le cache est un
/// simple accélérateur : le vider ne change aucun résultat.
const BIOME_COLUMN_CACHE_MAX: usize = 131_072;

/// Cache partagé des colonnes de biomes quart (`region_biomes`). La clé porte
/// le **type de source** (`BiomeSource::cache_tag` : multi-noise, End ou biome
/// fixe) ainsi que le **preset de monde** (`WorldPreset` : un monde
/// `large_biomes` de même graine que le monde normal a un routeur climatique
/// distinct, donc des colonnes de biomes différentes) pour qu'un changement de
/// source/preset sur une même graine ne relise pas une colonne d'un autre
/// générateur.
///
/// `RwLock` et non `Mutex` : les lectures (très majoritaires : les neuf passes
/// de décoration par module 3 relisent les mêmes colonnes) sont concurrentes
/// entre workers rayon ; seules les insertions prennent le verrou exclusif.
/// La table utilise `ChunkHasher` (style FxHash) : sa clé mêle dimension,
/// graine, preset, source et coordonnées quart, consultée à chaque colonne de
/// région de décoration.
/// Avec l'ancien `Mutex` et une capacité de 16 384 colonnes, le cache était
/// vidé plusieurs fois par préchargement et chaque lecture sérialisait les 32
/// workers (≈ 3× moins de parallélisme mesuré sur le préchargement rayon 32).
type BiomeColumnKey = (Dimension, i64, WorldPreset, u16, i32, i32);
type BiomeColumnMap =
    HashMap<BiomeColumnKey, Arc<Vec<BiomeId>>, std::hash::BuildHasherDefault<crate::world::world::ChunkHasher>>;

fn biome_column_cache() -> &'static RwLock<BiomeColumnMap> {
    static CACHE: OnceLock<RwLock<BiomeColumnMap>> = OnceLock::new();
    CACHE.get_or_init(|| RwLock::new(HashMap::default()))
}

/// Vide le cache de colonnes de biomes (tests : vérifie qu'un vidage — la
/// seule éviction possible — ne change aucun résultat).
#[cfg(test)]
pub(crate) fn clear_biome_column_cache() {
    if let Ok(mut cache) = biome_column_cache().write() {
        cache.clear();
    }
}

/// Générateur de dimension (`NoiseBasedChunkGenerator` + `RandomState`) :
/// Overworld (P2) et Nether (P7, `legacy_random_source`).
pub struct OverworldGenerator {
    /// Dimension desservie (paramètres `noise_settings` + biomes + carvers).
    pub dimension: Dimension,
    /// Preset de monde effectif pour cette dimension (`WorldPreset` : seuls
    /// `large_biomes`/`amplified`/`single_biome_surface` changent l'Overworld,
    /// cf. `world_preset/*.json`).
    pub world_preset: WorldPreset,
    /// Graine du monde (utilisée par les carvers : `applyCarvers(seed)`).
    pub seed: i64,
    pub router: NoiseRouter,
    pub settings: NoiseSettings,
    pub gen_settings: NoiseGeneratorSettings,
    /// Source de biomes de la dimension (`MultiNoiseBiomeSource` pour
    /// l'Overworld/le Nether, `FixedBiomeSource` pour le preset
    /// `single_biome_surface`, `TheEndBiomeSource` pour l'End).
    pub biomes: BiomeSource,
    pub biome_sampler: ClimateSampler,
    pub fluid_picker: GlobalFluidPicker,
    /// `RandomState.random` : fabriques dérivées (aquifère/filons).
    pub random: PositionalFactory,
    pub aquifer_random: PositionalFactory,
    pub ore_random: PositionalFactory,
    /// Fabriques des gradients verticaux, mémoïsées par `random_name`
    /// (`RandomState.getOrCreateRandomFactory`).
    pub gradient_randoms: std::cell::RefCell<
        std::collections::HashMap<String, PositionalFactory, BuildHasherDefault<ChunkHasher>>,
    >,
    pub default_block: u16,
    pub default_fluid: u16,
    /// `SurfaceSystem` (P2c) : matériaux de surface + bruits dédiés.
    pub surface: SurfaceSystem,
    /// Arbre `surface_rule` (port de `SurfaceRuleData.overworld()`).
    pub surface_rule: SurfaceRule,
    /// Nombre de conditions de l'arbre (taille des caches du contexte).
    pub condition_count: usize,
    /// `BiomeManager.obfuscateSeed(seed)` (zoom de biome des règles de surface).
    pub biome_zoom_seed: i64,
    /// Carvers configurés (`configured_carver/*.json`, P2d).
    pub carvers: super::carver::CarverRegistry,
    /// Liste des carvers (`air`) par biome, indexée par `BiomeId` et résolue
    /// en index de [`super::carver::CarverRegistry`] au chargement.
    pub carver_lists: Vec<Vec<usize>>,
    /// Features/décorations (`configured_feature`/`placed_feature`, P2d).
    pub features: super::feature::FeatureRegistry,
    /// Structures (P2e) : registre (structures + sets + tags de biomes).
    pub structures: super::structure::StructureRegistry,
    /// Cache des starts (`Structure.generate` par `(set, chunk)`).
    pub structure_cache: std::cell::RefCell<
        std::collections::HashMap<
            (usize, i32, i32),
            Option<Rc<super::structure::StructureStart>>,
            BuildHasherDefault<ChunkHasher>,
        >,
    >,
    /// Cache des templates NBT (`StructureTemplateManager`).
    pub templates: std::cell::RefCell<
        std::collections::HashMap<
            String,
            Option<Rc<super::structure::template::StructureTemplate>>,
            BuildHasherDefault<ChunkHasher>,
        >,
    >,
}

/// Option `generate_structures` d'une sauvegarde, par `(dimension, graine)`.
///
/// Le générateur est mis en cache par `(dimension, graine)` (cf.
/// `gen::world_gen_rc_dim`) : le drapeau doit donc être lisible **avant** le
/// chargement du registre, y compris depuis les threads de génération. Une
/// valeur absente vaut `true` (comportement historique).
fn structure_flags() -> &'static Mutex<HashMap<(u8, i64), bool, BuildHasherDefault<ChunkHasher>>> {
    static FLAGS: OnceLock<Mutex<HashMap<(u8, i64), bool, BuildHasherDefault<ChunkHasher>>>> =
        OnceLock::new();
    FLAGS.get_or_init(|| Mutex::new(HashMap::default()))
}

fn dimension_flag_key(dimension: Dimension) -> u8 {
    match dimension {
        Dimension::Overworld => 0,
        Dimension::Nether => 1,
        Dimension::End => 2,
    }
}

/// Applique `generate_structures` (Vanilla `LevelSettings.generateStructures`)
/// au prochain chargement/génération de `(dimension, graine)`.
pub fn set_generate_structures(seed: i64, dimension: Dimension, enabled: bool) {
    if let Ok(mut flags) = structure_flags().lock() {
        flags.insert((dimension_flag_key(dimension), seed), enabled);
    }
}

/// `generate_structures` effectif pour `(dimension, graine)` (défaut `true`).
pub fn generate_structures_enabled(seed: i64, dimension: Dimension) -> bool {
    structure_flags()
        .lock()
        .ok()
        .and_then(|flags| flags.get(&(dimension_flag_key(dimension), seed)).copied())
        .unwrap_or(true)
}

/// Biome fixe actif par `(dimension, graine)` : `Some(biome)` quand le monde
/// courant est un preset `single_biome_surface` (Overworld). Même mécanisme que
/// `generate_structures` : les appelants cross-module (`with_world_gen_dim`,
/// rendu, audio, règles de surface) ne reçoivent que la graine et la
/// dimension ; le cache de générateurs (`gen::world_gen_rc_dim`) inclut ce
/// biome dans sa clé. `None` (défaut) = `MultiNoiseBiomeSource`.
fn fixed_biomes() -> &'static Mutex<HashMap<(u8, i64), BiomeId, BuildHasherDefault<ChunkHasher>>> {
    static BIOMES: OnceLock<Mutex<HashMap<(u8, i64), BiomeId, BuildHasherDefault<ChunkHasher>>>> =
        OnceLock::new();
    BIOMES.get_or_init(|| Mutex::new(HashMap::default()))
}

/// Définit (ou efface avec `None`) le biome fixe (`FixedBiomeSource`) du
/// monde `(dimension, graine)` pour les prochains chargements de générateur.
pub fn set_fixed_biome(seed: i64, dimension: Dimension, biome: Option<BiomeId>) {
    if let Ok(mut map) = fixed_biomes().lock() {
        GEN_CONFIG_REVISION.fetch_add(1, Ordering::AcqRel);
        let key = (dimension_flag_key(dimension), seed);
        match biome {
            Some(id) => {
                map.insert(key, id);
            }
            None => {
                map.remove(&key);
            }
        }
    }
}

/// Biome fixe défini pour `(dimension, graine)`, s'il y en a un.
pub fn fixed_biome_for(seed: i64, dimension: Dimension) -> Option<BiomeId> {
    fixed_biomes()
        .lock()
        .ok()
        .and_then(|map| map.get(&(dimension_flag_key(dimension), seed)).copied())
}

/// Preset de monde actif par `(dimension, graine)` (même mécanisme global que
/// `generate_structures`/`fixed_biome`, pour que les appelants cross-module
/// qui ne reçoivent que graine + dimension — workers asynchrones, décoration,
/// spawn, rendu — résolvent le même générateur). `Normal` par défaut.
fn world_presets() -> &'static Mutex<HashMap<(u8, i64), WorldPreset, BuildHasherDefault<ChunkHasher>>> {
    static PRESETS: OnceLock<
        Mutex<HashMap<(u8, i64), WorldPreset, BuildHasherDefault<ChunkHasher>>>,
    > = OnceLock::new();
    PRESETS.get_or_init(|| Mutex::new(HashMap::default()))
}

/// Définit le preset de monde du monde `(dimension, graine)` pour les
/// prochains chargements/générations. Le cache de générateurs
/// (`gen::world_gen_rc_dim`) inclut le preset dans sa clé : deux presets de
/// même graine ne partagent jamais leur générateur.
pub fn set_world_preset(seed: i64, dimension: Dimension, preset: WorldPreset) {
    if let Ok(mut presets) = world_presets().lock() {
        GEN_CONFIG_REVISION.fetch_add(1, Ordering::AcqRel);
        let key = (dimension_flag_key(dimension), seed);
        if preset == WorldPreset::Normal {
            presets.remove(&key);
        } else {
            presets.insert(key, preset);
        }
    }
}

/// Preset de monde défini pour `(dimension, graine)` (`Normal` par défaut).
pub fn world_preset_for(seed: i64, dimension: Dimension) -> WorldPreset {
    world_presets()
        .lock()
        .ok()
        .and_then(|presets| presets.get(&(dimension_flag_key(dimension), seed)).copied())
        .unwrap_or(WorldPreset::Normal)
}

/// Révision globale des réglages de générateur (`world_preset`/`fixed_biome`).
/// Chaque mutation l'incrémente ; le cache thread-local de
/// [`world_gen_config_for`] se compare à elle sans prendre de verrou.
static GEN_CONFIG_REVISION: AtomicU64 = AtomicU64::new(1);

/// Snapshot par thread du dernier couple (preset, biome fixe) résolu.
struct GenConfigCache {
    revision: u64,
    dimension: u8,
    seed: i64,
    preset: WorldPreset,
    fixed: Option<BiomeId>,
}

thread_local! {
    static LAST_GEN_CONFIG: std::cell::RefCell<Option<GenConfigCache>> =
        const { std::cell::RefCell::new(None) };
}

/// Couple `(preset, biome fixe)` actif pour `(dimension, graine)`.
///
/// Chemin chaud de `gen::world_gen_rc_dim` (appelé pour chaque échantillon de
/// biome du mesher et de la LOD) : un cache thread-local à une entrée évite les
/// deux verrous globaux dès que la configuration n'a pas changé. La révision
/// atomique invalide le cache de tous les threads à chaque
/// `set_world_preset`/`set_fixed_biome`.
pub(crate) fn world_gen_config_for(
    seed: i64,
    dimension: Dimension,
) -> (WorldPreset, Option<BiomeId>) {
    let revision = GEN_CONFIG_REVISION.load(Ordering::Acquire);
    let dim = dimension_flag_key(dimension);
    if let Some(hit) = LAST_GEN_CONFIG.with(|cell| {
        cell.borrow().as_ref().and_then(|c| {
            (c.revision == revision && c.dimension == dim && c.seed == seed)
                .then_some((c.preset, c.fixed))
        })
    }) {
        return hit;
    }
    let preset = world_preset_for(seed, dimension);
    let fixed = fixed_biome_for(seed, dimension);
    LAST_GEN_CONFIG.with(|cell| {
        *cell.borrow_mut() = Some(GenConfigCache {
            revision,
            dimension: dim,
            seed,
            preset,
            fixed,
        });
    });
    (preset, fixed)
}

/// Paquet d'échantillons LOD d'une cellule de bruit (index, x, fx, z, fz).
pub type HeightBatchedPending = (usize, i32, f64, i32, f64);

impl OverworldGenerator {
    /// Charge l'Overworld (`noise_settings/overworld.json`).
    pub fn load(seed: i64) -> Result<Self, String> {
        Self::load_dimension(seed, Dimension::Overworld)
    }

    /// Charge les paramètres d'une dimension : `noise_settings/<preset>.json`,
    /// le preset de biomes, les aléas dérivés de la graine (`RandomState` :
    /// aquifer/ore/vertical_gradient, **Legacy** pour le Nether), les carvers,
    /// les features et les structures de ses biomes.
    pub fn load_dimension(seed: i64, dimension: Dimension) -> Result<Self, String> {
        Self::load_dimension_with_fixed_biome(seed, dimension, None)
    }

    /// Variante de [`Self::load_dimension`] avec `FixedBiomeSource` : quand
    /// `fixed_biome == Some(b)`, la source de biomes est
    /// `new FixedBiomeSource(holder(b))` (preset `single_biome_surface`) au
    /// lieu du `MultiNoiseBiomeSource` de la dimension. Les `possible_biomes`
    /// se réduisent à `[b]` (features et structures filtrés comme Vanilla
    /// `ChunkGenerator.createFeatures`/`createStructures`).
    pub fn load_dimension_with_fixed_biome(
        seed: i64,
        dimension: Dimension,
        fixed_biome: Option<BiomeId>,
    ) -> Result<Self, String> {
        Self::load_dimension_with_preset_and_fixed_biome(
            seed,
            dimension,
            WorldPreset::Normal,
            fixed_biome,
        )
    }

    /// Charge un générateur pour un **preset de monde** explicite
    /// (`world_preset/*.json`) : sélectionne le `noise_settings` de
    /// l'Overworld (`large_biomes` → `large_biomes`, `amplified` →
    /// `amplified`, sinon `overworld`) et la source de biomes associée
    /// (`plain` pour `large_biomes`/`amplified`, `FixedBiomeSource` si
    /// `fixed_biome` est fourni pour `single_biome_surface`). Le Nether et
    /// l'End ignorent le preset (`noise_settings/nether.json`/`end.json`).
    pub fn load_dimension_with_preset_and_fixed_biome(
        seed: i64,
        dimension: Dimension,
        preset: WorldPreset,
        fixed_biome: Option<BiomeId>,
    ) -> Result<Self, String> {
        // Le registre d'états de blocs (`blocks.json`) doit être installé
        // **avant** de résoudre le moindre ID d'état : `default_state` dépend
        // de sa présence, et une installation en cours de génération
        // mélangerait IDs de blocs et IDs d'états (les IDs divergent au-delà
        // de ~78). Idempotent (OnceLock) ; repli documenté sur les IDs de
        // blocs si les données Prismarine sont absentes.
        let _ = crate::minecraft_data::init();

        let root = Path::new(DEFAULT_DATA_ROOT);
        let noise_settings_name = dimension.noise_settings_for(preset);
        let biome_preset = dimension.biome_preset_for(preset);
        let router = NoiseRouter::from_data_root(root, noise_settings_name, seed)?;
        let settings = router.noise_settings;
        let gen_settings = NoiseGeneratorSettings::load(root, noise_settings_name)?;
        let registry = biome_registry()?;
        let biomes = match fixed_biome {
            Some(biome) => BiomeSource::Fixed(super::biome::FixedBiomeSource::new(biome)),
            None => BiomeSource::load(root, biome_preset, registry)?,
        };

        // `RandomState.random` (positional, Legacy si `legacy_random_source`)
        // puis les fabriques dérivées (`getOrCreateRandomFactory`).
        let random = router.positional_random();
        let aquifer_random = random.from_hash_of("minecraft:aquifer").fork_positional();
        let ore_random = random.from_hash_of("minecraft:ore").fork_positional();

        let default_block = resolve_block(&gen_settings.default_block, BLOCK_STONE);
        let default_fluid = resolve_block(&gen_settings.default_fluid, BLOCK_WATER);

        let biome_sampler = ClimateSampler {
            temperature: router.temperature.clone(),
            humidity: router.vegetation.clone(),
            continentalness: router.continents.clone(),
            erosion: router.erosion.clone(),
            depth: router.depth.clone(),
            weirdness: router.ridges.clone(),
        };
        let fluid_picker = GlobalFluidPicker::new(gen_settings.sea_level, default_fluid);

        // P2c : SurfaceSystem + arbre `surface_rule` (mêmes bruits que
        // `RandomState.getOrCreateNoise`, fabrique positionnelle `random`).
        let mut noise_factory =
            NoiseFactory::new(root.to_path_buf(), seed, router.legacy_random_source);
        let surface = SurfaceSystem::load(
            random.clone(),
            default_block,
            default_state(default_block),
            gen_settings.sea_level,
            &mut noise_factory,
        )?;
        let mut rule_parser = super::surface::SurfaceRuleParser {
            factory: &mut noise_factory,
            noise_random: &random,
            min_y: settings.min_y,
            height: settings.height,
            next_condition_id: 0,
        };
        let surface_rule = rule_parser.parse_rule(&gen_settings.surface_rule_json)?;
        let condition_count = rule_parser.next_condition_id;

        // P2d : carvers configurés + listes par biome (`BiomeGenerationSettings`).
        let carvers = super::carver::CarverRegistry::load(root, dimension.carvers())?;
        let mut carver_lists: Vec<Vec<usize>> = vec![Vec::new(); registry.len()];
        for (i, biome) in registry.iter().enumerate() {
            if let Some((_, list)) = biome.carvers.iter().find(|(kind, _)| kind == "air") {
                carver_lists[i] = list
                    .iter()
                    .filter_map(|name| carvers.index_of(name))
                    .collect();
            }
        }

        // P2d : features/décorations (`FeatureSorter` + registre des placed features).
        let features = super::feature::FeatureRegistry::load(root, &biomes.possible_biomes())?;

        // P2e : structures (placement + starts + templates NBT). Les sets du
        // Nether/End sont écartés (biomes impossibles dans la source). Quand la
        // sauvegarde a `generate_structures: false`, registre vide : aucun
        // start, aucune référence, aucun beardifier.
        let structures = if generate_structures_enabled(seed, dimension) {
            super::structure::StructureRegistry::load(root, &biomes.possible_biomes(), seed)?
        } else {
            super::structure::StructureRegistry::empty(seed)
        };

        Ok(Self {
            dimension,
            world_preset: preset,
            seed,
            router,
            settings,
            gen_settings,
            biomes,
            biome_sampler,
            fluid_picker,
            random,
            aquifer_random,
            ore_random,
            gradient_randoms: std::cell::RefCell::new(std::collections::HashMap::default()),
            default_block,
            default_fluid,
            surface,
            surface_rule,
            condition_count,
            biome_zoom_seed: obfuscate_seed(seed),
            carvers,
            carver_lists,
            features,
            structures,
            structure_cache: std::cell::RefCell::new(std::collections::HashMap::default()),
            templates: std::cell::RefCell::new(std::collections::HashMap::default()),
        })
    }

    /// `ChunkGenerator.findNearestMapStructure` pour `#minecraft:eye_of_ender_located`
    /// (les strongholds, seul type du tag en 1.20.1) : les placements
    /// `ConcentricRings` sont évalués avant tout autre, **sans tenir compte du
    /// rayon** (l'appel `EnderEyeItem.use` passe `radius = 100` chunks, mais le
    /// branche `ConcentricRingsStructurePlacement` de
    /// `ChunkGenerator.findNearestMapStructure` / `getNearestGeneratedStructure`
    /// parcourt toute la liste `getRingPositionsFor` sans paramètre de rayon ;
    /// `radius` ne s'applique qu'aux `RandomSpreadStructurePlacement`, absents
    /// de ce tag). Chaque candidat est validé par `getStructureGeneratingAt`
    /// (start non vide) et choisi par distance au centre du chunk
    /// (`SectionPos.sectionToBlockCoord(c, 8)`), puis le placement gagnant est
    /// comparé via `getLocatePos`.
    pub fn find_nearest_stronghold(&self, origin: (i32, i32, i32)) -> Option<(i32, i32, i32)> {
        let structure_index = *self.structures.by_short.get("stronghold")?;
        let dist_sq = |a: (i32, i32, i32), b: (i32, i32, i32)| -> i64 {
            let dx = (a.0 - b.0) as i64;
            let dy = (a.1 - b.1) as i64;
            let dz = (a.2 - b.2) as i64;
            dx * dx + dy * dy + dz * dz
        };
        let mut best: Option<((i32, i32, i32), i64)> = None;
        for (set_index, set) in self.structures.sets.iter().enumerate() {
            if !set.entries.iter().any(|(index, _)| *index == structure_index) {
                continue;
            }
            if !matches!(
                set.placement,
                super::structure::placement::StructurePlacement::ConcentricRings { .. }
            ) {
                continue;
            }
            let mut ring_best: Option<((i32, i32, i32), i64)> = None;
            for (cx, cz) in self.ring_chunks_for_set(set_index) {
                let Some(start) = self.structure_start_for_set(set_index, cx, cz) else {
                    continue;
                };
                if start.structure != structure_index || !start.is_valid() {
                    continue;
                }
                let center = (cx * 16 + 8, 32, cz * 16 + 8);
                let select = dist_sq(center, origin);
                if ring_best.map_or(true, |(_, best_select)| select < best_select) {
                    let pos = set.placement.locate_pos(cx, cz);
                    ring_best = Some((pos, select));
                }
            }
            if let Some((pos, _)) = ring_best {
                let d = dist_sq(pos, origin);
                if best.map_or(true, |(_, best_d)| d < best_d) {
                    best = Some((pos, d));
                }
            }
        }
        best.map(|(pos, _)| pos)
    }

    /// Crée un `NoiseChunk` (`cellCountXZ` cellules en x/z) avec la
    /// contribution `beardifier` des structures (`None` = aucune).
    pub fn noise_chunk_with_beardifier(
        &self,
        min_block_x: i32,
        min_block_z: i32,
        cell_count_xz: i32,
        beardifier: Option<Rc<super::structure::beardifier::Beardifier>>,
    ) -> NoiseChunk {
        NoiseChunk::for_chunk(
            cell_count_xz,
            min_block_x,
            min_block_z,
            &self.router,
            &self.settings,
            self.gen_settings.aquifers_enabled,
            self.gen_settings.ore_veins_enabled,
            self.fluid_picker,
            self.aquifer_random.clone(),
            self.ore_random.clone(),
            beardifier,
        )
    }

    /// Crée un `NoiseChunk` sans beardifier (repli).
    pub fn noise_chunk(
        &self,
        min_block_x: i32,
        min_block_z: i32,
        cell_count_xz: i32,
    ) -> NoiseChunk {
        self.noise_chunk_with_beardifier(min_block_x, min_block_z, cell_count_xz, None)
    }

    /// `NoiseBasedChunkGenerator.doFill` puis `buildSurface` puis
    /// `applyCarvers` (ordre Vanilla : NOISE → heightmaps → SURFACE → CARVERS),
    /// puis **structures** (P2e) : le chunk pose sa part des starts référencés
    /// (comme `ChunkGenerator.applyBiomeDecoration`, étape par étape), avant la
    /// décoration (`ChunkStatus.FEATURES`, passe séparée de `World`).
    pub fn generate_chunk(&self, chunk: &mut Chunk) {
        let _ = self.generate_chunk_with_mask(chunk);
    }

    /// Comme [`Self::generate_chunk`], mais renvoie le `CarvingMask` de l'étape
    /// CARVERS (utilisé par le placement `carving_mask` de la décoration).
    pub fn generate_chunk_with_mask(&self, chunk: &mut Chunk) -> super::carver::CarvingMask {
        let min_block_x = chunk.chunk_x * CHUNK_SIZE_X as i32;
        let min_block_z = chunk.chunk_z * CHUNK_SIZE_Z as i32;
        // Structures visibles depuis ce chunk (`createReferences`) : elles
        // entrent dans le beardifier du NOISE et sont posées après CARVERS.
        let starts = self.structure_starts_for_chunk(chunk.chunk_x, chunk.chunk_z);
        let beardifier = self.beardifier_for_chunk(chunk.chunk_x, chunk.chunk_z, &starts);
        let mut noise_chunk = self.noise_chunk_with_beardifier(
            min_block_x,
            min_block_z,
            16 / self.settings.cell_width(),
            beardifier,
        );
        let t0 = std::time::Instant::now();
        self.fill_from_noise(chunk, &mut noise_chunk, min_block_x, min_block_z);
        let t1 = std::time::Instant::now();
        // `fillFromNoise` se termine par `Heightmap.primeHeightmaps` (NOISE).
        let mut heightmaps = Heightmaps::prime(chunk, self.settings.min_y);
        let t2 = std::time::Instant::now();
        // `ChunkStatus.SURFACE` : `buildSurface` (matériaux par biome).
        build_surface(
            self,
            &self.surface_rule,
            chunk,
            &noise_chunk,
            &mut heightmaps,
        );
        let t3 = std::time::Instant::now();
        // `ChunkStatus.CARVERS` : `applyCarvers` (grottes/canyons). Les
        // heightmaps de la passe SURFACE (maintenues à chaque écriture, donc
        // égales à un `prime` du chunk) sont réutilisées telles quelles.
        let mask = super::carver::apply_carvers_with_heightmaps(
            self,
            chunk,
            &noise_chunk,
            self.seed,
            &mut heightmaps,
        );
        let t4 = std::time::Instant::now();
        // Structures (avant les features, cf. README).
        self.place_structures_in_chunk(chunk, &starts);
        let t5 = std::time::Instant::now();
        if std::env::var_os("GEN_TRACE").is_some() {
            eprintln!("fill={:.2} hm={:.2} surf={:.2} carve={:.2} struct={:.2}", (t1-t0).as_secs_f64()*1000.0, (t2-t1).as_secs_f64()*1000.0, (t3-t2).as_secs_f64()*1000.0, (t4-t3).as_secs_f64()*1000.0, (t5-t4).as_secs_f64()*1000.0);
        }
        // End (P8) : portail de sortie (`EndPodiumFeature`, placé par le
        // `EndDragonFight` Vanilla après la génération du niveau). Chaque chunk
        // pose sa part : aucune région 3×3 nécessaire.
        if self.dimension == Dimension::End {
            self.place_end_exit_podium(chunk);
        }
        mask
    }

    /// Ordonnée du podium de sortie de l'End
    /// (`EndDragonFight.spawnExitPortal` : `getHeightmapPos(MOTION_BLOCKING_NO_LEAVES,
    /// (0, 0, 0)).below()`). Le sommet de l'île centrale à `(0, 0)` est un pur
    /// résultat du bruit de densité (`getBaseHeight`), donc identique pour tous
    /// les chunks et tous les threads.
    pub fn end_podium_y(&self) -> i32 {
        self.base_height(0, 0) - 1
    }

    /// `EndPodiumFeature.place(...)` **actif** : plateforme de bedrock, bloc
    /// `end_portal` au centre, 4 torches murales et colonne de bedrock de 4.
    ///
    /// Vanilla crée le podium d'abord **inactif** (`spawnExitPortal(false)` :
    /// le centre est de l'air) et ne pose les `end_portal` qu'à la mort du
    /// dragon (`spawnExitPortal(true)`). Le combat de l'Ender Dragon n'est pas
    /// porté : le podium est créé **actif** (portail de retour utilisable dès la
    /// première visite, cf. `world::block::portal::end_portal_travel`).
    ///
    /// Seuls les blocs tombant dans `chunk` sont écrits (le podium s'étend sur
    /// les chunks `(-1..0, -1..0)`) : chaque chunk pose sa part, le résultat est
    /// complet et déterministe.
    pub fn place_end_exit_podium(&self, chunk: &mut Chunk) {
        const RADIUS: i32 = 4; // `EndPodiumFeature.PODIUM_RADIUS`
        const PILLAR_HEIGHT: i32 = 4; // `PODIUM_PILLAR_HEIGHT`
        let min_x = chunk.chunk_x * CHUNK_SIZE_X as i32;
        let min_z = chunk.chunk_z * CHUNK_SIZE_Z as i32;
        if min_x > RADIUS || min_x + CHUNK_SIZE_X as i32 - 1 < -RADIUS {
            return;
        }
        if min_z > RADIUS || min_z + CHUNK_SIZE_Z as i32 - 1 < -RADIUS {
            return;
        }
        // Le sommet de l'île (`getBaseHeight`, pur bruit) n'est calculé que
        // pour les 4 chunks qui contiennent le podium.
        let origin_y = self.end_podium_y();
        let bedrock = crate::world::block::default_state(BLOCK_BEDROCK);
        let end_stone = crate::world::block::default_state(super::blocks::BLOCK_END_STONE);
        let air = crate::world::block::default_state(BLOCK_AIR);
        let portal = crate::world::block::default_state(super::blocks::BLOCK_END_PORTAL);
        let put = |chunk: &mut Chunk, x: i32, y: i32, z: i32, state: u16| {
            let lx = x - min_x;
            let lz = z - min_z;
            if lx < 0
                || lx >= CHUNK_SIZE_X as i32
                || lz < 0
                || lz >= CHUNK_SIZE_Z as i32
                || y < 0
                || y >= CHUNK_SIZE_Y as i32
            {
                return;
            }
            chunk.set_state(lx as usize, y as usize, lz as usize, state);
        };
        // `BlockPos.betweenClosed((x-4, y-1, z-4), (x+4, y+32, z+4))` avec
        // `closerThan(origin, 2.5)` (`d2 < 6.25`) et `closerThan(origin, 3.5)`
        // (`d2 < 12.25`) — comparaisons **entières** exactes (6.25 et 12.25 ne
        // sont pas entiers).
        for y in (origin_y - 1)..=(origin_y + 32) {
            for x in -RADIUS..=RADIUS {
                for z in -RADIUS..=RADIUS {
                    let dy = y - origin_y;
                    let d2 = x * x + dy * dy + z * z;
                    let inner = d2 <= 6;
                    let outer = d2 <= 12;
                    if !inner && !outer {
                        continue;
                    }
                    let state = if y < origin_y {
                        if inner {
                            bedrock
                        } else {
                            end_stone
                        }
                    } else if y > origin_y {
                        air
                    } else if !inner {
                        bedrock
                    } else {
                        portal
                    };
                    put(chunk, x, y, z, state);
                }
            }
        }
        // Colonne centrale de bedrock (`blockpos.above(0..3)`).
        for i in 0..PILLAR_HEIGHT {
            put(chunk, 0, origin_y + i, 0, bedrock);
        }
        // 4 torches murales à `origin + 2` (`Direction.Plane.HORIZONTAL` :
        // SOUTH, WEST, NORTH, EAST — l'ordre n'influe pas sur le résultat).
        let torch_y = origin_y + 2;
        for (dx, dz, facing) in [
            (0, 1, "south"),
            (-1, 0, "west"),
            (0, -1, "north"),
            (1, 0, "east"),
        ] {
            let state = crate::world::block::state_with(
                super::blocks::BLOCK_WALL_TORCH,
                &[("facing", facing)],
            )
            .unwrap_or_else(|| crate::world::block::default_state(super::blocks::BLOCK_WALL_TORCH));
            put(chunk, dx, torch_y, dz, state);
        }
    }

    fn fill_from_noise(
        &self,
        chunk: &mut Chunk,
        nc: &mut NoiseChunk,
        min_block_x: i32,
        min_block_z: i32,
    ) {
        let cell_width = nc.cell_width;
        let cell_height = nc.cell_height;
        let cells_xz = 16 / cell_width;
        // Plan des `vertical_gradient` par étage `ly` : `u16::MAX` quand une
        // règle est dans sa bande de transition (tirage positionnel par
        // voxel), sinon ID du bloc résultant (identique pour toute la colonne,
        // comme la condition Vanilla). Évite de résoudre ancres et seuils pour
        // chaque voxel hors bandes.
        let mut gradient_rows = [self.default_block; CHUNK_SIZE_Y];
        if !self.gen_settings.gradient_rules.is_empty() {
            let levels = CHUNK_SIZE_Y.min(self.settings.height as usize);
            for (ly, slot) in gradient_rows.iter_mut().take(levels).enumerate() {
                let y = self.settings.min_y + ly as i32;
                let mut planned = self.default_block;
                for rule in &self.gen_settings.gradient_rules {
                    if rule.block_id == self.default_block {
                        continue;
                    }
                    let i = rule
                        .true_at_and_below
                        .resolve_y(self.settings.min_y, self.settings.height);
                    let j = rule
                        .false_at_and_above
                        .resolve_y(self.settings.min_y, self.settings.height);
                    let value = if y <= i {
                        Some(true)
                    } else if y >= j {
                        Some(false)
                    } else {
                        None
                    };
                    match value {
                        Some(v) => {
                            if v != rule.inverted {
                                planned = rule.block_id;
                                break;
                            }
                        }
                        None => {
                            planned = u16::MAX;
                            break;
                        }
                    }
                }
                *slot = planned;
            }
        }
        // Tampon réutilisé par thread : le remplissage accumule les états
        // (0 = air) puis `Chunk::replace_states_from_slice` reconstruit palette,
        // indices et compteurs de section en une passe (évite un `set_state`
        // par voxel). `y` est l'index local moteur.
        thread_local! {
            static FILL_SCRATCH: std::cell::RefCell<Vec<u16>> =
                const { std::cell::RefCell::new(Vec::new()) };
        }
        let voxel_count = CHUNK_SIZE_X * CHUNK_SIZE_Y * CHUNK_SIZE_Z;
        let mut states = FILL_SCRATCH.with(|cell| {
            let mut v = cell.take();
            v.clear();
            v.resize(voxel_count, 0);
            v
        });

        nc.initialize_for_first_cell_x();
        for k1 in 0..cells_xz {
            nc.advance_cell_x(k1);
            for l1 in 0..cells_xz {
                for j2 in (0..nc.cell_count_y).rev() {
                    nc.select_cell_yz(j2, l1);
                    // Densité finale : lecture directe du tableau dense de la
                    // cellule (`CacheAllInCell`) — même valeur que
                    // `density.compute_ctx`, sans traversée du graphe.
                    let density_cache = nc.density_cell_cache();
                    let density_values = density_cache.as_ref().map(|c| c.borrow_values());
                    for k2 in (0..cell_height).rev() {
                        let block_y = (nc.cell_noise_min_y + j2) * cell_height + k2;
                        let ly = (block_y - self.settings.min_y) as usize;
                        let gradient_planned = gradient_rows.get(ly).copied().unwrap_or(u16::MAX);
                        let vein_y =
                            (-60..=50).contains(&block_y) && nc.ore_veinifier.is_some();
                        let mut last_block = u16::MAX;
                        let mut last_state = 0u16;
                        // z externe, x interne : écriture contiguë du tampon
                        // `states` (ligne `y,z` en x).
                        for j4 in 0..cell_width {
                            let block_z = min_block_z + l1 * cell_width + j4;
                            let lz = (block_z - min_block_z) as usize;
                            let row_base = (ly * CHUNK_SIZE_X + lz) * CHUNK_SIZE_X;
                            for k3 in 0..cell_width {
                                let block_x = min_block_x + k1 * cell_width + k3;
                                let lx = (block_x - min_block_x) as usize;
                                let p = crate::world::gen::density::Point {
                                    x: block_x,
                                    y: block_y,
                                    z: block_z,
                                };
                                let mut ctx_ready = false;
                                let density = match &density_values {
                                    Some(values) => {
                                        let idx = (((cell_height - 1 - k2) * cell_width + k3)
                                            * cell_width
                                            + j4) as usize;
                                        values[idx]
                                    }
                                    None => {
                                        nc.set_cell_offset_and_refresh(k3, k2, j4);
                                        ctx_ready = true;
                                        nc.density.compute_ctx(p, true)
                                    }
                                };
                                // L'aquifère ne lit le contexte (`cache_once`
                                // de profondeur/érosion) que pour `density <= 0` ;
                                // les filons, seulement dans leur plage `vein_y`.
                                // Hors ces cas, inutile de mettre à jour le
                                // contexte par voxel (gain sur le remplissage).
                                if !ctx_ready && (density <= 0.0 || vein_y) {
                                    nc.set_cell_offset(k3, k2, j4);
                                    ctx_ready = true;
                                }
                                // IDs de **blocs** (aquifère/filons), convertis en
                                // états par défaut à l'écriture.
                                // Densité positive : l'aquifère renvoie `None`
                                // pour toutes ses implémentations (le drapeau
                                // `should_schedule_fluid_update` est remis à
                                // faux, sans autre effet) → seul le filon de
                                // minerai est consulté, sans dispatch dynamique
                                // ni sélection d'aquifère.
                                // Seule la plage de `OreVeinifier` lit les
                                // interpolateurs (vein_toggle/vein_ridged) ;
                                // hors plage `compute` renvoie `None` sans les
                                // lire.
                                let (mut block, vein_candidate) = if density > 0.0 {
                                    (self.default_block, true)
                                } else if let Some(substance) =
                                    nc.aquifer.compute_substance(p, density)
                                {
                                    (substance, false)
                                } else {
                                    (self.default_block, true)
                                };
                                if vein_candidate && vein_y {
                                    if ctx_ready {
                                        nc.refresh_interpolators();
                                    } else {
                                        nc.set_cell_offset_and_refresh(k3, k2, j4);
                                    }
                                    if let Some(v) = nc
                                        .ore_veinifier
                                        .as_ref()
                                        .and_then(|veins| veins.compute(p))
                                    {
                                        block = v;
                                    }
                                }
                                if block == self.default_block {
                                    block = if gradient_planned == u16::MAX {
                                        self.apply_vertical_gradients(block, block_x, block_y, block_z)
                                    } else {
                                        gradient_planned
                                    };
                                }
                                if block != BLOCK_AIR {
                                    // y **local moteur** = y monde - min_y (le
                                    // chunk couvre min_y..min_y+height : -64..320
                                    // pour l'Overworld, 0..128 pour le Nether).
                                    let state = if block == last_block {
                                        last_state
                                    } else {
                                        last_block = block;
                                        last_state = default_state(block);
                                        last_state
                                    };
                                    states[row_base + lx] = state;
                                }
                            }
                        }
                    }
                }
            }
            nc.swap_slices();
        }
        nc.stop_interpolation();
        chunk.replace_states_from_slice(&states);
        states.clear();
        FILL_SCRATCH.with(|cell| *cell.borrow_mut() = states);
    }

    /// Fabrique positionnelle d'un gradient vertical
    /// (`RandomState.getOrCreateRandomFactory(random_name)`), mémoïsée comme
    /// Java.
    fn gradient_random(&self, name: &str) -> PositionalFactory {
        if let Some(f) = self.gradient_randoms.borrow().get(name) {
            return f.clone();
        }
        let factory = self.random.from_hash_of(name).fork_positional();
        self.gradient_randoms
            .borrow_mut()
            .insert(name.to_string(), factory.clone());
        factory
    }

    /// Règles `vertical_gradient` du `surface_rule` (bedrock du sol et du toit,
    /// deepslate) posées **pendant le remplissage** : l'aquifère et les filons
    /// ne peuvent ainsi pas les recouvrir. La passe SURFACE rejoue les mêmes
    /// règles avec les mêmes fabriques (valeurs identiques).
    ///
    /// Entrée/sortie : ID de **bloc** (comme `get_interpolated_state`).
    #[inline]
    fn apply_vertical_gradients(&self, block: u16, x: i32, y: i32, z: i32) -> u16 {
        if block != self.default_block || self.gen_settings.gradient_rules.is_empty() {
            return block;
        }
        for rule in &self.gen_settings.gradient_rules {
            if rule.block_id == self.default_block {
                continue;
            }
            // Fabrique résolue paresseusement : uniquement dans la bande de
            // transition (la majorité des blocs de pierre sont hors bandes).
            if rule.test_lazy(
                || self.gradient_random(&rule.random_name),
                x,
                y,
                z,
                self.settings.min_y,
                self.settings.height,
            ) {
                return rule.block_id;
            }
        }
        block
    }

    /// `NoiseBasedChunkGenerator.getBaseHeight(..., WORLD_SURFACE_WG)` :
    /// premier y (de haut en bas) dont le bloc n'est pas de l'air, + 1.
    /// `min_y` si la colonne est vide.
    pub fn base_height(&self, x: i32, z: i32) -> i32 {
        self.base_height_of(x, z, HeightmapKind::WorldSurfaceWg)
    }

    /// `NoiseBasedChunkGenerator.getBaseHeight` pour un type de heightmap
    /// (`WORLD_SURFACE_WG` : non-air ; `OCEAN_FLOOR_WG` : `blocksMotion`).
    pub fn base_height_of(&self, x: i32, z: i32, kind: HeightmapKind) -> i32 {
        let predicate = move |block: u16| -> bool {
            let state = default_state(block);
            match kind {
                HeightmapKind::WorldSurfaceWg | HeightmapKind::WorldSurface => !is_air_state(state),
                HeightmapKind::OceanFloorWg | HeightmapKind::OceanFloor => {
                    is_motion_blocking_state(state)
                }
                HeightmapKind::MotionBlocking => {
                    is_motion_blocking_state(state)
                        || is_fluid_block(crate::world::block::block_of_state(state))
                }
                HeightmapKind::MotionBlockingNoLeaves => {
                    (is_motion_blocking_state(state)
                        || is_fluid_block(crate::world::block::block_of_state(state)))
                        && !is_leaves_state(state)
                }
            }
        };
        self.iterate_noise_column(x, z, self.top_y_exclusive(), predicate)
    }

    /// Borne haute exclusive du heightmap `WORLD_SURFACE_WG` : sommet normal
    /// de la dimension, ou sous le toit de bedrock du Nether (`height - 5`
    /// couches, `surface_rule` `not(vertical_gradient bedrock_roof)`).
    pub fn lod_top_y_exclusive(&self) -> i32 {
        let top = self.settings.min_y + self.settings.height;
        if self.dimension == Dimension::Nether {
            // `bedrock_roof` couvre les 5 dernières couches (`below_top` 0..5).
            top - 5
        } else {
            top
        }
    }

    fn top_y_exclusive(&self) -> i32 {
        self.settings.min_y + self.settings.height
    }

    /// `getBaseHeight(..., WORLD_SURFACE_WG)` borné sous `top_exclusive_y` :
    /// premier bloc non-air en dessous de cette borne, + 1. Utilisé par la LOD
    /// lointaine du Nether pour ignorer le toit de bedrock (le toit est plein
    /// ou percé selon la graine et masquerait tout le terrain).
    pub fn base_height_below(&self, x: i32, z: i32, top_exclusive_y: i32) -> i32 {
        self.iterate_noise_column(x, z, top_exclusive_y, |block| {
            !is_air_state(default_state(block))
        })
    }

    /// Équivalent de `iterateNoiseColumn` sur une colonne entière 16×16 :
    /// calcule `WORLD_SURFACE_WG` pour plusieurs points d'une même colonne
    /// avec **un seul** `NoiseChunk` (au lieu d'un par point). Les points
    /// doivent être dans `[min_block_x, min_block_x + 16) × [min_block_z,
    /// min_block_z + 16)`. Le résultat est identique bit à bit à
    /// [`Self::base_height_below`] appliqué point par point.
    pub fn column_base_heights_batched(
        &self,
        min_block_x: i32,
        min_block_z: i32,
        points: &[(i32, i32)],
        top_exclusive_y: Option<i32>,
    ) -> Vec<i32> {
        self.column_base_heights_batched_cancelled(
            min_block_x,
            min_block_z,
            points,
            top_exclusive_y,
            &|| false,
        )
        .unwrap_or_else(|| vec![self.settings.min_y; points.len()])
    }

    /// Variante coopérativement annulable de
    /// [`Self::column_base_heights_batched`] : `cancelled` est consulté entre
    /// les colonnes et les tranches verticales ; dès qu'il renvoie `true`, le
    /// calcul s'arrête et renvoie `None` (les colonnes LOD devenues obsolètes
    /// ne consomment plus les workers jusqu'au bout). Sans annulation, le
    /// résultat est identique bit à bit à la version non annulable.
    pub fn column_base_heights_batched_cancelled(
        &self,
        min_block_x: i32,
        min_block_z: i32,
        points: &[(i32, i32)],
        top_exclusive_y: Option<i32>,
        cancelled: &dyn Fn() -> bool,
    ) -> Option<Vec<i32>> {
        let mut result = Vec::new();
        if self.column_base_heights_batched_cancelled_into(
            min_block_x,
            min_block_z,
            points,
            top_exclusive_y,
            &mut result,
            cancelled,
        ) {
            Some(result)
        } else {
            None
        }
    }

    /// Variante sans allocation du vecteur de résultat : écrit dans `result`
    /// (vidé puis redimensionné, capacité conservée par l'appelant). Renvoie
    /// `false` si `cancelled` a interrompu le calcul (contenu partiel ignoré
    /// par l'appelant).
    #[allow(clippy::too_many_arguments)]
    pub fn column_base_heights_batched_cancelled_into(
        &self,
        min_block_x: i32,
        min_block_z: i32,
        points: &[(i32, i32)],
        top_exclusive_y: Option<i32>,
        result: &mut Vec<i32>,
        cancelled: &dyn Fn() -> bool,
    ) -> bool {
        let mut cells = Vec::new();
        self.column_base_heights_batched_cancelled_into_cells(
            min_block_x,
            min_block_z,
            points,
            top_exclusive_y,
            result,
            &mut cells,
            cancelled,
        )
    }

    /// Comme [`Self::column_base_heights_batched_cancelled_into`], avec en
    /// plus les paquets par cellule (`cells_xz²`) réutilisés entre colonnes
    /// par l'appelant (workers LOD) : aucune allocation par colonne.
    #[allow(clippy::too_many_arguments)]
    pub fn column_base_heights_batched_cancelled_into_cells(
        &self,
        min_block_x: i32,
        min_block_z: i32,
        points: &[(i32, i32)],
        top_exclusive_y: Option<i32>,
        result: &mut Vec<i32>,
        cells: &mut Vec<Vec<HeightBatchedPending>>,
        cancelled: &dyn Fn() -> bool,
    ) -> bool {
        let settings = self.settings;
        let cell_height = settings.cell_height();
        let cell_width = settings.cell_width();
        let cells_xz = 16 / cell_width;
        let k = settings.min_y.div_euclid(cell_height);
        let l = settings.height.div_euclid(cell_height);
        let top = top_exclusive_y
            .unwrap_or(settings.min_y + settings.height)
            .min(settings.min_y + settings.height);
        result.clear();
        result.resize(points.len(), settings.min_y);
        if l <= 0 || points.is_empty() || cell_width <= 0 || cells_xz <= 0 {
            return true;
        }
        let slots = (cells_xz * cells_xz) as usize;
        if cells.len() < slots {
            cells.resize_with(slots, Vec::new);
        }
        for cell in cells.iter_mut().take(slots) {
            cell.clear();
        }
        for (index, &(x, z)) in points.iter().enumerate() {
            let lx = x - min_block_x;
            let lz = z - min_block_z;
            let cx = lx.div_euclid(cell_width);
            let cz = lz.div_euclid(cell_width);
            if cx < 0 || cx >= cells_xz || cz < 0 || cz >= cells_xz {
                continue;
            }
            let rx = lx - cx * cell_width;
            let rz = lz - cz * cell_width;
            cells[(cx * cells_xz + cz) as usize].push((
                index,
                x,
                rx as f64 / cell_width as f64,
                z,
                rz as f64 / cell_width as f64,
            ));
        }
        let mut nc = self.noise_chunk(min_block_x, min_block_z, cells_xz);
        nc.initialize_for_first_cell_x();
        for cx in 0..cells_xz {
            if cancelled() {
                return false;
            }
            nc.advance_cell_x(cx);
            for cz in 0..cells_xz {
                if cancelled() {
                    return false;
                }
                let slot = (cx * cells_xz + cz) as usize;
                if cells[slot].is_empty() {
                    continue;
                }
                'y: for l2 in (0..l).rev() {
                    if cancelled() {
                        return false;
                    }
                    nc.select_cell_yz(l2, cz);
                    for i3 in (0..cell_height).rev() {
                        let block_y = (k + l2) * cell_height + i3;
                        if block_y >= top {
                            continue;
                        }
                        nc.update_for_y(block_y, i3 as f64 / cell_height as f64);
                        let mut i = 0usize;
                        while i < cells[slot].len() {
                            let (index, x, fx, z, fz) = cells[slot][i];
                            nc.update_for_x(x, fx);
                            nc.update_for_z(z, fz);
                            let block =
                                nc.get_interpolated_state().unwrap_or(self.default_block);
                            if !is_air_state(default_state(block)) {
                                result[index] = block_y + 1;
                                cells[slot].swap_remove(i);
                            } else {
                                i += 1;
                            }
                        }
                        if cells[slot].is_empty() {
                            break 'y;
                        }
                    }
                }
            }
            nc.swap_slices();
        }
        nc.stop_interpolation();
        true
    }

    /// `NoiseBasedChunkGenerator.iterateNoiseColumn` : premier y (de haut en
    /// bas, sous `top_exclusive_y`) satisfaisant `predicate`, + 1 ; `min_y` si
    /// aucun.
    fn iterate_noise_column(
        &self,
        x: i32,
        z: i32,
        top_exclusive_y: i32,
        predicate: impl Fn(u16) -> bool,
    ) -> i32 {
        let settings = self.settings;
        let cell_height = settings.cell_height();
        let cell_width = settings.cell_width();
        let k = settings.min_y.div_euclid(cell_height);
        let l = settings.height.div_euclid(cell_height);
        if l <= 0 {
            return settings.min_y;
        }
        let j1 = x.div_euclid(cell_width);
        let k1 = z.div_euclid(cell_width);
        let l1 = x.rem_euclid(cell_width);
        let i2 = z.rem_euclid(cell_width);
        let j2 = j1 * cell_width;
        let k2 = k1 * cell_width;
        let d0 = l1 as f64 / cell_width as f64;
        let d1 = i2 as f64 / cell_width as f64;
        let mut nc = self.noise_chunk(j2, k2, 1);
        nc.initialize_for_first_cell_x();
        nc.advance_cell_x(0);
        for l2 in (0..l).rev() {
            nc.select_cell_yz(l2, 0);
            for i3 in (0..cell_height).rev() {
                let j3 = (k + l2) * cell_height + i3;
                if j3 >= top_exclusive_y {
                    continue;
                }
                nc.update_for_y(j3, i3 as f64 / cell_height as f64);
                nc.update_for_x(x, d0);
                nc.update_for_z(z, d1);
                let block = nc.get_interpolated_state().unwrap_or(self.default_block);
                if predicate(block) {
                    nc.stop_interpolation();
                    return j3 + 1;
                }
            }
        }
        nc.stop_interpolation();
        settings.min_y
    }

    /// `NoiseBasedChunkGenerator.getBaseColumn(x, z)` : colonne d'**états** de
    /// blocs du niveau **bruit** (sans règles de surface ni carvers), indexée
    /// par `y - min_y` (0..height). Utilisée par `RuinedPortalStructure.findSuitableY`
    /// (les 4 coins de la boîte du portail) et `NetherFossilStructure`.
    ///
    /// `get_interpolated_state` renvoie des ids de **blocs** (aquifère/filons) :
    /// ils sont convertis en états par défaut, comme `fillFromNoise` à
    /// l'écriture (`NoiseColumn` Java contient des `BlockState`).
    pub fn base_column(&self, x: i32, z: i32) -> Vec<u16> {
        let settings = self.settings;
        let cell_height = settings.cell_height();
        let cell_width = settings.cell_width();
        let k = settings.min_y.div_euclid(cell_height);
        let l = settings.height.div_euclid(cell_height);
        let mut column = vec![0u16; settings.height.max(0) as usize];
        if l <= 0 {
            return column;
        }
        let j1 = x.div_euclid(cell_width);
        let k1 = z.div_euclid(cell_width);
        let l1 = x.rem_euclid(cell_width);
        let i2 = z.rem_euclid(cell_width);
        let d0 = l1 as f64 / cell_width as f64;
        let d1 = i2 as f64 / cell_width as f64;
        let mut nc = self.noise_chunk(j1 * cell_width, k1 * cell_width, 1);
        nc.initialize_for_first_cell_x();
        nc.advance_cell_x(0);
        for l2 in (0..l).rev() {
            nc.select_cell_yz(l2, 0);
            for i3 in (0..cell_height).rev() {
                let j3 = (k + l2) * cell_height + i3;
                nc.update_for_y(j3, i3 as f64 / cell_height as f64);
                nc.update_for_x(x, d0);
                nc.update_for_z(z, d1);
                let block = nc.get_interpolated_state().unwrap_or(self.default_block);
                if let Some(slot) = column.get_mut((j3 - settings.min_y) as usize) {
                    *slot = default_state(block);
                }
            }
        }
        nc.stop_interpolation();
        column
    }

    /// `BiomeSource.getNoiseBiome` à un point bloc (quantifié quart).
    ///
    /// Multi-noise : `MultiNoiseBiomeSource.getNoiseBiome(TargetPoint)` ;
    /// Fixed : `FixedBiomeSource.getNoiseBiome(quart)` (toujours le biome) ;
    /// End : `TheEndBiomeSource.getNoiseBiome(quart, sampler)` (position du
    /// chunk + `erosion` au centre du chunk).
    pub fn biome_at(&self, x: i32, y: i32, z: i32) -> BiomeId {
        self.biome_at_quart(x >> 2, y >> 2, z >> 2)
    }

    /// `BiomeSource.getNoiseBiome(quartX, quartY, quartZ)` (source de
    /// `BiomeManager` : échantillon sur la grille quart).
    /// `biome_at_quart` avec cache **thread-local** : `biome_at_fiddled` appelle
    /// 8 coins par échantillon et le mesher 25 positions par colonne. Un cache
    /// global Mutex provoquait une contention massive dans le worldgen ; ici
    /// chaque worker rayon garde ses propres quarts (aucun verrou).
    pub fn biome_at_quart_cached(&self, quart_x: i32, quart_y: i32, quart_z: i32) -> BiomeId {
        type QuartMap = HashMap<
            (Dimension, i64, WorldPreset, u16, i32, i32, i32),
            BiomeId,
            std::hash::BuildHasherDefault<crate::world::world::ChunkHasher>,
        >;
        thread_local! {
            static CACHE: std::cell::RefCell<QuartMap> = std::cell::RefCell::new(QuartMap::default());
        }
        const MAX: usize = 8192;
        let key = (
            self.dimension,
            self.seed,
            self.world_preset,
            self.biomes.cache_tag(),
            quart_x,
            quart_y,
            quart_z,
        );
        // Un seul emprunt : lecture, calcul hors insertion puis écriture. Le
        // hachage rapide (`ChunkHasher`) remplace SipHash sur ce chemin appelé
        // 8 fois par échantillon `biome_at_fiddled`.
        CACHE.with(|cache| {
            let mut cache = cache.borrow_mut();
            if let Some(value) = cache.get(&key) {
                return *value;
            }
            let value = self.biome_at_quart(quart_x, quart_y, quart_z);
            if cache.len() >= MAX {
                cache.clear();
            }
            cache.insert(key, value);
            value
        })
    }

    pub fn biome_at_quart(&self, quart_x: i32, quart_y: i32, quart_z: i32) -> BiomeId {
        match &self.biomes {
            BiomeSource::MultiNoise(source) => {
                let target = self.biome_sampler.sample(quart_x, quart_y, quart_z);
                source.biome_at(&target)
            }
            BiomeSource::Fixed(source) => source.get_noise_biome(quart_x, quart_y, quart_z),
            BiomeSource::TheEnd(source) => {
                source.get_noise_biome(quart_x, quart_y, quart_z, &self.router.erosion)
            }
        }
    }

    /// Colonne complète de biomes quart `(qx, *, qz)` — optimise le scan
    /// `region_biomes` de la décoration.
    ///
    /// Vanilla échantillonne les 96 niveaux quart de chaque colonne de la
    /// région 3×3 ; deux chunks voisins partagent 2/3 de ces colonnes. Le cache
    /// (clé dimension + graine + qx/qz) réutilise donc le résultat entre
    /// chunks **sans changer un seul biome** : le calcul reste
    /// `biome_at_quart` appliqué aux mêmes coordonnées. Le cache est partagé
    /// entre les workers rayon (accès court sous verrou, calcul hors verrou) et
    /// borné : au-delà de [`BIOME_COLUMN_CACHE_MAX`] colonnes il est vidé, ce
    /// qui ne coûte que du temps, jamais de correction.
    pub fn biome_quart_column(&self, quart_x: i32, quart_z: i32) -> Arc<Vec<BiomeId>> {
        let key = (
            self.dimension,
            self.seed,
            self.world_preset,
            self.biomes.cache_tag(),
            quart_x,
            quart_z,
        );
        if let Ok(cache) = biome_column_cache().read() {
            if let Some(column) = cache.get(&key) {
                return column.clone();
            }
        }
        let min_quart_y = self.settings.min_y >> 2;
        let max_quart_y = (self.settings.min_y + self.settings.height) >> 2;
        let mut column = Vec::with_capacity((max_quart_y - min_quart_y).max(0) as usize);
        // Overworld/Nether (`MultiNoise`) : les cinq paramètres climatiques
        // hors profondeur sont **2D** dans les `noise_router` Vanilla 1.20.1
        // (`y_scale: 0.0`, `flat_cache` pour continents/érosion/ridges). On les
        // évalue une fois par colonne (en `y = 0`) puis on ne calcule que
        // `depth` par niveau quart : résultats bit-identiques à
        // `biome_at_quart`, coût divisé par ~6. Toute autre source (End) ou
        // dimension future reste sur le chemin générique.
        match &self.biomes {
            BiomeSource::MultiNoise(source)
                if matches!(self.dimension, Dimension::Overworld | Dimension::Nether) =>
            {
                let bx = quart_x << 2;
                let bz = quart_z << 2;
                let p2d = Point { x: bx, y: 0, z: bz };
                let temperature = self.biome_sampler.temperature.compute(p2d) as f32;
                let humidity = self.biome_sampler.humidity.compute(p2d) as f32;
                let continentalness = self.biome_sampler.continentalness.compute(p2d) as f32;
                let erosion = self.biome_sampler.erosion.compute(p2d) as f32;
                let weirdness = self.biome_sampler.weirdness.compute(p2d) as f32;
                for quart_y in min_quart_y..max_quart_y {
                    let depth = self.biome_sampler.depth.compute(Point {
                        x: bx,
                        y: quart_y << 2,
                        z: bz,
                    }) as f32;
                    let point = target(
                        temperature,
                        humidity,
                        continentalness,
                        erosion,
                        depth,
                        weirdness,
                    );
                    column.push(source.biome_at(&point));
                }
            }
            _ => {
                for quart_y in min_quart_y..max_quart_y {
                    column.push(self.biome_at_quart(quart_x, quart_y, quart_z));
                }
            }
        }
        let column = Arc::new(column);
        if let Ok(mut cache) = biome_column_cache().write() {
            if let Some(existing) = cache.get(&key) {
                // Un autre worker a calculé la même colonne entre-temps :
                // on garde la sienne (résultat identique) pour éviter
                // d'écraser une entrée partagée.
                return existing.clone();
            }
            if cache.len() >= BIOME_COLUMN_CACHE_MAX {
                cache.clear();
            }
            cache.insert(key, column.clone());
        }
        column
    }

    /// `BiomeManager.getBiome(pos)` : biome « zoomé » (recherche floue sur les
    /// 8 coins quart autour de `pos`, `getFiddledDistance`). Utilisé par les
    /// règles de surface (`SurfaceRules.Context.biome`) et `temperature`.
    pub fn biome_at_fiddled(&self, x: i32, y: i32, z: i32) -> BiomeId {
        let i = x - 2;
        let j = y - 2;
        let k = z - 2;
        let l = i >> 2;
        let i1 = j >> 2;
        let j1 = k >> 2;
        let d0 = (i & 3) as f64 / 4.0;
        let d1 = (j & 3) as f64 / 4.0;
        let d2 = (k & 3) as f64 / 4.0;
        let mut best = 0usize;
        let mut best_distance = f64::INFINITY;
        for l1 in 0..8usize {
            let flag = (l1 & 4) == 0;
            let flag1 = (l1 & 2) == 0;
            let flag2 = (l1 & 1) == 0;
            let i2 = if flag { l } else { l + 1 };
            let j2 = if flag1 { i1 } else { i1 + 1 };
            let k2 = if flag2 { j1 } else { j1 + 1 };
            let d4 = if flag { d0 } else { d0 - 1.0 };
            let d5 = if flag1 { d1 } else { d1 - 1.0 };
            let d6 = if flag2 { d2 } else { d2 - 1.0 };
            let d7 = get_fiddled_distance(self.biome_zoom_seed, i2, j2, k2, d4, d5, d6);
            if best_distance > d7 {
                best = l1;
                best_distance = d7;
            }
        }
        let l2 = if best & 4 == 0 { l } else { l + 1 };
        let i3 = if best & 2 == 0 { i1 } else { i1 + 1 };
        let j3 = if best & 1 == 0 { j1 } else { j1 + 1 };
        // Les 8 coins viennent du cache quart : le blending 5×5 et le worldgen
        // réutilisent les mêmes valeurs au lieu de recalculer le bruit.
        self.biome_at_quart_cached(l2, i3, j3)
    }

    /// `Climate.Sampler.findSpawnPosition()` : position de spawn (x, z) monde
    /// du `spawn_target` (y via heightmap, cf. `base_height`).
    pub fn find_spawn(&self) -> (i32, i32) {
        self.biome_sampler
            .find_spawn_position(&self.gen_settings.spawn_target)
    }

    /// Hauteur (y **local**, 0..height-1, convention moteur) du premier bloc
    /// non-air en partant du haut : `base_height` renvoie un y Vanilla
    /// (-64..319), le moteur indexe les chunks de 0 à 383 (`min_y` = -64).
    pub fn surface_height_local(&self, x: i32, z: i32) -> i32 {
        self.base_height(x, z) - 1 - self.settings.min_y
    }

    /// Clé du biome à un point bloc.
    pub fn biome_key_at(&self, x: i32, y: i32, z: i32) -> &'static str {
        super::biome::biome_key(self.biome_at(x, y, z))
    }

    /// `BiomeGenerationSettings.getCarvers(Carving.AIR)` du biome, résolus en
    /// index de carver.
    pub fn carvers_of_biome(&self, biome: BiomeId) -> &[usize] {
        self.carver_lists
            .get(biome.0 as usize)
            .map(|v| v.as_slice())
            .unwrap_or(&[])
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Piliers d'obsidienne de l'End (`SpikeFeature`, P8)
// ─────────────────────────────────────────────────────────────────────────────

/// Un pilier d'obsidienne de l'End (`SpikeFeature.EndSpike`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EndSpike {
    pub center_x: i32,
    pub center_z: i32,
    pub radius: i32,
    pub height: i32,
    pub guarded: bool,
}

impl EndSpike {
    /// `EndSpike.isCenterWithinChunk(pos)` : le centre du pilier tombe dans le
    /// chunk de `pos` (`SectionPos.blockToSectionCoord`).
    pub fn is_center_within_chunk(&self, x: i32, z: i32) -> bool {
        (x >> 4) == (self.center_x >> 4) && (z >> 4) == (self.center_z >> 4)
    }
}

/// `SpikeFeature.getSpikesForLevel(level)` : les 10 piliers de l'End pour la
/// graine du niveau.
///
/// `RandomSource.create(seed)` = `LegacyRandomSource(seed)`,
/// `nextLong() & 65535` puis `Util.toShuffledList(IntStream.range(0, 10), …)`
/// (Fisher-Yates par la fin sur `nextInt(j)`), rayon `2 + l/3`, hauteur
/// `76 + l*3`, cage (`guarded`) pour `l ∈ {1, 2}`.
pub fn end_spikes(level_seed: i64) -> Vec<EndSpike> {
    let mut rng = super::rng::LegacyRandomSource::new(level_seed);
    let spike_seed = (rng.next_long() & 65535) as i64;
    let mut random = super::rng::LegacyRandomSource::new(spike_seed);
    // `Util.toShuffledList` (`next_int_bounded` : sémantique exacte de
    // `BitRandomSource.nextInt`).
    let mut order: Vec<i32> = (0..10).collect();
    let n = order.len();
    for j in (2..=n).rev() {
        let k = random.next_int_bounded(j as i32) as usize;
        order.swap(j - 1, k);
    }
    let mut spikes = Vec::with_capacity(10);
    for (i, &l) in order.iter().enumerate() {
        let angle = 2.0 * (-std::f64::consts::PI + (std::f64::consts::PI / 10.0) * i as f64);
        let center_x = (42.0 * angle.cos()).floor() as i32;
        let center_z = (42.0 * angle.sin()).floor() as i32;
        spikes.push(EndSpike {
            center_x,
            center_z,
            radius: 2 + l / 3,
            height: 76 + l * 3,
            guarded: l == 1 || l == 2,
        });
    }
    spikes
}

/// `LinearCongruentialGenerator.next(seed, value)` (multiplications i64
/// débordantes comme Java).
fn lcg_next(seed: i64, value: i64) -> i64 {
    value
        .wrapping_mul(
            value
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407),
        )
        .wrapping_add(seed)
}

/// `BiomeManager.getFiddle(value)`.
fn get_fiddle(value: i64) -> f64 {
    let d0 = (value >> 24).rem_euclid(1024) as f64 / 1024.0;
    (d0 - 0.5) * 0.9
}

/// `BiomeManager.getFiddledDistance` : distance bruitée d'un coin quart.
pub(crate) fn get_fiddled_distance(
    seed: i64,
    x: i32,
    y: i32,
    z: i32,
    dx: f64,
    dy: f64,
    dz: f64,
) -> f64 {
    let mut i = lcg_next(seed, x as i64);
    i = lcg_next(i, y as i64);
    i = lcg_next(i, z as i64);
    i = lcg_next(i, x as i64);
    i = lcg_next(i, y as i64);
    i = lcg_next(i, z as i64);
    let d0 = get_fiddle(i);
    i = lcg_next(i, seed);
    let d1 = get_fiddle(i);
    i = lcg_next(i, seed);
    let d2 = get_fiddle(i);
    (dz + d2) * (dz + d2) + (dy + d1) * (dy + d1) + (dx + d0) * (dx + d0)
}

/// Un `Rc<OverworldGenerator>` partagé par les appelants (cache thread-local).
pub type SharedGenerator = Rc<OverworldGenerator>;

#[cfg(test)]
mod tests {
    use super::*;

    /// **Mesure reproductible** (`#[ignore]`) : 200 000 recherches dans la clé
    /// de colonne de biomes quart, SipHash par défaut contre `ChunkHasher`.
    /// `cargo test ... bench_biome_column_cache_hachage -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bench_biome_column_cache_hachage() {
        use std::collections::HashMap;
        use std::hash::BuildHasherDefault;
        use std::time::Instant;
        use crate::world::world::ChunkHasher;
        let keys: Vec<BiomeColumnKey> = (0..64)
            .map(|i| {
                (
                    Dimension::Overworld,
                    91_i64,
                    WorldPreset::Normal,
                    1_u16,
                    (i % 8) * 37 - 128,
                    (i / 8) * 41 - 64,
                )
            })
            .collect();
        let column: Arc<Vec<BiomeId>> = Arc::new(vec![BiomeId(0)]);
        let old: HashMap<BiomeColumnKey, Arc<Vec<BiomeId>>> =
            keys.iter().map(|&k| (k, Arc::clone(&column))).collect();
        let new: HashMap<BiomeColumnKey, Arc<Vec<BiomeId>>, BuildHasherDefault<ChunkHasher>> =
            keys.iter().map(|&k| (k, Arc::clone(&column))).collect();
        const N: usize = 200_000;
        let mut best_old = f64::MAX;
        let mut best_new = f64::MAX;
        for _ in 0..3 {
            let t = Instant::now();
            for i in 0..N {
                let v = old.get(&keys[i & 63]).cloned();
                std::hint::black_box(v);
            }
            best_old = best_old.min(t.elapsed().as_secs_f64() * 1000.0);
            let t = Instant::now();
            for i in 0..N {
                let v = new.get(&keys[i & 63]).cloned();
                std::hint::black_box(v);
            }
            best_new = best_new.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        eprintln!(
            "[bench biome column cache] {N} recherches : SipHash {best_old:.3} ms → ChunkHasher {best_new:.3} ms (×{:.2})",
            best_old / best_new.max(1e-9)
        );
        assert!(best_new < best_old);
    }
}
