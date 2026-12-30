// world/block/pitcher.rs — Culture de pitcher (`PitcherCropBlock`, 1.20.1).
//
// Portage de `net.minecraft.world.level.block.PitcherCropBlock` (plante double
// sur `farmland`, âge 0..4) :
//   · `isRandomlyTicking` : moitié basse (`half=lower`) et âge < 4 ;
//   · `randomTick` : `CropBlock.getGrowthSpeed` avec ce bloc comme « culture »
//     (voisins de `farmland` et densité de `pitcher_crop`), puis tirage
//     `nextInt((int)(25 / f) + 1) == 0` → `grow(..., 1)` ;
//   · `grow` : âge = `min(âge + 1, 4)` ; si `canGrow` (âge courant < 4,
//     `sufficientLight`, et si nouvel âge ≥ 3 la case au-dessus est air ou
//     `pitcher_crop`), écrit l'âge sur la moitié basse puis, dès l'âge 3,
//     pose la moitié haute (`age` identique, `half=upper`) ;
//   · `sufficientLight` : `getRawBrightness(pos, 0) >= 8 || canSeeSky(pos)` —
//     approché par le maximum lumière ciel/bloc du chunk (`get_light_world`)
//     et `ciel == 15` pour `canSeeSky` (même convention que les cultures) ;
//   · `updateShape` : `canSurvive` (moitié haute : dessous = moitié basse de
//     `pitcher_crop` ; moitié basse : dessous `farmland`, lumière suffisante,
//     et âge ≥ 3 ⇒ moitié haute présente) sinon le bloc devient de l'air
//     (retrait immédiat, comme `PitcherCropBlock.updateShape`).
//
// Écarts documentés : les drops à la destruction par perte de support passent
// par `World::pending_piston_drops` (équivalent `destroyBlock(pos, true)`),
// drainés par l'app ; l'écrasement par un Ravager (`entityInside`) est traité
// par `entity::mob::refresh_inside_blocks` (`crops::ravager_tramples`).

use crate::entity::rand_int;
use crate::world::block::{
    block_of_state, default_state, edit_world, is_air_state, property, state_with_over,
};
use crate::world::block::crops::crop_growth_speed;
use crate::world::chunk::BLOCK_AIR;
use crate::world::tick::Pos;
use crate::world::world::{ChunkKey, World};

/// Âge maximal (`PitcherCropBlock.MAX_AGE`).
pub const MAX_AGE: u32 = 4;
/// Âge à partir duquel la moitié haute est posée (`DOUBLE_PLANT_AGE_INTERSECTION`).
pub const UPPER_HALF_AGE: u32 = 3;

fn id(name: &str) -> Option<u16> {
    crate::minecraft_data::id_by_name(name)
}

/// Vrai si `block` est `pitcher_crop` (moitié basse ou haute).
pub fn is_pitcher_crop(block: u16) -> bool {
    crate::world::block::is_installed()
        && crate::minecraft_data::block_name(block) == "pitcher_crop"
}

/// Pré-filtre par palette du passage de random ticks (seul `pitcher_crop` a
/// un `randomTick` non vide dans Vanilla).
pub fn candidate_blocks() -> &'static [u16] {
    static BLOCKS: std::sync::OnceLock<Vec<u16>> = std::sync::OnceLock::new();
    if !crate::world::block::is_installed() {
        return &[];
    }
    BLOCKS.get_or_init(|| id("pitcher_crop").into_iter().collect())
}

fn age_of(state: u16) -> u32 {
    property(state, "age")
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(0)
}

fn is_lower(state: u16) -> bool {
    property(state, "half") == Some("lower")
}

fn is_upper(state: u16) -> bool {
    property(state, "half") == Some("upper")
}

fn state_name(world: &World, pos: Pos) -> &'static str {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    crate::minecraft_data::block_name(block_of_state(state))
}

/// `PitcherCropBlock.sufficientLight` : `getRawBrightness(pos, 0) >= 8 ||
/// canSeeSky(pos)`. Le maximum ciel/bloc est lu dans la lightmap du chunk
/// (`World::get_light_world`) ; `canSeeSky` est approché par `ciel == 15`.
fn sufficient_light(world: &World, pos: Pos) -> bool {
    let packed = world.get_light_world(pos.0, pos.1, pos.2);
    let sky = packed >> 4;
    let block = packed & 0x0F;
    sky.max(block) >= 8 || sky == 15
}

/// `PitcherCropBlock.canGrowInto` : air ou `pitcher_crop`.
fn can_grow_into(world: &World, pos: Pos) -> bool {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    is_air_state(state) || is_pitcher_crop(block_of_state(state))
}

/// `PitcherCropBlock.canSurvive` (moitié haute ou basse).
pub fn can_survive(world: &World, pos: Pos, state: u16) -> bool {
    if !is_pitcher_crop(block_of_state(state)) {
        return true;
    }
    if is_upper(state) {
        let below = (pos.0, pos.1 - 1, pos.2);
        let below_state = world.get_state_world(below.0, below.1, below.2);
        return is_pitcher_crop(block_of_state(below_state)) && is_lower(below_state);
    }
    if state_name(world, (pos.0, pos.1 - 1, pos.2)) != "farmland" {
        return false;
    }
    if !sufficient_light(world, pos) {
        return false;
    }
    age_of(state) < UPPER_HALF_AGE || {
        let above = (pos.0, pos.1 + 1, pos.2);
        let above_state = world.get_state_world(above.0, above.1, above.2);
        is_pitcher_crop(block_of_state(above_state)) && is_upper(above_state)
    }
}

/// `PitcherCropBlock.canGrow(level, pos, state, newAge)` : âge courant < 4,
/// lumière suffisante et (nouvel âge < 3 ou case au-dessus remplaçable).
fn can_grow(world: &World, pos: Pos, state: u16, new_age: u32) -> bool {
    if age_of(state) >= MAX_AGE {
        return false;
    }
    if !sufficient_light(world, pos) {
        return false;
    }
    if new_age < UPPER_HALF_AGE {
        return true;
    }
    can_grow_into(world, (pos.0, pos.1 + 1, pos.2))
}

/// Écriture sans notification de voisinage (`setBlock(..., 2)` Java) : la
/// moitié basse d'un pitcher à l'âge 3 serait sinon retirée par son propre
/// `updateShape` avant la pose de la moitié haute.
fn write_no_update(world: &mut World, pos: Pos, state: u16, dirty: &mut Vec<ChunkKey>) {
    if world.set_state_world_no_update(pos.0, pos.1, pos.2, state) {
        let key = crate::world::tick::chunk_key_of(pos);
        if !dirty.contains(&key) {
            dirty.push(key);
        }
    }
}

/// `PitcherCropBlock.grow(level, state, pos, increase)` : incrémente l'âge sur
/// la moitié basse (flag 2, sans notification) et pose/actualise la moitié
/// haute dès que l'âge atteint 3 (flag 3).
pub fn grow(world: &mut World, pos: Pos, state: u16, increase: u32, dirty: &mut Vec<ChunkKey>) {
    let Some(block) = Some(block_of_state(state)).filter(|&b| is_pitcher_crop(b)) else {
        return;
    };
    let age = age_of(state);
    let next_age = (age + increase).min(MAX_AGE);
    if !can_grow(world, pos, state, next_age) {
        return;
    }
    let age_text = next_age.to_string();
    if let Some(lower) = state_with_over(state, &[("age", age_text.as_str())]) {
        write_no_update(world, pos, lower, dirty);
        if next_age >= UPPER_HALF_AGE {
            let above = (pos.0, pos.1 + 1, pos.2);
            let upper = state_with_over(
                default_state(block),
                &[("age", age_text.as_str()), ("half", "upper")],
            );
            if let Some(upper) = upper {
                edit_world(world, above, upper, dirty);
            }
        }
    }
}

struct PitchPlantView<'a> {
    world: &'a World,
    pos: Pos,
}

impl<'a> PitchPlantView<'a> {
    fn get(&self, dx: i32, dy: i32, dz: i32) -> u16 {
        self.world
            .get_state_world(self.pos.0 + dx, self.pos.1 + dy, self.pos.2 + dz)
    }
}

/// `PitcherCropBlock.randomTick` : tirage `nextInt((int)(25 / f) + 1) == 0`
/// avec `CropBlock.getGrowthSpeed`, puis `grow(..., 1)`.
pub fn random_tick(world: &mut World, pos: Pos, rng: &mut u32) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if !is_pitcher_crop(block_of_state(state)) || !is_lower(state) {
        return dirty;
    }
    if age_of(state) >= MAX_AGE {
        return dirty;
    }
    let view = PitchPlantView { world, pos };
    let speed = crop_growth_speed(state, &|dx, dy, dz| view.get(dx, dy, dz));
    let bound = ((25.0 / speed) as u32).saturating_add(1).max(1);
    if rand_int(rng, bound) != 0 {
        return dirty;
    }
    grow(world, pos, state, 1, &mut dirty);
    dirty
}

/// `PitcherCropBlock.updateShape` : retrait immédiat (air) si `!canSurvive`.
pub fn neighbor_update(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if !is_pitcher_crop(block_of_state(state)) {
        return dirty;
    }
    if !can_survive(world, pos, state) {
        world.pending_piston_drops.push((pos, state));
        edit_world(world, pos, BLOCK_AIR, &mut dirty);
    }
    dirty
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::property;
    use crate::world::chunk::Chunk;
    use std::sync::{Arc, Mutex};

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn id(name: &str) -> u16 {
        crate::minecraft_data::id_by_name(name).unwrap_or_else(|| panic!("{name} absent"))
    }

    fn empty_world(seed: u32) -> World {
        let mut w = World::with_seed(seed);
        w.chunks
            .insert((0, 0), Arc::new(Mutex::new(Chunk::new(0, 0))));
        w
    }

    fn set_full_sky(w: &World) {
        let arc = w.chunks[&(0, 0)].clone();
        let mut chunk = arc.lock().unwrap();
        for y in 295..=310 {
            chunk.set_light(8, y, 8, crate::world::chunk::light::FULL_SKY);
        }
    }

    /// `PitcherCropBlock.randomTick` : la moitié basse avance jusqu'à l'âge 4
    /// et pose la moitié haute dès l'âge 3 ; sans lumière suffisante, aucune
    /// croissance.
    #[test]
    fn pitcher_croissance_et_moitie_haute() {
        data();
        let mut w = empty_world(11);
        let pos = (8, 300, 8);
        let farmland = default_state(id("farmland"));
        w.set_state_world_no_update(8, 299, 8, farmland);
        let crop0 = crate::world::block::state_with(
            id("pitcher_crop"),
            &[("age", "0"), ("half", "lower")],
        )
        .unwrap();
        w.set_state_world_no_update(pos.0, pos.1, pos.2, crop0);
        // Sans lumière (obscurité forcée sur la case) : aucun tick ne pousse.
        {
            let arc = w.chunks[&(0, 0)].clone();
            let mut chunk = arc.lock().unwrap();
            chunk.set_light(8, pos.1 as usize, 8, 0);
        }
        let mut rng = 1u32;
        for _ in 0..50 {
            assert!(random_tick(&mut w, pos, &mut rng).is_empty());
        }
        set_full_sky(&w);
        let mut rng = 0x1234_5678u32;
        let mut grew = false;
        for _ in 0..500 {
            let dirty = random_tick(&mut w, pos, &mut rng);
            if !dirty.is_empty() {
                grew = true;
                break;
            }
        }
        assert!(grew, "pousse attendue");
        let s = w.get_state_world(pos.0, pos.1, pos.2);
        assert_eq!(property(s, "age"), Some("1"));
        assert_eq!(property(s, "half"), Some("lower"));

        // Force l'âge 2 puis pousse : âge 3 + moitié haute posée.
        let age2 = crate::world::block::state_with(
            id("pitcher_crop"),
            &[("age", "2"), ("half", "lower")],
        )
        .unwrap();
        w.set_state_world_no_update(pos.0, pos.1, pos.2, age2);
        let mut rng = 0x9999_1111u32;
        let mut dirty = Vec::new();
        for _ in 0..2000 {
            dirty = random_tick(&mut w, pos, &mut rng);
            if !dirty.is_empty() {
                break;
            }
        }
        assert!(!dirty.is_empty(), "pousse depuis l'âge 2");
        let lower = w.get_state_world(pos.0, pos.1, pos.2);
        let upper = w.get_state_world(pos.0, pos.1 + 1, pos.2);
        assert_eq!(property(lower, "age"), Some("3"));
        assert_eq!(property(upper, "half"), Some("upper"));
        assert_eq!(property(upper, "age"), Some("3"));
        assert_eq!(
            crate::world::block::block_of_state(upper),
            id("pitcher_crop")
        );
    }

    /// `updateShape` : support perdu → air immédiat, moitié haute sans basse
    /// retirée, `canSurvive` fidèle.
    #[test]
    fn pitcher_support_et_moitie_haute() {
        data();
        let mut w = empty_world(12);
        let pos = (8, 300, 8);
        let lower = crate::world::block::state_with(
            id("pitcher_crop"),
            &[("age", "3"), ("half", "lower")],
        )
        .unwrap();
        let upper = crate::world::block::state_with(
            id("pitcher_crop"),
            &[("age", "3"), ("half", "upper")],
        )
        .unwrap();
        w.set_state_world_no_update(pos.0, pos.1, pos.2, lower);
        w.set_state_world_no_update(pos.0, pos.1 + 1, pos.2, upper);
        set_full_sky(&w);
        // Sans farmland dessous, canSurvive faux.
        assert!(!can_survive(&w, pos, lower));
        let dirty = neighbor_update(&mut w, pos);
        assert!(!dirty.is_empty());
        assert_eq!(w.get_state_world(pos.0, pos.1, pos.2), 0);
        let mut drops = w.take_piston_drops();
        assert!(
            drops.iter().any(|&(p, s)| p == pos && s == lower),
            "moitié basse : butin en file"
        );
        // Moitié haute seule (dessous air) : retirée tôt ou par updateShape.
        let _ = neighbor_update(&mut w, (pos.0, pos.1 + 1, pos.2));
        assert_eq!(w.get_state_world(pos.0, pos.1 + 1, pos.2), 0);
        drops.extend(w.take_piston_drops());
        assert!(
            drops
                .iter()
                .any(|&(p, s)| p == (pos.0, pos.1 + 1, pos.2) && s == upper),
            "moitié haute : butin en file"
        );
    }
}
