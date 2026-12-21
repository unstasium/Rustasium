//! Conduit (`net.minecraft.world.level.block.entity.ConduitBlockEntity`,
//! 1.20.1) : structure de prismarine, effets `Conduit Power`, chasse des
//! monstres aquatiques et sons.
//!
//! Porté de `ConduitBlockEntity.java` :
//!   · `updateShape` : le cube 3×3×3 autour du conduit doit être **de l'eau** ;
//!     la couronne 5×5×5 (arêtes à une coordonnée nulle et une autre à ±2) est
//!     scannée pour `#minecraft:conduit_frame` (`PRISMARINE`,
//!     `PRISMARINE_BRICKS`, `SEA_LANTERN`, `DARK_PRISMARINE`). 16 blocs au
//!     moins activent le conduit ;
//!   · `applyEffects` : `Conduit Power` (ID 29, durée 260 ticks) aux joueurs
//!     dans la portée `taille / 7 × 16` (32, 48, 64, 80, 96 blocs) ;
//!   · `updateDestroyTarget` : à partir de 42 blocs (`MIN_KILL_SIZE`), une
//!     cible `Enemy` dans l'eau/la pluie à moins de 8 blocs est attaquée de
//!     4 dégâts (`magic`) à chaque rafraîchissement (toutes les 40 ticks) ;
//!   · `tick` : `tickCount`, bascule active/inactive (sons
//!     `block.conduit.activate`/`deactivate`), ambiance toutes les 80 ticks et
//!     courte ambiance aléatoire (`60 + rand(40)` ticks).
//!
//! Persistance : Vanilla ne sauvegarde **que** `Target` (UUID de la cible de
//! destruction) — `isActive`, `isHunting`, `effectBlocks` et
//! `nextAmbientSoundActivation` sont recalculés au chargement. L'UUID est
//! conservé en quatre entiers (`Target0..3`) dans `block_entities.json` ; les
//! mobs natifs n'ont pas d'UUID Java, leur cible reste donc runtime.

use crate::entity::effect::ActiveEffect;
use crate::minecraft_data::block_name;

/// `ConduitBlockEntity.EFFECT_DURATION` (secondes) : 13 s = 260 ticks.
pub const EFFECT_DURATION_SECONDS: i32 = 13;
/// Durée réelle passée à `MobEffectInstance` (`260` ticks).
pub const EFFECT_DURATION_TICKS: i32 = 260;
/// `ConduitBlockEntity.ROTATION_SPEED`.
pub const ROTATION_SPEED: f32 = -0.0375;
/// `ConduitBlockEntity.MIN_ACTIVE_SIZE`.
pub const MIN_ACTIVE_SIZE: usize = 16;
/// `ConduitBlockEntity.MIN_KILL_SIZE`.
pub const MIN_KILL_SIZE: usize = 42;
/// `ConduitBlockEntity.KILL_RANGE`.
pub const KILL_RANGE: f64 = 8.0;
/// `ConduitBlockEntity.BLOCK_REFRESH_RATE` : rafraîchissement de la structure
/// (`getGameTime() % 40 == 0`).
pub const BLOCK_REFRESH_RATE: u64 = 40;
/// `MobEffects.CONDUIT_POWER` (`MobEffects.java:42`, ID 29).
pub const CONDUIT_POWER_ID: i32 = 29;
/// Clé de registre de l'effet (`MobEffects.CONDUIT_POWER`).
pub const CONDUIT_POWER_EFFECT: &str = "minecraft:conduit_power";
/// Dégâts infligés par `updateDestroyTarget` (`hurt(..., 4.0F)`).
pub const ATTACK_DAMAGE: f32 = 4.0;

/// `ConduitBlockEntity.VALID_BLOCKS` : les quatre blocs de la couronne.
pub const VALID_BLOCKS: [&str; 4] =
    ["prismarine", "prismarine_bricks", "sea_lantern", "dark_prismarine"];

/// Le bloc est-il un bloc valide de la structure (`#conduit_frame`) ?
pub fn is_valid_frame_block(state: u16) -> bool {
    // `updateShape` reçoit un **état** de bloc ; `block_name` attend un id de
    // bloc (les deux coïncident pour un état par défaut, pas pour les états
    // variantes). `block_of_state` retombe sur l'id quand le registre n'est
    // pas installé (tests isolés).
    let name = block_name(state);
    if VALID_BLOCKS.contains(&name) {
        return true;
    }
    let block = crate::world::block::block_of_state(state);
    block != state && VALID_BLOCKS.contains(&block_name(block))
}

/// Le bloc est-il un conduit (`Blocks.CONDUIT`) ?
pub fn is_conduit_block(id: u16) -> bool {
    block_name(id) == "conduit"
}

/// `Block.is(Blocks.WATER)` sur l'état d'un bloc, waterlogging compris
/// (`Level.isWaterAt` lit la `FluidState`).
pub fn is_water_state(state: u16) -> bool {
    crate::world::fluid::fluid_of_state_or_waterlogged(state)
        == Some(crate::world::fluid::FluidKind::Water)
}

/// `ConduitBlockEntity.updateShape` : rafraîchit `effectBlocks` et retourne
/// l'état actif. `get_state(x, y, z)` retourne l'état de bloc du monde.
///
/// La fonction est **pure** (aucun accès au registre) : les tests et l'app
/// peuvent la rejouer sur un monde factice.
pub fn update_shape<F>(get_state: F, x: i32, y: i32, z: i32) -> (Vec<(i32, i32, i32)>, bool)
where
    F: Fn(i32, i32, i32) -> u16,
{
    // `for i,j,k in -1..=1` : tout le cube doit être de l'eau.
    for i in -1..=1 {
        for j in -1..=1 {
            for k in -1..=1 {
                if !is_water_state(get_state(x + i, y + j, z + k)) {
                    return (Vec::new(), false);
                }
            }
        }
    }

    let mut effect_blocks = Vec::new();
    for j in -2i32..=2 {
        for k in -2i32..=2 {
            for l in -2i32..=2 {
                let (aj, ak, al) = (j.abs(), k.abs(), l.abs());
                // Arêtes du cube 5×5×5 : une coordonnée nulle, une autre ±2.
                let on_frame = (aj > 1 || ak > 1 || al > 1)
                    && ((j == 0 && (ak == 2 || al == 2))
                        || (k == 0 && (aj == 2 || al == 2))
                        || (l == 0 && (aj == 2 || ak == 2)));
                if !on_frame {
                    continue;
                }
                let state = get_state(x + j, y + k, z + l);
                if is_valid_frame_block(state) {
                    effect_blocks.push((x + j, y + k, z + l));
                }
            }
        }
    }
    let active = effect_blocks.len() >= MIN_ACTIVE_SIZE;
    (effect_blocks, active)
}

/// `applyEffects` : portée `taille / 7 × 16` blocs.
pub fn effect_range(effect_block_count: usize) -> f64 {
    (effect_block_count / 7 * 16) as f64
}

/// `applyEffects` : `MobEffectInstance(MobEffects.CONDUIT_POWER, 260, 0, true, true)`.
pub fn conduit_power_effect() -> ActiveEffect {
    ActiveEffect {
        id: CONDUIT_POWER_EFFECT.to_string(),
        amplifier: 0,
        duration: EFFECT_DURATION_TICKS,
        ambient: true,
        show_particles: true,
        show_icon: true,
    }
}

/// `applyEffects` : le joueur est-il dans la boîte `AABB(pos).inflate(range)`
/// étendue de la hauteur du monde vers le haut **et** à moins de `range`
/// blocs du conduit (`BlockPos.closerThan`) ?
pub fn player_in_range(
    player: [f64; 3],
    pos: (i32, i32, i32),
    range: f64,
    world_height: i32,
) -> bool {
    let (x, y, z) = (pos.0 as f64, pos.1 as f64, pos.2 as f64);
    let inside = player[0] >= x - range
        && player[0] <= x + 1.0 + range
        && player[1] >= y - range
        && player[1] <= y + 1.0 + range + world_height as f64
        && player[2] >= z - range
        && player[2] <= z + 1.0 + range;
    if !inside {
        return false;
    }
    // `BlockPos.closerThan(player.blockPosition(), range)`.
    let bx = player[0].floor() as i32;
    let by = player[1].floor() as i32;
    let bz = player[2].floor() as i32;
    let dx = (bx - pos.0) as f64;
    let dy = (by - pos.1) as f64;
    let dz = (bz - pos.2) as f64;
    dx * dx + dy * dy + dz * dz < range * range
}

/// `Entity.isInWaterOrRain` pour une position de bloc : eau (y compris
/// waterloggée) aux pieds/à mi-corps, ou pluie avec ciel ouvert.
pub fn is_in_water_or_rain(world: &crate::world::world::World, x: i32, y: i32, z: i32) -> bool {
    let feet = world.get_state_world(x, y, z);
    let mid = world.get_state_world(x, y + 1, z);
    is_water_state(feet)
        || is_water_state(mid)
        || crate::world::block::environment::is_raining_at(world, (x, y, z))
}

/// Joueur vu par le tick du conduit (position des pieds + `isInWaterOrRain`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerSample {
    pub position: [f64; 3],
    pub in_water_or_rain: bool,
}

/// Mob vu par le tick du conduit. `hostile` = `instanceof Enemy`
/// (`MobCategory.Monster`) ; `uuid` = UUID Java importé (persistable).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MobSample {
    pub position: [f64; 3],
    pub uuid: Option<[i32; 4]>,
    pub hostile: bool,
    pub in_water_or_rain: bool,
    pub alive: bool,
}

/// Sons du conduit (`SoundEvents.CONDUIT_*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConduitSound {
    Activate,
    Deactivate,
    Ambient,
    AmbientShort,
    Attack,
}

/// Un son à jouer à une position.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoundAt {
    pub sound: ConduitSound,
    pub position: [f64; 3],
}

/// Résultat d'un tick de conduit, appliqué par l'app hors verrou du monde.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TickEvents {
    /// `Some(true)` = activation, `Some(false)` = désactivation.
    pub active_changed: Option<bool>,
    /// Effets à appliquer au joueur local (un seul `Conduit Power`).
    pub effects: Vec<ActiveEffect>,
    /// `(index du mob, dégâts)` à appliquer.
    pub attack: Option<(usize, f32)>,
    pub sounds: Vec<SoundAt>,
}

/// État d'un conduit (`ConduitBlockEntity`).
///
/// `tick_count`, `active_rotation`, `is_active`, `is_hunting`,
/// `effect_blocks`, `destroy_target` et `next_ambient_sound_activation` sont
/// runtime (Vanilla ne persiste que `Target`).
#[derive(Clone, Debug, PartialEq)]
pub struct ConduitState {
    pub tick_count: i32,
    pub active_rotation: f32,
    pub is_active: bool,
    pub is_hunting: bool,
    pub effect_blocks: Vec<(i32, i32, i32)>,
    /// Index de la cible dans la liste de mobs du tick courant (runtime).
    pub destroy_target: Option<usize>,
    /// UUID Java de la cible (`Target` NBT), résolu au prochain tick.
    pub destroy_target_uuid: Option<[i32; 4]>,
    pub next_ambient_sound_activation: i64,
}

impl Default for ConduitState {
    fn default() -> Self {
        Self {
            tick_count: 0,
            active_rotation: 0.0,
            is_active: false,
            is_hunting: false,
            effect_blocks: Vec::new(),
            destroy_target: None,
            destroy_target_uuid: None,
            next_ambient_sound_activation: 0,
        }
    }
}

impl ConduitState {
    /// `getActiveRotation(partialTick)` : `(activeRotation + partial) × -0.0375`.
    pub fn active_rotation(&self, partial: f32) -> f32 {
        (self.active_rotation + partial) * ROTATION_SPEED
    }

    /// Un tick **client** (`ConduitBlockEntity.clientTick`) : avance le
    /// compteur et la rotation seulement quand le conduit est actif.
    pub fn client_tick(&mut self) {
        self.tick_count = self.tick_count.wrapping_add(1);
        if self.is_active {
            self.active_rotation += 1.0;
        }
    }
}

/// `ConduitBlockEntity.serverTick` (partie monde). À appeler à chaque tick de
/// 20 Hz ; la structure et les effets sont rafraîchis toutes les 40 ticks.
///
/// `rng` est le PRNG du monde (sélection de cible + délai de courte ambiance),
/// ce qui rend le tick reproductible pour un même état.
pub fn server_tick<F>(
    state: &mut ConduitState,
    pos: (i32, i32, i32),
    get_state: F,
    players: &[PlayerSample],
    mobs: &[MobSample],
    world_height: i32,
    rng: &mut u32,
) -> TickEvents
where
    F: Fn(i32, i32, i32) -> u16,
{
    let mut events = TickEvents::default();
    state.tick_count = state.tick_count.wrapping_add(1);
    let now = state.tick_count as i64;

    if now.rem_euclid(BLOCK_REFRESH_RATE as i64) == 0 {
        let (effect_blocks, active) = update_shape(get_state, pos.0, pos.1, pos.2);
        if active != state.is_active {
            events.active_changed = Some(active);
            events.sounds.push(SoundAt {
                sound: if active {
                    ConduitSound::Activate
                } else {
                    ConduitSound::Deactivate
                },
                position: [pos.0 as f64 + 0.5, pos.1 as f64 + 0.5, pos.2 as f64 + 0.5],
            });
        }
        state.is_active = active;
        state.effect_blocks = effect_blocks;
        // `updateHunting` est appelé après `updateShape`, actif ou non.
        state.is_hunting = state.effect_blocks.len() >= MIN_KILL_SIZE;
        if active {
            let range = effect_range(state.effect_blocks.len());
            let effect = conduit_power_effect();
            for player in players {
                if player.in_water_or_rain && player_in_range(player.position, pos, range, world_height)
                {
                    events.effects.push(effect.clone());
                }
            }
            if let Some((index, damage)) = update_destroy_target(state, pos, mobs, rng) {
                if let Some(mob) = mobs.get(index) {
                    events.sounds.push(SoundAt {
                        sound: ConduitSound::Attack,
                        position: mob.position,
                    });
                }
                events.attack = Some((index, damage));
            }
        }
    }

    if state.is_active {
        if now.rem_euclid(80) == 0 {
            events.sounds.push(SoundAt {
                sound: ConduitSound::Ambient,
                position: [pos.0 as f64 + 0.5, pos.1 as f64 + 0.5, pos.2 as f64 + 0.5],
            });
        }
        if now > state.next_ambient_sound_activation {
            state.next_ambient_sound_activation =
                now + 60 + crate::entity::rand_int(rng, 40) as i64;
            events.sounds.push(SoundAt {
                sound: ConduitSound::AmbientShort,
                position: [pos.0 as f64 + 0.5, pos.1 as f64 + 0.5, pos.2 as f64 + 0.5],
            });
        }
    }

    events
}

/// `updateDestroyTarget` : sélection/validation de la cible et dégâts.
fn update_destroy_target(
    state: &mut ConduitState,
    pos: (i32, i32, i32),
    mobs: &[MobSample],
    rng: &mut u32,
) -> Option<(usize, f32)> {
    if state.effect_blocks.len() < MIN_KILL_SIZE {
        state.destroy_target = None;
        return None;
    }

    if state.destroy_target.is_none() && state.destroy_target_uuid.is_some() {
        let uuid = state.destroy_target_uuid.take().unwrap();
        state.destroy_target = find_by_uuid(mobs, pos, uuid);
    } else if state.destroy_target.is_none() {
        let candidates: Vec<usize> = mobs
            .iter()
            .enumerate()
            .filter(|(_, mob)| {
                mob.hostile
                    && mob.alive
                    && mob.in_water_or_rain
                    && in_destroy_range(mob.position, pos)
            })
            .map(|(index, _)| index)
            .collect();
        if !candidates.is_empty() {
            let pick = crate::entity::rand_int(rng, candidates.len() as u32) as usize;
            state.destroy_target = Some(candidates[pick]);
            if let Some(uuid) = mobs[candidates[pick]].uuid {
                state.destroy_target_uuid = Some(uuid);
            }
        }
    } else if let Some(index) = state.destroy_target {
        let valid = mobs.get(index).is_some_and(|mob| {
            mob.alive && in_destroy_range(mob.position, pos)
        });
        if !valid {
            state.destroy_target = None;
            return None;
        }
    }

    let index = state.destroy_target?;
    if mobs.get(index).is_some_and(|mob| mob.alive) {
        Some((index, ATTACK_DAMAGE))
    } else {
        state.destroy_target = None;
        None
    }
}

fn find_by_uuid(
    mobs: &[MobSample],
    pos: (i32, i32, i32),
    uuid: [i32; 4],
) -> Option<usize> {
    mobs.iter()
        .enumerate()
        .find(|(_, mob)| mob.uuid == Some(uuid) && in_destroy_range(mob.position, pos))
        .map(|(index, _)| index)
}

/// `BlockPos.closerThan(target.blockPosition(), 8.0)`.
fn in_destroy_range(target: [f64; 3], pos: (i32, i32, i32)) -> bool {
    let dx = target[0].floor() as f64 - pos.0 as f64;
    let dy = target[1].floor() as f64 - pos.1 as f64;
    let dz = target[2].floor() as f64 - pos.2 as f64;
    dx * dx + dy * dy + dz * dz < KILL_RANGE * KILL_RANGE
}

/// Sérialise `Target` (UUID Java, quatre entiers) — seul champ NBT de Vanilla.
pub fn save_data(state: &ConduitState, data: &mut std::collections::HashMap<String, i64>) {
    if let Some(uuid) = state.destroy_target_uuid {
        for (i, limb) in uuid.iter().enumerate() {
            data.insert(format!("Target{i}"), *limb as i64);
        }
    }
}

/// Relit `Target` ; les quatre entiers doivent être présents.
pub fn load_data(data: &std::collections::HashMap<String, i64>) -> ConduitState {
    let uuid = (0..4)
        .map(|i| data.get(&format!("Target{i}")).copied())
        .collect::<Option<Vec<i64>>>();
    let destroy_target_uuid = uuid.and_then(|v| {
        Some([
            i32::try_from(v[0]).ok()?,
            i32::try_from(v[1]).ok()?,
            i32::try_from(v[2]).ok()?,
            i32::try_from(v[3]).ok()?,
        ])
    });
    ConduitState {
        destroy_target_uuid,
        ..ConduitState::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    /// État d'un bloc nommé (0 = air), état **par défaut** du registre.
    fn state(name: &str) -> u16 {
        if name.is_empty() {
            0
        } else {
            let block = crate::minecraft_data::id_by_name(name).unwrap_or(0);
            crate::world::block::default_state(block)
        }
    }

    /// Monde factice : tout est de l'eau sauf les blocs listés.
    fn world_with(blocks: &[(i32, i32, i32, &'static str)]) -> impl Fn(i32, i32, i32) -> u16 {
        let water = state("water");
        let owned: Vec<(i32, i32, i32, u16)> = blocks
            .iter()
            .map(|(x, y, z, name)| (*x, *y, *z, state(name)))
            .collect();
        move |x, y, z| {
            owned
                .iter()
                .find(|(bx, by, bz, _)| *bx == x && *by == y && *bz == z)
                .map(|(_, _, _, id)| *id)
                .unwrap_or(water)
        }
    }

    /// Couronne complète 5×5×5 autour de `(0,0,0)` (les vides intérieurs
    /// restent de l'eau).
    fn full_frame(name: &'static str) -> Vec<(i32, i32, i32, &'static str)> {
        let mut out = Vec::new();
        for j in -2i32..=2 {
            for k in -2i32..=2 {
                for l in -2i32..=2 {
                    let (aj, ak, al) = (j.abs(), k.abs(), l.abs());
                    let on_frame = (aj > 1 || ak > 1 || al > 1)
                        && ((j == 0 && (ak == 2 || al == 2))
                            || (k == 0 && (aj == 2 || al == 2))
                            || (l == 0 && (aj == 2 || ak == 2)));
                    if on_frame {
                        out.push((j, k, l, name));
                    }
                }
            }
        }
        out
    }

    /// `updateShape` : 3×3×3 d'eau obligatoire, 16 blocs de couronne minimum.
    #[test]
    fn structure_detection_3_and_5() {
        data();
        // Aucune couronne : inactif, aucun bloc d'effet.
        let (blocks, active) = update_shape(world_with(&[]), 0, 0, 0);
        assert!(blocks.is_empty());
        assert!(!active);

        // Couronne complète : 42 blocs (le motif Java « une coordonnée nulle,
        // une autre à ±2 ») → actif et chasseur.
        let frame = full_frame("prismarine");
        assert_eq!(frame.len(), 42, "motif exact de ConduitBlockEntity");
        let (blocks, active) = update_shape(world_with(&frame), 0, 0, 0);
        assert_eq!(blocks.len(), 42);
        assert!(active, "42 ≥ 16");

        // 16 blocs exactement : actif, pas chasseur.
        let (blocks, active) = update_shape(world_with(&frame[..16]), 0, 0, 0);
        assert_eq!(blocks.len(), 16);
        assert!(active);
        assert!(!(blocks.len() >= MIN_KILL_SIZE));

        // 15 blocs : inactif.
        let (_, active) = update_shape(world_with(&frame[..15]), 0, 0, 0);
        assert!(!active);

        // Matériaux acceptés : prismarine, briques, lanterne de mer, sombre.
        for name in VALID_BLOCKS {
            let frame = full_frame(name);
            let (blocks, active) = update_shape(world_with(&frame), 0, 0, 0);
            assert!(active, "{name} accepté");
            assert_eq!(blocks.len(), 42);
        }

        // Un bloc de terre dans le cube intérieur : inactif.
        let mut inside = full_frame("prismarine");
        inside.push((1, 1, 1, "dirt"));
        let (blocks, active) = update_shape(world_with(&inside), 0, 0, 0);
        assert!(!active);
        assert!(blocks.is_empty(), "échec : la liste est vidée");
    }

    /// Portée `taille / 7 × 16` et durée 260 ticks.
    #[test]
    fn range_and_duration() {
        assert_eq!(effect_range(16), 32.0);
        assert_eq!(effect_range(20), 32.0, "16..20 → 32");
        assert_eq!(effect_range(21), 48.0);
        assert_eq!(effect_range(27), 48.0);
        assert_eq!(effect_range(28), 64.0);
        assert_eq!(effect_range(34), 64.0);
        assert_eq!(effect_range(35), 80.0);
        assert_eq!(effect_range(41), 80.0);
        assert_eq!(effect_range(42), 96.0);
        assert_eq!(effect_range(42), 96.0, "couronne complète");

        let e = conduit_power_effect();
        assert_eq!(e.id, "minecraft:conduit_power");
        assert_eq!(e.amplifier, 0);
        assert_eq!(e.duration, 260);
        assert!(e.ambient && e.show_particles && e.show_icon);
        assert_eq!(EFFECT_DURATION_SECONDS * 20, EFFECT_DURATION_TICKS);
    }

    /// Boîte des joueurs : `inflate(range)` + extension verticale, et
    /// `closerThan(blockPosition)`.
    #[test]
    fn player_range_box() {
        // Range 32 : le joueur à 20 blocs est dedans.
        assert!(player_in_range([20.5, 0.0, 0.5], (0, 0, 0), 32.0, 384));
        // À 33 blocs : dehors (AABB et closerThan).
        assert!(!player_in_range([33.5, 0.0, 0.5], (0, 0, 0), 32.0, 384));
        // `expandTowards(0, height, 0)` monte, mais `closerThan(..., 32)` borne
        // la distance euclidienne : à 200 blocs au-dessus, hors portée.
        assert!(!player_in_range([0.5, 200.0, 0.5], (0, 0, 0), 32.0, 384));
        assert!(player_in_range([0.5, 20.0, 0.5], (0, 0, 0), 32.0, 384));
        // Sous la boîte gonflée : dehors.
        assert!(!player_in_range([0.5, -33.0, 0.5], (0, 0, 0), 32.0, 384));
    }

    /// Attaque toutes les 40 ticks, uniquement les `Enemy` dans l'eau à
    /// moins de 8 blocs, et seulement à partir de 42 blocs de couronne.
    #[test]
    fn attack_every_40_ticks() {
        data();
        let frame = full_frame("prismarine");
        let get = world_with(&frame);
        let mut state = ConduitState::default();
        let mobs = [MobSample {
            position: [0.5, 0.0, 3.5],
            uuid: None,
            hostile: true,
            in_water_or_rain: true,
            alive: true,
        }];
        let mut rng = 7u32;

        // Ticks 1..39 : rien (la structure n'est pas encore rafraîchie).
        for _ in 0..39 {
            let ev = server_tick(&mut state, (0, 0, 0), &get, &[], &mobs, 384, &mut rng);
            assert!(ev.attack.is_none());
            assert!(ev.effects.is_empty());
        }
        // Tick 40 : activation + attaque 4 dégâts.
        let ev = server_tick(&mut state, (0, 0, 0), &get, &[], &mobs, 384, &mut rng);
        assert_eq!(ev.active_changed, Some(true));
        assert_eq!(ev.attack, Some((0, 4.0)));
        assert!(state.is_hunting);
        assert!(ev.sounds.iter().any(|s| s.sound == ConduitSound::Activate));
        assert!(ev.sounds.iter().any(|s| s.sound == ConduitSound::Attack));

        // Ticks 41..79 : pas de nouvelle attaque.
        for _ in 0..39 {
            let ev = server_tick(&mut state, (0, 0, 0), &get, &[], &mobs, 384, &mut rng);
            assert!(ev.attack.is_none());
        }
        // Tick 80 : attaque suivante.
        let ev = server_tick(&mut state, (0, 0, 0), &get, &[], &mobs, 384, &mut rng);
        assert_eq!(ev.attack, Some((0, 4.0)));
    }

    /// Filtres de cible : hors de l'eau, non hostile, mort ou hors portée.
    #[test]
    fn attack_filters_targets() {
        data();
        let frame = full_frame("prismarine");
        let get = world_with(&frame);
        let base = MobSample {
            position: [0.5, 0.0, 3.5],
            uuid: None,
            hostile: true,
            in_water_or_rain: true,
            alive: true,
        };
        let cases = [
            (MobSample { in_water_or_rain: false, ..base }, false),
            (MobSample { hostile: false, ..base }, false),
            (MobSample { alive: false, ..base }, false),
            (MobSample { position: [0.5, 0.0, 20.5], ..base }, false),
        ];
        for (mob, should_hit) in cases {
            let mut state = ConduitState::default();
            let mut rng = 3u32;
            let mut hit = false;
            for _ in 0..40 {
                let ev = server_tick(
                    &mut state,
                    (0, 0, 0),
                    &get,
                    &[],
                    &[mob],
                    384,
                    &mut rng,
                );
                hit |= ev.attack.is_some();
            }
            assert_eq!(hit, should_hit, "{mob:?}");
        }
        // Couronne de 41 blocs : actif mais pas de chasse.
        let mut frame41 = frame.clone();
        frame41.truncate(41);
        let get41 = world_with(&frame41);
        let mut state = ConduitState::default();
        let mut rng = 3u32;
        let mut hit = false;
        for _ in 0..40 {
            let ev = server_tick(&mut state, (0, 0, 0), &get41, &[], &[base], 384, &mut rng);
            hit |= ev.attack.is_some();
        }
        assert!(!state.is_hunting);
        assert!(!hit);
    }

    /// Effet appliqué au joueur dans l'eau et dans la portée seulement.
    #[test]
    fn applies_conduit_power_to_player_in_water() {
        data();
        let frame = full_frame("prismarine");
        let get = world_with(&frame);
        let mut state = ConduitState::default();
        let mut rng = 1u32;
        let inside = PlayerSample {
            position: [10.5, 0.0, 0.5],
            in_water_or_rain: true,
        };
        let dry = PlayerSample {
            in_water_or_rain: false,
            ..inside
        };
        let far = PlayerSample {
            position: [100.5, 0.0, 0.5],
            ..inside
        };
        let mut ev = TickEvents::default();
        for _ in 0..40 {
            ev = server_tick(
                &mut state,
                (0, 0, 0),
                &get,
                &[inside, dry, far],
                &[],
                384,
                &mut rng,
            );
        }
        assert_eq!(ev.effects.len(), 1);
        assert_eq!(ev.effects[0].id, "minecraft:conduit_power");
        assert_eq!(ev.effects[0].duration, 260);
    }

    /// Activation puis désactivation : les deux sons et l'état.
    #[test]
    fn activation_and_deactivation() {
        data();
        let frame = full_frame("prismarine");
        let active_get = world_with(&frame);
        let empty_get = world_with(&[]);
        let mut state = ConduitState::default();
        let mut rng = 9u32;
        let mut activation = None;
        for _ in 0..40 {
            activation = server_tick(
                &mut state,
                (0, 0, 0),
                &active_get,
                &[],
                &[],
                384,
                &mut rng,
            )
            .active_changed;
        }
        assert_eq!(activation, Some(true));
        assert!(state.is_active);
        assert!(state.active_rotation(0.0) == 0.0, "rotation serveur inchangée");

        // Bloc de couronne retiré -> tick 80 : désactivation.
        let mut deactivation = None;
        for _ in 0..40 {
            deactivation = server_tick(
                &mut state,
                (0, 0, 0),
                &empty_get,
                &[],
                &[],
                384,
                &mut rng,
            )
            .active_changed;
        }
        assert_eq!(deactivation, Some(false));
        assert!(!state.is_active);
        assert!(!state.is_hunting);
    }

    /// Déterminisme : même état initial + même graine → mêmes événements.
    #[test]
    fn server_tick_is_deterministic() {
        data();
        let frame = full_frame("prismarine");
        let get = world_with(&frame);
        let mobs = [
            MobSample {
                position: [0.5, 0.0, 2.5],
                uuid: Some([1, 2, 3, 4]),
                hostile: true,
                in_water_or_rain: true,
                alive: true,
            },
            MobSample {
                position: [1.5, 0.0, 2.5],
                uuid: None,
                hostile: true,
                in_water_or_rain: true,
                alive: true,
            },
        ];
        let run = || {
            let mut state = ConduitState::default();
            let mut rng = 123_456u32;
            let mut out = Vec::new();
            for _ in 0..200 {
                out.push(server_tick(
                    &mut state,
                    (0, 0, 0),
                    &get,
                    &[],
                    &mobs,
                    384,
                    &mut rng,
                ));
            }
            (out, state)
        };
        let (a, sa) = run();
        let (b, sb) = run();
        assert_eq!(a, b);
        assert_eq!(sa, sb);
        assert!(a.iter().any(|e| e.attack.is_some()));
    }

    /// NBT : seul `Target` est persisté (quatre entiers) ; l'état actif est
    /// recalculé.
    #[test]
    fn nbt_target_round_trip() {
        let mut state = ConduitState::default();
        state.destroy_target_uuid = Some([0x12345678, -2, 3, 4]);
        state.is_active = true;
        state.is_hunting = true;
        state.tick_count = 123;
        let mut data = std::collections::HashMap::new();
        save_data(&state, &mut data);
        let back = load_data(&data);
        assert_eq!(back.destroy_target_uuid, Some([0x12345678, -2, 3, 4]));
        assert!(!back.is_active, "Active n'est pas sauvegardé (Vanilla)");
        assert!(!back.is_hunting);
        assert_eq!(back.tick_count, 0);

        // UUID incomplet : ignoré.
        let mut partial = std::collections::HashMap::new();
        partial.insert("Target0".to_string(), 1);
        assert_eq!(load_data(&partial).destroy_target_uuid, None);
    }

    /// Rotation client : n'avance que si le conduit est actif.
    #[test]
    fn client_rotation_only_when_active() {
        let mut state = ConduitState::default();
        state.client_tick();
        assert_eq!(state.active_rotation, 0.0);
        state.is_active = true;
        state.client_tick();
        assert_eq!(state.active_rotation, 1.0);
        assert!((state.active_rotation(0.0) - -0.0375).abs() < 1e-6);
    }
}
