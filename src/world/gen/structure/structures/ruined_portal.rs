//! `RuinedPortalStructure` + `RuinedPortalPiece` (port de
//! `structures/RuinedPortal*.java`) : portails en ruine NBT (10 petits,
//! 3 géants), avec les processeurs Vanilla (`RuleProcessor` or/lave/netherrack,
//! `BlockAgeProcessor`, `ProtectedBlockProcessor`, `LavaSubmergedBlockProcessor`)
//! et la propagation de netherrack (`spreadNetherrack`).

use std::rc::Rc;

use serde_json::Value;

use super::{Piece, TemplatePiece};
use crate::world::block::{block_of_state, default_state, state_with};
use crate::world::gen::chunk_gen::HeightmapKind;
use crate::world::gen::rng::{random_between_inclusive, Rng};
use crate::world::gen::structure::bounding::BoundingBox;
use crate::world::gen::structure::piece::{Mirror, PieceBase, Rotation, StructureWorld};
use crate::world::gen::structure::template::{
    block_ignore_structure_and_air, block_ignore_structure_block, Processor, Rule,
    StructurePlaceSettings, StructureTemplate,
};
use crate::world::gen::structure::GenContext;

const PORTALS: &[&str] = &[
    "ruined_portal/portal_1",
    "ruined_portal/portal_2",
    "ruined_portal/portal_3",
    "ruined_portal/portal_4",
    "ruined_portal/portal_5",
    "ruined_portal/portal_6",
    "ruined_portal/portal_7",
    "ruined_portal/portal_8",
    "ruined_portal/portal_9",
    "ruined_portal/portal_10",
];
const GIANT_PORTALS: &[&str] = &[
    "ruined_portal/giant_portal_1",
    "ruined_portal/giant_portal_2",
    "ruined_portal/giant_portal_3",
];
const MIN_Y_INDEX: i32 = 15;

/// `RuinedPortalPiece.VerticalPlacement`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerticalPlacement {
    OnLandSurface,
    PartlyBuried,
    OnOceanFloor,
    InMountain,
    Underground,
    InNether,
}

impl VerticalPlacement {
    pub fn parse(name: &str) -> Self {
        match name {
            "partly_buried" => VerticalPlacement::PartlyBuried,
            "on_ocean_floor" => VerticalPlacement::OnOceanFloor,
            "in_mountain" => VerticalPlacement::InMountain,
            "underground" => VerticalPlacement::Underground,
            "in_nether" => VerticalPlacement::InNether,
            _ => VerticalPlacement::OnLandSurface,
        }
    }

    /// `RuinedPortalPiece.getHeightMapType`.
    pub fn heightmap(self) -> HeightmapKind {
        if self == VerticalPlacement::OnOceanFloor {
            HeightmapKind::OceanFloorWg
        } else {
            HeightmapKind::WorldSurfaceWg
        }
    }

    /// `VerticalPlacement.getName()` (champ `VerticalPlacement`).
    pub fn name(self) -> &'static str {
        match self {
            VerticalPlacement::OnLandSurface => "on_land_surface",
            VerticalPlacement::PartlyBuried => "partly_buried",
            VerticalPlacement::OnOceanFloor => "on_ocean_floor",
            VerticalPlacement::InMountain => "in_mountain",
            VerticalPlacement::Underground => "underground",
            VerticalPlacement::InNether => "in_nether",
        }
    }
}

/// `RuinedPortalStructure.Setup`.
#[derive(Clone, Debug)]
pub struct PortalSetup {
    pub placement: VerticalPlacement,
    pub air_pocket_probability: f32,
    pub mossiness: f32,
    pub overgrown: bool,
    pub vines: bool,
    pub can_be_cold: bool,
    pub replace_with_blackstone: bool,
    pub weight: f32,
}

/// `RuinedPortalStructure.Setup.CODEC` (JSON `setups`).
pub fn parse_setups(json: &Value) -> Result<Vec<PortalSetup>, String> {
    let list = json
        .get("setups")
        .and_then(|v| v.as_array())
        .ok_or("ruined_portal : `setups` manquant")?;
    let mut out = Vec::with_capacity(list.len());
    for setup in list {
        out.push(PortalSetup {
            placement: VerticalPlacement::parse(
                setup
                    .get("placement")
                    .and_then(|v| v.as_str())
                    .unwrap_or(""),
            ),
            air_pocket_probability: setup
                .get("air_pocket_probability")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0) as f32,
            mossiness: setup
                .get("mossiness")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0) as f32,
            overgrown: setup
                .get("overgrown")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            vines: setup
                .get("vines")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            can_be_cold: setup
                .get("can_be_cold")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            replace_with_blackstone: setup
                .get("replace_with_blackstone")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            weight: setup.get("weight").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32,
        });
    }
    if out.is_empty() {
        return Err("ruined_portal : `setups` vide".to_string());
    }
    Ok(out)
}

/// `RuinedPortalPiece.Properties`.
#[derive(Clone, Copy, Debug, Default)]
pub struct PortalProperties {
    pub cold: bool,
    pub mossiness: f32,
    pub air_pocket: bool,
    pub overgrown: bool,
    pub vines: bool,
    pub replace_with_blackstone: bool,
}

/// `RuinedPortalPiece`.
pub struct RuinedPortalPiece {
    inner: TemplatePiece,
    placement: VerticalPlacement,
    properties: PortalProperties,
}

impl Clone for RuinedPortalPiece {
    fn clone(&self) -> Self {
        Self {
            inner: TemplatePiece {
                base: self.inner.base.clone(),
                template_name: self.inner.template_name.clone(),
                template: self.inner.template.clone(),
                settings: self.inner.settings.clone(),
                template_position: self.inner.template_position,
            },
            placement: self.placement,
            properties: self.properties,
        }
    }
}

/// `RuinedPortalPiece.makeSettings`.
fn portal_settings(
    mirror: Mirror,
    rotation: Rotation,
    placement: VerticalPlacement,
    pivot: (i32, i32, i32),
    properties: &PortalProperties,
) -> StructurePlaceSettings {
    let id = |n: &str| crate::minecraft_data::id_by_name(n).unwrap_or(0);
    let mut rules = Vec::new();
    // `getBlockReplaceRule(GOLD_BLOCK, 0.3F, AIR)`.
    rules.push(Rule {
        input_block: id("gold_block"),
        random: true,
        probability: 0.3,
        result: 0,
    });
    // `getLavaProcessorRule`.
    if placement == VerticalPlacement::OnOceanFloor {
        rules.push(Rule {
            input_block: id("lava"),
            random: false,
            probability: 1.0,
            result: id("magma_block"),
        });
    } else if properties.cold {
        rules.push(Rule {
            input_block: id("lava"),
            random: false,
            probability: 1.0,
            result: id("netherrack"),
        });
    } else {
        rules.push(Rule {
            input_block: id("lava"),
            random: true,
            probability: 0.2,
            result: id("magma_block"),
        });
    }
    if !properties.cold {
        rules.push(Rule {
            input_block: id("netherrack"),
            random: true,
            probability: 0.07,
            result: id("magma_block"),
        });
    }
    let ignore = if properties.air_pocket {
        block_ignore_structure_block()
    } else {
        block_ignore_structure_and_air()
    };
    let mut settings = StructurePlaceSettings::default()
        .set_rotation(rotation)
        .set_mirror(mirror)
        .set_rotation_pivot(pivot)
        .add_processor(ignore)
        .add_processor(Processor::Rule(rules))
        .add_processor(Processor::BlockAge {
            mossiness: properties.mossiness,
        })
        .add_processor(Processor::Protected(crate::world::gen::tags::tag_blocks(
            "features_cannot_replace",
        )))
        .add_processor(Processor::LavaSubmerged);
    if properties.replace_with_blackstone {
        // `BlackstoneReplaceProcessor.INSTANCE`, ajouté **après**
        // `LavaSubmergedBlockProcessor` comme Vanilla.
        settings = settings.add_processor(Processor::BlackstoneReplace);
    }
    let _ = &mut settings;
    settings
}

impl RuinedPortalPiece {
    pub fn new(
        template: Rc<StructureTemplate>,
        pos: (i32, i32, i32),
        placement: VerticalPlacement,
        properties: PortalProperties,
        name: &str,
        rotation: Rotation,
        mirror: Mirror,
        pivot: (i32, i32, i32),
    ) -> Self {
        Self {
            inner: TemplatePiece::new(
                0,
                template,
                name,
                portal_settings(mirror, rotation, placement, pivot, &properties),
                pos,
            ),
            placement,
            properties,
        }
    }

    pub fn base(&self) -> &PieceBase {
        &self.inner.base
    }

    pub fn base_mut(&mut self) -> &mut PieceBase {
        &mut self.inner.base
    }

    /// `minecraft:rupo` (`StructurePieceType.RUINED_PORTAL`).
    pub fn java_id(&self) -> &'static str {
        "minecraft:rupo"
    }

    /// `RuinedPortalPiece.addAdditionalSaveData`.
    pub fn java_nbt(&self) -> mc_anvil::nbt::Tag {
        use crate::world::gen::structure::piece::{java_piece_nbt, nbt_bool};
        use mc_anvil::nbt::Tag;
        let mut fields = self.inner.java_template_fields();
        fields.push((
            "Rotation",
            Tag::String(self.inner.java_rotation().to_string()),
        ));
        fields.push(("Mirror", Tag::String(self.inner.java_mirror().to_string())));
        fields.push((
            "VerticalPlacement",
            Tag::String(self.placement.name().to_string()),
        ));
        let properties = Tag::Compound(vec![
            ("cold".to_string(), nbt_bool(self.properties.cold)),
            (
                "mossiness".to_string(),
                Tag::Float(self.properties.mossiness),
            ),
            (
                "air_pocket".to_string(),
                nbt_bool(self.properties.air_pocket),
            ),
            ("overgrown".to_string(), nbt_bool(self.properties.overgrown)),
            ("vines".to_string(), nbt_bool(self.properties.vines)),
            (
                "replace_with_blackstone".to_string(),
                nbt_bool(self.properties.replace_with_blackstone),
            ),
        ]);
        fields.push(("Properties", properties));
        java_piece_nbt(self.java_id(), &self.inner.base, fields)
    }

    /// `RuinedPortalPiece.postProcess`.
    pub fn post_process(
        &mut self,
        world: &mut dyn StructureWorld,
        rng: &mut Rng,
        writable: &mut BoundingBox,
        chunk_center: (i32, i32, i32),
    ) {
        let mut settings = self.inner.settings.clone();
        settings.bounding_box = Some(*writable);
        let boundingbox = self
            .inner
            .template
            .bounding_box(&settings, self.inner.template_position);
        let center = boundingbox.center();
        if !writable.is_inside(center.0, center.1, center.2) {
            return;
        }
        writable.encapsulate(&boundingbox);
        let inner = &mut self.inner;
        let mut handler = |_metadata: &str,
                           _pos: (i32, i32, i32),
                           _world: &mut dyn StructureWorld,
                           _rng: &mut Rng| {};
        inner.post_process(world, rng, writable, chunk_center, &mut handler);
        self.spread_netherrack(rng, world);
        self.add_netherrack_drip_columns_below_portal(rng, world);
        if self.properties.vines || self.properties.overgrown {
            let bbox = self.inner.base.bounding_box;
            for x in bbox.min_x..=bbox.max_x {
                for y in bbox.min_y..=bbox.max_y {
                    for z in bbox.min_z..=bbox.max_z {
                        if self.properties.vines {
                            self.maybe_add_vines(rng, world, (x, y, z));
                        }
                        if self.properties.overgrown {
                            self.maybe_add_leaves_above(rng, world, (x, y, z));
                        }
                    }
                }
            }
        }
    }

    fn maybe_add_vines(&self, rng: &mut Rng, world: &mut dyn StructureWorld, pos: (i32, i32, i32)) {
        let state = world.get_state(pos.0, pos.1, pos.2);
        let vine = crate::minecraft_data::id_by_name("vine").unwrap_or(0);
        if !crate::world::block::is_air_state(state) && block_of_state(state) != vine {
            let dir = random_horizontal(rng);
            let (dx, dz) = dir;
            let neighbor = (pos.0 + dx, pos.1, pos.2 + dz);
            if crate::world::block::is_air_state(
                world.get_state(neighbor.0, neighbor.1, neighbor.2),
            ) && crate::world::gen::blocks::is_full_cube_block(block_of_state(state))
            {
                // `VineBlock.getPropertyForFace(direction.getOpposite())`.
                let face = match (dx, dz) {
                    (0, -1) => "south",
                    (0, 1) => "north",
                    (-1, 0) => "east",
                    _ => "west",
                };
                let vine_state =
                    state_with(vine, &[(face, "true")]).unwrap_or_else(|| default_state(vine));
                world.set_state(neighbor.0, neighbor.1, neighbor.2, vine_state);
            }
        }
    }

    fn maybe_add_leaves_above(
        &self,
        rng: &mut Rng,
        world: &mut dyn StructureWorld,
        pos: (i32, i32, i32),
    ) {
        let netherrack = crate::minecraft_data::id_by_name("netherrack").unwrap_or(0);
        if rng.next_float() < 0.5
            && block_of_state(world.get_state(pos.0, pos.1, pos.2)) == netherrack
            && crate::world::block::is_air_state(world.get_state(pos.0, pos.1 + 1, pos.2))
        {
            let leaves = crate::minecraft_data::id_by_name("jungle_leaves").unwrap_or(0);
            let state = state_with(leaves, &[("persistent", "true")])
                .unwrap_or_else(|| default_state(leaves));
            world.set_state(pos.0, pos.1 + 1, pos.2, state);
        }
    }

    fn add_netherrack_drip_columns_below_portal(
        &self,
        rng: &mut Rng,
        world: &mut dyn StructureWorld,
    ) {
        let bbox = self.inner.base.bounding_box;
        let netherrack = crate::minecraft_data::id_by_name("netherrack").unwrap_or(0);
        for x in (bbox.min_x + 1)..bbox.max_x {
            for z in (bbox.min_z + 1)..bbox.max_z {
                if block_of_state(world.get_state(x, bbox.min_y, z)) == netherrack {
                    self.add_netherrack_drip_column(rng, world, (x, bbox.min_y - 1, z));
                }
            }
        }
    }

    fn add_netherrack_drip_column(
        &self,
        rng: &mut Rng,
        world: &mut dyn StructureWorld,
        pos: (i32, i32, i32),
    ) {
        let mut current = pos;
        self.place_netherrack_or_magma(rng, world, current);
        let mut i = 8;
        while i > 0 && rng.next_float() < 0.5 {
            current.1 -= 1;
            i -= 1;
            self.place_netherrack_or_magma(rng, world, current);
        }
    }

    fn place_netherrack_or_magma(
        &self,
        rng: &mut Rng,
        world: &mut dyn StructureWorld,
        pos: (i32, i32, i32),
    ) {
        let magma = crate::minecraft_data::id_by_name("magma_block").unwrap_or(0);
        let netherrack = crate::minecraft_data::id_by_name("netherrack").unwrap_or(0);
        if !self.properties.cold && rng.next_float() < 0.07 {
            world.set_state(pos.0, pos.1, pos.2, default_state(magma));
        } else {
            world.set_state(pos.0, pos.1, pos.2, default_state(netherrack));
        }
    }

    /// `RuinedPortalPiece.spreadNetherrack`.
    fn spread_netherrack(&self, rng: &mut Rng, world: &mut dyn StructureWorld) {
        let flag = self.placement == VerticalPlacement::OnLandSurface
            || self.placement == VerticalPlacement::OnOceanFloor;
        let bbox = self.inner.base.bounding_box;
        let center = bbox.center();
        let (i, j) = (center.0, center.2);
        let afloat = [
            1.0f32, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.9, 0.9, 0.8, 0.7, 0.6, 0.4, 0.2,
        ];
        let k = afloat.len() as i32;
        let l = (bbox.x_span() + bbox.z_span()) / 2;
        let i1 = rng.next_int_bounded(1.max(8 - l / 2));
        for k1 in (i - k)..=(i + k) {
            for l1 in (j - k)..=(j + k) {
                let i2 = (k1 - i).abs() + (l1 - j).abs();
                let j2 = 0.max(i2 + i1);
                if j2 < k {
                    let f = afloat[j2 as usize];
                    if rng.next_double() < f as f64 {
                        let k2 = get_surface_y(world, k1, l1, self.placement);
                        let l2 = if flag { k2 } else { k2.min(bbox.min_y) };
                        let pos = (k1, l2, l1);
                        if (l2 - bbox.min_y).abs() <= 3
                            && self.can_block_be_replaced_by_netherrack_or_magma(world, pos)
                        {
                            self.place_netherrack_or_magma(rng, world, pos);
                            if self.properties.overgrown {
                                self.maybe_add_leaves_above(rng, world, pos);
                            }
                            self.add_netherrack_drip_column(rng, world, (pos.0, pos.1 - 1, pos.2));
                        }
                    }
                }
            }
        }
    }

    fn can_block_be_replaced_by_netherrack_or_magma(
        &self,
        world: &dyn StructureWorld,
        pos: (i32, i32, i32),
    ) -> bool {
        let state = world.get_state(pos.0, pos.1, pos.2);
        let block = block_of_state(state);
        if crate::world::block::is_air_state(state) {
            return false;
        }
        let obsidian = crate::minecraft_data::id_by_name("obsidian").unwrap_or(0);
        if block == obsidian {
            return false;
        }
        if crate::world::gen::tags::is_in_tag("features_cannot_replace", block) {
            return false;
        }
        if self.placement != VerticalPlacement::InNether && block == crate::world::chunk::BLOCK_LAVA
        {
            return false;
        }
        true
    }
}

/// `RuinedPortalPiece.getSurfaceY`.
fn get_surface_y(world: &dyn StructureWorld, x: i32, z: i32, placement: VerticalPlacement) -> i32 {
    world.get_height(placement.heightmap(), x, z) - 1
}

/// `Direction.Plane.HORIZONTAL.getRandomDirection(rng)` → `(dx, dz)`.
fn random_horizontal(rng: &mut Rng) -> (i32, i32) {
    match rng.next_int_bounded(4) {
        0 => (0, -1),
        1 => (1, 0),
        2 => (0, 1),
        _ => (-1, 0),
    }
}

/// `RuinedPortalStructure.findGenerationPoint`.
pub fn find_generation_point(
    ctx: &mut GenContext,
    setups: &[PortalSetup],
) -> Option<((i32, i32, i32), Vec<Piece>)> {
    let mut properties = PortalProperties::default();
    let setup = if setups.len() > 1 {
        let total: f32 = setups.iter().map(|s| s.weight).sum();
        let mut f1 = ctx.random.next_float();
        let mut chosen = None;
        for s in setups {
            f1 -= s.weight / total;
            if f1 < 0.0 {
                chosen = Some(s);
                break;
            }
        }
        chosen?
    } else {
        &setups[0]
    };
    properties.air_pocket = sample(&mut ctx.random, setup.air_pocket_probability);
    properties.mossiness = setup.mossiness;
    properties.overgrown = setup.overgrown;
    properties.vines = setup.vines;
    properties.replace_with_blackstone = setup.replace_with_blackstone;

    let name = if ctx.random.next_float() < 0.05 {
        let index = ctx.random.next_int_bounded(GIANT_PORTALS.len() as i32) as usize;
        GIANT_PORTALS[index]
    } else {
        let index = ctx.random.next_int_bounded(PORTALS.len() as i32) as usize;
        PORTALS[index]
    };
    let template = ctx.template(name).ok()?;
    // `Util.getRandom(Rotation.values(), rng)` : [NONE, 90, 180, 270].
    let rotation = match ctx.random.next_int_bounded(4) {
        0 => Rotation::None,
        1 => Rotation::Clockwise90,
        2 => Rotation::Clockwise180,
        _ => Rotation::CounterClockwise90,
    };
    let mirror = if ctx.random.next_float() < 0.5 {
        Mirror::None
    } else {
        Mirror::FrontBack
    };
    let size = template.size;
    let pivot = (size.0 / 2, 0, size.2 / 2);
    let blockpos1 = (ctx.min_block_x(), 0, ctx.min_block_z());
    let bbox = template.bounding_box(
        &StructurePlaceSettings::default()
            .set_rotation(rotation)
            .set_mirror(mirror)
            .set_rotation_pivot(pivot),
        blockpos1,
    );
    let blockpos2 = bbox.center();
    let i = ctx.first_occupied_height(blockpos2.0, blockpos2.2, setup.placement.heightmap());
    let min_y = ctx.gen.settings.min_y;
    let gen = ctx.gen;
    let random = &mut ctx.random;
    let j = find_suitable_y(
        gen,
        random,
        setup.placement,
        properties.air_pocket,
        i,
        bbox.y_span(),
        &bbox,
        min_y,
    );
    let blockpos3 = (blockpos1.0, j, blockpos1.2);
    if setup.can_be_cold {
        let biome = ctx.biome_at(blockpos3.0, blockpos3.1, blockpos3.2);
        properties.cold = crate::world::gen::biome::biome_registry()
            .ok()
            .and_then(|r| r.biome(biome))
            .map(|b| b.cold_enough_to_snow(blockpos3.0, blockpos3.1, blockpos3.2))
            .unwrap_or(false);
    }
    let piece = RuinedPortalPiece::new(
        template,
        blockpos3,
        setup.placement,
        properties,
        name,
        rotation,
        mirror,
        pivot,
    );
    Some((blockpos3, vec![Piece::RuinedPortal(piece)]))
}

/// `RuinedPortalStructure.sample`.
fn sample(rng: &mut Rng, probability: f32) -> bool {
    if probability == 0.0 {
        false
    } else if probability == 1.0 {
        true
    } else {
        rng.next_float() < probability
    }
}

/// `RuinedPortalStructure.findSuitableY`.
fn find_suitable_y(
    gen: &crate::world::gen::chunk_gen::OverworldGenerator,
    rng: &mut Rng,
    placement: VerticalPlacement,
    air_pocket: bool,
    surface_y: i32,
    y_span: i32,
    bbox: &BoundingBox,
    min_y: i32,
) -> i32 {
    let j = min_y + MIN_Y_INDEX;
    let mut i = match placement {
        VerticalPlacement::InNether => {
            if air_pocket {
                random_between_inclusive(rng, 32, 100)
            } else if rng.next_float() < 0.5 {
                random_between_inclusive(rng, 27, 29)
            } else {
                random_between_inclusive(rng, 29, 100)
            }
        }
        VerticalPlacement::InMountain => {
            let k = surface_y - y_span;
            get_random_within_interval(rng, 70, k)
        }
        VerticalPlacement::Underground => {
            let j1 = surface_y - y_span;
            get_random_within_interval(rng, j, j1)
        }
        VerticalPlacement::PartlyBuried => surface_y - y_span + random_between_inclusive(rng, 2, 8),
        _ => surface_y,
    };
    let corners = [
        (bbox.min_x, bbox.min_z),
        (bbox.max_x, bbox.min_z),
        (bbox.min_x, bbox.max_z),
        (bbox.max_x, bbox.max_z),
    ];
    let columns: Vec<Vec<u16>> = corners
        .iter()
        .map(|(x, z)| gen.base_column(*x, *z))
        .collect();
    let kind = placement.heightmap();
    let opaque = |state: u16| match kind {
        HeightmapKind::OceanFloorWg => {
            crate::world::gen::chunk_gen::is_motion_blocking_state(state)
        }
        _ => !crate::world::block::is_air_state(state),
    };
    let mut l = i;
    while l > j {
        let mut i1 = 0;
        for column in &columns {
            let idx = (l - min_y).max(0) as usize;
            let block = column.get(idx).copied().unwrap_or(0);
            if opaque(block) {
                i1 += 1;
                if i1 == 3 {
                    return l;
                }
            }
        }
        l -= 1;
        i = l;
    }
    i
}

/// `RuinedPortalStructure.getRandomWithinInterval`.
fn get_random_within_interval(rng: &mut Rng, min: i32, max: i32) -> i32 {
    if min < max {
        random_between_inclusive(rng, min, max)
    } else {
        max
    }
}
