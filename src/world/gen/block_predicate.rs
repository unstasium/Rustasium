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

/// `BlockState.canSurvive(level, pos)` pour les blocs posés par les features de
/// l'overworld. Repli documenté : `true` (le bloc n'a pas de contrainte connue).
pub fn can_survive(state: u16, level: &impl BlockGetter, x: i32, y: i32, z: i32) -> bool {
    let block = block_of_state(state);
    let name = crate::minecraft_data::block_name(block);
    let below = block_of_state(level.get_state(x, y - 1, z));
    match name {
        // `BushBlock.mayPlaceOn` : `#minecraft:dirt` (herbe comprise).
        "oak_sapling" | "spruce_sapling" | "birch_sapling" | "jungle_sapling"
        | "acacia_sapling" | "dark_oak_sapling" | "cherry_sapling" | "mangrove_propagule"
        | "short_grass" | "grass" | "fern" | "dandelion" | "poppy" | "blue_orchid" | "allium"
        | "azure_bluet" | "red_tulip" | "orange_tulip" | "white_tulip" | "pink_tulip"
        | "oxeye_daisy" | "cornflower" | "lily_of_the_valley" | "wither_rose" | "torchflower"
        | "pink_petals" | "sunflower" | "lilac" | "rose_bush" | "peony" | "large_fern"
        | "tall_grass" | "sweet_berry_bush" | "moss_carpet" | "melon_stem" | "pumpkin_stem"
        | "big_dripleaf" => super::tags::is_in_tag("minecraft:dirt", below),
        // `CactusBlock.canSurvive` : sable/cactus dessous, pas de voisin solide
        // ni de lave, bloc au-dessus non liquide.
        "cactus" => {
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
        "sugar_cane" => {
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
        "bamboo" => {
            super::tags::is_in_tag("minecraft:bamboo_plantable_on", below)
                || below == super::tags::block_id("minecraft:bamboo")
        }
        // `SeagrassBlock`/`KelpBlock` : dans l'eau, sol `#substrate` (dirt/sand/gravel…).
        "seagrass" | "kelp" | "kelp_plant" => true,
        // ── Nether (P7) ────────────────────────────────────────────────────
        // `RootsBlock.mayPlaceOn` / `NetherSproutsBlock.mayPlaceOn` :
        // `#nylium` + `soul_soil` + `#dirt`.
        "crimson_roots" | "warped_roots" | "nether_sprouts" => {
            super::tags::is_in_tag("minecraft:nylium", below)
                || below == super::tags::block_id("minecraft:soul_soil")
                || super::tags::is_in_tag("minecraft:dirt", below)
        }
        // `FungusBlock.canSurvive` : le nylium du biome est exigé.
        "crimson_fungus" => below == super::tags::block_id("minecraft:crimson_nylium"),
        "warped_fungus" => below == super::tags::block_id("minecraft:warped_nylium"),
        // `FireBlock.canSurvive` : base solide (`isFaceSturdy` approximé par
        // « bloc plein » ; les voisins inflammables ne sont pas simulés).
        "fire" => crate::world::chunk::Chunk::is_solid(below),
        // `SoulFireBlock.canSurviveOnBlock` : `#soul_fire_base_blocks`.
        "soul_fire" => super::tags::is_in_tag("minecraft:soul_fire_base_blocks", below),
        _ => true,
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
}
