//! Exécution **runtime** du moteur Jigsaw dans un `World` vivant :
//! `JigsawBlockEntity.generate` → `JigsawPlacement.generateJigsaw`
//! (Minecraft 1.20.1).
//!
//! Différences avec le worldgen (mêmes pièces, même moteur `jigsaw.rs`) :
//!   · `addPieces` est appelé avec la position explicite `pos` = bloc devant
//!     le jigsaw (`BlockPos.relative(ORIENTATION.front())`),
//!     `start_jigsaw_name = target`, `max_depth = levels`,
//!     `use_expansion_hack = false`, `project_start_to_heightmap = None` et
//!     `max_distance_from_center = 128` (`JigsawPlacement.generateJigsaw`) ;
//!   · les pièces sont posées avec `BoundingBox.infinite()`, `original_pos =
//!     front_pos` et `keepJigsaws` (le bouton Generate conserve ou remplace
//!     les blocs `jigsaw` selon la case à cocher) ;
//!   · les blocs sont écrits dans les **chunks déjà chargés** du monde (hors
//!     chunk chargé, l'écriture est ignorée, comme le `WorldGenRegion` du
//!     worldgen) ; les block entities du template sont matérialisées
//!     immédiatement (registre `BlockEntity`, alambic, bloc de commande) ;
//!   · les entités des templates sont converties en coordonnées monde moteur
//!     (`y` local = `y Vanilla - min_y`) puis déposées dans les chunks et
//!     drainées par `App::spawn_pending_structure_entities` (comme au
//!     worldgen), `finalize_spawn` inclus.
//!
//! Écart documenté : `FeaturePoolElement.place` (décor `place_feature`) n'est
//! pas exécuté dans la vue vivante (la pose de features exige une
//! `WorldGenRegion` 3×3) — les templates, block entities et entités sont
//! posés.

use std::collections::HashSet;
use std::rc::Rc;

use super::bounding::BoundingBox;
use super::piece::StructureWorld;
use super::template::StructureTemplate;
use super::{StructureEntitySpawn};
use crate::world::gen::chunk_gen::{HeightmapKind, OverworldGenerator};
use crate::world::gen::rng::Rng;
use crate::world::world::World;

/// Vue `StructureWorld` branchée sur le `World` vivant. Les coordonnées des
/// pièces restent en **y Vanilla** (comme le worldgen) ; la conversion vers
/// l'indexation locale des chunks (`y - min_y`) se fait aux frontières
/// (`get_state`/`set_state`/`set_block_entity`/`spawn_template_entity`).
struct LiveJigsawWorld<'a> {
    world: &'a mut World,
    gen: &'a OverworldGenerator,
    min_y: i32,
    max_y: i32,
    spawns: Vec<StructureEntitySpawn>,
}

impl<'a> LiveJigsawWorld<'a> {
    fn new(world: &'a mut World, gen: &'a OverworldGenerator) -> Self {
        Self {
            world,
            gen,
            min_y: gen.settings.min_y,
            max_y: gen.settings.min_y + gen.settings.height,
            spawns: Vec::new(),
        }
    }

    #[inline]
    fn to_local(&self, y: i32) -> Option<i32> {
        if y < self.min_y || y >= self.max_y {
            return None;
        }
        let ly = y - self.min_y;
        if ly < 0 || ly >= self.world.dimension.height() {
            return None;
        }
        Some(ly)
    }

    #[inline]
    fn chunk_loaded(&self, x: i32, z: i32) -> bool {
        self.world
            .get_chunk(x.div_euclid(16), z.div_euclid(16))
            .is_some()
    }
}

impl StructureWorld for LiveJigsawWorld<'_> {
    fn get_state(&self, x: i32, y: i32, z: i32) -> u16 {
        let Some(ly) = self.to_local(y) else {
            return 0;
        };
        self.world.get_state_world(x, ly, z)
    }

    fn set_state(&mut self, x: i32, y: i32, z: i32, state: u16) {
        let Some(ly) = self.to_local(y) else {
            return;
        };
        if !self.chunk_loaded(x, z) {
            return;
        }
        let old_state = self.world.get_state_world(x, ly, z);
        if crate::world::block::block_of_state(old_state)
            != crate::world::block::block_of_state(state)
        {
            // `setBlock` remplace le block entity du bloc précédent.
            crate::world::block_entity::take((x, ly, z));
        }
        self.world.set_state_world_no_update(x, ly, z, state);
    }

    fn get_height(&self, kind: HeightmapKind, x: i32, z: i32) -> i32 {
        self.gen.base_height_of(x, z, kind)
    }

    fn min_y(&self) -> i32 {
        self.min_y
    }

    fn max_y(&self) -> i32 {
        self.max_y
    }

    fn seed(&self) -> i64 {
        self.gen.seed
    }

    fn blocking_biome(&self, x: i32, y: i32, z: i32) -> bool {
        let biome = self.gen.biome_at_quart(x >> 2, y >> 2, z >> 2);
        self.gen
            .structures
            .biome_tags
            .get("#minecraft:mineshaft_blocking")
            .contains(&biome)
    }

    fn set_chest_loot(&mut self, x: i32, y: i32, z: i32, table: &str) {
        let Some(ly) = self.to_local(y) else {
            return;
        };
        if !self.chunk_loaded(x, z) {
            return;
        }
        let state = self.world.get_state_world(x, ly, z);
        let block = crate::world::block::block_of_state(state);
        let dispenser = crate::minecraft_data::id_by_name("dispenser").unwrap_or(u16::MAX);
        if !crate::world::block_entity::chest::is_chest_block(block)
            && block != dispenser
            && !crate::world::block_entity::brushable::is_brushable_block(block)
        {
            return;
        }
        crate::world::block_entity::set_pending_chest_loot((x, ly, z), table);
    }

    fn template(&self, name: &str) -> Option<Rc<StructureTemplate>> {
        // `StructureTemplateManager.getOrCreate` : dépôt mémoire (structures
        // sauvegardées par bloc de structure, /place) puis disque/cache du
        // générateur.
        let short = name.strip_prefix("minecraft:").unwrap_or(name);
        for key in [name, short] {
            if let Some((template, _)) =
                super::template::repository_get(key)
            {
                return Some(Rc::new(template));
            }
        }
        self.gen.template(short).ok()
    }

    fn set_block_entity(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        nbt: &crate::world::gen::nbt::Tag,
    ) {
        let Some(ly) = self.to_local(y) else {
            return;
        };
        if !self.chunk_loaded(x, z) {
            return;
        }
        let pos = (x, ly, z);
        let block_state = self.world.get_state_world(x, ly, z);
        let block_id = crate::world::block::block_of_state(block_state);
        let block_name = crate::minecraft_data::block_name(block_id);
        if crate::world::command_block::is_command_block_block(block_id) {
            let id = crate::world::command_block::mode_for_block_name(block_name)
                .map(|mode| mode.java_id())
                .unwrap_or("minecraft:command_block");
            let anvil = crate::world::block_entity::structure::gen_to_anvil(nbt);
            if let Some(mut data) = crate::world::command_block::from_anvil(id, &anvil) {
                crate::world::command_block::apply_block_state(&mut data, block_state);
                self.world.command_blocks.register(pos, data);
            }
        } else {
            super::template::materialize_block_entity_nbt(pos, nbt, block_state);
        }
    }

    fn spawn_template_entity(&mut self, mut spawn: StructureEntitySpawn) {
        let ly = spawn.pos.1 - self.min_y as f64;
        let height = (self.max_y - self.min_y) as f64;
        if !(0.0..height).contains(&ly) {
            return;
        }
        let x = spawn.pos.0;
        let z = spawn.pos.2;
        if !self.chunk_loaded(x.floor() as i32, z.floor() as i32) {
            return;
        }
        spawn.pos.1 = ly;
        if let crate::world::gen::nbt::Tag::Compound(entries) = &mut spawn.nbt {
            let value = crate::world::gen::nbt::Tag::List(vec![
                crate::world::gen::nbt::Tag::Double(spawn.pos.0),
                crate::world::gen::nbt::Tag::Double(spawn.pos.1),
                crate::world::gen::nbt::Tag::Double(spawn.pos.2),
            ]);
            if let Some((_, slot)) = entries.iter_mut().find(|(name, _)| name == "Pos") {
                *slot = value;
            } else {
                entries.push(("Pos".to_string(), value));
            }
        }
        self.spawns.push(spawn);
    }
}

/// `JigsawPlacement.generateJigsaw` : construit les pièces à partir de
/// `front_pos` (coordonnées **Vanilla** : `y` monde, pas `y` local moteur),
/// puis les pose dans le `World` vivant. Retourne `true` si au moins une pièce
/// a été posée.
#[allow(clippy::too_many_arguments)]
pub fn generate_jigsaw_in_world(
    world: &mut World,
    gen: &OverworldGenerator,
    front_pos: (i32, i32, i32),
    pool: &str,
    target: &str,
    levels: u8,
    keep_jigsaws: bool,
    rng: &mut Rng,
) -> bool {
    let Some((_stub, mut pieces)) = super::jigsaw::add_pieces_at(
        gen,
        rng,
        pool,
        Some(target),
        levels as i32,
        front_pos,
        false,
        None,
        128,
    ) else {
        return false;
    };
    let mut view = LiveJigsawWorld::new(world, gen);
    let placed = super::jigsaw::place_jigsaw_pieces(
        &mut pieces,
        &mut view,
        rng,
        front_pos,
        keep_jigsaws,
    );
    let spawns = std::mem::take(&mut view.spawns);
    drop(view);
    // Dépose les entités dans les chunks (comme le worldgen) puis draine vers
    // la file du monde, consommée par `App::spawn_pending_structure_entities`.
    let mut chunks: HashSet<(i32, i32)> = HashSet::new();
    for spawn in spawns {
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
    placed > 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::Chunk;
    use crate::world::block::default_state;
    use std::sync::{Arc, Mutex};

    fn empty_world(seed: u32, radius: i32) -> World {
        let mut world = World::with_seed(seed);
        for cx in -radius..=radius {
            for cz in -radius..=radius {
                world.chunks.insert(
                    (cx, cz),
                    Arc::new(Mutex::new(Chunk::new(cx, cz))),
                );
            }
        }
        world
    }

    /// `JigsawPlacement.generateJigsaw` en monde vivant : le bouton Generate
    /// pose les pièces du pool (`levels = 0`, aucun enfant), matérialise les
    /// block entities du template et respecte `keepJigsaws`.
    #[test]
    fn generate_jigsaw_in_world_pose_pieces_et_keep_jigsaws() {
        assert!(crate::minecraft_data::init(), "données requises");
        let _guard = crate::world::block_entity::test_lock();
        crate::world::block_entity::clear_registry();
        let gen = crate::world::gen::world_gen_rc(123).expect("générateur");
        let jigsaw_id = crate::minecraft_data::id_by_name("jigsaw").unwrap();
        let cobble_id = crate::minecraft_data::id_by_name("cobblestone").unwrap();
        let bell_id = crate::minecraft_data::id_by_name("bell").unwrap();
        let count_block = |world: &World, id: u16| -> usize {
            let mut n = 0;
            for arc in world.chunks.values() {
                let chunk = arc.lock().unwrap();
                for x in 0..16 {
                    for z in 0..16 {
                        for y in 0..crate::world::chunk::CHUNK_SIZE_Y {
                            if crate::world::block::block_of_state(
                                chunk.get_state(x, y, z),
                            ) == id
                            {
                                n += 1;
                            }
                        }
                    }
                }
            }
            n
        };
        let mut world = empty_world(123, 2);
        let mut rng = Rng::legacy_seed(0);
        let front = (0, 64, 0);
        let placed = generate_jigsaw_in_world(
            &mut world,
            &gen,
            front,
            "minecraft:village/plains/town_centers",
            "minecraft:street",
            0,
            true,
            &mut rng,
        );
        assert!(placed, "pièce de départ posée");
        assert!(count_block(&world, cobble_id) > 0, "blocs du template posés");
        assert!(
            count_block(&world, jigsaw_id) > 0,
            "keepJigsaws=true conserve les blocs jigsaw"
        );
        assert!(count_block(&world, bell_id) > 0, "cloche du template");
        // Le block entity de la cloche est matérialisé immédiatement.
        let bell_pos = world
            .chunks
            .iter()
            .flat_map(|(&(cx, cz), arc)| {
                let chunk = arc.lock().unwrap();
                let mut out = Vec::new();
                for x in 0..16 {
                    for z in 0..16 {
                        for y in 0..crate::world::chunk::CHUNK_SIZE_Y {
                            if crate::world::block::block_of_state(
                                chunk.get_state(x, y, z),
                            ) == bell_id
                            {
                                out.push((cx * 16 + x as i32, y as i32, cz * 16 + z as i32));
                            }
                        }
                    }
                }
                out
            })
            .next()
            .expect("cloche dans un chunk");
        assert!(
            matches!(
                crate::world::block_entity::get(bell_pos),
                Some(crate::world::block_entity::BlockEntity::Bell(_))
            ),
            "BlockEntity.load de la cloche en {:?}",
            bell_pos
        );

        // `keepJigsaws = false` : `JigsawReplacement` retire/remplace les
        // blocs jigsaw du template (streets → structure_void retiré).
        let mut world2 = empty_world(123, 2);
        let mut rng2 = Rng::legacy_seed(0);
        let placed2 = generate_jigsaw_in_world(
            &mut world2,
            &gen,
            front,
            "minecraft:village/plains/town_centers",
            "minecraft:street",
            0,
            false,
            &mut rng2,
        );
        assert!(placed2);
        assert!(count_block(&world2, cobble_id) > 0);
        assert_eq!(
            count_block(&world2, jigsaw_id),
            0,
            "keepJigsaws=false remplace les jigsaw"
        );

        // Pool inconnu / vide : aucune pièce, `false`.
        let mut world3 = empty_world(123, 1);
        let mut rng3 = Rng::legacy_seed(7);
        assert!(!generate_jigsaw_in_world(
            &mut world3,
            &gen,
            front,
            "minecraft:pool_inexistant",
            "minecraft:street",
            0,
            true,
            &mut rng3,
        ));
        // Un template réel sur un bloc jigsaw posé fonctionne aussi (côté
        // App) : le pool `empty` ne contient aucun élément.
        let mut world4 = empty_world(123, 1);
        let mut rng4 = Rng::legacy_seed(7);
        assert!(!generate_jigsaw_in_world(
            &mut world4,
            &gen,
            front,
            "minecraft:empty",
            "minecraft:street",
            0,
            false,
            &mut rng4,
        ));
        let _ = default_state(jigsaw_id);
        crate::world::block_entity::clear_registry();
    }
}
