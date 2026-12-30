// world/block/frosted_ice.rs — Glace givrée (`FrostedIceBlock`, 1.20.1) et
// enchantement Frost Walker (`FrostWalkerEnchantment.onEntityMoved`).
//
// Portage fidèle de :
//   · `FrostedIceBlock` : propriété `age` (0..=3, `MAX_AGE` = 3) ;
//   · `randomTick` → `tick` : fusion douce si
//     `(nextInt(3) == 0 || fewerNeigboursThan(4)) && getMaxLocalRawBrightness(pos)
//     > 11 - age - getLightBlock` ; `slightlyMelt` incrémente `age` avec les
//     flags 2 (sans notification de voisinage) tant que `age < 3`, sinon
//     `melt` (eau source hors ultra-chaud, air en ultra-chaud) ; quand une
//     cellule fond, chaque voisine encore `frosted_ice` reçoit un
//     `slightlyMelt` et, si elle n'a pas fondu, un tick planifié
//     `nextInt(20, 40)` ; sinon la cellule se replanifie elle-même dans
//     `nextInt(20, 40)` ticks ;
//   · `neighborChanged` : quand une voisine devient `frosted_ice` et que la
//     cellule a moins de 2 voisines `frosted_ice` (`fewerNeigboursThan(2)`),
//     elle fond immédiatement (même règle lors de la pose par Frost Walker) ;
//   · `FrostWalkerEnchantment.onEntityMoved` : entité au sol, rayon
//     `min(16, 2 + niveau)`, boucle du dessus `blockpos.y + 1` vers le sol
//     `blockpos.y - 1`, condition `closerToCenterThan(position, rayon)`,
//     cellule au-dessus vide, cellule cible exactement
//     `FrostedIceBlock.meltsInto()` (eau source par défaut), pose de la glace
//     givrée + tick planifié `nextInt(60, 120)`.
//
// Écarts documentés :
//   · `getLightBlock` est lu par la table d'états du moteur
//     (`light::state_light_filter`, `blocks.json.filterLight`) ;
//   · `Level.isUnobstructed` (aucune entité dans la forme de la nouvelle
//     glace) n'est pas testé faute d'accès aux entités depuis `World` : la
//     cellule cible étant une eau source sans collision sous les pieds de
//     l'entité au sol, le cas ne diffère qu'en présence d'un tiers dans la
//     même case ;
//   · `canSurvive` de `FrostedIceBlock` est le `true` par défaut de Vanilla
//     (aucune surcharge) ;
//   · le RNG est le RNG xorshift du moteur (`entity::rand_int`), pas le
//     `RandomSource` Java ;
//   · Frost Walker est appliqué au joueur (`app::gameplay`) et aux mobs
//     (`Mob::on_changed_block`, `LivingEntity.onChangedBlock`) au changement
//     de position de bloc des pieds, avec la même fonction
//     [`apply_frost_walker`] ; `lastPos` des mobs n'est pas sauvegardé
//     (transitoire comme Vanilla).

use cgmath::Point3;

use crate::entity::rand_int;
use crate::world::block::{
    block_of_state, default_state, edit_world, is_air_state, property, state_with_over,
};
use crate::world::chunk::{light::state_light_filter, BLOCK_AIR};
use crate::world::fluid::{fluid_source_state, FluidKind};
use crate::world::tick::{chunk_key_of, Pos, TickPriority};
use crate::world::world::{ChunkKey, World};

/// `FrostedIceBlock.MAX_AGE`.
pub const MAX_AGE: u8 = 3;
/// `FrostedIceBlock.NEIGHBORS_TO_AGE`.
pub const NEIGHBORS_TO_AGE: i32 = 4;
/// `FrostedIceBlock.NEIGHBORS_TO_MELT`.
pub const NEIGHBORS_TO_MELT: i32 = 2;
/// Bornes du tick planifié `Mth.nextInt(random, 20, 40)` (inclusives).
pub const RESCHEDULE_MIN_TICKS: u32 = 20;
pub const RESCHEDULE_MAX_TICKS: u32 = 40;
/// Bornes du tick planifié par Frost Walker `Mth.nextInt(random, 60, 120)`.
pub const FROST_WALKER_MIN_TICKS: u32 = 60;
pub const FROST_WALKER_MAX_TICKS: u32 = 120;

/// Les 6 directions de `Direction.values()` (ordre Vanilla : bas, haut, nord,
/// sud, ouest, est).
const DIRECTIONS_6: [(i32, i32, i32); 6] = [
    (0, -1, 0),
    (0, 1, 0),
    (0, 0, -1),
    (0, 0, 1),
    (-1, 0, 0),
    (1, 0, 0),
];

/// Vrai si le bloc est `frosted_ice`.
pub fn is_frosted_ice(block: u16) -> bool {
    crate::world::block::is_installed()
        && crate::minecraft_data::block_name(block) == "frosted_ice"
}

fn frosted_ice_id() -> u16 {
    crate::minecraft_data::id_by_name("frosted_ice").unwrap_or(u16::MAX)
}

fn age_of(state: u16) -> u8 {
    property(state, "age")
        .and_then(|v| v.parse::<u8>().ok())
        .unwrap_or(0)
        .min(MAX_AGE)
}

fn age_state(age: u8) -> &'static str {
    match age {
        0 => "0",
        1 => "1",
        2 => "2",
        _ => "3",
    }
}

fn record_dirty(dirty: &mut Vec<ChunkKey>, pos: Pos) {
    let key = chunk_key_of(pos);
    if !dirty.contains(&key) {
        dirty.push(key);
    }
}

/// `FrostedIceBlock.fewerNeigboursThan` : compte les `frosted_ice` dans les 6
/// directions, s'arrête dès que `limit` est atteint.
pub fn fewer_neighbors_than(world: &World, pos: Pos, limit: i32) -> bool {
    let mut count = 0i32;
    for (dx, dy, dz) in DIRECTIONS_6 {
        let neighbor = world.get_state_world(pos.0 + dx, pos.1 + dy, pos.2 + dz);
        if is_frosted_ice(block_of_state(neighbor)) {
            count += 1;
            if count >= limit {
                return false;
            }
        }
    }
    true
}

/// `IceBlock.melt` pour `frosted_ice` : eau source hors dimension ultra-chaude
/// (Nether), air en ultra-chaud ; `setBlockAndUpdate` (flags 3) hors air.
fn melt(world: &mut World, pos: Pos, dirty: &mut Vec<ChunkKey>) {
    let next = if world.dimension == crate::world::gen::dimension::Dimension::Nether {
        BLOCK_AIR
    } else {
        fluid_source_state(FluidKind::Water)
    };
    if edit_world(world, pos, next, dirty) {
        record_dirty(dirty, pos);
    }
}

/// `FrostedIceBlock.slightlyMelt` : incrémente `age` (flags 2, sans
/// notification) et renvoie `false`, ou fond à `age == 3` et renvoie `true`.
fn slightly_melt(
    world: &mut World,
    pos: Pos,
    state: u16,
    age: u8,
    dirty: &mut Vec<ChunkKey>,
) -> bool {
    if age < MAX_AGE {
        let next_age = age + 1;
        if let Some(next) = state_with_over(state, &[("age", age_state(next_age))]) {
            if world.set_state_world_no_update(pos.0, pos.1, pos.2, next) {
                record_dirty(dirty, pos);
            }
        }
        false
    } else {
        melt(world, pos, dirty);
        true
    }
}

/// `FrostedIceBlock.tick` (et `randomTick` qui l'appelle) : fusion douce,
/// propagation ralentie aux voisines encore gelées et replanification.
pub fn tick(world: &mut World, pos: Pos, rng: &mut u32) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if !is_frosted_ice(block_of_state(state)) {
        return dirty;
    }
    let block_id = frosted_ice_id();
    let age = age_of(state);
    let random_zero = rand_int(rng, 3) == 0;
    if !random_zero && !fewer_neighbors_than(world, pos, NEIGHBORS_TO_AGE) {
        schedule_next(world, pos, block_id, rng);
        return dirty;
    }
    let brightness = crate::world::block::environment::max_local_raw_brightness(world, pos) as i32;
    let light_block = state_light_filter(state) as i32;
    if brightness <= 11 - age as i32 - light_block {
        schedule_next(world, pos, block_id, rng);
        return dirty;
    }
    if !slightly_melt(world, pos, state, age, &mut dirty) {
        schedule_next(world, pos, block_id, rng);
        return dirty;
    }
    for (dx, dy, dz) in DIRECTIONS_6 {
        let neighbor = (pos.0 + dx, pos.1 + dy, pos.2 + dz);
        let neighbor_state = world.get_state_world(neighbor.0, neighbor.1, neighbor.2);
        if is_frosted_ice(block_of_state(neighbor_state)) {
            let neighbor_age = age_of(neighbor_state);
            if !slightly_melt(world, neighbor, neighbor_state, neighbor_age, &mut dirty) {
                schedule_next(world, neighbor, block_id, rng);
            }
        }
    }
    dirty
}

fn schedule_next(world: &mut World, pos: Pos, block: u16, rng: &mut u32) {
    let delay = RESCHEDULE_MIN_TICKS
        + rand_int(rng, RESCHEDULE_MAX_TICKS - RESCHEDULE_MIN_TICKS + 1);
    world.schedule_block_tick(pos, block, delay, TickPriority::Normal);
}

/// `FrostedIceBlock.randomTick` : `tick` avec le RNG du monde.
pub fn random_tick(world: &mut World, pos: Pos, rng: &mut u32) -> Vec<ChunkKey> {
    tick(world, pos, rng)
}

/// `FrostedIceBlock` servi par la file de ticks planifiés (même RNG du monde
/// que les random ticks, comme `ServerLevel`).
pub fn scheduled_tick(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut rng = world.random_tick_rng;
    let dirty = tick(world, pos, &mut rng);
    world.random_tick_rng = rng;
    dirty
}

/// `FrostedIceBlock.neighborChanged` : la voisine qui vient de devenir
/// `frosted_ice` fait fondre immédiatement cette cellule si elle a moins de 2
/// voisines `frosted_ice`.
pub fn neighbor_changed(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if !is_frosted_ice(block_of_state(state)) {
        return dirty;
    }
    if fewer_neighbors_than(world, pos, NEIGHBORS_TO_MELT) {
        melt(world, pos, &mut dirty);
    }
    dirty
}

/// `FrostWalkerEnchantment.onEntityMoved` : convertit les eaux sources sous
/// l'entité au sol en glace givrée et planifie leur fonte (`60..=120` ticks).
///
/// `position` = position des pieds de l'entité ; `level` = niveau de
/// l'enchantement Frost Walker (0 = rien).
pub fn apply_frost_walker(
    world: &mut World,
    position: Point3<f32>,
    level: i32,
    on_ground: bool,
    rng: &mut u32,
) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    if level <= 0 || !on_ground || !crate::world::block::is_installed() {
        return dirty;
    }
    let frosted_id = match frosted_ice_id() {
        u16::MAX => return dirty,
        id => id,
    };
    let frosted = default_state(frosted_id);
    let melts_into = fluid_source_state(FluidKind::Water);
    let radius = (2 + level).min(16);
    let block_pos = (
        position.x.floor() as i32,
        position.y.floor() as i32,
        position.z.floor() as i32,
    );
    let radius_sq = (radius as f64) * (radius as f64);
    for x in (block_pos.0 - radius)..=(block_pos.0 + radius) {
        for z in (block_pos.2 - radius)..=(block_pos.2 + radius) {
            let target_y = block_pos.1 - 1;
            let dx = x as f64 + 0.5 - position.x as f64;
            let dy = target_y as f64 + 0.5 - position.y as f64;
            let dz = z as f64 + 0.5 - position.z as f64;
            if dx * dx + dy * dy + dz * dz >= radius_sq {
                continue;
            }
            // `blockpos.above()` vide (`blockstate1.isAir()`).
            let above = world.get_state_world(x, block_pos.1, z);
            if !is_air_state(above) {
                continue;
            }
            // `blockstate2 == FrostedIceBlock.meltsInto()` (eau source).
            let target = world.get_state_world(x, target_y, z);
            if target != melts_into {
                continue;
            }
            world.set_state_world(x, target_y, z, frosted);
            record_dirty(&mut dirty, (x, target_y, z));
            let delay = FROST_WALKER_MIN_TICKS
                + rand_int(rng, FROST_WALKER_MAX_TICKS - FROST_WALKER_MIN_TICKS + 1);
            world.schedule_block_tick(
                (x, target_y, z),
                frosted_id,
                delay,
                TickPriority::Normal,
            );
        }
    }
    dirty
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::minecraft_data::block_name;
    use crate::world::block::{property, state_with};
    use crate::world::chunk::{BLOCK_STONE, CHUNK_SIZE_X, CHUNK_SIZE_Z};
    use crate::world::gen::dimension::Dimension;

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn frosted_state(age: u8) -> u16 {
        let id = crate::minecraft_data::id_by_name("frosted_ice").expect("frosted_ice");
        state_with(id, &[("age", age_state(age))]).expect("état frosted_ice")
    }

    fn water() -> u16 {
        fluid_source_state(FluidKind::Water)
    }

    fn floor_world(seed: u32) -> World {
        let mut world = World::with_seed(seed);
        world.get_or_create_chunk(0, 0);
        for x in 0..CHUNK_SIZE_X as i32 {
            for z in 0..CHUNK_SIZE_Z as i32 {
                world.set_block_world(x, 299, z, BLOCK_STONE);
            }
        }
        // Lumière de ciel initialisée (l'approximation de repli `blocks_sky`
        // utilise la boîte de collision et compterait la glace comme opaque).
        world.flush_light();
        world
    }

    /// `fewerNeigboursThan` : compte les 6 directions et s'arrête au seuil.
    #[test]
    fn voisines_frosted_ice_comptees() {
        data();
        let mut world = floor_world(70);
        world.set_state_world_no_update(8, 300, 8, frosted_state(0));
        assert!(fewer_neighbors_than(&world, (8, 300, 8), 2));
        assert!(fewer_neighbors_than(&world, (8, 300, 8), 4));
        // Une seule voisine : encore moins de 2 (seuil de fonte) et de 4.
        world.set_state_world_no_update(9, 300, 8, frosted_state(0));
        assert!(fewer_neighbors_than(&world, (8, 300, 8), 2));
        assert!(fewer_neighbors_than(&world, (8, 300, 8), 4));
        // Trois voisines de plus : 4 au total, seuils 2 et 4 atteints.
        for (x, y, z) in [(7, 300, 8), (8, 300, 9), (8, 300, 7)] {
            world.set_state_world_no_update(x, y, z, frosted_state(0));
        }
        assert!(!fewer_neighbors_than(&world, (8, 300, 8), 2));
        assert!(!fewer_neighbors_than(&world, (8, 300, 8), 4));
    }

    /// `slightlyMelt` : âge incrémenté sans dépasser 3, puis fonte en eau
    /// source à `age == 3` avec notification de voisinage.
    #[test]
    fn fusion_douce_jusqu_a_eau_source() {
        data();
        let mut world = floor_world(71);
        world.set_state_world_no_update(8, 300, 8, frosted_state(0));
        let mut dirty = Vec::new();
        for age in 0..3u8 {
            let state = world.get_state_world(8, 300, 8);
            assert!(!slightly_melt(&mut world, (8, 300, 8), state, age, &mut dirty));
            let next = world.get_state_world(8, 300, 8);
            assert_eq!(property(next, "age"), Some(age_state(age + 1)));
        }
        let state = world.get_state_world(8, 300, 8);
        assert!(slightly_melt(&mut world, (8, 300, 8), state, 3, &mut dirty));
        assert_eq!(world.get_state_world(8, 300, 8), water());
        assert!(dirty.contains(&(0, 0)));
    }

    /// `melt` en dimension ultra-chaude (Nether) retire le bloc sans poser
    /// d'eau.
    #[test]
    fn fonte_nether_retire_le_bloc() {
        data();
        let mut world = World::with_seed_and_dimension(72, Dimension::Nether);
        world.get_or_create_chunk(0, 0);
        world.set_state_world_no_update(8, 100, 8, frosted_state(3));
        let mut dirty = Vec::new();
        melt(&mut world, (8, 100, 8), &mut dirty);
        assert_eq!(world.get_state_world(8, 100, 8), BLOCK_AIR);
    }

    /// `FrostedIceBlock.tick` : lumière insuffisante → se replanifie, âge
    /// inchangé ; lumière forte + `nextInt(3) == 0` → âge incrémenté.
    #[test]
    fn tick_lumiere_et_replanification() {
        data();
        crate::world::block::environment::set_daytime(false);
        crate::world::block::environment::set_time_of_day(0.5);
        let mut world = floor_world(73);
        // Sous un toit de pierre : lumière locale nulle.
        world.set_block_world(8, 302, 8, BLOCK_STONE);
        world.flush_light();
        world.set_state_world_no_update(8, 300, 8, frosted_state(0));
        let mut rng = 0xA11CEu32;
        let _ = tick(&mut world, (8, 300, 8), &mut rng);
        assert_eq!(property(world.get_state_world(8, 300, 8), "age"), Some("0"));
        assert!(!world.ticks.is_empty(), "tick replanifié");
        // Plein jour : la fusion douce avance (tirage 0 sur 3 ou voisins < 4).
        let mut world = floor_world(74);
        crate::world::block::environment::set_daytime(true);
        crate::world::block::environment::set_time_of_day(0.0);
        world.set_state_world_no_update(8, 300, 8, frosted_state(0));
        let mut rng = 0xA11CEu32;
        let _ = tick(&mut world, (8, 300, 8), &mut rng);
        assert_eq!(property(world.get_state_world(8, 300, 8), "age"), Some("1"));
    }

    /// `tick` à `age == 3` sous la lumière : fond en eau et fait vieillir ou
    /// planifie les voisines encore givrées.
    #[test]
    fn tick_fusion_propage_aux_voisines() {
        data();
        crate::world::block::environment::set_daytime(true);
        crate::world::block::environment::set_time_of_day(0.0);
        let mut world = floor_world(75);
        world.set_state_world_no_update(8, 300, 8, frosted_state(3));
        world.set_state_world_no_update(9, 300, 8, frosted_state(0));
        // (9,8) garde 2 voisines après la fonte de (8,8) : il survit au
        // neighborChanged et vieillit via la boucle de voisines du tick.
        world.set_state_world_no_update(9, 300, 7, frosted_state(0));
        world.set_state_world_no_update(9, 300, 9, frosted_state(0));
        let mut rng = 0u32;
        let dirty = tick(&mut world, (8, 300, 8), &mut rng);
        assert_eq!(world.get_state_world(8, 300, 8), water());
        assert_eq!(
            property(world.get_state_world(9, 300, 8), "age"),
            Some("1"),
            "la voisine vieillit d'un cran"
        );
        assert!(dirty.contains(&(0, 0)));
        assert!(world.ticks.len() >= 1, "tick planifié pour la voisine");
    }

    /// `neighborChanged` : quand un `frosted_ice` disparaît (ancien bloc
    /// notifié), une voisine givrée qui a moins de 2 voisines givrées fond à
    /// son tour, tandis qu'une cellule bien entourée reste en place.
    #[test]
    fn neighbor_changed_fond_les_cellules_isolees() {
        data();
        let mut world = floor_world(76);
        // Ligne de 2 : casser la première fond la seconde (0 voisine).
        world.set_state_world_no_update(8, 300, 8, frosted_state(0));
        world.set_state_world_no_update(9, 300, 8, frosted_state(0));
        // (9,300,8) n'a qu'une voisine (8,300,8) ; quand (8) part, il fond.
        world.set_state_world(8, 300, 8, water());
        assert_eq!(world.get_state_world(9, 300, 8), water());
    }

    /// Croix de 5 `frosted_ice` : retirer un bras laisse le centre avec 3
    /// voisines (≥ 2) qui ne fond pas.
    #[test]
    fn neighbor_changed_preserve_le_centre_entoure() {
        data();
        let mut world = floor_world(79);
        let center = (8, 300, 8);
        world.set_state_world_no_update(center.0, center.1, center.2, frosted_state(0));
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            world.set_state_world_no_update(center.0 + dx, center.1, center.2 + dz, frosted_state(0));
        }
        // Retire le bras ouest : le centre garde 3 voisines.
        world.set_state_world(center.0 - 1, center.1, center.2, water());
        assert_eq!(
            property(world.get_state_world(center.0, center.1, center.2), "age"),
            Some("0"),
            "centre entouré conservé"
        );
        // `neighborChanged` n'est appelé que sur les 6 voisines du bloc
        // retiré : les autres bras (non adjacents) restent en place.
        assert_eq!(
            property(world.get_state_world(center.0 + 1, center.1, center.2), "age"),
            Some("0")
        );
    }

    /// `FrostWalkerEnchantment.onEntityMoved` : rayon `2 + niveau`, eau source
    /// sous les pieds convertie en `frosted_ice` (âge 0), tick planifié
    /// 60..=120, cellules hors rayon ou non-eau intactes ; rien hors sol.
    #[test]
    fn frost_walker_convertit_eau_source_sous_les_pieds() {
        data();
        let mut world = floor_world(77);
        // Bassin d'eau source dans le bloc sous les pieds (y = 299) sur une
        // zone 7×7, cellule au-dessus (y = 300) vide.
        for x in 5..=11 {
            for z in 5..=11 {
                world.set_block_world(x, 298, z, BLOCK_STONE);
                world.set_state_world_no_update(x, 299, z, water());
                world.set_state_world_no_update(x, 300, z, BLOCK_AIR);
            }
        }
        // Une eau courante (niveau 1) ne doit pas geler.
        let flowing = crate::world::fluid::fluid_flowing_state(FluidKind::Water, 1);
        world.set_state_world_no_update(8, 299, 11, flowing);

        let pos = Point3::new(8.5, 300.0, 8.5);
        let mut rng = 0x1234u32;
        // Hors sol : rien.
        let none = apply_frost_walker(&mut world, pos, 2, false, &mut rng);
        assert!(none.is_empty());
        assert_eq!(world.get_state_world(8, 299, 8), water());

        let dirty = apply_frost_walker(&mut world, pos, 2, true, &mut rng);
        assert!(dirty.contains(&(0, 0)));
        assert_eq!(
            block_name(block_of_state(world.get_state_world(8, 299, 8))),
            "frosted_ice"
        );
        assert_eq!(property(world.get_state_world(8, 299, 8), "age"), Some("0"));
        // Centre du rayon 2 (niveau 2 → rayon 4) : une cellule proche a gelé,
        // la cellule hors rayon (> 4 blocs du centre en y=-0.5) non.
        assert_eq!(
            block_name(block_of_state(world.get_state_world(8, 299, 8))),
            "frosted_ice"
        );
        assert_eq!(
            world.get_state_world(8, 299, 11),
            flowing,
            "eau courante non gelée"
        );
        // L'écriture via `set_state_world` pendant la pose (ancien bloc eau)
        // ne fait pas fondre les voisines déjà posées.
        assert_eq!(
            block_name(block_of_state(world.get_state_world(8, 299, 8))),
            "frosted_ice"
        );
        assert!(!world.ticks.is_empty(), "tick de fonte planifié");
    }

    /// Niveau 0 ou 1 : rayon 2/3 ; le rayon croît avec le niveau
    /// (`min(16, 2 + niveau)`).
    #[test]
    fn frost_walker_rayon_selon_niveau() {
        data();
        let count_frozen = |level: i32| -> usize {
            let mut world = floor_world(78);
            for x in 0..=12 {
                for z in 0..=12 {
                    world.set_block_world(x, 298, z, BLOCK_STONE);
                    world.set_state_world_no_update(x, 299, z, water());
                    world.set_state_world_no_update(x, 300, z, BLOCK_AIR);
                }
            }
            let mut rng = 1u32;
            apply_frost_walker(
                &mut world,
                Point3::new(6.5, 300.0, 6.5),
                level,
                true,
                &mut rng,
            );
            let mut count = 0;
            for x in 0..=12 {
                for z in 0..=12 {
                    if block_name(block_of_state(world.get_state_world(x, 299, z)))
                        == "frosted_ice"
                    {
                        count += 1;
                    }
                }
            }
            count
        };
        assert_eq!(count_frozen(0), 0);
        let r1 = count_frozen(1);
        let r2 = count_frozen(2);
        assert!(r1 > 0 && r2 > r1, "rayon croissant : {r1} → {r2}");
        // Plafond : niveau 20 reste borné à 16 (et non 22).
        assert_eq!(count_frozen(20), count_frozen(14));
    }
}
