// world/block_entity/structure.rs — Bloc de structure (`StructureBlock` +
// `StructureBlockEntity`, Minecraft 1.20.1).
//
// Portage de `world/level/block/StructureBlock.java`,
// `world/level/block/entity/StructureBlockEntity.java`,
// `server/commands/StructureCommand` (formats de fichier) et des données de
// l'écran (`StructureBlockEditScreen`, voir `ui/screens/structure.rs`).
//
// Modèle :
//   · `StructureMode` : SAVE/LOAD/CORNER/DATA (`structure_block.mode.*`) ;
//   · `StructureState` : nom, auteur, metadata, offset relatif, taille,
//     rotation/miroir, intégrité/graine, `ignoreEntities`, `powered`,
//     `showAir`, `showBoundingBox` — exactement les champs sérialisés par
//     `StructureBlockEntity.saveAdditional` ;
//   · SAVE : capture la zone du monde dans un `StructureTemplate`
//     (`template.rs`, `fillFromWorld`). Le bouton SAVE (`saveStructure(true)`)
//     écrit `generated/minecraft/structures/<path>.nbt` (GZIP) et met le
//     template dans le dépôt mémoire (`StructureTemplateManager` approché) ;
//     le déclencheur redstone (`saveStructure(false)`) ne remplit que le dépôt
//     mémoire, sans écriture disque ; repli de lecture sur
//     `structures/<name>.nbt` et les structures du jeu ;
//   · LOAD (`get` du dépôt puis disque, cache du dépôt) : place avec
//     rotation/miroir/intégrité ;
//   · CORNER : `detectSize` scanne les blocs de structure voisins (80 blocs)
//     de même nom et mode CORNER pour en déduire offset + taille ; le
//     déclencheur redstone (`unloadStructure`) retire le template du dépôt
//     mémoire (sans supprimer de fichier disque) ;
//   · DATA : aucune action de zone (metadata seulement).
//
// Le NBT du block entity est exposé par `to_nbt`/`from_nbt` (noms Vanilla
// `name`, `author`, `metadata`, `posX/Y/Z`, `sizeX/Y/Z`, `rotation`, `mirror`,
// `mode`, `ignoreEntities`, `powered`, `showair`, `showboundingbox`,
// `integrity`, `seed`) et sert à la capture dans un template (`nbt` des blocs).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use mc_anvil::nbt::Tag as AnvilTag;

use super::{BlockEntity, Pos};
use crate::inventory::ItemStack;
use crate::world::gen::structure::piece::{transform_pos, Mirror, Rotation, StructureWorld};
use crate::world::gen::structure::template::{
    Processor, StructureEntityCapture, StructurePlaceSettings, StructureTemplate,
};
use crate::world::gen::nbt::Tag;

/// `StructureBlockEntity.MAX_OFFSET_PER_AXIS`.
pub const MAX_OFFSET_PER_AXIS: i32 = 48;
/// `StructureBlockEntity.MAX_SIZE_PER_AXIS`.
pub const MAX_SIZE_PER_AXIS: i32 = 48;
/// Rayon de recherche des coins. `StructureBlockEntity.detectSize` code en
/// dur `80` autour du bloc (la constante Java `SCAN_CORNER_BLOCKS_RANGE = 5`
/// n'y est pas utilisée) : c'est bien 80 qui est porté ici.
pub const DETECT_SIZE_SCAN_RANGE: i32 = 80;
/// Budget d'itérations de la détection (161×384×161) garde la boucle bornée.
const SCAN_VOLUME: i64 = (2 * DETECT_SIZE_SCAN_RANGE as i64 + 1).pow(3);

/// `StructureMode` (`net/minecraft/world/level/block/state/properties/StructureMode.java`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StructureMode {
    Save,
    Load,
    Corner,
    Data,
}

impl StructureMode {
    /// Ordre de l'enum Java (`values()`), utilisé par le cycle du mode.
    pub const ALL: [StructureMode; 4] = [
        StructureMode::Save,
        StructureMode::Load,
        StructureMode::Corner,
        StructureMode::Data,
    ];

    /// Modes proposés par l'écran (`DEFAULT_MODES` = tous sauf DATA ; le
    /// `CycleButton` peut ensuite atteindre DATA via `withValues`).
    pub const DEFAULT_MODES: [StructureMode; 3] = [
        StructureMode::Save,
        StructureMode::Load,
        StructureMode::Corner,
    ];

    /// `getSerializedName()` (état de bloc, écran).
    pub fn serialized_name(self) -> &'static str {
        match self {
            StructureMode::Save => "save",
            StructureMode::Load => "load",
            StructureMode::Corner => "corner",
            StructureMode::Data => "data",
        }
    }

    /// Nom écrit par `StructureBlockEntity.saveAdditional` : Java utilise
    /// `this.mode.toString()`, soit le nom d'enum (`SAVE`, `LOAD`…), **pas**
    /// `getSerializedName()`. `StructureMode.valueOf` exige ce même nom.
    pub fn tag_name(self) -> &'static str {
        match self {
            StructureMode::Save => "SAVE",
            StructureMode::Load => "LOAD",
            StructureMode::Corner => "CORNER",
            StructureMode::Data => "DATA",
        }
    }

    /// `StructureMode.valueOf` (repli `DATA` comme `StructureBlockEntity.load`).
    /// Accepte aussi la forme sérialisée minuscule (fichiers moteur antérieurs).
    pub fn from_name(name: &str) -> StructureMode {
        match name {
            "save" | "SAVE" => StructureMode::Save,
            "load" | "LOAD" => StructureMode::Load,
            "corner" | "CORNER" => StructureMode::Corner,
            _ => StructureMode::Data,
        }
    }

    /// Clé de l'info-bulle `structure_block.mode_info.<id>`.
    pub fn info_key(self) -> String {
        format!("structure_block.mode_info.{}", self.serialized_name())
    }

    /// Clé du nom affiché `structure_block.mode.<id>`.
    pub fn label_key(self) -> String {
        format!("structure_block.mode.{}", self.serialized_name())
    }

    /// Mode suivant dans `StructureMode.ALL` (`CycleButton`).
    pub fn next(self) -> StructureMode {
        match self {
            StructureMode::Save => StructureMode::Load,
            StructureMode::Load => StructureMode::Corner,
            StructureMode::Corner => StructureMode::Data,
            StructureMode::Data => StructureMode::Save,
        }
    }
}

impl Default for StructureMode {
    fn default() -> Self {
        // `StructureBlock` : état par défaut `MODE = LOAD`.
        StructureMode::Load
    }
}

/// Nom NBT de `Rotation` : `StructureBlockEntity.saveAdditional` écrit
/// `rotation.toString()` (nom d'enum). `Rotation.getName()` (`clockwise_90`…)
/// n'est **pas** utilisé dans ce compound.
pub fn rotation_tag_name(rotation: Rotation) -> &'static str {
    match rotation {
        Rotation::None => "NONE",
        Rotation::Clockwise90 => "CLOCKWISE_90",
        Rotation::Clockwise180 => "CLOCKWISE_180",
        Rotation::CounterClockwise90 => "COUNTERCLOCKWISE_90",
    }
}

/// Nom NBT de `Mirror` (`mirror.toString()`).
pub fn mirror_tag_name(mirror: Mirror) -> &'static str {
    match mirror {
        Mirror::None => "NONE",
        Mirror::LeftRight => "LEFT_RIGHT",
        Mirror::FrontBack => "FRONT_BACK",
    }
}

/// Conversion inverse, tolérante à la forme sérialisée minuscule.
fn rotation_from_tag(name: &str) -> Rotation {
    match name {
        "CLOCKWISE_90" | "clockwise_90" => Rotation::Clockwise90,
        "CLOCKWISE_180" | "180" => Rotation::Clockwise180,
        "COUNTERCLOCKWISE_90" | "counterclockwise_90" => Rotation::CounterClockwise90,
        _ => Rotation::None,
    }
}

/// Conversion inverse, tolérante à la forme sérialisée minuscule.
fn mirror_from_tag(name: &str) -> Mirror {
    match name {
        "LEFT_RIGHT" | "left_right" => Mirror::LeftRight,
        "FRONT_BACK" | "front_back" => Mirror::FrontBack,
        _ => Mirror::None,
    }
}

/// État d'un bloc de structure (miroir de `StructureBlockEntity`).
#[derive(Debug, Clone, PartialEq)]
pub struct StructureState {
    /// `structureName` (`ResourceLocation` sous forme `namespace:path`) ; vide
    /// = aucun nom (`structureName == null` côté Java).
    pub name: String,
    /// `author`.
    pub author: String,
    /// `metaData`.
    pub metadata: String,
    /// `structurePos` (offset **relatif** au bloc, défaut `(0, 1, 0)`).
    pub pos: (i32, i32, i32),
    /// `structureSize`.
    pub size: (i32, i32, i32),
    /// `mirror`.
    pub mirror: Mirror,
    /// `rotation`.
    pub rotation: Rotation,
    /// `mode`.
    pub mode: StructureMode,
    /// `ignoreEntities` (défaut `true`).
    pub ignore_entities: bool,
    /// `powered` (front redstone : `neighborChanged`).
    pub powered: bool,
    /// `showAir`.
    pub show_air: bool,
    /// `showBoundingBox` (défaut `true`).
    pub show_bounding_box: bool,
    /// `integrity` (0..1, défaut 1).
    pub integrity: f32,
    /// `seed` (0 = aléatoire à chaque chargement, cf. `createRandom`).
    pub seed: i64,
}

impl Default for StructureState {
    fn default() -> Self {
        Self {
            name: String::new(),
            author: String::new(),
            metadata: String::new(),
            pos: (0, 1, 0),
            size: (0, 0, 0),
            mirror: Mirror::None,
            rotation: Rotation::None,
            mode: StructureMode::default(),
            ignore_entities: true,
            powered: false,
            show_air: false,
            show_bounding_box: true,
            integrity: 1.0,
            seed: 0,
        }
    }
}

impl StructureState {
    /// Bloc de structure ?
    pub fn is_structure_block(id: u16) -> bool {
        crate::minecraft_data::block_name(id) == "structure_block"
    }

    /// Mode porté par l'état de bloc (`StructureBlock.MODE`), repli LOAD.
    pub fn mode_from_state(state: u16) -> StructureMode {
        match crate::world::block::property(state, "mode") {
            Some("save") => StructureMode::Save,
            Some("load") => StructureMode::Load,
            Some("corner") => StructureMode::Corner,
            Some("data") => StructureMode::Data,
            _ => StructureMode::default(),
        }
    }

    /// Vrai si l'offset/taille respectent les bornes Vanilla (clamp à la
    /// lecture NBT).
    pub fn clamp(&mut self) {
        self.pos.0 = self.pos.0.clamp(-MAX_OFFSET_PER_AXIS, MAX_OFFSET_PER_AXIS);
        self.pos.1 = self.pos.1.clamp(-MAX_OFFSET_PER_AXIS, MAX_OFFSET_PER_AXIS);
        self.pos.2 = self.pos.2.clamp(-MAX_OFFSET_PER_AXIS, MAX_OFFSET_PER_AXIS);
        self.size.0 = self.size.0.clamp(0, MAX_SIZE_PER_AXIS);
        self.size.1 = self.size.1.clamp(0, MAX_SIZE_PER_AXIS);
        self.size.2 = self.size.2.clamp(0, MAX_SIZE_PER_AXIS);
        self.integrity = self.integrity.clamp(0.0, 1.0);
    }

    /// `getStructureName()`.
    pub fn structure_name(&self) -> &str {
        &self.name
    }

    /// `getStructurePath()` : partie après `namespace:`.
    pub fn structure_path(&self) -> &str {
        split_name(&self.name).1
    }

    /// `hasStructureName()`.
    pub fn has_structure_name(&self) -> bool {
        !self.name.is_empty()
    }

    /// `setStructureName(String)` : vide → aucun nom.
    pub fn set_structure_name(&mut self, name: &str) {
        self.name = name.trim().to_string();
    }

    /// Auteur (`createdBy`).
    pub fn created_by(&mut self, author: &str) {
        self.author = author.to_string();
    }

    /// `UpdateType` de `StructureBlockEntity` (paquet/écran).
    pub fn trigger_mode(&self) -> StructureMode {
        self.mode
    }

    /// `StructureBlock.trigger` sans le monde : action de redstone.
    /// CORNER retire la structure générée ; DATA ne fait rien.
    pub fn redstone_action(&self) -> StructureRedstoneAction {
        match self.mode {
            StructureMode::Save => StructureRedstoneAction::Save,
            StructureMode::Load => StructureRedstoneAction::Load,
            StructureMode::Corner => StructureRedstoneAction::Unload,
            StructureMode::Data => StructureRedstoneAction::None,
        }
    }

    /// `StructureBlockEntity.detectSize` : scanne les coins de même nom dans
    /// un cube de `DETECT_SIZE_SCAN_RANGE` autour du bloc.
    pub fn detect_size(&mut self, world: &crate::world::world::World, block_pos: (i32, i32, i32)) -> bool {
        if self.mode != StructureMode::Save {
            return false;
        }
        let (bx, by, bz) = block_pos;
        // `World` stocke des y **locaux** (0 = minBuildHeight), alors que
        // `getMin/MaxBuildHeight` de Java sont exprimés en y Vanilla. La plage
        // locale équivalente est donc `0..height`.
        let min = (
            bx - DETECT_SIZE_SCAN_RANGE,
            0,
            bz - DETECT_SIZE_SCAN_RANGE,
        );
        let max = (
            bx + DETECT_SIZE_SCAN_RANGE,
            world.dimension.height() - 1,
            bz + DETECT_SIZE_SCAN_RANGE,
        );
        // `BlockPos.betweenClosedStream` + filtre StructureBlock/CORNER/nom.
        let mut corners: Vec<(i32, i32, i32)> = Vec::new();
        let mut visited: i64 = 0;
        for x in min.0..=max.0 {
            for z in min.2..=max.2 {
                for y in min.1..=max.1 {
                    visited += 1;
                    if visited > SCAN_VOLUME.saturating_mul(4) {
                        break;
                    }
                    let id = world.get_block_world(x, y, z);
                    if !Self::is_structure_block(id) {
                        continue;
                    }
                    let Some(BlockEntity::Structure(other)) =
                        crate::world::block_entity::get((x, y, z))
                    else {
                        continue;
                    };
                    if other.mode == StructureMode::Corner && other.name == self.name {
                        corners.push((x, y, z));
                    }
                }
            }
        }
        // `calculateEnclosingBoundingBox` : propre position ajoutée si aucun
        // autre coin (ou encapsulée avec les autres).
        let (mut min_x, mut min_yb, mut min_z) = (bx, by, bz);
        let (mut max_x, mut max_yb, mut max_z) = (bx, by, bz);
        for (x, y, z) in &corners {
            min_x = min_x.min(*x);
            min_yb = min_yb.min(*y);
            min_z = min_z.min(*z);
            max_x = max_x.max(*x);
            max_yb = max_yb.max(*y);
            max_z = max_z.max(*z);
        }
        let (dx, dy, dz) = (max_x - min_x, max_yb - min_yb, max_z - min_z);
        // Java exige des dimensions > 1 (`j > 1 && k > 1 && l > 1`).
        if !(dx > 1 && dy > 1 && dz > 1) {
            return false;
        }
        self.pos = (min_x - bx + 1, min_yb - by + 1, min_z - bz + 1);
        self.size = (dx - 1, dy - 1, dz - 1);
        self.clamp();
        true
    }

    /// Chemin d'écriture Vanilla : `generated/minecraft/structures`.
    pub fn save_path(world_dir: &Path, name: &str) -> Result<PathBuf, String> {
        let (namespace, path) = split_name_checked(name)?;
        // `StructureTemplateManager.createPathToStructure(generatedDir, id)` :
        // `generated/<namespace>/structures/<path>.nbt`.
        Ok(world_dir
            .join("generated")
            .join(namespace)
            .join("structures")
            .join(format!("{path}.nbt")))
    }

    /// Chemins de lecture, dans l'ordre de `StructureTemplateManager` :
    /// structures générées du monde, puis `structures/<name>.nbt` (repli
    /// demandé par le projet), puis les structures du jeu.
    pub fn load_paths(world_dir: &Path, name: &str) -> Vec<PathBuf> {
        let Ok((namespace, path)) = split_name_checked(name) else {
            return Vec::new();
        };
        let mut paths = Vec::new();
        paths.push(
            world_dir
                .join("generated")
                .join(namespace)
                .join("structures")
                .join(format!("{path}.nbt")),
        );
        paths.push(
            world_dir
                .join("structures")
                .join(namespace)
                .join(format!("{path}.nbt")),
        );
        paths.push(
            world_dir
                .join("structures")
                .join(format!("{path}.nbt")),
        );
        // Structures fournies avec le moteur (`client.jar` décompressé).
        paths.push(
            Path::new("./minecraft_data_json/worldgen/structures")
                .join(format!("{path}.nbt")),
        );
        if namespace != "minecraft" {
            paths.push(
                Path::new("./minecraft_data_json")
                    .join("data")
                    .join(namespace)
                    .join("structures")
                    .join(format!("{path}.nbt")),
            );
        }
        paths
    }

    /// Premier fichier existant pour ce nom.
    pub fn resolve_load_path(world_dir: &Path, name: &str) -> Option<PathBuf> {
        Self::load_paths(world_dir, name)
            .into_iter()
            .find(|path| path.is_file())
    }

    /// Capture commune à `saveStructure(true)` et `saveStructure(false)` :
    /// `StructureTemplateManager.getOrCreate(structureName)` +
    /// `fillFromWorld` + `setAuthor` (+ répartition du coffre double moteur en
    /// deux moitiés). Valide le mode SAVE, le nom et la ressource
    /// (`ResourceLocationException` → `Err`).
    fn build_template(
        &self,
        world: &crate::world::world::World,
        block_pos: (i32, i32, i32),
    ) -> Result<StructureTemplate, String> {
        self.build_template_with_entities(world, block_pos, &[])
    }

    /// Variante de [`Self::build_template`] avec les entités vivantes fournies
    /// par l'app (`StructureTemplate.fillFromWorld` + `fillEntityList`).
    fn build_template_with_entities(
        &self,
        world: &crate::world::world::World,
        block_pos: (i32, i32, i32),
        entities: &[StructureEntityCapture],
    ) -> Result<StructureTemplate, String> {
        if self.mode != StructureMode::Save {
            return Err("le bloc n'est pas en mode SAVE".to_string());
        }
        if self.name.is_empty() {
            return Err("aucun nom de structure".to_string());
        }
        // `ResourceLocation.tryParse` : nom invalide → échec de `saveStructure`.
        split_name_checked(&self.name)?;
        let start = (
            block_pos.0 + self.pos.0,
            block_pos.1 + self.pos.1,
            block_pos.2 + self.pos.2,
        );
        let ignore = crate::minecraft_data::id_by_name("structure_void").unwrap_or(0);
        let mut template = StructureTemplate::from_world_with_entities(
            world,
            start,
            self.size,
            !self.ignore_entities,
            ignore,
            entities,
        );
        capture_double_chest_nbt(world, start, &mut template);
        Ok(template)
    }

    /// `StructureBlockEntity.saveStructure(true)` : capture la zone, met le
    /// template dans le dépôt mémoire et écrit le fichier. Retourne le chemin
    /// écrit.
    pub fn save_structure_at(
        &self,
        world: &crate::world::world::World,
        world_dir: &Path,
        block_pos: (i32, i32, i32),
    ) -> Result<PathBuf, String> {
        self.save_structure_at_with_entities(world, world_dir, block_pos, &[])
    }

    /// Variante de [`Self::save_structure_at`] avec les entités vivantes
    /// capturées par l'app (`fillFromWorld` + `fillEntityList`).
    pub fn save_structure_at_with_entities(
        &self,
        world: &crate::world::world::World,
        world_dir: &Path,
        block_pos: (i32, i32, i32),
        entities: &[StructureEntityCapture],
    ) -> Result<PathBuf, String> {
        let template = self.build_template_with_entities(world, block_pos, entities)?;
        let path = Self::save_path(world_dir, &self.name)?;
        // `getOrCreate` : le template rempli reste dans le dépôt mémoire même
        // si l'écriture disque échoue ensuite.
        crate::world::gen::structure::template::repository_insert(
            &self.name,
            template.clone(),
            &self.author,
        );
        template.save(&path, &self.author)?;
        Ok(path)
    }

    /// `StructureBlockEntity.loadStructure(ServerLevel, checkSize)`.
    ///
    /// `check_size` = `true` : si la taille du template diffère de celle du
    /// bloc, la taille est mise à jour mais le placement est annulé (Vanilla).
    pub fn load_structure(
        &mut self,
        world: &mut crate::world::world::World,
        world_dir: &Path,
        block_pos: (i32, i32, i32),
        check_size: bool,
    ) -> Result<bool, String> {
        if self.mode != StructureMode::Load {
            return Err("le bloc n'est pas en mode LOAD".to_string());
        }
        if self.name.is_empty() {
            return Err("aucun nom de structure".to_string());
        }
        // `StructureTemplateManager.get(structureName)` :
        // `structureRepository.computeIfAbsent(name, tryLoad)` — le dépôt
        // mémoire (déclencheur SAVE, lecture précédente) est consulté avant le
        // disque et le template chargé depuis le disque y est mis en cache.
        let (template, author) =
            if let Some(found) = crate::world::gen::structure::template::repository_get(&self.name)
            {
                found
            } else {
                let path = Self::resolve_load_path(world_dir, &self.name)
                    .ok_or_else(|| format!("structure '{}' introuvable", self.name))?;
                let template = StructureTemplate::load(&path)?;
                let author = StructureTemplate::read_author(&path).unwrap_or_default();
                crate::world::gen::structure::template::repository_insert(
                    &self.name,
                    template.clone(),
                    &author,
                );
                (template, author)
            };
        if !author.is_empty() {
            self.author = author;
        }
        let size = template.size;
        let changed = size != self.size;
        if changed {
            self.size = size;
        }
        if check_size && changed {
            return Ok(false);
        }
        let mut settings = StructurePlaceSettings::default();
        settings.mirror = self.mirror;
        settings.rotation = self.rotation;
        settings.ignore_entities = self.ignore_entities;
        if self.integrity < 1.0 {
            settings = settings.add_processor(Processor::BlockRot {
                integrity: self.integrity.clamp(0.0, 1.0),
                rottable: None,
            });
        }
        let target = (
            block_pos.0 + self.pos.0,
            block_pos.1 + self.pos.1,
            block_pos.2 + self.pos.2,
        );
        let seed = if self.seed == 0 {
            now_millis()
        } else {
            self.seed
        };
        let mut rng = crate::world::gen::rng::Rng::legacy_seed(seed);
        let mut view = LiveStructureWorld {
            world,
            spawns: Vec::new(),
        };
        template.place_in_world(&mut view, target, target, &settings, &mut rng);
        let spawns = std::mem::take(&mut view.spawns);
        drop(view);
        // Entités des templates (`placeEntities`) : déposées dans les chunks
        // chargés (coordonnées déjà moteur locales) puis drainées par l'app
        // (`App::spawn_pending_structure_entities`), comme au worldgen.
        let mut chunks: std::collections::HashSet<(i32, i32)> = std::collections::HashSet::new();
        for mut spawn in spawns {
            if spawn.pos.1 < 0.0
                || spawn.pos.1 >= world.dimension.height() as f64
            {
                continue;
            }
            let cx = spawn.pos.0.floor() as i32 >> 4;
            let cz = spawn.pos.2.floor() as i32 >> 4;
            let Some(arc) = world.get_chunk(cx, cz) else {
                continue;
            };
            let Ok(mut chunk) = arc.lock() else {
                continue;
            };
            chunk.structure_template_entity_spawns.push(spawn);
            chunks.insert((cx, cz));
        }
        for key in chunks {
            world.collect_structure_spawns(key);
        }
        // `StructureTemplate.placeInWorld` recrée les block entities depuis le
        // `nbt` des blocs (`blockentity1.load(structureblockinfo.nbt)`), après
        // la pose des états. La palette choisie est la même que pour le
        // placement (`getRandomPalette`).
        if let Some(palette_index) = template.palettes.len().checked_sub(1) {
            let mut palette_rng = settings.random_for(target);
            let index = palette_rng.next_int_bounded(template.palettes.len() as i32) as usize;
            let index = index.min(palette_index);
            if let Some(palette) = template.palettes.get(index) {
                for info in palette {
                    let Some(nbt) = &info.nbt else { continue };
                    let rel = transform_pos(
                        info.pos,
                        settings.mirror,
                        settings.rotation,
                        settings.rotation_pivot,
                    );
                    let pos = (target.0 + rel.0, target.1 + rel.1, target.2 + rel.2);
                    let block_id = world.get_block_world(pos.0, pos.1, pos.2);
                    let block_state = world.get_state_world(pos.0, pos.1, pos.2);
                    let block_name = crate::minecraft_data::block_name(block_id);
                    if crate::world::command_block::is_command_block_block(block_id) {
                        // `CommandBlockBlockEntity.load` : registre
                        // `World::command_blocks` + propriétés `facing`/
                        // `conditional` de l'état de bloc posé.
                        let id = crate::world::command_block::mode_for_block_name(block_name)
                            .map(|mode| mode.java_id())
                            .unwrap_or("minecraft:command_block");
                        let anvil = crate::world::block_entity::structure::gen_to_anvil(nbt);
                        if let Some(mut data) =
                            crate::world::command_block::from_anvil(id, &anvil)
                        {
                            crate::world::command_block::apply_block_state(
                                &mut data,
                                block_state,
                            );
                            world.command_blocks.register(pos, data);
                        }
                    } else {
                        // `BlockEntity.load(nbt)` pour le registre `BlockEntity`
                        // (y compris le `CampfireBlockEntity` dont `lit` vit dans
                        // l'état de bloc) et l'alambic (`container::brewing`).
                        crate::world::gen::structure::template::materialize_block_entity_nbt(
                            pos, nbt, block_state,
                        );
                    }
                }
            }
        }
        Ok(true)
    }

    /// `setMode` côté monde : reporte le mode dans l'état de bloc
    /// (`StructureBlock.MODE`, propriété `mode`).
    pub fn apply_mode_to_world(
        &self,
        world: &mut crate::world::world::World,
        block_pos: (i32, i32, i32),
    ) {
        let state = world.get_state_world(block_pos.0, block_pos.1, block_pos.2);
        if !Self::is_structure_block(crate::world::block::block_of_state(state)) {
            return;
        }
        if let Some(next) = crate::world::block::state_with_over(
            state,
            &[("mode", self.mode.serialized_name())],
        ) {
            world.set_state_world(block_pos.0, block_pos.1, block_pos.2, next);
        }
    }

    /// `StructureBlockEntity.saveAdditional` : compound NBT complet.
    pub fn to_nbt(&self) -> Tag {
        Tag::Compound(vec![
            // `BlockEntity.saveWithId()` : identifiant du type dans le NBT des
            // templates (`nbt` d'un bloc capturé).
            (
                "id".to_string(),
                Tag::String("minecraft:structure_block".to_string()),
            ),
            ("name".to_string(), Tag::String(self.name.clone())),
            ("author".to_string(), Tag::String(self.author.clone())),
            ("metadata".to_string(), Tag::String(self.metadata.clone())),
            ("posX".to_string(), Tag::Int(self.pos.0)),
            ("posY".to_string(), Tag::Int(self.pos.1)),
            ("posZ".to_string(), Tag::Int(self.pos.2)),
            ("sizeX".to_string(), Tag::Int(self.size.0)),
            ("sizeY".to_string(), Tag::Int(self.size.1)),
            ("sizeZ".to_string(), Tag::Int(self.size.2)),
            (
                "rotation".to_string(),
                Tag::String(rotation_tag_name(self.rotation).to_string()),
            ),
            (
                "mirror".to_string(),
                Tag::String(mirror_tag_name(self.mirror).to_string()),
            ),
            (
                "mode".to_string(),
                Tag::String(self.mode.tag_name().to_string()),
            ),
            (
                "ignoreEntities".to_string(),
                Tag::Byte(self.ignore_entities as i8),
            ),
            ("powered".to_string(), Tag::Byte(self.powered as i8)),
            ("showair".to_string(), Tag::Byte(self.show_air as i8)),
            (
                "showboundingbox".to_string(),
                Tag::Byte(self.show_bounding_box as i8),
            ),
            ("integrity".to_string(), Tag::Float(self.integrity)),
            ("seed".to_string(), Tag::Long(self.seed)),
        ])
    }

    /// `StructureBlockEntity.load` : relit le compound (clamp des offsets et
    /// tailles, replis `rotation/mirror = NONE`, `mode = DATA`).
    pub fn from_nbt(tag: &Tag) -> StructureState {
        let mut state = StructureState::default();
        state.name = tag.string("name").unwrap_or("").to_string();
        state.author = tag.string("author").unwrap_or("").to_string();
        state.metadata = tag.string("metadata").unwrap_or("").to_string();
        state.pos = (
            tag.int("posX").unwrap_or(0),
            tag.int("posY").unwrap_or(0),
            tag.int("posZ").unwrap_or(0),
        );
        state.size = (
            tag.int("sizeX").unwrap_or(0),
            tag.int("sizeY").unwrap_or(0),
            tag.int("sizeZ").unwrap_or(0),
        );
        state.rotation = rotation_from_tag(tag.string("rotation").unwrap_or("NONE"));
        state.mirror = mirror_from_tag(tag.string("mirror").unwrap_or("NONE"));
        state.mode = StructureMode::from_name(tag.string("mode").unwrap_or("DATA"));
        state.ignore_entities = tag.bool("ignoreEntities").unwrap_or(false);
        state.powered = tag.bool("powered").unwrap_or(false);
        state.show_air = tag.bool("showair").unwrap_or(false);
        state.show_bounding_box = tag.bool("showboundingbox").unwrap_or(false);
        state.integrity = tag.float("integrity").unwrap_or(1.0);
        state.seed = tag.long("seed").unwrap_or(0);
        state.clamp();
        state
    }

    /// Sérialisation moteur (`block_entities.json`) : les champs texte et
    /// flottants vont dans `extra`, les entiers dans `data`.
    pub fn save_data(
        &self,
        data: &mut HashMap<String, i64>,
        extra: &mut HashMap<String, serde_json::Value>,
    ) {
        data.insert("posX".to_string(), self.pos.0 as i64);
        data.insert("posY".to_string(), self.pos.1 as i64);
        data.insert("posZ".to_string(), self.pos.2 as i64);
        data.insert("sizeX".to_string(), self.size.0 as i64);
        data.insert("sizeY".to_string(), self.size.1 as i64);
        data.insert("sizeZ".to_string(), self.size.2 as i64);
        data.insert("rotation".to_string(), rotation_index(self.rotation) as i64);
        data.insert("mirror".to_string(), mirror_index(self.mirror) as i64);
        data.insert("mode".to_string(), mode_index(self.mode) as i64);
        data.insert("ignoreEntities".to_string(), self.ignore_entities as i64);
        data.insert("powered".to_string(), self.powered as i64);
        data.insert("showair".to_string(), self.show_air as i64);
        data.insert(
            "showboundingbox".to_string(),
            self.show_bounding_box as i64,
        );
        data.insert("seed".to_string(), self.seed);
        extra.insert(
            "name".to_string(),
            serde_json::Value::String(self.name.clone()),
        );
        extra.insert(
            "author".to_string(),
            serde_json::Value::String(self.author.clone()),
        );
        extra.insert(
            "metadata".to_string(),
            serde_json::Value::String(self.metadata.clone()),
        );
        extra.insert(
            "integrity".to_string(),
            serde_json::Value::from(self.integrity as f64),
        );
    }

    /// Relecture de `block_entities.json` (tolérante : champs absents =
    /// défauts Vanilla).
    pub fn load_data(
        data: &HashMap<String, i64>,
        extra: &HashMap<String, serde_json::Value>,
    ) -> StructureState {
        let int = |key: &str, default: i32| {
            data.get(key).copied().unwrap_or(default as i64) as i32
        };
        let text = |key: &str| {
            extra
                .get(key)
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string()
        };
        let mut state = StructureState::default();
        state.name = text("name");
        state.author = text("author");
        state.metadata = text("metadata");
        state.pos = (int("posX", 0), int("posY", 0), int("posZ", 0));
        state.size = (int("sizeX", 0), int("sizeY", 0), int("sizeZ", 0));
        state.rotation = rotation_from_index(int("rotation", 0));
        state.mirror = mirror_from_index(int("mirror", 0));
        state.mode = mode_from_index(int("mode", mode_index(StructureMode::Load) as i32));
        state.ignore_entities = data.get("ignoreEntities").copied().unwrap_or(1) != 0;
        state.powered = data.get("powered").copied().unwrap_or(0) != 0;
        state.show_air = data.get("showair").copied().unwrap_or(0) != 0;
        state.show_bounding_box = data.get("showboundingbox").copied().unwrap_or(1) != 0;
        state.integrity = extra
            .get("integrity")
            .and_then(|v| v.as_f64())
            .unwrap_or(1.0) as f32;
        state.seed = data.get("seed").copied().unwrap_or(0);
        state.clamp();
        state
    }

}

// ─────────────────── NBT de block entity pour les templates ──────────────────
//
// `StructureTemplate.fillFromWorld` capture `blockentity.saveWithId()` pour
// **chaque** block entity de la zone (`StructureTemplate.java:98`), et
// `placeInWorld` le recharge après avoir posé le bloc (`blockentity1.load`).
// Le moteur réutilise ici les sérialiseurs 1.20.1 existants :
//   · `StructureState::to_nbt`/`from_nbt` (bloc de structure) ;
//   · `sign::to_anvil`/`from_anvil` (panneaux, texte/couleurs/cirage) ;
//   · `campfire::to_anvil` (feux de camp) ;
//   · les champs Anvil des conteneurs, générateurs, balises, conduits,
//     bannières et capteurs sculk (mêmes noms que `java_import`).
//
// **Coffre double** : Vanilla capture **deux** `ChestBlockEntity` de 27 slots
// (`saveWithId` par position) ; le moteur fusionne la paire en un seul
// `ChestState` de 54 slots à la position canonique (ouest). `save_structure_at`
// répartit donc l'état fusionné en deux compounds `minecraft:chest` fidèles
// (27 slots chacun, décalés de 0..27 à l'ouest et 27..54 à l'est, métadonnées
// d'items et `Lock`/nom inclus) ; au chargement, chaque moitié redevient un
// `ChestState::single()` à sa position, que `take_chest` fusionne à l'ouverture
// comme deux `ChestBlockEntity` Vanilla. Un coffre simple reste capturé par
// [`block_entity_to_nbt`]. Écart mineur : si le couple n'a aucun état au
// registre (coffre double de structure jamais ouvert, sans table de butin
// matérialisée), aucune des deux moitiés n'a de NBT à capturer.
// Enfin un générateur porte `SpawnData` (`entity.id`) et `SpawnPotentials`
// (liste pondérée `{data, weight}`) ; les `custom_spawn_rules` et les autres
// champs des `SpawnData` ne sont pas modélisés.

/// Convertit un tag NBT `mc-anvil` en tag du lecteur de structures
/// (`world::gen::nbt::Tag`, listes sans type d'élément).
pub fn anvil_to_gen(tag: &AnvilTag) -> Tag {
    match tag {
        AnvilTag::End => Tag::End,
        AnvilTag::Byte(v) => Tag::Byte(*v),
        AnvilTag::Short(v) => Tag::Short(*v),
        AnvilTag::Int(v) => Tag::Int(*v),
        AnvilTag::Long(v) => Tag::Long(*v),
        AnvilTag::Float(v) => Tag::Float(*v),
        AnvilTag::Double(v) => Tag::Double(*v),
        AnvilTag::ByteArray(v) => Tag::ByteArray(v.clone()),
        AnvilTag::String(v) => Tag::String(v.clone()),
        AnvilTag::List { items, .. } => Tag::List(items.iter().map(anvil_to_gen).collect()),
        AnvilTag::Compound(entries) => Tag::Compound(
            entries
                .iter()
                .map(|(name, value)| (name.clone(), anvil_to_gen(value)))
                .collect(),
        ),
        AnvilTag::IntArray(v) => Tag::IntArray(v.clone()),
        AnvilTag::LongArray(v) => Tag::LongArray(v.clone()),
    }
}

/// Réciproque de [`anvil_to_gen`] (type d'élément déduit du premier élément,
/// `0` pour une liste vide comme le format binaire).
pub fn gen_to_anvil(tag: &Tag) -> AnvilTag {
    match tag {
        Tag::End => AnvilTag::End,
        Tag::Byte(v) => AnvilTag::Byte(*v),
        Tag::Short(v) => AnvilTag::Short(*v),
        Tag::Int(v) => AnvilTag::Int(*v),
        Tag::Long(v) => AnvilTag::Long(*v),
        Tag::Float(v) => AnvilTag::Float(*v),
        Tag::Double(v) => AnvilTag::Double(*v),
        Tag::ByteArray(v) => AnvilTag::ByteArray(v.clone()),
        Tag::String(v) => AnvilTag::String(v.clone()),
        Tag::List(items) => AnvilTag::List {
            elem_type: items.first().map(anvil_type_id).unwrap_or(0),
            items: items.iter().map(gen_to_anvil).collect(),
        },
        Tag::Compound(entries) => AnvilTag::Compound(
            entries
                .iter()
                .map(|(name, value)| (name.clone(), gen_to_anvil(value)))
                .collect(),
        ),
        Tag::IntArray(v) => AnvilTag::IntArray(v.clone()),
        Tag::LongArray(v) => AnvilTag::LongArray(v.clone()),
    }
}

fn anvil_type_id(tag: &Tag) -> u8 {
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

/// Nom Java d'une pile moteur (bloc ou item pur), comme `java_import`.
fn stack_name(stack: &ItemStack) -> Option<&'static str> {
    if stack.is_empty() {
        return None;
    }
    if stack.item {
        crate::minecraft_data::item_name_by_id(stack.id as u32)
    } else {
        let name = crate::minecraft_data::block_name(stack.id);
        (!name.is_empty() && name != "?").then_some(name)
    }
}

/// `ItemStack.save` d'un slot : repart du compound brut connu (champs inconnus
/// préservés), met à jour `id`/`Count`/`Slot`/`Damage` et les métadonnées
/// connues (`ItemMeta::write_to_nbt`).
fn stack_to_nbt(pos: Pos, slot: usize, stack: &ItemStack) -> Option<AnvilTag> {
    stack_to_nbt_at(pos, slot, slot, stack)
}

/// `tag` imbriqué brut (`raw_item_meta_at`) pour la pile `name`.
fn nested_raw_for(raw: &AnvilTag, name: &str) -> Option<AnvilTag> {
    let expected = format!("minecraft:{name}");
    match raw.get("id").and_then(|t| t.as_str()) {
        Some(id) => (id == expected)
            .then(|| {
                raw.get("tag")
                    .filter(|t| t.as_compound().is_some())
                    .cloned()
            })
            .flatten(),
        None => raw.as_compound().is_some().then(|| raw.clone()),
    }
}

/// Variante avec décalage : métadonnées lues au slot `source_slot` de `pos`
/// (ex. moitié est d'un coffre double : slots 27..54 du `ChestState`
/// canonique), champ NBT `Slot` écrit avec `written_slot` (0..27 local à la
/// moitié, comme deux `ChestBlockEntity` Java).
fn stack_to_nbt_at(
    pos: Pos,
    source_slot: usize,
    written_slot: usize,
    stack: &ItemStack,
) -> Option<AnvilTag> {
    let name = stack_name(stack)?;
    let meta_here = super::item_meta_at(pos, source_slot);
    let damage = meta_here
        .as_ref()
        .map(|meta| {
            if meta.damage != 0 {
                meta.damage
            } else {
                stack.damage as i32
            }
        })
        .unwrap_or(stack.damage as i32);
    let mut tag = AnvilTag::Compound(Vec::new());
    tag.set("id", AnvilTag::String(format!("minecraft:{name}")));
    tag.set("Count", AnvilTag::Byte(stack.count.min(127) as i8));
    tag.set("Slot", AnvilTag::Byte(written_slot as i8));
    if damage != 0 {
        tag.set("Damage", AnvilTag::Int(damage));
    }
    // `ItemStack.save` (1.20.1) imbrique `Damage` et le `ItemMeta` dans
    // `tag` ; le compound brut connu sert de base aux champs inconnus.
    let mut nested = super::raw_item_meta_at(pos, source_slot)
        .and_then(|raw| nested_raw_for(&raw, name))
        .unwrap_or_else(|| AnvilTag::Compound(Vec::new()));
    if let Some(meta) = meta_here {
        let mut normalized = meta;
        normalized.damage = damage;
        normalized.write_to_nbt(&mut nested);
    }
    if damage != 0 {
        nested.set("Damage", AnvilTag::Int(damage));
    } else {
        nested.remove("Damage");
    }
    if matches!(&nested, AnvilTag::Compound(entries) if !entries.is_empty()) {
        tag.set("tag", nested);
    }
    Some(tag)
}

/// Liste `Items` d'un conteneur (`ListTag` de compounds).
fn items_to_nbt(pos: Pos, slots: &[ItemStack]) -> AnvilTag {
    AnvilTag::List {
        elem_type: 10,
        items: slots
            .iter()
            .enumerate()
            .filter_map(|(slot, stack)| stack_to_nbt(pos, slot, stack))
            .collect(),
    }
}

/// Liste `Items` d'une moitié de coffre double : `slots` sont les 27 piles de
/// la moitié, leurs métadonnées brutes vivent à `meta_pos` aux indices
/// `offset..offset+27`, et le NBT `Slot` est réécrit localement 0..27.
fn items_to_nbt_offset(
    meta_pos: Pos,
    offset: usize,
    slots: &[ItemStack],
) -> AnvilTag {
    AnvilTag::List {
        elem_type: 10,
        items: slots
            .iter()
            .enumerate()
            .filter_map(|(local, stack)| {
                stack_to_nbt_at(meta_pos, offset + local, local, stack)
            })
            .collect(),
    }
}

/// `saveWithId` d'une moitié de coffre double (`minecraft:chest`, 27 slots).
/// `meta_pos` est la clé canonique du `ChestState` fusionné (métadonnées 54
/// slots) ; `offset` = 0 pour la moitié ouest, 27 pour l'est. `LootTable` /
/// `LootTableSeed` ne sont écrits que sur la moitié ouest pour ne pas doubler
/// le tirage (un coffre de structure à table de butin porte un seul tirage
/// pour les 54 slots).
fn chest_half_to_nbt(
    pos: Pos,
    meta_pos: Pos,
    state: &super::ChestState,
    offset: usize,
) -> AnvilTag {
    let mut tag = block_entity_base("minecraft:chest", pos);
    if offset == 0 {
        write_loot_table(&mut tag, state.loot_table, state.loot_table_seed);
    }
    let end = (offset + super::CHEST_SLOTS).min(state.slots.len());
    tag.set(
        "Items",
        items_to_nbt_offset(meta_pos, offset, &state.slots[offset..end]),
    );
    tag
}

/// Remplace le `nbt` des deux moitiés d'un coffre double dans la palette d'un
/// template capturé (`StructureTemplate.fillFromWorld` n'a qu'une clé de
/// registre canonique et un seul état fusionné 54 slots).
fn capture_double_chest_nbt(
    world: &crate::world::world::World,
    start: (i32, i32, i32),
    template: &mut StructureTemplate,
) {
    let Some(palette) = template.palettes.first_mut() else {
        return;
    };
    for info in palette.iter_mut() {
        let x = start.0 + info.pos.0;
        let y = start.1 + info.pos.1;
        let z = start.2 + info.pos.2;
        let block = crate::world::block::block_of_state(info.state);
        if !super::chest::is_chest_block(block) {
            continue;
        }
        let pos = (x, y, z);
        let partner = super::chest::find_partner(pos, |nx, ny, nz| {
            world.get_block_world(nx, ny, nz)
        });
        let Some(partner) = partner else {
            continue;
        };
        let canonical = super::chest::canonical_pos(pos, Some(partner));
        let Some(BlockEntity::Chest(state)) = super::get(canonical) else {
            continue;
        };
        if !state.double {
            continue;
        }
        let west = pos.0 <= partner.0;
        let offset = if west { 0 } else { super::CHEST_SLOTS };
        let tag = chest_half_to_nbt(pos, canonical, &state, offset);
        info.nbt = Some(anvil_to_gen(&tag));
    }
}

fn int_field(tag: &AnvilTag, key: &str, default: i32) -> i32 {
    tag.get(key).and_then(tag_i32).unwrap_or(default)
}

fn tag_i32(tag: &AnvilTag) -> Option<i32> {
    match tag {
        AnvilTag::Byte(v) => Some(i32::from(*v)),
        AnvilTag::Short(v) => Some(i32::from(*v)),
        AnvilTag::Int(v) => Some(*v),
        AnvilTag::Long(v) => Some(*v as i32),
        _ => None,
    }
}

fn loot_table_of(tag: &AnvilTag) -> Option<u16> {
    tag.get("LootTable")
        .and_then(|tag| tag.as_str())
        .and_then(crate::minecraft_data::loot::index_of)
}

fn loot_table_tag(index: Option<u16>) -> Option<(&'static str, AnvilTag)> {
    index
        .and_then(crate::minecraft_data::loot::table_name)
        .map(|name| ("LootTable", AnvilTag::String(format!("minecraft:{name}"))))
}

fn loot_table_seed_of(tag: &AnvilTag) -> i64 {
    tag.get("LootTableSeed")
        .and_then(|t| {
            t.as_i64()
                .or_else(|| t.as_i32().map(i64::from))
                .or_else(|| t.as_i16().map(i64::from))
                .or_else(|| t.as_i8().map(i64::from))
        })
        .unwrap_or(0)
}

/// Écrit `LootTable` et, si non nulle, `LootTableSeed`
/// (`RandomizableContainerBlockEntity.trySaveLootTable`).
fn write_loot_table(tag: &mut AnvilTag, index: Option<u16>, seed: i64) {
    if let Some((key, value)) = loot_table_tag(index) {
        tag.set(key, value);
        if seed != 0 {
            tag.set("LootTableSeed", AnvilTag::Long(seed));
        }
    }
}

/// Base d'un compound `saveWithId` (`id`, `x`, `y`, `z`).
fn block_entity_base(id: &str, pos: Pos) -> AnvilTag {
    AnvilTag::Compound(vec![
        ("id".to_string(), AnvilTag::String(id.to_string())),
        ("x".to_string(), AnvilTag::Int(pos.0)),
        ("y".to_string(), AnvilTag::Int(pos.1)),
        ("z".to_string(), AnvilTag::Int(pos.2)),
    ])
}

/// `BlockEntity.saveWithId()` d'un block entity moteur, pour un template.
///
/// `block_id` est le bloc du monde à `pos` (il choisit `furnace`/`smoker`/
/// `blast_furnace`, `campfire`/`soul_campfire`, capteur calibré). `None` si la
/// pile d'items n'est pas identifiable. Pour un coffre double, seul l'état
/// canonique (ouest, 27 slots) est sérialisé ici ; le template complet est
/// capturé par [`save_structure_at`] (deux moitiés).
pub fn block_entity_to_nbt(pos: Pos, be: &BlockEntity, block_id: u16) -> Option<AnvilTag> {
    let block = crate::minecraft_data::block_name(block_id);
    let mut tag = match be {
        BlockEntity::Chest(state) => {
            // `pos` est la clé canonique (ouest) : pour un double coffre on
            // émet la moitié ouest (27 slots) ; `save_structure_at` remplit en
            // plus la moitié est à sa position dans le template (voir
            // [`capture_double_chest_nbt`]).
            let mut tag = block_entity_base("minecraft:chest", pos);
            write_loot_table(&mut tag, state.loot_table, state.loot_table_seed);
            if state.double {
                tag.set(
                    "Items",
                    items_to_nbt_offset(pos, 0, &state.slots[..super::CHEST_SLOTS]),
                );
            } else {
                tag.set(
                    "Items",
                    items_to_nbt(pos, &state.slots[..super::CHEST_SLOTS]),
                );
            }
            tag
        }
        BlockEntity::Barrel(state) => {
            let mut tag = block_entity_base("minecraft:barrel", pos);
            write_loot_table(&mut tag, state.loot_table, state.loot_table_seed);
            tag.set("Items", items_to_nbt(pos, &state.slots));
            tag
        }
        BlockEntity::Hopper(state) => {
            let mut tag = block_entity_base("minecraft:hopper", pos);
            tag.set("TransferCooldown", AnvilTag::Int(state.cooldown));
            tag.set("Items", items_to_nbt(pos, &state.slots));
            tag
        }
        BlockEntity::Furnace(state) => {
            use crate::container::furnace::FurnaceKind;
            let id = match state.kind {
                FurnaceKind::BlastFurnace => "minecraft:blast_furnace",
                FurnaceKind::Smoker => "minecraft:smoker",
                // État par défaut d'une variante : le bloc posé tranche
                // (`furnace` / `smoker` / `blast_furnace`).
                FurnaceKind::Furnace => match block {
                    "blast_furnace" => "minecraft:blast_furnace",
                    "smoker" => "minecraft:smoker",
                    _ => "minecraft:furnace",
                },
            };
            let mut tag = block_entity_base(id, pos);
            tag.set("BurnTime", AnvilTag::Int(state.lit_time));
            tag.set("CookTime", AnvilTag::Int(state.cooking_progress));
            tag.set("CookTimeTotal", AnvilTag::Int(state.cooking_total_time));
            tag.set("Items", items_to_nbt(pos, &state.slots));
            tag
        }
        BlockEntity::Sign(state) => super::sign::to_anvil(None, state, pos.0, pos.1, pos.2),
        BlockEntity::Campfire(state) => {
            let id = if block == "soul_campfire" {
                "minecraft:soul_campfire"
            } else {
                "minecraft:campfire"
            };
            super::campfire::to_anvil(None, state, id, pos.0, pos.1, pos.2)
        }
        BlockEntity::Dispenser(state) => {
            let id = if state.dropper {
                "minecraft:dropper"
            } else {
                "minecraft:dispenser"
            };
            let mut tag = block_entity_base(id, pos);
            write_loot_table(&mut tag, state.loot_table, state.loot_table_seed);
            tag.set("Items", items_to_nbt(pos, &state.slots));
            tag
        }
        BlockEntity::Spawner(state) => {
            let mut tag = block_entity_base("minecraft:mob_spawner", pos);
            if let Some(entity) = state.entity {
                let name = entity.name();
                let id = if name.starts_with("minecraft:") {
                    name.to_string()
                } else {
                    format!("minecraft:{name}")
                };
                tag.set(
                    "SpawnData",
                    AnvilTag::Compound(vec![(
                        "entity".to_string(),
                        AnvilTag::Compound(vec![("id".to_string(), AnvilTag::String(id))]),
                    )]),
                );
            }
            for (key, value) in [
                ("Delay", state.spawn_delay),
                ("MinSpawnDelay", state.min_spawn_delay),
                ("MaxSpawnDelay", state.max_spawn_delay),
                ("SpawnCount", state.spawn_count),
                ("MaxNearbyEntities", state.max_nearby_entities),
                ("RequiredPlayerRange", state.required_player_range),
                ("SpawnRange", state.spawn_range),
            ] {
                tag.set(key, AnvilTag::Int(value));
            }
            let items = state
                .potentials
                .iter()
                .map(|p| {
                    let entity = match p.entity {
                        Some(kind) => {
                            let name = kind.name();
                            let id = if name.starts_with("minecraft:") {
                                name.to_string()
                            } else {
                                format!("minecraft:{name}")
                            };
                            AnvilTag::Compound(vec![(
                                "id".to_string(),
                                AnvilTag::String(id),
                            )])
                        }
                        None => AnvilTag::Compound(Vec::new()),
                    };
                    AnvilTag::Compound(vec![
                        ("weight".to_string(), AnvilTag::Int(p.weight)),
                        (
                            "data".to_string(),
                            AnvilTag::Compound(vec![("entity".to_string(), entity)]),
                        ),
                    ])
                })
                .collect();
            tag.set(
                "SpawnPotentials",
                AnvilTag::List {
                    elem_type: 10,
                    items,
                },
            );
            tag
        }
        BlockEntity::Beacon(state) => {
            let mut tag = block_entity_base("minecraft:beacon", pos);
            tag.set("Levels", AnvilTag::Int(state.levels));
            tag.set("Primary", AnvilTag::Int(state.primary.unwrap_or(-1)));
            tag.set("Secondary", AnvilTag::Int(state.secondary.unwrap_or(-1)));
            tag
        }
        BlockEntity::Conduit(state) => {
            let mut tag = block_entity_base("minecraft:conduit", pos);
            if let Some(uuid) = state.destroy_target_uuid {
                tag.set("Target", AnvilTag::IntArray(uuid.to_vec()));
            }
            tag
        }
        BlockEntity::Banner(state) => {
            let mut tag = block_entity_base("minecraft:banner", pos);
            // `BannerBlockEntity.saveAdditional` : `Patterns` seulement si la
            // liste existe ; une bannière unie n'écrit aucune clé.
            if !state.patterns.is_empty() {
                tag.set(
                    "Patterns",
                    AnvilTag::List {
                        elem_type: 10,
                        items: state
                            .patterns
                            .iter()
                            .map(|pattern| {
                                AnvilTag::Compound(vec![
                                    (
                                        "Pattern".to_string(),
                                        AnvilTag::String(pattern.pattern.clone()),
                                    ),
                                    ("Color".to_string(), AnvilTag::Int(pattern.color as i32)),
                                ])
                            })
                            .collect(),
                    },
                );
            }
            tag
        }
        BlockEntity::Structure(state) => gen_to_anvil(&state.to_nbt()),
        BlockEntity::ChiseledBookShelf(state) => {
            let mut tag = block_entity_base("minecraft:chiseled_bookshelf", pos);
            tag.set("Items", items_to_nbt(pos, &state.slots));
            // `saveAdditional` écrit toujours le slot (même -1).
            tag.set(
                "last_interacted_slot",
                AnvilTag::Int(state.last_interacted_slot),
            );
            tag
        }
        BlockEntity::DecoratedPot(state) => {
            let mut tag = block_entity_base("minecraft:decorated_pot", pos);
            tag.set("sherds", state.to_nbt());
            tag
        }
        BlockEntity::Brushable(state) => state.to_anvil(pos, "minecraft:brushable_block"),
        BlockEntity::Skull(state) => super::skull::SkullState::to_anvil(
            None,
            state,
            pos.0,
            pos.1,
            pos.2,
        ),
        BlockEntity::Jukebox(state) => super::jukebox::JukeboxState::to_anvil(
            None,
            state,
            state.meta.as_ref(),
            pos.0,
            pos.1,
            pos.2,
        ),
        BlockEntity::Bell(_) => block_entity_base("minecraft:bell", pos),
        BlockEntity::EnchantingTable(state) => {
            super::enchanting_table::EnchantingTableState::to_anvil(
                None,
                state,
                pos.0,
                pos.1,
                pos.2,
            )
        }
        BlockEntity::Jigsaw(state) => super::jigsaw::JigsawState::to_anvil(
            None,
            state,
            pos.0,
            pos.1,
            pos.2,
        ),
        BlockEntity::Bed(_) => super::bed::BedState::to_anvil(None, pos.0, pos.1, pos.2),
        BlockEntity::Comparator(state) => super::comparator::ComparatorState::to_anvil(
            None,
            state,
            pos.0,
            pos.1,
            pos.2,
        ),
        BlockEntity::DaylightDetector(_) => {
            super::markers::DaylightDetectorState::to_anvil(None, pos.0, pos.1, pos.2)
        }
        BlockEntity::EndPortal(_) => {
            super::markers::EndPortalState::to_anvil(None, pos.0, pos.1, pos.2)
        }
        BlockEntity::SculkSensor(state) => {
            let id = if block == "calibrated_sculk_sensor" {
                "minecraft:calibrated_sculk_sensor"
            } else {
                "minecraft:sculk_sensor"
            };
            let mut tag = block_entity_base(id, pos);
            tag.set(
                "last_vibration_frequency",
                AnvilTag::Int(state.last_frequency),
            );
            let mut listener = AnvilTag::Compound(Vec::new());
            listener.set("event_delay", AnvilTag::Int(state.travel_ticks));
            tag.set("listener", listener);
            tag
        }
        BlockEntity::SculkShrieker(state) => {
            let mut tag = block_entity_base("minecraft:sculk_shrieker", pos);
            tag.set("warning_level", AnvilTag::Int(state.warning_level));
            let mut listener = AnvilTag::Compound(Vec::new());
            listener.set("event_delay", AnvilTag::Int(state.travel_ticks));
            tag.set("listener", listener);
            tag
        }
        BlockEntity::SculkCatalyst(state) => {
            let mut tag = block_entity_base("minecraft:sculk_catalyst", pos);
            state.save_nbt(&mut tag, 0);
            tag
        }
        // `LecternBlockEntity.saveAdditional` : `Book` (`ItemStack.save` sans
        // `Slot`) et `Page` seulement si un livre est posé.
        BlockEntity::Lectern(state) => {
            let mut tag = block_entity_base("minecraft:lectern", pos);
            if !state.book.is_empty() {
                let name = stack_name(&state.book).unwrap_or("written_book");
                let mut book = AnvilTag::Compound(vec![
                    (
                        "id".to_string(),
                        AnvilTag::String(format!("minecraft:{name}")),
                    ),
                    (
                        "Count".to_string(),
                        AnvilTag::Byte(state.book.count.min(127) as i8),
                    ),
                ]);
                if let Some(meta) = &state.meta {
                    let mut meta_tag = AnvilTag::Compound(Vec::new());
                    meta.write_to_nbt(&mut meta_tag);
                    if matches!(&meta_tag, AnvilTag::Compound(entries) if !entries.is_empty()) {
                        book.set("tag", meta_tag);
                    }
                }
                tag.set("Book", book);
                tag.set("Page", AnvilTag::Int(state.page));
            }
            tag
        }
        // `ShulkerBoxBlockEntity.saveAdditional` : `LootTable` (et pas
        // `Items`) si une table est en attente, sinon `Items` + `CustomName`.
        BlockEntity::ShulkerBox(state) => {
            let mut tag = block_entity_base("minecraft:shulker_box", pos);
            // `BaseContainerBlockEntity.saveAdditional` : `Lock` d'abord.
            state.lock.add_to_anvil(&mut tag);
            if state.loot_table.is_some() {
                write_loot_table(&mut tag, state.loot_table, state.loot_table_seed);
            } else {
                tag.set("Items", items_to_nbt(pos, &state.slots));
            }
            if let Some(name) = &state.custom_name {
                tag.set(
                    "CustomName",
                    AnvilTag::String(crate::minecraft_data::component_json_text(name)),
                );
            }
            tag
        }
    };
    // `BaseContainerBlockEntity.saveAdditional` : `lockKey.addToTag(tag)`
    // (n'écrit `Lock` que si non vide, retire l'ancien sinon).
    let nameable_side = matches!(
        be.kind(),
        super::BlockEntityKind::Chest
            | super::BlockEntityKind::Barrel
            | super::BlockEntityKind::Hopper
            | super::BlockEntityKind::Furnace
            | super::BlockEntityKind::Dispenser
            | super::BlockEntityKind::Dropper
            | super::BlockEntityKind::Beacon
    );
    if nameable_side || matches!(be.kind(), super::BlockEntityKind::ShulkerBox) {
        match super::lock_code_of_be(pos, be) {
            Some(lock) => {
                if tag.get("Lock").and_then(|t| t.as_str()) != Some(lock.key.as_str()) {
                    tag.remove("Lock");
                    lock.add_to_anvil(&mut tag);
                }
            }
            None => {
                tag.remove("Lock");
            }
        }
    }
    // `CustomName` latéral des conteneurs `Copy` (la boîte de shulker l'écrit
    // déjà depuis son état dans la branche ci-dessus).
    if nameable_side {
        match super::container_custom_name(pos) {
            Some(name) => {
                tag.set(
                    "CustomName",
                    AnvilTag::String(crate::minecraft_data::component_json_text(&name)),
                );
            }
            None => {
                tag.remove("CustomName");
            }
        }
    }
    // `saveWithId` place toujours l'id en premier ; `state.to_nbt()` le porte
    // déjà, mais on garantit l'ordre pour les compounds reconstruits.
    if tag.get("id").is_none() {
        tag.set("id", AnvilTag::String("minecraft:unknown".to_string()));
    }
    Some(tag)
}

/// Lit `Items` en piles moteur + métadonnées par slot.
fn read_items(tag: &AnvilTag) -> Vec<(usize, ItemStack, Option<crate::minecraft_data::ItemMeta>)> {
    let mut out = Vec::new();
    for item in tag
        .get("Items")
        .and_then(|tag| tag.as_list())
        .unwrap_or(&[])
    {
        let Some(id) = item.get("id").and_then(|tag| tag.as_str()) else {
            continue;
        };
        let short = id.strip_prefix("minecraft:").unwrap_or(id);
        let count = int_field(item, "Count", 1).clamp(0, u8::MAX as i32) as u8;
        if count == 0 {
            continue;
        }
        let slot = int_field(item, "Slot", 0).max(0) as usize;
        let mut stack = if let Some(block) = crate::minecraft_data::id_by_name(short) {
            ItemStack::new(block, count)
        } else {
            let Some(item_id) =
                crate::minecraft_data::item_id_by_name(short).and_then(|id| u16::try_from(id).ok())
            else {
                continue;
            };
            ItemStack::new_item(item_id, count)
        };
        stack.damage = int_field(item, "Damage", 0).clamp(0, u16::MAX as i32) as u16;
        // `ItemStack.save` imbrique les métadonnées dans `tag` ; certaines
        // versions les écrivent à la racine (`java_import::item_meta`).
        let meta_tag = item.get("tag").unwrap_or(item);
        let meta = crate::minecraft_data::ItemMeta::from_nbt(meta_tag);
        if stack.damage == 0 && meta.damage > 0 {
            stack.damage = meta.damage.clamp(0, u16::MAX as i32) as u16;
        }
        out.push((slot, stack, (!meta.is_empty()).then_some(meta)));
    }
    out
}

/// Écrit les piles lues (et leurs `ItemMeta`) dans les slots du block entity.
/// Les tableaux `slots` sont les tableaux moteur (taille fixe).
fn apply_items(
    pos: Pos,
    slots: &mut [ItemStack],
    items: &[(usize, ItemStack, Option<crate::minecraft_data::ItemMeta>)],
) {
    let mut metas: Vec<Option<crate::minecraft_data::ItemMeta>> = vec![None; slots.len()];
    for (slot, stack, meta) in items {
        if let Some(target) = slots.get_mut(*slot) {
            *target = *stack;
            if let Some(slot_meta) = metas.get_mut(*slot) {
                *slot_meta = meta.clone();
            }
        }
    }
    crate::container::store_block_entity_meta(pos, metas);
}

fn read_patterns(tag: &AnvilTag) -> Vec<crate::minecraft_data::BannerPatternInstance> {
    tag.get("Patterns")
        .and_then(|tag| tag.as_list())
        .unwrap_or(&[])
        .iter()
        .filter_map(|entry| {
            let pattern = entry.get("Pattern").and_then(|tag| tag.as_str())?;
            if pattern.is_empty() {
                return None;
            }
            // `DyeColor.byId` : `ByIdMap.continuous(..., ZERO)` → toute valeur
            // hors 0..15 retombe sur la couleur 0 (blanc), pas sur 15.
            let raw_color = int_field(entry, "Color", 0);
            let color = u8::try_from(raw_color)
                .ok()
                .filter(|c| *c < 16)
                .unwrap_or(0);
            Some(crate::minecraft_data::BannerPatternInstance::new(
                pattern, color,
            ))
        })
        .collect()
}

fn potion_kind_from_base(base: &str) -> Option<crate::container::brewing::PotionKind> {
    use crate::container::brewing::PotionKind;
    Some(match base {
        "water" => PotionKind::Water,
        "mundane" => PotionKind::Mundane,
        "thick" => PotionKind::Thick,
        "awkward" => PotionKind::Awkward,
        "night_vision" => PotionKind::NightVision,
        "invisibility" => PotionKind::Invisibility,
        "leaping" => PotionKind::Leaping,
        "slowness" => PotionKind::Slowness,
        "swiftness" => PotionKind::Swiftness,
        "healing" => PotionKind::Healing,
        "harming" => PotionKind::Harming,
        "poison" => PotionKind::Poison,
        "regeneration" => PotionKind::Regeneration,
        "fire_resistance" => PotionKind::FireResistance,
        "water_breathing" => PotionKind::WaterBreathing,
        "strength" => PotionKind::Strength,
        "weakness" => PotionKind::Weakness,
        "luck" => PotionKind::Luck,
        "slow_falling" => PotionKind::SlowFalling,
        "turtle_master" => PotionKind::TurtleMaster,
        _ => return None,
    })
}

fn potion_base_java_name(kind: crate::container::brewing::PotionKind) -> &'static str {
    use crate::container::brewing::PotionKind;
    match kind {
        PotionKind::Water => "water",
        PotionKind::Mundane => "mundane",
        PotionKind::Thick => "thick",
        PotionKind::Awkward => "awkward",
        PotionKind::NightVision => "night_vision",
        PotionKind::Invisibility => "invisibility",
        PotionKind::Leaping => "leaping",
        PotionKind::Slowness => "slowness",
        PotionKind::Swiftness => "swiftness",
        PotionKind::Healing => "healing",
        PotionKind::Harming => "harming",
        PotionKind::Poison => "poison",
        PotionKind::Regeneration => "regeneration",
        PotionKind::FireResistance => "fire_resistance",
        PotionKind::WaterBreathing => "water_breathing",
        PotionKind::Strength => "strength",
        PotionKind::Weakness => "weakness",
        PotionKind::Luck => "luck",
        PotionKind::SlowFalling => "slow_falling",
        PotionKind::TurtleMaster => "turtle_master",
    }
}

/// Nom enregistré Vanilla (`PotionUtils.getPotion(stack)` → `Potion.getName`).
fn potion_java_name(potion: crate::container::brewing::BrewedPotion) -> String {
    use crate::container::brewing::{has_long, has_strong, PotionVariant};
    let base = potion_base_java_name(potion.kind);
    match potion.variant {
        PotionVariant::Normal => base.to_string(),
        PotionVariant::Long if has_long(potion.kind) => format!("long_{base}"),
        PotionVariant::Strong if has_strong(potion.kind) => format!("strong_{base}"),
        _ => base.to_string(),
    }
}

/// `PotionUtils.getPotion(stack)` : nom `<prefix>_<base>` (namespace retiré)
/// + forme d'item (`potion`/`splash_potion`/`lingering_potion`). `None` si
/// l'identifiant est inconnu (`Potions.EMPTY` n'a pas d'équivalent moteur).
fn brewed_potion_from_item(
    stack: ItemStack,
    meta: Option<&crate::minecraft_data::ItemMeta>,
) -> Option<crate::container::brewing::BrewedPotion> {
    use crate::container::brewing::{has_long, has_strong, PotionVariant};
    let form = crate::container::brewing::potion_form(stack)?;
    let raw = meta.and_then(|m| m.potion.as_deref()).unwrap_or("water");
    let raw = raw.strip_prefix("minecraft:").unwrap_or(raw);
    let (variant, base) = if let Some(rest) = raw.strip_prefix("long_") {
        (PotionVariant::Long, rest)
    } else if let Some(rest) = raw.strip_prefix("strong_") {
        (PotionVariant::Strong, rest)
    } else {
        (PotionVariant::Normal, raw)
    };
    let kind = potion_kind_from_base(base)?;
    if variant == PotionVariant::Long && !has_long(kind) {
        return None;
    }
    if variant == PotionVariant::Strong && !has_strong(kind) {
        return None;
    }
    Some(crate::container::brewing::BrewedPotion {
        kind,
        variant,
        form,
    })
}

/// `BrewingStandBlockEntity.load` (`Items` 5 slots, `BrewTime` Short, `Fuel`
/// Byte) : reconstruit un `BrewingState` depuis le compound Anvil d'un
/// template ou d'un bloc de commande `/data`. `CustomName` n'est pas porté
/// par `BrewingState` (écart documenté).
pub fn brewing_state_from_anvil(
    tag: &AnvilTag,
) -> Option<crate::container::brewing::BrewingState> {
    use crate::container::brewing::BrewingState;
    let mut state = BrewingState::new();
    for (slot, stack, meta) in read_items(tag) {
        match slot {
            0..=2 => {
                if crate::container::brewing::is_glass_bottle(stack) {
                    state.set_glass_bottle(slot, true);
                } else if let Some(potion) = brewed_potion_from_item(stack, meta.as_ref()) {
                    let extras = meta
                        .as_ref()
                        .map(crate::container::brewing::PotionExtras::from_meta)
                        .unwrap_or_default();
                    state.set_bottle_with_extras(slot, Some(potion), extras);
                }
            }
            3 => {
                state.ingredient = stack;
                state.ingredient_meta = meta;
            }
            4 => {
                state.fuel = stack;
                state.fuel_meta = meta;
            }
            _ => {}
        }
    }
    state.brew_time = int_field(tag, "BrewTime", 0).clamp(0, i16::MAX as i32) as u32;
    state.fuel_uses = int_field(tag, "Fuel", 0).clamp(0, 127) as u32;
    Some(state)
}

/// `BrewingStandBlockEntity.saveAdditional` : `id`, coordonnées, `Items` (5
/// slots : `0..=2` fioles avec `tag.Potion`, `3` ingrédient, `4` carburant),
/// `BrewTime` (Short) et `Fuel` (Byte). Utilisé par `fillFromWorld`/templates.
pub fn brewing_stand_to_anvil(
    pos: Pos,
    state: &crate::container::brewing::BrewingState,
) -> AnvilTag {
    let mut tag = block_entity_base("minecraft:brewing_stand", pos);
    let mut items: Vec<AnvilTag> = Vec::new();
    for slot in 0..5 {
        let stack = state.slot_stack(slot);
        if stack.is_empty() {
            continue;
        }
        let meta = state.slot_meta(slot);
        let mut item = super::brushable::item_stack_to_anvil(&stack, meta.as_ref(), None);
        item.set("Slot", AnvilTag::Byte(slot as i8));
        items.push(item);
    }
    tag.set(
        "Items",
        AnvilTag::List {
            elem_type: 10,
            items,
        },
    );
    tag.set(
        "BrewTime",
        AnvilTag::Short(state.brew_time.min(i16::MAX as u32) as i16),
    );
    tag.set("Fuel", AnvilTag::Byte(state.fuel_uses.min(127) as i8));
    // `BaseContainerBlockEntity.saveAdditional` : `Lock` et `CustomName` du
    // verrou/nom latéraux.
    tag.remove("Lock");
    if let Some(lock) = super::side_lock_code(pos) {
        lock.add_to_anvil(&mut tag);
    }
    match super::container_custom_name(pos) {
        Some(name) => {
            tag.set(
                "CustomName",
                AnvilTag::String(crate::minecraft_data::component_json_text(&name)),
            );
        }
        None => {
            tag.remove("CustomName");
        }
    }
    tag
}

/// `CustomName` texte brut d'un compound Anvil (`Component.Serializer` →
/// texte lisible), pour les types dont le nom vit dans la table latérale.
pub fn custom_name_from_anvil(tag: &AnvilTag) -> Option<String> {
    tag.get("CustomName")
        .and_then(|t| t.as_str())
        .map(crate::minecraft_data::component_plain_text)
        .filter(|name| !name.is_empty())
}

/// `BlockEntity.load` d'un compound Anvil capturé dans un template.
///
/// `block_id` est le bloc **posé** à `pos` (couleur de bannière, variantes de
/// four/campfire, etc.). `None` pour un id inconnu du moteur.
pub fn block_entity_from_nbt(pos: Pos, tag: &AnvilTag, block_id: u16) -> Option<BlockEntity> {
    let id = tag.get("id").and_then(|tag| tag.as_str())?;
    let items = read_items(tag);
    let block = crate::minecraft_data::block_name(block_id);
    let be = match id {
        "minecraft:chest" => {
            let mut state = super::ChestState::single();
            apply_items(pos, &mut state.slots[..super::CHEST_SLOTS], &items);
            state.loot_table = loot_table_of(tag);
            state.loot_table_seed = loot_table_seed_of(tag);
            BlockEntity::Chest(state)
        }
        "minecraft:barrel" => {
            let mut state = super::BarrelState::single();
            apply_items(pos, &mut state.slots, &items);
            state.loot_table = loot_table_of(tag);
            state.loot_table_seed = loot_table_seed_of(tag);
            BlockEntity::Barrel(state)
        }
        "minecraft:hopper" => {
            let mut state = super::HopperState::default();
            apply_items(pos, &mut state.slots, &items);
            state.cooldown = int_field(tag, "TransferCooldown", 0);
            BlockEntity::Hopper(state)
        }
        "minecraft:furnace" | "minecraft:blast_furnace" | "minecraft:smoker" => {
            use crate::container::furnace::FurnaceKind;
            // L'id NBT (et à défaut le bloc posé) choisit la variante
            // (`furnace` / `smoker` / `blast_furnace`).
            let kind = FurnaceKind::from_name(id)
                .or_else(|| FurnaceKind::from_name(block))
                .unwrap_or_default();
            let mut state = crate::container::furnace::FurnaceState::new(kind);
            apply_items(pos, &mut state.slots, &items);
            state.lit_time = int_field(tag, "BurnTime", 0);
            state.cooking_progress = int_field(tag, "CookTime", 0);
            state.cooking_total_time =
                int_field(tag, "CookTimeTotal", kind.default_cook_time());
            BlockEntity::Furnace(state)
        }
        "minecraft:sign" | "minecraft:hanging_sign" => {
            // `from_anvil` lit déjà l'id : `minecraft:hanging_sign` active
            // `state.hanging` (panneau suspendu).
            BlockEntity::Sign(super::sign::from_anvil(tag))
        }
        "minecraft:campfire" | "minecraft:soul_campfire" => {
            let mut state = super::CampfireState::new(block == "soul_campfire" || block == "campfire");
            apply_items(pos, &mut state.slots, &items);
            for (slot, value) in tag
                .get("CookingTimes")
                .and_then(|tag| tag.as_list())
                .unwrap_or(&[])
                .iter()
                .enumerate()
            {
                if let Some(target) = state.cooking_progress.get_mut(slot) {
                    *target = tag_i32(value).unwrap_or(0);
                }
            }
            for (slot, value) in tag
                .get("CookingTotalTimes")
                .and_then(|tag| tag.as_list())
                .unwrap_or(&[])
                .iter()
                .enumerate()
            {
                if let Some(target) = state.cooking_time.get_mut(slot) {
                    *target = tag_i32(value).unwrap_or(0);
                }
            }
            BlockEntity::Campfire(state)
        }
        "minecraft:dispenser" | "minecraft:dropper" => {
            let mut state = super::DispenserState::new(id == "minecraft:dropper");
            apply_items(pos, &mut state.slots, &items);
            state.loot_table = loot_table_of(tag);
            state.loot_table_seed = loot_table_seed_of(tag);
            BlockEntity::Dispenser(state)
        }
        "minecraft:mob_spawner" => {
            let mut state = super::SpawnerState::default();
            state.spawn_delay = int_field(tag, "Delay", 20);
            state.min_spawn_delay = int_field(tag, "MinSpawnDelay", 200);
            state.max_spawn_delay = int_field(tag, "MaxSpawnDelay", 800);
            state.spawn_count = int_field(tag, "SpawnCount", 4);
            state.max_nearby_entities = int_field(tag, "MaxNearbyEntities", 6);
            state.required_player_range = int_field(tag, "RequiredPlayerRange", 16);
            state.spawn_range = int_field(tag, "SpawnRange", 4);
            state.entity = tag
                .get("SpawnData")
                .and_then(|tag| tag.get("entity"))
                .and_then(|tag| tag.get("id"))
                .and_then(|tag| tag.as_str())
                .and_then(crate::entity::registry::MobKind::from_name);
            state.potentials = tag
                .get("SpawnPotentials")
                .and_then(|tag| tag.as_list())
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| {
                            let data = item.get("data").or_else(|| item.get("Data"))?;
                            let weight = item
                                .get("weight")
                                .or_else(|| item.get("Weight"))
                                .and_then(tag_i32)
                                .unwrap_or(1)
                                .clamp(0, i32::MAX);
                            let entity = data
                                .get("entity")
                                .and_then(|entity| entity.get("id"))
                                .and_then(|id| id.as_str())
                                .and_then(crate::entity::registry::MobKind::from_name);
                            Some(super::spawner::SpawnPotential { entity, weight })
                        })
                        .collect()
                })
                .unwrap_or_default();
            BlockEntity::Spawner(state)
        }
        "minecraft:beacon" => {
            let mut state = super::BeaconState::default();
            state.levels = int_field(tag, "Levels", 0).clamp(0, super::beacon::MAX_LEVELS);
            state.primary = tag
                .get("Primary")
                .and_then(tag_i32)
                .and_then(super::beacon::valid_effect);
            state.secondary = tag
                .get("Secondary")
                .and_then(tag_i32)
                .and_then(super::beacon::valid_effect);
            BlockEntity::Beacon(state)
        }
        "minecraft:conduit" => {
            let mut state = super::ConduitState::default();
            state.destroy_target_uuid = match tag.get("Target") {
                Some(AnvilTag::IntArray(v)) if v.len() == 4 => Some([v[0], v[1], v[2], v[3]]),
                _ => None,
            };
            BlockEntity::Conduit(state)
        }
        "minecraft:skull" => BlockEntity::Skull(super::skull::SkullState::from_nbt(tag)),
        "minecraft:jukebox" => {
            BlockEntity::Jukebox(super::jukebox::JukeboxState::from_anvil(tag).0)
        }
        "minecraft:bell" => BlockEntity::Bell(super::bell::BellState::new()),
        "minecraft:lectern" => {
            let mut state = super::LecternState::new();
            if let Some((stack, meta)) = tag
                .get("Book")
                .and_then(super::brushable::item_stack_from_anvil)
            {
                if !stack.is_empty() {
                    state.set_book(stack, meta);
                }
            }
            state.page = state.clamp_page(int_field(tag, "Page", 0));
            BlockEntity::Lectern(state)
        }
        "minecraft:sculk_catalyst" => {
            let mut state = super::sculk_catalyst::SculkCatalystState::default();
            state.load_nbt(tag, 0);
            BlockEntity::SculkCatalyst(state)
        }
        "minecraft:enchanting_table" => BlockEntity::EnchantingTable(
            super::enchanting_table::EnchantingTableState::from_anvil(tag),
        ),
        "minecraft:jigsaw" => {
            BlockEntity::Jigsaw(super::jigsaw::JigsawState::from_anvil(tag))
        }
        "minecraft:bed" => BlockEntity::Bed(super::bed::BedState::new(
            super::bed::color_from_block_id(block_id).unwrap_or(0),
        )),
        "minecraft:comparator" => {
            BlockEntity::Comparator(super::comparator::ComparatorState::from_anvil(tag))
        }
        "minecraft:daylight_detector" => {
            BlockEntity::DaylightDetector(super::markers::DaylightDetectorState::new())
        }
        "minecraft:end_portal" => {
            BlockEntity::EndPortal(super::markers::EndPortalState::new())
        }
        "minecraft:banner" => BlockEntity::Banner(super::BannerState {
            base_color: super::banner::base_color_of_block(block_id).unwrap_or(0),
            patterns: read_patterns(tag),
            custom_name: tag
                .get("CustomName")
                .and_then(|t| t.as_str())
                .map(crate::minecraft_data::component_plain_text),
        }),
        "minecraft:structure_block" => {
            BlockEntity::Structure(StructureState::from_nbt(&anvil_to_gen(tag)))
        }
        "minecraft:sculk_sensor" | "minecraft:calibrated_sculk_sensor" => {
            let mut state = super::sculk_sensor::SculkSensorState::default();
            state.last_frequency = int_field(tag, "last_vibration_frequency", 0).clamp(0, 15);
            BlockEntity::SculkSensor(state)
        }
        "minecraft:sculk_shrieker" => {
            let mut state = super::sculk_shrieker::SculkShriekerState::default();
            state.warning_level = int_field(tag, "warning_level", 0)
                .clamp(0, super::sculk_shrieker::MAX_WARNING_LEVEL);
            BlockEntity::SculkShrieker(state)
        }
        "minecraft:chiseled_bookshelf" => {
            let mut state = super::ChiseledBookShelfState::new();
            apply_items(pos, &mut state.slots, &items);
            state.last_interacted_slot = int_field(tag, "last_interacted_slot", -1)
                .clamp(-1, super::BOOKSHELF_SLOTS as i32 - 1);
            BlockEntity::ChiseledBookShelf(state)
        }
        "minecraft:decorated_pot" => {
            BlockEntity::DecoratedPot(super::decorated_pot::Decorations::from_nbt(Some(tag)))
        }
        "minecraft:shulker_box" => {
            let mut state = super::ShulkerBoxState::new();
            apply_items(pos, &mut state.slots, &items);
            state.loot_table = loot_table_of(tag);
            state.loot_table_seed = loot_table_seed_of(tag);
            state.custom_name = tag.get("CustomName").and_then(|t| t.as_str()).map(|raw| {
                crate::minecraft_data::component_plain_text(raw)
            });
            state.lock = super::shulker_box::LockCode::from_anvil(tag);
            BlockEntity::ShulkerBox(state)
        }
        "minecraft:brushable_block" => {
            let mut state = super::brushable::BrushableState::new();
            state.loot_table = tag
                .get("LootTable")
                .and_then(|t| t.as_str())
                .map(super::brushable::normalize_loot_table);
            state.loot_table_seed = tag
                .get("LootTableSeed")
                .and_then(|t| {
                    t.as_i64()
                        .or_else(|| t.as_i32().map(i64::from))
                        .or_else(|| t.as_i16().map(i64::from))
                        .or_else(|| t.as_i8().map(i64::from))
                })
                .unwrap_or(0);
            if state.loot_table.is_none() {
                if let Some(item) = tag.get("item") {
                    if let Some((stack, meta)) = super::brushable::item_stack_from_anvil(item) {
                        state.item = stack;
                        state.item_meta = meta;
                    }
                }
            }
            let hit = int_field(tag, "hit_direction", -1);
            if let Ok(ordinal) = u8::try_from(hit) {
                state.hit_direction = super::brushable::direction_from_ordinal(ordinal);
            }
            BlockEntity::Brushable(state)
        }
        _ => return None,
    };
    // Verrou `Lock` : la boîte de shulker le porte dans son état (branche
    // ci-dessus) ; les autres `BaseContainerBlockEntity` le rangent dans la
    // table latérale par position.
    if matches!(
        be.kind(),
        super::BlockEntityKind::Chest
            | super::BlockEntityKind::Barrel
            | super::BlockEntityKind::Hopper
            | super::BlockEntityKind::Furnace
            | super::BlockEntityKind::Dispenser
            | super::BlockEntityKind::Dropper
            | super::BlockEntityKind::Beacon
    ) {
        let lock = super::LockCode::from_anvil(tag);
        if lock.is_locked() {
            super::store_lock_code(pos, lock);
        } else {
            super::clear_lock_code(pos);
        }
        super::store_container_custom_name(pos, custom_name_from_anvil(tag).as_deref());
    }
    Some(be)
}

// ─────────────── Redstone : `StructureBlock.neighborChanged` ─────────────────
//
// Port de `StructureBlock.neighborChanged`/`trigger` (1.20.1) :
//   `flag = hasNeighborSignal(pos)`, `flag1 = structureBlockEntity.isPowered()`;
//   front montant (flag && !flag1) → `setPowered(true)` puis `trigger` ;
//   front descendant (!flag && flag1) → `setPowered(false)` (aucune action).
// Le `powered` est persisté dans l'état du block entity (`StructureState`).
//
// Le déclenchement effectif (SAVE/LOAD/CORNER) est mis en file : le noyau
// redstone est pur (pas de répertoire de monde), l'app draine la file au tick
// suivant avec son `world_dir` (`take_pending_redstone_triggers`).

/// Action déclenchée par un front montant, avec la position du bloc.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingStructureTrigger {
    pub pos: Pos,
    pub action: StructureRedstoneAction,
}

fn pending_triggers() -> &'static Mutex<Vec<PendingStructureTrigger>> {
    static PENDING: OnceLock<Mutex<Vec<PendingStructureTrigger>>> = OnceLock::new();
    PENDING.get_or_init(|| Mutex::new(Vec::new()))
}

/// `StructureBlock.neighborChanged` côté block entity. Renvoie l'action
/// déclenchée par un **front montant** (`None` sinon).
pub fn redstone_neighbor_changed(pos: Pos, has_signal: bool) -> Option<StructureRedstoneAction> {
    let action = super::with_entity_mut(pos, |be| {
        let BlockEntity::Structure(state) = be else {
            return None;
        };
        if has_signal && !state.powered {
            state.powered = true;
            Some(state.redstone_action())
        } else {
            if !has_signal && state.powered {
                state.powered = false;
            }
            None
        }
    })
    .flatten();
    if let Some(action) = action {
        if action != StructureRedstoneAction::None {
            if let Ok(mut queue) = pending_triggers().lock() {
                // Pas de doublon si la même position a déjà été mise en file
                // pour la même action avant le prochain drainage.
                if !queue.iter().any(|pending| pending.pos == pos && pending.action == action) {
                    queue.push(PendingStructureTrigger { pos, action });
                }
            }
        }
    }
    action
}

/// Actions de redstone en attente (l'app les exécute puis les vide).
pub fn take_pending_redstone_triggers() -> Vec<PendingStructureTrigger> {
    pending_triggers()
        .lock()
        .map(|mut queue| std::mem::take(&mut *queue))
        .unwrap_or_default()
}

/// Vide la file (changement de monde / tests).
pub fn clear_pending_redstone_triggers() {
    if let Ok(mut queue) = pending_triggers().lock() {
        queue.clear();
    }
}

/// Exécute les actions en attente (`StructureBlock.trigger`).
///
/// `root` est le chemin **monde** (`crate::saves::world_path`) : SAVE remplit
/// le template **en mémoire** du dépôt (`saveStructure(false)`, aucune écriture
/// disque), LOAD le place depuis le dépôt ou le disque, CORNER retire le
/// template du dépôt (`unloadStructure` → `StructureTemplateManager.remove`,
/// sans supprimer de fichier disque). Renvoie les positions traitées
/// (diagnostic/tests).
pub fn process_pending_redstone_triggers(
    world: &mut crate::world::world::World,
    root: &Path,
) -> Vec<Pos> {
    process_pending_redstone_triggers_with_entities(world, root, &[])
}

/// Variante de [`process_pending_redstone_triggers`] où SAVE capture aussi
/// les entités vivantes (`saveStructure(false)` → `fillFromWorld`).
pub fn process_pending_redstone_triggers_with_entities(
    world: &mut crate::world::world::World,
    root: &Path,
    entities: &[StructureEntityCapture],
) -> Vec<Pos> {
    let mut done = Vec::new();
    for pending in take_pending_redstone_triggers() {
        let Some(BlockEntity::Structure(mut state)) = super::get(pending.pos) else {
            continue;
        };
        let result = match pending.action {
            StructureRedstoneAction::Save => state
                .build_template_with_entities(world, pending.pos, entities)
                .map(|template| {
                    // `saveStructure(false)` : `getOrCreate` + `fillFromWorld`
                    // + `setAuthor`, sans `StructureTemplateManager.save`.
                    crate::world::gen::structure::template::repository_insert(
                        &state.name,
                        template,
                        &state.author,
                    );
                }),
            StructureRedstoneAction::Load => state
                .load_structure(world, root, pending.pos, false)
                .map(|_| ()),
            StructureRedstoneAction::Unload => {
                // `StructureBlockEntity.unloadStructure` :
                // `StructureTemplateManager.remove(structureName)` (dépôt
                // mémoire uniquement, le fichier disque n'est pas supprimé).
                crate::world::gen::structure::template::repository_remove(&state.name);
                Ok(())
            }
            StructureRedstoneAction::None => Ok(()),
        };
        if result.is_ok() {
            super::store(pending.pos, BlockEntity::Structure(state));
            done.push(pending.pos);
        }
    }
    done
}

/// Action de `StructureBlock.trigger` (front redstone).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StructureRedstoneAction {
    Save,
    Load,
    Unload,
    None,
}

/// Indices persistés (`block_entities.json`).
pub fn rotation_index(rotation: Rotation) -> u8 {
    match rotation {
        Rotation::None => 0,
        Rotation::Clockwise90 => 1,
        Rotation::Clockwise180 => 2,
        Rotation::CounterClockwise90 => 3,
    }
}

pub fn rotation_from_index(index: i32) -> Rotation {
    match index {
        1 => Rotation::Clockwise90,
        2 => Rotation::Clockwise180,
        3 => Rotation::CounterClockwise90,
        _ => Rotation::None,
    }
}

pub fn mirror_index(mirror: Mirror) -> u8 {
    match mirror {
        Mirror::None => 0,
        Mirror::LeftRight => 1,
        Mirror::FrontBack => 2,
    }
}

pub fn mirror_from_index(index: i32) -> Mirror {
    match index {
        1 => Mirror::LeftRight,
        2 => Mirror::FrontBack,
        _ => Mirror::None,
    }
}

pub fn mode_index(mode: StructureMode) -> u8 {
    match mode {
        StructureMode::Save => 0,
        StructureMode::Load => 1,
        StructureMode::Corner => 2,
        StructureMode::Data => 3,
    }
}

pub fn mode_from_index(index: i32) -> StructureMode {
    match index {
        0 => StructureMode::Save,
        1 => StructureMode::Load,
        2 => StructureMode::Corner,
        _ => StructureMode::Data,
    }
}

/// `ResourceLocation` : `namespace:path` (namespace `minecraft` par défaut).
pub fn split_name(name: &str) -> (&str, &str) {
    match name.split_once(':') {
        Some((namespace, path)) => (namespace, path),
        None => ("minecraft", name),
    }
}

/// Valide un nom de structure (`ResourceLocation.tryParse`) : caractères
/// autorisés `[a-z0-9_.-/]`, pas de segment vide/`..`.
pub fn split_name_checked(name: &str) -> Result<(&str, &str), String> {
    let (namespace, path) = split_name(name);
    if namespace.is_empty() || path.is_empty() {
        return Err(format!("nom de structure invalide : '{name}'"));
    }
    let valid = |s: &str| {
        s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-' | '.' | '/'))
    };
    if !valid(namespace) || !valid(path) || path.split('/').any(|seg| seg.is_empty() || seg == "..") {
        return Err(format!("nom de structure invalide : '{name}'"));
    }
    Ok((namespace, path))
}

fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Vue monde pour `StructureTemplate.place_in_world` (écritures réelles,
/// comme `LiveStructureWorld` de `/place`).
struct LiveStructureWorld<'a> {
    world: &'a mut crate::world::world::World,
    /// Entités du template collectées par `StructureTemplate.placeEntities`.
    spawns: Vec<crate::world::gen::structure::StructureEntitySpawn>,
}

impl StructureWorld for LiveStructureWorld<'_> {
    fn get_state(&self, x: i32, y: i32, z: i32) -> u16 {
        self.world.get_state_world(x, y, z)
    }

    fn set_state(&mut self, x: i32, y: i32, z: i32, state: u16) {
        if self.world.get_chunk(x.div_euclid(16), z.div_euclid(16)).is_none() {
            return;
        }
        self.world.set_state_world(x, y, z, state);
    }

    fn get_height(
        &self,
        _kind: crate::world::gen::chunk_gen::HeightmapKind,
        x: i32,
        z: i32,
    ) -> i32 {
        // Les processeurs `Gravity` ne sont pas utilisés par le bloc de
        // structure ; la hauteur de surface suffit aux rares processeurs qui
        // la demandent.
        self.world.get_height(x as f32, z as f32)
    }

    fn min_y(&self) -> i32 {
        // `World` stocke des y **locaux** (0..height) : la pose à chaud du
        // bloc de structure utilise ces mêmes coordonnées.
        0
    }

    fn max_y(&self) -> i32 {
        self.world.dimension.height()
    }

    fn seed(&self) -> i64 {
        self.world.generator.seed()
    }

    fn set_chest_loot(&mut self, x: i32, y: i32, z: i32, table: &str) {
        crate::world::block_entity::pending_loot::set_pending_chest_loot((x, y, z), table);
    }

    fn set_chest_loot_with_seed(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        table: &str,
        seed: i64,
    ) {
        crate::world::block_entity::pending_loot::set_pending_chest_loot_with_seed(
            (x, y, z),
            table,
            seed,
        );
    }

    fn spawn_template_entity(
        &mut self,
        spawn: crate::world::gen::structure::StructureEntitySpawn,
    ) {
        self.spawns.push(spawn);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_cycle_and_serialization_match_vanilla() {
        assert_eq!(StructureMode::default(), StructureMode::Load);
        assert_eq!(StructureMode::Save.serialized_name(), "save");
        assert_eq!(StructureMode::Load.serialized_name(), "load");
        assert_eq!(StructureMode::Corner.serialized_name(), "corner");
        assert_eq!(StructureMode::Data.serialized_name(), "data");
        assert_eq!(StructureMode::Save.next(), StructureMode::Load);
        assert_eq!(StructureMode::Data.next(), StructureMode::Save);
        assert_eq!(StructureMode::from_name("corner"), StructureMode::Corner);
        assert_eq!(StructureMode::from_name("inconnu"), StructureMode::Data);
        assert_eq!(
            StructureMode::Save.label_key(),
            "structure_block.mode.save"
        );
    }

    #[test]
    fn nbt_round_trip_matches_vanilla_fields() {
        let mut state = StructureState::default();
        state.name = "minecraft:demo/house".to_string();
        state.author = "Eliott".to_string();
        state.metadata = "custom".to_string();
        state.pos = (-3, 2, 7);
        state.size = (5, 6, 7);
        state.rotation = Rotation::Clockwise90;
        state.mirror = Mirror::FrontBack;
        state.mode = StructureMode::Save;
        state.ignore_entities = false;
        state.powered = true;
        state.show_air = true;
        state.show_bounding_box = false;
        state.integrity = 0.75;
        state.seed = 123456789;
        let tag = state.to_nbt();
        let back = StructureState::from_nbt(&tag);
        assert_eq!(back, state);
        assert_eq!(tag.string("name"), Some("minecraft:demo/house"));
        assert_eq!(tag.string("rotation"), Some("CLOCKWISE_90"));
        assert_eq!(tag.string("mirror"), Some("FRONT_BACK"));
        assert_eq!(tag.string("mode"), Some("SAVE"));
        assert_eq!(tag.float("integrity"), Some(0.75));
        // `StructureBlockEntity.load` relit aussi la forme minuscule
        // (`getSerializedName`) écrite par les sauvegardes moteur antérieures.
        let legacy = Tag::Compound(vec![
            ("rotation".to_string(), Tag::String("clockwise_90".into())),
            ("mirror".to_string(), Tag::String("front_back".into())),
            ("mode".to_string(), Tag::String("save".into())),
        ]);
        let parsed = StructureState::from_nbt(&legacy);
        assert_eq!(parsed.rotation, Rotation::Clockwise90);
        assert_eq!(parsed.mirror, Mirror::FrontBack);
        assert_eq!(parsed.mode, StructureMode::Save);
    }

    #[test]
    fn json_persistence_round_trips_text_and_numbers() {
        let mut state = StructureState::default();
        state.name = "demo".to_string();
        state.author = "auteur".to_string();
        state.metadata = "meta".to_string();
        state.pos = (1, 2, 3);
        state.size = (4, 5, 6);
        state.rotation = Rotation::CounterClockwise90;
        state.mirror = Mirror::LeftRight;
        state.mode = StructureMode::Corner;
        state.ignore_entities = false;
        state.powered = true;
        state.show_air = true;
        state.show_bounding_box = false;
        state.integrity = 0.5;
        state.seed = -42;
        let mut data = HashMap::new();
        let mut extra = HashMap::new();
        state.save_data(&mut data, &mut extra);
        let back = StructureState::load_data(&data, &extra);
        assert_eq!(back, state);
    }

    #[test]
    fn block_entity_json_round_trip_preserves_structure_state() {
        let mut state = StructureState::default();
        state.name = "test:json".to_string();
        state.author = "auteur".to_string();
        state.mode = StructureMode::Save;
        state.pos = (1, 2, 3);
        state.size = (4, 5, 6);
        state.rotation = Rotation::Clockwise180;
        state.mirror = Mirror::LeftRight;
        state.integrity = 0.25;
        state.seed = 99;
        state.powered = true;
        let saved = BlockEntity::Structure(state.clone()).to_saved((10, 64, -5));
        assert_eq!(saved.kind, "structure_block");
        let (pos, back) = crate::world::block_entity::from_saved(&saved).unwrap();
        assert_eq!(pos, (10, 64, -5));
        assert_eq!(back, BlockEntity::Structure(state));
    }

    #[test]
    fn nbt_clamps_offsets_and_sizes_like_vanilla() {
        let tag = Tag::Compound(vec![
            ("posX".to_string(), Tag::Int(999)),
            ("posY".to_string(), Tag::Int(-999)),
            ("posZ".to_string(), Tag::Int(2)),
            ("sizeX".to_string(), Tag::Int(999)),
            ("sizeY".to_string(), Tag::Int(-3)),
            ("sizeZ".to_string(), Tag::Int(7)),
            ("integrity".to_string(), Tag::Float(5.0)),
        ]);
        let state = StructureState::from_nbt(&tag);
        assert_eq!(state.pos, (48, -48, 2));
        assert_eq!(state.size, (48, 0, 7));
        assert_eq!(state.integrity, 1.0);
    }

    #[test]
    fn structure_paths_follow_generated_layout_and_legacy_fallback() {
        let root = Path::new("/tmp/monde");
        let path = StructureState::save_path(root, "minecraft:demo/house").unwrap();
        assert_eq!(
            path,
            Path::new("/tmp/monde/generated/minecraft/structures/demo/house.nbt")
        );
        let paths = StructureState::load_paths(root, "demo");
        assert!(paths.iter().any(|p| p.ends_with("generated/minecraft/structures/demo.nbt")));
        assert!(paths.iter().any(|p| p.ends_with("structures/minecraft/demo.nbt")));
    }

    #[test]
    fn invalid_structure_names_are_rejected() {
        assert!(split_name_checked("").is_err());
        assert!(split_name_checked("minecraft:").is_err());
        assert!(split_name_checked("../evil").is_err());
        assert!(split_name_checked("Minecraft:Demo").is_err());
        assert!(split_name_checked("minecraft:demo/house").is_ok());
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "mc_structure_{tag}_{}_{}",
            std::process::id(),
            nanos
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn data() {
        assert!(crate::minecraft_data::init(), "données requises");
    }

    #[test]
    fn save_load_round_trip_writes_gzip_nbt_and_places_blocks() {
        data();
        let dir = temp_dir("roundtrip");
        let stone = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("stone").unwrap(),
        );
        let air = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("air").unwrap(),
        );
        let mut world = crate::world::world::World::with_seed(7);
        world.get_or_create_chunk(0, 0);
        world.get_or_create_chunk(1, 0);
        // Zone vide (le chunk généré contient du terrain).
        for x in 0..3 {
            for y in 64..66 {
                for z in 0..2 {
                    world.set_state_world(x, y, z, air);
                }
            }
        }
        // Motif 3×2×2 : un L de pierre.
        for (x, y, z) in [
            (0, 64, 0),
            (1, 64, 0),
            (2, 64, 0),
            (0, 65, 0),
            (0, 64, 1),
        ] {
            world.set_state_world(x, y, z, stone);
        }
        let mut save = StructureState::default();
        save.name = "test:house".to_string();
        save.author = "Test".to_string();
        save.mode = StructureMode::Save;
        save.pos = (0, 0, 0);
        save.size = (3, 2, 2);
        let path = save
            .save_structure_at(&world, &dir, (0, 64, 0))
            .expect("sauvegarde");
        assert!(path.is_file());
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[..2], &[0x1f, 0x8b], "fichier NBT GZIP Vanilla");
        let template = StructureTemplate::load(&path).expect("relecture NBT");
        assert_eq!(template.size, (3, 2, 2));
        assert_eq!(StructureTemplate::read_author(&path).as_deref(), Some("Test"));

        // Cible ailleurs : pose via LOAD.
        for x in 10..13 {
            for y in 64..66 {
                for z in 0..2 {
                    world.set_state_world(x, y, z, air);
                }
            }
        }
        let mut load = save.clone();
        load.mode = StructureMode::Load;
        load.pos = (0, 0, 0);
        assert!(load
            .load_structure(&mut world, &dir, (10, 64, 0), false)
            .expect("chargement"));
        assert_eq!(world.get_state_world(10, 64, 0), stone);
        assert_eq!(world.get_state_world(12, 64, 0), stone);
        assert_eq!(world.get_state_world(10, 65, 0), stone);
        assert_eq!(world.get_state_world(10, 64, 1), stone);
        assert_eq!(world.get_state_world(11, 65, 1), air);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `fillFromWorld` + `fillEntityList` (entités fournies par l'app) puis
    /// LOAD : les entités du template sont reposées dans le monde vivant
    /// (chunk → file d'attente `World`, consommée par
    /// `App::spawn_pending_structure_entities`).
    #[test]
    fn load_structure_repopulates_template_entities() {
        data();
        let dir = temp_dir("entities");
        let mut world = crate::world::world::World::with_seed(9);
        world.get_or_create_chunk(0, 0);
        world.get_or_create_chunk(1, 0);
        let mut save = StructureState::default();
        save.name = "test:entity_house".to_string();
        save.author = "Test".to_string();
        save.mode = StructureMode::Save;
        save.pos = (0, 0, 0);
        save.size = (1, 1, 1);
        save.ignore_entities = false;
        let nbt = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:sheep".to_string())),
            ("UUID".to_string(), Tag::IntArray(vec![1, 2, 3, 4])),
            (
                "Rotation".to_string(),
                Tag::List(vec![Tag::Float(0.0), Tag::Float(0.0)]),
            ),
        ]);
        let captures = vec![StructureEntityCapture {
            pos: (0.25, 64.0, 0.75),
            nbt,
        }];
        let path = save
            .save_structure_at_with_entities(&world, &dir, (0, 64, 0), &captures)
            .expect("sauvegarde avec entité");
        assert!(path.is_file());
        let saved = StructureTemplate::load(&path).expect("relecture");
        assert_eq!(saved.entities.len(), 1, "entité capturée dans le NBT");
        assert_eq!(saved.entities[0].pos, (0.25, 0.0, 0.75));
        assert_eq!(saved.entities[0].block_pos, (0, 0, 0));

        let mut load = save.clone();
        load.mode = StructureMode::Load;
        load.pos = (0, 0, 0);
        assert!(load
            .load_structure(&mut world, &dir, (10, 64, 0), false)
            .expect("chargement"));
        let spawns = world.drain_pending_structure_template_spawns();
        assert_eq!(spawns.len(), 1, "entité remise dans la file du monde");
        assert_eq!(spawns[0].id, "sheep");
        assert_eq!(spawns[0].pos, (10.25, 64.0, 0.75));
        assert!(!spawns[0].finalize_spawn, "LOAD ne finalise pas");
        assert!(spawns[0].nbt.get("UUID").is_none(), "UUID retiré");
        assert_eq!(
            spawns[0].nbt.get("Pos").and_then(Tag::as_list).map(|l| l.len()),
            Some(3)
        );
        crate::world::gen::structure::template::repository_remove(
            "test:entity_house",
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_applies_rotation_and_mirror() {
        data();
        let dir = temp_dir("rot");
        let stone = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("stone").unwrap(),
        );
        let air = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("air").unwrap(),
        );
        let mut world = crate::world::world::World::with_seed(7);
        world.get_or_create_chunk(0, 0);
        world.get_or_create_chunk(1, 0);
        world.get_or_create_chunk(1, -1);
        // Ligne de 2 blocs sur +X.
        world.set_state_world(0, 64, 0, stone);
        world.set_state_world(1, 64, 0, stone);
        let mut save = StructureState::default();
        save.name = "test:line".to_string();
        save.mode = StructureMode::Save;
        save.pos = (0, 0, 0);
        save.size = (2, 1, 1);
        save.save_structure_at(&world, &dir, (0, 64, 0)).unwrap();

        for (x, y, z) in [(20, 64, 0), (20, 64, 1), (20, 64, -1)] {
            world.set_state_world(x, y, z, air);
        }
        let mut load = save.clone();
        load.mode = StructureMode::Load;
        load.rotation = Rotation::Clockwise90;
        assert!(load.load_structure(&mut world, &dir, (20, 64, 0), false).unwrap());
        // Rotation 90 : (1,0,0) → (0,1,0) local.
        assert_eq!(world.get_state_world(20, 64, 0), stone);
        assert_eq!(world.get_state_world(20, 64, 1), stone);

        // Miroir left/right sur une ligne +Z.
        world.set_state_world(30, 64, 0, air);
        world.set_state_world(30, 64, 1, air);
        world.set_state_world(30, 64, -1, air);
        let mut mirrored = save.clone();
        mirrored.name = "test:line_z".to_string();
        mirrored.mode = StructureMode::Save;
        mirrored.size = (1, 1, 2);
        // Reconstruit un template +Z au même endroit.
        world.set_state_world(0, 64, 0, stone);
        world.set_state_world(0, 64, 1, stone);
        world.set_state_world(1, 64, 0, air);
        mirrored.save_structure_at(&world, &dir, (0, 64, 0)).unwrap();
        let mut load = mirrored.clone();
        load.mode = StructureMode::Load;
        load.mirror = Mirror::LeftRight;
        assert!(load.load_structure(&mut world, &dir, (30, 64, 0), false).unwrap());
        assert_eq!(world.get_state_world(30, 64, 0), stone);
        assert_eq!(world.get_state_world(30, 64, -1), stone);
        assert_eq!(world.get_state_world(30, 64, 1), air);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn detect_size_uses_matching_corners() {
        data();
        let mut world = crate::world::world::World::with_seed(7);
        world.get_or_create_chunk(0, 0);
        let structure_block = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("structure_block").unwrap(),
        );
        world.set_state_world(0, 64, 0, structure_block);
        let mut self_state = StructureState::default();
        self_state.name = "test:zone".to_string();
        self_state.mode = StructureMode::Save;
        crate::world::block_entity::store(
            (0, 64, 0),
            BlockEntity::Structure(self_state.clone()),
        );
        for (pos, mode) in [((5, 64, 5), StructureMode::Corner), ((8, 66, 7), StructureMode::Corner)] {
            world.set_state_world(pos.0, pos.1, pos.2, structure_block);
            let mut corner = StructureState::default();
            corner.name = "test:zone".to_string();
            corner.mode = mode;
            crate::world::block_entity::store(pos, BlockEntity::Structure(corner));
        }
        // Un coin d'un autre nom est ignoré.
        world.set_state_world(4, 64, 4, structure_block);
        let mut other = StructureState::default();
        other.name = "autre".to_string();
        other.mode = StructureMode::Corner;
        crate::world::block_entity::store((4, 64, 4), BlockEntity::Structure(other));

        assert!(self_state.detect_size(&world, (0, 64, 0)));
        assert_eq!(self_state.pos, (1, 1, 1));
        assert_eq!(self_state.size, (7, 1, 6));
        crate::world::block_entity::forget((0, 64, 0));
        crate::world::block_entity::forget((5, 64, 5));
        crate::world::block_entity::forget((8, 66, 7));
        crate::world::block_entity::forget((4, 64, 4));
    }

    #[test]
    fn apply_mode_updates_structure_block_state() {
        data();
        let mut world = crate::world::world::World::with_seed(7);
        world.get_or_create_chunk(0, 0);
        let id = crate::minecraft_data::id_by_name("structure_block").unwrap();
        let state = crate::world::block::default_state(id);
        world.set_state_world(2, 64, 2, state);
        let mut structure = StructureState::default();
        structure.mode = StructureMode::Corner;
        structure.apply_mode_to_world(&mut world, (2, 64, 2));
        let next = world.get_state_world(2, 64, 2);
        assert_eq!(crate::world::block::property(next, "mode"), Some("corner"));
    }

    #[test]
    fn redstone_actions_match_structure_block_trigger() {
        let mut state = StructureState::default();
        state.mode = StructureMode::Save;
        assert_eq!(state.redstone_action(), StructureRedstoneAction::Save);
        state.mode = StructureMode::Load;
        assert_eq!(state.redstone_action(), StructureRedstoneAction::Load);
        state.mode = StructureMode::Corner;
        assert_eq!(state.redstone_action(), StructureRedstoneAction::Unload);
        state.mode = StructureMode::Data;
        assert_eq!(state.redstone_action(), StructureRedstoneAction::None);
    }

    #[test]
    fn templates_capture_and_restore_chest_and_sign_block_entities() {
        data();
        clear_pending_redstone_triggers();
        let dir = temp_dir("be");
        let chest_id = crate::minecraft_data::id_by_name("chest").expect("chest");
        let sign_id = crate::minecraft_data::id_by_name("oak_sign").expect("oak_sign");
        let stone_id = crate::minecraft_data::id_by_name("stone").expect("stone");
        let air = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("air").unwrap(),
        );
        let mut world = crate::world::world::World::with_seed(7);
        // Chunks source (200,200) et cible (220,200).
        for cx in [12, 13] {
            for cz in [12, 13] {
                world.get_or_create_chunk(cx, cz);
            }
        }
        let source = (200, 80, 200);
        let target = (220, 80, 200);
        world.set_state_world(source.0, source.1, source.2, crate::world::block::default_state(chest_id));
        world.set_state_world(source.0 + 1, source.1, source.2, crate::world::block::default_state(sign_id));
        let mut chest = crate::world::block_entity::ChestState::single();
        chest.slots[0] = ItemStack::new(stone_id, 5);
        crate::world::block_entity::store(source, BlockEntity::Chest(chest));
        let mut sign = crate::world::block_entity::SignState::default();
        sign.front[0] = "Bonjour".to_string();
        sign.front_color = "red".to_string();
        crate::world::block_entity::store((source.0 + 1, source.1, source.2), BlockEntity::Sign(sign));

        for dx in 0..2 {
            world.set_state_world(target.0 + dx, target.1, target.2, air);
        }

        let mut save = StructureState::default();
        save.name = "test:be".to_string();
        save.author = "Test".to_string();
        save.mode = StructureMode::Save;
        save.pos = (0, 0, 0);
        save.size = (2, 1, 1);
        save.save_structure_at(&world, &dir, source).expect("sauvegarde");

        let mut load = save.clone();
        load.mode = StructureMode::Load;
        assert!(load
            .load_structure(&mut world, &dir, target, false)
            .expect("chargement"));

        match crate::world::block_entity::get(target) {
            Some(BlockEntity::Chest(chest)) => {
                assert_eq!(chest.slots[0].id, stone_id);
                assert_eq!(chest.slots[0].count, 5);
            }
            other => panic!("coffre restauré attendu, obtenu {other:?}"),
        }
        match crate::world::block_entity::get((target.0 + 1, target.1, target.2)) {
            Some(BlockEntity::Sign(sign)) => {
                assert_eq!(sign.front[0], "Bonjour");
                assert_eq!(sign.front_color, "red");
            }
            other => panic!("panneau restauré attendu, obtenu {other:?}"),
        }

        crate::world::block_entity::forget(source);
        crate::world::block_entity::forget((source.0 + 1, source.1, source.2));
        crate::world::block_entity::forget(target);
        crate::world::block_entity::forget((target.0 + 1, target.1, target.2));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn redstone_front_triggers_once_and_release_clears_powered() {
        data();
        clear_pending_redstone_triggers();
        let pos = (201, 80, 201);
        let mut state = StructureState::default();
        state.name = "test:redstone".to_string();
        state.mode = StructureMode::Save;
        crate::world::block_entity::store(pos, BlockEntity::Structure(state));

        // Front montant : `setPowered(true)` + `trigger` (une seule fois).
        assert_eq!(
            redstone_neighbor_changed(pos, true),
            Some(StructureRedstoneAction::Save)
        );
        assert!(matches!(
            crate::world::block_entity::get(pos),
            Some(BlockEntity::Structure(state)) if state.powered
        ));
        assert_eq!(take_pending_redstone_triggers().len(), 1);

        // Signal toujours haut : aucun second déclenchement.
        assert_eq!(redstone_neighbor_changed(pos, true), None);
        assert!(take_pending_redstone_triggers().is_empty());

        // Front descendant : `setPowered(false)`, aucune action.
        assert_eq!(redstone_neighbor_changed(pos, false), None);
        assert!(matches!(
            crate::world::block_entity::get(pos),
            Some(BlockEntity::Structure(state)) if !state.powered
        ));
        assert!(take_pending_redstone_triggers().is_empty());

        // Nouveau front montant : re-déclenche (le front précédent est fini).
        assert_eq!(
            redstone_neighbor_changed(pos, true),
            Some(StructureRedstoneAction::Save)
        );
        clear_pending_redstone_triggers();
        crate::world::block_entity::forget(pos);
    }

    #[test]
    fn redstone_save_trigger_fills_memory_repository_without_file() {
        data();
        clear_pending_redstone_triggers();
        crate::world::gen::structure::template::repository_remove("test:redstone_save");
        let dir = temp_dir("redstone_save");
        let stone = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("stone").unwrap(),
        );
        let mut world = crate::world::world::World::with_seed(7);
        world.get_or_create_chunk(12, 12);
        world.get_or_create_chunk(13, 12);
        let pos = (200, 80, 202);
        let start = (200, 80, 202);
        world.set_state_world(start.0, start.1, start.2, stone);
        let mut state = StructureState::default();
        state.name = "test:redstone_save".to_string();
        state.author = "Redstone".to_string();
        state.mode = StructureMode::Save;
        state.pos = (0, 0, 0);
        state.size = (1, 1, 1);
        crate::world::block_entity::store(pos, BlockEntity::Structure(state));

        assert_eq!(
            redstone_neighbor_changed(pos, true),
            Some(StructureRedstoneAction::Save)
        );
        assert_eq!(process_pending_redstone_triggers(&mut world, &dir), vec![pos]);
        // `saveStructure(false)` : aucun fichier disque, template dans le dépôt
        // mémoire du `StructureTemplateManager`.
        let path = StructureState::save_path(&dir, "test:redstone_save").unwrap();
        assert!(!path.exists(), "le trigger SAVE n'écrit pas de fichier");
        let (template, author) =
            crate::world::gen::structure::template::repository_get("test:redstone_save")
                .expect("template en mémoire");
        assert_eq!(template.size, (1, 1, 1));
        assert_eq!(author, "Redstone");

        // LOAD relit le dépôt mémoire (aucun fichier sur disque) et place le bloc.
        let target = (220, 80, 202);
        world.set_state_world(
            target.0,
            target.1,
            target.2,
            crate::world::block::default_state(crate::minecraft_data::id_by_name("air").unwrap()),
        );
        let mut load = match crate::world::block_entity::take(pos) {
            Some(BlockEntity::Structure(s)) => s,
            other => panic!("bloc de structure attendu, obtenu {other:?}"),
        };
        load.mode = StructureMode::Load;
        assert!(load
            .load_structure(&mut world, &dir, target, false)
            .expect("chargement depuis le dépôt"));
        assert_eq!(world.get_state_world(target.0, target.1, target.2), stone);
        assert_eq!(load.author, "Redstone");
        crate::world::gen::structure::template::repository_remove("test:redstone_save");
        crate::world::block_entity::forget(pos);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// CORNER redstone (`unloadStructure`) retire le template du dépôt mémoire
    /// sans supprimer le fichier disque (`StructureTemplateManager.remove`).
    #[test]
    fn redstone_corner_unloads_memory_without_deleting_file() {
        data();
        clear_pending_redstone_triggers();
        crate::world::gen::structure::template::repository_remove("test:unload");
        let dir = temp_dir("redstone_unload");
        let stone = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("stone").unwrap(),
        );
        let mut world = crate::world::world::World::with_seed(8);
        world.get_or_create_chunk(12, 12);
        let pos = (201, 80, 203);
        world.set_state_world(pos.0, pos.1, pos.2, stone);
        let mut save = StructureState::default();
        save.name = "test:unload".to_string();
        save.mode = StructureMode::Save;
        save.size = (1, 1, 1);
        let path = save
            .save_structure_at(&world, &dir, pos)
            .expect("sauvegarde disque");
        assert!(path.is_file());
        assert!(crate::world::gen::structure::template::repository_contains(
            "test:unload"
        ));

        let mut corner = save.clone();
        corner.mode = StructureMode::Corner;
        crate::world::block_entity::store(pos, BlockEntity::Structure(corner));
        assert_eq!(
            redstone_neighbor_changed(pos, true),
            Some(StructureRedstoneAction::Unload)
        );
        assert_eq!(process_pending_redstone_triggers(&mut world, &dir), vec![pos]);
        assert!(
            !crate::world::gen::structure::template::repository_contains("test:unload"),
            "retiré du dépôt mémoire"
        );
        assert!(path.is_file(), "le fichier disque est conservé");
        crate::world::gen::structure::template::repository_remove("test:unload");
        crate::world::block_entity::forget(pos);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Alambic : NBT `saveAdditional` (`Items` fioles + `tag.Potion`,
    /// ingrédient, carburant, `BrewTime`, `Fuel`) capturé/relu et matérialisé
    /// dans `container::brewing` par un template.
    #[test]
    fn brewing_stand_nbt_round_trip_and_template_materialization() {
        use crate::container::brewing::{
            BrewedPotion, BrewingState, PotionForm, PotionKind, PotionVariant,
        };
        data();
        let _guard = crate::world::block_entity::test_lock();
        let mut state = BrewingState::new();
        state.set_bottle(
            0,
            Some(BrewedPotion {
                kind: PotionKind::Swiftness,
                variant: PotionVariant::Long,
                form: PotionForm::Splash,
            }),
        );
        state.set_bottle(2, Some(BrewedPotion::water()));
        state.set_ingredient(ItemStack::new_item(
            crate::minecraft_data::item_id_by_name("redstone").unwrap() as u16,
            2,
        ));
        state.set_fuel(ItemStack::new_item(
            crate::minecraft_data::item_id_by_name("blaze_powder").unwrap() as u16,
            3,
        ));
        state.brew_time = 123;
        state.fuel_uses = 7;
        let anvil = brewing_stand_to_anvil((1, 2, 3), &state);
        assert_eq!(
            anvil.get("id").and_then(|t| t.as_str()),
            Some("minecraft:brewing_stand")
        );
        let items = anvil.get("Items").and_then(|t| t.as_list()).expect("Items");
        assert_eq!(items.len(), 4);
        assert_eq!(
            items[0].get("id").and_then(|t| t.as_str()),
            Some("minecraft:splash_potion")
        );
        assert_eq!(
            items[0]
                .get("tag")
                .and_then(|t| t.get("Potion"))
                .and_then(|t| t.as_str()),
            Some("minecraft:long_swiftness")
        );
        assert_eq!(int_field(&items[1], "Slot", -1), 2);
        assert_eq!(int_field(&items[2], "Slot", -1), 3);
        assert_eq!(int_field(&items[3], "Slot", -1), 4);
        let back = brewing_state_from_anvil(&anvil).expect("alambic relu");
        assert_eq!(back.brew_time, 123);
        assert_eq!(back.fuel_uses, 7);
        assert_eq!(
            back.bottle(0),
            Some(BrewedPotion {
                kind: PotionKind::Swiftness,
                variant: PotionVariant::Long,
                form: PotionForm::Splash,
            })
        );
        assert_eq!(back.bottle(1), None);
        assert_eq!(back.bottle(2), Some(BrewedPotion::water()));
        assert_eq!(back.ingredient.count, 2);
        assert_eq!(back.fuel.count, 3);

        // Matérialisation worldgen : NBT Anvil → tag générique → état alambic.
        let nbt = anvil_to_gen(&anvil);
        let brewing_state = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("brewing_stand").unwrap(),
        );
        let pos = (70, 71, 72);
        crate::container::brewing::clear_state(pos);
        assert!(crate::world::gen::structure::template::materialize_block_entity_nbt(
            pos,
            &nbt,
            brewing_state
        ));
        assert_eq!(crate::container::brewing::state_at(pos), Some(back.clone()));
        crate::container::brewing::clear_state(pos);

        // Capture `fillFromWorld` d'un alambic du monde réel (registre
        // `container::brewing`, hors `BlockEntity`) et relecture du template.
        let mut world = crate::world::world::World::with_seed(9);
        world.get_or_create_chunk(4, 4);
        let src = (70, 71, 72);
        world.set_state_world(src.0, src.1, src.2, brewing_state);
        crate::container::brewing::store_state(src, back.clone());
        let ignore = crate::minecraft_data::id_by_name("structure_void").unwrap_or(0);
        let template = StructureTemplate::from_world(&world, src, (1, 1, 1), false, ignore);
        let ignored = template.palettes[0][0]
            .nbt
            .as_ref()
            .expect("NBT d'alambic capturé");
        assert_eq!(ignored.string("id"), Some("minecraft:brewing_stand"));
        assert_eq!(
            crate::world::block_entity::structure::brewing_state_from_anvil(
                &crate::world::block_entity::structure::gen_to_anvil(ignored)
            )
            .expect("relecture"),
            back
        );
        crate::container::brewing::clear_state(src);
    }

    /// Bloc de commande : capture `fillFromWorld` (`World::command_blocks`) et
    /// recharge par `load_structure` (`CommandBlockBlockEntity.load` +
    /// propriétés de bloc `facing`/`conditional`).
    #[test]
    fn command_block_template_capture_and_load() {
        data();
        let _guard = crate::world::block_entity::test_lock();
        crate::world::gen::structure::template::repository_remove("test:command_block");
        let dir = temp_dir("command_block");
        let cmd_block = crate::minecraft_data::id_by_name("command_block").unwrap();
        let air = crate::world::block::default_state(crate::minecraft_data::id_by_name("air").unwrap());
        let mut world = crate::world::world::World::with_seed(10);
        world.get_or_create_chunk(4, 4);
        let src = (64, 70, 66);
        world.set_block_world(src.0, src.1, src.2, cmd_block);
        let mut data = crate::world::command_block::CommandBlockData {
            mode: crate::world::command_block::CommandBlockMode::Impulse,
            command: "say bonjour".to_string(),
            track_output: true,
            last_output: Some("ok".to_string()),
            success_count: 2,
            ..Default::default()
        };
        crate::world::command_block::apply_block_state(
            &mut data,
            world.get_state_world(src.0, src.1, src.2),
        );
        world.command_blocks.register(src, data);
        let mut save = StructureState::default();
        save.name = "test:command_block".to_string();
        save.mode = StructureMode::Save;
        save.pos = (0, 0, 0);
        save.size = (1, 1, 1);
        save.save_structure_at(&world, &dir, src).expect("sauvegarde");
        let target = (66, 70, 66);
        world.set_state_world(target.0, target.1, target.2, air);
        let mut load = save.clone();
        load.mode = StructureMode::Load;
        assert!(load
            .load_structure(&mut world, &dir, target, false)
            .expect("chargement"));
        let loaded = world
            .command_blocks
            .get(&target)
            .expect("bloc de commande rechargé");
        assert_eq!(loaded.command, "say bonjour");
        assert_eq!(loaded.success_count, 2);
        assert_eq!(loaded.last_output.as_deref(), Some("ok"));
        world.command_blocks.unregister(&target);
        crate::world::gen::structure::template::repository_remove("test:command_block");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Coffre double : la capture écrit **deux** compounds `minecraft:chest`
    /// (27 slots chacun, ouest 0..27 → moitié ouest, 27..54 → moitié est avec
    /// `Slot` local 0..27) ; le chargement recrée un coffre simple par moitié,
    /// que `take_chest` fusionne en 54 slots comme deux `ChestBlockEntity`
    /// Vanilla.
    #[test]
    fn templates_capture_and_restore_double_chest_as_two_halves() {
        data();
        let dir = temp_dir("double_chest");
        let chest_id = crate::minecraft_data::id_by_name("chest").expect("chest");
        let stone_id = crate::minecraft_data::id_by_name("stone").expect("stone");
        let dirt_id = crate::minecraft_data::id_by_name("dirt").expect("dirt");
        let air = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("air").unwrap(),
        );
        let mut world = crate::world::world::World::with_seed(7);
        for cx in [12, 13] {
            for cz in [12, 13] {
                world.get_or_create_chunk(cx, cz);
            }
        }
        let source = (200, 80, 200);
        let target = (220, 80, 200);
        for dx in 0..2 {
            world.set_state_world(
                source.0 + dx,
                source.1,
                source.2,
                crate::world::block::default_state(chest_id),
            );
            world.set_state_world(target.0 + dx, target.1, target.2, air);
        }
        // État moteur fusionné : moitié ouest slots 0..27, moitié est 27..54.
        let mut chest = crate::world::block_entity::ChestState::double();
        chest.slots[0] = ItemStack::new(stone_id, 3);
        chest.slots[30] = ItemStack::new(dirt_id, 5);
        crate::world::block_entity::store(source, BlockEntity::Chest(chest));

        let mut save = StructureState::default();
        save.name = "test:double_chest".to_string();
        save.author = "Test".to_string();
        save.mode = StructureMode::Save;
        save.pos = (0, 0, 0);
        save.size = (2, 1, 1);
        let path = save
            .save_structure_at(&world, &dir, source)
            .expect("sauvegarde");
        let template = StructureTemplate::load(&path).expect("relecture template");
        let palette = &template.palettes[0];
        assert_eq!(palette.len(), 2);
        for info in palette {
            let nbt = info
                .nbt
                .as_ref()
                .unwrap_or_else(|| panic!("block entity NBT attendu à {:?}", info.pos));
            let anvil = gen_to_anvil(nbt);
            assert_eq!(
                anvil.get("id").and_then(|t| t.as_str()),
                Some("minecraft:chest"),
                "deux block entities coffre distincts"
            );
            let items = anvil
                .get("Items")
                .and_then(|t| t.as_list())
                .expect("Items");
            assert_eq!(items.len(), 1, "un item par moitié");
            let item = &items[0];
            let slot = int_field(item, "Slot", -1);
            let id = item.get("id").and_then(|t| t.as_str());
            if info.pos.0 == 0 {
                assert_eq!(slot, 0, "slot local 0 côté ouest");
                assert_eq!(id, Some("minecraft:stone"));
                assert_eq!(int_field(item, "Count", 0), 3);
            } else {
                assert_eq!(slot, 3, "slot 30 global → slot local 3 côté est");
                assert_eq!(id, Some("minecraft:dirt"));
                assert_eq!(int_field(item, "Count", 0), 5);
            }
        }

        let mut load = save.clone();
        load.mode = StructureMode::Load;
        assert!(load
            .load_structure(&mut world, &dir, target, false)
            .expect("chargement"));
        // Deux block entities simples aux deux positions cibles.
        let west = crate::world::block_entity::get(target).expect("ouest restauré");
        let east = crate::world::block_entity::get((target.0 + 1, target.1, target.2))
            .expect("est restauré");
        match (&west, &east) {
            (BlockEntity::Chest(w), BlockEntity::Chest(e)) => {
                assert!(!w.double && !e.double, "une moitié simple chacun");
                assert_eq!(w.slots[0], ItemStack::new(stone_id, 3));
                assert_eq!(e.slots[3], ItemStack::new(dirt_id, 5));
            }
            other => panic!("deux coffres attendus, obtenu {other:?}"),
        }
        // Ouverture : fusion Vanilla en 54 slots.
        let mut merged = crate::world::block_entity::take_chest(
            target,
            Some((target.0 + 1, target.1, target.2)),
        );
        assert!(merged.double);
        assert_eq!(merged.slots[0], ItemStack::new(stone_id, 3));
        assert_eq!(merged.slots[30], ItemStack::new(dirt_id, 5));
        let _ = &mut merged;
        crate::world::block_entity::forget(source);
        crate::world::block_entity::forget((source.0 + 1, source.1, source.2));
        crate::world::block_entity::forget(target);
        crate::world::block_entity::forget((target.0 + 1, target.1, target.2));
        let _ = std::fs::remove_dir_all(&dir);
    }

}
