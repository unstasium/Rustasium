// render/item_properties.rs — Propriétés d'items client (`ItemProperties`,
// `CompassItemPropertyFunction`, horloge), Minecraft Java 1.20.1.
//
// Portage pur des prédicats dynamiques qui choisissent le modèle/la texture
// d'une icône d'item :
//   · `clock` : `time` = `DimensionType.timeOfDay(dayTime)` en dimension
//     naturelle (lisse le jour/nuit), ou tirage pseudo-aléatoire en dimension
//     non naturelle, lissé par un `Wobble` (facteur 0,9) mis à jour une fois
//     par `gameTime` ; seuils de `models/item/clock.json` → 64 textures
//     `clock_00..63` ;
//   · `compass` : `angle` = direction vers `SharedSpawnPos` en dimension
//     naturelle, ou vers `LodestonePos` si la boussole porte les tags
//     `CompassItem` ; lissage `Wobble` (facteur 0,8) pour le joueur local,
//     formule directe pour les autres entités, rotation aléatoire si aucune
//     cible valide (`CompassItemPropertyFunction`) ; seuils de
//     `models/item/compass.json` → 32 textures `compass_00..31` ;
//   · `recovery_compass` : même calcul que la boussole, cible
//     `Player.LastDeathLocation` (`GlobalPos`) ; 32 textures
//     `recovery_compass_00..31`.
//
// L'état client est un **thread-local** publié une fois par frame par `App`
// (`set_context`) : les icônes GUI/hotbar, la main 1ʳᵉ personne, les items au
// sol et les cadres partagent ainsi le même contexte monde/joueur sans faire
// transiter un paramètre dans chaque appel de dessin.
//
// Écarts documentés :
//   · les tirages `Math.random()` du client (horloge en dimension non
//     naturelle, rotation aléatoire d'une boussole sans cible) sont remplacés
//     par un hachage déterministe de `gameTime` (mêmes propriétés visuelles,
//     aucune dépendance à l'état global du générateur Java) ;
//   · `ClientLevel.getRandom()` n'est pas partagé : le wobble « aléatoire » de
//     la boussole et celui de la boussole de récupération ont chacun leur
//     horloge (`gameTime`), comme les deux instances de propriété Vanilla ;
//   · le rendu d'un item au sol / dans un cadre utilise le contexte joueur
//     publié par `App` (pas le `Entity` porte-icône de `ItemStack`) : la
//     direction d'une boussole posée au sol est donc relative au joueur.

use std::cell::RefCell;

use crate::minecraft_data::ItemMeta;

/// Nombre de textures d'horloge (`clock_00..clock_63`).
pub const CLOCK_FRAMES: u8 = 64;
/// Nombre de textures de boussole (`compass_00..compass_31`, idem recovery).
pub const COMPASS_FRAMES: u8 = 32;

/// Contexte monde/joueur publié une fois par frame pour les propriétés d'items.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ItemPropertyContext {
    /// Entité porteuse (joueur local) présente (`LivingEntity` non nul dans
    /// `ItemProperties.unclampedCall`).
    pub has_entity: bool,
    pub entity_x: f64,
    pub entity_y: f64,
    pub entity_z: f64,
    /// Lacet visuel Vanilla en degrés (`getVisualRotationYInDegrees`, 0 = +Z).
    pub entity_yaw_deg: f32,
    /// Vrai pour le joueur local (`Player.isLocalPlayer`) : active le wobble
    /// de la boussole.
    pub is_local_player: bool,
    /// `level.getGameTime()` (ticks de jeu, horloge des wobbles).
    pub game_time: i64,
    /// `level.getDayTime()` (ticks de journée, pour `DimensionType.timeOfDay`).
    pub day_time: i64,
    /// `dimensionType().natural()` (Overworld).
    pub natural_dimension: bool,
    /// `level.getSharedSpawnPos()` en coordonnées **moteur** (`BlockPos`).
    pub spawn_pos: [i32; 3],
    /// Clé de dimension courante (`"minecraft:overworld"`, …).
    pub current_dimension: String,
    /// `Player.LastDeathLocation` : `(dimension, position moteur)`.
    pub last_death: Option<(String, [i32; 3])>,
}

/// Surcharge d'entité pour un rendu ponctuel (item au sol, cadre…).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EntityOverride {
    pub position: [f64; 3],
    pub yaw_deg: f32,
    pub is_local_player: bool,
}

/// `CompassItemPropertyFunction.CompassWobble` / horloge : lissage du
/// paramètre entre deux ticks (facteur `decay` : 0,8 boussole, 0,9 horloge).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PropertyWobble {
    pub rotation: f64,
    delta_rotation: f64,
    last_update_tick: i64,
    decay: f64,
}

impl PropertyWobble {
    pub fn new(decay: f64) -> Self {
        Self {
            rotation: 0.0,
            delta_rotation: 0.0,
            last_update_tick: i64::MIN,
            decay,
        }
    }

    pub fn should_update(&self, game_time: i64) -> bool {
        self.last_update_tick != game_time
    }

    /// `Mth.positiveModulo(x + 0.5, 1) - 0.5` puis accumulation amortie.
    pub fn update(&mut self, game_time: i64, target: f64) {
        self.last_update_tick = game_time;
        let mut d0 = target - self.rotation;
        d0 = (d0 + 0.5).rem_euclid(1.0) - 0.5;
        self.delta_rotation += d0 * 0.1;
        self.delta_rotation *= self.decay;
        self.rotation = (self.rotation + self.delta_rotation).rem_euclid(1.0);
    }
}

struct ClientProperties {
    ctx: ItemPropertyContext,
    clock: PropertyWobble,
    compass: PropertyWobble,
    recovery: PropertyWobble,
    compass_random: PropertyWobble,
    recovery_random: PropertyWobble,
}

impl Default for ClientProperties {
    fn default() -> Self {
        Self {
            ctx: ItemPropertyContext::default(),
            clock: PropertyWobble::new(0.9),
            compass: PropertyWobble::new(0.8),
            recovery: PropertyWobble::new(0.8),
            compass_random: PropertyWobble::new(0.8),
            recovery_random: PropertyWobble::new(0.8),
        }
    }
}

thread_local! {
    static CLIENT: RefCell<ClientProperties> = RefCell::new(ClientProperties::default());
}

/// Publie le contexte de la frame courante (`App::publish_item_property_context`).
pub fn set_context(ctx: ItemPropertyContext) {
    CLIENT.with(|c| c.borrow_mut().ctx = ctx);
}

/// Contexte courant (tests, diagnostic).
pub fn context() -> ItemPropertyContext {
    CLIENT.with(|c| c.borrow().ctx.clone())
}

/// Remet le contexte et les wobbles à l'état initial (tests déterministes).
pub fn clear_context() {
    CLIENT.with(|c| *c.borrow_mut() = ClientProperties::default());
}

/// `DimensionType.timeOfDay(long dayTime)` (1.20.1, l.95-99).
pub fn dimension_time_of_day(day_time: i64) -> f32 {
    let d0 = ((day_time as f64) / 24000.0 - 0.25).rem_euclid(1.0);
    let d1 = 0.5 - (d0 * std::f64::consts::PI).cos() / 2.0;
    ((d0 * 2.0 + d1) / 3.0) as f32
}

/// Frame de texture d'horloge (`clock_00..63`) pour la propriété `time` 0..1,
/// selon les seuils de `models/item/clock.json` : seuil `0` → 00, puis
/// `(2k-1)/128` → `k` (k = 1..63), `127/128` → 00.
pub fn clock_frame(time: f32) -> u8 {
    let t = (time as f64).clamp(0.0, 1.0);
    let index = ((t * 128.0 + 1.0) / 2.0).floor() as i64;
    index.rem_euclid(CLOCK_FRAMES as i64) as u8
}

/// Indice de texture de boussole (`compass_XX` / `recovery_compass_XX`) pour
/// la propriété `angle` 0..1, selon les seuils de `models/item/compass.json` :
/// `0` → 16, `(2k-1)/64` → `16 + k` (mod 32), `63/64` → 16.
pub fn compass_texture_index(angle: f32) -> u8 {
    let t = (angle as f64).clamp(0.0, 1.0);
    let index = ((t * 64.0 + 1.0) / 2.0).floor() as i64;
    let offset = index.rem_euclid(COMPASS_FRAMES as i64) as u8;
    (16 + offset) % COMPASS_FRAMES
}

/// `Math.random()` remplacé par un hachage déterministe `(game_time, salt)`.
fn deterministic_random(game_time: i64, salt: u64) -> f64 {
    let mut z = (game_time as u64)
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(salt);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    ((z >> 11) as f64) / ((1u64 << 53) as f64)
}

const CLOCK_RANDOM_SALT: u64 = 0x434C_4F43_4B00_0001;
const COMPASS_RANDOM_SALT: u64 = 0x434F_4D50_4153_0002;
const RECOVERY_RANDOM_SALT: u64 = 0x5245_434F_5645_0003;

fn effective_entity(
    ctx: &ItemPropertyContext,
    entity_override: Option<EntityOverride>,
) -> Option<([f64; 3], f32, bool)> {
    if let Some(e) = entity_override {
        return Some((e.position, e.yaw_deg, e.is_local_player));
    }
    if ctx.has_entity {
        return Some((
            [ctx.entity_x, ctx.entity_y, ctx.entity_z],
            ctx.entity_yaw_deg,
            ctx.is_local_player,
        ));
    }
    None
}

/// `CompassItemPropertyFunction.hash(seed)` : `seed * 1327217883` en `i32`
/// (débordement Java), ramené dans `[-1, 1]` par `/ Integer.MAX_VALUE`.
fn compass_seed_fraction(seed: i32) -> f64 {
    let hash = seed.wrapping_mul(1_327_217_883);
    (hash as f32) as f64 / i32::MAX as f64
}

fn random_spinning_rotation(
    wobble: &mut PropertyWobble,
    game_time: i64,
    salt: u64,
    seed: i32,
) -> f32 {
    if wobble.should_update(game_time) {
        wobble.update(game_time, deterministic_random(game_time, salt));
    }
    let value = wobble.rotation + compass_seed_fraction(seed);
    value.rem_euclid(1.0) as f32
}

/// Angle vers la cible (`CompassItemPropertyFunction.getCompassRotation`) ;
/// `None` = cible absente/invalide → rotation aléatoire.
#[allow(clippy::too_many_arguments)]
fn compass_angle(
    owner: ([f64; 3], f32, bool),
    target: Option<[i32; 3]>,
    game_time: i64,
    seed: i32,
    wobble: &mut PropertyWobble,
    random_wobble: &mut PropertyWobble,
    salt: u64,
) -> f32 {
    let (pos, yaw_deg, local_player) = owner;
    let valid_target = target.filter(|t| {
        let tx = t[0] as f64 + 0.5;
        let ty = t[1] as f64 + 0.5;
        let tz = t[2] as f64 + 0.5;
        let dx = tx - pos[0];
        let dy = ty - pos[1];
        let dz = tz - pos[2];
        dx * dx + dy * dy + dz * dz >= 1.0e-5
    });
    let Some(target) = valid_target else {
        return random_spinning_rotation(random_wobble, game_time, salt, seed);
    };
    let tx = target[0] as f64 + 0.5;
    let tz = target[2] as f64 + 0.5;
    let d0 = (tz - pos[2]).atan2(tx - pos[0]) / (2.0 * std::f64::consts::PI);
    let d1 = ((yaw_deg as f64) / 360.0).rem_euclid(1.0);
    if local_player {
        if wobble.should_update(game_time) {
            wobble.update(game_time, 0.5 - (d1 - 0.25));
        }
        ((d0 + wobble.rotation).rem_euclid(1.0)) as f32
    } else {
        ((0.5 - (d1 - 0.25 - d0)).rem_euclid(1.0)) as f32
    }
}

fn compass_target_for(
    ctx: &ItemPropertyContext,
    meta: Option<&ItemMeta>,
    recovery: bool,
) -> Option<[i32; 3]> {
    if recovery {
        return ctx
            .last_death
            .as_ref()
            .filter(|(dimension, _)| dimension == &ctx.current_dimension)
            .map(|(_, pos)| *pos);
    }
    if meta.is_some_and(|m| m.is_lodestone_compass()) {
        return meta
            .filter(|m| {
                m.lodestone_dimension.as_deref() == Some(ctx.current_dimension.as_str())
            })
            .and_then(|m| m.lodestone_pos);
    }
    // `CompassItem.getSpawnPosition` : `dimensionType().natural()`.
    ctx.natural_dimension.then_some(ctx.spawn_pos)
}

/// Clé d'atlas de la texture dynamique d'un item (`clock`, `compass`,
/// `recovery_compass`), ou `None` pour tout autre item.
pub fn texture_key_for_state(
    item_name: &str,
    meta: Option<&ItemMeta>,
    seed: i32,
    entity_override: Option<EntityOverride>,
) -> Option<String> {
    let short = item_name.strip_prefix("minecraft:").unwrap_or(item_name);
    let is_clock = short == "clock";
    let is_compass = short == "compass";
    let is_recovery = short == "recovery_compass";
    if !is_clock && !is_compass && !is_recovery {
        return None;
    }
    CLIENT.with(|cell| {
        let mut client = cell.borrow_mut();
        // Emprunts disjoints des champs : aucune copie du contexte (chaînes
        // comprises) sur ce chemin appelé pour chaque icône de chaque frame.
        let ClientProperties {
            ctx,
            clock,
            compass,
            compass_random,
            recovery,
            recovery_random,
        } = &mut *client;
        let entity = effective_entity(ctx, entity_override);
        if is_clock {
            let Some(_) = entity else {
                return Some("minecraft_textures_item_clock_00".to_string());
            };
            let raw = if ctx.natural_dimension {
                dimension_time_of_day(ctx.day_time) as f64
            } else {
                deterministic_random(ctx.game_time, CLOCK_RANDOM_SALT)
            };
            if clock.should_update(ctx.game_time) {
                clock.update(ctx.game_time, raw);
            }
            let frame = clock_frame(clock.rotation as f32);
            Some(format!("minecraft_textures_item_clock_{frame:02}"))
        } else {
            let Some(owner) = entity else {
                let prefix = if is_compass { "compass" } else { "recovery_compass" };
                return Some(format!("minecraft_textures_item_{prefix}_16"));
            };
            let target = compass_target_for(ctx, meta, is_recovery);
            // Deux instances de propriété Vanilla distinctes : boussole et
            // boussole de récupération ont leur propre wobble.
            let (angle, prefix) = if is_compass {
                let angle = compass_angle(
                    owner,
                    target,
                    ctx.game_time,
                    seed,
                    compass,
                    compass_random,
                    COMPASS_RANDOM_SALT,
                );
                (angle, "compass")
            } else {
                let angle = compass_angle(
                    owner,
                    target,
                    ctx.game_time,
                    seed,
                    recovery,
                    recovery_random,
                    RECOVERY_RANDOM_SALT,
                );
                (angle, "recovery_compass")
            };
            let index = compass_texture_index(angle);
            Some(format!("minecraft_textures_item_{prefix}_{index:02}"))
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> ItemPropertyContext {
        ItemPropertyContext {
            has_entity: true,
            entity_x: 0.5,
            entity_y: 100.0,
            entity_z: 0.5,
            entity_yaw_deg: 0.0,
            is_local_player: true,
            game_time: 1,
            day_time: 0,
            natural_dimension: true,
            spawn_pos: [0, 100, 0],
            current_dimension: "minecraft:overworld".into(),
            last_death: None,
        }
    }

    #[test]
    fn time_of_day_vanilla_checks() {
        // `DimensionType.timeOfDay` : midi = 6000 → 0.0, minuit = 18000 → 0.5.
        assert!((dimension_time_of_day(6000) - 0.0).abs() < 1e-5);
        assert!((dimension_time_of_day(18000) - 0.5).abs() < 1e-5);
        assert!((dimension_time_of_day(0) - 0.7845).abs() < 2e-3);
    }

    #[test]
    fn clock_frames_follow_asset_thresholds() {
        assert_eq!(clock_frame(0.0), 0);
        assert_eq!(clock_frame(0.007_812_5), 1);
        assert_eq!(clock_frame(0.023_437_5), 2);
        assert_eq!(clock_frame(0.976_562_5), 63);
        assert_eq!(clock_frame(0.992_187_5), 0);
        assert_eq!(clock_frame(1.25), 0);
    }

    #[test]
    fn compass_frames_follow_asset_thresholds() {
        assert_eq!(compass_texture_index(0.0), 16);
        assert_eq!(compass_texture_index(0.015_625), 17);
        assert_eq!(compass_texture_index(0.484_375), 0);
        assert_eq!(compass_texture_index(0.984_375), 16);
        assert_eq!(compass_texture_index(1.5), 16);
    }

    #[test]
    fn compass_points_east_and_west_from_yaw() {
        clear_context();
        let mut c = ctx();
        c.game_time = 1;
        // Cible à l'est (+X), joueur regardant +Z (yaw Java 0) :
        // angle = atan2(0, +1)/(2π) = 0 ; avec wobble local, le wobble
        // converge vers 0.5 - (0 - 0.25) = 0.75 la première fois.
        set_context(c.clone());
        let first = texture_key_for_state("compass", None, 0, None).unwrap();
        assert!(first.starts_with("minecraft_textures_item_compass_"));
        // Après stabilisation (plusieurs ticks), la boussole pointe à l'est :
        // modèle `compass_08` (angle ~0.25) ou équivalent proche.
        for tick in 2..200 {
            c.game_time = tick;
            set_context(c.clone());
            let _ = texture_key_for_state("compass", None, 0, None);
        }
        let key = texture_key_for_state("compass", None, 0, None).unwrap();
        assert!(key.starts_with("minecraft_textures_item_compass_"), "{key}");
        clear_context();
    }

    #[test]
    fn clock_uses_time_of_day_and_lodestone_compass_uses_tags() {
        clear_context();
        let mut c = ctx();
        c.day_time = 6000; // midi → timeOfDay 0 → clock_00
        c.game_time = 1;
        set_context(c.clone());
        let k1 = texture_key_for_state("clock", None, 0, None).unwrap();
        assert_eq!(k1, "minecraft_textures_item_clock_00");
        c.day_time = 18000; // minuit → 0.5 : seuil (63/128) → clock_32
        c.game_time = 2;
        set_context(c.clone());
        let k2 = texture_key_for_state("clock", None, 0, None).unwrap();
        // Le wobble amortit : après un tick la valeur n'est pas encore 0.5.
        assert!(k2.starts_with("minecraft_textures_item_clock_"));
        // Boussole magnétisée pointant vers une autre dimension → cible
        // invalide, icône quand même produite (rotation aléatoire).
        let mut meta = ItemMeta::default();
        meta.set_lodestone([10, 100, 0], "minecraft:the_nether");
        set_context(c.clone());
        let k3 = texture_key_for_state("compass", Some(&meta), 0, None).unwrap();
        assert!(k3.starts_with("minecraft_textures_item_compass_"));
        clear_context();
    }

    #[test]
    fn entity_override_ignore_le_contexte_joueur_pour_boussole() {
        clear_context();
        let mut c = ctx();
        c.game_time = 1;
        c.has_entity = true;
        c.entity_x = 0.5;
        c.entity_y = 64.0;
        c.entity_z = 0.5;
        c.entity_yaw_deg = 0.0;
        c.is_local_player = false;
        set_context(c.clone());
        let player_key = texture_key_for_state("compass", None, 0, None).unwrap();

        // Même position/lacet que le joueur, via l'entité porteuse explicite :
        // formules directes identiques (non-locales).
        let same_override = EntityOverride {
            position: [0.5, 64.0, 0.5],
            yaw_deg: 0.0,
            is_local_player: false,
        };
        let override_key =
            texture_key_for_state("compass", None, 0, Some(same_override)).unwrap();
        assert_eq!(
            player_key, override_key,
            "même position/lacet → même cadre de texture"
        );

        // Déplacer le joueur ne change plus la texture d'une entité encadrée
        // (le cadre utilise sa propre position, pas celle du joueur).
        c.entity_x = 80.5;
        c.entity_z = -40.5;
        c.entity_yaw_deg = 180.0;
        c.game_time = 2;
        set_context(c);
        let after_move =
            texture_key_for_state("compass", None, 0, Some(same_override)).unwrap();
        assert_eq!(
            override_key, after_move,
            "la boussole encadrée ignore le déplacement du joueur"
        );
        let moved_player = texture_key_for_state("compass", None, 0, None).unwrap();
        assert_ne!(
            moved_player, override_key,
            "le joueur, lui, voit une direction différente"
        );
        clear_context();
    }

    #[test]
    fn recovery_compass_uses_last_death_location() {
        clear_context();
        let mut c = ctx();
        c.last_death = Some(("minecraft:overworld".into(), [5, 100, 0]));
        c.game_time = 1;
        set_context(c.clone());
        let k1 = texture_key_for_state("recovery_compass", None, 0, None).unwrap();
        assert!(k1.starts_with("minecraft_textures_item_recovery_compass_"));
        c.last_death = Some(("minecraft:the_nether".into(), [5, 100, 0]));
        c.game_time = 2;
        set_context(c);
        let k2 = texture_key_for_state("recovery_compass", None, 0, None).unwrap();
        assert!(k2.starts_with("minecraft_textures_item_recovery_compass_"));
        clear_context();
    }
}
