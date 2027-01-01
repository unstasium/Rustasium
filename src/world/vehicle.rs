// world/vehicle.rs - Bateaux et wagonnets (mécanique pure, sans rendu/UI).
//
// Module volontairement **autonome** : il ne touche ni à la sauvegarde, ni à
// l'inventaire joueur, ni au rendu. L'application l'appellera à 20 Hz avec le
// [`World`] courant et consommera les [`VehicleEvent`] pour le son, les
// particules, l'ouverture de coffre, l'explosion, etc.
//
// ## Bateaux
//
// - flottabilité : dans l'eau, la coque est rappelée vers la surface libre
//   (ressort + amortissement), sans gravité ; la vitesse verticale est bornée ;
// - traînée : forte dans l'eau, friction de sol plus forte sur terre ;
// - propulsion : [`Boat::paddle`] applique une accélération le long du lacet
//   (`yaw`, convention du joueur : 0° = +Z, 90° = +X) ;
// - deux sièges (`passengers[0..2]`, ids d'entité fournis par l'appelant).
//
// ## Wagonnets
//
// - détection du rail sous le wagonnet (`rail`, `powered_rail`,
//   `detector_rail`, `activator_rail`) via `world::block` ;
// - alignement sur l'axe du rail et accélération sur rail propulsé alimenté ;
// - rails détecteur/activateur alimentés → [`VehicleEvent::Activate`] ;
// - friction de rail, gravité hors rail, aucun panic si le rail manque ;
// - inventaire (coffre 27, four 3, entonnoir 5) : [`Minecart::insert_item`] /
//   [`Minecart::extract_item`], hook pour l'intégration.
//
// Les constantes sont exprimées en **blocs par tick** (20 ticks/s), comme le
// reste de la physique du moteur.
//
// Physique : `Boat.tick` suit désormais l'ordre Vanilla 1.20.1
// (`getStatus` → `floatBoat` → `controlBoat` → `move`) avec `waterLevel`,
// `getWaterLevelAbove`, `getGroundFriction`, `isUnderwater`, la gravité
// `-0.04`, l'amortissement `0.9` (eau) / `0.45` (sous l'eau) / `0.05` (air)
// et la poussée d'immersion `d2 × 0.06153846016296973 × 0.75`. Les wagonnets
// suivent `getMaxSpeed` (8/20, 4/20 dans l'eau), `applyNaturalSlowdown`
// (0.997/0.96, ×0.95 dans l'eau), `moveAlongTrack` (+0.06 propulsé, arrêt
// sous 0.03, ×0.5 non alimenté, facteur 0.75 monté) et `comeOffTrack`
// (clamp 0.4, ×0.5 au sol, ×0.95 en l'air). Le rayon TNT est
// `4.0 + rand × 1.5 × min(√v², 5.0)` (`MinecartTNT.explode`).
//
// [`Boat::paddle`] et les constantes `BOAT_PADDLE_*` restent un helper de
// haut niveau (non utilisé par `Boat::tick`).
//
// Wagonnets spéciaux (1.20.1) :
//   · `MinecartSpawner` : état `BaseSpawner` porté par `Minecart::spawner`
//     (`SpawnerState`), tické par l'application sur la position bloc du
//     wagonnet (`BaseSpawner.serverTick`, même validation de vague que les
//     blocs) ; le délai reprend si au moins un mob est né ;
//   · `MinecartCommandBlock` : `BaseCommandBlock` porté par
//     `Minecart::command_block` (`CommandBlockData`) ; sur rail activateur
//     alimenté, `activateMinecart` déclenche `performCommand` après un
//     cooldown de 4 ticks (`tickCount - lastActivated >= 4`), met la commande
//     en file dans `World::pending_commands` (`CommandSource::
//     MinecartCommandBlock(id)`), et le retour met à jour `successCount`,
//     `lastSuccess`, `executions` et `lastOutput` du wagonnet ;
//   · `MinecartCommandBlock.interact` → `BaseCommandBlock.usedBy` : clic droit
//     en créatif/op ouvre `MinecartCommandBlockEditScreen` (`app::mobs::
//     interact_nearest_command_block_minecart` →
//     `App::open_minecart_command_block_editor`), commande + `TrackOutput`
//     seulement ; `SpawnData`/les entités NBT personnalisées au-delà de
//     l'id sont approchées par `MobKind` (comme les blocs `mob_spawner`) ; le
//     wagonnet-générateur n'a pas la rotation cliente d'entité affichée du
//     `SpawnerRenderer` (le bloc `spawner` de display est rendu par
//     `render::entity::vehicle`) ; `onlyOpCanSetNbt` n'est pas vérifié.
//
// Dégâts des véhicules (`Boat.hurt` / `AbstractMinecart.hurt`) : `hurt_time`
// (10 ticks), `hurt_dir` (inversé à chaque coup), `damage` (+= dégâts × 10,
// décroît de 1/tick) ; destruction au-delà de 40 (ou en créatif pour un
// joueur en `instabuild`). Les drops et la destruction des entités vivent
// dans `app::gameplay` (accès au monde/aux items/inventaires).

use cgmath::{InnerSpace, Vector3};

use crate::inventory::ItemStack;
use crate::world::chunk::{BLOCK_AIR, BLOCK_WATER};
use crate::world::world::World;

// ── Bateau : constantes `Boat.floatBoat` / `Boat.getStatus` ─────────────────
//
// Le bateau Vanilla n'a **pas** de vitesse maximale ni de ressort de
// flottabilité : `floatBoat` applique une gravité `-0.04` et une poussée
// proportionnelle à l'enfoncement, amortie par `invFriction`. Les constantes
// ci-dessous sont celles de `Boat.java` (1.20.1).
/// Largeur de l'AABB d'un bateau (`EntityType.BOAT.sized(1.375F, 0.5625F)`).
pub const BOAT_WIDTH: f32 = 1.375;
/// Hauteur de l'AABB d'un bateau (`EntityType.BOAT`).
pub const BOAT_HEIGHT: f32 = 0.5625;
/// Gravité de `floatBoat` : `d1 = isNoGravity() ? 0 : -0.04F`.
pub const BOAT_GRAVITY: f64 = -0.04;
/// `Boat.floatBoat` : poussée d'immersion `d2 * 0.06153846016296973`, puis
/// `* 0.75` sur la vitesse verticale (`Boat.java:605-608`).
pub const BOAT_BUOYANCY_FACTOR: f64 = 0.061_538_460_162_969_73;
/// `Boat.floatBoat` : multiplicateur vertical quand le bateau est immergé.
pub const BOAT_BUOYANCY_DAMPING: f64 = 0.75;
/// `Boat.floatBoat` : `invFriction = 0.9` dans l'eau (`Boat.java:586`).
pub const BOAT_WATER_FRICTION: f32 = 0.9;
/// `Boat.floatBoat` : `invFriction = 0.45` sous l'eau (`Boat.java:592`).
pub const BOAT_UNDERWATER_FRICTION: f32 = 0.45;
/// `Boat.floatBoat` : `d1 = -7.0E-4` sous un courant (`Boat.java:588`).
pub const BOAT_UNDER_FLOWING_GRAVITY: f64 = -7.0e-4;
/// `Boat.floatBoat` : `invFriction` par défaut (`0.05F`, `Boat.java:576`).
pub const BOAT_AIR_FRICTION: f32 = 0.05;
/// `Boat.floatBoat` : `d2 = 0.01` sous l'eau (`Boat.java:591`).
pub const BOAT_UNDERWATER_BUOYANCY: f64 = 0.01;
/// `Boat.clampRotation` : écart de lacet maximal du passager (`Boat.java:715`).
pub const BOAT_PASSENGER_MAX_YAW: f32 = 105.0;
/// `Boat.getWaterLevelAbove` / entrée dans l'eau : `+0.101`
/// (`Boat.java:579`).
pub const BOAT_WATER_ENTRY_OFFSET: f64 = 0.101;

/// Anciennes constantes de l'approximation locale, conservées pour
/// [`Boat::paddle`] (helper de haut niveau hors `tick`, non Vanilla).
pub const BOAT_MAX_VERTICAL_SPEED: f32 = 0.2;
/// Accélération d'un coup de pagaie (blocs/tick²).
pub const BOAT_PADDLE_ACCEL: f32 = 0.04;
/// Vitesse horizontale maximale d'un bateau (blocs/tick).
pub const BOAT_MAX_SPEED: f32 = 0.45;
/// Vitesse de rotation maximale (degrés/tick) pour une entrée de barre à 1.
pub const BOAT_TURN_RATE: f32 = 8.0;
/// Traînée horizontale dans l'eau (multiplicateur par tick).
pub const BOAT_WATER_DRAG: f32 = 0.90;
/// Friction horizontale sur terre (multiplicateur par tick).
pub const BOAT_LAND_FRICTION: f32 = 0.60;
/// Gravité appliquée hors de l'eau (blocs/tick²) — utilisée par les chevaux.
pub const GRAVITY: f32 = 0.08;

/// `EntityType.MINECART.sized(0.98F, 0.7F)` : largeur du wagonnet.
pub const MINECART_WIDTH: f32 = 0.98;
/// Hauteur de l'AABB d'un wagonnet (`0.7F`).
pub const MINECART_HEIGHT: f32 = 0.7;

/// Accélération d'un rail propulsé alimenté (`AbstractMinecart.moveAlongTrack`,
/// `AbstractMinecart.java:511-516` : `0.06` ajouté à la vitesse horizontale).
pub const MINECART_POWERED_ACCEL: f32 = 0.06;
/// `AbstractMinecart.getMaxSpeed()` hors eau : `8.0 / 20.0`
/// (`AbstractMinecart.java:364`).
pub const MINECART_MAX_SPEED: f32 = 0.40;
/// `AbstractMinecart.getMaxSpeed()` dans l'eau : `4.0 / 20.0`.
pub const MINECART_MAX_SPEED_WATER: f32 = 0.20;
/// `AbstractMinecart.applyNaturalSlowdown` : `0.997` quand un passager est à
/// bord, `0.96` sinon (appliqué chaque tick sur rail).
pub const MINECART_VEHICLE_FRICTION: f32 = 0.997;
/// `AbstractMinecart.applyNaturalSlowdown` sans passager.
pub const MINECART_EMPTY_FRICTION: f32 = 0.96;
/// `AbstractMinecart.applyNaturalSlowdown` dans l'eau : `× 0.95`
/// (`AbstractMinecart.java:557-559`).
pub const MINECART_WATER_SLOWDOWN: f32 = 0.95;
/// `AbstractMinecart.moveAlongTrack` : un rail propulsé **non** alimenté
/// annule la vitesse sous `0.03`, sinon la divise par deux
/// (`AbstractMinecart.java:451-458`). (Il n'existe **pas** de constante `0.98`
/// de friction de rail en 1.20.1.)
pub const MINECART_UNPOWERED_STOP: f32 = 0.03;
/// `AbstractMinecart.moveAlongTrack` : multiplicateur de freinage du rail non
/// alimenté.
pub const MINECART_UNPOWERED_BRAKE: f32 = 0.50;
/// `AbstractMinecart.moveAlongTrack` : `d24 = isVehicle() ? 0.75 : 1.0`
/// appliqué au déplacement (`AbstractMinecart.java:480`).
pub const MINECART_RIDDEN_MOVE_FACTOR: f32 = 0.75;
/// `AbstractMinecart.moveAlongTrack` : impulsion des rails en pente
/// (`d3 = 0.0078125`, `AbstractMinecart.java:399`).
pub const MINECART_ASCENDING_IMPULSE: f32 = 0.007_812_5;
/// `AbstractMinecart.moveAlongTrack` : au-delà de cette vitesse horizontale
/// le wagonnet est projeté vers la sortie du rail (`d8 = min(2.0, ...)` est
/// appliqué ensuite, `AbstractMinecart.java:437-438`).
pub const MINECART_TRACK_MAX_ALIGN_SPEED: f32 = 2.0;
/// `AbstractMinecart.comeOffTrack` : multiplicateur au sol (`0.5`).
pub const MINECART_GROUND_FRICTION: f32 = 0.50;
/// `AbstractMinecart.comeOffTrack` : multiplicateur en l'air (`0.95`).
pub const MINECART_AIR_FRICTION: f32 = 0.95;
/// `AbstractMinecart.comeOffTrack` : clamp de la vitesse hors rail.
pub const MINECART_COME_OFF_CLAMP: f32 = 0.40;
/// `MinecartFurnace` : ticks de carburant ajoutés par charbon/charbon de bois
/// (`MinecartFurnace.java:114` : `this.fuel += 3600`).
pub const FURNACE_FUEL_PER_COAL: i32 = 3600;
/// `MinecartFurnace.interact` : plafond d'ajout (`fuel + 3600 <= 32000`).
pub const FURNACE_FUEL_MAX_ADD: i32 = 32_000;
/// `MinecartFurnace.getMaxSpeed()` hors eau : `4.0 / 20.0`
/// (`MinecartFurnace.java:70`).
pub const FURNACE_MAX_SPEED: f32 = 0.20;
/// `MinecartFurnace.getMaxSpeed()` dans l'eau : `3.0 / 20.0`.
pub const FURNACE_MAX_SPEED_WATER: f32 = 0.15;
/// `MinecartFurnace` : dénominateur du tirage de fumée (`nextInt(4) == 0`).
pub const FURNACE_SMOKE_DENOMINATOR: u32 = 4;
/// `MinecartTNT` : seuil de vitesse horizontale au carré qui déclenche
/// l'explosion à l'impact (`MinecartTNT.java:57`).
pub const MINECART_TNT_IMPACT_SPEED_SQR: f32 = 0.01;
/// Durée d'amorçage d'un wagonnet de TNT activé (`MinecartTNT.primeFuse`,
/// `MinecartTNT.java:135-136`).
pub const MINECART_TNT_FUSE: u8 = 80;
/// `MinecartTNT.explode` : base du rayon (`4.0 + rand * 1.5 * d0`,
/// `MinecartTNT.java:104`).
pub const MINECART_TNT_RADIUS_BASE: f32 = 4.0;
/// `MinecartTNT.explode` : facteur aléatoire (`1.5`).
pub const MINECART_TNT_RADIUS_RANDOM: f32 = 1.5;
/// `MinecartTNT.explode` : vitesse horizontale (racine) plafonnée à `5.0`.
pub const MINECART_TNT_RADIUS_MAX_SPEED: f32 = 5.0;

/// `HoneyBlock.maybeDoSlideEffects` : deux tirages `nextInt(5)` (son puis
/// particules), consommés par le PRNG fourni.
pub fn honey_slide_rolls(rng: &mut u32) -> (bool, bool) {
    let sound_roll = crate::entity::rand_int(rng, 5);
    let particle_roll = crate::entity::rand_int(rng, 5);
    crate::world::block::environment::honey_slide_effect_rolls(sound_roll, particle_roll)
}

/// `MinecartTNT.explode` (`MinecartTNT.java:97-106`) : rayon Vanilla
/// `4.0 + random.nextDouble() * 1.5 * min(sqrt(vitesse²), 5.0)`.
///
/// `speed_sqr` est `getDeltaMovement().horizontalDistanceSqr()` au moment de
/// l'explosion (mèche ou impact). `rng` est le PRNG d'entité (xorshift, même
/// convention que le reste du moteur) : même graine ⇒ même rayon.
pub fn tnt_explosion_radius(speed_sqr: f32, rng: &mut u32) -> f32 {
    let mut d0 = (speed_sqr.max(0.0)).sqrt();
    if d0 > MINECART_TNT_RADIUS_MAX_SPEED {
        d0 = MINECART_TNT_RADIUS_MAX_SPEED;
    }
    MINECART_TNT_RADIUS_BASE + crate::entity::rand01(rng) * MINECART_TNT_RADIUS_RANDOM * d0
}

/// Identifiant de passager (id d'entité fourni par l'application).
pub type PassengerId = u32;

// ── Cavalier : offsets et constantes Vanilla ────────────────────────────────
//
// `Entity.positionRider` place le passager à
// `vehicle.getY() + vehicle.getPassengersRidingOffset() + player.getMyRidingOffset()`
// (`Entity.java:1842-1845`). `Player.getMyRidingOffset()` vaut **−0.35**
// (`Player.java:983-985`) pour toutes les montures.
/// `Player.getMyRidingOffset()` (`Player.java:983`).
pub const PLAYER_MY_RIDING_OFFSET: f32 = -0.35;

/// `Boat.getPassengersRidingOffset()` : −0.1, **0.25** pour un radeau en
/// bambou (`Boat.java:143-145`).
pub fn boat_riding_offset(bamboo: bool) -> f32 {
    if bamboo {
        0.25
    } else {
        -0.1
    }
}

// ── Cheval (`AbstractHorse`) ─────────────────────────────────────────────────
/// `Attributes.MOVEMENT_SPEED` de base d'un cheval (`AbstractHorse.java:407`).
pub const HORSE_MOVEMENT_SPEED: f32 = 0.225;
/// `Attributes.JUMP_STRENGTH` par défaut (`Attributes.java:19`) ; un cheval
/// généré en tire une valeur `0.4 + 0.2·r1 + 0.2·r2 + 0.2·r3` (0.4..1.0),
/// mais le moteur garde la valeur d'attribut par défaut (écart documenté).
pub const HORSE_JUMP_STRENGTH: f32 = 0.7;
/// `AbstractHorse.BACKWARDS_MOVE_SPEED_FACTOR` (`AbstractHorse.java:102`).
pub const HORSE_BACKWARDS_FACTOR: f32 = 0.25;
/// `AbstractHorse.SIDEWAYS_MOVE_SPEED_FACTOR` (`AbstractHorse.java:103`).
pub const HORSE_SIDEWAYS_FACTOR: f32 = 0.5;
/// `getPassengersRidingOffset()` d'un cheval : hauteur de l'AABB × 0.75
/// (`Entity.java:1856-1858`, hauteur cheval 1.6 → 1.2).
pub const HORSE_RIDING_OFFSET: f32 = 1.6 * 0.75;
/// Colonnes du coffre de cheval (`AbstractChestedHorse.getInventoryColumns`,
/// `AbstractChestedHorse.java:180-182`).
pub const HORSE_CHEST_COLUMNS: usize = 5;
/// Rangées du menu (`HorseInventoryMenu` : 3 × `getInventoryColumns`).
pub const HORSE_CHEST_ROWS: usize = 3;
/// Slots de stockage d'un cheval avec coffre : **15** (3 × 5), pas 27.
/// `AbstractChestedHorse.getInventorySize()` = 17, dont selle + armure.
pub const HORSE_STORAGE_SLOTS: usize = HORSE_CHEST_COLUMNS * HORSE_CHEST_ROWS;
/// Taille totale de l'inventaire du cheval (`getInventorySize`) : 2 + 15.
pub const HORSE_INVENTORY_SLOTS: usize = 2 + HORSE_STORAGE_SLOTS;

/// Entrées de barre d'un bateau (`Boat.setInput`, `LocalPlayer.rideTick`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BoatInput {
    pub left: bool,
    pub right: bool,
    pub up: bool,
    pub down: bool,
}

/// Monture portée par le joueur (`Player.vehicle`, id local).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VehicleRef {
    Boat(usize),
    Minecart(usize),
    Horse(usize),
}

/// `AbstractHorse.getRiddenInput` (`AbstractHorse.java:764-777`) : entrée
/// latérale ×0.5, avant normale, arrière ×0.25.
pub fn horse_ridden_input(forward: f32, strafe: f32) -> Vector3<f32> {
    let mut z = forward;
    if z <= 0.0 {
        z *= HORSE_BACKWARDS_FACTOR;
    }
    Vector3::new(strafe * HORSE_SIDEWAYS_FACTOR, 0.0, z)
}

/// `AbstractHorse.onPlayerJump` (`AbstractHorse.java:904-921`) : échelle de
/// saut 1.0 au-delà de 90 %, sinon `0.4 + 0.4 × pourcentage / 90`.
pub fn horse_jump_pending_scale(percent: f32) -> f32 {
    let percent = percent.max(0.0);
    if percent >= 90.0 {
        1.0
    } else {
        0.4 + 0.4 * percent / 90.0
    }
}

/// `AbstractHorse.executeRidersJump` (`AbstractHorse.java:782-795`) : vitesse
/// verticale = `JUMP_STRENGTH × échelle`, plus une poussée avant de 0.4 ×
/// échelle si le cavalier avance.
pub fn horse_jump_velocity(jump_strength: f32, scale: f32) -> f32 {
    jump_strength * scale
}

/// `LocalPlayer.aiStep` (`LocalPlayer.java:743-768`) : échelle de charge du
/// saut pendant que la touche est maintenue. `ticks` est le compteur
/// `jumpRidingTicks` (négatif = repos).
pub fn horse_jump_charge_scale(ticks: i32) -> f32 {
    if ticks < 0 {
        0.0
    } else if ticks < 10 {
        ticks as f32 * 0.1
    } else {
        0.8 + 2.0 / (ticks - 9) as f32 * 0.1
    }
}

/// `LivingEntity.travel` pour un cheval monté : `moveRelative` avec la vitesse
/// d'attribut puis friction de bloc (`LivingEntity.java:2144-2155`,
/// `2188-2193`). `input` est l'entrée relative au lacet (`getRiddenInput`).
/// L'appelant applique ensuite la gravité (`−0.08`, ×0.98).
pub fn horse_travel(
    velocity: &mut Vector3<f32>,
    yaw: f32,
    input: Vector3<f32>,
    on_ground: bool,
    block_friction: f32,
) {
    let len2 = input.x * input.x + input.y * input.y + input.z * input.z;
    if len2 < 1.0e-7 {
        // `getInputVector` renvoie ZERO : aucune accélération, friction seule.
    } else {
        let v = if len2 > 1.0 {
            input / len2.sqrt()
        } else {
            input
        };
        // `getFrictionInfluencedSpeed` : au sol `speed × 0.216 / f³`, en l'air
        // `speed × 0.1` (`LivingEntity.java:2188-2191`, `getFlyingSpeed`).
        let speed = if on_ground {
            HORSE_MOVEMENT_SPEED * 0.216 / (block_friction * block_friction * block_friction)
        } else {
            HORSE_MOVEMENT_SPEED * 0.1
        };
        // `Entity.getInputVector` avec le lacet Rust (0 = +X, 90 = +Z).
        let rad = yaw.to_radians();
        let (sin, cos) = (rad.sin(), rad.cos());
        let x = v.x * sin + v.z * cos;
        let z = v.z * sin - v.x * cos;
        velocity.x += x * speed;
        velocity.z += z * speed;
    }
    let f3 = if on_ground {
        block_friction * 0.91
    } else {
        0.91
    };
    velocity.x *= f3;
    velocity.z *= f3;
    velocity.y = (velocity.y - GRAVITY) * 0.98;
}

/// Essence d'un bateau (les variantes coffre sont portées par [`Boat::chest`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BoatKind {
    Oak,
    Spruce,
    Birch,
    Jungle,
    Acacia,
    DarkOak,
    Mangrove,
    Cherry,
    Bamboo,
}

impl BoatKind {
    /// Nom Vanilla (`oak_boat`, `bamboo_boat`…) — utile pour l'item/rendu.
    pub fn item_name(self) -> &'static str {
        match self {
            BoatKind::Oak => "oak_boat",
            BoatKind::Spruce => "spruce_boat",
            BoatKind::Birch => "birch_boat",
            BoatKind::Jungle => "jungle_boat",
            BoatKind::Acacia => "acacia_boat",
            BoatKind::DarkOak => "dark_oak_boat",
            BoatKind::Mangrove => "mangrove_boat",
            BoatKind::Cherry => "cherry_boat",
            BoatKind::Bamboo => "bamboo_raft",
        }
    }

    /// Item lâché par un `ChestBoat` (`ChestBoat.getDropItem`) : `*_chest_boat`
    /// ou `bamboo_chest_raft`.
    pub fn chest_item_name(self) -> &'static str {
        match self {
            BoatKind::Oak => "oak_chest_boat",
            BoatKind::Spruce => "spruce_chest_boat",
            BoatKind::Birch => "birch_chest_boat",
            BoatKind::Jungle => "jungle_chest_boat",
            BoatKind::Acacia => "acacia_chest_boat",
            BoatKind::DarkOak => "dark_oak_chest_boat",
            BoatKind::Mangrove => "mangrove_chest_boat",
            BoatKind::Cherry => "cherry_chest_boat",
            BoatKind::Bamboo => "bamboo_chest_raft",
        }
    }

    /// Toutes les essences (ordre des matériaux Vanilla).
    pub const ALL: [BoatKind; 9] = [
        BoatKind::Oak,
        BoatKind::Spruce,
        BoatKind::Birch,
        BoatKind::Jungle,
        BoatKind::Acacia,
        BoatKind::DarkOak,
        BoatKind::Mangrove,
        BoatKind::Cherry,
        BoatKind::Bamboo,
    ];
}

/// Type de wagonnet (`AbstractMinecart.Type`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MinecartKind {
    /// Wagonnet vide / transport de joueur.
    Rideable,
    /// Wagonnet de stockage (27 slots).
    Chest,
    /// Wagonnet fourneau (3 slots + carburant/entrée/sortie).
    Furnace,
    /// Wagonnet à entonnoir (5 slots).
    Hopper,
    /// Wagonnet de TNT.
    Tnt,
    /// Wagonnet de spawner.
    Spawner,
    /// Wagonnet de bloc de commande.
    CommandBlock,
}

impl MinecartKind {
    /// Nom d'entité Vanilla (`minecart`, `chest_minecart`, …).
    pub fn entity_name(self) -> &'static str {
        match self {
            MinecartKind::Rideable => "minecart",
            MinecartKind::Chest => "chest_minecart",
            MinecartKind::Furnace => "furnace_minecart",
            MinecartKind::Hopper => "hopper_minecart",
            MinecartKind::Tnt => "tnt_minecart",
            MinecartKind::Spawner => "spawner_minecart",
            MinecartKind::CommandBlock => "command_block_minecart",
        }
    }

    /// Nombre de slots d'inventaire (`0` = aucun conteneur).
    pub fn inventory_size(self) -> usize {
        match self {
            MinecartKind::Chest => 27,
            MinecartKind::Furnace => 3,
            MinecartKind::Hopper => 5,
            MinecartKind::Rideable
            | MinecartKind::Tnt
            | MinecartKind::Spawner
            | MinecartKind::CommandBlock => 0,
        }
    }

    /// Item lâché à la destruction (`getDropItem` des sous-classes) :
    /// `MinecartSpawner`/`MinecartCommandBlock` lâchent un wagonnet vide.
    pub fn drop_item_name(self) -> &'static str {
        match self {
            MinecartKind::Rideable
            | MinecartKind::Spawner
            | MinecartKind::CommandBlock => "minecart",
            MinecartKind::Chest => "chest_minecart",
            MinecartKind::Furnace => "furnace_minecart",
            MinecartKind::Hopper => "hopper_minecart",
            MinecartKind::Tnt => "tnt_minecart",
        }
    }
}

/// Événements émis par un tick de véhicule, consommés par l'application.
#[derive(Debug, Clone, PartialEq)]
pub enum VehicleEvent {
    /// Le véhicule s'est déplacé (interpolation caméra/rendu, sons de rail).
    Move {
        from: Vector3<f32>,
        to: Vector3<f32>,
    },
    /// Dégâts (chute, collision) : l'application applique la santé.
    Damage { amount: f32 },
    /// Explosion (wagonnet de TNT) : position et rayon approximatif.
    Explode { position: Vector3<f32>, radius: f32 },
    /// Rail détecteur/activateur alimenté, ou amorçage TNT.
    Activate { kind: MinecartKind },
    /// Un passager a été éjecté (siège vide).
    Eject { passenger: PassengerId },
    /// Fumée d'un wagonnet-fourneau allumé (`MinecartFurnace.tick` :
    /// `ParticleTypes.LARGE_SMOKE` à `(x, y + 0.8, z)`).
    Smoke { position: Vector3<f32> },
    /// `HoneyBlock.maybeDoSlideEffects` (bateau / wagonnet) : `sound` pour
    /// `block.honey_block.slide` (volume/pitch 1), `particles` pour
    /// l'événement 53 → 5 particules `BLOCK` de miel à la position du véhicule.
    HoneySlide {
        position: Vector3<f32>,
        sound: bool,
        particles: bool,
    },
}

/// Type de rail détecté sous un wagonnet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RailKind {
    Rail,
    Powered,
    Detector,
    Activator,
}

impl RailKind {
    fn from_block_name(name: &str) -> Option<Self> {
        match name {
            "rail" => Some(RailKind::Rail),
            "powered_rail" => Some(RailKind::Powered),
            "detector_rail" => Some(RailKind::Detector),
            "activator_rail" => Some(RailKind::Activator),
            _ => None,
        }
    }
}

/// Rail trouvé sous un wagonnet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RailInfo {
    pub kind: RailKind,
    pub powered: bool,
    pub shape: &'static str,
}

/// `Boat.Status` (`Boat.java:867-873`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BoatStatus {
    InWater,
    UnderWater,
    UnderFlowingWater,
    OnLand,
    #[default]
    InAir,
}

impl BoatStatus {
    /// `Boat.isUnderWater()` (`Boat.java:859-861`).
    pub fn is_under_water(self) -> bool {
        matches!(self, BoatStatus::UnderWater | BoatStatus::UnderFlowingWater)
    }
}

/// Bateau (2 sièges). `position` est le bas de la coque.
#[derive(Debug, Clone)]
pub struct Boat {
    pub kind: BoatKind,
    pub position: Vector3<f32>,
    /// Position du tick précédent (`Entity.xOld/yOld/zOld`) : interpolation
    /// de rendu par `partialTick` (`LevelRenderer.renderEntity`).
    pub prev_position: Vector3<f32>,
    pub velocity: Vector3<f32>,
    /// Lacet en degrés (0 = +X, 90 = +Z), comme le joueur.
    pub yaw: f32,
    /// Lacet du tick précédent (`Entity.yRotO`), interpolé par `partialTick`.
    pub prev_yaw: f32,
    /// Deux sièges (ids d'entité).
    pub passengers: [Option<PassengerId>; 2],
    /// Variante avec coffre (`*_chest_boat`).
    pub chest: bool,
    /// `ChestBoat` : 27 slots (`getContainerSize`, `ChestBoat.java:137-139`).
    /// Vide pour un bateau ordinaire.
    pub inventory: Vec<ItemStack>,
    /// Métadonnées d'item par slot (`ItemMeta` : enchantements, nom, `Damage`,
    /// trim, champs connus), alignées sur `inventory`. Alimentées à l'import
    /// Java / au chargement natif, réécrites à l'export Anvil et persistées
    /// via `SavedVehicleStack.meta`.
    pub inventory_meta: Vec<Option<crate::minecraft_data::ItemMeta>>,
    /// Compound `ItemStack` Java brut par slot (champs inconnus : lore,
    /// attributs, `CustomModelData`…) aligné sur `inventory`. Persisté via
    /// `SavedVehicleStack.raw` et réutilisé à l'export Anvil.
    pub inventory_raw: Vec<Option<mc_anvil::nbt::Tag>>,
    /// Nombre de ticks consécutifs dans l'eau (diagnostic/audio).
    pub water_ticks: u32,
    /// Dernière surface d'eau détectée (diagnostic).
    pub water_surface: Option<f32>,
    /// `Boat.deltaRotation` : pas de rotation cumulé, amorti par la friction
    /// (`Boat.java:604`).
    pub delta_rotation: f32,
    /// Entrées de barre posées par `LocalPlayer.rideTick` (`Boat.setInput`).
    pub input: BoatInput,
    /// États de pagaie gauche/droite (`getPaddleState`).
    pub paddle_state: [bool; 2],
    /// Friction de sol courante (`getGroundFriction`, 0.6 par défaut).
    pub land_friction: f32,
    /// `Boat.status` : état du dernier `getStatus()`.
    pub status: BoatStatus,
    /// `Boat.oldStatus` : état du tick précédent (`floatBoat`).
    pub old_status: BoatStatus,
    /// `Boat.waterLevel` : surface d'eau retenue par `getStatus`/`checkInWater`.
    pub water_level: f64,
    /// `Boat.invFriction` : multiplicateur horizontal courant.
    pub inv_friction: f32,
    /// `Boat.lastYd` : vitesse verticale du tick précédent
    /// (`checkFallDamage`), utilisée par `getWaterLevelAbove`.
    pub last_yd: f64,
    /// `Entity.hurtTime` (10 à chaque coup, décrémenté par tick).
    pub hurt_time: i32,
    /// `Entity.hurtDir` (inversé à chaque coup, secousse de rendu).
    pub hurt_dir: i32,
    /// `Boat.damage` : cumul des dégâts × 10, décroît de 1 par tick ;
    /// destruction quand il dépasse 40 (`Boat.hurt`).
    pub damage: f32,
    /// `Boat.paddlePositions[0/1]` (radians, avance de π/8 par tick quand la
    /// rame correspondante est active, sinon remis à 0).
    pub paddle_positions: [f32; 2],
    /// `Boat.bubbleTime` (0..=60) : compte à rebours déclenché par une colonne
    /// de bulles au-dessus (`Boat.tickBubbleColumn`).
    pub bubble_time: i32,
    /// `Boat.isAboveBubbleColumn` : la coque est dans une colonne de bulles
    /// au tick courant (remis à faux par `tickBubbleColumn`).
    pub is_above_bubble_column: bool,
    /// `Boat.bubbleColumnDirectionIsDown` : sens de la colonne courante
    /// (`drag=true` du magma → descente, sinon montée).
    pub bubble_column_direction_is_down: bool,
    /// `Boat.bubbleMultiplier` / `bubbleAngle` / `bubbleAngleO` : état visuel
    /// d'oscillation de la coque dans une colonne de bulles.
    pub bubble_multiplier: f32,
    pub bubble_angle: f32,
    pub bubble_angle_o: f32,
}

/// Identifiant de passager du joueur local (`Boat` : `hasPassenger(Player)`).
pub const PLAYER_PASSENGER_ID: PassengerId = 0;

impl Boat {
    pub fn new(kind: BoatKind, position: Vector3<f32>) -> Self {
        Self {
            kind,
            position,
            prev_position: position,
            velocity: Vector3::new(0.0, 0.0, 0.0),
            yaw: 0.0,
            prev_yaw: 0.0,
            passengers: [None, None],
            chest: false,
            inventory: Vec::new(),
            inventory_meta: Vec::new(),
            inventory_raw: Vec::new(),
            water_ticks: 0,
            water_surface: None,
            delta_rotation: 0.0,
            input: BoatInput::default(),
            paddle_state: [false, false],
            land_friction: BOAT_LAND_FRICTION,
            status: BoatStatus::InAir,
            old_status: BoatStatus::InAir,
            water_level: -f64::MAX,
            inv_friction: BOAT_AIR_FRICTION,
            last_yd: 0.0,
            hurt_time: 0,
            hurt_dir: 1,
            damage: 0.0,
            paddle_positions: [0.0, 0.0],
            bubble_time: 0,
            is_above_bubble_column: false,
            bubble_column_direction_is_down: false,
            bubble_multiplier: 0.0,
            bubble_angle: 0.0,
            bubble_angle_o: 0.0,
        }
    }

    /// Bateau avec coffre.
    pub fn with_chest(kind: BoatKind, position: Vector3<f32>) -> Self {
        let mut boat = Self::new(kind, position);
        boat.chest = true;
        boat.inventory = vec![ItemStack::EMPTY; 27];
        boat.inventory_meta = vec![None; 27];
        boat.inventory_raw = vec![None; 27];
        boat
    }

    /// Vrai si la coque est dans l'eau.
    pub fn in_water(&self, world: &World) -> bool {
        self.water_surface(world).is_some()
    }

    /// Assied un passager sur le premier siège libre. Faux si complet.
    pub fn add_passenger(&mut self, passenger: PassengerId) -> bool {
        if self.passengers.contains(&Some(passenger)) {
            return false;
        }
        if let Some(seat) = self.passengers.iter_mut().find(|seat| seat.is_none()) {
            *seat = Some(passenger);
            return true;
        }
        false
    }

    /// Éjecte un passager ; renvoie l'événement correspondant s'il était assis.
    pub fn eject_passenger(&mut self, passenger: PassengerId) -> Option<VehicleEvent> {
        for seat in &mut self.passengers {
            if *seat == Some(passenger) {
                *seat = None;
                return Some(VehicleEvent::Eject { passenger });
            }
        }
        None
    }

    /// Nombre de passagers à bord.
    pub fn passenger_count(&self) -> usize {
        self.passengers.iter().filter(|s| s.is_some()).count()
    }

    /// `Boat.getPassengersRidingOffset()` (bambou 0.25, sinon −0.1).
    pub fn passengers_riding_offset(&self) -> f32 {
        boat_riding_offset(self.kind == BoatKind::Bamboo)
    }

    /// Décalage latéral du siège (`Boat.positionRider`, `Boat.java:652-663`) :
    /// 0 pour un seul passager, +0.2 puis −0.6 pour deux.
    pub fn seat_x_offset(&self, seat: usize) -> f32 {
        if self.passenger_count() <= 1 {
            return 0.0;
        }
        if seat == 0 {
            0.2
        } else {
            -0.6
        }
    }

    /// `Boat.setInput` (`LocalPlayer.rideTick`, `Boat.java:852-857`).
    pub fn set_input(&mut self, left: bool, right: bool, up: bool, down: bool) {
        self.input = BoatInput {
            left,
            right,
            up,
            down,
        };
    }

    /// `Boat.hurt(DamageSource, float)` (hors créatif/invulnérabilité gérés
    /// par l'appelant) : inverse `hurt_dir`, remet `hurt_time` à 10, ajoute
    /// `amount × 10` à `damage`, retourne `true` si `damage > 40` (le véhicule
    /// doit être détruit). Renvoie toujours `true` (coup accepté).
    pub fn hurt(&mut self, amount: f32) -> bool {
        self.hurt_dir = -self.hurt_dir;
        self.hurt_time = 10;
        self.damage += amount * 10.0;
        self.damage > 40.0
    }

    /// `Boat.getDropItem` / `ChestBoat.getDropItem` : nom d'item lâché.
    pub fn drop_item_name(&self) -> &'static str {
        if self.chest {
            self.kind.chest_item_name()
        } else {
            self.kind.item_name()
        }
    }

    /// `Boat.controlBoat` (`Boat.java:613-639`) : A/D font tourner d'un degré
    /// par tick (amorti par `invFriction` dans `tick`), avant/arrière
    /// accélèrent de 0.04 / −0.005, le seul virage ajoute 0.005.
    pub fn control_boat(&mut self) {
        if self.passenger_count() == 0 {
            self.paddle_state = [false, false];
            return;
        }
        let mut f = 0.0;
        if self.input.left {
            self.delta_rotation -= 1.0;
        }
        if self.input.right {
            self.delta_rotation += 1.0;
        }
        if self.input.right != self.input.left && !self.input.up && !self.input.down {
            f += 0.005;
        }
        self.yaw = (self.yaw + self.delta_rotation).rem_euclid(360.0);
        if self.input.up {
            f += 0.04;
        }
        if self.input.down {
            f -= 0.005;
        }
        let rad = self.yaw.to_radians();
        self.velocity.x += rad.cos() * f;
        self.velocity.z += rad.sin() * f;
        self.paddle_state = [
            (self.input.right && !self.input.left) || self.input.up,
            (self.input.left && !self.input.right) || self.input.up,
        ];
    }

    /// Une pagaie : `forward` ∈ [-1, 1], `turn` ∈ [-1, 1]. Met à jour le lacet
    /// puis la vitesse horizontale le long de celui-ci. Sans effet hors de
    /// l'eau sur la direction (la friction de sol s'applique au tick).
    pub fn paddle(&mut self, forward: f32, turn: f32) {
        self.yaw = (self.yaw + turn.clamp(-1.0, 1.0) * BOAT_TURN_RATE).rem_euclid(360.0);
        let forward = forward.clamp(-1.0, 1.0);
        if forward.abs() < 1.0e-6 {
            return;
        }
        let rad = self.yaw.to_radians();
        self.velocity.x += rad.cos() * forward * BOAT_PADDLE_ACCEL;
        self.velocity.z += rad.sin() * forward * BOAT_PADDLE_ACCEL;
        self.clamp_horizontal_speed();
    }

    fn clamp_horizontal_speed(&mut self) {
        let speed = (self.velocity.x * self.velocity.x + self.velocity.z * self.velocity.z).sqrt();
        if speed > BOAT_MAX_SPEED {
            let scale = BOAT_MAX_SPEED / speed;
            self.velocity.x *= scale;
            self.velocity.z *= scale;
        }
    }

    /// AABB (`Entity.makeBoundingBox` pour `EntityType.BOAT`) :
    /// `[minX, minY, minZ, maxX, maxY, maxZ]`.
    pub fn aabb(&self) -> [f32; 6] {
        let hw = BOAT_WIDTH * 0.5;
        [
            self.position.x - hw,
            self.position.y,
            self.position.z - hw,
            self.position.x + hw,
            self.position.y + BOAT_HEIGHT,
            self.position.z + hw,
        ]
    }

    /// Surface libre de l'eau intersectant la coque (Y du dessus de l'eau), ou
    /// `None` si la coque n'est pas dans l'eau (`Boat.checkInWater`).
    pub fn water_surface(&self, world: &World) -> Option<f32> {
        let aabb = self.aabb();
        let (i, j) = (aabb[0].floor() as i32, aabb[3].ceil() as i32);
        let (k, l) = (aabb[1].floor() as i32, (aabb[1] + 0.001).ceil() as i32);
        let (i1, j1) = (aabb[2].floor() as i32, aabb[5].ceil() as i32);
        let mut level = f32::NEG_INFINITY;
        for x in i..j {
            for y in k..l {
                for z in i1..j1 {
                    if let Some(h) = water_height_at(world, x, y, z) {
                        level = level.max(h);
                    }
                }
            }
        }
        if level == f32::NEG_INFINITY {
            None
        } else {
            Some(level)
        }
    }

    /// `Boat.getWaterLevelAbove` (`Boat.java:440-474`). La surface est
    /// cherchée entre `floor(maxY)` et `ceil(maxY - lastYd)`, colonne par
    /// colonne ; une colonne pleine (`f >= 1`) est ignorée.
    pub fn get_water_level_above(&self, world: &World) -> f32 {
        let aabb = self.aabb();
        let i = aabb[0].floor() as i32;
        let j = aabb[3].ceil() as i32;
        let k = aabb[4].floor() as i32;
        let l = (aabb[4] - self.last_yd as f32).ceil() as i32;
        let i1 = aabb[2].floor() as i32;
        let j1 = aabb[5].ceil() as i32;
        'outer: for y in k..l {
            let mut f = 0.0f32;
            for x in i..j {
                for z in i1..j1 {
                    if let Some(h) = water_height_at(world, x, y, z) {
                        f = f.max(h - y as f32);
                    }
                    if f >= 1.0 {
                        continue 'outer;
                    }
                }
            }
            if f < 1.0 {
                return y as f32 + f;
            }
        }
        (l + 1) as f32
    }

    /// `Boat.checkInWater` (`Boat.java:511-538`) : eau intersectant la base de
    /// l'AABB ; met à jour `waterLevel`.
    pub fn check_in_water(&mut self, world: &World) -> bool {
        let aabb = self.aabb();
        let i = aabb[0].floor() as i32;
        let j = aabb[3].ceil() as i32;
        let k = aabb[1].floor() as i32;
        let l = (aabb[1] + 0.001).ceil() as i32;
        let i1 = aabb[2].floor() as i32;
        let j1 = aabb[5].ceil() as i32;
        let mut flag = false;
        self.water_level = -f64::MAX;
        for x in i..j {
            for y in k..l {
                for z in i1..j1 {
                    if let Some(h) = water_height_at(world, x, y, z) {
                        let h = h as f64;
                        self.water_level = self.water_level.max(h);
                        flag |= (aabb[1] as f64) < h;
                    }
                }
            }
        }
        flag
    }

    /// `Boat.isUnderwater` (`Boat.java:540-570`) : `None` si le dessus de la
    /// coque n'est pas immergé, sinon `UNDER_FLOWING_WATER` si un fluide non
    /// source touche la coque, `UNDER_WATER` sinon.
    pub fn is_underwater(&self, world: &World) -> Option<BoatStatus> {
        let aabb = self.aabb();
        let d0 = aabb[4] as f64 + 0.001;
        let i = aabb[0].floor() as i32;
        let j = aabb[3].ceil() as i32;
        let k = aabb[4].floor() as i32;
        let l = d0.ceil() as i32;
        let i1 = aabb[2].floor() as i32;
        let j1 = aabb[5].ceil() as i32;
        let mut flag = false;
        for x in i..j {
            for y in k..l {
                for z in i1..j1 {
                    let state = world.get_state_world(x, y, z);
                    if crate::world::fluid::fluid_of_state_or_waterlogged(state)
                        != Some(crate::world::fluid::FluidKind::Water)
                    {
                        continue;
                    }
                    if let Some(h) = water_height_at(world, x, y, z) {
                        if d0 < h as f64 {
                            if !crate::world::fluid::state_is_source(state) {
                                return Some(BoatStatus::UnderFlowingWater);
                            }
                            flag = true;
                        }
                    }
                }
            }
        }
        flag.then_some(BoatStatus::UnderWater)
    }

    /// `Boat.getStatus` (`Boat.java:422-438`).
    pub fn get_status(&mut self, world: &World) -> BoatStatus {
        if let Some(status) = self.is_underwater(world) {
            self.water_level = self.aabb()[4] as f64;
            return status;
        }
        if self.check_in_water(world) {
            return BoatStatus::InWater;
        }
        let f = self.get_ground_friction(world);
        if f > 0.0 {
            self.land_friction = f;
            BoatStatus::OnLand
        } else {
            BoatStatus::InAir
        }
    }

    /// `Boat.getGroundFriction` (`Boat.java:476-509`) : moyenne de
    /// `Block.getFriction()` des blocs dont la forme de collision recouvre la
    /// dalle sous la coque (`minY - 0.001 .. minY`), nénuphars exclus.
    pub fn get_ground_friction(&self, world: &World) -> f32 {
        let aabb = self.aabb();
        let slab = (aabb[0], aabb[1] - 0.001, aabb[2], aabb[3], aabb[1], aabb[5]);
        let i = aabb[0].floor() as i32 - 1;
        let j = aabb[3].ceil() as i32 + 1;
        let k = slab.1.floor() as i32 - 1;
        let l = slab.4.ceil() as i32 + 1;
        let i1 = aabb[2].floor() as i32 - 1;
        let j1 = aabb[5].ceil() as i32 + 1;
        let mut f = 0.0f32;
        let mut count = 0u32;
        for x in i..j {
            for z in i1..j1 {
                let edge = i32::from(x == i || x == j - 1) + i32::from(z == i1 || z == j1 - 1);
                if edge == 2 {
                    continue;
                }
                for y in k..l {
                    if edge > 0 && y != k && y != l - 1 {
                        continue;
                    }
                    let state = world.get_state_world(x, y, z);
                    let block = crate::world::block::block_of_state(state);
                    if block == BLOCK_AIR {
                        continue;
                    }
                    if crate::minecraft_data::block_name(block) == "lily_pad" {
                        continue;
                    }
                    if !shape_overlaps(
                        &crate::physics::collision::block_collision_boxes_for_state_at(
                            world, x, y, z,
                        ),
                        x as f32,
                        y as f32,
                        z as f32,
                        slab,
                    ) {
                        continue;
                    }
                    f += block_friction(block);
                    count += 1;
                }
            }
        }
        if count == 0 {
            0.0
        } else {
            f / count as f32
        }
    }

    /// `Boat.floatBoat` (`Boat.java:572-611`).
    fn float_boat(&mut self, world: &World) {
        let d1 = BOAT_GRAVITY;
        let mut d2 = 0.0f64;
        self.inv_friction = BOAT_AIR_FRICTION;

        if self.old_status == BoatStatus::InAir
            && self.status != BoatStatus::InAir
            && self.status != BoatStatus::OnLand
        {
            // `Boat.java:577-582` : la coque est posée à la surface.
            self.water_level = self.position.y as f64;
            self.position.y = (self.get_water_level_above(world) - BOAT_HEIGHT
                + BOAT_WATER_ENTRY_OFFSET as f32) as f32;
            self.velocity.y = 0.0;
            self.last_yd = 0.0;
            self.status = BoatStatus::InWater;
        } else {
            match self.status {
                BoatStatus::InWater => {
                    d2 = (self.water_level - self.position.y as f64) / BOAT_HEIGHT as f64;
                    self.inv_friction = BOAT_WATER_FRICTION;
                }
                BoatStatus::UnderFlowingWater => {
                    self.inv_friction = BOAT_WATER_FRICTION;
                }
                BoatStatus::UnderWater => {
                    d2 = BOAT_UNDERWATER_BUOYANCY;
                    self.inv_friction = BOAT_UNDERWATER_FRICTION;
                }
                BoatStatus::InAir => {
                    self.inv_friction = BOAT_WATER_FRICTION;
                }
                BoatStatus::OnLand => {
                    self.inv_friction = self.land_friction;
                    if self.passenger_count() > 0 {
                        self.inv_friction /= 2.0;
                    }
                }
            }

            let d1 = if self.status == BoatStatus::UnderFlowingWater {
                BOAT_UNDER_FLOWING_GRAVITY
            } else {
                d1
            };
            self.velocity.x *= self.inv_friction;
            self.velocity.z *= self.inv_friction;
            self.velocity.y = (self.velocity.y as f64 + d1) as f32;
            self.delta_rotation *= self.inv_friction;
            if d2 > 0.0 {
                self.velocity.y = ((self.velocity.y as f64 + d2 * BOAT_BUOYANCY_FACTOR)
                    * BOAT_BUOYANCY_DAMPING) as f32;
            }
        }
    }

    /// `Boat.clampRotation` (`Boat.java:712-719`) : le lacet du passager est
    /// ramené à ±105° de celui du bateau ; renvoie le lacet corrigé.
    pub fn clamp_rotation(&self, passenger_yaw: f32) -> f32 {
        let f = wrap_degrees(passenger_yaw - self.yaw);
        let f1 = f.clamp(-BOAT_PASSENGER_MAX_YAW, BOAT_PASSENGER_MAX_YAW);
        passenger_yaw + f1 - f
    }

    /// Un tick de physique. `world` ne sert qu'à lire l'eau ; aucun autre
    /// système n'est modifié. Ordre Vanilla : `getStatus` → `floatBoat` →
    /// `controlBoat` → `move`.
    pub fn tick(&mut self, world: &World) -> Vec<VehicleEvent> {
        let from = self.position;
        self.prev_position = self.position;
        self.prev_yaw = self.yaw;
        let mut events = Vec::new();

        self.old_status = self.status;
        self.status = self.get_status(world);
        // `Boat.tick` (l.273-279) : décroissance des compteurs de dégâts.
        if self.hurt_time > 0 {
            self.hurt_time -= 1;
        }
        if self.damage > 0.0 {
            self.damage = (self.damage - 1.0).max(0.0);
        }
        if matches!(
            self.status,
            BoatStatus::InWater | BoatStatus::UnderWater | BoatStatus::UnderFlowingWater
        ) {
            self.water_ticks = self.water_ticks.saturating_add(1);
        } else {
            self.water_ticks = 0;
        }
        self.water_surface = match self.status {
            BoatStatus::InWater | BoatStatus::UnderWater | BoatStatus::UnderFlowingWater => {
                Some(self.water_level as f32)
            }
            _ => None,
        };

        self.float_boat(world);
        self.control_boat();

        self.velocity.y = self.velocity.y.clamp(-4.0, 4.0);
        self.position += self.velocity;
        self.snap_to_ground(world, &mut events);
        // `Boat.tickBubbleColumn` (serveur + état visuel) puis rames, puis
        // `checkInsideBlocks` (détection pour le tick suivant).
        self.tick_bubble_column(world, &mut events);
        // `Boat.tick` (l.301-318) : avance de π/8 les rames actives.
        for seat in 0..2 {
            if self.paddle_state[seat] {
                self.paddle_positions[seat] += std::f32::consts::PI / 8.0;
            } else {
                self.paddle_positions[seat] = 0.0;
            }
        }
        self.scan_bubble_columns(world);
        // `Entity.checkFallDamage` : `lastYd = deltaMovement.y` (après `move`).
        self.last_yd = self.velocity.y as f64;

        if (self.position - from).magnitude2() > 1.0e-8 {
            events.push(VehicleEvent::Move {
                from,
                to: self.position,
            });
        }
        events
    }

    /// `Entity.checkInsideBlocks` → `HoneyBlock.entityInside` d'un bateau :
    /// `doSlideMovement` (vitesse verticale clampée à `-0.05`, horizontale
    /// réduite si `vy < -0.13`) puis `maybeDoSlideEffects` (deux tirages
    /// `nextInt(5)` : son puis 5 particules). `Boat.tick` (l.315) appelle
    /// `checkInsideBlocks()` explicitement et `Entity.move` le fait aussi ;
    /// le second passage ne glisse pas (vitesse déjà à `-0.05 > -0.08`).
    /// `onGround` est approché par `Boat.Status.ON_LAND` (le bateau Rust ne
    /// conserve pas le drapeau `Entity.onGround` séparé).
    pub fn apply_honey_slide(&mut self, world: &World, rng: &mut u32) -> Option<VehicleEvent> {
        let aabb = self.aabb();
        let on_ground = self.status == BoatStatus::OnLand;
        if crate::world::block::environment::entity_inside_honey_slide(
            world,
            [aabb[0], aabb[1], aabb[2]],
            [aabb[3], aabb[4], aabb[5]],
            [self.position.x, self.position.y, self.position.z],
            on_ground,
            BOAT_WIDTH,
            &mut self.velocity,
            None,
        ) {
            let (sound, particles) = honey_slide_rolls(rng);
            Some(VehicleEvent::HoneySlide {
                position: self.position,
                sound,
                particles,
            })
        } else {
            None
        }
    }

    /// `Boat.onAboveBubbleCol(dragDown)` : mémorise le sens de la colonne et
    /// arme `bubbleTime` à 60 s'il était nul (pas de particules/sons locaux
    /// ici, côté rendu/audio).
    pub fn on_above_bubble_column(&mut self, drag_down: bool) {
        self.is_above_bubble_column = true;
        self.bubble_column_direction_is_down = drag_down;
        if self.bubble_time == 0 {
            self.bubble_time = 60;
        }
    }

    /// Éjecte tous les passagers et pousse un événement par siège libéré.
    fn eject_all_passengers(&mut self, events: &mut Vec<VehicleEvent>) {
        for seat in &mut self.passengers {
            if let Some(passenger) = seat.take() {
                events.push(VehicleEvent::Eject { passenger });
            }
        }
    }

    /// `Boat.tickBubbleColumn` : partie visuelle (formule exacte sur l'horloge
    /// du monde) puis partie serveur (décompte 60 ticks, poussée de −0,7 avec
    /// éjection des passagers ou +2,7/+0,6 selon la présence d'un joueur).
    fn tick_bubble_column(&mut self, world: &World, events: &mut Vec<VehicleEvent>) {
        // Branche cliente (horloge `level.getGameTime()`).
        if self.bubble_time > 0 {
            self.bubble_multiplier += 0.05;
        } else {
            self.bubble_multiplier -= 0.1;
        }
        self.bubble_multiplier = self.bubble_multiplier.clamp(0.0, 1.0);
        self.bubble_angle_o = self.bubble_angle;
        let game_time = world.ticks.now() as f32;
        self.bubble_angle = 10.0 * (0.5 * game_time).sin() * self.bubble_multiplier;

        // Branche serveur.
        if !self.is_above_bubble_column {
            self.bubble_time = 0;
        }
        let k = self.bubble_time;
        if k > 0 {
            let k = k - 1;
            self.bubble_time = k;
            let j = 60 - k - 1;
            if j > 0 && k == 0 {
                self.bubble_time = 0;
                if self.bubble_column_direction_is_down {
                    self.velocity.y -= 0.7;
                    self.eject_all_passengers(events);
                } else {
                    let has_player = self.passengers.contains(&Some(PLAYER_PASSENGER_ID));
                    self.velocity.y = if has_player { 2.7 } else { 0.6 };
                }
            }
            self.is_above_bubble_column = false;
        }
    }

    /// `Entity.checkInsideBlocks` pour la coque : chaque `bubble_column`
    /// intersectée appelle `onAboveBubbleCol(drag)`.
    fn scan_bubble_columns(&mut self, world: &World) {
        let aabb = self.aabb();
        let min = (
            (aabb[0] as f64 + 1.0e-7).floor() as i32,
            (aabb[1] as f64 + 1.0e-7).floor() as i32,
            (aabb[2] as f64 + 1.0e-7).floor() as i32,
        );
        let max = (
            (aabb[3] as f64 - 1.0e-7).floor() as i32,
            (aabb[4] as f64 - 1.0e-7).floor() as i32,
            (aabb[5] as f64 - 1.0e-7).floor() as i32,
        );
        for x in min.0..=max.0 {
            for y in min.1..=max.1 {
                for z in min.2..=max.2 {
                    if let Some((drag_down, _)) =
                        crate::world::block::bubble_column::effect_at(world, x, y, z)
                    {
                        self.on_above_bubble_column(drag_down);
                    }
                }
            }
        }
    }

    /// Empêche la coque de traverser le bloc de support sur terre. Dans l'eau,
    /// `floatBoat`/la poussée d'Archimède suffisent.
    fn snap_to_ground(&mut self, world: &World, events: &mut Vec<VehicleEvent>) {
        if self.water_surface.is_some() {
            return;
        }
        let ground = ground_top(world, &self.position);
        if let Some(ground) = ground {
            if self.position.y < ground {
                // Dégâts de chute : vitesse verticale au moment de l'impact.
                if self.velocity.y < -0.5 {
                    events.push(VehicleEvent::Damage {
                        amount: (-self.velocity.y - 0.5).max(0.0),
                    });
                }
                self.position.y = ground;
                self.velocity.y = 0.0;
            }
        }
    }
}

/// `Mth.wrapDegrees` (`Mth.java`) pour un angle en degrés.
fn wrap_degrees(value: f32) -> f32 {
    let mut f = value % 360.0;
    if f >= 180.0 {
        f -= 360.0;
    }
    if f < -180.0 {
        f += 360.0;
    }
    f
}

/// `FluidState.getHeight` pour l'eau (`FlowingFluid.getHeight`) : 1.0 si le
/// même fluide est au-dessus, sinon la hauteur propre (source 8/9).
fn water_height_at(world: &World, x: i32, y: i32, z: i32) -> Option<f32> {
    use crate::world::fluid::{
        fluid_of_state_or_waterlogged, fluid_own_height_or_waterlogged, FluidKind,
    };
    let state = world.get_state_world(x, y, z);
    if fluid_of_state_or_waterlogged(state) != Some(FluidKind::Water) {
        return None;
    }
    let above = world.get_state_world(x, y + 1, z);
    let h = if fluid_of_state_or_waterlogged(above) == Some(FluidKind::Water) {
        1.0
    } else {
        fluid_own_height_or_waterlogged(state)
    };
    Some(y as f32 + h)
}

/// `Block.getFriction()` (`BlockBehaviour.Properties` par défaut 0.6).
pub(crate) fn block_friction(block: u16) -> f32 {
    crate::world::block::block_friction(block)
}

/// `Shapes.joinIsNotEmpty(shape.move(x,y,z), Shapes.create(slab), AND)` :
/// une boîte de collision du bloc recouvre-t-elle la dalle ?
fn shape_overlaps(
    boxes: &[[f32; 6]],
    bx: f32,
    by: f32,
    bz: f32,
    slab: (f32, f32, f32, f32, f32, f32),
) -> bool {
    boxes.iter().any(|b| {
        let min = [bx + b[0], by + b[1], bz + b[2]];
        let max = [bx + b[3], by + b[4], bz + b[5]];
        min[0] < slab.3
            && max[0] > slab.0
            && min[1] < slab.4
            && max[1] > slab.1
            && min[2] < slab.5
            && max[2] > slab.2
    })
}

/// Dessus du bloc de support sous une position (case courante ou juste en
/// dessous). `None` si la colonne est libre.
fn ground_top(world: &World, position: &Vector3<f32>) -> Option<f32> {
    let x = position.x.floor() as i32;
    let z = position.z.floor() as i32;
    let y = position.y.floor() as i32;
    if is_support(world.get_block_world(x, y, z)) {
        return Some(y as f32 + 1.0);
    }
    if is_support(world.get_block_world(x, y - 1, z)) {
        return Some(y as f32);
    }
    None
}

fn is_support(block: u16) -> bool {
    block != 0 && block != BLOCK_WATER
}

/// Wagonnet (un siège). `position` est le centre au niveau du rail.
#[derive(Debug, Clone)]
pub struct Minecart {
    pub kind: MinecartKind,
    pub position: Vector3<f32>,
    /// Position du tick précédent (`Entity.xOld/yOld/zOld`) : interpolation
    /// de rendu par `partialTick` (`LevelRenderer.renderEntity`).
    pub prev_position: Vector3<f32>,
    pub velocity: Vector3<f32>,
    /// Un rail a été trouvé sous le wagonnet à ce tick.
    pub on_rail: bool,
    /// Un siège (id d'entité).
    pub passengers: [Option<PassengerId>; 1],
    /// Contenu (taille selon [`MinecartKind::inventory_size`]).
    pub inventory: Vec<ItemStack>,
    /// Métadonnées d'item par slot (`ItemMeta`), alignées sur `inventory`
    /// (enchantements, nom, dégâts, trim, champs connus).
    pub inventory_meta: Vec<Option<crate::minecraft_data::ItemMeta>>,
    /// Compound `ItemStack` Java brut par slot (champs inconnus préservés).
    pub inventory_raw: Vec<Option<mc_anvil::nbt::Tag>>,
    /// `MinecartFurnace.xPush` (`PushX`, Double) : poussée horizontale.
    pub push_x: f64,
    /// `MinecartFurnace.zPush` (`PushZ`, Double).
    pub push_z: f64,
    /// `MinecartFurnace.fuel` (`Fuel`, Short) : ticks de carburant restants.
    pub fuel: i16,
    /// Rail détecté au dernier tick (`None` hors rail).
    pub rail: Option<RailInfo>,
    /// Position du bloc du rail détecté au dernier tick
    /// (`ActivatorRailBlock`/`DetectorRailBlock.onMinecartPass`).
    pub rail_pos: Option<(i32, i32, i32)>,
    /// Un rail détecteur alimenté est sous le wagonnet.
    pub detector_powered: bool,
    /// Un rail activateur alimenté a agi sur le wagonnet à ce tick.
    pub activator_powered: bool,
    /// Mèche de TNT restante (`Some` = amorcé).
    pub fuse: Option<u8>,
    /// PRNG d'entité (`Entity.random`) utilisé par `MinecartTNT.explode` /
    /// `destroy`. Non persisté (réamorcé au chargement, comme un aléa local).
    pub rng: u32,
    /// `Entity.hasCustomName()` (`CustomName` NBT / `setCustomName` de
    /// `MinecartItem.DISPENSE_ITEM_BEHAVIOR`). `None` = nom par défaut.
    pub custom_name: Option<String>,
    /// `AbstractMinecartContainer.lootTable` (nom court `chests/…`) :
    /// wagonnet de butin posé par une structure (mineshaft) ou importé.
    /// `None` = pas de table en attente.
    pub loot_table: Option<String>,
    /// `AbstractMinecartContainer.lootTableSeed` (`0` = aléatoire).
    pub loot_table_seed: i64,
    /// `MinecartHopper.enabled` (`Enabled` NBT, défaut `true`) : un rail
    /// activateur alimenté le désactive, un rail activateur non alimenté le
    /// réactive (`MinecartHopper.activateMinecart`).
    pub enabled: bool,
    /// `Entity.hurtTime` (10 à chaque coup, décrémenté par tick).
    pub hurt_time: i32,
    /// `Entity.hurtDir` (inversé à chaque coup).
    pub hurt_dir: i32,
    /// `AbstractMinecart.damage` (cumul des dégâts × 10, décroît de 1/tick ;
    /// destruction au-delà de 40).
    pub damage: f32,
    /// `Entity.tickCount` (incrémenté à chaque tick physique ; cooldown
    /// d'activation du wagonnet de bloc de commande).
    pub tick_count: i32,
    /// `MinecartCommandBlock.lastActivated` : dernier tick d'activation.
    pub last_activated: i32,
    /// Identifiant runtime du wagonnet de bloc de commande, pour router le
    /// retour d'exécution (`CommandSource::MinecartCommandBlock`). Non
    /// persisté : réattribué au chargement.
    pub command_block_id: u64,
    /// `Entity.getId()` runtime : sert la gigue de rendu déterministe de
    /// `MinecartRenderer` (`(id * 493286711)² * 4392167121 + id * 98761`).
    /// Non persisté (comme Vanilla, un id n'est pas écrit en NBT) : réattribué
    /// par le compteur atomique à la construction/au chargement.
    pub entity_id: i64,
    /// Lacet/tangage de rendu du tick précédent (`Entity.yRotO`/`xRotO`) :
    /// interpolation par `partialTick` (`MinecartRenderer`).
    pub prev_yaw: f32,
    pub prev_pitch: f32,
    /// `MinecartCommandBlock.commandBlock` (`BaseCommandBlock`) pour un
    /// wagonnet de bloc de commande ; `None` pour les autres types.
    pub command_block: Option<crate::world::command_block::CommandBlockData>,
    /// `MinecartSpawner.spawner` (`BaseSpawner`) pour un wagonnet de
    /// générateur ; `None` pour les autres types.
    pub spawner: Option<crate::world::block_entity::spawner::SpawnerState>,
}

impl Minecart {
    pub fn new(kind: MinecartKind, position: Vector3<f32>) -> Self {
        // Graine déterministe (même convention que `World::with_seed`) : deux
        // wagonnets identiques au même endroit explosent avec le même rayon.
        let seed = (position.x.to_bits() as u64)
            .wrapping_mul(0x9E37_79B9)
            .wrapping_add(position.z.to_bits() as u64)
            .wrapping_add(kind as u64) as u32
            | 1;
        Self::with_rng(kind, position, seed)
    }

    /// Constructeur avec graine explicite (tests de déterminisme).
    pub fn with_rng(kind: MinecartKind, position: Vector3<f32>, rng: u32) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT_COMMAND_BLOCK_ID: AtomicU64 = AtomicU64::new(1);
        let size = kind.inventory_size();
        let command_block_id = if kind == MinecartKind::CommandBlock {
            NEXT_COMMAND_BLOCK_ID.fetch_add(1, Ordering::Relaxed)
        } else {
            0
        };
        // `Entity.getId()` : compteur global partagé avec les mobs
        // (`entity::next_entity_id`, non persisté comme Vanilla).
        let entity_id = i64::from(crate::entity::next_entity_id());
        Self {
            kind,
            position,
            prev_position: position,
            velocity: Vector3::new(0.0, 0.0, 0.0),
            on_rail: false,
            passengers: [None],
            inventory: vec![ItemStack::EMPTY; size],
            inventory_meta: vec![None; size],
            inventory_raw: vec![None; size],
            push_x: 0.0,
            push_z: 0.0,
            fuel: 0,
            rail: None,
            rail_pos: None,
            detector_powered: false,
            activator_powered: false,
            fuse: None,
            rng: if rng == 0 { 1 } else { rng },
            custom_name: None,
            loot_table: None,
            loot_table_seed: 0,
            enabled: true,
            hurt_time: 0,
            hurt_dir: 1,
            damage: 0.0,
            tick_count: 0,
            last_activated: 0,
            command_block_id,
            entity_id,
            prev_yaw: 0.0,
            prev_pitch: 0.0,
            command_block: (kind == MinecartKind::CommandBlock)
                .then(crate::world::command_block::CommandBlockData::default),
            spawner: (kind == MinecartKind::Spawner)
                .then(crate::world::block_entity::spawner::SpawnerState::default),
        }
    }

    /// `MinecartCommandBlock.activateMinecart(..., powered=true)` +
    /// `BaseCommandBlock.performCommand` : si le wagonnet de bloc de commande
    /// est sur un rail activateur alimenté et que `tickCount - lastActivated
    /// >= 4`, prépare l'exécution (`successCount = 0`, `lastExecution` mis à
    /// jour) et renvoie la commande à exécuter (sans `/` initial). `None` si
    /// le cooldown n'est pas écoulé, si la commande est vide, si elle a déjà
    /// été exécutée au même tick (`game_time == lastExecution`), ou pour le
    /// cas spécial `Searge` (qui remplit directement `lastOutput`).
    pub fn try_activate_command_block(&mut self, game_time: i64) -> Option<String> {
        if self.kind != MinecartKind::CommandBlock {
            return None;
        }
        if self.tick_count.wrapping_sub(self.last_activated) < 4 {
            return None;
        }
        let data = self.command_block.as_mut()?;
        self.last_activated = self.tick_count;
        if game_time == data.last_execution {
            return None;
        }
        let command = data.command.trim().to_string();
        if command.eq_ignore_ascii_case("Searge") {
            data.last_output = Some("#itzlipofutzli".to_string());
            data.success_count = 1;
            return None;
        }
        data.success_count = 0;
        data.last_output = None;
        data.last_execution = if data.update_last_execution {
            game_time
        } else {
            -1
        };
        if command.is_empty() {
            return None;
        }
        Some(command.strip_prefix('/').unwrap_or(&command).to_string())
    }

    /// Vrai si le wagonnet-fourneau a du carburant (`MinecartFurnace.hasFuel`
    /// = `fuel > 0`). Faux pour les autres types.
    pub fn has_fuel(&self) -> bool {
        self.kind == MinecartKind::Furnace && self.fuel > 0
    }

    /// `MinecartFurnace.interact` : ajoute 3600 ticks de carburant si l'item
    /// tenu est du charbon/charbon de bois et que `fuel + 3600 <= 32000` (sans
    /// consommer en créatif), puis, si le réservoir n'est pas vide, oriente la
    /// poussée du wagonnet à partir de la position du joueur. Retourne `true`
    /// si un item doit être consommé (hors créatif).
    pub fn furnace_interact(
        &mut self,
        player_position: Vector3<f32>,
        is_coal: bool,
        creative: bool,
    ) -> bool {
        let mut consume = false;
        if is_coal
            && (self.fuel as i32) + FURNACE_FUEL_PER_COAL <= FURNACE_FUEL_MAX_ADD
        {
            if !creative {
                consume = true;
            }
            self.fuel = (self.fuel as i32 + FURNACE_FUEL_PER_COAL) as i16;
        }
        if self.fuel > 0 {
            self.push_x = self.position.x as f64 - player_position.x as f64;
            self.push_z = self.position.z as f64 - player_position.z as f64;
        }
        consume
    }

    /// `ContainerEntity.unpackChestVehicleLootTable` : tire la table de butin
    /// en attente (`LootTable.fill` dans les 27/5 slots) puis efface la table.
    /// Le seed non nul est utilisé comme graine ; sinon `rng` est consommé.
    /// Retourne `true` si une table a été tirée (même si le tirage est vide).
    pub fn unpack_loot(&mut self, rng: &mut u32) -> bool {
        self.unpack_loot_with_luck(0.0, rng)
    }

    /// Variante avec la chance du joueur (`ContainerEntity.unpackChestVehicleLootTable`
    /// : `withLuck(player.getLuck())`).
    pub fn unpack_loot_with_luck(&mut self, luck: f32, rng: &mut u32) -> bool {
        if !matches!(self.kind, MinecartKind::Chest | MinecartKind::Hopper) {
            return false;
        }
        let Some(name) = self.loot_table.take() else {
            return false;
        };
        let seed = self.loot_table_seed;
        self.loot_table_seed = 0;
        let Some(index) = crate::minecraft_data::loot::index_of(&name) else {
            return false;
        };
        let mut local = if seed != 0 {
            crate::world::block_entity::brushable::seed_to_rng(seed)
        } else {
            *rng
        };
        let ctx = crate::minecraft_data::loot::LootContext::bare().with_luck(luck);
        let stacks = crate::minecraft_data::loot::roll_index(index, &ctx, &mut local);
        if seed == 0 {
            *rng = local;
        }
        // `LootTable.fill` : empile dans les slots de même item, puis remplit
        // les premiers slots libres (comme `ChestState::fill`).
        let n = self.inventory.len();
        if n == 0 {
            return true;
        }
        for stack in stacks {
            if stack.is_empty() {
                continue;
            }
            let mut remaining = stack.count as u32;
            for slot in self.inventory.iter_mut() {
                if remaining == 0 {
                    break;
                }
                if slot.same_kind(stack) && slot.count < crate::inventory::MAX_STACK {
                    let space = (crate::inventory::MAX_STACK - slot.count) as u32;
                    let moved = remaining.min(space);
                    slot.count += moved as u8;
                    remaining -= moved;
                }
            }
            let mut stack = stack;
            while remaining > 0 {
                let Some(slot) = self.inventory.iter().position(|s| s.is_empty()) else {
                    break;
                };
                let moved = remaining.min(crate::inventory::MAX_STACK as u32);
                stack.count = moved as u8;
                self.inventory[slot] = stack;
                if let Some(meta) = self.inventory_meta.get_mut(slot) {
                    *meta = None;
                }
                if let Some(raw) = self.inventory_raw.get_mut(slot) {
                    *raw = None;
                }
                remaining -= moved;
            }
        }
        true
    }

    /// Siège libre ? Faux si déjà occupé ou passager déjà à bord.
    pub fn add_passenger(&mut self, passenger: PassengerId) -> bool {
        if self.passengers[0].is_none() && self.passengers[0] != Some(passenger) {
            self.passengers[0] = Some(passenger);
            true
        } else {
            false
        }
    }

    /// Éjecte le passager (s'il correspond) et renvoie l'événement.
    pub fn eject_passenger(&mut self, passenger: PassengerId) -> Option<VehicleEvent> {
        if self.passengers[0] == Some(passenger) {
            self.passengers[0] = None;
            Some(VehicleEvent::Eject { passenger })
        } else {
            None
        }
    }

    pub fn passenger_count(&self) -> usize {
        usize::from(self.passengers[0].is_some())
    }

    /// `AbstractMinecart.getPassengersRidingOffset()` = 0.
    pub fn passengers_riding_offset(&self) -> f32 {
        0.0
    }

    /// AABB d'un wagonnet (`EntityType.MINECART.sized(0.98F, 0.7F)`), centre
    /// en x/z et `position.y` au sol comme `Entity.makeBoundingBox`.
    pub fn aabb(&self) -> [f32; 6] {
        let hw = MINECART_WIDTH * 0.5;
        [
            self.position.x - hw,
            self.position.y,
            self.position.z - hw,
            self.position.x + hw,
            self.position.y + MINECART_HEIGHT,
            self.position.z + hw,
        ]
    }

    /// `AbstractMinecart.hurt` : inverse `hurt_dir`, remet `hurt_time` à 10,
    /// ajoute `amount × 10` à `damage` ; retourne `damage > 40` (destruction).
    pub fn hurt(&mut self, amount: f32) -> bool {
        self.hurt_dir = -self.hurt_dir;
        self.hurt_time = 10;
        self.damage += amount * 10.0;
        self.damage > 40.0
    }

    /// Démarre l'amorçage TNT (rail activateur ou `/summon`).
    pub fn prime_tnt(&mut self) -> bool {
        if self.kind == MinecartKind::Tnt && self.fuse.is_none() {
            self.fuse = Some(MINECART_TNT_FUSE);
            true
        } else {
            false
        }
    }

    /// Insère une pile dans l'inventaire (fusion puis slot vide). Renvoie le
    /// reliquat non inséré (`None` si tout est entré).
    pub fn insert_item(&mut self, stack: ItemStack) -> Option<ItemStack> {
        if stack.is_empty() || self.inventory.is_empty() {
            return Some(stack);
        }
        let mut remaining = stack;
        // 1) fusion dans les piles de même type non pleines.
        for slot in &mut self.inventory {
            if remaining.count == 0 {
                break;
            }
            if !slot.is_empty() && slot.same_kind(remaining) {
                let max = slot.max_stack();
                if slot.count < max {
                    let space = max - slot.count;
                    let moved = space.min(remaining.count);
                    slot.count += moved;
                    remaining.count -= moved;
                }
            }
        }
        // 2) slots vides.
        for slot in 0..self.inventory.len() {
            if remaining.count == 0 {
                break;
            }
            if self.inventory[slot].is_empty() {
                let moved = remaining.count.min(self.inventory[slot].max_stack());
                self.inventory[slot] = ItemStack {
                    count: moved,
                    ..remaining
                };
                if let Some(meta) = self.inventory_meta.get_mut(slot) {
                    *meta = None;
                }
                if let Some(raw) = self.inventory_raw.get_mut(slot) {
                    *raw = None;
                }
                remaining.count -= moved;
            }
        }
        if remaining.count == 0 {
            None
        } else {
            Some(remaining)
        }
    }

    /// Retire la pile d'un slot (vide si l'index est hors bornes).
    pub fn extract_item(&mut self, slot: usize) -> Option<ItemStack> {
        let stack = self.inventory.get_mut(slot)?;
        if stack.is_empty() {
            return None;
        }
        let out = *stack;
        *stack = ItemStack::EMPTY;
        if let Some(meta) = self.inventory_meta.get_mut(slot) {
            *meta = None;
        }
        if let Some(raw) = self.inventory_raw.get_mut(slot) {
            *raw = None;
        }
        Some(out)
    }

    /// Lit le rail sous le wagonnet (case courante puis case juste en dessous).
    fn rail_under(&self, world: &World) -> Option<(Vector3<f32>, RailInfo)> {
        let x = self.position.x.floor() as i32;
        let z = self.position.z.floor() as i32;
        let y = self.position.y.floor() as i32;
        let mut found = None;
        for rail_y in [y, y - 1] {
            let block = world.get_block_world(x, rail_y, z);
            let name = crate::minecraft_data::block_name(block);
            if let Some(kind) = RailKind::from_block_name(name) {
                let state = world.get_state_world(x, rail_y, z);
                let shape = crate::world::block::property(state, "shape")
                    .filter(|s| !s.is_empty())
                    .unwrap_or("north_south");
                let powered = crate::world::block::property(state, "powered")
                    .map(|p| p == "true")
                    .unwrap_or(false);
                found = Some((
                    Vector3::new(x as f32 + 0.5, rail_y as f32 + 0.0625, z as f32 + 0.5),
                    RailInfo {
                        kind,
                        powered,
                        shape,
                    },
                ));
                break;
            }
        }
        found
    }

    /// `AbstractMinecart.tick` → `checkInsideBlocks` → `HoneyBlock.entityInside` :
    /// glissement le long du miel puis `maybeDoSlideEffects` (deux tirages
    /// `nextInt(5)` : son puis particules). Même logique que le bateau ;
    /// `onGround` vient de `on_ground_at` (aucun drapeau séparé dans `Minecart`).
    pub fn apply_honey_slide(&mut self, world: &World, rng: &mut u32) -> Option<VehicleEvent> {
        let aabb = self.aabb();
        let on_ground = self.on_ground_at(world);
        if crate::world::block::environment::entity_inside_honey_slide(
            world,
            [aabb[0], aabb[1], aabb[2]],
            [aabb[3], aabb[4], aabb[5]],
            [self.position.x, self.position.y, self.position.z],
            on_ground,
            MINECART_WIDTH,
            &mut self.velocity,
            None,
        ) {
            let (sound, particles) = honey_slide_rolls(rng);
            Some(VehicleEvent::HoneySlide {
                position: self.position,
                sound,
                particles,
            })
        } else {
            None
        }
    }

    /// `Entity.isInWater` (approximation par le fluide aux pieds).
    fn in_water(&self, world: &World) -> bool {
        let (x, y, z) = (
            self.position.x.floor() as i32,
            self.position.y.floor() as i32,
            self.position.z.floor() as i32,
        );
        water_height_at(world, x, y, z).is_some()
    }

    /// `Entity.onGround` : un support existe sous la position.
    fn on_ground_at(&self, world: &World) -> bool {
        ground_top(world, &self.position).is_some_and(|ground| self.position.y <= ground + 1.0e-3)
    }

    /// Un tick de physique sur/dans le monde.
    pub fn tick(&mut self, world: &World) -> Vec<VehicleEvent> {
        let from = self.position;
        self.prev_position = self.position;
        self.prev_yaw = crate::render::entity::vehicle::minecart_yaw(self);
        self.prev_pitch = crate::render::entity::vehicle::minecart_pitch(self);
        let mut events = Vec::new();

        // `Entity.baseTick`/`AbstractMinecart.tick` : `tickCount++`.
        self.tick_count = self.tick_count.wrapping_add(1);
        // `AbstractMinecart.tick` (l.264-270).
        if self.hurt_time > 0 {
            self.hurt_time -= 1;
        }
        if self.damage > 0.0 {
            self.damage = (self.damage - 1.0).max(0.0);
        }
        self.detector_powered = false;
        self.activator_powered = false;
        let rail = self.rail_under(world);
        self.rail = rail.map(|(_, info)| info);
        self.rail_pos = rail.map(|(center, _)| {
            (
                center.x.floor() as i32,
                center.y.floor() as i32,
                center.z.floor() as i32,
            )
        });
        self.on_rail = rail.is_some();

        if let Some((rail_pos, info)) = rail {
            // `moveAlongTrack` : Y du rail (+1 pour un rail ascendant).
            let ascending = info.shape.starts_with("ascending_");
            self.position.y = if ascending {
                rail_pos.y - 0.0625 + 1.0
            } else {
                rail_pos.y
            };

            // Direction de sortie du rail (`exits`) et signe de la vitesse.
            let (dx, dz) = rail_axis(info.shape, self.velocity);
            let along = self.velocity.x * dx + self.velocity.z * dz;
            let horiz =
                (self.velocity.x * self.velocity.x + self.velocity.z * self.velocity.z).sqrt();
            // `d8 = min(2.0, horizontalDistance)` : la vitesse est réorientée
            // sur l'axe du rail, magnitude `d8`.
            let mag = horiz.min(MINECART_TRACK_MAX_ALIGN_SPEED);
            let signed = if along < 0.0 { -mag } else { mag };

            // Impulsion des rails en pente (`d3 = 0.0078125`, opposée à la
            // montée) — appliquée à la vitesse alignée.
            let slope_sign = match info.shape {
                "ascending_east" => -1.0,
                "ascending_west" => 1.0,
                "ascending_north" => 1.0,
                "ascending_south" => -1.0,
                _ => 0.0,
            };
            let mut speed = signed + slope_sign * MINECART_ASCENDING_IMPULSE;

            match info.kind {
                // `flag1` : rail propulsé **non** alimenté (`moveAlongTrack`).
                RailKind::Powered if !info.powered => {
                    if speed.abs() < MINECART_UNPOWERED_STOP {
                        speed = 0.0;
                    } else {
                        speed *= MINECART_UNPOWERED_BRAKE;
                    }
                }
                RailKind::Detector => {
                    self.detector_powered = info.powered;
                    events.push(VehicleEvent::Activate { kind: self.kind });
                }
                RailKind::Activator if info.powered => {
                    self.activator_powered = true;
                    if self.kind == MinecartKind::Tnt {
                        self.prime_tnt();
                    }
                    if self.kind == MinecartKind::Hopper {
                        // `MinecartHopper.activateMinecart(..., powered=true)` :
                        // `flag = !powered` → `setEnabled(false)`.
                        self.enabled = false;
                    }
                    events.push(VehicleEvent::Activate { kind: self.kind });
                }
                // `MinecartHopper.activateMinecart(..., false)` : réactive le
                // wagonnet-entonnoir dès qu'il repasse sur un rail activateur
                // non alimenté.
                RailKind::Activator => {
                    if self.kind == MinecartKind::Hopper {
                        self.enabled = true;
                    }
                }
                RailKind::Rail | RailKind::Powered => {}
            }

            // `applyNaturalSlowdown` (`AbstractMinecart.java:553-562`) :
            // le wagonnet-fourneau surcharge la méthode (poussée de carburant
            // ajoutée avant le ralentissement commun), cf. plus bas.
            let furnace = self.kind == MinecartKind::Furnace;
            let in_water = self.in_water(world);
            let friction = if self.passenger_count() > 0 {
                MINECART_VEHICLE_FRICTION
            } else {
                MINECART_EMPTY_FRICTION
            };
            if !furnace {
                speed *= friction;
                if in_water {
                    speed *= MINECART_WATER_SLOWDOWN;
                }
            }

            // Rail propulsé alimenté : `+0.06` **après** le ralentissement
            // (`AbstractMinecart.java:511-540`). Au repos, Vanilla ne démarre
            // que si un conducteur de redstone borde le rail (`±0.02`).
            if matches!(info.kind, RailKind::Powered) && info.powered {
                if speed.abs() > 0.01 {
                    speed += speed.signum() * MINECART_POWERED_ACCEL;
                } else if let Some(push) = powered_rail_push(world, &self.position, info.shape) {
                    speed = push;
                }
            }

            // `move` : `d24 * vitesse` borné par `getMaxSpeed()`.
            let max_speed = if furnace {
                if in_water {
                    FURNACE_MAX_SPEED_WATER
                } else {
                    FURNACE_MAX_SPEED
                }
            } else if in_water {
                MINECART_MAX_SPEED_WATER
            } else {
                MINECART_MAX_SPEED
            };
            let d24 = if self.passenger_count() > 0 {
                MINECART_RIDDEN_MOVE_FACTOR
            } else {
                1.0
            };
            let travel = (speed * d24).clamp(-max_speed, max_speed);
            if furnace {
                // `MinecartFurnace.applyNaturalSlowdown` puis
                // `AbstractMinecart.applyNaturalSlowdown`.
                let mut vx = dx as f64 * travel as f64;
                let mut vz = dz as f64 * travel as f64;
                let push_sqr = self.push_x * self.push_x + self.push_z * self.push_z;
                if push_sqr > 1.0e-7 {
                    let mag = push_sqr.sqrt();
                    self.push_x /= mag;
                    self.push_z /= mag;
                    vx = vx * 0.8 + self.push_x;
                    vz = vz * 0.8 + self.push_z;
                    if in_water {
                        vx *= 0.1;
                        vz *= 0.1;
                    }
                } else {
                    vx *= 0.98;
                    vz *= 0.98;
                }
                vx *= friction as f64;
                vz *= friction as f64;
                if in_water {
                    vx *= MINECART_WATER_SLOWDOWN as f64;
                    vz *= MINECART_WATER_SLOWDOWN as f64;
                }
                // `MinecartFurnace.moveAlongTrack` : réaligne la poussée sur la
                // direction réelle du mouvement en conservant sa norme.
                let v_sqr = vx * vx + vz * vz;
                let push_sqr = self.push_x * self.push_x + self.push_z * self.push_z;
                if push_sqr > 1.0e-4 && v_sqr > 0.001 {
                    let v_mag = v_sqr.sqrt();
                    let p_mag = push_sqr.sqrt();
                    self.push_x = vx / v_mag * p_mag;
                    self.push_z = vz / v_mag * p_mag;
                }
                // Le déplacement réel est borné par `move` (`getMaxSpeed()`,
                // ici 4/20 ou 3/20) axe par axe, comme les autres wagonnets.
                self.velocity.x = vx.clamp(-max_speed as f64, max_speed as f64) as f32;
                self.velocity.z = vz.clamp(-max_speed as f64, max_speed as f64) as f32;
                self.velocity.y = 0.0;
            } else {
                self.velocity.x = dx * travel;
                self.velocity.z = dz * travel;
                self.velocity.y = 0.0;
            }
        } else {
            // `comeOffTrack` (`AbstractMinecart.java:370-383`).
            let clamp = MINECART_COME_OFF_CLAMP;
            self.velocity.x = self.velocity.x.clamp(-clamp, clamp);
            self.velocity.z = self.velocity.z.clamp(-clamp, clamp);
            if self.on_ground_at(world) {
                self.velocity.x *= MINECART_GROUND_FRICTION;
                self.velocity.z *= MINECART_GROUND_FRICTION;
            }
            self.velocity.y -= GRAVITY;
            if !self.on_ground_at(world) {
                self.velocity.x *= MINECART_AIR_FRICTION;
                self.velocity.z *= MINECART_AIR_FRICTION;
            }
            self.snap_to_ground(world, &mut events);
        }

        // `MinecartTNT.tick` : `--fuse`, explosion à zéro avec la vitesse
        // horizontale courante (`horizontalDistanceSqr`).
        if let Some(fuse) = self.fuse {
            if fuse == 0 {
                self.fuse = None;
                let speed_sqr =
                    self.velocity.x * self.velocity.x + self.velocity.z * self.velocity.z;
                let radius = tnt_explosion_radius(speed_sqr, &mut self.rng);
                events.push(VehicleEvent::Explode {
                    position: self.position,
                    radius,
                });
                self.velocity = Vector3::new(0.0, 0.0, 0.0);
            } else {
                self.fuse = Some(fuse - 1);
            }
        }

        self.position += self.velocity;

        // `MinecartFurnace.tick` (après `super.tick()`).
        if self.kind == MinecartKind::Furnace {
            if self.fuel > 0 {
                self.fuel -= 1;
            }
            if self.fuel <= 0 {
                self.push_x = 0.0;
                self.push_z = 0.0;
            }
            if self.has_fuel()
                && crate::entity::rand_int(&mut self.rng, FURNACE_SMOKE_DENOMINATOR) == 0
            {
                events.push(VehicleEvent::Smoke {
                    position: Vector3::new(
                        self.position.x,
                        self.position.y + 0.8,
                        self.position.z,
                    ),
                });
            }
        }

        if (self.position - from).magnitude2() > 1.0e-8 {
            events.push(VehicleEvent::Move {
                from,
                to: self.position,
            });
        }
        events
    }

    fn snap_to_ground(&mut self, world: &World, events: &mut Vec<VehicleEvent>) {
        let ground = ground_top(world, &self.position);
        if let Some(ground) = ground {
            if self.position.y < ground {
                if self.velocity.y < -0.5 {
                    events.push(VehicleEvent::Damage {
                        amount: (-self.velocity.y - 0.5).max(0.0),
                    });
                }
                self.position.y = ground;
                self.velocity.y = 0.0;
            }
        }
    }
}

/// `AbstractMinecart.moveAlongTrack` : démarrage au repos sur rail propulsé
/// alimenté quand un conducteur de redstone borde le rail (`±0.02`,
/// `AbstractMinecart.java:517-539`). Renvoie la vitesse signée le long de
/// l'axe du rail.
fn powered_rail_push(world: &World, position: &Vector3<f32>, shape: &str) -> Option<f32> {
    let x = position.x.floor() as i32;
    let z = position.z.floor() as i32;
    let y = position.y.floor() as i32;
    let conductor = |bx: i32, bz: i32| {
        let state = world.get_state_world(bx, y, bz);
        let block = crate::world::block::block_of_state(state);
        block != BLOCK_AIR && crate::world::fluid::fluid_of_state(state).is_none()
    };
    if shape.contains("east") || shape.contains("west") {
        if conductor(x - 1, z) {
            Some(0.02)
        } else if conductor(x + 1, z) {
            Some(-0.02)
        } else {
            None
        }
    } else if shape.contains("north") || shape.contains("south") {
        if conductor(x, z - 1) {
            Some(0.02)
        } else if conductor(x, z + 1) {
            Some(-0.02)
        } else {
            None
        }
    } else {
        None
    }
}

/// Axe `(x, z)` d'un rail, dans le sens courant du wagonnet. Les courbes
/// choisissent l'axe dominant de la vitesse (ou l'axe par défaut de la forme).
fn rail_axis(shape: &str, velocity: Vector3<f32>) -> (f32, f32) {
    let default_x = shape.contains("east") || shape.contains("west") || shape.contains("_x");
    let abs_x = velocity.x.abs();
    let abs_z = velocity.z.abs();
    let along_x = if abs_x > 1.0e-5 || abs_z > 1.0e-5 {
        abs_x >= abs_z
    } else {
        default_x
    };
    if along_x {
        (1.0, 0.0)
    } else {
        (0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::default_state;
    use crate::world::chunk::{Chunk, BLOCK_STONE};
    use crate::world::world::World;
    use std::sync::{Arc, Mutex};

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    /// Monde vide avec les chunks autour de l'origine (pas de terrain généré).
    fn empty_world() -> World {
        data();
        let mut world = World::new();
        for (cx, cz) in [(0, 0), (-1, 0), (0, -1), (-1, -1)] {
            world
                .chunks
                .insert((cx, cz), Arc::new(Mutex::new(Chunk::new(cx, cz))));
        }
        world
    }

    fn set_block(world: &mut World, x: i32, y: i32, z: i32, name: &str) {
        let id = crate::minecraft_data::id_by_name(name).unwrap_or_else(|| panic!("{name}"));
        world.set_block_world(x, y, z, id);
    }

    fn set_rail(world: &mut World, x: i32, y: i32, z: i32, shape: &str, powered: bool) {
        let id = if powered {
            crate::minecraft_data::id_by_name("powered_rail").expect("powered_rail")
        } else {
            crate::minecraft_data::id_by_name("rail").expect("rail")
        };
        let state = if powered {
            crate::world::block::state_with(id, &[("shape", shape), ("powered", "true")])
        } else {
            crate::world::block::state_with(id, &[("shape", shape)])
        }
        .unwrap_or_else(|| default_state(id));
        world.set_state_world(x, y, z, state);
    }

    #[test]
    fn boat_floats_at_water_surface_without_sinking() {
        let mut world = empty_world();
        for y in 60..=63 {
            set_block(&mut world, 0, y, 0, "water");
        }
        let mut boat = Boat::new(BoatKind::Oak, Vector3::new(0.5, 63.2, 0.5));
        assert!(boat.in_water(&world));
        let start_y = boat.position.y;
        for _ in 0..80 {
            boat.tick(&world);
        }
        assert!(
            boat.position.y > start_y,
            "le bateau remonte vers la surface"
        );
        // Équilibre `Boat.floatBoat` : `waterLevel - y = 0.65 * 0.5625`
        // (gravité -0.04 compensée par `d2 * 0.061538…`), surface à 63 + 8/9.
        let surface = 63.0 + 8.0 / 9.0;
        let expected = surface - 0.65 * BOAT_HEIGHT;
        assert!(
            (boat.position.y - expected).abs() < 0.02,
            "flottaison à la surface ({}, attendu {expected})",
            boat.position.y
        );
        assert!(boat.position.y < surface, "la coque affleure sans couler");
        assert!(boat.velocity.y.abs() < 0.01, "vitesse verticale stabilisée");
        assert_eq!(boat.status, BoatStatus::InWater);
        assert_eq!(boat.water_ticks, 80);
    }

    #[test]
    fn boat_on_land_stays_on_ground_and_uses_friction() {
        let mut world = empty_world();
        for x in -2..=2 {
            for z in -2..=2 {
                set_block(&mut world, x, 62, z, "stone");
            }
        }
        let mut boat = Boat::new(BoatKind::Oak, Vector3::new(0.5, 63.0, 0.5));
        boat.velocity.x = 0.4;
        for _ in 0..20 {
            boat.tick(&world);
        }
        assert!(!boat.in_water(&world));
        assert!((boat.position.y - 63.0).abs() < 1.0e-4, "pas d'enfoncement");
        assert!(
            boat.velocity.x < 0.1,
            "friction de sol ({})",
            boat.velocity.x
        );
    }

    /// `Boat.getWaterLevelAbove` (source 8/9) et `Boat.clampRotation`
    /// (`±105°`, `Mth.wrapDegrees`).
    #[test]
    fn boat_water_level_above_and_passenger_clamp_rotation() {
        let mut world = empty_world();
        for y in 60..=63 {
            set_block(&mut world, 0, y, 0, "water");
        }
        let mut boat = Boat::new(BoatKind::Oak, Vector3::new(0.5, 63.2, 0.5));
        assert!(boat.check_in_water(&world));
        let level = boat.get_water_level_above(&world);
        assert!(
            (level - (63.0 + 8.0 / 9.0)).abs() < 1.0e-4,
            "surface au-dessus de la coque ({level})"
        );

        // Passager à +150° : ramené à +105° ; dans la plage : inchangé.
        assert!((boat.clamp_rotation(150.0) - 105.0).abs() < 1.0e-4);
        assert!((boat.clamp_rotation(-150.0) + 105.0).abs() < 1.0e-4);
        assert!((boat.clamp_rotation(60.0) - 60.0).abs() < 1.0e-4);
        // Passage par ±180° (`wrapDegrees`) : 350 → 10 = +20°.
        boat.yaw = 350.0;
        assert!((boat.clamp_rotation(10.0) - 10.0).abs() < 1.0e-4);
    }

    /// `Boat.getGroundFriction` : 0.6 par défaut, 0.98 sur glace, 0.989 sur
    /// glace bleue (valeurs `Blocks.java`).
    #[test]
    fn boat_ground_friction_reads_block_friction() {
        let mut world = empty_world();
        set_block(&mut world, 0, 62, 0, "stone");
        let boat = Boat::new(BoatKind::Oak, Vector3::new(0.5, 63.0, 0.5));
        assert!((boat.get_ground_friction(&world) - 0.6).abs() < 1.0e-5);
        set_block(&mut world, 0, 62, 0, "ice");
        assert!((boat.get_ground_friction(&world) - 0.98).abs() < 1.0e-5);
        set_block(&mut world, 0, 62, 0, "blue_ice");
        assert!((boat.get_ground_friction(&world) - 0.989).abs() < 1.0e-5);
    }

    /// `MinecartTNT.explode` : rayon `4.0 + rand * 1.5 * min(√v², 5)` ;
    /// bornes, plafond de vitesse et déterminisme de graine.
    #[test]
    fn tnt_explosion_radius_vanilla_bounds_and_determinism() {
        // Vitesse nulle : rayon exactement 4.0 quelle que soit la graine.
        for seed in [1u32, 42, 0xDEAD_BEEF] {
            let mut rng = seed;
            assert_eq!(tnt_explosion_radius(0.0, &mut rng), 4.0);
        }
        // Vitesse 2 : rayon dans [4, 7).
        let mut a = 12345u32;
        let r = tnt_explosion_radius(4.0, &mut a);
        assert!((4.0..7.0).contains(&r), "rayon borné ({r})");
        // Même graine ⇒ même rayon.
        let mut b = 12345u32;
        assert_eq!(tnt_explosion_radius(4.0, &mut b), r);
        // Vitesse énorme : d0 plafonné à 5 → rayon < 11.5.
        let mut c = 12345u32;
        let big = tnt_explosion_radius(10_000.0, &mut c);
        assert!((4.0..11.5).contains(&big), "plafond de vitesse ({big})");
    }

    /// Mèche TNT Vanilla : `primeFuse` = 80 ticks, explosion avec le rayon de
    /// `MinecartTNT` (4.0 à vitesse nulle).
    #[test]
    fn tnt_minecart_fuse_explodes_with_vanilla_radius() {
        let world = empty_world();
        let mut cart = Minecart::with_rng(MinecartKind::Tnt, Vector3::new(2.5, 90.0, 2.5), 7);
        assert!(cart.prime_tnt());
        let mut exploded = None;
        // `fuse = 80` puis `--fuse` à chaque tick : l'explosion tombe au
        // 81ᵉ tick (`else if (fuse == 0)`).
        for tick in 0..=MINECART_TNT_FUSE as u32 + 1 {
            for event in cart.tick(&world) {
                if let VehicleEvent::Explode { radius, .. } = event {
                    exploded = Some((tick, radius));
                }
            }
            if cart.fuse.is_none() {
                break;
            }
        }
        let (tick, radius) = exploded.expect("explosion après la mèche");
        assert_eq!(tick, MINECART_TNT_FUSE as u32, "mèche de 80 ticks");
        assert_eq!(radius, MINECART_TNT_RADIUS_BASE);
        assert!(cart.fuse.is_none());
    }

    #[test]
    fn boat_paddle_and_two_passenger_seats() {
        let mut boat = Boat::new(BoatKind::Birch, Vector3::new(0.0, 64.0, 0.0));
        boat.paddle(1.0, 0.0);
        assert!(boat.velocity.x > 0.0, "lacet 0 = +X");
        assert!(boat.add_passenger(7));
        assert!(boat.add_passenger(9));
        assert!(!boat.add_passenger(11), "deux sièges seulement");
        assert_eq!(boat.passenger_count(), 2);
        assert_eq!(
            boat.eject_passenger(7),
            Some(VehicleEvent::Eject { passenger: 7 })
        );
        assert!(boat.add_passenger(11));
        assert_eq!(boat.passenger_count(), 2);
        assert_eq!(boat.eject_passenger(999), None);
    }

    #[test]
    fn minecart_follows_east_west_rail_and_stays_on_axis() {
        let mut world = empty_world();
        set_block(&mut world, 0, 62, 0, "stone");
        set_rail(&mut world, 0, 63, 0, "east_west", false);
        set_rail(&mut world, 1, 63, 0, "east_west", false);
        let mut cart = Minecart::new(MinecartKind::Rideable, Vector3::new(0.5, 63.0625, 0.5));
        cart.velocity = Vector3::new(0.2, 0.0, 0.0);
        let events = cart.tick(&world);
        assert!(cart.on_rail);
        assert_eq!(cart.rail.map(|r| r.kind), Some(RailKind::Rail));
        assert!(cart.velocity.x > 0.0);
        assert_eq!(cart.velocity.z, 0.0, "aligné sur l'axe est-ouest");
        assert!(events
            .iter()
            .any(|e| matches!(e, VehicleEvent::Move { .. })));
        assert!((cart.position.y - 63.0625).abs() < 1.0e-5);
    }

    #[test]
    fn minecart_powered_rail_accelerates_and_reaches_cap() {
        let mut world = empty_world();
        set_block(&mut world, 0, 62, 0, "stone");
        for x in 0..8 {
            set_rail(&mut world, x, 63, 0, "east_west", true);
        }
        let mut cart = Minecart::new(MinecartKind::Rideable, Vector3::new(0.5, 63.0625, 0.5));
        // Un wagonnet au repos ne démarre pas sur un rail propulsé seul
        // (`moveAlongTrack` exige un conducteur de redstone voisin) : on part
        // avec une vitesse initiale, puis `+0.06` par tick.
        cart.velocity = Vector3::new(0.2, 0.0, 0.0);
        let mut speeds = Vec::new();
        for _ in 0..15 {
            cart.tick(&world);
            speeds.push(cart.velocity.x);
        }
        assert!(speeds[0] > 0.2, "accélération propulsée ({speeds:?})");
        assert!(
            *speeds.last().unwrap() > speeds[0],
            "accélération croissante ({speeds:?})"
        );
        assert!(
            (cart.velocity.x - MINECART_MAX_SPEED).abs() < 1.0e-5,
            "plafond 8/20"
        );
    }

    #[test]
    fn minecart_without_rail_does_not_panic() {
        let world = empty_world();
        let mut cart = Minecart::new(MinecartKind::Chest, Vector3::new(2.5, 90.0, 2.5));
        for _ in 0..10 {
            let _ = cart.tick(&world);
        }
        assert!(!cart.on_rail);
        assert!(cart.position.y < 90.0, "gravité hors rail");
    }

    #[test]
    fn minecart_detector_and_activator_hooks_emit_activate() {
        let mut world = empty_world();
        set_block(&mut world, 0, 62, 0, "stone");
        let id = crate::minecraft_data::id_by_name("detector_rail").expect("detector_rail");
        let state =
            crate::world::block::state_with(id, &[("shape", "east_west"), ("powered", "true")])
                .unwrap();
        world.set_state_world(0, 63, 0, state);
        let mut cart = Minecart::new(MinecartKind::Rideable, Vector3::new(0.5, 63.0625, 0.5));
        let events = cart.tick(&world);
        assert!(cart.detector_powered);
        assert!(events
            .iter()
            .any(|e| matches!(e, VehicleEvent::Activate { .. })));

        let id = crate::minecraft_data::id_by_name("activator_rail").expect("activator_rail");
        let state =
            crate::world::block::state_with(id, &[("shape", "east_west"), ("powered", "true")])
                .unwrap();
        world.set_state_world(0, 63, 0, state);
        let mut tnt = Minecart::new(MinecartKind::Tnt, Vector3::new(0.5, 63.0625, 0.5));
        let events = tnt.tick(&world);
        assert!(tnt.activator_powered);
        assert_eq!(tnt.fuse, Some(MINECART_TNT_FUSE - 1));
        assert!(events
            .iter()
            .any(|e| matches!(e, VehicleEvent::Activate { .. })));
    }

    #[test]
    fn minecart_hopper_activator_rail_toggles_enabled() {
        let mut world = empty_world();
        set_block(&mut world, 0, 62, 0, "stone");
        let id = crate::minecraft_data::id_by_name("activator_rail").expect("activator_rail");
        let powered = crate::world::block::state_with(id, &[("shape", "east_west"), ("powered", "true")]).unwrap();
        world.set_state_world(0, 63, 0, powered);
        let mut cart = Minecart::new(MinecartKind::Hopper, Vector3::new(0.5, 63.0625, 0.5));
        assert!(cart.enabled);
        cart.tick(&world);
        assert!(!cart.enabled, "rail activateur alimenté désactive");

        let unpowered = crate::world::block::state_with(id, &[("shape", "east_west"), ("powered", "false")]).unwrap();
        world.set_state_world(0, 63, 0, unpowered);
        cart.tick(&world);
        assert!(cart.enabled, "rail activateur non alimenté réactive");
    }

    #[test]
    fn minecart_inventory_sizes_and_transfer() {
        let mut chest = Minecart::new(MinecartKind::Chest, Vector3::new(0.0, 64.0, 0.0));
        assert_eq!(chest.inventory.len(), 27);
        let stack = ItemStack::new(BLOCK_STONE, 32);
        assert_eq!(chest.insert_item(stack), None);
        let taken = chest.extract_item(0).expect("pile");
        assert_eq!(taken.count, 32);
        assert!(chest.extract_item(0).is_none());
        assert_eq!(
            Minecart::new(MinecartKind::Hopper, Vector3::new(0.0, 64.0, 0.0))
                .inventory
                .len(),
            5
        );
        assert_eq!(
            Minecart::new(MinecartKind::Furnace, Vector3::new(0.0, 64.0, 0.0))
                .inventory
                .len(),
            3
        );
        assert!(
            Minecart::new(MinecartKind::Rideable, Vector3::new(0.0, 64.0, 0.0))
                .inventory
                .is_empty()
        );
    }

    #[test]
    fn boat_control_matches_vanilla_paddle_inputs() {
        let mut boat = Boat::new(BoatKind::Oak, Vector3::new(0.0, 64.0, 0.0));
        assert!(boat.add_passenger(0));
        // `Boat.controlBoat` : avant ajoute 0.04 le long du lacet.
        boat.set_input(false, false, true, false);
        boat.control_boat();
        assert!((boat.velocity.x - 0.04).abs() < 1.0e-6);
        assert!((boat.velocity.z).abs() < 1.0e-6);
        assert_eq!(boat.paddle_state, [true, true]);
        assert!((boat.yaw).abs() < 1.0e-6);

        // Droite seule : un degré de rotation + 0.005 de poussée latérale.
        let mut turn = Boat::new(BoatKind::Oak, Vector3::new(0.0, 64.0, 0.0));
        assert!(turn.add_passenger(0));
        turn.set_input(false, true, false, false);
        turn.control_boat();
        assert!((turn.delta_rotation - 1.0).abs() < 1.0e-6);
        assert!((turn.yaw - 1.0).abs() < 1.0e-6);
        assert!((turn.velocity.x - 1.0f32.to_radians().cos() * 0.005).abs() < 1.0e-6);

        // Sans passager, aucune pagaie ni mouvement (`isVehicle`).
        let mut empty = Boat::new(BoatKind::Oak, Vector3::new(0.0, 64.0, 0.0));
        empty.set_input(false, false, true, false);
        empty.control_boat();
        assert_eq!(empty.velocity, Vector3::new(0.0, 0.0, 0.0));
        assert_eq!(empty.paddle_state, [false, false]);
    }

    #[test]
    fn boat_riding_offsets_vanilla() {
        assert_eq!(boat_riding_offset(false), -0.1);
        assert_eq!(boat_riding_offset(true), 0.25);
        let mut boat = Boat::new(BoatKind::Oak, Vector3::new(0.0, 64.0, 0.0));
        assert!(boat.add_passenger(0));
        assert_eq!(boat.seat_x_offset(0), 0.0, "siège unique centré");
        assert!(boat.add_passenger(1));
        assert_eq!(boat.seat_x_offset(0), 0.2);
        assert_eq!(boat.seat_x_offset(1), -0.6);
        assert_eq!(
            Boat::new(BoatKind::Bamboo, Vector3::new(0.0, 64.0, 0.0)).passengers_riding_offset(),
            0.25
        );
    }

    #[test]
    fn horse_input_jump_and_travel_vanilla() {
        // `getRiddenInput` : latéral ×0.5, arrière ×0.25.
        let fwd = horse_ridden_input(1.0, 0.0);
        assert_eq!(fwd, Vector3::new(0.0, 0.0, 1.0));
        let back = horse_ridden_input(-1.0, 1.0);
        assert_eq!(back, Vector3::new(0.5, 0.0, -0.25));

        // `onPlayerJump` : 100 % → 1.0 ; 0 % → 0.4 ; 90 % → 1.0.
        assert_eq!(horse_jump_pending_scale(100.0), 1.0);
        assert!((horse_jump_pending_scale(0.0) - 0.4).abs() < 1.0e-6);
        assert!((horse_jump_pending_scale(45.0) - 0.6).abs() < 1.0e-6);

        // Charge : 5 ticks → 0.5 ; 10 ticks → 1.0 (branche
        // `0.8 + 2/(ticks−9)*0.1`).
        assert_eq!(horse_jump_charge_scale(5), 0.5);
        assert!((horse_jump_charge_scale(10) - 1.0).abs() < 1.0e-6);

        // Saut : `JUMP_STRENGTH × échelle`.
        assert!((horse_jump_velocity(0.7, 1.0) - 0.7).abs() < 1.0e-6);

        // `horse_travel` avance le long du lacet (0 = +X), puis friction 0.546.
        let mut v = Vector3::new(0.0, 0.0, 0.0);
        horse_travel(&mut v, 0.0, fwd, true, 0.6);
        assert!(v.x > 0.0);
        assert!(v.z.abs() < 1.0e-6);
        assert!((v.y - (-GRAVITY * 0.98)).abs() < 1.0e-5);
    }

    #[test]
    fn minecart_single_passenger_seat() {
        let mut cart = Minecart::new(MinecartKind::Rideable, Vector3::new(0.0, 64.0, 0.0));
        assert!(cart.add_passenger(1));
        assert!(!cart.add_passenger(2));
        assert_eq!(cart.passenger_count(), 1);
        assert_eq!(
            cart.eject_passenger(1),
            Some(VehicleEvent::Eject { passenger: 1 })
        );
        assert!(cart.add_passenger(2));
    }

    /// `AbstractMinecartContainer.unpackChestVehicleLootTable` : la table de
    /// butin du `MinecartChest` (mineshaft) est tirée à la première ouverture
    /// dans les 27 slots, puis effacée ; le seed rend le tirage déterministe.
    #[test]
    fn chest_minecart_unpacks_loot_table_once() {
        assert!(crate::minecraft_data::init(), "données requises");
        let mut cart = Minecart::new(MinecartKind::Chest, Vector3::new(2.5, 65.5, 2.5));
        cart.loot_table = Some("chests/abandoned_mineshaft".to_string());
        cart.loot_table_seed = 0x0BAD_5EED;
        assert_eq!(cart.inventory.len(), 27);
        assert!(cart.inventory.iter().all(|s| s.is_empty()));
        let mut rng = 1u32;
        assert!(cart.unpack_loot(&mut rng));
        assert!(cart.loot_table.is_none(), "table effacée après tirage");
        assert_eq!(cart.loot_table_seed, 0);
        assert!(
            cart.inventory.iter().any(|s| !s.is_empty()),
            "butin déposé dans les slots"
        );
        let first: Vec<_> = cart.inventory.clone();
        // Deuxième appel : aucune table, inventaire inchangé.
        assert!(!cart.unpack_loot(&mut rng));
        assert_eq!(cart.inventory, first);
        // Même seed → même inventaire (déterminisme).
        let mut other = Minecart::new(MinecartKind::Chest, Vector3::new(0.0, 64.0, 0.0));
        other.loot_table = Some("chests/abandoned_mineshaft".to_string());
        other.loot_table_seed = 0x0BAD_5EED;
        let mut rng2 = 99u32;
        assert!(other.unpack_loot(&mut rng2));
        assert_eq!(other.inventory, first);
        // Seed 0 : consomme le RNG fourni.
        let mut cart0 = Minecart::new(MinecartKind::Chest, Vector3::new(0.0, 64.0, 0.0));
        cart0.loot_table = Some("chests/abandoned_mineshaft".to_string());
        cart0.loot_table_seed = 0;
        let mut rng3 = 5u32;
        let before = rng3;
        assert!(cart0.unpack_loot(&mut rng3));
        assert_ne!(rng3, before, "RNG consommé quand le seed est 0");
    }

    /// `MinecartFurnace.interact` : charbon/charbon de bois → +3600 ticks
    /// (plafond `fuel + 3600 <= 32000`), consommé hors créatif, puis poussée
    /// orientée du joueur vers le wagonnet si `fuel > 0` ; une main vide
    /// n'ajoute rien mais réoriente la poussée.
    #[test]
    fn furnace_interact_ajoute_carburant_et_orientee_poussee() {
        let mut cart = Minecart::new(MinecartKind::Furnace, Vector3::new(2.5, 64.0, 0.5));
        assert!(!cart.has_fuel());
        let player = Vector3::new(0.5, 64.0, 0.5);
        assert!(cart.furnace_interact(player, true, false), "charbon consommé");
        assert_eq!(cart.fuel, FURNACE_FUEL_PER_COAL as i16);
        assert!(cart.has_fuel());
        assert!((cart.push_x - 2.0).abs() < 1e-6);
        assert!((cart.push_z - 0.0).abs() < 1e-6);

        // Créatif : ajoute sans consommer.
        assert!(!cart.furnace_interact(player, true, true));
        assert_eq!(cart.fuel, 2 * FURNACE_FUEL_PER_COAL as i16);

        // Main vide avec carburant : pas d'ajout, poussée recalculée.
        let other_player = Vector3::new(2.5, 64.0, 1.5);
        assert!(!cart.furnace_interact(other_player, false, false));
        assert_eq!(cart.fuel, 2 * FURNACE_FUEL_PER_COAL as i16);
        assert!((cart.push_x - 0.0).abs() < 1e-6);
        assert!((cart.push_z + 1.0).abs() < 1e-6);

        // Plafond `fuel + 3600 <= 32000`.
        cart.fuel = 28_400;
        assert!(cart.furnace_interact(player, true, false));
        assert_eq!(cart.fuel as i32, 32_000);
        cart.fuel = 28_401;
        assert!(!cart.furnace_interact(player, true, false));
        assert_eq!(cart.fuel, 28_401);

        // Sans carburant et sans charbon : rien ne change.
        let mut empty = Minecart::new(MinecartKind::Furnace, Vector3::new(0.0, 64.0, 0.0));
        assert!(!empty.furnace_interact(player, false, false));
        assert_eq!(empty.fuel, 0);
        assert_eq!((empty.push_x, empty.push_z), (0.0, 0.0));

        // Seul le wagonnet-fourneau a du carburant.
        let mut chest = Minecart::new(MinecartKind::Chest, Vector3::new(0.0, 64.0, 0.0));
        chest.fuel = 100;
        assert!(!chest.has_fuel());
    }

    /// `MinecartFurnace.tick` : le carburant décroît de 1/tick, la poussée est
    /// remise à zéro à l'épuisement, et la fumée `LARGE_SMOKE` est tirée à
    /// 1/4 (`nextInt(4) == 0`) tant que `fuel > 0` après décrément.
    #[test]
    fn furnace_carburant_decremente_poussee_et_fumee() {
        let world = empty_world();
        let mut cart = Minecart::new(MinecartKind::Furnace, Vector3::new(2.5, 90.0, 2.5));
        cart.fuel = 3;
        cart.push_x = 1.0;
        cart.push_z = 0.5;
        let mut smoke = 0usize;
        for _ in 0..2 {
            for e in cart.tick(&world) {
                if matches!(e, VehicleEvent::Smoke { .. }) {
                    smoke += 1;
                }
            }
        }
        assert_eq!(cart.fuel, 1);
        assert_eq!((cart.push_x, cart.push_z), (1.0, 0.5));
        let _ = cart.tick(&world);
        assert_eq!(cart.fuel, 0);
        assert_eq!((cart.push_x, cart.push_z), (0.0, 0.0));
        assert!(!cart.has_fuel());

        // Longue durée : fumée ~1/4 des ticks avec carburant.
        let mut long = Minecart::new(MinecartKind::Furnace, Vector3::new(2.5, 90.0, 2.5));
        long.fuel = 1000;
        let mut smokes = 0usize;
        for _ in 0..400 {
            for e in long.tick(&world) {
                if let VehicleEvent::Smoke { position } = e {
                    smokes += 1;
                    assert!((position.y - (long.position.y + 0.8)).abs() < 1.0, "y+0.8");
                }
            }
        }
        assert!(smokes > 40 && smokes < 160, "fumée ~1/4 : {smokes}");
        let _ = smoke;
    }

    /// `MinecartFurnace.getMaxSpeed` (4/20 hors eau, 3/20 dans l'eau) et
    /// `applyNaturalSlowdown` (poussée normalisée ajoutée avant friction).
    #[test]
    fn furnace_vitesse_max_et_poussee_sur_rail() {
        let mut world = empty_world();
        set_block(&mut world, 0, 62, 0, "stone");
        for x in 0..8 {
            set_rail(&mut world, x, 63, 0, "east_west", false);
        }
        let mut cart = Minecart::new(MinecartKind::Furnace, Vector3::new(0.5, 63.0625, 0.5));
        cart.fuel = 100;
        cart.push_x = 1.0;
        cart.velocity = Vector3::new(0.2, 0.0, 0.0);
        let before = cart.position.x;
        cart.tick(&world);
        assert!(cart.position.x > before, "la poussée fait avancer");
        assert!(cart.velocity.x > 0.0);
        assert!(
            cart.velocity.x <= FURNACE_MAX_SPEED + 1.0e-6,
            "plafond fourneau 4/20"
        );

        // Sans poussée : décroissance Vanilla (`×0.98` puis friction `×0.96`).
        let mut coast = Minecart::new(MinecartKind::Furnace, Vector3::new(0.5, 63.0625, 0.5));
        coast.velocity = Vector3::new(0.2, 0.0, 0.0);
        coast.tick(&world);
        let expected = 0.2_f64 * 0.98 * 0.96;
        assert!(
            (coast.velocity.x as f64 - expected).abs() < 1.0e-5,
            "vitesse en roue libre : {} vs {expected}",
            coast.velocity.x
        );

        // Dans l'eau (rail waterloggé) : plafond 3/20.
        let mut water = empty_world();
        set_block(&mut water, 0, 62, 0, "stone");
        let rail_id = crate::minecraft_data::id_by_name("rail").unwrap();
        let wet_rail = crate::world::block::state_with(
            rail_id,
            &[("shape", "east_west"), ("waterlogged", "true")],
        )
        .expect("rail waterloggé");
        water.set_state_world(0, 63, 0, wet_rail);
        let mut wet = Minecart::new(MinecartKind::Furnace, Vector3::new(0.5, 63.0625, 0.5));
        wet.fuel = 100;
        wet.push_x = 1.0;
        wet.velocity = Vector3::new(0.2, 0.0, 0.0);
        wet.tick(&water);
        assert!(wet.in_water(&water), "le rail waterloggé compte comme eau");
        assert!(
            wet.velocity.x <= FURNACE_MAX_SPEED_WATER + 1.0e-6,
            "plafond fourneau dans l'eau 3/20 : {}",
            wet.velocity.x
        );
    }
    /// `Boat.tickBubbleColumn` : décompte 60 ticks, poussée +0,6 (sans joueur),
    /// +2,7 (avec joueur) et −0,7 avec éjection des passagers pour `drag=true`.
    #[test]
    fn boat_colonne_de_bulles_decompte_et_poussee() {
        let world = empty_world();
        let mut boat = Boat::new(BoatKind::Oak, Vector3::new(0.5, 70.0, 0.5));
        for _ in 0..60 {
            boat.on_above_bubble_column(false);
            let mut events = Vec::new();
            boat.tick_bubble_column(&world, &mut events);
            assert!(events.is_empty(), "pas d'éjection en montée");
        }
        assert_eq!(boat.bubble_time, 0);
        assert!((boat.velocity.y - 0.6).abs() < 1e-5, "poussée 0,6 ({})", boat.velocity.y);
        let mut boat = Boat::new(BoatKind::Oak, Vector3::new(0.5, 70.0, 0.5));
        boat.add_passenger(PLAYER_PASSENGER_ID);
        for _ in 0..60 {
            boat.on_above_bubble_column(false);
            let mut events = Vec::new();
            boat.tick_bubble_column(&world, &mut events);
        }
        assert!((boat.velocity.y - 2.7).abs() < 1e-5, "poussée joueur 2,7 ({})", boat.velocity.y);
        let mut boat = Boat::new(BoatKind::Oak, Vector3::new(0.5, 70.0, 0.5));
        boat.add_passenger(PLAYER_PASSENGER_ID);
        let mut ejected = false;
        for _ in 0..60 {
            boat.on_above_bubble_column(true);
            let mut events = Vec::new();
            boat.tick_bubble_column(&world, &mut events);
            if events.iter().any(|e| matches!(e, VehicleEvent::Eject { passenger: 0 })) {
                ejected = true;
            }
        }
        assert!((boat.velocity.y + 0.7).abs() < 1e-5, "poussée −0,7 ({})", boat.velocity.y);
        assert!(ejected, "les passagers sont éjectés");
        assert_eq!(boat.passenger_count(), 0);
        let mut boat = Boat::new(BoatKind::Oak, Vector3::new(0.5, 70.0, 0.5));
        boat.on_above_bubble_column(false);
        let mut events = Vec::new();
        boat.tick_bubble_column(&world, &mut events);
        assert!(boat.bubble_time > 0);
        let mut events = Vec::new();
        boat.tick_bubble_column(&world, &mut events);
        assert_eq!(boat.bubble_time, 0);
    }


    /// `MinecartCommandBlock.activateMinecart` : cooldown 4 ticks,
    /// `successCount` remis à 0, `lastExecution` mis à jour, cas `Searge`.
    #[test]
    fn minecart_command_block_cooldown_et_activation() {
        let world = empty_world();
        let mut cart = Minecart::new(MinecartKind::CommandBlock, Vector3::new(0.5, 70.0, 0.5));
        assert!(cart.command_block.is_some(), "état BaseCommandBlock créé");
        cart.command_block.as_mut().unwrap().command = "/say bonjour".to_string();
        cart.command_block.as_mut().unwrap().success_count = 7;

        // `tickCount - lastActivated < 4` : aucune activation.
        assert_eq!(cart.try_activate_command_block(100), None);
        for _ in 0..4 {
            cart.tick(&world);
        }
        assert!(cart.tick_count >= 4);
        let cmd = cart.try_activate_command_block(100).expect("commande prête");
        assert_eq!(cmd, "say bonjour", "slash initial retiré");
        let data = cart.command_block.as_ref().unwrap();
        assert_eq!(data.success_count, 0, "successCount remis à 0");
        assert_eq!(data.last_execution, 100);
        // Même tick : `performCommand` refuse.
        cart.tick_count = 20;
        assert_eq!(cart.try_activate_command_block(100), None);
        // Tick suivant différent, cooldown écoulé : relance.
        cart.tick_count = 24;
        assert_eq!(
            cart.try_activate_command_block(101).as_deref(),
            Some("say bonjour")
        );
        // Commande vide : pas de commande, mais `lastExecution` avance.
        cart.command_block.as_mut().unwrap().command = "  ".to_string();
        cart.tick_count = 40;
        assert_eq!(cart.try_activate_command_block(102), None);
        assert_eq!(
            cart.command_block.as_ref().unwrap().last_execution,
            102
        );
        // Cas spécial Vanilla `Searge`.
        cart.command_block.as_mut().unwrap().command = "searge".to_string();
        cart.tick_count = 60;
        assert_eq!(cart.try_activate_command_block(103), None);
        let data = cart.command_block.as_ref().unwrap();
        assert_eq!(data.last_output.as_deref(), Some("#itzlipofutzli"));
        assert_eq!(data.success_count, 1);
        // Autres types : jamais activés.
        let mut other = Minecart::new(MinecartKind::Rideable, Vector3::new(0.5, 70.0, 0.5));
        other.tick_count = 100;
        assert_eq!(other.try_activate_command_block(200), None);
        assert!(other.command_block.is_none());
        assert!(other.spawner.is_none());
    }

    /// Les champs `spawner`/`command_block` sont initialisés selon le type.
    #[test]
    fn minecart_spawner_et_command_block_initialises_par_type() {
        let spawner = Minecart::new(MinecartKind::Spawner, Vector3::new(0.0, 64.0, 0.0));
        let state = spawner.spawner.as_ref().expect("état BaseSpawner");
        assert_eq!(
            state.spawn_delay,
            crate::world::block_entity::spawner::DEFAULT_SPAWN_DELAY
        );
        assert!(state.entity.is_none(), "générateur neuf inerte");
        assert!(spawner.command_block.is_none());
        let cmd = Minecart::new(MinecartKind::CommandBlock, Vector3::new(0.0, 64.0, 0.0));
        assert!(cmd.spawner.is_none());
        assert!(cmd.command_block.is_some());
        assert_ne!(cmd.command_block_id, 0);
    }

    /// `HoneyBlock.maybeDoSlideEffects` sur un bateau et un wagonnet au bord
    /// d'un bloc de miel : vitesse clampée à -0.05, événement `HoneySlide`
    /// avec les deux tirages `nextInt(5)` (son puis particules) ; rien hors
    /// de l'AABB du miel.
    #[test]
    fn bateau_et_wagonnet_glissent_sur_le_miel_avec_effets() {
        let mut world = empty_world();
        set_block(&mut world, 5, 10, 5, "honey_block");

        let mut boat = Boat::new(BoatKind::Oak, Vector3::new(6.65, 10.93, 5.5));
        boat.velocity = Vector3::new(0.4, -0.2, 1.0);
        let mut rng = 1234u32;
        let mut ref_rng = rng;
        let expected = honey_slide_rolls(&mut ref_rng);
        let ev = boat
            .apply_honey_slide(&world, &mut rng)
            .expect("bateau en glissement");
        assert_eq!(
            ev,
            VehicleEvent::HoneySlide {
                position: boat.position,
                sound: expected.0,
                particles: expected.1,
            }
        );
        assert_eq!(rng, ref_rng);
        assert!((boat.velocity.y + 0.05).abs() < 1e-6);
        assert!((boat.velocity.x - 0.1).abs() < 1e-6);
        assert!((boat.velocity.z - 0.25).abs() < 1e-6);

        let mut cart = Minecart::new(MinecartKind::Rideable, Vector3::new(6.46, 10.93, 5.5));
        cart.velocity = Vector3::new(0.4, -0.2, 1.0);
        let mut rng = 99u32;
        let mut ref_rng = rng;
        let expected = honey_slide_rolls(&mut ref_rng);
        let ev = cart
            .apply_honey_slide(&world, &mut rng)
            .expect("wagonnet en glissement");
        assert_eq!(
            ev,
            VehicleEvent::HoneySlide {
                position: cart.position,
                sound: expected.0,
                particles: expected.1,
            }
        );
        assert_eq!(rng, ref_rng);
        assert!((cart.velocity.y + 0.05).abs() < 1e-6);

        // Loin du miel : aucun événement, vitesse inchangée.
        let mut far = Boat::new(BoatKind::Oak, Vector3::new(2.5, 10.93, 2.5));
        far.velocity = Vector3::new(0.0, -0.5, 0.0);
        let mut rng = 7u32;
        assert!(far.apply_honey_slide(&world, &mut rng).is_none());
        assert_eq!(far.velocity.y, -0.5);
        assert_eq!(rng, 7);
    }
}
