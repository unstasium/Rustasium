// world/block_entity/end_gateway.rs — Passerelles de l'End
// (`TheEndGatewayBlockEntity`, `EndGatewayBlock`, Minecraft 1.20.1).
//
// Port de :
//   · `world/level/block/entity/TheEndGatewayBlockEntity` : champs `age`,
//     `teleportCooldown`, `exitPortal`, `exactTeleport` ; `saveAdditional` /
//     `load` (`Age`, `ExitPortal`, `ExactTeleport`, borne
//     `Level.isInSpawnableBounds`) ; `beamAnimationTick`, `teleportTick`,
//     `canEntityTeleport`, `isSpawning`, `isCoolingDown`,
//     `getSpawnPercent`, `getCooldownPercent`, `triggerCooldown`,
//     `triggerEvent(1)`, `teleportEntity`, `findExitPosition` (délégué aux
//     helpers purs de `gen::feature::end`), `findOrCreateValidTeleportPos`
//     (délégué), `spawnGatewayPortal`, `setExitPosition` ;
//   · `world/level/block/EndGatewayBlock` : `getTicker` (ticker serveur
//     `teleportTick`, client `beamAnimationTick`).
//
// État : `World::end_gateways` (position → [`EndGatewayState`]), sur le modèle
// des cartes `World::sculk_*` (source d'exécution par monde). La persistance
// native passe par `block_entities.json` (`SavedBlockEntity`, kind
// `end_gateway`), via `App::block_entities_snapshot` /
// `App::restore_block_entities` ; les helpers NBT `to_nbt` / `from_nbt`
// écrivent exactement `Age` (Long), `ExitPortal` (compound X/Y/Z, si présent)
// et `ExactTeleport` (Byte 1, si vrai), comme `saveAdditional`.
//
// `exit_portal` est conservé en coordonnées **Vanilla** (comme le `BlockPos`
// Java et le NBT), puis converti en `y` local moteur avec
// `Dimension::to_local_y` / `portal_target_y` aux frontières du monde.
//
// Écarts documentés :
//   · `blockEvent(1)` : en Vanilla 1.20.1, `triggerCooldown` pose
//     `teleportCooldown = 40` puis `level.blockEvent(pos, block, 1, 0)` qui
//     déclenche `triggerEvent(1)` (re-pose 40). Aucun son n'est joué pour
//     l'événement 1 : `block.end_gateway.spawn` (levelEvent 3000) n'est émis
//     que par `EndDragonFight.spawnNewGateway` (hors périmètre). Il n'y a pas
//     de file générique de block events : `triggerEvent(1)` est donc appliqué
//     immédiatement (`EndGatewayState::trigger_event`) ;
//   · `teleportTick` est piloté côté app par `App::try_end_gateway_travel`
//     (un pas de 20 Hz) : `World` ne contient pas les entités. Le tick
//     n'avance que pour les chunks chargés (comme un block entity Vanilla) ;
//   · les entités candidates sont le joueur, les mobs, les items et les
//     projectiles (dont `ThrownEnderpearl`) ; les véhicules, cadres/tableaux,
//     armor stands, chevaux montés (`getRootVehicle`) ne sont pas des
//     candidats (pas de `portalCooldown` de monture : le cooldown du joueur
//     vit dans `App::portal_state`). Pour une perle de l'Ender lancée par un
//     mob, le propriétaire n'est pas retrouvé (le projectile ne porte pas
//     d'index de mob) : la perle est traitée comme sans propriétaire,
//     contrairement à `ThrownEnderpearl.getOwner()` ;
//   · `load` côté Java importé : le NBT brut des `minecraft:end_gateway` reste
//     conservé dans le chunk ; l'import/export Anvil des champs
//     `Age`/`ExitPortal`/`ExactTeleport` n'est pas câblé dans
//     `java_import.rs` (seule la persistance native `block_entities.json` et
//     les helpers NBT le sont) ;
//   · `Level.isInSpawnableBounds` est appliqué tel quel (X/Z dans
//     [-30000000, 30000000), Y dans [-20000000, 20000000)) ;
//   · `TheEndGatewayBlockEntity.shouldRenderFace`/`getParticleAmount` :
//     le rendu des faces est déjà dans `app/frame.rs`
//     (`Chunk::should_render_face`) ; l'âge et le refroidissement réels sont
//     transmis au rendu (`EndGatewayFaces { age, teleport_cooldown }`), qui
//     émet le faisceau `TheEndGatewayRenderer` (spawn magenta / cooldown
//     violet) selon les formules Vanilla.

use std::cell::RefCell;
use std::collections::HashMap;

use cgmath::Point3;
use mc_anvil::nbt::Tag;

use crate::saves::SavedBlockEntity;
use crate::world::block_entity::Pos;
use crate::world::chunk::{Chunk, CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};
use crate::world::gen::dimension::Dimension;
use crate::world::gen::feature::end::{
    self, EndGatewayConfig, EndGatewayLevel, ValidTeleportPos,
};
use crate::world::gen::feature::Pos as GenPos;
use crate::world::gen::rng::Rng;
use crate::world::world::{ChunkKey, ChunkValueMap, SectionKey, World, SECTION_COUNT};

/// `TheEndGatewayBlockEntity.SPAWN_TIME` : durée de l'animation de spawn (200
/// ticks).
pub const SPAWN_TIME: i64 = 200;
/// `TheEndGatewayBlockEntity.COOLDOWN_TIME` : refroidissement posé par
/// `triggerCooldown` (40 ticks).
pub const COOLDOWN_TIME: i32 = 40;
/// `TheEndGatewayBlockEntity.ATTENTION_INTERVAL` (2400 ticks).
pub const ATTENTION_INTERVAL: i64 = 2400;
/// `TheEndGatewayBlockEntity.EVENT_COOLDOWN` : identifiant du block event 1.
pub const EVENT_COOLDOWN: i32 = 1;
/// `TheEndGatewayBlockEntity.GATEWAY_HEIGHT_ABOVE_SURFACE` (10 blocs).
pub const GATEWAY_HEIGHT_ABOVE_SURFACE: i32 = 10;
/// `TheEndGatewayBlockEntity.teleportEntity` : affectation initiale de
/// `teleportCooldown` (100 ticks), aussitôt ramenée à [`COOLDOWN_TIME`] par
/// `triggerCooldown` (comportement Java exact).
pub const TELEPORT_COOLDOWN_TICKS: i32 = 100;

/// Clés NBT Vanilla (`saveAdditional` / `load`).
pub const NBT_AGE: &str = "Age";
pub const NBT_EXIT_PORTAL: &str = "ExitPortal";
pub const NBT_EXACT_TELEPORT: &str = "ExactTeleport";

/// Nom persisté dans `block_entities.json` (`SavedBlockEntity.kind`).
pub const SAVED_KIND: &str = "end_gateway";

/// État de `TheEndGatewayBlockEntity`.
///
/// `exit_portal` est en coordonnées **Vanilla** (y monde Java), comme le NBT
/// `ExitPortal` et les helpers `EndGatewayLevel` ; les positions moteur
/// (`World::get_state_world`) sont en y local (`Dimension::to_local_y`).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct EndGatewayState {
    /// `age` (ticks, Long NBT).
    pub age: i64,
    /// `teleportCooldown` (ticks restants de refroidissement).
    pub teleport_cooldown: i32,
    /// `exitPortal` (`None` = recherche différée / `end_gateway_delayed`).
    pub exit_portal: Option<(i32, i32, i32)>,
    /// `exactTeleport` : la cible est `exit_portal` sans `findExitPosition`.
    pub exact_teleport: bool,
}

impl EndGatewayState {
    pub fn new() -> Self {
        Self::default()
    }

    /// `TheEndGatewayBlockEntity.setExitPosition(BlockPos, boolean)`.
    pub fn set_exit_position(&mut self, exit: Option<(i32, i32, i32)>, exact: bool) {
        self.exact_teleport = exact;
        self.exit_portal = exit;
    }

    /// `isSpawning()` : `age < 200`.
    pub fn is_spawning(&self) -> bool {
        self.age < SPAWN_TIME
    }

    /// `isCoolingDown()` : `teleportCooldown > 0`.
    pub fn is_cooling_down(&self) -> bool {
        self.teleport_cooldown > 0
    }

    /// `getSpawnPercent(partialTick)`.
    pub fn get_spawn_percent(&self, partial_tick: f32) -> f32 {
        ((self.age as f32 + partial_tick) / SPAWN_TIME as f32).clamp(0.0, 1.0)
    }

    /// `getCooldownPercent(partialTick)`.
    pub fn get_cooldown_percent(&self, partial_tick: f32) -> f32 {
        1.0 - ((self.teleport_cooldown as f32 - partial_tick) / COOLDOWN_TIME as f32)
            .clamp(0.0, 1.0)
    }

    /// `beamAnimationTick` (ticker client) : `++age`, puis décrément si en
    /// refroidissement.
    pub fn beam_animation_tick(&mut self) {
        self.age += 1;
        if self.is_cooling_down() {
            self.teleport_cooldown -= 1;
        }
    }

    /// `triggerCooldown` (partie état) : `teleportCooldown = 40`.
    pub fn trigger_cooldown(&mut self) {
        self.teleport_cooldown = COOLDOWN_TIME;
    }

    /// `TheEndGatewayBlockEntity.triggerEvent(id, param)` : seul l'événement
    /// `1` est reconnu et pose `teleportCooldown = 40`.
    pub fn trigger_event(&mut self, id: i32) -> bool {
        if id == EVENT_COOLDOWN {
            self.teleport_cooldown = COOLDOWN_TIME;
            true
        } else {
            false
        }
    }

    /// `saveAdditional` : compound `Age` (Long), `ExitPortal` (compound X/Y/Z
    /// s'il existe), `ExactTeleport` (Byte 1 s'il est vrai).
    pub fn to_nbt(&self) -> Tag {
        let mut entries: Vec<(String, Tag)> =
            vec![(NBT_AGE.to_string(), Tag::Long(self.age))];
        if let Some((x, y, z)) = self.exit_portal {
            entries.push((
                NBT_EXIT_PORTAL.to_string(),
                Tag::Compound(vec![
                    ("X".to_string(), Tag::Int(x)),
                    ("Y".to_string(), Tag::Int(y)),
                    ("Z".to_string(), Tag::Int(z)),
                ]),
            ));
        }
        if self.exact_teleport {
            entries.push((NBT_EXACT_TELEPORT.to_string(), Tag::Byte(1)));
        }
        Tag::Compound(entries)
    }

    /// `load` : relit `Age`, `ExitPortal` (filtré par
    /// `Level.isInSpawnableBounds`) et `ExactTeleport`.
    pub fn from_nbt(tag: &Tag) -> Self {
        let age = tag
            .get(NBT_AGE)
            .and_then(|t| t.as_i64().or_else(|| tag_i32(t).map(i64::from)))
            .unwrap_or(0);
        let exit_portal = tag
            .get(NBT_EXIT_PORTAL)
            .and_then(read_block_pos)
            .filter(|&(x, y, z)| in_spawnable_bounds(x, y, z));
        let exact_teleport = tag
            .get(NBT_EXACT_TELEPORT)
            .map(tag_bool)
            .unwrap_or(false);
        Self {
            age,
            teleport_cooldown: 0,
            exit_portal,
            exact_teleport,
        }
    }
}

fn tag_i32(tag: &Tag) -> Option<i32> {
    tag.as_i32()
        .or_else(|| tag.as_i16().map(i32::from))
        .or_else(|| tag.as_i8().map(i32::from))
}

fn tag_bool(tag: &Tag) -> bool {
    tag.as_i8()
        .map(|v| v != 0)
        .or_else(|| tag.as_i32().map(|v| v != 0))
        .unwrap_or(false)
}

/// `NbtUtils.readBlockPos` : compound `X`/`Y`/`Z` uniquement (`load` Java
/// n'accepte `ExitPortal` que s'il est de type compound 10).
fn read_block_pos(tag: &Tag) -> Option<(i32, i32, i32)> {
    if tag.as_compound().is_none() {
        return None;
    }
    Some((
        tag.get("X").and_then(tag_i32)?,
        tag.get("Y").and_then(tag_i32)?,
        tag.get("Z").and_then(tag_i32)?,
    ))
}

/// `Level.isInSpawnableBounds(BlockPos)` : X/Z dans
/// `[-30000000, 30000000)`, Y hors `[-20000000, 20000000)`.
pub fn in_spawnable_bounds(x: i32, y: i32, z: i32) -> bool {
    (-30_000_000..30_000_000).contains(&x)
        && (-30_000_000..30_000_000).contains(&z)
        && (-20_000_000..20_000_000).contains(&y)
}

// ─────────────────────────── Persistance `block_entities.json` ───────────────

/// Sérialise l'état d'une passerelle en entrée `block_entities.json`.
pub fn to_saved(pos: Pos, state: &EndGatewayState) -> SavedBlockEntity {
    let mut data = HashMap::new();
    data.insert("age".to_string(), state.age);
    data.insert(
        "teleport_cooldown".to_string(),
        state.teleport_cooldown as i64,
    );
    data.insert(
        "exact_teleport".to_string(),
        if state.exact_teleport { 1 } else { 0 },
    );
    let mut extra = HashMap::new();
    if let Some((x, y, z)) = state.exit_portal {
        extra.insert(
            "exit_portal".to_string(),
            serde_json::json!([x, y, z]),
        );
    }
    SavedBlockEntity {
        pos: [pos.0 as i64, pos.1 as i64, pos.2 as i64],
        kind: SAVED_KIND.to_string(),
        slots: Vec::new(),
        data,
        metas: Vec::new(),
        extra,
    }
}

/// Relit une entrée `block_entities.json` de type `end_gateway` (`None` pour
/// un autre type ou une position hors i32).
pub fn from_saved(saved: &SavedBlockEntity) -> Option<(Pos, EndGatewayState)> {
    if saved.kind != SAVED_KIND {
        return None;
    }
    let pos = (
        i32::try_from(saved.pos[0]).ok()?,
        i32::try_from(saved.pos[1]).ok()?,
        i32::try_from(saved.pos[2]).ok()?,
    );
    let age = saved.data.get("age").copied().unwrap_or(0);
    let teleport_cooldown = saved
        .data
        .get("teleport_cooldown")
        .copied()
        .unwrap_or(0)
        .clamp(0, i32::MAX as i64) as i32;
    let exact_teleport = saved
        .data
        .get("exact_teleport")
        .copied()
        .unwrap_or(0)
        != 0;
    let exit_portal = saved.extra.get("exit_portal").and_then(|v| {
        let a = v.as_array()?;
        if a.len() != 3 {
            return None;
        }
        let x = i32::try_from(a[0].as_i64()?).ok()?;
        let y = i32::try_from(a[1].as_i64()?).ok()?;
        let z = i32::try_from(a[2].as_i64()?).ok()?;
        if in_spawnable_bounds(x, y, z) {
            Some((x, y, z))
        } else {
            None
        }
    });
    Some((
        pos,
        EndGatewayState {
            age,
            teleport_cooldown,
            exit_portal,
            exact_teleport,
        },
    ))
}

// ─────────────────────────── Accès à la carte du monde ───────────────────────

/// État d'une passerelle (lecture seule, carte du monde).
pub fn state_at(world: &World, pos: Pos) -> Option<&EndGatewayState> {
    world.end_gateways.get(&pos)
}

/// Âge courant d'une passerelle (`0` si aucune entrée — utilisé par le rendu
/// pour l'animation de spawn/cooldown).
pub fn age_at(world: &World, pos: Pos) -> i64 {
    world.end_gateways.get(&pos).map(|s| s.age).unwrap_or(0)
}

/// Refroidissement courant (`teleportCooldown`) d'une passerelle (`0` si aucune
/// entrée) : le rendu en tire le faisceau violet de cooldown.
pub fn teleport_cooldown_at(world: &World, pos: Pos) -> i32 {
    world
        .end_gateways
        .get(&pos)
        .map(|s| s.teleport_cooldown)
        .unwrap_or(0)
}

/// `TheEndGatewayBlockEntity.getParticleAmount()` : nombre de directions
/// dont la face est rendue (`Block.shouldRenderFace`, 0..6) pour
/// `EndGatewayBlock.animateTick`.
pub fn particle_amount_at(world: &World, pos: Pos) -> usize {
    use crate::world::chunk::Face;
    let cx = pos.0.div_euclid(CHUNK_SIZE_X as i32);
    let cz = pos.2.div_euclid(CHUNK_SIZE_Z as i32);
    let lx = pos.0.rem_euclid(CHUNK_SIZE_X as i32) as usize;
    let lz = pos.2.rem_euclid(CHUNK_SIZE_Z as i32) as usize;
    if pos.1 < 0 || pos.1 >= CHUNK_SIZE_Y as i32 {
        return 0;
    }
    let ly = pos.1 as usize;
    let Some(arc) = world.get_chunk(cx, cz) else {
        return 0;
    };
    let Ok(chunk) = arc.lock() else {
        return 0;
    };
    [
        Face::Down,
        Face::Up,
        Face::North,
        Face::South,
        Face::West,
        Face::East,
    ]
    .iter()
    .filter(|face| chunk.should_render_face(lx, ly, lz, **face))
    .count()
}

/// État de rendu de la passerelle : `(age, teleport_cooldown)`. `None` si le
/// bloc `end_gateway` n'a pas encore d'état runtime : un block entity Vanilla
/// neuf aurait `age = 0` (spawn), mais sans état tické le faisceau resterait
/// allumé indéfiniment ; l'appelant rend alors le cube sans faisceau.
pub fn render_state_at(world: &World, pos: Pos) -> Option<(i64, i32)> {
    world
        .end_gateways
        .get(&pos)
        .map(|s| (s.age, s.teleport_cooldown))
}

/// Installe/remplace l'état d'une passerelle.
pub fn set_state(world: &mut World, pos: Pos, state: EndGatewayState) {
    world.end_gateways.insert(pos, state);
}

/// État mutable d'une passerelle, créé par défaut (block entity neuf) si
/// absent. Utilisé à la pose / au premier accès.
pub fn state_mut(world: &mut World, pos: Pos) -> &mut EndGatewayState {
    ensure_state(world, pos)
}

/// Comme [`state_mut`], mais adopte d'abord les configurations `EndGatewayFeature`
/// encore en attente dans le chunk (ex. `/place feature` ou
/// `WorldGenRegion` hors décoration standard) avant de créer un état neuf.
pub fn ensure_state(world: &mut World, pos: Pos) -> &mut EndGatewayState {
    if !world.end_gateways.contains_key(&pos) {
        let key = (
            pos.0.div_euclid(crate::world::chunk::CHUNK_SIZE_X as i32),
            pos.2.div_euclid(crate::world::chunk::CHUNK_SIZE_Z as i32),
        );
        adopt_pending_gateways(world, key);
    }
    world.end_gateways.entry(pos).or_default()
}

/// Oublie l'état d'une passerelle (bloc remplacé / cassé).
pub fn forget(world: &mut World, pos: Pos) -> bool {
    world.end_gateways.remove(&pos).is_some()
}

/// Adopte les configurations enregistrées par `EndGatewayFeature.place` dans
/// les chunks (champ `Chunk::pending_end_gateways`, en coordonnées Vanilla) et
/// crée les états correspondants dans `World::end_gateways`.
pub fn adopt_pending_gateways(world: &mut World, key: ChunkKey) {
    let Some(arc) = world.chunks.get(&key).cloned() else {
        return;
    };
    let pending: Vec<((i32, i32, i32), Option<(i32, i32, i32)>, bool)> = match arc.lock() {
        Ok(mut chunk) => std::mem::take(&mut chunk.pending_end_gateways),
        Err(_) => return,
    };
    for (origin, exit_portal, exact_teleport) in pending {
        let local = (
            origin.0,
            world.dimension.to_local_y(origin.1),
            origin.2,
        );
        if crate::world::block::portal::is_end_gateway_state(
            world.get_state_world(local.0, local.1, local.2),
        ) {
            world.end_gateways.insert(
                local,
                EndGatewayState {
                    age: 0,
                    teleport_cooldown: 0,
                    exit_portal,
                    exact_teleport,
                },
            );
        }
    }
}

/// Adopte les configurations des chunks d'une région 3×3 autour de `key`
/// (après décoration, l'écriture peut déborder sur un voisin).
pub fn adopt_pending_gateways_around(world: &mut World, key: ChunkKey) {
    for dz in -1..=1 {
        for dx in -1..=1 {
            adopt_pending_gateways(world, (key.0 + dx, key.1 + dz));
        }
    }
}

// ─────────────────────────── Tick et téléportation ───────────────────────────

/// Cible calculée de `TheEndGatewayBlockEntity.teleportEntity`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GatewayTarget {
    /// `BlockPos` cible (`findExitPosition` ou `exitPortal`) en coordonnées
    /// Vanilla.
    pub block: (i32, i32, i32),
    /// Position moteur de `teleportToWithTicket(x + 0.5, y, z + 0.5)` : `y`
    /// **local** de la dimension, sans `+0.5`.
    pub position: Point3<f32>,
}

/// `TheEndGatewayBlockEntity.triggerCooldown` (partie état).
///
/// En Vanilla, `level.blockEvent(pos, block, 1, 0)` déclenche
/// `triggerEvent(1)` qui repose `40` ; aucun son n'est émis (cf. en-tête).
pub fn trigger_cooldown(state: &mut EndGatewayState) {
    state.trigger_cooldown();
    let _ = state.trigger_event(EVENT_COOLDOWN);
}

/// `TheEndGatewayBlockEntity.teleportEntity` (hors choix de l'entité et hors
/// `setPortalCooldown`/`discard`, laissés à l'appelant) :
///
/// - refuse si `isCoolingDown()` ;
/// - pose `teleportCooldown = 100` puis, si `exitPortal == None` et dimension
///   END, `findOrCreateValidTeleportPos` (`+10`), pose l'île `end_island` si
///   `NeedsIsland`, puis `spawnGatewayPortal(..., knownExit(pos, false))` et
///   mémorise `exitPortal` ;
/// - cible `exact ? exit_portal : find_exit_position(exit_portal)` ;
/// - applique `triggerCooldown` (qui repose 40, comme Java).
///
/// Renvoie la cible si `exitPortal != None` (même si le cooldown vient d'être
/// posé sans téléport dans une dimension autre que l'End).
pub fn teleport_entity(
    world: &mut World,
    gateway_pos: Pos,
    state: &mut EndGatewayState,
) -> Option<GatewayTarget> {
    if state.is_cooling_down() {
        return None;
    }
    state.teleport_cooldown = TELEPORT_COOLDOWN_TICKS;
    if state.exit_portal.is_none() && world.dimension == Dimension::End {
        let gateway_vanilla = world_pos_to_vanilla(world.dimension, gateway_pos);
        let plan = {
            let view = WorldEndGatewayLevel::new(world);
            end::find_or_create_valid_teleport_pos(&view, gateway_vanilla)
        };
        let resolved = match plan {
            ValidTeleportPos::Found(p) => p,
            ValidTeleportPos::NeedsIsland(origin) => {
                place_end_island_at(world, origin);
                let view = WorldEndGatewayLevel::new(world);
                end::find_tallest_block(&view, origin, 16, true)
            }
        };
        let blockpos = resolved.above(GATEWAY_HEIGHT_ABOVE_SURFACE);
        spawn_gateway_portal(
            world,
            blockpos,
            &EndGatewayConfig::known_exit(gateway_vanilla, false),
        );
        state.exit_portal = Some((blockpos.x, blockpos.y, blockpos.z));
    }

    let target_vanilla = state.exit_portal.map(|(x, y, z)| {
        let exit = GenPos::new(x, y, z);
        if state.exact_teleport {
            exit
        } else {
            let view = WorldEndGatewayLevel::new(world);
            end::find_exit_position(&view, exit)
        }
    });

    // Java : triggerCooldown est appelé même sans cible (après le `if`).
    trigger_cooldown(state);

    let target = target_vanilla?;
    let local_target_y = crate::world::block::portal::portal_target_y(
        world.dimension,
        world.dimension,
        world.dimension.to_local_y(target.y),
    );
    // `teleportToWithTicket` charge le chunk d'arrivée (`getChunk(chunkPos)`).
    let _ = world.get_or_create_chunk(
        target.x.div_euclid(16),
        target.z.div_euclid(16),
    );
    Some(GatewayTarget {
        block: (target.x, target.y, target.z),
        position: Point3::new(
            target.x as f32 + 0.5,
            local_target_y as f32,
            target.z as f32 + 0.5,
        ),
    })
}

/// `TheEndGatewayBlockEntity.spawnGatewayPortal` :
/// `Feature.END_GATEWAY.place(config, level, generator, RandomSource.create(), pos)`.
pub fn spawn_gateway_portal(world: &mut World, pos: GenPos, config: &EndGatewayConfig) -> bool {
    let placed = place_gateway_feature(world, pos, config);
    let key = (pos.x.div_euclid(16), pos.z.div_euclid(16));
    adopt_pending_gateways_around(world, key);
    placed
}

/// Applique `EndGatewayFeature.place` (`gen::feature::end::place_end_gateway`)
/// dans le monde vivant, sur une région 3×3 de chunks chargés/générés.
fn place_gateway_feature(world: &mut World, origin: GenPos, config: &EndGatewayConfig) -> bool {
    let mut rng = Rng::legacy_seed(0);
    apply_feature_in_world(world, origin, &mut rng, |region, rng, origin| {
        end::place_end_gateway(region, rng, origin, config)
    })
}

/// Applique `EndIslandFeature.place` (`gen::feature::end::place_end_island`)
/// avec la graine `RandomSource.create(blockpos1.asLong())` de Java.
fn place_end_island_at(world: &mut World, origin: GenPos) -> bool {
    let mut rng = Rng::legacy_seed(end::end_island_rng_seed(origin));
    apply_feature_in_world(world, origin, &mut rng, |region, rng, origin| {
        end::place_end_island(region, rng, origin, &end::EndIslandConfig::default())
    })
}

/// Exécute une feature de l'End dans une `WorldGenRegion` 3×3 construite sur
/// les chunks du `World` (mêmes garanties que la décoration : 9 verrous,
/// heightmaps primés, écritures dans les voisins).
fn apply_feature_in_world(
    world: &mut World,
    origin: GenPos,
    rng: &mut Rng,
    f: impl FnOnce(
        &mut crate::world::gen::feature::WorldGenRegion,
        &mut Rng,
        GenPos,
    ) -> bool,
) -> bool {
    let dim = world.dimension;
    let seed = world.generator.seed();
    let center = (origin.x.div_euclid(16), origin.z.div_euclid(16));
    for dz in -1..=1 {
        for dx in -1..=1 {
            world.get_or_create_chunk(center.0 + dx, center.1 + dz);
        }
    }
    let Some(generator) = crate::world::gen::world_gen_rc_dim(seed, dim) else {
        return false;
    };
    let mut arcs = Vec::with_capacity(9);
    let mut keys = [(0i32, 0i32); 9];
    for dz in -1..=1 {
        for dx in -1..=1 {
            let key = (center.0 + dx, center.1 + dz);
            let Some(arc) = world.chunks.get(&key).cloned() else {
                return false;
            };
            keys[((dx + 1) + (dz + 1) * 3) as usize] = key;
            arcs.push(arc);
        }
    }
    let mask = crate::world::gen::carver::CarvingMask::new(
        generator.settings.min_y,
        generator.settings.height,
    );
    let mut guards = Vec::with_capacity(9);
    for arc in &arcs {
        let Ok(guard) = arc.lock() else {
            return false;
        };
        guards.push(guard);
    }
    let mut region = crate::world::gen::feature::WorldGenRegion::new(
        guards,
        keys,
        center,
        &generator,
        &mask,
    );
    let placed = f(&mut region, rng, origin);
    let written = region.written_chunks();
    drop(region);
    let mut any_written = false;
    for key in written {
        if world.chunks.contains_key(&key) {
            any_written = true;
            world.touch_chunk_dirty(key);
            for sy in 0..SECTION_COUNT {
                world
                    .dirty_sections
                    .insert(SectionKey::at(key.0, key.1, sy));
            }
        }
    }
    if any_written {
        world.mark_light_dirty();
    }
    placed
}

fn world_pos_to_vanilla(dim: Dimension, pos: Pos) -> GenPos {
    GenPos::new(pos.0, dim.to_vanilla_y(pos.1), pos.2)
}

/// Vue `EndGatewayLevel` sur le monde vivant : charge les chunks à la demande
/// (`Level.getChunk` de `findExitPortalXZPosTentative`/`findValidSpawnInChunk`)
/// et met en cache les états de chunk lus par `findTallestBlock` (balayage
/// vertical intensif).
struct WorldEndGatewayLevel<'a> {
    world: RefCell<&'a mut World>,
    dim: Dimension,
    /// Snapshot des états d'un chunk : `[(y * 16 + z) * 16 + x]`, y local.
    snapshots: RefCell<ChunkValueMap<Vec<u16>>>,
}

impl<'a> WorldEndGatewayLevel<'a> {
    fn new(world: &'a mut World) -> Self {
        let dim = world.dimension;
        Self {
            world: RefCell::new(world),
            dim,
            snapshots: RefCell::new(ChunkValueMap::default()),
        }
    }

    /// Hauteur de snapshot (y locaux valides de la dimension).
    fn height(&self) -> usize {
        (self.dim.height() as usize).min(CHUNK_SIZE_Y)
    }

    fn ensure_chunk(&self, cx: i32, cz: i32) -> Option<std::sync::Arc<std::sync::Mutex<Chunk>>> {
        let mut world = self.world.borrow_mut();
        if world.get_chunk(cx, cz).is_none() {
            let _ = world.get_or_create_chunk(cx, cz);
        }
        world.get_chunk(cx, cz)
    }

    fn build_snapshot(&self, cx: i32, cz: i32) -> Option<Vec<u16>> {
        let arc = self.ensure_chunk(cx, cz)?;
        let h = self.height();
        let mut snap = vec![0u16; 16 * h * 16];
        {
            let Ok(chunk) = arc.lock() else {
                return None;
            };
            for ly in 0..h {
                for lz in 0..16 {
                    for lx in 0..16 {
                        snap[(ly * 16 + lz) * 16 + lx] = chunk.get_state(lx, ly, lz);
                    }
                }
            }
        }
        Some(snap)
    }
}

impl EndGatewayLevel for WorldEndGatewayLevel<'_> {
    fn get_state(&self, x: i32, y: i32, z: i32) -> u16 {
        let local_y = self.dim.to_local_y(y);
        let h = self.height();
        if local_y < 0 || local_y as usize >= h {
            return 0;
        }
        let cx = x.div_euclid(16);
        let cz = z.div_euclid(16);
        let need_snapshot = !self.snapshots.borrow().contains_key(&(cx, cz));
        if need_snapshot {
            let Some(snap) = self.build_snapshot(cx, cz) else {
                return 0;
            };
            self.snapshots.borrow_mut().insert((cx, cz), snap);
        }
        let lx = x.rem_euclid(16) as usize;
        let lz = z.rem_euclid(16) as usize;
        let snapshots = self.snapshots.borrow();
        let Some(snap) = snapshots.get(&(cx, cz)) else {
            return 0;
        };
        snap[(local_y as usize * 16 + lz) * 16 + lx]
    }

    fn min_build_height(&self) -> i32 {
        self.dim.min_y()
    }

    fn max_build_height(&self) -> i32 {
        self.dim.min_y() + self.dim.height()
    }

    fn is_chunk_empty(&self, chunk_x: i32, chunk_z: i32) -> bool {
        let Some(arc) = self.ensure_chunk(chunk_x, chunk_z) else {
            return true;
        };
        let Ok(chunk) = arc.lock() else {
            return true;
        };
        let sections = (self.height() + 15) / 16;
        (0..sections).all(|sy| chunk.section_is_empty(sy))
    }

    fn highest_section_position(&self, chunk_x: i32, chunk_z: i32) -> i32 {
        let Some(arc) = self.ensure_chunk(chunk_x, chunk_z) else {
            return self.dim.min_y();
        };
        let Ok(chunk) = arc.lock() else {
            return self.dim.min_y();
        };
        let sections = (self.height() + 15) / 16;
        for sy in (0..sections).rev() {
            if !chunk.section_is_empty(sy) {
                return self.dim.min_y() + sy as i32 * 16;
            }
        }
        self.dim.min_y()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn insert_empty_chunks(world: &mut World, x0: i32, x1: i32, z0: i32, z1: i32) {
        for cx in x0..=x1 {
            for cz in z0..=z1 {
                world
                    .chunks
                    .insert((cx, cz), Arc::new(Mutex::new(Chunk::new(cx, cz))));
            }
        }
    }

    /// `resolveGatewayExit` + `teleportEntity` : une passerelle `exact` avec
    /// `exit = END_SPAWN_POINT` téléporte à `(100.5, 50, 0.5)` (y sans +0.5).
    #[test]
    fn gateway_exact_teleporte_a_la_sortie_exacte() {
        data();
        let mut world = World::with_seed_and_dimension(9, Dimension::End);
        world.get_or_create_chunk(0, 0);
        let gateway = (8, 100, 8);
        world.set_state_world(
            gateway.0,
            gateway.1,
            gateway.2,
            crate::world::block::default_state(
                crate::world::block::portal::end_gateway_block_id(),
            ),
        );
        let mut state = EndGatewayState {
            exit_portal: Some(crate::world::block::portal::END_SPAWN_POINT),
            exact_teleport: true,
            ..Default::default()
        };
        let target = teleport_entity(&mut world, gateway, &mut state).expect("cible");
        assert_eq!(target.block, crate::world::block::portal::END_SPAWN_POINT);
        assert_eq!(target.position, Point3::new(100.5, 50.0, 0.5));
        // Java : 100 puis triggerCooldown (40) dans teleportEntity.
        assert_eq!(state.teleport_cooldown, COOLDOWN_TIME);
    }

    /// Passerelle différée (`exit_portal = None`, dimension End) : la première
    /// utilisation recherche/crée la sortie (`+10`), pose une nouvelle
    /// passerelle `knownExit(pos, false)` et mémorise `exit_portal` ; la
    /// deuxième réutilise la même sortie.
    #[test]
    fn gateway_differe_cree_la_sortie_puis_la_reutilise() {
        data();
        let mut world = World::with_seed_and_dimension(42, Dimension::End);
        // Chunks vides le long de la direction +X depuis (100, 0) : le test
        // force le chemin `NeedsIsland` (île à y = 75) sans dépendre du bruit.
        insert_empty_chunks(&mut world, 0, 81, -1, 1);
        let gateway = (100, 64, 0);
        world.set_state_world(
            gateway.0,
            gateway.1,
            gateway.2,
            crate::world::block::default_state(
                crate::world::block::portal::end_gateway_block_id(),
            ),
        );
        assert!(state_at(&world, gateway).is_some(), "état par défaut à la pose");
        let mut state = state_at(&world, gateway).cloned().unwrap();
        assert_eq!(state.exit_portal, None);

        let target = teleport_entity(&mut world, gateway, &mut state).expect("cible");
        let exit = state.exit_portal.expect("exitPortal mémorisé");
        assert_eq!(exit.1, 75 + GATEWAY_HEIGHT_ABOVE_SURFACE, "sortie à +10");
        assert_eq!(state.teleport_cooldown, COOLDOWN_TIME);
        // La nouvelle passerelle porte `knownExit(gateway, false)`.
        let exit_local = (exit.0, world.dimension.to_local_y(exit.1), exit.2);
        let new_state = state_at(&world, exit_local).expect("état de la sortie");
        assert_eq!(new_state.exit_portal, Some((gateway.0, 64, gateway.2)));
        assert!(!new_state.exact_teleport);
        assert!(crate::world::block::portal::is_end_gateway_state(
            world.get_state_world(exit_local.0, exit_local.1, exit_local.2)
        ));
        // Le bloc d'arrivée est au-dessus de l'île posée (`end_stone`).
        assert!(
            crate::world::block::block_of_state(
                world.get_state_world(exit_local.0, exit_local.1 - 10, exit_local.2)
            ) != 0,
            "île end_island posée sous la sortie"
        );
        // Cible : `exactTeleport = false` → `findExitPosition(exitPortal)`.
        let expected = {
            let view = WorldEndGatewayLevel::new(&mut world);
            end::find_exit_position(&view, GenPos::new(exit.0, exit.1, exit.2))
        };
        assert_eq!(target.block, (expected.x, expected.y, expected.z));
        // État mémorisé dans le monde.
        set_state(&mut world, gateway, state.clone());
        assert_eq!(
            state_at(&world, gateway).and_then(|s| s.exit_portal),
            Some(exit)
        );

        // Réutilisation après refroidissement : même sortie, aucune nouvelle
        // passerelle créée dans le monde.
        state.teleport_cooldown = 0;
        let count_before = world.end_gateways.len();
        let again = teleport_entity(&mut world, gateway, &mut state).expect("cible");
        assert_eq!(state.exit_portal, Some(exit));
        assert_eq!(again.block, (expected.x, expected.y, expected.z));
        assert_eq!(
            world.end_gateways.len(),
            count_before,
            "la sortie existante est réutilisée"
        );
    }

    /// Cooldown : `isCoolingDown` bloque le téléport puis se décrémente tous
    /// les ticks ; `triggerCooldown` à `age % 2400 == 0` repose 40.
    #[test]
    fn gateway_cooldown_bloque_puis_trigger_a_2400_ticks() {
        data();
        let mut world = World::with_seed_and_dimension(7, Dimension::End);
        world.get_or_create_chunk(0, 0);
        let gateway = (3, 64, 3);
        world.set_state_world(
            gateway.0,
            gateway.1,
            gateway.2,
            crate::world::block::default_state(
                crate::world::block::portal::end_gateway_block_id(),
            ),
        );
        let mut state = EndGatewayState {
            exit_portal: Some(crate::world::block::portal::END_SPAWN_POINT),
            exact_teleport: true,
            ..Default::default()
        };
        // Téléport : cooldown effectif 40, puis 40 ticks de décompte.
        assert!(teleport_entity(&mut world, gateway, &mut state).is_some());
        assert_eq!(state.teleport_cooldown, COOLDOWN_TIME);
        // Pendant le refroidissement, teleportEntity refuse (aucune cible).
        assert!(teleport_entity(&mut world, gateway, &mut state).is_none());
        assert_eq!(state.teleport_cooldown, COOLDOWN_TIME);
        for expected in (0..COOLDOWN_TIME).rev() {
            state.beam_animation_tick();
            assert_eq!(state.teleport_cooldown, expected);
        }
        // `triggerEvent(1)` / `triggerCooldown` reposent 40.
        assert!(state.trigger_event(EVENT_COOLDOWN));
        assert_eq!(state.teleport_cooldown, COOLDOWN_TIME);
        assert!(!state.trigger_event(99));
        // `age = 2399` → prochain tick (2400 % 2400 == 0) déclenche le
        // cooldown d'attention (40) côté `teleportTick` (boucle app).
        state.teleport_cooldown = 0;
        state.age = ATTENTION_INTERVAL - 1;
        // Équivalent du bloc `else` de teleportTick sans entité candidate.
        state.age += 1;
        if state.age % ATTENTION_INTERVAL == 0 {
            trigger_cooldown(&mut state);
        }
        assert_eq!(state.age, ATTENTION_INTERVAL);
        assert_eq!(state.teleport_cooldown, COOLDOWN_TIME);
        assert!(state.is_cooling_down());
    }

    /// `findExitPosition` exclut le centre et la bedrock (déjà validé dans
    /// `tests_end.rs`, vérifié ici sur un vrai `World` via la vue vivante).
    #[test]
    fn find_exit_position_exclut_bedrock_et_centre_sur_le_monde() {
        data();
        let mut world = World::with_seed_and_dimension(11, Dimension::End);
        for cx in 0..=1 {
            for cz in 0..=1 {
                insert_empty_chunks(&mut world, cx, cx, cz, cz);
            }
        }
        // On remplace le chunk (0, 0) par un chunk vide propre.
        insert_empty_chunks(&mut world, 0, 0, 0, 0);
        let end_stone = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("end_stone").expect("end_stone"),
        );
        let bedrock = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("bedrock").expect("bedrock"),
        );
        // Centre (8, 66, 8) : plein mais exclu (`include_center=false`).
        world.set_state_world(8, 66, 8, end_stone);
        // Bedrock le plus haut à (9, 80, 8) : ignoré.
        world.set_state_world(9, 80, 8, bedrock);
        // Seul bloc plein valide : (10, 70, 9) → sortie (10, 71, 9).
        world.set_state_world(10, 70, 9, end_stone);
        let exit = {
            let view = WorldEndGatewayLevel::new(&mut world);
            end::find_exit_position(&view, GenPos::new(8, 64, 8))
        };
        assert_eq!(exit, GenPos::new(10, 71, 9));
    }

    /// Persistance : `SavedBlockEntity` (JSON `block_entities.json`) et NBT
    /// (`Age`, `ExitPortal`, `ExactTeleport`) font l'aller-retour.
    #[test]
    fn gateway_persistance_json_et_nbt_round_trip() {
        data();
        let state = EndGatewayState {
            age: 1234,
            teleport_cooldown: 17,
            exit_portal: Some((100, 50, 0)),
            exact_teleport: true,
        };
        let saved = to_saved((8, 100, 8), &state);
        let json = serde_json::to_string(&saved).expect("JSON");
        let back: SavedBlockEntity = serde_json::from_str(&json).expect("JSON relu");
        let (pos, restored) = from_saved(&back).expect("entrée end_gateway");
        assert_eq!(pos, (8, 100, 8));
        assert_eq!(restored, state);
        // Champs NBT exacts (`saveAdditional`).
        let tag = state.to_nbt();
        assert_eq!(tag.get(NBT_AGE), Some(&Tag::Long(1234)));
        assert_eq!(tag.get(NBT_EXACT_TELEPORT), Some(&Tag::Byte(1)));
        let exit = tag.get(NBT_EXIT_PORTAL).expect("ExitPortal");
        assert_eq!(exit.get("X"), Some(&Tag::Int(100)));
        assert_eq!(exit.get("Y"), Some(&Tag::Int(50)));
        assert_eq!(exit.get("Z"), Some(&Tag::Int(0)));
        let reread = EndGatewayState::from_nbt(&tag);
        assert_eq!(reread.age, 1234);
        assert_eq!(reread.exit_portal, Some((100, 50, 0)));
        assert!(reread.exact_teleport);
        // `exit_portal = None` / `exact = false` : clés omises, état par défaut.
        let plain = EndGatewayState::default();
        let plain_tag = plain.to_nbt();
        assert!(plain_tag.get(NBT_EXIT_PORTAL).is_none());
        assert!(plain_tag.get(NBT_EXACT_TELEPORT).is_none());
        let plain_back = EndGatewayState::from_nbt(&plain_tag);
        assert_eq!(plain_back, plain);
        // Hors `Level.isInSpawnableBounds` : `ExitPortal` ignoré.
        let out_of_bounds = Tag::Compound(vec![
            (NBT_AGE.to_string(), Tag::Long(0)),
            (
                NBT_EXIT_PORTAL.to_string(),
                Tag::Compound(vec![
                    ("X".to_string(), Tag::Int(30_000_000)),
                    ("Y".to_string(), Tag::Int(50)),
                    ("Z".to_string(), Tag::Int(0)),
                ]),
            ),
        ]);
        assert_eq!(EndGatewayState::from_nbt(&out_of_bounds).exit_portal, None);
    }

    /// `set_state_world` crée/oublie l'état (block entity neuf / bloc cassé) et
    /// `to_nbt` sérialise un état sans sortie avec les bonnes clés.
    #[test]
    fn pose_et_retrait_du_bloc_gere_l_etat() {
        data();
        let mut world = World::with_seed_and_dimension(5, Dimension::End);
        world.get_or_create_chunk(0, 0);
        let pos = (2, 70, 2);
        world.set_state_world(
            pos.0,
            pos.1,
            pos.2,
            crate::world::block::default_state(
                crate::world::block::portal::end_gateway_block_id(),
            ),
        );
        assert_eq!(
            state_at(&world, pos),
            Some(&EndGatewayState::default()),
            "état neuf à la pose"
        );
        world.set_block_world(pos.0, pos.1, pos.2, crate::world::chunk::BLOCK_AIR);
        assert!(state_at(&world, pos).is_none(), "état oublié au retrait");
    }
}
