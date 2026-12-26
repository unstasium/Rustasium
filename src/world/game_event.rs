// world/game_event.rs — Événements de jeu et vibrations (Minecraft 1.20.1).
//
// Port de :
//   · `net.minecraft.world.level.gameevent.GameEvent` (liste complète) ;
//   · `.../gameevent/vibrations/VibrationSystem` (`VIBRATION_FREQUENCY_FOR_EVENT`,
//     `getRedstoneStrengthForDistance`) ;
//   · `.../vibrations/VibrationInfo` et `VibrationSelector` ;
//   · `.../gameevent/EuclideanGameEventListenerRegistry` (rayon du capteur) et
//     `VibrationSystem.Listener.isOccluded` (laine).
//
// Le moteur n'a pas de `GameEventListener` enregistré par section : les
// capteurs sculk sont découverts à l'émission en balayant le cube de rayon 8
// autour de la source (`block_entity::sculk_sensor::sensors_in_range`). Les
// candidats sont ensuite ordonnés par `VibrationSelector` puis voyagent
// pendant `floor(distance)` ticks avant d'activer le capteur.
//
// Catalyseur sculk (`SculkCatalystBlockEntity.CatalystListener`) : c'est un
// `GameEventListener` brut (`DeliveryMode.BY_DISTANCE`, rayon 8), pas un
// `VibrationSystem`. Il reçoit `ENTITY_DIE` immédiatement (sans trajet, sans
// occlusion de laine ni filtre d'accroupissement) via `emit_detailed`, avec un
// résumé d'entité source (`GameEventEntity` : `LivingEntity`, joueur, XP,
// `wasExperienceConsumed`) qui permet de porter `skipDropExperience`.
//
// Écarts documentés :
//   · pas d'identité d'entité (`UUID`) : le contexte porte un résumé
//     `GameEventEntity` (type, vivant/joueur, XP de mort), pas l'entité ;
//   · le rayon de notification d'un événement (`getNotificationRadius`) n'est
//     pas utilisé pour le dispatch : le capteur a son propre rayon de 8 et le
//     balayage couvre exactement ce rayon.
use crate::world::block::block_of_state;
use crate::world::world::World;

use super::block_entity::sculk_catalyst;
use super::block_entity::sculk_sensor::{self, Pos, CALIBRATED_LISTENER_RANGE};
use super::block_entity::sculk_shrieker;

/// Rayon de notification par défaut (`GameEvent.DEFAULT_NOTIFICATION_RADIUS`).
pub const DEFAULT_NOTIFICATION_RADIUS: i32 = 16;

/// Événements de jeu Vanilla 1.20.1 (`GameEvent`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GameEvent {
    BlockActivate,
    BlockAttach,
    BlockChange,
    BlockClose,
    BlockDeactivate,
    BlockDestroy,
    BlockDetach,
    BlockOpen,
    BlockPlace,
    ContainerClose,
    ContainerOpen,
    Drink,
    Eat,
    ElytraGlide,
    EntityDamage,
    EntityDie,
    EntityDismount,
    EntityInteract,
    EntityMount,
    EntityPlace,
    EntityRoar,
    EntityShake,
    Equip,
    Explode,
    Flap,
    FluidPickup,
    FluidPlace,
    HitGround,
    InstrumentPlay,
    ItemInteractFinish,
    ItemInteractStart,
    JukeboxPlay,
    JukeboxStopPlay,
    LightningStrike,
    NoteBlockPlay,
    PrimeFuse,
    ProjectileLand,
    ProjectileShoot,
    SculkSensorTendrilsClicking,
    Shear,
    Shriek,
    Splash,
    Step,
    Swim,
    Teleport,
    Resonate1,
    Resonate2,
    Resonate3,
    Resonate4,
    Resonate5,
    Resonate6,
    Resonate7,
    Resonate8,
    Resonate9,
    Resonate10,
    Resonate11,
    Resonate12,
    Resonate13,
    Resonate14,
    Resonate15,
}

impl GameEvent {
    /// Nom technique (`GameEvent.getName`, sans `minecraft:`).
    pub fn name(self) -> &'static str {
        use GameEvent::*;
        match self {
            BlockActivate => "block_activate",
            BlockAttach => "block_attach",
            BlockChange => "block_change",
            BlockClose => "block_close",
            BlockDeactivate => "block_deactivate",
            BlockDestroy => "block_destroy",
            BlockDetach => "block_detach",
            BlockOpen => "block_open",
            BlockPlace => "block_place",
            ContainerClose => "container_close",
            ContainerOpen => "container_open",
            Drink => "drink",
            Eat => "eat",
            ElytraGlide => "elytra_glide",
            EntityDamage => "entity_damage",
            EntityDie => "entity_die",
            EntityDismount => "entity_dismount",
            EntityInteract => "entity_interact",
            EntityMount => "entity_mount",
            EntityPlace => "entity_place",
            EntityRoar => "entity_roar",
            EntityShake => "entity_shake",
            Equip => "equip",
            Explode => "explode",
            Flap => "flap",
            FluidPickup => "fluid_pickup",
            FluidPlace => "fluid_place",
            HitGround => "hit_ground",
            InstrumentPlay => "instrument_play",
            ItemInteractFinish => "item_interact_finish",
            ItemInteractStart => "item_interact_start",
            JukeboxPlay => "jukebox_play",
            JukeboxStopPlay => "jukebox_stop_play",
            LightningStrike => "lightning_strike",
            NoteBlockPlay => "note_block_play",
            PrimeFuse => "prime_fuse",
            ProjectileLand => "projectile_land",
            ProjectileShoot => "projectile_shoot",
            SculkSensorTendrilsClicking => "sculk_sensor_tendrils_clicking",
            Shear => "shear",
            Shriek => "shriek",
            Splash => "splash",
            Step => "step",
            Swim => "swim",
            Teleport => "teleport",
            Resonate1 => "resonate_1",
            Resonate2 => "resonate_2",
            Resonate3 => "resonate_3",
            Resonate4 => "resonate_4",
            Resonate5 => "resonate_5",
            Resonate6 => "resonate_6",
            Resonate7 => "resonate_7",
            Resonate8 => "resonate_8",
            Resonate9 => "resonate_9",
            Resonate10 => "resonate_10",
            Resonate11 => "resonate_11",
            Resonate12 => "resonate_12",
            Resonate13 => "resonate_13",
            Resonate14 => "resonate_14",
            Resonate15 => "resonate_15",
        }
    }

    /// Événement depuis son nom technique (`None` si inconnu).
    pub fn from_name(name: &str) -> Option<Self> {
        use GameEvent::*;
        Some(match name {
            "block_activate" => BlockActivate,
            "block_attach" => BlockAttach,
            "block_change" => BlockChange,
            "block_close" => BlockClose,
            "block_deactivate" => BlockDeactivate,
            "block_destroy" => BlockDestroy,
            "block_detach" => BlockDetach,
            "block_open" => BlockOpen,
            "block_place" => BlockPlace,
            "container_close" => ContainerClose,
            "container_open" => ContainerOpen,
            "drink" => Drink,
            "eat" => Eat,
            "elytra_glide" => ElytraGlide,
            "entity_damage" => EntityDamage,
            "entity_die" => EntityDie,
            "entity_dismount" => EntityDismount,
            "entity_interact" => EntityInteract,
            "entity_mount" => EntityMount,
            "entity_place" => EntityPlace,
            "entity_roar" => EntityRoar,
            "entity_shake" => EntityShake,
            "equip" => Equip,
            "explode" => Explode,
            "flap" => Flap,
            "fluid_pickup" => FluidPickup,
            "fluid_place" => FluidPlace,
            "hit_ground" => HitGround,
            "instrument_play" => InstrumentPlay,
            "item_interact_finish" => ItemInteractFinish,
            "item_interact_start" => ItemInteractStart,
            "jukebox_play" => JukeboxPlay,
            "jukebox_stop_play" => JukeboxStopPlay,
            "lightning_strike" => LightningStrike,
            "note_block_play" => NoteBlockPlay,
            "prime_fuse" => PrimeFuse,
            "projectile_land" => ProjectileLand,
            "projectile_shoot" => ProjectileShoot,
            "sculk_sensor_tendrils_clicking" => SculkSensorTendrilsClicking,
            "shear" => Shear,
            "shriek" => Shriek,
            "splash" => Splash,
            "step" => Step,
            "swim" => Swim,
            "teleport" => Teleport,
            "resonate_1" => Resonate1,
            "resonate_2" => Resonate2,
            "resonate_3" => Resonate3,
            "resonate_4" => Resonate4,
            "resonate_5" => Resonate5,
            "resonate_6" => Resonate6,
            "resonate_7" => Resonate7,
            "resonate_8" => Resonate8,
            "resonate_9" => Resonate9,
            "resonate_10" => Resonate10,
            "resonate_11" => Resonate11,
            "resonate_12" => Resonate12,
            "resonate_13" => Resonate13,
            "resonate_14" => Resonate14,
            "resonate_15" => Resonate15,
            _ => return None,
        })
    }

    /// Rayon de notification (`GameEvent.getNotificationRadius`) : 16 par
    /// défaut, 10 pour le jukebox, 32 pour `SHRIEK`.
    pub fn notification_radius(self) -> i32 {
        match self {
            GameEvent::JukeboxPlay | GameEvent::JukeboxStopPlay => 10,
            GameEvent::Shriek => 32,
            _ => DEFAULT_NOTIFICATION_RADIUS,
        }
    }

    /// Fréquence de vibration (`VibrationSystem.VIBRATION_FREQUENCY_FOR_EVENT`).
    ///
    /// `0` = événement absent du tag `minecraft:vibrations`.
    pub fn frequency(self) -> u8 {
        use GameEvent::*;
        match self {
            Step | Swim | Flap => 1,
            ProjectileLand | HitGround | Splash => 2,
            ItemInteractFinish | ProjectileShoot | InstrumentPlay => 3,
            EntityRoar | EntityShake | ElytraGlide => 4,
            EntityDismount | Equip => 5,
            EntityInteract | Shear | EntityMount => 6,
            EntityDamage => 7,
            Drink | Eat => 8,
            ContainerClose | BlockClose | BlockDeactivate | BlockDetach => 9,
            ContainerOpen | BlockOpen | BlockActivate | BlockAttach | PrimeFuse
            | NoteBlockPlay => 10,
            BlockChange => 11,
            BlockDestroy | FluidPickup => 12,
            BlockPlace | FluidPlace => 13,
            EntityPlace | LightningStrike | Teleport => 14,
            EntityDie | Explode => 15,
            Resonate1 => 1,
            Resonate2 => 2,
            Resonate3 => 3,
            Resonate4 => 4,
            Resonate5 => 5,
            Resonate6 => 6,
            Resonate7 => 7,
            Resonate8 => 8,
            Resonate9 => 9,
            Resonate10 => 10,
            Resonate11 => 11,
            Resonate12 => 12,
            Resonate13 => 13,
            Resonate14 => 14,
            Resonate15 => 15,
            // `sculk_sensor_tendrils_clicking` et `shriek` ne sont pas dans
            // le tag `vibrations`.
            SculkSensorTendrilsClicking | Shriek | ItemInteractStart | JukeboxPlay
            | JukeboxStopPlay => 0,
        }
    }

    /// Événement qui nous intéresse pour les vibrations (tag `vibrations`).
    pub fn is_vibration(self) -> bool {
        self.frequency() != 0
    }

    /// `GameEventTags.IGNORE_VIBRATIONS_SNEAKING` (1.20.1) : ces événements
    /// sont ignorés quand l'entité source est accroupie.
    pub fn ignores_sneaking(self) -> bool {
        matches!(
            self,
            GameEvent::HitGround
                | GameEvent::ProjectileShoot
                | GameEvent::Step
                | GameEvent::Swim
                | GameEvent::ItemInteractStart
                | GameEvent::ItemInteractFinish
        )
    }

    /// Événement de résonance d'une fréquence 1..15
    /// (`VibrationSystem.getResonanceEventByFrequency`).
    pub fn resonance(frequency: u8) -> Option<Self> {
        use GameEvent::*;
        Some(match frequency {
            1 => Resonate1,
            2 => Resonate2,
            3 => Resonate3,
            4 => Resonate4,
            5 => Resonate5,
            6 => Resonate6,
            7 => Resonate7,
            8 => Resonate8,
            9 => Resonate9,
            10 => Resonate10,
            11 => Resonate11,
            12 => Resonate12,
            13 => Resonate13,
            14 => Resonate14,
            15 => Resonate15,
            _ => return None,
        })
    }
}

/// Entité source d'un événement de jeu (`GameEvent.Context.sourceEntity`).
///
/// Le moteur ne transporte pas d'objet `Entity` dans le contexte : ce résumé
/// couvre ce dont les auditeurs ont besoin (`LivingEntity` mourante pour le
/// catalyseur sculk : XP, consommation, type d'entité).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GameEventEntity {
    /// Type de l'entité (`MobKind::path()` ou `"player"`), diagnostic.
    pub kind: Option<&'static str>,
    /// `sourceEntity instanceof LivingEntity`.
    pub is_living: bool,
    /// `sourceEntity instanceof Player`.
    pub is_player: bool,
    /// `LivingEntity.shouldDropExperience()` (`!isBaby()`).
    pub should_drop_experience: bool,
    /// `LivingEntity.getExperienceReward()` (XP qui deviendrait des orbes).
    pub experience_reward: i32,
    /// `LivingEntity.wasExperienceConsumed()` (`skipDropExperience`).
    pub was_experience_consumed: bool,
}

impl GameEventEntity {
    /// Entité vivante (mob ou joueur) avec son XP de mort.
    pub fn living(
        kind: Option<&'static str>,
        is_player: bool,
        should_drop_experience: bool,
        experience_reward: i32,
    ) -> Self {
        Self {
            kind,
            is_living: true,
            is_player,
            should_drop_experience,
            experience_reward,
            was_experience_consumed: false,
        }
    }
}

/// Contexte d'un événement (`GameEvent.Context`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GameEventContext {
    /// Entité source accroupie (`Entity.isSteppingCarefully`).
    pub sneaking: bool,
    /// État affecté (`Context.affectedState`), par exemple le bloc marché ou
    /// posé : un bloc du tag `dampens_vibrations` annule l'événement.
    pub affected_state: Option<u16>,
    /// Entité source (`Context.sourceEntity`), absente si le contexte n'en
    /// porte pas (bloc, projectile sans propriétaire…).
    pub source_entity: Option<GameEventEntity>,
}

impl GameEventContext {
    pub fn new(sneaking: bool, affected_state: Option<u16>) -> Self {
        Self {
            sneaking,
            affected_state,
            source_entity: None,
        }
    }

    /// Contexte avec une entité source (`GameEvent.Context.of(entity, state)`).
    pub fn with_entity(mut self, entity: GameEventEntity) -> Self {
        self.source_entity = Some(entity);
        self
    }
}

/// Une vibration candidate (`VibrationInfo`).
#[derive(Debug, Clone, PartialEq)]
pub struct VibrationInfo {
    pub game_event: GameEvent,
    /// Distance source → centre du capteur (blocs, flottante).
    pub distance: f32,
    /// Position source (centre du bloc ou entité).
    pub pos: [f64; 3],
}

/// Sélection du meilleur candidat (`VibrationSelector`).
///
/// À tick égal, la vibration la plus proche gagne ; à distance égale, la
/// fréquence la plus élevée. Un candidat d'un tick antérieur n'est jamais
/// remplacé par un candidat d'un tick plus récent.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VibrationSelector {
    candidate: Option<(VibrationInfo, u64)>,
}

impl VibrationSelector {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn candidate(&self) -> Option<&VibrationInfo> {
        self.candidate.as_ref().map(|(v, _)| v)
    }

    pub fn add_candidate(&mut self, vibration: VibrationInfo, tick: u64) {
        if self.should_replace(&vibration, tick) {
            self.candidate = Some((vibration, tick));
        }
    }

    fn should_replace(&self, vibration: &VibrationInfo, tick: u64) -> bool {
        let Some((current, current_tick)) = &self.candidate else {
            return true;
        };
        if *current_tick != tick {
            return false;
        }
        if vibration.distance < current.distance {
            return true;
        }
        if vibration.distance > current.distance {
            return false;
        }
        vibration.game_event.frequency() > current.game_event.frequency()
    }

    /// Candidat choisi si son tick est **strictement antérieur** au tick
    /// courant (Vanilla : un tick de délai).
    pub fn chosen_candidate(&self, tick: u64) -> Option<VibrationInfo> {
        match &self.candidate {
            Some((vibration, candidate_tick)) if *candidate_tick < tick => {
                Some(vibration.clone())
            }
            _ => None,
        }
    }

    pub fn start_over(&mut self) {
        self.candidate = None;
    }
}

/// Force de redstone pour une distance (`VibrationSystem.getRedstoneStrengthForDistance`).
///
/// `max(1, 15 - floor(15 / radius * distance))`.
pub fn redstone_strength_for_distance(distance: f32, radius: i32) -> u8 {
    if radius <= 0 {
        return 0;
    }
    let d0 = 15.0 / radius as f64;
    (15 - (d0 * distance as f64).floor() as i32).max(1) as u8
}

/// Vrai si le bloc est dans `minecraft:occludes_vibration_signals` (1.20.1 :
/// uniquement `#minecraft:wool`).
pub fn occludes_vibrations(block: u16) -> bool {
    let name = crate::minecraft_data::block_name(block);
    name.ends_with("_wool") || name == "wool"
}

/// Vrai si le bloc est dans `minecraft:dampens_vibrations` (1.20.1 :
/// `#minecraft:wool` + `#minecraft:wool_carpets`).
pub fn dampens_vibrations(block: u16) -> bool {
    occludes_vibrations(block)
        || {
            let name = crate::minecraft_data::block_name(block);
            name.ends_with("_carpet")
        }
}

/// Résultat détaillé d'une émission d'événement de jeu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EmitOutcome {
    /// Nombre d'auditeurs ayant accepté l'événement (capteurs, hurleurs et
    /// catalyseurs confondus).
    pub accepted: usize,
    /// Vrai si un catalyseur sculk a consommé l'expérience de l'entité
    /// mourante (`LivingEntity.skipDropExperience`) : l'appelant ne doit pas
    /// créer d'orbes d'XP pour cette mort.
    pub experience_consumed: bool,
    /// Position du catalyseur qui a reçu `ENTITY_DIE` et fleuri
    /// (`CatalystListener.bloom`) : déclenche l'advancement « It Spreads »
    /// (`CriteriaTriggers.KILL_MOB_NEAR_SCULK_CATALYST`) côté app.
    pub catalyst_bloom: Option<(i32, i32, i32)>,
}

/// Émet un événement de jeu : chaque capteur sculk dans son rayon de 8 reçoit
/// un candidat (si sa phase est inactive et que la ligne de vue n'est pas
/// coupée par de la laine).
///
/// Renvoie le nombre de capteurs ayant accepté le candidat.
pub fn emit(
    world: &mut World,
    event: GameEvent,
    source: [f64; 3],
    context: GameEventContext,
) -> usize {
    emit_detailed(world, event, source, context).accepted
}

/// Émission complète : comme [`emit`], mais renvoie aussi la consommation de
/// l'XP par un catalyseur sculk (`ENTITY_DIE`).
///
/// Les catalyseurs sont des `GameEventListener` bruts (`BY_DISTANCE`) : ils
/// reçoivent `ENTITY_DIE` dans un rayon euclidien de 8 autour de leur centre,
/// triés par distance, sans occlusion ni filtre d'accroupissement/laine
/// (`GameEventDispatcher` ne consulte pas `VibrationSystem.User`). Le premier
/// catalyseur consomme l'XP et fait bloomer son bloc ; les suivants voient
/// `wasExperienceConsumed() == true` et ne font rien.
pub fn emit_detailed(
    world: &mut World,
    event: GameEvent,
    source: [f64; 3],
    context: GameEventContext,
) -> EmitOutcome {
    let mut outcome = EmitOutcome::default();
    if event == GameEvent::EntityDie {
        let mut entity = context.source_entity;
        let mut consumed = entity
            .map(|e| e.was_experience_consumed)
            .unwrap_or(false);
        let mut catalysts: Vec<(f64, (i32, i32, i32))> = sculk_catalyst::catalysts_in_range(
            world,
            source,
            sculk_catalyst::LISTENER_RANGE as f64,
        )
        .into_iter()
        .filter_map(|pos| {
            let center = sculk_catalyst::center(pos);
            let dx = source[0] - center[0];
            let dy = source[1] - center[1];
            let dz = source[2] - center[2];
            let dist_sq = dx * dx + dy * dy + dz * dz;
            let radius = sculk_catalyst::LISTENER_RANGE as f64;
            (dist_sq <= radius * radius).then_some((dist_sq, pos))
        })
        .collect();
        catalysts.sort_by(|a, b| {
            a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1))
        });
        for (_, pos) in catalysts {
            if let Some(e) = entity.as_mut() {
                let already_consumed = consumed;
                e.was_experience_consumed = consumed;
                if sculk_catalyst::handle_game_event(world, pos, event, source, e) {
                    outcome.accepted += 1;
                    if !already_consumed && outcome.catalyst_bloom.is_none() {
                        outcome.catalyst_bloom = Some(pos);
                    }
                    if e.was_experience_consumed {
                        consumed = true;
                    }
                }
            }
        }
        outcome.experience_consumed = consumed
            && entity.is_some_and(|e| e.is_living)
            && context
                .source_entity
                .is_some_and(|e| !e.was_experience_consumed);
    }

    if !event.is_vibration() {
        return outcome;
    }
    if context.sneaking && event.ignores_sneaking() {
        return outcome;
    }
    if let Some(state) = context.affected_state {
        if dampens_vibrations(block_of_state(state)) {
            return outcome;
        }
    }

    // Auditeurs mobiles (Warden) : le journal garde l'événement même si aucun
    // capteur sculk n'est à portée. Borné pour ne pas croître sans fin.
    const VIBRATION_LOG_CAP: usize = 512;
    let seq = world.next_vibration_seq;
    world.next_vibration_seq = seq.wrapping_add(1);
    world.vibration_log.push((seq, event, source));
    if world.vibration_log.len() > VIBRATION_LOG_CAP {
        let excess = world.vibration_log.len() - VIBRATION_LOG_CAP;
        world.vibration_log.drain(0..excess);
    }

    let source_pos = (
        source[0].floor() as i32,
        source[1].floor() as i32,
        source[2].floor() as i32,
    );
    let mut sensors = sculk_sensor::sensors_in_range(world, source, CALIBRATED_LISTENER_RANGE as f64);
    sensors.sort_unstable();
    let mut accepted = 0;
    let tick = world.ticks.now();
    let frequency = event.frequency();
    for sensor_pos in sensors {
        let block_state = world.get_state_world(sensor_pos.0, sensor_pos.1, sensor_pos.2);
        let range = sculk_sensor::listener_range(block_of_state(block_state));
        if !sculk_sensor::can_receive_vibration(world, sensor_pos, frequency) {
            continue;
        }
        // `VibrationUser.canReceiveVibration` : le capteur ignore sa propre
        // pose/destruction.
        if sensor_pos == source_pos
            && matches!(event, GameEvent::BlockDestroy | GameEvent::BlockPlace)
        {
            continue;
        }
        let target = sculk_sensor::center(sensor_pos);
        let dx = source[0] - target[0];
        let dy = source[1] - target[1];
        let dz = source[2] - target[2];
        let distance = ((dx * dx + dy * dy + dz * dz).sqrt()) as f32;
        if distance > range as f32 {
            continue;
        }
        if is_occluded(world, source, target) {
            continue;
        }
        let vibration = VibrationInfo {
            game_event: event,
            distance,
            pos: source,
        };
        let st = sculk_sensor::ensure_state(world, sensor_pos);
        st.selector.add_candidate(vibration, tick);
        let snapshot = st.clone();
        crate::world::block_entity::store(
            sensor_pos,
            crate::world::block_entity::BlockEntity::SculkSensor(snapshot),
        );
        accepted += 1;
    }

    // Hurleurs sculk (`SculkShriekerBlockEntity.VibrationUser`, rayon 8).
    let mut shriekers = sculk_shrieker::shriekers_in_range(
        world,
        source,
        sculk_shrieker::LISTENER_RANGE as f64,
    );
    shriekers.sort_unstable();
    for shrieker_pos in shriekers {
        if !sculk_shrieker::can_receive_vibration(world, shrieker_pos) {
            continue;
        }
        if shrieker_pos == source_pos
            && matches!(event, GameEvent::BlockDestroy | GameEvent::BlockPlace)
        {
            continue;
        }
        let target = sculk_shrieker::center_block(shrieker_pos);
        let dx = source[0] - target[0];
        let dy = source[1] - target[1];
        let dz = source[2] - target[2];
        let distance = ((dx * dx + dy * dy + dz * dz).sqrt()) as f32;
        if distance > sculk_shrieker::LISTENER_RANGE as f32 {
            continue;
        }
        if is_occluded(world, source, target) {
            continue;
        }
        let vibration = VibrationInfo {
            game_event: event,
            distance,
            pos: source,
        };
        let st = sculk_shrieker::ensure_state(world, shrieker_pos);
        st.selector.add_candidate(vibration, tick);
        // L'état est aussi le block entity persisté : écrit immédiatement pour
        // qu'une sauvegarde entre deux ticks conserve le candidat.
        let snapshot = st.clone();
        crate::world::block_entity::store(
            shrieker_pos,
            crate::world::block_entity::BlockEntity::SculkShrieker(snapshot),
        );
        accepted += 1;
    }
    outcome.accepted += accepted;
    outcome
}

/// `VibrationSystem.Listener.isOccluded` : les six rayons partant du centre du
/// bloc source doivent tous rencontrer de la laine avant le capteur.
pub fn is_occluded(world: &World, source: [f64; 3], target: [f64; 3]) -> bool {
    let source = [
        source[0].floor() + 0.5,
        source[1].floor() + 0.5,
        source[2].floor() + 0.5,
    ];
    let target = [
        target[0].floor() + 0.5,
        target[1].floor() + 0.5,
        target[2].floor() + 0.5,
    ];
    const DIRECTIONS: [[f64; 3]; 6] = [
        [1.0, 0.0, 0.0],
        [-1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, -1.0, 0.0],
        [0.0, 0.0, 1.0],
        [0.0, 0.0, -1.0],
    ];
    for direction in DIRECTIONS {
        let start = [
            source[0] + direction[0] * 1.0e-5,
            source[1] + direction[1] * 1.0e-5,
            source[2] + direction[2] * 1.0e-5,
        ];
        if !line_hits_wool(world, start, target) {
            return false;
        }
    }
    true
}

/// Échantillonne le segment `from → to` (pas de 1/16 de bloc) et renvoie vrai
/// dès qu'un bloc occultant est rencontré.
fn line_hits_wool(world: &World, from: [f64; 3], to: [f64; 3]) -> bool {
    let dx = to[0] - from[0];
    let dy = to[1] - from[1];
    let dz = to[2] - from[2];
    let distance = (dx * dx + dy * dy + dz * dz).sqrt();
    let steps = ((distance * 16.0).ceil() as usize).max(1);
    for i in 0..=steps {
        let t = i as f64 / steps as f64;
        let x = (from[0] + dx * t).floor() as i32;
        let y = (from[1] + dy * t).floor() as i32;
        let z = (from[2] + dz * t).floor() as i32;
        if occludes_vibrations(world.get_block_world(x, y, z)) {
            return true;
        }
    }
    false
}

/// Position du centre d'un bloc.
pub fn block_center(pos: Pos) -> [f64; 3] {
    [pos.0 as f64 + 0.5, pos.1 as f64 + 0.5, pos.2 as f64 + 0.5]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() {
        assert!(crate::minecraft_data::init(), "données requises");
    }

    #[test]
    fn frequency_table_matches_vanilla() {
        use GameEvent::*;
        let cases: &[(GameEvent, u8)] = &[
            (Step, 1),
            (Swim, 1),
            (Flap, 1),
            (ProjectileLand, 2),
            (HitGround, 2),
            (Splash, 2),
            (ItemInteractFinish, 3),
            (ProjectileShoot, 3),
            (InstrumentPlay, 3),
            (EntityRoar, 4),
            (EntityShake, 4),
            (ElytraGlide, 4),
            (EntityDismount, 5),
            (Equip, 5),
            (EntityInteract, 6),
            (Shear, 6),
            (EntityMount, 6),
            (EntityDamage, 7),
            (Drink, 8),
            (Eat, 8),
            (ContainerClose, 9),
            (BlockClose, 9),
            (BlockDeactivate, 9),
            (BlockDetach, 9),
            (ContainerOpen, 10),
            (BlockOpen, 10),
            (BlockActivate, 10),
            (BlockAttach, 10),
            (PrimeFuse, 10),
            (NoteBlockPlay, 10),
            (BlockChange, 11),
            (BlockDestroy, 12),
            (FluidPickup, 12),
            (BlockPlace, 13),
            (FluidPlace, 13),
            (EntityPlace, 14),
            (LightningStrike, 14),
            (Teleport, 14),
            (EntityDie, 15),
            (Explode, 15),
        ];
        for (event, frequency) in cases {
            assert_eq!(event.frequency(), *frequency, "{}", event.name());
        }
        // Les 15 résonances retombent exactement sur leur fréquence.
        for frequency in 1u8..=15 {
            let event = GameEvent::resonance(frequency).expect("résonance");
            assert_eq!(event.frequency(), frequency);
        }
        // Hors tag vibrations.
        for event in [
            SculkSensorTendrilsClicking,
            Shriek,
            ItemInteractStart,
            JukeboxPlay,
            JukeboxStopPlay,
        ] {
            assert_eq!(event.frequency(), 0, "{}", event.name());
        }
        // Noms et rayons de notification.
        assert_eq!(Shriek.notification_radius(), 32);
        assert_eq!(JukeboxPlay.notification_radius(), 10);
        assert_eq!(GameEvent::from_name("block_place"), Some(BlockPlace));
        assert_eq!(GameEvent::from_name("inconnu"), None);
    }

    #[test]
    fn redstone_strength_decreases_with_distance() {
        // floor(15/8 * d), max(1, ...) pour d = 0..8.
        let expected = [15, 14, 12, 10, 8, 6, 4, 2, 1];
        for (distance, strength) in expected.iter().enumerate() {
            assert_eq!(
                redstone_strength_for_distance(distance as f32, 8),
                *strength,
                "distance {distance}"
            );
        }
        assert_eq!(redstone_strength_for_distance(8.0, 0), 0);
    }

    #[test]
    fn selector_prefers_nearest_then_frequency_same_tick() {
        let mut selector = VibrationSelector::new();
        let near = VibrationInfo {
            game_event: GameEvent::Step,
            distance: 2.0,
            pos: [0.0, 0.0, 0.0],
        };
        let far = VibrationInfo {
            game_event: GameEvent::EntityDie,
            distance: 6.0,
            pos: [0.0, 0.0, 0.0],
        };
        selector.add_candidate(far.clone(), 10);
        selector.add_candidate(near.clone(), 10);
        assert_eq!(selector.candidate(), Some(&near), "le plus proche gagne");

        // Même distance : la fréquence la plus haute gagne.
        let same_distance_low = VibrationInfo {
            distance: 2.0,
            game_event: GameEvent::Step,
            ..near.clone()
        };
        let same_distance_high = VibrationInfo {
            distance: 2.0,
            game_event: GameEvent::EntityDie,
            ..near.clone()
        };
        let mut selector = VibrationSelector::new();
        selector.add_candidate(same_distance_low, 10);
        selector.add_candidate(same_distance_high.clone(), 10);
        assert_eq!(selector.candidate(), Some(&same_distance_high));

        // Un candidat d'un tick plus récent ne remplace jamais le premier.
        let mut selector = VibrationSelector::new();
        selector.add_candidate(far, 10);
        selector.add_candidate(near, 11);
        assert_eq!(selector.candidate().unwrap().distance, 6.0);

        // Choisi seulement après le tick du candidat (délai d'un tick).
        assert!(selector.chosen_candidate(10).is_none());
        assert!(selector.chosen_candidate(11).is_some());
        selector.start_over();
        assert!(selector.chosen_candidate(12).is_none());
    }

    /// Journal des auditeurs mobiles : toute vibration non filtrée est
    /// enregistrée avec une séquence monotone, même sans capteur sculk.
    #[test]
    fn vibration_log_pour_les_auditeurs_mobiles() {
        let mut world = World::new();
        let accepted = emit(
            &mut world,
            GameEvent::Step,
            [1.5, 64.0, 2.5],
            GameEventContext::new(false, None),
        );
        assert_eq!(accepted, 0, "aucun capteur dans un monde vide");
        assert_eq!(world.vibration_log.len(), 1);
        assert_eq!(world.vibration_log[0].0, 0);
        assert_eq!(world.vibration_log[0].1, GameEvent::Step);
        assert_eq!(world.next_vibration_seq, 1);

        // Accroupi : `STEP` est ignoré (tag IGNORE_VIBRATIONS_SNEAKING).
        emit(
            &mut world,
            GameEvent::Step,
            [1.5, 64.0, 2.5],
            GameEventContext::new(true, None),
        );
        assert_eq!(world.vibration_log.len(), 1);
        // Un événement non-vibration ne rentre pas non plus.
        emit(
            &mut world,
            GameEvent::Shriek,
            [1.5, 64.0, 2.5],
            GameEventContext::new(false, None),
        );
        assert_eq!(world.vibration_log.len(), 1);
        // Source temporaire de laine : vibration étouffée.
        data();
        let wool = crate::minecraft_data::id_by_name("white_wool").unwrap();
        let wool_state = crate::world::block::default_state(wool);
        emit(
            &mut world,
            GameEvent::BlockPlace,
            [1.5, 64.0, 2.5],
            GameEventContext::new(false, Some(wool_state)),
        );
        assert_eq!(world.vibration_log.len(), 1);
    }

    #[test]
    fn wool_occludes_and_carpet_dampens() {
        data();
        let wool = crate::minecraft_data::id_by_name("white_wool").unwrap();
        let carpet = crate::minecraft_data::id_by_name("white_carpet").unwrap();
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        assert!(occludes_vibrations(wool));
        assert!(!occludes_vibrations(carpet), "la laine seule occulte");
        assert!(dampens_vibrations(carpet));
        assert!(!occludes_vibrations(stone));
        assert!(!dampens_vibrations(stone));
    }
}
