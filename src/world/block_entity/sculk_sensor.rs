// world/block_entity/sculk_sensor.rs — Capteur sculk (Minecraft 1.20.1).
//
// Port de :
//   · `net.minecraft.world.level.block.SculkSensorBlock` : phase
//     (`inactive`/`active`/`cooldown`), propriété `power`, `ACTIVE_TICKS = 30`,
//     `COOLDOWN_TICKS = 10`, `canActivate`, `activate`, `deactivate` ;
//   · `.../block/entity/SculkSensorBlockEntity` : `last_vibration_frequency`,
//     `VibrationUser` (rayon 8, `onReceiveVibration`, `getRedstoneStrength`) ;
//   · `.../gameevent/vibrations/VibrationSystem.Ticker` : sélection du
//     candidat, temps de trajet `floor(distance)`, réception à l'arrivée.
//
// Le moteur n'a pas de registre de block entities typé pour le capteur : son
// état de vibration vit dans `World::sculk_sensors` (position → état). Il est
// créé paresseusement au premier événement reçu et supprimé si le bloc n'est
// plus un capteur. La phase et la puissance, elles, sont portées par l'état de
// bloc Prismarine (`sculk_sensor_phase`, `power`) comme dans Vanilla.
//
// Écarts documentés :
//   · la phase/chaleur est portée par l'état de bloc (`sculk_sensor_phase`,
//     `power`) et l'état de vibration par le registre de block entities
//     (`BlockEntity::SculkSensor`) : `last_vibration_frequency`, les compteurs
//     de phase et le trajet sont persistés dans `block_entities.json` et dans
//     le NBT Java (`last_vibration_frequency`) ;
//   · les ticks de phase sont comptés par ce module (équivalent des ticks
//     planifiés 30/10 de `SculkSensorBlock`) au lieu de passer par la file
//     `TickKind::Block` ;
//   · le capteur calibré (`CalibratedSculkSensorBlock`) partage ce module :
//     `facing` filtre les vibrations par la fréquence du comparateur arrière
//     (`getBackSignal`) et le rayon d'écoute vaut 16.
use std::collections::HashMap;

use crate::world::block::{
    block_of_state, default_state, property, state_with_over, state_with,
};
use crate::world::chunk::{CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};
use crate::world::game_event::{
    redstone_strength_for_distance, GameEvent, VibrationInfo, VibrationSelector,
};
use crate::world::world::{ChunkKey, World};

/// Position de bloc (`world::block_entity::Pos` réexporté pour ce module).
pub type Pos = (i32, i32, i32);

/// `SculkSensorBlock.ACTIVE_TICKS`.
pub const ACTIVE_TICKS: i32 = 30;
/// `SculkSensorBlock.COOLDOWN_TICKS`.
pub const COOLDOWN_TICKS: i32 = 10;
/// `CalibratedSculkSensorBlock.getActiveTicks` = 10 (au lieu de 30).
pub const CALIBRATED_ACTIVE_TICKS: i32 = 10;
/// `SculkSensorBlockEntity.VibrationUser.LISTENER_RANGE`.
pub const LISTENER_RANGE: i32 = 8;

/// `CalibratedSculkSensorBlockEntity.VibrationUser.getListenerRadius` = 16.
pub const CALIBRATED_LISTENER_RANGE: i32 = 16;

/// Clés persistées (noms NBT Vanilla pour la fréquence).
pub const KEY_LAST_FREQUENCY: &str = "last_vibration_frequency";
pub const KEY_ACTIVE_TICKS: &str = "active_ticks";
pub const KEY_COOLDOWN_TICKS: &str = "cooldown_ticks";
pub const KEY_TRAVEL_TICKS: &str = "travel_ticks";

/// Clé Prismarine de la propriété de phase.
pub const PHASE_PROPERTY: &str = "sculk_sensor_phase";

/// Clé Prismarine de la propriété de puissance.
pub const POWER_PROPERTY: &str = "power";

/// Phase du capteur (`SculkSensorPhase`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SculkSensorPhase {
    Inactive,
    Active,
    Cooldown,
}

impl SculkSensorPhase {
    pub fn name(self) -> &'static str {
        match self {
            SculkSensorPhase::Inactive => "inactive",
            SculkSensorPhase::Active => "active",
            SculkSensorPhase::Cooldown => "cooldown",
        }
    }
}

/// État de vibration d'un capteur (partie `VibrationSystem.Data`).
#[derive(Debug, Clone, PartialEq)]
pub struct SculkSensorState {
    /// `last_vibration_frequency` (sortie comparateur).
    pub last_frequency: i32,
    /// Vibration en cours de trajet (`Data.currentVibration`).
    pub vibration: Option<VibrationInfo>,
    /// Sélection du prochain candidat (`Data.selectionStrategy`).
    pub selector: VibrationSelector,
    /// Ticks de trajet restants (`Data.travelTimeInTicks`).
    pub travel_ticks: i32,
    /// Compteur local de la phase active (`ACTIVE_TICKS`).
    pub active_ticks: i32,
    /// Compteur local de la phase de refroidissement (`COOLDOWN_TICKS`).
    pub cooldown_ticks: i32,
}

impl Default for SculkSensorState {
    fn default() -> Self {
        Self {
            last_frequency: 0,
            vibration: None,
            selector: VibrationSelector::new(),
            travel_ticks: 0,
            active_ticks: 0,
            cooldown_ticks: 0,
        }
    }
}

/// Son à jouer à la prochaine frame (`block.sculk_sensor.clicking[_stop]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SculkClick {
    pub pos: Pos,
    /// `true` = `clicking_stop` (fin du refroidissement), `false` = clicking.
    pub stop: bool,
}

/// Particule de vibration à créer à la prochaine frame
/// (`VibrationSignalParticle`). `arrival_ticks` = durée du trajet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VibrationParticleSpawn {
    pub from: [f32; 3],
    pub to: [f32; 3],
    pub arrival_ticks: i32,
    pub frequency: u8,
}

/// Vrai si l'id de bloc est `minecraft:sculk_sensor`.
pub fn is_sensor_block(id: u16) -> bool {
    crate::minecraft_data::block_name(id) == "sculk_sensor"
}

/// Vrai si l'id de bloc est `minecraft:calibrated_sculk_sensor`.
pub fn is_calibrated_sensor_block(id: u16) -> bool {
    crate::minecraft_data::block_name(id) == "calibrated_sculk_sensor"
}

/// Vrai pour les deux variantes de capteur (`SculkSensorBlock` et sa
/// sous-classe `CalibratedSculkSensorBlock`).
pub fn is_any_sensor_block(id: u16) -> bool {
    is_sensor_block(id) || is_calibrated_sensor_block(id)
}

/// Id Prismarine du capteur (`None` sans données).
pub fn sensor_block_id() -> Option<u16> {
    crate::minecraft_data::id_by_name("sculk_sensor")
}

/// État de bloc d'un capteur avec phase/puissance (`None` si le bloc/les
/// propriétés n'existent pas).
pub fn sensor_state(
    phase: SculkSensorPhase,
    power: u8,
    waterlogged: bool,
) -> Option<u16> {
    let block = sensor_block_id()?;
    let power = power.to_string();
    let waterlogged = if waterlogged { "true" } else { "false" };
    state_with(
        block,
        &[
            (PHASE_PROPERTY, phase.name()),
            (POWER_PROPERTY, &power),
            ("waterlogged", waterlogged),
        ],
    )
}

/// Phase de l'état de bloc (défaut `inactive`).
pub fn phase_of(state: u16) -> SculkSensorPhase {
    match property(state, PHASE_PROPERTY) {
        Some("active") => SculkSensorPhase::Active,
        Some("cooldown") => SculkSensorPhase::Cooldown,
        _ => SculkSensorPhase::Inactive,
    }
}

/// Puissance de l'état de bloc (`power`, 0..15).
pub fn power_of(state: u16) -> u8 {
    property(state, POWER_PROPERTY)
        .and_then(|value| value.parse().ok())
        .unwrap_or(0)
}

/// `SculkSensorBlock.canActivate` : uniquement en phase inactive.
pub fn can_activate(world: &World, pos: Pos) -> bool {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    is_any_sensor_block(block_of_state(state)) && phase_of(state) == SculkSensorPhase::Inactive
}

/// `SculkSensorBlock.getActiveTicks` / `CalibratedSculkSensorBlock.getActiveTicks` :
/// 10 ticks pour le capteur calibré, 30 sinon.
pub fn active_ticks_for(block: u16) -> i32 {
    if is_calibrated_sensor_block(block) {
        CALIBRATED_ACTIVE_TICKS
    } else {
        ACTIVE_TICKS
    }
}

/// Rayon d'écoute d'un capteur : 16 pour le calibré, 8 sinon.
pub fn listener_range(state_block: u16) -> i32 {
    if is_calibrated_sensor_block(state_block) {
        CALIBRATED_LISTENER_RANGE
    } else {
        LISTENER_RANGE
    }
}

/// Centre d'un bloc (source du `BlockPositionSource`).
pub fn center(pos: Pos) -> [f64; 3] {
    [pos.0 as f64 + 0.5, pos.1 as f64 + 0.5, pos.2 as f64 + 0.5]
}

/// Distance entière entre deux blocs
/// (`VibrationSystem.Listener.distanceBetweenInBlocks`).
pub fn distance_between_in_blocks(a: Pos, b: Pos) -> f32 {
    let dx = (a.0 - b.0) as f64;
    let dy = (a.1 - b.1) as f64;
    let dz = (a.2 - b.2) as f64;
    (dx * dx + dy * dy + dz * dz).sqrt() as f32
}

/// Capteurs sculk dans le rayon `radius` autour de `source` (union des chunks
/// chargés, sans doublon). Trié pour un comportement déterministe.
pub fn sensors_in_range(world: &World, source: [f64; 3], radius: f64) -> Vec<Pos> {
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
                        if is_any_sensor_block(block_of_state(state)) {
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

/// **Un pas de tick** des capteurs : décrémente les phases active/cooldown,
/// choisit le prochain candidat, fait avancer les vibrations et active les
/// capteurs à l'arrivée.
///
/// Renvoie les chunks dont la phase/puissance a changé.
pub fn tick_world(world: &mut World) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let mut positions: Vec<Pos> = world.sculk_sensors.keys().copied().collect();
    // États restaurés depuis `block_entities.json` : le registre de block
    // entities est la source persistée, la map du monde le cache de tick.
    // Fusion O(n log n) : `extend` puis `sort`/`dedup` au lieu d'un
    // `Vec::contains` linéaire par entrée du registre.
    positions.extend(crate::world::block_entity::positions_of(
        crate::world::block_entity::BlockEntityKind::SculkSensor,
    ));
    positions.sort_unstable();
    positions.dedup();
    let now = world.ticks.now();

    for pos in positions {
        let cx = pos.0.div_euclid(CHUNK_SIZE_X as i32);
        let cz = pos.2.div_euclid(CHUNK_SIZE_Z as i32);
        if world.get_chunk(cx, cz).is_none() {
            // Chunk non chargé (ou autre dimension) : l'état persisté reste
            // intact, il sera repris quand le chunk reviendra.
            continue;
        }
        let block_state = world.get_state_world(pos.0, pos.1, pos.2);
        if !is_any_sensor_block(block_of_state(block_state)) {
            world.sculk_sensors.remove(&pos); // bloc remplacé : état abandonné
            crate::world::block_entity::forget(pos);
            continue;
        }
        let (mut state, registered) = adopt_state(world, pos);
        let before = state.clone();
        let phase = phase_of(block_state);
        // État de vibration absent/rechargé : reprend les compteurs depuis la
        // phase de bloc (les ticks planifiés Vanilla ne sont pas persistés).
        if state.active_ticks == 0 && state.cooldown_ticks == 0 {
            match phase {
                SculkSensorPhase::Active => {
                    state.active_ticks = active_ticks_for(block_of_state(block_state))
                }
                SculkSensorPhase::Cooldown => state.cooldown_ticks = COOLDOWN_TICKS,
                SculkSensorPhase::Inactive => {}
            }
        }

        // Ticks planifiés de `SculkSensorBlock.tick` (30 actif, 10 cooldown).
        if state.active_ticks > 0 {
            state.active_ticks -= 1;
            if state.active_ticks == 0 {
                if let Some(next) = set_phase_power(
                    world,
                    pos,
                    block_state,
                    SculkSensorPhase::Cooldown,
                    0,
                ) {
                    state.cooldown_ticks = COOLDOWN_TICKS;
                    world.set_state_world(pos.0, pos.1, pos.2, next);
                    mark_dirty(&mut dirty, pos);
                }
            }
        } else if state.cooldown_ticks > 0 {
            state.cooldown_ticks -= 1;
            if state.cooldown_ticks == 0 {
                if let Some(next) = set_phase_power(
                    world,
                    pos,
                    block_state,
                    SculkSensorPhase::Inactive,
                    0,
                ) {
                    world.set_state_world(pos.0, pos.1, pos.2, next);
                    mark_dirty(&mut dirty, pos);
                    // `SculkSensorBlock.tick` : `SCULK_CLICKING_STOP` hors eau.
                    if property(next, "waterlogged") != Some("true") {
                        world.pending_sculk_clicks.push(SculkClick { pos, stop: true });
                    }
                }
            }
        }

        // Sélection puis trajet (`VibrationSystem.Ticker.tick`).
        if state.vibration.is_none() {
            if let Some(vibration) = state.selector.chosen_candidate(now) {
                let travel = vibration.distance.floor() as i32;
                let target = center(pos);
                world.pending_vibration_particles.push(VibrationParticleSpawn {
                    from: [
                        vibration.pos[0] as f32,
                        vibration.pos[1] as f32,
                        vibration.pos[2] as f32,
                    ],
                    to: [target[0] as f32, target[1] as f32, target[2] as f32],
                    // `calculateTravelTimeInTicks` = `floor(distance)`, sans
                    // clamp (0 pour une source dans le bloc du capteur).
                    arrival_ticks: travel,
                    frequency: vibration.game_event.frequency(),
                });
                state.vibration = Some(vibration);
                state.travel_ticks = travel;
                state.selector.start_over();
            }
        }

        if let Some(vibration) = state.vibration.clone() {
            state.travel_ticks -= 1;
            if state.travel_ticks <= 0 {
                let activatable =
                    phase == SculkSensorPhase::Inactive && can_activate(world, pos);
                if activatable && adjacent_chunks_ticking(world, pos) {
                    state.vibration = None;
                    state.travel_ticks = 0;
                    if receive_vibration(world, pos, block_state, &mut state, &vibration) {
                        mark_dirty(&mut dirty, pos);
                    }
                } else if !activatable {
                    // Le capteur n'est plus réceptif : la vibration est perdue.
                    state.vibration = None;
                    state.travel_ticks = 0;
                }
                // Sinon (`requiresAdjacentChunksToBeTicking`) la vibration
                // reste en attente et sera retentée au tick suivant.
            }
        }

        // N'écrit l'état persisté que s'il a changé (ou s'il n'était pas
        // encore enregistré) : un capteur au repos ne bump plus l'epoch du
        // registre/rendu à chaque tick.
        if !registered || state != before {
            store_state(pos, &state);
        }
        world.sculk_sensors.insert(pos, state);
    }
    dirty
}

/// Renvoie l'état adopté et `true` s'il venait du registre persisté.
fn adopt_state(world: &World, pos: Pos) -> (SculkSensorState, bool) {
    // Le registre est la source persistée ; il prime sur la map (évite qu'un
    // état d'une autre dimension ne survive au rechargement). La map sert de
    // repli pour un état non encore enregistré.
    match crate::world::block_entity::get(pos) {
        Some(crate::world::block_entity::BlockEntity::SculkSensor(state)) => (state, true),
        _ => (world.sculk_sensors.get(&pos).cloned().unwrap_or_default(), false),
    }
}

fn store_state(pos: Pos, state: &SculkSensorState) {
    crate::world::block_entity::store(
        pos,
        crate::world::block_entity::BlockEntity::SculkSensor(state.clone()),
    );
}

/// État mutable d'un capteur, initialisé depuis le block entity persisté s'il
/// n'est pas encore dans le cache du monde (premier événement après un
/// rechargement).
pub fn ensure_state(world: &mut World, pos: Pos) -> &mut SculkSensorState {
    if !world.sculk_sensors.contains_key(&pos) {
        if let Some(crate::world::block_entity::BlockEntity::SculkSensor(state)) =
            crate::world::block_entity::get(pos)
        {
            world.sculk_sensors.insert(pos, state);
        }
    }
    world.sculk_sensors.entry(pos).or_default()
}

/// `VibrationSystem.User.isValidVibration` + `canReceiveVibration` pour un
/// capteur du monde. `frequency` est la fréquence de l'événement (1..15).
pub fn can_receive_vibration(world: &mut World, pos: Pos, frequency: u8) -> bool {
    let block_state = world.get_state_world(pos.0, pos.1, pos.2);
    let block = block_of_state(block_state);
    if !is_any_sensor_block(block) || !can_activate(world, pos) {
        return false;
    }
    // `CalibratedSculkSensorBlockEntity.VibrationUser.canReceiveVibration` :
    // comparateur arrière non nul et fréquence différente → refus.
    if is_calibrated_sensor_block(block) {
        let back = calibrated_back_signal(world, pos, block_state);
        if !calibrated_frequency_matches(back, frequency) {
            return false;
        }
    }
    true
}

/// `CalibratedSculkSensorBlockEntity.VibrationUser.canReceiveVibration` :
/// signal arrière nul → toutes les fréquences, sinon seulement la fréquence
/// égale au signal du comparateur.
pub fn calibrated_frequency_matches(back_signal: u8, frequency: u8) -> bool {
    back_signal == 0 || back_signal == frequency
}

/// `CalibratedSculkSensorBlockEntity.getBackSignal` : `level.getSignal(
/// pos.relative(facing.getOpposite()), facing.getOpposite())`.
fn calibrated_back_signal(world: &mut World, pos: Pos, state: u16) -> u8 {
    use crate::redstone::Dir;
    let dir = match property(state, "facing") {
        Some("north") => Dir::North,
        Some("south") => Dir::South,
        Some("west") => Dir::West,
        Some("east") => Dir::East,
        _ => return 0,
    };
    let opposite = dir.opposite();
    let (dx, dy, dz) = opposite.offset();
    let neighbor = (pos.0 + dx, pos.1 + dy, pos.2 + dz);
    let mut redstone = crate::redstone::integration::WorldRedstone::new(world);
    crate::redstone::signal_toward(&redstone, neighbor, opposite)
}

/// `VibrationUser.requiresAdjacentChunksToBeTicking` : Vanilla teste les chunks
/// `(cx-1..cx, cz-1..cz)` (deux valeurs par axe, `for i = x-1; i < x+1`).
pub fn adjacent_chunks_ticking(world: &World, pos: Pos) -> bool {
    let cx = pos.0.div_euclid(CHUNK_SIZE_X as i32);
    let cz = pos.2.div_euclid(CHUNK_SIZE_Z as i32);
    for x in cx - 1..cx + 1 {
        for z in cz - 1..cz + 1 {
            if world.get_chunk(x, z).is_none() {
                return false;
            }
        }
    }
    true
}

/// Réception d'une vibration (`SculkSensorBlockEntity.VibrationUser.onReceiveVibration`).
fn receive_vibration(
    world: &mut World,
    pos: Pos,
    block_state: u16,
    state: &mut SculkSensorState,
    vibration: &VibrationInfo,
) -> bool {
    let distance = distance_between_in_blocks(
        (
            vibration.pos[0].floor() as i32,
            vibration.pos[1].floor() as i32,
            vibration.pos[2].floor() as i32,
        ),
        pos,
    );
    let strength = redstone_strength_for_distance(
        distance,
        listener_range(block_of_state(block_state)),
    );
    state.last_frequency = vibration.game_event.frequency() as i32;
    state.active_ticks = active_ticks_for(block_of_state(block_state));
    state.cooldown_ticks = 0;
    let Some(next) = set_phase_power(world, pos, block_state, SculkSensorPhase::Active, strength)
    else {
        return false;
    };
    world.set_state_world(pos.0, pos.1, pos.2, next);
    // `SculkSensorBlock.activate` : son `SCULK_CLICKING` hors eau.
    if property(next, "waterlogged") != Some("true") {
        world.pending_sculk_clicks.push(SculkClick { pos, stop: false });
    }
    // `activate` émet `SCULK_SENSOR_TENDRILS_CLICKING` : absent du tag
    // `vibrations` (fréquence 0), donc sans nouvel effet ici.
    true
}

/// État dérivé en conservant `waterlogged` et les autres propriétés.
fn set_phase_power(
    _world: &World,
    _pos: Pos,
    state: u16,
    phase: SculkSensorPhase,
    power: u8,
) -> Option<u16> {
    let power = power.to_string();
    state_with_over(
        state,
        &[(PHASE_PROPERTY, phase.name()), (POWER_PROPERTY, &power)],
    )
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

// ───────────────────────────── Persistance ──────────────────────────────────

impl SculkSensorState {
    /// Champs persistés (`block_entities.json`). `last_vibration_frequency`
    /// est la clé NBT Vanilla (`SculkSensorBlockEntity.saveAdditional`).
    pub fn save_data(&self, data: &mut HashMap<String, i64>) {
        data.insert(KEY_LAST_FREQUENCY.to_string(), self.last_frequency as i64);
        data.insert(KEY_ACTIVE_TICKS.to_string(), self.active_ticks as i64);
        data.insert(KEY_COOLDOWN_TICKS.to_string(), self.cooldown_ticks as i64);
        data.insert(KEY_TRAVEL_TICKS.to_string(), self.travel_ticks as i64);
    }

    pub fn load_data(data: &HashMap<String, i64>) -> Self {
        let get = |key: &str| data.get(key).copied().unwrap_or(0) as i32;
        let mut state = SculkSensorState::default();
        state.last_frequency = get(KEY_LAST_FREQUENCY).max(0).min(15);
        state.active_ticks = get(KEY_ACTIVE_TICKS).max(0).min(ACTIVE_TICKS);
        state.cooldown_ticks = get(KEY_COOLDOWN_TICKS).max(0).min(COOLDOWN_TICKS);
        state.travel_ticks = get(KEY_TRAVEL_TICKS).max(0);
        state
    }
}

impl World {
    /// Draine les sons de clic des capteurs (`block.sculk_sensor.clicking[_stop]`).
    pub fn take_sculk_clicks(&mut self) -> Vec<SculkClick> {
        std::mem::take(&mut self.pending_sculk_clicks)
    }

    /// Draine les particules de vibration à créer au rendu.
    pub fn take_vibration_particles(&mut self) -> Vec<VibrationParticleSpawn> {
        std::mem::take(&mut self.pending_vibration_particles)
    }
}

/// Installe un capteur neuf à `pos` (phase inactive, puissance 0) et son état
/// de vibration. Utilisé par les tests et par une pose explicite ; la
/// découverte à l'émission reste le chemin normal.
pub fn install(world: &mut World, pos: Pos) -> bool {
    let Some(state) = sensor_state(SculkSensorPhase::Inactive, 0, false) else {
        return false;
    };
    if !world.set_state_world_no_update(pos.0, pos.1, pos.2, state) {
        return false;
    }
    let sensor = SculkSensorState::default();
    store_state(pos, &sensor);
    world.sculk_sensors.entry(pos).or_default();
    true
}

/// Sortie analogique du capteur (`SculkSensorBlock.getAnalogOutputSignal`) :
/// la fréquence de la dernière vibration tant que la phase est active, sinon 0.
/// `None` si le bloc n'est pas un capteur sculk.
pub fn analog_output(world: &World, pos: Pos) -> Option<u8> {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if !is_any_sensor_block(block_of_state(state)) {
        return None;
    }
    if phase_of(state) != SculkSensorPhase::Active {
        return Some(0);
    }
    let frequency = state_at(world, pos)
        .map(|s| s.last_frequency)
        .or_else(|| match crate::world::block_entity::get(pos) {
            Some(crate::world::block_entity::BlockEntity::SculkSensor(s)) => {
                Some(s.last_frequency)
            }
            _ => None,
        })
        .unwrap_or(0);
    Some(frequency.clamp(0, 15) as u8)
}

/// État de vibration d'un capteur (lecture seule).
pub fn state_at(world: &World, pos: Pos) -> Option<&SculkSensorState> {
    world.sculk_sensors.get(&pos)
}

/// Retire un capteur du registre (bloc cassé/remplacé).
pub fn forget(world: &mut World, pos: Pos) -> bool {
    crate::world::block_entity::forget(pos);
    world.sculk_sensors.remove(&pos).is_some()
}

/// Table position → état (tests/diagnostics).
pub fn states(world: &World) -> &crate::world::world::PosMap<SculkSensorState> {
    &world.sculk_sensors
}

/// État d'air par défaut (utilitaire de test).
pub fn air_state() -> u16 {
    default_state(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::{BLOCK_AIR, BLOCK_STONE};
    use crate::world::game_event::{self, GameEvent, GameEventContext};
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
        world
    }

    fn set_stone(world: &mut World, x: i32, y: i32, z: i32) {
        world.set_block_world(x, y, z, BLOCK_STONE);
    }

    /// Table des phases : `sensor_state` produit un état Prismarine complet et
    /// `phase_of`/`power_of` le relisent.
    #[test]
    fn phase_and_power_round_trip() {
        data();
        for (phase, power) in [
            (SculkSensorPhase::Inactive, 0),
            (SculkSensorPhase::Active, 0),
            (SculkSensorPhase::Active, 15),
            (SculkSensorPhase::Cooldown, 7),
        ] {
            let state = sensor_state(phase, power, false).expect("état capteur");
            assert_eq!(phase_of(state), phase);
            assert_eq!(power_of(state), power);
        }
        let wet = sensor_state(SculkSensorPhase::Inactive, 0, true).unwrap();
        assert_eq!(property(wet, "waterlogged"), Some("true"));
    }

    /// Un capteur au repos ne réécrit pas son état persisté à chaque tick
    /// (version stable) ; une vibration qui modifie l'état la bumpe.
    #[test]
    fn capteur_au_repos_ne_reecrit_pas_l_etat() {
        let mut world = test_world();
        let sensor = (10, 90, 10);
        install(&mut world, sensor);
        let v0 = crate::world::block_entity::version_at(sensor);
        world.tick();
        world.tick();
        assert_eq!(
            crate::world::block_entity::version_at(sensor),
            v0,
            "capteur inactif : état persisté inchangé"
        );
        set_stone(&mut world, 12, 90, 10);
        assert_eq!(
            game_event::emit(
                &mut world,
                GameEvent::Step,
                [12.5, 90.5, 10.5],
                GameEventContext::default()
            ),
            1
        );
        world.tick();
        world.tick();
        assert!(
            crate::world::block_entity::version_at(sensor) > v0,
            "vibration reçue : état persisté réécrit"
        );
        crate::world::block_entity::forget(sensor);
        world.sculk_sensors.remove(&sensor);
    }

    /// Un pas à côté du capteur active le capteur après `floor(distance)`
    /// ticks, avec la puissance Vanilla 15→1 et la fréquence du pas (1).
    #[test]
    fn step_vibration_activates_after_travel_ticks() {
        let mut world = test_world();
        let sensor = (5, 100, 5);
        install(&mut world, sensor);
        set_stone(&mut world, 2, 100, 5);
        // Source à 3 blocs du centre du capteur : trajet de 3 ticks.
        let source = [2.5, 100.5, 5.5];
        assert_eq!(
            game_event::emit(
                &mut world,
                GameEvent::Step,
                source,
                GameEventContext::default()
            ),
            1,
            "le capteur reçoit le candidat"
        );
        assert!(world.sculk_sensors.contains_key(&sensor));
        assert_eq!(
            world.sculk_sensors[&sensor].selector.candidate().unwrap().distance,
            3.0
        );

        // Tick 1 : choix du candidat (délai d'un tick) + trajet 3 → 2.
        world.tick();
        assert_eq!(phase_of(world.get_state_world(5, 100, 5)), SculkSensorPhase::Inactive);
        // Ticks 2 et 3 : arrivée à zéro.
        world.tick();
        world.tick();
        let state = world.get_state_world(5, 100, 5);
        assert_eq!(phase_of(state), SculkSensorPhase::Active, "actif après trajet");
        assert_eq!(power_of(state), 10, "distance 3 → floor(15/8×3)=5 → 10");
        assert_eq!(state_at(&world, sensor).unwrap().last_frequency, 1);
    }

    /// Le rayon de 8 inclus : à 8 blocs du centre la puissance vaut 1 ; à 9
    /// blocs le capteur n'est pas sollicité.
    #[test]
    fn listener_radius_is_eight_blocks() {
        let mut world = test_world();
        let sensor = (30, 100, 5);
        install(&mut world, sensor);
        // 9 blocs : hors rayon.
        assert_eq!(
            game_event::emit(
                &mut world,
                GameEvent::Step,
                [21.5, 100.5, 5.5],
                GameEventContext::default()
            ),
            0
        );
        assert!(world.sculk_sensors[&sensor].selector.candidate().is_none());

        // 8 blocs : dans le rayon, puissance 1 à l'arrivée.
        assert_eq!(
            game_event::emit(
                &mut world,
                GameEvent::Step,
                [22.5, 100.5, 5.5],
                GameEventContext::default()
            ),
            1
        );
        for _ in 0..10 {
            world.tick();
        }
        let state = world.get_state_world(30, 100, 5);
        assert_eq!(phase_of(state), SculkSensorPhase::Active);
        assert_eq!(power_of(state), 1, "8 blocs → max(1, 15-15)");
    }

    /// Une paroi de laine entre la source et le capteur coupe la vibration.
    #[test]
    fn wool_between_source_and_sensor_occludes() {
        let mut world = test_world();
        let sensor = (5, 100, 5);
        install(&mut world, sensor);
        let wool = crate::minecraft_data::id_by_name("white_wool").unwrap();
        set_stone(&mut world, 1, 100, 5);
        world.set_block_world(3, 100, 5, wool);
        let source = [1.5, 100.5, 5.5]; // centre du bloc de pierre
        assert_eq!(
            game_event::emit(
                &mut world,
                GameEvent::Step,
                source,
                GameEventContext::default()
            ),
            0,
            "laine sur le trajet"
        );
        // Sans laine, le même événement passe.
        world.set_block_world(3, 100, 5, BLOCK_AIR);
        assert_eq!(
            game_event::emit(
                &mut world,
                GameEvent::Step,
                source,
                GameEventContext::default()
            ),
            1
        );
    }

    /// Un bloc `dampens_vibrations` (tapis de laine) dans le contexte annule
    /// l'événement ; un bloc ordinaire non.
    #[test]
    fn dampening_context_and_sneaking_filter() {
        let mut world = test_world();
        let sensor = (5, 100, 5);
        install(&mut world, sensor);
        let carpet = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("white_carpet").unwrap(),
        );
        let stone = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("stone").unwrap(),
        );
        let source = [4.5, 100.5, 5.5];

        assert_eq!(
            game_event::emit(
                &mut world,
                GameEvent::Step,
                source,
                GameEventContext::new(false, Some(carpet))
            ),
            0
        );
        assert_eq!(
            game_event::emit(
                &mut world,
                GameEvent::Step,
                source,
                GameEventContext::new(true, Some(stone))
            ),
            0,
            "pas accroupi : step ignoré"
        );
        assert_eq!(
            game_event::emit(
                &mut world,
                GameEvent::Step,
                source,
                GameEventContext::new(false, Some(stone))
            ),
            1
        );
        // Un événement non concerné par l'accroupissement passe.
        assert_eq!(
            game_event::emit(
                &mut world,
                GameEvent::BlockPlace,
                source,
                GameEventContext::new(true, None)
            ),
            1
        );
    }

    /// Cooldown exact : 30 ticks actif puis 10 ticks de refroidissement, avec
    /// puissance remise à 0 et son `clicking_stop` à la fin.
    #[test]
    fn active_and_cooldown_ticks_are_exact() {
        let mut world = test_world();
        let sensor = (5, 100, 5);
        install(&mut world, sensor);
        set_stone(&mut world, 4, 100, 5);
        // Distance 1 → trajet 1.
        game_event::emit(
            &mut world,
            GameEvent::BlockPlace,
            [4.5, 100.5, 5.5],
            GameEventContext::default(),
        );
        world.tick(); // choix (tick 1)
        world.tick(); // arrivée (tick 2) → actif
        assert_eq!(phase_of(world.get_state_world(5, 100, 5)), SculkSensorPhase::Active);
        assert_eq!(power_of(world.get_state_world(5, 100, 5)), 14);
        assert!(world
            .take_sculk_clicks()
            .iter()
            .any(|click| !click.stop && click.pos == sensor));

        // 28 ticks : toujours actif (le compteur vaut 29 après l'arrivée).
        for _ in 0..28 {
            world.tick();
        }
        assert_eq!(phase_of(world.get_state_world(5, 100, 5)), SculkSensorPhase::Active);
        // 29e tick après l'arrivée : passage en cooldown, puissance 0.
        world.tick();
        let state = world.get_state_world(5, 100, 5);
        assert_eq!(phase_of(state), SculkSensorPhase::Cooldown);
        assert_eq!(power_of(state), 0);

        for _ in 0..9 {
            world.tick();
        }
        assert_eq!(
            phase_of(world.get_state_world(5, 100, 5)),
            SculkSensorPhase::Cooldown
        );
        world.tick();
        assert_eq!(
            phase_of(world.get_state_world(5, 100, 5)),
            SculkSensorPhase::Inactive
        );
        assert!(world
            .take_sculk_clicks()
            .iter()
            .any(|click| click.stop && click.pos == sensor));
    }

    /// `CalibratedSculkSensorBlock.getActiveTicks` = 10 (contre 30 pour le
    /// capteur ordinaire) : la phase active du capteur calibré dure 10 ticks.
    #[test]
    fn calibrated_sensor_active_ticks_10() {
        let mut world = test_world();
        let sensor = (5, 100, 5);
        let calibrated = crate::minecraft_data::id_by_name("calibrated_sculk_sensor").unwrap();
        let state = state_with(
            calibrated,
            &[
                (PHASE_PROPERTY, "inactive"),
                (POWER_PROPERTY, "0"),
                ("waterlogged", "false"),
                ("facing", "north"),
            ],
        )
        .expect("état capteur calibré");
        world.set_state_world_no_update(5, 100, 5, state);
        world.sculk_sensors.entry(sensor).or_default();
        let mut st = SculkSensorState::default();
        let vib = crate::world::game_event::VibrationInfo {
            game_event: GameEvent::BlockPlace,
            distance: 1.0,
            pos: [4.5, 100.5, 5.5],
        };
        assert!(receive_vibration(&mut world, sensor, state, &mut st, &vib));
        assert_eq!(st.active_ticks, CALIBRATED_ACTIVE_TICKS);
        assert_eq!(st.active_ticks, 10);
        assert_eq!(phase_of(world.get_state_world(5, 100, 5)), SculkSensorPhase::Active);
        assert_eq!(active_ticks_for(calibrated), 10);
        assert_eq!(
            active_ticks_for(crate::minecraft_data::id_by_name("sculk_sensor").unwrap()),
            ACTIVE_TICKS
        );
        crate::world::block_entity::forget(sensor);
        world.sculk_sensors.remove(&sensor);
    }

    /// `SculkSensorBlock.getAnalogOutputSignal` : fréquence en phase active,
    /// 0 sinon ; `None` pour un bloc ordinaire.
    #[test]
    fn analog_output_reports_last_frequency() {
        let mut world = test_world();
        let sensor = (5, 100, 5);
        install(&mut world, sensor);
        world.sculk_sensors.get_mut(&sensor).unwrap().last_frequency = 12;
        world.set_state_world(
            5,
            100,
            5,
            sensor_state(SculkSensorPhase::Active, 4, false).unwrap(),
        );
        assert_eq!(analog_output(&world, sensor), Some(12));
        world.set_state_world(
            5,
            100,
            5,
            sensor_state(SculkSensorPhase::Inactive, 0, false).unwrap(),
        );
        assert_eq!(analog_output(&world, sensor), Some(0));
        assert_eq!(analog_output(&world, (6, 100, 5)), None);
    }

    /// Déterminisme : deux mondes identiques produisent les mêmes phases et la
    /// même puissance après les mêmes entrées.
    #[test]
    fn vibration_pipeline_is_deterministic() {
        fn run() -> (SculkSensorPhase, u8, i32) {
            let mut world = test_world();
            let sensor = (5, 100, 5);
            install(&mut world, sensor);
            set_stone(&mut world, 2, 100, 5);
            game_event::emit(
                &mut world,
                GameEvent::Step,
                [2.5, 100.5, 5.5],
                GameEventContext::default(),
            );
            for _ in 0..5 {
                world.tick();
            }
            let state = world.get_state_world(5, 100, 5);
            (
                phase_of(state),
                power_of(state),
                state_at(&world, sensor).unwrap().last_frequency,
            )
        }
        assert_eq!(run(), run());
    }

    /// Un capteur en phase active n'accepte pas de nouveau candidat.
    #[test]
    fn active_sensor_refuses_new_vibration() {
        let mut world = test_world();
        let sensor = (5, 100, 5);
        install(&mut world, sensor);
        world.set_state_world(
            5,
            100,
            5,
            sensor_state(SculkSensorPhase::Active, 9, false).unwrap(),
        );
        assert_eq!(
            game_event::emit(
                &mut world,
                GameEvent::Step,
                [4.5, 100.5, 5.5],
                GameEventContext::default()
            ),
            0
        );
    }

    /// `SculkSensorBlockEntity.saveAdditional` : `last_vibration_frequency` et
    /// les compteurs de phase survivent à `block_entities.json`.
    #[test]
    fn sensor_state_round_trips_through_saved_entry() {
        use crate::world::block_entity::{self, BlockEntity, BlockEntityKind};
        let mut state = SculkSensorState::default();
        state.last_frequency = 12;
        state.active_ticks = 23;
        state.cooldown_ticks = 4;
        state.travel_ticks = 2;
        let mut data = HashMap::new();
        state.save_data(&mut data);
        assert_eq!(data.get(KEY_LAST_FREQUENCY), Some(&12));

        let saved = crate::saves::SavedBlockEntity {
            pos: [5, 100, 5],
            kind: BlockEntityKind::SculkSensor.name().to_string(),
            slots: Vec::new(),
            data,
            metas: Vec::new(),
            extra: HashMap::new(),
        };
        let (pos, be) = block_entity::from_saved(&saved).unwrap();
        assert_eq!(pos, (5, 100, 5));
        let BlockEntity::SculkSensor(back) = be else {
            panic!("type attendu sculk_sensor");
        };
        assert_eq!(back.last_frequency, 12);
        assert_eq!(back.active_ticks, 23);
        assert_eq!(back.cooldown_ticks, 4);
        assert_eq!(back.travel_ticks, 2);
    }

    /// Un tick de capteur réécrit son état dans le block entity persisté :
    /// `last_vibration_frequency` n'est plus perdu au rechargement.
    #[test]
    fn tick_world_mirrors_state_into_block_entity_registry() {
        use crate::world::block_entity::{self, BlockEntity};
        let mut world = test_world();
        let sensor = (5, 100, 5);
        install(&mut world, sensor);
        world.set_block_world(4, 100, 5, BLOCK_STONE);
        game_event::emit(
            &mut world,
            GameEvent::BlockPlace,
            [4.5, 100.5, 5.5],
            GameEventContext::default(),
        );
        world.tick();
        world.tick();
        match block_entity::get(sensor) {
            Some(BlockEntity::SculkSensor(st)) => {
                assert_eq!(st.last_frequency, 13, "fréquence BlockPlace")
            }
            other => panic!("block entity capteur attendu, reçu {other:?}"),
        }
    }

    /// Capteur calibré : le comparateur arrière filtre les fréquences
    /// (`CalibratedSculkSensorBlockEntity.getBackSignal`).
    #[test]
    fn calibrated_sensor_filters_by_back_signal() {
        data();
        // Signal arrière nul : toutes les fréquences passent.
        assert!(calibrated_frequency_matches(0, 3));
        // Signal 7 : seule la fréquence 7 passe.
        assert!(calibrated_frequency_matches(7, 7));
        assert!(!calibrated_frequency_matches(7, 3));
        assert!(!calibrated_frequency_matches(7, 15));

        // Le capteur calibré écoute à 16 blocs, le capteur normal à 8.
        let calibrated =
            crate::minecraft_data::id_by_name("calibrated_sculk_sensor").unwrap();
        assert_eq!(listener_range(calibrated), CALIBRATED_LISTENER_RANGE);
        assert_eq!(
            listener_range(crate::minecraft_data::id_by_name("sculk_sensor").unwrap()),
            LISTENER_RANGE
        );

        // Un état calibré est reconnu comme capteur (`is_any_sensor_block`).
        let state = state_with(
            calibrated,
            &[
                ("facing", "east"),
                ("sculk_sensor_phase", "inactive"),
                ("power", "0"),
                ("waterlogged", "false"),
            ],
        )
        .unwrap();
        assert!(is_any_sensor_block(block_of_state(state)));
        assert_eq!(property(state, "facing"), Some("east"));
    }
}
