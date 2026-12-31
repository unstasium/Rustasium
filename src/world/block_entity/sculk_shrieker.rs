// world/block_entity/sculk_shrieker.rs — Hurleur sculk (Minecraft 1.20.1).
//
// Port de :
//   · `net.minecraft.world.level.block.SculkShriekerBlock` : propriétés
//     `shrieking` / `can_summon` / `waterlogged`, `tick` (90 ticks), `onRemove`
//     (réponse à la casse pendant un hurlement) ;
//   · `net.minecraft.world.level.block.entity.SculkShriekerBlockEntity` :
//     `warningLevel`, `listener` (`VibrationSystem.Data`), `tryShriek`,
//     `tryToWarn`, `shriek`, `canRespond`, `tryRespond`, `trySummonWarden`
//     et `playWardenReplySound` ;
//   · `net.minecraft.world.entity.monster.warden.WardenSpawnTracker` :
//     `warning_level`, cooldown 200 ticks, décroissance après 12000 ticks,
//     `MAX_WARNING_LEVEL = 4` ; le tracker est porté **par le joueur**
//     (`World::local_player.tracker`, persisté dans `player.json` + NBT Java
//     `playerdata`), pas par le hurleur :
//     plusieurs hurleurs partagent donc le même niveau d'avertissement et le
//     même cooldown, comme Vanilla.
//
// Dans `tryRespond`, Vanilla applique aussi
// `Warden.applyDarknessAround(level, center, null, 40)` (Darkness 260 ticks,
// amplificateur 0, sans particules, aux joueurs en survie/aventure à moins de
// 40 blocs dont l'instance restante est ≤ 199 ticks). Le `World` publie cette
// demande dans `pending_sculk_shrieker_darkness` ; l'app (`app/frame.rs`)
// l'applique au joueur (le `World` ne possède pas les effets du joueur).
//
// Écarts documentés (le moteur n'a pas d'entité Warden dans le `World`) :
//   · `WardenSpawnTracker.tryWarn` est porté pour le **joueur local unique**
//     (`World::local_player` : `position`/`alive`/`spectator` publiés par
//     l'app avant le tick du monde) : source de la vibration = joueur local,
//     liste des joueurs proches à 16 blocs réduite à ce joueur.
//     `hasNearbyWarden` consulte `World::warden_boxes`, boîtes des Wardens
//     vivants publiées par l'app avant le tick du monde ;
//   · `WardenSpawnTracker.tick` est avancé une fois par tick du monde
//     (`world::tick`, dans `tick_world`), pas une fois par hurleur
//     (`World::local_player.tracker`) ;
//   · `trySummonWarden` effectue exactement la recherche `SpawnUtil` (20
//     essais, ±5 XZ, ±6 Y, `ON_TOP_OF_COLLIDER`) et publie la position dans
//     `World::pending_warden_spawns` ; la création du `Mob` Warden est faite
//     par l'app (le `World` ne possède pas les mobs) ;
//   · `Warden.applyDarknessAround` est publié dans
//     `World::pending_sculk_shrieker_darkness` au moment exact de
//     `tryRespond` (fin des 90 ticks de hurlement, que le Warden soit invoqué
//     ou non) ; l'application à `ActiveEffects` est faite par l'app
//     (`App::tick` dans `app/frame.rs`), avec la condition de fraîcheur
//     `MobEffectUtil.addEffectToPlayersAround(..., 200)`.
use crate::world::block::{
    block_of_state, property, state_with_over,
};
use crate::world::chunk::{CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};
use crate::world::game_event::{self, GameEvent, VibrationInfo, VibrationSelector};
use crate::world::world::{ChunkKey, World};

use super::sculk_sensor::center;

/// Position de bloc.
pub type Pos = (i32, i32, i32);

/// `SculkShriekerBlockEntity.WARNING_SOUND_RADIUS`.
pub const WARNING_SOUND_RADIUS: i32 = 10;
/// `SculkShriekerBlockEntity.WARDEN_SPAWN_ATTEMPTS` (Vanilla 1.20.1 : 20).
pub const WARDEN_SPAWN_ATTEMPTS: i32 = 20;
/// `SculkShriekerBlockEntity.WARDEN_SPAWN_RANGE_XZ`.
pub const WARDEN_SPAWN_RANGE_XZ: i32 = 5;
/// `SculkShriekerBlockEntity.WARDEN_SPAWN_RANGE_Y`.
pub const WARDEN_SPAWN_RANGE_Y: i32 = 6;
/// `SculkShriekerBlockEntity.DARKNESS_RADIUS` (`Warden.applyDarknessAround`
/// dans `tryRespond`).
pub const DARKNESS_RADIUS: i32 = 40;
/// `SculkShriekerBlockEntity.SHRIEKING_TICKS`.
pub const SHRIEKING_TICKS: i32 = 90;
/// `SculkShriekerBlockEntity.VibrationUser.LISTENER_RADIUS`.
pub const LISTENER_RANGE: i32 = 8;

/// `WardenSpawnTracker.MAX_WARNING_LEVEL`.
pub const MAX_WARNING_LEVEL: i32 = 4;
/// `WardenSpawnTracker.WARNING_LEVEL_INCREASE_COOLDOWN`.
pub const WARNING_LEVEL_INCREASE_COOLDOWN: i32 = 200;
/// `WardenSpawnTracker.DECREASE_WARNING_LEVEL_EVERY_INTERVAL`.
pub const DECREASE_WARNING_LEVEL_EVERY_INTERVAL: i32 = 12_000;

/// Noms NBT/JSON Vanilla.
pub const KEY_WARNING_LEVEL: &str = "warning_level";
pub const KEY_COOLDOWN_TICKS: &str = "cooldown_ticks";
pub const KEY_TICKS_SINCE_LAST_WARNING: &str = "ticks_since_last_warning";
pub const KEY_SHRIEKING_TICKS: &str = "shrieking_ticks";

/// `WardenSpawnTracker` (champs et bornes Vanilla).
///
/// Sérialisé dans `player.json` (`warden_spawn_tracker`) et dans le compound
/// NBT Java `warden_spawn_tracker` (`ServerPlayer.addAdditionalSaveData`).
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(default)]
pub struct WardenSpawnTracker {
    pub ticks_since_last_warning: i32,
    pub warning_level: i32,
    pub cooldown_ticks: i32,
}

impl WardenSpawnTracker {
    pub fn new(ticks_since_last_warning: i32, warning_level: i32, cooldown_ticks: i32) -> Self {
        Self {
            ticks_since_last_warning: ticks_since_last_warning.max(0),
            warning_level: warning_level.clamp(0, MAX_WARNING_LEVEL),
            cooldown_ticks: cooldown_ticks.max(0),
        }
    }

    /// `WardenSpawnTracker.tick`.
    pub fn tick(&mut self) {
        if self.ticks_since_last_warning >= DECREASE_WARNING_LEVEL_EVERY_INTERVAL {
            self.decrease_warning_level();
            self.ticks_since_last_warning = 0;
        } else {
            self.ticks_since_last_warning += 1;
        }
        if self.cooldown_ticks > 0 {
            self.cooldown_ticks -= 1;
        }
    }

    /// `WardenSpawnTracker.reset`.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn on_cooldown(&self) -> bool {
        self.cooldown_ticks > 0
    }

    /// `WardenSpawnTracker.increaseWarningLevel` : sans effet pendant le
    /// cooldown ; remet le compteur à zéro et pose 200 ticks de cooldown.
    pub fn increase_warning_level(&mut self) {
        if !self.on_cooldown() {
            self.ticks_since_last_warning = 0;
            self.cooldown_ticks = WARNING_LEVEL_INCREASE_COOLDOWN;
            self.set_warning_level(self.warning_level + 1);
        }
    }

    fn decrease_warning_level(&mut self) {
        self.set_warning_level(self.warning_level - 1);
    }

    pub fn set_warning_level(&mut self, level: i32) {
        self.warning_level = level.clamp(0, MAX_WARNING_LEVEL);
    }

    /// Encodage NBT Java (`WardenSpawnTracker.CODEC` :
    /// `ticks_since_last_warning`, `warning_level`, `cooldown_ticks`).
    pub fn to_java_tag(&self) -> mc_anvil::nbt::Tag {
        use mc_anvil::nbt::Tag;
        Tag::Compound(vec![
            (
                KEY_TICKS_SINCE_LAST_WARNING.to_string(),
                Tag::Int(self.ticks_since_last_warning.max(0)),
            ),
            (
                KEY_WARNING_LEVEL.to_string(),
                Tag::Int(self.warning_level.clamp(0, MAX_WARNING_LEVEL)),
            ),
            (
                KEY_COOLDOWN_TICKS.to_string(),
                Tag::Int(self.cooldown_ticks.max(0)),
            ),
        ])
    }

    /// Décodage NBT Java (`WardenSpawnTracker.CODEC` ; champs absents = 0,
    /// entiers négatifs refusés par `ExtraCodecs.NON_NEGATIVE_INT` → 0).
    pub fn from_java_tag(tag: &mc_anvil::nbt::Tag) -> Self {
        let get = |key: &str| {
            tag.get(key)
                .and_then(mc_anvil::nbt::Tag::as_i32)
                .unwrap_or(0)
                .max(0)
        };
        Self::new(
            get(KEY_TICKS_SINCE_LAST_WARNING),
            get(KEY_WARNING_LEVEL),
            get(KEY_COOLDOWN_TICKS),
        )
    }
}

/// État d'un hurleur (partie `SculkShriekerBlockEntity` + `VibrationSystem.Data`).
#[derive(Debug, Clone, PartialEq)]
pub struct SculkShriekerState {
    /// Miroir de `SculkShriekerBlockEntity.warningLevel` (rempli par
    /// `tryToWarn`, remis à 0 par `tryShriek`).
    pub warning_level: i32,
    /// Ticks restants de `shrieking=true` (`SHRIEKING_TICKS`).
    pub shrieking_ticks: i32,
    /// Vibration en cours de trajet (`Data.currentVibration`).
    pub vibration: Option<VibrationInfo>,
    /// Sélection du prochain candidat.
    pub selector: VibrationSelector,
    /// Ticks de trajet restants.
    pub travel_ticks: i32,
}

impl Default for SculkShriekerState {
    fn default() -> Self {
        Self {
            warning_level: 0,
            shrieking_ticks: 0,
            vibration: None,
            selector: VibrationSelector::new(),
            travel_ticks: 0,
        }
    }
}

/// Son à jouer (`SculkShriekerBlockEntity.shriek`, `playWardenReplySound`,
/// `SpawnUtil` d'un Warden).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShriekerEffect {
    pub pos: Pos,
    /// Nom `sounds.json` (ex. `block.sculk_shrieker.shriek`).
    pub sound: &'static str,
    pub volume: f32,
    pub pitch: f32,
}

/// Particule de hurlement (`ShriekParticle`, 10 émissions différées de 5
/// ticks, `LevelRenderer` événement 3007).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShriekParticleSpawn {
    pub pos: Pos,
    /// Délai Vanilla (`j1 * 5`) — conservé pour le rendu.
    pub delay: i32,
}

/// Warden à créer par l'app (`SpawnUtil.trySpawnMob` réussi).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingWardenSpawn {
    /// Position des **pieds** du Warden (bloc).
    pub pos: Pos,
}

/// Demande `Warden.applyDarknessAround(level, center, null, 40)` publiée par
/// `SculkShriekerBlockEntity.tryRespond`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShriekerDarkness {
    /// Centre du hurleur (bloc ; l'app utilise `pos + 0.5` sur chaque axe).
    pub center: Pos,
}

/// `SculkShriekerBlock.SOUND_BY_LEVEL` (1..4).
pub fn warning_sound(level: i32) -> Option<&'static str> {
    match level {
        1 => Some("entity.warden.nearby_close"),
        2 => Some("entity.warden.nearby_closer"),
        3 => Some("entity.warden.nearby_closest"),
        4 => Some("entity.warden.listening_angry"),
        _ => None,
    }
}

/// Vrai si l'id de bloc est `minecraft:sculk_shrieker`.
pub fn is_shrieker_block(id: u16) -> bool {
    crate::minecraft_data::block_name(id) == "sculk_shrieker"
}

/// État de bloc d'un hurleur.
pub fn shrieker_state(shrieking: bool, can_summon: bool, waterlogged: bool) -> Option<u16> {
    let block = crate::minecraft_data::id_by_name("sculk_shrieker")?;
    let b = |v: bool| if v { "true" } else { "false" };
    crate::world::block::state_with(
        block,
        &[
            ("shrieking", b(shrieking)),
            ("can_summon", b(can_summon)),
            ("waterlogged", b(waterlogged)),
        ],
    )
}

/// Vrai si le bloc hurle (`shrieking=true`).
pub fn is_shrieking(state: u16) -> bool {
    property(state, "shrieking") == Some("true")
}

/// `SculkShriekerBlockEntity.canRespond`.
pub fn can_respond(world: &World, pos: Pos) -> bool {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    is_shrieker_block(block_of_state(state))
        && property(state, "can_summon") == Some("true")
        && world.difficulty != 0
        && world.do_warden_spawning
}

/// Centre d'un bloc (`BlockPositionSource`).
pub fn center_block(pos: Pos) -> [f64; 3] {
    center(pos)
}

/// Hurleurs dans le rayon `radius` autour de `source` (union des chunks
/// chargés, triée pour le déterminisme).
pub fn shriekers_in_range(world: &World, source: [f64; 3], radius: f64) -> Vec<Pos> {
    if !(radius.is_finite() && radius >= 0.0) {
        return Vec::new();
    }
    let min_x = (source[0] - radius).floor() as i32;
    let max_x = (source[0] + radius).floor() as i32;
    let min_y = ((source[1] - radius).floor() as i32).max(0);
    let max_y = ((source[1] + radius).floor() as i32).min(CHUNK_SIZE_Y as i32 - 1);
    let min_z = (source[2] - radius).floor() as i32;
    let max_z = (source[2] + radius).floor() as i32;
    if min_y > max_y {
        return Vec::new();
    }
    let cx0 = min_x.div_euclid(CHUNK_SIZE_X as i32);
    let cx1 = max_x.div_euclid(CHUNK_SIZE_X as i32);
    let cz0 = min_z.div_euclid(CHUNK_SIZE_Z as i32);
    let cz1 = max_z.div_euclid(CHUNK_SIZE_Z as i32);
    let mut out = Vec::new();
    for cx in cx0..=cx1 {
        for cz in cz0..=cz1 {
            let Some(arc) = world.get_chunk(cx, cz) else {
                continue;
            };
            let Ok(chunk) = arc.lock() else {
                continue;
            };
            let x0 = min_x.max(cx * CHUNK_SIZE_X as i32);
            let x1 = max_x.min(cx * CHUNK_SIZE_X as i32 + CHUNK_SIZE_X as i32 - 1);
            let z0 = min_z.max(cz * CHUNK_SIZE_Z as i32);
            let z1 = max_z.min(cz * CHUNK_SIZE_Z as i32 + CHUNK_SIZE_Z as i32 - 1);
            for x in x0..=x1 {
                for z in z0..=z1 {
                    for y in min_y..=max_y {
                        let state = chunk.get_state_world(x, y, z);
                        if is_shrieker_block(block_of_state(state)) {
                            out.push((x, y, z));
                        }
                    }
                }
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// `VibrationUser.canReceiveVibration` : pas de hurlement en cours et source
/// joueur. Le moteur ne transporte pas d'identité d'entité : toute vibration
/// du tag `vibrations` est considérée comme pouvant provenir d'un joueur.
pub fn can_receive_vibration(world: &World, pos: Pos) -> bool {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    is_shrieker_block(block_of_state(state)) && !is_shrieking(state)
}

/// **Un pas de tick** des hurleurs : décroissance du tracker, fin des 90 ticks
/// de hurlement (puis `tryRespond`), sélection/trajet des vibrations et
/// réception (`onReceiveVibration` → `tryShriek`).
///
/// Renvoie les chunks dont l'état de bloc a changé.
pub fn tick_world(world: &mut World) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let mut positions: Vec<Pos> = world.sculk_shriekers.keys().copied().collect();
    // États restaurés depuis `block_entities.json` : adoptés au premier tick.
    // Fusion O(n log n) : `extend` puis `sort`/`dedup` au lieu d'un
    // `Vec::contains` linéaire par entrée du registre.
    positions.extend(crate::world::block_entity::positions_of(
        crate::world::block_entity::BlockEntityKind::SculkShrieker,
    ));
    positions.sort_unstable();
    positions.dedup();
    let now = world.ticks.now();
    // `ServerPlayer.tick` → `wardenSpawnTracker.tick()` : une fois par tick
    // du monde et par joueur, indépendamment du nombre de hurleurs.
    world.local_player.tracker.tick();

    for pos in positions {
        let cx = pos.0.div_euclid(CHUNK_SIZE_X as i32);
        let cz = pos.2.div_euclid(CHUNK_SIZE_Z as i32);
        if world.get_chunk(cx, cz).is_none() {
            continue;
        }
        let block_state = world.get_state_world(pos.0, pos.1, pos.2);
        if !is_shrieker_block(block_of_state(block_state)) {
            world.sculk_shriekers.remove(&pos);
            crate::world::block_entity::forget(pos);
            continue;
        }
        let (mut st, registered) = adopt_state(world, pos);
        let before = st.clone();

        // `SculkShriekerBlock.tick` : fin des 90 ticks de hurlement.
        if st.shrieking_ticks > 0 {
            st.shrieking_ticks -= 1;
            if st.shrieking_ticks == 0 {
                if let Some(next) = state_with_over(block_state, &[("shrieking", "false")]) {
                    world.set_state_world(pos.0, pos.1, pos.2, next);
                    mark_dirty(&mut dirty, pos);
                    try_respond(world, pos, &mut st);
                }
            }
        } else if is_shrieking(block_state) {
            // Bloc restauré en plein hurlement sans compteur : Vanilla a
            // planifié le tick à 90, on repart de la constante.
            st.shrieking_ticks = SHRIEKING_TICKS;
        }

        // `VibrationSystem.Ticker.tick`.
        if st.vibration.is_none() {
            if let Some(vibration) = st.selector.chosen_candidate(now) {
                let travel = vibration.distance.floor() as i32;
                st.vibration = Some(vibration);
                st.travel_ticks = travel;
                st.selector.start_over();
            }
        }
        if let Some(vibration) = st.vibration.clone() {
            st.travel_ticks -= 1;
            if st.travel_ticks <= 0 {
                st.vibration = None;
                st.travel_ticks = 0;
                if can_receive_vibration(world, pos) {
                    try_shriek(world, pos, &mut st);
                }
            }
        }

        if !registered || st != before {
            store_state(pos, &st);
        }
        world.sculk_shriekers.insert(pos, st);
    }
    dirty
}

/// Renvoie l'état adopté et `true` s'il venait du registre persisté.
fn adopt_state(world: &World, pos: Pos) -> (SculkShriekerState, bool) {
    // Registre prioritaire (source persistée) ; cache du monde en repli.
    match crate::world::block_entity::get(pos) {
        Some(crate::world::block_entity::BlockEntity::SculkShrieker(st)) => (st, true),
        _ => (
            world
                .sculk_shriekers
                .get(&pos)
                .cloned()
                .unwrap_or_default(),
            false,
        ),
    }
}

/// État mutable d'un hurleur, initialisé depuis le block entity persisté.
pub fn ensure_state(world: &mut World, pos: Pos) -> &mut SculkShriekerState {
    if !world.sculk_shriekers.contains_key(&pos) {
        if let Some(crate::world::block_entity::BlockEntity::SculkShrieker(st)) =
            crate::world::block_entity::get(pos)
        {
            world.sculk_shriekers.insert(pos, st);
        }
    }
    world.sculk_shriekers.entry(pos).or_default()
}

fn store_state(pos: Pos, state: &SculkShriekerState) {
    crate::world::block_entity::store(
        pos,
        crate::world::block_entity::BlockEntity::SculkShrieker(state.clone()),
    );
}

/// `SculkShriekerBlockEntity.tryShriek`.
pub fn try_shriek(world: &mut World, pos: Pos, st: &mut SculkShriekerState) {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if !is_shrieker_block(block_of_state(state)) || is_shrieking(state) {
        return;
    }
    st.warning_level = 0;
    if !can_respond(world, pos) || try_to_warn(world, pos, st) {
        shriek(world, pos, st);
    }
}

/// `WardenSpawnTracker.hasNearbyWarden` : un Warden dont l'AABB coupe
/// `AABB.ofSize(center(BlockPos), 48, 48, 48)` bloque tout nouvel
/// avertissement (rayon 24 autour du centre du bloc).
pub fn has_nearby_warden(world: &World, pos: Pos) -> bool {
    let cx = pos.0 as f64 + 0.5;
    let cy = pos.1 as f64 + 0.5;
    let cz = pos.2 as f64 + 0.5;
    const HALF: f64 = 24.0;
    let (min_x, min_y, min_z) = (cx - HALF, cy - HALF, cz - HALF);
    let (max_x, max_y, max_z) = (cx + HALF, cy + HALF, cz + HALF);
    world.warden_boxes.iter().any(|&(min, max)| {
        min[0] < max_x
            && max[0] > min_x
            && min[1] < max_y
            && max[1] > min_y
            && min[2] < max_z
            && max[2] > min_z
    })
}

/// `WardenSpawnTracker.tryWarn` pour le joueur local unique :
///   · `hasNearbyWarden` (cube 48 autour du bloc) → vide ;
///   · joueurs proches = joueur local (source de la vibration) s'il est vivant
///     et non spectateur ; l'absence de joueur (ou spectateur/mort) → vide ;
///   · si le tracker du joueur local est en cooldown → vide ;
///   · sinon `increaseWarningLevel()` puis `copyData` (même joueur) et renvoie
///     le nouveau niveau.
pub fn try_warn(world: &mut World, pos: Pos) -> Option<i32> {
    if has_nearby_warden(world, pos) {
        return None;
    }
    if world.local_player.position.is_none()
        || !world.local_player.alive
        || world.local_player.spectator
    {
        return None;
    }
    if world.local_player.tracker.on_cooldown() {
        return None;
    }
    world.local_player.tracker.increase_warning_level();
    Some(world.local_player.tracker.warning_level)
}

/// `SculkShriekerBlockEntity.tryToWarn` : incrémente le tracker du joueur si
/// possible et reporte le niveau dans `SculkShriekerState::warning_level`
/// (comme `OptionalInt.ifPresent` en Java).
fn try_to_warn(world: &mut World, pos: Pos, st: &mut SculkShriekerState) -> bool {
    match try_warn(world, pos) {
        Some(level) => {
            st.warning_level = level;
            true
        }
        None => false,
    }
}

/// `SculkShriekerBlockEntity.shriek` : `shrieking=true`, tick planifié à 90,
/// événement 3007 (son + particules) et `GameEvent.SHRIEK`.
fn shriek(world: &mut World, pos: Pos, st: &mut SculkShriekerState) {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let Some(next) = state_with_over(state, &[("shrieking", "true")]) else {
        return;
    };
    world.set_state_world(pos.0, pos.1, pos.2, next);
    st.shrieking_ticks = SHRIEKING_TICKS;
    let waterlogged = property(next, "waterlogged") == Some("true");
    if !waterlogged {
        let pitch = 0.6 + next_f32(world) * 0.4;
        world.pending_sculk_shrieker_effects.push(ShriekerEffect {
            pos,
            sound: "block.sculk_shrieker.shriek",
            volume: 2.0,
            // `0.6F + random.nextFloat() * 0.4F`.
            pitch,
        });
    }
    // `LevelRenderer` 3007 : 10 `ShriekParticleOption(j1 * 5)` à
    // `(x+0.5, y+TOP_Y, z+0.5)` ; `TOP_Y = 0.5` (collider 8/16).
    for j in 0..10 {
        world.pending_sculk_shriek_particles.push(ShriekParticleSpawn {
            pos,
            delay: j * 5,
        });
    }
    // `level.gameEvent(SHRIEK, pos, context)`.
    let _ = game_event::emit(
        world,
        GameEvent::Shriek,
        center(pos),
        game_event::GameEventContext::default(),
    );
}

/// `SculkShriekerBlockEntity.tryRespond` : Warden ou son de réponse, puis
/// `Warden.applyDarknessAround(level, center, null, 40)`.
pub fn try_respond(world: &mut World, pos: Pos, st: &mut SculkShriekerState) {
    if !can_respond(world, pos) || st.warning_level <= 0 {
        return;
    }
    if !try_summon_warden(world, pos, st) {
        play_warden_reply_sound(world, pos, st.warning_level);
    }
    // `Warden.applyDarknessAround(p_222840_, Vec3.atCenterOf(getBlockPos()),
    // (Entity)null, 40)` : hors du `if (!trySummonWarden(...))`, donc émis
    // même quand le Warden est invoqué.
    world
        .pending_sculk_shrieker_darkness
        .push(ShriekerDarkness { center: pos });
}

/// `SculkShriekerBlockEntity.trySummonWarden` : `warningLevel < 4` → échec,
/// sinon `SpawnUtil.trySpawnMob(WARDEN, TRIGGERED, pos, 20, 5, 6,
/// ON_TOP_OF_COLLIDER)`.
pub fn try_summon_warden(world: &mut World, pos: Pos, st: &SculkShriekerState) -> bool {
    if st.warning_level < MAX_WARNING_LEVEL {
        return false;
    }
    let Some(spawn) = find_spawn_position(world, pos) else {
        return false;
    };
    world.pending_warden_spawns.push(PendingWardenSpawn { pos: spawn });
    // `Warden.finalizeSpawn` + `Emerging.start` jouent eux-mêmes
    // `entity.warden.agitated` (5.0) puis `entity.warden.emerge` (5.0) : le
    // hurleur n'ajoute aucun son (Vanilla `trySummonWarden` n'en joue pas).
    true
}

/// `SpawnUtil.trySpawnMob` + `moveToPossibleSpawnPosition` pour
/// `Strategy.ON_TOP_OF_COLLIDER`.
fn find_spawn_position(world: &mut World, origin: Pos) -> Option<Pos> {
    for _ in 0..WARDEN_SPAWN_ATTEMPTS {
        let j = random_between_inclusive(world, -WARDEN_SPAWN_RANGE_XZ, WARDEN_SPAWN_RANGE_XZ);
        let k = random_between_inclusive(world, -WARDEN_SPAWN_RANGE_XZ, WARDEN_SPAWN_RANGE_XZ);
        let mut target = (
            origin.0 + j,
            origin.1 + WARDEN_SPAWN_RANGE_Y,
            origin.2 + k,
        );
        if move_to_possible_spawn_position(world, WARDEN_SPAWN_RANGE_Y, &mut target) {
            // `checkSpawnRules`/`checkSpawnObstruction` : le placement
            // ON_TOP_OF_COLLIDER garantit déjà un sol plein et un volume vide.
            return Some(target);
        }
    }
    None
}

/// `SpawnUtil.moveToPossibleSpawnPosition` : descente de `range` blocs, sol
/// plein vers le haut et volume de spawn sans collision.
fn move_to_possible_spawn_position(world: &World, range: i32, target: &mut Pos) -> bool {
    let mut below = *target;
    for _ in 0..(range * 2 + 1) {
        below.1 -= 1;
        let above = (below.0, below.1 + 1, below.2);
        let ground_state = world.get_state_world(below.0, below.1, below.2);
        let feet_state = world.get_state_world(above.0, above.1, above.2);
        if can_spawn_on(ground_state, feet_state) {
            *target = above;
            return true;
        }
    }
    false
}

fn can_spawn_on(ground_state: u16, feet_state: u16) -> bool {
    let feet_boxes = crate::physics::collision::block_collision_boxes_for_state(feet_state);
    if !feet_boxes.is_empty() {
        return false;
    }
    let ground_boxes = crate::physics::collision::block_collision_boxes_for_state(ground_state);
    crate::world::block_model::is_face_full(ground_boxes, crate::world::chunk::Face::Up)
}

/// `SculkShriekerBlockEntity.playWardenReplySound` : son du niveau, à ±10
/// blocs sur chaque axe.
fn play_warden_reply_sound(world: &mut World, pos: Pos, level: i32) {
    let Some(sound) = warning_sound(level) else {
        return;
    };
    let offset = |world: &mut World| {
        random_between_inclusive(world, -WARNING_SOUND_RADIUS, WARNING_SOUND_RADIUS)
    };
    let x = pos.0 + offset(world);
    let y = pos.1 + offset(world);
    let z = pos.2 + offset(world);
    world.pending_sculk_shrieker_effects.push(ShriekerEffect {
        pos: (x, y, z),
        sound,
        volume: 5.0,
        pitch: 1.0,
    });
}

fn mark_dirty(dirty: &mut Vec<ChunkKey>, pos: Pos) {
    let key = (
        pos.0.div_euclid(CHUNK_SIZE_X as i32),
        pos.2.div_euclid(CHUNK_SIZE_Z as i32),
    );
    if !dirty.contains(&key) {
        dirty.push(key);
    }
}

// ─────────────────────────── PRNG déterministe ─────────────────────────────

fn next_u32(world: &mut World) -> u32 {
    let mut x = world.random_tick_rng | 1;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    world.random_tick_rng = x;
    x
}

fn next_i32(world: &mut World, bound: i32) -> i32 {
    if bound <= 0 {
        return 0;
    }
    (next_u32(world) as i32 & i32::MAX) % bound
}

/// `Mth.randomBetweenInclusive`.
fn random_between_inclusive(world: &mut World, min: i32, max: i32) -> i32 {
    if max <= min {
        return min;
    }
    min + next_i32(world, max - min + 1)
}

fn next_f32(world: &mut World) -> f32 {
    (next_u32(world) >> 8) as f32 / 16_777_216.0
}

// ─────────────────────── Persistance / intégration ─────────────────────────

impl SculkShriekerState {
    /// Champs persistés (`block_entities.json`). `warning_level` est la clé
    /// NBT Vanilla du hurleur (`saveAdditional`) ; le tracker de cooldown et
    /// de décroissance vit sur le joueur (`World::local_player.tracker`). Les clés
    /// `cooldown_ticks`/`ticks_since_last_warning` d'anciennes sauvegardes
    /// sont ignorées à la lecture (elles n'étaient pas Vanilla).
    pub fn save_data(&self, data: &mut std::collections::HashMap<String, i64>) {
        data.insert(KEY_WARNING_LEVEL.to_string(), self.warning_level as i64);
        data.insert(
            KEY_SHRIEKING_TICKS.to_string(),
            self.shrieking_ticks as i64,
        );
    }

    pub fn load_data(data: &std::collections::HashMap<String, i64>) -> Self {
        let get = |key: &str| data.get(key).copied().unwrap_or(0) as i32;
        let mut st = SculkShriekerState::default();
        st.warning_level = get(KEY_WARNING_LEVEL).clamp(0, MAX_WARNING_LEVEL);
        st.shrieking_ticks = get(KEY_SHRIEKING_TICKS).max(0).min(SHRIEKING_TICKS);
        st
    }
}

impl World {
    /// Draine les sons des hurleurs sculk (hurlement, réponses de Warden).
    pub fn take_sculk_shrieker_effects(&mut self) -> Vec<ShriekerEffect> {
        std::mem::take(&mut self.pending_sculk_shrieker_effects)
    }

    /// Draine les particules de hurlement à créer au rendu.
    pub fn take_sculk_shriek_particles(&mut self) -> Vec<ShriekParticleSpawn> {
        std::mem::take(&mut self.pending_sculk_shriek_particles)
    }

    /// Draine les Wardens à faire apparaître (l'app crée les `Mob`).
    pub fn take_warden_spawns(&mut self) -> Vec<PendingWardenSpawn> {
        std::mem::take(&mut self.pending_warden_spawns)
    }

    /// Draine les demandes d'effet Darkness (`tryRespond` →
    /// `Warden.applyDarknessAround(..., 40)`).
    pub fn take_sculk_shrieker_darkness(&mut self) -> Vec<ShriekerDarkness> {
        std::mem::take(&mut self.pending_sculk_shrieker_darkness)
    }
}

/// Installe un hurleur neuf à `pos` (utilisé par les tests et la pose).
pub fn install(world: &mut World, pos: Pos, can_summon: bool) -> bool {
    let Some(state) = shrieker_state(false, can_summon, false) else {
        return false;
    };
    if !world.set_state_world_no_update(pos.0, pos.1, pos.2, state) {
        return false;
    }
    let st = SculkShriekerState::default();
    store_state(pos, &st);
    world.sculk_shriekers.insert(pos, st);
    true
}

/// État d'un hurleur (lecture seule).
pub fn state_at(world: &World, pos: Pos) -> Option<&SculkShriekerState> {
    world.sculk_shriekers.get(&pos)
}

/// Table position → état (tests/diagnostics).
pub fn states(world: &World) -> &crate::world::world::PosMap<SculkShriekerState> {
    &world.sculk_shriekers
}

/// Oublie l'état d'un hurleur (bloc cassé/remplacé).
pub fn forget(world: &mut World, pos: Pos) -> bool {
    crate::world::block_entity::forget(pos);
    world.sculk_shriekers.remove(&pos).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::game_event::GameEventContext;
    use crate::world::world::World;

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn test_world() -> World {
        data();
        let mut world = World::with_seed(42);
        world.set_random_tick_speed(0);
        for cx in -1..=2 {
            for cz in -1..=1 {
                world.get_or_create_chunk(cx, cz);
            }
        }
        // Joueur local présent près des hurleurs des tests : sans joueur
        // vivant non spectateur, `WardenSpawnTracker.tryWarn` reste vide.
        world.local_player.position = Some([4.5, 100.0, 4.5]);
        world.local_player.alive = true;
        world.local_player.spectator = false;
        world
    }

    fn set_floor(world: &mut World, x: i32, y: i32, z: i32) {
        for dx in -8..=8 {
            for dz in -8..=8 {
                world.set_block_world(x + dx, y, z + dz, crate::world::chunk::BLOCK_STONE);
            }
        }
    }

    #[test]
    fn tracker_cooldown_and_warning_level_match_vanilla() {
        let mut tracker = WardenSpawnTracker::default();
        tracker.increase_warning_level();
        assert_eq!(tracker.warning_level, 1);
        assert_eq!(tracker.cooldown_ticks, 200);
        // Pendant le cooldown : aucune augmentation.
        tracker.increase_warning_level();
        assert_eq!(tracker.warning_level, 1);
        for _ in 0..200 {
            tracker.tick();
        }
        assert_eq!(tracker.cooldown_ticks, 0);
        tracker.increase_warning_level();
        assert_eq!(tracker.warning_level, 2);
        tracker.set_warning_level(99);
        assert_eq!(tracker.warning_level, MAX_WARNING_LEVEL);
    }

    #[test]
    fn warning_level_decays_after_12000_ticks() {
        let mut tracker = WardenSpawnTracker::new(0, 4, 0);
        for _ in 0..=DECREASE_WARNING_LEVEL_EVERY_INTERVAL {
            tracker.tick();
        }
        assert_eq!(tracker.warning_level, 3);
        assert_eq!(tracker.ticks_since_last_warning, 0);
    }

    #[test]
    fn shriek_sets_block_and_90_tick_countdown() {
        let mut world = test_world();
        let pos = (4, 100, 4);
        set_floor(&mut world, 4, 99, 4);
        assert!(install(&mut world, pos, true));
        let mut st = SculkShriekerState::default();
        try_shriek(&mut world, pos, &mut st);
        assert!(is_shrieking(world.get_state_world(4, 100, 4)));
        assert_eq!(st.shrieking_ticks, SHRIEKING_TICKS);
        assert_eq!(st.warning_level, 1);
        let effects = world.take_sculk_shrieker_effects();
        assert!(effects
            .iter()
            .any(|e| e.sound == "block.sculk_shrieker.shriek"));
        assert_eq!(world.take_sculk_shriek_particles().len(), 10);

        for _ in 0..SHRIEKING_TICKS {
            world.sculk_shriekers.insert(pos, st.clone());
            crate::world::block_entity::store(
                pos,
                crate::world::block_entity::BlockEntity::SculkShrieker(st.clone()),
            );
            tick_world(&mut world);
            st = world.sculk_shriekers.get(&pos).cloned().unwrap();
        }
        assert!(!is_shrieking(world.get_state_world(4, 100, 4)));
    }

    #[test]
    fn can_summon_false_prevents_summon_but_not_shriek() {
        let mut world = test_world();
        let pos = (4, 100, 4);
        assert!(install(&mut world, pos, false));
        let mut st = SculkShriekerState::default();
        try_shriek(&mut world, pos, &mut st);
        assert_eq!(st.warning_level, 0, "canRespond faux : pas d'avertissement");
        assert!(is_shrieking(world.get_state_world(4, 100, 4)));
    }

    #[test]
    fn peaceful_and_gamerule_block_response() {
        let mut world = test_world();
        let pos = (4, 100, 4);
        assert!(install(&mut world, pos, true));
        world.difficulty = 0;
        let mut st = SculkShriekerState::default();
        try_shriek(&mut world, pos, &mut st);
        assert_eq!(st.warning_level, 0);
        assert!(is_shrieking(world.get_state_world(4, 100, 4)));

        world.difficulty = 2;
        world.do_warden_spawning = false;
        let mut st = SculkShriekerState::default();
        try_shriek(&mut world, pos, &mut st);
        assert_eq!(st.warning_level, 0);
    }

    #[test]
    fn summon_requires_level_four_and_finds_ground() {
        let mut world = test_world();
        let pos = (4, 100, 4);
        set_floor(&mut world, 4, 99, 4);
        assert!(install(&mut world, pos, true));
        let mut st = SculkShriekerState::default();
        st.warning_level = 3;
        assert!(!try_summon_warden(&mut world, pos, &st));
        assert!(world.take_warden_spawns().is_empty());

        st.warning_level = 4;
        assert!(try_summon_warden(&mut world, pos, &st));
        let spawns = world.take_warden_spawns();
        assert_eq!(spawns.len(), 1);
        let (x, y, z) = spawns[0].pos;
        // Sol posé à y=99 : les pieds sont à y=100.
        assert_eq!(y, 100);
        assert!((x - 4).abs() <= WARDEN_SPAWN_RANGE_XZ);
        assert!((z - 4).abs() <= WARDEN_SPAWN_RANGE_XZ);
    }

    #[test]
    fn respond_publishes_darkness_request_au_moment_du_try_respond() {
        let mut world = test_world();
        let pos = (4, 100, 4);
        assert!(install(&mut world, pos, true));
        let mut st = SculkShriekerState::default();
        // warningLevel 0 : rien.
        try_respond(&mut world, pos, &mut st);
        assert!(world.take_sculk_shrieker_darkness().is_empty());
        // warningLevel > 0 et can_summon : une demande au centre du bloc.
        st.warning_level = 1;
        try_respond(&mut world, pos, &mut st);
        let requests = world.take_sculk_shrieker_darkness();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].center, pos);
        // can_summon=false : aucune réponse ni Darkness.
        assert!(install(&mut world, pos, false));
        try_respond(&mut world, pos, &mut st);
        assert!(world.take_sculk_shrieker_darkness().is_empty());
        // Difficulté paisible : aucune réponse.
        assert!(install(&mut world, pos, true));
        world.difficulty = 0;
        try_respond(&mut world, pos, &mut st);
        assert!(world.take_sculk_shrieker_darkness().is_empty());
        assert_eq!(DARKNESS_RADIUS, 40);
    }

    #[test]
    fn summon_fails_without_ground() {
        let mut world = test_world();
        let pos = (40, 200, 5);
        for x in 34..=46 {
            for z in -1..=11 {
                for y in 193..=207 {
                    world.set_block_world(x, y, z, crate::world::chunk::BLOCK_AIR);
                }
            }
        }
        assert!(install(&mut world, pos, true));
        let st = SculkShriekerState {
            warning_level: 4,
            ..Default::default()
        };
        assert!(!try_summon_warden(&mut world, pos, &st));
    }

    #[test]
    fn warning_requires_cooldown_between_shrieks() {
        let mut world = test_world();
        let pos = (4, 100, 4);
        assert!(install(&mut world, pos, true));
        let mut st = SculkShriekerState::default();
        try_shriek(&mut world, pos, &mut st);
        assert_eq!(st.warning_level, 1);
        // Fin du hurlement (90 ticks), puis second essai immédiat : le tracker
        // est encore en cooldown (200) → pas d'augmentation.
        st.shrieking_ticks = 0;
        let state = state_with_over(world.get_state_world(4, 100, 4), &[("shrieking", "false")])
            .unwrap();
        world.set_state_world(4, 100, 4, state);
        try_shriek(&mut world, pos, &mut st);
        assert_eq!(st.warning_level, 0, "tryShriek remet warningLevel à 0");
        assert!(world.local_player.tracker.on_cooldown());
    }

    /// Le tracker appartient **au joueur** (pas au hurleur) : deux hurleurs
    /// distincts partagent niveau d'avertissement et cooldown, comme
    /// `ServerPlayer.getWardenSpawnTracker()` en Vanilla.
    #[test]
    fn deux_hurleurs_partagent_le_tracker_du_joueur() {
        let mut world = test_world();
        let a = (4, 100, 4);
        let b = (20, 100, 4);
        set_floor(&mut world, 4, 99, 4);
        set_floor(&mut world, 20, 99, 4);
        assert!(install(&mut world, a, true));
        assert!(install(&mut world, b, true));

        let mut st_a = SculkShriekerState::default();
        try_shriek(&mut world, a, &mut st_a);
        assert_eq!(st_a.warning_level, 1);
        assert_eq!(world.local_player.tracker.warning_level, 1);
        assert_eq!(
            world.local_player.tracker.cooldown_ticks,
            WARNING_LEVEL_INCREASE_COOLDOWN
        );

        // Cooldown partagé : le second hurleur ne peut pas avertir.
        let mut st_b = SculkShriekerState::default();
        try_shriek(&mut world, b, &mut st_b);
        assert_eq!(st_b.warning_level, 0);
        assert!(!is_shrieking(world.get_state_world(b.0, b.1, b.2)));

        // Cooldown écoulé : le second hurleur reprend au niveau 2.
        world.local_player.tracker.cooldown_ticks = 0;
        try_shriek(&mut world, b, &mut st_b);
        assert_eq!(st_b.warning_level, 2);
        assert_eq!(world.local_player.tracker.warning_level, 2);
    }

    /// `tryWarn` exige un joueur vivant non spectateur ; sans joueur publié
    /// (ou mort/spectateur), aucun avertissement ni hurlement.
    #[test]
    fn try_warn_exige_un_joueur_vivant_non_spectateur() {
        for (position, alive, spectator) in [
            (None, true, false),
            (Some([4.5, 100.0, 4.5]), false, false),
            (Some([4.5, 100.0, 4.5]), true, true),
        ] {
            let mut world = test_world();
            let pos = (4, 100, 4);
            assert!(install(&mut world, pos, true));
            world.local_player.position = position;
            world.local_player.alive = alive;
            world.local_player.spectator = spectator;
            let mut st = SculkShriekerState::default();
            assert_eq!(try_warn(&mut world, pos), None);
            assert!(!try_to_warn(&mut world, pos, &mut st));
            try_shriek(&mut world, pos, &mut st);
            assert_eq!(st.warning_level, 0);
            assert!(!is_shrieking(world.get_state_world(4, 100, 4)));
        }
    }

    /// `WardenSpawnTracker.tick` avance une fois par tick du monde, pas une
    /// fois par hurleur ; la décroissance à 12000 ticks s'applique aussi.
    #[test]
    fn tick_world_avance_le_tracker_une_fois_par_tick() {
        let mut world = test_world();
        for pos in [(4, 100, 4), (20, 100, 4)] {
            assert!(install(&mut world, pos, true));
        }
        world.local_player.tracker = WardenSpawnTracker::new(0, 1, 5);
        tick_world(&mut world);
        assert_eq!(world.local_player.tracker.cooldown_ticks, 4, "un seul décrément");
        assert_eq!(world.local_player.tracker.ticks_since_last_warning, 1);

        world.local_player.tracker = WardenSpawnTracker::new(
            DECREASE_WARNING_LEVEL_EVERY_INTERVAL,
            3,
            0,
        );
        tick_world(&mut world);
        assert_eq!(world.local_player.tracker.warning_level, 2);
        assert_eq!(world.local_player.tracker.ticks_since_last_warning, 0);
    }

    /// `WardenSpawnTracker.CODEC` Java : aller-retour du compound NBT,
    /// champs absents = 0, entiers négatifs ramenés à 0.
    #[test]
    fn warden_tracker_nbt_java_aller_retour() {
        use mc_anvil::nbt::Tag;
        let tracker = WardenSpawnTracker::new(120, 3, 77);
        let tag = tracker.to_java_tag();
        assert_eq!(tag.get("ticks_since_last_warning"), Some(&Tag::Int(120)));
        assert_eq!(tag.get("warning_level"), Some(&Tag::Int(3)));
        assert_eq!(tag.get("cooldown_ticks"), Some(&Tag::Int(77)));
        assert_eq!(WardenSpawnTracker::from_java_tag(&tag), tracker);

        let empty = Tag::Compound(Vec::new());
        assert_eq!(WardenSpawnTracker::from_java_tag(&empty), WardenSpawnTracker::default());
        let mut negative = Tag::Compound(Vec::new());
        negative.set("ticks_since_last_warning", Tag::Int(-5));
        negative.set("warning_level", Tag::Int(99));
        negative.set("cooldown_ticks", Tag::Int(-2));
        let parsed = WardenSpawnTracker::from_java_tag(&negative);
        assert_eq!(parsed.ticks_since_last_warning, 0);
        assert_eq!(parsed.warning_level, MAX_WARNING_LEVEL);
        assert_eq!(parsed.cooldown_ticks, 0);
    }

    #[test]
    fn vibration_reaches_shrieker_after_travel() {
        let mut world = test_world();
        let pos = (5, 100, 5);
        assert!(install(&mut world, pos, true));
        world.set_block_world(2, 100, 5, crate::world::chunk::BLOCK_STONE);
        let accepted = game_event::emit(
            &mut world,
            GameEvent::BlockPlace,
            [2.5, 100.5, 5.5],
            GameEventContext::default(),
        );
        assert_eq!(accepted, 1, "le hurleur écoute aussi les vibrations");
        assert_eq!(
            world.sculk_shriekers[&pos]
                .selector
                .candidate()
                .unwrap()
                .distance,
            3.0
        );
        for _ in 0..4 {
            world.tick();
        }
        assert!(is_shrieking(world.get_state_world(5, 100, 5)));
    }

    #[test]
    fn listener_radius_is_eight_blocks() {
        let mut world = test_world();
        let pos = (30, 100, 5);
        assert!(install(&mut world, pos, true));
        assert_eq!(
            game_event::emit(
                &mut world,
                GameEvent::BlockPlace,
                [21.5, 100.5, 5.5],
                GameEventContext::default()
            ),
            0
        );
        assert!(world.sculk_shriekers[&pos].selector.candidate().is_none());
    }

    /// `WardenSpawnTracker.hasNearbyWarden` : un Warden dont l'AABB coupe le
    /// cube de 48 blocs autour du hurleur rend `tryWarn` vide (ni incrément
    /// d'avertissement, ni hurlement).
    #[test]
    fn nearby_warden_blocks_warning_increase() {
        let mut world = test_world();
        let pos = (4, 100, 4);
        set_floor(&mut world, 4, 99, 4);
        assert!(install(&mut world, pos, true));
        let mut st = SculkShriekerState::default();
        // Warden à 24 blocs du centre sur X : bord de AABB incluse (le cube
        // s'étend de x+0.5−24 à x+0.5+24).
        world.warden_boxes.push((
            [4.5 + 23.5, 99.0, 3.8],
            [4.5 + 24.5, 102.0, 4.8],
        ));
        assert!(has_nearby_warden(&world, pos));
        try_shriek(&mut world, pos, &mut st);
        assert_eq!(st.warning_level, 0, "aucun avertissement près d'un Warden");
        assert!(
            !is_shrieking(world.get_state_world(4, 100, 4)),
            "tryWarn vide : pas de hurlement"
        );

        // Warden à 25 blocs : hors du cube, l'avertissement reprend.
        let mut world = test_world();
        assert!(install(&mut world, pos, true));
        world.warden_boxes.push((
            [4.5 + 25.0, 99.0, 3.8],
            [4.5 + 26.0, 102.0, 4.8],
        ));
        assert!(!has_nearby_warden(&world, pos));
        let mut st = SculkShriekerState::default();
        try_shriek(&mut world, pos, &mut st);
        assert_eq!(st.warning_level, 1);
    }

    /// La sérialisation conserve `warning_level` et `shrieking_ticks` ; le
    /// cooldown et le compteur de ticks sont portés par le joueur.
    #[test]
    fn sentinel_state_round_trips_through_saved_entry() {
        use crate::world::block_entity::{self, BlockEntity, BlockEntityKind};
        let mut data = std::collections::HashMap::new();
        let mut st = SculkShriekerState::default();
        st.warning_level = 3;
        st.shrieking_ticks = 42;
        st.save_data(&mut data);
        assert!(!data.contains_key(KEY_COOLDOWN_TICKS), "tracker sur le joueur");
        let saved = crate::saves::SavedBlockEntity {
            pos: [4, 100, 4],
            kind: "sculk_shrieker".to_string(),
            slots: Vec::new(),
            data,
            metas: Vec::new(),
            extra: std::collections::HashMap::new(),
        };
        let (pos, be) = block_entity::from_saved(&saved).unwrap();
        assert_eq!(pos, (4, 100, 4));
        let BlockEntity::SculkShrieker(back) = be else {
            panic!("type attendu sculk_shrieker");
        };
        assert!(BlockEntityKind::from_name("sculk_shrieker").is_some());
        assert_eq!(back.warning_level, 3);
        assert_eq!(back.shrieking_ticks, 42);
    }

    /// Déterminisme : deux mondes identiques produisent le même hurlement et
    /// les mêmes effets après les mêmes entrées.
    #[test]
    fn shrieker_pipeline_is_deterministic() {
        fn run() -> (bool, i32, usize, Option<(i32, i32, i32)>) {
            let mut world = test_world();
            let pos = (5, 100, 5);
            set_floor(&mut world, 5, 99, 5);
            assert!(install(&mut world, pos, true));
            game_event::emit(
                &mut world,
                GameEvent::BlockPlace,
                [2.5, 100.5, 5.5],
                GameEventContext::default(),
            );
            for _ in 0..5 {
                world.tick();
            }
            let st = world.sculk_shriekers.get(&pos).cloned().unwrap_or_default();
            let spawn = world.take_warden_spawns().first().map(|s| s.pos);
            let effects = world.take_sculk_shrieker_effects().len();
            (
                is_shrieking(world.get_state_world(5, 100, 5)),
                st.warning_level,
                effects,
                spawn,
            )
        }
        assert_eq!(run(), run());
    }
}
