// world/block/big_dripleaf.rs — Grande dripleaf (`BigDripleafBlock`,
// `BigDripleafStemBlock`, Minecraft Java 1.20.1).
//
// Portage fidèle de `BigDripleafBlock` :
//   - états `tilt` ∈ {none, unstable, partial, full}, `facing` horizontal,
//     `waterlogged` ;
//   - `setTiltAndScheduleTick` : écrit le nouvel état (flags 2 : clients +
//     immédiat, sans notification de voisinage), joue `playTiltSound`
//     (`block.big_dripleaf.tilt_down`/`tilt_up`, pitch `0.8 + rand × 0.4`) et
//     planifie le tick suivant (10 ticks pour unstable/partial, 100 pour full,
//     aucun pour none) ;
//   - `entityInside` : une entité au sol dont `y > yBloc + 0.6875` sur une
//     feuille `tilt = none` sans signal voisin déclenche `unstable` (ticks 10,
//     sans son) ;
//   - `tick` : `hasNeighborSignal` → `resetTilt` ; sinon
//     `unstable → partial`, `partial → full`, `full → none` (sons `tilt_down`
//     pour les bascules vers le bas et `tilt_up` au redressement) ;
//   - `neighborChanged` : un signal voisin remet `tilt = none` ;
//   - `onProjectileHit` : bascule directe en `full` + son `tilt_down` + tick
//     100 ;
//   - `getStateForPlacement` : `waterlogged` = eau à la position, `facing` =
//     celui du bloc du dessous s'il est `big_dripleaf`/`big_dripleaf_stem`,
//     sinon `getHorizontalDirection().getOpposite()` ;
//   - `performBonemeal` : pousse une tige + une feuille au-dessus si
//     remplaçable (le câblage os en poudre passe par `dispenser`/`app`) ;
//   - `updateShape` : support perdu (DOWN) → air, voisin au-dessus identique →
//     `big_dripleaf_stem` (déjà porté par `world/gen/shape_update.rs`) ;
//   - `BigDripleafStemBlock` : `canSurvive` (support `stem`/`#big_dripleaf_placeable`
//     dessous, `stem`/`big_dripleaf` au-dessus), `updateShape` → tick planifié
//     à 1 tick si faux, `tick` → destruction (`edit_world` sans butin, écart
//     documenté identique à `coral`/`sapling`).
//
// Écarts documentés :
//   - `Mth.randomBetween` utilise le PRNG xorshift du moteur
//     (`entity::rand01`) au lieu de `RandomSource` Java.
//
// Les bascules `setTilt` émettent `GameEvent.BLOCK_CHANGE` quand le nouvel
// état `causesVibration()` (`none`, `partial`, `full` ; pas `unstable`) et
// diffère de l'ancien (`BigDripleafBlock.java:217-219`) : les capteurs et
// hurleurs sculk sont notifiés. Les sons sont publiés via
// `World::pending_block_sounds` (drainés à 20 Hz par `app/frame.rs`).

use crate::entity::rand01;
use crate::world::block::{
    block_of_state, is_air_state, property, state_with_over,
};
use crate::world::tick::{chunk_key_of, Pos, TickPriority};
use crate::world::world::{ChunkKey, World};

/// Délai avant le tick suivant selon `DELAY_UNTIL_NEXT_TILT_STATE`.
pub const DELAY_UNSTABLE: u32 = 10;
pub const DELAY_PARTIAL: u32 = 10;
pub const DELAY_FULL: u32 = 100;
/// Seuil vertical de `canEntityTilt` (`yBloc + 0.6875F`).
pub const ENTITY_TILT_MIN_Y: f32 = 0.6875;

/// `BigDripleafBlock.canEntityTilt` : entité au sol et pieds au-dessus du
/// seuil (0.6875 au-dessus du bloc).
pub fn can_entity_tilt(pos: Pos, on_ground: bool, entity_y: f32) -> bool {
    on_ground && entity_y > pos.1 as f32 + ENTITY_TILT_MIN_Y
}

/// Vrai si `block` est le bloc `big_dripleaf` (feuille, hors tige).
pub fn is_big_dripleaf(block: u16) -> bool {
    crate::world::block::is_installed()
        && crate::minecraft_data::block_name(block) == "big_dripleaf"
}

/// Vrai si `block` est la tige `big_dripleaf_stem`.
pub fn is_big_dripleaf_stem(block: u16) -> bool {
    crate::world::block::is_installed()
        && crate::minecraft_data::block_name(block) == "big_dripleaf_stem"
}

/// `BlockTags.BIG_DRIPLEAF_PLACEABLE` : `#dirt`, `farmland`, `clay`,
/// `moss_block` (`VanillaBlockTagsProvider`).
fn big_dripleaf_placeable(block: u16) -> bool {
    let name = crate::minecraft_data::block_name(block);
    crate::world::gen::tags::is_in_tag("minecraft:dirt", block)
        || matches!(name, "farmland" | "clay" | "moss_block")
}

/// `BigDripleafStemBlock.canSurvive` : support `stem` ou placeable dessous,
/// et `stem`/`big_dripleaf` au-dessus.
pub fn stem_can_survive(world: &World, pos: Pos) -> bool {
    let below = block_of_state(world.get_state_world(pos.0, pos.1 - 1, pos.2));
    let above = block_of_state(world.get_state_world(pos.0, pos.1 + 1, pos.2));
    let below_ok = is_big_dripleaf_stem(below) || big_dripleaf_placeable(below);
    let above_ok = is_big_dripleaf_stem(above) || is_big_dripleaf(above);
    below_ok && above_ok
}

fn tilt_of(state: u16) -> &'static str {
    property(state, "tilt").unwrap_or("none")
}

fn delay_for(tilt: &str) -> Option<u32> {
    match tilt {
        "unstable" => Some(DELAY_UNSTABLE),
        "partial" => Some(DELAY_PARTIAL),
        "full" => Some(DELAY_FULL),
        _ => None,
    }
}

/// `BigDripleafBlock.playTiltSound` : pitch `randomBetween(0.8, 1.2)`.
pub fn tilt_sound_pitch(rng: &mut u32) -> f32 {
    0.8 + rand01(rng) * 0.4
}

/// Écrit `tilt` (flags 2) et renvoie `true` si l'état a réellement changé.
/// `BigDripleafBlock.setTilt` (l.216-220) : si le nouvel état `causesVibration`
/// (`none`, `partial`, `full` — pas `unstable`) et diffère de l'ancien, émet
/// `GameEvent.BLOCK_CHANGE` au centre du bloc.
fn set_tilt(world: &mut World, pos: Pos, state: u16, tilt: &str) -> (bool, u16) {
    if tilt_of(state) == tilt {
        return (false, state);
    }
    let Some(next) = state_with_over(state, &[("tilt", tilt)]) else {
        return (false, state);
    };
    let changed = world.set_state_world_no_update(pos.0, pos.1, pos.2, next);
    if changed && matches!(tilt, "none" | "partial" | "full") {
        crate::world::game_event::emit(
            world,
            crate::world::game_event::GameEvent::BlockChange,
            [
                pos.0 as f64 + 0.5,
                pos.1 as f64 + 0.5,
                pos.2 as f64 + 0.5,
            ],
            crate::world::game_event::GameEventContext::new(false, Some(next)),
        );
    }
    (changed, next)
}

fn push_tilt_sound(world: &mut World, pos: Pos, tilt: &str, rng: &mut u32) {
    let name = match tilt {
        "unstable" | "partial" | "full" => "block.big_dripleaf.tilt_down",
        "none" => "block.big_dripleaf.tilt_up",
        _ => return,
    };
    let pitch = tilt_sound_pitch(rng);
    world
        .pending_block_sounds
        .push((pos, name, 1.0, pitch));
}

/// `setTiltAndScheduleTick` (sans son si `sound` est faux). Renvoie les chunks
/// modifiés.
fn set_tilt_and_schedule(
    world: &mut World,
    pos: Pos,
    state: u16,
    tilt: &str,
    sound: bool,
    rng: &mut u32,
    dirty: &mut Vec<ChunkKey>,
) {
    let (changed, next) = set_tilt(world, pos, state, tilt);
    if changed {
        let key = chunk_key_of(pos);
        if !dirty.contains(&key) {
            dirty.push(key);
        }
    }
    if sound {
        push_tilt_sound(world, pos, tilt, rng);
    }
    if let Some(delay) = delay_for(tilt) {
        let block = block_of_state(next);
        world.schedule_block_tick(pos, block, delay, TickPriority::Normal);
    }
}

/// `resetTilt` : remet `tilt = none`, son `tilt_up` si l'ancien état n'était
/// pas déjà `none`.
fn reset_tilt(world: &mut World, pos: Pos, state: u16, rng: &mut u32, dirty: &mut Vec<ChunkKey>) {
    let old = tilt_of(state);
    let (changed, _) = set_tilt(world, pos, state, "none");
    if changed {
        let key = chunk_key_of(pos);
        if !dirty.contains(&key) {
            dirty.push(key);
        }
    }
    if old != "none" {
        push_tilt_sound(world, pos, "none", rng);
    }
}

/// `BigDripleafBlock.onProjectileHit` : bascule `full`, son `tilt_down` et tick
/// planifié à 100 ticks. Renvoie le pitch du son à jouer (si le bloc est une
/// grande dripleaf).
pub fn on_projectile_hit(world: &mut World, pos: Pos, rng: &mut u32) -> Option<f32> {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if !is_big_dripleaf(block_of_state(state)) {
        return None;
    }
    let pitch = tilt_sound_pitch(rng);
    // setTiltAndScheduleTick(..., FULL, BIG_DRIPLEAF_TILT_DOWN) : le son est
    // joué par l'appelant (outcome), on ne le pousse pas en file.
    let (_changed, next) = set_tilt(world, pos, state, "full");
    if let Some(delay) = delay_for("full") {
        world.schedule_block_tick(pos, block_of_state(next), delay, TickPriority::Normal);
    }
    Some(pitch)
}

/// `BigDripleafBlock.tick` (dispatché par `block::scheduled_tick`).
pub fn scheduled_tick(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut dirty = Vec::new();
    if !world
        .chunks
        .contains_key(&(pos.0.div_euclid(16), pos.2.div_euclid(16)))
    {
        return dirty;
    }
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let block = block_of_state(state);
    if is_big_dripleaf_stem(block) {
        if !stem_can_survive(world, pos) {
            // `BigDripleafStemBlock.tick` → `destroyBlock(pos, true)` : la
            // tige lâche son butin (équivalent `pending_piston_drops`).
            world.pending_piston_drops.push((pos, state));
            crate::world::block::edit_world(
                world,
                pos,
                crate::world::chunk::BLOCK_AIR,
                &mut dirty,
            );
        }
        return dirty;
    }
    if !is_big_dripleaf(block) {
        return dirty;
    }
    let mut rng = world.random_tick_rng;
    if crate::world::block_entity::skull::has_neighbor_signal(world, pos) {
        reset_tilt(world, pos, state, &mut rng, &mut dirty);
    } else {
        match tilt_of(state) {
            "unstable" => {
                set_tilt_and_schedule(
                    world,
                    pos,
                    state,
                    "partial",
                    true,
                    &mut rng,
                    &mut dirty,
                );
            }
            "partial" => {
                set_tilt_and_schedule(
                    world,
                    pos,
                    state,
                    "full",
                    true,
                    &mut rng,
                    &mut dirty,
                );
            }
            "full" => reset_tilt(world, pos, state, &mut rng, &mut dirty),
            _ => {}
        }
    }
    world.random_tick_rng = rng;
    dirty
}

/// `BigDripleafBlock.neighborChanged` : un signal voisin remet `tilt = none`.
pub fn neighbor_update(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut dirty = Vec::new();
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let block = block_of_state(state);
    if is_big_dripleaf_stem(block) {
        if !stem_can_survive(world, pos) {
            world.schedule_block_tick(pos, block, 1, TickPriority::Normal);
        }
        return dirty;
    }
    if !is_big_dripleaf(block) {
        return dirty;
    }
    if !crate::world::block_entity::skull::has_neighbor_signal(world, pos) {
        return dirty;
    }
    let mut rng = world.random_tick_rng;
    reset_tilt(world, pos, state, &mut rng, &mut dirty);
    world.random_tick_rng = rng;
    dirty
}

/// `BigDripleafBlock.entityInside` : déclenche `unstable` (tick 10, sans son)
/// si la feuille est `none`, l'entité au sol au-dessus du seuil et qu'aucun
/// signal voisin n'est présent. Renvoie `true` si la bascule a eu lieu.
pub fn entity_inside_tick(
    world: &mut World,
    pos: Pos,
    on_ground: bool,
    entity_y: f32,
) -> bool {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if !is_big_dripleaf(block_of_state(state)) || tilt_of(state) != "none" {
        return false;
    }
    if !can_entity_tilt(pos, on_ground, entity_y) {
        return false;
    }
    if crate::world::block_entity::skull::has_neighbor_signal(world, pos) {
        return false;
    }
    let mut rng = world.random_tick_rng;
    let mut dirty = Vec::new();
    set_tilt_and_schedule(
        world,
        pos,
        state,
        "unstable",
        false,
        &mut rng,
        &mut dirty,
    );
    world.random_tick_rng = rng;
    true
}

/// `BigDripleafBlock.getStateForPlacement` (partie pure) : état `big_dripleaf`.
pub fn placement_state(
    block: u16,
    below_name: Option<&str>,
    below_facing: Option<&str>,
    player_horizontal_facing: &str,
    in_water: bool,
) -> Option<u16> {
    let facing = match below_name {
        Some("big_dripleaf") | Some("big_dripleaf_stem") => below_facing.unwrap_or("north"),
        _ => match player_horizontal_facing {
            "north" => "south",
            "south" => "north",
            "west" => "east",
            _ => "west",
        },
    };
    let state = crate::world::block::default_state(block);
    state_with_over(
        state,
        &[
            ("facing", facing),
            ("tilt", "none"),
            ("waterlogged", if in_water { "true" } else { "false" }),
        ],
    )
}

/// `BigDripleafBlock.performBonemeal` : si la case au-dessus peut recevoir la
/// nouvelle feuille (`air`/`water`/`small_dripleaf`), la feuille existante
/// devient une tige et une nouvelle feuille est posée au-dessus avec le même
/// `facing` et `waterlogged` = source d'eau de la case. Renvoie les chunks
/// modifiés.
pub fn perform_bonemeal(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut dirty = Vec::new();
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if !is_big_dripleaf(block_of_state(state)) {
        return dirty;
    }
    let above = (pos.0, pos.1 + 1, pos.2);
    let above_state = world.get_state_world(above.0, above.1, above.2);
    let above_name = crate::minecraft_data::block_name(block_of_state(above_state));
    if !(is_air_state(above_state) || matches!(above_name, "water" | "small_dripleaf")) {
        return dirty;
    }
    let Some(stem_id) = crate::minecraft_data::id_by_name("big_dripleaf_stem") else {
        return dirty;
    };
    let Some(leaf_id) = crate::minecraft_data::id_by_name("big_dripleaf") else {
        return dirty;
    };
    let facing = property(state, "facing").unwrap_or("north");
    let waterlogged = property(state, "waterlogged").unwrap_or("false");
    let Some(stem) = crate::world::block::state_with(
        stem_id,
        &[("facing", facing), ("waterlogged", waterlogged)],
    ) else {
        return dirty;
    };
    let above_water = crate::world::fluid::fluid_of_state(above_state)
        == Some(crate::world::fluid::FluidKind::Water);
    let Some(leaf) = placement_state(
        leaf_id,
        None,
        None,
        player_horizontal_facing_from(facing),
        above_water,
    ) else {
        return dirty;
    };
    let leaf = state_with_over(leaf, &[("facing", facing)]);
    let Some(leaf) = leaf else { return dirty };
    let mut dirty_block = Vec::new();
    crate::world::block::edit_world(world, pos, stem, &mut dirty_block);
    crate::world::block::edit_world(world, above, leaf, &mut dirty_block);
    dirty_block
}

fn player_horizontal_facing_from(facing: &str) -> &'static str {
    match facing {
        "north" => "south",
        "south" => "north",
        "west" => "east",
        _ => "west",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::{default_state, property, state_with};
    use crate::world::chunk::Chunk;
    use std::sync::{Arc, Mutex};

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn id(name: &str) -> u16 {
        crate::minecraft_data::id_by_name(name).unwrap_or_else(|| panic!("{name} absent"))
    }

    fn world_with(block: u16, tilt: &str) -> World {
        let mut w = World::with_seed(7);
        w.chunks.insert(
            (0, 0),
            Arc::new(Mutex::new(Chunk::new(0, 0))),
        );
        let state = state_with(block, &[("facing", "north"), ("tilt", tilt), ("waterlogged", "false")])
            .unwrap_or(default_state(block));
        w.set_state_world_no_update(8, 300, 8, state);
        w
    }

    #[test]
    fn scheduled_tick_progresse_et_redresse() {
        data();
        let leaf = id("big_dripleaf");
        let mut w = world_with(leaf, "unstable");
        let dirty = scheduled_tick(&mut w, (8, 300, 8));
        assert!(!dirty.is_empty());
        let state = w.get_state_world(8, 300, 8);
        assert_eq!(property(state, "tilt"), Some("partial"));
        assert!(w.pending_block_sounds.iter().any(|(p, n, v, _)| *p == (8, 300, 8)
            && *n == "block.big_dripleaf.tilt_down"
            && (*v - 1.0).abs() < 1e-6));
        assert!(!w.ticks.is_empty(), "tick partial planifié à 10");

        w.pending_block_sounds.clear();
        let _ = scheduled_tick(&mut w, (8, 300, 8));
        assert_eq!(property(w.get_state_world(8, 300, 8), "tilt"), Some("full"));
        assert!(w.pending_block_sounds.iter().any(|(_, n, _, _)| *n == "block.big_dripleaf.tilt_down"));
        assert!(!w.ticks.is_empty(), "tick full planifié à 100");

        w.pending_block_sounds.clear();
        let _ = scheduled_tick(&mut w, (8, 300, 8));
        assert_eq!(property(w.get_state_world(8, 300, 8), "tilt"), Some("none"));
        assert!(w.pending_block_sounds.iter().any(|(_, n, _, _)| *n == "block.big_dripleaf.tilt_up"));
    }

    #[test]
    fn entity_inside_declenche_unstable_sans_son() {
        data();
        let leaf = id("big_dripleaf");
        let mut w = world_with(leaf, "none");
        assert!(!entity_inside_tick(&mut w, (8, 300, 8), false, 301.0));
        assert!(!entity_inside_tick(&mut w, (8, 300, 8), true, 300.5));
        assert!(!entity_inside_tick(&mut w, (8, 300, 8), true, 300.6875));
        assert!(entity_inside_tick(&mut w, (8, 300, 8), true, 300.9375));
        assert_eq!(property(w.get_state_world(8, 300, 8), "tilt"), Some("unstable"));
        assert!(w.pending_block_sounds.is_empty(), "pas de son à unstable");
        assert!(w.ticks.len() == 1);
    }

    #[test]
    fn projectile_hit_bascule_full_et_planifie() {
        data();
        let leaf = id("big_dripleaf");
        let mut w = world_with(leaf, "none");
        let mut rng = 12345u32;
        let pitch = on_projectile_hit(&mut w, (8, 300, 8), &mut rng).unwrap();
        assert!((0.8..=1.2).contains(&pitch));
        assert_eq!(property(w.get_state_world(8, 300, 8), "tilt"), Some("full"));
        assert_eq!(w.ticks.len(), 1, "tick full planifié");
        assert_eq!(on_projectile_hit(&mut w, (9, 300, 8), &mut rng), None);
    }

    #[test]
    fn neighbor_signal_redresse_la_feuille() {
        data();
        let _ = crate::redstone::install_block_registry(
            crate::minecraft_data::id_by_name,
            crate::minecraft_data::block_name,
        );
        let _ = crate::redstone::install_state_accessors(
            crate::world::block::property,
            crate::world::block::state_with_over,
            crate::world::block::default_state,
        );
        let leaf = id("big_dripleaf");
        let mut w = world_with(leaf, "full");
        // Pose un levier alimenté voisin simulé via une torche de redstone ?
        // Plus simple : un bloc de redstone_block adjacent (émet 15).
        w.set_state_world_no_update(7, 300, 8, default_state(id("redstone_block")));
        assert!(crate::world::block_entity::skull::has_neighbor_signal(&w, (8, 300, 8)));
        let dirty = neighbor_update(&mut w, (8, 300, 8));
        assert!(!dirty.is_empty());
        assert_eq!(property(w.get_state_world(8, 300, 8), "tilt"), Some("none"));
        assert!(w.pending_block_sounds.iter().any(|(_, n, _, _)| *n == "block.big_dripleaf.tilt_up"));
    }

    /// `BigDripleafBlock.setTilt` : `GameEvent.BLOCK_CHANGE` émis pour
    /// `none`/`partial`/`full` (causesVibration) mais pas pour `unstable`.
    #[test]
    fn bascules_emettent_la_vibration_block_change() {
        use crate::world::game_event::GameEvent;
        data();
        let leaf = id("big_dripleaf");
        let mut w = world_with(leaf, "none");
        assert!(w.vibration_log.is_empty());
        // none → unstable : pas de vibration.
        assert!(entity_inside_tick(&mut w, (8, 300, 8), true, 300.9375));
        assert_eq!(property(w.get_state_world(8, 300, 8), "tilt"), Some("unstable"));
        assert!(w.vibration_log.is_empty(), "unstable ne vibre pas");
        // unstable → partial → full → none : trois BLOCK_CHANGE.
        let _ = scheduled_tick(&mut w, (8, 300, 8));
        let _ = scheduled_tick(&mut w, (8, 300, 8));
        let _ = scheduled_tick(&mut w, (8, 300, 8));
        assert_eq!(w.vibration_log.len(), 3, "3 bascules causesVibration");
        assert!(w
            .vibration_log
            .iter()
            .all(|(_, ev, src)| *ev == GameEvent::BlockChange
                && *src == [8.5, 300.5, 8.5]));
    }
    #[test]
    fn tige_support_perdu_tick_planifie_et_destruction() {
        data();
        let stem = id("big_dripleaf_stem");
        let leaf = id("big_dripleaf");
        let dirt = id("dirt");
        let mut w = crate::world::world::World::with_seed(13);
        w.chunks.insert(
            (0, 0),
            std::sync::Arc::new(std::sync::Mutex::new(
                crate::world::chunk::Chunk::new(0, 0),
            )),
        );
        w.set_state_world_no_update(8, 299, 8, crate::world::block::default_state(dirt));
        w.set_state_world_no_update(8, 300, 8, crate::world::block::default_state(stem));
        w.set_state_world_no_update(8, 301, 8, crate::world::block::default_state(leaf));
        assert!(stem_can_survive(&w, (8, 300, 8)));
        // Support supérieur retiré (le voisin notifie la tige) : tick à 1.
        w.set_state_world_no_update(8, 301, 8, crate::world::chunk::BLOCK_AIR);
        assert!(!stem_can_survive(&w, (8, 300, 8)));
        assert!(w.ticks.is_empty());
        neighbor_update(&mut w, (8, 300, 8));
        assert_eq!(w.ticks.len(), 1, "tick de support planifié");
        let stem_state = w.get_state_world(8, 300, 8);
        let dirty = scheduled_tick(&mut w, (8, 300, 8));
        assert!(!dirty.is_empty());
        assert!(crate::world::block::is_air_state(w.get_state_world(8, 300, 8)));
        assert_eq!(
            w.pending_piston_drops.last().copied(),
            Some(((8, 300, 8), stem_state)),
            "tige arrachée : butin mis en file"
        );
    }

}
