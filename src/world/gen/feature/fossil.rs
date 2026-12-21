//! `FossilFeature` (1.20.1) : fossiles d'os de l'overworld.
//!
//! Port de `world/level/levelgen/feature/FossilFeature.java` et
//! `FossilFeatureConfiguration.java`. Le fossile est un template NBT
//! (`fossil/spine_*`/`fossil/skull_*`) posé sous le sol, tourné au hasard ; un
//! second template (« overlay ») est posé par-dessus avec les processeurs de la
//! liste `fossil_coal`/`fossil_diamonds`.
//!
//! Le placement utilise le moteur de processeurs commun
//! ([`super::super::structure::template::Processor`]) : les 11 types de
//! `StructureProcessor` 1.20.1 sont parsés, les règles `RuleProcessor`
//! supportent les 6 `RuleTest` (`always_true`, `block_match`,
//! `blockstate_match`, `tag_match`, `random_block_match`,
//! `random_blockstate_match`) pour l'entrée **et** la localisation, ainsi que
//! les `PosRuleTest` (`linear_pos`, `axis_aligned_linear_pos`). Comme Java,
//! `FossilFeature` passe `settings.setRandom(featureRng)` : `getRandomPalette`
//! et `BlockRotProcessor`/`BlockAgeProcessor` consomment ce RNG de feature,
//! tandis que `RuleProcessor` crée un RNG positionnel
//! `RandomSource.create(Mth.getSeed(pos))` par bloc.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use serde_json::Value;

use super::super::chunk_gen::HeightmapKind;
use super::super::rng::Rng;
use super::super::structure::bounding::BoundingBox;
use super::super::structure::piece::{rotate_state, transform_pos, Mirror, Rotation, StructureWorld};
use super::super::structure::template::{
    parse_processor, Processor, StructurePlaceSettings, StructureTemplate,
};
use super::{Pos, WorldGenRegion};
use crate::world::block::block_of_state;

/// `FossilFeatureConfiguration` (listes de templates + processeurs résolus).
#[derive(Clone, Debug)]
pub struct FossilConfig {
    /// `fossil_structures` (noms courts, ex. `fossil/spine_1`).
    pub fossil_structures: Vec<String>,
    /// `overlay_structures` (même longueur que `fossil_structures`).
    pub overlay_structures: Vec<String>,
    pub fossil_processors: Rc<Vec<Processor>>,
    pub overlay_processors: Rc<Vec<Processor>>,
    pub max_empty_corners_allowed: i32,
}

/// Parse la configuration `fossil` et résout ses `processor_list`.
pub fn parse_fossil_config(root: &Path, config: &Value) -> Result<FossilConfig, String> {
    let fossil_structures = parse_name_list(config.get("fossil_structures"), "fossil_structures")?;
    let overlay_structures =
        parse_name_list(config.get("overlay_structures"), "overlay_structures")?;
    if fossil_structures.is_empty() {
        return Err("fossil : `fossil_structures` vide".to_string());
    }
    if fossil_structures.len() != overlay_structures.len() {
        return Err(
            "fossil : `fossil_structures` et `overlay_structures` de longueurs différentes"
                .to_string(),
        );
    }
    let max_empty_corners_allowed = config
        .get("max_empty_corners_allowed")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    if !(0..=7).contains(&max_empty_corners_allowed) {
        return Err("fossil : `max_empty_corners_allowed` hors de 0..=7".to_string());
    }
    let fossil_processors = Rc::new(load_processor_list(
        root,
        config
            .get("fossil_processors")
            .and_then(|v| v.as_str())
            .ok_or("fossil : `fossil_processors` manquant")?,
    )?);
    let overlay_processors = Rc::new(load_processor_list(
        root,
        config
            .get("overlay_processors")
            .and_then(|v| v.as_str())
            .ok_or("fossil : `overlay_processors` manquant")?,
    )?);
    Ok(FossilConfig {
        fossil_structures,
        overlay_structures,
        fossil_processors,
        overlay_processors,
        max_empty_corners_allowed: max_empty_corners_allowed as i32,
    })
}

fn parse_name_list(value: Option<&Value>, field: &str) -> Result<Vec<String>, String> {
    let list = value
        .and_then(|v| v.as_array())
        .ok_or_else(|| format!("fossil : `{field}` manquant"))?;
    let mut out = Vec::with_capacity(list.len());
    for entry in list {
        let name = entry
            .as_str()
            .ok_or_else(|| format!("fossil : `{field}` contient un nom non textuel"))?;
        out.push(short_name(name).to_string());
    }
    Ok(out)
}

fn short_name(name: &str) -> &str {
    name.strip_prefix("minecraft:").unwrap_or(name)
}

/// Charge `processor_list/<nom>.json` (processeurs Vanilla 1.20.1 complets).
fn load_processor_list(root: &Path, name: &str) -> Result<Vec<Processor>, String> {
    let short = short_name(name);
    let path = root.join("processor_list").join(format!("{short}.json"));
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("lecture impossible de {} : {}", path.display(), e))?;
    let json: Value = serde_json::from_str(&text)
        .map_err(|e| format!("JSON invalide dans {} : {}", path.display(), e))?;
    let mut out = Vec::new();
    let mut unsupported = Vec::new();
    if let Some(list) = json.get("processors").and_then(|v| v.as_array()) {
        for processor in list {
            match parse_processor(processor, &mut unsupported)? {
                Some(p) => out.push(p),
                None => {
                    let ty = processor
                        .get("processor_type")
                        .and_then(|v| v.as_str())
                        .unwrap_or("?");
                    return Err(format!("fossil : processeur non porté `{ty}`"));
                }
            }
        }
    }
    if !unsupported.is_empty() {
        return Err(format!(
            "fossil : processeurs non portés : {}",
            unsupported.join(", ")
        ));
    }
    Ok(out)
}

/// `FossilFeature.place`.
pub fn place_fossil(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    origin: Pos,
    config: &FossilConfig,
) -> bool {
    let rotation = Rotation::random(rng);
    let index = rng.next_int_bounded(config.fossil_structures.len() as i32) as usize;
    let generator = region.generator();
    let Ok(template) = generator.template(&config.fossil_structures[index]) else {
        return false;
    };
    let Ok(overlay) = generator.template(&config.overlay_structures[index]) else {
        return false;
    };
    // `new ChunkPos(origin)` et boîte élargie de 16 blocs.
    let chunk_x = origin.x >> 4;
    let chunk_z = origin.z >> 4;
    let mut settings = StructurePlaceSettings::default().set_rotation(rotation);
    settings.bounding_box = Some(BoundingBox::new(
        chunk_x * 16 - 16,
        region.min_y(),
        chunk_z * 16 - 16,
        chunk_x * 16 + 15 + 16,
        region.max_y(),
        chunk_z * 16 + 15 + 16,
    ));
    let size = template.size_rotated(rotation);
    let pos1 = (origin.x - size.0 / 2, origin.y, origin.z - size.2 / 2);
    let mut j = origin.y;
    for k in 0..size.0 {
        for l in 0..size.2 {
            j = j.min(region.get_height(HeightmapKind::OceanFloorWg, pos1.0 + k, pos1.2 + l));
        }
    }
    let i1 = (j - 15 - rng.next_int_bounded(10)).max(region.min_y() + 10);
    let pos2 = zero_position_with_transform((pos1.0, i1, pos1.2), rotation, &template);
    if count_empty_corners(region, &template.bounding_box(&settings, pos2))
        > config.max_empty_corners_allowed
    {
        return false;
    }
    // Les deux `placeInWorld` partagent le même RNG de feature (palette +
    // `BlockRotProcessor`), comme `StructurePlaceSettings.setRandom(randomsource)`.
    let mut fossil_settings = settings.clone();
    fossil_settings.processors = config.fossil_processors.as_ref().clone();
    let mut adapter = RegionStructureWorld {
        region: RefCell::new(region),
    };
    let _ = template.place_in_world_with_rng(
        &mut adapter,
        pos2,
        pos2,
        &fossil_settings,
        rng,
    );
    let mut overlay_settings = settings.clone();
    overlay_settings.processors = config.overlay_processors.as_ref().clone();
    let _ = overlay.place_in_world_with_rng(
        &mut adapter,
        pos2,
        pos2,
        &overlay_settings,
        rng,
    );
    true
}

/// Adaptateur `WorldGenRegion` → [`StructureWorld`] pour réutiliser
/// `StructureTemplate::placeInWorldWithRng`. Le RNG (`settings.random`) est
/// passé séparément, donc aucun RNG positionnel n'est dérivé de `seed()`.
struct RegionStructureWorld<'a, 'b> {
    region: RefCell<&'a mut WorldGenRegion<'b>>,
}

impl StructureWorld for RegionStructureWorld<'_, '_> {
    fn get_state(&self, x: i32, y: i32, z: i32) -> u16 {
        self.region.borrow().get_state(x, y, z)
    }

    fn set_state(&mut self, x: i32, y: i32, z: i32, state: u16) {
        self.region.borrow_mut().set_state(x, y, z, state);
    }

    fn get_height(&self, kind: HeightmapKind, x: i32, z: i32) -> i32 {
        self.region.borrow_mut().get_height(kind, x, z)
    }

    fn min_y(&self) -> i32 {
        self.region.borrow().min_y()
    }

    fn max_y(&self) -> i32 {
        self.region.borrow().max_y()
    }

    fn seed(&self) -> i64 {
        self.region.borrow().generator().seed
    }

    fn template(&self, name: &str) -> Option<Rc<StructureTemplate>> {
        let short = short_name(name);
        self.region.borrow().generator().template(short).ok()
    }
}

/// `StructureTemplate.getZeroPositionWithTransform(pos, Mirror.NONE, rotation)`
/// (Mirror.NONE : `i = j = 0` dans la version Java).
fn zero_position_with_transform(
    pos: (i32, i32, i32),
    rotation: Rotation,
    template: &StructureTemplate,
) -> (i32, i32, i32) {
    let (size_x, _, size_z) = template.size;
    match rotation {
        Rotation::None => pos,
        Rotation::CounterClockwise90 => (pos.0, pos.1, pos.2 + size_x - 1),
        Rotation::Clockwise90 => (pos.0 + size_z - 1, pos.1, pos.2),
        Rotation::Clockwise180 => (pos.0 + size_x - 1, pos.1, pos.2 + size_z - 1),
    }
}

/// `FossilFeature.countEmptyCorners` : les 8 coins de la boîte, comptés s'ils
/// sont de l'air, de la lave ou de l'eau.
fn count_empty_corners(region: &WorldGenRegion, bbox: &BoundingBox) -> i32 {
    let lava = crate::minecraft_data::id_by_name("lava").unwrap_or(u16::MAX);
    let water = crate::minecraft_data::id_by_name("water").unwrap_or(u16::MAX);
    let mut count = 0;
    for x in [bbox.min_x, bbox.max_x] {
        for y in [bbox.min_y, bbox.max_y] {
            for z in [bbox.min_z, bbox.max_z] {
                let state = region.get_state(x, y, z);
                let block = block_of_state(state);
                if crate::world::block::is_air_state(state) || block == lava || block == water {
                    count += 1;
                }
            }
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    fn template(size: (i32, i32, i32)) -> StructureTemplate {
        StructureTemplate {
            size,
            palettes: Vec::new(),
            entities: Vec::new(),
        }
    }

    /// Les `processor_list` de fossiles passent par le parseur partagé : tous
    /// les `RuleTest` 1.20.1 (dont `blockstate_match` et localisation
    /// `block_match`/`blockstate_match`), les `PosRuleTest` (`linear_pos`,
    /// `axis_aligned_linear_pos`) et les 11 processeurs sont acceptés ; un type
    /// inconnu est refusé explicitement (pas de repli silencieux).
    #[test]
    fn fossil_config_parses_extended_processors_rules_and_rejects_unknown() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let dir = tempfile::tempdir().expect("tempdir");
        let proc_dir = dir.path().join("processor_list");
        std::fs::create_dir_all(&proc_dir).unwrap();
        let processors = serde_json::json!({
            "processors": [
                {"processor_type": "minecraft:block_rot", "integrity": 0.5},
                {"processor_type": "minecraft:block_age", "mossiness": 0.3},
                {
                    "processor_type": "minecraft:rule",
                    "rules": [{
                        "input_predicate": {
                            "predicate_type": "minecraft:blockstate_match",
                            "block_state": {"Name": "minecraft:coal_ore"}
                        },
                        "location_predicate": {
                            "predicate_type": "minecraft:block_match",
                            "block": "minecraft:stone"
                        },
                        "position_predicate": {
                            "predicate_type": "minecraft:linear_pos",
                            "min_chance": 0.0,
                            "max_chance": 1.0,
                            "min_dist": 0,
                            "max_dist": 16
                        },
                        "output_state": {"Name": "minecraft:diamond_ore"}
                    }]
                },
                {"processor_type": "minecraft:protected_blocks", "value": "#minecraft:features_cannot_replace"},
                {"processor_type": "minecraft:gravity", "heightmap": "WORLD_SURFACE_WG", "offset": 0},
                {"processor_type": "minecraft:block_ignore", "blocks": [{"Name": "minecraft:structure_block"}]},
                {"processor_type": "minecraft:nop"}
            ]
        });
        std::fs::write(
            proc_dir.join("extended.json"),
            serde_json::to_string(&processors).unwrap(),
        )
        .unwrap();
        let config = serde_json::json!({
            "fossil_structures": ["minecraft:fossil/spine_1"],
            "overlay_structures": ["minecraft:fossil/spine_1_coal"],
            "fossil_processors": "minecraft:extended",
            "overlay_processors": "minecraft:extended",
            "max_empty_corners_allowed": 4
        });
        let parsed = parse_fossil_config(dir.path(), &config).expect("config fossile");
        assert_eq!(parsed.fossil_processors.len(), 7);
        assert_eq!(parsed.overlay_processors.len(), 7);
        assert!(matches!(parsed.fossil_processors[0], Processor::BlockRotTagged { .. }));
        assert!(matches!(parsed.fossil_processors[1], Processor::BlockAge { .. }));
        match &parsed.fossil_processors[2] {
            Processor::JsonRule(rules) => {
                assert_eq!(rules.len(), 1);
                assert!(matches!(rules[0].input, crate::world::gen::structure::template::RuleInput::BlockState { .. }));
                assert!(matches!(rules[0].location, crate::world::gen::structure::template::RuleLocation::Block { .. }));
                assert!(matches!(rules[0].position, Some(crate::world::gen::structure::template::PosRule::Linear { .. })));
            }
            _ => panic!("règle attendue"),
        }
        assert!(matches!(parsed.fossil_processors[3], Processor::ProtectedTag(_)));
        assert!(matches!(parsed.fossil_processors[4], Processor::Gravity { .. }));
        assert!(matches!(parsed.fossil_processors[5], Processor::BlockIgnore(_)));
        assert!(matches!(parsed.fossil_processors[6], Processor::Nop));

        std::fs::write(
            proc_dir.join("unknown.json"),
            r#"{"processors":[{"processor_type":"minecraft:unknown_processor"}]}"#,
        )
        .unwrap();
        let mut bad = config.clone();
        bad["fossil_processors"] = serde_json::json!("minecraft:unknown");
        let err = parse_fossil_config(dir.path(), &bad).expect_err("processeur inconnu refusé");
        assert!(err.contains("unknown_processor"), "{err}");
    }

    /// `getZeroPositionWithTransform` : après décalage, le template tourné
    /// occupe exactement `[0, size_rot)` sur x/z (aucun bloc hors de la boîte).
    #[test]
    fn zero_position_aligns_rotated_template() {
        for size_x in 1..=5 {
            for size_z in 1..=5 {
                let template = template((size_x, 1, size_z));
                for rotation in [
                    Rotation::None,
                    Rotation::Clockwise90,
                    Rotation::Clockwise180,
                    Rotation::CounterClockwise90,
                ] {
                    let zero = zero_position_with_transform((0, 0, 0), rotation, &template);
                    let rotated = template.size_rotated(rotation);
                    let mut min = (i32::MAX, i32::MAX);
                    let mut max = (i32::MIN, i32::MIN);
                    for x in [0, size_x - 1] {
                        for z in [0, size_z - 1] {
                            let p = transform_pos((x, 0, z), Mirror::None, rotation, (0, 0, 0));
                            let p = (p.0 + zero.0, p.2 + zero.2);
                            min = (min.0.min(p.0), min.1.min(p.1));
                            max = (max.0.max(p.0), max.1.max(p.1));
                        }
                    }
                    assert_eq!(
                        (min, max),
                        ((0, 0), (rotated.0 - 1, rotated.2 - 1)),
                        "rot={:?}, size=({size_x},{size_z})",
                        rotation
                    );
                }
            }
        }
    }
}
