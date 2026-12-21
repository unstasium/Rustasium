// entity/sleep.rs — Lit et sommeil (`BedBlock` / `Player.startSleepInBed`, 1.20.1).
//
// Modèle pur, sans `App`, HUD ni rendu. Il porte les **conditions Vanilla** et
// l'état de sommeil ; l'app fournit `is_day`, `is_thundering`, la liste des
// mobs et applique l'effet (saut de nuit, réapparition au spawn).
//
// Portage de `ServerPlayer.startSleepInBed` / `Player.startSleepInBed`
// (1.20.1) :
//   - dimension naturelle (`dimensionType().natural()` ; le moteur n'a que
//     l'Overworld) ;
//   - `bedInRange` : `|Δx|,|Δz| ≤ 3` et `|Δy| ≤ 2` depuis la tête **ou** le
//     pied du lit ;
//   - `bedBlocked` : `freeAt(head.above())` et
//     `freeAt(head.above().relative(facing.getOpposite()))` ;
//   - `setRespawnPosition` est appliqué **avant** les contrôles de nuit et de
//     monstres ;
//   - il doit faire nuit **ou** orage : `level.isDay() && !isThundering()` →
//     `NOT_POSSIBLE_NOW` ;
//   - aucun monstre (`Monster`) dans la boîte centrée sur le lit
//     (`±8, ±5, ±8`) → `NOT_SAFE` ; le créatif ignore ce contrôle ;
//   - on ne peut pas se coucher en dormant déjà (`OTHER_PROBLEM`).
//
// `sleep_tick` reproduit `Player.tick` : `sleepCounter` monte jusqu'à 100
// ticks, puis le saut de nuit est possible ; au réveil non immédiat le
// compteur passe à 100 et redescend à 0 à 110 ticks (fondu `Gui.render`).
// **Vanilla ne soigne pas** en dormant : la régénération naturelle de
// `FoodData.tick` continue, elle reste gérée par `entity::hunger`/`health` —
// ce module ne touche pas aux PV.
//
// Le point de réapparition (`spawn`) est mémorisé à part : il survit au
// réveil (Vanilla `setRespawnPosition`), seul `sleeping`/`sleep_timer`/`bed`
// sont remis à zéro par [`SleepState::wake`].

use std::fmt;

use cgmath::Point3;

use crate::entity::mob::Mob;
use crate::physics::Aabb;
use crate::world::chunk::Face;
use crate::world::gen::dimension::Dimension;
use crate::world::world::World;

/// Durée de sommeil avant que la nuit puisse être sautée (100 ticks,
/// `ServerPlayer.sleepCounter > 100`).
pub const SLEEP_SKIP_TICKS: i32 = 100;
/// `Player.tick` : après le réveil, le compteur monte de 100 à 110 puis
/// retombe à 0 (fondu de sortie de `Gui.render`, 10 ticks).
pub const SLEEP_COUNTER_RESET: i32 = 110;
/// `ServerPlayer.bedInRange` : |Δx| et |Δz| maximaux (3,0).
pub const BED_RANGE_XZ: f32 = 3.0;
/// `ServerPlayer.bedInRange` : |Δy| maximal (2,0).
pub const BED_RANGE_Y: f32 = 2.0;
/// Demi-largeur de la boîte anti-monstres (`AABB` centrée ±8,0).
pub const MONSTER_CHECK_HALF_WIDTH: f32 = 8.0;
/// Demi-hauteur de la boîte anti-monstres (`AABB` centrée ±5,0).
pub const MONSTER_CHECK_HALF_HEIGHT: f32 = 5.0;

/// Position de bloc entière. Type local au module pour ne pas dépendre d'un
/// `BlockPos` qui n'existe pas encore dans le moteur (les coordonnées de bloc
/// y sont des `(i32, i32, i32)`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct BlockPos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl BlockPos {
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        Self { x, y, z }
    }

    /// `BlockPos.containing` : plancher d'une position flottante.
    pub fn from_point(p: Point3<f32>) -> Self {
        Self {
            x: p.x.floor() as i32,
            y: p.y.floor() as i32,
            z: p.z.floor() as i32,
        }
    }

    pub fn center(self) -> Point3<f32> {
        Point3::new(
            self.x as f32 + 0.5,
            self.y as f32 + 0.5,
            self.z as f32 + 0.5,
        )
    }
}

/// Refus de sommeil (`Player.BedSleepingProblem`, 1.20.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SleepError {
    /// Lit dans une dimension non naturelle (Nether/End) : le lit explose
    /// (`BedSleepingProblem.NOT_POSSIBLE_HERE`, sans message).
    WrongDimension,
    /// Le bloc ciblé n'est pas un lit (`NOT_POSSIBLE_HERE`).
    NotBed,
    /// Joueur hors de la portée du lit (`TOO_FAR_AWAY`).
    TooFar,
    /// Lit obstrué au-dessus (`OBSTRUCTED`).
    Obstructed,
    /// Jour sans orage (`NOT_POSSIBLE_NOW`).
    NotPossibleNow,
    /// Monstre à proximité (`NOT_SAFE`).
    MonstersNearby,
    /// Le joueur est déjà en train de dormir (`OTHER_PROBLEM`).
    AlreadySleeping,
    /// Joueur mort/absent (`OTHER_PROBLEM`).
    OtherProblem,
}

impl SleepError {
    /// `BedSleepingProblem.message` : `None` pour `NOT_POSSIBLE_HERE` et
    /// `OTHER_PROBLEM`, texte traduit sinon (`en_us.json`).
    pub fn message(self) -> Option<&'static str> {
        match self {
            Self::WrongDimension | Self::NotBed | Self::OtherProblem => None,
            Self::TooFar => Some("You may not rest now; the bed is too far away"),
            Self::Obstructed => Some("This bed is obstructed"),
            Self::NotPossibleNow => {
                Some("You can sleep only at night or during thunderstorms")
            }
            Self::MonstersNearby => Some("You may not rest now; there are monsters nearby"),
            Self::AlreadySleeping => None,
        }
    }
}

impl fmt::Display for SleepError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message().unwrap_or("you cannot sleep now"))
    }
}

impl std::error::Error for SleepError {}

/// Résultat d'un tick de sommeil.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SleepTick {
    /// Pas endormi : rien à faire.
    Awake,
    /// Encore endormi, compteur < 100.
    Sleeping,
    /// 100 ticks atteints : l'app peut sauter la nuit.
    NightSkipped,
    /// Réveil automatique (jour) : compteur laissé à 100 pour le fondu.
    WokeUp,
}

/// État de sommeil d'un joueur.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SleepState {
    /// Point de réapparition (`setRespawnPosition`), conservé au réveil.
    pub spawn: Option<BlockPos>,
    /// Bloc de tête occupé (`LivingEntity.sleepingPos`), `None` au réveil.
    pub bed: Option<BlockPos>,
    /// Orientation du lit (`BedBlock.FACING` de la tête) au coucher.
    pub bed_facing: Option<Face>,
    /// Endormi (`Player.isSleeping`).
    pub sleeping: bool,
    /// Ticks de sommeil (`ServerPlayer.sleepCounter`), 0..=110.
    pub sleep_timer: i32,
}

impl SleepState {
    pub const fn new() -> Self {
        Self {
            spawn: None,
            bed: None,
            bed_facing: None,
            sleeping: false,
            sleep_timer: 0,
        }
    }

    /// Conditions de [`can_sleep`] + « pas déjà endormi ».
    pub fn can_sleep(
        &self,
        world: &World,
        pos: BlockPos,
        player_pos: Point3<f32>,
        is_day: bool,
        monsters_nearby: bool,
    ) -> Result<(), SleepError> {
        if self.sleeping {
            return Err(SleepError::AlreadySleeping);
        }
        can_sleep(world, pos, player_pos, is_day, monsters_nearby)
    }

    /// Variante avec orage (`is_thundering` autorise le sommeil de jour).
    pub fn can_sleep_with_weather(
        &self,
        world: &World,
        pos: BlockPos,
        player_pos: Point3<f32>,
        is_day: bool,
        is_thundering: bool,
        monsters_nearby: bool,
    ) -> Result<(), SleepError> {
        if self.sleeping {
            return Err(SleepError::AlreadySleeping);
        }
        can_sleep_with_weather(
            world,
            pos,
            player_pos,
            is_day,
            is_thundering,
            monsters_nearby,
        )
    }

    /// Se coucher : vérifie les conditions puis passe `sleeping = true`,
    /// remet le compteur à 0 et mémorise le lit comme point de réapparition
    /// (Vanilla `BedBlock.use` → `setRespawnPosition`).
    pub fn try_sleep(
        &mut self,
        world: &World,
        pos: BlockPos,
        player_pos: Point3<f32>,
        is_day: bool,
        monsters_nearby: bool,
    ) -> Result<(), SleepError> {
        self.try_sleep_with_weather(world, pos, player_pos, is_day, false, monsters_nearby)
    }

    /// Variante de [`SleepState::try_sleep`] avec orage.
    pub fn try_sleep_with_weather(
        &mut self,
        world: &World,
        pos: BlockPos,
        player_pos: Point3<f32>,
        is_day: bool,
        is_thundering: bool,
        monsters_nearby: bool,
    ) -> Result<(), SleepError> {
        // `ServerPlayer.startSleepInBed` : dimension/portée/obstruction, puis
        // `setRespawnPosition` **avant** les contrôles de nuit et de monstres.
        let facing = sleep_checks(world, pos, player_pos)?;
        self.spawn = Some(pos);
        if is_day && !is_thundering {
            return Err(SleepError::NotPossibleNow);
        }
        if monsters_nearby {
            return Err(SleepError::MonstersNearby);
        }
        self.sleeping = true;
        self.sleep_timer = 0;
        self.bed = Some(pos);
        self.bed_facing = Some(facing);
        Ok(())
    }

    /// Tick de sommeil (`Player.tick`). Endormi : compteur +1 plafonné à 100 ;
    /// au jour, `ServerPlayer` appelle `stopSleepInBed(false, true)` → le
    /// compteur passe à 100 (fondu de sortie) et `WokeUp` est renvoyé. Réveillé
    /// avec un compteur > 0 : +1 jusqu'à 110 puis remise à zéro (`Gui.render`
    /// n'affiche plus de fondu qu'entre 100 et 110).
    ///
    /// Aucun soin : Vanilla ne soigne pas dans `sleep`, cf. doc de module.
    pub fn sleep_tick(&mut self, is_day: bool) -> SleepTick {
        if self.sleeping {
            self.sleep_timer = (self.sleep_timer + 1).min(SLEEP_SKIP_TICKS);
            if is_day {
                self.sleeping = false;
                self.sleep_timer = SLEEP_SKIP_TICKS;
                return SleepTick::WokeUp;
            }
            return if self.sleep_timer >= SLEEP_SKIP_TICKS {
                SleepTick::NightSkipped
            } else {
                SleepTick::Sleeping
            };
        }
        if self.sleep_timer > 0 {
            self.sleep_timer += 1;
            if self.sleep_timer >= SLEEP_COUNTER_RESET {
                self.sleep_timer = 0;
            }
        }
        SleepTick::Awake
    }

    /// `Player.isSleepingLongEnough` : endormi et compteur ≥ 100.
    pub fn is_sleeping_long_enough(&self) -> bool {
        self.sleeping && self.sleep_timer >= SLEEP_SKIP_TICKS
    }

    /// Réveil (`stopSleepInBed(true, …)`) : `sleeping = false`, compteur remis
    /// à 0. Le point de réapparition est **conservé**.
    pub fn wake(&mut self) {
        self.wake_with_timer(true);
    }

    /// `Player.stopSleepInBed(immediately, …)` : `sleepCounter = immediately
    /// ? 0 : 100`. Le lit et son orientation sont oubliés par l'appelant
    /// après avoir remis le joueur debout.
    pub fn wake_with_timer(&mut self, immediately: bool) {
        self.sleeping = false;
        self.sleep_timer = if immediately { 0 } else { SLEEP_SKIP_TICKS };
        self.bed = None;
        self.bed_facing = None;
    }

    /// Mémorise le point de réapparition (`setRespawnPosition`).
    pub fn set_spawn(&mut self, pos: BlockPos) {
        self.spawn = Some(pos);
    }
}

/// `Player.startSleepInBed` (sans orage) : nuit uniquement.
pub fn can_sleep(
    world: &World,
    pos: BlockPos,
    player_pos: Point3<f32>,
    is_day: bool,
    monsters_nearby: bool,
) -> Result<(), SleepError> {
    can_sleep_with_weather(world, pos, player_pos, is_day, false, monsters_nearby)
}

/// Conditions Vanilla complètes de sommeil.
///
/// `monsters_nearby` doit être calculé avec [`monsters_prevent_sleep`] (ou
/// fourni par l'app) ; `is_thundering` lève l'interdiction de jour.
pub fn can_sleep_with_weather(
    world: &World,
    pos: BlockPos,
    player_pos: Point3<f32>,
    is_day: bool,
    is_thundering: bool,
    monsters_nearby: bool,
) -> Result<(), SleepError> {
    sleep_checks(world, pos, player_pos)?;
    if is_day && !is_thundering {
        return Err(SleepError::NotPossibleNow);
    }
    if monsters_nearby {
        return Err(SleepError::MonstersNearby);
    }
    Ok(())
}

/// `ServerPlayer.startSleepInBed` : dimension, lit, portée puis obstruction.
/// Renvoie l'orientation du lit (tête).
fn sleep_checks(
    world: &World,
    pos: BlockPos,
    player_pos: Point3<f32>,
) -> Result<Face, SleepError> {
    if world.dimension != Dimension::Overworld {
        return Err(SleepError::WrongDimension);
    }
    if !is_bed(world, pos) {
        return Err(SleepError::NotBed);
    }
    let facing = bed_facing(world, pos).unwrap_or(Face::North);
    if !bed_in_range(pos, facing, player_pos) {
        return Err(SleepError::TooFar);
    }
    if bed_blocked(world, pos, facing) {
        return Err(SleepError::Obstructed);
    }
    Ok(facing)
}

/// Le bloc est-il un lit (`BlockTags.BEDS` : nom en `*_bed`, pied ou tête) ?
pub fn is_bed(world: &World, pos: BlockPos) -> bool {
    let state = world.get_state_world(pos.x, pos.y, pos.z);
    let block = crate::world::block::block_of_state(state);
    crate::minecraft_data::block_name(block).ends_with("_bed")
}

/// `BedBlock.FACING` d'un état de lit.
pub fn bed_facing(world: &World, pos: BlockPos) -> Option<Face> {
    let state = world.get_state_world(pos.x, pos.y, pos.z);
    match crate::world::block::property(state, "facing")? {
        "north" => Some(Face::North),
        "south" => Some(Face::South),
        "west" => Some(Face::West),
        "east" => Some(Face::East),
        _ => None,
    }
}

/// `LivingEntity.startSleeping` / `stopSleeping` : bascule `occupied` sur la
/// tête **et** sur le pied (`BedBlock.updateShape` recopie la propriété).
pub fn set_bed_occupied(world: &mut World, head: BlockPos, facing: Face, occupied: bool) {
    use crate::world::block::{block_of_state, state_with_over};
    let (sx, sz) = face_step(facing);
    let value = if occupied { "true" } else { "false" };
    for pos in [
        head,
        BlockPos::new(head.x - sx, head.y, head.z - sz),
    ] {
        let state = world.get_state_world(pos.x, pos.y, pos.z);
        if !crate::minecraft_data::block_name(block_of_state(state)).ends_with("_bed") {
            continue;
        }
        if let Some(next) = state_with_over(state, &[("occupied", value)]) {
            world.set_state_world(pos.x, pos.y, pos.z, next);
        }
    }
}

/// `ServerPlayer.bedInRange` : `isReachableBedBlock(head)` ou
/// `isReachableBedBlock(foot)`, avec |Δx|/|Δz| ≤ 3 et |Δy| ≤ 2.
pub fn bed_in_range(pos: BlockPos, facing: Face, player_pos: Point3<f32>) -> bool {
    let (sx, sz) = face_step(facing);
    // `facing` va du pied vers la tête : le pied est `head - facing`.
    let foot = BlockPos::new(pos.x - sx, pos.y, pos.z - sz);
    reachable(pos, player_pos) || reachable(foot, player_pos)
}

fn reachable(pos: BlockPos, player_pos: Point3<f32>) -> bool {
    (player_pos.x - (pos.x as f32 + 0.5)).abs() <= BED_RANGE_XZ
        && (player_pos.y - pos.y as f32).abs() <= BED_RANGE_Y
        && (player_pos.z - (pos.z as f32 + 0.5)).abs() <= BED_RANGE_XZ
}

/// `ServerPlayer.bedBlocked` : `!freeAt(pos.above()) ||
/// !freeAt(pos.above().relative(facing.getOpposite()))`.
pub fn bed_blocked(world: &World, pos: BlockPos, facing: Face) -> bool {
    let (sx, sz) = face_step(facing);
    let above = BlockPos::new(pos.x, pos.y + 1, pos.z);
    !free_at(world, above)
        || !free_at(
            world,
            BlockPos::new(above.x - sx, above.y, above.z - sz),
        )
}

/// `CollisionGetter.freeAt(BlockPos)` : aucune boîte de collision.
fn free_at(world: &World, pos: BlockPos) -> bool {
    let state = world.get_state_world(pos.x, pos.y, pos.z);
    crate::physics::collision::block_collision_boxes_for_state(state).is_empty()
}

/// `Direction.getStepX/getStepZ` pour les quatre directions horizontales.
pub fn face_step(face: Face) -> (i32, i32) {
    match face {
        Face::North => (0, -1),
        Face::South => (0, 1),
        Face::West => (-1, 0),
        Face::East => (1, 0),
        Face::Down | Face::Up => (0, 0),
    }
}

/// `Direction.getOpposite`.
pub fn face_opposite(face: Face) -> Face {
    match face {
        Face::North => Face::South,
        Face::South => Face::North,
        Face::West => Face::East,
        Face::East => Face::West,
        Face::Down => Face::Up,
        Face::Up => Face::Down,
    }
}

/// `Direction.getClockWise` (axe Y).
pub fn face_clockwise(face: Face) -> Face {
    match face {
        Face::North => Face::East,
        Face::South => Face::West,
        Face::West => Face::North,
        Face::East => Face::South,
        other => other,
    }
}

/// `Direction.toYRot` (degrés, convention Java 0 = +Z).
pub fn face_to_y_rot(face: Face) -> f32 {
    match face {
        Face::North => 0.0,
        Face::East => 270.0,
        Face::South => 90.0,
        Face::West => 180.0,
        Face::Down | Face::Up => 0.0,
    }
}

/// `Camera.setup` en sommeil : `facing.toYRot() - 180`, converti dans la
/// convention Rust (`yaw_rust = yaw_java + 90`).
pub fn sleeping_camera_yaw(face: Face) -> f32 {
    (face_to_y_rot(face) - 180.0 + 90.0).rem_euclid(360.0)
}

/// Convention Rust → Java pour les angles de lacet.
pub fn rust_yaw_to_java(yaw: f32) -> f32 {
    (yaw - 90.0).rem_euclid(360.0)
}

/// Convention Java → Rust pour les angles de lacet.
pub fn java_yaw_to_rust(yaw: f32) -> f32 {
    (yaw + 90.0).rem_euclid(360.0)
}

/// `ServerLevel.tick` : `j = dayTime + 24000; setDayTime(j - j % 24000)`.
pub fn skip_night_time(day_time: i64) -> i64 {
    let j = day_time + 24000;
    j - j.rem_euclid(24000)
}

/// `SleepStatus.sleepersNeeded` : `max(1, ceil(active × pct / 100))`.
pub fn sleepers_needed(active_players: i32, percentage: i32) -> i32 {
    let n = (active_players as f32 * percentage as f32 / 100.0).ceil() as i32;
    n.max(1)
}

/// Texte de `ServerLevel.announceSleepStatus`.
pub fn sleep_status_message(
    active_players: i32,
    sleeping_players: i32,
    percentage: i32,
) -> String {
    let needed = sleepers_needed(active_players, percentage);
    if sleeping_players >= needed {
        "Sleeping through the night".to_string()
    } else {
        format!("{sleeping_players}/{needed} players sleeping")
    }
}

/// Un monstre empêche-t-il de dormir dans ce lit ?
///
/// Reproduit `Player.startSleepInBed` : monstres (`MobCategory.MONSTER`) dont
/// l'AABB intersecte la boîte `Vec3.atBottomCenterOf(pos)` étendue de
/// `(-8, -5, -8)..(+8, +5, +8)`. Les mobs morts sont ignorés.
pub fn monsters_prevent_sleep(mobs: &[Mob], bed: BlockPos) -> bool {
    // `Vec3.atBottomCenterOf(pos)` : x/z au centre, y au **bas** du bloc.
    let centre = Point3::new(bed.x as f32 + 0.5, bed.y as f32, bed.z as f32 + 0.5);
    let region = Aabb {
        min: Point3::new(
            centre.x - MONSTER_CHECK_HALF_WIDTH,
            centre.y - MONSTER_CHECK_HALF_HEIGHT,
            centre.z - MONSTER_CHECK_HALF_WIDTH,
        ),
        max: Point3::new(
            centre.x + MONSTER_CHECK_HALF_WIDTH,
            centre.y + MONSTER_CHECK_HALF_HEIGHT,
            centre.z + MONSTER_CHECK_HALF_WIDTH,
        ),
    };
    mobs.iter()
        .any(|mob| mob.kind.is_monster() && !mob.is_dead() && mob.aabb().intersects(&region))
}

// ---------------------------------------------------------------------------
// `BedBlock.findStandUpPosition` / `DismountHelper.findSafeDismountLocation`
// ---------------------------------------------------------------------------

/// `BedBlock.findStandUpPosition` : essaie les positions de debout autour du
/// lit (puis au-dessus), d'abord avec contrôle de danger, ensuite sans.
pub fn find_stand_up_position(
    world: &World,
    bed: BlockPos,
    facing: Face,
    y_rot: f32,
) -> Option<Point3<f32>> {
    let clockwise = face_clockwise(facing);
    let direction = if is_facing_angle(clockwise, y_rot) {
        face_opposite(clockwise)
    } else {
        clockwise
    };
    if is_bunk_bed(world, bed) {
        return find_bunk_bed_stand_up_position(world, bed, facing, direction);
    }
    let offsets = bed_stand_up_offsets(facing, direction);
    find_stand_up_at_offset(world, bed, &offsets, true)
        .or_else(|| find_stand_up_at_offset(world, bed, &offsets, false))
}

fn find_bunk_bed_stand_up_position(
    world: &World,
    bed: BlockPos,
    facing: Face,
    direction: Face,
) -> Option<Point3<f32>> {
    let surround = bed_surround_stand_up_offsets(facing, direction);
    if let Some(pos) = find_stand_up_at_offset(world, bed, &surround, true) {
        return Some(pos);
    }
    let below = BlockPos::new(bed.x, bed.y - 1, bed.z);
    if let Some(pos) = find_stand_up_at_offset(world, below, &surround, true) {
        return Some(pos);
    }
    let above = bed_above_stand_up_offsets(facing);
    if let Some(pos) = find_stand_up_at_offset(world, bed, &above, true) {
        return Some(pos);
    }
    if let Some(pos) = find_stand_up_at_offset(world, bed, &surround, false) {
        return Some(pos);
    }
    find_stand_up_at_offset(world, below, &surround, false)
        .or_else(|| find_stand_up_at_offset(world, bed, &above, false))
}

fn is_bunk_bed(world: &World, bed: BlockPos) -> bool {
    let below = BlockPos::new(bed.x, bed.y - 1, bed.z);
    is_bed(world, below)
}

fn is_facing_angle(face: Face, y_rot: f32) -> bool {
    let angle = y_rot.rem_euclid(360.0);
    let diff = (angle - face_to_y_rot(face)).rem_euclid(360.0);
    diff < 45.0 || diff > 315.0
}

fn bed_stand_up_offsets(facing: Face, direction: Face) -> Vec<(i32, i32)> {
    let mut offsets = bed_surround_stand_up_offsets(facing, direction);
    offsets.extend_from_slice(&bed_above_stand_up_offsets(facing));
    offsets
}

fn bed_surround_stand_up_offsets(facing: Face, direction: Face) -> Vec<(i32, i32)> {
    let (mx, mz) = face_step(facing);
    let (dx, dz) = face_step(direction);
    vec![
        (dx, dz),
        (dx - mx, dz - mz),
        (dx - 2 * mx, dz - 2 * mz),
        (-2 * mx, -2 * mz),
        (-dx - 2 * mx, -dz - 2 * mz),
        (-dx - mx, -dz - mz),
        (-dx, -dz),
        (-dx + mx, -dz + mz),
        (mx, mz),
        (dx + mx, dz + mz),
    ]
}

fn bed_above_stand_up_offsets(facing: Face) -> Vec<(i32, i32)> {
    let (mx, mz) = face_step(facing);
    vec![(0, 0), (-mx, -mz)]
}

fn find_stand_up_at_offset(
    world: &World,
    base: BlockPos,
    offsets: &[(i32, i32)],
    check_dangerous: bool,
) -> Option<Point3<f32>> {
    for &(ox, oz) in offsets {
        let pos = BlockPos::new(base.x + ox, base.y, base.z + oz);
        if let Some(found) = find_safe_dismount_location(world, pos, check_dangerous) {
            return Some(found);
        }
    }
    None
}

/// `DismountHelper.findSafeDismountLocation` pour un joueur debout
/// (0,6 × 1,8). Le bord du monde n'existe pas dans ce moteur ; les blocs
/// dangereux (`WalkNodeEvaluator.isBurningBlock`, cactus, baies, neige
/// poudreuse, rose de wither) sont reconnus par nom.
fn find_safe_dismount_location(
    world: &World,
    pos: BlockPos,
    check_dangerous: bool,
) -> Option<Point3<f32>> {
    let state = world.get_state_world(pos.x, pos.y, pos.z);
    if check_dangerous && block_is_dangerous(state) {
        return None;
    }
    let floor = block_floor_height(world, pos);
    if !floor.is_finite() || floor >= 1.0 {
        return None;
    }
    if check_dangerous && floor <= 0.0 {
        let below = world.get_state_world(pos.x, pos.y - 1, pos.z);
        if block_is_dangerous(below) {
            return None;
        }
    }
    let p = Point3::new(pos.x as f32 + 0.5, pos.y as f32 + floor, pos.z as f32 + 0.5);
    let aabb = Aabb {
        min: Point3::new(p.x - 0.3, p.y, p.z - 0.3),
        max: Point3::new(p.x + 0.3, p.y + 1.8, p.z + 0.3),
    };
    if aabb_intersects_blocks(world, &aabb) {
        return None;
    }
    Some(p)
}

fn block_is_dangerous(state: u16) -> bool {
    let name = crate::minecraft_data::block_name(crate::world::block::block_of_state(state));
    matches!(
        name,
        "fire"
            | "soul_fire"
            | "lava"
            | "magma_block"
            | "campfire"
            | "soul_campfire"
            | "wither_rose"
            | "sweet_berry_bush"
            | "cactus"
            | "powder_snow"
    )
}

/// `BlockGetter.getBlockFloorHeight(BlockPos)`.
fn block_floor_height(world: &World, pos: BlockPos) -> f32 {
    if let Some(max_y) = shape_max_y(world, pos) {
        max_y
    } else {
        match shape_max_y(world, BlockPos::new(pos.x, pos.y - 1, pos.z)) {
            Some(max_y) if max_y >= 1.0 => max_y - 1.0,
            _ => f32::NEG_INFINITY,
        }
    }
}

fn shape_max_y(world: &World, pos: BlockPos) -> Option<f32> {
    let state = world.get_state_world(pos.x, pos.y, pos.z);
    let boxes = crate::physics::collision::block_collision_boxes_for_state(state);
    boxes
        .iter()
        .map(|b| b[4])
        .fold(None, |acc: Option<f32>, y| Some(acc.map_or(y, |a| a.max(y))))
}

fn aabb_intersects_blocks(world: &World, aabb: &Aabb) -> bool {
    let min_x = aabb.min.x.floor() as i32;
    let min_y = aabb.min.y.floor() as i32;
    let min_z = aabb.min.z.floor() as i32;
    let max_x = aabb.max.x.floor() as i32;
    let max_y = aabb.max.y.floor() as i32;
    let max_z = aabb.max.z.floor() as i32;
    for x in min_x..=max_x {
        for y in min_y..=max_y {
            for z in min_z..=max_z {
                let boxes = crate::physics::collision::block_collision_boxes_for_state_at(
                    world, x, y, z,
                );
                for b in boxes {
                    let block = Aabb {
                        min: Point3::new(x as f32 + b[0], y as f32 + b[1], z as f32 + b[2]),
                        max: Point3::new(x as f32 + b[3], y as f32 + b[4], z as f32 + b[5]),
                    };
                    if aabb.intersects(&block) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// `LivingEntity.stopSleeping` : `BedBlock.FACING` et orientation finale
/// (`atan2(bedCenter − standUp) − 90`), en convention Java.
pub fn wake_yaw(bed: BlockPos, stand_up: Point3<f32>) -> f32 {
    let centre = bed.center();
    let dx = centre.x - stand_up.x;
    let dz = centre.z - stand_up.z;
    let len = (dx * dx + dz * dz).sqrt();
    if len <= f32::EPSILON {
        return 0.0;
    }
    (dz.atan2(dx).to_degrees() - 90.0).rem_euclid(360.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::mob::Mob;
    use crate::entity::registry::MobKind;
    use crate::minecraft_data;
    use crate::world::chunk::{BLOCK_AIR, BLOCK_DIRT, BLOCK_RED_BED, BLOCK_STONE};
    use crate::world::world::World;
    use cgmath::Point3;

    fn setup() -> (World, BlockPos) {
        assert!(minecraft_data::init(), "données de blocs absentes");
        let mut world = World::with_seed(21);
        for cx in 0..=1 {
            for cz in 0..=1 {
                world.get_or_create_chunk(cx, cz);
            }
        }
        for x in 0..32 {
            for z in 0..32 {
                world.set_block_world(x, 299, z, BLOCK_STONE);
                world.set_block_world(x, 300, z, BLOCK_AIR);
            }
        }
        let bed = BlockPos::new(4, 300, 4);
        world.set_block_world(bed.x, bed.y, bed.z, BLOCK_RED_BED);
        (world, bed)
    }

    fn player_at_bed(bed: BlockPos) -> Point3<f32> {
        Point3::new(bed.x as f32 + 0.5, bed.y as f32, bed.z as f32 + 2.0)
    }

    #[test]
    fn day_refuses_sleep_without_thunder() {
        let (world, bed) = setup();
        let player = player_at_bed(bed);
        assert_eq!(
            can_sleep(&world, bed, player, true, false),
            Err(SleepError::NotPossibleNow)
        );
        // Orage : le sommeil de jour redevient possible.
        assert_eq!(
            can_sleep_with_weather(&world, bed, player, true, true, false),
            Ok(())
        );
    }

    #[test]
    fn monsters_refuse_sleep() {
        let (world, bed) = setup();
        let player = player_at_bed(bed);
        assert_eq!(
            can_sleep(&world, bed, player, false, true),
            Err(SleepError::MonstersNearby)
        );
        // La boîte réelle : zombie à 8 blocs empêche, à 12 non ; une vache
        // proche est inoffensive.
        let mut rng = 7u32;
        let zombie_near = Mob::new(
            MobKind::Zombie,
            cgmath::Vector3::new(bed.x as f32 + 8.5, bed.y as f32, bed.z as f32 + 0.5),
            &mut rng,
        );
        let zombie_far = Mob::new(
            MobKind::Zombie,
            cgmath::Vector3::new(bed.x as f32 + 12.5, bed.y as f32, bed.z as f32 + 0.5),
            &mut rng,
        );
        let cow = Mob::new(
            MobKind::Cow,
            cgmath::Vector3::new(bed.x as f32 + 1.5, bed.y as f32, bed.z as f32 + 1.5),
            &mut rng,
        );
        assert!(monsters_prevent_sleep(&[zombie_near], bed));
        assert!(!monsters_prevent_sleep(&[zombie_far], bed));
        assert!(!monsters_prevent_sleep(&[cow], bed));
    }

    #[test]
    fn night_succeeds_and_sets_spawn() {
        let (world, bed) = setup();
        let player = player_at_bed(bed);
        let mut state = SleepState::new();
        assert_eq!(state.try_sleep(&world, bed, player, false, false), Ok(()));
        assert!(state.sleeping);
        assert_eq!(state.sleep_timer, 0);
        assert_eq!(state.spawn, Some(bed), "le lit devient point de spawn");
        assert_eq!(
            state.can_sleep(&world, bed, player, false, false),
            Err(SleepError::AlreadySleeping)
        );
    }

    #[test]
    fn sleep_tick_skips_night_after_100_ticks() {
        let (world, bed) = setup();
        let mut state = SleepState::new();
        state
            .try_sleep(&world, bed, player_at_bed(bed), false, false)
            .unwrap();
        for i in 1..SLEEP_SKIP_TICKS {
            assert_eq!(state.sleep_tick(false), SleepTick::Sleeping, "tick {i}");
        }
        assert_eq!(state.sleep_tick(false), SleepTick::NightSkipped);
        assert_eq!(state.sleep_timer, SLEEP_SKIP_TICKS);
    }

    #[test]
    fn wake_resets_timer_but_keeps_spawn() {
        let (world, bed) = setup();
        let spawn = BlockPos::new(1, 64, 2);
        let mut state = SleepState::new();
        state.set_spawn(spawn);
        state
            .try_sleep(&world, bed, player_at_bed(bed), false, false)
            .unwrap();
        state.sleep_tick(false);
        assert!(state.sleeping);
        state.wake();
        assert!(!state.sleeping);
        assert_eq!(state.sleep_timer, 0);
        assert_eq!(state.spawn, Some(bed), "le spawn du lit reste");
        assert_eq!(state.sleep_tick(false), SleepTick::Awake);

        let mut state = SleepState::new();
        state.set_spawn(spawn);
        state.sleeping = true;
        state.sleep_timer = 42;
        state.wake();
        assert_eq!(state.spawn, Some(spawn));
    }

    #[test]
    fn non_bed_and_wrong_dimension_are_refused() {
        let (mut world, bed) = setup();
        let player = player_at_bed(bed);
        assert_eq!(
            can_sleep(&world, BlockPos::new(5, 300, 5), player, false, false),
            Err(SleepError::NotBed)
        );
        assert_eq!(
            can_sleep(&world, bed, Point3::new(20.5, 300.0, 20.5), false, false),
            Err(SleepError::TooFar)
        );
        world.set_block_world(bed.x, bed.y, bed.z, BLOCK_DIRT);
        assert!(!is_bed(&world, bed));
        world.dimension = Dimension::Nether;
        assert_eq!(
            can_sleep(&world, bed, player, false, false),
            Err(SleepError::WrongDimension)
        );
    }

    #[test]
    fn is_bed_detects_vanilla_bed_block() {
        let (world, bed) = setup();
        assert!(is_bed(&world, bed));
        assert!(!is_bed(&world, BlockPos::new(0, 300, 0)));
    }

    #[test]
    fn obstructed_bed_refuses_sleep() {
        let (mut world, bed) = setup();
        world.set_block_world(bed.x, bed.y + 1, bed.z, BLOCK_STONE);
        assert_eq!(
            can_sleep(&world, bed, player_at_bed(bed), false, false),
            Err(SleepError::Obstructed)
        );
        assert_eq!(
            SleepError::Obstructed.message(),
            Some("This bed is obstructed")
        );
    }

    #[test]
    fn respawn_is_set_before_day_or_monster_checks() {
        let (world, bed) = setup();
        let mut state = SleepState::new();
        assert_eq!(
            state.try_sleep(&world, bed, player_at_bed(bed), true, false),
            Err(SleepError::NotPossibleNow)
        );
        assert_eq!(state.spawn, Some(bed), "setRespawnPosition avant le jour");
        assert!(!state.sleeping, "mais pas endormi");
        assert_eq!(state.bed, None);

        let mut state = SleepState::new();
        assert_eq!(
            state.try_sleep(&world, bed, player_at_bed(bed), false, true),
            Err(SleepError::MonstersNearby)
        );
        assert_eq!(state.spawn, Some(bed));
        assert!(!state.sleeping);
    }

    #[test]
    fn night_skip_lands_on_next_dawn() {
        assert_eq!(skip_night_time(13000), 24000);
        assert_eq!(skip_night_time(23999), 24000);
        assert_eq!(skip_night_time(24000), 48000);
        assert_eq!(skip_night_time(-1), 0);
    }

    #[test]
    fn non_immediate_wake_fades_out_over_ten_ticks() {
        let mut state = SleepState::new();
        state.sleeping = true;
        state.sleep_timer = 100;
        state.wake_with_timer(false);
        assert!(!state.sleeping);
        assert_eq!(state.sleep_timer, 100);
        for _ in 0..(SLEEP_COUNTER_RESET - SLEEP_SKIP_TICKS - 1) {
            state.sleep_tick(false);
            assert!(state.sleep_timer > 100);
        }
        state.sleep_tick(false);
        assert_eq!(state.sleep_timer, 0, "110 ticks : compteur remis à zéro");
    }

    #[test]
    fn stand_up_position_is_beside_the_bed() {
        let (world, bed) = setup();
        let facing = bed_facing(&world, bed).expect("orientation du lit");
        let stand = find_stand_up_position(&world, bed, facing, 0.0).expect("place debout");
        assert!(stand.y >= bed.y as f32);
        assert!((stand.x - (bed.x as f32 + 0.5)).abs() <= 2.5);
        assert!((stand.z - (bed.z as f32 + 0.5)).abs() <= 2.5);
        let yaw = wake_yaw(bed, stand);
        assert!((0.0..360.0).contains(&yaw), "lacet Java normalisé");
    }

    #[test]
    fn sleeping_camera_face_matches_bed_orientation() {
        // Lit `north` : caméra Java -180° (regarde -Z), soit 270° en Rust.
        assert_eq!(sleeping_camera_yaw(Face::North), 270.0);
        assert_eq!(sleeping_camera_yaw(Face::South), 0.0);
        assert_eq!(java_yaw_to_rust(0.0), 90.0);
        assert_eq!(rust_yaw_to_java(90.0), 0.0);
    }

    #[test]
    fn sleep_status_matches_vanilla_percentage() {
        assert_eq!(sleepers_needed(1, 100), 1);
        assert_eq!(sleepers_needed(4, 50), 2);
        assert_eq!(sleepers_needed(0, 100), 1);
        assert_eq!(sleep_status_message(1, 0, 100), "0/1 players sleeping");
        // `en_us.json` : « Skipping night » est `sleep.skipping_night`.
        assert_eq!(
            sleep_status_message(1, 1, 100),
            "Sleeping through the night"
        );
    }
}
