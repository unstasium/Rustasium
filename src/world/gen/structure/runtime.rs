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
//!   · `FeaturePoolElement.place` (décor des villages, sculk de l'ancienne
//!     cité) : la `PlacedFeature` est posée via `place_feature_in_world` dans
//!     une `WorldGenRegion` 3×3 construite sur les chunks **déjà chargés**
//!     autour du point d'origine (repli mono-chunk si un voisin manque) ; les
//!     états modifiés sont ensuite ré-appliqués via le chemin normal des
//!     éditions du `World` (lumière incrémentale, block entities, maillage)
//!     pour ne pas contourner le moteur.

use std::collections::HashSet;
use std::rc::Rc;

use super::bounding::BoundingBox;
use super::piece::StructureWorld;
use super::template::StructureTemplate;
use super::{StructureEntitySpawn};
use crate::world::gen::chunk_gen::{HeightmapKind, OverworldGenerator};
use crate::world::chunk::{Chunk, CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};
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
        self.set_chest_loot_with_seed(x, y, z, table, 0);
    }

    fn set_chest_loot_with_seed(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        table: &str,
        seed: i64,
    ) {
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
        crate::world::block_entity::set_pending_chest_loot_with_seed((x, ly, z), table, seed);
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

    /// `FeaturePoolElement.place` : pose la `PlacedFeature` désignée dans le
    /// monde vivant avec le RNG de la pièce (même ordre d'aléa que le
    /// worldgen, `place_placed_without_biome` sans filtre de biome).
    fn place_feature(&mut self, name: &str, rng: &mut Rng, pos: (i32, i32, i32)) -> bool {
        place_feature_in_world(&mut *self.world, self.gen, name, rng, pos)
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

/// Instantané des états d'un chunk pour la plage `0..scan_height` des Y
/// locaux, dans l'ordre `(y, z, x)` (même ordre que le balayage de
/// [`restore_and_collect_changes`]).
fn snapshot_chunk_states(chunk: &Chunk, scan_height: usize) -> Vec<u16> {
    let mut out = Vec::with_capacity(scan_height * CHUNK_SIZE_X * CHUNK_SIZE_Z);
    for y in 0..scan_height {
        for z in 0..CHUNK_SIZE_Z {
            for x in 0..CHUNK_SIZE_X {
                out.push(chunk.get_state(x, y, z));
            }
        }
    }
    out
}

/// Compare un chunk à son instantané, restaure les anciens états dans le chunk
/// (pour que le `World` voie la vraie transition) et renvoie les changements
/// `(x monde, y local, z monde, nouvel état)`.
fn restore_and_collect_changes(
    chunk: &mut Chunk,
    before: &[u16],
    key: (i32, i32),
    scan_height: usize,
    was_stale: bool,
) -> Vec<(i32, i32, i32, u16)> {
    let mut changes = Vec::new();
    let mut i = 0usize;
    for y in 0..scan_height {
        for z in 0..CHUNK_SIZE_Z {
            for x in 0..CHUNK_SIZE_X {
                let state = chunk.get_state(x, y, z);
                let old = before[i];
                i += 1;
                if state != old {
                    chunk.set_state(x, y, z, old);
                    changes.push((
                        key.0 * CHUNK_SIZE_X as i32 + x as i32,
                        y as i32,
                        key.1 * CHUNK_SIZE_Z as i32 + z as i32,
                        state,
                    ));
                }
            }
        }
    }
    // `Chunk::set_state` direct pose `light_stale` quand les propriétés de
    // lumière changent : on rétablit l'état d'avant la pose pour que le chemin
    // `World::set_state_world_no_update` fasse la mise à jour incrémentale.
    if !changes.is_empty() && !was_stale {
        chunk.clear_light_stale();
    }
    changes
}

/// Pose une `PlacedFeature` dans un `World` vivant (`FeaturePoolElement.place`
/// de `/place` / bouton Generate). La région 3×3 utilise les chunks chargés
/// autour de l'origine (repli sur le seul chunk central si un voisin manque) ;
/// les écritures sont rejouées ensuite par `World::set_state_world_no_update`
/// (block entities libérées sur changement de bloc, lumière incrémentale,
/// révisions de maillage).
pub fn place_feature_in_world(
    world: &mut World,
    gen: &OverworldGenerator,
    name: &str,
    rng: &mut Rng,
    pos: (i32, i32, i32),
) -> bool {
    use crate::world::gen::feature::{
        place_placed_without_biome, Pos, WorldGenRegion,
    };
    let full = if name.contains(':') {
        name.to_string()
    } else {
        format!("minecraft:{name}")
    };
    let Some(placed) = gen.features.placed_all.get(&full).cloned() else {
        return false;
    };
    let min_y = gen.settings.min_y;
    let height = gen.settings.height;
    let scan_height = height.min(CHUNK_SIZE_Y as i32).max(0) as usize;
    let center = (pos.0.div_euclid(16), pos.2.div_euclid(16));
    let origin = Pos::new(pos.0, pos.1, pos.2);

    // 3×3 autour du chunk central, uniquement si les 9 chunks sont chargés.
    let mut keys = [(0i32, 0i32); 9];
    let mut arcs = Vec::with_capacity(9);
    let mut all_loaded = true;
    for dz in -1..=1 {
        for dx in -1..=1 {
            let key = (center.0 + dx, center.1 + dz);
            keys[((dx + 1) + (dz + 1) * 3) as usize] = key;
            match world.chunks.get(&key).cloned() {
                Some(arc) => arcs.push((key, arc)),
                None => all_loaded = false,
            }
        }
    }
    let mask = crate::world::gen::carver::CarvingMask::new(min_y, height);
    let mut changed: Vec<Vec<(i32, i32, i32, u16)>> = Vec::new();
    let placed_ok;
    if all_loaded {
        let guards: Vec<_> = arcs
            .iter()
            .map(|(key, arc)| {
                arc.lock().unwrap_or_else(|_| panic!("chunk {:?} verrouillé", key))
            })
            .collect();
        let before: Vec<Vec<u16>> = guards
            .iter()
            .map(|chunk| snapshot_chunk_states(chunk, scan_height))
            .collect();
        let stale: Vec<bool> = guards.iter().map(|chunk| chunk.light_stale()).collect();
        let mut region =
            WorldGenRegion::new(guards, keys, center, gen, &mask);
        placed_ok = place_placed_without_biome(&mut region, &placed, rng, origin);
        let written = region.written_chunks();
        drop(region);
        // Restaure/rejoue toute écriture, même si la feature renvoie `false`
        // après avoir posé des blocs partiels.
        for key in written {
            let Some(index) = keys.iter().position(|k| *k == key) else {
                continue;
            };
            let lock = arcs[index].1.lock();
            if let Ok(mut chunk) = lock {
                let changes = restore_and_collect_changes(
                    &mut chunk,
                    &before[index],
                    key,
                    scan_height,
                    stale[index],
                );
                if !changes.is_empty() {
                    changed.push(changes);
                }
            }
        }
    } else if let Some(arc) = world.chunks.get(&center).cloned() {
        let mut chunk = match arc.lock() {
            Ok(chunk) => chunk,
            Err(_) => return false,
        };
        let before = snapshot_chunk_states(&chunk, scan_height);
        let was_stale = chunk.light_stale();
        let mut region =
            WorldGenRegion::new_single(&mut *chunk, center, gen, &mask);
        placed_ok = place_placed_without_biome(&mut region, &placed, rng, origin);
        let written = region.written_chunks();
        drop(region);
        if !written.is_empty() {
            let changes = restore_and_collect_changes(
                &mut chunk,
                &before,
                center,
                scan_height,
                was_stale,
            );
            drop(chunk);
            if !changes.is_empty() {
                changed.push(changes);
            }
        }
    } else {
        return false;
    }

    drop(arcs);
    // Rejoue les changements par le chemin normal des éditions du monde :
    // changement de bloc → retrait du block entity, puis état + lumière +
    // révisions de maillage.
    for changes in changed {
        for (x, ly, z, state) in changes {
            let old_state = world.get_state_world(x, ly, z);
            if crate::world::block::block_of_state(old_state)
                != crate::world::block::block_of_state(state)
            {
                crate::world::block_entity::take((x, ly, z));
            }
            world.set_state_world_no_update(x, ly, z, state);
        }
    }
    placed_ok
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

    /// `FeaturePoolElement.place` en monde vivant : une `PlacedFeature` est
    /// réellement posée dans les chunks chargés (`pile_hay` → ballots de
    /// paille), y compris via le repli mono-chunk quand les voisins manquent ;
    /// nom inconnu ou chunk central absent → `false` sans panique.
    #[test]
    fn place_feature_in_world_pose_et_ecrit_dans_le_monde() {
        assert!(crate::minecraft_data::init(), "données requises");
        let _guard = crate::world::block_entity::test_lock();
        crate::world::block_entity::clear_registry();
        let gen = crate::world::gen::world_gen_rc(123).expect("générateur");
        let min_y = gen.settings.min_y;
        let scan_height = gen.settings.height.min(CHUNK_SIZE_Y as i32) as usize;
        let stone = default_state(crate::world::gen::blocks::BLOCK_STONE);
        let grass =
            default_state(crate::minecraft_data::id_by_name("grass_block").unwrap());
        let hay = crate::minecraft_data::id_by_name("hay_block").unwrap();
        let fill_terrain = |world: &mut World| {
            for arc in world.chunks.values() {
                let mut chunk = arc.lock().unwrap();
                for x in 0..CHUNK_SIZE_X {
                    for z in 0..CHUNK_SIZE_Z {
                        for ly in 0..scan_height {
                            let wy = ly as i32 + min_y;
                            let state = if wy < 63 {
                                stone
                            } else if wy == 63 {
                                grass
                            } else {
                                0
                            };
                            chunk.set_state(x, ly, z, state);
                        }
                    }
                }
            }
        };
        let count_hay = |world: &World| -> usize {
            let mut n = 0;
            for arc in world.chunks.values() {
                let chunk = arc.lock().unwrap();
                for ly in 0..scan_height {
                    for z in 0..CHUNK_SIZE_Z {
                        for x in 0..CHUNK_SIZE_X {
                            if crate::world::block::block_of_state(
                                chunk.get_state(x, ly, z),
                            ) == hay
                            {
                                n += 1;
                            }
                        }
                    }
                }
            }
            n
        };

        // 3×3 chargé : pose dans la région 3×3.
        let mut world = empty_world(123, 1);
        fill_terrain(&mut world);
        let mut rng = Rng::legacy_seed(7);
        assert!(place_feature_in_world(
            &mut world,
            &gen,
            "minecraft:pile_hay",
            &mut rng,
            (4, 64, 4),
        ));
        assert!(count_hay(&world) > 0, "ballots de paille posés");
        // La révision d'édition et le maillage suivent le chemin normal.
        assert!(world.edit_revision_value() > 0, "éditions enregistrées");

        // Origine sur la bordure est du chunk central : la région 3×3 écrit
        // aussi dans le chunk voisin (x = 16..17) et ces écritures sont
        // rejouées par le `World` (révision incrémentée).
        let mut world_neighbor = empty_world(123, 1);
        fill_terrain(&mut world_neighbor);
        let rev_before = world_neighbor.edit_revision_value();
        let mut rng_n = Rng::legacy_seed(7);
        assert!(place_feature_in_world(
            &mut world_neighbor,
            &gen,
            "minecraft:pile_hay",
            &mut rng_n,
            (15, 64, 4),
        ));
        let neighbor_hay = {
            let chunk = world_neighbor.chunks.get(&(1, 0)).unwrap().lock().unwrap();
            let mut n = 0usize;
            for ly in 0..scan_height {
                for z in 0..CHUNK_SIZE_Z {
                    for x in 0..CHUNK_SIZE_X {
                        if crate::world::block::block_of_state(
                            chunk.get_state(x, ly, z),
                        ) == hay
                        {
                            n += 1;
                        }
                    }
                }
            }
            n
        };
        assert!(
            neighbor_hay > 0,
            "décor débordant dans le chunk voisin ({neighbor_hay})"
        );
        assert!(
            world_neighbor.edit_revision_value() > rev_before,
            "éditions du voisin enregistrées"
        );
        assert!(!place_feature_in_world(
            &mut world,
            &gen,
            "minecraft:feature_inexistante",
            &mut rng,
            (4, 64, 4),
        ));

        // Voisins absents : repli mono-chunk sur le chunk central chargé.
        let mut world_single = empty_world(123, 0);
        fill_terrain(&mut world_single);
        let mut rng2 = Rng::legacy_seed(7);
        assert!(place_feature_in_world(
            &mut world_single,
            &gen,
            "minecraft:pile_hay",
            &mut rng2,
            (4, 64, 4),
        ));
        assert!(count_hay(&world_single) > 0, "repli mono-chunk");

        // Chunk central absent : rien n'est posé.
        let mut world_empty = World::with_seed(123);
        let mut rng3 = Rng::legacy_seed(7);
        assert!(!place_feature_in_world(
            &mut world_empty,
            &gen,
            "minecraft:pile_hay",
            &mut rng3,
            (4, 64, 4),
        ));
        crate::world::block_entity::clear_registry();
    }
}
