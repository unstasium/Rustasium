// world/block_entity/tnt.rs — TNT (`TntBlock` + `PrimedTnt`, Minecraft 1.20.1).
//
// Port de `mcp_reborn/.../block/TntBlock.java` et
// `.../entity/item/PrimedTnt.java` :
//   · **amorçage** (`TntBlock.explode`) : un `PrimedTnt` est posé au centre du
//     bloc (`x+0.5, y, z+0.5`), fuse **80** (`DEFAULT_FUSE_TIME`), vélocité
//     initiale `(−sin(a)·0.02, 0.2, −cos(a)·0.02)` (`a` aléatoire sur 2π) ;
//   · **déclencheurs** : signal redstone (`TntBlock.onPlace`/`neighborChanged`),
//     feu qui consume le bloc (`FireBlock.checkBurnOut` → `TntBlock.explode`,
//     cf. `world::block::edit_world`), briquet ou charge de feu
//     (`TntBlock.use`), **casse d'un TNT `unstable=true`**
//     (`TntBlock.playerWillDestroy`, [`player_will_destroy`] : amorçage à la
//     casse, pas seulement par le briquet/redstone), distributeur
//     (`DispenseItemBehavior` de `Blocks.TNT`) et explosion
//     (`TntBlock.wasExploded` : fuse `random.nextInt(80/4) + 80/8` = 10..29) ;
//   · **propriétaire** (`PrimedTnt.owner`, `setOwner`) : [`TntOwner`] — le
//     joueur qui amorce au briquet (`TntBlock.use` passe le `Player`) et, pour
//     un TNT amorcé par une explosion, le propriétaire de l'explosion
//     (`Explosion.getIndirectSourceEntity`, propagé par [`PrimedTnt::tick`]) ;
//   · **tick** (`PrimedTnt.tick`) : gravité 0.04, déplacement avec collisions
//     (`MoverType.SELF`, balayage Y/X/Z comme `ItemEntity`), traînée ×0.98,
//     rebond au sol ×(0.7, -0.5, 0.7), `fuse -= 1` ; à 0 → **explosion**
//     rayon **4.0** à `(x, y + 0.0625, z)` ([`super::explosion`]) ; sinon
//     **poussée par l'eau/lave** (`updateInWaterStateAndDoFluidPushing` →
//     [`crate::physics::fluid::do_fluid_pushing`], courants 0.014 / 0.0023333)
//     et fumée `SMOKE` à `(x, y + 0.5, z)` ;
//   · **clignotement** exposé par [`PrimedTnt::flash`] (`fuse / 5 % 2 == 0`,
//     `TntRenderer`) et [`PrimedTnt::scale`] (`fuse < 10`) — à consommer par le
//     rendu (hors périmètre).
//
// ── Registre et câblage ──────────────────────────────────────────────────────
// Les `PrimedTnt` vivent dans un **registre de module** (`thread_local`, même
// patron que `entity::mob::projectile`) : l'app n'a rien à câbler pour les ticks,
// [`World::tick`](crate::world::world::World::tick) sert la phase TNT
// (`world::tick`, phase 6, après la redstone — Vanilla : les entités tickent
// après les blocs/fluides). Les **dégâts aux entités** de l'explosion sont
// exposés par `explosion::take_pending_entity_damage` (cf.
// [`super::explosion`]).
//
// ── Câblage app (documenté, `app/**` hors périmètre) ─────────────────────
// **Briquet** (`TntBlock.use` : `Items.FLINT_AND_STEEL`/`FIRE_CHARGE`) : le
// `use_block` de l'app amorce avec le **propriétaire joueur** puis met le bloc
// à l'air ; la **casse** d'un TNT instable passe par [`player_will_destroy`]
// (`TntBlock.playerWillDestroy`) juste avant la mise à l'air du bloc cassé.
// Câblé dans `app/gameplay.rs` (hors périmètre, signalé au chef de projet) :
// ```ignore
// // app/gameplay.rs, `use_block` (briquet/charge de feu) :
// crate::world::block_entity::tnt::prime_at_by(
//     world, (bx, by, bz),
//     crate::world::block_entity::tnt::TntTrigger::FlintAndSteel,
//     Some(crate::world::block_entity::tnt::TntOwner::Player),
// );
// world.set_block_world(bx, by, bz, crate::world::chunk::BLOCK_AIR);
//
// // app/gameplay.rs, `update_mining_input` (avant `set_block_world(..., AIR)`) :
// crate::world::block_entity::tnt::player_will_destroy(
//     world, (bx, by, bz), self.game_mode.is_creative_like(),
// );
// ```
// Le feu qui consume un TNT passe déjà par `world::block::edit_world`
// (`TntTrigger::Fire`), la redstone par `redstone/dispense.rs`
// (`tnt_neighbor_update` → hook `ignite_tnt`) et le distributeur par
// `block_entity::dispenser`.
//
// ── Effets (`TntFx`) ─────────────────────────────────────────────────────
// `TntBlock.explode` joue `SoundEvents.TNT_PRIMED` (`SoundSource.BLOCKS`, 1.0,
// 1.0) à la position de l'entité et `PrimedTnt.tick` émet `ParticleTypes.SMOKE`
// à `(x, y + 0.5, z)` chaque tick (côté client en Vanilla). Le module publie
// ces effets dans la file [`take_pending_fx`], drainée par l'app :
// ```ignore
// for fx in crate::world::block_entity::tnt::take_pending_fx() {
//     match fx {
//         TntFx::Primed { pos } => audio.play_named("entity.tnt.primed",
//             crate::audio::SoundCategory::Blocks, pos, 1.0, 1.0),
//         TntFx::Smoke { pos } => renderer.particles_mut().spawn_smoke(pos),
//     }
// }
// ```
// `TntBlock.wasExploded` est **muet** (aucun son Vanilla) : le déclencheur
// `TntTrigger::Explosion` ne publie pas `TntFx::Primed`.
//
// **Attribution des dégâts/butin** : `PrimedTnt.owner` est le
// `DamageSource.getEntity()` de l'explosion (`Explosion.getIndirectSourceEntity`)
// — l'app qui applique les dégâts (`explosion::take_pending_entity_damage`) et
// tire le butin (`entity::drops::MobDeathContext`) en tient compte
// (`killed_by_player`, `killer` — voir [`TntOwner::death_killer`]).
//
// ── Écarts documentés (reste non porté) ─────────────────────────────────
// Écarts documentés :
//   · attribution des **dégâts/butin** au propriétaire : `PrimedTnt.owner` est
//     porté, propagé aux TNT en chaîne et publié par `super::explosion` dans
//     `EntityDamage.source` (`Explosion.getDamageSource().getEntity()`) ;
//     l'app applique les dégâts aux mobs via `Mob::hurt_from_explosion`
//     (crédit joueur, `killer` mob, ripostes) ; côté joueur, la source reste
//     reconstruite depuis le recul pour le blocage au bouclier ;
//   · propriétaire des TNT amorcés par une explosion **non-TNT** : les
//     boules de feu (`LargeFireball.onHit`) transmettent désormais leur
//     `Projectile.getOwner` via `explode_*_source` (`FireballExplosionEvent.owner`
//     → `getIndirectSourceEntity`) ; les autres explosions de l'app sans entité
//     source indirecte vivante (cristal/pilier de l'End, wagonnet TNT, ancre de
//     réapparition) gardent `owner = None` (Vanilla : `getIndirectSourceEntity`
//     null pour une source qui n'est ni `LivingEntity` ni `Projectile`). La
//     destruction d'un TNT par un **creeper** n'est pas un appel d'explosion de
//     l'app (`Creeper` ne détruit pas les blocs dans ce moteur) ; les chaînes
//     d'un TNT amorcé par un joueur **héritent** du propriétaire
//     (`PrimedTnt::tick` passe `self.owner` à `explode_with_decay_source`) ;
//   · `GameEvent.PRIME_FUSE` : émis par [`prime_at_by`]/[`prime_unchecked_by`]
//     pour les chemins `TntBlock.explode` (redstone, feu, casse joueur,
//     projectile, `onPlace`) avec le propriétaire comme entité source ;
//     `FlintAndSteel` est laissé à l'app (`app/gameplay.rs` émet déjà
//     `PrimeFuse` pour le briquet), `Explosion` (`wasExploded`) et
//     `Dispenser` n'en émettent pas comme Vanilla. Le distributeur émet
//     `GameEvent.ENTITY_PLACE` dans `dispenser.rs` ;
//   · `Entity.updateInWaterStateAndDoWaterCurrentPushing` : la poussée par les
//     courants d'eau/lave est portée (`physics::fluid::do_fluid_pushing`, qui
//     renvoie `touching`/`height`). `wasTouchingWater` n'influence ni le tick
//     ni le rendu de `PrimedTnt` ; `resetFallDistance` n'a pas de champ (le
//     TNT n'utilise pas `fallDistance`) ; `clearFire` n'a pas d'état (le TNT
//     n'a pas de ticks de feu : `PrimedTnt.tick` n'appelle pas `baseTick`) ;
//     `doWaterSplashEffect` n'est appelé par Vanilla que si
//     `!wasTouchingWater && !firstTick`, or `PrimedTnt.tick` ne passe jamais
//     par `Entity.baseTick` qui seul remet `firstTick` à faux : `firstTick`
//     reste vrai pour un TNT, donc Vanilla ne joue jamais l'éclaboussure ;
//   · `PrimedTnt` : la persistance native est portée (`entities.json`
//     `primed_tnt` : `position`, `velocity`, `fuse`, `on_ground`, comme
//     `PrimedTnt.addAdditionalSaveData` + base `Entity` ; `owner` non écrit
//     par Vanilla) ; pas de sérialisation NBT Java runtime dédiée (`tnt` brut
//     préservé à l'import/export) ; `isNoGravity` est toujours faux (pas
//     de champ) ; `noPhysics` non modélisé ; [`PrimedTnt::is_pickable`] et
//     [`PrimedTnt::eye_height`] (`getEyeHeight` = 0.15) sont exposés pour le
//     raycast/rendu ;
//   · `TntBlock.onProjectileHit` : [`on_projectile_hit`] est appelé par
//     `app::mobs::update_projectiles` sur l'impact bloc (flèche/trident en feu,
//     `mayInteract` : joueur → `GameMode`, mob → `mobGriefing`) avec le tireur
//     comme propriétaire quand son espèce est connue (`Projectile::owner_kind`) ;
//   · `TntBlock.onPlace` : [`on_place`] est appelé par
//     `app::gameplay::place_block` juste après l'écriture de l'état (TNT posé
//     sous signal → amorçage immédiat, état persisté air) ;
//   · **effets `TntFx`** : `app::frame` consomme [`take_pending_fx`] (son
//     `entity.tnt.primed` à la position du TNT, fumée `SMOKE`) ; les sons en
//     double de `app::gameplay` (briquet) et `block_entity/dispenser.rs`
//     (distributeur) ont été retirés.
use cgmath::Vector3;

use crate::entity::registry::MobKind;
use crate::entity::{rand01, rand_int};
use crate::physics;
use crate::world::world::{ChunkKey, World};

use super::Pos;

/// Fuse par défaut (`PrimedTnt.DEFAULT_FUSE_TIME`).
pub const TNT_FUSE: i32 = 80;
/// Rayon de l'explosion (`PrimedTnt.explode` : `float f = 4.0F`).
pub const TNT_RADIUS: f32 = 4.0;
/// Gravité par tick (`PrimedTnt.tick` : `deltaY -= 0.04`).
pub const TNT_GRAVITY: f32 = 0.04;
/// Largeur de l'AABB (`EntityType.TNT` : 0.98 × 0.98).
pub const TNT_WIDTH: f32 = 0.98;
/// Hauteur de l'AABB (`EntityType.TNT` : 0.98).
pub const TNT_HEIGHT: f32 = 0.98;
/// Décalage vertical du centre de l'explosion (`getY(0.0625)`).
pub const TNT_EXPLOSION_OFFSET: f32 = 0.0625;
/// `PrimedTnt.getEyeHeight` (1.20.1 : `0.15F`).
pub const TNT_EYE_HEIGHT: f32 = 0.15;

/// Id Prismarine de `minecraft:tnt` (`None` si les données ne sont pas
/// chargées — aucun repli numérique inventé).
pub fn tnt_block_id() -> Option<u16> {
    crate::minecraft_data::id_by_name("tnt")
}

/// Vrai si l'id de bloc est du TNT (comparaison par nom Prismarine).
pub fn is_tnt_block(id: u16) -> bool {
    id != 0 && crate::minecraft_data::block_name(id) == "tnt"
}

/// Déclencheur d'un amorçage (`TntBlock`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TntTrigger {
    /// Signal redstone (`TntBlock.onPlace`/`neighborChanged`).
    Redstone,
    /// Feu qui consume le bloc (`FireBlock.checkBurnOut` → `edit_world`).
    Fire,
    /// Briquet ou charge de feu (`TntBlock.use` et `DispenseItemBehavior` du
    /// briquet).
    FlintAndSteel,
    /// Distributeur (`DispenseItemBehavior` de `Blocks.TNT`).
    Dispenser,
    /// Cassé par un joueur alors que `unstable=true`
    /// (`TntBlock.playerWillDestroy`).
    PlayerBreak,
    /// Un autre TNT (ou une explosion) a explosé (`TntBlock.wasExploded` :
    /// fuse 10..29).
    Explosion,
    /// Projectile enflammé (`TntBlock.onProjectileHit` : fuse 80).
    Projectile,
}

impl TntTrigger {
    /// Fuse à l'amorçage : 80 partout sauf `wasExploded`
    /// (`random.nextInt(80 / 4) + 80 / 8`).
    fn fuse(self, rng: &mut u32) -> i32 {
        match self {
            TntTrigger::Explosion => rand_int(rng, (TNT_FUSE / 4) as u32) as i32 + TNT_FUSE / 8,
            _ => TNT_FUSE,
        }
    }
}

/// Propriétaire d'un TNT amorcé (`PrimedTnt.owner`, `LivingEntity` nullable —
/// `getOwner`/`setOwner`).
///
/// Le moteur n'a pas d'identité d'entité stable (même simplification que
/// [`crate::entity::projectile::ProjectileOwner`]) : l'espèce suffit à
/// attribuer dégâts et butin (`DamageSource.getEntity()`), ici l'**auteur**
/// indirect de l'explosion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TntOwner {
    /// Joueur (`TntBlock.use` : le `Player` qui amorce au briquet).
    Player,
    /// Mob (`LivingEntity` non joueur : source d'une explosion, projectile…).
    Mob(MobKind),
}

impl TntOwner {
    /// Attribution de butin (`DamageSource.getEntity()` → `killer`,
    /// `entity::drops::MobDeathContext::with_killer`).
    pub fn death_killer(self) -> crate::entity::drops::DeathKiller {
        match self {
            TntOwner::Player => crate::entity::drops::DeathKiller::Player,
            TntOwner::Mob(kind) => crate::entity::drops::DeathKiller::Mob(kind),
        }
    }
}

/// Un TNT amorcé (`PrimedTnt`) — entité physique légère.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PrimedTnt {
    /// Position des **pieds** (`Entity.getX/Y/Z`).
    pub position: Vector3<f32>,
    /// Position du tick précédent (`Entity.xOld/yOld/zOld`) : interpolation
    /// de rendu par `partialTick` (`LevelRenderer.renderEntity`).
    pub prev_position: Vector3<f32>,
    /// Vélocité en blocs/tick (`getDeltaMovement`).
    pub velocity: Vector3<f32>,
    /// Ticks restants avant l'explosion (`getFuse`).
    pub fuse: i32,
    /// Au sol (`onGround`, rebond amorti).
    pub on_ground: bool,
    /// Propriétaire (`PrimedTnt.owner`, `setOwner`) : dégâts et butin de
    /// l'explosion lui sont attribués.
    pub owner: Option<TntOwner>,
}

impl PrimedTnt {
    /// AABB à la position courante (`EntityType.TNT` 0.98 × 0.98).
    pub fn aabb(&self) -> physics::collision::Aabb {
        physics::collision::Aabb::new(
            cgmath::Point3::new(self.position.x, self.position.y, self.position.z),
            TNT_WIDTH,
            TNT_HEIGHT,
        )
    }

    /// `PrimedTnt.getEyeHeight` (`0.15F`).
    pub fn eye_height(&self) -> f32 {
        TNT_EYE_HEIGHT
    }

    /// Position interpolée au `partialTick` de la frame
    /// (`LevelRenderer.renderEntity` : `Mth.lerp(partial, xOld, getX())`).
    pub fn render_position(&self, partial: f32) -> Vector3<f32> {
        let p = crate::render::models::lerp_render_position(
            [
                self.prev_position.x,
                self.prev_position.y,
                self.prev_position.z,
            ],
            [self.position.x, self.position.y, self.position.z],
            partial,
        );
        Vector3::new(p[0], p[1], p[2])
    }

    /// `PrimedTnt.isPickable` = `!isRemoved()` : un TNT du registre est vivant
    /// tant que sa fuse n'est pas échue (`tick_all` retire les `fuse <= 0`).
    pub fn is_pickable(&self) -> bool {
        self.fuse > 0
    }

    /// `Entity.isNoGravity` : faux par défaut (`NoGravity` n'est pas
    /// persisté/modélisé sur `PrimedTnt` dans le moteur).
    pub fn is_no_gravity(&self) -> bool {
        false
    }

    /// `TntRenderer` : bloc blanc clignotant quand `fuse / 5 % 2 == 0`.
    pub fn flash(&self) -> bool {
        self.fuse / 5 % 2 == 0
    }

    /// `TntRenderer` : pulsation d'échelle quand `fuse + 1 < 10`
    /// (`f = 1 − (fuse + 1)/10`, `1 + f⁴ × 0.3`), sinon 1.
    pub fn scale(&self) -> f32 {
        if self.fuse as f32 + 1.0 >= 10.0 {
            return 1.0;
        }
        let f = (1.0 - (self.fuse as f32 + 1.0) / 10.0).clamp(0.0, 1.0);
        1.0 + f * f * f * f * 0.3
    }

    /// Un tick (`PrimedTnt.tick`). À fuse 0 : explosion rayon 4 au centre du
    /// bloc, les chunks touchés sont ajoutés à `dirty`.
    pub fn tick(&mut self, world: &mut World, dirty: &mut Vec<ChunkKey>) {
        self.prev_position = self.position;
        // Gravité (`if (!isNoGravity()) deltaY -= 0.04`).
        self.velocity.y -= TNT_GRAVITY;

        // `move(MoverType.SELF, delta)` : balayage Y → X → Z (comme
        // `ItemEntity.move_and_collide`), puis annulation des composantes
        // bloquées.
        let aabb = self.aabb();
        let dy = physics::collision::sweep_axis(world, &aabb, self.velocity.y, 1);
        self.position.y += dy;
        let mut on_ground = false;
        if self.velocity.y < 0.0 && dy > self.velocity.y + physics::EPSILON {
            on_ground = true;
        }
        let aabb = self.aabb();
        let dx = physics::collision::sweep_axis(world, &aabb, self.velocity.x, 0);
        self.position.x += dx;
        let aabb = self.aabb();
        let dz = physics::collision::sweep_axis(world, &aabb, self.velocity.z, 2);
        self.position.z += dz;
        if (dx - self.velocity.x).abs() > physics::EPSILON {
            self.velocity.x = 0.0;
        }
        if (dz - self.velocity.z).abs() > physics::EPSILON {
            self.velocity.z = 0.0;
        }
        if (dy - self.velocity.y).abs() > physics::EPSILON {
            self.velocity.y = 0.0;
        }
        self.on_ground = on_ground;

        // `Entity.move` → `tryCheckInsideBlocks` → `HoneyBlock.entityInside` :
        // glissement le long du miel (`doSlideMovement`) puis
        // `maybeDoSlideEffects` (deux tirages `nextInt(5)` : son
        // `block.honey_block.slide` vol./ton 1, puis 5 particules `BLOCK` de
        // miel via l'événement 53). Placé avant `scale(0.98)` comme Vanilla
        // (`Entity.move` appelé au début de `PrimedTnt.tick`).
        {
            let aabb = self.aabb();
            let mut rng = std::mem::replace(&mut world.random_tick_rng, 1);
            if rng == 0 {
                rng = 1;
            }
            let slid = crate::world::block::environment::entity_inside_honey_slide(
                world,
                [aabb.min.x, aabb.min.y, aabb.min.z],
                [aabb.max.x, aabb.max.y, aabb.max.z],
                [self.position.x, self.position.y, self.position.z],
                on_ground,
                TNT_WIDTH,
                &mut self.velocity,
                None,
            );
            world.random_tick_rng = rng;
            if slid {
                let mut rng = world.random_tick_rng;
                let sound_roll = crate::entity::rand_int(&mut rng, 5);
                let particle_roll = crate::entity::rand_int(&mut rng, 5);
                world.random_tick_rng = rng;
                let (sound, particles) =
                    crate::world::block::environment::honey_slide_effect_rolls(
                        sound_roll,
                        particle_roll,
                    );
                PENDING_FX.with(|slot| {
                    slot.borrow_mut().push(TntFx::HoneySlide {
                        pos: [
                            self.position.x as f64,
                            self.position.y as f64,
                            self.position.z as f64,
                        ],
                        sound,
                        particles,
                    })
                });
            }
        }

        // Traînée ×0.98 puis rebond amorti au sol (`multiply(0.7, -0.5, 0.7)`).
        self.velocity *= 0.98;
        if on_ground {
            self.velocity.x *= 0.7;
            self.velocity.y *= -0.5;
            self.velocity.z *= 0.7;
        }

        // `fuse--` ; à 0 : `discard()` puis `explode()`.
        self.fuse -= 1;
        if self.fuse <= 0 {
            let center = [
                self.position.x as f64,
                (self.position.y + TNT_EXPLOSION_OFFSET) as f64,
                self.position.z as f64,
            ];
            // `TntBlock.wasExploded` : chaque TNT détruit par l'explosion est
            // amorcé avec `Explosion.getIndirectSourceEntity()` = `owner` du
            // `PrimedTnt` source (`Explosion.source instanceof PrimedTnt` →
            // `getOwner()`), d'où la propagation par `explode_with_decay_source`.
            let decay = world.tnt_explosion_drop_decay;
            let outcome = super::explosion::explode_with_decay_source(
                world,
                center,
                TNT_RADIUS,
                decay,
                self.owner,
            );
            dirty.extend(outcome.dirty);
        } else {
            // `updateInWaterStateAndDoFluidPushing` : poussée des courants
            // d'eau (0.014) et de lave (0.0023333, 0.007 en dimension
            // ultra-chaude) ; `isPushedByFluid()` est vrai et le TNT n'est pas
            // un `Player` (vecteur normalisé).
            let ultra_warm =
                world.dimension == crate::world::gen::dimension::Dimension::Nether;
            let aabb = self.aabb();
            physics::fluid::do_fluid_pushing(
                world,
                &aabb,
                &mut self.velocity,
                ultra_warm,
                false,
            );
            // Fumée (`level.addParticle(ParticleTypes.SMOKE, x, y + 0.5, z)`,
            // côté client en Vanilla).
            PENDING_FX.with(|slot| {
                slot.borrow_mut().push(TntFx::Smoke {
                    pos: [
                        self.position.x as f64,
                        self.position.y as f64 + 0.5,
                        self.position.z as f64,
                    ],
                })
            });
        }
    }
}

// ───────────────────────────── Registre (TNT amorcés) ────────────────────────

thread_local! {
    /// TNT amorcés vivants — servis par la phase TNT de
    /// [`crate::world::tick::World::tick`] (`tick_all`).
    static PRIMED: std::cell::RefCell<Vec<PrimedTnt>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// Effets en attente (son `entity.tnt.primed`, fumée `SMOKE`) — drainés par
    /// [`take_pending_fx`].
    static PENDING_FX: std::cell::RefCell<Vec<TntFx>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Effet d'ambiance publié par le module (cf. « Effets » dans l'en-tête) :
/// son de `TntBlock.explode` et fumée de `PrimedTnt.tick`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TntFx {
    /// `SoundEvents.TNT_PRIMED` (`SoundSource.BLOCKS`, volume 1.0, ton 1.0) à
    /// la position de l'entité — `TntBlock.explode` et `DispenseItemBehavior`
    /// de `Blocks.TNT` (**pas** `TntBlock.wasExploded`, muet).
    Primed { pos: [f64; 3] },
    /// `ParticleTypes.SMOKE` à `(x, y + 0.5, z)` — `PrimedTnt.tick`, un par
    /// tick tant que la fuse est amorcée.
    Smoke { pos: [f64; 3] },
    /// `HoneyBlock.maybeDoSlideEffects` sur un TNT amorcé qui glisse le long
    /// d'un bloc de miel : son `block.honey_block.slide` si `sound`, puis
    /// événement 53 → 5 particules `BLOCK` de miel si `particles`.
    HoneySlide {
        pos: [f64; 3],
        sound: bool,
        particles: bool,
    },
}

/// Retire les effets en attente (l'app joue les sons, émet les particules).
pub fn take_pending_fx() -> Vec<TntFx> {
    PENDING_FX.with(|slot| std::mem::take(&mut *slot.borrow_mut()))
}

/// Vide la file d'effets (tests, changement de monde).
pub fn clear_pending_fx() {
    PENDING_FX.with(|slot| slot.borrow_mut().clear());
}

/// `TntBlock.explode` : amorce un TNT au centre du bloc `pos`. **Ne touche pas
/// au bloc** : les appelants le retirent (`neighborChanged`, briquet, feu).
/// `false` si `pos` n'est pas du TNT. Sans propriétaire (les appels Java
/// correspondants passent `null` — voir [`prime_at_by`]).
pub fn prime_at(world: &mut World, pos: Pos, trigger: TntTrigger) -> bool {
    prime_at_by(world, pos, trigger, None)
}

/// [`prime_at`] avec le **propriétaire** (`PrimedTnt.owner`, `setOwner`) :
/// [`TntOwner::Player`] pour `TntBlock.use` (briquet/charge de feu tenus par le
/// joueur), le propriétaire de l'explosion pour `wasExploded` (propagé par
/// [`PrimedTnt::tick`]) — les autres chemins Java passent `null`.
pub fn prime_at_by(
    world: &mut World,
    pos: Pos,
    trigger: TntTrigger,
    owner: Option<TntOwner>,
) -> bool {
    let block = world.get_block_world(pos.0, pos.1, pos.2);
    if !is_tnt_block(block) {
        return false;
    }
    prime_unchecked_by(world, pos, trigger, owner)
}

/// Amorce un TNT **sans vérifier le bloc** de `pos` : utilisé par le
/// distributeur (`DispenseItemBehavior` de `Blocks.TNT` — le TNT vient d'un
/// item, la case devant est quelconque).
pub fn prime_unchecked(world: &mut World, pos: Pos, trigger: TntTrigger) -> bool {
    prime_unchecked_by(world, pos, trigger, None)
}

/// [`prime_unchecked`] avec le propriétaire (voir [`prime_at_by`]).
pub fn prime_unchecked_by(
    world: &mut World,
    pos: Pos,
    trigger: TntTrigger,
    owner: Option<TntOwner>,
) -> bool {
    let mut rng = world.random_tick_rng;
    // `new PrimedTnt(level, x + 0.5, y, z + 0.5, owner)` : angle aléatoire,
    // vélocité `(−sin(a)·0.02, 0.2, −cos(a)·0.02)`.
    let angle = rand01(&mut rng) as f64 * std::f64::consts::TAU;
    let fuse = trigger.fuse(&mut rng);
    world.random_tick_rng = rng;
    let position = Vector3::new(pos.0 as f32 + 0.5, pos.1 as f32, pos.2 as f32 + 0.5);
    // `TntBlock.explode` : `playSound(TNT_PRIMED, BLOCKS, 1.0, 1.0)` à la
    // position de l'entité (idem `DispenseItemBehavior` de `Blocks.TNT`) ;
    // `TntBlock.wasExploded` est muet.
    if trigger != TntTrigger::Explosion {
        PENDING_FX.with(|slot| {
            slot.borrow_mut().push(TntFx::Primed {
                pos: [position.x as f64, position.y as f64, position.z as f64],
            })
        });
    }
    // `TntBlock.explode(level, pos, owner)` : `level.gameEvent(owner,
    // GameEvent.PRIME_FUSE, pos)` (centre du bloc). `wasExploded` n'émet rien ;
    // le distributeur passe par `DispenseItemBehavior` (ENTITY_PLACE, émis
    // dans `dispenser.rs`) ; le briquet joueur est émis par l'app.
    if !matches!(
        trigger,
        TntTrigger::Explosion | TntTrigger::Dispenser | TntTrigger::FlintAndSteel
    ) {
        let mut context =
            crate::world::game_event::GameEventContext::new(false, None);
        if let Some(owner) = owner {
            let (kind, is_player) = match owner {
                TntOwner::Player => (Some("player"), true),
                TntOwner::Mob(mob) => (Some(mob.path()), false),
            };
            context = context.with_entity(
                crate::world::game_event::GameEventEntity::living(
                    kind, is_player, true, 0,
                ),
            );
        }
        crate::world::game_event::emit(
            world,
            crate::world::game_event::GameEvent::PrimeFuse,
            [pos.0 as f64 + 0.5, pos.1 as f64 + 0.5, pos.2 as f64 + 0.5],
            context,
        );
    }
    PRIMED.with(|slot| {
        slot.borrow_mut().push(PrimedTnt {
            position,
            prev_position: position,
            velocity: Vector3::new(
                -(angle.sin() as f32) * 0.02,
                0.2,
                -(angle.cos() as f32) * 0.02,
            ),
            fuse,
            on_ground: false,
            owner,
        })
    });
    true
}

/// `TntBlock.playerWillDestroy` : un TNT `unstable=true` cassé par un joueur
/// **hors créatif** s'amorce (`TntBlock.explode`, propriétaire `null` — le
/// `Player` n'est pas transmis par ce chemin Java).
///
/// Le bloc n'est pas retiré ici (`ServerPlayerGameMode.destroyBlock` le fait
/// après) et ne tombe pas : `loot_tables/blocks/tnt.json` ne lâche le TNT que
/// pour `unstable=false` (`minecraft_data::loot`). Renvoie `true` si un TNT a
/// été amorcé.
pub fn player_will_destroy(world: &mut World, pos: Pos, creative: bool) -> bool {
    if creative {
        return false;
    }
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if !is_tnt_block(crate::world::block::block_of_state(state)) {
        return false;
    }
    if crate::world::block::property(state, "unstable") != Some("true") {
        return false;
    }
    prime_at(world, pos, TntTrigger::PlayerBreak)
}

/// Adaptateur lecture seule pour `hasNeighborSignal(pos)` (`Level` →
/// `SignalGetter`), comme [`super::skull::has_neighbor_signal`].
struct SignalView<'a>(&'a World);

impl crate::redstone::RedstoneWorld for SignalView<'_> {
    fn get_state(&self, pos: Pos) -> u16 {
        self.0.get_state_world(pos.0, pos.1, pos.2)
    }
    fn set_state(&mut self, _pos: Pos, _state: u16) -> bool {
        false
    }
    fn block_id(&self, state: u16) -> u16 {
        crate::world::block::block_of_state(state)
    }
    fn schedule_tick(&mut self, _pos: Pos, _delay: u8) {}
}

/// `Level.hasNeighborSignal(pos)`.
fn has_neighbor_signal(world: &World, pos: Pos) -> bool {
    crate::redstone::power_at(&SignalView(world), pos) > 0
}

/// `TntBlock.onPlace(state, level, pos, oldState, movedByPiston)` :
/// si le bloc précédent n'était pas déjà du TNT (`!oldState.is(state.getBlock())`)
/// et que la position est sous signal voisin, le TNT s'amorce
/// (`TntBlock.explode(level, pos)` sans propriétaire) et le bloc est retiré
/// (`removeBlock(pos, false)`, sans drop -> mise à l'air directe, sans repasser
/// par `edit_world` qui ré-amorcerait une mise à l'air de TNT).
///
/// Retourne `true` si un TNT a été amorcé. Appelé par le point de pose après
/// l'écriture de l'état du bloc (câblage `ui`/`app` hors périmètre).
pub fn on_place(world: &mut World, pos: Pos, old_block: u16) -> bool {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let block = crate::world::block::block_of_state(state);
    if !is_tnt_block(block) || old_block == block {
        return false;
    }
    if !has_neighbor_signal(world, pos) {
        return false;
    }
    if prime_at(world, pos, TntTrigger::Redstone) {
        world.set_state_world(pos.0, pos.1, pos.2, crate::world::chunk::BLOCK_AIR);
        return true;
    }
    false
}

/// `TntBlock.onProjectileHit(level, state, hit, projectile)` :
/// `if (!level.isClientSide)` : si le projectile est **enflammé**
/// (`projectile.isOnFire()`) et peut interagir avec le bloc
/// (`projectile.mayInteract(level, blockpos)`), le TNT s'amorce avec le
/// propriétaire du projectile s'il est vivant (`entity instanceof LivingEntity`)
/// et le bloc est retiré (`removeBlock(blockpos, false)`).
///
/// `owner` est le `TntOwner` du tireur du projectile (`None` pour un
/// projectile sans propriétaire ou non vivant) ; `may_interact` reproduit
/// `Projectile.mayInteract` (joueur hors aventure, etc.). Retourne `true` si
/// le TNT a été amorcé.
pub fn on_projectile_hit(
    world: &mut World,
    pos: Pos,
    owner: Option<TntOwner>,
    is_on_fire: bool,
    may_interact: bool,
) -> bool {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if !is_tnt_block(crate::world::block::block_of_state(state)) {
        return false;
    }
    if !is_on_fire || !may_interact {
        return false;
    }
    if prime_at_by(world, pos, TntTrigger::Projectile, owner) {
        world.set_state_world(pos.0, pos.1, pos.2, crate::world::chunk::BLOCK_AIR);
        return true;
    }
    false
}

/// Un pas de 20 Hz pour tous les TNT amorcés (`PrimedTnt.tick`), explosions et
/// amorçages en chaîne compris. Renvoie les chunks dont un bloc a changé.
pub fn tick_all(world: &mut World) -> Vec<ChunkKey> {
    let list = take_primed();
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let mut kept: Vec<PrimedTnt> = Vec::new();
    for mut tnt in list {
        tnt.tick(world, &mut dirty);
        if tnt.fuse > 0 {
            kept.push(tnt);
        }
    }
    // Les TNT amorcés par une explosion en chaîne sont déjà dans le registre :
    // on **ajoute** les survivants, on ne remplace pas la liste.
    PRIMED.with(|slot| slot.borrow_mut().extend(kept));
    dirty
}

/// Nombre de TNT amorcés vivants (tests, diagnostic).
pub fn primed_count() -> usize {
    PRIMED.with(|slot| slot.borrow().len())
}

/// Accès **lecture seule** au registre des TNT amorcés (rendu :
/// `TntRenderer` ne doit pas retirer la liste que le tick consomme).
pub fn with_primed<R>(f: impl FnOnce(&[PrimedTnt]) -> R) -> R {
    PRIMED.with(|slot| f(&slot.borrow()))
}

/// Retire la liste des TNT amorcés (tests, changement de monde).
pub fn take_primed() -> Vec<PrimedTnt> {
    PRIMED.with(|slot| std::mem::take(&mut *slot.borrow_mut()))
}

/// Vide le registre (tests, changement de monde).
pub fn clear_primed() {
    PRIMED.with(|slot| slot.borrow_mut().clear());
}

/// Copie l'état courant des TNT amorcés (sauvegarde native).
pub fn snapshot_primed() -> Vec<PrimedTnt> {
    with_primed(|list| list.to_vec())
}

/// Remplace le registre par une liste restaurée (les TNT en attente d'un
/// monde précédent ne doivent pas subsister).
pub fn restore_primed(list: Vec<PrimedTnt>) {
    PRIMED.with(|slot| *slot.borrow_mut() = list);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block_entity::test_lock;
    use crate::world::chunk::{Chunk, BLOCK_STONE};
    use std::sync::{Arc, Mutex};

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    /// Monde à un chunk vide (pas de worldgen) + sol de pierre sous `y`.
    fn flat_world(seed: u32) -> World {
        let mut world = World::with_seed(seed);
        world
            .chunks
            .insert((0, 0), Arc::new(Mutex::new(Chunk::new(0, 0))));
        for x in 0..16 {
            for z in 0..16 {
                world.set_block_world(x, 299, z, BLOCK_STONE);
            }
        }
        world
    }

    /// `TntBlock.explode` : position au centre, fuse 80, vélocité initiale
    /// verticale 0.2, angle aléatoire borné à 0.02 horizontalement.
    #[test]
    fn prime_poses_primed_tnt_with_fuse_80() {
        data();
        let _guard = test_lock();
        clear_primed();
        let mut world = flat_world(1);
        world.set_block_world(8, 300, 8, tnt_block_id().unwrap());
        assert!(prime_at(&mut world, (8, 300, 8), TntTrigger::Redstone));
        let list = take_primed();
        assert_eq!(list.len(), 1);
        let tnt = list[0];
        assert_eq!(tnt.fuse, TNT_FUSE);
        assert_eq!(tnt.position, Vector3::new(8.5, 300.0, 8.5));
        assert!((tnt.velocity.y - 0.2).abs() < 1e-6);
        assert!(tnt.velocity.x.abs() <= 0.02 && tnt.velocity.z.abs() <= 0.02);
        assert!(
            !prime_at(&mut world, (8, 299, 8), TntTrigger::Redstone),
            "pierre : refusé"
        );
        // `TntBlock.explode` : `gameEvent(owner, GameEvent.PRIME_FUSE, pos)`.
        assert!(
            world.vibration_log.iter().any(|(_, event, pos)| {
                *event == crate::world::game_event::GameEvent::PrimeFuse
                    && pos[0] == 8.5
                    && pos[1] == 300.5
                    && pos[2] == 8.5
            }),
            "PRIME_FUSE émis au centre du bloc : {:?}",
            world.vibration_log
        );
        clear_primed();
    }

    /// Chaîne : un TNT détruit par une explosion s'amorce avec un fuse court
    /// (`wasExploded` : 10..29).
    #[test]
    fn explosion_trigger_uses_short_chain_fuse() {
        data();
        let _guard = test_lock();
        clear_primed();
        let mut world = flat_world(2);
        world.set_block_world(8, 300, 8, tnt_block_id().unwrap());
        assert!(prime_at(&mut world, (8, 300, 8), TntTrigger::Explosion));
        let tnt = take_primed()[0];
        assert!(
            (10..=29).contains(&tnt.fuse),
            "fuse de chaîne : {}",
            tnt.fuse
        );
        // `TntBlock.wasExploded` est muet : aucun `PRIME_FUSE`.
        assert!(
            !world
                .vibration_log
                .iter()
                .any(|(_, event, _)| *event == crate::world::game_event::GameEvent::PrimeFuse),
            "wasExploded n'émet pas PRIME_FUSE"
        );
        clear_primed();
    }

    /// `PrimedTnt.tick` : gravité + fuse décrémenté ; l'explosion à fuse 0
    /// détruit les blocs autour et le registre se vide.
    #[test]
    fn tick_counts_down_and_explodes_at_zero() {
        data();
        let _guard = test_lock();
        clear_primed();
        let mut world = flat_world(3);
        // TNT au-dessus d'un sol de pierre ; fuse forcé à 2 pour un test court.
        PRIMED.with(|slot| {
            slot.borrow_mut().push(PrimedTnt {
                position: Vector3::new(8.5, 300.0, 8.5),
                prev_position: Vector3::new(8.5, 300.0, 8.5),
                velocity: Vector3::new(0.0, 0.0, 0.0),
                fuse: 2,
                on_ground: false,
                owner: None,
            })
        });
        let dirty = tick_all(&mut world);
        assert!(dirty.is_empty(), "fuse 1 : pas encore d'explosion");
        assert_eq!(primed_count(), 1);
        let dirty = tick_all(&mut world);
        assert_eq!(primed_count(), 0, "explosé");
        assert!(!dirty.is_empty(), "des blocs ont été détruits");
        assert_eq!(
            world.get_block_world(8, 299, 8),
            crate::world::chunk::BLOCK_AIR,
            "le sol est creusé"
        );
        clear_primed();
    }

    /// Fuse 80 : exactement 80 ticks avant l'explosion (le bloc est retiré à
    /// l'amorçage, comme `TntBlock.neighborChanged` — sinon l'explosion le
    /// détruirait et amorcerait un TNT en chaîne).
    #[test]
    fn fuse_80_ticks_before_explosion() {
        data();
        let _guard = test_lock();
        clear_primed();
        let mut world = flat_world(4);
        world.set_block_world(8, 300, 8, tnt_block_id().unwrap());
        assert!(prime_at(&mut world, (8, 300, 8), TntTrigger::Redstone));
        world.set_block_world(8, 300, 8, crate::world::chunk::BLOCK_AIR);
        for _ in 0..79 {
            tick_all(&mut world);
        }
        assert_eq!(primed_count(), 1, "encore en vie à 79 ticks");
        tick_all(&mut world);
        assert_eq!(primed_count(), 0, "explosé au 80e tick");
        clear_primed();
    }

    /// Gravité et rebond : la vélocité verticale tombe sur le sol, le TNT
    /// reste posé dessus (pas de traversée).
    #[test]
    fn gravity_settles_on_ground() {
        data();
        let _guard = test_lock();
        clear_primed();
        let mut world = flat_world(5);
        PRIMED.with(|slot| {
            slot.borrow_mut().push(PrimedTnt {
                position: Vector3::new(8.5, 302.0, 8.5),
                prev_position: Vector3::new(8.5, 302.0, 8.5),
                velocity: Vector3::new(0.0, 0.0, 0.0),
                fuse: 200,
                on_ground: false,
                owner: None,
            })
        });
        for _ in 0..40 {
            tick_all(&mut world);
        }
        let list = take_primed();
        assert_eq!(list.len(), 1);
        assert!(
            list[0].position.y >= 300.0 - 0.01,
            "posé sur la pierre ({})",
            list[0].position.y
        );
        assert!(list[0].position.y <= 300.0 + 0.01);
        assert!(list[0].on_ground, "au sol");
        clear_primed();
    }

    /// Clignotement et pulsation (`TntRenderer`) : `fuse / 5` pair → flash,
    /// `fuse + 1 < 10` → échelle > 1.
    #[test]
    fn flash_and_scale_follow_fuse() {
        let mut tnt = PrimedTnt {
            position: Vector3::new(0.0, 0.0, 0.0),
            prev_position: Vector3::new(0.0, 0.0, 0.0),
            velocity: Vector3::new(0.0, 0.0, 0.0),
            fuse: 10,
            on_ground: false,
            owner: None,
        };
        assert!(tnt.flash(), "fuse 10 : 10/5 = 2 pair");
        assert_eq!(tnt.scale(), 1.0, "fuse 10 : pas encore de pulsation");
        tnt.fuse = 9;
        assert!(!tnt.flash(), "9/5 = 1 impair");
        assert_eq!(tnt.scale(), 1.0, "9 + 1 = 10 : pas de pulsation");
        tnt.fuse = 8;
        assert!(tnt.scale() > 1.0, "fuse 8 : pulsation (8 + 1 < 10)");
    }

    /// `TntBlock.playerWillDestroy` : un TNT `unstable=true` cassé par un
    /// joueur **hors créatif** s'amorce (fuse 80, propriétaire nul) ; créatif
    /// ou TNT stable : rien. Le butin suit `loot_tables/blocks/tnt.json`
    /// (`unstable=false` requis pour tomber).
    #[test]
    fn unstable_tnt_primes_when_broken_by_player() {
        data();
        let _guard = test_lock();
        clear_primed();
        clear_pending_fx();
        let mut world = flat_world(7);
        let tnt = tnt_block_id().unwrap();
        let unstable = crate::world::block::state_with(tnt, &[("unstable", "true")]).unwrap();
        world.set_state_world(8, 300, 8, unstable);
        world.set_block_world(9, 300, 8, tnt); // stable (état par défaut)

        assert!(
            !player_will_destroy(&mut world, (9, 300, 8), false),
            "TNT stable : la casse n'amorce rien"
        );
        assert!(
            !player_will_destroy(&mut world, (8, 300, 8), true),
            "créatif : rien (`!player.isCreative()`)"
        );
        assert_eq!(primed_count(), 0);
        assert!(player_will_destroy(&mut world, (8, 300, 8), false));
        let list = take_primed();
        assert_eq!(list.len(), 1, "amorçage à la casse");
        assert_eq!(list[0].fuse, TNT_FUSE);
        assert_eq!(
            list[0].owner, None,
            "`explode(level, pos)` : le `Player` n'est pas transmis"
        );

        // `loot_tables/blocks/tnt.json` : `unstable=false` requis pour tomber.
        let mut rng = 1u32;
        let drops = crate::minecraft_data::loot::roll_block_drops(
            "tnt",
            &crate::minecraft_data::loot::LootContext::with_state(unstable),
            &mut rng,
        );
        assert!(drops.is_empty(), "un TNT instable ne se droppe pas : {drops:?}");
        let drops = crate::minecraft_data::loot::roll_block_drops(
            "tnt",
            &crate::minecraft_data::loot::LootContext::with_state(
                crate::world::block::default_state(tnt),
            ),
            &mut rng,
        );
        assert_eq!(drops.len(), 1, "TNT stable : l'item tombe");
        clear_primed();
        clear_pending_fx();
    }

    /// `TntBlock.use` : le joueur qui amorce au briquet est le **propriétaire**
    /// (`PrimedTnt.owner`) ; les chemins Java qui passent `null` (redstone,
    /// feu, distributeur, casse) ne l'attribuent pas.
    #[test]
    fn flint_and_steel_attributes_player_owner() {
        data();
        let _guard = test_lock();
        clear_primed();
        clear_pending_fx();
        let mut world = flat_world(8);
        let tnt = tnt_block_id().unwrap();
        world.set_block_world(8, 300, 8, tnt);
        assert!(prime_at_by(
            &mut world,
            (8, 300, 8),
            TntTrigger::FlintAndSteel,
            Some(TntOwner::Player)
        ));
        let list = take_primed();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].owner, Some(TntOwner::Player));
        assert_eq!(TntOwner::Player.death_killer(), crate::entity::drops::DeathKiller::Player);

        // Redstone : `TntBlock.explode(level, pos)` sans `LivingEntity`.
        world.set_block_world(8, 300, 8, tnt);
        assert!(prime_at(&mut world, (8, 300, 8), TntTrigger::Redstone));
        assert_eq!(take_primed()[0].owner, None);
        clear_primed();
        clear_pending_fx();
    }

    /// `TntBlock.wasExploded` + `Explosion.getIndirectSourceEntity` : un TNT
    /// détruit par l'explosion d'un TNT amorcé par un joueur **hérite** de son
    /// propriétaire, avec le fuse court de chaîne (10..29).
    #[test]
    fn chain_explosion_inherits_owner_and_short_fuse() {
        data();
        let _guard = test_lock();
        clear_primed();
        clear_pending_fx();
        let mut world = flat_world(9);
        // Bloc TNT sous l'explosion (les rayons le traversent) + TNT amorcé par
        // un joueur posé dessus, fuse 1 → il explose ce tick-ci.
        world.set_block_world(8, 300, 8, tnt_block_id().unwrap());
        PRIMED.with(|slot| {
            slot.borrow_mut().push(PrimedTnt {
                position: Vector3::new(8.5, 301.0, 8.5),
                prev_position: Vector3::new(8.5, 301.0, 8.5),
                velocity: Vector3::new(0.0, 0.0, 0.0),
                fuse: 1,
                on_ground: false,
                owner: Some(TntOwner::Player),
            })
        });
        tick_all(&mut world);
        let chained = take_primed();
        assert_eq!(chained.len(), 1, "un TNT amorcé en chaîne");
        assert!(
            (10..=29).contains(&chained[0].fuse),
            "fuse court : {}",
            chained[0].fuse
        );
        assert_eq!(
            chained[0].owner,
            Some(TntOwner::Player),
            "`Explosion.getIndirectSourceEntity` = propriétaire du TNT"
        );
        clear_primed();
        clear_pending_fx();
    }

    /// `PrimedTnt.tick` → `Entity.move` → `tryCheckInsideBlocks` →
    /// `HoneyBlock.entityInside` : un TNT amorcé qui frôle un bloc de miel
    /// glisse (vitesse verticale ramenée à -0.05 puis ×0.98) et publie son
    /// effet `HoneySlide` avec deux tirages `nextInt(5)`.
    #[test]
    fn primed_tnt_glisse_sur_le_miel_et_publie_ses_effets() {
        data();
        let _guard = test_lock();
        clear_primed();
        clear_pending_fx();
        let mut world = flat_world(11);
        let honey = crate::minecraft_data::id_by_name("honey_block").unwrap();
        world.set_block_world(5, 301, 5, honey);
        world.random_tick_rng = 77;
        PRIMED.with(|slot| {
            slot.borrow_mut().push(PrimedTnt {
                position: Vector3::new(6.46, 300.9, 5.5),
                prev_position: Vector3::new(6.46, 300.9, 5.5),
                velocity: Vector3::new(0.0, -0.2, 0.0),
                fuse: 5,
                on_ground: false,
                owner: None,
            })
        });
        let mut ref_rng = 77u32;
        let sound_roll = crate::entity::rand_int(&mut ref_rng, 5);
        let particle_roll = crate::entity::rand_int(&mut ref_rng, 5);
        let (sound, particles) = crate::world::block::environment::honey_slide_effect_rolls(
            sound_roll,
            particle_roll,
        );
        tick_all(&mut world);
        let list = take_primed();
        assert_eq!(list.len(), 1);
        let vy = list[0].velocity.y;
        // `doSlideMovement` (-0.05) puis `scale(0.98)` de `PrimedTnt.tick`.
        assert!((vy + 0.049).abs() < 1e-5, "vy = {vy}");
        let fx = take_pending_fx();
        assert!(
            fx.contains(&TntFx::HoneySlide {
                pos: [list[0].position.x as f64, list[0].position.y as f64, list[0].position.z as f64],
                sound,
                particles,
            }),
            "effet HoneySlide attendu : {fx:?}"
        );
        assert_eq!(world.random_tick_rng, ref_rng);
        clear_primed();
        clear_pending_fx();
    }

    /// `PrimedTnt.tick` + `updateInWaterStateAndDoFluidPushing` : le TNT amorcé
    /// est **poussé par un courant** d'eau (0.014 vers l'est, même géométrie
    /// que `physics::fluid`).
    #[test]
    fn water_current_pushes_primed_tnt() {
        data();
        let _guard = test_lock();
        clear_primed();
        clear_pending_fx();
        let mut world = flat_world(10);
        use crate::world::fluid::{fluid_source_state, fluid_state, FluidKind};
        // Source à (8,300,8) + eau qui coule (level 1) à l'est : courant +X.
        world.set_state_world(8, 300, 8, fluid_source_state(FluidKind::Water));
        world.set_state_world(9, 300, 8, fluid_state(FluidKind::Water, 1));
        PRIMED.with(|slot| {
            slot.borrow_mut().push(PrimedTnt {
                position: Vector3::new(8.5, 300.0, 8.5),
                prev_position: Vector3::new(8.5, 300.0, 8.5),
                velocity: Vector3::new(0.0, 0.0, 0.0),
                fuse: 200,
                on_ground: false,
                owner: None,
            })
        });
        tick_all(&mut world);
        let list = take_primed();
        assert_eq!(list.len(), 1);
        assert!(
            (list[0].velocity.x - 0.014).abs() < 1e-6,
            "vx = {} (poussée du courant)",
            list[0].velocity.x
        );
        assert!(list[0].velocity.z.abs() < 1e-6, "vz = {}", list[0].velocity.z);
        clear_primed();
        clear_pending_fx();
    }

    /// `TntBlock.explode` (son `entity.tnt.primed`) et `PrimedTnt.tick` (fumée
    /// `SMOKE` par tick, pas à la fuse échue) : la file `take_pending_fx` suit
    /// exactement les points d'émission Java ; `wasExploded` est muet.
    #[test]
    fn fx_queue_follows_java_emission_points() {
        data();
        let _guard = test_lock();
        clear_primed();
        clear_pending_fx();
        let mut world = flat_world(11);
        world.set_block_world(8, 300, 8, tnt_block_id().unwrap());
        assert!(prime_at(&mut world, (8, 300, 8), TntTrigger::Redstone));
        assert_eq!(
            take_pending_fx(),
            vec![TntFx::Primed {
                pos: [8.5, 300.0, 8.5]
            }],
            "`SoundEvents.TNT_PRIMED` à la position de l'entité"
        );

        // `TntBlock.wasExploded` : aucun son.
        world.set_block_world(8, 300, 8, tnt_block_id().unwrap());
        assert!(prime_at(&mut world, (8, 300, 8), TntTrigger::Explosion));
        assert!(take_pending_fx().is_empty(), "`wasExploded` est muet");

        // Un tick amorcé : une fumée à `(x, y + 0.5, z)` ; à la fuse échue,
        // l'explosion ne fume pas.
        clear_primed();
        PRIMED.with(|slot| {
            slot.borrow_mut().push(PrimedTnt {
                position: Vector3::new(8.5, 300.0, 8.5),
                prev_position: Vector3::new(8.5, 300.0, 8.5),
                velocity: Vector3::new(0.0, 0.0, 0.0),
                fuse: 2,
                on_ground: false,
                owner: None,
            })
        });
        tick_all(&mut world);
        assert_eq!(
            take_pending_fx(),
            vec![TntFx::Smoke {
                pos: [8.5, 300.5, 8.5]
            }]
        );
        tick_all(&mut world);
        assert!(
            take_pending_fx().is_empty(),
            "fuse échue : pas de fumée (l'explosion est portée par `super::explosion`)"
        );
        clear_primed();
        clear_pending_fx();
    }

    /// `Explosion.getIndirectSourceEntity` pour une explosion **non-TNT** :
    /// `explode_with_decay_source` (creeper, lit…) transmet `source` aux TNT
    /// détruits (`TntBlock.wasExploded` → `PrimedTnt.owner`), tandis que la
    /// variante sans source laisse `owner = None`.
    #[test]
    fn explosion_source_propagates_owner_to_primed_tnt() {
        data();
        let _guard = test_lock();
        clear_primed();
        clear_pending_fx();
        let tnt = tnt_block_id().unwrap();
        // TNT au sol à 1 bloc du centre (rayon 4) : détruit par l'explosion.
        let mut world = flat_world(20);
        world.set_block_world(9, 300, 8, tnt);
        let source = Some(TntOwner::Mob(MobKind::Creeper));
        super::super::explosion::explode_with_decay_source(
            &mut world,
            [8.5, 300.5, 8.5],
            4.0,
            true,
            source,
        );
        let list = take_primed();
        assert!(!list.is_empty(), "le TNT proche est amorcé en chaîne");
        assert!(
            list.iter().all(|primed| primed.owner == source),
            "tous les TNT détruits héritent de la source indirecte : {list:?}"
        );
        assert_eq!(world.get_block_world(9, 300, 8), crate::world::chunk::BLOCK_AIR);

        // Sans source : `owner = None`.
        clear_primed();
        let mut world = flat_world(21);
        world.set_block_world(9, 300, 8, tnt);
        super::super::explosion::explode_with_decay(
            &mut world,
            [8.5, 300.5, 8.5],
            4.0,
            true,
        );
        let list = take_primed();
        assert!(!list.is_empty());
        assert!(list.iter().all(|primed| primed.owner.is_none()));
        clear_primed();
        clear_pending_fx();
    }

    /// `TntBlock.onPlace` : poser un TNT sur une case sous signal l'amorce
    /// immédiatement et retire le bloc ; sans signal ou si l'ancien bloc était
    /// déjà du TNT (`!oldState.is(block)`), rien.
    #[test]
    fn on_place_primes_tnt_under_signal_only() {
        data();
        let _guard = test_lock();
        clear_primed();
        clear_pending_fx();
        let _ = crate::redstone::install_block_registry(
            crate::minecraft_data::id_by_name,
            crate::minecraft_data::block_name,
        );
        let _ = crate::redstone::install_state_accessors(
            crate::world::block::property,
            crate::world::block::state_with_over,
            crate::world::block::default_state,
        );
        let tnt = tnt_block_id().unwrap();
        let source = crate::minecraft_data::id_by_name("redstone_block")
            .expect("redstone_block");
        let mut world = flat_world(22);
        // TNT posé à côté d'un bloc de redstone : `hasNeighborSignal` vrai.
        world.set_block_world(9, 300, 8, source);
        world.set_block_world(8, 300, 8, tnt);
        assert!(
            on_place(&mut world, (8, 300, 8), crate::world::chunk::BLOCK_AIR),
            "signal voisin → amorçage"
        );
        assert_eq!(world.get_block_world(8, 300, 8), crate::world::chunk::BLOCK_AIR);
        let list = take_primed();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].fuse, TNT_FUSE);
        assert_eq!(list[0].owner, None, "`TntBlock.explode(level, pos)` sans owner");
        assert_eq!(
            take_pending_fx(),
            vec![TntFx::Primed { pos: [8.5, 300.0, 8.5] }]
        );

        // Sans signal : pas d'amorçage.
        clear_primed();
        let mut world = flat_world(23);
        world.set_block_world(8, 300, 8, tnt);
        assert!(!on_place(&mut world, (8, 300, 8), crate::world::chunk::BLOCK_AIR));
        assert_eq!(world.get_block_world(8, 300, 8), tnt);
        assert!(take_primed().is_empty());

        // Ancien état déjà TNT (`oldState.is(block)`) : pas de ré-amorçage.
        let mut world = flat_world(24);
        world.set_block_world(9, 300, 8, source);
        world.set_block_world(8, 300, 8, tnt);
        assert!(!on_place(&mut world, (8, 300, 8), tnt));
        assert_eq!(world.get_block_world(8, 300, 8), tnt);
        assert!(take_primed().is_empty());
        clear_primed();
        clear_pending_fx();
    }

    /// `TntBlock.onProjectileHit` : projectile enflammé + `mayInteract` →
    /// amorçage (propriétaire du projectile) et retrait ; projectile éteint ou
    /// interaction refusée → TNT intact.
    #[test]
    fn on_projectile_hit_requires_fire_and_interaction() {
        data();
        let _guard = test_lock();
        clear_primed();
        clear_pending_fx();
        let tnt = tnt_block_id().unwrap();
        let owner = Some(TntOwner::Player);

        let mut world = flat_world(25);
        world.set_block_world(8, 300, 8, tnt);
        assert!(!on_projectile_hit(&mut world, (8, 300, 8), owner, false, true));
        assert!(!on_projectile_hit(&mut world, (8, 300, 8), owner, true, false));
        assert_eq!(world.get_block_world(8, 300, 8), tnt, "TNT intact");
        assert!(take_primed().is_empty());

        assert!(on_projectile_hit(&mut world, (8, 300, 8), owner, true, true));
        assert_eq!(world.get_block_world(8, 300, 8), crate::world::chunk::BLOCK_AIR);
        let primed = take_primed();
        assert_eq!(primed.len(), 1);
        assert_eq!(primed[0].owner, owner);
        assert_eq!(primed[0].fuse, TNT_FUSE);
        assert_eq!(
            take_pending_fx(),
            vec![TntFx::Primed { pos: [8.5, 300.0, 8.5] }]
        );
        // Bloc non-TNT : refusé.
        assert!(!on_projectile_hit(&mut world, (8, 300, 8), owner, true, true));
        clear_primed();
        clear_pending_fx();
    }

    /// Constantes et prédicats `PrimedTnt` : `getEyeHeight` 0.15, `isPickable`
    /// (`!isRemoved` = encore vivant), `isNoGravity` faux par défaut.
    #[test]
    fn primed_tnt_eye_height_pickable_and_gravity() {
        let tnt = PrimedTnt {
            position: Vector3::new(0.0, 0.0, 0.0),
            prev_position: Vector3::new(0.0, 0.0, 0.0),
            velocity: Vector3::new(0.0, 0.0, 0.0),
            fuse: 5,
            on_ground: false,
            owner: None,
        };
        assert_eq!(tnt.eye_height(), 0.15);
        assert_eq!(TNT_EYE_HEIGHT, 0.15);
        assert!(tnt.is_pickable());
        assert!(!tnt.is_no_gravity());
        let mut removed = tnt;
        removed.fuse = 0;
        assert!(!removed.is_pickable(), "fuse échue = entité retirée");
    }

    /// Interpolation de rendu : `prev_position` conserve la position du tick
    /// précédent (`xOld/yOld/zOld`) et `render_position(partial)` interpole
    /// linéairement vers la position courante (saut de téléportation ignoré).
    #[test]
    fn primed_tnt_position_interpolee_entre_deux_ticks() {
        let mut tnt = PrimedTnt {
            position: Vector3::new(2.0, 64.0, 3.0),
            prev_position: Vector3::new(2.0, 64.0, 3.0),
            velocity: Vector3::new(0.0, 0.0, 0.0),
            fuse: 80,
            on_ground: false,
            owner: None,
        };
        tnt.prev_position = tnt.position;
        tnt.position = Vector3::new(2.5, 64.25, 3.0);
        let half = tnt.render_position(0.5);
        assert!((half.x - 2.25).abs() < 1e-6);
        assert!((half.y - 64.125).abs() < 1e-6);
        assert!((half.z - 3.0).abs() < 1e-6);
        assert_eq!(tnt.render_position(1.0), tnt.position);
        assert_eq!(tnt.render_position(0.0), tnt.prev_position);
        // Saut > seuil (téléportation) : pose courante sans glissement.
        tnt.prev_position = Vector3::new(100.0, 64.0, 100.0);
        assert_eq!(tnt.render_position(0.5), tnt.position);
    }
}
