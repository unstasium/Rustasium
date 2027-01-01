//! `StructureTemplate` + `StructurePlaceSettings` + processeurs
//! (port de `world/level/levelgen/structure/templatesystem/*`).
//!
//! Les templates sont lus depuis `minecraft_data_json/worldgen/structures/`
//! (`data/minecraft/structures/**` du `client.jar`, décompressés) par le
//! lecteur [`super::super::nbt`] : `size`, `palette`/`palettes`, `blocks`
//! (`pos`/`state`/`nbt` optionnel) et `entities` (`pos`/`blockPos`/`nbt`,
//! `StructureTemplate.StructureEntityInfo`). Le placement applique
//! `mirror`/`rotation`/`rotation_pivot` (`StructureTemplate.transform`), la
//! chaîne de processeurs (`BlockIgnore`, `BlockRot`, `Rule`, `BlockAge`,
//! `Protected`, `LavaSubmerged`) puis `placeEntities` (position exacte
//! `transform(Vec3)`, rotation `Entity.rotate`/`mirror`, `Pos`/`Rotation`
//! réécrits, `UUID` retiré, filtre `boundingBox`, `ignore_entities`) via
//! `StructureWorld::spawn_template_entity`.
//!
//! Le choix de palette (`StructurePlaceSettings.getRandomPalette`) utilise un
//! `RandomSource.create(Mth.getSeed(pos))` (Legacy) quand le placement n'a pas
//! de RNG explicite, comme Vanilla.
//!
//! `StructureTemplate.placeInWorld` porte aussi `updateShapeAtEdge` +
//! `Block.updateFromNeighbourShapes` (via `super::super::shape_update`) sauf
//! quand `StructurePlaceSettings.known_shape` est vrai (cas des templates
//! jigsaw, `SinglePoolElement.setKnownShape(true)`), et consomme
//! `LootTableSeed = random.nextLong()` sur le RNG de `placeInWorld` pour tout
//! bloc porteur de NBT dont le block entity est un
//! `RandomizableContainerBlockEntity` (coffre, tonneau, distributeur,
//! goutteur, hopper, boîte de shulker).
//!
//! `StructureTemplate.fillFromWorld` capture aussi les entités
//! (`[`StructureTemplate::from_world_with_entities`]`, liste `entities` du NBT
//! de structure au format `StructureEntityInfo` : `pos`/`blockPos`/`nbt`,
//! filtre `!Player` / AABB). `World` ne possédant pas les entités, l'app
//! fournit les compounds `Entity.save` (`app::mobs::
//! collect_structure_entity_captures`) ; `from_world` garde l'API historique
//! sans entités.
//!
//! À la pose (`placeEntities`), `StructureEntitySpawn.finalize_spawn` porte
//! `StructurePlaceSettings.shouldFinalizeEntities()` (vrai pour les pièces
//! jigsaw `SinglePoolElement`, faux sinon). L'app rejoue alors un
//! `finalizeSpawn` partiel (variantes aléatoires `Horse`/`Sheep`/`Cat`,
//! `Villager.assignProfessionWhenSpawned`) ; écarts documentés dans
//! `app/mobs.rs` (`leftHanded` non modélisé, `all_black` des chats, etc.).
//!
//! Le NBT des block entities des templates (`StructureBlockInfo.nbt`) est
//! transmis par [`StructureWorld::set_block_entity`] au worldgen : la vue
//! `ChunkStructureWorld` le met en attente par `(dimension, graine, position
//! monde moteur)` et `World::register_pending_containers` le matérialise à
//! l'insertion du chunk via `block_entity_from_nbt` (panneaux
//! `front_text`/`back_text`, bannières, générateurs `SpawnData`/
//! `SpawnPotentials`, `Items` des fourneaux/tonneaux/distributeurs, crânes
//! `SkullOwner`, cloches, lits, juke-box, blocs de structure, bibliothèque
//! sculptée, pot décoré, …). Pour tout `RandomizableContainerBlockEntity`
//! avec NBT, `LootTableSeed = random.nextLong()` est consommé sur le RNG de
//! `placeInWorld`, écrit dans le compound transmis (`LootTableSeed`) et passé
//! au coffre en attente ; le tirage du butin reste paresseux. Les block entities hors registre `BlockEntity` :
//!   · **alambic** (`brewing_stand`) : capturé par `fillFromWorld`
//!     (`BrewingStandBlockEntity.saveAdditional` : `Items`/`BrewTime`/`Fuel`)
//!     et matérialisé dans `container::brewing` (`store_state`), y compris au
//!     worldgen ; `CustomName` de l'alambic n'est pas modélisé par
//!     `BrewingState` (écart documenté) ;
//!   · **bloc de commande** (`command_block`/`chain_command_block`/
//!     `repeating_command_block`) : capturé dans les templates et rechargé par
//!     `StructureState::load_structure` (registre `World::command_blocks` avec
//!     `apply_block_state`) ; au worldgen (`materialize_pending_block_entity`
//!     sans `&mut World`), il reste ignoré (documenté) ;
//!   · `bed` (aucun champ NBT hors couleur dérivée de l'état de bloc),
//!     `comparator` (`OutputSignal` recalculé par la redstone) et
//!     `ender_chest` (inventaire par joueur, aucun NBT par position) sont
//!     ignorés sans perte observable (documenté).

use std::collections::HashMap;
use std::hash::BuildHasherDefault;
use std::io::Read;
use std::path::Path;
use std::rc::Rc;
use std::sync::{Mutex, OnceLock};

use crate::world::world::ChunkHasher;

/// Table `String → V` à hachage rapide (`ChunkHasher`) : dépôt des templates.
type FastStringMap<V> = HashMap<String, V, BuildHasherDefault<ChunkHasher>>;

use serde_json::Value;

use super::super::chunk_gen::HeightmapKind;
use super::super::nbt::{self, Tag};
use super::super::rng::{mth_get_seed, Rng};
use super::super::shape_update::{
    update_from_neighbour_shapes, update_shape_at_edge, DiscreteVoxelShape,
};
use super::super::value_providers::{parse_int_provider, IntProvider};
use super::bounding::BoundingBox;
use super::piece::{
    mirror_state, rotate_state, transform_pos, transform_vec3, Mirror, Rotation, StructureWorld,
};
use crate::world::block::{block_of_state, default_state, state_with};

/// `StructureTemplate.StructureBlockInfo`.
#[derive(Clone, Debug)]
pub struct StructureBlockInfo {
    pub pos: (i32, i32, i32),
    pub state: u16,
    pub nbt: Option<Tag>,
}

/// `StructureTemplate.StructureEntityInfo` (entrée de la liste `entities` du
/// NBT d'un template : position relative exacte, position de bloc et NBT de
/// l'entité).
#[derive(Clone, Debug, PartialEq)]
pub struct StructureEntityInfo {
    /// `pos` (3 doubles, relatif au coin du template).
    pub pos: (f64, f64, f64),
    /// `blockPos` (3 ints, relatif au coin du template).
    pub block_pos: (i32, i32, i32),
    /// Compound `nbt` de l'entité (tel que capturé par `fillFromWorld`).
    pub nbt: Tag,
}

/// Entité vivante fournie par l'app à `StructureTemplate.fillFromWorld`
/// (`World` ne possède pas les entités : `App` les capture via
/// `app::mobs::collect_structure_entity_captures`).
///
/// `pos` est dans le même système de coordonnées que `start` (position de la
/// zone capturée) et `nbt` est le compound `Entity.save` Java (avec `UUID`).
#[derive(Clone, Debug, PartialEq)]
pub struct StructureEntityCapture {
    pub pos: (f64, f64, f64),
    pub nbt: Tag,
}

/// Un template de structure (`data/minecraft/structures/<nom>.nbt`).
#[derive(Clone)]
pub struct StructureTemplate {
    pub size: (i32, i32, i32),
    /// Une ou plusieurs palettes (shipwreck : 8 variantes de bois).
    pub palettes: Vec<Vec<StructureBlockInfo>>,
    /// `entityInfoList` : entités du template (`entities` du NBT), posées par
    /// `placeInWorld` → `placeEntities`.
    pub entities: Vec<StructureEntityInfo>,
}

impl StructureTemplate {
    /// `StructureTemplate.load` (NBT, éventuellement compressé GZIP — format
    /// des `generated/minecraft/structures/*.nbt` écrits par le jeu).
    pub fn load(path: &Path) -> Result<Self, String> {
        let root = read_nbt_file(path)?;
        let size = root
            .int_list("size")
            .filter(|v| v.len() == 3)
            .ok_or_else(|| format!("{} : `size` manquant", path.display()))?;
        let size = (size[0], size[1], size[2]);
        let blocks = root
            .list("blocks")
            .ok_or_else(|| format!("{} : `blocks` manquant", path.display()))?;
        let palette_lists: Vec<&[Tag]> = if let Some(palettes) = root.list("palettes") {
            let mut out = Vec::with_capacity(palettes.len());
            for p in palettes {
                out.push(p.as_list().ok_or("palettes : liste attendue")?);
            }
            out
        } else {
            vec![root
                .list("palette")
                .ok_or_else(|| format!("{} : `palette` manquant", path.display()))?]
        };

        let mut palettes = Vec::with_capacity(palette_lists.len());
        for palette in palette_lists {
            let states: Vec<u16> = palette.iter().map(parse_block_state_json).collect();
            let mut infos = Vec::with_capacity(blocks.len());
            for block in blocks {
                let pos = block
                    .int_list("pos")
                    .filter(|v| v.len() == 3)
                    .ok_or("bloc sans `pos`")?;
                let state_index = block.int("state").unwrap_or(0).max(0) as usize;
                let state = states.get(state_index).copied().unwrap_or(0);
                let nbt = block.get("nbt").cloned();
                infos.push(StructureBlockInfo {
                    pos: (pos[0], pos[1], pos[2]),
                    state,
                    nbt,
                });
            }
            // `buildInfoList` : tri par (y, x, z).
            infos.sort_by_key(|b| (b.pos.1, b.pos.0, b.pos.2));
            palettes.push(infos);
        }
        // `StructureTemplate.load` : liste `entities` (`pos`, `blockPos`, `nbt`).
        // Une entrée sans `nbt` (ou non compound) est ignorée, comme Java qui
        // n'ajoute `StructureEntityInfo` que si `contains("nbt")`.
        let mut entities = Vec::new();
        if let Some(list) = root.list("entities") {
            for entry in list {
                let Some(pos_list) = entry.get("pos").and_then(Tag::as_list) else {
                    continue;
                };
                let pos = (
                    pos_list.first().and_then(tag_number_f64).unwrap_or(0.0),
                    pos_list.get(1).and_then(tag_number_f64).unwrap_or(0.0),
                    pos_list.get(2).and_then(tag_number_f64).unwrap_or(0.0),
                );
                let Some(block_pos) = entry.int_list("blockPos").filter(|v| v.len() == 3) else {
                    continue;
                };
                let Some(nbt) = entry
                    .get("nbt")
                    .filter(|t| matches!(t, Tag::Compound(_)))
                else {
                    continue;
                };
                entities.push(StructureEntityInfo {
                    pos,
                    block_pos: (block_pos[0], block_pos[1], block_pos[2]),
                    nbt: nbt.clone(),
                });
            }
        }
        Ok(Self {
            size,
            palettes,
            entities,
        })
    }

    /// Auteur du template tel qu'écrit dans le NBT (`author`), sans changer
    /// la structure publique (les littéraux de [`StructureTemplate`] des
    /// tests/features restent valides). `None` si le fichier est illisible ou
    /// sans champ `author`.
    pub fn read_author(path: &Path) -> Option<String> {
        read_nbt_file(path)
            .ok()
            .and_then(|root| root.string("author").map(str::to_string))
    }

    /// Écrit le template au format `.nbt` GZIP de Vanilla
    /// (`StructureTemplate.save` + `NbtIo.writeCompressed`). Crée les
    /// répertoires parents.
    pub fn save(&self, path: &Path, author: &str) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("création de {} : {}", parent.display(), e))?;
        }
        let bytes = self.to_nbt_bytes(author);
        use flate2::write::GzEncoder;
        use flate2::Compression;
        use std::io::Write;
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder
            .write_all(&bytes)
            .map_err(|e| format!("compression NBT : {e}"))?;
        let compressed = encoder
            .finish()
            .map_err(|e| format!("compression NBT : {e}"))?;
        std::fs::write(path, compressed)
            .map_err(|e| format!("écriture de {} : {}", path.display(), e))
    }

    /// `StructureTemplate.fillFromWorld` : capture d'une zone du monde.
    ///
    /// `ignore_block` correspond à `Blocks.STRUCTURE_VOID` (blocs ignorés à la
    /// capture). Les **block entities** sont toujours capturés
    /// (`blockentity.saveWithId()`, y compris quand `ignoreEntities` est vrai :
    /// ce drapeau ne concerne que les entités Java). Sans liste d'entités
    /// fournie (API historique), la liste `entities` reste vide ; utiliser
    /// [`Self::from_world_with_entities`] pour la capture Vanilla complète.
    pub fn from_world(
        world: &crate::world::world::World,
        start: (i32, i32, i32),
        size: (i32, i32, i32),
        include_entities: bool,
        ignore_block: u16,
    ) -> Self {
        Self::from_world_with_entities(
            world,
            start,
            size,
            include_entities,
            ignore_block,
            &[],
        )
    }

    /// `StructureTemplate.fillFromWorld` avec `fillEntityList` : les entités
    /// candidates (`entities`, coordonnées monde comme `start`, NBT
    /// `Entity.save`) sont filtrées par l'AABB `[start, start+size)` (les
    /// joueurs ne sont pas fournis par l'app), converties en
    /// `StructureEntityInfo` (`pos` relatif exact, `blockPos` = plancher,
    /// `nbt` cloné). `include_entities == false` ignore la liste entière
    /// (`ignoreEntities` ne concerne que les entités, les block entities sont
    /// toujours capturés).
    pub fn from_world_with_entities(
        world: &crate::world::world::World,
        start: (i32, i32, i32),
        size: (i32, i32, i32),
        include_entities: bool,
        ignore_block: u16,
        entities: &[StructureEntityCapture],
    ) -> Self {
        let (sx, sy, sz) = size;
        let size = (sx.max(0), sy.max(0), sz.max(0));
        let mut infos: Vec<StructureBlockInfo> = Vec::new();
        for dy in 0..size.1 {
            for dx in 0..size.0 {
                for dz in 0..size.2 {
                    let (x, y, z) = (start.0 + dx, start.1 + dy, start.2 + dz);
                    let state = world.get_state_world(x, y, z);
                    if ignore_block != 0 && block_of_state(state) == ignore_block {
                        continue;
                    }
                    let nbt = block_entity_nbt(world, (x, y, z));
                    infos.push(StructureBlockInfo {
                        pos: (dx, dy, dz),
                        state,
                        nbt,
                    });
                }
            }
        }
        // `buildInfoList` : tri par (y, x, z).
        infos.sort_by_key(|b| (b.pos.1, b.pos.0, b.pos.2));
        let mut entity_infos: Vec<StructureEntityInfo> = Vec::new();
        if include_entities {
            for entity in entities {
                let rel = (
                    entity.pos.0 - start.0 as f64,
                    entity.pos.1 - start.1 as f64,
                    entity.pos.2 - start.2 as f64,
                );
                // `AABB.contains(Vec3)` : min inclus, max exclu.
                if rel.0 < 0.0
                    || rel.1 < 0.0
                    || rel.2 < 0.0
                    || rel.0 >= size.0 as f64
                    || rel.1 >= size.1 as f64
                    || rel.2 >= size.2 as f64
                {
                    continue;
                }
                // `BlockPos.containing(vec3)` : plancher de chaque coordonnée
                // (cas `Painting` : bloc de l'entité, approximation identique
                // dès que la peinture est dans la boîte).
                let block_pos = (
                    rel.0.floor() as i32,
                    rel.1.floor() as i32,
                    rel.2.floor() as i32,
                );
                entity_infos.push(StructureEntityInfo {
                    pos: rel,
                    block_pos,
                    nbt: entity.nbt.clone(),
                });
            }
        }
        Self {
            size,
            palettes: vec![infos],
            entities: entity_infos,
        }
    }

    /// `StructureTemplate.save` : racine `{size, palette, blocks, entities,
    /// DataVersion}` (GZIP appliqué par [`Self::save`]).
    pub fn to_nbt_bytes(&self, author: &str) -> Vec<u8> {
        // `SharedConstants.getCurrentVersion().getDataVersion()` en 1.20.1.
        const DATA_VERSION_1_20_1: i32 = 3465;
        let mut root: Vec<(String, Tag)> = Vec::new();
        let mut palette_ids: Vec<u16> = Vec::new();
        let mut palette_index: HashMap<u16, i32> = HashMap::new();
        let mut blocks: Vec<Tag> = Vec::new();
        if let Some(palette) = self.palettes.first() {
            for info in palette {
                let index = match palette_index.get(&info.state) {
                    Some(&i) => i,
                    None => {
                        let i = palette_ids.len() as i32;
                        palette_index.insert(info.state, i);
                        palette_ids.push(info.state);
                        i
                    }
                };
                let mut block: Vec<(String, Tag)> = vec![
                    (
                        "pos".to_string(),
                        Tag::List(vec![
                            Tag::Int(info.pos.0),
                            Tag::Int(info.pos.1),
                            Tag::Int(info.pos.2),
                        ]),
                    ),
                    ("state".to_string(), Tag::Int(index)),
                ];
                if let Some(nbt) = &info.nbt {
                    block.push(("nbt".to_string(), nbt.clone()));
                }
                blocks.push(Tag::Compound(block));
            }
        }
        root.push((
            "size".to_string(),
            Tag::List(vec![
                Tag::Int(self.size.0),
                Tag::Int(self.size.1),
                Tag::Int(self.size.2),
            ]),
        ));
        root.push((
            "palette".to_string(),
            Tag::List(palette_ids.iter().map(|&s| state_to_tag(s)).collect()),
        ));
        root.push(("blocks".to_string(), Tag::List(blocks)));
        // `StructureTemplate.save` : `entities` = liste de
        // `{pos: [Double×3], blockPos: [Int×3], nbt: Compound}`.
        let entities: Vec<Tag> = self
            .entities
            .iter()
            .map(|entity| {
                Tag::Compound(vec![
                    (
                        "pos".to_string(),
                        Tag::List(vec![
                            Tag::Double(entity.pos.0),
                            Tag::Double(entity.pos.1),
                            Tag::Double(entity.pos.2),
                        ]),
                    ),
                    (
                        "blockPos".to_string(),
                        Tag::List(vec![
                            Tag::Int(entity.block_pos.0),
                            Tag::Int(entity.block_pos.1),
                            Tag::Int(entity.block_pos.2),
                        ]),
                    ),
                    ("nbt".to_string(), entity.nbt.clone()),
                ])
            })
            .collect();
        root.push(("entities".to_string(), Tag::List(entities)));
        if !author.is_empty() {
            root.push(("author".to_string(), Tag::String(author.to_string())));
        }
        root.push(("DataVersion".to_string(), Tag::Int(DATA_VERSION_1_20_1)));
        let mut out = Vec::new();
        out.push(10); // Compound
        write_nbt_string(&mut out, "");
        // Le payload d'un Compound inclut déjà son tag End.
        write_nbt_payload(&mut out, &Tag::Compound(root));
        out
    }

    /// `StructureTemplate.getSize(Rotation)`.
    pub fn size_rotated(&self, rotation: Rotation) -> (i32, i32, i32) {
        match rotation {
            Rotation::Clockwise90 | Rotation::CounterClockwise90 => {
                (self.size.2, self.size.1, self.size.0)
            }
            _ => self.size,
        }
    }

    /// `StructureTemplate.getBoundingBox(settings, pos)`.
    pub fn bounding_box(
        &self,
        settings: &StructurePlaceSettings,
        pos: (i32, i32, i32),
    ) -> BoundingBox {
        let a = transform_pos(
            (0, 0, 0),
            settings.mirror,
            settings.rotation,
            settings.rotation_pivot,
        );
        let b = transform_pos(
            (self.size.0 - 1, self.size.1 - 1, self.size.2 - 1),
            settings.mirror,
            settings.rotation,
            settings.rotation_pivot,
        );
        BoundingBox::from_corners(
            (a.0 + pos.0, a.1 + pos.1, a.2 + pos.2),
            (b.0 + pos.0, b.1 + pos.1, b.2 + pos.2),
        )
    }

    /// `StructureTemplate.filterBlocks` : blocs (position monde + état tourné +
    /// NBT éventuel) du type demandé dans la palette choisie.
    pub fn filter_blocks(
        &self,
        template_pos: (i32, i32, i32),
        settings: &StructurePlaceSettings,
        block: u16,
    ) -> Vec<(i32, i32, i32, u16, Option<Tag>)> {
        let mut out = Vec::new();
        let Some(palette) = self.palette_for(settings, template_pos) else {
            return out;
        };
        for info in palette {
            if block_of_state(info.state) != block {
                continue;
            }
            let rel = transform_pos(
                info.pos,
                settings.mirror,
                settings.rotation,
                settings.rotation_pivot,
            );
            let pos = (
                rel.0 + template_pos.0,
                rel.1 + template_pos.1,
                rel.2 + template_pos.2,
            );
            if let Some(bbox) = settings.bounding_box {
                if !bbox.is_inside(pos.0, pos.1, pos.2) {
                    continue;
                }
            }
            // `StructureTemplate.filterBlocks` : l'état renvoyé est tourné
            // (`state.rotate(settings.getRotation())`), pas mirroré.
            let state = rotate_state(info.state, settings.rotation);
            out.push((pos.0, pos.1, pos.2, state, info.nbt.clone()));
        }
        out
    }

    /// Palette choisie : `settings.getRandomPalette(palettes, pos)`.
    fn palette_for(
        &self,
        settings: &StructurePlaceSettings,
        pos: (i32, i32, i32),
    ) -> Option<&Vec<StructureBlockInfo>> {
        if self.palettes.is_empty() {
            return None;
        }
        let mut rng = settings.random_for(pos);
        let index = rng.next_int_bounded(self.palettes.len() as i32) as usize;
        self.palettes.get(index)
    }

    /// `StructureTemplate.placeInWorld` : place les blocs puis les entités du
    /// template (`placeEntities` si `!settings.ignore_entities`). Renvoie `true`
    /// si des blocs ont été écrits ou si la pose d'entités a été tentée, comme
    /// Java (`list` non vide ou entités à poser).
    ///
    /// Deux phases comme Java : `processBlockInfos` (un `processBlock` par
    /// processeur et par bloc) puis `finalizeProcessing` par processeur
    /// (`CappedProcessor`), puis écriture des états tournés/mirrorés.
    pub fn place_in_world(
        &self,
        world: &mut dyn StructureWorld,
        template_pos: (i32, i32, i32),
        original_pos: (i32, i32, i32),
        settings: &StructurePlaceSettings,
        rng: &mut Rng,
    ) -> bool {
        // `TemplateStructurePiece` : `settings.random` est nul (palette et
        // processeurs utilisent le RNG positionnel `Mth.getSeed(pos)`), mais le
        // `random` de `placeInWorld` est consommé par `LootTableSeed` des
        // conteneurs aléatoires (cf. `StructureTemplate.placeInWorld`).
        self.place_in_world_impl(
            world,
            template_pos,
            original_pos,
            settings,
            None,
            Some(rng),
        )
    }

    /// Variante pour les features (ex. `FossilFeature`) qui appellent
    /// `StructurePlaceSettings.setRandom(randomsource)` : le RNG de la feature
    /// est partagé entre le choix de palette et les processeurs qui utilisent
    /// `settings.getRandom(pos)` (`BlockRot`, `BlockAge`). `RuleProcessor`
    /// garde son RNG positionnel (`Mth.getSeed(pos)`), comme Vanilla.
    pub fn place_in_world_with_rng(
        &self,
        world: &mut dyn StructureWorld,
        template_pos: (i32, i32, i32),
        original_pos: (i32, i32, i32),
        settings: &StructurePlaceSettings,
        rng: &mut Rng,
    ) -> bool {
        self.place_in_world_impl(
            world,
            template_pos,
            original_pos,
            settings,
            Some(rng),
            None,
        )
    }

    fn place_in_world_impl(
        &self,
        world: &mut dyn StructureWorld,
        template_pos: (i32, i32, i32),
        original_pos: (i32, i32, i32),
        settings: &StructurePlaceSettings,
        mut shared_rng: Option<&mut Rng>,
        mut place_rng: Option<&mut Rng>,
    ) -> bool {
        // `StructureTemplate.placeInWorld` : le template doit avoir une taille
        // strictement positive et (`palette` non vide ou entités à poser).
        if self.size.0 < 1 || self.size.1 < 1 || self.size.2 < 1 {
            return false;
        }
        let place_entities = !settings.ignore_entities && !self.entities.is_empty();
        // `getRandomPalette(palettes, templatePos)` : `settings.getRandom(pos)`
        // = RNG explicite de la feature s'il est fourni, sinon RNG positionnel.
        let palette: &[StructureBlockInfo] = if self.palettes.is_empty() {
            // Java : `getRandomPalette` renvoie une palette vide si aucune
            // palette, mais les entités peuvent encore être placées.
            if !place_entities {
                return false;
            }
            &[]
        } else {
            let palette_index = match shared_rng.as_deref_mut() {
                Some(rng) => rng.next_int_bounded(self.palettes.len() as i32) as usize,
                None => settings
                    .random_for(template_pos)
                    .next_int_bounded(self.palettes.len() as i32) as usize,
            };
            let Some(palette) = self.palettes.get(palette_index) else {
                return false;
            };
            if palette.is_empty() && !place_entities {
                return false;
            }
            palette.as_slice()
        };
        // `processBlockInfos` : **tous** les blocs de la palette sont
        // transformés et passés aux processeurs (Java ne filtre la zone
        // inscriptible qu'à l'écriture, ce qui compte pour `CappedProcessor`).
        let mut originals: Vec<StructureBlockInfo> = Vec::new();
        let mut processed: Vec<StructureBlockInfo> = Vec::new();
        for info in palette {
            let rel = transform_pos(
                info.pos,
                settings.mirror,
                settings.rotation,
                settings.rotation_pivot,
            );
            let mut pos = (
                rel.0 + template_pos.0,
                rel.1 + template_pos.1,
                rel.2 + template_pos.2,
            );
            let mut state = info.state;
            let mut processed_nbt = info.nbt.clone();
            // Processeurs (états **non tournés**, comme Java `processBlockInfos`).
            let mut keep = true;
            for processor in &settings.processors {
                let kept = match shared_rng.as_deref_mut() {
                    Some(rng) => processor.process_with_random_and_nbt(
                        world,
                        template_pos,
                        original_pos,
                        info,
                        &mut pos,
                        &mut state,
                        &mut processed_nbt,
                        settings,
                        rng,
                    ),
                    None => processor.process_with_nbt(
                        world,
                        template_pos,
                        original_pos,
                        info,
                        &mut pos,
                        &mut state,
                        &mut processed_nbt,
                        settings,
                        None,
                    ),
                };
                if !kept {
                    keep = false;
                    break;
                }
            }
            if keep {
                originals.push(StructureBlockInfo {
                    pos,
                    state: info.state,
                    nbt: info.nbt.clone(),
                });
                processed.push(StructureBlockInfo {
                    pos,
                    state,
                    nbt: processed_nbt,
                });
            }
        }
        // `finalizeProcessing` (CappedProcessor).
        for processor in &settings.processors {
            processor.finalize(
                world,
                template_pos,
                original_pos,
                &originals,
                &mut processed,
                settings,
            );
        }
        let mut placed = false;
        // `list3` : blocs effectivement écrits dans la zone inscriptible, dans
        // l'ordre de la palette (utilisés par `updateShapeAtEdge` et
        // `Block.updateFromNeighbourShapes`).
        let mut placed_infos: Vec<((i32, i32, i32), Option<Tag>)> = Vec::new();
        let min_y = world.min_y();
        let max_y = world.max_y();
        for info in &processed {
            // Filtre de zone inscriptible appliqué **après** les processeurs
            // (la gravité peut déplacer un bloc hors de la boîte).
            if let Some(bbox) = settings.bounding_box {
                if !bbox.is_inside(info.pos.0, info.pos.1, info.pos.2) {
                    continue;
                }
            }
            // `WorldGenRegion.setBlock` refuse hors hauteur de construction.
            if info.pos.1 < min_y || info.pos.1 >= max_y {
                continue;
            }
            let state = rotate_state(mirror_state(info.state, settings.mirror), settings.rotation);
            world.set_state(info.pos.0, info.pos.1, info.pos.2, state);
            // `StructureTemplate.placeInWorld` : pour tout
            // `RandomizableContainerBlockEntity` porteur de NBT, Java tire
            // `seed = random.nextLong()` et l'écrit dans le compound
            // (`LootTableSeed`) avant `blockentity.load(nbt)` — même sans
            // `LootTable` (coffre/tonneau/distributeur/goutteur/hopper/shulker
            // avec NBT). Le tirage consomme le RNG de `placeInWorld`.
            let mut nbt_for_entity: Option<Tag> = info.nbt.clone();
            let mut loot_seed = 0i64;
            if info.nbt.is_some() && is_randomizable_container_state(state) {
                let seed = if let Some(rng) = shared_rng.as_deref_mut() {
                    rng.next_long()
                } else if let Some(rng) = place_rng.as_deref_mut() {
                    rng.next_long()
                } else {
                    0
                };
                loot_seed = seed;
                if let Some(Tag::Compound(entries)) = nbt_for_entity.as_mut() {
                    nbt_set(entries, "LootTableSeed", Tag::Long(seed));
                }
            }
            // Le `nbt` (graine comprise) est transmis au block entity créé
            // par `setBlock` puis `load(nbt)` ; la vue de worldgen le met en
            // attente, matérialisé à l'insertion du chunk.
            if let Some(nbt) = &nbt_for_entity {
                world.set_block_entity(info.pos.0, info.pos.1, info.pos.2, nbt);
            }
            // Coffres du template portant leur table dans leur NBT
            // (`LootTable` du `ChestBlockEntity`, ex. `chests/ruined_portal`) :
            // table + graine mise en attente pour le coffre posé.
            if let Some(table) = info.nbt.as_ref().and_then(|nbt| nbt.string("LootTable")) {
                world.set_chest_loot_with_seed(
                    info.pos.0,
                    info.pos.1,
                    info.pos.2,
                    table,
                    loot_seed,
                );
            }
            placed_infos.push((info.pos, nbt_for_entity));
            placed = true;
        }
        // `if (!settings.getKnownShape())` : jigsaw (`SinglePoolElement`) pose
        // `knownShape = true` et saute ces deux passes, comme Java.
        if !placed_infos.is_empty() && !settings.known_shape {
            if let Some(shape) = DiscreteVoxelShape::from_positions(
                placed_infos.iter().map(|(pos, _)| *pos),
            ) {
                // `flags = 2` (`TemplateStructurePiece`) ou `4` (fossile) : la
                // région de génération n'a pas de propagation de voisinage.
                update_shape_at_edge(world, 2, &shape, shape.origin());
            }
            for (pos, _) in &placed_infos {
                let state2 = world.get_state(pos.0, pos.1, pos.2);
                let state3 = update_from_neighbour_shapes(state2, world, *pos);
                if state2 != state3 {
                    world.set_state(pos.0, pos.1, pos.2, state3);
                }
            }
        }
        // `StructureTemplate.placeEntities` : après les blocs.
        if place_entities {
            self.place_entities(world, template_pos, settings);
            placed = true;
        }
        placed
    }

    /// `StructureTemplate.placeEntities` : transforme chaque entité du template
    /// (position exacte `transform(Vec3)` + translation, rotation via
    /// `Entity.rotate`/`mirror`, filtre `boundingBox.isInside(blockPos)`),
    /// remplace `Pos`, retire `UUID` et transmet le spawn à la vue du monde
    /// (`addFreshEntityWithPassengers`).
    ///
    /// `finalize_spawn` porte `StructurePlaceSettings.shouldFinalizeEntities()` :
    /// l'app rejoue `finalizeSpawn` (variantes aléatoires `Horse`/`Sheep`/
    /// `Cat`, `Villager.assignProfessionWhenSpawned`) quand il est vrai
    /// (`SinglePoolElement` jigsaw), sinon le NBT est appliqué tel quel.
    fn place_entities(
        &self,
        world: &mut dyn StructureWorld,
        template_pos: (i32, i32, i32),
        settings: &StructurePlaceSettings,
    ) {
        for info in &self.entities {
            let rel_block = transform_pos(
                info.block_pos,
                settings.mirror,
                settings.rotation,
                settings.rotation_pivot,
            );
            let block_pos = (
                rel_block.0 + template_pos.0,
                rel_block.1 + template_pos.1,
                rel_block.2 + template_pos.2,
            );
            if let Some(bbox) = settings.bounding_box {
                if !bbox.is_inside(block_pos.0, block_pos.1, block_pos.2) {
                    continue;
                }
            }
            let mut nbt = info.nbt.clone();
            let Some(entries) = (match &mut nbt {
                Tag::Compound(entries) => Some(entries),
                _ => None,
            }) else {
                continue;
            };
            let rel = transform_vec3(
                info.pos,
                settings.mirror,
                settings.rotation,
                settings.rotation_pivot,
            );
            let final_pos = (
                rel.0 + template_pos.0 as f64,
                rel.1 + template_pos.1 as f64,
                rel.2 + template_pos.2 as f64,
            );
            // Rotation lue dans le NBT (`Rotation: [yaw, pitch]`), puis
            // `entity.rotate(rotation)` + `entity.mirror(mirror) - yRot`.
            let (raw_yaw, pitch) = match nbt_get(entries, "Rotation") {
                Some(Tag::List(list)) => (
                    list.first().and_then(tag_number_f32).unwrap_or(0.0),
                    list.get(1).and_then(tag_number_f32).unwrap_or(0.0),
                ),
                _ => (0.0, 0.0),
            };
            let wrapped = wrap_degrees(raw_yaw);
            let rotated = wrapped
                + match settings.rotation {
                    Rotation::Clockwise90 => 90.0,
                    Rotation::Clockwise180 => 180.0,
                    Rotation::CounterClockwise90 => 270.0,
                    Rotation::None => 0.0,
                };
            let mirrored = match settings.mirror {
                Mirror::FrontBack => -wrapped,
                Mirror::LeftRight => 180.0 - wrapped,
                Mirror::None => wrapped,
            };
            let yaw = rotated + (mirrored - raw_yaw);
            // `compoundtag.put("Pos", …)` / `compoundtag.remove("UUID")`.
            nbt_set(
                entries,
                "Pos",
                Tag::List(vec![
                    Tag::Double(final_pos.0),
                    Tag::Double(final_pos.1),
                    Tag::Double(final_pos.2),
                ]),
            );
            nbt_remove(entries, "UUID");
            nbt_set(
                entries,
                "Rotation",
                Tag::List(vec![Tag::Float(yaw), Tag::Float(pitch)]),
            );
            let id = nbt_get(entries, "id")
                .and_then(|tag| match tag {
                    Tag::String(s) => Some(s.clone()),
                    _ => None,
                })
                .map(|s| s.strip_prefix("minecraft:").unwrap_or(&s).to_string());
            let Some(id) = id else {
                continue;
            };
            if id.is_empty() {
                continue;
            }
            world.spawn_template_entity(super::StructureEntitySpawn {
                pos: final_pos,
                yaw,
                pitch,
                id,
                nbt,
                finalize_spawn: settings.finalize_entities,
            });
        }
    }
}

/// `Mth.wrapDegrees(float)` : degrés dans `[-180, 180)`.
fn wrap_degrees(value: f32) -> f32 {
    let mut f = value % 360.0;
    if f >= 180.0 {
        f -= 360.0;
    }
    if f < -180.0 {
        f += 360.0;
    }
    f
}

fn tag_number_f64(tag: &Tag) -> Option<f64> {
    match tag {
        Tag::Double(v) => Some(*v),
        Tag::Float(v) => Some(*v as f64),
        Tag::Int(v) => Some(*v as f64),
        Tag::Long(v) => Some(*v as f64),
        Tag::Short(v) => Some(*v as f64),
        Tag::Byte(v) => Some(*v as f64),
        _ => None,
    }
}

fn tag_number_f32(tag: &Tag) -> Option<f32> {
    match tag {
        Tag::Float(v) => Some(*v),
        Tag::Double(v) => Some(*v as f32),
        Tag::Int(v) => Some(*v as f32),
        Tag::Long(v) => Some(*v as f32),
        Tag::Short(v) => Some(*v as f32),
        Tag::Byte(v) => Some(*v as f32),
        _ => None,
    }
}

fn nbt_get<'a>(entries: &'a [(String, Tag)], key: &str) -> Option<&'a Tag> {
    entries.iter().find(|(name, _)| name == key).map(|(_, tag)| tag)
}

fn nbt_set(entries: &mut Vec<(String, Tag)>, key: &str, value: Tag) {
    if let Some((_, existing)) = entries.iter_mut().find(|(name, _)| name == key) {
        *existing = value;
    } else {
        entries.push((key.to_string(), value));
    }
}

fn nbt_remove(entries: &mut Vec<(String, Tag)>, key: &str) {
    entries.retain(|(name, _)| name != key);
}

// ───────────────────────── Lecture / écriture NBT ───────────────────────────

/// Lit un fichier `.nbt` brut **ou** GZIP (format des structures générées par
/// le jeu). Les structures du `client.jar` extraites dans
/// `minecraft_data_json` sont déjà décompressées.
fn read_nbt_file(path: &Path) -> Result<Tag, String> {
    let bytes = std::fs::read(path)
        .map_err(|e| format!("lecture impossible de {} : {}", path.display(), e))?;
    if bytes.starts_with(&[0x1f, 0x8b]) {
        let mut decoder = flate2::read::GzDecoder::new(bytes.as_slice());
        let mut out = Vec::new();
        decoder
            .read_to_end(&mut out)
            .map_err(|e| format!("décompression de {} : {}", path.display(), e))?;
        nbt::parse(&out)
    } else {
        nbt::parse(&bytes)
    }
}

/// NBT d'un block entity du registre, pour `StructureTemplate.fillFromWorld`.
/// Réutilise `world::block_entity::structure::block_entity_to_nbt`
/// (`saveWithId` 1.20.1) puis convertit vers le lecteur NBT des structures.
fn block_entity_nbt(
    world: &crate::world::world::World,
    pos: crate::world::block_entity::Pos,
) -> Option<Tag> {
    let block_id = world.get_block_world(pos.0, pos.1, pos.2);
    if let Some(be) = crate::world::block_entity::get(pos) {
        let anvil =
            crate::world::block_entity::structure::block_entity_to_nbt(pos, &be, block_id)?;
        return Some(crate::world::block_entity::structure::anvil_to_gen(&anvil));
    }
    let block_name = crate::minecraft_data::block_name(block_id);
    if block_name == "brewing_stand" {
        if let Some(state) = crate::container::brewing::state_at(pos) {
            let anvil =
                crate::world::block_entity::structure::brewing_stand_to_anvil(pos, &state);
            return Some(crate::world::block_entity::structure::anvil_to_gen(&anvil));
        }
    }
    if crate::world::command_block::is_command_block_block(block_id) {
        if let Some(data) = world.command_blocks.get(&pos) {
            let anvil = crate::world::command_block::to_anvil(None, pos, data);
            return Some(crate::world::block_entity::structure::anvil_to_gen(&anvil));
        }
    }
    None
}

// ─────────────── Gestionnaire de templates en mémoire (Repository) ───────────
//
// `StructureTemplateManager.structureRepository` (1.20.1) : cache des
// templates par `ResourceLocation`, alimenté par `get` (lecture disque
// paresseuse) et `getOrCreate` (SAVE de bloc de structure / déclencheur
// redstone), vidé par `remove` (`unloadStructure` = mode CORNER). Le
// déclencheur redstone SAVE (`StructureBlockEntity.saveStructure(false)`)
// n'écrit **pas** de fichier : le template reste dans ce dépôt mémoire.

type TemplateRepoEntry = (StructureTemplate, String);

fn template_repository() -> &'static Mutex<FastStringMap<TemplateRepoEntry>> {
    static REPO: OnceLock<Mutex<FastStringMap<TemplateRepoEntry>>> = OnceLock::new();
    REPO.get_or_init(|| Mutex::new(FastStringMap::default()))
}

/// `StructureTemplateManager.getOrCreate` + `fillFromWorld` + `setAuthor` :
/// remplace/insère un template et son auteur dans le dépôt mémoire.
pub fn repository_insert(name: &str, template: StructureTemplate, author: &str) {
    if let Ok(mut repo) = template_repository().lock() {
        repo.insert(name.to_string(), (template, author.to_string()));
    }
}

/// `StructureTemplateManager.get` : copie du template en dépôt (clone des
/// palettes/entités, le dépôt reste la source).
pub fn repository_get(name: &str) -> Option<(StructureTemplate, String)> {
    template_repository()
        .lock()
        .ok()
        .and_then(|repo| repo.get(name).cloned())
}

/// `StructureTemplateManager.remove` : retire le template du dépôt (sans
/// toucher au fichier disque).
pub fn repository_remove(name: &str) -> bool {
    template_repository()
        .lock()
        .ok()
        .map(|mut repo| repo.remove(name).is_some())
        .unwrap_or(false)
}

/// Vrai si `name` est présent dans le dépôt mémoire.
pub fn repository_contains(name: &str) -> bool {
    template_repository()
        .lock()
        .ok()
        .map(|repo| repo.contains_key(name))
        .unwrap_or(false)
}

/// Vide le dépôt mémoire (tests, changement de monde).
pub fn clear_template_repository() {
    if let Ok(mut repo) = template_repository().lock() {
        repo.clear();
    }
}

// ───────────────────── Block entities des templates (worldgen) ───────────────
//
// Même modèle que `world::block_entity::pending_loot` : le placement de
// structure écrit les blocs dans un chunk pas encore inséré (aucun
// `BlockEntity` n'existe encore). La vue `ChunkStructureWorld` met le NBT des
// blocs en attente, clé par `(dimension, graine, position monde moteur)` ;
// `World::register_pending_containers` le consomme à l'insertion du chunk et
// appelle [`materialize_pending_block_entity`] (`BlockEntity.load` 1.20.1).
// La graine et la dimension dans la clé évitent qu'un chunk généré hors monde
// (tests, autre dimension) ne pollue un autre monde.

type PendingBlockEntityKey = (
    super::super::dimension::Dimension,
    i64,
    (i32, i32, i32),
);

type PendingBlockEntityMap =
    HashMap<PendingBlockEntityKey, Tag, BuildHasherDefault<ChunkHasher>>;

fn pending_block_entities() -> &'static Mutex<PendingBlockEntityMap> {
    static PENDING: OnceLock<Mutex<PendingBlockEntityMap>> = OnceLock::new();
    PENDING.get_or_init(|| Mutex::new(PendingBlockEntityMap::default()))
}

/// Met en attente le NBT (`saveWithId`) d'un block entity de template en
/// `pos` **monde moteur** (`y` local 0..height).
pub fn set_pending_block_entity(
    dimension: super::super::dimension::Dimension,
    seed: i64,
    pos: (i32, i32, i32),
    nbt: Tag,
) {
    if let Ok(mut map) = pending_block_entities().lock() {
        map.insert((dimension, seed, pos), nbt);
    }
}

/// Retire et renvoie les NBT en attente du chunk `(cx, cz)` pour cette
/// dimension/graine (triés par position : ordre d'insertion déterministe).
pub fn take_pending_block_entities_in_chunk(
    dimension: super::super::dimension::Dimension,
    seed: i64,
    cx: i32,
    cz: i32,
) -> Vec<((i32, i32, i32), Tag)> {
    let Ok(mut map) = pending_block_entities().lock() else {
        return Vec::new();
    };
    let keys: Vec<PendingBlockEntityKey> = map
        .keys()
        .copied()
        .filter(|(dim, s, pos)| {
            *dim == dimension
                && *s == seed
                && pos.0.div_euclid(16) == cx
                && pos.2.div_euclid(16) == cz
        })
        .collect();
    let mut out: Vec<((i32, i32, i32), Tag)> = keys
        .into_iter()
        .filter_map(|key| map.remove(&key).map(|nbt| (key.2, nbt)))
        .collect();
    out.sort_by_key(|(pos, _)| *pos);
    out
}

/// Nombre de NBT de block entities de templates en attente (diagnostic).
pub fn pending_block_entity_count() -> usize {
    pending_block_entities()
        .lock()
        .map(|map| map.len())
        .unwrap_or(0)
}

/// Vide la file d'attente (tests, changement de monde).
pub fn clear_pending_block_entities() {
    if let Ok(mut map) = pending_block_entities().lock() {
        map.clear();
    }
}

/// `BlockEntity` Java (`BuiltInRegistries.BLOCK_ENTITY_TYPE`) correspondant à
/// un bloc du moteur, d'après son nom Prismarine (`BlockEntity.load` crée
/// l'instance depuis l'état de bloc, pas depuis le champ `id` du NBT).
fn template_block_entity_id(block_name: &str) -> Option<&'static str> {
    if block_name.ends_with("_hanging_sign") {
        return Some("minecraft:hanging_sign");
    }
    if block_name.ends_with("_sign") {
        return Some("minecraft:sign");
    }
    if block_name.ends_with("_banner") {
        return Some("minecraft:banner");
    }
    if block_name.ends_with("_shulker_box") {
        return Some("minecraft:shulker_box");
    }
    if block_name.ends_with("_head") || block_name.ends_with("_skull") {
        return Some("minecraft:skull");
    }
    if block_name.ends_with("_bed") {
        return Some("minecraft:bed");
    }
    Some(match block_name {
        "chest" | "trapped_chest" => "minecraft:chest",
        "barrel" => "minecraft:barrel",
        "hopper" => "minecraft:hopper",
        "furnace" => "minecraft:furnace",
        "blast_furnace" => "minecraft:blast_furnace",
        "smoker" => "minecraft:smoker",
        "campfire" => "minecraft:campfire",
        "soul_campfire" => "minecraft:soul_campfire",
        "dispenser" => "minecraft:dispenser",
        "dropper" => "minecraft:dropper",
        "spawner" => "minecraft:mob_spawner",
        "beacon" => "minecraft:beacon",
        "conduit" => "minecraft:conduit",
        "jukebox" => "minecraft:jukebox",
        "bell" => "minecraft:bell",
        "lectern" => "minecraft:lectern",
        "sculk_catalyst" => "minecraft:sculk_catalyst",
        "sculk_sensor" => "minecraft:sculk_sensor",
        "calibrated_sculk_sensor" => "minecraft:calibrated_sculk_sensor",
        "sculk_shrieker" => "minecraft:sculk_shrieker",
        "enchanting_table" => "minecraft:enchanting_table",
        "jigsaw" => "minecraft:jigsaw",
        "structure_block" => "minecraft:structure_block",
        "chiseled_bookshelf" => "minecraft:chiseled_bookshelf",
        "decorated_pot" => "minecraft:decorated_pot",
        "suspicious_sand" | "suspicious_gravel" => "minecraft:brushable_block",
        "comparator" => "minecraft:comparator",
        "daylight_detector" => "minecraft:daylight_detector",
        "end_portal" => "minecraft:end_portal",
        _ => return None,
    })
}

/// Matérialise le block entity d'un template en `pos` **monde moteur** :
/// `BlockEntity.load(nbt)` après création par `setBlock`. L'`id` est déduit du
/// bloc posé (`state`) et remplace celui du NBT, comme Java. Renvoie `true`
/// si un `BlockEntity` moteur a été enregistré (les types hors registre —
/// alambic, bloc de commande… — sont ignorés).
pub fn materialize_pending_block_entity(pos: (i32, i32, i32), nbt: &Tag, state: u16) -> bool {
    materialize_block_entity_nbt(pos, nbt, state)
}

/// Matérialise le NBT d'un block entity de template en `pos` d'après l'état
/// de bloc posé. Gère le registre `BlockEntity` et l'alambic
/// (`container::brewing::store_state`) ; le bloc de commande (registre
/// `World::command_blocks`, nécessite `&mut World`) est traité par
/// `StructureState::load_structure` et ignoré au worldgen (documenté).
pub fn materialize_block_entity_nbt(pos: (i32, i32, i32), nbt: &Tag, state: u16) -> bool {
    if crate::world::block::is_air_state(state) {
        return false;
    }
    let block_id = block_of_state(state);
    let block_name = crate::minecraft_data::block_name(block_id);
    let id = if block_name == "brewing_stand" {
        "minecraft:brewing_stand"
    } else {
        match template_block_entity_id(block_name) {
            Some(id) => id,
            None => return false,
        }
    };
    let mut tag = nbt.clone();
    if let Tag::Compound(entries) = &mut tag {
        nbt_remove(entries, "id");
        nbt_set(entries, "id", Tag::String(id.to_string()));
    }
    let anvil = crate::world::block_entity::structure::gen_to_anvil(&tag);
    if id == "minecraft:brewing_stand" {
        let Some(brew) =
            crate::world::block_entity::structure::brewing_state_from_anvil(&anvil)
        else {
            return false;
        };
        crate::container::brewing::store_state(pos, brew);
        crate::world::block_entity::store_container_custom_name(
            pos,
            crate::world::block_entity::structure::custom_name_from_anvil(&anvil)
                .as_deref(),
        );
        return true;
    }
    let Some(be) = crate::world::block_entity::structure::block_entity_from_nbt(
        pos, &anvil, block_id,
    ) else {
        return false;
    };
    // `CampfireBlockEntity` : `lit` vit dans l'état de bloc, pas dans le NBT.
    let be = match be {
        crate::world::block_entity::BlockEntity::Campfire(mut campfire) => {
            campfire.lit = crate::world::block::property(state, "lit") != Some("false");
            crate::world::block_entity::BlockEntity::Campfire(campfire)
        }
        other => other,
    };
    crate::world::block_entity::store(pos, be);
    true
}

/// `NbtUtils.writeBlockState` : `{Name, Properties}` d'un état moteur.
pub fn state_to_tag(state: u16) -> Tag {
    let block = block_of_state(state);
    let name = format!("minecraft:{}", crate::minecraft_data::block_name(block));
    let props = crate::world::block::state_properties(state);
    let mut entries: Vec<(String, Tag)> = Vec::with_capacity(2);
    entries.push(("Name".to_string(), Tag::String(name)));
    if !props.is_empty() {
        entries.push((
            "Properties".to_string(),
            Tag::Compound(
                props
                    .iter()
                    .map(|(k, v)| (k.clone(), Tag::String(v.clone())))
                    .collect(),
            ),
        ));
    }
    Tag::Compound(entries)
}

fn write_nbt_string(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(&(s.len() as u16).to_be_bytes());
    out.extend_from_slice(s.as_bytes());
}

/// Écrit un tag **sans** son en-tête (type + nom), comme le payload d'un
/// `List`/`Compound` NBT.
fn write_nbt_payload(out: &mut Vec<u8>, tag: &Tag) {
    match tag {
        Tag::End => {}
        Tag::Byte(v) => out.push(*v as u8),
        Tag::Short(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Int(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Long(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Float(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Double(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::ByteArray(v) => {
            out.extend_from_slice(&(v.len() as i32).to_be_bytes());
            out.extend_from_slice(v);
        }
        Tag::String(s) => write_nbt_string(out, s),
        Tag::List(items) => {
            let elem_type = items.first().map(nbt_type_id).unwrap_or(0);
            out.push(elem_type);
            out.extend_from_slice(&(items.len() as i32).to_be_bytes());
            for item in items {
                write_nbt_payload(out, item);
            }
        }
        Tag::Compound(entries) => {
            for (name, value) in entries {
                out.push(nbt_type_id(value));
                write_nbt_string(out, name);
                write_nbt_payload(out, value);
            }
            out.push(0); // End
        }
        Tag::IntArray(v) => {
            out.extend_from_slice(&(v.len() as i32).to_be_bytes());
            for value in v {
                out.extend_from_slice(&value.to_be_bytes());
            }
        }
        Tag::LongArray(v) => {
            out.extend_from_slice(&(v.len() as i32).to_be_bytes());
            for value in v {
                out.extend_from_slice(&value.to_be_bytes());
            }
        }
    }
}

fn nbt_type_id(tag: &Tag) -> u8 {
    match tag {
        Tag::End => 0,
        Tag::Byte(_) => 1,
        Tag::Short(_) => 2,
        Tag::Int(_) => 3,
        Tag::Long(_) => 4,
        Tag::Float(_) => 5,
        Tag::Double(_) => 6,
        Tag::ByteArray(_) => 7,
        Tag::String(_) => 8,
        Tag::List(_) => 9,
        Tag::Compound(_) => 10,
        Tag::IntArray(_) => 11,
        Tag::LongArray(_) => 12,
    }
}

/// `NbtUtils.readBlockState` : `{Name: "minecraft:stone", Properties: {...}}`.
///
/// Aussi utilisé pour les `output_state` des `processor_list` JSON
/// (`{"Name": "minecraft:air", "Properties": {...}}`).
pub fn parse_block_state_json(tag: &Tag) -> u16 {
    let Some(name) = tag.string("Name") else {
        return 0;
    };
    let short = name.strip_prefix("minecraft:").unwrap_or(name);
    let Some(block) = crate::minecraft_data::id_by_name(short) else {
        return 0;
    };
    let mut props: Vec<(String, String)> = Vec::new();
    if let Some(properties) = tag.get("Properties") {
        for (key, value) in properties.entries() {
            let value = match value {
                Tag::String(s) => s.clone(),
                Tag::Int(v) => v.to_string(),
                Tag::Byte(v) => v.to_string(),
                _ => continue,
            };
            props.push((key.clone(), value));
        }
    }
    if props.is_empty() {
        return default_state(block);
    }
    let refs: Vec<(&str, &str)> = props
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    state_with(block, &refs).unwrap_or_else(|| default_state(block))
}

/// Parse une chaîne d'état de bloc (`minecraft:netherrack`,
/// `minecraft:oak_stairs[facing=east,half=top]`) — utilisée par les blocs
/// `jigsaw` des templates (`final_state`).
pub fn parse_block_state_string(s: &str) -> Option<u16> {
    let s = s.trim();
    let (name, props) = match s.find('[') {
        Some(i) => {
            let end = s.rfind(']').unwrap_or(s.len());
            (&s[..i], Some(&s[i + 1..end.min(s.len())]))
        }
        None => (s, None),
    };
    let short = name
        .trim()
        .strip_prefix("minecraft:")
        .unwrap_or(name.trim());
    let block = crate::minecraft_data::id_by_name(short)?;
    match props {
        None => Some(default_state(block)),
        Some(props) => {
            let mut pairs: Vec<(String, String)> = Vec::new();
            for pair in props.split(',') {
                if let Some((k, v)) = pair.split_once('=') {
                    pairs.push((k.trim().to_string(), v.trim().to_string()));
                }
            }
            let refs: Vec<(&str, &str)> = pairs
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .collect();
            state_with(block, &refs).or_else(|| Some(default_state(block)))
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// StructurePlaceSettings
// ─────────────────────────────────────────────────────────────────────────────

/// `StructurePlaceSettings` (sous-ensemble utilisé par les structures portées).
#[derive(Clone, Debug)]
pub struct StructurePlaceSettings {
    pub mirror: Mirror,
    pub rotation: Rotation,
    pub rotation_pivot: (i32, i32, i32),
    pub ignore_entities: bool,
    pub bounding_box: Option<BoundingBox>,
    pub keep_liquids: bool,
    pub processors: Vec<Processor>,
    /// `StructurePlaceSettings.getKnownShape()` (défaut `false` ;
    /// `SinglePoolElement` jigsaw met `true` → pas de `updateShapeAtEdge` ni
    /// `updateFromNeighbourShapes`).
    pub known_shape: bool,
    /// `StructurePlaceSettings.shouldFinalizeEntities()` (défaut `false` ;
    /// `SinglePoolElement` jigsaw met `true`).
    pub finalize_entities: bool,
    /// `SinglePoolElement.getSettings(..., keepJigsaws)` : quand vrai, les
    /// blocs `jigsaw` du template sont conservés (pas de
    /// `JigsawReplacementProcessor`). Utilisé par `JigsawBlockEntity.generate`.
    pub keep_jigsaws: bool,
}

impl Default for StructurePlaceSettings {
    fn default() -> Self {
        Self {
            mirror: Mirror::None,
            rotation: Rotation::None,
            rotation_pivot: (0, 0, 0),
            ignore_entities: false,
            bounding_box: None,
            keep_liquids: true,
            processors: Vec::new(),
            known_shape: false,
            finalize_entities: false,
            keep_jigsaws: false,
        }
    }
}

impl StructurePlaceSettings {
    pub fn set_rotation(mut self, rotation: Rotation) -> Self {
        self.rotation = rotation;
        self
    }

    pub fn set_mirror(mut self, mirror: Mirror) -> Self {
        self.mirror = mirror;
        self
    }

    pub fn set_rotation_pivot(mut self, pivot: (i32, i32, i32)) -> Self {
        self.rotation_pivot = pivot;
        self
    }

    pub fn add_processor(mut self, processor: Processor) -> Self {
        self.processors.push(processor);
        self
    }

    pub fn set_known_shape(mut self, known_shape: bool) -> Self {
        self.known_shape = known_shape;
        self
    }

    pub fn set_finalize_entities(mut self, finalize_entities: bool) -> Self {
        self.finalize_entities = finalize_entities;
        self
    }

    pub fn set_keep_jigsaws(mut self, keep_jigsaws: bool) -> Self {
        self.keep_jigsaws = keep_jigsaws;
        self
    }

    /// `StructurePlaceSettings.getRandom(pos)` : RNG Legacy dérivé de la
    /// position (`RandomSource.create(Mth.getSeed(pos))`) — les pièces
    /// portées ne posent jamais `settings.random`.
    pub fn random_for(&self, pos: (i32, i32, i32)) -> Rng {
        let seed = mth_get_seed(pos.0, pos.1, pos.2) as i64;
        Rng::legacy_seed(seed)
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Processeurs
// ─────────────────────────────────────────────────────────────────────────────

/// `ProcessorRule` (`RandomBlockMatchTest`/`BlockMatchTest` + `AlwaysTrueTest`).
#[derive(Clone, Debug)]
pub struct Rule {
    pub input_block: u16,
    /// `true` : `RandomBlockMatchTest` (`nextFloat() < probability`) ;
    /// `false` : `BlockMatchTest` (sans tirage).
    pub random: bool,
    pub probability: f32,
    /// Bloc cible (id de **bloc**, pas d'état : l'état posé est son état par
    /// défaut, comme `Blocks.X.defaultBlockState()` de Java).
    pub result: u16,
}

/// Prédicat d'entrée d'une `ProcessorRule` JSON (`RuleTest`, 1.20.1) :
/// `AlwaysTrueTest` / `BlockMatchTest` / `BlockStateMatchTest` /
/// `TagMatchTest` / `RandomBlockMatchTest` / `RandomBlockStateMatchTest`.
#[derive(Clone, Debug)]
pub enum RuleInput {
    /// `RandomBlockMatchTest` (`nextFloat() < probability` si le bloc matche).
    RandomBlock { block: u16, probability: f32 },
    /// `RandomBlockStateMatchTest` (état exact + probabilité).
    RandomBlockState { state: u16, probability: f32 },
    /// `BlockMatchTest`.
    Block { block: u16 },
    /// `BlockstateMatchTest` (état exact).
    BlockState { state: u16 },
    /// `TagMatchTest` (tag résolu au placement).
    Tag { tag: String },
    /// `AlwaysTrueTest`.
    AlwaysTrue,
}

/// Prédicat de localisation (`RuleTest` 1.20.1 sur l'état **du monde** ;
/// mêmes 6 types que `RuleInput` — `ProcessorRule.locPredicate` est un
/// `RuleTest` dans Vanilla, pas un `LocationPredicate` d'advancement).
#[derive(Clone, Debug)]
pub enum RuleLocation {
    AlwaysTrue,
    Block { block: u16 },
    BlockState { state: u16 },
    Tag { tag: String },
    RandomBlock { block: u16, probability: f32 },
    RandomBlockState { state: u16, probability: f32 },
}

/// `PosRuleTest` (1.20.1) : `LinearPosTest` ou `AxisAlignedLinearPosTest`.
/// `test(processedPos, originalPos, rng)` utilise `processedPos - originalPos`
/// (`originalPos` = paramètre `original_pos` de `placeInWorld`, c.-à-d. le
/// centre de la structure passé par `StructureStart.placeInChunk`).
#[derive(Clone, Debug)]
pub enum PosRule {
    Linear {
        min_chance: f32,
        max_chance: f32,
        min_dist: i32,
        max_dist: i32,
    },
    AxisAlignedLinear {
        min_chance: f32,
        max_chance: f32,
        min_dist: i32,
        max_dist: i32,
        /// 0 = x, 1 = y, 2 = z.
        axis: u8,
    },
}

impl PosRule {
    fn test(&self, processed_pos: (i32, i32, i32), original_pos: (i32, i32, i32), rng: &mut Rng) -> bool {
        let (min_chance, max_chance, min_dist, max_dist, dist) = match self {
            PosRule::Linear {
                min_chance,
                max_chance,
                min_dist,
                max_dist,
            } => {
                // `BlockPos.distManhattan`.
                let dist = (processed_pos.0 - original_pos.0).abs()
                    + (processed_pos.1 - original_pos.1).abs()
                    + (processed_pos.2 - original_pos.2).abs();
                (*min_chance, *max_chance, *min_dist, *max_dist, dist)
            }
            PosRule::AxisAlignedLinear {
                min_chance,
                max_chance,
                min_dist,
                max_dist,
                axis,
            } => {
                // `Direction.get(POSITIVE, axis)` + `abs((processed - original) * step)`.
                let dist = match axis {
                    0 => (processed_pos.0 - original_pos.0).abs(),
                    1 => (processed_pos.1 - original_pos.1).abs(),
                    _ => (processed_pos.2 - original_pos.2).abs(),
                };
                (*min_chance, *max_chance, *min_dist, *max_dist, dist)
            }
        };
        // `Mth.inverseLerp` (sans clamp) puis `Mth.clampedLerp` (f32).
        let value = dist as f32;
        let lerp = (value - min_dist as f32) / (max_dist as f32 - min_dist as f32);
        let chance = min_chance + lerp.clamp(0.0, 1.0) * (max_chance - min_chance);
        rng.next_float() <= chance
    }
}

/// `ProcessorRule` complet (JSON `processor_list`).
#[derive(Clone, Debug)]
pub struct JsonRule {
    pub input: RuleInput,
    pub location: RuleLocation,
    pub position: Option<PosRule>,
    pub output: u16,
    /// `block_entity_modifier` `append_loot` (trail ruins, processor lists
    /// JSON) : table de butin écrite dans le NBT du bloc produit avec
    /// `LootTableSeed = randomsource.nextLong()` (cf. `AppendLoot.apply`),
    /// comme le fait `RuleProcessor` Java.
    pub loot_table: Option<String>,
}

/// Parse un `RuleTest` JSON (entrée ou localisation).
fn parse_rule_test(json: &Value) -> Result<RuleInput, String> {
    let ty_raw = json
        .get("predicate_type")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let ty = ty_raw.strip_prefix("minecraft:").unwrap_or(ty_raw);
    let probability = json
        .get("probability")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0) as f32;
    Ok(match ty {
        "random_block_match" => RuleInput::RandomBlock {
            block: block_of_json(json, "block")?,
            probability,
        },
        "random_blockstate_match" => RuleInput::RandomBlockState {
            state: json
                .get("block_state")
                .map(parse_block_state_value)
                .transpose()?
                .ok_or("random_blockstate_match sans `block_state`")?,
            probability,
        },
        "block_match" => RuleInput::Block {
            block: block_of_json(json, "block")?,
        },
        "blockstate_match" => RuleInput::BlockState {
            state: json
                .get("block_state")
                .map(parse_block_state_value)
                .transpose()?
                .ok_or("blockstate_match sans `block_state`")?,
        },
        "tag_match" => RuleInput::Tag {
            tag: json
                .get("tag")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
        },
        "always_true" => RuleInput::AlwaysTrue,
        other => return Err(format!("predicate_type inconnu : {other}")),
    })
}

pub fn parse_rule_location(json: &Value) -> Result<RuleLocation, String> {
    // `ProcessorRule.locPredicate` est un `RuleTest` : mêmes prédicats que
    // `input_predicate`.
    Ok(match parse_rule_test(json)? {
        RuleInput::AlwaysTrue => RuleLocation::AlwaysTrue,
        RuleInput::Block { block } => RuleLocation::Block { block },
        RuleInput::BlockState { state } => RuleLocation::BlockState { state },
        RuleInput::Tag { tag } => RuleLocation::Tag { tag },
        RuleInput::RandomBlock { block, probability } => {
            RuleLocation::RandomBlock { block, probability }
        }
        RuleInput::RandomBlockState { state, probability } => {
            RuleLocation::RandomBlockState { state, probability }
        }
    })
}

/// Parse un `PosRuleTest` JSON (`base_rule` absent => `always_true`).
pub fn parse_pos_rule(json: &Value) -> Result<PosRule, String> {
    let ty_raw = json
        .get("predicate_type")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let ty = ty_raw.strip_prefix("minecraft:").unwrap_or(ty_raw);
    let get_f = |name: &str| -> f32 {
        json.get(name).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32
    };
    let get_i = |name: &str| -> i32 {
        json.get(name).and_then(|v| v.as_i64()).unwrap_or(0) as i32
    };
    match ty {
        "linear_pos" => Ok(PosRule::Linear {
            min_chance: get_f("min_chance"),
            max_chance: get_f("max_chance"),
            min_dist: get_i("min_dist"),
            max_dist: get_i("max_dist"),
        }),
        "axis_aligned_linear_pos" => Ok(PosRule::AxisAlignedLinear {
            min_chance: get_f("min_chance"),
            max_chance: get_f("max_chance"),
            min_dist: get_i("min_dist"),
            max_dist: get_i("max_dist"),
            axis: match json.get("axis").and_then(|v| v.as_str()).unwrap_or("y") {
                "x" => 0,
                "z" => 2,
                _ => 1,
            },
        }),
        other => Err(format!("position_predicate inconnu : {other}")),
    }
}

/// Parse une règle `ProcessorRule` JSON complète.
pub fn parse_json_rule(json: &Value) -> Result<JsonRule, String> {
    let input = parse_rule_test(
        json.get("input_predicate")
            .ok_or("rule sans `input_predicate`")?,
    )?;
    let location = parse_rule_location(
        json.get("location_predicate")
            .ok_or("rule sans `location_predicate`")?,
    )?;
    let position = match json.get("position_predicate") {
        None => None,
        Some(p) => {
            let ty = p
                .get("predicate_type")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if ty.strip_prefix("minecraft:").unwrap_or(ty) == "always_true" {
                None
            } else {
                Some(parse_pos_rule(p)?)
            }
        }
    };
    let output = json
        .get("output_state")
        .map(parse_block_state_value)
        .transpose()?
        .unwrap_or(0);
    let loot_table = match json.get("block_entity_modifier") {
        None => None,
        Some(modifier) => {
            let ty = modifier
                .get("type")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            match ty.strip_prefix("minecraft:").unwrap_or(ty) {
                "passthrough" => None,
                "append_loot" => Some(
                    modifier
                        .get("loot_table")
                        .and_then(|v| v.as_str())
                        .ok_or("append_loot sans `loot_table`")?
                        .to_string(),
                ),
                other => return Err(format!("block_entity_modifier inconnu : {other}")),
            }
        }
    };
    Ok(JsonRule {
        input,
        location,
        position,
        output,
        loot_table,
    })
}

/// `output_state`/`block_state` JSON : `{"Name": ..., "Properties": {...}}`.
pub fn parse_block_state_value(json: &Value) -> Result<u16, String> {
    let name = json
        .get("Name")
        .and_then(|v| v.as_str())
        .ok_or("état de bloc sans `Name`")?;
    let short = name.strip_prefix("minecraft:").unwrap_or(name);
    let block =
        crate::minecraft_data::id_by_name(short).ok_or_else(|| format!("bloc inconnu : {name}"))?;
    let mut props: Vec<(String, String)> = Vec::new();
    if let Some(properties) = json.get("Properties").and_then(|v| v.as_object()) {
        for (key, value) in properties {
            let value = match value {
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string(),
                Value::Bool(b) => b.to_string(),
                _ => continue,
            };
            props.push((key.clone(), value));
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

fn block_of_json(json: &Value, field: &str) -> Result<u16, String> {
    let name = json
        .get(field)
        .and_then(|v| v.as_str())
        .ok_or_else(|| format!("prédicat sans `{field}`"))?;
    json_block_id(name).ok_or_else(|| format!("bloc inconnu : {name}"))
}

/// `Heightmap.Types` JSON → [`HeightmapKind`].
pub fn parse_heightmap(name: &str) -> Option<HeightmapKind> {
    Some(match name {
        "WORLD_SURFACE_WG" => HeightmapKind::WorldSurfaceWg,
        "OCEAN_FLOOR_WG" => HeightmapKind::OceanFloorWg,
        "WORLD_SURFACE" => HeightmapKind::WorldSurface,
        "OCEAN_FLOOR" => HeightmapKind::OceanFloor,
        "MOTION_BLOCKING" => HeightmapKind::MotionBlocking,
        "MOTION_BLOCKING_NO_LEAVES" => HeightmapKind::MotionBlockingNoLeaves,
        _ => return None,
    })
}

/// Parse un `StructureProcessor` JSON (les 11 types Vanilla 1.20.1).
/// Un type inconnu renvoie `Ok(None)` et ajoute `processor:<type>` à
/// `unsupported` (diagnostic, jamais ignoré silencieusement).
pub fn parse_processor(
    json: &Value,
    unsupported: &mut Vec<String>,
) -> Result<Option<Processor>, String> {
    let ty_raw = json
        .get("processor_type")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let ty = ty_raw.strip_prefix("minecraft:").unwrap_or(ty_raw);
    Ok(match ty {
        "rule" => {
            let mut rules = Vec::new();
            if let Some(list) = json.get("rules").and_then(|v| v.as_array()) {
                for rule in list {
                    rules.push(parse_json_rule(rule)?);
                }
            }
            Some(Processor::JsonRule(rules))
        }
        "protected_blocks" => {
            let value = json
                .get("value")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            Some(Processor::ProtectedTag(value))
        }
        "block_rot" => Some(Processor::BlockRotTagged {
            integrity: json
                .get("integrity")
                .and_then(|v| v.as_f64())
                .unwrap_or(1.0) as f32,
            rottable_tag: json
                .get("rottable_blocks")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
        }),
        "block_ignore" => {
            let mut blocks = Vec::new();
            if let Some(list) = json.get("blocks").and_then(|v| v.as_array()) {
                for entry in list {
                    if let Some(name) = entry.as_str() {
                        if let Some(id) = json_block_id(name) {
                            blocks.push(id);
                        }
                    } else if let Some(name) = entry.get("Name").and_then(|v| v.as_str()) {
                        if let Some(id) = json_block_id(name) {
                            blocks.push(id);
                        }
                    }
                }
            }
            Some(Processor::BlockIgnore(blocks))
        }
        "block_age" => Some(Processor::BlockAge {
            mossiness: json
                .get("mossiness")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0) as f32,
        }),
        "gravity" => {
            let kind = json
                .get("heightmap")
                .and_then(|v| v.as_str())
                .and_then(parse_heightmap)
                .unwrap_or(HeightmapKind::WorldSurfaceWg);
            let offset = json.get("offset").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            Some(Processor::Gravity { kind, offset })
        }
        "jigsaw_replacement" => Some(Processor::JigsawReplacement),
        "blackstone_replace" => Some(Processor::BlackstoneReplace),
        "lava_submerged_block" => Some(Processor::LavaSubmerged),
        "nop" => Some(Processor::Nop),
        "capped" => {
            let limit = parse_int_provider(
                json.get("limit")
                    .ok_or("capped sans `limit`")?,
            )?;
            let delegate_json = json
                .get("delegate")
                .ok_or("capped sans `delegate`")?;
            match parse_processor(delegate_json, unsupported)? {
                Some(delegate) => Some(Processor::CappedDelegate {
                    limit,
                    delegate: Box::new(delegate),
                }),
                None => None,
            }
        }
        _ => {
            unsupported.push(format!("processor:{ty_raw}"));
            None
        }
    })
}

/// Tags de blocs requis par les `processor_list` jigsaw, absents de
/// [`crate::world::gen::tags`] (qui ne couvre que carvers/features). Listes
/// 1.20.1 reconstruites (`data/minecraft/tags/blocks/**`). Résolution mémoïsée
/// (appelée par bloc dans les processeurs).
pub fn processor_tag_blocks(tag: &str) -> Vec<u16> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<String, Vec<u16>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some(blocks) = guard.get(tag) {
            return blocks.clone();
        }
    }
    let blocks = processor_tag_blocks_uncached(tag);
    // Un résultat vide (registre de blocs pas encore installé) n'est pas
    // mémoïsé : le prochain appel réessaiera.
    if !blocks.is_empty() {
        if let Ok(mut guard) = cache.lock() {
            guard.insert(tag.to_string(), blocks.clone());
        }
    }
    blocks
}

fn processor_tag_blocks_uncached(tag: &str) -> Vec<u16> {
    let short = tag
        .trim_start_matches('#')
        .strip_prefix("minecraft:")
        .unwrap_or_else(|| tag.trim_start_matches('#'));
    let names: Option<&[&str]> = match short {
        "doors" => Some(&[
            "oak_door",
            "spruce_door",
            "birch_door",
            "jungle_door",
            "acacia_door",
            "dark_oak_door",
            "mangrove_door",
            "cherry_door",
            "bamboo_door",
            "crimson_door",
            "warped_door",
            "iron_door",
        ]),
        "ancient_city_replaceable" => Some(&[
            "deepslate",
            "cobbled_deepslate",
            "deepslate_bricks",
            "deepslate_tiles",
            "cracked_deepslate_bricks",
            "cracked_deepslate_tiles",
            "deepslate_brick_slab",
            "deepslate_tile_slab",
            "deepslate_brick_stairs",
            "deepslate_tile_stairs",
            "deepslate_brick_wall",
            "deepslate_tile_wall",
            "chiseled_deepslate",
            "gray_wool",
            "gray_carpet",
            "gray_candle",
            "sculk",
            "sculk_vein",
            "sculk_catalyst",
            "sculk_shrieker",
            "sculk_sensor",
            "soul_lantern",
            "soul_torch",
            "soul_wall_torch",
            "reinforced_deepslate",
            "water",
            "lava",
        ]),
        "trail_ruins_replaceable" => Some(&[
            "dirt",
            "coarse_dirt",
            "gravel",
            "mud",
            "sand",
            "red_sand",
            "clay",
            "terracotta",
            "white_terracotta",
            "orange_terracotta",
            "yellow_terracotta",
            "brown_terracotta",
            "sandstone",
            "red_sandstone",
            "stone",
            "deepslate",
        ]),
        _ => None,
    };
    match names {
        Some(list) => list
            .iter()
            .filter_map(|n| crate::minecraft_data::id_by_name(n))
            .collect(),
        None => crate::world::gen::tags::tag_blocks(short),
    }
}

/// `BuiltInRegistries.BLOCK.byNameCodec()` : id Prismarine d'un nom JSON.
pub(crate) fn json_block_id(name: &str) -> Option<u16> {
    let short = name.strip_prefix("minecraft:").unwrap_or(name);
    crate::minecraft_data::id_by_name(short)
}

/// `BlackstoneReplaceProcessor.BLOCK_MAP` : bloc source → bloc cible.
///
/// Port fidèle de la table 1.20.1 (pierre → blackstone/polished blackstone,
/// escaliers/dalles/murs assortis, `iron_bars` → `chain`).
fn blackstone_replacement(block: u16) -> Option<u16> {
    let target = match crate::minecraft_data::block_name(block) {
        "cobblestone" | "mossy_cobblestone" => "blackstone",
        "stone" => "polished_blackstone",
        "stone_bricks" | "mossy_stone_bricks" => "polished_blackstone_bricks",
        "cobblestone_stairs" | "mossy_cobblestone_stairs" => "blackstone_stairs",
        "stone_stairs" => "polished_blackstone_stairs",
        "stone_brick_stairs" | "mossy_stone_brick_stairs" => "polished_blackstone_brick_stairs",
        "cobblestone_slab" | "mossy_cobblestone_slab" => "blackstone_slab",
        "smooth_stone_slab" | "stone_slab" => "polished_blackstone_slab",
        "stone_brick_slab" | "mossy_stone_brick_slab" => "polished_blackstone_brick_slab",
        "stone_brick_wall" | "mossy_stone_brick_wall" => "polished_blackstone_brick_wall",
        "cobblestone_wall" | "mossy_cobblestone_wall" => "blackstone_wall",
        "chiseled_stone_bricks" => "chiseled_polished_blackstone",
        "cracked_stone_bricks" => "cracked_polished_blackstone_bricks",
        "iron_bars" => "chain",
        _ => return None,
    };
    crate::minecraft_data::id_by_name(target)
}

/// `BlackstoneReplaceProcessor.processBlock` : conserve `facing`/`half`
/// (escaliers) et `type` (dalles) quand le bloc cible possède ces propriétés.
fn blackstone_state(source: u16, target: u16) -> u16 {
    let target_default = default_state(target);
    let target_props = crate::world::block::state_properties(target_default);
    let mut pairs: Vec<(&str, &'static str)> = Vec::new();
    for name in ["facing", "half", "type"] {
        if !target_props.iter().any(|(n, _)| n.as_str() == name) {
            continue;
        }
        if let Some(value) = crate::world::block::property(source, name) {
            pairs.push((name, value));
        }
    }
    crate::world::block::state_with(target, &pairs).unwrap_or(target_default)
}

/// Sous-ensemble des `StructureProcessor` utilisés par les structures portées.
#[derive(Clone, Debug)]
pub enum Processor {
    /// `BlockIgnoreProcessor` (liste d'IDs de blocs ignorés).
    BlockIgnore(Vec<u16>),
    /// `BlockRotProcessor` : intégrité (les blocs « pourris » disparaissent).
    BlockRot {
        integrity: f32,
        rottable: Option<Vec<u16>>,
    },
    /// `RuleProcessor` (règles ordonnées).
    Rule(Vec<Rule>),
    /// `BlockAgeProcessor` (mossiness).
    BlockAge { mossiness: f32 },
    /// `ProtectedBlockProcessor` (tag `features_cannot_replace`).
    Protected(Vec<u16>),
    /// `LavaSubmergedBlockProcessor` : un bloc non plein immergé dans la lave
    /// reste de la lave.
    LavaSubmerged,
    /// `CappedProcessor(RuleProcessor([BlockMatchTest(input) → result]))` :
    /// jusqu'à `limit` blocs remplacés, indices mélangés
    /// (`Util.toShuffledList`), RNG positionnel Legacy sur `level.getSeed()`.
    /// `input_block`/`result` sont des ids de **bloc** (`result` posé via son
    /// état par défaut). `loot_table` reproduit `AppendLoot` du
    /// `archyRuleProcessor` des ruines océaniques : le bloc remplacé reçoit un
    /// compound `{LootTable: ...}`.
    CappedRule {
        limit: i32,
        input_block: u16,
        result: u16,
        loot_table: Option<&'static str>,
    },
    /// `JigsawReplacementProcessor` : bloc `jigsaw` → `final_state` du NBT
    /// (`structure_void` → bloc retiré).
    JigsawReplacement,
    /// `GravityProcessor` (projection `terrain_matching`) : le bloc est posé à
    /// la hauteur du heightmap + `offset`, décalé de son y local d'origine.
    Gravity { kind: HeightmapKind, offset: i32 },
    /// `RuleProcessor` JSON complet (prédicats variés).
    JsonRule(Vec<JsonRule>),
    /// `ProtectedBlockProcessor` par **tag** (résolu au placement).
    ProtectedTag(String),
    /// `BlackstoneReplaceProcessor` : variantes de pierre → blackstone, minerais
    /// → gilded blackstone, barres de fer → chaînes (portails en ruine du
    /// Nether, `replace_with_blackstone`).
    BlackstoneReplace,
    /// `BlockRotProcessor` avec `rottable_blocks` par tag.
    BlockRotTagged {
        integrity: f32,
        rottable_tag: Option<String>,
    },
    /// `CappedProcessor` générique (`delegate` appliqué à ≤ `limit` blocs ;
    /// `limit` est un `IntProvider`, le plus souvent constant).
    CappedDelegate {
        limit: IntProvider,
        delegate: Box<Processor>,
    },
    /// `NopProcessor` : ne modifie rien.
    Nop,
}

impl Processor {
    /// Renvoie `false` pour supprimer le bloc, `true` pour le garder (l'état
    /// peut avoir été remplacé).
    #[allow(clippy::too_many_arguments)]
    pub fn process(
        &self,
        world: &dyn StructureWorld,
        template_pos: (i32, i32, i32),
        original_pos: (i32, i32, i32),
        original: &StructureBlockInfo,
        pos: &mut (i32, i32, i32),
        state: &mut u16,
        settings: &StructurePlaceSettings,
    ) -> bool {
        let mut nbt = original.nbt.clone();
        self.process_with_nbt(
            world,
            template_pos,
            original_pos,
            original,
            pos,
            state,
            &mut nbt,
            settings,
            None,
        )
    }

    /// Variante qui propage aussi le NBT du bloc (modificateur `append_loot`).
    #[allow(clippy::too_many_arguments)]
    pub fn process_with_nbt(
        &self,
        world: &dyn StructureWorld,
        template_pos: (i32, i32, i32),
        original_pos: (i32, i32, i32),
        original: &StructureBlockInfo,
        pos: &mut (i32, i32, i32),
        state: &mut u16,
        nbt: &mut Option<Tag>,
        settings: &StructurePlaceSettings,
        rng: Option<&mut Rng>,
    ) -> bool {
        self.process_impl(
            world,
            template_pos,
            original_pos,
            original,
            pos,
            state,
            nbt,
            settings,
            rng,
        )
    }

    /// Variante avec `StructurePlaceSettings.random` explicite (features :
    /// `FossilFeature` ou tout appelant faisant `settings.setRandom(rng)`).
    /// Utilisé par les processeurs qui appellent `settings.getRandom(pos)` :
    /// `BlockRotProcessor`, `BlockRotProcessor` par tag, `BlockAgeProcessor`.
    /// `RuleProcessor` garde son RNG positionnel (`Mth.getSeed(pos)`), comme
    /// dans `RuleProcessor.java`.
    #[allow(clippy::too_many_arguments)]
    pub fn process_with_random(
        &self,
        world: &dyn StructureWorld,
        template_pos: (i32, i32, i32),
        original_pos: (i32, i32, i32),
        original: &StructureBlockInfo,
        pos: &mut (i32, i32, i32),
        state: &mut u16,
        settings: &StructurePlaceSettings,
        rng: &mut Rng,
    ) -> bool {
        let mut nbt = original.nbt.clone();
        self.process_with_random_and_nbt(
            world,
            template_pos,
            original_pos,
            original,
            pos,
            state,
            &mut nbt,
            settings,
            rng,
        )
    }

    /// Variante `process_with_random` qui propage aussi le NBT (`append_loot`).
    #[allow(clippy::too_many_arguments)]
    pub fn process_with_random_and_nbt(
        &self,
        world: &dyn StructureWorld,
        template_pos: (i32, i32, i32),
        original_pos: (i32, i32, i32),
        original: &StructureBlockInfo,
        pos: &mut (i32, i32, i32),
        state: &mut u16,
        nbt: &mut Option<Tag>,
        settings: &StructurePlaceSettings,
        rng: &mut Rng,
    ) -> bool {
        self.process_impl(
            world,
            template_pos,
            original_pos,
            original,
            pos,
            state,
            nbt,
            settings,
            Some(rng),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn process_impl(
        &self,
        world: &dyn StructureWorld,
        template_pos: (i32, i32, i32),
        original_pos: (i32, i32, i32),
        original: &StructureBlockInfo,
        pos: &mut (i32, i32, i32),
        state: &mut u16,
        nbt: &mut Option<Tag>,
        settings: &StructurePlaceSettings,
        mut shared_rng: Option<&mut Rng>,
    ) -> bool {
        match self {
            Processor::BlockIgnore(ignored) => !ignored.contains(&block_of_state(*state)),
            Processor::BlockRot {
                integrity,
                rottable,
            } => {
                let rot_ok = match rottable {
                    Some(list) => list.contains(&block_of_state(original.state)),
                    None => true,
                };
                if !rot_ok {
                    return true;
                }
                // `BlockRotProcessor.processBlock` :
                // `(rottable && !(nextFloat() <= integrity)) ? null : info`.
                // Donc le bloc est **conservé** quand `nextFloat() <= integrity`
                // (intégrité 1.0 = tout garder, 0.0 = tout retirer).
                match shared_rng.as_deref_mut() {
                    Some(rng) => rng.next_float() <= *integrity,
                    None => settings.random_for(*pos).next_float() <= *integrity,
                }
            }
            Processor::Rule(rules) => {
                let mut rng = settings.random_for(*pos);
                let block = block_of_state(*state);
                for rule in rules {
                    let matches = block == rule.input_block
                        && (!rule.random || rng.next_float() < rule.probability);
                    if matches {
                        *state = default_state(rule.result);
                        break;
                    }
                }
                true
            }
            Processor::BlockAge { mossiness } => {
                let replaced = match shared_rng.as_deref_mut() {
                    Some(rng) => age_replacement(*state, *mossiness, rng),
                    None => {
                        let mut rng = settings.random_for(*pos);
                        age_replacement(*state, *mossiness, &mut rng)
                    }
                };
                if let Some(replacement) = replaced {
                    *state = replacement;
                }
                true
            }
            Processor::Protected(cannot_replace) => {
                let current = world.get_state(pos.0, pos.1, pos.2);
                !cannot_replace.contains(&block_of_state(current))
            }
            Processor::ProtectedTag(tag) => {
                let cannot_replace = processor_tag_blocks(tag);
                let current = world.get_state(pos.0, pos.1, pos.2);
                !cannot_replace.contains(&block_of_state(current))
            }
            Processor::LavaSubmerged => {
                let current = world.get_state(pos.0, pos.1, pos.2);
                if block_of_state(current) == super::super::blocks::BLOCK_LAVA
                    && !crate::world::gen::blocks::is_full_cube_block(block_of_state(*state))
                {
                    *state = default_state(super::super::blocks::BLOCK_LAVA);
                }
                true
            }
            Processor::CappedRule { .. } | Processor::CappedDelegate { .. } | Processor::Nop => true,
            Processor::BlackstoneReplace => {
                let source = block_of_state(*state);
                if let Some(target) = blackstone_replacement(source) {
                    *state = blackstone_state(*state, target);
                }
                true
            }
            Processor::JigsawReplacement => {
                let jigsaw = crate::minecraft_data::id_by_name("jigsaw").unwrap_or(u16::MAX);
                if block_of_state(*state) != jigsaw {
                    return true;
                }
                let Some(nbt) = original.nbt.as_ref() else {
                    // Bloc jigsaw sans NBT : conservé (Java log un warning).
                    return true;
                };
                let final_state = nbt.string("final_state").unwrap_or("minecraft:air");
                match parse_block_state_string(final_state) {
                    Some(new_state) => {
                        if block_of_state(new_state)
                            == crate::minecraft_data::id_by_name("structure_void")
                                .unwrap_or(u16::MAX)
                        {
                            // `JigsawReplacementProcessor` : structure void →
                            // bloc retiré (`null`).
                            return false;
                        }
                        *state = new_state;
                    }
                    // Java lève une exception si l'état est invalide : ici le
                    // bloc jigsaw est conservé (repli documenté).
                    None => {}
                }
                true
            }
            Processor::Gravity { kind, offset } => {
                let local_y = original.pos.1;
                let height = world.get_height(*kind, pos.0, pos.2) + *offset;
                *pos = (pos.0, height + local_y, pos.2);
                true
            }
            Processor::BlockRotTagged {
                integrity,
                rottable_tag,
            } => {
                let rot_ok = match rottable_tag {
                    Some(tag) => {
                        processor_tag_blocks(tag).contains(&block_of_state(original.state))
                    }
                    None => true,
                };
                if !rot_ok {
                    return true;
                }
                match shared_rng.as_deref_mut() {
                    Some(rng) => rng.next_float() <= *integrity,
                    None => settings.random_for(*pos).next_float() <= *integrity,
                }
            }
            Processor::JsonRule(rules) => {
                // `RuleProcessor.processBlock` : un RNG Legacy par bloc
                // (`Mth.getSeed(pos)`), consommé par les prédicats dans
                // l'ordre input → location → position (court-circuit).
                // Le prédicat de position reçoit `original_pos` (2e argument
                // de `placeInWorld`, centre du start), pas `template_pos`.
                let mut rng = settings.random_for(*pos);
                let world_state = world.get_state(pos.0, pos.1, pos.2);
                for rule in rules {
                    if rule_matches(
                        rule,
                        *state,
                        world_state,
                        original.pos,
                        *pos,
                        original_pos,
                        &mut rng,
                    ) {
                        *state = rule.output;
                        if let Some(table) = &rule.loot_table {
                            // `ProcessorRule.getOutputTag` → `AppendLoot.apply` :
                            // copie du NBT existant, `LootTable` (ResourceLocation
                            // complète), `LootTableSeed = randomsource.nextLong()`.
                            let seed = rng.next_long();
                            append_loot_nbt(nbt, table, seed);
                        }
                        break;
                    }
                }
                true
            }
        }
    }

    /// `StructureProcessor.finalizeProcessing` (seul `CappedProcessor` en a un).
    #[allow(clippy::too_many_arguments)]
    pub fn finalize(
        &self,
        world: &dyn StructureWorld,
        template_pos: (i32, i32, i32),
        original_pos: (i32, i32, i32),
        originals: &[StructureBlockInfo],
        processed: &mut [StructureBlockInfo],
        settings: &StructurePlaceSettings,
    ) {
        match self {
            Processor::CappedDelegate { limit, delegate } => {
                self.finalize_capped(
                    world,
                    template_pos,
                    original_pos,
                    originals,
                    processed,
                    settings,
                    limit,
                    Some(delegate.as_ref()),
                );
                return;
            }
            Processor::CappedRule {
                limit,
                input_block,
                result,
                loot_table,
            } => {
                self.finalize_capped_rule(
                    world,
                    template_pos,
                    processed,
                    *limit,
                    *input_block,
                    *result,
                    *loot_table,
                );
                return;
            }
            _ => return,
        }
    }

    /// Corps commun de `CappedProcessor.finalizeProcessing` : `delegate`
    /// optionnel (sinon les processeurs de la liste, comportement historique
    /// de [`Processor::CappedRule`]).
    #[allow(clippy::too_many_arguments)]
    fn finalize_capped(
        &self,
        world: &dyn StructureWorld,
        template_pos: (i32, i32, i32),
        original_pos: (i32, i32, i32),
        originals: &[StructureBlockInfo],
        processed: &mut [StructureBlockInfo],
        settings: &StructurePlaceSettings,
        limit: &IntProvider,
        delegate: Option<&Processor>,
    ) {
        if processed.is_empty() || originals.len() != processed.len() {
            return;
        }
        if limit_max_value(limit) == 0 {
            return;
        }
        // `RandomSource.create(level.getSeed()).forkPositional().at(pos)`.
        let mut rng =
            Rng::legacy_positional_at(world.seed(), template_pos.0, template_pos.1, template_pos.2);
        // `this.limit.sample(randomsource)` (RNG partagé avec le shuffle).
        let sampled = limit.sample(&mut rng);
        let n = sampled.min(processed.len() as i32);
        if n < 1 {
            return;
        }
        // `Util.toShuffledList(IntStream.range(0, size), rng)`.
        let mut indices: Vec<usize> = (0..processed.len()).collect();
        let mut i = indices.len();
        while i > 1 {
            let j = rng.next_int_bounded(i as i32) as usize;
            indices.swap(i - 1, j);
            i -= 1;
        }
        let mut changed = 0;
        for k in indices {
            if changed >= n {
                break;
            }
            let info = &processed[k];
            let mut pos = info.pos;
            let mut state = info.state;
            let mut nbt = info.nbt.clone();
            let mut keep = true;
            match delegate {
                // `CappedProcessor` fidèle : seul le `delegate` est appliqué.
                Some(delegate) => {
                    keep = delegate.process_with_nbt(
                        world,
                        template_pos,
                        original_pos,
                        &originals[k],
                        &mut pos,
                        &mut state,
                        &mut nbt,
                        settings,
                        None,
                    );
                }
                None => {}
            }
            if keep {
                if state != info.state {
                    processed[k].state = state;
                    changed += 1;
                }
                processed[k].nbt = nbt;
            }
        }
    }

    /// `CappedProcessor(RuleProcessor([BlockMatchTest(input) → result]))`
    /// (`OceanRuinPieces.WARM/COLD_SUSPICIOUS_BLOCK_PROCESSOR`) : applique
    /// **uniquement** la règle `input → result` à `limit` blocs tirés dans un
    /// ordre mélangé, au lieu de rejouer toute la chaîne de processeurs. Seuls
    /// les blocs dont l'état change comptent (comme `CappedProcessor`).
    /// `input_block`/`result` sont des ids de **bloc** ; l'état posé est
    /// `result.defaultBlockState()`.
    #[allow(clippy::too_many_arguments)]
    fn finalize_capped_rule(
        &self,
        world: &dyn StructureWorld,
        template_pos: (i32, i32, i32),
        processed: &mut [StructureBlockInfo],
        limit: i32,
        input_block: u16,
        result: u16,
        loot_table: Option<&'static str>,
    ) {
        if limit == 0 || processed.is_empty() {
            return;
        }
        let result_state = default_state(result);
        let mut rng =
            Rng::legacy_positional_at(world.seed(), template_pos.0, template_pos.1, template_pos.2);
        let mut indices: Vec<usize> = (0..processed.len()).collect();
        let mut i = indices.len();
        while i > 1 {
            let j = rng.next_int_bounded(i as i32) as usize;
            indices.swap(i - 1, j);
            i -= 1;
        }
        let mut changed = 0;
        for k in indices {
            if changed >= limit {
                break;
            }
            if block_of_state(processed[k].state) == input_block {
                processed[k].state = result_state;
                if let Some(table) = loot_table {
                    // `AppendLoot` (archyRuleProcessor) : le bloc suspect posé
                    // porte `LootTable` dans son block entity.
                    let resource = if table.contains(':') {
                        table.to_string()
                    } else {
                        format!("minecraft:{table}")
                    };
                    processed[k].nbt = Some(Tag::Compound(vec![(
                        "LootTable".to_string(),
                        Tag::String(resource),
                    )]));
                }
                changed += 1;
            }
        }
    }
}

/// `AppendLoot.apply(random, tag)` : copie le compound existant (ou en crée
/// un), écrit `LootTable` (identifiant complet `namespace:path`) et
/// `LootTableSeed = random.nextLong()`.
fn append_loot_nbt(nbt: &mut Option<Tag>, table: &str, seed: i64) {
    let full = if table.contains(':') {
        table.to_string()
    } else {
        format!("minecraft:{table}")
    };
    let entries = match nbt {
        Some(Tag::Compound(entries)) => entries,
        _ => {
            *nbt = Some(Tag::Compound(Vec::new()));
            match nbt {
                Some(Tag::Compound(entries)) => entries,
                _ => unreachable!(),
            }
        }
    };
    nbt_set(entries, "LootTable", Tag::String(full));
    nbt_set(entries, "LootTableSeed", Tag::Long(seed));
}

/// `ProcessorRule.test` : input → location → position (court-circuit, le RNG
/// est consommé par les prédicats aléatoires dans cet ordre).
#[allow(clippy::too_many_arguments)]
fn rule_matches(
    rule: &JsonRule,
    state: u16,
    world_state: u16,
    _original_pos: (i32, i32, i32),
    pos: (i32, i32, i32),
    structure_pos: (i32, i32, i32),
    rng: &mut Rng,
) -> bool {
    let input_ok = match &rule.input {
        RuleInput::RandomBlock { block, probability } => {
            block_of_state(state) == *block && rng.next_float() < *probability
        }
        RuleInput::RandomBlockState { state: s, probability } => {
            state == *s && rng.next_float() < *probability
        }
        RuleInput::Block { block } => block_of_state(state) == *block,
        RuleInput::BlockState { state: expected } => state == *expected,
        RuleInput::Tag { tag } => processor_tag_blocks(tag).contains(&block_of_state(state)),
        RuleInput::AlwaysTrue => true,
    };
    if !input_ok {
        return false;
    }
    let location_ok = match &rule.location {
        RuleLocation::AlwaysTrue => true,
        RuleLocation::Block { block } => block_of_state(world_state) == *block,
        RuleLocation::BlockState { state: expected } => world_state == *expected,
        RuleLocation::Tag { tag } => {
            processor_tag_blocks(tag).contains(&block_of_state(world_state))
        }
        RuleLocation::RandomBlock { block, probability } => {
            block_of_state(world_state) == *block && rng.next_float() < *probability
        }
        RuleLocation::RandomBlockState { state: s, probability } => {
            world_state == *s && rng.next_float() < *probability
        }
    };
    if !location_ok {
        return false;
    }
    match &rule.position {
        None => true,
        Some(pos_rule) => pos_rule.test(pos, structure_pos, rng),
    }
}

/// `IntProvider.getMaxValue()` (utilisé par `CappedProcessor` pour le
/// court-circuit `limit.getMaxValue() != 0`).
fn limit_max_value(limit: &IntProvider) -> i32 {
    match limit {
        IntProvider::Constant(v) => *v,
        IntProvider::Uniform { max, .. }
        | IntProvider::BiasedToBottom { max, .. }
        | IntProvider::VeryBiasedToBottom { max, .. }
        | IntProvider::Trapezoid { max, .. } => *max,
        IntProvider::WeightedList(entries) => entries
            .iter()
            .map(|(p, _)| limit_max_value(p))
            .max()
            .unwrap_or(0),
        IntProvider::Clamped { source, max, .. } => limit_max_value(source).min(*max),
        IntProvider::ClampedNormal { max, .. } => *max,
    }
}

/// `BlockAgeProcessor.processBlock` (résultat `None` = état conservé).
fn age_replacement(state: u16, mossiness: f32, rng: &mut Rng) -> Option<u16> {
    let block = block_of_state(state);
    let name = crate::minecraft_data::block_name(block);
    let id = |n: &str| crate::minecraft_data::id_by_name(n);
    let value_of = |name: &str| crate::world::block::property(state, name).map(|s| s.to_string());

    let stairs = name.ends_with("_stairs");
    let slabs = name.ends_with("_slab");
    let walls = name.ends_with("_wall");
    if !stairs
        && !slabs
        && !walls
        && block != crate::minecraft_data::id_by_name("stone_bricks").unwrap_or(u16::MAX)
        && block != crate::minecraft_data::id_by_name("stone").unwrap_or(u16::MAX)
        && block != crate::minecraft_data::id_by_name("chiseled_stone_bricks").unwrap_or(u16::MAX)
        && name != "obsidian"
    {
        return None;
    }
    if name == "obsidian" {
        return if rng.next_float() < 0.15 {
            id("crying_obsidian")
        } else {
            None
        };
    }
    if stairs {
        // `maybeReplaceStairs` : facing/half conservés.
        if rng.next_float() >= 0.5 {
            return None;
        }
        let facing = value_of("facing").unwrap_or_else(|| "north".to_string());
        let half = value_of("half").unwrap_or_else(|| "bottom".to_string());
        let mossy = rng.next_float() < mossiness;
        return if mossy {
            let replacement = if rng.next_int_bounded(2) == 0 {
                id("mossy_stone_brick_stairs")
            } else {
                id("mossy_stone_brick_slab")
            }?;
            if block_of_state(replacement) == id("mossy_stone_brick_slab").unwrap_or(u16::MAX) {
                Some(default_state(replacement))
            } else {
                state_with(replacement, &[("facing", &facing), ("half", &half)])
            }
        } else {
            let replacement = if rng.next_int_bounded(2) == 0 {
                id("stone_slab")
            } else {
                id("stone_brick_slab")
            }?;
            Some(default_state(replacement))
        };
    }
    if slabs {
        return if rng.next_float() < mossiness {
            id("mossy_stone_brick_slab").map(default_state)
        } else {
            None
        };
    }
    if walls {
        return if rng.next_float() < mossiness {
            id("mossy_stone_brick_wall").map(default_state)
        } else {
            None
        };
    }
    // Bloc plein en pierre/pierre taillée.
    // `BlockAgeProcessor.maybeReplaceFullStoneBlock` : les deux tableaux de
    // remplacement sont **construits avant** le tirage `nextFloat() < mossiness`
    // (`getRandomFacingStairs` consomme `nextInt(4)` + `nextInt(2)`), donc le
    // RNG avance de 4 tirages avant le choix. L'ancien code construisait les
    // escaliers paresseusement après le tirage, ce qui décalait tout le RNG
    // restant de la pièce (portails en ruine, forteresses).
    if rng.next_float() >= 0.5 {
        return None;
    }
    let non_mossy_stairs = random_facing_stairs("stone_brick_stairs", rng);
    let mossy_stairs = random_facing_stairs("mossy_stone_brick_stairs", rng);
    if rng.next_float() < mossiness {
        if rng.next_int_bounded(2) == 0 {
            id("mossy_stone_bricks").map(default_state)
        } else {
            mossy_stairs
        }
    } else if rng.next_int_bounded(2) == 0 {
        id("cracked_stone_bricks").map(default_state)
    } else {
        non_mossy_stairs
    }
}

/// `BlockAgeProcessor.getRandomFacingStairs`.
fn random_facing_stairs(name: &str, rng: &mut Rng) -> Option<u16> {
    let block = crate::minecraft_data::id_by_name(name)?;
    let facing = ["north", "east", "south", "west"][rng.next_int_bounded(4) as usize];
    let half = ["top", "bottom"][rng.next_int_bounded(2) as usize];
    state_with(block, &[("facing", facing), ("half", half)])
}

/// Processeurs prédéfinis (constantes Java).
pub fn block_ignore_structure_block() -> Processor {
    let structure_block = crate::minecraft_data::id_by_name("structure_block").unwrap_or(0);
    Processor::BlockIgnore(vec![structure_block])
}

pub fn block_ignore_structure_and_air() -> Processor {
    let structure_block = crate::minecraft_data::id_by_name("structure_block").unwrap_or(0);
    Processor::BlockIgnore(vec![crate::world::chunk::BLOCK_AIR, structure_block])
}

/// `Mth.getSeed` réexporté pour les pièces (positions de RNG).
pub fn seed_of(pos: (i32, i32, i32)) -> i64 {
    mth_get_seed(pos.0, pos.1, pos.2) as i64
}

/// Blocs dont le `BlockEntity` étend `RandomizableContainerBlockEntity`
/// 1.20.1 (consomment `LootTableSeed = random.nextLong()` dans
/// `StructureTemplate.placeInWorld`).
fn is_randomizable_container_state(state: u16) -> bool {
    let name = crate::minecraft_data::block_name(block_of_state(state));
    matches!(
        name,
        "chest" | "trapped_chest" | "barrel" | "dispenser" | "dropper" | "hopper"
    ) || name == "shulker_box"
        || name.ends_with("_shulker_box")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::{block_of_state, default_state, state_with};
    use crate::world::gen::rng::mth_get_seed;
    use serde_json::json;
    use std::collections::HashMap;

    struct TestWorld {
        states: HashMap<(i32, i32, i32), u16>,
        height: i32,
        spawns: Vec<super::super::StructureEntitySpawn>,
        block_entities: Vec<((i32, i32, i32), Tag)>,
        chest_loot: Vec<((i32, i32, i32), String, i64)>,
    }

    impl TestWorld {
        fn new() -> Self {
            Self {
                states: HashMap::new(),
                height: 64,
                spawns: Vec::new(),
                block_entities: Vec::new(),
                chest_loot: Vec::new(),
            }
        }
    }

    impl StructureWorld for TestWorld {
        fn get_state(&self, x: i32, y: i32, z: i32) -> u16 {
            *self.states.get(&(x, y, z)).unwrap_or(&0)
        }
        fn set_state(&mut self, x: i32, y: i32, z: i32, state: u16) {
            self.states.insert((x, y, z), state);
        }
        fn get_height(&self, _kind: HeightmapKind, _x: i32, _z: i32) -> i32 {
            self.height
        }
        fn min_y(&self) -> i32 {
            -64
        }
        fn max_y(&self) -> i32 {
            320
        }
        fn seed(&self) -> i64 {
            42
        }
        fn spawn_template_entity(&mut self, spawn: super::super::StructureEntitySpawn) {
            self.spawns.push(spawn);
        }
        fn set_block_entity(&mut self, x: i32, y: i32, z: i32, nbt: &Tag) {
            self.block_entities.push(((x, y, z), nbt.clone()));
        }
        fn set_chest_loot_with_seed(
            &mut self,
            x: i32,
            y: i32,
            z: i32,
            table: &str,
            seed: i64,
        ) {
            self.chest_loot.push(((x, y, z), table.to_string(), seed));
        }
    }

    fn id(name: &str) -> u16 {
        assert!(crate::minecraft_data::init(), "données requises");
        crate::minecraft_data::id_by_name(name).unwrap_or_else(|| panic!("bloc {name}"))
    }

    fn block_state(name: &str) -> u16 {
        default_state(id(name))
    }

    /// Les 6 `RuleTest` 1.20.1 sont parsés pour l'entrée et la localisation,
    /// et les 2 `PosRuleTest` (+ `always_true`).
    #[test]
    fn rule_tests_and_pos_rules_parse_all_vanilla_types() {
        let _ = id("stone");
        let cases = [
            (json!({"predicate_type": "minecraft:always_true"}), "always_true"),
            (
                json!({"predicate_type": "minecraft:block_match", "block": "minecraft:stone"}),
                "block",
            ),
            (
                json!({"predicate_type": "minecraft:blockstate_match", "block_state": {"Name": "minecraft:oak_log", "Properties": {"axis": "x"}}}),
                "blockstate",
            ),
            (
                json!({"predicate_type": "minecraft:tag_match", "tag": "minecraft:logs"}),
                "tag",
            ),
            (
                json!({"predicate_type": "minecraft:random_block_match", "block": "minecraft:stone", "probability": 0.25}),
                "random_block",
            ),
            (
                json!({"predicate_type": "minecraft:random_blockstate_match", "block_state": {"Name": "minecraft:oak_log", "Properties": {"axis": "x"}}, "probability": 0.5}),
                "random_blockstate",
            ),
        ];
        for (value, kind) in cases {
            let location = parse_rule_location(&value).expect(kind);
            match kind {
                "always_true" => assert!(matches!(location, RuleLocation::AlwaysTrue)),
                "block" => assert!(matches!(location, RuleLocation::Block { .. })),
                "blockstate" => assert!(matches!(location, RuleLocation::BlockState { .. })),
                "tag" => assert!(matches!(location, RuleLocation::Tag { .. })),
                "random_block" => assert!(matches!(location, RuleLocation::RandomBlock { .. })),
                _ => assert!(matches!(location, RuleLocation::RandomBlockState { .. })),
            }
            let rule = parse_json_rule(&json!({
                "input_predicate": value.clone(),
                "location_predicate": value.clone(),
                "output_state": {"Name": "minecraft:dirt"}
            }))
            .expect("règle");
            assert_eq!(rule.output, block_state("dirt"));
        }
        let linear = parse_pos_rule(&json!({
            "predicate_type": "minecraft:linear_pos",
            "min_chance": 0.1,
            "max_chance": 0.9,
            "min_dist": 2,
            "max_dist": 8
        }))
        .expect("linear_pos");
        assert!(matches!(linear, PosRule::Linear { min_dist: 2, max_dist: 8, .. }));
        let axis = parse_pos_rule(&json!({
            "predicate_type": "minecraft:axis_aligned_linear_pos",
            "axis": "x",
            "min_chance": 0.0,
            "max_chance": 0.05,
            "min_dist": 0,
            "max_dist": 100
        }))
        .expect("axis_aligned_linear_pos");
        assert!(matches!(
            axis,
            PosRule::AxisAlignedLinear { axis: 0, max_dist: 100, .. }
        ));
    }

    #[test]
    fn json_rule_input_and_location_evaluate_states_and_world() {
        let oak_log_x = state_with(id("oak_log"), &[("axis", "x")]).unwrap();
        let oak_log_y = block_state("oak_log");
        let stone = block_state("stone");
        let dirt = block_state("dirt");
        let air = 0u16;
        let settings = StructurePlaceSettings::default();
        let original = StructureBlockInfo {
            pos: (4, 64, 2),
            state: oak_log_x,
            nbt: None,
        };

        // `blockstate_match` compare l'état exact (propriétés comprises).
        let rule = parse_json_rule(&json!({
            "input_predicate": {
                "predicate_type": "minecraft:blockstate_match",
                "block_state": {"Name": "minecraft:oak_log", "Properties": {"axis": "x"}}
            },
            "location_predicate": {"predicate_type": "minecraft:always_true"},
            "output_state": {"Name": "minecraft:dirt"}
        }))
        .unwrap();
        let processor = Processor::JsonRule(vec![rule]);
        let mut world = TestWorld::new();
        let mut pos = original.pos;
        let mut state = oak_log_x;
        assert!(processor.process(
            &world, (0, 0, 0), (0, 0, 0), &original, &mut pos, &mut state, &settings
        ));
        assert_eq!(state, dirt, "blockstate_match exact");
        // Autre état (axe y) : ne matche pas.
        let original_y = StructureBlockInfo {
            pos: (4, 64, 2),
            state: oak_log_y,
            nbt: None,
        };
        let mut state_y = oak_log_y;
        assert!(processor.process(
            &world, (0, 0, 0), (0, 0, 0), &original_y, &mut pos, &mut state_y, &settings
        ));
        assert_eq!(state_y, oak_log_y, "état différent non remplacé");

        // `location_predicate` lit l'état du monde à la position traitée.
        let rule = parse_json_rule(&json!({
            "input_predicate": {"predicate_type": "minecraft:always_true"},
            "location_predicate": {"predicate_type": "minecraft:block_match", "block": "minecraft:stone"},
            "output_state": {"Name": "minecraft:dirt"}
        }))
        .unwrap();
        let processor = Processor::JsonRule(vec![rule]);
        world.states.insert((4, 64, 2), stone);
        let mut state = air;
        assert!(processor.process(
            &world, (0, 0, 0), (0, 0, 0), &original, &mut pos, &mut state, &settings
        ));
        assert_eq!(state, dirt, "location block_match vrai");
        world.states.insert((4, 64, 2), dirt);
        let mut state = air;
        assert!(processor.process(
            &world, (0, 0, 0), (0, 0, 0), &original, &mut pos, &mut state, &settings
        ));
        assert_eq!(state, air, "location block_match faux");

        // `location_predicate` `blockstate_match` exact.
        let rule = parse_json_rule(&json!({
            "input_predicate": {"predicate_type": "minecraft:always_true"},
            "location_predicate": {
                "predicate_type": "minecraft:blockstate_match",
                "block_state": {"Name": "minecraft:oak_log", "Properties": {"axis": "x"}}
            },
            "output_state": {"Name": "minecraft:dirt"}
        }))
        .unwrap();
        let processor = Processor::JsonRule(vec![rule]);
        world.states.insert((4, 64, 2), oak_log_x);
        let mut state = air;
        assert!(processor.process(
            &world, (0, 0, 0), (0, 0, 0), &original, &mut pos, &mut state, &settings
        ));
        assert_eq!(state, dirt);
        world.states.insert((4, 64, 2), oak_log_y);
        let mut state = air;
        assert!(processor.process(
            &world, (0, 0, 0), (0, 0, 0), &original, &mut pos, &mut state, &settings
        ));
        assert_eq!(state, air);
    }

    /// `RuleProcessor` crée `RandomSource.create(Mth.getSeed(processed.pos))`
    /// une fois par bloc ; les prédicats aléatoires le consomment dans l'ordre
    /// input → location → position, y compris d'une règle à la suivante.
    #[test]
    fn json_rule_rng_positional_and_short_circuit_order() {
        let stone = block_state("stone");
        let dirt = block_state("dirt");
        let diamond = block_state("diamond_block");
        let settings = StructurePlaceSettings::default();
        // Trouve une position où les deux premiers tirages diffèrent.
        let mut chosen = None;
        for x in 0..64i32 {
            let mut rng = Rng::legacy_seed(mth_get_seed(x, 64, 5) as i64);
            let f0 = rng.next_float();
            let f1 = rng.next_float();
            if f0 != f1 {
                chosen = Some((x, f0, f1));
                break;
            }
        }
        let (x, f0, f1) = chosen.expect("deux flottants distincts");
        let p2 = (f0 + f1) / 2.0;
        // Règle 1 : matche le bloc mais `nextFloat() < 0.0` est faux (consomme f0).
        // Règle 2 : `random_blockstate_match` avec probabilité p2 (consomme f1).
        let rules = vec![
            parse_json_rule(&json!({
                "input_predicate": {"predicate_type": "minecraft:random_block_match", "block": "minecraft:stone", "probability": 0.0},
                "location_predicate": {"predicate_type": "minecraft:always_true"},
                "output_state": {"Name": "minecraft:dirt"}
            }))
            .unwrap(),
            parse_json_rule(&json!({
                "input_predicate": {
                    "predicate_type": "minecraft:random_blockstate_match",
                    "block_state": {"Name": "minecraft:stone"},
                    "probability": p2
                },
                "location_predicate": {"predicate_type": "minecraft:always_true"},
                "output_state": {"Name": "minecraft:diamond_block"}
            }))
            .unwrap(),
        ];
        let processor = Processor::JsonRule(rules);
        let original = StructureBlockInfo {
            pos: (x, 64, 5),
            state: stone,
            nbt: None,
        };
        let mut world = TestWorld::new();
        let mut pos = original.pos;
        let mut state = stone;
        assert!(processor.process(
            &world, (0, 0, 0), (0, 0, 0), &original, &mut pos, &mut state, &settings
        ));
        let expected = if f1 < p2 { diamond } else { stone };
        assert_eq!(state, expected, "le 2e tirage est f1={f1} (p2={p2}, f0={f0})");
    }

    /// Le prédicat de position utilise `original_pos` (centre du start passé à
    /// `placeInWorld`), pas la position du template, comme `ProcessorRule`.
    #[test]
    fn json_rule_position_predicate_uses_original_pos() {
        let stone = block_state("stone");
        let dirt = block_state("dirt");
        let settings = StructurePlaceSettings::default();
        let rule = parse_json_rule(&json!({
            "input_predicate": {"predicate_type": "minecraft:block_match", "block": "minecraft:stone"},
            "location_predicate": {"predicate_type": "minecraft:always_true"},
            "position_predicate": {
                "predicate_type": "minecraft:axis_aligned_linear_pos",
                "axis": "y",
                "min_chance": 1.0,
                "max_chance": 0.0,
                "min_dist": 0,
                "max_dist": 10
            },
            "output_state": {"Name": "minecraft:dirt"}
        }))
        .unwrap();
        let processor = Processor::JsonRule(vec![rule]);
        let original = StructureBlockInfo {
            pos: (0, 64, 0),
            state: stone,
            nbt: None,
        };
        let world = TestWorld::new();
        // `original_pos` = position traitée : distance 0 → chance 1 → applique.
        let mut pos = (0, 64, 0);
        let mut state = stone;
        assert!(processor.process(
            &world, (0, 0, 0), (0, 64, 0), &original, &mut pos, &mut state, &settings
        ));
        assert_eq!(state, dirt, "distance 0 depuis original_pos");
        // `original_pos` loin : distance 64 → chance 0 → ne s'applique pas
        // (sauf tirage exactement nul, improbable ; on vérifie via le RNG).
        let mut rng = Rng::legacy_seed(mth_get_seed(0, 64, 0) as i64);
        let f = rng.next_float();
        let mut state = stone;
        assert!(processor.process(
            &world, (0, 0, 0), (0, 0, 0), &original, &mut pos, &mut state, &settings
        ));
        assert_eq!(state, if f <= 0.0 { dirt } else { stone });

        // `linear_pos` : distance de Manhattan `|dx|+|dy|+|dz|` depuis
        // `original_pos`.
        let rule = parse_json_rule(&json!({
            "input_predicate": {"predicate_type": "minecraft:block_match", "block": "minecraft:stone"},
            "location_predicate": {"predicate_type": "minecraft:always_true"},
            "position_predicate": {
                "predicate_type": "minecraft:linear_pos",
                "min_chance": 0.0,
                "max_chance": 1.0,
                "min_dist": 0,
                "max_dist": 8
            },
            "output_state": {"Name": "minecraft:dirt"}
        }))
        .unwrap();
        let processor = Processor::JsonRule(vec![rule]);
        let mut rng = Rng::legacy_seed(mth_get_seed(0, 64, 0) as i64);
        let f = rng.next_float();
        let mut state = stone;
        assert!(processor.process(
            &world, (0, 0, 0), (0, 60, 0), &original, &mut pos, &mut state, &settings
        ));
        assert_eq!(state, if f <= 0.5 { dirt } else { stone });
    }

    /// `block_entity_modifier` `append_loot` (trail ruins) : `RuleProcessor`
    /// Java appelle `AppendLoot.apply(random, nbt)` après le match, avec le
    /// `RandomSource` positionnel du bloc (`LootTableSeed = nextLong()`).
    #[test]
    fn json_rule_append_loot_ecrit_table_et_graine_dans_le_nbt() {
        let sand = block_state("sand");
        let suspicious = block_state("suspicious_sand");
        let rule = parse_json_rule(&json!({
            "input_predicate": {"predicate_type": "minecraft:block_match", "block": "minecraft:sand"},
            "location_predicate": {"predicate_type": "minecraft:always_true"},
            "output_state": {"Name": "minecraft:suspicious_sand"},
            "block_entity_modifier": {
                "type": "minecraft:append_loot",
                "loot_table": "minecraft:archaeology/trail_ruins_common"
            }
        }))
        .unwrap();
        assert_eq!(
            rule.loot_table.as_deref(),
            Some("minecraft:archaeology/trail_ruins_common")
        );
        let template = StructureTemplate {
            size: (1, 1, 1),
            palettes: vec![vec![StructureBlockInfo {
                pos: (0, 0, 0),
                state: sand,
                nbt: None,
            }]],
            entities: Vec::new(),
        };
        let settings = StructurePlaceSettings::default()
            .add_processor(Processor::JsonRule(vec![rule]));
        let mut world = TestWorld::new();
        let mut rng = Rng::legacy_seed(7);
        assert!(template.place_in_world(
            &mut world,
            (4, 64, 8),
            (0, 0, 0),
            &settings,
            &mut rng,
        ));
        assert_eq!(world.get_state(4, 64, 8), suspicious);
        let ((x, y, z), nbt) = world
            .block_entities
            .first()
            .expect("NBT append_loot transmis au monde");
        assert_eq!((*x, *y, *z), (4, 64, 8));
        assert_eq!(
            nbt.string("LootTable"),
            Some("minecraft:archaeology/trail_ruins_common")
        );
        // Graine = premier `nextLong()` du RNG positionnel `Mth.getSeed(pos)`.
        let expected = Rng::legacy_seed(mth_get_seed(4, 64, 8) as i64).next_long();
        assert_eq!(
            nbt.get("LootTableSeed"),
            Some(&Tag::Long(expected)),
            "LootTableSeed doit être le nextLong du RNG positionnel"
        );

        // Le NBT existant est conservé (copie) et la table sans namespace est
        // préfixée `minecraft:`.
        let with_nbt = StructureBlockInfo {
            pos: (0, 0, 0),
            state: sand,
            nbt: Some(Tag::Compound(vec![(
                "CustomName".to_string(),
                Tag::String("relique".to_string()),
            )])),
        };
        let rule = parse_json_rule(&json!({
            "input_predicate": {"predicate_type": "minecraft:always_true"},
            "location_predicate": {"predicate_type": "minecraft:always_true"},
            "output_state": {"Name": "minecraft:suspicious_sand"},
            "block_entity_modifier": {
                "type": "minecraft:append_loot",
                "loot_table": "archaeology/suspicious_sand"
            }
        }))
        .unwrap();
        let processor = Processor::JsonRule(vec![rule]);
        let mut pos = (0, 64, 0);
        let mut state = sand;
        let mut out_nbt = with_nbt.nbt.clone();
        let settings = StructurePlaceSettings::default();
        assert!(processor.process_with_nbt(
            &world,
            (0, 0, 0),
            (0, 0, 0),
            &with_nbt,
            &mut pos,
            &mut state,
            &mut out_nbt,
            &settings,
            None,
        ));
        let out = out_nbt.as_ref().expect("compound");
        assert_eq!(out.string("CustomName"), Some("relique"));
        assert_eq!(out.string("LootTable"), Some("minecraft:archaeology/suspicious_sand"));
        assert!(matches!(out.get("LootTableSeed"), Some(Tag::Long(_))));
    }

    /// Les 11 `StructureProcessorType` 1.20.1 sont reconnus ; un type inconnu
    /// est signalé dans le diagnostic `unsupported` (jamais ignoré).
    #[test]
    fn processor_parser_covers_all_vanilla_types_and_unknown() {
        let _ = id("stone");
        let mut unsupported = Vec::new();
        let parse = |json: serde_json::Value, unsupported: &mut Vec<String>| {
            parse_processor(&json, unsupported).expect("parse processeur")
        };
        assert!(matches!(
            parse(json!({"processor_type": "minecraft:block_ignore", "blocks": [{"Name": "minecraft:air"}, "minecraft:structure_block"]}), &mut unsupported).unwrap(),
            Processor::BlockIgnore(ref v) if v.len() == 2
        ));
        assert!(matches!(
            parse(json!({"processor_type": "minecraft:block_rot", "integrity": 0.5, "rottable_blocks": "#minecraft:logs"}), &mut unsupported).unwrap(),
            Processor::BlockRotTagged { integrity, rottable_tag: Some(_) } if (integrity - 0.5).abs() < 1e-6
        ));
        assert!(matches!(
            parse(json!({"processor_type": "minecraft:rule", "rules": []}), &mut unsupported).unwrap(),
            Processor::JsonRule(_)
        ));
        assert!(matches!(
            parse(json!({"processor_type": "minecraft:protected_blocks", "value": "#minecraft:features_cannot_replace"}), &mut unsupported).unwrap(),
            Processor::ProtectedTag(_)
        ));
        assert!(matches!(
            parse(json!({"processor_type": "minecraft:block_age", "mossiness": 0.7}), &mut unsupported).unwrap(),
            Processor::BlockAge { mossiness } if (mossiness - 0.7).abs() < 1e-6
        ));
        assert!(matches!(
            parse(json!({"processor_type": "minecraft:gravity", "heightmap": "WORLD_SURFACE_WG", "offset": -1}), &mut unsupported).unwrap(),
            Processor::Gravity { kind: HeightmapKind::WorldSurfaceWg, offset: -1 }
        ));
        assert!(matches!(
            parse(json!({"processor_type": "minecraft:jigsaw_replacement"}), &mut unsupported).unwrap(),
            Processor::JigsawReplacement
        ));
        assert!(matches!(
            parse(json!({"processor_type": "minecraft:blackstone_replace"}), &mut unsupported).unwrap(),
            Processor::BlackstoneReplace
        ));
        assert!(matches!(
            parse(json!({"processor_type": "minecraft:lava_submerged_block"}), &mut unsupported).unwrap(),
            Processor::LavaSubmerged
        ));
        assert!(matches!(
            parse(json!({"processor_type": "minecraft:nop"}), &mut unsupported).unwrap(),
            Processor::Nop
        ));
        let capped = parse(
            json!({
                "processor_type": "minecraft:capped",
                "limit": 5,
                "delegate": {
                    "processor_type": "minecraft:rule",
                    "rules": [{
                        "input_predicate": {"predicate_type": "minecraft:block_match", "block": "minecraft:stone"},
                        "location_predicate": {"predicate_type": "minecraft:always_true"},
                        "output_state": {"Name": "minecraft:dirt"}
                    }]
                }
            }),
            &mut unsupported,
        )
        .unwrap();
        match capped {
            Processor::CappedDelegate { limit, delegate } => {
                assert!(matches!(limit, IntProvider::Constant(5)));
                assert!(matches!(*delegate, Processor::JsonRule(_)));
            }
            _ => panic!("capped"),
        }
        assert!(unsupported.is_empty());
        assert!(parse(
            json!({"processor_type": "minecraft:does_not_exist"}),
            &mut unsupported
        )
        .is_none());
        assert_eq!(unsupported, vec!["processor:minecraft:does_not_exist".to_string()]);
    }

    /// Entités de template : lecture de `entities` (`pos`/`blockPos`/`nbt`),
    /// aller-retour `save`/`load`, puis `placeInWorld` → `placeEntities`
    /// (position exacte `transform_vec3` + translation, `Rotation` via
    /// `Entity.rotate`, `Pos` réécrit, `UUID` retiré, filtre `boundingBox`,
    /// `ignore_entities`).
    #[test]
    fn template_entities_placement_rotation_et_roundtrip() {
        assert!(crate::minecraft_data::init(), "données requises");
        let entity_nbt = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:villager".to_string())),
            (
                "UUID".to_string(),
                Tag::IntArray(vec![1, 2, 3, 4]),
            ),
            (
                "Rotation".to_string(),
                Tag::List(vec![Tag::Float(90.0), Tag::Float(0.0)]),
            ),
            (
                "VillagerData".to_string(),
                Tag::Compound(vec![
                    (
                        "type".to_string(),
                        Tag::String("minecraft:desert".to_string()),
                    ),
                    (
                        "profession".to_string(),
                        Tag::String("minecraft:nitwit".to_string()),
                    ),
                    ("level".to_string(), Tag::Int(1)),
                ]),
            ),
        ]);
        let template = StructureTemplate {
            size: (4, 3, 4),
            palettes: vec![vec![StructureBlockInfo {
                pos: (0, 0, 0),
                state: block_state("stone"),
                nbt: None,
            }]],
            entities: vec![StructureEntityInfo {
                pos: (0.25, 1.0, 0.75),
                block_pos: (0, 1, 0),
                nbt: entity_nbt.clone(),
            }],
        };
        // `save` + `load` conservent `entities`.
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("village_test.nbt");
        template.save(&path, "test").expect("save template");
        let loaded = StructureTemplate::load(&path).expect("load template");
        assert_eq!(loaded.entities.len(), 1);
        assert_eq!(loaded.entities[0], template.entities[0]);

        // Rotation CLOCKWISE_90 autour du pivot (3, 0, 5), translation (10,20,30).
        let settings = StructurePlaceSettings::default()
            .set_rotation(Rotation::Clockwise90)
            .set_rotation_pivot((3, 0, 5));
        let mut world = TestWorld::new();
        let mut rng = Rng::legacy_seed(0);
        assert!(template.place_in_world(
            &mut world,
            (10, 20, 30),
            (10, 20, 30),
            &settings,
            &mut rng,
        ));
        assert_eq!(world.spawns.len(), 1, "une entité posée");
        let spawn = &world.spawns[0];
        assert_eq!(spawn.id, "villager");
        assert_eq!(spawn.pos, (18.25, 21.0, 32.25));
        assert!((spawn.yaw - 180.0).abs() < 1e-5, "yaw {}", spawn.yaw);
        assert_eq!(spawn.pitch, 0.0);
        assert_eq!(
            spawn.nbt.get("Pos").and_then(Tag::as_list).map(|l| l.len()),
            Some(3),
            "Pos NBT réécrit"
        );
        assert!(spawn.nbt.get("UUID").is_none(), "UUID retiré comme Vanilla");
        assert_eq!(
            spawn.nbt.get("Rotation").and_then(Tag::as_list),
            Some(
                &[
                    Tag::Float(180.0),
                    Tag::Float(0.0)
                ][..]
            )
        );
        assert_eq!(
            spawn
                .nbt
                .get("VillagerData")
                .and_then(|v| v.string("type")),
            Some("minecraft:desert")
        );
        // `Pos` = position finale exacte.
        let pos_nbt: Vec<f64> = spawn
            .nbt
            .get("Pos")
            .and_then(Tag::as_list)
            .unwrap()
            .iter()
            .map(|t| match t {
                Tag::Double(v) => *v,
                _ => panic!("double attendu"),
            })
            .collect();
        assert_eq!(pos_nbt, vec![18.25, 21.0, 32.25]);

        // Filtre `boundingBox` de `placeEntities` sur `blockPos` transformé :
        // (18, 21, 32) est hors d'une boîte 1×1×1 en (0,0,0).
        let mut filtered = TestWorld::new();
        let mut settings_filtered = settings.clone();
        settings_filtered.bounding_box = Some(BoundingBox::new(0, 0, 0, 1, 1, 1));
        assert!(template.place_in_world(
            &mut filtered,
            (10, 20, 30),
            (10, 20, 30),
            &settings_filtered,
            &mut rng,
        ));
        assert!(filtered.spawns.is_empty(), "entité filtrée hors zone");
        // Même chose en ignorant entièrement les entités.
        let mut ignored = TestWorld::new();
        let mut settings_ignore = settings.clone();
        settings_ignore.ignore_entities = true;
        assert!(template.place_in_world(
            &mut ignored,
            (10, 20, 30),
            (10, 20, 30),
            &settings_ignore,
            &mut rng,
        ));
        assert!(ignored.spawns.is_empty());
    }

    /// `StructureTemplate.fillFromWorld` + `fillEntityList` : capture des
    /// entités dans la boîte `[start, start+size)` (coordonnées relatives
    /// exactes, `blockPos` plancher, NBT cloné), `include_entities = false`
    /// vide la liste, et `StructurePlaceSettings.finalize_entities` est
    /// transmis à `StructureEntitySpawn.finalize_spawn`.
    #[test]
    fn fill_from_world_capture_entites_et_finalize_spawn() {
        assert!(crate::minecraft_data::init(), "données requises");
        let stone = block_state("stone");
        let mut world = crate::world::world::World::with_seed(11);
        world.get_or_create_chunk(0, 0);
        world.set_state_world(10, 64, 10, stone);
        let inside_nbt = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:sheep".to_string())),
            ("Color".to_string(), Tag::Byte(14)),
        ]);
        let outside_nbt = Tag::Compound(vec![(
            "id".to_string(),
            Tag::String("minecraft:pig".to_string()),
        )]);
        let captures = vec![
            super::StructureEntityCapture {
                pos: (11.5, 65.2, 12.25),
                nbt: inside_nbt.clone(),
            },
            super::StructureEntityCapture {
                pos: (13.0, 65.0, 11.0),
                nbt: outside_nbt.clone(),
            },
        ];
        let template = StructureTemplate::from_world_with_entities(
            &world,
            (10, 64, 10),
            (3, 3, 3),
            true,
            0,
            &captures,
        );
        assert_eq!(template.size, (3, 3, 3));
        assert_eq!(template.entities.len(), 1, "seule l'entité dans l'AABB");
        let rel = template.entities[0].pos;
        assert!((rel.0 - 1.5).abs() < 1e-9);
        assert!((rel.1 - 1.2).abs() < 1e-9);
        assert!((rel.2 - 2.25).abs() < 1e-9);
        assert_eq!(template.entities[0].block_pos, (1, 1, 2));
        assert_eq!(template.entities[0].nbt, inside_nbt);
        // `include_entities = false` ignore la liste.
        let no_entities = StructureTemplate::from_world_with_entities(
            &world,
            (10, 64, 10),
            (3, 3, 3),
            false,
            0,
            &captures,
        );
        assert!(no_entities.entities.is_empty());
        // `from_world` historique reste vide (aucune entité fournie).
        let legacy =
            StructureTemplate::from_world(&world, (10, 64, 10), (3, 3, 3), true, 0);
        assert!(legacy.entities.is_empty());

        // `PlaceInWorld` → `placeEntities` : `finalize_spawn` suit
        // `settings.finalize_entities`.
        let mut full = template.clone();
        full.size = (4, 3, 4);
        full.palettes = vec![vec![StructureBlockInfo {
            pos: (0, 0, 0),
            state: stone,
            nbt: None,
        }]];
        full.entities = vec![StructureEntityInfo {
            pos: (0.25, 1.0, 0.75),
            block_pos: (0, 1, 0),
            nbt: inside_nbt,
        }];
        let mut test_world = TestWorld::new();
        let mut rng = Rng::legacy_seed(5);
        let settings_finalize = StructurePlaceSettings::default()
            .set_finalize_entities(true);
        assert!(full.place_in_world(
            &mut test_world,
            (10, 20, 30),
            (10, 20, 30),
            &settings_finalize,
            &mut rng,
        ));
        assert_eq!(test_world.spawns.len(), 1);
        assert!(test_world.spawns[0].finalize_spawn);
        let mut test_world_plain = TestWorld::new();
        assert!(full.place_in_world(
            &mut test_world_plain,
            (10, 20, 30),
            (10, 20, 30),
            &StructurePlaceSettings::default(),
            &mut rng,
        ));
        assert!(!test_world_plain.spawns[0].finalize_spawn);

        // Aller-retour NBT de structure : `entities` conservé.
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("capture.nbt");
        full.save(&path, "test").expect("save");
        let loaded = StructureTemplate::load(&path).expect("load");
        assert_eq!(loaded.entities, full.entities);
    }

    /// `CappedProcessor` accepte un `IntProvider` (ici uniforme) et applique le
    /// délégué au plus `limit` blocs, en tirant le limit et le mélange depuis
    /// le RNG positionnel `level.seed` / `template_pos`.
    #[test]
    fn capped_delegate_samples_limit_provider() {
        let stone = block_state("stone");
        let dirt = block_state("dirt");
        let palette: Vec<StructureBlockInfo> = (0..16)
            .map(|i| StructureBlockInfo {
                pos: (i, 0, 0),
                state: stone,
                nbt: None,
            })
            .collect();
        let template = StructureTemplate {
            size: (16, 1, 1),
            palettes: vec![palette],
            entities: Vec::new(),
        };
        let mut unsupported = Vec::new();
        let processor = parse_processor(
            &json!({
                "processor_type": "minecraft:capped",
                "limit": {"type": "minecraft:uniform", "min_inclusive": 2, "max_inclusive": 4},
                "delegate": {
                    "processor_type": "minecraft:rule",
                    "rules": [{
                        "input_predicate": {"predicate_type": "minecraft:block_match", "block": "minecraft:stone"},
                        "location_predicate": {"predicate_type": "minecraft:always_true"},
                        "output_state": {"Name": "minecraft:dirt"}
                    }]
                }
            }),
            &mut unsupported,
        )
        .unwrap()
        .unwrap();
        let settings = StructurePlaceSettings::default().add_processor(processor);
        let mut world = TestWorld::new();
        let mut rng = Rng::legacy_seed(0);
        assert!(template.place_in_world(&mut world, (0, 0, 0), (0, 0, 0), &settings, &mut rng));
        let replaced = (0..16).filter(|i| world.get_state(*i, 0, 0) == dirt).count();
        assert!(
            (2..=4).contains(&replaced),
            "limit uniforme 2..=4 : {replaced} blocs remplacés"
        );
        // L'état source reste cohérent.
        for i in 0..16 {
            let state = world.get_state(i, 0, 0);
            assert!(state == stone || state == dirt);
            assert_eq!(block_of_state(state), block_of_state(if state == dirt { dirt } else { stone }));
        }
    }

    /// `StructureTemplate.placeInWorld` + `updateShapeAtEdge` /
    /// `Block.updateFromNeighbourShapes` (1.20.1) : une barrière posée au bord
    /// du template se connecte au bloc existant hors forme ; une torche sans
    /// support est retirée ; `knownShape = true` (jigsaw) saute ces passes.
    #[test]
    fn template_place_updates_shapes_unless_known_shape() {
        let stone = block_state("stone");
        let fence = block_state("oak_fence");
        let torch = block_state("torch");
        let template = StructureTemplate {
            size: (2, 1, 1),
            palettes: vec![vec![
                StructureBlockInfo {
                    pos: (0, 0, 0),
                    state: stone,
                    nbt: None,
                },
                StructureBlockInfo {
                    pos: (1, 0, 0),
                    state: fence,
                    nbt: None,
                },
            ]],
            entities: Vec::new(),
        };
        let mut world = TestWorld::new();
        // Bloc existant à l'est du template (hors forme).
        world.states.insert((2, 0, 0), stone);
        let settings = StructurePlaceSettings::default();
        let mut rng = Rng::legacy_seed(1);
        assert!(template.place_in_world(&mut world, (0, 0, 0), (0, 0, 0), &settings, &mut rng));
        let placed_fence = world.get_state(1, 0, 0);
        assert_eq!(crate::world::block::property(placed_fence, "west"), Some("true"));
        assert_eq!(crate::world::block::property(placed_fence, "east"), Some("true"));

        // Même template avec `knownShape = true` : aucun updateShape.
        let mut world2 = TestWorld::new();
        world2.states.insert((2, 0, 0), stone);
        let settings_known = StructurePlaceSettings::default().set_known_shape(true);
        let mut rng2 = Rng::legacy_seed(1);
        assert!(template.place_in_world(
            &mut world2,
            (0, 0, 0),
            (0, 0, 0),
            &settings_known,
            &mut rng2
        ));
        let f2 = world2.get_state(1, 0, 0);
        assert_eq!(crate::world::block::property(f2, "west"), Some("false"));
        assert_eq!(crate::world::block::property(f2, "east"), Some("false"));

        // Torche sans support : retirée par updateShapeAtEdge.
        let torch_template = StructureTemplate {
            size: (1, 1, 1),
            palettes: vec![vec![StructureBlockInfo {
                pos: (0, 0, 0),
                state: torch,
                nbt: None,
            }]],
            entities: Vec::new(),
        };
        let mut world3 = TestWorld::new();
        let mut rng3 = Rng::legacy_seed(1);
        assert!(torch_template.place_in_world(
            &mut world3,
            (5, 20, 5),
            (5, 20, 5),
            &settings,
            &mut rng3
        ));
        assert_eq!(world3.get_state(5, 20, 5), 0, "torche sans support retirée");

        // Bloc avec NBT de conteneur aléatoire : `LootTableSeed = nextLong()`
        // est consommé sur le RNG de `placeInWorld` (même en `knownShape`).
        let chest = block_state("chest");
        let chest_nbt = Tag::Compound(vec![(
            "LootTable".to_string(),
            Tag::String("minecraft:chests/ruined_portal".to_string()),
        )]);
        let chest_template = StructureTemplate {
            size: (1, 1, 1),
            palettes: vec![vec![StructureBlockInfo {
                pos: (0, 0, 0),
                state: chest,
                nbt: Some(chest_nbt),
            }]],
            entities: Vec::new(),
        };
        let mut w = TestWorld::new();
        let mut rng_a = Rng::legacy_seed(99);
        let mut rng_b = Rng::legacy_seed(99);
        let expected_seed = rng_b.next_long();
        assert!(chest_template.place_in_world(&mut w, (0, 0, 0), (0, 0, 0), &settings, &mut rng_a));
        assert_eq!(rng_a.next_long(), rng_b.next_long());
        // La graine tirée est écrite dans le NBT (`LootTableSeed`) et
        // transmise au coffre en attente.
        let (_, nbt) = w.block_entities.last().expect("NBT de coffre transmis");
        assert_eq!(nbt.long("LootTableSeed"), Some(expected_seed));
        assert!(nbt.string("LootTable").is_some());
        assert_eq!(
            w.chest_loot.last().map(|(_, t, s)| (t.as_str(), *s)),
            Some(("minecraft:chests/ruined_portal", expected_seed))
        );
    }

    /// NBT des block entities de templates (`StructureBlockInfo.nbt`) :
    /// matérialisation via `BlockEntity.load` dans le registre moteur —
    /// panneau (`front_text`/`back_text`), générateur
    /// (`SpawnData`/`SpawnPotentials`), coffre piégé (`LootTable`/`Items`),
    /// fourneau (`Items`/`BurnTime`/`CookTime`), crâne (`SkullOwner`),
    /// alambic (`container::brewing`). L'`id` est déduit de l'état de bloc
    /// comme Java ; un bloc de commande hors `BlockEntity` est ignoré sans
    /// panic au worldgen (matérialisé par `StructureState::load_structure`).
    #[test]
    fn pending_block_entities_materialize_template_nbt() {
        use crate::world::block_entity::{self, BlockEntity};
        assert!(crate::minecraft_data::init());
        let _guard = block_entity::test_lock();
        block_entity::clear_registry();
        clear_pending_block_entities();

        let sign_state =
            default_state(crate::minecraft_data::id_by_name("oak_sign").unwrap());
        let sign_nbt = Tag::Compound(vec![
            (
                "front_text".to_string(),
                Tag::Compound(vec![
                    (
                        "messages".to_string(),
                        Tag::List(vec![
                            Tag::String("{\"text\":\"Bonjour\"}".to_string()),
                            Tag::String("{\"text\":\"monde\"}".to_string()),
                            Tag::String("{\"text\":\"\"}".to_string()),
                            Tag::String("{\"text\":\"\"}".to_string()),
                        ]),
                    ),
                    ("color".to_string(), Tag::String("red".to_string())),
                    ("has_glowing_text".to_string(), Tag::Byte(1)),
                ]),
            ),
            (
                "back_text".to_string(),
                Tag::Compound(vec![
                    (
                        "messages".to_string(),
                        Tag::List(vec![Tag::String(
                            "{\"text\":\"arrière\"}".to_string(),
                        )]),
                    ),
                    ("color".to_string(), Tag::String("blue".to_string())),
                ]),
            ),
            ("is_waxed".to_string(), Tag::Byte(1)),
        ]);
        assert!(materialize_pending_block_entity(
            (10, 70, -3),
            &sign_nbt,
            sign_state
        ));
        match block_entity::get((10, 70, -3)) {
            Some(BlockEntity::Sign(s)) => {
                assert_eq!(s.front[0], "Bonjour");
                assert_eq!(s.front[1], "monde");
                assert_eq!(s.front_color, "red");
                assert!(s.front_glowing);
                assert_eq!(s.back[0], "arrière");
                assert_eq!(s.back_color, "blue");
                assert!(s.waxed);
                assert!(!s.hanging);
            }
            other => panic!("panneau attendu, obtenu {other:?}"),
        }

        let spawner_state =
            default_state(crate::minecraft_data::id_by_name("spawner").unwrap());
        let spawner_nbt = Tag::Compound(vec![
            ("Delay".to_string(), Tag::Short(42)),
            ("MinSpawnDelay".to_string(), Tag::Short(100)),
            (
                "SpawnData".to_string(),
                Tag::Compound(vec![(
                    "entity".to_string(),
                    Tag::Compound(vec![(
                        "id".to_string(),
                        Tag::String("minecraft:zombie".into()),
                    )]),
                )]),
            ),
            (
                "SpawnPotentials".to_string(),
                Tag::List(vec![Tag::Compound(vec![
                    ("weight".to_string(), Tag::Int(3)),
                    (
                        "data".to_string(),
                        Tag::Compound(vec![(
                            "entity".to_string(),
                            Tag::Compound(vec![(
                                "id".to_string(),
                                Tag::String("minecraft:skeleton".into()),
                            )]),
                        )]),
                    ),
                ])]),
            ),
        ]);
        assert!(materialize_pending_block_entity(
            (1, 2, 3),
            &spawner_nbt,
            spawner_state
        ));
        match block_entity::get((1, 2, 3)) {
            Some(BlockEntity::Spawner(s)) => {
                assert_eq!(s.spawn_delay, 42);
                assert_eq!(s.min_spawn_delay, 100);
                assert_eq!(
                    s.entity,
                    Some(crate::entity::registry::MobKind::Zombie)
                );
                assert_eq!(s.potentials.len(), 1);
                assert_eq!(s.potentials[0].weight, 3);
                assert_eq!(
                    s.potentials[0].entity,
                    Some(crate::entity::registry::MobKind::Skeleton)
                );
            }
            other => panic!("générateur attendu, obtenu {other:?}"),
        }

        let chest_state =
            default_state(crate::minecraft_data::id_by_name("trapped_chest").unwrap());
        let chest_nbt = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:trapped_chest".into()),
            ),
            (
                "LootTable".to_string(),
                Tag::String("minecraft:chests/ruined_portal".into()),
            ),
            (
                "Items".to_string(),
                Tag::List(vec![Tag::Compound(vec![
                    ("Slot".to_string(), Tag::Byte(0)),
                    ("id".to_string(), Tag::String("minecraft:diamond".into())),
                    ("Count".to_string(), Tag::Byte(2)),
                ])]),
            ),
        ]);
        assert!(materialize_pending_block_entity(
            (4, 5, 6),
            &chest_nbt,
            chest_state
        ));
        match block_entity::get((4, 5, 6)) {
            Some(BlockEntity::Chest(c)) => {
                let table =
                    crate::minecraft_data::loot::index_of("chests/ruined_portal").unwrap();
                assert_eq!(c.loot_table, Some(table));
                assert_eq!(c.slots[0].count, 2);
            }
            other => panic!("coffre attendu, obtenu {other:?}"),
        }

        let furnace_state =
            default_state(crate::minecraft_data::id_by_name("furnace").unwrap());
        let furnace_nbt = Tag::Compound(vec![
            ("BurnTime".to_string(), Tag::Short(200)),
            ("CookTime".to_string(), Tag::Short(55)),
            ("CookTimeTotal".to_string(), Tag::Short(200)),
            (
                "Items".to_string(),
                Tag::List(vec![Tag::Compound(vec![
                    ("Slot".to_string(), Tag::Byte(0)),
                    ("id".to_string(), Tag::String("minecraft:raw_iron".into())),
                    ("Count".to_string(), Tag::Byte(4)),
                ])]),
            ),
        ]);
        assert!(materialize_pending_block_entity(
            (7, 8, 9),
            &furnace_nbt,
            furnace_state
        ));
        match block_entity::get((7, 8, 9)) {
            Some(BlockEntity::Furnace(f)) => {
                assert_eq!(f.lit_time, 200);
                assert_eq!(f.cooking_progress, 55);
                assert_eq!(f.cooking_total_time, 200);
                assert_eq!(f.slots[0].count, 4);
            }
            other => panic!("fourneau attendu, obtenu {other:?}"),
        }

        let skull_state =
            default_state(crate::minecraft_data::id_by_name("skeleton_skull").unwrap());
        let skull_nbt = Tag::Compound(vec![
            (
                "SkullOwner".to_string(),
                Tag::Compound(vec![(
                    "Name".to_string(),
                    Tag::String("Steve".into()),
                )]),
            ),
            (
                "note_block_sound".to_string(),
                Tag::String("minecraft:entity.piglin.ambient".into()),
            ),
        ]);
        assert!(materialize_pending_block_entity(
            (11, 12, 13),
            &skull_nbt,
            skull_state
        ));
        match block_entity::get((11, 12, 13)) {
            Some(BlockEntity::Skull(s)) => {
                assert!(s.owner.is_some());
                assert_eq!(
                    s.note_block_sound.as_deref(),
                    Some("minecraft:entity.piglin.ambient")
                );
            }
            other => panic!("crâne attendu, obtenu {other:?}"),
        }

        // Alambic hors registre `BlockEntity` : matérialisé dans
        // `container::brewing` (compound vide → `BrewingState::new()`).
        let brewing =
            default_state(crate::minecraft_data::id_by_name("brewing_stand").unwrap());
        let brew_pos = (14, 15, 16);
        crate::container::brewing::clear_state(brew_pos);
        assert!(materialize_pending_block_entity(
            brew_pos,
            &Tag::Compound(Vec::new()),
            brewing
        ));
        assert_eq!(
            crate::container::brewing::state_at(brew_pos),
            Some(crate::container::brewing::BrewingState::new())
        );
        crate::container::brewing::clear_state(brew_pos);
        block_entity::clear_registry();
        clear_pending_block_entities();
    }

    /// La vue `ChunkStructureWorld` convertit la position worldgen en y local
    /// moteur (`y - min_y`) et met le NBT en attente pour l'insertion du chunk.
    #[test]
    fn chunk_structure_world_queues_template_block_entity_nbt() {
        use super::super::super::dimension::Dimension;
        assert!(crate::minecraft_data::init());
        clear_pending_block_entities();
        let seed = 987_654_i64;
        let gen = crate::world::gen::chunk_gen::OverworldGenerator::load(seed)
            .expect("générateur Overworld");
        let mut chunk = crate::world::chunk::Chunk::new(0, 0);
        let stone = block_state("stone");
        let sign = block_state("oak_sign");
        // Support du panneau (y worldgen 69 -> y local 133).
        chunk.set_state(5, (69 - gen.settings.min_y) as usize, 6, stone);
        let nbt = Tag::Compound(vec![(
            "front_text".to_string(),
            Tag::Compound(vec![(
                "messages".to_string(),
                Tag::List(vec![Tag::String("{\"text\":\"Salut\"}".into())]),
            )]),
        )]);
        let template = StructureTemplate {
            size: (1, 1, 1),
            palettes: vec![vec![StructureBlockInfo {
                pos: (0, 0, 0),
                state: sign,
                nbt: Some(nbt),
            }]],
            entities: Vec::new(),
        };
        {
            let mut world = super::super::manager::ChunkStructureWorld::new(&mut chunk, &gen);
            let settings = StructurePlaceSettings::default();
            let mut rng = Rng::legacy_seed(1);
            assert!(template.place_in_world(
                &mut world,
                (5, 70, 6),
                (5, 70, 6),
                &settings,
                &mut rng
            ));
        }
        let entries = take_pending_block_entities_in_chunk(Dimension::Overworld, seed, 0, 0);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].0, (5, 70 - gen.settings.min_y, 6));
        assert!(entries[0].1.get("front_text").is_some());
        clear_pending_block_entities();
    }

}
