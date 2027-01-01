//! Port de `world/level/levelgen/blockpredicates/*` (1.20.1) : `BlockPredicate`
//! utilisés par les placement modifiers (`block_predicate_filter`,
//! `environment_scan`) et par les configs de features (`allowed_placement`,
//! `allowed_search_condition`, `target_condition`, `replaceable_blocks`).
//!
//! La lecture des blocs passe par le trait [`BlockGetter`] (implémenté par le
//! `WorldGenRegion` de [`super::feature`]) : aucune dépendance au `World` réel,
//! ce qui permet d'évaluer les prédicats sur la région 3×3 de génération.
//!
//! `would_survive` s'appuie sur [`can_survive`], un port ciblé des
//! `Block.canSurvive` utiles à la décoration de l'overworld (pousses, cactus,
//! canne à sucre, bambou, plantes) — repli documenté : `true` pour les autres
//! blocs (le filtre `would_survive` des JSON réels ne référence que des
//! pousses/`mangrove_propagule`).

use serde_json::Value;

use super::blocks::is_fluid_block;
use crate::world::block::{block_of_state, default_state, state_with};

/// Direction (port minimal de `core.Direction`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Down,
    Up,
    North,
    South,
    West,
    East,
}

impl Dir {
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

    pub(crate) fn parse(name: &str) -> Dir {
        match name {
            "down" => Dir::Down,
            "up" => Dir::Up,
            "north" => Dir::North,
            "south" => Dir::South,
            "west" => Dir::West,
            _ => Dir::East,
        }
    }
}

/// Lecture seule de blocs (implémenté par la région de génération).
pub trait BlockGetter {
    /// État de bloc ; l'air (`0`) hors de la région.
    fn get_state(&self, x: i32, y: i32, z: i32) -> u16;
    /// `LevelHeightAccessor.getMinBuildHeight()`.
    fn min_y(&self) -> i32;
    /// `getMaxBuildHeight()` (exclusif).
    fn max_y(&self) -> i32;
}

/// Bloc « vide » au sens `Aquifer`/`CountOnEveryLayerPlacement.isEmpty`.
pub fn is_empty_state(state: u16) -> bool {
    let block = block_of_state(state);
    block == crate::world::chunk::BLOCK_AIR
        || block == super::blocks::BLOCK_WATER
        || block == super::blocks::BLOCK_LAVA
}

/// `BlockState.isAir()`.
fn is_air_state(state: u16) -> bool {
    crate::world::block::is_air_state(state)
}

/// `BlockPredicate` (les 11 types de l'overworld + `true`).
#[derive(Clone, Debug)]
pub enum BlockPredicate {
    True,
    MatchingBlocks {
        offset: [i32; 3],
        blocks: Vec<u16>,
    },
    /// `matching_fluids` : `u16::MAX` représente `minecraft:empty` (aucun fluide).
    MatchingFluids {
        offset: [i32; 3],
        fluids: Vec<u16>,
    },
    AllOf(Vec<BlockPredicate>),
    AnyOf(Vec<BlockPredicate>),
    Not(Box<BlockPredicate>),
    WouldSurvive {
        offset: [i32; 3],
        state: u16,
    },
    Solid {
        offset: [i32; 3],
    },
    Replaceable {
        offset: [i32; 3],
    },
    HasSturdyFace {
        offset: [i32; 3],
        direction: Dir,
    },
    InsideWorldBounds {
        offset: [i32; 3],
    },
}

impl BlockPredicate {
    /// `BlockPredicate.test(level, pos)`.
    pub fn test(&self, level: &impl BlockGetter, x: i32, y: i32, z: i32) -> bool {
        match self {
            BlockPredicate::True => true,
            BlockPredicate::MatchingBlocks { offset, blocks } => {
                let state = level.get_state(x + offset[0], y + offset[1], z + offset[2]);
                blocks.contains(&block_of_state(state))
            }
            BlockPredicate::MatchingFluids { offset, fluids } => {
                let state = level.get_state(x + offset[0], y + offset[1], z + offset[2]);
                let block = block_of_state(state);
                let fluid = if is_fluid_block(block) {
                    block
                } else {
                    u16::MAX
                };
                fluids.contains(&fluid)
            }
            BlockPredicate::AllOf(list) => list.iter().all(|p| p.test(level, x, y, z)),
            BlockPredicate::AnyOf(list) => list.iter().any(|p| p.test(level, x, y, z)),
            BlockPredicate::Not(inner) => !inner.test(level, x, y, z),
            BlockPredicate::WouldSurvive { offset, state } => {
                can_survive(*state, level, x + offset[0], y + offset[1], z + offset[2])
            }
            BlockPredicate::Solid { offset } => {
                let state = level.get_state(x + offset[0], y + offset[1], z + offset[2]);
                crate::world::chunk::Chunk::is_solid(block_of_state(state))
            }
            BlockPredicate::Replaceable { offset } => {
                let state = level.get_state(x + offset[0], y + offset[1], z + offset[2]);
                super::tags::is_replaceable(block_of_state(state))
            }
            BlockPredicate::HasSturdyFace { offset, direction } => {
                let (dx, dy, dz) = direction.step();
                let bx = x + offset[0];
                let by = y + offset[1];
                let bz = z + offset[2];
                let neighbor = level.get_state(bx + dx, by + dy, bz + dz);
                // `isFaceSturdy` : approximation par « bloc solide » (données
                // Prismarine sans modèles de collision par face).
                crate::world::chunk::Chunk::is_solid(block_of_state(neighbor))
            }
            BlockPredicate::InsideWorldBounds { offset } => {
                let y = y + offset[1];
                y >= level.min_y() && y < level.max_y()
            }
        }
    }
}

/// Parse un `BlockPredicate` JSON.
pub fn parse_block_predicate(v: &Value) -> Result<BlockPredicate, String> {
    let obj = v.as_object().ok_or("BlockPredicate : objet attendu")?;
    let ty = obj
        .get("type")
        .and_then(|t| t.as_str())
        .ok_or("BlockPredicate sans type")?;
    let short = ty.strip_prefix("minecraft:").unwrap_or(ty);
    let offset = parse_offset(obj.get("offset"));
    Ok(match short {
        "true" => BlockPredicate::True,
        "matching_blocks" => BlockPredicate::MatchingBlocks {
            offset,
            blocks: parse_block_list(obj.get("blocks"))?,
        },
        "matching_block_tag" => {
            let tag = obj
                .get("tag")
                .and_then(|t| t.as_str())
                .ok_or("matching_block_tag sans tag")?;
            BlockPredicate::MatchingBlocks {
                offset,
                blocks: super::tags::tag_blocks(tag),
            }
        }
        "matching_fluids" => BlockPredicate::MatchingFluids {
            offset,
            fluids: parse_fluid_list(obj.get("fluids"))?,
        },
        "all_of" => BlockPredicate::AllOf(parse_predicate_list(obj.get("predicates"))?),
        "any_of" => BlockPredicate::AnyOf(parse_predicate_list(obj.get("predicates"))?),
        "not" => BlockPredicate::Not(Box::new(parse_block_predicate(
            obj.get("predicate").ok_or("not sans predicate")?,
        )?)),
        "would_survive" => BlockPredicate::WouldSurvive {
            offset,
            state: parse_state(obj.get("state"))?,
        },
        "solid" => BlockPredicate::Solid { offset },
        "replaceable" => BlockPredicate::Replaceable { offset },
        "has_sturdy_face" => BlockPredicate::HasSturdyFace {
            offset,
            direction: Dir::parse(
                obj.get("direction")
                    .and_then(|d| d.as_str())
                    .unwrap_or("up"),
            ),
        },
        "inside_world_bounds" => BlockPredicate::InsideWorldBounds { offset },
        other => return Err(format!("BlockPredicate inconnu : {other}")),
    })
}

fn parse_offset(v: Option<&Value>) -> [i32; 3] {
    match v.and_then(|v| v.as_array()) {
        Some(arr) if arr.len() == 3 => [
            arr[0].as_i64().unwrap_or(0) as i32,
            arr[1].as_i64().unwrap_or(0) as i32,
            arr[2].as_i64().unwrap_or(0) as i32,
        ],
        _ => [0, 0, 0],
    }
}

fn parse_predicate_list(v: Option<&Value>) -> Result<Vec<BlockPredicate>, String> {
    let arr = v
        .and_then(|v| v.as_array())
        .ok_or("liste de prédicats attendue")?;
    arr.iter().map(parse_block_predicate).collect()
}

/// `blocks` : `"minecraft:air"` ou `["minecraft:dirt", …]`.
pub(crate) fn parse_block_list(v: Option<&Value>) -> Result<Vec<u16>, String> {
    let mut out = Vec::new();
    match v {
        Some(Value::String(s)) => {
            if let Some(tag) = s.strip_prefix('#') {
                out.extend(super::tags::tag_blocks(tag));
            } else {
                out.push(resolve_block_name(s)?);
            }
        }
        Some(Value::Array(arr)) => {
            for entry in arr {
                let s = entry.as_str().ok_or("nom de bloc attendu")?;
                if let Some(tag) = s.strip_prefix('#') {
                    out.extend(super::tags::tag_blocks(tag));
                } else {
                    out.push(resolve_block_name(s)?);
                }
            }
        }
        _ => return Err("liste de blocs attendue".to_string()),
    }
    Ok(out)
}

/// `fluids` : `"minecraft:water"`, `"minecraft:empty"` ou une liste.
fn parse_fluid_list(v: Option<&Value>) -> Result<Vec<u16>, String> {
    let mut out = Vec::new();
    let mut push = |s: &str| -> Result<(), String> {
        let short = s.strip_prefix("minecraft:").unwrap_or(s);
        if short == "empty" {
            out.push(u16::MAX);
        } else {
            out.push(resolve_block_name(s)?);
        }
        Ok(())
    };
    match v {
        Some(Value::String(s)) => push(s)?,
        Some(Value::Array(arr)) => {
            for entry in arr {
                push(entry.as_str().ok_or("nom de fluide attendu")?)?;
            }
        }
        _ => return Err("liste de fluides attendue".to_string()),
    }
    Ok(out)
}

/// Résout un nom de bloc en ID Prismarine.
pub fn resolve_block_name(name: &str) -> Result<u16, String> {
    let short = name.strip_prefix("minecraft:").unwrap_or(name);
    // Les JSON référencent parfois des **fluides** (`flowing_water`,
    // `flowing_lava`, `empty`) comme blocs : Prismarine ne liste que les blocs
    // sources (`water`, `lava`) et l'air.
    let alias = match short {
        "flowing_water" => Some("water"),
        "flowing_lava" => Some("lava"),
        "empty" => Some("air"),
        _ => None,
    };
    if let Some(alias) = alias {
        if let Some(id) = crate::minecraft_data::id_by_name(alias) {
            return Ok(id);
        }
    }
    crate::minecraft_data::id_by_name(short).ok_or_else(|| format!("bloc inconnu : {name}"))
}

/// Résout un état de bloc (`{"Name": …, "Properties": {…}}`).
pub fn parse_state(v: Option<&Value>) -> Result<u16, String> {
    // Forme courte : un simple nom de bloc (`"minecraft:glow_lichen"`).
    if let Some(name) = v.and_then(|v| v.as_str()) {
        return Ok(default_state(resolve_block_name(name)?));
    }
    let obj = v
        .and_then(|v| v.as_object())
        .ok_or("état de bloc attendu")?;
    let name = obj
        .get("Name")
        .and_then(|n| n.as_str())
        .ok_or("état sans Name")?;
    let block = resolve_block_name(name)?;
    let mut props: Vec<(String, String)> = Vec::new();
    if let Some(map) = obj.get("Properties").and_then(|p| p.as_object()) {
        for (k, v) in map {
            if let Some(s) = v.as_str() {
                props.push((k.clone(), s.to_string()));
            }
        }
    }
    if props.is_empty() {
        return Ok(default_state(block));
    }
    let refs: Vec<(&str, &str)> = props
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    Ok(state_with(block, &refs).unwrap_or_else(|| default_state(block)))
}

// ─────────────────────────────────────────────────────────────────────────────
// `can_survive` — port ciblé des `Block.canSurvive` de la décoration overworld
// ─────────────────────────────────────────────────────────────────────────────

/// Règle de survie d'un bloc (`can_survive`) : la chaîne de noms Vanilla est
/// résolue une seule fois par bloc dans une table dense (`SURVIVE_KIND_TABLE`),
/// puis le chemin chaud n'a plus qu'un match d'énumération au lieu de
/// `block_name` + comparaisons de chaînes à chaque position candidate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SurviveKind {
    /// Aucune contrainte connue (repli documenté : `true`).
    Unknown,
    /// `BushBlock.mayPlaceOn` : `#minecraft:dirt` (ou farmland).
    Dirt,
    /// `CactusBlock.canSurvive`.
    Cactus,
    /// `SugarCaneBlock.canSurvive`.
    SugarCane,
    /// `BambooStalkBlock.canSurvive`.
    Bamboo,
    /// `SeagrassBlock.canSurvive` : sol stable dessous, hors magma.
    Seagrass,
    /// `TallSeagrassBlock.canSurvive` (moitié basse, dans l'eau).
    TallSeagrass,
    /// `GrowingPlantBlock.canSurvive` (kelp) : attache en dessous, hors magma.
    Kelp,
    /// `DeadBushBlock.mayPlaceOn` (`#dead_bush_may_place_on`).
    DeadBush,
    /// `WaterlilyBlock.mayPlaceOn` : eau ou glace dessous, pas de fluide ici.
    LilyPad,
    /// `MushroomBlock.canSurvive` : support plein ou `#mushroom_grow_block`.
    Mushroom,
    /// `SporeBlossomBlock.canSurvive` : plafond porteur au-dessus, pas d'eau.
    SporeBlossom,
    /// `HangingRootsBlock.canSurvive` : plafond porteur au-dessus.
    HangingRoots,
    /// `CarpetBlock.canSurvive` : bloc non vide dessous.
    Carpet,
    /// `RootsBlock.mayPlaceOn` / `NetherSproutsBlock.mayPlaceOn`.
    NetherRoots,
    /// `FungusBlock.canSurvive` : nylium cramoisi.
    CrimsonFungus,
    /// `FungusBlock.canSurvive` : nylium biscornu.
    WarpedFungus,
    /// `FireBlock.canSurvive` : base solide.
    Fire,
    /// `SoulFireBlock.canSurviveOnBlock` : `#soul_fire_base_blocks`.
    SoulFire,
}

fn survive_kind_of_name(name: &str) -> SurviveKind {
    match name {
        "oak_sapling" | "spruce_sapling" | "birch_sapling" | "jungle_sapling"
        | "acacia_sapling" | "dark_oak_sapling" | "cherry_sapling" | "mangrove_propagule"
        | "short_grass" | "grass" | "fern" | "dandelion" | "poppy" | "blue_orchid" | "allium"
        | "azure_bluet" | "red_tulip" | "orange_tulip" | "white_tulip" | "pink_tulip"
        | "oxeye_daisy" | "cornflower" | "lily_of_the_valley" | "wither_rose" | "torchflower"
        | "pink_petals" | "sunflower" | "lilac" | "rose_bush" | "peony" | "large_fern"
        | "tall_grass" | "sweet_berry_bush" | "melon_stem" | "pumpkin_stem"
        | "big_dripleaf" | "azalea" | "flowering_azalea" => SurviveKind::Dirt,
        "cactus" => SurviveKind::Cactus,
        "sugar_cane" => SurviveKind::SugarCane,
        "bamboo" => SurviveKind::Bamboo,
        "seagrass" => SurviveKind::Seagrass,
        "tall_seagrass" => SurviveKind::TallSeagrass,
        "kelp" | "kelp_plant" => SurviveKind::Kelp,
        "dead_bush" => SurviveKind::DeadBush,
        "lily_pad" => SurviveKind::LilyPad,
        "brown_mushroom" | "red_mushroom" => SurviveKind::Mushroom,
        "spore_blossom" => SurviveKind::SporeBlossom,
        "hanging_roots" => SurviveKind::HangingRoots,
        "moss_carpet" => SurviveKind::Carpet,
        "crimson_roots" | "warped_roots" | "nether_sprouts" => SurviveKind::NetherRoots,
        "crimson_fungus" => SurviveKind::CrimsonFungus,
        "warped_fungus" => SurviveKind::WarpedFungus,
        "fire" => SurviveKind::Fire,
        "soul_fire" => SurviveKind::SoulFire,
        _ => SurviveKind::Unknown,
    }
}

static SURVIVE_KIND_TABLE: std::sync::OnceLock<Vec<SurviveKind>> = std::sync::OnceLock::new();

#[inline]
fn survive_kind(block: u16) -> SurviveKind {
    let count = crate::minecraft_data::block_count();
    if count == 0 {
        return survive_kind_of_name(crate::minecraft_data::block_name(block));
    }
    let table = SURVIVE_KIND_TABLE.get_or_init(|| {
        (0..count)
            .map(|id| survive_kind_of_name(crate::minecraft_data::block_name(id as u16)))
            .collect()
    });
    table
        .get(block as usize)
        .copied()
        .unwrap_or_else(|| survive_kind_of_name(crate::minecraft_data::block_name(block)))
}

/// `BlockState.canSurvive(level, pos)` pour les blocs posés par les features de
/// l'overworld. Repli documenté : `true` (le bloc n'a pas de contrainte connue).
pub fn can_survive(state: u16, level: &impl BlockGetter, x: i32, y: i32, z: i32) -> bool {
    let block = block_of_state(state);
    can_survive_with_kind(survive_kind(block), block, level, x, y, z)
}

#[inline]
fn state_name(state: u16) -> &'static str {
    crate::minecraft_data::block_name(block_of_state(state))
}

/// `FluidState.getType() == Fluids.WATER` approché par le bloc (`water`).
#[inline]
fn is_water_state(state: u16) -> bool {
    state_name(state) == "water"
}

/// `isWaterAt` / « position porteuse de fluide » (`water`, `lava`, colonne).
#[inline]
fn is_liquid_state(state: u16) -> bool {
    matches!(state_name(state), "water" | "lava" | "bubble_column")
}

#[inline]
fn can_survive_with_kind(
    kind: SurviveKind,
    block: u16,
    level: &impl BlockGetter,
    x: i32,
    y: i32,
    z: i32,
) -> bool {
    if kind == SurviveKind::Unknown {
        return true;
    }
    let below_state = level.get_state(x, y - 1, z);
    let below = block_of_state(below_state);
    let below_name = crate::minecraft_data::block_name(below);
    let sturdy_up = || super::shape_update::is_face_sturdy(below_state, Dir::Up);
    match kind {
        SurviveKind::Dirt => super::tags::is_in_tag("minecraft:dirt", below),
        // `CactusBlock.canSurvive` : sable/cactus dessous, pas de voisin solide
        // ni de lave, bloc au-dessus non liquide.
        SurviveKind::Cactus => {
            let ok_below = super::tags::is_in_tag("minecraft:sand", below) || below == block;
            let neighbors_free = [(-1, 0), (1, 0), (0, -1), (0, 1)].iter().all(|(dx, dz)| {
                let s = block_of_state(level.get_state(x + dx, y, z + dz));
                !crate::world::chunk::Chunk::is_solid(s) && s != super::blocks::BLOCK_LAVA
            });
            let above = block_of_state(level.get_state(x, y + 1, z));
            ok_below && neighbors_free && !is_fluid_block(above)
        }
        // `SugarCaneBlock.canSurvive` : `#dirt`/`#sand` dessous + eau (ou glace
        // givrée) au niveau du bloc **du dessous**.
        SurviveKind::SugarCane => {
            if below == block {
                return true;
            }
            let soil = super::tags::is_in_tag("minecraft:dirt", below)
                || super::tags::is_in_tag("minecraft:sand", below);
            soil && [(-1, 0), (1, 0), (0, -1), (0, 1)].iter().any(|(dx, dz)| {
                block_of_state(level.get_state(x + dx, y - 1, z + dz)) == super::blocks::BLOCK_WATER
            })
        }
        // `BambooStalkBlock.canSurvive` : `#bamboo_plantable_on`.
        SurviveKind::Bamboo => {
            super::tags::is_in_tag("minecraft:bamboo_plantable_on", below)
                || below == super::tags::block_id("minecraft:bamboo")
        }
        // `SeagrassBlock` (BushBlock) : `mayPlaceOn` = face supérieure stable,
        // hors bloc de magma.
        SurviveKind::Seagrass => below_name != "magma_block" && sturdy_up(),
        // `TallSeagrassBlock.canSurvive` moitié basse : eau source à la
        // position + sol stable dessous (hors magma).
        SurviveKind::TallSeagrass => {
            below_name != "magma_block"
                && sturdy_up()
                && is_water_state(level.get_state(x, y, z))
        }
        // `GrowingPlantBlock.canSurvive` (kelp) : tête/segment kelp dessous, ou
        // face stable, jamais du magma.
        SurviveKind::Kelp => {
            if below_name == "magma_block" {
                return false;
            }
            matches!(below_name, "kelp" | "kelp_plant") || sturdy_up()
        }
        // `DeadBushBlock.mayPlaceOn` (`#dead_bush_may_place_on`).
        SurviveKind::DeadBush => {
            super::tags::is_in_tag("minecraft:sand", below)
                || super::tags::is_in_tag("minecraft:terracotta", below)
                || super::tags::is_in_tag("minecraft:dirt", below)
        }
        // `WaterlilyBlock.mayPlaceOn` : dessous = eau ou glace, position sans
        // fluide (l'étang ne doit pas recouvrir le nénuphar).
        SurviveKind::LilyPad => {
            let below_ok = is_water_state(level.get_state(x, y - 1, z))
                || matches!(below_name, "ice" | "packed_ice" | "blue_ice" | "frosted_ice");
            below_ok && !is_liquid_state(level.get_state(x, y, z))
        }
        // `MushroomBlock.canSurvive` : `#mushroom_grow_block` ou support plein
        // (`isSolidRender`) ; la condition de luminosité < 13 est sans objet
        // dans la région de génération (pas de lumière calculée).
        SurviveKind::Mushroom => {
            super::tags::is_in_tag("minecraft:mushroom_grow_block", below)
                || super::shape_update::is_solid_render_state(level.get_state(x, y - 1, z))
        }
        // `SporeBlossomBlock.canSurvive` : `canSupportCenter(above, DOWN)` et
        // pas d'eau à la position.
        SurviveKind::SporeBlossom => {
            let above = level.get_state(x, y + 1, z);
            super::shape_update::can_support_center_state(above, Dir::Down)
                && !is_water_state(level.get_state(x, y, z))
        }
        // `HangingRootsBlock.canSurvive` : face inférieure stable au-dessus.
        SurviveKind::HangingRoots => {
            let above = level.get_state(x, y + 1, z);
            super::shape_update::is_face_sturdy(above, Dir::Down)
        }
        // `CarpetBlock.canSurvive` : bloc non vide en dessous.
        SurviveKind::Carpet => !crate::world::block::is_air_state(level.get_state(x, y - 1, z)),
        // `RootsBlock.mayPlaceOn` / `NetherSproutsBlock.mayPlaceOn` :
        // `#nylium` + `soul_soil` + `#dirt`.
        SurviveKind::NetherRoots => {
            super::tags::is_in_tag("minecraft:nylium", below)
                || below_name == "soul_soil"
                || super::tags::is_in_tag("minecraft:dirt", below)
        }
        // `FungusBlock.canSurvive` : le nylium du biome est exigé.
        SurviveKind::CrimsonFungus => below_name == "crimson_nylium",
        SurviveKind::WarpedFungus => below_name == "warped_nylium",
        // `FireBlock.canSurvive` : base solide (`isFaceSturdy` approximé par
        // « bloc plein » ; les voisins inflammables ne sont pas simulés).
        SurviveKind::Fire => crate::world::chunk::Chunk::is_solid(below),
        // `SoulFireBlock.canSurviveOnBlock` : `#soul_fire_base_blocks`.
        SurviveKind::SoulFire => super::tags::is_in_tag("minecraft:soul_fire_base_blocks", below),
        SurviveKind::Unknown => true,
    }
}

/// Vrai si le bloc (par nom) est un « air ou remplaçable par un arbre »
/// (`TreeFeature.validTreePos`).
pub fn valid_tree_pos(level: &impl BlockGetter, x: i32, y: i32, z: i32) -> bool {
    let state = level.get_state(x, y, z);
    if is_air_state(state) {
        return true;
    }
    super::tags::is_in_tag("minecraft:replaceable_by_trees", block_of_state(state))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeLevel(Vec<(i32, i32, i32, u16)>);

    impl BlockGetter for FakeLevel {
        fn get_state(&self, x: i32, y: i32, z: i32) -> u16 {
            self.0
                .iter()
                .find(|(a, b, c, _)| *a == x && *b == y && *c == z)
                .map(|(_, _, _, s)| *s)
                .unwrap_or(0)
        }
        fn min_y(&self) -> i32 {
            -64
        }
        fn max_y(&self) -> i32 {
            320
        }
    }

    #[test]
    fn matching_blocks_with_offset() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let stone = resolve_block_name("minecraft:stone").unwrap();
        let level = FakeLevel(vec![(0, 63, 0, default_state(stone))]);
        let pred = parse_block_predicate(&serde_json::json!({
            "type": "minecraft:matching_blocks",
            "blocks": "minecraft:stone",
            "offset": [0, -1, 0],
        }))
        .unwrap();
        assert!(pred.test(&level, 0, 64, 0));
        assert!(!pred.test(&level, 0, 65, 0));
    }

    #[test]
    fn not_and_all_of() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let pred = parse_block_predicate(&serde_json::json!({
            "type": "minecraft:all_of",
            "predicates": [
                {"type": "minecraft:matching_blocks", "blocks": "minecraft:air"},
                {"type": "minecraft:not",
                 "predicate": {"type": "minecraft:matching_blocks", "blocks": "minecraft:powder_snow"}},
            ],
        }))
        .unwrap();
        let level = FakeLevel(vec![]);
        assert!(pred.test(&level, 0, 0, 0));
    }

    /// Équivalence stricte de la table dense `survive_kind` avec la
    /// classification par nom sur **tous** les blocs du registre.
    #[test]
    fn table_survie_egale_calcul_par_nom() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let count = crate::minecraft_data::block_count();
        assert!(count > 0);
        for block in 0..count as u16 {
            let expected = survive_kind_of_name(crate::minecraft_data::block_name(block));
            assert_eq!(survive_kind(block), expected, "bloc {block}");
        }
    }

    /// **Survie des plantes de bord de lac** : les règles `canSurvive` des
    /// blocs posés par `SimpleBlockFeature`/`Feature` ne sont pas `true` par
    /// défaut. Sans elles, `patch_waterlily` (qui ne filtre que `air`) posait
    /// des nénuphars sur la terre ferme autour des lacs/marais, et les
    /// champignons/mort-bois pouvaient flotter sur l'eau.
    #[test]
    fn survie_des_plantes_de_bord_de_lac() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let id = |name: &str| resolve_block_name(name).unwrap();
        let state = |name: &str| default_state(id(name));

        let lily = state("lily_pad");
        // Eau dessous, air au-dessus → OK ; sol ferme → refusé ; eau à la
        // position (nénuphar immergé) → refusé ; glace dessous → OK.
        let pond = FakeLevel(vec![(0, -1, 0, state("water"))]);
        assert!(can_survive(lily, &pond, 0, 0, 0), "nénuphar sur l'eau");
        let land = FakeLevel(vec![(0, -1, 0, state("grass_block"))]);
        assert!(
            !can_survive(lily, &land, 0, 0, 0),
            "pas de nénuphar sur la terre ferme"
        );
        let submerged = FakeLevel(vec![
            (0, -1, 0, state("water")),
            (0, 0, 0, state("water")),
        ]);
        assert!(
            !can_survive(lily, &submerged, 0, 0, 0),
            "nénuphar uniquement dans un bloc sans fluide"
        );
        let ice = FakeLevel(vec![(0, -1, 0, state("ice"))]);
        assert!(can_survive(lily, &ice, 0, 0, 0), "nénuphar sur glace");

        let dead_bush = state("dead_bush");
        let sand = FakeLevel(vec![(0, -1, 0, state("sand"))]);
        let stone_ground = FakeLevel(vec![(0, -1, 0, state("stone"))]);
        assert!(can_survive(dead_bush, &sand, 0, 0, 0));
        assert!(
            !can_survive(dead_bush, &stone_ground, 0, 0, 0),
            "buisson mort : pas sur la pierre"
        );

        let seagrass = state("seagrass");
        let water_above_sand = FakeLevel(vec![
            (0, -1, 0, state("sand")),
            (0, 0, 0, state("water")),
        ]);
        let water_above_magma = FakeLevel(vec![
            (0, -1, 0, state("magma_block")),
            (0, 0, 0, state("water")),
        ]);
        assert!(can_survive(seagrass, &water_above_sand, 0, 0, 0));
        assert!(!can_survive(seagrass, &water_above_magma, 0, 0, 0));

        let tall_seagrass = state("tall_seagrass");
        assert!(can_survive(tall_seagrass, &water_above_sand, 0, 0, 0));
        let dry_sand = FakeLevel(vec![(0, -1, 0, state("sand"))]);
        assert!(
            !can_survive(tall_seagrass, &dry_sand, 0, 0, 0),
            "grande herbe marine : uniquement dans l'eau"
        );

        let kelp = state("kelp");
        assert!(can_survive(kelp, &water_above_sand, 0, 0, 0));
        assert!(!can_survive(kelp, &water_above_magma, 0, 0, 0));
        let kelp_on_kelp = FakeLevel(vec![
            (0, -1, 0, state("kelp_plant")),
            (0, 0, 0, state("water")),
        ]);
        assert!(can_survive(kelp, &kelp_on_kelp, 0, 0, 0));

        let mushroom = state("brown_mushroom");
        let mushroom_dirt = FakeLevel(vec![(0, -1, 0, state("dirt"))]);
        let mushroom_water = FakeLevel(vec![(0, -1, 0, state("water"))]);
        assert!(can_survive(mushroom, &mushroom_dirt, 0, 0, 0));
        assert!(
            !can_survive(mushroom, &mushroom_water, 0, 0, 0),
            "champignon : pas sur l'eau"
        );

        let spore = state("spore_blossom");
        let ceiling = FakeLevel(vec![(0, 1, 0, state("stone"))]);
        let no_ceiling = FakeLevel(vec![]);
        assert!(can_survive(spore, &ceiling, 0, 0, 0));
        assert!(!can_survive(spore, &no_ceiling, 0, 0, 0));

        let roots = state("hanging_roots");
        assert!(can_survive(roots, &ceiling, 0, 0, 0));
        assert!(!can_survive(roots, &no_ceiling, 0, 0, 0));

        let carpet = state("moss_carpet");
        assert!(can_survive(carpet, &stone_ground, 0, 0, 0));
        assert!(!can_survive(carpet, &no_ceiling, 0, 0, 0));
    }

    /// Divers blocs qui exercent toutes les branches de `can_survive` (sol
    /// `dirt`, sable, nylium, air) + états de plantes variés.
    struct SolFixe(u16);
    impl BlockGetter for SolFixe {
        fn get_state(&self, _x: i32, y: i32, _z: i32) -> u16 {
            if y < 0 {
                default_state(self.0)
            } else {
                0
            }
        }
        fn min_y(&self) -> i32 {
            -64
        }
        fn max_y(&self) -> i32 {
            320
        }
    }

    /// Mesure reproductible : 2 000 000 classements `survive_kind` (table dense)
    /// contre l'ancien dispatch `block_name` + chaîne de noms.
    /// `cargo test --bin minecraft_rs --profile test bench_can_survive_dense -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_can_survive_dense() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        const N: usize = 2_000_000;
        let blocks: Vec<u16> = [
            "oak_sapling",
            "dandelion",
            "grass",
            "cactus",
            "sugar_cane",
            "bamboo",
            "seagrass",
            "crimson_roots",
            "crimson_fungus",
            "fire",
            "soul_fire",
            "stone",
        ]
        .iter()
        .map(|n| resolve_block_name(n).unwrap())
        .collect();
        let mut checksum = 0u64;
        let mut best_old = f64::MAX;
        let mut best_new = f64::MAX;
        let sol_dirt = SolFixe(resolve_block_name("minecraft:dirt").unwrap());
        let sol_sand = SolFixe(resolve_block_name("minecraft:sand").unwrap());
        for round in 0..10 {
            let level = if round % 2 == 0 { &sol_dirt } else { &sol_sand };
            let start = std::time::Instant::now();
            for i in 0..N {
                let block = blocks[i % blocks.len()];
                let kind = survive_kind_of_name(crate::minecraft_data::block_name(block));
                if can_survive_with_kind(kind, block, level, 0, 64, 0) {
                    checksum += 1;
                }
            }
            let elapsed = start.elapsed().as_secs_f64() * 1000.0;
            if round % 2 == 0 {
                best_old = best_old.min(elapsed);
            }
            let start = std::time::Instant::now();
            for i in 0..N {
                let block = blocks[i % blocks.len()];
                let kind = survive_kind(block);
                if can_survive_with_kind(kind, block, level, 0, 64, 0) {
                    checksum += 1;
                }
            }
            let elapsed = start.elapsed().as_secs_f64() * 1000.0;
            if round % 2 == 0 {
                best_new = best_new.min(elapsed);
            }
        }
        eprintln!(
            "bench_can_survive ({N} appels, sol dirt, meilleur de 5) : ancien dispatch par nom {best_old:.3} ms → table dense {best_new:.3} ms (gain ×{:.1})",
            best_old / best_new
        );
        assert!(checksum > 0);
    }
}
