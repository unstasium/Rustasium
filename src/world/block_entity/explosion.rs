// world/block_entity/explosion.rs — Explosions (`Explosion`, Minecraft 1.20.1).
//
// Port de `mcp_reborn/.../world/level/Explosion.java` (interactions de blocs
// `DESTROY` / `DESTROY_WITH_DECAY` ; les règles `blockExplosionDropDecay` et
// `mobExplosionDropDecay` valent `true` par défaut, `tntExplosionDropDecay`
// `false` en 1.20.1 — `gamerules.rs`) :
//   · **rayonnage** : les 16³ directions de la coquille, `f = rayon ×
//     (0.7 + rand × 0.6)`, pas de 0.3 le long du rayon, `f -= (résistance +
//     0.3) × 0.3` par bloc non vide (résistance `blocks.json`, fluides 100 —
//     `FluidState.getExplosionResistance`) ; `f > 0` ⇒ bloc détruit ;
//   · **destruction + drops** : blocs mis à l'air (notification de voisinage),
//     butin des **tables réelles** avec `ItemMeta` (`minecraft_data::loot`,
//     repli Prismarine), fusion `ItemEntity.merge(..., 16)` (piles de 16 max,
//     comme `Explosion.addBlockDrops`, métadonnées égales) ; butin de bloc
//     personnalisé (bannière/tête/table d'enchantement/boîte de shulker avec
//     `set_contents`) et contenus de block entities (`onRemove` : conteneurs,
//     alambic, feu de camp, bureau, juke-box, bibliothèque sculptée) lâchés
//     en piles séparées ; en `DESTROY_WITH_DECAY`, `survives_explosion` et
//     `explosion_decay` reçoivent `EXPLOSION_RADIUS` (1/rayon) ;
//     `TntBlock.dropFromExplosion` = false et **amorçage en chaîne**
//     (`wasExploded` : fuse 10..29) ;
//   · **entités** : dans la boîte `rayon × 2 + 1`, `d12 = distance / (rayon×2)`,
//     `d10 = (1 − d12) × vu` (`getSeenPercent` : échantillons de l'AABB vers le
//     centre, clip `COLLIDER`), dégâts `(d10² + d10)/2 × 7 × rayon×2 + 1`,
//     recul `direction × d10` — **appliqués par l'app** (cf. plus bas).
//   · **particules** (`finalizeExplosion`) : `EXPLOSION_EMITTER` au centre si
//     `rayon >= 2` (interaction `DESTROY`), publié dans
//     [`take_pending_explosion_particles`] et consommé par l'app.
//
// ── Câblage app (documenté, `app/**` hors périmètre) ─────────────────────────
// L'app publie les entités ciblables avant le tick du monde puis applique les
// dégâts après :
// ```ignore
// // avant `world.tick()` (une fois par tick) :
// explosion::set_targets(
//     self.mobs.iter().enumerate().map(|(i, m)| ExplosionTarget {
//         target: DamageTarget::Mob(i),
//         position: [m.position.x, m.position.y, m.position.z],
//         eye_height: m.eye_height(),
//         aabb_min: [m.aabb().min.x, …], aabb_max: […],
//     }).chain(player.map(|p| ExplosionTarget { target: DamageTarget::Player, … }))
//     .collect(),
// );
// // après `world.tick()` :
// for dmg in explosion::take_pending_entity_damage() {
//     match dmg.target {
//         DamageTarget::Player => { self.hurt_player(dmg.damage, dmg.knockback); }
//         DamageTarget::Mob(i) => { self.mobs[i].hurt(dmg.damage); self.mobs[i].velocity += dmg.knockback; }
//     }
// }
// for drop in explosion::take_explosion_drops() {
//     self.drop_block_entity_stack(drop.pos, drop.stack); // + drop.meta
// }
// ```
// Les chunks détruits sont renvoyés par `World::tick` (phase TNT) : rien à
// câbler. Chaque `EntityDamage` porte `source: Option<TntOwner>`
// (`Explosion.getDamageSource().getEntity()` = `getIndirectSourceEntity`) :
// l'app l'applique aux mobs via `Mob::hurt_from_explosion` (joueur →
// `hurt_by_player`/ripostes, mob → `killer`, nul → dégâts environnementaux).
// Le **dampening** d'enchantement Blast Protection
// (`ProtectionEnchantment.getExplosionKnockbackAfterDampener`) n'est pas
// modélisé (documenté).
use cgmath::{InnerSpace, Point3, Vector3};

use crate::inventory::ItemStack;
use crate::minecraft_data::loot::LootDrop;
use crate::minecraft_data::ItemMeta;
use crate::physics::collision::block_collision_boxes_for_state_at;
use crate::world::block::{block_of_state, is_air_state};
use crate::world::chunk::{BLOCK_AIR, CHUNK_SIZE_Y};
use crate::world::fluid::fluid_of_state;
use crate::world::world::{ChunkKey, PosSet, World};

use super::Pos;

/// Nombre de rayons par axe (`Explosion.explode` : `for (j = 0; j < 16; ++j)`,
/// seules les faces de la coquille tirent un rayon).
const RAY_GRID: i32 = 16;
/// Pas le long d'un rayon (`d4 += d0 * 0.3`).
const RAY_STEP: f32 = 0.3;
/// Décrémentation du `for` Vanilla : `f -= 0.22500001F` à **chaque** pas
/// (air compris).
const RAY_STEP_DECAY: f32 = 0.225_000_01;
/// Atténuation par bloc rencontré : `f -= (résistance + 0.3) * 0.3`.
const RAY_BLOCK_DECAY: f32 = 0.3;
/// Résistance d'un **fluide** (`FluidState.getExplosionResistance` = 100).
const FLUID_RESISTANCE: f32 = 100.0;
/// Plafond de fusion des drops (`ItemEntity.merge(..., 16)`).
const MAX_MERGED_DROP: u8 = 16;

/// Cible d'une explosion (le moteur n'a pas d'identifiant d'entité stable).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DamageTarget {
    Player,
    /// Index dans `App::mobs` (ordre publié par `set_targets`).
    Mob(usize),
    /// Index dans `App::items` (piles au sol, ordre publié par `set_targets`).
    Item(usize),
}

/// Entité ciblable publiée par l'app (`LivingEntity` : position, hauteur des
/// yeux, AABB).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExplosionTarget {
    pub target: DamageTarget,
    /// Position des **pieds** (`Entity.getX/Y/Z`).
    pub position: [f32; 3],
    /// `LivingEntity.getEyeY() - position.y` (1.62 pour le joueur, 0.15 TNT…).
    pub eye_height: f32,
    pub aabb_min: [f32; 3],
    pub aabb_max: [f32; 3],
}

/// Particule d'explosion en attente (`Explosion.finalizeExplosion`).
///
/// `emitter` : `EXPLOSION_EMITTER` si `rayon >= 2` **et** interaction avec les
/// blocs. Dans ce moteur, `explode` est toujours appelé avec `DESTROY` (TNT,
/// lit) : l'interaction est donc toujours vraie.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExplosionParticle {
    pub center: [f64; 3],
    pub radius: f32,
    pub emitter: bool,
}

/// Dégâts d'explosion à appliquer par l'app (drainés par
/// [`take_pending_entity_damage`]).
#[derive(Debug, Clone, PartialEq)]
pub struct EntityDamage {
    pub target: DamageTarget,
    /// Dégâts (`entity.hurt`) — 0 possible (recul seul, Vanilla).
    pub damage: f32,
    /// Recul (`entity.setDeltaMovement(delta + direction × d10)`).
    pub knockback: [f32; 3],
    /// Auteur indirect de l'explosion (`Explosion.getDamageSource()` :
    /// `getDirectEntity` = centre, `getEntity` = propriétaire du TNT, tireur
    /// du projectile ou mob explosif). `None` = source sans entité
    /// (`DamageTypes.EXPLOSION` pur).
    pub source: Option<super::tnt::TntOwner>,
    /// Compteur `Creeper.droppedSkulls` partagé quand l'explosion provient
    /// d'un creeper **chargé** (`Creeper.explodeCreeper` → `Explosion` source
    /// vivante) : toutes les victimes d'une même explosion voient le même
    /// compteur, une seule tête de creeper tombe. `None` sinon.
    pub creeper_skulls:
        Option<std::sync::Arc<crate::entity::drops::SharedCreeperSkulls>>,
}

/// Une pile lâchée par l'explosion (`Block.popResource` côté app) : position
/// du bloc d'origine, pile et métadonnées latérales éventuelles (`ItemMeta`).
#[derive(Debug, Clone, PartialEq)]
pub struct ExplosionDrop {
    pub pos: Pos,
    pub stack: ItemStack,
    pub meta: Option<ItemMeta>,
    /// `Block.popResource` respecte `doTileDrops` ; seuls les items créés
    /// directement par `ItemEntity` (`LecternBlock.popBook`,
    /// `JukeboxBlockEntity.popOutRecord`) y échappent.
    pub bypasses_do_tile_drops: bool,
}

/// Résultat d'une explosion côté blocs.
#[derive(Debug, Clone, PartialEq)]
pub struct ExplosionOutcome {
    pub center: [f64; 3],
    pub radius: f32,
    /// Blocs effectivement détruits (mis à l'air), ordre Vanilla (mélangé).
    pub destroyed: Vec<Pos>,
    /// Drops fusionnés (`addBlockDrops`) et contenus de block entities.
    pub drops: Vec<ExplosionDrop>,
    /// Chunks dont un bloc a changé (à re-mailler).
    pub dirty: Vec<ChunkKey>,
}

thread_local! {
    /// Entités ciblables publiées par l'app (cf. l'en-tête du module).
    static TARGETS: std::cell::RefCell<Vec<ExplosionTarget>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// Dégâts en attente d'application par l'app.
    static PENDING_DAMAGE: std::cell::RefCell<Vec<EntityDamage>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// Drops en attente (`Block.popResource` par l'app).
    static PENDING_DROPS: std::cell::RefCell<Vec<ExplosionDrop>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// Particules de `finalizeExplosion` en attente (drainées par l'app).
    static PENDING_PARTICLES: std::cell::RefCell<Vec<ExplosionParticle>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Publie les entités ciblables (une fois par tick, avant le tick du monde).
pub fn set_targets(targets: Vec<ExplosionTarget>) {
    TARGETS.with(|slot| *slot.borrow_mut() = targets);
}

/// Vide les cibles publiées (changement de monde, tests).
pub fn clear_targets() {
    TARGETS.with(|slot| slot.borrow_mut().clear());
}

/// Nombre de cibles publiées (diagnostic).
pub fn target_count() -> usize {
    TARGETS.with(|slot| slot.borrow().len())
}

/// Retire les dégâts en attente (l'app les applique puis les oublie).
pub fn take_pending_entity_damage() -> Vec<EntityDamage> {
    PENDING_DAMAGE.with(|slot| std::mem::take(&mut *slot.borrow_mut()))
}

/// Vide la file de dégâts (tests).
pub fn clear_pending_entity_damage() {
    PENDING_DAMAGE.with(|slot| slot.borrow_mut().clear());
}

/// Retire les drops en attente (`Block.popResource` par l'app).
pub fn take_explosion_drops() -> Vec<ExplosionDrop> {
    PENDING_DROPS.with(|slot| std::mem::take(&mut *slot.borrow_mut()))
}

/// Vide la file de drops (tests).
pub fn clear_explosion_drops() {
    PENDING_DROPS.with(|slot| slot.borrow_mut().clear());
}

/// Retire les particules d'explosion en attente (`Explosion.finalizeExplosion`
/// → `Level.addParticle(EXPLOSION_EMITTER|EXPLOSION)`).
pub fn take_pending_explosion_particles() -> Vec<ExplosionParticle> {
    PENDING_PARTICLES.with(|slot| std::mem::take(&mut *slot.borrow_mut()))
}

/// Vide la file de particules (tests).
pub fn clear_pending_explosion_particles() {
    PENDING_PARTICLES.with(|slot| slot.borrow_mut().clear());
}

/// `Explosion.explode` + `finalizeExplosion` (interaction `DESTROY`) : détruit
/// les blocs, collecte les drops, amorce les TNT en chaîne et calcule les
/// dégâts des entités **publiées** ([`set_targets`]).
///
/// Sans source vive (`Explosion.source = null` → `getIndirectSourceEntity()`
/// nul) : un TNT détruit par cette explosion naît sans propriétaire. Pour une
/// source indirecte (creeper, lit, projectile, TNT…), utiliser
/// [`explode_with_source`] / [`explode_with_decay_source`] /
/// [`explode_keep_blocks_source`].
pub fn explode(world: &mut World, center: [f64; 3], radius: f32) -> ExplosionOutcome {
    explode_impl(world, center, radius, true, false, None, false, None)
}

/// Variante avec `Explosion.BlockInteraction.DESTROY_WITH_DECAY` (`decay =
/// true`, règles `blockExplosionDropDecay`/`mobExplosionDropDecay`/
/// `tntExplosionDropDecay`) : `survives_explosion` et `explosion_decay`
/// reçoivent le rayon d'explosion et réduisent les drops.
pub fn explode_with_decay(
    world: &mut World,
    center: [f64; 3],
    radius: f32,
    decay: bool,
) -> ExplosionOutcome {
    explode_impl(world, center, radius, true, decay, None, false, None)
}

/// Variante `mobGriefing = false` (`Explosion.BlockInteraction.KEEP`) : mêmes
/// dégâts aux entités et particules, **aucun bloc détruit** ni butin.
pub fn explode_keep_blocks(world: &mut World, center: [f64; 3], radius: f32) -> ExplosionOutcome {
    explode_impl(world, center, radius, false, false, None, false, None)
}

/// [`explode`] avec la source vive de l'explosion (`Explosion.source`) :
/// `Explosion.getIndirectSourceEntity()` est propagé aux TNT détruits
/// (`TntBlock.wasExploded` → `PrimedTnt.owner`). `TntOwner::Player` correspond
/// à un `Player` source, `TntOwner::Mob(kind)` à un `LivingEntity` source
/// (creeper, lit actionné par un mob…).
pub fn explode_with_source(
    world: &mut World,
    center: [f64; 3],
    radius: f32,
    source: Option<super::tnt::TntOwner>,
) -> ExplosionOutcome {
    explode_impl(world, center, radius, true, false, source, false, None)
}

/// [`explode_with_decay`] avec la source vive (`getIndirectSourceEntity`).
pub fn explode_with_decay_source(
    world: &mut World,
    center: [f64; 3],
    radius: f32,
    decay: bool,
    source: Option<super::tnt::TntOwner>,
) -> ExplosionOutcome {
    explode_impl(world, center, radius, true, decay, source, false, None)
}

/// [`explode_keep_blocks`] avec la source vive (`getIndirectSourceEntity`).
pub fn explode_keep_blocks_source(
    world: &mut World,
    center: [f64; 3],
    radius: f32,
    source: Option<super::tnt::TntOwner>,
) -> ExplosionOutcome {
    explode_impl(world, center, radius, false, false, source, false, None)
}

/// [`explode_with_decay_source`] pour un **crâne du Wither** (`WitherSkull`).
///
/// `dangerous = true` (crâne bleu, `WitherSkull.isDangerous`) reproduit
/// `getBlockExplosionResistance` : pour tout état non-air hors tag
/// `minecraft:wither_immune` (`WitherBoss.canDestroy`), la résistance est
/// plafonnée à `0.8` (`Math.min(0.8F, valeur)`), ce qui laisse le rayon 1.0
/// détruire davantage de blocs ; `dangerous = false` garde les résistances
/// Vanilla normales. Le rayon de l'explosion reste 1.0 dans les deux cas
/// (`WitherSkull.onHit`).
pub fn explode_wither_skull(
    world: &mut World,
    center: [f64; 3],
    radius: f32,
    destroy_blocks: bool,
    decay: bool,
    source: Option<super::tnt::TntOwner>,
    dangerous: bool,
) -> ExplosionOutcome {
    explode_impl(
        world,
        center,
        radius,
        destroy_blocks,
        decay,
        source,
        dangerous,
        None,
    )
}

/// [`explode_with_decay_source`] / [`explode_keep_blocks_source`] pour
/// l'explosion d'un **creeper** : `creeper_skulls` est le compteur
/// `droppedSkulls` partagé du creeper chargé (`None` creeper non chargé),
/// propagé dans chaque [`EntityDamage`] (voir [`EntityDamage::creeper_skulls`]).
pub fn explode_creeper(
    world: &mut World,
    center: [f64; 3],
    radius: f32,
    destroy_blocks: bool,
    decay: bool,
    source: Option<super::tnt::TntOwner>,
    creeper_skulls: Option<std::sync::Arc<crate::entity::drops::SharedCreeperSkulls>>,
) -> ExplosionOutcome {
    explode_impl(
        world,
        center,
        radius,
        destroy_blocks,
        decay,
        source,
        false,
        creeper_skulls,
    )
}

fn explode_impl(
    world: &mut World,
    center: [f64; 3],
    radius: f32,
    destroy_blocks: bool,
    decay: bool,
    source: Option<super::tnt::TntOwner>,
    dangerous_wither_skull: bool,
    creeper_skulls: Option<std::sync::Arc<crate::entity::drops::SharedCreeperSkulls>>,
) -> ExplosionOutcome {
    // `Explosion.explode` (l.124) : `level.gameEvent(source, EXPLODE, centre)`
    // avant de collecter les blocs (fréquence 15, capteurs sculk / Warden).
    crate::world::game_event::emit(
        world,
        crate::world::game_event::GameEvent::Explode,
        center,
        crate::world::game_event::GameEventContext::new(false, None),
    );
    let mut rng = world.random_tick_rng;
    let mut to_blow = if destroy_blocks {
        collect_blocks(world, center, radius, &mut rng, dangerous_wither_skull)
    } else {
        Vec::new()
    };

    // `Util.shuffle(toBlow, random)` (mélange de Fisher-Yates de Vanilla).
    if destroy_blocks {
        shuffle(&mut to_blow, &mut rng);
    }

    // Dégâts des entités publiées (boîte `rayon × 2 + 1` autour du centre) :
    // **avant** la destruction — Vanilla les calcule dans `Explosion.explode`
    // et ne casse les blocs qu'ensuite (`finalizeExplosion`), le `getSeenPercent`
    // voit donc les blocs encore en place.
    let targets = TARGETS.with(|slot| slot.borrow().clone());
    for target in &targets {
        if let Some(mut damage) =
            damage_for_target_with_source(world, center, radius, target, source)
        {
            if matches!(target.target, DamageTarget::Mob(_)) {
                damage.creeper_skulls = creeper_skulls.clone();
            }
            PENDING_DAMAGE.with(|slot| slot.borrow_mut().push(damage));
        }
    }

    let mut destroyed: Vec<Pos> = Vec::with_capacity(to_blow.len());
    let mut drops: Vec<ExplosionDrop> = Vec::new();
    let mut dirty: Vec<ChunkKey> = Vec::new();
    // Destruction groupée : les neighbor updates (et donc les `updateShape`
    // des voisins) sont drainés à la fin, comme le lot d'`Explosion.explode`
    // — sinon retirer le sol avant un panneau/tapie le ferait tomber hors du
    // lot d'explosion (butin dupliqué/absent de `destroyed`).
    let prev_defer = world.defer_neighbor_updates;
    world.defer_neighbor_updates = true;

    for pos in to_blow {
        let state = world.get_state_world(pos.0, pos.1, pos.2);
        if is_air_state(state) {
            continue;
        }
        let block = block_of_state(state);
        // `TntBlock.dropFromExplosion` = false + `wasExploded` : un TNT détruit
        // s'amorce avec un fuse court (chaîne), avant la mise à l'air.
        let drops_ok = if super::tnt::is_tnt_block(block) {
            // `TntBlock.wasExploded(level, pos, this)` :
            // `new PrimedTnt(..., explosion.getIndirectSourceEntity())`.
            // `Explosion.getIndirectSourceEntity` se réduit ici à `source`
            // (le TNT explosé transmet déjà `self.owner` via
            // `explode_with_decay_source`, un projectile transmet son tireur).
            super::tnt::prime_at_by(
                world,
                pos,
                super::tnt::TntTrigger::Explosion,
                source,
            );
            false
        } else {
            true
        };
        if drops_ok {
            let mut loot = block_drops(block, state, &mut rng, decay.then_some(radius));
            let mut extra = Vec::new();
            collect_block_entity_drops(
                world,
                pos,
                block,
                &mut rng,
                &mut loot,
                &mut extra,
            );
            for drop in loot {
                add_block_drop(&mut drops, drop, pos);
            }
            // `onRemove` des conteneurs (`Containers.dropContents`) et disque
            // du juke-box : entités séparées, jamais fusionnées aux drops de
            // table.
            drops.extend(extra);
        }
        destroy_block(world, pos, &mut dirty);
        destroyed.push(pos);
    }
    world.defer_neighbor_updates = prev_defer;
    if !prev_defer {
        for key in world.flush_neighbor_updates() {
            if !dirty.contains(&key) {
                dirty.push(key);
            }
        }
    }

    world.random_tick_rng = rng;
    PENDING_DROPS.with(|slot| slot.borrow_mut().extend(drops.iter().cloned()));
    // `Explosion.finalizeExplosion` : entité `EXPLOSION_EMITTER` au centre
    // (rayon >= 2, interaction avec les blocs) sinon `EXPLOSION` directe.
    PENDING_PARTICLES.with(|slot| {
        slot.borrow_mut().push(ExplosionParticle {
            center,
            radius,
            emitter: destroy_blocks && radius >= 2.0,
        })
    });
    ExplosionOutcome {
        center,
        radius,
        destroyed,
        drops,
        dirty,
    }
}

/// `Explosion.explode` (partie blocs) : rayons de la coquille 16³, `f` décru
/// par la résistance des blocs traversés ; renvoie les blocs `f > 0`.
fn collect_blocks(
    world: &World,
    center: [f64; 3],
    radius: f32,
    rng: &mut u32,
    dangerous_wither_skull: bool,
) -> Vec<Pos> {
    let mut out: Vec<Pos> = Vec::new();
    // Déduplication O(1) des positions (même ordre d'insertion que le
    // `ObjectArrayList.contains` Vanilla) : sur une explosion de rayon 4+ la
    // coquille 16³ croise des centaines de blocs et le `Vec::contains` linéaire
    // devenait quadratique.
    let mut seen: PosSet = PosSet::default();
    for j in 0..RAY_GRID {
        for k in 0..RAY_GRID {
            for l in 0..RAY_GRID {
                if j != 0
                    && j != RAY_GRID - 1
                    && k != 0
                    && k != RAY_GRID - 1
                    && l != 0
                    && l != RAY_GRID - 1
                {
                    continue;
                }
                let (mut dx, mut dy, mut dz) = (
                    j as f64 / (RAY_GRID - 1) as f64 * 2.0 - 1.0,
                    k as f64 / (RAY_GRID - 1) as f64 * 2.0 - 1.0,
                    l as f64 / (RAY_GRID - 1) as f64 * 2.0 - 1.0,
                );
                let len = (dx * dx + dy * dy + dz * dz).sqrt();
                dx /= len;
                dy /= len;
                dz /= len;
                let mut f = radius * (0.7 + crate::entity::rand01(rng) * 0.6);
                let (mut x, mut y, mut z) = (center[0], center[1], center[2]);
                while f > 0.0 {
                    let pos = (x.floor() as i32, y.floor() as i32, z.floor() as i32);
                    if pos.1 < 0 || pos.1 >= CHUNK_SIZE_Y as i32 {
                        break;
                    }
                    let state = world.get_state_world(pos.0, pos.1, pos.2);
                    // `ExplosionDamageCalculator.getBlockExplosionResistance` :
                    // bloc vide **et** sans fluide ⇒ aucune atténuation.
                    if !(is_air_state(state) && fluid_of_state(state).is_none()) {
                        let mut resistance = resistance_of(state);
                        if dangerous_wither_skull
                            && !is_air_state(state)
                            && !crate::world::gen::tags::is_in_tag(
                                "minecraft:wither_immune",
                                block_of_state(state),
                            )
                        {
                            resistance = resistance.min(0.8);
                        }
                        f -= (resistance + 0.3) * RAY_BLOCK_DECAY;
                    }
                    // `shouldBlockExplode` (défaut : true) : collecté si `f > 0`.
                    if f > 0.0 && !is_air_state(state) && seen.insert(pos) {
                        out.push(pos);
                    }
                    x += dx * RAY_STEP as f64;
                    y += dy * RAY_STEP as f64;
                    z += dz * RAY_STEP as f64;
                    // Décrémentation du `for` Vanilla (chaque pas, air compris).
                    f -= RAY_STEP_DECAY;
                }
            }
        }
    }
    out
}

/// Résistance à l'explosion d'un état (`blocks.json` ; fluides 100).
fn resistance_of(state: u16) -> f32 {
    if let Some(_fluid) = fluid_of_state(state) {
        return FLUID_RESISTANCE;
    }
    let block = block_of_state(state);
    crate::minecraft_data::block_by_id(block)
        .map(|b| b.resistance)
        .unwrap_or(0.0)
}

/// Mise à l'air d'un bloc détruit (`setBlock(..., 3)` : notification de
/// voisinage groupée + chunk sale) — **sans** l'interception TNT de
/// `world::block::edit_world` : le TNT de l'explosion a déjà été amorcé
/// ci-dessus (fuse de chaîne), un second amorçage est impossible.
fn destroy_block(world: &mut World, pos: Pos, dirty: &mut Vec<ChunkKey>) {
    if world.set_state_world_no_update(pos.0, pos.1, pos.2, BLOCK_AIR) {
        world.queue_neighbor_update(pos);
        let key = crate::world::tick::chunk_key_of(pos);
        if !dirty.contains(&key) {
            dirty.push(key);
        }
    }
}

/// `Explosion.finalizeExplosion` : butin d'un bloc (`getDrops` avec outil vide ;
/// `survives_explosion` et `explosion_decay` reçoivent `explosion_radius` en
/// `DESTROY_WITH_DECAY`, sinon permissifs comme `tntExplosionDropDecay` par
/// défaut).
fn block_drops(
    block: u16,
    state: u16,
    rng: &mut u32,
    explosion_radius: Option<f32>,
) -> Vec<LootDrop> {
    let name = crate::minecraft_data::block_name(block);
    if crate::minecraft_data::loot::has_block_table(name) {
        let mut ctx = crate::minecraft_data::loot::LootContext::with_state(state);
        if let Some(radius) = explosion_radius {
            ctx = ctx.with_explosion_radius(radius);
        }
        return crate::minecraft_data::loot::roll_block_drops(name, &ctx, rng);
    }
    // Repli Prismarine (blocs sans table extraite), comme
    // `app::gameplay::resolve_block_drops_state`.
    let mut out = Vec::new();
    for d in crate::minecraft_data::drops(block) {
        if crate::entity::rand01(rng) > d.chance {
            continue;
        }
        let span = d.max.saturating_sub(d.min);
        let extra = if span > 0 {
            ((crate::entity::rand01(rng) * (span + 1) as f32) as u32).min(span)
        } else {
            0
        };
        let count = (d.min + extra).min(crate::inventory::MAX_STACK as u32) as u8;
        if count == 0 {
            continue;
        }
        if let Some(b) = crate::minecraft_data::id_by_name(&d.item) {
            out.push(LootDrop::stack_only(ItemStack::new(b, count)));
        } else if let Some(i) =
            crate::minecraft_data::item_id_by_name(&d.item).and_then(|i| u16::try_from(i).ok())
        {
            out.push(LootDrop::stack_only(ItemStack::new_item(i, count)));
        }
    }
    out
}

/// Attache `copy_name`/`copy_nbt`/`set_contents` à l'item de bloc de la table
/// de butin (pile unique ou d'identifiant `block`).
fn attach_loot_meta(loot: &mut [LootDrop], block: u16, meta: Option<ItemMeta>) {
    let Some(meta) = meta.filter(|m| !m.is_empty()) else {
        return;
    };
    let mut matched = false;
    for drop in loot.iter_mut() {
        if drop.stack.id == block && !drop.stack.item {
            drop.meta = Some(meta.clone());
            matched = true;
        }
    }
    if !matched && loot.len() == 1 {
        loot[0].meta = Some(meta);
    }
}

/// Butin hors table de l'explosion : métadonnées de l'item de bloc
/// (`copy_name`/`copy_nbt`, `set_contents` des boîtes de shulker) et contenus
/// lâchés par `onRemove` (conteneurs, alambic, feu de camp, bureau, juke-box,
/// livres de bibliothèque sculptée). Les piles de contenu sont ajoutées dans
/// `extra` sans fusion (`Containers.dropContents` → `Block.popResource`).
fn collect_block_entity_drops(
    world: &World,
    pos: Pos,
    block: u16,
    rng: &mut u32,
    loot: &mut [LootDrop],
    extra: &mut Vec<ExplosionDrop>,
) {
    use super::BlockEntity;

    // Bannière, tête de joueur et table d'enchantement : le NBT du block
    // entity est recopié dans l'item avant sa destruction.
    let tile_meta = match super::get(pos) {
        Some(BlockEntity::Banner(b)) => Some(b.item_meta()),
        Some(BlockEntity::Skull(s)) => s.item_meta(block),
        Some(BlockEntity::EnchantingTable(e)) => e.custom_name.clone().map(|custom_name| {
            ItemMeta {
                custom_name: Some(custom_name),
                ..ItemMeta::default()
            }
        }),
        // `BaseContainerBlockEntity` : `copy_name` de la table de butin du
        // bloc (coffre, tonneau, fourneau, entonnoir, distributeur, balise,
        // alambic) recopie le `CustomName` latéral dans l'item lâché.
        _ if super::is_lockable_container_block(block) => {
            super::container_custom_name(pos).map(|custom_name| ItemMeta {
                custom_name: Some(custom_name),
                ..ItemMeta::default()
            })
        }
        _ => None,
    };
    if let Some(meta) = tile_meta {
        attach_loot_meta(loot, block, Some(meta));
        super::forget(pos);
    }

    // Boîte de shulker : `ShulkerBoxBlock.getDrops` → `set_contents` +
    // `saveToItem` (27 slots, métadonnées imbriquées, nom personnalisé, table
    // de butin tirée si nécessaire). Le contenu ne tombe pas séparément.
    if super::shulker_box::is_shulker_box_block(block) {
        match super::take(pos) {
            Some(BlockEntity::ShulkerBox(mut state)) => {
                if state.loot_table.is_none() {
                    if let Some(entry) = super::take_pending_chest_loot_entry(pos) {
                        state.loot_table = Some(entry.table);
                        state.loot_table_seed = entry.seed;
                    }
                }
                state.unpack_loot_with_luck_at(Some(pos), 0.0, rng);
                let metas = crate::container::block_entity_meta_at(pos)
                    .unwrap_or_else(|| vec![None; super::SHULKER_BOX_SLOTS]);
                let meta = super::shulker_box::item_meta_from_state(
                    &state,
                    &metas,
                    |slot| super::raw_item_meta_at(pos, slot),
                );
                super::clear_item_meta(pos);
                attach_loot_meta(loot, block, (!meta.is_empty()).then_some(meta));
            }
            Some(other) => super::store(pos, other),
            None => {}
        }
        return;
    }

    let is_chest = super::chest::is_chest_block(block);
    let has_contents = is_chest
        || super::hopper::is_hopper_block(block)
        || crate::container::furnace::is_furnace_block(block)
        || super::barrel::is_barrel_block(block)
        || super::dispenser::is_dispenser_block(block)
        || super::dispenser::is_dropper_block(block)
        || super::campfire::is_campfire_block(block)
        || super::chiseled_bookshelf::is_block(block)
        || super::lectern::is_block(block)
        || super::jukebox::is_jukebox_block(block)
        || crate::minecraft_data::block_name(block) == "brewing_stand";
    if !has_contents {
        return;
    }
    // Livre du bureau et disque du juke-box : leurs métadonnées vivent dans
    // l'état lui-même / la table latérale et `drop_at` ne rend que la pile.
    let content_meta = match super::get(pos) {
        Some(BlockEntity::Jukebox(j)) => j
            .meta
            .clone()
            .or_else(|| super::item_meta_at(pos, 0)),
        Some(BlockEntity::Lectern(l)) => l
            .meta
            .clone()
            .or_else(|| super::item_meta_at(pos, 0)),
        _ => None,
    }
    .filter(|m| !m.is_empty());
    let partner = if is_chest {
        super::chest::find_partner(pos, |x, y, z| world.get_block_world(x, y, z))
    } else {
        None
    };
    let direct_item = super::jukebox::is_jukebox_block(block)
        || super::lectern::is_block(block);
    for stack in super::drop_at(pos, partner, rng) {
        extra.push(ExplosionDrop {
            pos,
            stack,
            meta: content_meta.clone(),
            bypasses_do_tile_drops: direct_item,
        });
    }
}

/// `Explosion.addBlockDrops` : fusionne le drop dans les piles de même item
/// **et même `ItemMeta`** (plafonnées à 16 par fusion, comme
/// `ItemEntity.merge(..., 16)`), sinon nouvelle entrée à la position du bloc.
fn add_block_drop(out: &mut Vec<ExplosionDrop>, drop: LootDrop, pos: Pos) {
    let mut stack = drop.stack;
    if stack.is_empty() {
        return;
    }
    let meta = drop.meta.filter(|m| !m.is_empty());
    for existing in out.iter_mut() {
        if existing.meta == meta && existing.stack.same_kind(stack) {
            let cap = existing.stack.max_stack().min(MAX_MERGED_DROP);
            if existing.stack.count < cap {
                let moved = stack.count.min(cap - existing.stack.count);
                existing.stack.count += moved;
                stack.count -= moved;
                if stack.count == 0 {
                    return;
                }
            }
        }
    }
    out.push(ExplosionDrop {
        pos,
        stack,
        meta,
        bypasses_do_tile_drops: false,
    });
}

/// `Explosion.getSeenPercent` : fraction des échantillons de l'AABB de l'entité
/// qui voient le centre (`level.clip` en `COLLIDER`, `Fluid.NONE`).
fn seen_percent(world: &World, center: [f64; 3], target: &ExplosionTarget) -> f32 {
    let min = target.aabb_min;
    let max = target.aabb_max;
    let d0 = 1.0 / ((max[0] - min[0]) as f64 * 2.0 + 1.0);
    let d1 = 1.0 / ((max[1] - min[1]) as f64 * 2.0 + 1.0);
    let d2 = 1.0 / ((max[2] - min[2]) as f64 * 2.0 + 1.0);
    if d0 < 0.0 || d1 < 0.0 || d2 < 0.0 {
        return 0.0;
    }
    let d3 = (1.0 - (1.0 / d0).floor() * d0) / 2.0;
    let d4 = (1.0 - (1.0 / d2).floor() * d2) / 2.0;
    let (mut seen, mut total) = (0u32, 0u32);
    let mut f5 = 0.0;
    while f5 <= 1.0 {
        let mut f6 = 0.0;
        while f6 <= 1.0 {
            let mut f7 = 0.0;
            while f7 <= 1.0 {
                let sample = [
                    (lerp(f5, min[0] as f64, max[0] as f64) + d3) as f32,
                    lerp(f6, min[1] as f64, max[1] as f64) as f32,
                    (lerp(f7, min[2] as f64, max[2] as f64) + d4) as f32,
                ];
                if !clip_blocks(world, sample, center) {
                    seen += 1;
                }
                total += 1;
                f7 += d2;
            }
            f6 += d1;
        }
        f5 += d0;
    }
    if total == 0 {
        0.0
    } else {
        seen as f32 / total as f32
    }
}

fn lerp(t: f64, a: f64, b: f64) -> f64 {
    a + t * (b - a)
}

/// Clip `COLLIDER` d'un segment (échantillon → centre) : `true` si une forme de
/// collision est rencontrée. Implémentation locale (sans le side-channel du
/// raycast de sélection) ; formes par **état** (`block_collision_boxes_for_state_at`).
fn clip_blocks(world: &World, from: [f32; 3], to: [f64; 3]) -> bool {
    let from = Point3::new(from[0], from[1], from[2]);
    let to = Point3::new(to[0] as f32, to[1] as f32, to[2] as f32);
    let delta = to - from;
    let dist = delta.magnitude();
    if dist < 1.0e-6 {
        return false;
    }
    let dir = delta / dist;
    // DDA borné : les voxels traversés par le segment.
    let mut x = from.x.floor() as i32;
    let mut y = from.y.floor() as i32;
    let mut z = from.z.floor() as i32;
    let step = |d: f32| {
        if d > 0.0 {
            1
        } else if d < 0.0 {
            -1
        } else {
            0
        }
    };
    let (sx, sy, sz) = (step(dir.x), step(dir.y), step(dir.z));
    let mut t_max = [
        if sx != 0 {
            ((if sx > 0 { x + 1 } else { x }) as f32 - from.x) / dir.x
        } else {
            f32::INFINITY
        },
        if sy != 0 {
            ((if sy > 0 { y + 1 } else { y }) as f32 - from.y) / dir.y
        } else {
            f32::INFINITY
        },
        if sz != 0 {
            ((if sz > 0 { z + 1 } else { z }) as f32 - from.z) / dir.z
        } else {
            f32::INFINITY
        },
    ];
    let t_delta = [
        if sx != 0 {
            (1.0 / dir.x).abs()
        } else {
            f32::INFINITY
        },
        if sy != 0 {
            (1.0 / dir.y).abs()
        } else {
            f32::INFINITY
        },
        if sz != 0 {
            (1.0 / dir.z).abs()
        } else {
            f32::INFINITY
        },
    ];
    let mut t_enter = 0.0f32;
    while t_enter <= dist {
        for b in block_collision_boxes_for_state_at(world, x, y, z) {
            let min = [x as f32 + b[0], y as f32 + b[1], z as f32 + b[2]];
            let max = [x as f32 + b[3], y as f32 + b[4], z as f32 + b[5]];
            if segment_hits_box(from, dir, min, max, t_enter, dist) {
                return true;
            }
        }
        // Avance au prochain plan de voxel (sortie si le segment est fini).
        let (next, axis) = if t_max[0] <= t_max[1] && t_max[0] <= t_max[2] {
            (t_max[0], 0)
        } else if t_max[1] <= t_max[2] {
            (t_max[1], 1)
        } else {
            (t_max[2], 2)
        };
        if !next.is_finite() || next > dist {
            break;
        }
        t_enter = next;
        match axis {
            0 => {
                x += sx;
                t_max[0] += t_delta[0];
            }
            1 => {
                y += sy;
                t_max[1] += t_delta[1];
            }
            _ => {
                z += sz;
                t_max[2] += t_delta[2];
            }
        }
    }
    false
}

/// Intersection segment/AABB (méthode des slabs) restreinte à `[t0, t1]`.
fn segment_hits_box(
    origin: Point3<f32>,
    dir: Vector3<f32>,
    min: [f32; 3],
    max: [f32; 3],
    t0: f32,
    t1: f32,
) -> bool {
    let o = [origin.x, origin.y, origin.z];
    let d = [dir.x, dir.y, dir.z];
    let mut tmin = t0;
    let mut tmax = t1;
    for axis in 0..3 {
        if d[axis].abs() < 1.0e-9 {
            if o[axis] < min[axis] - 1.0e-4 || o[axis] > max[axis] + 1.0e-4 {
                return false;
            }
            continue;
        }
        let inv = 1.0 / d[axis];
        let mut ta = (min[axis] - o[axis]) * inv;
        let mut tb = (max[axis] - o[axis]) * inv;
        if ta > tb {
            std::mem::swap(&mut ta, &mut tb);
        }
        tmin = tmin.max(ta);
        tmax = tmax.min(tb);
        if tmin > tmax {
            return false;
        }
    }
    true
}

/// `Explosion.explode` (partie entités, Vanilla) pour **une** cible :
/// `d12 = distance/(rayon × 2)` (position des pieds), direction prise depuis
/// les **yeux** (sauf TNT), `d10 = (1 − d12) × vu`, dégâts
/// `(d10² + d10)/2 × 7 × rayon × 2 + 1` (tronqués), recul `direction × d10`.
/// `None` hors de portée (`d12 > 1` ou distance nulle).
pub fn damage_for_target(
    world: &World,
    center: [f64; 3],
    radius: f32,
    target: &ExplosionTarget,
) -> Option<EntityDamage> {
    damage_for_target_with_source(world, center, radius, target, None)
}

/// Variante de [`damage_for_target`] portant l'auteur indirect de
/// l'explosion (`Explosion.getDamageSource().getEntity()`) pour attribuer
/// dégâts/butin/ripostes comme Vanilla.
pub fn damage_for_target_with_source(
    world: &World,
    center: [f64; 3],
    radius: f32,
    target: &ExplosionTarget,
    source: Option<super::tnt::TntOwner>,
) -> Option<EntityDamage> {
    let f2 = radius * 2.0;
    let (cx, cy, cz) = (center[0], center[1], center[2]);
    let (px, py, pz) = (
        target.position[0] as f64,
        target.position[1] as f64,
        target.position[2] as f64,
    );
    let dist_sq = (px - cx) * (px - cx) + (py - cy) * (py - cy) + (pz - cz) * (pz - cz);
    let d12 = dist_sq.sqrt() / f2 as f64;
    if d12 > 1.0 {
        return None;
    }
    let dx = px - cx;
    let dy = (target.position[1] + target.eye_height) as f64 - cy;
    let dz = pz - cz;
    let d13 = (dx * dx + dy * dy + dz * dz).sqrt();
    if d13 == 0.0 {
        return None;
    }
    let (nx, ny, nz) = (dx / d13, dy / d13, dz / d13);
    let seen = seen_percent(world, center, target);
    let d10 = (1.0 - d12) * seen as f64;
    let damage = ((d10 * d10 + d10) / 2.0 * 7.0 * f2 as f64 + 1.0) as i32 as f32;
    Some(EntityDamage {
        target: target.target,
        damage,
        knockback: [(nx * d10) as f32, (ny * d10) as f32, (nz * d10) as f32],
        source,
        creeper_skulls: None,
    })
}

/// Mélange de Fisher-Yates (`Util.shuffle`, `RandomSource.nextInt(bound)`).
fn shuffle(list: &mut [Pos], rng: &mut u32) {
    for i in (1..list.len()).rev() {
        let j = crate::entity::rand_int(rng, (i + 1) as u32) as usize;
        list.swap(i, j);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block_entity::{test_lock, tnt};
    use crate::world::chunk::{Chunk, BLOCK_STONE};
    use std::sync::{Arc, Mutex};

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    /// Monde à un chunk vide + sol de pierre à y=299 (16×16).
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

    fn player_target(pos: [f32; 3]) -> ExplosionTarget {
        ExplosionTarget {
            target: DamageTarget::Player,
            position: pos,
            eye_height: 1.62,
            aabb_min: [pos[0] - 0.3, pos[1], pos[2] - 0.3],
            aabb_max: [pos[0] + 0.3, pos[1] + 1.8, pos[2] + 0.3],
        }
    }

    /// Rayon 4 : les blocs proches sont détruits, au-delà du rayon ils
    /// survivent ; l'obsidienne (résistance 1200) bloque le rayon.
    #[test]
    fn explosion_radius_and_resistance() {
        data();
        let _guard = test_lock();
        clear_targets();
        clear_explosion_drops();
        let mut world = flat_world(1);
        // Centre au-dessus du sol : les pierres dans le rayon sautent.
        let outcome = explode(&mut world, [8.5, 300.5, 8.5], 4.0);
        assert!(!outcome.destroyed.is_empty(), "des blocs détruits");
        assert_eq!(
            world.get_block_world(8, 299, 8),
            BLOCK_AIR,
            "le sol sous le centre est détruit"
        );
        assert_eq!(
            world.get_block_world(0, 299, 0),
            BLOCK_STONE,
            "un bloc à ~12 blocs survit (rayon 4)"
        );

        // Obsidienne juste sous le centre : résistance 1200, jamais détruite.
        let mut world = flat_world(2);
        world.set_block_world(8, 299, 8, crate::world::chunk::BLOCK_OBSIDIAN);
        let outcome = explode(&mut world, [8.5, 300.5, 8.5], 4.0);
        assert_eq!(
            world.get_block_world(8, 299, 8),
            crate::world::chunk::BLOCK_OBSIDIAN,
            "obsidienne résistante"
        );
        assert!(
            !outcome.destroyed.contains(&(8, 299, 8)),
            "l'obsidienne n'est pas dans la liste"
        );
        clear_explosion_drops();
    }

    /// Crâne du Wither : rayon 1.0, et un crâne **bleu** (`dangerous = true`)
    /// applique la résistance plafonnée à 0.8 de `WitherSkull.
    /// getBlockExplosionResistance` pour tout état non-air hors
    /// `minecraft:wither_immune` (la pierre ordinaire ne cède pas au crâne
    /// normal, mais cède au bleu ; le bedrock reste immunisé).
    #[test]
    fn wither_skull_explosion_dangerous_resistance_et_immunite() {
        data();
        let _guard = test_lock();
        clear_targets();
        clear_explosion_drops();
        let center = [8.5, 300.5, 8.5];

        // Crâne normal : la pierre (résistance 6) absorbe le rayon 1.0.
        let mut world = flat_world(4);
        world.set_block_world(8, 300, 8, BLOCK_STONE);
        let outcome = explode_wither_skull(&mut world, center, 1.0, true, false, None, false);
        assert_eq!(
            world.get_block_world(8, 300, 8),
            BLOCK_STONE,
            "crâne normal : pierre conservée"
        );
        assert!(outcome.destroyed.is_empty());

        // Crâne bleu dangereux : résistance plafonnée à 0.8 → pierre détruite.
        let mut world = flat_world(5);
        world.set_block_world(8, 300, 8, BLOCK_STONE);
        let outcome = explode_wither_skull(&mut world, center, 1.0, true, false, None, true);
        assert_eq!(
            world.get_block_world(8, 300, 8),
            BLOCK_AIR,
            "crâne bleu : pierre détruite (résistance min(0.8, 6))"
        );
        assert!(outcome.destroyed.contains(&(8, 300, 8)));

        // `wither_immune` : le bedrock garde sa résistance et survit au bleu.
        let bedrock = crate::minecraft_data::id_by_name("bedrock").unwrap();
        let mut world = flat_world(6);
        world.set_block_world(8, 300, 8, bedrock);
        let outcome = explode_wither_skull(&mut world, center, 1.0, true, false, None, true);
        assert_eq!(
            world.get_block_world(8, 300, 8),
            bedrock,
            "bedrock wither_immune : résistance non plafonnée"
        );
        assert!(!outcome.destroyed.contains(&(8, 300, 8)));
        clear_explosion_drops();
    }

    /// Drops : la pierre détruite donne des cobblestones dans la file
    /// (`Block.popResource` côté app), fusionnées par paquets de 16.
    #[test]
    fn explosion_collects_block_drops() {
        data();
        let _guard = test_lock();
        clear_explosion_drops();
        let mut world = flat_world(3);
        let outcome = explode(&mut world, [8.5, 300.5, 8.5], 4.0);
        assert!(!outcome.drops.is_empty(), "des drops collectés");
        let cobble = crate::minecraft_data::id_by_name("cobblestone").expect("cobblestone");
        let total: u32 = outcome
            .drops
            .iter()
            .filter(|d| d.stack.id == cobble && !d.stack.item)
            .map(|d| d.stack.count as u32)
            .sum();
        assert!(total > 0, "la pierre donne de la cobblestone ({total})");
        assert!(
            outcome.drops.iter().all(|d| d.stack.count <= 16),
            "fusion plafonnée à 16 par pile"
        );
        let queued = take_explosion_drops();
        assert_eq!(
            queued.len(),
            outcome.drops.len(),
            "drops en attente pour l'app"
        );
        assert!(take_explosion_drops().is_empty(), "drainés une seule fois");
    }

    /// `DESTROY_WITH_DECAY` : rayons identiques, `survives_explosion` réduit
    /// le butin de pierre à environ 1/4 pour un rayon de 4.
    #[test]
    fn explosion_decay_reduces_block_drops() {
        data();
        let _guard = test_lock();
        clear_explosion_drops();
        let cobble = crate::minecraft_data::id_by_name("cobblestone").expect("cobblestone");
        let mut full_world = flat_world(9);
        full_world.random_tick_rng = 0x1234_5678;
        let full = explode(&mut full_world, [8.5, 300.5, 8.5], 4.0);
        let full_count: u32 = full
            .drops
            .iter()
            .filter(|d| d.stack.id == cobble && !d.stack.item)
            .map(|d| d.stack.count as u32)
            .sum();
        clear_explosion_drops();

        let mut decay_world = flat_world(9);
        decay_world.random_tick_rng = 0x1234_5678;
        let decayed =
            explode_with_decay(&mut decay_world, [8.5, 300.5, 8.5], 4.0, true);
        let decay_count: u32 = decayed
            .drops
            .iter()
            .filter(|d| d.stack.id == cobble && !d.stack.item)
            .map(|d| d.stack.count as u32)
            .sum();
        assert!(full_count > 0, "sans décroissance : {full_count}");
        assert!(
            decay_count > 0 && decay_count < full_count,
            "décroissance : {decay_count} < {full_count}"
        );
        clear_explosion_drops();
    }

    /// Butin des block entities : contenus de conteneurs et disque du juke-box
    /// tombent séparément ; boîte de shulker, bannière et pile de livre/disque
    /// conservent leurs métadonnées (`ItemMeta`).
    #[test]
    fn explosion_drops_block_entity_contents_and_metadata() {
        use crate::minecraft_data::{BannerPatternInstance, ItemMeta};
        use crate::world::block_entity::{
            self, BannerState, BlockEntity, ChestState, JukeboxState, ShulkerBoxState,
        };
        data();
        let _guard = test_lock();
        clear_explosion_drops();
        block_entity::clear_registry();
        crate::container::clear_all_block_entity_meta();
        let mut world = flat_world(8);

        // Coffre avec 3 pierres.
        let chest_id = crate::minecraft_data::id_by_name("chest").unwrap();
        world.set_state_world(8, 300, 8, crate::world::block::default_state(chest_id));
        let mut chest = ChestState::single();
        chest.slots[0] = ItemStack::new(BLOCK_STONE, 3);
        block_entity::store((8, 300, 8), BlockEntity::Chest(chest));

        // Boîte de shulker rouge décorée contenant 5 diamants.
        let shulker_id = crate::minecraft_data::id_by_name("red_shulker_box").unwrap();
        world.set_state_world(7, 300, 8, crate::world::block::default_state(shulker_id));
        let mut shulker = ShulkerBoxState::new();
        let diamond = crate::minecraft_data::item_id_by_name("diamond").unwrap() as u16;
        shulker.slots[0] = ItemStack::new_item(diamond, 5);
        shulker.custom_name = Some("Sac".to_string());
        block_entity::store((7, 300, 8), BlockEntity::ShulkerBox(shulker));

        // Juke-box avec un disque nommé.
        let jukebox_id = crate::minecraft_data::id_by_name("jukebox").unwrap();
        world.set_state_world(9, 300, 8, crate::world::block::default_state(jukebox_id));
        let mut jukebox = JukeboxState::new();
        let record =
            crate::minecraft_data::item_id_by_name("music_disc_cat").unwrap() as u16;
        jukebox.item = ItemStack::new_item(record, 1);
        jukebox.meta = Some(ItemMeta {
            custom_name: Some("Air".to_string()),
            ..ItemMeta::default()
        });
        block_entity::store((9, 300, 8), BlockEntity::Jukebox(jukebox));

        // Bannière blanche à un motif.
        let banner_id = crate::minecraft_data::id_by_name("white_banner").unwrap();
        world.set_state_world(8, 300, 7, crate::world::block::default_state(banner_id));
        let mut banner = BannerState::new(0);
        banner.patterns.push(BannerPatternInstance::new("cre", 14));
        block_entity::store((8, 300, 7), BlockEntity::Banner(banner));

        // Bureau de lecture avec un livre nommé (item direct `popBook`).
        let lectern_id = crate::minecraft_data::id_by_name("lectern").unwrap();
        world.set_state_world(7, 300, 7, crate::world::block::default_state(lectern_id));
        let book_id = crate::minecraft_data::item_id_by_name("writable_book").unwrap() as u16;
        let mut lectern = crate::world::block_entity::LecternState::new();
        lectern.book = ItemStack::new_item(book_id, 1);
        lectern.meta = Some(ItemMeta {
            custom_name: Some("Carnet".to_string()),
            ..ItemMeta::default()
        });
        block_entity::store((7, 300, 7), BlockEntity::Lectern(lectern));

        let outcome = explode(&mut world, [8.5, 300.5, 8.5], 4.0);
        for pos in [
            (8, 300, 8),
            (7, 300, 8),
            (9, 300, 8),
            (8, 300, 7),
            (7, 300, 7),
        ] {
            assert!(outcome.destroyed.contains(&pos), "bloc {pos:?} détruit");
        }

        // Coffre : item de bloc et contenu séparé (non fusionnés).
        let chest_drops: Vec<_> = outcome
            .drops
            .iter()
            .filter(|d| d.pos == (8, 300, 8))
            .collect();
        assert!(chest_drops
            .iter()
            .any(|d| d.stack.id == chest_id && !d.stack.item && d.stack.count == 1));
        assert!(chest_drops
            .iter()
            .any(|d| d.stack.id == BLOCK_STONE && d.stack.count == 3));
        assert!(chest_drops.iter().all(|d| !d.bypasses_do_tile_drops));

        // Shulker : l'item porte `BlockEntityTag.Items` + nom personnalisé.
        let shulker_drop = outcome
            .drops
            .iter()
            .find(|d| d.pos == (7, 300, 8) && d.stack.id == shulker_id)
            .expect("boîte de shulker");
        let shulker_meta = shulker_drop.meta.as_ref().expect("métadonnées shulker");
        assert!(!shulker_drop.bypasses_do_tile_drops);
        assert_eq!(shulker_meta.custom_name.as_deref(), Some("Sac"));
        assert_eq!(shulker_meta.block_entity_items.len(), 1);
        assert_eq!(shulker_meta.block_entity_items[0].id, "minecraft:diamond");
        assert_eq!(shulker_meta.block_entity_items[0].count, 5);
        assert!(
            !outcome
                .drops
                .iter()
                .any(|d| d.pos == (7, 300, 8) && d.stack.id == diamond),
            "contenu non lâché séparément"
        );

        // Juke-box : bloc + disque avec son nom.
        assert!(outcome
            .drops
            .iter()
            .any(|d| d.pos == (9, 300, 8) && d.stack.id == jukebox_id));
        let record_drop = outcome
            .drops
            .iter()
            .find(|d| d.pos == (9, 300, 8) && d.stack.item && d.stack.id == record)
            .expect("disque");
        assert_eq!(
            record_drop.meta.as_ref().and_then(|m| m.custom_name.as_deref()),
            Some("Air")
        );
        assert!(
            record_drop.bypasses_do_tile_drops,
            "le disque du juke-box est une entité d'item directe"
        );

        // Bannière : motifs recopiés.
        let banner_drop = outcome
            .drops
            .iter()
            .find(|d| d.pos == (8, 300, 7) && d.stack.id == banner_id)
            .expect("bannière");
        let patterns = &banner_drop.meta.as_ref().expect("motifs").patterns;
        assert_eq!(patterns.len(), 1);
        assert_eq!(patterns[0].pattern, "cre");
        assert!(!banner_drop.bypasses_do_tile_drops);

        // Bureau : le livre (`popBook`) garde son tag et échappe à
        // `doTileDrops` ; le bloc bureau y reste soumis.
        let book_drop = outcome
            .drops
            .iter()
            .find(|d| d.pos == (7, 300, 7) && d.stack.item && d.stack.id == book_id)
            .expect("livre du bureau");
        assert_eq!(
            book_drop
                .meta
                .as_ref()
                .and_then(|m| m.custom_name.as_deref()),
            Some("Carnet")
        );
        assert!(book_drop.bypasses_do_tile_drops);
        let lectern_drop = outcome
            .drops
            .iter()
            .find(|d| d.pos == (7, 300, 7) && d.stack.id == lectern_id)
            .expect("bloc bureau");
        assert!(!lectern_drop.bypasses_do_tile_drops);

        // File en attente : mêmes métadonnées, drain unique.
        let queued = take_explosion_drops();
        assert_eq!(queued.len(), outcome.drops.len());
        let queued_shulker = queued
            .iter()
            .find(|d| d.pos == (7, 300, 8) && d.stack.id == shulker_id)
            .expect("shulker en file");
        assert_eq!(queued_shulker.meta, shulker_drop.meta);
        assert!(take_explosion_drops().is_empty());

        // Les block entities détruits sont oubliés.
        for pos in [
            (8, 300, 8),
            (7, 300, 8),
            (9, 300, 8),
            (8, 300, 7),
            (7, 300, 7),
        ] {
            assert!(block_entity::get(pos).is_none(), "état {pos:?} oublié");
        }
        block_entity::clear_registry();
        crate::container::clear_all_block_entity_meta();
    }

    /// Un TNT détruit par l'explosion s'amorce en chaîne (fuse court), sans
    /// drop d'item. Géométrie déterministe : le TNT est sous le centre, un des
    /// rayons (j = l = 7, k = 0) le traverse.
    #[test]
    fn explosion_chains_tnt_without_drop() {
        data();
        let _guard = test_lock();
        clear_explosion_drops();
        tnt::clear_primed();
        let mut world = flat_world(4);
        world.set_block_world(8, 300, 8, tnt::tnt_block_id().unwrap());
        explode(&mut world, [8.5, 301.5, 8.5], 4.0);
        let primed = tnt::take_primed();
        assert_eq!(primed.len(), 1, "TNT en chaîne amorcé");
        assert!(
            (10..=29).contains(&primed[0].fuse),
            "fuse court : {}",
            primed[0].fuse
        );
        assert_eq!(
            world.get_block_world(8, 300, 8),
            BLOCK_AIR,
            "bloc mis à l'air"
        );
        assert!(
            !take_explosion_drops()
                .iter()
                .any(|d| d.pos == (8, 300, 8)),
            "pas de drop de TNT"
        );
        tnt::clear_primed();
        clear_explosion_drops();
    }

    /// Dégâts décroissants avec la distance : proche > loin > hors portée
    /// (rayon × 2 = 8) ; le recul suit la direction centre → entité.
    #[test]
    fn entity_damage_decreases_with_distance() {
        data();
        let _guard = test_lock();
        clear_targets();
        clear_pending_entity_damage();
        clear_explosion_drops();
        let mut world = flat_world(5);
        let center = [8.5, 300.5, 8.5];
        let near = player_target([9.5, 300.0, 8.5]);
        let far = player_target([15.0, 300.0, 8.5]);
        set_targets(vec![near, far, player_target([20.0, 300.0, 8.5])]);
        assert_eq!(target_count(), 3);

        explode(&mut world, center, 4.0);
        let damage = take_pending_entity_damage();
        assert_eq!(damage.len(), 2, "la cible à 11.5 blocs est hors portée");
        assert!(damage[0].damage > damage[1].damage, "proche > loin");
        assert!(damage[0].damage > 0.0);
        assert!(
            damage[0].knockback[0] > 0.0,
            "recul vers +X (loin du centre)"
        );
        assert!(damage[1].knockback[0] > 0.0);
        assert!(
            take_pending_entity_damage().is_empty(),
            "drainés une seule fois"
        );

        // Cible aux **pieds** sur le centre : la direction part des yeux
        // (`getEyeY`), la distance n'est donc pas nulle — Vanilla la touche.
        clear_targets();
        clear_pending_entity_damage();
        set_targets(vec![player_target([8.5, 300.5, 8.5])]);
        explode(&mut world, center, 4.0);
        assert_eq!(
            take_pending_entity_damage().len(),
            1,
            "distance oculaire non nulle"
        );
        clear_targets();
        clear_explosion_drops();
    }

    /// `Explosion.getDamageSource().getEntity()` : l'auteur indirect
    /// (`TntOwner`) est propagé dans chaque `EntityDamage` (joueur, mob, nul).
    #[test]
    fn entity_damage_propagates_source() {
        data();
        let _guard = test_lock();
        clear_targets();
        clear_pending_entity_damage();
        clear_explosion_drops();
        let mut world = flat_world(7);
        let center = [8.5, 300.5, 8.5];
        set_targets(vec![player_target([9.5, 300.0, 8.5])]);

        explode_with_source(&mut world, center, 4.0, Some(tnt::TntOwner::Player));
        let d = take_pending_entity_damage();
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].source, Some(tnt::TntOwner::Player));

        clear_targets();
        clear_pending_entity_damage();
        set_targets(vec![player_target([9.5, 300.0, 8.5])]);
        explode_with_source(
            &mut world,
            center,
            4.0,
            Some(tnt::TntOwner::Mob(
                crate::entity::registry::MobKind::Creeper,
            )),
        );
        let d = take_pending_entity_damage();
        assert_eq!(
            d[0].source,
            Some(tnt::TntOwner::Mob(
                crate::entity::registry::MobKind::Creeper
            ))
        );

        clear_targets();
        clear_pending_entity_damage();
        clear_explosion_drops();
    }

    /// Un mur de pierre protège partiellement : `getSeenPercent` < 1 abaisse
    /// les dégâts d'une cible abritée (échantillons occultés).
    #[test]
    fn entity_damage_uses_seen_percent() {
        data();
        let _guard = test_lock();
        clear_targets();
        clear_pending_entity_damage();
        clear_explosion_drops();
        let mut world = flat_world(6);
        // Mur plein entre le centre (8.5) et la cible (11.5), à x=10.
        for y in 299..303 {
            for z in 7..11 {
                world.set_block_world(10, y, z, BLOCK_STONE);
            }
        }
        let center = [8.5, 300.5, 8.5];
        let target = player_target([11.5, 300.0, 8.5]);
        set_targets(vec![target]);
        explode(&mut world, center, 4.0);
        let damage = take_pending_entity_damage();
        assert_eq!(damage.len(), 1);
        // Même cible sans mur (monde identique, mur retiré) : plus de dégâts.
        clear_targets();
        clear_pending_entity_damage();
        let mut world = flat_world(7);
        let target = player_target([11.5, 300.0, 8.5]);
        set_targets(vec![target]);
        explode(&mut world, center, 4.0);
        let open = take_pending_entity_damage();
        assert_eq!(open.len(), 1);
        assert!(
            open[0].damage > damage[0].damage,
            "le mur réduit les dégâts ({} > {})",
            open[0].damage,
            damage[0].damage
        );
        clear_targets();
        clear_explosion_drops();
    }

    /// `resistance_of` : la pierre (6.0) et l'obsidienne (1200) sont lues dans
    /// les données ; un fluide vaut 100.
    #[test]
    fn resistance_values_match_data() {
        data();
        let stone = crate::world::block::default_state(BLOCK_STONE);
        assert!((resistance_of(stone) - 6.0).abs() < 1e-3, "pierre : 6.0");
        let obsidian = crate::world::block::default_state(crate::world::chunk::BLOCK_OBSIDIAN);
        assert!(resistance_of(obsidian) > 1000.0, "obsidienne : 1200");
        let water = crate::world::fluid::fluid_source_state(crate::world::fluid::FluidKind::Water);
        assert_eq!(resistance_of(water), FLUID_RESISTANCE);
    }

    /// `Explosion.explode` émet `GameEvent::Explode` (fréquence 15) au centre,
    /// lu par les capteurs sculk et le journal de vibrations (Warden).
    #[test]
    fn explosion_emet_game_event_explode() {
        data();
        let _guard = test_lock();
        clear_targets();
        clear_explosion_drops();
        let mut world = flat_world(11);
        world.vibration_log.clear();
        explode(&mut world, [8.5, 300.5, 8.5], 4.0);
        let entry = world
            .vibration_log
            .iter()
            .find(|(_, event, _)| *event == crate::world::game_event::GameEvent::Explode)
            .expect("EXPLODE journalisé");
        assert_eq!(entry.2, [8.5, 300.5, 8.5]);
        assert_eq!(
            crate::world::game_event::GameEvent::Explode.frequency(),
            15
        );
        clear_explosion_drops();
    }

    /// `explode_creeper` propage le compteur partagé vers les cibles **mobs**
    /// uniquement (jamais au joueur), et le conserve à travers la file de
    /// dégâts.
    #[test]
    fn explosion_creeper_partage_le_compteur_aux_mobs() {
        data();
        let _guard = test_lock();
        clear_targets();
        clear_pending_entity_damage();
        clear_explosion_drops();
        let mut world = flat_world(9);
        let center = [8.5, 300.5, 8.5];
        let mut mob_target = player_target([9.5, 300.0, 8.5]);
        mob_target.target = DamageTarget::Mob(0);
        set_targets(vec![mob_target, player_target([10.0, 300.0, 8.5])]);
        let skulls = Arc::new(crate::entity::drops::SharedCreeperSkulls::new());
        explode_creeper(
            &mut world,
            center,
            4.0,
            false,
            false,
            Some(tnt::TntOwner::Mob(
                crate::entity::registry::MobKind::Creeper,
            )),
            Some(skulls.clone()),
        );
        let damage = take_pending_entity_damage();
        assert_eq!(damage.len(), 2);
        let mob_dmg = damage
            .iter()
            .find(|d| matches!(d.target, DamageTarget::Mob(0)))
            .expect("cible mob");
        assert_eq!(mob_dmg.creeper_skulls.as_deref(), Some(skulls.as_ref()));
        let player_dmg = damage
            .iter()
            .find(|d| matches!(d.target, DamageTarget::Player))
            .expect("cible joueur");
        assert!(player_dmg.creeper_skulls.is_none());
        clear_targets();
        clear_pending_entity_damage();
        clear_explosion_drops();
    }

}
