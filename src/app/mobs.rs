// app/mobs.rs — Intégration des mobs (P5a/P5b) et des projectiles dans la
// boucle de jeu.
//
// `update_mobs` est appelé **dans la même boucle à tick fixe 20 Hz** que la
// physique joueur (`app/frame.rs`, avec `update_items` et `update_projectiles`) :
// un pas = un tick pour chaque mob (physique + IA), puis :
//   1. **nourrissage** (P5c) : clic droit avec du blé en main → le mob
//      reproductible le plus proche (≤ 3.5 blocs) passe en love mode ;
//   2. **morts** (P5b) : PV ≤ 0 → XP créditée au joueur
//      (`self.worlds.experience`, table `MobKind::xp_points_sized`), puis
//      butin (`entity::drops`) sous forme d'`ItemEntity`, le mob est retiré
//      (les bébés ne droppent ni XP ni butin) ;
//   3. **reproduction** (P5c) : partenaires assignés puis naissances
//      (`entity::breeding::resolve_breeding`, bébés à l'échelle 0.5) ;
//   4. désépawn à distance et cycle de spawn (1 s) ;
//   5. répulsion joueur↔mobs ;
//   6. **tirs** : `Mob::take_pending_projectile` (flèches de squelette/stray,
//      `RangedBowAttackGoal`) entre dans le registre `entity::projectile`.
//
// `update_projectiles` (tick fixe, appelé **avant** `update_mobs` dans
// `frame.rs`) : physique + impacts des projectiles (mobs/joueur), ramassage des
// flèches plantées (1 flèche), ponte des œufs (1/8), désépawn hors portée. Une
// flèche qui tue un mob laisse son butin et ses statistiques au **même tick**
// (`update_mobs` traite les morts juste après).
//
// Collision joueur↔mob : `physics/player.rs` ne prend que les blocs comme
// obstacles (`resolve_collision` balaye le monde). La séparation joueur↔mobs
// est donc faite après le tick : joueur en mouvement → repoussé hors de l'AABB
// du mob (il ne peut pas traverser) ; joueur immobile → c'est le mob qui est
// repoussé (séparation mutuelle façon Vanilla `Entity.push`, qui évite qu'un
// mob collé au joueur le fasse dériver sans fin). Choix documenté — le balayage
// complet devrait vivre dans `physics/**`, hors périmètre de cette étape.
//
// ── Branchement des PV joueur (P5b) ─────────────────────────────────────────
// `Mob::tick` retourne les dégâts du tick ; `update_mobs` **retourne leur
// somme** (`Option<f32>`, `None` = aucun coup) au lieu de les ignorer comme en
// P5a. La santé vit dans `entity::PlayerHealth` (hors périmètre main.rs) ;
// l'appelant la câble ainsi :
//
// ```ignore
// // main.rs : ajouter le champ à `App` :
// player_health: entity::PlayerHealth,
//
// // app/frame.rs, dans la boucle à tick fixe (après `update_mobs`) :
// if let Some(dmg) = self.update_mobs() {
//     self.player_health.apply_damage(dmg); // invulnérabilité 10 ticks intégrée
// }
// self.player_health.tick();                // régénération lente (1 PV / 4 s)
// if self.player_health.is_dead() && !self.dead {
//     self.dead = true;                     // écran de mort existant (`death.rs`)
//     self.death_ticks = 0;
//     self.targeted_block = None;
//     self.mining_target = None;
//     self.mining_progress = 0.0;
//     self.release_mouse();
//     if let Some(player) = self.player.as_mut() {
//         player.velocity = Vector3::new(0.0, 0.0, 0.0);
//     }
// }
// // `App::respawn_player` : `self.player_health.reset();`
// ```
//
// Le rendu (`renderer.set_entities`) consomme `Mob::render_data()` construit
// par `frame.rs` à chaque frame.

use cgmath::{InnerSpace, Point3, Vector3};
use winit::event::MouseButton;

use mc_anvil::nbt::Tag;

use crate::entity::breeding;
use crate::entity::drops;
use crate::entity::leash::{self, LeashHolder};
use crate::entity::lightning::{self, LightningBolt};
use crate::entity::mob::projectile::{self, ProjectileKind, TickOutcome};
use crate::entity::mob::{EquippedItem, Mob};
use crate::entity::registry::MobKind;
use crate::entity::spawn;
use crate::entity::villager;
use crate::entity::ItemEntity;
use crate::inventory::ItemStack;
use crate::minecraft_data::Profession;
use crate::world::gen::feature::Pos;
use crate::world::poi::PoiManager;
use crate::world::world::World;
use crate::*;

use crate::entity::boss::{
    Boss, BossContext, BossEvent, BossItem, BossParticleKind, BossProjectile, BossSound,
    BossTarget, DragonFight, DragonPart, EnderDragon, FightEvent, FightSpike, Wither,
    DRAGON_RESPAWN_XP, DRAGON_SPAWN_Y, WITHER_DECAY_AMPLIFIER, WITHER_DECAY_HARD_TICKS,
};
use crate::world::fishing::FishingEvent;
use crate::world::raid::{
    ominous_banner_meta, BadOmen, Difficulty, HeroOfTheVillage, RaidStatus, RaidWave,
    BAD_OMEN_DURATION_TICKS,
};

/// Contexte monde pour le tick des raids (`Raid.tick` : villages POI,
/// déplacement du centre, résolution du point de spawn).
struct AppRaidWorld<'a> {
    world: std::sync::MutexGuard<'a, World>,
}

impl crate::world::raid::RaidWorld for AppRaidWorld<'_> {
    fn raid_spawn_y(&self, x: i32, z: i32) -> Option<i32> {
        self.world.raid_spawn_y(x, z)
    }
    fn is_village(&self, pos: Pos) -> bool {
        self.world.is_village_at(pos)
    }
    fn nearby_village_section_center(&self, center: Pos) -> Option<Pos> {
        self.world.nearby_village_section_center(center)
    }
}
use crate::world::vehicle::{
    Boat, BoatKind, Minecart, MinecartKind, VehicleEvent, VehicleRef,
    PLAYER_MY_RIDING_OFFSET,
};

/// `finalizeSpawn` partiel des entités de templates jigsaw
/// (`StructureTemplate.placeEntities`, `MobSpawnType.STRUCTURE`) :
///   · `Horse.finalizeSpawn` : `Variant` + `Markings` aléatoires ;
///   · `Sheep.finalizeSpawn` : `getRandomSheepColor` ;
///   · `Cat.finalizeSpawn` : robe aléatoire (`DEFAULT_SPAWNS`, 10 robes) ;
///   · `Villager.finalizeSpawn` : `assignProfessionWhenSpawned = true` (géré
///     dans `spawn_pending_structure_entities`) ;
///   · `Mob.finalizeSpawn` : `leftHanded` 5 % (`LEFT_HANDED_SPAWN_CHANCE`) et
///     bonus permanent `FOLLOW_RANGE` (`AttributeModifier("Random spawn
///     bonus", triangle(0, 0.11485), MULTIPLY_BASE)`, Mob.java:1029-1031 —
///     appliqué ici via `Mob::apply_random_spawn_bonus`).
///
/// Écarts documentés : `Cat` ignore `CATS_SPAWN_AS_BLACK` (hutte de sorcière) et
/// `FULL_MOON_SPAWNS` (`all_black`) et `CATS_SPAWN_AS_BLACK` (hutte) sont
/// désormais portés ; `Llama`/
/// `AbstractHorse.randomizeAttributes` (attributs déjà tirés par `Mob::new`)
/// et les tirages d'équipement des monstres ne sont pas rejoués.
fn finalize_structure_mob(
    raw: &Tag,
    mob: &mut Mob,
    rng: &mut u32,
    in_swamp_hut: bool,
) {
    use crate::render::entity::variants::{
        CatVariant, HorseColor, HorseMarking, SheepColor,
    };
    let _ = raw;
    // `Mob.finalizeSpawn` : bonus générique de portée de poursuite.
    mob.apply_random_spawn_bonus(rng);
    match mob.kind {
        MobKind::Horse => {
            let color =
                HorseColor::ALL[crate::entity::rand_int(rng, 7) as usize];
            let marking =
                HorseMarking::ALL[crate::entity::rand_int(rng, 5) as usize];
            mob.variants.horse_color = Some(color);
            mob.variants.horse_marking = Some(marking);
        }
        MobKind::Sheep => {
            // `Sheep.getRandomSheepColor(RandomSource)`.
            let i = crate::entity::rand_int(rng, 100);
            let color = if i < 5 {
                SheepColor::Black
            } else if i < 10 {
                SheepColor::Gray
            } else if i < 15 {
                SheepColor::LightGray
            } else if i < 18 {
                SheepColor::Brown
            } else if crate::entity::rand_int(rng, 500) == 0 {
                SheepColor::Pink
            } else {
                SheepColor::White
            };
            mob.variants.sheep_color = Some(color);
        }
        MobKind::Cat => {
            // `Cat.finalizeSpawn` : `CatVariantTags.DEFAULT_SPAWNS` (10 robes,
            // `black` compris, hors `all_black`), puis `CATS_SPAWN_AS_BLACK`
            // force `all_black` et `setPersistenceRequired()` en hutte.
            const DEFAULT_CATS: [CatVariant; 10] = [
                CatVariant::Tabby,
                CatVariant::Black,
                CatVariant::Red,
                CatVariant::Siamese,
                CatVariant::BritishShorthair,
                CatVariant::Calico,
                CatVariant::Persian,
                CatVariant::Ragdoll,
                CatVariant::White,
                CatVariant::Jellie,
            ];
            let idx = crate::entity::rand_int(rng, DEFAULT_CATS.len() as u32) as usize;
            mob.variants.cat = Some(DEFAULT_CATS[idx]);
            if in_swamp_hut {
                mob.variants.cat = Some(CatVariant::AllBlack);
                mob.persistence_required = true;
            }
        }
        _ => {}
    }
    // `Mob.finalizeSpawn` (Mob.java:1032-1036) : tirage 5 % gaucher.
    mob.left_handed =
        crate::entity::rand01(rng) < crate::entity::mob::LEFT_HANDED_SPAWN_CHANCE;
}

/// Nom affiché d'un mob auteur de dégâts (`getDisplayName()` : nom
/// personnalisé sinon nom d'espèce traduit) et nom personnalisé éventuel de
/// l'arme en main (`ItemStack.hasCustomHoverName()` — le suffixe `.item` du
/// message de mort Vanilla n'apparaît que pour une arme renommée).
fn mob_attacker_damage_source(
    mob: &Mob,
    cause: crate::entity::damage_source::DamageCause,
) -> crate::entity::damage_source::DamageSource {
    let name = mob
        .custom_name
        .clone()
        .unwrap_or_else(|| mob.kind.display_name());
    let weapon = mob
        .equipment
        .main_hand
        .meta
        .as_ref()
        .and_then(|m| m.custom_name.clone())
        .filter(|n| !n.is_empty());
    crate::entity::damage_source::DamageSource::new(cause)
        .with_attacker(name)
        .with_custom_weapon(weapon)
}

/// Source de dégâts d'un projectile touchant le joueur (`DamageSource`
/// construit par chaque `onHitEntity` : flèche/trident/fireball/mob…).
fn projectile_damage_source(
    p: &projectile::Projectile,
    player_name: &str,
) -> crate::entity::damage_source::DamageSource {
    use crate::entity::damage_source::{DamageCause, DamageSource};
    use crate::entity::mob::projectile::{ProjectileKind, ProjectileOwner};
    let mut cause = match p.kind {
        ProjectileKind::Arrow | ProjectileKind::SpectralArrow => DamageCause::Arrow,
        ProjectileKind::Trident => DamageCause::Trident,
        ProjectileKind::Fireball
        | ProjectileKind::SmallFireball
        | ProjectileKind::DragonFireball => DamageCause::Fireball,
        ProjectileKind::WitherSkull | ProjectileKind::WitherSkullDangerous => {
            DamageCause::WitherSkull
        }
        ProjectileKind::ShulkerBullet
        | ProjectileKind::LlamaSpit
        | ProjectileKind::EvokerFangs => DamageCause::Mob,
        ProjectileKind::FireworkRocket => DamageCause::Fireworks,
        ProjectileKind::Snowball
        | ProjectileKind::Egg
        | ProjectileKind::EnderPearl
        | ProjectileKind::Potion
        | ProjectileKind::ExperienceBottle
        | ProjectileKind::EyeOfEnder => DamageCause::Thrown,
    };
    let attacker = match p.owner {
        ProjectileOwner::Player => Some(player_name.to_string()),
        ProjectileOwner::Mob => p.owner_kind.map(|k| k.display_name()),
    };
    // `UNATTRIBUTED_FIREBALL` : `msgId` `onFire` sans entité source.
    if attacker.is_none()
        && matches!(
            p.kind,
            ProjectileKind::Fireball | ProjectileKind::SmallFireball
        )
    {
        cause = DamageCause::OnFire;
    }
    let mut source = DamageSource::new(cause);
    source.attacker = attacker.map(|name| crate::entity::damage_source::FixedName::new(&name));
    source
}

/// Chunk moteur `(x, z)` d'une position monde (mêmes coordonnées que
/// `World::spawn_initial_mobs_for_chunk`).
fn mob_chunk_key(position: Vector3<f32>) -> (i32, i32) {
    (
        (position.x.floor() as i32)
            .div_euclid(crate::world::chunk::CHUNK_SIZE_X as i32),
        (position.z.floor() as i32)
            .div_euclid(crate::world::chunk::CHUNK_SIZE_Z as i32),
    )
}

impl App {
    /// `SkeletonTrapGoal.canUse`/`tick` : détecte les chevaux-squelettes
    /// piégés à portée du joueur et déclenche l'embuscade.
    fn trigger_skeleton_traps(&mut self) {
        let Some(player) = self.player else { return };
        if self.game_mode == gamerules::GameMode::Spectator
            || self.dead
            || self.player_health.is_dead()
        {
            return;
        }
        let ppos = Vector3::new(player.position.x, player.position.y, player.position.z);
        let mut triggers: Vec<usize> = Vec::new();
        for (i, mob) in self.mobs.iter().enumerate() {
            if mob.kind == MobKind::SkeletonHorse
                && mob.skeleton_trap
                && !mob.is_dead()
                && (mob.position - ppos).magnitude2() < 10.0 * 10.0
            {
                triggers.push(i);
            }
        }
        if triggers.is_empty() {
            return;
        }
        let inhabited_time = self
            .world
            .lock()
            .map(|world| {
                world.inhabited_time_at(
                    ppos.x.floor() as i32,
                    ppos.z.floor() as i32,
                )
            })
            .unwrap_or(0);
        let (_, special) = crate::ui::hud::difficulty_instance(
            self.worlds.difficulty.min(3) as i32,
            self.world_time,
            inhabited_time,
            crate::ui::hud::moon_brightness(self.world_time),
        );
        let mut rng = self.rng;
        for idx in triggers {
            if idx >= self.mobs.len() || !self.mobs[idx].skeleton_trap {
                continue;
            }
            let pos = self.mobs[idx].position;
            // `setTrap(false)`, `setTamed(true)`, `setAge(0)`.
            self.mobs[idx].skeleton_trap = false;
            self.mobs[idx].horse_tamed = true;
            self.mobs[idx].set_age(0);
            // Éclair `visualOnly` à la position du cheval.
            self.worlds
                .lightnings
                .push(LightningBolt::new(pos, true, &mut rng));
            // Squelette cavalier du cheval piégé.
            let mut skeleton = Mob::new(MobKind::Skeleton, pos, &mut rng);
            skeleton.equip_skeleton_trap(&mut rng, special);
            skeleton.persistence_required = true;
            skeleton.ai.riding = Some(idx);
            self.mobs.push(skeleton);
            // Trois chevaux-squelettes supplémentaires + squelettes, poussés
            // par `triangle(0, 1.1485)` en X/Z (`push`).
            for _ in 0..3 {
                let dx = (crate::entity::rand01(&mut rng)
                    - crate::entity::rand01(&mut rng)) as f32
                    * 1.1485;
                let dz = (crate::entity::rand01(&mut rng)
                    - crate::entity::rand01(&mut rng)) as f32
                    * 1.1485;
                let mut horse = Mob::new(MobKind::SkeletonHorse, pos, &mut rng);
                horse.horse_tamed = true;
                horse.set_age(0);
                horse.persistence_required = true;
                horse.velocity = Vector3::new(dx, 0.0, dz);
                let horse_idx = self.mobs.len();
                self.mobs.push(horse);
                let mut extra = Mob::new(MobKind::Skeleton, pos, &mut rng);
                extra.equip_skeleton_trap(&mut rng, special);
                extra.persistence_required = true;
                extra.ai.riding = Some(horse_idx);
                self.mobs.push(extra);
            }
        }
        self.rng = rng;
    }

    /// `ServerLevel.tickCustomSpawners` (Overworld uniquement) pour
    /// `PhantomSpawner`, `PatrolSpawner`, `CatSpawner` et `VillageSiege` :
    /// tickés seulement
    /// quand `doMobSpawning` est actif (comme `ServerChunkCache.tickChunks`).
    /// Les entités créées sont poussées dans `App::mobs` ; les `finalizeSpawn`
    /// spécifiques (bannière/cible de patrouille, robe et persistance du chat)
    /// sont appliqués ici, les autres tirages étant déjà faits par `Mob::new`.
    fn tick_custom_spawners(&mut self, player: &PlayerPhysics) {
        use crate::render::entity::variants::CatVariant;
        use crate::world::custom_spawners as cs;

        if !self.game_rules.do_mob_spawning() {
            return;
        }
        {
            let Ok(world) = self.world.lock() else {
                return;
            };
            if world.dimension != crate::world::gen::dimension::Dimension::Overworld {
                return;
            }
        }
        let ppos = (
            player.position.x.floor() as i32,
            player.position.y.floor() as i32,
            player.position.z.floor() as i32,
        );
        let spectator = self.game_mode == gamerules::GameMode::Spectator;
        let difficulty = self.worlds.difficulty.min(3) as u8;
        let day_time = self.world_time;
        let sky_darken = spawn::sky_darken_for_time(
            self.world_time,
            self.weather_levels.rain_level(),
            self.weather_levels.thunder_level(),
        );
        let is_day = sky_darken < 4;
        let do_insomnia = self.game_rules.get("doInsomnia") != 0;
        let do_patrol = self.game_rules.get("doPatrolSpawning") != 0;
        let time_since_rest = {
            let stats = crate::statistics::stats();
            stats.time_since_rest
        };

        // ── PhantomSpawner ─────────────────────────────────────────────────
        let phantom_positions = {
            let Ok(world) = self.world.lock() else {
                return;
            };
            self.worlds.phantom_spawner.tick(
                &world,
                cs::PhantomInput {
                    spawn_enemies: true,
                    do_insomnia,
                    sky_darken,
                    has_sky_light: true,
                    player_pos: ppos,
                    player_spectator: spectator,
                    difficulty,
                    day_time,
                    time_since_rest,
                },
                &mut self.rng,
            )
        };
        for pos in phantom_positions {
            let feet = Vector3::new(pos.0 as f32 + 0.5, pos.1 as f32, pos.2 as f32 + 0.5);
            let phantom = Mob::new(MobKind::Phantom, feet, &mut self.rng);
            self.mobs.push(phantom);
        }

        // ── PatrolSpawner ──────────────────────────────────────────────────
        let patrols = {
            let Ok(world) = self.world.lock() else {
                return;
            };
            self.worlds.patrol_spawner.tick(
                &world,
                cs::PatrolInput {
                    spawn_enemies: true,
                    do_patrol_spawning: do_patrol,
                    day_time,
                    is_day,
                    player_pos: Some(ppos),
                    player_spectator: spectator,
                    difficulty,
                },
                &mut self.rng,
            )
        };
        for spawn in patrols {
            let feet = Vector3::new(
                spawn.pos.0 as f32 + 0.5,
                spawn.pos.1 as f32,
                spawn.pos.2 as f32 + 0.5,
            );
            let mut pillager = Mob::new(MobKind::Pillager, feet, &mut self.rng);
            // `PatrollingMonster.finalizeSpawn(..., MobSpawnType.PATROL, ...)`.
            pillager.patrolling = true;
            if spawn.leader {
                equip_ominous_banner(&mut pillager);
                pillager.patrol_target = spawn.patrol_target;
            }
            self.mobs.push(pillager);
        }

        // ── CatSpawner ─────────────────────────────────────────────────────
        if self.worlds.cat_spawner.tick_gate(true, true) {
            let candidate = {
                let Ok(world) = self.world.lock() else {
                    return;
                };
                cs::CatSpawner::find_spawn(&world, Some(ppos), &mut self.rng)
            };
            if let Some(c) = candidate {
                let (range, y_range) = match c.site {
                    cs::CatSpawnSite::Village => (cs::CAT_VILLAGE_RANGE as f32, 8.0f32),
                    cs::CatSpawnSite::Hut => (cs::CAT_HUT_RANGE as f32, 8.0f32),
                };
                // `new AABB(pos).inflate(range, 8, range)` : AABB d'un bloc
                // `[pos, pos+1]` gonflée.
                let (x0, x1) = (c.pos.0 as f32 - range, c.pos.0 as f32 + 1.0 + range);
                let (y0, y1) = (
                    c.pos.1 as f32 - y_range,
                    c.pos.1 as f32 + 1.0 + y_range,
                );
                let (z0, z1) = (c.pos.2 as f32 - range, c.pos.2 as f32 + 1.0 + range);
                let cats = self
                    .mobs
                    .iter()
                    .filter(|m| {
                        m.kind == MobKind::Cat
                            && !m.is_dead()
                            && m.position.x >= x0
                            && m.position.x <= x1
                            && m.position.y >= y0
                            && m.position.y <= y1
                            && m.position.z >= z0
                            && m.position.z <= z1
                    })
                    .count();
                let max_cats = match c.site {
                    cs::CatSpawnSite::Village => cs::CAT_VILLAGE_MAX,
                    cs::CatSpawnSite::Hut => cs::CAT_HUT_MAX,
                };
                if cats < max_cats {
                    let feet = Vector3::new(
                        c.pos.0 as f32 + 0.5,
                        c.pos.1 as f32,
                        c.pos.2 as f32 + 0.5,
                    );
                    let mut cat = Mob::new(MobKind::Cat, feet, &mut self.rng);
                    // `Cat.finalizeSpawn` : `FULL_MOON_SPAWNS` (all_black) si
                    // `getMoonBrightness() > 0.9`, sinon `DEFAULT_SPAWNS` (10
                    // robes, `black` compris, hors `all_black`) ; la hutte des
                    // marais force `all_black` et `setPersistenceRequired()`.
                    let moon = crate::ui::hud::moon_brightness(self.world_time);
                    let variant = if moon > 0.9 {
                        CatVariant::AllBlack
                    } else {
                        const DEFAULT_CATS: [CatVariant; 10] = [
                            CatVariant::Tabby,
                            CatVariant::Black,
                            CatVariant::Red,
                            CatVariant::Siamese,
                            CatVariant::BritishShorthair,
                            CatVariant::Calico,
                            CatVariant::Persian,
                            CatVariant::Ragdoll,
                            CatVariant::White,
                            CatVariant::Jellie,
                        ];
                        let idx = crate::entity::rand_int(
                            &mut self.rng,
                            DEFAULT_CATS.len() as u32,
                        ) as usize;
                        DEFAULT_CATS[idx]
                    };
                    cat.variants.cat = Some(if c.in_swamp_hut {
                        CatVariant::AllBlack
                    } else {
                        variant
                    });
                    if c.in_swamp_hut {
                        cat.persistence_required = true;
                    }
                    self.mobs.push(cat);
                }
            }
        }

        // ── VillageSiege ───────────────────────────────────────────────────
        // `VillageSiege.tick` (Overworld, nuit uniquement) : tirage 1/10 au
        // minuit exact, mise en place autour du joueur dans un village, puis
        // 20 zombies un toutes les 2 ticks (`finalizeSpawn` EVENT).
        let siege_env = spawn::SpawnEnv {
            difficulty,
            sky_darken,
            thunder_level: self.weather_levels.thunder_level(),
            day_time,
        };
        let siege_pos = {
            let Ok(world) = self.world.lock() else {
                return;
            };
            self.worlds.village_siege.tick(
                &world,
                cs::VillageSiegeInput {
                    spawn_enemies: true,
                    is_day,
                    day_time,
                    player_pos: Some(ppos),
                    player_spectator: spectator,
                    env: siege_env,
                },
                &mut self.rng,
            )
        };
        if let Some(pos) = siege_pos {
            let yaw = crate::entity::rand01(&mut self.rng) * 360.0;
            let feet = Vector3::new(pos.0 as f32 + 0.5, pos.1 as f32, pos.2 as f32 + 0.5);
            let mut zombie = Mob::new(MobKind::Zombie, feet, &mut self.rng);
            zombie.yaw = yaw;
            zombie.prev_yaw = yaw;
            zombie.head_yaw = yaw;
            zombie.prev_head_yaw = yaw;
            zombie.prev_position = zombie.position;
            let current_index = self.mobs.len();
            let companions = {
                let Ok(world) = self.world.lock() else {
                    return;
                };
                spawn::finalize_event_zombie_spawn(
                    &mut zombie,
                    &world,
                    siege_env,
                    &mut self.rng,
                    current_index,
                )
            };
            self.mobs.push(zombie);
            self.mobs.extend(companions);
        }
    }

    /// `WanderingTraderSpawner.tick` + `spawn` (Overworld uniquement) :
    /// compteurs/délais persistants, tirage 1/100, tirage 1/10, POI `meeting`
    /// dans 48 blocs, position `ON_GROUND` (±48) avec volume 2×3×2 libre, biome
    /// autorisé, marchand (`DespawnDelay` 48000) et deux lamas marchands (±4).
    ///
    /// Écart documenté : la laisse marchand→lama n'est pas attachée (le
    /// `LeashHolder` moteur ne porte pas d'entité support) ; voir
    /// `world::wandering_trader`.
    fn tick_wandering_trader(&mut self, player: &PlayerPhysics) {
        use crate::world::wandering_trader as wt;
        {
            let Ok(world) = self.world.lock() else {
                return;
            };
            if world.dimension != crate::world::gen::dimension::Dimension::Overworld {
                return;
            }
        }
        let do_trader = self.game_rules.get("doTraderSpawning") != 0;
        let do_mob = self.game_rules.do_mob_spawning();
        let attempted = self
            .worlds
            .wandering_trader_spawner
            .tick_decision(do_trader, do_mob, &mut self.rng);
        if !attempted {
            return;
        }
        // `spawn()` : `getRandomPlayer()` ; sans joueur, Java renvoie `true`
        // (succès sans entité) et remet la chance à 25.
        if self.player.is_none() {
            self.worlds.wandering_trader_spawner.on_spawn_result(true);
            return;
        }
        if crate::entity::rand_int(&mut self.rng, wt::SPAWN_ONE_IN_X_CHANCE) != 0 {
            return;
        }
        let ppos = (
            player.position.x.floor() as i32,
            player.position.y.floor() as i32,
            player.position.z.floor() as i32,
        );
        let (pos, biome_key) = {
            let Ok(world) = self.world.lock() else {
                return;
            };
            let meeting = wt::meeting_point_or_player(&world, ppos);
            let Some(pos) = wt::find_spawn_position_near(
                &world,
                meeting,
                wt::TRADER_SPAWN_RANGE,
                &mut self.rng,
            ) else {
                return;
            };
            if !wt::has_enough_space(&world, pos.0, pos.1, pos.2) {
                return;
            }
            if wt::biome_forbids_trader_spawn(&world, pos.0, pos.1, pos.2) {
                return;
            }
            let biome = world
                .biome_id_at(pos.0, pos.1, pos.2)
                .map(|id| crate::world::gen::biome::biome_key(id).to_string());
            (pos, biome)
        };
        // `EntityType.WANDERING_TRADER.spawn(..., EVENT)` : `finalizeSpawn` du
        // marchand (`spawn_villager_kind` consomme le RNG pour les offres).
        let feet = wt::spawn_feet(pos);
        let mut trader = crate::entity::villager::spawn_villager_kind(
            MobKind::WanderingTrader,
            Profession::None,
            biome_key.as_deref(),
            feet,
            &mut self.rng,
        );
        trader.despawn_delay = wt::TRADER_DESPAWN_DELAY;
        // `WanderingTraderSpawner.spawn` (l. 115-116) : `setWanderTarget`
        // puis `restrictTo(blockpos1, 16)`.
        trader.ai.wander_target = Some([pos.0, pos.1, pos.2]);
        trader.restrict_to([pos.0, pos.1, pos.2], wt::TRADER_RESTRICT_RADIUS);
        let trader_uid = trader.uid;
        let trader_uuid = trader.java_uuid;
        self.mobs.push(trader);
        // `tryToSpawnLlamaFor(level, trader, 4)` × 2 : `TraderLlama.spawn`
        // puis `traderllama.setLeashedTo(trader, true)`.
        for _ in 0..wt::TRADER_LLAMA_COUNT {
            let llama_pos = {
                let Ok(world) = self.world.lock() else {
                    break;
                };
                wt::find_spawn_position_near(
                    &world,
                    pos,
                    wt::LLAMA_SPAWN_RANGE,
                    &mut self.rng,
                )
            };
            if let Some(lp) = llama_pos {
                let mut llama =
                    Mob::new(MobKind::TraderLlama, wt::spawn_feet(lp), &mut self.rng);
                llama.set_leashed_to(LeashHolder::Mob {
                    uid: trader_uid,
                    uuid: trader_uuid,
                });
                self.mobs.push(llama);
            }
        }
        self.worlds.wandering_trader_spawner.on_spawn_result(true);
    }

    /// Un tick (20 Hz) pour chaque mob + nourrissage + butin + reproduction +
    /// désépawn + cycle de spawn + répulsion. Retourne les dégâts infligés au
    /// joueur ce tick (`None` = aucun coup) — à appliquer via
    /// `entity::PlayerHealth` (cf. doc de module).
    ///
    /// **`doMobSpawning`** (défaut **false** ici, écart documenté) : règle
    /// éteinte → le **cycle de spawn est sauté** et les mobs existants sont
    /// **retirés une fois** (au chargement / au changement de règle, cf.
    /// `sync_mob_spawning_rule`). Les mobs invoqués ensuite (`/summon`) restent.
    ///
    /// **Modes** : le spectateur est **ignoré par l'IA** (aucune cible passée
    /// aux buts, comme `EntitySelector.ATTACK_ALLOWED`) ; en créatif et
    /// spectateur, les dégâts sont **filtrés** (`is_invulnerable`).
    pub fn update_mobs(&mut self) -> Option<f32> {
        self.pending_mob_damage_source = None;
        // `ClientLevel.tickEntities` : chaque entité mémorise sa pose de rendu
        // (`setOldPosAndRot`) **avant** le tick du monde. Les boss, véhicules
        // et IA ci-dessous déplacent les mobs : l'instantané doit être pris
        // avant eux pour que le rendu interpole tout le tick.
        for mob in &mut self.mobs {
            mob.begin_render_tick();
        }
        // Structures : sorcière/chat de la hutte des marais, illagers du
        // manoir, shulkers des cités de l'End, gardiens du monument, élytre et
        // entités des templates (villageois/animaux des villages, wagonnets de
        // butin). Créées avant les villageois heuristiques du village pour que
        // la déduplication de `spawn_pending_village_villagers` évite les
        // doublons.
        self.spawn_pending_structure_entities();
        // `ChunkStatus.SPAWN` : créatures nées avec la génération des chunks
        // (vaches, moutons, chevaux…) — indépendantes de `doMobSpawning`.
        self.spawn_pending_initial_mobs();
        // Villages : les chunks chargés depuis le dernier tick ont mis leurs
        // starts en attente (`World::register_village_chunk`). On les
        // instancie avant le cycle de spawn naturel (les villageois sont
        // persistants et indépendants de `doMobSpawning`).
        self.spawn_pending_village_villagers();
        // Hurleurs sculk : Wardens dont le placement a été validé au tick
        // monde (`pending_warden_spawns`).
        self.spawn_pending_wardens();
        // Frai de grenouille éclos au tick monde (`FrogspawnBlock.tick`).
        self.spawn_pending_tadpoles();
        // Portails du Nether : zombified piglins (`NetherPortalBlock.randomTick`).
        self.spawn_pending_portal_spawns();
        // Œufs de tortue et de sniffer éclos (`TurtleEggBlock`/`SnifferEggBlock`).
        self.spawn_pending_egg_spawns();

        // `Entity.getId()` : les mobs entrant dans le monde (spawns naturels,
        // structures, `summon`, sauvegarde) reçoivent le prochain ID runtime
        // global (non persisté, comme Vanilla) — parité de cadence IA et
        // gigues de rendu aléatoires par entité.
        for mob in &mut self.mobs {
            mob.ensure_entity_id();
        }

        // ── Nouvelles mécaniques (boss / raids / véhicules / pêche) ─────────
        // Elles partagent le tick fixe 20 Hz de `update_mobs` : `frame.rs`
        // (hors périmètre) n'appelle que `update_mobs`, donc tous les systèmes
        // sont avancés ici, dans l'ordre : boss → raids → véhicules → pêche.
        self.tick_bosses();
        self.tick_raids();
        self.tick_vehicles();
        self.tick_fishing();
        self.tick_decorations();
        self.tick_armor_stands();

        // ── `doMobSpawning` ─────────────────────────────────────────────────
        // Vanilla : la règle ne coupe que `NaturalSpawner` (`ServerLevel.tick`),
        // elle ne retire **jamais** les entités existantes. Une purge au
        // premier tick supprimait tous les mobs restaurés d'une sauvegarde
        // native (vaches, moutons, golems…) qui n'ont pas d'UUID Java.
        let spawning = self.game_rules.do_mob_spawning();
        if spawning {
            self.mob_spawning_purged = false;
        } else if !self.mob_spawning_purged {
            // Règle vue éteinte : plus aucun spawn naturel. Aucune entité
            // existante n'est retirée (Vanilla `NaturalSpawner` seulement).
            self.mob_spawning_purged = true;
        }

        let Some(player) = self.player else {
            return None;
        };

        // `ServerChunkCache.tick` → `tickCustomSpawners` (Overworld) : ordre
        // Vanilla `PhantomSpawner` → `PatrolSpawner` → `CatSpawner` →
        // `WanderingTraderSpawner` (ce dernier s'auto-filtre par
        // `doTraderSpawning`/`doMobSpawning`).
        self.tick_custom_spawners(&player);
        self.tick_wandering_trader(&player);

        // Ciblage : le spectateur n'est jamais une cible de l'IA (le créatif
        // reste poursuivi, ses dégâts sont filtrés plus bas).
        let targetable = self.game_mode.targetable();
        let invulnerable = self.game_mode.is_invulnerable();

        // Blé en main (`wheat`, bloc 183 — pas d'item blé dans l'inventaire) ;
        // le spectateur n'interagit avec rien (pas de nourrissage).
        let holding_wheat =
            self.game_mode.can_interact() && breeding::is_feed_stack(&self.inventory.selected_stack());
        self.feed_mobs(holding_wheat);
        // Troc des piglins (`PiglinAi.mobInteract`, PiglinAi.java:444-455) :
        // clic droit avec un lingot d'or sur un piglin adulte à portée.
        self.piglin_barter_interact();
        // Item tenu courant (après consommation éventuelle du nourrissage) :
        // `TemptGoal` par espèce (`is_tempt_item`).
        let held_stack = self.inventory.selected_stack();
        let can_interact = self.game_mode.can_interact();
        // `BegGoal.playerHoldingInteresting` : os pour un loup apprivoisé
        // (la nourriture `Wolf.isFood` passe déjà par `holding_wheat`).
        let holding_bone =
            can_interact && breeding::stack_name(&held_stack) == Some("bone");

        // Partenaires de reproduction (P5c) : assignés avant les ticks pour que
        // `BreedGoal` les voie ce tick.
        breeding::assign_mates(&mut self.mobs);
        // Parents → enfants (`FollowParentGoal`), comme `assign_mates`.
        crate::entity::ai::assign_parents(&mut self.mobs);
        // Bancs de poissons (`FollowFlockLeaderGoal`, Cod/Salmon/TropicalFish).
        crate::entity::ai::assign_fish_schools(&mut self.mobs);

        let mut damage = 0.0f32;
        let mut player_knockback: Option<Vector3<f32>> = None;
        // Dégâts de mêlée du tick et dernier attaquant : source position pour
        // `isDamageSourceBlocked` + hache (`canDisableShield`).
        let mut melee_damage = 0.0f32;
        let mut melee_landed = false;
        let mut melee_source: Option<[f32; 3]> = None;
        let mut melee_axe = false;
        // Dernière source de dégâts du tick (message de mort) : la mêlée
        // l'emporte sur l'éclair si les deux touchent dans le même tick.
        let mut last_damage_source: Option<crate::entity::damage_source::DamageSource> = None;
        // Éclairs (`LightningBolt.tick` + `ServerLevel.tickChunk` branche
        // thunder) : flash de ciel, feu, dégâts 5.0, sons, apparition pendant
        // l'orage. Le flash est décrémenté avant les ticks d'éclair (comme
        // `ClientLevel.tick`), puis remis à 2 par un éclair vivant.
        let lightning_damage = self.tick_lightning(Vector3::new(
            player.position.x,
            player.position.y,
            player.position.z,
        ));
        if lightning_damage > 0.0 {
            damage += lightning_damage;
            last_damage_source = Some(crate::entity::damage_source::DamageSource::new(
                crate::entity::damage_source::DamageCause::LightningBolt,
            ));
        }

        let mut mobs = std::mem::take(&mut self.mobs);
        // Contexte Evoker (Vex proches, mouton bleu WOLOLO) avant les ticks,
        // comme `assign_mates`/`assign_parents`.
        crate::entity::ai::assign_evoker_context(&mut mobs);
        // Panda : items bambou/gâteau proches (`PandaSitGoal`).
        crate::entity::ai::assign_panda_context(&mut mobs, &self.items);
        // Renard : premier item autorisé à ≤ 8 blocs (`FoxSearchForItemsGoal`).
        crate::entity::ai::assign_fox_context(&mut mobs, &self.items);
        // Golem de fer : `NearestAttackableTargetGoal<Mob>` (IronGolem.java:76-78)
        // — la cible monstre (Enemy hors creeper, ≤ 16 blocs, ±4 en Y) est
        // choisie avant les ticks, le tick d'un mob ne voyant pas les autres.
        crate::entity::ai::assign_iron_golem_targets(&mut mobs);
        // Difficulté du monde (id Vanilla 0..3) : inaccuracy des flèches de
        // squelette (`14 − 4 × difficulté`, AbstractSkeleton.java:181).
        let difficulty = self.worlds.difficulty.min(3) as i32;
        let player_pos = Vector3::new(player.position.x, player.position.y, player.position.z);
        // `Level.updateSkyBrightness` : `skyDarken` 0..11 du tick, utilisé par
        // `Monster.updateNoActionTime` et le spawn naturel.
        let sky_darken = spawn::sky_darken_for_time(
            self.world_time,
            self.weather_levels.rain_level(),
            self.weather_levels.thunder_level(),
        );
        // Nuit Vanilla (`world_time` 12000..24000) : poussée dans l'état des
        // villageois pour qu'ils rejoignent leur lit (cf. `entity::villager`).
        let night = self.world_time.rem_euclid(24000) >= 12000;
        // `PiglinAi.isWearingGold` (PiglinAi.java:550-559) : pièces d'armure en
        // or du joueur (slots 36..40 de l'inventaire, pieds → tête).
        let player_wears_gold = (36..40).any(|i| {
            let stack = self.inventory.slots[i];
            stack.count > 0
                && stack.item
                && crate::minecraft_data::item_name_by_id(stack.id as u32)
                    .is_some_and(crate::entity::mob::is_gold_armor_name)
        });
        // `PiglinAi.isPlayerHoldingLovedItem` (PiglinAi.java:737-739) : le
        // joueur tient un item `PIGLIN_LOVED` en main ou en secondaire (la
        // pile peut être un bloc, ex. bloc d'or). Sert au son
        // `entity.piglin.jealous`.
        let selected = self.inventory.selected_slot();
        let player_holding_loved = targetable
            && [selected, 40].iter().any(|&slot| {
            let held_stack = self.inventory.slots[slot];
            if held_stack.count == 0 {
                return false;
            }
            let held_name = if held_stack.item {
                crate::minecraft_data::item_name_by_id(held_stack.id as u32).unwrap_or("")
            } else {
                crate::minecraft_data::block_name(held_stack.id)
            };
            crate::entity::mob::is_piglin_loved_name(held_name)
        });
        let daytime = self.world_time.rem_euclid(24000) < 12000;
        // `Raider.hasActiveRaid()` (`getCurrentRaid() != null && isActive()`) :
        // miroir runtime pour le ciblage de soin de la sorcière.
        let any_active_raid = self.worlds.raids.active_count() > 0;
        let mob_griefing = self.game_rules.get("mobGriefing") != 0;
        let do_mob_loot = self.game_rules.get("doMobLoot") != 0;
        // Règle `universalAnger` (`ResetUniversalAngerTargetGoal`/`HurtByTargetGoal`).
        let universal_anger = self.game_rules.get("universalAnger") != 0;
        // `Mob.aiStep` looting → `Dolphin.pickUpItem` (main principale vide,
        // pile entière en main, `setGuaranteedDrop`), puis contexte
        // `PlayWithItemsGoal` / `FollowBoatGoal` avant les ticks.
        let dolphin_pickup_events =
            Self::dolphin_pickup_items(&mut mobs, &mut self.items, mob_griefing);
        let dolphin_boat = if player.last_input.left
            || player.last_input.right
            || player.last_input.forward
            || player.last_input.backward
        {
            match player.riding {
                Some(VehicleRef::Boat(i)) => self.worlds.boats.get(i).and_then(|boat| {
                    (boat.passengers[0]
                        == Some(crate::world::vehicle::PLAYER_PASSENGER_ID))
                    .then(|| crate::entity::mob::DolphinBoatContext {
                        boat_position: boat.position,
                        player_position: Vector3::new(
                            player.position.x,
                            player.position.y,
                            player.position.z,
                        ),
                        player_yaw: player.camera.yaw,
                    })
                }),
                _ => None,
            }
        } else {
            None
        };
        crate::entity::ai::assign_dolphin_context(&mut mobs, &self.items, dolphin_boat);
        // Effets (sons/particules) à jouer après la boucle : `renderer` et
        // `audio` sont empruntés hors du verrou du monde.
        let mut mob_sounds: Vec<(&'static str, Vector3<f32>, f32, f32)> = Vec::new();
        // `PhantomSweepAttackGoal` → `Cat.hiss()` : zones des phantoms ayant
        // balayé un chat vivant à ≤ 16 blocs pendant ce tick.
        let mut cat_hiss_areas: Vec<crate::physics::collision::Aabb> = Vec::new();
        let mut mob_portals: Vec<Vector3<f32>> = Vec::new();
        // Invocations d'Evoker (Vex) créées après la boucle : `mobs` est emprunté.
        let mut summoned_mobs: Vec<Mob> = Vec::new();
        // WOLOLO : (index du mouton, couleur rouge) appliqué après la boucle.
        let mut wololo_targets: Vec<usize> = Vec::new();
        // Particules différées (sorts, sorcière, rugissement du Ravager).
        let mut mob_particles: Vec<crate::entity::mob::MobParticle> = Vec::new();
        // Villageois : particules `HAPPY_VILLAGER` (événement 14 / levelEvent
        // 1505) et feux d'artifice de célébration de raid.
        let mut villager_particles: Vec<crate::entity::villager::VillagerParticle> = Vec::new();
        let mut villager_fireworks: Vec<crate::entity::villager::VillagerFirework> = Vec::new();
        // Blocs de poudreuse détruits par un mob en feu
        // (`PowderSnowBlock.entityInside`, `mobGriefing`) : positions pour le
        // son de casse et les particules hors verrou.
        let mut powder_snow_breaks: Vec<(i32, i32, i32)> = Vec::new();
        // Ravager (`CropBlock`/`PitcherCropBlock.entityInside` et
        // `Ravager.aiStep` collision horizontale → feuilles) : blocs détruits
        // avec butin et effets différés hors verrou.
        let mut ravager_breaks: Vec<((i32, i32, i32), u16, u16)> = Vec::new();
        let mut ravager_drops: Vec<(crate::app::gameplay::DropSpawn, (i32, i32, i32))> =
            Vec::new();
        // Chunks dont un œuf de tortue a été écrasé par un mob ce tick
        // (`TurtleEggBlock.stepOn`/`fallOn`), re-maillés hors verrou.
        let mut turtle_egg_dirty: Vec<crate::world::world::ChunkKey> = Vec::new();
        // Grandes dripleaves basculées par un mob (`entityInside`), re-maillées
        // hors verrou.
        let mut dripleaf_dirty: Vec<(i32, i32)> = Vec::new();
        // `OfferFlowerGoal` (priorité 5, IronGolem.java:72) : le tick d'un mob
        // ne voit pas les villageois → leurs positions sont collectées avant
        // la boucle ; le tirage 1/8000 et la portée (6, 2, 6) sont dans
        // `Mob::tick_offer_flower` (OfferFlowerGoal.java:19-28).
        let villager_positions: Vec<Vector3<f32>> = mobs
            .iter()
            .filter(|m| m.villager.is_some() && !m.is_dead())
            .map(|m| m.position)
            .collect();
        for mob in mobs.iter_mut() {
            if mob.kind == MobKind::IronGolem {
                mob.tick_offer_flower(&villager_positions, daytime);
            }
        }
        let mut player_hurt_by_uid: Option<u64> = None;
        if let Ok(mut world) = self.world.lock() {
            // `BellBlockEntity.updateEntities` : HEARD_BELL_TIME (cloche en
            // train de sonner, ≤ 32 blocs, 1 fois / 60 ticks).
            crate::entity::villager::hear_bells(&mut mobs, &world);
            // `NearestItemSensor` des villageois (`WANTED_ITEMS` /
            // `requestedItems`, 32 blocs, ligne de vue).
            crate::entity::villager::assign_villager_wanted_items(
                &mut mobs,
                &self.items,
                &world,
            );
            // `VillagerHostilesSensor` : monstres visibles dans le rayon
            // d'alerte (`NEAREST_HOSTILE`) avant les ticks.
            crate::entity::villager::assign_hostiles(&mut mobs, &world);
            // `PiglinSpecificSensor` : hoglins chassables, zombifiés fuis,
            // adultes visibles/proches et feux des âmes (le tick d'un mob ne
            // voit pas les autres entités).
            crate::entity::ai::assign_piglin_context(&mut mobs, &world);
            // `NearestAttackableTargetGoal<Mob>` du golem de neige (Enemy,
            // ≤ 16 blocs, ligne de vue) : le tick d'un mob ne voit pas les
            // autres entités.
            crate::entity::ai::assign_snow_golem_targets(&mut mobs, &world);
            // Brains de combat Zoglin/Hoglin/PiglinBrute : senseurs
            // (`NearestLivingEntitySensor`, `HoglinSpecificSensor`,
            // `PiglinBruteSpecificSensor`) + diffusions inter-mobs.
            crate::entity::ai::assign_brain_contexts(&mut mobs, &world);
            // Allay : `NearestItemSensor` (`WANTED_ITEM`) + vibrations
            // jukebox/note block (le tick d'un mob ne voit pas les items).
            crate::entity::ai::assign_allay_context(&mut mobs, &self.items, &world);
            // Raider : contexte raid/bannière funeste (chef vivant, cible
            // d'item `ObtainRaidLeaderBanner`, raid en défaite pour
            // `RaiderCelebration`) — les items vivent hors du `World`.
            assign_raid_banner_contexts(&mut mobs, &self.items, &self.worlds.raids);
            // Passagers : la position suit le véhicule du tick précédent avant
            // le tick (le pilier du Ravager et le bébé piglin sur le hoglin).
            Mob::sync_mob_riders(&mut mobs);
            // Snapshot par tick pour le `targetSelector` (identifiants stables
            // `EntityId`, cf. `entity::ai::entity_view`) : joueur + tous les
            // mobs, capturé après les passes `assign_*` de compatibilité.
            let entity_view = crate::entity::ai::EntityView::capture(
                &mobs,
                if targetable { Some(&player) } else { None },
                Some(&world),
                difficulty,
            );
            let world_tick = world.ticks.now() as i32;
            // Centres des raids actifs : `PathfindToRaidGoal` lit
            // `Raid.getCenter()` (`mob.raid_center`), et les demandes de
            // recrutement (`recruitNearby`) sont appliquées après la boucle
            // (le tick d'un mob ne voit pas les autres).
            let active_raid_centers: Vec<[i32; 3]> = self
                .worlds
                .raids
                .active()
                .map(|r| [r.center.x, r.center.y, r.center.z])
                .collect();
            let mut raid_recruit_requests: Vec<(Vector3<f32>, [i32; 3])> = Vec::new();
            // `LongDistancePatrolGoal` : cibles recopiées par un chef de
            // patrouille à ses compagnons (appliquées après la boucle).
            let mut patrol_target_requests: Vec<(
                Vec<crate::entity::ai::EntityId>,
                [i32; 3],
            )> = Vec::new();
            // `Parrot.aiStep` : `partyParrot` si un juke-box en lecture est à
            // moins de 3,46 blocs du centre (`JukeboxBlockEntity.isRecordPlaying`).
            let playing_jukeboxes = playing_jukeboxes(&world);
            for (mob_index, mob) in mobs.iter_mut().enumerate() {
                // `ServerLevel.tickNonPassenger` (`EntityTickList`) n'avance que
                // les entités des chunks **chargés**. Sans ce test, un mob
                // laissé derrière le joueur continuait à tomber dans les chunks
                // déchargés (`get_block` = air) jusqu'à -15 000 : il disparaissait
                // définitivement (« plein d'entités que je ne vois pas »).
                let cx = (mob.position.x.floor() as i32).div_euclid(
                    crate::world::chunk::CHUNK_SIZE_X as i32,
                );
                let cz = (mob.position.z.floor() as i32).div_euclid(
                    crate::world::chunk::CHUNK_SIZE_Z as i32,
                );
                // `ServerLevel.tickNonPassenger` → `checkDespawn` (avant le
                // test de chunk tickable dans Vanilla) : désépawn de distance
                // par catégorie, désépawn aléatoire 1/800 après 600 ticks sans
                // action, et désépawn des monstres en Paix.
                mob.check_despawn(Some(player_pos), difficulty);
                if mob.discarded {
                    continue;
                }
                // Exception : un cadavre (`is_dead`) continue son animation de
                // mort de 20 ticks (`LivingEntity.tickDeath`) sans physique,
                // même si son chunk n'est plus chargé — sinon le retrait
                // n'arriverait jamais et la sauvegarde garderait un cadavre.
                if !mob.is_dead() && world.get_chunk(cx, cz).is_none() {
                    continue;
                }
                mob.world_daytime = daytime;
                mob.world_sky_darken = sky_darken;
                mob.raid_active = mob.raid && any_active_raid;
                mob.raid_center = if mob.raid_active {
                    active_raid_centers
                        .iter()
                        .copied()
                        .min_by(|a, b| {
                            let da = (a[0] as f32 - mob.position.x).powi(2)
                                + (a[2] as f32 - mob.position.z).powi(2);
                            let db = (b[0] as f32 - mob.position.x).powi(2)
                                + (b[2] as f32 - mob.position.z).powi(2);
                            da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
                        })
                } else {
                    None
                };
                mob.world_raining = self.weather >= 1;
                mob.world_thundering = self.weather >= 2;
                mob.world_do_mob_loot = do_mob_loot;
                mob.player_sleeping = self.sleep.sleeping;
                mob.player_sleep_timer = self.sleep.sleep_timer;
                mob.world_time_of_day =
                    self.world_time.rem_euclid(24000) as f32 / 24000.0;
                mob.mob_griefing = mob_griefing;
                mob.ai.piglin_player_wearing_gold = player_wears_gold;
                mob.ai.piglin_player_holding_loved = player_holding_loved;
                mob.ai.universal_anger = universal_anger;
                mob.ai.player_holding_bone = holding_bone;
                if mob.kind == MobKind::Parrot {
                    let mut party = None;
                    for (pos, center) in &playing_jukeboxes {
                        let d2 = (mob.position - *center).magnitude2();
                        if (d2 as f64) < crate::entity::shoulder::PARROT_PARTY_RADIUS
                            * crate::entity::shoulder::PARROT_PARTY_RADIUS
                        {
                            party = Some(*pos);
                            break;
                        }
                    }
                    mob.set_parrot_party(party);
                }
                if let Some(state) = mob.villager.as_mut() {
                    state.night = night;
                    state.day_time = self.world_time.rem_euclid(24000);
                    // `LookAndFollowTradingPlayerSink` : le joueur a le menu
                    // de commerce de **ce** villageois ouvert.
                    state.trading = self.worlds.open_villager == Some(mob_index);
                    crate::entity::villager::sync_app_context(
                        state,
                        self.worlds.hero_of_village,
                        held_stack,
                        &self.worlds.raids,
                        mob.position,
                    );
                }
                let target = if targetable { Some(&player) } else { None };
                // Les boss sont pilotés par `entity::boss` (`tick_bosses`) :
                // l'IA générique (gravité, errance) ne doit pas les déplacer.
                // Un cheval monté est piloté par `tick_vehicles` (cavalier) :
                // son IA est suspendue ce tick. Un passager de mob (pillager
                // sur Ravager, bébé piglin sur hoglin) n'a ni physique ni
                // déplacement : `tick_rider` ne fait que l'arbalète/mémoires.
                let ridden_here = player.riding == Some(VehicleRef::Horse(mob_index));
                if mob.boss_id.is_none() && !ridden_here && mob.ai.riding.is_some() {
                    if let Some(dmg) = mob.tick_rider_with_view(
                        &mut world,
                        target,
                        difficulty,
                        Some(&entity_view),
                    ) {
                        if dmg > 0.0 {
                            last_damage_source = Some(mob_attacker_damage_source(
                                mob,
                                crate::entity::damage_source::DamageCause::Mob,
                            ));
                            player_hurt_by_uid = Some(mob.uid);
                        }
                        damage += dmg;
                        melee_damage += dmg;
                        melee_source = Some([mob.position.x, mob.position.y, mob.position.z]);
                    }
                } else if mob.boss_id.is_none() && !ridden_here {
                    // `TemptGoal` : l'item tenu doit être la tentation de
                    // l'espèce (Variable `holding_wheat` Vanilla par mob).
                    let holding_wheat =
                        can_interact && breeding::is_tempt_item(mob.kind, &held_stack);
                    if let Some(dmg) = mob.tick_ctx_with_view(
                        &mut world,
                        target,
                        holding_wheat,
                        difficulty,
                        Some(&entity_view),
                    ) {
                        if dmg > 0.0 {
                            last_damage_source = Some(mob_attacker_damage_source(
                                mob,
                                crate::entity::damage_source::DamageCause::Mob,
                            ));
                            player_hurt_by_uid = Some(mob.uid);
                        }
                        damage += dmg;
                        melee_damage += dmg;
                        melee_source = Some([mob.position.x, mob.position.y, mob.position.z]);
                        let name = if mob.equipment.main_hand.stack.item {
                            crate::minecraft_data::item_name_by_id(
                                mob.equipment.main_hand.stack.id as u32,
                            )
                            .unwrap_or("")
                        } else {
                            ""
                        };
                        melee_axe = name.ends_with("_axe");
                    }
                }
                // `PowderSnowBlock.entityInside` : blocs de poudreuse traversés
                // par un mob en feu avec `mobGriefing` → `destroyBlock(pos, false)`
                // (air, sans drop ; son/particules différés).
                for (bx, by, bz) in mob.take_powder_snow_breaks() {
                    if crate::minecraft_data::block_name(world.get_block_world(bx, by, bz))
                        == "powder_snow"
                    {
                        world.set_state_world(
                            bx,
                            by,
                            bz,
                            crate::world::chunk::BLOCK_AIR,
                        );
                        powder_snow_breaks.push((bx, by, bz));
                    }
                }
                // `LayeredCauldronBlock.entityInside` : un mob en feu dans un
                // chaudron d'eau/neige est éteint et baisse le contenu.
                if mob.is_on_fire() {
                    for pos in mob.take_pending_cauldron_fire() {
                        if crate::world::block::cauldron::handle_entity_on_fire_inside(
                            &mut world,
                            pos,
                        ) {
                            // `handle_entity_on_fire_inside` écrit l'état et
                            // notifie les voisins ; le remesh suit la casse.
                        }
                        mob.extinguish_fire();
                    }
                } else {
                    let _ = mob.take_pending_cauldron_fire();
                }
                // `BigDripleafBlock.entityInside` : une feuille `tilt=none` sous
                // un mob au sol bascule en `unstable` (tick 10, sans son).
                for pos in mob.take_pending_big_dripleaf_tilts() {
                    if crate::world::block::big_dripleaf::entity_inside_tick(
                        &mut world,
                        pos,
                        mob.on_ground,
                        mob.position.y,
                    ) {
                        dripleaf_dirty.push((pos.0, pos.2));
                    }
                }
                // `Ravager.aiStep` et `CropBlock`/`PitcherCropBlock.entityInside` :
                // un Ravager avec `mobGriefing` détruit les feuilles de sa
                // boîte gonflée de 0,2 en collision horizontale (et saute si
                // rien n'est cassé au sol) ainsi que les cultures traversées
                // (`destroyBlock(pos, true, ravager)` : butin + effets).
                if mob.kind == MobKind::Ravager && !mob.is_dead() && mob.mob_griefing {
                    let (leaf_positions, should_jump) =
                        mob.ravager_horizontal_breaks(&world);
                    let mut positions = mob.take_pending_ravager_destroy();
                    positions.extend(leaf_positions);
                    if !positions.is_empty() {
                        let mut drop_rng = world.random_tick_rng;
                        for (bx, by, bz) in positions {
                            let state = world.get_state_world(bx, by, bz);
                            let block = crate::world::block::block_of_state(state);
                            let is_crop =
                                crate::world::block::crops::ravager_tramples(block);
                            let is_leaf = crate::world::block::leaves::is_leaves(block);
                            if !is_crop && !is_leaf {
                                continue;
                            }
                            world.set_state_world(
                                bx,
                                by,
                                bz,
                                crate::world::chunk::BLOCK_AIR,
                            );
                            for spawn in crate::app::gameplay::resolve_block_drops_state(
                                block,
                                state,
                                None,
                                &mut drop_rng,
                            ) {
                                ravager_drops.push((spawn, (bx, by, bz)));
                            }
                            ravager_breaks.push(((bx, by, bz), block, state));
                        }
                        world.random_tick_rng = drop_rng;
                    }
                    if should_jump {
                        // `Ravager.aiStep` : `jumpFromGround()` (saut appliqué
                        // au prochain déplacement, `ai.jump`).
                        mob.ai.jump = true;
                    }
                }
                // `TurtleEggBlock.fallOn`/`stepOn` : un mob au sol sur des œufs
                // de tortue les écrase avec le tirage Vanilla (1/3 en chute
                // hors zombie, 1/100 en marche), sous réserve de `mobGriefing`
                // (et hors tortue/chauve-souris, cf. `canDestroyEgg`). Le PRNG
                // est `Level.random` (`World::random_tick_rng`).
                // `TraderLlama.aiStep` → `maybeDespawn` (TraderLlama.java:61-79).
                if mob.kind == MobKind::TraderLlama {
                    mob.tick_trader_llama_despawn_with_view(
                        ridden_here,
                        Some(&entity_view),
                    );
                }
                let egg_requests = mob.take_turtle_egg_break_requests();
                if !egg_requests.is_empty() {
                    use crate::entity::mob::TurtleEggBreakMode;
                    use crate::world::block::turtle_egg;
                    let is_turtle_or_bat =
                        matches!(mob.kind, MobKind::Turtle | MobKind::Bat);
                    let is_zombie = mob.kind.is_zombie();
                    let mut rng = world.random_tick_rng;
                    for req in egg_requests {
                        let state = world.get_state_world(req.pos.0, req.pos.1, req.pos.2);
                        if !turtle_egg::is_turtle_egg_state(state) {
                            continue;
                        }
                        let dirty = match req.mode {
                            TurtleEggBreakMode::Fall => turtle_egg::fall_on(
                                &mut world,
                                req.pos,
                                state,
                                false,
                                true,
                                is_turtle_or_bat,
                                is_zombie,
                                mob_griefing,
                                &mut rng,
                            ),
                            TurtleEggBreakMode::Step => turtle_egg::step_on(
                                &mut world,
                                req.pos,
                                state,
                                false,
                                true,
                                is_turtle_or_bat,
                                mob_griefing,
                                false,
                                &mut rng,
                            ),
                        };
                        for key in dirty {
                            if !turtle_egg_dirty.contains(&key) {
                                turtle_egg_dirty.push(key);
                            }
                        }
                    }
                    world.random_tick_rng = rng;
                }
                // `RedStoneOreBlock.stepOn` : un mob au sol sur un minerai de
                // redstone l'allume et émet la poussière rouge (le PRNG est
                // `Level.random` = `World::random_tick_rng`).
                if mob.on_ground {
                    let ox = mob.position.x.floor() as i32;
                    let oy = (mob.position.y - 0.2).floor() as i32;
                    let oz = mob.position.z.floor() as i32;
                    let ore_state = world.get_state_world(ox, oy, oz);
                    if crate::world::block::redstone_ore::is_block(
                        crate::world::block::block_of_state(ore_state),
                    ) {
                        let mut rng = world.random_tick_rng;
                        let dirty = crate::world::block::redstone_ore::interact(
                            &mut world,
                            (ox, oy, oz),
                            &mut rng,
                        );
                        world.random_tick_rng = rng;
                        for key in dirty {
                            if !turtle_egg_dirty.contains(&key) {
                                turtle_egg_dirty.push(key);
                            }
                        }
                    }
                }
                // `Warden.applyDarknessAround` : l'effet Darkness s'ajoute au
                // joueur via `MobEffectUtil.addEffectToPlayersAround` (rayon 20,
                // rafraîchi seulement si l'instance restante est ≤ 199 ticks).
                if mob.take_pending_warden_darkness()
                    && self.worlds.effects.should_refresh_darkness()
                {
                    self.worlds
                        .effects
                        .add(crate::entity::effect::darkness_instance());
                    self.player_health
                        .sync_absorption_effect(&self.worlds.effects);
                }
                // `ElderGuardian.customServerAiStep` (l. 60-68) :
                // `MobEffectUtil.addEffectToPlayersAround(..., 50, DIG_SLOWDOWN
                // 6000 amp 2, 1200)` — filtre `gameMode.isSurvival()`
                // (Survie/Aventure), rayon < 50, rafraîchi si absent / ampli
                // < 2 / restant ≤ 1199 ticks ; événement 10 →
                // `entity.elder_guardian.curse` au joueur.
                if mob.take_pending_elder_guardian_curse()
                    && matches!(
                        self.game_mode,
                        crate::gamerules::GameMode::Survival
                            | crate::gamerules::GameMode::Adventure
                    )
                    && targetable
                {
                    let should_refresh = match self
                        .worlds
                        .effects
                        .get(crate::entity::effect::MINING_FATIGUE_EFFECT)
                    {
                        None => true,
                        Some(effect) => {
                            effect.amplifier < crate::entity::mob::ELDER_GUARDIAN_EFFECT_AMPLIFIER
                                || effect.ends_within(
                                    crate::entity::mob::ELDER_GUARDIAN_EFFECT_REFRESH - 1,
                                )
                        }
                    };
                    if should_refresh {
                        self.worlds.effects.add(crate::entity::effect::ActiveEffect {
                            id: crate::entity::effect::MINING_FATIGUE_EFFECT.to_string(),
                            amplifier: crate::entity::mob::ELDER_GUARDIAN_EFFECT_AMPLIFIER,
                            duration: crate::entity::mob::ELDER_GUARDIAN_EFFECT_DURATION,
                            ambient: false,
                            show_particles: true,
                            show_icon: true,
                        });
                        if let Some(audio) = &mut self.audio {
                            audio.play_named(
                                "entity.elder_guardian.curse",
                                crate::audio::SoundCategory::Hostile,
                                [player.position.x, player.position.y + 1.0, player.position.z],
                                1.0,
                                1.0,
                            );
                        }
                    }
                }
                // `Dolphin.DolphinSwimWithPlayerGoal` (Dolphin.java:409) :
                // `player.addEffect(new MobEffectInstance(DOLPHINS_GRACE, 100), this)`
                // au départ puis 1 tick sur 6 pendant la nage.
                if mob.take_pending_player_dolphins_grace() {
                    self.worlds.effects.add(crate::entity::effect::ActiveEffect {
                        id: crate::entity::effect::DOLPHINS_GRACE_EFFECT.to_string(),
                        amplifier: 0,
                        duration: crate::entity::mob::DOLPHIN_GRACE_DURATION,
                        ambient: false,
                        show_particles: true,
                        show_icon: true,
                    });
                }
                // `Shulker.hitByShulkerBullet` (Shulker.java:417-431) : le clone
                // naît à l'ancienne position avec un état neuf et la même
                // variante (`shulker.setVariant(this.getVariant())`), attach
                // face par défaut DOWN et pic 0.
                if let Some(pos) = mob.take_pending_shulker_clone() {
                    let clone_color = mob.shulker.as_ref().and_then(|st| st.color);
                    let mut clone_rng = self.rng;
                    let mut clone = Mob::new(MobKind::Shulker, pos, &mut clone_rng);
                    self.rng = clone_rng;
                    if let Some(st) = clone.shulker.as_mut() {
                        st.color = clone_color;
                    }
                    summoned_mobs.push(clone);
                }
                // `Allay.duplicateAllay` (Allay.java:466-481) : améthyste
                // donnée à un Allay dansant → second Allay au même endroit,
                // cooldown 6000 et `CanDuplicate = false` sur les deux.
                if mob.take_allay_duplicate() {
                    let pos = mob.position;
                    let mut dup_rng = self.rng;
                    let mut clone = Mob::new(MobKind::Allay, pos, &mut dup_rng);
                    self.rng = dup_rng;
                    if let Some(st) = clone.allay.as_mut() {
                        st.duplication_cooldown =
                            crate::entity::mob::ALLAY_DUPLICATION_COOLDOWN;
                        st.can_duplicate = false;
                    }
                    summoned_mobs.push(clone);
                }
                // Abeille : `BeeEnterHiveGoal.start` (Bee.java:701-707) —
                // la ruche stocke une copie de l'abeille, le mob est retiré.
                if let Some(hive) = mob.take_entered_hive() {
                    let pos = crate::world::gen::feature::Pos::new(hive.0, hive.1, hive.2);
                    let has_nectar = mob.has_nectar();
                    if crate::world::block_entity::beehive::add_occupant(
                        pos,
                        mob.clone(),
                        has_nectar,
                    ) {
                        mob.discarded = true;
                    }
                }
                // Piqûre d'abeille (`Bee.doHurtTarget`, Bee.java:219-242) :
                // Poison 10 s (Normal) / 18 s (Hard), amplificateur 0.
                if targetable && !invulnerable && mob.take_bee_sting() {
                    // `Bee.doHurtTarget` : `setStingerCount(+1)` sur la cible
                    // vivante (rendu par `BeeStingerLayer` sur le joueur).
                    self.player_health.stinger_count += 1;
                    let duration = mob.bee_poison_ticks(difficulty);
                    if duration > 0 {
                        self.worlds.effects.add(crate::entity::effect::ActiveEffect {
                            id: "minecraft:poison".to_string(),
                            amplifier: 0,
                            duration,
                            ambient: false,
                            show_particles: true,
                            show_icon: true,
                        });
                        self.player_health
                            .sync_absorption_effect(&self.worlds.effects);
                    }
                }
                // `IllusionerBlindnessSpellGoal.performSpellCasting` (l. 189) :
                // Cécité 400 ticks appliquée à la cible joueur.
                if let Some(duration) = mob.take_pending_player_blindness_ticks() {
                    if targetable {
                        self.worlds.effects.add(crate::entity::effect::ActiveEffect {
                            id: "minecraft:blindness".to_string(),
                            amplifier: 0,
                            duration,
                            ambient: false,
                            show_particles: true,
                            show_icon: true,
                        });
                        self.player_health
                            .sync_absorption_effect(&self.worlds.effects);
                    }
                }
                // Morsure d'araignée des cavernes (`CaveSpider.doHurtTarget`,
                // l. 30-49) : Poison 7 s (Normal) / 15 s (Hard), 0 sinon.
                if targetable && !invulnerable {
                    let puffer_sting = mob.take_pending_player_puffer_sting();
                    if let Some(duration) = mob.take_pending_player_poison_ticks() {
                        self.worlds.effects.add(crate::entity::effect::ActiveEffect {
                            id: "minecraft:poison".to_string(),
                            amplifier: 0,
                            duration,
                            ambient: false,
                            show_particles: true,
                            show_icon: true,
                        });
                        self.player_health
                            .sync_absorption_effect(&self.worlds.effects);
                    }
                    if puffer_sting {
                        // Événement client 9 (`ClientboundGameEventPacket.
                        // PUFFER_FISH_STING`) : `entity.puffer_fish.sting`,
                        // volume 1,0, pitch 1,0.
                        mob_sounds.push((
                            "entity.puffer_fish.sting",
                            Vector3::new(
                                mob.position.x,
                                mob.position.y + 0.8,
                                mob.position.z,
                            ),
                            1.0,
                            1.0,
                        ));
                    }
                }
                // Sons propres au tick (`entity.creeper.primed`,
                // `entity.phantom.swoop`, `entity.bee.*`).
                for (name, volume) in mob.take_pending_mob_sounds() {
                    mob_sounds.push((
                        name,
                        Vector3::new(mob.position.x, mob.position.y + 0.8, mob.position.z),
                        volume,
                        1.0,
                    ));
                }
                // Tir à distance (`RangedBowAttackGoal`) : la flèche produite ce
                // tick entre dans le registre (`Level.addFreshEntity`).
                if let Some(mut arrow) = mob.take_pending_projectile() {
                    // Vanilla exclut le tireur via son UUID (`ownedBy`) ; le
                    // registre de projectiles n'a pas d'UUID d'entité, il
                    // porte l'index du tireur dans la slice `mobs` (comme
                    // `pierced_mobs`). Posé ici pour *tous* les projectiles
                    // de mob (flèches, trident, shulker, potions…), pas
                    // seulement les boules de neige/crachats.
                    if arrow.owner_index.is_none() {
                        arrow.owner_index = Some(mob_index);
                    }
                    projectile::spawn_projectile(arrow);
                }
                // Crocs d'Evoker (`EvokerAttackSpellGoal`).
                for fang in mob.take_pending_fangs() {
                    let mut fang_rng = mob.rng;
                    projectile::spawn_projectile(projectile::Projectile::evoker_fangs(
                        fang.position,
                        fang.yaw,
                        fang.warmup,
                        &mut fang_rng,
                    ));
                    mob.rng = fang_rng;
                }
                // Invocations de Vex (`EvokerSummonSpellGoal`).
                let owner_uid = mob.uid;
                for spawn in mob.take_pending_summons() {
                    let mut summon_rng = mob.rng;
                    let mut vex = Mob::new(spawn.kind, spawn.position, &mut summon_rng);
                    mob.rng = summon_rng;
                    if let Some(state) = vex.vex.as_mut() {
                        state.limited_life = true;
                        state.life_ticks = spawn.life_ticks;
                        state.bound_origin = Some(spawn.position);
                        // `Evoker.setOwner(vex)` (`Vex.owner`).
                        state.owner = Some(owner_uid);
                    }
                    summoned_mobs.push(vex);
                }
                // `PathfindToRaidGoal.recruitNearby` : demande de recrutement
                // des raiders non affiliés à ≤ 16 blocs (appliquée après la
                // boucle).
                if mob.take_pending_raid_recruit() {
                    if let Some(center) = mob.raid_center {
                        raid_recruit_requests.push((mob.position, center));
                    }
                }
                if let Some((companions, target)) = mob.take_pending_patrol_target() {
                    patrol_target_requests.push((companions, target));
                }
                // Sons du tick avec volume/pitch Vanilla (`entity.evoker.*`,
                // `entity.vex.charge`, `entity.witch.throw`, `entity.ravager.*`,
                // `entity.llama.spit`, `entity.shulker.*`, `entity.guardian.attack`).
                for sound in mob.take_sound_events() {
                    mob_sounds.push((
                        sound.name,
                        Vector3::new(mob.position.x, mob.position.y + 1.2, mob.position.z),
                        sound.volume,
                        sound.pitch,
                    ));
                }
                if mob.phantom.as_ref().is_some_and(|p| p.cat_hiss_requested) {
                    if let Some(p) = mob.phantom.as_mut() {
                        p.cat_hiss_requested = false;
                    }
                    let a = mob.aabb();
                    cat_hiss_areas.push(crate::physics::collision::Aabb {
                        min: cgmath::Point3::new(
                            a.min.x - 16.0,
                            a.min.y - 16.0,
                            a.min.z - 16.0,
                        ),
                        max: cgmath::Point3::new(
                            a.max.x + 16.0,
                            a.max.y + 16.0,
                            a.max.z + 16.0,
                        ),
                    });
                }
                // `LivingEntity.playBlockFallSound` : son de chute du bloc
                // sous les pieds (volume ×0,5 / pitch ×0,75, `SoundSource.BLOCKS`).
                for block_id in mob.take_pending_block_fall_sounds() {
                    let ty = crate::audio::sound_type_for_block(block_id);
                    if ty.is_silent() {
                        continue;
                    }
                    if let Some(a) = &mut self.audio {
                        a.play_at(
                            crate::audio::SoundEvent::Block(
                                ty,
                                crate::audio::BlockAction::Fall,
                            ),
                            [mob.position.x, mob.position.y, mob.position.z],
                        );
                    }
                }
                mob_particles.extend(mob.take_pending_particles());
                if let Some(state) = mob.villager.as_mut() {
                    villager_particles.extend(state.take_pending_particles());
                    villager_fireworks.extend(state.take_pending_fireworks());
                }
                if let Some(sheep) = mob.take_pending_wololo_target() {
                    wololo_targets.push(sheep);
                }
                // `ZombieVillager.finishConversion` : `levelEvent(1027)` →
                // `entity.zombie_villager.converted`, volume 2.0, pitch
                // `(rand − rand) × 0.2 + 1`.
                if mob.take_pending_villager_converted() {
                    let pos = mob.position;
                    let r1 = crate::entity::rand01(&mut mob.rng);
                    let r2 = crate::entity::rand01(&mut mob.rng);
                    let pitch = (r1 - r2) * 0.2 + 1.0;
                    if let Some(audio) = &mut self.audio {
                        audio.play_named(
                            "entity.zombie_villager.converted",
                            crate::audio::SoundCategory::Hostile,
                            [pos.x, pos.y + 1.0, pos.z],
                            2.0,
                            pitch,
                        );
                    }
                }
                // `levelEvent(1040/1041/1048)` : `Zombie` → Drowned, Husk →
                // Zombie, Skeleton → Stray (`LevelRenderer.levelEvent` :
                // volume 2,0, pitch `(rand − rand) × 0,2 + 1`, Hostile).
                if let Some(sound) = mob.take_pending_conversion_sound() {
                    let pos = mob.position;
                    let r1 = crate::entity::rand01(&mut mob.rng);
                    let r2 = crate::entity::rand01(&mut mob.rng);
                    let pitch = (r1 - r2) * 0.2 + 1.0;
                    if let Some(audio) = &mut self.audio {
                        audio.play_named(
                            sound,
                            crate::audio::SoundCategory::Hostile,
                            [pos.x, pos.y + 1.0, pos.z],
                            2.0,
                            pitch,
                        );
                    }
                }
                // Timers d'IA persistants : tient à jour le NBT Java d'origine
                // (monde importé) pour que l'export réécrive `Fuse`/`AngerTime`
                // avec l'état courant au lieu d'une valeur périmée.
                if let Some(uuid) = mob.java_uuid {
                    if let Some(raw) = self.java_entity_raw.get_mut(&uuid) {
                        mob.write_goal_nbt(raw);
                    }
                }
                // Recul de mêlée (`LivingEntity.knockback(0.4)`) : appliqué au
                // joueur après la boucle (le joueur est emprunté en lecture par
                // `tick_ctx`).
                if let Some(kb) = mob.take_pending_knockback() {
                    player_knockback = Some(kb);
                }
                // Sons propres au Warden (`entity.warden.*` : émergence, dig,
                // rugissement, reniflement, sonic boom, battements, tendrils).
                for sound in mob.take_warden_sounds() {
                    mob_sounds.push((
                        sound.name,
                        Vector3::new(mob.position.x, mob.position.y + 1.9, mob.position.z),
                        sound.volume,
                        sound.pitch,
                    ));
                }
                // `EnderMan.teleport` (EnderMan.java:285-288) : son
                // `entity.enderman.teleport` + particules `PORTAL` aux deux
                // positions ; `playStareSound` (l. 158-166) est espacé de 400
                // ticks.
                if mob.take_enderman_teleported() {
                    // `Entity.moveTo` → `setOldPosAndRot` : la téléportation
                    // ne doit pas être interpolée à travers le monde.
                    mob.begin_render_tick();
                    mob_portals.push(mob.position);
                    mob_sounds.push((
                        "entity.enderman.teleport",
                        Vector3::new(mob.position.x, mob.position.y + 1.0, mob.position.z),
                        1.0,
                        1.0,
                    ));
                }
                if mob.take_enderman_stare_sound() {
                    mob_sounds.push((
                        "entity.enderman.stare",
                        Vector3::new(mob.position.x, mob.position.y + 2.0, mob.position.z),
                        2.5,
                        1.0,
                    ));
                }
                // Troc (`PiglinAi` 120 ticks) : les réponses de la table
                // `gameplay/piglin_bartering` tombent au sol devant le piglin.
                let thrower = crate::entity::ItemOwner::Mob {
                    uid: mob.uid,
                    kind: mob.kind,
                    baby: mob.baby,
                    java_uuid: mob.java_uuid,
                };
                for drop in mob.take_pending_barter_drops() {
                    if drop.count == 0 {
                        continue;
                    }
                    let name = crate::minecraft_data::item_name_by_id(drop.id as u32)
                        .unwrap_or("air");
                    let block_id = crate::app::gameplay::item_render_block(name);
                    let mut drop_rng = self.rng;
                    let mut entity = crate::entity::ItemEntity::spawn_item(
                        drop.id,
                        block_id,
                        drop.count as u32,
                        mob.position.x.floor() as i32,
                        mob.position.y.floor() as i32,
                        mob.position.z.floor() as i32,
                        &mut drop_rng,
                    );
                    // `PiglinAi.throwItems` → `BehaviorUtils.throwItem` :
                    // `setThrower(this.getUUID())`.
                    entity.owner = Some(thrower);
                    self.rng = drop_rng;
                    self.items.push(entity);
                }
                // Items lâchés par les Brains V3 (`GoAndGiveItemsToTarget`,
                // `Sniffer.dropSeed`, `Goat.dropHorn`) : position/vitesse
                // explicites.
                for drop in mob.take_pending_item_drops() {
                    if drop.stack.count == 0 {
                        continue;
                    }
                    let name = if drop.stack.item {
                        crate::minecraft_data::item_name_by_id(drop.stack.id as u32)
                            .unwrap_or("air")
                    } else {
                        crate::minecraft_data::block_name(drop.stack.id)
                    };
                    let item_id = if drop.stack.item {
                        drop.stack.id
                    } else {
                        crate::minecraft_data::item_id_u16(name)
                            .unwrap_or(drop.stack.id)
                    };
                    let block_id = if drop.stack.item {
                        crate::app::gameplay::item_render_block(name)
                    } else {
                        drop.stack.id
                    };
                    let mut drop_rng = self.rng;
                    let mut entity = crate::entity::ItemEntity::spawn_item(
                        item_id,
                        block_id,
                        drop.stack.count as u32,
                        drop.position.x.floor() as i32,
                        drop.position.y.floor() as i32,
                        drop.position.z.floor() as i32,
                        &mut drop_rng,
                    );
                    self.rng = drop_rng;
                    // `BehaviorUtils.throwItem` : `setThrower(mob.getUUID())`.
                    entity.owner = Some(crate::entity::ItemOwner::Mob {
                        uid: mob.uid,
                        kind: mob.kind,
                        baby: mob.baby,
                        java_uuid: mob.java_uuid,
                    });
                    entity.position = drop.position;
                    entity.prev_position = drop.position;
                    entity.meta = drop.meta;
                    if drop.pickup_delay > 0 {
                        entity.pickup_delay = drop.pickup_delay;
                    }
                    if drop.velocity.magnitude2() > 1.0e-8 {
                        entity.velocity = drop.velocity;
                    }
                    self.items.push(entity);
                }
                // Ambiance du mob (`entity.<mob>.ambient`) : tirage rare par
                // tick (~1/200), comme les `ambientSoundInterval` Vanilla.
                // Générateur local (mob + âge) pour ne pas perturber le RNG
                // global des drops/spawns. L'enderman « creepy » crie
                // (`getAmbientSound` → `ENDERMAN_SCREAM`, EnderMan.java:297-299)
                // et le piglin suit son activité (`PiglinAi.java:513-535`).
                // Le Warden gère lui-même son ambiance (`getAmbientSound`
                // dépend du niveau de colère, `Warden.tick_warden`) : pas de
                // tirage générique `entity.warden.ambient` en double.
                // Le villageois suit `Mob.ambientSoundTime` exactement dans
                // `entity::villager::run_brain` (80 ticks, silence en dormant).
                if !mob.is_dead() && mob.kind != MobKind::Warden && mob.kind != MobKind::Villager {
                    let mut seed = mob.rng
                        ^ (mob.age_ticks as u32).wrapping_mul(0x9E37_79B9)
                        ^ mob.kind.path().len() as u32;
                    if crate::entity::rand01(&mut seed) < 0.005 {
                        let pos = [mob.position.x, mob.position.y + 0.8, mob.position.z];
                        if mob.kind == MobKind::Strider {
                            // `Strider.getAmbientSound()` : muet sous tentation
                            // ou panique (`strider_ambient_sound`).
                            if let Some(name) = mob.strider_ambient_sound() {
                                mob_sounds.push((
                                    name,
                                    Vector3::new(pos[0], pos[1], pos[2]),
                                    1.0,
                                    1.0,
                                ));
                            }
                        } else {
                            let special = if mob.kind == MobKind::Enderman && mob.is_creepy() {
                                Some("entity.enderman.scream")
                            } else if mob.kind == MobKind::Panda {
                                Some(mob.panda_ambient_sound())
                            } else if mob.kind == MobKind::Cat {
                                Some(mob.cat_ambient_sound())
                            } else if mob.kind == MobKind::Fox {
                                // `Fox.getAmbientSound` (Fox.java:625-640) :
                                // endormi → `fox.sleep` ; nuit, 1/10 et aucun
                                // joueur à ≤ 16 blocs → `fox.screech` (volume
                                // 2,0 par `playAmbientSound`) ; sinon
                                // `fox.ambient`.
                                Some(if mob.fox_is_sleeping() {
                                    "entity.fox.sleep"
                                } else if !mob.world_daytime
                                    && crate::entity::rand01(&mut seed) < 0.1
                                    && self.player.map_or(true, |p| {
                                        let dx = p.position.x - mob.position.x;
                                        let dy = p.position.y - mob.position.y;
                                        let dz = p.position.z - mob.position.z;
                                        dx * dx + dy * dy + dz * dz > 256.0
                                    })
                                {
                                    "entity.fox.screech"
                                } else {
                                    "entity.fox.ambient"
                                })
                            } else if mob.kind == MobKind::Parrot {
                                // `Parrot.getAmbientSound` : 1/1000 hors
                                // Peaceful d'imiter un mob, sinon ambiance.
                                Some(crate::entity::shoulder::parrot_ambient_sound(
                                    difficulty == 0,
                                    &mut seed,
                                ))
                            } else {
                                mob.piglin_activity_sound()
                            };
                            if let Some(name) = special {
                                // `Fox.playAmbientSound` : volume 2,0 pour
                                // `entity.fox.screech`.
                                let volume = if name == "entity.fox.screech" {
                                    2.0
                                } else {
                                    1.0
                                };
                                mob_sounds.push((
                                    name,
                                    Vector3::new(pos[0], pos[1], pos[2]),
                                    volume,
                                    1.0,
                                ));
                            } else if let Some(a) = &mut self.audio {
                                let ev = crate::audio::mob_event(
                                    mob.kind.path(),
                                    crate::audio::MobSoundAction::Ambient,
                                )
                                .unwrap_or(crate::audio::SoundEvent::MobAmbient);
                                a.play_at(ev, pos);
                            }
                        }
                    }
                }
            }
            // `PathfindToRaidGoal.recruitNearby` (`Raids.canJoinRaid` +
            // `Raid.joinRaid(group, raider, null, true)`) : les raiders non
            // affiliés vivants à ≤ 16 blocs (AABB gonflée) et `noActionTime
            // <= 2400` rejoignent le raid sans être déplacés ni rééquipés.
            if !raid_recruit_requests.is_empty() {
                let mut joined: Vec<(crate::world::gen::feature::Pos, &'static str, crate::world::gen::feature::Pos)> =
                    Vec::new();
                for (origin, center) in raid_recruit_requests {
                    for m in mobs.iter_mut() {
                        if m.is_dead()
                            || m.discarded
                            || !crate::entity::mob::is_raider_kind(m.kind)
                            || m.raid
                            || m.no_action_time > 2400
                        {
                            continue;
                        }
                        let dx = (m.position.x - origin.x).abs();
                        let dz = (m.position.z - origin.z).abs();
                        let hw = 16.0 + m.width() * 0.5;
                        let y_ok = m.position.y + m.height() >= origin.y - 16.0
                            && m.position.y <= origin.y + 16.0;
                        if dx > hw || dz > hw || !y_ok {
                            continue;
                        }
                        m.raid = true;
                        m.raid_active = true;
                        m.raid_center = Some(center);
                        let bx = m.position.x.floor() as i32;
                        let by = m.position.y.floor() as i32;
                        let bz = m.position.z.floor() as i32;
                        joined.push((
                            crate::world::gen::feature::Pos::new(center[0], center[1], center[2]),
                            m.kind.name(),
                            crate::world::gen::feature::Pos::new(bx, by, bz),
                        ));
                    }
                }
                for (center, kind, pos) in joined {
                    self.worlds.raids.join_raider_at(center, kind, pos);
                }
            }
            // `LivingEntity.aiStep` → `pushEntities` pour chaque mob :
            // cramming entre mobs (`maxEntityCramming`, tirage 1/4, 6,0 dégâts
            // `cramming` `BYPASSES_ARMOR`). Le joueur (cible de ses propres
            // dégâts de cramming) est compté s'il est poussable dans l'AABB.
            let max_cramming = self.game_rules.get("maxEntityCramming");
            if max_cramming > 0 {
                let player_alive = !self.dead && !self.player_health.is_dead();
                let player_spectator =
                    self.game_mode == gamerules::GameMode::Spectator;
                let passenger_flags =
                    crate::entity::mob::cramming_passenger_flags(&mobs, self.player.as_ref());
                let mut grid = crate::entity::mob::MobSpatialGrid::build(&mobs);
                for i in 0..mobs.len() {
                    let mob = &mobs[i];
                    if mob.is_dead()
                        || mob.discarded
                        || mob.ai.riding.is_some()
                        || mob.kind == MobKind::Bat
                    {
                        continue;
                    }
                    let (total, non_passengers) = grid.count_cramming_neighbors(
                        &mobs,
                        i,
                        &world,
                        self.player.as_ref(),
                        player_alive,
                        player_spectator,
                        &passenger_flags,
                    );
                    mobs[i].apply_cramming(max_cramming, total, non_passengers);
                }
            }
            // Alertes inter-mobs des buts de ciblage (`HurtByTargetGoal`
            // `alertOthers`, `ResetUniversalAngerTargetGoal`) : appliquées
            // après la boucle (le tick d'un mob ne voit pas les autres).
            crate::entity::ai::apply_target_alerts(&mut mobs);
            // `LongDistancePatrolGoal` : le chef recopie son nouveau point de
            // patrouille aux compagnons (`PatrollingMonster.setPatrolTarget`,
            // qui remet `patrolling = true`).
            for (companions, target) in patrol_target_requests {
                for id in companions {
                    if let Some(m) = mobs
                        .iter_mut()
                        .find(|m| crate::entity::ai::EntityId::mob(m.uid) == id)
                    {
                        if !m.is_dead() && !m.discarded {
                            m.set_patrol_target(target);
                        }
                    }
                }
            }
            // `TradeWithVillager` / `YieldJobSite` : passe inter-villageois
            // (le tick d'un mob ne voit pas les autres, même limite que les
            // alertes ci-dessus).
            {
                let mut social_rng = self.rng;
                crate::entity::villager::villager_social_tick(
                    &mut mobs,
                    &world,
                    &mut social_rng,
                );
                // `VillagerMakeLove` (package IDLE) : appariement, regards,
                // cœurs et naissance au lit libre (les bébés entrent dans le
                // monde après la boucle via `summoned_mobs`).
                crate::entity::villager::villager_breeding_tick(
                    &mut mobs,
                    &mut world,
                    &mut summoned_mobs,
                    &mut social_rng,
                );
                self.rng = social_rng;
            }
            // Mémoire du propriétaire (`OwnerHurtByTargetGoal`) : le dernier
            // mob ayant blessé le joueur ce tick est mémorisé sur les animaux
            // apprivoisés (le joueur n'a pas d'`AiState`).
            if let Some(uid) = player_hurt_by_uid {
                let id = crate::entity::ai::EntityId::mob(uid);
                for m in mobs.iter_mut() {
                    if m.tame
                        || (m.kind == MobKind::Fox && m.fox_trusts_local_player())
                    {
                        m.ai.owner_last_hurt_by = Some((id, world_tick));
                    }
                }
            }
            // `LandOnOwnersShoulderGoal` : un perroquet apprivoisé, non assis
            // et sans laisse dont l'AABB croise celle du propriétaire monte
            // sur l'épaule libre (`Player.setEntityOnShoulder`) puis est retiré.
            if self.worlds.shoulder_left.is_none() || self.worlds.shoulder_right.is_none() {
                let spectator = self.game_mode == gamerules::GameMode::Spectator;
                let player_uuid = self
                    .java_player_source
                    .as_ref()
                    .and_then(|p| p.uuid)
                    .unwrap_or(crate::entity::villager::LOCAL_PLAYER_UUID);
                let mut player_in_powder = false;
                if !spectator && !player.flying && !player.in_water {
                    let pb = player.aabb();
                    let x0 = (pb.min.x + 1.0e-7).floor() as i32;
                    let y0 = (pb.min.y + 1.0e-7).floor() as i32;
                    let z0 = (pb.min.z + 1.0e-7).floor() as i32;
                    let x1 = (pb.max.x - 1.0e-7).floor() as i32;
                    let y1 = (pb.max.y - 1.0e-7).floor() as i32;
                    let z1 = (pb.max.z - 1.0e-7).floor() as i32;
                    'scan: for x in x0..=x1 {
                        for y in y0..=y1 {
                            for z in z0..=z1 {
                                let id = world.get_block_world(x, y, z);
                                if crate::minecraft_data::block_name(id) == "powder_snow" {
                                    player_in_powder = true;
                                    break 'scan;
                                }
                            }
                        }
                    }
                }
                let can_store = player.riding.is_none()
                    && player.on_ground
                    && !player.in_water
                    && !player_in_powder;
                if !spectator
                    && !player.flying
                    && !player.in_water
                    && !player_in_powder
                    && can_store
                {
                    let player_box = player.aabb();
                    let now = world.ticks.now();
                    for mob in mobs.iter_mut() {
                        if mob.kind != MobKind::Parrot
                            || mob.is_dead()
                            || !mob.tame
                            || mob.owner != Some(player_uuid)
                            || mob.sitting
                            || mob.in_sitting_pose
                            || mob.leash.is_some()
                            || mob.ai.riding.is_some()
                            || !mob.parrot_can_sit_on_shoulder()
                        {
                            continue;
                        }
                        if !player_box.intersects(&mob.aabb()) {
                            continue;
                        }
                        if self.worlds.shoulder_left.is_none() {
                            if let Some(parrot) =
                                crate::entity::shoulder::ShoulderParrot::from_mob(mob)
                            {
                                self.worlds.shoulder_left = Some(parrot);
                                mob.discarded = true;
                                self.worlds.shoulder_time = now;
                            }
                        } else if self.worlds.shoulder_right.is_none() {
                            if let Some(parrot) =
                                crate::entity::shoulder::ShoulderParrot::from_mob(mob)
                            {
                                self.worlds.shoulder_right = Some(parrot);
                                mob.discarded = true;
                                self.worlds.shoulder_time = now;
                            }
                        }
                        if self.worlds.shoulder_left.is_some()
                            && self.worlds.shoulder_right.is_some()
                        {
                            break;
                        }
                    }
                }
            }
        }
        // `Parrot.aiStep` : `level.random.nextInt(400) == 0` déclenche
        // `imitateNearbyMobs` (volume 0,7, pitch aléatoire) ; le tirage et la
        // sélection se font ici car le tick d'un mob ne voit pas les autres.
        for i in 0..mobs.len() {
            if mobs[i].kind != MobKind::Parrot {
                continue;
            }
            let (position, silent, alive, bounds) = {
                let m = &mobs[i];
                (m.position, m.silent, m.is_alive(), m.aabb())
            };
            if !alive || silent {
                continue;
            }
            let mut rng = mobs[i].rng;
            if crate::entity::rand_int(
                &mut rng,
                crate::entity::shoulder::PARROT_IMITATE_INTERVAL as u32,
            ) == 0
            {
                if let Some((sound, pitch)) =
                    parrot_imitate_nearby(&mobs, bounds, &mut rng)
                {
                    mob_sounds.push((
                        sound,
                        Vector3::new(position.x, position.y + 0.8, position.z),
                        crate::entity::shoulder::PARROT_IMITATE_VOLUME,
                        pitch,
                    ));
                }
            }
            mobs[i].rng = rng;
        }
        // Œufs de tortue écrasés par des mobs : re-maillage des chunks touchés.
        for key in turtle_egg_dirty {
            self.request_remesh(key.0 * 16, key.1 * 16);
        }
        for (x, z) in dripleaf_dirty {
            self.request_remesh(x, z);
        }
        // Effets des blocs de poudreuse détruits par les mobs (hors verrou).
        if let Some(id) = crate::minecraft_data::id_by_name("powder_snow") {
            for (x, y, z) in powder_snow_breaks {
                let center = [x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5];
                if let Some(a) = &mut self.audio {
                    a.dig_block(id, center);
                }
                if let Some(r) = &mut self.renderer {
                    r.particles_mut().spawn_block_break(
                        id,
                        Vector3::new(center[0], center[1], center[2]),
                    );
                }
            }
        }
        // Ravager : butin des feuilles/cultures détruites (hors verrou).
        for (spawn, (bx, by, bz)) in ravager_drops {
            if spawn.count == 0 {
                continue;
            }
            let mut drop_rng = self.rng;
            let entity = crate::entity::ItemEntity::spawn_item(
                spawn.item_id,
                spawn.block_id,
                spawn.count,
                bx,
                by,
                bz,
                &mut drop_rng,
            );
            self.rng = drop_rng;
            self.items.push(entity);
        }
        // Effets de casse des blocs détruits par un Ravager (hors verrou).
        for ((x, y, z), block, _state) in ravager_breaks {
            let center = [x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5];
            if let Some(a) = &mut self.audio {
                a.dig_block(block, center);
            }
            if let Some(r) = &mut self.renderer {
                r.particles_mut().spawn_block_break(
                    block,
                    Vector3::new(center[0], center[1], center[2]),
                );
            }
        }
        // Positions des passagers après le déplacement des véhicules.
        Mob::sync_mob_riders(&mut mobs);
        // `Panda.afterSneeze` : les autres pandas adultes au sol, hors eau et
        // pouvant agir, dans l'AABB gonflée de 10, sautent (`jumpFromGround`,
        // vitesse verticale 0.42).
        {
            let mut sources: Vec<usize> = Vec::new();
            for (i, m) in mobs.iter_mut().enumerate() {
                if m.take_panda_sneeze_jump() {
                    sources.push(i);
                }
            }
            for src in sources {
                let a = mobs[src].aabb();
                let (min_x, max_x) = (a.min.x - 10.0, a.max.x + 10.0);
                let (min_y, max_y) = (a.min.y - 10.0, a.max.y + 10.0);
                let (min_z, max_z) = (a.min.z - 10.0, a.max.z + 10.0);
                let mut jumps = Vec::new();
                for (j, other) in mobs.iter().enumerate() {
                    if j == src || other.kind != MobKind::Panda || other.baby || other.is_dead() {
                        continue;
                    }
                    if !other.on_ground || other.in_water_flag || !other.panda_can_perform_action() {
                        continue;
                    }
                    let oa = other.aabb();
                    if oa.max.x >= min_x
                        && oa.min.x <= max_x
                        && oa.max.y >= min_y
                        && oa.min.y <= max_y
                        && oa.max.z >= min_z
                        && oa.min.z <= max_z
                    {
                        jumps.push(j);
                    }
                }
                for j in jumps {
                    mobs[j].velocity.y = 0.42;
                    mobs[j].on_ground = false;
                }
            }
        }
        self.mobs = mobs;
        for (mob_index, stack, meta) in dolphin_pickup_events {
            self.advancement_mob_picked_up_thrown_item(mob_index, stack, meta);
        }
        // `Creeper.explodeCreeper` : les demandes d'explosion produites pendant
        // le tick des mobs sont collectées avant le retrait des cadavres (le
        // creeper explose passe à `death_time = 20` et sort de `self.mobs`).
        let mut creeper_explosions: Vec<(
            crate::entity::mob::CreeperExplosionRequest,
            Vec<crate::entity::effect::ActiveEffect>,
            bool,
        )> = Vec::new();
        for mob in &mut self.mobs {
            if let Some(request) = mob.take_pending_creeper_explosion() {
                let effects: Vec<_> = mob.effects.iter().cloned().collect();
                // `Creeper.isPowered()` : un creeper chargé lâche une tête
                // (`Creeper.dropCustomDeathLoot`), compteur `droppedSkulls`
                // volatil partagé par toute l'explosion.
                creeper_explosions.push((request, effects, mob.is_powered()));
            }
        }
        // `Shulker.onPeekAmountChange` (Shulker.java:237-244) : à l'ouverture
        // du couvercle, les entités de la tranche balayée (hors shulkers,
        // `noPhysics` — Vex — et passagers du même véhicule) sont poussées de
        // `f2 × step(opposite)` par `Entity.move(MoverType.SHULKER, delta)` :
        // balayage de collision complet contre les blocs (`sweep_movement`).
        let shulker_pushes: Vec<crate::entity::mob::ShulkerPushEvent> = self
            .mobs
            .iter_mut()
            .filter_map(|mob| mob.take_shulker_push())
            .collect();
        if !shulker_pushes.is_empty() {
            if let Ok(world) = self.world.lock() {
                for push in shulker_pushes {
                    for mob in self.mobs.iter_mut() {
                        if mob.kind == MobKind::Shulker || mob.kind == MobKind::Vex {
                            continue;
                        }
                        let aabb = mob.aabb();
                        if push.intersects_aabb(&aabb) {
                            let delta = crate::physics::collision::sweep_movement(
                                &world,
                                &aabb,
                                push.delta,
                            );
                            mob.position += delta;
                            mob.prev_position += delta;
                        }
                    }
                    if let Some(player) = self.player.as_mut() {
                        let aabb = player.aabb();
                        if push.intersects_aabb(&aabb) {
                            let delta = crate::physics::collision::sweep_movement(
                                &world,
                                &aabb,
                                push.delta,
                            );
                            player.position += delta;
                            player.prev_position += delta;
                        }
                    }
                }
            }
        }
        // `SkeletonTrapGoal` (`SkeletonTrapGoal.java`) : un cheval-squelette
        // piégé dont le joueur vivant non spectateur s'approche à ≤ 10 blocs
        // libère un éclair visuel et quatre squelettes montés (le cheval
        // piégé + trois chevaux-squelettes invoqués).
        self.trigger_skeleton_traps();
        // Feux d'artifice de `CelebrateVillagersSurvivedRaid` (1/200) :
        // `FireworkRocketEntity` construit depuis le tag `Fireworks` tiré.
        if !villager_fireworks.is_empty() {
            let mut fw_rng = self.rng;
            for fw in villager_fireworks {
                let projectile = projectile::Projectile::firework_placed(
                    fw.position,
                    fw.position,
                    Some(fw.fireworks),
                    &mut fw_rng,
                );
                projectile::spawn_projectile(projectile);
            }
            self.rng = fw_rng;
        }
        // `Mob.aiStep` → `InventoryCarrier.pickUpItem` pour les villageois
        // (`WANTED_ITEMS` / `requestedItems`, `mobGriefing` requis).
        let (_, villager_pickup_events) =
            crate::entity::villager::villager_pickup_items_with_events(
                &mut self.mobs,
                &mut self.items,
                mob_griefing,
            );
        for (mob_index, stack, meta) in villager_pickup_events {
            self.advancement_mob_picked_up_thrown_item(mob_index, stack, meta);
        }
        // `PiglinAi.broadcastAngerTarget` / `StartHuntingHoglin` : la chasse
        // lancée par un piglin est propagée aux adultes proches (le tick d'un
        // mob ne voit pas les autres).
        self.apply_piglin_hunt_broadcasts();
        self.piglin_pickup_items();
        self.allay_pickup_items();
        self.panda_pickup_items();
        self.fox_pickup_items();
        self.raider_pickup_banners();
        // Coups de mêlée inter-mobs (golem, chasse au hoglin du piglin,
        // Zoglin/Hoglin/PiglinBrute) : dégâts, recul et **attaquant** sont
        // posés par le tick, puis appliqués ici (le mob ne peut pas emprunter
        // `self.mobs` pendant la boucle). Un coup par mob et par tick.
        let mut mob_attacks = Vec::new();
        // Ripostes d'Épines inter-mobs (`Mob.doHurtTarget` →
        // `doEnchantDamageEffects`) : calculées pendant l'application du coup,
        // résolues après la boucle (emprunts croisés `attaquant`/`victime`).
        let mut thorns_events: Vec<(
            usize,
            usize,
            Vec<crate::entity::enchant_effects::ThornsProc>,
        )> = Vec::new();
        for (i, mob) in self.mobs.iter_mut().enumerate() {
            if let Some(attack) = mob.take_pending_mob_attack() {
                mob_attacks.push((i, attack));
            }
            // `Pufferfish.touch` : une piqûre par cible mob (plusieurs possibles).
            for attack in mob.take_pending_puffer_attacks() {
                mob_attacks.push((i, attack));
            }
        }
        for (attacker, attack) in mob_attacks {
            let attacker_kind = self
                .mobs
                .get(attacker)
                .map(|mob| mob.kind)
                .unwrap_or(MobKind::Zombie);
            let attacker_pos = self.mobs.get(attacker).map(|mob| mob.position);
            let attacker_uid = self.mobs.get(attacker).map(|m| m.uid);
            let attacker_frog_variant = self
                .mobs
                .get(attacker)
                .and_then(|m| m.frog.as_ref())
                .map(|st| st.variant);
            if let Some(victim) = self.mobs.get_mut(attack.target) {
                if victim.is_alive() {
                    // `ShootTongue` / `Frog.doHurtTarget` : la source de dégâts
                    // est la grenouille (`source_entity` = Frog de variante X),
                    // ce qui déclenche le froglight du magma cube.
                    let applied = if let (MobKind::Frog, Some(variant)) =
                        (attacker_kind, attacker_frog_variant)
                    {
                        victim.hurt_from_frog(attack.damage, variant)
                    } else {
                        match attacker_uid {
                            Some(uid) => victim.hurt_from_mob_entity(
                                attack.damage,
                                attacker_kind,
                                attacker,
                                crate::entity::ai::EntityId::mob(uid),
                            ),
                            None => {
                                victim.hurt_from_mob_index(attack.damage, attacker_kind, attacker)
                            }
                        }
                    };
                    victim.velocity = attack.knockback;
                    // `CaveSpider.doHurtTarget` : le Poison n'est ajouté que si
                    // `super.doHurtTarget` (le `hurt`) a réussi.
                    if applied && attack.poison_ticks > 0 && victim.is_alive() {
                        victim.add_effect(crate::entity::effect::ActiveEffect {
                            id: "minecraft:poison".to_string(),
                            amplifier: 0,
                            duration: attack.poison_ticks,
                            ambient: false,
                            show_particles: true,
                            show_icon: true,
                        });
                    }
                    // `Pufferfish.touch` : son `entity.puffer_fish.sting`
                    // (volume 1,0, pitch 1,0) si le `hurt` a réussi.
                    if applied && attacker_kind == MobKind::Pufferfish {
                        if let Some(pos) = attacker_pos {
                            mob_sounds.push((
                                "entity.puffer_fish.sting",
                                Vector3::new(pos.x, pos.y + 0.8, pos.z),
                                1.0,
                                1.0,
                            ));
                        }
                    }
                    // `doEnchantDamageEffects(this, victim)` : les Épines de
                    // l'équipement de la victime blessent l'attaquant.
                    if applied && attacker != attack.target {
                        let procs = victim.thorns_post_hurt();
                        if !procs.is_empty() {
                            thorns_events.push((attack.target, attacker, procs));
                        }
                    }
                }
            }
        }
        // Résolution des ripostes d'Épines entre mobs : l'attaquant encaisse
        // `thorns(victime)` (source = mob blessé), puis la pièce d'armure
        // tirée de la victime subit `hurtAndBreak(2)` (Solidité comprise).
        for (victim_idx, attacker_idx, procs) in thorns_events {
            let victim_kind = self
                .mobs
                .get(victim_idx)
                .map(|mob| mob.kind)
                .unwrap_or(MobKind::Zombie);
            let victim_uid = self.mobs.get(victim_idx).map(|mob| mob.uid);
            for proc in &procs {
                if proc.damage <= 0 {
                    continue;
                }
                if let Some(attacker_mob) = self.mobs.get_mut(attacker_idx) {
                    match victim_uid {
                        Some(uid) => {
                            attacker_mob.hurt_from_mob_entity(
                                proc.damage as f32,
                                victim_kind,
                                victim_idx,
                                crate::entity::ai::EntityId::mob(uid),
                            );
                        }
                        None => {
                            attacker_mob.hurt_from_mob_index(
                                proc.damage as f32,
                                victim_kind,
                                victim_idx,
                            );
                        }
                    }
                }
            }
            for proc in &procs {
                if let Some(armor_index) = proc.armor_slot {
                    if let Some(victim) = self.mobs.get_mut(victim_idx) {
                        victim.damage_thorns_armor(armor_index);
                    }
                }
            }
        }
        // WOLOLO : `Sheep.setColor(DyeColor.RED)` (Evoker.java:300-306) sur les
        // moutons bleus désignés par l'automate.
        for index in wololo_targets {
            if let Some(sheep) = self.mobs.get_mut(index) {
                if sheep.kind == MobKind::Sheep {
                    sheep.variants.sheep_color =
                        Some(crate::render::entity::variants::SheepColor::Red);
                }
            }
        }
        // Les Vex invoqués entrent dans le monde après la boucle (emprunt de
        // `self.mobs` pendant les ticks).
        self.mobs.extend(summoned_mobs);
        // `Digging.stop` : un Warden qui a fini de creuser est retiré sans
        // animation de mort ni butin (`remove(DISCARDED)`).
        self.mobs.retain(|mob| !mob.is_discarded());
        // `BeehiveBlockEntity.serverTick` (l. 269-279) : les abeilles dont
        // l'occupation est terminée sortent de la ruche (hors nuit/pluie).
        let (hive_releases, hive_dirty) = if let Ok(mut world) = self.world.lock() {
            let releases = crate::world::block_entity::beehive::tick_all(
                &world,
                daytime,
                self.weather >= 1,
            );
            // Le miel livré monte dans le registre de la ruche : recopier
            // `honey_level` dans l'état du bloc (rendu + comparateur).
            let dirty =
                crate::world::block_entity::beehive::sync_block_states(&mut world);
            (releases, dirty)
        } else {
            (Vec::new(), Vec::new())
        };
        if let Some(mesher) = &self.mesher {
            for key in hive_dirty {
                mesher.request_mesh(key);
            }
        }
        for (pos, mut mob, honey_delivered) in hive_releases {
            // `releaseOccupant` (l. 207-212) : sortie sur la face de la ruche,
            // au centre du bloc, à `0.55 + largeur / 2` (face +X simplifiée,
            // l'orientation du bloc n'est pas exposée par le registre).
            let width = mob.width();
            mob.position = Vector3::new(
                pos.x as f32 + 1.0 + 0.55 + width / 2.0,
                pos.y as f32 + 0.5 - mob.height() / 2.0,
                pos.z as f32 + 0.5,
            );
            self.mobs.push(mob);
            mob_sounds.push((
                "block.beehive.exit",
                Vector3::new(pos.x as f32 + 0.5, pos.y as f32 + 0.5, pos.z as f32 + 0.5),
                1.0,
                1.0,
            ));
            if honey_delivered {
                mob_sounds.push((
                    "block.beehive.work",
                    Vector3::new(pos.x as f32 + 0.5, pos.y as f32 + 0.5, pos.z as f32 + 0.5),
                    1.0,
                    1.0,
                ));
            }
        }
        // `PhantomSweepAttackGoal` → `Cat.hiss()` sur chaque chat vivant dans
        // la zone du phantom (volume 1.0, pitch 1.0 : `Cat` n'override ni
        // `getSoundVolume` ni `getVoicePitch`).
        for area in &cat_hiss_areas {
            for cat in &self.mobs {
                if cat.kind == MobKind::Cat
                    && !cat.is_dead()
                    && crate::physics::collision::Aabb::intersects(
                        area,
                        &cat.aabb(),
                    )
                {
                    mob_sounds.push((
                        "entity.cat.hiss",
                        Vector3::new(cat.position.x, cat.position.y + 0.5, cat.position.z),
                        1.0,
                        1.0,
                    ));
                }
            }
        }
        // Sons/particules différés (emprunts du renderer/audio hors verrou).
        for (name, pos, volume, pitch) in mob_sounds {
            if let Some(a) = &mut self.audio {
                // `block.beehive.*` → BLOCKS ; cris de mobs → HOSTILE
                // (`Monster.getSoundSource`).
                let category = if name.starts_with("block.") {
                    crate::audio::SoundCategory::Blocks
                } else {
                    crate::audio::SoundCategory::Hostile
                };
                a.play_named(
                    name,
                    category,
                    [pos.x, pos.y, pos.z],
                    volume,
                    pitch,
                );
            }
        }
        // `PowderSnowBlock.entityInside` (client) : mobs en mouvement dans la
        // poudreuse (cellule approchée par `floor(position.y)`).
        let powder_snow_mobs: Vec<(Vector3<f32>, i32)> = self
            .mobs
            .iter()
            .filter(|m| {
                m.is_in_powder_snow()
                    && (m.position.x != m.prev_position.x
                        || m.position.z != m.prev_position.z)
            })
            .map(|m| (m.position, m.position.y.floor() as i32))
            .collect();
        // `LivingEntity.tickEffects` (côté client) : particules d'effet de
        // statut autour des mobs vivants (couleur/ambiance des effets visibles).
        let ambient_effect_mobs: Vec<(Vector3<f32>, f32, f32, u32, bool, bool)> = self
            .mobs
            .iter()
            .filter(|m| !m.is_dead())
            .filter_map(|m| {
                let color = crate::entity::effect::living_entity_effect_color(&m.effects);
                (color != 0).then(|| {
                    (
                        m.position,
                        m.width(),
                        m.height(),
                        color,
                        crate::entity::effect::all_effects_ambient(&m.effects),
                        crate::entity::effect::is_invisible(&m.effects),
                    )
                })
            })
            .collect();
        if let Some(renderer) = &mut self.renderer {
            // Verrou du monde en `try_lock` (jamais bloquant : si l'appelant
            // tient déjà le monde, la teinte de biome retombe sur le blanc
            // neutre). Portée limitée à ce bloc pour libérer `self`.
            let mob_particle_world = self.world.try_lock().ok();
            use crate::entity::mob::MobParticleKind;
            use crate::render::particles::ParticleKind;
            let particles = renderer.particles_mut();
            for (pos, width, height, color, ambient, invisible) in ambient_effect_mobs {
                particles.spawn_living_entity_effect_particle(
                    pos, width, height, color, ambient, invisible,
                );
            }
            for (pos, block_y) in powder_snow_mobs {
                particles.spawn_powder_snow_snowflake(pos.x, block_y, pos.z);
            }
            for p in mob_particles {
                match p.kind {
                    MobParticleKind::EntityEffect => {
                        // `SpellcasterIllager.tick` : `ENTITY_EFFECT` avec la
                        // couleur du sort passée en arguments de vitesse
                        // (constructeur `SpellParticle`).
                        particles.spawn_spell_particle(p.position, p.color, false);
                    }
                    MobParticleKind::Poof => {
                        // `ParticleTypes.POOF` = `ExplodeParticle` (sprites
                        // `poof.json` generic_7..0, jitter ±0,05, teinte
                        // grise aléatoire, gravité -0,1, friction 0,9).
                        particles.spawn_with_velocity(
                            ParticleKind::Poof,
                            p.position,
                            p.velocity,
                        );
                    }
                    MobParticleKind::Witch => {
                        // `ParticleTypes.WITCH` (`spell_7..0`, teinte tirée).
                        particles.spawn_witch_particle(p.position);
                    }
                    MobParticleKind::Heart => {
                        particles.spawn_with_velocity(
                            ParticleKind::Heart,
                            p.position,
                            p.velocity,
                        );
                    }
                    MobParticleKind::Smoke => {
                        particles.spawn_with_velocity(
                            ParticleKind::Smoke,
                            p.position,
                            p.velocity,
                        );
                    }
                    MobParticleKind::Sneeze => {
                        particles.spawn_with_velocity(
                            ParticleKind::Sneeze,
                            p.position,
                            p.velocity,
                        );
                    }
                    MobParticleKind::Item => {
                        particles.spawn_item_particle(
                            p.color as u16,
                            p.position,
                            p.velocity,
                        );
                    }
                    MobParticleKind::SonicBoom => {
                        particles.spawn_sonic_boom(p.position);
                    }
                    MobParticleKind::HappyVillager => {
                        particles.spawn_with_velocity(
                            ParticleKind::HappyVillager,
                            p.position,
                            p.velocity,
                        );
                    }
                    MobParticleKind::Flame => {
                        particles.spawn_with_velocity(
                            ParticleKind::Flame,
                            p.position,
                            p.velocity,
                        );
                    }
                    MobParticleKind::Cloud => {
                        particles.spawn_with_velocity(
                            ParticleKind::Cloud,
                            p.position,
                            p.velocity,
                        );
                    }
                    MobParticleKind::SquidInk => {
                        particles.spawn_squid_ink(p.position, p.velocity, p.color);
                    }
                    MobParticleKind::Bubble => {
                        particles.spawn_with_velocity(
                            ParticleKind::Bubble,
                            p.position,
                            p.velocity,
                        );
                    }
                    MobParticleKind::HoneySlide => {
                        if let Some(block) = crate::minecraft_data::id_by_name("honey_block") {
                            particles.spawn_block_particles(block, p.position, 5);
                        }
                    }
                    MobParticleKind::BlockBreak => {
                        // `levelEvent(2001)` : état de bloc stocké dans `color`.
                        let state = p.color as u16;
                        let block = crate::world::block::block_of_state(state);
                        if crate::minecraft_data::block_name(block) != "air" {
                            let tint = match mob_particle_world.as_deref() {
                                Some(world) => super::gameplay::block_break_tint(
                                    world,
                                    block,
                                    p.position.x.floor() as i32,
                                    p.position.z.floor() as i32,
                                ),
                                None => [1.0, 1.0, 1.0],
                            };
                            particles.spawn_block_break_tinted(block, p.position, tint);
                        }
                    }
                }
            }
            for p in villager_particles {
                let kind = match p.kind {
                    crate::entity::villager::VillagerParticleKind::HappyVillager => {
                        ParticleKind::HappyVillager
                    }
                    crate::entity::villager::VillagerParticleKind::Heart => ParticleKind::Heart,
                    crate::entity::villager::VillagerParticleKind::AngryVillager => {
                        ParticleKind::AngryVillager
                    }
                };
                particles.spawn_with_velocity(kind, p.position, p.velocity);
            }
        }
        if let Some(renderer) = &mut self.renderer {
            use crate::render::particles::ParticleKind;
            let particles = renderer.particles_mut();
            let mut portal_rng = self.rng;
            for pos in mob_portals {
                // `EnderMan.aiStep` (EnderMan.java:218-223) : 2 particules
                // `PORTAL` par tick côté client, vitesse aléatoire ±1.
                for _ in 0..2 {
                    let v = Vector3::new(
                        (crate::entity::rand01(&mut portal_rng) - 0.5) * 2.0,
                        -crate::entity::rand01(&mut portal_rng),
                        (crate::entity::rand01(&mut portal_rng) - 0.5) * 2.0,
                    );
                    particles.spawn_with_velocity(ParticleKind::Portal, pos, v);
                }
            }
            self.rng = portal_rng;
        }
        // Laisses rompues pendant le tick (`distance > 10`) → item `lead`.
        self.spawn_pending_leash_drops();

        let mut rng = self.rng;
        // Morts → butin (`entity::drops`) : les bébés ne droppent rien.
        //
        // `LivingEntity.die` crédite le butin dès la mort, tandis que le
        // cadavre reste `DEATH_TICKS` ticks (`deathTime` 0→20, `tickDeath`)
        // pour l'animation. Le drapeau `death_loot_dropped` garantit un drop
        // unique ; le retrait n'a lieu qu'à `death_time >= 20`.
        let mut i = 0;
        // Positions des villageois tués par le joueur, pour les témoins
        // (`Villager.die` → `tellWitnessesThatIWasMurdered`). Traité après la
        // boucle pour éviter d'emprunter deux fois `self.mobs`.
        let mut murdered_villagers: Vec<Vector3<f32>> = Vec::new();
        // Enfants issus de la division des slimes/magma cubes retirés morts
        // (`Slime.remove`), ajoutés après la boucle (pas de mutation pendant
        // l'itération).
        let mut split_mobs: Vec<Mob> = Vec::new();
        while i < self.mobs.len() {
            let (dead, death_time, loot_dropped) = {
                let m = &self.mobs[i];
                (m.is_dead(), m.death_time, m.death_loot_dropped)
            };
            if dead && !loot_dropped {
                self.mobs[i].death_loot_dropped = true;
                // `LivingEntity.die` → `broadcastEntityEvent(60)` :
                // `makePoofParticles` (20 `POOF`) drainées au tick suivant.
                self.mobs[i].spawn_particle_event(
                    crate::entity::mob::MobParticleKind::Poof,
                    20,
                    0.0,
                );
                let (kind, mob_pos, exploded, boss_linked, had_leash) = {
                    let m = &self.mobs[i];
                    (
                        m.kind,
                        m.position,
                        m.kind == MobKind::Creeper
                            && m.ai.swell >= crate::entity::mob::CREEPER_MAX_SWELL,
                        m.boss_id.is_some(),
                        m.leash.is_some(),
                    )
                };
                // Copie du cadavre : le corps ci-dessous appelle des méthodes
                // `&mut self` tout en lisant ses champs.
                let mob = self.mobs[i].clone();
                let mob_loot = self.game_rules.get("doMobLoot") != 0;
                // `Mob.tickLeash` : un mob mort lâche sa laisse (`dropLeash`).
                if had_leash {
                    self.spawn_lead_drop(mob_pos, &mut rng);
                }
                // Son de mort (ou explosion du creeper, `entity.generic.explode`).
                if let Some(a) = &mut self.audio {
                    let ev = if exploded {
                        crate::audio::SoundEvent::Explosion
                    } else {
                        crate::audio::mob_event(kind.path(), crate::audio::MobSoundAction::Death)
                            .unwrap_or(crate::audio::SoundEvent::MobDeath)
                    };
                    a.play_at(ev, [mob_pos.x, mob_pos.y + 0.8, mob_pos.z]);
                }
                self.stat_mob_kill(mob.kind);
                // `ServerPlayer.awardKillScore` : `totalKillCount` (et
                // `teamkill.*` si la victime a une équipe colorée) pour le
                // joueur qui a porté le coup mortel. Un creeper qui explose
                // est retiré sans `die()` (aucun crédit, comme Vanilla).
                if !exploded && mob.hurt_by_player {
                    if let Ok(mut world) = self.world.lock() {
                        world
                            .scoreboard
                            .on_kill(&self.player_name, mob.kind.path(), false);
                    }
                }
                // `player_killed_entity` : kill_a_mob / kill_all_mobs / root…
                self.advancement_mob_killed(mob.kind.path());
                // XP de `Mob.getExperienceReward` : Vanilla `ExperienceOrb
                // .award(level, position, xp)` → orbes au sol, ramassées par
                // le joueur (`update_experience_orbs`). Bébés : 0
                // (`shouldDropExperience`) ; slime/magma cube : `size`.
                // Un désépawn (`Mob::check_despawn`) ne passe jamais ici : 0 XP.
                // Boss : l'XP vient de `BossEvent::Die` (évite un double crédit).
                // `Creeper.explodeCreeper` fait `discard()` sans passer par
                // `die()` : ni XP, ni butin, ni événement `ENTITY_DIE`.
                let xp = if boss_linked || exploded {
                    0
                } else {
                    xp_reward_for(&mob)
                };
                // `LivingEntity.die` émet `GameEvent.ENTITY_DIE` avant
                // `dropAllDeathLoot` : un catalyseur sculk dans le rayon 8
                // consomme l'XP (`skipDropExperience`) et le convertit en
                // curseurs de propagation ; les orbes ne tombent alors pas.
                let mut xp_consumed = false;
                let mut catalyst_bloom = None;
                if !exploded {
                    if let Ok(mut world) = self.world.lock() {
                        let entity = crate::world::game_event::GameEventEntity::living(
                            Some(mob.kind.path()),
                            false,
                            !mob.baby,
                            xp,
                        );
                        let outcome = crate::world::game_event::emit_detailed(
                            &mut world,
                            crate::world::game_event::GameEvent::EntityDie,
                            [
                                mob_pos.x as f64,
                                mob_pos.y as f64,
                                mob_pos.z as f64,
                            ],
                            crate::world::game_event::GameEventContext::default()
                                .with_entity(entity),
                        );
                        xp_consumed = outcome.experience_consumed;
                        catalyst_bloom = outcome.catalyst_bloom;
                    }
                }
                // `CatalystListener.tryAwardItSpreadsAdvancement` : la mort
                // d'un mob tué par le joueur près d'un catalyseur sculk qui a
                // fleuri déclenche `kill_mob_near_sculk_catalyst`.
                if mob.hurt_by_player && catalyst_bloom.is_some() {
                    let dimension = self
                        .world
                        .try_lock()
                        .ok()
                        .map(|w| w.dimension_key.as_str().to_string())
                        .unwrap_or_else(|| "minecraft:overworld".to_string());
                    let reference = self
                        .player
                        .as_ref()
                        .map(|p| (p.position.x as f64, p.position.y as f64, p.position.z as f64));
                    let victim = Self::advancement_mob_snapshot_full(&mob, reference, &dimension);
                    let attacker = crate::advancements::EntitySnapshotFull::new(
                        crate::advancements::EntitySnapshot {
                            kind: "player".to_string(),
                            location: Some(crate::advancements::LocationSnapshot {
                                x: reference.map_or(0.0, |r| r.0),
                                y: reference.map_or(0.0, |r| r.1),
                                z: reference.map_or(0.0, |r| r.2),
                                dimension: dimension.clone(),
                                ..crate::advancements::LocationSnapshot::default()
                            }),
                            reference,
                            ..crate::advancements::EntitySnapshot::default()
                        },
                    );
                    let damage_source = crate::advancements::DamageSourceSnapshot {
                        damage_type: Some("minecraft:player_attack".to_string()),
                        direct_entity: Some(Box::new(attacker.clone())),
                        source_entity: Some(Box::new(attacker)),
                    };
                    self.advancement_kill_mob_near_sculk_catalyst(
                        Some(victim),
                        Some(damage_source),
                    );
                }
                if xp > 0 && !xp_consumed && mob_loot {
                    crate::entity::xp_orb::spawn_xp_orbs(crate::entity::xp_orb::award(
                        xp,
                        mob.position,
                        &mut rng,
                    ));
                }
                // `LivingEntity.dropAllDeathLoot` : `doMobLoot` conditionne le
                // butin de table et `dropCustomDeathLoot` (équipement Java,
                // inventaire piglin, bannière funeste). L'XP est filtrée plus
                // haut, la laisse et Bad Omen restent indépendants.
                if mob_loot {
                    // Équipement Java (`Mob.dropCustomDeathLoot`,
                    // Mob.java:872-889). Seuls les mobs importés portent
                    // `ArmorItems`/`HandItems` dans leur NBT.
                    if let Some(uuid) = mob.java_uuid {
                        if let Some(raw) = self.java_entity_raw.get(&uuid).cloned() {
                            // Le moteur ne tue que par attaque/projectile : le
                            // coup est toujours « récent » (`recently_hit = true`).
                            for stack in
                                crate::world::java_entity::equipment_drops(&raw, &mut rng, true)
                            {
                                if let Some(entity) =
                                    item_from_java_stack(&stack, mob.position, &mut rng)
                                {
                                    if let Some(item_uuid) = entity.java_uuid {
                                        // La pile exacte (`tag`/`Damage`) est conservée
                                        // comme NBT d'origine pour l'export.
                                        self.java_entity_raw.insert(
                                            item_uuid,
                                            Tag::Compound(vec![(
                                                "Item".to_string(),
                                                stack,
                                            )]),
                                        );
                                    }
                                    self.items.push(entity);
                                }
                            }
                        }
                    }
                }
                // `Saddleable.dropEquipment` (`Pig.java:149-155`,
                // `Strider.java:379-385`, `AbstractHorse.dropEquipment`) : un
                // mob sellé lâche sa selle au sol (`doMobLoot`).
                if mob_loot && mob.is_saddled() {
                    if let (Some(item_id), Some(block_id)) = (
                        crate::minecraft_data::item_id_u16("saddle"),
                        crate::minecraft_data::id_by_name("saddle")
                            .or_else(|| Some(crate::app::gameplay::item_render_block("saddle"))),
                    ) {
                        let saddle = ItemEntity::spawn_item(
                            item_id,
                            block_id,
                            1,
                            mob.position.x.floor() as i32,
                            mob.position.y.floor() as i32,
                            mob.position.z.floor() as i32,
                            &mut rng,
                        );
                        self.items.push(saddle);
                    }
                }
                // `Piglin.dropCustomDeathLoot` (Piglin.java:108-120) :
                // l'inventaire de 8 slots et la main secondaire tombent au
                // sol uniquement avec `doMobLoot` (toujours vidé de l'état).
                for drop in self.mobs[i].take_piglin_death_drops() {
                    if !mob_loot || drop.count == 0 {
                        continue;
                    }
                    let name = crate::minecraft_data::item_name_by_id(drop.id as u32)
                        .unwrap_or("air");
                    let block_id = crate::app::gameplay::item_render_block(name);
                    let entity = ItemEntity::spawn_item(
                        drop.id,
                        block_id,
                        drop.count as u32,
                        mob.position.x.floor() as i32,
                        mob.position.y.floor() as i32,
                        mob.position.z.floor() as i32,
                        &mut rng,
                    );
                    self.items.push(entity);
                }
                // `Allay.dropEquipment` (Allay.java:330-338) : l'inventaire
                // collecté et la main principale tombent avec leurs métadonnées
                // (sauf malédiction de disparition) uniquement avec `doMobLoot`.
                for (stack, meta) in self.mobs[i].take_allay_death_drops() {
                    if !mob_loot || stack.is_empty() || stack.count == 0 {
                        continue;
                    }
                    let name = if stack.item {
                        crate::minecraft_data::item_name_by_id(stack.id as u32).unwrap_or("air")
                    } else {
                        crate::minecraft_data::block_name(stack.id)
                    };
                    let item_id = if stack.item {
                        stack.id
                    } else {
                        crate::minecraft_data::item_id_u16(name).unwrap_or(stack.id)
                    };
                    let block_id = if stack.item {
                        crate::app::gameplay::item_render_block(name)
                    } else {
                        stack.id
                    };
                    let mut entity = ItemEntity::spawn_item(
                        item_id,
                        block_id,
                        stack.count as u32,
                        mob.position.x.floor() as i32,
                        mob.position.y.floor() as i32,
                        mob.position.z.floor() as i32,
                        &mut rng,
                    );
                    entity.meta = meta;
                    self.items.push(entity);
                }
                // Bannière funeste du chef (`Raid.setLeader` /
                // `PatrollingMonster.finalizeSpawn`) : `setDropChance(HEAD, 2)`
                // ⇒ toujours lâchée à la mort si `doMobLoot` ; l'item est une
                // `WHITE_BANNER` portant `BlockEntityTag.Patterns` +
                // `HideFlags`. Bad Omen (`Raider.die`) ne dépend pas du butin.
                if mob.patrol_leader
                    && mob
                        .equipment
                        .head
                        .meta
                        .as_ref()
                        .is_some_and(crate::world::raid::is_ominous_banner_meta)
                {
                    if mob_loot {
                        if let (Some(item_id), Some(block_id)) = (
                            crate::minecraft_data::item_id_u16("white_banner"),
                            crate::minecraft_data::id_by_name("white_banner"),
                        ) {
                            let mut banner = ItemEntity::spawn_item(
                                item_id,
                                block_id,
                                1,
                                mob.position.x.floor() as i32,
                                mob.position.y.floor() as i32,
                                mob.position.z.floor() as i32,
                                &mut rng,
                            );
                            banner.meta = Some(ominous_banner_meta());
                            self.items.push(banner);
                        }
                    }
                    // `Raider.die` : un chef de patrouille tué par un joueur
                    // (hors raid) applique Bad Omen, en empilant l'amplificateur
                    // existant puis en le consommant (`removeEffectNoUpdate`).
                    if !mob.raid && mob.hurt_by_player {
                        self.apply_bad_omen_from_captain();
                    }
                }
                // `LivingEntity.dropAllDeathLoot` (l.1337-1343) :
                // `EnchantmentHelper.getMobLooting(killer)` lit l'item tenu en
                // main par le joueur qui a porté le coup mortel. Le moteur
                // crédite le joueur via `Mob::hurt_by_player` (mêlée et
                // projectiles du joueur).
                let looting = if mob.hurt_by_player {
                    self.inventory.held_enchant_level("looting").max(0)
                } else {
                    0
                };
                if !mob.baby && !boss_linked && !exploded && mob_loot {
                    // Contexte de mort (`dropFromLootTable` / `dropAllDeathLoot`) :
                    // tueur identifié, source de dégâts, arme tenue, état de la
                    // victime (taille de slime, laine/tonte, brûlure).
                    let killer = match (mob.last_attacker_kind, mob.last_attacker_charged_creeper) {
                        (Some(MobKind::Frog), _) => Some(drops::DeathKiller::Frog(
                            mob.last_frog_variant.unwrap_or_default(),
                        )),
                        (Some(MobKind::Creeper), true) => {
                            Some(drops::DeathKiller::ChargedCreeper)
                        }
                        (Some(kind), _) => Some(drops::DeathKiller::Mob(kind)),
                        (None, _) if mob.hurt_by_player => {
                            Some(drops::DeathKiller::Player)
                        }
                        (None, _) => None,
                    };
                    let held = self.inventory.selected_stack();
                    let weapon = if held.is_empty() {
                        None
                    } else {
                        crate::minecraft_data::item_name_by_id(held.id as u32)
                    };
                    let death_ctx = drops::MobDeathContext {
                        killed_by_player: mob.hurt_by_player,
                        killer,
                        damage: drops::DamageSourceInfo {
                            is_lightning: mob.last_damage_kind
                                == crate::entity::mob::DamageKind::Lightning,
                            is_fire: mob.is_on_fire(),
                            ..Default::default()
                        },
                        weapon,
                        slime_size: mob.size,
                        sheep_color: mob.variants.sheep_color.unwrap_or_default(),
                        sheep_sheared: mob.variants.sheep_sheared.unwrap_or(false),
                        on_fire: mob.is_on_fire(),
                        // Compteur `Creeper.droppedSkulls` : le contexte de
                        // mort ne référence pas l'instance du creeper tueur
                        // (`last_attacker_charged_creeper` est un booléen) ;
                        // le compteur `CreeperSkullDrops` est porté par le
                        // contexte (`Cell`), ici sans partage inter-morts.
                        charged_creeper_skulls: None,
                        shared_creeper_skulls: mob.last_attacker_creeper_skulls.as_deref(),
                    };
                    for d in drops::roll_mob_drops_with_context(
                        mob.kind,
                        looting,
                        &death_ctx,
                        &mut rng,
                    ) {
                        let mut entity = crate::entity::ItemEntity::spawn_item(
                            d.item_id,
                            d.block_id,
                            d.count,
                            mob.position.x.floor() as i32,
                            mob.position.y.floor() as i32,
                            mob.position.z.floor() as i32,
                            &mut rng,
                        );
                        // `SetPotionFunction` (`set_potion` du Stray) :
                        // `ItemMeta.potion` porte l'effet de la flèche trempée.
                        if let Some(potion) = d.potion {
                            let mut meta = crate::minecraft_data::ItemMeta::new();
                            meta.potion = Some(potion.to_string());
                            entity.meta = Some(meta);
                        }
                        self.items.push(entity);
                    }
                }
                // Raids : relaie la mort au raid le plus proche (le mob a pu
                // s'éloigner du chunk du centre, donc on ne filtre pas par
                // `on_*_at(pos)` seul).
                if is_raid_illager(kind) {
                    self.relay_raid_illager_death(mob_pos, mob.hurt_by_player);
                } else if kind == MobKind::Villager {
                    if mob.hurt_by_player {
                        murdered_villagers.push(mob_pos);
                    }
                    self.relay_raid_villager_death(mob_pos);
                }
            }
            // `LivingEntity.tickDeath` : retrait seulement après 20 ticks
            // (`death_time` déjà incrémenté par `tick_ctx` pour les mobs
            // ordinaires ; un creeper qui explose passe directement à 20).
            if dead && death_time >= crate::entity::mob::DEATH_TICKS {
                // `Slime.remove` (Slime.java:156-183) : à la mort d'un slime
                // ou magma cube de taille > 1, crée 2..=4 enfants de taille
                // `size / 2` (même type), décalés de `size / 4`, à y + 0,5,
                // yaw aléatoire, PV pleins (`setSize(j, true)`).
                let split = {
                    let m = &self.mobs[i];
                    if m.is_slime() && m.size > 1 {
                        Some((m.kind, m.size, m.position))
                    } else {
                        None
                    }
                };
                if let Some((kind, size, pos)) = split {
                    let f = size as f32 / 4.0;
                    let child_size = size / 2;
                    let count = 2 + crate::entity::rand_int(&mut rng, 3) as usize;
                    for l in 0..count {
                        let f1 = ((l % 2) as f32 - 0.5) * f;
                        let f2 = ((l / 2) as f32 - 0.5) * f;
                        let mut child = Mob::new(
                            kind,
                            Vector3::new(pos.x + f1, pos.y + 0.5, pos.z + f2),
                            &mut rng,
                        );
                        child.set_slime_size(child_size, true);
                        let yaw = crate::entity::rand01(&mut rng) * 360.0;
                        child.yaw = yaw;
                        child.prev_yaw = yaw;
                        child.head_yaw = yaw;
                        child.prev_head_yaw = yaw;
                        split_mobs.push(child);
                    }
                }
                self.mobs.swap_remove(i);
                continue;
            }
            i += 1;
        }
        self.mobs.extend(split_mobs);

        // Potins de meurtre : chaque villageois témoin (≤ 16 blocs) ajoute
        // `MAJOR_NEGATIVE 25` envers le joueur tueur
        // (`Villager.tellWitnessesThatIWasMurdered`).
        if !murdered_villagers.is_empty() {
            let killer = self
                .java_player_source
                .as_ref()
                .and_then(|p| p.uuid)
                .unwrap_or(villager::LOCAL_PLAYER_UUID);
            let radius_sqr = villager::GOSSIP_WITNESS_RADIUS * villager::GOSSIP_WITNESS_RADIUS;
            for murder_pos in &murdered_villagers {
                for witness in self.mobs.iter_mut() {
                    if witness.is_dead() {
                        continue;
                    }
                    let Some(state) = witness.villager.as_mut() else {
                        continue;
                    };
                    let delta = witness.position - *murder_pos;
                    if delta.x * delta.x + delta.z * delta.z <= radius_sqr
                        && delta.y.abs() <= villager::GOSSIP_WITNESS_RADIUS
                    {
                        state.on_reputation_event(villager::ReputationEvent::VillagerKilled, killer);
                    }
                }
            }
        }

        // Partage de potins entre villageois proches (`Villager.gossip` :
        // `TradeWithVillager`/socialisation). Le cooldown de 1200 ticks est
        // porté par chaque état ; la passe est échantillonnée à 1 Hz.
        if self.world_time.rem_euclid(20) == 0 {
            self.share_villager_gossip();
            // `Villager.gossip` → `spawnGolemIfNeeded` (Villager.java:790-822).
            self.tick_village_golems();
        }

        // Reproduction (P5c) : les couples d'adultes en love assez proches
        // donnent un bébé (cooldown 60 s pour les parents).
        let babies_before = self.mobs.iter().filter(|m| m.baby).count();
        let mob_len_before = self.mobs.len();
        {
            // `Rabbit.getBreedOffspring` tire la variante du biome au bloc du
            // parent initiateur (`getRandomRabbitVariant(level, blockPosition())`).
            // Verrou monde non bloquant : en cas de contention, repli biome
            // ordinaire (pas de neige/désert).
            let world_arc = self.world.clone();
            let world_guard = world_arc.try_lock().ok();
            let mut biome_at = |pos: Vector3<f32>| -> &'static str {
                world_guard
                    .as_ref()
                    .and_then(|w| {
                        w.biome_id_at(
                            pos.x.floor() as i32,
                            pos.y.floor() as i32,
                            pos.z.floor() as i32,
                        )
                    })
                    .map(crate::world::gen::biome_key)
                    .unwrap_or("")
            };
            breeding::resolve_breeding_with_biomes(&mut self.mobs, &mut rng, &mut biome_at);
        }
        let babies_after = self.mobs.iter().filter(|m| m.baby).count();
        for _ in babies_before..babies_after {
            self.stat_animal_bred();
        }
        self.inherit_new_horse_foals(mob_len_before);

        let player_pos = Vector3::new(player.position.x, player.position.y, player.position.z);

        self.mob_spawn_cooldown -= 1;
        if spawning && self.mob_spawn_cooldown <= 0 {
            self.mob_spawn_cooldown = spawn::SPAWN_INTERVAL_TICKS;
            let daytime = self.world_time.rem_euclid(24000) < 12000;
            let spawned_before = self.mobs.len();
            // `Level.skyDarken` (server) + `getThunderLevel(1.0)` : la lumière de
            // spawn réelle lit la lightmap du monde et ces deux valeurs.
            let thunder_level = self.weather_levels.get_thunder_level(1.0);
            let env = spawn::SpawnEnv {
                difficulty: self.worlds.difficulty.min(3) as u8,
                sky_darken,
                thunder_level,
                day_time: self.world_time,
            };
            if let Ok(world) = self.world.lock() {
                // `isRightDistanceToPlayerAndSpawnPoint` : le point de spawn du
                // monde (`self.spawn_pos`) exclut 24 blocs ; un joueur unique
                // donne 289 chunks spawnables (`FixedPlayerDistanceChunkTracker(8)`).
                let options = spawn::SpawnOptions {
                    spawnable_chunk_count: spawn::NATURAL_SPAWN_CHUNK_COUNT,
                    spawn_origin: Some([
                        self.spawn_pos.x as f64,
                        self.spawn_pos.y as f64,
                        self.spawn_pos.z as f64,
                    ]),
                };
                spawn::spawn_tick_with_options(
                    &mut self.mobs,
                    &world,
                    player_pos,
                    env,
                    &mut rng,
                    options,
                );
            }
            // `PatrollingMonster.finalizeSpawn` : hors PATROL/EVENT/STRUCTURE,
            // 6 % des pillagers/vindicators naturellement apparus sont chefs.
            for mob in &mut self.mobs[spawned_before..] {
                if mob.can_be_patrol_leader()
                    && crate::entity::rand01(&mut rng) < 0.06
                {
                    equip_ominous_banner(mob);
                }
            }
        }
        self.rng = rng;

        // M3 v3 — nouveaux mobs dans un monde Java : `/summon`, reproduction et
        // œufs créent des mobs natifs sans UUID Java ; on leur en attribue un et
        // un template NBT pour qu'ils soient exportés (`new_mob_nbt`).
        self.assign_java_uuids_to_new_mobs();

        // `Creeper.explodeCreeper` → `Level.explode(..., ExplosionInteraction.MOB)` :
        // explosion Vanilla complète (blocs si `mobGriefing`, butin, dégâts et
        // recul des entités publiées) + nuage persistant si le creeper portait
        // des effets (`spawnLingeringCloud`). Les files `explosion::take_*`
        // sont drainées par la boucle de tick (`app::frame`) ; les index des
        // cibles publiées restent valides jusqu'alors (`self.mobs` n'est plus
        // compacté avant le retour de `update_mobs`).
        if !creeper_explosions.is_empty() {
            use crate::world::block_entity::explosion::{DamageTarget, ExplosionTarget};
            let mut targets =
                Vec::with_capacity(self.mobs.len() + self.items.len() + 1);
            for (i, m) in self.mobs.iter().enumerate() {
                let aabb = m.aabb();
                targets.push(ExplosionTarget {
                    target: DamageTarget::Mob(i),
                    position: [m.position.x, m.position.y, m.position.z],
                    eye_height: m.eye_position().y - m.position.y,
                    aabb_min: [aabb.min.x, aabb.min.y, aabb.min.z],
                    aabb_max: [aabb.max.x, aabb.max.y, aabb.max.z],
                });
            }
            for (i, it) in self.items.iter().enumerate() {
                let aabb = it.aabb();
                targets.push(ExplosionTarget {
                    target: DamageTarget::Item(i),
                    position: [it.position.x, it.position.y, it.position.z],
                    eye_height: crate::entity::ITEM_HEIGHT * 0.85,
                    aabb_min: [aabb.min.x, aabb.min.y, aabb.min.z],
                    aabb_max: [aabb.max.x, aabb.max.y, aabb.max.z],
                });
            }
            if let Some(p) = &self.player {
                let aabb = p.aabb();
                targets.push(ExplosionTarget {
                    target: DamageTarget::Player,
                    position: [p.position.x, p.position.y, p.position.z],
                    eye_height: p.eye_position().y - p.position.y,
                    aabb_min: [aabb.min.x, aabb.min.y, aabb.min.z],
                    aabb_max: [aabb.max.x, aabb.max.y, aabb.max.z],
                });
            }
            crate::world::block_entity::explosion::set_targets(targets);
            let mob_griefing = self.game_rules.get("mobGriefing") != 0;
            let mob_decay = self.game_rules.get("mobExplosionDropDecay") != 0;
            let mut cloud_rng = self.rng;
            if let Ok(mut world) = self.world.lock() {
                for (request, effects, powered) in creeper_explosions {
                    let center = [
                        request.position.x as f64,
                        request.position.y as f64,
                        request.position.z as f64,
                    ];
                    let source = Some(crate::world::block_entity::tnt::TntOwner::Mob(
                        MobKind::Creeper,
                    ));
                    let creeper_skulls = if powered {
                        Some(std::sync::Arc::new(
                            crate::entity::drops::SharedCreeperSkulls::new(),
                        ))
                    } else {
                        None
                    };
                    crate::world::block_entity::explosion::explode_creeper(
                        &mut world,
                        center,
                        request.radius,
                        mob_griefing,
                        mob_decay,
                        source,
                        creeper_skulls,
                    );
                    if !effects.is_empty() {
                        // `Creeper.spawnLingeringCloud` (Creeper.java:236-252).
                        let seed = crate::entity::rand_int(&mut cloud_rng, u32::MAX - 1) + 1;
                        let mut cloud =
                            crate::entity::boss::AreaEffectCloud::new(request.position, seed);
                        cloud.set_radius(2.5);
                        cloud.set_radius_on_use(-0.5);
                        cloud.set_wait_time(10);
                        cloud.set_duration(cloud.duration() / 2);
                        cloud.set_radius_per_tick(
                            -cloud.radius() / cloud.duration().max(1) as f32,
                        );
                        for effect in effects {
                            let id = effect.id.as_str();
                            let short = id.strip_prefix("minecraft:").unwrap_or(id);
                            let color = crate::minecraft_data::mob_effect_id(short)
                                .map(crate::minecraft_data::mob_effect_color)
                                .unwrap_or(0);
                            let instant = crate::minecraft_data::mob_effect_id(short)
                                .map(crate::minecraft_data::mob_effect_is_instant)
                                .unwrap_or(false);
                            cloud.add_effect(crate::entity::boss::CloudEffect {
                                id: effect.id.clone(),
                                amplifier: effect.amplifier,
                                duration: effect.duration,
                                ambient: effect.ambient,
                                visible: effect.show_particles,
                                instant,
                                color,
                            });
                        }
                        crate::entity::boss::push_area_effect_cloud(cloud);
                    }
                }
            }
            self.rng = cloud_rng;
        }

        // Le spectateur traverse les mobs : aucune répulsion mutuelle.
        if self.game_mode.has_collision() {
            self.push_player_out_of_mobs();
        }
        // `LivingEntity.hurt` : un coup de mêlée dans le cône avant est
        // entièrement annulé par le bouclier (durabilité + son + désactivation
        // à la hache). Les dégâts environnementaux du même tick (éclair)
        // restent appliqués.
        if melee_damage > 0.0 && !invulnerable {
            melee_landed = true;
            if let Some(source) = melee_source {
                if self.try_block_damage(melee_damage, source, false, melee_axe) {
                    damage = (damage - melee_damage).max(0.0);
                    melee_landed = false;
                    player_knockback = None;
                    // `LivingEntity.blockedByShield` :
                    // `attacker.knockback(0.5, attacker.x − player.x,
                    // attacker.z − player.z)`.
                    if let Some(pl) = self.player {
                        let mut best: Option<(usize, f32)> = None;
                        for (i, mob) in self.mobs.iter().enumerate() {
                            let d = (mob.position.x - source[0]).powi(2)
                                + (mob.position.z - source[2]).powi(2);
                            if d <= 4.0 && best.map_or(true, |(_, bd)| d < bd) {
                                best = Some((i, d));
                            }
                        }
                        if let Some((i, _)) = best {
                            let mob = &mut self.mobs[i];
                            if mob.kind == MobKind::Ravager {
                                // `Ravager.blockedByShield` (Ravager.java:200-214).
                                match mob.ravager_blocked_by_shield(Vector3::new(
                                    pl.position.x,
                                    pl.position.y,
                                    pl.position.z,
                                )) {
                                    crate::entity::mob::RavagerBlocked::Stunned => {
                                        if let Some(a) = &mut self.audio {
                                            a.play_named(
                                                "entity.ravager.stunned",
                                                crate::audio::SoundCategory::Hostile,
                                                [mob.position.x, mob.position.y + 1.2, mob.position.z],
                                                1.0,
                                                1.0,
                                            );
                                        }
                                    }
                                    crate::entity::mob::RavagerBlocked::Knockback(push) => {
                                        if let Some(pl) = self.player.as_mut() {
                                            pl.velocity += push;
                                        }
                                    }
                                    crate::entity::mob::RavagerBlocked::None => {}
                                }
                            } else {
                                let resistance = mob.knockback_resistance();
                                mob.velocity = projectile::knockback_velocity_with_resistance(
                                    mob.velocity,
                                    mob.on_ground,
                                    0.5,
                                    resistance,
                                    mob.position.x - pl.position.x,
                                    mob.position.z - pl.position.z,
                                );
                            }
                        }
                    }
                }
            }
        }
        // `Mob.doHurtTarget` → `doEnchantDamageEffects(this, player)` : les
        // Épines de l'armure du joueur blessent l'attaquant après un coup de
        // mêlée non bloqué. La douleur effective est appliquée par
        // `app/frame.rs` (`PlayerHealth::apply_damage`) : on ne déclenche que si
        // le joueur peut encaisser (pas d'invulnérabilité en cours, vivant).
        if melee_landed
            && damage > 0.0
            && self.player_health.invulnerable <= 0
            && !self.player_health.is_dead()
        {
            if let Some(uid) = player_hurt_by_uid {
                self.player_thorns_retaliate(uid);
            }
        }
        if damage > 0.0 && !invulnerable {
            self.pending_mob_damage_source = Some(last_damage_source.unwrap_or_else(|| {
                crate::entity::damage_source::DamageSource::new(
                    crate::entity::damage_source::DamageCause::Mob,
                )
            }));
            self.stat_damage_taken(damage);
            // Recul du joueur (même helper que les projectiles) : une seule
            // impulsion par tick, la dernière attaque gagne.
            if let Some(kb) = player_knockback {
                if let Some(pl) = self.player.as_mut() {
                    pl.velocity = kb;
                }
            }
            // `Player.getHurtSound` est émis de façon centralisée par
            // `app/frame.rs` (`play_player_hurt_sound`) selon la source
            // réellement enregistrée (`pending_mob_damage_source`).
            Some(damage)
        } else {
            None
        }
    }

    /// Un tick (20 Hz) pour chaque projectile du registre (`entity::projectile` :
    /// flèches du joueur et des squelettes, œufs, boules de neige) :
    ///   1. physique + impacts (`Projectile::tick`) — mobs (`hurt` + recul) et
    ///      joueur (dégâts + recul, filtrés en créatif/spectateur comme
    ///      `update_mobs`) ;
    ///   2. ponte des œufs (`ThrownEgg.onHit` : 1/8 de poussin, 1/32 ×4) ;
    ///   3. ramassage des flèches plantées (`AbstractArrow.playerTouch`,
    ///      1 flèche, `Inventory.add`) ;
    ///   4. désépawn hors portée (128 blocs, chunks déchargés).
    ///
    /// Appelé dans la boucle à tick fixe (`app/frame.rs`) **avant**
    /// `update_mobs` : une flèche qui tue un mob laisse butin et statistiques au
    /// même tick (traitement des morts dans `update_mobs`).
    pub fn update_projectiles(&mut self) {
        let Some(player) = self.player else {
            projectile::clear_projectiles();
            return;
        };
        let targetable = self.game_mode.targetable();
        let invulnerable = self.game_mode.is_invulnerable();
        let can_pick_up = self.game_mode.can_pick_up_items();
        let creative_like = self.game_mode.is_creative_like();
        let player_pos = Vector3::new(player.position.x, player.position.y, player.position.z);
        // AABB joueur gonflée (1.0, 0.5, 1.0) — `Player.touch`
        // (Player.java:501-518), même volume que le ramassage des items.
        let pickup_box = {
            let b = player.aabb();
            crate::physics::Aabb {
                min: Point3::new(b.min.x - 1.0, b.min.y - 0.5, b.min.z - 1.0),
                max: Point3::new(b.max.x + 1.0, b.max.y + 0.5, b.max.z + 1.0),
            }
        };

        let mut list = projectile::take_projectiles();
        let mut mobs = std::mem::take(&mut self.mobs);
        let mut applied_damage = 0.0f32;
        let mut hatched: Vec<Vector3<f32>> = Vec::new();
        // Impacts des œufs/boules de neige (`handleEntityEvent(3)` : éclats
        // `ITEM` à la position d'impact).
        let mut egg_hits: Vec<Vector3<f32>> = Vec::new();
        let mut snowball_hits: Vec<Vector3<f32>> = Vec::new();
        // Impacts de flèches du tick (`item.crossbow.hit` si arbalète,
        // `entity.arrow.hit` sinon) : (position, tirée par arbalète, pitch).
        let mut arrow_hits: Vec<([f32; 3], bool, f32)> = Vec::new();
        // Impacts des projectiles (`GameEvent.PROJECTILE_LAND`, fréquence 2) :
        // la distinction bloc/entité de `Projectile.onHitBlock/onHitEntity`
        // n'est pas exposée par `TickOutcome::Hit` — écart documenté.
        let mut projected_landings: Vec<[f64; 3]> = Vec::new();
        // Projectiles bloqués par le bouclier : (dégâts, position source) à
        // résoudre après la boucle (durabilité + son), une fois l'emprunt des
        // champs de `self` refermé.
        let mut shield_blocks: Vec<(f32, [f32; 3])> = Vec::new();
        // Feux d'artifice : sons de lancement, traînées `FIREWORK`, explosions
        // (`FireworkRocketEntity.tick` / `handleEntityEvent(17)`).
        let mut firework_launches: Vec<[f32; 3]> = Vec::new();
        let mut firework_trails: Vec<[f32; 3]> = Vec::new();
        let mut firework_explosions: Vec<projectile::FireworkExplosionEvent> = Vec::new();
        // Impacts de potions (effets joueur, extinction des feux, particules).
        let mut potion_impacts: Vec<projectile::PotionImpact> = Vec::new();
        // Effets des flèches trempées/spectrales sur le joueur.
        let mut arrow_effect_impacts: Vec<projectile::ArrowHitEffects> = Vec::new();
        // Impacts de perles de l'Ender et de bouteilles d'expérience.
        let mut pearl_hits: Vec<Vector3<f32>> = Vec::new();
        let mut bottle_hits: Vec<Vector3<f32>> = Vec::new();
        // Fins de vie d'yeux de l'Ender (son, butin 4/5, particules 2003).
        let mut eye_deaths: Vec<projectile::EyeOfEnderDeath> = Vec::new();
        // Boules de feu : explosions (`LargeFireball`) et blocs enflammés
        // (`SmallFireball`), traités hors du verrou de lecture du monde.
        let mut fireball_explosions: Vec<projectile::FireballExplosionEvent> = Vec::new();
        let mut fireball_block_fires: Vec<((i32, i32, i32), (i32, i32, i32))> = Vec::new();
        // Sons différés des projectiles (crocs d'Evoker).
        let mut projectile_sounds: Vec<(&'static str, [f32; 3])> = Vec::new();
        // Particules de projectiles (`SPIT`, `CRIT`, `BUBBLE`, `END_ROD`,
        // `EXPLOSION`) drainées après le verrou du monde.
        let mut projectile_particles: Vec<projectile::ProjectileParticle> = Vec::new();
        // Impacts bloc des projectiles (`Projectile.onHitBlock`) à traiter
        // hors verrou en lecture : `TntBlock.onProjectileHit` et
        // `CampfireBlock.onProjectileHit` (`(impact, tireur joueur, owner TNT)`).
        let mut block_impacts: Vec<(
            projectile::ProjectileBlockHit,
            bool,
            Option<crate::world::block_entity::tnt::TntOwner>,
        )> = Vec::new();
        // Tireurs mobs des flèches/tridents qui viennent de blesser le joueur :
        // les Épines du joueur ripostent contre eux après la boucle (le
        // registre des mobs est emprunté par `p.tick`).
        let mut pending_player_thorns_targets: Vec<u64> = Vec::new();
        // `ShulkerBullet.destroy()` : `GameEvent.ENTITY_DAMAGE` à émettre une
        // fois le verrou monde relâché.
        let mut entity_damage_events: Vec<[f64; 3]> = Vec::new();
        // `KILLED_BY_CROSSBOW` : instantanés des victimes tuées par une flèche
        // d'arbalète du joueur, résolus après le verrou monde (les fonctions
        // de récompense d'advancement peuvent relire le monde).
        let mut crossbow_kill_events: Vec<Vec<crate::advancements::EntitySnapshotFull>> =
            Vec::new();

        let world_arc = self.world.clone();
        let mut world_dimension = String::from("minecraft:overworld");
        if let Ok(world) = world_arc.lock() {
            world_dimension = world.dimension_key.as_str().to_string();
            let player_target = if targetable { Some(&player) } else { None };
            let health = &mut self.player_health;
            let player_mut = &mut self.player;
            let inventory = &mut self.inventory;
            let player_knockback_resistance = inventory.armor_knockback_resistance();
            let rng = &mut self.rng;
            let mut kept = Vec::with_capacity(list.len());
            for mut p in list.drain(..) {
                // Désépawn hors portée : un projectile à plus de 128 blocs du
                // joueur est retiré **avant** le test de chunk chargé (sinon
                // un projectile laissé dans un chunk déchargé resterait
                // éternellement dans la liste).
                let d2 = (p.position - player_pos).magnitude2();
                if d2
                    > projectile::PROJECTILE_DESPAWN_DISTANCE
                        * projectile::PROJECTILE_DESPAWN_DISTANCE
                {
                    continue;
                }
                // `EntityTickList` : un projectile d'un chunk déchargé ne tick
                // pas (il tomberait à travers le vide). Les fusées attachées au
                // joueur suivent le joueur et restent tickées. Un monde sans
                // aucun chunk chargé (tests headless, démarrage) laisse ticker
                // comme avant : seul un chunk réellement déchargé gèle.
                let cx = (p.position.x.floor() as i32).div_euclid(16);
                let cz = (p.position.z.floor() as i32).div_euclid(16);
                let attached = p.kind == ProjectileKind::FireworkRocket
                    && p.attached_to_player;
                if !attached
                    && !world.chunks.is_empty()
                    && world.get_chunk(cx, cz).is_none()
                {
                    kept.push(p);
                    continue;
                }
                // `DamageSource.getSourcePosition` du projectile au moment de
                // l'impact (`isDamageSourceBlocked`, l.1245-1264).
                let source = [p.position.x, p.position.y, p.position.z];
                let view = player.camera.forward_vector();
                let blocked_by_shield = p.kind != ProjectileKind::EvokerFangs
                    && health.is_damage_source_blocked(
                        source,
                        [player.position.x, player.position.y, player.position.z],
                        [view.x, view.y, view.z],
                        false,
                    );
                let projectile_source = projectile_damage_source(&p, &self.player_name);
                // `AbstractArrow.onHitEntity` / `ThrownTrident.onHitEntity` :
                // `doPostHurtEffects(joueur, tireur)` ne concerne que flèches
                // et tridents (les lancés/potions n'ont pas cet appel).
                let owner_mob_uid =
                    p.owner_index.and_then(|oi| mobs.get(oi).map(|m| m.uid));
                // `doEnchantDamageEffects` (Épines du joueur) est appelé sur
                // un impact direct de flèche/trident, ainsi que par
                // `SmallFireball`/`LargeFireball`, `ShulkerBullet` et
                // `WitherSkull` (jamais par les explosions ni les potions).
                let thorns_projectile_on_player = p.owner
                    == projectile::ProjectileOwner::Mob
                    && matches!(
                        p.kind,
                        ProjectileKind::Arrow
                            | ProjectileKind::SpectralArrow
                            | ProjectileKind::Trident
                            | ProjectileKind::Fireball
                            | ProjectileKind::SmallFireball
                            | ProjectileKind::ShulkerBullet
                            | ProjectileKind::WitherSkull
                            | ProjectileKind::WitherSkullDangerous
                    );
                // `AbstractArrow.onHitEntity` (l. 334-337) : une flèche ou
                // flèche spectrale sans PierceLevel touche le joueur →
                // `setArrowCount(+1)` si `hurt` réussit (`ArrowLayer`).
                let sticks_in_player = p.kind != ProjectileKind::Trident
                    && p.kind.is_arrow()
                    && p.pierce_level <= 0;
                let outcome = if p.kind == ProjectileKind::FireworkRocket && p.attached_to_player {
                    match player_mut.as_mut() {
                        Some(pl) => p.tick_attached(pl),
                        None => TickOutcome::None,
                    }
                } else {
                    let hit_source = projectile_source.clone();
                    p.tick(&world, player_target, &mut mobs, &mut |dmg, kb, on_fire| {
                        if invulnerable {
                            return false; // `isInvulnerableTo` (créatif/spectateur)
                        }
                        if dmg > 0.0 && blocked_by_shield {
                            // `LivingEntity.hurt` renvoie faux quand le
                            // bouclier annule tous les dégâts (`flag2 = !flag
                            // || pAmount > 0` avec `pAmount` mis à 0) :
                            // `AbstractArrow.onHitEntity` prend alors la
                            // branche rebond (`×-0.1`), ne joue pas d'effet
                            // de potion/spectral, n'embrase pas et ne retire
                            // pas la flèche. La durabilité et le son du
                            // bouclier sont traités après la boucle.
                            shield_blocks.push((dmg, source));
                            return false;
                        }
                        // `LivingEntity.hurt` (LivingEntity.java:1038-1182) : à
                        // 0 dégât (lancés) `hurt` réussit quand même si la fenêtre
                        // d'invulnérabilité est écoulée.
                        let applied = if dmg > 0.0 {
                            // `DamageTypes.ARROW` : famille Projectile (EPF
                            // Protection + Projectile), exhaustion 0,1.
                            health.apply_damage_typed(
                                dmg,
                                crate::entity::enchant_effects::DamageType::Projectile,
                                0.1,
                            )
                        } else {
                            health.invulnerable <= 0
                        };
                        if applied {
                            applied_damage += dmg;
                            if thorns_projectile_on_player {
                                if let Some(uid) = owner_mob_uid {
                                    pending_player_thorns_targets.push(uid);
                                }
                            }
                            if sticks_in_player {
                                health.arrow_count += 1;
                            }
                            if dmg > 0.0 {
                                health.record_damage_source(hit_source.clone());
                            }
                            // `AbstractArrow.onHitEntity` : flèche Flamme →
                            // `entity.setSecondsOnFire(5)`.
                            if on_fire && dmg > 0.0 {
                                health.set_seconds_on_fire(5);
                            }
                            // Recul du joueur (`LivingEntity.knockback`).
                            if let Some(pl) = player_mut.as_mut() {
                                pl.velocity = projectile::knockback_velocity_with_resistance(
                                    pl.velocity,
                                    pl.on_ground,
                                    0.4,
                                    player_knockback_resistance,
                                    kb.x,
                                    kb.z,
                                );
                            }
                        }
                        applied
                    })
                };
                // `KILLED_BY_CROSSBOW` (AbstractArrow.onHitEntity) : les
                // index désignent la slice `mobs` empruntée par `p.tick` ;
                // l'instantané est pris tant que le cadavre y figure.
                let kill_lists = p.take_crossbow_kill_events();
                if !kill_lists.is_empty() {
                    let reference = Some((
                        player.position.x as f64,
                        player.position.y as f64,
                        player.position.z as f64,
                    ));
                    for indices in kill_lists {
                        let victims: Vec<_> = indices
                            .iter()
                            .filter_map(|&idx| mobs.get(idx))
                            .map(|mob| {
                                Self::advancement_mob_snapshot_full(
                                    mob,
                                    reference,
                                    &world_dimension,
                                )
                            })
                            .collect();
                        if !victims.is_empty() {
                            crossbow_kill_events.push(victims);
                        }
                    }
                }
                if p.take_shulker_destroyed() {
                    entity_damage_events.push([
                        p.position.x as f64,
                        p.position.y as f64,
                        p.position.z as f64,
                    ]);
                }
                projectile_particles.extend(p.take_particles());
                if let Some(impact) = p.take_potion_impact() {
                    potion_impacts.push(impact);
                }
                if let Some(hit) = p.take_block_hit() {
                    use crate::entity::mob::projectile::ProjectileOwner;
                    use crate::world::block_entity::tnt::TntOwner;
                    let owner = match p.owner {
                        ProjectileOwner::Player => Some(TntOwner::Player),
                        ProjectileOwner::Mob => p.owner_kind.map(TntOwner::Mob),
                    };
                    block_impacts.push((hit, p.owner == ProjectileOwner::Player, owner));
                }
                if let Some(impact) = p.take_player_arrow_effects() {
                    arrow_effect_impacts.push(impact);
                }
                if let Some(pos) = p.take_ender_pearl_hit() {
                    pearl_hits.push(pos);
                }
                if let Some(pos) = p.take_experience_bottle_hit() {
                    bottle_hits.push(pos);
                }
                if let Some(death) = p.take_eye_death() {
                    eye_deaths.push(death);
                }
                if let Some(ev) = p.take_fireball_explosion() {
                    fireball_explosions.push(ev);
                }
                if let Some(fire) = p.take_fireball_block_fire() {
                    fireball_block_fires.push(fire);
                }
                if let Some(name) = p.take_pending_sound() {
                    projectile_sounds.push((
                        name,
                        [p.position.x, p.position.y + 0.5, p.position.z],
                    ));
                }
                if p.kind == ProjectileKind::FireworkRocket {
                    if p.take_launch_sound() {
                        firework_launches.push([p.position.x, p.position.y, p.position.z]);
                    }
                    if !p.is_removed() {
                        firework_trails.push([p.position.x, p.position.y, p.position.z]);
                    }
                    if let Some(ev) = p.take_firework_explosion() {
                        firework_explosions.push(ev);
                    }
                }
                if outcome == TickOutcome::Hit && p.kind.is_arrow() {
                    // `AbstractArrow.onHitEntity`/`onHitBlock` : pitch
                    // aléatoire `1.2 / (rand × 0.2 + 0.9)`. Flux visuel
                    // déterministe dérivé de l'impact pour ne pas consommer
                    // le PRNG de jeu (identique aux particules client).
                    let mut pitch_rng = p.position.x.to_bits()
                        ^ p.position.y.to_bits().rotate_left(7)
                        ^ p.position.z.to_bits().rotate_left(13)
                        ^ (p.life as u32).rotate_left(19);
                    if pitch_rng == 0 {
                        pitch_rng = 1;
                    }
                    let pitch = projectile::arrow_impact_pitch(&mut pitch_rng);
                    arrow_hits.push((
                        [p.position.x, p.position.y, p.position.z],
                        p.shot_from_crossbow,
                        pitch,
                    ));
                }
                if outcome == TickOutcome::Hit {
                    projected_landings.push([
                        p.position.x as f64,
                        p.position.y as f64,
                        p.position.z as f64,
                    ]);
                }
                if outcome == TickOutcome::Hit {
                    match p.kind {
                        ProjectileKind::Egg => {
                            egg_hits.push(p.position);
                            // `ThrownEgg.onHit` (ThrownEgg.java:43-66) : 1/8 poussin.
                            for _ in 0..projectile::egg_hatch_count(rng) {
                                hatched.push(p.position);
                            }
                        }
                        ProjectileKind::Snowball => snowball_hits.push(p.position),
                        _ => {}
                    }
                }
                if p.is_removed() {
                    continue;
                }
                // Ramassage — `AbstractArrow.playerTouch` (l. 476-495) : flèche
                // plantée, secousse finie, 1 flèche ajoutée (`tryPickup`).
                if can_pick_up
                    && p.is_pickup_allowed(creative_like)
                    && p.can_be_picked_up()
                    && pickup_box.intersects(&p.aabb())
                {
                    if let Some((id, meta)) = p.pickup_arrow_stack() {
                        let stack = crate::inventory::ItemStack::new_item(id, 1);
                        let taken = match meta {
                            Some(meta) => inventory.add_stack_with_meta(stack, Some(meta)),
                            None => inventory.add_stack(stack),
                        };
                        if taken {
                            continue;
                        }
                    }
                }
                kept.push(p);
            }
            // `FireworkRocketEntity.dealExplosionDamage` : force
            // `5 + 2 × Explosions.size()`, rayon 5, dégâts
            // `f × sqrt((5 − distance) / 5)` après clip de visibilité
            // (pieds et mi-hauteur). Une fusée attachée blesse son porteur de
            // la force pleine, puis l'explosion de zone l'exclut.
            for ev in &firework_explosions {
                let visible = |target: Vector3<f32>| -> bool {
                    let origin = Point3::new(ev.center.x, ev.center.y, ev.center.z);
                    for i in 0..2 {
                        let dest = Vector3::new(
                            target.x,
                            target.y + 0.5 * i as f32,
                            target.z,
                        );
                        let delta = dest - ev.center;
                        let len = delta.magnitude();
                        if len < 1.0e-5 {
                            return true;
                        }
                        if crate::world::raycast::raycast(&world, origin, delta / len, len)
                            .is_none()
                        {
                            return true;
                        }
                    }
                    false
                };
                let firework_source = || {
                    crate::entity::damage_source::DamageSource::new(
                        crate::entity::damage_source::DamageCause::Fireworks,
                    )
                };
                if ev.attached_to_player {
                    if ev.strength > 0.0
                        && !invulnerable
                        && health.apply_damage_sourced(ev.strength, firework_source())
                    {
                        applied_damage += ev.strength;
                    }
                } else if let Some(p) = player_target {
                    let target = Vector3::new(p.position.x, p.position.y, p.position.z);
                    let distance = (target - ev.center).magnitude();
                    if distance <= projectile::FIREWORK_EXPLOSION_RADIUS
                        && !invulnerable
                        && visible(target)
                    {
                        let dmg = ev.damage_at(distance);
                        if dmg > 0.0
                            && health.apply_damage_sourced(dmg, firework_source())
                        {
                            applied_damage += dmg;
                        }
                    }
                }
                for mob in mobs.iter_mut() {
                    if mob.is_dead() {
                        continue;
                    }
                    let distance = (mob.position - ev.center).magnitude();
                    if distance <= projectile::FIREWORK_EXPLOSION_RADIUS && visible(mob.position) {
                        let dmg = ev.damage_at(distance);
                        if dmg > 0.0 {
                            mob.hurt(dmg);
                        }
                    }
                }
            }
            list = kept;
        }
        projectile::put_projectiles(list);
        self.mobs = mobs;
        for victims in crossbow_kill_events {
            self.advancement_killed_by_crossbow(victims);
        }
        // `AbstractArrow`/`ThrownTrident.onHitEntity` → `doPostHurtEffects` :
        //   · flèche/trident de mob sur le joueur → Épines du joueur contre le
        //     tireur (`player_thorns_retaliate`) ;
        //   · flèche/trident du joueur sur un mob → Épines du mob contre le
        //     joueur (`take_pending_thorns_on_player`, source `thorns`).
        for uid in pending_player_thorns_targets {
            self.player_thorns_retaliate(uid);
        }
        for (damage, kind) in projectile::take_pending_thorns_on_player() {
            let name = kind.display_name();
            self.apply_thorns_damage_to_player(damage, &name);
        }
        // `Projectile.onHitBlock` : `TntBlock.onProjectileHit` (amorce le TNT
        // avec le tireur vivant comme propriétaire) et
        // `CampfireBlock.onProjectileHit` (rallume un feu de camp éteint non
        // waterloggé). `Projectile.mayInteract` : joueur → `GameMode` local ;
        // mob → règle `mobGriefing` ; projectile sans propriétaire → vrai.
        if !block_impacts.is_empty() {
            let mob_griefing = self.game_rules.get("mobGriefing") != 0;
            let player_may_interact = self.game_mode.can_interact();
            let thundering = self.weather >= 2;
            let mut changed_positions: Vec<(i32, i32, i32)> = Vec::new();
            let mut hit_sounds: Vec<(
                crate::audio::SoundEvent,
                [f32; 3],
                f32,
                f32,
            )> = Vec::new();
            let mut destroyed_blocks: Vec<
                crate::world::projectile_hit::ProjectileDestroyedBlock,
            > = Vec::new();
            let mut lightning_strikes: Vec<
                crate::world::projectile_hit::ProjectileLightningStrike,
            > = Vec::new();
            let mut target_hits: Vec<
                crate::world::projectile_hit::ProjectileTargetHit,
            > = Vec::new();
            let mut bell_ring_stats = 0usize;
            let mut hit_rng = self.rng;
            if let Ok(mut world) = world_arc.lock() {
                for (hit, owner_player, owner) in block_impacts {
                    let may_interact = if owner_player {
                        player_may_interact
                    } else {
                        mob_griefing
                    };
                    let pos = hit.pos;
                    // `TntBlock.onProjectileHit` et `CampfireBlock.onProjectileHit`
                    // (exigent `isOnFire` et `mayInteract`).
                    let tnt = crate::world::block_entity::tnt::on_projectile_hit(
                        &mut world,
                        pos,
                        owner,
                        hit.on_fire,
                        may_interact,
                    );
                    let campfire =
                        crate::world::block_entity::campfire::on_projectile_hit(
                            &mut world,
                            pos,
                            hit.on_fire,
                            may_interact,
                        );
                    let outcome = crate::world::projectile_hit::on_projectile_hit(
                        &mut world,
                        &hit,
                        may_interact,
                        owner_player,
                        thundering,
                        &mut hit_rng,
                    );
                    if tnt
                        || campfire
                        || !outcome.dirty.is_empty()
                        || !outcome.destroyed.is_empty()
                        || !outcome.lightning_strikes.is_empty()
                    {
                        changed_positions.push(pos);
                    }
                    for sound in outcome.sounds {
                        use crate::audio::SoundEvent;
                        use crate::world::projectile_hit::ProjectileHitSoundKind as K;
                        let event = match sound.kind {
                            K::AmethystBlockHit => SoundEvent::AmethystBlockHit,
                            K::AmethystBlockChime => SoundEvent::AmethystBlockChime,
                            K::BigDripleafTiltDown => SoundEvent::BigDripleafTiltDown,
                            K::TridentThunder => SoundEvent::TridentThunder,
                        };
                        hit_sounds.push((event, sound.pos, sound.volume, sound.pitch));
                    }
                    destroyed_blocks.extend(outcome.destroyed);
                    lightning_strikes.extend(outcome.lightning_strikes);
                    if let Some(target) = outcome.target_hit {
                        target_hits.push(target);
                    }
                    // `BellBlock.onProjectileHit` → `onHit(..., player, true)` :
                    // `Stats.BELL_RING` seulement si le propriétaire est un
                    // joueur (`entity instanceof Player`).
                    if owner_player {
                        bell_ring_stats += outcome.bell_rings.len();
                    }
                }
            }
            self.rng = hit_rng;
            for _ in 0..bell_ring_stats {
                crate::statistics::stats().add_bell_ring();
            }
            for (x, _, z) in changed_positions {
                self.request_remesh(x, z);
            }
            for (event, pos, volume, pitch) in hit_sounds {
                if let Some(a) = &mut self.audio {
                    a.play_at_varied(event, pos, volume, pitch);
                }
            }
            for block in destroyed_blocks {
                let pos = block.pos;
                let center = [
                    pos.0 as f32 + 0.5,
                    pos.1 as f32 + 0.5,
                    pos.2 as f32 + 0.5,
                ];
                self.spawn_drops_state(block.block, block.state, None, pos.0, pos.1, pos.2);
                if let Some(a) = &mut self.audio {
                    a.play_block(
                        block.block,
                        crate::audio::BlockAction::Break,
                        center,
                    );
                }
                if let Some(r) = &mut self.renderer {
                    r.particles_mut().spawn_block_break(
                        block.block,
                        Vector3::new(center[0], center[1], center[2]),
                    );
                }
            }
            for strike in lightning_strikes {
                let mut rng = self.rng;
                let pos = Vector3::new(strike.pos[0], strike.pos[1], strike.pos[2]);
                let bolt = LightningBolt::new(pos, false, &mut rng);
                self.worlds.lightnings.push(bolt);
                self.rng = rng;
            }
            if !target_hits.is_empty() {
                use crate::advancements::{
                    EntityFlagsSnapshot, EntitySnapshot, EntitySnapshotFull, LocationSnapshot,
                };
                let player_reference = self.player.map(|p| {
                    (
                        p.position.x as f64,
                        p.position.y as f64,
                        p.position.z as f64,
                    )
                });
                for target in target_hits {
                    if !target.by_player {
                        continue;
                    }
                    // `TargetBlock.onProjectileHit` : `Stats.TARGET_HIT`.
                    crate::statistics::stats().add_target_hit();
                    let snapshot = EntitySnapshotFull {
                        base: EntitySnapshot {
                            kind: target.projectile_kind.to_string(),
                            location: Some(LocationSnapshot {
                                x: target.hit_point[0] as f64,
                                y: target.hit_point[1] as f64,
                                z: target.hit_point[2] as f64,
                                dimension: world_dimension.clone(),
                                ..LocationSnapshot::default()
                            }),
                            flags: Some(EntityFlagsSnapshot::default()),
                            reference: player_reference,
                            ..EntitySnapshot::default()
                        },
                        ..EntitySnapshotFull::default()
                    };
                    self.advancement_target_hit(snapshot, target.signal);
                }
            }
        }
        // `LargeFireball.onHit` (`Level.explode(..., mobGriefing, MOB)`) et
        // `SmallFireball.onHitBlock` (`BaseFireBlock.getState` dans la case
        // devant le bloc touché, si `mobGriefing`). Les files d'explosion
        // (dégâts, drops, particules) sont drainées par la boucle de tick.
        if !fireball_explosions.is_empty() || !fireball_block_fires.is_empty() {
            let mob_griefing = self.game_rules.get("mobGriefing") != 0;
            let mob_decay = self.game_rules.get("mobExplosionDropDecay") != 0;
            if let Ok(mut world) = world_arc.lock() {
                for ev in fireball_explosions {
                    let center = [
                        ev.position.x as f64,
                        ev.position.y as f64,
                        ev.position.z as f64,
                    ];
                    let radius = ev.power.max(1) as f32;
                    // `LargeFireball.onHit` : `level.explode(this, ...)` →
                    // `Explosion.getIndirectSourceEntity` = `Projectile.getOwner`.
                    if mob_griefing {
                        crate::world::block_entity::explosion::explode_with_decay_source(
                            &mut world, center, radius, mob_decay, ev.owner,
                        );
                    } else {
                        crate::world::block_entity::explosion::explode_keep_blocks_source(
                            &mut world, center, radius, ev.owner,
                        );
                    }
                }
                if mob_griefing {
                    for (block, normal) in fireball_block_fires {
                        crate::world::block::place_fire_at(
                            &mut world,
                            (block.0 + normal.0, block.1 + normal.1, block.2 + normal.2),
                        );
                    }
                }
            }
        }
        // Effets des flèches trempées/spectrales sur le joueur.
        for impact in arrow_effect_impacts {
            for effect in impact.effects {
                self.add_player_effect(effect);
            }
            if impact.damage > 0.0 && targetable && !invulnerable {
                // Vanilla ajoute les effets instantanés (`Harming`) en
                // `MobEffectInstance` durée 1 puis les applique au tick suivant
                // via `MobEffect.applyEffectTick` (`LivingEntity.hurt`, dégâts
                // magiques) — pas dans le même appel `hurt` que la flèche.
                // `PlayerHealth.invulnerable` est une garde booléenne
                // simplifiée qui bloquerait ici l'i-frame tout juste posée par
                // la flèche ; on la neutralise le temps d'appliquer ce montant
                // instantané (même simplification documentée dans
                // `projectile.rs`), puis on restaure si l'application échoue.
                let previous = self.player_health.invulnerable;
                if previous > 0 {
                    self.player_health.invulnerable = 0;
                }
                let applied = self.player_health.apply_damage_armored_epf_res(
                    impact.damage, 0.0, 0.0, 0.0, 0, false,
                );
                if applied {
                    applied_damage += impact.damage;
                    // Effet instantané d'une flèche trempée : magie.
                    self.player_health.record_damage_source(
                        crate::entity::damage_source::DamageSource::new(
                            crate::entity::damage_source::DamageCause::Magic,
                        ),
                    );
                } else if previous > 0 && self.player_health.invulnerable == 0 {
                    self.player_health.invulnerable = previous;
                }
            }
            if impact.heal > 0.0 && !self.player_health.is_dead() {
                self.player_health.heal(impact.heal);
            }
            if impact.saturation > 0 {
                self.player_health.food.eat(impact.saturation, 1.0);
            }
        }
        // Perles de l'Ender (`ThrownEnderpearl.onHit`) : téléportation du
        // lanceur à la position d'impact, `resetFallDistance`, 5 dégâts de
        // chute, et 5 % d'Endermite à l'ancienne position si `doMobSpawning`.
        if !pearl_hits.is_empty() {
            let mut pearl_rng = self.rng;
            let mut mites: Vec<Mob> = Vec::new();
            for pos in pearl_hits {
                // `ThrownEnderpearl.onHit` : 32 particules `PORTAL` à la
                // position d'impact (avant la téléportation).
                if let Some(renderer) = &mut self.renderer {
                    renderer
                        .particles_mut()
                        .spawn_ender_pearl_teleport(pos);
                }
                let old = self.player.map(|p| {
                    Vector3::new(p.position.x, p.position.y, p.position.z)
                });
                if let Some(pl) = self.player.as_mut() {
                    pl.position = Point3::new(pos.x, pos.y, pos.z);
                    pl.snap_render_state();
                    pl.on_ground = false;
                    pl.fall_distance = 0.0;
                }
                if self.game_rules.get("doMobSpawning") != 0
                    && crate::entity::rand01(&mut pearl_rng) < 0.05
                {
                    if let Some(old) = old {
                        mites.push(Mob::new(MobKind::Endermite, old, &mut pearl_rng));
                    }
                }
                if targetable
                    && !invulnerable
                    && self.player_health.apply_damage_typed(
                        5.0,
                        crate::entity::enchant_effects::DamageType::Fall,
                        0.0,
                    )
                {
                    applied_damage += 5.0;
                    // `ThrownEnderpearl.onHit` : `damageSources().fall()`
                    // (distance de chute nulle → `death.attack.fall`).
                    self.player_health.record_damage_source(
                        crate::entity::damage_source::DamageSource::new(
                            crate::entity::damage_source::DamageCause::Fall,
                        ),
                    );
                }
            }
            for mite in mites {
                self.mobs.push(mite);
            }
            self.rng = pearl_rng;
        }
        // Bouteilles d'expérience (`ThrownExperienceBottle.onHit`) : événement
        // 2002 (son d'éclaboussure) et `ExperienceOrb.award` de 3..=11 XP.
        if !bottle_hits.is_empty() {
            let mut orb_rng = self.rng;
            for pos in bottle_hits {
                // `ThrownExperienceBottle.onHit` → `levelEvent(2002,
                // blockPosition, PotionUtils.getColor(WATER))`.
                if let Some(renderer) = &mut self.renderer {
                    renderer
                        .particles_mut()
                        .spawn_experience_bottle_break(pos);
                }
                let value = 3
                    + crate::entity::rand_int(&mut orb_rng, 5) as i32
                    + crate::entity::rand_int(&mut orb_rng, 5) as i32;
                crate::entity::xp_orb::spawn_xp_orbs(crate::entity::xp_orb::award(
                    value,
                    pos,
                    &mut orb_rng,
                ));
                if let Some(a) = &mut self.audio {
                    let pitch = crate::entity::rand01(&mut orb_rng) as f32 * 0.1 + 0.9;
                    a.play_named(
                        "entity.splash_potion.break",
                        crate::audio::SoundCategory::Neutral,
                        [pos.x, pos.y, pos.z],
                        1.0,
                        pitch,
                    );
                }
            }
            self.rng = orb_rng;
        }
        // Yeux de l'Ender (`EyeOfEnder.tick`, `life > 80`) : son
        // `entity.ender_eye.death` (toujours), œil relâché 4 fois sur 5 en
        // `ItemEntity` (pile d'origine avec ses métadonnées), sinon événement
        // de niveau 2003 (anneau de particules `PORTAL` ; les 8 `ITEM` de
        // l'œil ne sont pas émis, aucun type de particule d'item dans le
        // moteur).
        if !eye_deaths.is_empty() {
            let mut eye_rng = self.rng;
            for death in &eye_deaths {
                if let Some(a) = &mut self.audio {
                    a.play_named(
                        "entity.ender_eye.death",
                        crate::audio::SoundCategory::Neutral,
                        [death.position.x, death.position.y, death.position.z],
                        1.0,
                        1.0,
                    );
                }
                if death.survive {
                    let block_id = crate::app::gameplay::item_render_block("ender_eye");
                    if let (Some(item_id), true) =
                        (crate::minecraft_data::item_id_u16("ender_eye"), block_id != 0)
                    {
                        let mut entity = ItemEntity::spawn_item(
                            item_id,
                            block_id,
                            1,
                            death.position.x.floor() as i32,
                            death.position.y.floor() as i32,
                            death.position.z.floor() as i32,
                            &mut eye_rng,
                        );
                        entity.position = death.position;
                        entity.prev_position = death.position;
                        entity.meta = death.meta.clone();
                        self.items.push(entity);
                    }
                }
            }
            if let Some(renderer) = &mut self.renderer {
                use crate::render::particles::ParticleKind;
                let particles = renderer.particles_mut();
                for death in eye_deaths.iter().filter(|death| !death.survive) {
                    let cx = death.position.x.floor() as f64 + 0.5;
                    let cy = death.position.y.floor() as f64 - 0.4;
                    let cz = death.position.z.floor() as f64 + 0.5;
                    let mut angle = 0.0f64;
                    while angle < std::f64::consts::TAU {
                        let (sin, cos) = angle.sin_cos();
                        for speed in [5.0f64, 7.0] {
                            particles.spawn_with_velocity(
                                ParticleKind::Portal,
                                Vector3::new(
                                    (cx + cos * 5.0) as f32,
                                    cy as f32,
                                    (cz + sin * 5.0) as f32,
                                ),
                                Vector3::new(
                                    (-cos * speed) as f32,
                                    0.0,
                                    (-sin * speed) as f32,
                                ),
                            );
                        }
                        angle += 0.157_079_632_679_489_66;
                    }
                }
            }
            self.rng = eye_rng;
        }
        // Sons d'impact de projectiles (crocs d'Evoker) : `playLocalSound`
        // (EvokerFangs.handleEntityEvent(4), EvokerFangs.java:128-135).
        for (name, pos) in projectile_sounds {
            if let Some(a) = &mut self.audio {
                // Les sons du projectile de shulker (`onHitBlock`/`hurt`)
                // sont joués pitch 1.0 (`SoundEvents.SHULKER_BULLET_HIT/HURT`,
                // ShulkerBullet.java:236, 255) ; les autres sons différés
                // (crocs d'Evoker) gardent le pitch historique 0.85.
                let pitch = if name.starts_with("entity.shulker_bullet.") {
                    1.0
                } else {
                    0.85
                };
                a.play_named(
                    name,
                    crate::audio::SoundCategory::Hostile,
                    pos,
                    1.0,
                    pitch,
                );
            }
        }

        // Impacts de potions (`ThrownPotion.onHit`) : effets du joueur, eau
        // (extinction des feux), particules 2002/2007 et son de casse.
        let mut potion_rng = self.rng;
        let potion_item = crate::minecraft_data::item_id_by_name("splash_potion")
            .and_then(|id| u16::try_from(id).ok());
        for impact in &potion_impacts {
            if impact.water {
                if let Some((block_pos, normal)) = impact.block {
                    let mut douse_fx: Vec<DouseEffect> = Vec::new();
                    if let Ok(mut world) = world_arc.lock() {
                        douse_fire_area(
                            &mut world,
                            block_pos,
                            normal,
                            &mut potion_rng,
                            &mut douse_fx,
                        );
                    }
                    for fx in douse_fx {
                        match fx {
                            DouseEffect::Sound {
                                name,
                                pos,
                                volume,
                                pitch,
                            } => {
                                if let Some(a) = &mut self.audio {
                                    a.play_named(
                                        name,
                                        crate::audio::SoundCategory::Blocks,
                                        pos,
                                        volume,
                                        pitch,
                                    );
                                }
                            }
                            DouseEffect::CampfireDowse { pos, signal } => {
                                if let Some(renderer) = &mut self.renderer {
                                    crate::render::particles_ambient::spawn_campfire_dowse(
                                        renderer.particles_mut(),
                                        &mut potion_rng,
                                        pos,
                                        signal,
                                    );
                                }
                            }
                            DouseEffect::CandleSmoke { pos, velocity } => {
                                if let Some(renderer) = &mut self.renderer {
                                    renderer.particles_mut().spawn_with_velocity(
                                        crate::render::particles::ParticleKind::Smoke,
                                        Vector3::new(pos[0], pos[1], pos[2]),
                                        Vector3::new(velocity[0], velocity[1], velocity[2]),
                                    );
                                }
                            }
                        }
                    }
                }
                if impact.player_extinguish {
                    self.player_health.extinguish_fire();
                }
            }
            for effect in &impact.player_effects {
                if let Some(name) = effect.name() {
                    self.worlds
                        .effects
                        .add(crate::entity::effect::ActiveEffect {
                            id: format!("minecraft:{name}"),
                            amplifier: effect.amplifier,
                            duration: effect.duration,
                            ambient: effect.ambient,
                            show_particles: effect.show_particles,
                            show_icon: effect.show_icon,
                        });
                }
            }
            if impact.player_damage > 0.0 && targetable && !invulnerable {
                use crate::entity::enchant_effects::DamageType;
                let epf = self.player_health.epf(DamageType::Generic);
                if self.player_health.apply_damage_armored_epf(
                    impact.player_damage,
                    0.0,
                    0.0,
                    0.0,
                    epf,
                ) {
                    applied_damage += impact.player_damage;
                    // Potion instantanée : `MobEffect.applyInstantenousEffect`
                    // de type magie (source sans entité : `magic`).
                    self.player_health.record_damage_source(
                        crate::entity::damage_source::DamageSource::new(
                            crate::entity::damage_source::DamageCause::Magic,
                        ),
                    );
                }
            }
            if impact.player_heal > 0.0 {
                self.player_health.heal(impact.player_heal);
            }
            if let Some(a) = &mut self.audio {
                let pitch = crate::entity::rand01(&mut potion_rng) as f32 * 0.1 + 0.9;
                a.play_named(
                    "entity.splash_potion.break",
                    crate::audio::SoundCategory::Neutral,
                    [impact.position.x, impact.position.y, impact.position.z],
                    1.0,
                    pitch,
                );
            }
            if let Some(renderer) = &mut self.renderer {
                use crate::render::particles::ParticleKind;
                let particles = renderer.particles_mut();
                if let Some(id) = potion_item {
                    for _ in 0..8 {
                        let velocity = Vector3::new(
                            (crate::entity::rand01(&mut potion_rng) - 0.5) * 0.3,
                            crate::entity::rand01(&mut potion_rng) * 0.2,
                            (crate::entity::rand01(&mut potion_rng) - 0.5) * 0.3,
                        );
                        particles.spawn_item_particle(id, impact.position, velocity);
                    }
                }
                for _ in 0..100 {
                    let distance = crate::entity::rand01(&mut potion_rng) * 4.0;
                    let angle = crate::entity::rand01(&mut potion_rng)
                        * std::f32::consts::TAU;
                    let vx = angle.cos() * distance;
                    let vz = angle.sin() * distance;
                    let vy = 0.01 + crate::entity::rand01(&mut potion_rng) * 0.5;
                    let position = Vector3::new(
                        impact.position.x + vx * 0.1,
                        impact.position.y + 0.3,
                        impact.position.z + vz * 0.1,
                    );
                    let kind = if impact.instant_event {
                        // `INSTANT_EFFECT` n'a pas de variante moteur : même
                        // sprite `ENTITY_EFFECT`, couleur de la potion.
                        ParticleKind::EntityEffect
                    } else {
                        ParticleKind::EntityEffect
                    };
                    particles.spawn_with_velocity_colored(
                        kind,
                        position,
                        Vector3::new(vx, vy, vz),
                        impact.color,
                    );
                }
            }
        }
        self.rng = potion_rng;

        // Feux d'artifice : sons `entity.firework_rocket.*` (registre réel) et
        // particules `FIREWORK`/`FLASH` (`FireworkParticles`). Catégorie
        // `SoundSource.AMBIENT`, volume 3 au lancement et 20 à l'explosion.
        let mut fx_rng = self.rng;
        let listener = self.player.map(|p| p.eye_position());
        if let Some(a) = &mut self.audio {
            for pos in &firework_launches {
                a.play_named(
                    "entity.firework_rocket.launch",
                    crate::audio::SoundCategory::Ambient,
                    *pos,
                    3.0,
                    1.0,
                );
            }
            for ev in &firework_explosions {
                if !ev.has_explosion() {
                    continue; // pas de `Starter` : seulement les `POOF`
                }
                let pos = [ev.center.x, ev.center.y, ev.center.z];
                let far = listener.is_some_and(|p| {
                    let dx = p.x - ev.center.x;
                    let dy = p.y - ev.center.y;
                    let dz = p.z - ev.center.z;
                    dx * dx + dy * dy + dz * dz >= 256.0
                });
                let large = ev.fireworks.as_ref().is_some_and(|fw| {
                    fw.explosions.len() >= 3
                        || fw
                            .explosions
                            .iter()
                            .any(|e| e.shape() == crate::minecraft_data::FireworkShape::LargeBall)
                });
                let name = match (large, far) {
                    (true, true) => "entity.firework_rocket.large_blast_far",
                    (true, false) => "entity.firework_rocket.large_blast",
                    (false, true) => "entity.firework_rocket.blast_far",
                    (false, false) => "entity.firework_rocket.blast",
                };
                let pitch = 0.95 + crate::entity::rand01(&mut fx_rng) as f32 * 0.1;
                a.play_named(name, crate::audio::SoundCategory::Ambient, pos, 20.0, pitch);
                if ev.fireworks.as_ref().is_some_and(|fw| {
                    fw.explosions.iter().any(|e| e.flicker)
                }) {
                    let pitch = 0.9 + crate::entity::rand01(&mut fx_rng) as f32 * 0.15;
                    a.play_named(
                        if far {
                            "entity.firework_rocket.twinkle_far"
                        } else {
                            "entity.firework_rocket.twinkle"
                        },
                        crate::audio::SoundCategory::Ambient,
                        pos,
                        20.0,
                        pitch,
                    );
                }
            }
        }
        if let Some(renderer) = &mut self.renderer {
            use crate::render::particles::ParticleKind;
            let particles = renderer.particles_mut();
            for p in projectile_particles {
                let kind = match p.kind {
                    projectile::ProjectileParticleKind::Spit => ParticleKind::Spit,
                    projectile::ProjectileParticleKind::Crit => ParticleKind::CriticalHit,
                    projectile::ProjectileParticleKind::Bubble => ParticleKind::Bubble,
                    projectile::ProjectileParticleKind::EndRod => ParticleKind::EndRod,
                    projectile::ProjectileParticleKind::Explosion => ParticleKind::Explosion,
                };
                particles.spawn_with_velocity(kind, p.position, p.velocity);
            }
            // `ThrownEgg`/`Snowball.handleEntityEvent(3)` : 8 éclats d'item.
            if let Some(egg_item) = crate::minecraft_data::item_id_by_name("egg")
                .and_then(|id| u16::try_from(id).ok())
            {
                for pos in &egg_hits {
                    particles.spawn_thrown_item_break(egg_item, *pos, 8, 0.08);
                }
            }
            if let Some(snowball_item) = crate::minecraft_data::item_id_by_name("snowball")
                .and_then(|id| u16::try_from(id).ok())
            {
                for pos in &snowball_hits {
                    particles.spawn_thrown_item_break(snowball_item, *pos, 8, 0.0);
                }
            }
            for pos in &firework_trails {
                particles.spawn_with_velocity(
                    ParticleKind::Firework {
                        trail: false,
                        flicker: false,
                        fade: None,
                    },
                    Vector3::new(pos[0], pos[1], pos[2]),
                    Vector3::new(0.0, 0.0, 0.0),
                );
            }
            for ev in &firework_explosions {
                if let Some(fw) = ev.fireworks.as_ref().filter(|fw| fw.has_explosion()) {
                    particles.spawn_firework_explosion(ev.center, ev.motion, fw);
                } else {
                    // `!hasExplosion` : `nextInt(3) + 2` particules `POOF`
                    // (`ParticleTypes.EXPLODE`) avec une vitesse gaussienne de
                    // 0.05 et `yd = 0.005` (l. 235-237).
                    let count = crate::entity::rand_int(&mut fx_rng, 3) as usize + 2;
                    for _ in 0..count {
                        particles.spawn_with_velocity(
                            ParticleKind::Explosion,
                            ev.center,
                            Vector3::new(0.0, 0.005, 0.0),
                        );
                    }
                }
            }
        }
        self.rng = fx_rng;
        // Vibrations d'atterrissage des projectiles (après le verrou de tick).
        if !projected_landings.is_empty() {
            if let Ok(mut world) = world_arc.lock() {
                for pos in projected_landings {
                    crate::world::game_event::emit(
                        &mut world,
                        crate::world::game_event::GameEvent::ProjectileLand,
                        pos,
                        crate::world::game_event::GameEventContext::new(
                            self.player.map(|p| p.sneaking).unwrap_or(false),
                            None,
                        ),
                    );
                }
            }
        }
        // `ShulkerBullet.destroy()` : `gameEvent(ENTITY_DAMAGE)` à la
        // position du projectile (vibrations sculk comprises).
        if !entity_damage_events.is_empty() {
            if let Ok(mut world) = world_arc.lock() {
                for pos in entity_damage_events {
                    crate::world::game_event::emit(
                        &mut world,
                        crate::world::game_event::GameEvent::EntityDamage,
                        pos,
                        crate::world::game_event::GameEventContext::new(
                            self.player.map(|p| p.sneaking).unwrap_or(false),
                            None,
                        ),
                    );
                }
            }
        }
        // Bouclier : `hurtCurrentlyUsedShield` + `item.shield.block` par
        // projectile bloqué (les flèches ne désactivent pas le bouclier).
        for (amount, source) in shield_blocks {
            self.try_block_damage(amount, source, false, false);
        }
        // Impact de flèche spatialisé : `item.crossbow.hit` pour une flèche
        // d'arbalète (`CrossbowItem.getArrow` → `setSoundEvent(CROSSBOW_HIT)`),
        // `entity.arrow.hit` sinon.
        if let Some(a) = &mut self.audio {
            for (pos, crossbow, pitch) in arrow_hits {
                if crossbow {
                    a.play_named(
                        "item.crossbow.hit",
                        crate::audio::SoundCategory::Player,
                        pos,
                        1.0,
                        pitch,
                    );
                } else {
                    a.play_at_varied(
                        crate::audio::SoundEvent::ArrowHit,
                        pos,
                        1.0,
                        pitch,
                    );
                }
            }
        }
        // Poussins d'œufs (`Chicken.setAge(-24000)` → bébé moteur).
        for pos in hatched {
            self.mobs.push(Mob::new_baby(
                crate::entity::registry::MobKind::Chicken,
                pos,
                &mut self.rng,
            ));
        }
        if applied_damage > 0.0 {
            self.stat_damage_taken(applied_damage);
        }
    }

    /// Attaque au clic gauche (`Player.attack` simplifié, P5b) : cherche le mob
    /// le plus proche **dans l'axe du regard** (rayon → AABB), applique 1 dégât
    /// de poing et un recul horizontal. Retourne vrai si un mob a été touché —
    /// l'appelant (`update_mining`) ignore alors le minage de ce frame, comme
    /// `MultiPlayerGameMode.attack` prioritaire sur `startDestroyBlock`.
    ///
    /// Portée Vanilla : 3,0 blocs (survie) / 5,0 (créatif).
    pub fn attack_mob(&mut self) -> bool {
        let Some(player) = &self.player else {
            return false;
        };
        let eye = player.eye_position();
        let dir = player.camera.forward_vector();
        let reach = if self.game_mode.is_creative_like() {
            5.0
        } else {
            3.0
        };

        let mut best: Option<(usize, f32)> = None;
        for (i, mob) in self.mobs.iter().enumerate() {
            if mob.is_dead() {
                continue;
            }
            if let Some(t) = ray_aabb(eye, dir, mob.aabb(), reach) {
                if best.map_or(true, |(_, bt)| t < bt) {
                    best = Some((i, t));
                }
            }
        }
        let Some((index, _)) = best else { return false };

        let mob = &mut self.mobs[index];
        let health_before_hit = mob.health;
        if !mob.hurt_from_player(1.0) {
            return false;
        }
        // `Player.attack` : `Stats.DAMAGE_DEALT` = PV réellement retirés.
        let dealt = (health_before_hit - mob.health).max(0.0);
        crate::statistics::stats().add_damage_dealt(dealt);
        // `LivingEntity.hurt` → `knockback(0.4, attaquant − victime)` :
        // demi-vitesse courante + impulsion, verticale seulement au sol
        // (`min(0.4, v/2 + 0.4)`), force réduite par la résistance au recul.
        let resistance = mob.knockback_resistance();
        mob.velocity = projectile::knockback_velocity_with_resistance(
            mob.velocity,
            mob.on_ground,
            0.4,
            resistance,
            eye.x - mob.position.x,
            eye.z - mob.position.z,
        );
        let (kind, mob_pos, dead) = (mob.kind, mob.position, mob.is_dead());
        if let Some(a) = &mut self.audio {
            let action = if dead {
                crate::audio::MobSoundAction::Death
            } else {
                crate::audio::MobSoundAction::Hurt
            };
            let ev = crate::audio::mob_event(kind.path(), action).unwrap_or(if dead {
                crate::audio::SoundEvent::MobDeath
            } else {
                crate::audio::SoundEvent::MobHurt
            });
            a.play_at(ev, [mob_pos.x, mob_pos.y + 0.8, mob_pos.z]);
        }
        true
    }

    /// Tick des éclairs (`LightningBolt.tick`) + apparition pendant l'orage
    /// (`ServerLevel.tickChunk`, `random.nextInt(100000) == 0` par chunk).
    ///
    /// Retourne les dégâts d'éclair infligés au joueur ce tick (5.0, une seule
    /// fois par éclair via `hit_done` ; l'invulnérabilité Vanilla de 10 ticks
    /// est appliquée en aval par `PlayerHealth::apply_damage`). Les mobs dans
    /// l'AABB `±3 / −3..+9` encaissent aussi 5.0 (`Entity.thunderHit`).
    pub fn tick_lightning(&mut self, player_pos: Vector3<f32>) -> f32 {
        // Les éclairs n'existent que dans l'Overworld (météo) : un changement
        // de dimension (portail) purge l'état comme `ServerLevel` ne tick plus
        // ces entités.
        let dimension = self
            .world
            .lock()
            .map(|w| w.dimension)
            .unwrap_or(crate::world::gen::dimension::Dimension::Overworld);
        if dimension != crate::world::gen::dimension::Dimension::Overworld {
            self.worlds.lightnings.clear();
            self.worlds.sky_flash_time = 0;
            return 0.0;
        }

        // `ClientLevel.tick` : `if (skyFlashTime > 0) skyFlashTime--`.
        lightning::tick_sky_flash(&mut self.worlds.sky_flash_time);

        let mut rng = self.rng;
        let mut damage = 0.0f32;
        let mut alive: Vec<LightningBolt> = Vec::with_capacity(self.worlds.lightnings.len() + 1);
        let bolts = std::mem::take(&mut self.worlds.lightnings);
        let fire_allowed = self.worlds.difficulty >= 2
            && self.game_rules.get("doFireTick") != 0;
        let mut spark_events: Vec<crate::world::lightning_strike::SparkEvent> = Vec::new();
        let mut lightning_remesh: Vec<(i32, i32)> = Vec::new();

        for mut bolt in bolts {
            let tick = bolt.tick(&mut rng);
            let pos = [bolt.position.x, bolt.position.y, bolt.position.z];

            // Client : tonnerre 10000 + impact 2.0 au premier tick
            // (`playLocalSound`), même si le serveur est en difficulté Easy.
            if tick.first_tick {
                if let Some(a) = &mut self.audio {
                    a.play_at(crate::audio::SoundEvent::WeatherThunder, pos);
                    a.play_at(crate::audio::SoundEvent::LightningImpact, pos);
                }
                // `LightningBolt.tick` serveur, `life == 2` :
                // `powerLightningRod()` + `clearCopperOnLightningStrike`.
                let strike_pos = bolt.strike_block();
                if let Ok(mut world) = self.world.lock() {
                    let outcome = crate::world::lightning_strike::on_lightning_strike(
                        &mut world,
                        strike_pos,
                        &mut rng,
                    );
                    spark_events.extend(outcome.sparks);
                    for p in outcome.copper_cleaned {
                        lightning_remesh.push((p.0, p.2));
                    }
                    if outcome.rod_powered {
                        lightning_remesh.push((strike_pos.0, strike_pos.2));
                    }
                    let _ = crate::world::game_event::emit(
                        &mut world,
                        crate::world::game_event::GameEvent::LightningStrike,
                        [pos[0] as f64, pos[1] as f64, pos[2] as f64],
                        crate::world::game_event::GameEventContext::new(
                            false,
                            None,
                        ),
                    );
                }
            }

            if tick.flash {
                self.worlds.sky_flash_time = 2;
            }

            // Feu : `spawnFire(4)` au premier tick (Normal/Hard + doFireTick),
            // `spawnFire(0)` à chaque reprise (`life = 1`).
            if let Some(count) = tick.fire {
                if fire_allowed {
                    if let Ok(mut world) = self.world.lock() {
                        bolt.spawn_fire(&mut world, count, &mut rng);
                    }
                }
            }

            // Dégâts `thunderHit` : joueur + mobs vivants dans l'AABB.
            if tick.damage && !self.game_mode.is_invulnerable() {
                let player_center = player_pos + Vector3::new(0.0, 0.9, 0.0);
                if bolt.hits(player_center) {
                    damage += lightning::LIGHTNING_DAMAGE;
                }
                for mob in &mut self.mobs {
                    if mob.is_dead() {
                        continue;
                    }
                    let center = Vector3::new(
                        mob.position.x,
                        mob.position.y + mob.height() * 0.5,
                        mob.position.z,
                    );
                    if bolt.hits(center) {
                        // `Entity.thunderHit` et ses surcharges : creeper
                        // chargé, mooshroom retourné, tortue foudroyée,
                        // cochon → zombie-piglin, villageois → sorcière,
                        // sinon feu 8 s + 5,0 dégâts.
                        if mob.kind == MobKind::Villager
                            && self.worlds.difficulty != 0
                        {
                            if let (Some(villager), Ok(mut world)) =
                                (mob.villager.as_mut(), self.world.lock())
                            {
                                crate::entity::villager::release_pois(
                                    villager,
                                    &mut world.pois,
                                );
                            }
                        }
                        mob.thunder_hit_with(self.worlds.difficulty as i32, bolt.seed);
                    }
                }
            }

            if !tick.finished {
                alive.push(bolt);
            }
        }

        // Apparition : un éclair par tick au plus (débit agrégé par chunk).
        let mut trap_horses: Vec<Mob> = Vec::new();
        if self.weather >= 2 {
            let do_mob_spawning = self.game_rules.do_mob_spawning();
            let effective_difficulty = if do_mob_spawning {
                let inhabited_time = self
                    .player
                    .as_ref()
                    .and_then(|p| {
                        self.world.lock().ok().map(|world| {
                            world.inhabited_time_at(
                                p.position.x.floor() as i32,
                                p.position.z.floor() as i32,
                            )
                        })
                    })
                    .unwrap_or(0);
                let (effective, _) = crate::ui::hud::difficulty_instance(
                    self.worlds.difficulty.min(3) as i32,
                    self.world_time,
                    inhabited_time,
                    crate::ui::hud::moon_brightness(self.world_time),
                );
                effective
            } else {
                0.0
            };
            // `findLightningTargetAround` : entités vivantes (joueur + mobs)
            // candidates pour l'AABB gonflée de 3 autour de la colonne
            // `MOTION_BLOCKING`. `canSeeSky` est évalué dans le module pur.
            let mut lightning_candidates = Vec::new();
            for mob in &self.mobs {
                if mob.is_dead() {
                    continue;
                }
                let aabb = mob.aabb();
                lightning_candidates.push(lightning::LightningTargetCandidate {
                    block_pos: (
                        mob.position.x.floor() as i32,
                        mob.position.y.floor() as i32,
                        mob.position.z.floor() as i32,
                    ),
                    aabb_min: [aabb.min.x, aabb.min.y, aabb.min.z],
                    aabb_max: [aabb.max.x, aabb.max.y, aabb.max.z],
                });
            }
            if let Some(p) = &self.player {
                if !self.dead {
                    lightning_candidates.push(lightning::LightningTargetCandidate {
                        block_pos: (
                            p.position.x.floor() as i32,
                            p.position.y.floor() as i32,
                            p.position.z.floor() as i32,
                        ),
                        aabb_min: [p.position.x - 0.3, p.position.y, p.position.z - 0.3],
                        aabb_max: [p.position.x + 0.3, p.position.y + 1.8, p.position.z + 0.3],
                    });
                }
            }
            if let Ok(world) = self.world.lock() {
                if let Some(mut bolt) = lightning::try_spawn_with_candidates(
                    &world,
                    player_pos,
                    self.weather,
                    &mut rng,
                    &lightning_candidates,
                ) {
                    // `ServerLevel.tickChunk` : piège à squelettes
                    // (`doMobSpawning` + `random.nextDouble() < difficulty*0.01`
                    // + bloc sous la cible ≠ paratonnerre) ; l'éclair devient
                    // `visualOnly` et un `SkeletonHorse` `SkeletonTrap` naît au
                    // bloc cible.
                    if do_mob_spawning && effective_difficulty > 0.0 {
                        let strike = bolt.strike_block();
                        let strike_block =
                            world.get_block_world(strike.0, strike.1, strike.2);
                        let on_rod =
                            crate::minecraft_data::block_name(strike_block) == "lightning_rod";
                        let roll = crate::entity::rand01(&mut rng) as f64;
                        if !on_rod && roll < effective_difficulty as f64 * 0.01 {
                            bolt.visual_only = true;
                            let horse_pos = Vector3::new(
                                strike.0 as f32,
                                (strike.1 + 1) as f32,
                                strike.2 as f32,
                            );
                            let mut horse =
                                Mob::new(MobKind::SkeletonHorse, horse_pos, &mut rng);
                            horse.skeleton_trap = true;
                            horse.set_age(0);
                            trap_horses.push(horse);
                        }
                    }
                    alive.push(bolt);
                }
            }
        }
        self.mobs.extend(trap_horses);

        self.worlds.lightnings = alive;
        self.rng = rng;
        for (x, z) in lightning_remesh {
            self.request_remesh(x, z);
        }
        if !spark_events.is_empty() {
            let mut rng = self.rng;
            if let Some(renderer) = &mut self.renderer {
                spawn_electric_sparks(renderer, &mut rng, &spark_events);
            }
            self.rng = rng;
        }
        damage
    }

    /// Réagit au changement de la règle **`doMobSpawning`** (appelé par
    /// `/gamerule`) : comme Vanilla, seule la génération naturelle est
    /// coupée/rallumée ; **aucun mob existant n'est retiré** (sinon les
    /// animaux d'une sauvegarde disparaîtraient au premier tick ou au
    /// changement de règle).
    pub fn sync_mob_spawning_rule(&mut self) {
        if self.game_rules.do_mob_spawning() {
            self.mob_spawning_purged = false;
        }
    }

    /// Item `lead` tenu en main (`ItemStack.is(Items.LEAD)`).
    pub fn holding_lead(&self) -> bool {
        let stack = self.inventory.selected_stack();
        stack.item
            && crate::minecraft_data::item_name_by_id(stack.id as u32) == Some("lead")
    }

    /// Fait apparaître une laisse lâchée (`Mob.spawnAtLocation(Items.LEAD)`).
    fn spawn_lead_drop(&mut self, position: Vector3<f32>, rng: &mut u32) {
        let Some(item_id) = crate::minecraft_data::item_id_u16("lead") else {
            return;
        };
        let block_id = crate::app::gameplay::item_render_block("lead");
        let mut entity = ItemEntity::spawn_item(item_id, block_id, 1, 0, 0, 0, rng);
        entity.position = position + Vector3::new(0.0, 0.5, 0.0);
        entity.velocity = Vector3::new(0.0, 0.0, 0.0);
        entity.pickup_delay = 10;
        self.items.push(entity);
    }

    /// `Mob.interact` (l. 1073-1095) + `checkAndHandleImportantInteractions`
    /// (l. 1097-1126) pour la laisse : clic droit sur un mob à portée.
    ///
    /// - mob déjà tenu par le joueur → `dropLeash(true, !instabuild)` ;
    /// - `lead` en main et `canBeLeashed` → `setLeashedTo(player, true)` et
    ///   consommation d'une laisse ;
    /// - sinon `PASS` (l'app continue vers les blocs).
    ///
    /// `block_distance` borne la sélection : un mob derrière le bloc visé
    /// n'est pas interactif (`EntityHitResult` le plus proche).
    pub fn try_leash_interaction(&mut self, block_distance: f32) -> bool {
        if !self.game_mode.can_interact() {
            return false;
        }
        let Some(player) = &self.player else {
            return false;
        };
        let eye = player.eye_position();
        let dir = player.camera.forward_vector();
        let reach: f32 = if self.game_mode.is_creative_like() {
            5.0
        } else {
            3.0
        };
        let max_dist = reach.min(block_distance.max(0.0));
        let mut best: Option<(usize, f32)> = None;
        for (i, mob) in self.mobs.iter().enumerate() {
            if mob.is_dead() {
                continue;
            }
            if let Some(t) = ray_aabb(eye, dir, mob.aabb(), max_dist) {
                if best.map_or(true, |(_, bt)| t < bt) {
                    best = Some((i, t));
                }
            }
        }
        let Some((index, _)) = best else {
            return false;
        };
        let holding_lead = self.holding_lead();
        let creative = self.game_mode.is_creative_like();
        let mob = &mut self.mobs[index];
        let held_by_player = matches!(mob.leash, Some(LeashHolder::Player { .. }));
        let drop_position = mob.position;
        if held_by_player {
            mob.drop_leash(!creative);
        } else if holding_lead && mob.can_be_leashed() {
            mob.set_leashed_to(LeashHolder::Player { uuid: None });
            self.inventory.consume_held();
        } else {
            return false;
        }
        if !creative && held_by_player {
            let mut rng = self.rng;
            self.spawn_lead_drop(drop_position, &mut rng);
            self.rng = rng;
        }
        true
    }

    /// `LeadItem.bindPlayerMobs` (l. 36-61) : attache au nœud de la clôture
    /// cliquée tous les mobs tenus par le joueur dans l'AABB ±7 du bloc.
    /// Renvoie vrai si le clic est consommé (`LeadItem.useOn` sur `FENCES`),
    /// même sans mob attaché (`InteractionResult.SUCCESS`).
    pub fn leash_mobs_to_fence(&mut self, bx: i32, by: i32, bz: i32) -> bool {
        if !self.holding_lead() || !self.game_mode.can_interact() {
            return false;
        }
        let mut bound = false;
        for mob in &mut self.mobs {
            if !matches!(mob.leash, Some(LeashHolder::Player { .. })) {
                continue;
            }
            let p = mob.position;
            let in_box = p.x >= bx as f32 - leash::LEASH_BIND_RADIUS
                && p.x <= bx as f32 + leash::LEASH_BIND_RADIUS
                && p.y >= by as f32 - leash::LEASH_BIND_RADIUS
                && p.y <= by as f32 + leash::LEASH_BIND_RADIUS
                && p.z >= bz as f32 - leash::LEASH_BIND_RADIUS
                && p.z <= bz as f32 + leash::LEASH_BIND_RADIUS;
            if in_box {
                mob.set_leashed_to(LeashHolder::Knot { x: bx, y: by, z: bz });
                bound = true;
            }
        }
        let _ = bound;
        true
    }

    /// Récolte les laisses lâchées pendant le tick des mobs (`distance > 10`,
    /// mort) en items `lead` au sol.
    fn spawn_pending_leash_drops(&mut self) {
        let mut rng = self.rng;
        let mut drops: Vec<Vector3<f32>> = Vec::new();
        for mob in &mut self.mobs {
            if mob.take_pending_lead_drop() {
                drops.push(mob.position);
            }
        }
        for position in drops {
            self.spawn_lead_drop(position, &mut rng);
        }
        self.rng = rng;
    }

    /// `PiglinAi.broadcastAngerTarget` (PiglinAi.java:573-579) et
    /// `StartHuntingHoglin` (l. 20-23) : un piglin qui lance une chasse pose
    /// la cible sur les adultes **proches** (`NEARBY_ADULT_PIGLINS`, sans
    /// exigence de ligne de vue) si le hoglin est plus proche que leur cible
    /// courante, et `HUNTED_RECENTLY` sur les adultes **visibles** pour
    /// qu'ils ne relancent pas une chasse.
    fn apply_piglin_hunt_broadcasts(&mut self) {
        for i in 0..self.mobs.len() {
            let Some(hoglin) = self.mobs[i].ai.piglin_hunt_broadcast.take() else {
                continue;
            };
            if self.mobs[i].kind != MobKind::Piglin {
                continue;
            }
            let nearby = self.mobs[i].ai.piglin_nearby_adult_piglins.clone();
            let visible = self.mobs[i].ai.piglin_visible_adult_piglins.clone();
            for j in nearby {
                if j == i || j >= self.mobs.len() {
                    continue;
                }
                if self.mobs[j].kind != MobKind::Piglin || self.mobs[j].baby {
                    continue;
                }
                let closer = self.mobs[j]
                    .ai
                    .piglin_hunt_target
                    .map_or(true, |current| {
                        (current.position - self.mobs[j].position).magnitude2()
                            > (hoglin.position - self.mobs[j].position).magnitude2()
                    });
                if closer {
                    let target = crate::entity::mob::PiglinTarget {
                        index: hoglin.index,
                        position: hoglin.position,
                        width: hoglin.width,
                        velocity: hoglin.velocity,
                        on_ground: hoglin.on_ground,
                        knockback_resistance: hoglin.knockback_resistance,
                    };
                    self.mobs[j].ai.piglin_hunt_target = Some(target);
                }
            }
            for j in visible {
                if j == i || j >= self.mobs.len() {
                    continue;
                }
                if self.mobs[j].kind == MobKind::Piglin {
                    let mut rng = self.mobs[j].rng;
                    self.mobs[j].ai.piglin_hunted_recently =
                        crate::entity::mob::PIGLIN_HUNT_COOLDOWN_MIN
                            + crate::entity::rand_int(
                                &mut rng,
                                crate::entity::mob::PIGLIN_HUNT_COOLDOWN_SAMPLE as u32,
                            ) as i32;
                    self.mobs[j].rng = rng;
                }
            }
        }
    }

    /// `Allay.pickUpItem` / `InventoryCarrier.pickUpItem` : un Allay ramasse
    /// les items au contact (`Mob.aiStep` : AABB gonflée de `ITEM_PICKUP_REACH`
    /// (1,1,1)), tant que sa main porte un exemplaire du même item et que son
    /// `SimpleContainer(1)` peut l'accepter (et hors cooldown de ramassage).
    fn allay_pickup_items(&mut self) {
        if self.items.is_empty() {
            return;
        }
        let mut items = std::mem::take(&mut self.items);
        let mut pickup_events: Vec<(
            usize,
            crate::inventory::ItemStack,
            Option<crate::minecraft_data::ItemMeta>,
        )> = Vec::new();
        for (mob_index, mob) in self.mobs.iter_mut().enumerate() {
            if mob.kind != MobKind::Allay || mob.is_dead() || !mob.allay_can_pick_up_loot() {
                continue;
            }
            for item in items.iter_mut() {
                if item.count == 0 || item.pickup_delay > 0 || item.item_id == 0 {
                    continue;
                }
                let d = mob.position - item.position;
                if d.x.abs() > 1.0 + mob.width() * 0.5
                    || d.z.abs() > 1.0 + mob.width() * 0.5
                    || d.y < -1.0
                    || d.y > mob.height() + 1.0
                {
                    continue;
                }
                let count = item.count.min(u8::MAX as u32) as u8;
                let mut stack = ItemStack::new_item(item.item_id, count);
                if mob.allay_pick_up_item_with_meta(&mut stack, item.meta.as_ref()) {
                    let taken = (count - stack.count) as u32;
                    if taken > 0 && item.owner == Some(crate::entity::ItemOwner::Player) {
                        // `LivingEntity.onItemPickup` avant la mutation de la
                        // pile : instantané de la pile d'origine (`count`).
                        let event_stack = crate::inventory::ItemStack { count, ..stack };
                        pickup_events.push((mob_index, event_stack, item.meta.clone()));
                    }
                    item.count = item.count.saturating_sub(taken);
                }
            }
        }
        items.retain(|item| item.count > 0);
        self.items = items;
        for (mob_index, stack, meta) in pickup_events {
            self.advancement_mob_picked_up_thrown_item(mob_index, stack, meta);
        }
    }

    /// `Dolphin.pickUpItem` (Dolphin.java:213-224) : via `Mob.aiStep`
    /// (`mobGriefing`, `canPickUpLoot`, vivant), main principale vide et
    /// `canHoldItem` (toujours vrai chez le dauphin) → la pile entière de
    /// l'`ItemEntity` dans l'AABB gonflée de `(1, 0, 1)` passe en main avec
    /// `setGuaranteedDrop(MAINHAND)` (chance 2,0) et l'entité est retirée.
    fn dolphin_pickup_items(
        mobs: &mut [Mob],
        items: &mut Vec<ItemEntity>,
        mob_griefing: bool,
    ) -> Vec<(
        usize,
        crate::inventory::ItemStack,
        Option<crate::minecraft_data::ItemMeta>,
    )> {
        let mut pickup_events = Vec::new();
        if !mob_griefing || items.is_empty() {
            return pickup_events;
        }
        for (mob_index, mob) in mobs.iter_mut().enumerate() {
            if mob.kind != MobKind::Dolphin
                || mob.is_dead()
                || !mob.can_pick_up_loot
                || !mob.equipment.main_hand.is_empty()
            {
                continue;
            }
            let aabb = mob.aabb();
            for item in items.iter_mut() {
                if item.count == 0 || item.pickup_delay > 0 {
                    continue;
                }
                let ia = item.aabb();
                if ia.min.x > aabb.max.x + 1.0
                    || ia.max.x < aabb.min.x - 1.0
                    || ia.min.z > aabb.max.z + 1.0
                    || ia.max.z < aabb.min.z - 1.0
                    || ia.min.y > aabb.max.y
                    || ia.max.y < aabb.min.y
                {
                    continue;
                }
                let stack =
                    crate::inventory::pickup_stack(item.item_id, item.block_id, item.count);
                if stack.is_empty() {
                    continue;
                }
                // `Dolphin.pickUpItem` : `onItemPickup` avant `discard`.
                if item.owner == Some(crate::entity::ItemOwner::Player) {
                    pickup_events.push((mob_index, stack, item.meta.clone()));
                }
                mob.equipment.main_hand.stack = stack;
                mob.equipment.main_hand.meta = item.meta.clone();
                mob.equipment.main_hand.raw = None;
                mob.equipment.main_hand.drop_chance = 2.0;
                mob.equipment.hand_drop_chances[0] = 2.0;
                item.count = 0;
                break;
            }
        }
        items.retain(|item| item.count > 0);
        pickup_events
    }

    /// `Panda.pickUpItem` (Panda.java:508-519) : main principale vide et
    /// `PANDA_ITEMS` (bambou ou gâteau, vivant, sans délai de ramassage) →
    /// la pile entière est prise en main avec `setGuaranteedDrop`.
    fn panda_pickup_items(&mut self) {
        if self.items.is_empty() {
            return;
        }
        let mut items = std::mem::take(&mut self.items);
        let mut pickup_events: Vec<(
            usize,
            crate::inventory::ItemStack,
            Option<crate::minecraft_data::ItemMeta>,
        )> = Vec::new();
        for (mob_index, mob) in self.mobs.iter_mut().enumerate() {
            if mob.kind != MobKind::Panda || mob.is_dead() || !mob.equipment.main_hand.is_empty() {
                continue;
            }
            let aabb = mob.aabb();
            for item in items.iter_mut() {
                if item.count == 0 || item.pickup_delay > 0 {
                    continue;
                }
                let ia = item.aabb();
                // `Mob.getPickupReach` = (1, 0, 1) : AABB du panda gonflée
                // de 1 en X/Z, hauteur inchangée.
                if ia.min.x > aabb.max.x + 1.0
                    || ia.max.x < aabb.min.x - 1.0
                    || ia.min.z > aabb.max.z + 1.0
                    || ia.max.z < aabb.min.z - 1.0
                    || ia.min.y > aabb.max.y
                    || ia.max.y < aabb.min.y
                {
                    continue;
                }
                let stack = crate::inventory::pickup_stack(item.item_id, item.block_id, item.count);
                if stack.is_empty() {
                    continue;
                }
                let meta = item.meta.clone();
                if mob.panda_try_pick_up_stack(stack) {
                    if item.owner == Some(crate::entity::ItemOwner::Player) {
                        // `Panda.pickUpItem` : `onItemPickup` avant la
                        // prise/main (pile entière d'origine).
                        pickup_events.push((mob_index, stack, meta.clone()));
                    }
                    mob.equipment.main_hand.meta = meta;
                    item.count = 0;
                }
            }
        }
        items.retain(|item| item.count > 0);
        self.items = items;
        for (mob_index, stack, meta) in pickup_events {
            self.advancement_mob_picked_up_thrown_item(mob_index, stack, meta);
        }
    }

    /// `Fox.pickUpItem` / `Fox.canHoldItem` / `Fox.spitOutItem` (Fox.java:
    /// 452-516) : main vide, ou nourriture après `ticksSinceEaten > 0` quand la
    /// main ne porte pas déjà un aliment. La pile entière est prise en main
    /// (une unité), le surplus relâché au sol (`dropItemStack`), l'ancien
    /// objet recraché (`entity.fox.spit`, délai de ramassage 40) ; la main
    /// est garantie au drop (`setGuaranteedDrop`).
    fn fox_pickup_items(&mut self) {
        if self.items.is_empty() {
            return;
        }
        let mut items = std::mem::take(&mut self.items);
        let mut new_drops: Vec<(u16, u16, u32, Vector3<f32>, Option<crate::minecraft_data::ItemMeta>, i32)> =
            Vec::new();
        let mut pickup_events: Vec<(
            usize,
            crate::inventory::ItemStack,
            Option<crate::minecraft_data::ItemMeta>,
        )> = Vec::new();
        for (mob_index, mob) in self.mobs.iter_mut().enumerate() {
            if mob.kind != MobKind::Fox || mob.is_dead() {
                continue;
            }
            let aabb = mob.aabb();
            for item in items.iter_mut() {
                if item.count == 0 || item.pickup_delay > 0 {
                    continue;
                }
                let ia = item.aabb();
                // `Mob.aiStep` : `getBoundingBox().inflate(1.0, 0.0, 1.0)`.
                if ia.min.x > aabb.max.x + 1.0
                    || ia.max.x < aabb.min.x - 1.0
                    || ia.min.z > aabb.max.z + 1.0
                    || ia.max.z < aabb.min.z - 1.0
                    || ia.min.y > aabb.max.y
                    || ia.max.y < aabb.min.y
                {
                    continue;
                }
                let stack =
                    crate::inventory::pickup_stack(item.item_id, item.block_id, item.count);
                if stack.is_empty() {
                    continue;
                }
                let held = mob.equipment.main_hand.stack;
                let held_edible =
                    crate::entity::hunger::food_properties_for_stack(&held).is_some();
                let new_edible =
                    crate::entity::hunger::food_properties_for_stack(&stack).is_some();
                let ticks_since_eaten = mob
                    .fox_anim
                    .as_ref()
                    .map_or(0, |st| st.ticks_since_eaten);
                let can_hold = held.is_empty()
                    || (ticks_since_eaten > 0 && new_edible && !held_edible);
                if !can_hold {
                    continue;
                }
                let count = item.count;
                if count > 1 {
                    // `Fox.dropItemStack(itemstack.split(i - 1))` : surplus au
                    // sol à la position du renard.
                    new_drops.push((
                        item.item_id,
                        item.block_id,
                        count - 1,
                        Vector3::new(mob.position.x, mob.position.y, mob.position.z),
                        item.meta.clone(),
                        0,
                    ));
                }
                // `Fox.spitOutItem` de l'ancienne main (s'il y en a une) :
                // position yeux + regard, son `entity.fox.spit`, pickupDelay
                // 40 (`setPickUpDelay(40)`).
                if !mob.equipment.main_hand.is_empty() {
                    let old = mob.equipment.main_hand.stack;
                    let old_name = if old.item {
                        crate::minecraft_data::item_name_by_id(old.id as u32).unwrap_or("air")
                    } else {
                        crate::minecraft_data::block_name(old.id)
                    };
                    let old_item = if old.item {
                        old.id
                    } else {
                        crate::minecraft_data::item_id_u16(old_name).unwrap_or(old.id)
                    };
                    let old_block = if old.item {
                        crate::app::gameplay::item_render_block(old_name)
                    } else {
                        old.id
                    };
                    let yaw = mob.yaw.to_radians();
                    new_drops.push((
                        old_item,
                        old_block,
                        old.count as u32,
                        Vector3::new(
                            mob.position.x + yaw.cos(),
                            mob.position.y + 1.0,
                            mob.position.z + yaw.sin(),
                        ),
                        mob.equipment.main_hand.meta.clone(),
                        40,
                    ));
                    mob.push_sound_event("entity.fox.spit", 1.0, 1.0);
                }
                // `setItemSlot(MAINHAND, itemstack.split(1))` +
                // `setGuaranteedDrop(MAINHAND)` + `ticksSinceEaten = 0`.
                let single = crate::inventory::pickup_stack(item.item_id, item.block_id, 1);
                if item.owner == Some(crate::entity::ItemOwner::Player) {
                    // `Fox.pickUpItem` : `onItemPickup` lit `p.getItem()` après
                    // `split(i - 1)` → pile d'un exemplaire (`single`).
                    pickup_events.push((mob_index, single, item.meta.clone()));
                }
                mob.equipment.main_hand.stack = single;
                mob.equipment.main_hand.meta = item.meta.clone();
                mob.equipment.main_hand.raw = None;
                mob.equipment.main_hand.drop_chance = 2.0;
                mob.equipment.hand_drop_chances[0] = 2.0;
                if let Some(st) = mob.fox_anim.as_mut() {
                    st.ticks_since_eaten = 0;
                }
                item.count = 0;
            }
        }
        items.retain(|item| item.count > 0);
        self.items = items;
        for (item_id, block_id, count, pos, meta, delay) in new_drops {
            let mut drop_rng = self.rng;
            let mut entity = crate::entity::ItemEntity::spawn_item(
                item_id,
                block_id,
                count,
                pos.x.floor() as i32,
                pos.y.floor() as i32,
                pos.z.floor() as i32,
                &mut drop_rng,
            );
            self.rng = drop_rng;
            entity.position = pos;
            entity.prev_position = pos;
            entity.meta = meta;
            if delay != 0 {
                entity.pickup_delay = delay;
                entity.velocity = Vector3::new(0.0, 0.0, 0.0);
            }
            self.items.push(entity);
        }
        for (mob_index, stack, meta) in pickup_events {
            self.advancement_mob_picked_up_thrown_item(mob_index, stack, meta);
        }
    }

    /// `Raider.pickUpItem` (Raider.java:223-244) : un raider du raid actif
    /// ramasse la bannière funeste à portée (`ALLOWED_ITEMS`, AABB gonflée
    /// `(4, 4, 4)`), dépose son ancienne tête selon la chance de drop
    /// (`max(rand - 0.1, 0) < dropChance`), équipe la bannière en tête,
    /// devient chef (`dropChance` tête 2,0 comme `Raid.setLeader`,
    /// `setPatrolLeader(true)`).
    fn raider_pickup_banners(&mut self) {
        if self.items.is_empty() {
            return;
        }
        let mut items = std::mem::take(&mut self.items);
        let mut new_drops: Vec<(
            u16,
            u16,
            u32,
            Vector3<f32>,
            Option<crate::minecraft_data::ItemMeta>,
            i32,
        )> = Vec::new();
        let mut pickup_events: Vec<(
            usize,
            crate::inventory::ItemStack,
            Option<crate::minecraft_data::ItemMeta>,
        )> = Vec::new();
        for (mob_index, mob) in self.mobs.iter_mut().enumerate() {
            if !mob.take_pending_pickup_leader_banner() {
                continue;
            }
            if mob.is_dead()
                || !mob.raid
                || !mob.raid_active
                || !crate::entity::mob::is_raider_kind(mob.kind)
                || mob.head_is_ominous_banner()
                || mob.raid_has_leader
            {
                continue;
            }
            let aabb = mob.aabb();
            let mut found: Option<usize> = None;
            for (i, item) in items.iter().enumerate() {
                if item.count == 0 || item.pickup_delay > 0 || !is_ominous_banner_item(item) {
                    continue;
                }
                let Some(ia) = inflate_aabb_by(&item.aabb(), 4.0, 4.0, 4.0) else {
                    continue;
                };
                if ia.min.x > aabb.max.x
                    || ia.max.x < aabb.min.x
                    || ia.min.y > aabb.max.y
                    || ia.max.y < aabb.min.y
                    || ia.min.z > aabb.max.z
                    || ia.max.z < aabb.min.z
                {
                    continue;
                }
                found = Some(i);
                break;
            }
            let Some(idx) = found else { continue };
            // Ancienne tête : `spawnAtLocation` si le tirage passe la chance.
            let old = mob.equipment.head.stack;
            if old.count > 0 {
                let drop_chance = mob.equipment.head.drop_chance;
                let roll = (crate::entity::rand01(&mut self.rng) - 0.1).max(0.0);
                if roll < drop_chance {
                    let old_name = if old.item {
                        crate::minecraft_data::item_name_by_id(old.id as u32).unwrap_or("air")
                    } else {
                        crate::minecraft_data::block_name(old.id)
                    };
                    let old_item = if old.item {
                        old.id
                    } else {
                        crate::minecraft_data::item_id_u16(old_name).unwrap_or(old.id)
                    };
                    let old_block = if old.item {
                        crate::app::gameplay::item_render_block(old_name)
                    } else {
                        old.id
                    };
                    new_drops.push((
                        old_item,
                        old_block,
                        old.count as u32,
                        Vector3::new(
                            mob.position.x,
                            mob.position.y + mob.height() * 0.5,
                            mob.position.z,
                        ),
                        mob.equipment.head.meta.clone(),
                        0,
                    ));
                }
            }
            let item = &mut items[idx];
            let stack =
                crate::inventory::pickup_stack(item.item_id, item.block_id, item.count);
            if item.owner == Some(crate::entity::ItemOwner::Player) {
                // `Raider.pickUpItem` : `onItemPickup` avant `setItemSlot`.
                pickup_events.push((mob_index, stack, item.meta.clone()));
            }
            mob.equipment.head.stack = stack;
            mob.equipment.head.meta = item.meta.clone();
            mob.equipment.head.raw = None;
            // `Raid.setLeader` : `setDropChance(HEAD, 2.0F)`.
            mob.equipment.head.drop_chance = 2.0;
            mob.equipment.armor_drop_chances[3] = 2.0;
            mob.equipment.from_java = true;
            mob.set_patrol_leader(true);
            item.count = 0;
        }
        items.retain(|item| item.count > 0);
        self.items = items;
        for (item_id, block_id, count, pos, meta, delay) in new_drops {
            let mut drop_rng = self.rng;
            let bx = pos.x.floor() as i32;
            let by = pos.y.floor() as i32;
            let bz = pos.z.floor() as i32;
            let mut entity =
                crate::entity::ItemEntity::spawn_item(item_id, block_id, count, bx, by, bz, &mut drop_rng);
            entity.meta = meta;
            entity.pickup_delay = delay;
            entity.position = pos;
            entity.prev_position = pos;
            self.items.push(entity);
            self.rng = drop_rng;
        }
        for (mob_index, stack, meta) in pickup_events {
            self.advancement_mob_picked_up_thrown_item(mob_index, stack, meta);
        }
    }

    /// `PiglinAi.pickUpItem` (PiglinAi.java:221-245) : les piglins ramassent
    /// les items au contact (`Mob.aiStep` : AABB gonflée de 1.0). L'or va en
    /// main secondaire, la nourriture est mangée, le reste est équipé ou rangé
    /// dans les 8 slots ; le surplus est lâché par `pending_barter_drops`.
    /// Les métadonnées de l'`ItemEntity` ne sont pas conservées dans
    /// l'inventaire (limitation documentée du modèle `ItemStack` du moteur).
    fn piglin_pickup_items(&mut self) {
        if self.items.is_empty() {
            return;
        }
        let mut items = std::mem::take(&mut self.items);
        let mut pickup_events: Vec<(
            usize,
            crate::inventory::ItemStack,
            Option<crate::minecraft_data::ItemMeta>,
        )> = Vec::new();
        for (mob_index, mob) in self.mobs.iter_mut().enumerate() {
            if mob.kind != MobKind::Piglin || mob.is_dead() {
                continue;
            }
            for item in items.iter_mut() {
                if item.count == 0 || item.pickup_delay > 0 {
                    continue;
                }
                let d = mob.position - item.position;
                if d.x.abs() > 1.0 + mob.width() * 0.5
                    || d.z.abs() > 1.0 + mob.width() * 0.5
                    || d.y.abs() > mob.height()
                {
                    continue;
                }
                if item.item_id == 0 {
                    continue;
                }
                let count = item.count.min(u8::MAX as u32) as u8;
                let mut stack = ItemStack::new_item(item.item_id, count);
                if mob.piglin_pick_up_item(&mut stack) {
                    let total = u32::from(count);
                    let left = u32::from(stack.count);
                    let taken = total.saturating_sub(left);
                    if taken > 0 && item.owner == Some(crate::entity::ItemOwner::Player) {
                        // `Mob.pickUpItem` : `onItemPickup` avant `shrink` →
                        // instantané de la pile entière d'origine.
                        let event_stack = crate::inventory::ItemStack { count, ..stack };
                        pickup_events.push((mob_index, event_stack, item.meta.clone()));
                    }
                    item.count = item.count.saturating_sub(taken);
                }
            }
        }
        items.retain(|item| item.count > 0);
        self.items = items;
        for (mob_index, stack, meta) in pickup_events {
            self.advancement_mob_picked_up_thrown_item(mob_index, stack, meta);
        }
    }

    /// `PiglinAi.mobInteract` (PiglinAi.java:444-455) : clic droit avec un
    /// lingot d'or sur un piglin adulte (≤ 4 blocs) → le lingot est pris en
    /// main secondaire, admiré 120 ticks puis troqué. Un seul lingot par clic
    /// (`itemstack.split(1)`), même cadence que les autres interactions
    /// (`rightClickDelay` 4 ticks).
    fn piglin_barter_interact(&mut self) {
        if self.right_click_delay > 0
            || self.inventory.open
            || self.chat_open
            || !self.input_state.is_mouse_pressed(MouseButton::Right)
        {
            return;
        }
        let slot = self.inventory.selected_slot();
        let mut held = self.inventory.slots[slot];
        if !crate::entity::mob::is_barter_currency(&held) {
            return;
        }
        let Some(player) = self.player else { return };
        let player_pos = Vector3::new(player.position.x, player.position.y, player.position.z);
        let mut best: Option<usize> = None;
        let mut best_d2 = 4.0f32 * 4.0;
        for (i, mob) in self.mobs.iter().enumerate() {
            if mob.kind != MobKind::Piglin || mob.is_dead() {
                continue;
            }
            let d2 = (mob.position - player_pos).magnitude2();
            if d2 < best_d2 {
                best_d2 = d2;
                best = Some(i);
            }
        }
        let Some(i) = best else { return };
        if self.mobs[i].piglin_interact(&mut held) {
            self.inventory.slots[slot] = held;
            self.right_click_delay = 4;
        }
    }

    /// Nourrissage/Apprivoisement au clic droit maintenu : délègue à
    /// [`App::try_interact_nearest_mob`] (même API que `try_use_item`),
    /// consomme la pile tenue et partage le délai de clic droit Vanilla
    /// (4 ticks) avec la pose de bloc (`app/gameplay.rs`).
    fn feed_mobs(&mut self, holding_food: bool) {
        if !holding_food
            || self.right_click_delay > 0
            || self.inventory.open
            || self.chat_open
            || !self.input_state.is_mouse_pressed(MouseButton::Right)
        {
            return;
        }
        if self.try_interact_nearest_mob() {
            self.right_click_delay = 4; // même cadence que `rightClickDelay`
        }
    }

    /// Interaction clic droit avec le mob le plus proche à portée
    /// (`mobInteract` + `Item.interactLivingEntity` Vanilla 1.20.1) :
    /// nourrissage/apprivoisement (loups, chats, ocelots, perroquets,
    /// chevaux/lamas/chameaux, animaux génériques), bascule assis main vide,
    /// teinture de collier/mouton, cookie du perroquet, et monture d'un
    /// équidé sauvage main vide (domptage par ruades dans `tick_vehicles`).
    /// La logique est dans `entity::breeding::interact_with_item_ctx` ; l'app
    /// applique la pile, les sons et le délai de clic. Retourne vrai si le
    /// clic a eu un effet.
    /// Émet `GameEvent.ENTITY_INTERACT` à la position du mob `index` (clic
    /// droit consommé : `Mob.interact` / `Player.interactOn`). Verrou monde
    /// non bloquant : le joueur/dégâts ne tiennent jamais le monde ici.
    fn emit_mob_interact_event(&mut self, index: usize, sneaking: bool) {
        let Some(mob) = self.mobs.get(index) else {
            return;
        };
        let pos = [
            mob.position.x as f64,
            mob.position.y as f64,
            mob.position.z as f64,
        ];
        if let Ok(mut world) = self.world.try_lock() {
            crate::world::game_event::emit(
                &mut world,
                crate::world::game_event::GameEvent::EntityInteract,
                pos,
                crate::world::game_event::GameEventContext::new(sneaking, None),
            );
        }
    }

    /// `TraderLlama.isLeashedToWanderingTrader()` : lama marchand dont la
    /// laisse est tenue par un `WanderingTrader` vivant (support
    /// `LeashHolder::Mob` résolu dans `self.mobs`).
    fn is_trader_llama_leashed_to_wandering_trader(&self, index: usize) -> bool {
        let Some(mob) = self.mobs.get(index) else {
            return false;
        };
        if mob.kind != MobKind::TraderLlama {
            return false;
        }
        let Some(LeashHolder::Mob { uid, .. }) = mob.leash else {
            return false;
        };
        self.mobs
            .iter()
            .any(|m| m.uid == uid && m.kind == MobKind::WanderingTrader && m.is_alive())
    }

    pub fn try_interact_nearest_mob(&mut self) -> bool {
        if !self.game_mode.can_interact() {
            return false;
        }
        let Some(player) = self.player else {
            return false;
        };
        if player.riding.is_some() {
            return false;
        }
        let player_pos = Vector3::new(player.position.x, player.position.y, player.position.z);
        let sneaking = player.sneaking;
        let player_uuid = self
            .java_player_source
            .as_ref()
            .and_then(|p| p.uuid)
            .unwrap_or(villager::LOCAL_PLAYER_UUID);
        let creative = self.game_mode.is_creative_like();
        let reach = if creative { 5.0 } else { breeding::FEED_RANGE };
        let slot = self.inventory.selected_slot();
        let original = self.inventory.slots[slot];
        let mut candidates: Vec<(usize, f32)> = self
            .mobs
            .iter()
            .enumerate()
            .filter(|(_, mob)| !mob.is_dead())
            .filter_map(|(i, mob)| {
                let d2 = (mob.position - player_pos).magnitude2();
                (d2 <= reach * reach).then_some((i, d2))
            })
            .collect();
        candidates.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
        let name_tag_meta = self
            .inventory
            .meta(slot)
            .and_then(|meta| meta.custom_name.clone());
        let is_name_tag = original.item
            && crate::minecraft_data::item_name_by_id(original.id as u32)
                == Some("name_tag");
        for (i, _) in candidates {
            // `NameTagItem.interactLivingEntity` : `ItemStack.hasCustomHoverName`
            // et cible vivante → `setCustomName`, `Mob.setPersistenceRequired`,
            // `shrink(1)` (même en créatif, comme Vanilla) ; `SUCCESS`.
            if is_name_tag {
                if let Some(name) = name_tag_meta.as_deref() {
                    let mob = &mut self.mobs[i];
                    mob.set_custom_name(Some(name.to_string()));
                    mob.persistence_required = true;
                    if self.inventory.slots[slot].count > 1 {
                        self.inventory.slots[slot].count -= 1;
                    } else {
                        self.inventory.slots[slot] = ItemStack::EMPTY;
                    }
                    self.emit_mob_interact_event(i, sneaking);
                    return true;
                }
            }
            // `AbstractHorse.mobInteract`/`Camel.mobInteract` : accroupi sur
            // une monture apprivoisée (chameau toujours apprivoisé) ouvre
            // l'inventaire de la monture avant toute interaction d'item.
            if sneaking
                && !self.mobs[i].baby
                && (self.mobs[i].kind == MobKind::Camel
                    || (crate::entity::mob::is_horse_like(self.mobs[i].kind)
                        && self.mobs[i].horse_tamed))
            {
                let opened = self.open_horse_inventory(i);
                if opened {
                    self.emit_mob_interact_event(i, sneaking);
                }
                return opened;
            }
            // `AbstractHorse.mobInteract` (`!isVehicle && !isBaby` + main
            // vide) : monter un équidé sauvage pour le dompter par ruades
            // (`RunAroundLikeCrazyGoal`, Tick dans `tick_vehicles`).
            if original.is_empty() && !sneaking {
                // `TraderLlama.doPlayerRide` (TraderLlama.java:57-63) : si la
                // laisse est tenue par le `WanderingTrader`, `super.doPlayerRide`
                // n'est pas appelé → la monte consomme l'interaction sans
                // placer le joueur sur le lama.
                if self.is_trader_llama_leashed_to_wandering_trader(i) {
                    self.emit_mob_interact_event(i, sneaking);
                    return true;
                }
                let mob = &self.mobs[i];
                let mountable = matches!(
                    mob.kind,
                    MobKind::Horse
                        | MobKind::Donkey
                        | MobKind::Mule
                        | MobKind::Llama
                        | MobKind::TraderLlama
                ) && !mob.baby
                    && !mob.horse_tamed
                    && mob.health > 0.0;
                if mountable {
                    // `AbstractHorse.doPlayerRide` : setEating(false),
                    // setStanding(false).
                    self.mobs[i].horse_set_eating(false);
                    self.mobs[i].horse_set_standing(false);
                    if let Some(p) = &mut self.player {
                        p.riding = Some(VehicleRef::Horse(i));
                    }
                    self.emit_mob_interact_event(i, sneaking);
                    return true;
                }
            }
            // `Creeper.mobInteract` (Creeper.java:207-221) : briquet ou
            // charge de feu (`#minecraft:creeper_igniters`) allume la mèche
            // (`ignite()` → `DATA_IS_IGNITED`) ; le briquet perd 1 de
            // durabilité, la charge de feu est consommée (même en créatif).
            if self.mobs[i].kind == MobKind::Creeper
                && !original.is_empty()
                && original.item
            {
                let held_name =
                    crate::minecraft_data::item_name_by_id(original.id as u32).unwrap_or("");
                if matches!(held_name, "flint_and_steel" | "fire_charge") {
                    let pos = self.mobs[i].position;
                    let mut sound_rng = self.mobs[i].rng;
                    let pitch = if held_name == "fire_charge" {
                        let a = crate::entity::rand01(&mut sound_rng) as f32;
                        let b = crate::entity::rand01(&mut sound_rng) as f32;
                        1.0 + (a - b) * 0.2
                    } else {
                        0.8 + crate::entity::rand01(&mut sound_rng) as f32 * 0.4
                    };
                    self.mobs[i].rng = sound_rng;
                    let sound = if held_name == "fire_charge" {
                        "item.firecharge.use"
                    } else {
                        "item.flintandsteel.use"
                    };
                    if let Some(a) = &mut self.audio {
                        a.play_named(
                            sound,
                            crate::audio::SoundCategory::Player,
                            [pos.x, pos.y + self.mobs[i].height() * 0.5, pos.z],
                            1.0,
                            pitch,
                        );
                    }
                    self.mobs[i].ignite_creeper();
                    if held_name == "fire_charge" {
                        if self.inventory.slots[slot].count > 1 {
                            self.inventory.slots[slot].count -= 1;
                        } else {
                            self.inventory.slots[slot] = ItemStack::EMPTY;
                        }
                    } else if !creative {
                        let mut rng = self.rng;
                        self.inventory.damage_held_unbreaking(1, &mut rng);
                        self.rng = rng;
                    }
                    self.emit_mob_interact_event(i, sneaking);
                    return true;
                }
            }
            let mut stack = original;
            let outcome = breeding::interact_with_item_ctx(
                &mut self.mobs[i],
                &mut stack,
                player_uuid,
                creative,
                sneaking,
            );
            if outcome.changed() {
                self.inventory.slots[slot] = stack;
                if let Some(cue) = outcome.sound {
                    if let Some(a) = &mut self.audio {
                        // `Bucketable.bucketMobPickup` joue `getPickupSound()` sur
                        // `SoundSource.NEUTRAL` (pas Player) ; les sons d'item
                        // (`item.dye.use`…) restent côté Player.
                        let category = if cue.name.starts_with("item.")
                            && !cue.name.starts_with("item.bucket.")
                        {
                            crate::audio::SoundCategory::Player
                        } else {
                            crate::audio::SoundCategory::Neutral
                        };
                        let mob = &self.mobs[i];
                        a.play_named(
                            cue.name,
                            category,
                            [
                                mob.position.x,
                                mob.position.y + mob.height() * 0.5,
                                mob.position.z,
                            ],
                            cue.volume,
                            cue.pitch,
                        );
                    }
                }
                if let Some(pickup) = outcome.bucket_pickup {
                    // `ItemUtils.createFilledResult` : seau de mob + métadonnées
                    // `BucketTag`, puis `FILLED_BUCKET`.
                    self.apply_filled_result_with_meta(pickup.item_name, pickup.meta);
                }
                self.emit_mob_interact_event(i, sneaking);
                return true;
            }
        }
        false
    }

    /// Le joueur ne traverse pas les mobs : en mouvement, s'il intersecte
    /// l'AABB d'un mob, il est repoussé le long de la plus petite pénétration
    /// horizontale et la composante de vitesse correspondante est annulée.
    /// Joueur **immobile** (poussé par un mob qui avance) : c'est le mob qui
    /// est repoussé — séparation mutuelle façon Vanilla `Entity.push`, qui
    /// évite qu'un mob colle au joueur le fasse dériver sans fin.
    pub fn push_player_out_of_mobs(&mut self) {
        let Some(player) = &mut self.player else {
            return;
        };
        let player_moving = player.velocity.x.abs() + player.velocity.z.abs() > 0.01;
        for mob in &mut self.mobs {
            let m = mob.aabb();
            let p = player.aabb();
            if !p.intersects(&m) {
                continue;
            }
            // Pénétration nécessaire pour pousser le joueur dans chaque
            // direction cardinale (du côté du joueur qui entre dans le mob) :
            //   -X : le bord max du joueur doit sortir du bord min du mob ;
            //   +X : le bord min du joueur doit sortir du bord max du mob.
            // L'ancienne version inversait ces deux paires : elle rapprochait
            // le joueur du centre du mob (« aspiration ») au lieu de le repousser.
            let candidates = [
                (p.max.x - m.min.x, Vector3::new(-1.0, 0.0, 0.0)),
                (m.max.x - p.min.x, Vector3::new(1.0, 0.0, 0.0)),
                (p.max.z - m.min.z, Vector3::new(0.0, 0.0, -1.0)),
                (m.max.z - p.min.z, Vector3::new(0.0, 0.0, 1.0)),
            ];
            let mut best = f32::INFINITY;
            let mut push = Vector3::new(0.0, 0.0, 0.0);
            for (penetration, dir) in candidates {
                if penetration > 0.0 && penetration < best {
                    best = penetration;
                    push = dir * penetration;
                }
            }
            if !best.is_finite() {
                continue;
            }
            if player_moving {
                player.position.x += push.x;
                player.position.z += push.z;
                if push.x != 0.0 {
                    player.velocity.x = 0.0;
                }
                if push.z != 0.0 {
                    player.velocity.z = 0.0;
                }
            } else {
                mob.position.x -= push.x;
                mob.position.z -= push.z;
            }
        }
    }

    /// Fait apparaître 3 mobs (vache, cochon, zombie) devant le spawn quand
    /// `MC_AUTOPLAY` est défini — outil de test du rendu des entités, sans
    /// effet hors de ce mode. **`doMobSpawning` false (défaut) prime** : dans
    /// ce cas les mobs sont retirés (le smoke test vérifie leur disparition).
    pub fn spawn_autoplay_mobs(&mut self, world: &World, origin: Point3<f32>) {
        if std::env::var("MC_AUTOPLAY").is_ok() && self.game_rules.do_mob_spawning() {
            self.mobs = spawn::autoplay_mobs(world, origin, &mut self.rng);
        } else {
            self.mobs.clear();
        }
    }

    /// **Hook villages** : fait apparaître `count` villageois autour de
    /// `center` et réserve leurs POI (lit / établi / cloche) dans `pois`.
    ///
    /// Appelable par l'agent structures après la génération d'un village :
    /// `professions` fixe les métiers dans l'ordre (vide → tirage selon le
    /// biome via [`villager::profession_for_biome`]). Retourne le nombre de
    /// villageois ajoutés. Aucun POI n'est requis : sans POI, ils erront
    /// simplement dans le rayon du village.
    pub fn spawn_village_villagers(
        &mut self,
        center: Vector3<f32>,
        count: usize,
        biome: Option<&str>,
        professions: &[Profession],
        pois: &mut PoiManager,
    ) -> usize {
        let from = Pos::new(
            center.x.floor() as i32,
            center.y.floor() as i32,
            center.z.floor() as i32,
        );
        let mut rng = self.rng;
        for i in 0..count {
            let profession = professions.get(i).copied();
            let mut mob =
                villager::spawn_village_villager(center, 4.0, biome, profession, &mut rng);
            if let Some(state) = mob.villager.as_mut() {
                villager::acquire_pois(state, from, pois);
            }
            self.mobs.push(mob);
        }
        self.rng = rng;
        count
    }

    /// **Villages générés** : instancie les villageois en attente dans le monde
    /// (`World::drain_pending_village_spawns`) et leur réserve les POI du
    /// village (lit/établi/cloche) via [`villager::acquire_pois`].
    ///
    /// Appelé à chaque tick fixe par [`App::update_mobs`] : les chunks chargés
    /// en streaming alimentent la file sans blocage. Les villageois sont
    /// persistants (`MobCategory.Misc` : `Mob::check_despawn` et la purge
    /// `doMobSpawning=false` les conservent) et ne sont jamais dupliqués : la
    /// déduplication par start vit dans [`World`]. Retourne le nombre créé.
    pub fn spawn_pending_village_villagers(&mut self) -> usize {
        let world_arc = self.world.clone();
        let pending = match world_arc.lock() {
            Ok(mut world) => world.drain_pending_village_spawns(),
            Err(_) => return 0,
        };
        if pending.is_empty() {
            return 0;
        }
        let mut rng = self.rng;
        let mut spawned = 0usize;
        let bounds = |v: &crate::world::gen::structure::manager::VillageStartInfo| {
            let b = v.bounds;
            (
                b.min_x as f32 - VILLAGE_RESTORE_RADIUS,
                b.max_x as f32 + VILLAGE_RESTORE_RADIUS,
                b.min_z as f32 - VILLAGE_RESTORE_RADIUS,
                b.max_z as f32 + VILLAGE_RESTORE_RADIUS,
            )
        };
        for village in pending {
            let (bx, by, bz) = village.center;
            let center = Vector3::new(bx as f32 + 0.5, by as f32, bz as f32 + 0.5);
            // Rechargement : les villageois persistés (`entities.json`) sont
            // déjà restaurés à proximité du centre avant cet appel. Ne pas
            // faire apparaître une seconde population worldgen (doublons).
            // Les villageois/zombie-villageois réels des templates
            // (`village/*/villagers/*.nbt`), désormais instanciés par
            // `spawn_pending_structure_entities`, comptent aussi : la
            // population heuristique ne sert que de repli quand aucun n'est
            // présent dans la boîte du village.
            let (min_x, max_x, min_z, max_z) = bounds(&village);
            if self.mobs.iter().any(|mob| {
                let is_villager = mob.villager.is_some()
                    || mob.kind == MobKind::Villager
                    || mob.kind == MobKind::ZombieVillager;
                is_villager
                    && ((mob.position - center).magnitude2()
                        <= VILLAGE_RESTORE_RADIUS * VILLAGE_RESTORE_RADIUS
                        || (mob.position.x >= min_x
                            && mob.position.x <= max_x
                            && mob.position.z >= min_z
                            && mob.position.z <= max_z))
            }) {
                continue;
            }
            let biome = village.biome.as_deref();
            for _ in 0..village.villagers {
                let mut mob = villager::spawn_village_villager(center, 4.0, biome, None, &mut rng);
                if let Some(state) = mob.villager.as_mut() {
                    // Les POI sont des positions **locales moteur** (même
                    // convention que `villager::block_pos`).
                    let from = villager::block_pos(mob.position);
                    if let Ok(mut world) = world_arc.lock() {
                        villager::acquire_pois(state, from, &mut world.pois);
                    }
                }
                self.mobs.push(mob);
                spawned += 1;
            }
        }
        self.rng = rng;
        spawned
    }

    /// `StructureTemplate.fillFromWorld` + `fillEntityList` : capture les
    /// entités vivantes de l'app en `StructureEntityCapture` (position monde
    /// moteur, compound `Entity.save` Java). Les joueurs ne sont pas inclus
    /// (`!(entity instanceof Player)`). Utilisé par SAVE du bloc de structure
    /// (écran et redstone) et par les tests.
    pub fn collect_structure_entity_captures(
        &mut self,
    ) -> Vec<crate::world::gen::structure::template::StructureEntityCapture> {
        use crate::world::gen::structure::template::StructureEntityCapture;
        let mut rng = self.rng;
        let mut out = Vec::new();
        for mob in &self.mobs {
            if mob.is_dead() {
                continue;
            }
            let uuid = mob
                .java_uuid
                .unwrap_or_else(|| crate::entity::new_java_uuid(&mut rng));
            let nbt = match mob
                .java_uuid
                .and_then(|u| self.java_entity_raw.get(&u))
            {
                Some(raw) => crate::world::java_entity::mob_entity_nbt(
                    Some(raw),
                    uuid,
                    mob,
                ),
                None => crate::world::java_entity::new_mob_nbt(uuid, mob),
            };
            out.push(StructureEntityCapture {
                pos: (
                    mob.position.x as f64,
                    mob.position.y as f64,
                    mob.position.z as f64,
                ),
                nbt: crate::world::block_entity::structure::anvil_to_gen(&nbt),
            });
        }
        for item in &self.items {
            let uuid = item
                .java_uuid
                .unwrap_or_else(|| crate::entity::new_java_uuid(&mut rng));
            let raw = item
                .java_uuid
                .and_then(|u| self.java_entity_raw.get(&u));
            let nbt = crate::world::java_entity::item_entity_nbt(raw, uuid, item);
            out.push(StructureEntityCapture {
                pos: (
                    item.position.x as f64,
                    item.position.y as f64,
                    item.position.z as f64,
                ),
                nbt: crate::world::block_entity::structure::anvil_to_gen(&nbt),
            });
        }
        for decoration in &self.worlds.decorations {
            let uuid = decoration
                .uuid()
                .unwrap_or_else(|| crate::entity::new_java_uuid(&mut rng));
            let raw = decoration.uuid().and_then(|u| self.java_entity_raw.get(&u));
            let nbt =
                crate::world::java_entity::decoration_nbt(raw, uuid, decoration);
            let pos = decoration.position();
            out.push(StructureEntityCapture {
                pos: (pos.x as f64, pos.y as f64, pos.z as f64),
                nbt: crate::world::block_entity::structure::anvil_to_gen(&nbt),
            });
        }
        for stand in &self.worlds.armor_stands {
            let uuid = stand
                .uuid
                .unwrap_or_else(|| crate::entity::new_java_uuid(&mut rng));
            let raw = stand.uuid.and_then(|u| self.java_entity_raw.get(&u));
            let nbt = crate::world::java_entity::armor_stand_nbt(raw, uuid, stand);
            out.push(StructureEntityCapture {
                pos: (
                    stand.position.x as f64,
                    stand.position.y as f64,
                    stand.position.z as f64,
                ),
                nbt: crate::world::block_entity::structure::anvil_to_gen(&nbt),
            });
        }
        for boat in &self.worlds.boats {
            let uuid = crate::entity::new_java_uuid(&mut rng);
            let nbt = crate::world::java_entity::boat_entity_nbt(None, uuid, boat);
            out.push(StructureEntityCapture {
                pos: (
                    boat.position.x as f64,
                    boat.position.y as f64,
                    boat.position.z as f64,
                ),
                nbt: crate::world::block_entity::structure::anvil_to_gen(&nbt),
            });
        }
        for cart in &self.worlds.minecarts {
            let uuid = crate::entity::new_java_uuid(&mut rng);
            let nbt =
                crate::world::java_entity::minecart_entity_nbt(None, uuid, cart);
            out.push(StructureEntityCapture {
                pos: (
                    cart.position.x as f64,
                    cart.position.y as f64,
                    cart.position.z as f64,
                ),
                nbt: crate::world::block_entity::structure::anvil_to_gen(&nbt),
            });
        }
        self.rng = rng;
        out
    }

    /// Instancie les créatures initiales de génération de chunk
    /// (`ChunkStatus.SPAWN`, `NaturalSpawner.spawnMobsForChunkGeneration`) :
    /// retire la file du monde et crée chaque `Mob` avec sa position, son lacet,
    /// son âge (`AgeableMob` bébé 5 %, lapin/renard) et sa variante de biome.
    /// Indépendant de `doMobSpawning` (comme la génération Vanilla).
    ///
    /// `World::spawn_initial_mobs_for_chunk` étant déterministe (graine +
    /// coordonnées du chunk), il est rejoué à l'identique quand un chunk est
    /// déchargé puis régénéré ou redécoré (et à chaque rechargement de
    /// sauvegarde native). Pour ne jamais doubler les troupeaux :
    ///   · un chunk déjà peuplé (mob vivant dans le chunk, ou portant
    ///     `initial_spawn_chunk == chunk`) ne reçoit pas un second batch ;
    ///   · les entrées strictement identiques d'un même drain (double
    ///     décoration avant le tick) sont fusionnées.
    pub fn spawn_pending_initial_mobs(&mut self) -> usize {
        let spawns = match self.world.lock() {
            Ok(mut world) => world.drain_pending_initial_mob_spawns(),
            Err(_) => return 0,
        };
        if spawns.is_empty() {
            return 0;
        }
        let mut populated_chunks: std::collections::HashSet<(i32, i32)> =
            std::collections::HashSet::new();
        for mob in &self.mobs {
            if mob.discarded || mob.health <= 0.0 {
                continue;
            }
            if let Some(chunk) = mob.initial_spawn_chunk {
                populated_chunks.insert(chunk);
            }
            populated_chunks.insert(mob_chunk_key(mob.position));
        }
        let mut seen_entries: std::collections::HashSet<(
            usize,
            u32,
            u32,
            u32,
            u32,
        )> = std::collections::HashSet::new();
        let mut rng = self.rng;
        let mut spawned = 0usize;
        for s in spawns {
            let chunk = (
                (s.position.0.floor() as i32).div_euclid(
                    crate::world::chunk::CHUNK_SIZE_X as i32,
                ),
                (s.position.2.floor() as i32).div_euclid(
                    crate::world::chunk::CHUNK_SIZE_Z as i32,
                ),
            );
            let entry_key = (
                s.kind as usize,
                s.position.0.to_bits(),
                s.position.1.to_bits(),
                s.position.2.to_bits(),
                s.yaw.to_bits(),
            );
            if populated_chunks.contains(&chunk) || !seen_entries.insert(entry_key) {
                continue;
            }
            let position = Vector3::new(s.position.0, s.position.1, s.position.2);
            let mut mob = Mob::new(s.kind, position, &mut rng);
            mob.yaw = s.yaw;
            mob.prev_yaw = s.yaw;
            mob.head_yaw = s.yaw;
            mob.prev_head_yaw = s.yaw;
            mob.initial_spawn_chunk = Some(chunk);
            if s.baby {
                mob.set_baby(true);
            }
            if let Some(v) = s.rabbit_variant {
                mob.variants.rabbit = Some(v);
                mob.rabbit_refresh_variant_goals();
            }
            if let Some(v) = s.fox_variant {
                mob.variants.fox = Some(v);
                mob.fox_refresh_target_selector();
            }
            if let Some(v) = s.frog_variant {
                if let Some(st) = mob.frog.as_mut() {
                    st.variant = v;
                }
            }
            self.mobs.push(mob);
            spawned += 1;
        }
        self.rng = rng;
        spawned
    }

    /// Instancie les entités et objets repères des structures générées
    /// (`World::drain_pending_structure_entity_spawns` / `_item_spawns`) :
    ///   · hutte des marais : `witch` + `cat` (`SwampHutPiece`) ;
    ///   · manoir : `evoker` / `vindicator` (`WoodlandMansionPieces`) ;
    ///   · cité de l'End : `shulker` + cadre contenant l'élytre
    ///     (`EndCityPieces.handleDataMarker`) ;
    ///   · monument océanique : `guardian` / `elder_guardian`.
    ///
    /// Les mobs de structure sont persistants (`setPersistenceRequired`) :
    /// UUID Java pour les sauvegardes/export, ou UUID attribué par
    /// `assign_java_uuids_to_new_mobs` dans un monde Java. La position est
    /// déjà en coordonnées monde moteur (`y - min_y`). Déduplication au
    /// rechargement : un mob de même type déjà présent au même endroit est
    /// conservé. Retourne le nombre d'entités créées.
    pub fn spawn_pending_structure_entities(&mut self) -> usize {
        let world_arc = self.world.clone();
        let (spawns, items, template_spawns, template_swamp_hut) = match world_arc.lock() {
            Ok(mut world) => {
                let template_spawns = world.drain_pending_structure_template_spawns();
                let template_swamp_hut: Vec<bool> = template_spawns
                    .iter()
                    .map(|record| {
                        crate::world::custom_spawners::is_in_swamp_hut(
                            &world,
                            record.pos.0.floor() as i32,
                            record.pos.1.floor() as i32,
                            record.pos.2.floor() as i32,
                        )
                    })
                    .collect();
                (
                    world.drain_pending_structure_entity_spawns(),
                    world.drain_pending_structure_item_spawns(),
                    template_spawns,
                    template_swamp_hut,
                )
            }
            Err(_) => return 0,
        };
        if spawns.is_empty() && items.is_empty() && template_spawns.is_empty() {
            return 0;
        }
        let mut rng = self.rng;
        let mut spawned = 0usize;
        let java_world = self.is_java_world();
        // Mobs déjà présents avant ce tick (déduplication au rechargement : deux
        // entités d'un même template peuvent partager la même position, ex.
        // les deux allays de la cage du pillager outpost — elles doivent être
        // créées toutes les deux dans le même lot).
        let preexisting = self.mobs.len();
        for ((x, y, z), kind_name) in spawns {
            let Some(kind) = MobKind::from_name(kind_name) else {
                continue;
            };
            let position = Vector3::new(x as f32 + 0.5, y as f32, z as f32 + 0.5);
            // Rechargement : les entités sauvegardées sont déjà restaurées.
            if self.mobs.iter().any(|mob| {
                !mob.is_dead()
                    && mob.kind == kind
                    && (mob.position - position).magnitude2() < 0.01
            }) {
                continue;
            }
            let mut mob = Mob::new(kind, position, &mut rng);
            if !java_world {
                mob.java_uuid = Some(crate::entity::new_java_uuid(&mut rng));
            }
            self.mobs.push(mob);
            spawned += 1;
        }
        let elytra_id = crate::minecraft_data::item_id_by_name("elytra")
            .and_then(|id| u16::try_from(id).ok());
        for ((x, y, z), item, facing) in items {
            if item != "elytra" {
                continue;
            }
            let Some(item_id) = elytra_id else {
                continue;
            };
            // `EndCityPieces.handleDataMarker("Elytra")` : ItemFrame avec
            // l'élytre (pas un item au sol).
            let already = self.worlds.decorations.iter().any(|dec| {
                matches!(
                    dec,
                    crate::entity::decoration::Decoration::Frame(frame)
                        if frame.tile == [x, y, z]
                            && frame.item.item
                            && frame.item.id == item_id
                )
            });
            if already {
                continue;
            }
            let uuid = Some(crate::entity::new_java_uuid(&mut rng));
            // `EndCityPieces.handleDataMarker` : `ItemFrame` orienté par la
            // rotation de la pièce (`Direction.SOUTH` tourné).
            let face = match facing {
                "north" => crate::world::chunk::Face::North,
                "east" => crate::world::chunk::Face::East,
                "west" => crate::world::chunk::Face::West,
                _ => crate::world::chunk::Face::South,
            };
            let mut frame = crate::entity::decoration::ItemFrame::new(
                [x, y, z],
                face,
                false,
                uuid,
            );
            frame.insert_item(ItemStack {
                id: item_id,
                count: 1,
                item: true,
                ..Default::default()
            });
            frame.ensure_entity_id();
            self.worlds
                .decorations
                .push(crate::entity::decoration::Decoration::Frame(frame));
            spawned += 1;
        }
        // Entités de templates de structures (`StructureTemplate.placeEntities`) :
        // villageois/animaux des villages, igloo, avant-poste, bastion ; et
        // wagonnets de butin des mineshafts (`MinecartChest`). Position exacte
        // et rotation déjà calculées côté worldgen (coordonnées monde moteur).
        for (spawn_index, record) in template_spawns.into_iter().enumerate() {
            let position = Vector3::new(record.pos.0 as f32, record.pos.1 as f32, record.pos.2 as f32);
            let entity_id = record.id.strip_prefix("minecraft:").unwrap_or(&record.id);
            let raw = crate::world::block_entity::structure::gen_to_anvil(&record.nbt);
            if entity_id == "chest_minecart" {
                // Wagonnet de butin (`MineShaftCorridor.createChest` →
                // `MinecartChest.setLootTable(ABANDONED_MINESHAFT, seed)`).
                let loot_table = raw
                    .get("LootTable")
                    .and_then(Tag::as_str)
                    .map(|s| s.strip_prefix("minecraft:").unwrap_or(s).to_string());
                let loot_seed = raw.get("LootTableSeed").and_then(Tag::as_i64).unwrap_or(0);
                // Déduplication au rechargement : un wagonnet déjà présent au
                // même endroit n'est pas recréé.
                let already = self.worlds.minecarts.iter().any(|cart| {
                    cart.kind == crate::world::vehicle::MinecartKind::Chest
                        && (cart.position - position).magnitude2() < 0.01
                });
                if already {
                    continue;
                }
                let mut cart = crate::world::vehicle::Minecart::new(
                    crate::world::vehicle::MinecartKind::Chest,
                    position,
                );
                cart.loot_table = loot_table;
                cart.loot_table_seed = loot_seed;
                self.worlds.minecarts.push(cart);
                spawned += 1;
                continue;
            }
            if entity_id == "armor_stand" {
                let already = self.worlds.armor_stands.iter().any(|stand| {
                    (stand.position - position).magnitude2() < 0.01
                });
                if already {
                    continue;
                }
                // UUID retiré par `placeEntities` : nouvelle entité → nouvel
                // UUID (comme `Entity` Java), nécessaire à la persistance.
                let uuid = if java_world {
                    None
                } else {
                    Some(crate::entity::new_java_uuid(&mut rng))
                };
                let java_entity = crate::world::java::JavaEntity {
                    id: format!("minecraft:{entity_id}"),
                    pos: cgmath::Point3::new(position.x, position.y, position.z),
                    health: raw
                        .get("Health")
                        .and_then(tag_f32_value)
                        .map(|h| h.min(20.0)),
                    item: None,
                    item_meta: None,
                    uuid,
                    raw: raw.clone(),
                };
                if let Some(stand) =
                    crate::world::java_entity::armor_stand_from_java(&java_entity)
                {
                    self.worlds.armor_stands.push(stand);
                    spawned += 1;
                }
                continue;
            }
            // Cadres / tableaux (`HangingEntity`) : la position est déjà en
            // coordonnées moteur ; `TileX/Y/Z` du template n'est pas réécrit
            // par `StructureTemplate.placeEntities` (Vanilla s'appuie sur
            // `moveTo`), on laisse `decoration_from_java` retomber sur
            // `entity.pos` (tuiles retirées du compound cloné).
            if matches!(entity_id, "item_frame" | "glow_item_frame" | "painting") {
                let mut deco_raw = raw.clone();
                if let Tag::Compound(entries) = &mut deco_raw {
                    entries.retain(|(name, _)| {
                        name != "TileX" && name != "TileY" && name != "TileZ"
                    });
                }
                let uuid = if java_world {
                    None
                } else {
                    Some(crate::entity::new_java_uuid(&mut rng))
                };
                let java_entity = crate::world::java::JavaEntity {
                    id: format!("minecraft:{entity_id}"),
                    pos: cgmath::Point3::new(position.x, position.y, position.z),
                    health: None,
                    item: None,
                    item_meta: None,
                    uuid,
                    raw: deco_raw,
                };
                if let Some(decoration) =
                    crate::world::java_entity::decoration_from_java(&java_entity)
                {
                    let already = self.worlds.decorations.iter().any(|dec| {
                        (dec.position() - position).magnitude2() < 0.01
                            && dec.entity_id() == entity_id
                    });
                    if !already {
                        self.worlds.decorations.push(decoration);
                        spawned += 1;
                    }
                }
                continue;
            }
            let Some(kind) = MobKind::from_name(entity_id) else {
                continue;
            };
            // Rechargement : entité déjà restaurée au même endroit.
            if self.mobs[..preexisting].iter().any(|mob| {
                !mob.is_dead()
                    && mob.kind == kind
                    && (mob.position - position).magnitude2() < 0.01
            }) {
                continue;
            }
            let mut mob = Mob::new(kind, position, &mut rng);
            // Variantes/équipement/âge/état de reproduction du NBT du template
            // (villageois, chat, cheval, mouton, piglins, zombie-villageois…).
            crate::world::java_entity::apply_variant_nbt(&raw, &mut mob);
            // `StructureTemplate.placeEntities` → `Mob.finalizeSpawn(...,
            // STRUCTURE, ...)` quand `StructurePlaceSettings.shouldFinalizeEntities()`
            // est vrai (pièces jigsaw `SinglePoolElement`) : variantes
            // aléatoires `Horse`/`Sheep`/`Cat`, `Villager.assignProfessionWhenSpawned`.
            if record.finalize_spawn {
                let in_swamp_hut = template_swamp_hut
                    .get(spawn_index)
                    .copied()
                    .unwrap_or(false);
                finalize_structure_mob(&raw, &mut mob, &mut rng, in_swamp_hut);
            }
            if let Some(health) = raw.get("Health").and_then(tag_f32_value) {
                mob.health = health.min(mob.max_health()).max(0.0);
            }
            if let Some(motion) = raw.get("Motion").and_then(Tag::as_list) {
                let axis = |i: usize| match motion.get(i) {
                    Some(Tag::Double(v)) => Some(*v as f32),
                    Some(Tag::Float(v)) => Some(*v),
                    _ => None,
                };
                if let (Some(x), Some(y), Some(z)) = (axis(0), axis(1), axis(2)) {
                    mob.velocity = Vector3::new(x, y, z);
                }
            }
            if let Some(on_ground) = raw.get("OnGround").and_then(Tag::as_i8) {
                mob.on_ground = on_ground != 0;
            }
            // Java stocke le yaw monde ; le moteur ajoute +90 à l'affichage
            // (`JavaEntity` : `java_yaw_to_engine`).
            let yaw = crate::world::java_entity::java_yaw_to_engine(record.yaw);
            mob.yaw = yaw;
            mob.prev_yaw = yaw;
            mob.head_yaw = yaw;
            mob.prev_head_yaw = yaw;
            mob.head_pitch = record.pitch;
            mob.prev_head_pitch = record.pitch;
            // Villageois : état complet (`VillagerData` type/profession/niveau,
            // Xp, offres, potins) ; la profession `minecraft:none` retombe sur
            // `farmer` (limitation `Profession` moteur, documentée).
            if kind == MobKind::Villager {
                let mut state = villager::state_from_java(&raw, position, &mut rng);
                if record.finalize_spawn {
                    // `Villager.finalizeSpawn(..., STRUCTURE, ...)` :
                    // `assignProfessionWhenSpawned = true`.
                    state.assign_profession_when_spawned = true;
                }
                mob.villager = Some(state);
            }
            if !java_world {
                mob.java_uuid = Some(crate::entity::new_java_uuid(&mut rng));
            }
            // POI du village : le villageois de template réserve lit/établi/
            // cloche comme les villageois d'`App::spawn_pending_village_villagers`.
            if let Some(state) = mob.villager.as_mut() {
                let from = villager::block_pos(position);
                if let Ok(mut world) = world_arc.lock() {
                    villager::acquire_pois(state, from, &mut world.pois);
                }
            }
            self.mobs.push(mob);
            spawned += 1;
        }
        self.rng = rng;
        spawned
    }

    /// Libère les tickets POI de tous les villageois (déchargement d'un
    /// village, conversion, arrêt propre). Retourne le nombre de tickets
    /// libérés. Les villageois restent dans `self.mobs`.
    pub fn release_villager_pois(&mut self, pois: &mut PoiManager) -> usize {
        self.mobs
            .iter_mut()
            .filter_map(|mob| mob.villager.as_mut())
            .map(|state| villager::release_pois(state, pois))
            .sum()
    }

    /// Instancie les entités sauvegardées d'un monde Java (M2) : mobs connus
    /// (`MobKind::from_name`), items au sol (avec `ItemMeta`), entités
    /// `Villager`/boss, bateaux et wagonnets (inventaire Java conservé). Le
    /// bouchon de pêche et les entités inconnues ne sont pas simulés : leur
    /// NBT brut est enregistré pour être réémis à l'identique à l'export
    /// (aucun doublon, aucun retrait).
    pub fn spawn_java_entities(&mut self, entities: &[crate::world::java::JavaEntity]) {
        let mobs_before = self.mobs.len();
        let items_before = self.items.len();
        for entity in entities {
            if entity.id == "minecraft:item" {
                let Some((name, count)) = &entity.item else {
                    continue;
                };
                // Anvil préfixe les ids (`minecraft:azalea`) ; le registre
                // Prismarine attend le nom sans namespace.
                let lookup = name.strip_prefix("minecraft:").unwrap_or(name);
                let Some(item_id) = crate::minecraft_data::item_id_by_name(lookup)
                    .and_then(|id| u16::try_from(id).ok())
                else {
                    // Item inconnu du registre : on préserve son NBT brut
                    // plutôt que de le retirer du monde à l'export.
                    if let Some(uuid) = entity.uuid {
                        self.java_entity_raw
                            .entry(uuid)
                            .or_insert_with(|| entity.raw.clone());
                    }
                    continue;
                };
                let block_id = crate::minecraft_data::id_by_name(lookup).unwrap_or(0);
                let mut item =
                    ItemEntity::spawn_item(item_id, block_id, *count, 0, 0, 0, &mut self.rng);
                item.position = Vector3::new(entity.pos.x, entity.pos.y, entity.pos.z);
                item.prev_position = item.position;
                item.velocity = raw_f64s(entity.raw.get("Motion"))
                    .map(|m| Vector3::new(m[0] as f32, m[1] as f32, m[2] as f32))
                    .unwrap_or_else(|| Vector3::new(0.0, 0.0, 0.0));
                item.age = entity
                    .raw
                    .get("Age")
                    .and_then(|t| t.as_i16())
                    .map(i32::from)
                    .unwrap_or(0);
                item.pickup_delay = entity
                    .raw
                    .get("PickupDelay")
                    .and_then(|t| t.as_i16())
                    .map(i32::from)
                    .unwrap_or(10);
                item.health = entity
                    .raw
                    .get("Health")
                    .and_then(|t| t.as_i16())
                    .map(i32::from)
                    .unwrap_or(crate::entity::ITEM_DEFAULT_HEALTH);
                // `Entity.readAdditionalSaveData` : `Fire` (Short) → ticks
                // restants ; absent = `-1` (pas en feu).
                item.remaining_fire_ticks = entity
                    .raw
                    .get("Fire")
                    .and_then(|t| t.as_i16().map(i32::from).or_else(|| t.as_i32()))
                    .map(|f| if f > 0 { f } else { -1 })
                    .unwrap_or(-1);
                item.on_ground = entity
                    .raw
                    .get("OnGround")
                    .and_then(|t| t.as_i8())
                    .map(|v| v != 0)
                    .unwrap_or(true);
                item.java_uuid = entity.uuid;
                // `ItemEntity.readAdditionalSaveData` : `Owner` (UUID de la
                // cible de fusion/ramassage ; distinct de `Thrower`).
                item.target = entity
                    .raw
                    .get("Owner")
                    .and_then(crate::world::java_entity::uuid_from_nbt);
                // Métadonnées typées (`ItemMeta`) : enchantements/nom/dégâts/
                // trim, le NBT brut reste la source de vérité pour l'export.
                item.meta = entity.item_meta.clone();
                // Conserve le compound d'entité d'origine (champs inconnus de
                // l'`ItemStack` inclus) pour un export lossless.
                if let Some(uuid) = entity.uuid {
                    self.java_entity_raw
                        .entry(uuid)
                        .or_insert_with(|| entity.raw.clone());
                }
                self.items.push(item);
            } else if let Some(decoration) =
                crate::world::java_entity::decoration_from_java(entity)
            {
                if let Some(uuid) = entity.uuid {
                    self.java_entity_raw
                        .entry(uuid)
                        .or_insert_with(|| entity.raw.clone());
                }
                self.worlds.decorations.push(decoration);
            } else if let Some(stand) =
                crate::world::java_entity::armor_stand_from_java(entity)
            {
                if let Some(uuid) = entity.uuid {
                    self.java_entity_raw
                        .entry(uuid)
                        .or_insert_with(|| entity.raw.clone());
                }
                self.worlds.armor_stands.push(stand);
            } else if let Some(kind) = MobKind::from_name(&entity.id) {
                let mut mob = Mob::new(
                    kind,
                    Vector3::new(entity.pos.x, entity.pos.y, entity.pos.z),
                    &mut self.rng,
                );
                // Variantes/équipement Java (chat, cheval, armure, main…).
                crate::world::java_entity::apply_variant_nbt(&entity.raw, &mut mob);
                // Timers d'IA persistants (`AngerTime`, `Fuse`/`ignited`).
                mob.apply_goal_nbt(&entity.raw);
                // Laisse (`Leash` : UUID joueur ou X/Y/Z du nœud).
                mob.apply_leash_nbt(&entity.raw);
                if let Some(health) = entity.health {
                    mob.health = health;
                }
                // Java stocke le yaw monde ; le moteur ajoute +90 à l'affichage.
                if let Some(rot) = raw_f32s(entity.raw.get("Rotation")) {
                    mob.yaw = rot[0] + 90.0;
                    mob.head_yaw = mob.yaw;
                    mob.head_pitch = rot[1];
                }
                if let Some(motion) = raw_f64s(entity.raw.get("Motion")) {
                    mob.velocity =
                        Vector3::new(motion[0] as f32, motion[1] as f32, motion[2] as f32);
                }
                if let Some(on_ground) = entity.raw.get("OnGround").and_then(|t| t.as_i8()) {
                    mob.on_ground = on_ground != 0;
                }
                if let Some(age) = entity.raw.get("Age").and_then(|t| t.as_i16()) {
                    if age < 0 {
                        mob.baby = true;
                        mob.baby_age = (-age as i32).max(1);
                    } else {
                        mob.baby = false;
                        mob.baby_age = 0;
                        mob.breed_cooldown = age as i32;
                    }
                }
                if let Some(in_love) = entity.raw.get("InLove").and_then(|t| t.as_i16()) {
                    mob.in_love = in_love as i32;
                }
                if let Some(size) = entity.raw.get("Size").and_then(|t| t.as_i32()) {
                    mob.size = size.clamp(1, 127);
                }
                // `Slime.readAdditionalSaveData` (Slime.java:105-106) :
                // `wasOnGround = getBoolean("wasOnGround")`.
                if let Some(st) = mob.slime.as_mut() {
                    if let Some(was) = entity.raw.get("wasOnGround").and_then(|t| t.as_i8()) {
                        st.was_on_ground = was != 0;
                    }
                }
                // Villageois importé : métier/niveau/XP lus depuis
                // `VillagerData` (les offres sont régénérées, le NBT brut
                // reste intact pour l'export).
                if kind == MobKind::Villager {
                    let mut state = villager::state_from_java(
                        &entity.raw,
                        mob.position,
                        &mut self.rng,
                    );
                    // Joueur Java importé : ses potins sont rangés sous son
                    // UUID réel (`Villager.getPlayerReputation`).
                    if let Some(uuid) = self.java_player_source.as_ref().and_then(|p| p.uuid) {
                        state.set_player_uuid(uuid);
                    }
                    mob.villager = Some(state);
                }
                mob.java_uuid = entity.uuid;
                self.mobs.push(mob);
            } else if let Some(boat) = crate::world::java_entity::boat_from_java(entity) {
                // Bateau (simple ou à coffre) : état runtime pour la physique,
                // la montée et l'inventaire ; le NBT brut reste suivi pour
                // l'export (`boat_entity_nbt` y réécrit l'inventaire).
                if let Some(uuid) = entity.uuid {
                    self.java_entity_raw
                        .entry(uuid)
                        .or_insert_with(|| entity.raw.clone());
                }
                self.worlds.boats.push(boat);
            } else if let Some(cart) =
                crate::world::java_entity::minecart_from_java(entity)
            {
                // Wagonnet : même traitement (inventaire coffre/entonnoir/four).
                if let Some(uuid) = entity.uuid {
                    self.java_entity_raw
                        .entry(uuid)
                        .or_insert_with(|| entity.raw.clone());
                }
                self.worlds.minecarts.push(cart);
            } else {
                // Entité non simulée mais persistante (bouchon de pêche,
                // entité de mod) : on conserve son NBT brut pour que l'export
                // la réémette à l'identique. Aucun état runtime n'est créé,
                // donc aucune duplication.
                if let Some(uuid) = entity.uuid {
                    self.java_entity_raw
                        .entry(uuid)
                        .or_insert_with(|| entity.raw.clone());
                }
            }
        }
        self.resolve_mob_leash_holders();
        eprintln!(
            "[JAVA] entités instanciées : {} mobs, {} items",
            self.mobs.len() - mobs_before,
            self.items.len() - items_before
        );
    }

    /// Le monde courant est-il un monde Java 1.20.1 importé ? Sert à décider si
    /// les nouveaux mobs doivent recevoir un UUID Java.
    pub fn is_java_world(&self) -> bool {
        let Some(dir) = self.world_dir.as_deref() else {
            return false;
        };
        self.world_saves
            .iter()
            .any(|s| s.dir.as_str() == dir && s.is_java())
            || crate::saves::is_java_world(dir)
    }

    /// Résout les laisses de mobs vers des entités mobiles :
    ///   · un `Leash.UUID` Java importé est d'abord lu comme
    ///     `LeashHolder::Player { uuid }` (le tag NBT ne distingue pas le type
    ///     du support) ; si l'UUID correspond au `java_uuid` d'un mob chargé
    ///     (et pas à l'UUID du joueur importé), il devient
    ///     `LeashHolder::Mob { uid, uuid }` (ex. lama marchand → marchand
    ///     errant) ;
    ///   · l'UUID Java d'un support `Mob` est mis à jour depuis le mob porteur
    ///     quand il vient d'être attribué (`assign_java_uuids_to_new_mobs`),
    ///     pour que l'export `Leash.UUID` soit exact.
    pub(crate) fn resolve_mob_leash_holders(&mut self) {
        use std::collections::HashMap;
        let player_uuid = self.java_player_source.as_ref().and_then(|p| p.uuid);
        let mut by_uuid: HashMap<[i32; 4], u64> = HashMap::new();
        let mut by_uid: HashMap<u64, [i32; 4]> = HashMap::new();
        for mob in &self.mobs {
            if let Some(uuid) = mob.java_uuid {
                by_uuid.entry(uuid).or_insert(mob.uid);
                by_uid.insert(mob.uid, uuid);
            }
        }
        for mob in &mut self.mobs {
            if let Some(holder) = mob.leash {
                match holder {
                    LeashHolder::Player { uuid: Some(uuid) }
                        if Some(uuid) != player_uuid =>
                    {
                        if let Some(&uid) = by_uuid.get(&uuid) {
                            mob.leash = Some(LeashHolder::Mob {
                                uid,
                                uuid: Some(uuid),
                            });
                        }
                    }
                    LeashHolder::Mob { uid, uuid: None } => {
                        if let Some(&uuid) = by_uid.get(&uid) {
                            mob.leash = Some(LeashHolder::Mob {
                                uid,
                                uuid: Some(uuid),
                            });
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// Attribue un UUID Java + un template NBT aux mobs **natifs** apparus
    /// pendant une partie Java (`/summon`, reproduction, œufs), pour qu'ils
    /// soient exportés (`new_mob_nbt`). Sans effet dans un monde natif : un UUID
    /// Java protégerait le mob du déséspawn (`Mob::check_despawn`) et de la
    /// purge `doMobSpawning=false`.
    pub fn assign_java_uuids_to_new_mobs(&mut self) {
        if !self.is_java_world() {
            return;
        }
        let mut rng = self.rng;
        let mut created: Vec<([i32; 4], Tag)> = Vec::new();
        for mob in &mut self.mobs {
            if mob.java_uuid.is_some() {
                continue;
            }
            let uuid = crate::world::java_entity::new_mob_uuid(&mut rng);
            mob.java_uuid = Some(uuid);
            let mut nbt = crate::world::java_entity::new_mob_nbt(uuid, mob);
            // Timers d'IA Vanilla (`AngerTime`, `Fuse`/`ignited`) : conservés
            // dans le template pour un export Java fidèle.
            mob.write_goal_nbt(&mut nbt);
            created.push((uuid, nbt));
        }
        self.rng = rng;
        for (uuid, nbt) in created {
            self.java_entity_raw.insert(uuid, nbt);
        }
        self.resolve_mob_leash_holders();
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Intégration gameplay : boss, raids, véhicules, pêche
// ─────────────────────────────────────────────────────────────────────────────
//
// Tous ces systèmes sont avancés par [`App::update_mobs`] (un pas = 20 Hz,
// `app/frame.rs` n'appelle que ce point d'entrée). Les modules `entity::boss`,
// `world::raid`, `world::vehicle` et `world::fishing` restent purs : ils ne
// voient ni `World`, ni `App`, ni le rendu. Ce bloc est la seule couche de
// câblage, et n'ajoute aucun élément d'interface.

/// Rayon (blocs) dans lequel un villageois persisté empêche la re-création de
/// la population worldgen d'un village au rechargement.
const VILLAGE_RESTORE_RADIUS: f32 = 32.0;

/// Identifiant du joueur local dans `Raid.heroesOfTheVillage` : moteur solo,
/// un seul joueur peut être crédité (`Raider.die` → `addHeroOfTheVillage`).
const LOCAL_PLAYER_HERO_ID: u64 = 0;

impl App {
    /// PV des boss actifs, pour un futur HUD (`BossBar`).
    pub fn boss_health_bars(&self) -> Vec<(String, f32, f32)> {
        let player_pos = self
            .player
            .as_ref()
            .map(|p| Vector3::new(p.position.x, p.position.y, p.position.z));
        let fight = self.worlds.end_fight.as_ref();
        let mut bars: Vec<(String, f32, f32)> = Vec::new();
        for runtime in &self.worlds.bosses {
            match &runtime.boss {
                Boss::Dragon(_) => {
                    // `EndDragonFight.dragonEvent` (`ServerBossEvent`) :
                    // visible tant que `!dragonKilled`, joueur dans les 192
                    // blocs de `(origin.x, 128 + origin.y, origin.z)`.
                    // (Couleur rose, musique et brouillard de monde : le HUD
                    // `draw_boss_bars` n'expose pas encore ces champs.)
                    if let Some(fight) = fight {
                        if fight.dragon_killed {
                            continue;
                        }
                    }
                    let Some(pos) = player_pos else {
                        continue;
                    };
                    let origin = fight.map(|f| f.origin).unwrap_or([0, 0, 0]);
                    let center = Vector3::new(
                        origin[0] as f32,
                        (origin[1] + DRAGON_SPAWN_Y) as f32,
                        origin[2] as f32,
                    );
                    if (pos - center).magnitude2() > 192.0 * 192.0 {
                        continue;
                    }
                    bars.push((
                        "Ender Dragon".to_string(),
                        runtime.boss.health(),
                        runtime.boss.max_health(),
                    ));
                }
                Boss::Wither(_) => {
                    bars.push((
                        "Wither".to_string(),
                        runtime.boss.health(),
                        runtime.boss.max_health(),
                    ));
                }
            }
        }
        // `Raid.raidEvent` (`ServerBossEvent`, rouge / NOTCHED_10) : la barre
        // de raid est exposée comme une barre de boss à 100 points.
        // La barre reste visible pendant les 600 ticks de célébration d'un
        // raid terminé (`Raid.stop()` la masque, `remove_finished` le retire).
        let mut raids: Vec<_> = self.worlds.raids.raids().values().collect();
        raids.sort_by_key(|r| (r.center.x, r.center.y, r.center.z));
        for raid in raids {
            let bar = raid.boss_bar();
            if bar.visible {
                bars.push((bar.name, bar.progress * 100.0, 100.0));
            }
        }
        bars
    }

    /// `WitherBoss.customServerAiStep` (`destroyBlocksTick == 0`) :
    /// parcourt `x/z ∈ [floor(x)−1, floor(x)+1]`, `y ∈ [floor(y),
    /// floor(y)+3]`, détruit chaque bloc non-air hors `WITHER_IMMUNE` avec
    /// `level.destroyBlock(pos, true, wither)` (butin et contenus de block
    /// entities sous `doTileDrops`), puis joue `entity.wither.break_block`
    /// (`levelEvent(1022)`, volume 2,0, pitch
    /// `1 + (rand − rand) × 0,2`).
    fn wither_destroy_blocks(&mut self, center: Vector3<f32>, rng: &mut u32) -> bool {
        let base_x = center.x.floor() as i32;
        let base_y = center.y.floor() as i32;
        let base_z = center.z.floor() as i32;
        let do_tile_drops = self.game_rules.get("doTileDrops") != 0;
        let mut destroyed: Vec<((i32, i32, i32), u16, u16, Option<(i32, i32, i32)>)> =
            Vec::new();
        if let Ok(mut world) = self.world.lock() {
            let air =
                crate::world::block::default_state(crate::world::chunk::BLOCK_AIR);
            for dx in -1..=1 {
                for dz in -1..=1 {
                    for dy in 0..=3 {
                        let (x, y, z) = (base_x + dx, base_y + dy, base_z + dz);
                        let state = world.get_state_world(x, y, z);
                        if crate::world::block::is_air_state(state) {
                            continue;
                        }
                        let block = crate::world::block::block_of_state(state);
                        if crate::world::gen::tags::is_in_tag(
                            "minecraft:wither_immune",
                            block,
                        ) {
                            continue;
                        }
                        let partner = if crate::world::block_entity::chest::is_chest_block(
                            block,
                        ) {
                            crate::world::block_entity::chest::find_partner(
                                (x, y, z),
                                |ax, ay, az| world.get_block_world(ax, ay, az),
                            )
                        } else {
                            None
                        };
                        // `Level.destroyBlock` : retrait sans condition de
                        // butin (les drops sont tirés ci-dessous).
                        world.set_state_world(x, y, z, air);
                        destroyed.push(((x, y, z), block, state, partner));
                    }
                }
            }
        }
        if destroyed.is_empty() {
            return false;
        }
        // `levelEvent(1022, blockPosition, 0)` : son `entity.wither.break_block`
        // (source hostile, volume 2,0, pitch (rand − rand) × 0,2 + 1).
        let pitch =
            (crate::entity::rand01(rng) - crate::entity::rand01(rng)) * 0.2 + 1.0;
        if let Some(a) = &mut self.audio {
            a.play_named(
                "entity.wither.break_block",
                crate::audio::SoundCategory::Hostile,
                [center.x, center.y + 1.0, center.z],
                2.0,
                pitch,
            );
        }
        for (pos, block, state, partner) in destroyed {
            if !do_tile_drops {
                // `destroyBlock(..., false)` : le block entity est retiré sans
                // larguer son contenu.
                crate::world::block_entity::forget(pos);
                crate::container::brewing::clear_state(pos);
                continue;
            }
            let is_shulker =
                crate::world::block_entity::shulker_box::is_shulker_box_block(block);
            if is_shulker {
                // `ShulkerBoxBlock.getDrops` : la boîte tombe avec son contenu
                // dans `BlockEntityTag.Items` (pas de second drop de table).
                self.drop_contents(pos, block);
                continue;
            }
            self.drop_contents_with_partner(pos, partner);
            for spawn in crate::app::gameplay::resolve_block_drops_state(
                block, state, None, rng,
            ) {
                let ent = ItemEntity::spawn_item(
                    spawn.item_id,
                    spawn.block_id,
                    spawn.count,
                    pos.0,
                    pos.1,
                    pos.2,
                    rng,
                );
                self.items.push(ent);
            }
        }
        true
    }

    /// Attache un boss runtime aux mobs `EnderDragon`/`Wither` qui n'en ont
    /// pas encore, puis avance chaque boss d'un tick.
    ///
    /// Le `Mob` reste la représentation rendue : sa position et ses PV sont
    /// synchronisés depuis le modèle de boss. Un dragon/wither invoqué via
    /// `/summon` est donc automatiquement piloté, sans seconde entité.
    pub fn tick_bosses(&mut self) {
        let mut rng = self.rng;

        // 0) Combat de l'End (`EndDragonFight`) : créé à la première visite,
        // puis tické comme `ServerLevel.tick` (cristaux, respawn, portail).
        let dimension = self
            .world
            .lock()
            .ok()
            .map(|world| world.dimension)
            .unwrap_or(crate::world::gen::dimension::Dimension::Overworld);
        let is_end = dimension == crate::world::gen::dimension::Dimension::End;
        if is_end && self.worlds.end_fight.is_none() {
            let has_dragon = self
                .mobs
                .iter()
                .any(|mob| mob.kind == MobKind::EnderDragon && !mob.is_dead());
            let fight_result = self.world.lock().ok().map(|world| {
                let seed = world.generator.seed();
                let origin_y = crate::world::gen::with_world_gen_dim(
                    seed,
                    crate::world::gen::dimension::Dimension::End,
                    |generator| generator.end_podium_y(),
                )
                .unwrap_or(64);
                let portal_location = [0, origin_y, 0];
                let spikes = crate::world::gen::chunk_gen::end_spikes(seed)
                    .into_iter()
                    .map(|spike| {
                        FightSpike::new(
                            spike.center_x,
                            spike.center_z,
                            spike.height,
                            spike.radius,
                            spike.guarded,
                        )
                    })
                    .collect();
                // `scanState` : `hasActiveExitPortal()` + indices de mise à
                // mort antérieure. Le générateur Rust pose le podium **actif**
                // dès la génération (`chunk_gen::place_end_exit_podium`, écart
                // documenté) alors que Vanilla le crée inactif ; un podium
                // actif sans œuf ni passerelle est donc traité comme neuf puis
                // normalisé inactif (`spawnExitPortal(false)`).
                let egg_id = crate::minecraft_data::id_by_name("dragon_egg").unwrap_or(0);
                let has_egg = crate::world::block::block_of_state(
                    world.get_state_world(0, origin_y + crate::entity::boss::DRAGON_EGG_HEIGHT, 0),
                ) == egg_id;
                let gateway_id = crate::world::block::portal::end_gateway_block_id();
                let has_gateway = (0..crate::entity::boss::GATEWAY_COUNT as i32).any(|i| {
                    let angle = 2.0
                        * (-std::f64::consts::PI
                            + 0.157_079_632_679_489_66 * i as f64);
                    let x = (crate::entity::boss::GATEWAY_DISTANCE * angle.cos()).floor() as i32;
                    let z = (crate::entity::boss::GATEWAY_DISTANCE * angle.sin()).floor() as i32;
                    crate::world::block::block_of_state(world.get_state_world(x, 75, z))
                        == gateway_id
                });
                let active_portal =
                    end_fight_has_active_exit_portal(&world, portal_location);
                let has_active_exit_portal = active_portal && (has_egg || has_gateway);
                let mut fight = DragonFight::new(seed, [0, 0, 0], portal_location, spikes);
                let mut events = fight.scan_state(has_active_exit_portal, has_dragon);
                if active_portal && !has_active_exit_portal {
                    events.insert(0, FightEvent::SpawnExitPortal { active: false });
                }
                (fight, events)
            });
            if let Some((fight, events)) = fight_result {
                self.worlds.end_fight = Some(fight);
                self.apply_fight_events(events);
            }
        }
        if is_end {
            let events = self
                .worlds
                .end_fight
                .as_mut()
                .map(DragonFight::tick)
                .unwrap_or_default();
            self.apply_fight_events(events);
            // `EndCrystal.tick` : si le combat existe et que le bloc du cristal
            // est de l'air, `setBlockAndUpdate(blockpos, BaseFireBlock.getState)`.
            let crystal_positions: Vec<[i32; 3]> = self
                .worlds
                .end_fight
                .as_ref()
                .map(|fight| {
                    fight
                        .crystals
                        .iter()
                        .filter(|c| c.alive)
                        .map(|c| c.block_position())
                        .collect()
                })
                .unwrap_or_default();
            if !crystal_positions.is_empty() {
                if let Ok(mut world) = self.world.lock() {
                    for pos in crystal_positions {
                        if crate::world::block::is_air_state(
                            world.get_state_world(pos[0], pos[1], pos[2]),
                        ) {
                            crate::world::block::place_fire_at(
                                &mut world,
                                (pos[0], pos[1], pos[2]),
                            );
                        }
                    }
                }
            }
        }
        // Cristaux vivants fournis au modèle du dragon (`checkCrystals`).
        let fight_crystals = if is_end {
            self.worlds
                .end_fight
                .as_ref()
                .map(DragonFight::active_crystals)
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        // `EndDragonFight.getCrystalsAlive()` (cristaux des piliers seulement)
        // pour `DragonHoldingPatternPhase.findNewTarget`.
        let fight_crystals_alive = if is_end {
            self.worlds
                .end_fight
                .as_ref()
                .map(|fight| fight.crystals_alive)
        } else {
            None
        };

        // 1) Attache les nouveaux boss (ids stables dans `Mob::boss_id`).
        let mut next_id = self.worlds.next_boss_id;
        let mut new_bosses: Vec<BossRuntime> = Vec::new();
        let fight_previously_killed = self
            .worlds
            .end_fight
            .as_ref()
            .map(DragonFight::has_previously_killed_dragon)
            .unwrap_or(false);
        for mob in self.mobs.iter_mut() {
            if mob.boss_id.is_some() || !is_boss_kind(mob.kind) {
                continue;
            }
            let seed = crate::entity::rand_int(&mut rng, u32::MAX - 1) + 1;
            let boss = match mob.kind {
                MobKind::EnderDragon => Boss::Dragon(EnderDragon::new(mob.position, seed)),
                MobKind::Wither => Boss::Wither(Wither::new(mob.position, seed)),
                _ => continue,
            };
            // La santé déjà entamée du mob (import Java) sert de point de départ.
            let boss = match boss {
                Boss::Dragon(mut d) => {
                    d.set_health(mob.health);
                    if is_end && fight_previously_killed {
                        d.set_xp_reward(DRAGON_RESPAWN_XP);
                    } else if !is_end {
                        // `tickDeath` : `i = 500` si `dragonFight == null`.
                        d.set_xp_reward(DRAGON_RESPAWN_XP);
                    } else {
                        d.set_xp_reward(crate::entity::boss::DRAGON_FIRST_KILL_XP);
                    }
                    if is_end {
                        if let Some(fight) = self.worlds.end_fight.as_mut() {
                            let uuid = fight
                                .get_dragon_uuid()
                                .or(mob.java_uuid)
                                .unwrap_or_else(|| crate::entity::new_java_uuid(&mut rng));
                            mob.java_uuid = Some(uuid);
                            fight.set_dragon_uuid(Some(uuid));
                            fight.ticks_since_dragon_seen = 0;
                        }
                    }
                    Boss::Dragon(d)
                }
                Boss::Wither(mut w) => {
                    w.set_health(mob.health);
                    Boss::Wither(w)
                }
            };
            let id = next_id;
            next_id = next_id.wrapping_add(1);
            mob.boss_id = Some(id);
            new_bosses.push(BossRuntime {
                id,
                last_phase: boss.phase(),
                boss,
            });
        }
        self.worlds.next_boss_id = next_id;
        self.worlds.bosses.extend(new_bosses);
        self.rng = rng;

        // 2) Tick des boss, avec la cible joueur (si à portée/visible).
        let player_pos = self
            .player
            .map(|p| Vector3::new(p.position.x, p.position.y, p.position.z));
        let targetable = self.game_mode.targetable();
        let invulnerable = self.game_mode.is_invulnerable();
        let mut runtimes = std::mem::take(&mut self.worlds.bosses);
        let mut projectiles = std::mem::take(&mut self.worlds.boss_projectiles);
        let mut sounds: Vec<(BossSound, Vector3<f32>)> = Vec::new();
        let mut boss_particles: Vec<(BossParticleKind, Vector3<f32>, Vector3<f32>)> = Vec::new();
    // `EnderDragon.checkWalls` → `levelEvent(2008, pos, 0)` : particules
    // `EXPLOSION` (`ExplodeParticle`) aux positions tirées pendant la casse.
    let mut dragon_wall_explosions: Vec<Vector3<f32>> = Vec::new();
        let mut xp_drops: Vec<(i32, Vector3<f32>)> = Vec::new();
        let mut item_drops: Vec<(BossItem, Vector3<f32>)> = Vec::new();
        let mut explosions: Vec<(Vector3<f32>, f32)> = Vec::new();
        let mut newly_dead: Vec<u32> = Vec::new();
        let mut fight_death_events: Vec<FightEvent> = Vec::new();
        let mut max_projectiles = 64;
        let mob_loot = self.game_rules.get("doMobLoot") != 0;
        let mob_griefing = self.game_rules.get("mobGriefing") != 0;

        for runtime in runtimes.iter_mut() {
            let mob_index = self
                .mobs
                .iter()
                .position(|mob| mob.boss_id == Some(runtime.id));
            let Some(index) = mob_index else {
                // Le mob a été retiré (purge, désépawn, mort) : le runtime suit.
                newly_dead.push(runtime.id);
                continue;
            };

            // PV du mob → modèle (les coups reçus via `attack_mob`/projectiles
            // passent par `Mob::health`). Le modèle reste la référence.
            {
                let mob_health = self.mobs[index].health;
                if mob_health < runtime.boss.health() {
                    runtime.boss.apply_host_health(mob_health);
                }
            }

            let boss_pos = self.mobs[index].position;
            let mob_uuid = self.mobs[index].java_uuid;
            let is_dragon = matches!(runtime.boss, Boss::Dragon(_));
            let target = match player_pos {
                Some(pos) if targetable && (pos - boss_pos).magnitude2() <= 128.0 * 128.0 => {
                    Some(BossTarget::new(pos))
                }
                _ => None,
            };
            // `DragonDeathPhase` : cible = `Vec3.atBottomCenterOf(
            // getHeightmapPos(MOTION_BLOCKING, EndPodiumFeature.getLocation(
            // fightOrigin)))` — calculée depuis le monde réel.
            let podium = if is_dragon {
                let origin = self
                    .worlds
                    .end_fight
                    .as_ref()
                    .map(|fight| fight.origin)
                    .unwrap_or([0, 0, 0]);
                self.world.lock().ok().and_then(|world| {
                    motion_blocking_heightmap_y(&world, origin[0], origin[2]).map(|y| {
                        Vector3::new(
                            origin[0] as f32 + 0.5,
                            y as f32,
                            origin[2] as f32 + 0.5,
                        )
                    })
                })
            } else {
                None
            };
            let ctx = BossContext {
                target,
                crystals: &fight_crystals,
                arena_crystals: fight_crystals_alive,
                podium,
            };
            let events = runtime.boss.tick(&ctx);
            runtime.last_phase = runtime.boss.phase();

            if is_dragon && is_end {
                // `EndDragonFight.updateDragon` : remet `ticksSinceDragonSeen`
                // à 0 quand le dragon tické est celui du combat (UUID égal).
                if let Some(fight) = self.worlds.end_fight.as_mut() {
                    if mob_uuid.is_some() && fight.get_dragon_uuid() == mob_uuid {
                        fight.ticks_since_dragon_seen = 0;
                    }
                }
            }

            // `EnderDragon.checkWalls` (tête, cou, corps) : casse les blocs
            // non `dragon_immune` si `mobGriefing`, sinon marque `inWall`.
            if let Boss::Dragon(dragon) = &mut runtime.boss {
                if let Ok(mut world) = self.world.lock() {
                    let boxes = [
                        dragon.part_aabb(DragonPart::Head),
                        dragon.part_aabb(DragonPart::Neck),
                        dragon.part_aabb(DragonPart::Body),
                    ];
                    let mut blocked = false;
                    for aabb in &boxes {
                        let (flag, _flag1, event_pos) =
                            dragon_check_walls(&mut world, aabb, mob_griefing, &mut rng);
                        blocked |= flag;
                        if let Some((x, y, z)) = event_pos {
                            dragon_wall_explosions.push(Vector3::new(
                                x as f32 + 0.5,
                                y as f32 + 0.5,
                                z as f32 + 0.5,
                            ));
                        }
                    }
                    dragon.set_in_wall(blocked);
                }
            }

            for event in events {
                self.worlds.boss_events.push(event);
                match event {
                    BossEvent::PhaseChanged { .. } | BossEvent::Heal { .. } => {}
                    BossEvent::Experience { amount } => {
                        // `EnderDragon.tickDeath` : orbes fractionnés
                        // (`floor(i × 0.08)` puis `floor(i × 0.2)`), sous
                        // `doMobLoot` comme dans `tickDeath`.
                        if mob_loot && amount > 0 {
                            xp_drops.push((amount, boss_pos));
                        }
                    }
                    BossEvent::Sound { sound, position } => sounds.push((sound, position)),
                    BossEvent::SpawnProjectile {
                        projectile,
                        origin,
                        direction,
                    } => {
                        if projectiles.len() < max_projectiles {
                            projectiles.push(BossProjectileRuntime {
                                kind: projectile,
                                position: origin,
                                prev_position: origin,
                                direction,
                                velocity: Vector3::new(0.0, 0.0, 0.0),
                                life: BOSS_PROJECTILE_LIFE,
                            });
                        }
                    }
                    BossEvent::Explosion { position, power } => {
                        explosions.push((position, power));
                    }
                    BossEvent::Particle {
                        particle,
                        position,
                        velocity,
                    } => {
                        boss_particles.push((particle, position, velocity));
                    }
                    BossEvent::DismissBreathCloud => {
                        crate::entity::boss::dismiss_dragon_breath_clouds();
                    }
                    BossEvent::BreathAttack { origin, direction } => {
                        // `DragonSittingFlamingPhase.doServerTick` (l.75-98) : le
                        // nuage naît 2,5 blocs devant la tête, à la surface du
                        // sol trouvée en descendant depuis `head.getY(0.5)`.
                        let mut xz = Vector3::new(direction.x, 0.0, direction.z);
                        if xz.magnitude2() > 1e-6 {
                            xz = xz.normalize();
                        }
                        let x = origin.x + xz.x * 5.0 / 2.0;
                        let z = origin.z + xz.z * 5.0 / 2.0;
                        let start_y = origin.y + 0.5;
                        let mut y = start_y;
                        if let Ok(world) = self.world.lock() {
                            let bx = x.floor() as i32;
                            let bz = z.floor() as i32;
                            while y >= 0.0 && world.get_block_world(bx, y.floor() as i32, bz) == 0
                            {
                                y -= 1.0;
                            }
                            if y < 0.0 {
                                y = start_y;
                            }
                        }
                        let cloud_pos =
                            Vector3::new(x, y.floor() + 1.0, z);
                        let seed = crate::entity::rand_int(&mut rng, u32::MAX - 1) + 1;
                        crate::entity::boss::push_area_effect_cloud(
                            crate::entity::boss::dragon_breath_cloud(cloud_pos, seed),
                        );
                    }
                    BossEvent::CollisionDamage {
                        target,
                        amount,
                        knockback: _,
                    } => {
                        if targetable && !invulnerable {
                            let d = (target - player_pos.unwrap_or(target)).magnitude2();
                            if d <= 4.0 && self.player_health.apply_damage(amount) {
                                self.player_health.record_damage_source(
                                    crate::entity::damage_source::DamageSource::new(
                                        crate::entity::damage_source::DamageCause::Mob,
                                    )
                                    .with_attacker(MobKind::EnderDragon.display_name()),
                                );
                                // `EnderDragon.knockBack`/`hurt` :
                                // `doEnchantDamageEffects(this, player)` →
                                // Épines du joueur contre le dragon attaquant.
                                if !self.player_health.is_dead() {
                                    if let Some(uid) = self
                                        .mobs
                                        .iter()
                                        .find(|m| {
                                            m.kind == MobKind::EnderDragon && !m.is_dead()
                                        })
                                        .map(|m| m.uid)
                                    {
                                        self.player_thorns_retaliate(uid);
                                    }
                                }
                            }
                        }
                    }
                    BossEvent::DestroyBlocks { center } => {
                        // `WitherBoss.customServerAiStep` : à `destroyBlocksTick
                        // == 0`, destruction de 3×3×4 blocs autour du Wither
                        // sous `mobGriefing` (`WitherBoss.canDestroy` filtre le
                        // tag `WITHER_IMMUNE`), puis `levelEvent(1022)`.
                        if mob_griefing {
                            self.wither_destroy_blocks(center, &mut rng);
                        }
                    }
                    BossEvent::DropItem { item, position } => {
                        // Dans l'End, l'œuf est posé **en bloc** par le combat
                        // (`setDragonKilled` → `PlaceDragonEgg`), pas en item.
                        // L'étoile du Nether (`WitherBoss.dropCustomDeathLoot`)
                        // est soumise à `doMobLoot` ; l'œuf du dragon
                        // (`EndDragonFight.setDragonKilled`) ne l'est pas.
                        if !(is_dragon && is_end && item == BossItem::DragonEgg)
                            && (item == BossItem::DragonEgg || mob_loot)
                        {
                            item_drops.push((item, position));
                        }
                    }
                    BossEvent::Die { xp } => {
                        // `EnderDragon.tickDeath` et `LivingEntity.dropExperience`
                        // conditionnent l'XP à `doMobLoot` ; la fin du combat
                        // (portail, œuf, passerelles) reste indépendante.
                        if mob_loot {
                            xp_drops.push((xp, boss_pos));
                        }
                        if is_dragon && is_end {
                            if let Some(fight) = self.worlds.end_fight.as_mut() {
                                fight_death_events.extend(fight.set_dragon_killed());
                            }
                        }
                        newly_dead.push(runtime.id);
                    }
                }
            }

            // Modèle → mob rendu (position, vitesse, PV, orientation).
            if let Some(mob) = self.mobs.iter_mut().find(|m| m.boss_id == Some(runtime.id)) {
                mob.position = runtime.boss.position();
                mob.velocity = runtime.boss.velocity();
                // Lacet du modèle de boss (0 = −Z, 90 = +X) → convention
                // `Mob::yaw` (0 = +X, 90 = +Z) : `yaw − 90°`. `prev_yaw` a été
                // mémorisé par `begin_render_tick` en tête de tick.
                mob.yaw = (runtime.boss.yaw() - 90.0).rem_euclid(360.0);
                match &runtime.boss {
                    Boss::Wither(wither) => {
                        mob.head_yaw = (wither.center_head_yaw() + 90.0).rem_euclid(360.0);
                        mob.head_pitch = wither.center_head_pitch();
                        mob.boss_invulnerable_ticks = wither.invulnerable_ticks();
                        mob.boss_head_yaw = wither.head_yaws();
                        mob.boss_head_pitch = wither.head_pitches();
                    }
                    Boss::Dragon(_) => {
                        mob.head_yaw = mob.yaw;
                        mob.head_pitch = 0.0;
                        mob.boss_invulnerable_ticks = 0;
                        mob.boss_head_yaw = [0.0; 2];
                        mob.boss_head_pitch = [0.0; 2];
                    }
                }
                if runtime.boss.is_dead() {
                    mob.health = 0.0;
                    // Le boss porte sa propre animation de mort (`runtime`) :
                    // le cadavre-mob est retiré au même tick qu'avant, sans
                    // passer par les 20 ticks de `deathTime` (`tick_bosses`
                    // ne ticke pas `Mob::tick_ctx`).
                    mob.death_time = crate::entity::mob::DEATH_TICKS;
                } else if runtime.boss.health() <= 0.0 {
                    // Animation de mort du modèle (200 ticks) : le mob ne doit
                    // pas être retiré par la boucle de mort avant `Die`, sinon
                    // l'XP/le butin de l'événement seraient perdus.
                    mob.health = 0.01;
                } else {
                    mob.health = runtime.boss.health();
                }
            }
        }

        // 2 bis) Combat de l'End : portail de sortie, œuf, passerelle.
        if !fight_death_events.is_empty() {
            self.apply_fight_events(fight_death_events);
        }

        // 3) Consommation : sons, explosions (dégâts de zone), XP, butin.
        for (sound, position) in sounds {
            // `globalLevelEvent` 1023 (Wither) et 1028 (mort du dragon) : son
            // Vanilla et règle `globalSoundEvents` (les autres sons de boss
            // restent des sons d'entité ordinaires).
            match sound {
                BossSound::WitherSpawn => {
                    self.play_level_event_sound(
                        1023,
                        [position.x as f64, position.y as f64, position.z as f64],
                    );
                }
                BossSound::DragonDeath => {
                    self.play_level_event_sound(
                        1028,
                        [position.x as f64, position.y as f64, position.z as f64],
                    );
                }
                _ => {
                    if let Some(a) = &mut self.audio {
                        a.play_at(
                            boss_sound_event(sound),
                            [position.x, position.y, position.z],
                        );
                    }
                }
            }
        }
        if !boss_particles.is_empty() || !dragon_wall_explosions.is_empty() {
            if let Some(renderer) = &mut self.renderer {
                use crate::render::particles::ParticleKind;
                let particles = renderer.particles_mut();
                for (particle, position, velocity) in boss_particles {
                    let kind = match particle {
                        BossParticleKind::DragonBreath => ParticleKind::DragonBreath,
                        BossParticleKind::Explosion => ParticleKind::HugeExplosion,
                        BossParticleKind::ExplosionEmitter => ParticleKind::ExplosionEmitter,
                    };
                    particles.spawn_with_velocity(kind, position, velocity);
                }
                for position in dragon_wall_explosions {
                    particles.spawn_with_velocity(
                        ParticleKind::Explosion,
                        position,
                        Vector3::new(0.0, 0.0, 0.0),
                    );
                }
            }
        }
        for (position, power) in explosions {
            if targetable && !invulnerable {
                if let Some(pos) = player_pos {
                    let d = (pos - position).magnitude2();
                    let radius = (power * 2.0).max(1.0);
                    if d <= radius * radius && self.player_health.apply_damage(power) {
                        self.player_health.record_damage_source(
                            crate::entity::damage_source::DamageSource::new(
                                crate::entity::damage_source::DamageCause::Explosion,
                            ),
                        );
                    }
                }
            }
        }
        let mut rng = self.rng;
        for (xp, _position) in xp_drops {
            if xp > 0 {
                self.worlds.experience.add_points(xp);
            }
        }
        for (item, position) in item_drops {
            // Butin hors table (`dropCustomDeathLoot`) : étoile du Nether du
            // Wither, œuf du dragon. L'œuf est un bloc posable/ramassable
            // (Vanilla le pose sur le portail de sortie ; ici il tombe en item).
            let (name, block_id) = match item {
                BossItem::NetherStar => ("nether_star", 0),
                BossItem::DragonEgg => ("dragon_egg", drops::render_block("dragon_egg")),
            };
            if let Some(id) =
                crate::minecraft_data::item_id_by_name(name).and_then(|i| u16::try_from(i).ok())
            {
                let entity = ItemEntity::spawn_item(
                    id,
                    block_id,
                    1,
                    position.x.floor() as i32,
                    position.y.floor() as i32,
                    position.z.floor() as i32,
                    &mut rng,
                );
                self.items.push(entity);
            }
        }
        self.rng = rng;

        // 4) Retire les runtimes terminés et détache les mobs morts.
        for id in &newly_dead {
            if let Some(mob) = self.mobs.iter_mut().find(|m| m.boss_id == Some(*id)) {
                mob.health = 0.0;
            }
        }
        runtimes.retain(|runtime| !runtime.boss.is_dead() && !newly_dead.contains(&runtime.id));
        if self.worlds.boss_events.len() > 128 {
            let drain = self.worlds.boss_events.len() - 128;
            self.worlds.boss_events.drain(0..drain);
        }
        self.worlds.bosses = runtimes;

        // 5) Projectiles de boss : `DragonFireball` et `WitherSkull`
        // étendent tous deux `AbstractHurtingProjectile` (`tick` :
        // `v_0 = 0`, puis `v_{n+1} = (v_n + direction × 0.1) × inertie`,
        // déplacement du tick par la vitesse précédente, test d'impact avant
        // déplacement puis `onHit`). Inertie : 0.95 (dragon, crâne normal),
        // 0.73 pour le crâne bleu dangereux, 0.8 dans l'eau (les particules de
        // bulles/traînée ne sont pas émises ici — écart documenté).
        let mob_explosion_decay = self.game_rules.get("mobExplosionDropDecay") != 0;
        projectiles.retain_mut(|p| {
            p.prev_position = p.position;
            p.life -= 1;
            if p.life <= 0 {
                return false;
            }
            let is_dragon = matches!(p.kind, BossProjectile::DragonFireball);
            let is_dangerous = matches!(p.kind, BossProjectile::BlueWitherSkull);
            let from = p.position;
            let velocity = p.velocity;
            let to = from + velocity;
            let direction_len = p.direction.magnitude();
            let power = if direction_len > 1.0e-6 {
                p.direction / direction_len * crate::entity::boss::DRAGON_FIREBALL_POWER
            } else {
                Vector3::new(0.0, 0.0, 0.0)
            };

            let mut block_hit = false;
            let mut in_water = false;
            if let Ok(world) = self.world.lock() {
                let state = world.get_state_world(
                    from.x.floor() as i32,
                    from.y.floor() as i32,
                    from.z.floor() as i32,
                );
                in_water = crate::world::fluid::fluid_of_state_or_waterlogged(state)
                    == Some(crate::world::fluid::FluidKind::Water);
                let dist = velocity.magnitude();
                if dist > 1.0e-6 {
                    let dir = velocity / dist;
                    if let Some(block_hit_result) = crate::world::raycast::raycast(
                        &world,
                        Point3::new(from.x, from.y, from.z),
                        dir,
                        dist,
                    ) {
                        if !crate::physics::collision::block_collision_boxes_for_state(
                            block_hit_result.state,
                        )
                        .is_empty()
                        {
                            block_hit = true;
                        }
                    }
                }
            }
            let mut player_hit = false;
            if !block_hit && targetable {
                if let Some(pos) = player_pos {
                    let mid = pos + Vector3::new(0.0, 1.0, 0.0);
                    if point_segment_distance_sq(from, to, mid) <= 1.5 * 1.5 {
                        player_hit = true;
                    }
                }
            }
            if block_hit || player_hit {
                if is_dragon {
                    // `DragonFireball.onHit` (l. 30-55) : le nuage naît à la
                    // position de la boule (ou de la première LivingEntity à
                    // moins de 4 blocs, d² < 16) ; HARM II, rayon 3, 600 ticks.
                    let mut cloud_pos = from;
                    if let Some(pos) = player_pos {
                        if (pos - from).magnitude2() < 16.0 {
                            cloud_pos = pos;
                        }
                    }
                    let seed = crate::entity::rand_int(&mut rng, u32::MAX - 1) + 1;
                    crate::entity::boss::push_area_effect_cloud(
                        crate::entity::boss::dragon_fireball_cloud(cloud_pos, seed),
                    );
                } else {
                    // `WitherSkull.onHitEntity` : dégâts 8 + Wither II 10 s en
                    // normal, 40 s en hard, aucun effet en easy/peaceful.
                    if player_hit && targetable && !invulnerable {
                        if self.player_health.apply_damage(p.kind.damage()) {
                            self.player_health.record_damage_source(
                                crate::entity::damage_source::DamageSource::new(
                                    crate::entity::damage_source::DamageCause::WitherSkull,
                                )
                                .with_attacker(MobKind::Wither.display_name()),
                            );
                            // `WitherSkull.onHitEntity` :
                            // `doEnchantDamageEffects(wither, joueur)` si le
                            // joueur est encore vivant → Épines du joueur.
                            if !self.player_health.is_dead() {
                                if let Some(uid) = self
                                    .mobs
                                    .iter()
                                    .find(|m| m.kind == MobKind::Wither && !m.is_dead())
                                    .map(|m| m.uid)
                                {
                                    self.player_thorns_retaliate(uid);
                                }
                            }
                        }
                        let ticks = p.kind.wither_ticks();
                        if ticks > 0 && self.worlds.difficulty >= 2 {
                            let duration = if self.worlds.difficulty >= 3 {
                                WITHER_DECAY_HARD_TICKS
                            } else {
                                ticks
                            };
                            self.worlds
                                .effects
                                .add(crate::entity::effect::ActiveEffect {
                                    id: "minecraft:wither".to_string(),
                                    amplifier: WITHER_DECAY_AMPLIFIER,
                                    duration,
                                    ambient: false,
                                    show_particles: true,
                                    show_icon: true,
                                });
                        }
                    }
                    // `WitherSkull.onHit` : `level.explode(this, x, y, z,
                    // 1.0F, false, ExplosionInteraction.MOB)` puis `discard()`.
                    // Le centre est la position courante (avant déplacement du
                    // tick) ; `MOB` détruit les blocs seulement si `mobGriefing`
                    // (avec décroissance selon `mobExplosionDropDecay`).
                    if let Ok(mut world) = self.world.lock() {
                        let center = [from.x as f64, from.y as f64, from.z as f64];
                        crate::world::block_entity::explosion::explode_wither_skull(
                            &mut world,
                            center,
                            1.0,
                            mob_griefing,
                            mob_explosion_decay,
                            Some(crate::world::block_entity::tnt::TntOwner::Mob(
                                MobKind::Wither,
                            )),
                            is_dangerous,
                        );
                    }
                }
                return false;
            }
            p.position = to;
            let inertia = if is_dangerous {
                0.73f32
            } else if in_water {
                0.8f32
            } else {
                0.95f32
            };
            p.velocity = (velocity + power) * inertia;
            true
        });
        self.worlds.boss_projectiles = projectiles;

        // 6) Nuages d'effet (`AreaEffectCloud.tick`) : joueur (id 0) et mobs
        // (id = index + 1). Les effets instantanés suivent
        // `applyInstantenousEffect` (d = 0.5), avec l'inversion mort-vivant ;
        // la magie contourne l'armure mais pas les enchantements de protection.
        let mut cloud_targets: Vec<crate::entity::boss::CloudTarget> = player_pos
            .map(|pos| crate::entity::boss::CloudTarget {
                id: 0,
                position: pos,
                affected_by_potions: targetable && !invulnerable,
            })
            .into_iter()
            .collect();
        for (i, mob) in self.mobs.iter().enumerate() {
            if mob.is_dead() {
                continue;
            }
            cloud_targets.push(crate::entity::boss::CloudTarget {
                id: i as u64 + 1,
                position: mob.position,
                affected_by_potions: true,
            });
        }
        for hit in crate::entity::boss::tick_area_effect_clouds(&cloud_targets) {
            if hit.target_id == 0 {
                if hit.is_instant() {
                    if !targetable || invulnerable {
                        continue;
                    }
                    let (damage, heal) = crate::minecraft_data::instant_effect_values(
                        &hit.effect.id,
                        hit.effect.amplifier,
                        0.5,
                        false,
                    );
                    if heal > 0.0 {
                        self.player_health.heal(heal);
                    }
                    if damage > 0.0 {
                        use crate::entity::enchant_effects::DamageType;
                        let epf = self.player_health.epf(DamageType::Generic);
                        if self.player_health.apply_damage_armored_epf(
                            damage, 0.0, 0.0, 0.0, epf,
                        ) {
                            self.player_health.record_damage_source(
                                crate::entity::damage_source::DamageSource::new(
                                    crate::entity::damage_source::DamageCause::Magic,
                                ),
                            );
                        }
                    }
                } else {
                    self.worlds
                        .effects
                        .add(crate::entity::effect::ActiveEffect {
                            id: hit.effect.id.clone(),
                            amplifier: hit.effect.amplifier,
                            duration: hit.effect.duration,
                            ambient: hit.effect.ambient,
                            show_particles: hit.effect.visible,
                            show_icon: true,
                        });
                }
                continue;
            }
            let Some(mob) = self.mobs.get_mut(hit.target_id as usize - 1) else {
                continue;
            };
            if mob.is_dead() {
                continue;
            }
            if hit.is_instant() {
                let (damage, heal) = crate::minecraft_data::instant_effect_values(
                    &hit.effect.id,
                    hit.effect.amplifier,
                    0.5,
                    projectile::is_undead_kind(mob.kind),
                );
                if damage > 0.0 {
                    mob.hurt(damage);
                }
                if heal > 0.0 && !mob.is_dead() {
                    let max = if crate::entity::mob::is_horse_like(mob.kind) {
                        mob.horse_max_health
                    } else {
                        mob.kind.max_health()
                    };
                    mob.health = (mob.health + heal).min(max);
                }
            } else {
                mob.add_effect(crate::entity::effect::ActiveEffect {
                    id: hit.effect.id.clone(),
                    amplifier: hit.effect.amplifier,
                    duration: hit.effect.duration,
                    ambient: hit.effect.ambient,
                    show_particles: hit.effect.visible,
                    show_icon: true,
                });
            }
        }
    }

    /// Applique les événements du combat de l'End au monde :
    /// `EndPodiumFeature` (portail actif/inactif), œuf, passerelle, piliers
    /// reconstruits, explosions de cristaux et dragon recréé.
    pub fn apply_fight_events(&mut self, events: Vec<FightEvent>) {
        // `portal_location == None` : résoudre la hauteur du podium depuis le
        // générateur de l'End (`EndDragonFight.findExitPortal`/`spawnExitPortal`).
        let missing_portal = self
            .worlds
            .end_fight
            .as_ref()
            .is_some_and(|fight| fight.portal_location.is_none());
        if missing_portal {
            let podium_y = self
                .world
                .lock()
                .ok()
                .and_then(|world| {
                    (world.dimension == crate::world::gen::dimension::Dimension::End).then(|| {
                        crate::world::gen::with_world_gen_dim(
                            world.generator.seed(),
                            crate::world::gen::dimension::Dimension::End,
                            |generator| generator.end_podium_y(),
                        )
                        .unwrap_or(64)
                    })
                })
                .unwrap_or(64);
            if let Some(fight) = self.worlds.end_fight.as_mut() {
                fight.portal_location = Some([0, podium_y, 0]);
            }
        }
        let origin = self
            .worlds
            .end_fight
            .as_ref()
            .map(|fight| fight.portal_location.unwrap_or(fight.origin))
            .unwrap_or([0, 0, 0]);
        let block_decay = self.game_rules.get("blockExplosionDropDecay") != 0;
        for event in events {
            match event {
                FightEvent::LevelEvent { id, position } => {
                    // `LevelRenderer.levelEvent(1503/3000/3001)` et
                    // `globalLevelEvent(1023/1028/1038)` : son Vanilla (rayon
                    // 64 blocs pour `levelEvent`, `globalSoundEvents` pour
                    // `globalLevelEvent`). L'événement 3000 émet en plus
                    // `EXPLOSION_EMITTER` au centre du bloc.
                    if id == 3000 {
                        if let Some(renderer) = &mut self.renderer {
                            let kind = crate::render::particles::ParticleKind::ExplosionEmitter;
                            let pos = Vector3::new(
                                position[0] as f32 + 0.5,
                                position[1] as f32 + 0.5,
                                position[2] as f32 + 0.5,
                            );
                            renderer.particles_mut().spawn_with_velocity(
                                kind,
                                pos,
                                Vector3::new(0.0, 0.0, 0.0),
                            );
                        }
                        self.play_level_event_sound(
                            id,
                            [
                                position[0] as f64 + 0.5,
                                position[1] as f64 + 0.5,
                                position[2] as f64 + 0.5,
                            ],
                        );
                    } else {
                        self.play_level_event_sound(
                            id,
                            [
                                position[0] as f64 + 0.5,
                                position[1] as f64 + 0.5,
                                position[2] as f64 + 0.5,
                            ],
                        );
                    }
                }
                FightEvent::SetBeam { .. } => {}
                FightEvent::ClearExitPortal { position } => {
                    if let Ok(mut world) = self.world.lock() {
                        clear_exit_portal_pattern(&mut world, position);
                    }
                }
                FightEvent::DiscardDragon => {
                    // `enderdragon.discard()` : retire le premier dragon vivant
                    // et son runtime de combat.
                    if let Some(index) = self
                        .mobs
                        .iter()
                        .position(|mob| mob.kind == MobKind::EnderDragon && !mob.is_dead())
                    {
                        let boss_id = self.mobs[index].boss_id;
                        self.mobs.remove(index);
                        if let Some(id) = boss_id {
                            self.worlds.bosses.retain(|runtime| runtime.id != id);
                        }
                    }
                    if let Some(fight) = self.worlds.end_fight.as_mut() {
                        fight.set_dragon_uuid(None);
                        fight.ticks_since_dragon_seen = 0;
                    }
                }
                FightEvent::ExplodeCrystal {
                    position, power, ..
                } => {
                    if power > 0.0 {
                        if let Ok(mut world) = self.world.lock() {
                            crate::world::block_entity::explosion::explode_with_decay(
                                &mut world,
                                [position[0] as f64, position[1] as f64, position[2] as f64],
                                power,
                                block_decay,
                            );
                        }
                        // `Explosion.finalizeExplosion` : dégâts au joueur dans
                        // la boîte `rayon × 2 + 1` (rayon = puissance).
                        if self.game_mode.targetable() && !self.game_mode.is_invulnerable() {
                            if let Some(player) = &self.player {
                                let d = (Vector3::new(
                                    player.position.x,
                                    player.position.y,
                                    player.position.z,
                                ) - Vector3::new(position[0], position[1], position[2]))
                                .magnitude2();
                                let radius = (power * 2.0).max(1.0);
                                if d <= radius * radius
                                    && self.player_health.apply_damage(power)
                                {
                                    self.player_health.record_damage_source(
                                        crate::entity::damage_source::DamageSource::new(
                                            crate::entity::damage_source::DamageCause::Explosion,
                                        ),
                                    );
                                }
                            }
                        }
                    }
                }
                FightEvent::RebuildSpike { spike } => {
                    let Some(spike_data) = self
                        .worlds
                        .end_fight
                        .as_ref()
                        .and_then(|fight| fight.spikes.get(spike).copied())
                    else {
                        continue;
                    };
                    if let Ok(mut world) = self.world.lock() {
                        // `DragonRespawnAnimation.SUMMONING_PILLARS` : explosion
                        // de puissance 5 centrée sur le pilier, puis
                        // `Feature.END_SPIKE.place` (obsidienne + cage + bedrock).
                        crate::world::block_entity::explosion::explode_with_decay(
                            &mut world,
                            [
                                spike_data.center_x as f64 + 0.5,
                                spike_data.height as f64,
                                spike_data.center_z as f64 + 0.5,
                            ],
                            5.0,
                            block_decay,
                        );
                        place_fight_spike(&mut world, &spike_data);
                    }
                }
                FightEvent::SpawnExitPortal { active } => {
                    if let Ok(mut world) = self.world.lock() {
                        place_fight_exit_portal(&mut world, origin, active);
                    }
                }
                FightEvent::PlaceDragonEgg { position } => {
                    if let Some(egg) = crate::minecraft_data::id_by_name("dragon_egg") {
                        if let Ok(mut world) = self.world.lock() {
                            // `setDragonKilled` : `getHeightmapPos(MOTION_BLOCKING,
                            // EndPodiumFeature.getLocation(origin))` — premier air
                            // au-dessus du bloc bloquant le plus haut de la colonne.
                            let y = motion_blocking_heightmap_y(&world, position[0], position[2])
                                .unwrap_or(position[1]);
                            world.set_block_world(position[0], y, position[2], egg);
                        }
                    }
                }
                FightEvent::SpawnGateway { position } => {
                    if let Ok(mut world) = self.world.lock() {
                        place_fight_gateway(&mut world, position);
                    }
                }
                FightEvent::SpawnDragon { position } => {
                    // `EndDragonFight.findOrCreateDragon` : si un dragon existe
                    // déjà dans l'arène, adopter son UUID au lieu d'en créer un.
                    if let Some(index) = self
                        .mobs
                        .iter()
                        .position(|mob| mob.kind == MobKind::EnderDragon && !mob.is_dead())
                    {
                        let mut rng = self.rng;
                        let uuid = self.mobs[index]
                            .java_uuid
                            .unwrap_or_else(|| crate::entity::new_java_uuid(&mut rng));
                        self.mobs[index].java_uuid = Some(uuid);
                        self.rng = rng;
                        if let Some(fight) = self.worlds.end_fight.as_mut() {
                            fight.set_dragon_uuid(Some(uuid));
                            fight.ticks_since_dragon_seen = 0;
                        }
                        continue;
                    }
                    let seed = crate::entity::rand_int(&mut self.rng, u32::MAX - 1) + 1;
                    let mut dragon = EnderDragon::new(
                        Vector3::new(position[0], position[1], position[2]),
                        seed,
                    );
                    let already_killed = self
                        .worlds
                        .end_fight
                        .as_ref()
                        .map(DragonFight::has_previously_killed_dragon)
                        .unwrap_or(false);
                    dragon.set_xp_reward(if already_killed {
                        DRAGON_RESPAWN_XP
                    } else {
                        crate::entity::boss::DRAGON_FIRST_KILL_XP
                    });
                    let mut rng = self.rng;
                    let mut mob = Mob::new(
                        MobKind::EnderDragon,
                        Vector3::new(position[0], position[1], position[2]),
                        &mut rng,
                    );
                    let id = self.worlds.next_boss_id;
                    self.worlds.next_boss_id = id.wrapping_add(1);
                    mob.boss_id = Some(id);
                    // `EndDragonFight.setDragonUUID` : UUID stable pour la
                    // sauvegarde (`DragonFight.Dragon` de `level.dat`).
                    let uuid = crate::entity::new_java_uuid(&mut rng);
                    mob.java_uuid = Some(uuid);
                    if let Some(fight) = self.worlds.end_fight.as_mut() {
                        fight.set_dragon_uuid(Some(uuid));
                        fight.ticks_since_dragon_seen = 0;
                    }
                    self.mobs.push(mob);
                    self.worlds.bosses.push(BossRuntime {
                        id,
                        last_phase: crate::entity::boss::BossPhase::Dragon(dragon.phase()),
                        boss: Boss::Dragon(dragon),
                    });
                    self.rng = rng;
                }
                FightEvent::DragonHurt { amount } => {
                    for runtime in &mut self.worlds.bosses {
                        if let Boss::Dragon(dragon) = &mut runtime.boss {
                            // `onCrystalDestroyed` : `damageSources().explosion(...)`
                            // (tag `ALWAYS_HURTS_ENDER_DRAGONS`).
                            dragon.hurt_part_with_source(
                                DragonPart::Head,
                                amount,
                                crate::entity::boss::DragonHurtSource::Explosion,
                            );
                            break;
                        }
                    }
                }
            }
        }
    }

    /// Attaque au clic gauche d'un cristal de l'End (`EndCrystal.hurt`).
    ///
    /// Portée et sélection identiques à [`Self::attack_mob_with_item`] ; un
    /// cristal détruit explose (puissance 6) et blesse le dragon de 10 si
    /// c'était son cristal le plus proche (`EnderDragon.onCrystalDestroyed`).
    pub fn attack_end_crystal_with_item(&mut self) -> bool {
        let Some(player) = self.player else {
            return false;
        };
        if !self.game_mode.can_interact() {
            return false;
        }
        let eye = player.eye_position();
        let dir = player.camera.forward_vector();
        let reach = if self.game_mode.is_creative_like() {
            5.0
        } else {
            3.0
        };
        let Some(fight) = self.worlds.end_fight.as_ref() else {
            return false;
        };
        let mut best: Option<(usize, f32)> = None;
        for (index, crystal) in fight.crystals.iter().enumerate() {
            if !crystal.alive {
                continue;
            }
            if let Some(t) = ray_aabb(eye, dir, crystal.aabb(), reach) {
                if best.map_or(true, |(_, bt)| t < bt) {
                    best = Some((index, t));
                }
            }
        }
        let Some((index, _)) = best else {
            return false;
        };
        let dragon_position = self.worlds.bosses.iter().find_map(|runtime| {
            matches!(runtime.boss, Boss::Dragon(_)).then_some(runtime.boss.position())
        });
        let events = self
            .worlds
            .end_fight
            .as_mut()
            .map(|fight| fight.on_crystal_destroyed(index, false, false, dragon_position))
            .unwrap_or_default();
        self.apply_fight_events(events);
        true
    }

    /// Attaque joueur sur un projectile de shulker (`ShulkerBullet.hurt`,
    /// `ShulkerBullet.java:302-310`) : même portée que les autres entités
    /// (3 blocs, 5 en créatif) ; le premier projectile de shulker touché est
    /// détruit (son `entity.shulker_bullet.hurt` et 15 `CRIT` au tick suivant).
    pub fn attack_shulker_bullet_with_item(&mut self) -> bool {
        let Some(player) = self.player else {
            return false;
        };
        if !self.game_mode.can_interact() {
            return false;
        }
        let reach = if self.game_mode.is_creative_like() {
            5.0
        } else {
            3.0
        };
        projectile::attack_shulker_bullets(
            player.eye_position(),
            player.camera.forward_vector(),
            reach,
        )
    }

    /// `Raider.die` : Bad Omen appliqué au joueur qui tue un capitaine de
    /// patrouille. L'amplificateur existant est additionné puis l'effet est
    /// remplacé (`removeEffectNoUpdate` + `addEffect`), durée 120 000 ticks.
    fn apply_bad_omen_from_captain(&mut self) {
        let existing = self
            .worlds
            .effects
            .get("minecraft:bad_omen")
            .map(|effect| effect.amplifier);
        self.worlds.effects.remove("minecraft:bad_omen");
        let omen = BadOmen::from_captain_kill(existing);
        self.worlds.bad_omen = self.worlds.bad_omen.max(omen.level);
        self.worlds
            .effects
            .add(crate::entity::effect::ActiveEffect {
                id: "minecraft:bad_omen".to_string(),
                amplifier: omen.amplifier(),
                duration: BAD_OMEN_DURATION_TICKS as i32,
                ambient: false,
                // `new MobEffectInstance(BAD_OMEN, 120000, i, false, false, true)`
                // : visible=false, showIcon=true.
                show_particles: false,
                show_icon: true,
            });
    }

    /// Tick des raids + déclenchement depuis Bad Omen à proximité d'un village.
    pub fn tick_raids(&mut self) {
        // `GameRules.RULE_DISABLE_RAIDS` : `Raids.tick` arrête chaque raid.
        let raids_disabled = self.game_rules.get("disableRaids") != 0;
        if raids_disabled {
            self.worlds.raids.stop_all();
        }

        // Bad Omen vient de l'effet de statut (import Java ou buvage de
        // bouteille funeste) ; le niveau est l'amplificateur + 1.
        if let Some(effect) = self.worlds.effects.get("minecraft:bad_omen") {
            let level = (effect.amplifier.max(0) as u8).saturating_add(1).min(5);
            self.worlds.bad_omen = self.worlds.bad_omen.max(level);
        }
        if let Some(hero) = &mut self.worlds.hero_of_village {
            if !hero.tick(1) {
                self.worlds.hero_of_village = None;
            }
        }

        // Déclenchement : Bad Omen actif, aucun raid en cours, joueur près
        // d'un village (centre réel, sinon centre déterministe du chunk).
        if !raids_disabled && self.worlds.bad_omen > 0 && self.worlds.raids.active_count() == 0 {
            if let Some(player) = self.player {
                let pos = Vector3::new(player.position.x, player.position.y, player.position.z);
                let center = self.village_center_near(pos);
                let (cx, cz) = (pos.x as i32, pos.z as i32);
                let near = (center.x - cx).abs() <= 128 && (center.z - cz).abs() <= 128;
                if near {
                    let level = self.worlds.bad_omen;
                    let difficulty =
                        Difficulty::from_u8(self.worlds.difficulty.min(3) as u8);
                    if difficulty == Difficulty::Peaceful {
                        // `Raid.getNumGroups(PEACEFUL) == 0` : l'omen est
                        // absorbé puis le raid s'arrête immédiatement.
                        self.worlds.bad_omen = 0;
                        self.worlds.effects.remove("minecraft:bad_omen");
                    } else if let Some(omen) = BadOmen::new(level) {
                        let seed = if self.worlds.raid_seed != 0 {
                            self.worlds.raid_seed
                        } else {
                            let mut rng = self.rng;
                            let seed = crate::entity::rand_int(&mut rng, u32::MAX - 1) as u64 + 1;
                            self.rng = rng;
                            self.worlds.raid_seed = seed;
                            seed
                        };
                        if let Some(total_waves) = self
                            .worlds
                            .raids
                            .begin_from_bad_omen_with_difficulty(center, omen, difficulty, seed)
                        {
                            // Pré-raid de 300 ticks (Vanilla `raidCooldownTicks =
                            // 300`) : la vague 1 est instanciée par `tick_all`
                            // plus bas quand le compteur retombe à 0.
                            self.worlds.raid_events.push(RaidEvent::Started {
                                center: [center.x, center.y, center.z],
                                level,
                                total_waves,
                            });
                            // L'effet est consommé par le raid.
                            self.worlds.bad_omen = 0;
                            self.worlds.effects.remove("minecraft:bad_omen");
                            // `Raids.createOrExtendRaid` : `Stats.RAID_TRIGGER`.
                            crate::statistics::stats().add_raid_trigger();
                        }
                    }
                }
            }
        }

        // Vagues suivantes (délai de 300 ticks géré par `raid.rs`) avec le
        // contexte monde : villages POI, déplacement du centre et hauteur de
        // spawn réelle (`AppRaidWorld`).
        let waves = {
            let Ok(world) = self.world.lock() else {
                return;
            };
            let adapter = AppRaidWorld { world };
            self.worlds.raids.tick_all_in(&adapter)
        };
        for (center, wave) in waves {
            let odds = self
                .worlds
                .raids
                .raid_at(center)
                .map(|raid| raid.enchant_odds())
                .unwrap_or(0.0);
            self.spawn_raid_wave_with_enchant_odds(&wave, odds);
            self.worlds.raid_events.push(RaidEvent::Wave {
                wave: wave.wave,
                total: wave.total_waves,
                mobs: wave.len() as u32,
            });
        }

        // Victoires / défaites survenues pendant ce tick.
        let finished: Vec<(Pos, RaidStatus, u8, bool)> = self
            .worlds
            .raids
            .raids()
            .values()
            .filter(|raid| {
                raid.status.is_finished()
                    && !raid.is_stopped()
                    && !raid.is_finished_announced()
            })
            .map(|raid| {
                (
                    raid.center,
                    raid.status,
                    raid.bad_omen_level,
                    raid.heroes.contains(&LOCAL_PLAYER_HERO_ID),
                )
            })
            .collect();
        let mut finished = finished;
        finished.sort_by_key(|(c, _, _, _)| (c.x, c.y, c.z));
        for (center, status, level, is_hero) in finished {
            if let Some(raid) = self.worlds.raids.raid_at_mut(center) {
                raid.mark_finished_announced();
            }
            match status {
                RaidStatus::Victory => {
                    self.worlds.raid_events.push(RaidEvent::Victory { level });
                    // `Raid.tick` : `Stats.RAID_WIN` pour chaque héros.
                    if is_hero {
                        crate::statistics::stats().add_raid_win();
                    }
                    // `Raid.tick` : effet appliqué aux seuls `heroesOfTheVillage`
                    // (`MobEffects.HERO_OF_THE_VILLAGE, 48000, level - 1`).
                    if is_hero {
                        self.worlds.hero_of_village = HeroOfTheVillage::new(level);
                        // `adventure/hero_of_the_village` (critère du même nom).
                        self.advancement_raid_victory();
                        self.worlds
                            .effects
                            .add(crate::entity::effect::ActiveEffect {
                                id: "minecraft:hero_of_the_village".to_string(),
                                amplifier: level.saturating_sub(1) as i32,
                                duration: crate::world::raid::HERO_DURATION_TICKS as i32,
                                // `new MobEffectInstance(HERO_OF_THE_VILLAGE,
                                // 48000, level - 1, false, false, true)` :
                                // ambient=false, visible=false, showIcon=true.
                                ambient: false,
                                show_particles: false,
                                show_icon: true,
                            });
                    }
                }
                RaidStatus::Loss => {
                    self.worlds.raid_events.push(RaidEvent::Loss);
                }
                RaidStatus::Ongoing => {}
            }
        }
        // Retire les raids arrêtés (`stop` : fin des 600 ticks de célébration,
        // timeout, `disableRaids`, difficulté paisible) qui ne produisent
        // aucun événement.
        self.worlds.raids.remove_finished();
        if self.worlds.raid_events.len() > 128 {
            let drain = self.worlds.raid_events.len() - 128;
            self.worlds.raid_events.drain(0..drain);
        }
    }

    /// Centre du village le plus proche du joueur (rayon 4 chunks), sinon
    /// centre déterministe du chunk courant (le raid reste local et reproductible).
    pub(crate) fn village_center_near(&self, pos: Vector3<f32>) -> Pos {
        let cx = pos.x.floor() as i32 >> 4;
        let cz = pos.z.floor() as i32 >> 4;
        let mut best: Option<Pos> = None;
        let mut best_d2 = f32::INFINITY;
        if let Ok(world) = self.world.lock() {
            for dx in -4..=4 {
                for dz in -4..=4 {
                    for village in world.village_starts_for_chunk(cx + dx, cz + dz) {
                        let (vx, vy, vz) = village.center;
                        let d2 = (vx as f32 - pos.x).powi(2) + (vz as f32 - pos.z).powi(2);
                        if d2 < best_d2 {
                            best_d2 = d2;
                            best = Some(Pos::new(vx, vy, vz));
                        }
                    }
                }
            }
        }
        best.unwrap_or_else(|| {
            Pos::new(
                pos.x.floor() as i32,
                pos.y.floor() as i32,
                pos.z.floor() as i32,
            )
        })
    }

/// Fait apparaître les illagers d'une vague via le chemin de spawn normal
    /// (`Mob::new`). `Raid.spawnGroup` place **tout le groupe sur le même
    /// bloc** : on n'applique donc pas la déduplication de position utilisée
    /// pour les spawns naturels (`addFreshEntityWithPassengers` accepte
    /// plusieurs entités superposées).
    fn spawn_raid_wave(&mut self, wave: &RaidWave) {
        // Entrée historique sans contexte de raid (tests/vague isolée) :
        // `getEnchantOdds` nul, donc aucun équipement enchanté de raid.
        self.spawn_raid_wave_with_enchant_odds(wave, 0.0);
    }

    fn spawn_raid_wave_with_enchant_odds(&mut self, wave: &RaidWave, enchant_odds: f32) {
        let mut rng = self.rng;
        let spawn_start = self.mobs.len();
        for spawn in wave.spawns.iter() {
            let Some(kind) = MobKind::from_name(&spawn.kind) else {
                continue;
            };
            let position = Vector3::new(
                spawn.pos.x as f32 + 0.5,
                spawn.pos.y as f32,
                spawn.pos.z as f32 + 0.5,
            );
            let mut mob = Mob::new(kind, position, &mut rng);
            mob.raid = true;
            mob.apply_raid_buffs(wave.wave, enchant_odds, &mut rng);
            if spawn.captain {
                equip_ominous_banner(&mut mob);
            }
            self.mobs.push(mob);
        }
        let spawn_end = self.mobs.len();
        for spawn in wave.passengers.iter() {
            let Some(kind) = MobKind::from_name(&spawn.kind) else {
                continue;
            };
            let position = Vector3::new(
                spawn.pos.x as f32 + 0.5,
                spawn.pos.y as f32,
                spawn.pos.z as f32 + 0.5,
            );
            let mut mob = Mob::new(kind, position, &mut rng);
            mob.raid = true;
            mob.apply_raid_buffs(wave.wave, enchant_odds, &mut rng);
            if spawn.captain {
                equip_ominous_banner(&mut mob);
            }
            self.mobs.push(mob);
        }
        // `Raid.spawnGroup` (Raid.java:525-534) : `raider1.startRiding(raider)`
        // — les cavaliers de `wave.passengers` montent les Ravagers de la
        // vague, dans l'ordre de création.
        let ravagers: Vec<usize> = (spawn_start..spawn_end)
            .filter(|i| self.mobs[*i].kind == MobKind::Ravager)
            .collect();
        let riders: Vec<usize> = (spawn_end..self.mobs.len())
            .filter(|i| {
                crate::entity::mob::is_raider_kind(self.mobs[*i].kind)
                    && self.mobs[*i].kind != MobKind::Ravager
            })
            .collect();
        for (mounted, rider) in ravagers.iter().zip(riders) {
            self.mobs[rider].ai.riding = Some(*mounted);
            self.mobs[*mounted].ai.ravager_rider = Some(rider);
            self.mobs[*mounted].ai.ravager_rider_is_raider = true;
            let pos = Mob::riding_position_on(
                self.mobs[*mounted].position,
                &self.mobs[*mounted],
                &self.mobs[rider],
            );
            self.mobs[rider].position = pos;
        }
        self.rng = rng;
    }

    /// Démarre un raid à `center` depuis un niveau de Bad Omen (tests/admin).
    /// Renvoie la première vague, ou `None` si un raid est déjà en cours.
    pub fn start_raid_at(&mut self, center: Pos, bad_omen_level: u8) -> Option<RaidWave> {
        let mut rng = self.rng;
        let seed = crate::entity::rand_int(&mut rng, u32::MAX - 1) as u64 + 1;
        self.rng = rng;
        let difficulty = Difficulty::from_u8(self.worlds.difficulty.min(3) as u8);
        let wave = {
            let Ok(world) = self.world.lock() else {
                return None;
            };
            let adapter = AppRaidWorld { world };
            self.worlds.raids.start_raid_with_difficulty_in(
                center,
                bad_omen_level,
                difficulty,
                seed,
                &adapter,
            )?
        };
        let odds = crate::world::raid::Raid::enchant_odds_for_level(
            bad_omen_level.min(crate::world::raid::MAX_BAD_OMEN_LEVEL),
        );
        self.spawn_raid_wave_with_enchant_odds(&wave, odds);
        self.worlds.raid_events.push(RaidEvent::Started {
            center: [center.x, center.y, center.z],
            level: bad_omen_level.min(crate::world::raid::MAX_BAD_OMEN_LEVEL),
            total_waves: wave.total_waves,
        });
        Some(wave)
    }

    /// Relaie la mort d'un illager au raid actif le plus proche.
    ///
    /// `Raider.die` ajoute le joueur tueur à `heroesOfTheVillage` ; c'est cette
    /// liste (et non tous les joueurs) qui reçoit `Hero of the Village` à la
    /// victoire.
    fn relay_raid_illager_death(&mut self, position: Vector3<f32>, by_player: bool) {
        if let Some(center) = self.nearest_active_raid_center(position) {
            if let Some(raid) = self.worlds.raids.raid_at_mut(center) {
                if by_player {
                    raid.add_hero(LOCAL_PLAYER_HERO_ID);
                }
                raid.on_illager_killed();
            }
            self.worlds.raid_events.push(RaidEvent::IllagerKilled);
        }
    }

    /// Signale la mort d'un villageois près d'un raid actif.
    ///
    /// `Raid.tick` décide de la défaite à partir du village (POI) ; tuer un
    /// villageois ne met plus le raid en `LOSS` immédiatement (écart historique
    /// retiré).
    fn relay_raid_villager_death(&mut self, position: Vector3<f32>) {
        if self.nearest_active_raid_center(position).is_some() {
            self.worlds.raid_events.push(RaidEvent::VillagerKilled);
        }
    }

    fn nearest_active_raid_center(&self, position: Vector3<f32>) -> Option<Pos> {
        self.worlds
            .raids
            .active()
            .map(|raid| raid.center)
            .min_by(|a, b| {
                let da = (a.x as f32 - position.x).powi(2) + (a.z as f32 - position.z).powi(2);
                let db = (b.x as f32 - position.x).powi(2) + (b.z as f32 - position.z).powi(2);
                da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
            })
    }

    /// `AbstractHorse.setOffspringAttributes` : les poulains nés depuis
    /// `mob_len_before` héritent vitesse/jump/santé de leurs deux parents avec
    /// mutation. `breeding::resolve_breeding` place le bébé au milieu exact des
    /// parents, ce qui permet de retrouver la paire sans modifier ce module.
    fn inherit_new_horse_foals(&mut self, mob_len_before: usize) {
        for bi in mob_len_before..self.mobs.len() {
            if !self.mobs[bi].baby
                || !crate::entity::mob::is_horse_like(self.mobs[bi].kind)
            {
                continue;
            }
            let baby_pos = self.mobs[bi].position;
            let baby_kind = self.mobs[bi].kind;
            let mut pair = None;
            for i in 0..mob_len_before {
                if !crate::entity::mob::is_horse_like(self.mobs[i].kind)
                    || self.mobs[i].baby
                    || self.mobs[i].breed_cooldown != breeding::BREED_COOLDOWN_TICKS
                {
                    continue;
                }
                for j in (i + 1)..mob_len_before {
                    if !crate::entity::mob::is_horse_like(self.mobs[j].kind)
                        || self.mobs[j].baby
                        || self.mobs[j].breed_cooldown != breeding::BREED_COOLDOWN_TICKS
                    {
                        continue;
                    }
                    if breeding::offspring_kind(self.mobs[i].kind, self.mobs[j].kind)
                        != Some(baby_kind)
                    {
                        continue;
                    }
                    let mid = Vector3::new(
                        (self.mobs[i].position.x + self.mobs[j].position.x) * 0.5,
                        self.mobs[i].position.y.max(self.mobs[j].position.y),
                        (self.mobs[i].position.z + self.mobs[j].position.z) * 0.5,
                    );
                    if (mid - baby_pos).magnitude2() < 1.0e-4 {
                        pair = Some((i, j));
                        break;
                    }
                }
                if pair.is_some() {
                    break;
                }
            }
            if let Some((i, j)) = pair {
                let (max_a, speed_a, jump_a) = (
                    self.mobs[i].horse_max_health,
                    self.mobs[i].horse_movement_speed,
                    self.mobs[i].horse_jump_strength,
                );
                let (max_b, speed_b, jump_b) = (
                    self.mobs[j].horse_max_health,
                    self.mobs[j].horse_movement_speed,
                    self.mobs[j].horse_jump_strength,
                );
                // `setOffspringAttribute` utilise `this.random` (parent
                // initiateur) ; le PRNG du parent `i` est avancé une fois.
                let mut seed = self.mobs[i].rng;
                let (max, speed, jump) = crate::entity::mob::inherit_horse_attributes(
                    max_a, speed_a, jump_a, max_b, speed_b, jump_b, &mut seed,
                );
                self.mobs[i].rng = seed;
                self.mobs[bi].horse_max_health = max;
                self.mobs[bi].horse_movement_speed = speed;
                self.mobs[bi].horse_jump_strength = jump;
                self.mobs[bi].health = max;
            }
        }
    }

    /// Un tick pour les bateaux et wagonnets, avec lecture du monde.
    ///
    /// Porte aussi la **monte** : `LocalPlayer.rideTick` pose les entrées du
    /// bateau (`Boat.setInput`), `LivingEntity.travel` pilote le cheval
    /// (`getRiddenInput`/`tickRidden`) et `Entity.positionRider` replace le
    /// cavalier après le tick de la monture.
    pub fn tick_vehicles(&mut self) {
        // `HorseInventoryMenu` ouvert : les slots selle/armure/coffre sont
        // réécrits dans le mob chaque tick (l'écran reste la source de vérité
        // tant qu'il est ouvert ; aucune dépendance à `close_container`).
        if let Some(container) = &self.container {
            if let (Some(index), Some(state)) = (container.horse_entity, &container.horse) {
                if let Some(mob) = self.mobs.get_mut(index) {
                    state.sync_to_mob(mob);
                }
            }
        }
        // `ChestBoat` / wagonnet-conteneur ouverts : les slots du menu sont
        // réécrits dans l'entité chaque tick (la fenêtre reste la source de
        // vérité tant qu'elle est ouverte).
        if let Some(c) = self.container.as_mut() {
            if let Some(i) = c.boat_entity {
                if let Some(boat) = self.worlds.boats.get_mut(i) {
                    if boat.chest {
                        boat.inventory = c.chest.slots.to_vec();
                    }
                }
            }
            if let Some(i) = c.minecart_entity {
                if let Some(cart) = self.worlds.minecarts.get_mut(i) {
                    match c.kind {
                        crate::container::ContainerKind::Chest => {
                            cart.inventory = c.chest.slots[..27].to_vec();
                        }
                        crate::container::ContainerKind::Hopper => {
                            cart.inventory = c.hopper.slots.to_vec();
                        }
                        _ => {}
                    }
                }
            }
        }
        // `LocalPlayer.rideTick` : accroupi = descente (`Entity.stopRiding`).
        if self
            .player
            .as_ref()
            .is_some_and(|p| p.riding.is_some() && p.last_input.sneak)
        {
            self.dismount_vehicle();
        }
        let riding = self.player.and_then(|p| p.riding);
        let last_input = self.player.map(|p| p.last_input).unwrap_or_default();
        let camera_yaw = self.player.map(|p| p.camera.yaw).unwrap_or(0.0);
        let camera_pitch = self.player.map(|p| p.camera.pitch).unwrap_or(0.0);
        let horse_jump = self.player.and_then(|p| p.pending_horse_jump);
        if let Some(p) = &mut self.player {
            p.pending_horse_jump = None;
        }

        // Entrées du bateau avant son tick (`Boat.controlBoat`).
        if let Some(VehicleRef::Boat(i)) = riding {
            if let Some(boat) = self.worlds.boats.get_mut(i) {
                boat.set_input(
                    last_input.left,
                    last_input.right,
                    last_input.forward,
                    last_input.backward,
                );
            }
        }

        let mut events: Vec<VehicleEvent> = Vec::new();
        let mut rider_world_pos: Option<(f32, f32, f32, bool)> = None;
        let mut redstone_dirty: Vec<(i32, i32)> = Vec::new();
        // Objets en main/secondaire : `Pig/Strider.getControllingPassenger`
        // exige `carrot_on_a_stick` / `warped_fungus_on_a_stick` dans l'une
        // des deux mains.
        let stack_name = |stack: ItemStack| -> Option<&'static str> {
            if stack.is_empty() {
                return None;
            }
            if stack.item {
                crate::minecraft_data::item_name_by_id(stack.id as u32)
            } else {
                None
            }
        };
        let main_name = stack_name(self.inventory.selected_stack());
        let off_name = stack_name(self.inventory.slots[crate::inventory::OFFHAND_SLOT]);
        let holds_carrot_stick = main_name == Some("carrot_on_a_stick")
            || off_name == Some("carrot_on_a_stick");
        let holds_fungus_stick = main_name == Some("warped_fungus_on_a_stick")
            || off_name == Some("warped_fungus_on_a_stick");
        let player_uuid = self
            .java_player_source
            .as_ref()
            .and_then(|p| p.uuid)
            .unwrap_or(villager::LOCAL_PLAYER_UUID);
        // Équidé sauvage monté : ruades (`RunAroundLikeCrazyGoal`).
        let mut untamed_eject: Option<(Vector3<f32>, Option<&'static str>)> = None;
        let mut untamed_tamed: Option<Vector3<f32>> = None;
        let spawner_player = self
            .player
            .map(|p| [p.position.x as f64, p.position.y as f64, p.position.z as f64]);
        let mut spawner_waves: Vec<(usize, crate::world::block_entity::SpawnWave)> = Vec::new();
        let mut minecart_commands: Vec<(u64, String)> = Vec::new();
        if let Ok(mut world) = self.world.lock() {
            // Même règle que les mobs : une entité d'un chunk déchargé n'est
            // pas tickée (Vanilla `EntityTickList`). Sinon le bateau/wagonnet
            // laissé derrière tombait à travers le vide.
            let loaded = |world: &crate::world::world::World, p: cgmath::Vector3<f32>| {
                let cx = (p.x.floor() as i32)
                    .div_euclid(crate::world::chunk::CHUNK_SIZE_X as i32);
                let cz = (p.z.floor() as i32)
                    .div_euclid(crate::world::chunk::CHUNK_SIZE_Z as i32);
                world.get_chunk(cx, cz).is_some()
            };
            // PRNG du niveau partagé (`Level.random`) pour
            // `HoneyBlock.maybeDoSlideEffects` des bateaux/wagonnets (deux
            // tirages `nextInt(5)` par entité qui glisse).
            let mut world_rng = world.random_tick_rng;
            if world_rng == 0 {
                world_rng = 1;
            }
            for boat in &mut self.worlds.boats {
                if !loaded(&world, boat.position) {
                    continue;
                }
                events.extend(boat.tick(&world));
                // `Boat.tick` → `checkInsideBlocks` → `HoneyBlock.entityInside` :
                // glissement le long du miel et effets (son/particules 1/5).
                if let Some(ev) = boat.apply_honey_slide(&world, &mut world_rng) {
                    events.push(ev);
                }
                // `WaterlilyBlock.entityInside` : un bateau dont l'AABB
                // recoupe un `lily_pad` le détruit (`destroyBlock(pos, true,
                // boat)`) — butin de bloc et son de casse différés vers les
                // files du monde (mêmes drains que les autres blocs cassés).
                let aabb = boat.aabb();
                let x0 = (aabb[0] as f64 + 1.0e-7).floor() as i32;
                let y0 = (aabb[1] as f64 + 1.0e-7).floor() as i32;
                let z0 = (aabb[2] as f64 + 1.0e-7).floor() as i32;
                let x1 = (aabb[3] as f64 - 1.0e-7).floor() as i32;
                let y1 = (aabb[4] as f64 - 1.0e-7).floor() as i32;
                let z1 = (aabb[5] as f64 - 1.0e-7).floor() as i32;
                for x in x0..=x1 {
                    for y in y0..=y1 {
                        for z in z0..=z1 {
                            let state = world.get_state_world(x, y, z);
                            let block = crate::world::block::block_of_state(state);
                            if crate::minecraft_data::block_name(block) != "lily_pad" {
                                continue;
                            }
                            world.set_block_world(
                                x,
                                y,
                                z,
                                crate::world::chunk::BLOCK_AIR,
                            );
                            world.pending_piston_drops.push(((x, y, z), state));
                            world.pending_block_sounds.push((
                                (x, y, z),
                                "block.big_dripleaf.break",
                                1.0,
                                1.0,
                            ));
                        }
                    }
                }
            }
            // Rails détecteurs/activateurs traversés ce tick
            // (`onMinecartPass`) : appliqués après le tick des wagonnets.
            let mut rail_passes: Vec<((i32, i32, i32), crate::redstone::MinecartKind)> =
                Vec::new();
            let game_time = world.ticks.now() as i64;
            for cart_index in 0..self.worlds.minecarts.len() {
                let minecart = &mut self.worlds.minecarts[cart_index];
                if !loaded(&world, minecart.position) {
                    continue;
                }
                events.extend(minecart.tick(&world));
                // `AbstractMinecart.tick` → `checkInsideBlocks` →
                // `HoneyBlock.entityInside` : glissement + effets.
                if let Some(ev) = minecart.apply_honey_slide(&world, &mut world_rng) {
                    events.push(ev);
                }
                // `MinecartCommandBlock.activateMinecart(..., powered=true)` :
                // exécute la commande sur rail activateur alimenté (cooldown 4
                // ticks, `BaseCommandBlock.performCommand`).
                if minecart.kind == crate::world::vehicle::MinecartKind::CommandBlock
                    && minecart.activator_powered
                {
                    if let Some(command) =
                        minecart.try_activate_command_block(game_time)
                    {
                        minecart_commands.push((minecart.command_block_id, command));
                    }
                }
                // `MinecartSpawner.tick` : `BaseSpawner.serverTick` sur la
                // position bloc du wagonnet ; la vague est appliquée hors du
                // verrou du monde (validation de collision).
                if minecart.kind == crate::world::vehicle::MinecartKind::Spawner {
                    if let Some(spawner) = minecart.spawner.as_mut() {
                        let pos = (
                            minecart.position.x.floor() as i32,
                            minecart.position.y.floor() as i32,
                            minecart.position.z.floor() as i32,
                        );
                        let wave = crate::world::block_entity::spawner::with_rng(|rng| {
                            spawner.tick(pos, spawner_player, rng);
                            spawner.take_pending_wave()
                        });
                        if let Some(wave) = wave {
                            spawner_waves.push((cart_index, wave));
                        }
                    }
                }
                if let (Some(pos), Some(info)) = (minecart.rail_pos, minecart.rail) {
                    if matches!(
                        info.kind,
                        crate::world::vehicle::RailKind::Detector
                            | crate::world::vehicle::RailKind::Activator
                    ) {
                        use crate::world::vehicle::MinecartKind as VK;
                        let kind = match minecart.kind {
                            VK::Tnt => crate::redstone::MinecartKind::Tnt,
                            VK::CommandBlock => crate::redstone::MinecartKind::CommandBlock,
                            VK::Hopper => crate::redstone::MinecartKind::Hopper,
                            VK::Spawner => crate::redstone::MinecartKind::Spawner,
                            VK::Rideable | VK::Chest | VK::Furnace => {
                                crate::redstone::MinecartKind::Normal
                            }
                        };
                        rail_passes.push((pos, kind));
                    }
                }
                // `MinecartHopper.tick` : aspiration du conteneur au-dessus
                // et des `ItemEntity` proches (`suckInItems`).
                if minecart.kind == crate::world::vehicle::MinecartKind::Hopper {
                    let _ = crate::world::block_entity::hopper::hopper_minecart_suck_with_world(
                        minecart,
                        &mut self.items,
                        Some(&world),
                    );
                }
            }
            world.random_tick_rng = world_rng;
            if !rail_passes.is_empty() {
                // Sondes à jour (positions après tick) pour
                // `minecart_on_rail`/la sortie analogique lue par le rail
                // détecteur (`check_pressed`).
                let probes = self.collect_minecart_probes();
                crate::redstone::integration::set_minecart_probes(probes);
                for (pos, kind) in rail_passes {
                    let (_, dirty) = world.redstone_minecart_pass(pos, kind);
                    redstone_dirty.extend(dirty);
                }
            }
            // Cheval monté : `LivingEntity.travel` (branche montée). L'IA
            // générique du mob est court-circuitée plus bas.
            if let Some(VehicleRef::Horse(i)) = riding {
                if let Some(horse) = self.mobs.get_mut(i) {
                    let in_water = {
                        let bx = horse.position.x.floor() as i32;
                        let by = horse.position.y.floor() as i32;
                        let bz = horse.position.z.floor() as i32;
                        crate::world::fluid::is_water_state(world.get_state_world(bx, by, bz))
                    };
                    // `Camel.tick` (horloge de pose, cooldown/bascule du dash)
                    // n'est pas exécuté par l'IA suspendue pendant la monte.
                    if horse.kind == MobKind::Camel {
                        horse.camel_tick_mounted(in_water);
                    }
                    // `RunAroundLikeCrazyGoal` : monture sauvage, tirage
                    // 1/50 par tick ; `nextInt(maxTemper) < temper` →
                    // `tameWithName`, sinon `modifyTemper(5)` + éjection +
                    // `makeMad()`. Le déplacement de panique du cheval sauvage
                    // n'est pas simulé (écart documenté).
                    if crate::entity::mob::is_horse_like(horse.kind) && !horse.horse_tamed {
                        if crate::entity::rand_int(&mut horse.rng, breeding::HORSE_BUCK_CHANCE)
                            == 0
                        {
                            let max_temper = breeding::horse_max_temper(horse.kind);
                            if max_temper > 0
                                && crate::entity::rand_int(&mut horse.rng, max_temper as u32)
                                    < horse.horse_temper.max(0) as u32
                            {
                                horse.horse_tamed = true;
                                horse.horse_owner = Some(player_uuid);
                                untamed_tamed = Some(horse.position);
                            } else {
                                horse.horse_temper = (horse.horse_temper
                                    + breeding::HORSE_BUCK_TEMPER_GAIN)
                                    .min(max_temper);
                                // `RunAroundLikeCrazyGoal` → `makeMad()`.
                                horse.horse_make_mad();
                                untamed_eject = Some((
                                    horse.position,
                                    breeding::horse_angry_sound(horse.kind),
                                ));
                            }
                        }
                    }
                    // `AbstractHorse.tick` continue pendant la monte (queue,
                    // animations) ; le repas d'herbe est désactivé (cavalière).
                    // Exécuté après la décision de ruade pour ne pas décaler
                    // les tirages RNG des buts (ordre Vanilla du tirage 1/50).
                    horse.tick_mounted_horse_anim(&world);
                    let controlled = match horse.kind {
                        MobKind::Pig => horse.is_saddled() && holds_carrot_stick,
                        MobKind::Strider => horse.is_saddled() && holds_fungus_stick,
                        _ => horse.horse_tamed && horse.horse_saddled,
                    };
                    if !controlled {
                        // Pas de contrôle sans selle/apprivoisement (ou sans
                        // l'objet-au-bout-d'un-bâton pour cochon/strider) : la
                        // monture reste sur place (gravité/collision déjà
                        // portées par le sol du monde).
                        horse.velocity = Vector3::new(0.0, 0.0, 0.0);
                    } else {
                    let is_camel = horse.kind == MobKind::Camel;
                    let steerable = horse.is_item_steerable();
                    let refuse = horse.camel_refuse_to_move();
                    let before = horse.position;
                    let friction = crate::world::block::friction_below(
                        &world,
                        horse.position.x,
                        horse.position.y,
                        horse.position.z,
                    );
                    let (input, ridden_speed) = if steerable {
                        // `Strider.tick` : le modificateur de suffocation est
                        // recalculé avant `travelRidden` (l'IA est suspendue).
                        if horse.kind == MobKind::Strider {
                            horse.strider_tick_suffocation(&world);
                        }
                        // `Pig/Strider.tickRidden` : setRot(yaw joueur,
                        // xRot×0,5), `steering.tickBoost()`, puis
                        // `getRiddenInput` = `(0, 0, 1)` (avance continue) et
                        // `getRiddenSpeed` (facteur boost/suffocation).
                        horse.yaw = camera_yaw.rem_euclid(360.0);
                        horse.head_yaw = horse.yaw;
                        horse.head_pitch = camera_pitch * 0.5;
                        horse.steering_tick_boost();
                        (
                            Vector3::new(0.0, 0.0, 1.0),
                            horse.steering_ridden_speed(),
                        )
                    } else {
                    // `AbstractHorse.getRiddenRotation` : lacet du cavalier,
                    // pitch divisé par deux. `Camel.getRiddenRotation`
                    // conserve la rotation courante tant qu'il refuse de
                    // bouger (assis / transition de pose).
                    if !(is_camel && refuse) {
                        horse.yaw = camera_yaw.rem_euclid(360.0);
                        horse.head_yaw = horse.yaw;
                        horse.head_pitch = camera_pitch * 0.5;
                    }

                    let forward = if last_input.forward {
                        1.0
                    } else if last_input.backward {
                        -1.0
                    } else {
                        0.0
                    };
                    let strafe = if last_input.left {
                        -1.0
                    } else if last_input.right {
                        1.0
                    } else {
                        0.0
                    };
                    // `Camel.getRiddenInput` renvoie ZERO s'il refuse de bouger.
                    let input = if is_camel && refuse {
                        Vector3::new(0.0, 0.0, 0.0)
                    } else {
                        crate::world::vehicle::horse_ridden_input(forward, strafe)
                    };

                    if horse.on_ground {
                        horse.horse_jumping = false;
                        if let Some(scale) = horse_jump {
                            if is_camel {
                                // `Camel.executeRidersJump` : dash (uniquement
                                // sellé, cooldown 0, au sol, hors refus).
                                let jump_boost =
                                    crate::physics::player::jump_boost_power(&horse.effects);
                                horse.execute_camel_dash(scale, jump_boost);
                            } else {
                                horse.execute_horse_jump(scale, input.z);
                            }
                        }
                    }
                    if is_camel {
                        // `Camel.tickRidden` : entrée avant → se lève.
                        horse.camel_tick_ridden(forward);
                    }
                    if is_camel && horse.camel_refuse_to_move() && horse.on_ground {
                        // `Camel.travel` : au sol, assis/en transition, la
                        // composante horizontale est annulée.
                        horse.velocity.x = 0.0;
                        horse.velocity.z = 0.0;
                    }
                    let ridden_speed = if is_camel {
                        horse.ridden_speed_for(last_input.sprint)
                    } else {
                        horse.horse_ridden_speed()
                    };
                    (input, ridden_speed)
                    };
                    horse.horse_travel_ridden_speed(
                        input,
                        horse.on_ground,
                        friction,
                        ridden_speed,
                    );
                    horse.position += horse.velocity;

                    // Collision minimale : sol sous les pieds, et refus du
                    // déplacement horizontal dans un bloc plein. Le bloc
                    // traversé aux pieds (`feet_y`) est le sol si la monture
                    // descendait de sa face supérieure (pieds tombés sous
                    // `feet_y + 1` par le pas de gravité) : on la remonte dessus.
                    let feet_y = horse.position.y.floor() as i32;
                    let bx = horse.position.x.floor() as i32;
                    let bz = horse.position.z.floor() as i32;
                    let below_state = world.get_state_world(bx, feet_y - 1, bz);
                    let inside_state = world.get_state_world(bx, feet_y, bz);
                    let below = crate::world::block::block_of_state(below_state);
                    let inside = crate::world::block::block_of_state(inside_state);
                    let below_water = crate::world::fluid::is_water_state(below_state);
                    let inside_water = crate::world::fluid::is_water_state(inside_state);
                    // Le strider nage/ marche sur la lave (`strider_float`).
                    let lava_passable = horse.kind == MobKind::Strider
                        && (inside == crate::world::chunk::BLOCK_LAVA
                            || below == crate::world::chunk::BLOCK_LAVA);
                    let mut landed_on_top = false;
                    if inside != crate::world::chunk::BLOCK_AIR
                        && !inside_water
                        && !(horse.kind == MobKind::Strider
                            && inside == crate::world::chunk::BLOCK_LAVA)
                    {
                        let top = (feet_y + 1) as f32;
                        if before.y >= top - 0.15 && horse.velocity.y <= 0.0 {
                            horse.position.y = top;
                            horse.velocity.y = 0.0;
                            horse.on_ground = true;
                            landed_on_top = true;
                        } else {
                            horse.position.x = before.x;
                            horse.position.z = before.z;
                            horse.velocity.x = 0.0;
                            horse.velocity.z = 0.0;
                        }
                    }
                    if !landed_on_top {
                        if below != crate::world::chunk::BLOCK_AIR
                            && !below_water
                            && !(horse.kind == MobKind::Strider
                                && below == crate::world::chunk::BLOCK_LAVA)
                        {
                            let ground = feet_y as f32;
                            if horse.position.y <= ground {
                                horse.position.y = ground;
                                horse.velocity.y = 0.0;
                                horse.on_ground = true;
                            }
                        } else {
                            horse.on_ground = false;
                        }
                    }
                    if horse.position.y < -64.0 {
                        horse.position.y = -64.0;
                        horse.velocity.y = 0.0;
                    }
                    if horse.kind == MobKind::Strider {
                        let _ = lava_passable;
                        horse.strider_float(&world);
                    }
                    }
                }
            }

            // `Entity.positionRider` : le passager suit la monture.
            match riding {
                Some(VehicleRef::Boat(i)) => {
                    if let Some(boat) = self.worlds.boats.get(i) {
                        let seat = boat
                            .passengers
                            .iter()
                            .position(|s| *s == Some(0))
                            .unwrap_or(0);
                        let off = boat.seat_x_offset(seat);
                        let rad = boat.yaw.to_radians();
                        rider_world_pos = Some((
                            boat.position.x + rad.sin() * off,
                            boat.position.y
                                + boat.passengers_riding_offset()
                                + PLAYER_MY_RIDING_OFFSET,
                            boat.position.z - rad.cos() * off,
                            false,
                        ));
                    }
                }
                Some(VehicleRef::Minecart(i)) => {
                    if let Some(cart) = self.worlds.minecarts.get(i) {
                        rider_world_pos = Some((
                            cart.position.x,
                            cart.position.y
                                + cart.passengers_riding_offset()
                                + PLAYER_MY_RIDING_OFFSET,
                            cart.position.z,
                            false,
                        ));
                    }
                }
                Some(VehicleRef::Horse(i)) => {
                    if let Some(horse) = self.mobs.get(i) {
                        rider_world_pos = Some((
                            horse.position.x,
                            horse.position.y + horse.horse_riding_offset() + PLAYER_MY_RIDING_OFFSET,
                            horse.position.z,
                            horse.on_ground,
                        ));
                    }
                }
                None => {}
            }
        }
        // Commandes des wagonnets de bloc de commande : mises en file sous un
        // verrou court, hors de la boucle des wagonnets (le closure `loaded`
        // emprunte le monde immuablement).
        if !minecart_commands.is_empty() {
            if let Ok(mut world) = self.world.lock() {
                for (id, command) in minecart_commands {
                    world.queue_minecart_command(id, command);
                }
            }
        }
        // Vagues des wagonnets-générateurs : même validation que les blocs
        // (`spawn_wave_mobs`), puis `BaseSpawner.delay` si au moins un mob est
        // né (`if (flag) this.delay(...)`).
        for (cart_index, wave) in spawner_waves {
            let spawned_any = self.spawn_wave_mobs(&wave);
            if spawned_any {
                if let Some(cart) = self.worlds.minecarts.get_mut(cart_index) {
                    if let Some(spawner) = cart.spawner.as_mut() {
                        crate::world::block_entity::spawner::with_rng(|rng| {
                            spawner.delay(rng);
                        });
                    }
                }
            }
        }
        if !redstone_dirty.is_empty() {
            if let Some(mesher) = &self.mesher {
                for key in redstone_dirty {
                    mesher.request_mesh(key);
                }
            }
        }
        // Wagonnet-entonnoir ouvert : reporter les slots éventuellement
        // remplis par l'aspiration (`hopper_minecart_suck`) dans le menu.
        if let Some(c) = self.container.as_mut() {
            if matches!(c.kind, crate::container::ContainerKind::Hopper) {
                if let Some(i) = c.minecart_entity {
                    if let Some(cart) = self.worlds.minecarts.get(i) {
                        if cart.inventory.len() == c.hopper.slots.len() {
                            c.hopper.slots.copy_from_slice(&cart.inventory);
                        }
                    }
                }
            }
        }
        if let (Some(p), Some((x, y, z, on_ground))) = (&mut self.player, rider_world_pos) {
            p.position = Point3::new(x, y, z);
            p.velocity = Vector3::new(0.0, 0.0, 0.0);
            p.on_ground = on_ground;
        }
        // Ruade d'un équidé sauvage : éjection + `makeMad` (son).
        if let Some((pos, sound)) = untamed_eject {
            self.dismount_vehicle();
            if let (Some(sound), Some(a)) = (sound, &mut self.audio) {
                a.play_named(
                    sound,
                    crate::audio::SoundCategory::Neutral,
                    [pos.x, pos.y + 1.0, pos.z],
                    0.8,
                    1.0,
                );
            }
        }
        // Domptage réussi (`tameWithName` : `Owner` + `Tame`, événement 7) :
        // le cavalier reste en place, le cheval est apprivoisé.
        if let Some(pos) = untamed_tamed {
            if let Some(i) = match riding {
                Some(VehicleRef::Horse(i)) => Some(i),
                _ => None,
            } {
                if let Some(horse) = self.mobs.get_mut(i) {
                    // `AbstractHorse.tameWithName` → `broadcastEntityEvent(7)`.
                    let _ = pos;
                    horse.spawn_particle_event(
                        crate::entity::mob::MobParticleKind::Heart,
                        7,
                        0.5,
                    );
                    horse.velocity = Vector3::new(0.0, 0.0, 0.0);
                }
            }
        }
        // Consommation : on conserve un journal borné (rendu/sons futurs).
        // `MinecartTNT.explode` → `Level.explode` : la vraie explosion Vanilla
        // (blocs, drops, dégâts/recul des cibles publiées par `frame`). Les
        // files `explosion::take_*` sont drainées plus loin dans le tick.
        let blasts: Vec<(Vector3<f32>, f32)> = events
            .iter()
            .filter_map(|event| match event {
                VehicleEvent::Explode { position, radius } => Some((*position, *radius)),
                _ => None,
            })
            .collect();
        let tnt_decay = self.game_rules.get("tntExplosionDropDecay") != 0;
        for (position, radius) in blasts {
            if let Ok(mut world) = self.world.lock() {
                crate::world::block_entity::explosion::explode_with_decay(
                    &mut world,
                    [position.x as f64, position.y as f64, position.z as f64],
                    radius,
                    tnt_decay,
                );
            }
        }
        self.worlds.vehicle_events.extend(events);
        if self.worlds.vehicle_events.len() > 128 {
            let drain = self.worlds.vehicle_events.len() - 128;
            self.worlds.vehicle_events.drain(0..drain);
        }
    }

    /// Sondes des wagonnets de l'app pour le noyau redstone (rails détecteurs
    /// et sortie analogique des wagonnets-conteneurs).
    fn collect_minecart_probes(&self) -> Vec<crate::redstone::integration::MinecartProbe> {
        use crate::redstone::integration::MinecartProbe;
        use crate::world::vehicle::MinecartKind as VK;
        let mut probes = Vec::with_capacity(self.worlds.minecarts.len());
        for cart in &self.worlds.minecarts {
            let kind = match cart.kind {
                VK::Tnt => crate::redstone::MinecartKind::Tnt,
                VK::CommandBlock => crate::redstone::MinecartKind::CommandBlock,
                VK::Hopper => crate::redstone::MinecartKind::Hopper,
                VK::Spawner => crate::redstone::MinecartKind::Spawner,
                VK::Rideable | VK::Chest | VK::Furnace => {
                    crate::redstone::MinecartKind::Normal
                }
            };
            let analog_output = match cart.kind {
                VK::Chest | VK::Hopper => Some(
                    crate::world::block_entity::signal_from_slots(&cart.inventory),
                ),
                _ => None,
            };
            probes.push(MinecartProbe::new(
                [cart.position.x, cart.position.y, cart.position.z],
                kind,
                analog_output,
            ));
        }
        probes
    }

    /// Publie les entités de l'app dans les instantanés thread-local lus par
    /// `redstone::integration::WorldRedstone` pendant `World::tick` :
    ///   · `set_extra_trigger_entities` : mobs vivants, items, armor stands,
    ///     bateaux, wagonnets et projectiles (`Entity.checkInsideBlocks` des
    ///     plaques de pression et fils de déclenchement ; un bat et un armor
    ///     stand marqueur sont `isIgnoringBlockTriggers()`, cf. Vanilla) ;
    ///   · `set_minecart_probes` : wagonnets (`DetectorRailBlock.`
    ///     `getInteractingMinecartOfType` / sortie analogique des conteneurs).
    ///
    /// Le joueur est ajouté séparément par `WorldRedstone::all_trigger_contacts`
    /// depuis `spawner::player_position` (AABB 0,6 × 1,8).
    pub fn publish_redstone_entity_snapshots(&self) {
        use crate::redstone::integration::{
            set_extra_trigger_entities, set_item_frame_probes, set_minecart_probes,
            ItemFrameProbe,
        };
        use crate::redstone::{EntityAabb, EntityContact};
        let mk = |min: [f32; 3], max: [f32; 3], living: bool, ignoring: bool| EntityContact {
            aabb: EntityAabb::new(
                [min[0] as f64, min[1] as f64, min[2] as f64],
                [max[0] as f64, max[1] as f64, max[2] as f64],
            ),
            living,
            spectator: false,
            ignoring_block_triggers: ignoring,
        };
        let mut contacts: Vec<EntityContact> = Vec::new();
        for m in &self.mobs {
            if m.is_dead() {
                continue;
            }
            let a = m.aabb();
            contacts.push(mk(
                [a.min.x, a.min.y, a.min.z],
                [a.max.x, a.max.y, a.max.z],
                true,
                m.kind == MobKind::Bat,
            ));
        }
        for item in &self.items {
            let a = item.aabb();
            contacts.push(mk(
                [a.min.x, a.min.y, a.min.z],
                [a.max.x, a.max.y, a.max.z],
                false,
                false,
            ));
        }
        for stand in &self.worlds.armor_stands {
            let a = stand.aabb();
            contacts.push(mk(
                [a.min.x, a.min.y, a.min.z],
                [a.max.x, a.max.y, a.max.z],
                true,
                stand.marker,
            ));
        }
        for boat in &self.worlds.boats {
            let b = boat.aabb();
            contacts.push(mk([b[0], b[1], b[2]], [b[3], b[4], b[5]], false, false));
        }
        let probes = self.collect_minecart_probes();
        for probe in &probes {
            contacts.push(mk(probe.aabb_min, probe.aabb_max, false, false));
        }
        crate::entity::mob::projectile::with_projectiles(|list| {
            for p in list {
                if p.is_removed() {
                    continue;
                }
                let a = p.aabb();
                contacts.push(mk(
                    [a.min.x, a.min.y, a.min.z],
                    [a.max.x, a.max.y, a.max.z],
                    false,
                    false,
                ));
            }
        });
        set_extra_trigger_entities(contacts);
        set_minecart_probes(probes);
        // `ComparatorBlock.getItemFrame` : sonde des cadres d'objet
        // (`ItemFrame.getAnalogOutput` = 0 vide, sinon rotation % 8 + 1).
        let frame_probes: Vec<ItemFrameProbe> = self
            .worlds
            .decorations
            .iter()
            .filter_map(|dec| match dec {
                crate::entity::decoration::Decoration::Frame(frame) => {
                    let dir = match frame.direction {
                        crate::world::chunk::Face::Down => crate::redstone::Dir::Down,
                        crate::world::chunk::Face::Up => crate::redstone::Dir::Up,
                        crate::world::chunk::Face::North => crate::redstone::Dir::North,
                        crate::world::chunk::Face::South => crate::redstone::Dir::South,
                        crate::world::chunk::Face::West => crate::redstone::Dir::West,
                        crate::world::chunk::Face::East => crate::redstone::Dir::East,
                    };
                    let output = if frame.item.is_empty() {
                        0
                    } else {
                        (frame.rotation % 8) + 1
                    };
                    Some(ItemFrameProbe {
                        pos: (frame.tile[0], frame.tile[1], frame.tile[2]),
                        dir,
                        output,
                    })
                }
                _ => None,
            })
            .collect();
        set_item_frame_probes(frame_probes);
    }

    /// Fait apparaître un bateau (item utilisé, `/summon` futur, test).
    pub fn spawn_boat_at(&mut self, kind: BoatKind, chest: bool, position: Vector3<f32>) -> usize {
        let boat = if chest {
            Boat::with_chest(kind, position)
        } else {
            Boat::new(kind, position)
        };
        self.worlds.boats.push(boat);
        self.worlds.boats.len() - 1
    }

    /// Fait apparaître un wagonnet (item utilisé, test).
    pub fn spawn_minecart_at(&mut self, kind: MinecartKind, position: Vector3<f32>) -> usize {
        self.worlds.minecarts.push(Minecart::new(kind, position));
        self.worlds.minecarts.len() - 1
    }

    /// `ZombieVillager.mobInteract` : pomme dorée en main sur un villageois
    /// zombie **affaibli** (`WEAKNESS`) → lance la guérison
    /// (`startConverting(player, random.nextInt(2401) + 3600)`), consomme la
    /// pomme hors créatif et joue `entity.zombie_villager.cure`.
    ///
    /// Sans faiblesse, l'interaction est `CONSUME` : le clic est absorbé (la
    /// pomme n'est pas consommée) pour ne pas poser de bloc derrière.
    /// La pomme dorée enchantée n'est **pas** acceptée (`Items.GOLDEN_APPLE`).
    pub fn try_cure_zombie_villager(&mut self) -> bool {
        if !self.game_mode.can_interact() {
            return false;
        }
        let stack = self.inventory.selected_stack();
        if !stack.item
            || crate::minecraft_data::item_name_by_id(stack.id as u32) != Some("golden_apple")
        {
            return false;
        }
        let Some(player) = self.player else {
            return false;
        };
        let p = Vector3::new(player.position.x, player.position.y, player.position.z);
        let reach: f32 = if self.game_mode.is_creative_like() {
            5.0
        } else {
            3.0
        };
        let mut best: Option<(usize, f32)> = None;
        for (i, mob) in self.mobs.iter().enumerate() {
            if mob.kind != MobKind::ZombieVillager || mob.is_dead() {
                continue;
            }
            let d2 = (mob.position - p).magnitude2();
            if d2 <= reach * reach && best.map_or(true, |(_, bd)| d2 < bd) {
                best = Some((i, d2));
            }
        }
        let Some((i, _)) = best else {
            return false;
        };
        // Pas de faiblesse : `InteractionResult.CONSUME`, aucun item consommé.
        if !self.mobs[i].has_effect("minecraft:weakness") {
            return true;
        }
        let creative = self.game_mode.is_creative_like();
        if !creative {
            self.inventory.consume_held();
        }
        let starter = self
            .java_player_source
            .as_ref()
            .and_then(|p| p.uuid)
            .unwrap_or(villager::LOCAL_PLAYER_UUID);
        let duration =
            crate::entity::rand_int(&mut self.rng, 2401) as i32 + villager::VILLAGER_CONVERSION_WAIT_MIN;
        let difficulty = self.worlds.difficulty.min(3) as i32;
        let started = self.mobs[i].start_converting(Some(starter), duration, difficulty);
        if started {
            // `handleEntityEvent(16)` : `ZOMBIE_VILLAGER_CURE`, volume
            // `1 + rand`, pitch `rand × 0.7 + 0.3`.
            let pos = self.mobs[i].position;
            let volume = 1.0 + crate::entity::rand01(&mut self.rng);
            let pitch = crate::entity::rand01(&mut self.rng) * 0.7 + 0.3;
            if let Some(audio) = &mut self.audio {
                audio.play_named(
                    "entity.zombie_villager.cure",
                    crate::audio::SoundCategory::Hostile,
                    [pos.x, pos.y + 1.0, pos.z],
                    volume,
                    pitch,
                );
            }
        }
        true
    }

    /// `IronGolem.mobInteract` (IronGolem.java:220-238) : clic droit avec un
    /// **lingot de fer** sur le golem le plus proche (≤ 3 blocs) → `heal(25)`
    /// et `entity.iron_golem.repair` (pitch `1 + (rand − rand) × 0.2`).
    /// `PASS` (retourne faux, rien de consommé) si l'item n'est pas un lingot
    /// de fer ou si le golem est déjà à PV plein, comme Vanilla.
    pub fn try_repair_iron_golem(&mut self) -> bool {
        if !self.game_mode.can_interact() {
            return false;
        }
        let stack = self.inventory.selected_stack();
        if !stack.item
            || crate::minecraft_data::item_name_by_id(stack.id as u32) != Some("iron_ingot")
        {
            return false;
        }
        let Some(player) = self.player else {
            return false;
        };
        let p = Vector3::new(player.position.x, player.position.y, player.position.z);
        let reach: f32 = if self.game_mode.is_creative_like() {
            5.0
        } else {
            3.0
        };
        let mut best: Option<(usize, f32)> = None;
        for (i, mob) in self.mobs.iter().enumerate() {
            if mob.kind != MobKind::IronGolem || mob.is_dead() {
                continue;
            }
            let d2 = (mob.position - p).magnitude2();
            if d2 <= reach * reach && best.map_or(true, |(_, bd)| d2 < bd) {
                best = Some((i, d2));
            }
        }
        let Some((i, _)) = best else {
            return false;
        };
        let before = self.mobs[i].health;
        self.mobs[i].heal(crate::entity::mob::IRON_GOLEM_HEAL_AMOUNT);
        if self.mobs[i].health == before {
            return false;
        }
        let pos = self.mobs[i].position;
        let r1 = crate::entity::rand01(&mut self.rng);
        let r2 = crate::entity::rand01(&mut self.rng);
        let pitch = 1.0 + (r1 - r2) * 0.2;
        if let Some(audio) = &mut self.audio {
            audio.play_named(
                "entity.iron_golem.repair",
                crate::audio::SoundCategory::Hostile,
                [pos.x, pos.y + 1.0, pos.z],
                1.0,
                pitch,
            );
        }
        if !self.game_mode.is_creative_like() {
            self.inventory.consume_held();
        }
        // `InteractionResult.sidedSuccess` : la main est animée côté client.
        true
    }

    /// Ouvre le commerce du villageois le plus proche (≤ 3 blocs), comme
    /// `Villager.interact` / `MerchantMenu`.
    pub fn interact_nearest_villager(&mut self) -> bool {
        let Some(player) = self.player else {
            return false;
        };
        let p = Vector3::new(player.position.x, player.position.y, player.position.z);
        let mut best: Option<(usize, f32)> = None;
        for (i, mob) in self.mobs.iter().enumerate() {
            if mob.villager.is_none() || mob.is_dead() || mob.baby {
                continue;
            }
            // `Villager.mobInteract` : impossible de commercer avec un
            // villageois endormi ou sans offres.
            if mob
                .villager
                .as_ref()
                .is_some_and(|state| state.sleeping || state.offers().is_empty())
            {
                continue;
            }
            let d2 = (mob.position - p).magnitude2();
            if d2 <= villager::TRADE_RANGE * villager::TRADE_RANGE
                && best.map_or(true, |(_, bd)| d2 < bd)
            {
                best = Some((i, d2));
            }
        }
        let Some((i, _)) = best else {
            return false;
        };
        let Some(mut state) = self.mobs[i].villager.clone() else {
            return false;
        };
        if let Some(uuid) = self.java_player_source.as_ref().and_then(|p| p.uuid) {
            state.set_player_uuid(uuid);
        }
        self.worlds.open_villager = Some(i);
        self.open_villager(state);
        // `Villager.mobInteract` → `TALKED_TO_VILLAGER` (via l'ouverture du
        // menu marchand, `Stats.TALKED_TO_VILLAGER`).
        crate::statistics::stats().add_talked_to_villager();
        true
    }

    /// Partage de potins entre villageois proches (`Villager.gossip`, appelé
    /// par `TradeWithVillager`). Deux villageois à ≤ 4 blocs échangent jusqu'à
    /// 10 potins, au plus toutes les 1200 ticks (`lastGossipTime`).
    fn share_villager_gossip(&mut self) {
        let mut rng = self.rng;
        // Seuls les villageois forment des paires : indices croissants pour
        // conserver exactement l'ordre `(i, j)` et les tirages RNG de l'ancien
        // double balayage sur tous les mobs.
        let villagers: Vec<usize> = self
            .mobs
            .iter()
            .enumerate()
            .filter(|(_, mob)| mob.villager.is_some())
            .map(|(i, _)| i)
            .collect();
        for (a_idx, &i) in villagers.iter().enumerate() {
            let pos_i = self.mobs[i].position;
            for &j in &villagers[(a_idx + 1)..] {
                let pos_j = self.mobs[j].position;
                let delta = pos_i - pos_j;
                if delta.magnitude2() > 4.0 * 4.0 {
                    continue;
                }
                // Horloge du villageois (même valeur pour deux natifs ; pour
                // un import, `LastGossipDecay` sert de base).
                let time = self.mobs[i]
                    .villager
                    .as_ref()
                    .map_or(0, |villager| villager.game_time);
                let (before, after) = self.mobs.split_at_mut(j);
                if let (Some(a), Some(b)) = (
                    before[i].villager.as_mut(),
                    after[0].villager.as_mut(),
                ) {
                    a.gossip(b, &mut rng, time);
                }
            }
        }
        self.rng = rng;
    }

    /// `Villager.spawnGolemIfNeeded` (Villager.java:811-822) : au moins
    /// `HOW_MANY_VILLAGERS_NEED_TO_AGREE_TO_SPAWN_A_GOLEM` = 5 villageois
    /// consentants dans `AABB.inflate(10)` (le premier scanne, les autres sont
    /// comptés) → `SpawnUtil.trySpawnMob(IRON_GOLEM, MOB_SUMMONED, pos, 10, 8, 6,
    /// LEGACY_IRON_GOLEM)` (10 essais, ±8 en X/Z, +6/−6 en Y), puis
    /// `GolemSensor.golemDetected` (mémoire 600 ticks) : aucun nouveau golem
    /// tant qu'un golem est à ≤ 16 blocs.
    ///
    /// Écarts documentés : la sonde `GolemSensor` (cadence 200 ticks) est
    /// exécutée dans cette passe à 1 Hz au lieu du tick du Brain ; l'ordre des
    /// villageois est celui de `App::mobs` et la stratégie `LEGACY_IRON_GOLEM`
    /// est réduite à « sol solide + 3 blocs d'air ».
    fn tick_village_golems(&mut self) {
        let golems: Vec<Vector3<f32>> = self
            .mobs
            .iter()
            .filter(|m| m.kind == MobKind::IronGolem && m.is_alive())
            .map(|m| m.position)
            .collect();
        // `GolemSensor` : mémoire `GOLEM_DETECTED_RECENTLY` (600 ticks) si un
        // golem est dans la boîte gonflée (16, 16, 16) du villageois.
        for mob in &mut self.mobs {
            if !mob.is_alive() {
                continue;
            }
            if let Some(v) = mob.villager.as_mut() {
                v.tick_golem_sensor(mob.position, &golems);
            }
        }
        let villagers: Vec<Vector3<f32>> = self
            .mobs
            .iter()
            .filter(|m| {
                m.is_alive()
                    && m.villager
                        .as_ref()
                        .is_some_and(|v| v.wants_to_spawn_golem())
            })
            .map(|m| m.position)
            .collect();
        if villagers.len() < 5 {
            return;
        }
        let mut rng = self.rng;
        for anchor in &villagers {
            let anchor = *anchor;
            let agreeing = villagers
                .iter()
                .filter(|p| {
                    (p.x - anchor.x).abs() <= 10.0
                        && (p.y - anchor.y).abs() <= 10.0
                        && (p.z - anchor.z).abs() <= 10.0
                })
                .count();
            if agreeing < 5 {
                continue;
            }
            if self.try_spawn_village_golem(anchor, &mut rng) {
                self.rng = rng;
                // `list.forEach(GolemSensor::golemDetected)` : tous les
                // villageois du `AABB.inflate(10)` du créateur (ici autour de
                // l'ancre) reçoivent la mémoire de 600 ticks.
                for mob in &mut self.mobs {
                    if !mob.is_alive() {
                        continue;
                    }
                    let near = (mob.position.x - anchor.x).abs() <= 10.0
                        && (mob.position.y - anchor.y).abs() <= 10.0
                        && (mob.position.z - anchor.z).abs() <= 10.0;
                    if near {
                        if let Some(v) = mob.villager.as_mut() {
                            v.mark_golem_detected();
                        }
                    }
                }
                return;
            }
        }
        self.rng = rng;
    }

    /// `SpawnUtil.trySpawnMob` (SpawnUtil.java:19-42) pour le golem de village.
    fn try_spawn_village_golem(&mut self, anchor: Vector3<f32>, rng: &mut u32) -> bool {
        use crate::entity::rand_int;
        use crate::world::chunk::{Chunk, BLOCK_AIR};
        let base = (
            anchor.x.floor() as i32,
            anchor.y.floor() as i32,
            anchor.z.floor() as i32,
        );
        let spawn = {
            let Ok(world) = self.world.lock() else {
                return false;
            };
            (0..10).find_map(|_| {
                let dx = rand_int(rng, 17) as i32 - 8;
                let dz = rand_int(rng, 17) as i32 - 8;
                let (x, z) = (base.0 + dx, base.2 + dz);
                // `moveToPossibleSpawnPosition` : +6 puis descente sur 6 blocs.
                (0..=12).find_map(|step| {
                    let y = base.1 + 6 - step;
                    let below = world.get_block_world(x, y - 1, z);
                    let feet = world.get_block_world(x, y, z);
                    let head1 = world.get_block_world(x, y + 1, z);
                    let head2 = world.get_block_world(x, y + 2, z);
                    (feet == BLOCK_AIR
                        && head1 == BLOCK_AIR
                        && head2 == BLOCK_AIR
                        && Chunk::is_solid(below))
                    .then_some(Vector3::new(x as f32 + 0.5, y as f32, z as f32 + 0.5))
                })
            })
        };
        let Some(position) = spawn else {
            return false;
        };
        let mut golem = Mob::new(MobKind::IronGolem, position, rng);
        // `MobSpawnType.MOB_SUMMONED` : golem de village, pas construit par un
        // joueur (`isPlayerCreated` faux).
        golem.set_player_created(false);
        self.mobs.push(golem);
        true
    }

    /// `MinecartFurnace.interact` : clic droit sur un wagonnet-fourneau à
    /// portée (≤ 3 blocs). Le wagonnet-fourneau Vanilla ne monte pas le
    /// joueur : il accepte charbon/charbon de bois (`+3600` ticks de
    /// carburant, plafond `fuel + 3600 <= 32000`, consommé hors créatif),
    /// puis, si du carburant reste, oriente sa poussée du joueur vers le
    /// wagonnet. Retourne toujours `true` (interaction consommée).
    pub fn interact_nearest_furnace_minecart(&mut self) -> bool {
        let Some(player) = self.player else {
            return false;
        };
        let p = Vector3::new(player.position.x, player.position.y, player.position.z);
        let mut best: Option<(usize, f32)> = None;
        for (i, cart) in self.worlds.minecarts.iter().enumerate() {
            if cart.kind != crate::world::vehicle::MinecartKind::Furnace {
                continue;
            }
            let d2 = (cart.position - p).magnitude2();
            if d2 <= 3.0 * 3.0 && best.map_or(true, |(_, bd)| d2 < bd) {
                best = Some((i, d2));
            }
        }
        let Some((index, _)) = best else {
            return false;
        };
        let stack = self.inventory.selected_stack();
        let is_coal = stack.item
            && matches!(
                crate::minecraft_data::item_name_by_id(stack.id as u32),
                Some("coal" | "charcoal")
            );
        let creative = self.game_mode.is_creative_like();
        let consume = self.worlds.minecarts[index].furnace_interact(p, is_coal, creative);
        if consume {
            self.inventory.consume_held();
        }
        true
    }

    /// `AbstractMinecartContainer.interact` / `MinecartChest.interact` :
    /// clic droit près d'un wagonnet de stockage ou à entonnoir (≤ 3 blocs)
    /// ouvre directement son menu sans faire monter le joueur. Le
    /// wagonnet-coffre émet `GameEvent.CONTAINER_OPEN`.
    pub fn interact_nearest_container_minecart(&mut self) -> bool {
        let Some(player) = self.player else {
            return false;
        };
        let p = Vector3::new(player.position.x, player.position.y, player.position.z);
        let mut best: Option<(usize, f32)> = None;
        for (i, cart) in self.worlds.minecarts.iter().enumerate() {
            if !matches!(
                cart.kind,
                crate::world::vehicle::MinecartKind::Chest
                    | crate::world::vehicle::MinecartKind::Hopper
            ) {
                continue;
            }
            let d2 = (cart.position - p).magnitude2();
            if d2 <= 3.0 * 3.0 && best.map_or(true, |(_, bd)| d2 < bd) {
                best = Some((i, d2));
            }
        }
        let Some((index, _)) = best else {
            return false;
        };
        let (kind, position) = {
            let cart = &self.worlds.minecarts[index];
            (cart.kind, cart.position)
        };
        if !self.open_minecart_container(index) {
            return false;
        }
        if kind == crate::world::vehicle::MinecartKind::Chest {
            self.emit_container_game_event_at(
                crate::world::game_event::GameEvent::ContainerOpen,
                [position.x as f64, position.y as f64, position.z as f64],
            );
        }
        true
    }

    /// `MinecartCommandBlock.interact` → `BaseCommandBlock.usedBy` : clic
    /// droit près d'un wagonnet de bloc de commande (≤ 3 blocs) ouvre
    /// `MinecartCommandBlockEditScreen` si le joueur peut éditer les blocs de
    /// game master (créatif/op), sinon PASS (`false`).
    pub fn interact_nearest_command_block_minecart(&mut self) -> bool {
        if !self.game_mode.is_creative_like() {
            return false;
        }
        let Some(player) = self.player else {
            return false;
        };
        let p = Vector3::new(player.position.x, player.position.y, player.position.z);
        let mut best: Option<(usize, f32)> = None;
        for (i, cart) in self.worlds.minecarts.iter().enumerate() {
            if cart.kind != crate::world::vehicle::MinecartKind::CommandBlock {
                continue;
            }
            let d2 = (cart.position - p).magnitude2();
            if d2 <= 3.0 * 3.0 && best.map_or(true, |(_, bd)| d2 < bd) {
                best = Some((i, d2));
            }
        }
        let Some((index, _)) = best else {
            return false;
        };
        self.open_minecart_command_block_editor(index)
    }

    pub fn board_nearest_vehicle(&mut self) -> bool {
        if self.player.is_some_and(|p| p.riding.is_some()) {
            return false;
        }
        let Some(player) = self.player else {
            return false;
        };
        let p = Vector3::new(player.position.x, player.position.y, player.position.z);
        // 0 = bateau, 1 = wagonnet, 2 = cheval sellé.
        let mut best: Option<(u8, usize, f32)> = None;
        for (i, boat) in self.worlds.boats.iter().enumerate() {
            if boat.passenger_count() >= 2 {
                continue;
            }
            let d2 = (boat.position - p).magnitude2();
            if d2 <= 3.0 * 3.0 && best.map_or(true, |(_, _, bd)| d2 < bd) {
                best = Some((0, i, d2));
            }
        }
        for (i, minecart) in self.worlds.minecarts.iter().enumerate() {
            // Seul `Minecart` (`Rideable`) se monte (`Minecart.interact`) :
            // coffre/entonnoir ouvrent leur menu, fourneau/commande/TNT/spawner
            // ne délèguent pas à `startRiding`.
            if minecart.passenger_count() >= 1
                || minecart.kind != crate::world::vehicle::MinecartKind::Rideable
            {
                continue;
            }
            let d2 = (minecart.position - p).magnitude2();
            if d2 <= 3.0 * 3.0 && best.map_or(true, |(_, _, bd)| d2 < bd) {
                best = Some((1, i, d2));
            }
        }
        for (i, mob) in self.mobs.iter().enumerate() {
            // `Entity.getFirstPassenger` : un chameau accepte un cavalier même
            // sans selle (mais sans contrôle tant qu'il n'est pas sellé).
            if !(mob.is_horse_saddleable() && mob.horse_saddled)
                && !(mob.kind == MobKind::Camel && !mob.baby && mob.health > 0.0)
            {
                continue;
            }
            let d2 = (mob.position - p).magnitude2();
            if d2 <= 3.0 * 3.0 && best.map_or(true, |(_, _, bd)| d2 < bd) {
                best = Some((2, i, d2));
            }
        }
        let Some((kind, i, _)) = best else {
            return false;
        };
        let boarded = match kind {
            0 => self.worlds.boats[i].add_passenger(0),
            1 => self.worlds.minecarts[i].add_passenger(0),
            _ => true,
        };
        if boarded {
            if let Some(p) = &mut self.player {
                p.riding = Some(match kind {
                    0 => VehicleRef::Boat(i),
                    1 => VehicleRef::Minecart(i),
                    _ => VehicleRef::Horse(i),
                });
            }
        }
        boarded
    }

    /// `Entity.stopRiding` (accroupi) : éjecte le passager et le pose à côté
    /// de la monture. `true` si le joueur était monté.
    pub fn dismount_vehicle(&mut self) -> bool {
        let Some(mut player) = self.player else {
            return false;
        };
        let Some(vehicle) = player.riding.take() else {
            return false;
        };
        let mut exit = (player.position.x, player.position.y, player.position.z);
        match vehicle {
            VehicleRef::Boat(i) => {
                if let Some(boat) = self.worlds.boats.get_mut(i) {
                    boat.eject_passenger(0);
                    let rad = boat.yaw.to_radians();
                    exit = (
                        boat.position.x - rad.sin() * 1.0,
                        boat.position.y,
                        boat.position.z + rad.cos() * 1.0,
                    );
                }
            }
            VehicleRef::Minecart(i) => {
                if let Some(cart) = self.worlds.minecarts.get_mut(i) {
                    cart.eject_passenger(0);
                    exit = (cart.position.x, cart.position.y, cart.position.z);
                }
            }
            VehicleRef::Horse(i) => {
                if let Some(horse) = self.mobs.get_mut(i) {
                    horse.horse_jump_pending = 0.0;
                    exit = (horse.position.x, horse.position.y, horse.position.z);
                }
            }
        }
        player.riding = None;
        player.position = Point3::new(exit.0, exit.1, exit.2);
        player.velocity = Vector3::new(0.0, 0.0, 0.0);
        self.player = Some(player);
        true
    }

    /// Interaction cheval (`AbstractHorse.mobInteract`) : selle l'animal avec
    /// une selle, monte s'il est sellé, ou ouvre `HorseInventoryMenu` en
    /// s'accroupissant. `true` si le clic droit est consommé.
    pub fn interact_nearest_horse(&mut self) -> bool {
        if self.player.is_some_and(|p| p.riding.is_some()) {
            return false;
        }
        let Some(player) = self.player else {
            return false;
        };
        let p = Vector3::new(player.position.x, player.position.y, player.position.z);
        let Some(i) = self
            .mobs
            .iter()
            .enumerate()
            .filter(|(_, m)| {
                !m.baby
                    && m.health > 0.0
                    && ((crate::entity::mob::is_horse_like(m.kind) && m.horse_tamed)
                        || m.kind == MobKind::Camel)
            })
            .filter(|(_, m)| (m.position - p).magnitude2() <= 9.0)
            .min_by(|a, b| {
                (a.1.position - p)
                    .magnitude2()
                    .partial_cmp(&(b.1.position - p).magnitude2())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(i, _)| i)
        else {
            return false;
        };

        // `AbstractHorse.mobInteract` : accroupi sur une monture apprivoisée →
        // `openCustomInventoryScreen`, avant l'interaction d'item.
        if player.sneaking {
            return self.open_horse_inventory(i);
        }

        let held = self.inventory.selected_stack();
        let held_name = if held.is_empty() {
            ""
        } else if held.item {
            crate::minecraft_data::item_name_by_id(held.id as u32).unwrap_or("")
        } else {
            crate::minecraft_data::block_name(held.id)
        };

        // Selle (`SaddleItem`): équipe le slot 0, consommation hors créatif
        // (jamais sur un lama : `Llama.isSaddleable()` faux).
        if held_name == "saddle"
            && self.mobs[i].is_horse_saddleable()
            && !self.mobs[i].horse_saddled
        {
            self.mobs[i].horse_saddled = true;
            if !self.game_mode.is_creative_like() {
                self.inventory.consume_held();
            }
            return true;
        }

        // Coffre (âne/mule/lama) : `AbstractChestedHorse` ajoute
        // `2 + 3 × colonnes` slots (`3 × Strength` pour un lama).
        if held_name == "chest"
            && self.mobs[i].can_have_horse_chest()
            && !self.mobs[i].horse_chest
        {
            self.mobs[i].horse_chest = true;
            let slots = self.mobs[i].horse_storage_slots();
            if self.mobs[i].horse_storage.len() != slots {
                self.mobs[i].horse_storage.resize(slots, ItemStack::EMPTY);
            }
            if !self.game_mode.is_creative_like() {
                self.inventory.consume_held();
            }
            return true;
        }

        // Tapis de lama (`AbstractHorse.equipArmor` + `Llama.isArmor` =
        // `ItemTags.WOOL_CARPETS`) : équipe le slot 1 (décor), 1 consommé.
        if held_name.ends_with("_carpet")
            && matches!(self.mobs[i].kind, MobKind::Llama | MobKind::TraderLlama)
            && !matches!(
                self.mobs[i].variants.llama_decor,
                Some(crate::render::entity::variants::LlamaDecor::Carpet(_))
            )
        {
            use crate::render::entity::variants::{LlamaDecor, SheepColor};
            let color = {
                let c = held_name.trim_end_matches("_carpet");
                use SheepColor::*;
                match c {
                    "white" => Some(White),
                    "orange" => Some(Orange),
                    "magenta" => Some(Magenta),
                    "light_blue" => Some(LightBlue),
                    "yellow" => Some(Yellow),
                    "lime" => Some(Lime),
                    "pink" => Some(Pink),
                    "gray" => Some(Gray),
                    "light_gray" => Some(LightGray),
                    "cyan" => Some(Cyan),
                    "purple" => Some(Purple),
                    "blue" => Some(Blue),
                    "brown" => Some(Brown),
                    "green" => Some(Green),
                    "red" => Some(Red),
                    "black" => Some(Black),
                    _ => None,
                }
            };
            if let Some(color) = color {
                self.mobs[i].variants.llama_decor = Some(LlamaDecor::Carpet(color));
                if !self.game_mode.is_creative_like() {
                    self.inventory.consume_held();
                }
                return true;
            }
        }

        // Armure de cheval : équipe le slot 1.
        if held_name.ends_with("_horse_armor")
            && self.mobs[i].kind == MobKind::Horse
            && self.mobs[i].variants.horse_armor.is_none()
        {
            use crate::render::entity::variants::HorseArmor;
            let armor = match held_name {
                "leather_horse_armor" => Some(HorseArmor::Leather),
                "iron_horse_armor" => Some(HorseArmor::Iron),
                "golden_horse_armor" | "gold_horse_armor" => Some(HorseArmor::Gold),
                "diamond_horse_armor" => Some(HorseArmor::Diamond),
                _ => None,
            };
            if let Some(armor) = armor {
                self.mobs[i].variants.horse_armor = Some(armor);
                if !self.game_mode.is_creative_like() {
                    self.inventory.consume_held();
                }
                return true;
            }
        }

        if self.mobs[i].horse_saddled || self.mobs[i].kind == MobKind::Camel {
            // (`Player.isSecondaryUseActive` : accroupi traité plus haut ;
            // `TraderLlama.doPlayerRide` refuse la monte si la laisse est
            // tenue par le marchand errant.)
            if !self.is_trader_llama_leashed_to_wandering_trader(i) {
                if let Some(p) = &mut self.player {
                    p.riding = Some(VehicleRef::Horse(i));
                }
            }
            return true;
        }
        false
    }

    /// `Pig.mobInteract` / `Strider.mobInteract` (Pig.java:131-145,
    /// Strider.java:390-411) : selle (`SaddleItem.interactLivingEntity`) ou
    /// monte d'un animal sellé (main autre qu'une nourriture, non accroupi).
    /// La nourriture est traitée avant par `try_interact_nearest_mob`.
    pub fn interact_nearest_steerable(&mut self) -> bool {
        if !self.game_mode.can_interact() {
            return false;
        }
        if self.player.is_some_and(|p| p.riding.is_some()) {
            return false;
        }
        let Some(player) = self.player else {
            return false;
        };
        let p = Vector3::new(player.position.x, player.position.y, player.position.z);
        let Some(i) = self
            .mobs
            .iter()
            .enumerate()
            .filter(|(_, m)| {
                matches!(m.kind, MobKind::Pig | MobKind::Strider)
                    && !m.baby
                    && m.health > 0.0
            })
            .filter(|(_, m)| (m.position - p).magnitude2() <= 9.0)
            .min_by(|a, b| {
                (a.1.position - p)
                    .magnitude2()
                    .partial_cmp(&(b.1.position - p).magnitude2())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(i, _)| i)
        else {
            return false;
        };
        let held = self.inventory.selected_stack();
        let held_name = if held.is_empty() {
            ""
        } else if held.item {
            crate::minecraft_data::item_name_by_id(held.id as u32).unwrap_or("")
        } else {
            crate::minecraft_data::block_name(held.id)
        };
        let is_food = match self.mobs[i].kind {
            MobKind::Pig => matches!(held_name, "carrot" | "potato" | "beetroot"),
            MobKind::Strider => held_name == "warped_fungus",
            _ => false,
        };
        // Montée : `!isFood(hand) && isSaddled() && !isVehicle() &&
        // !isSecondaryUseActive()`.
        if !is_food && self.mobs[i].is_saddled() && !player.sneaking {
            if let Some(p) = &mut self.player {
                p.riding = Some(VehicleRef::Horse(i));
            }
            return true;
        }
        // `SaddleItem.interactLivingEntity` : `isAlive() && !isSaddled() &&
        // isSaddleable()` → `equipSaddle(NEUTRAL)` (son 0,5/1,0) + shrunk.
        if held_name == "saddle"
            && self.mobs[i].is_alive()
            && !self.mobs[i].is_saddled()
            && self.mobs[i].is_saddleable()
        {
            let pos = self.mobs[i].position;
            let sound = self.mobs[i].equip_saddle();
            if let (Some(name), Some(a)) = (sound, &mut self.audio) {
                a.play_named(
                    name,
                    crate::audio::SoundCategory::Neutral,
                    [pos.x, pos.y + 0.5, pos.z],
                    0.5,
                    1.0,
                );
            }
            if !self.game_mode.is_creative_like() {
                self.inventory.consume_held();
            }
            return true;
        }
        false
    }

    /// `mobInteract` des entités `Shearable` (cisailles en main, hors
    /// distributeur) : `Sheep.mobInteract` (Sheep.java:234-250),
    /// `MushroomCow.mobInteract` (MushroomCow.java:106-114) et
    /// `SnowGolem.mobInteract` (SnowGolem.java:132-143). Cible l'entité
    /// tondable la plus proche à portée (≤ 3 blocs, 5 en créatif).
    ///
    /// · **Mouton** : adulte non tondu → `shear`, 1 + rand(3) laines de sa
    ///   couleur, son `entity.sheep.shear` (`PLAYERS`), durabilité −1 ;
    ///   déjà tondu ou bébé → `CONSUME` sans effet ni usure.
    /// · **Vache champignon** : adulte (`readyForShearing`) → son
    ///   `entity.mooshroom.shear`, remplacement par une vache (`kind = Cow`,
    ///   variante et effet effacés), 5 champignons de sa variante à
    ///   `y + bbHeight` (`getY(1.0)`), `new ItemEntity` sans délai de
    ///   ramassage, `GameEvent.SHEAR`, durabilité −1 ; bébé → `PASS`.
    /// · **Golem de neige** : avec citrouille → son
    ///   `entity.snow_golem.shear`, `snow_golem_pumpkin = Some(false)`,
    ///   `carved_pumpkin` lâchée à `y + 1.7` (`spawnAtLocation(…, 1.7F)`),
    ///   `GameEvent.SHEAR`, durabilité −1 ; sans citrouille → `PASS`.
    pub fn try_shear_nearest_sheep(&mut self) -> bool {
        if !self.game_mode.can_interact() {
            return false;
        }
        let stack = self.inventory.selected_stack();
        if !stack.item
            || crate::minecraft_data::item_name_by_id(stack.id as u32) != Some("shears")
        {
            return false;
        }
        let Some(player) = self.player else {
            return false;
        };
        let p = Vector3::new(player.position.x, player.position.y, player.position.z);
        let reach: f32 = if self.game_mode.is_creative_like() {
            5.0
        } else {
            3.0
        };
        let mut best: Option<(usize, f32)> = None;
        for (i, mob) in self.mobs.iter().enumerate() {
            if !matches!(mob.kind, MobKind::Sheep | MobKind::Mooshroom | MobKind::SnowGolem)
                || mob.is_dead()
            {
                continue;
            }
            let d2 = (mob.position - p).magnitude2();
            if d2 <= reach * reach && best.map_or(true, |(_, bd)| d2 < bd) {
                best = Some((i, d2));
            }
        }
        let Some((i, _)) = best else {
            return false;
        };
        let kind = self.mobs[i].kind;
        let pos = self.mobs[i].position;
        let height = self.mobs[i].height();
        match kind {
            MobKind::Sheep => {
                let ready = !self.mobs[i].baby
                    && !self.mobs[i].variants.sheep_sheared.unwrap_or(false);
                if !ready {
                    // `InteractionResult.CONSUME` : clic absorbé, aucun changement.
                    return true;
                }
                let color = self.mobs[i].variants.sheep_color.unwrap_or_default();
                self.mobs[i].variants.sheep_sheared = Some(true);
                if let Some(a) = &mut self.audio {
                    a.play_named(
                        "entity.sheep.shear",
                        crate::audio::SoundCategory::Player,
                        [pos.x, pos.y + 0.5, pos.z],
                        1.0,
                        1.0,
                    );
                }
                // `shear` : `i = 1 + random.nextInt(3)`, chaque laine lâchée à
                // `spawnAtLocation(item, 1)` avec une petite vitesse aléatoire.
                let wool = color.wool_name();
                if let Some(item_id) = crate::minecraft_data::item_id_u16(wool) {
                    let block_id = crate::app::gameplay::item_render_block(wool);
                    let mut rng = self.rng;
                    let count = 1 + crate::entity::rand_int(&mut rng, 3);
                    for _ in 0..count {
                        let mut ent =
                            ItemEntity::spawn_item(item_id, block_id, 1, 0, 0, 0, &mut rng);
                        ent.position = Vector3::new(pos.x, pos.y + 1.0, pos.z);
                        ent.prev_position = ent.position;
                        ent.pickup_delay = crate::entity::DEFAULT_PICKUP_DELAY;
                        let dx = crate::entity::rand01(&mut rng)
                            - crate::entity::rand01(&mut rng);
                        let dy = crate::entity::rand01(&mut rng);
                        let dz = crate::entity::rand01(&mut rng)
                            - crate::entity::rand01(&mut rng);
                        ent.velocity =
                            ent.velocity + Vector3::new(dx * 0.1, dy * 0.05, dz * 0.1);
                        self.items.push(ent);
                    }
                    self.rng = rng;
                }
            }
            MobKind::Mooshroom => {
                // `readyForShearing` = `isAlive() && !isBaby()`.
                if self.mobs[i].baby {
                    return false; // `super.mobInteract` (Cow) → PASS
                }
                let variant = self.mobs[i].variants.mooshroom.unwrap_or_default();
                if let Some(a) = &mut self.audio {
                    a.play_named(
                        "entity.mooshroom.shear",
                        crate::audio::SoundCategory::Player,
                        [pos.x, pos.y, pos.z],
                        1.0,
                        1.0,
                    );
                }
                // `MushroomCow.shear` : nouvelle vache (`Cow`), puis 5
                // champignons de la variante via `new ItemEntity(level, x,
                // getY(1.0), z, stack)` (sans `setDefaultPickUpDelay`).
                self.mobs[i].kind = MobKind::Cow;
                self.mobs[i].variants.mooshroom = None;
                self.mobs[i].variants.mooshroom_effect_id = None;
                self.mobs[i].variants.mooshroom_effect_duration = 0;
                let mushroom = match variant {
                    crate::entity::mob::MooshroomVariant::Red => "red_mushroom",
                    crate::entity::mob::MooshroomVariant::Brown => "brown_mushroom",
                };
                if let Some(item_id) = crate::minecraft_data::item_id_u16(mushroom) {
                    let block_id = crate::container::furnace::visual_block(mushroom);
                    let mut rng = self.rng;
                    for _ in 0..5 {
                        let mut ent =
                            ItemEntity::spawn_item(item_id, block_id, 1, 0, 0, 0, &mut rng);
                        ent.position =
                            Vector3::new(pos.x, pos.y + height, pos.z);
                        ent.prev_position = ent.position;
                        ent.pickup_delay = 0;
                        self.items.push(ent);
                    }
                    self.rng = rng;
                }
            }
            MobKind::SnowGolem => {
                if self.mobs[i].variants.snow_golem_pumpkin == Some(false) {
                    return false; // `mobInteract` → PASS
                }
                if let Some(a) = &mut self.audio {
                    a.play_named(
                        "entity.snow_golem.shear",
                        crate::audio::SoundCategory::Player,
                        [pos.x, pos.y, pos.z],
                        1.0,
                        1.0,
                    );
                }
                // `SnowGolem.shear` : `setPumpkin(false)` puis
                // `spawnAtLocation(carved_pumpkin, 1.7F)` (pickup delay par
                // défaut).
                self.mobs[i].variants.snow_golem_pumpkin = Some(false);
                if let Some(item_id) = crate::minecraft_data::item_id_u16("carved_pumpkin") {
                    let block_id = crate::container::furnace::visual_block("carved_pumpkin");
                    let mut rng = self.rng;
                    let mut ent =
                        ItemEntity::spawn_item(item_id, block_id, 1, 0, 0, 0, &mut rng);
                    ent.position = Vector3::new(pos.x, pos.y + 1.7, pos.z);
                    ent.prev_position = ent.position;
                    self.rng = rng;
                    self.items.push(ent);
                }
            }
            _ => return false,
        }
        let sneaking = self.player.map(|p| p.sneaking).unwrap_or(false);
        if let Ok(mut world) = self.world.lock() {
            crate::world::game_event::emit(
                &mut world,
                crate::world::game_event::GameEvent::Shear,
                [pos.x as f64, pos.y as f64, pos.z as f64],
                crate::world::game_event::GameEventContext::new(sneaking, None),
            );
        }
        self.emit_mob_interact_event(i, sneaking);
        self.wear_held_tool(1);
        true
    }

    /// `Cow.mobInteract` (Cow.java:74-84) : seau vide sur une vache (`Cow`)
    /// ou un mooshroom (`MushroomCow` hérite de `Cow`) adulte à portée → son
    /// `entity.cow.milk` joué par le joueur (1,0/1,0) puis `milk_bucket` via
    /// `ItemUtils.createFilledResult` (`apply_filled_result`). Bébé ou autre
    /// item → `PASS` (`false`).
    pub fn try_milk_nearest_cow(&mut self) -> bool {
        if !self.game_mode.can_interact() {
            return false;
        }
        let stack = self.inventory.selected_stack();
        if !stack.item
            || crate::minecraft_data::item_name_by_id(stack.id as u32) != Some("bucket")
        {
            return false;
        }
        let Some(player) = self.player else {
            return false;
        };
        let p = Vector3::new(player.position.x, player.position.y, player.position.z);
        let reach: f32 = if self.game_mode.is_creative_like() {
            5.0
        } else {
            3.0
        };
        let mut best: Option<(usize, f32)> = None;
        for (i, mob) in self.mobs.iter().enumerate() {
            if !matches!(mob.kind, MobKind::Cow | MobKind::Mooshroom) || mob.is_dead() {
                continue;
            }
            let d2 = (mob.position - p).magnitude2();
            if d2 <= reach * reach && best.map_or(true, |(_, bd)| d2 < bd) {
                best = Some((i, d2));
            }
        }
        let Some((i, _)) = best else {
            return false;
        };
        if self.mobs[i].baby {
            return false;
        }
        let pp = player.position;
        if let Some(a) = &mut self.audio {
            a.play_named(
                "entity.cow.milk",
                crate::audio::SoundCategory::Player,
                [pp.x, pp.y + 1.5, pp.z],
                1.0,
                1.0,
            );
        }
        self.apply_filled_result("milk_bucket");
        true
    }

    /// `MushroomCow.mobInteract` (MushroomCow.java:80-105) : bol sur un
    /// mooshroom adulte à portée → `mushroom_stew` via
    /// `ItemUtils.createFilledResult` (sans changer la variante en 1.20.1) et
    /// son `entity.mooshroom.milk` (source NEUTRE, 1,0/1,0). Si une fleur a
    /// été mémorisée (`effect != null`), rend un `suspicious_stew` portant
    /// `Effects` (`SuspiciousStewItem.saveMobEffect`), vide l'effet et joue
    /// `entity.mooshroom.suspicious_milk`. Enfant ou autre item → `PASS`.
    pub fn try_bowl_nearest_mooshroom(&mut self) -> bool {
        if !self.game_mode.can_interact() {
            return false;
        }
        let stack = self.inventory.selected_stack();
        if !stack.item
            || crate::minecraft_data::item_name_by_id(stack.id as u32) != Some("bowl")
        {
            return false;
        }
        let Some(player) = self.player else {
            return false;
        };
        let p = Vector3::new(player.position.x, player.position.y, player.position.z);
        let reach: f32 = if self.game_mode.is_creative_like() {
            5.0
        } else {
            3.0
        };
        let mut best: Option<(usize, f32)> = None;
        for (i, mob) in self.mobs.iter().enumerate() {
            if mob.kind != MobKind::Mooshroom || mob.is_dead() {
                continue;
            }
            let d2 = (mob.position - p).magnitude2();
            if d2 <= reach * reach && best.map_or(true, |(_, bd)| d2 < bd) {
                best = Some((i, d2));
            }
        }
        let Some((i, _)) = best else {
            return false;
        };
        if self.mobs[i].baby {
            return false;
        }
        let pos = self.mobs[i].position;
        let effect_id = self.mobs[i]
            .variants
            .mooshroom_effect_id
            .filter(|id| crate::minecraft_data::mob_effect_name(*id).is_some());
        let duration = self.mobs[i].variants.mooshroom_effect_duration;
        if effect_id.is_some() {
            self.mobs[i].variants.mooshroom_effect_id = None;
            self.mobs[i].variants.mooshroom_effect_duration = 0;
        }
        let sound = if effect_id.is_some() {
            "entity.mooshroom.suspicious_milk"
        } else {
            "entity.mooshroom.milk"
        };
        if let Some(a) = &mut self.audio {
            a.play_named(
                sound,
                crate::audio::SoundCategory::Neutral,
                [pos.x, pos.y + 0.5, pos.z],
                1.0,
                1.0,
            );
        }
        if let Some(id) = effect_id {
            let meta = crate::minecraft_data::ItemMeta {
                stew_effects: vec![crate::minecraft_data::StewEffect {
                    effect_id: id,
                    duration,
                }],
                ..Default::default()
            };
            self.apply_filled_result_with_meta("suspicious_stew", Some(meta));
        } else {
            self.apply_filled_result("mushroom_stew");
        }
        true
    }

    /// `MushroomCow.mobInteract` (MushroomCow.java:116-141) : fleur de
    /// `#minecraft:small_flowers` sur une vache champignon **brune** à portée.
    ///
    /// · un effet est déjà mémorisé (`effect != null`) → 2 particules
    ///   `SMOKE` (`x + rand/2`, `y + 0.5`, `z + rand/2`, vélocité Y
    ///   `rand/5`), fleur non consommée, succès ;
    /// · sinon la fleur (`SuspiciousEffectHolder` : `container::suspicious_stew
    ///   ::flower_stew_effect`) donne `(MobEffect, durée)` : la fleur est
    ///   consommée hors créatif, 4 particules `EFFECT` (mêmes coordonnées),
    ///   `mooshroom_effect_id`/`mooshroom_effect_duration` mémorisés, son
    ///   `entity.mooshroom.eat` (volume 2,0, pitch 1,0, source NEUTRE).
    /// Autre variante (rouge) ou item hors tag → `PASS` (`false`).
    pub fn try_feed_brown_mooshroom(&mut self) -> bool {
        if !self.game_mode.can_interact() {
            return false;
        }
        let stack = self.inventory.selected_stack();
        if !stack.item {
            return false;
        }
        let flower = match crate::minecraft_data::item_name_by_id(stack.id as u32) {
            Some(name) => name,
            None => return false,
        };
        let Some((effect_id, duration)) =
            crate::container::suspicious_stew::flower_stew_effect(flower)
        else {
            return false;
        };
        let Some(player) = self.player else {
            return false;
        };
        let p = Vector3::new(player.position.x, player.position.y, player.position.z);
        let reach: f32 = if self.game_mode.is_creative_like() {
            5.0
        } else {
            3.0
        };
        let mut best: Option<(usize, f32)> = None;
        for (i, mob) in self.mobs.iter().enumerate() {
            if mob.kind != MobKind::Mooshroom || mob.is_dead() {
                continue;
            }
            let d2 = (mob.position - p).magnitude2();
            if d2 <= reach * reach && best.map_or(true, |(_, bd)| d2 < bd) {
                best = Some((i, d2));
            }
        }
        let Some((i, _)) = best else {
            return false;
        };
        if self.mobs[i].variants.mooshroom.unwrap_or_default()
            != crate::entity::mob::MooshroomVariant::Brown
        {
            return false;
        }
        let mob_pos = self.mobs[i].position;
        if self.mobs[i].variants.mooshroom_effect_id.is_some() {
            // `this.effect != null` : 2 `SMOKE`, rien d'autre.
            let mut rng = self.mobs[i].rng;
            for _ in 0..2 {
                let x = mob_pos.x + crate::entity::rand01(&mut rng) / 2.0;
                let z = mob_pos.z + crate::entity::rand01(&mut rng) / 2.0;
                let vy = crate::entity::rand01(&mut rng) / 5.0;
                self.mobs[i].pending_particles.push(crate::entity::mob::MobParticle {
                    kind: crate::entity::mob::MobParticleKind::Smoke,
                    position: Vector3::new(x, mob_pos.y + 0.5, z),
                    color: 0,
                    velocity: Vector3::new(0.0, vy, 0.0),
                });
            }
            self.mobs[i].rng = rng;
            return true;
        }
        if !self.game_mode.is_creative_like() {
            self.inventory.consume_held();
        }
        let mut rng = self.mobs[i].rng;
        for _ in 0..4 {
            let x = mob_pos.x + crate::entity::rand01(&mut rng) / 2.0;
            let z = mob_pos.z + crate::entity::rand01(&mut rng) / 2.0;
            let vy = crate::entity::rand01(&mut rng) / 5.0;
            self.mobs[i].pending_particles.push(crate::entity::mob::MobParticle {
                kind: crate::entity::mob::MobParticleKind::EntityEffect,
                position: Vector3::new(x, mob_pos.y + 0.5, z),
                color: 0xFFFFFF,
                velocity: Vector3::new(0.0, vy, 0.0),
            });
        }
        self.mobs[i].rng = rng;
        self.mobs[i].variants.mooshroom_effect_id = Some(effect_id);
        self.mobs[i].variants.mooshroom_effect_duration = duration;
        if let Some(a) = &mut self.audio {
            a.play_named(
                "entity.mooshroom.eat",
                crate::audio::SoundCategory::Neutral,
                [mob_pos.x, mob_pos.y, mob_pos.z],
                2.0,
                1.0,
            );
        }
        true
    }

    /// Ouvre `HorseInventoryMenu` pour le cheval `i` (`HorseInventoryScreen`,
    /// texture `horse.png`). L'index est conservé dans le `Container` pour
    /// réécrire selle/armure/coffre à la fermeture.
    pub fn open_horse_inventory(&mut self, i: usize) -> bool {
        let Some(mob) = self.mobs.get(i) else {
            return false;
        };
        if !crate::entity::mob::is_horse_like(mob.kind) && mob.kind != MobKind::Camel {
            return false;
        }
        let state = crate::container::HorseState::from_mob(mob);
        if self.container.is_some() {
            self.close_container();
        }
        let mut container = crate::container::Container::new_horse(state);
        container.horse_entity = Some(i);
        self.container = Some(container);
        self.inventory.open = true;
        // Fenêtre de block entity générique (routage clavier/souris/rendu).
        self.game_state = GameState::Furnace;
        self.release_mouse();
        true
    }

    /// Ancre du bouchon sur une entité ferrée : `Entity.getY(0.8)` (pieds +
    /// `0.8 × hauteur`).
    fn fishing_item_anchor(it: &ItemEntity) -> Vector3<f32> {
        Vector3::new(
            it.position.x,
            it.position.y + crate::entity::ITEM_HEIGHT * 0.8,
            it.position.z,
        )
    }

    fn fishing_mob_anchor(mob: &Mob) -> Vector3<f32> {
        Vector3::new(
            mob.position.x,
            mob.position.y + mob.height() * 0.8,
            mob.position.z,
        )
    }

    /// Retrouve l'entité ferrée (`ItemEntity` ou mob vivant) dont l'ancre est à
    /// `radius` de `at` (le bouchon suit l'ancre chaque tick). Retourne son
    /// index et son ancre courante.
    pub(crate) fn find_fishing_hooked_target(
        &self,
        kind: crate::world::fishing::HookedEntityKind,
        at: Vector3<f32>,
        radius: f32,
    ) -> Option<(usize, Vector3<f32>)> {
        use crate::world::fishing::HookedEntityKind;
        let r2 = radius * radius;
        let mut best: Option<(usize, Vector3<f32>, f32)> = None;
        match kind {
            HookedEntityKind::Item => {
                for (i, it) in self.items.iter().enumerate() {
                    if it.expired() {
                        continue;
                    }
                    let anchor = Self::fishing_item_anchor(it);
                    let d2 = (anchor - at).magnitude2();
                    if d2 <= r2 && best.map_or(true, |(_, _, bd)| d2 < bd) {
                        best = Some((i, anchor, d2));
                    }
                }
            }
            HookedEntityKind::Mob => {
                for (i, mob) in self.mobs.iter().enumerate() {
                    if mob.is_dead() || mob.discarded {
                        continue;
                    }
                    let anchor = Self::fishing_mob_anchor(mob);
                    let d2 = (anchor - at).magnitude2();
                    if d2 <= r2 && best.map_or(true, |(_, _, bd)| d2 < bd) {
                        best = Some((i, anchor, d2));
                    }
                }
            }
        }
        best.map(|(i, a, _)| (i, a))
    }

    /// Détection d'accroche (`FishingHook.checkCollision` → `onHitEntity` →
    /// `ProjectileUtil.getHitResultOnMoveVector` → `EntityHitResult`) : segment
    /// balayé `start → end` du déplacement du bouchon contre chaque AABB
    /// d'entité gonflée de `0.3`, entité dont l'intersection est la plus
    /// proche de `start` (t minimal).
    fn find_fishing_hook_collision(
        &self,
        start: Vector3<f32>,
        end: Vector3<f32>,
    ) -> Option<(crate::world::fishing::HookedEntityKind, usize, Vector3<f32>)> {
        use crate::world::fishing::HookedEntityKind;
        const INFLATE: f32 = 0.3;
        let mut best: Option<(HookedEntityKind, usize, Vector3<f32>, f32)> = None;
        for (i, it) in self.items.iter().enumerate() {
            if it.expired() {
                continue;
            }
            let bb = it.aabb();
            let Some(t) = crate::world::fishing::swept_aabb_hit(start, end, bb.min, bb.max, INFLATE)
            else {
                continue;
            };
            if best.map_or(true, |(_, _, _, bt)| t < bt) {
                best = Some((HookedEntityKind::Item, i, Self::fishing_item_anchor(it), t));
            }
        }
        for (i, mob) in self.mobs.iter().enumerate() {
            if mob.is_dead() || mob.discarded {
                continue;
            }
            let bb = mob.aabb();
            let Some(t) = crate::world::fishing::swept_aabb_hit(start, end, bb.min, bb.max, INFLATE)
            else {
                continue;
            };
            if best.map_or(true, |(_, _, _, bt)| t < bt) {
                best = Some((HookedEntityKind::Mob, i, Self::fishing_mob_anchor(mob), t));
            }
        }
        best.map(|(k, i, a, _)| (k, i, a))
    }

    /// Un tick pour la pêche en cours (lecture de l'eau, touche, accroche).
    pub fn tick_fishing(&mut self) {
        if !self.worlds.fishing.cast {
            return;
        }
        // `FishingRodItem.use` → `EnchantmentHelper.getFishingSpeedBonus`
        // (`lure`) et `getFishingLuckBonus` (`luck_of_the_sea`) : relus depuis
        // la canne tenue à chaque tick (la canne peut être échangée).
        let lure = self.inventory.held_enchant_level("lure").clamp(0, 3) as u8;
        let luck = self
            .inventory
            .held_enchant_level("luck_of_the_sea")
            .clamp(0, 3) as u8;
        self.worlds
            .fishing
            .sync_rod_enchantments(lure, luck);
        let player_luck = self.player_luck();
        self.worlds.fishing.sync_player_luck(player_luck);

        // `HOOKED_IN_ENTITY` : le bouchon suit l'ancre de l'entité ferrée
        // (`getY(0.8)`) ; si elle disparaît, `setHookedEntity(null)` repasse
        // en vol (`FLYING`).
        if let Some(kind) = self.worlds.fishing.hooked_entity {
            let bob = self.worlds.fishing.bobber_pos;
            if let Some((_, anchor)) = self.find_fishing_hooked_target(kind, bob, 1.5) {
                self.worlds.fishing.update_hooked_position(anchor);
            } else {
                self.worlds.fishing.clear_hooked_entity();
            }
        }
        let owner = self.player.as_ref().map(|p| {
            cgmath::Vector3::new(p.position.x, p.position.y, p.position.z)
        });
        // `FishingHook.shouldStopFishing` : une canne (`Items.FISHING_ROD`)
        // doit être tenue en main principale ou en seconde main.
        let is_fishing_rod = |stack: &ItemStack| {
            !stack.is_empty()
                && stack.item
                && crate::minecraft_data::item_name_by_id(stack.id as u32)
                    == Some("fishing_rod")
        };
        let has_rod = is_fishing_rod(&self.inventory.selected_stack())
            || is_fishing_rod(&self.inventory.slots[crate::inventory::OFFHAND_SLOT]);
        // `Player.isAlive()` : `!isRemoved() && isAlive()` (mort ou retiré).
        let alive = !self.dead && self.player_health.health > 0.0;
        let mut events = Vec::new();
        if let Ok(world) = self.world.lock() {
            events = self.worlds.fishing.tick_with_owner_and_rod_alive(
                &world, owner, has_rod, alive,
            );
        }
        // Accroche en vol : `FishingHook.checkCollision` (état `FLYING`
        // seulement, avant l'entrée dans l'eau).
        if self.worlds.fishing.cast
            && self.worlds.fishing.hooked_entity.is_none()
            && self.worlds.fishing.bobber_physics
            && !self.worlds.fishing.bobber_bobbing
        {
            let pos = self.worlds.fishing.bobber_pos;
            let prev = self.worlds.fishing.bobber_prev_pos;
            if let Some((kind, _, anchor)) = self.find_fishing_hook_collision(prev, pos) {
                self.worlds.fishing.hook_entity(kind, anchor);
            }
        }
        // `FishingHook.catchingFish` : `FISHING_BOBBER_SPLASH` au moment où le
        // poisson mord (`Bite` = fin de `timeUntilHooked`). Pitch Vanilla
        // `1,0 + (rand − rand) × 0,4` calculé par `catching_fish` sur le PRNG
        // du bouchon.
        if events.iter().any(|e| matches!(e, FishingEvent::Bite)) {
            let pitch = self.worlds.fishing.bite_sound_pitch();
            if let Some(audio) = &mut self.audio {
                let pos = self.worlds.fishing.bobber_pos;
                audio.play_at_varied(
                    crate::audio::SoundEvent::FishingBobberSplash,
                    [pos.x, pos.y, pos.z],
                    1.0,
                    pitch,
                );
            }
        }
        // Particules `FISHING`/`BUBBLE`/`SPLASH` de `catchingFish` (issues du
        // flux visuel séparé du bouchon) → `ParticleSystem` du renderer.
        let fishing_particles = self.worlds.fishing.take_particles();
        if let Some(renderer) = &mut self.renderer {
            use crate::render::particles::ParticleKind;
            let particles = renderer.particles_mut();
            for p in fishing_particles {
                let kind = match p.kind {
                    crate::world::fishing::FishingParticleKind::Bubble => ParticleKind::Bubble,
                    crate::world::fishing::FishingParticleKind::Fishing => {
                        ParticleKind::Fishing
                    }
                    crate::world::fishing::FishingParticleKind::Splash => ParticleKind::Splash,
                };
                particles.spawn_with_velocity(kind, p.position, p.velocity);
            }
        }
        self.worlds.fishing_events.extend(events);
        if self.worlds.fishing_events.len() > 128 {
            let drain = self.worlds.fishing_events.len() - 128;
            self.worlds.fishing_events.drain(0..drain);
        }
    }
}

// ─────────────────── Perroquets : juke-box et imitation ─────────────────────

/// Juke-box en lecture dans le monde (`JukeboxBlockEntity.isRecordPlaying`),
/// position du bloc et centre (`BlockPos.getCenter`).
fn playing_jukeboxes(
    world: &crate::world::world::World,
) -> Vec<([i32; 3], Vector3<f32>)> {
    use crate::world::block_entity::{get, jukebox, positions_of, BlockEntity, BlockEntityKind};
    let mut out = Vec::new();
    for pos in positions_of(BlockEntityKind::Jukebox) {
        if !jukebox::is_jukebox_block(world.get_block_world(pos.0, pos.1, pos.2)) {
            continue;
        }
        if let Some(BlockEntity::Jukebox(state)) = get(pos) {
            if state.is_record_playing() {
                out.push((
                    [pos.0, pos.1, pos.2],
                    Vector3::new(pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5),
                ));
            }
        }
    }
    out
}

/// `Parrot.imitateNearbyMobs(level, entity)` : `nextInt(2) == 0`, puis un mob
/// vivant imitable (`MOB_SOUND_MAP`) dans l'AABB gonflée de 20 blocs ; le son
/// joué est celui de l'espèce choisie, volume 0,7, pitch `getPitch(rand)`.
/// Retourne `None` quand le tirage échoue (dont le cas « aucun mob » ou mob
/// silencieux) : l'appelant joue alors l'ambiance du perroquet.
pub(crate) fn parrot_imitate_nearby(
    mobs: &[Mob],
    origin_aabb: crate::physics::Aabb,
    rng: &mut u32,
) -> Option<(&'static str, f32)> {
    if crate::entity::rand_int(rng, 2) != 0 {
        return None;
    }
    let r = crate::entity::shoulder::PARROT_IMITATE_RADIUS as f32;
    let min = cgmath::Point3::new(origin_aabb.min.x - r, origin_aabb.min.y - r, origin_aabb.min.z - r);
    let max = cgmath::Point3::new(origin_aabb.max.x + r, origin_aabb.max.y + r, origin_aabb.max.z + r);
    let mut candidates: Vec<(MobKind, bool)> = Vec::new();
    for mob in mobs {
        if crate::entity::shoulder::imitate_sound_for_kind(mob.kind).is_none() {
            continue;
        }
        let b = mob.aabb();
        if b.max.x >= min.x
            && b.min.x <= max.x
            && b.max.y >= min.y
            && b.min.y <= max.y
            && b.max.z >= min.z
            && b.min.z <= max.z
        {
            candidates.push((mob.kind, mob.silent));
        }
    }
    if candidates.is_empty() {
        return None;
    }
    let idx = crate::entity::rand_int(rng, candidates.len() as u32) as usize;
    let (kind, silent) = candidates[idx];
    if silent {
        return None;
    }
    let sound = crate::entity::shoulder::imitate_sound_for_kind(kind)?;
    Some((sound, crate::entity::shoulder::parrot_pitch(rng)))
}

// ─────────────────────────────────────────────────────────────────────────────
// Persistance de l'état dynamique natif (`entities.json` / `poi.json`)
// ─────────────────────────────────────────────────────────────────────────────

impl App {
    /// Capture l'état dynamique du monde natif courant (mobs, items, véhicules,
    /// boss, raids/Bad Omen/Héros, pêche). Les mondes Java n'appellent jamais
    /// cette fonction : ils passent par l'export Anvil.
    pub fn native_entities_snapshot(&self) -> saves::SavedEntities {
        saves::SavedEntities {
            mobs: self
                .mobs
                .iter()
                .filter(|mob| mob.health > 0.0)
                .map(saves::SavedMob::from_mob)
                .collect(),
            items: self
                .items
                .iter()
                .map(saves::SavedItemEntity::from_item)
                .collect(),
            decorations: self
                .worlds
                .decorations
                .iter()
                .map(saves::SavedDecoration::from_decoration)
                .collect(),
            armor_stands: self
                .worlds
                .armor_stands
                .iter()
                .map(saves::SavedArmorStand::from_armor_stand)
                .collect(),
            boats: self
                .worlds
                .boats
                .iter()
                .map(saves::SavedBoat::from_boat)
                .collect(),
            minecarts: self
                .worlds
                .minecarts
                .iter()
                .map(saves::SavedMinecart::from_minecart)
                .collect(),
            primed_tnt: crate::world::block_entity::tnt::snapshot_primed()
                .iter()
                .map(saves::SavedPrimedTnt::from_primed)
                .collect(),
            xp_orbs: crate::entity::xp_orb::with_xp_orbs(|list| {
                list.iter().map(saves::SavedXpOrb::from_orb).collect()
            }),
            falling_blocks: crate::entity::falling_block::with_falling_blocks(|list| {
                list.iter()
                    .map(saves::SavedFallingBlock::from_falling)
                    .collect()
            }),
            area_effect_clouds: crate::entity::boss::with_area_effect_clouds(|list| {
                list.iter()
                    .map(saves::SavedAreaEffectCloud::from_cloud)
                    .collect()
            }),
            projectiles: crate::entity::mob::projectile::with_projectiles(|list| {
                list.iter()
                    .filter(|p| !p.is_removed())
                    .map(saves::SavedProjectile::from_projectile)
                    .collect()
            }),
            bosses: self
                .worlds
                .bosses
                .iter()
                .filter(|runtime| !runtime.boss.is_dead())
                .map(saved_boss_from_runtime)
                .collect(),
            next_boss_id: self.worlds.next_boss_id,
            raids: saves::SavedRaidState::from_app(
                self.worlds.bad_omen,
                self.worlds.hero_of_village,
                &self.worlds.raids,
                self.worlds.raid_seed,
            ),
            wandering_trader: saves::SavedWanderingTrader {
                spawn_delay: self.worlds.wandering_trader_spawner.spawn_delay,
                spawn_chance: self.worlds.wandering_trader_spawner.spawn_chance,
            },
            fishing: saves::SavedFishing::from_state(&self.worlds.fishing),
            fishing_xp: self.worlds.fishing_xp,
            // Le combat n'existe que dans l'End ; ne jamais l'écrire dans le
            // `entities.json` d'une autre dimension.
            dragon_fight: if self
                .world
                .lock()
                .ok()
                .is_some_and(|world| {
                    world.dimension == crate::world::gen::dimension::Dimension::End
                })
            {
                self.worlds
                    .end_fight
                    .as_ref()
                    .map(saves::SavedDragonFight::from_fight)
            } else {
                None
            },
        }
    }

    /// Restaure l'état dynamique natif relu de `entities.json`.
    ///
    /// Append-only pour les mobs/items/véhicules (le chargement a déjà vidé
    /// les listes), remplacement pour les boss/raids/pêche. Aucun doublon :
    /// les listes sont remplacées ou vidées avant l'appel.
    pub fn restore_native_entities(&mut self, data: &saves::SavedEntities) {
        let mut rng = self.rng;
        for saved in &data.mobs {
            if let Some(mut mob) = saved.to_mob(&mut rng) {
                // Chunk déjà peuplé avant le rechargement : ne pas y rejouer
                // le batch initial déterministe (doublon au retour au monde).
                mob.initial_spawn_chunk = Some(mob_chunk_key(mob.position));
                self.mobs.push(mob);
            }
        }
        for saved in &data.items {
            self.items.push(saved.to_item(&mut rng));
        }
        for saved in &data.decorations {
            if let Some(decoration) = saved.to_decoration() {
                self.worlds.decorations.push(decoration);
            }
        }
        for saved in &data.armor_stands {
            self.worlds.armor_stands.push(saved.to_armor_stand());
        }
        for saved in &data.boats {
            if let Some(boat) = saved.to_boat() {
                self.worlds.boats.push(boat);
            }
        }
        for saved in &data.minecarts {
            if let Some(cart) = saved.to_minecart() {
                self.worlds.minecarts.push(cart);
            }
        }
        crate::world::block_entity::tnt::restore_primed(
            data.primed_tnt.iter().map(|saved| saved.to_primed()).collect(),
        );
        crate::entity::xp_orb::clear_xp_orbs();
        crate::entity::xp_orb::spawn_xp_orbs(data.xp_orbs.iter().map(|saved| saved.to_orb()));
        crate::entity::falling_block::clear_falling_blocks();
        for saved in &data.falling_blocks {
            crate::entity::falling_block::spawn_falling_block(saved.to_falling());
        }
        crate::entity::boss::clear_area_effect_clouds();
        for saved in &data.area_effect_clouds {
            crate::entity::boss::push_area_effect_cloud(saved.to_cloud());
        }
        crate::entity::mob::projectile::clear_projectiles();
        {
            let restored: Vec<_> = data
                .projectiles
                .iter()
                .filter_map(|saved| saved.to_projectile())
                .collect();
            crate::entity::mob::projectile::with_projectiles(|list| list.extend(restored));
        }
        self.worlds.bosses = data
            .bosses
            .iter()
            .filter_map(saved_boss_to_runtime)
            .collect();
        self.worlds.next_boss_id = data.next_boss_id.max(
            self.worlds
                .bosses
                .iter()
                .map(|b| b.id + 1)
                .max()
                .unwrap_or(0),
        );
        self.worlds.raids = data.raids.to_manager();
        // La difficulté est une propriété du niveau, pas du raid sauvegardé.
        self.worlds
            .raids
            .set_difficulty_all(Difficulty::from_u8(self.worlds.difficulty.min(3) as u8));
        self.worlds.bad_omen = data
            .raids
            .bad_omen
            .min(crate::world::raid::MAX_BAD_OMEN_LEVEL);
        self.worlds.hero_of_village = data.raids.hero_state();
        self.worlds.raid_seed = data.raids.raid_seed;
        self.worlds.wandering_trader_spawner =
            crate::world::wandering_trader::WanderingTraderSpawner::from_saved(
                data.wandering_trader.spawn_delay,
                data.wandering_trader.spawn_chance,
            );
        // Minuteurs transitoires (non persistés en Vanilla) des spawners
        // personnalisés de l'Overworld.
        self.worlds.phantom_spawner =
            crate::world::custom_spawners::PhantomSpawner::new();
        self.worlds.patrol_spawner =
            crate::world::custom_spawners::PatrolSpawner::new();
        self.worlds.cat_spawner = crate::world::custom_spawners::CatSpawner::new();
        self.worlds.village_siege = crate::world::custom_spawners::VillageSiege::new();
        self.worlds.fishing = data
            .fishing
            .as_ref()
            .map(saves::SavedFishing::to_state)
            .unwrap_or_default();
        self.worlds.fishing_xp = data.fishing_xp;
        let mut fight_scan_events: Vec<FightEvent> = Vec::new();
        self.worlds.end_fight = data.dragon_fight.as_ref().map(|saved| {
            let mut fight = saved.to_fight();
            if fight.needs_state_scanning {
                let has_dragon = self
                    .mobs
                    .iter()
                    .any(|mob| mob.kind == MobKind::EnderDragon && !mob.is_dead());
                let world_info = self
                    .world
                    .lock()
                    .ok()
                    .map(|world| {
                        let origin_y = crate::world::gen::with_world_gen_dim(
                            world.generator.seed(),
                            crate::world::gen::dimension::Dimension::End,
                            |generator| generator.end_podium_y(),
                        )
                        .unwrap_or(64);
                        let portal = fight.portal_location.unwrap_or([0, origin_y, 0]);
                        if fight.portal_location.is_none() {
                            fight.portal_location = Some(portal);
                        }
                        let egg_id =
                            crate::minecraft_data::id_by_name("dragon_egg").unwrap_or(0);
                        let has_egg = crate::world::block::block_of_state(world.get_state_world(
                            portal[0],
                            portal[1] + crate::entity::boss::DRAGON_EGG_HEIGHT,
                            portal[2],
                        )) == egg_id;
                        let gateway_id =
                            crate::world::block::portal::end_gateway_block_id();
                        let has_gateway =
                            (0..crate::entity::boss::GATEWAY_COUNT as i32).any(|i| {
                                let angle = 2.0
                                    * (-std::f64::consts::PI
                                        + 0.157_079_632_679_489_66 * i as f64);
                                let x = (crate::entity::boss::GATEWAY_DISTANCE * angle.cos())
                                    .floor() as i32;
                                let z = (crate::entity::boss::GATEWAY_DISTANCE * angle.sin())
                                    .floor() as i32;
                                crate::world::block::block_of_state(
                                    world.get_state_world(x, 75, z),
                                ) == gateway_id
                            });
                        let active_portal = end_fight_has_active_exit_portal(&world, portal);
                        (active_portal, has_egg, has_gateway)
                    })
                    .unwrap_or((false, false, false));
                let (active_portal, has_egg, has_gateway) = world_info;
                let has_active_exit_portal = active_portal && (has_egg || has_gateway);
                let events = fight.scan_state(has_active_exit_portal, has_dragon);
                if active_portal && !has_active_exit_portal {
                    fight_scan_events.push(FightEvent::SpawnExitPortal { active: false });
                }
                fight_scan_events.extend(events);
                if has_dragon && has_active_exit_portal {
                    if let Some(uuid) = self
                        .mobs
                        .iter()
                        .find(|mob| {
                            mob.kind == MobKind::EnderDragon && !mob.is_dead()
                        })
                        .and_then(|mob| mob.java_uuid)
                    {
                        fight.set_dragon_uuid(Some(uuid));
                    }
                }
            }
            fight
        });
        if !fight_scan_events.is_empty() {
            self.apply_fight_events(fight_scan_events);
        }
        self.rng = rng;
    }

    /// Remet à zéro l'état dynamique **avant** de charger un autre monde : un
    /// nouveau monde ne doit hériter ni des boss, ni des raids, ni des
    /// véhicules, ni de la pêche du précédent.
    pub fn reset_native_dynamic_state(&mut self) {
        self.worlds.bosses.clear();
        self.worlds.boss_projectiles.clear();
        self.worlds.boss_events.clear();
        // Nuages de souffle (`AreaEffectCloud`) : registre thread-local, comme
        // les projectiles de boss ; aucun ne doit survivre au changement de monde.
        crate::entity::boss::clear_area_effect_clouds();
        self.worlds.next_boss_id = 0;
        self.worlds.end_fight = None;
        self.worlds.raids = crate::world::raid::RaidManager::new();
        self.worlds.bad_omen = 0;
        self.worlds.hero_of_village = None;
        self.worlds.raid_events.clear();
        self.worlds.raid_seed = 0;
        self.worlds.boats.clear();
        self.worlds.minecarts.clear();
        crate::world::block_entity::tnt::clear_primed();
        crate::world::block_entity::tnt::clear_pending_fx();
        crate::entity::xp_orb::clear_xp_orbs();
        crate::entity::falling_block::clear_falling_blocks();
        crate::entity::mob::projectile::clear_projectiles();
        self.worlds.decorations.clear();
        self.worlds.armor_stands.clear();
        self.worlds.vehicle_events.clear();
        self.worlds.fishing = Default::default();
        self.worlds.fishing_events.clear();
        self.worlds.fishing_xp = 0;
    }
}

fn boss_phase_name(phase: crate::entity::boss::BossPhase) -> &'static str {
    use crate::entity::boss::{BossPhase, DragonPhase, WitherPhase};
    match phase {
        // Noms historiques conservés pour `saved_boss_to_runtime` (les 7
        // anciennes phases condensées) ; les 4 phases distinctes ajoutées
        // (D9) utilisent leur nom Vanilla.
        BossPhase::Dragon(DragonPhase::HoldingPattern) => "Hover",
        BossPhase::Dragon(DragonPhase::StrafePlayer) => "Strafe",
        BossPhase::Dragon(DragonPhase::LandingApproach) => "FlyToPortal",
        BossPhase::Dragon(DragonPhase::Landing) => "Landing",
        BossPhase::Dragon(DragonPhase::Takeoff) => "Takeoff",
        BossPhase::Dragon(DragonPhase::SittingFlaming) => "BreathAttack",
        BossPhase::Dragon(DragonPhase::SittingScanning) => "SittingScanning",
        BossPhase::Dragon(DragonPhase::SittingAttacking) => "SittingAttacking",
        BossPhase::Dragon(DragonPhase::ChargingPlayer) => "ChargingPlayer",
        BossPhase::Dragon(DragonPhase::Dying) => "Die",
        BossPhase::Dragon(DragonPhase::Hovering) => "Hovering",
        BossPhase::Wither(WitherPhase::Chase) => "Chase",
        BossPhase::Wither(WitherPhase::Hover) => "Hover",
        BossPhase::Wither(WitherPhase::Flee) => "Flee",
    }
}

fn saved_boss_from_runtime(runtime: &BossRuntime) -> saves::SavedBoss {
    let (kind, seed) = match &runtime.boss {
        Boss::Dragon(_) => ("dragon", 0x5EED_0001u32),
        Boss::Wither(_) => ("wither", 0x5EED_0002u32),
    };
    save_boss_parts(
        runtime.id,
        kind,
        runtime.boss.health(),
        runtime.boss.position(),
        runtime.boss.velocity(),
        boss_phase_name(runtime.boss.phase()),
        boss_phase_name(runtime.last_phase),
        seed,
    )
}

#[allow(clippy::too_many_arguments)]
fn save_boss_parts(
    id: u32,
    kind: &str,
    health: f32,
    position: Vector3<f32>,
    velocity: Vector3<f32>,
    phase: &str,
    last_phase: &str,
    seed: u32,
) -> saves::SavedBoss {
    saves::SavedBoss {
        id,
        kind: kind.to_string(),
        health,
        position: saves::SavedVec3::from_vec(position),
        velocity: saves::SavedVec3::from_vec(velocity),
        phase: phase.to_string(),
        phase_ticks: 0,
        seed,
        last_phase: last_phase.to_string(),
        extra: Default::default(),
    }
}

fn saved_boss_to_runtime(saved: &saves::SavedBoss) -> Option<BossRuntime> {
    use crate::entity::boss::{DragonPhase, WitherPhase};
    let position = saved.position.to_vec();
    let mut boss = match saved.kind.as_str() {
        "dragon" => Boss::Dragon(EnderDragon::new(position, saved.seed.max(1))),
        "wither" => Boss::Wither(Wither::new(position, saved.seed.max(1))),
        _ => return None,
    };
    if saved.health <= 0.0 {
        return None;
    }
    match &mut boss {
        Boss::Dragon(dragon) => {
            dragon.set_health(saved.health);
            let phase = match saved.phase.as_str() {
                "Strafe" => Some(DragonPhase::Strafe),
                "FlyToPortal" => Some(DragonPhase::FlyToPortal),
                "Landing" => Some(DragonPhase::Landing),
                "Takeoff" => Some(DragonPhase::Takeoff),
                "BreathAttack" => Some(DragonPhase::BreathAttack),
                "Die" => Some(DragonPhase::Die),
                _ => Some(DragonPhase::Hover),
            };
            if let Some(phase) = phase {
                dragon.set_phase(phase);
            }
        }
        Boss::Wither(wither) => {
            wither.set_health(saved.health);
            let phase = match saved.phase.as_str() {
                "Hover" => Some(WitherPhase::Hover),
                "Flee" => Some(WitherPhase::Flee),
                _ => Some(WitherPhase::Chase),
            };
            if let Some(phase) = phase {
                wither.set_phase(phase);
            }
        }
    }
    Some(BossRuntime {
        id: saved.id,
        last_phase: boss.phase(),
        boss,
    })
}

fn is_boss_kind(kind: MobKind) -> bool {
    matches!(kind, MobKind::EnderDragon | MobKind::Wither)
}

fn is_raid_illager(kind: MobKind) -> bool {
    matches!(
        kind,
        MobKind::Pillager
            | MobKind::Vindicator
            | MobKind::Evoker
            | MobKind::Ravager
            | MobKind::Witch
            | MobKind::Illusioner
    )
}

/// `Raider.ALLOWED_ITEMS` : bannière blanche portant exactement les motifs
/// et `HideFlags` de `Raid.getLeaderBannerInstance`.
fn is_ominous_banner_item(item: &crate::entity::ItemEntity) -> bool {
    if !item
        .meta
        .as_ref()
        .is_some_and(crate::world::raid::is_ominous_banner_meta)
    {
        return false;
    }
    crate::minecraft_data::item_id_u16("white_banner").is_some_and(|id| item.item_id == id)
        || crate::minecraft_data::id_by_name("white_banner").is_some_and(|id| item.block_id == id)
}

/// AABB gonflée de `(dx, dy, dz)` (retourne `None` si dimensions invalides ;
/// utilisé uniquement pour les tests d'intersection des items).
fn inflate_aabb_by(
    aabb: &crate::physics::Aabb,
    dx: f32,
    dy: f32,
    dz: f32,
) -> Option<crate::physics::Aabb> {
    Some(crate::physics::Aabb {
        min: cgmath::Point3::new(aabb.min.x - dx, aabb.min.y - dy, aabb.min.z - dz),
        max: cgmath::Point3::new(aabb.max.x + dx, aabb.max.y + dy, aabb.max.z + dz),
    })
}

/// Contexte raid des raiders avant le tick des mobs :
///   · `raid_loss` : raid le plus proche (parmi les raids non arrêtés) en
///     défaite (`RaiderCelebration`) ;
///   · `raid_has_leader` : un chef vivant du raid porte la bannière funeste
///     (approximation de `Raid.getLeader(wave) != null`, le moteur ne suit pas
///     la vague de chaque raider) ;
///   · `raid_banner_item` : première bannière funeste au sol dans l'AABB
///     gonflée `(16, 8, 16)` pour un raider éligible à devenir chef
///     (`ObtainRaidLeaderBannerGoal.canUse`), sinon `None`.
fn assign_raid_banner_contexts(
    mobs: &mut [Mob],
    items: &[crate::entity::ItemEntity],
    raids: &crate::world::raid::RaidManager,
) {
    use crate::world::raid::RaidStatus;
    let mut raid_infos: Vec<([i32; 3], RaidStatus)> = raids
        .raids()
        .values()
        .filter(|r| !r.is_stopped())
        .map(|r| ([r.center.x, r.center.y, r.center.z], r.status))
        .collect();
    raid_infos.sort_by_key(|(c, _)| (c[0], c[1], c[2]));
    let ongoing: Vec<[i32; 3]> = raid_infos
        .iter()
        .filter(|(_, st)| *st == RaidStatus::Ongoing)
        .map(|(c, _)| *c)
        .collect();
    let nearest = |pos: Vector3<f32>, centers: &[[i32; 3]]| -> Option<[i32; 3]> {
        centers
            .iter()
            .copied()
            .min_by(|a, b| {
                let da = (a[0] as f32 - pos.x).powi(2) + (a[2] as f32 - pos.z).powi(2);
                let db = (b[0] as f32 - pos.x).powi(2) + (b[2] as f32 - pos.z).powi(2);
                da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
            })
    };
    let mut leader_centers: Vec<[i32; 3]> = Vec::new();
    for mob in mobs.iter() {
        if mob.raid && mob.is_alive() && mob.patrol_leader && mob.head_is_ominous_banner() {
            if let Some(c) = nearest(mob.position, &ongoing) {
                if !leader_centers.contains(&c) {
                    leader_centers.push(c);
                }
            }
        }
    }
    let banners: Vec<crate::physics::Aabb> = items
        .iter()
        .filter(|it| it.count > 0 && it.pickup_delay == 0 && is_ominous_banner_item(it))
        .map(|it| it.aabb())
        .collect();
    for mob in mobs.iter_mut() {
        mob.raid_loss = false;
        mob.raid_has_leader = false;
        mob.raid_banner_item = None;
        mob.pending_pickup_leader_banner = false;
        if !mob.raid {
            continue;
        }
        let current = raid_infos
            .iter()
            .copied()
            .min_by(|a, b| {
                let da = (a.0[0] as f32 - mob.position.x).powi(2)
                    + (a.0[2] as f32 - mob.position.z).powi(2);
                let db = (b.0[0] as f32 - mob.position.x).powi(2)
                    + (b.0[2] as f32 - mob.position.z).powi(2);
                da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(_, st)| st);
        mob.raid_loss =
            crate::entity::mob::is_raider_kind(mob.kind) && current == Some(RaidStatus::Loss);
        let Some(center) = nearest(mob.position, &ongoing) else {
            continue;
        };
        mob.raid_has_leader = leader_centers.contains(&center);
        if !mob.is_dead()
            && crate::entity::mob::is_raider_kind(mob.kind)
            && !mob.head_is_ominous_banner()
            && !mob.raid_has_leader
        {
            let aabb = mob.aabb();
            let Some(expanded) = inflate_aabb_by(&aabb, 16.0, 8.0, 16.0) else {
                continue;
            };
            if let Some(ia) = banners.iter().find(|ia| {
                !(ia.min.x > expanded.max.x
                    || ia.max.x < expanded.min.x
                    || ia.min.y > expanded.max.y
                    || ia.max.y < expanded.min.y
                    || ia.min.z > expanded.max.z
                    || ia.max.z < expanded.min.z)
            }) {
                let cx = (ia.min.x + ia.max.x) * 0.5;
                let cz = (ia.min.z + ia.max.z) * 0.5;
                mob.raid_banner_item = Some(Vector3::new(cx, ia.min.y, cz));
            }
        }
    }
}

/// `Raid.setLeader` / `PatrollingMonster.finalizeSpawn` : équipe la tête avec
/// la bannière funeste (`WHITE_BANNER` + motifs) et `setDropChance(HEAD, 2.0)`.
pub(crate) fn equip_ominous_banner(mob: &mut Mob) {
    let Some(block_id) = crate::minecraft_data::id_by_name("white_banner") else {
        return;
    };
    mob.set_patrol_leader(true);
    mob.equipment.head = EquippedItem {
        stack: ItemStack::new(block_id, 1),
        meta: Some(ominous_banner_meta()),
        raw: None,
        drop_chance: 2.0,
    };
    // Index 3 = `EquipmentSlot.HEAD` dans `ArmorDropChances` (pieds→tête).
    mob.equipment.armor_drop_chances[3] = 2.0;
    mob.equipment.from_java = true;
}

/// Durée de vie des projectiles de boss (`BossProjectileRuntime.life`).
const BOSS_PROJECTILE_LIFE: i32 = 100;

/// Carré de la distance d'un point au segment `[a, b]` (test d'impact
/// `DragonFireball` contre le joueur).
fn point_segment_distance_sq(
    a: Vector3<f32>,
    b: Vector3<f32>,
    p: Vector3<f32>,
) -> f32 {
    let ab = b - a;
    let len2 = ab.magnitude2();
    if len2 <= 1.0e-12 {
        return (p - a).magnitude2();
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    (p - (a + ab * t)).magnitude2()
}

/// Effets différés de `ThrownPotion.dowseFire` (son, fumée, particules de
/// `CampfireBlock.dowse`/`AbstractCandleBlock.extinguish`) collectés pendant
/// la mutation du monde puis émis hors verrou par `update_projectiles`.
pub(crate) enum DouseEffect {
    Sound {
        name: &'static str,
        pos: [f32; 3],
        volume: f32,
        pitch: f32,
    },
    CampfireDowse {
        pos: (i32, i32, i32),
        signal: bool,
    },
    CandleSmoke {
        pos: [f32; 3],
        velocity: [f32; 3],
    },
}

/// `ThrownPotion.onHitBlock` → `dowseFire` (l.194-206) : le bloc devant la
/// face, son opposé et les quatre voisins horizontaux. Le moteur éteint `fire`
/// / `soul_fire` (suppression du bloc), les bougies (`lit = false` +
/// `AbstractCandleBlock.extinguish` : fumée aux offsets, son
/// `block.candle.extinguish` 1,0/1,0, `GameEvent.BLOCK_CHANGE`) et les feux de
/// camp (`lit = false`, `CampfireBlock.dowse` : `levelEvent(1009)` →
/// `block.fire.extinguish` 0,5 / `2,6 ± 0,8`, 20 gerbes de fumée, `dowse()` du
/// block entity et `GameEvent.BLOCK_CHANGE`).
pub(crate) fn douse_fire_area(
    world: &mut World,
    block_pos: (i32, i32, i32),
    normal: (i32, i32, i32),
    rng: &mut u32,
    fx: &mut Vec<DouseEffect>,
) {
    let front = (block_pos.0 + normal.0, block_pos.1 + normal.1, block_pos.2 + normal.2);
    douse_fire_at(world, front, rng, fx);
    douse_fire_at(
        world,
        (front.0 - normal.0, front.1 - normal.1, front.2 - normal.2),
        rng,
        fx,
    );
    for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
        douse_fire_at(world, (front.0 + dx, front.1, front.2 + dz), rng, fx);
    }
}

/// `ThrownPotion.dowseFire` : `BlockTags.FIRE` → retrait ; bougie/feu de camp
/// allumés → extinction fidèle (voir [`DouseEffect`]).
fn douse_fire_at(
    world: &mut World,
    pos: (i32, i32, i32),
    rng: &mut u32,
    fx: &mut Vec<DouseEffect>,
) {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let block = crate::world::block::block_of_state(state);
    let name = crate::minecraft_data::block_name(block);
    if name == "fire" || name == "soul_fire" {
        world.set_block_world(pos.0, pos.1, pos.2, crate::world::chunk::BLOCK_AIR);
        return;
    }
    let is_candle = name == "candle"
        || name.ends_with("_candle")
        || name == "candle_cake"
        || name.ends_with("_candle_cake");
    let is_campfire = name == "campfire" || name == "soul_campfire";
    if !(is_candle || is_campfire)
        || crate::world::block::property(state, "lit") != Some("true")
    {
        return;
    }
    if is_campfire {
        let signal = crate::world::block::property(state, "signal_fire") == Some("true");
        let pitch = 2.6 + (crate::entity::rand01(rng) - crate::entity::rand01(rng)) * 0.8;
        fx.push(DouseEffect::Sound {
            name: "block.fire.extinguish",
            pos: [pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5],
            volume: 0.5,
            pitch,
        });
        fx.push(DouseEffect::CampfireDowse { pos, signal });
        // `CampfireBlock.dowse` → `CampfireBlockEntity.dowse()`.
        let mut taken = crate::world::block_entity::take(pos);
        if let Some(crate::world::block_entity::BlockEntity::Campfire(mut c)) = taken.take() {
            c.dowse();
            crate::world::block_entity::store(
                pos,
                crate::world::block_entity::BlockEntity::Campfire(c),
            );
        }
        if let Some(unlit) = crate::world::block::state_with_over(state, &[("lit", "false")]) {
            world.set_state_world(pos.0, pos.1, pos.2, unlit);
            crate::world::game_event::emit(
                world,
                crate::world::game_event::GameEvent::BlockChange,
                [pos.0 as f64 + 0.5, pos.1 as f64 + 0.5, pos.2 as f64 + 0.5],
                crate::world::game_event::GameEventContext::new(false, Some(unlit)),
            );
        }
    } else {
        // `AbstractCandleBlock.extinguish` : `setLit(false)`, fumée aux
        // offsets `PARTICLE_OFFSETS`, son `block.candle.extinguish` (1,0/1,0),
        // puis `GameEvent.BLOCK_CHANGE`.
        let offsets: Vec<[f32; 3]> =
            crate::render::particles_ambient::candle_offsets_for_block(name, state)
                .to_vec();
        if let Some(unlit) = crate::world::block::state_with_over(state, &[("lit", "false")]) {
            world.set_state_world(pos.0, pos.1, pos.2, unlit);
            for off in offsets {
                fx.push(DouseEffect::CandleSmoke {
                    pos: [pos.0 as f32 + off[0], pos.1 as f32 + off[1], pos.2 as f32 + off[2]],
                    velocity: [0.0, 0.1, 0.0],
                });
            }
            fx.push(DouseEffect::Sound {
                name: "block.candle.extinguish",
                pos: [pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5],
                volume: 1.0,
                pitch: 1.0,
            });
            crate::world::game_event::emit(
                world,
                crate::world::game_event::GameEvent::BlockChange,
                [pos.0 as f64 + 0.5, pos.1 as f64 + 0.5, pos.2 as f64 + 0.5],
                crate::world::game_event::GameEventContext::new(false, Some(unlit)),
            );
        }
    }
}

/// `LevelEvent 3002` : particules `ELECTRIC_SPARK` d'un impact de foudre
/// (`ParticleUtils.spawnParticlesAlongAxis` pour un paratonnerre, sinon
/// `spawnParticlesOnBlockFaces` pour les blocs de cuivre nettoyés).
fn spawn_electric_sparks(
    renderer: &mut crate::render::Renderer,
    rng: &mut u32,
    events: &[crate::world::lightning_strike::SparkEvent],
) {
    use crate::render::particles::ParticleKind;
    let next_double = |rng: &mut u32, min: f32, max: f32| -> f32 {
        min + crate::entity::rand01(rng) * (max - min)
    };
    let particles = renderer.particles_mut();
    for event in events {
        let center = cgmath::Vector3::new(
            event.pos.0 as f32 + 0.5,
            event.pos.1 as f32 + 0.5,
            event.pos.2 as f32 + 0.5,
        );
        if event.data >= 0 {
            // `spawnParticlesAlongAxis(axis, level, pos, 0.125, ELECTRIC_SPARK, UniformInt.of(10, 19))`.
            let axis = event.data;
            let (flag_x, flag_y, flag_z) = (axis == 0, axis == 1, axis == 2);
            let spacing = 0.125f32;
            let count = crate::entity::rand_int(rng, 10) + 10;
            for _ in 0..count {
                let p = cgmath::Vector3::new(
                    center.x
                        + next_double(rng, -1.0, 1.0)
                            * if flag_x { 0.5 } else { spacing },
                    center.y
                        + next_double(rng, -1.0, 1.0)
                            * if flag_y { 0.5 } else { spacing },
                    center.z
                        + next_double(rng, -1.0, 1.0)
                            * if flag_z { 0.5 } else { spacing },
                );
                let v = cgmath::Vector3::new(
                    if flag_x { next_double(rng, -1.0, 1.0) } else { 0.0 },
                    if flag_y { next_double(rng, -1.0, 1.0) } else { 0.0 },
                    if flag_z { next_double(rng, -1.0, 1.0) } else { 0.0 },
                );
                particles.spawn_with_velocity(ParticleKind::ElectricSpark, p, v);
            }
        } else {
            // `spawnParticlesOnBlockFaces(..., UniformInt.of(3, 5))` : 6 faces.
            let dirs: [([f32; 3], [f32; 3]); 6] = [
                ([0.0, -1.0, 0.0], [0.0, -1.0, 0.0]),
                ([0.0, 1.0, 0.0], [0.0, 1.0, 0.0]),
                ([0.0, 0.0, -1.0], [0.0, 0.0, -1.0]),
                ([0.0, 0.0, 1.0], [0.0, 0.0, 1.0]),
                ([-1.0, 0.0, 0.0], [-1.0, 0.0, 0.0]),
                ([1.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
            ];
            for (_, normal) in dirs {
                let count = crate::entity::rand_int(rng, 3) + 3;
                for _ in 0..count {
                    let speed = [
                        next_double(rng, -0.5, 0.5),
                        next_double(rng, -0.5, 0.5),
                        next_double(rng, -0.5, 0.5),
                    ];
                    let offset = 0.55f32;
                    let p = cgmath::Vector3::new(
                        center.x
                            + if normal[0] == 0.0 {
                                next_double(rng, -0.5, 0.5)
                            } else {
                                normal[0] * offset
                            },
                        center.y
                            + if normal[1] == 0.0 {
                                next_double(rng, -0.5, 0.5)
                            } else {
                                normal[1] * offset
                            },
                        center.z
                            + if normal[2] == 0.0 {
                                next_double(rng, -0.5, 0.5)
                            } else {
                                normal[2] * offset
                            },
                    );
                    let v = cgmath::Vector3::new(
                        if normal[0] == 0.0 { speed[0] } else { 0.0 },
                        if normal[1] == 0.0 { speed[1] } else { 0.0 },
                        if normal[2] == 0.0 { speed[2] } else { 0.0 },
                    );
                    particles.spawn_with_velocity(ParticleKind::ElectricSpark, p, v);
                }
            }
        }
    }
}

fn boss_sound_event(sound: BossSound) -> crate::audio::SoundEvent {
    use crate::audio::{mob_event, MobSoundAction, SoundEvent};
    match sound {
        // Fichiers Vanilla `mob/enderdragon/{growl,wings,end}` via la fiche
        // `enderdragon` (`MobSoundAction` : ambient = growl, attack = wings).
        BossSound::DragonGrowl => {
            mob_event("enderdragon", MobSoundAction::Ambient).unwrap_or(SoundEvent::MobAmbient)
        }
        BossSound::DragonFlap => {
            mob_event("enderdragon", MobSoundAction::Attack).unwrap_or(SoundEvent::MobAmbient)
        }
        BossSound::DragonFireball => SoundEvent::BowShoot,
        BossSound::DragonBreath => {
            mob_event("enderdragon", MobSoundAction::Ambient).unwrap_or(SoundEvent::MobAmbient)
        }
        BossSound::DragonDeath => {
            mob_event("enderdragon", MobSoundAction::Death).unwrap_or(SoundEvent::MobDeath)
        }
        BossSound::WitherAmbient => {
            mob_event("wither", MobSoundAction::Ambient).unwrap_or(SoundEvent::MobAmbient)
        }
        BossSound::WitherShoot => {
            mob_event("wither", MobSoundAction::Attack).unwrap_or(SoundEvent::BowShoot)
        }
        BossSound::WitherSpawn => {
            mob_event("wither", MobSoundAction::Ambient).unwrap_or(SoundEvent::MobAmbient)
        }
        BossSound::WitherDeath => {
            mob_event("wither", MobSoundAction::Death).unwrap_or(SoundEvent::MobDeath)
        }
    }
}

/// `EndDragonFight.hasActiveExitPortal()` : présence d'un bloc `end_portal`
/// (`TheEndPortalBlockEntity`) dans la zone du podium. Le monde Vanilla scanne
/// les chunks `-8..8` autour de l'origine ; le moteur vérifie le volume du
/// podium (seul portail de l'End généré).
fn end_fight_has_active_exit_portal(world: &World, portal: [i32; 3]) -> bool {
    let portal_id = crate::world::block::portal::end_portal_block_id();
    for y in (portal[1] - 1)..=(portal[1] + 1) {
        for x in (portal[0] - 4)..=(portal[0] + 4) {
            for z in (portal[2] - 4)..=(portal[2] + 4) {
                let state = world.get_state_world(x, y, z);
                if crate::world::block::block_of_state(state) == portal_id {
                    return true;
                }
            }
        }
    }
    false
}

/// `EndDragonFight.respawnDragon` : convertit en `end_stone` les blocs
/// `bedrock`/`end_portal` du motif `exitPortalPattern` centré sur `origin`
/// (colonne de 3 blocs au-dessus, anneau au niveau du portail, disque de
/// bedrock en dessous) avant `spawnExitPortal(false)`.
fn clear_exit_portal_pattern(world: &mut World, origin: [i32; 3]) {
    use crate::world::gen::blocks::{BLOCK_BEDROCK, BLOCK_END_PORTAL, BLOCK_END_STONE};
    let (ox, oy, oz) = (origin[0], origin[1], origin[2]);
    let end_stone = crate::world::block::default_state(BLOCK_END_STONE);
    let mut positions: Vec<[i32; 3]> = Vec::new();
    // Couche k=4 (sous l'anneau) : disque `closerThan(origin, 2.5)`.
    for dx in -2i32..=2 {
        for dz in -2i32..=2 {
            if dx * dx + dz * dz <= 6 {
                positions.push([ox + dx, oy - 1, oz + dz]);
            }
        }
    }
    // Couche k=3 (anneau + centre) : `closerThan(2.5) || closerThan(3.5)`.
    for dx in -3i32..=3 {
        for dz in -3i32..=3 {
            let d2 = (dx * dx + dz * dz) as f64;
            if (d2 >= 6.25 && d2 < 12.25) || (dx == 0 && dz == 0) {
                positions.push([ox + dx, oy, oz + dz]);
            }
        }
    }
    // Couches k=0..2 : colonne de 3 blocs au-dessus du centre.
    for dy in 1i32..=3 {
        positions.push([ox, oy + dy, oz]);
    }
    for [x, y, z] in positions {
        let state = world.get_state_world(x, y, z);
        let block = crate::world::block::block_of_state(state);
        if block == BLOCK_BEDROCK || block == BLOCK_END_PORTAL {
            world.set_state_world(x, y, z, end_stone);
        }
    }
}

/// `Heightmap.Types.MOTION_BLOCKING` : premier y d'air au-dessus du bloc
/// solide ou fluide le plus haut de la colonne `(x, z)` (coordonnées locales
/// de la dimension, identiques aux coordonnées Vanilla dans l'End).
fn motion_blocking_heightmap_y(world: &World, x: i32, z: i32) -> Option<i32> {
    let dim = world.dimension;
    let min_y = dim.min_y();
    let max_y = min_y + dim.height() - 1;
    for y in (min_y..=max_y).rev() {
        // `World::get_state_world` attend le y local (`to_local_y`).
        let local_y = dim.to_local_y(y);
        let state = world.get_state_world(x, local_y, z);
        let block = crate::world::block::block_of_state(state);
        let solid = crate::minecraft_data::collision_boxes(block)
            .map(|boxes| !boxes.is_empty())
            .unwrap_or(false);
        if solid || crate::minecraft_data::is_fluid(block) {
            return Some(y + 1);
        }
    }
    Some(min_y)
}

/// `BlockTags.DRAGON_IMMUNE` (1.20.1, client.jar `data/minecraft/tags/blocks/
/// dragon_immune.json`).
fn dragon_immune_block(block: u16) -> bool {
    matches!(
        crate::minecraft_data::block_name(block),
        "barrier"
            | "bedrock"
            | "end_portal"
            | "end_portal_frame"
            | "end_gateway"
            | "command_block"
            | "repeating_command_block"
            | "chain_command_block"
            | "structure_block"
            | "jigsaw"
            | "moving_piston"
            | "obsidian"
            | "crying_obsidian"
            | "end_stone"
            | "iron_bars"
            | "respawn_anchor"
            | "reinforced_deepslate"
    )
}

/// `BlockTags.DRAGON_TRANSPARENT` (1.20.1 : `light` + `#minecraft:fire`).
fn dragon_transparent_block(block: u16) -> bool {
    matches!(
        crate::minecraft_data::block_name(block),
        "light" | "fire" | "soul_fire"
    )
}

/// `EnderDragon.checkWalls(AABB)` : parcourt les blocs de la boîte.
///
/// - bloc non air et non `dragon_transparent` :
///   - `mobGriefing` et non `dragon_immune` → retiré (`removeBlock`),
///     `flag1 = true` ;
///   - sinon `flag = true` (bloc bloquant, `inWall`).
///
/// Retourne `(flag, flag1)`. Le `levelEvent(2008, pos)` associé à `flag1` est
/// une particule cliente (`ParticleTypes.EXPLOSION`) sans bus ici.
fn dragon_check_walls(
    world: &mut World,
    aabb: &crate::physics::Aabb,
    mob_griefing: bool,
    rng: &mut u32,
) -> (bool, bool, Option<(i32, i32, i32)>) {
    let min_x = aabb.min.x.floor() as i32;
    let min_y = aabb.min.y.floor() as i32;
    let min_z = aabb.min.z.floor() as i32;
    let max_x = aabb.max.x.floor() as i32;
    let max_y = aabb.max.y.floor() as i32;
    let max_z = aabb.max.z.floor() as i32;
    let mut flag = false;
    let mut flag1 = false;
    let air = crate::world::block::default_state(crate::world::gen::blocks::BLOCK_AIR);
    for x in min_x..=max_x {
        for y in min_y..=max_y {
            for z in min_z..=max_z {
                let state = world.get_state_world(x, y, z);
                if crate::world::block::is_air_state(state) {
                    continue;
                }
                let block = crate::world::block::block_of_state(state);
                if dragon_transparent_block(block) {
                    continue;
                }
                if mob_griefing && !dragon_immune_block(block) {
                    if world.set_state_world_no_update(x, y, z, air) {
                        world.queue_neighbor_update((x, y, z));
                        flag1 = true;
                    }
                } else {
                    flag = true;
                }
            }
        }
    }
    let event_pos = if flag1 {
        // Position aléatoire dans l'AABB pour `levelEvent(2008, pos, 0)` :
        // `new BlockPos(minX + nextInt(maxX - minX + 1), minY + nextInt(...),
        // minZ + nextInt(...))` (`EnderDragon.checkWalls` l. 452-454).
        let nx = (max_x - min_x + 1).max(1) as u32;
        let ny = (max_y - min_y + 1).max(1) as u32;
        let nz = (max_z - min_z + 1).max(1) as u32;
        Some((
            min_x + crate::entity::rand_int(rng, nx) as i32,
            min_y + crate::entity::rand_int(rng, ny) as i32,
            min_z + crate::entity::rand_int(rng, nz) as i32,
        ))
    } else {
        None
    };
    (flag, flag1, event_pos)
}

/// `EndPodiumFeature.place` (actif : `end_portal` au centre, inactif : air).
///
/// Reproduit exactement la boucle de `EndPodiumFeature` (`PODIUM_RADIUS = 4`,
/// `closerThan(origin, 2.5)` / `3.5`, colonne de bedrock de 4 et 4 torches).
fn place_fight_exit_portal(world: &mut World, origin: [i32; 3], active: bool) {
    use crate::world::gen::blocks::{
        BLOCK_AIR, BLOCK_BEDROCK, BLOCK_END_PORTAL, BLOCK_END_STONE, BLOCK_WALL_TORCH,
    };
    let (ox, oy, oz) = (origin[0], origin[1], origin[2]);
    let bedrock = crate::world::block::default_state(BLOCK_BEDROCK);
    let end_stone = crate::world::block::default_state(BLOCK_END_STONE);
    let air = crate::world::block::default_state(BLOCK_AIR);
    let portal = crate::world::block::default_state(BLOCK_END_PORTAL);

    // Blocs de la coquille (`betweenClosed((x-4, y-1, z-4), (x+4, y+32, z+4))`).
    for y in (oy - 1)..=(oy + 32) {
        for x in (ox - 4)..=(ox + 4) {
            for z in (oz - 4)..=(oz + 4) {
                let dx = x - ox;
                let dy = y - oy;
                let dz = z - oz;
                let d2 = dx * dx + dy * dy + dz * dz;
                let inner = d2 <= 6;
                let outer = d2 <= 12;
                if !inner && !outer {
                    continue;
                }
                let state = if y < oy {
                    if inner {
                        bedrock
                    } else {
                        end_stone
                    }
                } else if y > oy {
                    air
                } else if !inner {
                    bedrock
                } else if active {
                    portal
                } else {
                    air
                };
                world.set_state_world(x, y, z, state);
            }
        }
    }
    for i in 0..4 {
        world.set_state_world(ox, oy + i, oz, bedrock);
    }
    // `blockpos2 = origin.above(2)` : torches murales dans les 4 directions.
    for (dx, dz, facing) in [(0, 1, "south"), (-1, 0, "west"), (0, -1, "north"), (1, 0, "east")] {
        let state = crate::world::block::state_with(BLOCK_WALL_TORCH, &[("facing", facing)])
            .unwrap_or_else(|| crate::world::block::default_state(BLOCK_WALL_TORCH));
        world.set_state_world(ox + dx, oy + 2, oz + dz, state);
    }
}

/// `SpikeFeature.placeSpike` (utilisé par `DragonRespawnAnimation`).
fn place_fight_spike(world: &mut World, spike: &FightSpike) {
    use crate::world::gen::blocks::{
        BLOCK_AIR, BLOCK_BEDROCK, BLOCK_IRON_BARS, BLOCK_OBSIDIAN,
    };
    let obsidian = crate::world::block::default_state(BLOCK_OBSIDIAN);
    let air = crate::world::block::default_state(BLOCK_AIR);
    let i = spike.radius;
    for y in 0..=(spike.height + 10) {
        for x in (spike.center_x - i)..=(spike.center_x + i) {
            for z in (spike.center_z - i)..=(spike.center_z + i) {
                let dx = x - spike.center_x;
                let dz = z - spike.center_z;
                let d2 = dx * dx + dz * dz;
                if d2 <= i * i + 1 && y < spike.height {
                    world.set_state_world(x, y, z, obsidian);
                } else if y > 65 {
                    world.set_state_world(x, y, z, air);
                }
            }
        }
    }
    if spike.guarded {
        for k in -2i32..=2 {
            for l in -2i32..=2 {
                for i1 in 0..=3i32 {
                    let flag = k.abs() == 2;
                    let flag1 = l.abs() == 2;
                    let flag2 = i1 == 3;
                    if !(flag || flag1 || flag2) {
                        continue;
                    }
                    let flag3 = k == -2 || k == 2 || flag2;
                    let flag4 = l == -2 || l == 2 || flag2;
                    let b = |v: bool| if v { "true" } else { "false" };
                    let state = crate::world::block::state_with(
                        BLOCK_IRON_BARS,
                        &[
                            ("north", b(flag3 && l != -2)),
                            ("south", b(flag3 && l != 2)),
                            ("west", b(flag4 && k != -2)),
                            ("east", b(flag4 && k != 2)),
                        ],
                    )
                    .unwrap_or_else(|| crate::world::block::default_state(BLOCK_IRON_BARS));
                    world.set_state_world(spike.center_x + k, spike.height + i1, spike.center_z + l, state);
                }
            }
        }
    }
    world.set_state_world(
        spike.center_x,
        spike.height,
        spike.center_z,
        crate::world::block::default_state(BLOCK_BEDROCK),
    );
}

/// `EndGatewayFeature.place` : cadre de bedrock + bloc `end_gateway` central.
fn place_fight_gateway(world: &mut World, origin: [i32; 3]) {
    use crate::world::gen::blocks::{BLOCK_AIR, BLOCK_BEDROCK, BLOCK_END_GATEWAY};
    let gateway = crate::world::block::default_state(BLOCK_END_GATEWAY);
    let bedrock = crate::world::block::default_state(BLOCK_BEDROCK);
    let air = crate::world::block::default_state(BLOCK_AIR);
    let (ox, oy, oz) = (origin[0], origin[1], origin[2]);
    for y in (oy - 2)..=(oy + 2) {
        for x in (ox - 1)..=(ox + 1) {
            for z in (oz - 1)..=(oz + 1) {
                let flag = x == ox;
                let flag1 = y == oy;
                let flag2 = z == oz;
                let flag3 = (y - oy).abs() == 2;
                let state = if flag && flag1 && flag2 {
                    gateway
                } else if flag1 {
                    air
                } else if flag3 && flag && flag2 {
                    bedrock
                } else if (flag || flag2) && !flag3 {
                    bedrock
                } else {
                    air
                };
                world.set_state_world(x, y, z, state);
            }
        }
    }
}

/// XP d'un mob tué (`Mob.getExperienceReward` / `Mob.xpReward`).
///
/// * bébé → **0** (`shouldDropExperience`, demandé pour cette étape) ;
/// * slime/magma cube → `size` (`Slime.setSize` : `xpReward = i`) ;
/// * sinon → table Vanilla du registre ([`MobKind::xp_points_sized`]).
///
/// Valeur déterministe (borne haute pour les animaux `1 + rand(3)`) : le
/// tirage Vanilla et les orbes d'XP viendront avec `entity::xp_orb`.
fn xp_reward_for(mob: &Mob) -> i32 {
    if mob.baby {
        0
    } else if mob.kind == MobKind::Chicken && mob.chicken_jockey {
        // `Chicken.getExperienceReward` (Chicken.java:131-134) : jockey → 10.
        10
    } else {
        mob.kind.xp_points_sized(mob.size)
    }
}

/// Convertit un compound `ItemStack` Java (equipement d'un mob) en
/// [`ItemEntity`] moteur ; l'UUID Java est généré à la création. `None` si
/// l'item n'est pas dans le registre d'items.
fn item_from_java_stack(stack: &Tag, position: Vector3<f32>, rng: &mut u32) -> Option<ItemEntity> {
    let name = stack.get("id")?.as_str()?;
    let lookup = name.strip_prefix("minecraft:").unwrap_or(name);
    let item_id =
        crate::minecraft_data::item_id_by_name(lookup).and_then(|id| u16::try_from(id).ok())?;
    let block_id = crate::minecraft_data::id_by_name(lookup).unwrap_or(0);
    let count = stack
        .get("Count")
        .and_then(Tag::as_i8)
        .map(|v| v.max(0) as u32)
        .unwrap_or(1)
        .max(1);
    let mut item = ItemEntity::spawn_item(
        item_id,
        block_id,
        count,
        position.x.floor() as i32,
        position.y.floor() as i32,
        position.z.floor() as i32,
        rng,
    );
    // `LivingEntity.spawnAtLocation` : le drop apparaît au centre du mob.
    item.position = Vector3::new(position.x, position.y + 0.5, position.z);
    item.prev_position = item.position;
    item.pickup_delay = crate::entity::DEFAULT_PICKUP_DELAY;
    item.meta = crate::world::java_entity::item_meta_from_nbt(stack);
    Some(item)
}

fn raw_f64s(tag: Option<&Tag>) -> Option<[f64; 3]> {
    let list = tag?.as_list()?;
    let f = |t: &Tag| match t {
        Tag::Double(v) => Some(*v),
        Tag::Float(v) => Some(f64::from(*v)),
        _ => None,
    };
    Some([f(list.first()?)?, f(list.get(1)?)?, f(list.get(2)?)?])
}

fn raw_f32s(tag: Option<&Tag>) -> Option<[f32; 2]> {
    let list = tag?.as_list()?;
    let f = |t: &Tag| match t {
        Tag::Float(v) => Some(*v),
        Tag::Double(v) => Some(*v as f32),
        _ => None,
    };
    Some([f(list.first()?)?, f(list.get(1)?)?])
}

/// Valeur flottante d'un tag NBT numérique (Float/Double/Int…), pour les
/// champs `Health`/`Motion` des entités de templates de structures.
fn tag_f32_value(tag: &Tag) -> Option<f32> {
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

/// Id d'item `arrow` (`items.json` : 761 en 1.20.1) — `Items.ARROW`
/// (`AbstractArrow.getPickupItem`). `None` sans registre d'items chargé.
pub(crate) fn arrow_item_id() -> Option<u16> {
    crate::minecraft_data::item_id_by_name("arrow").and_then(|id| u16::try_from(id).ok())
}

/// Intersection rayon → AABB (slab method) : distance d'entrée si elle tombe
/// dans `[0, max_dist]`, sinon `None`. Utilisé par l'attaque (`attack_mob`).
fn ray_aabb(
    origin: Point3<f32>,
    dir: Vector3<f32>,
    aabb: crate::physics::collision::Aabb,
    max_dist: f32,
) -> Option<f32> {
    let mut tmin = 0.0f32;
    let mut tmax = max_dist;
    for axis in 0..3 {
        let (o, d) = match axis {
            0 => (origin.x, dir.x),
            1 => (origin.y, dir.y),
            _ => (origin.z, dir.z),
        };
        let (lo, hi) = match axis {
            0 => (aabb.min.x, aabb.max.x),
            1 => (aabb.min.y, aabb.max.y),
            _ => (aabb.min.z, aabb.max.z),
        };
        if d.abs() < 1e-6 {
            if o < lo || o > hi {
                return None;
            }
        } else {
            let inv = 1.0 / d;
            let (mut t1, mut t2) = ((lo - o) * inv, (hi - o) * inv);
            if t1 > t2 {
                std::mem::swap(&mut t1, &mut t2);
            }
            tmin = tmin.max(t1);
            tmax = tmax.min(t2);
            if tmin > tmax {
                return None;
            }
        }
    }
    Some(tmin)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::mob::{Goal, Mob};
    use crate::entity::registry::MobKind;
    use crate::inventory::ItemStack;
    use crate::physics::PlayerPhysics;
    use crate::world::chunk::BLOCK_STONE;
    use crate::world::world::World;
    use std::sync::{Arc, Mutex};

    fn flat_app() -> App {
        let mut app = App::new();
        app.audio = None;
        // Les tests historiques de spawn/mobs travaillent avec la règle
        // `doMobSpawning` **active** ; le défaut false (et sa purge) est testé
        // par `do_mob_spawning_false_*` et `do_mob_spawning_reactive_*`.
        app.game_rules.set("doMobSpawning", 1);
        app.mob_spawning_purged = false;
        // Difficulté Normal (2) : un monde chargé a cette difficulté par
        // défaut ; en Paix (0) Vanilla retire les monstres (`Mob.checkDespawn`).
        app.worlds.difficulty = 2;
        let mut world = World::with_seed(41);
        for cx in -3..=3 {
            for cz in -3..=3 {
                world.get_or_create_chunk(cx, cz);
            }
        }
        world.flush_light();
        // Plateforme de pierre **à la hauteur du générateur**, couvrant tout le
        // rayon de spawn (24-48) : le test ne dépend ni du terrain réellement
        // généré (mer, montagnes) ni de la cohérence de `get_height`.
        let h = world.get_height(8.5, 8.5);
        for x in -40..=56 {
            for z in -40..=56 {
                world.set_block_world(x, h, z, crate::world::chunk::BLOCK_GRASS_BLOCK);
                world.set_block_world(x, h + 1, z, 0);
                world.set_block_world(x, h + 2, z, 0);
            }
        }
        app.world = Arc::new(Mutex::new(world));
        app.player = Some(PlayerPhysics::new(Point3::new(8.5, (h + 1) as f32, 8.5)));
        app
    }

    /// Spawner du marchand errant : cycle de 1200 ticks, chance +25 bornée,
    /// apparition du marchand (`DespawnDelay` 48000, offres 5+1) et de deux
    /// lamas marchands dans 4 blocs ; la chance revient à 25 après succès.
    #[test]
    fn marchand_errant_spawn_et_etat_persistant() {
        let mut app = flat_app();
        app.game_rules.set("doTraderSpawning", 1);
        // Choisit une graine où le tirage 1/100 puis 1/10 passent vite.
        app.rng = 0x1357_9BDF;
        let player = app.player.expect("joueur");
        let mut spawned = false;
        for _ in 0..256 {
            app.worlds.wandering_trader_spawner.spawn_delay = 1200;
            app.worlds.wandering_trader_spawner.tick_delay = 1;
            app.worlds.wandering_trader_spawner.spawn_chance = 75;
            let before = app.mobs.len();
            app.tick_wandering_trader(&player);
            if app.mobs.len() > before {
                spawned = true;
                break;
            }
        }
        assert!(spawned, "le marchand errant doit apparaître");
        let trader = app
            .mobs
            .iter()
            .find(|m| m.kind == MobKind::WanderingTrader)
            .expect("marchand errant");
        assert_eq!(trader.despawn_delay, crate::world::wandering_trader::TRADER_DESPAWN_DELAY);
        let state = trader.villager.as_ref().expect("état marchand (offres)");
        assert_eq!(state.offers.len(), 6, "5 offres + 1 offre rare");
        let llamas = app
            .mobs
            .iter()
            .filter(|m| m.kind == MobKind::TraderLlama)
            .count();
        assert!(llamas >= 1, "au moins un lama marchand à côté : {llamas}");
        assert!(llamas <= 2, "au plus deux lamas marchands : {llamas}");
        assert_eq!(
            app.worlds.wandering_trader_spawner.spawn_chance,
            25,
            "succès → chance remise à 25"
        );
        // L'état du spawner survit à l'aller-retour `entities.json`.
        let snapshot = app.native_entities_snapshot();
        assert_eq!(snapshot.wandering_trader.spawn_delay, 24000);
        let mut rng = 7u32;
        let restored = snapshot.mobs[0].to_mob(&mut rng).expect("mob relu");
        assert_eq!(
            snapshot
                .mobs
                .iter()
                .find(|m| m.kind == "minecraft:wandering_trader")
                .map(|m| m.despawn_delay),
            Some(crate::world::wandering_trader::TRADER_DESPAWN_DELAY),
            "DespawnDelay persisté"
        );
        assert_eq!(restored.kind, crate::entity::registry::MobKind::WanderingTrader);
        // `tryToSpawnLlamaFor` : chaque lama marchand est en laisse vers le
        // marchand errant (`setLeashedTo(trader, true)`).
        let trader_uid = trader.uid;
        let trader_uuid = trader.java_uuid;
        for llama in app.mobs.iter().filter(|m| m.kind == MobKind::TraderLlama) {
            assert_eq!(
                llama.leash,
                Some(LeashHolder::Mob {
                    uid: trader_uid,
                    uuid: trader_uuid,
                }),
                "lama marchand attaché au marchand"
            );
        }
    }

    /// `TraderLlamaDefendWanderingTraderGoal` + `maybeDespawn` avec support
    /// mobile : le lama en laisse vers le marchand errant (a) cible le dernier
    /// mob qui a blessé le marchand (`getLastHurtByMob`, horodatage suivi) et
    /// (b) recopie `trader.DespawnDelay - 1` chaque tick.
    #[test]
    fn lama_marchand_defend_le_marchand_et_synchronise_son_despawn() {
        use crate::entity::ai::EntityId;
        let mut app = flat_app();
        app.game_rules.set("doMobSpawning", 0);
        app.mob_spawning_purged = true;
        app.mobs.clear();
        let base = app.player.expect("joueur").position;
        let mut rng = 0x0BAD_F00Du32;
        let mut trader = Mob::new(
            MobKind::WanderingTrader,
            Vector3::new(base.x + 1.0, base.y, base.z),
            &mut rng,
        );
        let mut llama = Mob::new(
            MobKind::TraderLlama,
            Vector3::new(base.x + 2.0, base.y, base.z),
            &mut rng,
        );
        let zombie = Mob::new(
            MobKind::Zombie,
            Vector3::new(base.x - 2.0, base.y, base.z),
            &mut rng,
        );
        let zombie_id = EntityId::mob(zombie.uid);
        trader.ai.last_hurt_by_mob = Some(zombie_id);
        trader.ai.last_hurt_by_mob_timestamp = 7;
        trader.despawn_delay = 1234;
        llama.despawn_delay = 47_999;
        llama.set_leashed_to(LeashHolder::Mob {
            uid: trader.uid,
            uuid: Some([4, 3, 2, 1]),
        });
        app.mobs = vec![trader, llama, zombie];
        app.update_mobs();
        let llama = app
            .mobs
            .iter()
            .find(|m| m.kind == MobKind::TraderLlama)
            .expect("lama marchand");
        assert_eq!(
            llama.ai.target,
            Some(zombie_id),
            "le lama cible l'agresseur du marchand errant"
        );
        assert_eq!(
            llama.despawn_delay, 1233,
            "DespawnDelay = trader.DespawnDelay - 1"
        );
        // Le même horodatage ne redéclenche pas le but ; un nouvel
        // agresseur (horodatage suivant) est bien pris pour cible.
        let Some(goal) = llama
            .ai
            .target_selector
            .get_available_goals()
            .iter()
            .find_map(|g| match &g.get_goal().kind {
                crate::entity::ai::targeting::TargetGoalKind::DefendWanderingTrader => {
                    Some(g.get_goal())
                }
                _ => None,
            })
        else {
            panic!("but TraderLlamaDefendWanderingTrader enregistré");
        };
        assert_eq!(
            goal.state.timestamp, 7,
            "timestamp du dernier blessé du marchand"
        );
    }

    /// Import Java : `ItemEntity.Owner` (UUID de la cible de fusion/ramassage)
    /// est relu dans `ItemEntity.target` puis réécrit à l'export ; `Thrower`
    /// reste distinct.
    #[test]
    fn import_java_item_owner_cible_dans_target() {
        use mc_anvil::nbt::Tag;
        let mut app = flat_app();
        app.items.clear();
        let owner_uuid = [1, 2, 3, 4];
        let raw = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:item".into())),
            (
                "Pos".to_string(),
                Tag::List {
                    elem_type: 6,
                    items: vec![Tag::Double(8.5), Tag::Double(70.0), Tag::Double(8.5)],
                },
            ),
            ("UUID".to_string(), Tag::IntArray(vec![9, 8, 7, 6])),
            ("Owner".to_string(), Tag::IntArray(owner_uuid.to_vec())),
            (
                "Item".to_string(),
                Tag::Compound(vec![
                    ("id".to_string(), Tag::String("minecraft:stone".into())),
                    ("Count".to_string(), Tag::Byte(2)),
                ]),
            ),
        ]);
        let entity = crate::world::java::parse_entity(&raw).expect("JavaEntity item");
        app.spawn_java_entities(&[entity]);
        assert_eq!(app.items.len(), 1);
        assert_eq!(app.items[0].target, Some(owner_uuid));
        let (edits, _) = app.java_entity_edits();
        let tag = edits
            .iter()
            .find(|e| e.uuid == app.items[0].java_uuid.unwrap())
            .expect("édition item");
        assert_eq!(
            tag.nbt.get("Owner"),
            Some(&Tag::IntArray(owner_uuid.to_vec()))
        );
    }

    /// Ramasseurs hors piglin (`Allay.pickUpItem`, `Panda.pickUpItem`,
    /// `Fox.pickUpItem`, `Dolphin.pickUpItem`, `InventoryCarrier.pickUpItem`
    /// villageois, `Raider.pickUpItem`) : un item jeté par le joueur déclenche
    /// `thrown_item_picked_up_by_entity` via `advancement_mob_picked_up_thrown_item`
    /// (`LivingEntity.onItemPickup`), un drop naturel non.
    #[test]
    fn ramasseurs_emettent_thrown_item_picked_up_by_entity() {
        use crate::inventory::ItemStack;
        let mut app = combat_app();
        let _ = App::take_test_mob_pickup_triggers();

        fn item_at(app: &mut App, name: &str, pos: Vector3<f32>) -> u16 {
            let id = crate::minecraft_data::item_id_u16(name).expect("item");
            let block = crate::minecraft_data::id_by_name(name).unwrap_or(id);
            let mut rng = app.rng;
            let mut ent =
                crate::entity::ItemEntity::spawn_item(id, block, 1, 0, 0, 0, &mut rng);
            app.rng = rng;
            ent.position = pos;
            ent.prev_position = pos;
            ent.velocity = Vector3::new(0.0, 0.0, 0.0);
            ent.pickup_delay = 0;
            ent.owner = Some(crate::entity::ItemOwner::Player);
            app.items.push(ent);
            id
        }

        let p = Vector3::new(8.5, 100.0, 8.5);

        // Allay (main porte déjà le même cookie : `allay_wants_to_pickup`).
        let cookie = crate::minecraft_data::item_id_u16("cookie").unwrap();
        let mut allay = Mob::new(MobKind::Allay, p, &mut app.rng);
        allay.equipment.main_hand.stack = ItemStack::new_item(cookie, 1);
        app.mobs.push(allay);
        item_at(&mut app, "cookie", p);
        app.allay_pickup_items();
        let trig = App::take_test_mob_pickup_triggers();
        assert_eq!(trig.len(), 1, "Allay → événement de ramassage");
        assert_eq!(trig[0].0, 0);
        assert!(trig[0].1.contains("cookie"), "item : {}", trig[0].1);
        app.mobs.clear();
        app.items.clear();

        // Panda (bambou ou gâteau).
        app.mobs.push(Mob::new(MobKind::Panda, p, &mut app.rng));
        item_at(&mut app, "bamboo", p);
        app.panda_pickup_items();
        let trig = App::take_test_mob_pickup_triggers();
        assert_eq!(trig.len(), 1, "Panda → événement de ramassage");
        assert_eq!(trig[0].0, 0);
        app.mobs.clear();
        app.items.clear();

        // Renard (main vide).
        app.mobs.push(Mob::new(MobKind::Fox, p, &mut app.rng));
        item_at(&mut app, "stone", p);
        app.fox_pickup_items();
        let trig = App::take_test_mob_pickup_triggers();
        assert_eq!(trig.len(), 1, "Renard → événement de ramassage");
        assert_eq!(trig[0].0, 0);
        app.mobs.clear();
        app.items.clear();

        // Dauphin (`dolphin_pickup_items` renvoie l'événement à l'app).
        let mut dolphin = Mob::new(MobKind::Dolphin, p, &mut app.rng);
        dolphin.can_pick_up_loot = true;
        app.mobs.push(dolphin);
        let stone = item_at(&mut app, "stone", p);
        let events = App::dolphin_pickup_items(&mut app.mobs, &mut app.items, true);
        assert_eq!(events.len(), 1, "Dauphin → événement de ramassage");
        assert_eq!(events[0].0, 0);
        assert_eq!(events[0].1.id, stone);
        app.mobs.clear();
        app.items.clear();

        // Drop naturel : aucun déclenchement (testé sur Allay).
        let mut allay = Mob::new(MobKind::Allay, p, &mut app.rng);
        allay.equipment.main_hand.stack = ItemStack::new_item(cookie, 1);
        app.mobs.push(allay);
        item_at(&mut app, "cookie", p);
        app.items.last_mut().unwrap().owner = None;
        app.allay_pickup_items();
        assert!(
            App::take_test_mob_pickup_triggers().is_empty(),
            "drop naturel sans onItemPickup"
        );
    }

    /// Import Java : un `Leash.UUID` de lama marchand vers le marchand errant
    /// (même UUID Java) est résolu en `LeashHolder::Mob` (uid du mob importé),
    /// et l'export réécrit `Leash.UUID` depuis ce support.
    #[test]
    fn import_java_laisse_lama_vers_marchand_errant() {
        use mc_anvil::nbt::Tag;
        let mut app = flat_app();
        app.mobs.clear();
        let trader_uuid = [0x1111_1111, 0x2222_2222, 0x3333_3333, 0x4444_4444];
        let trader_raw = Tag::Compound(vec![]);
        let leash_uuid = Tag::Compound(vec![(
            "UUID".to_string(),
            Tag::IntArray(trader_uuid.to_vec()),
        )]);
        let llama_raw = Tag::Compound(vec![("Leash".to_string(), leash_uuid)]);
        let entities = vec![
            crate::world::java::JavaEntity {
                id: "minecraft:wandering_trader".into(),
                pos: cgmath::Point3::new(9.5, 70.0, 8.5),
                health: Some(20.0),
                item: None,
                item_meta: None,
                uuid: Some(trader_uuid),
                raw: trader_raw,
            },
            crate::world::java::JavaEntity {
                id: "minecraft:trader_llama".into(),
                pos: cgmath::Point3::new(10.5, 70.0, 8.5),
                health: Some(15.0),
                item: None,
                item_meta: None,
                uuid: Some([9, 9, 9, 9]),
                raw: llama_raw,
            },
        ];
        app.spawn_java_entities(&entities);
        let trader_uid = app
            .mobs
            .iter()
            .find(|m| m.kind == MobKind::WanderingTrader)
            .expect("marchand importé")
            .uid;
        let llama = app
            .mobs
            .iter()
            .find(|m| m.kind == MobKind::TraderLlama)
            .expect("lama importé");
        assert_eq!(
            llama.leash,
            Some(LeashHolder::Mob {
                uid: trader_uid,
                uuid: Some(trader_uuid),
            }),
            "Leash.UUID résolu vers le mob marchand"
        );
        let mut nbt = Tag::Compound(vec![]);
        llama.write_leash_nbt(&mut nbt);
        // Le NBT Java ne porte que `Leash.UUID` (UUID du marchand errant) ;
        // `read_nbt` le relit génériquement comme UUID de support.
        assert_eq!(
            crate::entity::leash::read_nbt(nbt.get("Leash").expect("Leash exporté")),
            Some(LeashHolder::Player {
                uuid: Some(trader_uuid)
            }),
            "Leash.UUID Java réécrit avec l'UUID du support"
        );
    }

    /// `TraderLlama.doPlayerRide` : un lama marchand encore en laisse vers le
    /// marchand errant ne se monte pas (l'interaction est consommée sans
    /// placer le joueur sur le lama).
    #[test]
    fn lama_marchand_en_laisse_ne_se_monte_pas() {
        let mut app = flat_app();
        app.game_rules.set("doMobSpawning", 0);
        app.mob_spawning_purged = true;
        app.mobs.clear();
        let base = app.player.expect("joueur").position;
        let mut rng = 0x5151u32;
        let mut trader = Mob::new(
            MobKind::WanderingTrader,
            Vector3::new(base.x + 3.0, base.y, base.z),
            &mut rng,
        );
        trader.persistence_required = true;
        let trader_uid = trader.uid;
        let mut llama = Mob::new(
            MobKind::TraderLlama,
            Vector3::new(base.x + 1.0, base.y, base.z),
            &mut rng,
        );
        llama.set_leashed_to(LeashHolder::Mob {
            uid: trader_uid,
            uuid: None,
        });
        app.mobs = vec![trader, llama];
        assert!(
            app.try_interact_nearest_mob(),
            "l'interaction de monte est consommée"
        );
        assert!(
            app.player.expect("joueur").riding.is_none(),
            "TraderLlama.doPlayerRide ne monte pas si la laisse est au marchand"
        );
        // Une fois la laisse lâchée, la monte redevient possible.
        app.mobs[1].drop_leash(false);
        assert!(app.try_interact_nearest_mob());
        assert_eq!(
            app.player.expect("joueur").riding,
            Some(VehicleRef::Horse(1)),
            "lama libre monté"
        );
    }

    /// `PatrolSpawner` câblé dans `tick_custom_spawners` : en jour ≥ 5 et
    /// difficulté normale, une patrouille de pillards naît ; le chef porte la
    /// bannière funeste et une cible de patrouille, tous `patrolling = true`.
    #[test]
    fn patrouille_pillards_spawner_custom_avec_chef() {
        let mut app = flat_app();
        app.game_rules.set("doMobSpawning", 1);
        app.game_rules.set("doPatrolSpawning", 1);
        app.world_time = 5 * 24000 + 6000;
        app.worlds.difficulty = 2;
        let player = app.player.expect("joueur");
        let mut found = false;
        for seed in 1..200u32 {
            app.mobs.clear();
            app.rng = seed;
            app.worlds.patrol_spawner.next_tick = 1;
            app.tick_custom_spawners(&player);
            let patrols: Vec<&Mob> = app
                .mobs
                .iter()
                .filter(|m| m.kind == MobKind::Pillager)
                .collect();
            if !patrols.is_empty() {
                assert!(patrols.iter().all(|m| m.patrolling));
                let leaders: Vec<&&Mob> =
                    patrols.iter().filter(|m| m.patrol_leader).collect();
                assert_eq!(leaders.len(), 1, "un seul chef par patrouille");
                assert!(
                    leaders[0].equipment.head.stack.count > 0
                        && leaders[0].equipment.head.meta.is_some(),
                    "bannière funeste en tête"
                );
                assert!(leaders[0].patrol_target.is_some());
                assert!(patrols
                    .iter()
                    .filter(|m| !m.patrol_leader)
                    .all(|m| m.patrol_target.is_none()));
                found = true;
                break;
            }
        }
        assert!(found, "une patrouille doit apparaître pour une graine");
    }

    /// `LongDistancePatrolGoal` câblé dans `update_mobs` : un chef de
    /// patrouille sans cible recopie son point de patrouille à ses compagnons
    /// (`PatrollingMonster.setPatrolTarget`, qui remet `patrolling = true`).
    #[test]
    fn longue_patrouille_chef_recopie_la_cible_aux_compagnons() {
        let mut app = flat_app();
        app.game_rules.set("doMobSpawning", 0);
        let player = app.player.expect("joueur");
        let base_y = player.position.y;
        let mut rng = 0x51A7_0F0Du32;
        let mut leader = Mob::new(
            MobKind::Pillager,
            Vector3::new(player.position.x, base_y, player.position.z),
            &mut rng,
        );
        let follower_pos = Vector3::new(player.position.x + 2.0, base_y, player.position.z);
        let mut follower = Mob::new(MobKind::Pillager, follower_pos, &mut rng);
        let target = [40, base_y as i32, 40];
        leader.set_patrol_leader(true);
        leader.set_patrol_target(target);
        assert!(!follower.patrolling && follower.patrol_target.is_none());
        app.mobs.push(leader);
        app.mobs.push(follower);
        // Quelques ticks : sélection du but par GoalSelector puis application
        // de la cible en fin de boucle (`take_pending_patrol_target`).
        for _ in 0..4 {
            app.update_mobs();
            if app.mobs[1].patrol_target == Some(target) {
                break;
            }
        }
        let got = app.mobs[1]
            .patrol_target
            .expect("le compagnon reçoit le point calculé par le chef");
        // Le chef vise `BlockPos.containing(vec33)` (rotation 90° × 0,4 puis
        // 10 blocs plus loin, hauteur MOTION_BLOCKING_NO_LEAVES), pas la cible
        // brute `[40, y, 40]`.
        assert_ne!(got, target);
        assert_eq!(got[1], base_y as i32);
        assert!(app.mobs[1].patrolling);
    }

    /// `VillageSiege` câblé dans `tick_custom_spawners` : un siège en cours
    /// (nuit, village autour du joueur) fait apparaître des zombies à la
    /// surface, validés `finalizeSpawn` (casque/équipement éventuel).
    #[test]
    fn siege_village_spawner_custom_zombies() {
        let mut app = flat_app();
        app.game_rules.set("doMobSpawning", 1);
        app.game_rules.set("doInsomnia", 0);
        app.game_rules.set("doPatrolSpawning", 0);
        let player = app.player.expect("joueur");
        let h = player.position.y.floor() as i32 - 1;
        {
            let mut world = app.world.lock().expect("monde");
            world.pois = crate::world::poi::PoiManager::new();
            for px in (-40..=56).step_by(16) {
                for pz in (-40..=56).step_by(16) {
                    let pos = crate::world::gen::feature::Pos::new(px, h + 1, pz);
                    let _ = world.pois.add_default(pos, crate::world::poi::PoiType::Meeting);
                    let _ = world.pois.reserve(pos);
                }
            }
        }
        // Hors minuit exact : l'état forcé n'est pas retiré par le tirage 1/10.
        app.world_time = 18_001;
        app.worlds.phantom_spawner.next_tick = 100_000;
        app.worlds.patrol_spawner.next_tick = 100_000;
        app.worlds.cat_spawner.next_tick = 100_000;
        app.worlds.village_siege =
            crate::world::custom_spawners::VillageSiege::new();
        app.worlds.village_siege.state =
            crate::world::custom_spawners::VillageSiegeState::Tonight;
        app.worlds.village_siege.has_setup_siege = true;
        app.worlds.village_siege.zombies_to_spawn = 10;
        app.worlds.village_siege.next_spawn_time = 0;
        let px = player.position.x.floor() as i32;
        let pz = player.position.z.floor() as i32;
        app.worlds.village_siege.spawn_x = px;
        app.worlds.village_siege.spawn_y = h + 1;
        app.worlds.village_siege.spawn_z = pz;
        for _ in 0..40 {
            app.tick_custom_spawners(&player);
            if app.mobs.iter().any(|m| m.kind == MobKind::Zombie) {
                break;
            }
        }
        let zombie = app
            .mobs
            .iter()
            .find(|m| m.kind == MobKind::Zombie)
            .expect("un zombie de siège doit apparaître");
        assert_eq!(zombie.position.y.floor() as i32, h + 1);
        assert!(app.worlds.village_siege.zombies_to_spawn < 10);
    }

    /// Les spawners personnalisés sont coupés par `doMobSpawning = false`
    /// (`ServerChunkCache.tickChunks` ne ticke pas `customSpawners`) : la
    /// minuterie n'est pas décrémentée et aucune entité n'apparaît.
    #[test]
    fn spawners_custom_coupes_par_domobspawning() {
        let mut app = flat_app();
        app.game_rules.set("doMobSpawning", 0);
        let player = app.player.expect("joueur");
        app.worlds.phantom_spawner.next_tick = 1;
        app.worlds.patrol_spawner.next_tick = 1;
        app.worlds.cat_spawner.next_tick = 1;
        app.tick_custom_spawners(&player);
        assert_eq!(app.worlds.phantom_spawner.next_tick, 1);
        assert_eq!(app.worlds.patrol_spawner.next_tick, 1);
        assert_eq!(app.worlds.cat_spawner.next_tick, 1);
        assert!(app.mobs.is_empty());
    }

    /// `WanderingTrader.aiStep` → `maybeDespawn` : le délai décroît hors
    /// commerce puis retire le marchand à 0 ; en commerce il est gelé.
    #[test]
    fn marchand_errant_disparait_apres_despawn_delay_hors_commerce() {
        let mut app = flat_app();
        let mut rng = 3u32;
        let pos = cgmath::Vector3::new(8.5, app.player.unwrap().position.y, 8.5);
        let mut trader = crate::entity::villager::spawn_villager_kind(
            MobKind::WanderingTrader,
            Profession::None,
            Some("plains"),
            pos,
            &mut rng,
        );
        trader.despawn_delay = 2;
        let player = app.player.expect("joueur");
        {
            let mut world = app.world.lock().unwrap();
            // En commerce : le compteur reste à 2.
            trader.villager.as_mut().unwrap().trading = true;
            trader.tick_ctx(&mut world, Some(&player), false, 2);
            assert_eq!(trader.despawn_delay, 2);
            assert!(!trader.discarded);
            // Hors commerce : 2 → 1 → 0 et `discard()`.
            trader.villager.as_mut().unwrap().trading = false;
            trader.tick_ctx(&mut world, Some(&player), false, 2);
            assert_eq!(trader.despawn_delay, 1);
            assert!(!trader.discarded);
            trader.tick_ctx(&mut world, Some(&player), false, 2);
            assert_eq!(trader.despawn_delay, 0);
            assert!(trader.discarded, "désépawnsé à 0");
        }
    }

    /// `SkeletonTrapGoal` : un cheval-squelette piégé à ≤ 10 blocs du joueur
    /// déclenche un éclair `visualOnly` et l'embuscade de 4 squelettes montés
    /// (le cheval piégé + 3 chevaux-squelettes invoqués), puis
    /// `SkeletonHorse.aiStep` retire le piège après 18 000 ticks.
    #[test]
    fn piege_squelette_declenche_embuscade_et_expire() {
        let mut app = flat_app();
        app.game_rules.set("doMobSpawning", 0);
        let p = app.player.unwrap().position;
        let mut rng = 0x1234u32;
        let mut horse = Mob::new(
            MobKind::SkeletonHorse,
            Vector3::new(p.x + 2.0, p.y, p.z),
            &mut rng,
        );
        horse.skeleton_trap = true;
        horse.set_age(0);
        app.mobs.push(horse);
        app.update_mobs();
        assert_eq!(
            app.mobs
                .iter()
                .filter(|m| m.kind == MobKind::SkeletonHorse)
                .count(),
            4,
            "cheval piégé + 3 chevaux-squelettes"
        );
        assert_eq!(
            app.mobs
                .iter()
                .filter(|m| m.kind == MobKind::Skeleton)
                .count(),
            4,
            "4 squelettes cavaliers"
        );
        assert!(!app.mobs[0].skeleton_trap, "piège consommé");
        assert!(app.mobs[0].horse_tamed, "cheval piégé apprivoisé");
        assert_eq!(app.mobs[0].get_age(), 0);
        // Chaque squelette monte un cheval-squelette distinct.
        for (i, m) in app.mobs.iter().enumerate() {
            if m.kind == MobKind::Skeleton {
                let v = m.ai.riding.expect("squelette cavalier");
                assert_eq!(app.mobs[v].kind, MobKind::SkeletonHorse);
                assert_ne!(v, i);
                assert!(m.persistence_required);
                let bow = crate::minecraft_data::item_name_by_id(
                    m.equipment.main_hand.stack.id as u32,
                );
                assert_eq!(bow, Some("bow"), "arc en main");
                let head = crate::minecraft_data::item_name_by_id(
                    m.equipment.head.stack.id as u32,
                );
                assert_eq!(head, Some("iron_helmet"), "casque en fer");
                assert!(
                    m.equipment.main_hand.meta.is_some()
                        || m.equipment.head.meta.is_some(),
                    "équipement enchanté par EnchantmentHelper.enchantItem"
                );
            }
        }
        // Les trois chevaux invoqués sont apprivoisés, persistants et poussés.
        let extra_horses: Vec<_> = app
            .mobs
            .iter()
            .skip(2)
            .filter(|m| m.kind == MobKind::SkeletonHorse)
            .collect();
        assert_eq!(extra_horses.len(), 3);
        for h in extra_horses {
            assert!(h.persistence_required);
            assert!(h.horse_tamed);
            assert!(h.velocity.x != 0.0 || h.velocity.z != 0.0);
        }
        assert_eq!(
            app.worlds
                .lightnings
                .iter()
                .filter(|b| b.visual_only)
                .count(),
            1,
            "éclair visuel du déclenchement"
        );

        // Expiration : `trapTime++ >= 18000` → discard, sans déclencher.
        let mut expired = Mob::new(
            MobKind::SkeletonHorse,
            Vector3::new(p.x + 50.0, p.y, p.z),
            &mut rng,
        );
        expired.skeleton_trap = true;
        expired.skeleton_trap_time = 18_000;
        app.mobs.clear();
        app.mobs.push(expired);
        app.update_mobs();
        assert!(app.mobs.is_empty(), "piège expiré retiré");
    }

    /// Import Java : l'id d'item Anvil (`minecraft:azalea`) est converti en
    /// id Prismarine sans namespace.
    #[test]
    fn spawn_java_item_avec_namespace() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut app = App::new();
        app.audio = None;
        let entities = vec![crate::world::java::JavaEntity {
            id: "minecraft:item".to_string(),
            pos: Point3::new(0.5, 100.0, 0.5),
            health: None,
            item: Some(("minecraft:azalea".to_string(), 2)),
            item_meta: None,
            uuid: None,
            raw: mc_anvil::nbt::Tag::End,
        }];
        app.spawn_java_entities(&entities);
        assert_eq!(app.items.len(), 1);
        let expected = crate::minecraft_data::item_id_by_name("azalea").unwrap() as u16;
        assert_eq!(app.items[0].item_id, expected);
        assert_eq!(app.items[0].count, 2);
    }

    /// Import Java : un cadre d'objet NBT (UUID + `Item`) est instancié dans
    /// `WorldsUi::decorations` et son NBT brut est conservé pour l'export.
    #[test]
    fn spawn_java_item_frame() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::entity::decoration::{Decoration, ItemFrame};
        use crate::world::chunk::Face;
        let uuid = [7, 8, 9, 10];
        let mut frame = ItemFrame::new([2, 70, 3], Face::North, false, Some(uuid));
        frame.set_rotation(4);
        frame.item = ItemStack::new_item(
            crate::minecraft_data::item_id_by_name("diamond").unwrap() as u16,
            1,
        );
        let decoration = Decoration::Frame(frame);
        let raw = crate::world::java_entity::decoration_nbt(None, uuid, &decoration);
        let entities = vec![crate::world::java::JavaEntity {
            id: "minecraft:item_frame".to_string(),
            pos: Point3::new(2.5, 70.5, 3.5),
            health: None,
            item: None,
            item_meta: None,
            uuid: Some(uuid),
            raw,
        }];
        let mut app = App::new();
        app.audio = None;
        app.spawn_java_entities(&entities);
        assert_eq!(app.worlds.decorations.len(), 1);
        let Decoration::Frame(frame) = &app.worlds.decorations[0] else {
            panic!("cadre attendu");
        };
        assert_eq!(frame.tile, [2, 70, 3]);
        assert_eq!(frame.direction, Face::North);
        assert_eq!(frame.rotation, 4);
        assert!(app.java_entity_raw.contains_key(&uuid));
    }

    /// Attaque au clic gauche (P5b) : le mob droit devant prend 1 dégât + du
    /// recul ; un mob hors de portée n'est pas touché.
    #[test]
    fn attaque_touche_le_mob_devant_et_respecte_la_portee() {
        let mut app = flat_app();
        let player = app.player.expect("joueur");
        let eye = player.eye_position();
        let dir = player.camera.forward_vector();
        let front = Vector3::new(eye.x + dir.x * 2.0, player.position.y, eye.z + dir.z * 2.0);
        app.mobs
            .push(Mob::new(MobKind::Zombie, front, &mut app.rng));
        let before = app.mobs[0].health;
        assert!(app.attack_mob(), "mob à 2 blocs : touché");
        assert!(app.mobs[0].health < before, "dégâts appliqués");
        assert!(
            app.mobs[0].velocity.x.abs() + app.mobs[0].velocity.z.abs() > 0.0,
            "recul horizontal appliqué"
        );

        // Un mob à 10 blocs (hors portée survie) n'est pas touché.
        app.mobs.clear();
        let far = Vector3::new(
            eye.x + dir.x * 10.0,
            player.position.y,
            eye.z + dir.z * 10.0,
        );
        app.mobs.push(Mob::new(MobKind::Cow, far, &mut app.rng));
        assert!(!app.attack_mob(), "hors portée (10 blocs) : rien");
    }

    /// **`doMobSpawning` éteinte (défaut)** : aucun nouveau spawn naturel,
    /// mais les mobs existants (sauvegardés, invoqués…) restent.
    #[test]
    fn do_mob_spawning_false_bloque_le_spawn_sans_purger() {
        let mut app = flat_app();
        app.game_rules.set("doMobSpawning", 0); // règle éteinte (défaut projet)
        app.mob_spawn_cooldown = 1; // un cycle de spawn dès le prochain tick
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 5u32;
        app.mobs.push(Mob::new(
            MobKind::Cow,
            Vector3::new(p.x + 2.0, p.y, p.z),
            &mut rng,
        ));
        for _ in 0..60 {
            app.update_mobs();
        }
        assert_eq!(
            app.mobs.len(),
            1,
            "le mob existant survit, aucun spawn naturel"
        );

        // `/summon` règle éteinte : le mob est conservé.
        app.mobs.push(Mob::new(
            MobKind::Cow,
            Vector3::new(p.x + 2.0, p.y, p.z),
            &mut rng,
        ));
        for _ in 0..60 {
            app.update_mobs();
        }
        assert_eq!(app.mobs.len(), 2, "un mob invoqué règle éteinte reste");
    }

    /// **`doMobSpawning` rallumée** : le cycle de spawn repart ; repassée à
    /// false, les mobs existants restent (Vanilla ne les retire pas).
    #[test]
    fn do_mob_spawning_reactive_sans_purge_au_changement() {
        let mut app = flat_app();
        app.worlds.difficulty = 2; // Normal : monstres autorisés par la lumière
        app.game_rules.set("doMobSpawning", 0);
        app.sync_mob_spawning_rule();
        app.mob_spawn_cooldown = 1;
        app.rng = 0xDEAD_BEEFu32;
        for _ in 0..40 {
            app.update_mobs();
        }
        assert!(app.mobs.is_empty(), "règle éteinte : aucun spawn");

        // `/gamerule doMobSpawning true` → spawn à nouveau.
        app.game_rules.set("doMobSpawning", 1);
        app.sync_mob_spawning_rule();
        for _ in 0..40 {
            app.update_mobs();
        }
        let before = app.mobs.len();
        assert!(before > 0, "règle rallumée : les mobs spawnent");

        // `/gamerule doMobSpawning false` → plus de spawn, mobs conservés.
        app.game_rules.set("doMobSpawning", 0);
        app.sync_mob_spawning_rule();
        assert_eq!(app.mobs.len(), before, "mobs conservés au changement");
    }

    /// **Spectateur** : l'IA ignore le joueur (pas de `MeleeAttack`) et aucun
    /// dégât ne remonte, même avec la règle de spawn active.
    #[test]
    fn spectateur_ignore_par_l_ia_et_invulnerable() {
        let mut app = flat_app();
        app.set_game_mode(gamerules::GameMode::Spectator);
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 7u32;
        app.mobs.push(Mob::new(
            MobKind::Zombie,
            Vector3::new(p.x + 0.9, p.y, p.z),
            &mut rng,
        ));
        app.mob_spawn_cooldown = i32::MAX;
        let mut total = 0.0f32;
        for _ in 0..60 {
            if let Some(d) = app.update_mobs() {
                total += d;
            }
        }
        assert_eq!(total, 0.0, "le spectateur ne prend aucun dégât");
        assert_ne!(
            app.mobs[0].ai.active,
            Some(Goal::MeleeAttack),
            "l'IA ignore le spectateur (pas de cible)"
        );
    }

    /// **Créatif** : le monstre poursuit toujours mais ses coups ne blessent
    /// pas le joueur (`is_invulnerable`, mission « aucun dégât »).
    #[test]
    fn creatif_ne_prend_pas_de_degats_des_mobs() {
        let mut app = flat_app();
        app.set_game_mode(gamerules::GameMode::Creative);
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 9u32;
        app.mobs.push(Mob::new(
            MobKind::Zombie,
            Vector3::new(p.x + 0.9, p.y, p.z),
            &mut rng,
        ));
        app.mob_spawn_cooldown = i32::MAX;
        let mut total = 0.0f32;
        for _ in 0..60 {
            if let Some(d) = app.update_mobs() {
                total += d;
            }
        }
        assert_eq!(total, 0.0, "créatif : aucun dégât");
        assert_eq!(
            app.mobs[0].ai.active,
            Some(Goal::MeleeAttack),
            "le zombie poursuit quand même un joueur créatif"
        );
    }

    /// Collision joueur↔mob : le joueur en mouvement est repoussé hors de
    /// l'AABB (pas de traversée) ; un joueur immobile n'est pas dérivé, c'est
    /// le mob qui est repoussé.
    #[test]
    fn collision_joueur_mob_repousse_le_mobile() {
        let mut app = flat_app();
        let mut rng = 3u32;
        // 1) Joueur en mouvement : il est repoussé hors du mob.
        app.player.as_mut().unwrap().velocity = Vector3::new(0.2, 0.0, 0.0);
        let p0 = app.player.as_ref().unwrap().position;
        app.mobs.push(Mob::new(
            MobKind::Cow,
            Vector3::new(p0.x, p0.y, p0.z),
            &mut rng,
        ));
        app.push_player_out_of_mobs();
        let player = app.player.as_ref().unwrap();
        assert!(
            !player.aabb().intersects(&app.mobs[0].aabb()),
            "plus d'intersection"
        );
        let moved = (player.position.x - p0.x).abs() + (player.position.z - p0.z).abs();
        assert!(moved > 0.3, "le joueur doit être décalé : {moved}");

        // Direction du rejet : joueur à gauche du mob (x - 0.45), il doit être
        // poussé vers la gauche (−X), pas aspiré à travers le mob (+X).
        let mut app2 = flat_app();
        {
            let p = app2.player.as_mut().unwrap();
            p.position.x = 0.0;
            p.position.z = 0.0;
            p.prev_position = p.position;
            p.velocity = Vector3::new(0.2, 0.0, 0.0);
        }
        let mut rng2 = 7u32;
        let mut cow = Mob::new(MobKind::Cow, Vector3::new(0.45, 0.0, 0.0), &mut rng2);
        cow.position.y = app2.player.as_ref().unwrap().position.y;
        app2.mobs.push(cow);
        app2.push_player_out_of_mobs();
        let px2 = app2.player.as_ref().unwrap().position.x;
        assert!(px2 < -0.1, "le joueur doit être repoussé vers −X, reçu x={px2}");
        assert!(
            !app2.player.as_ref().unwrap().aabb().intersects(&app2.mobs[0].aabb()),
            "plus d'intersection après rejet"
        );

        // 2) Joueur immobile : c'est le mob qui est repoussé (aucune dérive).
        app.player.as_mut().unwrap().velocity = Vector3::new(0.0, 0.0, 0.0);
        let px = app.player.as_ref().unwrap().position;
        app.mobs[0].position = Vector3::new(px.x, px.y, px.z);
        app.push_player_out_of_mobs();
        let player = app.player.as_ref().unwrap();
        assert_eq!(player.position, px, "le joueur immobile ne bouge pas");
        assert!(!player.aabb().intersects(&app.mobs[0].aabb()));
        let mob_moved =
            (app.mobs[0].position.x - px.x).abs() + (app.mobs[0].position.z - px.z).abs();
        assert!(mob_moved > 0.3, "le mob doit être repoussé : {mob_moved}");
    }

    /// `update_mobs` : physique + IA + cycle de spawn tournent sans panique et
    /// les mobs proches restent dans le monde.
    #[test]
    fn update_mobs_tick_et_spawn() {
        let mut app = flat_app();
        app.worlds.difficulty = 2; // Normal : monstres autorisés par la lumière
        // Horloge de spawn à 1 tick : un cycle au prochain tick.
        app.mob_spawn_cooldown = 1;
        app.rng = 0xDEAD_BEEFu32;
        for _ in 0..40 {
            app.update_mobs();
        }
        // Le cycle de spawn a tourné (jour → créatures autour du joueur).
        assert!(!app.mobs.is_empty(), "des mobs doivent apparaître");
        for m in &app.mobs {
            assert!(m.position.y.is_finite() && m.position.y >= 0.0);
        }
    }

    /// **Chunk déchargé** : un mob laissé derrière le joueur ne doit plus être
    /// tické (Vanilla `EntityTickList` : seuls les chunks chargés avancent
    /// leurs entités). Sans ce test, la gravité le faisait tomber à travers le
    /// vide (`get_block` = air hors chunk) jusqu'à disparaître sous le monde.
    #[test]
    fn mob_hors_chunk_charge_ne_tombe_pas() {
        let mut app = flat_app();
        let mut rng = 3u32;
        let start = Vector3::new(400.5, 70.0, 400.5); // chunk (25, 25) non chargé
        // UUID Java : le mob est persistant (`Mob::check_despawn` ne le retire pas),
        // comme les entités importées/villageois de la sauvegarde du joueur.
        let mut mob = Mob::new(MobKind::Zombie, start, &mut rng);
        mob.java_uuid = Some([1, 2, 3, 4]);
        mob.prev_position = mob.position;
        app.mobs.push(mob);
        for _ in 0..40 {
            app.update_mobs();
        }
        let mob = app
            .mobs
            .iter()
            .find(|m| m.kind == MobKind::Zombie && (m.position.x - start.x).abs() < 1e-3)
            .expect("le mob persistant lointain est conservé");
        assert!(
            (mob.position.y - start.y).abs() < 1e-4,
            "mob hors chunk tické : y = {} (chute)",
            mob.position.y
        );
        assert_eq!(mob.age_ticks, 0, "aucun tick d'âge hors chunk chargé");
    }

    /// **Dégâts joueur (P5b)** : un zombie au contact fait remonter sa somme de
    /// dégâts par `update_mobs` (à appliquer via `entity::PlayerHealth`).
    #[test]
    fn update_mobs_retourne_les_degats_du_zombie() {
        let mut app = flat_app();
        let mut rng = 7u32;
        let p = app.player.as_ref().unwrap().position;
        app.mobs.push(Mob::new(
            MobKind::Zombie,
            Vector3::new(p.x + 0.9, p.y, p.z),
            &mut rng,
        ));
        let mut total = 0.0f32;
        for _ in 0..60 {
            if let Some(d) = app.update_mobs() {
                total += d;
            }
        }
        assert!(total >= 2.0, "le zombie doit infliger des dégâts : {total}");
    }

    /// **Épines du joueur** : un zombie qui frappe au corps à corps encaisse la
    /// riposte (`thorns`) et l'armure enchantée du joueur s'use de 2 points.
    #[test]
    fn update_mobs_epines_du_joueur_blessent_le_zombie_attaquant() {
        let _ = crate::minecraft_data::init();
        let mut app = flat_app();
        app.audio = None;
        app.world_time = 18000; // nuit : pas de brûlure solaire du zombie
        let chest =
            crate::minecraft_data::item_id_by_name("diamond_chestplate").unwrap() as u16;
        let slot = crate::inventory::Inventory::armor_slot(2);
        app.inventory.slots[slot] = crate::inventory::ItemStack::new_item(chest, 1);
        let mut meta = crate::minecraft_data::ItemMeta::new();
        assert!(meta.add("thorns", 3));
        app.inventory.set_meta(slot, Some(meta));
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 7u32;
        let zombie = Mob::new(
            MobKind::Zombie,
            Vector3::new(p.x + 0.9, p.y, p.z),
            &mut rng,
        );
        let health_before = zombie.health;
        app.mobs.push(zombie);
        let mut retaliated = false;
        for _ in 0..400 {
            app.update_mobs();
            if app.mobs[0].health < health_before {
                retaliated = true;
                break;
            }
        }
        assert!(retaliated, "les Épines doivent blesser le zombie attaquant");
        assert_eq!(
            app.inventory.slots[slot].damage, 2,
            "hurtAndBreak(2) sur le plastron enchanté"
        );
    }

    /// `DolphinSwimWithPlayerGoal` → `App` ajoute `DOLPHINS_GRACE` (100 ticks)
    /// aux effets du joueur quand un dauphin nage avec lui.
    #[test]
    fn app_dauphin_accorde_dolphins_grace() {
        let mut app = flat_app();
        app.mob_spawn_cooldown = i32::MAX;
        let h = app.player.as_ref().unwrap().position.y;
        let dpos = Vector3::new(12.5, h, 8.5);
        {
            let mut world = app.world.lock().unwrap();
            for dx in 0..3 {
                for dy in 0..2 {
                    world.set_block_world(
                        dpos.x.floor() as i32 + dx,
                        h as i32 + dy,
                        8,
                        crate::world::chunk::BLOCK_WATER,
                    );
                }
            }
        }
        let mut rng = 99u32;
        let mut dolphin = Mob::new(MobKind::Dolphin, dpos, &mut rng);
        dolphin.persistence_required = true;
        app.mobs.push(dolphin);
        {
            let p = app.player.as_mut().unwrap();
            p.swimming = true;
            p.position = cgmath::Point3::new(10.5, h, 8.5);
            p.prev_position = p.position;
        }
        app.worlds.effects.clear();
        app.update_mobs();
        let grace = app
            .worlds
            .effects
            .get(crate::entity::effect::DOLPHINS_GRACE_EFFECT)
            .expect("Dolphins Grace ajoutée par le dauphin");
        assert_eq!(grace.duration, crate::entity::mob::DOLPHIN_GRACE_DURATION);
    }

    /// `Dolphin.pickUpItem` + `PlayWithItemsGoal` : un item à portée de
    /// ramassage (`(1, 0, 1)`) est pris en main principale (pile entière,
    /// butin garanti) puis relâché au même tick par le but 8 avec
    /// `pickupDelay = 40` et une impulsion de lancer.
    #[test]
    fn app_dauphin_ramasse_puis_relache_item() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut app = flat_app();
        app.mob_spawn_cooldown = i32::MAX;
        let py = app.player.as_ref().unwrap().position.y;
        let bx = 14;
        let bz = 12;
        {
            let mut world = app.world.lock().unwrap();
            for dx in 0..2 {
                for dz in 0..2 {
                    for dy in 0..2 {
                        world.set_block_world(
                            bx + dx,
                            py as i32 + dy,
                            bz + dz,
                            crate::world::chunk::BLOCK_WATER,
                        );
                    }
                }
            }
        }
        let cod = crate::minecraft_data::item_id_u16("cod").expect("cod");
        let mut rng = 5u32;
        let mut item = crate::entity::ItemEntity::spawn_item(
            cod,
            crate::app::gameplay::item_render_block("cod"),
            2,
            bx,
            py as i32,
            bz,
            &mut rng,
        );
        item.pickup_delay = 0;
        item.touching_water = true;
        app.items.push(item);
        let mut dolphin =
            Mob::new(MobKind::Dolphin, Vector3::new(14.5, py, 12.5), &mut rng);
        dolphin.persistence_required = true;
        app.mobs.push(dolphin);
        app.update_mobs();

        assert_eq!(app.items.len(), 1, "pile relâchée au sol");
        let dropped = &app.items[0];
        assert_eq!(dropped.item_id, cod);
        assert_eq!(dropped.count, 2);
        assert_eq!(dropped.pickup_delay, 40, "setPickUpDelay(40)");
        assert!(dropped.velocity.magnitude2() > 0.0, "impulsion de lancer");
        assert!(app.mobs[0].equipment.main_hand.is_empty());
        let st = app.mobs[0].dolphin.as_ref().unwrap();
        assert!(st.play_active);
        assert_eq!(st.play_item, None, "l'item pris n'est plus au sol");
    }

    /// `Dolphin.FollowBoatGoal` : le joueur conduit un bateau avec une entrée
    /// non nulle et un bateau est à ≤ 5 blocs → objectif actif ; entrée
    /// relâchée → objectif arrêté.
    #[test]
    fn app_dauphin_suit_le_bateau_du_joueur() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut app = flat_app();
        app.mob_spawn_cooldown = i32::MAX;
        let p0 = app.player.as_ref().unwrap().position;
        app.worlds.boats.push(crate::world::vehicle::Boat::new(
            crate::world::vehicle::BoatKind::Oak,
            Vector3::new(p0.x + 2.0, p0.y, p0.z),
        ));
        assert!(app.worlds.boats[0].add_passenger(0));
        let mut rng = 7u32;
        let mut dolphin =
            Mob::new(MobKind::Dolphin, Vector3::new(p0.x + 3.5, p0.y, p0.z), &mut rng);
        dolphin.persistence_required = true;
        app.mobs.push(dolphin);
        {
            let p = app.player.as_mut().unwrap();
            p.riding = Some(VehicleRef::Boat(0));
            p.last_input.forward = true;
        }
        app.update_mobs();
        let st = app.mobs[0].dolphin.as_ref().unwrap();
        assert!(st.follow_boat_active, "bateau à ≤ 5 blocs + entrée");
        assert!(st.boat_context.is_some());

        app.player.as_mut().unwrap().last_input.forward = false;
        app.update_mobs();
        assert!(
            !app.mobs[0].dolphin.as_ref().unwrap().follow_boat_active,
            "entrée relâchée : FollowBoatGoal s'arrête"
        );
    }

    /// **Butin (P5b)** : un mob tué laisse ses drops dès la mort, puis son
    /// cadavre reste 20 ticks (`deathTime`) avant retrait — sans second drop.
    #[test]
    fn mort_du_mob_laisse_le_butin() {
        let mut app = flat_app();
        let mut rng = 11u32;
        let p = app.player.as_ref().unwrap().position;
        let mut cow = Mob::new(MobKind::Cow, Vector3::new(p.x + 6.0, p.y, p.z), &mut rng);
        assert!(cow.hurt(100.0));
        app.mobs.push(cow);
        app.mob_spawn_cooldown = i32::MAX; // pas de spawn parasite
        app.update_mobs();
        // Le butin tombe dès le premier tick mort (`LivingEntity.die`).
        let drop_count = app.items.len();
        assert!(drop_count > 0, "le butin doit apparaître");
        for it in &app.items {
            assert!(it.count >= 1 && it.block_id != 0);
        }
        // Le cadavre reste pour l'animation de mort : 1 tick écoulé.
        assert_eq!(app.mobs.len(), 1, "le cadavre reste 20 ticks");
        assert_eq!(app.mobs[0].death_time, 1);
        // 18 ticks de plus : encore présent à 19.
        for _ in 0..18 {
            app.update_mobs();
        }
        assert_eq!(app.mobs[0].death_time, 19);
        assert_eq!(app.mobs.len(), 1, "retrait seulement à deathTime == 20");
        // 20ᵉ tick : retrait, sans dupliquer le butin.
        app.update_mobs();
        assert!(app.mobs.is_empty(), "le mob mort est retiré à 20 ticks");
        assert_eq!(app.items.len(), drop_count, "un seul drop par mort");
    }

    /// Catalyseur sculk : `LivingEntity.die` émet `ENTITY_DIE` ; un
    /// catalyseur à moins de 8 blocs consomme l'XP de la vache (curseur) et
    /// fait bloomer son bloc.
    #[test]
    fn mort_du_mob_declenche_le_catalyseur_sculk() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut app = flat_app();
        let p = app.player.as_ref().unwrap().position;
        let cow_pos = Vector3::new(p.x + 6.0, p.y, p.z);
        let catalyst_pos = (
            cow_pos.x.floor() as i32,
            cow_pos.y.floor() as i32 + 2,
            cow_pos.z.floor() as i32,
        );
        {
            let mut world = app.world.lock().unwrap();
            assert!(crate::world::block_entity::sculk_catalyst::install(
                &mut world,
                catalyst_pos
            ));
        }
        let mut rng = 13u32;
        let mut cow = Mob::new(MobKind::Cow, cow_pos, &mut rng);
        assert!(cow.hurt(100.0));
        app.mobs.push(cow);
        app.mob_spawn_cooldown = i32::MAX;
        app.update_mobs();
        {
            let mut world = app.world.lock().unwrap();
            let state = world.get_state_world(
                catalyst_pos.0,
                catalyst_pos.1,
                catalyst_pos.2,
            );
            assert!(
                crate::world::block_entity::sculk_catalyst::is_bloom(state),
                "bloom=true après la mort du mob"
            );
            let st = crate::world::block_entity::sculk_catalyst::state_at(
                &world,
                catalyst_pos,
            )
            .expect("état du catalyseur");
            let charge: i32 = st.spreader.cursors.iter().map(|c| c.charge).sum();
            assert!(charge > 0, "XP du mob convertie en charge de propagation");
            let effects = world.take_sculk_catalyst_effects();
            assert!(effects
                .iter()
                .any(|e| e.sound == crate::world::block_entity::sculk_catalyst::SOUND_BLOOM));
            crate::world::block_entity::sculk_catalyst::forget(&mut world, catalyst_pos);
        }
    }

    /// Advancement « It Spreads » (`kill_mob_near_sculk_catalyst`) : la mort
    /// d'un mob tué par le joueur près d'un catalyseur qui fleurit déclenche
    /// l'advancement ; sans crédit joueur ou sans catalyseur, rien.
    #[test]
    fn mort_pres_d_un_catalyseur_declenche_it_spreads() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut app = flat_app();
        let p = app.player.as_ref().unwrap().position;
        let cow_pos = Vector3::new(p.x + 6.0, p.y, p.z);
        let catalyst_pos = (
            cow_pos.x.floor() as i32,
            cow_pos.y.floor() as i32 + 2,
            cow_pos.z.floor() as i32,
        );
        {
            let mut world = app.world.lock().unwrap();
            assert!(crate::world::block_entity::sculk_catalyst::install(
                &mut world,
                catalyst_pos
            ));
        }
        let mut rng = 17u32;
        let mut cow = Mob::new(MobKind::Cow, cow_pos, &mut rng);
        assert!(cow.hurt(100.0));
        cow.hurt_by_player = true;
        app.mobs.push(cow);
        app.mob_spawn_cooldown = i32::MAX;
        app.update_mobs();
        assert!(
            app.advancement_done("adventure/kill_mob_near_sculk_catalyst"),
            "advancement It Spreads déclenché"
        );
        {
            let mut world = app.world.lock().unwrap();
            crate::world::block_entity::sculk_catalyst::forget(&mut world, catalyst_pos);
        }

        // Sans crédit joueur (`lastHurtByMob` non joueur) : pas d'advancement.
        let mut app = flat_app();
        let p = app.player.as_ref().unwrap().position;
        let cow_pos = Vector3::new(p.x + 6.0, p.y, p.z);
        let catalyst_pos = (
            cow_pos.x.floor() as i32,
            cow_pos.y.floor() as i32 + 2,
            cow_pos.z.floor() as i32,
        );
        {
            let mut world = app.world.lock().unwrap();
            assert!(crate::world::block_entity::sculk_catalyst::install(
                &mut world,
                catalyst_pos
            ));
        }
        let mut cow = Mob::new(MobKind::Cow, cow_pos, &mut rng);
        assert!(cow.hurt(100.0));
        cow.hurt_by_player = false;
        app.mobs.push(cow);
        app.mob_spawn_cooldown = i32::MAX;
        app.update_mobs();
        assert!(
            !app.advancement_done("adventure/kill_mob_near_sculk_catalyst"),
            "sans joueur à l'origine de la mort, pas d'advancement"
        );
        {
            let mut world = app.world.lock().unwrap();
            crate::world::block_entity::sculk_catalyst::forget(&mut world, catalyst_pos);
        }
    }

    /// Looting (`LivingEntity.dropAllDeathLoot`) : l'épée tenue en main avec
    /// Looting III augmente le butin des vaches tuées par le joueur ; sans
    /// crédit de mise à mort au joueur, le butin reste dans les bornes de base.
    #[test]
    fn butin_looting_du_joueur_et_credit_de_mort() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let equip_looting_sword = |app: &mut App| {
            let sword = crate::minecraft_data::item_id_by_name("diamond_sword").unwrap() as u16;
            app.inventory.select_slot(0);
            app.inventory.slots[0] = ItemStack::new_item(sword, 1);
            let mut meta = crate::minecraft_data::ItemMeta::new();
            assert!(meta.add("looting", 3));
            app.inventory.set_meta(0, Some(meta));
        };
        let leather = drops::item_id("leather").unwrap();
        let beef = drops::item_id("beef").unwrap();

        // 48 vaches tuées par le joueur avec Looting III : les quantités
        // dépassent forcément les bornes sans Looting (cuir ≤ 2, bœuf ≤ 3).
        let mut app = flat_app();
        equip_looting_sword(&mut app);
        app.mob_spawn_cooldown = i32::MAX;
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 0x0A11_0C47u32;
        for i in 0..48 {
            let mut cow = Mob::new(
                MobKind::Cow,
                Vector3::new(p.x + 5.0 + (i % 8) as f32 * 0.4, p.y, p.z + (i / 8) as f32 * 0.4),
                &mut rng,
            );
            assert!(cow.hurt_from_player(100.0));
            app.mobs.push(cow);
        }
        app.update_mobs();
        let (mut max_leather, mut max_beef) = (0u32, 0u32);
        for it in &app.items {
            if it.item_id == leather {
                assert!(it.count <= 5, "cuir {} avec Looting III", it.count);
                max_leather = max_leather.max(it.count);
            } else if it.item_id == beef {
                assert!(it.count <= 6, "bœuf {} avec Looting III", it.count);
                max_beef = max_beef.max(it.count);
            }
        }
        assert!(
            max_leather >= 3 || max_beef >= 4,
            "Looting III doit dépasser les bornes : cuir {max_leather}, bœuf {max_beef}"
        );

        // Mêmes vaches tuées hors crédit joueur (`hurt` direct, pas
        // `hurt_from_player`) : le Looting tenu ne s'applique pas.
        let mut app = flat_app();
        equip_looting_sword(&mut app);
        app.mob_spawn_cooldown = i32::MAX;
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 0x0B22_0D58u32;
        for i in 0..64 {
            let mut cow = Mob::new(
                MobKind::Cow,
                Vector3::new(p.x + 5.0 + (i % 8) as f32 * 0.4, p.y, p.z + (i / 8) as f32 * 0.4),
                &mut rng,
            );
            assert!(cow.hurt(100.0));
            assert!(!cow.hurt_by_player);
            app.mobs.push(cow);
        }
        app.update_mobs();
        assert!(!app.items.is_empty());
        for it in &app.items {
            if it.item_id == leather {
                assert!(it.count <= 2, "sans crédit joueur : cuir {}", it.count);
            } else if it.item_id == beef {
                assert!(it.count <= 3, "sans crédit joueur : bœuf {}", it.count);
            }
        }
    }

    /// **XP au kill** : un zombie adulte crédite 5 XP (`Monster.xpReward`),
    /// deux zombies passent au niveau 1 (7 XP requis) ; un bébé et un mob
    /// désépawné ne donnent rien ; un slime crédite sa `size`.
    #[test]
    fn mort_credite_l_xp_vanilla_et_ignore_bebes_deseapwn() {
        let mut app = flat_app();
        let mut rng = 17u32;
        let p = app.player.as_ref().unwrap().position;
        app.mob_spawn_cooldown = i32::MAX;
        let spawn = |app: &mut App, kind, dx: f32, baby: bool, rng: &mut u32| {
            let pos = Vector3::new(p.x + dx, p.y, p.z);
            let mut mob = if baby {
                Mob::new_baby(kind, pos, rng)
            } else {
                Mob::new(kind, pos, rng)
            };
            assert!(mob.hurt(10_000.0));
            app.mobs.push(mob);
        };
        // XP Vanilla : des orbes tombent au sol ; le joueur les ramasse
        // (`ExperienceOrb.award` + `update_experience_orbs`).
        let orb_total =
            || crate::entity::xp_orb::with_xp_orbs(|l| l.iter().map(|o| o.value).sum::<i32>());
        let mut pickup = |app: &mut App| {
            // Toutes les orbes du tirage sont à la même position (award) :
            // une passe les ramasse toutes.
            let saved = app.player.as_ref().unwrap().position;
            for _ in 0..64 {
                let Some(pos) =
                    crate::entity::xp_orb::with_xp_orbs(|l| l.first().map(|o| o.position))
                else {
                    break;
                };
                app.player.as_mut().unwrap().position = Point3::new(pos.x, pos.y, pos.z);
                // Un tick de joueur entre deux ramassages (décrément de
                // `takeXpDelay` dans `update_physics`).
                app.player.as_mut().unwrap().take_xp_delay = 0;
                app.update_experience_orbs();
            }
            app.player.as_mut().unwrap().position = saved;
        };

        assert_eq!(app.worlds.experience.total, 0);
        spawn(&mut app, MobKind::Zombie, 6.0, false, &mut rng);
        app.update_mobs();
        assert_eq!(orb_total(), 5, "zombie adulte : orbes totalisant 5 XP");
        assert_eq!(app.worlds.experience.total, 0, "XP au ramassage seulement");
        pickup(&mut app);
        assert_eq!(app.worlds.experience.total, 5, "zombie adulte : 5 XP");
        assert_eq!(app.worlds.experience.level, 0, "5 XP < 7 (niveau 1)");

        spawn(&mut app, MobKind::Zombie, 6.0, false, &mut rng);
        app.update_mobs();
        assert_eq!(orb_total(), 5);
        pickup(&mut app);
        assert_eq!(app.worlds.experience.total, 10);
        assert_eq!(app.worlds.experience.level, 1, "10 XP ≥ 7 : niveau 1");

        // Bébé : 0 XP (même un zombie, dont Vanilla multiplie pourtant par 2,5).
        spawn(&mut app, MobKind::Zombie, 6.0, true, &mut rng);
        app.update_mobs();
        assert_eq!(orb_total(), 0, "bébé : aucune orbe");
        assert_eq!(app.worlds.experience.total, 10, "bébé : aucune XP");

        // Désépawn (> 128 blocs, `Mob.checkDespawn`) : un monstre est retiré
        // sans XP ; un animal (`Animal.removeWhenFarAway` false) reste.
        let mut cow = Mob::new(MobKind::Cow, Vector3::new(p.x + 200.0, p.y, p.z), &mut rng);
        cow.health = cow.health.max(1.0);
        app.mobs.push(cow);
        let far_zombie = Mob::new(MobKind::Zombie, Vector3::new(p.x + 200.0, p.y, p.z), &mut rng);
        app.mobs.push(far_zombie);
        app.update_mobs();
        assert!(
            app.mobs
                .iter()
                .all(|m| m.kind != MobKind::Zombie || m.is_dead()),
            "le zombie lointain est désépawné"
        );
        assert!(
            app.mobs.iter().any(|m| m.kind == MobKind::Cow),
            "la vache lointaine reste (Animal.removeWhenFarAway = false)"
        );
        assert_eq!(orb_total(), 0, "désépawn : aucune orbe");
        assert_eq!(app.worlds.experience.total, 10, "désépawn : aucune XP");
        app.mobs.retain(|m| m.kind != MobKind::Cow);

        // Slime : XP = taille (`Slime.setSize`), pas la valeur du registre.
        let mut slime = Mob::new(MobKind::Slime, Vector3::new(p.x + 6.0, p.y, p.z), &mut rng);
        slime.size = 2;
        assert!(slime.hurt(10_000.0));
        app.mobs.push(slime);
        app.update_mobs();
        assert_eq!(orb_total(), 2, "slime taille 2 : orbe de 2 XP");
        pickup(&mut app);
        assert_eq!(app.worlds.experience.total, 12, "slime taille 2 : 2 XP");
    }

    /// **`doMobLoot`** : coupe le butin de table, `dropCustomDeathLoot`
    /// (bannière funeste), l'XP des mobs et le butin/XP du Wither ; Bad Omen
    /// reste appliqué et l'œuf du dragon n'est pas concerné par la règle.
    #[test]
    fn do_mob_loot_conditionne_butin_et_xp() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let orb_count =
            || crate::entity::xp_orb::with_xp_orbs(|l| l.len());
        crate::entity::xp_orb::clear_xp_orbs();
        let mut app = flat_app();
        app.mob_spawn_cooldown = i32::MAX;
        app.game_rules.set("doMobLoot", 0);
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 23u32;

        // Vache : ni butin, ni orbe d'XP.
        let mut cow = Mob::new(MobKind::Cow, Vector3::new(p.x + 6.0, p.y, p.z), &mut rng);
        cow.hurt_by_player = true;
        assert!(cow.hurt(10_000.0));
        app.mobs.push(cow);
        app.update_mobs();
        assert!(app.items.is_empty(), "aucun butin de vache");
        assert_eq!(orb_count(), 0, "aucune orbe d'XP de vache");

        // Chef de patrouille : la bannière ne tombe pas, Bad Omen s'applique.
        let mut patrol = Mob::new(
            MobKind::Pillager,
            Vector3::new(p.x + 7.0, p.y, p.z),
            &mut rng,
        );
        equip_ominous_banner(&mut patrol);
        patrol.hurt_by_player = true;
        patrol.health = 0.0;
        app.mobs.push(patrol);
        app.update_mobs();
        assert!(
            !app.items
                .iter()
                .any(|item| item.meta.as_ref().is_some_and(
                    crate::world::raid::is_ominous_banner_meta
                )),
            "bannière funeste retenue par doMobLoot=false"
        );
        assert!(
            app.worlds.effects.get("minecraft:bad_omen").is_some(),
            "Bad Omen indépendant de doMobLoot"
        );

        // Wither : ni étoile du Nether, ni XP.
        let mut boss_app = combat_app();
        boss_app.game_rules.set("doMobLoot", 0);
        let p = boss_app.player.as_ref().unwrap().position;
        boss_app.mobs.push(Mob::new(
            MobKind::Wither,
            Vector3::new(p.x + 4.0, p.y + 6.0, p.z),
            &mut rng,
        ));
        boss_app.update_mobs();
        let xp_before = boss_app.worlds.experience.total;
        boss_app.mobs[0].health = 0.0;
        boss_app.update_mobs();
        assert!(boss_app.worlds.bosses.is_empty());
        assert_eq!(
            boss_app.worlds.experience.total, xp_before,
            "XP du Wither retirée"
        );
        assert!(
            !boss_app.items.iter().any(|item| {
                crate::minecraft_data::item_name_by_id(item.item_id as u32)
                    == Some("nether_star")
            }),
            "étoile du Nether retirée"
        );

        // Dragon : l'œuf reste indépendant de la règle, l'XP est retirée.
        let mut dragon_app = combat_app();
        dragon_app.game_rules.set("doMobLoot", 0);
        let p = dragon_app.player.as_ref().unwrap().position;
        dragon_app.mobs.push(Mob::new(
            MobKind::EnderDragon,
            Vector3::new(p.x + 6.0, p.y + 10.0, p.z),
            &mut rng,
        ));
        dragon_app.update_mobs();
        let xp_before = dragon_app.worlds.experience.total;
        dragon_app.mobs[0].health = 0.0;
        for _ in 0..(crate::entity::boss::DRAGON_DEATH_TICKS + 5) {
            dragon_app.update_mobs();
        }
        assert_eq!(
            dragon_app.worlds.experience.total, xp_before,
            "XP du dragon retirée"
        );
        assert!(
            dragon_app.items.iter().any(|item| {
                crate::minecraft_data::item_name_by_id(item.item_id as u32)
                    == Some("dragon_egg")
            }),
            "œuf du dragon toujours déposé"
        );

        // Règle réactivée : le butin et l'XP reviennent.
        let p = app.player.as_ref().unwrap().position;
        app.game_rules.set("doMobLoot", 1);
        let mut cow = Mob::new(MobKind::Cow, Vector3::new(p.x + 8.0, p.y, p.z), &mut rng);
        cow.hurt_by_player = true;
        assert!(cow.hurt(10_000.0));
        app.mobs.push(cow);
        app.update_mobs();
        assert!(!app.items.is_empty(), "butin rétabli");
        assert!(orb_count() > 0, "orbe d'XP rétabli");
        crate::entity::xp_orb::clear_xp_orbs();
    }

    /// `GameEvent.ENTITY_INTERACT` : toute interaction consommée sur un mob
    /// (nourrissage ici) est journalisée comme vibration à la position du mob.
    #[test]
    fn clic_droit_nourrir_emet_entity_interact() {
        let mut app = flat_app();
        let mut rng = 15u32;
        let p = app.player.as_ref().unwrap().position;
        app.mobs.push(Mob::new(
            MobKind::Cow,
            Vector3::new(p.x + 2.0, p.y, p.z),
            &mut rng,
        ));
        app.inventory.slots[0] =
            crate::inventory::ItemStack::new(breeding::WHEAT_BLOCK_ID, 3);
        app.world.lock().unwrap().vibration_log.clear();
        assert!(app.try_interact_nearest_mob(), "le blé est consommé");
        let mob_pos = app.mobs[0].position;
        let world = app.world.lock().unwrap();
        assert!(
            world.vibration_log.iter().any(|(_, event, src)| {
                *event == crate::world::game_event::GameEvent::EntityInteract
                    && (src[0] - mob_pos.x as f64).abs() < 1e-4
                    && (src[1] - mob_pos.y as f64).abs() < 1e-4
                    && (src[2] - mob_pos.z as f64).abs() < 1e-4
            }),
            "ENTITY_INTERACT journalisé : {:?}",
            world.vibration_log
        );
    }

    /// `Entity.checkFallDamage` : `HIT_GROUND` est émis à l'atterrissage dès
    /// qu'une chute positive se termine au sol, même sans dégâts (chute < 3).
    #[test]
    fn atterrissage_sans_degat_emet_hit_ground() {
        let mut app = flat_app();
        {
            let p = app.player.as_mut().unwrap();
            p.on_ground = true;
            p.fall_distance = 2.0;
        }
        app.world.lock().unwrap().vibration_log.clear();
        app.update_environment();
        assert!(
            (app.player_health.health - 20.0).abs() < 1e-5,
            "pas de dégât pour 2 blocs"
        );
        let world = app.world.lock().unwrap();
        assert!(
            world
                .vibration_log
                .iter()
                .any(|(_, e, _)| *e == crate::world::game_event::GameEvent::HitGround),
            "HIT_GROUND journalisé : {:?}",
            world.vibration_log
        );
    }

    /// `LivingEntity.updateFallFlying` : `ELYTRA_GLIDE` est émis tous les 10
    /// ticks de vol plané via `App::update_physics`.
    #[test]
    fn vol_elytre_emet_elytra_glide_tous_les_dix_ticks() {
        let mut app = flat_app();
        let start_y = app.player.as_ref().unwrap().position.y + 60.0;
        let elytra = crate::minecraft_data::item_id_by_name("elytra").unwrap() as u16;
        app.inventory.slots[crate::inventory::Inventory::armor_slot(2)] =
            crate::inventory::ItemStack::new_item(elytra, 1);
        {
            let p = app.player.as_mut().unwrap();
            p.position.y = start_y;
            p.prev_position = p.position;
            p.on_ground = false;
            p.fall_flying = true;
            p.elytra_fly_enabled = true;
            p.velocity = Vector3::new(0.3, 0.0, 0.0);
            p.camera.yaw = 0.0;
            p.camera.pitch = 0.0;
        }
        for tick in 1..=10 {
            app.world.lock().unwrap().vibration_log.clear();
            app.update_physics(&[]);
            app.update_environment();
            let world = app.world.lock().unwrap();
            let emitted = world
                .vibration_log
                .iter()
                .any(|(_, e, _)| *e == crate::world::game_event::GameEvent::ElytraGlide);
            assert_eq!(emitted, tick % 10 == 0, "ELYTRA_GLIDE au tick {tick}");
        }
    }

    /// **Nourrissage (P5c)** : clic droit avec du blé en main → love mode du
    /// mob le plus proche.
    #[test]
    fn clic_droit_au_ble_nourrit_le_mob() {
        let mut app = flat_app();
        let mut rng = 13u32;
        let p = app.player.as_ref().unwrap().position;
        app.mobs.push(Mob::new(
            MobKind::Cow,
            Vector3::new(p.x + 2.0, p.y, p.z),
            &mut rng,
        ));
        // Blé en main (bloc `wheat`, slot 0).
        app.inventory.slots[0] = crate::inventory::ItemStack::new(breeding::WHEAT_BLOCK_ID, 3);
        app.input_state.pressed_mouse.insert(MouseButton::Right);
        app.mob_spawn_cooldown = i32::MAX;
        app.update_mobs();
        // Le nourrissage a lieu avant le tick du mob : `in_love` vaut
        // `LOVE_TICKS - 1` après le tick de ce même appel.
        assert_eq!(
            app.mobs[0].in_love,
            breeding::LOVE_TICKS - 1,
            "le mob doit être en love"
        );
        assert_eq!(app.right_click_delay, 4, "délai de clic droit partagé");
        // Sans blé : rien ne se passe.
        app.inventory.slots[0] = crate::inventory::ItemStack::EMPTY;
        app.mobs[0].in_love = 0;
        app.right_click_delay = 0;
        app.update_mobs();
        assert_eq!(app.mobs[0].in_love, 0);
    }

    /// **Recul de mêlée** : un coup de zombie (`Mob::tick` → dégâts) pousse le
    /// joueur via `update_mobs` (`LivingEntity.knockback(0.4)`), dans l'axe
    /// mob → joueur. Vérifie le câblage de `take_pending_knockback`.
    #[test]
    fn coup_de_zombie_applique_le_recul_au_joueur() {
        let mut app = flat_app();
        let mut rng = 21u32;
        let p = app.player.as_ref().unwrap().position;
        app.mobs.push(Mob::new(
            MobKind::Zombie,
            Vector3::new(p.x + 1.0, p.y, p.z),
            &mut rng,
        ));
        app.mob_spawn_cooldown = i32::MAX;
        let mut hurt = false;
        for _ in 0..5 {
            if app.update_mobs().is_some() {
                hurt = true;
                break;
            }
        }
        assert!(hurt, "le zombie doit frapper");
        let v = app.player.as_ref().unwrap().velocity;
        assert!(v.x < -0.2, "le joueur recule vers -X : {v:?}");
    }

    /// Bouclier face au zombie : le coup de mêlée est annulé (aucun PV perdu),
    /// la durabilité baisse et le zombie est repoussé (`blockedByShield`).
    #[test]
    fn bouclier_annule_le_coup_de_zombie() {
        let mut app = flat_app();
        let id = crate::minecraft_data::item_id_by_name("shield").unwrap() as u16;
        app.inventory.select_slot(0);
        app.inventory.slots[0] = crate::inventory::ItemStack::new_item(id, 1);
        assert!(app.try_use_item(), "blocage démarré");
        app.player_health.use_item.as_mut().unwrap().remaining = 72000 - 5;
        let mut rng = 21u32;
        let p = app.player.as_ref().unwrap().position;
        app.mobs.push(Mob::new(
            MobKind::Zombie,
            Vector3::new(p.x + 1.0, p.y, p.z),
            &mut rng,
        ));
        app.mob_spawn_cooldown = i32::MAX;
        let hp = app.player_health.health;
        let mut hit = false;
        for _ in 0..5 {
            if app.update_mobs().is_some() {
                hit = true;
                break;
            }
        }
        assert!(!hit, "dégâts entièrement bloqués");
        assert_eq!(app.player_health.health, hp);
        // `hurtCurrentlyUsedShield` n'use la durabilité que si `damage >= 3`
        // (le zombie inflige 2..3) ; la casse est couverte par le test dédié.
        assert!(app.inventory.slots[0].damage == 0 || app.inventory.slots[0].damage >= 4);
        // `blockedByShield` passe `attacker.x − player.x` à `knockback`, qui
        // **soustrait** la direction : le zombie recule vers −X (formule
        // Vanilla, l.1190-1191).
        let v = app.mobs[0].velocity;
        assert!(v.x < -0.1, "recul Vanilla du zombie vers −X : {v:?}");
    }

    // ── Projectiles (flèches, œufs, boules de neige) ─────────────────────────

    /// **Ramassage** (`AbstractArrow.playerTouch`) : une flèche plantée dans la
    /// boîte joueur gonflée (1.0, 0.5, 1.0) est ramassée — 1 flèche d'inventaire
    /// — et retirée du registre ; une flèche lointaine reste au sol.
    #[test]
    fn fleche_plantee_ramassee_une_fois() {
        let mut app = flat_app();
        projectile::clear_projectiles();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 42u32;
        let mut arrow = projectile::Projectile::arrow_from_player(
            Point3::new(p.x + 1.0, p.y + 1.62, p.z),
            Vector3::new(0.0, -1.0, 0.0),
            1.0,
            false,
            Vector3::new(0.0, 0.0, 0.0),
            true,
            &mut rng,
        );
        // Plantée **dans** le sol (sinon `shouldFall` la fait retomber).
        arrow.position = Vector3::new(p.x + 1.0, p.y - 0.2, p.z);
        arrow.in_ground = true;
        arrow.shake_time = 0;
        projectile::spawn_projectile(arrow);
        // Flèche hors de la boîte de ramassage : reste.
        let mut far = projectile::Projectile::arrow_from_player(
            Point3::new(p.x + 10.0, p.y + 1.62, p.z),
            Vector3::new(0.0, -1.0, 0.0),
            1.0,
            false,
            Vector3::new(0.0, 0.0, 0.0),
            true,
            &mut rng,
        );
        far.position = Vector3::new(p.x + 10.0, p.y - 0.2, p.z);
        far.in_ground = true;
        projectile::spawn_projectile(far);

        app.update_projectiles();
        assert_eq!(projectile::projectile_count(), 1, "une seule ramassée");
        assert_eq!(app.count_arrows(), 1, "1 flèche ajoutée");
        let left = projectile::with_projectiles(|l| l[0].position.x);
        assert!(left > p.x + 9.0, "la flèche lointaine reste au sol");
        projectile::clear_projectiles();
    }

    fn graine_epines_mobs_test(armor: [i32; 4]) -> u32 {
        for candidate in 1..100_000u32 {
            let mut rng = candidate;
            if !crate::entity::enchant_effects::thorns_post_hurt([0, 0], armor, &mut rng)
                .is_empty()
            {
                return candidate;
            }
        }
        panic!("aucune graine ne déclenche Épines");
    }

    /// Boule de feu de mob → joueur équipé d'**Épines** :
    /// `SmallFireball` (impact direct) déclenche la riposte du joueur
    /// (`thorns`) contre le tireur et use son plastron de 2 points.
    #[test]
    fn update_projectiles_boule_de_feu_de_mob_riposte_epines_du_joueur() {
        let mut app = flat_app();
        app.audio = None;
        app.world_time = 18000;
        app.player_health.health = 20.0;
        app.player_health.invulnerable = 0;
        projectile::clear_projectiles();
        let chest =
            crate::minecraft_data::item_id_by_name("diamond_chestplate").unwrap() as u16;
        let slot = crate::inventory::Inventory::armor_slot(2);
        app.inventory.slots[slot] = crate::inventory::ItemStack::new_item(chest, 1);
        let mut meta = crate::minecraft_data::ItemMeta::new();
        assert!(meta.add("thorns", 3));
        app.inventory.set_meta(slot, Some(meta));
        app.rng = graine_epines_mobs_test([0, 0, 3, 0]);
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 41u32;
        let mut blaze = Mob::new(
            MobKind::Blaze,
            Vector3::new(p.x - 4.0, p.y, p.z),
            &mut rng,
        );
        blaze.health = 20.0;
        blaze.ai.anger_ticks = 1000;
        app.mobs.push(blaze);
        let mut fireball = projectile::Projectile::small_fireball_from_mob(
            Vector3::new(p.x - 4.0, p.y + 1.0, p.z),
            1.0,
            0.0,
            0.0,
            &mut rng,
        );
        fireball.owner_index = Some(0);
        fireball.owner_kind = Some(MobKind::Blaze);
        fireball.fireball_power = Vector3::new(0.0, 0.0, 0.0);
        fireball.position = Vector3::new(p.x - 1.1, p.y + 0.8, p.z);
        fireball.velocity = Vector3::new(0.5, 0.0, 0.0);
        projectile::spawn_projectile(fireball);
        for _ in 0..10 {
            app.update_projectiles();
            if projectile::projectile_count() == 0 {
                break;
            }
        }
        assert_eq!(projectile::projectile_count(), 0, "boule de feu retirée");
        assert!(
            app.mobs[0].health < 20.0,
            "le Blaze encaisse les Épines du joueur ({})",
            app.mobs[0].health
        );
        assert_eq!(app.inventory.slots[slot].damage, 2);
        projectile::clear_projectiles();
    }

    /// Flèche du joueur → mob équipé d'**Épines** : `update_projectiles` publie
    /// la riposte et la résout sur `PlayerHealth` (source `thorns`), tandis que
    /// l'armure du mob subit `hurtAndBreak(2)`.
    #[test]
    fn update_projectiles_fleche_du_joueur_riposte_epines_du_mob() {
        let mut app = flat_app();
        app.audio = None;
        app.player_health.health = 20.0;
        app.player_health.invulnerable = 0;
        projectile::clear_projectiles();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 31u32;
        let mut mob = Mob::new(
            MobKind::Zombie,
            Vector3::new(p.x + 3.0, p.y, p.z),
            &mut rng,
        );
        mob.health = 100.0;
        mob.ai.anger_ticks = 1000; // pas de tirage d'anger avant Épines
        let chest =
            crate::minecraft_data::item_id_by_name("diamond_chestplate").unwrap() as u16;
        mob.equipment.chest.stack = crate::inventory::ItemStack::new_item(chest, 1);
        let mut meta = crate::minecraft_data::ItemMeta::new();
        assert!(meta.add("thorns", 3));
        mob.equipment.chest.meta = Some(meta);
        mob.rng = graine_epines_mobs_test([0, 0, 3, 0]);
        app.mobs.push(mob);
        let mut arrow = projectile::Projectile::arrow_from_player(
            Point3::new(p.x + 1.5, p.y + 0.6, p.z),
            Vector3::new(1.0, 0.0, 0.0),
            1.0,
            false,
            Vector3::new(0.0, 0.0, 0.0),
            true,
            &mut rng,
        );
        arrow.velocity = Vector3::new(1.5, 0.0, 0.0);
        arrow.crit = false;
        arrow.base_damage = 2.0;
        projectile::spawn_projectile(arrow);
        for _ in 0..10 {
            app.update_projectiles();
            if projectile::projectile_count() == 0 {
                break;
            }
        }
        assert_eq!(projectile::projectile_count(), 0, "flèche retirée");
        assert!(
            app.player_health.health < 20.0,
            "Épines du mob : le joueur est blessé ({})",
            app.player_health.health
        );
        assert_eq!(
            app.player_health.last_damage_source.cause,
            crate::entity::damage_source::DamageCause::Thorns
        );
        assert_eq!(app.mobs[0].equipment.chest.stack.damage, 2);
        projectile::clear_projectiles();
    }

    /// Flèche de mob → joueur équipé d'**Épines** : le tireur mob encaisse la
    /// riposte et l'armure du joueur s'use de 2 points.
    #[test]
    fn update_projectiles_fleche_de_mob_riposte_epines_du_joueur() {
        let mut app = flat_app();
        app.audio = None;
        app.world_time = 18000;
        projectile::clear_projectiles();
        let chest =
            crate::minecraft_data::item_id_by_name("diamond_chestplate").unwrap() as u16;
        let slot = crate::inventory::Inventory::armor_slot(2);
        app.inventory.slots[slot] = crate::inventory::ItemStack::new_item(chest, 1);
        let mut meta = crate::minecraft_data::ItemMeta::new();
        assert!(meta.add("thorns", 3));
        app.inventory.set_meta(slot, Some(meta));
        app.rng = graine_epines_mobs_test([0, 0, 3, 0]);
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 37u32;
        let mut skeleton = Mob::new(
            MobKind::Skeleton,
            Vector3::new(p.x + 4.0, p.y, p.z),
            &mut rng,
        );
        skeleton.health = 20.0;
        let uid = skeleton.uid;
        app.mobs.push(skeleton);
        let target = crate::physics::PlayerPhysics::new(p);
        let mut arrow = projectile::Projectile::arrow_from_mob(
            &crate::entity::mob::Mob::new(
                MobKind::Skeleton,
                Vector3::new(p.x + 4.0, p.y, p.z),
                &mut rng,
            ),
            &target,
            2,
            &mut rng,
        );
        arrow.owner = projectile::ProjectileOwner::Mob;
        arrow.owner_kind = Some(MobKind::Skeleton);
        arrow.owner_index = Some(0);
        arrow.position = Vector3::new(p.x + 1.0, p.y + 0.6, p.z);
        arrow.velocity = Vector3::new(-1.5, 0.0, 0.0);
        arrow.crit = false;
        arrow.base_damage = 2.0;
        let _ = uid;
        projectile::spawn_projectile(arrow);
        for _ in 0..10 {
            app.update_projectiles();
            if projectile::projectile_count() == 0 {
                break;
            }
        }
        assert_eq!(projectile::projectile_count(), 0, "flèche retirée");
        assert!(
            app.mobs[0].health < 20.0,
            "le squelette tireur encaisse les Épines ({})",
            app.mobs[0].health
        );
        assert_eq!(app.inventory.slots[slot].damage, 2);
        projectile::clear_projectiles();
    }

    /// Ramassage des flèches spéciales : spectrale → `spectral_arrow` ;
    /// trempée → `tipped_arrow` avec son NBT `Potion`.
    #[test]
    fn fleches_speciales_ramassees_avec_type_et_nbt() {
        let mut app = flat_app();
        projectile::clear_projectiles();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 43u32;
        let mut spectral = projectile::Projectile::arrow_from_player(
            Point3::new(p.x + 1.0, p.y + 1.62, p.z),
            Vector3::new(0.0, -1.0, 0.0),
            1.0,
            false,
            Vector3::new(0.0, 0.0, 0.0),
            true,
            &mut rng,
        );
        spectral.apply_arrow_item("spectral_arrow", None);
        spectral.position = Vector3::new(p.x + 1.0, p.y - 0.2, p.z);
        spectral.in_ground = true;
        spectral.shake_time = 0;
        projectile::spawn_projectile(spectral);
        app.update_projectiles();
        let spectral_id =
            crate::minecraft_data::item_id_by_name("spectral_arrow").unwrap() as u16;
        assert!(
            app.inventory
                .slots
                .iter()
                .any(|s| s.id == spectral_id && s.count == 1),
            "flèche spectrale ramassée"
        );
        assert_eq!(projectile::projectile_count(), 0);
        projectile::clear_projectiles();

        let tipped_id = crate::minecraft_data::item_id_by_name("tipped_arrow").unwrap() as u16;
        let mut meta = crate::minecraft_data::ItemMeta::new();
        meta.potion = Some("poison".to_string());
        meta.custom_potion_effects
            .push(crate::minecraft_data::PotionEffectInstance::new(
                24, 80, 0, false, true,
            ));
        meta.custom_potion_color = Some(0x445566);
        let mut tipped = projectile::Projectile::arrow_from_player(
            Point3::new(p.x + 1.0, p.y + 1.62, p.z),
            Vector3::new(0.0, -1.0, 0.0),
            1.0,
            false,
            Vector3::new(0.0, 0.0, 0.0),
            true,
            &mut rng,
        );
        tipped.apply_arrow_item("tipped_arrow", Some(&meta));
        tipped.position = Vector3::new(p.x + 1.0, p.y - 0.2, p.z);
        tipped.in_ground = true;
        tipped.shake_time = 0;
        projectile::spawn_projectile(tipped);
        app.update_projectiles();
        let slot = (0..app.inventory.slots.len())
            .find(|&i| app.inventory.slots[i].id == tipped_id)
            .expect("flèche trempée ramassée");
        assert_eq!(app.inventory.meta(slot), Some(&meta));
        assert_eq!(projectile::projectile_count(), 0);
        projectile::clear_projectiles();
    }

    /// Flèche trempée touchant le joueur via `update_projectiles` : les
    /// effets de base sont réduits `/8` et ajoutés à `worlds.effects`.
    #[test]
    fn fleche_trempee_applique_ses_effets_au_joueur() {
        let mut app = flat_app();
        projectile::clear_projectiles();
        let p = app.player.unwrap();
        let mut rng = 47u32;
        let shooter = Mob::new(
            MobKind::Skeleton,
            Vector3::new(p.position.x - 4.0, p.position.y, p.position.z),
            &mut rng,
        );
        let mut arrow = projectile::Projectile::arrow_from_mob(&shooter, &p, 2, &mut rng);
        arrow.position = Vector3::new(p.position.x - 2.0, p.position.y + 0.6, p.position.z);
        arrow.velocity = Vector3::new(1.6, 0.0, 0.0);
        arrow.apply_tipped_arrow_contents(Some("swiftness"), &[], None);
        projectile::spawn_projectile(arrow);
        app.player_health.health = 20.0;
        for _ in 0..20 {
            app.update_projectiles();
            if app.worlds.effects.get("minecraft:speed").is_some() {
                break;
            }
        }
        let speed = app
            .worlds
            .effects
            .get("minecraft:speed")
            .expect("vitesse appliquée");
        assert_eq!(speed.duration, 450, "3600 / 8");
        assert!(
            app.player_health.health < 20.0,
            "la flèche blessante touche le joueur"
        );
        projectile::clear_projectiles();
    }

    /// Flèche trempée Harming touchant le joueur via `update_projectiles` :
    /// les 4 dégâts de la flèche et les 6 dégâts instantanés de Harming I
    /// s'appliquent (le montant instantané ne doit pas être annulé par
    /// l'i-frame que la flèche vient de poser).
    #[test]
    fn fleche_trempee_harming_blesse_le_joueur() {
        let mut app = flat_app();
        projectile::clear_projectiles();
        let p = app.player.unwrap();
        let mut rng = 53u32;
        let shooter = Mob::new(
            MobKind::Skeleton,
            Vector3::new(p.position.x - 4.0, p.position.y, p.position.z),
            &mut rng,
        );
        let mut arrow = projectile::Projectile::arrow_from_mob(&shooter, &p, 2, &mut rng);
        arrow.position = Vector3::new(p.position.x - 2.0, p.position.y + 0.6, p.position.z);
        arrow.velocity = Vector3::new(1.6, 0.0, 0.0);
        arrow.crit = false;
        arrow.base_damage = 2.0; // ceil(1.6 × 2) = 4 dégâts de flèche
        arrow.apply_tipped_arrow_contents(Some("harming"), &[], None);
        projectile::spawn_projectile(arrow);
        app.player_health.health = 20.0;
        app.player_health.invulnerable = 0;
        for _ in 0..20 {
            app.update_projectiles();
            if projectile::projectile_count() == 0 {
                break;
            }
        }
        assert_eq!(projectile::projectile_count(), 0, "flèche consommée");
        assert!(
            (app.player_health.health - 10.0).abs() < 1e-4,
            "20 − 4 (flèche) − 6 (Harming I) = 10, obtenu {}",
            app.player_health.health
        );
        projectile::clear_projectiles();
    }

    /// Flèche spectrale touchant le joueur via `update_projectiles` : Glowing
    /// 200 ticks est ajouté aux effets du joueur (`worlds.effects`).
    #[test]
    fn fleche_spectrale_applique_glowing_au_joueur() {
        let mut app = flat_app();
        projectile::clear_projectiles();
        let p = app.player.unwrap();
        let mut rng = 59u32;
        let shooter = Mob::new(
            MobKind::Skeleton,
            Vector3::new(p.position.x - 4.0, p.position.y, p.position.z),
            &mut rng,
        );
        let mut arrow = projectile::Projectile::arrow_from_mob(&shooter, &p, 2, &mut rng);
        arrow.position = Vector3::new(p.position.x - 2.0, p.position.y + 0.6, p.position.z);
        arrow.velocity = Vector3::new(1.6, 0.0, 0.0);
        arrow.crit = false;
        arrow.base_damage = 2.0;
        arrow.apply_arrow_item("minecraft:spectral_arrow", None);
        projectile::spawn_projectile(arrow);
        app.player_health.health = 20.0;
        app.player_health.invulnerable = 0;
        for _ in 0..20 {
            app.update_projectiles();
            if projectile::projectile_count() == 0 {
                break;
            }
        }
        assert_eq!(projectile::projectile_count(), 0, "flèche consommée");
        let glowing = app
            .worlds
            .effects
            .get("minecraft:glowing")
            .expect("Glowing appliqué au joueur");
        assert_eq!((glowing.duration, glowing.amplifier), (200, 0));
        assert!(
            (app.player_health.health - 16.0).abs() < 1e-4,
            "20 − 4 (flèche spectrale) = 16, obtenu {}",
            app.player_health.health
        );
        projectile::clear_projectiles();
    }

    /// Bouclier face à une flèche trempée : dégâts annulés, aucun effet de
    /// potion appliqué et la flèche rebondit (`hurt` faux → `bounce`,
    /// AbstractArrow.onHitEntity l. 375-387) au lieu d'être consommée.
    #[test]
    fn fleche_trempee_bloquee_par_bouclier_sans_effet() {
        let mut app = flat_app();
        projectile::clear_projectiles();
        let id = crate::minecraft_data::item_id_by_name("shield").unwrap() as u16;
        app.inventory.select_slot(0);
        app.inventory.slots[0] = crate::inventory::ItemStack::new_item(id, 1);
        assert!(app.try_use_item(), "blocage démarré");
        app.player_health.use_item.as_mut().unwrap().remaining = 72000 - 5;
        let p = app.player.unwrap();
        let mut rng = 61u32;
        let shooter = Mob::new(
            MobKind::Skeleton,
            Vector3::new(p.position.x + 4.0, p.position.y, p.position.z),
            &mut rng,
        );
        let mut arrow = projectile::Projectile::arrow_from_mob(&shooter, &p, 2, &mut rng);
        arrow.position = Vector3::new(p.position.x + 2.0, p.position.y + 0.6, p.position.z);
        arrow.velocity = Vector3::new(-1.6, 0.0, 0.0);
        arrow.crit = false;
        arrow.base_damage = 2.0;
        arrow.apply_tipped_arrow_contents(Some("swiftness"), &[], None);
        projectile::spawn_projectile(arrow);
        app.player_health.health = 20.0;
        app.player_health.invulnerable = 0;
        for _ in 0..2 {
            app.update_projectiles();
        }
        assert_eq!(app.player_health.health, 20.0, "dégâts bloqués");
        assert!(
            app.worlds.effects.get("minecraft:speed").is_none(),
            "aucun effet de flèche trempée à travers le bouclier"
        );
        assert!(
            projectile::projectile_count() == 1,
            "la flèche bloquée rebondit au lieu d'être retirée"
        );
        let vx = projectile::with_projectiles(|l| l[0].velocity.x);
        assert!(vx > 0.0, "rebond ×-0.1 : vélocité inversée ({vx})");
        projectile::clear_projectiles();
    }

    /// Perle de l'Ender : impact → téléportation du lanceur, `fallDistance`
    /// remis à zéro, 5 dégâts de chute, projectile retiré.
    #[test]
    fn perle_de_l_ender_teleporte_et_blesse() {
        let mut app = flat_app();
        projectile::clear_projectiles();
        let p = app.player.unwrap();
        let mut rng = 51u32;
        let mut pearl = projectile::Projectile::thrown(
            projectile::ProjectileKind::EnderPearl,
            Point3::new(p.position.x + 1.0, p.position.y + 1.62, p.position.z),
            Vector3::new(0.0, -1.0, 0.0),
            Vector3::new(0.0, 0.0, 0.0),
            true,
            &mut rng,
        );
        pearl.position = Vector3::new(p.position.x + 1.0, p.position.y + 0.5, p.position.z);
        pearl.velocity = Vector3::new(0.0, -1.0, 0.0);
        projectile::spawn_projectile(pearl);
        app.player_health.health = 20.0;
        for _ in 0..20 {
            app.update_projectiles();
            if projectile::projectile_count() == 0 {
                break;
            }
        }
        assert_eq!(projectile::projectile_count(), 0);
        let pl = app.player.unwrap();
        assert!(
            (pl.position.x - (p.position.x + 1.0)).abs() < 0.6,
            "téléporté près de la perle : {:?}",
            pl.position
        );
        assert_eq!(pl.fall_distance, 0.0, "resetFallDistance");
        assert!(
            (app.player_health.health - 15.0).abs() < 0.01,
            "5 dégâts de chute : {}",
            app.player_health.health
        );
        projectile::clear_projectiles();
    }

    /// Bouteille d'expérience : impact → orbes d'expérience (3..=11 XP),
    /// projectile retiré.
    #[test]
    fn bouteille_d_experience_donne_des_orbes() {
        let mut app = flat_app();
        projectile::clear_projectiles();
        crate::entity::xp_orb::clear_xp_orbs();
        let p = app.player.unwrap();
        let mut rng = 57u32;
        let mut bottle = projectile::Projectile::thrown(
            projectile::ProjectileKind::ExperienceBottle,
            Point3::new(p.position.x + 1.0, p.position.y + 1.62, p.position.z),
            Vector3::new(0.0, -1.0, 0.0),
            Vector3::new(0.0, 0.0, 0.0),
            true,
            &mut rng,
        );
        bottle.position = Vector3::new(p.position.x + 1.0, p.position.y + 0.5, p.position.z);
        bottle.velocity = Vector3::new(0.0, -1.0, 0.0);
        projectile::spawn_projectile(bottle);
        for _ in 0..20 {
            app.update_projectiles();
            if projectile::projectile_count() == 0 {
                break;
            }
        }
        assert_eq!(projectile::projectile_count(), 0);
        let total: i32 =
            crate::entity::xp_orb::with_xp_orbs(|l| l.iter().map(|o| o.value).sum());
        assert!((3..=11).contains(&total), "XP 3..=11 : {total}");
        assert!(
            crate::entity::xp_orb::xp_orb_count() >= 1,
            "au moins une orbe créée"
        );
        crate::entity::xp_orb::clear_xp_orbs();
        projectile::clear_projectiles();
    }

    /// `SmallFireball.onHitBlock` : le projectile du Blaze enflamme la case
    /// d'air devant le bloc touché (si `mobGriefing`) et est retiré.
    #[test]
    fn petite_boule_de_feu_enflamme_le_sol() {
        let mut app = flat_app();
        app.game_rules.set("mobGriefing", 1);
        projectile::clear_projectiles();
        let h = {
            let mut w = app.world.lock().unwrap();
            w.get_height(8.5, 8.5)
        };
        let mut rng = 19u32;
        let mut fireball = projectile::Projectile::small_fireball_from_mob(
            Vector3::new(11.5, h as f32 + 2.0, 8.5),
            0.0,
            -1.0,
            0.0,
            &mut rng,
        );
        fireball.velocity = Vector3::new(0.0, -3.0, 0.0);
        projectile::spawn_projectile(fireball);
        app.update_projectiles();
        assert_eq!(projectile::projectile_count(), 0, "boule de feu retirée");
        let fire = crate::world::block::fire::fire_block();
        let w = app.world.lock().unwrap();
        assert_eq!(
            w.get_block_world(11, h + 1, 8),
            fire,
            "feu posé au-dessus du sol touché"
        );
    }

    /// **Flèche de squelette** : le squelette tire (`update_mobs` → registre),
    /// puis la flèche blesse le joueur (`update_projectiles`, dégâts + recul) —
    /// intégration `app/frame.rs` (projectiles avant les mobs).
    #[test]
    fn fleche_de_squelette_blesse_le_joueur() {
        let mut app = flat_app();
        projectile::clear_projectiles();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 7u32;
        app.mobs.push(Mob::new(
            MobKind::Skeleton,
            Vector3::new(p.x + 8.0, p.y, p.z),
            &mut rng,
        ));
        app.mob_spawn_cooldown = i32::MAX;
        let hp0 = app.player_health.health;
        for _ in 0..200 {
            app.update_projectiles();
            app.update_mobs();
        }
        assert!(
            app.player_health.health < hp0,
            "le joueur doit être touché par une flèche : {} PV",
            app.player_health.health
        );
        assert!(
            app.player_health.arrow_count > 0,
            "une flèche sans percement reste plantée dans le joueur"
        );
        projectile::clear_projectiles();
    }

    /// `Bee.doHurtTarget` : une piqûre d'abeille ajoute un dard planté
    /// (`setStingerCount(+1)`) et le Poison Normal de 10 s sur le joueur.
    #[test]
    fn piqure_d_abeille_ajoute_un_dard_plante_et_empoisonne() {
        let mut app = flat_app();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 11u32;
        let mut bee = Mob::new(
            MobKind::Bee,
            Vector3::new(p.x + 1.0, p.y, p.z),
            &mut rng,
        );
        if let Some(b) = bee.bee.as_mut() {
            b.has_stung = false;
        }
        bee.ai.anger_ticks = 40;
        bee.ai.target = Some(crate::entity::ai::EntityId::PLAYER);
        app.mobs.push(bee);
        app.mob_spawn_cooldown = i32::MAX;
        for _ in 0..10 {
            app.update_mobs();
            if app.player_health.stinger_count > 0 {
                break;
            }
        }
        assert_eq!(app.player_health.stinger_count, 1, "dard d'abeille planté");
        let poison = app
            .worlds
            .effects
            .get("minecraft:poison")
            .expect("Poison appliqué par la piqûre");
        assert_eq!(poison.duration, 200, "10 s en Normal");
    }

    /// **Ponte d'œuf** (`ThrownEgg.onHit`, 1/8) : l'œuf lancé contre le sol
    /// éclot sur une graine qui tire un poussin ; un poussin (`Chicken`,
    /// `setAge(-24000)`) rejoint la liste des mobs.
    #[test]
    fn oeuf_pond_un_poussin() {
        let mut app = flat_app();
        projectile::clear_projectiles();
        // Graine dont le premier tirage `nextInt(8)` vaut 0 (1/8).
        let mut seed = 1u32;
        loop {
            let mut s = seed;
            if projectile::egg_hatch_count(&mut s) > 0 {
                break;
            }
            seed += 1;
        }
        app.rng = seed;
        let p = app.player.as_ref().unwrap().position;
        let egg = projectile::Projectile::thrown(
            ProjectileKind::Egg,
            Point3::new(p.x + 2.0, p.y + 3.0, p.z),
            Vector3::new(0.0, -1.0, 0.0),
            Vector3::new(0.0, 0.0, 0.0),
            true,
            &mut app.rng,
        );
        projectile::spawn_projectile(egg);
        for _ in 0..40 {
            app.update_projectiles();
        }
        assert_eq!(
            projectile::projectile_count(),
            0,
            "l'œuf est retiré à l'impact"
        );
        assert!(
            app.mobs
                .iter()
                .any(|m| m.kind == MobKind::Chicken && m.baby),
            "un poussin doit éclore (1/8)"
        );
        projectile::clear_projectiles();
    }

    /// **Désépawn hors portée** : un projectile à plus de 128 blocs est retiré
    /// (chunks déchargés, `spawn::DESPAWN_DISTANCE`).
    #[test]
    fn projectile_hors_portee_despawn() {
        let mut app = flat_app();
        projectile::clear_projectiles();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 3u32;
        let mut arrow = projectile::Projectile::arrow_from_player(
            Point3::new(p.x + 200.0, p.y + 1.62, p.z),
            Vector3::new(1.0, 0.0, 0.0),
            1.0,
            false,
            Vector3::new(0.0, 0.0, 0.0),
            true,
            &mut rng,
        );
        arrow.position = Vector3::new(p.x + 200.0, p.y + 1.0, p.z);
        projectile::spawn_projectile(arrow);
        app.update_projectiles();
        assert_eq!(projectile::projectile_count(), 0, "désépawné hors portée");
        projectile::clear_projectiles();
    }

    /// **Créatif** : les flèches du joueur créatif ne se ramassent qu'en
    /// créatif (`Pickup.CREATIVE_ONLY`, AbstractArrow.setOwner l. 468-474).
    #[test]
    fn fleche_creative_ramassee_en_creatif_seulement() {
        let mut app = flat_app();
        projectile::clear_projectiles();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 5u32;
        let mut arrow = projectile::Projectile::arrow_from_player(
            Point3::new(p.x + 1.0, p.y + 1.62, p.z),
            Vector3::new(0.0, -1.0, 0.0),
            1.0,
            true, // créatif
            Vector3::new(0.0, 0.0, 0.0),
            true,
            &mut rng,
        );
        arrow.position = Vector3::new(p.x + 1.0, p.y - 0.2, p.z);
        arrow.in_ground = true;
        projectile::spawn_projectile(arrow);
        // Survie : pas de ramassage.
        app.update_projectiles();
        assert_eq!(projectile::projectile_count(), 1, "survie : non ramassée");
        // Créatif : ramassée.
        app.set_game_mode(gamerules::GameMode::Creative);
        app.update_projectiles();
        assert_eq!(projectile::projectile_count(), 0);
        assert_eq!(app.count_arrows(), 1);
        projectile::clear_projectiles();
    }

    /// **Hook villages** : les villageois apparaissent avec leur métier et
    /// réservent lit + établi ; la libération rend les tickets.
    #[test]
    fn village_villagers_reservent_les_poi() {
        use crate::minecraft_data::Profession;
        use crate::world::gen::feature::Pos;
        use crate::world::poi::{PoiManager, PoiType};

        let mut app = flat_app();
        app.mobs.clear();
        let center = Vector3::new(8.5, 66.0, 8.5);
        let mut pois = PoiManager::new();
        let home = Pos::new(10, 66, 8);
        let job = Pos::new(6, 66, 8);
        pois.add_default(home, PoiType::Home).unwrap();
        pois.add_default(job, PoiType::JobSite).unwrap();

        let n = app.spawn_village_villagers(
            center,
            1,
            Some("plains"),
            &[Profession::Librarian],
            &mut pois,
        );
        assert_eq!(n, 1);
        assert_eq!(app.mobs.len(), 1);
        let state = app.mobs[0].villager.as_ref().expect("état villageois");
        assert_eq!(state.profession(), Profession::Librarian);
        assert_eq!(state.home, Some(home));
        assert_eq!(state.job_site, Some(job));
        assert_eq!(pois.get(home).unwrap().free_tickets, 0);
        assert_eq!(pois.get(job).unwrap().free_tickets, 0);

        assert_eq!(app.release_villager_pois(&mut pois), 2);
        assert_eq!(pois.get(home).unwrap().free_tickets, 1);
        assert_eq!(pois.get(job).unwrap().free_tickets, 1);
    }

    /// Les villageois restent dans la liste avec `doMobSpawning=false`
    /// (persistants, aucun retrait des entités existantes).
    #[test]
    fn villageois_persistants_do_mob_spawning_false() {
        use crate::minecraft_data::Profession;

        let mut app = flat_app();
        app.mobs.clear();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 11u32;
        let mut mob = villager::spawn_villager(
            Profession::Farmer,
            Some("plains"),
            Vector3::new(p.x + 2.0, p.y, p.z),
            &mut rng,
        );
        mob.villager.as_mut().unwrap().night = false;
        app.mobs.push(mob);
        app.game_rules.set("doMobSpawning", 0);
        app.mob_spawning_purged = false;
        app.update_mobs();
        assert!(
            app.mobs.iter().any(|m| m.villager.is_some()),
            "le villageois ne doit pas être purgé"
        );
    }

    /// **Villages générés** : le drain des starts en attente crée des
    /// villageois munis de profession/biome/POI, sans doublon au second appel,
    /// et la purge `doMobSpawning=false` les conserve.
    #[test]
    fn villages_generes_creent_villageois_et_poi() {
        use crate::world::gen::structure::manager::VillageStartInfo;

        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let village: VillageStartInfo = crate::world::gen::with_world_gen(42, |gen| {
            let set = *gen
                .structures
                .set_by_short
                .get("villages")
                .expect("set villages");
            let spacing = gen.structures.sets[set].placement.spacing().max(1);
            for i in -8..=8 {
                for j in -8..=8 {
                    let (cx, cz) = gen.structures.sets[set].placement.potential_chunk(
                        gen.structures.seed,
                        i * spacing,
                        j * spacing,
                    );
                    let Some(start) = gen.structure_start_for_set(set, cx, cz) else {
                        continue;
                    };
                    if !gen.structures.structures[start.structure]
                        .short
                        .starts_with("village_")
                    {
                        continue;
                    }
                    if let Some(info) = gen
                        .village_starts_for_chunk(cx, cz)
                        .into_iter()
                        .find(|v| v.start_chunk == (cx, cz))
                    {
                        return info;
                    }
                }
            }
            panic!("aucun village pour la graine 42");
        })
        .expect("données worldgen");

        let mut world = World::with_seed(42);
        let b = village.bounds;
        for cx in b.min_x.div_euclid(16)..=b.max_x.div_euclid(16) {
            for cz in b.min_z.div_euclid(16)..=b.max_z.div_euclid(16) {
                world.get_or_create_chunk(cx, cz);
            }
        }
        world.get_or_create_chunk(village.start_chunk.0, village.start_chunk.1);

        let mut app = App::new();
        app.audio = None;
        app.world = Arc::new(Mutex::new(world));
        app.player = None;

        let created = app.spawn_pending_village_villagers();
        assert!(created >= 1, "au moins un villageois créé");
        assert_eq!(app.mobs.len(), created);
        assert!(
            app.mobs
                .iter()
                .filter_map(|m| m.villager.as_ref())
                .all(|s| s.biome.is_some()),
            "biome renseigné"
        );
        assert!(
            app.mobs
                .iter()
                .filter_map(|m| m.villager.as_ref())
                .any(|s| s.home.is_some() || s.job_site.is_some() || s.meeting.is_some()),
            "au moins un POI réservé"
        );
        {
            let world = app.world.lock().unwrap();
            assert!(!world.pois().is_empty(), "POI du village enregistrés");
        }

        // Deuxième tick : aucun doublon.
        assert_eq!(app.spawn_pending_village_villagers(), 0);
        assert_eq!(app.mobs.len(), created);

        // Persistants malgré `doMobSpawning=false` (purge + pas de joueur).
        // `update_mobs` instancie aussi les entités réelles des templates
        // villageois (`village/*/villagers/*.nbt`, animaux…) : on vérifie la
        // conservation des villageois (heuristiques + templates).
        let villagers_before = app
            .mobs
            .iter()
            .filter(|m| m.villager.is_some())
            .count();
        assert!(villagers_before >= created, "villageois créés ({villagers_before})");
        app.game_rules.set("doMobSpawning", 0);
        app.mob_spawning_purged = false;
        app.update_mobs();
        let villagers_after = app
            .mobs
            .iter()
            .filter(|m| m.villager.is_some())
            .count();
        assert!(
            villagers_after >= villagers_before,
            "villageois persistants ({villagers_after} >= {villagers_before})"
        );
    }

    // ── Intégration boss / raids / véhicules / pêche ──────────────────────

    fn combat_app() -> App {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut app = flat_app();
        app.mob_spawn_cooldown = i32::MAX; // pas de spawn naturel parasite
        app
    }

    #[test]
    fn boss_runtime_tick_from_summoned_dragon_and_wither() {
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 0x1234_5678u32;
        app.mobs.push(Mob::new(
            MobKind::EnderDragon,
            Vector3::new(p.x + 12.0, p.y + 30.0, p.z),
            &mut rng,
        ));
        app.mobs.push(Mob::new(
            MobKind::Wither,
            Vector3::new(p.x - 12.0, p.y + 20.0, p.z),
            &mut rng,
        ));
        app.update_mobs();
        assert_eq!(app.worlds.bosses.len(), 2, "un runtime par boss");
        // Modèle → mob rendu : orientation et état d'invulnérabilité du Wither
        // synchronisés (texture d'invulnérabilité, croissance, armure).
        let wither_idx = app
            .mobs
            .iter()
            .position(|m| m.kind == MobKind::Wither)
            .unwrap();
        let wither_boss = app
            .worlds
            .bosses
            .iter()
            .find_map(|r| match &r.boss {
                Boss::Wither(w) => Some(w.clone()),
                _ => None,
            })
            .unwrap();
        let mob = &app.mobs[wither_idx];
        assert_eq!(mob.boss_invulnerable_ticks, wither_boss.invulnerable_ticks());
        assert!(mob.boss_invulnerable_ticks > 0);
        let expected_yaw = (wither_boss.yaw() - 90.0).rem_euclid(360.0);
        assert!(
            (mob.yaw - expected_yaw).abs() < 1e-4,
            "yaw mob {} vs boss {}",
            mob.yaw,
            expected_yaw
        );
        assert_eq!(mob.boss_head_yaw, wither_boss.head_yaws());
        assert_eq!(mob.boss_head_pitch, wither_boss.head_pitches());
        let bars = app.boss_health_bars();
        assert_eq!(bars.len(), 2);
        assert!(bars.iter().any(|(name, hp, max)| name == "Ender Dragon"
            && (*hp - 200.0).abs() < 1.0
            && (*max - 200.0).abs() < 1.0));
        assert!(bars.iter().any(|(name, hp, max)| name == "Wither"
            && (*hp - 300.0).abs() < 1.0
            && (*max - 300.0).abs() < 1.0));

        // Dégâts sur le mob hôte → modèle synchronisé au tick suivant.
        let idx = app
            .mobs
            .iter()
            .position(|m| m.kind == MobKind::EnderDragon)
            .unwrap();
        app.mobs[idx].health = 150.0;
        app.update_mobs();
        let dragon_hp = app
            .worlds
            .bosses
            .iter()
            .find(|r| matches!(r.boss, Boss::Dragon(_)))
            .map(|r| r.boss.health())
            .unwrap();
        assert!((dragon_hp - 150.0).abs() < 1.0, "PV dragon = {dragon_hp}");
    }

    #[test]
    fn boss_death_credits_xp_and_drops_nether_star() {
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 7u32;
        app.mobs.push(Mob::new(
            MobKind::Wither,
            Vector3::new(p.x + 4.0, p.y + 6.0, p.z),
            &mut rng,
        ));
        app.update_mobs(); // attache le runtime
        assert_eq!(app.worlds.bosses.len(), 1);
        let before = app.worlds.experience.total;
        let items_before = app.items.len();
        // PV du mob hôte à 0 : le wither meurt et émet DropItem/Die au tick.
        app.mobs[0].health = 0.0;
        app.update_mobs();
        assert!(app.worlds.bosses.is_empty(), "runtime retiré après Die");
        assert!(
            app.worlds.experience.total >= before + 50,
            "XP du wither créditée"
        );
        assert!(
            app.items.len() > items_before,
            "Nether Star déposée par BossEvent::DropItem"
        );
        assert!(app
            .items
            .iter()
            .any(
                |item| crate::minecraft_data::item_name_by_id(item.item_id as u32)
                    == Some("nether_star")
            ));
    }

    /// Fin de l'animation de mort du dragon (200 ticks) : un **unique** œuf de
    /// dragon tombe en item hors combat de l'End (dans l'End,
    /// `EndDragonFight.setDragonKilled` le pose en bloc sur le podium).
    #[test]
    fn dragon_death_drops_one_dragon_egg() {
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 13u32;
        app.mobs.push(Mob::new(
            MobKind::EnderDragon,
            Vector3::new(p.x + 6.0, p.y + 10.0, p.z),
            &mut rng,
        ));
        app.update_mobs(); // attache le runtime
        app.mobs[0].health = 0.0;
        for _ in 0..(crate::entity::boss::DRAGON_DEATH_TICKS + 5) {
            app.update_mobs();
        }
        assert!(app.worlds.bosses.is_empty(), "runtime dragon retiré");
        let eggs = app
            .items
            .iter()
            .filter(|item| {
                crate::minecraft_data::item_name_by_id(item.item_id as u32) == Some("dragon_egg")
            })
            .count();
        assert_eq!(eggs, 1, "un seul œuf de dragon");
    }

    fn end_combat_app(seed: u32) -> (App, i32) {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut app = App::new();
        app.audio = None;
        app.mob_spawn_cooldown = i32::MAX;
        app.game_rules.set("doMobSpawning", 0);
        app.mob_spawning_purged = false;
        let mut world = World::with_seed_and_dimension(
            seed,
            crate::world::gen::dimension::Dimension::End,
        );
        world.get_or_create_chunk(0, 0);
        let origin_y = crate::world::gen::with_world_gen_dim(
            seed as i64,
            crate::world::gen::dimension::Dimension::End,
            |generator| generator.end_podium_y(),
        )
        .unwrap_or(64);
        app.world = Arc::new(Mutex::new(world));
        app.player = Some(PlayerPhysics::new(Point3::new(0.5, 100.0, 0.5)));
        (app, origin_y)
    }

    /// Entrée dans l'End : le combat est créé, les dix cristaux des piliers
    /// sont présents et le dragon initial est instancié (`findOrCreateDragon`).
    #[test]
    fn end_fight_initializes_crystals_and_dragon() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut app = App::new();
        app.audio = None;
        app.mob_spawn_cooldown = i32::MAX;
        app.game_rules.set("doMobSpawning", 0);
        app.mob_spawning_purged = false;
        let mut world = World::with_seed_and_dimension(
            41,
            crate::world::gen::dimension::Dimension::End,
        );
        world.get_or_create_chunk(0, 0);
        let origin_y = crate::world::gen::with_world_gen_dim(
            41,
            crate::world::gen::dimension::Dimension::End,
            |generator| generator.end_podium_y(),
        )
        .unwrap_or(64);
        app.world = Arc::new(Mutex::new(world));
        app.player = Some(PlayerPhysics::new(Point3::new(0.5, 100.0, 0.5)));

        app.update_mobs();
        let fight = app
            .worlds
            .end_fight
            .as_ref()
            .expect("combat de l'End créé");
        assert_eq!(fight.crystals.len(), 10, "dix cristaux de piliers");
        assert_eq!(fight.crystals_alive, 10);
        assert!(fight.portal_location.is_some());
        assert_eq!(fight.portal_location.unwrap()[1], origin_y);
        assert!(
            app.mobs.iter().any(|mob| mob.kind == MobKind::EnderDragon),
            "dragon initial créé"
        );
        assert!(
            fight.crystals.iter().all(|c| (0..100_000).contains(&c.time)),
            "time initialisé dans [0, 100000)"
        );
        // Le podium worldgen (actif) est normalisé inactif sur un monde neuf
        // comme `scanState().spawnExitPortal(false)`.
        if let Ok(world) = app.world.lock() {
            let inner = world.get_state_world(1, origin_y, 0);
            assert!(
                crate::world::block::is_air_state(inner),
                "podium inactif sur monde neuf"
            );
        };
    }

    /// `EndDragonFight.findOrCreateDragon` : dragon orphelin `discard()`, et
    /// recréation après `MAX_TICKS_BEFORE_DRAGON_RESPAWN` (1200 ticks) quand
    /// le dragon du combat a disparu sans `setDragonKilled`.
    #[test]
    fn end_fight_discards_orphan_and_recreates_missing_dragon() {
        // Dragon orphelin sans portail actif : `scanState` le discard puis le
        // combat crée le dragon initial.
        let (mut app, _) = end_combat_app(41);
        let mut rng = 5u32;
        let mut orphan = Mob::new(
            MobKind::EnderDragon,
            Vector3::new(0.5, 100.0, 0.5),
            &mut rng,
        );
        orphan.java_uuid = Some([9, 9, 9, 9]);
        app.mobs.push(orphan);
        app.update_mobs();
        assert_eq!(
            app.mobs
                .iter()
                .filter(|m| m.kind == MobKind::EnderDragon && !m.is_dead())
                .count(),
            1,
            "dragon orphelin remplacé par un seul dragon"
        );
        assert!(
            app.mobs.iter().all(|m| m.java_uuid != Some([9, 9, 9, 9])),
            "dragon orphelin discard()"
        );

        // Dragon vivant : `updateDragon` remet `ticksSinceDragonSeen` à 0.
        let (mut app, _) = end_combat_app(41);
        app.update_mobs();
        app.worlds.end_fight.as_mut().unwrap().ticks_since_dragon_seen = 500;
        app.update_mobs();
        assert_eq!(
            app.worlds.end_fight.as_ref().unwrap().ticks_since_dragon_seen,
            0,
            "updateDragon remet ticksSinceDragonSeen à 0"
        );

        // Dragon disparu (retiré sans setDragonKilled) : recréé au seuil 1200.
        let idx = app
            .mobs
            .iter()
            .position(|m| m.kind == MobKind::EnderDragon)
            .unwrap();
        app.mobs.remove(idx);
        app.worlds.bosses.clear();
        let fight = app.worlds.end_fight.as_mut().unwrap();
        assert!(!fight.dragon_killed);
        fight.ticks_since_dragon_seen = crate::entity::boss::DRAGON_RESPAWN_TIMEOUT - 1;
        app.update_mobs();
        assert_eq!(
            app.mobs
                .iter()
                .filter(|m| m.kind == MobKind::EnderDragon && !m.is_dead())
                .count(),
            1,
            "dragon recréé au 1200e tick"
        );
        assert_eq!(
            app.worlds.end_fight.as_ref().unwrap().ticks_since_dragon_seen,
            0
        );
    }

    /// `EndDragonFight.tryRespawn` collecte tous les cristaux par côté par
    /// intersection AABB (testé en pur), et `apply_fight_events` applique
    /// `ClearExitPortal` (motif bedrock/end_portal → end_stone) puis
    /// `SpawnExitPortal(false)` ; `setDragonKilled` place l'œuf sur
    /// `getHeightmapPos(MOTION_BLOCKING)`.
    #[test]
    fn end_fight_clear_exit_portal_and_egg_heightmap() {
        let (mut app, origin_y) = end_combat_app(41);
        app.update_mobs();
        let portal = app
            .worlds
            .end_fight
            .as_ref()
            .unwrap()
            .portal_location
            .unwrap();
        assert_eq!(portal, [0, origin_y, 0]);

        // Active le podium puis vérifie la conversion du motif.
        app.apply_fight_events(vec![FightEvent::SpawnExitPortal { active: true }]);
        {
            let world = app.world.lock().unwrap();
            assert_eq!(
                crate::world::block::block_of_state(world.get_state_world(1, origin_y, 0)),
                crate::world::block::portal::end_portal_block_id(),
                "portail actif"
            );
        }
        app.apply_fight_events(vec![FightEvent::ClearExitPortal { position: portal }]);
        {
            let world = app.world.lock().unwrap();
            let block = |x, y, z| {
                crate::world::block::block_of_state(world.get_state_world(x, y, z))
            };
            let end_stone = crate::minecraft_data::id_by_name("end_stone").unwrap();
            assert_eq!(block(3, origin_y, 0), end_stone, "anneau converti");
            assert_eq!(block(1, origin_y - 1, 0), end_stone, "disque inférieur converti");
            assert_eq!(block(0, origin_y + 1, 0), end_stone, "colonne convertie");
            assert_eq!(
                block(1, origin_y, 0),
                crate::world::block::portal::end_portal_block_id(),
                "disque intérieur hors motif inchangé"
            );
        }

        // Œuf : bloc bloquant ajouté au-dessus du podium → hauteur dynamique.
        let obsidian = crate::minecraft_data::id_by_name("obsidian").unwrap();
        if let Ok(mut world) = app.world.lock() {
            world.set_block_world(0, origin_y + 8, 0, obsidian);
        }
        let events = app.worlds.end_fight.as_mut().unwrap().set_dragon_killed();
        app.apply_fight_events(events);
        let egg_id = crate::minecraft_data::id_by_name("dragon_egg").unwrap();
        let world = app.world.lock().unwrap();
        assert_eq!(
            crate::world::block::block_of_state(
                world.get_state_world(0, origin_y + 9, 0)
            ),
            egg_id,
            "œuf sur getHeightmapPos(MOTION_BLOCKING)"
        );
        drop(world);

        // `try_respawn` émet d'abord ClearExitPortal puis SpawnExitPortal(false).
        let fight = app.worlds.end_fight.as_mut().unwrap();
        let portal = fight.portal_location.unwrap();
        let east = fight.add_placed_crystal(Vector3::new(
            portal[0] as f32 + 2.5,
            portal[1] as f32 + 1.0,
            portal[2] as f32 + 0.5,
        ));
        let _ = east;
        for (dx, dz) in [(0, -2), (0, 2), (-2, 0)] {
            fight.add_placed_crystal(Vector3::new(
                portal[0] as f32 + dx as f32 + 0.5,
                portal[1] as f32 + 1.0,
                portal[2] as f32 + dz as f32 + 0.5,
            ));
        }
        let events = fight.try_respawn();
        assert!(matches!(
            events.first(),
            Some(FightEvent::ClearExitPortal { position }) if *position == portal
        ));
        assert!(matches!(
            events.get(1),
            Some(FightEvent::SpawnExitPortal { active: false })
        ));
    }

    /// `EndCrystal.tick` : feu posé au bloc du cristal si le combat existe et
    /// que le bloc est de l'air (`BaseFireBlock.getState`).
    #[test]
    fn end_crystal_tick_places_fire() {
        let (mut app, _) = end_combat_app(41);
        app.update_mobs();
        let (pos, time_before) = {
            let fight = app.worlds.end_fight.as_ref().unwrap();
            let crystal = &fight.crystals[0];
            (crystal.block_position(), crystal.time)
        };
        let cx = pos[0].div_euclid(16);
        let cz = pos[2].div_euclid(16);
        let bedrock = crate::minecraft_data::id_by_name("bedrock").unwrap();
        {
            let mut world = app.world.lock().unwrap();
            world.get_or_create_chunk(cx, cz);
            world.set_block_world(pos[0], pos[1] - 1, pos[2], bedrock);
            world.set_block_world(pos[0], pos[1], pos[2], 0);
        }
        app.update_mobs();
        {
            let world = app.world.lock().unwrap();
            let block = crate::world::block::block_of_state(
                world.get_state_world(pos[0], pos[1], pos[2]),
            );
            let name = crate::minecraft_data::block_name(block);
            assert!(
                name == "fire" || name == "soul_fire",
                "feu sous le cristal attendu, trouvé {name}"
            );
        }
        assert_eq!(
            app.worlds.end_fight.as_ref().unwrap().crystals[0].time,
            time_before.wrapping_add(1)
        );
    }

    /// `DragonRespawnAnimation` ne doit pas casser : la séquence complète
    /// conserve son total d'XP fractionné (`tickDeath`) à la mort du dragon.
    #[test]
    fn dragon_death_xp_split_over_ticks() {
        let (mut app, _) = end_combat_app(41);
        app.update_mobs();
        let xp_before = app.worlds.experience.total;
        let idx = app
            .mobs
            .iter()
            .position(|m| m.kind == MobKind::EnderDragon)
            .unwrap();
        app.mobs[idx].health = 0.0;
        let mut samples = std::collections::HashMap::new();
        for tick in 1..=crate::entity::boss::DRAGON_DEATH_TICKS {
            app.update_mobs();
            if matches!(tick, 154 | 155 | 199 | 200) {
                samples.insert(tick, app.worlds.experience.total - xp_before);
            }
        }
        assert_eq!(samples[&154], 0, "aucun orbe avant le tick 155");
        assert_eq!(samples[&155], 960, "floor(12000 × 0.08)");
        assert_eq!(samples[&199], 9 * 960, "9 orbes intermédiaires");
        assert_eq!(samples[&200], 12_000, "total 12000 au tick 200");
        assert!(app.worlds.bosses.is_empty(), "runtime dragon retiré");
    }

    /// `WitherBoss.customServerAiStep` : destruction 3×3×4 des blocs non
    /// `wither_immune` autour du Wither, butin sous `doTileDrops`, son 1022.
    #[test]
    fn wither_destroy_blocks_respecte_wither_immune_et_butin() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut app = combat_app();
        let p = app.player.unwrap().position;
        let cx = p.x.floor() as i32;
        let cy = p.y.floor() as i32;
        let cz = p.z.floor() as i32;
        let dirt = crate::minecraft_data::id_by_name("dirt").unwrap();
        let bedrock = crate::minecraft_data::id_by_name("bedrock").unwrap();
        let obsidian = crate::minecraft_data::id_by_name("obsidian").unwrap();
        {
            let mut world = app.world.lock().unwrap();
            // Pierre/dirt dans le volume, bedrock `wither_immune` au centre,
            // obsidienne cassable par le Wither.
            world.set_block_world(cx + 1, cy, cz + 1, dirt);
            world.set_block_world(cx - 1, cy + 1, cz, obsidian);
            world.set_block_world(cx, cy, cz, bedrock);
            // Hors volume : x+2 ne doit pas être touché.
            world.set_block_world(cx + 2, cy, cz, dirt);
        }
        app.items.clear();
        let mut rng = 0x77u32;
        let center = Vector3::new(cx as f32 + 0.5, cy as f32, cz as f32 + 0.5);
        let affected = app.wither_destroy_blocks(center, &mut rng);
        assert!(affected);
        {
            let world = app.world.lock().unwrap();
            assert_eq!(world.get_block_world(cx + 1, cy, cz + 1), 0, "dirt cassé");
            assert_eq!(
                world.get_block_world(cx - 1, cy + 1, cz),
                0,
                "obsidienne non wither_immune : cassée"
            );
            assert_eq!(
                world.get_block_world(cx, cy, cz),
                bedrock,
                "bedrock wither_immune conservé"
            );
            assert_eq!(
                world.get_block_world(cx + 2, cy, cz),
                dirt,
                "hors volume 3×3×4 : conservé"
            );
        }
        assert!(
            app.items.iter().any(|it| it.item_id
                == crate::minecraft_data::item_id_u16("dirt").unwrap()),
            "dirt lâché par `destroyBlock(pos, true, wither)`"
        );

        // `doTileDrops=0` : les blocs sont retirés, aucun butin.
        {
            let mut world = app.world.lock().unwrap();
            world.set_block_world(cx + 1, cy, cz + 1, dirt);
        }
        app.game_rules.set("doTileDrops", 0);
        app.items.clear();
        assert!(app.wither_destroy_blocks(center, &mut rng));
        assert_eq!(
            app.world.lock().unwrap().get_block_world(cx + 1, cy, cz + 1),
            0,
            "bloc retiré même sans butin"
        );
        assert!(app.items.is_empty(), "aucun drop sous doTileDrops=false");
        // Tag `wither_immune` : les blocs Vanilla attendus en font partie.
        assert!(crate::world::gen::tags::is_in_tag(
            "minecraft:wither_immune",
            bedrock
        ));
        assert!(crate::world::gen::tags::is_in_tag(
            "minecraft:wither_immune",
            crate::minecraft_data::id_by_name("command_block").unwrap()
        ));
        assert!(!crate::world::gen::tags::is_in_tag(
            "minecraft:wither_immune",
            obsidian
        ));
    }

    /// Raid : contexte `ObtainRaidLeaderBanner` (bannière au sol dans
    /// `(16, 8, 16)`), ramassage réel par `raider_pickup_banners` (tête
    /// équipée, `patrol_leader`, chance de drop 2,0, item consommé) et
    /// célébration pendant la défaite (raid conservé 600 ticks).
    #[test]
    fn raid_banniere_ramassee_et_celebration_de_defaite() {
        use crate::world::gen::feature::Pos;
        use crate::world::raid::{ominous_banner_meta, RaidStatus};
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        let bx = p.x.floor() as i32;
        let by = p.y.floor() as i32;
        let bz = p.z.floor() as i32;
        let center = Pos::new(bx, by, bz);
        app.start_raid_at(center, 1).expect("raid lancé");
        app.mobs.clear();
        // Joueur spectateur : aucun raider ne prend de cible pendant la
        // célébration (`RaiderCelebration.canUse` exige `getTarget() == null`).
        app.game_mode = crate::gamerules::GameMode::Spectator;

        let mut rng = app.rng;
        let mut mob = Mob::new(MobKind::Vindicator, Vector3::new(p.x, p.y, p.z), &mut rng);
        mob.raid = true;
        mob.raid_active = true;
        app.mobs.push(mob);
        let white_item = crate::minecraft_data::item_id_u16("white_banner").unwrap();
        let white_block = crate::minecraft_data::id_by_name("white_banner").unwrap();
        let mut item = crate::entity::ItemEntity::spawn_item(
            white_item,
            white_block,
            1,
            bx + 3,
            by,
            bz,
            &mut rng,
        );
        item.meta = Some(ominous_banner_meta());
        item.pickup_delay = 0;
        item.owner = Some(crate::entity::ItemOwner::Player);
        item.position = Vector3::new(p.x + 3.0, p.y, p.z);
        item.prev_position = item.position;
        app.items.push(item);
        app.rng = rng;
        let _ = App::take_test_mob_pickup_triggers();

        assign_raid_banner_contexts(&mut app.mobs, &app.items, &app.worlds.raids);
        assert!(
            app.mobs[0].raid_banner_item.is_some(),
            "bannière funeste détectée dans l'AABB (16, 8, 16)"
        );
        assert!(!app.mobs[0].raid_loss);

        // Demande de ramassage (émise par le but) → tête équipée.
        app.mobs[0].pending_pickup_leader_banner = true;
        app.raider_pickup_banners();
        let trig = App::take_test_mob_pickup_triggers();
        assert_eq!(trig.len(), 1, "Raider → événement de ramassage");
        assert_eq!(trig[0].0, 0);
        assert!(app.mobs[0].head_is_ominous_banner());
        assert!(app.mobs[0].patrol_leader && app.mobs[0].patrolling);
        assert_eq!(app.mobs[0].equipment.head.drop_chance, 2.0);
        assert!(app.items.is_empty(), "bannière consommée");

        // Le chef vivant bloque désormais les autres raiders.
        let mut rng = app.rng;
        let mut other = Mob::new(MobKind::Pillager, Vector3::new(p.x, p.y, p.z), &mut rng);
        other.raid = true;
        app.mobs.push(other);
        let mut rng2 = rng;
        let mut item2 = crate::entity::ItemEntity::spawn_item(
            white_item,
            white_block,
            1,
            bx + 1,
            by,
            bz,
            &mut rng2,
        );
        item2.meta = Some(ominous_banner_meta());
        item2.pickup_delay = 0;
        app.items.push(item2);
        app.rng = rng2;
        assign_raid_banner_contexts(&mut app.mobs, &app.items, &app.worlds.raids);
        assert!(app.mobs[1].raid_has_leader);
        assert!(app.mobs[1].raid_banner_item.is_none());

        // Défaite : le raid reste dans le gestionnaire (600 ticks) et les
        // raiders passent en célébration via le sélecteur.
        assert!(app
            .worlds
            .raids
            .raid_at_mut(center)
            .unwrap()
            .finish(RaidStatus::Loss));
        assign_raid_banner_contexts(&mut app.mobs, &app.items, &app.worlds.raids);
        assert!(app.mobs[0].raid_loss);
        for _ in 0..6 {
            app.update_mobs();
        }
        assert!(
            app.mobs.iter().any(|m| m.celebrating),
            "RaiderCelebration actif pendant la défaite"
        );
        // La barre de raid reste visible (nom Défaite) pendant la célébration.
        let bars = app.boss_health_bars();
        assert!(bars.iter().any(|(name, _, _)| name.contains("Defeat") || name.contains("Raid")));
    }

    /// `checkWalls` : `mobGriefing` casse les blocs non `dragon_immune`, les
    /// blocs `dragon_immune` bloquent, `dragon_transparent` est ignoré.
    #[test]
    fn dragon_check_walls_tags_and_griefing() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut world = World::with_seed_and_dimension(
            41,
            crate::world::gen::dimension::Dimension::Overworld,
        );
        world.get_or_create_chunk(0, 0);
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        let obsidian = crate::minecraft_data::id_by_name("obsidian").unwrap();
        let fire = crate::minecraft_data::id_by_name("fire").unwrap();
        let mut rng = 7u32;
        let box_at = |x: f32, y: f32, z: f32| crate::physics::Aabb {
            min: Point3::new(x, y, z),
            max: Point3::new(x + 0.5, y + 0.5, z + 0.5),
        };

        // Pierre + mobGriefing : cassée, `inWall` faux.
        world.set_block_world(2, 100, 2, stone);
        let (flag, flag1, event_pos) =
            dragon_check_walls(&mut world, &box_at(2.0, 100.0, 2.0), true, &mut rng);
        assert!(!flag && flag1);
        assert_eq!(event_pos, Some((2, 100, 2)), "levelEvent(2008) sur le bloc cassé");
        assert_eq!(world.get_block_world(2, 100, 2), 0);

        // Obsidienne (`dragon_immune`) : jamais cassée, bloc bloquant.
        world.set_block_world(3, 100, 2, obsidian);
        let (flag, flag1, event_pos) =
            dragon_check_walls(&mut world, &box_at(3.0, 100.0, 2.0), true, &mut rng);
        assert!(flag && !flag1);
        assert_eq!(event_pos, None);
        assert_eq!(world.get_block_world(3, 100, 2), obsidian);

        // Feu (`dragon_transparent`) : ignoré.
        world.set_block_world(4, 100, 2, fire);
        let (flag, flag1, event_pos) =
            dragon_check_walls(&mut world, &box_at(4.0, 100.0, 2.0), true, &mut rng);
        assert!(!flag && !flag1);
        assert_eq!(event_pos, None);
        assert_eq!(world.get_block_world(4, 100, 2), fire);

        // Pierre sans mobGriefing : conservée, bloc bloquant.
        world.set_block_world(5, 100, 2, stone);
        let (flag, flag1, event_pos) =
            dragon_check_walls(&mut world, &box_at(5.0, 100.0, 2.0), false, &mut rng);
        assert!(flag && !flag1);
        assert_eq!(event_pos, None);
        assert_eq!(world.get_block_world(5, 100, 2), stone);
    }

    /// Mort du dragon → sauvegarde native → rechargement : le combat reste
    /// « tué » (pas de nouveau dragon), et portail/œuf/passerelle sont toujours
    /// dans le monde.
    #[test]
    fn end_fight_persists_killed_state_and_blocks() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut app = App::new();
        app.audio = None;
        app.mob_spawn_cooldown = i32::MAX;
        app.game_rules.set("doMobSpawning", 0);
        app.mob_spawning_purged = false;
        let mut world = World::with_seed_and_dimension(
            41,
            crate::world::gen::dimension::Dimension::End,
        );
        world.get_or_create_chunk(0, 0);
        let origin_y = crate::world::gen::with_world_gen_dim(
            41,
            crate::world::gen::dimension::Dimension::End,
            |generator| generator.end_podium_y(),
        )
        .unwrap_or(64);
        app.world = Arc::new(Mutex::new(world));
        app.player = Some(PlayerPhysics::new(Point3::new(0.5, 100.0, 0.5)));
        app.update_mobs(); // crée le combat + le dragon initial

        // Position de la prochaine passerelle : le chunk doit être chargé pour
        // que le bloc soit écrit.
        let gateway_position = {
            let fight = app.worlds.end_fight.as_ref().unwrap();
            let i = *fight.gateways.last().unwrap() as f64;
            let angle = 2.0
                * (-std::f64::consts::PI + 0.157_079_632_679_489_66 * i);
            [
                (crate::entity::boss::GATEWAY_DISTANCE * angle.cos()).floor() as i32,
                75,
                (crate::entity::boss::GATEWAY_DISTANCE * angle.sin()).floor() as i32,
            ]
        };
        if let Ok(mut world) = app.world.lock() {
            world.get_or_create_chunk(gateway_position[0] >> 4, gateway_position[2] >> 4);
        }

        // Simule la mort (les 200 ticks d'animation ne changent pas les blocs).
        let events = app
            .worlds
            .end_fight
            .as_mut()
            .unwrap()
            .set_dragon_killed();
        app.apply_fight_events(events);
        app.mobs.clear();
        app.worlds.bosses.clear();

        // Sauvegarde → rechargement de l'état dynamique.
        let snapshot = app.native_entities_snapshot();
        assert!(
            snapshot.dragon_fight.is_some(),
            "combat présent dans entities.json de l'End"
        );
        let json = serde_json::to_string(&snapshot).unwrap();
        let reread: crate::saves::SavedEntities = serde_json::from_str(&json).unwrap();
        app.reset_native_dynamic_state();
        app.restore_native_entities(&reread);

        let fight = app.worlds.end_fight.as_ref().expect("combat restauré");
        assert!(fight.dragon_killed, "dragon tué conservé");
        assert!(fight.previously_killed);
        assert_eq!(fight.gateways.len(), crate::entity::boss::GATEWAY_COUNT - 1);
        assert_eq!(fight.portal_location, Some([0, origin_y, 0]));

        // Blocs persistés par le monde (podium actif, œuf, passerelle).
        if let Ok(world) = app.world.lock() {
            // La colonne centrale (0,0) est du bedrock ; le portail occupe le
            // disque intérieur autour d'elle.
            let portal = crate::world::block::block_of_state(
                world.get_state_world(1, origin_y, 0),
            );
            assert_eq!(
                portal,
                crate::world::block::portal::end_portal_block_id(),
                "portail de sortie actif"
            );
            let egg = crate::world::block::block_of_state(world.get_state_world(
                0,
                origin_y + crate::entity::boss::DRAGON_EGG_HEIGHT,
                0,
            ));
            assert_eq!(
                egg,
                crate::minecraft_data::id_by_name("dragon_egg").unwrap_or(0),
                "œuf conservé"
            );
            let gateway = crate::world::block::block_of_state(
                world.get_state_world(gateway_position[0], 75, gateway_position[2]),
            );
            assert_eq!(
                gateway,
                crate::world::block::portal::end_gateway_block_id(),
                "passerelle conservée"
            );
        }

        // Un tick de plus ne recrée pas de dragon (`dragonKilled`).
        app.update_mobs();
        assert!(
            !app.mobs.iter().any(|mob| mob.kind == MobKind::EnderDragon),
            "aucun dragon ne réapparaît après rechargement"
        );
    }

    #[test]
    fn raid_captain_carries_and_drops_ominous_banner() {
        let mut app = combat_app();
        seed_village_at_player(&mut app);
        app.worlds.difficulty = 2; // NORMAL : un raid démarre
        app.worlds.bad_omen = 1;
        app.update_mobs();
        assert_eq!(app.worlds.raids.active_count(), 1, "raid armé");
        assert!(
            !app.mobs.iter().any(|mob| mob.raid),
            "pré-raid de 300 ticks : aucune vague avant le délai"
        );
        for _ in 0..crate::world::raid::PRE_RAID_TICKS {
            app.update_mobs();
            if app.mobs.iter().any(|mob| mob.raid) {
                break;
            }
        }
        let captains: Vec<usize> = app
            .mobs
            .iter()
            .enumerate()
            .filter(|(_, mob)| mob.patrol_leader)
            .map(|(i, _)| i)
            .collect();
        assert_eq!(captains.len(), 1, "un capitaine pour la vague 1");
        let captain = &app.mobs[captains[0]];
        let head = &captain.equipment.head;
        assert_eq!(
            head.item_id(),
            crate::minecraft_data::item_id_u16("white_banner").unwrap()
        );
        let meta = head.meta.as_ref().expect("métadonnées de la bannière");
        assert!(crate::world::raid::is_ominous_banner_meta(meta));
        assert_eq!(head.drop_chance, 2.0);

        // Mort du capitaine : la bannière tombe (drop chance 2.0 ⇒ toujours).
        app.mobs[captains[0]].health = 0.0;
        app.update_mobs();
        let dropped = app
            .items
            .iter()
            .find(|item| {
                item.meta
                    .as_ref()
                    .is_some_and(crate::world::raid::is_ominous_banner_meta)
            })
            .expect("bannière funeste au sol");
        assert_eq!(dropped.count, 1);
        assert_eq!(
            dropped.item_id,
            crate::minecraft_data::item_id_u16("white_banner").unwrap()
        );
        // En raid, `Raider.die` n'applique **pas** Bad Omen.
        assert!(app.worlds.effects.get("minecraft:bad_omen").is_none());

        // Chef de patrouille hors raid tué par le joueur : Bad Omen I (sans
        // effet courant), appliqué par la boucle de mort.
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 9u32;
        let mut patrol = Mob::new(
            MobKind::Pillager,
            Vector3::new(p.x + 5.0, p.y, p.z),
            &mut rng,
        );
        equip_ominous_banner(&mut patrol);
        patrol.hurt_by_player = true;
        patrol.health = 0.0;
        app.mobs.push(patrol);
        app.update_mobs();
        let applied = app
            .worlds
            .effects
            .get("minecraft:bad_omen")
            .expect("Bad Omen I");
        assert_eq!(applied.amplifier, 0);
        assert_eq!(applied.duration, BAD_OMEN_DURATION_TICKS as i32);
    }

    /// `PathfindToRaidGoal.recruitNearby` côté app : un pillager d'un raid
    /// actif qui demande un recrutement fait rejoindre les raiders non
    /// affiliés à ≤ 16 blocs (`Raid.joinRaid(..., true)`), sans les déplacer.
    #[test]
    fn recrutement_de_raid_integre_les_pillards_proches() {
        let mut app = combat_app();
        seed_village_at_player(&mut app);
        app.worlds.difficulty = 2;
        app.worlds.bad_omen = 1;
        app.update_mobs();
        for _ in 0..crate::world::raid::PRE_RAID_TICKS {
            app.update_mobs();
            if app.mobs.iter().any(|mob| mob.raid) {
                break;
            }
        }
        let raider_idx = app
            .mobs
            .iter()
            .position(|mob| mob.raid && !mob.is_dead())
            .expect("une vague de raid est apparue");
        let center = app.mobs[raider_idx]
            .raid_center
            .or_else(|| {
                app.worlds
                    .raids
                    .active()
                    .next()
                    .map(|r| [r.center.x, r.center.y, r.center.z])
            })
            .expect("centre du raid actif");
        let base = app.mobs[raider_idx].position;
        let mut rng = 0x51u32;
        let mut bystander = Mob::new(
            MobKind::Pillager,
            Vector3::new(base.x + 2.0, base.y, base.z + 0.0),
            &mut rng,
        );
        bystander.no_ai = true;
        bystander.raid = false;
        assert!(!bystander.raid);
        app.mobs.push(bystander);
        let bidx = app.mobs.len() - 1;
        // Le centre est relu depuis le gestionnaire actif au tick ; on force
        // directement la demande de recrutement du raider.
        app.mobs[raider_idx].pending_raid_recruit = true;
        let alive_before = app
            .worlds
            .raids
            .raid_at(crate::world::gen::feature::Pos::new(center[0], center[1], center[2]))
            .map(|r| r.alive())
            .unwrap_or(0);
        app.update_mobs();
        assert!(app.mobs[bidx].raid, "le pillager proche rejoint le raid");
        let alive_after = app
            .worlds
            .raids
            .raid_at(crate::world::gen::feature::Pos::new(center[0], center[1], center[2]))
            .map(|r| r.alive())
            .unwrap_or(0);
        assert_eq!(alive_after, alive_before + 1, "un raider de plus compté");
    }

    #[test]
    fn patrol_leader_killed_by_player_applies_and_stacks_bad_omen() {
        let mut app = combat_app();
        // Effet Bad Omen II existant (amplificateur 1).
        app.worlds.effects.add(crate::entity::effect::ActiveEffect {
            id: "minecraft:bad_omen".to_string(),
            amplifier: 1,
            duration: 100,
            ambient: false,
            show_particles: false,
            show_icon: true,
        });
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 7u32;
        let mut leader = Mob::new(
            MobKind::Pillager,
            Vector3::new(p.x + 3.0, p.y, p.z),
            &mut rng,
        );
        equip_ominous_banner(&mut leader);
        assert!(leader.patrol_leader);
        leader.hurt_by_player = true;
        leader.health = 0.0;
        app.mobs.push(leader);
        // `tick_raids` consommerait l'effet en démarrant un raid ; on appelle
        // directement la règle de `Raider.die`.
        app.apply_bad_omen_from_captain();

        // `Raider.die` : 1 + amplificateur(1) = amplificateur 2, clamp 0..=4 → III.
        let effect = app
            .worlds
            .effects
            .get("minecraft:bad_omen")
            .expect("Bad Omen appliqué");
        assert_eq!(effect.amplifier, 2);
        assert_eq!(effect.duration, BAD_OMEN_DURATION_TICKS as i32);
        assert!(!effect.show_particles);
        assert!(effect.show_icon);
        assert_eq!(app.worlds.bad_omen, 3);
    }

    /// POI de village occupé (cloche/rassemblement) à la position du joueur :
    /// `ServerLevel.isVillage(center)` rend le raid valide.
    fn seed_village_at_player(app: &mut App) {
        let p = app.player.unwrap().position;
        let pos = Pos::new(
            p.x.floor() as i32,
            p.y.floor() as i32,
            p.z.floor() as i32,
        );
        let mut world = app.world.lock().unwrap();
        let _ = world.pois.add_default(pos, crate::world::poi::PoiType::Meeting);
        // `PoiManager.isVillageCenter` exige un POI occupé (`IS_OCCUPIED`).
        let _ = world.pois.reserve(pos);
    }

    #[test]
    fn bad_omen_effect_triggers_raid_with_amplifier_plus_one() {
        let mut app = combat_app();
        seed_village_at_player(&mut app);
        app.worlds.difficulty = 2; // NORMAL
        app.worlds.effects.add(crate::entity::effect::ActiveEffect {
            id: "minecraft:bad_omen".to_string(),
            amplifier: 2, // Bad Omen III
            duration: 120_000,
            ambient: false,
            show_particles: false,
            show_icon: true,
        });
        app.update_mobs();
        let raids: Vec<_> = app.worlds.raids.active().collect();
        assert_eq!(raids.len(), 1, "le raid démarre à l'entrée du village");
        assert_eq!(raids[0].bad_omen_level, 3, "niveau = amplificateur + 1");
        // Difficulté NORMAL : 5 groupes + vague bonus (Bad Omen III > 1).
        assert_eq!(raids[0].total_waves(), 6);
        assert!(
            app.worlds.effects.get("minecraft:bad_omen").is_none(),
            "l'effet est consommé par le raid"
        );
        assert_eq!(app.worlds.bad_omen, 0);
    }

    #[test]
    fn disable_raids_and_peaceful_block_raid_start() {
        // `disableRaids` : le déclenchement est bloqué, Bad Omen conservé.
        let mut app = combat_app();
        seed_village_at_player(&mut app);
        app.worlds.difficulty = 2;
        app.game_rules.set("disableRaids", 1);
        app.worlds.bad_omen = 1;
        app.update_mobs();
        assert_eq!(app.worlds.raids.active_count(), 0);
        assert_eq!(app.worlds.bad_omen, 1);

        // Règle réactivée : le raid démarre et consomme l'omen.
        app.game_rules.set("disableRaids", 0);
        app.update_mobs();
        assert_eq!(app.worlds.raids.active_count(), 1);
        assert_eq!(app.worlds.bad_omen, 0);

        // Difficulté paisible : `getNumGroups` = 0, l'omen est absorbé mais
        // aucun raid ne reste actif.
        let mut app = combat_app();
        app.worlds.difficulty = 0;
        app.worlds.bad_omen = 3;
        app.update_mobs();
        assert_eq!(app.worlds.raids.active_count(), 0);
        assert_eq!(app.worlds.bad_omen, 0);
        assert!(app.worlds.effects.get("minecraft:bad_omen").is_none());
    }

    #[test]
    fn raid_triggers_waves_and_ends_with_hero() {
        let mut app = combat_app();
        seed_village_at_player(&mut app);
        app.worlds.difficulty = 2; // NORMAL
        // Bad Omen actif : le tick déclenche un raid au centre déterministe
        // (aucun village garanti dans le monde de test).
        app.worlds.bad_omen = 1;
        app.update_mobs();
        assert_eq!(app.worlds.raids.active_count(), 1, "raid démarré");
        assert!(
            app.worlds
                .raid_events
                .iter()
                .any(|e| matches!(e, RaidEvent::Started { .. })),
            "événement Started exposé"
        );
        // Pré-raid Vanilla : `raidCooldownTicks = 300`, aucune vague avant.
        assert!(
            !app.mobs.iter().any(|m| m.raid),
            "aucune vague pendant le pré-raid"
        );
        for _ in 0..crate::world::raid::PRE_RAID_TICKS {
            app.update_mobs();
            if app.mobs.iter().any(|m| m.raid) {
                break;
            }
        }
        assert!(
            app.mobs.iter().any(|m| m.raid),
            "première vague instanciée après 300 ticks via les mobs normaux"
        );

        let mut victory = false;
        for _ in 0..4000 {
            for mob in &mut app.mobs {
                if mob.raid {
                    mob.health = 0.0;
                    // `Raider.die` crédite le tueur joueur comme héros.
                    mob.hurt_by_player = true;
                }
            }
            app.update_mobs();
            if app.worlds.hero_of_village.is_some() {
                victory = true;
                break;
            }
        }
        assert!(victory, "les 3 vagues éliminées → victoire");
        assert!(app
            .worlds
            .raid_events
            .iter()
            .any(|e| matches!(e, RaidEvent::Victory { .. })));
        assert!(app
            .worlds
            .effects
            .get("minecraft:hero_of_the_village")
            .is_some());
        assert_eq!(app.worlds.raids.active_count(), 0);
        assert!(
            app.advancement_done("adventure/hero_of_the_village"),
            "victoire de raid → advancement"
        );
    }

    /// Flèche d'arbalète du joueur : tuer deux phantoms d'affilée avec
    /// PierceLevel 1 déclenche `killed_by_crossbow` (two_birds_one_arrow,
    /// victimes cumulées) ; une flèche d'arc normale ne le déclenche pas.
    #[test]
    fn fleche_d_arbalete_du_joueur_tueuse_declenche_killed_by_crossbow() {
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 211u32;
        for i in 0..2 {
            let mut phantom = Mob::new(
                MobKind::Phantom,
                Vector3::new(p.x + 2.5 + i as f32 * 1.5, p.y, p.z),
                &mut rng,
            );
            phantom.health = 1.0;
            app.mobs.push(phantom);
        }
        let mut arrow = projectile::Projectile::crossbow_arrow_from_player(
            Point3::new(p.x + 1.0, p.y + 0.6, p.z),
            Vector3::new(1.0, 0.0, 0.0),
            false,
            false,
            Vector3::new(0.0, 0.0, 0.0),
            true,
            &mut rng,
        );
        arrow.position = Vector3::new(p.x + 1.0, p.y + 0.6, p.z);
        arrow.velocity = Vector3::new(1.5, 0.0, 0.0);
        arrow.crit = false;
        arrow.base_damage = 10.0;
        arrow.pierce_level = 1;
        projectile::spawn_projectile(arrow);
        for _ in 0..30 {
            app.update_projectiles();
            if projectile::projectile_count() == 0 {
                break;
            }
        }
        assert!(app.mobs[0].is_dead() && app.mobs[1].is_dead(), "les deux phantoms périssent");
        assert!(
            app.advancement_done("adventure/two_birds_one_arrow"),
            "death par flèche d'arbalète perceuse → killed_by_crossbow"
        );
        let entry = app
            .worlds
            .java_advancements
            .iter()
            .find(|entry| entry.id == "minecraft:adventure/two_birds_one_arrow")
            .expect("entrée Java two_birds_one_arrow");
        assert!(entry.done);
        projectile::clear_projectiles();

        // Flèche d'arc ordinaire : `adventure/whos_the_pillager_now` reste non obtenu.
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        let mut pillager = Mob::new(
            MobKind::Pillager,
            Vector3::new(p.x + 2.5, p.y, p.z),
            &mut rng,
        );
        pillager.health = 1.0;
        app.mobs.push(pillager);
        let mut bow_arrow = projectile::Projectile::arrow_from_player(
            Point3::new(p.x + 1.0, p.y + 0.6, p.z),
            Vector3::new(1.0, 0.0, 0.0),
            1.0,
            false,
            Vector3::new(0.0, 0.0, 0.0),
            true,
            &mut rng,
        );
        bow_arrow.position = Vector3::new(p.x + 1.0, p.y + 0.6, p.z);
        bow_arrow.velocity = Vector3::new(1.5, 0.0, 0.0);
        bow_arrow.crit = false;
        bow_arrow.base_damage = 10.0;
        projectile::spawn_projectile(bow_arrow);
        for _ in 0..30 {
            app.update_projectiles();
            if projectile::projectile_count() == 0 {
                break;
            }
        }
        assert!(app.mobs[0].is_dead());
        assert!(
            !app.advancement_done("adventure/whos_the_pillager_now"),
            "une flèche d'arc ne déclenche pas killed_by_crossbow"
        );
        projectile::clear_projectiles();
    }

    /// Attaque joueur sur un projectile de shulker : rayon 3 blocs, le
    /// projectile est marqué retiré (`ShulkerBullet.hurt`), puis
    /// `update_projectiles` le purge du registre.
    #[test]
    fn attaque_joueur_detruit_projectile_shulker() {
        let mut app = flat_app();
        let p = *app.player.as_ref().unwrap();
        let mut rng = 241u32;
        let (mut bullet, dir) = {
            let world = app.world.lock().unwrap();
            let shooter = Mob::new(MobKind::Shulker, Vector3::new(p.position.x + 0.5, p.position.y, p.position.z), &mut rng);
            let b = projectile::Projectile::shulker_bullet_from_mob(
                &world,
                &shooter,
                &p,
                projectile::DirectionAxis::X,
                &mut rng,
            );
            (b, p.camera.forward_vector())
        };
        let eye = p.eye_position();
        bullet.position = Vector3::new(
            eye.x + dir.x,
            eye.y + dir.y,
            eye.z + dir.z,
        );
        bullet.velocity = Vector3::new(0.0, 0.0, 0.0);
        projectile::clear_projectiles();
        projectile::spawn_projectile(bullet);
        assert!(app.attack_shulker_bullet_with_item(), "projectile à 1 bloc touché");
        projectile::with_projectiles(|list| assert!(list[0].is_removed()));
        app.update_projectiles();
        assert_eq!(projectile::projectile_count(), 0, "projectile purgé");
        // Vide : plus rien à frapper.
        assert!(!app.attack_shulker_bullet_with_item());
        projectile::clear_projectiles();
    }

    /// Mort d'un mob → `player_killed_entity` (`adventure/kill_a_mob`) et
    /// `done` recopié dans la liste Java.
    #[test]
    fn mob_kill_declenche_advancement_et_java_done() {
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 13u32;
        app.mobs.push(Mob::new(
            MobKind::Zombie,
            Vector3::new(p.x + 2.0, p.y, p.z),
            &mut rng,
        ));
        app.mobs[0].health = 0.0;
        app.update_mobs();
        assert!(app.advancement_done("adventure/kill_a_mob"));
        assert!(app.advancement_done("adventure/root"));
        let entry = app
            .worlds
            .java_advancements
            .iter()
            .find(|entry| entry.id == "minecraft:adventure/kill_a_mob")
            .expect("entrée Java kill_a_mob");
        assert!(entry.done);
        assert!(entry.criteria.contains_key("minecraft:zombie"));
    }

    /// Wagonnet-fourneau (`MinecartFurnace.interact`) : le clic droit avec du
    /// charbon ajoute 3600 ticks et consomme un charbon, oriente la poussée du
    /// joueur vers le wagonnet ; main vide = pas de consommation mais poussée
    /// réorientée ; le wagonnet-fourneau ne se monte pas.
    #[test]
    fn furnace_minecart_interact_et_non_montable() {
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        app.worlds.minecarts.push(
            crate::world::vehicle::Minecart::new(
                crate::world::vehicle::MinecartKind::Furnace,
                Vector3::new(p.x + 1.5, p.y, p.z),
            ),
        );
        let coal = crate::minecraft_data::item_id_by_name("coal")
            .and_then(|i| u16::try_from(i).ok())
            .expect("coal");
        app.inventory.hotbar_selected = 0;
        app.inventory.slots[0] = ItemStack::new_item(coal, 2);
        assert!(app.interact_nearest_furnace_minecart());
        assert_eq!(app.worlds.minecarts[0].fuel, 3600);
        assert_eq!(app.inventory.slots[0].count, 1, "un charbon consommé");
        assert!((app.worlds.minecarts[0].push_x - 1.5).abs() < 1e-5);
        assert!(app.player.unwrap().riding.is_none());

        // Main vide : carburant conservé, poussée recalculée.
        app.inventory.slots[0] = ItemStack::EMPTY;
        app.player.as_mut().unwrap().position.x = p.x + 2.5;
        assert!(app.interact_nearest_furnace_minecart());
        assert_eq!(app.worlds.minecarts[0].fuel, 3600);
        assert!((app.worlds.minecarts[0].push_x + 1.0).abs() < 1e-5);

        // Le wagonnet-fourneau ne se monte pas (`board_nearest_vehicle`).
        app.player.as_mut().unwrap().position.x = p.x;
        assert!(!app.board_nearest_vehicle());
        assert!(app.player.unwrap().riding.is_none());
    }

    /// Clic droit sur les wagonnets : `MinecartChest`/`MinecartHopper` ouvrent
    /// leur menu sans monter le joueur, `MinecartCommandBlock` ouvre l'écran
    /// d'édition en créatif (`MinecartCommandBlockEditScreen` : commande +
    /// `TrackOutput` seulement), et seuls les wagonnets `Rideable` se montent.
    #[test]
    fn minecart_interactions_menu_edition_et_montabilite_fideles() {
        use crate::world::vehicle::{Minecart, MinecartKind, VehicleRef};
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        let pos = Vector3::new(p.x + 1.5, p.y, p.z);

        // `MinecartChest.interact` : menu 27 slots, pas de montée.
        app.worlds.minecarts.push(Minecart::new(MinecartKind::Chest, pos));
        app.worlds.minecarts[0].inventory[4] = ItemStack::new(1, 6);
        assert!(app.interact_nearest_container_minecart());
        assert_eq!(app.game_state, crate::GameState::Furnace);
        {
            let c = app.container.as_ref().expect("menu de wagonnet-coffre");
            assert_eq!(c.kind, crate::container::ContainerKind::Chest);
            assert_eq!(c.minecart_entity, Some(0));
            assert_eq!(c.container_slots(), 27);
            assert_eq!(
                c.slot_stack(crate::container::SlotRef::Chest(4), &app.inventory).count,
                6
            );
        }
        assert!(app.player.as_ref().unwrap().riding.is_none());
        // Le wagonnet-coffre ne se monte pas (`AbstractMinecartContainer.interact`).
        assert!(!app.board_nearest_vehicle());
        app.close_container();

        // `interact_nearest_furnace_minecart` pour le fourneau (inchangé) ;
        // `MinecartHopper` ouvre `HopperMenu` (5 slots).
        app.worlds.minecarts[0] = Minecart::new(MinecartKind::Hopper, pos);
        app.worlds.minecarts[0].inventory[1] = ItemStack::new(2, 3);
        assert!(app.try_use_item(), "clic droit → conteneur entonnoir");
        {
            let c = app.container.as_ref().expect("menu d'entonnoir");
            assert_eq!(c.kind, crate::container::ContainerKind::Hopper);
            assert_eq!(c.container_slots(), 5);
            assert_eq!(
                c.slot_stack(crate::container::SlotRef::Hopper(1), &app.inventory).count,
                3
            );
        }
        assert!(app.player.as_ref().unwrap().riding.is_none());
        app.close_container();

        // Wagonnet de bloc de commande : PASS hors créatif, écran＋édition en créatif.
        app.worlds.minecarts[0] = Minecart::new(MinecartKind::CommandBlock, pos);
        app.game_mode = crate::command::types::GameMode::Survival;
        assert!(!app.interact_nearest_command_block_minecart());
        assert!(!crate::ui::screens::command_block::editor_open());
        app.game_mode = crate::command::types::GameMode::Creative;
        assert!(app.try_use_item());
        assert!(crate::ui::screens::command_block::editor_open());
        assert_eq!(
            crate::ui::screens::command_block::with_editor(|e| e.minecart),
            Some(Some(0))
        );
        // Les boutons de mode ne dévient pas la commande du wagonnet.
        assert!(crate::ui::screens::command_block::text("say minecart"));
        app.confirm_command_block_editor();
        assert!(!crate::ui::screens::command_block::editor_open());
        let data = app.worlds.minecarts[0]
            .command_block
            .as_ref()
            .expect("BaseCommandBlock du wagonnet");
        assert_eq!(data.command, "say minecart");
        assert_eq!(data.success_count, 0);
        app.close_container();

        // Seuls les wagonnets `Rideable` se montent ; TNT/spawner/commande non.
        for kind in [
            MinecartKind::Tnt,
            MinecartKind::Spawner,
            MinecartKind::CommandBlock,
            MinecartKind::Chest,
            MinecartKind::Hopper,
        ] {
            app.worlds.minecarts[0] = Minecart::new(kind, pos);
            assert!(!app.board_nearest_vehicle(), "{kind:?} non montable");
            assert!(app.player.as_ref().unwrap().riding.is_none());
        }
        app.worlds.minecarts[0] = Minecart::new(MinecartKind::Rideable, pos);
        assert!(app.board_nearest_vehicle());
        assert_eq!(
            app.player.as_ref().unwrap().riding,
            Some(VehicleRef::Minecart(0))
        );
    }

    /// `WaterlilyBlock.entityInside` : un bateau qui recoupe un nénuphar le
    /// détruit (bloc → air, butin en file, son `block.big_dripleaf.break`) ;
    /// un nénuphar hors de l'AABB du bateau reste intact.
    #[test]
    fn bateau_detruit_les_nenuphars_du_waterlily_entity_inside() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut app = flat_app();
        app.mob_spawn_cooldown = i32::MAX;
        let h = app.player.as_ref().unwrap().position.y.floor() as i32;
        let lily = crate::minecraft_data::id_by_name("lily_pad").expect("lily_pad");
        let lily_state = crate::world::block::default_state(lily);
        {
            let mut w = app.world.lock().unwrap();
            w.set_state_world(10, h, 10, lily_state);
            w.set_state_world(14, h, 14, lily_state);
        }
        app.worlds.boats.push(Boat::new(
            BoatKind::Oak,
            Vector3::new(10.5, h as f32, 10.5),
        ));
        app.tick_vehicles();
        let w = app.world.lock().unwrap();
        assert_eq!(
            crate::minecraft_data::block_name(w.get_block_world(10, h, 10)),
            "air",
            "nénuphar sous le bateau détruit"
        );
        assert_eq!(
            crate::minecraft_data::block_name(w.get_block_world(14, h, 14)),
            "lily_pad",
            "nénuphar hors AABB intact"
        );
        assert!(
            w.pending_piston_drops
                .iter()
                .any(|(p, st)| *p == (10, h, 10) && *st == lily_state),
            "butin du nénuphar en file : {:?}",
            w.pending_piston_drops
        );
        assert!(
            w.pending_block_sounds
                .iter()
                .any(|(p, n, v, pi)| *p == (10, h, 10)
                    && *n == "block.big_dripleaf.break"
                    && (*v - 1.0).abs() < 1e-6
                    && (*pi - 1.0).abs() < 1e-6),
            "son de casse du nénuphar : {:?}",
            w.pending_block_sounds
        );
    }

    /// `MinecartCommandBlock` : sur rail activateur alimenté, la commande
    /// part dans `World::pending_commands` après le cooldown de 4 ticks et le
    /// retour met à jour `successCount`/`lastOutput` du wagonnet.
    #[test]
    fn minecart_command_block_execute_sur_rail_activateur() {
        use crate::world::vehicle::{Minecart, MinecartKind};
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        let (gx, gy, gz) = (p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32);
        let rail = crate::minecraft_data::id_by_name("activator_rail").expect("activator_rail");
        let rail_state = crate::world::block::state_with(
            rail,
            &[("shape", "east_west"), ("powered", "true")],
        )
        .unwrap_or_else(|| crate::world::block::default_state(rail));
        {
            let mut w = app.world.lock().unwrap();
            w.set_block_world(gx, gy - 1, gz, BLOCK_STONE);
            w.set_state_world(gx, gy, gz, rail_state);
        }
        let mut cart = Minecart::new(
            MinecartKind::CommandBlock,
            Vector3::new(gx as f32 + 0.5, gy as f32 + 0.0625, gz as f32 + 0.5),
        );
        cart.command_block.as_mut().unwrap().command = "say wagonnet".to_string();
        let cart_id = cart.command_block_id;
        app.worlds.minecarts.push(cart);

        // Ticks 1 à 3 : cooldown de 4 ticks, aucune commande mise en file.
        for _ in 0..3 {
            app.tick_vehicles();
        }
        {
            let mut w = app.world.lock().unwrap();
            assert!(w.drain_pending_commands(8).is_empty(), "cooldown 4 ticks");
        }
        // Tick 4 : activation et mise en file.
        app.tick_vehicles();
        let batch = {
            let mut w = app.world.lock().unwrap();
            let batch = w.drain_pending_commands(8);
            assert_eq!(batch.len(), 1, "une commande en attente");
            assert_eq!(batch[0].command, "say wagonnet");
            assert_eq!(
                batch[0].source,
                crate::world::command_block::CommandSource::MinecartCommandBlock(cart_id)
            );
            batch
        };
        let executed = app.execute_pending_batch(batch);
        assert_eq!(executed, 1);
        {
            let cart = &app.worlds.minecarts[0];
            let data = cart.command_block.as_ref().unwrap();
            assert_eq!(data.executions, 1);
            assert!(data.last_success);
            assert_eq!(data.success_count, 1);
            assert!(
                data.last_output
                    .as_deref()
                    .is_some_and(|out| out.contains("wagonnet")),
                "lastOutput de /say : {:?}",
                data.last_output
            );
        }
        // Tick 5 : toujours dans le cooldown.
        app.tick_vehicles();
        assert!(app.world.lock().unwrap().drain_pending_commands(8).is_empty());
    }

    /// `MinecartSpawner` : `BaseSpawner.serverTick` sur la position du
    /// wagonnet, vague validée comme un spawner de bloc puis délai Vanilla si
    /// au moins un mob est né ; gelé sans joueur à portée.
    #[test]
    fn minecart_spawner_genere_des_mobs_et_respecte_la_portee() {
        use crate::entity::registry::MobKind;
        use crate::world::vehicle::{Minecart, MinecartKind};
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        let (gx, gy, gz) = (p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32);
        let mut cart = Minecart::new(
            MinecartKind::Spawner,
            Vector3::new(gx as f32 + 2.5, gy as f32 + 0.0625, gz as f32 + 0.5),
        );
        {
            let sp = cart.spawner.as_mut().unwrap();
            sp.entity = Some(MobKind::Zombie);
            sp.spawn_delay = 0;
            sp.spawn_count = 4;
            sp.min_spawn_delay = 200;
            sp.max_spawn_delay = 800;
        }
        app.worlds.minecarts.push(cart);
        let before = app.mobs.len();
        app.tick_vehicles();
        let spawned = app.mobs.len() - before;
        assert!(spawned > 0, "le wagonnet générateur invoque des mobs");
        assert!(
            app.mobs[before..].iter().all(|m| m.kind == MobKind::Zombie),
            "type du SpawnData"
        );
        let delay = app.worlds.minecarts[0]
            .spawner
            .as_ref()
            .unwrap()
            .spawn_delay;
        assert!(
            (200..800).contains(&delay),
            "BaseSpawner.delay 200..800, obtenu {delay}"
        );

        // Hors portée (16 blocs) : délai gelé.
        let mut far = Minecart::new(
            MinecartKind::Spawner,
            Vector3::new(gx as f32 + 30.5, gy as f32 + 0.0625, gz as f32 + 0.5),
        );
        {
            let sp = far.spawner.as_mut().unwrap();
            sp.entity = Some(MobKind::Zombie);
            sp.spawn_delay = 5;
        }
        app.worlds.minecarts.push(far);
        let count = app.mobs.len();
        app.tick_vehicles();
        assert_eq!(app.mobs.len(), count, "aucun mob hors portée");
        assert_eq!(
            app.worlds.minecarts[1]
                .spawner
                .as_ref()
                .unwrap()
                .spawn_delay,
            5,
            "délai gelé hors portée"
        );
    }

    #[test]
    fn vehicles_spawn_from_items_tick_and_board() {
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;

        // Bateau lointain : physique + siège (id joueur local 0).
        app.spawn_boat_at(BoatKind::Oak, false, Vector3::new(p.x + 10.0, p.y, p.z));
        app.tick_vehicles();
        assert_eq!(app.worlds.boats.len(), 1);
        assert!(app.worlds.boats[0].add_passenger(0));
        assert_eq!(app.worlds.boats[0].passenger_count(), 1);

        // Wagonnet posé via l'item tenu (clic droit).
        let id = crate::minecraft_data::item_id_by_name("minecart")
            .and_then(|i| u16::try_from(i).ok())
            .expect("minecart");
        app.inventory.hotbar_selected = 0;
        app.inventory.slots[0] = ItemStack::new_item(id, 1);
        assert!(app.try_use_item(), "l'item wagonnet est utilisé");
        assert_eq!(app.worlds.minecarts.len(), 1);
        assert_eq!(app.inventory.slots[0].count, 0, "item consommé");
        app.tick_vehicles();
        assert_eq!(app.worlds.minecarts.len(), 1);
        assert!(app.worlds.minecarts[0].on_rail == false);

        // Bateau à portée : le clic droit fait monter le joueur.
        app.worlds.boats.clear();
        app.worlds
            .boats
            .push(Boat::new(BoatKind::Birch, Vector3::new(p.x, p.y, p.z)));
        app.inventory.slots[0] = ItemStack::EMPTY;
        assert!(app.board_nearest_vehicle());
        assert_eq!(app.worlds.boats[0].passenger_count(), 1);
        // Caméra : `positionRider` place les pieds à
        // `boat.getY() − 0.1 − 0.35`, les yeux 1.62 au-dessus.
        app.tick_vehicles();
        let boat = &app.worlds.boats[0];
        let rider = app.player.unwrap();
        assert!(
            (rider.position.y - (boat.position.y - 0.1 - 0.35)).abs() < 1.0e-4,
            "hauteur du cavalier de bateau"
        );
        assert!(
            (rider.eye_position().y - (rider.position.y + 1.62)).abs() < 1.0e-4,
            "caméra aux yeux du cavalier"
        );
    }

    /// Monture cheval : selle → monte → `positionRider` place le cavalier,
    /// accroupi → descente, inventaire 2 + 15 slots.
    #[test]
    fn horse_saddle_mount_ride_dismount_and_inventory() {
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 21u32;
        let mut horse = Mob::new(MobKind::Horse, Vector3::new(p.x, p.y, p.z), &mut rng);
        horse.on_ground = true;
        horse.horse_tamed = true;
        app.mobs.push(horse);

        // Selle : `SaddleItem` équipe le slot 0 et est consommé.
        let saddle = crate::minecraft_data::item_id_by_name("saddle")
            .and_then(|i| u16::try_from(i).ok())
            .expect("saddle");
        app.inventory.hotbar_selected = 0;
        app.inventory.slots[0] = ItemStack::new_item(saddle, 1);
        assert!(app.interact_nearest_horse());
        assert!(app.mobs[0].horse_saddled);
        assert_eq!(app.inventory.slots[0].count, 0);

        // Main vide : monte (`Player.vehicle`).
        app.inventory.slots[0] = ItemStack::EMPTY;
        assert!(app.interact_nearest_horse());
        assert!(matches!(
            app.player.unwrap().riding,
            Some(VehicleRef::Horse(0))
        ));

        // Contrôles : le lacet du cheval suit la caméra et le cavalier est
        // repositionné sur la monture (`getPassengersRidingOffset` + −0.35).
        {
            let p = app.player.as_mut().unwrap();
            p.camera.yaw = 90.0;
            p.last_input.forward = true;
            p.jump_riding_scale = 1.0;
            p.pending_horse_jump = Some(1.0);
        }
        app.tick_vehicles();
        assert!((app.mobs[0].yaw - 90.0).abs() < 1.0e-4);
        let rider = app.player.unwrap();
        assert!(rider.position.z > p.z, "avance vers +Z (lacet 90)");
        assert!(
            (rider.position.y - (app.mobs[0].position.y + 1.2 - 0.35)).abs() < 1.0e-4,
            "hauteur du cavalier"
        );

        // Accroupi : descente (`Entity.stopRiding`).
        app.player.as_mut().unwrap().last_input.sneak = true;
        app.tick_vehicles();
        assert!(app.player.unwrap().riding.is_none());
        app.player.as_mut().unwrap().last_input.sneak = false;

        // Inventaire : `HorseInventoryMenu`, 2 + 15 slots si coffre.
        app.mobs[0].horse_chest = true;
        assert!(app.open_horse_inventory(0));
        let c = app.container.as_ref().expect("conteneur cheval");
        assert_eq!(c.container_slots(), 17);
        assert_eq!(c.menu_slots().len(), 17 + 36);
    }

    /// Chameau monté : montable sans selle mais non contrôlé ; selle →
    /// contrôle (lacet caméra, sprint +0.1 si dash prêt), dash par saut
    /// (`ojo` release → `pending_horse_jump`), cooldown, assis → immobile et
    /// rotation gelée, entrée avant → `standUp`, accroupi → inventaire.
    #[test]
    fn camel_monte_controle_dash_et_inventaire() {
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 0xCA3E_u32;
        let mut camel = Mob::new(MobKind::Camel, Vector3::new(p.x, p.y, p.z), &mut rng);
        camel.on_ground = true;
        assert!(camel.horse_tamed);
        assert!(camel.is_horse_saddleable());
        app.mobs.push(camel);

        // Montable sans selle (passager non contrôlé : `getControllingPassenger`
        // exige `isSaddled`).
        app.inventory.slots[0] = ItemStack::EMPTY;
        assert!(app.interact_nearest_horse(), "monte le chameau sans selle");
        assert_eq!(app.player.unwrap().riding, Some(VehicleRef::Horse(0)));
        let before = app.mobs[0].position;
        app.player.as_mut().unwrap().last_input.forward = true;
        app.tick_vehicles();
        assert!((app.mobs[0].position - before).magnitude() < 1e-5, "pas de contrôle sans selle");
        assert!(app.dismount_vehicle());
        app.player.as_mut().unwrap().last_input.forward = false;

        // Selle : équipe le slot 0 et consomme.
        let saddle = crate::minecraft_data::item_id_by_name("saddle")
            .and_then(|i| u16::try_from(i).ok())
            .expect("saddle");
        app.inventory.hotbar_selected = 0;
        app.inventory.slots[0] = ItemStack::new_item(saddle, 1);
        assert!(app.interact_nearest_horse());
        assert!(app.mobs[0].horse_saddled);
        assert_eq!(app.inventory.slots[0].count, 0);

        // Monte + contrôle : lacet caméra, sprint bonus si dash prêt.
        app.inventory.slots[0] = ItemStack::EMPTY;
        assert!(app.interact_nearest_horse());
        {
            let p = app.player.as_mut().unwrap();
            p.camera.yaw = 90.0;
            p.last_input.forward = true;
            p.last_input.sprint = true;
        }
        app.tick_vehicles();
        assert!((app.mobs[0].yaw - 90.0).abs() < 1e-4);
        // Le cavalier est placé à `y + 1.775 − 0.35` (ancre Camel debout).
        let rider = app.player.unwrap();
        assert!(
            (rider.position.y - (app.mobs[0].position.y + 1.775 - 0.35)).abs() < 1e-3,
            "hauteur cavalier chameau : {} vs {}",
            rider.position.y,
            app.mobs[0].position.y + 1.775 - 0.35
        );
        assert!(
            app.mobs[0].position.z > p.z,
            "avance vers +Z (lacet 90) : pos={:?} p={:?} vel={:?} refuse={} on_ground={}",
            app.mobs[0].position,
            p,
            app.mobs[0].velocity,
            app.mobs[0].camel_refuse_to_move(),
            app.mobs[0].on_ground
        );
        let v_sprint = app.mobs[0].velocity.z;
        assert!(v_sprint > 0.0);

        // Dash : saut relâché à pleine charge → vitesse horizontale ~2.0 m/t
        // et impulsion verticale 1.4285 × 0.42, cooldown 55, son.
        app.mobs[0].velocity = Vector3::new(0.0, 0.0, 0.0);
        app.mobs[0].on_ground = true;
        app.player.as_mut().unwrap().pending_horse_jump = Some(1.0);
        app.tick_vehicles();
        let st = app.mobs[0].camel.as_ref().unwrap();
        assert_eq!(st.dash_cooldown, 55);
        assert!(st.dashing);
        assert!(app.mobs[0].pending_sounds.iter().any(|s| *s == "entity.camel.dash"));
        assert!(app.mobs[0].velocity.y > 0.4);

        // Cooldown de dash : le sprint n'ajoute plus 0.1 et un saut est ignoré.
        assert!((app.mobs[0].ridden_speed_for(true) - 0.09).abs() < 1e-6);
        app.mobs[0].velocity = Vector3::new(0.0, 0.0, 0.0);
        app.mobs[0].on_ground = true;
        app.player.as_mut().unwrap().pending_horse_jump = Some(1.0);
        app.tick_vehicles();
        assert_eq!(app.mobs[0].camel.as_ref().unwrap().dash_cooldown, 54);
        assert!(app.mobs[0].velocity.y.abs() < 0.3, "pas de second dash");

        // Assis (hors transition) : rotation gelée et entrée annulée.
        {
            let st = app.mobs[0].camel.as_mut().unwrap();
            st.game_time += 100;
            // Assis depuis 100 ticks (transition de 40 ticks terminée).
            st.last_pose_change_tick = -(st.game_time - 100);
        }
        let pos_sit = app.mobs[0].position;
        let yaw_sit = app.mobs[0].yaw;
        app.player.as_mut().unwrap().camera.yaw = 180.0;
        app.player.as_mut().unwrap().last_input.sprint = false;
        app.tick_vehicles();
        assert!((app.mobs[0].yaw - yaw_sit).abs() < 1e-4, "rotation gelée assis");
        assert!((app.mobs[0].position.x - pos_sit.x).abs() < 1e-4);
        assert!((app.mobs[0].position.z - pos_sit.z).abs() < 1e-4);

        // Entrée avant pendant assis → `standUp` (son + transition).
        app.tick_vehicles();
        assert!(
            app.mobs[0].pending_sounds.iter().any(|s| *s == "entity.camel.stand"),
            "se lève à l'entrée avant"
        );
        assert!(!app.mobs[0].camel.as_ref().unwrap().is_sitting());
        assert!(app.mobs[0].camel_refuse_to_move(), "transition de 52 ticks");

        // Accroupi : descente.
        app.player.as_mut().unwrap().last_input.forward = false;
        app.player.as_mut().unwrap().last_input.sneak = true;
        app.tick_vehicles();
        assert!(app.player.unwrap().riding.is_none());
        app.player.as_mut().unwrap().last_input.sneak = false;

        // Inventaire accroupi : 2 emplacements (selle + armure non portée) +
        // inventaire joueur, pas de coffre pour un chameau.
        app.player.as_mut().unwrap().sneaking = true;
        assert!(app.try_interact_nearest_mob());
        let c = app.container.as_ref().expect("conteneur chameau");
        assert_eq!(c.menu_slots().len(), 2 + 36);
        assert!(!c.horse.as_ref().unwrap().can_wear_armor);
    }

    /// Poulain : âge −24000, taille 0.5, stats héritées des deux parents avec
    /// mutation (`setOffspringAttributes`), déterministe.
    #[test]
    fn poulain_herite_des_attributs_des_parents() {
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 77u32;
        let mut a = Mob::new(MobKind::Horse, Vector3::new(p.x, p.y, p.z), &mut rng);
        let mut b = Mob::new(
            MobKind::Horse,
            Vector3::new(p.x + 1.0, p.y, p.z),
            &mut rng,
        );
        a.horse_max_health = 20.0;
        a.horse_movement_speed = 0.2;
        a.horse_jump_strength = 0.6;
        b.horse_max_health = 26.0;
        b.horse_movement_speed = 0.3;
        b.horse_jump_strength = 0.8;
        a.horse_tamed = true;
        b.horse_tamed = true;
        a.health = a.horse_max_health;
        b.health = b.horse_max_health;
        a.in_love = breeding::LOVE_TICKS;
        b.in_love = breeding::LOVE_TICKS;
        a.breed_cooldown = 0;
        b.breed_cooldown = 0;
        app.mobs.push(a);
        app.mobs.push(b);

        let before = app.mobs.len();
        let mut breed_rng = 0x5151u32;
        assert_eq!(
            breeding::resolve_breeding(&mut app.mobs, &mut breed_rng),
            1,
            "un poulain"
        );
        app.inherit_new_horse_foals(before);
        let foal = &app.mobs[before];
        assert_eq!(foal.kind, MobKind::Horse);
        assert!(foal.baby);
        assert_eq!(foal.baby_age, breeding::BABY_GROW_TICKS);
        assert!((foal.scale() - 0.5).abs() < 1e-6, "taille poulain");
        assert!(
            (15.0..=30.0).contains(&foal.horse_max_health),
            "santé {}",
            foal.horse_max_health
        );
        assert!(
            (crate::entity::mob::MIN_HORSE_MOVEMENT_SPEED
                ..=crate::entity::mob::MAX_HORSE_MOVEMENT_SPEED)
                .contains(&foal.horse_movement_speed)
        );
        assert!(
            (crate::entity::mob::MIN_HORSE_JUMP_STRENGTH
                ..=crate::entity::mob::MAX_HORSE_JUMP_STRENGTH)
                .contains(&foal.horse_jump_strength)
        );
        assert_eq!(foal.health, foal.horse_max_health);
        // Mutation : le poulain n'est pas la moyenne exacte dans ce cas.
        assert!(
            (foal.horse_movement_speed - 0.25).abs() > 1e-6
                || (foal.horse_jump_strength - 0.7).abs() > 1e-6
        );
    }

    /// E sur une monture : cheval → `HorseInventoryMenu`, bateau-coffre et
    /// wagonnet de stockage → `ChestMenu` 27 slots ; à pied → aucun conteneur.
    #[test]
    fn mounted_inventory_key_opens_matching_container() {
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 31u32;
        let mut horse = Mob::new(MobKind::Horse, Vector3::new(p.x, p.y, p.z), &mut rng);
        horse.horse_saddled = true;
        horse.horse_chest = true;
        app.mobs.push(horse);
        app.player.as_mut().unwrap().riding = Some(VehicleRef::Horse(0));
        assert!(app.open_mounted_inventory());
        let c = app.container.as_ref().expect("inventaire cheval");
        assert_eq!(c.kind, crate::container::ContainerKind::Horse);
        assert_eq!(c.horse_entity, Some(0));
        assert_eq!(c.container_slots(), 17);
        if let Some(c) = app.container.as_mut() {
            if let Some(h) = c.horse.as_mut() {
                h.storage[4] = ItemStack::new(1, 3);
            }
        }
        app.close_container();
        assert_eq!(app.mobs[0].horse_storage[4].count, 3, "fermeture → mob");

        // Bateau simple : pas d'inventaire ; bateau-coffre : 27 slots.
        app.worlds.boats.push(Boat::new(
            BoatKind::Oak,
            Vector3::new(p.x, p.y, p.z),
        ));
        app.player.as_mut().unwrap().riding = Some(VehicleRef::Boat(0));
        assert!(!app.open_mounted_inventory(), "bateau sans coffre");
        app.worlds.boats[0] = Boat::with_chest(
            BoatKind::Oak,
            Vector3::new(p.x, p.y, p.z),
        );
        app.worlds.boats[0].inventory[3] = ItemStack::new(1, 5);
        assert!(app.open_mounted_inventory());
        let c = app.container.as_ref().expect("coffre de bateau");
        assert_eq!(c.kind, crate::container::ContainerKind::Chest);
        assert_eq!(c.boat_entity, Some(0));
        assert_eq!(c.container_slots(), 27);
        assert_eq!(c.slot_stack(crate::container::SlotRef::Chest(3), &app.inventory).count, 5);
        if let Some(c) = app.container.as_mut() {
            c.chest.slots[3] = ItemStack::new(2, 4);
        }
        app.close_container();
        assert_eq!(app.worlds.boats[0].inventory[3].count, 4, "fermeture → bateau");

        // Wagonnet de stockage : 27 slots ; wagonnet vide : refus.
        app.worlds.minecarts.push(Minecart::new(
            MinecartKind::Rideable,
            Vector3::new(p.x, p.y, p.z),
        ));
        app.player.as_mut().unwrap().riding = Some(VehicleRef::Minecart(0));
        assert!(!app.open_mounted_inventory(), "wagonnet vide");
        app.worlds.minecarts[0] = Minecart::new(
            MinecartKind::Chest,
            Vector3::new(p.x, p.y, p.z),
        );
        app.worlds.minecarts[0].inventory[2] = ItemStack::new(1, 9);
        assert!(app.open_mounted_inventory());
        let c = app.container.as_ref().expect("coffre de wagonnet");
        assert_eq!(c.kind, crate::container::ContainerKind::Chest);
        assert_eq!(c.minecart_entity, Some(0));
        assert_eq!(c.container_slots(), 27);
        assert_eq!(c.slot_stack(crate::container::SlotRef::Chest(2), &app.inventory).count, 9);
        if let Some(c) = app.container.as_mut() {
            c.chest.slots[2] = ItemStack::new(3, 8);
        }
        app.close_container();
        assert_eq!(app.worlds.minecarts[0].inventory[2].count, 8, "fermeture → wagonnet");

        // Non-régression : à pied, aucun conteneur de monture.
        app.player.as_mut().unwrap().riding = None;
        assert!(!app.open_mounted_inventory());
        assert!(app.container.is_none());
    }

    #[test]
    fn fishing_rod_cast_tick_and_catch() {
        let mut app = combat_app();
        let id = crate::minecraft_data::item_id_by_name("fishing_rod")
            .and_then(|i| u16::try_from(i).ok())
            .expect("fishing_rod");
        app.inventory.hotbar_selected = 0;
        app.inventory.slots[0] = ItemStack::new_item(id, 1);

        assert!(app.try_use_item(), "lancer la ligne");
        assert!(app.worlds.fishing.cast);
        assert!(app
            .worlds
            .fishing_events
            .iter()
            .any(|e| matches!(e, FishingEvent::Cast)));

        // Force la touche (pas d'attente de 100-600 ticks dans le test).
        app.worlds.fishing.wait_ticks = 0;
        app.worlds.fishing.bite_ticks = 0;
        assert!(app.worlds.fishing.is_biting());
        let xp_before = app.worlds.experience.total;
        assert!(app.try_use_item(), "ferrer la touche");
        assert!(!app.worlds.fishing.cast, "ligne remontée");
        assert_eq!(app.inventory.slots[0].damage, 1, "durabilité consommée");
        assert!(app
            .worlds
            .fishing_events
            .iter()
            .any(|e| matches!(e, FishingEvent::Catch(_))));
        assert!(app.worlds.experience.total > xp_before, "XP de pêche");
        assert!(app.worlds.fishing_xp >= 1);
    }

    /// `FishingHook.shouldStopFishing` : changer d'item en main (sans canne
    /// en seconde main) remonte la ligne silencieusement ; une canne en
    /// seconde main suffit à la conserver.
    #[test]
    fn fishing_rod_changement_d_item_remonte_la_ligne() {
        let mut app = combat_app();
        let rod_id = crate::minecraft_data::item_id_by_name("fishing_rod")
            .and_then(|i| u16::try_from(i).ok())
            .expect("fishing_rod");
        let stone = crate::minecraft_data::id_by_name("stone").unwrap_or(1);
        app.inventory.hotbar_selected = 0;
        app.inventory.slots[0] = ItemStack::new_item(rod_id, 1);
        app.inventory.slots[1] = ItemStack::new_item(stone, 1);
        assert!(app.try_use_item(), "lancer la ligne");
        assert!(app.worlds.fishing.cast);

        // Canne rangée en seconde main : la ligne reste.
        app.inventory.slots[crate::inventory::OFFHAND_SLOT] =
            ItemStack::new_item(rod_id, 1);
        app.inventory.select_slot(1);
        app.tick_fishing();
        assert!(app.worlds.fishing.cast, "canne en seconde main conservée");

        // Plus aucune canne tenue : la ligne est remontée sans usure.
        app.inventory.slots[crate::inventory::OFFHAND_SLOT] = ItemStack::EMPTY;
        app.tick_fishing();
        assert!(!app.worlds.fishing.cast, "ligne remontée sans canne");
        assert_eq!(app.inventory.slots[0].damage, 0, "aucune usure");
        assert!(app
            .worlds
            .fishing_events
            .iter()
            .all(|e| !matches!(e, FishingEvent::Reel)), "discard silencieux");
    }

    /// `FishingHook` accroche un `ItemEntity` en vol, le bouchon suit son
    /// ancre (`getY(0.8)`), puis la remontée le tire vers le joueur
    /// (`pullEntity`) et use la canne de 3 points (`retrieve` → code 3).
    #[test]
    fn fishing_rod_hooks_item_and_pulls_on_reel() {
        let mut app = combat_app();
        let rod_id = crate::minecraft_data::item_id_by_name("fishing_rod")
            .and_then(|i| u16::try_from(i).ok())
            .expect("fishing_rod");
        app.inventory.hotbar_selected = 0;
        app.inventory.slots[0] = ItemStack::new_item(rod_id, 1);
        assert!(app.try_use_item(), "lancer la ligne");
        assert!(app.worlds.fishing.cast);

        let player = app.player.as_ref().unwrap().position;
        let stone = crate::minecraft_data::id_by_name("stone").unwrap_or(1);
        let mut rng = 0x51u32;
        let mut item = crate::entity::ItemEntity::spawn_item(
            stone,
            stone,
            1,
            (player.x + 2.0).floor() as i32,
            player.y.floor() as i32,
            player.z.floor() as i32,
            &mut rng,
        );
        item.position = Vector3::new(player.x + 2.0, player.y, player.z);
        let anchor = Vector3::new(item.position.x, item.position.y + 0.2, item.position.z);
        app.items.push(item);
        // Bouchon en vol juste au-dessus de l'item : l'accroche se fait au tick.
        app.worlds.fishing.bobber_pos = anchor + Vector3::new(0.0, 0.05, 0.0);
        app.worlds.fishing.bobber_velocity = Vector3::new(0.0, 0.0, 0.0);
        app.worlds.fishing.bobber_physics = true;
        app.worlds.fishing.bobber_bobbing = false;
        app.tick_fishing();
        assert_eq!(
            app.worlds.fishing.hooked_entity,
            Some(crate::world::fishing::HookedEntityKind::Item),
            "item accroché"
        );

        // La remontée tire l'item vers le joueur et consomme 3 de durabilité.
        let before = app.items[0].velocity;
        assert!(app.try_use_item(), "ferrer l'item");
        assert!(!app.worlds.fishing.cast);
        assert_eq!(app.worlds.fishing.hooked_entity, None);
        assert_eq!(app.inventory.slots[0].damage, 3, "retrieve item → 3");
        let after = app.items[0].velocity;
        assert!(
            after.x < before.x,
            "traction vers le joueur : {} → {}",
            before.x,
            after.x
        );
        assert!(app
            .worlds
            .fishing_events
            .iter()
            .any(|e| matches!(e, FishingEvent::Reel)));
    }

    /// `ZombieVillager.mobInteract` : pomme dorée sur un zombie **affaibli**
    /// lance la guérison et consomme l'item ; sans faiblesse le clic est
    /// seulement consommé (aucun item perdu).
    #[test]
    fn pomme_doree_guerit_un_zombie_villager_affaibli() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut app = flat_app();
        let golden = crate::minecraft_data::item_id_by_name("golden_apple")
            .and_then(|id| u16::try_from(id).ok())
            .expect("golden_apple");
        app.inventory.hotbar_selected = 0;
        app.inventory.slots[0] = ItemStack::new_item(golden, 2);
        let player = app.player.expect("joueur");
        let pos = Vector3::new(player.position.x, player.position.y, player.position.z + 1.0);
        app.mobs
            .push(Mob::new(MobKind::ZombieVillager, pos, &mut app.rng));

        // Sans faiblesse : `CONSUME`, rien n'est consommé ni lancé.
        assert!(app.try_cure_zombie_villager());
        assert_eq!(app.inventory.slots[0].count, 2);
        assert!(!app.mobs[0].is_converting());

        // Faiblesse : la pomme est consommée et le timer démarre.
        app.mobs[0].add_effect(crate::entity::effect::ActiveEffect {
            id: "minecraft:weakness".to_string(),
            amplifier: 0,
            duration: 1800,
            ambient: false,
            show_particles: true,
            show_icon: true,
        });
        assert!(app.try_cure_zombie_villager());
        assert_eq!(app.inventory.slots[0].count, 1, "pomme consommée");
        assert!(app.mobs[0].is_converting());
        let conversion = app.mobs[0].zombie_conversion.as_ref().unwrap();
        assert!(
            (villager::VILLAGER_CONVERSION_WAIT_MIN..=villager::VILLAGER_CONVERSION_WAIT_MAX)
                .contains(&conversion.conversion_time)
        );
        assert!(conversion.conversion_starter.is_some());
        assert!(!app.mobs[0].has_effect("minecraft:weakness"));
        assert!(app.mobs[0].has_effect("minecraft:strength"));
    }

    /// `ThrownPotion.dowseFire` : l'eau éteint le feu (bloc retiré) et les
    /// feux de camp/bougies (`lit = false`).
    #[test]
    fn eau_eteint_les_feux() {
        let app = flat_app();
        let fire = crate::minecraft_data::id_by_name("fire").unwrap();
        let campfire = crate::minecraft_data::id_by_name("campfire").unwrap();
        let mut world = app.world.lock().unwrap();
        let fire_state = crate::world::block::default_state(fire);
        world.set_state_world(5, 300, 5, fire_state);
        let lit = crate::world::block::state_with(campfire, &[("lit", "true")])
            .expect("campfire allumé");
        world.set_state_world(6, 300, 5, lit);

        // Impact sur la face supérieure du bloc (5,299,5) : le feu devant est
        // en (5,300,5) et le feu de camp en (6,300,5) est horizontal.
        let mut rng = 0x5EEDu32;
        let mut fx = Vec::new();
        douse_fire_area(&mut world, (5, 299, 5), (0, 1, 0), &mut rng, &mut fx);
        assert_eq!(world.get_block_world(5, 300, 5), crate::world::chunk::BLOCK_AIR);
        let after = world.get_state_world(6, 300, 5);
        assert_eq!(crate::world::block::property(after, "lit"), Some("false"));
        // `CampfireBlock.dowse` : son `block.fire.extinguish` 0,5 / 2,6±0,8,
        // 20 gerbes de fumée et `GameEvent.BLOCK_CHANGE`.
        assert!(fx.iter().any(|e| matches!(
            e,
            DouseEffect::Sound {
                name: "block.fire.extinguish",
                volume,
                pitch,
                ..
            } if (*volume - 0.5).abs() < 1e-6 && (1.8..=3.4).contains(pitch)
        )));
        assert!(fx.iter().any(|e| matches!(
            e,
            DouseEffect::CampfireDowse { pos, signal } if *pos == (6, 300, 5) && !*signal
        )));
        assert!(world.vibration_log.iter().any(|(_, ev, _)| {
            *ev == crate::world::game_event::GameEvent::BlockChange
        }));
    }

    /// `AbstractCandleBlock.extinguish` : fumée aux offsets de la bougie, son
    /// `block.candle.extinguish` (1,0/1,0) et `BLOCK_CHANGE` ; le feu et la
    /// bougie non allumée ne produisent rien.
    #[test]
    fn eau_eteint_bougie_avec_son_et_fumee() {
        let app = flat_app();
        let candle = crate::minecraft_data::id_by_name("candle").unwrap();
        let mut world = app.world.lock().unwrap();
        let lit = crate::world::block::state_with(
            candle,
            &[("candles", "2"), ("lit", "true"), ("waterlogged", "false")],
        )
        .expect("bougie allumée");
        world.set_state_world(5, 300, 5, lit);
        let mut rng = 0x1234u32;
        let mut fx = Vec::new();
        douse_fire_area(&mut world, (5, 299, 5), (0, 1, 0), &mut rng, &mut fx);
        let after = world.get_state_world(5, 300, 5);
        assert_eq!(crate::world::block::property(after, "lit"), Some("false"));
        assert_eq!(
            fx.iter()
                .filter(|e| matches!(e, DouseEffect::CandleSmoke { .. }))
                .count(),
            2,
            "deux fumées pour deux bougies (`CandleBlock.PARTICLE_OFFSETS`)"
        );
        assert!(fx.iter().any(|e| matches!(
            e,
            DouseEffect::Sound {
                name: "block.candle.extinguish",
                volume,
                ..
            } if (*volume - 1.0).abs() < 1e-6
        )));
        assert!(world.vibration_log.iter().any(|(_, ev, _)| {
            *ev == crate::world::game_event::GameEvent::BlockChange
        }));
    }

    /// `IronGolem.mobInteract` (IronGolem.java:220-238) : lingot de fer →
    /// `heal(25)`, consommation hors créatif, `PASS` à PV pleins.
    #[test]
    fn iron_golem_reparation_au_lingot() {
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 0x600Du32;
        let mut golem = Mob::new(
            MobKind::IronGolem,
            Vector3::new(p.x + 1.0, p.y, p.z),
            &mut rng,
        );
        golem.health = 30.0;
        app.mobs.push(golem);
        let ingot = crate::minecraft_data::item_id_u16("iron_ingot").expect("lingot");
        app.inventory.slots[0] = ItemStack::new_item(ingot, 2);
        assert!(app.try_repair_iron_golem());
        assert_eq!(app.mobs[0].health, 55.0, "30 + 25");
        assert_eq!(app.inventory.slots[0].count, 1, "un lingot consommé");
        // PV pleins : `pass`, rien n'est consommé.
        app.mobs[0].health = 100.0;
        assert!(!app.try_repair_iron_golem());
        assert_eq!(app.inventory.slots[0].count, 1);
        // Sans lingot : `pass`.
        app.inventory.slots[0] = ItemStack::EMPTY;
        app.mobs[0].health = 50.0;
        assert!(!app.try_repair_iron_golem());
        assert_eq!(app.mobs[0].health, 50.0);
    }

    /// Intégration `update_mobs` : le golem cible et frappe le zombie proche
    /// (`NearestAttackableTargetGoal<Mob>` → `MeleeAttackGoal` →
    /// `IronGolem.doHurtTarget`), sans toucher au joueur.
    #[test]
    fn app_iron_golem_attaque_un_zombie() {
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 0x9001u32;
        let mut golem = Mob::new(
            MobKind::IronGolem,
            Vector3::new(p.x + 6.0, p.y, p.z),
            &mut rng,
        );
        let zombie = Mob::new(
            MobKind::Zombie,
            Vector3::new(p.x + 8.0, p.y, p.z),
            &mut rng,
        );
        let zombie_health = zombie.health;
        golem.health = 100.0;
        app.mobs.push(golem);
        app.mobs.push(zombie);
        app.mob_spawn_cooldown = i32::MAX;
        let mut touched = false;
        for _ in 0..60 {
            app.update_mobs();
            if app
                .mobs
                .iter()
                .find(|m| m.kind == MobKind::Zombie)
                .map(|z| z.health < zombie_health)
                .unwrap_or(true)
            {
                touched = true;
                break;
            }
        }
        assert!(touched, "le golem doit frapper le zombie");
        assert!(
            app.mobs.iter().any(|m| m.kind == MobKind::IronGolem),
            "le golem survit"
        );
    }

    /// `Villager.spawnGolemIfNeeded` (Villager.java:811-822) : 5 villageois
    /// consentants (`LAST_SLEPT` récent, ici initialisé) à ≤ 10 blocs → un
    /// golem de village à proximité, une seule fois (mémoire `GolemSensor`
    /// de 600 ticks).
    #[test]
    fn village_golem_apparait_avec_cinq_villageois() {
        use crate::minecraft_data::Profession;
        use crate::world::gen::feature::Pos;

        let mut app = combat_app();
        app.mobs.clear();
        let p = app.player.as_ref().unwrap().position;
        // Sol dégagé sur 3 blocs de haut autour du joueur.
        if let Ok(mut world) = app.world.lock() {
            let y = p.y.floor() as i32;
            for x in -10..=10 {
                for z in -10..=10 {
                    for dy in 0..3 {
                        world.set_block_world(
                            p.x.floor() as i32 + x,
                            y + dy,
                            p.z.floor() as i32 + z,
                            0,
                        );
                    }
                }
            }
        }
        let mut rng = 0x900Du32;
        for i in 0..5 {
            let mut villager = Mob::new(
                MobKind::Villager,
                Vector3::new(p.x + i as f32 * 0.5, p.y, p.z),
                &mut rng,
            );
            let mut state = villager::VillagerState::new(Profession::Farmer, i as u64 + 1);
            state.home = Some(Pos::new(p.x as i32 + i, p.y as i32, p.z as i32));
            state.last_slept = Some(0);
            villager.villager = Some(state);
            app.mobs.push(villager);
        }
        app.tick_village_golems();
        let golems = app
            .mobs
            .iter()
            .filter(|m| m.kind == MobKind::IronGolem)
            .count();
        assert_eq!(golems, 1, "un golem de village");
        let golem = app
            .mobs
            .iter()
            .find(|m| m.kind == MobKind::IronGolem)
            .unwrap();
        assert!(!golem.is_player_created());
        // GolemSensor : pas de second golem à ≤ 16 blocs.
        app.tick_village_golems();
        assert_eq!(
            app.mobs
                .iter()
                .filter(|m| m.kind == MobKind::IronGolem)
                .count(),
            1
        );
    }

    /// `Raid.spawnGroup` (Raid.java:525-534) : le pillager de
    /// `wave.passengers` monte le Ravager de la vague (`startRiding`), sa
    /// position de rendu est `Ravager.getPassengersRidingOffset()` = 2.1.
    #[test]
    fn raid_lie_le_pillager_au_ravager() {
        let mut app = flat_app();
        let p = app.player.unwrap().position;
        let pos = crate::world::gen::feature::Pos::new(
            p.x.floor() as i32,
            p.y.floor() as i32,
            p.z.floor() as i32,
        );
        let wave = crate::world::raid::RaidWave {
            wave: 1,
            total_waves: 1,
            spawns: vec![crate::world::raid::RaidSpawn {
                kind: "minecraft:ravager".to_string(),
                pos,
                wave: 1,
                captain: false,
            }],
            passengers: vec![crate::world::raid::RaidSpawn {
                kind: "minecraft:pillager".to_string(),
                pos,
                wave: 1,
                captain: false,
            }],
            bonus_wave: false,
        };
        app.spawn_raid_wave(&wave);
        assert_eq!(app.mobs.len(), 2);
        assert_eq!(app.mobs[0].kind, MobKind::Ravager);
        assert_eq!(app.mobs[1].kind, MobKind::Pillager);
        assert_eq!(app.mobs[1].ai.riding, Some(0));
        assert_eq!(app.mobs[0].ai.ravager_rider, Some(1));
        assert!(app.mobs[0].ai.ravager_rider_is_raider);
        assert!(
            (app.mobs[1].position.y - (app.mobs[0].position.y + 2.1)).abs() < 1e-4,
            "offset 2.1 : {}",
            app.mobs[1].position.y - app.mobs[0].position.y
        );
        // Le Ravager garde son IA (cavalier raider : MOVE/LOOK/TARGET actifs).
        assert!(app.mobs[0].ravager_ai_enabled());
    }

    /// `Pillager.applyRaidBuffs` / `Vindicator.applyRaidBuffs` : arbalète
    /// Multishot (+ Quick Charge selon la vague) et hache en fer Sharpness
    /// selon `Raid.getEnchantOdds()`, tirées dans le RNG de spawn.
    #[test]
    fn raid_buffs_equipent_pillagers_et_vindicators() {
        assert!(crate::minecraft_data::init());
        let mut rng = 0x1234u32;
        let pos = Vector3::new(0.0, 64.0, 0.0);
        let enchants = |m: &Mob| -> Vec<(String, i32)> {
            m.equipment
                .main_hand
                .meta
                .as_ref()
                .map(|meta| {
                    meta.enchantments
                        .iter()
                        .map(|e| (e.id.clone(), e.level))
                        .collect()
                })
                .unwrap_or_default()
        };

        // Pillager, odds 1.0 : vague 3 → Multishot seul ; vague 4 → Multishot
        // + Quick Charge I ; vague 6 → Multishot + Quick Charge II.
        let mut p3 = Mob::new(MobKind::Pillager, pos, &mut rng);
        p3.apply_raid_buffs(3, 1.0, &mut rng);
        assert_eq!(enchants(&p3), vec![("multishot".to_string(), 1)]);
        let mut p4 = Mob::new(MobKind::Pillager, pos, &mut rng);
        p4.apply_raid_buffs(4, 1.0, &mut rng);
        assert_eq!(
            enchants(&p4),
            vec![
                ("quick_charge".to_string(), 1),
                ("multishot".to_string(), 1),
            ]
        );
        let mut p6 = Mob::new(MobKind::Pillager, pos, &mut rng);
        p6.apply_raid_buffs(6, 1.0, &mut rng);
        assert_eq!(
            enchants(&p6),
            vec![
                ("quick_charge".to_string(), 2),
                ("multishot".to_string(), 1),
            ]
        );

        // Vindicator, odds 1.0 : Sharpness I (vague ≤ 5) ou II (vague > 5),
        // toujours avec une hache en fer neuve.
        let mut v5 = Mob::new(MobKind::Vindicator, pos, &mut rng);
        v5.apply_raid_buffs(5, 1.0, &mut rng);
        assert_eq!(enchants(&v5), vec![("sharpness".to_string(), 1)]);
        let mut v6 = Mob::new(MobKind::Vindicator, pos, &mut rng);
        v6.apply_raid_buffs(6, 1.0, &mut rng);
        assert_eq!(enchants(&v6), vec![("sharpness".to_string(), 2)]);
        assert_eq!(
            crate::minecraft_data::item_name_by_id(v6.equipment.main_hand.item_id() as u32),
            Some("iron_axe")
        );

        // Odds 0.0 : aucun enchantement de raid (le tirage est consommé).
        let before = rng;
        let mut p0 = Mob::new(MobKind::Pillager, pos, &mut rng);
        p0.apply_raid_buffs(6, 0.0, &mut rng);
        assert!(enchants(&p0).is_empty());
        assert_ne!(rng, before, "le tirage nextFloat est consommé");
        let mut v0 = Mob::new(MobKind::Vindicator, pos, &mut rng);
        v0.apply_raid_buffs(6, 0.0, &mut rng);
        assert!(enchants(&v0).is_empty());
        assert_eq!(
            crate::minecraft_data::item_name_by_id(v0.equipment.main_hand.item_id() as u32),
            Some("iron_axe")
        );

        // Intégration vague : `spawn_raid_wave_with_enchant_odds` applique les
        // buffs aux deux espèces (odds 1.0).
        let mut app = flat_app();
        let pp = app.player.unwrap().position;
        let bp = crate::world::gen::feature::Pos::new(
            pp.x.floor() as i32,
            pp.y.floor() as i32,
            pp.z.floor() as i32,
        );
        let wave = crate::world::raid::RaidWave {
            wave: 6,
            total_waves: 6,
            spawns: vec![
                crate::world::raid::RaidSpawn {
                    kind: "minecraft:pillager".to_string(),
                    pos: bp,
                    wave: 6,
                    captain: false,
                },
                crate::world::raid::RaidSpawn {
                    kind: "minecraft:vindicator".to_string(),
                    pos: bp,
                    wave: 6,
                    captain: false,
                },
            ],
            passengers: Vec::new(),
            bonus_wave: false,
        };
        app.spawn_raid_wave_with_enchant_odds(&wave, 1.0);
        assert_eq!(app.mobs.len(), 2);
        assert_eq!(
            enchants(&app.mobs[0]),
            vec![
                ("quick_charge".to_string(), 2),
                ("multishot".to_string(), 1),
            ]
        );
        assert_eq!(enchants(&app.mobs[1]), vec![("sharpness".to_string(), 2)]);
    }

    /// `PiglinAi.broadcastAngerTarget`/`StartHuntingHoglin` : la chasse
    /// lancée est propagée aux adultes proches et `HUNTED_RECENTLY` aux
    /// adultes visibles.
    #[test]
    fn piglin_propage_la_chasse() {
        let mut app = flat_app();
        let p = app.player.unwrap().position;
        let mut rng = 0x55u32;
        let mut a = Mob::new(
            MobKind::Piglin,
            Vector3::new(p.x, p.y, p.z),
            &mut rng,
        );
        let mut b = Mob::new(
            MobKind::Piglin,
            Vector3::new(p.x + 2.0, p.y, p.z),
            &mut rng,
        );
        b.ai.piglin_hunted_recently = 0;
        let hoglin = crate::entity::mob::PiglinTarget {
            index: 2,
            position: Vector3::new(p.x + 4.0, p.y, p.z),
            width: 1.4,
            velocity: Vector3::new(0.0, 0.0, 0.0),
            on_ground: true,
            knockback_resistance: 0.0,
        };
        a.ai.piglin_nearby_adult_piglins = vec![1];
        a.ai.piglin_visible_adult_piglins = vec![1];
        a.ai.piglin_hunt_broadcast = Some(hoglin);
        app.mobs.push(a);
        app.mobs.push(b);
        app.apply_piglin_hunt_broadcasts();
        assert_eq!(
            app.mobs[1].ai.piglin_hunt_target.map(|t| t.index),
            Some(2)
        );
        assert!(
            (crate::entity::mob::PIGLIN_HUNT_COOLDOWN_MIN
                ..crate::entity::mob::PIGLIN_HUNT_COOLDOWN_MIN
                    + crate::entity::mob::PIGLIN_HUNT_COOLDOWN_SAMPLE)
                .contains(&app.mobs[1].ai.piglin_hunted_recently)
        );
    }

    /// `PiglinAi.pickUpItem` via `update_mobs` : un lingot d'or au sol à
    /// portée passe en main secondaire (admiration 120 ticks).
    #[test]
    fn piglin_ramasse_un_lingot_au_sol() {
        assert!(crate::minecraft_data::init(), "données requises");
        let mut app = flat_app();
        let p = app.player.unwrap().position;
        let mut rng = 0x77u32;
        let mut piglin = Mob::new(
            MobKind::Piglin,
            Vector3::new(p.x + 1.5, p.y, p.z),
            &mut rng,
        );
        piglin.ai.piglin_offhand = None;
        piglin.ai.piglin_admiring_ticks = 0;
        piglin.ai.piglin_inventory = vec![crate::inventory::ItemStack::EMPTY; 8];
        app.mobs.push(piglin);
        let gold = crate::minecraft_data::item_id_by_name("gold_ingot").unwrap() as u16;
        let mut ent = ItemEntity::spawn_item(
            gold,
            crate::app::gameplay::item_render_block("gold_ingot"),
            2,
            (p.x + 1.5).floor() as i32,
            p.y.floor() as i32,
            p.z.floor() as i32,
            &mut rng,
        );
        ent.position = Vector3::new(p.x + 1.5, p.y, p.z);
        ent.pickup_delay = 0;
        app.items.push(ent);
        app.piglin_pickup_items();
        assert_eq!(app.mobs[0].ai.piglin_offhand, Some(gold));
        assert_eq!(
            app.mobs[0].ai.piglin_admiring_ticks,
            crate::entity::mob::PIGLIN_ADMIRE_DURATION
        );
        assert_eq!(app.items[0].count, 1, "un lingot pris sur deux");
    }

    /// `thrown_item_picked_up_by_entity` : un lingot jeté par le joueur et
    /// ramassé par un Piglin adulte (sans armure d'or) débloque
    /// `nether/distract_piglin`.
    #[test]
    fn piglin_ramasse_lingot_du_joueur_debloque_distract_piglin() {
        assert!(crate::minecraft_data::init(), "données requises");
        let mut app = flat_app();
        let p = app.player.unwrap().position;
        let mut rng = 0x99u32;
        let mut piglin = Mob::new(
            MobKind::Piglin,
            Vector3::new(p.x + 1.5, p.y, p.z),
            &mut rng,
        );
        piglin.ai.piglin_offhand = None;
        piglin.ai.piglin_admiring_ticks = 0;
        piglin.ai.piglin_inventory = vec![crate::inventory::ItemStack::EMPTY; 8];
        app.mobs.push(piglin);
        assert!(!app.advancement_done("nether/distract_piglin"));
        let gold = crate::minecraft_data::item_id_by_name("gold_ingot").unwrap() as u16;
        let mut ent = ItemEntity::spawn_item(
            gold,
            crate::app::gameplay::item_render_block("gold_ingot"),
            1,
            (p.x + 1.5).floor() as i32,
            p.y.floor() as i32,
            p.z.floor() as i32,
            &mut rng,
        );
        ent.position = Vector3::new(p.x + 1.5, p.y, p.z);
        ent.pickup_delay = 0;
        ent.owner = Some(crate::entity::ItemOwner::Player);
        app.items.push(ent);
        app.piglin_pickup_items();
        assert_eq!(app.mobs[0].ai.piglin_offhand, Some(gold));
        assert!(
            app.advancement_done("nether/distract_piglin"),
            "distract_piglin : piglin adulte a ramassé un item d'or jeté par le joueur"
        );

        // Un lingot non jeté par le joueur (butin au sol) ne déclenche rien.
        let mut app2 = flat_app();
        let mut piglin2 = Mob::new(
            MobKind::Piglin,
            Vector3::new(p.x + 1.5, p.y, p.z),
            &mut rng,
        );
        piglin2.ai.piglin_offhand = None;
        piglin2.ai.piglin_admiring_ticks = 0;
        piglin2.ai.piglin_inventory = vec![crate::inventory::ItemStack::EMPTY; 8];
        app2.mobs.push(piglin2);
        let mut ent2 = ItemEntity::spawn_item(
            gold,
            crate::app::gameplay::item_render_block("gold_ingot"),
            1,
            (p.x + 1.5).floor() as i32,
            p.y.floor() as i32,
            p.z.floor() as i32,
            &mut rng,
        );
        ent2.position = Vector3::new(p.x + 1.5, p.y, p.z);
        ent2.pickup_delay = 0;
        app2.items.push(ent2);
        app2.piglin_pickup_items();
        assert!(!app2.advancement_done("nether/distract_piglin"));
    }

    /// Spawns de structures : entités et cadre à élytre drainés du `World`,
    /// instanciés par l'app, persistants (UUID), puis dédupliqués au
    /// rechargement (mêmes positions déjà présentes).
    #[test]
    fn structures_spawn_entites_et_elytre_depuis_les_chunks() {
        assert!(crate::minecraft_data::init(), "données requises");
        let mut app = flat_app();
        app.mobs.clear();
        app.worlds.decorations.clear();
        let key = (50, 50);
        let base = (800i32, 64i32, 800i32);
        let mut chunk = crate::world::chunk::Chunk::new(key.0, key.1);
        let kinds = [
            "witch",
            "cat",
            "evoker",
            "vindicator",
            "shulker",
            "guardian",
            "elder_guardian",
        ];
        for (i, kind) in kinds.iter().enumerate() {
            chunk
                .structure_entity_spawns
                .push(((base.0 + i as i32, base.1, base.2), kind));
        }
        chunk
            .structure_item_spawns
            .push(((base.0 + 20, base.1, base.2), "elytra", "west"));
        {
            let mut world = app.world.lock().unwrap();
            world.drain_pending_structure_entity_spawns();
            world.drain_pending_structure_item_spawns();
            world.chunks.insert(key, Arc::new(Mutex::new(chunk)));
            world.collect_structure_spawns(key);
        }
        app.mobs.clear();
        app.worlds.decorations.clear();
        let created = app.spawn_pending_structure_entities();
        assert_eq!(created, kinds.len() + 1, "7 mobs + cadre à élytre");
        for (i, kind_name) in kinds.iter().enumerate() {
            let kind = MobKind::from_name(kind_name).unwrap();
            let mob = app
                .mobs
                .iter()
                .find(|m| m.kind == kind)
                .unwrap_or_else(|| panic!("mob {kind_name} absent"));
            assert!((mob.position.x - (base.0 + i as i32) as f32 - 0.5).abs() < 1e-4);
            assert!((mob.position.y - base.1 as f32).abs() < 1e-4);
            assert!(mob.java_uuid.is_some(), "mob de structure persistant");
        }
        let elytra = crate::minecraft_data::item_id_by_name("elytra").unwrap() as u16;
        assert!(
            app.worlds.decorations.iter().any(|dec| matches!(
                dec,
                crate::entity::decoration::Decoration::Frame(frame)
                    if frame.tile == [base.0 + 20, base.1, base.2]
                        && frame.direction == crate::world::chunk::Face::West
                        && frame.item.item
                        && frame.item.id == elytra
            )),
            "cadre avec élytre dans le vaisseau"
        );

        // Rechargement : les mêmes spawns rejoués ne créent aucun doublon.
        let mut again = crate::world::chunk::Chunk::new(key.0, key.1);
        for (i, kind) in kinds.iter().enumerate() {
            again
                .structure_entity_spawns
                .push(((base.0 + i as i32, base.1, base.2), kind));
        }
        again
            .structure_item_spawns
            .push(((base.0 + 20, base.1, base.2), "elytra", "west"));
        {
            let mut world = app.world.lock().unwrap();
            world.chunks.insert(key, Arc::new(Mutex::new(again)));
            world.collect_structure_spawns(key);
        }
        assert_eq!(
            app.spawn_pending_structure_entities(),
            0,
            "aucune duplication au rechargement"
        );
        assert_eq!(app.mobs.len(), kinds.len());
        assert_eq!(app.worlds.decorations.len(), 1);
    }

    /// Entités de templates de structures (`StructureTemplate.placeEntities`) :
    /// villageois NBT (type/profession/âge), position exacte, rotation
    /// (`yaw` Java → yaw moteur, pitch), UUID persistant, puis wagonnet de
    /// butin `chest_minecart` (`LootTable`/`LootTableSeed`) ; dédupliqué au
    /// rechargement.
    #[test]
    fn structures_spawn_entites_de_templates_et_wagonnet_de_butin() {
        use crate::entity::registry::MobKind;
        use crate::world::gen::nbt::Tag as GenTag;
        assert!(crate::minecraft_data::init(), "données requises");
        let mut app = flat_app();
        app.mobs.clear();
        app.worlds.minecarts.clear();
        let key = (70, 70);
        let villager = crate::world::gen::structure::StructureEntitySpawn {
            pos: (1110.5, 70.25, 1120.75),
            yaw: 180.0,
            pitch: 5.0,
            id: "villager".to_string(),
            nbt: GenTag::Compound(vec![
                (
                    "id".to_string(),
                    GenTag::String("minecraft:villager".to_string()),
                ),
                (
                    "VillagerData".to_string(),
                    GenTag::Compound(vec![
                        (
                            "type".to_string(),
                            GenTag::String("minecraft:desert".to_string()),
                        ),
                        (
                            "profession".to_string(),
                            GenTag::String("minecraft:nitwit".to_string()),
                        ),
                        ("level".to_string(), GenTag::Int(1)),
                    ]),
                ),
                ("Age".to_string(), GenTag::Int(-100)),
                ("Health".to_string(), GenTag::Float(20.0)),
            ]),
            finalize_spawn: false,
        };
        let cart = crate::world::gen::structure::StructureEntitySpawn {
            pos: (1120.5, 65.5, 1130.5),
            yaw: 0.0,
            pitch: 0.0,
            id: "chest_minecart".to_string(),
            nbt: GenTag::Compound(vec![
                (
                    "id".to_string(),
                    GenTag::String("minecraft:chest_minecart".to_string()),
                ),
                (
                    "LootTable".to_string(),
                    GenTag::String("minecraft:chests/abandoned_mineshaft".to_string()),
                ),
                ("LootTableSeed".to_string(), GenTag::Long(0x1234_5678)),
            ]),
            finalize_spawn: false,
        };
        let mut chunk = crate::world::chunk::Chunk::new(key.0, key.1);
        chunk.structure_template_entity_spawns.push(villager.clone());
        chunk.structure_template_entity_spawns.push(cart.clone());
        {
            let mut world = app.world.lock().unwrap();
            world.chunks.insert(key, Arc::new(Mutex::new(chunk)));
            world.collect_structure_spawns(key);
        }
        let created = app.spawn_pending_structure_entities();
        assert_eq!(created, 2, "villageois + wagonnet");
        let mob = app
            .mobs
            .iter()
            .find(|m| m.kind == MobKind::Villager)
            .expect("villageois du template");
        assert!((mob.position.x - 1110.5).abs() < 1e-4);
        assert!((mob.position.y - 70.25).abs() < 1e-4);
        assert!((mob.position.z - 1120.75).abs() < 1e-4);
        assert!((mob.yaw - 270.0).abs() < 1e-4, "yaw Java 180 → moteur 270");
        assert!((mob.head_pitch - 5.0).abs() < 1e-4);
        assert!(mob.baby, "Age -100 conserve bébé");
        let state = mob.villager.as_ref().expect("état villageois");
        assert_eq!(state.villager_type, "desert", "VillagerData.type");
        assert_eq!(
            state.data.profession,
            crate::minecraft_data::Profession::Nitwit,
            "VillagerData.profession"
        );
        assert!(mob.java_uuid.is_some(), "mob de structure persistant");
        assert_eq!(app.worlds.minecarts.len(), 1, "wagonnet de butin créé");
        let minecart = &app.worlds.minecarts[0];
        assert_eq!(minecart.kind, crate::world::vehicle::MinecartKind::Chest);
        assert_eq!(
            minecart.position,
            Vector3::new(1120.5, 65.5, 1130.5)
        );
        assert_eq!(
            minecart.loot_table.as_deref(),
            Some("chests/abandoned_mineshaft")
        );
        assert_eq!(minecart.loot_table_seed, 0x1234_5678);

        // Rechargement : mêmes spawns rejoués → aucun doublon.
        let mut again = crate::world::chunk::Chunk::new(key.0, key.1);
        again.structure_template_entity_spawns.push(villager);
        again.structure_template_entity_spawns.push(cart);
        {
            let mut world = app.world.lock().unwrap();
            world.chunks.insert(key, Arc::new(Mutex::new(again)));
            world.collect_structure_spawns(key);
        }
        assert_eq!(
            app.spawn_pending_structure_entities(),
            0,
            "aucune duplication au rechargement"
        );
        assert_eq!(app.mobs.len(), 1);
        assert_eq!(app.worlds.minecarts.len(), 1);
    }

    /// Écran / structure block SAVE : `collect_structure_entity_captures`
    /// expose les entités vivantes (mobs/items/cadres) en NBT `Entity.save`.
    /// Templates jigsaw : `finalize_spawn` rejoue `Horse`/`Sheep`/`Cat` et
    /// `Villager.assignProfessionWhenSpawned` ; sans le drapeau, le NBT est
    /// appliqué tel quel.
    #[test]
    fn structures_finalize_spawn_variantes_et_capture_entites() {
        use crate::entity::registry::MobKind;
        use crate::world::gen::nbt::Tag as GenTag;
        use crate::world::gen::structure::StructureEntitySpawn;
        assert!(crate::minecraft_data::init(), "données requises");
        let mut app = App::new();
        app.audio = None;
        app.mobs.clear();
        app.worlds.decorations.clear();
        app.items.clear();
        let key = (90, 90);
        let entity_nbt = |id: &str| {
            GenTag::Compound(vec![(
                "id".to_string(),
                GenTag::String(format!("minecraft:{id}")),
            )])
        };
        let spawn_of = |i: i32, id: &str, nbt: GenTag, finalize: bool| StructureEntitySpawn {
            pos: (1440.5 + i as f64, 70.0, 1440.5),
            yaw: 0.0,
            pitch: 0.0,
            id: id.to_string(),
            nbt,
            finalize_spawn: finalize,
        };
        let villager_nbt = GenTag::Compound(vec![
            (
                "id".to_string(),
                GenTag::String("minecraft:villager".to_string()),
            ),
            (
                "VillagerData".to_string(),
                GenTag::Compound(vec![
                    (
                        "type".to_string(),
                        GenTag::String("minecraft:plains".to_string()),
                    ),
                    (
                        "profession".to_string(),
                        GenTag::String("minecraft:none".to_string()),
                    ),
                    ("level".to_string(), GenTag::Int(1)),
                ]),
            ),
        ]);
        let mut chunk = crate::world::chunk::Chunk::new(key.0, key.1);
        chunk
            .structure_template_entity_spawns
            .push(spawn_of(0, "horse", entity_nbt("horse"), true));
        chunk
            .structure_template_entity_spawns
            .push(spawn_of(1, "sheep", entity_nbt("sheep"), true));
        chunk
            .structure_template_entity_spawns
            .push(spawn_of(2, "cat", entity_nbt("cat"), true));
        chunk
            .structure_template_entity_spawns
            .push(spawn_of(3, "villager", villager_nbt, true));
        chunk
            .structure_template_entity_spawns
            .push(spawn_of(4, "sheep", entity_nbt("sheep"), false));
        {
            let mut world = app.world.lock().unwrap();
            world.chunks.insert(key, std::sync::Arc::new(std::sync::Mutex::new(chunk)));
            world.collect_structure_spawns(key);
        }
        let created = app.spawn_pending_structure_entities();
        assert_eq!(created, 5, "4 entités finalisées + 1 contrôle");
        let horse = app.mobs.iter().find(|m| m.kind == MobKind::Horse).unwrap();
        assert!(horse.variants.horse_color.is_some(), "Horse Variant tiré");
        assert!(
            horse.variants.horse_marking.is_some(),
            "Horse Markings tiré"
        );
        let sheep: Vec<_> = app
            .mobs
            .iter()
            .filter(|m| m.kind == MobKind::Sheep)
            .collect();
        assert_eq!(sheep.len(), 2);
        assert!(
            sheep
                .iter()
                .any(|m| (m.position.x - 1441.5).abs() < 1e-4
                    && m.variants.sheep_color.is_some()),
            "Sheep finalisé : couleur tirée"
        );
        assert!(
            sheep
                .iter()
                .any(|m| (m.position.x - 1444.5).abs() < 1e-4
                    && m.variants.sheep_color.is_none()),
            "Sheep sans finalize : NBT tel quel"
        );
        let cat = app.mobs.iter().find(|m| m.kind == MobKind::Cat).unwrap();
        assert!(cat.variants.cat.is_some(), "Cat robe tirée");
        let villager = app
            .mobs
            .iter()
            .find(|m| m.kind == MobKind::Villager)
            .unwrap();
        assert!(
            villager
                .villager
                .as_ref()
                .expect("état villageois")
                .assign_profession_when_spawned,
            "Villager.finalizeSpawn(STRUCTURE)"
        );

        // Capture `fillFromWorld` : les entités vivantes sont converties en
        // NBT `Entity.save` (id/minecraft:* présents).
        let captures = app.collect_structure_entity_captures();
        assert!(captures.len() >= 5);
        assert!(captures
            .iter()
            .any(|c| c.nbt.string("id") == Some("minecraft:horse")));
        assert!(captures.iter().all(|c| c.nbt.get("UUID").is_some()));
    }

    fn hold_item_for_test(app: &mut App, name: &str, count: u8) -> u16 {
        let id = crate::minecraft_data::item_id_u16(name)
            .unwrap_or_else(|| panic!("item {name}"));
        app.inventory.hotbar_selected = 0;
        app.inventory.slots[0] = ItemStack::new_item(id, count);
        app.inventory.set_meta(0, None);
        id
    }

    fn held_item_for_test(app: &App) -> Option<&'static str> {
        let stack = app.inventory.selected_stack();
        if stack.is_empty() {
            None
        } else if stack.item {
            crate::minecraft_data::item_name_by_id(stack.id as u32)
        } else {
            Some(crate::minecraft_data::block_name(stack.id))
        }
    }

    /// `NameTagItem.interactLivingEntity` : un nametag nommé renomme le mob,
    /// le rend persistant et consomme une unité (même en créatif) ; sans nom,
    /// l'interaction est ignorée.
    #[test]
    fn etiquettes_nom_renomment_et_persistent_le_mob() {
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 0x4321u32;
        app.mobs.push(Mob::new(
            MobKind::Cow,
            Vector3::new(p.x, p.y, p.z + 1.0),
            &mut rng,
        ));
        hold_item_for_test(&mut app, "name_tag", 2);
        let meta = crate::minecraft_data::ItemMeta {
            custom_name: Some("Marguerite".to_string()),
            ..Default::default()
        };
        app.inventory.set_meta(0, Some(meta));
        assert!(app.try_use_item(), "nametag nommé sur vache");
        assert_eq!(app.mobs[0].custom_name.as_deref(), Some("Marguerite"));
        assert!(app.mobs[0].persistence_required);
        assert_eq!(app.inventory.slots[0].count, 1, "une étiquette consommée");

        // En créatif : toujours consommée (Vanilla `shrink(1)` inconditionnel).
        app.game_mode = crate::gamerules::GameMode::Creative;
        assert!(app.try_use_item());
        assert_eq!(app.mobs[0].custom_name.as_deref(), Some("Marguerite"));
        assert!(app.inventory.slots[0].is_empty());

        // Étiquette vierge : PASS, rien n'est consommé.
        hold_item_for_test(&mut app, "name_tag", 1);
        app.inventory.set_meta(0, None);
        assert!(!app.try_use_item());
        assert_eq!(app.inventory.slots[0].count, 1);
    }

    /// `Sheep.mobInteract` (Sheep.java:234-268) : cisailles sur un mouton
    /// adulte non tondu → `sheared=true`, 1..3 laines de sa couleur, son
    /// `entity.sheep.shear`, `GameEvent.SHEAR`, durabilité −1. Mouton déjà
    /// tondu ou bébé → `CONSUME` (clic consommé, aucun effet).
    #[test]
    fn cisailles_tondent_mouton_adulte() {
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 0x5517u32;
        let mut sheep = Mob::new(
            MobKind::Sheep,
            Vector3::new(p.x, p.y, p.z + 1.0),
            &mut rng,
        );
        sheep.variants.sheep_color =
            Some(crate::render::entity::variants::SheepColor::LightBlue);
        sheep.variants.sheep_sheared = Some(false);
        app.mobs.push(sheep);
        hold_item_for_test(&mut app, "shears", 1);

        let before = app.items.len();
        assert!(app.try_use_item(), "tonte : clic consommé");
        assert_eq!(app.mobs[0].variants.sheep_sheared, Some(true));
        assert_eq!(
            app.mobs[0].variants.sheep_color,
            Some(crate::render::entity::variants::SheepColor::LightBlue),
            "couleur conservée"
        );
        let wool_id = crate::minecraft_data::item_id_u16("light_blue_wool").unwrap();
        let drops = &app.items[before..];
        assert!(
            (1..=3).contains(&drops.len()),
            "1 à 3 laines lâchées, obtenu {}",
            drops.len()
        );
        assert!(
            drops.iter().all(|d| d.item_id == wool_id && d.count == 1),
            "chaque drop est 1 laine bleu clair"
        );
        assert_eq!(app.inventory.selected_stack().damage, 1);
        assert_eq!(app.inventory.selected_stack().count, 1, "cisailles gardées");

        // Mouton déjà tondu : `CONSUME`, pas de nouveau drop ni d'usure.
        let before_again = app.items.len();
        assert!(app.try_use_item(), "déjà tondu : CONSUME");
        assert_eq!(app.items.len(), before_again);
        assert_eq!(app.inventory.selected_stack().damage, 1);

        // Couleur par défaut (None → blanc) pour un mouton neuf.
        let mut app2 = combat_app();
        let p2 = app2.player.as_ref().unwrap().position;
        let mut white = Mob::new(
            MobKind::Sheep,
            Vector3::new(p2.x, p2.y, p2.z + 1.0),
            &mut rng,
        );
        white.variants.sheep_color = None;
        white.variants.sheep_sheared = None;
        app2.mobs.push(white);
        hold_item_for_test(&mut app2, "shears", 1);
        assert!(app2.try_use_item());
        let white_wool = crate::minecraft_data::item_id_u16("white_wool").unwrap();
        assert!(
            !app2.items.is_empty()
                && app2.items.iter().all(|d| d.item_id == white_wool)
        );
        assert_eq!(app2.mobs[0].variants.sheep_sheared, Some(true));

        // Mouton bébé : `CONSUME` sans tonte, sans drop, sans usure.
        let mut app3 = combat_app();
        let p3 = app3.player.as_ref().unwrap().position;
        let baby = Mob::new_baby(
            MobKind::Sheep,
            Vector3::new(p3.x, p3.y, p3.z + 1.0),
            &mut rng,
        );
        app3.mobs.push(baby);
        hold_item_for_test(&mut app3, "shears", 1);
        assert!(app3.try_use_item(), "bébé : CONSUME");
        assert_eq!(app3.mobs[0].variants.sheep_sheared, None);
        assert!(app3.items.is_empty());
        assert_eq!(app3.inventory.selected_stack().damage, 0);
    }

    /// `Cow.mobInteract` (Cow.java:74-84) et `MushroomCow.mobInteract`
    /// (MushroomCow.java:80-105) : seau vide sur vache/mooshroom adulte →
    /// `milk_bucket` (createFilledResult), bol sur mooshroom adulte →
    /// `mushroom_stew` sans changer la variante en 1.20.1 ; bébés → PASS.
    #[test]
    fn traite_vache_mooshroom_et_bol() {
        // Vache adulte + seau vide → milk_bucket.
        let mut app = Box::new(combat_app());
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 0xCAFEu32;
        app.mobs.push(Mob::new(
            MobKind::Cow,
            Vector3::new(p.x, p.y, p.z + 1.0),
            &mut rng,
        ));
        hold_item_for_test(&mut app, "bucket", 1);
        assert!(app.try_use_item(), "traite consommée");
        assert_eq!(held_item_for_test(&app), Some("milk_bucket"));
        assert_eq!(app.inventory.selected_stack().count, 1);
        assert!(app.inventory.selected_stack().item);

        // Mooshroom adulte + seau vide → milk_bucket aussi (`super.mobInteract`).
        let mut app = Box::new(combat_app());
        let p = app.player.as_ref().unwrap().position;
        let mut mooshroom = Mob::new(
            MobKind::Mooshroom,
            Vector3::new(p.x, p.y, p.z + 1.0),
            &mut rng,
        );
        mooshroom.variants.mooshroom = Some(crate::entity::mob::MooshroomVariant::Brown);
        app.mobs.push(mooshroom);
        hold_item_for_test(&mut app, "bucket", 1);
        assert!(app.try_use_item(), "traite du mooshroom");
        assert_eq!(held_item_for_test(&app), Some("milk_bucket"));
        assert_eq!(
            app.mobs[0].variants.mooshroom,
            Some(crate::entity::mob::MooshroomVariant::Brown)
        );

        // Bébé vache : pas de traite (`PASS`), seau inchangé.
        let mut app = Box::new(combat_app());
        let p = app.player.as_ref().unwrap().position;
        app.mobs.push(Mob::new_baby(
            MobKind::Cow,
            Vector3::new(p.x, p.y, p.z + 1.0),
            &mut rng,
        ));
        hold_item_for_test(&mut app, "bucket", 1);
        assert!(!app.try_use_item(), "bébé : PASS");
        assert_eq!(held_item_for_test(&app), Some("bucket"));

        // Créatif : le seau reste en main, le `milk_bucket` est ajouté à
        // l'inventaire (`ItemUtils.createFilledResult` + `instabuild`).
        let mut app = Box::new(combat_app());
        app.game_mode = crate::gamerules::GameMode::Creative;
        let p = app.player.as_ref().unwrap().position;
        app.mobs.push(Mob::new(
            MobKind::Cow,
            Vector3::new(p.x, p.y, p.z + 1.0),
            &mut rng,
        ));
        hold_item_for_test(&mut app, "bucket", 1);
        assert!(app.try_use_item());
        assert_eq!(held_item_for_test(&app), Some("bucket"));
        let milk_id = crate::minecraft_data::item_id_u16("milk_bucket").unwrap();
        assert!(app
            .inventory
            .slots
            .iter()
            .any(|s| s.item && s.id == milk_id && s.count == 1));

        // Mooshroom adulte + bol → mushroom_stew, variante inchangée.
        let mut app = Box::new(combat_app());
        let p = app.player.as_ref().unwrap().position;
        let mut mooshroom = Mob::new(
            MobKind::Mooshroom,
            Vector3::new(p.x, p.y, p.z + 1.0),
            &mut rng,
        );
        mooshroom.variants.mooshroom = Some(crate::entity::mob::MooshroomVariant::Brown);
        app.mobs.push(mooshroom);
        hold_item_for_test(&mut app, "bowl", 1);
        assert!(app.try_use_item(), "bol sur mooshroom");
        assert_eq!(held_item_for_test(&app), Some("mushroom_stew"));
        assert_eq!(app.inventory.selected_stack().count, 1);
        assert_eq!(
            app.mobs[0].variants.mooshroom,
            Some(crate::entity::mob::MooshroomVariant::Brown),
            "MushroomCow 1.20.1 ne change pas la variante au bol"
        );

        // Bébé mooshroom + bol : PASS, bol inchangé.
        let mut app = Box::new(combat_app());
        let p = app.player.as_ref().unwrap().position;
        app.mobs.push(Mob::new_baby(
            MobKind::Mooshroom,
            Vector3::new(p.x, p.y, p.z + 1.0),
            &mut rng,
        ));
        hold_item_for_test(&mut app, "bowl", 1);
        assert!(!app.try_use_item(), "bébé mooshroom : PASS");
        assert_eq!(held_item_for_test(&app), Some("bowl"));

        // Vache ordinaire + bol : PASS (pas de ragoût).
        let mut app = Box::new(combat_app());
        let p = app.player.as_ref().unwrap().position;
        app.mobs.push(Mob::new(
            MobKind::Cow,
            Vector3::new(p.x, p.y, p.z + 1.0),
            &mut rng,
        ));
        hold_item_for_test(&mut app, "bowl", 1);
        assert!(!app.try_use_item(), "vache + bol : PASS");
        assert_eq!(held_item_for_test(&app), Some("bowl"));
    }

    /// Vache champignon brune : fleur (`#small_flowers`) → effet mémorisé
    /// (`EffectId`/`EffectDuration`), particules `EFFECT`/`SMOKE`, ragoût
    /// suspect au bol ; cisailles sur mooshroom et golem de neige.
    #[test]
    fn fleurs_mooshroom_brune_ragoût_suspect_et_tonte_etendue() {
        use crate::entity::mob::{MooshroomVariant, MobParticleKind};
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 0x4200u32;
        let mut moo = Mob::new(
            MobKind::Mooshroom,
            Vector3::new(p.x, p.y, p.z + 1.0),
            &mut rng,
        );
        moo.variants.mooshroom = Some(MooshroomVariant::Brown);
        app.mobs.push(moo);

        // Coquelicot (id MobEffect 16, 5 s = 100 ticks) : consommé, 4 EFFECT.
        hold_item_for_test(&mut app, "poppy", 2);
        assert!(app.try_use_item(), "fleur donnée à la mooshroom brune");
        assert_eq!(app.inventory.selected_stack().count, 1, "une fleur consommée");
        assert_eq!(app.mobs[0].variants.mooshroom_effect_id, Some(16));
        assert_eq!(app.mobs[0].variants.mooshroom_effect_duration, 100);
        assert_eq!(app.mobs[0].pending_particles.len(), 4);
        assert!(app.mobs[0]
            .pending_particles
            .iter()
            .all(|pt| pt.kind == MobParticleKind::EntityEffect
                && (pt.position.y - (p.y + 0.5)).abs() < 1e-5
                && pt.velocity.x == 0.0
                && pt.velocity.z == 0.0
                && pt.velocity.y >= 0.0
                && pt.velocity.y < 0.2));

        // Effet déjà mémorisé : 2 SMOKE, fleur non consommée, succès.
        hold_item_for_test(&mut app, "allium", 1);
        assert!(app.try_use_item(), "fleur sur mooshroom déjà imprégnée");
        assert_eq!(app.inventory.selected_stack().count, 1, "fleur gardée");
        assert_eq!(app.mobs[0].variants.mooshroom_effect_id, Some(16));
        assert_eq!(app.mobs[0].pending_particles.len(), 6);
        assert_eq!(app.mobs[0].pending_particles[4].kind, MobParticleKind::Smoke);
        assert_eq!(app.mobs[0].pending_particles[5].kind, MobParticleKind::Smoke);

        // Bol : ragoût suspect avec `Effects` [(16, 100)], effet vidé.
        hold_item_for_test(&mut app, "bowl", 1);
        assert!(app.try_use_item(), "bol sur mooshroom imprégnée");
        assert_eq!(held_item_for_test(&app), Some("suspicious_stew"));
        let meta = app.inventory.held_meta().expect("métadonnées du ragoût");
        assert_eq!(
            meta.stew_effects,
            vec![crate::minecraft_data::StewEffect {
                effect_id: 16,
                duration: 100,
            }]
        );
        assert_eq!(app.mobs[0].variants.mooshroom_effect_id, None);
        assert_eq!(app.mobs[0].variants.mooshroom_effect_duration, 0);

        // Variante rouge : la fleur est ignorée (PASS), rien n'est consommé.
        let mut app_red = combat_app();
        let p = app_red.player.as_ref().unwrap().position;
        let mut red = Mob::new(
            MobKind::Mooshroom,
            Vector3::new(p.x, p.y, p.z + 1.0),
            &mut rng,
        );
        red.variants.mooshroom = Some(MooshroomVariant::Red);
        app_red.mobs.push(red);
        hold_item_for_test(&mut app_red, "poppy", 1);
        assert!(!app_red.try_use_item(), "mooshroom rouge : PASS");
        assert_eq!(app_red.inventory.selected_stack().count, 1);

        // Cisailles sur mooshroom adulte : vache + 5 champignons bruns.
        let mut app_shear = combat_app();
        let p = app_shear.player.as_ref().unwrap().position;
        let mut brown = Mob::new(
            MobKind::Mooshroom,
            Vector3::new(p.x, p.y, p.z + 1.0),
            &mut rng,
        );
        brown.variants.mooshroom = Some(MooshroomVariant::Brown);
        brown.variants.mooshroom_effect_id = Some(16);
        app_shear.mobs.push(brown);
        hold_item_for_test(&mut app_shear, "shears", 1);
        assert!(app_shear.try_use_item(), "tonte mooshroom");
        assert_eq!(app_shear.mobs[0].kind, MobKind::Cow);
        assert_eq!(app_shear.mobs[0].variants.mooshroom, None);
        assert_eq!(app_shear.mobs[0].variants.mooshroom_effect_id, None);
        assert_eq!(app_shear.items.len(), 5, "5 champignons");
        let brown_mush = crate::minecraft_data::item_id_u16("brown_mushroom").unwrap();
        for it in &app_shear.items {
            assert_eq!(it.item_id, brown_mush);
            assert!((it.position.y - (p.y + 1.4)).abs() < 1e-4, "getY(1.0)");
            assert_eq!(it.pickup_delay, 0, "new ItemEntity sans délai");
        }
        assert_eq!(app_shear.inventory.selected_stack().damage, 1);

        // Bébé mooshroom : `PASS` (bien que `super.mobInteract`), pas d'usure.
        let mut app_baby = combat_app();
        let p = app_baby.player.as_ref().unwrap().position;
        app_baby.mobs.push(Mob::new_baby(
            MobKind::Mooshroom,
            Vector3::new(p.x, p.y, p.z + 1.0),
            &mut rng,
        ));
        hold_item_for_test(&mut app_baby, "shears", 1);
        assert!(!app_baby.try_use_item(), "bébé mooshroom : PASS");
        assert!(app_baby.items.is_empty());
        assert_eq!(app_baby.inventory.selected_stack().damage, 0);

        // Golem de neige : citrouille retirée puis lâchée à y + 1.7.
        let mut app_golem = combat_app();
        let p = app_golem.player.as_ref().unwrap().position;
        app_golem.mobs.push(Mob::new(
            MobKind::SnowGolem,
            Vector3::new(p.x, p.y, p.z + 1.0),
            &mut rng,
        ));
        hold_item_for_test(&mut app_golem, "shears", 1);
        assert!(app_golem.try_use_item(), "tonte golem de neige");
        assert_eq!(app_golem.mobs[0].variants.snow_golem_pumpkin, Some(false));
        assert_eq!(app_golem.items.len(), 1);
        let pumpkin = crate::minecraft_data::item_id_u16("carved_pumpkin").unwrap();
        assert_eq!(app_golem.items[0].item_id, pumpkin);
        assert!((app_golem.items[0].position.y - (p.y + 1.7)).abs() < 1e-4);
        assert_eq!(
            app_golem.items[0].pickup_delay,
            crate::entity::DEFAULT_PICKUP_DELAY
        );
        assert_eq!(app_golem.inventory.selected_stack().damage, 1);
        // Déjà tondu : PASS, cisailles intactes, aucun nouveau drop.
        assert!(!app_golem.try_use_item());
        assert_eq!(app_golem.items.len(), 1);
        assert_eq!(app_golem.inventory.selected_stack().damage, 1);
    }

    /// Division des slimes/magma cubes (`Slime.remove`) : `size > 1` laisse
    /// 2..=4 enfants de taille `size/2`, PV `size²`, sans dupliquer XP/butin ;
    /// un slime de taille 1 ne se divise pas et lâche sa slimeball.
    #[test]
    fn division_slime_et_magma_cube_a_la_mort() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let orb_total =
            || crate::entity::xp_orb::with_xp_orbs(|l| l.iter().map(|o| o.value).sum::<i32>());
        let slime_ball = drops::item_id("slime_ball").unwrap();

        let mut app = combat_app();
        crate::entity::xp_orb::clear_xp_orbs();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 0x5111_0001u32;
        let mut slime = Mob::new(MobKind::Slime, Vector3::new(p.x + 6.0, p.y, p.z), &mut rng);
        slime.set_slime_size(4, true);
        let parent_pos = slime.position;
        assert!(slime.hurt(10_000.0));
        app.mobs.push(slime);
        // Premier tick : butin/XP du parent (taille 4 = aucun drop de slimeball).
        app.update_mobs();
        assert_eq!(orb_total(), 4, "slime taille 4 : 4 XP");
        assert!(
            app.items.iter().all(|it| it.item_id != slime_ball),
            "un gros slime ne droppe pas de slimeball"
        );
        // 19 ticks restants : retrait à deathTime == 20 + division.
        for _ in 0..19 {
            app.update_mobs();
        }
        assert_eq!(orb_total(), 4, "la division ne duplique pas l'XP");
        assert!(
            (2..=4).contains(&app.mobs.len()),
            "2 à 4 enfants slimes : {}",
            app.mobs.len()
        );
        for child in &app.mobs {
            assert_eq!(child.kind, MobKind::Slime);
            assert_eq!(child.size, 2);
            assert_eq!(child.health, 4.0);
            assert_eq!(child.max_health(), 4.0);
            assert!(
                child.velocity.x.abs() < 1e-6
                    && child.velocity.y.abs() < 1e-6
                    && child.velocity.z.abs() < 1e-6,
                "vitesse initiale nulle"
            );
            assert!(((child.position.x - parent_pos.x).abs() - 0.5).abs() < 1e-5);
            assert!(((child.position.z - parent_pos.z).abs() - 0.5).abs() < 1e-5);
            assert!((child.position.y - (parent_pos.y + 0.5)).abs() < 1e-5);
        }
        // Un enfant tué plus tard donne son propre XP (taille 2).
        let before = orb_total();
        let mut child = app.mobs.remove(0);
        assert_eq!(child.size, 2);
        assert!(child.hurt(10_000.0));
        app.mobs.push(child);
        app.update_mobs();
        assert_eq!(orb_total(), before + 2, "petit slime : 2 XP plus tard");

        // Slime taille 1 : pas de division, et slimeball éventuelle (0-2).
        let mut app = combat_app();
        crate::entity::xp_orb::clear_xp_orbs();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 0x5111_0002u32;
        let mut tiny = Mob::new(MobKind::Slime, Vector3::new(p.x + 6.0, p.y, p.z), &mut rng);
        tiny.set_slime_size(1, true);
        assert_eq!(tiny.max_health(), 1.0);
        assert!(tiny.hurt(10_000.0));
        app.mobs.push(tiny);
        for _ in 0..20 {
            app.update_mobs();
        }
        assert!(app.mobs.is_empty(), "un slime taille 1 ne se divise pas");
        assert_eq!(orb_total(), 1, "slime taille 1 : 1 XP");

        // Magma cube taille 2 → enfants taille 1 de type MagmaCube.
        let mut app = combat_app();
        crate::entity::xp_orb::clear_xp_orbs();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 0x5111_0003u32;
        let mut cube =
            Mob::new(MobKind::MagmaCube, Vector3::new(p.x + 6.0, p.y, p.z), &mut rng);
        cube.set_slime_size(2, true);
        assert!(cube.hurt(10_000.0));
        app.mobs.push(cube);
        for _ in 0..20 {
            app.update_mobs();
        }
        assert_eq!(orb_total(), 2, "magma cube taille 2 : 2 XP");
        assert!((2..=4).contains(&app.mobs.len()));
        for child in &app.mobs {
            assert_eq!(child.kind, MobKind::MagmaCube);
            assert_eq!(child.size, 1);
            assert_eq!(child.health, 1.0);
            assert_eq!(child.max_health(), 1.0);
        }
    }

    /// Coup de langue de grenouille (`pending_mob_attack` → `hurt_from_frog`)
    /// : un magma cube tué par une grenouille froide lâche un
    /// `verdant_froglight` (variante portée par la grenouille attaquante).
    #[test]
    fn langue_de_grenouille_donne_le_froglight_de_sa_variante() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 0xF409_0001u32;
        let mut frog = Mob::new(
            MobKind::Frog,
            Vector3::new(p.x + 6.0, p.y, p.z),
            &mut rng,
        );
        frog.frog.as_mut().unwrap().variant = drops::FrogVariant::Cold;
        let mut cube = Mob::new(
            MobKind::MagmaCube,
            Vector3::new(p.x + 4.0, p.y, p.z),
            &mut rng,
        );
        cube.set_slime_size(1, true);
        cube.health = 1.0;
        frog.ai.pending_mob_attack = Some(crate::entity::mob::MobAttack {
            target: 1,
            damage: 10.0,
            knockback: Vector3::new(0.0, 0.0, 0.0),
            poison_ticks: 0,
        });
        app.mobs.push(frog);
        app.mobs.push(cube);
        app.update_mobs();
        let verdant = drops::item_id("verdant_froglight").unwrap();
        assert!(app
            .items
            .iter()
            .any(|it| it.item_id == verdant && it.count == 1));
    }

    /// Intégration du contexte de mort dans `app::mobs` : disques de creeper
    /// (squelette vs joueur), tête par creeper chargé, explosion sans butin.
    #[test]
    fn butin_creeper_contexte_tueur_et_explosion() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let disc_ids: Vec<u16> = drops::CREEPER_DROP_MUSIC_DISCS
            .iter()
            .map(|n| drops::item_id(n).unwrap())
            .collect();
        let head = drops::item_id("creeper_head").unwrap();
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 0xC2EE_1001u32;

        // Tué par une flèche de squelette → un disque.
        let mut creeper = Mob::new(MobKind::Creeper, Vector3::new(p.x + 6.0, p.y, p.z), &mut rng);
        creeper.powered = true; // le JSON 1.20.1 n'exige pas powered
        assert!(creeper.hurt_from_mob_projectile(10_000.0, MobKind::Skeleton));
        app.mobs.push(creeper);
        app.update_mobs();
        assert_eq!(
            app.items
                .iter()
                .filter(|it| disc_ids.contains(&it.item_id))
                .count(),
            1,
            "creeper tué par un squelette : un disque"
        );
        app.mobs.clear();
        app.items.clear();

        // Tué par le joueur → pas de disque.
        let mut creeper = Mob::new(MobKind::Creeper, Vector3::new(p.x + 6.0, p.y, p.z), &mut rng);
        assert!(creeper.hurt_from_player(10_000.0));
        app.mobs.push(creeper);
        app.update_mobs();
        assert!(app.items.iter().all(|it| !disc_ids.contains(&it.item_id)));
        app.mobs.clear();
        app.items.clear();

        // Creeper chargé → tête de creeper.
        let mut creeper = Mob::new(MobKind::Creeper, Vector3::new(p.x + 6.0, p.y, p.z), &mut rng);
        assert!(creeper.hurt_from_charged_creeper(10_000.0));
        app.mobs.push(creeper);
        app.update_mobs();
        assert!(app.items.iter().any(|it| it.item_id == head && it.count == 1));
        app.mobs.clear();
        app.items.clear();

        // Creeper qui explose (`explodeCreeper` → discard) : ni butin ni XP.
        crate::entity::xp_orb::clear_xp_orbs();
        let mut creeper = Mob::new(MobKind::Creeper, Vector3::new(p.x + 6.0, p.y, p.z), &mut rng);
        creeper.health = 0.0;
        creeper.death_time = crate::entity::mob::DEATH_TICKS;
        creeper.ai.swell = crate::entity::mob::CREEPER_MAX_SWELL;
        app.mobs.push(creeper);
        app.update_mobs();
        assert!(app.items.is_empty(), "explosion : aucun butin");
        assert_eq!(
            crate::entity::xp_orb::with_xp_orbs(|l| l.iter().map(|o| o.value).sum::<i32>()),
            0,
            "explosion : aucune XP"
        );
    }

    /// `Creeper.explodeCreeper` : l'explosion déclenchée par `update_mobs`
    /// détruit les blocs (`mobGriefing`), lâche le butin, publie les dégâts
    /// aux entités (joueur) et crée le nuage persistant si le creeper portait
    /// des effets (`spawnLingeringCloud`).
    #[test]
    fn creeper_explosion_blocs_degats_butin_et_nuage() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::world::block_entity::explosion;
        explosion::clear_pending_entity_damage();
        let _ = explosion::take_explosion_drops();
        let _ = explosion::take_pending_explosion_particles();
        crate::entity::boss::clear_area_effect_clouds();
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 0xC2EE_4001u32;
        // Blocs de pierre à droite du creeper (hors joueur), dans le rayon 3.
        {
            let mut world = app.world.lock().unwrap();
            for x in 11..=13 {
                for y in p.y as i32..=p.y as i32 + 2 {
                    for z in 7..=9 {
                        world.set_block_world(x, y, z, BLOCK_STONE);
                    }
                }
            }
        }
        let mut creeper =
            Mob::new(MobKind::Creeper, Vector3::new(10.5, p.y, 8.5), &mut rng);
        creeper.ai.swell = crate::entity::mob::CREEPER_MAX_SWELL - 1;
        creeper.effects.add(crate::entity::effect::ActiveEffect {
            id: "minecraft:speed".to_string(),
            amplifier: 0,
            duration: 100,
            ambient: false,
            show_particles: true,
            show_icon: true,
        });
        app.mobs.push(creeper);
        app.update_mobs();
        assert!(
            app.mobs.iter().all(|m| m.kind != MobKind::Creeper),
            "le creeper qui explose est retiré"
        );
        {
            let world = app.world.lock().unwrap();
            let remaining = (11..=13)
                .flat_map(|x| {
                    (p.y as i32..=p.y as i32 + 2)
                        .flat_map(move |y| (7..=9).map(move |z| (x, y, z)))
                })
                .filter(|&(x, y, z)| world.get_block_world(x, y, z) != 0)
                .count();
            assert!(remaining < 27, "des blocs de pierre sont détruits : {remaining}/27");
        }
        let damages = explosion::take_pending_entity_damage();
        let player_dmg = damages
            .iter()
            .find(|d| matches!(d.target, explosion::DamageTarget::Player))
            .expect("dégâts au joueur");
        assert!(player_dmg.damage > 0.0, "dégâts d'explosion : {}", player_dmg.damage);
        let drops = explosion::take_explosion_drops();
        assert!(!drops.is_empty(), "butin des blocs détruits");
        let _ = explosion::take_pending_explosion_particles();
        crate::entity::boss::with_area_effect_clouds(|clouds| {
            assert_eq!(clouds.len(), 1, "nuage persistant du creeper");
            let cloud = &clouds[0];
            assert_eq!(cloud.radius(), 2.5);
            assert_eq!(cloud.wait_time(), 10);
            assert_eq!(cloud.duration(), 300);
            assert_eq!(cloud.effects().len(), 1);
            assert_eq!(cloud.effects()[0].id, "minecraft:speed");
        });
        crate::entity::boss::clear_area_effect_clouds();
    }

    /// `Creeper.mobInteract` avec `#minecraft:creeper_igniters` : briquet
    /// (durabilité) et charge de feu (consommée) allument la mèche.
    #[test]
    fn creeper_allumage_briquet_et_charge_de_feu() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 0xC2EE_4002u32;
        let flint = crate::minecraft_data::item_id_by_name("flint_and_steel").unwrap() as u16;
        let charge = crate::minecraft_data::item_id_by_name("fire_charge").unwrap() as u16;
        app.inventory.slots[0] = ItemStack::new_item(flint, 2);
        app.mobs.push(Mob::new(
            MobKind::Creeper,
            Vector3::new(p.x + 1.5, p.y, p.z),
            &mut rng,
        ));
        app.mobs[0].ai.clear_goals();
        assert!(app.try_interact_nearest_mob());
        assert!(app.mobs[0].creeper_ignited, "briquet : mèche allumée");
        assert_eq!(app.inventory.slots[0].count, 2, "briquet conservé");

        app.mobs.clear();
        app.inventory.slots[0] = ItemStack::new_item(charge, 2);
        app.mobs.push(Mob::new(
            MobKind::Creeper,
            Vector3::new(p.x + 1.5, p.y, p.z),
            &mut rng,
        ));
        assert!(app.try_interact_nearest_mob());
        assert!(app.mobs[0].creeper_ignited, "charge de feu : mèche allumée");
        assert_eq!(app.inventory.slots[0].count, 1, "charge de feu consommée");
    }

    /// Intégration mouton (couleur/tonte), tortue (éclair), magma cube
    /// (grenouille) et grand gardien (wet_sponge conditionné joueur).
    #[test]
    fn butin_contexte_mouton_tortue_grenouille_gardien() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 0x5EE9_2001u32;

        // Mouton rouge non tondu : laine rouge + mutton.
        let mut sheep = Mob::new(MobKind::Sheep, Vector3::new(p.x + 6.0, p.y, p.z), &mut rng);
        sheep.variants.sheep_color = Some(crate::render::entity::variants::SheepColor::Red);
        sheep.variants.sheep_sheared = Some(false);
        assert!(sheep.hurt(10_000.0));
        app.mobs.push(sheep);
        app.update_mobs();
        let red_wool = drops::item_id("red_wool").unwrap();
        let mutton = drops::item_id("mutton").unwrap();
        assert!(app.items.iter().any(|it| it.item_id == red_wool));
        assert!(app.items.iter().any(|it| it.item_id == mutton));
        app.mobs.clear();
        app.items.clear();

        // Mouton bleu tondu : pas de laine, mutton seulement.
        let mut sheep = Mob::new(MobKind::Sheep, Vector3::new(p.x + 6.0, p.y, p.z), &mut rng);
        sheep.variants.sheep_color = Some(crate::render::entity::variants::SheepColor::Blue);
        sheep.variants.sheep_sheared = Some(true);
        assert!(sheep.hurt(10_000.0));
        app.mobs.push(sheep);
        app.update_mobs();
        assert!(app
            .items
            .iter()
            .all(|it| it.item_id != drops::item_id("blue_wool").unwrap()));
        assert!(app.items.iter().any(|it| it.item_id == mutton));
        app.mobs.clear();
        app.items.clear();

        // Tortue tuée par un éclair → bol.
        let bowl = drops::item_id("bowl").unwrap();
        let mut turtle = Mob::new(MobKind::Turtle, Vector3::new(p.x + 6.0, p.y, p.z), &mut rng);
        turtle.health = 1.0;
        assert!(turtle.hurt_kind(5.0, crate::entity::mob::DamageKind::Lightning));
        app.mobs.push(turtle);
        app.update_mobs();
        assert_eq!(
            app.items.iter().filter(|it| it.item_id == bowl).count(),
            1,
            "tortue foudroyée : un bol"
        );
        app.mobs.clear();
        app.items.clear();

        // Magma cube tué par une grenouille froide → verdant_froglight.
        let verdant = drops::item_id("verdant_froglight").unwrap();
        let mut cube =
            Mob::new(MobKind::MagmaCube, Vector3::new(p.x + 6.0, p.y, p.z), &mut rng);
        cube.set_slime_size(2, true);
        assert!(cube.hurt_from_frog(10_000.0, drops::FrogVariant::Cold));
        app.mobs.push(cube);
        app.update_mobs();
        assert_eq!(
            app.items
                .iter()
                .filter(|it| it.item_id == verdant && it.count == 1)
                .count(),
            1
        );
        app.mobs.clear();
        app.items.clear();

        // Grand gardien tué hors joueur : pas de wet_sponge ; tué par le
        // joueur : wet_sponge.
        let sponge = drops::item_id("wet_sponge").unwrap();
        let mut elder = Mob::new(
            MobKind::ElderGuardian,
            Vector3::new(p.x + 6.0, p.y, p.z),
            &mut rng,
        );
        assert!(elder.hurt(10_000.0));
        app.mobs.push(elder);
        app.update_mobs();
        assert!(app.items.iter().all(|it| it.item_id != sponge));
        app.mobs.clear();
        app.items.clear();
        let mut elder = Mob::new(
            MobKind::ElderGuardian,
            Vector3::new(p.x + 6.0, p.y, p.z),
            &mut rng,
        );
        assert!(elder.hurt_from_player(10_000.0));
        app.mobs.push(elder);
        app.update_mobs();
        assert!(
            app.items.iter().any(|it| it.item_id == sponge),
            "wet_sponge si tué par le joueur"
        );
    }

    fn seed_for_rand_int(denom: u32, want_zero: bool) -> u32 {
        for seed in 1..100_000u32 {
            let mut r = seed;
            let zero = crate::entity::rand_int(&mut r, denom) == 0;
            if zero == want_zero {
                return seed;
            }
        }
        panic!("graine introuvable");
    }

    /// Interaction clic droit (`try_use_item` → `try_interact_nearest_mob`) :
    /// bonne/mauvaise nourriture, consommation survie/créatif, entrée en love
    /// 600 ticks, bébé nourri (`ageUp` 10 %).
    #[test]
    fn interaction_nourrissage_espece_consommation_et_bebe() {
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 0x2211u32;
        app.mobs.push(Mob::new(
            MobKind::Cow,
            Vector3::new(p.x, p.y, p.z + 1.0),
            &mut rng,
        ));
        hold_item_for_test(&mut app, "wheat", 2);
        assert!(app.try_use_item(), "vache + blé : consommé");
        assert_eq!(app.mobs[0].in_love, breeding::LOVE_TICKS);
        assert_eq!(
            app.mobs[0].love_cause,
            Some(villager::LOCAL_PLAYER_UUID)
        );
        assert_eq!(app.inventory.slots[0].count, 1, "1 blé consommé");
        // Déjà en love : PAS, pas de consommation.
        assert!(!app.try_use_item());
        assert_eq!(app.inventory.slots[0].count, 1);

        // Créatif : pas de consommation mais mise en love.
        let mut app = combat_app();
        app.game_mode = crate::gamerules::GameMode::Creative;
        let p = app.player.as_ref().unwrap().position;
        app.mobs.push(Mob::new(
            MobKind::Sheep,
            Vector3::new(p.x, p.y, p.z + 1.0),
            &mut rng,
        ));
        hold_item_for_test(&mut app, "wheat", 1);
        assert!(app.try_use_item());
        assert_eq!(app.mobs[0].in_love, breeding::LOVE_TICKS);
        assert_eq!(app.inventory.slots[0].count, 1, "créatif : conservé");

        // Mauvaise espèce : blé sur un cochon → PASS sans consommation.
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        app.mobs.push(Mob::new(
            MobKind::Pig,
            Vector3::new(p.x, p.y, p.z + 1.0),
            &mut rng,
        ));
        hold_item_for_test(&mut app, "wheat", 1);
        assert!(!app.try_use_item(), "cochon + blé : PASS");
        assert_eq!(app.inventory.slots[0].count, 1);
        assert_eq!(app.mobs[0].in_love, 0);

        // Bébé vache + blé : consommation et croissance accélérée.
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        app.mobs.push(Mob::new_baby(
            MobKind::Cow,
            Vector3::new(p.x, p.y, p.z + 1.0),
            &mut rng,
        ));
        hold_item_for_test(&mut app, "wheat", 2);
        assert!(app.try_use_item(), "bébé + blé : consommé");
        assert_eq!(app.inventory.slots[0].count, 1);
        assert_eq!(app.mobs[0].in_love, 0);
        assert_eq!(app.mobs[0].baby_age, 24_000 - 2_400);
    }

    /// App : domptage loup au clic droit (`try_use_item`), chat, teinture de
    /// mouton, assise main vide propriétaire.
    #[test]
    fn interaction_app_loup_chat_teinture_et_assise() {
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 0x3301u32;
        let mut wolf = Mob::new(MobKind::Wolf, Vector3::new(p.x, p.y, p.z + 1.0), &mut rng);
        wolf.rng = seed_for_rand_int(3, true);
        app.mobs.push(wolf);
        hold_item_for_test(&mut app, "bone", 1);
        assert!(app.try_use_item(), "os sur loup");
        assert!(app.mobs[0].tame);
        assert_eq!(app.mobs[0].owner, Some(villager::LOCAL_PLAYER_UUID));
        assert!(app.mobs[0].sitting);
        assert_eq!(app.mobs[0].max_health(), 20.0);
        assert_eq!(app.mobs[0].health, 20.0);
        assert!(held_item_for_test(&app).is_none(), "os consommé");
        // Main vide, propriétaire : bascule assis.
        app.inventory.slots[0] = ItemStack::EMPTY;
        assert!(app.try_use_item(), "main vide : bascule assis");
        assert!(!app.mobs[0].sitting);

        // Chat : poisson cru (1/3), dompté + assis.
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        let mut cat = Mob::new(MobKind::Cat, Vector3::new(p.x, p.y, p.z + 1.0), &mut rng);
        cat.rng = seed_for_rand_int(3, true);
        app.mobs.push(cat);
        hold_item_for_test(&mut app, "cod", 1);
        assert!(app.try_use_item(), "poisson sur chat");
        assert!(app.mobs[0].tame);
        assert_eq!(app.mobs[0].owner, Some(villager::LOCAL_PLAYER_UUID));
        assert!(app.mobs[0].sitting);
        assert!(held_item_for_test(&app).is_none());

        // Mouton : teinture en rouge.
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        app.mobs.push(Mob::new(
            MobKind::Sheep,
            Vector3::new(p.x, p.y, p.z + 1.0),
            &mut rng,
        ));
        hold_item_for_test(&mut app, "red_dye", 1);
        assert!(app.try_use_item(), "teinture mouton");
        assert_eq!(
            app.mobs[0].variants.sheep_color,
            Some(crate::render::entity::variants::SheepColor::Red)
        );
        assert!(held_item_for_test(&app).is_none());
    }

    /// Monture sauvage (`AbstractHorse.mobInteract` main vide) : ruade
    /// (`RunAroundLikeCrazyGoal`) → tempérament +5 + éjection, puis domptage
    /// quand `nextInt(maxTemper) < temper`.
    #[test]
    fn equide_sauvage_ruade_puis_domptage() {
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 0x4401u32;
        let mut horse = Mob::new(MobKind::Horse, Vector3::new(p.x, p.y, p.z + 1.0), &mut rng);
        horse.on_ground = true;
        horse.horse_tamed = false;
        app.mobs.push(horse);
        app.inventory.slots[0] = ItemStack::EMPTY;
        assert!(app.try_interact_nearest_mob(), "monte le cheval sauvage");
        assert_eq!(app.player.unwrap().riding, Some(VehicleRef::Horse(0)));

        // Ruade ratée : tirage 1/50 réussi, `nextInt(100) < 0` impossible.
        app.mobs[0].rng = seed_for_rand_int(50, true);
        app.tick_vehicles();
        assert_eq!(app.mobs[0].horse_temper, 5);
        assert!(app.player.unwrap().riding.is_none(), "éjecté");
        assert!(!app.mobs[0].horse_tamed);

        // Remonte, tempérament max : `nextInt(100) < 100` toujours vrai.
        app.mobs[0].horse_temper = 100;
        app.mobs[0].rng = seed_for_rand_int(50, true);
        assert!(app.try_interact_nearest_mob());
        assert_eq!(app.player.unwrap().riding, Some(VehicleRef::Horse(0)));
        app.tick_vehicles();
        assert!(app.mobs[0].horse_tamed);
        assert_eq!(app.mobs[0].horse_owner, Some(villager::LOCAL_PLAYER_UUID));
        assert_eq!(app.player.unwrap().riding, Some(VehicleRef::Horse(0)));
    }

    /// Intégration `update_mobs` des Brains de combat : Zoglin, Hoglin et
    /// PiglinBrute (hooks `assign_brain_contexts` + tick dédié) ciblent et
    /// blessent réellement le joueur.
    #[test]
    fn app_brains_de_combat_blessent_le_joueur() {
        let mut rng = 0x4242u32;
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        app.mobs.push(Mob::new(
            MobKind::Zoglin,
            Vector3::new(p.x + 1.5, p.y, p.z),
            &mut rng,
        ));
        let mut damage = 0.0f32;
        for _ in 0..20 {
            if let Some(d) = app.update_mobs() {
                damage += d;
            }
        }
        assert!(
            (3.0..=8.0).contains(&damage),
            "Zoglin : 3..8 dégâts attendus, reçu {damage}"
        );

        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        app.mobs.push(Mob::new(
            MobKind::Hoglin,
            Vector3::new(p.x + 1.5, p.y, p.z),
            &mut rng,
        ));
        let mut damage = 0.0f32;
        for _ in 0..20 {
            if let Some(d) = app.update_mobs() {
                damage += d;
            }
        }
        assert!(
            (3.0..=8.0).contains(&damage),
            "Hoglin : 3..8 dégâts attendus, reçu {damage}"
        );

        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        app.mobs.push(Mob::new(
            MobKind::PiglinBrute,
            Vector3::new(p.x + 1.1, p.y, p.z),
            &mut rng,
        ));
        let mut damage = 0.0f32;
        for _ in 0..20 {
            if let Some(d) = app.update_mobs() {
                damage += d;
            }
        }
        assert!(
            (damage - 13.0).abs() < 1e-4,
            "PiglinBrute : 13 dégâts attendus (7 + hache en or), reçu {damage}"
        );
    }

    // ── Projectiles portés (lama, shulker, gardien), poison, dragon ────────

    /// `DragonFireball` : physique Vanilla `AbstractHurlingProjectile`
    /// (`power = 0.1`, inertie `0.95`), premier tick sans déplacement
    /// (`v_0 = 0`), puis `v_1 = 0.095`, `v_2 = 0.18525` ; `onHit` sur un bloc →
    /// `AreaEffectCloud` (`dragon_fireball_cloud`) et retrait du projectile.
    #[test]
    fn dragon_fireball_physique_vanilla_et_nuage_a_l_impact() {
        use crate::entity::boss::{clear_area_effect_clouds, with_area_effect_clouds};
        clear_area_effect_clouds();
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        let start = Vector3::new(p.x + 20.0, p.y + 1.0, p.z);
        app.worlds.boss_projectiles.push(crate::BossProjectileRuntime {
            kind: BossProjectile::DragonFireball,
            position: start,
            prev_position: start,
            direction: Vector3::new(1.0, 0.0, 0.0),
            velocity: Vector3::new(0.0, 0.0, 0.0),
            life: BOSS_PROJECTILE_LIFE,
        });
        app.tick_bosses();
        let pos1 = app.worlds.boss_projectiles[0].position;
        assert!((pos1 - start).magnitude() < 1e-5, "tick 1 : v_0 = 0");
        app.tick_bosses();
        let pos2 = app.worlds.boss_projectiles[0].position;
        assert!((pos2.x - (start.x + 0.095)).abs() < 1e-4, "tick 2 : v_1");
        app.tick_bosses();
        let pos3 = app.worlds.boss_projectiles[0].position;
        assert!(
            (pos3.x - (start.x + 0.095 + 0.18525)).abs() < 1e-4,
            "tick 3 : v_2 = (0.095 + 0.1) × 0.95"
        );
        assert_eq!(
            app.worlds.boss_projectiles[0].prev_position, pos2,
            "prev_position suit le tick précédent (rendu interpolé)"
        );

        // Impact sur un bloc : nuage de souffle créé, projectile retiré.
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        let start = Vector3::new(p.x + 20.0, p.y + 1.0, p.z);
        {
            let mut world = app.world.lock().unwrap();
            world.set_block_world(
                start.x.floor() as i32 + 2,
                start.y.floor() as i32,
                start.z.floor() as i32,
                BLOCK_STONE,
            );
        }
        app.worlds.boss_projectiles.push(crate::BossProjectileRuntime {
            kind: BossProjectile::DragonFireball,
            position: start,
            prev_position: start,
            direction: Vector3::new(1.0, 0.0, 0.0),
            velocity: Vector3::new(0.0, 0.0, 0.0),
            life: BOSS_PROJECTILE_LIFE,
        });
        for _ in 0..80 {
            app.tick_bosses();
            if app.worlds.boss_projectiles.is_empty() {
                break;
            }
        }
        assert!(
            app.worlds.boss_projectiles.is_empty(),
            "DragonFireball.onHit retire la boule"
        );
        assert_eq!(
            with_area_effect_clouds(|clouds| clouds.len()),
            1,
            "AreaEffectCloud de DragonFireball.onHit"
        );
        clear_area_effect_clouds();
    }

    /// `WitherSkull` : `AbstractHurtingProjectile` (`v_0 = 0`, accélération
    /// `direction × 0.1`, inertie 0.95 ; 0.73 pour le crâne bleu dangereux),
    /// puis explosion de rayon 1.0 sur impact bloc/joueur.
    #[test]
    fn wither_skulls_physique_inertie_et_explosion_aux_impacts() {
        use crate::world::block_entity::explosion::{
            clear_explosion_drops, clear_pending_entity_damage, clear_targets,
        };
        clear_targets();
        clear_pending_entity_damage();
        clear_explosion_drops();
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        let start = Vector3::new(p.x + 30.0, p.y + 15.0, p.z);
        for (kind, inertia) in [
            (BossProjectile::WitherSkull, 0.95f32),
            (BossProjectile::BlueWitherSkull, 0.73f32),
        ] {
            app.worlds.boss_projectiles.clear();
            app.worlds.boss_projectiles.push(crate::BossProjectileRuntime {
                kind,
                position: start,
                prev_position: start,
                direction: Vector3::new(1.0, 0.0, 0.0),
                velocity: Vector3::new(0.0, 0.0, 0.0),
                life: BOSS_PROJECTILE_LIFE,
            });
            app.tick_bosses();
            assert!(
                (app.worlds.boss_projectiles[0].position - start).magnitude() < 1e-5,
                "{kind:?} : tick 1 sans déplacement (v_0 = 0)"
            );
            let v1 = 0.1 * inertia;
            assert!(
                (app.worlds.boss_projectiles[0].velocity.x - v1).abs() < 1e-6,
                "{kind:?} : v_1 = 0.1 × inertie"
            );
            app.tick_bosses();
            let pos2 = app.worlds.boss_projectiles[0].position;
            assert!(
                (pos2.x - (start.x + v1)).abs() < 1e-5,
                "{kind:?} : tick 2 avance de v_1"
            );
            let v2 = (v1 + 0.1) * inertia;
            assert!(
                (app.worlds.boss_projectiles[0].velocity.x - v2).abs() < 1e-5,
                "{kind:?} : v_2 = (v_1 + 0.1) × inertie"
            );
        }
    }

    /// `WitherSkull.onHit` : impact bloc → explosion rayon 1.0 à la position
    /// courante, blocs détruits sous `mobGriefing`, conservés sinon, et
    /// `wither_immune` (bedrock) jamais cassé.
    #[test]
    fn wither_skull_detruit_les_blocs_a_l_impact_et_respecte_les_regles() {
        use crate::world::block_entity::explosion::{
            clear_explosion_drops, clear_pending_entity_damage, clear_targets,
        };
        clear_targets();
        clear_pending_entity_damage();
        clear_explosion_drops();
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        let bx = (p.x + 20.0).floor() as i32;
        let by = p.y.floor() as i32 + 1;
        let bz = p.z.floor() as i32;
        let start = Vector3::new(bx as f32 - 0.05, by as f32 + 0.5, bz as f32 + 0.5);
        let dirt = crate::minecraft_data::id_by_name("dirt").unwrap();
        let bedrock = crate::minecraft_data::id_by_name("bedrock").unwrap();

        let mut launch = |app: &mut App| {
            app.worlds.boss_projectiles.clear();
            app.worlds.boss_projectiles.push(crate::BossProjectileRuntime {
                kind: BossProjectile::WitherSkull,
                position: start,
                prev_position: start,
                direction: Vector3::new(1.0, 0.0, 0.0),
                velocity: Vector3::new(0.0, 0.0, 0.0),
                life: BOSS_PROJECTILE_LIFE,
            });
            for _ in 0..2 {
                app.tick_bosses();
            }
        };

        // `mobGriefing` actif : le bloc de terre touché est détruit.
        app.game_rules.set("mobGriefing", 1);
        app.world
            .lock()
            .unwrap()
            .set_block_world(bx, by, bz, dirt);
        launch(&mut app);
        assert!(app.worlds.boss_projectiles.is_empty(), "projectile consommé");
        assert_eq!(
            app.world.lock().unwrap().get_block_world(bx, by, bz),
            0,
            "explosion du crâne : dirt détruit"
        );
        assert!(
            crate::world::block_entity::explosion::take_explosion_drops()
                .iter()
                .any(|d| d.pos == (bx, by, bz)),
            "butin du bloc détruit"
        );
        clear_explosion_drops();

        // `mobGriefing = 0` (`ExplosionInteraction.MOB` → KEEP) : le bloc
        // survit, l'explosion a bien lieu (projectile consommé).
        app.game_rules.set("mobGriefing", 0);
        app.world
            .lock()
            .unwrap()
            .set_block_world(bx, by, bz, dirt);
        launch(&mut app);
        assert!(app.worlds.boss_projectiles.is_empty());
        assert_eq!(
            app.world.lock().unwrap().get_block_world(bx, by, bz),
            dirt,
            "mobGriefing=0 : bloc conservé"
        );

        // Bloc `wither_immune` : touché par le crâne mais jamais détruit.
        app.game_rules.set("mobGriefing", 1);
        app.world
            .lock()
            .unwrap()
            .set_block_world(bx, by, bz, bedrock);
        launch(&mut app);
        assert!(app.worlds.boss_projectiles.is_empty());
        assert_eq!(
            app.world.lock().unwrap().get_block_world(bx, by, bz),
            bedrock,
            "bedrock wither_immune : conservé"
        );
        clear_targets();
        clear_pending_entity_damage();
        clear_explosion_drops();
    }

    /// Application côté app du Poison de `CaveSpider.doHurtTarget` : le
    /// drapeau du tick mobile ajoute `minecraft:poison` amplificateur 0 au
    /// joueur (7 s = 140 ticks en Normal).
    #[test]
    fn app_araignee_des_cavernes_applique_le_poison() {
        let mut app = combat_app();
        app.worlds.difficulty = 2; // Normal (7 s de Poison)
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 0x5101u32;
        app.mobs.push(Mob::new(
            MobKind::CaveSpider,
            Vector3::new(p.x - 0.8, p.y, p.z),
            &mut rng,
        ));
        app.update_mobs();
        let effect = app
            .worlds
            .effects
            .get("minecraft:poison")
            .expect("Poison de l'araignée des cavernes");
        assert_eq!(effect.amplifier, 0);
        assert_eq!(effect.duration, 140, "7 s en Normal");
    }

    /// Application côté app de `Pufferfish` : gonflé (état 2), il pique le
    /// joueur (dégâts renvoyés, Poison 60×i = 120 ticks ampli 0) et les mobs
    /// terrestres à portée (1+i dégâts + Poison 60×i via `MobAttack`).
    #[test]
    fn app_poisson_globe_pique_et_empoisonne() {
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 0x5210u32;
        let mut puffer = Mob::new(
            MobKind::Pufferfish,
            Vector3::new(p.x + 0.3, p.y, p.z),
            &mut rng,
        );
        puffer.puffer.as_mut().unwrap().puff_state = 2;
        app.mobs.push(puffer);
        app.mobs.push(Mob::new(
            MobKind::Cow,
            Vector3::new(p.x + 0.9, p.y, p.z),
            &mut rng,
        ));
        let dmg = app.update_mobs().unwrap_or(0.0);
        assert!(dmg >= 3.0, "3 dégâts au joueur (1 + état 2), reçu {dmg}");
        let poison = app
            .worlds
            .effects
            .get("minecraft:poison")
            .expect("Poison du poisson-globe au joueur");
        assert_eq!(poison.amplifier, 0);
        assert_eq!(poison.duration, 120);
        let cow = app.mobs.iter().find(|m| m.kind == MobKind::Cow).unwrap();
        assert!(cow.health < cow.max_health(), "la vache est piquée");
        let cow_poison = cow.effects.get("minecraft:poison").expect("Poison sur la vache");
        assert_eq!(cow_poison.duration, 120);
    }

    /// Application côté app de `ElderGuardian.customServerAiStep` :
    /// `(tickCount + id) % 1200 == 0` → `DIG_SLOWDOWN` amplificateur 2,
    /// 6000 ticks aux joueurs en Survie/Aventure à ≤ 50 blocs (pas en
    /// Créatif).
    #[test]
    fn app_grand_gardien_applique_mining_fatigue_selon_mode() {
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 0x5202u32;
        let mut elder = Mob::new(
            MobKind::ElderGuardian,
            Vector3::new(p.x + 10.0, p.y, p.z),
            &mut rng,
        );
        elder.age_ticks = 1199;
        // `(tickCount + getId()) % 1200 == 0` : ID explicite multiple de 1200
        // (l'App n'en alloue un que si `entity_id == 0`).
        elder.entity_id = 1200;
        app.mobs.push(elder);
        app.update_mobs();
        let effect = app
            .worlds
            .effects
            .get(crate::entity::effect::MINING_FATIGUE_EFFECT)
            .expect("DIG_SLOWDOWN au tick 1200");
        assert_eq!(
            effect.amplifier,
            crate::entity::mob::ELDER_GUARDIAN_EFFECT_AMPLIFIER
        );
        assert_eq!(
            effect.duration,
            crate::entity::mob::ELDER_GUARDIAN_EFFECT_DURATION
        );

        // Créatif (`isSurvival` faux) : pas d'effet.
        app.worlds
            .effects
            .remove(crate::entity::effect::MINING_FATIGUE_EFFECT);
        app.game_mode = crate::gamerules::GameMode::Creative;
        app.mobs.clear();
        let mut elder2 = Mob::new(
            MobKind::ElderGuardian,
            Vector3::new(p.x + 10.0, p.y, p.z),
            &mut rng,
        );
        elder2.age_ticks = 1199;
        elder2.entity_id = 1200;
        app.mobs.push(elder2);
        app.update_mobs();
        assert!(app
            .worlds
            .effects
            .get(crate::entity::effect::MINING_FATIGUE_EFFECT)
            .is_none());
    }

    /// `Shulker.onPeekAmountChange` → `Entity.move(MoverType.SHULKER)` :
    /// l'ouverture pousse le joueur mais le balayage de collision l'arrête
    /// contre un mur (pas de traversée).
    #[test]
    fn app_poussee_shulker_respecte_les_collisions() {
        use crate::world::chunk::{Face, BLOCK_STONE};
        let mut app = combat_app();
        let y = app.player.as_ref().unwrap().position.y;
        let yi = y as i32;
        {
            let mut world = app.world.lock().unwrap();
            // Mur plein à l'ouest (x = 18) sur toute la hauteur du joueur.
            for dy in 0..2 {
                world.set_block_world(18, yi + dy, 20, BLOCK_STONE);
            }
            // Support du shulker attaché à l'est (x = 21).
            world.set_block_world(21, yi, 20, BLOCK_STONE);
        }
        app.player = Some(PlayerPhysics::new(Point3::new(19.5, y, 20.5)));
        let mut rng = 0x5B2Cu32;
        let mut shulker =
            Mob::new(MobKind::Shulker, Vector3::new(20.5, y, 20.5), &mut rng);
        {
            let st = shulker.shulker.as_mut().unwrap();
            st.attach_face = Face::East;
            st.current_peek = 0.0;
            st.current_peek_old = 0.0;
            st.raw_peek = 100;
        }
        app.mobs.push(shulker);
        for _ in 0..24 {
            app.update_mobs();
        }
        let p = app.player.as_ref().unwrap();
        // Sans collision, 20 ticks × 0,05 = −1,0 → x = 18,5 (dans le mur).
        // Le mur à x = 18 s'arrête à 19,0 ; la demi-largeur 0,3 borne x ≥ 19,3.
        assert!(p.position.x >= 19.3 - 1e-3, "poussée arrêtée par le mur : {}", p.position.x);
        assert!(p.position.x < 19.4, "le joueur a bien été poussé vers l'ouest : {}", p.position.x);
    }

    /// Clone de shulker (`Shulker.hitByShulkerBullet`) consommé par
    /// `update_mobs` : un second `Shulker` entre dans `App::mobs` à la
    /// position mémorisée.
    #[test]
    fn app_shulker_clone_ajoute_un_shulker() {
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 0x5303u32;
        let mut shulker = Mob::new(
            MobKind::Shulker,
            Vector3::new(p.x + 8.0, p.y, p.z),
            &mut rng,
        );
        let clone_pos = Vector3::new(p.x + 9.0, p.y, p.z);
        shulker.shulker.as_mut().unwrap().pending_clone = Some(clone_pos);
        shulker.shulker.as_mut().unwrap().color =
            Some(crate::render::entity::variants::SheepColor::Red);
        app.mobs.push(shulker);
        app.update_mobs();
        let shulkers: Vec<&Mob> = app
            .mobs
            .iter()
            .filter(|m| m.kind == MobKind::Shulker)
            .collect();
        assert_eq!(shulkers.len(), 2, "clone de shulker créé");
        assert!(
            shulkers.iter().any(|m| (m.position - clone_pos).magnitude() < 1e-4),
            "clone à l'ancienne position"
        );
        assert!(
            shulkers.iter().all(|m| m.shulker.as_ref().unwrap().color
                == Some(crate::render::entity::variants::SheepColor::Red)),
            "variante recopiée sur le clone (`setVariant(getVariant())`)"
        );
    }

    /// Passe de ramassage villageoise et `TradeWithVillager` dans le tick de
    /// l'app (`update_mobs`) : l'item voulu entre dans l'inventaire du
    /// villageois et deux villageois proches partagent la nourriture/potins.
    #[test]
    fn villageois_ramassage_et_trade_with_villager_dans_update_mobs() {
        use crate::minecraft_data::Profession;
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut app = flat_app();
        app.mobs.clear();
        app.items.clear();
        app.game_rules.set("doMobSpawning", 0);
        app.game_rules.set("mobGriefing", 1);
        app.mob_spawning_purged = true;
        app.mob_spawn_cooldown = i32::MAX;
        app.world_time = 500;
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 0x7777u32;
        let mut villager = villager::spawn_villager(
            Profession::Farmer,
            Some("plains"),
            Vector3::new(p.x, p.y, p.z),
            &mut rng,
        );
        {
            let state = villager.villager.as_mut().unwrap();
            state.schedule = crate::entity::villager::VillagerSchedule::Idle;
            state.day_time = 500;
            state.game_time = 1_200;
            state.wander_pause = 10_000;
        }
        let bread = crate::minecraft_data::item_id_u16("bread").unwrap();
        let mut item = crate::entity::ItemEntity::spawn_item(bread, bread, 3, 8, 64, 8, &mut rng);
        item.position = villager.position;
        item.velocity = Vector3::new(0.0, 0.0, 0.0);
        item.pickup_delay = 0;
        app.items.push(item);
        app.mobs.push(villager);
        app.update_mobs();
        assert!(
            app.items.is_empty(),
            "item voulu ramassé par la passe de l'app"
        );
        assert_eq!(
            app.mobs[0]
                .villager
                .as_ref()
                .unwrap()
                .count_item("bread"),
            3
        );

        // Deux villageois à ≤ 2 blocs : `TradeWithVillager` partage la moitié
        // du pain en excès et les potins.
        let mut a = villager::spawn_villager(
            Profession::Farmer,
            Some("plains"),
            Vector3::new(p.x, p.y, p.z),
            &mut rng,
        );
        let mut b = villager::spawn_villager(
            Profession::Farmer,
            Some("plains"),
            Vector3::new(p.x + 1.0, p.y, p.z),
            &mut rng,
        );
        for m in [&mut a, &mut b] {
            let state = m.villager.as_mut().unwrap();
            state.schedule = crate::entity::villager::VillagerSchedule::Idle;
            state.activity = crate::entity::villager::VillagerActivity::Idle;
            state.day_time = 500;
            state.game_time = 1_200;
            state.wander_pause = 10_000;
            state.target = None;
            state.move_goal = crate::entity::villager::VillagerMoveGoal::None;
        }
        a.villager.as_mut().unwrap().inventory[0] = ItemStack::new_item(bread, 64);
        b.villager.as_mut().unwrap().gossips.add(
            villager::LOCAL_PLAYER_UUID,
            villager::GossipType::MinorPositive,
            10,
        );
        app.mobs = vec![a, b];
        app.update_mobs();
        let a_state = app.mobs[0].villager.as_ref().unwrap();
        assert_eq!(a_state.count_item("bread"), 32, "moitié partagée");
        assert!(a_state
            .pending_drops
            .iter()
            .any(|s| crate::container::furnace::stack_name(*s) == Some("bread")
                && s.count == 32));
        assert_eq!(
            a_state.current_player_reputation(),
            5,
            "potins transférés par TradeWithVillager"
        );
    }

    /// `Projectile.onHitBlock` → `TntBlock.onProjectileHit` : une flèche en
    /// feu amorce un TNT avec le joueur comme propriétaire et retire le bloc ;
    /// une flèche en feu rallume aussi un feu de camp éteint non waterloggé.
    #[test]
    fn projectile_en_feu_amorce_tnt_et_rallume_feu_de_camp() {
        assert!(crate::minecraft_data::init());
        use crate::world::block_entity::tnt::{self, TntOwner};
        let mut app = flat_app();
        app.audio = None;
        tnt::clear_primed();
        tnt::clear_pending_fx();
        projectile::clear_projectiles();
        let p = app.player.as_ref().unwrap().position;
        let y = p.y as i32;
        let tnt_id = crate::minecraft_data::id_by_name("tnt").unwrap();
        let campfire_id = crate::minecraft_data::id_by_name("campfire").unwrap();
        let unlit = crate::world::block::state_with_over(
            crate::world::block_entity::campfire::state_for_placement(
                campfire_id,
                "north",
                false,
                false,
            ),
            &[("lit", "false")],
        )
        .unwrap();
        {
            let mut w = app.world.lock().unwrap();
            w.set_block_world(12, y, 8, tnt_id);
            w.set_state_world(13, y, 8, unlit);
        }
        let mut rng = 81u32;
        let mut arrow = projectile::Projectile::arrow_from_player(
            Point3::new(12.5, y as f32 + 2.2, 8.5),
            Vector3::new(0.0, -1.0, 0.0),
            1.0,
            false,
            Vector3::new(0.0, 0.0, 0.0),
            true,
            &mut rng,
        );
        arrow.position = Vector3::new(12.5, y as f32 + 2.2, 8.5);
        arrow.prev_position = arrow.position;
        arrow.velocity = Vector3::new(0.0, -0.5, 0.0);
        arrow.fire_ticks = 2000;
        projectile::spawn_projectile(arrow);
        let mut arrow2 = projectile::Projectile::arrow_from_player(
            Point3::new(13.5, y as f32 + 2.2, 8.5),
            Vector3::new(0.0, -1.0, 0.0),
            1.0,
            false,
            Vector3::new(0.0, 0.0, 0.0),
            true,
            &mut rng,
        );
        arrow2.position = Vector3::new(13.5, y as f32 + 2.2, 8.5);
        arrow2.prev_position = arrow2.position;
        arrow2.velocity = Vector3::new(0.0, -0.5, 0.0);
        arrow2.fire_ticks = 2000;
        projectile::spawn_projectile(arrow2);
        for _ in 0..12 {
            app.update_projectiles();
        }
        tnt::with_primed(|list| {
            assert_eq!(list.len(), 1, "un TNT amorcé");
            assert_eq!(list[0].owner, Some(TntOwner::Player));
            assert_eq!(list[0].fuse, tnt::TNT_FUSE);
        });
        {
            let w = app.world.lock().unwrap();
            assert_eq!(w.get_block_world(12, y, 8), crate::world::chunk::BLOCK_AIR);
            assert_eq!(
                crate::world::block::property(w.get_state_world(13, y, 8), "lit"),
                Some("true"),
                "feu de camp rallumé"
            );
        }
        tnt::clear_primed();
        tnt::clear_pending_fx();
        crate::world::block_entity::forget((13, y, 8));
        projectile::clear_projectiles();
    }

    /// `Projectile.onHitBlock` → `BlockBehaviour.onProjectileHit` dans
    /// `update_projectiles` : la flèche sur la cible met `power=15` (centre) et
    /// déclenche le hook, la flèche en feu allume une bougie, et un tir
    /// horizontal sur la face d'une cloche la fait sonner.
    #[test]
    fn projectile_impact_cible_bougie_et_cloche_dans_update_projectiles() {
        assert!(crate::minecraft_data::init());
        let _ = crate::redstone::install_block_registry(
            crate::minecraft_data::id_by_name,
            crate::minecraft_data::block_name,
        );
        let _ = crate::redstone::install_state_accessors(
            crate::world::block::property,
            crate::world::block::state_with_over,
            crate::world::block::default_state,
        );
        let mut app = flat_app();
        app.audio = None;
        app.mob_spawn_cooldown = i32::MAX;
        projectile::clear_projectiles();
        let p = app.player.as_ref().unwrap().position;
        let y = p.y as i32;
        let target_id = crate::minecraft_data::id_by_name("target").unwrap();
        let candle_id = crate::minecraft_data::id_by_name("candle").unwrap();
        let bell_id = crate::minecraft_data::id_by_name("bell").unwrap();
        {
            let mut w = app.world.lock().unwrap();
            w.set_block_world(12, y, 8, target_id);
            w.set_state_world_no_update(
                13,
                y,
                8,
                crate::world::block::state_with(candle_id, &[("candles", "1"), ("lit", "false"), ("waterlogged", "false")]).unwrap(),
            );
            w.set_state_world_no_update(
                14,
                y,
                8,
                crate::world::block::state_with(
                    bell_id,
                    &[("attachment", "floor"), ("facing", "north"), ("powered", "false")],
                )
                .unwrap(),
            );
        }
        let bell_ring_before = crate::statistics::stats().bell_ring;
        let mut rng = 97u32;
        let mut make_arrow = |pos: Vector3<f32>, vel: Vector3<f32>, dir: Vector3<f32>| {
            let mut a = projectile::Projectile::arrow_from_player(
                Point3::new(pos.x, pos.y, pos.z),
                dir,
                1.0,
                false,
                Vector3::new(0.0, 0.0, 0.0),
                true,
                &mut rng,
            );
            a.position = pos;
            a.prev_position = pos;
            a.velocity = vel;
            a
        };
        let target_arrow = make_arrow(
            Vector3::new(12.5, y as f32 + 2.2, 8.5),
            Vector3::new(0.0, -0.5, 0.0),
            Vector3::new(0.0, -1.0, 0.0),
        );
        projectile::spawn_projectile(target_arrow);
        let mut flame_arrow = make_arrow(
            Vector3::new(13.5, y as f32 + 2.2, 8.5),
            Vector3::new(0.0, -0.5, 0.0),
            Vector3::new(0.0, -1.0, 0.0),
        );
        flame_arrow.fire_ticks = 2000;
        projectile::spawn_projectile(flame_arrow);
        let bell_arrow = make_arrow(
            Vector3::new(14.5, y as f32 + 0.3, 10.0),
            Vector3::new(0.0, 0.0, -0.5),
            Vector3::new(0.0, 0.0, -1.0),
        );
        projectile::spawn_projectile(bell_arrow);
        for _ in 0..14 {
            app.update_projectiles();
        }
        {
            let mut w = app.world.lock().unwrap();
            assert_eq!(
                crate::world::block::property(w.get_state_world(12, y, 8), "power"),
                Some("15"),
                "cible au centre : puissance 15"
            );
            assert_eq!(
                crate::world::block::property(w.get_state_world(13, y, 8), "lit"),
                Some("true"),
                "bougie allumée par flèche en feu"
            );
            assert_eq!(w.take_bell_events(), vec![(14, y, 8)], "cloche sonnée");
        }
        assert_eq!(
            crate::statistics::stats().bell_ring,
            bell_ring_before + 1,
            "BellBlock.onProjectileHit : Stats.BELL_RING pour un projectile joueur"
        );
        projectile::clear_projectiles();
    }


    /// `LargeFireball.onHit` : l'explosion transmet `Projectile.getOwner`
    /// aux TNT détruits (source indirecte `TntOwner::Mob(Ghast)`).
    #[test]
    fn boule_de_feu_transmet_le_proprietaire_aux_tnt() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        crate::world::block_entity::tnt::clear_primed();
        let mut app = flat_app();
        app.game_rules.set("mobGriefing", 1);
        projectile::clear_projectiles();
        let h = {
            let mut w = app.world.lock().unwrap();
            w.get_height(8.5, 8.5)
        };
        let tnt = crate::world::block_entity::tnt::tnt_block_id().unwrap();
        {
            let mut w = app.world.lock().unwrap();
            w.set_block_world(11, h + 1, 8, tnt);
        }
        let mut rng = 77u32;
        let mut fireball = projectile::Projectile::large_fireball_from_mob(
            Vector3::new(11.5, h as f32 + 2.0, 8.5),
            0.0,
            -1.0,
            0.0,
            1,
            &mut rng,
        );
        fireball.owner = crate::entity::mob::projectile::ProjectileOwner::Mob;
        fireball.owner_kind = Some(MobKind::Ghast);
        fireball.velocity = Vector3::new(0.0, -3.0, 0.0);
        projectile::spawn_projectile(fireball);
        app.update_projectiles();
        let primed = crate::world::block_entity::tnt::take_primed();
        assert!(!primed.is_empty(), "le TNT proche explose en chaîne");
        assert!(
            primed
                .iter()
                .all(|p| p.owner == Some(crate::world::block_entity::tnt::TntOwner::Mob(MobKind::Ghast))),
            "source indirecte propagée : {primed:?}"
        );
        crate::world::block_entity::tnt::clear_primed();
        projectile::clear_projectiles();
    }

    /// Cochon : selle, monte, pilotage à la carotte sur bâton (avance
    /// continue, lacet caméra), boost 1/3→140..=980 ticks, usure et casse en
    /// canne à pêche.
    #[test]
    fn cochon_selle_monte_pilotage_et_boost_carotte() {
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 0xC0C0_u32;
        let mut pig = Mob::new(MobKind::Pig, Vector3::new(p.x, p.y, p.z), &mut rng);
        pig.on_ground = true;
        app.mobs.push(pig);

        let saddle = crate::minecraft_data::item_id_u16("saddle").expect("saddle");
        app.inventory.hotbar_selected = 0;
        app.inventory.slots[0] = ItemStack::new_item(saddle, 1);
        assert!(app.try_use_item(), "selle le cochon");
        assert!(app.mobs[0].is_saddled());
        assert!(app.inventory.slots[0].is_empty());

        // Main vide : monte (`Pig.mobInteract`).
        assert!(app.try_use_item(), "monte le cochon");
        assert_eq!(app.player.unwrap().riding, Some(VehicleRef::Horse(0)));

        // Sans carotte sur bâton : pas de contrôle, la monture reste en place.
        let before = app.mobs[0].position;
        app.player.as_mut().unwrap().camera.yaw = 90.0;
        app.tick_vehicles();
        assert!((app.mobs[0].position - before).magnitude() < 1e-5);

        // Carotte sur bâton : lacet caméra + avance continue.
        let carrot = crate::minecraft_data::item_id_u16("carrot_on_a_stick").unwrap();
        app.inventory.slots[0] = ItemStack::new_item(carrot, 1);
        app.player.as_mut().unwrap().camera.yaw = 90.0;
        app.tick_vehicles();
        assert!((app.mobs[0].yaw - 90.0).abs() < 1e-4);
        assert!(app.mobs[0].position.z > before.z, "le cochon avance vers +Z");

        // Utilisation en selle : boost et 1 point d'usure.
        assert!(app.try_use_item(), "boost accepté");
        assert!(app.mobs[0].pig.unwrap().boosting);
        let total = app.mobs[0].pig.unwrap().boost_total;
        assert!((140..=980).contains(&total), "boostTimeTotal {total}");
        assert_eq!(app.inventory.slots[0].damage, 1);
        assert_eq!(app.inventory.slots[0].count, 1);
        // Déjà en boost : `boost()` faux → PASS (sans usure).
        assert!(!app.try_use_item());
        assert_eq!(app.inventory.slots[0].damage, 1);

        // Casse : la pile devient une canne à pêche.
        app.mobs[0].pig.as_mut().unwrap().boosting = false;
        let max = ItemStack::new_item(carrot, 1).max_damage();
        app.inventory.slots[0].damage = max - 1;
        assert!(app.try_use_item(), "dernier point de durabilité");
        let rod = crate::minecraft_data::item_id_u16("fishing_rod").unwrap();
        assert!(app.inventory.slots[0].item);
        assert_eq!(app.inventory.slots[0].id, rod);
        assert_eq!(app.inventory.slots[0].count, 1);
        assert_eq!(app.inventory.slots[0].damage, 0);
        assert!(app.dismount_vehicle());
    }

    /// Strider : selle, monte, pilotage au champignon déformé sur bâton,
    /// boost ; lâcher la selle à la mort (`Saddleable.dropEquipment`).
    #[test]
    fn strider_selle_pilotage_boost_et_drop_selle() {
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 0x57_57u32;
        let mut strider = Mob::new(MobKind::Strider, Vector3::new(p.x, p.y, p.z), &mut rng);
        strider.on_ground = true;
        app.mobs.push(strider);

        let saddle = crate::minecraft_data::item_id_u16("saddle").unwrap();
        app.inventory.hotbar_selected = 0;
        app.inventory.slots[0] = ItemStack::new_item(saddle, 1);
        assert!(app.try_use_item(), "selle le strider");
        assert!(app.mobs[0].is_saddled());
        app.inventory.slots[0] = ItemStack::EMPTY;
        assert!(app.try_use_item(), "monte le strider");
        assert_eq!(app.player.unwrap().riding, Some(VehicleRef::Horse(0)));

        let fungus = crate::minecraft_data::item_id_u16("warped_fungus_on_a_stick").unwrap();
        app.inventory.slots[0] = ItemStack::new_item(fungus, 1);
        let before = app.mobs[0].position;
        app.player.as_mut().unwrap().camera.yaw = 0.0;
        app.tick_vehicles();
        assert!(app.mobs[0].position.x > before.x, "avance vers +X (lacet 0)");
        assert!(app.try_use_item(), "boost du strider");
        assert!(app.mobs[0].strider.unwrap().steering.boosting);
        assert_eq!(app.inventory.slots[0].damage, 1);
        assert!(app.dismount_vehicle());

        // Mort sellée : la selle tombe au sol.
        app.mobs[0].health = 0.0;
        let items_before = app.items.len();
        app.update_mobs();
        assert!(
            app.items.len() > items_before
                && app.items.iter().any(|it| it.item_id == saddle),
            "selle lâchée à la mort"
        );
    }

    /// **Grille spatiale (cramming)** : les compteurs via [`MobSpatialGrid`] sont
    /// strictement identiques au balayage complet de `count_cramming_neighbors`
    /// pour chaque mob (y compris passagers, montures et mobs exclus), et
    /// restent exacts lorsque les AABB ne s'intersectent pas.
    #[test]
    fn grille_cramming_identique_au_balayage_complet() {
        let mut app = flat_app();
        app.mobs.clear();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 0x1234_5678u32;
        // Essaim dense près du joueur + quelques mobs isolés loin.
        let kinds = [
            MobKind::Zombie,
            MobKind::Cow,
            MobKind::Horse,
            MobKind::Slime,
            MobKind::Bat,
        ];
        for i in 0..120 {
            let kind = kinds[i % kinds.len()];
            let (x, z) = if i < 90 {
                (
                    p.x + ((i as f32 * 0.73).sin() * 1.8),
                    p.z + ((i as f32 * 1.17).cos() * 1.8),
                )
            } else {
                (p.x + 30.0 + i as f32, p.z - 20.0)
            };
            let mob = Mob::new(kind, Vector3::new(x, p.y, z), &mut rng);
            app.mobs.push(mob);
        }
        // Un cavalier sur le mob 2 (passager) et un mob de plus sur le mob 3.
        app.mobs[10].ai.riding = Some(2);
        app.mobs[11].ai.riding = Some(3);
        // Le joueur monte le cheval 2.
        app.player.as_mut().unwrap().riding = Some(VehicleRef::Horse(2));

        let player = app.player.as_ref().unwrap();
        let flags = crate::entity::mob::cramming_passenger_flags(&app.mobs, Some(player));
        let world = app.world.lock().unwrap();
        let mut grid = crate::entity::mob::MobSpatialGrid::build(&app.mobs);
        let mut non_zero = 0;
        for i in 0..app.mobs.len() {
            let expected = crate::entity::mob::count_cramming_neighbors(
                &app.mobs,
                i,
                &world,
                Some(player),
                true,
                false,
            );
            let got = grid.count_cramming_neighbors(
                &app.mobs,
                i,
                &world,
                Some(player),
                true,
                false,
                &flags,
            );
            assert_eq!(got, expected, "mob {i}");
            if expected.0 > 0 {
                non_zero += 1;
            }
        }
        assert!(non_zero > 20, "l'essaim dense doit produire des voisins");
        // Les drapeaux précalculés coïncident avec `mob_has_passengers`.
        for (i, flag) in flags.iter().enumerate() {
            assert_eq!(
                *flag,
                crate::entity::mob::mob_has_passengers(&app.mobs, i, Some(player)),
                "drapeau passager {i}"
            );
        }
    }

    /// **Mesure reproductible** (`#[ignore]` : dépend de la machine) : coût du
    /// comptage cramming pour 512 mobs sur 60 ticks simulés, balayage complet
    /// O(n²) contre grille spatiale. Lancer avec
    /// `cargo test -- --ignored grille_cramming_bench --nocapture`.
    #[test]
    #[ignore]
    fn grille_cramming_bench() {
        let mut app = flat_app();
        app.mobs.clear();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 0xABCD_EF01u32;
        for i in 0..512 {
            let x = p.x + ((i % 32) as f32 - 16.0) * 0.9;
            let z = p.z + ((i / 32) as f32 - 8.0) * 0.9;
            let mob = Mob::new(MobKind::Cow, Vector3::new(x, p.y, z), &mut rng);
            app.mobs.push(mob);
        }
        let player = app.player.as_ref().unwrap();
        let world = app.world.lock().unwrap();
        let flags = crate::entity::mob::cramming_passenger_flags(&app.mobs, Some(player));

        let iters = 20;
        let t0 = std::time::Instant::now();
        let mut sum_old = 0usize;
        for _ in 0..iters {
            for i in 0..app.mobs.len() {
                let c = crate::entity::mob::count_cramming_neighbors(
                    &app.mobs,
                    i,
                    &world,
                    Some(player),
                    true,
                    false,
                );
                sum_old += c.0 + c.1;
            }
        }
        let old = t0.elapsed();

        let t1 = std::time::Instant::now();
        let mut sum_new = 0usize;
        for _ in 0..iters {
            let mut grid = crate::entity::mob::MobSpatialGrid::build(&app.mobs);
            for i in 0..app.mobs.len() {
                let c = grid.count_cramming_neighbors(
                    &app.mobs,
                    i,
                    &world,
                    Some(player),
                    true,
                    false,
                    &flags,
                );
                sum_new += c.0 + c.1;
            }
        }
        let new = t1.elapsed();
        assert_eq!(sum_old, sum_new, "mêmes compteurs");
        eprintln!(
            "cramming 512 mobs × {iters} ticks : balayage {:?} ({:.2} ms/tick), grille {:?} ({:.2} ms/tick), gain ×{:.1}",
            old,
            old.as_secs_f64() * 1000.0 / iters as f64,
            new,
            new.as_secs_f64() * 1000.0 / iters as f64,
            old.as_secs_f64() / new.as_secs_f64().max(1e-9)
        );
    }

    /// `LivingEntity.die` (événement 60) : la mort d'un mob pousse 20
    /// particules `POOF` en attente, rendues au tick suivant.
    #[test]
    fn mort_mob_emet_poof_event_60() {
        let mut app = flat_app();
        let p = app.player.as_ref().unwrap().position;
        let mut rng = 31u32;
        let mut cow = Mob::new(MobKind::Cow, Vector3::new(p.x + 5.0, p.y, p.z), &mut rng);
        cow.health = 0.0;
        app.mobs.push(cow);
        app.mob_spawn_cooldown = i32::MAX;
        app.update_mobs();
        let count = app
            .mobs
            .iter()
            .flat_map(|m| m.pending_particles.iter())
            .filter(|p| p.kind == crate::entity::mob::MobParticleKind::Poof)
            .count();
        assert_eq!(count, 20, "makePoofParticles → 20 POOF");
    }
    /// `ShoulderRidingEntity` : un perroquet apprivoisé, non assis et hors
    /// cooldown dont l'AABB croise le joueur monte sur l'épaule gauche puis
    /// droite ; le démontage après grâce de 20 ticks le recrée à `y + 0,7`.
    #[test]
    fn perroquet_epaule_atterrissage_et_demontage() {
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        app.player.as_mut().unwrap().on_ground = true;
        let owner = crate::entity::villager::LOCAL_PLAYER_UUID;
        let mut rng = 4242u32;
        let mut parrot = Mob::new(MobKind::Parrot, Vector3::new(p.x, p.y, p.z), &mut rng);
        parrot.variants.parrot =
            Some(crate::render::entity::variants::ParrotVariant::Blue);
        parrot.tame = true;
        parrot.owner = Some(owner);
        parrot.parrot_ride_cooldown = 101;
        parrot.no_ai = true;
        app.mobs.push(parrot);
        app.update_mobs();
        assert!(
            app.mobs.iter().all(|m| m.kind != MobKind::Parrot),
            "perroquet monté et retiré des mobs"
        );
        let left = app.worlds.shoulder_left.as_ref().expect("épaule gauche");
        assert_eq!(
            left.variant,
            crate::render::entity::variants::ParrotVariant::Blue
        );

        // Grâce de 20 ticks : pas de démontage à `shoulder_time + 20`.
        app.tick_shoulder_parrots(false, false, 1.0, app.worlds.shoulder_time + 20);
        assert!(app.worlds.shoulder_left.is_some(), "grâce de 20 ticks");
        // Au-delà : réapparition à `y + 0,7`, propriétaire réassigné.
        let t = app.worlds.shoulder_time + 21;
        app.tick_shoulder_parrots(false, false, 1.0, t);
        assert!(app.worlds.shoulder_left.is_none());
        let respawn = app
            .mobs
            .iter()
            .find(|m| m.kind == MobKind::Parrot)
            .expect("perroquet réapparu");
        assert!(respawn.tame);
        assert_eq!(respawn.owner, Some(owner));
        assert_eq!(
            respawn.variants.parrot,
            Some(crate::render::entity::variants::ParrotVariant::Blue)
        );
        assert!((respawn.position.y - (p.y + 0.7)).abs() < 1e-3);
        assert!(respawn.parrot_ride_cooldown < 100, "cooldown remis à zéro");

        // Cooldown `canSitOnShoulder` : <= 100 → pas de nouvelle pose.
        let mut fresh = Mob::new(
            MobKind::Parrot,
            Vector3::new(p.x, p.y, p.z),
            &mut rng,
        );
        fresh.tame = true;
        fresh.owner = Some(owner);
        fresh.parrot_ride_cooldown = 99;
        fresh.no_ai = true;
        app.mobs.clear();
        app.mobs.push(fresh);
        app.update_mobs();
        assert!(app.worlds.shoulder_left.is_none());
        assert!(app.mobs.iter().any(|m| m.kind == MobKind::Parrot));
    }

    /// Juke-box en lecture à moins de 3,46 blocs : `partyParrot=true` et
    /// `render_visuals().animation.parrot_party` ; l'arrêt du disque coupe la danse.
    #[test]
    fn perroquet_danse_pres_du_jukebox_en_lecture() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut app = combat_app();
        let p = app.player.as_ref().unwrap().position;
        let bx = p.x.floor() as i32 + 2;
        let by = p.y.floor() as i32 - 1;
        let bz = p.z.floor() as i32;
        {
            let mut world = app.world.lock().unwrap();
            let jukebox = crate::minecraft_data::id_by_name("jukebox").unwrap();
            world.set_block_world(bx, by, bz, jukebox);
        }
        let mut rng = 7u32;
        let mut parrot = Mob::new(
            MobKind::Parrot,
            Vector3::new(p.x, p.y, p.z),
            &mut rng,
        );
        parrot.no_ai = true;
        app.mobs.push(parrot);
        let mut state = crate::world::block_entity::JukeboxState::new();
        let disc = crate::minecraft_data::item_id_u16("music_disc_cat").unwrap();
        state.item = ItemStack::new_item(disc, 1);
        state.is_playing = true;
        crate::world::block_entity::store(
            (bx, by, bz),
            crate::world::block_entity::BlockEntity::Jukebox(state),
        );
        app.update_mobs();
        let parrot = app
            .mobs
            .iter()
            .find(|m| m.kind == MobKind::Parrot)
            .unwrap();
        assert!(parrot.parrot_party, "danse près du juke-box");
        assert!(parrot.render_visuals().animation.parrot_party);
        // Disque arrêté : plus de danse.
        crate::world::block_entity::with_entity_mut(
            (bx, by, bz),
            |be| {
                if let crate::world::block_entity::BlockEntity::Jukebox(j) = be {
                    j.is_playing = false;
                }
            },
        );
        app.update_mobs();
        let parrot = app
            .mobs
            .iter()
            .find(|m| m.kind == MobKind::Parrot)
            .unwrap();
        assert!(!parrot.parrot_party);
        crate::world::block_entity::take((bx, by, bz));
    }

    /// `Fox.pickUpItem` : main vide → prend 1 item, relâche le surplus au sol ;
    /// avec une main non comestible et `ticksSinceEaten > 0`, un aliment la
    /// remplace et l'ancien objet est recraché (`entity.fox.spit`, délai 40).
    #[test]
    fn renard_ramasse_item_surplus_et_recrache_l_ancien() {
        let mut app = flat_app();
        let p = app.player.unwrap().position;
        let mut rng = 7u32;
        let fox_pos = Vector3::new(p.x + 2.5, p.y, p.z + 0.5);
        let mut fox = Mob::new(MobKind::Fox, fox_pos, &mut rng);
        fox.world_daytime = false;
        app.mobs = vec![fox];
        app.items.clear();
        let diamond = crate::minecraft_data::item_id_u16("diamond").unwrap();
        let mut it = crate::entity::ItemEntity::spawn_item(
            diamond,
            0,
            3,
            fox_pos.x.floor() as i32,
            fox_pos.y.floor() as i32,
            fox_pos.z.floor() as i32,
            &mut rng,
        );
        it.position = fox_pos;
        it.prev_position = fox_pos;
        it.pickup_delay = 0;
        app.items.push(it);
        app.fox_pickup_items();
        let fox = &app.mobs[0];
        assert_eq!(fox.equipment.main_hand.stack.count, 1);
        assert_eq!(
            crate::minecraft_data::item_name_by_id(fox.equipment.main_hand.stack.id as u32),
            Some("diamond")
        );
        assert_eq!(fox.equipment.main_hand.drop_chance, 2.0);
        let surplus: u32 = app.items.iter().map(|i| i.count).sum();
        assert_eq!(surplus, 2, "surplus de 2 diamants relâché au sol");

        // Remplacement par un aliment après `ticksSinceEaten > 0`.
        app.mobs[0]
            .fox_anim
            .as_mut()
            .unwrap()
            .ticks_since_eaten = 1;
        let berry = crate::minecraft_data::item_id_u16("sweet_berries").unwrap();
        let mut berry_it = crate::entity::ItemEntity::spawn_item(
            berry,
            0,
            1,
            fox_pos.x.floor() as i32,
            fox_pos.y.floor() as i32,
            fox_pos.z.floor() as i32,
            &mut rng,
        );
        berry_it.position = fox_pos;
        berry_it.prev_position = fox_pos;
        berry_it.pickup_delay = 0;
        app.items.clear();
        app.items.push(berry_it);
        app.fox_pickup_items();
        let fox = &app.mobs[0];
        assert_eq!(
            crate::minecraft_data::item_name_by_id(fox.equipment.main_hand.stack.id as u32),
            Some("sweet_berries")
        );
        assert_eq!(
            fox.fox_anim.as_ref().unwrap().ticks_since_eaten,
            0,
            "ticksSinceEaten remis à 0 au ramassage"
        );
        assert!(fox.pending_sound_events.iter().any(|s| s.name == "entity.fox.spit"));
        let spat = app
            .items
            .iter()
            .find(|i| {
                crate::minecraft_data::item_name_by_id(i.item_id as u32) == Some("diamond")
            })
            .expect("ancien diamant recraché");
        assert_eq!(spat.count, 1);
        assert_eq!(spat.pickup_delay, 40);
    }

    /// `TurtleEggBlock.stepOn` des mobs : un mob au sol sur un œuf de tortue
    /// l'écrase (tirage 1/100, `mobGriefing` requis) ; sans `mobGriefing`
    /// l'œuf reste intact.
    #[test]
    fn un_mob_ecrase_un_oeuf_de_tortue_selon_mob_griefing() {
        assert!(crate::minecraft_data::init(), "données requises");
        // Avec `mobGriefing` : l'œuf est écrasé (devient air ou perd un œuf).
        let mut app = flat_app();
        app.game_rules.set("doMobSpawning", 0);
        app.game_rules.set("mobGriefing", 1);
        app.mobs.clear();
        let (egg_y, egg_state) = {
            let mut world = app.world.lock().unwrap();
            let h = world.get_height(8.5, 8.5);
            let egg_y = h + 1;
            let egg_state = crate::world::block::default_state(
                crate::minecraft_data::id_by_name("turtle_egg").unwrap(),
            );
            world.set_state_world(8, egg_y, 8, egg_state);
            let mut seed = 1u32;
            while crate::entity::rand_int(&mut seed.clone(), 100) != 0 {
                seed = seed.wrapping_add(1);
            }
            world.random_tick_rng = seed;
            (egg_y, egg_state)
        };
        let mut rng = 0x1234u32;
        let mut cow = Mob::new(
            MobKind::Cow,
            Vector3::new(8.5, egg_y as f32 + 0.5, 8.5),
            &mut rng,
        );
        cow.ai.clear_goals();
        app.mobs.push(cow);
        let mut broken = false;
        for _ in 0..200 {
            app.update_mobs();
            let w = app.world.lock().unwrap();
            if w.get_block_world(8, egg_y, 8) == crate::world::chunk::BLOCK_AIR {
                broken = true;
                break;
            }
        }
        assert!(
            broken,
            "avec mobGriefing, un mob au sol doit finir par écraser l'œuf (état initial {egg_state})"
        );

        // Sans `mobGriefing` : `canDestroyEgg` refuse, l'œuf reste intact.
        let mut app = flat_app();
        app.game_rules.set("doMobSpawning", 0);
        app.game_rules.set("mobGriefing", 0);
        app.mobs.clear();
        let egg_y = {
            let mut world = app.world.lock().unwrap();
            let h = world.get_height(8.5, 8.5);
            let egg_y = h + 1;
            let egg_state = crate::world::block::default_state(
                crate::minecraft_data::id_by_name("turtle_egg").unwrap(),
            );
            world.set_state_world(8, egg_y, 8, egg_state);
            egg_y
        };
        let mut rng = 0x1234u32;
        let mut cow = Mob::new(
            MobKind::Cow,
            Vector3::new(8.5, egg_y as f32 + 0.5, 8.5),
            &mut rng,
        );
        cow.ai.clear_goals();
        app.mobs.push(cow);
        for _ in 0..200 {
            app.update_mobs();
        }
        let w = app.world.lock().unwrap();
        assert_eq!(
            crate::minecraft_data::block_name(
                crate::world::block::block_of_state(w.get_state_world(8, egg_y, 8))
            ),
            "turtle_egg",
            "sans mobGriefing, l'œuf reste en place"
        );
    }

    /// `spawn_pending_initial_mobs` : crée les mobs du `ChunkStatus.SPAWN` avec
    /// leur âge/variantes et vide la file du monde.
    #[test]
    fn app_spawn_pending_initial_mobs_applique_age_et_variantes() {
        use crate::entity::drops::FrogVariant;
        use crate::entity::registry::MobKind;
        use crate::entity::spawn::InitialMobSpawn;
        use crate::render::entity::variants::{FoxVariant, RabbitVariant};
        assert!(crate::minecraft_data::init(), "données requises");
        let mut app = App::new();
        app.audio = None;
        app.mobs.clear();
        {
            let mut world = app.world.lock().unwrap();
            world.push_initial_mob_spawn_for_test(InitialMobSpawn {
                kind: MobKind::Rabbit,
                position: (12.0, 65.0, -20.0),
                yaw: 123.0,
                baby: true,
                rabbit_variant: Some(RabbitVariant::Gold),
                fox_variant: None,
                frog_variant: None,
            });
            world.push_initial_mob_spawn_for_test(InitialMobSpawn {
                kind: MobKind::Fox,
                position: (4.0, 65.0, -28.0),
                yaw: 0.0,
                baby: false,
                rabbit_variant: None,
                fox_variant: Some(FoxVariant::Snow),
                frog_variant: None,
            });
            world.push_initial_mob_spawn_for_test(InitialMobSpawn {
                kind: MobKind::Frog,
                position: (5.0, 65.0, -29.0),
                yaw: 45.0,
                baby: false,
                rabbit_variant: None,
                fox_variant: None,
                frog_variant: Some(FrogVariant::Warm),
            });
        }
        assert_eq!(app.spawn_pending_initial_mobs(), 3);
        assert_eq!(app.spawn_pending_initial_mobs(), 0, "file vide");
        let rabbit = app.mobs.iter().find(|m| m.kind == MobKind::Rabbit).unwrap();
        assert!(rabbit.baby, "lapin bébé");
        assert_eq!(rabbit.variants.rabbit, Some(RabbitVariant::Gold));
        assert!((rabbit.yaw - 123.0).abs() < 1e-4);
        let fox = app.mobs.iter().find(|m| m.kind == MobKind::Fox).unwrap();
        assert_eq!(fox.variants.fox, Some(FoxVariant::Snow));
        let frog = app.mobs.iter().find(|m| m.kind == MobKind::Frog).unwrap();
        assert_eq!(frog.frog.as_ref().map(|f| f.variant), Some(FrogVariant::Warm));
    }

    /// Spawn initial idempotent : les entrées dupliquées d'un même drain
    /// (double décoration) sont fusionnées et un chunk déjà peuplé (même si
    /// ses mobs ont migré dans un autre chunk) ne rejoue pas son batch
    /// déterministe ; un chunk neuf reçoit le sien.
    #[test]
    fn spawn_initial_sans_doublon_au_rechargement_du_chunk() {
        use crate::entity::registry::MobKind;
        use crate::entity::spawn::InitialMobSpawn;
        assert!(crate::minecraft_data::init(), "données requises");
        let spawn = |kind, x: f32, y: f32, z: f32, yaw: f32| InitialMobSpawn {
            kind,
            position: (x, y, z),
            yaw,
            baby: false,
            rabbit_variant: None,
            fox_variant: None,
            frog_variant: None,
        };
        let mut app = App::new();
        app.audio = None;
        {
            let mut world = app.world.lock().unwrap();
            world.push_initial_mob_spawn_for_test(spawn(
                MobKind::Sheep,
                2.0,
                65.0,
                2.0,
                10.0,
            ));
            world.push_initial_mob_spawn_for_test(spawn(
                MobKind::Sheep,
                2.0,
                65.0,
                2.0,
                10.0,
            ));
            world.push_initial_mob_spawn_for_test(spawn(
                MobKind::Cow,
                4.0,
                65.0,
                2.0,
                20.0,
            ));
        }
        assert_eq!(
            app.spawn_pending_initial_mobs(),
            2,
            "entrée identique dupliquée fusionnée"
        );
        assert_eq!(app.mobs[0].initial_spawn_chunk, Some((0, 0)));
        // Les mobs s'éloignent : le chunk d'origine reste marqué.
        for mob in &mut app.mobs {
            mob.position.x += 500.0;
        }
        {
            let mut world = app.world.lock().unwrap();
            world.push_initial_mob_spawn_for_test(spawn(
                MobKind::Sheep,
                3.0,
                65.0,
                3.0,
                30.0,
            ));
            world.push_initial_mob_spawn_for_test(spawn(
                MobKind::Pig,
                6.0,
                65.0,
                6.0,
                40.0,
            ));
            world.push_initial_mob_spawn_for_test(spawn(
                MobKind::Sheep,
                18.0,
                65.0,
                2.0,
                50.0,
            ));
        }
        assert_eq!(
            app.spawn_pending_initial_mobs(),
            1,
            "chunk (0,0) déjà peuplé, seul le chunk neuf (1,0) spawn"
        );
        assert_eq!(app.mobs.len(), 3);
        assert_eq!(app.mobs[2].initial_spawn_chunk, Some((1, 0)));
        // File drainée : aucun respawn au tick suivant.
        assert_eq!(app.spawn_pending_initial_mobs(), 0);
    }

    /// `restore_native_entities` marque le chunk de chaque mob restauré : le
    /// batch initial de ce chunk (calculé pendant le préchargement) est ignoré
    /// au premier tick (pas de troupeaux doublés au rechargement).
    #[test]
    fn mobs_restaures_marquent_le_chunk_et_bloquent_le_spawn_initial() {
        use crate::entity::registry::MobKind;
        use crate::entity::spawn::InitialMobSpawn;
        assert!(crate::minecraft_data::init(), "données requises");
        let mut app = App::new();
        app.audio = None;
        let mut rng = 3u32;
        let cow = Mob::new(MobKind::Cow, Vector3::new(20.5, 65.0, -10.5), &mut rng);
        let saved = crate::saves::SavedMob::from_mob(&cow);
        let data = crate::saves::SavedEntities {
            mobs: vec![saved],
            ..Default::default()
        };
        app.restore_native_entities(&data);
        assert_eq!(app.mobs.len(), 1);
        assert_eq!(app.mobs[0].initial_spawn_chunk, Some((1, -1)));
        {
            let mut world = app.world.lock().unwrap();
            world.push_initial_mob_spawn_for_test(InitialMobSpawn {
                kind: MobKind::Sheep,
                position: (18.0, 65.0, -12.0),
                yaw: 0.0,
                baby: false,
                rabbit_variant: None,
                fox_variant: None,
                frog_variant: None,
            });
        }
        assert_eq!(
            app.spawn_pending_initial_mobs(),
            0,
            "chunk déjà peuplé par les mobs restaurés"
        );
    }



    /// `Cat.finalizeSpawn` (templates jigsaw) : `DEFAULT_SPAWNS` (10 robes,
    /// sans `all_black`) hors hutte, `CATS_SPAWN_AS_BLACK` force `all_black`
    /// et `PersistenceRequired` dans une hutte de sorcière.
    #[test]
    fn chat_all_black_hutte_de_sorciere() {
        use crate::render::entity::variants::CatVariant;
        assert!(crate::minecraft_data::init(), "données requises");
        let raw = Tag::Compound(vec![]);
        let mut rng = 7u32;
        let mut in_hut = Mob::new(
            MobKind::Cat,
            Vector3::new(0.5, 64.0, 0.5),
            &mut rng,
        );
        in_hut.persistence_required = false;
        finalize_structure_mob(&raw, &mut in_hut, &mut rng, true);
        assert_eq!(in_hut.variants.cat, Some(CatVariant::AllBlack));
        assert!(in_hut.persistence_required);
        for seed in 1u32..=80 {
            let mut rng = seed;
            let mut cat = Mob::new(
                MobKind::Cat,
                Vector3::new(0.5, 64.0, 0.5),
                &mut rng,
            );
            finalize_structure_mob(&raw, &mut cat, &mut rng, false);
            assert!(cat.variants.cat.is_some());
            assert_ne!(
                cat.variants.cat,
                Some(CatVariant::AllBlack),
                "hors hutte : DEFAULT_SPAWNS n'inclut pas all_black"
            );
        }
    }
    /// Les projectiles vivants du registre traversent `entities.json` natif :
    /// snapshot → JSON → reset → restauration, et le reset de monde les vide.
    #[test]
    fn projectiles_vivants_traversent_entities_json() {
        use crate::entity::mob::projectile::{self, Projectile};
        let mut app = flat_app();
        projectile::clear_projectiles();
        let mut rng = 77u32;
        let eye = Point3::new(8.5, 70.0, 8.5);
        let mut arrow = Projectile::arrow_from_player(
            eye,
            Vector3::new(0.0, 0.05, 1.0),
            0.9,
            false,
            Vector3::new(0.0, 0.0, 0.0),
            true,
            &mut rng,
        );
        arrow.in_ground = true;
        arrow.in_ground_time = 12;
        arrow.life = 34;
        arrow.owner_index = None;
        projectile::spawn_projectile(arrow.clone());

        let snapshot = app.native_entities_snapshot();
        assert_eq!(snapshot.projectiles.len(), 1);
        assert_eq!(snapshot.projectiles[0].kind, "arrow");
        let json = serde_json::to_string(&snapshot).unwrap();
        let reread: crate::saves::SavedEntities = serde_json::from_str(&json).unwrap();
        assert_eq!(reread.projectiles.len(), 1);

        app.reset_native_dynamic_state();
        assert_eq!(projectile::projectile_count(), 0, "reset vide les projectiles");
        app.restore_native_entities(&reread);
        assert_eq!(projectile::projectile_count(), 1);
        projectile::with_projectiles(|list| {
            let p = &list[0];
            assert_eq!(p.kind, arrow.kind);
            assert_eq!(p.position, arrow.position);
            assert_eq!(p.velocity, arrow.velocity);
            assert!(p.in_ground);
            assert_eq!(p.in_ground_time, 12);
            assert_eq!(p.life, 34);
            assert_eq!(p.owner_kind, arrow.owner_kind);
        });
        projectile::clear_projectiles();
    }

}
