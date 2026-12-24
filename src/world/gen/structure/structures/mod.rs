//! Structures portées (P2e) : `desert_pyramid`, `jungle_temple`, `swamp_hut`,
//! `igloo`, `shipwreck`, `ocean_ruin`, `ruined_portal`, `buried_treasure`,
//! `mineshaft`, `jigsaw`
//! (villages, bastion, ancient city, trail ruins, pillager outpost — cf.
//! [`super::jigsaw`]), `nether_fortress`, `stronghold` (pièces procédurales),
//! `nether_fossil`, et les constructeurs autonomes `ocean_monument`,
//! `woodland_mansion`, `end_city` (fichiers Vanilla `monument.json` /
//! `mansion.json`).
//!
//! **Aucun type Vanilla 1.20.1 ne retombe sur [`StructureKind::Unsupported`]** :
//! les 16 types des 33 fichiers `worldgen/structure/*.json` sont couverts
//! (`jigsaw`, `buried_treasure`, `desert_pyramid`, `end_city`, `fortress`,
//! `igloo`, `woodland_mansion`, `mineshaft`, `ocean_monument`, `nether_fossil`,
//! `ocean_ruin`, `ruined_portal`, `shipwreck`, `stronghold`, `jungle_temple`,
//! `swamp_hut`). La variante reste le repli documenté **uniquement** pour un
//! type inconnu d'un datapack (placement conservé pour l'aléa, aucun start).
//!
//! Chaque type expose `find_generation_point(ctx) -> Option<((x,y,z), Vec<Piece>)>`
//! (port de `Structure.findGenerationPoint` : position du stub + pièces) ; le
//! filtre de biome (`isValidBiome`) est appliqué par
//! [`super::manager`] comme `Structure.findValidGenerationPoint`.

pub mod buried_treasure;
pub mod desert_pyramid;
pub mod end_city;
pub mod igloo;
pub mod jungle_temple;
pub mod mineshaft;
pub mod nether_fortress;
pub mod nether_fossil;
pub mod ocean_monument;
pub mod ocean_ruin;
pub mod ruined_portal;
pub mod shipwreck;
pub mod stronghold;
pub mod swamp_hut;
pub mod woodland_mansion;

use std::rc::Rc;

use serde_json::Value;

use super::bounding::BoundingBox;
use super::jigsaw::{self, JigsawConfig, JigsawPiece};
use super::piece::{PieceBase, StructureWorld};
use super::GenContext;
use crate::world::block::block_of_state;
use crate::world::block::growth::BlockUpdate;
use crate::world::gen::chunk_gen::HeightmapKind;
use crate::world::gen::rng::Rng;
use buried_treasure::BuriedTreasurePiece;
use desert_pyramid::DesertPyramidPiece;
use igloo::IglooPiece;
use jungle_temple::JungleTemplePiece;
use mineshaft::MineshaftPiece;
use nether_fossil::NetherFossilPiece;
use ocean_ruin::OceanRuinPiece;
use ruined_portal::{PortalSetup, RuinedPortalPiece};
use shipwreck::ShipwreckPiece;
use stronghold::StrongholdPiece;
use swamp_hut::SwampHutPiece;

/// Configuration d'une structure (`worldgen/structure/<nom>.json`).
#[derive(Clone, Debug)]
pub enum StructureKind {
    DesertPyramid,
    /// `minecraft:jungle_temple` (`jungle_pyramid.json`) : temple 12×10×15,
    /// piège à tripwire/distributeurs et deux coffres.
    JungleTemple,
    /// `minecraft:swamp_hut` : hutte de sorcière 7×7×9.
    SwampHut,
    Igloo,
    Shipwreck {
        is_beached: bool,
    },
    OceanRuin {
        warm: bool,
        large_probability: f32,
        cluster_probability: f32,
    },
    RuinedPortal {
        setups: Vec<PortalSetup>,
    },
    BuriedTreasure,
    Mineshaft {
        mesa: bool,
    },
    /// `minecraft:nether_fossil` (fossile NBT + `HeightProvider`).
    NetherFossil {
        height: crate::world::gen::value_providers::HeightProvider,
    },
    /// `minecraft:fortress` (forteresse du Nether, pièces procédurales).
    NetherFortress,
    /// `minecraft:stronghold` (anneaux concentriques, pièces procédurales).
    Stronghold,
    /// `minecraft:ocean_monument` (`monument.json`) : constructeur autonome
    /// [`ocean_monument`] enveloppé dans une pièce unique.
    OceanMonument,
    /// `minecraft:woodland_mansion` (`mansion.json`) : constructeur autonome
    /// [`woodland_mansion`] enveloppé dans une pièce unique.
    WoodlandMansion,
    /// `minecraft:end_city` : constructeur autonome [`end_city`] enveloppé
    /// dans une pièce unique (tour + vaisseau).
    EndCity,
    /// `minecraft:jigsaw` (villages, bastion, ancient city, trail ruins,
    /// pillager outpost) : moteur complet [`super::jigsaw`].
    Jigsaw(JigsawConfig),
    /// Type inconnu (datapack uniquement : aucun type Vanilla 1.20.1 ne
    /// l'utilise) : aucun start n'est généré (documenté), mais le placement
    /// reste simulé pour que les chunks « de départ » restent identiques.
    Unsupported(String),
}

impl StructureKind {
    pub fn parse(short: &str, json: &Value) -> Result<Self, String> {
        let ty = json.get("type").and_then(|v| v.as_str()).unwrap_or("");
        let short_ty = ty.strip_prefix("minecraft:").unwrap_or(ty);
        Ok(match short_ty {
            "desert_pyramid" => StructureKind::DesertPyramid,
            "jungle_temple" => StructureKind::JungleTemple,
            "swamp_hut" => StructureKind::SwampHut,
            "igloo" => StructureKind::Igloo,
            "shipwreck" => StructureKind::Shipwreck {
                is_beached: json
                    .get("is_beached")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
            },
            "ocean_ruin" => StructureKind::OceanRuin {
                warm: json
                    .get("biome_temp")
                    .and_then(|v| v.as_str())
                    .map(|t| t == "warm")
                    .unwrap_or(false),
                large_probability: json
                    .get("large_probability")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0) as f32,
                cluster_probability: json
                    .get("cluster_probability")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0) as f32,
            },
            "ruined_portal" => StructureKind::RuinedPortal {
                setups: ruined_portal::parse_setups(json)?,
            },
            "buried_treasure" => StructureKind::BuriedTreasure,
            "mineshaft" => StructureKind::Mineshaft {
                mesa: json
                    .get("mineshaft_type")
                    .and_then(|v| v.as_str())
                    .map(|t| t == "mesa")
                    .unwrap_or(false),
            },
            "nether_fossil" => StructureKind::NetherFossil {
                height: crate::world::gen::value_providers::parse_height_provider(
                    json.get("height")
                        .ok_or("nether_fossil : `height` manquant")?,
                )?,
            },
            "fortress" => StructureKind::NetherFortress,
            "stronghold" => StructureKind::Stronghold,
            // Les fichiers Vanilla s'appellent `monument.json` /
            // `mansion.json` ; les alias `ocean_monument` /
            // `woodland_mansion` couvrent d'éventuels packs de données.
            "ocean_monument" | "monument" => StructureKind::OceanMonument,
            "woodland_mansion" | "mansion" => StructureKind::WoodlandMansion,
            "end_city" => StructureKind::EndCity,
            "jigsaw" => StructureKind::Jigsaw(JigsawConfig::parse(json)?),
            _ => StructureKind::Unsupported(short.to_string()),
        })
    }

    /// Nom court du type (diagnostic).
    pub fn type_name(&self) -> &'static str {
        match self {
            StructureKind::DesertPyramid => "desert_pyramid",
            StructureKind::JungleTemple => "jungle_temple",
            StructureKind::SwampHut => "swamp_hut",
            StructureKind::Igloo => "igloo",
            StructureKind::Shipwreck { .. } => "shipwreck",
            StructureKind::OceanRuin { .. } => "ocean_ruin",
            StructureKind::RuinedPortal { .. } => "ruined_portal",
            StructureKind::BuriedTreasure => "buried_treasure",
            StructureKind::Mineshaft { .. } => "mineshaft",
            StructureKind::NetherFossil { .. } => "nether_fossil",
            StructureKind::NetherFortress => "fortress",
            StructureKind::Stronghold => "stronghold",
            StructureKind::OceanMonument => "ocean_monument",
            StructureKind::WoodlandMansion => "woodland_mansion",
            StructureKind::EndCity => "end_city",
            StructureKind::Jigsaw(_) => "jigsaw",
            StructureKind::Unsupported(_) => "unsupported",
        }
    }
}

/// Pièce générique des trois constructeurs autonomes (`ocean_monument`,
/// `woodland_mansion`, `end_city`).
///
/// Ces constructeurs produisent un `layout` complet (liste triée de
/// [`BlockUpdate`], coffres, entités repères, objets) indépendant des chunks.
/// La pièce le projette dans la zone inscriptible du chunk courant, exactement
/// comme `StructurePiece.postProcess` : les écritures hors du chunk sont
/// ignorées (l'appelant ne post-traite que les pièces qui intersectent la zone
/// inscriptible), les coffres reçoivent leur table de butin en attente.
///
/// **Entités** : le worldgen moteur ne possède pas encore de pipeline
/// d'entités (elles vivent dans `App::mobs` après chargement). Les spawns sont
/// donc **conservés dans la pièce** (`entities`/`items`) et exposés par
/// [`Piece::spawned_entities`] ; ils ne sont pas écrits dans le chunk. C'est
/// une simplification documentée : les blocs et le butin sont, eux, réels.
#[derive(Clone)]
pub struct StandalonePiece {
    pub base: PieceBase,
    pub blocks: Vec<BlockUpdate>,
    /// `(position, table de butin)` pour chaque coffre du layout.
    pub chests: Vec<((i32, i32, i32), &'static str)>,
    /// Spawns d'entités `(position, type)` (non persistés dans le chunk).
    pub entities: Vec<((i32, i32, i32), &'static str)>,
    /// Objets posés (élytre des cités de l'End), non persistés.
    pub items: Vec<((i32, i32, i32), &'static str)>,
}

impl StandalonePiece {
    pub fn new(
        bounding_box: BoundingBox,
        blocks: Vec<BlockUpdate>,
        chests: Vec<((i32, i32, i32), &'static str)>,
        entities: Vec<((i32, i32, i32), &'static str)>,
        items: Vec<((i32, i32, i32), &'static str)>,
    ) -> Self {
        Self {
            base: PieceBase::new(0, bounding_box),
            blocks,
            chests,
            entities,
            items,
        }
    }

    pub fn base(&self) -> &PieceBase {
        &self.base
    }

    pub fn base_mut(&mut self) -> &mut PieceBase {
        &mut self.base
    }

    /// `StructurePiece.postProcess` : écrit les blocs du layout dans la zone
    /// inscriptible puis met en attente les tables de butin des coffres.
    pub fn post_process(&mut self, world: &mut dyn StructureWorld, writable: &mut BoundingBox) {
        for update in &self.blocks {
            let (x, y, z) = update.pos;
            if writable.is_inside(x, y, z) {
                world.set_state(x, y, z, update.state);
            }
        }
        for ((x, y, z), table) in &self.chests {
            if writable.is_inside(*x, *y, *z) {
                world.set_chest_loot(*x, *y, *z, table);
            }
        }
    }
}

/// Une pièce de structure (enum : `Clone` pour rejouer un start dans chaque
/// chunk qui le référence, comme les pièces partagées de Vanilla).
#[derive(Clone)]
pub enum Piece {
    DesertPyramid(DesertPyramidPiece),
    JungleTemple(JungleTemplePiece),
    SwampHut(SwampHutPiece),
    Igloo(IglooPiece),
    Shipwreck(ShipwreckPiece),
    OceanRuin(OceanRuinPiece),
    RuinedPortal(RuinedPortalPiece),
    BuriedTreasure(BuriedTreasurePiece),
    Mineshaft(MineshaftPiece),
    /// `NetherFossilPiece` (template NBT).
    NetherFossil(NetherFossilPiece),
    /// `NetherFortressPieces.NetherBridgePiece`.
    NetherFortress(nether_fortress::NetherFortressPiece),
    /// `StrongholdPieces.StrongholdPiece`.
    Stronghold(StrongholdPiece),
    /// `OceanMonumentPieces.MonumentBuilding` (constructeur autonome).
    OceanMonument(StandalonePiece),
    /// `WoodlandMansionPieces.WoodlandMansionPiece` (constructeur autonome).
    WoodlandMansion(StandalonePiece),
    /// `EndCityPieces` (constructeur autonome).
    EndCity(StandalonePiece),
    /// `PoolElementStructurePiece` (moteur jigsaw).
    Jigsaw(JigsawPiece),
}

impl Piece {
    pub fn base(&self) -> &PieceBase {
        match self {
            Piece::DesertPyramid(p) => p.base(),
            Piece::JungleTemple(p) => p.base(),
            Piece::SwampHut(p) => p.base(),
            Piece::Igloo(p) => p.base(),
            Piece::Shipwreck(p) => p.base(),
            Piece::OceanRuin(p) => p.base(),
            Piece::RuinedPortal(p) => p.base(),
            Piece::BuriedTreasure(p) => p.base(),
            Piece::Mineshaft(p) => p.base(),
            Piece::NetherFossil(p) => p.base(),
            Piece::NetherFortress(p) => p.base(),
            Piece::Stronghold(p) => p.base(),
            Piece::OceanMonument(p) => p.base(),
            Piece::WoodlandMansion(p) => p.base(),
            Piece::EndCity(p) => p.base(),
            Piece::Jigsaw(p) => &p.base,
        }
    }

    pub fn base_mut(&mut self) -> &mut PieceBase {
        match self {
            Piece::DesertPyramid(p) => p.base_mut(),
            Piece::JungleTemple(p) => p.base_mut(),
            Piece::SwampHut(p) => p.base_mut(),
            Piece::Igloo(p) => p.base_mut(),
            Piece::Shipwreck(p) => p.base_mut(),
            Piece::OceanRuin(p) => p.base_mut(),
            Piece::RuinedPortal(p) => p.base_mut(),
            Piece::BuriedTreasure(p) => p.base_mut(),
            Piece::Mineshaft(p) => p.base_mut(),
            Piece::NetherFossil(p) => p.base_mut(),
            Piece::NetherFortress(p) => p.base_mut(),
            Piece::Stronghold(p) => p.base_mut(),
            Piece::OceanMonument(p) => p.base_mut(),
            Piece::WoodlandMansion(p) => p.base_mut(),
            Piece::EndCity(p) => p.base_mut(),
            Piece::Jigsaw(p) => &mut p.base,
        }
    }

    /// `StructurePiece.postProcess` (`chunk_center` = `pos` de `placeInChunk`).
    pub fn post_process(
        &mut self,
        world: &mut dyn StructureWorld,
        rng: &mut Rng,
        writable: &mut super::bounding::BoundingBox,
        chunk_center: (i32, i32, i32),
        seed: i64,
    ) {
        match self {
            Piece::DesertPyramid(p) => p.post_process(world, rng, writable, chunk_center, seed),
            Piece::JungleTemple(p) => p.post_process(world, rng, writable, chunk_center, seed),
            Piece::SwampHut(p) => p.post_process(world, rng, writable, chunk_center),
            Piece::Igloo(p) => p.post_process(world, rng, writable, chunk_center),
            Piece::Shipwreck(p) => p.post_process(world, rng, writable, chunk_center),
            Piece::OceanRuin(p) => p.post_process(world, rng, writable, chunk_center),
            Piece::RuinedPortal(p) => p.post_process(world, rng, writable, chunk_center),
            Piece::BuriedTreasure(p) => p.post_process(world, rng, writable),
            Piece::Mineshaft(p) => p.post_process(world, rng, writable, chunk_center),
            Piece::NetherFossil(p) => p.post_process(world, rng, writable, chunk_center),
            Piece::NetherFortress(p) => p.post_process(world, rng, writable, chunk_center),
            Piece::Stronghold(p) => p.post_process(world, rng, writable, chunk_center),
            Piece::OceanMonument(p) => p.post_process(world, writable),
            Piece::WoodlandMansion(p) => p.post_process(world, writable),
            Piece::EndCity(p) => p.post_process(world, writable),
            Piece::Jigsaw(p) => p.post_process(world, rng, writable, chunk_center, seed),
        }
    }

    /// Spawns d'entités repères de la pièce (monument/manoir/cité de l'End).
    /// Le worldgen n'ayant pas de pipeline d'entités, ils restent portés par
    /// le start et sont exposés pour l'intégration/les tests.
    pub fn spawned_entities(&self) -> &[((i32, i32, i32), &'static str)] {
        match self {
            Piece::OceanMonument(p) | Piece::WoodlandMansion(p) | Piece::EndCity(p) => &p.entities,
            Piece::SwampHut(p) => p.spawned_entities(),
            _ => &[],
        }
    }

    /// Objets repères de la pièce (élytre des cités de l'End).
    pub fn spawned_items(&self) -> &[((i32, i32, i32), &'static str)] {
        match self {
            Piece::OceanMonument(p) | Piece::WoodlandMansion(p) | Piece::EndCity(p) => &p.items,
            _ => &[],
        }
    }

    /// Identifiant Java de la pièce (`BuiltInRegistries.STRUCTURE_PIECE`).
    pub fn java_id(&self) -> &'static str {
        match self {
            Piece::DesertPyramid(p) => p.java_id(),
            Piece::JungleTemple(p) => p.java_id(),
            Piece::SwampHut(p) => p.java_id(),
            Piece::Igloo(p) => p.java_id(),
            Piece::Shipwreck(p) => p.java_id(),
            Piece::OceanRuin(p) => p.java_id(),
            Piece::RuinedPortal(p) => p.java_id(),
            Piece::BuriedTreasure(p) => p.java_id(),
            Piece::Mineshaft(p) => p.java_id(),
            Piece::NetherFossil(p) => p.java_id(),
            Piece::NetherFortress(p) => p.java_id(),
            Piece::Stronghold(p) => p.java_id(),
            Piece::OceanMonument(_) => "minecraft:omb",
            Piece::WoodlandMansion(_) => "minecraft:wmp",
            Piece::EndCity(_) => "minecraft:ecp",
            Piece::Jigsaw(p) => p.java_id(),
        }
    }

    /// Compound NBT 1.20.1 d'une entrée de `Children`
    /// (`StructurePiece.createTag` + `addAdditionalSaveData`).
    ///
    /// Les trois constructeurs autonomes (monument océanique, manoir, cité de
    /// l'End) n'ont pas de pièce Java homonyme dans le moteur : leurs pièces
    /// sont des `StandalonePiece` (layout de blocs). Le monument s'exporte
    /// exactement (`omb`, aucun champ additionnel). Le manoir (`wmp`) et la
    /// cité de l'End (`ecp`) sont des pièces **template** côté Java : on écrit
    /// une pièce valide avec un template réel et `Rot`/`Mi`/`OW` par défaut,
    /// mais Java recalcule sa boîte depuis le template (le layout autonome
    /// n'est pas reconstitué). Les blocs déjà générés restent dans les
    /// sections ; c'est la simplification documentée.
    pub fn java_nbt(&self) -> mc_anvil::nbt::Tag {
        use mc_anvil::nbt::Tag;
        match self {
            Piece::DesertPyramid(p) => p.java_nbt(),
            Piece::JungleTemple(p) => p.java_nbt(),
            Piece::SwampHut(p) => p.java_nbt(),
            Piece::Igloo(p) => p.java_nbt(),
            Piece::Shipwreck(p) => p.java_nbt(),
            Piece::OceanRuin(p) => p.java_nbt(),
            Piece::RuinedPortal(p) => p.java_nbt(),
            Piece::BuriedTreasure(p) => p.java_nbt(),
            Piece::Mineshaft(p) => p.java_nbt(),
            Piece::NetherFossil(p) => p.java_nbt(),
            Piece::NetherFortress(p) => p.java_nbt(),
            Piece::Stronghold(p) => p.java_nbt(),
            Piece::OceanMonument(p) => {
                crate::world::gen::structure::piece::java_piece_base_nbt("minecraft:omb", &p.base)
            }
            Piece::WoodlandMansion(p) => standalone_template_nbt(
                "minecraft:wmp",
                p,
                // `WoodlandMansionPiece.makeLocation` préfixe lui-même
                // `woodland_mansion/` : le champ `Template` est le nom court.
                "1x1_a1",
                &[("Mi", Tag::String("none".to_string()))],
            ),
            Piece::EndCity(p) => standalone_template_nbt(
                "minecraft:ecp",
                p,
                // `EndCityPiece.makeResourceLocation` préfixe `end_city/`.
                "base_floor",
                &[("OW", crate::world::gen::structure::piece::nbt_bool(false))],
            ),
            Piece::Jigsaw(p) => p.java_nbt(),
        }
    }
}

/// NBT d'une pièce autonome projetée sur une pièce **template** Java
/// (`wmp`/`ecp`) : champs de base, `TPX/TPY/TPZ`, `Template`, `Rot`, puis les
/// champs propres au type. `template` est écrit **tel quel** : ces deux classes
/// Java préfixent elles-mêmes le dossier (`woodland_mansion/`, `end_city/`).
/// La boîte `BB` est celle du layout moteur ; Java la recalculera depuis le
/// template au chargement.
fn standalone_template_nbt(
    id: &str,
    piece: &StandalonePiece,
    template: &str,
    extra: &[(&'static str, mc_anvil::nbt::Tag)],
) -> mc_anvil::nbt::Tag {
    use mc_anvil::nbt::Tag;
    let bb = piece.base.bounding_box;
    let mut fields: Vec<(&'static str, Tag)> = vec![
        ("TPX", Tag::Int(bb.min_x)),
        ("TPY", Tag::Int(bb.min_y)),
        ("TPZ", Tag::Int(bb.min_z)),
        ("Template", Tag::String(template.to_string())),
        ("Rot", Tag::String("none".to_string())),
    ];
    fields.extend(extra.iter().map(|(key, value)| (*key, value.clone())));
    crate::world::gen::structure::piece::java_piece_nbt(id, &piece.base, fields)
}

/// `ResourceLocation` complet d'un nom de template (les noms internes sont
/// stockés sans namespace).
pub fn java_template_name(name: &str) -> String {
    if name.contains(':') {
        name.to_string()
    } else {
        format!("minecraft:{name}")
    }
}

/// `TemplateStructurePiece` (base partagée des pièces à template NBT).
pub struct TemplatePiece {
    pub base: PieceBase,
    pub template_name: String,
    pub template: Rc<super::template::StructureTemplate>,
    pub settings: super::template::StructurePlaceSettings,
    pub template_position: (i32, i32, i32),
}

impl TemplatePiece {
    /// Champs communs de `TemplateStructurePiece.addAdditionalSaveData` :
    /// `TPX`/`TPY`/`TPZ` puis `Template` (nom complet).
    pub fn java_template_fields(&self) -> Vec<(&'static str, mc_anvil::nbt::Tag)> {
        use mc_anvil::nbt::Tag;
        vec![
            ("TPX", Tag::Int(self.template_position.0)),
            ("TPY", Tag::Int(self.template_position.1)),
            ("TPZ", Tag::Int(self.template_position.2)),
            (
                "Template",
                Tag::String(java_template_name(&self.template_name)),
            ),
        ]
    }

    /// `StructurePlaceSettings.rotation.name()` (champ `Rot`).
    pub fn java_rotation(&self) -> &'static str {
        self.settings.rotation.name()
    }

    /// `StructurePlaceSettings.mirror.name()` (champ `Mi`).
    pub fn java_mirror(&self) -> &'static str {
        self.settings.mirror.name()
    }

    pub fn new(
        gen_depth: i32,
        template: Rc<super::template::StructureTemplate>,
        template_name: &str,
        settings: super::template::StructurePlaceSettings,
        template_position: (i32, i32, i32),
    ) -> Self {
        let bounding_box = template.bounding_box(&settings, template_position);
        let mut base = PieceBase::new(gen_depth, bounding_box);
        base.set_orientation(Some(crate::world::gen::block_predicate::Dir::North));
        Self {
            base,
            template_name: template_name.to_string(),
            template,
            settings,
            template_position,
        }
    }

    /// `TemplateStructurePiece.postProcess` : place le template puis traite
    /// les marqueurs de données (`mode=DATA`) et les blocs `jigsaw`
    /// (`final_state`). `handler` reçoit `(metadata, pos, world, rng)`.
    pub fn post_process(
        &mut self,
        world: &mut dyn StructureWorld,
        rng: &mut Rng,
        writable: &mut super::bounding::BoundingBox,
        original_pos: (i32, i32, i32),
        handler: &mut dyn FnMut(&str, (i32, i32, i32), &mut dyn StructureWorld, &mut Rng),
    ) {
        let mut settings = self.settings.clone();
        settings.bounding_box = Some(*writable);
        self.base.bounding_box = self
            .template
            .bounding_box(&settings, self.template_position);
        if !self.template.place_in_world(
            world,
            self.template_position,
            original_pos,
            &settings,
            rng,
        ) {
            return;
        }
        // Marqueurs de données (`filterBlocks(..., STRUCTURE_BLOCK)`).
        let structure_block = crate::minecraft_data::id_by_name("structure_block").unwrap_or(0);
        for (x, y, z, _, nbt) in
            self.template
                .filter_blocks(self.template_position, &settings, structure_block)
        {
            let Some(nbt) = nbt else {
                continue;
            };
            let mode = nbt.string("mode").unwrap_or("");
            if mode == "DATA" {
                let metadata = nbt.string("metadata").unwrap_or("");
                handler(metadata, (x, y, z), world, rng);
            }
        }
        // Blocs `jigsaw` → `final_state` (repli pour les pièces qui n'ont pas
        // `JigsawReplacementProcessor` dans leur chaîne ; le moteur jigsaw le
        // fait déjà via la chaîne de processeurs, le bloc est alors remplacé).
        // `keepJigsaws` (bouton Generate) conserve les blocs `jigsaw`.
        let jigsaw = crate::minecraft_data::id_by_name("jigsaw").unwrap_or(0);
        let structure_void =
            crate::minecraft_data::id_by_name("structure_void").unwrap_or(u16::MAX);
        if jigsaw != 0 && !settings.keep_jigsaws {
            for (x, y, z, _, nbt) in
                self.template
                    .filter_blocks(self.template_position, &settings, jigsaw)
            {
                // Uniquement si le bloc posé est encore un `jigsaw`.
                if block_of_state(world.get_state(x, y, z)) != jigsaw {
                    continue;
                }
                let Some(nbt) = nbt else {
                    continue;
                };
                let final_state = nbt.string("final_state").unwrap_or("minecraft:air");
                let Some(state) = super::template::parse_block_state_string(final_state) else {
                    continue;
                };
                if block_of_state(state) == structure_void {
                    // `JigsawReplacementProcessor` retire les structure void.
                    continue;
                }
                world.set_state(x, y, z, state);
            }
        }
    }
}

/// Port de `Structure.findGenerationPoint` + `isValidBiome`
/// (`findValidGenerationPoint`) pour un type porté.
///
/// Renvoie `(stub, pieces)` ou `None` (pas de point valide / biome interdit).
pub fn find_valid_generation_point(
    ctx: &mut GenContext,
    kind: &StructureKind,
    biomes: &[crate::world::gen::biome::BiomeId],
) -> Option<((i32, i32, i32), Vec<Piece>)> {
    // Jigsaw : le filtre de biome s'applique au **stub** avant la
    // construction des enfants (générateur paresseux `GenerationStub`).
    if let StructureKind::Jigsaw(config) = kind {
        let (stub, start) = jigsaw::find_stub(ctx, config)?;
        let biome = ctx.biome_at(stub.0, stub.1, stub.2);
        if !biomes.contains(&biome) {
            return None;
        }
        return Some((stub, jigsaw::build_pieces(ctx, config, start)));
    }
    let stub = match kind {
        StructureKind::DesertPyramid => desert_pyramid::find_generation_point(ctx),
        StructureKind::JungleTemple => jungle_temple::find_generation_point(ctx),
        StructureKind::SwampHut => swamp_hut::find_generation_point(ctx),
        StructureKind::Igloo => igloo::find_generation_point(ctx),
        StructureKind::Shipwreck { is_beached } => {
            shipwreck::find_generation_point(ctx, *is_beached)
        }
        StructureKind::OceanRuin {
            warm,
            large_probability,
            cluster_probability,
        } => {
            ocean_ruin::find_generation_point(ctx, *warm, *large_probability, *cluster_probability)
        }
        StructureKind::RuinedPortal { setups } => ruined_portal::find_generation_point(ctx, setups),
        StructureKind::BuriedTreasure => buried_treasure::find_generation_point(ctx),
        StructureKind::Mineshaft { mesa } => mineshaft::find_generation_point(ctx, *mesa),
        StructureKind::NetherFossil { height } => nether_fossil::find_generation_point(ctx, height),
        StructureKind::NetherFortress => nether_fortress::find_generation_point(ctx),
        StructureKind::Stronghold => stronghold::find_generation_point(ctx),
        StructureKind::OceanMonument => ocean_monument_generation_point(ctx),
        StructureKind::WoodlandMansion => woodland_mansion_generation_point(ctx),
        StructureKind::EndCity => end_city_generation_point(ctx),
        // `JigsawStructure.findGenerationPoint` → `JigsawPlacement.addPieces`.
        StructureKind::Jigsaw(config) => jigsaw::add_pieces(ctx, config),
        StructureKind::Unsupported(_) => None,
    }?;
    // `Structure.isValidBiome` : biome quart du stub.
    let biome = ctx.biome_at(stub.0 .0, stub.0 .1, stub.0 .2);
    if !biomes.contains(&biome) {
        return None;
    }
    Some(stub)
}

// ─────────────────────────────────────────────────────────────────────────────
// Constructeurs autonomes : monument océanique, manoir, cité de l'End
// ─────────────────────────────────────────────────────────────────────────────

/// Graine de layout d'un start : dépend du monde **et** du chunk de départ,
/// sans consommer le `WorldgenRandom` du start (les draws Vanilla restent
/// disponibles pour les autres structures du set).
fn standalone_layout_seed(ctx: &GenContext, salt: u64) -> i64 {
    let (cx, cz) = ctx.chunk;
    (ctx.seed as u64)
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add((cx as i64 as u64).wrapping_mul(0x85EB_CA6B))
        .wrapping_add((cz as i64 as u64).wrapping_mul(0xC2B2_AE35))
        .wrapping_add(salt) as i64
}

/// `OceanMonumentStructure.findGenerationPoint` : vérification du biome
/// `#required_ocean_monument_surrounding` (rayon 29 autour de
/// `chunkPos.getBlockX(9)`), puis stub au centre du chunk sur
/// `OCEAN_FLOOR_WG`.
///
/// Vanilla construit le monument avec `chunkPos.getMinBlockX() - 29` /
/// `getMinBlockZ() - 29` comme coin (58×58) : l'emprise est calée sur le coin
/// **minimal** du chunk, pas sur son centre. Le stub reste au centre
/// (`onTopOfChunkCenter`), d'où le décalage volontaire de 8 blocs.
fn ocean_monument_generation_point(ctx: &mut GenContext) -> Option<((i32, i32, i32), Vec<Piece>)> {
    let min_x = ctx.min_block_x();
    let min_z = ctx.min_block_z();
    // `BiomeSource.getBiomesWithin(x, seaLevel, z, 29, sampler)` : tous les
    // biomes de la boîte 3D doivent appartenir au tag, sinon pas de monument.
    let required = ctx
        .gen
        .structures
        .biome_tags
        .get("#minecraft:required_ocean_monument_surrounding");
    if !required.is_empty() {
        let center_x = min_x + 9;
        let center_z = min_z + 9;
        let sea_level = ctx.gen.gen_settings.sea_level;
        let qx0 = (center_x - 29) >> 2;
        let qx1 = (center_x + 29) >> 2;
        let qy0 = (sea_level - 29) >> 2;
        let qy1 = (sea_level + 29) >> 2;
        let qz0 = (center_z - 29) >> 2;
        let qz1 = (center_z + 29) >> 2;
        for qy in qy0..=qy1 {
            for qx in qx0..=qx1 {
                for qz in qz0..=qz1 {
                    if !required.contains(&ctx.gen.biome_at_quart(qx, qy, qz)) {
                        return None;
                    }
                }
            }
        }
    }
    let (x, z) = ctx.middle();
    // Stub `onTopOfChunkCenter(OCEAN_FLOOR_WG)` ; la base du monument, elle,
    // est **fixe à y=39** dans `MonumentBuilding` (indépendante du fond).
    let stub = (
        x,
        ctx.first_occupied_height(x, z, HeightmapKind::OceanFloorWg),
        z,
    );
    // `MonumentBuilding(..., chunkPos.getMinBlockX() - 29, 39, getMinBlockZ() - 29, dir)`.
    let origin = (
        min_x - ocean_monument::HALF_WIDTH,
        ocean_monument::VANILLA_Y,
        min_z - ocean_monument::HALF_WIDTH,
    );
    let layout = ocean_monument::build(origin, standalone_layout_seed(ctx, 0x0CE4_4A11));
    let chests = Vec::new();
    let entities = layout
        .entities
        .iter()
        .map(|e| {
            let kind = match e.kind {
                ocean_monument::MonumentEntityKind::ElderGuardian => "elder_guardian",
                ocean_monument::MonumentEntityKind::Guardian => "guardian",
            };
            (e.pos, kind)
        })
        .collect();
    let piece = StandalonePiece::new(layout.bounds, layout.blocks, chests, entities, Vec::new());
    Some((stub, vec![Piece::OceanMonument(piece)]))
}

/// Hauteurs des quatre coins de `Structure.getLowestY` pour le stub
/// `getLowestYIn5by5BoxOffset7Blocks` (décalage 7, boîte 5×5 orientée).
fn lowest_y_5x5(ctx: &GenContext, rotation: usize) -> (i32, i32, i32) {
    let dx = match rotation {
        1 => -5, // clockwise_90
        2 => -5, // 180
        _ => 5,
    };
    let dz = match rotation {
        2 => -5, // 180
        3 => -5, // counterclockwise_90
        _ => 5,
    };
    let x = ctx.min_block_x() + 7;
    let z = ctx.min_block_z() + 7;
    let heights = [
        ctx.first_occupied_height(x, z, HeightmapKind::WorldSurfaceWg),
        ctx.first_occupied_height(x, z + dz, HeightmapKind::WorldSurfaceWg),
        ctx.first_occupied_height(x + dx, z, HeightmapKind::WorldSurfaceWg),
        ctx.first_occupied_height(x + dx, z + dz, HeightmapKind::WorldSurfaceWg),
    ];
    (x, heights.into_iter().min().unwrap_or(0), z)
}

/// `WoodlandMansionStructure.findGenerationPoint` : `y < 60` → pas de manoir,
/// sinon manoir 66×50 centré sur le stub.
///
/// Simplification : la rotation Vanilla est tirée puis **ignorée** (le
/// constructeur autonome n'a pas de transformation) ; le manoir reste
/// reconnaissable et déterministe.
fn woodland_mansion_generation_point(
    ctx: &mut GenContext,
) -> Option<((i32, i32, i32), Vec<Piece>)> {
    // Draw Vanilla conservé (rotation), même si le layout est fixe.
    let rotation = ctx.random_mut().next_int_bounded(4) as usize;
    let (x, y, z) = lowest_y_5x5(ctx, rotation);
    if y < 60 {
        return None;
    }
    let stub = (x, y, z);
    let origin = (
        x - woodland_mansion::WIDTH / 2,
        y,
        z - woodland_mansion::DEPTH / 2,
    );
    let layout = woodland_mansion::build(origin, standalone_layout_seed(ctx, 0x0A11_50A7));
    let chests = layout
        .chests
        .iter()
        .map(|c| (c.pos, c.loot_table))
        .collect();
    let entities = layout
        .entities
        .iter()
        .map(|e| {
            let kind = match e.kind {
                woodland_mansion::MansionEntityKind::Evoker => "evoker",
                woodland_mansion::MansionEntityKind::Vindicator => "vindicator",
            };
            (e.pos, kind)
        })
        .collect();
    let piece = StandalonePiece::new(layout.bounds, layout.blocks, chests, entities, Vec::new());
    Some((stub, vec![Piece::WoodlandMansion(piece)]))
}

/// `EndCityStructure.findGenerationPoint` : `y < 60` → pas de cité, sinon
/// tour (base/middle/top) + vaisseau centrés sur le stub.
fn end_city_generation_point(ctx: &mut GenContext) -> Option<((i32, i32, i32), Vec<Piece>)> {
    let rotation = ctx.random_mut().next_int_bounded(4) as usize;
    let (x, y, z) = lowest_y_5x5(ctx, rotation);
    if y < 60 {
        return None;
    }
    let stub = (x, y, z);
    let layout = end_city::build(stub, standalone_layout_seed(ctx, 0xE4D_C17A));
    let chests = layout
        .chests
        .iter()
        .map(|c| (c.pos, c.loot_table))
        .collect();
    let entities = layout.entities.iter().map(|e| (e.pos, e.kind)).collect();
    let items = layout.items.iter().map(|i| (i.pos, i.item)).collect();
    let piece = StandalonePiece::new(layout.bounds, layout.blocks, chests, entities, items);
    Some((stub, vec![Piece::EndCity(piece)]))
}
