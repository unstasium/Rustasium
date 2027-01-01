// render/particles.rs - Fondation pure du système de particules (Vanilla 1.20.1).
//
// Ce module ne touche ni wgpu ni l'UI : il ne fait que simuler des particules
// et produire des `ParticleRenderData` prêtes pour un futur pass GPU. Il est
// volontairement déterministe (RNG xorshift32 ensemencé) afin que les tests et
// les replays soient reproductibles.
//
// Références Java (client 1.20.1, décompilé) :
// - `net.minecraft.client.particle.ParticleEngine` : registre des types,
//   `createParticle`, limite et tick global ;
// - `net.minecraft.client.particle.Particle` : champs `x/y/z`, `xd/yd/zd`,
//   `age`, `lifetime`, `gravity`, `rCol/gCol/bCol/alpha`, `quadSize` ;
// - `net.minecraft.client.particle.TextureSheetParticle` : quad texturé,
//   taille `0.1` par défaut, fondu (`alpha`) en fin de vie ;
// - `net.minecraft.client.particle.TerrainParticle` (casse/dust de bloc),
//   `CritParticle`, `ExplodeParticle`, `HugeExplosionParticle`,
//   `SplashParticle`, `BubbleParticle`, `SmokeParticle`, `LargeSmokeParticle`,
//   `FlameParticle`, `LavaParticle`, `PortalParticle`, `NoteParticle`,
//   `HeartParticle`, `HappyVillagerParticle`, `AngryVillagerParticle`,
//   `EnchantmentTableParticle`, `DripParticle`, `RainParticle`,
//   `SnowflakeParticle`, `AshParticle`, `SoulParticle`, `GlowParticle`,
//   `CampfireSmokeParticle`, `WaxOnParticle`, `WaxOffParticle`,
//   `SculkSoulParticle`, `ElectricSparkParticle`, `TotemParticle`,
//   `DragonBreathParticle`, `AttackSweepParticle`, `DustParticle`,
//   `PlayerCloudParticle.SneezeProvider` (`ParticleTypes.SNEEZE`),
//   `BreakingItemParticle` (`ParticleTypes.ITEM`), `DripParticle` (miel, larme
//   d'obsidienne, spore de fleur de spore), `ReversePortalParticle`,
//   `BubbleColumnUpParticle`, `WaterCurrentDownParticle`, `SuspendedParticle`
//   (spore en suspension), `CherryParticle`, `SuspendedTownParticle`
//   (mycélium, `EGG_CRACK`), `SculkChargeParticle`,
//   `SculkChargePopParticle`, `SonicBoomParticle`, `WhiteAshParticle`,
//   `ExplodeParticle.Provider` (`POOF`), `CritParticle.MagicProvider`
//   (`ENCHANTED_HIT`), `EnchantmentTableParticle.NautilusProvider`,
//   `SpellParticle.InstantProvider`, `BubblePopParticle`,
//   `SuspendedParticle` (`UNDERWATER`, `CRIMSON_SPORE`, `WARPED_SPORE`),
//   `DripParticle.createNectarFallParticle`, `SquidInkParticle.GlowInkProvider`,
//   `GlowParticle.ScrapeProvider` et
//   `SuspendedTownParticle.DolphinSpeedProvider`.
//
// Les intervalles de durée/taille et les constantes `gravity`/`friction`
// ci-dessous sont dérivés des constructeurs Java (formules `random.nextFloat()`
// bornées), pas inventés : par exemple `8 / (r·0.8 + 0.2)` donne [8, 40]
// ticks, `quadSize = 0.1·(r·0.5 + 0.5)·2` donne [0.1, 0.2] (demi-largeur).
// Le quad Rust allant de -0.5 à +0.5, `Particle.size` stocke la **largeur
// totale** (`2 × quadSize`), d'où des plages deux fois plus grandes.
//
// Écarts assumés par rapport à Vanilla :
// - collisions de bloc : `Particle.move` est porté (AABB `bbWidth = bbHeight`
//   par type, `Entity.collideBoundingBox` = `physics::collision::sweep_movement`,
//   vitesse limite 100², `xd`/`zd` remis à 0 sur blocage, `onGround` → traînée
//   horizontale ×0.7, `speedUpWhenYMotionIsBlocked` ×1.1) quand un monde est
//   lié (`bind_world`, verrou `try_lock` non bloquant) ; `hasPhysics=false`
//   respecté (`Crit`, `DragonBreath`, `Enchantment`, `Heart`, `Glow`…).
//   `stoppedByCollision` et `onGround` sont mémorisés (`Particle.move`) : une
//   particule dont la chute est bloquée reste figée aux ticks suivants ; la
//   largeur dynamique de `WakeParticle` reste 0.01 et `CherryParticle` utilise
//   `size/2` exact ; les types dont `tick` Java ne bouge pas (`HugeExplosion`)
//   gardent leur intégration sans déplacement ; les trajectoires
//   paramétriques sont portées : `PortalParticle` (origine + vitesse ×
//   `1-(-f+2f²)` + remontée `1-f`), `ReversePortalParticle`
//   (`+= velocity·f`), `EnchantmentTableParticle` (origine + vitesse·`1-f` −
//   `(1-f)⁴·1.2`), traînée supplémentaire de `SnowflakeParticle`
//   (`×0.95`/`×0.9`) et assombrissement de `CritParticle` (`gCol ×0.96`,
//   `bCol ×0.9`) ;
// - **éclairage** : chaque particule échantillonne la `LightTexture` du monde
//   (`Particle.getLightColor` + surcharges Vanilla `FlameParticle`,
//   `LavaParticle`, `GlowParticle`, `PortalParticle`/`EnchantmentTableParticle`,
//   `SoulParticle` émissif, `DripParticle` lumineux, `AttackSweepParticle`,
//   `HugeExplosionParticle`, `SimpleAnimatedParticle`, `ShriekParticle`,
//   `VibrationSignalParticle`). `FallingDust` et `DustColorTransition` sont
//   portés (`BlockParticleOption`/`DustColorTransitionOptions`). Écarts
//   documentés : `TerrainParticle` ne
//   relit pas `getLightColor` au pos exact (base au centre de la particule,
//   ou `FULL_SKY` si le chunk n'est pas chargé et hors session) ; l'éclairage
//   utilise `age / lifetime` sans `partialTick` (écart < 1 tick) ; sans monde
//   lié (tests/rendu hors session), repli `FULL_SKY` ;
// - la casse de bloc échantillonne bien la texture du bloc (`TerrainParticle`,
//   cellule 4×4), via l'atlas dynamique et son second bind group ; la teinte
//   biome de l'herbe/des feuilles n'est pas appliquée (0.6 de Vanilla) ;
// - `BlockDust` (`ParticleTypes.BLOCK`/`BLOCK_MARKER` / `/particle block`) porte
//   l'id du bloc ; couleur par défaut `0,6` neutre (`block_break_color`, comme
//   `TerrainParticle` sans teinte) et `0,6 × BlockColors` par
//   `spawn_block_break_tinted` (herbe/feuilles/eau teintées par biome) ;
//   `FallingDust` porte l'id du bloc et sa couleur `BlockColors`/`getDustColor`
//   (`DustColorTransition` porte ses couleurs et l'échelle de commande via
//   `spawn_dust_burst`/`spawn_dust_color_transition_burst` ; l'état précis des
//   propriétés d'un bloc (ex. `oak_stairs[facing=…]`) n'est pas distingué pour
//   la teinte, seule la couleur du bloc compte comme `BlockColors`).
//   randomisées `from`/`to` par particule) ;
// - l'émetteur `ExplosionEmitter` (`HugeExplosionSeedParticle`, NoRender) ne
//   génère pas ses particules filles : il n'est simplement pas rendu ;
// - animation des sprites : `setSpriteFromAge` indexe exactement
//   `SpriteSet.get(age, lifetime) = age × (len − 1) / lifetime` ; les familles
//   `pickSprite` (portail, table d'enchantement, portail inversé, mycélium,
//   pétales de cerisier) tirent leur frame à la naissance (RNG xorshift du
//   système, au lieu du `RandomSource` Java) ;
// - `roll` est porté par `SculkCharge` (bits dans la variante) et par
//   `CherryLeaves` (`CherryParticle.roll`/`rotSpeed`/`spinAcceleration`) ;
// - `EGG_CRACK` (`SuspendedTownParticle.EggCrackProvider`) applique la
//   réduction `×0.02` des vitesses du constructeur `SuspendedTownParticle`,
//   sans la normalisation aléatoire du constructeur `Particle` à 6 arguments ;
// - le nombre de particules est plafonné (`MAX_PARTICLES`, identique à
//   `ParticleEngine.MAX_PARTICLES_PER_LAYER`).

use std::collections::HashMap;
use std::hash::BuildHasherDefault;
use std::sync::{Arc, Mutex, OnceLock};

use cgmath::Vector3;

use crate::world::world::ChunkHasher;

use crate::minecraft_data::{FireworkExplosion, FireworkShape, Fireworks};
use crate::world::chunk::light::{block_light_of, pack_light, sky_light_of, FULL_SKY};
use crate::world::fluid::{
    fluid_of_state_or_waterlogged, fluid_own_height_or_waterlogged, FluidKind,
};
use crate::world::world::World;

/// Plafond dur du système (particules vivantes). Identique à
/// `ParticleEngine.MAX_PARTICLES_PER_LAYER` (1.20.1).
pub const MAX_PARTICLES: usize = 16_384;

/// Plafond par appel de `spawn` (limite moteur, pas Vanilla : Vanilla n'a pas
/// de plafond par appel). Quatre appels saturent déjà `MAX_PARTICLES`.
pub const MAX_SPAWN_PER_CALL: usize = 4_096;

/// Nombre maximal de ticks simulés par appel de `tick` (borne moteur du pire
/// cas, sans équivalent Vanilla).
const MAX_TICK_STEP: u32 = 1_000;

// ─────────────────────────── Éclairage (`getLightColor`) ─────────────────────

/// Handle vers le `World`, câblé par `app/frame.rs` (même approche que la
/// météo : le `Renderer` ne transporte pas le monde). Sert uniquement à
/// échantillonner `get_light_world` lors de la préparation des instances.
static WORLD_HANDLE: OnceLock<Mutex<Option<Arc<Mutex<World>>>>> = OnceLock::new();

fn world_slot() -> &'static Mutex<Option<Arc<Mutex<World>>>> {
    WORLD_HANDLE.get_or_init(|| Mutex::new(None))
}

/// Publie le `World` courant pour l'éclairage des particules.
pub fn bind_world(world: &Arc<Mutex<World>>) {
    let mut slot = world_slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let same = slot
        .as_ref()
        .is_some_and(|bound| Arc::ptr_eq(bound, world));
    if !same {
        *slot = Some(world.clone());
    }
}

fn bound_world() -> Option<Arc<Mutex<World>>> {
    world_slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

/// `Particle.getLightColor` + surcharges 1.20.1 : à partir de la lumière
/// packée du bloc (`sky << 4 | block`), renvoie la lumière packée utilisée
/// comme coordonnée de la `LightTexture`. `age01 = age / lifetime` borné.
///
/// Correspondances Vanilla :
/// - `15728880` (`0xF000F0` : bloc 15 + ciel 15) : `SimpleAnimatedParticle`
///   (`EndRod`, `Firework`/`SparkParticle`, `Totem`), `HugeExplosionParticle`,
///   `AttackSweepParticle` ;
/// - `240` (bloc 15, ciel 0) : `ShriekParticle`, `VibrationSignalParticle`,
///   `SoulParticle.EmissiveProvider` (`SculkSoul`), `DripParticle` lumineux
///   (`DrippingObsidianTear`) ;
/// - `LavaParticle` : bloc 15, ciel conservé ;
/// - `FlameParticle` (`Flame`/`SoulFlame`/`SmallFlame`) et `GlowParticle`
///   (`Glow`/`WaxOn`/`WaxOff`/`ElectricSpark`) : bloc += `(age01 · 15)`
///   (échelle 0..240), plafonné à 15 ;
/// - `PortalParticle` / `ReversePortal` / `EnchantmentTableParticle` :
///   ciel += `age01⁴ · 15` (échelle 0..240), plafonné à 15.
pub fn particle_light_color(kind: ParticleKind, age01: f32, base: u8) -> u8 {
    use ParticleKind::*;
    let sky = sky_light_of(base) as u32;
    let block = block_light_of(base) as u32;
    let f = age01.clamp(0.0, 1.0);
    let full = pack_light(15, 15);
    match kind {
        HugeExplosion | SonicBoom | SweepAttack | EndRod | Firework { .. } | Totem => full,
        Shriek | Vibration | SculkSoul | DrippingObsidianTear | FallingObsidianTear
        | LandingObsidianTear | SculkCharge { .. } | SculkChargePop => pack_light(0, 15),
        Lava => pack_light(sky as u8, 15),
        Flame | SmallFlame | SoulFlame | Glow | WaxOn | WaxOff | ElectricSpark | Scrape => {
            // `j += (int)(f * 15.0F * 16.0F)` sur l'octet 0..240, plafonné 240.
            let b = (block * 16 + (f * 15.0 * 16.0) as u32).min(240);
            pack_light(sky as u8, (b / 16) as u8)
        }
        Enchantment | Nautilus | Portal | ReversePortal => {
            // `f *= f; f *= f; k += (int)(f * 15.0F * 16.0F)` sur l'octet ciel.
            let q = f * f * f * f;
            let s = (sky * 16 + (q * 15.0 * 16.0) as u32).min(240);
            pack_light((s / 16) as u8, block as u8)
        }
        _ => base,
    }
}

/// Traînée par défaut (`Particle.friction = 0.98F`).
const DEFAULT_FRICTION: f32 = 0.98;

/// Accélération verticale Vanilla par unité de gravité (`Particle.tick` :
/// `yd -= 0.04 * gravity`). Les classes qui appliquent `gravity` directement
/// (`WaterDropParticle`, `SplashParticle`, `DripParticle`) stockent une
/// gravité équivalente (`accélération / 0.04`).
const GRAVITY_PER_TICK: f32 = 0.04;

// ─────────────────────── Collision `Particle.move` ──────────────────────────

/// `Particle.MAXIMUM_COLLISION_VELOCITY_SQUARED` = `100²` : au-delà, Vanilla
/// ignore la collision pour ce tick (téléportations/particules rapides).
const MAX_COLLISION_VELOCITY_SQUARED: f32 = 100.0 * 100.0;

/// `Particle.hasPhysics` (1.20.1) : faux uniquement pour les classes qui
/// mettent `hasPhysics = false` dans leur constructeur.
fn particle_has_physics(kind: ParticleKind) -> bool {
    use ParticleKind::*;
    !matches!(
        kind,
        CriticalHit
            | DamageIndicator
            | EnchantedHit // CritParticle (+ DamageIndicator/Magic)
            | DragonBreath
            | Enchantment
            | Nautilus // EnchantmentTableParticle (+ Nautilus)
            | InstantEffect // SpellParticle.InstantProvider
            | Underwater
            | CrimsonSpore
            | WarpedSpore
            | WhiteAsh // SuspendedParticle / WhiteAshParticle
            | Dolphin // SuspendedTownParticle
            | Scrape // GlowParticle
            | Heart
            | AngryVillager // HeartParticle (+ AngryVillagerProvider)
            | Sneeze // PlayerCloudParticle
            | Cloud // PlayerCloudParticle.NormalProvider
            | SculkCharge { .. }
            | SculkChargePop
            | EntityEffect // SpellParticle
            | AmbientEntityEffect
            | Witch
            | CurrentDown // WaterCurrentDownParticle
            | SporeBlossomAir // SuspendedParticle
            | Glow
            | WaxOn
            | WaxOff
            | ElectricSpark // GlowParticle (+ providers)
    )
}

/// `Particle.speedUpWhenYMotionIsBlocked` (1.20.1) : `BaseAshSmokeParticle`,
/// `HeartParticle`, `SpellParticle`, `NoteParticle`, `DustParticleBase`,
/// `GlowParticle`.
fn particle_speeds_up_when_y_blocked(kind: ParticleKind) -> bool {
    use ParticleKind::*;
    matches!(
        kind,
        Smoke
            | LargeSmoke
            | Ash
            | WhiteAsh // BaseAshSmokeParticle (+ WhiteAsh)
            | Heart
            | AngryVillager
            | Note
            | Dust { .. }
            | DustColorTransition { .. }
            | EntityEffect
            | AmbientEntityEffect
            | InstantEffect
            | Witch
            | Glow
            | WaxOn
            | WaxOff
            | ElectricSpark
            | Scrape
    )
}

/// Largeur/hauteur de l'AABB `Particle.setSize` (défaut `0.2 × 0.2`).
/// `CherryParticle` appelle `setSize(f, f)` avec `f = quadSize = size/2`.
fn particle_bb_size(kind: ParticleKind, size: f32) -> f32 {
    use ParticleKind::*;
    match kind {
        Rain | Fishing | DrippingWater | DrippingDripstoneWater | DrippingDripstoneLava
        | DrippingLava | DrippingHoney | DrippingObsidianTear | FallingWater | FallingLava
        | FallingDripstoneWater | FallingDripstoneLava | FallingHoney | FallingObsidianTear
        | LandingLava | LandingHoney | LandingObsidianTear | FallingSporeBlossom
        | FallingNectar | Underwater | CrimsonSpore | WarpedSpore => 0.01,
        Bubble | BubbleColumnUp | HappyVillager | Composter | Mycelium | EggCrack | Dolphin => 0.02,
        CampfireSmoke | CampfireSignalSmoke => 0.25,
        CherryLeaves => (size * 0.5).max(0.0),
        _ => 0.2,
    }
}

/// `Particle.move` : gravité déjà appliquée par l'appelant, déplace la
/// particule de `velocity` avec collision de bloc (quand `world` est fourni et
/// que `hasPhysics` est vrai), remet `xd`/`zd` à zéro sur blocage, applique
/// `speedUpWhenYMotionIsBlocked` et renvoie `onGround` (`dy < 0` bloqué).
fn particle_move(p: &mut Particle, world: Option<&World>) -> bool {
    // `Particle.move` : `if (!this.stoppedByCollision)` — une particule posée
    // reste figée (position, `onGround` inchangé) malgré la gravité/le RNG.
    if p.stopped_by_collision {
        return p.on_ground;
    }
    let orig = p.velocity;
    let mut moved = orig;
    if let Some(world) = world {
        if particle_has_physics(p.kind)
            && (orig.x != 0.0 || orig.y != 0.0 || orig.z != 0.0)
            && orig.x * orig.x + orig.y * orig.y + orig.z * orig.z
                < MAX_COLLISION_VELOCITY_SQUARED
        {
            let bb = particle_bb_size(p.kind, p.size);
            let half = bb * 0.5;
            let aabb = crate::physics::collision::Aabb {
                min: cgmath::Point3::new(
                    p.position.x - half,
                    p.position.y,
                    p.position.z - half,
                ),
                max: cgmath::Point3::new(
                    p.position.x + half,
                    p.position.y + bb,
                    p.position.z + half,
                ),
            };
            moved = crate::physics::collision::sweep_movement(world, &aabb, orig);
        }
    }
    let old_y = p.position.y;
    if moved.x != 0.0 || moved.y != 0.0 || moved.z != 0.0 {
        p.position += moved;
    }
    // `if (Math.abs(d1) >= 1.0E-5F && Math.abs(p_107247_) < 1.0E-5F)`
    // `stoppedByCollision = true;` (Java : `d1` = dy avant collision, le
    // second = dy après collision).
    if orig.y.abs() >= 1.0e-5 && moved.y.abs() < 1.0e-5 {
        p.stopped_by_collision = true;
    }
    p.on_ground = orig.y != moved.y && orig.y < 0.0;
    if orig.x != moved.x {
        p.velocity.x = 0.0;
    }
    if orig.z != moved.z {
        p.velocity.z = 0.0;
    }
    if p.on_ground {
        // Vitesse verticale annulée à l'impact (la particule est de toute
        // façon figée par `stoppedByCollision` au tick suivant).
        p.velocity.y = 0.0;
    }
    if particle_speeds_up_when_y_blocked(p.kind) && p.position.y == old_y {
        p.velocity.x *= 1.1;
        p.velocity.z *= 1.1;
    }
    p.on_ground
}

/// Types de particules courantes de Vanilla 1.20.1.
///
/// `BlockBreak` porte l'id moteur du bloc (0..1002) pour dériver sa teinte ;
/// les autres variantes n'ont pas besoin de contexte de bloc. `BlockDust`
/// correspond à `TerrainParticle` sans état de bloc (teinte neutre) ; il sera
/// enrichi en `BlockParticleOption` quand le contexte bloc sera disponible.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ParticleKind {
    /// Casse de bloc : `TerrainParticle` (`LevelRenderer.addDestroyBlockEffect`).
    /// `u`/`v` sélectionnent une cellule 4×4 de la texture du bloc
    /// (`TerrainParticle.getU0/getU1`, `uo/vo = random.nextFloat() * 3`).
    BlockBreak { block_id: u16, u: u8, v: u8 },
    /// Poussière de bloc : `TerrainParticle` (`ParticleTypes.BLOCK` /
    /// `BLOCK_MARKER`, commande `/particle block …`), teinte du bloc
    /// (`BlockColors`, facteur `0,6` comme `TerrainParticle`).
    BlockDust { block_id: u16 },
    /// Poussière qui tombe d'un bloc (`ParticleTypes.FALLING_DUST`,
    /// `BlockParticleOption` + `FallingDustParticle`) : teinte du bloc
    /// (`BlockColors`, ou `FallingBlock.getDustColor` pour les blocs tombants),
    /// sprites `generic_7..0`.
    FallingDust { block_id: u16 },
    /// Coup critique : `CritParticle`.
    CriticalHit,
    /// Explosion normale : `ExplodeParticle`.
    Explosion,
    /// Émetteur de grosse explosion : `HugeExplosionParticle`.
    ExplosionEmitter,
    /// Éclaboussure d'eau : `SplashParticle`.
    Splash,
    /// Bulle d'eau : `BubbleParticle`.
    Bubble,
    /// Encre de calmar : `SquidInkParticle` (`ParticleTypes.SQUID_INK` /
    /// `GLOW_SQUID_INK`), sprites `generic_7..0`, gravité conditionnelle
    /// (`yd -= 0.0074` dans l'air), alpha qui décroît après la moitié de vie.
    SquidInk,
    /// Sillage de pêche : `WakeParticle` (`ParticleTypes.FISHING`).
    Fishing,
    /// Crachat de lama : `SpitParticle` (`ParticleTypes.SPIT`), `ExplodeParticle`
    /// avec gravité 0,5.
    Spit,
    /// Traînée du projectile de shulker : `EndRodParticle`
    /// (`ParticleTypes.END_ROD`).
    EndRod,
    /// Fumée : `SmokeParticle`.
    Smoke,
    /// Grosse fumée : `LargeSmokeParticle`.
    LargeSmoke,
    /// Flamme : `FlameParticle`.
    Flame,
    /// Lave : `LavaParticle`.
    Lava,
    /// Portail du Nether : `PortalParticle`.
    Portal,
    /// Éternuement de panda : `PlayerCloudParticle.SneezeProvider`
    /// (`ParticleTypes.SNEEZE`, `sneeze.json` generic_7 → generic_0, teinte
    /// (200, 50, 120), alpha 0.4).
    Sneeze,
    /// Nuage (`ParticleTypes.CLOUD`) : `PlayerCloudParticle.NormalProvider`
    /// (`cloud.json` generic_7 → generic_0, gris `1 − rand·0,3`, alpha 1).
    Cloud,
    /// Note de jukebox : `NoteParticle` (couleur aléatoire par note).
    Note,
    /// Cœur : `HeartParticle`.
    Heart,
    /// Villageois heureux : `HappyVillagerParticle`.
    HappyVillager,
    /// Composteur rempli : `SuspendedTownParticle.ComposterFillProvider`
    /// (`ParticleTypes.COMPOSTER`, sprite `glint`, durée 3..7 ticks).
    Composter,
    /// Villageois en colère : `AngryVillagerParticle`.
    AngryVillager,
    /// Table d'enchantement : `EnchantmentTableParticle`.
    Enchantment,
    /// Goutte d'eau qui tombe : `DripParticle.DrippingWaterHangParticle`.
    DrippingWater,
    /// Goutte de dripstone en eau (`ParticleTypes.DRIPPING_DRIPSTONE_WATER`,
    /// `createDripstoneWaterHangParticle`) : même géométrie que `DrippingWater`.
    DrippingDripstoneWater,
    /// Goutte de dripstone en lave (`createDripstoneLavaHangParticle`,
    /// `CoolingDripHangParticle` : couleur qui refroidit avec l'âge).
    DrippingDripstoneLava,
    /// Goutte de lave tombant d'un plafond (`ParticleTypes.DRIPPING_LAVA`,
    /// `DripParticle.createLavaHangParticle` : `CoolingDripHangParticle`
    /// `Fluids.LAVA` → enfant `FALLING_LAVA`, même refroidissement que la
    /// goutte de stalactite en lave).
    DrippingLava,
    /// Goutte de miel qui tombe (`DripParticle.createHoneyHangParticle`).
    DrippingHoney,
    /// Larme d'obsidienne qui tombe (`DripParticle.createObsidianTearHangParticle`).
    DrippingObsidianTear,
    /// Goutte d'eau en chute (`DripParticle.createWaterFallParticle`,
    /// `FallAndLandParticle` : `SPLASH` à l'atterrissage).
    FallingWater,
    /// Goutte de lave en chute (`createLavaFallParticle` : `LANDING_LAVA`).
    FallingLava,
    /// Goutte de dripstone en eau en chute (`createDripstoneWaterFallParticle`,
    /// `DripstoneFallAndLandParticle` : `SPLASH` + son local à l'atterrissage).
    FallingDripstoneWater,
    /// Goutte de dripstone en lave en chute (`createDripstoneLavaFallParticle` :
    /// `LANDING_LAVA` + son local à l'atterrissage).
    FallingDripstoneLava,
    /// Goutte de miel en chute (`createHoneyFallParticle` : `LANDING_HONEY` +
    /// `block.beehive.drip` à l'atterrissage).
    FallingHoney,
    /// Larme d'obsidienne en chute (`createObsidianTearFallParticle` :
    /// `LANDING_OBSIDIAN_TEAR`, lumineux).
    FallingObsidianTear,
    /// Éclat de lave au sol (`createLavaLandParticle`, `DripLandParticle`).
    LandingLava,
    /// Éclat de miel au sol (`createHoneyLandParticle`, durée 128..640).
    LandingHoney,
    /// Éclat de larme d'obsidienne au sol (`createObsidianTearLandParticle`,
    /// lumineux, durée 28..140).
    LandingObsidianTear,
    /// Portail inverse (ancre de réapparition chargée, `ReversePortalParticle`).
    ReversePortal,
    /// Colonne de bulles montante (`BubbleColumnUpParticle`).
    BubbleColumnUp,
    /// Courant d'eau descendant (`WaterCurrentDownParticle`).
    CurrentDown,
    /// Fleur de spore qui tombe (`DripParticle.createSporeBlossomFallParticle`).
    FallingSporeBlossom,
    /// Spore en suspension d'une fleur de spore (`SuspendedParticle.SporeBlossomAirProvider`).
    SporeBlossomAir,
    /// Pétale de cerisier (`CherryParticle`).
    CherryLeaves,
    /// Spore de mycélium (`SuspendedTownParticle`).
    Mycelium,
    /// Pluie : `RainParticle`.
    Rain,
    /// Flocon : `SnowflakeParticle`.
    Snowflake,
    /// Cendre : `AshParticle`.
    Ash,
    /// Cendre blanche (`WhiteAshParticle`, biomes `basalt_deltas`).
    WhiteAsh,
    /// Souffle (`ParticleTypes.POOF`, `ExplodeParticle.Provider`, sprites
    /// `poof.json` generic_7..0).
    Poof,
    /// Coup enchanté : `CritParticle.MagicProvider` (`enchanted_hit`).
    EnchantedHit,
    /// Coquillage : `EnchantmentTableParticle.NautilusProvider` (`nautilus`).
    Nautilus,
    /// Effet instantané (`ParticleTypes.INSTANT_EFFECT`,
    /// `SpellParticle.InstantProvider`) : `spell_7..0`.
    InstantEffect,
    /// Bulle qui éclate (`BubblePopParticle`, `bubble_pop_0..4`).
    BubblePop,
    /// Particule sous-marine en suspension (`SuspendedParticle.UnderwaterProvider`).
    Underwater,
    /// Spore cramoisie (`SuspendedParticle.CrimsonSporeProvider`).
    CrimsonSpore,
    /// Spore biscornue (`SuspendedParticle.WarpedSporeProvider`).
    WarpedSpore,
    /// Goutte de nectar qui tombe (`DripParticle.createNectarFallParticle`).
    FallingNectar,
    /// Encre de calmar lumineux (`SquidInkParticle.GlowInkProvider`, teinte
    /// `(204, 31, 102)`).
    GlowSquidInk,
    /// Écaillage de cire (`GlowParticle.ScrapeProvider`, sprite `glow`).
    Scrape,
    /// Sillage de vitesse du dauphin (`SuspendedTownParticle.DolphinSpeedProvider`).
    Dolphin,
    /// Âme (sable des âmes, feu d'âme) : `SoulParticle`.
    Soul,
    /// Lichen lumineux : `GlowParticle`.
    Glow,
    /// Fumée de feu de camp : `CampfireSmokeParticle`.
    CampfireSmoke,
    /// Cire appliquée : `WaxOnParticle`.
    WaxOn,
    /// Cire retirée : `WaxOffParticle`.
    WaxOff,
    /// Âme sculk : `SculkSoulParticle`.
    SculkSoul,
    /// Signal de vibration : `VibrationSignalParticle` (trajet vers le
    /// capteur, durée = temps d'arrivée).
    Vibration,
    /// Hurlement sculk : `ShriekParticle` (`ParticleTypes.SHRIEK`, 10 émissions
    /// différées côté Vanilla ; ici toutes créées au même tick).
    Shriek,
    /// Charge sculk (`ParticleTypes.SCULK_CHARGE`, `SculkChargeParticle`) :
    /// `roll` est la rotation du quad autour de l'axe caméra, stockée en bits
    /// `f32` (le type reste `Eq`/`Hash`).
    SculkCharge { roll_bits: u32 },
    /// Pop de charge sculk (`ParticleTypes.SCULK_CHARGE_POP`,
    /// `SculkChargePopParticle`, événement 3006 à valeur 0).
    SculkChargePop,
    /// Onde de choc du Warden (`ParticleTypes.SONIC_BOOM`,
    /// `SonicBoomParticle` : `HugeExplosionParticle` à durée 16 et taille 3).
    SonicBoom,
    /// Fissure d'œuf (`ParticleTypes.EGG_CRACK`,
    /// `SuspendedTownParticle.EggCrackProvider`, événement 3009).
    EggCrack,
    /// Électricité (paratonnerre) : `ElectricSparkParticle`.
    ElectricSpark,
    /// Totem d'immortalité : `TotemParticle`.
    Totem,
    /// Souffle de dragon : `DragonBreathParticle`.
    DragonBreath,
    /// Effet d'entité : `ParticleTypes.ENTITY_EFFECT` (`SpellParticle.MobProvider`,
    /// `EntityEffect`/nuage de potion) — teinté par la couleur passée au spawn.
    EntityEffect,
    /// `AMBIENT_ENTITY_EFFECT` (`SpellParticle.AmbientMobProvider`) : même
    /// géométrie que `EntityEffect`, alpha initial `0.15` (les particules
    /// ambiantes de potion/beacon remontent ensuite vers 1 par `tick`).
    AmbientEntityEffect,
    /// `ParticleTypes.WITCH` (`SpellParticle.WitchProvider`) : teinte
    /// `(f, 0, f)` avec `f = rand × 0.5 + 0.35`, sprites `spell_7 → spell_0`.
    Witch,
    /// Indicateur de dégâts : `CritParticle.DamageIndicatorProvider`
    /// (`textures/particle/damage`).
    DamageIndicator,
    /// Grosse explosion : `HugeExplosionParticle` (`ParticleTypes.EXPLOSION`
    /// dans `ParticleEngine`, et enfant de `HugeExplosionSeedParticle`).
    HugeExplosion,
    /// Flamme d'âme : `FlameParticle` avec le sprite `soul_fire_flame`
    /// (`ParticleTypes.SOUL_FIRE_FLAME`, torches d'âme).
    SoulFlame,
    /// Petite flamme : `FlameParticle.SmallFlameProvider` (`scale(0.5)`,
    /// bougies).
    SmallFlame,
    /// Fumée de feu de camp « signal » : `CampfireSmokeParticle.SignalProvider`
    /// (`lifetime = nextInt(50) + 280`, alpha 0.95).
    CampfireSignalSmoke,
    /// Attaque circulaire à l'épée : `AttackSweepParticle`
    /// (`ParticleTypes.SWEEP_ATTACK`, 8 frames `sweep_0..7`).
    SweepAttack,
    /// Poussière colorée : `DustParticle` (`DustParticleOptions`, couleur
    /// packed `0xRRGGBB`, torche de redstone `REDSTONE = (1, 0, 0)`).
    Dust { rgb: u32 },
    /// Poussière à transition de couleur (`ParticleTypes.DUST_COLOR_TRANSITION`,
    /// `DustColorTransitionParticle`, capteur sculk actif) : `from`/`to` sont
    /// les couleurs RGB `0xRRGGBB` déjà randomisées par particule, interpolées
    /// au rendu sur `age / (lifetime + 1)`.
    DustColorTransition { from: u32, to: u32 },
    /// Éclat d'item : `BreakingItemParticle` (`ParticleTypes.ITEM`,
    /// `ItemParticleOption`). `u`/`v` sélectionnent une cellule 4×4 de
    /// l'icône (`getU0/getU1` : `uo/4..(uo+1)/4`).
    Item { item_id: u16, u: u8, v: u8 },
    /// Étincelle de feu d'artifice : `FireworkParticles.SparkParticle`
    /// (`ParticleTypes.FIREWORK`, sprites `spark_0..7`). `trail` et `flicker`
    /// viennent du NBT `Explosions` ; `fade` est la couleur `FadeColors`.
    Firework {
        trail: bool,
        flicker: bool,
        fade: Option<u32>,
    },
    /// Éclair d'explosion : `FireworkParticles.OverlayParticle`
    /// (`ParticleTypes.FLASH`, sprite `flash`, durée 4).
    FireworkFlash,
}

/// Courbe de taille d'un type (`getQuadSize`, 1.20.1).
#[derive(Copy, Clone, Debug, PartialEq)]
enum SizeCurve {
    /// `quadSize` constant.
    Constant,
    /// `quadSize · (1 - k·t²)` (`FlameParticle` k=0.5, `LavaParticle` k=1).
    Shrink(f32),
    /// `quadSize · clamp(t · 32, 0, 1)` (`BaseAshSmokeParticle`,
    /// `CritParticle`, `NoteParticle`, `HeartParticle`, `DragonBreathParticle`).
    Grow32,
    /// `quadSize · (1 - (1 - (1 - t)²))` (`PortalParticle`).
    Portal,
    /// `quadSize · (1 - t / 1.5)` (`ReversePortalParticle.getQuadSize`).
    ReversePortal,
}

impl SizeCurve {
    fn scale(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            SizeCurve::Constant => 1.0,
            SizeCurve::Shrink(k) => 1.0 - k * t * t,
            SizeCurve::Grow32 => (t * 32.0).clamp(0.0, 1.0),
            SizeCurve::Portal => {
                let f = 1.0 - t;
                1.0 - f * f
            }
            SizeCurve::ReversePortal => 1.0 - t / 1.5,
        }
    }
}

/// Propriétés de base d'un type de particule.
#[derive(Copy, Clone, Debug)]
struct KindSpec {
    /// Durée de vie en ticks, intervalle [min, max] inclus.
    lifetime: (i32, i32),
    /// Largeur totale du quad en blocs (2 × `quadSize`), intervalle [min, max].
    size: (f32, f32),
    /// Couleur RGBA linéaire (alpha inclus).
    color: [f32; 4],
    /// Multiplicateur de gravité (`Particle.gravity`), appliqué via
    /// `yd -= 0.04 · gravity`.
    gravity: f32,
    /// `Particle.friction` (traînée par tick).
    friction: f32,
    /// Évolution de la taille avec l'âge.
    curve: SizeCurve,
}

/// Table des propriétés, dérivées des constructeurs Java (voir l'en-tête).
fn kind_spec(kind: ParticleKind) -> KindSpec {
    use ParticleKind::*;
    let gray = |v: f32| [v, v, v, 1.0];
    match kind {
        // `TerrainParticle` : `gravity = 1.0`, `quadSize /= 2`, couleur 0.6
        // multipliée par la teinte du bloc, durée de base `4/(r·0.9+0.1)`.
        BlockBreak { .. } | BlockDust { .. } => KindSpec {
            lifetime: (4, 40),
            size: (0.1, 0.2),
            color: gray(0.6),
            gravity: 1.0,
            friction: DEFAULT_FRICTION,
            curve: SizeCurve::Constant,
        },
        // `CritParticle` : `friction 0.7`, `gravity 0.5`, `quadSize *= 0.75`,
        // `lifetime = max(6/(r·0.8+0.6), 1)`.
        CriticalHit => KindSpec {
            lifetime: (4, 10),
            size: (0.15, 0.3),
            color: gray(0.75),
            gravity: 0.5,
            friction: 0.7,
            curve: SizeCurve::Grow32,
        },
        // `ExplodeParticle` (POOF, `ParticleTypes.EXPLODE`) :
        // `gravity -0.1`, `friction 0.9`,
        // `quadSize = 0.1·(r·r·6 + 1)`, `lifetime = 16/(r·0.8+0.2)+2`.
        // `ParticleTypes.EXPLOSION` (utilisé par `Explosion`) est
        // `HugeExplosion` ci-dessous.
        Explosion => KindSpec {
            lifetime: (18, 82),
            size: (0.2, 1.4),
            color: gray(0.85),
            gravity: -0.1,
            friction: 0.9,
            curve: SizeCurve::Constant,
        },
        // `HugeExplosionSeedParticle` : NoRender ; `tick_explosion_emitters`
        // génère ses 6 enfants `HugeExplosion` par tick pendant 8 ticks.
        ExplosionEmitter => KindSpec {
            lifetime: (8, 10),
            size: (0.2, 0.4),
            color: gray(1.0),
            gravity: 0.0,
            friction: DEFAULT_FRICTION,
            curve: SizeCurve::Constant,
        },
        // `SplashParticle`/`WaterDropParticle` : `gravity = 0.04` appliquée
        // directement (`yd -= gravity`), soit 0.04·1.0 ; pas de `setColor`.
        Splash => KindSpec {
            lifetime: (8, 40),
            size: (0.2, 0.4),
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: 1.0,
            friction: DEFAULT_FRICTION,
            curve: SizeCurve::Constant,
        },
        // `BubbleParticle` : `yd += 0.002` puis `*0.85` ; `quadSize` multiplié
        // par `r·0.6+0.2`.
        Bubble => KindSpec {
            lifetime: (8, 40),
            size: (0.04, 0.32),
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: -0.05, // +0.002/tick via -0.04·(-0.05)
            friction: 0.85,
            curve: SizeCurve::Constant,
        },
        // `SquidInkParticle` (`SimpleAnimatedParticle`) : `friction = 0.92`,
        // `quadSize = 0.5` (largeur 1.0), durée exacte
        // `(int)(6 / (rand·0.8 + 0.2))` calculée dans `spawn_squid_ink`,
        // gravité conditionnelle et alpha dans le tick dédié.
        SquidInk => KindSpec {
            lifetime: (6, 30),
            size: (1.0, 1.0),
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: 0.0,
            friction: 0.92,
            curve: SizeCurve::Constant,
        },
        // `WakeParticle` (`ParticleTypes.FISHING`) : vitesse passée reprise
        // telle quelle (`xd/yd/zd`), gravité nulle, `friction 0.98`,
        // `quadSize` par défaut `0.1·(r·0.5+0.5)·2`, durée
        // `8 / (r·0.8 + 0.2)`. `setSize(0.01)` ne modifie pas `quadSize`.
        Fishing => KindSpec {
            lifetime: (8, 40),
            size: (0.2, 0.4),
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: 0.0,
            friction: DEFAULT_FRICTION,
            curve: SizeCurve::Constant,
        },
        // `SpitParticle` étend `ExplodeParticle` avec `gravity = 0.5` :
        // `friction 0.9`, `lifetime = 16/(r·0.8+0.2)+2`, couleur grise
        // `r·0.3+0.7`, `quadSize = 0.1·(r·r·6+1)`.
        Spit => KindSpec {
            lifetime: (18, 82),
            size: (0.2, 1.4),
            color: gray(0.85),
            gravity: 0.5,
            friction: 0.9,
            curve: SizeCurve::Constant,
        },
        // `EndRodParticle` (`SimpleAnimatedParticle`, gravité 0.0125,
        // friction 0.91, `quadSize *= 0.75`, durée 60 + nextInt(12),
        // `setFadeColor(15916745)` ; le fondu de couleur n'est pas simulé).
        EndRod => KindSpec {
            lifetime: (60, 71),
            size: (0.15, 0.3),
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: 0.0125,
            friction: 0.91,
            curve: SizeCurve::Constant,
        },
        // `BaseAshSmokeParticle` (scale 1.0) : `gravity -0.1`, `friction 0.96`,
        // couleur grise `r·0.3`, `quadSize *= 0.75`, `lifetime 8/(r·0.8+0.2)`.
        Smoke => KindSpec {
            lifetime: (8, 40),
            size: (0.15, 0.3),
            color: gray(0.18),
            gravity: -0.1,
            friction: 0.96,
            curve: SizeCurve::Grow32,
        },
        // `LargeSmokeParticle` : même chose avec `scale = 2.5`.
        LargeSmoke => KindSpec {
            lifetime: (20, 100),
            size: (0.375, 0.75),
            color: gray(0.18),
            gravity: -0.1,
            friction: 0.96,
            curve: SizeCurve::Grow32,
        },
        // `RisingParticle`/`FlameParticle` : `friction 0.96`, gravité 0,
        // `lifetime = 8/(r·0.8+0.2)+4`, taille `1 - 0.5·t²`. Pas de couleur
        // explicite (le sprite `flame` porte la teinte).
        Flame => KindSpec {
            lifetime: (12, 44),
            size: (0.2, 0.4),
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: 0.0,
            friction: 0.96,
            curve: SizeCurve::Shrink(0.5),
        },
        // `LavaParticle` : `gravity 0.75`, `friction 0.999`,
        // `quadSize *= r·2+0.2`, `lifetime 16/(r·0.8+0.2)`, taille `1 - t²`.
        Lava => KindSpec {
            lifetime: (16, 80),
            size: (0.04, 0.88),
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: 0.75,
            friction: 0.999,
            curve: SizeCurve::Shrink(1.0),
        },
        // `PlayerCloudParticle` (`SneezeProvider`) : friction 0.96, gravité
        // nulle, `quadSize` par défaut (0.1..0.2) × 1.875, durée
        // `max((int)(8/(r·0.8+0.3)) × 2.5, 1)` (17..65), couleur
        // `setColor(200, 50, 120)` + alpha 0.4, courbe `clamp(t·32)`.
        Sneeze => KindSpec {
            lifetime: (17, 65),
            size: (0.375, 0.75),
            color: [200.0 / 255.0, 50.0 / 255.0, 120.0 / 255.0, 0.4],
            gravity: 0.0,
            friction: 0.96,
            curve: SizeCurve::Grow32,
        },
        // `PlayerCloudParticle` (`NormalProvider`) : mêmes constantes que
        // `SneezeProvider` (friction 0.96, gravité nulle, taille ×1.875,
        // durée `max((int)(8/(r·0.8+0.3)) × 2.5, 1)`), couleur grise
        // `1 − rand·0.3` tirée par particule, alpha 1.
        Cloud => KindSpec {
            lifetime: (17, 65),
            size: (0.375, 0.75),
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: 0.0,
            friction: 0.96,
            curve: SizeCurve::Grow32,
        },
        // `PortalParticle` : `quadSize = 0.1·(r·0.2+0.5)`,
        // `lifetime = r·10+40`, couleur `(0.9f, 0.3f, f)`.
        Portal => KindSpec {
            lifetime: (40, 50),
            size: (0.1, 0.14),
            color: [0.63, 0.21, 0.70, 1.0],
            gravity: 0.0,
            friction: DEFAULT_FRICTION,
            curve: SizeCurve::Portal,
        },
        // `NoteParticle` : `friction 0.66`, `lifetime 6`, `quadSize *= 1.5`,
        // couleur calculée depuis la note (voir `next_note_color`).
        Note => KindSpec {
            lifetime: (6, 6),
            size: (0.3, 0.6),
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: 0.0,
            friction: 0.66,
            curve: SizeCurve::Grow32,
        },
        // `HeartParticle` : `friction 0.86`, `lifetime 16`, `quadSize *= 1.5`.
        Heart => KindSpec {
            lifetime: (16, 16),
            size: (0.3, 0.6),
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: 0.0,
            friction: 0.86,
            curve: SizeCurve::Grow32,
        },
        // `SuspendedTownParticle` (happy villager) : couleur blanche forcée,
        // `quadSize *= r·0.6+0.5`, `lifetime 20/(r·0.8+0.2)`.
        HappyVillager => KindSpec {
            lifetime: (20, 100),
            size: (0.1, 0.44),
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: 0.0,
            friction: DEFAULT_FRICTION,
            curve: SizeCurve::Constant,
        },
        // `SuspendedTownParticle.ComposterFillProvider` : couleur blanche
        // (`setColor(1,1,1)`), `lifetime = 3 + nextInt(5)`, `quadSize *= r·0.6+0.5`,
        // `friction 0.99` (override `tick`), sans gravité.
        Composter => KindSpec {
            lifetime: (3, 7),
            size: (0.1, 0.44),
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: 0.0,
            friction: 0.99,
            curve: SizeCurve::Constant,
        },
        // `HeartParticle.AngryVillagerProvider` : cœur avec sprite `angry`.
        AngryVillager => KindSpec {
            lifetime: (16, 16),
            size: (0.3, 0.6),
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: 0.0,
            friction: 0.86,
            curve: SizeCurve::Grow32,
        },
        // `EnchantmentTableParticle` : `quadSize = 0.1·(r·0.5+0.2)`,
        // `lifetime = r·10+30`, couleur `(0.9f, 0.9f, f)`.
        Enchantment => KindSpec {
            lifetime: (30, 40),
            size: (0.04, 0.14),
            color: [0.63, 0.63, 0.70, 1.0],
            gravity: 0.0,
            friction: DEFAULT_FRICTION,
            curve: SizeCurve::Constant,
        },
        // `DripParticle.createWaterHangParticle` : `gravity = 0.06·0.02`
        // appliquée directement, `lifetime 40`, couleur (0.2, 0.3, 1.0).
        // `DripParticle` (`DripHangParticle` inclus) soustrait `gravity`
        // directement (`yd -= gravity`), contrairement à `Particle.tick` qui
        // fait `yd -= 0.04 · gravity` : la valeur stockée ici est donc
        // `accélération / 0.04` (convention du moteur).
        // `createWaterHangParticle` : gravité `0.06 × 0.02 = 0.0012` → 0.03.
        DrippingWater | DrippingDripstoneWater => KindSpec {
            lifetime: (40, 40),
            size: (0.2, 0.4),
            color: [0.2, 0.3, 1.0, 1.0],
            gravity: 0.03,
            friction: DEFAULT_FRICTION,
            curve: SizeCurve::Constant,
        },
        // `DripParticle.CoolingDripHangParticle` : `DripHangParticle` (gravité
        // 0.06·0.02, durée 40) dont la couleur est recalculée au tick
        // (`gCol = 16/(40-lifetime+16)`, `bCol = 4/(40-lifetime+8)`).
        DrippingDripstoneLava | DrippingLava => KindSpec {
            lifetime: (40, 40),
            size: (0.2, 0.4),
            color: [1.0, 1.0, 0.5, 1.0],
            gravity: 0.03,
            friction: DEFAULT_FRICTION,
            curve: SizeCurve::Constant,
        },
        // `DripParticle.createHoneyHangParticle` : `DripHangParticle`
        // (gravity ×0.02) puis ×0.01 = 0.000012 → /0.04 = 0.0003, durée 100,
        // `(0.622, 0.508, 0.082)`.
        DrippingHoney => KindSpec {
            lifetime: (100, 100),
            size: (0.2, 0.4),
            color: [0.622, 0.508, 0.082, 1.0],
            gravity: 0.0003,
            friction: DEFAULT_FRICTION,
            curve: SizeCurve::Constant,
        },
        // `DripParticle.createObsidianTearHangParticle` : même géométrie que
        // le miel, couleur `(0.51171875, 0.03125, 0.890625)`.
        DrippingObsidianTear => KindSpec {
            lifetime: (100, 100),
            size: (0.2, 0.4),
            color: [0.511_718_75, 0.031_25, 0.890_625, 1.0],
            gravity: 0.0003,
            friction: DEFAULT_FRICTION,
            curve: SizeCurve::Constant,
        },
        // `createWaterFallParticle` / `createLavaFallParticle` /
        // `createDripstone*FallParticle` : `DripParticle` gravity 0.06 → 1.5,
        // durée `64/(r·0.8+0.2)` (64..=320), `FallAndLandParticle`.
        FallingWater | FallingDripstoneWater => KindSpec {
            lifetime: (64, 320),
            size: (0.2, 0.4),
            color: [0.2, 0.3, 1.0, 1.0],
            gravity: 1.5,
            friction: DEFAULT_FRICTION,
            curve: SizeCurve::Constant,
        },
        FallingLava | FallingDripstoneLava => KindSpec {
            lifetime: (64, 320),
            size: (0.2, 0.4),
            color: [1.0, 0.285_714_3, 0.083_333_336, 1.0],
            gravity: 1.5,
            friction: DEFAULT_FRICTION,
            curve: SizeCurve::Constant,
        },
        // `createHoneyFallParticle` : `HoneyFallAndLandParticle`, gravity 0.01
        // → 0.25, couleur `(0.582, 0.448, 0.082)`.
        FallingHoney => KindSpec {
            lifetime: (64, 320),
            size: (0.2, 0.4),
            color: [0.582, 0.448, 0.082, 1.0],
            gravity: 0.25,
            friction: DEFAULT_FRICTION,
            curve: SizeCurve::Constant,
        },
        // `createObsidianTearFallParticle` : `FallAndLandParticle` lumineux,
        // gravity 0.01 → 0.25.
        FallingObsidianTear => KindSpec {
            lifetime: (64, 320),
            size: (0.2, 0.4),
            color: [0.511_718_75, 0.031_25, 0.890_625, 1.0],
            gravity: 0.25,
            friction: DEFAULT_FRICTION,
            curve: SizeCurve::Constant,
        },
        // `DripLandParticle` : `DripParticle` gravity 0.06 → 1.5 ;
        // `emptyLifetime` = `16/(r·0.8+0.2)` (16..=80).
        LandingLava => KindSpec {
            lifetime: (16, 80),
            size: (0.2, 0.4),
            color: [1.0, 0.285_714_3, 0.083_333_336, 1.0],
            gravity: 1.5,
            friction: DEFAULT_FRICTION,
            curve: SizeCurve::Constant,
        },
        // `createHoneyLandParticle` : durée `128/(r·0.8+0.2)` (128..=640).
        LandingHoney => KindSpec {
            lifetime: (128, 640),
            size: (0.2, 0.4),
            color: [0.522, 0.408, 0.082, 1.0],
            gravity: 1.5,
            friction: DEFAULT_FRICTION,
            curve: SizeCurve::Constant,
        },
        // `createObsidianTearLandParticle` : durée `28/(r·0.8+0.2)`
        // (28..=140), lumineux.
        LandingObsidianTear => KindSpec {
            lifetime: (28, 140),
            size: (0.2, 0.4),
            color: [0.511_718_75, 0.031_25, 0.890_625, 1.0],
            gravity: 1.5,
            friction: DEFAULT_FRICTION,
            curve: SizeCurve::Constant,
        },
        // `ReversePortalParticle` : `PortalParticle` avec `quadSize ×1.5`
        // (largeur 0.15..0.21) et durée `rand·2 + 60` (60..=61).
        ReversePortal => KindSpec {
            lifetime: (60, 61),
            size: (0.15, 0.21),
            color: [0.63, 0.21, 0.70, 1.0],
            gravity: 0.0,
            friction: 0.99,
            curve: SizeCurve::ReversePortal,
        },
        // `BubbleColumnUpParticle` : `gravity -0.125`, `friction 0.85`,
        // `quadSize *= r·0.6+0.2` (largeur 0.04..0.16), durée 40..200.
        BubbleColumnUp => KindSpec {
            lifetime: (40, 200),
            size: (0.04, 0.16),
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: -0.125,
            friction: 0.85,
            curve: SizeCurve::Constant,
        },
        // `WaterCurrentDownParticle` : durée 30..90, gravité 0.002,
        // `quadSize *= r·0.6+0.2` (largeur 0.04..0.16).
        CurrentDown => KindSpec {
            lifetime: (30, 90),
            size: (0.04, 0.16),
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: 0.002,
            friction: 0.98,
            curve: SizeCurve::Constant,
        },
        // `DripParticle.createSporeBlossomFallParticle` : `FallingParticle`
        // gravité directe 0.005 → 0.125 (convention 0.04·gravity), durée
        // `64 / randomBetween(0.1, 0.9)` (71..=640).
        FallingSporeBlossom => KindSpec {
            lifetime: (71, 640),
            size: (0.2, 0.4),
            color: [0.32, 0.5, 0.22, 1.0],
            gravity: 0.125,
            friction: DEFAULT_FRICTION,
            curve: SizeCurve::Constant,
        },
        // `SuspendedParticle.SporeBlossomAirProvider` : durée 500..=1000,
        // gravité 0.01, friction 1.0, `quadSize *= r·0.6+0.2`.
        SporeBlossomAir => KindSpec {
            lifetime: (500, 1000),
            size: (0.04, 0.16),
            color: [0.32, 0.5, 0.22, 1.0],
            gravity: 0.01,
            friction: 1.0,
            curve: SizeCurve::Constant,
        },
        // `CherryParticle` : durée 300, gravité 0.00075, friction 1.0,
        // `quadSize` 0.05 ou 0.075 (largeur 0.1..0.15).
        CherryLeaves => KindSpec {
            lifetime: (300, 300),
            size: (0.1, 0.15),
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: 0.000_75,
            friction: 1.0,
            curve: SizeCurve::Constant,
        },
        // `SuspendedTownParticle` (mycélium) : durée 20..=100, friction 0.99,
        // `quadSize *= r·0.6+0.5` (largeur 0.1..0.22), gris 0.2..0.3.
        Mycelium => KindSpec {
            lifetime: (20, 100),
            size: (0.1, 0.22),
            color: [0.25, 0.25, 0.25, 1.0],
            gravity: 0.0,
            friction: 0.99,
            curve: SizeCurve::Constant,
        },
        // `WaterDropParticle` : `gravity 0.06` appliquée directement,
        // `lifetime 8/(r·0.8+0.2)`, pas de couleur explicite.
        Rain => KindSpec {
            lifetime: (8, 40),
            size: (0.2, 0.4),
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: 1.5, // 0.06 / 0.04
            friction: DEFAULT_FRICTION,
            curve: SizeCurve::Constant,
        },
        // `SnowflakeParticle` : `gravity 0.225`, `friction 1.0`,
        // `quadSize = 0.1·(r·r+1)`, `lifetime 16/(r·0.8+0.2)+2`.
        Snowflake => KindSpec {
            lifetime: (18, 82),
            size: (0.2, 0.4),
            color: [0.923, 0.964, 0.999, 1.0],
            gravity: 0.225,
            friction: 1.0,
            curve: SizeCurve::Constant,
        },
        // `AshParticle` : `BaseAshSmokeParticle` avec `scale = 1.0`,
        // `colorMul = 0.5`, `gravity 0.1`, `friction 0.96` ; durée
        // `max((int)(20/(r·0.8+0.2)), 1)` (20..100), largeur
        // `0.2..0.4 × 0.75` (0.15..0.3), gris `r·0.5` par particule.
        Ash => KindSpec {
            lifetime: (20, 100),
            size: (0.15, 0.3),
            color: gray(0.25),
            gravity: 0.1,
            friction: 0.96,
            curve: SizeCurve::Grow32,
        },
        // `WhiteAshParticle` (BaseAshSmokeParticle `scale = 1.0`, `fuel = 0.5`,
        // `gravity = 0.0125`) : couleur fixe (0.729, 0.694, 0.761), durée
        // `max((int)(20/(r·0.8+0.2)), 1)`, largeur `0.2..0.4 × 0.75`.
        WhiteAsh => KindSpec {
            lifetime: (20, 100),
            size: (0.15, 0.3),
            color: [0.729_411_8, 0.694_117_67, 0.760_784_3, 1.0],
            gravity: 0.0125,
            friction: 0.96,
            curve: SizeCurve::Grow32,
        },
        // `ExplodeParticle.Provider` (`POOF`) : `gravity -0.1`, `friction 0.9`,
        // durée 18..82, largeur `0.2·(r·r·6 + 1)` (0.2..1.4).
        Poof => KindSpec {
            lifetime: (18, 82),
            size: (0.2, 1.4),
            color: gray(0.85),
            gravity: -0.1,
            friction: 0.9,
            curve: SizeCurve::Constant,
        },
        // `CritParticle.MagicProvider` : même `CritParticle` que `CriticalHit`,
        // teinte `(0.3f, 0.8f, f)` avec `f = r·0.3 + 0.6`.
        EnchantedHit => KindSpec {
            lifetime: (4, 10),
            size: (0.15, 0.3),
            color: gray(0.75),
            gravity: 0.5,
            friction: 0.7,
            curve: SizeCurve::Grow32,
        },
        // `EnchantmentTableParticle.NautilusProvider` : même constructeur que
        // `EnchantmentTableParticle` (`quadSize` 0.04..0.14, durée 30..39).
        Nautilus => KindSpec {
            lifetime: (30, 40),
            size: (0.04, 0.14),
            color: [0.63, 0.63, 0.70, 1.0],
            gravity: 0.0,
            friction: DEFAULT_FRICTION,
            curve: SizeCurve::Constant,
        },
        // `SpellParticle.InstantProvider` : constructeur `SpellParticle`
        // (gravité -0.1, friction 0.96, largeur 0.15..0.3, durée 8..40),
        // couleur blanche et alpha 1.
        InstantEffect => KindSpec {
            lifetime: (8, 40),
            size: (0.15, 0.3),
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: -0.1,
            friction: 0.96,
            curve: SizeCurve::Grow32,
        },
        // `BubblePopParticle` : durée 4, gravité directe 0.008 (`tick` dédié),
        // friction 1.0, largeur par défaut 0.2..0.4.
        BubblePop => KindSpec {
            lifetime: (4, 4),
            size: (0.2, 0.4),
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: 0.0,
            friction: 1.0,
            curve: SizeCurve::Constant,
        },
        // `SuspendedParticle` (3-arg, `UnderwaterProvider`) : durée 16..80,
        // friction 1, gravité 0, largeur `0.2..0.4 × (r·0.6+0.2)`.
        Underwater => KindSpec {
            lifetime: (16, 80),
            size: (0.04, 0.32),
            color: [0.4, 0.4, 0.7, 1.0],
            gravity: 0.0,
            friction: 1.0,
            curve: SizeCurve::Constant,
        },
        // `SuspendedParticle` (6-arg, `CrimsonSporeProvider`) : largeur
        // `0.2..0.4 × (r·0.6+0.6)` = 0.12..0.48.
        CrimsonSpore => KindSpec {
            lifetime: (16, 80),
            size: (0.12, 0.48),
            color: [0.9, 0.4, 0.5, 1.0],
            gravity: 0.0,
            friction: 1.0,
            curve: SizeCurve::Constant,
        },
        // `SuspendedParticle` (6-arg, `WarpedSporeProvider`) : même géométrie
        // que `CrimsonSpore`, couleur (0.1, 0.1, 0.3).
        WarpedSpore => KindSpec {
            lifetime: (16, 80),
            size: (0.12, 0.48),
            color: [0.1, 0.1, 0.3, 1.0],
            gravity: 0.0,
            friction: 1.0,
            curve: SizeCurve::Constant,
        },
        // `DripParticle.createNectarFallParticle` : `FallingParticle` avec
        // gravité 0.007, friction 0.98, durée 16..80, couleur (0.92, 0.782, 0.72).
        FallingNectar => KindSpec {
            lifetime: (16, 80),
            size: (0.2, 0.4),
            color: [0.92, 0.782, 0.72, 1.0],
            gravity: 0.175,
            friction: DEFAULT_FRICTION,
            curve: SizeCurve::Constant,
        },
        // `SquidInkParticle.GlowInkProvider` : `quadSize = 0.5` (largeur 1.0),
        // `friction 0.92`, teinte fixe (204, 31, 102), même tick que SquidInk.
        GlowSquidInk => KindSpec {
            lifetime: (6, 30),
            size: (1.0, 1.0),
            color: [204.0 / 255.0, 31.0 / 255.0, 102.0 / 255.0, 1.0],
            gravity: 0.0,
            friction: 0.92,
            curve: SizeCurve::Constant,
        },
        // `GlowParticle.ScrapeProvider` : `friction 0.96`, largeur 0.15..0.3,
        // durée `nextInt(30) + 10` (10..39), couleur tirée par particule.
        Scrape => KindSpec {
            lifetime: (10, 39),
            size: (0.15, 0.3),
            color: [0.43, 0.77, 0.62, 1.0],
            gravity: 0.0,
            friction: 0.96,
            curve: SizeCurve::Constant,
        },
        // `SuspendedTownParticle.DolphinSpeedProvider` : durée 10..50, friction
        // 0.99, largeur `0.2..0.4 × (r·0.6+0.5)` = 0.1..0.44, couleur
        // (0.3, 0.5, 1.0), alpha `1 − rand·0.7`.
        Dolphin => KindSpec {
            lifetime: (10, 50),
            size: (0.1, 0.44),
            color: [0.3, 0.5, 1.0, 1.0],
            gravity: 0.0,
            friction: 0.99,
            curve: SizeCurve::Constant,
        },
        // `SoulParticle` : RisingParticle `scale(1.5)`, gravité 0,
        // `friction 0.96`, `lifetime 8/(r·0.8+0.2)+4``.
        Soul => KindSpec {
            lifetime: (12, 44),
            size: (0.3, 0.6),
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: 0.0,
            friction: 0.96,
            curve: SizeCurve::Constant,
        },
        // `GlowParticle` : `friction 0.96`, `quadSize *= 0.75`,
        // `lifetime 8/(r·0.8+0.2)`.
        Glow => KindSpec {
            lifetime: (8, 40),
            size: (0.15, 0.3),
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: 0.0,
            friction: 0.96,
            curve: SizeCurve::Constant,
        },
        // `CampfireSmokeParticle` (Cosy) : `scale(3.0)`, `gravity 3e-6`,
        // `lifetime nextInt(50)+80`, alpha 0.9 (fondu des 60 derniers ticks).
        CampfireSmoke => KindSpec {
            lifetime: (80, 130),
            size: (0.6, 1.2),
            color: [1.0, 1.0, 1.0, 0.9],
            gravity: 0.000_003,
            friction: DEFAULT_FRICTION,
            curve: SizeCurve::Constant,
        },
        // `GlowParticle.WaxOnProvider` : couleur (0.91, 0.55, 0.08).
        WaxOn => KindSpec {
            lifetime: (8, 40),
            size: (0.15, 0.3),
            color: [0.91, 0.55, 0.08, 1.0],
            gravity: 0.0,
            friction: 0.96,
            curve: SizeCurve::Constant,
        },
        // `GlowParticle.WaxOffProvider` : couleur (1.0, 0.9, 1.0).
        WaxOff => KindSpec {
            lifetime: (8, 40),
            size: (0.15, 0.3),
            color: [1.0, 0.9, 1.0, 1.0],
            gravity: 0.0,
            friction: 0.96,
            curve: SizeCurve::Constant,
        },
        // `SoulParticle.EmissiveProvider` : même géométrie que `Soul`.
        SculkSoul => KindSpec {
            lifetime: (12, 44),
            size: (0.3, 0.6),
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: 0.0,
            friction: 0.96,
            curve: SizeCurve::Constant,
        },
        // `VibrationSignalParticle` : `quadSize = 0.3` (donc largeur 0.6 dans
        // ce moteur), durée fixée par `VibrationParticleOption` (temps de
        // trajet). Le sprite `vibration` porte la teinte : aucune couleur par
        // fréquence dans la référence 1.20.1.
        Vibration => KindSpec {
            lifetime: (1, 20),
            size: (0.6, 0.6),
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: 0.0,
            friction: 1.0,
            curve: SizeCurve::Constant,
        },
        // `ShriekParticle` : `quadSize = 0.85` (largeur 1.7), `lifetime = 30`,
        // `gravity = 0`, `yd = 0.1`, `friction` par défaut.
        Shriek => KindSpec {
            lifetime: (30, 31),
            size: (1.7, 1.7),
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: 0.0,
            friction: DEFAULT_FRICTION,
            curve: SizeCurve::Constant,
        },
        // `SculkChargeParticle` : `friction 0.96`, `scale(1.5F)` →
        // `quadSize` [0.15, 0.3] (largeur totale 0.3..0.6), durée
        // `nextInt(12) + 8` (8..19), couleur blanche, `getLightColor = 240`.
        SculkCharge { .. } => KindSpec {
            lifetime: (8, 19),
            size: (0.3, 0.6),
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: 0.0,
            friction: 0.96,
            curve: SizeCurve::Constant,
        },
        // `SculkChargePopParticle` : `friction 0.96`, `scale(1.0F)` →
        // largeur 0.2..0.4, durée `nextInt(4) + 6` (6..9).
        SculkChargePop => KindSpec {
            lifetime: (6, 9),
            size: (0.2, 0.4),
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: 0.0,
            friction: 0.96,
            curve: SizeCurve::Constant,
        },
        // `SonicBoomParticle` : `HugeExplosionParticle` avec `lifetime = 16`
        // et `quadSize = 1.5F` (largeur totale 3.0), sprite par âge.
        SonicBoom => KindSpec {
            lifetime: (16, 16),
            size: (3.0, 3.0),
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: 0.0,
            friction: DEFAULT_FRICTION,
            curve: SizeCurve::Constant,
        },
        // `SuspendedTownParticle.EggCrackProvider` : couleur blanche
        // (`setColor(1,1,1)`), `quadSize *= r·0.6+0.5` (largeur 0.1..0.44),
        // durée `20/(r·0.8+0.2)` (20..100), friction 0.99 (tick dédié).
        EggCrack => KindSpec {
            lifetime: (20, 100),
            size: (0.1, 0.44),
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: 0.0,
            friction: 0.99,
            curve: SizeCurve::Constant,
        },
        // `GlowParticle.ElectricSparkProvider` : `lifetime nextInt(2)+2`,
        // couleur (1.0, 0.9, 1.0), `quadSize *= 0.75`.
        ElectricSpark => KindSpec {
            lifetime: (2, 3),
            size: (0.15, 0.3),
            color: [1.0, 0.9, 1.0, 1.0],
            gravity: 0.0,
            friction: 0.96,
            curve: SizeCurve::Constant,
        },
        // `TotemParticle` : `friction 0.6`, `quadSize *= 0.75`,
        // `lifetime 60 + nextInt(12)`, couleur tirée par particule
        // (`next_totem_color`, voir `TotemParticle`).
        Totem => KindSpec {
            lifetime: (60, 71),
            size: (0.15, 0.3),
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: 0.0,
            friction: 0.6,
            curve: SizeCurve::Constant,
        },
        // `DragonBreathParticle` : `friction 0.96`, `quadSize *= 0.75`,
        // `lifetime 20/(r·0.8+0.2)`, couleur `(r, 0, b)` violette.
        DragonBreath => KindSpec {
            lifetime: (20, 100),
            size: (0.15, 0.3),
            color: [0.80, 0.0, 0.90, 1.0],
            gravity: 0.0,
            friction: 0.96,
            curve: SizeCurve::Grow32,
        },
        // `SpellParticle` (`ENTITY_EFFECT`, `SpellParticle.MobProvider`) :
        // friction 0.96, gravité -0.1, `quadSize *= 0.75`, durée
        // `8 / (r·0.8 + 0.2)`, couleur fournie par la potion.
        EntityEffect => KindSpec {
            lifetime: (8, 40),
            size: (0.15, 0.3),
            color: [0.5, 0.2, 0.9, 1.0],
            gravity: -0.1,
            friction: 0.96,
            curve: SizeCurve::Grow32,
        },
        // `SpellParticle.AmbientMobProvider` : `setAlpha(0.15)` puis
        // `setColor(r, g, b)` ; même constructeur/friction/gravité que
        // `EntityEffect` (l'alpha est remonté à 1 par `Math.lerp(0.05)`).
        AmbientEntityEffect => KindSpec {
            lifetime: (8, 40),
            size: (0.15, 0.3),
            color: [0.5, 0.2, 0.9, 0.15],
            gravity: -0.1,
            friction: 0.96,
            curve: SizeCurve::Grow32,
        },
        // `SpellParticle.WitchProvider` : même base SpellParticle, couleur
        // tirée par particule dans `spawn_witch_particle`.
        Witch => KindSpec {
            lifetime: (8, 40),
            size: (0.15, 0.3),
            color: [0.5, 0.0, 0.5, 1.0],
            gravity: -0.1,
            friction: 0.96,
            curve: SizeCurve::Grow32,
        },
        // `CritParticle.DamageIndicatorProvider` : `setLifetime(20)`, sprite
        // `damage`, couleur blanche (le sprite est déjà rouge).
        DamageIndicator => KindSpec {
            lifetime: (20, 20),
            size: (0.15, 0.3),
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: 0.5,
            friction: 0.7,
            curve: SizeCurve::Grow32,
        },
        // `HugeExplosionParticle` : `lifetime = 6 + nextInt(4)`,
        // `quadSize = 2.0·(1 − v·0.5)` (`v` = vitesse/âge passé par
        // `HugeExplosionSeedParticle`), couleur grise `r·0.6 + 0.4`. La taille
        // réelle est calculée par `spawn_huge_explosion` ; cette entrée sert de
        // repli pour un `spawn` générique.
        HugeExplosion => KindSpec {
            lifetime: (6, 9),
            size: (2.0, 4.0),
            color: gray(0.7),
            gravity: 0.0,
            friction: DEFAULT_FRICTION,
            curve: SizeCurve::Constant,
        },
        // `ParticleTypes.SOUL_FIRE_FLAME` : même `FlameParticle` que `Flame`.
        SoulFlame => KindSpec {
            lifetime: (12, 44),
            size: (0.2, 0.4),
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: 0.0,
            friction: 0.96,
            curve: SizeCurve::Shrink(0.5),
        },
        // `FlameParticle.SmallFlameProvider` : `scale(0.5)`.
        SmallFlame => KindSpec {
            lifetime: (12, 44),
            size: (0.1, 0.2),
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: 0.0,
            friction: 0.96,
            curve: SizeCurve::Shrink(0.5),
        },
        // `CampfireSmokeParticle.SignalProvider` : `nextInt(50) + 280`,
        // alpha 0.95, sinon même géométrie que `CampfireSmoke`.
        CampfireSignalSmoke => KindSpec {
            lifetime: (280, 330),
            size: (0.6, 1.2),
            color: [1.0, 1.0, 1.0, 0.95],
            gravity: 0.000_003,
            friction: DEFAULT_FRICTION,
            curve: SizeCurve::Constant,
        },
        // `AttackSweepParticle` : `lifetime = 4`, `quadSize = 1.0 − speed·0.5`
        // (largeur totale ×2), couleur grise `r·0.6 + 0.4`, pas de gravité.
        SweepAttack => KindSpec {
            lifetime: (4, 4),
            size: (2.0, 2.0),
            color: gray(0.7),
            gravity: 0.0,
            friction: DEFAULT_FRICTION,
            curve: SizeCurve::Constant,
        },
        // `DustParticleBase` (scale 1.0) : `friction 0.96`,
        // `quadSize *= 0.75` (largeur 0.15), `lifetime = 8/(r·0.8+0.2)`,
        // courbe `clamp(t·32)`. La couleur est fixée par `spawn_dust`.
        Dust { .. } => KindSpec {
            lifetime: (8, 40),
            size: (0.15, 0.15),
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: 0.0,
            friction: 0.96,
            curve: SizeCurve::Grow32,
        },
        // `DustColorTransitionParticle` : même base que `Dust` (scale 1.0),
        // couleur interpolée `fromColor → toColor` au rendu.
        DustColorTransition { .. } => KindSpec {
            lifetime: (8, 40),
            size: (0.15, 0.15),
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: 0.0,
            friction: 0.96,
            curve: SizeCurve::Grow32,
        },
        // `FallingDustParticle` : `gravity 0.003` (0.075), friction 0.98,
        // `quadSize *= 0.675` (largeur totale 0.135..0.27), durée
        // `max((int)(32/(r·0.8+0.2)·0.9), 1)` (28..144), courbe `Grow32`.
        FallingDust { .. } => KindSpec {
            lifetime: (28, 144),
            size: (0.135, 0.27),
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: 0.075,
            friction: DEFAULT_FRICTION,
            curve: SizeCurve::Grow32,
        },
        // `BreakingItemParticle` (1.20.1, `ParticleTypes.ITEM`) : `gravity
        // 1.0`, friction par défaut 0.98, `quadSize` par défaut
        // `0.1·(r·0.5+0.5)·2` puis `/2` (largeur 0.1..0.2), durée par défaut
        // `4/(r·0.9+0.1)` (4..40), couleur blanche.
        Item { .. } => KindSpec {
            lifetime: (4, 40),
            size: (0.1, 0.2),
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: 1.0,
            friction: DEFAULT_FRICTION,
            curve: SizeCurve::Constant,
        },
        // `SparkParticle` (SimpleAnimatedParticle) : `friction 0.91`,
        // `gravity 0.1`, `lifetime 48 + nextInt(12)`, `quadSize *= 0.75`
        // (0.1 → largeur 0.15). Couleur imposée par l'explosion.
        Firework { .. } => KindSpec {
            lifetime: (48, 59),
            size: (0.15, 0.15),
            color: [1.0, 1.0, 1.0, 0.99],
            gravity: 0.1,
            friction: 0.91,
            curve: SizeCurve::Constant,
        },
        // `OverlayParticle` : `lifetime = 4`, alpha `0.6 − (age−1)·0.125`,
        // `getQuadSize = 7.1 × sin((age−1)·π/4)` (largeur maximale 14.2).
        FireworkFlash => KindSpec {
            lifetime: (4, 4),
            size: (14.2, 14.2),
            color: [1.0, 1.0, 1.0, 0.6],
            gravity: 0.0,
            friction: DEFAULT_FRICTION,
            curve: SizeCurve::Constant,
        },
    }
}

/// Une particule vivante. Les champs reprennent `Particle`/`TextureSheetParticle`
/// (position, vitesse, âge, durée de vie, taille, couleur, gravité, friction).
#[derive(Clone, Debug, PartialEq)]
pub struct Particle {
    pub kind: ParticleKind,
    pub position: Vector3<f32>,
    /// Position de naissance (`xStart`/`yStart`/`zStart` de `PortalParticle`/
    /// `EnchantmentTableParticle`, ou position initiale pour les autres types).
    pub start: Vector3<f32>,
    pub velocity: Vector3<f32>,
    pub age: i32,
    pub max_age: i32,
    /// Largeur totale du quad (`2 × quadSize`).
    pub size: f32,
    pub color: [f32; 4],
    pub gravity: f32,
    /// `Particle.friction` appliquée à la vitesse à chaque tick.
    pub friction: f32,
    /// Frame de sprite tirée à la naissance (`SpriteSet.get(random)` via
    /// `pickSprite`) pour les particules Vanilla concernées ; 0 pour les
    /// sprites animés par l'âge (`setSpriteFromAge`).
    pub sprite: u8,
    /// Rotation du quad en radians (`CherryParticle.roll`).
    pub roll: f32,
    /// Vitesse angulaire (`CherryParticle.rotSpeed`).
    pub spin: f32,
    /// Accélération angulaire (`CherryParticle.spinAcceleration`).
    pub spin_accel: f32,
    /// Tirage `CherryParticle.particleRandom` (dérive latérale).
    pub particle_random: f32,
    /// `Particle.onGround` : `d1 != dy && d1 < 0` au dernier `move`.
    pub on_ground: bool,
    /// `Particle.stoppedByCollision` : une fois le déplacement vertical
    /// bloqué, `move` devient inerte (la particule reste figée).
    pub stopped_by_collision: bool,
}

/// Signal de vibration (`VibrationSignalParticle`) : la particule voyage en
/// ligne droite vers le capteur sur `max_age` ticks (`Mth.lerp(1/(lifetime-age))`).
#[derive(Clone, Debug, PartialEq)]
pub struct VibrationSignal {
    pub position: Vector3<f32>,
    pub target: Vector3<f32>,
    pub age: i32,
    pub max_age: i32,
    pub color: [f32; 4],
    /// Fréquence de l'événement (1..15), conservée pour diagnostics/rendu
    /// futur. La référence 1.20.1 ne teinte pas la particule par fréquence.
    pub frequency: u8,
}

/// Son local émis par le tick d'une particule (`Level.playLocalSound`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ParticleSoundKind {
    /// `SoundEvents.POINTED_DRIPSTONE_DRIP_WATER`
    /// (`DripstoneFallAndLandParticle.postMoveUpdate`, eau).
    PointedDripstoneDripWater,
    /// `SoundEvents.POINTED_DRIPSTONE_DRIP_LAVA`.
    PointedDripstoneDripLava,
    /// `SoundEvents.BEEHIVE_DRIP` (`HoneyFallAndLandParticle`).
    BeehiveDrip,
}

/// Son local en attente d'être joué par l'application (position monde).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ParticleLocalSound {
    pub kind: ParticleSoundKind,
    pub position: [f32; 3],
}

/// Données aplaties destinées à un futur pass GPU (instances de quads)./// `age01` vaut `age / max_age` borné à `[0, 1]` : il servira au fondu
/// (`TextureSheetParticle` réduit l'alpha en fin de vie) et à l'animation UV.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ParticleRenderData {
    pub kind: ParticleKind,
    pub position: Vector3<f32>,
    pub size: f32,
    pub color: [f32; 4],
    pub age01: f32,
    /// Frame tirée à la naissance (`pickSprite`) transportée jusqu'à l'atlas.
    pub sprite: u8,
    /// Rotation du quad en radians (`CherryParticle.roll`).
    pub roll: f32,
}

/// Système de particules pur, sans dépendance GPU.
///
/// Le RNG est un xorshift32 : rapide, sans allocation et parfaitement
/// déterministe. Une graine nulle est remplacée par une constante non nulle
/// (0 est un point fixe de xorshift).
#[derive(Clone, Debug)]
pub struct ParticleSystem {
    pub particles: Vec<Particle>,
    pub rng: u32,
    /// RNG **séparé** des émetteurs ambiants (`animateTick`). Il ne perturbe
    /// pas la suite visuelle de `spawn`, ce qui garde les tests d'émission
    /// ambiante indépendants des particules déjà présentes.
    pub ambient_rng: u32,
    /// Signaux de vibration vivants (trajet paramétrique vers leur capteur).
    pub vibrations: Vec<VibrationSignal>,
    /// Sons locaux émis par `tick` (atterrissage des gouttes de dripstone/miel),
    /// drainés par l'application via [`Self::take_sounds`].
    pub pending_sounds: Vec<ParticleLocalSound>,
    /// Scratch réutilisé par `tick_explosion_emitters` : enfants créés avant
    /// intégration dans `particles` (capacité conservée entre ticks).
    explosion_children_scratch: Vec<Particle>,
    /// Scratch réutilisé par `tick` : gouttes enfants `FALLING_*` produites
    /// pendant la boucle `&mut self.particles`.
    drip_spawns_scratch: Vec<(ParticleKind, Vector3<f32>, Vector3<f32>)>,
    /// Scratch réutilisé par `tick` : sons locaux d'atterrissage des gouttes.
    drip_sounds_scratch: Vec<ParticleLocalSound>,
}

impl Default for ParticleSystem {
    fn default() -> Self {
        Self::new(0x1234_5678)
    }
}

impl ParticleSystem {
    pub fn new(seed: u32) -> Self {
        Self {
            particles: Vec::new(),
            rng: if seed == 0 { 0x9E37_79B9 } else { seed },
            // Suite indépendante : une graine nulle reste évitée.
            ambient_rng: if seed == 0 {
                0x9E37_79B9
            } else {
                seed ^ 0xA5A5_5A5A
            },
            vibrations: Vec::new(),
            pending_sounds: Vec::new(),
            explosion_children_scratch: Vec::new(),
            drip_spawns_scratch: Vec::new(),
            drip_sounds_scratch: Vec::new(),
        }
    }

    /// Draine les sons locaux émis depuis le dernier appel (à jouer par
    /// l'application via `AudioEngine::play_at`).
    pub fn take_sounds(&mut self) -> Vec<ParticleLocalSound> {
        std::mem::take(&mut self.pending_sounds)
    }

    /// Xorshift32. Les opérations 32 bits sont explicites (pas de panic en
    /// debug sur un décalage ou un débordement).
    fn next_u32(&mut self) -> u32 {
        next_u32_state(&mut self.rng)
    }

    /// `[0, 1)` avec 24 bits de mantisse, comme `BitRandomSource.nextFloat`.
    fn next_f32(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 / 16_777_216.0
    }

    fn next_f32_range(&mut self, min: f32, max: f32) -> f32 {
        if !min.is_finite() || !max.is_finite() || max <= min {
            return if min.is_finite() { min } else { 0.0 };
        }
        min + (max - min) * self.next_f32()
    }

    fn next_i32_range(&mut self, min: i32, max: i32) -> i32 {
        if max <= min {
            return min;
        }
        let span = (max as i64 - min as i64 + 1) as u64;
        min + (self.next_u32() as u64 % span) as i32
    }

    /// Direction uniforme sur la sphère unité (coordonnées sphériques).
    /// Évite toute normalisation de vecteur nul (donc tout NaN).
    fn next_direction(&mut self) -> Vector3<f32> {
        let z = self.next_f32() * 2.0 - 1.0;
        let theta = self.next_f32() * std::f32::consts::TAU;
        let r = (1.0 - z * z).max(0.0).sqrt();
        Vector3::new(r * theta.cos(), z, r * theta.sin())
    }

    /// Loi normale centrée réduite (Box-Muller), pour les dispersions
    /// gaussiennes de `FireworkParticles` (`nextGaussian`). La suite n'est pas
    /// identique à `RandomSource.nextGaussian` de Java (distribution
    /// équivalente, déterminisme propre au moteur).
    fn next_gaussian(&mut self) -> f32 {
        let u1 = self.next_f32().max(1.0e-7);
        let u2 = self.next_f32();
        (-2.0 * u1.ln()).sqrt() * (std::f32::consts::TAU * u2).cos()
    }

    /// Vitesse initiale exacte du constructeur/provider pour les types dont
    /// `kind_spec` ne suffit pas (jitter de `ExplodeParticle`, `×0.4` de
    /// `CritParticle`, formules des `SuspendedParticle`/`SuspendedTown`,
    /// `×0.01` de `Scrape`, `SpellParticle.InstantProvider`). Renvoie `input`
    /// inchangé pour tous les autres types.
    fn initial_velocity_for(&mut self, kind: ParticleKind, input: Vector3<f32>) -> Vector3<f32> {
        use ParticleKind::*;
        match kind {
            Poof => {
                let j = |rng: &mut Self| (rng.next_f32() * 2.0 - 1.0) * 0.05;
                let jx = j(self);
                let jy = j(self);
                let jz = j(self);
                input + Vector3::new(jx, jy, jz)
            }
            EnchantedHit => input * 0.4,
            InstantEffect | Witch => {
                // `SpellParticle` : `xd = 0.5 - RANDOM.nextDouble()`,
                // `zd = 0.5 - RANDOM.nextDouble()`, `yd = input.y`; puis
                // `yd *= 0.2`; si l'argument `xd`/`zd` entrant est nul,
                // `xd/zd *= 0.1`.
                let mut xd = 0.5 - self.next_f32();
                let mut zd = 0.5 - self.next_f32();
                let mut yd = input.y;
                yd *= 0.2;
                if input.x == 0.0 && input.z == 0.0 {
                    xd *= 0.1;
                    zd *= 0.1;
                }
                Vector3::new(xd, yd, zd)
            }
            // `OverlayParticle` (`FLASH`) : constructeur à 4 arguments, la
            // vitesse passée est ignorée.
            FireworkFlash => Vector3::new(0.0, 0.0, 0.0),
            Underwater => Vector3::new(0.0, 0.0, 0.0),
            CrimsonSpore => Vector3::new(
                self.next_gaussian() * 1.0e-6,
                self.next_gaussian() * 1.0e-4,
                self.next_gaussian() * 1.0e-6,
            ),
            WarpedSpore => {
                let vy = self.next_f32() * -1.9 * self.next_f32() * 0.1;
                Vector3::new(0.0, vy, 0.0)
            }
            WhiteAsh => {
                let vx = self.next_f32() * -1.9 * self.next_f32() * 0.1;
                let vy = self.next_f32() * -0.5 * self.next_f32() * 0.1 * 5.0;
                let vz = self.next_f32() * -1.9 * self.next_f32() * 0.1;
                Vector3::new(vx, vy, vz)
            }
            Dolphin => input * 0.02,
            Scrape => input * 0.01,
            _ => input,
        }
    }

    /// Décalage vertical du constructeur (`SuspendedParticle` :
    /// `super(..., y - 0.125, ...)`).
    fn offset_spawn_position(kind: ParticleKind, pos: Vector3<f32>) -> Vector3<f32> {
        match kind {
            ParticleKind::Underwater
            | ParticleKind::CrimsonSpore
            | ParticleKind::WarpedSpore => Vector3::new(pos.x, pos.y - 0.125, pos.z),
            _ => pos,
        }
    }

    /// Couleur vive pseudo-aléatoire d'une note (`NoteParticle`).
    fn next_note_color(&mut self) -> [f32; 4] {
        // Teinte répartie sur le cercle chromatique, saturation/luminosité
        // proches de `NoteParticle` (couleurs pastel vives).
        let hue = self.next_f32();
        let (r, g, b) = hue_to_rgb(hue.rem_euclid(1.0) * 6.0);
        [0.45 + 0.55 * r, 0.45 + 0.55 * g, 0.45 + 0.55 * b, 1.0]
    }

    /// Couleur tirée au constructeur de certaines particules Vanilla ; `None`
    /// quand la couleur est constante (`KindSpec::color`).
    fn next_particle_color(&mut self, kind: ParticleKind) -> Option<[f32; 4]> {
        Some(match kind {
            // `TotemParticle` : 1 cas sur 4 couleur « claire », sinon sombre.
            ParticleKind::Totem => self.next_totem_color(),
            // `PortalParticle` : `f = r·0.6+0.4`, `(0.9f, 0.3f, f)`.
            ParticleKind::Portal | ParticleKind::ReversePortal => {
                let f = self.next_f32() * 0.6 + 0.4;
                [f * 0.9, f * 0.3, f, 1.0]
            }
            // `EnchantmentTableParticle` : même `f`, `(0.9f, 0.9f, f)`.
            ParticleKind::Enchantment => {
                let f = self.next_f32() * 0.6 + 0.4;
                [f * 0.9, f * 0.9, f, 1.0]
            }
            // `DragonBreathParticle` : rouge/bleu dans les bornes des constantes.
            ParticleKind::DragonBreath => [
                self.next_f32_range(0.717_647_1, 0.874_509_8),
                0.0,
                self.next_f32_range(0.823_529_4, 0.976_470_6),
                1.0,
            ],
            // `CritParticle` (et `DamageIndicatorProvider`) : gris `r·0.3+0.6`.
            ParticleKind::CriticalHit | ParticleKind::DamageIndicator => {
                let f = self.next_f32() * 0.3 + 0.6;
                [f, f, f, 1.0]
            }
            // `AttackSweepParticle` : gris `r·0.6+0.4`.
            ParticleKind::SweepAttack => {
                let f = self.next_f32() * 0.6 + 0.4;
                [f, f, f, 1.0]
            }
            // `SuspendedTownParticle` (mycélium) : gris `r·0.1+0.2`.
            ParticleKind::Mycelium => {
                let f = self.next_f32() * 0.1 + 0.2;
                [f, f, f, 1.0]
            }
            // `PlayerCloudParticle` (`NormalProvider`) : `1 - rand·0.3`.
            ParticleKind::Cloud => {
                let f = 1.0 - self.next_f32() * 0.3;
                [f, f, f, 1.0]
            }
            // `EnchantmentTableParticle.NautilusProvider` : même `f` que
            // `Enchantment`, `(0.9f, 0.9f, f)`.
            ParticleKind::Nautilus => {
                let f = self.next_f32() * 0.6 + 0.4;
                [f * 0.9, f * 0.9, f, 1.0]
            }
            // `AshParticle` (`BaseAshSmokeParticle` colorMul 0.5) : gris
            // `r·0.5`.
            ParticleKind::Ash => {
                let c = self.next_f32() * 0.5;
                [c, c, c, 1.0]
            }
            // `ExplodeParticle` (`POOF`) : gris `r·0.3 + 0.7`.
            ParticleKind::Poof => {
                let f = self.next_f32() * 0.3 + 0.7;
                [f, f, f, 1.0]
            }
            // `CritParticle.MagicProvider` : gris `f = r·0.3+0.6`, puis
            // `r *= 0.3`, `g *= 0.8`.
            ParticleKind::EnchantedHit => {
                let f = self.next_f32() * 0.3 + 0.6;
                [f * 0.3, f * 0.8, f, 1.0]
            }
            // `GlowParticle.ScrapeProvider` : `nextBoolean()` →
            // (0.29, 0.58, 0.51) ou (0.43, 0.77, 0.62).
            ParticleKind::Scrape => {
                if self.next_u32() & 1 == 0 {
                    [0.29, 0.58, 0.51, 1.0]
                } else {
                    [0.43, 0.77, 0.62, 1.0]
                }
            }
            // `SpellParticle.WitchProvider` : `f = r·0.5 + 0.35`, `(f, 0, f)`.
            ParticleKind::Witch => {
                let f = self.next_f32() * 0.5 + 0.35;
                [f, 0.0, f, 1.0]
            }
            // `SuspendedTownParticle.DolphinSpeedProvider` : couleur
            // (0.3, 0.5, 1.0), alpha `1 − rand·0.7`.
            ParticleKind::Dolphin => {
                let a = 1.0 - self.next_f32() * 0.7;
                [0.3, 0.5, 1.0, a]
            }
            _ => return None,
        })
    }

    /// `TotemParticle` : couleur aléatoire exacte du constructeur Java.
    fn next_totem_color(&mut self) -> [f32; 4] {
        if self.next_u32() % 4 == 0 {
            [
                0.6 + self.next_f32() * 0.2,
                0.6 + self.next_f32() * 0.3,
                self.next_f32() * 0.2,
                1.0,
            ]
        } else {
            [
                0.1 + self.next_f32() * 0.2,
                0.4 + self.next_f32() * 0.3,
                self.next_f32() * 0.2,
                1.0,
            ]
        }
    }

    /// Fait apparaître `count` particules autour de `pos`.
    ///
    /// - `spread` : demi-arête du cube de dispersion (en blocs) ;
    /// - `speed` : vitesse initiale maximale (en blocs/tick), atténuée
    ///   aléatoirement entre 50 % et 100 %.
    ///
    /// `count` est plafonné à `MAX_SPAWN_PER_CALL`, puis au budget restant
    /// (`MAX_PARTICLES`). Les valeurs non finies de `spread`/`speed` sont
    /// traitées comme 0 : un appel pathologique ne doit jamais paniquer.
    /// Tirages de naissance communs aux constructeurs génériques :
    /// `pickSprite` (`SpriteSet.get(random)`) et les champs propres à
    /// `CherryParticle` (`rotSpeed`, `particleRandom`, `spinAcceleration`).
    fn initial_sprite_state(&mut self, kind: ParticleKind) -> (u8, f32, f32, f32) {
        if kind == ParticleKind::CherryLeaves {
            let sprite = (self.next_u32() % 12) as u8;
            let spin = if self.next_u32() & 1 == 0 {
                -30.0f32.to_radians()
            } else {
                30.0f32.to_radians()
            };
            let particle_random = self.next_f32();
            let spin_accel = if self.next_u32() & 1 == 0 {
                -5.0f32.to_radians()
            } else {
                5.0f32.to_radians()
            };
            return (sprite, spin, spin_accel, particle_random);
        }
        if kind_picks_random_sprite(kind) {
            let len = kind_texture_frames(kind).len().max(1);
            let sprite = (self.next_u32() as usize % len) as u8;
            return (sprite, 0.0, 0.0, 0.0);
        }
        (0, 0.0, 0.0, 0.0)
    }

    pub fn spawn(
        &mut self,
        kind: ParticleKind,
        pos: Vector3<f32>,
        count: usize,
        spread: f32,
        speed: f32,
    ) {
        let spread = if spread.is_finite() {
            spread.abs()
        } else {
            0.0
        };
        let speed = if speed.is_finite() { speed.abs() } else { 0.0 };
        let room = MAX_PARTICLES.saturating_sub(self.particles.len());
        let count = count.min(MAX_SPAWN_PER_CALL).min(room);

        for _ in 0..count {
            let spec = kind_spec(kind);
            let max_age = self.next_i32_range(spec.lifetime.0, spec.lifetime.1);
            let size = self.next_f32_range(spec.size.0, spec.size.1).max(0.0);

            let offset = Vector3::new(
                self.next_f32_range(-spread, spread),
                self.next_f32_range(-spread, spread),
                self.next_f32_range(-spread, spread),
            );
            let direction = self.next_direction();
            let speed_scale = self.next_f32_range(0.5, 1.0);
            let velocity = self.initial_velocity_for(kind, direction * (speed * speed_scale));

            let color = match kind {
                ParticleKind::Note => self.next_note_color(),
                ParticleKind::BlockBreak { block_id, .. }
                | ParticleKind::BlockDust { block_id } => block_break_color(block_id),
                ParticleKind::FallingDust { block_id } => {
                    rgb_to_rgba(falling_dust_color(block_id))
                }
                ParticleKind::DustColorTransition { from, .. } => rgb_to_rgba(from),
                _ => self.next_particle_color(kind).unwrap_or(spec.color),
            };
            let (sprite, spin, spin_accel, particle_random) =
                self.initial_sprite_state(kind);

            let position = Self::offset_spawn_position(kind, pos + offset);
            self.particles.push(Particle {
                kind,
                position,
                start: position,
                velocity,
                age: 0,
                max_age: max_age.max(1),
                size,
                color,
                gravity: spec.gravity,
                friction: spec.friction,
                sprite,
                roll: 0.0,
                spin,
                spin_accel,
                particle_random,
                on_ground: false,
                stopped_by_collision: false,
            });
        }
    }

    /// `ClientPacketListener.handleParticleEvent` : `count > 0` tire pour
    /// chaque particule un décalage gaussien de position `dist` par axe et une
    /// vitesse gaussienne `max_speed` par axe (`nextGaussian`) ; `count == 0`
    /// émet une seule particule à `pos` avec la vitesse fixe
    /// `max_speed × dist` (aucun tirage de position). Sert aux `sendParticles`
    /// Vanilla (indicateur de dégâts, impacts de projectiles, événements de
    /// niveau).
    pub fn spawn_packet_particles(
        &mut self,
        kind: ParticleKind,
        pos: Vector3<f32>,
        count: usize,
        dist: Vector3<f32>,
        max_speed: f32,
    ) {
        let dist = Vector3::new(
            if dist.x.is_finite() { dist.x } else { 0.0 },
            if dist.y.is_finite() { dist.y } else { 0.0 },
            if dist.z.is_finite() { dist.z } else { 0.0 },
        );
        let max_speed = if max_speed.is_finite() {
            max_speed.abs()
        } else {
            0.0
        };
        let room = MAX_PARTICLES.saturating_sub(self.particles.len());
        if count == 0 {
            if room == 0 {
                return;
            }
            let spec = kind_spec(kind);
            let max_age = self.next_i32_range(spec.lifetime.0, spec.lifetime.1);
            let size = self.next_f32_range(spec.size.0, spec.size.1).max(0.0);
            let color = match kind {
                ParticleKind::Note => self.next_note_color(),
                ParticleKind::BlockBreak { block_id, .. }
                | ParticleKind::BlockDust { block_id } => block_break_color(block_id),
                ParticleKind::FallingDust { block_id } => {
                    rgb_to_rgba(falling_dust_color(block_id))
                }
                ParticleKind::DustColorTransition { from, .. } => rgb_to_rgba(from),
                _ => self.next_particle_color(kind).unwrap_or(spec.color),
            };
            let (sprite, spin, spin_accel, particle_random) =
                self.initial_sprite_state(kind);
            let velocity = self.initial_velocity_for(kind, dist * max_speed);
            let position = Self::offset_spawn_position(kind, pos);
            self.particles.push(Particle {
                kind,
                position,
                start: position,
                velocity,
                age: 0,
                max_age: max_age.max(1),
                size,
                color,
                gravity: spec.gravity,
                friction: spec.friction,
                sprite,
                roll: 0.0,
                spin,
                spin_accel,
                particle_random,
                on_ground: false,
                stopped_by_collision: false,
            });
            return;
        }
        let count = count.min(MAX_SPAWN_PER_CALL).min(room);
        for _ in 0..count {
            let offset = Vector3::new(
                self.next_gaussian() * dist.x,
                self.next_gaussian() * dist.y,
                self.next_gaussian() * dist.z,
            );
            let velocity = Vector3::new(
                self.next_gaussian() * max_speed,
                self.next_gaussian() * max_speed,
                self.next_gaussian() * max_speed,
            );
            let spec = kind_spec(kind);
            let max_age = self.next_i32_range(spec.lifetime.0, spec.lifetime.1);
            let size = self.next_f32_range(spec.size.0, spec.size.1).max(0.0);
            let color = match kind {
                ParticleKind::Note => self.next_note_color(),
                ParticleKind::BlockBreak { block_id, .. }
                | ParticleKind::BlockDust { block_id } => block_break_color(block_id),
                ParticleKind::FallingDust { block_id } => {
                    rgb_to_rgba(falling_dust_color(block_id))
                }
                ParticleKind::DustColorTransition { from, .. } => rgb_to_rgba(from),
                _ => self.next_particle_color(kind).unwrap_or(spec.color),
            };
            let (sprite, spin, spin_accel, particle_random) =
                self.initial_sprite_state(kind);
            let velocity = self.initial_velocity_for(kind, velocity);
            let position = Self::offset_spawn_position(kind, pos + offset);
            self.particles.push(Particle {
                kind,
                position,
                start: position,
                velocity,
                age: 0,
                max_age: max_age.max(1),
                size,
                color,
                gravity: spec.gravity,
                friction: spec.friction,
                sprite,
                roll: 0.0,
                spin,
                spin_accel,
                particle_random,
                on_ground: false,
                stopped_by_collision: false,
            });
        }
    }

    /// `VibrationSignalParticle` : signal émis à `from`, voyageant vers `to`
    /// en `arrival_ticks` ticks (durée = temps de trajet Vanilla).
    ///
    /// La taille est `0.3` de demi-quad dans la référence (`quadSize`) ; ce
    /// moteur stocke la largeur totale (`0.6`). La couleur reste blanche : le
    /// sprite `vibration` porte la teinte et 1.20.1 n'a pas de coloration par
    /// fréquence. La fréquence est conservée dans [`VibrationSignal`].
    pub fn spawn_vibration(
        &mut self,
        from: Vector3<f32>,
        to: Vector3<f32>,
        arrival_ticks: i32,
        frequency: u8,
    ) {
        if self.vibrations.len() >= MAX_PARTICLES {
            return;
        }
        self.vibrations.push(VibrationSignal {
            position: from,
            target: to,
            age: 0,
            max_age: arrival_ticks.max(1),
            color: [1.0, 1.0, 1.0, 1.0],
            frequency,
        });
    }

    /// `ShriekParticle` (`LevelRenderer` événement 3007) : particule statique
    /// qui monte lentement (`yd = 0.1`, `lifetime = 30`).
    ///
    /// Vanilla crée 10 particules avec un délai `j * 5` ; le moteur ne porte
    /// pas de champ `delay` sur `Particle`, l'appelant échelonne les créations
    /// (le délai est conservé dans `ShriekParticleSpawn`).
    pub fn spawn_shriek(&mut self, pos: Vector3<f32>) {
        if self.particles.len() >= MAX_PARTICLES {
            return;
        }
        self.particles.push(Particle {
            kind: ParticleKind::Shriek,
            position: pos,
            start: pos,
            velocity: Vector3::new(0.0, 0.1, 0.0),
            age: 0,
            max_age: 30,
            size: 1.7,
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: 0.0,
            friction: DEFAULT_FRICTION,
            sprite: 0,
            roll: 0.0,
            spin: 0.0,
            spin_accel: 0.0,
            particle_random: 0.0,
            on_ground: false,
            stopped_by_collision: false,
        });
    }

    /// `ParticleTypes.SCULK_CHARGE` (`SculkChargeParticle.Provider`) : ordre
    /// des tirages Vanilla (`quadSize` du constructeur `SingleQuadParticle`
    /// puis `nextInt(12) + 8` pour la durée), `setParticleSpeed` exact (sans
    /// jitter), `roll` conservé pour la rotation du quad.
    pub fn spawn_sculk_charge(
        &mut self,
        pos: Vector3<f32>,
        velocity: Vector3<f32>,
        roll: f32,
    ) {
        if self.particles.len() >= MAX_PARTICLES {
            return;
        }
        // `SingleQuadParticle.quadSize` : `0.1 * (r*0.5+0.5) * 2` puis
        // `scale(1.5F)` ; largeur totale = 2 × quadSize.
        let quad_f = self.next_f32() * 0.5 + 0.5;
        let size = 0.4 * quad_f * 1.5;
        let max_age = self.next_i32_range(8, 18);
        self.particles.push(Particle {
            kind: ParticleKind::SculkCharge {
                roll_bits: roll.to_bits(),
            },
            position: pos,
            start: pos,
            velocity,
            age: 0,
            max_age,
            size,
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: 0.0,
            friction: 0.96,
            sprite: 0,
            roll: 0.0,
            spin: 0.0,
            spin_accel: 0.0,
            particle_random: 0.0,
            on_ground: false,
            stopped_by_collision: false,
        });
    }

    /// `ParticleTypes.SCULK_CHARGE_POP` (`SculkChargePopParticle.Provider`) :
    /// durée `nextInt(4) + 6`, `quadSize` par défaut (`scale(1.0F)`), vitesse
    /// exacte, pas de gravité.
    pub fn spawn_sculk_charge_pop(&mut self, pos: Vector3<f32>, velocity: Vector3<f32>) {
        if self.particles.len() >= MAX_PARTICLES {
            return;
        }
        let quad_f = self.next_f32() * 0.5 + 0.5;
        let size = 0.4 * quad_f;
        let max_age = self.next_i32_range(6, 9);
        self.particles.push(Particle {
            kind: ParticleKind::SculkChargePop,
            position: pos,
            start: pos,
            velocity,
            age: 0,
            max_age,
            size,
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: 0.0,
            friction: 0.96,
            sprite: 0,
            roll: 0.0,
            spin: 0.0,
            spin_accel: 0.0,
            particle_random: 0.0,
            on_ground: false,
            stopped_by_collision: false,
        });
    }

    /// `ParticleTypes.SONIC_BOOM` (`SonicBoomParticle`) : `lifetime = 16`,
    /// `quadSize = 1.5F` (largeur 3.0), couleur grise tirée par
    /// `HugeExplosionParticle` (`r·0.6 + 0.4`), immobile.
    pub fn spawn_sonic_boom(&mut self, pos: Vector3<f32>) {
        if self.particles.len() >= MAX_PARTICLES {
            return;
        }
        let f = self.next_f32() * 0.6 + 0.4;
        self.particles.push(Particle {
            kind: ParticleKind::SonicBoom,
            position: pos,
            start: pos,
            velocity: Vector3::new(0.0, 0.0, 0.0),
            age: 0,
            max_age: 16,
            size: 3.0,
            color: [f, f, f, 1.0],
            gravity: 0.0,
            friction: DEFAULT_FRICTION,
            sprite: 0,
            roll: 0.0,
            spin: 0.0,
            spin_accel: 0.0,
            particle_random: 0.0,
            on_ground: false,
            stopped_by_collision: false,
        });
    }

    /// `ParticleTypes.EGG_CRACK` (`SuspendedTownParticle.EggCrackProvider`).
    /// Une particule de fissure d'œuf (Sniffer, œufs de tortue non émis par
    /// `TurtleEggBlock` en 1.20.1).
    pub fn spawn_egg_crack(&mut self, pos: Vector3<f32>, velocity: Vector3<f32>) {
        if self.particles.len() >= MAX_PARTICLES {
            return;
        }
        // Constructeur `SuspendedTownParticle` : f gris consommé (puis couleur
        // écrasée à blanc), `quadSize *= r·0.6+0.5`, durée `20/(r·0.8+0.2)`,
        // vitesse ×0.02.
        let _ = self.next_f32() * 0.1 + 0.2;
        let quad_f = self.next_f32() * 0.5 + 0.5;
        let size = 0.4 * quad_f * (self.next_f32() * 0.6 + 0.5);
        let max_age = (20.0 / (self.next_f32() * 0.8 + 0.2)) as i32;
        self.particles.push(Particle {
            kind: ParticleKind::EggCrack,
            position: pos,
            start: pos,
            velocity: velocity * 0.02,
            age: 0,
            max_age: max_age.max(1),
            size,
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: 0.0,
            friction: 0.99,
            sprite: 0,
            roll: 0.0,
            spin: 0.0,
            spin_accel: 0.0,
            particle_random: 0.0,
            on_ground: false,
            stopped_by_collision: false,
        });
    }

    /// `LevelRenderer.levelEvent(3009, pos, 0)` (`ParticleUtils.
    /// spawnParticlesOnBlockFaces(..., EGG_CRACK, UniformInt.of(3, 6))`).
    pub fn spawn_egg_crack_faces(&mut self, pos: (i32, i32, i32)) {
        for dir in EGG_FACE_DIRS {
            let count = self.next_i32_range(3, 6);
            for _ in 0..count {
                let vx = self.next_f32_range(-0.5, 0.5);
                let vy = self.next_f32_range(-0.5, 0.5);
                let vz = self.next_f32_range(-0.5, 0.5);
                let p = particle_on_face_pos(self, pos, dir, 0.55);
                self.spawn_egg_crack(p, Vector3::new(vx, vy, vz));
            }
        }
    }

    /// `LevelRenderer.levelEvent(3006, pos, value)` — charge sculk
    /// (`SculkSpreader`). `full_block` est
    /// `level.getBlockState(pos).isCollisionShapeFullBlock(...)` pour la
    /// valeur 0. Renvoie le son local `block.sculk.charge` à jouer
    /// (`volume`, `pitch`) s'il est tiré.
    pub fn spawn_sculk_charge_event(
        &mut self,
        pos: (i32, i32, i32),
        value: i32,
        full_block: bool,
    ) -> Option<(f32, f32)> {
        let k = value >> 6;
        if k > 0 {
            let kf = k as f32;
            let mut sound = None;
            if self.next_f32() < 0.3 + kf * 0.1 {
                let volume = 0.15 + 0.02 * kf * kf * self.next_f32();
                let pitch = 0.4 + 0.3 * kf * self.next_f32();
                sound = Some((volume, pitch));
            }
            let b0 = (value & 63) as u8;
            let max_count = k.max(0) as u32 + 1;
            let mut faces: Vec<((i32, i32, i32), bool)> = Vec::new();
            if b0 == 0 {
                for dir in EGG_FACE_DIRS {
                    let roll_pi = dir == (0, -1, 0);
                    faces.push((dir, roll_pi));
                }
            } else {
                for dir in crate::world::block_entity::sculk_catalyst::Dir::ALL {
                    if b0 & (1 << dir.index()) != 0 {
                        let roll_pi = dir == crate::world::block_entity::sculk_catalyst::Dir::Up;
                        faces.push((dir.step(), roll_pi));
                    }
                }
            }
            let multi = b0 == 0;
            for (dir, roll_pi) in faces {
                let count = (self.next_u32() % max_count) as usize;
                let offset = if multi {
                    if dir.1 != 0 { 0.65 } else { 0.57 }
                } else {
                    0.35
                };
                let roll = if roll_pi { std::f32::consts::PI } else { 0.0 };
                for _ in 0..count {
                    // `supplier.get()` (3 tirages) est évalué avant les
                    // coordonnées ; seuls les axes sans pas reçoivent la vitesse.
                    let vx = self.next_f32_range(-0.005, 0.005);
                    let vy = self.next_f32_range(-0.005, 0.005);
                    let vz = self.next_f32_range(-0.005, 0.005);
                    let p = particle_on_face_pos(self, pos, dir, offset);
                    let v = Vector3::new(
                        if dir.0 == 0 { vx } else { 0.0 },
                        if dir.1 == 0 { vy } else { 0.0 },
                        if dir.2 == 0 { vz } else { 0.0 },
                    );
                    self.spawn_sculk_charge(p, v, roll);
                }
            }
            sound
        } else {
            let (count, radius) = if full_block { (40usize, 0.45f32) } else { (20, 0.25f32) };
            let cx = pos.0 as f32 + 0.5;
            let cy = pos.1 as f32 + 0.5;
            let cz = pos.2 as f32 + 0.5;
            for _ in 0..count {
                let f12 = 2.0 * self.next_f32() - 1.0;
                let f14 = 2.0 * self.next_f32() - 1.0;
                let f15 = 2.0 * self.next_f32() - 1.0;
                let p = Vector3::new(cx + f12 * radius, cy + f14 * radius, cz + f15 * radius);
                let v = Vector3::new(f12 * 0.07, f14 * 0.07, f15 * 0.07);
                self.spawn_sculk_charge_pop(p, v);
            }
            Some((1.0, 1.0))
        }
    }

    /// Avance les signaux de vibration d'un tick
    /// (`VibrationSignalParticle.tick` : `Mth.lerp(1/(lifetime-age), pos, target)`).
    fn tick_vibrations(&mut self) {
        for signal in &mut self.vibrations {
            signal.age = signal.age.saturating_add(1);
            if signal.age >= signal.max_age {
                continue;
            }
            let remaining = (signal.max_age - signal.age).max(1) as f32;
            let t = 1.0 / remaining;
            signal.position = signal.position + (signal.target - signal.position) * t;
        }
        self.vibrations
            .retain(|signal| signal.age >= 0 && signal.age < signal.max_age);
    }

    /// `WaterDropParticle` (1.20.1) : goutte de pluie créée par
    /// `LevelRenderer.tickRain` (`ParticleTypes.RAIN`).
    ///
    /// Constructeur : `xd *= 0.3` (l'appelant passe 0), `yd = rand·0.2 + 0.1`,
    /// `zd *= 0.3`, `setSize(0.01, 0.01)` (le quad garde `quadSize = 0.1`),
    /// `gravity = 0.06` appliquée directement (`yd -= 0.06`), donc `1.5` dans
    /// l'intégration `yd -= 0.04·gravity`, et `lifetime = 8/(r·0.8+0.2)`.
    pub fn spawn_water_drop(&mut self, position: Vector3<f32>) {
        if self.particles.len() >= MAX_PARTICLES {
            return;
        }
        let yd = self.next_f32() * 0.2 + 0.1;
        let lifetime = (8.0 / (self.next_f32() * 0.8 + 0.2)) as i32;
        self.particles.push(Particle {
            kind: ParticleKind::Rain,
            position,
            start: position,
            velocity: Vector3::new(0.0, yd, 0.0),
            age: 0,
            max_age: lifetime.max(1),
            // `quadSize = 0.1` → largeur totale 0.2.
            size: 0.2,
            color: [1.0, 1.0, 1.0, 1.0],
            gravity: 1.5,
            friction: DEFAULT_FRICTION,
            sprite: 0,
            roll: 0.0,
            spin: 0.0,
            spin_accel: 0.0,
            particle_random: 0.0,
            on_ground: false,
            stopped_by_collision: false,
        });
    }

    /// Totem d'immortalité : `TrackingEmitter` (30 ticks, 16 essais/tick).
    ///
    /// `ClientPacketListener.handleEntityEvent` (événement 35) crée
    /// `particleEngine.createTrackingEmitter(entity, TOTEM_OF_UNDYING, 30)`.
    /// Chaque tick du `TrackingEmitter` tente 16 points dans le cube
    /// `[-1, 1]³`, rejette ceux hors de la sphère unité, puis émet à
    /// `(x + d0/4, y + 0.5·hauteur + d1/4, z + d2/4)` avec la vitesse
    /// `(d0, d1 + 0.2, d2)`. Le moteur n'a pas d'émetteur persistant : les 30
    /// ticks sont émis d'un coup à l'activation (`pos` = centre du joueur).
    pub fn spawn_totem_activation(&mut self, pos: Vector3<f32>) {
        const TICKS: usize = 30;
        for _ in 0..TICKS {
            for _ in 0..16 {
                let d0 = self.next_f32() * 2.0 - 1.0;
                let d1 = self.next_f32() * 2.0 - 1.0;
                let d2 = self.next_f32() * 2.0 - 1.0;
                if d0 * d0 + d1 * d1 + d2 * d2 > 1.0 {
                    continue;
                }
                if self.particles.len() >= MAX_PARTICLES {
                    return;
                }
                let position = pos + Vector3::new(d0 / 4.0, d1 / 4.0, d2 / 4.0);
                let velocity = Vector3::new(d0, d1 + 0.2, d2);

                // `TotemParticle` : friction 0.6, `quadSize *= 0.75` (déjà
                // inclus dans `KindSpec::size`), durée 60 + nextInt(12),
                // couleur aléatoire (1 cas sur 4 clair).
                let spec = kind_spec(ParticleKind::Totem);
                let max_age = self.next_i32_range(spec.lifetime.0, spec.lifetime.1);
                let size = self.next_f32_range(spec.size.0, spec.size.1).max(0.0);
                let color = self.next_totem_color();
                self.particles.push(Particle {
                    kind: ParticleKind::Totem,
                    position,
                    start: position,
                    velocity,
                    age: 0,
                    max_age: max_age.max(1),
                    size,
                    color,
                    gravity: spec.gravity,
                    friction: spec.friction,
                    sprite: 0,
                    roll: 0.0,
                    spin: 0.0,
                    spin_accel: 0.0,
                    particle_random: 0.0,
                    on_ground: false,
                    stopped_by_collision: false,
                });
            }
        }
    }

    /// Casse de bloc : réplique `ParticleEngine.destroy` pour un cube plein.
    ///
    /// Vanilla découpe la `VoxelShape` en cellules de 0.25 bloc :
    /// `i = max(2, ceil(1.0/0.25)) = 4` par axe, soit **4×4×4 = 64**
    /// `TerrainParticle`. Chaque particule naît à `bloc + (d4, d5, d6)` avec
    /// `d = (l + 0.5)/4`, et la vitesse `(d4-0.5, d5-0.5, d6-0.5)` passe par
    /// le constructeur `Particle(x, y, z, xd, yd, zd)` (perturbation puis
    /// normalisation `·0.4` et `+0.1` en y).
    /// `HoneyBlock.showParticles(entity, n)` : `n` particules
    /// `BlockParticleOption(ParticleTypes.BLOCK, honey_block)` aux coordonnées
    /// de l'entité, vitesse nulle (`Level.addParticle(..., 0, 0, 0)`).
    pub fn spawn_block_particles(&mut self, block_id: u16, pos: Vector3<f32>, count: usize) {
        let spec = kind_spec(ParticleKind::BlockBreak {
            block_id,
            u: 0,
            v: 0,
        });
        let color = block_break_color(block_id);
        for _ in 0..count {
            if self.particles.len() >= MAX_PARTICLES {
                return;
            }
            let max_age = self
                .next_i32_range(spec.lifetime.0, spec.lifetime.1)
                .max(1);
            let size = self
                .next_f32_range(spec.size.0, spec.size.1)
                .max(0.0);
            let u = (self.next_f32() * 4.0).floor().min(3.0) as u8;
            let v = (self.next_f32() * 4.0).floor().min(3.0) as u8;
            self.particles.push(Particle {
                kind: ParticleKind::BlockBreak { block_id, u, v },
                position: pos,
                start: pos,
                velocity: Vector3::new(0.0, 0.0, 0.0),
                age: 0,
                max_age,
                size,
                color,
                gravity: spec.gravity,
                friction: spec.friction,
                sprite: 0,
                roll: 0.0,
                spin: 0.0,
                spin_accel: 0.0,
                particle_random: 0.0,
                on_ground: false,
                stopped_by_collision: false,
            });
        }
    }

    pub fn spawn_block_break(&mut self, block_id: u16, pos: Vector3<f32>) {
        self.spawn_block_break_tinted(block_id, pos, [1.0, 1.0, 1.0]);
    }

    /// Variante avec teinte de bloc (`BlockColors.getColor`) : `TerrainParticle`
    /// multiplie `rCol/gCol/bCol = 0.6` par la couleur du bloc (herbe/feuilles
    /// du biome, herbe haute…), sauf `grass_block` dont le sprite est `dirt`.
    pub fn spawn_block_break_tinted(
        &mut self,
        block_id: u16,
        pos: Vector3<f32>,
        tint: [f32; 3],
    ) {
        let spec = kind_spec(ParticleKind::BlockBreak {
            block_id,
            u: 0,
            v: 0,
        });
        let color = [0.6 * tint[0], 0.6 * tint[1], 0.6 * tint[2], 1.0];
        const N: usize = 4;
        for l in 0..N {
            for i in 0..N {
                for j in 0..N {
                    if self.particles.len() >= MAX_PARTICLES {
                        return;
                    }
                    let d4 = (l as f32 + 0.5) / N as f32;
                    let d5 = (i as f32 + 0.5) / N as f32;
                    let d6 = (j as f32 + 0.5) / N as f32;

                    // `Particle(ClientLevel, x, y, z, xd, yd, zd)` :
                    // `xd = xd + (rand*2-1)*0.4`, puis normalisation.
                    let mut xd = (d4 - 0.5) + (self.next_f32() * 2.0 - 1.0) * 0.4;
                    let mut yd = (d5 - 0.5) + (self.next_f32() * 2.0 - 1.0) * 0.4;
                    let mut zd = (d6 - 0.5) + (self.next_f32() * 2.0 - 1.0) * 0.4;
                    let d0 = (self.next_f32() + self.next_f32() + 1.0) * 0.15;
                    let d1 = (xd * xd + yd * yd + zd * zd).sqrt();
                    if d1 > 1e-6 {
                        xd = xd / d1 * d0 * 0.4;
                        yd = yd / d1 * d0 * 0.4 + 0.1;
                        zd = zd / d1 * d0 * 0.4;
                    }

                    let max_age = self
                        .next_i32_range(spec.lifetime.0, spec.lifetime.1)
                        .max(1);
                    let size = self
                        .next_f32_range(spec.size.0, spec.size.1)
                        .max(0.0);
                    // `uo/vo = random.nextFloat() * 3.0F` : cellule 4×4 de la
                    // texture du bloc, comme `TerrainParticle.getU0`.
                    let u = (self.next_f32() * 4.0).floor().min(3.0) as u8;
                    let v = (self.next_f32() * 4.0).floor().min(3.0) as u8;
                    self.particles.push(Particle {
                        kind: ParticleKind::BlockBreak { block_id, u, v },
                        // Centre du bloc + (d - 0.5).
                        position: pos + Vector3::new(d4 - 0.5, d5 - 0.5, d6 - 0.5),
                        start: pos + Vector3::new(d4 - 0.5, d5 - 0.5, d6 - 0.5),
                        velocity: Vector3::new(xd, yd, zd),
                        age: 0,
                        max_age,
                        size,
                        color,
                        gravity: spec.gravity,
                        friction: spec.friction,
                        sprite: 0,
                        roll: 0.0,
                        spin: 0.0,
                        spin_accel: 0.0,
                        particle_random: 0.0,
                        on_ground: false,
                        stopped_by_collision: false,
                    });
                }
            }
        }
    }

    /// Crée **une** particule avec une vitesse donnée : utilisé par les
    /// `animateTick` de blocs (`Level.addParticle(type, x, y, z, xd, yd, zd)`),
    /// où Vanilla fournit la vitesse explicitement. La durée de vie et la
    /// taille restent tirées du constructeur Java correspondant (`kind_spec`).
    pub fn spawn_with_velocity(
        &mut self,
        kind: ParticleKind,
        pos: Vector3<f32>,
        velocity: Vector3<f32>,
    ) {
        if self.particles.len() >= MAX_PARTICLES {
            return;
        }
        let spec = kind_spec(kind);
        let max_age = self
            .next_i32_range(spec.lifetime.0, spec.lifetime.1)
            .max(1);
        let size = self.next_f32_range(spec.size.0, spec.size.1).max(0.0);
        let color = match kind {
            ParticleKind::Note => self.next_note_color(),
            ParticleKind::BlockBreak { block_id, .. }
            | ParticleKind::BlockDust { block_id } => block_break_color(block_id),
            ParticleKind::FallingDust { block_id } => {
                rgb_to_rgba(falling_dust_color(block_id))
            }
            ParticleKind::DustColorTransition { from, .. } => rgb_to_rgba(from),
            _ => self.next_particle_color(kind).unwrap_or(spec.color),
        };
        let (sprite, spin, spin_accel, particle_random) =
            self.initial_sprite_state(kind);
        let velocity = self.initial_velocity_for(kind, velocity);
        let position = Self::offset_spawn_position(kind, pos);
        self.particles.push(Particle {
            kind,
            position,
            start: position,
            velocity,
            age: 0,
            max_age,
            size,
            color,
            gravity: spec.gravity,
            friction: spec.friction,
            sprite,
            roll: 0.0,
            spin,
            spin_accel,
            particle_random,
            on_ground: false,
            stopped_by_collision: false,
        });
    }

    /// Construit une particule `SpellParticle` (constructeur Java exact) à
    /// partir de sa couleur : `xd = 0.5 − rand`, `zd = 0.5 − rand`,
    /// `yd = g × 0.2`, puis `xd/zd ×= 0.1` si `r == 0 && b == 0` ; gravité
    /// `-0.1`, friction `0.96`, `quadSize ×= 0.75`, durée
    /// `8 / (rand·0.8 + 0.2)`, sans collision. Tirages sur `ambient_rng`.
    fn push_spell_particle_at(&mut self, pos: Vector3<f32>, rgb: u32, kind: ParticleKind) {
        if self.particles.len() >= MAX_PARTICLES {
            return;
        }
        let next_f = |rng: &mut u32| (next_u32_state(rng) >> 8) as f32 / 16_777_216.0;
        let r = ((rgb >> 16) & 255) as f32 / 255.0;
        let g = ((rgb >> 8) & 255) as f32 / 255.0;
        let b = (rgb & 255) as f32 / 255.0;
        let mut vx = 0.5 - next_f(&mut self.ambient_rng);
        let mut vz = 0.5 - next_f(&mut self.ambient_rng);
        let mut vy = g;
        vy *= 0.2;
        if r == 0.0 && b == 0.0 {
            vx *= 0.1;
            vz *= 0.1;
        }
        let lifetime =
            (8.0 / (next_f(&mut self.ambient_rng) * 0.8 + 0.2)).max(1.0) as i32;
        let quad_size = 0.1 * (next_f(&mut self.ambient_rng) * 0.5 + 0.5) * 2.0;
        let size = quad_size * 0.75 * 2.0;
        let alpha = if kind == ParticleKind::AmbientEntityEffect {
            0.15
        } else {
            1.0
        };
        self.particles.push(Particle {
            kind,
            position: pos,
            start: pos,
            velocity: Vector3::new(vx, vy, vz),
            age: 0,
            max_age: lifetime,
            size,
            color: [r, g, b, alpha],
            gravity: -0.1,
            friction: 0.96,
            sprite: 0,
            roll: 0.0,
            spin: 0.0,
            spin_accel: 0.0,
            particle_random: 0.0,
            on_ground: false,
            stopped_by_collision: false,
        });
    }

    /// `SpellParticle` (`ENTITY_EFFECT` / `AMBIENT_ENTITY_EFFECT`) à une
    /// position et couleur imposées : sorts de lanceur (`SpellcasterIllager`),
    /// cloche de village (`BellBlockEntity.showBellParticles`), nuage d'effet
    /// (`AreaEffectCloud`, couleur passée en arguments de vitesse en Java).
    /// `ambient` choisit `AMBIENT_ENTITY_EFFECT` (alpha initial `0.15`).
    pub fn spawn_spell_particle(&mut self, position: Vector3<f32>, rgb: u32, ambient: bool) {
        let kind = if ambient {
            ParticleKind::AmbientEntityEffect
        } else {
            ParticleKind::EntityEffect
        };
        self.push_spell_particle_at(position, rgb, kind);
    }

    /// `ParticleTypes.WITCH` (`SpellParticle.WitchProvider`) : `f = rand ×
    /// 0.5 + 0.35`, couleur `(f, 0, f)` et sprites `spell_7 → spell_0`.
    pub fn spawn_witch_particle(&mut self, position: Vector3<f32>) {
        let f = (next_u32_state(&mut self.ambient_rng) >> 8) as f32 / 16_777_216.0
            * 0.5
            + 0.35;
        let channel = (f * 255.0) as u32;
        let rgb = (channel << 16) | channel;
        self.push_spell_particle_at(position, rgb, ParticleKind::Witch);
    }

    /// `LivingEntity.tickEffects` côté client : particule d'effet de statut
    /// (`ENTITY_EFFECT` / `AMBIENT_ENTITY_EFFECT`) au-dessus d'une entité.
    ///
    /// Reproduit exactement le tirage de `LivingEntity.tickEffects` :
    ///   · `flag = isInvisible ? random.nextInt(15) == 0 : random.nextBoolean()` ;
    ///   · si tous les effets visibles sont ambiants (`ambient`), `flag &=
    ///     random.nextInt(5) == 0` (le tirage est consommé même si `flag` est
    ///     déjà faux, comme le `&=` Java) ;
    ///   · position `(x + (2d−1)·0.5·largeur, y + d·hauteur, z + (2d−1)·0.5·largeur)`
    ///     (`getRandomX(0.5)`, `getRandomY()`, `getRandomZ(0.5)`).
    ///
    /// Le constructeur `SpellParticle` est partagé via
    /// [`Self::push_spell_particle_at`]. Tous les tirages utilisent
    /// `ambient_rng` (flux visuel), sans toucher au RNG de jeu. Renvoie vrai
    /// si une particule a été émise.
    pub fn spawn_living_entity_effect_particle(
        &mut self,
        position: Vector3<f32>,
        width: f32,
        height: f32,
        rgb: u32,
        ambient: bool,
        invisible: bool,
    ) -> bool {
        let next_f = |rng: &mut u32| (next_u32_state(rng) >> 8) as f32 / 16_777_216.0;
        let roll = if invisible {
            next_u32_state(&mut self.ambient_rng) % 15 == 0
        } else {
            (next_u32_state(&mut self.ambient_rng) >> 31) != 0
        };
        let mut flag = roll;
        if ambient {
            flag &= next_u32_state(&mut self.ambient_rng) % 5 == 0;
        }
        if !flag || self.particles.len() >= MAX_PARTICLES {
            return false;
        }
        let dx = 2.0 * next_f(&mut self.ambient_rng) - 1.0;
        let dy = next_f(&mut self.ambient_rng);
        let dz = 2.0 * next_f(&mut self.ambient_rng) - 1.0;
        let pos = Vector3::new(
            position.x + width * dx * 0.5,
            position.y + height * dy,
            position.z + width * dz * 0.5,
        );
        let kind = if ambient {
            ParticleKind::AmbientEntityEffect
        } else {
            ParticleKind::EntityEffect
        };
        self.push_spell_particle_at(pos, rgb, kind);
        true
    }

    /// `PowderSnowBlock.entityInside` côté client (1.20.1) : une entité qui
    /// se déplace dans la poudreuse tire `nextBoolean()` ; si vrai, émet un
    /// `SNOWFLAKE` à `(x, blockY + 1, z)` avec une vitesse horizontale
    /// `randomBetween(-1, 1) × 0.083333336` et `yd = 0.05`. Le tirage utilise
    /// le flux `ambient_rng` (visuel, sans perturber le RNG de jeu).
    /// Renvoie vrai si une particule a été émise.
    pub fn spawn_powder_snow_snowflake(&mut self, x: f32, block_y: i32, z: f32) -> bool {
        let roll = next_u32_state(&mut self.ambient_rng);
        if roll < 0x8000_0000 {
            return false;
        }
        let next_f = |rng: &mut u32| {
            (next_u32_state(rng) >> 8) as f32 / 16_777_216.0
        };
        let vx = (next_f(&mut self.ambient_rng) * 2.0 - 1.0) * 0.083_333_336;
        let vz = (next_f(&mut self.ambient_rng) * 2.0 - 1.0) * 0.083_333_336;
        self.spawn_with_velocity(
            ParticleKind::Snowflake,
            Vector3::new(x, block_y as f32 + 1.0, z),
            Vector3::new(vx, 0.05, vz),
        );
        true
    }

    /// Variante de [`Self::spawn_with_velocity`] avec une couleur imposée
    /// (`AreaEffectCloud` : `DATA_COLOR` passée à `ENTITY_EFFECT`, comme
    /// `SpellParticle.MobProvider.setColor`).
    pub fn spawn_with_velocity_colored(
        &mut self,
        kind: ParticleKind,
        pos: Vector3<f32>,
        velocity: Vector3<f32>,
        rgb: u32,
    ) {
        if self.particles.len() >= MAX_PARTICLES {
            return;
        }
        let spec = kind_spec(kind);
        let max_age = self
            .next_i32_range(spec.lifetime.0, spec.lifetime.1)
            .max(1);
        let size = self.next_f32_range(spec.size.0, spec.size.1).max(0.0);
        let color = [
            ((rgb >> 16) & 255) as f32 / 255.0,
            ((rgb >> 8) & 255) as f32 / 255.0,
            (rgb & 255) as f32 / 255.0,
            1.0,
        ];
        self.particles.push(Particle {
            kind,
            position: pos,
            start: pos,
            velocity,
            age: 0,
            max_age,
            size,
            color,
            gravity: spec.gravity,
            friction: spec.friction,
            sprite: 0,
            roll: 0.0,
            spin: 0.0,
            spin_accel: 0.0,
            particle_random: 0.0,
            on_ground: false,
            stopped_by_collision: false,
        });
    }

    /// Particule d'ambiance d'un biome (`ClientLevel.doAnimateTick` :
    /// `Biome.getAmbientParticle()` → `AmbientParticleSettings.getOptions()`).
    /// Construit la particule avec sa formule de provider exacte sur le RNG
    /// d'ambiance fourni par l'appelant (`particles_ambient`), sans toucher au
    /// flux `self.rng` :
    ///   · `Ash` : `AshParticle` (`BaseAshSmokeParticle` scale 0.5, gravité
    ///     0.1, couleur grise `r·0.5`, durée `20/(r·0.8+0.2)·0.5`) ;
    ///   · `WhiteAsh` : `WhiteAshParticle` (`BaseAshSmokeParticle` scale 1,
    ///     gravité 0.0125, couleur fixe, vitesses `-1.9·r·r·0.1` / `-0.5·r·r·0.5`) ;
    ///   · `CrimsonSpore` : `SuspendedParticle` 6-arg (`y - 0.125`,
    ///     vitesses gaussiennes `1e-6`/`1e-4`/`1e-6`, couleur 0.9/0.4/0.5) ;
    ///   · `WarpedSpore` : `SuspendedParticle` 6-arg (`y - 0.125`,
    ///     `yd = r·-1.9·r·0.1`, couleur 0.1/0.1/0.3).
    /// Les autres types ne sont pas utilisés par les biomes Vanilla 1.20.1
    /// (un datapack les ignorant est documenté dans l'en-tête).
    pub fn spawn_biome_ambient(
        &mut self,
        kind: ParticleKind,
        position: Vector3<f32>,
        rng: &mut u32,
    ) {
        use ParticleKind::*;
        if self.particles.len() >= MAX_PARTICLES {
            return;
        }
        let mut next_f = |rng: &mut u32| (next_u32_state(rng) >> 8) as f32 / 16_777_216.0;
        let mut gauss = |rng: &mut u32| {
            let u1 = next_f(rng).max(1.0e-7);
            let u2 = next_f(rng);
            (-2.0 * u1.ln()).sqrt() * (std::f32::consts::TAU * u2).cos()
        };
        let spec = kind_spec(kind);
        let (start, velocity, max_age, size, color, gravity) = match kind {
            Ash => {
                let r_size = next_f(rng);
                // `quadSize = 0.1·(r·0.5+0.5)` puis `*= 0.75` ; largeur ×2.
                let size = 0.4 * (r_size * 0.5 + 0.5) * 0.75;
                let r_color = next_f(rng);
                let c = r_color * 0.5;
                let r_life = next_f(rng);
                let life = (20.0 / (r_life * 0.8 + 0.2)) as i32;
                (
                    position,
                    Vector3::new(0.0, 0.0, 0.0),
                    life.max(1),
                    size,
                    [c, c, c, 1.0],
                    spec.gravity,
                )
            }
            WhiteAsh => {
                let r_size = next_f(rng);
                let size = 0.4 * (r_size * 0.5 + 0.5) * 0.75;
                let r_life = next_f(rng);
                let life = (20.0 / (r_life * 0.8 + 0.2)) as i32;
                let vx = next_f(rng) * -1.9 * next_f(rng) * 0.1;
                let vy = next_f(rng) * -0.5 * next_f(rng) * 0.1 * 5.0;
                let vz = next_f(rng) * -1.9 * next_f(rng) * 0.1;
                (
                    position,
                    Vector3::new(vx, vy, vz),
                    life.max(1),
                    size,
                    [0.729_411_8, 0.694_117_67, 0.760_784_3, 1.0],
                    spec.gravity,
                )
            }
            CrimsonSpore => {
                let r_size = next_f(rng);
                let size = 0.4 * (r_size * 0.5 + 0.5) * (next_f(rng) * 0.6 + 0.6);
                let r_life = next_f(rng);
                let life = (16.0 / (r_life * 0.8 + 0.2)) as i32;
                let vx = gauss(rng) * 1.0e-6;
                let vy = gauss(rng) * 1.0e-4;
                let vz = gauss(rng) * 1.0e-6;
                (
                    Vector3::new(position.x, position.y - 0.125, position.z),
                    Vector3::new(vx, vy, vz),
                    life.max(1),
                    size,
                    [0.9, 0.4, 0.5, 1.0],
                    spec.gravity,
                )
            }
            WarpedSpore => {
                let r_size = next_f(rng);
                let size = 0.4 * (r_size * 0.5 + 0.5) * (next_f(rng) * 0.6 + 0.6);
                let r_life = next_f(rng);
                let life = (16.0 / (r_life * 0.8 + 0.2)) as i32;
                let vy = next_f(rng) * -1.9 * next_f(rng) * 0.1;
                (
                    Vector3::new(position.x, position.y - 0.125, position.z),
                    Vector3::new(0.0, vy, 0.0),
                    life.max(1),
                    size,
                    [0.1, 0.1, 0.3, 1.0],
                    spec.gravity,
                )
            }
            _ => return,
        };
        let _ = &mut next_f;
        self.particles.push(Particle {
            kind,
            position: start,
            start,
            velocity,
            age: 0,
            max_age,
            size,
            color,
            gravity,
            friction: spec.friction,
            sprite: 0,
            roll: 0.0,
            spin: 0.0,
            spin_accel: 0.0,
            particle_random: 0.0,
            on_ground: false,
            stopped_by_collision: false,
        });
    }

    /// Encre de calmar (`Squid.spawnInk` → `ParticleTypes.SQUID_INK` /
    /// `GLOW_SQUID_INK`). `rgb` est la teinte `0xRRGGBB` (blanc pour le
    /// calmar, `(204, 31, 102)` pour le calmar lumineux). La durée est
    /// `(int)(quadSize · 12 / (rand·0.8 + 0.2))` avec `quadSize = 0.5`.
    pub fn spawn_squid_ink(
        &mut self,
        pos: Vector3<f32>,
        velocity: Vector3<f32>,
        rgb: u32,
    ) {
        if self.particles.len() >= MAX_PARTICLES {
            return;
        }
        let r = self.next_f32();
        let lifetime = (6.0 / (r * 0.8 + 0.2)) as i32;
        let color = rgb_to_rgba(rgb);
        self.particles.push(Particle {
            kind: ParticleKind::SquidInk,
            position: pos,
            start: pos,
            velocity,
            age: 0,
            max_age: lifetime.max(1),
            size: 1.0,
            color,
            gravity: 0.0,
            friction: 0.92,
            sprite: 0,
            roll: 0.0,
            spin: 0.0,
            spin_accel: 0.0,
            particle_random: 0.0,
            on_ground: false,
            stopped_by_collision: false,
        });
    }

    /// Note de bloc (`NoteBlock.triggerEvent`) : `NoteParticle` avec la couleur
    /// exacte dérivée de la note. Vanilla passe `xd = note / 24.0` et calcule
    /// `r = max(0, sin(note/24·2π)·0.65 + 0.35)`, idem pour g/b décalés de
    /// 1/3 et 2/3 de tour. Durée 6 ticks, `quadSize *= 1.5` (largeur 0.3).
    pub fn spawn_note(&mut self, pos: Vector3<f32>, note: u8, velocity: Vector3<f32>) {
        if self.particles.len() >= MAX_PARTICLES {
            return;
        }
        let t = note as f32 / 24.0;
        let tau = std::f32::consts::TAU;
        let channel = |offset: f32| ((t + offset) * tau).sin() * 0.65 + 0.35;
        let color = [
            channel(0.0).max(0.0),
            channel(1.0 / 3.0).max(0.0),
            channel(2.0 / 3.0).max(0.0),
            1.0,
        ];
        self.particles.push(Particle {
            kind: ParticleKind::Note,
            position: pos,
            start: pos,
            velocity,
            age: 0,
            max_age: 6,
            size: 0.3,
            color,
            gravity: 0.0,
            friction: 0.66,
            sprite: 0,
            roll: 0.0,
            spin: 0.0,
            spin_accel: 0.0,
            particle_random: 0.0,
            on_ground: false,
            stopped_by_collision: false,
        });
    }

    /// `AttackSweepParticle` (`ParticleTypes.SWEEP_ATTACK`) : une particule
    /// unique, durée 4 ticks, largeur 2.0 (`quadSize = 1.0 − speed·0.5` avec
    /// `speed = 0` dans `Player.sweepAttack`), couleur grise aléatoire
    /// `nextFloat()·0.6 + 0.4`.
    pub fn spawn_sweep_attack(&mut self, pos: Vector3<f32>) {
        if self.particles.len() >= MAX_PARTICLES {
            return;
        }
        let f = self.next_f32() * 0.6 + 0.4;
        self.particles.push(Particle {
            kind: ParticleKind::SweepAttack,
            position: pos,
            start: pos,
            velocity: Vector3::new(0.0, 0.0, 0.0),
            age: 0,
            max_age: 4,
            size: 2.0,
            color: [f, f, f, 1.0],
            gravity: 0.0,
            friction: DEFAULT_FRICTION,
            sprite: 0,
            roll: 0.0,
            spin: 0.0,
            spin_accel: 0.0,
            particle_random: 0.0,
            on_ground: false,
            stopped_by_collision: false,
        });
    }

    /// `DustParticle` (`DustParticleOptions`, scale 1.0) : couleur packed
    /// `0xRRGGBB`. `DustParticleBase` applique
    /// `f = rand·0.4 + 0.6` puis, par canal,
    /// `(rand·0.2 + 0.8) · couleur · f`, `friction 0.96`,
    /// `quadSize *= 0.75`, `lifetime = 8/(rand·0.8 + 0.2)`.
    pub fn spawn_dust(&mut self, pos: Vector3<f32>, rgb: u32) {
        if self.particles.len() >= MAX_PARTICLES {
            return;
        }
        let f = self.next_f32() * 0.4 + 0.6;
        let channel = |value: u8, rng: &mut Self| {
            let c = value as f32 / 255.0;
            (rng.next_f32() * 0.2 + 0.8) * c * f
        };
        let r = channel((rgb >> 16) as u8, self);
        let g = channel((rgb >> 8) as u8, self);
        let b = channel(rgb as u8, self);
        let max_age = (8.0 / (self.next_f32() * 0.8 + 0.2)) as i32;
        self.particles.push(Particle {
            kind: ParticleKind::Dust { rgb },
            position: pos,
            start: pos,
            velocity: Vector3::new(0.0, 0.0, 0.0),
            age: 0,
            max_age: max_age.max(1),
            size: 0.15,
            color: [r, g, b, 1.0],
            gravity: 0.0,
            friction: 0.96,
            sprite: 0,
            roll: 0.0,
            spin: 0.0,
            spin_accel: 0.0,
            particle_random: 0.0,
            on_ground: false,
            stopped_by_collision: false,
        });
    }

    /// `/particle dust <r> <g> <b> <scale>` : `DustParticleOptions` +
    /// `DustParticleBase` — `scale` borné `0,01..4`, `quadSize = 0,15 ×
    /// scale`, durée `max((int)(8 / (r·0,8+0,2)) × scale, 1)`, vitesse
    /// d'entrée ×0,1 (`xd *= 0.1F`). `count` particules autour de `pos`
    /// (demi-arête `spread`, vitesse `direction × speed × [0,5..1]`).
    pub fn spawn_dust_burst(
        &mut self,
        pos: Vector3<f32>,
        rgb: u32,
        scale: f32,
        count: usize,
        spread: f32,
        speed: f32,
    ) {
        let scale = if scale.is_finite() {
            scale.clamp(0.01, 4.0)
        } else {
            1.0
        };
        let spread = if spread.is_finite() { spread.abs() } else { 0.0 };
        let speed = if speed.is_finite() { speed.abs() } else { 0.0 };
        let room = MAX_PARTICLES.saturating_sub(self.particles.len());
        let count = count.min(MAX_SPAWN_PER_CALL).min(room);
        for _ in 0..count {
            let offset = Vector3::new(
                self.next_f32_range(-spread, spread),
                self.next_f32_range(-spread, spread),
                self.next_f32_range(-spread, spread),
            );
            let direction = self.next_direction();
            let speed_scale = self.next_f32_range(0.5, 1.0);
            let velocity = direction * (speed * speed_scale * 0.1);
            let f = self.next_f32() * 0.4 + 0.6;
            let channel = |value: u8, rng: &mut Self| {
                let c = value as f32 / 255.0;
                (rng.next_f32() * 0.2 + 0.8) * c * f
            };
            let r = channel((rgb >> 16) as u8, self);
            let g = channel((rgb >> 8) as u8, self);
            let b = channel(rgb as u8, self);
            let max_age = {
                let i = (8.0 / (self.next_f32() * 0.8 + 0.2)) as i32;
                ((i as f32) * scale).max(1.0) as i32
            };
            self.particles.push(Particle {
                kind: ParticleKind::Dust { rgb },
                position: pos + offset,
                start: pos + offset,
                velocity,
                age: 0,
                max_age,
                size: 0.15 * scale,
                color: [r, g, b, 1.0],
                gravity: 0.0,
                friction: 0.96,
                sprite: 0,
                roll: 0.0,
                spin: 0.0,
                spin_accel: 0.0,
                particle_random: 0.0,
                on_ground: false,
                stopped_by_collision: false,
            });
        }
    }

    /// `ParticleTypes.FALLING_DUST` (`BlockParticleOption` +
    /// `FallingDustParticle`) : poussière qui tombe d'un bloc (sable, gravier,
    /// béton en poudre, enclume, œuf de dragon, sable/gravier suspects).
    /// Durée `max((int)(32 / (r·0.8 + 0.2) · 0.9), 1)`, `quadSize` par défaut
    /// `0.1·(r·0.5+0.5)·2` multiplié par `0.675`, gravité `0.003`/tick,
    /// couleur `BlockColors`/`getDustColor`.
    pub fn spawn_falling_dust(
        &mut self,
        block_id: u16,
        pos: Vector3<f32>,
        velocity: Vector3<f32>,
    ) {
        if self.particles.len() >= MAX_PARTICLES {
            return;
        }
        let quad_f = self.next_f32() * 0.5 + 0.5;
        let max_age = ((32.0 / (self.next_f32() * 0.8 + 0.2)) * 0.9) as i32;
        let size = 0.4 * quad_f * 0.674_999_95;
        self.particles.push(Particle {
            kind: ParticleKind::FallingDust { block_id },
            position: pos,
            start: pos,
            velocity,
            age: 0,
            max_age: max_age.max(1),
            size,
            color: rgb_to_rgba(falling_dust_color(block_id)),
            gravity: 0.075,
            friction: DEFAULT_FRICTION,
            sprite: 0,
            roll: 0.0,
            spin: 0.0,
            spin_accel: 0.0,
            particle_random: 0.0,
            on_ground: false,
            stopped_by_collision: false,
        });
    }

    /// `ParticleTypes.DUST_COLOR_TRANSITION` (`DustColorTransitionOptions`) :
    /// `fromColor`/`toColor` randomisés par `DustColorTransitionParticle`
    /// (`f = r·0.4+0.6` partagé, puis par canal `(r·0.2+0.8) · canal · f`),
    /// durée `max((int)(8 / (r·0.8+0.2)), 1)`, friction 0.96, courbe
    /// `Grow32`. Couleur rendue : interpolation linéaire `from → to` sur
    /// `age / (lifetime + 1)`.
    pub fn spawn_dust_color_transition(
        &mut self,
        pos: Vector3<f32>,
        velocity: Vector3<f32>,
        from_rgb: u32,
        to_rgb: u32,
    ) {
        if self.particles.len() >= MAX_PARTICLES {
            return;
        }
        // Ordre des tirages Vanilla (sans conséquence visible hors RNG) :
        // Particle.lifetime, SingleQuadParticle.quadSize, DustParticleBase
        // (f puis 3 canaux de la couleur de base), puis DustColorTransition
        // (f partagé, 3 canaux from, 3 canaux to).
        let max_age = ((8.0 / (self.next_f32() * 0.8 + 0.2)) as i32).max(1);
        let _quad_f = self.next_f32();
        let _base_f = self.next_f32() * 0.4 + 0.6;
        for _ in 0..3 {
            let _ = self.next_f32();
        }
        let f = self.next_f32() * 0.4 + 0.6;
        let from = self.randomize_transition_color(from_rgb, f);
        let to = self.randomize_transition_color(to_rgb, f);
        self.particles.push(Particle {
            kind: ParticleKind::DustColorTransition { from, to },
            position: pos,
            start: pos,
            velocity,
            age: 0,
            max_age,
            size: 0.15,
            color: rgb_to_rgba(from),
            gravity: 0.0,
            friction: 0.96,
            sprite: 0,
            roll: 0.0,
            spin: 0.0,
            spin_accel: 0.0,
            particle_random: 0.0,
            on_ground: false,
            stopped_by_collision: false,
        });
    }

    /// `/particle dust_color_transition <r> <g> <b> <scale> <r2> <g2> <b2>` :
    /// même base que [`Self::spawn_dust_burst`] (`scale` borné `0,01..4`,
    /// vitesse ×0,1, taille et durée ×`scale`), avec `from → to` randomisés
    /// par `DustColorTransitionParticle`.
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_dust_color_transition_burst(
        &mut self,
        pos: Vector3<f32>,
        from_rgb: u32,
        to_rgb: u32,
        scale: f32,
        count: usize,
        spread: f32,
        speed: f32,
    ) {
        let scale = if scale.is_finite() {
            scale.clamp(0.01, 4.0)
        } else {
            1.0
        };
        let spread = if spread.is_finite() { spread.abs() } else { 0.0 };
        let speed = if speed.is_finite() { speed.abs() } else { 0.0 };
        let room = MAX_PARTICLES.saturating_sub(self.particles.len());
        let count = count.min(MAX_SPAWN_PER_CALL).min(room);
        for _ in 0..count {
            let offset = Vector3::new(
                self.next_f32_range(-spread, spread),
                self.next_f32_range(-spread, spread),
                self.next_f32_range(-spread, spread),
            );
            let direction = self.next_direction();
            let speed_scale = self.next_f32_range(0.5, 1.0);
            let velocity = direction * (speed * speed_scale * 0.1);
            let i = (8.0 / (self.next_f32() * 0.8 + 0.2)) as i32;
            let max_age = ((i as f32) * scale).max(1.0) as i32;
            let f = self.next_f32() * 0.4 + 0.6;
            let from = self.randomize_transition_color(from_rgb, f);
            let to = self.randomize_transition_color(to_rgb, f);
            self.particles.push(Particle {
                kind: ParticleKind::DustColorTransition { from, to },
                position: pos + offset,
                start: pos + offset,
                velocity,
                age: 0,
                max_age,
                size: 0.15 * scale,
                color: rgb_to_rgba(from),
                gravity: 0.0,
                friction: 0.96,
                sprite: 0,
                roll: 0.0,
                spin: 0.0,
                spin_accel: 0.0,
                particle_random: 0.0,
                on_ground: false,
                stopped_by_collision: false,
            });
        }
    }

    /// `/particle block <bloc>` / `block_marker` : `TerrainParticle` de l'état
    /// donné (`BlockParticleOption`), couleur `0,6 × BlockColors`. La vitesse
    /// suit la convention commune de [`Self::spawn`].
    pub fn spawn_block_dust_burst(
        &mut self,
        block_id: u16,
        pos: Vector3<f32>,
        count: usize,
        spread: f32,
        speed: f32,
    ) {
        self.spawn(
            ParticleKind::BlockDust { block_id },
            pos,
            count,
            spread,
            speed,
        );
    }

    /// `/particle falling_dust <bloc>` : `FallingDustParticle` (constructeur
    /// sans vitesse : gravité 0,003, taille/durée de
    /// [`Self::spawn_falling_dust`]), `count` particules autour de `pos`.
    pub fn spawn_falling_dust_burst(
        &mut self,
        block_id: u16,
        pos: Vector3<f32>,
        count: usize,
        spread: f32,
    ) {
        let spread = if spread.is_finite() { spread.abs() } else { 0.0 };
        let room = MAX_PARTICLES.saturating_sub(self.particles.len());
        let count = count.min(MAX_SPAWN_PER_CALL).min(room);
        for _ in 0..count {
            let offset = Vector3::new(
                self.next_f32_range(-spread, spread),
                self.next_f32_range(-spread, spread),
                self.next_f32_range(-spread, spread),
            );
            self.spawn_falling_dust(block_id, pos + offset, Vector3::new(0.0, 0.0, 0.0));
        }
    }

    /// `DustColorTransitionParticle.randomizeColor` par canal :
    /// `(nextFloat() · 0.2 + 0.8) · canal · f`.
    fn randomize_transition_color(&mut self, rgb: u32, f: f32) -> u32 {
        let mut out = 0u32;
        for shift in [16u32, 8, 0] {
            let c = ((rgb >> shift) & 255) as f32 / 255.0;
            let v = ((self.next_f32() * 0.2 + 0.8) * c * f).clamp(0.0, 1.0);
            out |= ((v * 255.0).round() as u32) << shift;
        }
        out
    }

    /// `BreakingItemParticle` (`ParticleTypes.ITEM`) : éclat d'item.
    ///
    /// Le constructeur Java prend `quadSize` par défaut (`0.1·(r·0.5+0.5)·2`)
    /// puis le divise par 2, `gravity = 1.0`, `friction = 0.98`, durée par
    /// défaut `4/(r·0.9+0.1)` et une cellule d'icône aléatoire
    /// `uo/vo = nextFloat()*3` (`getU0` : `uo/4..(uo+1)/4`). La vitesse passée
    /// est appliquée telle quelle (`xd *= 0.1` sur une base nulle puis ajout).
    pub fn spawn_item_particle(
        &mut self,
        item_id: u16,
        pos: Vector3<f32>,
        velocity: Vector3<f32>,
    ) {
        if self.particles.len() >= MAX_PARTICLES {
            return;
        }
        let spec = kind_spec(ParticleKind::Item {
            item_id,
            u: 0,
            v: 0,
        });
        let max_age = self
            .next_i32_range(spec.lifetime.0, spec.lifetime.1)
            .max(1);
        let size = self.next_f32_range(spec.size.0, spec.size.1).max(0.0);
        // `uo/vo = random.nextFloat() * 3.0F` ; quantifié sur les 4 cellules
        // de 4 px de l'icône (16×16).
        let u = (self.next_f32() * 4.0).floor().min(3.0) as u8;
        let v = (self.next_f32() * 4.0).floor().min(3.0) as u8;
        self.particles.push(Particle {
            kind: ParticleKind::Item { item_id, u, v },
            position: pos,
            start: pos,
            velocity,
            age: 0,
            max_age,
            size,
            color: spec.color,
            gravity: spec.gravity,
            friction: spec.friction,
            sprite: 0,
            roll: 0.0,
            spin: 0.0,
            spin_accel: 0.0,
            particle_random: 0.0,
            on_ground: false,
            stopped_by_collision: false,
        });
    }

    /// `/particle item <pile>` : `BreakingItemParticle` (`ItemParticleOption`)
    /// — `count` éclats autour de `pos` (demi-arête `spread`), vitesse
    /// `direction × speed × [0,5..1] × 0,1` (`xd *= 0.1F`), avec la cellule
    /// d'icône aléatoire de [`Self::spawn_item_particle`].
    pub fn spawn_item_burst(
        &mut self,
        item_id: u16,
        pos: Vector3<f32>,
        count: usize,
        spread: f32,
        speed: f32,
    ) {
        let spread = if spread.is_finite() { spread.abs() } else { 0.0 };
        let speed = if speed.is_finite() { speed.abs() } else { 0.0 };
        let room = MAX_PARTICLES.saturating_sub(self.particles.len());
        let count = count.min(MAX_SPAWN_PER_CALL).min(room);
        for _ in 0..count {
            let offset = Vector3::new(
                self.next_f32_range(-spread, spread),
                self.next_f32_range(-spread, spread),
                self.next_f32_range(-spread, spread),
            );
            let direction = self.next_direction();
            let speed_scale = self.next_f32_range(0.5, 1.0);
            let velocity = direction * (speed * speed_scale * 0.1);
            self.spawn_item_particle(item_id, pos + offset, velocity);
        }
    }

    /// `ThrownEgg.handleEntityEvent(3)` / `Snowball.handleEntityEvent(3)` :
    /// `count` éclats `ITEM` du projectile à sa position. L'œuf ajoute une
    /// vitesse aléatoire `(nextFloat − 0.5) × jitter` par axe (`0.08`), la
    /// boule de neige aucune vitesse (`jitter = 0`).
    pub fn spawn_thrown_item_break(
        &mut self,
        item_id: u16,
        pos: Vector3<f32>,
        count: usize,
        jitter: f32,
    ) {
        let jitter = if jitter.is_finite() { jitter.abs() } else { 0.0 };
        let room = MAX_PARTICLES.saturating_sub(self.particles.len());
        let count = count.min(MAX_SPAWN_PER_CALL).min(room);
        for _ in 0..count {
            let velocity = if jitter > 0.0 {
                Vector3::new(
                    (self.next_f32() - 0.5) * jitter,
                    (self.next_f32() - 0.5) * jitter,
                    (self.next_f32() - 0.5) * jitter,
                )
            } else {
                Vector3::new(0.0, 0.0, 0.0)
            };
            self.spawn_item_particle(item_id, pos, velocity);
        }
    }

    /// `ThrownEnderpearl.onHit` : 32 particules `PORTAL` à `(x, y + rand×2, z)`
    /// avec vitesse `(nextGaussian, 0, nextGaussian)`.
    pub fn spawn_ender_pearl_teleport(&mut self, pos: Vector3<f32>) {
        for _ in 0..32 {
            if self.particles.len() >= MAX_PARTICLES {
                return;
            }
            let y = pos.y + self.next_f32() * 2.0;
            let velocity = Vector3::new(self.next_gaussian(), 0.0, self.next_gaussian());
            self.spawn_with_velocity(
                ParticleKind::Portal,
                Vector3::new(pos.x, y, pos.z),
                velocity,
            );
        }
    }

    /// Événement de niveau 2002 (`ThrownExperienceBottle.onHit` /
    /// `PotionUtils.getColor(Potions.WATER)` = `0x385DC6`) porté par
    /// `LevelRenderer.doLevelEvent` : 8 éclats `ITEM` de `splash_potion` au
    /// centre bas du bloc puis 100 particules `ENTITY_EFFECT` en éventail,
    /// chacune teintée `couleur × (0.75 + rand×0.25)` et vitesses transformées
    /// par `SpellParticle` (`yd × 0.2`, perturbation `0.5 − rand` en x/z,
    /// `×0.1` si vitesse horizontale nulle).
    pub fn spawn_experience_bottle_break(&mut self, pos: Vector3<f32>) {
        const WATER_RGB: u32 = 0x38_5D_C6;
        let vec3 = Vector3::new(
            pos.x.floor() + 0.5,
            pos.y.floor(),
            pos.z.floor() + 0.5,
        );
        if let Some(splash_item) =
            crate::minecraft_data::item_id_by_name("splash_potion").and_then(|id| u16::try_from(id).ok())
        {
            let room = MAX_PARTICLES.saturating_sub(self.particles.len());
            let count = 8usize.min(room);
            for _ in 0..count {
                let velocity = Vector3::new(
                    self.next_gaussian() * 0.15,
                    self.next_f32() * 0.2,
                    self.next_gaussian() * 0.15,
                );
                self.spawn_item_particle(splash_item, vec3, velocity);
            }
        }
        for _ in 0..100 {
            if self.particles.len() >= MAX_PARTICLES {
                return;
            }
            let distance = self.next_f32() * 4.0;
            let angle = self.next_f32() * std::f32::consts::TAU;
            let d25 = angle.cos() * distance;
            let d30 = 0.01 + self.next_f32() * 0.5;
            let d31 = angle.sin() * distance;
            let position =
                Vector3::new(vec3.x + d25 * 0.1, vec3.y + 0.3, vec3.z + d31 * 0.1);
            let mut vx = d25 + (self.next_f32() - 0.5);
            let mut vz = d31 + (self.next_f32() - 0.5);
            let vy = d30 * 0.2;
            if d25 == 0.0 && d31 == 0.0 {
                vx *= 0.1;
                vz *= 0.1;
            }
            let f2 = 0.75 + self.next_f32() * 0.25;
            let r = ((WATER_RGB >> 16) & 255) as f32 / 255.0 * f2;
            let g = ((WATER_RGB >> 8) & 255) as f32 / 255.0 * f2;
            let b = (WATER_RGB & 255) as f32 / 255.0 * f2;
            let spec = kind_spec(ParticleKind::EntityEffect);
            let max_age = ((8.0 / (self.next_f32() * 0.8 + 0.2)) as i32).max(1);
            let size = self.next_f32_range(spec.size.0, spec.size.1).max(0.0);
            self.particles.push(Particle {
                kind: ParticleKind::EntityEffect,
                position,
                start: position,
                velocity: Vector3::new(vx, vy, vz),
                age: 0,
                max_age,
                size,
                color: [r, g, b, 1.0],
                gravity: spec.gravity,
                friction: spec.friction,
                sprite: 0,
                roll: 0.0,
                spin: 0.0,
                spin_accel: 0.0,
                particle_random: 0.0,
                on_ground: false,
                stopped_by_collision: false,
            });
        }
    }

    /// `TrackingEmitter` (3 ticks par défaut) : 16 essais par tick dans le cube
    /// `[-1, 1]³`, rejet hors sphère, particules à `centre + d/4` avec la
    /// vitesse `(d0, d1 + 0.2, d2)`. Utilisé par `CriticalHit`
    /// (`ClientPacketListener.handleAnimate` action 4 → `Player.crit`).
    pub fn spawn_tracking_emitter(
        &mut self,
        kind: ParticleKind,
        center: Vector3<f32>,
        ticks: usize,
    ) {
        for _ in 0..ticks {
            for _ in 0..16 {
                let d0 = self.next_f32() * 2.0 - 1.0;
                let d1 = self.next_f32() * 2.0 - 1.0;
                let d2 = self.next_f32() * 2.0 - 1.0;
                if d0 * d0 + d1 * d1 + d2 * d2 > 1.0 {
                    continue;
                }
                if self.particles.len() >= MAX_PARTICLES {
                    return;
                }
                let spec = kind_spec(kind);
                let max_age = self
                    .next_i32_range(spec.lifetime.0, spec.lifetime.1)
                    .max(1);
                let size = self.next_f32_range(spec.size.0, spec.size.1).max(0.0);
                let color = match kind {
                    ParticleKind::Note => self.next_note_color(),
                    ParticleKind::BlockBreak { block_id, .. } => block_break_color(block_id),
                    _ => self.next_particle_color(kind).unwrap_or(spec.color),
                };
                self.particles.push(Particle {
                    kind,
                    position: center + Vector3::new(d0 / 4.0, d1 / 4.0, d2 / 4.0),
                    start: center + Vector3::new(d0 / 4.0, d1 / 4.0, d2 / 4.0),
                    velocity: Vector3::new(d0, d1 + 0.2, d2),
                    age: 0,
                    max_age,
                    size,
                    color,
                    gravity: spec.gravity,
                    friction: spec.friction,
                    sprite: 0,
                    roll: 0.0,
                    spin: 0.0,
                    spin_accel: 0.0,
                    particle_random: 0.0,
                    on_ground: false,
                    stopped_by_collision: false,
                });
            }
        }
    }

    /// `HugeExplosionParticle` : `lifetime = 6 + nextInt(4)`, couleur grise
    /// `r·0.6 + 0.4`, `quadSize = 2·(1 − shape·0.5)` (largeur totale ×2).
    /// `shape` est la vitesse passée par Vanilla (`life / lifeTime` pour les
    /// enfants de l'émetteur, `1.0` pour une explosion directe).
    fn spawn_huge_explosion(&mut self, pos: Vector3<f32>, shape: f32) {
        if self.particles.len() >= MAX_PARTICLES {
            return;
        }
        let max_age = 6 + self.next_i32_range(0, 3);
        let f = self.next_f32() * 0.6 + 0.4;
        let quad = (2.0 * (1.0 - shape.clamp(0.0, 1.0) * 0.5)).max(0.0);
        self.particles.push(Particle {
            kind: ParticleKind::HugeExplosion,
            position: pos,
            start: pos,
            velocity: Vector3::new(0.0, 0.0, 0.0),
            age: 0,
            max_age,
            size: quad * 2.0,
            color: [f, f, f, 1.0],
            gravity: 0.0,
            friction: DEFAULT_FRICTION,
            sprite: 0,
            roll: 0.0,
            spin: 0.0,
            spin_accel: 0.0,
            particle_random: 0.0,
            on_ground: false,
            stopped_by_collision: false,
        });
    }

    /// `Explosion.finalizeExplosion` : `EXPLOSION_EMITTER` si
    /// `radius >= 2.0` et interaction avec les blocs (toujours vrai dans ce
    /// moteur : TNT et lit utilisent `DESTROY`), sinon `HugeExplosionParticle`
    /// directe.
    pub fn spawn_explosion(&mut self, center: Vector3<f32>, emitter: bool) {
        if emitter {
            if self.particles.len() >= MAX_PARTICLES {
                return;
            }
            self.particles.push(Particle {
                kind: ParticleKind::ExplosionEmitter,
                position: center,
                start: center,
                velocity: Vector3::new(1.0, 0.0, 0.0),
                age: 0,
                max_age: 8,
                size: 0.2,
                color: [1.0, 1.0, 1.0, 1.0],
                gravity: 0.0,
                friction: DEFAULT_FRICTION,
                sprite: 0,
                roll: 0.0,
                spin: 0.0,
                spin_accel: 0.0,
                particle_random: 0.0,
                on_ground: false,
                stopped_by_collision: false,
            });
        } else {
            self.spawn_huge_explosion(center, 1.0);
        }
    }

    /// `FireworkParticles.Starter` + `SparkParticle` : une explosion par entrée
    /// `Explosions` (Vanilla les espace de 2 ticks ; ici toutes au même tick,
    /// écart documenté), formes et couleurs exactes, plus un `FLASH`.
    pub fn spawn_firework_explosion(
        &mut self,
        center: Vector3<f32>,
        motion: Vector3<f32>,
        fireworks: &Fireworks,
    ) {
        for explosion in &fireworks.explosions {
            let colors = explosion.colors_or_black();
            let fade = &explosion.fade_colors;
            match explosion.shape() {
                FireworkShape::SmallBall => {
                    self.spawn_firework_ball(center, 0.25, 2, &colors, fade, explosion);
                }
                FireworkShape::LargeBall => {
                    self.spawn_firework_ball(center, 0.5, 4, &colors, fade, explosion);
                }
                FireworkShape::Star => {
                    self.spawn_firework_shape(
                        center,
                        0.5,
                        &[
                            (0.0, 1.0),
                            (0.3455, 0.309),
                            (0.9511, 0.309),
                            (0.379_591_84, -0.126_530_61),
                            (0.612_244_9, -0.804_081_6),
                            (0.0, -0.359_183_67),
                        ],
                        &colors,
                        fade,
                        explosion,
                        false,
                    );
                }
                FireworkShape::Creeper => {
                    self.spawn_firework_shape(
                        center,
                        0.5,
                        &[
                            (0.0, 0.2),
                            (0.2, 0.2),
                            (0.2, 0.6),
                            (0.6, 0.6),
                            (0.6, 0.2),
                            (0.2, 0.2),
                            (0.2, 0.0),
                            (0.4, 0.0),
                            (0.4, -0.6),
                            (0.2, -0.6),
                            (0.2, -0.4),
                            (0.0, -0.4),
                        ],
                        &colors,
                        fade,
                        explosion,
                        true,
                    );
                }
                FireworkShape::Burst => {
                    self.spawn_firework_burst(center, motion, &colors, fade, explosion);
                }
            }
            // `ParticleTypes.FLASH` coloré par la première couleur.
            let color = colors[0];
            if self.particles.len() < MAX_PARTICLES {
                self.particles.push(Particle {
                    kind: ParticleKind::FireworkFlash,
                    position: center,
                    start: center,
                    velocity: Vector3::new(0.0, 0.0, 0.0),
                    age: 0,
                    max_age: 4,
                    size: 14.2,
                    color: [
                        ((color >> 16) & 255) as f32 / 255.0,
                        ((color >> 8) & 255) as f32 / 255.0,
                        (color & 255) as f32 / 255.0,
                        0.6,
                    ],
                    gravity: 0.0,
                    friction: DEFAULT_FRICTION,
                    sprite: 0,
                    roll: 0.0,
                    spin: 0.0,
                    spin_accel: 0.0,
                    particle_random: 0.0,
                    on_ground: false,
                    stopped_by_collision: false,
                });
            }
        }
    }

    /// `Starter.createParticle` : couleur principale tirée dans `colors`,
    /// `FadeColors` tirée dans `fade_colors`.
    fn spawn_firework_spark(
        &mut self,
        position: Vector3<f32>,
        velocity: Vector3<f32>,
        colors: &[i32],
        fade_colors: &[i32],
        explosion: &FireworkExplosion,
    ) {
        if self.particles.len() >= MAX_PARTICLES || colors.is_empty() {
            return;
        }
        let color = colors[(self.next_u32() as usize) % colors.len()];
        let fade = if fade_colors.is_empty() {
            None
        } else {
            Some(fade_colors[(self.next_u32() as usize) % fade_colors.len()] as u32)
        };
        let max_age = 48 + self.next_i32_range(0, 11);
        self.particles.push(Particle {
            kind: ParticleKind::Firework {
                trail: explosion.trail,
                flicker: explosion.flicker,
                fade,
            },
            position,
            start: position,
            velocity,
            age: 0,
            max_age,
            size: 0.15,
            color: [
                ((color >> 16) & 255) as f32 / 255.0,
                ((color >> 8) & 255) as f32 / 255.0,
                (color & 255) as f32 / 255.0,
                0.99,
            ],
            gravity: 0.1,
            friction: 0.91,
            sprite: 0,
            roll: 0.0,
            spin: 0.0,
            spin_accel: 0.0,
            particle_random: 0.0,
            on_ground: false,
            stopped_by_collision: false,
        });
    }

    /// `Starter.createParticleBall` (petite/grande sphère).
    fn spawn_firework_ball(
        &mut self,
        center: Vector3<f32>,
        radius: f32,
        steps: i32,
        colors: &[i32],
        fade: &[i32],
        explosion: &FireworkExplosion,
    ) {
        for i in -steps..=steps {
            for j in -steps..=steps {
                let mut k = -steps;
                while k <= steps {
                    let d3 = j as f32 + (self.next_f32() - self.next_f32()) * 0.5;
                    let d4 = i as f32 + (self.next_f32() - self.next_f32()) * 0.5;
                    let d5 = k as f32 + (self.next_f32() - self.next_f32()) * 0.5;
                    let d6 = (d3 * d3 + d4 * d4 + d5 * d5).sqrt() / radius
                        + self.next_gaussian() * 0.05;
                    if d6.abs() > 1.0e-6 {
                        self.spawn_firework_spark(
                            center,
                            Vector3::new(d3 / d6, d4 / d6, d5 / d6),
                            colors,
                            fade,
                            explosion,
                        );
                    }
                    if i != -steps && i != steps && j != -steps && j != steps {
                        k += steps * 2 - 1;
                    }
                    k += 1;
                }
            }
        }
    }

    /// `Starter.createParticleShape` (étoile, creeper) : contour tourné de
    /// `i × π × d2` (`d2 = 0.34`, `0.034` pour le creeper), symétrique en Z.
    #[allow(clippy::too_many_arguments)]
    fn spawn_firework_shape(
        &mut self,
        center: Vector3<f32>,
        scale: f32,
        points: &[(f32, f32)],
        colors: &[i32],
        fade: &[i32],
        explosion: &FireworkExplosion,
        creeper: bool,
    ) {
        let (d0, d1) = points[0];
        self.spawn_firework_spark(
            center,
            Vector3::new(d0 * scale, d1 * scale, 0.0),
            colors,
            fade,
            explosion,
        );
        let f = self.next_f32() * std::f32::consts::PI;
        let d2 = if creeper { 0.034 } else { 0.34 };
        for i in 0..3 {
            let d3 = f + (i as f32 * std::f32::consts::PI) * d2;
            let mut d4 = d0;
            let mut d5 = d1;
            for point in points.iter().skip(1) {
                let d6 = point.0;
                let d7 = point.1;
                let mut d8 = 0.25;
                while d8 <= 1.0 {
                    let d9 = (d4 + (d6 - d4) * d8) * scale;
                    let d10 = (d5 + (d7 - d5) * d8) * scale;
                    let d11 = d9 * d3.sin();
                    let d9 = d9 * d3.cos();
                    for d12 in [-1.0, 1.0] {
                        self.spawn_firework_spark(
                            center,
                            Vector3::new(d9 * d12, d10, d11 * d12),
                            colors,
                            fade,
                            explosion,
                        );
                    }
                    d8 += 0.25;
                }
                d4 = d6;
                d5 = d7;
            }
        }
    }

    /// `Starter.createParticleBurst` : 70 étincelles autour de la vitesse de
    /// la fusée (`xd/zd × 0.5 + gauss × 0.15 + d0/d1`, `yd × 0.5 + rand × 0.5`).
    fn spawn_firework_burst(
        &mut self,
        center: Vector3<f32>,
        motion: Vector3<f32>,
        colors: &[i32],
        fade: &[i32],
        explosion: &FireworkExplosion,
    ) {
        let d0 = self.next_gaussian() * 0.05;
        let d1 = self.next_gaussian() * 0.05;
        for _ in 0..70 {
            let d2 = motion.x * 0.5 + self.next_gaussian() * 0.15 + d0;
            let d3 = motion.z * 0.5 + self.next_gaussian() * 0.15 + d1;
            let d4 = motion.y * 0.5 + self.next_f32() * 0.5;
            self.spawn_firework_spark(
                center,
                Vector3::new(d2, d4, d3),
                colors,
                fade,
                explosion,
            );
        }
    }

    /// Enfants de `HugeExplosionSeedParticle` : à chaque tick, 6 explosions
    /// dans un cube `±4` avec la vitesse `(life / 8, 0, 0)`.
    fn tick_explosion_emitters(&mut self) {
        let mut children = std::mem::take(&mut self.explosion_children_scratch);
        children.clear();
        let mut rng = self.rng;
        for p in &self.particles {
            if p.kind != ParticleKind::ExplosionEmitter || p.age >= 8 {
                continue;
            }
            for _ in 0..6 {
                let d0 = (next_u32_state(&mut rng) as f32 / 4_294_967_296.0
                    - next_u32_state(&mut rng) as f32 / 4_294_967_296.0)
                    * 4.0;
                let d1 = (next_u32_state(&mut rng) as f32 / 4_294_967_296.0
                    - next_u32_state(&mut rng) as f32 / 4_294_967_296.0)
                    * 4.0;
                let d2 = (next_u32_state(&mut rng) as f32 / 4_294_967_296.0
                    - next_u32_state(&mut rng) as f32 / 4_294_967_296.0)
                    * 4.0;
                let pos = p.position + Vector3::new(d0, d1, d2);
                let shape = p.age as f32 / 8.0;
                let max_age = 6 + (next_u32_state(&mut rng) % 4) as i32;
                let f = (next_u32_state(&mut rng) as f32 / 4_294_967_296.0) * 0.6 + 0.4;
                let quad = (2.0 * (1.0 - shape * 0.5)).max(0.0);
                children.push(Particle {
                    kind: ParticleKind::HugeExplosion,
                    position: pos,
                    start: pos,
                    velocity: Vector3::new(0.0, 0.0, 0.0),
                    age: 0,
                    max_age,
                    size: quad * 2.0,
                    color: [f, f, f, 1.0],
                    gravity: 0.0,
                    friction: DEFAULT_FRICTION,
                    sprite: 0,
                    roll: 0.0,
                    spin: 0.0,
                    spin_accel: 0.0,
                    particle_random: 0.0,
                    on_ground: false,
                    stopped_by_collision: false,
                });
            }
        }
        self.rng = rng;
        let room = MAX_PARTICLES.saturating_sub(self.particles.len());
        children.truncate(room);
        self.particles.append(&mut children);
        self.explosion_children_scratch = children;
    }

    /// Avance la simulation de `dt_ticks` ticks (au plus `MAX_TICK_STEP`).
    ///
    /// Intégration par tick, comme `Particle.tick` : âge +1, gravité, position
    /// += vitesse, puis friction du type (`0.98` par défaut). Les particules
    /// expirées sont retirées à chaque tick (comportement de
    /// `ParticleEngine.tick`).
    pub fn tick(&mut self, dt_ticks: u32) {
        /// Enfant `FALLING_*` relâché par une goutte suspendue à expiration
        /// (`DripHangParticle.preMoveUpdate`).
        fn drip_child_of(kind: ParticleKind) -> Option<ParticleKind> {
            use ParticleKind::*;
            Some(match kind {
                DrippingWater => FallingWater,
                DrippingDripstoneWater => FallingDripstoneWater,
                DrippingDripstoneLava => FallingDripstoneLava,
                DrippingLava => FallingLava,
                DrippingHoney => FallingHoney,
                DrippingObsidianTear => FallingObsidianTear,
                _ => return None,
            })
        }
        /// Particule `LANDING_*` créée par `postMoveUpdate` au contact du sol.
        fn drip_landing_of(kind: ParticleKind) -> Option<ParticleKind> {
            use ParticleKind::*;
            Some(match kind {
                FallingWater | FallingDripstoneWater => Splash,
                FallingLava | FallingDripstoneLava => LandingLava,
                FallingHoney => LandingHoney,
                FallingObsidianTear => LandingObsidianTear,
                _ => return None,
            })
        }
        /// Son local d'atterrissage (`DripstoneFallAndLandParticle` /
        /// `HoneyFallAndLandParticle`).
        fn drip_sound_of(kind: ParticleKind) -> Option<ParticleSoundKind> {
            use ParticleKind::*;
            Some(match kind {
                FallingDripstoneWater => ParticleSoundKind::PointedDripstoneDripWater,
                FallingDripstoneLava => ParticleSoundKind::PointedDripstoneDripLava,
                FallingHoney => ParticleSoundKind::BeehiveDrip,
                _ => return None,
            })
        }
        /// Fluide `type` de `DripParticle` (retrait quand la goutte entre dans
        /// ce fluide) ; `None` pour `Fluids.EMPTY`.
        fn drip_fluid_of(kind: ParticleKind) -> Option<FluidKind> {
            use ParticleKind::*;
            match kind {
                FallingWater | FallingDripstoneWater => Some(FluidKind::Water),
                FallingLava | FallingDripstoneLava | LandingLava => Some(FluidKind::Lava),
                _ => None,
            }
        }
        /// `particle.type != EMPTY && fluidState.getType() == type &&
        /// y < blockY + fluidState.getHeight(...)` (fin de `DripParticle.tick`).
        fn drip_removed_in_fluid(
            kind: ParticleKind,
            pos: Vector3<f32>,
            world: Option<&World>,
        ) -> bool {
            let Some(wanted) = drip_fluid_of(kind) else {
                return false;
            };
            let Some(world) = world else {
                return false;
            };
            let bx = pos.x.floor() as i32;
            let by = pos.y.floor() as i32;
            let bz = pos.z.floor() as i32;
            if by < 0 || by >= crate::world::chunk::CHUNK_SIZE_Y as i32 {
                return false;
            }
            let state = world.get_state_world(bx, by, bz);
            if fluid_of_state_or_waterlogged(state) != Some(wanted) {
                return false;
            }
            pos.y < by as f32 + fluid_own_height_or_waterlogged(state)
        }
        let steps = dt_ticks.min(MAX_TICK_STEP);
        // Monde lié éventuel pour `Particle.move` (`bind_world`). `try_lock`
        // non bloquant : si l'appelant tient déjà le verrou du monde (tests,
        // tick imbriqué), la collision de ce tick est simplement omise.
        let bound = bound_world();
        let world_guard = bound.as_ref().and_then(|arc| arc.try_lock().ok());
        let world: Option<&World> = world_guard.as_deref();
        for _ in 0..steps {
            // `HugeExplosionSeedParticle.tick` : les enfants naissent **avant**
            // l'âge des particules existantes (Vanilla les ajoute à la file du
            // moteur). 6 par tick pendant 8 ticks.
            self.tick_explosion_emitters();
            self.tick_vibrations();
            // Enfants `FALLING_*`/`LANDING_*` et sons locaux produits pendant
            // la boucle (borrow `&mut self.particles` : mis en file puis créés
            // après la boucle, comme les étincelles de feu d'artifice).
            let mut drip_spawns = std::mem::take(&mut self.drip_spawns_scratch);
            drip_spawns.clear();
            let mut drip_sounds = std::mem::take(&mut self.drip_sounds_scratch);
            drip_sounds.clear();
            // RNG visuel du tick (`CampfireSmokeParticle.tick` : dérive
            // horizontale `±nextFloat()/5000`), pris localement le temps de
            // la boucle qui emprunte `self.particles`.
            let mut tick_rng = self.rng;
            for p in &mut self.particles {
                p.age = p.age.saturating_add(1);
                match p.kind {
                    // Gouttes suspendues (`DripHangParticle` : eau, dripstone
                    // eau/lave, miel, larme d'obsidienne). À expiration, elles
                    // relâchent leur enfant `FALLING_*` ; le mouvement est
                    // `gravity` direct puis `postMoveUpdate` ×0.02 et friction.
                    ParticleKind::DrippingWater
                    | ParticleKind::DrippingDripstoneWater
                    | ParticleKind::DrippingDripstoneLava
                    | ParticleKind::DrippingLava
                    | ParticleKind::DrippingHoney
                    | ParticleKind::DrippingObsidianTear => {
                        if matches!(
                            p.kind,
                            ParticleKind::DrippingDripstoneLava | ParticleKind::DrippingLava
                        ) {
                            // `CoolingDripHangParticle.preMoveUpdate` : couleur
                            // recalculée avant le décompte (`lifetime` courant =
                            // max_age - (age - 1)).
                            let life_before = p.max_age - (p.age - 1).max(0);
                            p.color[0] = 1.0;
                            p.color[1] = 16.0 / (40 - life_before + 16) as f32;
                            p.color[2] = 4.0 / (40 - life_before + 8) as f32;
                        }
                        if p.age >= p.max_age {
                            if let Some(child_kind) = drip_child_of(p.kind) {
                                drip_spawns.push((child_kind, p.position, p.velocity));
                            }
                            continue;
                        }
                        if p.gravity != 0.0 && p.gravity.is_finite() {
                            p.velocity.y -= GRAVITY_PER_TICK * p.gravity;
                        }
                        let _ = particle_move(p, world);
                        // `DripHangParticle.postMoveUpdate` : `xd/yd/zd *= 0.02`.
                        p.velocity *= 0.02;
                        p.velocity *= p.friction;
                    }
                    // Particules `Falling*` / `Landing*` (`DripParticle` /
                    // `FallAndLandParticle` / `FallingParticle`) et fleur de
                    // spore tombante (`FallingParticle` : retrait au sol).
                    ParticleKind::FallingWater
                    | ParticleKind::FallingLava
                    | ParticleKind::FallingDripstoneWater
                    | ParticleKind::FallingDripstoneLava
                    | ParticleKind::FallingHoney
                    | ParticleKind::FallingObsidianTear
                    | ParticleKind::LandingLava
                    | ParticleKind::LandingHoney
                    | ParticleKind::LandingObsidianTear
                    | ParticleKind::FallingSporeBlossom => {
                        if p.gravity != 0.0 && p.gravity.is_finite() {
                            p.velocity.y -= GRAVITY_PER_TICK * p.gravity;
                        }
                        let on_ground = particle_move(p, world);
                        let is_falling = matches!(
                            p.kind,
                            ParticleKind::FallingWater
                                | ParticleKind::FallingLava
                                | ParticleKind::FallingDripstoneWater
                                | ParticleKind::FallingDripstoneLava
                                | ParticleKind::FallingHoney
                                | ParticleKind::FallingObsidianTear
                                | ParticleKind::FallingSporeBlossom
                        );
                        let mut removed = false;
                        if on_ground {
                            if let Some(land) = drip_landing_of(p.kind) {
                                drip_spawns.push((
                                    land,
                                    p.position,
                                    Vector3::new(0.0, 0.0, 0.0),
                                ));
                            }
                            if let Some(sound) = drip_sound_of(p.kind) {
                                drip_sounds.push(ParticleLocalSound {
                                    kind: sound,
                                    position: [p.position.x, p.position.y, p.position.z],
                                });
                            }
                            // `FallingParticle.postMoveUpdate` / `FallAndLandParticle`
                            // retirent la particule au contact du sol.
                            removed = is_falling;
                        }
                        if !removed && drip_removed_in_fluid(p.kind, p.position, world) {
                            removed = true;
                        }
                        if removed {
                            p.age = p.max_age;
                        } else {
                            p.velocity *= p.friction;
                        }
                    }
                    // `PortalParticle.tick` : position paramétrique depuis
                    // `xStart/yStart/zStart` + `velocity` ; pas de gravité ni
                    // de friction ; remontée `(1 - f)` en Y.
                    ParticleKind::Portal => {
                        let f = p.age as f32 / p.max_age.max(1) as f32;
                        let f1 = -f + f * f * 2.0;
                        let f2 = 1.0 - f1;
                        p.position = p.start
                            + p.velocity * f2
                            + Vector3::new(0.0, 1.0 - f, 0.0);
                    }
                    // `ReversePortalParticle.tick` : `x += xd * f` par tick.
                    ParticleKind::ReversePortal => {
                        let f = p.age as f32 / p.max_age.max(1) as f32;
                        p.position += p.velocity * f;
                    }
                    // `EnchantmentTableParticle.tick` : position depuis
                    // l'origine, dérive `(1-f)^4 · 1.2` vers le bas.
                    ParticleKind::Enchantment | ParticleKind::Nautilus => {
                        let t = p.age as f32 / p.max_age.max(1) as f32;
                        let f = (1.0 - t).max(0.0);
                        let f1 = t * t * t * t;
                        p.position = p.start + p.velocity * f
                            - Vector3::new(0.0, f1 * 1.2, 0.0);
                    }
                    ParticleKind::CriticalHit
                    | ParticleKind::DamageIndicator
                    | ParticleKind::EnchantedHit => {
                        // `CritParticle.tick` : gravité/friction standard puis
                        // assombrissement `gCol *= 0.96`, `bCol *= 0.9`.
                        if p.gravity != 0.0 && p.gravity.is_finite() {
                            p.velocity.y -= GRAVITY_PER_TICK * p.gravity;
                        }
                        let on_ground = particle_move(p, world);
                        p.velocity *= p.friction;
                        if on_ground {
                            p.velocity.x *= 0.7;
                            p.velocity.z *= 0.7;
                        }
                        p.color[1] *= 0.96;
                        p.color[2] *= 0.9;
                    }
                    ParticleKind::Snowflake => {
                        // `SnowflakeParticle.tick` : `super.tick()` puis
                        // traînée supplémentaire `(0.95, 0.9, 0.95)`.
                        if p.gravity != 0.0 && p.gravity.is_finite() {
                            p.velocity.y -= GRAVITY_PER_TICK * p.gravity;
                        }
                        let on_ground = particle_move(p, world);
                        p.velocity *= p.friction;
                        if on_ground {
                            p.velocity.x *= 0.7;
                            p.velocity.z *= 0.7;
                        }
                        p.velocity.x *= 0.95;
                        p.velocity.y *= 0.9;
                        p.velocity.z *= 0.95;
                    }
                    // `BubbleColumnUpParticle.tick` : `super.tick()` puis
                    // retrait si le bloc courant n'est plus de l'eau
                    // (`FluidTags.WATER`, bloc waterloggé compris).
                    ParticleKind::BubbleColumnUp => {
                        if p.gravity != 0.0 && p.gravity.is_finite() {
                            p.velocity.y -= GRAVITY_PER_TICK * p.gravity;
                        }
                        let on_ground = particle_move(p, world);
                        p.velocity *= p.friction;
                        if on_ground {
                            p.velocity.x *= 0.7;
                            p.velocity.z *= 0.7;
                        }
                        let in_water = match world {
                            Some(w) => {
                                let bx = p.position.x.floor() as i32;
                                let by = p.position.y.floor() as i32;
                                let bz = p.position.z.floor() as i32;
                                by >= 0
                                    && by < crate::world::chunk::CHUNK_SIZE_Y as i32
                                    && fluid_of_state_or_waterlogged(
                                        w.get_state_world(bx, by, bz),
                                    ) == Some(FluidKind::Water)
                            }
                            None => true,
                        };
                        if !in_water {
                            p.age = p.max_age;
                        }
                    }
                    // `WaterCurrentDownParticle.tick` : spirale paramétrique
                    // `xd/zd += 0.6·(cos/sin(angle))`, `*= 0.07`, déplacement
                    // sans collision (`hasPhysics = false`), retrait hors eau
                    // ou au sol, puis `angle += 0.08`.
                    ParticleKind::CurrentDown => {
                        let angle = (p.age - 1).max(0) as f32 * 0.08;
                        p.velocity.x += 0.6 * angle.cos();
                        p.velocity.z += 0.6 * angle.sin();
                        p.velocity.x *= 0.07;
                        p.velocity.z *= 0.07;
                        let on_ground = particle_move(p, world);
                        let in_water = match world {
                            Some(w) => {
                                let bx = p.position.x.floor() as i32;
                                let by = p.position.y.floor() as i32;
                                let bz = p.position.z.floor() as i32;
                                by >= 0
                                    && by < crate::world::chunk::CHUNK_SIZE_Y as i32
                                    && fluid_of_state_or_waterlogged(
                                        w.get_state_world(bx, by, bz),
                                    ) == Some(FluidKind::Water)
                            }
                            None => true,
                        };
                        if !in_water || on_ground {
                            p.age = p.max_age;
                        }
                    }
                    // `CherryParticle.tick` : dérive latérale
                    // `cos/sin(particleRandom·60°)·2·f^1.25·0.0025`, gravité
                    // directe `gravity` (7.5e-4), rotation `roll`/`spin`, puis
                    // retrait au sol ou dès que `xd/zd` est bloqué (âge > 1).
                    ParticleKind::CherryLeaves => {
                        let f = p.age.max(0) as f32;
                        let f1 = (f / 300.0).min(1.0);
                        let angle = (p.particle_random * 60.0f32).to_radians();
                        let k = 2.0 * f1.powf(1.25);
                        p.velocity.x += angle.cos() * k * 0.0025;
                        p.velocity.z += angle.sin() * k * 0.0025;
                        p.velocity.y -= p.gravity;
                        p.spin += p.spin_accel / 20.0;
                        p.roll += p.spin / 20.0;
                        let on_ground = particle_move(p, world);
                        let removed =
                            on_ground || (p.age > 1 && (p.velocity.x == 0.0 || p.velocity.z == 0.0));
                        if removed {
                            p.age = p.max_age;
                        } else {
                            p.velocity *= p.friction;
                        }
                    }
                    // `BubblePopParticle.tick` : `yd -= 0.008` direct, `move`,
                    // puis `setSpriteFromAge` (aucune friction).
                    ParticleKind::BubblePop => {
                        p.velocity.y -= 0.008;
                        let _ = particle_move(p, world);
                    }
                    // `SquidInkParticle.tick` : `super.tick()` (déplacement
                    // sans collision car `hasPhysics = false`, friction 0,92)
                    // puis gravité `yd -= 0.0074` si le bloc courant est de
                    // l'air, et alpha `1 − (age − lifetime/2) / lifetime`
                    // après la moitié de vie.
                    ParticleKind::SquidInk | ParticleKind::GlowSquidInk => {
                        p.position += p.velocity;
                        p.velocity *= p.friction;
                        if p.age > p.max_age / 2 {
                            let t = (p.age - p.max_age / 2) as f32
                                / p.max_age.max(1) as f32;
                            p.color[3] = (1.0 - t).max(0.0);
                        }
                        let in_air = match world {
                            Some(w) => {
                                let bx = p.position.x.floor() as i32;
                                let by = p.position.y.floor() as i32;
                                let bz = p.position.z.floor() as i32;
                                by >= 0
                                    && by < crate::world::chunk::CHUNK_SIZE_Y as i32
                                    && crate::world::block::is_air_state(
                                        w.get_state_world(bx, by, bz),
                                    )
                            }
                            None => true,
                        };
                        if in_air {
                            p.velocity.y -= 0.0074;
                        }
                    }
                    // `CampfireSmokeParticle.tick` (cosy et signal) : dérive
                    // horizontale `xd/zd += nextFloat()/5000 × ±1` (un
                    // `nextBoolean` par axe, ordre Java), gravité **directe**
                    // `yd -= 3e-6` (pas ×0,04) puis `move` sans friction.
                    ParticleKind::CampfireSmoke | ParticleKind::CampfireSignalSmoke => {
                        let mut next_f = |rng: &mut u32| {
                            (next_u32_state(rng) >> 8) as f32 / 16_777_216.0
                        };
                        let drift_x = next_f(&mut tick_rng) / 5000.0
                            * if next_u32_state(&mut tick_rng) & 1 == 0 {
                                1.0
                            } else {
                                -1.0
                            };
                        let drift_z = next_f(&mut tick_rng) / 5000.0
                            * if next_u32_state(&mut tick_rng) & 1 == 0 {
                                1.0
                            } else {
                                -1.0
                            };
                        p.velocity.x += drift_x;
                        p.velocity.z += drift_z;
                        p.velocity.y -= p.gravity;
                        let _ = particle_move(p, world);
                    }
                    _ => {
                        if p.gravity != 0.0 && p.gravity.is_finite() {
                            p.velocity.y -= GRAVITY_PER_TICK * p.gravity;
                        }
                        let on_ground = particle_move(p, world);
                        p.velocity *= p.friction;
                        if on_ground {
                            p.velocity.x *= 0.7;
                            p.velocity.z *= 0.7;
                        }
                    }
                }
                // `SpellParticle.tick` : `setAlpha(Mth.lerp(0.05F, alpha, 1.0F))`
                // (hors joueur en visée à moins de 3 blocs, non modélisé côté
                // serveur/rendu hors portée : documenté dans l'en-tête).
                if matches!(
                    p.kind,
                    ParticleKind::EntityEffect
                        | ParticleKind::AmbientEntityEffect
                        | ParticleKind::InstantEffect
                        | ParticleKind::Witch
                ) {
                    p.color[3] += (1.0 - p.color[3]) * 0.05;
                }
                // `SimpleAnimatedParticle.tick` : alpha et `FadeColors` après
                // la moitié de la vie.
                if let ParticleKind::Firework { fade, .. } = p.kind {
                    if p.age > p.max_age / 2 {
                        let t = (p.age - p.max_age / 2) as f32 / p.max_age as f32;
                        p.color[3] = (1.0 - t).max(0.0);
                        if let Some(fade) = fade {
                            let target = [
                                ((fade >> 16) & 255) as f32 / 255.0,
                                ((fade >> 8) & 255) as f32 / 255.0,
                                (fade & 255) as f32 / 255.0,
                            ];
                            for c in 0..3 {
                                p.color[c] += (target[c] - p.color[c]) * 0.2;
                            }
                        }
                    }
                } else if p.kind == ParticleKind::FireworkFlash {
                    // `OverlayParticle.render` : alpha `0.6 − (age−1)·0.125`,
                    // `getQuadSize = 7.1·sin((age−1)·π/4)`.
                    let t = (p.age as f32 - 1.0) * 0.25 * std::f32::consts::PI;
                    p.size = (7.1 * t.sin()).abs() * 2.0;
                    p.color[3] = (0.6 - (p.age as f32 - 1.0) * 0.125).max(0.0);
                }
            }
            self.rng = tick_rng;
            for (kind, pos, velocity) in drip_spawns.drain(..) {
                self.spawn_with_velocity(kind, pos, velocity);
            }
            if !drip_sounds.is_empty() {
                self.pending_sounds.extend(drip_sounds.drain(..));
            }
            self.drip_spawns_scratch = drip_spawns;
            self.drip_sounds_scratch = drip_sounds;
            // `SparkParticle.tick` : une étincelle de traînée tous les 2 ticks
            // tant que `age < lifetime / 2`, à la même couleur, âge forcé à
            // `lifetime / 2`. Seuls les parents déjà présents au début du tick
            // engendrent (pas de cascade dans le même tick), comme la copie
            // intermédiaire Vanilla ; on n'alloue pas de `Vec` intermédiaire.
            let parents = self.particles.len();
            for idx in 0..parents {
                let child = match &self.particles[idx] {
                    p @ Particle {
                        kind: ParticleKind::Firework { trail: true, .. },
                        ..
                    } if p.age < p.max_age / 2 && (p.age + p.max_age) % 2 == 0 => {
                        let mut child = p.clone();
                        child.age = child.max_age / 2;
                        child.velocity = Vector3::new(0.0, 0.0, 0.0);
                        Some(child)
                    }
                    _ => None,
                };
                if let Some(child) = child {
                    if self.particles.len() >= MAX_PARTICLES {
                        break;
                    }
                    self.particles.push(child);
                }
            }
            self.retain_alive();
        }
    }

    /// Retire les particules expirées ou corrompues (position/taille non
    /// finies, âge négatif ou nul). Utilisé par `tick` après chaque pas.
    pub fn retain_alive(&mut self) {
        self.particles.retain(|p| {
            p.age >= 0
                && p.age < p.max_age
                && p.size.is_finite()
                && p.position.x.is_finite()
                && p.position.y.is_finite()
                && p.position.z.is_finite()
                && p.velocity.x.is_finite()
                && p.velocity.y.is_finite()
                && p.velocity.z.is_finite()
        });
    }

    /// Filtre libre (même sémantique que `Vec::retain`).
    pub fn retain<F>(&mut self, f: F)
    where
        F: FnMut(&Particle) -> bool,
    {
        self.particles.retain(f);
    }

    /// Culling spatial : ne garde que les particules dans la sphère
    /// `center`/`radius`. Un rayon non fini est ignoré (on ne cule pas).
    pub fn cull(&mut self, center: Vector3<f32>, radius: f32) {
        if !radius.is_finite() {
            return;
        }
        let r2 = radius.max(0.0) * radius.max(0.0);
        self.particles.retain(|p| {
            let d = p.position - center;
            d.x * d.x + d.y * d.y + d.z * d.z <= r2
        });
    }

    pub fn len(&self) -> usize {
        self.particles.len()
    }

    pub fn is_empty(&self) -> bool {
        self.particles.is_empty()
    }

    /// Itère sur les particules vivantes dans l'ordre d'apparition
    /// (déterministe).
    pub fn iter(&self) -> impl Iterator<Item = &Particle> {
        self.particles.iter()
    }

    /// Itère mutablement sur les particules (effets ad hoc : attraction,
    /// collision approximative…).
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut Particle> {
        self.particles.iter_mut()
    }

    /// Aplatit l'état courant pour le futur pass GPU.
    ///
    /// L'ordre est celui de `particles` (déterministe). `age01` est borné et
    /// `size`/`color.a` intègrent déjà `getQuadSize` et le fondu de
    /// `CampfireSmokeParticle` : un consommateur GPU n'a plus qu'à dessiner
    /// le quad. Les types `NoRender` (`ExplosionEmitter`) sont omis.
    pub fn render_data(&self) -> Vec<ParticleRenderData> {
        let mut out = Vec::with_capacity(self.particles.len() + self.vibrations.len());
        self.render_data_into(&mut out);
        out
    }

    /// Variante de [`Self::render_data`] qui réutilise `out` (vidé puis
    /// rempli) : le pass GPU conserve son tampon d'instances d'une frame à
    /// l'autre et n'alloue plus un `Vec` par frame.
    pub fn render_data_into(&self, out: &mut Vec<ParticleRenderData>) {
        out.clear();
        let needed = self.particles.len() + self.vibrations.len();
        if out.capacity() < needed {
            out.reserve(needed - out.len());
        }
        for p in &self.particles {
            if p.kind == ParticleKind::ExplosionEmitter {
                continue;
            }
            // `SparkParticle.render` : un `Flicker` n'est visible que
            // pendant le premier tiers, puis une frame sur deux.
            if let ParticleKind::Firework { flicker: true, .. } = p.kind {
                if !(p.age < p.max_age / 3 || (p.age + p.max_age) / 3 % 2 == 0) {
                    continue;
                }
            }
            let denom = p.max_age.max(1) as f32;
            let age01 = (p.age.max(0) as f32 / denom).clamp(0.0, 1.0);
            let spec = kind_spec(p.kind);
            let mut color = [p.color[0], p.color[1], p.color[2], render_alpha(p)];
            // `DustColorTransitionParticle.render` : `lerpColors(partial)` avec
            // `f = (age + partial) / (lifetime + 1)`.
            if let ParticleKind::DustColorTransition { from, to } = p.kind {
                let t = (p.age.max(0) as f32 / (p.max_age + 1) as f32).clamp(0.0, 1.0);
                let channel = |shift: u32| {
                    let a = ((from >> shift) & 255) as f32 / 255.0;
                    let b = ((to >> shift) & 255) as f32 / 255.0;
                    a + (b - a) * t
                };
                color[0] = channel(16);
                color[1] = channel(8);
                color[2] = channel(0);
            }
            out.push(ParticleRenderData {
                kind: p.kind,
                position: p.position,
                size: (p.size * spec.curve.scale(age01)).max(0.0),
                color,
                age01,
                sprite: p.sprite,
                roll: p.roll,
            });
        }
        // `VibrationSignalParticle` : rendue comme une particule ordinaire, à
        // sa position de trajet courante.
        for signal in &self.vibrations {
            let denom = signal.max_age.max(1) as f32;
            out.push(ParticleRenderData {
                kind: ParticleKind::Vibration,
                position: signal.position,
                size: 0.6,
                color: signal.color,
                age01: (signal.age.max(0) as f32 / denom).clamp(0.0, 1.0),
                sprite: 0,
                roll: 0.0,
            });
        }
    }
}

/// `Direction.values()` (ordinal Vanilla : DOWN, UP, NORTH, SOUTH, WEST, EAST).
const EGG_FACE_DIRS: [(i32, i32, i32); 6] = [
    (0, -1, 0),
    (0, 1, 0),
    (0, 0, -1),
    (0, 0, 1),
    (-1, 0, 0),
    (1, 0, 0),
];

/// `ParticleUtils.spawnParticleOnFace` : position d'une particule sur la face
/// `dir` du bloc `pos` (`centre + pas × offset` sur l'axe, jitter ±0.5 sur les
/// axes orthogonaux), `random.nextDouble(-0.5, 0.5)` pour les axes libres.
fn particle_on_face_pos(
    ps: &mut ParticleSystem,
    pos: (i32, i32, i32),
    dir: (i32, i32, i32),
    offset: f32,
) -> Vector3<f32> {
    let center = Vector3::new(pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5);
    let jitter = |ps: &mut ParticleSystem| ps.next_f32_range(-0.5, 0.5);
    Vector3::new(
        center.x + if dir.0 == 0 { jitter(ps) } else { dir.0 as f32 * offset },
        center.y + if dir.1 == 0 { jitter(ps) } else { dir.1 as f32 * offset },
        center.z + if dir.2 == 0 { jitter(ps) } else { dir.2 as f32 * offset },
    )
}

/// Alpha de rendu d'une particule.
///
/// La plupart des types gardent l'alpha de leur couleur ; seul
/// `CampfireSmokeParticle` réduit `alpha` de `0.015` par tick à partir de
/// `lifetime - 60` (1.20.1).
fn render_alpha(p: &Particle) -> f32 {
    let base = p.color[3].clamp(0.0, 1.0);
    if matches!(
        p.kind,
        ParticleKind::CampfireSmoke | ParticleKind::CampfireSignalSmoke
    ) {
        let fade_start = p.max_age - 60;
        // Vanilla incrémente `age` avant le test `age >= lifetime - 60`, puis
        // retire 0.015 par tick tant que `alpha > 0.01`.
        let steps = (p.age - fade_start + 1).max(0) as f32;
        (base - steps * 0.015).clamp(0.0, 1.0)
    } else {
        base
    }
}

/// Couleur RGBA linéaire d'un RGB packed `0xRRGGBB`.
fn rgb_to_rgba(rgb: u32) -> [f32; 4] {
    [
        ((rgb >> 16) & 255) as f32 / 255.0,
        ((rgb >> 8) & 255) as f32 / 255.0,
        (rgb & 255) as f32 / 255.0,
        1.0,
    ]
}

/// `FallingDustParticle.Provider` : couleur `BlockColors.getColor(state)` sauf
/// pour les `FallingBlock` où `getDustColor` l'emporte.
///
/// · `SandBlock` : sable `14406560` (`0xDBD3A0`), sable rouge `11098145`
///   (`0xA95821`) ;
/// · `GravelBlock` : `-8356741` (`0x807C7B`) ;
/// · `AnvilBlock` / `ConcretePowderBlock` : `MapColor.col` du bloc
///   (`MAP_COLOR_RGB` via `world::map::map_color_of_state`) ;
/// · `FallingBlock` par défaut (œuf de dragon) : `-16777216` (`0x000000`) ;
/// · `BrushableBlock` (sable/gravier suspects) : `BlockColors` par défaut,
///   soit `-1` (`0xFFFFFF`).
pub fn falling_dust_color(block_id: u16) -> u32 {
    if let Some(table) = FALLING_DUST_COLOR_TABLE.get() {
        if let Some(&color) = table.get(block_id as usize) {
            return color;
        }
    }
    let count = crate::minecraft_data::block_count();
    if count == 0 {
        return falling_dust_color_direct(block_id);
    }
    let table = FALLING_DUST_COLOR_TABLE.get_or_init(|| {
        (0..count)
            .map(|b| falling_dust_color_direct(b as u16))
            .collect::<Box<[u32]>>()
    });
    table
        .get(block_id as usize)
        .copied()
        .unwrap_or_else(|| falling_dust_color_direct(block_id))
}

/// Table dense `bloc → couleur de poussière tombante` : `spawn_falling_dust`
/// et `tick` appellent `falling_dust_color` pour chaque particule ; le nom de
/// bloc + le `MapColor` par défaut étaient recalculés à chaque appel.
static FALLING_DUST_COLOR_TABLE: std::sync::OnceLock<Box<[u32]>> = std::sync::OnceLock::new();

fn falling_dust_color_direct(block_id: u16) -> u32 {
    let name = crate::minecraft_data::block_name(block_id);
    match name {
        "sand" => 14_406_560,
        "red_sand" => 11_098_145,
        "gravel" => 0x807C7B,
        "dragon_egg" => 0,
        n if n.ends_with("_concrete_powder") || n == "anvil" || n.ends_with("_anvil") => {
            let state = crate::world::block::default_state(block_id);
            let id = crate::world::map::map_color_of_state(state) as usize;
            crate::world::map::MAP_COLOR_RGB.get(id).copied().unwrap_or(0xFFFFFF)
        }
        _ => 0xFFFFFF,
    }
}

/// Couleur de base d'une particule de casse (`TerrainParticle`) : gris neutre
/// `0,6` (Vanilla `rCol = gCol = bCol = 0.6F`, puis `BlockColors` × 0,6 sauf
/// `grass_block`). La teinte de biome réelle est appliquée par
/// [`ParticleSystem::spawn_block_break_tinted`] (couleur `0,6 × tint`), car
/// ce calcul pur n'a pas accès au monde ; un `/particle block` ou un paquet
/// sans position de biome garde donc le gris neutre Vanilla. Le résultat ne
/// dépend que du bloc, jamais du RNG ni de l'ordre des appels.
pub fn block_break_color(block_id: u16) -> [f32; 4] {
    if let Some(table) = BLOCK_BREAK_COLOR_TABLE.get() {
        if let Some(&color) = table.get(block_id as usize) {
            return color;
        }
    }
    let count = crate::minecraft_data::block_count();
    if count == 0 {
        return block_break_color_direct(block_id);
    }
    let table = BLOCK_BREAK_COLOR_TABLE.get_or_init(|| {
        (0..count)
            .map(|b| block_break_color_direct(b as u16))
            .collect::<Box<[[f32; 4]]>>()
    });
    table
        .get(block_id as usize)
        .copied()
        .unwrap_or_else(|| block_break_color_direct(block_id))
}

/// Table dense `bloc → couleur de casse` : chaque particule `BlockBreak` /
/// `BlockDust` (casse de bloc, explosion, `/particle block`) appelait
/// `block_break_color` avec une recherche de nom et jusqu'à ~50 tests
/// `contains` de mot-clé. La table est construite une fois depuis
/// [`block_break_color_direct`] (équivalence exhaustive testée).
static BLOCK_BREAK_COLOR_TABLE: std::sync::OnceLock<Box<[[f32; 4]]>> =
    std::sync::OnceLock::new();

fn block_break_color_direct(_block_id: u16) -> [f32; 4] {
    // `TerrainParticle` : `rCol = gCol = bCol = 0.6F`, puis multipliés par
    // `BlockColors.getColor` (blanc pour la majorité des blocs).
    [0.6, 0.6, 0.6, 1.0]
}

/// Xorshift32 pur, partagé par `ParticleSystem::next_u32` et par les émetteurs
/// qui doivent tirer plusieurs nombres sans emprunter `&mut self` (émetteur
/// d'explosion pendant l'itération des particules).
fn next_u32_state(state: &mut u32) -> u32 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *state = if x == 0 { 0x9E37_79B9 } else { x };
    *state
}

/// Conversion teinte `[0, 6)` → RGB `[0, 1]` (roue chromatique).
fn hue_to_rgb(h: f32) -> (f32, f32, f32) {    let x = 1.0 - (h.rem_euclid(2.0) - 1.0).abs();
    match h as i32 {
        0 => (1.0, x, 0.0),
        1 => (x, 1.0, 0.0),
        2 => (0.0, 1.0, x),
        3 => (0.0, x, 1.0),
        4 => (x, 0.0, 1.0),
        _ => (1.0, 0.0, x),
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Pass GPU : atlas `textures/particle/*` + quads instanciés billboard
// ─────────────────────────────────────────────────────────────────────────────

/// Taille d'une cellule de l'atlas de particules (les PNG sources font 8×8,
/// 16×16 ou 32×32 ; redimensionnement « nearest » comme Vanilla).
pub const PARTICLE_ATLAS_CELL: u32 = 16;
/// Colonnes de l'atlas (195 PNG → 13 lignes de 16).
pub const PARTICLE_ATLAS_COLUMNS: u32 = 16;

/// Nom de texture Vanilla (`textures/particle/<nom>.png`) de la première
/// frame d'un type de particule. Utilisé pour les tests et comme repli.
pub fn kind_texture_name(kind: ParticleKind) -> &'static str {
    kind_texture_frames(kind)[0]
}

/// Frames d'animation d'un type, dans l'ordre de `assets/minecraft/particles/
/// <type>.json` (1.20.1).
///
/// Les types qui utilisent `pickSprite` (Portal, Splash, CampfireSmoke,
/// Enchantment) n'ont qu'une frame ici : le choix Vanilla est aléatoire par
/// particule, que `ParticleRenderData` ne transporte pas.
fn kind_texture_frames(kind: ParticleKind) -> &'static [&'static str] {
    use ParticleKind::*;
    match kind {
        // `TerrainParticle` échantillonne `TextureAtlas.LOCATION_BLOCKS` ;
        // sans atlas de blocs ici, on garde un sprite neutre (écart documenté).
        BlockBreak { .. } | BlockDust { .. } => &["generic_0"],
        // `dust.json`, `dust_color_transition.json`, `falling_dust.json` :
        // tous `generic_7 → generic_0` (`setSpriteFromAge`).
        FallingDust { .. } | DustColorTransition { .. } => &[
            "generic_7",
            "generic_6",
            "generic_5",
            "generic_4",
            "generic_3",
            "generic_2",
            "generic_1",
            "generic_0",
        ],
        CriticalHit => &["critical_hit"],
        Explosion => &[
            "explosion_0",
            "explosion_1",
            "explosion_2",
            "explosion_3",
            "explosion_4",
            "explosion_5",
            "explosion_6",
            "explosion_7",
            "explosion_8",
            "explosion_9",
            "explosion_10",
            "explosion_11",
            "explosion_12",
            "explosion_13",
            "explosion_14",
            "explosion_15",
        ],
        // `HugeExplosionSeedParticle` est NoRender ; le sprite n'est jamais tiré.
        ExplosionEmitter => &["explosion_0"],
        // `splash.json` : splash_0..splash_3 (`pickSprite` à la naissance).
        Splash => &["splash_0", "splash_1", "splash_2", "splash_3"],
        Bubble => &["bubble"],
        // `squid_ink.json` / `glow_squid_ink.json` : generic_7 → generic_0.
        SquidInk => &[
            "generic_7",
            "generic_6",
            "generic_5",
            "generic_4",
            "generic_3",
            "generic_2",
            "generic_1",
            "generic_0",
        ],
        // `fishing.json` : splash_0..splash_3 (`setSpriteFromAge`).
        Fishing => &["splash_0", "splash_1", "splash_2", "splash_3"],
        // `spit.json` : generic_7 → generic_0.
        Spit => &[
            "generic_7", "generic_6", "generic_5", "generic_4", "generic_3", "generic_2",
            "generic_1", "generic_0",
        ],
        // `end_rod.json` : glitter_7 → glitter_0.
        EndRod => &[
            "glitter_7", "glitter_6", "glitter_5", "glitter_4", "glitter_3", "glitter_2",
            "glitter_1", "glitter_0",
        ],
        // `smoke.json` / `large_smoke.json` : generic_7 → generic_0.
        Smoke | LargeSmoke => &[
            "generic_7",
            "generic_6",
            "generic_5",
            "generic_4",
            "generic_3",
            "generic_2",
            "generic_1",
            "generic_0",
        ],
        Flame => &["flame"],
        Lava => &["lava"],
        // `portal.json` : generic_0..generic_7, tiré au hasard par particule.
        Portal => &[
            "generic_0", "generic_1", "generic_2", "generic_3", "generic_4", "generic_5",
            "generic_6", "generic_7",
        ],
        // `sneeze.json` : generic_7 → generic_0 (`setSpriteFromAge`).
        Sneeze => &[
            "generic_7",
            "generic_6",
            "generic_5",
            "generic_4",
            "generic_3",
            "generic_2",
            "generic_1",
            "generic_0",
        ],
        // `cloud.json` : generic_7 → generic_0 (`setSpriteFromAge`).
        Cloud => &[
            "generic_7",
            "generic_6",
            "generic_5",
            "generic_4",
            "generic_3",
            "generic_2",
            "generic_1",
            "generic_0",
        ],
        Note => &["note"],
        Heart => &["heart"],
        // `happy_villager.json` : glint.png.
        HappyVillager => &["glint"],
        // `composter.json` : glint.png.
        Composter => &["glint"],
        AngryVillager => &["angry"],
        // `enchant.json` : sga_a..sga_z, tiré au hasard par particule.
        Enchantment => &[
            "sga_a", "sga_b", "sga_c", "sga_d", "sga_e", "sga_f", "sga_g", "sga_h",
            "sga_i", "sga_j", "sga_k", "sga_l", "sga_m", "sga_n", "sga_o", "sga_p",
            "sga_q", "sga_r", "sga_s", "sga_t", "sga_u", "sga_v", "sga_w", "sga_x",
            "sga_y", "sga_z",
        ],
        // `DrippingWater`/`DrippingHoney`/`DrippingObsidianTear` =
        // `DripHangParticle` (suspendu) → drip_hang.
        DrippingWater
        | DrippingDripstoneWater
        | DrippingDripstoneLava
        | DrippingLava
        | DrippingHoney
        | DrippingObsidianTear => &["drip_hang"],
        // `Falling*` / `FallingSporeBlossom` / `SPORE_BLOSSOM_AIR` : drip_fall.
        FallingWater
        | FallingLava
        | FallingDripstoneWater
        | FallingDripstoneLava
        | FallingHoney
        | FallingObsidianTear
        | FallingSporeBlossom
        | SporeBlossomAir => &["drip_fall"],
        // `LANDING_LAVA` / `LANDING_HONEY` / `LANDING_OBSIDIAN_TEAR` : drip_land.
        LandingLava | LandingHoney | LandingObsidianTear => &["drip_land"],
        // `reverse_portal.json` / `mycelium.json` : generic_0..7 (pickSprite).
        ReversePortal | Mycelium => &[
            "generic_0", "generic_1", "generic_2", "generic_3", "generic_4", "generic_5",
            "generic_6", "generic_7",
        ],
        // `bubble_column_up.json` / `current_down.json` : sprite bubble.
        BubbleColumnUp | CurrentDown => &["bubble"],
        // `cherry_leaves.json` : 12 frames cherry_0..cherry_11.
        CherryLeaves => &[
            "cherry_0", "cherry_1", "cherry_2", "cherry_3", "cherry_4", "cherry_5",
            "cherry_6", "cherry_7", "cherry_8", "cherry_9", "cherry_10", "cherry_11",
        ],
        Rain => &["splash_0"],
        // `snowflake.json` : generic_7 → generic_0.
        Snowflake => &[
            "generic_7",
            "generic_6",
            "generic_5",
            "generic_4",
            "generic_3",
            "generic_2",
            "generic_1",
            "generic_0",
        ],
        Ash => &["generic_0"],
        // `white_ash.json` / `crimson_spore.json` / `warped_spore.json` /
        // `underwater.json` / `dolphin.json` : generic_0.
        WhiteAsh | CrimsonSpore | WarpedSpore | Underwater | Dolphin => &["generic_0"],
        // `poof.json` : generic_7 → generic_0.
        Poof => &[
            "generic_7", "generic_6", "generic_5", "generic_4", "generic_3",
            "generic_2", "generic_1", "generic_0",
        ],
        EnchantedHit => &["enchanted_hit"],
        Nautilus => &["nautilus"],
        // `instant_effect.json` : spell_7 → spell_0.
        InstantEffect => &[
            "spell_7", "spell_6", "spell_5", "spell_4", "spell_3", "spell_2",
            "spell_1", "spell_0",
        ],
        // `bubble_pop.json` : bubble_pop_0..4.
        BubblePop => &[
            "bubble_pop_0", "bubble_pop_1", "bubble_pop_2", "bubble_pop_3",
            "bubble_pop_4",
        ],
        // `falling_nectar.json` : drip_fall.
        FallingNectar => &["drip_fall"],
        // `glow_squid_ink.json` : generic_7 → generic_0.
        GlowSquidInk => &[
            "generic_7", "generic_6", "generic_5", "generic_4", "generic_3",
            "generic_2", "generic_1", "generic_0",
        ],
        // `scrape.json` : glow.
        Scrape => &["glow"],
        Soul => &[
            "soul_0", "soul_1", "soul_2", "soul_3", "soul_4", "soul_5", "soul_6", "soul_7",
            "soul_8", "soul_9", "soul_10",
        ],
        Glow | WaxOn | WaxOff | ElectricSpark => &["glow"],
        // `campfire_cosy_smoke.json` : big_smoke_0..11 (`pickSprite`).
        CampfireSmoke => &[
            "big_smoke_0",
            "big_smoke_1",
            "big_smoke_2",
            "big_smoke_3",
            "big_smoke_4",
            "big_smoke_5",
            "big_smoke_6",
            "big_smoke_7",
            "big_smoke_8",
            "big_smoke_9",
            "big_smoke_10",
            "big_smoke_11",
        ],
        SculkSoul => &[
            "sculk_soul_0",
            "sculk_soul_1",
            "sculk_soul_2",
            "sculk_soul_3",
            "sculk_soul_4",
            "sculk_soul_5",
            "sculk_soul_6",
            "sculk_soul_7",
            "sculk_soul_8",
            "sculk_soul_9",
            "sculk_soul_10",
        ],
        // `vibration.json` : un seul sprite `vibration`.
        Vibration => &["vibration"],
        // `shriek.json` : un seul sprite `shriek`.
        Shriek => &["shriek"],
        // `sculk_charge.json` : sculk_charge_0..6.
        SculkCharge { .. } => &[
            "sculk_charge_0",
            "sculk_charge_1",
            "sculk_charge_2",
            "sculk_charge_3",
            "sculk_charge_4",
            "sculk_charge_5",
            "sculk_charge_6",
        ],
        // `sculk_charge_pop.json` : sculk_charge_pop_0..3.
        SculkChargePop => &[
            "sculk_charge_pop_0",
            "sculk_charge_pop_1",
            "sculk_charge_pop_2",
            "sculk_charge_pop_3",
        ],
        // `sonic_boom.json` : sonic_boom_0..15.
        SonicBoom => &[
            "sonic_boom_0",
            "sonic_boom_1",
            "sonic_boom_2",
            "sonic_boom_3",
            "sonic_boom_4",
            "sonic_boom_5",
            "sonic_boom_6",
            "sonic_boom_7",
            "sonic_boom_8",
            "sonic_boom_9",
            "sonic_boom_10",
            "sonic_boom_11",
            "sonic_boom_12",
            "sonic_boom_13",
            "sonic_boom_14",
            "sonic_boom_15",
        ],
        // `egg_crack.json` : glint.
        EggCrack => &["glint"],
        // `totem_of_undying.json` : glitter_7 → glitter_0.
        Totem => &[
            "glitter_7",
            "glitter_6",
            "glitter_5",
            "glitter_4",
            "glitter_3",
            "glitter_2",
            "glitter_1",
            "glitter_0",
        ],
        // `dragon_breath.json` : generic_5..generic_7.
        DragonBreath => &["generic_5", "generic_6", "generic_7"],
        // `entity_effect.json` / `ambient_entity_effect.json` :
        // `effect_7` → `effect_0` (SpellParticle, 8 frames par âge).
        EntityEffect | AmbientEntityEffect => &[
            "effect_7",
            "effect_6",
            "effect_5",
            "effect_4",
            "effect_3",
            "effect_2",
            "effect_1",
            "effect_0",
        ],
        // `witch.json` : `spell_7` → `spell_0` (`SpellParticle`).
        Witch => &[
            "spell_7",
            "spell_6",
            "spell_5",
            "spell_4",
            "spell_3",
            "spell_2",
            "spell_1",
            "spell_0",
        ],
        DamageIndicator => &["damage"],
        // `ParticleTypes.EXPLOSION` (`HugeExplosionParticle`) : même atlas que
        // `EXPLODE`, 16 frames explosion_0..explosion_15.
        HugeExplosion => &[
            "explosion_0",
            "explosion_1",
            "explosion_2",
            "explosion_3",
            "explosion_4",
            "explosion_5",
            "explosion_6",
            "explosion_7",
            "explosion_8",
            "explosion_9",
            "explosion_10",
            "explosion_11",
            "explosion_12",
            "explosion_13",
            "explosion_14",
            "explosion_15",
        ],
        // `soul_fire_flame.json` : sprite `soul_fire_flame`.
        SoulFlame => &["soul_fire_flame"],
        // `small_flame.json` : même sprite `flame`, moitié de taille.
        SmallFlame => &["flame"],
        // `campfire_signal_smoke.json` : big_smoke_0..11 (`pickSprite`).
        CampfireSignalSmoke => &[
            "big_smoke_0",
            "big_smoke_1",
            "big_smoke_2",
            "big_smoke_3",
            "big_smoke_4",
            "big_smoke_5",
            "big_smoke_6",
            "big_smoke_7",
            "big_smoke_8",
            "big_smoke_9",
            "big_smoke_10",
            "big_smoke_11",
        ],
        // `sweep_attack.json` : 8 frames `sweep_0..sweep_7`.
        SweepAttack => &[
            "sweep_0", "sweep_1", "sweep_2", "sweep_3", "sweep_4", "sweep_5", "sweep_6",
            "sweep_7",
        ],
        // `dust.json` : generic_7 → generic_0 (même atlas que `smoke`).
        Dust { .. } => &[
            "generic_7",
            "generic_6",
            "generic_5",
            "generic_4",
            "generic_3",
            "generic_2",
            "generic_1",
            "generic_0",
        ],
        // `ParticleTypes.ITEM` : la texture est l'icône de l'item dans
        // l'atlas dynamique ; ce sprite n'est qu'un repli/test (aucun
        // `particles/item.json` dans les assets).
        Item { .. } => &["generic_0"],
        // `firework.json` : spark_7 → spark_0 (`setSpriteFromAge`).
        Firework { .. } => &[
            "spark_7", "spark_6", "spark_5", "spark_4", "spark_3", "spark_2", "spark_1",
            "spark_0",
        ],
        // `flash.json` : unique sprite `flash`.
        FireworkFlash => &["flash"],
    }
}

/// Cellule 4×4 d'une icône d'item (`BreakingItemParticle.getU0/getU1`) :
/// `uo/4..(uo+1)/4` de la sous-région d'atlas.
fn item_uv_subrect(
    uv_min: [f32; 2],
    uv_max: [f32; 2],
    u: u8,
    v: u8,
) -> ([f32; 2], [f32; 2]) {
    let u = (u.min(3) as f32) / 4.0;
    let v = (v.min(3) as f32) / 4.0;
    let du = uv_max[0] - uv_min[0];
    let dv = uv_max[1] - uv_min[1];
    (
        [uv_min[0] + du * u, uv_min[1] + dv * v],
        [uv_min[0] + du * (u + 0.25), uv_min[1] + dv * (v + 0.25)],
    )
}

/// `pickSprite` Vanilla : particules dont la frame est tirée au hasard à la
/// naissance (`SpriteSet.get(RandomSource)`) au lieu d'animer par l'âge.
fn kind_picks_random_sprite(kind: ParticleKind) -> bool {
    matches!(
        kind,
        ParticleKind::Portal
            | ParticleKind::Enchantment
            | ParticleKind::ReversePortal
            | ParticleKind::Mycelium
            | ParticleKind::CherryLeaves
            | ParticleKind::Splash
            | ParticleKind::CampfireSmoke
            | ParticleKind::CampfireSignalSmoke
    )
}

/// Frame courante pour `age01 ∈ [0, 1]` :
/// - `pickSprite` : frame tirée à la naissance (`sprite`) ;
/// - animée (`setSpriteFromAge`) : `SpriteSet.get(age, lifetime)` =
///   `age * (size - 1) / lifetime` (soit `floor(age01 × (len − 1))`).
fn kind_texture_name_at_sprite(kind: ParticleKind, age01: f32, sprite: u8) -> &'static str {
    let frames = kind_texture_frames(kind);
    if frames.len() <= 1 {
        return frames[0];
    }
    if kind_picks_random_sprite(kind) {
        return frames[(sprite as usize) % frames.len()];
    }
    let idx = ((age01.clamp(0.0, 1.0) * (frames.len() - 1) as f32) as usize)
        .min(frames.len() - 1);
    frames[idx]
}

/// Variante de compatibilité (sans frame tirée à la naissance).
fn kind_texture_name_at(kind: ParticleKind, age01: f32) -> &'static str {
    kind_texture_name_at_sprite(kind, age01, 0)
}

/// Table `nom de texture → UV` à hachage rapide (`ChunkHasher`) : évite le
/// SipHash sur le nom à chaque particule et chaque frame.
type FastUvMap = HashMap<String, ([f32; 2], [f32; 2]), BuildHasherDefault<ChunkHasher>>;

/// Atlas CPU des textures `assets/minecraft/textures/particle/*.png`.
struct ParticleAtlas {
    view: wgpu::TextureView,
    sampler: wgpu::Sampler,
    regions: FastUvMap,
    fallback: ([f32; 2], [f32; 2]),
}

impl ParticleAtlas {
    fn load(device: &wgpu::Device, queue: &wgpu::Queue, assets_root: &std::path::Path) -> Self {
        let dir = assets_root.join("minecraft/textures/particle");
        let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(&dir)
            .map(|it| {
                it.filter_map(|e| e.ok())
                    .map(|e| e.path())
                    .filter(|p| p.extension().is_some_and(|ext| ext == "png"))
                    .collect()
            })
            .unwrap_or_default();
        files.sort();
        let columns = PARTICLE_ATLAS_COLUMNS.max(1);
        let rows = ((files.len().max(1) as u32).div_ceil(columns)).max(1);
        let cell = PARTICLE_ATLAS_CELL;
        let width = columns * cell;
        let height = rows * cell;
        let mut atlas =
            image::RgbaImage::from_pixel(width, height, image::Rgba([255, 0, 255, 255]));
        let mut regions: FastUvMap = FastUvMap::default();
        let mut fallback = (
            [0.0, 0.0],
            [cell as f32 / width as f32, cell as f32 / height as f32],
        );
        for (i, path) in files.iter().enumerate() {
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let Ok(img) = image::open(path) else {
                continue;
            };
            let rgba = image::imageops::resize(
                &img.to_rgba8(),
                cell,
                cell,
                image::imageops::FilterType::Nearest,
            );
            let col = i as u32 % columns;
            let row = i as u32 / columns;
            image::imageops::replace(
                &mut atlas,
                &rgba,
                col as i64 * cell as i64,
                row as i64 * cell as i64,
            );
            let uv_min = [
                (col * cell) as f32 / width as f32,
                (row * cell) as f32 / height as f32,
            ];
            let uv_max = [
                ((col + 1) * cell) as f32 / width as f32,
                ((row + 1) * cell) as f32 / height as f32,
            ];
            if i == 0 {
                fallback = (uv_min, uv_max);
            }
            regions.insert(stem.to_string(), (uv_min, uv_max));
        }
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Particle Atlas"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::ImageCopyTexture {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            atlas.as_raw(),
            wgpu::ImageDataLayout {
                offset: 0,
                bytes_per_row: Some(4 * width),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Particle Sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        Self {
            view,
            sampler,
            regions,
            fallback,
        }
    }

    /// UV de la frame courante (`age01`) ; repli sur la première texture
    /// chargée si le PNG est absent.
    fn uv_at(
        &self,
        kind: ParticleKind,
        age01: f32,
        sprite: u8,
    ) -> ([f32; 2], [f32; 2]) {
        self.regions
            .get(kind_texture_name_at_sprite(kind, age01, sprite))
            .copied()
            .unwrap_or(self.fallback)
    }
}

/// Instance de quad billboard envoyée au vertex shader.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct ParticleInstance {
    /// Position **relative à la caméra** (évite les grandes coordonnées).
    position: [f32; 3],
    size: f32,
    color: [f32; 4],
    uv_min: [f32; 2],
    uv_max: [f32; 2],
    /// `[block_light, sky_light]` 0..15 pour échantillonner la lightmap
    /// (`Particle.getLightColor`).
    light: [f32; 2],
    /// Rotation du quad autour de l'axe caméra (`SingleQuadParticle.render`
    /// `quaternionf.rotateZ(lerp(oRoll, roll))`, radians).
    roll: f32,
}

impl ParticleInstance {
    fn desc() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Self>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 12,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Float32,
                },
                wgpu::VertexAttribute {
                    offset: 16,
                    shader_location: 3,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 32,
                    shader_location: 4,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: 40,
                    shader_location: 5,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: 48,
                    shader_location: 6,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: 56,
                    shader_location: 7,
                    format: wgpu::VertexFormat::Float32,
                },
            ],
        }
    }
}

#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct ParticleUniforms {
    /// `mvp · T(caméra)` : les instances sont relatives à la caméra.
    mvp: [[f32; 4]; 4],
    right: [f32; 4],
    up: [f32; 4],
    fog_color: [f32; 4],
    fog_start: f32,
    fog_end: f32,
    day_light: f32,
    _pad: f32,
}

/// Pass GPU des particules : un quad static + un buffer d'instances reconstruit
/// depuis [`ParticleSystem::render_data`]. Plafonné par `MAX_PARTICLES`.
pub struct ParticleRenderer {
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    /// Bind group de l'atlas dynamique pour les éclats d'item
    /// (`ParticleKind::Item`) : leur icône n'existe pas dans l'atlas
    /// `textures/particle`.
    item_bind_group: wgpu::BindGroup,
    /// UV des icônes d'item, clé = nom d'atlas (`minecraft_textures_item_*`).
    item_uvs: FastUvMap,
    item_fallback: ([f32; 2], [f32; 2]),
    ubo: wgpu::Buffer,
    quad_vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    instance_buffer: wgpu::Buffer,
    instance_capacity: usize,
    /// Instances normales (atlas particules), puis éclats d'item.
    normal_count: u32,
    item_count: u32,
    count: u32,
    atlas: ParticleAtlas,
    /// Tampons d'instances réutilisés chaque frame (aucune allocation après
    /// la première frame pleine) : normales puis éclats d'item.
    normal_scratch: Vec<ParticleInstance>,
    item_scratch: Vec<ParticleInstance>,
    /// Tampons réutilisés pour la passe d'éclairage groupé
    /// (`World::get_light_world_batch_into`) : positions des particules puis
    /// lumière packée dans le même ordre.
    light_positions_scratch: Vec<(i32, i32, i32)>,
    light_scratch: Vec<u8>,
}

/// Remplit les deux listes d'instances (normales puis éclats d'item) à partir
/// des données de rendu, sans allocation si `normal`/`items` ont déjà la
/// capacité. Pure (hors GPU) : testée et partagée avec [`ParticleRenderer::prepare`].
#[allow(clippy::too_many_arguments)]
fn fill_particle_instances<F, L>(
    data: &[ParticleRenderData],
    camera: [f32; 3],
    uv_for: F,
    mut light_at: L,
    normal: &mut Vec<ParticleInstance>,
    items: &mut Vec<ParticleInstance>,
) where
    F: Fn(&ParticleRenderData) -> ([f32; 2], [f32; 2]),
    L: FnMut(i32, i32, i32) -> u8,
{
    fill_particle_instances_core(
        data,
        camera,
        uv_for,
        |_, d| {
            light_at(
                d.position.x.floor() as i32,
                d.position.y.floor() as i32,
                d.position.z.floor() as i32,
            )
        },
        normal,
        items,
    );
}

/// Variante de [`fill_particle_instances`] avec lumières **pré-échantillonnées
/// en lot** (`World::get_light_world_batch_into`) : `lights[i]` correspond à
/// `data[i]` (les indices au-delà de `lights` retombent sur `FULL_SKY`).
#[allow(clippy::too_many_arguments)]
fn fill_particle_instances_lit<F>(
    data: &[ParticleRenderData],
    camera: [f32; 3],
    uv_for: F,
    lights: &[u8],
    normal: &mut Vec<ParticleInstance>,
    items: &mut Vec<ParticleInstance>,
) where
    F: Fn(&ParticleRenderData) -> ([f32; 2], [f32; 2]),
{
    fill_particle_instances_core(
        data,
        camera,
        uv_for,
        |i, _| lights.get(i).copied().unwrap_or(FULL_SKY),
        normal,
        items,
    );
}

#[allow(clippy::too_many_arguments)]
fn fill_particle_instances_core<F, L>(
    data: &[ParticleRenderData],
    camera: [f32; 3],
    uv_for: F,
    mut light_for: L,
    normal: &mut Vec<ParticleInstance>,
    items: &mut Vec<ParticleInstance>,
) where
    F: Fn(&ParticleRenderData) -> ([f32; 2], [f32; 2]),
    L: FnMut(usize, &ParticleRenderData) -> u8,
{
    let limit = data.len().min(MAX_PARTICLES);
    if normal.capacity() < limit {
        normal.reserve(limit - normal.len());
    }
    if items.capacity() < limit {
        items.reserve(limit - items.len());
    }
    for (i, d) in data.iter().take(limit).enumerate() {
        let (uv_min, uv_max) = uv_for(d);
        // L'alpha est déjà calculé par `ParticleSystem::render_data`
        // (fondu du feu de camp) : plus de fondu générique inventé.
        let alpha = d.color[3].clamp(0.0, 1.0);
        let base_light = light_for(i, d);
        let packed = particle_light_color(d.kind, d.age01, base_light);
        let instance = ParticleInstance {
            position: [
                d.position.x - camera[0],
                d.position.y - camera[1],
                d.position.z - camera[2],
            ],
            size: d.size.max(0.0),
            color: [d.color[0], d.color[1], d.color[2], alpha],
            uv_min,
            uv_max,
            light: [
                block_light_of(packed) as f32,
                sky_light_of(packed) as f32,
            ],
            roll: match d.kind {
                ParticleKind::SculkCharge { roll_bits } => f32::from_bits(roll_bits),
                _ => d.roll,
            },
        };
        // `Item` et `BlockBreak` échantillonnent l'atlas des blocs/items
        // (deuxième bind group) ; les autres restent sur l'atlas de
        // `textures/particle/*`.
        if matches!(
            d.kind,
            ParticleKind::Item { .. } | ParticleKind::BlockBreak { .. }
        ) {
            items.push(instance);
        } else {
            normal.push(instance);
        }
    }
}

impl ParticleRenderer {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        assets_root: &std::path::Path,
        texture_atlas: &crate::render::atlas_dynamic::DynamicTextureAtlas,
        lightmap_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        use wgpu::util::DeviceExt;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Particle Shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("particles.wgsl").into()),
        });
        let atlas = ParticleAtlas::load(device, queue, assets_root);
        // Icônes d'items : l'atlas dynamique global contient déjà
        // `textures/item/*.png` (et les icônes de blocs) sous leurs noms
        // `minecraft_textures_*`.
        let item_uvs: FastUvMap = texture_atlas
            .entries
            .iter()
            .map(|(name, entry)| {
                (
                    name.clone(),
                    (
                        [entry.uv.u_min, entry.uv.v_min],
                        [entry.uv.u_max, entry.uv.v_max],
                    ),
                )
            })
            .collect();
        let item_fallback = item_uvs
            .values()
            .next()
            .copied()
            .unwrap_or(([0.0, 0.0], [1.0, 1.0]));

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Particle Bind Group Layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(
                            std::mem::size_of::<ParticleUniforms>() as u64,
                        ),
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Particle Pipeline Layout"),
            // Groupe 0 : atlas/texture + uniforms ; groupe 1 : lightmap 16×16.
            bind_group_layouts: &[&bind_group_layout, lightmap_layout],
            push_constant_ranges: &[],
        });
        let ubo = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Particle UBO"),
            size: std::mem::size_of::<ParticleUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Particle Bind Group"),
            layout: &bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&atlas.view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&atlas.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: ubo.as_entire_binding(),
                },
            ],
        });
        let item_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Particle Item Bind Group"),
            layout: &bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&texture_atlas.view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&texture_atlas.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: ubo.as_entire_binding(),
                },
            ],
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Particle Pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: "vs_main",
                buffers: &[
                    // Quad unité : 4 coins en (x, y).
                    wgpu::VertexBufferLayout {
                        array_stride: 8,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &[wgpu::VertexAttribute {
                            offset: 0,
                            shader_location: 0,
                            format: wgpu::VertexFormat::Float32x2,
                        }],
                    },
                    ParticleInstance::desc(),
                ],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: "fs_main",
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                polygon_mode: wgpu::PolygonMode::Fill,
                unclipped_depth: false,
                conservative: false,
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                // `ParticleRenderType.*.begin` : `depthMask(true)` pour toutes
                // les couches de particules (TERRAIN_SHEET, OPAQUE, LIT,
                // TRANSLUCENT).
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
        });

        let quad = [[-0.5f32, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]];
        let quad_vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Particle Quad Vertex Buffer"),
            contents: bytemuck::cast_slice(&quad),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let index = [0u32, 1, 2, 0, 2, 3];
        let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Particle Index Buffer"),
            contents: bytemuck::cast_slice(&index),
            usage: wgpu::BufferUsages::INDEX,
        });
        let instance_capacity = 256;
        let instance_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Particle Instance Buffer"),
            size: (instance_capacity * std::mem::size_of::<ParticleInstance>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Self {
            pipeline,
            bind_group,
            item_bind_group,
            item_uvs,
            item_fallback,
            ubo,
            quad_vertex_buffer,
            index_buffer,
            instance_buffer,
            instance_capacity,
            normal_count: 0,
            item_count: 0,
            count: 0,
            atlas,
            normal_scratch: Vec::new(),
            light_positions_scratch: Vec::new(),
            light_scratch: Vec::new(),
            item_scratch: Vec::new(),
        }
    }

    /// Nombre d'instances du dernier `prepare`.
    pub fn count(&self) -> u32 {
        self.count
    }

    /// UV d'une instance : atlas des particules, sauf `Item` (icône de
    /// l'atlas dynamique + cellule 4×4).
    fn instance_uv(&self, d: &ParticleRenderData) -> ([f32; 2], [f32; 2]) {
        match d.kind {
            // `TerrainParticle` échantillonne la texture du bloc (atlas des
            // blocs), pas `particle/generic_0` : une cellule 4×4 opaque au
            // lieu d'un seul texel visible (particules « minuscules »).
            ParticleKind::BlockBreak { block_id, u, v } => {
                // `BlockModelShaper.getParticleIcon` : les blocs d'herbe/terre
                // utilisent le modèle `block/dirt` (particule `block/dirt`),
                // pas leur icône de dessus (`grass_block_top` en niveaux de
                // gris, qui donnait des éclats gris non teintés).
                let name = crate::minecraft_data::block_name(block_id);
                let key = match name {
                    "grass_block" | "mycelium" | "podzol" | "dirt_path" | "farmland" => {
                        "minecraft_textures_block_dirt"
                    }
                    _ => crate::registry::icon(block_id).unwrap_or(""),
                };
                let (uv_min, uv_max) = self
                    .item_uvs
                    .get(key)
                    .copied()
                    .unwrap_or(self.item_fallback);
                item_uv_subrect(uv_min, uv_max, u, v)
            }
            ParticleKind::Item { item_id, u, v } => {
                let key = crate::minecraft_data::item_icon(item_id);
                let (uv_min, uv_max) = self
                    .item_uvs
                    .get(&key)
                    .copied()
                    .unwrap_or(self.item_fallback);
                item_uv_subrect(uv_min, uv_max, u, v)
            }
            _ => self.atlas.uv_at(d.kind, d.age01, d.sprite),
        }
    }

    /// Reconstruit le buffer d'instances depuis `render_data` (déterministe,
    /// ordre du `ParticleSystem`, plafonné à `MAX_PARTICLES`).
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        mvp: &[[f32; 4]; 4],
        camera: [f32; 3],
        data: &[ParticleRenderData],
        fog_color: [f32; 3],
        fog_start: f32,
        fog_end: f32,
    ) {
        let mut normal = std::mem::take(&mut self.normal_scratch);
        let mut items = std::mem::take(&mut self.item_scratch);
        normal.clear();
        items.clear();
        // Échantillonnage groupé de la lumière des particules
        // (`Particle.getLightColor`) : les positions sont rassemblées puis lues
        // en un seul lot par chunk (`World::get_light_world_batch_into`) au lieu
        // d'un verrou de chunk par particule (jusqu'à 16 384 par frame).
        let limit = data.len().min(MAX_PARTICLES);
        let mut positions = std::mem::take(&mut self.light_positions_scratch);
        let mut lights = std::mem::take(&mut self.light_scratch);
        positions.clear();
        positions.extend(data.iter().take(limit).map(|d| {
            (
                d.position.x.floor() as i32,
                d.position.y.floor() as i32,
                d.position.z.floor() as i32,
            )
        }));
        let bound = bound_world();
        let world_guard = bound.as_ref().and_then(|w| w.lock().ok());
        match world_guard.as_deref() {
            Some(world) => world.get_light_world_batch_into(&positions, &mut lights),
            None => {
                lights.clear();
                lights.resize(positions.len(), FULL_SKY);
            }
        }
        fill_particle_instances_lit(
            data,
            camera,
            |d| self.instance_uv(d),
            &lights,
            &mut normal,
            &mut items,
        );
        self.light_positions_scratch = positions;
        self.light_scratch = lights;
        self.normal_count = normal.len() as u32;
        self.item_count = items.len() as u32;
        self.count = self.normal_count + self.item_count;
        if self.count == 0 {
            self.normal_scratch = normal;
            self.item_scratch = items;
            return;
        }
        let total = normal.len() + items.len();
        if total > self.instance_capacity {
            self.instance_capacity = total.next_power_of_two();
            self.instance_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Particle Instance Buffer (grown)"),
                size: (self.instance_capacity * std::mem::size_of::<ParticleInstance>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        // Écriture directe des deux tranches (normales à l'offset 0, éclats
        // d'item ensuite) sans recopier dans un troisième Vec.
        let stride = std::mem::size_of::<ParticleInstance>();
        if !normal.is_empty() {
            queue.write_buffer(&self.instance_buffer, 0, bytemuck::cast_slice(&normal));
        }
        if !items.is_empty() {
            queue.write_buffer(
                &self.instance_buffer,
                (normal.len() * stride) as u64,
                bytemuck::cast_slice(&items),
            );
        }
        self.normal_scratch = normal;
        self.item_scratch = items;
        // Base caméra : colonnes 0..2 de `mvp` (rotation × projection) ; les
        // lignes correspondantes donnent les axes écran en espace monde.
        let row = |r: usize| {
            let v = [mvp[0][r], mvp[1][r], mvp[2][r]];
            let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            if len > 1e-6 {
                [v[0] / len, v[1] / len, v[2] / len, 0.0]
            } else {
                [1.0, 0.0, 0.0, 0.0]
            }
        };
        let right = row(0);
        let up = row(1);
        let uniforms = ParticleUniforms {
            mvp: super::mvp_relative_to(mvp, camera),
            right,
            up,
            fog_color: [fog_color[0], fog_color[1], fog_color[2], 1.0],
            fog_start,
            fog_end,
            day_light: 1.0,
            _pad: 0.0,
        };
        queue.write_buffer(&self.ubo, 0, bytemuck::bytes_of(&uniforms));
    }

    pub fn draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        if self.count == 0 {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_vertex_buffer(0, self.quad_vertex_buffer.slice(..));
        pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
        pass.set_index_buffer(self.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
        if self.normal_count > 0 {
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.draw_indexed(0..6, 0, 0..self.normal_count);
        }
        if self.item_count > 0 {
            pass.set_bind_group(0, &self.item_bind_group, &[]);
            pass.draw_indexed(
                0..6,
                0,
                self.normal_count..self.normal_count + self.item_count,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cgmath::InnerSpace;

    fn v(x: f32, y: f32, z: f32) -> Vector3<f32> {
        Vector3::new(x, y, z)
    }

    fn manual_particle(kind: ParticleKind, pos: Vector3<f32>) -> Particle {
        Particle {
            kind,
            position: pos,
            start: pos,
            velocity: v(0.0, 0.0, 0.0),
            age: 0,
            max_age: 100,
            size: 0.2,
            color: [0.5, 0.5, 0.5, 1.0],
            gravity: 0.0,
            friction: DEFAULT_FRICTION,
            sprite: 0,
            roll: 0.0,
            spin: 0.0,
            spin_accel: 0.0,
            particle_random: 0.0,
            on_ground: false,
            stopped_by_collision: false,
        }
    }

    /// Variante à lumières pré-échantillonnées (`fill_particle_instances_lit`) :
    /// chaque instance reçoit la lumière de son indice, repli `FULL_SKY` si la
    /// liste est plus courte que les données.
    #[test]
    fn fill_particle_instances_lit_indexe_les_lumieres() {
        let data = vec![
            ParticleRenderData {
                kind: ParticleKind::Flame,
                position: v(0.0, 0.0, 0.0),
                size: 0.2,
                color: [1.0, 1.0, 1.0, 1.0],
                age01: 0.0,
                sprite: 0,
                roll: 0.0,
            },
            ParticleRenderData {
                kind: ParticleKind::Smoke,
                position: v(1.0, 0.0, 0.0),
                size: 0.2,
                color: [1.0, 1.0, 1.0, 1.0],
                age01: 0.0,
                sprite: 0,
                roll: 0.0,
            },
        ];
        let uv = ([0.0f32, 0.0], [1.0f32, 1.0]);
        let lights = [0x23u8]; // block 3, sky 2 ; la 2e retombe sur FULL_SKY
        let mut normal = Vec::new();
        let mut items = Vec::new();
        fill_particle_instances_lit(
            &data,
            [0.0, 0.0, 0.0],
            |_| uv,
            &lights,
            &mut normal,
            &mut items,
        );
        assert_eq!(normal.len(), 2);
        assert_eq!(normal[0].light, [3.0, 2.0]);
        assert_eq!(normal[1].light, [0.0, 15.0]);
        // Même résultat que la variante à closure par position.
        let mut normal2 = Vec::new();
        let mut items2 = Vec::new();
        fill_particle_instances(
            &data,
            [0.0, 0.0, 0.0],
            |_| uv,
            |x, _, _| if x == 0 { 0x23 } else { FULL_SKY },
            &mut normal2,
            &mut items2,
        );
        assert_eq!(normal[0].light, normal2[0].light);
        assert_eq!(normal[1].light, normal2[1].light);
    }

    /// `fill_particle_instances` remplit les tampons réutilisés sans
    /// réallouer : normales d'abord, éclats d'item ensuite, positions
    /// relatives à la caméra et alpha borné.
    #[test]
    fn fill_particle_instances_reutilise_les_tampons() {
        let mut data = Vec::new();
        for i in 0..100 {
            data.push(ParticleRenderData {
                kind: if i % 2 == 0 { ParticleKind::Smoke } else { ParticleKind::Flame },
                position: v(i as f32, 64.0, -2.0),
                size: 0.25,
                color: [0.2, 0.4, 0.6, 1.5],
                age01: 0.5,
                sprite: 0,
                roll: 0.0,
            });
        }
        for i in 0..20 {
            data.push(ParticleRenderData {
                kind: ParticleKind::Item { item_id: 1, u: i % 4, v: 0 },
                position: v(100.0 + i as f32, 65.0, 0.0),
                size: 0.5,
                color: [1.0, 1.0, 1.0, -0.2],
                age01: 0.0,
                sprite: 0,
                roll: 0.0,
            });
        }
        let mut normal: Vec<ParticleInstance> = Vec::with_capacity(200);
        let mut items: Vec<ParticleInstance> = Vec::with_capacity(200);
        let uv = ([0.25f32, 0.25], [0.5f32, 0.5]);
        let run = |normal: &mut Vec<ParticleInstance>, items: &mut Vec<ParticleInstance>| {
            normal.clear();
            items.clear();
            fill_particle_instances(
                &data,
                [10.0, 64.0, -2.0],
                |_| uv,
                |_, _, _| FULL_SKY,
                normal,
                items,
            );
        };
        run(&mut normal, &mut items);
        let cap_n = normal.capacity();
        let cap_i = items.capacity();
        assert_eq!(normal.capacity(), cap_n);
        assert_eq!(items.capacity(), cap_i);
        assert_eq!(normal.len(), 100);
        assert_eq!(items.len(), 20);
        assert_eq!(normal[0].position, [-10.0, 0.0, 0.0]);
        assert_eq!(normal[0].color[3], 1.0, "alpha borné à 1");
        assert_eq!(normal[0].uv_min, uv.0);
        assert_eq!(normal[99].position[0], 89.0);
        assert_eq!(items[0].position[0], 90.0);
        assert_eq!(items[0].color[3], 0.0, "alpha borné à 0");
        assert_eq!(normal[0].light, [0.0, 15.0], "plein ciel par défaut (block 0, sky 15)");

        // Une deuxième passe ne réalloue pas (mêmes capacités, mêmes
        // pointeurs de tampon) et produit exactement le même résultat.
        let ptr_n = normal.as_ptr();
        let ptr_i = items.as_ptr();
        run(&mut normal, &mut items);
        assert_eq!(normal.capacity(), cap_n);
        assert_eq!(items.capacity(), cap_i);
        assert_eq!(normal.as_ptr(), ptr_n);
        assert_eq!(items.as_ptr(), ptr_i);
        assert_eq!(normal.len(), 100);
        assert_eq!(items.len(), 20);
    }

    #[test]
    fn spawn_count_and_position_bounds() {
        let mut ps = ParticleSystem::new(42);
        let center = v(10.0, 64.0, -3.0);
        ps.spawn(ParticleKind::Smoke, center, 128, 0.5, 0.2);

        assert_eq!(ps.len(), 128);
        assert!(!ps.is_empty());
        for p in ps.iter() {
            assert_eq!(p.kind, ParticleKind::Smoke);
            assert!((p.position.x - center.x).abs() <= 0.5 + 1e-6);
            assert!((p.position.y - center.y).abs() <= 0.5 + 1e-6);
            assert!((p.position.z - center.z).abs() <= 0.5 + 1e-6);
            assert_eq!(p.age, 0);
            assert!(p.max_age > 0);
            assert!(p.size > 0.0);
            assert!(p.gravity == kind_spec(ParticleKind::Smoke).gravity);
            for c in p.color {
                assert!(c.is_finite() && (0.0..=1.0).contains(&c));
            }
            // Vitesse bornée par `speed` (facteur 0.5..1.0).
            assert!(p.velocity.magnitude() <= 0.2 + 1e-6);
        }
    }

    #[test]
    fn spawn_handles_absurd_arguments() {
        let mut ps = ParticleSystem::new(7);
        // Arguments non finis : traités comme 0, aucune panic.
        ps.spawn(
            ParticleKind::Flame,
            v(0.0, 0.0, 0.0),
            3,
            f32::NAN,
            f32::INFINITY,
        );
        assert_eq!(ps.len(), 3);
        for p in ps.iter() {
            assert!(p.position.x.is_finite() && p.velocity.x.is_finite());
        }

        // Un count énorme est tronqué par appel puis par le plafond global.
        ps.spawn(ParticleKind::Flame, v(0.0, 0.0, 0.0), usize::MAX, 1.0, 1.0);
        assert_eq!(ps.len(), 3 + MAX_SPAWN_PER_CALL);
        for _ in 0..8 {
            ps.spawn(ParticleKind::Flame, v(0.0, 0.0, 0.0), usize::MAX, 1.0, 1.0);
        }
        assert_eq!(ps.len(), MAX_PARTICLES);
        assert!(ps.len() <= MAX_PARTICLES);
    }

    #[test]
    fn tick_ages_then_removes() {
        let mut ps = ParticleSystem::new(1);
        ps.particles
            .push(manual_particle(ParticleKind::Smoke, v(0.0, 0.0, 0.0)));
        ps.particles[0].max_age = 5;

        ps.tick(0);
        assert_eq!(ps.particles[0].age, 0);

        ps.tick(2);
        assert_eq!(ps.len(), 1);
        assert_eq!(ps.particles[0].age, 2);

        // age 2 -> 5 : la particule expire et est retirée.
        ps.tick(3);
        assert_eq!(ps.len(), 0);
        assert!(ps.is_empty());

        // Les particules expirées ne reviennent pas.
        ps.tick(10);
        assert!(ps.is_empty());
    }

    #[test]
    fn gravity_and_drag_integrate_velocity() {
        let mut ps = ParticleSystem::new(3);
        let mut p = manual_particle(ParticleKind::BlockDust { block_id: 1 }, v(0.0, 10.0, 0.0));
        p.gravity = 1.0;
        p.velocity = v(1.0, 0.0, 0.0);
        ps.particles.push(p);

        ps.tick(1);
        let p = &ps.particles[0];
        // gravité : yd -= 0.04 ; position += vitesse ; puis friction 0.98.
        // La vitesse stockée est donc post-friction (-0.04 * 0.98).
        assert!(
            (p.velocity.y + 0.04 * DEFAULT_FRICTION).abs() < 1e-6,
            "vy = {}",
            p.velocity.y
        );
        assert!((p.velocity.x - 0.98).abs() < 1e-6, "vx = {}", p.velocity.x);
        assert!((p.position.x - 1.0).abs() < 1e-6);
        assert!((p.position.y - (10.0 - 0.04)).abs() < 1e-6);

        // Deuxième tick : la gravité s'ajoute à la vitesse déjà amortie, puis
        // la friction est appliquée de nouveau.
        ps.tick(1);
        let p = &ps.particles[0];
        assert!((p.velocity.y + (0.04 + 0.04 * DEFAULT_FRICTION) * DEFAULT_FRICTION).abs() < 1e-6);
        assert!((p.position.y - (10.0 - 0.04 - (0.04 + 0.04 * DEFAULT_FRICTION))).abs() < 1e-6);
    }

    /// Tables denses `bloc → couleur` : équivalence exhaustive avec le calcul
    /// direct sur tout le registre Prismarine et repli hors registre.
    #[test]
    fn tables_couleurs_particules_equivalentes() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let count = crate::minecraft_data::block_count();
        assert!(count > 1000);
        for b in 0..count as u32 {
            let id = b as u16;
            assert_eq!(block_break_color(id), block_break_color_direct(id), "break {id}");
            assert_eq!(
                falling_dust_color(id),
                falling_dust_color_direct(id),
                "dust {id}"
            );
        }
        for id in [u16::MAX, count as u16, count as u16 + 17] {
            assert_eq!(block_break_color(id), block_break_color_direct(id));
            assert_eq!(falling_dust_color(id), falling_dust_color_direct(id));
        }
    }

    /// **Mesure reproductible** (`#[ignore]`) : couleurs de particules de
    /// casse/poussière — calcul direct (nom + ~50 mots-clés) contre tables
    /// denses. `cargo test --bin minecraft_rs --profile test bench_couleurs_particules_denses -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_couleurs_particules_denses() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let names = [
            "stone", "dirt", "grass_block", "sand", "red_sand", "gravel", "oak_log",
            "oak_planks", "oak_leaves", "deepslate", "netherrack", "red_concrete_powder",
            "iron_anvil", "suspicious_sand",
        ];
        let ids: Vec<u16> = names
            .iter()
            .filter_map(|n| crate::minecraft_data::id_by_name(n))
            .collect();
        assert!(ids.len() >= 10, "ids de test présents : {ids:?}");
        let iterations = 200_000usize;
        let run = |f: &dyn Fn(u16) -> [f32; 4]| -> f64 {
            let mut best = f64::MAX;
            for _ in 0..5 {
                let t = std::time::Instant::now();
                for i in 0..iterations {
                    let id = ids[i % ids.len()];
                    std::hint::black_box(f(id));
                }
                best = best.min(t.elapsed().as_secs_f64() * 1000.0);
            }
            best
        };
        let run_dust = |f: &dyn Fn(u16) -> u32| -> f64 {
            let mut best = f64::MAX;
            for _ in 0..5 {
                let t = std::time::Instant::now();
                for i in 0..iterations {
                    let id = ids[i % ids.len()];
                    std::hint::black_box(f(id));
                }
                best = best.min(t.elapsed().as_secs_f64() * 1000.0);
            }
            best
        };
        let break_old = run(&block_break_color_direct);
        let break_new = run(&block_break_color);
        let dust_old = run_dust(&falling_dust_color_direct);
        let dust_new = run_dust(&falling_dust_color);
        println!(
            "[PARTICULES-COULEURS] {iterations} appels : casse {break_old:.2} ms → {break_new:.2} ms (×{:.1}) ; poussière {dust_old:.2} ms → {dust_new:.2} ms (×{:.1})",
            break_old / break_new.max(1e-9),
            dust_old / dust_new.max(1e-9)
        );
        assert!(break_new < break_old);
        assert!(dust_new < dust_old);
    }

    #[test]
    fn block_break_color_is_deterministic() {
        // Même id -> même couleur, sans dépendre du RNG ni de l'ordre.
        let a = block_break_color(1);
        let b = block_break_color(1);
        assert_eq!(a, b);
        assert_eq!(a[3], 1.0);
        for c in a {
            assert!(c.is_finite() && (0.0..=1.0).contains(&c));
        }

        // `TerrainParticle` : couleur de base gris neutre `0,6` pour tout bloc
        // (la teinte `BlockColors` passe par `spawn_block_break_tinted`).
        assert_eq!(a, [0.6, 0.6, 0.6, 1.0]);
        let stone = block_break_color(1);
        assert_eq!(stone, [0.6, 0.6, 0.6, 1.0]);
        let unknown = block_break_color(u16::MAX);
        assert_eq!(unknown, [0.6, 0.6, 0.6, 1.0]);

        // Le spawn block-break reproduit `ParticleEngine.destroy` (cube plein :
        // 4×4×4 = 64 particules), couleur `TerrainParticle` 0.6 et cellule
        // 4×4 de la texture du bloc.
        let center = v(1.0, 2.0, 3.0);
        let mut p1 = ParticleSystem::new(11);
        let mut p2 = ParticleSystem::new(99);
        p1.spawn_block_break(7, center);
        p2.spawn_block_break(7, v(4.0, 5.0, 6.0));
        assert_eq!(p1.len(), 64);
        assert_eq!(p2.len(), 64);
        for p in p1.iter() {
            assert_eq!(p.color, [0.6, 0.6, 0.6, 1.0]);
            match p.kind {
                ParticleKind::BlockBreak { block_id, u, v } => {
                    assert_eq!(block_id, 7);
                    assert!(u < 4 && v < 4, "cellule 4×4 : {u}/{v}");
                }
                other => panic!("BlockBreak attendu, obtenu {other:?}"),
            }
            assert_eq!(p.gravity, 1.0);
            // Largeur totale du quad = 2 × quadSize ; `TerrainParticle` divise
            // `quadSize` par 2 : 0.05..0.1 de demi-largeur → 0.1..0.2.
            assert!((0.1..=0.2).contains(&p.size), "taille {}", p.size);
            assert!((p.position.x - center.x).abs() <= 0.5 + 1e-6);
            assert!((p.position.y - center.y).abs() <= 0.5 + 1e-6);
            assert!((p.position.z - center.z).abs() <= 0.5 + 1e-6);
        }
        for p in p2.iter() {
            assert_eq!(p.color, [0.6, 0.6, 0.6, 1.0]);
            assert!(matches!(
                p.kind,
                ParticleKind::BlockBreak { block_id: 7, .. }
            ));
        }
        // Variante teintée biome : `0.6 × BlockColors.getColor` par canal.
        let mut tinted = ParticleSystem::new(12);
        tinted.spawn_block_break_tinted(7, center, [0.25, 0.75, 0.5]);
        assert_eq!(tinted.len(), 64);
        for p in tinted.iter() {
            assert!((p.color[0] - 0.15).abs() < 1e-6);
            assert!((p.color[1] - 0.45).abs() < 1e-6);
            assert!((p.color[2] - 0.30).abs() < 1e-6);
            assert_eq!(p.color[3], 1.0);
        }
    }

    #[test]
    fn rng_is_deterministic_and_not_stuck() {
        let mut a = ParticleSystem::new(0xDEAD_BEEF);
        let mut b = ParticleSystem::new(0xDEAD_BEEF);
        for (pa, pb) in [
            (ParticleKind::Note, ParticleKind::Note),
            (ParticleKind::Enchantment, ParticleKind::Enchantment),
            (ParticleKind::DragonBreath, ParticleKind::DragonBreath),
        ] {
            a.spawn(pa, v(0.5, 70.0, 0.5), 32, 1.0, 0.4);
            b.spawn(pb, v(0.5, 70.0, 0.5), 32, 1.0, 0.4);
        }
        assert_eq!(a.particles, b.particles);

        // Graine différente -> état différent.
        let mut c = ParticleSystem::new(0xDEAD_BEEE);
        c.spawn(ParticleKind::Note, v(0.5, 70.0, 0.5), 32, 1.0, 0.4);
        assert_ne!(a.particles[..32], c.particles[..]);

        // Graine 0 : point fixe de xorshift évité.
        let mut z = ParticleSystem::new(0);
        let first = z.next_u32();
        let second = z.next_u32();
        assert_ne!(first, 0);
        assert_ne!(first, second);

        // La suite de tirages reste dans [0, 1).
        for _ in 0..1_000 {
            let f = z.next_f32();
            assert!((0.0..1.0).contains(&f));
        }
    }

    #[test]
    fn render_data_is_deterministic_and_bounded() {
        let mut ps = ParticleSystem::new(5);
        assert!(ps.render_data().is_empty());

        ps.spawn(ParticleKind::Portal, v(0.0, 64.0, 0.0), 20, 0.5, 0.1);
        ps.tick(3);
        let data = ps.render_data();
        assert_eq!(data.len(), 20);
        for (d, p) in data.iter().zip(ps.iter()) {
            assert_eq!(d.kind, p.kind);
            assert_eq!(d.position, p.position);
            // `PortalParticle.getQuadSize` : la taille rendue est <= taille de base.
            assert!(d.size > 0.0 && d.size <= p.size + 1e-6);
            assert_eq!(d.color, p.color);
            assert!((0.0..=1.0).contains(&d.age01));
            assert!((d.age01 - p.age as f32 / p.max_age as f32).abs() < 1e-6);
        }

        // Deux systèmes identiques produisent exactement les mêmes données.
        let mut same = ParticleSystem::new(5);
        same.spawn(ParticleKind::Portal, v(0.0, 64.0, 0.0), 20, 0.5, 0.1);
        same.tick(3);
        assert_eq!(data, same.render_data());
    }

    #[test]
    fn culling_and_custom_retain() {
        let mut ps = ParticleSystem::new(8);
        ps.particles
            .push(manual_particle(ParticleKind::Smoke, v(1.0, 0.0, 0.0)));
        ps.particles
            .push(manual_particle(ParticleKind::Smoke, v(5.0, 0.0, 0.0)));
        ps.particles
            .push(manual_particle(ParticleKind::Smoke, v(20.0, 0.0, 0.0)));
        assert_eq!(ps.len(), 3);

        ps.cull(v(0.0, 0.0, 0.0), 10.0);
        assert_eq!(ps.len(), 2);
        assert!(ps.iter().all(|p| p.position.x <= 10.0));

        // Rayon nul : ne garde que le centre exact.
        ps.cull(v(5.0, 0.0, 0.0), 0.0);
        assert_eq!(ps.len(), 1);
        assert_eq!(ps.iter().next().unwrap().position, v(5.0, 0.0, 0.0));

        // Rayon non fini : culling ignoré (pas de vidage accidentel).
        ps.cull(v(0.0, 0.0, 0.0), f32::INFINITY);
        assert_eq!(ps.len(), 1);

        ps.particles
            .push(manual_particle(ParticleKind::Flame, v(0.0, 0.0, 0.0)));
        ps.retain(|p| p.kind == ParticleKind::Flame);
        assert_eq!(ps.len(), 1);

        ps.particles[0].age = ps.particles[0].max_age;
        ps.retain_alive();
        assert!(ps.is_empty());
    }

    /// Chaque type de particule pointe une texture `particle/*.png` existante
    /// (mapping déterministe, sans allocation).
    #[test]
    fn kinds_map_to_existing_particle_textures() {
        let dir = std::path::Path::new("assets/minecraft/textures/particle");
        let kinds = [
            ParticleKind::BlockDust { block_id: 1 },
            ParticleKind::CriticalHit,
            ParticleKind::Explosion,
            ParticleKind::Splash,
            ParticleKind::Bubble,
            ParticleKind::SquidInk,
            ParticleKind::Fishing,
            ParticleKind::Spit,
            ParticleKind::EndRod,
            ParticleKind::Smoke,
            ParticleKind::LargeSmoke,
            ParticleKind::Flame,
            ParticleKind::Lava,
            ParticleKind::Portal,
            ParticleKind::Sneeze,
            ParticleKind::Note,
            ParticleKind::Heart,
            ParticleKind::HappyVillager,
            ParticleKind::Composter,
            ParticleKind::AngryVillager,
            ParticleKind::Enchantment,
            ParticleKind::DrippingWater,
            ParticleKind::Rain,
            ParticleKind::Snowflake,
            ParticleKind::Ash,
            ParticleKind::Soul,
            ParticleKind::Glow,
            ParticleKind::CampfireSmoke,
            ParticleKind::WaxOn,
            ParticleKind::WaxOff,
            ParticleKind::SculkSoul,
            ParticleKind::ElectricSpark,
            ParticleKind::Totem,
            ParticleKind::DragonBreath,
            ParticleKind::DamageIndicator,
            ParticleKind::HugeExplosion,
            ParticleKind::SoulFlame,
            ParticleKind::SmallFlame,
            ParticleKind::CampfireSignalSmoke,
            ParticleKind::SweepAttack,
            ParticleKind::Dust { rgb: 0xFF0000 },
            ParticleKind::Item {
                item_id: 0,
                u: 0,
                v: 0,
            },
        ];
        for kind in kinds {
            let name = kind_texture_name(kind);
            let path = dir.join(format!("{name}.png"));
            assert!(path.is_file(), "texture manquante pour {kind:?} : {name}");
        }
    }

    /// `SquidInkParticle` (`ParticleTypes.SQUID_INK` / `GLOW_SQUID_INK`) :
    /// sprites `generic_7..0`, `quadSize = 0.5` (largeur 1.0), friction 0.92,
    /// durée `6 / (rand·0.8 + 0.2)` dans `[6, 30]`, teinte passée en RGB,
    /// déplacement sans collision puis gravité `-0.0074` dans l'air, alpha
    /// décroissant après la moitié de vie.
    #[test]
    fn particule_encre_calmar_fidele() {
        assert_eq!(
            kind_texture_frames(ParticleKind::SquidInk),
            &[
                "generic_7", "generic_6", "generic_5", "generic_4",
                "generic_3", "generic_2", "generic_1", "generic_0",
            ],
        );
        assert!(kind_texture_name(ParticleKind::SquidInk) == "generic_7");
        assert!(kind_texture_name_at(ParticleKind::SquidInk, 1.0) == "generic_0");

        let mut ps = ParticleSystem::new(7);
        ps.spawn_squid_ink(v(0.0, 64.0, 0.0), v(1.0, 0.0, 0.0), 0xCC1F66);
        assert_eq!(ps.len(), 1);
        let p0 = &ps.particles[0];
        assert_eq!(p0.kind, ParticleKind::SquidInk);
        assert!((p0.size - 1.0).abs() < 1e-6, "largeur 2×quadSize : {}", p0.size);
        assert!((p0.friction - 0.92).abs() < 1e-6);
        assert!((6..=30).contains(&p0.max_age), "durée {}", p0.max_age);
        assert!((p0.color[0] - 204.0 / 255.0).abs() < 1e-5);
        assert!((p0.color[1] - 31.0 / 255.0).abs() < 1e-5);
        assert!((p0.color[2] - 102.0 / 255.0).abs() < 1e-5);
        assert!((p0.color[3] - 1.0).abs() < 1e-6);
        // Sans monde lié : `isAir` est vrai → la gravité s'applique.
        ps.tick(1);
        let p1 = &ps.particles[0];
        assert!((p1.position.x - 1.0).abs() < 1e-5, "move : {:?}", p1.position);
        assert!((p1.velocity.x - 0.92).abs() < 1e-5, "friction : {:?}", p1.velocity);
        assert!(
            (p1.velocity.y + 0.0074).abs() < 1e-6,
            "gravité air : {:?}",
            p1.velocity
        );
        // Alpha après la moitié de vie.
        let half = ps.particles[0].max_age / 2;
        ps.particles[0].age = half;
        ps.tick(1);
        let p2 = &ps.particles[0];
        assert!(p2.color[3] < 1.0 && p2.color[3] > 0.0, "alpha {}", p2.color[3]);
        let data = ps.render_data();
        assert_eq!(data[0].kind, ParticleKind::SquidInk);
        assert!((data[0].size - 1.0).abs() < 1e-6);
    }

    /// `ParticleTypes.CLOUD` (`cloud.json` : generic_7 → generic_0,
    /// `PlayerCloudParticle.NormalProvider`) : mêmes constantes que Sneeze,
    /// alpha 1 et gris `1 − rand·0.3` par particule.
    #[test]
    fn particule_nuage_cloud_fidele() {
        assert_eq!(
            kind_texture_frames(ParticleKind::Cloud),
            &[
                "generic_7", "generic_6", "generic_5", "generic_4",
                "generic_3", "generic_2", "generic_1", "generic_0",
            ]
        );
        let json: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string("assets/minecraft/particles/cloud.json").unwrap(),
        )
        .unwrap();
        let names: Vec<&str> = json["textures"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().trim_start_matches("minecraft:"))
            .collect();
        assert_eq!(names, kind_texture_frames(ParticleKind::Cloud));
        let spec = kind_spec(ParticleKind::Cloud);
        assert_eq!(spec.lifetime, (17, 65));
        assert_eq!(spec.size, (0.375, 0.75));
        assert_eq!(spec.friction, 0.96);
        assert_eq!(spec.gravity, 0.0);
        assert_eq!(spec.color, [1.0, 1.0, 1.0, 1.0]);
        assert_eq!(spec.curve.scale(0.5), 1.0);
        assert!(!particle_has_physics(ParticleKind::Cloud));
        let mut ps = ParticleSystem::new(42);
        ps.spawn_with_velocity(
            ParticleKind::Cloud,
            cgmath::Vector3::new(1.0, 2.0, 3.0),
            cgmath::Vector3::new(0.0, 0.0, 0.0),
        );
        let c = ps.particles[0].color;
        assert_eq!(c[0], c[1]);
        assert_eq!(c[1], c[2]);
        assert_eq!(c[3], 1.0);
        assert!(c[0] >= 0.7 && c[0] <= 1.0, "gris 1-r·0.3 = {}", c[0]);
    }

    /// `ParticleTypes.SNEEZE` (`sneeze.json` : generic_7 → generic_0,
    /// `PlayerCloudParticle.SneezeProvider`) : teinte, alpha, friction et
    /// courbe `clamp(t·32)` fidèles.
    #[test]
    fn particule_eternuement_sneeze_fidele() {
        assert_eq!(
            kind_texture_frames(ParticleKind::Sneeze),
            &[
                "generic_7", "generic_6", "generic_5", "generic_4",
                "generic_3", "generic_2", "generic_1", "generic_0",
            ]
        );
        // Ordre du JSON `assets/minecraft/particles/sneeze.json`.
        let json: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string("assets/minecraft/particles/sneeze.json").unwrap(),
        )
        .unwrap();
        let names: Vec<&str> = json["textures"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().trim_start_matches("minecraft:"))
            .collect();
        assert_eq!(names, kind_texture_frames(ParticleKind::Sneeze));
        let spec = kind_spec(ParticleKind::Sneeze);
        assert_eq!(spec.lifetime, (17, 65));
        assert_eq!(spec.size, (0.375, 0.75));
        assert_eq!(spec.friction, 0.96);
        assert_eq!(spec.gravity, 0.0);
        assert_eq!(spec.color, [200.0 / 255.0, 50.0 / 255.0, 120.0 / 255.0, 0.4]);
        assert_eq!(spec.curve.scale(0.0), 0.0);
        assert_eq!(spec.curve.scale(0.01), 0.32);
        assert_eq!(spec.curve.scale(0.5), 1.0);
    }

    /// Toutes les frames d'animation référencées existent (pas seulement la
    /// première) et l'ordre suit `assets/minecraft/particles/*.json`.
    #[test]
    fn toutes_les_frames_animees_existent() {
        let dir = std::path::Path::new("assets/minecraft/textures/particle");
        let kinds = [
            ParticleKind::Explosion,
            ParticleKind::Smoke,
            ParticleKind::LargeSmoke,
            ParticleKind::Snowflake,
            ParticleKind::Soul,
            ParticleKind::SculkSoul,
            ParticleKind::Totem,
            ParticleKind::DragonBreath,
        ];
        for kind in kinds {
            let frames = kind_texture_frames(kind);
            assert!(frames.len() >= 2, "{kind:?} devrait être animé");
            for name in frames {
                let path = dir.join(format!("{name}.png"));
                assert!(path.is_file(), "frame manquante pour {kind:?} : {name}");
            }
        }
        // Ordres Vanilla (particles/*.json).
        assert_eq!(kind_texture_frames(ParticleKind::Smoke)[0], "generic_7");
        assert_eq!(kind_texture_frames(ParticleKind::Smoke)[7], "generic_0");
        assert_eq!(kind_texture_frames(ParticleKind::Totem)[0], "glitter_7");
        assert_eq!(kind_texture_frames(ParticleKind::Explosion).len(), 16);
        assert_eq!(kind_texture_frames(ParticleKind::Soul).len(), 11);

        // `pickSprite` : `splash_0..3` et `big_smoke_0..11` (une frame tirée à
        // la naissance, toutes présentes dans l'atlas).
        for (kind, expected) in [
            (ParticleKind::Splash, "splash_0"),
            (ParticleKind::CampfireSmoke, "big_smoke_0"),
            (ParticleKind::CampfireSignalSmoke, "big_smoke_0"),
        ] {
            assert!(kind_picks_random_sprite(kind), "{kind:?} doit tirer une frame");
            let frames = kind_texture_frames(kind);
            assert_eq!(frames[0], expected);
            assert!(frames.len() > 1, "{kind:?} doit avoir plusieurs frames");
            for name in frames {
                let path = dir.join(format!("{name}.png"));
                assert!(path.is_file(), "frame manquante pour {kind:?} : {name}");
            }
        }
        assert_eq!(kind_texture_frames(ParticleKind::Splash).len(), 4);
        assert_eq!(kind_texture_frames(ParticleKind::CampfireSmoke).len(), 12);
        assert_eq!(kind_texture_frames(ParticleKind::CampfireSignalSmoke).len(), 12);
        // Les frames tirées couvrent bien [0, len) pour une même graine.
        let mut seen = std::collections::HashSet::new();
        let mut ps = ParticleSystem::new(7);
        ps.spawn(ParticleKind::CampfireSmoke, v(0.0, 0.0, 0.0), 100, 0.0, 0.0);
        for p in ps.iter() {
            assert!((p.sprite as usize) < 12);
            seen.insert(p.sprite);
        }
        assert!(seen.len() > 1, "pickSprite doit varier les frames");
    }

    #[test]
    fn damage_indicator_spawns_and_expires() {
        assert_eq!(kind_texture_name(ParticleKind::DamageIndicator), "damage");
        let mut ps = ParticleSystem::new(11);
        ps.spawn(
            ParticleKind::DamageIndicator,
            v(3.0, 64.0, 3.0),
            6,
            0.4,
            0.05,
        );
        assert_eq!(ps.len(), 6);
        for p in ps.iter() {
            assert_eq!(p.kind, ParticleKind::DamageIndicator);
            // `DamageIndicatorProvider` : `setLifetime(20)`, sprite rouge ;
            // couleur héritée de `CritParticle` (gris `r·0.3+0.6`).
            assert_eq!(p.max_age, 20);
            assert_eq!(p.gravity, 0.5);
            assert_eq!(p.friction, 0.7);
            assert!((0.6..=0.9).contains(&p.color[0]));
            assert_eq!(p.color[0], p.color[1]);
            assert_eq!(p.color[1], p.color[2]);
            assert_eq!(p.color[3], 1.0);
        }
        // Durée de vie de 20 ticks : plus rien après 21 ticks.
        ps.tick(21);
        ps.retain_alive();
        assert!(ps.is_empty());
    }

    /// Tailles totales dérivées du `quadSize` Java (`2 × quadSize`).
    #[test]
    fn tailles_de_quad_vanilla() {
        let default = kind_spec(ParticleKind::Flame);
        assert_eq!(default.size, (0.2, 0.4)); // 2 × [0.1, 0.2]
        assert_eq!(kind_spec(ParticleKind::BlockDust { block_id: 1 }).size, (0.1, 0.2));
        assert_eq!(kind_spec(ParticleKind::Smoke).size, (0.15, 0.3)); // ×0.75
        assert_eq!(kind_spec(ParticleKind::LargeSmoke).size, (0.375, 0.75)); // ×0.75×2.5
        assert_eq!(kind_spec(ParticleKind::CampfireSmoke).size, (0.6, 1.2)); // ×3
        assert_eq!(kind_spec(ParticleKind::Portal).size, (0.1, 0.14));
        assert_eq!(kind_spec(ParticleKind::Enchantment).size, (0.04, 0.14));
        assert_eq!(kind_spec(ParticleKind::Snowflake).size, (0.2, 0.4));

        // Le quad Rust va de -0.5 à +0.5 : une taille de 0.2..0.4 donne bien
        // une demi-largeur de 0.1..0.2, identique à `quadSize`.
        for kind in [
            ParticleKind::Flame,
            ParticleKind::Splash,
            ParticleKind::Rain,
            ParticleKind::Snowflake,
        ] {
            let mut ps = ParticleSystem::new(3);
            ps.spawn(kind, v(0.0, 0.0, 0.0), 16, 0.0, 0.0);
            for p in ps.iter() {
                let half = p.size * 0.5;
                assert!((0.1..=0.2).contains(&half), "demi-largeur = {half}");
            }
        }
    }

    /// Gravité/friction issues des classes Java (accélération = 0.04·gravity).
    #[test]
    fn gravite_et_friction_vanilla() {
        // `Particle.tick` : 0.04·gravity.
        let cases = [
            (ParticleKind::BlockDust { block_id: 1 }, 1.0, 0.98),
            (ParticleKind::CriticalHit, 0.5, 0.7),
            (ParticleKind::Smoke, -0.1, 0.96),
            (ParticleKind::Lava, 0.75, 0.999),
            (ParticleKind::Snowflake, 0.225, 1.0),
            (ParticleKind::Note, 0.0, 0.66),
            (ParticleKind::Heart, 0.0, 0.86),
            (ParticleKind::Flame, 0.0, 0.96),
            (ParticleKind::Ash, 0.1, 0.96),
            (ParticleKind::Totem, 0.0, 0.6),
        ];
        for (kind, gravity, friction) in cases {
            let spec = kind_spec(kind);
            assert_eq!(spec.gravity, gravity, "{kind:?}");
            assert_eq!(spec.friction, friction, "{kind:?}");
        }

        // `WaterDropParticle`/`SplashParticle` appliquent `gravity` directement :
        // l'accélération équivalente est 0.06 et 0.04 bloc/tick².
        assert!((0.04 * kind_spec(ParticleKind::Rain).gravity - 0.06).abs() < 1e-6);
        assert!((0.04 * kind_spec(ParticleKind::Splash).gravity - 0.04).abs() < 1e-6);
        // `BubbleParticle` : `yd += 0.002` par tick.
        assert!((0.04 * kind_spec(ParticleKind::Bubble).gravity - (-0.002)).abs() < 1e-6);

        // Vérification dynamique d'un tick de pluie : vy = -0.06 · friction.
        let mut ps = ParticleSystem::new(4);
        ps.spawn(ParticleKind::Rain, v(0.0, 100.0, 0.0), 1, 0.0, 0.0);
        ps.tick(1);
        let p = ps.iter().next().unwrap();
        assert!((p.velocity.y + 0.06 * 0.98).abs() < 1e-6, "vy = {}", p.velocity.y);
    }

    /// Textures/mapping conformes à `assets/minecraft/particles/*.json`.
    #[test]
    fn textures_vanilla_et_animation() {
        assert_eq!(kind_texture_name(ParticleKind::Smoke), "generic_7");
        assert_eq!(kind_texture_name(ParticleKind::LargeSmoke), "generic_7");
        assert_eq!(kind_texture_name(ParticleKind::Portal), "generic_0");
        assert_eq!(kind_texture_name(ParticleKind::HappyVillager), "glint");
        assert_eq!(kind_texture_name(ParticleKind::Enchantment), "sga_a");
        assert_eq!(kind_texture_name(ParticleKind::DrippingWater), "drip_hang");
        assert_eq!(kind_texture_name(ParticleKind::Snowflake), "generic_7");
        assert_eq!(kind_texture_name(ParticleKind::Ash), "generic_0");
        assert_eq!(kind_texture_name(ParticleKind::WaxOn), "glow");
        assert_eq!(kind_texture_name(ParticleKind::WaxOff), "glow");
        assert_eq!(kind_texture_name(ParticleKind::ElectricSpark), "glow");
        assert_eq!(kind_texture_name(ParticleKind::DragonBreath), "generic_5");
        assert_eq!(kind_texture_name(ParticleKind::Totem), "glitter_7");

        // Animation par âge : smoke 7→0, explosion 0→15, soul 0→10.
        assert_eq!(
            kind_texture_name_at(ParticleKind::Smoke, 0.0),
            "generic_7"
        );
        // `SpriteSet.get(age, lifetime)` : `floor(age01 · (len − 1))`.
        assert_eq!(
            kind_texture_name_at(ParticleKind::Smoke, 1.0),
            "generic_0"
        );
        assert_eq!(
            kind_texture_name_at(ParticleKind::Smoke, 0.5),
            "generic_4"
        );
        assert_eq!(
            kind_texture_name_at(ParticleKind::Explosion, 1.0),
            "explosion_15"
        );
        assert_eq!(
            kind_texture_name_at(ParticleKind::Soul, 1.0),
            "soul_10"
        );
        assert_eq!(
            kind_texture_name_at(ParticleKind::DragonBreath, 1.0),
            "generic_7"
        );

        // `ExplosionEmitter` est NoRender : aucune instance GPU.
        let mut ps = ParticleSystem::new(2);
        ps.spawn(ParticleKind::ExplosionEmitter, v(0.0, 0.0, 0.0), 8, 0.0, 0.0);
        assert_eq!(ps.len(), 8);
        assert!(ps.render_data().is_empty());
    }

    /// Fondu d'alpha du feu de camp (60 derniers ticks, -0.015/tick).
    #[test]
    fn fondu_alpha_feu_de_camp() {
        let mut p = manual_particle(ParticleKind::CampfireSmoke, v(0.0, 0.0, 0.0));
        p.max_age = 100;
        p.color[3] = 0.9;
        assert!((render_alpha(&p) - 0.9).abs() < 1e-6);
        p.age = 39; // avant lifetime - 60
        assert!((render_alpha(&p) - 0.9).abs() < 1e-6);
        p.age = 40; // premier tick de fondu (age incrémenté)
        assert!((render_alpha(&p) - (0.9 - 0.015)).abs() < 1e-6);
        p.age = 50; // 11 ticks de fondu
        assert!((render_alpha(&p) - (0.9 - 11.0 * 0.015)).abs() < 1e-6);
        p.age = 99; // 60 ticks : alpha nul (à la tolérance f32 près)
        assert!(render_alpha(&p).abs() < 1e-6);

        // Aucun autre type ne subit ce fondu inventé auparavant.
        let mut smoke = manual_particle(ParticleKind::Smoke, v(0.0, 0.0, 0.0));
        smoke.age = 99;
        assert_eq!(render_alpha(&smoke), smoke.color[3]);
    }

    /// `CampfireSmokeParticle.tick` : dérive horizontale bornée
    /// `|Δvx|,|Δvz| ≤ 1/5000` par tick, gravité directe `3e-6` (sans le
    /// facteur 0,04 générique) et aucune friction (vitesse conservée).
    #[test]
    fn fumee_feu_de_camp_derive_gravite_directe_sans_friction() {
        let mut ps = ParticleSystem::new(0x1234_5678);
        ps.spawn_with_velocity(
            ParticleKind::CampfireSmoke,
            v(0.0, 64.0, 0.0),
            v(0.0, 0.07, 0.0),
        );
        let initial = ps.particles[0].velocity;
        ps.tick(1);
        let after = ps.particles[0].velocity;
        let dx = after.x - initial.x;
        let dz = after.z - initial.z;
        assert!(dx != 0.0 || dz != 0.0, "la dérive x/z est appliquée");
        assert!(dx.abs() <= 1.0 / 5000.0 + 1e-9, "Δvx={dx}");
        assert!(dz.abs() <= 1.0 / 5000.0 + 1e-9, "Δvz={dz}");
        assert!(
            ((initial.y - after.y) - 3.0e-6).abs() < 1e-7,
            "gravité directe 3e-6, obtenu {}",
            initial.y - after.y
        );
        // Sans friction : la composante y ne subit pas ×0,96.
        assert!((after.y - (0.07 - 3.0e-6)).abs() < 1e-6);
        // 60 ticks : la dérive reste bornée à 60/5000 et la vitesse y à 60·3e-6.
        let before_60 = ps.particles[0].velocity;
        ps.tick(59);
        let after_60 = ps.particles[0].velocity;
        assert!((after_60.x - before_60.x).abs() <= 59.0 / 5000.0 + 1e-6);
        assert!((after_60.y - before_60.y + 59.0 * 3.0e-6).abs() < 1e-6);
        // Le signal suit le même tick (même géométrie, seule la durée diffère).
        let mut signal = ParticleSystem::new(0x1234_5678);
        signal.spawn_with_velocity(
            ParticleKind::CampfireSignalSmoke,
            v(0.0, 64.0, 0.0),
            v(0.0, 0.07, 0.0),
        );
        signal.tick(1);
        assert_eq!(signal.particles[0].velocity, after);
    }

    /// Totem : `TrackingEmitter` déterministe (même graine → mêmes particules),
    /// 30 ticks × 16 essais rejetés hors sphère, vitesse `(d0, d1+0.2, d2)`.
    #[test]
    fn totem_activation_deterministe() {
        let mut a = ParticleSystem::new(0x1234_5678);
        let mut b = ParticleSystem::new(0x1234_5678);
        let pos = v(10.0, 64.0, -3.0);
        a.spawn_totem_activation(pos);
        b.spawn_totem_activation(pos);

        assert_eq!(a.len(), b.len());
        assert!(a.len() > 0, "le totem doit émettre des particules");
        // 30 × 16 = 480 essais au plus ; le rejet sphérique en garde ~52 %.
        assert!(a.len() <= 480);
        assert!(a.len() > 200, "{} particules", a.len());
        for (pa, pb) in a.iter().zip(b.iter()) {
            assert_eq!(pa.kind, ParticleKind::Totem);
            assert_eq!(pa.position, pb.position);
            assert_eq!(pa.velocity, pb.velocity);
            assert_eq!(pa.max_age, pb.max_age);
            assert!((60..=71).contains(&pa.max_age), "60 + nextInt(12)");
            assert_eq!(pa.friction, 0.6);
            // `quadSize *= 0.75` : largeur totale 0.15..0.3 (Vanilla).
            assert!((0.15..=0.3).contains(&pa.size), "size = {}", pa.size);
        }
    }

    #[test]
    fn corrupted_particles_are_removed() {
        let mut ps = ParticleSystem::new(9);
        let mut nan = manual_particle(ParticleKind::Smoke, v(f32::NAN, 0.0, 0.0));
        nan.max_age = 50;
        ps.particles.push(nan);
        ps.particles
            .push(manual_particle(ParticleKind::Smoke, v(0.0, 0.0, 0.0)));
        ps.retain_alive();
        assert_eq!(ps.len(), 1);
    }

    /// `NoteParticle` : couleur exacte de `NoteBlock.triggerEvent`
    /// (`sin(note/24·2π)`), durée 6, vitesse `(note/24, 0, 0)`.
    #[test]
    fn note_particle_couleur_et_vitesse() {
        let mut ps = ParticleSystem::new(3);
        ps.spawn_note(v(1.0, 2.0, 3.0), 0, v(0.0, 0.0, 0.0));
        let p = &ps.particles[0];
        assert_eq!(p.kind, ParticleKind::Note);
        assert_eq!(p.max_age, 6);
        assert_eq!(p.size, 0.3);
        assert_eq!(p.velocity, v(0.0, 0.0, 0.0));
        // note 0 -> t = 0 : r = sin(0)·0.65+0.35 = 0.35,
        // g = sin(2π/3)·0.65+0.35 ≈ 0.913,
        // b = sin(4π/3)·0.65+0.35 → négatif, borné à 0.
        assert!((p.color[0] - 0.35).abs() < 1e-5);
        assert!((p.color[1] - (0.35 + 0.65 * (2.0 * std::f32::consts::PI / 3.0).sin())).abs() < 1e-5);
        assert_eq!(p.color[2], 0.0);
        assert_eq!(p.color[3], 1.0);

        // note 12 (t = 0.5) : rouge .35, vert 0, bleu ≈ .913.
        let mut ps = ParticleSystem::new(3);
        ps.spawn_note(v(0.0, 0.0, 0.0), 12, v(0.5, 0.0, 0.0));
        let p = &ps.particles[0];
        assert_eq!(p.velocity, v(0.5, 0.0, 0.0));
        assert!((p.color[0] - 0.35).abs() < 1e-5);
        assert_eq!(p.color[1], 0.0);
        assert!((p.color[2] - (0.35 + 0.65 * (std::f32::consts::PI / 3.0).sin())).abs() < 1e-5);
    }

    /// `EXPLOSION_EMITTER` : NoRender pendant 8 ticks, 6 `HugeExplosion` par
    /// tick, puis disparition (48 enfants au total).
    #[test]
    fn explosion_emitter_genere_ses_enfants() {
        let mut ps = ParticleSystem::new(13);
        ps.spawn_explosion(v(4.0, 64.0, 4.0), true);
        assert_eq!(ps.len(), 1);
        assert_eq!(ps.particles[0].kind, ParticleKind::ExplosionEmitter);
        assert!(ps.render_data().is_empty(), "l'émetteur n'est pas rendu");

        ps.tick(1);
        let children = ps
            .particles
            .iter()
            .filter(|p| p.kind == ParticleKind::HugeExplosion)
            .count();
        assert_eq!(children, 6, "6 explosions au premier tick");
        // Les enfants naissent autour du centre, dans un cube ±4.
        for p in ps
            .particles
            .iter()
            .filter(|p| p.kind == ParticleKind::HugeExplosion)
        {
            assert!((p.position.x - 4.0).abs() <= 4.0);
            assert!((p.position.y - 64.0).abs() <= 4.0);
            assert!((p.position.z - 4.0).abs() <= 4.0);
            assert!((6..=9).contains(&p.max_age));
        }

        ps.tick(7);
        assert!(
            ps.particles
                .iter()
                .all(|p| p.kind != ParticleKind::ExplosionEmitter),
            "l'émetteur disparaît après 8 ticks"
        );
        let total_children = ps
            .particles
            .iter()
            .filter(|p| p.kind == ParticleKind::HugeExplosion)
            .count();
        // Certains enfants de 6 ticks ont expiré ; il en reste au moins ceux
        // des derniers ticks.
        assert!(total_children > 0);
        assert!(total_children <= 48);
    }

    /// Explosion directe (`rayon < 2` ou `!interactsWithBlocks`) : une seule
    /// `HugeExplosionParticle`, sans émetteur.
    #[test]
    fn explosion_directe_sans_emetteur() {
        let mut ps = ParticleSystem::new(17);
        ps.spawn_explosion(v(0.0, 0.0, 0.0), false);
        assert_eq!(ps.len(), 1);
        assert_eq!(ps.particles[0].kind, ParticleKind::HugeExplosion);
        assert!((6..=9).contains(&ps.particles[0].max_age));
        assert!(ps.particles[0].size >= 2.0);
    }

    /// `AttackSweepParticle` : durée 4, largeur 2, couleur grise aléatoire.
    #[test]
    fn sweep_attack_particule() {
        let mut ps = ParticleSystem::new(21);
        ps.spawn_sweep_attack(v(1.0, 2.0, 3.0));
        assert_eq!(ps.len(), 1);
        let p = &ps.particles[0];
        assert_eq!(p.kind, ParticleKind::SweepAttack);
        assert_eq!(p.max_age, 4);
        assert_eq!(p.size, 2.0);
        assert_eq!(p.velocity, v(0.0, 0.0, 0.0));
        assert_eq!(p.gravity, 0.0);
        assert!((0.4..=1.0).contains(&p.color[0]));
        assert_eq!(p.color[0], p.color[1]);
        assert_eq!(p.color[1], p.color[2]);
    }

    /// `DustParticle` rouge (`DustParticleOptions.REDSTONE`) : canaux g/b nuls,
    /// friction 0.96, largeur 0.15, durée 8..40.
    #[test]
    fn dust_particle_rouge() {
        let mut ps = ParticleSystem::new(23);
        ps.spawn_dust(v(0.5, 64.0, 0.5), 0xFF0000);
        assert_eq!(ps.len(), 1);
        let p = &ps.particles[0];
        assert_eq!(p.kind, ParticleKind::Dust { rgb: 0xFF0000 });
        assert_eq!(p.friction, 0.96);
        assert_eq!(p.gravity, 0.0);
        assert_eq!(p.size, 0.15);
        assert!((8..=40).contains(&p.max_age));
        assert!(p.color[0] > 0.0 && p.color[0] <= 1.0);
        assert_eq!(p.color[1], 0.0);
        assert_eq!(p.color[2], 0.0);
        assert_eq!(p.color[3], 1.0);
    }

    /// `FALLING_DUST` : couleur `getDustColor` (sable/gravier/sable rouge),
    /// durée 28..144, gravité 0.075, friction 0.98, largeur 0.135..0.27,
    /// sprites `generic_7→0` ; `BrushableBlock` (couleur blanche par défaut).
    #[test]
    fn falling_dust_particle_vanille() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let sand = crate::minecraft_data::id_by_name("sand").unwrap();
        assert_eq!(falling_dust_color(sand), 14_406_560);
        let red_sand = crate::minecraft_data::id_by_name("red_sand").unwrap();
        assert_eq!(falling_dust_color(red_sand), 11_098_145);
        let gravel = crate::minecraft_data::id_by_name("gravel").unwrap();
        assert_eq!(falling_dust_color(gravel), 0x807C7B);
        let egg = crate::minecraft_data::id_by_name("dragon_egg").unwrap();
        assert_eq!(falling_dust_color(egg), 0);
        let suspicious = crate::minecraft_data::id_by_name("suspicious_sand").unwrap();
        assert_eq!(falling_dust_color(suspicious), 0xFFFFFF);
        let powder = crate::minecraft_data::id_by_name("red_concrete_powder").unwrap();
        assert_ne!(falling_dust_color(powder), 0xFFFFFF, "MapColor du béton en poudre");

        let mut ps = ParticleSystem::new(41);
        ps.spawn_falling_dust(sand, v(1.0, 64.0, 2.0), v(0.0, 0.0, 0.0));
        let p = &ps.particles[0];
        assert_eq!(p.kind, ParticleKind::FallingDust { block_id: sand });
        assert_eq!(p.gravity, 0.075);
        assert_eq!(p.friction, 0.98);
        assert!((28..=144).contains(&p.max_age));
        assert!((0.135..=0.27).contains(&p.size));
        assert!((p.color[0] - 0xDB as f32 / 255.0).abs() < 1e-4);
        assert!((p.color[1] - 0xD3 as f32 / 255.0).abs() < 1e-4);
        assert!((p.color[2] - 0xA0 as f32 / 255.0).abs() < 1e-4);
        assert_eq!(kind_texture_name(p.kind), "generic_7");
        assert_eq!(kind_texture_frames(p.kind).len(), 8);
    }

    /// `DUST_COLOR_TRANSITION` : `from`/`to` randomisés par canal, friction
    /// 0.96, durée 8..40, et le rendu interpole `from → to` sur
    /// `age / (lifetime + 1)`.
    #[test]
    fn dust_color_transition_interpole_from_vers_to() {
        let mut ps = ParticleSystem::new(42);
        ps.spawn_dust_color_transition(
            v(0.0, 64.0, 0.0),
            v(0.0, 0.02, 0.0),
            0x39D6E0,
            0xFF0000,
        );
        assert_eq!(ps.len(), 1);
        let p = &ps.particles[0];
        let (from, to) = match p.kind {
            ParticleKind::DustColorTransition { from, to } => (from, to),
            other => panic!("DustColorTransition attendu, obtenu {other:?}"),
        };
        assert!(from != 0x39D6E0, "couleurs randomisées par particule");
        assert!(to != 0xFF0000);
        assert_eq!((to >> 16) & 255 > 0, true);
        assert_eq!((to >> 8) & 255, 0);
        assert_eq!(to & 255, 0);
        assert_eq!(p.friction, 0.96);
        assert_eq!(p.gravity, 0.0);
        assert!((8..=40).contains(&p.max_age));
        assert_eq!(p.size, 0.15);
        assert_eq!(kind_texture_name(p.kind), "generic_7");

        // À l'âge 0, la couleur rendue est `from` ; à mi-vie, entre les deux.
        let d0 = ps.render_data();
        let c0 = d0[0].color;
        assert_eq!(c0[0], ((from >> 16) & 255) as f32 / 255.0);
        assert_eq!(c0[2], (from & 255) as f32 / 255.0);
        ps.particles[0].age = ps.particles[0].max_age / 2;
        let d1 = ps.render_data();
        let c1 = d1[0].color;
        let from_r = ((from >> 16) & 255) as f32 / 255.0;
        let to_r = ((to >> 16) & 255) as f32 / 255.0;
        assert!(
            (c1[0] > from_r.min(to_r) || c1[0] > 0.0) && c1[0] >= from_r.min(to_r),
            "rouge interpolé"
        );
        // `from` a du bleu, `to` n'en a pas : le bleu descend.
        let from_b = (from & 255) as f32 / 255.0;
        assert!(c1[2] < from_b, "bleu décroît vers 0");
    }

    /// `BreakingItemParticle` : éclat d'item avec icône/cellule 4×4, gravité
    /// 1.0, friction 0.98, largeur 0.1..0.2, durée 4..40.
    #[test]
    fn item_particle_vanille() {
        let mut ps = ParticleSystem::new(29);
        let pos = v(1.0, 2.0, 3.0);
        let vel = v(0.1, 0.2, -0.1);
        ps.spawn_item_particle(264, pos, vel); // diamond
        assert_eq!(ps.len(), 1);
        let p = &ps.particles[0];
        match p.kind {
            ParticleKind::Item { item_id, u, v } => {
                assert_eq!(item_id, 264);
                assert!(u <= 3 && v <= 3);
            }
            other => panic!("Item attendu, obtenu {other:?}"),
        }
        assert_eq!(p.position, pos);
        assert_eq!(p.velocity, vel);
        assert_eq!(p.gravity, 1.0);
        assert_eq!(p.friction, 0.98);
        assert!((0.1..=0.2).contains(&p.size));
        assert!((4..=40).contains(&p.max_age));
        assert_eq!(p.color, [1.0, 1.0, 1.0, 1.0]);
        // La cellule 4×4 est déterministe pour une graine.
        let mut same = ParticleSystem::new(29);
        same.spawn_item_particle(264, pos, vel);
        assert_eq!(p.kind, same.particles[0].kind);
        assert_eq!(p.max_age, same.particles[0].max_age);
        assert_eq!(p.size, same.particles[0].size);
    }

    /// Une icône d'item est découpée en 4×4 cellules (`getU0..getV1`).
    #[test]
    fn item_uv_subcellules() {
        let (min, max) = item_uv_subrect([0.25, 0.5], [0.5, 0.75], 1, 2);
        assert!((min[0] - 0.3125).abs() < 1e-6);
        assert!((max[0] - 0.375).abs() < 1e-6);
        assert!((min[1] - 0.625).abs() < 1e-6);
        assert!((max[1] - 0.6875).abs() < 1e-6);
        // Bornes : une cellule invalide est écrêtée à 3.
        let clamped = item_uv_subrect([0.0, 0.0], [1.0, 1.0], 9, 9);
        assert!((clamped.0[0] - 0.75).abs() < 1e-6);
        assert!((clamped.1[0] - 1.0).abs() < 1e-6);
    }

    /// L'icône d'item vient de l'atlas dynamique (`minecraft_textures_*`),
    /// pas de l'atlas `textures/particle`.
    #[test]
    fn item_particle_texture_par_item() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let diamond = crate::minecraft_data::item_id_by_name("diamond").unwrap() as u16;
        let key = crate::minecraft_data::item_icon(diamond);
        assert!(key.starts_with("minecraft_textures_"), "{key}");
        assert!(crate::minecraft_data::item_has_icon_texture(diamond));
        let sword = crate::minecraft_data::item_id_by_name("diamond_sword").unwrap() as u16;
        assert_ne!(
            crate::minecraft_data::item_icon(sword),
            crate::minecraft_data::item_icon(diamond),
            "chaque item garde son icône"
        );
        // Le sprite de repli de `kind_texture_frames(Item)` existe.
        assert!(
            std::path::Path::new("assets/minecraft/textures/particle/generic_0.png").is_file()
        );
    }

    /// `VibrationSignalParticle` : trajet paramétrique vers la cible, durée
    /// d'arrivée, fréquence conservée, sprite `vibration`.
    #[test]
    fn vibration_signal_travels_to_target() {
        let mut ps = ParticleSystem::new(7);
        let from = v(1.0, 2.0, 3.0);
        let to = v(5.0, 2.0, 3.0);
        ps.spawn_vibration(from, to, 4, 9);
        assert_eq!(ps.vibrations.len(), 1);
        assert_eq!(ps.vibrations[0].frequency, 9);
        assert_eq!(ps.vibrations[0].max_age, 4);
        assert_eq!(kind_texture_name(ParticleKind::Vibration), "vibration");

        let mut previous = from;
        for _ in 0..3 {
            ps.tick(1);
            let signal = &ps.vibrations[0];
            assert!(signal.position.x > previous.x, "avance vers le capteur");
            assert!(signal.position.x <= to.x);
            previous = signal.position;
        }
        // 4e tick : arrivée, puis retrait (`age >= lifetime`).
        ps.tick(1);
        assert!(ps.vibrations.is_empty());
        assert!(
            ps.render_data()
                .iter()
                .all(|p| p.kind != ParticleKind::Vibration)
        );
        // La particule est visible pendant le trajet dans `render_data`.
        let mut ps = ParticleSystem::new(7);
        ps.spawn_vibration(from, to, 4, 1);
        ps.tick(1);
        assert!(ps
            .render_data()
            .iter()
            .any(|p| p.kind == ParticleKind::Vibration && (p.size - 0.6).abs() < 1e-6));
    }

    // ── Feux d'artifice (`FireworkParticles`) ───────────────────────────────

    fn firework_explosion_test(
        shape: FireworkShape,
        colors: Vec<i32>,
        fade: Vec<i32>,
        trail: bool,
        flicker: bool,
    ) -> FireworkExplosion {
        FireworkExplosion::new(shape, colors, fade, trail, flicker)
    }

    #[test]
    fn feu_artifice_formes_et_couleurs() {
        let colors = vec![0x112233, 0x445566];
        let fade = vec![0x778899];
        let fireworks = Fireworks::new(
            0,
            vec![
                firework_explosion_test(FireworkShape::SmallBall, colors.clone(), fade.clone(), true, true),
                firework_explosion_test(FireworkShape::LargeBall, colors.clone(), fade.clone(), false, false),
                firework_explosion_test(FireworkShape::Star, colors.clone(), fade.clone(), false, false),
                firework_explosion_test(FireworkShape::Creeper, colors.clone(), fade.clone(), false, false),
                firework_explosion_test(FireworkShape::Burst, colors.clone(), fade.clone(), false, false),
            ],
        );
        let mut ps = ParticleSystem::new(123);
        ps.spawn_firework_explosion(
            Vector3::new(1.0, 2.0, 3.0),
            Vector3::new(0.0, 0.3, 0.0),
            &fireworks,
        );
        // Une étincelle au moins par forme + le FLASH de chaque forme.
        let sparks: Vec<&Particle> = ps
            .particles
            .iter()
            .filter(|p| matches!(p.kind, ParticleKind::Firework { .. }))
            .collect();
        let flash = ps
            .particles
            .iter()
            .filter(|p| p.kind == ParticleKind::FireworkFlash)
            .count();
        assert!(!sparks.is_empty());
        assert_eq!(flash, fireworks.explosions.len());
        // Toutes les couleurs principales viennent de `Colors`.
        for p in &sparks {
            let rgb = ((p.color[0] * 255.0).round() as i32) << 16
                | ((p.color[1] * 255.0).round() as i32) << 8
                | (p.color[2] * 255.0).round() as i32;
            assert!(colors.contains(&rgb), "couleur {rgb:#x}");
        }
        // `Trail` et `Flicker` sont portés par la particule (NBT).
        assert!(sparks.iter().any(|p| matches!(
            p.kind,
            ParticleKind::Firework { trail: true, flicker: true, fade: Some(0x778899) }
        )));
        // `Burst` = 70 étincelles exactement (createParticleBurst).
        let mut burst_only = ParticleSystem::new(7);
        burst_only.spawn_firework_explosion(
            Vector3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 0.0),
            &Fireworks::new(
                0,
                vec![firework_explosion_test(
                    FireworkShape::Burst,
                    vec![0xFFFFFF],
                    vec![],
                    false,
                    false,
                )],
            ),
        );
        assert_eq!(burst_only.particles.len(), 71, "70 + FLASH");
    }

    #[test]
    fn feu_artifice_trainee_fondu_et_determinisme() {
        let fireworks = Fireworks::new(
            0,
            vec![firework_explosion_test(
                FireworkShape::LargeBall,
                vec![0xFF0000],
                vec![0x0000FF],
                true,
                false,
            )],
        );
        let run = || {
            let mut ps = ParticleSystem::new(99);
            ps.spawn_firework_explosion(
                Vector3::new(0.0, 64.0, 0.0),
                Vector3::new(0.0, 0.2, 0.0),
                &fireworks,
            );
            ps
        };
        let a = run();
        let b = run();
        assert_eq!(a.particles, b.particles, "déterminisme à graine égale");

        let mut ps = run();
        let before = ps.particles.len();
        // La traînée ajoute des enfants (`age = lifetime/2`) au fil des ticks.
        ps.tick(6);
        assert!(ps.particles.len() > before, "étincelles de traînée");
        assert!(ps.particles.iter().any(|p| matches!(
            p.kind,
            ParticleKind::Firework { trail: true, .. }
        ) && p.age >= p.max_age / 2));
        // Le FLASH dure 4 ticks et disparaît (retiré par `retain_alive`).
        ps.tick(10);
        assert!(
            ps.particles
                .iter()
                .all(|p| p.kind != ParticleKind::FireworkFlash),
            "FlashParticle lifetime 4"
        );
        // `FadeColors` : la couleur converge vers le bleu après la moitié.
        let mut ps = run();
        ps.tick(40);
        let spark = ps
            .particles
            .iter()
            .find(|p| matches!(p.kind, ParticleKind::Firework { .. }))
            .expect("étincelle vivante");
        assert!(spark.color[2] > 0.2, "fondu vers FadeColors (bleu)");
        assert_eq!(kind_texture_name(ParticleKind::Firework { trail: false, flicker: false, fade: None }), "spark_7");
        assert_eq!(kind_texture_name(ParticleKind::FireworkFlash), "flash");
    }

    /// Les tampons scratch de `tick` (gouttes filles et enfants d'explosion)
    /// sont réutilisés d'un tick à l'autre au lieu d'être alloués à chaque tick.
    #[test]
    fn tick_reutilise_les_tampons_scratch() {
        assert!(crate::minecraft_data::init());
        let stone = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("stone").unwrap(),
        );
        let world = std::sync::Arc::new(std::sync::Mutex::new(
            crate::world::world::World::with_seed(7),
        ));
        {
            let mut chunk = crate::world::chunk::Chunk::new(0, 0);
            chunk.set_state(5, 200, 5, stone);
            world.lock().unwrap().chunks.insert(
                (0, 0),
                std::sync::Arc::new(std::sync::Mutex::new(chunk)),
            );
        }
        bind_world(&world);
        let mut ps = ParticleSystem::new(7);
        ps.spawn_with_velocity(
            ParticleKind::DrippingDripstoneWater,
            v(0.0, 80.0, 0.0),
            v(0.0, 0.0, 0.0),
        );
        ps.spawn_with_velocity(
            ParticleKind::FallingDripstoneWater,
            v(5.5, 201.05, 5.5),
            v(0.0, -0.2, 0.0),
        );
        ps.spawn_with_velocity(
            ParticleKind::ExplosionEmitter,
            v(0.0, 70.0, 0.0),
            v(0.0, 0.0, 0.0),
        );
        // 40 ticks : la goutte suspendue expire (relâche un `Falling*`), la
        // goutte tombante atteint le sol (son local) et l'émetteur produit ses
        // enfants 8 ticks durant.
        for _ in 0..40 {
            ps.tick(1);
        }
        let caps = (
            ps.explosion_children_scratch.capacity(),
            ps.drip_spawns_scratch.capacity(),
            ps.drip_sounds_scratch.capacity(),
        );
        assert!(caps.0 >= 6, "6 enfants par tick : capacité {} ", caps.0);
        assert!(caps.1 >= 1, "capacité gouttes filles {}", caps.1);
        assert!(caps.2 >= 1, "capacité sons {}", caps.2);
        let _ = ps.take_sounds();
        for _ in 0..40 {
            ps.tick(1);
        }
        assert_eq!(
            (
                ps.explosion_children_scratch.capacity(),
                ps.drip_spawns_scratch.capacity(),
                ps.drip_sounds_scratch.capacity(),
            ),
            caps,
            "aucune réallocation après le premier passage"
        );
        assert!(ps.drip_spawns_scratch.is_empty());
        assert!(ps.drip_sounds_scratch.is_empty());
        assert!(ps.explosion_children_scratch.is_empty());
    }

    /// **Mesure reproductible** (`#[ignore]`) : résolution UV des particules,
    /// table SipHash par défaut contre `FastUvMap` (`ChunkHasher`) sur les
    /// noms de sprites Vanilla, 2 000 000 de recherches.
    /// `cargo test --bin minecraft_rs --profile test bench_particle_uv_map -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_particle_uv_map() {
        let names: Vec<String> = (0..8)
            .map(|i| format!("generic_{i}"))
            .chain((0..16).map(|i| format!("explosion_{i}")))
            .chain((0..26).map(|i| format!("sga_{}", (b'a' + i) as char)))
            .chain((0..12).map(|i| format!("cherry_{i}")))
            .chain((0..11).map(|i| format!("sculk_soul_{i}")))
            .chain((0..16).map(|i| format!("sonic_boom_{i}")))
            .chain(["flame", "lava", "note", "heart", "glint", "splash_0", "bubble"].map(String::from))
            .collect();
        let lookups: Vec<&str> = (0..2_000_000usize)
            .map(|i| names[i % names.len()].as_str())
            .collect();
        let build_slow = || -> HashMap<String, ([f32; 2], [f32; 2])> {
            names
                .iter()
                .enumerate()
                .map(|(i, n)| (n.clone(), ([i as f32 * 0.001, 0.0], [0.01, 0.01])))
                .collect()
        };
        let build_fast = || -> FastUvMap {
            names
                .iter()
                .enumerate()
                .map(|(i, n)| (n.clone(), ([i as f32 * 0.001, 0.0], [0.01, 0.01])))
                .collect()
        };
        let slow = build_slow();
        let fast = build_fast();
        let run_slow = || -> usize {
            let mut acc = 0usize;
            for name in &lookups {
                if let Some((a, _)) = slow.get(*name) {
                    acc = acc.wrapping_add(a[0] as usize);
                }
            }
            std::hint::black_box(acc)
        };
        let run_fast = || -> usize {
            let mut acc = 0usize;
            for name in &lookups {
                if let Some((a, _)) = fast.get(*name) {
                    acc = acc.wrapping_add(a[0] as usize);
                }
            }
            std::hint::black_box(acc)
        };
        let _ = (run_slow(), run_fast());
        let mut old = f64::MAX;
        let mut new = f64::MAX;
        for _ in 0..3 {
            let t = std::time::Instant::now();
            let a = run_slow();
            old = old.min(t.elapsed().as_secs_f64() * 1000.0);
            let t = std::time::Instant::now();
            let b = run_fast();
            new = new.min(t.elapsed().as_secs_f64() * 1000.0);
            std::hint::black_box((a, b));
        }
        println!(
            "particle uv map (2M lookups) : SipHash {old:.2} ms → ChunkHasher {new:.2} ms (×{:.2})",
            old / new.max(1e-9)
        );
        assert!(new < old);
    }

    /// **Mesure reproductible** (`#[ignore]`) : coût d'un tick + extraction de
    /// rendu sur 8 000 particules stables pendant 60 frames simulées.
    /// `cargo test --bin minecraft_rs --profile test bench_particules_tick_et_render -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_particules_tick_et_render() {
        let build = || {
            let mut ps = ParticleSystem::new(42);
            for i in 0..8000usize {
                let kind = if i % 80 == 0 {
                    ParticleKind::Firework { trail: true, flicker: true, fade: Some(0x112233) }
                } else if i % 3 == 0 {
                    ParticleKind::Smoke
                } else {
                    ParticleKind::Flame
                };
                ps.particles.push(Particle {
                    kind,
                    position: v(0.0, 64.0, 0.0),
                    start: v(0.0, 64.0, 0.0),
                    velocity: Vector3::new(0.01, 0.02, -0.01),
                    age: 0,
                    max_age: 1000,
                    size: 0.2,
                    color: [1.0, 1.0, 1.0, 1.0],
                    gravity: if i % 80 == 0 { 0.0 } else { 0.1 },
                    friction: 0.98,
                    sprite: 0,
                    roll: 0.0,
                    spin: 0.0,
                    spin_accel: 0.0,
                    particle_random: 0.0,
                    on_ground: false,
                    stopped_by_collision: false,
                });
            }
            ps
        };
        let mut best_tick = std::time::Duration::MAX;
        let mut best_render = std::time::Duration::MAX;
        let mut best_reuse = std::time::Duration::MAX;
        let mut total = 0usize;
        for _ in 0..3 {
            let mut ps = build();
            let t0 = std::time::Instant::now();
            for _ in 0..60 {
                ps.tick(1);
            }
            let tick = t0.elapsed();
            let t1 = std::time::Instant::now();
            for _ in 0..60 {
                total += ps.render_data().len();
            }
            let render = t1.elapsed();
            let mut scratch = Vec::new();
            let t2 = std::time::Instant::now();
            for _ in 0..60 {
                ps.render_data_into(&mut scratch);
                total += scratch.len();
            }
            let reuse = t2.elapsed();
            if tick < best_tick { best_tick = tick; }
            if render < best_render { best_render = render; }
            if reuse < best_reuse { best_reuse = reuse; }
        }
        eprintln!(
            "particules 8000 × 60 frames : tick {:?} ({:.3} ms/frame), render_data {:?} ({:.3} ms/frame), render_data_into {:?} ({:.3} ms/frame), total {total}",
            best_tick,
            best_tick.as_secs_f64() * 1000.0 / 60.0,
            best_render,
            best_render.as_secs_f64() * 1000.0 / 60.0,
            best_reuse,
            best_reuse.as_secs_f64() * 1000.0 / 60.0,
        );
    }
    /// Chaîne `DripParticle` : les gouttes suspendues (eau, dripstone eau/lave,
    /// miel, larme d'obsidienne) relâchent leur enfant `FALLING_*` à
    /// expiration, et la goutte de lave refroidit sa couleur au fil des ticks.
    #[test]
    fn gouttes_suspendues_relachent_leur_enfant_tombant() {
        use ParticleKind::*;
        let cases = [
            (DrippingWater, FallingWater, 40),
            (DrippingDripstoneWater, FallingDripstoneWater, 40),
            (DrippingDripstoneLava, FallingDripstoneLava, 40),
            (DrippingLava, FallingLava, 40),
            (DrippingHoney, FallingHoney, 100),
            (DrippingObsidianTear, FallingObsidianTear, 100),
        ];
        for (hang, falling, lifetime) in cases {
            let mut ps = ParticleSystem::new(7);
            ps.spawn_with_velocity(hang, v(0.0, 64.0, 0.0), v(0.0, 0.0, 0.0));
            assert_eq!(ps.particles[0].max_age, lifetime);
            ps.tick((lifetime - 1) as u32);
            assert!(
                ps.particles.iter().any(|p| p.kind == hang),
                "{hang:?} encore suspendue avant expiration"
            );
            assert!(ps.particles.iter().all(|p| p.kind != falling));
            ps.tick(1);
            assert!(
                ps.particles.iter().any(|p| p.kind == falling),
                "{hang:?} → {falling:?} à expiration"
            );
            // Le sprite suit le type (drip_hang / drip_fall) et la larme
            // d'obsidienne reste lumineuse (240 = bloc 15, ciel 0).
            assert_eq!(kind_texture_name(hang), "drip_hang");
            assert_eq!(kind_texture_name(falling), "drip_fall");
        }
        // Larme d'obsidienne tombante et au sol : `isGlowing = true`.
        let base = pack_light(12, 9);
        for kind in [FallingObsidianTear, LandingObsidianTear] {
            assert_eq!(particle_light_color(kind, 0.3, base), pack_light(0, 15));
            assert_eq!(kind_texture_name(kind), if kind == FallingObsidianTear {
                "drip_fall"
            } else {
                "drip_land"
            });
        }
        // Refroidissement de la lave : `gCol = 16/(40 - life + 16)`.
        let mut ps = ParticleSystem::new(8);
        ps.spawn_with_velocity(DrippingDripstoneLava, v(0.0, 80.0, 0.0), v(0.0, 0.0, 0.0));
        ps.tick(1);
        let p = ps.iter().next().unwrap();
        assert!((p.color[0] - 1.0).abs() < 1e-6);
        // `life_before = 40` au premier tick : g = 16/16 = 1, b = 4/8 = 0.5.
        assert!((p.color[1] - 1.0).abs() < 1e-4);
        assert!((p.color[2] - 0.5).abs() < 1e-4);
        ps.tick(9);
        let p = ps.iter().next().unwrap();
        // `life_before = 31` au 10e tick : g = 16/25, b = 4/17.
        assert!((p.color[1] - 16.0 / 25.0).abs() < 1e-4);
        assert!((p.color[2] - 4.0 / 17.0).abs() < 1e-4);
    }

    /// `DripParticle` soustrait `gravity` directement : la chute des gouttes
    /// applique bien `0.06` (→ `gravity = 1.5` en convention `0.04·gravity`),
    /// et le miel/larme 0.01.
    #[test]
    fn gravite_directe_des_gouttes_drip() {
        use ParticleKind::*;
        for (kind, accel) in [
            (FallingWater, 0.06),
            (FallingDripstoneWater, 0.06),
            (FallingLava, 0.06),
            (FallingDripstoneLava, 0.06),
            (FallingHoney, 0.01),
            (FallingObsidianTear, 0.01),
            (LandingLava, 0.06),
            (FallingSporeBlossom, 0.005),
            (DrippingWater, 0.0012),
            (DrippingHoney, 0.000_012),
        ] {
            assert!(
                (0.04 * kind_spec(kind).gravity - accel).abs() < 1e-7,
                "{kind:?} : accélération {} au lieu de {accel}",
                0.04 * kind_spec(kind).gravity
            );
        }
        // Un tick de chute : vy = -0.06 × friction 0.98 (sans monde lié).
        let mut ps = ParticleSystem::new(9);
        ps.spawn_with_velocity(FallingDripstoneWater, v(0.0, 64.0, 0.0), v(0.0, 0.0, 0.0));
        ps.tick(1);
        let p = ps.iter().next().unwrap();
        assert!((p.velocity.y + 0.06 * 0.98).abs() < 1e-5, "vy = {}", p.velocity.y);
    }

    /// Une goutte suspendue amortit sa vitesse par 0.02 (`postMoveUpdate`) puis
    /// la friction, contrairement aux particules génériques.
    #[test]
    fn goutte_suspendue_amortit_sa_vitesse_par_0_02() {
        let mut ps = ParticleSystem::new(10);
        ps.spawn_with_velocity(
            ParticleKind::DrippingWater,
            v(0.0, 64.0, 0.0),
            v(1.0, 0.0, 0.0),
        );
        ps.tick(1);
        let p = ps.iter().next().unwrap();
        assert!((p.velocity.x - 1.0 * 0.02 * 0.98).abs() < 1e-6);
    }

    /// `Particle.getLightColor` par défaut : la lumière du bloc est conservée.
    #[test]
    fn eclairage_par_defaut_conserve_la_lumiere_du_monde() {
        let base = pack_light(11, 4);
        for kind in [
            ParticleKind::Smoke,
            ParticleKind::CriticalHit,
            ParticleKind::Note,
            ParticleKind::Soul,
            ParticleKind::DrippingWater,
            ParticleKind::DrippingHoney,
            ParticleKind::BlockBreak { block_id: 3, u: 1, v: 2 },
            ParticleKind::Item { item_id: 1, u: 0, v: 0 },
        ] {
            assert_eq!(particle_light_color(kind, 0.5, base), base);
        }
    }

    /// Surémissions Vanilla : `15728880` (bloc+ciel 15) et `240` (bloc 15 seul).
    #[test]
    fn eclairage_plein_bright_et_240_vanilla() {
        let low = pack_light(0, 0);
        for kind in [
            ParticleKind::HugeExplosion,
            ParticleKind::SweepAttack,
            ParticleKind::EndRod,
            ParticleKind::Firework { trail: false, flicker: false, fade: None },
            ParticleKind::Totem,
        ] {
            assert_eq!(
                particle_light_color(kind, 0.3, low),
                pack_light(15, 15),
                "{kind:?} plein bright"
            );
        }
        for kind in [
            ParticleKind::Shriek,
            ParticleKind::Vibration,
            ParticleKind::SculkSoul,
            ParticleKind::DrippingObsidianTear,
        ] {
            assert_eq!(
                particle_light_color(kind, 0.3, pack_light(12, 9)),
                pack_light(0, 15),
                "{kind:?} = 240"
            );
        }
        // LavaParticle : bloc 15, ciel d'origine conservé.
        assert_eq!(
            particle_light_color(ParticleKind::Lava, 0.5, pack_light(7, 1)),
            pack_light(7, 15)
        );
    }

    /// `FlameParticle` / `GlowParticle` : montée du blocklight avec l'âge.
    #[test]
    fn eclairage_flamme_et_lueur_monte_avec_l_age() {
        let base = pack_light(10, 3);
        for kind in [
            ParticleKind::Flame,
            ParticleKind::SmallFlame,
            ParticleKind::SoulFlame,
            ParticleKind::Glow,
            ParticleKind::WaxOn,
            ParticleKind::WaxOff,
            ParticleKind::ElectricSpark,
        ] {
            assert_eq!(
                particle_light_color(kind, 0.0, base),
                pack_light(10, 3),
                "{kind:?} à l'âge 0"
            );
            // f = 0,5 → +7 niveaux (int(0.5·15·16)/16 = 7).
            assert_eq!(
                particle_light_color(kind, 0.5, base),
                pack_light(10, 10),
                "{kind:?} à mi-vie"
            );
            // Plafonné à 240 → niveau 15, jamais de dépassement.
            assert_eq!(
                particle_light_color(kind, 1.0, base),
                pack_light(10, 15),
                "{kind:?} en fin de vie"
            );
            assert_eq!(
                particle_light_color(kind, 2.0, pack_light(10, 14)),
                pack_light(10, 15)
            );
        }
    }

    /// `PortalParticle` / `EnchantmentTableParticle` : montée du skylight en f⁴.
    #[test]
    fn eclairage_portail_et_table_enchantement_monte_le_ciel() {
        let base = pack_light(4, 9);
        for kind in [
            ParticleKind::Enchantment,
            ParticleKind::Portal,
            ParticleKind::ReversePortal,
        ] {
            assert_eq!(particle_light_color(kind, 0.0, base), base);
            // f = 0,5 → f⁴ = 0,0625 → int(0.0625·240)/16 = 0 niveau ajouté.
            assert_eq!(
                particle_light_color(kind, 0.5, base),
                pack_light(4, 9),
                "{kind:?} à mi-vie"
            );
            // f = 1 → +15 niveaux de ciel, plafonné à 15, bloc inchangé.
            assert_eq!(
                particle_light_color(kind, 1.0, base),
                pack_light(15, 9),
                "{kind:?} en fin de vie"
            );
            assert_eq!(
                particle_light_color(kind, 1.0, pack_light(14, 2)),
                pack_light(15, 2)
            );
        }
    }

    /// Trajectoires paramétriques Vanilla : `PortalParticle`,
    /// `ReversePortalParticle` et `EnchantmentTableParticle`.
    #[test]
    fn trajectoires_parametriques_portail_et_enchantement() {
        // Portal : start = (1, 2, 3), velocity = (4, 5, 6), lifetime 40.
        let mut ps = ParticleSystem::new(1);
        let mut p = manual_particle(ParticleKind::Portal, v(1.0, 2.0, 3.0));
        p.max_age = 40;
        p.velocity = v(4.0, 5.0, 6.0);
        let start = p.start;
        ps.particles.push(p);
        ps.tick(1);
        let p = &ps.particles[0];
        let f = 1.0 / 40.0;
        let f1 = -f + f * f * 2.0;
        let f2 = 1.0 - f1;
        let expected = start + v(4.0, 5.0, 6.0) * f2 + v(0.0, 1.0 - f, 0.0);
        assert!((p.position.x - expected.x).abs() < 1e-5);
        assert!((p.position.y - expected.y).abs() < 1e-5);
        assert!((p.position.z - expected.z).abs() < 1e-5);
        assert_eq!(p.velocity, v(4.0, 5.0, 6.0), "vitesse non amortie");

        // ReversePortal : `position += velocity * f` par tick.
        let mut ps = ParticleSystem::new(2);
        let mut p = manual_particle(ParticleKind::ReversePortal, v(0.0, 1.0, 0.0));
        p.max_age = 60;
        p.velocity = v(0.0, 0.4, 0.0);
        ps.particles.push(p);
        ps.tick(1);
        assert!((ps.particles[0].position.y - (1.0 + 0.4 / 60.0)).abs() < 1e-5);
        ps.tick(1);
        assert!((ps.particles[0].position.y - (1.0 + 0.4 / 60.0 + 0.4 * 2.0 / 60.0)).abs() < 1e-5);
        // Taille `ReversePortalParticle.getQuadSize = quadSize * (1 - t/1.5)`.
        assert_eq!(SizeCurve::ReversePortal.scale(0.0), 1.0);
        assert!((SizeCurve::ReversePortal.scale(0.75) - 0.5).abs() < 1e-5);

        // EnchantmentTable : start + velocity·f − (1-f)⁴·1.2 en Y.
        let mut ps = ParticleSystem::new(3);
        let mut p = manual_particle(ParticleKind::Enchantment, v(2.0, 3.0, 4.0));
        p.max_age = 30;
        p.velocity = v(0.3, 0.6, -0.1);
        let start = p.start;
        ps.particles.push(p);
        ps.tick(2);
        let p = &ps.particles[0];
        let f: f32 = 1.0 - 2.0 / 30.0;
        let drop = (1.0 - f).powi(4) * 1.2;
        assert!((p.position.x - (start.x + 0.3 * f)).abs() < 1e-5);
        assert!((p.position.y - (start.y + 0.6 * f - drop)).abs() < 1e-5);
        assert!((p.position.z - (start.z - 0.1 * f)).abs() < 1e-5);
    }

    /// `CritParticle` assombrit `g`/`b` par tick ; `SnowflakeParticle` ajoute
    /// la traînée `(0.95, 0.9, 0.95)`.
    #[test]
    fn critique_assombrit_et_flocon_traine() {
        let mut ps = ParticleSystem::new(4);
        let mut p = manual_particle(ParticleKind::CriticalHit, v(0.0, 1.0, 0.0));
        p.color = [0.8, 0.8, 0.8, 1.0];
        p.max_age = 10;
        ps.particles.push(p);
        ps.tick(1);
        let p = &ps.particles[0];
        assert!((p.color[0] - 0.8).abs() < 1e-6, "r inchangé");
        assert!((p.color[1] - 0.8 * 0.96).abs() < 1e-6);
        assert!((p.color[2] - 0.8 * 0.9).abs() < 1e-6);

        let mut ps = ParticleSystem::new(5);
        let mut p = manual_particle(ParticleKind::Snowflake, v(0.0, 1.0, 0.0));
        p.velocity = v(1.0, 1.0, 1.0);
        p.gravity = 0.225;
        p.friction = 1.0;
        p.max_age = 20;
        ps.particles.push(p);
        ps.tick(1);
        let p = &ps.particles[0];
        // y : gravité 0.225·0.04 = 0.009 puis ×0.9 ; x/z ×0.95.
        assert!((p.velocity.x - 0.95).abs() < 1e-6);
        assert!((p.velocity.y - (1.0 - 0.009) * 0.9).abs() < 1e-6);
        assert!((p.velocity.z - 0.95).abs() < 1e-6);
    }


    /// `SCULK_CHARGE`/`SCULK_CHARGE_POP`/`SONIC_BOOM`/`EGG_CRACK` : textures
    /// Vanilla, géométrie et lumière fidèles.
    #[test]
    fn particules_sculk_charge_pop_sonic_boom_et_egg_crack() {
        // Frames exactes des JSON `assets/minecraft/particles/*.json`.
        assert_eq!(kind_texture_frames(ParticleKind::SculkCharge { roll_bits: 0 }).len(), 7);
        assert_eq!(kind_texture_name(ParticleKind::SculkChargePop), "sculk_charge_pop_0");
        assert_eq!(kind_texture_name(ParticleKind::SonicBoom), "sonic_boom_0");
        assert_eq!(kind_texture_name(ParticleKind::EggCrack), "glint");
        let dir = std::path::Path::new("assets/minecraft/textures/particle");
        for kind in [
            ParticleKind::SculkCharge { roll_bits: 0 },
            ParticleKind::SculkChargePop,
            ParticleKind::SonicBoom,
            ParticleKind::EggCrack,
        ] {
            for name in kind_texture_frames(kind) {
                assert!(dir.join(format!("{name}.png")).is_file(), "{kind:?} : {name}");
            }
        }

        let mut ps = ParticleSystem::new(3);
        ps.spawn_sculk_charge(
            v(1.0, 2.0, 3.0),
            Vector3::new(0.01, 0.0, 0.0),
            std::f32::consts::FRAC_PI_2,
        );
        let p = &ps.particles[0];
        assert_eq!(
            p.kind,
            ParticleKind::SculkCharge {
                roll_bits: std::f32::consts::FRAC_PI_2.to_bits()
            }
        );
        assert!((0.3..=0.6 + 1e-6).contains(&p.size));
        assert!((8..=19).contains(&p.max_age));
        assert_eq!(p.friction, 0.96);
        assert_eq!(p.gravity, 0.0);
        assert_eq!(particle_light_color(p.kind, 0.2, pack_light(1, 1)), pack_light(0, 15));

        let mut ps = ParticleSystem::new(4);
        ps.spawn_sculk_charge_pop(v(0.0, 0.0, 0.0), Vector3::new(0.0, 0.0, 0.0));
        let p = &ps.particles[0];
        assert_eq!(p.kind, ParticleKind::SculkChargePop);
        assert!((0.2..=0.4 + 1e-6).contains(&p.size));
        assert!((6..=9).contains(&p.max_age));
        assert_eq!(p.friction, 0.96);

        let mut ps = ParticleSystem::new(5);
        ps.spawn_sonic_boom(v(4.0, 5.0, 6.0));
        let p = &ps.particles[0];
        assert_eq!(p.kind, ParticleKind::SonicBoom);
        assert_eq!(p.max_age, 16);
        assert_eq!(p.size, 3.0);
        assert!((0.4..=1.0).contains(&p.color[0]));
        assert_eq!(p.color[0], p.color[1]);
        assert_eq!(p.color[1], p.color[2]);
        assert_eq!(
            particle_light_color(ParticleKind::SonicBoom, 0.0, pack_light(0, 0)),
            pack_light(15, 15)
        );

        let mut ps = ParticleSystem::new(6);
        ps.spawn_egg_crack(v(0.0, 0.0, 0.0), Vector3::new(0.5, -0.5, 0.5));
        let p = &ps.particles[0];
        assert_eq!(p.kind, ParticleKind::EggCrack);
        assert!((0.1..=0.44 + 1e-6).contains(&p.size));
        assert!((20..=100).contains(&p.max_age));
        assert_eq!(p.friction, 0.99);
        // `SuspendedTownParticle` : vitesses ×0.02.
        assert!((p.velocity.x - 0.01).abs() < 1e-6);
        assert!((p.velocity.y + 0.01).abs() < 1e-6);
        assert!((p.velocity.z - 0.01).abs() < 1e-6);
        assert_eq!(p.color, [1.0, 1.0, 1.0, 1.0]);
    }

    /// `LevelRenderer.levelEvent(3006)` : pop (valeur 0, 40/20 selon bloc
    /// plein, son 1.0/1.0) et charge (`(i << 6) | facings`, son aléatoire,
    /// faces `facings` ou les six si `b0 == 0`).
    #[test]
    fn level_event_3006_charge_pop_et_son() {
        // Valeur 0, bloc plein : 40 pops rayon 0.45, vitesse f·0.07.
        let mut ps = ParticleSystem::new(7);
        let sound = ps.spawn_sculk_charge_event((10, 20, 30), 0, true);
        assert_eq!(sound, Some((1.0, 1.0)));
        assert_eq!(ps.particles.len(), 40);
        for p in ps.iter() {
            assert_eq!(p.kind, ParticleKind::SculkChargePop);
            assert!((p.position.x - 10.5).abs() <= 0.45 + 1e-6);
            assert!((p.position.y - 20.5).abs() <= 0.45 + 1e-6);
            assert!((p.position.z - 30.5).abs() <= 0.45 + 1e-6);
            let f = (p.position.x - 10.5) / 0.45;
            assert!((p.velocity.x - f * 0.07).abs() <= 1e-4);
            assert!((p.position.x - 10.5).abs() <= 0.45 + 1e-6);
        }
        // Valeur 0, bloc non plein : 20 pops rayon 0.25.
        let mut ps = ParticleSystem::new(7);
        assert_eq!(ps.spawn_sculk_charge_event((0, 0, 0), 0, false), Some((1.0, 1.0)));
        assert_eq!(ps.particles.len(), 20);
        for p in ps.iter() {
            assert!((p.position.x - 0.5).abs() <= 0.25 + 1e-6);
            assert!((p.velocity.x.abs()) <= 0.07 + 1e-6);
        }
        // k = 1, b0 = 0 : les six faces, 0 ou 1 particule par face.
        let mut found_roll_pi = false;
        for seed in 1..=64u32 {
            let mut ps2 = ParticleSystem::new(seed);
            let _ = ps2.spawn_sculk_charge_event((1, 2, 3), 1 << 6, false);
            for p in ps2.iter() {
                assert!(matches!(p.kind, ParticleKind::SculkCharge { .. }));
                if let ParticleKind::SculkCharge { roll_bits } = p.kind {
                    assert!(
                        roll_bits == 0 || roll_bits == std::f32::consts::PI.to_bits(),
                        "roll 0 ou π selon la face"
                    );
                    if roll_bits == std::f32::consts::PI.to_bits() {
                        found_roll_pi = true;
                    }
                }
                assert!((p.velocity.x.abs()).min(p.velocity.y.abs()).min(p.velocity.z.abs()) <= 0.005 + 1e-6);
            }
        }
        let _ = ps.spawn_sculk_charge_event((1, 2, 3), (1 << 6) + 1, false);
        assert!(found_roll_pi, "face DOWN : roll = π");

        // k = 2, facings = DOWN | EAST (bits 0 et 5) : uniquement ces faces.
        let mut saw_east_or_down = false;
        for seed in 1..=64u32 {
            let mut ps3 = ParticleSystem::new(seed);
            let _ = ps3.spawn_sculk_charge_event((0, 0, 0), (2 << 6) + 33, false);
            for p in ps3.iter() {
                if let ParticleKind::SculkCharge { roll_bits } = p.kind {
                    assert!(
                        roll_bits == 0 || roll_bits == std::f32::consts::PI.to_bits(),
                        "roll 0 (EAST) ou π (DOWN)"
                    );
                    if roll_bits == 0 {
                        saw_east_or_down = true;
                    } else {
                        // DOWN : y = 0.5 - 0.35, x/z jitterés ±0.5.
                        assert!((p.position.y - 0.15).abs() <= 1e-5);
                    }
                }
                assert!((p.position.x - 0.5).abs() <= 0.35 + 0.5 + 1e-5);
                assert!((p.position.y - 0.5).abs() <= 0.35 + 0.5 + 1e-5);
            }
        }
        assert!(saw_east_or_down);
    }

    /// `LevelRenderer.levelEvent(3009)` : `EGG_CRACK` sur les six faces,
    /// 3 à 6 particules par face, vitesse uniforme ±0.5 puis ×0.02.
    #[test]
    fn level_event_3009_egg_crack_six_faces() {
        let mut ps = ParticleSystem::new(21);
        ps.spawn_egg_crack_faces((5, 64, 6));
        let n = ps.len();
        assert!((18..=36).contains(&n), "6 faces × 3..6 : {n}");
        for p in ps.iter() {
            assert_eq!(p.kind, ParticleKind::EggCrack);
            assert!((p.position.x - 5.5).abs() <= 1.05 + 1e-6);
            assert!((p.position.y - 64.5).abs() <= 1.05 + 1e-6);
            assert!((p.position.z - 6.5).abs() <= 1.05 + 1e-6);
            assert!(p.velocity.x.abs() <= 0.5 * 0.02 + 1e-6);
            assert!(p.velocity.y.abs() <= 0.5 * 0.02 + 1e-6);
            assert!(p.velocity.z.abs() <= 0.5 * 0.02 + 1e-6);
        }
    }

    /// `SculkCharge` porte `roll` jusqu'aux instances GPU ; les autres types
    /// gardent `roll = 0`.
    #[test]
    fn instance_gpu_porte_le_roll_sculk_charge() {
        let roll = std::f32::consts::FRAC_PI_2;
        let data = vec![
            ParticleRenderData {
                kind: ParticleKind::SculkCharge { roll_bits: roll.to_bits() },
                position: v(0.0, 0.0, 0.0),
                size: 0.4,
                color: [1.0, 1.0, 1.0, 1.0],
                age01: 0.0,
                sprite: 0,
                roll: 0.0,
            },
            ParticleRenderData {
                kind: ParticleKind::Smoke,
                position: v(1.0, 0.0, 0.0),
                size: 0.2,
                color: [1.0, 1.0, 1.0, 1.0],
                age01: 0.0,
                sprite: 0,
                roll: 0.0,
            },
        ];
        let mut normal = Vec::new();
        let mut items = Vec::new();
        fill_particle_instances(
            &data,
            [0.0, 0.0, 0.0],
            |_| ([0.0, 0.0], [1.0, 1.0]),
            |_, _, _| FULL_SKY,
            &mut normal,
            &mut items,
        );
        assert_eq!(normal.len(), 2);
        assert_eq!(normal[0].roll, roll);
        assert_eq!(normal[1].roll, 0.0);
    }

    /// `Particle.move` : collision de bloc (sol pierre à y=200), `onGround`,
    /// remise à zéro de `xd`/`zd`, `hasPhysics=false` et
    /// `speedUpWhenYMotionIsBlocked`.
    #[test]
    fn particule_collision_sol_has_physics_et_speed_up() {
        assert!(crate::minecraft_data::init());
        let stone = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("stone").unwrap(),
        );
        let mut world = crate::world::world::World::with_seed(7);
        {
            let mut chunk = crate::world::chunk::Chunk::new(0, 0);
            chunk.set_state(5, 200, 5, stone);
            world.chunks.insert(
                (0, 0),
                std::sync::Arc::new(std::sync::Mutex::new(chunk)),
            );
        }
        // Chute verticale : arrêt sur le dessus du bloc (y = 201.0).
        let mut p = manual_particle(ParticleKind::Smoke, v(5.5, 201.05, 5.5));
        p.velocity = v(0.0, -0.2, 0.0);
        let on_ground = particle_move(&mut p, Some(&world));
        assert!(on_ground, "impact vertical négatif → onGround");
        assert!((p.position.y - 201.0).abs() < 1e-4, "y = {}", p.position.y);
        assert_eq!(p.velocity.y, 0.0, "vitesse verticale annulée à l'impact");
        assert!((p.position.x - 5.5).abs() < 1e-6);
        // Au tick suivant, la chute résiduelle est bloquée à zéro : Java pose
        // `stoppedByCollision` quand `|dy avant| >= 1e-5` et `|dy après| < 1e-5`.
        p.velocity = v(0.0, -0.2, 0.0);
        let _ = particle_move(&mut p, Some(&world));
        assert!(p.stopped_by_collision, "chute bloquée : stoppedByCollision");
        // `Particle.move` inerte ensuite : même avec une vitesse horizontale,
        // la position ne bouge plus et `onGround` reste vrai.
        p.velocity = v(0.3, -0.2, 0.1);
        let again = particle_move(&mut p, Some(&world));
        assert!(again, "onGround conservé après arrêt");
        assert_eq!(p.position, cgmath::Vector3::new(5.5, 201.0, 5.5));

        // Blocage horizontal contre la face est du bloc : xd remis à zéro.
        let mut q = manual_particle(ParticleKind::Smoke, v(6.25, 200.0, 5.5));
        q.velocity = v(-0.5, 0.0, 0.0);
        let on_ground = particle_move(&mut q, Some(&world));
        assert!(!on_ground);
        assert!((q.position.x - 6.1).abs() < 1e-4, "x = {} bloqué à la face", q.position.x);
        assert_eq!(q.velocity.x, 0.0, "xd remis à zéro sur blocage");

        // `CritParticle` : hasPhysics=false, traverse le sol.
        let mut crit = manual_particle(ParticleKind::CriticalHit, v(5.5, 201.05, 5.5));
        crit.velocity = v(0.0, -0.5, 0.0);
        let on_ground = particle_move(&mut crit, Some(&world));
        assert!(!on_ground);
        assert!((crit.position.y - 200.55).abs() < 1e-4, "traverse : {}", crit.position.y);

        // `NoteParticle` : speedUp quand y ne bouge pas (vitesse Y nulle).
        let mut note = manual_particle(ParticleKind::Note, v(5.5, 205.0, 5.5));
        note.velocity = v(0.1, 0.0, 0.0);
        let _ = particle_move(&mut note, Some(&world));
        assert!((note.velocity.x - 0.11).abs() < 1e-6, "vx = {}", note.velocity.x);

        // Sans monde lié, le déplacement reste l'intégration balistique.
        let mut free = manual_particle(ParticleKind::Smoke, v(5.5, 201.05, 5.5));
        free.velocity = v(0.0, -0.2, 0.0);
        assert!(!particle_move(&mut free, None));
        assert!((free.position.y - 200.85).abs() < 1e-4);
    }
    /// `PowderSnowBlock.entityInside` : `nextBoolean()` ~50 %, flocon à
    /// `y = blockY + 1`, vitesse horizontale dans ±0.0833 et `yd = 0.05`.
    #[test]
    fn flocon_de_poudreuse_emis_selon_le_tirage() {
        let mut ps = ParticleSystem::new(7);
        let mut emitted = 0;
        let mut rolls = 0;
        for i in 0..200 {
            let before = ps.particles.len();
            if ps.spawn_powder_snow_snowflake(3.5, 64 + (i % 2), 8.5) {
                emitted += 1;
                let p = ps.particles.last().expect("flocon");
                assert_eq!(p.kind, ParticleKind::Snowflake);
                assert_eq!(p.position.x, 3.5);
                assert_eq!(p.position.z, 8.5);
                assert!(
                    (p.position.y - (64 + (i % 2)) as f32 - 1.0).abs() < 1e-6
                );
                assert!((p.velocity.y - 0.05).abs() < 1e-6);
                assert!(p.velocity.x.abs() <= 0.083_333_34);
                assert!(p.velocity.z.abs() <= 0.083_333_34);
                assert_eq!(ps.particles.len(), before + 1);
            } else {
                assert_eq!(ps.particles.len(), before);
            }
            rolls += 1;
        }
        assert_eq!(rolls, 200);
        assert!(
            (60..=140).contains(&emitted),
            "tirage 50/50 : {} / 200 émissions",
            emitted
        );
    }

    /// `pickSprite` : portail, table d'enchantement et mycélium tirent une
    /// frame au hasard à la naissance ; le mycélium tire son gris 0.2..0.3.
    #[test]
    fn pick_sprite_et_couleur_mycelium() {
        let mut ps = ParticleSystem::new(7);
        let mut seen = std::collections::HashSet::new();
        for _ in 0..64 {
            ps.spawn(ParticleKind::Portal, v(0.0, 0.0, 0.0), 1, 0.0, 0.0);
        }
        for p in &ps.particles {
            seen.insert(p.sprite);
        }
        assert!(seen.len() > 1, "frames de portail variées : {seen:?}");
        assert!(seen.iter().all(|&s| s < 8));
        let rd = ps.render_data();
        assert!(rd.iter().any(|d| {
            kind_texture_name_at_sprite(d.kind, d.age01, d.sprite) != "generic_0"
        }));
        let mut ps2 = ParticleSystem::new(9);
        for _ in 0..32 {
            ps2.spawn(ParticleKind::Mycelium, v(0.0, 0.0, 0.0), 1, 0.0, 0.0);
        }
        for p in &ps2.particles {
            assert!((0.2..=0.3).contains(&p.color[0]));
            assert_eq!(p.color[0], p.color[1]);
            assert_eq!(p.color[1], p.color[2]);
        }
        // `CherryParticle` : frame 0..12, spin ±30°, accélération ±5°.
        let mut ps3 = ParticleSystem::new(11);
        ps3.spawn(ParticleKind::CherryLeaves, v(0.0, 0.0, 0.0), 1, 0.0, 0.0);
        let p = &ps3.particles[0];
        assert!(p.sprite < 12);
        assert!((p.spin.abs() - 30.0f32.to_radians()).abs() < 1e-4);
        assert!((p.spin_accel.abs() - 5.0f32.to_radians()).abs() < 1e-4);
    }

    /// `BubbleColumnUp` et `CurrentDown` sont retirés hors de l'eau lorsqu'un
    /// monde est lié ; `CherryLeaves` dérive latéralement et tourne.
    #[test]
    fn ticks_dedies_bulle_courant_et_cerisier() {
        use crate::world::chunk::Chunk;
        use crate::world::block::default_state;
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let world = Arc::new(Mutex::new(World::with_seed(3)));
        let mut chunk = Chunk::new(0, 0);
        chunk.set_state(
            8,
            300,
            8,
            default_state(crate::minecraft_data::id_by_name("water").unwrap()),
        );
        world
            .lock()
            .unwrap()
            .chunks
            .insert((0, 0), Arc::new(Mutex::new(chunk)));
        bind_world(&world);

        let mut ps = ParticleSystem::new(13);
        ps.spawn_with_velocity(
            ParticleKind::BubbleColumnUp,
            Vector3::new(8.5, 300.5, 8.5),
            Vector3::new(0.0, 0.008, 0.0),
        );
        ps.tick(1);
        assert_eq!(ps.particles.len(), 1, "toujours dans l'eau");
        // Sortie de l'eau (position hors du bloc d'eau) → retirée au tick.
        ps.particles[0].position = Vector3::new(2.5, 300.5, 2.5);
        ps.tick(1);
        assert!(ps.particles.is_empty(), "bulle retirée hors de l'eau");

        let mut ps = ParticleSystem::new(14);
        ps.spawn_with_velocity(
            ParticleKind::CurrentDown,
            Vector3::new(8.5, 300.8, 8.5),
            Vector3::new(0.0, -0.05, 0.0),
        );
        ps.tick(1);
        assert_eq!(ps.particles.len(), 1);
        let p = &ps.particles[0];
        // angle initial 0 : `xd = (0 + 0.6·cos 0)·0.07 = 0.042`, `zd = 0`.
        assert!((p.velocity.x - 0.042).abs() < 1e-5);
        assert!(p.velocity.z.abs() < 1e-5);
        assert!((p.velocity.y + 0.05).abs() < 1e-5, "yd constant sans gravité");
        let mut ps_bad = ParticleSystem::new(15);
        ps_bad.spawn_with_velocity(
            ParticleKind::CurrentDown,
            Vector3::new(2.5, 300.8, 2.5),
            Vector3::new(0.0, -0.05, 0.0),
        );
        ps_bad.tick(1);
        assert!(ps_bad.particles.is_empty(), "courant retiré hors de l'eau");

        // Cerisier : sans monde, la dérive latérale tourne et le roll évolue.
        let mut ps = ParticleSystem::new(16);
        ps.spawn(ParticleKind::CherryLeaves, v(0.0, 64.0, 0.0), 1, 0.0, 0.0);
        let before_x = ps.particles[0].velocity.x;
        ps.tick(1);
        let p = &ps.particles[0];
        assert!(p.velocity.x != before_x, "dérive latérale appliquée");
        assert!(p.roll != 0.0, "rotation appliquée");
        assert!(p.velocity.y < 0.0);
        let rd = ps.render_data();
        assert!(rd[0].roll != 0.0);
        *world_slot().lock().unwrap() = None;
    }

    /// Options de `/particle` : `block` (TerrainParticle teinté du bloc),
    /// `dust`/`dust_color_transition` (échelle bornée 0,01..4, taille et durée
    /// ×échelle, vitesse ×0,1) et `item` (éclats `BreakingItemParticle`).
    #[test]
    fn options_de_commande_block_dust_et_item() {
        let mut ps = ParticleSystem::new(0xABCD);
        // `block` : 4 particules `BlockDust` de l'id 1 (pierre), couleur 0,6 × gris.
        ps.spawn_block_dust_burst(1, v(2.0, 5.0, 3.0), 4, 0.5, 0.2);
        assert_eq!(ps.len(), 4);
        for p in ps.iter() {
            assert_eq!(p.kind, ParticleKind::BlockDust { block_id: 1 });
            assert_eq!(p.gravity, 1.0);
            assert!(p.color[0] <= 1.0 && p.color[0] > 0.0);
            let off = p.position - v(2.0, 5.0, 3.0);
            assert!(off.x.abs() <= 0.5 && off.y.abs() <= 0.5 && off.z.abs() <= 0.5);
        }
        // `dust` : échelle 3 → taille 0,45 et durée `max(i·3, 1)`.
        let mut ps = ParticleSystem::new(0xABCD);
        ps.spawn_dust_burst(v(0.0, 1.0, 0.0), 0x00FF00, 3.0, 8, 0.0, 0.5);
        assert_eq!(ps.len(), 8);
        for p in ps.iter() {
            assert!(matches!(p.kind, ParticleKind::Dust { rgb: 0x00FF00 }));
            assert!((p.size - 0.45).abs() < 1e-5, "size = {}", p.size);
            assert!(p.max_age >= 1);
            assert!(p.velocity.magnitude() <= 0.5 * 0.1 + 1e-5, "vitesse ×0,1");
            assert!(p.max_age <= (40.0 * 3.0) as i32);
        }
        // Échelle hors bornes : bornée 0,01..4 (taille max 0,6).
        let mut ps = ParticleSystem::new(0xABCD);
        ps.spawn_dust_burst(v(0.0, 0.0, 0.0), 0xFF0000, 99.0, 1, 0.0, 0.0);
        assert!((ps.particles[0].size - 0.6).abs() < 1e-5);
        // `dust_color_transition` : couleurs from/to distinctes.
        let mut ps = ParticleSystem::new(0xABCD);
        ps.spawn_dust_color_transition_burst(
            v(0.0, 0.0, 0.0),
            0xFF0000,
            0x0000FF,
            2.0,
            4,
            0.0,
            0.0,
        );
        assert_eq!(ps.len(), 4);
        for p in ps.iter() {
            match p.kind {
                ParticleKind::DustColorTransition { from, to } => {
                    assert_ne!(from, to);
                }
                other => panic!("{other:?}"),
            }
            assert!((p.size - 0.3).abs() < 1e-5);
        }
        // `item` : 6 éclats de l'item 10, vitesse ×0,1, gravité 1.
        let mut ps = ParticleSystem::new(0xABCD);
        ps.spawn_item_burst(10, v(1.0, 2.0, 3.0), 6, 0.25, 1.0);
        assert_eq!(ps.len(), 6);
        for p in ps.iter() {
            assert!(matches!(p.kind, ParticleKind::Item { item_id: 10, .. }));
            assert_eq!(p.gravity, 1.0);
            assert!(p.velocity.magnitude() <= 0.1 + 1e-5);
        }
        // `falling_dust` : gravité 0,003 et vitesse nulle (constructeur sans
        // vitesse), taille 0,135..0,27.
        let mut ps = ParticleSystem::new(0xABCD);
        ps.spawn_falling_dust_burst(1, v(0.0, 3.0, 0.0), 3, 0.0);
        assert_eq!(ps.len(), 3);
        for p in ps.iter() {
            assert_eq!(p.kind, ParticleKind::FallingDust { block_id: 1 });
            assert_eq!(p.velocity, v(0.0, 0.0, 0.0));
            assert!((p.size >= 0.135 && p.size <= 0.27), "size = {}", p.size);
        }
    }

    #[test]
    fn particules_paquet_gaussiennes_et_count_zero() {
        // `count == 0` : une particule à la position exacte, vitesse fixe
        // `max_speed × dist` (aucun tirage de position).
        let mut ps = ParticleSystem::new(7);
        ps.spawn_packet_particles(
            ParticleKind::Portal,
            v(1.0, 2.0, 3.0),
            0,
            v(0.1, 0.2, 0.3),
            0.5,
        );
        assert_eq!(ps.len(), 1);
        let p = ps.iter().next().unwrap();
        assert_eq!(p.kind, ParticleKind::Portal);
        assert_eq!(p.position, v(1.0, 2.0, 3.0));
        assert_eq!(p.velocity, v(0.05, 0.1, 0.15));

        // `count > 0` : `count` particules autour de `pos`, dispersion et
        // vitesse gaussiennes (`DAMAGE_INDICATOR` : 0.1,0,0.1 / 0.2).
        let mut ps = ParticleSystem::new(11);
        ps.spawn_packet_particles(
            ParticleKind::DamageIndicator,
            v(5.0, 6.0, 7.0),
            20,
            v(0.1, 0.0, 0.1),
            0.2,
        );
        assert_eq!(ps.len(), 20);
        let mut saw_offset = false;
        for p in ps.iter() {
            assert_eq!(p.kind, ParticleKind::DamageIndicator);
            // y n'a aucune dispersion : la position Y reste exacte.
            assert_eq!(p.position.y, 6.0);
            if (p.position.x - 5.0).abs() > 1e-6 || (p.position.z - 7.0).abs() > 1e-6 {
                saw_offset = true;
            }
            assert!(p.velocity.magnitude() < 2.0);
        }
        assert!(saw_offset, "les décalages gaussiens doivent varier");
    }

    #[test]
    fn impacts_de_projectiles_jetables() {
        // Œuf : 8 éclats `ITEM` d'œuf, vitesse dans ±0.04 ; boule de neige :
        // 8 éclats sans vitesse.
        let mut ps = ParticleSystem::new(13);
        ps.spawn_thrown_item_break(7, v(1.0, 2.0, 3.0), 8, 0.08);
        assert_eq!(ps.len(), 8);
        for p in ps.iter() {
            assert!(matches!(p.kind, ParticleKind::Item { item_id: 7, .. }));
            assert_eq!(p.position, v(1.0, 2.0, 3.0));
            assert!(p.velocity.x.abs() <= 0.04 + 1e-6);
            assert!(p.velocity.y.abs() <= 0.04 + 1e-6);
            assert!(p.velocity.z.abs() <= 0.04 + 1e-6);
        }
        let mut ps = ParticleSystem::new(13);
        ps.spawn_thrown_item_break(8, v(4.0, 5.0, 6.0), 8, 0.0);
        assert_eq!(ps.len(), 8);
        for p in ps.iter() {
            assert!(matches!(p.kind, ParticleKind::Item { item_id: 8, .. }));
            assert_eq!(p.velocity, v(0.0, 0.0, 0.0));
        }

        // Perle de l'Ender : 32 `PORTAL`, y dans [y, y+2], vy nul.
        let mut ps = ParticleSystem::new(17);
        ps.spawn_ender_pearl_teleport(v(2.0, 10.0, -3.0));
        assert_eq!(ps.len(), 32);
        for p in ps.iter() {
            assert_eq!(p.kind, ParticleKind::Portal);
            assert_eq!(p.position.x, 2.0);
            assert_eq!(p.position.z, -3.0);
            assert!(p.position.y >= 10.0 && p.position.y < 12.0);
            assert_eq!(p.velocity.y, 0.0);
        }

        // Bouteille d'expérience : 100 `ENTITY_EFFECT` (+ 8 éclats de potion
        // si le registre d'items est initialisé) autour du centre bas du bloc.
        let mut ps = ParticleSystem::new(19);
        ps.spawn_experience_bottle_break(v(1.3, 5.7, -2.2));
        let effects: Vec<_> = ps
            .iter()
            .filter(|p| p.kind == ParticleKind::EntityEffect)
            .collect();
        assert_eq!(effects.len(), 100);
        for p in effects {
            assert!((p.position.y - 5.3).abs() < 1e-5);
            assert!(p.position.x >= 1.5 - 0.4 && p.position.x <= 1.5 + 0.4);
            assert!(p.velocity.y > 0.0 && p.velocity.y < 0.102);
        }
        assert!(ps.len() == 100 || ps.len() == 108);
        if ps.len() == 108 {
            assert_eq!(
                ps.iter()
                    .filter(|p| matches!(p.kind, ParticleKind::Item { .. }))
                    .count(),
                8
            );
        }
    }

    /// `SpellParticle` : sprites `effect_7..0` (et non `generic_*`), alpha
    /// ambiant `0.15` remonté par `tick` (`lerp 0.05`), constructeur exact
    /// (vitesses issues de la couleur, `yd × 0.2`, gravité -0.1, friction
    /// 0.96, durée `8/(r·0.8+0.2)`).
    #[test]
    fn particules_effet_d_entite_et_ambiant_fideles() {
        assert_eq!(
            kind_texture_frames(ParticleKind::EntityEffect),
            &[
                "effect_7", "effect_6", "effect_5", "effect_4", "effect_3",
                "effect_2", "effect_1", "effect_0",
            ]
        );
        assert_eq!(
            kind_texture_frames(ParticleKind::AmbientEntityEffect),
            kind_texture_frames(ParticleKind::EntityEffect)
        );
        assert_eq!(kind_spec(ParticleKind::AmbientEntityEffect).color[3], 0.15);
        assert!(!particle_has_physics(ParticleKind::AmbientEntityEffect));
        assert!(particle_speeds_up_when_y_blocked(
            ParticleKind::AmbientEntityEffect
        ));

        let mut ps = ParticleSystem::new(7);
        let mut spawned = None;
        for _ in 0..64 {
            if ps.spawn_living_entity_effect_particle(
                cgmath::Vector3::new(10.0, 64.0, -2.0),
                0.6,
                1.8,
                0x11_22_33,
                false,
                false,
            ) {
                spawned = ps.particles.last().cloned();
                break;
            }
        }
        let p = spawned.expect("une particule non ambiante finit par être tirée");
        assert_eq!(p.kind, ParticleKind::EntityEffect);
        assert!((p.color[0] - 0x11 as f32 / 255.0).abs() < 1e-4);
        assert!((p.color[1] - 0x22 as f32 / 255.0).abs() < 1e-4);
        assert!((p.color[2] - 0x33 as f32 / 255.0).abs() < 1e-4);
        assert_eq!(p.color[3], 1.0);
        assert!((p.velocity.y - (0x22 as f32 / 255.0) * 0.2).abs() < 1e-5);
        assert!(p.velocity.x.abs() <= 0.5 && p.velocity.z.abs() <= 0.5);
        assert!(p.size >= 0.15 - 1e-4 && p.size <= 0.3 + 1e-4, "taille {}", p.size);
        assert!(p.max_age >= 8 && p.max_age <= 40, "durée {}", p.max_age);
        assert_eq!(p.gravity, -0.1);
        assert_eq!(p.friction, 0.96);
        // Position dans l'AABB de l'entité (largeur 0.6, hauteur 1.8).
        assert!(p.position.x >= 9.7 - 1e-4 && p.position.x <= 10.3 + 1e-4);
        assert!(p.position.y >= 64.0 - 1e-4 && p.position.y <= 65.8 + 1e-4);
        assert!(p.position.z >= -2.3 - 1e-4 && p.position.z <= -1.7 + 1e-4);

        let mut amb = None;
        for _ in 0..512 {
            if ps.spawn_living_entity_effect_particle(
                cgmath::Vector3::new(0.0, 64.0, 0.0),
                0.6,
                1.8,
                0xFF_00_80,
                true,
                false,
            ) {
                amb = ps.particles.last().cloned();
                break;
            }
        }
        let a = amb.expect("une particule ambiante finit par être tirée");
        assert_eq!(a.kind, ParticleKind::AmbientEntityEffect);
        assert_eq!(a.color[3], 0.15);
        // `SpellParticle.tick` : `alpha += (1 - alpha) * 0.05`.
        ps.tick(1);
        let after = ps
            .particles
            .iter()
            .find(|p| p.kind == ParticleKind::AmbientEntityEffect)
            .expect("particule ambiante toujours en vie");
        assert!((after.color[3] - (0.15 + 0.85 * 0.05)).abs() < 1e-5);
    }

    /// Tirage `LivingEntity.tickEffects` : invisible → `nextInt(15) == 0`,
    /// ambiant → `nextInt(5) == 0` en plus ; `ambient_rng` est bien consommé.
    #[test]
    fn particule_effet_entite_tirage_invisible_et_ambiant() {
        let mut ps = ParticleSystem::new(99);
        let before = ps.ambient_rng;
        let mut emitted = 0usize;
        for _ in 0..300 {
            if ps.spawn_living_entity_effect_particle(
                cgmath::Vector3::new(0.0, 0.0, 0.0),
                0.6,
                1.8,
                0x00_00_00,
                true,
                true,
            ) {
                emitted += 1;
                let p = ps.particles.last().unwrap();
                // Couleur noire : `r == 0 && b == 0` → vitesses ×0.1, yd nul.
                assert!(p.velocity.x.abs() <= 0.05 + 1e-5);
                assert!(p.velocity.z.abs() <= 0.05 + 1e-5);
                assert_eq!(p.velocity.y, 0.0);
            }
        }
        assert!(ps.ambient_rng != before);
        // Probabilité 1/15 × 1/5 = 1/75 : ~4 émissions sur 300.
        assert!(emitted > 0, "au moins une émission sur 300 tirages");
        assert!(emitted < 60, "fréquence d'émission trop élevée : {emitted}");
    }
    /// `SpellcasterIllager`/cloche/nuage : `spawn_spell_particle` applique le
    /// constructeur `SpellParticle` (vitesses dérivées de la couleur, `yd ×
    /// 0.2`, `xd/zd × 0.1` si rouge et bleu nuls) sans tirage d'entité.
    #[test]
    fn spell_particle_sorts_cloche_et_nuage() {
        let mut ps = ParticleSystem::new(11);
        ps.spawn_spell_particle(
            cgmath::Vector3::new(1.0, 2.0, 3.0),
            0x33_66_99,
            false,
        );
        let p = ps.particles.last().unwrap().clone();
        assert_eq!(p.kind, ParticleKind::EntityEffect);
        assert_eq!(ps.particles.len(), 1, "toujours émis (pas de tirage)");
        assert!((p.position.x - 1.0).abs() < 1e-6);
        assert!((p.color[0] - 0x33 as f32 / 255.0).abs() < 1e-4);
        assert!((p.velocity.y - (0x66 as f32 / 255.0) * 0.2).abs() < 1e-5);
        assert!(p.velocity.x.abs() <= 0.5 && p.velocity.z.abs() <= 0.5);
        // Couleur noire : r == 0 && b == 0 → vitesses horizontales ×0.1.
        ps.spawn_spell_particle(cgmath::Vector3::new(0.0, 0.0, 0.0), 0, false);
        let black = ps.particles.last().unwrap();
        assert!(black.velocity.x.abs() <= 0.05 + 1e-5);
        assert!(black.velocity.z.abs() <= 0.05 + 1e-5);
        assert_eq!(black.velocity.y, 0.0);
        // Variante ambiante : alpha 0.15.
        ps.spawn_spell_particle(cgmath::Vector3::new(0.0, 0.0, 0.0), 0xAB_CD_EF, true);
        let a = ps.particles.last().unwrap();
        assert_eq!(a.kind, ParticleKind::AmbientEntityEffect);
        assert_eq!(a.color[3], 0.15);
        // Witch : sprites `spell_7..0`, teinte `(f, 0, f)`, f dans 0.35..0.85.
        assert_eq!(
            kind_texture_frames(ParticleKind::Witch),
            &[
                "spell_7", "spell_6", "spell_5", "spell_4", "spell_3",
                "spell_2", "spell_1", "spell_0",
            ]
        );
        ps.spawn_witch_particle(cgmath::Vector3::new(0.0, 0.0, 0.0));
        let w = ps.particles.last().unwrap();
        assert_eq!(w.kind, ParticleKind::Witch);
        assert!((w.color[0] - w.color[2]).abs() < 1e-3);
        assert_eq!(w.color[1], 0.0);
        assert!(w.color[0] >= 0.35 - 1e-3 && w.color[0] <= 0.85 + 1e-3);
        assert_eq!(w.velocity.y, 0.0);
        assert_eq!(w.color[3], 1.0);
    }
    /// Particules `POOF` de `LivingEntity.makePoofParticles` (20 à la mort
    /// d'un mob) : sprites `poof.json` generic_7 → generic_0, specs
    /// d'`ExplodeParticle` (durée 18..82, taille 0.2..1.4, gravité -0.1,
    /// friction 0.9, vitesse jitter ±0.05, teinte grise r·0.3+0.7, alpha 1)
    /// et montée `yd += 0.004` par tick (gravité négative).
    #[test]
    fn poof_de_mort_20_particules_sprites_et_specs() {
        let json: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string("assets/minecraft/particles/poof.json")
                .expect("poof.json"),
        )
        .unwrap();
        let names: Vec<String> = json["textures"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| {
                v.as_str()
                    .unwrap()
                    .trim_start_matches("minecraft:")
                    .to_string()
            })
            .collect();
        let frames: Vec<String> = kind_texture_frames(ParticleKind::Poof)
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(frames, names);
        assert_eq!(frames.first().unwrap(), "generic_7");
        assert_eq!(frames.last().unwrap(), "generic_0");
        for frame in &frames {
            assert!(
                std::path::Path::new("assets/minecraft/textures/particle")
                    .join(format!("{frame}.png"))
                    .is_file(),
                "texture manquante {frame}"
            );
        }
        let spec = kind_spec(ParticleKind::Poof);
        assert_eq!(spec.lifetime, (18, 82));
        assert_eq!(spec.size, (0.2, 1.4));
        assert_eq!(spec.gravity, -0.1);
        assert_eq!(spec.friction, 0.9);

        let mut ps = ParticleSystem::new(0x51_4F_4F);
        let input = v(0.1, -0.02, 0.05);
        for i in 0..20 {
            ps.spawn_with_velocity(
                ParticleKind::Poof,
                v(8.5 + (i % 5) as f32 * 0.05, 300.0, 8.5),
                input,
            );
        }
        assert_eq!(ps.len(), 20, "20 POOF à la mort d'un mob");
        let mut initials = Vec::with_capacity(20);
        let mut before = Vec::with_capacity(20);
        for p in ps.iter() {
            assert_eq!(p.kind, ParticleKind::Poof);
            assert!((18..=82).contains(&p.max_age), "durée {}", p.max_age);
            assert!(
                p.size >= 0.2 - 1e-6 && p.size <= 1.4 + 1e-6,
                "taille {}",
                p.size
            );
            assert!((p.gravity + 0.1).abs() < 1e-6);
            assert!((p.friction - 0.9).abs() < 1e-6);
            let f = p.color[0];
            assert!(f >= 0.7 - 1e-5 && f <= 1.0 + 1e-5, "teinte {f}");
            assert_eq!((p.color[1], p.color[2]), (f, f));
            assert_eq!(p.color[3], 1.0);
            assert!((p.velocity.x - input.x).abs() <= 0.05 + 1e-5);
            assert!((p.velocity.y - input.y).abs() <= 0.05 + 1e-5);
            assert!((p.velocity.z - input.z).abs() <= 0.05 + 1e-5);
            initials.push(p.velocity);
            before.push(p.position);
        }
        let data = ps.render_data();
        assert_eq!(data.len(), 20);
        for d in &data {
            assert_eq!(d.kind, ParticleKind::Poof);
            assert_eq!(
                kind_texture_name_at_sprite(d.kind, d.age01, d.sprite),
                "generic_7"
            );
            assert!((d.color[3] - 1.0).abs() < 1e-6, "alpha plein");
        }
        ps.tick(1);
        for ((p, init), b) in ps.iter().zip(initials).zip(before) {
            // `Particle.tick` : gravité avant déplacement, friction après.
            let expected_v = v(init.x, init.y + 0.004, init.z) * 0.9;
            assert!((p.velocity - expected_v).magnitude() < 1e-5);
            assert!((p.position.y - (b.y + init.y + 0.004)).abs() < 1e-5);
        }
        // Dernière frame : generic_0, pas de fondu d'alpha générique.
        let last_age = ps.particles[0].max_age;
        ps.iter_mut().next().unwrap().age = last_age;
        let data = ps.render_data();
        assert_eq!(
            kind_texture_name_at_sprite(data[0].kind, data[0].age01, data[0].sprite),
            "generic_0"
        );
        assert!((data[0].color[3] - 1.0).abs() < 1e-6);
    }

    /// Nouvelles particules simples 1.20.1 : sprites conformes à
    /// `assets/minecraft/particles/*.json`, specs de constructeurs et
    /// comportements clés.
    #[test]
    fn particules_simples_complementaires_1_20_1() {
        let kinds: &[(&str, ParticleKind)] = &[
            ("poof", ParticleKind::Poof),
            ("enchanted_hit", ParticleKind::EnchantedHit),
            ("nautilus", ParticleKind::Nautilus),
            ("instant_effect", ParticleKind::InstantEffect),
            ("bubble_pop", ParticleKind::BubblePop),
            ("underwater", ParticleKind::Underwater),
            ("crimson_spore", ParticleKind::CrimsonSpore),
            ("warped_spore", ParticleKind::WarpedSpore),
            ("white_ash", ParticleKind::WhiteAsh),
            ("falling_nectar", ParticleKind::FallingNectar),
            ("glow_squid_ink", ParticleKind::GlowSquidInk),
            ("scrape", ParticleKind::Scrape),
            ("dolphin", ParticleKind::Dolphin),
        ];
        for (name, kind) in kinds {
            let json: serde_json::Value = serde_json::from_str(
                &std::fs::read_to_string(format!(
                    "assets/minecraft/particles/{name}.json"
                ))
                .unwrap_or_else(|_| panic!("json manquant {name}")),
            )
            .unwrap();
            let names: Vec<String> = json["textures"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| {
                    v.as_str()
                        .unwrap()
                        .trim_start_matches("minecraft:")
                        .to_string()
                })
                .collect();
            let frames: Vec<String> =
                kind_texture_frames(*kind).iter().map(|s| s.to_string()).collect();
            assert_eq!(frames, names, "frames {name}");
            for frame in &frames {
                assert!(
                    std::path::Path::new("assets/minecraft/textures/particle")
                        .join(format!("{frame}.png"))
                        .is_file(),
                    "texture manquante {frame} ({name})"
                );
            }
        }
        // Constantes de constructeur (formules Java exactes).
        assert_eq!(kind_spec(ParticleKind::Poof).lifetime, (18, 82));
        assert_eq!(kind_spec(ParticleKind::Poof).gravity, -0.1);
        assert_eq!(kind_spec(ParticleKind::Poof).friction, 0.9);
        assert_eq!(kind_spec(ParticleKind::BubblePop).lifetime, (4, 4));
        assert_eq!(kind_spec(ParticleKind::FallingNectar).gravity, 0.175);
        assert_eq!(kind_spec(ParticleKind::GlowSquidInk).size, (1.0, 1.0));
        assert!(!particle_has_physics(ParticleKind::WhiteAsh));
        assert!(!particle_has_physics(ParticleKind::CrimsonSpore));
        assert!(!particle_has_physics(ParticleKind::InstantEffect));
        // EnchantedHit : `(0.3f, 0.8f, f)`, f ∈ [0.6, 0.9].
        let mut ps = ParticleSystem::new(3);
        ps.spawn(ParticleKind::EnchantedHit, v(0.0, 64.0, 0.0), 1, 0.0, 0.0);
        let p = &ps.particles[0];
        assert_eq!(p.kind, ParticleKind::EnchantedHit);
        let f = p.color[2];
        assert!(f >= 0.6 - 1e-5 && f <= 0.9 + 1e-5);
        assert!((p.color[0] - f * 0.3).abs() < 1e-5);
        assert!((p.color[1] - f * 0.8).abs() < 1e-5);
        // BubblePop : `yd -= 0.008` direct chaque tick, sans friction.
        let mut bp = ParticleSystem::new(5);
        bp.spawn(ParticleKind::BubblePop, v(0.0, 64.0, 0.0), 1, 0.0, 0.0);
        bp.tick(1);
        let p = &bp.particles[0];
        assert!((p.velocity.y + 0.008).abs() < 1e-6, "vy {}", p.velocity.y);
        // InstantEffect : vitesse `xd = 0.5 - RANDOM`, `yd = input.y × 0.2`.
        let mut ie = ParticleSystem::new(9);
        ie.spawn_with_velocity(
            ParticleKind::InstantEffect,
            v(0.0, 64.0, 0.0),
            v(0.0, 1.0, 0.0),
        );
        let p = &ie.particles[0];
        assert!((p.velocity.y - 0.2).abs() < 1e-6);
        assert!(p.velocity.x >= -0.5 && p.velocity.x <= 0.5);
        // GlowSquidInk : teinte (204, 31, 102), même tick que SquidInk.
        let mut gi = ParticleSystem::new(11);
        gi.spawn(ParticleKind::GlowSquidInk, v(0.0, 64.0, 0.0), 1, 0.0, 0.0);
        let p = &gi.particles[0];
        assert!((p.color[0] - 204.0 / 255.0).abs() < 1e-5);
        assert!((p.color[1] - 31.0 / 255.0).abs() < 1e-5);
        assert!((p.color[2] - 102.0 / 255.0).abs() < 1e-5);
        assert!((p.friction - 0.92).abs() < 1e-6);
        // Witch : `(f, 0, f)` avec f ∈ [0.35, 0.85], même constructeur
        // SpellParticle que InstantEffect.
        let mut wi = ParticleSystem::new(19);
        wi.spawn_with_velocity(
            ParticleKind::Witch,
            v(0.0, 64.0, 0.0),
            v(0.0, 1.0, 0.0),
        );
        let p = &wi.particles[0];
        assert_eq!(p.kind, ParticleKind::Witch);
        assert_eq!(p.color[1], 0.0);
        assert!((p.color[0] - p.color[2]).abs() < 1e-6);
        assert!(p.color[0] >= 0.35 - 1e-5 && p.color[0] <= 0.85 + 1e-5);
        assert!((p.velocity.y - 0.2).abs() < 1e-6);
        // Flash : vitesse ignorée (`OverlayParticle` 4-arg), 4 ticks.
        let mut fl = ParticleSystem::new(21);
        fl.spawn_with_velocity(
            ParticleKind::FireworkFlash,
            v(0.0, 64.0, 0.0),
            v(1.0, 2.0, 3.0),
        );
        assert_eq!(fl.particles[0].velocity, Vector3::new(0.0, 0.0, 0.0));
        // Scrape : vitesse ×0.01, couleur parmi les deux teintes Vanilla.
        let mut sc = ParticleSystem::new(13);
        sc.spawn_with_velocity(
            ParticleKind::Scrape,
            v(0.0, 64.0, 0.0),
            v(1.0, 0.0, 0.0),
        );
        let p = &sc.particles[0];
        assert!((p.velocity.x - 0.01).abs() < 1e-6);
        assert!(
            ((p.color[0] - 0.29).abs() < 1e-5 && (p.color[1] - 0.58).abs() < 1e-5)
                || ((p.color[0] - 0.43).abs() < 1e-5 && (p.color[1] - 0.77).abs() < 1e-5)
        );
        // SuspendedParticle : `y - 0.125`.
        let mut sp = ParticleSystem::new(15);
        sp.spawn_with_velocity(
            ParticleKind::WarpedSpore,
            v(0.0, 64.0, 0.0),
            v(0.0, 0.0, 0.0),
        );
        assert!((sp.particles[0].position.y - 63.875).abs() < 1e-6);
        assert!(sp.particles[0].velocity.y <= 0.0);
    }

    /// Particules d'ambiance de biome : `Ash`, `WhiteAsh`, `CrimsonSpore`,
    /// `WarpedSpore` — formules de provider exactes sur le RNG fourni.
    #[test]
    fn particules_ambiance_biome_formules() {
        let mut ps = ParticleSystem::new(17);
        let rng_before = ps.rng;
        let mut rng = 0x1234_5678u32;
        ps.spawn_biome_ambient(ParticleKind::CrimsonSpore, v(1.0, 64.0, 2.0), &mut rng);
        ps.spawn_biome_ambient(ParticleKind::WarpedSpore, v(1.0, 64.0, 2.0), &mut rng);
        ps.spawn_biome_ambient(ParticleKind::WhiteAsh, v(1.0, 64.0, 2.0), &mut rng);
        ps.spawn_biome_ambient(ParticleKind::Ash, v(1.0, 64.0, 2.0), &mut rng);
        assert_eq!(ps.rng, rng_before, "le flux self.rng reste intact");
        assert_eq!(ps.particles.len(), 4);
        let crimson = &ps.particles[0];
        assert_eq!(crimson.kind, ParticleKind::CrimsonSpore);
        assert!((crimson.position.y - (64.0 - 0.125)).abs() < 1e-6);
        assert!(crimson.velocity.x.abs() <= 1.0e-4);
        assert!(crimson.velocity.y.abs() <= 1.0e-3);
        assert_eq!(crimson.color[..3], [0.9, 0.4, 0.5][..]);
        assert!(crimson.size >= 0.12 - 1e-5 && crimson.size <= 0.48 + 1e-5);
        assert!(crimson.max_age >= 16 && crimson.max_age <= 80);
        assert_eq!(crimson.friction, 1.0);
        let warped = &ps.particles[1];
        assert!((warped.position.y - (64.0 - 0.125)).abs() < 1e-6);
        assert_eq!(warped.velocity.x, 0.0);
        assert_eq!(warped.velocity.z, 0.0);
        assert!(warped.velocity.y <= 0.0 && warped.velocity.y > -0.19);
        assert_eq!(warped.color[..3], [0.1, 0.1, 0.3][..]);
        let white = &ps.particles[2];
        assert_eq!(white.kind, ParticleKind::WhiteAsh);
        assert!((white.position.y - 64.0).abs() < 1e-6, "WhiteAsh non décalée");
        assert!((white.color[0] - 0.729_411_8).abs() < 1e-5);
        assert!(white.size >= 0.15 - 1e-5 && white.size <= 0.3 + 1e-5);
        assert_eq!(white.gravity, 0.0125);
        assert!(white.velocity.y <= 0.0 && white.velocity.y >= -0.5);
        let ash = &ps.particles[3];
        assert_eq!(ash.kind, ParticleKind::Ash);
        assert_eq!(ash.velocity, Vector3::new(0.0, 0.0, 0.0));
        assert_eq!(ash.color[0], ash.color[1]);
        assert!(ash.color[0] <= 0.5);
        assert!(ash.size >= 0.15 - 1e-5 && ash.size <= 0.3 + 1e-5);
        assert!(ash.max_age >= 20 && ash.max_age <= 100);
    }

}
