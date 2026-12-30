// world/block/chorus.rs — Plantes de chorus (fin de l'End, 1.20.1).
//
// Portage de `net.minecraft.world.level.block.ChorusFlowerBlock` et
// `ChorusPlantBlock` :
//   · `ChorusPlantBlock.getStateForPlacement(level, pos)` : connexions
//     `down` (plante, fleur ou `end_stone`), `up` et horizontales (plante ou
//     fleur) ;
//   · `ChorusFlowerBlock.randomTick` : croissance vers le haut sur air
//     (`age < 5`, `above` vide sous la hauteur maximale) :
//       - support `end_stone`, tapis de `chorus_plant`, ou air → `flag` ;
//       - la branche `chorus_plant` compte `j` tiges consécutives sous la
//         fleur, `flag1` si une `end_stone` termine la colonne, et retient
//         `flag` si `j < 2 || j <= nextInt(flag1 ? 5 : 4)` ;
//       - `flag && allNeighborsEmpty(above)` et `above.above` vide → le bloc
//         devient `chorus_plant` et une fleur `age=i` pousse au-dessus ;
//       - sinon, si `i < 4`, `l = nextInt(4) + (flag1 ? 1 : 0)` directions
//         horizontales tirées (`NORTH, EAST, SOUTH, WEST`) : chaque case vide
//         dont le dessous est vide et dont les autres voisins horizontaux
//         sont vides reçoit une fleur `age=i+1` ; si au moins une pousse, le
//         bloc devient `chorus_plant`, sinon fleur morte `age=5` ;
//       - à `i == 4`, fleur morte `age=5` ;
//     chaque pousse/mort joue `block.chorus_flower.grow` / `.death` via
//     `World::pending_block_sounds` ;
//   · `canSurvive` de la fleur et de la tige (fidèles), `updateShape` : la
//     tige met à jour ses connexions, et fleur/tige planifient un tick à 1
//     quand le support est perdu (`scheduled_tick` → air, sans drops, comme
//     les autres hooks `updateShape`/`tick` du moteur).
//
// `ChorusFlowerBlock.onProjectileHit` (projectile du tag
// `#impact_projectiles` + `mayInteract`) est porté par
// `world::projectile_hit` ; les drops à la destruction sont émis par
// l'application (`spawn_drops_state` sur les blocs détruits). `levelEvent`
// 1033/1034 n'a pas de canal générique dans le moteur, les sons sont donc
// directement mis en file dans `World::pending_block_sounds` (volume/pitch
// 1,0,0 comme `ClientLevel.levelEvent`).

use crate::entity::rand_int;
use crate::world::block::{
    block_of_state, edit_world, is_air_state, property, state_with,
};
use crate::world::chunk::BLOCK_AIR;
use crate::world::tick::{Pos, TickPriority};
use crate::world::world::{ChunkKey, World};

/// `ChorusFlowerBlock.DEAD_AGE`.
pub const DEAD_AGE: u32 = 5;

/// Directions horizontales dans l'ordre de `Direction.Plane.HORIZONTAL`
/// (`NORTH, EAST, SOUTH, WEST`) utilisé par `getRandomDirection`.
const HORIZONTAL: [(&str, i32, i32); 4] = [
    ("north", 0, -1),
    ("east", 1, 0),
    ("south", 0, 1),
    ("west", -1, 0),
];

fn id(name: &str) -> Option<u16> {
    crate::minecraft_data::id_by_name(name)
}

/// Vrai si `block` est la fleur de chorus.
pub fn is_chorus_flower(block: u16) -> bool {
    crate::world::block::is_installed()
        && crate::minecraft_data::block_name(block) == "chorus_flower"
}

/// Vrai si `block` est la tige de chorus.
pub fn is_chorus_plant(block: u16) -> bool {
    crate::world::block::is_installed()
        && crate::minecraft_data::block_name(block) == "chorus_plant"
}

/// Pré-filtre par palette du passage de random ticks : seule la fleur a un
/// `randomTick` non vide ; la tige n'a qu'un tick planifié de support.
pub fn candidate_blocks() -> &'static [u16] {
    static BLOCKS: std::sync::OnceLock<Vec<u16>> = std::sync::OnceLock::new();
    if !crate::world::block::is_installed() {
        return &[];
    }
    BLOCKS.get_or_init(|| id("chorus_flower").into_iter().collect())
}

fn state_at(world: &World, pos: Pos) -> u16 {
    world.get_state_world(pos.0, pos.1, pos.2)
}

fn block_at(world: &World, pos: Pos) -> u16 {
    block_of_state(state_at(world, pos))
}

fn is_air_at(world: &World, pos: Pos) -> bool {
    is_air_state(state_at(world, pos))
}

fn is_end_stone(state: u16) -> bool {
    crate::minecraft_data::block_name(block_of_state(state)) == "end_stone"
}

fn age_of(state: u16) -> u32 {
    property(state, "age")
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(0)
}

/// `ChorusPlantBlock.getStateForPlacement(level, pos)` (connexions depuis les
/// six voisins).
pub fn plant_state_for_placement(world: &World, pos: Pos) -> Option<u16> {
    let plant_id = id("chorus_plant")?;
    let conn = |dx: i32, dy: i32, dz: i32| {
        let s = state_at(world, (pos.0 + dx, pos.1 + dy, pos.2 + dz));
        let b = block_of_state(s);
        is_chorus_plant(b) || is_chorus_flower(b)
    };
    let below = state_at(world, (pos.0, pos.1 - 1, pos.2));
    let below_block = block_of_state(below);
    let down = is_chorus_plant(below_block)
        || is_chorus_flower(below_block)
        || is_end_stone(below);
    let up = conn(0, 1, 0);
    let north = conn(0, 0, -1);
    let east = conn(1, 0, 0);
    let south = conn(0, 0, 1);
    let west = conn(-1, 0, 0);
    let b = |v: bool| if v { "true" } else { "false" };
    state_with(
        plant_id,
        &[
            ("down", b(down)),
            ("up", b(up)),
            ("north", b(north)),
            ("east", b(east)),
            ("south", b(south)),
            ("west", b(west)),
        ],
    )
}

/// `ChorusFlowerBlock.canSurvive(level, pos)`.
pub fn flower_can_survive(world: &World, pos: Pos) -> bool {
    let below = state_at(world, (pos.0, pos.1 - 1, pos.2));
    let below_block = block_of_state(below);
    if !is_chorus_plant(below_block) && !is_end_stone(below) {
        if !is_air_state(below) {
            return false;
        }
        let mut flag = false;
        for &(_, dx, dz) in &HORIZONTAL {
            let neighbor = state_at(world, (pos.0 + dx, pos.1, pos.2 + dz));
            let nb = block_of_state(neighbor);
            if is_chorus_plant(nb) {
                if flag {
                    return false;
                }
                flag = true;
            } else if !is_air_state(neighbor) {
                return false;
            }
        }
        flag
    } else {
        true
    }
}

/// `ChorusPlantBlock.canSurvive(level, pos)`.
pub fn plant_can_survive(world: &World, pos: Pos) -> bool {
    let below = state_at(world, (pos.0, pos.1 - 1, pos.2));
    let below_block = block_of_state(below);
    let flag = !is_air_at(world, (pos.0, pos.1 + 1, pos.2)) && !is_air_state(below);
    for &(_, dx, dz) in &HORIZONTAL {
        let npos = (pos.0 + dx, pos.1, pos.2 + dz);
        let neighbor = state_at(world, npos);
        if is_chorus_plant(block_of_state(neighbor)) {
            if flag {
                return false;
            }
            let nb = state_at(world, (npos.0, npos.1 - 1, npos.2));
            let nbb = block_of_state(nb);
            if is_chorus_plant(nbb) || is_end_stone(nb) {
                return true;
            }
        }
    }
    is_chorus_plant(below_block) || is_end_stone(below)
}

/// `ChorusFlowerBlock.allNeighborsEmpty(level, pos, skip)` : toutes les
/// directions horizontales sauf `skip` (celle du parent) sont de l'air.
fn all_neighbors_empty(world: &World, pos: Pos, skip: Option<&str>) -> bool {
    for &(dir, dx, dz) in &HORIZONTAL {
        if Some(dir) == skip {
            continue;
        }
        if !is_air_at(world, (pos.0 + dx, pos.1, pos.2 + dz)) {
            return false;
        }
    }
    true
}

fn opposite(dir: &str) -> &'static str {
    match dir {
        "north" => "south",
        "south" => "north",
        "east" => "west",
        _ => "east",
    }
}

fn flower_state(age: u32) -> Option<u16> {
    let flower = id("chorus_flower")?;
    let age_text = age.to_string();
    state_with(flower, &[("age", age_text.as_str())])
}

fn place_grown_flower(world: &mut World, pos: Pos, age: u32, dirty: &mut Vec<ChunkKey>) {
    if let Some(state) = flower_state(age.min(4)) {
        edit_world(world, pos, state, dirty);
        world
            .pending_block_sounds
            .push((pos, "block.chorus_flower.grow", 1.0, 1.0));
    }
}

fn place_dead_flower(world: &mut World, pos: Pos, dirty: &mut Vec<ChunkKey>) {
    if let Some(state) = flower_state(DEAD_AGE) {
        edit_world(world, pos, state, dirty);
        world
            .pending_block_sounds
            .push((pos, "block.chorus_flower.death", 1.0, 1.0));
    }
}

fn place_chorus_plant(world: &mut World, pos: Pos, dirty: &mut Vec<ChunkKey>) {
    if let Some(state) = plant_state_for_placement(world, pos) {
        edit_world(world, pos, state, dirty);
    }
}

/// `ChorusFlowerBlock.randomTick` (1.20.1), ordre exact des tirages.
pub fn random_tick(world: &mut World, pos: Pos, rng: &mut u32) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let state = state_at(world, pos);
    if !is_chorus_flower(block_of_state(state)) {
        return dirty;
    }
    let age = age_of(state);
    if age >= DEAD_AGE {
        return dirty;
    }
    let above = (pos.0, pos.1 + 1, pos.2);
    if !is_air_at(world, above) {
        return dirty;
    }
    if above.1 >= world.dimension.height() {
        return dirty;
    }
    let below = state_at(world, (pos.0, pos.1 - 1, pos.2));
    let below_block = block_of_state(below);
    let mut flag = false;
    let mut flag1 = false;
    if is_end_stone(below) {
        flag = true;
    } else if is_chorus_plant(below_block) {
        let mut j = 1i32;
        for _ in 0..4 {
            let s = state_at(world, (pos.0, pos.1 - (j + 1), pos.2));
            if !is_chorus_plant(block_of_state(s)) {
                if is_end_stone(s) {
                    flag1 = true;
                }
                break;
            }
            j += 1;
        }
        if j < 2 || j <= rand_int(rng, if flag1 { 5 } else { 4 }) as i32 {
            flag = true;
        }
    } else if is_air_state(below) {
        flag = true;
    }

    let above2 = (above.0, above.1 + 1, above.2);
    if flag && all_neighbors_empty(world, above, None) && is_air_at(world, above2) {
        place_chorus_plant(world, pos, &mut dirty);
        place_grown_flower(world, above, age, &mut dirty);
    } else if age < 4 {
        let mut l = rand_int(rng, 4) as i32;
        if flag1 {
            l += 1;
        }
        let mut flag2 = false;
        for _ in 0..l {
            let idx = rand_int(rng, 4) as usize;
            let (dir, dx, dz) = HORIZONTAL[idx];
            let p1 = (pos.0 + dx, pos.1, pos.2 + dz);
            let p1_below = (p1.0, p1.1 - 1, p1.2);
            if is_air_at(world, p1)
                && is_air_at(world, p1_below)
                && all_neighbors_empty(world, p1, Some(opposite(dir)))
            {
                place_grown_flower(world, p1, age + 1, &mut dirty);
                flag2 = true;
            }
        }
        if flag2 {
            place_chorus_plant(world, pos, &mut dirty);
        } else {
            place_dead_flower(world, pos, &mut dirty);
        }
    } else {
        place_dead_flower(world, pos, &mut dirty);
    }
    dirty
}

/// `updateShape` : la tige recalcule ses connexions ; fleur ou tige planifient
/// un tick à 1 si le support est perdu.
pub fn neighbor_update(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let state = state_at(world, pos);
    let block = block_of_state(state);
    if is_chorus_plant(block) {
        if !plant_can_survive(world, pos) {
            world.schedule_block_tick(pos, block, 1, TickPriority::Normal);
        }
        if let Some(next) = plant_state_for_placement(world, pos) {
            if next != state {
                edit_world(world, pos, next, &mut dirty);
            }
        }
    } else if is_chorus_flower(block) {
        if !flower_can_survive(world, pos) {
            world.schedule_block_tick(pos, block, 1, TickPriority::Normal);
        }
    }
    dirty
}

/// `tick` planifié (`ChorusFlowerBlock.tick` / `ChorusPlantBlock.tick`) :
/// détruit le bloc si `!canSurvive`.
pub fn scheduled_tick(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let state = state_at(world, pos);
    let block = block_of_state(state);
    let ok = if is_chorus_flower(block) {
        flower_can_survive(world, pos)
    } else if is_chorus_plant(block) {
        plant_can_survive(world, pos)
    } else {
        true
    };
    if !ok {
        // `destroyBlock(pos, true)` : la tige/fleur sans support laisse son butin.
        world.pending_piston_drops.push((pos, state));
        edit_world(world, pos, BLOCK_AIR, &mut dirty);
    }
    dirty
}

/// Vrai si `state` est une fleur de chorus âgée < 5 (pour les tests/pré-filtre).
pub fn flower_is_randomly_ticking(state: u16) -> bool {
    is_chorus_flower(block_of_state(state)) && age_of(state) < DEAD_AGE
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::default_state;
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

    /// Fleur de chorus sur `end_stone` avec air au-dessus : le random tick
    /// pose une tige au niveau de la fleur et une nouvelle fleur au-dessus
    /// (`block.chorus_flower.grow`), à l'âge 0.
    #[test]
    fn chorus_fleur_grandit_vers_le_haut() {
        data();
        let mut w = empty_world(21);
        let pos = (8, 300, 8);
        w.set_state_world_no_update(pos.0, pos.1 - 1, pos.2, default_state(id("end_stone")));
        let flower0 = state_with(id("chorus_flower"), &[("age", "0")]).unwrap();
        w.set_state_world_no_update(pos.0, pos.1, pos.2, flower0);
        let mut rng = 0xABCD_EF01u32;
        let mut dirty = Vec::new();
        for _ in 0..400 {
            dirty = random_tick(&mut w, pos, &mut rng);
            if !dirty.is_empty() {
                break;
            }
        }
        assert!(!dirty.is_empty(), "croissance attendue");
        let plant = w.get_state_world(pos.0, pos.1, pos.2);
        assert_eq!(block_of_state(plant), id("chorus_plant"));
        assert_eq!(property(plant, "up"), Some("true"));
        assert_eq!(property(plant, "down"), Some("true"));
        let new_flower = w.get_state_world(pos.0, pos.1 + 1, pos.2);
        assert_eq!(block_of_state(new_flower), id("chorus_flower"));
        assert_eq!(property(new_flower, "age"), Some("0"));
        assert!(w
            .pending_block_sounds
            .iter()
            .any(|(p, n, _, _)| *p == (pos.0, pos.1 + 1, pos.2)
                && *n == "block.chorus_flower.grow"));
        // Fleur morte (âge 5) : plus de random tick.
        let dead = state_with(id("chorus_flower"), &[("age", "5")]).unwrap();
        w.set_state_world_no_update(pos.0, pos.1 + 1, pos.2, dead);
        assert!(random_tick(&mut w, (pos.0, pos.1 + 1, pos.2), &mut rng).is_empty());
    }

    /// Fleur isolée dans l'air : `neighbor_update` planifie un tick 1 et
    /// `scheduled_tick` la retire ; `flower_can_survive` exige une tige
    /// adjacente horizontale ou un support dessous.
    #[test]
    fn chorus_support_et_tick_planifie() {
        data();
        let mut w = empty_world(22);
        let pos = (8, 300, 8);
        let flower0 = state_with(id("chorus_flower"), &[("age", "0")]).unwrap();
        w.set_state_world_no_update(pos.0, pos.1, pos.2, flower0);
        assert!(!flower_can_survive(&w, pos));
        let _ = neighbor_update(&mut w, pos);
        assert!(!w.ticks.is_empty(), "tick de support planifié");
        let dirty = scheduled_tick(&mut w, pos);
        assert!(!dirty.is_empty());
        assert_eq!(w.get_state_world(pos.0, pos.1, pos.2), 0);
        assert_eq!(
            w.take_piston_drops(),
            vec![(pos, flower0)],
            "fleur sans support : butin en file"
        );
        // Une fleur posée à côté d'une tige de chorus (sans dessous) survit.
        w.set_state_world_no_update(7, 300, 8, default_state(id("chorus_plant")));
        assert!(flower_can_survive(&w, pos));
    }
}
