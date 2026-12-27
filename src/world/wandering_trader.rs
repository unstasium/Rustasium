// world/wandering_trader.rs — Marchand errant (`WanderingTraderSpawner`,
// Minecraft Java 1.20.1).
//
// Portage de `mcp_reborn/.../world/entity/npc/WanderingTraderSpawner.java` :
//   · état `tickDelay` (1200, transitoire), `spawnDelay` (24000 par défaut) et
//     `spawnChance` (25 par défaut, bornée 25..=75) ; le constructeur Java
//     remet `spawnDelay = 24000` et `spawnChance = 25` quand les deux valent 0 ;
//   · `tick(level, spawnEnemies, spawnFriendlies)` : règle `doTraderSpawning`
//     (sinon retour immédiat, sans décrémenter `tickDelay`), décrément de
//     `tickDelay` (1200 ticks = 60 s), retrait de 1200 à `spawnDelay`
//     (24000 ticks = 20 min), puis vérification `doMobSpawning` ; à l'échéance,
//     tirage `random.nextInt(100) > spawnChance` (l'ancienne chance sert au
//     tirage, la nouvelle est déjà bornée +25 : 25→50→75), puis tentative ;
//     succès → `spawnChance = 25` ;
//   · `spawn(level)` : tirage `random.nextInt(10) == 0` (1 chance sur 10 par
//     cycle), POI `PoiTypes.MEETING` le plus proche dans 48 blocs du joueur
//     (repli : position du joueur), puis `findSpawnPositionNear` (10 essais
//     dans un carré ±48, hauteur `WORLD_SURFACE`, placement `ON_GROUND`),
//     `hasEnoughSpace` (volume 2×3×2 sans collision), biome hors
//     `#minecraft:without_wandering_trader_spawns`, apparition du marchand et de
//     deux lamas marchands (`TraderLlama`) dans 4 blocs ;
//   · côté marchand : `DespawnDelay = 48000` posé au spawn, `maybeDespawn()`
//     décrémente si le marchand ne commerce pas et le retire à 0.
//
// Écarts documentés (aucune invention) :
//   · le tirage `RandomSource.create()` du spawner Java est indépendant du
//     `level.random` ; le moteur utilise le PRNG de l'app (`App::rng`) fourni
//     par l'appelant (même séquence pour une même graine de test, pas la même
//     que Java) ;
//   · la laisse des `TraderLlama` vers le marchand (`setLeashedTo`, NBT
//     `Leash` vers l'UUID du marchand) n'est pas représentée par
//     `entity::leash::LeashHolder` (joueur ou nœud de clôture seulement) : les
//     deux lamas sont créés à côté du marchand sans laisse (écart documenté) ;
//   · la vérification `PoiManager.find` utilise le POI `Meeting` le plus
//     proche chargé (`PoiManager::nearest_within`, distance euclidienne) au
//     lieu de la recherche par section/occupation `ANY` de Vanilla ;
//   · `isSpawnPositionOk(ON_GROUND)` est approché par les formes de collision
//     moteur : sol porteur (`isFaceSturdy(UP)` via boîtes de collision non
//     vides + émission < 14), pieds/tête sans collision ni fluide, AABB du
//     marchand libre ; `isBlockDangerous`/`PREVENT_MOB_SPAWNING_INSIDE` ne
//     sont pas distingués bloc par bloc ;
//   · `GameRules.doTraderSpawning` et `doMobSpawning` sont lus par l'appelant
//     et passés à [`WanderingTraderSpawner::tick_decision`] ;
//   · les buts Vanilla du marchand (`UseItemGoal` invisibilité/lait,
//     `TradeWithPlayerGoal`, `LookAtTradingPlayerGoal`,
//     `WanderToPositionGoal`, `MoveTowardsRestrictionGoal`, `InteractGoal`,
//     `LookAtPlayerGoal<Mob>`) sont portés par `GoalSelector`
//     (`entity/ai/tables.rs`, `entity/mob.rs`) ; le marchand n'utilise plus le
//     Brain villageois (`Mob::tick_ctx_with_view` réserve `villager::run_brain`
//     à `MobKind::Villager`). `restrictTo(pos, 16)` est appliqué au spawn par
//     l'appelant ; `WanderTarget` est persisté (`entities.json` et NBT Java).

use cgmath::Vector3;

use crate::physics::collision::block_collision_boxes_for_state_at;
use crate::world::block::block_of_state;
use crate::world::chunk::{BLOCK_AIR, CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};
use crate::world::poi::PoiType;
use crate::world::world::World;

/// `WanderingTraderSpawner.DEFAULT_TICK_DELAY` (1200 ticks).
pub const DEFAULT_TICK_DELAY: i32 = 1200;
/// `WanderingTraderSpawner.DEFAULT_SPAWN_DELAY` (24000 ticks).
pub const DEFAULT_SPAWN_DELAY: i32 = 24000;
/// `WanderingTraderSpawner.MIN_SPAWN_CHANCE` (25 %).
pub const MIN_SPAWN_CHANCE: i32 = 25;
/// `WanderingTraderSpawner.MAX_SPAWN_CHANCE` (75 %).
pub const MAX_SPAWN_CHANCE: i32 = 75;
/// `WanderingTraderSpawner.SPAWN_CHANCE_INCREASE` (+25 par cycle).
pub const SPAWN_CHANCE_INCREASE: i32 = 25;
/// `WanderingTraderSpawner.SPAWN_ONE_IN_X_CHANCE` (1 chance sur 10).
pub const SPAWN_ONE_IN_X_CHANCE: u32 = 10;
/// `WanderingTraderSpawner.NUMBER_OF_SPAWN_ATTEMPTS` (10 essais).
pub const SPAWN_ATTEMPTS: u32 = 10;
/// Portée de recherche du POI `meeting` autour du joueur (48 blocs).
pub const POI_SEARCH_RANGE: f64 = 48.0;
/// Portée de `findSpawnPositionNear` pour le marchand (48 blocs).
pub const TRADER_SPAWN_RANGE: i32 = 48;
/// Portée de `findSpawnPositionNear` pour chaque lama (4 blocs).
pub const LLAMA_SPAWN_RANGE: i32 = 4;
/// Nombre de lamas marchands créés avec le marchand (`tryToSpawnLlamaFor` ×2).
pub const TRADER_LLAMA_COUNT: usize = 2;
/// `WanderingTrader` : `setDespawnDelay(48000)` par le spawner.
pub const TRADER_DESPAWN_DELAY: i32 = 48000;
/// `WanderingTrader` : `restrictTo(blockpos1, 16)` par le spawner.
pub const TRADER_RESTRICT_RADIUS: i32 = 16;
/// Tag de biomes interdisant l'apparition du marchand errant.
pub const WITHOUT_TRADER_BIOMES_TAG: &str = "without_wandering_trader_spawns";

/// État du spawner de marchand errant (`WanderingTraderSpawner`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WanderingTraderSpawner {
    /// `tickDelay` : compte à rebours de 1200 ticks (non persisté en Vanilla).
    pub tick_delay: i32,
    /// `spawnDelay` : compte à rebours de 24000 ticks (`level.dat`
    /// `WanderingTraderSpawnDelay`).
    pub spawn_delay: i32,
    /// `spawnChance` : chance courante en pourcentage (`level.dat`
    /// `WanderingTraderSpawnChance`).
    pub spawn_chance: i32,
}

impl Default for WanderingTraderSpawner {
    /// Constructeur Vanilla avec `spawnDelay == 0 && spawnChance == 0` :
    /// valeurs par défaut `tickDelay = 1200`, `spawnDelay = 24000`,
    /// `spawnChance = 25`.
    fn default() -> Self {
        Self {
            tick_delay: DEFAULT_TICK_DELAY,
            spawn_delay: DEFAULT_SPAWN_DELAY,
            spawn_chance: MIN_SPAWN_CHANCE,
        }
    }
}

impl WanderingTraderSpawner {
    pub fn new() -> Self {
        Self::default()
    }

    /// Restaure l'état persisté (`WanderingTraderSpawnDelay` /
    /// `WanderingTraderSpawnChance`) avec la règle du constructeur Java : les
    /// deux champs à 0 reprennent les valeurs par défaut (24000 / 25).
    /// `tickDelay` repart toujours à 1200 (transitoire chez Vanilla).
    pub fn from_saved(spawn_delay: i32, spawn_chance: i32) -> Self {
        if spawn_delay == 0 && spawn_chance == 0 {
            Self::default()
        } else {
            Self {
                tick_delay: DEFAULT_TICK_DELAY,
                spawn_delay,
                spawn_chance,
            }
        }
    }

    /// `WanderingTraderSpawner.tick` : avance les compteurs et renvoie `true`
    /// quand la chance a été tirée avec succès (l'appelant doit alors tenter
    /// `spawn()` puis appeler [`Self::on_spawn_result`]).
    ///
    /// L'ordre exact des tirages et des mises à jour est celui de Java :
    /// `tickDelay`, `spawnDelay`, garde `doMobSpawning`, mémorisation de
    /// l'ancienne chance, borne `+25` sur `[25, 75]`, puis
    /// `nextInt(100) > oldChance`.
    pub fn tick_decision(
        &mut self,
        do_trader_spawning: bool,
        do_mob_spawning: bool,
        rng: &mut u32,
    ) -> bool {
        if !do_trader_spawning {
            return false;
        }
        self.tick_delay -= 1;
        if self.tick_delay > 0 {
            return false;
        }
        self.tick_delay = DEFAULT_TICK_DELAY;
        self.spawn_delay -= DEFAULT_TICK_DELAY;
        if self.spawn_delay > 0 {
            return false;
        }
        self.spawn_delay = DEFAULT_SPAWN_DELAY;
        if !do_mob_spawning {
            return false;
        }
        let previous = self.spawn_chance;
        self.spawn_chance = (self.spawn_chance + SPAWN_CHANCE_INCREASE)
            .clamp(MIN_SPAWN_CHANCE, MAX_SPAWN_CHANCE);
        if crate::entity::rand_int(rng, 100) as i32 > previous {
            return false;
        }
        true
    }

    /// Résultat de la tentative `spawn()` : un succès remet `spawnChance` à 25.
    pub fn on_spawn_result(&mut self, spawned: bool) {
        if spawned {
            self.spawn_chance = MIN_SPAWN_CHANCE;
        }
    }
}

/// Hauteur `WORLD_SURFACE` (premier Y libre au-dessus du plus haut bloc
/// non-air) de la colonne `(x, z)` en coordonnées moteur.
pub fn world_surface_y(world: &World, x: i32, z: i32) -> i32 {
    let cx = x.div_euclid(CHUNK_SIZE_X as i32);
    let cz = z.div_euclid(CHUNK_SIZE_Z as i32);
    if let Some(chunk) = world.get_chunk(cx, cz) {
        if let Ok(chunk) = chunk.lock() {
            let lx = x.rem_euclid(CHUNK_SIZE_X as i32) as usize;
            let lz = z.rem_euclid(CHUNK_SIZE_Z as i32) as usize;
            if let Some(top) = chunk.highest_non_air_y(lx, lz) {
                return top as i32 + 1;
            }
            return 0;
        }
    }
    // Chunk non chargé : heightmap du générateur (`base_height - 1 - min_y`
    // est le Y du bloc de surface, donc le premier Y libre est +1).
    world.get_height(x as f32 + 0.5, z as f32 + 0.5) as i32 + 1
}

/// Vrai si le bloc à `(x, y, z)` est sans collision (`isValidEmptySpawnBlock`
/// simplifié : pas de boîte de collision, pas d'eau/lave).
fn is_empty_spawn_block(world: &World, x: i32, y: i32, z: i32) -> bool {
    if y < 0 || y >= CHUNK_SIZE_Y as i32 {
        return false;
    }
    let state = world.get_state_world(x, y, z);
    let block = block_of_state(state);
    if block == crate::world::chunk::BLOCK_WATER || block == crate::world::chunk::BLOCK_LAVA {
        return false;
    }
    block_collision_boxes_for_state_at(world, x, y, z).is_empty()
}

/// `NaturalSpawner.isSpawnPositionOk(ON_GROUND, ..., WANDERING_TRADER)` :
/// sol porteur (`isFaceSturdy(UP)` + émission < 14), pieds et tête vides, puis
/// AABB du marchand (0.6 × 1.95, centré sur le bloc) sans collision.
pub fn spawn_position_ok(world: &World, x: i32, y: i32, z: i32) -> bool {
    if y <= 0 || y + 2 >= CHUNK_SIZE_Y as i32 {
        return false;
    }
    let below_state = world.get_state_world(x, y - 1, z);
    let below = block_of_state(below_state);
    if block_collision_boxes_for_state_at(world, x, y - 1, z).is_empty() {
        return false;
    }
    if crate::world::chunk::light::block_light_emission(below) >= 14 {
        return false;
    }
    if !is_empty_spawn_block(world, x, y, z) || !is_empty_spawn_block(world, x, y + 1, z) {
        return false;
    }
    // `level.noCollision(entityType.getAABB(x + 0.5, y, z + 0.5))` avec la
    // largeur/hauteur du marchand errant (EntityType.java : 0.6 × 1.95).
    let half_w = 0.3_f32;
    let (x0, x1) = (
        (x as f32 + 0.5 - half_w).floor() as i32,
        (x as f32 + 0.5 + half_w).floor() as i32,
    );
    let (z0, z1) = (
        (z as f32 + 0.5 - half_w).floor() as i32,
        (z as f32 + 0.5 + half_w).floor() as i32,
    );
    let y1 = (y as f32 + 1.95 - 1.0e-4).floor() as i32;
    for by in y..=y1 {
        for bx in x0..=x1 {
            for bz in z0..=z1 {
                if !block_collision_boxes_for_state_at(world, bx, by, bz).is_empty() {
                    return false;
                }
            }
        }
    }
    true
}

/// `WanderingTraderSpawner.hasEnoughSpace` : le volume `[x, x+1] × [y, y+2] ×
/// [z, z+1]` (2×3×2 blocs) ne contient aucune forme de collision.
pub fn has_enough_space(world: &World, x: i32, y: i32, z: i32) -> bool {
    for by in y..y + 3 {
        for bx in x..=x + 1 {
            for bz in z..=z + 1 {
                if by < 0 || by >= CHUNK_SIZE_Y as i32 {
                    return false;
                }
                if !block_collision_boxes_for_state_at(world, bx, by, bz).is_empty() {
                    return false;
                }
            }
        }
    }
    true
}

/// `WanderingTraderSpawner.findSpawnPositionNear` : 10 essais dans
/// `[center - range, center + range]` en X/Z, surface `WORLD_SURFACE`, premier
/// emplacement valide (`spawn_position_ok`).
pub fn find_spawn_position_near(
    world: &World,
    center: (i32, i32, i32),
    range: i32,
    rng: &mut u32,
) -> Option<(i32, i32, i32)> {
    let span = (range * 2) as u32;
    for _ in 0..SPAWN_ATTEMPTS {
        let dx = crate::entity::rand_int(rng, span) as i32 - range;
        let dz = crate::entity::rand_int(rng, span) as i32 - range;
        let x = center.0 + dx;
        let z = center.2 + dz;
        let y = world_surface_y(world, x, z);
        if spawn_position_ok(world, x, y, z) {
            return Some((x, y, z));
        }
    }
    None
}

/// Point de rassemblement (`PoiTypes.MEETING` le plus proche dans 48 blocs du
/// joueur, repli sur la position du joueur).
pub fn meeting_point_or_player(world: &World, player_block: (i32, i32, i32)) -> (i32, i32, i32) {
    let from = crate::world::gen::feature::Pos::new(player_block.0, player_block.1, player_block.2);
    world
        .pois
        .nearest_within(from, PoiType::Meeting, POI_SEARCH_RANGE)
        .map(|r| (r.pos.x, r.pos.y, r.pos.z))
        .unwrap_or(player_block)
}

/// Vrai si le biome à `(x, y, z)` appartient au tag
/// `#minecraft:without_wandering_trader_spawns` (`WanderingTraderSpawner.spawn`).
pub fn biome_forbids_trader_spawn(world: &World, x: i32, y: i32, z: i32) -> bool {
    let Some(biome) = world.biome_id_at(x, y, z) else {
        return false;
    };
    let seed = world.generator.seed();
    let dimension = world.dimension;
    crate::world::gen::with_world_gen_dim(seed, dimension, |g| {
        g.structures
            .biome_tags
            .get(WITHOUT_TRADER_BIOMES_TAG)
            .contains(&biome)
    })
    .unwrap_or(false)
}

/// Construit la position de pieds du marchand (centre du bloc : `x + 0.5`,
/// `y`, `z + 0.5`).
pub fn spawn_feet(pos: (i32, i32, i32)) -> Vector3<f32> {
    Vector3::new(pos.0 as f32 + 0.5, pos.1 as f32, pos.2 as f32 + 0.5)
}

/// Vrai si un bloc est de l'air (helper de test/validation).
pub fn is_air_block(world: &World, x: i32, y: i32, z: i32) -> bool {
    world.get_block_world(x, y, z) == BLOCK_AIR
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chance_et_delais_du_spawner_fideles() {
        let s = WanderingTraderSpawner::new();
        assert_eq!(s.tick_delay, 1200);
        assert_eq!(s.spawn_delay, 24000);
        assert_eq!(s.spawn_chance, 25);
        // `from_saved(0, 0)` applique le constructeur Java : défauts.
        assert_eq!(WanderingTraderSpawner::from_saved(0, 0), s);
        let mut rng = 1u32;
        // `doTraderSpawning=false` : le tickDelay n'est même pas décrémenté.
        let mut saved = WanderingTraderSpawner::from_saved(1200, 50);
        saved.tick_delay = 1;
        assert!(!saved.tick_decision(false, true, &mut rng));
        assert_eq!(saved.tick_delay, 1);
        assert_eq!(saved.spawn_delay, 1200);
        // tickDelay expire : remis à 1200, spawnDelay 1200 − 1200 = 0 remis à
        // 24000 ; `doMobSpawning=false` coupe avant la chance (inchangée).
        assert!(!saved.tick_decision(true, false, &mut rng));
        assert_eq!(saved.tick_delay, 1200);
        assert_eq!(saved.spawn_delay, 24000);
        assert_eq!(saved.spawn_chance, 50);
        // spawnDelay restant > 0 : pas de tirage, aucun changement de chance.
        saved.spawn_delay = 2400;
        saved.tick_delay = 1;
        assert!(!saved.tick_decision(true, true, &mut rng));
        assert_eq!(saved.spawn_delay, 1200);
        assert_eq!(saved.spawn_chance, 50);
    }

    #[test]
    fn montee_de_chance_et_remise_a_25_apres_succes() {
        let mut s = WanderingTraderSpawner::from_saved(DEFAULT_TICK_DELAY, 25);
        let mut rng = 0u32;
        let mut attempts = 0;
        loop {
            s.tick_delay = 1;
            s.spawn_delay = DEFAULT_TICK_DELAY;
            let mut probe = s.clone();
            let hit = probe.tick_decision(true, true, &mut rng);
            assert_eq!(probe.spawn_chance, 50, "chance bornée +25 avant tirage");
            if hit {
                probe.on_spawn_result(true);
                assert_eq!(probe.spawn_chance, 25, "succès → chance remise à 25");
                break;
            }
            attempts += 1;
            assert!(attempts < 200, "aucun succès improbable");
        }
        // La borne haute : 75 maximum.
        let mut capped = WanderingTraderSpawner::from_saved(DEFAULT_TICK_DELAY, 200);
        capped.tick_delay = 1;
        let mut rng = 0u32;
        let _ = capped.tick_decision(true, true, &mut rng);
        assert_eq!(capped.spawn_chance, 75);
    }

    #[test]
    fn volume_has_enough_space_et_surface() {
        assert!(crate::minecraft_data::init());
        let mut world = World::with_seed(42);
        world.get_or_create_chunk(0, 0);
        let top = world_surface_y(&world, 8, 8);
        assert!(top > 0 && top < CHUNK_SIZE_Y as i32);
        world.set_block_world(8, top + 1, 8, crate::world::chunk::BLOCK_STONE);
        assert!(!has_enough_space(&world, 8, top, 8));
    }

    #[test]
    fn spawn_trouve_un_emplacement_sur_le_sol() {
        assert!(crate::minecraft_data::init());
        let mut world = World::with_seed(42);
        // Chunks vides construits à la main : plateforme de pierre en y=70.
        for cx in -1..=1 {
            for cz in -1..=1 {
                let arc = std::sync::Arc::new(std::sync::Mutex::new(
                    crate::world::chunk::Chunk::new(cx, cz),
                ));
                {
                    let mut c = arc.lock().unwrap();
                    for x in 0..16 {
                        for z in 0..16 {
                            c.set_block(x, 70, z, crate::world::chunk::BLOCK_STONE);
                        }
                    }
                }
                world.chunks.insert((cx, cz), arc);
            }
        }
        assert_eq!(world_surface_y(&world, 8, 8), 71);
        assert!(spawn_position_ok(&world, 8, 71, 8));
        let mut rng = 0x1234_5678u32;
        let found = find_spawn_position_near(&world, (8, 71, 8), 8, &mut rng)
            .expect("au moins un emplacement de spawn");
        assert!(spawn_position_ok(&world, found.0, found.1, found.2));
        assert!(has_enough_space(&world, found.0, found.1, found.2));
    }
}
